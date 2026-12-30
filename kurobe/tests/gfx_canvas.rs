use std::fs;
use std::path::Path;

use kurobe::gfx::canvas::{Canvas, GfxError, Rgba};
use kurobe::gfx::png::{read_png, write_png};
use kurobe::gfx::rgb565::{Rgb565Frame, rgb565_to_rgba, rgba_to_rgb565};
use kurobe::gfx::rotate::Rotation;

#[test]
fn canvas_new_rejects_zero_and_oversized() {
    let error = Canvas::new(0, 10, Rgba::TRANSPARENT).unwrap_err();
    assert_eq!(error, GfxError::ZeroDimension);
    assert_eq!(error.to_string(), "canvas dimensions must be non-zero");

    let error = Canvas::new(10, 0, Rgba::TRANSPARENT).unwrap_err();
    assert_eq!(error, GfxError::ZeroDimension);
    assert_eq!(error.to_string(), "canvas dimensions must be non-zero");

    let error = Canvas::new(4001, 1000, Rgba::TRANSPARENT).unwrap_err();
    assert_eq!(
        error,
        GfxError::CanvasTooLarge {
            width: 4001,
            height: 1000
        }
    );
    assert_eq!(
        error.to_string(),
        "canvas too large: 4001x1000 (max 4,000,000 pixels)"
    );
}

#[test]
fn blend_pixel_uses_source_over_formula() {
    let mut canvas = Canvas::new(1, 1, Rgba::rgb(0, 0, 0)).unwrap();
    canvas.blend_pixel(0, 0, Rgba::rgba(255, 0, 0, 0));
    assert_eq!(canvas.get(0, 0), Some(Rgba::rgb(0, 0, 0)));

    canvas.blend_pixel(0, 0, Rgba::rgba(10, 20, 30, 255));
    assert_eq!(canvas.get(0, 0), Some(Rgba::rgb(10, 20, 30)));

    let mut canvas = Canvas::new(1, 1, Rgba::rgb(0, 0, 0)).unwrap();
    canvas.blend_pixel(0, 0, Rgba::rgba(255, 255, 255, 128));
    assert_eq!(canvas.get(0, 0), Some(Rgba::rgba(128, 128, 128, 255)));

    let mut canvas = Canvas::new(1, 1, Rgba::rgb(255, 255, 255)).unwrap();
    canvas.blend_pixel(0, 0, Rgba::rgba(0, 0, 0, 128));
    assert_eq!(canvas.get(0, 0), Some(Rgba::rgba(127, 127, 127, 255)));

    let mut canvas = Canvas::new(1, 1, Rgba::rgb(1, 2, 3)).unwrap();
    canvas.blend_pixel(5, 5, Rgba::rgb(9, 9, 9));
    canvas.put_pixel(5, 5, Rgba::rgb(9, 9, 9));
    assert_eq!(canvas.get(0, 0), Some(Rgba::rgb(1, 2, 3)));
    assert_eq!(canvas.get(5, 5), None);
}

#[test]
fn fill_rect_clips_to_canvas() {
    let mut canvas = Canvas::new(4, 3, Rgba::rgb(0, 0, 0)).unwrap();
    canvas.fill_rect(2, 1, 10, 10, Rgba::rgb(9, 8, 7));
    for y in 0..3 {
        for x in 0..4 {
            let expected = if x >= 2 && y >= 1 {
                Rgba::rgb(9, 8, 7)
            } else {
                Rgba::rgb(0, 0, 0)
            };
            assert_eq!(canvas.get(x, y), Some(expected));
        }
    }

    canvas.fill_rect(0, 0, 0, 3, Rgba::rgb(255, 0, 0));
    canvas.fill_rect(0, 0, 4, 0, Rgba::rgb(255, 0, 0));
    canvas.fill_rect(10, 10, 5, 5, Rgba::rgb(255, 0, 0));
    for y in 0..3 {
        for x in 0..4 {
            let expected = if x >= 2 && y >= 1 {
                Rgba::rgb(9, 8, 7)
            } else {
                Rgba::rgb(0, 0, 0)
            };
            assert_eq!(canvas.get(x, y), Some(expected));
        }
    }
}

