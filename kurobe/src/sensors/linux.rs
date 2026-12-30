use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sysinfo::{Disks, Networks, ProcessesToUpdate, System};

use crate::sensors::disks::{RawDisk, build_disk_metrics};
use crate::sensors::gpu::read_gpu;
use crate::sensors::hwmon::{cpu_temp_and_power, discover_hwmon, resolve_cpu_clock};
use crate::sensors::network::{
    NetworkRateSampler, choose_interface, list_interfaces, read_interface,
};
use crate::sensors::procfs::{
    CpuLoadSampler, memory_metrics, parse_cpuinfo_name, parse_meminfo, parse_proc_stat,
};
use crate::sensors::{
    CpuMetrics, DiskMetrics, MemoryMetrics, NetworkMetrics, ProcMetric, Snapshot, SystemMetrics,
};

#[derive(Debug, Clone, PartialEq)]
pub struct PollConfig {
    pub fast_s: f64,
    pub storage_s: f64,
    pub procs_s: f64,
    pub network_interface: String,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            fast_s: 1.0,
            storage_s: 10.0,
            procs_s: 3.0,
            network_interface: "auto".to_string(),
        }
    }
}

pub fn is_due(last_ms: Option<u64>, now_ms: u64, period_s: f64) -> bool {
    match last_ms {
        None => true,
        Some(last) => {
            period_s <= 0.0 || now_ms >= last.saturating_add((period_s * 1000.0).round() as u64)
        }
    }
}

pub struct LinuxCollector {
    proc_root: PathBuf,
    sys_root: PathBuf,
    poll: PollConfig,
    cpu_sampler: CpuLoadSampler,
    last_load_pct: f64,
    last_threads: Vec<f64>,
    cpu_name: Option<String>,
    cpuinfo_text: String,
    memory: MemoryMetrics,
    last_storage_ms: Option<u64>,
    disks: Vec<DiskMetrics>,
    last_procs_ms: Option<u64>,
    procs: usize,
    proc_cpu: Vec<ProcMetric>,
    proc_mem: Vec<ProcMetric>,
    network_sampler: NetworkRateSampler,
    sampler_iface: Option<String>,
    sysinfo: System,
}

impl LinuxCollector {
    pub fn new(proc_root: PathBuf, sys_root: PathBuf, poll: PollConfig) -> Self {
        Self {
            proc_root,
            sys_root,
            poll,
            cpu_sampler: CpuLoadSampler::new(),
            last_load_pct: 0.0,
            last_threads: Vec::new(),
            cpu_name: None,
            cpuinfo_text: String::new(),
            memory: MemoryMetrics::default(),
            last_storage_ms: None,
            disks: Vec::new(),
            last_procs_ms: None,
            procs: 0,
            proc_cpu: Vec::new(),
            proc_mem: Vec::new(),
            network_sampler: NetworkRateSampler::new(),
            sampler_iface: None,
            sysinfo: System::new(),
        }
    }

