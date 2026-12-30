use kurobe::config::model::{NightConfig, NightMode, TimeOfDay};
use kurobe::runtime::schedule::{NightEffect, night_active, night_effect, validate_night_window};

fn time(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay { hour, minute }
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
