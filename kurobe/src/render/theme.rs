use std::path::PathBuf;

use crate::gfx::canvas::Rgba;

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
