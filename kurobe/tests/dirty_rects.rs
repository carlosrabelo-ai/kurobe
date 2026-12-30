use kurobe::gfx::diff::{DiffConfig, DiffError, Rect, TileMask, changed_tiles};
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
