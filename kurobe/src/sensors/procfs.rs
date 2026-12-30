use crate::sensors::MemoryMetrics;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
    pub guest: u64,
    pub guest_nice: u64,
}

impl CpuTimes {
    pub fn total(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }

    pub fn idle_total(&self) -> u64 {
        self.idle.saturating_add(self.iowait)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcStat {
    pub global: CpuTimes,
    pub per_cpu: Vec<CpuTimes>,
}

fn parse_times(fields: &[&str], line: &str) -> Result<CpuTimes, String> {
    if fields.len() < 4 {
        return Err(format!("invalid /proc/stat line: {line}"));
    }
    let mut values = [0u64; 10];
    for (index, field) in fields.iter().take(10).enumerate() {
        values[index] = field
            .parse::<u64>()
            .map_err(|_| format!("invalid /proc/stat line: {line}"))?;
    }
    Ok(CpuTimes {
        user: values[0],
        nice: values[1],
        system: values[2],
        idle: values[3],
        iowait: values[4],
        irq: values[5],
        softirq: values[6],
        steal: values[7],
        guest: values[8],
        guest_nice: values[9],
    })
}

pub fn parse_proc_stat(input: &str) -> Result<ProcStat, String> {
    let mut global: Option<CpuTimes> = None;
    let mut per_cpu: Vec<(usize, CpuTimes)> = Vec::new();
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || !line.starts_with("cpu") {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let head = fields[0];
        if head == "cpu" {
            global = Some(parse_times(&fields[1..], line)?);
        } else if let Some(index_text) = head.strip_prefix("cpu") {
            if index_text.is_empty()
                || !index_text
                    .chars()
                    .all(|character| character.is_ascii_digit())
            {
                return Err(format!("invalid /proc/stat line: {line}"));
            }
            let index = index_text
                .parse::<usize>()
                .map_err(|_| format!("invalid /proc/stat line: {line}"))?;
            per_cpu.push((index, parse_times(&fields[1..], line)?));
        } else {
            return Err(format!("invalid /proc/stat line: {line}"));
        }
    }
    let global = global.ok_or_else(|| "missing global cpu line in /proc/stat".to_string())?;
    per_cpu.sort_by_key(|(index, _)| *index);
    Ok(ProcStat {
        global,
        per_cpu: per_cpu.into_iter().map(|(_, times)| times).collect(),
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CpuSample {
    pub load_pct: f64,
    pub threads: Vec<f64>,
}

pub struct CpuLoadSampler {
    last: Option<ProcStat>,
}

impl CpuLoadSampler {
    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn update(&mut self, stat: ProcStat) -> CpuSample {
        let Some(previous) = self.last.as_ref() else {
            let sample = CpuSample {
                load_pct: 0.0,
                threads: vec![0.0; stat.per_cpu.len()],
            };
            self.last = Some(stat);
            return sample;
        };
        let load_pct = delta_percent(&previous.global, &stat.global);
        let threads = stat
            .per_cpu
            .iter()
            .enumerate()
            .map(|(index, current)| match previous.per_cpu.get(index) {
                Some(previous_cpu) => delta_percent(previous_cpu, current),
                None => 0.0,
            })
            .collect();
        let sample = CpuSample { load_pct, threads };
        self.last = Some(stat);
        sample
    }
}

impl Default for CpuLoadSampler {
    fn default() -> Self {
        Self::new()
    }
}

fn delta_percent(previous: &CpuTimes, current: &CpuTimes) -> f64 {
    let previous_busy = previous.total().saturating_sub(previous.idle_total());
    let current_busy = current.total().saturating_sub(current.idle_total());
    let busy_delta = current_busy.saturating_sub(previous_busy);
    let total_delta = current.total().saturating_sub(previous.total());
    if total_delta == 0 {
        0.0
    } else {
        (busy_delta as f64 / total_delta as f64 * 100.0).clamp(0.0, 100.0)
    }
}

pub fn parse_cpuinfo_name(input: &str) -> Option<String> {
    for line in input.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() == "model name" {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn parse_cpuinfo_mhz(input: &str) -> Option<f64> {
    let mut max_mhz: Option<f64> = None;
    for line in input.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() != "cpu MHz" {
            continue;
        }
        if let Ok(mhz) = value.trim().parse::<f64>()
            && mhz.is_finite()
        {
            max_mhz = Some(max_mhz.map_or(mhz, |current| current.max(mhz)));
        }
    }
    max_mhz.map(|mhz| mhz / 1000.0)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MemInfo {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_free_bytes: u64,
}

pub fn parse_meminfo(input: &str) -> Result<MemInfo, String> {
    let mut mem_total: Option<u64> = None;
    let mut mem_available: Option<u64> = None;
    let mut mem_free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            return Err(format!("invalid /proc/meminfo line: {line}"));
        };
        let key = key.trim();
        let value_field = rest
            .split_whitespace()
            .next()
            .ok_or_else(|| format!("invalid /proc/meminfo line: {line}"))?;
        let kib: u64 = value_field
            .parse()
            .map_err(|_| format!("invalid /proc/meminfo line: {line}"))?;
        let bytes = kib
            .checked_mul(1024)
            .ok_or_else(|| format!("invalid /proc/meminfo line: {line}"))?;
        match key {
            "MemTotal" => mem_total = Some(bytes),
            "MemAvailable" => mem_available = Some(bytes),
            "MemFree" => mem_free = bytes,
            "Buffers" => buffers = bytes,
            "Cached" => cached = bytes,
            "SwapTotal" => swap_total = bytes,
            "SwapFree" => swap_free = bytes,
            _ => {}
        }
    }
    let total_bytes = mem_total.ok_or_else(|| "missing MemTotal in /proc/meminfo".to_string())?;
    let available_bytes =
        mem_available.unwrap_or_else(|| mem_free.saturating_add(buffers).saturating_add(cached));
    Ok(MemInfo {
        total_bytes,
        available_bytes,
        swap_total_bytes: swap_total,
        swap_free_bytes: swap_free,
    })
}

pub fn memory_metrics(info: &MemInfo) -> MemoryMetrics {
    let used_bytes = info.total_bytes.saturating_sub(info.available_bytes);
    let pct = if info.total_bytes > 0 {
        used_bytes as f64 / info.total_bytes as f64 * 100.0
    } else {
        0.0
    };
    let swap_used_bytes = info.swap_total_bytes.saturating_sub(info.swap_free_bytes);
    let swap_pct = if info.swap_total_bytes > 0 {
        swap_used_bytes as f64 / info.swap_total_bytes as f64 * 100.0
    } else {
        0.0
    };
    MemoryMetrics {
        total_bytes: info.total_bytes,
        used_bytes,
        avail_bytes: info.available_bytes,
        pct,
        swap_total_bytes: info.swap_total_bytes,
        swap_used_bytes,
        swap_pct,
    }
}
