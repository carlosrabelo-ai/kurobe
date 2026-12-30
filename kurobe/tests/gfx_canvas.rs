use kurobe::gfx::canvas::{Canvas, GfxError, Rgba};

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
