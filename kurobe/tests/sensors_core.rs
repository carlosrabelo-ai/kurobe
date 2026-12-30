use kurobe::sensors::mock::mock_snapshot;
use kurobe::sensors::procfs::{
    CpuLoadSampler, CpuTimes, MemInfo, ProcStat, memory_metrics, parse_cpuinfo_mhz,
    parse_cpuinfo_name, parse_meminfo, parse_proc_stat,
};
use kurobe::sensors::{
    DiskMetrics, KNOWN_KEYS, MetricValue, NetworkMetrics, Snapshot, SystemMetrics, bytes_to_gib,
    format_rate, format_uptime,
};

fn object_field<'a>(value: &'a MetricValue, key: &str) -> Option<&'a MetricValue> {
    match value {
        MetricValue::Object(fields) => fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value),
        _ => None,
    }
}

#[test]
fn format_rate_tiers() {
    assert_eq!(format_rate(0.0), "0 B/s");
    assert_eq!(format_rate(1536.0), "1.5 KB/s");
    assert_eq!(format_rate(5_242_880.0), "5.0 MB/s");
    assert_eq!(format_rate(2.0 * 1024.0 * 1024.0 * 1024.0), "2.0 GB/s");
    assert_eq!(format_rate(-1500.0), "0 B/s");
}

#[test]
fn format_uptime_tiers() {
    assert_eq!(format_uptime(59), "59s");
    assert_eq!(format_uptime(65), "1m 5s");
    assert_eq!(format_uptime(3_725), "1h 2m");
    assert_eq!(format_uptime(90_061), "1d 1h 1m");
}

#[test]
fn bytes_to_gib_conversion() {
    assert_eq!(bytes_to_gib(1u64 << 30), 1.0);
    assert_eq!(bytes_to_gib(0), 0.0);
}

#[test]
fn disks_metric_objects_expose_expected_fields() {
    let gib = 1u64 << 30;
    let snapshot = Snapshot {
        disks: vec![
            DiskMetrics {
                name: "nvme0n1".to_string(),
                temp_c: Some(40.0),
                total_bytes: 4 * gib,
                used_bytes: gib,
                used_pct: 25.0,
            },
            DiskMetrics {
                name: "sda".to_string(),
                temp_c: None,
                total_bytes: 2 * gib,
                used_bytes: gib,
                used_pct: 50.0,
            },
            DiskMetrics {
                name: "sdb".to_string(),
                temp_c: Some(55.0),
                total_bytes: 8 * gib,
                used_bytes: 2 * gib,
                used_pct: 25.0,
            },
        ],
        ..Snapshot::default()
    };
    assert_eq!(snapshot.get("disk_count"), MetricValue::Int(3));
    assert_eq!(
        snapshot.get("disk_temps"),
        MetricValue::List(vec![MetricValue::Float(40.0), MetricValue::Float(55.0)])
    );
    assert_eq!(snapshot.get("disk_temp_max"), MetricValue::Float(55.0));

    let MetricValue::List(objects) = snapshot.get("disks") else {
        panic!("disks must resolve to a list");
    };
    assert_eq!(objects.len(), 3);
    assert_eq!(
        object_field(&objects[0], "name"),
        Some(&MetricValue::Str("nvme0n1".to_string()))
    );
    assert_eq!(
        object_field(&objects[0], "temp"),
        Some(&MetricValue::Float(40.0))
    );
    assert_eq!(
        object_field(&objects[0], "used_pct"),
        Some(&MetricValue::Float(25.0))
    );
    assert_eq!(
        object_field(&objects[0], "used_gb"),
        Some(&MetricValue::Float(bytes_to_gib(gib)))
    );
    assert_eq!(
        object_field(&objects[0], "total_gb"),
        Some(&MetricValue::Float(bytes_to_gib(4 * gib)))
    );
    assert_eq!(
        object_field(&objects[1], "temp"),
        Some(&MetricValue::Unavailable)
    );
}

