use std::collections::BTreeMap;
use std::path::PathBuf;

use kurobe::config::model::{AlertTint, LayoutConfig, ThemeOverrides, TintStyle};
use kurobe::config::pages::{
    BarSpec, ListCard, ListSource, MaxSpec, Page, RowTemplate, TextSpec, builtin_pages,
};
use kurobe::gfx::canvas::{Canvas, Rgba};
use kurobe::gfx::png::write_png;
use kurobe::render::alert::{AlertOutput, AlertTinter, apply_tint, severity};
use kurobe::render::format::{
    ResolvedText, format_metric, format_template, resolve_text, resolve_text_color,
};
use kurobe::render::pages::{ImageCache, render_page};
use kurobe::render::palette::{
    arc_color, bar_color, clamp01, heat_color, lerp_color, parse_color, scale_color, segment_color,
    spectrum_color,
};
use kurobe::render::text::{
    TextAlign, compact_label, draw_text, glyph_rows, text_height, text_width, truncate_to_width,
};
use kurobe::render::theme::{BUILTIN_THEMES, Theme, builtin_theme_yaml, load_theme};
use kurobe::render::widgets::{resolve_bar, resolve_list_rows, spark_points};
use kurobe::sensors::mock::mock_snapshot;
use kurobe::sensors::{CpuMetrics, GpuMetrics, MemoryMetrics, MetricValue, Snapshot};

#[test]
fn semantic_scale_boundaries_and_gradient() {
    let theme = Theme::default();
    assert_eq!(scale_color(theme.scale, 49.9, &theme), theme.colors.white);
    assert_eq!(scale_color(theme.scale, 50.0, &theme), theme.colors.green);
    assert_eq!(scale_color(theme.scale, 60.0, &theme), theme.colors.green);
    assert_eq!(
        scale_color(theme.scale, 80.0, &theme),
        lerp_color(theme.colors.yellow, theme.colors.orange, 0.5)
    );
    assert_eq!(scale_color(theme.scale, 100.0, &theme), theme.colors.red);
    assert_eq!(
        scale_color(theme.scale, 70.0, &theme),
        lerp_color(theme.colors.green, theme.colors.yellow, 0.75)
    );
    assert_eq!(
        scale_color(theme.scale, 90.0, &theme),
        lerp_color(theme.colors.orange, theme.colors.red, 0.25)
    );

    let mut custom = theme.clone();
    custom.scale = [10.0, 20.0, 30.0];
    assert_eq!(
        scale_color(custom.scale, 10.0, &custom),
        custom.colors.green
    );
    assert_eq!(scale_color(custom.scale, 30.0, &custom), custom.colors.red);
    assert_eq!(scale_color(custom.scale, 9.0, &custom), custom.colors.white);
}

#[test]
fn spectrum_and_heat_helpers() {
    let theme = Theme::default();
    assert_eq!(spectrum_color(0.0, &theme), theme.colors.cyan);
    assert_eq!(spectrum_color(0.25, &theme), theme.colors.green);
    assert_eq!(spectrum_color(0.5, &theme), theme.colors.yellow);
    assert_eq!(spectrum_color(0.75, &theme), theme.colors.orange);
    assert_eq!(spectrum_color(1.0, &theme), theme.colors.red);
    assert_eq!(spectrum_color(-1.0, &theme), theme.colors.cyan);
    assert_eq!(spectrum_color(2.0, &theme), theme.colors.red);
    assert_eq!(clamp01(-0.5), 0.0);
    assert_eq!(clamp01(0.5), 0.5);
    assert_eq!(clamp01(1.5), 1.0);

    assert_eq!(
        heat_color(50.0, 0.0, 100.0, &theme),
        spectrum_color(0.5, &theme)
    );
    assert_eq!(
        heat_color(0.0, 0.0, 0.0, &theme),
        spectrum_color(0.0, &theme)
    );
}

#[test]
fn bar_arc_and_segment_color_choices() {
    let theme = Theme::default();
    assert_eq!(
        parse_color("#ff00aa").unwrap(),
        kurobe::gfx::canvas::Rgba::rgb(255, 0, 170)
    );
    assert_eq!(
        parse_color("ff00aa").unwrap_err(),
        "invalid color: ff00aa (expected #RRGGBB)"
    );
    assert_eq!(
        parse_color("#fff").unwrap_err(),
        "invalid color: #fff (expected #RRGGBB)"
    );
    assert_eq!(
        parse_color("#gggggg").unwrap_err(),
        "invalid color: #gggggg (expected #RRGGBB)"
    );

    assert_eq!(
        bar_color(80.0, 0.0, 100.0, "heat", &theme),
        scale_color(theme.scale, 80.0, &theme)
    );
    assert_eq!(
        bar_color(50.0, 0.0, 100.0, "spectrum", &theme),
        heat_color(50.0, 0.0, 100.0, &theme)
    );
    assert_eq!(
        bar_color(50.0, 0.0, 100.0, "cyan", &theme),
        theme.colors.cyan
    );
    assert_eq!(
        bar_color(50.0, 0.0, 100.0, "nope", &theme),
        theme.colors.white
    );

    assert_eq!(
        arc_color(50.0, 0.0, 100.0, "heat", &theme),
        heat_color(50.0, 0.0, 100.0, &theme)
    );
    assert_eq!(
        arc_color(50.0, 0.0, 100.0, "spectrum", &theme),
        heat_color(50.0, 0.0, 100.0, &theme)
    );
    assert_eq!(arc_color(50.0, 0.0, 100.0, "red", &theme), theme.colors.red);
    assert_eq!(
        arc_color(50.0, 0.0, 100.0, "nope", &theme),
        theme.colors.white
    );

    assert_eq!(
        segment_color(50.0, 100.0, Some("heat"), Some(60.0), Some(90.0), &theme),
        spectrum_color(0.5, &theme)
    );
    assert_eq!(
        segment_color(30.0, 100.0, None, Some(60.0), Some(90.0), &theme),
        theme.colors.cyan
    );
    assert_eq!(
        segment_color(60.0, 100.0, None, Some(60.0), Some(90.0), &theme),
        theme.colors.orange
    );
    assert_eq!(
        segment_color(90.0, 100.0, None, Some(60.0), Some(90.0), &theme),
        theme.colors.red
    );
}

