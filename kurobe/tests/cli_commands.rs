use std::fs;
use std::io::{Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::process::ExitStatus;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use kurobe::cli::send_control;
use kurobe::config::load::builtin_config_yaml;
use kurobe::config::pages::builtin_pages_yaml;
use kurobe::demo::{DemoFrame, DemoOptions, run_demo};
use kurobe::gfx::png::read_png;
use kurobe::runtime::control::{ControlEndpoint, resolve_control_endpoint};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_kurobe")
}

struct DaemonGuard {
    child: Option<Child>,
}

impl DaemonGuard {
    fn spawn(config_dir: &Path, state_dir: &Path, runtime_dir: &Path) -> Self {
        let child = Command::new(binary())
            .arg("--config-dir")
            .arg(config_dir)
            .arg("--state-dir")
            .arg(state_dir)
            .arg("--runtime-dir")
            .arg(runtime_dir)
            .arg("run")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn kurobe run");
        Self { child: Some(child) }
    }

    #[cfg(unix)]
    fn stop_with_sigterm(mut self) -> (ExitStatus, String) {
        let mut child = self.child.take().expect("daemon child running");
        let pid = child.id().to_string();
        let status = Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .expect("send SIGTERM");
        assert!(status.success(), "kill -TERM failed with {status}");
        let deadline = Instant::now() + Duration::from_secs(5);
        let exit_status = loop {
            if let Some(status) = child.try_wait().expect("poll daemon exit") {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("daemon did not exit within 5 s after SIGTERM");
            }
            thread::sleep(Duration::from_millis(25));
        };
        let mut stderr = String::new();
        if let Some(mut pipe) = child.stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        (exit_status, stderr)
    }

    #[cfg(not(unix))]
    fn stop(mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn wait_for_daemon_ready(runtime_dir: &Path) {
    let endpoint = resolve_control_endpoint(runtime_dir);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if send_control(&endpoint, "").is_err() {
            match send_control(&endpoint, "bogus") {
                Ok(_) | Err(kurobe::cli::ControlClientError::Server(_)) => return,
                _ => {}
            }
        } else {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "daemon endpoint under {} did not become ready within 5 s",
                runtime_dir.display()
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn run_cli(args: &[&str]) -> std::process::Output {
    Command::new(binary())
        .args(args)
        .output()
        .expect("run kurobe cli")
}

#[test]
fn cli_help_lists_all_subcommands_and_options() {
    let output = run_cli(&["--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "run",
        "preview",
        "demo",
        "brightness",
        "page",
        "off",
        "--config-dir",
        "--state-dir",
        "--runtime-dir",
        "--verbose",
    ] {
        assert!(
            stdout.contains(expected),
            "help output missing {expected:?}:\n{stdout}"
        );
    }
}

#[test]
fn cli_version_and_unknown_arguments() {
    let version = run_cli(&["--version"]);
    assert!(version.status.success());
    assert_eq!(String::from_utf8_lossy(&version.stdout), "kurobe 0.1.0\n");

    let unknown = run_cli(&["bogus"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(!unknown.stderr.is_empty());
}

#[test]
fn brightness_client_validation_errors() {
    for value in ["101", "abc", "-1"] {
        let output = run_cli(&["brightness", value]);
        assert_eq!(output.status.code(), Some(2), "value={value}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("kurobe: invalid brightness: {value} (expected 0-100)\n")
        );
    }
}

#[test]
fn page_client_rejects_empty_name() {
    let output = run_cli(&["page", ""]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "kurobe: page name must not be empty\n"
    );
}

#[test]
fn client_reports_daemon_not_running() {
    let directory = tempfile::tempdir().unwrap();
    let runtime_dir = directory.path().join("run");
    let endpoint_path = match resolve_control_endpoint(&runtime_dir) {
        ControlEndpoint::UnixSocket(path) => path,
        ControlEndpoint::WindowsTcp { addr_file } => addr_file,
    };
    let expected = format!(
        "kurobe: daemon not running (socket: {})\n",
        endpoint_path.display()
    );
    for args in [
        vec![
            "--runtime-dir",
            runtime_dir.to_str().unwrap(),
            "brightness",
            "50",
        ],
        vec![
            "--runtime-dir",
            runtime_dir.to_str().unwrap(),
            "page",
            "overview",
        ],
        vec!["--runtime-dir", runtime_dir.to_str().unwrap(), "off"],
    ] {
        let output = run_cli(&args);
        assert_eq!(output.status.code(), Some(1), "args={args:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), expected);
    }
}

#[cfg(unix)]
#[test]
fn client_invalid_response_reports_error() {
    use std::os::unix::net::UnixListener;

    let directory = tempfile::tempdir().unwrap();
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&runtime_dir).unwrap();
    let socket_path = runtime_dir.join("control.sock");
    let listener = UnixListener::bind(&socket_path).unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 256];
        let _ = stream.read(&mut buf);
        stream.write_all(b"WHAT\n").unwrap();
        stream.flush().unwrap();
    });

    let output = run_cli(&["--runtime-dir", runtime_dir.to_str().unwrap(), "off"]);
    handle.join().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "kurobe: invalid response from daemon: WHAT\n"
    );
}

#[cfg(windows)]
#[test]
fn client_invalid_response_reports_error() {
    use kurobe::runtime::control::format_control_addr;
    use std::net::TcpListener;

    let directory = tempfile::tempdir().unwrap();
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&runtime_dir).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    fs::write(
        runtime_dir.join("control.addr"),
        format_control_addr(addr, token),
    )
    .unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 256];
        let _ = stream.read(&mut buf);
        stream.write_all(b"WHAT\n").unwrap();
        stream.flush().unwrap();
    });

    let output = run_cli(&["--runtime-dir", runtime_dir.to_str().unwrap(), "off"]);
    handle.join().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "kurobe: invalid response from daemon: WHAT\n"
    );
}

