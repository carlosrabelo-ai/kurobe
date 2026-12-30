use chrono::Timelike;

use crate::config::model::{NightConfig, NightMode, TimeOfDay};

pub fn current_time_of_day() -> TimeOfDay {
    let now = chrono::Local::now();
    TimeOfDay {
        hour: now.hour() as u8,
        minute: now.minute() as u8,
    }
}

pub fn night_active(now: TimeOfDay, from: TimeOfDay, to: TimeOfDay) -> bool {
    if from == to {
        return false;
    }
    let current = now.as_minutes();
    let start = from.as_minutes();
    let end = to.as_minutes();
    if start < end {
        current >= start && current < end
    } else {
        current >= start || current < end
    }
}

pub fn validate_night_window(cfg: &NightConfig) -> Option<String> {
    if cfg.from == cfg.to {
        Some(format!(
            "config: night: from and to are equal ('{}'); schedule disabled",
            cfg.from.format()
        ))
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NightEffect {
    Dim(u8),
    Off,
}

pub fn night_effect(cfg: &NightConfig, now: TimeOfDay) -> Option<NightEffect> {
    if !cfg.enabled || cfg.from == cfg.to || !night_active(now, cfg.from, cfg.to) {
        return None;
    }
    match cfg.mode {
        NightMode::Dim => Some(NightEffect::Dim(cfg.brightness)),
        NightMode::Off => Some(NightEffect::Off),
    }
}
