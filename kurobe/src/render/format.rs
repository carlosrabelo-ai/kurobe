use crate::config::pages::{FormatToken, TextSpec, parse_format};
use crate::gfx::canvas::Rgba;
use crate::render::palette::scale_color;
use crate::render::theme::Theme;
use crate::sensors::MetricValue;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedText {
    pub text: String,
    pub color: Rgba,
}

pub fn format_metric(value: &MetricValue, decimals: Option<u8>) -> String {
    match value {
        MetricValue::Unavailable => "--".to_string(),
        MetricValue::Str(text) => text.clone(),
        MetricValue::Int(number) => match decimals {
            Some(decimals) => format!("{:.*}", usize::from(decimals), *number as f64),
            None => number.to_string(),
        },
        MetricValue::Float(number) => match decimals {
            Some(decimals) => format!("{:.*}", usize::from(decimals), number),
            None => {
                if number.fract() == 0.0 {
                    format!("{number:.0}")
                } else {
                    let mut text = format!("{number:.2}");
                    while text.ends_with('0') {
                        text.pop();
                    }
                    if text.ends_with('.') {
                        text.pop();
                    }
                    text
                }
            }
        },
        MetricValue::List(_) | MetricValue::Object(_) => "--".to_string(),
    }
}

pub fn format_template(template: &str, lookup: &dyn Fn(&str) -> MetricValue) -> String {
    let mut text = String::new();
    for token in parse_format(template) {
        match token {
            FormatToken::Literal(literal) => text.push_str(&literal),
            FormatToken::Placeholder { key, decimals } => {
                let value = lookup(&key);
                text.push_str(&format_metric(&value, decimals));
            }
        }
    }
    text
}

pub fn resolve_text_color(
    key: Option<&str>,
    value: Option<f64>,
    warn: Option<f64>,
    crit: Option<f64>,
    explicit: Option<&str>,
    theme: &Theme,
) -> Rgba {
    if let (Some(key), Some(value)) = (key, value)
        && (key.contains("temp")
            || key.ends_with("_pct")
            || key.ends_with("_load")
            || key == "cpu"
            || key == "mem")
    {
        return scale_color(theme.scale, value, theme);
    }
    if let (Some(value), Some(crit)) = (value, crit)
        && value >= crit
    {
        return theme.colors.magenta;
    }
    if let (Some(value), Some(warn)) = (value, warn)
        && value >= warn
    {
        return theme.colors.orange;
    }
    if let Some(name) = explicit {
        return theme.colors.get(name).unwrap_or(theme.colors.white);
    }
    theme.colors.white
}

pub fn resolve_text(
    spec: &TextSpec,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) -> ResolvedText {
    match spec {
        TextSpec::Plain(text) => ResolvedText {
            text: format_template(text, lookup),
            color: theme.colors.white,
        },
        TextSpec::Fancy {
            text,
            value,
            color,
            warn,
            crit,
        } => {
            let formatted = format_template(text, lookup);
            let value_key = value.as_deref();
            let numeric = value_key.and_then(|key| match lookup(key) {
                MetricValue::Float(number) => Some(number),
                MetricValue::Int(number) => Some(number as f64),
                _ => None,
            });
            let resolved_color =
                resolve_text_color(value_key, numeric, *warn, *crit, color.as_deref(), theme);
            ResolvedText {
                text: formatted,
                color: resolved_color,
            }
        }
    }
}
