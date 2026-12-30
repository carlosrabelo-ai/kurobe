use std::path::PathBuf;

use kurobe::sensors::hwmon::{
    HwmonDevice, HwmonTemp, cpu_clock_from_sysfs, cpu_temp_and_power, discover_hwmon,
    parse_freq_input, parse_power_input, parse_temp_input, resolve_cpu_clock,
};

fn temp(label: Option<&str>, c: f64) -> HwmonTemp {
    HwmonTemp {
        label: label.map(str::to_string),
        c,
    }
}

fn device(name: &str, temps: Vec<HwmonTemp>, power_w: Option<f64>) -> HwmonDevice {
    HwmonDevice {
        path: PathBuf::from(name),
        name: name.to_string(),
        temps,
        power_w,
        freq_mhz: None,
    }
}

#[test]
fn hwmon_parser_conversions() {
    assert_eq!(parse_temp_input("62500"), Ok(62.5));
    assert!((parse_power_input("12345678").unwrap() - 12.345678).abs() < 1e-12);
    assert_eq!(parse_freq_input("3800000000"), Ok(3800.0));

    assert_eq!(
        parse_temp_input(" hot ").unwrap_err(),
        "invalid hwmon temperature: hot"
    );
    assert_eq!(
        parse_power_input("bad").unwrap_err(),
        "invalid hwmon power: bad"
    );
    assert_eq!(
        parse_freq_input("bad").unwrap_err(),
        "invalid hwmon frequency: bad"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn hwmon_discovery_reads_labels_power_freq() {
    use std::fs;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();

    let hwmon0 = root.join("hwmon0");
    fs::create_dir_all(&hwmon0).unwrap();
    fs::write(hwmon0.join("name"), "coretemp\n").unwrap();
    fs::write(hwmon0.join("temp2_input"), "42000\n").unwrap();
    fs::write(hwmon0.join("temp2_label"), "Core 0\n").unwrap();
    fs::write(hwmon0.join("temp1_input"), "40000\n").unwrap();
    fs::write(hwmon0.join("temp1_label"), "Package id 0\n").unwrap();
    fs::write(hwmon0.join("temp3_input"), "bad\n").unwrap();
    fs::write(hwmon0.join("power1_average"), "bad\n").unwrap();
    fs::write(hwmon0.join("power2_average"), "2500000\n").unwrap();
    fs::write(hwmon0.join("freq1_input"), "bad\n").unwrap();
    fs::write(hwmon0.join("freq2_input"), "3000000000\n").unwrap();

    let hwmon1 = root.join("hwmon1");
    fs::create_dir_all(&hwmon1).unwrap();
    fs::write(hwmon1.join("name"), "k10temp\n").unwrap();
    fs::write(hwmon1.join("temp2_input"), "55000\n").unwrap();
    fs::write(hwmon1.join("temp2_label"), "Tctl\n").unwrap();
    fs::write(hwmon1.join("temp1_input"), "45000\n").unwrap();
    fs::write(hwmon1.join("temp1_label"), "\n").unwrap();
    fs::write(hwmon1.join("power0_input"), "9000000\n").unwrap();
    fs::write(hwmon1.join("power1_average"), "1500000\n").unwrap();
    fs::write(hwmon1.join("freq1_input"), "3800000000\n").unwrap();
    fs::write(hwmon1.join("freq2_input"), "2000000000\n").unwrap();

    let skipped = root.join("hwmon2");
    fs::create_dir_all(&skipped).unwrap();
    fs::write(skipped.join("name"), "\n").unwrap();

    let devices = discover_hwmon(root);
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].path, hwmon0);
    assert_eq!(devices[0].name, "coretemp");
    assert_eq!(
        devices[0].temps,
        vec![temp(Some("Package id 0"), 40.0), temp(Some("Core 0"), 42.0),]
    );
    assert_eq!(devices[0].power_w, Some(2.5));
    assert_eq!(devices[0].freq_mhz, Some(3000.0));

    assert_eq!(devices[1].path, hwmon1);
    assert_eq!(devices[1].name, "k10temp");
    assert_eq!(
        devices[1].temps,
        vec![temp(None, 45.0), temp(Some("Tctl"), 55.0)]
    );
    assert_eq!(devices[1].power_w, Some(1.5));
    assert_eq!(devices[1].freq_mhz, Some(3800.0));
}

