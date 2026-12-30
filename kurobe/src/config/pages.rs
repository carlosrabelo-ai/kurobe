use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde_yaml::{Mapping, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum TextSpec {
    Plain(String),
    Fancy {
        text: String,
        value: Option<String>,
        color: Option<String>,
        warn: Option<f64>,
        crit: Option<f64>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum FormatToken {
    Literal(String),
    Placeholder { key: String, decimals: Option<u8> },
}

fn valid_key(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn parse_placeholder(content: &str) -> Option<(String, Option<u8>)> {
    let (key, suffix) = match content.find(':') {
        Some(index) => (&content[..index], Some(&content[index + 1..])),
        None => (content, None),
    };
    if !valid_key(key) {
        return None;
    }
    let decimals = match suffix {
        None => None,
        Some(suffix) => {
            let bytes = suffix.as_bytes();
            let valid = (bytes.len() == 2 && bytes[0] == b'.' && bytes[1].is_ascii_digit())
                || (bytes.len() == 3
                    && bytes[0] == b'.'
                    && bytes[1].is_ascii_digit()
                    && bytes[2] == b'f');
            if valid {
                Some(bytes[1] - b'0')
            } else {
                return None;
            }
        }
    };
    Some((key.to_string(), decimals))
}

pub fn parse_format(template: &str) -> Vec<FormatToken> {
    let mut tokens = Vec::new();
    let mut literal = String::new();
    let bytes = template.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => {
                if index + 1 < bytes.len() && bytes[index + 1] == b'{' {
                    literal.push('{');
                    index += 2;
                    continue;
                }
                let Some(close_offset) = template[index + 1..].find('}') else {
                    literal.push_str(&template[index..]);
                    break;
                };
                let close = index + 1 + close_offset;
                let content = &template[index + 1..close];
                if let Some((key, decimals)) = parse_placeholder(content) {
                    if !literal.is_empty() {
                        tokens.push(FormatToken::Literal(std::mem::take(&mut literal)));
                    }
                    tokens.push(FormatToken::Placeholder { key, decimals });
                    index = close + 1;
                } else {
                    literal.push_str(&template[index..=close]);
                    index = close + 1;
                }
            }
            b'}' => {
                if index + 1 < bytes.len() && bytes[index + 1] == b'}' {
                    literal.push('}');
                    index += 2;
                } else {
                    literal.push('}');
                    index += 1;
                }
            }
            _ => {
                let character = template[index..].chars().next().unwrap_or(' ');
                literal.push(character);
                index += character.len_utf8();
            }
        }
    }
    if !literal.is_empty() {
        tokens.push(FormatToken::Literal(literal));
    }
    tokens
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pages {
    pub pages: Vec<Page>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub logos: Option<Vec<String>>,
    pub ring: Option<RingSpec>,
    pub cards: Vec<CardSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RingSpec {
    pub segments: Option<String>,
    pub seg_max: f64,
    pub seg_color: Option<String>,
    pub seg_warn: Option<f64>,
    pub seg_crit: Option<f64>,
    pub arcs: Vec<ArcSpec>,
    pub legend: Vec<LegendItem>,
    pub center: Option<CenterSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArcSpec {
    pub value: String,
    pub min: f64,
    pub max: MaxSpec,
    pub color: String,
    pub radius: u32,
    pub width: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaxSpec {
    Fixed(f64),
    Key(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegendItem {
    pub icon: LegendIcon,
    pub text: TextSpec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegendIcon {
    Square,
    Dash,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CenterSpec {
    pub label: Option<TextSpec>,
    pub big: Option<TextSpec>,
    pub big_px: Option<u32>,
    pub line1: Option<TextSpec>,
    pub line2: Option<TextSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardSpec {
    pub h: u32,
    pub title: Option<TextSpec>,
    pub kind: CardKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CardKind {
    Main(MainCard),
    Stats(StatsCard),
    List(ListCard),
    Spark(SparkCard),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MainCard {
    pub big: Option<TextSpec>,
    pub mid: Option<TextSpec>,
    pub right: Vec<TextSpec>,
    pub bars: Vec<BarSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BarSpec {
    pub label: Option<String>,
    pub value: String,
    pub min: f64,
    pub max: MaxSpec,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatsCard {
    pub items: Vec<StatsItem>,
    pub footer: Option<StatsFooter>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatsItem {
    pub label: String,
    pub text: TextSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatsFooter {
    pub left: Option<FooterSpec>,
    pub right: Option<FooterSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FooterSpec {
    pub text: TextSpec,
    pub marker: Option<Marker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListCard {
    pub row_h: u32,
    pub source: ListSource,
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum ListSource {
    Rows(Vec<RowTemplate>),
    From {
        key: String,
        slice: Option<(usize, usize)>,
        row: RowTemplate,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowTemplate {
    pub label: Option<TextSpec>,
    pub text: Option<TextSpec>,
    pub value: Option<String>,
    pub bar: Option<BarSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SparkCard {
    pub big: Option<TextSpec>,
    pub right: Vec<TextSpec>,
    pub history: String,
    pub color: String,
    pub floor: Option<f64>,
}

fn row_get<'a>(map: &'a Mapping, key: &str) -> Option<&'a Value> {
    map.iter().find_map(|(candidate, value)| {
        if candidate.as_str() == Some(key) {
            Some(value)
        } else {
            None
        }
    })
}

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

fn integer_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        _ => None,
    }
}

fn parse_text_spec(value: &Value) -> Result<TextSpec, String> {
    match value {
        Value::String(text) => Ok(TextSpec::Plain(text.clone())),
        Value::Mapping(map) => {
            let text = match row_get(map, "text") {
                Some(Value::String(text)) => text.clone(),
                _ => return Err("text spec requires a string text".to_string()),
            };
            let value_field = match row_get(map, "value") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.clone()),
                Some(_) => return Err("text spec value must be a string".to_string()),
            };
            let color = match row_get(map, "color") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.clone()),
                Some(_) => return Err("text spec color must be a string".to_string()),
            };
            let warn = match row_get(map, "warn") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    number_of(value)
                        .ok_or_else(|| "text spec warn must be a number".to_string())?,
                ),
            };
            let crit = match row_get(map, "crit") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    number_of(value)
                        .ok_or_else(|| "text spec crit must be a number".to_string())?,
                ),
            };
            Ok(TextSpec::Fancy {
                text,
                value: value_field,
                color,
                warn,
                crit,
            })
        }
        _ => Err("text spec must be a string or mapping".to_string()),
    }
}

fn optional_text(map: &Mapping, key: &str) -> Result<Option<TextSpec>, String> {
    match row_get(map, key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => parse_text_spec(value).map(Some),
    }
}

fn parse_max_spec(value: &Value) -> Result<MaxSpec, String> {
    match value {
        Value::Number(number) => number
            .as_f64()
            .map(MaxSpec::Fixed)
            .ok_or_else(|| "max must be a number or metric key".to_string()),
        Value::String(text) => Ok(MaxSpec::Key(text.clone())),
        _ => Err("max must be a number or metric key".to_string()),
    }
}

fn parse_number_opt(map: &Mapping, key: &str, default: f64, detail: &str) -> Result<f64, String> {
    match row_get(map, key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => number_of(value).ok_or_else(|| detail.to_string()),
    }
}

fn parse_bar_spec(value: &Value) -> Result<BarSpec, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "bar must be a mapping".to_string())?;
    let value_field = match row_get(map, "value") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err("bar value is required".to_string()),
    };
    let label = match row_get(map, "label") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("bar label must be a string".to_string()),
    };
    let min = parse_number_opt(map, "min", 0.0, "bar min must be a number")?;
    let max = match row_get(map, "max") {
        None | Some(Value::Null) => MaxSpec::Fixed(100.0),
        Some(value) => parse_max_spec(value)
            .map_err(|_| "bar max must be a number or metric key".to_string())?,
    };
    let color = match row_get(map, "color") {
        None | Some(Value::Null) => "heat".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err("bar color must be a string".to_string()),
    };
    Ok(BarSpec {
        label,
        value: value_field,
        min,
        max,
        color,
    })
}

fn parse_row_template(value: &Value) -> Result<RowTemplate, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "row must be a mapping".to_string())?;
    let label = optional_text(map, "label")?;
    let text = optional_text(map, "text")?;
    let value_field = match row_get(map, "value") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("row value must be a string".to_string()),
    };
    let bar = match row_get(map, "bar") {
        None | Some(Value::Null) => None,
        Some(value) => Some(parse_bar_spec(value)?),
    };
    if label.is_none() && text.is_none() && bar.is_none() {
        return Err("row must contain label, text, or bar".to_string());
    }
    Ok(RowTemplate {
        label,
        text,
        value: value_field,
        bar,
    })
}

fn parse_right(map: &Mapping) -> Result<Vec<TextSpec>, String> {
    match row_get(map, "right") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Sequence(sequence)) => {
            if sequence.len() > 2 {
                return Err("right must contain at most 2 entries".to_string());
            }
            sequence.iter().map(parse_text_spec).collect()
        }
        Some(_) => Err("right must be a list".to_string()),
    }
}

fn parse_arc(value: &Value) -> Result<ArcSpec, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "arc must be a mapping".to_string())?;
    let value_field = match row_get(map, "value") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err("arc value is required".to_string()),
    };
    let min = parse_number_opt(map, "min", 0.0, "arc min must be a number")?;
    let max = match row_get(map, "max") {
        None | Some(Value::Null) => MaxSpec::Fixed(100.0),
        Some(value) => parse_max_spec(value)
            .map_err(|_| "arc max must be a number or metric key".to_string())?,
    };
    let color = match row_get(map, "color") {
        None | Some(Value::Null) => "heat".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err("arc color must be a string".to_string()),
    };
    let radius = match row_get(map, "radius") {
        Some(value) => match integer_of(value) {
            Some(parsed) if (1..=200).contains(&parsed) => parsed as u32,
            _ => return Err("arc radius must be 1..=200".to_string()),
        },
        None => return Err("arc radius must be 1..=200".to_string()),
    };
    let width = match row_get(map, "width") {
        Some(value) => match integer_of(value) {
            Some(parsed) if parsed >= 1 && parsed <= i64::from(radius) => parsed as u32,
            _ => return Err("arc width must be 1..=radius".to_string()),
        },
        None => return Err("arc width must be 1..=radius".to_string()),
    };
    Ok(ArcSpec {
        value: value_field,
        min,
        max,
        color,
        radius,
        width,
    })
}

