use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use kurobe::config::model::{AwayConfig, Config, LayoutConfig, NightConfig, NightMode, TimeOfDay};
use kurobe::display::transport::{SerialError, SerialTransport};
use kurobe::display::{Display, DisplayConfig};
use kurobe::gfx::canvas::Rgba;
use kurobe::gfx::png::write_png;
use kurobe::gfx::rotate::Rotation;
use kurobe::render::pages::ImageCache;
use kurobe::render::theme::Theme;
use kurobe::runtime::away::{
    AwayReason, ShutdownSignalKind, away_frame, render_away, send_away_critical,
    shutdown_signal_reason,
};
use kurobe::runtime::logind::{LogindError, LogindEvent, map_logind_signal};
use kurobe::runtime::schedule::{
    NightEffect, PowerCommand, PowerController, PowerInput, night_active, night_effect,
    validate_night_window,
};
use kurobe::tx::scheduler::TxConfig;
use kurobe::tx::transmitter::Transmitter;

fn time(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay { hour, minute }
}

fn night_config(mode: NightMode) -> Config {
    Config {
        night: NightConfig {
            enabled: true,
            from: time(23, 0),
            to: time(7, 0),
            mode,
            brightness: 10,
        },
        ..Config::default()
    }
}

#[test]
fn night_window_edges_and_midnight_wrap() {
    let from = time(23, 0);
    let to = time(7, 0);
    assert!(night_active(time(23, 0), from, to));
    assert!(night_active(time(0, 0), from, to));
    assert!(night_active(time(6, 59), from, to));
    assert!(!night_active(time(7, 0), from, to));
    assert!(!night_active(time(22, 59), from, to));

    let day_from = time(9, 0);
    let day_to = time(17, 0);
    assert!(night_active(time(9, 0), day_from, day_to));
    assert!(night_active(time(16, 59), day_from, day_to));
    assert!(!night_active(time(8, 59), day_from, day_to));
    assert!(!night_active(time(17, 0), day_from, day_to));

    assert!(!night_active(time(12, 0), time(12, 0), time(12, 0)));
}

#[test]
fn night_effect_modes_and_disabled() {
    let base = NightConfig {
        enabled: false,
        from: time(23, 0),
        to: time(7, 0),
        mode: NightMode::Dim,
        brightness: 10,
    };
    assert_eq!(night_effect(&base, time(23, 30)), None);

    let dim = NightConfig {
        enabled: true,
        ..base.clone()
    };
    assert_eq!(night_effect(&dim, time(23, 30)), Some(NightEffect::Dim(10)));
    assert_eq!(night_effect(&dim, time(7, 0)), None);

    let off = NightConfig {
        enabled: true,
        mode: NightMode::Off,
        ..base
    };
    assert_eq!(night_effect(&off, time(6, 59)), Some(NightEffect::Off));
    assert_eq!(night_effect(&off, time(22, 59)), None);
}

#[test]
fn night_window_equal_times_warning() {
    let config = NightConfig {
        from: time(23, 0),
        to: time(23, 0),
        ..NightConfig::default()
    };
    assert_eq!(
        validate_night_window(&config),
        Some("config: night: from and to are equal ('23:00'); schedule disabled".to_string())
    );
    let valid = NightConfig::default();
    assert_eq!(validate_night_window(&valid), None);
}

#[test]
fn power_initial_tick_emits_screen_on_and_brightness() {
    let config = Config::default();
    let mut controller = PowerController::new(&config);
    assert_eq!(
        controller.tick(&config, time(12, 0)),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );
    assert_eq!(controller.tick(&config, time(12, 0)), Vec::new());
}

