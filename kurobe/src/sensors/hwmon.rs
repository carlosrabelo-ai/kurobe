use std::fs;
use std::path::{Path, PathBuf};

use crate::sensors::procfs::parse_cpuinfo_mhz;

pub const CPU_HWMON_NAMES: &[&str] = &[
    "coretemp",
    "k10temp",
    "zenpower",
    "cpu_thermal",
    "cpu-thermal",
];

#[derive(Debug, Clone, PartialEq)]
pub struct HwmonTemp {
    pub label: Option<String>,
    pub c: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HwmonDevice {
    pub path: PathBuf,
    pub name: String,
    pub temps: Vec<HwmonTemp>,
    pub power_w: Option<f64>,
    pub freq_mhz: Option<f64>,
}

pub fn parse_temp_input(value: &str) -> Result<f64, String> {
    let trimmed = value.trim();
    trimmed
        .parse::<f64>()
        .map(|millidegrees| millidegrees / 1000.0)
        .map_err(|_| format!("invalid hwmon temperature: {trimmed}"))
}

pub fn parse_power_input(value: &str) -> Result<f64, String> {
    let trimmed = value.trim();
    trimmed
        .parse::<f64>()
        .map(|microwatts| microwatts / 1_000_000.0)
        .map_err(|_| format!("invalid hwmon power: {trimmed}"))
}

pub fn parse_freq_input(value: &str) -> Result<f64, String> {
    let trimmed = value.trim();
    trimmed
        .parse::<f64>()
        .map(|hertz| hertz / 1_000_000.0)
        .map_err(|_| format!("invalid hwmon frequency: {trimmed}"))
}

fn numbered_file(name: &str, prefix: &str, suffix: &str) -> Option<u32> {
    let rest = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
    if rest.is_empty() || !rest.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u32>().ok()
}

fn numbered_files(dir: &Path, prefix: &str, suffix: &str) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if let Some(index) = numbered_file(name, prefix, suffix) {
            found.push((index, entry.path()));
        }
    }
    found.sort_by_key(|(index, _)| *index);
    found
}

fn first_valid_power(dir: &Path, suffix: &str) -> Option<f64> {
    for (_, path) in numbered_files(dir, "power", suffix) {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(value) = parse_power_input(&text)
        {
            return Some(value);
        }
    }
    None
}

pub fn discover_hwmon(root: &Path) -> Vec<HwmonDevice> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut directories: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with("hwmon") && path.is_dir() {
            directories.push((name.to_string(), path));
        }
    }
    directories.sort_by(|a, b| a.0.cmp(&b.0));

    let mut devices = Vec::new();
    for (_, path) in directories {
        let Ok(name_text) = fs::read_to_string(path.join("name")) else {
            continue;
        };
        let name = name_text.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let mut temps = Vec::new();
        for (index, input_path) in numbered_files(&path, "temp", "_input") {
            let Ok(text) = fs::read_to_string(input_path) else {
                continue;
            };
            let Ok(c) = parse_temp_input(&text) else {
                continue;
            };
            let label = fs::read_to_string(path.join(format!("temp{index}_label")))
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            temps.push(HwmonTemp { label, c });
        }
        let power_w =
            first_valid_power(&path, "_average").or_else(|| first_valid_power(&path, "_input"));
        let mut freq_mhz = None;
        for (_, freq_path) in numbered_files(&path, "freq", "_input") {
            if let Ok(text) = fs::read_to_string(freq_path)
                && let Ok(value) = parse_freq_input(&text)
            {
                freq_mhz = Some(value);
                break;
            }
        }
        devices.push(HwmonDevice {
            path,
            name,
            temps,
            power_w,
            freq_mhz,
        });
    }
    devices.sort_by(|a, b| a.path.cmp(&b.path));
    devices
}

pub fn cpu_temp_and_power(devices: &[HwmonDevice]) -> (Option<f64>, Option<f64>, Option<f64>) {
    let mut primary = None;
    let mut max_temp: Option<f64> = None;
    let mut power_w = None;
    for device in devices {
        let lower_name = device.name.to_ascii_lowercase();
        if !CPU_HWMON_NAMES.contains(&lower_name.as_str()) {
            continue;
        }
        if power_w.is_none() {
            power_w = device.power_w;
        }
        for temp in &device.temps {
            if primary.is_none()
                && let Some(label) = &temp.label
            {
                let lower_label = label.to_ascii_lowercase();
                if lower_label.contains("package") || lower_label == "tctl" {
                    primary = Some(temp.c);
                }
            }
            max_temp = Some(max_temp.map_or(temp.c, |current| current.max(temp.c)));
        }
    }
    (primary.or(max_temp), max_temp, power_w)
}

pub fn cpu_clock_from_sysfs(sys_root: &Path) -> Option<f64> {
    let cpu_root = sys_root.join("devices").join("system").join("cpu");
    let Ok(entries) = fs::read_dir(&cpu_root) else {
        return None;
    };
    let mut cpus: Vec<(u32, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(rest) = name.strip_prefix("cpu") else {
            continue;
        };
        if rest.is_empty() || !rest.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let Ok(index) = rest.parse::<u32>() else {
            continue;
        };
        let cpufreq = entry.path().join("cpufreq");
        if cpufreq.is_dir() {
            cpus.push((index, cpufreq));
        }
    }
    cpus.sort_by_key(|(index, _)| *index);

    let mut max_ghz: Option<f64> = None;
    for (_, cpufreq) in cpus {
        let value = fs::read_to_string(cpufreq.join("scaling_cur_freq"))
            .ok()
            .and_then(|text| text.trim().parse::<f64>().ok())
            .or_else(|| {
                fs::read_to_string(cpufreq.join("cpuinfo_cur_freq"))
                    .ok()
                    .and_then(|text| text.trim().parse::<f64>().ok())
            });
        if let Some(khz) = value
            && khz.is_finite()
        {
            let ghz = khz / 1_000_000.0;
            max_ghz = Some(max_ghz.map_or(ghz, |current: f64| current.max(ghz)));
        }
    }
    max_ghz
}

pub fn resolve_cpu_clock(sys_root: &Path, cpuinfo: &str) -> Option<f64> {
    cpu_clock_from_sysfs(sys_root).or_else(|| parse_cpuinfo_mhz(cpuinfo))
}
