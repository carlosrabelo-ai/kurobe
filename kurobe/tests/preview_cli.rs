use std::fs;
use std::path::PathBuf;
use std::process::Command;

use kurobe::gfx::png::read_png;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_kurobe")
}

fn run_preview(config_dir: &std::path::Path, extra: &[&str]) -> std::process::Output {
    let mut command = Command::new(binary());
    command.arg("preview").arg("--config-dir").arg(config_dir);
    for arg in extra {
        command.arg(arg);
    }
    command.output().expect("run kurobe preview")
}

#[test]
fn preview_mock_writes_all_builtin_pages() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_dir = directory.path().join("out");
    let output = run_preview(&config_dir, &["--mock", "--out", out_dir.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    let expected = [
        "overview", "cpu", "gpu", "memory", "disks", "network", "system",
    ];
    assert_eq!(lines.len(), 7);
    for (line, id) in lines.iter().zip(expected.iter()) {
        let path = PathBuf::from(line);
        assert_eq!(path, out_dir.join(format!("{id}.png")));
        assert!(path.exists());
        assert!(fs::metadata(&path).unwrap().len() > 0);
        let canvas = read_png(&path).unwrap();
        assert_eq!(canvas.width(), 320);
        assert_eq!(canvas.height(), 480);
    }
}

#[test]
fn preview_rotate_0_and_180_produce_480x320() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    for degrees in ["0", "180"] {
        let out_dir = directory.path().join(format!("out-{degrees}"));
        let output = run_preview(
            &config_dir,
            &[
                "--mock",
                "--rotate",
                degrees,
                "--out",
                out_dir.to_str().unwrap(),
            ],
        );
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let canvas = read_png(&out_dir.join("overview.png")).unwrap();
        assert_eq!(canvas.width(), 480);
        assert_eq!(canvas.height(), 320);
    }
}

#[test]
fn preview_rotate_270_produces_320x480() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_dir = directory.path().join("out");
    let output = run_preview(
        &config_dir,
        &[
            "--mock",
            "--rotate",
            "270",
            "--out",
            out_dir.to_str().unwrap(),
        ],
    );
    assert!(output.status.success());
    let canvas = read_png(&out_dir.join("overview.png")).unwrap();
    assert_eq!(canvas.width(), 320);
    assert_eq!(canvas.height(), 480);
}

#[test]
fn preview_invalid_rotation_exits_2() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_dir = directory.path().join("out");
    let output = run_preview(
        &config_dir,
        &[
            "--mock",
            "--rotate",
            "45",
            "--out",
            out_dir.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("kurobe: invalid rotation: 45 (expected 0, 90, 180, or 270)")
    );
}

#[test]
fn preview_unknown_theme_warns_and_succeeds() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_dir = directory.path().join("out");
    let output = run_preview(
        &config_dir,
        &[
            "--mock",
            "--theme",
            "missing",
            "--out",
            out_dir.to_str().unwrap(),
        ],
    );
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("config: theme.preset: 'missing' not found; using default")
    );
    assert!(out_dir.join("overview.png").exists());
}

#[test]
fn preview_broken_config_falls_back() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config.yaml"), "refresh_s: [unclosed\n").unwrap();
    let out_dir = directory.path().join("out");
    let output = run_preview(&config_dir, &["--mock", "--out", out_dir.to_str().unwrap()]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("config: "));
    assert!(out_dir.join("overview.png").exists());
    assert!(out_dir.join("system.png").exists());
}

#[test]
fn preview_config_dir_theme_and_rotation_applied() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.yaml"),
        "theme:\n  preset: nebula\ndisplay:\n  rotate: 0\n",
    )
    .unwrap();
    let nebula_out = directory.path().join("nebula");
    let output = run_preview(
        &config_dir,
        &["--mock", "--out", nebula_out.to_str().unwrap()],
    );
    assert!(output.status.success());
    let nebula_canvas = read_png(&nebula_out.join("overview.png")).unwrap();
    assert_eq!(nebula_canvas.width(), 480);
    assert_eq!(nebula_canvas.height(), 320);

    let default_dir = directory.path().join("default-config");
    let default_out = directory.path().join("default");
    let output = run_preview(
        &default_dir,
        &[
            "--mock",
            "--rotate",
            "0",
            "--out",
            default_out.to_str().unwrap(),
        ],
    );
    assert!(output.status.success());
    let default_canvas = read_png(&default_out.join("overview.png")).unwrap();
    assert_ne!(nebula_canvas, default_canvas);
}

#[test]
fn preview_write_error_exits_1() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_file = directory.path().join("not-a-dir");
    fs::write(&out_file, "x").unwrap();
    let output = run_preview(
        &config_dir,
        &["--mock", "--out", out_file.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("kurobe: failed to write png"));
}