#[test]
fn format_metric_and_template_resolution() {
    assert_eq!(format_metric(&MetricValue::Unavailable, None), "--");
    assert_eq!(
        format_metric(&MetricValue::Str("abc".to_string()), Some(1)),
        "abc"
    );
    assert_eq!(format_metric(&MetricValue::Int(45), None), "45");
    assert_eq!(format_metric(&MetricValue::Int(45), Some(1)), "45.0");
    assert_eq!(format_metric(&MetricValue::Float(45.0), None), "45");
    assert_eq!(format_metric(&MetricValue::Float(45.5), None), "45.5");
    assert_eq!(format_metric(&MetricValue::Float(45.567), None), "45.57");
    assert_eq!(format_metric(&MetricValue::Float(45.567), Some(0)), "46");
    assert_eq!(format_metric(&MetricValue::Float(45.567), Some(2)), "45.57");
    assert_eq!(format_metric(&MetricValue::Float(45.0), Some(1)), "45.0");
    assert_eq!(format_metric(&MetricValue::List(Vec::new()), None), "--");
    assert_eq!(format_metric(&MetricValue::Object(Vec::new()), None), "--");

    let lookup = |key: &str| match key {
        "cpu_load" => MetricValue::Float(45.567),
        "mem_used" => MetricValue::Float(3.2),
        "name" => MetricValue::Str("Bob".to_string()),
        _ => MetricValue::Unavailable,
    };
    assert_eq!(
        format_template(
            "CPU {cpu_load:.0f}% {{x}} {name} {mem_used:.1f} {missing}",
            &lookup
        ),
        "CPU 46% {x} Bob 3.2 --"
    );
    assert_eq!(format_template("bad {unclosed", &lookup), "bad {unclosed");
}

#[test]
fn text_spec_color_rules() {
    let theme = Theme::default();
    let lookup = |key: &str| match key {
        "cpu_temp" => MetricValue::Float(55.0),
        "mem_pct" => MetricValue::Float(80.0),
        "cpu" => MetricValue::Float(70.0),
        "name" => MetricValue::Str("Bob".to_string()),
        _ => MetricValue::Unavailable,
    };
    assert_eq!(
        resolve_text(
            &TextSpec::Plain("Hello {name}".to_string()),
            &lookup,
            &theme
        ),
        ResolvedText {
            text: "Hello Bob".to_string(),
            color: theme.colors.white
        }
    );
    let temp = resolve_text(
        &TextSpec::Fancy {
            text: "{cpu_temp:.0f}".to_string(),
            value: Some("cpu_temp".to_string()),
            color: Some("cyan".to_string()),
            warn: None,
            crit: None,
        },
        &lookup,
        &theme,
    );
    assert_eq!(temp.text, "55");
    assert_eq!(temp.color, scale_color(theme.scale, 55.0, &theme));
    let util = resolve_text(
        &TextSpec::Fancy {
            text: "{mem_pct:.0f}".to_string(),
            value: Some("mem_pct".to_string()),
            color: Some("cyan".to_string()),
            warn: None,
            crit: None,
        },
        &lookup,
        &theme,
    );
    assert_eq!(util.text, "80");
    assert_eq!(util.color, scale_color(theme.scale, 80.0, &theme));
    let cpu = resolve_text(
        &TextSpec::Fancy {
            text: String::new(),
            value: Some("cpu".to_string()),
            color: Some("cyan".to_string()),
            warn: None,
            crit: None,
        },
        &lookup,
        &theme,
    );
    assert_eq!(cpu.text, "");
    assert_eq!(cpu.color, scale_color(theme.scale, 70.0, &theme));

    assert_eq!(
        resolve_text_color(
            Some("other"),
            Some(95.0),
            Some(70.0),
            Some(90.0),
            Some("cyan"),
            &theme
        ),
        theme.colors.magenta
    );
    assert_eq!(
        resolve_text_color(
            Some("other"),
            Some(80.0),
            Some(70.0),
            Some(90.0),
            Some("cyan"),
            &theme
        ),
        theme.colors.orange
    );
    assert_eq!(
        resolve_text_color(None, None, None, None, Some("cyan"), &theme),
        theme.colors.cyan
    );
    for name in ["heat", "spectrum", "unknown"] {
        assert_eq!(
            resolve_text_color(None, None, None, None, Some(name), &theme),
            theme.colors.white
        );
    }
}