    pub fn collect(&mut self, now_ms: u64) -> Snapshot {
        if let Ok(text) = fs::read_to_string(self.proc_root.join("stat"))
            && let Ok(stat) = parse_proc_stat(&text)
        {
            let sample = self.cpu_sampler.update(stat);
            self.last_load_pct = sample.load_pct;
            self.last_threads = sample.threads;
        }

        let cpuinfo_text = match fs::read_to_string(self.proc_root.join("cpuinfo")) {
            Ok(text) => {
                if self.cpu_name.is_none() {
                    self.cpu_name =
                        Some(parse_cpuinfo_name(&text).unwrap_or_else(|| "CPU".to_string()));
                }
                self.cpuinfo_text = text.clone();
                text
            }
            Err(_) => self.cpuinfo_text.clone(),
        };
        let cpu_name = self.cpu_name.clone().unwrap_or_else(|| "CPU".to_string());
        let clock_ghz = resolve_cpu_clock(&self.sys_root, &cpuinfo_text);

        let hwmon_devices = discover_hwmon(&self.sys_root.join("class").join("hwmon"));
        let (temp_c, temp_max_c, power_w) = cpu_temp_and_power(&hwmon_devices);

        if let Ok(text) = fs::read_to_string(self.proc_root.join("meminfo"))
            && let Ok(info) = parse_meminfo(&text)
        {
            self.memory = memory_metrics(&info);
        }

        let uptime_s = fs::read_to_string(self.proc_root.join("uptime"))
            .ok()
            .and_then(|text| {
                text.split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<f64>().ok())
            })
            .map(|value| value.max(0.0) as u64)
            .unwrap_or(0);
        let mut load_avg = [0.0; 3];
        if let Ok(text) = fs::read_to_string(self.proc_root.join("loadavg")) {
            for (slot, value) in load_avg.iter_mut().zip(text.split_whitespace().take(3)) {
                if let Ok(parsed) = value.parse::<f64>() {
                    *slot = parsed;
                }
            }
        }
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);

        if is_due(self.last_storage_ms, now_ms, self.poll.storage_s) {
            self.refresh_storage(now_ms);
        }
        if is_due(self.last_procs_ms, now_ms, self.poll.procs_s) {
            self.refresh_processes(now_ms);
        }

        let gpu = read_gpu(&self.sys_root);
        let network = self.collect_network(now_ms);

        Snapshot {
            captured_at_ms: now_ms,
            cpu: CpuMetrics {
                name: cpu_name,
                load_pct: self.last_load_pct,
                threads: self.last_threads.clone(),
                temp_c,
                temp_max_c,
                clock_ghz,
                power_w,
            },
            gpu,
            memory: self.memory.clone(),
            disks: self.disks.clone(),
            network,
            system: SystemMetrics {
                uptime_s,
                procs: self.procs,
                load_avg,
                now_unix,
                proc_cpu: self.proc_cpu.clone(),
                proc_mem: self.proc_mem.clone(),
            },
        }
    }

    fn collect_network(&mut self, now_ms: u64) -> NetworkMetrics {
        let networks = Networks::new_with_refreshed_list();
        let names = list_interfaces(&self.sys_root);
        let mut candidates = Vec::new();
        for name in names {
            let ip = networks.list().get(&name).and_then(|data| {
                data.ip_networks()
                    .iter()
                    .find(|network| network.addr.is_ipv4())
                    .map(|network| network.addr.to_string())
            });
            if let Some(raw) = read_interface(&self.sys_root, &name, ip) {
                candidates.push(raw);
            }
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
        let mut mount_names: HashMap<PathBuf, String> = HashMap::new();
        if let Ok(text) = fs::read_to_string(self.proc_root.join("mounts")) {
            for line in text.lines() {
                let mut fields = line.split_whitespace();
                let Some(device) = fields.next() else {
                    continue;
                };
                let Some(mount) = fields.next() else {
                    continue;
                };
                if let Some(base) = Path::new(device).file_name().and_then(|name| name.to_str()) {
                    mount_names.insert(PathBuf::from(mount), base.to_string());
                }
            }
        }
        let disks = Disks::new_with_refreshed_list();
        let mut candidates: Vec<(String, PathBuf, u64, u64)> = Vec::new();
        for disk in &disks {
            let total = disk.total_space();
            if total == 0 {
                continue;
            }
            let mount = disk.mount_point().to_path_buf();
            let name = mount_names
                .get(&mount)
                .cloned()
                .or_else(|| {
                    let name = disk.name().to_string_lossy().to_string();
                    if name.is_empty() { None } else { Some(name) }
                })
                .unwrap_or_else(|| mount.display().to_string());
            candidates.push((name, mount, total, disk.available_space()));
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut raw = Vec::new();
        let mut last_name: Option<String> = None;
        for (name, _, total, available) in candidates {
            if last_name.as_deref() == Some(name.as_str()) {
                continue;
            }
            last_name = Some(name.clone());
            raw.push(RawDisk {
                name,
                total_bytes: total,
                available_bytes: available,
            });
        }
        self.disks = build_disk_metrics(&raw, &self.sys_root);
        self.last_storage_ms = Some(now_ms);
    }

    fn refresh_processes(&mut self, now_ms: u64) {
        self.sysinfo.refresh_memory();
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
