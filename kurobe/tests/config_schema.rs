use std::collections::BTreeMap;

use kurobe::config::model::{AlertTint, Config, NightMode, TimeOfDay, TintStyle};
use kurobe::tx::scheduler::{SlowConfig, TxMode};

#[test]
fn default_config_matches_documented_defaults() {
    let config = Config::default();
    assert_eq!(config.refresh_s, 1.0);
    assert_eq!(config.home_page, None);
    assert!(config.stay_on_selected);
    assert_eq!(config.peek_s, 30.0);
    assert_eq!(config.rotate_s, None);
    assert_eq!(config.layout.logo_h, 22);

    assert_eq!(config.display.rotate, 90);
    assert_eq!(config.display.brightness, 100);
    assert_eq!(config.display.tile, 2);
    assert_eq!(config.display.merge_gap, 4);
    assert_eq!(config.display.max_block_px, 12_800);
    assert_eq!(config.display.refresh_band, 8);
    assert_eq!(config.display.band_budget, 24_000);
    assert_eq!(config.display.bulk_px, 6_000);
    assert_eq!(config.display.flood_bytes, 2_200_000);
    assert_eq!(config.display.mode, TxMode::Normal);
    assert_eq!(config.display.tx_budget_bytes, 0);
    assert_eq!(config.display.slow, SlowConfig::default());
    assert_eq!(config.display.slow.noncritical_s, 10.0);
    assert_eq!(config.display.slow.band_every, 5);
    assert_eq!(config.display.slow.rotate_s, 30);

    assert_eq!(config.display.device.profile, "turzx-rev-a");
    assert_eq!(config.display.device.vid, 0x1A86);
    assert_eq!(config.display.device.pid, 0x5722);
    assert_eq!(config.display.device.serial, None);
    assert_eq!(config.display.device.port, None);
    assert_eq!(config.display.device.index, 0);

    assert_eq!(config.sensors.fast_s, 1.0);
    assert_eq!(config.sensors.storage_s, 10.0);
    assert_eq!(config.sensors.procs_s, 3.0);
    assert_eq!(config.network.interface, "auto");

    assert!(!config.night.enabled);
    assert_eq!(
        config.night.from,
        TimeOfDay {
            hour: 23,
            minute: 0
        }
    );
    assert_eq!(config.night.to, TimeOfDay { hour: 7, minute: 0 });
    assert_eq!(config.night.mode, NightMode::Dim);
    assert_eq!(config.night.brightness, 10);

    assert!(config.away.enabled);
    assert_eq!(config.away.text, "Bye");
    assert!(config.away.subtitle);

    assert_eq!(
        config.alerts.tint,
        AlertTint {
            enabled: true,
            temp: [75.0, 95.0],
            load: [85.0, 100.0],
            strength: 0.5,
            steps: 6,
            style: TintStyle::Background,
        }
    );

    assert_eq!(config.theme.preset, "default");
    assert_eq!(config.theme.colors, BTreeMap::new());
    assert_eq!(config.theme.scale, None);
    assert_eq!(config.theme.background, None);
    assert_eq!(config.theme.logos, None);
    assert!(config.hot_reload);
}

#[test]
fn time_of_day_parse_and_format() {
    let midnight = TimeOfDay::parse("00:00").unwrap();
    assert_eq!(midnight.as_minutes(), 0);
    assert_eq!(midnight.format(), "00:00");
    let late = TimeOfDay::parse("23:59").unwrap();
    assert_eq!(late.as_minutes(), 1439);
    assert_eq!(late.format(), "23:59");
    let padded = TimeOfDay::parse("09:05").unwrap();
    assert_eq!(padded.hour, 9);
    assert_eq!(padded.minute, 5);
    assert_eq!(padded.format(), "09:05");

    for value in ["24:00", "12:60", "1:00", "12:0", "12-00", "12:0a", ""] {
        assert_eq!(
            TimeOfDay::parse(value).unwrap_err(),
            format!("not a valid time (HH:MM): {value}")
        );
    }
}
