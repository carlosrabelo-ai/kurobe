use std::fs;
use std::path::PathBuf;

use kurobe::panel::PanelClient;
use kurobe::panel::icon::{ICON_SIZE, icon_argb32, icon_rgba32};
use kurobe::panel::supervisor::{DaemonSupervisor, daemon_exe_name, locate_daemon_binary};

#[test]
fn icon_formats_have_expected_sizes_and_alpha() {
    let (w, h, rgba) = icon_rgba32();
    assert_eq!((w, h), (ICON_SIZE, ICON_SIZE));
    assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
    // Corner pixel is outside the rounded mask (transparent).
    assert_eq!(rgba[3], 0);
    // Center pixel is opaque white.
    let center = ((16 * ICON_SIZE + 16) * 4) as usize;
    assert_eq!(&rgba[center..center + 4], &[0xf5, 0xf5, 0xf5, 0xff]);

    let (aw, ah, argb) = icon_argb32();
    assert_eq!((aw, ah), (ICON_SIZE as i32, ICON_SIZE as i32));
    assert_eq!(argb.len(), rgba.len());
    // First byte of ARGB matches alpha channel of RGBA.
    assert_eq!(argb[0], rgba[3]);
    assert_eq!(argb[center], rgba[center + 3]);
    assert_eq!(argb[center + 1], rgba[center]);
}

#[test]
fn locate_daemon_binary_finds_sibling_first() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let panel_exe = dir.join("kurobe-panel");
    let daemon_exe = dir.join(daemon_exe_name());
    fs::write(&panel_exe, b"panel").unwrap();
    fs::write(&daemon_exe, b"daemon").unwrap();

    assert_eq!(locate_daemon_binary(Some(&panel_exe)), daemon_exe);
}

#[test]
fn panel_client_and_supervisor_roundtrip() {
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

    let client = PanelClient::from_runtime_dir(&runtime_dir);
    assert!(client.fetch_status().is_err());

    let daemon_bin = PathBuf::from(env!("CARGO_BIN_EXE_kurobe"));
    let mut supervisor =
        DaemonSupervisor::new(config_dir, state_dir, runtime_dir).with_binary(daemon_bin);
    supervisor.start(&client).expect("start daemon");
    assert!(supervisor.is_managed());

    let status = client.fetch_status().expect("fetch status");
    assert!(status.panel_on);
    assert!(!status.pages.is_empty());

    assert_eq!(client.set_page("cpu").unwrap(), "page cpu");
    assert_eq!(client.set_brightness(45).unwrap(), "brightness 45");
    assert_eq!(client.set_theme("ember").unwrap(), "theme ember");
    assert_eq!(client.screen_off().unwrap(), "off");
    assert_eq!(client.screen_on().unwrap(), "on");

    let status2 = client.fetch_status().unwrap();
    assert_eq!(status2.page.as_deref(), Some("cpu"));
    assert_eq!(status2.brightness, 45);
    assert_eq!(status2.theme, "ember");
    assert!(status2.panel_on);

    let snap_path = client.fetch_snapshot().expect("fetch snapshot");
    assert!(snap_path.exists());

    supervisor.stop().expect("stop daemon");
    assert!(!supervisor.is_managed());
}
