use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use crate::gfx::canvas::{Canvas, GfxError, MAX_CANVAS_PIXELS, Rgba};

pub fn write_png(path: &Path, canvas: &Canvas) -> Result<(), GfxError> {
    let path_string = path.display().to_string();
    let fail = |cause: String| GfxError::PngWrite {
        path: path_string.clone(),
        cause,
    };
    let file = File::create(path).map_err(|error| fail(error.to_string()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), canvas.width(), canvas.height());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| fail(error.to_string()))?;
    let mut data = Vec::with_capacity(canvas.pixels().len() * 3);
    for pixel in canvas.pixels() {
        data.push(pixel.r);
        data.push(pixel.g);
        data.push(pixel.b);
    }
    writer
        .write_image_data(&data)
        .map_err(|error| fail(error.to_string()))?;
    writer.finish().map_err(|error| fail(error.to_string()))?;
    Ok(())
}

pub fn read_png(path: &Path) -> Result<Canvas, GfxError> {
    let path_string = path.display().to_string();
    let fail = |cause: String| GfxError::PngRead {
        path: path_string.clone(),
        cause,
    };
    let file = File::open(path).map_err(|error| fail(error.to_string()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let reader = decoder
        .read_info()
        .map_err(|error| fail(error.to_string()))?;
    let (width, height) = (reader.info().width, reader.info().height);
    if u64::from(width) * u64::from(height) > u64::from(MAX_CANVAS_PIXELS) {
        return Err(GfxError::CanvasTooLarge { width, height });
    }
    let mut reader = reader;
    let mut buffer = vec![0u8; reader.output_buffer_size()];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|error| fail(error.to_string()))?;
    let width = frame.width;
    let height = frame.height;
    let mut canvas = Canvas::new(width, height, Rgba::TRANSPARENT)?;
    let data = &buffer[..frame.buffer_size()];
    let row_width = width as usize;
    match frame.color_type {
        png::ColorType::Rgba => {
            for (index, chunk) in data.chunks_exact(4).enumerate() {
                canvas.put_pixel(
                    (index % row_width) as u32,
                    (index / row_width) as u32,
                    Rgba::rgba(chunk[0], chunk[1], chunk[2], chunk[3]),
                );
            }
        }
        png::ColorType::Rgb => {
            for (index, chunk) in data.chunks_exact(3).enumerate() {
                canvas.put_pixel(
                    (index % row_width) as u32,
                    (index / row_width) as u32,
                    Rgba::rgb(chunk[0], chunk[1], chunk[2]),
                );
            }
        }
        png::ColorType::Grayscale => {
            for (index, chunk) in data.chunks_exact(1).enumerate() {
                canvas.put_pixel(
                    (index % row_width) as u32,
                    (index / row_width) as u32,
                    Rgba::rgb(chunk[0], chunk[0], chunk[0]),
                );
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (index, chunk) in data.chunks_exact(2).enumerate() {
                canvas.put_pixel(
                    (index % row_width) as u32,
                    (index / row_width) as u32,
                    Rgba::rgba(chunk[0], chunk[0], chunk[0], chunk[1]),
                );
            }
        }
        png::ColorType::Indexed => {
            return Err(fail("indexed png was not expanded".to_string()));
        }
    }
    Ok(canvas)
}
