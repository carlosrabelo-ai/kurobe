pub mod disks;
pub mod gpu;
pub mod hwmon;
pub mod linux;
pub mod mock;
pub mod network;
pub mod procfs;
pub mod windows;

use chrono::{DateTime, Local, Utc};

#[derive(Debug, Clone, PartialEq)]
pub enum MetricValue {
    Float(f64),
    Int(i64),
    Str(String),
    List(Vec<MetricValue>),
    Object(Vec<(String, MetricValue)>),
    Unavailable,
}

impl MetricValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(*value),
            Self::Int(value) => Some(*value as f64),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            Self::Float(value) => Some(*value as i64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(value) => Some(value.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub captured_at_ms: u64,
    pub cpu: CpuMetrics,
    pub gpu: Option<GpuMetrics>,
    pub memory: MemoryMetrics,
    pub disks: Vec<DiskMetrics>,
    pub network: NetworkMetrics,
    pub system: SystemMetrics,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CpuMetrics {
    pub name: String,
    pub load_pct: f64,
    pub threads: Vec<f64>,
    pub temp_c: Option<f64>,
    pub temp_max_c: Option<f64>,
    pub clock_ghz: Option<f64>,
    pub power_w: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GpuMetrics {
    pub name: String,
    pub load_pct: Option<f64>,
    pub temp_c: Option<f64>,
    pub vram_used_gib: Option<f64>,
    pub vram_total_gib: Option<f64>,
    pub vram_pct: Option<f64>,
    pub power_w: Option<f64>,
    pub clock_mhz: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MemoryMetrics {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub avail_bytes: u64,
    pub pct: f64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiskMetrics {
    pub name: String,
    pub temp_c: Option<f64>,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub used_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NetworkMetrics {
    pub iface: String,
    pub ip: Option<String>,
    pub speed_mbps: Option<u32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub down_bps: f64,
    pub up_bps: f64,
    pub down_hist: Vec<f64>,
    pub up_hist: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemMetrics {
    pub uptime_s: u64,
    pub procs: usize,
    pub load_avg: [f64; 3],
    pub now_unix: u64,
    pub proc_cpu: Vec<ProcMetric>,
    pub proc_mem: Vec<ProcMetric>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProcMetric {
    pub name: String,
    pub cpu_pct: f64,
    pub mem_pct: f64,
    pub mem_mb: f64,
}

pub const KNOWN_KEYS: &[&str] = &[
    "cpu_name",
    "cpu_load",
    "cpu_threads",
    "cpu_temp",
    "cpu_temp_max",
    "cpu_clock",
    "cpu_power",
    "gpu_name",
    "gpu_load",
    "gpu_temp",
    "gpu_vram_used",
    "gpu_vram_total",
    "gpu_vram_pct",
    "gpu_power",
    "gpu_clock",
    "mem_used",
    "mem_total",
    "mem_avail",
    "mem_pct",
    "swap_used",
    "swap_total",
    "swap_pct",
    "disk_count",
    "disk_temps",
    "disk_temp_max",
    "disks",
    "net_iface",
    "net_ip",
    "net_speed",
    "net_down",
    "net_up",
    "net_down_str",
    "net_up_str",
    "net_down_pct",
    "net_up_pct",
    "net_down_hist",
    "net_up_hist",
    "time",
    "time_s",
    "date",
    "uptime",
    "uptime_str",
    "sys_procs",
    "load1",
    "load5",
    "load15",
    "proc_cpu",
    "proc_mem",
];

pub fn format_rate(bytes_per_sec: f64) -> String {
    let value = bytes_per_sec.max(0.0);
    if value < 1024.0 {
        format!("{value:.0} B/s")
    } else if value < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", value / 1024.0)
    } else if value < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB/s", value / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB/s", value / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

pub fn bytes_to_gib(bytes: u64) -> f64 {
    bytes as f64 / 1_073_741_824.0
}

fn local_datetime(now_unix: u64) -> Option<DateTime<Local>> {
    let timestamp = i64::try_from(now_unix).ok()?;
    let utc: DateTime<Utc> = DateTime::from_timestamp(timestamp, 0)?;
    Some(utc.with_timezone(&Local))
}

fn opt_float(value: Option<f64>) -> MetricValue {
    value.map_or(MetricValue::Unavailable, MetricValue::Float)
}

impl Snapshot {
    pub fn get(&self, key: &str) -> MetricValue {
        match key {
            "cpu_name" => {
                if self.cpu.name.is_empty() {
                    MetricValue::Str("CPU".to_string())
                } else {
                    MetricValue::Str(self.cpu.name.clone())
                }
            }
            "cpu_load" => MetricValue::Float(self.cpu.load_pct),
            "cpu_threads" => MetricValue::List(
                self.cpu
                    .threads
                    .iter()
                    .copied()
                    .map(MetricValue::Float)
                    .collect(),
            ),
            "cpu_temp" => opt_float(self.cpu.temp_c),
            "cpu_temp_max" => opt_float(self.cpu.temp_max_c),
            "cpu_clock" => opt_float(self.cpu.clock_ghz),
            "cpu_power" => opt_float(self.cpu.power_w),
            "gpu_name" => self.gpu.as_ref().map_or(MetricValue::Unavailable, |gpu| {
                MetricValue::Str(gpu.name.clone())
            }),
            "gpu_load" => self
                .gpu
                .as_ref()
                .map_or(MetricValue::Unavailable, |gpu| opt_float(gpu.load_pct)),
            "gpu_temp" => self
                .gpu
                .as_ref()
                .map_or(MetricValue::Unavailable, |gpu| opt_float(gpu.temp_c)),
            "gpu_vram_used" => self
                .gpu
                .as_ref()
                .map_or(MetricValue::Unavailable, |gpu| opt_float(gpu.vram_used_gib)),
            "gpu_vram_total" => self.gpu.as_ref().map_or(MetricValue::Unavailable, |gpu| {
                opt_float(gpu.vram_total_gib)
            }),
            "gpu_vram_pct" => self
                .gpu
                .as_ref()
                .map_or(MetricValue::Unavailable, |gpu| opt_float(gpu.vram_pct)),
            "gpu_power" => self
                .gpu
                .as_ref()
                .map_or(MetricValue::Unavailable, |gpu| opt_float(gpu.power_w)),
            "gpu_clock" => self
                .gpu
                .as_ref()
                .map_or(MetricValue::Unavailable, |gpu| opt_float(gpu.clock_mhz)),
            "mem_used" => MetricValue::Float(bytes_to_gib(self.memory.used_bytes)),
            "mem_total" => MetricValue::Float(bytes_to_gib(self.memory.total_bytes)),
            "mem_avail" => MetricValue::Float(bytes_to_gib(self.memory.avail_bytes)),
            "mem_pct" => MetricValue::Float(self.memory.pct),
            "swap_used" => MetricValue::Float(bytes_to_gib(self.memory.swap_used_bytes)),
            "swap_total" => MetricValue::Float(bytes_to_gib(self.memory.swap_total_bytes)),
            "swap_pct" => MetricValue::Float(self.memory.swap_pct),
            "disk_count" => MetricValue::Int(self.disks.len() as i64),
            "disk_temps" => MetricValue::List(
                self.disks
                    .iter()
                    .filter_map(|disk| disk.temp_c)
                    .map(MetricValue::Float)
                    .collect(),
            ),
            "disk_temp_max" => self
                .disks
                .iter()
                .filter_map(|disk| disk.temp_c)
                .reduce(f64::max)
                .map_or(MetricValue::Unavailable, MetricValue::Float),
            "disks" => MetricValue::List(
                self.disks
                    .iter()
                    .map(|disk| {
                        MetricValue::Object(vec![
                            ("name".to_string(), MetricValue::Str(disk.name.clone())),
                            ("temp".to_string(), opt_float(disk.temp_c)),
                            ("used_pct".to_string(), MetricValue::Float(disk.used_pct)),
                            (
                                "used_gb".to_string(),
                                MetricValue::Float(bytes_to_gib(disk.used_bytes)),
                            ),
                            (
                                "total_gb".to_string(),
                                MetricValue::Float(bytes_to_gib(disk.total_bytes)),
                            ),
                        ])
                    })
                    .collect(),
            ),
            "net_iface" => MetricValue::Str(self.network.iface.clone()),
            "net_ip" => self
                .network
                .ip
                .clone()
                .map_or(MetricValue::Unavailable, MetricValue::Str),
            "net_speed" => self
                .network
                .speed_mbps
                .map_or(MetricValue::Unavailable, |speed| {
                    MetricValue::Int(i64::from(speed))
                }),
            "net_down" => MetricValue::Float(self.network.down_bps),
            "net_up" => MetricValue::Float(self.network.up_bps),
            "net_down_str" => MetricValue::Str(format_rate(self.network.down_bps)),
            "net_up_str" => MetricValue::Str(format_rate(self.network.up_bps)),
            "net_down_pct" => MetricValue::Float(self.network_percent(self.network.down_bps)),
            "net_up_pct" => MetricValue::Float(self.network_percent(self.network.up_bps)),
            "net_down_hist" => MetricValue::List(
                self.network
                    .down_hist
                    .iter()
                    .copied()
                    .map(MetricValue::Float)
                    .collect(),
            ),
            "net_up_hist" => MetricValue::List(
                self.network
                    .up_hist
                    .iter()
                    .copied()
                    .map(MetricValue::Float)
                    .collect(),
            ),
            "time" => local_datetime(self.system.now_unix).map_or(MetricValue::Unavailable, |dt| {
                MetricValue::Str(dt.format("%H:%M").to_string())
            }),
            "time_s" => local_datetime(self.system.now_unix)
                .map_or(MetricValue::Unavailable, |dt| {
                    MetricValue::Str(dt.format("%H:%M:%S").to_string())
                }),
            "date" => local_datetime(self.system.now_unix).map_or(MetricValue::Unavailable, |dt| {
                MetricValue::Str(dt.format("%Y-%m-%d").to_string())
            }),
            "uptime" => MetricValue::Int(i64::try_from(self.system.uptime_s).unwrap_or(i64::MAX)),
            "uptime_str" => MetricValue::Str(format_uptime(self.system.uptime_s)),
            "sys_procs" => MetricValue::Int(i64::try_from(self.system.procs).unwrap_or(i64::MAX)),
            "load1" => MetricValue::Float(self.system.load_avg[0]),
            "load5" => MetricValue::Float(self.system.load_avg[1]),
            "load15" => MetricValue::Float(self.system.load_avg[2]),
            "proc_cpu" => MetricValue::List(
                self.system
                    .proc_cpu
                    .iter()
                    .map(|proc| {
                        MetricValue::Object(vec![
                            ("name".to_string(), MetricValue::Str(proc.name.clone())),
                            ("cpu".to_string(), MetricValue::Float(proc.cpu_pct)),
                            ("mem".to_string(), MetricValue::Float(proc.mem_pct)),
                            ("mem_mb".to_string(), MetricValue::Float(proc.mem_mb)),
                        ])
                    })
                    .collect(),
            ),
            "proc_mem" => MetricValue::List(
                self.system
                    .proc_mem
                    .iter()
                    .map(|proc| {
                        MetricValue::Object(vec![
                            ("name".to_string(), MetricValue::Str(proc.name.clone())),
                            ("mem".to_string(), MetricValue::Float(proc.mem_pct)),
                            ("mem_mb".to_string(), MetricValue::Float(proc.mem_mb)),
                            ("cpu".to_string(), MetricValue::Float(proc.cpu_pct)),
                        ])
                    })
                    .collect(),
            ),
            _ => MetricValue::Unavailable,
        }
    }

    fn network_percent(&self, bytes_per_sec: f64) -> f64 {
        let link_bps = match self.network.speed_mbps {
            Some(speed) if speed != 0 => f64::from(speed) * 1_000_000.0 / 8.0,
            _ => 12_500_000.0,
        };
        (bytes_per_sec / link_bps * 100.0).clamp(0.0, 100.0)
    }
}
