use chrono::Timelike;

use crate::config::model::{Config, NightConfig, NightMode, TimeOfDay};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerCommand {
    ScreenOn,
    ScreenOff,
    SetBrightness(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PowerInput {
    Brightness(u8),
    UserOff,
    PageSelected,
    Away,
    AwayEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectivePower {
    pub panel_on: bool,
    pub brightness: Option<u8>,
    pub night: Option<NightEffect>,
}

struct DesiredPower {
    panel_on: bool,
    brightness: Option<u8>,
    night: Option<NightEffect>,
}

pub struct PowerController {
    base_brightness: u8,
    user_off: bool,
    away_active: bool,
    last_panel_on: Option<bool>,
    last_brightness: Option<u8>,
    effective: EffectivePower,
}

impl PowerController {
    pub fn new(cfg: &Config) -> Self {
        Self {
            base_brightness: cfg.display.brightness,
            user_off: false,
            away_active: false,
            last_panel_on: None,
            last_brightness: None,
            effective: EffectivePower {
                panel_on: false,
                brightness: None,
                night: None,
            },
        }
    }

    pub fn base_brightness(&self) -> u8 {
        self.base_brightness
    }

    pub fn user_off(&self) -> bool {
        self.user_off
    }

    pub fn effective(&self) -> EffectivePower {
        self.effective
    }

    fn desired(&self, cfg: &Config, now: TimeOfDay) -> DesiredPower {
        if self.away_active {
            return DesiredPower {
                panel_on: true,
                brightness: Some(self.base_brightness),
                night: None,
            };
        }
        if self.user_off {
            return DesiredPower {
                panel_on: false,
                brightness: None,
                night: None,
            };
        }
        match night_effect(&cfg.night, now) {
            Some(NightEffect::Dim(brightness)) => DesiredPower {
                panel_on: true,
                brightness: Some(brightness),
                night: Some(NightEffect::Dim(brightness)),
            },
            Some(NightEffect::Off) => DesiredPower {
                panel_on: false,
                brightness: None,
                night: Some(NightEffect::Off),
            },
            None => DesiredPower {
                panel_on: true,
                brightness: Some(self.base_brightness),
                night: None,
            },
        }
    }

    pub fn apply(
        &mut self,
        input: PowerInput,
        cfg: &Config,
        now: TimeOfDay,
    ) -> Result<Vec<PowerCommand>, String> {
        match input {
            PowerInput::Brightness(percent) => {
                if percent > 100 {
                    return Err(format!(
                        "brightness out of range: {percent} (expected 0-100)"
                    ));
                }
                self.base_brightness = percent;
                self.user_off = false;
            }
            PowerInput::UserOff => self.user_off = true,
            PowerInput::PageSelected => self.user_off = false,
            PowerInput::Away => self.away_active = true,
            PowerInput::AwayEnd => self.away_active = false,
        }
        Ok(self.tick(cfg, now))
    }

    pub fn tick(&mut self, cfg: &Config, now: TimeOfDay) -> Vec<PowerCommand> {
        let desired = self.desired(cfg, now);
        let mut commands = Vec::new();
        match (self.last_panel_on, desired.panel_on) {
            (None, false) => commands.push(PowerCommand::ScreenOff),
            (None, true) => {
                commands.push(PowerCommand::ScreenOn);
                commands.push(PowerCommand::SetBrightness(
                    desired.brightness.unwrap_or(self.base_brightness),
                ));
            }
            (Some(true), false) => commands.push(PowerCommand::ScreenOff),
            (Some(false), true) => {
                commands.push(PowerCommand::ScreenOn);
                if let Some(brightness) = desired.brightness {
                    commands.push(PowerCommand::SetBrightness(brightness));
                }
            }
            (Some(true), true) => {
                if self.last_brightness != desired.brightness
                    && let Some(brightness) = desired.brightness
                {
                    commands.push(PowerCommand::SetBrightness(brightness));
                }
            }
            (Some(false), false) => {}
        }
        self.last_panel_on = Some(desired.panel_on);
        self.last_brightness = if desired.panel_on {
            desired.brightness
        } else {
            None
        };
        self.effective = EffectivePower {
            panel_on: desired.panel_on,
            brightness: desired.brightness,
            night: desired.night,
        };
        commands
    }
}