#[test]
fn net_pct_uses_link_speed_or_100mbit_fallback() {
    let snapshot = Snapshot {
        network: NetworkMetrics {
            speed_mbps: Some(1000),
            down_bps: 62_500_000.0,
            up_bps: 200_000_000.0,
            ..NetworkMetrics::default()
        },
        ..Snapshot::default()
    };
    assert_eq!(snapshot.get("net_down_pct"), MetricValue::Float(50.0));
    assert_eq!(snapshot.get("net_up_pct"), MetricValue::Float(100.0));

    let snapshot = Snapshot {
        network: NetworkMetrics {
            speed_mbps: None,
            down_bps: 6_250_000.0,
            up_bps: 25_000_000.0,
            ..NetworkMetrics::default()
        },
        ..Snapshot::default()
    };
    assert_eq!(snapshot.get("net_down_pct"), MetricValue::Float(50.0));
    assert_eq!(snapshot.get("net_up_pct"), MetricValue::Float(100.0));

    let snapshot = Snapshot {
        network: NetworkMetrics {
            speed_mbps: Some(0),
            down_bps: -100.0,
            up_bps: 0.0,
            ..NetworkMetrics::default()
        },
        ..Snapshot::default()
    };
    assert_eq!(snapshot.get("net_down_pct"), MetricValue::Float(0.0));
    assert_eq!(snapshot.get("net_up_pct"), MetricValue::Float(0.0));
}

#[test]
fn unknown_key_and_invalid_timestamp_are_unavailable() {
    let snapshot = Snapshot {
        system: SystemMetrics {
            now_unix: u64::MAX,
            ..SystemMetrics::default()
        },
        ..Snapshot::default()
    };
    assert_eq!(snapshot.get("not_a_key"), MetricValue::Unavailable);
    assert_eq!(snapshot.get("time"), MetricValue::Unavailable);
    assert_eq!(snapshot.get("time_s"), MetricValue::Unavailable);
    assert_eq!(snapshot.get("date"), MetricValue::Unavailable);
}

#[test]
fn known_keys_are_all_resolvable() {
    let snapshot = mock_snapshot(0);
    for key in KNOWN_KEYS {
        let value = snapshot.get(key);
        assert_ne!(value, MetricValue::Unavailable, "key {key} was Unavailable");
        match *key {
            "cpu_name" | "gpu_name" | "net_iface" | "net_ip" | "net_down_str" | "net_up_str"
            | "time" | "time_s" | "date" | "uptime_str" => {
                assert!(matches!(value, MetricValue::Str(_)), "key {key}");
            }
            "cpu_threads" | "disks" | "disk_temps" | "net_down_hist" | "net_up_hist"
            | "proc_cpu" | "proc_mem" => {
                assert!(matches!(value, MetricValue::List(_)), "key {key}");
            }
            "disk_count" | "net_speed" | "uptime" | "sys_procs" => {
                assert!(matches!(value, MetricValue::Int(_)), "key {key}");
            }
            _ => {
                assert!(matches!(value, MetricValue::Float(_)), "key {key}");
            }
        }
    }
}

#[test]
fn mock_snapshot_is_deterministic_and_complete() {
    let first = mock_snapshot(12);
    let second = mock_snapshot(12);
    assert_eq!(first, second);
    assert_ne!(first, mock_snapshot(13));
    assert_eq!(first.captured_at_ms, 12_000);
    assert_eq!(first.cpu.name, "Mock CPU");
    assert_eq!(first.cpu.threads.len(), 16);
    assert!(first.cpu.temp_c.is_some());
    assert!(first.cpu.temp_max_c.is_some());
    assert!(first.cpu.clock_ghz.is_some());
    assert!(first.cpu.power_w.is_some());

    let gpu = first.gpu.as_ref().expect("mock snapshot includes gpu");
    assert_eq!(gpu.name, "Mock GPU");
    assert!(gpu.load_pct.is_some());
    assert!(gpu.temp_c.is_some());
    assert!(gpu.vram_used_gib.is_some());
    assert_eq!(gpu.vram_total_gib, Some(8.0));
    assert!(gpu.vram_pct.is_some());
    assert!(gpu.power_w.is_some());
    assert!(gpu.clock_mhz.is_some());

    assert_eq!(first.memory.total_bytes, 32u64 << 30);
    assert_eq!(first.memory.swap_total_bytes, 8u64 << 30);
    assert!(first.memory.swap_used_bytes > 0);
    assert_eq!(first.disks.len(), 2);
    assert_eq!(first.disks[0].name, "nvme0n1");
    assert_eq!(first.disks[1].name, "sda");
    assert_eq!(first.network.iface, "mock0");
    assert!(first.network.ip.is_some());
    assert_eq!(first.network.speed_mbps, Some(1000));
    assert_eq!(first.network.down_hist.len(), 60);
    assert_eq!(first.network.up_hist.len(), 60);
    assert_eq!(first.system.procs, 200);
    assert_eq!(first.system.proc_cpu.len(), 3);
    assert_eq!(first.system.proc_mem.len(), 3);
    assert!(!first.system.proc_cpu.is_empty());
    assert!(!first.system.proc_mem.is_empty());
}

