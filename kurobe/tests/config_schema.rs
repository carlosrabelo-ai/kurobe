use std::collections::BTreeMap;

use kurobe::config::load::{
    builtin_config_yaml, enforce_panel_rotation, load_config_file, validate_config_text,
    validate_home_page,
};
use kurobe::config::model::{AlertTint, Config, DisplaySection, NightMode, TimeOfDay, TintStyle};
use kurobe::config::pages::{
    CardKind, FormatToken, ListSource, Marker, TextSpec, builtin_pages, builtin_pages_yaml,
    load_pages_file, parse_format, parse_pages, validate_pages_text,
};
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
        "config: display.device.profile: 'rev-b' is not supported (expected turzx-rev-a, turzx-rev-c, turzx-rev-c-2inch, turzx-rev-c-5inch, turzx-rev-c-8inch, or auto); using turzx-rev-a",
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

#[test]
fn text_spec_plain_and_fancy_parse() {
    let yaml = "\
pages:
  - id: p
    title: PLAIN
    cards:
      - kind: main
        h: 92
        title: \"Title {x}\"
        big:
          text: \"{cpu_load:.0f}%\"
          value: cpu_load
          color: heat
          warn: 70.5
          crit: 90
";
    let pages = parse_pages(yaml).unwrap();
    assert_eq!(pages.pages.len(), 1);
    let page = &pages.pages[0];
    assert_eq!(page.id, "p");
    assert_eq!(page.title, "PLAIN");
    let card = &page.cards[0];
    assert_eq!(card.title, Some(TextSpec::Plain("Title {x}".to_string())));
    let CardKind::Main(main) = &card.kind else {
        panic!("expected main card");
    };
    assert_eq!(
        main.big,
        Some(TextSpec::Fancy {
            text: "{cpu_load:.0f}%".to_string(),
            value: Some("cpu_load".to_string()),
            color: Some("heat".to_string()),
            warn: Some(70.5),
            crit: Some(90.0),
        })
    );

    let bad = "\
pages:
  - id: p
    title: P
    cards:
      - kind: main
        h: 92
        big:
          value: cpu_load
";
    let error = parse_pages(bad).unwrap_err();
    assert!(
        error.starts_with("page 'p': card 0: "),
        "unexpected error: {error}"
    );
}

#[test]
fn pages_root_empty_duplicate_reserved_rejected() {
    assert_eq!(
        parse_pages("[]").unwrap_err(),
        "root must be a mapping with a 'pages' list"
    );
    assert_eq!(
        parse_pages("other: 1\n").unwrap_err(),
        "root must be a mapping with a 'pages' list"
    );
    assert_eq!(
        parse_pages("pages: []\n").unwrap_err(),
        "pages list is empty"
    );

    let duplicate = "pages:\n  - id: p\n    title: A\n  - id: p\n    title: B\n";
    assert_eq!(parse_pages(duplicate).unwrap_err(), "duplicate page id 'p'");
    let reserved = "pages:\n  - id: next\n    title: A\n";
    assert_eq!(
        parse_pages(reserved).unwrap_err(),
        "page id 'next' is reserved"
    );
    let reserved_prev = "pages:\n  - id: prev\n    title: A\n";
    assert_eq!(
        parse_pages(reserved_prev).unwrap_err(),
        "page id 'prev' is reserved"
    );
    let bad_id = "pages:\n  - id: Bad\n    title: A\n";
    assert_eq!(
        parse_pages(bad_id).unwrap_err(),
        "page 'Bad': id must match [a-z][a-z0-9_-]* (max 32)"
    );
    let missing_id = "pages:\n  - title: A\n";
    assert_eq!(
        parse_pages(missing_id).unwrap_err(),
        "page '?': id must match [a-z][a-z0-9_-]* (max 32)"
    );
}

#[test]
fn pages_card_height_fit_validation() {
    let too_tall = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: main, h: 100}
      - {kind: main, h: 100}
      - {kind: main, h: 100}
";
    assert_eq!(
        parse_pages(too_tall).unwrap_err(),
        "page 'p': cards do not fit the 288px area (have 316, max 288)"
    );
    let fits = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: main, h: 92}
      - {kind: main, h: 88}
      - {kind: main, h: 92}
";
    assert!(parse_pages(fits).is_ok());
    let four = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: main, h: 40}
      - {kind: main, h: 40}
      - {kind: main, h: 40}
      - {kind: main, h: 40}
";
    assert_eq!(
        parse_pages(four).unwrap_err(),
        "page 'p': at most 3 cards fit the layout"
    );
}

#[test]
fn pages_card_kind_field_constraints() {
    let check = |yaml: &str, expected: &str| {
        assert_eq!(parse_pages(yaml).unwrap_err(), expected, "yaml: {yaml}");
    };
    let main_both = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: main, h: 92, bar: {value: cpu_load}, bars: [{value: cpu_load}]}
";
    check(
        main_both,
        "page 'p': card 0: bar and bars cannot both be specified",
    );
    let stats_five = "\
pages:
  - id: p
    title: A
    cards:
      - kind: stats
        h: 88
        items: [{label: A, text: A}, {label: B, text: B}, {label: C, text: C}, {label: D, text: D}, {label: E, text: E}]
