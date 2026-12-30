use std::path::PathBuf;

#[cfg(target_os = "linux")]
use kurobe::display::device::enumerate_ports;
use kurobe::display::device::{
    DeviceSelector, PortInfo, UsbPortDescriptor, ports_from_usb_descriptors, select_port,
};
#[cfg(target_os = "linux")]
use std::fs;

fn candidate(path: &str, vid: u16, pid: u16, serial: Option<&str>) -> PortInfo {
    PortInfo {
        path: PathBuf::from(path),
        vid,
        pid,
        serial: serial.map(str::to_string),
    }
}

#[test]
fn default_selector_uses_documented_usb_ids_and_index() {
    let selector = DeviceSelector::default();
    assert_eq!(selector.vid, 0x1A86);
    assert_eq!(selector.pid, 0x5722);
    assert_eq!(selector.serial, None);
    assert_eq!(selector.port, None);
    assert_eq!(selector.index, 0);
}

#[test]
fn ports_from_usb_descriptors_maps_and_sorts() {
    let descriptors = vec![
        UsbPortDescriptor {
            path: "COM3".to_string(),
            vid: 0x1A86,
            pid: 0x5722,
            serial: Some("COM-SER".to_string()),
        },
        UsbPortDescriptor {
            path: "/dev/ttyACM0".to_string(),
            vid: 0x1A86,
            pid: 0x5722,
            serial: None,
        },
        UsbPortDescriptor {
            path: "/dev/ttyACM1".to_string(),
            vid: 0,
            pid: 0x5722,
            serial: None,
        },
        UsbPortDescriptor {
            path: "/dev/ttyACM2".to_string(),
            vid: 0x1A86,
            pid: 0,
            serial: None,
        },
    ];
    let ports = ports_from_usb_descriptors(&descriptors);
    assert_eq!(
        ports,
        vec![
            PortInfo {
                path: PathBuf::from("/dev/ttyACM0"),
                vid: 0x1A86,
                pid: 0x5722,
                serial: None,
            },
            PortInfo {
                path: PathBuf::from("COM3"),
                vid: 0x1A86,
                pid: 0x5722,
                serial: Some("COM-SER".to_string()),
            },
        ]
    );
}

#[cfg(target_os = "linux")]
fn write_device(dir: &std::path::Path, vid: &str, pid: &str, serial: Option<&str>) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("idVendor"), vid).unwrap();
    fs::write(dir.join("idProduct"), pid).unwrap();
    if let Some(serial) = serial {
        fs::write(dir.join("serial"), serial).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn enumerate_parses_vid_pid_and_serial() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tty = root.join("class").join("tty");
    fs::create_dir_all(&tty).unwrap();

    let acm_device = root.join("devices").join("usb1").join("1-1");
    write_device(&acm_device, "1a86\n", "5722\n", Some("USB35INCHIPSV2\n"));
    fs::create_dir_all(tty.join("ttyACM0")).unwrap();
    symlink(&acm_device, tty.join("ttyACM0").join("device")).unwrap();

    let usb_device = tty.join("ttyUSB0").join("device");
    write_device(&usb_device, "1a86\n", "5722\n", Some("  ser-usb-0  \n"));

    let bad_device = root.join("devices").join("usb2").join("bad");
    write_device(&bad_device, "zzzz\n", "5722\n", Some("bad"));
    fs::create_dir_all(tty.join("ttyACM1")).unwrap();
    symlink(&bad_device, tty.join("ttyACM1").join("device")).unwrap();

    let ports = enumerate_ports(root);
    assert_eq!(
        ports,
        vec![
            PortInfo {
                path: PathBuf::from("/dev/ttyACM0"),
                vid: 0x1A86,
                pid: 0x5722,
                serial: Some("USB35INCHIPSV2".to_string()),
            },
            PortInfo {
                path: PathBuf::from("/dev/ttyUSB0"),
                vid: 0x1A86,
                pid: 0x5722,
                serial: Some("ser-usb-0".to_string()),
            },
        ]
    );
}