#[test]
fn mock_percentages_stay_in_range() {
    let in_range = |value: f64| (0.0..=100.0).contains(&value);
    for frame in 0..=100u64 {
        let snapshot = mock_snapshot(frame);
        assert!(in_range(snapshot.cpu.load_pct));
        assert!(snapshot.cpu.threads.iter().all(|&value| in_range(value)));
        let gpu = snapshot.gpu.as_ref().unwrap();
        assert!(in_range(gpu.load_pct.unwrap()));
        assert!(in_range(gpu.vram_pct.unwrap()));
        assert!(in_range(snapshot.memory.pct));
        assert!(in_range(snapshot.memory.swap_pct));
        assert!(snapshot.disks.iter().all(|disk| in_range(disk.used_pct)));
    }
}

#[test]
fn mock_time_keys_have_expected_shape() {
    let snapshot = mock_snapshot(0);
    let MetricValue::Str(time) = snapshot.get("time") else {
        panic!("time must be a string");
    };
    assert_eq!(time.len(), 5);
    assert_eq!(time.as_bytes()[2], b':');

    let MetricValue::Str(time_s) = snapshot.get("time_s") else {
        panic!("time_s must be a string");
    };
    assert_eq!(time_s.len(), 8);
    assert_eq!(time_s.as_bytes()[2], b':');
    assert_eq!(time_s.as_bytes()[5], b':');

    let MetricValue::Str(date) = snapshot.get("date") else {
        panic!("date must be a string");
    };
    assert_eq!(date.len(), 10);
    assert_eq!(date.as_bytes()[4], b'-');
    assert_eq!(date.as_bytes()[7], b'-');
}

#[test]
fn missing_gpu_keys_are_unavailable() {
    let snapshot = Snapshot {
        gpu: None,
        ..Snapshot::default()
    };
    let gpu_keys: Vec<&str> = KNOWN_KEYS
        .iter()
        .copied()
        .filter(|key| key.starts_with("gpu_"))
        .collect();
    assert_eq!(gpu_keys.len(), 8);
    for key in gpu_keys {
        assert_eq!(snapshot.get(key), MetricValue::Unavailable, "key {key}");
    }
}

#[test]
fn parse_proc_stat_global_and_per_cpu() {
    let fixture = "\
cpu  100 20 30 400 5 6 7 8 13 14
cpu0 50 10 15 200 2 3 4 5 6 7
cpu1 30 5 10 100 1 2 3 2 4 3
cpu3 20 5 5 100 2 1 0 1 3 4
intr 123
ctxt 456
";
    let stat = parse_proc_stat(fixture).unwrap();
    assert_eq!(
        stat.global,
        CpuTimes {
            user: 100,
            nice: 20,
            system: 30,
            idle: 400,
            iowait: 5,
            irq: 6,
            softirq: 7,
            steal: 8,
            guest: 13,
            guest_nice: 14,
        }
    );
    assert_eq!(stat.global.total(), 576);
    assert_eq!(stat.global.idle_total(), 405);
    assert_eq!(stat.per_cpu.len(), 3);
    assert_eq!(
        stat.per_cpu[0],
        CpuTimes {
            user: 50,
            nice: 10,
            system: 15,
            idle: 200,
            iowait: 2,
            irq: 3,
            softirq: 4,
            steal: 5,
            guest: 6,
            guest_nice: 7,
        }
    );
    assert_eq!(stat.per_cpu[1].user, 30);
    assert_eq!(stat.per_cpu[1].idle, 100);
    assert_eq!(stat.per_cpu[2].user, 20);
    assert_eq!(stat.per_cpu[2].idle, 100);

    let error = parse_proc_stat("cpu0 1 2 3 4\nintr 0\n").unwrap_err();
    assert_eq!(error, "missing global cpu line in /proc/stat");
    let error = parse_proc_stat("cpu 1 2 x 4\n").unwrap_err();
    assert_eq!(error, "invalid /proc/stat line: cpu 1 2 x 4");
    let error = parse_proc_stat("cpu 1 2 3\n").unwrap_err();
    assert_eq!(error, "invalid /proc/stat line: cpu 1 2 3");
}