fn parse_legend_item(value: &Value) -> Result<LegendItem, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "legend item must be a mapping".to_string())?;
    let icon = match row_get(map, "icon") {
        Some(Value::String(text)) if text == "square" => LegendIcon::Square,
        Some(Value::String(text)) if text == "dash" => LegendIcon::Dash,
        _ => return Err("legend icon must be square or dash".to_string()),
    };
    let text = match row_get(map, "text") {
        Some(value) => parse_text_spec(value).map_err(|_| "legend text is required".to_string())?,
        None => return Err("legend text is required".to_string()),
    };
    Ok(LegendItem { icon, text })
}

fn parse_center(value: &Value) -> Result<CenterSpec, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "center must be a mapping".to_string())?;
    let label = optional_text(map, "label")?;
    let big = optional_text(map, "big")?;
    let line1 = optional_text(map, "line1")?;
    let line2 = optional_text(map, "line2")?;
    let big_px = match row_get(map, "big_px") {
        None | Some(Value::Null) => None,
        Some(value) => match integer_of(value) {
            Some(parsed) if (7..=70).contains(&parsed) => Some(parsed as u32),
            _ => return Err("center big_px must be 7..=70".to_string()),
        },
    };
    Ok(CenterSpec {
        label,
        big,
        big_px,
        line1,
        line2,
    })
}

