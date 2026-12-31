use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::config::model::LayoutConfig;
use crate::config::pages::Page;
use crate::gfx::canvas::{Canvas, GfxError};
use crate::gfx::png::read_png;
use crate::render::alert::{AlertOutput, apply_tint};
use crate::render::format::format_template;
use crate::render::text::truncate_to_width;
use crate::render::theme::Theme;
use crate::render::widgets::{draw_card_with_geometry, draw_ring_with_geometry};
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeometry {
    pub width: u32,
    pub height: u32,
    pub title_x: u32,
    pub title_y: u32,
    pub title_scale: u32,
    pub body_scale: u32,
    pub card_big_scale: u32,
    pub ring_cx: u32,
    pub ring_cy: u32,
    pub ring_radius: u32,
    pub arc_scale: f64,
    pub segment_size: u32,
    pub legend_x: u32,
    pub legend_y: u32,
    pub legend_line_h: u32,
    pub legend_icon: u32,
    pub cards_x: u32,
    pub cards_y: u32,
    pub cards_w: u32,
    pub cards_h: u32,
    pub card_gap: u32,
    pub card_pad_x: u32,
    pub card_pad_y: u32,
    pub bar_h: u32,
    pub bar_gap: u32,
    pub bar_label_w: u32,
    pub center_label_y_offset: i32,
    pub center_big_y_offset: i32,
    pub center_line1_y_offset: i32,
    pub center_line2_y_offset: i32,
    pub ring_big_scale: u32,
    pub logo_bottom_y: u32,
    pub logo_left_x: u32,
    pub logo_right_edge: u32,
}

impl PageGeometry {
    pub fn canonical() -> Self {
        Self {
            width: CANVAS_W,
            height: CANVAS_H,
            title_x: TITLE_X,
            title_y: TITLE_Y,
            title_scale: TITLE_SCALE,
            body_scale: 1,
            card_big_scale: 3,
            ring_cx: RING_CX,
            ring_cy: RING_CY,
            ring_radius: RING_RADIUS,
            arc_scale: 1.0,
            segment_size: 8,
            legend_x: LEGEND_X,
            legend_y: LEGEND_Y,
            legend_line_h: LEGEND_LINE_H,
            legend_icon: 8,
            cards_x: CARDS_X,
            cards_y: CARDS_Y,
            cards_w: CARDS_W,
            cards_h: CARDS_H,
            card_gap: CARD_GAP,
            card_pad_x: 8,
            card_pad_y: 6,
            bar_h: 8,
            bar_gap: 4,
            bar_label_w: 44,
            center_label_y_offset: CENTER_LABEL_Y_OFFSET,
            center_big_y_offset: CENTER_BIG_Y_OFFSET,
            center_line1_y_offset: CENTER_LINE1_Y_OFFSET,
            center_line2_y_offset: CENTER_LINE2_Y_OFFSET,
            ring_big_scale: 4,
            logo_bottom_y: LOGO_BOTTOM_Y,
            logo_left_x: LOGO_LEFT_X,
            logo_right_edge: LOGO_RIGHT_EDGE,
        }
    }