#[test]
fn cpu_temp_and_power_prefers_package_then_tctl_then_max() {
    let devices = vec![
        device(
            "coretemp",
            vec![temp(Some("Core 0"), 50.0), temp(Some("Package id 0"), 65.0)],
            Some(10.0),
        ),
        device("amdgpu", vec![temp(Some("edge"), 99.0)], Some(99.0)),
        device(
            "k10temp",
            vec![temp(Some("Tdie"), 72.0), temp(Some("Tctl"), 70.0)],
            Some(20.0),
        ),
    ];
    assert_eq!(
        cpu_temp_and_power(&devices),
        (Some(65.0), Some(72.0), Some(10.0))
    );

    let tctl = vec![device(
        "k10temp",
        vec![temp(Some("Tdie"), 72.0), temp(Some("Tctl"), 70.0)],
        None,
    )];
    assert_eq!(cpu_temp_and_power(&tctl), (Some(70.0), Some(72.0), None));

    let fallback = vec![device(
        "CoreTemp",
        vec![temp(Some("Core 0"), 55.0), temp(None, 60.0)],
        None,
    )];
    assert_eq!(
        cpu_temp_and_power(&fallback),
        (Some(60.0), Some(60.0), None)
    );

    let empty = vec![
        device("coretemp", Vec::new(), None),
        device("fan1", vec![temp(None, 99.0)], Some(5.0)),
    ];
    assert_eq!(cpu_temp_and_power(&empty), (None, None, None));
}

#[cfg(target_os = "linux")]
#[test]
fn cpu_clock_from_sysfs_max_and_cpuinfo_fallback() {
    use std::fs;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let cpu_root = root.join("devices").join("system").join("cpu");

    let cpu0 = cpu_root.join("cpu0").join("cpufreq");
    fs::create_dir_all(&cpu0).unwrap();
    fs::write(cpu0.join("scaling_cur_freq"), "2400000\n").unwrap();

    let cpu1 = cpu_root.join("cpu1").join("cpufreq");
    fs::create_dir_all(&cpu1).unwrap();
    fs::write(cpu1.join("scaling_cur_freq"), "bad\n").unwrap();
    fs::write(cpu1.join("cpuinfo_cur_freq"), "3200000\n").unwrap();

    let cpu2 = cpu_root.join("cpu2").join("cpufreq");
    fs::create_dir_all(&cpu2).unwrap();
    fs::write(cpu2.join("scaling_cur_freq"), "4500000\n").unwrap();

    fs::create_dir_all(cpu_root.join("cpu3")).unwrap();
    assert_eq!(cpu_clock_from_sysfs(root), Some(4.5));
    assert_eq!(resolve_cpu_clock(root, "cpu MHz : 2000.0\n"), Some(4.5));

    let fallback = tempfile::tempdir().unwrap();
    let fb_cpufreq = fallback
        .path()
        .join("devices")
        .join("system")
        .join("cpu")
        .join("cpu0")
        .join("cpufreq");
    fs::create_dir_all(&fb_cpufreq).unwrap();
    fs::write(fb_cpufreq.join("scaling_cur_freq"), "bad\n").unwrap();
    fs::write(fb_cpufreq.join("cpuinfo_cur_freq"), "3200000\n").unwrap();
    assert_eq!(cpu_clock_from_sysfs(fallback.path()), Some(3.2));

    let missing = tempfile::tempdir().unwrap();
    assert_eq!(cpu_clock_from_sysfs(missing.path()), None);
    let from_cpuinfo = resolve_cpu_clock(missing.path(), "cpu MHz : 3650.5\n").unwrap();
    assert!((from_cpuinfo - 3.6505).abs() < 1e-12);
    assert_eq!(resolve_cpu_clock(missing.path(), "processor : 0\n"), None);
}
