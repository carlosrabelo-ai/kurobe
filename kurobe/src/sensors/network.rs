use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use crate::sensors::NetworkMetrics;

pub const MAX_HISTORY: usize = 60;
pub const VIRTUAL_PREFIXES: &[&str] = &["docker", "veth", "virbr", "br-", "tun", "tap", "wg"];

#[derive(Debug, Clone, PartialEq)]
pub struct NetIfaceRaw {
    pub name: String,
    pub operstate: String,
    pub has_ipv4: bool,
    pub speed_mbps: Option<u32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub ip: Option<String>,
}

pub fn is_virtual_interface(name: &str) -> bool {
    name == "lo"
        || VIRTUAL_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

pub fn list_interfaces(sys_root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(sys_root.join("class").join("net")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

pub fn read_interface(sys_root: &Path, name: &str, ip: Option<String>) -> Option<NetIfaceRaw> {
    let dir = sys_root.join("class").join("net").join(name);
    if !dir.is_dir() {
        return None;
    }
    let operstate = fs::read_to_string(dir.join("operstate"))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let speed_mbps = fs::read_to_string(dir.join("speed"))
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok());
    let statistics = dir.join("statistics");
    let rx_bytes = fs::read_to_string(statistics.join("rx_bytes"))
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let tx_bytes = fs::read_to_string(statistics.join("tx_bytes"))
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let has_ipv4 = ip.is_some();
    Some(NetIfaceRaw {
        name: name.to_string(),
        operstate,
        has_ipv4,
        speed_mbps,
        rx_bytes,
        tx_bytes,
        ip,
    })
}

pub fn choose_interface(candidates: &[NetIfaceRaw], requested: &str) -> Option<usize> {
    if requested != "auto" {
        return candidates
            .iter()
            .position(|candidate| candidate.name == requested);
    }
    let eligible: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| {
            !is_virtual_interface(&candidate.name) && candidate.operstate != "down"
        })
        .map(|(index, _)| index)
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let with_ipv4: Vec<usize> = eligible
        .iter()
        .copied()
        .filter(|index| candidates[*index].has_ipv4)
        .collect();
    let pool = if with_ipv4.is_empty() {
        eligible
    } else {
        with_ipv4
    };
    pool.into_iter().min_by(|left, right| {
        let a = &candidates[*left];
        let b = &candidates[*right];
        let speed_a = a.speed_mbps.unwrap_or(0);
        let speed_b = b.speed_mbps.unwrap_or(0);
        let bytes_a = a.rx_bytes.saturating_add(a.tx_bytes);
        let bytes_b = b.rx_bytes.saturating_add(b.tx_bytes);
        speed_b
            .cmp(&speed_a)
            .then_with(|| bytes_b.cmp(&bytes_a))
            .then_with(|| a.name.cmp(&b.name))
    })
}

pub struct NetworkRateSampler {
    last: Option<(u64, u64, u64, String)>,
    down_hist: VecDeque<f64>,
    up_hist: VecDeque<f64>,
}

impl NetworkRateSampler {
    pub fn new() -> Self {
        Self {
            last: None,
            down_hist: VecDeque::new(),
            up_hist: VecDeque::new(),
        }
    }

    pub fn update(&mut self, now_ms: u64, raw: &NetIfaceRaw) -> NetworkMetrics {
        if self
            .last
            .as_ref()
            .is_some_and(|(_, _, _, iface)| iface != &raw.name)
        {
            self.last = None;
            self.down_hist.clear();
            self.up_hist.clear();
        }
        let mut down_bps = 0.0;
        let mut up_bps = 0.0;
        if let Some((last_ms, last_rx, last_tx, _)) = self.last
            && now_ms > last_ms
        {
            let dt_ms = (now_ms - last_ms) as f64;
            let rx_delta = raw.rx_bytes.saturating_sub(last_rx);
            let tx_delta = raw.tx_bytes.saturating_sub(last_tx);
            down_bps = rx_delta as f64 * 1000.0 / dt_ms;
            up_bps = tx_delta as f64 * 1000.0 / dt_ms;
        }
        self.down_hist.push_back(down_bps);
        self.up_hist.push_back(up_bps);
        while self.down_hist.len() > MAX_HISTORY {
            self.down_hist.pop_front();
        }
        while self.up_hist.len() > MAX_HISTORY {
            self.up_hist.pop_front();
        }
        self.last = Some((now_ms, raw.rx_bytes, raw.tx_bytes, raw.name.clone()));
        NetworkMetrics {
            iface: raw.name.clone(),
            ip: raw.ip.clone(),
            speed_mbps: raw.speed_mbps,
            rx_bytes: raw.rx_bytes,
            tx_bytes: raw.tx_bytes,
            down_bps,
            up_bps,
            down_hist: self.down_hist.iter().copied().collect(),
            up_hist: self.up_hist.iter().copied().collect(),
        }
    }
}

impl Default for NetworkRateSampler {
    fn default() -> Self {
        Self::new()
    }
}
