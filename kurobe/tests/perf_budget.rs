use std::hint::black_box;
use std::time::Instant;

use kurobe::gfx::canvas::{Canvas, Rgba};
use kurobe::gfx::rgb565::Rgb565Frame;
use kurobe::gfx::rotate::Rotation;

#[test]
#[ignore]
fn bench_rgb565_conversion() {
    let mut canvas = Canvas::new(480, 320, Rgba::rgb(16, 16, 24)).unwrap();
    canvas.fill_rect(0, 0, 240, 160, Rgba::rgb(220, 40, 40));
    canvas.fill_rect(240, 0, 240, 160, Rgba::rgb(40, 200, 80));
    canvas.fill_rect(0, 160, 240, 160, Rgba::rgb(40, 80, 220));
    canvas.fill_rect(240, 160, 240, 160, Rgba::rgb(240, 220, 40));
    let iterations = 100u32;
    let start = Instant::now();
    for _ in 0..iterations {
        let frame = Rgb565Frame::from_canvas(black_box(&canvas), Rotation::Deg0);
        black_box(frame);
    }
    let elapsed = start.elapsed();
    let average_nanoseconds = elapsed.as_nanos() as f64 / f64::from(iterations);
    println!("bench_rgb565_conversion: {average_nanoseconds:.1} ns per 480x320 conversion");
    assert!(average_nanoseconds.is_finite() && average_nanoseconds > 0.0);
}
