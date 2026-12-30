use kurobe::sensors::{
    DiskMetrics, MetricValue, NetworkMetrics, Snapshot, SystemMetrics, bytes_to_gib, format_rate,
    format_uptime,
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
