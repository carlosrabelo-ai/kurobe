use std::f64::consts::{FRAC_PI_2, PI};

use crate::config::pages::{
    BarSpec, CardKind, CardSpec, ListCard, ListSource, MainCard, Marker, MaxSpec, RingSpec,
    RowTemplate, SparkCard, StatsCard, TextSpec,
};
use crate::gfx::canvas::{Canvas, Rgba};
use crate::render::format::{ResolvedText, format_template, resolve_text, resolve_text_color};
use crate::render::icons::{draw_arrow, draw_dash, draw_square};
use crate::render::pages::{
    CENTER_BIG_Y_OFFSET, CENTER_LABEL_Y_OFFSET, CENTER_LINE1_Y_OFFSET, CENTER_LINE2_Y_OFFSET,
    DEFAULT_BIG_PX, LEGEND_LINE_H, LEGEND_X, LEGEND_Y, RING_CX, RING_CY, RING_RADIUS,
};
use crate::render::palette::{arc_color, bar_color, clamp01, segment_color, spectrum_color};
use crate::render::text::{
    TextAlign, compact_label, draw_text, text_height, text_width, truncate_to_width,
};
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

fn metric_number_ref(value: &MetricValue) -> Option<f64> {
    match value {
        MetricValue::Float(number) => Some(*number),
        MetricValue::Int(number) => Some(*number as f64),
        _ => None,
    }
}

fn numeric_history(value: MetricValue) -> Vec<f64> {
    match value {
        MetricValue::List(items) => items.iter().filter_map(metric_number_ref).collect(),
        _ => Vec::new(),
    }
}

