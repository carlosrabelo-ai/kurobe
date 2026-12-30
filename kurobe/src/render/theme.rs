use std::fs;
use std::path::{Path, PathBuf};

use serde_yaml::{Mapping, Value};

use crate::config::model::ThemeOverrides;
use crate::gfx::canvas::Rgba;
use crate::render::palette::parse_color;

pub const THEME_COLOR_NAMES: &[&str] = &[
    "white", "dim", "cyan", "blue", "green", "yellow", "orange", "magenta", "red", "panel",
    "border", "bg",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeColors {
    pub white: Rgba,
    pub dim: Rgba,
    pub cyan: Rgba,
    pub blue: Rgba,
    pub green: Rgba,
    pub yellow: Rgba,
    pub orange: Rgba,
    pub magenta: Rgba,
    pub red: Rgba,
    pub panel: Rgba,
    pub border: Rgba,
    pub bg: Rgba,
}

impl ThemeColors {
    pub fn get(&self, name: &str) -> Option<Rgba> {
        match name {
            "white" => Some(self.white),
            "dim" => Some(self.dim),
            "cyan" => Some(self.cyan),
            "blue" => Some(self.blue),
            "green" => Some(self.green),
            "yellow" => Some(self.yellow),
            "orange" => Some(self.orange),
            "magenta" => Some(self.magenta),
            "red" => Some(self.red),
            "panel" => Some(self.panel),
            "border" => Some(self.border),
            "bg" => Some(self.bg),
            _ => None,
        }
    }

    pub fn set(&mut self, name: &str, color: Rgba) -> bool {
        match name {
            "white" => self.white = color,
            "dim" => self.dim = color,
            "cyan" => self.cyan = color,
            "blue" => self.blue = color,
            "green" => self.green = color,
            "yellow" => self.yellow = color,
            "orange" => self.orange = color,
            "magenta" => self.magenta = color,
            "red" => self.red = color,
            "panel" => self.panel = color,
            "border" => self.border = color,
            "bg" => self.bg = color,
            _ => return false,
        }
        true
    }
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self {
            white: Rgba::rgb(0xf5, 0xf5, 0xf5),
            dim: Rgba::rgb(0x8a, 0x8a, 0x99),
            cyan: Rgba::rgb(0x00, 0xd7, 0xff),
            blue: Rgba::rgb(0x5f, 0x87, 0xff),
            green: Rgba::rgb(0x5f, 0xdf, 0x5f),
            yellow: Rgba::rgb(0xff, 0xd7, 0x5f),
            orange: Rgba::rgb(0xff, 0xaf, 0x00),
            magenta: Rgba::rgb(0xff, 0x5f, 0xff),
            red: Rgba::rgb(0xff, 0x5f, 0x5f),
            panel: Rgba::rgb(0x14, 0x14, 0x1f),
            border: Rgba::rgb(0x2e, 0x2e, 0x44),
            bg: Rgba::rgb(0x0a, 0x0a, 0x12),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub colors: ThemeColors,
    pub scale: [f64; 3],
    pub background: Option<PathBuf>,
    pub logos: Option<Vec<PathBuf>>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            colors: ThemeColors::default(),
            scale: [50.0, 60.0, 100.0],
            background: None,
            logos: None,
        }
    }
}

pub const BUILTIN_THEMES: &[&str] = &["default", "nebula", "ember"];

