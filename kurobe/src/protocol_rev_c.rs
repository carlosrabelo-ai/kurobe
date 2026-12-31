use crate::gfx::diff::Rect;

pub const REV_C_PACKET_SIZE: usize = 250;
pub const REV_C_DATA_CHUNK: usize = 249;
pub const REV_C_DEFAULT_ROM_VERSION: u16 = 87;
pub const MAX_REV_C_UPDATE_RAW_BYTES: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevCModel {
    Inch21,
    Inch5,
    Inch88,
}

impl RevCModel {
    pub fn from_hello_id(id: &str) -> Option<Self> {
        if id.starts_with("chs_88inch") {
            Some(Self::Inch88)
        } else if id.starts_with("chs_5inch") {
            Some(Self::Inch5)
        } else if id.starts_with("chs_21inch") {
            Some(Self::Inch21)
        } else {
            None
        }
    }

    pub fn width(self) -> u16 {
        match self {
            Self::Inch21 => 480,
            Self::Inch5 => 800,
            Self::Inch88 => 1920,
        }
    }

    pub fn height(self) -> u16 {
        480
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Inch21 => "480x480",
            Self::Inch5 => "800x480",
            Self::Inch88 => "1920x480",
        }
    }

    pub fn display_bitmap_tag(self) -> [u8; 2] {
        match self {
            Self::Inch21 => [0x0E, 0x10],
            Self::Inch5 => [0x17, 0x70],
            Self::Inch88 => [0x38, 0x40],
        }
    }
}

pub fn pad_packet(bytes: &[u8], pad_byte: u8) -> Vec<u8> {
    let target = if bytes.is_empty() {
        REV_C_PACKET_SIZE
    } else {
        bytes.len().div_ceil(REV_C_PACKET_SIZE) * REV_C_PACKET_SIZE
    };
    let mut out = Vec::with_capacity(target);
    out.extend_from_slice(bytes);
    out.resize(target, pad_byte);
    out
}

pub fn chunk_249_with_zero(data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }
    let chunks = data.chunks(REV_C_DATA_CHUNK);
    let separators = chunks.len().saturating_sub(1);
    let mut out = Vec::with_capacity(data.len() + separators);
    for (index, chunk) in chunks.enumerate() {
        if index > 0 {
            out.push(0x00);
        }
        out.extend_from_slice(chunk);
    }
    out
}

pub fn encode_hello() -> Vec<u8> {
    pad_packet(
        &[
            0x01, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xC5, 0xD3,
        ],
        0x00,
    )
}

pub fn encode_stop_video() -> Vec<u8> {
    pad_packet(&[0x79, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01], 0x00)
}

pub fn encode_stop_media() -> Vec<u8> {
    pad_packet(&[0x96, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01], 0x00)
}

pub fn encode_options(flip_180: bool) -> Vec<u8> {
    let flip = u8::from(flip_180);
    pad_packet(
        &[
            0x7D, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x2D, 0x00, 0x00, flip,
            0x00,
        ],
        0x00,
    )
}

pub fn encode_set_brightness(percent: u8) -> Vec<u8> {
    let level = ((f64::from(percent.min(100)) / 100.0) * 255.0) as u8;
    pad_packet(
        &[
            0x7B, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, level,
        ],
        0x00,
    )
}

pub fn encode_screen_off() -> Vec<u8> {
    pad_packet(&[0x83, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01], 0x00)
}

pub fn encode_screen_on() -> Vec<u8> {
    pad_packet(&[0x83, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x00], 0x00)
}

pub fn encode_restart() -> Vec<u8> {
    pad_packet(&[0x84, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01], 0x00)
}

pub fn encode_pre_update_bitmap() -> Vec<u8> {
    pad_packet(&[0x86, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01], 0x00)
}

pub fn encode_start_display_bitmap() -> Vec<u8> {
    vec![0x2C; REV_C_PACKET_SIZE]
}

pub fn encode_query_status() -> Vec<u8> {
    pad_packet(&[0xCF, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01], 0x00)
}

pub fn encode_display_bitmap_header(model: RevCModel) -> Vec<u8> {
    let tag = model.display_bitmap_tag();
    let payload_size = ((480u32 * 480u32) / 64) as u16;
    let [hi, lo] = payload_size.to_be_bytes();
    pad_packet(&[0xC8, 0xEF, 0x69, 0x00, tag[0], tag[1], hi, lo], 0x00)
}

pub fn encode_full_image_payload(bgra: &[u8]) -> Vec<u8> {
    let framed = chunk_249_with_zero(bgra);
    pad_packet(&framed, 0x00)
}