fn parse_ring(value: &Value) -> Result<RingSpec, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "expected mapping".to_string())?;
    let segments = match row_get(map, "segments") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("segments must be a string".to_string()),
    };
    let seg_max = parse_number_opt(map, "seg_max", 100.0, "seg_max must be a number")?;
    let seg_color = match row_get(map, "seg_color") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("seg_color must be a string".to_string()),
    };
    let seg_warn = match row_get(map, "seg_warn") {
        None | Some(Value::Null) => None,
        Some(value) => {
            Some(number_of(value).ok_or_else(|| "seg_warn must be a number".to_string())?)
        }
    };
    let seg_crit = match row_get(map, "seg_crit") {
        None | Some(Value::Null) => None,
        Some(value) => {
            Some(number_of(value).ok_or_else(|| "seg_crit must be a number".to_string())?)
        }
    };
    let arcs = match row_get(map, "arcs") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(sequence)) => {
            let mut arcs = Vec::new();
            for item in sequence {
                arcs.push(parse_arc(item)?);
            }
            arcs
        }
        Some(_) => return Err("arcs must be a list".to_string()),
    };
    let legend = match row_get(map, "legend") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(sequence)) => {
            if !(1..=4).contains(&sequence.len()) {
                return Err("legend must contain 1..=4 items".to_string());
            }
            let mut legend = Vec::new();
            for item in sequence {
                legend.push(parse_legend_item(item)?);
            }
            legend
        }
        Some(_) => return Err("legend must contain 1..=4 items".to_string()),
    };
    let center = match row_get(map, "center") {
        None | Some(Value::Null) => None,
        Some(value) => Some(parse_center(value)?),
    };
    Ok(RingSpec {
        segments,
        seg_max,
        seg_color,
        seg_warn,
        seg_crit,
        arcs,
        legend,
        center,
    })
}

