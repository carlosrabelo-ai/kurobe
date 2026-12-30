use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::tx::scheduler::{SlowConfig, TxMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NightMode {
    Dim,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TintStyle {
    Background,
    Border,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    pub hour: u8,
    pub minute: u8,
}

impl TimeOfDay {
    pub fn parse(text: &str) -> Result<Self, String> {
        let bytes = text.as_bytes();
        if bytes.len() != 5
            || bytes[2] != b':'
            || !bytes[0].is_ascii_digit()
            || !bytes[1].is_ascii_digit()
            || !bytes[3].is_ascii_digit()
            || !bytes[4].is_ascii_digit()
        {
            return Err(format!("not a valid time (HH:MM): {text}"));
        }
        let hour = (bytes[0] - b'0') * 10 + (bytes[1] - b'0');
        let minute = (bytes[3] - b'0') * 10 + (bytes[4] - b'0');
        if hour > 23 || minute > 59 {
            return Err(format!("not a valid time (HH:MM): {text}"));
        }
        Ok(Self { hour, minute })
    }

    pub fn as_minutes(self) -> u16 {
        u16::from(self.hour) * 60 + u16::from(self.minute)
    }

    pub fn format(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub refresh_s: f64,
    pub home_page: Option<String>,
    pub stay_on_selected: bool,
    pub peek_s: f64,
    pub rotate_s: Option<u32>,
    pub layout: LayoutConfig,
    pub display: DisplaySection,
    pub sensors: SensorsSection,
    pub network: NetworkSection,
    pub night: NightConfig,
    pub away: AwayConfig,
    pub alerts: AlertsConfig,
    pub theme: ThemeOverrides,
    pub hot_reload: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            refresh_s: 1.0,
            home_page: None,
            stay_on_selected: true,
            peek_s: 30.0,
            rotate_s: None,
            layout: LayoutConfig::default(),
            display: DisplaySection::default(),
            sensors: SensorsSection::default(),
            network: NetworkSection::default(),
            night: NightConfig::default(),
            away: AwayConfig::default(),
            alerts: AlertsConfig::default(),
            theme: ThemeOverrides::default(),
            hot_reload: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutConfig {
    pub logo_h: u32,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self { logo_h: 22 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplaySection {
    pub rotate: u16,
    pub brightness: u8,
    pub tile: u32,
    pub merge_gap: u32,
    pub max_block_px: u32,
    pub refresh_band: u32,
    pub band_budget: usize,
    pub bulk_px: u32,
    pub flood_bytes: usize,
    pub mode: TxMode,
    pub tx_budget_bytes: usize,
    pub slow: SlowConfig,
    pub device: DeviceSection,
}

impl Default for DisplaySection {
    fn default() -> Self {
        Self {
            rotate: 90,
            brightness: 100,
            tile: 2,
            merge_gap: 4,
            max_block_px: 12_800,
            refresh_band: 8,
            band_budget: 24_000,
            bulk_px: 6_000,
            flood_bytes: 2_200_000,
            mode: TxMode::Normal,
            tx_budget_bytes: 0,
            slow: SlowConfig::default(),
            device: DeviceSection::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceSection {
    pub profile: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
    pub port: Option<PathBuf>,
    pub index: usize,
}

impl Default for DeviceSection {
    fn default() -> Self {
        Self {
            profile: "turzx-rev-a".to_string(),
            vid: 0x1A86,
            pid: 0x5722,
            serial: None,
            port: None,
            index: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SensorsSection {
    pub fast_s: f64,
    pub storage_s: f64,
    pub procs_s: f64,
}

impl Default for SensorsSection {
    fn default() -> Self {
        Self {
            fast_s: 1.0,
            storage_s: 10.0,
            procs_s: 3.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkSection {
    pub interface: String,
}

impl Default for NetworkSection {
    fn default() -> Self {
        Self {
            interface: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NightConfig {
    pub enabled: bool,
    pub from: TimeOfDay,
    pub to: TimeOfDay,
    pub mode: NightMode,
    pub brightness: u8,
}

impl Default for NightConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            from: TimeOfDay {
                hour: 23,
                minute: 0,
            },
            to: TimeOfDay { hour: 7, minute: 0 },
            mode: NightMode::Dim,
            brightness: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AwayConfig {
    pub enabled: bool,
    pub text: String,
    pub subtitle: bool,
}

impl Default for AwayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            text: "Bye".to_string(),
            subtitle: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AlertsConfig {
    pub tint: AlertTint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlertTint {
    pub enabled: bool,
    pub temp: [f64; 2],
    pub load: [f64; 2],
    pub strength: f64,
    pub steps: u32,
    pub style: TintStyle,
}

impl Default for AlertTint {
    fn default() -> Self {
        Self {
            enabled: true,
            temp: [75.0, 95.0],
            load: [85.0, 100.0],
            strength: 0.5,
            steps: 6,
            style: TintStyle::Background,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeOverrides {
    pub preset: String,
    pub colors: BTreeMap<String, String>,
    pub scale: Option<[f64; 3]>,
    pub background: Option<PathBuf>,
    pub logos: Option<Vec<String>>,
}

impl Default for ThemeOverrides {
    fn default() -> Self {
        Self {
            preset: "default".to_string(),
            colors: BTreeMap::new(),
            scale: None,
            background: None,
            logos: None,
        }
    }
}
