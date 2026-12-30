use kurobe::gfx::diff::{
    DiffConfig, DiffError, HealingBand, Rect, TileMask, changed_tiles, diff_classes, diff_rects,
    split_rect,
};
use kurobe::gfx::rgb565::Rgb565Frame;

fn frame(width: u16, height: u16, fill: u16) -> Rgb565Frame {
    Rgb565Frame {
        width,
        height,
        pixels: vec![fill; usize::from(width) * usize::from(height)],
    }
}

#[test]
fn frame_size_mismatch_errors() {
    let prev = frame(8, 4, 0);
    let cur = frame(4, 8, 0);
    let error = changed_tiles(&prev, &cur, 2).unwrap_err();
    assert_eq!(
        error,
        DiffError::FrameSizeMismatch {
            prev_w: 8,
            prev_h: 4,
            cur_w: 4,
            cur_h: 8,
        }
    );
    assert_eq!(error.to_string(), "frame dimensions differ: 8x4 != 4x8");
}

#[test]
fn tile_must_divide_frame() {
    let prev = frame(8, 8, 0);
    let cur = frame(8, 8, 0);
    let error = changed_tiles(&prev, &cur, 3).unwrap_err();
    assert_eq!(
        error,
        DiffError::TileNotDivisible {
            tile: 3,
            width: 8,
            height: 8,
        }
    );
    assert_eq!(error.to_string(), "tile 3 does not divide frame 8x8");
}

#[test]
fn changed_tiles_masks_tiles_row_major() {
    let prev = frame(4, 4, 0);
    let mut cur = frame(4, 4, 0);
    cur.pixels[3 * 4 + 3] = 1;
    let mask = changed_tiles(&prev, &cur, 2).unwrap();
    assert_eq!(
        mask,
        TileMask {
            cols: 2,
            rows: 2,
            tiles: vec![false, false, false, true],
        }
    );
}

#[test]
fn diff_config_defaults_match_documented_values() {
    let config = DiffConfig::default();
    assert_eq!(config.tile_px, 2);
    assert_eq!(config.merge_gap_px, 4);
    assert_eq!(config.max_block_px, 12_800);
    assert_eq!(config.bulk_px, 6_000);
    assert_eq!(config.refresh_band_px, 8);
    assert_eq!(config.band_budget_bytes, 24_000);
    assert!(config.validate_panel().is_ok());
}

#[test]
fn diff_config_validate_panel_constraints() {
    let error = DiffConfig {
        tile_px: 3,
        ..DiffConfig::default()
    }
    .validate_panel()
    .unwrap_err();
    assert_eq!(
        error,
        DiffError::TileNotDivisible {
            tile: 3,
            width: 320,
            height: 480,
        }
    );
    assert_eq!(error.to_string(), "tile 3 does not divide frame 320x480");

    let error = DiffConfig {
        merge_gap_px: 41,
        ..DiffConfig::default()
    }
    .validate_panel()
    .unwrap_err();
    assert_eq!(error, DiffError::MergeGapOutOfRange { value: 41 });
    assert_eq!(
        error.to_string(),
        "display.merge_gap: 41 is out of range (0..40)"
    );

    let error = DiffConfig {
        max_block_px: 100,
        ..DiffConfig::default()
    }
    .validate_panel()
    .unwrap_err();
    assert_eq!(error, DiffError::MaxBlockPxOutOfRange { value: 100 });
    assert_eq!(
        error.to_string(),
        "display.max_block_px: 100 is out of range (320..51200)"
    );

    let error = DiffConfig {
        bulk_px: 0,
        ..DiffConfig::default()
    }
    .validate_panel()
    .unwrap_err();
    assert_eq!(error, DiffError::BulkPxOutOfRange { value: 0 });
    assert_eq!(
        error.to_string(),
        "display.bulk_px: 0 is out of range (1..153600)"
    );

    let error = DiffConfig {
        refresh_band_px: 481,
        ..DiffConfig::default()
    }
    .validate_panel()
    .unwrap_err();
    assert_eq!(error, DiffError::RefreshBandOutOfRange { value: 481 });
    assert_eq!(
        error.to_string(),
        "display.refresh_band: 481 is out of range (0..480)"
    );
}

