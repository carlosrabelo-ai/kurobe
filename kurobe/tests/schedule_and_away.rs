use kurobe::config::model::{Config, NightConfig, NightMode, TimeOfDay};
use kurobe::runtime::schedule::{
    NightEffect, PowerCommand, PowerController, PowerInput, night_active, night_effect,
    validate_night_window,
};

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
