use std::path::PathBuf;

use kurobe::sensors::GpuMetrics;
use kurobe::sensors::disks::{RawDisk, build_disk_metrics, parent_block_device, parse_block_temp};
#[cfg(target_os = "linux")]
use kurobe::sensors::gpu::read_amd_gpu;
use kurobe::sensors::gpu::read_gpu;
use kurobe::sensors::hwmon::{
    HwmonDevice, HwmonTemp, cpu_clock_from_sysfs, cpu_temp_and_power, discover_hwmon,
    parse_freq_input, parse_power_input, parse_temp_input, resolve_cpu_clock,
};
use kurobe::sensors::linux::{LinuxCollector, PollConfig, is_due};
use kurobe::sensors::network::{
    NetIfaceRaw, NetworkRateSampler, choose_interface, is_virtual_interface, list_interfaces,
    read_interface,
};
#[cfg(target_os = "windows")]
use kurobe::sensors::windows::WindowsCollector;
use kurobe::sensors::windows::windows_disk_metrics;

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

#[test]
fn parent_block_device_partition_mapping() {
    assert_eq!(parent_block_device("nvme0n1p1"), "nvme0n1");
    assert_eq!(parent_block_device("mmcblk0p1"), "mmcblk0");
    assert_eq!(parent_block_device("sda1"), "sda");
    assert_eq!(parent_block_device("vda2"), "vda");
    assert_eq!(parent_block_device("hda1"), "hda");
    assert_eq!(parent_block_device("xvda1"), "xvda");
    assert_eq!(parent_block_device("sda"), "sda");
    assert_eq!(parent_block_device("nvme0n1"), "nvme0n1");
    assert_eq!(parent_block_device("mmcblk0"), "mmcblk0");
}

#[cfg(target_os = "linux")]
fn write_block_temp(dir: &std::path::Path, value: &str) {
    use std::fs;
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("temp1_input"), value).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn parse_block_temp_lookup_order() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();

    write_block_temp(&root.join("class/block/sda/device/hwmon/hwmon0"), "bad\n");
    write_block_temp(&root.join("class/block/sda/device/hwmon/hwmon1"), "41000\n");
    write_block_temp(&root.join("class/block/sda/hwmon/hwmon0"), "90000\n");

    write_block_temp(&root.join("class/block/sdb/hwmon/hwmon0"), "bad\n");
    write_block_temp(&root.join("class/block/sdb/hwmon/hwmon1"), "45000\n");

    let nvme_target = root.join("devices/virtual/block/nvme0n1");
    fs::create_dir_all(&nvme_target).unwrap();
    let hwmon0 = root.join("class/hwmon/hwmon0");
    fs::create_dir_all(&hwmon0).unwrap();
    fs::write(hwmon0.join("name"), "nvme\n").unwrap();
    fs::write(hwmon0.join("temp1_input"), "55000\n").unwrap();
    symlink(&nvme_target, hwmon0.join("device")).unwrap();

    let sdc_target = root.join("devices/virtual/block/sdc");
    fs::create_dir_all(&sdc_target).unwrap();
    let hwmon1 = root.join("class/hwmon/hwmon1");
    fs::create_dir_all(&hwmon1).unwrap();
    fs::write(hwmon1.join("name"), "drivetemp\n").unwrap();
    fs::write(hwmon1.join("temp1_input"), "42000\n").unwrap();
    symlink(&sdc_target, hwmon1.join("device")).unwrap();

    assert_eq!(parse_block_temp(root, "sda"), Some(41.0));
    assert_eq!(parse_block_temp(root, "sdb"), Some(45.0));
    assert_eq!(parse_block_temp(root, "nvme0n1"), Some(55.0));
    assert_eq!(parse_block_temp(root, "sdc"), Some(42.0));
    assert_eq!(parse_block_temp(root, "sdd"), None);
}