#[test]
fn power_night_dim_and_restore_base() {
    let config = night_config(NightMode::Dim);
    let mut controller = PowerController::new(&config);
    assert_eq!(
        controller.tick(&config, time(12, 0)),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );
    assert_eq!(
        controller.tick(&config, time(23, 30)),
        vec![PowerCommand::SetBrightness(10)]
    );
    assert_eq!(
        controller.tick(&config, time(12, 0)),
        vec![PowerCommand::SetBrightness(100)]
    );
    assert_eq!(
        controller.tick(&config, time(23, 30)),
        vec![PowerCommand::SetBrightness(10)]
    );
    assert_eq!(
        controller
            .apply(PowerInput::Brightness(70), &config, time(23, 30))
            .unwrap(),
        Vec::new()
    );
    assert_eq!(controller.base_brightness(), 70);
    assert_eq!(controller.effective().brightness, Some(10));
    assert_eq!(
        controller.tick(&config, time(12, 0)),
        vec![PowerCommand::SetBrightness(70)]
    );
    let effective = controller.effective();
    let error = controller
        .apply(PowerInput::Brightness(101), &config, time(12, 0))
        .unwrap_err();
    assert_eq!(error, "brightness out of range: 101 (expected 0-100)");
    assert_eq!(controller.base_brightness(), 70);
    assert_eq!(controller.effective(), effective);
}

#[test]
fn power_night_off_and_wake() {
    let config = night_config(NightMode::Off);
    let mut controller = PowerController::new(&config);
    assert_eq!(
        controller.tick(&config, time(23, 30)),
        vec![PowerCommand::ScreenOff]
    );
    assert_eq!(controller.tick(&config, time(23, 30)), Vec::new());
    assert_eq!(
        controller.tick(&config, time(12, 0)),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );
}

#[test]
fn power_user_off_page_wake_and_away_precedence() {
    let config = night_config(NightMode::Dim);
    let mut controller = PowerController::new(&config);
    assert_eq!(
        controller.tick(&config, time(12, 0)),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );
    assert_eq!(
        controller
            .apply(PowerInput::UserOff, &config, time(12, 0))
            .unwrap(),
        vec![PowerCommand::ScreenOff]
    );
    assert_eq!(controller.tick(&config, time(12, 0)), Vec::new());
    assert_eq!(
        controller
            .apply(PowerInput::PageSelected, &config, time(12, 0))
            .unwrap(),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );

    let mut controller = PowerController::new(&config);
    controller.tick(&config, time(12, 0));
    assert_eq!(
        controller
            .apply(PowerInput::UserOff, &config, time(23, 30))
            .unwrap(),
        vec![PowerCommand::ScreenOff]
    );
    assert_eq!(
        controller
            .apply(PowerInput::Away, &config, time(23, 30))
            .unwrap(),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );
    assert_eq!(controller.tick(&config, time(23, 30)), Vec::new());
    assert_eq!(
        controller
            .apply(PowerInput::AwayEnd, &config, time(23, 30))
            .unwrap(),
        vec![PowerCommand::ScreenOff]
    );
    assert_eq!(
        controller
            .apply(PowerInput::PageSelected, &config, time(23, 30))
            .unwrap(),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(10)]
    );

    let off_config = night_config(NightMode::Off);
    let mut controller = PowerController::new(&off_config);
    controller.tick(&off_config, time(12, 0));
    assert_eq!(
        controller.tick(&off_config, time(23, 30)),
        vec![PowerCommand::ScreenOff]
    );
    assert_eq!(
        controller
            .apply(PowerInput::Away, &off_config, time(23, 30))
            .unwrap(),
        vec![PowerCommand::ScreenOn, PowerCommand::SetBrightness(100)]
    );
    assert_eq!(
        controller
            .apply(PowerInput::AwayEnd, &off_config, time(23, 30))
            .unwrap(),
        vec![PowerCommand::ScreenOff]
    );
}

