use crate::config::model::{AlertTint, TintStyle};
use crate::gfx::canvas::{Canvas, Rgba};
use crate::render::palette::clamp01;
use crate::render::theme::Theme;
use crate::sensors::Snapshot;

#[derive(Debug, Clone, PartialEq)]
pub struct AlertOutput {
    pub level: f64,
    pub quantized: f64,
    pub alpha: f64,
    pub style: TintStyle,
}

fn contribution(value: f64, low: f64, high: f64) -> f64 {
    if high > low {
        clamp01((value - low) / (high - low))
    } else {
        0.0
    }
}

pub fn severity(snapshot: &Snapshot, cfg: &AlertTint) -> f64 {
    let mut worst = 0.0f64;
    if let Some(value) = snapshot.cpu.temp_c {
        worst = worst.max(contribution(value, cfg.temp[0], cfg.temp[1]));
    }
    if let Some(value) = snapshot.cpu.temp_max_c {
        worst = worst.max(contribution(value, cfg.temp[0], cfg.temp[1]));
    }
    if let Some(gpu) = &snapshot.gpu
        && let Some(value) = gpu.temp_c
    {
        worst = worst.max(contribution(value, cfg.temp[0], cfg.temp[1]));
    }
    worst = worst.max(contribution(
        snapshot.cpu.load_pct,
        cfg.load[0],
        cfg.load[1],
    ));
    if let Some(gpu) = &snapshot.gpu
        && let Some(value) = gpu.load_pct
    {
        worst = worst.max(contribution(value, cfg.load[0], cfg.load[1]));
    }
    worst = worst.max(contribution(snapshot.memory.pct, cfg.load[0], cfg.load[1]));
    worst
}

pub struct AlertTinter {
    level: f64,
}

impl AlertTinter {
    pub fn new() -> Self {
        Self { level: 0.0 }
    }

    pub fn reset(&mut self) {
        self.level = 0.0;
    }

    pub fn update(&mut self, snapshot: &Snapshot, cfg: &AlertTint, dt_s: f64) -> AlertOutput {
        if !cfg.enabled {
            self.level = 0.0;
            return AlertOutput {
                level: 0.0,
                quantized: 0.0,
                alpha: 0.0,
                style: cfg.style,
            };
        }
        let target = severity(snapshot, cfg);
        let dt_s = dt_s.max(0.0);
        if target > self.level {
            self.level += (target - self.level) * (dt_s / 0.5).min(1.0);
        } else {
            self.level += (target - self.level) * (dt_s / 5.0).min(1.0);
        }
        let steps = f64::from(cfg.steps.max(1));
        let quantized = (self.level * steps).round() / steps;
        let alpha = (cfg.strength * quantized).clamp(0.0, 1.0);
        AlertOutput {
            level: self.level,
            quantized,
            alpha,
            style: cfg.style,
        }
    }
}

impl Default for AlertTinter {
    fn default() -> Self {
        Self::new()
    }
}

pub fn apply_tint(canvas: &mut Canvas, output: &AlertOutput, _theme: &Theme) {
    if output.alpha <= 0.0 {
        return;
    }
    let tint = Rgba::rgba(
        255,
        0,
        0,
        (output.alpha * 255.0).round().clamp(0.0, 255.0) as u8,
    );
    let width = canvas.width();
    let height = canvas.height();
    match output.style {
        TintStyle::Background => {
            canvas.fill_rect(0, 0, width, height, tint);
        }
        TintStyle::Border => {
            canvas.fill_rect(0, 0, width, 4, tint);
            canvas.fill_rect(0, height.saturating_sub(4), width, 4, tint);
            canvas.fill_rect(0, 0, 4, height, tint);
            canvas.fill_rect(width.saturating_sub(4), 0, 4, height, tint);
        }
        TintStyle::Both => {
            canvas.fill_rect(0, 0, width, height, tint);
            canvas.fill_rect(0, 0, width, 4, tint);
            canvas.fill_rect(0, height.saturating_sub(4), width, 4, tint);
            canvas.fill_rect(0, 0, 4, height, tint);
            canvas.fill_rect(width.saturating_sub(4), 0, 4, height, tint);
        }
    }
}
