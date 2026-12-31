#[test]
fn systemd_unit_has_expected_keys() {
    let unit = include_str!("../../contrib/systemd/kurobe.service");
    for expected in [
        "[Unit]",
        "Description=kurobe system monitor daemon",
        "ExecStart=%h/.local/bin/kurobe run",
        "Restart=on-failure",
        "KillSignal=SIGTERM",
        "TimeoutStopSec=10",
        "WantedBy=default.target",
    ] {
        assert!(
            unit.contains(expected),
            "systemd unit missing expected line: {expected}\nunit was:\n{unit}"
        );
    }
}
