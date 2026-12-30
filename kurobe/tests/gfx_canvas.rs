use kurobe::gfx::canvas::{Canvas, GfxError, Rgba};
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