#[test]
fn cpu_load_sampler_first_sample_zero_then_delta() {
    let times = |user: u64, idle: u64| CpuTimes {
        user,
        idle,
        ..CpuTimes::default()
    };
    let mut sampler = CpuLoadSampler::new();
    let first = sampler.update(ProcStat {
        global: times(100, 900),
        per_cpu: vec![times(50, 450), times(50, 450)],
    });
    assert_eq!(first.load_pct, 0.0);
    assert_eq!(first.threads, vec![0.0, 0.0]);

    let second_proc = ProcStat {
        global: times(400, 2200),
        per_cpu: vec![times(150, 850), times(50, 450), times(30, 170)],
    };
    let second = sampler.update(second_proc.clone());
    assert_eq!(second.load_pct, 18.75);
    assert_eq!(second.threads, vec![20.0, 0.0, 0.0]);

    let third = sampler.update(second_proc);
    assert_eq!(third.load_pct, 0.0);
    assert_eq!(third.threads, vec![0.0, 0.0, 0.0]);
}

#[test]
fn parse_cpuinfo_name_first_nonempty_and_fallback() {
    let fixture = "\
processor\t: 0
model name\t:
model name\t:  AMD Ryzen 7
vendor_id\t: AuthenticAMD
model name\t: Second Name
";
    assert_eq!(parse_cpuinfo_name(fixture), Some("AMD Ryzen 7".to_string()));
    assert_eq!(
        parse_cpuinfo_name("processor : 0\nvendor_id : AuthenticAMD\n"),
        None
    );
}

#[test]
fn parse_cpuinfo_mhz_max_across_cores_and_invalid_lines() {
    let fixture = "\
processor : 0
cpu MHz\t\t: 2400.000
processor : 1
cpu MHz : 3650.5
processor : 2
cpu MHz : not-a-number
processor : 3
cpu MHz : 1800.0
";
    let mhz = parse_cpuinfo_mhz(fixture).expect("valid cpu MHz lines");
    assert!((mhz - 3.6505).abs() < 1e-12);
    assert_eq!(
        parse_cpuinfo_mhz("processor : 0\nmodel name : No MHz\n"),
        None
    );
}

#[test]
fn parse_meminfo_reads_kib_and_available_fallback() {
    let fixture = "\
MemTotal:       16384000 kB
MemFree:         1048576 kB
MemAvailable:    8388608 kB
Buffers:          262144 kB
Cached:          2097152 kB
SwapTotal:       2097152 kB
SwapFree:        1048576 kB
";
    let info = parse_meminfo(fixture).unwrap();
    assert_eq!(
        info,
        MemInfo {
            total_bytes: 16_777_216_000,
            available_bytes: 8_589_934_592,
            swap_total_bytes: 2_147_483_648,
            swap_free_bytes: 1_073_741_824,
        }
    );

    let fallback = parse_meminfo(
        "\
MemTotal: 1024 kB
MemFree: 100 kB
Buffers: 50 kB
Cached: 200 kB
",
    )
    .unwrap();
    assert_eq!(
        fallback,
        MemInfo {
            total_bytes: 1_048_576,
            available_bytes: 358_400,
            swap_total_bytes: 0,
            swap_free_bytes: 0,
        }
    );

    let error = parse_meminfo("MemFree: 100 kB\n").unwrap_err();
    assert_eq!(error, "missing MemTotal in /proc/meminfo");
    let error = parse_meminfo("MemTotal: lots kB\n").unwrap_err();
    assert_eq!(error, "invalid /proc/meminfo line: MemTotal: lots kB");
}

#[test]
fn memory_metrics_pct_calculation() {
    let metrics = memory_metrics(&MemInfo {
        total_bytes: 1000,
        available_bytes: 250,
        swap_total_bytes: 200,
        swap_free_bytes: 50,
    });
    assert_eq!(metrics.total_bytes, 1000);
    assert_eq!(metrics.used_bytes, 750);
    assert_eq!(metrics.avail_bytes, 250);
    assert_eq!(metrics.pct, 75.0);
    assert_eq!(metrics.swap_total_bytes, 200);
    assert_eq!(metrics.swap_used_bytes, 150);
    assert_eq!(metrics.swap_pct, 75.0);

    let zero = memory_metrics(&MemInfo::default());
    assert_eq!(zero.used_bytes, 0);
    assert_eq!(zero.pct, 0.0);
    assert_eq!(zero.swap_used_bytes, 0);
    assert_eq!(zero.swap_pct, 0.0);
}
