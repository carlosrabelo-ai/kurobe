use std::fs;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, TryRecvError};
use kurobe::runtime::watch::{ReloadEvent, ReloadWatcher, WatcherError, is_relevant_path};

#[test]
fn relevant_path_filter() {
    let config_dir = Path::new("/tmp/kurobe-config");
    for relevant in [
        "config.yaml",
        "pages.yaml",
        "themes/ember.yaml",
        "themes/sub/x.yml",
        "logo.png",
        "assets/bg.png",
    ] {
        assert!(
            is_relevant_path(&config_dir.join(relevant), config_dir),
            "expected relevant: {relevant}"
        );
    }
    for irrelevant in [
        "config.yaml.swp",
        "notes.yaml",
        "themes/ember.yaml.tmp",
        "other.txt",
    ] {
        assert!(
            !is_relevant_path(&config_dir.join(irrelevant), config_dir),
            "expected irrelevant: {irrelevant}"
        );
    }
    assert!(!is_relevant_path(
        Path::new("/elsewhere/config.yaml"),
        config_dir
    ));
}

#[test]
fn watcher_missing_directory_reports_error() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing");
    let error = ReloadWatcher::start(&missing).err().unwrap();
    assert_eq!(error, WatcherError::MissingDirectory(missing.clone()));
    assert_eq!(
        error.to_string(),
        format!(
            "config: watch disabled: directory not found: {}",
            missing.display()
        )
    );
}

#[test]
fn watcher_debounces_rapid_writes_into_one_event() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.yaml");
    fs::write(&config_path, "refresh_s: 1.0\n").unwrap();
    let watcher = ReloadWatcher::start(directory.path()).unwrap();
    let receiver = watcher.receiver();

    fs::write(&config_path, "refresh_s: 0.5\n").unwrap();
    sleep(Duration::from_millis(50));
    fs::write(&config_path, "refresh_s: 0.25\n").unwrap();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(ReloadEvent::Reload)
    );
    assert_eq!(
        receiver.recv_timeout(Duration::from_millis(400)),
        Err(RecvTimeoutError::Timeout)
    );
    fs::write(&config_path, "refresh_s: 0.3\n").unwrap();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(ReloadEvent::Reload)
    );
    watcher.stop();
}

#[test]
fn watcher_stop_disconnects_receiver() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("config.yaml"), "refresh_s: 1.0\n").unwrap();
    let watcher = ReloadWatcher::start(directory.path()).unwrap();
    let receiver = watcher.receiver();
    watcher.stop();
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
    fs::write(directory.path().join("config.yaml"), "refresh_s: 0.5\n").unwrap();
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
}