#[test]
fn client_roundtrip_with_running_daemon() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.yaml"),
        "display:\n  device:\n    vid: 0x0000\n    pid: 0x0000\n",
    )
    .unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_daemon_ready(&runtime_dir);
    let runtime = runtime_dir.to_str().unwrap();

    let out = run_cli(&["--runtime-dir", runtime, "brightness", "60"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "brightness 60\n");

    let out = run_cli(&["--runtime-dir", runtime, "page", "gpu"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "page gpu\n");

    let out = run_cli(&["--runtime-dir", runtime, "page", "next"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "page memory\n");

    let out = run_cli(&["--runtime-dir", runtime, "page", "prev"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "page gpu\n");

    let out = run_cli(&["--runtime-dir", runtime, "off"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "off\n");

    let out = run_cli(&["--runtime-dir", runtime, "page", "nope"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "kurobe: unknown page: nope\n"
    );

    let out = run_cli(&["--runtime-dir", runtime, "brightness", "101"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "kurobe: invalid brightness: 101 (expected 0-100)\n"
    );

    #[cfg(unix)]
    {
        let (status, _stderr) = guard.stop_with_sigterm();
        assert_eq!(status.code(), Some(0));
    }
    #[cfg(not(unix))]
    {
        guard.stop();
    }
}

#[test]
fn demo_run_demo_library_writes_frames_and_respects_stop() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_dir = directory.path().join("out");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config.yaml"), builtin_config_yaml()).unwrap();
    fs::write(config_dir.join("pages.yaml"), builtin_pages_yaml()).unwrap();

    let options = DemoOptions {
        config_dir: config_dir.clone(),
        out_dir: out_dir.clone(),
        frames: 3,
        interval_ms: 10,
        rotate: Some(0),
        theme: None,
    };
    let mut warnings = Vec::new();
    let mut frames: Vec<DemoFrame> = Vec::new();
    run_demo(
        &options,
        &|| false,
        &mut |warning| warnings.push(warning.to_string()),
        &mut |frame| frames.push(frame),
    )
    .unwrap();

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let expected = [
        (1, "overview", "frame-000001-overview.png"),
        (2, "cpu", "frame-000002-cpu.png"),
        (3, "gpu", "frame-000003-gpu.png"),
    ];
    assert_eq!(frames.len(), 3);
    for (frame, (number, page_id, filename)) in frames.iter().zip(expected.iter()) {
        assert_eq!(frame.number, *number);
        assert_eq!(frame.page_id, *page_id);
        assert_eq!(frame.path, out_dir.join(filename));
        let decoded = read_png(&frame.path).unwrap();
        assert_eq!(decoded.width(), 480);
        assert_eq!(decoded.height(), 320);
    }

    let stop_out = directory.path().join("stop-out");
    let stop_flag = AtomicBool::new(false);
    let stop_options = DemoOptions {
        config_dir,
        out_dir: stop_out.clone(),
        frames: 0,
        interval_ms: 10,
        rotate: Some(0),
        theme: None,
    };
    let mut stop_warnings = Vec::new();
    let mut stop_frames = Vec::new();
    run_demo(
        &stop_options,
        &|| stop_flag.load(Ordering::Relaxed),
        &mut |warning| stop_warnings.push(warning.to_string()),
        &mut |frame| {
            stop_frames.push(frame);
            if stop_frames.len() >= 2 {
                stop_flag.store(true, Ordering::Relaxed);
            }
        },
    )
    .unwrap();

    assert!(
        stop_warnings.is_empty(),
        "unexpected warnings: {stop_warnings:?}"
    );
    assert_eq!(stop_frames.len(), 2);
    assert_eq!(stop_frames[0].page_id, "overview");
    assert_eq!(stop_frames[1].page_id, "cpu");
    assert!(stop_out.join("frame-000001-overview.png").exists());
    assert!(stop_out.join("frame-000002-cpu.png").exists());
}
