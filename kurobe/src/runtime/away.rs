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
    let mut canvas = Canvas::new(CANVAS_W, CANVAS_H, theme.colors.bg).expect("valid canvas");
    if let Some(path) = &theme.background
        && let Some(image) = images.load(path)
    {
        draw_cover(&mut canvas, image);
    }
    let mut scale = 1u32;
    for candidate in (1..=8u32).rev() {
        if text_width(&cfg.text, candidate) <= 432 && text_height(candidate) <= 120 {
            scale = candidate;
            break;
        }
    }
    draw_text(
        &mut canvas,
        240,
        130,
        &cfg.text,
        scale,
        theme.colors.white,
        TextAlign::Center,
    );
    if cfg.subtitle {
        draw_text(
            &mut canvas,
            240,
            210,
            reason.subtitle(),
            2,
            theme.colors.dim,
            TextAlign::Center,
        );
    }
    let logos = theme.logos.clone().unwrap_or_default();
    for (index, path) in logos.iter().take(2).enumerate() {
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
