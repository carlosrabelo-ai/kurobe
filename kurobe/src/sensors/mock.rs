use crate::sensors::{
    CpuMetrics, DiskMetrics, GpuMetrics, MemoryMetrics, NetworkMetrics, ProcMetric, Snapshot,
    SystemMetrics,
};

fn clamp_pct(value: f64) -> f64 {
    value.clamp(0.0, 100.0)
}

pub fn mock_snapshot(frame: u64) -> Snapshot {
    let f = frame as f64;
    let captured_at_ms = frame.saturating_mul(1_000);

    let cpu_temp = 58.0 + 8.0 * (f * 0.15).sin();
    let cpu = CpuMetrics {
        name: "Mock CPU".to_string(),
        load_pct: clamp_pct(35.0 + 20.0 * (f * 0.25).sin()),
        threads: (0..16)
            .map(|index| clamp_pct(30.0 + 25.0 * (f * 0.25 + index as f64 * 0.7).sin()))
            .collect(),
        temp_c: Some(cpu_temp),
        temp_max_c: Some(cpu_temp + 3.0),
        clock_ghz: Some(3.8 + 0.4 * (f * 0.20).sin()),
        power_w: Some(65.0 + 15.0 * (f * 0.20).sin()),
    };

    let gpu_total = 8.0;
    let gpu_used = 4.0 + 2.0 * (f * 0.10).sin();
    let gpu = GpuMetrics {
        name: "Mock GPU".to_string(),
        load_pct: Some(clamp_pct(45.0 + 20.0 * (f * 0.20 + 1.0).sin())),
        temp_c: Some(62.0 + 10.0 * (f * 0.18 + 0.5).sin()),
        vram_used_gib: Some(gpu_used),
        vram_total_gib: Some(gpu_total),
        vram_pct: Some(clamp_pct(gpu_used / gpu_total * 100.0)),
        power_w: Some(120.0 + 30.0 * (f * 0.15).sin()),
        clock_mhz: Some(1800.0 + 200.0 * (f * 0.12).sin()),
    };

    let mem_total = 32u64 << 30;
    let mem_pct = clamp_pct(45.0 + 10.0 * (f * 0.10).sin());
    let used_bytes = (mem_total as f64 * mem_pct / 100.0).floor() as u64;
    let swap_total = 8u64 << 30;
    let swap_pct = clamp_pct(10.0 + 3.0 * (f * 0.07).sin());
    let swap_used = (swap_total as f64 * swap_pct / 100.0).floor() as u64;
    let memory = MemoryMetrics {
        total_bytes: mem_total,
        used_bytes,
        avail_bytes: mem_total - used_bytes,
        pct: mem_pct,
        swap_total_bytes: swap_total,
        swap_used_bytes: swap_used,
        swap_pct,
    };

    let nvme_total = 1024u64 << 30;
    let nvme_pct = clamp_pct(55.0 + 5.0 * (f * 0.05).sin());
    let sda_total = 2048u64 << 30;
    let sda_pct = clamp_pct(62.0 + 3.0 * (f * 0.06).sin());
    let disks = vec![
        DiskMetrics {
            name: "nvme0n1".to_string(),
            temp_c: Some(43.0 + 4.0 * (f * 0.10).sin()),
            total_bytes: nvme_total,
            used_bytes: (nvme_total as f64 * nvme_pct / 100.0).floor() as u64,
            used_pct: nvme_pct,
        },
        DiskMetrics {
            name: "sda".to_string(),
            temp_c: Some(37.0 + 2.0 * (f * 0.08).sin()),
            total_bytes: sda_total,
            used_bytes: (sda_total as f64 * sda_pct / 100.0).floor() as u64,
            used_pct: sda_pct,
        },
    ];

    let down_hist = (0..60)
        .map(|index| (1_250_000.0 + 500_000.0 * ((f - (59 - index) as f64) * 0.15).sin()).max(0.0))
        .collect();
    let up_hist = (0..60)
        .map(|index| {
            (250_000.0 + 100_000.0 * ((f - (59 - index) as f64) * 0.12 + 1.0).sin()).max(0.0)
        })
        .collect();
    let network = NetworkMetrics {
        iface: "mock0".to_string(),
        ip: Some("192.0.2.10".to_string()),
        speed_mbps: Some(1000),
        rx_bytes: 1_000_000_000u64.saturating_add(frame.saturating_mul(1_000_000)),
        tx_bytes: 100_000_000u64.saturating_add(frame.saturating_mul(100_000)),
        down_bps: 1_250_000.0 + 500_000.0 * (f * 0.15).sin(),
        up_bps: 250_000.0 + 100_000.0 * (f * 0.12 + 1.0).sin(),
        down_hist,
        up_hist,
    };

    let system = SystemMetrics {
        uptime_s: 3 * 86_400 + 4 * 3_600 + 5 * 60 + frame,
        procs: 200,
        load_avg: [
            0.50 + 0.10 * (f * 0.1).sin(),
            0.40 + 0.05 * (f * 0.07).sin(),
            0.30 + 0.03 * (f * 0.05).sin(),
        ],
        now_unix: 1_767_268_800 + frame,
        proc_cpu: vec![
            ProcMetric {
                name: "mock-a".to_string(),
                cpu_pct: 12.5,
                mem_pct: 2.0,
                mem_mb: 512.0,
            },
            ProcMetric {
                name: "mock-b".to_string(),
                cpu_pct: 8.3,
                mem_pct: 1.5,
                mem_mb: 384.0,
            },
            ProcMetric {
                name: "mock-c".to_string(),
                cpu_pct: 3.1,
                mem_pct: 0.8,
                mem_mb: 192.0,
            },
        ],
        proc_mem: vec![
            ProcMetric {
                name: "mock-x".to_string(),
                cpu_pct: 5.0,
                mem_pct: 1.0,
                mem_mb: 1280.0,
            },
            ProcMetric {
                name: "mock-y".to_string(),
                cpu_pct: 3.2,
                mem_pct: 0.5,
                mem_mb: 768.0,
            },
            ProcMetric {
                name: "mock-z".to_string(),
                cpu_pct: 1.7,
                mem_pct: 0.2,
                mem_mb: 384.0,
            },
        ],
    };

    Snapshot {
        captured_at_ms,
        cpu,
        gpu: Some(gpu),
        memory,
        disks,
        network,
        system,
    }
}
