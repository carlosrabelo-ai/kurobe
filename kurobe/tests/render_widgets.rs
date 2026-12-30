use kurobe::config::pages::TextSpec;
use kurobe::gfx::canvas::{Canvas, Rgba};
use kurobe::render::format::{
    ResolvedText, format_metric, format_template, resolve_text, resolve_text_color,
};
use kurobe::render::palette::{
    arc_color, bar_color, clamp01, heat_color, lerp_color, parse_color, scale_color, segment_color,
    spectrum_color,
};
use kurobe::render::text::{TextAlign, draw_text, glyph_rows, text_height, text_width};
use kurobe::render::theme::Theme;
use kurobe::sensors::MetricValue;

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
