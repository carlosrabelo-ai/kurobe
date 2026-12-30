use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, TryRecvError};
use kurobe::config::load::validate_config_text;
use kurobe::config::model::{Config, DeviceSection, DisplaySection};
use kurobe::config::pages::{builtin_pages, parse_pages};
use kurobe::render::palette::parse_color;
use kurobe::render::theme::{Theme, load_theme};
use kurobe::runtime::watch::{
    ReloadEvent, ReloadWatcher, Reloader, WatcherError, device_changed,
    display_requires_invalidate, is_relevant_path,
};
use kurobe::tx::scheduler::{SlowConfig, TxMode};

#[test]
fn relevant_path_filter() {
    let config_dir = Path::new("/tmp/kurobe-config");
    for relevant in [
        "config.yaml",
        "pages.yaml",
        "themes/ember.yaml",
        "themes/sub/x.yml",
        "logo.png",
        "assets/bg.png",
    ] {
        assert!(
            is_relevant_path(&config_dir.join(relevant), config_dir),
            "expected relevant: {relevant}"
        );
    }
    for irrelevant in [
        "config.yaml.swp",
        "notes.yaml",
        "themes/ember.yaml.tmp",
        "other.txt",
    ] {
        assert!(
            !is_relevant_path(&config_dir.join(irrelevant), config_dir),
            "expected irrelevant: {irrelevant}"
        );
    }
    assert!(!is_relevant_path(
        Path::new("/elsewhere/config.yaml"),
        config_dir
    ));
}

#[test]
fn watcher_missing_directory_reports_error() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing");
    let error = ReloadWatcher::start(&missing).err().unwrap();
    assert_eq!(error, WatcherError::MissingDirectory(missing.clone()));
    assert_eq!(
        error.to_string(),
        format!(
            "config: watch disabled: directory not found: {}",
            missing.display()
        )
    );
}

#[test]
fn watcher_debounces_rapid_writes_into_one_event() {
    let directory = tempfile::tempdir().unwrap();
    let config_path = directory.path().join("config.yaml");
    fs::write(&config_path, "refresh_s: 1.0\n").unwrap();
    let watcher = ReloadWatcher::start(directory.path()).unwrap();
    let receiver = watcher.receiver();

    fs::write(&config_path, "refresh_s: 0.5\n").unwrap();
    sleep(Duration::from_millis(50));
    fs::write(&config_path, "refresh_s: 0.25\n").unwrap();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(ReloadEvent::Reload)
    );
    assert_eq!(
        receiver.recv_timeout(Duration::from_millis(400)),
        Err(RecvTimeoutError::Timeout)
    );
    fs::write(&config_path, "refresh_s: 0.3\n").unwrap();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(ReloadEvent::Reload)
    );
    watcher.stop();
}

#[test]
fn watcher_stop_disconnects_receiver() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("config.yaml"), "refresh_s: 1.0\n").unwrap();
    let watcher = ReloadWatcher::start(directory.path()).unwrap();
    let receiver = watcher.receiver();
    watcher.stop();
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
    fs::write(directory.path().join("config.yaml"), "refresh_s: 0.5\n").unwrap();
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
}

const MIN_PAGES_YAML: &str = "pages:\n  - id: overview\n    title: OVERVIEW\n";

#[test]
fn reloader_valid_change_updates_and_flags() {
    let directory = tempfile::tempdir().unwrap();
    let themes = directory.path().join("themes");
    fs::create_dir_all(&themes).unwrap();
    fs::write(
        themes.join("nebula.yaml"),
        "colors:\n  bg: \"#010203\"\nscale: [40, 50, 90]\n",
    )
    .unwrap();
    fs::write(
        directory.path().join("pages.yaml"),
        "pages:\n  - id: main\n    title: MAIN\n",
    )
    .unwrap();
    fs::write(
        directory.path().join("config.yaml"),
        "refresh_s: 0.5\ndisplay:\n  tile: 4\n  device:\n    vid: 0x1a87\ntheme:\n  preset: nebula\n",
    )
    .unwrap();
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        Config::default(),
        builtin_pages(),
        Theme::default(),
    );
    let outcome = reloader.reload();
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert_eq!(outcome.config.refresh_s, 0.5);
    assert_eq!(outcome.config.display.tile, 4);
    assert_eq!(outcome.config.display.device.vid, 0x1A87);
    assert_eq!(outcome.pages.pages.len(), 1);
    assert_eq!(outcome.pages.pages[0].id, "main");
    assert_eq!(outcome.theme.colors.bg, parse_color("#010203").unwrap());
    assert_eq!(outcome.theme.scale, [40.0, 50.0, 90.0]);
    assert!(outcome.config_changed);
    assert!(outcome.pages_changed);
    assert!(outcome.theme_changed);
    assert!(outcome.display_invalidate);
    assert!(outcome.device_changed);
    assert_eq!(outcome.removed_current_page, None);
    assert_eq!(outcome.current_page, None);
    assert_eq!(reloader.config().refresh_s, 0.5);
    assert_eq!(reloader.pages().pages[0].id, "main");
    assert_eq!(reloader.theme(), &outcome.theme);
}