#[test]
fn bitmap_font_measurement_and_clipping() {
    for scale in 1..=4u32 {
        assert_eq!(text_width("", scale), 0);
        assert_eq!(text_height(scale), 7 * scale);
        assert_eq!(text_width("AB", scale), 2 * 6 * scale - scale);
    }
    assert_eq!(text_width("é", 1), 5);
    assert_eq!(glyph_rows(' '), [0; 7]);
    assert_eq!(glyph_rows('é'), glyph_rows('?'));
    assert!(glyph_rows('é').iter().any(|&row| row != 0));

    let mut canvas = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    draw_text(
        &mut canvas,
        475,
        315,
        "ABCDEF",
        2,
        Rgba::rgb(255, 255, 255),
        TextAlign::Left,
    );
    draw_text(
        &mut canvas,
        0,
        0,
        "XYZ",
        8,
        Rgba::rgb(255, 255, 0),
        TextAlign::Right,
    );
    draw_text(
        &mut canvas,
        240,
        160,
        "CENTER",
        1,
        Rgba::rgba(255, 255, 255, 128),
        TextAlign::Center,
    );

    let mut canvas = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    draw_text(
        &mut canvas,
        0,
        0,
        "A",
        1,
        Rgba::rgba(255, 0, 0, 128),
        TextAlign::Left,
    );
    assert!(
        canvas
            .pixels()
            .iter()
            .any(|&pixel| pixel == Rgba::rgb(128, 0, 0))
    );

    let mut canvas = Canvas::new(32, 16, Rgba::rgb(0, 0, 0)).unwrap();
    draw_text(
        &mut canvas,
        0,
        0,
        " ",
        2,
        Rgba::rgb(255, 255, 255),
        TextAlign::Left,
    );
    assert!(
        canvas
            .pixels()
            .iter()
            .all(|&pixel| pixel == Rgba::rgb(0, 0, 0))
    );

    let mut canvas = Canvas::new(32, 16, Rgba::rgb(0, 0, 0)).unwrap();
    draw_text(
        &mut canvas,
        0,
        0,
        "é",
        1,
        Rgba::rgb(255, 255, 255),
        TextAlign::Left,
    );
    assert!(
        canvas
            .pixels()
            .iter()
            .any(|&pixel| pixel != Rgba::rgb(0, 0, 0))
    );
}

