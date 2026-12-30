use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sysinfo::{Disks, Networks, ProcessesToUpdate, System};

use crate::sensors::disks::MAX_DISKS;
use crate::sensors::gpu::read_gpu;
use crate::sensors::linux::{PollConfig, is_due};
use crate::sensors::network::{NetIfaceRaw, NetworkRateSampler, choose_interface};
use crate::sensors::{
    CpuMetrics, DiskMetrics, MemoryMetrics, NetworkMetrics, ProcMetric, Snapshot, SystemMetrics,
};

pub fn windows_disk_metrics(entries: &[(String, u64, u64)]) -> Vec<DiskMetrics> {
    let mut sorted: Vec<&(String, u64, u64)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut metrics = Vec::new();
    let mut last_name: Option<&str> = None;
    for (name, total_bytes, available_bytes) in sorted {
        if last_name == Some(name.as_str()) {
            continue;
        }
        last_name = Some(name.as_str());
        if metrics.len() >= MAX_DISKS {
            break;
        }
        let used_bytes = total_bytes.saturating_sub(*available_bytes);
        let used_pct = if *total_bytes > 0 {
            used_bytes as f64 / *total_bytes as f64 * 100.0
        } else {
            0.0
        };
        metrics.push(DiskMetrics {
            name: name.clone(),
            temp_c: None,
            total_bytes: *total_bytes,
            used_bytes,
            used_pct,
        });
    }
    metrics
}

pub struct WindowsCollector {
    poll: PollConfig,
    sysinfo: System,
    networks: Networks,
    network_sampler: NetworkRateSampler,
    sampler_iface: Option<String>,
    last_storage_ms: Option<u64>,
    disks: Vec<DiskMetrics>,
    last_procs_ms: Option<u64>,
    procs: usize,
    proc_cpu: Vec<ProcMetric>,
    proc_mem: Vec<ProcMetric>,
}

impl WindowsCollector {
    pub fn new(poll: PollConfig) -> Self {
        Self {
            poll,
            sysinfo: System::new_all(),
            networks: Networks::new_with_refreshed_list(),
            network_sampler: NetworkRateSampler::new(),
            sampler_iface: None,
            last_storage_ms: None,
            disks: Vec::new(),
            last_procs_ms: None,
            procs: 0,
            proc_cpu: Vec::new(),
            proc_mem: Vec::new(),
        }
    }

    pub fn collect(&mut self, now_ms: u64) -> Snapshot {
        self.sysinfo.refresh_cpu_usage();
        self.sysinfo.refresh_memory();

        let (name, load_pct, threads, clock_ghz) = {
            let cpus = self.sysinfo.cpus();
            let threads: Vec<f64> = cpus
                .iter()
                .map(|cpu| f64::from(cpu.cpu_usage()).clamp(0.0, 100.0))
                .collect();
            let load_pct = if threads.is_empty() {
                0.0
            } else {
                (threads.iter().sum::<f64>() / threads.len() as f64).clamp(0.0, 100.0)
            };
            let name = cpus
                .first()
                .map(|cpu| cpu.brand().trim().to_string())
                .filter(|brand| !brand.is_empty())
                .unwrap_or_else(|| "CPU".to_string());
            let clock_ghz = cpus
                .iter()
                .map(|cpu| cpu.frequency())
                .filter(|&frequency| frequency > 0)
                .max()
                .map(|frequency| frequency as f64 / 1000.0);
            (name, load_pct, threads, clock_ghz)
        };

        let memory = MemoryMetrics {
            total_bytes: self.sysinfo.total_memory(),
            used_bytes: self.sysinfo.used_memory(),
            avail_bytes: self
                .sysinfo
                .total_memory()
                .saturating_sub(self.sysinfo.used_memory()),
            pct: if self.sysinfo.total_memory() > 0 {
                self.sysinfo.used_memory() as f64 / self.sysinfo.total_memory() as f64 * 100.0
            } else {
                0.0
            },
            swap_total_bytes: self.sysinfo.total_swap(),
            swap_used_bytes: self.sysinfo.used_swap(),
            swap_pct: if self.sysinfo.total_swap() > 0 {
                self.sysinfo.used_swap() as f64 / self.sysinfo.total_swap() as f64 * 100.0
            } else {
                0.0
            },
        };

        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let gpu = read_gpu(Path::new(""));

        if is_due(self.last_storage_ms, now_ms, self.poll.storage_s) {
            self.refresh_storage(now_ms);
        }
        if is_due(self.last_procs_ms, now_ms, self.poll.procs_s) {
            self.refresh_processes(now_ms);
        }
        let network = self.collect_network(now_ms);

        Snapshot {
            captured_at_ms: now_ms,
            cpu: CpuMetrics {
                name,
                load_pct,
                threads,
                temp_c: None,
                temp_max_c: None,
                clock_ghz,
                power_w: None,
            },
            gpu,
            memory,
            disks: self.disks.clone(),
            network,
            system: SystemMetrics {
                uptime_s: System::uptime(),
                procs: self.procs,
                load_avg: [0.0, 0.0, 0.0],
                now_unix,
                proc_cpu: self.proc_cpu.clone(),
                proc_mem: self.proc_mem.clone(),
            },
        }
    }