#[cfg(target_os = "linux")]
#[test]
fn build_disk_metrics_sorted_capped_and_pct() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    write_block_temp(&root.join("class/block/sda/device/hwmon/hwmon0"), "42000\n");

    let mut entries = Vec::new();
    for index in 0..15 {
        entries.push(RawDisk {
            name: format!("a{index:02}"),
            total_bytes: if index == 14 { 0 } else { 100 },
            available_bytes: if index == 14 { 0 } else { 40 },
        });
    }
    entries.push(RawDisk {
        name: "sda1".to_string(),
        total_bytes: 1000,
        available_bytes: 250,
    });
    for index in 0..4 {
        entries.push(RawDisk {
            name: format!("z{index:02}"),
            total_bytes: 100,
            available_bytes: 40,
        });
    }
    assert_eq!(entries.len(), 20);
    entries.reverse();

    let metrics = build_disk_metrics(&entries, root);
    assert_eq!(metrics.len(), 16);
    assert_eq!(metrics[0].name, "a00");
    assert_eq!(metrics[0].total_bytes, 100);
    assert_eq!(metrics[0].used_bytes, 60);
    assert_eq!(metrics[0].used_pct, 60.0);
    assert_eq!(metrics[0].temp_c, None);
    assert_eq!(metrics[14].name, "a14");
    assert_eq!(metrics[14].total_bytes, 0);
    assert_eq!(metrics[14].used_bytes, 0);
    assert_eq!(metrics[14].used_pct, 0.0);
    assert_eq!(metrics[15].name, "sda1");
    assert_eq!(metrics[15].used_bytes, 750);
    assert_eq!(metrics[15].used_pct, 75.0);
    assert_eq!(metrics[15].temp_c, Some(42.0));
    assert!(metrics.iter().all(|metric| metric.name != "z00"));
}

fn net_iface(
    name: &str,
    operstate: &str,
    has_ipv4: bool,
    speed_mbps: Option<u32>,
    rx_bytes: u64,
    tx_bytes: u64,
) -> NetIfaceRaw {
    NetIfaceRaw {
        name: name.to_string(),
        operstate: operstate.to_string(),
        has_ipv4,
        speed_mbps,
        rx_bytes,
        tx_bytes,
        ip: if has_ipv4 {
            Some("192.0.2.1".to_string())
        } else {
            None
        },
    }
}

#[test]
fn virtual_interfaces_detected() {
    for name in [
        "lo", "docker0", "veth123", "virbr0", "br-abcd", "tun0", "tap0", "wg0",
    ] {
        assert!(is_virtual_interface(name), "expected virtual: {name}");
    }
    for name in ["eth0", "enp3s0", "wlan0"] {
        assert!(!is_virtual_interface(name), "expected physical: {name}");
    }
}

#[test]
fn choose_interface_auto_ranking() {
    let candidates = vec![
        net_iface("lo", "unknown", true, Some(100_000), 9000, 9000),
        net_iface("wlan0", "up", true, Some(300), 50, 50),
        net_iface("eth0", "up", true, Some(1000), 100, 100),
        net_iface("wg0", "up", true, Some(10_000), 9999, 9999),
        net_iface("eth1", "up", true, Some(1000), 900, 200),
        net_iface("eth2", "down", true, Some(10_000), 9999, 9999),
    ];
    assert_eq!(choose_interface(&candidates, "auto"), Some(4));
    assert_eq!(choose_interface(&candidates, "lo"), Some(0));
    assert_eq!(choose_interface(&candidates, "eth2"), Some(5));
    assert_eq!(choose_interface(&candidates, "missing"), None);

    let no_ipv4 = vec![
        net_iface("eth0", "up", false, Some(1000), 100, 100),
        net_iface("eth1", "up", false, Some(100), 5000, 5000),
    ];
    assert_eq!(choose_interface(&no_ipv4, "auto"), Some(0));

    let tie = vec![
        net_iface("eth_b", "up", true, None, 10, 10),
        net_iface("eth_a", "up", true, None, 10, 10),
    ];
    assert_eq!(choose_interface(&tie, "auto"), Some(1));

    let none = vec![
        net_iface("lo", "unknown", true, None, 0, 0),
        net_iface("eth0", "down", true, None, 0, 0),
    ];
    assert_eq!(choose_interface(&none, "auto"), None);
}

