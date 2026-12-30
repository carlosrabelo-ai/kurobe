use std::collections::BTreeMap;

use kurobe::config::load::{
    enforce_panel_rotation, load_config_file, validate_config_text, validate_home_page,
};
use kurobe::config::model::{AlertTint, Config, DisplaySection, NightMode, TimeOfDay, TintStyle};
use kurobe::config::pages::{FormatToken, parse_format};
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

#[test]
fn missing_config_file_uses_defaults_with_warning() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.yaml");
    let loaded = load_config_file(&path, None);
    assert_eq!(loaded.config, Config::default());
    assert_eq!(
        loaded.warnings,
        vec![format!(
            "config: {}: file not found; using built-in defaults",
            path.display()
        )]
    );

    let current = Config {
        refresh_s: 2.0,
        ..Config::default()
    };
    let loaded = load_config_file(&path, Some(&current));
    assert_eq!(loaded.config, current);
    assert_eq!(
        loaded.warnings,
        vec![format!(
            "config: {}: file not found; keeping previous configuration",
            path.display()
        )]
    );
}

#[test]
fn invalid_yaml_config_falls_back_whole_file() {
    let bad_yaml = "refresh_s: [unclosed\n";
    let loaded = validate_config_text(bad_yaml, "test.yaml", None);
    assert_eq!(loaded.config, Config::default());
    assert_eq!(loaded.warnings.len(), 1);
    assert!(loaded.warnings[0].starts_with("config: test.yaml: "));
    assert!(loaded.warnings[0].ends_with("; using built-in defaults"));

    let current = Config {
        refresh_s: 2.0,
        ..Config::default()
    };
    let loaded = validate_config_text(bad_yaml, "test.yaml", Some(&current));
    assert_eq!(loaded.config, current);
    assert_eq!(loaded.warnings.len(), 1);
    assert!(loaded.warnings[0].ends_with("; keeping previous configuration"));

    let loaded = validate_config_text("- a\n- b\n", "test.yaml", None);
    assert_eq!(loaded.config, Config::default());
    assert_eq!(
        loaded.warnings,
        vec!["config: test.yaml: root must be a mapping; using built-in defaults".to_string()]
    );
}

#[test]
fn scalar_type_range_and_enum_warnings() {
    let check = |yaml: &str, expected: &str| {
        let loaded = validate_config_text(yaml, "c", None);
        assert_eq!(loaded.warnings, vec![expected.to_string()], "yaml: {yaml}");
        assert_eq!(loaded.config, Config::default(), "yaml: {yaml}");
    };
    check(
        "refresh_s: 0\n",
        "config: refresh_s: 0 is out of range (0.05..10); using 1",
    );
    check(
        "refresh_s: \"fast\"\n",
        "config: refresh_s: expected number; using 1",
    );
    check(
        "display:\n  brightness: 150\n",
        "config: display.brightness: 150 is out of range (0..100); using 100",
    );
    check(
        "display:\n  rotate: 45\n",
        "config: display.rotate: 45 is not one of 0, 90, 180, 270; using 90",
    );
    check(
        "display:\n  mode: turbo\n",
        "config: display.mode: turbo is not one of normal, slow; using normal",
    );
    check(
        "night:\n  mode: dark\n",
        "config: night.mode: dark is not one of dim, off; using dim",
    );
    check(
        "alerts:\n  tint:\n    strength: 2\n",
        "config: alerts.tint.strength: 2 is out of range (0..1); using 0.5",
    );
    check(
        "alerts:\n  tint:\n    steps: 0\n",
        "config: alerts.tint.steps: 0 is out of range (1..16); using 6",
    );
    check(
        "layout:\n  logo_h: 2\n",
        "config: layout.logo_h: 2 is out of range (4..64); using 22",
    );
    check(
        "away:\n  enabled: 1\n",
        "config: away.enabled: expected boolean; using true",
    );
}

#[test]
fn tile_budget_profile_time_usb_and_pair_warnings() {
    let check = |yaml: &str, expected: &str| {
        let loaded = validate_config_text(yaml, "c", None);
        assert_eq!(loaded.warnings, vec![expected.to_string()], "yaml: {yaml}");
        assert_eq!(loaded.config, Config::default(), "yaml: {yaml}");
    };
    check(
        "display:\n  tile: 3\n",
        "config: display.tile: 3 does not divide 320 and 480; using 2",
    );
    check(
        "display:\n  device:\n    profile: rev-b\n",
        "config: display.device.profile: 'rev-b' is not supported (only turzx-rev-a); using turzx-rev-a",
    );
    check(
        "display:\n  device:\n    vid: \"zzzz\"\n",
        "config: display.device.vid: zzzz is not a USB id (hex, 0..FFFF); using 0x1a86",
    );
    check(
        "night:\n  from: \"25:00\"\n",
        "config: night.from: '25:00' is not a valid time (HH:MM); using 23:00",
    );
    check(
        "alerts:\n  tint:\n    temp: [95, 75]\n",
        "config: alerts.tint.temp: expected two ascending numbers within 0..150; using 75,95",
    );
    check(
        "alerts:\n  tint:\n    load: [50, 101]\n",
        "config: alerts.tint.load: expected two ascending numbers within 0..100; using 85,100",
    );
    check(
        "theme:\n  scale: [100, 60, 50]\n",
        "config: theme.scale: expected ascending 3 numbers in 0..150; using none",
    );
    check(
        "away:\n  text: \"\"\n",
        "config: away.text: must be 1..64 characters; using Bye",
    );
    check(
        "network:\n  interface: \"\"\n",
        "config: network.interface: must not be empty; using auto",
    );

    let loaded = validate_config_text("display:\n  tx_budget_bytes: 500\n", "c", None);
    assert_eq!(
        loaded.warnings,
        vec!["config: display.tx_budget_bytes: 500 is below 1024; using 1024".to_string()]
    );
    assert_eq!(loaded.config.display.tx_budget_bytes, 1024);

    let loaded = validate_config_text("theme:\n  logos: [a, b, c]\n", "c", None);
    assert_eq!(
        loaded.warnings,
        vec!["config: theme.logos: expected at most 2 entries; using first 2".to_string()]
    );
    assert_eq!(
        loaded.config.theme.logos,
        Some(vec!["a".to_string(), "b".to_string()])
    );
}

