use std::fmt::{self, Display, Formatter};
use std::time::Duration;

pub const HELLO: u8 = 69;
pub const RESET: u8 = 101;
pub const CLEAR: u8 = 102;
pub const SCREEN_OFF: u8 = 108;
pub const SCREEN_ON: u8 = 109;
pub const SET_BRIGHTNESS: u8 = 110;
pub const SET_ORIENTATION: u8 = 121;
pub const DISPLAY_BITMAP: u8 = 197;

pub const PANEL_W: u16 = 320;
pub const PANEL_H: u16 = 480;
pub const MAX_COORD: u16 = 1023;
pub const DEFAULT_VID: u16 = 0x1A86;
pub const DEFAULT_PID: u16 = 0x5722;
pub const SERIAL_ID: &str = "USB35INCHIPSV2";
pub const PANEL_ORIENTATION: u8 = 0;
pub const FLOOD_BYTES: usize = 2_200_000;
pub const FLOOD_CHUNK: usize = 65_536;
pub const HELLO_DELAY: Duration = Duration::from_millis(120);
pub const INIT_STEP_DELAY: Duration = Duration::from_millis(50);
pub const DEFAULT_WRITE_STALL_TIMEOUT: Duration = Duration::from_millis(2_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub cmd: u8,
    pub x: u16,
    pub y: u16,
    pub ex: u16,
    pub ey: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    CoordinateOutOfRange { axis: &'static str, value: u16 },
    OrientationOutOfRange(u8),
    DimensionOutOfRange { axis: &'static str, value: u16 },
    EmptyRegion { x0: u16, y0: u16, x1: u16, y1: u16 },
    RegionOutOfPanel { x: u16, y: u16, w: u16, h: u16 },
    PayloadLengthMismatch { expected: usize, got: usize },
    BrightnessOutOfRange(u8),
}

impl Display for ProtocolError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::CoordinateOutOfRange { axis, value } => {
                write!(
                    f,
                    "coordinate out of range: {axis} {value} (max {MAX_COORD})"
                )
            }
            Self::OrientationOutOfRange(value) => {
                write!(f, "orientation out of range: {value} (expected 0-3)")
            }
            Self::DimensionOutOfRange { axis, value } => {
                write!(
                    f,
                    "dimension out of range: {axis} {value} (expected 1-65535)"
                )
            }
            Self::EmptyRegion { x0, y0, x1, y1 } => {
                write!(f, "bitmap region is empty: x0={x0} y0={y0} x1={x1} y1={y1}")
            }
            Self::RegionOutOfPanel { x, y, w, h } => {
                write!(f, "bitmap region out of panel: {x},{y} {w}x{h}")
            }
            Self::PayloadLengthMismatch { expected, got } => {
                write!(
                    f,
                    "bitmap payload length mismatch: expected {expected}, got {got}"
                )
            }
            Self::BrightnessOutOfRange(value) => {
                write!(f, "brightness out of range: {value} (expected 0-100)")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

pub fn encode_header(h: Header) -> Result<[u8; 6], ProtocolError> {
    for (axis, value) in [("x", h.x), ("y", h.y), ("ex", h.ex), ("ey", h.ey)] {
        if value > MAX_COORD {
            return Err(ProtocolError::CoordinateOutOfRange { axis, value });
        }
    }
    let b0 = (h.x >> 2) as u8;
    let b1 = (((h.x & 3) << 6) | (h.y >> 4)) as u8;
    let b2 = (((h.y & 15) << 4) | (h.ex >> 6)) as u8;
    let b3 = (((h.ex & 63) << 2) | (h.ey >> 8)) as u8;
    let b4 = (h.ey & 255) as u8;
    let b5 = h.cmd;
    Ok([b0, b1, b2, b3, b4, b5])
}

pub fn decode_header(bytes: [u8; 6]) -> Header {
    let x = (u16::from(bytes[0]) << 2) | u16::from(bytes[1] >> 6);
    let y = (u16::from(bytes[1] & 0x3F) << 4) | u16::from(bytes[2] >> 4);
    let ex = (u16::from(bytes[2] & 0x0F) << 6) | u16::from(bytes[3] >> 2);
    let ey = (u16::from(bytes[3] & 0x03) << 8) | u16::from(bytes[4]);
    Header {
        cmd: bytes[5],
        x,
        y,
        ex,
        ey,
    }
}

pub fn hello_packet() -> [u8; 6] {
    [HELLO; 6]
}

pub fn command_packet(cmd: u8) -> [u8; 6] {
    [0, 0, 0, 0, 0, cmd]
}

pub fn brightness_raw(percent: u8) -> Result<u8, ProtocolError> {
    if percent > 100 {
        return Err(ProtocolError::BrightnessOutOfRange(percent));
    }
    Ok((255.0 - f64::from(percent) * 2.55).round() as u8)
}

pub fn encode_set_brightness_raw(raw: u8) -> [u8; 6] {
    encode_header(Header {
        cmd: SET_BRIGHTNESS,
        x: u16::from(raw),
        y: 0,
        ex: 0,
        ey: 0,
    })
    .expect("raw brightness fits coordinate range")
}

pub fn encode_set_brightness_percent(percent: u8) -> Result<[u8; 6], ProtocolError> {
    let raw = brightness_raw(percent)?;
    Ok(encode_set_brightness_raw(raw))
}

pub fn encode_orientation(
    orientation: u8,
    width: u16,
    height: u16,
) -> Result<[u8; 16], ProtocolError> {
    if orientation > 3 {
        return Err(ProtocolError::OrientationOutOfRange(orientation));
    }
    if width == 0 {
        return Err(ProtocolError::DimensionOutOfRange {
            axis: "width",
            value: width,
        });
    }
    if height == 0 {
        return Err(ProtocolError::DimensionOutOfRange {
            axis: "height",
            value: height,
        });
    }
    let header = encode_header(Header {
        cmd: SET_ORIENTATION,
        x: 0,
        y: 0,
        ex: 0,
        ey: 0,
    })?;
    let mut packet = [0u8; 16];
    packet[..6].copy_from_slice(&header);
    packet[6] = orientation + 100;
    packet[7..9].copy_from_slice(&width.to_be_bytes());
    packet[9..11].copy_from_slice(&height.to_be_bytes());
    Ok(packet)
}

pub fn validate_bitmap_region(x: u16, y: u16, w: u16, h: u16) -> Result<(u16, u16), ProtocolError> {
    if w == 0 || h == 0 {
        return Err(ProtocolError::EmptyRegion {
            x0: x,
            y0: y,
            x1: x.saturating_add(w).saturating_sub(1),
            y1: y.saturating_add(h).saturating_sub(1),
        });
    }
    if u32::from(x) + u32::from(w) > u32::from(PANEL_W)
        || u32::from(y) + u32::from(h) > u32::from(PANEL_H)
    {
        return Err(ProtocolError::RegionOutOfPanel { x, y, w, h });
    }
    Ok((x + w - 1, y + h - 1))
}

pub fn encode_bitmap_header(x: u16, y: u16, ex: u16, ey: u16) -> Result<[u8; 6], ProtocolError> {
    if x > ex || y > ey {
        return Err(ProtocolError::EmptyRegion {
            x0: x,
            y0: y,
            x1: ex,
            y1: ey,
        });
    }
    encode_header(Header {
        cmd: DISPLAY_BITMAP,
        x,
        y,
        ex,
        ey,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevARevision {
    Turing35,
    UsbMonitor35,
    UsbMonitor5,
    UsbMonitor7,
    Unknown,
}

impl std::fmt::Display for RevARevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Turing35 => "turing-3.5",
            Self::UsbMonitor35 => "usbmonitor-3.5",
            Self::UsbMonitor5 => "usbmonitor-5",
            Self::UsbMonitor7 => "usbmonitor-7",
            Self::Unknown => "unknown",
        };
        f.write_str(name)
    }
}

pub fn classify_hello_reply(reply: &[u8]) -> RevARevision {
    match reply {
        [] => RevARevision::Turing35,
        [1, 1, 1, 1, 1, 1] => RevARevision::UsbMonitor35,
        [2, 2, 2, 2, 2, 2] => RevARevision::UsbMonitor5,
        [3, 3, 3, 3, 3, 3] => RevARevision::UsbMonitor7,
        _ => RevARevision::Unknown,
    }
}