fn parse_footer_side(map: &Mapping, key: &str) -> Result<Option<FooterSpec>, String> {
    let Some(side) = row_get(map, key) else {
        return Ok(None);
    };
    if side.is_null() {
        return Ok(None);
    }
    let side_map = side
        .as_mapping()
        .ok_or_else(|| "footer side must be a mapping".to_string())?;
    let text_value =
        row_get(side_map, "text").ok_or_else(|| "footer text is required".to_string())?;
    let text = parse_text_spec(text_value)?;
    let marker = match row_get(side_map, "marker") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if value == "down" => Some(Marker::Down),
        Some(Value::String(value)) if value == "up" => Some(Marker::Up),
        _ => return Err("footer marker must be down or up".to_string()),
    };
    Ok(Some(FooterSpec { text, marker }))
}

fn parse_stats(map: &Mapping) -> Result<StatsCard, String> {
    let Some(items_value) = row_get(map, "items") else {
        return Err("stats items must contain 1..4 entries".to_string());
    };
    let Some(sequence) = items_value.as_sequence() else {
        return Err("stats items must contain 1..4 entries".to_string());
    };
    if !(1..=4).contains(&sequence.len()) {
        return Err("stats items must contain 1..4 entries".to_string());
    }
    let mut items = Vec::new();
    for item in sequence {
        let map = item
            .as_mapping()
            .ok_or_else(|| "stats item must be a mapping".to_string())?;
        let label = match row_get(map, "label") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err("stats item label is required".to_string()),
        };
        let text_value =
            row_get(map, "text").ok_or_else(|| "stats item text is required".to_string())?;
        let text = parse_text_spec(text_value)?;
        items.push(StatsItem { label, text });
    }
    let footer = match row_get(map, "footer") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let footer_map = value
                .as_mapping()
                .ok_or_else(|| "footer must be a mapping".to_string())?;
            Some(StatsFooter {
                left: parse_footer_side(footer_map, "left")?,
                right: parse_footer_side(footer_map, "right")?,
            })
        }
    };
    Ok(StatsCard { items, footer })
}

