use std::fs;
use std::io::{Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::process::ExitStatus;
use std::process::{Child, Command, Stdio};
use std::sync::RwLock;
use std::thread;
use std::time::{Duration, Instant};

use kurobe::runtime::control::{ControlEndpoint, resolve_control_endpoint};
use kurobe::runtime::state::DaemonLock;

// Prevent concurrent fork()/exec() from briefly holding an O_CLOEXEC flock fd
// across the drop-and-reacquire window in daemon_lock_rejects_second_holder.
static SPAWN_LOCK: RwLock<()> = RwLock::new(());

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_kurobe")
}

struct DaemonGuard {
    child: Option<Child>,
}

impl DaemonGuard {
    fn spawn(config_dir: &Path, state_dir: &Path, runtime_dir: &Path) -> Self {
        let _guard = SPAWN_LOCK.read().unwrap_or_else(|error| error.into_inner());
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

#[cfg(unix)]
fn exchange_control(runtime_dir: &Path, request: &str) -> std::io::Result<String> {
    let ControlEndpoint::UnixSocket(path) = resolve_control_endpoint(runtime_dir) else {
        panic!("expected unix socket endpoint");
    };
    let mut stream = std::os::unix::net::UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(request.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response.trim_end_matches(['\r', '\n']).to_string())
}

#[cfg(windows)]
fn exchange_control(runtime_dir: &Path, request: &str) -> std::io::Result<String> {
    use kurobe::runtime::control::{parse_control_addr, prefix_windows_request};

    let ControlEndpoint::WindowsTcp { addr_file } = resolve_control_endpoint(runtime_dir) else {
        panic!("expected windows tcp endpoint");
    };
    let text = fs::read_to_string(addr_file)?;
    let (addr, token) = parse_control_addr(&text).map_err(std::io::Error::other)?;
    let mut stream = std::net::TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let line = prefix_windows_request(&token, request);
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response.trim_end_matches(['\r', '\n']).to_string())
}

fn wait_for_endpoint(runtime_dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if exchange_control(runtime_dir, "").is_ok() {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "control endpoint under {} did not become ready within 5 s",
                runtime_dir.display()
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn daemon_lock_rejects_second_holder() {
    let _guard = SPAWN_LOCK
        .write()
        .unwrap_or_else(|error| error.into_inner());
    let directory = tempfile::tempdir().unwrap();
    let state_dir = directory.path().join("state");
    let first = DaemonLock::acquire(&state_dir).unwrap();
    let lock_path = first.path().to_path_buf();
    assert_eq!(lock_path, state_dir.join("daemon.lock"));
    let error = DaemonLock::acquire(&state_dir).unwrap_err();
    assert_eq!(
        error,
        format!(
            "another instance is already running (lock: {})",
            lock_path.display()
        )
    );
    drop(first);
    let second = DaemonLock::acquire(&state_dir).unwrap();
    assert_eq!(second.path(), lock_path);
    drop(second);
}

#[test]
fn daemon_serves_control_commands_without_display() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    assert_eq!(
        exchange_control(&runtime_dir, "brightness 60").unwrap(),
        "OK brightness 60"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "brightness 101").unwrap(),
        "ERR brightness out of range: 101 (expected 0-100)"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "page gpu").unwrap(),
        "OK page gpu"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "page next").unwrap(),
        "OK page memory"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "page prev").unwrap(),
        "OK page gpu"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "page nope").unwrap(),
        "ERR unknown page: nope"
    );
    assert_eq!(exchange_control(&runtime_dir, "off").unwrap(), "OK off");
    assert_eq!(
        exchange_control(&runtime_dir, "page overview").unwrap(),
        "OK page overview"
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

#[cfg(target_os = "linux")]
#[test]
fn control_socket_file_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    let socket_path = runtime_dir.join("control.sock");
    assert!(socket_path.exists());
    assert_eq!(
        fs::metadata(&socket_path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let (status, _stderr) = guard.stop_with_sigterm();
    assert_eq!(status.code(), Some(0));
    assert!(!socket_path.exists());
}

#[cfg(windows)]
#[test]
fn control_socket_file_is_private() {
    use kurobe::runtime::control::parse_control_addr;

    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    let addr_file = runtime_dir.join("control.addr");
    assert!(addr_file.exists());
    let (addr, token) = parse_control_addr(&fs::read_to_string(&addr_file).unwrap()).unwrap();
    assert!(addr.ip().is_loopback());
    assert_eq!(token.len(), 32);

    guard.stop();
}

#[test]
fn second_instance_is_rejected_by_lock() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_one = directory.path().join("run-one");
    let runtime_two = directory.path().join("run-two");
    fs::create_dir_all(&config_dir).unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_one);
    wait_for_endpoint(&runtime_one);

    let output = {
        let _spawn_guard = SPAWN_LOCK.read().unwrap_or_else(|error| error.into_inner());
        Command::new(binary())
            .arg("--config-dir")
            .arg(&config_dir)
            .arg("--state-dir")
            .arg(&state_dir)
            .arg("--runtime-dir")
            .arg(&runtime_two)
            .arg("run")
            .output()
            .expect("run second kurobe instance")
    };
    assert_eq!(output.status.code(), Some(1));
    let lock_path = state_dir.join("daemon.lock");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected = format!(
        "kurobe: another instance is already running (lock: {})",
        lock_path.display()
    );
    assert!(stderr.contains(&expected), "stderr was: {stderr}");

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

#[cfg(unix)]
#[test]
fn running_flag_written_and_removed_on_sigterm() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    let flag_path = state_dir.join("running.flag");
    let socket_path = runtime_dir.join("control.sock");
    assert!(flag_path.exists());
    let flag_contents = fs::read_to_string(&flag_path).unwrap();
    assert!(flag_contents.contains("pid="), "flag was: {flag_contents}");

    let (status, _stderr) = guard.stop_with_sigterm();
    assert_eq!(status.code(), Some(0));
    assert!(!flag_path.exists());
    assert!(!socket_path.exists());
}

