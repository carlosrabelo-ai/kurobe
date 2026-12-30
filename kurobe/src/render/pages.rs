use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::config::model::LayoutConfig;
use crate::config::pages::Page;
use crate::gfx::canvas::{Canvas, GfxError};
use crate::gfx::png::read_png;
use crate::render::alert::{AlertOutput, apply_tint};
use crate::render::format::format_template;
use crate::render::theme::Theme;
use crate::render::widgets::{draw_card, draw_ring};
use crate::sensors::Snapshot;

pub const CANVAS_W: u32 = 480;
pub const CANVAS_H: u32 = 320;
pub const TITLE_X: u32 = 8;
pub const TITLE_Y: u32 = 8;
pub const TITLE_SCALE: u32 = 2;
pub const RING_CX: u32 = 120;
pub const RING_CY: u32 = 176;
pub const RING_RADIUS: u32 = 84;
pub const LEGEND_X: u32 = 8;
pub const LEGEND_Y: u32 = 28;
pub const LEGEND_LINE_H: u32 = 16;
pub const CARDS_X: u32 = 240;
pub const CARDS_Y: u32 = 24;
pub const CARDS_W: u32 = 232;
pub const CARDS_H: u32 = 288;
pub const CARD_GAP: u32 = 8;
pub const LOGO_BOTTOM_Y: u32 = 312;
pub const LOGO_LEFT_X: u32 = 8;
pub const LOGO_RIGHT_EDGE: u32 = 232;
pub const CENTER_LABEL_Y_OFFSET: i32 = -56;
pub const CENTER_BIG_Y_OFFSET: i32 = -30;
pub const CENTER_LINE1_Y_OFFSET: i32 = 18;
pub const CENTER_LINE2_Y_OFFSET: i32 = 34;
pub const DEFAULT_BIG_PX: u32 = 28;

pub struct ImageCache {
    cache: HashMap<PathBuf, Option<Canvas>>,
    warnings: Vec<String>,
}

impl ImageCache {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    pub fn load(&mut self, path: &Path) -> Option<&Canvas> {
        if !self.cache.contains_key(path) {
            match read_png(path) {
                Ok(canvas) => {
                    self.cache.insert(path.to_path_buf(), Some(canvas));
                }
                Err(error) => {
                    let cause = match error {
                        GfxError::PngRead { cause, .. } => cause,
                        other => other.to_string(),
                    };
                    self.warnings.push(format!(
                        "render: failed to read png {}: {cause}",
                        path.display()
                    ));
                    self.cache.insert(path.to_path_buf(), None);
                }
            }
        }
        self.cache.get(path).and_then(|entry| entry.as_ref())
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn draw_cover(canvas: &mut Canvas, image: &Canvas) {
    let source_w = image.width() as f64;
    let source_h = image.height() as f64;
    if source_w <= 0.0 || source_h <= 0.0 {
        return;
    }
    let scale = (canvas.width() as f64 / source_w).max(canvas.height() as f64 / source_h);
    let scaled_w = source_w * scale;
    let scaled_h = source_h * scale;
    let offset_x = (scaled_w - canvas.width() as f64) / 2.0;
    let offset_y = (scaled_h - canvas.height() as f64) / 2.0;
    for dy in 0..canvas.height() {
        for dx in 0..canvas.width() {
            let source_x = ((f64::from(dx) + offset_x) / scale)
                .floor()
                .clamp(0.0, source_w - 1.0) as u32;
            let source_y = ((f64::from(dy) + offset_y) / scale)
                .floor()
                .clamp(0.0, source_h - 1.0) as u32;
            if let Some(pixel) = image.get(source_x, source_y) {
                canvas.blend_pixel(dx, dy, pixel);
            }
        }
    }
}

pub(crate) fn draw_logo(canvas: &mut Canvas, image: &Canvas, x: u32, y: u32, target_h: u32) {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 || target_h == 0 {
        return;
    }
    let target_w = ((width as f64) * f64::from(target_h) / f64::from(height)).round() as u32;
    let target_w = target_w.max(1);
    for dy in 0..target_h {
        for dx in 0..target_w {
            let source_x = ((u64::from(dx) * u64::from(width)) / u64::from(target_w)) as u32;
            let source_y = ((u64::from(dy) * u64::from(height)) / u64::from(target_h)) as u32;
            if let Some(pixel) = image.get(source_x.min(width - 1), source_y.min(height - 1)) {
                canvas.blend_pixel(x + dx, y + dy, pixel);
            }
        }
    }
}

pub fn render_page(
    page: &Page,
    snapshot: &Snapshot,
    theme: &Theme,
    layout: &LayoutConfig,
    tint: &AlertOutput,
    images: &mut ImageCache,
) -> Canvas {
    let mut canvas = Canvas::new(CANVAS_W, CANVAS_H, theme.colors.bg).expect("valid canvas");
    if let Some(path) = &theme.background
        && let Some(image) = images.load(path)
    {
        draw_cover(&mut canvas, image);
    }
    apply_tint(&mut canvas, tint, theme);
    let lookup = |key: &str| snapshot.get(key);
    let title = format_template(&page.title, &lookup);
    crate::render::text::draw_text(
        &mut canvas,
        TITLE_X,
        TITLE_Y,
        &title,
        TITLE_SCALE,
        theme.colors.dim,
        crate::render::text::TextAlign::Left,
    );
    if let Some(ring) = &page.ring {
        draw_ring(&mut canvas, ring, &lookup, theme);
    }
    let mut card_y = CARDS_Y;
    for card in &page.cards {
        draw_card(
            &mut canvas,
            card,
            CARDS_X,
            card_y,
            CARDS_W,
            card.h,
            &lookup,
            theme,
        );
        card_y += card.h + CARD_GAP;
    }
    let logo_paths: Vec<PathBuf> = match &page.logos {
        Some(entries) => entries.iter().map(PathBuf::from).collect(),
        None => theme.logos.clone().unwrap_or_default(),
    };
    for (index, path) in logo_paths.iter().take(2).enumerate() {
        let target_h = layout.logo_h;
        let Some(image) = images.load(path) else {
            continue;
        };
        let target_w = if image.height() > 0 {
            ((image.width() as f64) * f64::from(target_h) / f64::from(image.height())).round()
                as u32
        } else {
            0
        }
        .max(1);
        let x = if index == 0 {
            LOGO_LEFT_X
        } else {
            LOGO_RIGHT_EDGE.saturating_sub(target_w)
        };
        let y = LOGO_BOTTOM_Y.saturating_sub(target_h);
        draw_logo(&mut canvas, image, x, y, target_h);
    }
    canvas
}