#[cfg(target_os = "linux")]
#[test]
fn read_interface_parses_sysfs() {
    use std::fs;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();

    let eth0 = root.join("class/net/eth0");
    fs::create_dir_all(eth0.join("statistics")).unwrap();
    fs::write(eth0.join("operstate"), "up\n").unwrap();
    fs::write(eth0.join("speed"), "1000\n").unwrap();
    fs::write(eth0.join("statistics/rx_bytes"), "12345\n").unwrap();
    fs::write(eth0.join("statistics/tx_bytes"), "6789\n").unwrap();
    let raw = read_interface(root, "eth0", Some("192.0.2.5".to_string())).unwrap();
    assert_eq!(
        raw,
        NetIfaceRaw {
            name: "eth0".to_string(),
            operstate: "up".to_string(),
            has_ipv4: true,
            speed_mbps: Some(1000),
            rx_bytes: 12345,
            tx_bytes: 6789,
            ip: Some("192.0.2.5".to_string()),
        }
    );

    let eth1 = root.join("class/net/eth1");
    fs::create_dir_all(eth1.join("statistics")).unwrap();
    fs::write(eth1.join("speed"), "-1\n").unwrap();
    fs::write(eth1.join("statistics/rx_bytes"), "bad\n").unwrap();
    let raw = read_interface(root, "eth1", None).unwrap();
    assert_eq!(
        raw,
        NetIfaceRaw {
            name: "eth1".to_string(),
            operstate: "unknown".to_string(),
            has_ipv4: false,
            speed_mbps: None,
            rx_bytes: 0,
            tx_bytes: 0,
            ip: None,
        }
    );

    assert_eq!(
        list_interfaces(root),
        vec!["eth0".to_string(), "eth1".to_string()]
    );
    assert!(read_interface(root, "eth9", None).is_none());
}

#[test]
fn network_rate_sampler_delta_history_and_limit() {
    let mut sampler = NetworkRateSampler::new();
    let first = sampler.update(1000, &net_iface("eth0", "up", true, Some(1000), 1000, 500));
    assert_eq!(first.iface, "eth0");
    assert_eq!(first.speed_mbps, Some(1000));
    assert_eq!(first.down_bps, 0.0);
    assert_eq!(first.up_bps, 0.0);
    assert_eq!(first.down_hist, vec![0.0]);
    assert_eq!(first.up_hist, vec![0.0]);

    let second = sampler.update(2000, &net_iface("eth0", "up", true, Some(1000), 3000, 700));
    assert_eq!(second.down_bps, 2000.0);
    assert_eq!(second.up_bps, 200.0);
    assert_eq!(second.down_hist, vec![0.0, 2000.0]);
    assert_eq!(second.up_hist, vec![0.0, 200.0]);

    let mut sampler = NetworkRateSampler::new();
    let mut last = None;
    for index in 0..70u64 {
        let now = 1000 + index * 1000;
        let raw = net_iface("eth0", "up", true, Some(1000), index * 1000, index * 500);
        last = Some(sampler.update(now, &raw));
    }
    let last = last.unwrap();
    assert_eq!(last.down_hist.len(), 60);
    assert_eq!(last.up_hist.len(), 60);
    assert_eq!(last.down_hist[0], 1000.0);
    assert_eq!(last.down_hist[59], 1000.0);
    assert_eq!(last.up_hist[0], 500.0);
    assert_eq!(last.up_hist[59], 500.0);

    let changed = sampler.update(
        200_000,
        &net_iface("eth1", "up", true, Some(100), 5000, 5000),
    );
    assert_eq!(changed.iface, "eth1");
    assert_eq!(changed.rx_bytes, 5000);
    assert_eq!(changed.down_bps, 0.0);
    assert_eq!(changed.up_bps, 0.0);
    assert_eq!(changed.down_hist, vec![0.0]);
    assert_eq!(changed.up_hist, vec![0.0]);

    let after_change = sampler.update(
        201_000,
        &net_iface("eth1", "up", true, Some(100), 7000, 5500),
    );
    assert_eq!(after_change.down_bps, 2000.0);
    assert_eq!(after_change.up_bps, 500.0);

    let stalled = sampler.update(
        201_000,
        &net_iface("eth1", "up", true, Some(100), 7000, 5500),
    );
    assert_eq!(stalled.down_bps, 0.0);
    assert_eq!(stalled.up_bps, 0.0);
}

