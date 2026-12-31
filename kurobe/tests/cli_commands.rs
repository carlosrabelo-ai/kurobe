use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use kurobe::config::load::builtin_config_yaml;
use kurobe::config::pages::builtin_pages_yaml;
use kurobe::demo::{DemoFrame, DemoOptions, run_demo};
use kurobe::gfx::png::read_png;

#[test]
fn demo_run_demo_library_writes_frames_and_respects_stop() {
    let directory = tempfile::tempdir().unwrap();
    let config_dir = directory.path().join("config");
    let out_dir = directory.path().join("out");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config.yaml"), builtin_config_yaml()).unwrap();
    fs::write(config_dir.join("pages.yaml"), builtin_pages_yaml()).unwrap();

    let options = DemoOptions {
        config_dir: config_dir.clone(),
        out_dir: out_dir.clone(),
        frames: 3,
        interval_ms: 10,
        rotate: Some(0),
        theme: None,
    };
    let mut warnings = Vec::new();
    let mut frames: Vec<DemoFrame> = Vec::new();
    run_demo(
        &options,
        &|| false,
        &mut |warning| warnings.push(warning.to_string()),
        &mut |frame| frames.push(frame),
    )
    .unwrap();

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let expected = [
        (1, "overview", "frame-000001-overview.png"),
        (2, "cpu", "frame-000002-cpu.png"),
        (3, "gpu", "frame-000003-gpu.png"),
    ];
    assert_eq!(frames.len(), 3);
    for (frame, (number, page_id, filename)) in frames.iter().zip(expected.iter()) {
        assert_eq!(frame.number, *number);
        assert_eq!(frame.page_id, *page_id);
        assert_eq!(frame.path, out_dir.join(filename));
        let decoded = read_png(&frame.path).unwrap();
        assert_eq!(decoded.width(), 480);
        assert_eq!(decoded.height(), 320);
    }

    let stop_out = directory.path().join("stop-out");
    let stop_flag = AtomicBool::new(false);
    let stop_options = DemoOptions {
        config_dir,
        out_dir: stop_out.clone(),
        frames: 0,
        interval_ms: 10,
        rotate: Some(0),
        theme: None,
    };
    let mut stop_warnings = Vec::new();
    let mut stop_frames = Vec::new();
    run_demo(
        &stop_options,
        &|| stop_flag.load(Ordering::Relaxed),
        &mut |warning| stop_warnings.push(warning.to_string()),
        &mut |frame| {
            stop_frames.push(frame);
            if stop_frames.len() >= 2 {
                stop_flag.store(true, Ordering::Relaxed);
            }
        },
    )
    .unwrap();

    assert!(
        stop_warnings.is_empty(),
        "unexpected warnings: {stop_warnings:?}"
    );
    assert_eq!(stop_frames.len(), 2);
    assert_eq!(stop_frames[0].page_id, "overview");
    assert_eq!(stop_frames[1].page_id, "cpu");
    assert!(stop_out.join("frame-000001-overview.png").exists());
    assert!(stop_out.join("frame-000002-cpu.png").exists());
}
