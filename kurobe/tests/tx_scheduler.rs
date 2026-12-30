use kurobe::gfx::diff::Rect;
use kurobe::tx::scheduler::{
    SlowConfig, TxConfig, TxMode, latency_estimate, rect_bytes, wire_bytes,
};

#[test]
fn tx_config_defaults_match_documented_values() {
    let config = TxConfig::default();
    assert_eq!(config.budget_bytes, 0);
    assert_eq!(config.tile_px, 2);
    assert_eq!(config.merge_gap_px, 4);
    assert_eq!(config.max_block_px, 12_800);
    assert_eq!(config.bulk_px, 6_000);
    assert_eq!(config.refresh_band_px, 8);
    assert_eq!(config.band_budget_bytes, 24_000);
    assert_eq!(config.mode, TxMode::Normal);
    assert_eq!(
        config.slow,
        SlowConfig {
            noncritical_s: 10.0,
            band_every: 5,
            rotate_s: 30,
        }
    );
}

#[test]
fn byte_accounting_and_latency() {
    let rect = Rect {
        x: 0,
        y: 0,
        w: 10,
        h: 10,
    };
    assert_eq!(rect_bytes(rect), 200);
    assert_eq!(wire_bytes(rect), 206);
    assert_eq!(latency_estimate(165_000), 1.0);
    assert_eq!(latency_estimate(0), 0.0);
}

#[test]
fn effective_budget_normal_slow_and_min() {
    assert_eq!(TxConfig::default().effective_budget(), 0);
    assert_eq!(
        TxConfig {
            mode: TxMode::Slow,
            ..TxConfig::default()
        }
        .effective_budget(),
        40_960
    );
    assert_eq!(
        TxConfig {
            budget_bytes: 500,
            ..TxConfig::default()
        }
        .effective_budget(),
        1024
    );
    assert_eq!(
        TxConfig {
            budget_bytes: 40_960,
            ..TxConfig::default()
        }
        .effective_budget(),
        40_960
    );
    assert_eq!(
        TxConfig {
            budget_bytes: 65_536,
            ..TxConfig::default()
        }
        .effective_budget(),
        65_536
    );
}
