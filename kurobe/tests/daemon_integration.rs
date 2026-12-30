use kurobe::runtime::state::DaemonLock;

#[test]
fn daemon_lock_rejects_second_holder() {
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
