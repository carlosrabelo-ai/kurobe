use crate::gfx::canvas::Rgba;
use crate::render::theme::Theme;

pub fn parse_color(text: &str) -> Result<Rgba, String> {
    let bytes = text.as_bytes();
    if bytes.len() != 7
        || bytes[0] != b'#'
        || !bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(format!("invalid color: {text} (expected #RRGGBB)"));
    }
    let red = u8::from_str_radix(&text[1..3], 16)
        .map_err(|_| format!("invalid color: {text} (expected #RRGGBB)"))?;
    let green = u8::from_str_radix(&text[3..5], 16)
        .map_err(|_| format!("invalid color: {text} (expected #RRGGBB)"))?;
    let blue = u8::from_str_radix(&text[5..7], 16)
        .map_err(|_| format!("invalid color: {text} (expected #RRGGBB)"))?;
    Ok(Rgba::rgb(red, green, blue))
}

pub fn lerp_color(a: Rgba, b: Rgba, t: f64) -> Rgba {
    let channel = |start: u8, end: u8| -> u8 {
        (f64::from(start) + (f64::from(end) - f64::from(start)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgba::rgb(channel(a.r, b.r), channel(a.g, b.g), channel(a.b, b.b))
}

pub fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

pub fn scale_color(scale: [f64; 3], value: f64, theme: &Theme) -> Rgba {
    if value < scale[0] {
        return theme.colors.white;
    }
    if value <= scale[1] {
        return theme.colors.green;
    }
    if value >= scale[2] {
        return theme.colors.red;
    }
    let t = (value - scale[1]) / (scale[2] - scale[1]);
    if t < 1.0 / 3.0 {
        lerp_color(theme.colors.green, theme.colors.yellow, t * 3.0)
    } else if t < 2.0 / 3.0 {
        lerp_color(
            theme.colors.yellow,
            theme.colors.orange,
            (t - 1.0 / 3.0) * 3.0,
        )
    } else {
        lerp_color(theme.colors.orange, theme.colors.red, (t - 2.0 / 3.0) * 3.0)
    }
}

pub fn spectrum_color(t: f64, theme: &Theme) -> Rgba {
    let t = clamp01(t);
    if t <= 0.25 {
        lerp_color(theme.colors.cyan, theme.colors.green, t * 4.0)
    } else if t <= 0.5 {
        lerp_color(theme.colors.green, theme.colors.yellow, (t - 0.25) * 4.0)
    } else if t <= 0.75 {
        lerp_color(theme.colors.yellow, theme.colors.orange, (t - 0.5) * 4.0)
    } else {
        lerp_color(theme.colors.orange, theme.colors.red, (t - 0.75) * 4.0)
    }
}

pub fn heat_color(value: f64, min: f64, max: f64, theme: &Theme) -> Rgba {
    let t = if max > min {
        clamp01((value - min) / (max - min))
    } else {
        0.0
    };
    spectrum_color(t, theme)
}

pub fn bar_color(value: f64, min: f64, max: f64, color: &str, theme: &Theme) -> Rgba {
    match color {
        "heat" => scale_color(theme.scale, value, theme),
        "spectrum" => heat_color(value, min, max, theme),
        other => theme.colors.get(other).unwrap_or(theme.colors.white),
    }
}

pub fn arc_color(value: f64, min: f64, max: f64, color: &str, theme: &Theme) -> Rgba {
    match color {
        "heat" | "spectrum" => heat_color(value, min, max, theme),
        other => theme.colors.get(other).unwrap_or(theme.colors.white),
    }
}

pub fn segment_color(
    value: f64,
    seg_max: f64,
    seg_color: Option<&str>,
    seg_warn: Option<f64>,
    seg_crit: Option<f64>,
    theme: &Theme,
) -> Rgba {
    let base = seg_color.unwrap_or("cyan");
    if base == "heat" || base == "spectrum" {
        let t = if seg_max > 0.0 {
            clamp01(value / seg_max)
        } else {
            0.0
        };
        return spectrum_color(t, theme);
    }
    if let Some(crit) = seg_crit
        && value >= crit
    {
        return theme.colors.red;
    }
    if let Some(warn) = seg_warn
        && value >= warn
    {
        return theme.colors.orange;
    }
    theme.colors.get(base).unwrap_or(theme.colors.white)
}