#[test]
fn reloader_broken_yaml_keeps_previous_config_and_pages() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("config.yaml"),
        "refresh_s: [unclosed\n",
    )
    .unwrap();
    fs::write(directory.path().join("pages.yaml"), "pages: [unclosed\n").unwrap();
    let initial_config = Config {
        refresh_s: 2.0,
        ..Config::default()
    };
    let initial_pages = builtin_pages();
    let initial_theme = Theme::default();
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        initial_config.clone(),
        initial_pages.clone(),
        initial_theme.clone(),
    );
    let outcome = reloader.reload();
    assert_eq!(outcome.config, initial_config);
    assert_eq!(outcome.pages, initial_pages);
    assert_eq!(outcome.theme, initial_theme);
    assert_eq!(outcome.warnings.len(), 2);
    assert!(outcome.warnings[0].starts_with("config: "));
    assert!(outcome.warnings[0].ends_with("; keeping previous configuration"));
    assert!(outcome.warnings[1].starts_with("pages: "));
    assert!(outcome.warnings[1].ends_with("; keeping previous configuration"));
    assert!(!outcome.config_changed);
    assert!(!outcome.pages_changed);
    assert!(!outcome.theme_changed);
    assert!(!outcome.display_invalidate);
    assert!(!outcome.device_changed);
}

#[test]
fn reloader_invalid_key_keeps_current_and_removed_key_reverts() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("pages.yaml"), MIN_PAGES_YAML).unwrap();
    fs::write(
        directory.path().join("config.yaml"),
        "refresh_s: \"fast\"\n",
    )
    .unwrap();
    let initial_config = Config {
        refresh_s: 2.0,
        ..Config::default()
    };
    let initial_pages = parse_pages(MIN_PAGES_YAML).unwrap();
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        initial_config,
        initial_pages,
        Theme::default(),
    );
    let outcome = reloader.reload();
    assert_eq!(outcome.config.refresh_s, 2.0);
    assert_eq!(
        outcome.warnings,
        vec!["config: refresh_s: expected number; keeping 2".to_string()]
    );
    fs::write(directory.path().join("config.yaml"), "peek_s: 15\n").unwrap();
    let outcome = reloader.reload();
    assert_eq!(outcome.config.refresh_s, 1.0);
    assert_eq!(outcome.config.peek_s, 15.0);
    assert!(outcome.warnings.is_empty());
}

#[test]
fn reloader_theme_override_change_updates_theme() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("pages.yaml"), MIN_PAGES_YAML).unwrap();
    fs::write(
        directory.path().join("config.yaml"),
        "theme:\n  colors:\n    cyan: \"#010203\"\n    bg: \"badcolor\"\n  scale: [40, 50, 90]\n",
    )
    .unwrap();
    let initial_pages = parse_pages(MIN_PAGES_YAML).unwrap();
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        Config::default(),
        initial_pages,
        Theme::default(),
    );
    let outcome = reloader.reload();
    assert!(outcome.theme_changed);
    assert_eq!(outcome.theme.colors.cyan, parse_color("#010203").unwrap());
    assert_eq!(outcome.theme.colors.bg, Theme::default().colors.bg);
    assert_eq!(outcome.theme.scale, [40.0, 50.0, 90.0]);
    assert_eq!(
        outcome.warnings,
        vec![
            "config: theme.colors.bg: 'badcolor' is not a #RRGGBB color; using #0a0a12".to_string()
        ]
    );
}

#[test]
fn reloader_broken_theme_preset_keeps_previous_theme() {
    let directory = tempfile::tempdir().unwrap();
    let themes = directory.path().join("themes");
    fs::create_dir_all(&themes).unwrap();
    fs::write(
        themes.join("nebula.yaml"),
        "colors:\n  bg: \"#010203\"\nscale: [40, 50, 90]\n",
    )
    .unwrap();
    fs::write(directory.path().join("pages.yaml"), MIN_PAGES_YAML).unwrap();
    let config_yaml = "theme:\n  preset: nebula\n";
    fs::write(directory.path().join("config.yaml"), config_yaml).unwrap();
    let initial_config = validate_config_text(config_yaml, "builtin", None).config;
    let initial_pages = parse_pages(MIN_PAGES_YAML).unwrap();
    let mut warnings = Vec::new();
    let initial_theme = load_theme(&initial_config.theme, directory.path(), &mut warnings);
    assert!(warnings.is_empty(), "{:?}", warnings);
    assert_eq!(initial_theme.colors.bg, parse_color("#010203").unwrap());
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        initial_config,
        initial_pages,
        initial_theme.clone(),
    );
    fs::write(themes.join("nebula.yaml"), "colors: [unclosed\n").unwrap();
    let outcome = reloader.reload();
    assert_eq!(outcome.theme, initial_theme);
    assert!(!outcome.theme_changed);
    assert_eq!(outcome.warnings.len(), 1);
    assert!(outcome.warnings[0].contains("could not be loaded"));
    assert!(outcome.warnings[0].ends_with("; keeping previous configuration"));
}