pub fn finalize_update_packet(mut raw: Vec<u8>, count: u32) -> (Vec<u8>, Vec<u8>) {
    let image_size = (raw.len() + 2) as u32;
    let size_be = image_size.to_be_bytes();
    let count_be = count.to_be_bytes();
    let header = pad_packet(
        &[
            0xCC,
            0xEF,
            0x69,
            0x00,
            size_be[1],
            size_be[2],
            size_be[3],
            0x00,
            0x00,
            0x00,
            count_be[0],
            count_be[1],
            count_be[2],
            count_be[3],
        ],
        0x00,
    );

    raw.extend_from_slice(&[0xEF, 0x69]);
    let payload = if raw.len() > REV_C_DATA_CHUNK {
        chunk_249_with_zero(&raw)
    } else {
        raw
    };
    let data = pad_packet(&payload, 0x00);
    (header, data)
}

pub fn encode_update_rects(
    model: RevCModel,
    rom_version: u16,
    rects: &[Rect],
    bgra_full: &[u8],
    start_count: u32,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    let width = usize::from(model.width());
    let height = usize::from(model.height());
    let use_bgra = model != RevCModel::Inch21 && rom_version > 88;
    let bpp = if use_bgra { 4 } else { 3 };
    let mut batches = Vec::new();
    let mut current_raw = Vec::new();
    let mut count = start_count;

    for rect in rects {
        if rect.w == 0 || rect.h == 0 {
            continue;
        }
        let x0 = (rect.x as usize).min(width);
        let y0 = (rect.y as usize).min(height);
        let x1 = ((rect.x + rect.w) as usize).min(width);
        let y1 = ((rect.y + rect.h) as usize).min(height);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let span_w = x1 - x0;
        let row_len = 5 + span_w * bpp;
        for y in y0..y1 {
            if !current_raw.is_empty() && current_raw.len() + row_len > MAX_REV_C_UPDATE_RAW_BYTES {
                batches.push(finalize_update_packet(current_raw, count));
                count = count.wrapping_add(1);
                current_raw = Vec::new();
            }
            let offset = (y * width + x0) as u32;
            let offset_be = offset.to_be_bytes();
            current_raw.extend_from_slice(&offset_be[1..4]);
            current_raw.extend_from_slice(&(span_w as u16).to_be_bytes());
            let row_start = (y * width + x0) * 4;
            for x in 0..span_w {
                let px = row_start + x * 4;
                current_raw.push(bgra_full[px]);
                current_raw.push(bgra_full[px + 1]);
                current_raw.push(bgra_full[px + 2]);
                if use_bgra {
                    current_raw.push(bgra_full[px + 3]);
                }
            }
        }
    }

    if !current_raw.is_empty() {
        batches.push(finalize_update_packet(current_raw, count));
    }
    batches
}

pub fn encode_update_band(
    model: RevCModel,
    rom_version: u16,
    y_start: u16,
    height: u16,
    bgra_full: &[u8],
    count: u32,
) -> (Vec<u8>, Vec<u8>) {
    let width = usize::from(model.width());
    let use_bgra = model != RevCModel::Inch21 && rom_version > 88;
    let bpp = if use_bgra { 4 } else { 3 };
    let mut raw = Vec::with_capacity(usize::from(height) * (5 + width * bpp));
    for dy in 0..usize::from(height) {
        let y = usize::from(y_start) + dy;
        let offset = (y * width) as u32;
        let offset_be = offset.to_be_bytes();
        raw.extend_from_slice(&offset_be[1..4]);
        raw.extend_from_slice(&(width as u16).to_be_bytes());
        let row_start = y * width * 4;
        for x in 0..width {
            let px = row_start + x * 4;
            raw.push(bgra_full[px]);
            raw.push(bgra_full[px + 1]);
            raw.push(bgra_full[px + 2]);
            if use_bgra {
                raw.push(bgra_full[px + 3]);
            }
        }
    }

    finalize_update_packet(raw, count)
}

pub fn parse_hello_response(bytes: &[u8]) -> Option<(String, u16)> {
    let text: String = bytes
        .iter()
        .copied()
        .filter(|byte| (0x20..=0x7E).contains(byte))
        .map(char::from)
        .collect();
    if !text.starts_with("chs_") {
        return None;
    }
    let rom_version = text
        .split('.')
        .nth(2)
        .and_then(|part| part.parse::<u16>().ok())
        .filter(|version| (80..=100).contains(version))
        .unwrap_or(REV_C_DEFAULT_ROM_VERSION);
    Some((text, rom_version))
}