#[test]
fn rotation_dimensions_are_clockwise() {
    let canvas = Canvas::new(3, 2, Rgba::rgb(0, 0, 0)).unwrap();
    assert_eq!(Rotation::Deg0.size(3, 2), (3, 2));
    assert_eq!(Rotation::Deg90.size(3, 2), (2, 3));
    assert_eq!(Rotation::Deg180.size(3, 2), (3, 2));
    assert_eq!(Rotation::Deg270.size(3, 2), (2, 3));
    for (rotation, expected) in [
        (Rotation::Deg0, (3, 2)),
        (Rotation::Deg90, (2, 3)),
        (Rotation::Deg180, (3, 2)),
        (Rotation::Deg270, (2, 3)),
    ] {
        let rotated = rotation.apply(&canvas);
        assert_eq!((rotated.width(), rotated.height()), expected);
    }
}

#[test]
fn rotation_pixel_mapping_matches_clockwise() {
    let mut canvas = Canvas::new(3, 2, Rgba::TRANSPARENT).unwrap();
    let pixel = |x: u32, y: u32| {
        Rgba::rgba(
            (10 + x * 20) as u8,
            (30 + y * 40) as u8,
            (x + y) as u8,
            (50 + x * 3 + y * 5) as u8,
        )
    };
    for y in 0..2 {
        for x in 0..3 {
            canvas.put_pixel(x, y, pixel(x, y));
        }
    }

    let rot0 = Rotation::Deg0.apply(&canvas);
    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(rot0.get(x, y), Some(pixel(x, y)));
        }
    }

    let rot90 = Rotation::Deg90.apply(&canvas);
    assert_eq!((rot90.width(), rot90.height()), (2, 3));
    for x in 0..2 {
        for y in 0..3 {
            assert_eq!(rot90.get(x, y), Some(pixel(y, 1 - x)));
        }
    }

    let rot180 = Rotation::Deg180.apply(&canvas);
    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(rot180.get(x, y), Some(pixel(2 - x, 1 - y)));
        }
    }

    let rot270 = Rotation::Deg270.apply(&canvas);
    assert_eq!((rot270.width(), rot270.height()), (2, 3));
    for x in 0..2 {
        for y in 0..3 {
            assert_eq!(rot270.get(x, y), Some(pixel(2 - y, x)));
        }
    }

    assert_eq!(Rotation::Deg90.apply(&rot90), rot180);
    let mut four = canvas.clone();
    for _ in 0..4 {
        four = Rotation::Deg90.apply(&four);
    }
    assert_eq!(four, canvas);
}

#[test]
fn rotation_rejects_invalid_degrees() {
    let error = Rotation::from_degrees(45).unwrap_err();
    assert_eq!(error, GfxError::InvalidRotation(45));
    assert_eq!(
        error.to_string(),
        "invalid rotation: 45 (expected 0, 90, 180, or 270)"
    );
    assert_eq!(Rotation::from_degrees(0).unwrap().degrees(), 0);
    assert_eq!(Rotation::from_degrees(90).unwrap().degrees(), 90);
    assert_eq!(Rotation::from_degrees(180).unwrap().degrees(), 180);
    assert_eq!(Rotation::from_degrees(270).unwrap().degrees(), 270);
}

