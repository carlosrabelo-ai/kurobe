use crate::gfx::canvas::{Canvas, GfxError, Rgba};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub fn from_degrees(deg: u16) -> Result<Self, GfxError> {
        match deg {
            0 => Ok(Self::Deg0),
            90 => Ok(Self::Deg90),
            180 => Ok(Self::Deg180),
            270 => Ok(Self::Deg270),
            _ => Err(GfxError::InvalidRotation(deg)),
        }
    }

    pub fn degrees(self) -> u16 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }

    pub fn size(self, width: u32, height: u32) -> (u32, u32) {
        match self {
            Self::Deg0 | Self::Deg180 => (width, height),
            Self::Deg90 | Self::Deg270 => (height, width),
        }
    }

    pub fn apply(self, canvas: &Canvas) -> Canvas {
        if self == Self::Deg0 {
            return canvas.clone();
        }
        let (width, height) = self.size(canvas.width(), canvas.height());
        let mut destination = Canvas::new(width, height, Rgba::TRANSPARENT)
            .expect("rotated canvas dimensions stay valid");
        let source_width = canvas.width();
        let source_height = canvas.height();
        for y in 0..height {
            for x in 0..width {
                let (source_x, source_y) = match self {
                    Self::Deg0 => (x, y),
                    Self::Deg90 => (y, source_height - 1 - x),
                    Self::Deg180 => (source_width - 1 - x, source_height - 1 - y),
                    Self::Deg270 => (source_width - 1 - y, x),
                };
                let pixel = canvas
                    .get(source_x, source_y)
                    .expect("rotated coordinate stays within source canvas");
                destination.put_pixel(x, y, pixel);
            }
        }
        destination
    }
}