pub fn draw_ring(
    canvas: &mut Canvas,
    ring: &RingSpec,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) {
    for (index, item) in ring.legend.iter().take(4).enumerate() {
        let y = LEGEND_Y + index as u32 * LEGEND_LINE_H;
        let resolved = resolve_text(&item.text, lookup, theme);
        match item.icon {
            crate::config::pages::LegendIcon::Square => {
                draw_square(canvas, LEGEND_X, y, 8, resolved.color);
            }
            crate::config::pages::LegendIcon::Dash => {
                draw_dash(canvas, LEGEND_X, y + 3, 8, 2, resolved.color);
            }
        }
        draw_text(
            canvas,
            LEGEND_X + 14,
            y,
            &resolved.text,
            1,
            resolved.color,
            TextAlign::Left,
        );
    }

    if let Some(key) = &ring.segments
        && let MetricValue::List(entries) = lookup(key)
    {
        let count = entries.len().min(64);
        if count > 0 {
            let tau = 2.0 * PI;
            for (index, entry) in entries.iter().take(count).enumerate() {
                let Some(value) = metric_number_ref(entry) else {
                    continue;
                };
                let angle = -FRAC_PI_2 + index as f64 * tau / count as f64;
                let center_x = f64::from(RING_CX) + f64::from(RING_RADIUS) * angle.cos();
                let center_y = f64::from(RING_CY) + f64::from(RING_RADIUS) * angle.sin();
                let color = segment_color(
                    value,
                    ring.seg_max,
                    ring.seg_color.as_deref(),
                    ring.seg_warn,
                    ring.seg_crit,
                    theme,
                );
                let x = center_x.round() as i32 - 4;
                let y = center_y.round() as i32 - 4;
                if x >= 0 && y >= 0 {
                    draw_square(canvas, x as u32, y as u32, 8, color);
                }
            }
        }
    }

    let track_color = Rgba::rgba(
        theme.colors.border.r,
        theme.colors.border.g,
        theme.colors.border.b,
        140,
    );
    let mut inner_arc_radius: Option<f64> = None;
    for arc in &ring.arcs {
        let radius = f64::from(arc.radius);
        let width = f64::from(arc.width);
        let inner = radius - width / 2.0;
        let outer = radius + width / 2.0;
        inner_arc_radius = Some(inner_arc_radius.map_or(inner, |cur| cur.min(inner)));
        let center_x = f64::from(RING_CX);
        let center_y = f64::from(RING_CY);
        let min_x = (center_x - outer - 1.0).floor().max(0.0) as u32;
        let max_x = (center_x + outer + 1.0)
            .ceil()
            .min(f64::from(canvas.width())) as u32;
        let min_y = (center_y - outer - 1.0).floor().max(0.0) as u32;
        let max_y = (center_y + outer + 1.0)
            .ceil()
            .min(f64::from(canvas.height())) as u32;

        let value_opt = metric_number(lookup(&arc.value));
        let max = match &arc.max {
            MaxSpec::Fixed(max) => *max,
            MaxSpec::Key(key) => metric_number(lookup(key)).unwrap_or(100.0),
        };
        let min = arc.min;
        let (sweep, color_opt) = match value_opt {
            Some(value) if max > min => {
                let level = clamp01((value - min) / (max - min));
                (
                    level * 2.0 * PI,
                    if level > 0.0 {
                        Some(arc_color(value, min, max, &arc.color, theme))
                    } else {
                        None
                    },
                )
            }
            _ => (0.0, None),
        };

        for py in min_y..max_y {
            for px in min_x..max_x {
                let dx = f64::from(px) + 0.5 - center_x;
                let dy = f64::from(py) + 0.5 - center_y;
                let distance = (dx * dx + dy * dy).sqrt();
                if distance < inner || distance >= outer {
                    continue;
                }
                canvas.blend_pixel(px, py, track_color);
                if let Some(color) = color_opt {
                    let mut theta = dx.atan2(-dy);
                    if theta < 0.0 {
                        theta += 2.0 * PI;
                    }
                    if theta <= sweep {
                        canvas.put_pixel(px, py, color);
                    }
                }
            }
        }
    }

    if let Some(center) = &ring.center {
        let label_offset = if inner_arc_radius.is_some() {
            -42
        } else {
            CENTER_LABEL_Y_OFFSET
        };
        let label_max_w = inner_arc_radius
            .map(|r| {
                let dy = (label_offset as f64).abs();
                if r > dy {
                    ((2.0 * (r * r - dy * dy).sqrt()) - 6.0).max(40.0) as u32
                } else {
                    96
                }
            })
            .unwrap_or(164);
        let line_max_w = inner_arc_radius
            .map(|r| ((r * 1.6) as u32).max(60))
            .unwrap_or(164);

        let draw_centered_fit = |canvas: &mut Canvas,
                                 spec: &Option<TextSpec>,
                                 offset: i32,
                                 scale: u32,
                                 max_w: Option<u32>,
                                 compact: bool| {
            let Some(spec) = spec else {
                return;
            };
            let y = RING_CY as i32 + offset;
            if y < 0 {
                return;
            }
            let resolved = resolve_text(spec, lookup, theme);
            let text = match max_w {
                Some(limit) if compact => compact_label(&resolved.text, scale, limit),
                Some(limit) => truncate_to_width(&resolved.text, scale, limit),
                None => resolved.text,
            };
            draw_text(
                canvas,
                RING_CX,
                y as u32,
                &text,
                scale,
                resolved.color,
                TextAlign::Center,
            );
        };
        draw_centered_fit(
            canvas,
            &center.label,
            label_offset,
            1,
            Some(label_max_w),
            true,
        );
        let big_scale = (center.big_px.unwrap_or(DEFAULT_BIG_PX) / 7).clamp(1, 8);
        draw_centered_fit(canvas, &center.big, CENTER_BIG_Y_OFFSET, big_scale, None, false);
        draw_centered_fit(
            canvas,
            &center.line1,
            CENTER_LINE1_Y_OFFSET,
            1,
            Some(line_max_w),
            false,
        );
        draw_centered_fit(
            canvas,
            &center.line2,
            CENTER_LINE2_Y_OFFSET,
            1,
            Some(line_max_w),
            false,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_main_card(
    canvas: &mut Canvas,
    main: &MainCard,
    left: u32,
    top: u32,
    width: u32,
    right: u32,
    bottom: u32,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) {
    let big_resolved = main
        .big
        .as_ref()
        .map(|spec| resolve_text(spec, lookup, theme));
    if let Some(resolved) = &big_resolved {
        draw_text(
            canvas,
            left,
            top + 14,
            &resolved.text,
            3,
            resolved.color,
            TextAlign::Left,
        );
    }
    if let Some(mid_spec) = &main.mid {
        let resolved = resolve_text(mid_spec, lookup, theme);
        let big_width = big_resolved
            .as_ref()
            .map(|big| text_width(&big.text, 3))
            .unwrap_or(0);
        let mid_x = left + big_width + 6;
        let mid_y = (top + 14 + text_height(3)).saturating_sub(7);
        draw_text(
            canvas,
            mid_x,
            mid_y,
            &resolved.text,
            1,
            resolved.color,
            TextAlign::Left,
        );
    }
    for (index, spec) in main.right.iter().take(2).enumerate() {
        let resolved = resolve_text(spec, lookup, theme);
        draw_text(
            canvas,
            right,
            top + 12 + index as u32 * 11,
            &resolved.text,
            1,
            resolved.color,
            TextAlign::Right,
        );
    }
    let bar_specs: Vec<&BarSpec> = main.bars.iter().take(2).collect();
    if !bar_specs.is_empty() {
        let count = bar_specs.len() as u32;
        let total_height = count * 8 + (count - 1) * 4;
        let start_y = bottom.saturating_sub(total_height);
        for (index, spec) in bar_specs.iter().enumerate() {
            let resolved = resolve_bar(spec, lookup, theme);
            let bar_y = start_y + index as u32 * 12;
            let label_text = resolved
                .as_ref()
                .and_then(|bar| bar.label.clone())
                .or_else(|| {
                    spec.label
                        .as_ref()
                        .map(|template| format_template(template, lookup))
                });
            let (track_x, track_w) = if let Some(label) = &label_text {
                let label_fit = truncate_to_width(label, 1, 40);
                draw_text(
                    canvas,
                    left,
                    bar_y,
                    &label_fit,
                    1,
                    theme.colors.dim,
                    TextAlign::Left,
                );
                (left + 44, width.saturating_sub(44))
            } else {
                (left, width)
            };
            canvas.fill_rect(track_x, bar_y, track_w, 8, theme.colors.border);
            if let Some(bar) = resolved {
                let fill_width = (bar.fraction * f64::from(track_w))
                    .round()
                    .clamp(0.0, f64::from(track_w)) as u32;
                canvas.fill_rect(track_x, bar_y, fill_width, 8, bar.color);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stats_card(
    canvas: &mut Canvas,
    stats: &StatsCard,
    title_present: bool,
    left: u32,
    top: u32,
    width: u32,
    right: u32,
    bottom: u32,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) {
    let count = stats.items.len();
    if count > 0 {
        let items_top = if title_present { top + 14 } else { top };
        let footer_reserve = if stats.footer.is_some() { 12 } else { 0 };
        let avail_h = bottom.saturating_sub(items_top + footer_reserve);
        let single_col_w = width / count as u32;
        let single_row_overflow = stats.items.iter().any(|item| {
            let resolved = resolve_text(&item.text, lookup, theme);
            text_width(&resolved.text, 1) > single_col_w.saturating_sub(4)
        });
        let use_two_by_two = (count == 4 && avail_h >= 36)
            || (count > 1 && avail_h >= 36 && single_row_overflow);
        if use_two_by_two {
            let cols = 2u32;
            let col_w = width / cols;
            let num_rows = (count as u32).div_ceil(cols);
            let row_h = avail_h / num_rows.max(1);
            for (index, item) in stats.items.iter().enumerate() {
                let col = (index as u32) % cols;
                let row = (index as u32) / cols;
                let x = left + col * col_w;
                let ry = items_top + row * row_h;
                let label_fit = truncate_to_width(&item.label, 1, col_w.saturating_sub(4));
                draw_text(canvas, x, ry, &label_fit, 1, theme.colors.dim, TextAlign::Left);
                let resolved = resolve_text(&item.text, lookup, theme);
                let max_val_w = col_w.saturating_sub(6);
                let (scale, value_text) = if row_h >= 24 && text_width(&resolved.text, 2) <= max_val_w
                {
                    (2, resolved.text)
                } else {
                    (1, truncate_to_width(&resolved.text, 1, col_w.saturating_sub(4)))
                };
                draw_text(
                    canvas,
                    x,
                    ry + 9,
                    &value_text,
                    scale,
                    resolved.color,
                    TextAlign::Left,
                );
            }
        } else {
            let column_w = single_col_w;
            for (index, item) in stats.items.iter().enumerate() {
                let x = left + index as u32 * column_w;
                let max_w = column_w.saturating_sub(4);
                let label_fit = truncate_to_width(&item.label, 1, max_w);
                draw_text(
                    canvas,
                    x,
                    items_top,
                    &label_fit,
                    1,
                    theme.colors.dim,
                    TextAlign::Left,
                );
                let resolved = resolve_text(&item.text, lookup, theme);
                let (scale, value_text) = if text_width(&resolved.text, 2) <= max_w {
                    (2, resolved.text)
                } else {
                    (1, truncate_to_width(&resolved.text, 1, max_w))
                };
                draw_text(
                    canvas,
                    x,
                    items_top + 9,
                    &value_text,
                    scale,
                    resolved.color,
                    TextAlign::Left,
                );
            }
        }
    }
    if let Some(footer) = &stats.footer {
        let footer_y = bottom.saturating_sub(7);
        if let Some(side) = &footer.left {
            let resolved = resolve_text(&side.text, lookup, theme);
            let mut x = left;
            if let Some(marker) = side.marker {
                draw_arrow(
                    canvas,
                    x,
                    footer_y,
                    7,
                    marker == Marker::Down,
                    resolved.color,
                );
                x += 9;
            }
            draw_text(
                canvas,
                x,
                footer_y,
                &resolved.text,
                1,
                resolved.color,
                TextAlign::Left,
            );
        }
        if let Some(side) = &footer.right {
            let resolved = resolve_text(&side.text, lookup, theme);
            let marker_space = if side.marker.is_some() { 9 } else { 0 };
            let group_width = text_width(&resolved.text, 1) + marker_space;
            let mut x = right.saturating_sub(group_width);
            if let Some(marker) = side.marker {
                draw_arrow(
                    canvas,
                    x,
                    footer_y,
                    7,
                    marker == Marker::Down,
                    resolved.color,
                );
                x += 9;
            }
            draw_text(
                canvas,
                x,
                footer_y,
                &resolved.text,
                1,
                resolved.color,
                TextAlign::Left,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_list_card(
    canvas: &mut Canvas,
    list: &ListCard,
    title_present: bool,
    left: u32,
    top: u32,
    width: u32,
    right: u32,
    height: u32,
    bottom: u32,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) {
    let title_h = if title_present { 14 } else { 0 };
    let row_h = list.row_h.max(1);
    let max_rows = height.saturating_sub(title_h) / row_h;
    let rows = resolve_list_rows(list, lookup, theme);
    for (index, row) in rows.iter().take(max_rows as usize).enumerate() {
        let row_y = top + title_h + index as u32 * row_h;
        if row_y >= bottom {
            break;
        }
        let value_w = row
            .text
            .as_ref()
            .map(|text| text_width(&text.text, 1) + 6)
            .unwrap_or(0);
        if let Some(label) = &row.label {
            let max_label_w = width.saturating_sub(value_w);
            let label_fit = truncate_to_width(&label.text, 1, max_label_w);
            draw_text(
                canvas,
                left,
                row_y,
                &label_fit,
                1,
                label.color,
                TextAlign::Left,
            );
        }
        if let Some(text) = &row.text {
            draw_text(
                canvas,
                right,
                row_y,
                &text.text,
                1,
                text.color,
                TextAlign::Right,
            );
        }
        if let Some(bar) = &row.bar {
            let bar_y = row_y + row_h.saturating_sub(4);
            canvas.fill_rect(left, bar_y, width, 4, theme.colors.border);
            let fill_width = (bar.fraction * f64::from(width))
                .round()
                .clamp(0.0, f64::from(width)) as u32;
            canvas.fill_rect(left, bar_y, fill_width, 4, bar.color);
        }
    }
}

fn draw_line(
    canvas: &mut Canvas,
    start: (i32, i32),
    end: (i32, i32),
    color: Rgba,
    bounds: (u32, u32, u32, u32),
) {
    let (mut x0, mut y0) = start;
    let (x1, y1) = end;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        if x0 >= bounds.0 as i32
            && x0 < (bounds.0 + bounds.2) as i32
            && y0 >= bounds.1 as i32
            && y0 < (bounds.1 + bounds.3) as i32
        {
            canvas.put_pixel(x0 as u32, y0 as u32, color);
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x0 += sx;
        }
        if doubled <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_spark_card(
    canvas: &mut Canvas,
    spark: &SparkCard,
    left: u32,
    top: u32,
    width: u32,
    right: u32,
    bottom: u32,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) {
    if let Some(big) = &spark.big {
        let resolved = resolve_text(big, lookup, theme);
        draw_text(
            canvas,
            left,
            top + 14,
            &resolved.text,
            2,
            resolved.color,
            TextAlign::Left,
        );
    }
    for (index, spec) in spark.right.iter().take(2).enumerate() {
        let resolved = resolve_text(spec, lookup, theme);
        draw_text(
            canvas,
            right,
            top + index as u32 * 11,
            &resolved.text,
            1,
            resolved.color,
            TextAlign::Right,
        );
    }
    let history = numeric_history(lookup(&spark.history));
    if history.is_empty() {
        return;
    }
    let plot_y = top + 30;
    let plot_h = bottom.saturating_sub(plot_y);
    if width == 0 || plot_h == 0 {
        return;
    }
    let floor = spark.floor.unwrap_or(0.0);
    let points = spark_points(&history, width, plot_h, floor);
    let max_value = history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let max_value = if max_value <= floor {
        floor + 1.0
    } else {
        max_value
    };
    let color = if spark.color == "heat" || spark.color == "spectrum" {
        let last = *history.last().unwrap_or(&floor);
        spectrum_color(clamp01((last - floor) / (max_value - floor)), theme)
    } else {
        theme.colors.get(&spark.color).unwrap_or(theme.colors.white)
    };
    let offset = (left as i32, plot_y as i32);
    let bounds = (left, plot_y, width, plot_h);
    if points.len() == 1 {
        let point = (offset.0 + points[0].0, offset.1 + points[0].1);
        draw_line(canvas, point, point, color, bounds);
    } else {
        for pair in points.windows(2) {
            let start = (offset.0 + pair[0].0, offset.1 + pair[0].1);
            let end = (offset.0 + pair[1].0, offset.1 + pair[1].1);
            draw_line(canvas, start, end, color, bounds);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_card(
    canvas: &mut Canvas,
    card: &CardSpec,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    lookup: &dyn Fn(&str) -> MetricValue,
    theme: &Theme,
) {
    canvas.fill_rect(x, y, w, h, theme.colors.panel);
    if w > 0 && h > 0 {
        canvas.fill_rect(x, y, w, 1, theme.colors.border);
        canvas.fill_rect(x, y + h - 1, w, 1, theme.colors.border);
        canvas.fill_rect(x, y, 1, h, theme.colors.border);
        canvas.fill_rect(x + w - 1, y, 1, h, theme.colors.border);
    }
    let left = x + 8;
    let top = y + 6;
    let width = w.saturating_sub(16);
    let height = h.saturating_sub(12);
    let right = left + width;
    let bottom = top + height;
    if let Some(title) = &card.title {
        let resolved = resolve_text(title, lookup, theme);
        let title_fit = truncate_to_width(&resolved.text, 1, width);
        draw_text(
            canvas,
            left,
            top,
            &title_fit,
            1,
            resolved.color,
            TextAlign::Left,
        );
    }
    let title_present = card.title.is_some();
    match &card.kind {
        CardKind::Main(main) => {
            draw_main_card(canvas, main, left, top, width, right, bottom, lookup, theme);
        }
        CardKind::Stats(stats) => {
            draw_stats_card(
                canvas,
                stats,
                title_present,
                left,
                top,
                width,
                right,
                bottom,
                lookup,
                theme,
            );
        }
        CardKind::List(list) => {
            draw_list_card(
                canvas,
                list,
                title_present,
                left,
                top,
                width,
                right,
                height,
                bottom,
                lookup,
                theme,
            );
        }
        CardKind::Spark(spark) => {
            draw_spark_card(
                canvas, spark, left, top, width, right, bottom, lookup, theme,
            );
        }
    }
}