#[test]
fn theme_defaults_presets_and_overrides() {
    let theme = Theme::default();
    assert_eq!(theme.colors.white, parse_color("#f5f5f5").unwrap());
    assert_eq!(theme.colors.dim, parse_color("#8a8a99").unwrap());
    assert_eq!(theme.colors.cyan, parse_color("#00d7ff").unwrap());
    assert_eq!(theme.colors.blue, parse_color("#5f87ff").unwrap());
    assert_eq!(theme.colors.green, parse_color("#5fdf5f").unwrap());
    assert_eq!(theme.colors.yellow, parse_color("#ffd75f").unwrap());
    assert_eq!(theme.colors.orange, parse_color("#ffaf00").unwrap());
    assert_eq!(theme.colors.magenta, parse_color("#ff5fff").unwrap());
    assert_eq!(theme.colors.red, parse_color("#ff5f5f").unwrap());
    assert_eq!(theme.colors.panel, parse_color("#14141f").unwrap());
    assert_eq!(theme.colors.border, parse_color("#2e2e44").unwrap());
    assert_eq!(theme.colors.bg, parse_color("#0a0a12").unwrap());
    assert_eq!(theme.scale, [50.0, 60.0, 100.0]);
    assert_eq!(theme.background, None);
    assert_eq!(theme.logos, None);

    assert_eq!(BUILTIN_THEMES, &["default", "nebula", "ember"]);
    for name in BUILTIN_THEMES {
        assert!(builtin_theme_yaml(name).is_some());
    }
    assert!(builtin_theme_yaml("missing").is_none());

    let empty_dir = tempfile::tempdir().unwrap();
    let mut warnings = Vec::new();
    let default_loaded = load_theme(&ThemeOverrides::default(), empty_dir.path(), &mut warnings);
    assert!(warnings.is_empty());
    assert_eq!(default_loaded, theme);

    let nebula_loaded = load_theme(
        &ThemeOverrides {
            preset: "nebula".to_string(),
            ..ThemeOverrides::default()
        },
        empty_dir.path(),
        &mut warnings,
    );
    assert!(warnings.is_empty());
    assert_eq!(nebula_loaded.colors.bg, parse_color("#0d0618").unwrap());
    assert_eq!(nebula_loaded.colors.cyan, parse_color("#7af7ff").unwrap());
    assert_ne!(nebula_loaded, theme);

    let ember_loaded = load_theme(
        &ThemeOverrides {
            preset: "ember".to_string(),
            ..ThemeOverrides::default()
        },
        empty_dir.path(),
        &mut warnings,
    );
    assert!(warnings.is_empty());
    assert_eq!(ember_loaded.colors.bg, parse_color("#120a06").unwrap());
    assert_eq!(ember_loaded.colors.orange, parse_color("#ff9a3c").unwrap());
    assert_ne!(ember_loaded, theme);

    let override_dir = tempfile::tempdir().unwrap();
    let themes_dir = override_dir.path().join("themes");
    std::fs::create_dir_all(&themes_dir).unwrap();
    std::fs::write(
        themes_dir.join("default.yaml"),
        "colors:\n  bg: \"#112233\"\nscale: [40, 50, 90]\n",
    )
    .unwrap();
    let mut warnings = Vec::new();
    let overridden = load_theme(
        &ThemeOverrides::default(),
        override_dir.path(),
        &mut warnings,
    );
    assert!(warnings.is_empty());
    assert_eq!(overridden.colors.bg, parse_color("#112233").unwrap());
    assert_eq!(overridden.scale, [40.0, 50.0, 90.0]);

    let mut warnings = Vec::new();
    let missing = load_theme(
        &ThemeOverrides {
            preset: "missing".to_string(),
            ..ThemeOverrides::default()
        },
        empty_dir.path(),
        &mut warnings,
    );
    assert_eq!(
        warnings,
        vec!["config: theme.preset: 'missing' not found; using default".to_string()]
    );
    assert_eq!(missing, Theme::default());

    let bad_dir = tempfile::tempdir().unwrap();
    let bad_themes = bad_dir.path().join("themes");
    std::fs::create_dir_all(&bad_themes).unwrap();
    std::fs::write(bad_themes.join("bad.yaml"), "colors: []\n").unwrap();
    let mut warnings = Vec::new();
    let bad = load_theme(
        &ThemeOverrides {
            preset: "bad".to_string(),
            ..ThemeOverrides::default()
        },
        bad_dir.path(),
        &mut warnings,
    );
    assert_eq!(
        warnings,
        vec![
            "config: theme.preset: 'bad' could not be loaded (colors must be a mapping); using default"
                .to_string()
        ]
    );
    assert_eq!(bad, Theme::default());

    let mut colors = BTreeMap::new();
    colors.insert("bg".to_string(), "nope".to_string());
    colors.insert("wat".to_string(), "#ffffff".to_string());
    let mut warnings = Vec::new();
    let invalid = load_theme(
        &ThemeOverrides {
            colors,
            ..ThemeOverrides::default()
        },
        empty_dir.path(),
        &mut warnings,
    );
    assert_eq!(invalid.colors.bg, theme.colors.bg);
    assert_eq!(
        warnings,
        vec![
            "config: theme.colors.bg: 'nope' is not a #RRGGBB color; using #0a0a12".to_string(),
            "config: theme.colors.wat: unknown theme color; ignoring".to_string(),
        ]
    );

    assert_eq!(parse_color("#ff00aa").unwrap(), Rgba::rgb(255, 0, 170));
    assert_eq!(
        parse_color("ff00aa").unwrap_err(),
        "invalid color: ff00aa (expected #RRGGBB)"
    );
    assert_eq!(
        parse_color("#fff").unwrap_err(),
        "invalid color: #fff (expected #RRGGBB)"
    );
    assert_eq!(
        parse_color("#gggggg").unwrap_err(),
        "invalid color: #gggggg (expected #RRGGBB)"
    );
}

#[test]
fn theme_asset_resolution_and_logo_override() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path();
    let mut warnings = Vec::new();
    let theme = load_theme(
        &ThemeOverrides {
            background: Some(PathBuf::from("bg.png")),
            logos: Some(vec!["a.png".to_string(), "/abs/logo.png".to_string()]),
            ..ThemeOverrides::default()
        },
        config_dir,
        &mut warnings,
    );
    assert!(warnings.is_empty());
    assert_eq!(theme.background, Some(config_dir.join("bg.png")));
    assert_eq!(
        theme.logos,
        Some(vec![
            config_dir.join("a.png"),
            PathBuf::from("/abs/logo.png"),
        ])
    );

    let theme = load_theme(
        &ThemeOverrides {
            background: Some(PathBuf::from("/abs/bg.png")),
            logos: Some(vec!["rel.png".to_string()]),
            ..ThemeOverrides::default()
        },
        config_dir,
        &mut warnings,
    );
    assert!(warnings.is_empty());
    assert_eq!(theme.background, Some(PathBuf::from("/abs/bg.png")));
    assert_eq!(theme.logos, Some(vec![config_dir.join("rel.png")]));
}

