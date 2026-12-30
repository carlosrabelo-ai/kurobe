#[cfg(target_os = "linux")]
use std::fs;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

use crate::sensors::GpuMetrics;
#[cfg(any(target_os = "linux", feature = "gpu-nvml"))]
use crate::sensors::bytes_to_gib;
#[cfg(target_os = "linux")]
use crate::sensors::hwmon::{parse_freq_input, parse_power_input, parse_temp_input};

#[cfg(target_os = "linux")]
fn first_hwmon_value<F>(device: &Path, file_name: &str, parse: F) -> Option<f64>
where
    F: Fn(&str) -> Result<f64, String>,
{
    let entries = fs::read_dir(device.join("hwmon")).ok()?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with("hwmon") && path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();
    for dir in dirs {
        if let Ok(text) = fs::read_to_string(dir.join(file_name))
            && let Ok(value) = parse(&text)
        {
            return Some(value);
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub fn read_amd_gpu(sys_root: &Path) -> Option<GpuMetrics> {
    let entries = fs::read_dir(sys_root.join("class").join("drm")).ok()?;
    let mut devices: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(index) = name.strip_prefix("card") else {
            continue;
        };
        if index.is_empty() || !index.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let device = entry.path().join("device");
        if device.is_dir() {
            devices.push(device);
        }
    }
    devices.sort();
    for device in devices {
        let load_pct = fs::read_to_string(device.join("gpu_busy_percent"))
            .ok()
            .and_then(|text| text.trim().parse::<f64>().ok());
        let vram_used = fs::read_to_string(device.join("mem_info_vram_used"))
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok());
        let vram_total = fs::read_to_string(device.join("mem_info_vram_total"))
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok());
        let vram_used_gib = vram_used.map(bytes_to_gib);
        let vram_total_gib = vram_total.map(bytes_to_gib);
        let vram_pct = match (vram_used, vram_total) {
            (Some(used), Some(total)) if total > 0 => Some(used as f64 / total as f64 * 100.0),
            _ => None,
        };
        let temp_c = first_hwmon_value(&device, "temp1_input", parse_temp_input);
        let power_w = first_hwmon_value(&device, "power1_average", parse_power_input);
        let clock_mhz = first_hwmon_value(&device, "freq1_input", parse_freq_input);
        if load_pct.is_none() && temp_c.is_none() && vram_pct.is_none() {
            continue;
        }
        let name = fs::read_to_string(device.join("uevent"))
            .ok()
            .and_then(|text| {
                text.lines().find_map(|line| {
                    line.trim()
                        .strip_prefix("DRIVER=")
                        .map(|value| value.trim().to_string())
                        .filter(|value| !value.is_empty())
                })
            })
            .unwrap_or_else(|| "GPU".to_string());
        return Some(GpuMetrics {
            name,
            load_pct,
            temp_c,
            vram_used_gib,
            vram_total_gib,
            vram_pct,
            power_w,
            clock_mhz,
        });
    }
    None
}

#[cfg(feature = "gpu-nvml")]
pub fn read_nvml_gpu() -> Option<GpuMetrics> {
    use nvml_wrapper::Nvml;
    use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};

    let nvml = Nvml::init().ok()?;
    let device = nvml.device_by_index(0).ok()?;
    let name = device.name().ok()?;
    let load_pct = device
        .utilization_rates()
        .ok()
        .map(|utilization| f64::from(utilization.gpu));
    let temp_c = device
        .temperature(TemperatureSensor::Gpu)
        .ok()
        .map(f64::from);
    let memory = device.memory_info().ok();
    let vram_used_gib = memory.as_ref().map(|info| bytes_to_gib(info.used));
    let vram_total_gib = memory.as_ref().map(|info| bytes_to_gib(info.total));
    let vram_pct = memory.as_ref().and_then(|info| {
        if info.total > 0 {
            Some(info.used as f64 / info.total as f64 * 100.0)
        } else {
            None
        }
    });
    let power_w = device
        .power_usage()
        .ok()
        .map(|milliwatts| f64::from(milliwatts) / 1000.0);
    let clock_mhz = device.clock_info(Clock::Graphics).ok().map(f64::from);
    Some(GpuMetrics {
        name,
        load_pct,
        temp_c,
        vram_used_gib,
        vram_total_gib,
        vram_pct,
        power_w,
        clock_mhz,
    })
}

pub fn read_gpu(sys_root: &Path) -> Option<GpuMetrics> {
    #[cfg(feature = "gpu-nvml")]
    if let Some(gpu) = read_nvml_gpu() {
        return Some(gpu);
    }
    #[cfg(target_os = "linux")]
    {
        read_amd_gpu(sys_root)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = sys_root;
        None
    }
}
