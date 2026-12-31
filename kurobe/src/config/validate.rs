use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_yaml::{Mapping, Value};

use crate::config::model::{
    AlertTint, AlertsConfig, AwayConfig, Config, DeviceSection, DisplaySection, LayoutConfig,
    NetworkSection, NightConfig, NightMode, SensorsSection, ThemeOverrides, TimeOfDay, TintStyle,
};
use crate::tx::scheduler::{SlowConfig, TxMode};

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedConfig {
    pub config: Config,
    pub warnings: Vec<String>,
}

fn fnum(value: f64) -> String {
    if value == value.trunc() {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

fn row_get<'a>(map: &'a Mapping, key: &str) -> Option<&'a Value> {
    map.iter().find_map(|(candidate, value)| {
        if candidate.as_str() == Some(key) {
            Some(value)
        } else {
            None
        }
    })
}

fn push_warning(
    warnings: &mut Vec<String>,
    key: &str,
    reason: &str,
    default_repr: &str,
    current_repr: Option<String>,
) {
    let action = match current_repr {
        Some(current) => format!("keeping {current}"),
        None => format!("using {default_repr}"),
    };
    warnings.push(format!("config: {key}: {reason}; {action}"));
}

fn section_warning(warnings: &mut Vec<String>, key: &str, current_present: bool) {
    let action = if current_present {
        "keeping previous configuration"
    } else {
        "using defaults"
    };
    warnings.push(format!("config: {key}: expected mapping; {action}"));
}

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

fn number_value(
    value: &Value,
    key: &str,
    min: f64,
    max: f64,
    default: f64,
    current: Option<f64>,
    warnings: &mut Vec<String>,
) -> f64 {
    match number_of(value) {
        Some(parsed) => {
            if parsed >= min && parsed <= max {
                parsed
            } else {
                push_warning(
                    warnings,
                    key,
                    &format!(
                        "{} is out of range ({}..{})",
                        fnum(parsed),
                        fnum(min),
                        fnum(max)
                    ),
                    &fnum(default),
                    current.map(fnum),
                );
                current.unwrap_or(default)
            }
        }
        None => {
            push_warning(
                warnings,
                key,
                "expected number",
                &fnum(default),
                current.map(fnum),
            );
            current.unwrap_or(default)
        }
    }
}

fn integer_value(
    value: &Value,
    key: &str,
    min: i64,
    max: i64,
    default: i64,
    current: Option<i64>,
    warnings: &mut Vec<String>,
) -> i64 {
    match value {
        Value::Number(number) => match number.as_i64() {
            Some(parsed) => {
                if parsed >= min && parsed <= max {
                    parsed
                } else {
                    push_warning(
                        warnings,
                        key,
                        &format!("{parsed} is out of range ({min}..{max})"),
                        &default.to_string(),
                        current.map(|value| value.to_string()),
                    );
                    current.unwrap_or(default)
                }
            }
            None => {
                push_warning(
                    warnings,
                    key,
                    "expected integer",
                    &default.to_string(),
                    current.map(|value| value.to_string()),
                );
                current.unwrap_or(default)
            }
        },
        _ => {
            push_warning(
                warnings,
                key,
                "expected integer",
                &default.to_string(),
                current.map(|value| value.to_string()),
            );
            current.unwrap_or(default)
        }
    }
}

fn bool_value(
    value: &Value,
    key: &str,
    default: bool,
    current: Option<bool>,
    warnings: &mut Vec<String>,
) -> bool {
    match value {
        Value::Bool(parsed) => *parsed,
        _ => {
            push_warning(
                warnings,
                key,
                "expected boolean",
                &default.to_string(),
                current.map(|value| value.to_string()),
            );
            current.unwrap_or(default)
        }
    }
}

fn enum_string_value(
    value: &Value,
    key: &str,
    allowed: &[&str],
    default: &str,
    current: Option<&str>,
    warnings: &mut Vec<String>,
) -> String {
    match value {
        Value::String(parsed) => {
            if allowed.contains(&parsed.as_str()) {
                parsed.clone()
            } else {
                push_warning(
                    warnings,
                    key,
                    &format!("{parsed} is not one of {}", allowed.join(", ")),
                    default,
                    current.map(str::to_string),
                );
                current.unwrap_or(default).to_string()
            }
        }
        _ => {
            push_warning(
                warnings,
                key,
                "expected string",
                default,
                current.map(str::to_string),
            );
            current.unwrap_or(default).to_string()
        }
    }
}