#[test]
fn alert_severity_and_smoothing() {
    let cfg = AlertTint {
        enabled: true,
        temp: [70.0, 90.0],
        load: [80.0, 100.0],
        strength: 0.8,
        steps: 5,
        style: TintStyle::Background,
    };
    assert_eq!(severity(&Snapshot::default(), &cfg), 0.0);

    let partial = Snapshot {
        cpu: CpuMetrics {
            temp_c: Some(75.0),
            ..CpuMetrics::default()
        },
        ..Snapshot::default()
    };
    assert!((severity(&partial, &cfg) - 0.25).abs() < 1e-12);

    let max_snapshot = Snapshot {
        cpu: CpuMetrics {
            temp_c: Some(75.0),
            load_pct: 90.0,
            ..CpuMetrics::default()
        },
        memory: MemoryMetrics {
            pct: 95.0,
            ..MemoryMetrics::default()
        },
        ..Snapshot::default()
    };
    assert!((severity(&max_snapshot, &cfg) - 0.75).abs() < 1e-12);

    let high = Snapshot {
        memory: MemoryMetrics {
            pct: 200.0,
            ..MemoryMetrics::default()
        },
        ..Snapshot::default()
    };
    assert_eq!(severity(&high, &cfg), 1.0);

    let with_gpu = Snapshot {
        cpu: CpuMetrics {
            temp_c: Some(75.0),
            ..CpuMetrics::default()
        },
        gpu: Some(GpuMetrics {
            temp_c: Some(100.0),
            load_pct: Some(100.0),
            ..GpuMetrics::default()
        }),
        ..Snapshot::default()
    };
    assert_eq!(severity(&with_gpu, &cfg), 1.0);

    let mut tinter = AlertTinter::new();
    let disabled = AlertTint {
        enabled: false,
        ..cfg.clone()
    };
    let out = tinter.update(&high, &disabled, 0.5);
    assert_eq!(
        out,
        AlertOutput {
            level: 0.0,
            quantized: 0.0,
            alpha: 0.0,
            style: TintStyle::Background,
        }
    );

    let target = Snapshot {
        memory: MemoryMetrics {
            pct: 96.0,
            ..MemoryMetrics::default()
        },
        ..Snapshot::default()
    };
    let mut tinter = AlertTinter::new();
    let out = tinter.update(&target, &cfg, 0.5);
    assert!((out.level - 0.8).abs() < 1e-12);
    assert!((out.quantized - 0.8).abs() < 1e-12);
    assert!((out.alpha - 0.64).abs() < 1e-12);

    let out = tinter.update(&Snapshot::default(), &cfg, 0.5);
    assert!((out.level - 0.72).abs() < 1e-12);
    assert!((out.quantized - 0.8).abs() < 1e-12);
    assert!((out.alpha - 0.64).abs() < 1e-12);
    let out = tinter.update(&Snapshot::default(), &cfg, 0.0);
    assert!((out.level - 0.72).abs() < 1e-12);
    tinter.reset();
    let out = tinter.update(&Snapshot::default(), &cfg, 0.5);
    assert_eq!(out.level, 0.0);
}

#[test]
fn apply_tint_background_border_both_and_noop() {
    let theme = Theme::default();
    let base = Rgba::rgb(10, 20, 30);
    let noop = AlertOutput {
        level: 0.0,
        quantized: 0.0,
        alpha: 0.0,
        style: TintStyle::Background,
    };
    let mut canvas = Canvas::new(16, 16, base).unwrap();
    apply_tint(&mut canvas, &noop, &theme);
    assert!(canvas.pixels().iter().all(|&pixel| pixel == base));

    let output = AlertOutput {
        level: 0.5,
        quantized: 0.5,
        alpha: 0.5,
        style: TintStyle::Background,
    };
    let mut canvas = Canvas::new(16, 16, base).unwrap();
    apply_tint(&mut canvas, &output, &theme);
    let tint_alpha = (0.5f64 * 255.0).round() as u8;
    let mut expected = Canvas::new(16, 16, base).unwrap();
    expected.blend_pixel(8, 8, Rgba::rgba(255, 0, 0, tint_alpha));
    assert_eq!(canvas.get(8, 8), expected.get(8, 8));
    assert_ne!(canvas.get(0, 0), Some(base));

    let border = AlertOutput {
        style: TintStyle::Border,
        ..output.clone()
    };
    let mut canvas = Canvas::new(16, 16, base).unwrap();
    apply_tint(&mut canvas, &border, &theme);
    assert_eq!(canvas.get(8, 8), Some(base));
    assert_ne!(canvas.get(0, 0), Some(base));
    assert_ne!(canvas.get(15, 15), Some(base));

    let both = AlertOutput {
        style: TintStyle::Both,
        ..output
    };
    let mut canvas = Canvas::new(16, 16, base).unwrap();
    apply_tint(&mut canvas, &both, &theme);
    assert_ne!(canvas.get(8, 8), Some(base));
    assert_ne!(canvas.get(0, 0), Some(base));
    assert_ne!(canvas.get(15, 15), Some(base));
}