#[cfg(target_os = "linux")]
#[test]
fn amd_gpu_fixture_metrics() {
    use std::fs;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let device = root.join("class/drm/card0/device");
    fs::create_dir_all(device.join("hwmon/hwmon0")).unwrap();
    fs::write(device.join("gpu_busy_percent"), "37\n").unwrap();
    fs::write(device.join("mem_info_vram_used"), "4294967296\n").unwrap();
    fs::write(device.join("mem_info_vram_total"), "8589934592\n").unwrap();
    fs::write(device.join("hwmon/hwmon0/temp1_input"), "55000\n").unwrap();
    fs::write(device.join("hwmon/hwmon0/power1_average"), "120000000\n").unwrap();
    fs::write(device.join("hwmon/hwmon0/freq1_input"), "1800000000\n").unwrap();
    fs::write(device.join("uevent"), "DRIVER=amdgpu\n").unwrap();
    assert_eq!(
        read_amd_gpu(root),
        Some(GpuMetrics {
            name: "amdgpu".to_string(),
            load_pct: Some(37.0),
            temp_c: Some(55.0),
            vram_used_gib: Some(4.0),
            vram_total_gib: Some(8.0),
            vram_pct: Some(50.0),
            power_w: Some(120.0),
            clock_mhz: Some(1800.0),
        })
    );

    let empty = tempfile::tempdir().unwrap();
    let device = empty.path().join("class/drm/card0/device");
    fs::create_dir_all(&device).unwrap();
    fs::write(device.join("gpu_busy_percent"), "bad\n").unwrap();
    fs::write(device.join("uevent"), "DRIVER=amdgpu\n").unwrap();
    assert_eq!(read_amd_gpu(empty.path()), None);
}

#[test]
fn gpu_missing_returns_none() {
    let fixture = tempfile::tempdir().unwrap();
    assert_eq!(read_gpu(fixture.path()), None);
}

#[test]
fn poll_config_defaults_match_documented_values() {
    let config = PollConfig::default();
    assert_eq!(config.fast_s, 1.0);
    assert_eq!(config.storage_s, 10.0);
    assert_eq!(config.procs_s, 3.0);
    assert_eq!(config.network_interface, "auto");
}

#[test]
fn is_due_cadence_checks() {
    assert!(is_due(None, 0, 1.0));
    assert!(is_due(Some(1000), 2250, 1.25));
    assert!(!is_due(Some(1000), 2249, 1.25));
    assert!(is_due(Some(1000), 1000, 0.0));
    assert!(is_due(Some(1000), 1000, -1.0));
    assert!(!is_due(Some(0), 999, 1.0));
    assert!(is_due(Some(0), 1000, 1.0));
}