fn parse_list(map: &Mapping) -> Result<ListCard, String> {
    let row_h = match row_get(map, "row_h") {
        None | Some(Value::Null) => 20,
        Some(value) => match integer_of(value) {
            Some(parsed) if (10..=100).contains(&parsed) => parsed as u32,
            _ => return Err("row_h must be 10..=100".to_string()),
        },
    };
    let rows_value = row_get(map, "rows");
    let from_value = row_get(map, "rows_from");
    let source = match (rows_value, from_value) {
        (Some(_), Some(_)) => {
            return Err("specify either rows or rows_from, not both".to_string());
        }
        (Some(rows), None) => {
            let sequence = rows
                .as_sequence()
                .ok_or_else(|| "rows must be a list".to_string())?;
            if !(1..=8).contains(&sequence.len()) {
                return Err("rows must contain 1..=8 entries".to_string());
            }
            let mut templates = Vec::new();
            for item in sequence {
                templates.push(parse_row_template(item)?);
            }
            ListSource::Rows(templates)
        }
        (None, Some(from)) => {
            let key = match from {
                Value::String(text) => text.clone(),
                _ => return Err("rows_from must be a string".to_string()),
            };
            let row_value =
                row_get(map, "row").ok_or_else(|| "rows_from requires a row".to_string())?;
            let row = parse_row_template(row_value)?;
            let slice = match row_get(map, "slice") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let sequence = value.as_sequence().ok_or_else(|| {
                        "slice must contain two integers with from <= to".to_string()
                    })?;
                    if sequence.len() != 2 {
                        return Err("slice must contain two integers with from <= to".to_string());
                    }
                    let (Some(from), Some(to)) =
                        (integer_of(&sequence[0]), integer_of(&sequence[1]))
                    else {
                        return Err("slice must contain two integers with from <= to".to_string());
                    };
                    if from < 0 || to < 0 || from > to {
                        return Err("slice must contain two integers with from <= to".to_string());
                    }
                    Some((from as usize, to as usize))
                }
            };
            ListSource::From { key, slice, row }
        }
        (None, None) => return Err("list requires rows or rows_from".to_string()),
    };
    Ok(ListCard { row_h, source })
}

fn parse_main(map: &Mapping) -> Result<MainCard, String> {
    let big = optional_text(map, "big")?;
    let mid = optional_text(map, "mid")?;
    let right = parse_right(map)?;
    let bar_value = row_get(map, "bar");
    let bars_value = row_get(map, "bars");
    if bar_value.is_some() && bars_value.is_some() {
        return Err("bar and bars cannot both be specified".to_string());
    }
    let mut bars = Vec::new();
    if let Some(value) = bar_value
        && !value.is_null()
    {
        bars.push(parse_bar_spec(value)?);
    }
    if let Some(value) = bars_value
        && !value.is_null()
    {
        let sequence = value
            .as_sequence()
            .ok_or_else(|| "bars must be a list".to_string())?;
        if sequence.len() > 2 {
            return Err("bars must contain at most 2 entries".to_string());
        }
        for item in sequence {
            bars.push(parse_bar_spec(item)?);
        }
    }
    Ok(MainCard {
        big,
        mid,
        right,
        bars,
    })
}