#[test]
fn away_render_and_frame_rotation() {
    let config = AwayConfig::default();
    let theme = Theme::default();
    let layout = LayoutConfig::default();
    let mut images = ImageCache::new();
    assert_eq!(
        away_frame(
            &AwayConfig {
                enabled: false,
                ..config.clone()
            },
            AwayReason::Lock,
            &theme,
            &layout,
            Rotation::Deg90,
            &mut images,
        ),
        None
    );
    let frame = away_frame(
        &config,
        AwayReason::Lock,
        &theme,
        &layout,
        Rotation::Deg90,
        &mut images,
    )
    .unwrap();
    assert_eq!((frame.width, frame.height), (320, 480));
    let frame = away_frame(
        &config,
        AwayReason::Shutdown,
        &theme,
        &layout,
        Rotation::Deg0,
        &mut images,
    )
    .unwrap();
    assert_eq!((frame.width, frame.height), (480, 320));

    let canvas = render_away(&config, AwayReason::Sleep, &theme, &layout, &mut images);
    assert_eq!(canvas.width(), 480);
    assert_eq!(canvas.height(), 320);
    assert!(images.warnings().is_empty(), "{:?}", images.warnings());
    let background = theme.colors.bg;
    assert!(
        (120..190)
            .flat_map(|y| (40..440).map(move |x| (x, y)))
            .any(|(x, y)| canvas.get(x, y) != Some(background))
    );
    assert!(
        (205..235)
            .flat_map(|y| (40..440).map(move |x| (x, y)))
            .any(|(x, y)| canvas.get(x, y) != Some(background))
    );

    let directory = tempfile::tempdir().unwrap();
    let background_path = directory.path().join("bg.png");
    write_png(
        &background_path,
        &kurobe::gfx::canvas::Canvas::new(20, 10, Rgba::rgb(10, 200, 30)).unwrap(),
    )
    .unwrap();
    let logo_path = directory.path().join("logo.png");
    write_png(
        &logo_path,
        &kurobe::gfx::canvas::Canvas::new(20, 10, Rgba::rgb(255, 0, 0)).unwrap(),
    )
    .unwrap();
    let assets_theme = Theme {
        background: Some(background_path),
        logos: Some(vec![logo_path.clone(), logo_path]),
        ..Theme::default()
    };
    let mut images = ImageCache::new();
    let canvas = render_away(
        &config,
        AwayReason::Lock,
        &assets_theme,
        &layout,
        &mut images,
    );
    assert!(images.warnings().is_empty(), "{:?}", images.warnings());
    assert_eq!(canvas.get(240, 50), Some(Rgba::rgb(10, 200, 30)));
    assert_eq!(canvas.get(20, 300), Some(Rgba::rgb(255, 0, 0)));
    assert_eq!(canvas.get(200, 300), Some(Rgba::rgb(255, 0, 0)));

    let missing = directory.path().join("missing.png");
    let missing_theme = Theme {
        background: Some(missing.clone()),
        logos: Some(vec![missing.clone()]),
        ..Theme::default()
    };
    let mut images = ImageCache::new();
    let canvas = render_away(
        &config,
        AwayReason::Lock,
        &missing_theme,
        &layout,
        &mut images,
    );
    assert_eq!(canvas.width(), 480);
    assert_eq!(images.warnings().len(), 1);
    assert!(images.warnings()[0].starts_with(&format!(
        "render: failed to read png {}: ",
        missing.display()
    )));
}

#[test]
fn shutdown_signal_reason_maps_all_kinds() {
    for kind in [
        ShutdownSignalKind::Sigint,
        ShutdownSignalKind::Sigterm,
        ShutdownSignalKind::CtrlC,
        ShutdownSignalKind::CtrlBreak,
        ShutdownSignalKind::CtrlClose,
    ] {
        assert_eq!(shutdown_signal_reason(kind), AwayReason::Shutdown);
    }
    assert_eq!(AwayReason::Lock.subtitle(), "screen locked");
    assert_eq!(AwayReason::Sleep.subtitle(), "sleeping");
    assert_eq!(AwayReason::Shutdown.subtitle(), "shutting down");
}

#[derive(Default)]
struct AwayMockState {
    writes: Vec<Vec<u8>>,
    flush_calls: usize,
}

struct AwayMock {
    state: Rc<RefCell<AwayMockState>>,
}

impl AwayMock {
    fn new() -> (Self, Rc<RefCell<AwayMockState>>) {
        let state = Rc::new(RefCell::new(AwayMockState::default()));
        (
            Self {
                state: Rc::clone(&state),
            },
            state,
        )
    }
}

