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