#[test]
fn linux_collector_tolerates_missing_proc_files() {
    let proc_dir = tempfile::tempdir().unwrap();
    let sys_dir = tempfile::tempdir().unwrap();
    let mut collector = LinuxCollector::new(
        proc_dir.path().to_path_buf(),
        sys_dir.path().to_path_buf(),
        PollConfig::default(),
    );
    let snapshot = collector.collect(12_345);
    assert_eq!(snapshot.captured_at_ms, 12_345);
    assert_eq!(snapshot.cpu.name, "CPU");
    assert_eq!(snapshot.cpu.load_pct, 0.0);
    assert!(snapshot.cpu.threads.is_empty());
    assert_eq!(snapshot.cpu.temp_c, None);
    assert_eq!(snapshot.cpu.temp_max_c, None);
    assert_eq!(snapshot.cpu.clock_ghz, None);
    assert_eq!(snapshot.cpu.power_w, None);
    assert_eq!(snapshot.memory.total_bytes, 0);
    assert_eq!(snapshot.memory.pct, 0.0);
    assert_eq!(snapshot.network.iface, "none");
    assert_eq!(snapshot.gpu, None);
    assert_eq!(snapshot.system.uptime_s, 0);
    assert_eq!(snapshot.system.load_avg, [0.0, 0.0, 0.0]);
    assert!(snapshot.system.now_unix > 0);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_collector_live_invariants() {
    let mut collector = LinuxCollector::new(
        PathBuf::from("/proc"),
        PathBuf::from("/sys"),
        PollConfig::default(),
    );
    let first = collector.collect(1_000);
    assert!(first.memory.total_bytes > 0);
    assert!((0.0..=100.0).contains(&first.cpu.load_pct));
    assert!(!first.cpu.threads.is_empty());
    assert!(first.cpu.threads.iter().all(|value| value.is_finite()));
    assert!(first.system.now_unix > 0);

    let second = collector.collect(2_000);
    assert!(second.memory.total_bytes > 0);
    assert!(second.cpu.load_pct.is_finite());
    assert!((0.0..=100.0).contains(&second.cpu.load_pct));
    assert!(!second.cpu.threads.is_empty());
    assert!(second.cpu.threads.iter().all(|value| value.is_finite()));
    assert!(second.memory.pct.is_finite());
    assert!(second.system.load_avg.iter().all(|value| value.is_finite()));
    assert!(second.system.now_unix > 0);
}

#[test]
fn windows_disk_metrics_sort_cap_and_pct() {
    let mut entries = Vec::new();
    for index in (1..=18).rev() {
        entries.push((format!("disk{index:02}"), 100, 40));
    }
    entries.push(("disk00".to_string(), 1000, 250));
    entries.push(("disk01".to_string(), 999, 0));
    entries.push(("zzz".to_string(), 100, 10));
    let metrics = windows_disk_metrics(&entries);
    assert_eq!(metrics.len(), 16);
    assert_eq!(metrics[0].name, "disk00");
    assert_eq!(metrics[0].total_bytes, 1000);
    assert_eq!(metrics[0].used_bytes, 750);
    assert_eq!(metrics[0].used_pct, 75.0);
    assert_eq!(metrics[0].temp_c, None);
    assert_eq!(metrics[1].name, "disk01");
    assert_eq!(metrics[1].total_bytes, 100);
    assert_eq!(metrics[1].used_bytes, 60);
    assert_eq!(metrics[1].used_pct, 60.0);
    assert_eq!(metrics[15].name, "disk15");
    assert!(metrics.iter().all(|metric| metric.temp_c.is_none()));
    assert!(
        metrics
            .iter()
            .all(|metric| metric.name != "disk16" && metric.name != "zzz")
    );
    assert!(
        metrics
            .iter()
            .all(|metric| (0.0..=100.0).contains(&metric.used_pct))
    );
}

#[cfg(target_os = "windows")]
#[test]
fn windows_collector_live_invariants() {
    let mut collector = WindowsCollector::new(PollConfig::default());
    let first = collector.collect(1_000);
    assert!(first.memory.total_bytes > 0);
    assert!((0.0..=100.0).contains(&first.cpu.load_pct));
    assert!(!first.cpu.threads.is_empty());
    assert!(first.system.now_unix > 0);
    assert_eq!(first.cpu.temp_c, None);
    assert_eq!(first.cpu.power_w, None);

    let second = collector.collect(2_000);
    assert!(second.memory.total_bytes > 0);
    assert!(second.cpu.load_pct.is_finite());
    assert!((0.0..=100.0).contains(&second.cpu.load_pct));
    assert!(!second.cpu.threads.is_empty());
    assert!(second.cpu.threads.iter().all(|value| value.is_finite()));
    assert!(second.system.now_unix > 0);
    assert_eq!(second.cpu.temp_c, None);
    assert_eq!(second.cpu.power_w, None);
}