fn parse_spark(map: &Mapping) -> Result<SparkCard, String> {
    let history = match row_get(map, "history") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err("spark history is required".to_string()),
    };
    let big = optional_text(map, "big")?;
    let right = parse_right(map)?;
    let color = match row_get(map, "color") {
        None | Some(Value::Null) => "cyan".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err("spark color must be a string".to_string()),
    };
    let floor = match row_get(map, "floor") {
        None | Some(Value::Null) => None,
        Some(value) => {
            Some(number_of(value).ok_or_else(|| "spark floor must be a number".to_string())?)
        }
    };
    Ok(SparkCard {
        big,
        right,
        history,
        color,
        floor,
    })
}

fn parse_card(value: &Value, page_id: &str, index: usize) -> Result<CardSpec, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| format!("page '{page_id}': card {index}: card must be a mapping"))?;
    let kind = match row_get(map, "kind") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(format!("page '{page_id}': card {index}: kind is required")),
    };
    if !["main", "stats", "list", "spark"].contains(&kind.as_str()) {
        return Err(format!(
            "page '{page_id}': card {index}: unknown kind '{kind}'"
        ));
    }
    let h = match row_get(map, "h") {
        Some(value) => match integer_of(value) {
            Some(parsed) if (16..=288).contains(&parsed) => parsed as u32,
            _ => {
                return Err(format!(
                    "page '{page_id}': card {index}: h must be 16..=288"
                ));
            }
        },
        None => {
            return Err(format!(
                "page '{page_id}': card {index}: h must be 16..=288"
            ));
        }
    };
    let title = match optional_text(map, "title") {
        Ok(title) => title,
        Err(detail) => {
            return Err(format!("page '{page_id}': card {index}: {detail}"));
        }
    };
    let kind_value = match kind.as_str() {
        "main" => CardKind::Main(
            parse_main(map)
                .map_err(|detail| format!("page '{page_id}': card {index}: {detail}"))?,
        ),
        "stats" => CardKind::Stats(
            parse_stats(map)
                .map_err(|detail| format!("page '{page_id}': card {index}: {detail}"))?,
        ),
        "list" => CardKind::List(
            parse_list(map)
                .map_err(|detail| format!("page '{page_id}': card {index}: {detail}"))?,
        ),
        _ => CardKind::Spark(
            parse_spark(map)
                .map_err(|detail| format!("page '{page_id}': card {index}: {detail}"))?,
        ),
    };
    Ok(CardSpec {
        h,
        title,
        kind: kind_value,
    })
}

fn valid_page_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 32 {
        return false;
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    bytes[1..].iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-' || *byte == b'_'
    })
}

fn parse_page(value: &Value, seen: &mut Vec<String>) -> Result<Page, String> {
    let map = value
        .as_mapping()
        .ok_or_else(|| "page '?': id must match [a-z][a-z0-9_-]* (max 32)".to_string())?;
    let id = match row_get(map, "id") {
        Some(Value::String(text)) if valid_page_id(text) => text.clone(),
        Some(Value::String(text)) => {
            return Err(format!(
                "page '{text}': id must match [a-z][a-z0-9_-]* (max 32)"
            ));
        }
        _ => {
            return Err("page '?': id must match [a-z][a-z0-9_-]* (max 32)".to_string());
        }
    };
    if id == "next" || id == "prev" {
        return Err(format!("page id '{id}' is reserved"));
    }
    if seen.contains(&id) {
        return Err(format!("duplicate page id '{id}'"));
    }
    seen.push(id.clone());
    let title = match row_get(map, "title") {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        _ => return Err(format!("page '{id}': title is required")),
    };
    let logos = match row_get(map, "logos") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let Some(sequence) = value.as_sequence() else {
                return Err(format!(
                    "page '{id}': logos may contain at most 2 non-empty entries"
                ));
            };
            if sequence.len() > 2 {
                return Err(format!(
                    "page '{id}': logos may contain at most 2 non-empty entries"
                ));
            }
            let mut logos = Vec::new();
            for item in sequence {
                match item {
                    Value::String(text) if !text.is_empty() => logos.push(text.clone()),
                    _ => {
                        return Err(format!(
                            "page '{id}': logos may contain at most 2 non-empty entries"
                        ));
                    }
                }
            }
            if logos.is_empty() { None } else { Some(logos) }
        }
    };
    let ring = match row_get(map, "ring") {
        None | Some(Value::Null) => None,
        Some(value) => {
            Some(parse_ring(value).map_err(|detail| format!("page '{id}': ring: {detail}"))?)
        }
    };
    let cards_value = row_get(map, "cards");
    let card_items: Vec<&Value> = match cards_value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(sequence)) => sequence.iter().collect(),
        Some(_) => return Err(format!("page '{id}': cards must be a list")),
    };
    if card_items.len() > 3 {
        return Err(format!("page '{id}': at most 3 cards fit the layout"));
    }
    let mut cards = Vec::new();
    for (index, item) in card_items.iter().enumerate() {
        cards.push(parse_card(item, &id, index)?);
    }
    if !cards.is_empty() {
        let total: u32 =
            cards.iter().map(|card| card.h).sum::<u32>() + 8 * (cards.len() as u32 - 1);
        if total > 288 {
            return Err(format!(
                "page '{id}': cards do not fit the 288px area (have {total}, max 288)"
            ));
        }
    }
    Ok(Page {
        id,
        title,
        logos,
        ring,
        cards,
    })
}

