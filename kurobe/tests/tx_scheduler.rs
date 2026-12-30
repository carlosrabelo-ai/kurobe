use kurobe::gfx::diff::Rect;
use kurobe::tx::builder::{blocks_for, blocks_for_unlimited, full_frame_blocks};
use kurobe::tx::scheduler::{
    Block, Priority, SlowConfig, TxConfig, TxMode, latency_estimate, rect_bytes, split_to_fit,
    take, wire_bytes,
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

#[test]
fn split_to_fit_respects_budget_and_covers_rect() {
    let rect = Rect {
        x: 0,
        y: 0,
        w: 320,
        h: 40,
    };
    let blocks = split_to_fit(rect, 1024);
    assert_eq!(blocks.len(), 40);
    for (index, block) in blocks.iter().enumerate() {
        assert_eq!(
            *block,
            Rect {
                x: 0,
                y: index as u32,
                w: 320,
                h: 1
            }
        );
        assert!(wire_bytes(*block) <= 1024);
    }
    assert_eq!(
        blocks.iter().map(|block| block.area()).sum::<u32>(),
        rect.area()
    );

    let blocks = split_to_fit(rect, 1500);
    assert_eq!(blocks.len(), 20);
    for (index, block) in blocks.iter().enumerate() {
        assert_eq!(
            *block,
            Rect {
                x: 0,
                y: index as u32 * 2,
                w: 320,
                h: 2
            }
        );
        assert!(wire_bytes(*block) <= 1500);
    }

    let small = Rect {
        x: 0,
        y: 0,
        w: 100,
        h: 50,
    };
    let blocks = split_to_fit(small, 1024);
    assert_eq!(blocks.len(), 10);
    for (index, block) in blocks.iter().enumerate() {
        assert_eq!(
            *block,
            Rect {
                x: 0,
                y: index as u32 * 5,
                w: 100,
                h: 5
            }
        );
        assert!(wire_bytes(*block) <= 1024);
    }
    assert_eq!(
        blocks.iter().map(|block| block.area()).sum::<u32>(),
        small.area()
    );

    let wide = Rect {
        x: 0,
        y: 0,
        w: 600,
        h: 2,
    };
    let blocks = split_to_fit(wide, 1024);
    assert_eq!(
        blocks,
        vec![
            Rect {
                x: 0,
                y: 0,
                w: 509,
                h: 1
            },
            Rect {
                x: 509,
                y: 0,
                w: 91,
                h: 1
            },
            Rect {
                x: 0,
                y: 1,
                w: 509,
                h: 1
            },
            Rect {
                x: 509,
                y: 1,
                w: 91,
                h: 1
            }
        ]
    );
    assert!(blocks.iter().all(|block| wire_bytes(*block) <= 1024));
    assert_eq!(
        blocks.iter().map(|block| block.area()).sum::<u32>(),
        wide.area()
    );

    assert!(
        split_to_fit(
            Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 6
            },
            1024
        )
        .is_empty()
    );
    let rect = Rect {
        x: 5,
        y: 5,
        w: 10,
        h: 20,
    };
    assert_eq!(split_to_fit(rect, 0), vec![rect]);
}

fn block(priority: Priority, rect: Rect) -> Block {
    Block { priority, rect }
}

#[test]
fn take_enforces_budget_and_preserves_order() {
    let blocks = vec![
        block(
            Priority::Data,
            Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 2,
            },
        ),
        block(
            Priority::Bulk,
            Rect {
                x: 0,
                y: 2,
                w: 100,
                h: 3,
            },
        ),
        block(
            Priority::Healing,
            Rect {
                x: 0,
                y: 5,
                w: 10,
                h: 1,
            },
        ),
        block(
            Priority::Data,
            Rect {
                x: 0,
                y: 6,
                w: 10,
                h: 1,
            },
        ),
    ];
    let (chosen, rest) = take(blocks.clone(), 1024);
    assert_eq!(chosen, blocks[..2].to_vec());
    assert_eq!(rest, blocks[2..].to_vec());
    let chosen_bytes: usize = chosen.iter().map(|item| wire_bytes(item.rect)).sum();
    assert!(chosen_bytes <= 1024);
}

#[test]
fn take_splits_front_block_larger_than_budget() {
    let big = block(
        Priority::Bulk,
        Rect {
            x: 10,
            y: 20,
            w: 320,
            h: 4,
        },
    );
    let (chosen, rest) = take(vec![big], 1024);
    assert_eq!(chosen.len(), 1);
    assert_eq!(
        chosen[0],
        block(
            Priority::Bulk,
            Rect {
                x: 10,
                y: 20,
                w: 320,
                h: 1
            }
        )
    );
    assert!(chosen.iter().all(|item| wire_bytes(item.rect) <= 1024));
    assert_eq!(
        rest,
        vec![
            block(
                Priority::Bulk,
                Rect {
                    x: 10,
                    y: 21,
                    w: 320,
                    h: 1
                }
            ),
            block(
                Priority::Bulk,
                Rect {
                    x: 10,
                    y: 22,
                    w: 320,
                    h: 1
                }
            ),
            block(
                Priority::Bulk,
                Rect {
                    x: 10,
                    y: 23,
                    w: 320,
                    h: 1
                }
            )
        ]
    );
}