impl SerialTransport for AwayMock {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError> {
        self.state.borrow_mut().writes.push(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<(), SerialError> {
        self.state.borrow_mut().flush_calls += 1;
        Ok(())
    }

    fn reset_input(&mut self) -> Result<(), SerialError> {
        Ok(())
    }

    fn read_timeout(&mut self, _timeout: Duration) -> Result<Vec<u8>, SerialError> {
        Ok(Vec::new())
    }
}

fn fast_display(mock: AwayMock) -> Display<AwayMock> {
    Display::new(
        mock,
        DisplayConfig {
            delays: false,
            ..DisplayConfig::default()
        },
        false,
    )
}

#[test]
fn away_frame_critical_send_bypasses_budget() {
    let mut images = ImageCache::new();
    let frame = away_frame(
        &AwayConfig::default(),
        AwayReason::Shutdown,
        &Theme::default(),
        &LayoutConfig::default(),
        Rotation::Deg90,
        &mut images,
    )
    .unwrap();
    let (mock, state) = AwayMock::new();
    let mut transmitter = Transmitter::connect(fast_display(mock), 50).unwrap();
    state.borrow_mut().writes.clear();
    let flush_before = state.borrow().flush_calls;
    let config = TxConfig {
        budget_bytes: 1024,
        ..TxConfig::default()
    };
    let stats = send_away_critical(&mut transmitter, Some(frame), &config)
        .unwrap()
        .unwrap();
    assert_eq!(stats.critical, 1);
    assert_eq!(stats.budget, 0);
    assert_eq!(stats.payload_bytes, 307_200);
    assert_eq!(stats.rects, 12);
    assert_eq!(stats.pending_bytes, 0);
    let state = state.borrow();
    assert_eq!(
        state
            .writes
            .iter()
            .filter(|write| write.len() == 6 && write[5] == 197)
            .count(),
        12
    );
    let payload_total: usize = state
        .writes
        .iter()
        .filter(|write| write.len() != 6)
        .map(|write| write.len())
        .sum();
    assert_eq!(payload_total, 307_200);
    assert_eq!(state.flush_calls - flush_before, 1);
}

#[test]
fn shutdown_without_away_still_clean() {
    let disabled = AwayConfig {
        enabled: false,
        ..AwayConfig::default()
    };
    let theme = Theme {
        background: Some(PathBuf::from("/missing/away.png")),
        ..Theme::default()
    };
    let mut images = ImageCache::new();
    let frame = away_frame(
        &disabled,
        AwayReason::Shutdown,
        &theme,
        &LayoutConfig::default(),
        Rotation::Deg90,
        &mut images,
    );
    assert!(frame.is_none());
    assert!(images.warnings().is_empty());

    let (mock, state) = AwayMock::new();
    let mut transmitter = Transmitter::connect(fast_display(mock), 50).unwrap();
    state.borrow_mut().writes.clear();
    let flush_before = state.borrow().flush_calls;
    let result = send_away_critical(&mut transmitter, frame, &TxConfig::default()).unwrap();
    assert_eq!(result, None);
    let state = state.borrow();
    assert!(state.writes.is_empty());
    assert_eq!(state.flush_calls, flush_before);
}

#[test]
fn logind_signal_mapping() {
    assert_eq!(
        map_logind_signal(
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
            Some(true)
        ),
        Some(LogindEvent::Sleep)
    );
    assert_eq!(
        map_logind_signal(
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
            Some(false)
        ),
        Some(LogindEvent::Resume)
    );
    assert_eq!(
        map_logind_signal(
            "org.freedesktop.login1.Manager",
            "PrepareForShutdown",
            Some(true)
        ),
        Some(LogindEvent::Shutdown)
    );
    assert_eq!(
        map_logind_signal(
            "org.freedesktop.login1.Manager",
            "PrepareForShutdown",
            Some(false)
        ),
        None
    );
    assert_eq!(
        map_logind_signal("org.freedesktop.login1.Manager", "PrepareForShutdown", None),
        None
    );
    assert_eq!(
        map_logind_signal("org.freedesktop.login1.Session", "Lock", None),
        Some(LogindEvent::Lock)
    );
    assert_eq!(
        map_logind_signal("org.freedesktop.login1.Session", "Unlock", Some(true)),
        Some(LogindEvent::Unlock)
    );
    assert_eq!(map_logind_signal("org.example.Other", "Lock", None), None);
    assert_eq!(
        map_logind_signal("org.freedesktop.login1.Session", "Other", None),
        None
    );
    let error = LogindError("no system bus".to_string());
    assert_eq!(
        error.to_string(),
        "logind: no system bus; continuing with signals only"
    );
}