#[cfg(unix)]
#[test]
fn missing_config_dir_still_runs() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("missing-config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    assert!(!config_dir.exists());
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    assert_eq!(
        exchange_control(&runtime_dir, "page next").unwrap(),
        "OK page cpu"
    );

    let (status, _stderr) = guard.stop_with_sigterm();
    assert_eq!(status.code(), Some(0));
}

#[cfg(unix)]
#[test]
fn invalid_rotation_warns_and_runs() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config.yaml"), "display:\n  rotate: 0\n").unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    assert_eq!(
        exchange_control(&runtime_dir, "brightness 50").unwrap(),
        "OK brightness 50"
    );

    let (status, stderr) = guard.stop_with_sigterm();
    assert_eq!(status.code(), Some(0));
    assert!(
        stderr.contains(
            "kurobe: config: display.rotate: 0 is not valid for the 320x480 panel; using 90"
        ),
        "stderr was: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn home_page_and_builtin_pages_start_correctly() {
    let directory = tempfile::tempdir().unwrap();

    let default_config = directory.path().join("default-config");
    let default_state = directory.path().join("default-state");
    let default_runtime = directory.path().join("default-run");
    fs::create_dir_all(&default_config).unwrap();
    let guard = DaemonGuard::spawn(&default_config, &default_state, &default_runtime);
    wait_for_endpoint(&default_runtime);
    assert_eq!(
        exchange_control(&default_runtime, "page next").unwrap(),
        "OK page cpu"
    );
    let (status, _stderr) = guard.stop_with_sigterm();
    assert_eq!(status.code(), Some(0));

    let custom_config = directory.path().join("custom-config");
    let custom_state = directory.path().join("custom-state");
    let custom_runtime = directory.path().join("custom-run");
    fs::create_dir_all(&custom_config).unwrap();
    fs::write(custom_config.join("config.yaml"), "home_page: memory\n").unwrap();
    let guard = DaemonGuard::spawn(&custom_config, &custom_state, &custom_runtime);
    wait_for_endpoint(&custom_runtime);
    assert_eq!(
        exchange_control(&custom_runtime, "page next").unwrap(),
        "OK page disks"
    );
    let (status, _stderr) = guard.stop_with_sigterm();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn hot_reload_updates_pages_live() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let state_dir = directory.path().join("state");
    let runtime_dir = directory.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    assert_eq!(
        exchange_control(&runtime_dir, "page alpha").unwrap(),
        "ERR unknown page: alpha"
    );

    fs::write(
        config_dir.join("pages.yaml"),
        "pages:\n  - id: alpha\n    title: ALPHA\n  - id: beta\n    title: BETA\n",
    )
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut last_response = String::new();
    let mut reloaded = false;
    while Instant::now() < deadline {
        match exchange_control(&runtime_dir, "page alpha") {
            Ok(response) if response == "OK page alpha" => {
                reloaded = true;
                break;
            }
            Ok(response) => last_response = response,
            Err(error) => last_response = error.to_string(),
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        reloaded,
        "hot reload did not pick up pages.yaml within 2 s; last response: {last_response}"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "page next").unwrap(),
        "OK page beta"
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
fn daemon_serves_status_theme_on_and_snapshot() {
    use kurobe::runtime::control::DaemonStatus;

    let temp = tempfile::tempdir().unwrap();
    let config_dir = temp.path().join("cfg");
    let state_dir = temp.path().join("state");
    let runtime_dir = temp.path().join("run");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.yaml"),
        "display:\n  device:\n    vid: 0x0000\n    pid: 0x0000\n",
    )
    .unwrap();
    let guard = DaemonGuard::spawn(&config_dir, &state_dir, &runtime_dir);
    wait_for_endpoint(&runtime_dir);

    assert_eq!(exchange_control(&runtime_dir, "off").unwrap(), "OK off");
    let raw = exchange_control(&runtime_dir, "status").unwrap();
    let json = raw
        .strip_prefix("OK ")
        .expect("status should start with OK ");
    let status: DaemonStatus = serde_json::from_str(json).expect("valid DaemonStatus json");
    assert!(!status.panel_on);
    assert_eq!(status.theme, "default");
    assert!(status.themes.contains(&"nebula".to_string()));
    assert!(!status.display_connected);

    assert_eq!(exchange_control(&runtime_dir, "on").unwrap(), "OK on");
    assert_eq!(
        exchange_control(&runtime_dir, "theme nebula").unwrap(),
        "OK theme nebula"
    );
    assert_eq!(
        exchange_control(&runtime_dir, "theme nope").unwrap(),
        "ERR unknown theme: nope"
    );

    let raw = exchange_control(&runtime_dir, "status").unwrap();
    let json = raw.strip_prefix("OK ").unwrap();
    let status: DaemonStatus = serde_json::from_str(json).unwrap();
    assert!(status.panel_on);
    assert_eq!(status.theme, "nebula");

    let snap = exchange_control(&runtime_dir, "snapshot").unwrap();
    let snap_path = snap
        .strip_prefix("OK ")
        .expect("snapshot should start with OK ");
    let path = Path::new(snap_path);
    assert!(path.exists(), "snapshot file should exist at {snap_path}");
    let decoded = kurobe::gfx::png::read_png(path).expect("valid preview png");
    assert_eq!(decoded.width(), 480);
    assert_eq!(decoded.height(), 320);

    #[cfg(unix)]
    {
        let (exit_status, _stderr) = guard.stop_with_sigterm();
        assert_eq!(exit_status.code(), Some(0));
        assert!(
            !path.exists(),
            "preview.png should be cleaned up on shutdown"
        );
    }
    #[cfg(not(unix))]
    {
        guard.stop();
    }
}