#[test]
fn take_stops_at_first_block_that_does_not_fit_remaining_budget() {
    let blocks = vec![
        block(
            Priority::Data,
            Rect {
                x: 0,
                y: 0,
                w: 397,
                h: 1,
            },
        ),
        block(
            Priority::Data,
            Rect {
                x: 0,
                y: 1,
                w: 397,
                h: 1,
            },
        ),
        block(
            Priority::Data,
            Rect {
                x: 0,
                y: 2,
                w: 47,
                h: 1,
            },
        ),
    ];
    assert_eq!(wire_bytes(blocks[0].rect), 800);
    assert_eq!(wire_bytes(blocks[1].rect), 800);
    assert_eq!(wire_bytes(blocks[2].rect), 100);
    let (chosen, rest) = take(blocks.clone(), 1024);
    assert_eq!(chosen, vec![blocks[0]]);
    assert_eq!(rest, vec![blocks[1], blocks[2]]);
}

#[test]
fn take_unlimited_returns_all_blocks() {
    let blocks = vec![
        block(
            Priority::Data,
            Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 2,
            },
        ),
        block(
            Priority::Bulk,
            Rect {
                x: 0,
                y: 2,
                w: 100,
                h: 3,
            },
        ),
    ];
    let (chosen, rest) = take(blocks.clone(), 0);
    assert_eq!(chosen, blocks);
    assert!(rest.is_empty());
}

#[test]
fn blocks_for_orders_data_then_bulk_smallest_first() {
    let data = vec![
        Rect {
            x: 5,
            y: 20,
            w: 10,
            h: 2,
        },
        Rect {
            x: 2,
            y: 3,
            w: 8,
            h: 1,
        },
    ];
    let bulk = vec![
        Rect {
            x: 0,
            y: 5,
            w: 6,
            h: 2,
        },
        Rect {
            x: 10,
            y: 1,
            w: 2,
            h: 2,
        },
        Rect {
            x: 20,
            y: 1,
            w: 4,
            h: 2,
        },
    ];
    let blocks = blocks_for(&data, &bulk, 1000);
    assert_eq!(
        blocks,
        vec![
            block(
                Priority::Data,
                Rect {
                    x: 2,
                    y: 3,
                    w: 8,
                    h: 1
                }
            ),
            block(
                Priority::Data,
                Rect {
                    x: 5,
                    y: 20,
                    w: 10,
                    h: 2
                }
            ),
            block(
                Priority::Bulk,
                Rect {
                    x: 10,
                    y: 1,
                    w: 2,
                    h: 2
                }
            ),
            block(
                Priority::Bulk,
                Rect {
                    x: 20,
                    y: 1,
                    w: 4,
                    h: 2
                }
            ),
            block(
                Priority::Bulk,
                Rect {
                    x: 0,
                    y: 5,
                    w: 6,
                    h: 2
                }
            ),
        ]
    );
}

#[test]
fn blocks_for_unlimited_all_data_sorted() {
    let rects = vec![
        Rect {
            x: 5,
            y: 7,
            w: 10,
            h: 2,
        },
        Rect {
            x: 3,
            y: 1,
            w: 4,
            h: 4,
        },
    ];
    let blocks = blocks_for_unlimited(&rects, 100_000);
    assert_eq!(
        blocks,
        vec![
            block(
                Priority::Data,
                Rect {
                    x: 3,
                    y: 1,
                    w: 4,
                    h: 4
                }
            ),
            block(
                Priority::Data,
                Rect {
                    x: 5,
                    y: 7,
                    w: 10,
                    h: 2
                }
            ),
        ]
    );
}

#[test]
fn full_frame_blocks_default_is_twelve_critical_blocks() {
    let blocks = full_frame_blocks(320, 480, 12_800);
    assert_eq!(blocks.len(), 12);
    let mut pixels = 0u32;
    for (index, item) in blocks.iter().enumerate() {
        assert_eq!(item.priority, Priority::Critical);
        assert_eq!(
            item.rect,
            Rect {
                x: 0,
                y: index as u32 * 40,
                w: 320,
                h: 40
            }
        );
        pixels += item.rect.area();
    }
    assert_eq!(pixels, 153_600);
}