fn int_enum_value(
    value: &Value,
    key: &str,
    allowed: &[i64],
    default: i64,
    current: Option<i64>,
    warnings: &mut Vec<String>,
) -> i64 {
    match value {
        Value::Number(number) => match number.as_i64() {
            Some(parsed) => {
                if allowed.contains(&parsed) {
                    parsed
                } else {
                    let allowed_list = allowed
                        .iter()
                        .map(|value| value.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    push_warning(
                        warnings,
                        key,
                        &format!("{parsed} is not one of {allowed_list}"),
                        &default.to_string(),
                        current.map(|value| value.to_string()),
                    );
                    current.unwrap_or(default)
                }
            }
            None => {
                push_warning(
                    warnings,
                    key,
                    "expected integer",
                    &default.to_string(),
                    current.map(|value| value.to_string()),
                );
                current.unwrap_or(default)
            }
        },
        _ => {
            push_warning(
                warnings,
                key,
                "expected integer",
                &default.to_string(),
                current.map(|value| value.to_string()),
            );
            current.unwrap_or(default)
        }
    }
}

fn pair_value(
    value: &Value,
    key: &str,
    min: f64,
    max: f64,
    default: [f64; 2],
    current: Option<[f64; 2]>,
    warnings: &mut Vec<String>,
) -> [f64; 2] {
    let default_repr = format!("{},{}", fnum(default[0]), fnum(default[1]));
    let current_repr = current.map(|pair| format!("{},{}", fnum(pair[0]), fnum(pair[1])));
    let fallback = current.unwrap_or(default);
    let Some(sequence) = value.as_sequence() else {
        push_warning(
            warnings,
            key,
            "expected list of 2 numbers",
            &default_repr,
            current_repr,
        );
        return fallback;
    };
    if sequence.len() != 2 {
        push_warning(
            warnings,
            key,
            "expected list of 2 numbers",
            &default_repr,
            current_repr,
        );
        return fallback;
    }
    let (Some(first), Some(second)) = (number_of(&sequence[0]), number_of(&sequence[1])) else {
        push_warning(
            warnings,
            key,
            "expected list of 2 numbers",
            &default_repr,
            current_repr,
        );
        return fallback;
    };
    if first <= second && first >= min && second <= max {
        [first, second]
    } else {
        push_warning(
            warnings,
            key,
            &format!(
                "expected two ascending numbers within {}..{}",
                fnum(min),
                fnum(max)
            ),
            &default_repr,
            current_repr,
        );
        fallback
    }
}

fn option_trimmed_string(
    value: &Value,
    key: &str,
    current: Option<Option<String>>,
    warnings: &mut Vec<String>,
) -> Option<String> {
    if value.is_null() {
        return None;
    }
    match value {
        Value::String(parsed) => {
            let trimmed = parsed.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => {
            let current_repr = current
                .as_ref()
                .map(|value| value.clone().unwrap_or_else(|| "none".to_string()));
            push_warning(warnings, key, "expected string", "none", current_repr);
            current.unwrap_or(None)
        }
    }
}

fn option_path(
    value: &Value,
    key: &str,
    current: Option<Option<PathBuf>>,
    warnings: &mut Vec<String>,
) -> Option<PathBuf> {
    if value.is_null() {
        return None;
    }
    match value {
        Value::String(parsed) => {
            let trimmed = parsed.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            }
        }
        _ => {
            let current_repr = current.as_ref().map(|value| {
                value
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "none".to_string())
            });
            push_warning(warnings, key, "expected string", "none", current_repr);
            current.unwrap_or(None)
        }
    }
}