#[test]
fn list_rows_and_bar_resolution() {
    let theme = Theme::default();
    let object = |name: &str, cpu: f64| {
        MetricValue::Object(vec![
            ("name".to_string(), MetricValue::Str(name.to_string())),
            ("cpu".to_string(), MetricValue::Float(cpu)),
        ])
    };
    let lookup = |key: &str| match key {
        "cpu_load" => MetricValue::Float(80.0),
        "max_load" => MetricValue::Float(100.0),
        "cpu" => MetricValue::Float(55.0),
        "tag" => MetricValue::Str("fallback".to_string()),
        "fallback" => MetricValue::Str("root".to_string()),
        "proc_cpu" => MetricValue::List(vec![
            object("a", 10.0),
            object("b", 90.0),
            object("c", 50.0),
            object("d", 20.0),
        ]),
        _ => MetricValue::Unavailable,
    };

    let spec = BarSpec {
        label: Some("CPU {cpu_load:.0f}%".to_string()),
        value: "cpu_load".to_string(),
        min: 0.0,
        max: MaxSpec::Fixed(100.0),
        color: "heat".to_string(),
    };
    let bar = resolve_bar(&spec, &lookup, &theme).unwrap();
    assert_eq!(bar.label, Some("CPU 80%".to_string()));
    assert!((bar.fraction - 0.8).abs() < 1e-12);
    assert_eq!(bar.color, bar_color(80.0, 0.0, 100.0, "heat", &theme));

    let missing = BarSpec {
        label: None,
        value: "missing".to_string(),
        min: 0.0,
        max: MaxSpec::Fixed(100.0),
        color: "cyan".to_string(),
    };
    assert!(resolve_bar(&missing, &lookup, &theme).is_none());

    let keyed = BarSpec {
        label: None,
        value: "cpu".to_string(),
        min: 0.0,
        max: MaxSpec::Key("max_load".to_string()),
        color: "spectrum".to_string(),
    };
    let bar = resolve_bar(&keyed, &lookup, &theme).unwrap();
    assert!((bar.fraction - 0.55).abs() < 1e-12);
    assert_eq!(bar.color, heat_color(55.0, 0.0, 100.0, &theme));

    let missing_max = BarSpec {
        label: None,
        value: "cpu".to_string(),
        min: 0.0,
        max: MaxSpec::Key("unknown".to_string()),
        color: "heat".to_string(),
    };
    let bar = resolve_bar(&missing_max, &lookup, &theme).unwrap();
    assert!((bar.fraction - 0.55).abs() < 1e-12);

    let card = ListCard {
        row_h: 20,
        source: ListSource::From {
            key: "proc_cpu".to_string(),
            slice: Some((1, 3)),
            row: RowTemplate {
                label: Some(TextSpec::Plain("{name}".to_string())),
                text: Some(TextSpec::Plain("{cpu:.1f}% {tag}".to_string())),
                value: Some("cpu".to_string()),
                bar: Some(BarSpec {
                    label: Some("{name}".to_string()),
                    value: "cpu".to_string(),
                    min: 0.0,
                    max: MaxSpec::Fixed(100.0),
                    color: "heat".to_string(),
                }),
            },
        },
    };
    let rows = resolve_list_rows(&card, &lookup, &theme);
    assert_eq!(rows.len(), 2);
    let first = &rows[0];
    assert_eq!(first.label.as_ref().unwrap().text, "b");
    assert_eq!(
        first.label.as_ref().unwrap().color,
        scale_color(theme.scale, 90.0, &theme)
    );
    assert_eq!(first.text.as_ref().unwrap().text, "90.0% fallback");
    assert_eq!(
        first.text.as_ref().unwrap().color,
        scale_color(theme.scale, 90.0, &theme)
    );
    let bar = first.bar.as_ref().unwrap();
    assert_eq!(bar.label, Some("b".to_string()));
    assert!((bar.fraction - 0.9).abs() < 1e-12);
    assert_eq!(bar.color, bar_color(90.0, 0.0, 100.0, "heat", &theme));
    let second = &rows[1];
    assert_eq!(second.label.as_ref().unwrap().text, "c");
    assert_eq!(second.text.as_ref().unwrap().text, "50.0% fallback");
    assert_eq!(
        second.text.as_ref().unwrap().color,
        scale_color(theme.scale, 50.0, &theme)
    );
    assert!((second.bar.as_ref().unwrap().fraction - 0.5).abs() < 1e-12);

    let explicit = ListCard {
        row_h: 20,
        source: ListSource::Rows(vec![RowTemplate {
            label: Some(TextSpec::Plain("L".to_string())),
            text: Some(TextSpec::Plain("{fallback}".to_string())),
            value: None,
            bar: None,
        }]),
    };
    let rows = resolve_list_rows(&explicit, &lookup, &theme);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label.as_ref().unwrap().text, "L");
    assert_eq!(rows[0].label.as_ref().unwrap().color, theme.colors.white);
    assert_eq!(rows[0].text.as_ref().unwrap().text, "root");
    assert_eq!(rows[0].text.as_ref().unwrap().color, theme.colors.white);
    assert!(rows[0].bar.is_none());

    let missing_card = ListCard {
        row_h: 20,
        source: ListSource::From {
            key: "missing".to_string(),
            slice: None,
            row: RowTemplate::default(),
        },
    };
    assert!(resolve_list_rows(&missing_card, &lookup, &theme).is_empty());
    let not_list = ListCard {
        row_h: 20,
        source: ListSource::From {
            key: "cpu_load".to_string(),
            slice: None,
            row: RowTemplate::default(),
        },
    };
    assert!(resolve_list_rows(&not_list, &lookup, &theme).is_empty());
}

