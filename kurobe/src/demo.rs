use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use crate::config::load::load_config_file;
use crate::config::pages::load_pages_file;
use crate::gfx::canvas::GfxError;
use crate::gfx::png::write_png;
use crate::gfx::rotate::Rotation;
use crate::render::alert::AlertTinter;
use crate::render::pages::{ImageCache, render_page};
use crate::render::theme::load_theme;
use crate::sensors::mock::mock_snapshot;

pub const DEMO_MIN_INTERVAL_MS: u64 = 10;
pub const DEMO_MAX_INTERVAL_MS: u64 = 60_000;

fn default_config_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("kurobe");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".config").join("kurobe");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("kurobe");
        }
    }
    PathBuf::from("kurobe")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoOptions {
    pub config_dir: PathBuf,
    pub out_dir: PathBuf,
    pub frames: u64,
    pub interval_ms: u64,
    pub rotate: Option<u16>,
    pub theme: Option<String>,
}

impl Default for DemoOptions {
    fn default() -> Self {
        Self {
            config_dir: default_config_dir(),
            out_dir: PathBuf::from("target/demo"),
            frames: 0,
            interval_ms: 500,
            rotate: None,
            theme: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoFrame {
    pub number: u64,
    pub page_id: String,
    pub path: PathBuf,
}

pub fn validate_demo_interval(interval_ms: u64) -> Result<(), String> {
    if (DEMO_MIN_INTERVAL_MS..=DEMO_MAX_INTERVAL_MS).contains(&interval_ms) {
        Ok(())
    } else {
        Err(format!(
            "invalid interval: {interval_ms} (expected {DEMO_MIN_INTERVAL_MS}-{DEMO_MAX_INTERVAL_MS})"
        ))
    }
}

pub fn validate_demo_rotate(degrees: u16) -> Result<Rotation, String> {
    Rotation::from_degrees(degrees)
        .map_err(|_| format!("invalid rotation: {degrees} (expected 0, 90, 180, or 270)"))
}

fn sleep_with_stop(interval_ms: u64, stop: &dyn Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_millis(interval_ms);
    while !stop() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(25)));
    }
}

pub fn run_demo(
    options: &DemoOptions,
    stop: &dyn Fn() -> bool,
    on_warning: &mut dyn FnMut(&str),
    on_frame: &mut dyn FnMut(DemoFrame),
) -> Result<(), String> {
    validate_demo_interval(options.interval_ms)?;
    let override_rotation = match options.rotate {
        Some(degrees) => Some(validate_demo_rotate(degrees)?),
        None => None,
    };

    let loaded_config = load_config_file(&options.config_dir.join("config.yaml"), None);
    let loaded_pages = load_pages_file(&options.config_dir.join("pages.yaml"), None);
    let mut config = loaded_config.config;
    let mut warnings = loaded_config.warnings;
    warnings.extend(loaded_pages.warnings);
    if let Some(theme) = &options.theme {
        config.theme.preset = theme.clone();
    }
    let theme = load_theme(&config.theme, &options.config_dir, &mut warnings);
    for warning in &warnings {
        on_warning(warning);
    }

    fs::create_dir_all(&options.out_dir).map_err(|error| {
        format!(
            "failed to create output directory {}: {error}",
            options.out_dir.display()
        )
    })?;

    let rotation = override_rotation
        .unwrap_or_else(|| Rotation::from_degrees(config.display.rotate).unwrap_or(Rotation::Deg0));
    if loaded_pages.pages.pages.is_empty() {
        return Err("no pages configured".to_string());
    }

    let mut images = ImageCache::new();
    let mut index = 0u64;
    loop {
        if stop() {
            break;
        }
        let page = &loaded_pages.pages.pages[(index as usize) % loaded_pages.pages.pages.len()];
        let snapshot = mock_snapshot(index);
        let alert = AlertTinter::new().update(&snapshot, &config.alerts.tint, 10.0);
        let canvas = render_page(page, &snapshot, &theme, &config.layout, &alert, &mut images);
        let rotated = rotation.apply(&canvas);
        let number = index + 1;
        let path = options
            .out_dir
            .join(format!("frame-{number:06}-{}.png", page.id));
        if let Err(error) = write_png(&path, &rotated) {
            let cause = match error {
                GfxError::PngWrite { cause, .. } => cause,
                other => other.to_string(),
            };
            return Err(format!("failed to write png {}: {cause}", path.display()));
        }
        for warning in images.take_warnings() {
            on_warning(&warning);
        }
        on_frame(DemoFrame {
            number,
            page_id: page.id.clone(),
            path,
        });
        index += 1;
        if options.frames > 0 && index >= options.frames {
            break;
        }
        sleep_with_stop(options.interval_ms, stop);
    }

    Ok(())
}