#[test]
fn select_matches_both_vid_and_pid_and_skips_others() {
    let candidates = vec![
        candidate("/dev/ttyACM2", 0x1234, 0x5722, None),
        candidate("/dev/ttyACM1", 0x1A86, 0x9999, None),
        candidate("/dev/ttyACM0", 0x1A86, 0x5722, Some("SER")),
        candidate("/dev/ttyACM3", 0x0000, 0x0000, None),
    ];
    let selection = select_port(&candidates, &DeviceSelector::default());
    assert_eq!(
        selection.port,
        Some(candidate("/dev/ttyACM0", 0x1A86, 0x5722, Some("SER")))
    );
    assert!(selection.warnings.is_empty());
}

#[test]
fn serial_filter_narrows_candidates() {
    let candidates = vec![
        candidate("/dev/ttyACM0", 0x1A86, 0x5722, Some("SER-A")),
        candidate("/dev/ttyUSB0", 0x1A86, 0x5722, Some("SER-B")),
    ];
    let selector = DeviceSelector {
        serial: Some("SER-B".to_string()),
        ..DeviceSelector::default()
    };
    let selection = select_port(&candidates, &selector);
    assert_eq!(selection.port, Some(candidates[1].clone()));
    assert!(selection.warnings.is_empty());

    let default_selection = select_port(&candidates, &DeviceSelector::default());
    assert_eq!(default_selection.port, Some(candidates[0].clone()));

    let mismatch = DeviceSelector {
        serial: Some("SER-X".to_string()),
        ..DeviceSelector::default()
    };
    let mismatch_selection = select_port(&candidates, &mismatch);
    assert_eq!(mismatch_selection.port, None);
    assert!(mismatch_selection.warnings.is_empty());
}

#[test]
fn port_must_be_compatible_and_warns() {
    let candidates = vec![
        candidate("/dev/ttyACM0", 0x1A86, 0x5722, None),
        candidate("/dev/ttyUSB0", 0x1A86, 0x5722, None),
    ];
    let selector = DeviceSelector {
        port: Some(PathBuf::from("/dev/ttyUSB9")),
        ..DeviceSelector::default()
    };
    let selection = select_port(&candidates, &selector);
    assert_eq!(selection.port, None);
    assert_eq!(
        selection.warnings,
        vec![
            "display.device.port /dev/ttyUSB9 is not a compatible display (found: /dev/ttyACM0, /dev/ttyUSB0): not opened"
                .to_string()
        ]
    );

    let non_matching = vec![candidate("/dev/ttyUSB9", 0x9999, 0x5722, None)];
    let selection = select_port(&non_matching, &selector);
    assert_eq!(selection.port, None);
    assert_eq!(
        selection.warnings,
        vec![
            "display.device.port /dev/ttyUSB9 is not a compatible display (found: none): not opened"
                .to_string()
        ]
    );

    let selector = DeviceSelector {
        port: Some(PathBuf::from("/dev/ttyACM0")),
        ..DeviceSelector::default()
    };
    let selection = select_port(&candidates, &selector);
    assert_eq!(selection.port, Some(candidates[0].clone()));
    assert!(selection.warnings.is_empty());
}

#[test]
fn index_out_of_range_opens_nothing() {
    let candidates = vec![candidate("/dev/ttyACM0", 0x1A86, 0x5722, None)];
    let selector = DeviceSelector {
        index: 2,
        ..DeviceSelector::default()
    };
    let selection = select_port(&candidates, &selector);
    assert_eq!(selection.port, None);
    assert_eq!(
        selection.warnings,
        vec![
            "display.device.index 2 but only 1 compatible display(s) found (/dev/ttyACM0): not opened"
                .to_string()
        ]
    );
}

#[test]
fn multiple_candidates_warn_and_select_by_index() {
    let candidates = vec![
        candidate("/dev/ttyUSB0", 0x1A86, 0x5722, None),
        candidate("/dev/ttyACM0", 0x1A86, 0x5722, None),
    ];
    let selector = DeviceSelector {
        index: 1,
        ..DeviceSelector::default()
    };
    let selection = select_port(&candidates, &selector);
    assert_eq!(selection.port, Some(candidates[0].clone()));
    assert_eq!(
        selection.warnings,
        vec![
            "2 compatible displays found (/dev/ttyACM0, /dev/ttyUSB0): using #1; choose with display.device.serial / port / index"
                .to_string()
        ]
    );
}
