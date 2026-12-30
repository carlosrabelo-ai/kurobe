use crate::config::pages::{BarSpec, ListCard, ListSource, MaxSpec, RowTemplate, TextSpec};
use crate::gfx::canvas::Rgba;
use crate::render::format::{ResolvedText, format_template, resolve_text, resolve_text_color};
use crate::render::palette::{bar_color, clamp01};
use crate::render::theme::Theme;
use crate::sensors::MetricValue;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBar {
    pub label: Option<String>,
    pub fraction: f64,
    pub color: Rgba,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRow {
    pub label: Option<ResolvedText>,
    pub text: Option<ResolvedText>,
    pub bar: Option<ResolvedBar>,
}

fn metric_number(value: MetricValue) -> Option<f64> {
    match value {
        MetricValue::Float(number) => Some(number),
        MetricValue::Int(number) => Some(number as f64),
        _ => None,
    }
}

pub fn resolve_bar(
    spec: &BarSpec,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) -> Option<ResolvedBar> {
    let value = metric_number(lookup(&spec.value))?;
    let max = match spec.max {
        MaxSpec::Fixed(max) => max,
        MaxSpec::Key(ref key) => metric_number(lookup(key)).unwrap_or(100.0),
    };
    let min = spec.min;
    let fraction = if max > min {
        clamp01((value - min) / (max - min))
    } else {
        0.0
    };
    let color = bar_color(value, min, max, &spec.color, theme);
    let label = spec
        .label
        .as_ref()
        .map(|template| format_template(template, lookup));
    Some(ResolvedBar {
        label,
        fraction,
        color,
    })
}

fn resolve_row(
    template: &RowTemplate,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) -> ResolvedRow {
    let resolve_field = |spec: &TextSpec| -> ResolvedText {
        match spec {
            TextSpec::Plain(_) => {
                let resolved = resolve_text(spec, lookup, theme);
                if let Some(key) = template.value.as_deref() {
                    let numeric = metric_number(lookup(key));
                    let color = resolve_text_color(Some(key), numeric, None, None, None, theme);
                    ResolvedText {
                        text: resolved.text,
                        color,
                    }
                } else {
                    resolved
                }
            }
            TextSpec::Fancy { .. } => resolve_text(spec, lookup, theme),
        }
    };
    let label = template.label.as_ref().map(&resolve_field);
    let text = template.text.as_ref().map(&resolve_field);
    let bar = template
        .bar
        .as_ref()
        .and_then(|spec| resolve_bar(spec, lookup, theme));
    ResolvedRow { label, text, bar }
}

pub fn resolve_list_rows(
    card: &ListCard,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) -> Vec<ResolvedRow> {
    match &card.source {
        ListSource::Rows(templates) => templates
            .iter()
            .take(8)
            .map(|template| resolve_row(template, lookup, theme))
            .collect(),
        ListSource::From { key, slice, row } => {
            let MetricValue::List(objects) = lookup(key) else {
                return Vec::new();
            };
            let length = objects.len();
            let start = slice.map_or(0, |(from, _)| from.min(length));
            let end = slice.map_or(length, |(_, to)| to.min(length));
            if start >= end {
                return Vec::new();
            }
            let mut rows = Vec::new();
            for object in &objects[start..end] {
                let MetricValue::Object(fields) = object else {
                    continue;
                };
                let combined = |query: &str| -> MetricValue {
                    if let Some((_, value)) = fields.iter().find(|(name, _)| name == query) {
                        value.clone()
                    } else {
                        lookup(query)
                    }
                };
                rows.push(resolve_row(row, &combined, theme));
            }
            rows
        }
    }
}

fn y_for(value: f64, min: f64, max: f64, height: u32) -> i32 {
    let range = (height.max(1) - 1) as f64;
    let clamped = value.clamp(min, max);
    let ratio = (clamped - min) / (max - min);
    let offset = (ratio * range).round() as i32;
    (height.max(1) as i32 - 1 - offset).clamp(0, height.max(1) as i32 - 1)
}

pub fn spark_points(history: &[f64], width: u32, height: u32, floor: f64) -> Vec<(i32, i32)> {
    if history.is_empty() {
        return Vec::new();
    }
    let width = width.max(1);
    let height = height.max(1);
    let min = floor;
    let max = history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let max = if max <= min { min + 1.0 } else { max };
    if history.len() == 1 {
        let x = width.saturating_sub(1) as i32;
        return vec![(x, y_for(history[0], min, max, height))];
    }
    let last = history.len() - 1;
    let mut points = Vec::with_capacity(history.len());
    for (index, &value) in history.iter().enumerate() {
        let x = (index * (width as usize - 1) / last) as i32;
        points.push((x, y_for(value, min, max, height)));
    }
    points
}