#[test]
fn rgb565_reference_vectors_and_le_bytes() {
    assert_eq!(rgba_to_rgb565(Rgba::rgb(255, 0, 0)), 0xF800);
    assert_eq!(rgba_to_rgb565(Rgba::rgb(0, 255, 0)), 0x07E0);
    assert_eq!(rgba_to_rgb565(Rgba::rgb(0, 0, 255)), 0x001F);
    assert_eq!(rgba_to_rgb565(Rgba::rgb(255, 255, 255)), 0xFFFF);
    assert_eq!(rgba_to_rgb565(Rgba::rgb(0, 0, 0)), 0x0000);
    assert_eq!(rgb565_to_rgba(0xF800), Rgba::rgb(255, 0, 0));
    assert_eq!(rgb565_to_rgba(0x07E0), Rgba::rgb(0, 255, 0));
    assert_eq!(rgb565_to_rgba(0x001F), Rgba::rgb(0, 0, 255));
    assert_eq!(rgb565_to_rgba(0xFFFF), Rgba::rgb(255, 255, 255));
    assert_eq!(rgb565_to_rgba(0x0000), Rgba::rgb(0, 0, 0));

    let one = |pixel: u16| Rgb565Frame {
        width: 1,
        height: 1,
        pixels: vec![pixel],
    };
    assert_eq!(one(0xF800).as_le_bytes(), vec![0x00, 0xF8]);
    assert_eq!(one(0x07E0).as_le_bytes(), vec![0xE0, 0x07]);
    assert_eq!(one(0x001F).as_le_bytes(), vec![0x1F, 0x00]);
}

#[test]
fn from_canvas_rotates_then_converts() {
    let mut canvas = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    canvas.put_pixel(10, 20, Rgba::rgb(255, 0, 0));
    canvas.put_pixel(100, 200, Rgba::rgb(0, 255, 0));
    canvas.put_pixel(479, 319, Rgba::rgb(0, 0, 255));
    let frame = Rgb565Frame::from_canvas(&canvas, Rotation::Deg90);
    assert_eq!(frame.width, 320);
    assert_eq!(frame.height, 480);
    assert_eq!(frame.pixel(299, 10), Some(0xF800));
    assert_eq!(frame.pixel(119, 100), Some(0x07E0));
    assert_eq!(frame.pixel(0, 479), Some(0x001F));
    assert_eq!(frame.pixel(0, 0), Some(0x0000));
}

#[test]
fn frame_le_bytes_roundtrip_and_length_error() {
    let frame = Rgb565Frame {
        width: 2,
        height: 2,
        pixels: vec![0x1234, 0xABCD, 0x00FF, 0xF800],
    };
    let bytes = frame.as_le_bytes();
    assert_eq!(bytes, vec![0x34, 0x12, 0xCD, 0xAB, 0xFF, 0x00, 0x00, 0xF8]);
    assert_eq!(Rgb565Frame::from_le_bytes(2, 2, &bytes).unwrap(), frame);

    let error = Rgb565Frame::from_le_bytes(2, 2, &bytes[..7]).unwrap_err();
    assert_eq!(
        error,
        GfxError::InvalidFrame {
            expected: 8,
            got: 7
        }
    );
    assert_eq!(
        error.to_string(),
        "rgb565 frame length mismatch: expected 8, got 7"
    );
}

#[test]
fn png_export_and_read_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("pattern.png");
    let mut pattern = Canvas::new(8, 4, Rgba::rgb(0, 0, 0)).unwrap();
    for y in 0..4 {
        for x in 0..8 {
            pattern.put_pixel(
                x,
                y,
                Rgba::rgb(
                    (x * 31 + y * 11) as u8,
                    (y * 53 + x * 7) as u8,
                    (x * y * 13) as u8,
                ),
            );
        }
    }
    write_png(&path, &pattern).unwrap();
    let read = read_png(&path).unwrap();
    assert_eq!(read.width(), 8);
    assert_eq!(read.height(), 4);
    assert_eq!(read.pixels(), pattern.pixels());

    let sample_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target")
        .join("test-output")
        .join("gfx_sample.png");
    fs::create_dir_all(sample_path.parent().unwrap()).unwrap();
    let mut sample = Canvas::new(480, 320, Rgba::rgb(16, 16, 24)).unwrap();
    sample.fill_rect(0, 0, 240, 160, Rgba::rgb(220, 40, 40));
    sample.fill_rect(240, 0, 240, 160, Rgba::rgb(40, 200, 80));
    sample.fill_rect(0, 160, 240, 160, Rgba::rgb(40, 80, 220));
    sample.fill_rect(240, 160, 240, 160, Rgba::rgb(240, 220, 40));
    write_png(&sample_path, &sample).unwrap();
    assert!(sample_path.exists());
}