pub fn parse_pages(text: &str) -> Result<Pages, String> {
    let value: Value = serde_yaml::from_str(text).map_err(|error| error.to_string())?;
    let map = value
        .as_mapping()
        .ok_or_else(|| "root must be a mapping with a 'pages' list".to_string())?;
    let pages_value = row_get(map, "pages")
        .ok_or_else(|| "root must be a mapping with a 'pages' list".to_string())?;
    let sequence = pages_value
        .as_sequence()
        .ok_or_else(|| "root must be a mapping with a 'pages' list".to_string())?;
    if sequence.is_empty() {
        return Err("pages list is empty".to_string());
    }
    let mut seen = Vec::new();
    let mut pages = Vec::new();
    for item in sequence {
        pages.push(parse_page(item, &mut seen)?);
    }
    Ok(Pages { pages })
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPages {
    pub pages: Pages,
    pub warnings: Vec<String>,
}

pub fn builtin_pages_yaml() -> &'static str {
    include_str!("../../examples/pages.yaml")
}

pub fn builtin_pages() -> Pages {
    parse_pages(builtin_pages_yaml()).expect("builtin pages example is valid")
}

pub fn validate_pages_text(text: &str, source: &str, current: Option<&Pages>) -> LoadedPages {
    match parse_pages(text) {
        Ok(pages) => LoadedPages {
            pages,
            warnings: Vec::new(),
        },
        Err(reason) => {
            let action = if current.is_some() {
                "keeping previous configuration"
            } else {
                "using built-in example"
            };
            let pages = current.cloned().unwrap_or_else(builtin_pages);
            LoadedPages {
                pages,
                warnings: vec![format!("pages: {source}: {reason}; {action}")],
            }
        }
    }
}

pub fn load_pages_file(path: &Path, current: Option<&Pages>) -> LoadedPages {
    match fs::read_to_string(path) {
        Ok(text) => validate_pages_text(&text, &path.display().to_string(), current),
        Err(error) if error.kind() == ErrorKind::NotFound => LoadedPages {
            pages: builtin_pages(),
            warnings: vec![format!(
                "pages: {}: file not found; using built-in example",
                path.display()
            )],
        },
        Err(error) => {
            let action = if current.is_some() {
                "keeping previous configuration"
            } else {
                "using built-in example"
            };
            let pages = current.cloned().unwrap_or_else(builtin_pages);
            LoadedPages {
                pages,
                warnings: vec![format!("pages: {}: {error}; {action}", path.display())],
            }
        }
    }
}