#[test]
fn reloader_home_page_unknown_cleared() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("pages.yaml"), MIN_PAGES_YAML).unwrap();
    fs::write(directory.path().join("config.yaml"), "home_page: nope\n").unwrap();
    let initial_pages = parse_pages(MIN_PAGES_YAML).unwrap();
    let initial_config = Config {
        home_page: Some("overview".to_string()),
        ..Config::default()
    };
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        initial_config,
        initial_pages,
        Theme::default(),
    );
    let outcome = reloader.reload();
    assert_eq!(outcome.config.home_page, None);
    assert_eq!(
        outcome.warnings,
        vec![
            "config: home_page 'nope' does not match any enabled page; using first page"
                .to_string()
        ]
    );
    assert_eq!(reloader.home_page_id(), Some("overview".to_string()));
}

#[test]
fn reloader_removed_current_page_switches_to_home() {
    let directory = tempfile::tempdir().unwrap();
    let initial_pages_yaml =
        "pages:\n  - id: overview\n    title: OVERVIEW\n  - id: cpu\n    title: CPU\n";
    fs::write(directory.path().join("pages.yaml"), initial_pages_yaml).unwrap();
    fs::write(directory.path().join("config.yaml"), "refresh_s: 1.0\n").unwrap();
    let initial_pages = parse_pages(initial_pages_yaml).unwrap();
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        Config::default(),
        initial_pages,
        Theme::default(),
    );
    reloader.set_current_page(Some("cpu"));
    assert_eq!(reloader.current_page(), Some("cpu"));
    fs::write(
        directory.path().join("pages.yaml"),
        "pages:\n  - id: overview\n    title: OVERVIEW\n",
    )
    .unwrap();
    let outcome = reloader.reload();
    assert_eq!(outcome.removed_current_page, Some("cpu".to_string()));
    assert_eq!(outcome.current_page, Some("overview".to_string()));
    assert!(outcome.pages_changed);
    assert_eq!(reloader.current_page(), Some("overview"));
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
}

#[test]
fn display_invalidate_and_device_change_flags() {
    let base = DisplaySection::default();
    for changed in [
        DisplaySection {
            rotate: 270,
            ..base.clone()
        },
        DisplaySection {
            tile: 4,
            ..base.clone()
        },
        DisplaySection {
            merge_gap: 8,
            ..base.clone()
        },
        DisplaySection {
            max_block_px: 6400,
            ..base.clone()
        },
        DisplaySection {
            refresh_band: 4,
            ..base.clone()
        },
        DisplaySection {
            band_budget: 1000,
            ..base.clone()
        },
        DisplaySection {
            bulk_px: 3000,
            ..base.clone()
        },
        DisplaySection {
            mode: TxMode::Slow,
            ..base.clone()
        },
        DisplaySection {
            tx_budget_bytes: 1024,
            ..base.clone()
        },
        DisplaySection {
            slow: SlowConfig {
                noncritical_s: 5.0,
                ..SlowConfig::default()
            },
            ..base.clone()
        },
    ] {
        assert!(display_requires_invalidate(&base, &changed));
    }
    assert!(!display_requires_invalidate(
        &base,
        &DisplaySection {
            brightness: 50,
            ..base.clone()
        }
    ));
    assert!(!display_requires_invalidate(
        &base,
        &DisplaySection {
            flood_bytes: 10,
            ..base.clone()
        }
    ));
    assert!(!display_requires_invalidate(
        &base,
        &DisplaySection {
            device: DeviceSection {
                vid: 1,
                ..DeviceSection::default()
            },
            ..base.clone()
        }
    ));
    assert!(!display_requires_invalidate(&base, &base));

    let device_base = DeviceSection::default();
    assert!(!device_changed(&device_base, &device_base));
    for changed in [
        DeviceSection {
            profile: "other".to_string(),
            ..device_base.clone()
        },
        DeviceSection {
            vid: 1,
            ..device_base.clone()
        },
        DeviceSection {
            pid: 1,
            ..device_base.clone()
        },
        DeviceSection {
            serial: Some("abc".to_string()),
            ..device_base.clone()
        },
        DeviceSection {
            port: Some(PathBuf::from("/dev/ttyACM9")),
            ..device_base.clone()
        },
        DeviceSection {
            index: 1,
            ..device_base.clone()
        },
    ] {
        assert!(device_changed(&device_base, &changed));
    }
}

#[test]
fn watcher_event_drives_reloader() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("pages.yaml"), MIN_PAGES_YAML).unwrap();
    fs::write(directory.path().join("config.yaml"), "refresh_s: 1.0\n").unwrap();
    let pages = parse_pages(MIN_PAGES_YAML).unwrap();
    let mut reloader = Reloader::new(
        directory.path().to_path_buf(),
        Config::default(),
        pages,
        Theme::default(),
    );
    let watcher = ReloadWatcher::start(directory.path()).unwrap();
    let receiver = watcher.receiver();
    fs::write(directory.path().join("config.yaml"), "refresh_s: 0.25\n").unwrap();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(ReloadEvent::Reload)
    );
    let outcome = reloader.reload();
    assert_eq!(outcome.config.refresh_s, 0.25);
    assert!(outcome.config_changed);
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    watcher.stop();
}
