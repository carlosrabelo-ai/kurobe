use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::sensors::DiskMetrics;
use crate::sensors::hwmon::parse_temp_input;

pub const MAX_DISKS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawDisk {
    pub name: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

pub fn parent_block_device(name: &str) -> String {
    if name.starts_with("nvme") || name.starts_with("mmcblk") {
        if let Some((base, suffix)) = name.rsplit_once('p')
            && !suffix.is_empty()
            && suffix.chars().all(|character| character.is_ascii_digit())
        {
            return base.to_string();
        }
        return name.to_string();
    }
    for prefix in ["xvd", "sd", "vd", "hd"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            let mut chars = rest.chars();
            if let Some(letter) = chars.next()
                && letter.is_ascii_alphabetic()
            {
                let after = chars.as_str();
                if after.chars().all(|character| character.is_ascii_digit()) {
                    if after.is_empty() {
                        return name.to_string();
                    }
                    return format!("{prefix}{letter}");
                }
            }
        }
    }
    name.to_string()
}

fn first_hwmon_temp(parent: &Path) -> Option<f64> {
    let entries = fs::read_dir(parent).ok()?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with("hwmon") && path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();
    for dir in dirs {
        if let Ok(text) = fs::read_to_string(dir.join("temp1_input"))
            && let Ok(value) = parse_temp_input(&text)
        {
            return Some(value);
        }
    }
    None
}

fn path_has_block_device(path: &Path, block_dev: &str) -> bool {
    let components: Vec<&OsStr> = path.components().map(|part| part.as_os_str()).collect();
    components
        .windows(2)
        .any(|pair| pair[0] == OsStr::new("block") && pair[1] == OsStr::new(block_dev))
}

pub fn parse_block_temp(sys_root: &Path, block_dev: &str) -> Option<f64> {
    let block_path = sys_root.join("class").join("block").join(block_dev);
    if let Some(value) = first_hwmon_temp(&block_path.join("device").join("hwmon")) {
        return Some(value);
    }
    if let Some(value) = first_hwmon_temp(&block_path.join("hwmon")) {
        return Some(value);
    }
    let hwmon_root = sys_root.join("class").join("hwmon");
    let entries = fs::read_dir(hwmon_root).ok()?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with("hwmon") && path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();
    for dir in dirs {
        let Ok(name_text) = fs::read_to_string(dir.join("name")) else {
            continue;
        };
        let name = name_text.trim().to_ascii_lowercase();
        if name != "drivetemp" && name != "nvme" {
            continue;
        }
        let Ok(resolved) = fs::canonicalize(dir.join("device")) else {
            continue;
        };
        if !path_has_block_device(&resolved, block_dev) {
            continue;
        }
        if let Ok(text) = fs::read_to_string(dir.join("temp1_input"))
            && let Ok(value) = parse_temp_input(&text)
        {
            return Some(value);
        }
    }
    None
}

pub fn build_disk_metrics(entries: &[RawDisk], sys_root: &Path) -> Vec<DiskMetrics> {
    let mut sorted: Vec<&RawDisk> = entries.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    sorted
        .into_iter()
        .take(MAX_DISKS)
        .map(|entry| {
            let used_bytes = entry.total_bytes.saturating_sub(entry.available_bytes);
            let used_pct = if entry.total_bytes > 0 {
                used_bytes as f64 / entry.total_bytes as f64 * 100.0
            } else {
                0.0
            };
            let temp_c = parse_block_temp(sys_root, &parent_block_device(&entry.name));
            DiskMetrics {
                name: entry.name.clone(),
                temp_c,
                total_bytes: entry.total_bytes,
                used_bytes,
                used_pct,
            }
        })
        .collect()
}
