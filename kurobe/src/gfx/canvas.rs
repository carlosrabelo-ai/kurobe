use std::fmt::{self, Formatter};

pub const MAX_CANVAS_PIXELS: u32 = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[allow(clippy::self_named_constructors)]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const TRANSPARENT: Rgba = Rgba::rgba(0, 0, 0, 0);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GfxError {
    ZeroDimension,
    CanvasTooLarge { width: u32, height: u32 },
    InvalidRotation(u16),
    InvalidFrame { expected: usize, got: usize },
    PngRead { path: String, cause: String },
    PngWrite { path: String, cause: String },
}

impl fmt::Display for GfxError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDimension => write!(f, "canvas dimensions must be non-zero"),
            Self::CanvasTooLarge { width, height } => write!(
                f,
                "canvas too large: {width}x{height} (max 4,000,000 pixels)"
            ),
            Self::InvalidRotation(deg) => {
                write!(f, "invalid rotation: {deg} (expected 0, 90, 180, or 270)")
            }
            Self::InvalidFrame { expected, got } => write!(
                f,
                "rgb565 frame length mismatch: expected {expected}, got {got}"
            ),
            Self::PngRead { path, cause } => write!(f, "failed to read png {path}: {cause}"),
            Self::PngWrite { path, cause } => write!(f, "failed to write png {path}: {cause}"),
        }
    }
}

impl std::error::Error for GfxError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<Rgba>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, fill: Rgba) -> Result<Self, GfxError> {
        if width == 0 || height == 0 {
            return Err(GfxError::ZeroDimension);
        }
        if u64::from(width) * u64::from(height) > u64::from(MAX_CANVAS_PIXELS) {
            return Err(GfxError::CanvasTooLarge { width, height });
        }
        let count = width as usize * height as usize;
        Ok(Self {
            width,
            height,
            pixels: vec![fill; count],
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[Rgba] {
        &self.pixels
    }

    pub fn get(&self, x: u32, y: u32) -> Option<Rgba> {
        self.index(x, y).map(|index| self.pixels[index])
    }

    pub fn put_pixel(&mut self, x: u32, y: u32, color: Rgba) {
        if let Some(index) = self.index(x, y) {
            self.pixels[index] = color;
        }
    }

    pub fn blend_pixel(&mut self, x: u32, y: u32, color: Rgba) {
        if color.a == 0 {
            return;
        }
        if color.a == 255 {
            self.put_pixel(x, y, color);
            return;
        }
        let Some(index) = self.index(x, y) else {
            return;
        };
        let dst = self.pixels[index];
        let sa = u32::from(color.a);
        let inverse = 255 - sa;
        let channel =
            |src: u8, dst: u8| ((u32::from(src) * sa + u32::from(dst) * inverse + 127) / 255) as u8;
        self.pixels[index] = Rgba {
            r: channel(color.r, dst.r),
            g: channel(color.g, dst.g),
            b: channel(color.b, dst.b),
            a: 255,
        };
    }

    pub fn fill(&mut self, color: Rgba) {
        self.pixels.fill(color);
    }

    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, color: Rgba) {
        if w == 0 || h == 0 {
            return;
        }
        let x_start = x.min(self.width);
        let y_start = y.min(self.height);
        let x_end = x.saturating_add(w).min(self.width);
        let y_end = y.saturating_add(h).min(self.height);
        for py in y_start..y_end {
            for px in x_start..x_end {
                self.blend_pixel(px, py, color);
            }
        }
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(y as usize * self.width as usize + x as usize)
    }
}