#[test]
fn nested_section_wrong_type_keeps_defaults() {
    let loaded = validate_config_text("display: []\n", "c", None);
    assert_eq!(loaded.config, Config::default());
    assert_eq!(
        loaded.warnings,
        vec!["config: display: expected mapping; using defaults".to_string()]
    );
}

#[test]
fn usb_ids_accept_hex_strings_and_integers() {
    let loaded = validate_config_text(
        "display:\n  device:\n    vid: \"1a86\"\n    pid: 0x5722\n",
        "c",
        None,
    );
    assert!(loaded.warnings.is_empty());
    assert_eq!(loaded.config.display.device.vid, 0x1A86);
    assert_eq!(loaded.config.display.device.pid, 0x5722);

    let loaded = validate_config_text("display:\n  device:\n    vid: 6790\n", "c", None);
    assert!(loaded.warnings.is_empty());
    assert_eq!(loaded.config.display.device.vid, 0x1A86);

    let loaded = validate_config_text(
        "display:\n  device:\n    vid: \"0xFFFF\"\n    pid: 65535\n",
        "c",
        None,
    );
    assert!(loaded.warnings.is_empty());
    assert_eq!(loaded.config.display.device.vid, 0xFFFF);
    assert_eq!(loaded.config.display.device.pid, 0xFFFF);

    let loaded = validate_config_text("display:\n  device:\n    vid: 70000\n", "c", None);
    assert_eq!(
        loaded.warnings,
        vec![
            "config: display.device.vid: 70000 is not a USB id (hex, 0..FFFF); using 0x1a86"
                .to_string()
        ]
    );
    assert_eq!(loaded.config.display.device.vid, 0x1A86);
}

#[test]
fn hot_reload_invalid_key_keeps_current_and_removed_key_reverts() {
    let current = Config {
        refresh_s: 2.0,
        ..Config::default()
    };
    let loaded = validate_config_text("refresh_s: \"nope\"\n", "c", Some(&current));
    assert_eq!(loaded.config.refresh_s, 2.0);
    assert_eq!(
        loaded.warnings,
        vec!["config: refresh_s: expected number; keeping 2".to_string()]
    );

    let loaded = validate_config_text("peek_s: 15\n", "c", Some(&current));
    assert_eq!(loaded.config.refresh_s, 1.0);
    assert_eq!(loaded.config.peek_s, 15.0);
    assert!(loaded.warnings.is_empty());
}

#[test]
fn enforce_panel_rotation_only_for_run() {
    for value in [0u16, 180] {
        let mut config = Config {
            display: DisplaySection {
                rotate: value,
                ..DisplaySection::default()
            },
            ..Config::default()
        };
        let warning = enforce_panel_rotation(&mut config);
        assert_eq!(config.display.rotate, 90);
        assert_eq!(
            warning,
            Some(format!(
                "config: display.rotate: {value} is not valid for the 320x480 panel; using 90"
            ))
        );
    }
    for value in [90u16, 270] {
        let mut config = Config {
            display: DisplaySection {
                rotate: value,
                ..DisplaySection::default()
            },
            ..Config::default()
        };
        assert_eq!(enforce_panel_rotation(&mut config), None);
        assert_eq!(config.display.rotate, value);
    }
}

#[test]
fn home_page_validation_clears_unknown_id() {
    let ids = vec!["overview".to_string(), "cpu".to_string()];
    let mut config = Config {
        home_page: Some("nope".to_string()),
        ..Config::default()
    };
    assert_eq!(
        validate_home_page(&mut config, &ids),
        Some(
            "config: home_page 'nope' does not match any enabled page; using first page"
                .to_string()
        )
    );
    assert_eq!(config.home_page, None);

    let mut config = Config {
        home_page: Some("cpu".to_string()),
        ..Config::default()
    };
    assert_eq!(validate_home_page(&mut config, &ids), None);
    assert_eq!(config.home_page, Some("cpu".to_string()));
}

#[test]
fn format_token_grammar() {
    let tokens = parse_format("CPU {cpu_load:.0f}% {{x}} {mem_used:.1f} {bad");
    assert_eq!(
        tokens,
        vec![
            FormatToken::Literal("CPU ".to_string()),
            FormatToken::Placeholder {
                key: "cpu_load".to_string(),
                decimals: Some(0)
            },
            FormatToken::Literal("% {x} ".to_string()),
            FormatToken::Placeholder {
                key: "mem_used".to_string(),
                decimals: Some(1)
            },
            FormatToken::Literal(" {bad".to_string()),
        ]
    );
    assert_eq!(
        parse_format("{key}"),
        vec![FormatToken::Placeholder {
            key: "key".to_string(),
            decimals: None
        }]
    );
    assert_eq!(
        parse_format("{key:.5x}"),
        vec![FormatToken::Literal("{key:.5x}".to_string())]
    );
    assert_eq!(
        parse_format("{}"),
        vec![FormatToken::Literal("{}".to_string())]
    );
    assert_eq!(
        parse_format("{1bad}"),
        vec![FormatToken::Literal("{1bad}".to_string())]
    );
    assert_eq!(
        parse_format("a}}b"),
        vec![FormatToken::Literal("a}b".to_string())]
    );
}