pub fn builtin_theme_yaml(name: &str) -> Option<&'static str> {
    match name {
        "default" => Some(include_str!("../../assets/themes/default.yaml")),
        "nebula" => Some(include_str!("../../assets/themes/nebula.yaml")),
        "ember" => Some(include_str!("../../assets/themes/ember.yaml")),
        _ => None,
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

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

fn format_hex(color: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

struct Preset {
    colors: Vec<(String, String)>,
    scale: Option<[f64; 3]>,
}

fn parse_preset(text: &str) -> Result<Preset, String> {
    let value: Value = serde_yaml::from_str(text).map_err(|error| error.to_string())?;
    let map = value
        .as_mapping()
        .ok_or_else(|| "root must be a mapping".to_string())?;
    let mut colors = Vec::new();
    if let Some(colors_value) = row_get(map, "colors") {
        let colors_map = colors_value
            .as_mapping()
            .ok_or_else(|| "colors must be a mapping".to_string())?;
        for (key, value) in colors_map {
            let Some(name) = key.as_str() else {
                continue;
            };
            let Some(text) = value.as_str() else {
                return Err(format!("colors.{name} must be a string"));
            };
            colors.push((name.to_string(), text.to_string()));
        }
    }
    let mut scale = None;
    if let Some(scale_value) = row_get(map, "scale") {
        let sequence = scale_value
            .as_sequence()
            .ok_or_else(|| "scale must be a list of 3 numbers".to_string())?;
        if sequence.len() != 3 {
            return Err("scale must be a list of 3 numbers".to_string());
        }
        let (Some(first), Some(second), Some(third)) = (
            number_of(&sequence[0]),
            number_of(&sequence[1]),
            number_of(&sequence[2]),
        ) else {
            return Err("scale must be a list of 3 numbers".to_string());
        };
        if !(first >= 0.0 && first < second && second < third && third <= 150.0) {
            return Err("scale must be ascending 3 numbers in 0..150".to_string());
        }
        scale = Some([first, second, third]);
    }
    Ok(Preset { colors, scale })
}

fn resolve_asset(config_dir: &Path, path: &PathBuf) -> PathBuf {
    if path.is_absolute() {
        path.clone()
    } else {
        config_dir.join(path)
    }
}

pub fn load_theme(
    overrides: &ThemeOverrides,
    config_dir: &Path,
    warnings: &mut Vec<String>,
) -> Theme {
    let mut theme = Theme::default();
    let preset = overrides.preset.as_str();
    let preset_path = config_dir.join("themes").join(format!("{preset}.yaml"));
    let text_result: Result<Option<String>, String> = match fs::read_to_string(&preset_path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(builtin_theme_yaml(preset).map(str::to_string))
        }
        Err(error) => Err(error.to_string()),
    };
    match text_result {
        Err(reason) => warnings.push(format!(
            "config: theme.preset: '{preset}' could not be loaded ({reason}); using default"
        )),
        Ok(None) => warnings.push(format!(
            "config: theme.preset: '{preset}' not found; using default"
        )),
        Ok(Some(text)) => match parse_preset(&text) {
            Err(reason) => warnings.push(format!(
                "config: theme.preset: '{preset}' could not be loaded ({reason}); using default"
            )),
            Ok(parsed) => {
                for (name, value) in parsed.colors {
                    let Some(current) = theme.colors.get(&name) else {
                        continue;
                    };
                    match parse_color(&value) {
                        Ok(color) => {
                            theme.colors.set(&name, color);
                        }
                        Err(_) => warnings.push(format!(
                            "config: theme.colors.{name}: '{value}' is not a #RRGGBB color; keeping {}",
                            format_hex(current)
                        )),
                    }
                }
                if let Some(scale) = parsed.scale {
                    theme.scale = scale;
                }
            }
        },
    }

    for (name, value) in &overrides.colors {
        let Some(current) = theme.colors.get(name) else {
            warnings.push(format!(
                "config: theme.colors.{name}: unknown theme color; ignoring"
            ));
            continue;
        };
        match parse_color(value) {
            Ok(color) => {
                theme.colors.set(name, color);
            }
            Err(_) => warnings.push(format!(
                "config: theme.colors.{name}: '{value}' is not a #RRGGBB color; using {}",
                format_hex(current)
            )),
        }
    }

    if let Some(scale) = overrides.scale {
        theme.scale = scale;
    }
    theme.background = overrides
        .background
        .as_ref()
        .map(|path| resolve_asset(config_dir, path));
    theme.logos = overrides.logos.as_ref().map(|logos| {
        logos
            .iter()
            .map(|path| resolve_asset(config_dir, &PathBuf::from(path)))
            .collect()
    });
    theme
}