fn validate_layout(
    value: Option<&Value>,
    current: Option<&LayoutConfig>,
    warnings: &mut Vec<String>,
) -> LayoutConfig {
    let Some(value) = value else {
        return LayoutConfig::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "layout", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = LayoutConfig::default();
    if let Some(item) = row_get(map, "logo_h") {
        out.logo_h = integer_value(
            item,
            "layout.logo_h",
            4,
            64,
            22,
            current.map(|config| i64::from(config.logo_h)),
            warnings,
        ) as u32;
    }
    out
}

fn validate_slow(
    value: Option<&Value>,
    current: Option<&SlowConfig>,
    warnings: &mut Vec<String>,
) -> SlowConfig {
    let Some(value) = value else {
        return SlowConfig::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "display.slow", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = SlowConfig::default();
    if let Some(item) = row_get(map, "noncritical_s") {
        out.noncritical_s = number_value(
            item,
            "display.slow.noncritical_s",
            0.5,
            3600.0,
            10.0,
            current.map(|slow| slow.noncritical_s),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "band_every") {
        out.band_every = integer_value(
            item,
            "display.slow.band_every",
            1,
            1000,
            5,
            current.map(|slow| i64::from(slow.band_every)),
            warnings,
        ) as u32;
    }
    if let Some(item) = row_get(map, "rotate_s") {
        out.rotate_s = integer_value(
            item,
            "display.slow.rotate_s",
            1,
            86_400,
            30,
            current.map(|slow| i64::from(slow.rotate_s)),
            warnings,
        ) as u32;
    }
    out
}

fn parse_usb_id(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || !hex.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(hex, 16).ok()
}

fn usb_id_value(
    value: &Value,
    key: &str,
    default: u16,
    current: Option<u16>,
    warnings: &mut Vec<String>,
) -> u16 {
    let default_repr = format!("0x{default:04x}");
    let current_repr = current.map(|value| format!("0x{value:04x}"));
    match value {
        Value::Number(number) => match number.as_i64() {
            Some(parsed) if (0..=0xFFFF).contains(&parsed) => parsed as u16,
            Some(parsed) => {
                push_warning(
                    warnings,
                    key,
                    &format!("{parsed} is not a USB id (hex, 0..FFFF)"),
                    &default_repr,
                    current_repr,
                );
                current.unwrap_or(default)
            }
            None => {
                push_warning(
                    warnings,
                    key,
                    "expected integer",
                    &default_repr,
                    current_repr,
                );
                current.unwrap_or(default)
            }
        },
        Value::String(text) => match parse_usb_id(text) {
            Some(parsed) => parsed,
            None => {
                let shown = text.trim();
                push_warning(
                    warnings,
                    key,
                    &format!("{shown} is not a USB id (hex, 0..FFFF)"),
                    &default_repr,
                    current_repr,
                );
                current.unwrap_or(default)
            }
        },
        _ => {
            push_warning(
                warnings,
                key,
                "expected string",
                &default_repr,
                current_repr,
            );
            current.unwrap_or(default)
        }
    }
}

fn validate_device(
    value: Option<&Value>,
    current: Option<&DeviceSection>,
    warnings: &mut Vec<String>,
) -> DeviceSection {
    let Some(value) = value else {
        return DeviceSection::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "display.device", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = DeviceSection::default();
    if let Some(item) = row_get(map, "profile") {
        let default = "turzx-rev-a";
        let current_value = current.map(|device| device.profile.clone());
        out.profile = match item {
            Value::String(parsed)
                if matches!(
                    parsed.as_str(),
                    "turzx-rev-a"
                        | "turzx-rev-c"
                        | "turzx-rev-c-2inch"
                        | "turzx-rev-c-5inch"
                        | "turzx-rev-c-8inch"
                        | "auto"
                ) =>
            {
                parsed.clone()
            }
            Value::String(parsed) => {
                push_warning(
                    warnings,
                    "display.device.profile",
                    &format!(
                        "'{parsed}' is not supported (expected turzx-rev-a, turzx-rev-c, turzx-rev-c-2inch, turzx-rev-c-5inch, turzx-rev-c-8inch, or auto)"
                    ),
                    default,
                    current_value.clone(),
                );
                current_value.unwrap_or_else(|| default.to_string())
            }
            _ => {
                push_warning(
                    warnings,
                    "display.device.profile",
                    "expected string",
                    default,
                    current_value.clone(),
                );
                current_value.unwrap_or_else(|| default.to_string())
            }
        };
    }
    if let Some(item) = row_get(map, "vid") {
        out.vid = usb_id_value(
            item,
            "display.device.vid",
            0x1A86,
            current.map(|d| d.vid),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "pid") {
        out.pid = usb_id_value(
            item,
            "display.device.pid",
            0x5722,
            current.map(|d| d.pid),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "serial") {
        out.serial = option_trimmed_string(
            item,
            "display.device.serial",
            current.map(|device| device.serial.clone()),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "port") {
        out.port = option_path(
            item,
            "display.device.port",
            current.map(|device| device.port.clone()),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "index") {
        out.index = integer_value(
            item,
            "display.device.index",
            0,
            255,
            0,
            current.map(|device| device.index as i64),
            warnings,
        ) as usize;
    }
    out
}

fn validate_display(
    value: Option<&Value>,
    current: Option<&DisplaySection>,
    warnings: &mut Vec<String>,
) -> DisplaySection {
    let Some(value) = value else {
        return DisplaySection::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "display", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = DisplaySection::default();
    if let Some(item) = row_get(map, "rotate") {
        out.rotate = int_enum_value(
            item,
            "display.rotate",
            &[0, 90, 180, 270],
            90,
            current.map(|display| i64::from(display.rotate)),
            warnings,
        ) as u16;
    }
    if let Some(item) = row_get(map, "brightness") {
        out.brightness = integer_value(
            item,
            "display.brightness",
            0,
            100,
            100,
            current.map(|display| i64::from(display.brightness)),
            warnings,
        ) as u8;
    }
    if let Some(item) = row_get(map, "tile") {
        const TILES: &[i64] = &[1, 2, 4, 5, 8, 10, 16, 20, 32, 40, 80, 160];
        let current_tile = current.map(|display| i64::from(display.tile));
        out.tile = match item {
            Value::Number(number) => match number.as_i64() {
                Some(parsed) if TILES.contains(&parsed) => parsed as u32,
                Some(parsed) => {
                    push_warning(
                        warnings,
                        "display.tile",
                        &format!("{parsed} does not divide 320 and 480"),
                        "2",
                        current_tile.map(|value| value.to_string()),
                    );
                    current_tile.unwrap_or(2) as u32
                }
                None => {
                    push_warning(
                        warnings,
                        "display.tile",
                        "expected integer",
                        "2",
                        current_tile.map(|value| value.to_string()),
                    );
                    current_tile.unwrap_or(2) as u32
                }
            },
            _ => {
                push_warning(
                    warnings,
                    "display.tile",
                    "expected integer",
                    "2",
                    current_tile.map(|value| value.to_string()),
                );
                current_tile.unwrap_or(2) as u32
            }
        };
    }
    if let Some(item) = row_get(map, "merge_gap") {
        out.merge_gap = integer_value(
            item,
            "display.merge_gap",
            0,
            40,
            4,
            current.map(|display| i64::from(display.merge_gap)),
            warnings,
        ) as u32;
    }
    if let Some(item) = row_get(map, "max_block_px") {
        out.max_block_px = integer_value(
            item,
            "display.max_block_px",
            320,
            51_200,
            12_800,
            current.map(|display| i64::from(display.max_block_px)),
            warnings,
        ) as u32;
    }
    if let Some(item) = row_get(map, "refresh_band") {
        out.refresh_band = integer_value(
            item,
            "display.refresh_band",
            0,
            480,
            8,
            current.map(|display| i64::from(display.refresh_band)),
            warnings,
        ) as u32;
    }
    if let Some(item) = row_get(map, "band_budget") {
        out.band_budget = integer_value(
            item,
            "display.band_budget",
            0,
            10_000_000,
            24_000,
            current.map(|display| display.band_budget as i64),
            warnings,
        ) as usize;
    }
    if let Some(item) = row_get(map, "bulk_px") {
        out.bulk_px = integer_value(
            item,
            "display.bulk_px",
            1,
            153_600,
            6_000,
            current.map(|display| i64::from(display.bulk_px)),
            warnings,
        ) as u32;
    }
    if let Some(item) = row_get(map, "flood_bytes") {
        out.flood_bytes = integer_value(
            item,
            "display.flood_bytes",
            0,
            16_000_000,
            2_200_000,
            current.map(|display| display.flood_bytes as i64),
            warnings,
        ) as usize;
    }
    if let Some(item) = row_get(map, "mode") {
        let mode = enum_string_value(
            item,
            "display.mode",
            &["normal", "slow"],
            "normal",
            current.map(|display| match display.mode {
                TxMode::Normal => "normal",
                TxMode::Slow => "slow",
            }),
            warnings,
        );
        out.mode = if mode == "slow" {
            TxMode::Slow
        } else {
            TxMode::Normal
        };
    }
    if let Some(item) = row_get(map, "tx_budget_bytes") {
        let current_value = current.map(|display| display.tx_budget_bytes as i64);
        let current_repr = current.map(|display| display.tx_budget_bytes.to_string());
        let parsed = match item {
            Value::Number(number) => number.as_i64(),
            _ => None,
        };
        out.tx_budget_bytes = match parsed {
            Some(value) if (0..=10_000_000).contains(&value) => {
                if (1..=1023).contains(&value) {
                    push_warning(
                        warnings,
                        "display.tx_budget_bytes",
                        &format!("{value} is below 1024"),
                        "1024",
                        current_repr,
                    );
                    current
                        .map(|display| display.tx_budget_bytes)
                        .unwrap_or(1024)
                } else {
                    value as usize
                }
            }
            Some(value) => {
                push_warning(
                    warnings,
                    "display.tx_budget_bytes",
                    &format!("{value} is out of range (0..10000000)"),
                    "0",
                    current_repr,
                );
                current_value.unwrap_or(0) as usize
            }
            None => {
                push_warning(
                    warnings,
                    "display.tx_budget_bytes",
                    "expected integer",
                    "0",
                    current_repr,
                );
                current_value.unwrap_or(0) as usize
            }
        };
    }
    out.slow = validate_slow(
        row_get(map, "slow"),
        current.map(|display| &display.slow),
        warnings,
    );
    out.device = validate_device(
        row_get(map, "device"),
        current.map(|display| &display.device),
        warnings,
    );
    out
}

fn validate_sensors(
    value: Option<&Value>,
    current: Option<&SensorsSection>,
    warnings: &mut Vec<String>,
) -> SensorsSection {
    let Some(value) = value else {
        return SensorsSection::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "sensors", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = SensorsSection::default();
    if let Some(item) = row_get(map, "fast_s") {
        out.fast_s = number_value(
            item,
            "sensors.fast_s",
            0.1,
            60.0,
            1.0,
            current.map(|sensors| sensors.fast_s),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "storage_s") {
        out.storage_s = number_value(
            item,
            "sensors.storage_s",
            0.5,
            3600.0,
            10.0,
            current.map(|sensors| sensors.storage_s),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "procs_s") {
        out.procs_s = number_value(
            item,
            "sensors.procs_s",
            0.5,
            3600.0,
            3.0,
            current.map(|sensors| sensors.procs_s),
            warnings,
        );
    }
    out
}

fn validate_network(
    value: Option<&Value>,
    current: Option<&NetworkSection>,
    warnings: &mut Vec<String>,
) -> NetworkSection {
    let Some(value) = value else {
        return NetworkSection::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "network", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = NetworkSection::default();
    if let Some(item) = row_get(map, "interface") {
        let current_repr = current.map(|network| network.interface.clone());
        out.interface = match item {
            Value::String(parsed) => {
                let trimmed = parsed.trim();
                if trimmed.is_empty() {
                    push_warning(
                        warnings,
                        "network.interface",
                        "must not be empty",
                        "auto",
                        current_repr,
                    );
                    current
                        .map(|network| network.interface.clone())
                        .unwrap_or_else(|| "auto".to_string())
                } else {
                    trimmed.to_string()
                }
            }
            _ => {
                push_warning(
                    warnings,
                    "network.interface",
                    "expected string",
                    "auto",
                    current_repr,
                );
                current
                    .map(|network| network.interface.clone())
                    .unwrap_or_else(|| "auto".to_string())
            }
        };
    }
    out
}

fn time_value(
    value: &Value,
    key: &str,
    default: TimeOfDay,
    current: Option<TimeOfDay>,
    warnings: &mut Vec<String>,
) -> TimeOfDay {
    match value {
        Value::String(text) => match TimeOfDay::parse(text) {
            Ok(parsed) => parsed,
            Err(_) => {
                push_warning(
                    warnings,
                    key,
                    &format!("'{text}' is not a valid time (HH:MM)"),
                    &default.format(),
                    current.map(|time| time.format()),
                );
                current.unwrap_or(default)
            }
        },
        _ => {
            push_warning(
                warnings,
                key,
                "expected string",
                &default.format(),
                current.map(|time| time.format()),
            );
            current.unwrap_or(default)
        }
    }
}

fn validate_night(
    value: Option<&Value>,
    current: Option<&NightConfig>,
    warnings: &mut Vec<String>,
) -> NightConfig {
    let Some(value) = value else {
        return NightConfig::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "night", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = NightConfig::default();
    if let Some(item) = row_get(map, "enabled") {
        out.enabled = bool_value(
            item,
            "night.enabled",
            false,
            current.map(|night| night.enabled),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "from") {
        out.from = time_value(
            item,
            "night.from",
            TimeOfDay {
                hour: 23,
                minute: 0,
            },
            current.map(|night| night.from),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "to") {
        out.to = time_value(
            item,
            "night.to",
            TimeOfDay { hour: 7, minute: 0 },
            current.map(|night| night.to),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "mode") {
        let mode = enum_string_value(
            item,
            "night.mode",
            &["dim", "off"],
            "dim",
            current.map(|night| match night.mode {
                NightMode::Dim => "dim",
                NightMode::Off => "off",
            }),
            warnings,
        );
        out.mode = if mode == "off" {
            NightMode::Off
        } else {
            NightMode::Dim
        };
    }
    if let Some(item) = row_get(map, "brightness") {
        out.brightness = integer_value(
            item,
            "night.brightness",
            0,
            100,
            10,
            current.map(|night| i64::from(night.brightness)),
            warnings,
        ) as u8;
    }
    out
}

fn validate_away(
    value: Option<&Value>,
    current: Option<&AwayConfig>,
    warnings: &mut Vec<String>,
) -> AwayConfig {
    let Some(value) = value else {
        return AwayConfig::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "away", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = AwayConfig::default();
    if let Some(item) = row_get(map, "enabled") {
        out.enabled = bool_value(
            item,
            "away.enabled",
            true,
            current.map(|away| away.enabled),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "text") {
        let current_value = current.map(|away| away.text.clone());
        out.text = match item {
            Value::String(parsed) => {
                let count = parsed.chars().count();
                if (1..=64).contains(&count) {
                    parsed.clone()
                } else {
                    push_warning(
                        warnings,
                        "away.text",
                        "must be 1..64 characters",
                        "Bye",
                        current_value.clone(),
                    );
                    current_value.unwrap_or_else(|| "Bye".to_string())
                }
            }
            _ => {
                push_warning(
                    warnings,
                    "away.text",
                    "expected string",
                    "Bye",
                    current_value.clone(),
                );
                current_value.unwrap_or_else(|| "Bye".to_string())
            }
        };
    }
    if let Some(item) = row_get(map, "subtitle") {
        out.subtitle = bool_value(
            item,
            "away.subtitle",
            true,
            current.map(|away| away.subtitle),
            warnings,
        );
    }
    out
}

fn validate_tint(
    value: Option<&Value>,
    current: Option<&AlertTint>,
    warnings: &mut Vec<String>,
) -> AlertTint {
    let Some(value) = value else {
        return AlertTint::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "alerts.tint", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = AlertTint::default();
    if let Some(item) = row_get(map, "enabled") {
        out.enabled = bool_value(
            item,
            "alerts.tint.enabled",
            true,
            current.map(|tint| tint.enabled),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "temp") {
        out.temp = pair_value(
            item,
            "alerts.tint.temp",
            0.0,
            150.0,
            [75.0, 95.0],
            current.map(|tint| tint.temp),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "load") {
        out.load = pair_value(
            item,
            "alerts.tint.load",
            0.0,
            100.0,
            [85.0, 100.0],
            current.map(|tint| tint.load),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "strength") {
        out.strength = number_value(
            item,
            "alerts.tint.strength",
            0.0,
            1.0,
            0.5,
            current.map(|tint| tint.strength),
            warnings,
        );
    }
    if let Some(item) = row_get(map, "steps") {
        out.steps = integer_value(
            item,
            "alerts.tint.steps",
            1,
            16,
            6,
            current.map(|tint| i64::from(tint.steps)),
            warnings,
        ) as u32;
    }
    if let Some(item) = row_get(map, "style") {
        let style = enum_string_value(
            item,
            "alerts.tint.style",
            &["background", "border", "both"],
            "background",
            current.map(|tint| match tint.style {
                TintStyle::Background => "background",
                TintStyle::Border => "border",
                TintStyle::Both => "both",
            }),
            warnings,
        );
        out.style = match style.as_str() {
            "border" => TintStyle::Border,
            "both" => TintStyle::Both,
            _ => TintStyle::Background,
        };
    }
    out
}

fn validate_alerts(
    value: Option<&Value>,
    current: Option<&AlertsConfig>,
    warnings: &mut Vec<String>,
) -> AlertsConfig {
    let Some(value) = value else {
        return AlertsConfig::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "alerts", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    AlertsConfig {
        tint: validate_tint(
            row_get(map, "tint"),
            current.map(|alerts| &alerts.tint),
            warnings,
        ),
    }
}

fn validate_theme(
    value: Option<&Value>,
    current: Option<&ThemeOverrides>,
    warnings: &mut Vec<String>,
) -> ThemeOverrides {
    let Some(value) = value else {
        return ThemeOverrides::default();
    };
    let Some(map) = value.as_mapping() else {
        section_warning(warnings, "theme", current.is_some());
        return current.cloned().unwrap_or_default();
    };
    let mut out = ThemeOverrides::default();
    if let Some(item) = row_get(map, "preset") {
        let current_value = current.map(|theme| theme.preset.clone());
        out.preset = match item {
            Value::String(parsed) if !parsed.trim().is_empty() => parsed.clone(),
            Value::String(_) => {
                push_warning(
                    warnings,
                    "theme.preset",
                    "expected string",
                    "default",
                    current_value.clone(),
                );
                current_value.unwrap_or_else(|| "default".to_string())
            }
            _ => {
                push_warning(
                    warnings,
                    "theme.preset",
                    "expected string",
                    "default",
                    current_value.clone(),
                );
                current_value.unwrap_or_else(|| "default".to_string())
            }
        };
    }
    if let Some(item) = row_get(map, "colors") {
        let current_colors = current.map(|theme| theme.colors.clone());
        match item.as_mapping() {
            Some(colors_map) => {
                let mut colors = BTreeMap::new();
                let mut valid = true;
                for (key, value) in colors_map {
                    let (Some(name), Some(text)) = (key.as_str(), value.as_str()) else {
                        valid = false;
                        break;
                    };
                    colors.insert(name.to_string(), text.to_string());
                }
                if valid {
                    out.colors = colors;
                } else {
                    push_warning(
                        warnings,
                        "theme.colors",
                        "expected mapping",
                        "defaults",
                        if current.is_some() {
                            Some("previous configuration".to_string())
                        } else {
                            None
                        },
                    );
                    out.colors = current_colors.unwrap_or_default();
                }
            }
            None => {
                push_warning(
                    warnings,
                    "theme.colors",
                    "expected mapping",
                    "defaults",
                    if current.is_some() {
                        Some("previous configuration".to_string())
                    } else {
                        None
                    },
                );
                out.colors = current_colors.unwrap_or_default();
            }
        }
    }
    if let Some(item) = row_get(map, "scale") {
        if item.is_null() {
            out.scale = None;
        } else {
            let current_value = current.and_then(|theme| theme.scale);
            let current_repr = current_value
                .map(|scale| format!("{},{},{}", fnum(scale[0]), fnum(scale[1]), fnum(scale[2])));
            let fallback = current_value;
            let sequence = item.as_sequence();
            let parsed = sequence.and_then(|seq| {
                if seq.len() != 3 {
                    return None;
                }
                Some((
                    number_of(&seq[0])?,
                    number_of(&seq[1])?,
                    number_of(&seq[2])?,
                ))
            });
            match parsed {
                Some((a, b, c)) if a <= b && b <= c && a >= 0.0 && c <= 150.0 => {
                    out.scale = Some([a, b, c]);
                }
                Some(_) => {
                    push_warning(
                        warnings,
                        "theme.scale",
                        "expected ascending 3 numbers in 0..150",
                        "none",
                        current_repr,
                    );
                    out.scale = fallback;
                }
                None => {
                    push_warning(
                        warnings,
                        "theme.scale",
                        "expected list of 3 numbers",
                        "none",
                        current_repr,
                    );
                    out.scale = fallback;
                }
            }
        }
    }
    if let Some(item) = row_get(map, "background") {
        if item.is_null() {
            out.background = None;
        } else {
            out.background = option_path(
                item,
                "theme.background",
                current.map(|theme| theme.background.clone()),
                warnings,
            );
        }
    }
    if let Some(item) = row_get(map, "logos") {
        if item.is_null() {
            out.logos = None;
        } else {
            let current_value = current.and_then(|theme| theme.logos.clone());
            match item.as_sequence() {
                Some(entries) => {
                    let strings: Vec<String> = entries
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .filter(|value| !value.trim().is_empty())
                        .collect();
                    if strings.len() != entries.len() {
                        push_warning(
                            warnings,
                            "theme.logos",
                            "expected non-empty strings",
                            "none",
                            current_value.as_ref().map(|logos| logos.join(",")),
                        );
                        out.logos = current_value;
                    } else if strings.len() > 2 {
                        warnings.push(
                            "config: theme.logos: expected at most 2 entries; using first 2"
                                .to_string(),
                        );
                        out.logos = Some(strings.into_iter().take(2).collect());
                    } else {
                        out.logos = Some(strings);
                    }
                }
                None => {
                    push_warning(
                        warnings,
                        "theme.logos",
                        "expected list",
                        "none",
                        current_value.as_ref().map(|logos| logos.join(",")),
                    );
                    out.logos = current_value;
                }
            }
        }
    }
    out
}

pub fn validate_config_text(text: &str, source: &str, current: Option<&Config>) -> LoadedConfig {
    let whole_action = if current.is_some() {
        "keeping previous configuration"
    } else {
        "using built-in defaults"
    };
    let fallback = current.cloned().unwrap_or_default();
    let parsed: Result<Value, serde_yaml::Error> = serde_yaml::from_str(text);
    let value = match parsed {
        Ok(value) => value,
        Err(error) => {
            return LoadedConfig {
                config: fallback,
                warnings: vec![format!("config: {source}: {error}; {whole_action}")],
            };
        }
    };
    let Some(map) = value.as_mapping() else {
        return LoadedConfig {
            config: fallback,
            warnings: vec![format!(
                "config: {source}: root must be a mapping; {whole_action}"
            )],
        };
    };

    let mut warnings = Vec::new();
    let mut config = Config::default();
    if let Some(item) = row_get(map, "refresh_s") {
        config.refresh_s = number_value(
            item,
            "refresh_s",
            0.05,
            10.0,
            1.0,
            current.map(|cfg| cfg.refresh_s),
            &mut warnings,
        );
    }
    if let Some(item) = row_get(map, "home_page")
        && !item.is_null()
    {
        let current_page = current.and_then(|cfg| cfg.home_page.clone());
        match item {
            Value::String(parsed) => config.home_page = Some(parsed.clone()),
            _ => {
                push_warning(
                    &mut warnings,
                    "home_page",
                    "expected string",
                    "none",
                    current_page.clone(),
                );
                config.home_page = current_page;
            }
        }
    }
    if let Some(item) = row_get(map, "stay_on_selected") {
        config.stay_on_selected = bool_value(
            item,
            "stay_on_selected",
            true,
            current.map(|cfg| cfg.stay_on_selected),
            &mut warnings,
        );
    }
    if let Some(item) = row_get(map, "peek_s") {
        config.peek_s = number_value(
            item,
            "peek_s",
            1.0,
            3600.0,
            30.0,
            current.map(|cfg| cfg.peek_s),
            &mut warnings,
        );
    }
    if let Some(item) = row_get(map, "rotate_s")
        && !item.is_null()
    {
        let current_value = current.and_then(|cfg| cfg.rotate_s);
        let current_repr = current_value
            .map(|value| value.to_string())
            .or_else(|| current.map(|_| "none".to_string()));
        let parsed = match item {
            Value::Number(number) => number.as_i64(),
            _ => None,
        };
        config.rotate_s = match parsed {
            Some(value) if (0..=86_400).contains(&value) => Some(value as u32),
            Some(value) => {
                push_warning(
                    &mut warnings,
                    "rotate_s",
                    &format!("{value} is out of range (0..86400)"),
                    "none",
                    current_repr,
                );
                current_value
            }
            None => {
                push_warning(
                    &mut warnings,
                    "rotate_s",
                    "expected integer",
                    "none",
                    current_repr,
                );
                current_value
            }
        };
    }
    config.layout = validate_layout(
        row_get(map, "layout"),
        current.map(|cfg| &cfg.layout),
        &mut warnings,
    );
    config.display = validate_display(
        row_get(map, "display"),
        current.map(|cfg| &cfg.display),
        &mut warnings,
    );
    config.sensors = validate_sensors(
        row_get(map, "sensors"),
        current.map(|cfg| &cfg.sensors),
        &mut warnings,
    );
    config.network = validate_network(
        row_get(map, "network"),
        current.map(|cfg| &cfg.network),
        &mut warnings,
    );
    config.night = validate_night(
        row_get(map, "night"),
        current.map(|cfg| &cfg.night),
        &mut warnings,
    );
    config.away = validate_away(
        row_get(map, "away"),
        current.map(|cfg| &cfg.away),
        &mut warnings,
    );
    config.alerts = validate_alerts(
        row_get(map, "alerts"),
        current.map(|cfg| &cfg.alerts),
        &mut warnings,
    );
    config.theme = validate_theme(
        row_get(map, "theme"),
        current.map(|cfg| &cfg.theme),
        &mut warnings,
    );
    if let Some(item) = row_get(map, "hot_reload") {
        config.hot_reload = bool_value(
            item,
            "hot_reload",
            true,
            current.map(|cfg| cfg.hot_reload),
            &mut warnings,
        );
    }
    LoadedConfig { config, warnings }
}

pub fn enforce_panel_rotation(cfg: &mut Config) -> Option<String> {
    let value = cfg.display.rotate;
    if value == 0 || value == 180 {
        cfg.display.rotate = 90;
        Some(format!(
            "config: display.rotate: {value} is not valid for the 320x480 panel; using 90"
        ))
    } else {
        None
    }
}

pub fn validate_home_page(cfg: &mut Config, page_ids: &[String]) -> Option<String> {
    let id = cfg.home_page.clone()?;
    if page_ids.contains(&id) {
        return None;
    }
    cfg.home_page = None;
    Some(format!(
        "config: home_page '{id}' does not match any enabled page; using first page"
    ))
}
