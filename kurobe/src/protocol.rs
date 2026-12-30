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
