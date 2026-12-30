use std::hint::black_box;
use std::time::Instant;

use kurobe::config::model::{AlertTint, LayoutConfig};
use kurobe::config::pages::builtin_pages;
use kurobe::gfx::canvas::{Canvas, Rgba};
use kurobe::gfx::diff::{DiffConfig, diff_rects};
use kurobe::gfx::rgb565::Rgb565Frame;
use kurobe::gfx::rotate::Rotation;
use kurobe::render::alert::AlertTinter;
use kurobe::render::pages::{ImageCache, render_page};
use kurobe::render::theme::Theme;
use kurobe::sensors::mock::mock_snapshot;
use kurobe::tx::scheduler::{SchedulerState, TxConfig, plan_cycle};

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

fn scattered_dirty_pair() -> (Rgb565Frame, Rgb565Frame) {
    let width = 320u16;
    let height = 480u16;
    let prev = Rgb565Frame {
        width,
        height,
        pixels: vec![0; usize::from(width) * usize::from(height)],
    };
    let mut cur = prev.clone();
    for ty in 0..6u32 {
        for tx in 0..6u32 {
            let x = 10 + tx * 50;
            let y = 10 + ty * 70;
            cur.pixels[(y * 320 + x) as usize] = 0xF800;
        }
    }
    (prev, cur)
}

#[test]
#[ignore]
fn bench_dirty_diff() {
    let (prev, cur) = scattered_dirty_pair();
    let config = DiffConfig::default();
    let iterations = 100u32;
    let start = Instant::now();
    for _ in 0..iterations {
        let rects = diff_rects(black_box(&prev), black_box(&cur), black_box(&config)).unwrap();
        black_box(rects);
    }
    let elapsed = start.elapsed();
    let average_nanoseconds = elapsed.as_nanos() as f64 / f64::from(iterations);
    println!("bench_dirty_diff: {average_nanoseconds:.1} ns per diff");
    assert!(average_nanoseconds.is_finite() && average_nanoseconds > 0.0);
}

#[test]
#[ignore]
fn bench_scheduler_cycle() {
    let width = 320u16;
    let height = 480u16;
    let pixel_count = usize::from(width) * usize::from(height);
    let prev = Rgb565Frame {
        width,
        height,
        pixels: vec![0; pixel_count],
    };
    let desired = Rgb565Frame {
        width,
        height,
        pixels: vec![0xF800; pixel_count],
    };
    let cfg = TxConfig {
        budget_bytes: 1024,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(cfg.refresh_band_px);
    let iterations = 1_000u32;
    let start = Instant::now();
    for _ in 0..iterations {
        let plan = plan_cycle(
            Some(black_box(&prev)),
            black_box(&desired),
            black_box(&cfg),
            &mut state,
            false,
        )
        .unwrap();
        black_box(plan);
    }
    let elapsed = start.elapsed();
    let average_nanoseconds = elapsed.as_nanos() as f64 / f64::from(iterations);
    println!("bench_scheduler_cycle: {average_nanoseconds:.1} ns per cycle");
    assert!(average_nanoseconds.is_finite() && average_nanoseconds > 0.0);
}

#[test]
#[ignore]
fn bench_render_frame() {
    let pages = builtin_pages();
    let overview = pages
        .pages
        .iter()
        .find(|page| page.id == "overview")
        .unwrap();
    let snapshot = mock_snapshot(0);
    let theme = Theme::default();
    let layout = LayoutConfig::default();
    let tint = AlertTinter::new().update(&snapshot, &AlertTint::default(), 10.0);
    let mut images = ImageCache::new();
    let iterations = 100u32;
    let start = Instant::now();
    for _ in 0..iterations {
        let canvas = render_page(
            black_box(overview),
            black_box(&snapshot),
            black_box(&theme),
            black_box(&layout),
            black_box(&tint),
            &mut images,
        );
        black_box(canvas);
    }
    let elapsed = start.elapsed();
    let average_nanoseconds = elapsed.as_nanos() as f64 / f64::from(iterations);
    println!("bench_render_frame: {average_nanoseconds:.1} ns per frame");
    assert!(average_nanoseconds.is_finite() && average_nanoseconds > 0.0);
}
