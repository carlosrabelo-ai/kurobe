use crate::gfx::canvas::{Canvas, GfxError, Rgba};
use crate::gfx::rotate::Rotation;

pub fn rgba_to_rgb565(color: Rgba) -> u16 {
    ((u16::from(color.r >> 3)) << 11) | ((u16::from(color.g >> 2)) << 5) | u16::from(color.b >> 3)
}

pub fn rgb565_to_rgba(packed: u16) -> Rgba {
    let r5 = (packed >> 11) & 0x1F;
    let g6 = (packed >> 5) & 0x3F;
    let b5 = packed & 0x1F;
    Rgba::rgb(
        ((r5 << 3) | (r5 >> 2)) as u8,
        ((g6 << 2) | (g6 >> 4)) as u8,
        ((b5 << 3) | (b5 >> 2)) as u8,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgb565Frame {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u16>,
}

impl Rgb565Frame {
    pub fn from_canvas(canvas: &Canvas, rotation: Rotation) -> Rgb565Frame {
        let rotated = rotation.apply(canvas);
        let pixels = rotated
            .pixels()
            .iter()
            .map(|&pixel| rgba_to_rgb565(pixel))
            .collect();
        Rgb565Frame {
            width: rotated.width() as u16,
            height: rotated.height() as u16,
            pixels,
        }
    }

    pub fn from_le_bytes(width: u16, height: u16, bytes: &[u8]) -> Result<Self, GfxError> {
        let expected = usize::from(width) * usize::from(height) * 2;
        if bytes.len() != expected {
            return Err(GfxError::InvalidFrame {
                expected,
                got: bytes.len(),
            });
        }
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for chunk in bytes.chunks_exact(2) {
            pixels.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn as_le_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 2);
        for &pixel in &self.pixels {
            bytes.push((pixel & 0xFF) as u8);
            bytes.push((pixel >> 8) as u8);
        }
        bytes
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<u16> {
        if x >= u32::from(self.width) || y >= u32::from(self.height) {
            return None;
        }
        let index = y as usize * usize::from(self.width) + x as usize;
        self.pixels.get(index).copied()
    }
}
