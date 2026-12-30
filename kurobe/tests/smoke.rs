use std::process::Command;

#[test]
fn version_flag_prints_name_and_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_kurobe"))
        .arg("--version")
        .output()
        .expect("run kurobe --version");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "kurobe 0.1.0\n");
}

#[test]
fn unknown_argument_exits_2() {
    let output = Command::new(env!("CARGO_BIN_EXE_kurobe"))
        .arg("--unknown")
        .output()
        .expect("run kurobe --unknown");
    assert_eq!(output.status.code(), Some(2));
    assert!(!output.stderr.is_empty());
}