";
    check(
        stats_five,
        "page 'p': card 0: stats items must contain 1..4 entries",
    );
    let list_both = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: list, h: 92, rows: [{label: R, text: T}], rows_from: proc_cpu, row: {label: R, text: T}}
";
    check(
        list_both,
        "page 'p': card 0: specify either rows or rows_from, not both",
    );
    let bad_slice = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: list, h: 92, rows_from: proc_cpu, slice: [3, 1], row: {label: R, text: T}}
";
    check(
        bad_slice,
        "page 'p': card 0: slice must contain two integers with from <= to",
    );
    let spark_missing = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: spark, h: 92}
";
    check(spark_missing, "page 'p': card 0: spark history is required");
    let bad_arc = "\
pages:
  - id: p
    title: A
    ring:
      arcs:
        - {value: cpu_load, radius: 0, width: 1}
";
    check(bad_arc, "page 'p': ring: arc radius must be 1..=200");
    let bad_big_px = "\
pages:
  - id: p
    title: A
    ring:
      center:
        big_px: 100
";
    check(bad_big_px, "page 'p': ring: center big_px must be 7..=70");
    let unknown = "\
pages:
  - id: p
    title: A
    cards:
      - {kind: weird, h: 92}
";
    check(unknown, "page 'p': card 0: unknown kind 'weird'");
}

#[test]
fn builtin_examples_parse_with_no_warnings() {
    let config_loaded = validate_config_text(builtin_config_yaml(), "builtin", None);
    assert!(
        config_loaded.warnings.is_empty(),
        "{:?}",
        config_loaded.warnings
    );
    assert_eq!(config_loaded.config.home_page.as_deref(), Some("overview"));

    let pages_loaded = validate_pages_text(builtin_pages_yaml(), "builtin", None);
    assert!(
        pages_loaded.warnings.is_empty(),
        "{:?}",
        pages_loaded.warnings
    );
    assert_eq!(pages_loaded.pages, builtin_pages());
}

#[test]
fn missing_pages_file_uses_builtin_example_with_warning() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("pages.yaml");
    let loaded = load_pages_file(&path, None);
    assert_eq!(loaded.pages, builtin_pages());
    assert_eq!(
        loaded.warnings,
        vec![format!(
            "pages: {}: file not found; using built-in example",
            path.display()
        )]
    );
}

#[test]
fn pages_hot_reload_keeps_previous_on_invalid_yaml() {
    let current = builtin_pages();
    let loaded = validate_pages_text("pages: [unclosed\n", "pages.yaml", Some(&current));
    assert_eq!(loaded.pages, current);
    assert_eq!(loaded.warnings.len(), 1);
    assert!(loaded.warnings[0].starts_with("pages: pages.yaml: "));
    assert!(loaded.warnings[0].ends_with("; keeping previous configuration"));

    let loaded = validate_pages_text("pages: []\n", "p.yaml", None);
    assert_eq!(loaded.pages, builtin_pages());
    assert_eq!(
        loaded.warnings,
        vec!["pages: p.yaml: pages list is empty; using built-in example".to_string()]
    );
}

#[test]
fn builtin_pages_cover_all_widget_kinds() {
    let pages = builtin_pages();
    let ids: Vec<&str> = pages.pages.iter().map(|page| page.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "overview", "cpu", "gpu", "memory", "disks", "network", "system"
        ]
    );
    let mut has_segments = false;
    let mut has_arcs = false;
    let mut has_legend = false;
    let mut has_center = false;
    let mut has_main_with_bar = false;
    let mut has_main_with_bars = false;
    let mut has_stats_footer = false;
    let mut has_list_from = false;
    let mut has_spark = false;
    for page in &pages.pages {
        if let Some(ring) = &page.ring {
            if ring.segments.is_some() {
                has_segments = true;
            }
            if !ring.arcs.is_empty() {
                has_arcs = true;
            }
            if !ring.legend.is_empty() {
                has_legend = true;
            }
            if ring.center.is_some() {
                has_center = true;
            }
        }
        for card in &page.cards {
            match &card.kind {
                CardKind::Main(main) => {
                    if main.bars.len() == 1 {
                        has_main_with_bar = true;
                    }
                    if main.bars.len() >= 2 {
                        has_main_with_bars = true;
                    }
                }
                CardKind::Stats(stats) => {
                    if let Some(footer) = &stats.footer {
                        let down = footer
                            .left
                            .as_ref()
                            .is_some_and(|side| side.marker == Some(Marker::Down));
                        let up = footer
                            .right
                            .as_ref()
                            .is_some_and(|side| side.marker == Some(Marker::Up));
                        if down && up {
                            has_stats_footer = true;
                        }
                    }
                }
                CardKind::List(list) => {
                    if let ListSource::From { slice: Some(_), .. } = &list.source {
                        has_list_from = true;
                    }
                }
                CardKind::Spark(_) => has_spark = true,
            }
        }
    }
    assert!(
        has_segments
            && has_arcs
            && has_legend
            && has_center
            && has_main_with_bar
            && has_main_with_bars
            && has_stats_footer
            && has_list_from
            && has_spark
    );
}
