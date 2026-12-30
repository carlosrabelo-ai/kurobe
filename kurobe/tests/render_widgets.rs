use kurobe::render::palette::{
    arc_color, bar_color, clamp01, heat_color, lerp_color, parse_color, scale_color, segment_color,
    spectrum_color,
};
use kurobe::render::theme::Theme;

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