    pub fn for_size(width: u32, height: u32) -> Self {
        if width >= 720 && height >= 440 {
            let cards_x = 396;
            let cards_y = 24;
            let cards_w = width.saturating_sub(cards_x + 12);
            let cards_h = height.saturating_sub(48);
            return Self {
                width,
                height,
                title_x: 14,
                title_y: 12,
                title_scale: 3,
                body_scale: 2,
                card_big_scale: 4,
                ring_cx: 195,
                ring_cy: 278,
                ring_radius: 130,
                arc_scale: 1.5,
                segment_size: 12,
                legend_x: 14,
                legend_y: 44,
                legend_line_h: 20,
                legend_icon: 10,
                cards_x,
                cards_y,
                cards_w,
                cards_h,
                card_gap: 12,
                card_pad_x: 12,
                card_pad_y: 10,
                bar_h: 12,
                bar_gap: 6,
                bar_label_w: 68,
                center_label_y_offset: -58,
                center_big_y_offset: -28,
                center_line1_y_offset: 24,
                center_line2_y_offset: 44,
                ring_big_scale: 6,
                logo_bottom_y: height.saturating_sub(12),
                logo_left_x: 14,
                logo_right_edge: cards_x.saturating_sub(12),
            };
        }
        if width == 480 && height == 480 {
            let mut geom = Self::canonical();
            geom.width = 480;
            geom.height = 480;
            geom.ring_cy = 256;
            geom.cards_y = 48;
            geom.cards_h = 384;
            geom.logo_bottom_y = 468;
            return geom;
        }
        Self::canonical()
    }
}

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
    render_page_sized(
        page, snapshot, theme, layout, tint, images, CANVAS_W, CANVAS_H,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_page_sized(
    page: &Page,
    snapshot: &Snapshot,
    theme: &Theme,
    layout: &LayoutConfig,
    tint: &AlertOutput,
    images: &mut ImageCache,
    target_w: u32,
    target_h: u32,
) -> Canvas {
    let geom = PageGeometry::for_size(target_w, target_h);
    let mut canvas = Canvas::new(geom.width, geom.height, theme.colors.bg).expect("valid canvas");
    if let Some(path) = &theme.background
        && let Some(image) = images.load(path)
    {
        draw_cover(&mut canvas, image);
    }
    apply_tint(&mut canvas, tint, theme);
    let lookup = |key: &str| snapshot.get(key);
    let title = format_template(&page.title, &lookup);
    let title_max_w = geom.cards_x.saturating_sub(geom.title_x + 8);
    let title_fit = truncate_to_width(&title, geom.title_scale, title_max_w);
    crate::render::text::draw_text(
        &mut canvas,
        geom.title_x,
        geom.title_y,
        &title_fit,
        geom.title_scale,
        theme.colors.dim,
        crate::render::text::TextAlign::Left,
    );
    if let Some(ring) = &page.ring {
        draw_ring_with_geometry(&mut canvas, ring, &lookup, theme, &geom);
    }
    let card_count = page.cards.len();
    let total_gaps = geom.card_gap * card_count.saturating_sub(1) as u32;
    let avail_cards_h = geom.cards_h.saturating_sub(total_gaps);
    let base_total_h: u32 = page.cards.iter().map(|card| card.h).sum();
    let mut card_y = geom.cards_y;
    for (idx, card) in page.cards.iter().enumerate() {
        let scaled_h = if geom.width == CANVAS_W && geom.height == CANVAS_H {
            card.h
        } else if base_total_h > 0 {
            if idx + 1 == card_count {
                (geom.cards_y + geom.cards_h).saturating_sub(card_y)
            } else {
                ((f64::from(card.h) / f64::from(base_total_h)) * f64::from(avail_cards_h)).round()
                    as u32
            }
        } else {
            card.h
        };
        draw_card_with_geometry(
            &mut canvas,
            card,
            geom.cards_x,
            card_y,
            geom.cards_w,
            scaled_h,
            &lookup,
            theme,
            &geom,
        );
        card_y += scaled_h + geom.card_gap;
    }
    let logo_paths: Vec<PathBuf> = match &page.logos {
        Some(entries) => entries.iter().map(PathBuf::from).collect(),
        None => theme.logos.clone().unwrap_or_default(),
    };
    let logo_scale = (f64::from(geom.height) / f64::from(CANVAS_H)).max(1.0);
    for (index, path) in logo_paths.iter().take(2).enumerate() {
        let target_h = (f64::from(layout.logo_h) * logo_scale).round() as u32;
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
            geom.logo_left_x
        } else {
            geom.logo_right_edge.saturating_sub(target_w)
        };
        let y = geom.logo_bottom_y.saturating_sub(target_h);
        draw_logo(&mut canvas, image, x, y, target_h);
    }
    canvas
}
