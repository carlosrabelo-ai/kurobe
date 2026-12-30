use std::path::PathBuf;

#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::Path;

use crate::protocol::{DEFAULT_PID, DEFAULT_VID};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub path: PathBuf,
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSelector {
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
    pub port: Option<PathBuf>,
    pub index: usize,
}

impl Default for DeviceSelector {
    fn default() -> Self {
        Self {
            vid: DEFAULT_VID,
            pid: DEFAULT_PID,
            serial: None,
            port: None,
            index: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbPortDescriptor {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub port: Option<PortInfo>,
    pub warnings: Vec<String>,
}

pub fn ports_from_usb_descriptors(descriptors: &[UsbPortDescriptor]) -> Vec<PortInfo> {
    let mut ports: Vec<PortInfo> = descriptors
        .iter()
        .filter(|descriptor| descriptor.vid != 0 && descriptor.pid != 0)
        .map(|descriptor| PortInfo {
            path: PathBuf::from(&descriptor.path),
            vid: descriptor.vid,
            pid: descriptor.pid,
            serial: descriptor.serial.clone(),
        })
        .collect();
    ports.sort_by(|a, b| a.path.cmp(&b.path));
    ports
}

#[cfg(target_os = "linux")]
pub fn enumerate_ports(sysfs_root: &Path) -> Vec<PortInfo> {
    let Ok(root) = fs::canonicalize(sysfs_root) else {
        return Vec::new();
    };
    let tty_dir = root.join("class").join("tty");
    let Ok(entries) = fs::read_dir(&tty_dir) else {
        return Vec::new();
    };
    let mut ports = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !(name.starts_with("ttyACM") || name.starts_with("ttyUSB")) {
            continue;
        }
        let Ok(device_dir) = fs::canonicalize(entry.path().join("device")) else {
            continue;
        };
        if !device_dir.starts_with(&root) {
            continue;
        }
        if let Some((vid, pid, serial)) = find_usb_info(&device_dir, &root) {
            ports.push(PortInfo {
                path: PathBuf::from(format!("/dev/{name}")),
                vid,
                pid,
                serial,
            });
        }
    }
    ports.sort_by(|a, b| a.path.cmp(&b.path));
    ports
}

#[cfg(target_os = "linux")]
fn find_usb_info(device_dir: &Path, root: &Path) -> Option<(u16, u16, Option<String>)> {
    let mut current = device_dir;
    loop {
        if !current.starts_with(root) {
            break;
        }
        let vendor = current.join("idVendor");
        let product = current.join("idProduct");
        if vendor.exists() && product.exists() {
            let vid = parse_hex_u16(&fs::read_to_string(vendor).ok()?)?;
            let pid = parse_hex_u16(&fs::read_to_string(product).ok()?)?;
            let serial = fs::read_to_string(current.join("serial"))
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            return Some((vid, pid, serial));
        }
        if current == root {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent;
    }
    None
}

#[cfg(target_os = "linux")]
fn parse_hex_u16(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    if trimmed.len() != 4 {
        return None;
    }
    u16::from_str_radix(trimmed, 16).ok()
}

#[cfg(target_os = "linux")]
pub fn enumerate_system_ports() -> Vec<PortInfo> {
    enumerate_ports(Path::new("/sys"))
}

#[cfg(windows)]
pub fn enumerate_system_ports() -> Vec<PortInfo> {
    let descriptors: Vec<UsbPortDescriptor> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|port| match port.port_type {
            serialport::SerialPortType::UsbPort(info) => Some(UsbPortDescriptor {
                path: port.port_name,
                vid: info.vid,
                pid: info.pid,
                serial: info.serial_number,
            }),
            _ => None,
        })
        .collect();
    ports_from_usb_descriptors(&descriptors)
}

pub fn select_port(candidates: &[PortInfo], selector: &DeviceSelector) -> Selection {
    let mut filtered: Vec<PortInfo> = candidates
        .iter()
        .filter(|candidate| candidate.vid == selector.vid && candidate.pid == selector.pid)
        .filter(|candidate| match selector.serial.as_deref() {
            Some(serial) if !serial.is_empty() => candidate.serial.as_deref() == Some(serial),
            _ => true,
        })
        .cloned()
        .collect();
    filtered.sort_by(|a, b| a.path.cmp(&b.path));

    if let Some(port) = &selector.port {
        if let Some(found) = filtered
            .iter()
            .find(|candidate| candidate.path.as_path() == port.as_path())
        {
            return Selection {
                port: Some(found.clone()),
                warnings: Vec::new(),
            };
        }
        return Selection {
            port: None,
            warnings: vec![format!(
                "display.device.port {} is not a compatible display (found: {}): not opened",
                port.display(),
                join_paths(&filtered)
            )],
        };
    }

    if filtered.is_empty() {
        return Selection {
            port: None,
            warnings: Vec::new(),
        };
    }

    let list = join_paths(&filtered);
    if selector.index >= filtered.len() {
        return Selection {
            port: None,
            warnings: vec![format!(
                "display.device.index {} but only {} compatible display(s) found ({}): not opened",
                selector.index,
                filtered.len(),
                list
            )],
        };
    }

    let mut warnings = Vec::new();
    if filtered.len() > 1 {
        warnings.push(format!(
            "{} compatible displays found ({}): using #{}; choose with display.device.serial / port / index",
            filtered.len(),
            list,
            selector.index
        ));
    }
    Selection {
        port: Some(filtered[selector.index].clone()),
        warnings,
    }
}

fn join_paths(candidates: &[PortInfo]) -> String {
    if candidates.is_empty() {
        return "none".to_string();
    }
    candidates
        .iter()
        .map(|candidate| candidate.path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}