#[test]
fn rect_byte_accounting() {
    let rect = Rect {
        x: 0,
        y: 0,
        w: 10,
        h: 10,
    };
    assert_eq!(rect.area(), 100);
    assert_eq!(rect.pixel_count(), 100);
    assert_eq!(rect.payload_bytes(), 200);
    assert_eq!(rect.wire_bytes(), 206);
}

#[test]
fn single_changed_pixel_produces_trimmed_one_by_one_rect() {
    let prev = frame(320, 480, 0);
    let mut cur = prev.clone();
    cur.pixels[20 * 320 + 10] = 0xF800;
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![Rect {
            x: 10,
            y: 20,
            w: 1,
            h: 1
        }]
    );
}

#[test]
fn horizontal_gap_within_merge_gap_merges() {
    let prev = frame(20, 10, 0);
    let mut cur = prev.clone();
    cur.pixels[4 * 20 + 2] = 1;
    cur.pixels[4 * 20 + 7] = 1;
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![Rect {
            x: 2,
            y: 4,
            w: 6,
            h: 1
        }]
    );

    let prev = frame(20, 10, 0);
    let mut cur = prev.clone();
    cur.pixels[4 * 20 + 2] = 1;
    cur.pixels[4 * 20 + 12] = 1;
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![
            Rect {
                x: 2,
                y: 4,
                w: 1,
                h: 1
            },
            Rect {
                x: 12,
                y: 4,
                w: 1,
                h: 1
            }
        ]
    );
}

#[test]
fn identical_spans_merge_vertically() {
    let prev = frame(20, 8, 0);
    let mut cur = prev.clone();
    cur.pixels[2] = 1;
    cur.pixels[2 * 20 + 2] = 1;
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![Rect {
            x: 2,
            y: 0,
            w: 1,
            h: 3
        }]
    );

    let prev = frame(20, 8, 0);
    let mut cur = prev.clone();
    cur.pixels[2] = 1;
    cur.pixels[2 * 20 + 4] = 1;
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![
            Rect {
                x: 2,
                y: 0,
                w: 1,
                h: 1
            },
            Rect {
                x: 4,
                y: 2,
                w: 1,
                h: 1
            }
        ]
    );
}

#[test]
fn rects_are_sorted_top_to_bottom_then_left_to_right() {
    let prev = frame(64, 40, 0);
    let mut cur = prev.clone();
    for (x, y) in [(40u32, 20u32), (4, 30), (10, 20), (2, 4)] {
        cur.pixels[(y * 64 + x) as usize] = 1;
    }
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![
            Rect {
                x: 2,
                y: 4,
                w: 1,
                h: 1
            },
            Rect {
                x: 10,
                y: 20,
                w: 1,
                h: 1
            },
            Rect {
                x: 40,
                y: 20,
                w: 1,
                h: 1
            },
            Rect {
                x: 4,
                y: 30,
                w: 1,
                h: 1
            }
        ]
    );
}

#[test]
fn trims_rect_to_changed_pixel_bounding_box() {
    let prev = frame(16, 16, 0);
    let mut cur = prev.clone();
    cur.pixels[7 * 16 + 5] = 1;
    let rects = diff_rects(&prev, &cur, &DiffConfig::default()).unwrap();
    assert_eq!(
        rects,
        vec![Rect {
            x: 5,
            y: 7,
            w: 1,
            h: 1
        }]
    );
}

#[test]
fn subtle_change_is_bulk() {
    let prev = frame(16, 16, 0);
    let mut cur = prev.clone();
    cur.pixels[3 * 16 + 4] = 0x0001;
    let (data, bulk) = diff_classes(&prev, &cur, &DiffConfig::default()).unwrap();
    assert!(data.is_empty());
    assert_eq!(
        bulk,
        vec![Rect {
            x: 4,
            y: 3,
            w: 1,
            h: 1
        }]
    );
}