    fn collect_network(&mut self, now_ms: u64) -> NetworkMetrics {
        self.networks.refresh(true);
        let mut candidates = Vec::new();
        for (name, data) in &self.networks {
            let ip = data
                .ip_networks()
                .iter()
                .find(|network| network.addr.is_ipv4())
                .map(|network| network.addr.to_string());
            candidates.push(NetIfaceRaw {
                name: name.clone(),
                operstate: "unknown".to_string(),
                has_ipv4: ip.is_some(),
                speed_mbps: None,
                rx_bytes: data.total_received(),
                tx_bytes: data.total_transmitted(),
                ip,
            });
        }
        let Some(index) = choose_interface(&candidates, &self.poll.network_interface) else {
            return NetworkMetrics {
                iface: "none".to_string(),
                ..NetworkMetrics::default()
            };
        };
        let candidate = &candidates[index];
        if self.sampler_iface.as_deref() != Some(candidate.name.as_str()) {
            self.network_sampler = NetworkRateSampler::new();
            self.sampler_iface = Some(candidate.name.clone());
        }
        self.network_sampler.update(now_ms, candidate)
    }

    fn refresh_storage(&mut self, now_ms: u64) {
        let disks = Disks::new_with_refreshed_list();
        let mut entries: Vec<(String, u64, u64)> = Vec::new();
        for disk in &disks {
            let total = disk.total_space();
            if total == 0 {
                continue;
            }
            let name = {
                let value = disk.name().to_string_lossy().trim().to_string();
                if value.is_empty() {
                    disk.mount_point().display().to_string()
                } else {
                    value
                }
            };
            entries.push((name, total, disk.available_space()));
        }
        self.disks = windows_disk_metrics(&entries);
        self.last_storage_ms = Some(now_ms);
    }

    fn refresh_processes(&mut self, now_ms: u64) {
        self.sysinfo.refresh_processes(ProcessesToUpdate::All, true);
        let total_memory = self.sysinfo.total_memory();
        let mut proc_cpu = Vec::new();
        let mut proc_mem = Vec::new();
        for process in self.sysinfo.processes().values() {
            let memory_bytes = process.memory();
            let metric = ProcMetric {
                name: process.name().to_string_lossy().into_owned(),
                cpu_pct: f64::from(process.cpu_usage()).clamp(0.0, 100.0),
                mem_pct: if total_memory > 0 {
                    memory_bytes as f64 / total_memory as f64 * 100.0
                } else {
                    0.0
                },
                mem_mb: memory_bytes as f64 / 1_048_576.0,
            };
            proc_cpu.push(metric.clone());
            proc_mem.push(metric);
        }
        proc_cpu.sort_by(|a, b| {
            b.cpu_pct
                .total_cmp(&a.cpu_pct)
                .then_with(|| a.name.cmp(&b.name))
        });
        proc_cpu.truncate(10);
        proc_mem.sort_by(|a, b| {
            b.mem_pct
                .total_cmp(&a.mem_pct)
                .then_with(|| a.name.cmp(&b.name))
        });
        proc_mem.truncate(10);
        self.procs = self.sysinfo.processes().len();
        self.proc_cpu = proc_cpu;
        self.proc_mem = proc_mem;
        self.last_procs_ms = Some(now_ms);
    }
}
