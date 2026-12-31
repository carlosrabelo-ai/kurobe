use crate::config::model::{AwayConfig, LayoutConfig};
use crate::display::transport::SerialTransport;
use crate::gfx::canvas::Canvas;
use crate::gfx::rgb565::Rgb565Frame;
use crate::gfx::rotate::Rotation;
use crate::render::pages::{
    CANVAS_H, CANVAS_W, ImageCache, LOGO_BOTTOM_Y, LOGO_LEFT_X, LOGO_RIGHT_EDGE, draw_cover,
    draw_logo,
};
use crate::render::text::{TextAlign, draw_text, text_height, text_width};
use crate::render::theme::Theme;
use crate::tx::scheduler::TxConfig;
use crate::tx::transmitter::{TransmitError, Transmitter, TxStats};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwayReason {
    Lock,
    Sleep,
    Shutdown,
}

impl AwayReason {
    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Lock => "screen locked",
            Self::Sleep => "sleeping",
            Self::Shutdown => "shutting down",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownSignalKind {
    Sigint,
    Sigterm,
    CtrlC,
    CtrlBreak,
    CtrlClose,
}

pub fn shutdown_signal_reason(_kind: ShutdownSignalKind) -> AwayReason {
    AwayReason::Shutdown
}

pub fn install_shutdown_handler(
    handler: impl Fn(AwayReason) + Send + 'static,
) -> Result<(), String> {
    ctrlc::set_handler(move || handler(AwayReason::Shutdown))
        .map_err(|error| format!("failed to install shutdown handler: {error}"))
}

pub fn render_away(
    cfg: &AwayConfig,
    reason: AwayReason,
    theme: &Theme,
    layout: &LayoutConfig,
    images: &mut ImageCache,
) -> Canvas {
    render_away_sized(cfg, reason, theme, layout, images, CANVAS_W, CANVAS_H)
}

pub fn render_away_sized(
    cfg: &AwayConfig,
    reason: AwayReason,
    theme: &Theme,
    layout: &LayoutConfig,
    images: &mut ImageCache,
    target_w: u32,
    target_h: u32,
) -> Canvas {
    let mut canvas = Canvas::new(target_w, target_h, theme.colors.bg).expect("valid canvas");
    if let Some(path) = &theme.background
        && let Some(image) = images.load(path)
    {
        draw_cover(&mut canvas, image);
    }
    let max_text_w = target_w.saturating_sub(target_w / 10).max(1);
    let max_text_h = (target_h * 3) / 8;
    let mut scale = 1u32;
    for candidate in (1..=8u32).rev() {
        if text_width(&cfg.text, candidate) <= max_text_w && text_height(candidate) <= max_text_h {
            scale = candidate;
            break;
        }
    }
    let center_x = target_w / 2;
    let title_y = (target_h * 130) / CANVAS_H;
    draw_text(
        &mut canvas,
        center_x,
        title_y,
        &cfg.text,
        scale,
        theme.colors.white,
        TextAlign::Center,
    );
    if cfg.subtitle {
        let sub_scale = if target_h >= 440 { 3 } else { 2 };
        let sub_y = (target_h * 210) / CANVAS_H;
        draw_text(
            &mut canvas,
            center_x,
            sub_y,
            reason.subtitle(),
            sub_scale,
            theme.colors.dim,
            TextAlign::Center,
        );
    }
    let logos = theme.logos.clone().unwrap_or_default();
    let logo_scale = (f64::from(target_h) / f64::from(CANVAS_H)).max(1.0);
    let logo_left_x = if target_w >= 720 { 14 } else { LOGO_LEFT_X };
    let logo_right_edge = if target_w >= 720 {
        target_w.saturating_sub(14)
    } else {
        LOGO_RIGHT_EDGE
    };
    let logo_bottom_y = if target_h > CANVAS_H {
        target_h.saturating_sub(12)
    } else {
        LOGO_BOTTOM_Y
    };
    for (index, path) in logos.iter().take(2).enumerate() {
        let logo_h = (f64::from(layout.logo_h) * logo_scale).round() as u32;
        let Some(image) = images.load(path) else {
            continue;
        };
        let logo_w = if image.height() > 0 {
            ((image.width() as f64) * f64::from(logo_h) / f64::from(image.height())).round() as u32
        } else {
            0
        }
        .max(1);
        let x = if index == 0 {
            logo_left_x
        } else {
            logo_right_edge.saturating_sub(logo_w)
        };
        let y = logo_bottom_y.saturating_sub(logo_h);
        draw_logo(&mut canvas, image, x, y, logo_h);
    }
    canvas
}

pub fn away_frame(
    cfg: &AwayConfig,
    reason: AwayReason,
    theme: &Theme,
    layout: &LayoutConfig,
    rotation: Rotation,
    images: &mut ImageCache,
) -> Option<Rgb565Frame> {
    if !cfg.enabled {
        return None;
    }
    let canvas = render_away(cfg, reason, theme, layout, images);
    Some(Rgb565Frame::from_canvas(&canvas, rotation))
}

pub fn send_away_critical<T: SerialTransport>(
    transmitter: &mut Transmitter<T>,
    frame: Option<Rgb565Frame>,
    cfg: &TxConfig,
) -> Result<Option<TxStats>, TransmitError> {
    let Some(frame) = frame else {
        return Ok(None);
    };
    transmitter.submit_frame(frame, true);
    let stats = transmitter.run_cycle(cfg)?;
    Ok(Some(stats))
}