#[test]
fn spark_points_normalization_and_single_point() {
    assert!(spark_points(&[], 10, 10, 0.0).is_empty());
    assert_eq!(
        spark_points(&[0.0, 50.0, 100.0], 5, 5, 0.0),
        vec![(0, 4), (2, 2), (4, 0)]
    );
    assert_eq!(spark_points(&[5.0, 15.0], 3, 3, 10.0), vec![(0, 2), (2, 0)]);
    assert_eq!(spark_points(&[5.0, 5.0], 5, 5, 10.0), vec![(0, 4), (4, 4)]);
    assert_eq!(spark_points(&[50.0], 5, 5, 0.0), vec![(4, 0)]);

    let points = spark_points(&[0.0, 25.0, 50.0, 100.0], 10, 10, 0.0);
    assert!(points.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert_eq!(points.first().unwrap().0, 0);
    assert_eq!(points.last().unwrap().0, 9);
}

fn region_has_non_background(canvas: &Canvas, x0: u32, y0: u32, x1: u32, y1: u32) -> bool {
    for y in y0..y1 {
        for x in x0..x1 {
            if canvas.get(x, y) != Some(Rgba::rgb(0x0a, 0x0a, 0x12)) {
                return true;
            }
        }
    }
    false
}

#[test]
fn render_all_builtin_pages_with_mock() {
    let pages = builtin_pages();
    assert_eq!(pages.pages.len(), 7);
    let snapshot = mock_snapshot(0);
    let no_gpu = Snapshot {
        gpu: None,
        ..mock_snapshot(0)
    };
    let theme = Theme::default();
    let layout = LayoutConfig::default();
    let tint = AlertTinter::new().update(&snapshot, &AlertTint::default(), 10.0);
    let mut images = ImageCache::new();
    let mut rendered = Vec::new();
    for page in &pages.pages {
        let canvas = render_page(page, &snapshot, &theme, &layout, &tint, &mut images);
        assert_eq!(canvas.width(), 480);
        assert_eq!(canvas.height(), 320);
        assert!(
            region_has_non_background(&canvas, 8, 8, 200, 26),
            "title missing on {}",
            page.id
        );
        assert!(
            region_has_non_background(&canvas, 20, 80, 220, 270),
            "ring missing on {}",
            page.id
        );
        assert!(
            region_has_non_background(&canvas, 240, 24, 472, 312),
            "cards missing on {}",
            page.id
        );
        rendered.push(canvas);

        let canvas = render_page(page, &no_gpu, &theme, &layout, &tint, &mut images);
        assert_eq!(canvas.width(), 480);
        assert_eq!(canvas.height(), 320);
    }
    for pair in rendered.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
    assert!(images.warnings().is_empty(), "{:?}", images.warnings());
}

#[test]
fn render_background_logo_scaling_and_missing_warning() {
    let directory = tempfile::tempdir().unwrap();
    let background_path = directory.path().join("bg.png");
    let background = Canvas::new(20, 10, Rgba::rgb(10, 200, 30)).unwrap();
    write_png(&background_path, &background).unwrap();
    let logo_path = directory.path().join("logo.png");
    let logo = Canvas::new(20, 10, Rgba::rgb(255, 0, 0)).unwrap();
    write_png(&logo_path, &logo).unwrap();

    let page = Page {
        id: "p".to_string(),
        title: "T".to_string(),
        logos: None,
        ring: None,
        cards: Vec::new(),
    };
    let snapshot = mock_snapshot(0);
    let theme = Theme {
        background: Some(background_path),
        logos: Some(vec![logo_path.clone(), logo_path]),
        ..Theme::default()
    };
    let layout = LayoutConfig::default();
    let tint = AlertOutput {
        level: 0.0,
        quantized: 0.0,
        alpha: 0.0,
        style: TintStyle::Background,
    };
    let mut images = ImageCache::new();
    let canvas = render_page(&page, &snapshot, &theme, &layout, &tint, &mut images);
    assert_eq!(canvas.get(240, 160), Some(Rgba::rgb(10, 200, 30)));
    assert_eq!(canvas.get(479, 319), Some(Rgba::rgb(10, 200, 30)));
    assert_eq!(canvas.get(20, 300), Some(Rgba::rgb(255, 0, 0)));
    assert_eq!(canvas.get(200, 300), Some(Rgba::rgb(255, 0, 0)));
    assert!(images.warnings().is_empty());

    let missing = directory.path().join("missing.png");
    let missing_theme = Theme {
        background: Some(missing.clone()),
        logos: Some(vec![missing.clone()]),
        ..Theme::default()
    };
    let mut images = ImageCache::new();
    let canvas = render_page(
        &page,
        &snapshot,
        &missing_theme,
        &layout,
        &tint,
        &mut images,
    );
    assert_eq!(canvas.width(), 480);
    assert_eq!(images.warnings().len(), 1);
    assert!(images.warnings()[0].starts_with(&format!(
        "render: failed to read png {}: ",
        missing.display()
    )));
    let _ = render_page(
        &page,
        &snapshot,
        &missing_theme,
        &layout,
        &tint,
        &mut images,
    );
    assert_eq!(images.warnings().len(), 1);
}

#[test]
fn unicode_degree_middledot_and_truncation() {
    let q = glyph_rows('?');
    for ch in ['°', '·', '…', '–', '—'] {
        assert_ne!(glyph_rows(ch), q, "expected dedicated glyph for {ch:?}");
        assert!(glyph_rows(ch).iter().any(|&row| row != 0));
    }
    assert_eq!(truncate_to_width("HELLO", 1, 100), "HELLO");
    assert_eq!(truncate_to_width("HELLO", 1, 0), "");
    let truncated = truncate_to_width("192.168.0.123", 1, 50);
    assert!(text_width(&truncated, 1) <= 50);
    assert!(truncated.ends_with('…'));

    let cpu = compact_label("Intel(R) Xeon(R) CPU E5-2650 v4 @ 2.20GHz", 1, 96);
    assert!(text_width(&cpu, 1) <= 96);
    assert!(!cpu.contains("(R)"));
    assert!(!cpu.contains("@"));
    assert!(cpu.contains("Xeon"));
}

#[test]
fn stats_card_four_items_avoids_horizontal_overlap() {
    use kurobe::config::pages::{CardKind, CardSpec, StatsCard, StatsItem};
    use kurobe::render::widgets::draw_card;

    let card = CardSpec {
        h: 88,
        title: Some(TextSpec::Plain("DISKS · NETWORK".to_string())),
        kind: CardKind::Stats(StatsCard {
            items: vec![
                StatsItem {
                    label: "Disk".to_string(),
                    text: TextSpec::Plain("--°C".to_string()),
                },
                StatsItem {
                    label: "Drives".to_string(),
                    text: TextSpec::Plain("3".to_string()),
                },
                StatsItem {
                    label: "IP".to_string(),
                    text: TextSpec::Plain("192.168.0.123".to_string()),
                },
                StatsItem {
                    label: "Nprocs".to_string(),
                    text: TextSpec::Plain("2882".to_string()),
                },
            ],
            footer: None,
        }),
    };
    let theme = Theme::default();
    let lookup = |_: &str| MetricValue::Unavailable;
    let mut canvas = Canvas::new(260, 110, theme.colors.bg).unwrap();
    draw_card(&mut canvas, &card, 8, 8, 232, 88, &lookup, &theme);
    // Second row (y ~ 52..76) must contain pixels from IP and Nprocs in 2x2 grid.
    assert!(region_has_non_background(&canvas, 16, 52, 120, 76));
    assert!(region_has_non_background(&canvas, 124, 52, 230, 76));
}

#[test]
fn main_card_draws_bar_tracks_when_metric_unavailable() {
    use kurobe::config::pages::{CardKind, CardSpec, MainCard};
    use kurobe::render::widgets::draw_card;

    let card = CardSpec {
        h: 92,
        title: Some(TextSpec::Plain("GPU · nouveau".to_string())),
        kind: CardKind::Main(MainCard {
            big: Some(TextSpec::Plain("--%".to_string())),
            mid: None,
            right: Vec::new(),
            bars: vec![
                BarSpec {
                    label: Some("GPU".to_string()),
                    value: "gpu_load".to_string(),
                    min: 0.0,
                    max: MaxSpec::Fixed(100.0),
                    color: "heat".to_string(),
                },
                BarSpec {
                    label: Some("VRAM".to_string()),
                    value: "gpu_vram_pct".to_string(),
                    min: 0.0,
                    max: MaxSpec::Fixed(100.0),
                    color: "heat".to_string(),
                },
            ],
        }),
    };
    let theme = Theme::default();
    let lookup = |_: &str| MetricValue::Unavailable;
    let mut canvas = Canvas::new(260, 110, theme.colors.bg).unwrap();
    draw_card(&mut canvas, &card, 8, 8, 232, 92, &lookup, &theme);
    // Bar track area at bottom right must contain border colour pixels.
    let mut border_pixels = 0usize;
    for y in 74..94u32 {
        for x in 60..230u32 {
            if canvas.get(x, y) == Some(theme.colors.border) {
                border_pixels += 1;
            }
        }
    }
    assert!(border_pixels > 100);
}

#[test]
fn render_page_sized_800x480_fills_native_canvas() {
    use kurobe::render::pages::render_page_sized;

    let pages = builtin_pages();
    let overview = pages
        .pages
        .iter()
        .find(|page| page.id == "overview")
        .unwrap();
    let snapshot = mock_snapshot(0);
    let theme = Theme::default();
    let layout = LayoutConfig::default();
    let tint = AlertTinter::new().update(&snapshot, &AlertTint::default(), 10.0);
    let mut images = ImageCache::new();
    let canvas = render_page_sized(
        overview,
        &snapshot,
        &theme,
        &layout,
        &tint,
        &mut images,
        800,
        480,
    );
    assert_eq!(canvas.width(), 800);
    assert_eq!(canvas.height(), 480);
    assert!(region_has_non_background(&canvas, 14, 12, 320, 40));
    assert!(region_has_non_background(&canvas, 50, 140, 340, 420));
    // Cards must extend past x=740 across the full native width.
    assert!(region_has_non_background(&canvas, 740, 24, 790, 456));
}