#[test]
fn strong_change_small_is_data_and_large_is_bulk() {
    let config = DiffConfig {
        bulk_px: 4,
        ..DiffConfig::default()
    };

    let prev = frame(16, 16, 0);
    let mut cur = prev.clone();
    for y in 0..2 {
        for x in 0..2 {
            cur.pixels[y * 16 + x] = 0xF800;
        }
    }
    let (data, bulk) = diff_classes(&prev, &cur, &config).unwrap();
    assert_eq!(
        data,
        vec![Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 2
        }]
    );
    assert!(bulk.is_empty());

    let prev = frame(32, 16, 0);
    let mut cur = prev.clone();
    for y in 0..4 {
        for x in 0..8 {
            cur.pixels[y * 32 + x] = 0xF800;
        }
    }
    let (data, bulk) = diff_classes(&prev, &cur, &config).unwrap();
    assert!(data.is_empty());
    assert_eq!(
        bulk,
        vec![Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 4
        }]
    );
}

#[test]
fn unchanged_frames_return_empty() {
    let prev = frame(16, 16, 0x1234);
    let cur = prev.clone();
    let config = DiffConfig::default();
    assert!(diff_rects(&prev, &cur, &config).unwrap().is_empty());
    let (data, bulk) = diff_classes(&prev, &cur, &config).unwrap();
    assert!(data.is_empty());
    assert!(bulk.is_empty());
}

#[test]
fn split_rect_respects_max_block_px() {
    let blocks = split_rect(
        Rect {
            x: 10,
            y: 20,
            w: 100,
            h: 100,
        },
        1000,
    );
    assert_eq!(blocks.len(), 10);
    for (index, block) in blocks.iter().enumerate() {
        assert_eq!(
            *block,
            Rect {
                x: 10,
                y: 20 + index as u32 * 10,
                w: 100,
                h: 10
            }
        );
    }

    let blocks = split_rect(
        Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 200,
        },
        400,
    );
    assert_eq!(blocks.len(), 20);
    for (index, block) in blocks.iter().enumerate() {
        assert_eq!(
            *block,
            Rect {
                x: 0,
                y: index as u32 * 10,
                w: 40,
                h: 10
            }
        );
    }

    assert!(
        split_rect(
            Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 10
            },
            400
        )
        .is_empty()
    );
    assert!(
        split_rect(
            Rect {
                x: 0,
                y: 0,
                w: 10,
                h: 0
            },
            400
        )
        .is_empty()
    );
}

#[test]
fn healing_band_cycles_full_panel() {
    let mut band = HealingBand::new(8);
    assert!(band.enabled());
    assert_eq!(band.rows(), 8);
    assert_eq!(band.current_y(), 0);
    let mut ys = Vec::new();
    for _ in 0..60 {
        let current_y = band.current_y();
        let peeked = band.peek_rect(320, 480).unwrap();
        assert_eq!(
            peeked,
            Rect {
                x: 0,
                y: current_y,
                w: 320,
                h: 8
            }
        );
        assert_eq!(band.current_y(), current_y);
        let next = band.next_rect(320, 480).unwrap();
        assert_eq!(next, peeked);
        ys.push(next.y);
    }
    let expected: Vec<u32> = (0..60).map(|index| index * 8).collect();
    assert_eq!(ys, expected);
    assert_eq!(band.current_y(), 0);
    assert_eq!(band.next_rect(320, 480).unwrap().y, 0);

    let mut disabled = HealingBand::new(0);
    assert!(!disabled.enabled());
    assert_eq!(disabled.rows(), 0);
    assert_eq!(disabled.current_y(), 0);
    assert_eq!(disabled.peek_rect(320, 480), None);
    assert_eq!(disabled.next_rect(320, 480), None);
}
