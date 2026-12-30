use std::cell::RefCell;
use std::rc::Rc;

use kurobe::display::transport::{SerialError, SerialTransport};
use kurobe::display::{Display, DisplayConfig, DisplayError};
use kurobe::gfx::diff::Rect;
use kurobe::gfx::rgb565::Rgb565Frame;
use kurobe::sensors::{
    CpuMetrics, DiskMetrics, GpuMetrics, MemoryMetrics, NetworkMetrics, ProcMetric, Snapshot,
    SystemMetrics,
};
use kurobe::tx::builder::{blocks_for, blocks_for_unlimited, full_frame_blocks};
use kurobe::tx::scheduler::{
    Block, Priority, SchedulerState, SlowConfig, TxConfig, TxMode, apply_sent_block,
    latency_estimate, plan_cycle, rect_bytes, split_to_fit, take, wire_bytes,
};
use kurobe::tx::slow::{effective_rotate_s, hold_noncritical};
use kurobe::tx::transmitter::{TransmitError, Transmitter};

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

fn frame(width: u16, height: u16, fill: u16) -> Rgb565Frame {
    Rgb565Frame {
        width,
        height,
        pixels: vec![fill; usize::from(width) * usize::from(height)],
    }
}

fn fill_rect_px(frame: &mut Rgb565Frame, rect: Rect, color: u16) {
    let width = usize::from(frame.width);
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            frame.pixels[y as usize * width + x as usize] = color;
        }
    }
}

#[test]
fn plan_first_frame_is_critical_full_refresh() {
    let desired = frame(320, 480, 0);
    let cfg = TxConfig::default();
    let mut state = SchedulerState::new(cfg.refresh_band_px);
    let plan = plan_cycle(None, &desired, &cfg, &mut state, false).unwrap();
    assert!(plan.critical);
    assert_eq!(plan.budget, 0);
    assert_eq!(plan.blocks.len(), 12);
    assert!(
        plan.blocks
            .iter()
            .all(|item| item.priority == Priority::Critical)
    );
    assert_eq!(plan.changed_payload_bytes, 307_200);
    assert_eq!(plan.pending_bytes, 0);
    assert_eq!(plan.band_rect, None);
    assert_eq!(state.critical_count, 1);
    assert_eq!(state.band.current_y(), 0);
    assert_eq!(state.band_skipped, 0);
}

#[test]
fn plan_unchanged_frame_is_empty_without_band() {
    let sent = frame(320, 480, 0);
    let desired = sent.clone();
    let cfg = TxConfig {
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(0);
    let plan = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert!(!plan.critical);
    assert!(plan.blocks.is_empty());
    assert_eq!(plan.changed_payload_bytes, 0);
    assert_eq!(plan.pending_bytes, 0);
    assert_eq!(plan.sent_wire_bytes, 0);
    assert_eq!(plan.band_rect, None);
    assert_eq!(state.cycle, 1);
    assert_eq!(state.coalesced, 0);
    assert_eq!(state.critical_count, 0);
    assert_eq!(state.band_skipped, 0);
}

#[test]
fn plan_unlimited_normal_sends_every_changed_rect() {
    let sent = frame(320, 480, 0);
    let mut desired = sent.clone();
    let region = Rect {
        x: 10,
        y: 20,
        w: 20,
        h: 20,
    };
    fill_rect_px(&mut desired, region, 0xF800);
    let cfg = TxConfig {
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(0);
    let plan = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert!(!plan.critical);
    assert_eq!(plan.budget, 0);
    assert_eq!(plan.changed_payload_bytes, 800);
    assert_eq!(plan.pending_bytes, 0);
    assert_eq!(plan.band_rect, None);
    assert_eq!(
        plan.blocks,
        vec![Block {
            priority: Priority::Data,
            rect: region
        }]
    );
}

#[test]
fn plan_budgeted_cycle_reports_chosen_and_pending_wire_bytes() {
    let sent = frame(320, 480, 0);
    let mut desired = sent.clone();
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 120,
        },
        0xF800,
    );
    let cfg = TxConfig {
        budget_bytes: 1024,
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(0);
    let plan = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert!(!plan.critical);
    assert_eq!(plan.budget, 1024);
    assert!(plan.sent_wire_bytes > 0 && plan.sent_wire_bytes <= 1024);
    assert!(plan.pending_bytes > 0);
    let chosen_wire: usize = plan.blocks.iter().map(|item| wire_bytes(item.rect)).sum();
    assert_eq!(chosen_wire, plan.sent_wire_bytes);
    assert_eq!(state.pending_bytes, plan.pending_bytes);
}

#[test]
fn plan_1024_budget_moves_at_least_one_row() {
    let sent = frame(320, 480, 0);
    let mut desired = sent.clone();
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 10,
            w: 320,
            h: 1,
        },
        0xFFFF,
    );
    let cfg = TxConfig {
        budget_bytes: 1024,
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(0);
    let plan = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert!(!plan.critical);
    assert!(plan.sent_wire_bytes > 0 && plan.sent_wire_bytes <= 1024);
    assert_eq!(plan.pending_bytes, 0);
    assert!(plan.blocks.iter().any(|item| {
        item.priority == Priority::Data
            && item.rect.y == 10
            && item.rect.w == 320
            && item.rect.h == 1
    }));
}

#[test]
fn plan_healing_band_uses_spare_budget_and_advances_cursor() {
    let sent = frame(320, 480, 0);
    let desired = sent.clone();
    let cfg = TxConfig::default();
    let mut state = SchedulerState::new(8);
    let first = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert_eq!(
        first.band_rect,
        Some(Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 8
        })
    );
    assert_eq!(first.blocks.last().unwrap().priority, Priority::Healing);
    assert_eq!(first.sent_wire_bytes, wire_bytes(first.band_rect.unwrap()));
    assert_eq!(state.band.current_y(), 8);
    let second = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert_eq!(
        second.band_rect,
        Some(Rect {
            x: 0,
            y: 8,
            w: 320,
            h: 8
        })
    );
    assert_eq!(state.band.current_y(), 16);

    let budget_cfg = TxConfig {
        budget_bytes: 1024,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(8);
    let plan = plan_cycle(Some(&sent), &desired, &budget_cfg, &mut state, false).unwrap();
    assert_eq!(plan.band_rect, None);
    assert_eq!(state.band_skipped, 1);
    assert_eq!(state.band.current_y(), 0);
}

#[test]
fn plan_healing_band_skipped_when_changes_exceed_band_budget() {
    let sent = frame(320, 480, 0);
    let mut desired = sent.clone();
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 0,
            w: 160,
            h: 240,
        },
        0xFFFF,
    );
    let cfg = TxConfig::default();
    let mut state = SchedulerState::new(cfg.refresh_band_px);
    let plan = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert_eq!(plan.band_rect, None);
    assert!(
        !plan
            .blocks
            .iter()
            .any(|item| item.priority == Priority::Healing)
    );
    assert_eq!(state.band_skipped, 1);
    assert_eq!(state.band.current_y(), 0);
}

#[test]
fn plan_slow_mode_sends_band_every_nth_cycle() {
    let sent = frame(320, 480, 0);
    let desired = sent.clone();
    let cfg = TxConfig {
        mode: TxMode::Slow,
        slow: SlowConfig {
            band_every: 5,
            ..SlowConfig::default()
        },
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(cfg.refresh_band_px);
    for cycle in 1..=10u64 {
        let plan = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
        if cycle % 5 == 0 {
            let band = plan.band_rect.expect("band included on nth cycle");
            assert_eq!(band.y, (cycle / 5 - 1) as u32 * 8);
            assert!(
                plan.blocks
                    .iter()
                    .any(|item| item.priority == Priority::Healing)
            );
        } else {
            assert_eq!(plan.band_rect, None);
            assert!(
                !plan
                    .blocks
                    .iter()
                    .any(|item| item.priority == Priority::Healing)
            );
        }
    }
    assert_eq!(state.band_skipped, 8);
}

#[test]
fn plan_critical_frame_bypasses_budget_and_clears_pending() {
    let sent = frame(320, 480, 0);
    let mut desired = sent.clone();
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 120,
        },
        0xF800,
    );
    let cfg = TxConfig {
        budget_bytes: 1024,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(cfg.refresh_band_px);
    let first = plan_cycle(Some(&sent), &desired, &cfg, &mut state, false).unwrap();
    assert!(!first.critical);
    assert!(first.pending_bytes > 0);
    let skipped_before = state.band_skipped;
    let critical = plan_cycle(Some(&sent), &desired, &cfg, &mut state, true).unwrap();
    assert!(critical.critical);
    assert_eq!(critical.budget, 0);
    assert_eq!(critical.blocks.len(), 12);
    assert_eq!(critical.pending_bytes, 0);
    assert_eq!(critical.band_rect, None);
    assert_eq!(state.coalesced, 1);
    assert_eq!(state.critical_count, 1);
    assert_eq!(state.pending_bytes, 0);
    assert_eq!(state.band_skipped, skipped_before);
    assert_eq!(state.band.current_y(), 0);
}

#[test]
fn plan_newer_frame_replaces_unsent_work() {
    let sent_zero = frame(320, 480, 0);
    let mut desired1 = sent_zero.clone();
    fill_rect_px(
        &mut desired1,
        Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 120,
        },
        0xF800,
    );
    let cfg = TxConfig {
        budget_bytes: 1024,
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let mut state = SchedulerState::new(0);
    let mut sent = sent_zero.clone();
    let first = plan_cycle(Some(&sent), &desired1, &cfg, &mut state, false).unwrap();
    assert!(first.pending_bytes > 0);
    for item in &first.blocks {
        apply_sent_block(&mut sent, &desired1, item.rect);
    }
    let mut desired2 = sent.clone();
    fill_rect_px(
        &mut desired2,
        Rect {
            x: 0,
            y: 470,
            w: 320,
            h: 1,
        },
        0xFFFF,
    );
    let second = plan_cycle(Some(&sent), &desired2, &cfg, &mut state, false).unwrap();
    assert_eq!(state.cycle, 2);
    assert_eq!(state.coalesced, 1);
    assert!(!second.critical);
    assert_eq!(second.changed_payload_bytes, 640);
    assert_eq!(second.pending_bytes, 0);
    assert_eq!(second.blocks.len(), 1);
}

#[test]
fn apply_sent_block_copies_only_rect_region() {
    let mut sent = frame(8, 8, 0);
    let desired = frame(8, 8, 0x1234);
    let rect = Rect {
        x: 2,
        y: 3,
        w: 2,
        h: 2,
    };
    apply_sent_block(&mut sent, &desired, rect);
    for y in 0..8 {
        for x in 0..8 {
            let inside = (2..4).contains(&x) && (3..5).contains(&y);
            let expected = if inside { 0x1234 } else { 0 };
            assert_eq!(sent.pixel(x, y), Some(expected));
        }
    }
}

#[derive(Default)]
struct TxMockState {
    writes: Vec<Vec<u8>>,
    write_calls: usize,
    fail_after_calls: Option<usize>,
    total_written_bytes: usize,
}

struct TxMock {
    state: Rc<RefCell<TxMockState>>,
}

impl TxMock {
    fn new() -> (Self, Rc<RefCell<TxMockState>>) {
        let state = Rc::new(RefCell::new(TxMockState::default()));
        (
            Self {
                state: Rc::clone(&state),
            },
            state,
        )
    }
}

impl SerialTransport for TxMock {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError> {
        let mut state = self.state.borrow_mut();
        if let Some(limit) = state.fail_after_calls
            && state.write_calls >= limit
        {
            return Err(SerialError::Io("link down".to_string()));
        }
        state.writes.push(buf.to_vec());
        state.write_calls += 1;
        state.total_written_bytes += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<(), SerialError> {
        Ok(())
    }

    fn reset_input(&mut self) -> Result<(), SerialError> {
        Ok(())
    }

    fn read_timeout(&mut self, _timeout: std::time::Duration) -> Result<Vec<u8>, SerialError> {
        Ok(Vec::new())
    }
}

fn tx_display(mock: TxMock) -> Display<TxMock> {
    Display::new(
        mock,
        DisplayConfig {
            delays: false,
            ..DisplayConfig::default()
        },
        false,
    )
}

#[test]
fn transmitter_connect_and_first_cycle_sends_full_frame() {
    let (mock, state) = TxMock::new();
    let mut transmitter = Transmitter::connect(tx_display(mock), 50).unwrap();
    assert!(transmitter.is_connected());
    let mut desired = frame(320, 480, 0);
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 40,
        },
        0xF800,
    );
    transmitter.submit_frame(desired, false);
    let stats = transmitter.run_cycle(&TxConfig::default()).unwrap();
    assert_eq!(stats.budget, 0);
    assert_eq!(stats.critical, 1);
    assert_eq!(stats.cycles, 1);
    assert_eq!(stats.rects, 12);
    assert_eq!(stats.payload_bytes, 307_200);
    assert_eq!(stats.sent_wire_bytes, 307_272);
    assert_eq!(stats.pending_bytes, 0);

    let state = state.borrow();
    assert_eq!(state.writes.len(), 4 + 24);
    let total: usize = state.writes[4..].iter().map(|write| write.len()).sum();
    assert_eq!(total, 307_272);
    for pair in state.writes[4..].chunks(2) {
        assert_eq!(pair[0].len(), 6);
        assert_eq!(pair[0][5], 197);
        assert_eq!(pair[1].len(), 320 * 40 * 2);
    }
}

#[test]
fn transmitter_budget_never_exceeded_on_mock_serial() {
    let (mock, state) = TxMock::new();
    let mut transmitter = Transmitter::connect(tx_display(mock), 50).unwrap();
    transmitter.submit_frame(frame(320, 480, 0), false);
    let first = transmitter.run_cycle(&TxConfig::default()).unwrap();
    assert_eq!(first.critical, 1);

    let mut desired = frame(320, 480, 0);
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 20,
        },
        0xF800,
    );
    transmitter.submit_frame(desired, false);
    let cfg = TxConfig {
        budget_bytes: 1024,
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let mut pending = usize::MAX;
    let mut final_stats = None;
    for _ in 0..30 {
        let before = state.borrow().total_written_bytes;
        let stats = transmitter.run_cycle(&cfg).unwrap();
        let after = state.borrow().total_written_bytes;
        assert!(after - before <= 1024);
        assert!(stats.used_ratio.unwrap() <= 1.0);
        assert!(stats.pending_bytes <= pending);
        pending = stats.pending_bytes;
        final_stats = Some(stats);
        if pending == 0 {
            break;
        }
    }
    assert_eq!(pending, 0);
    assert!(final_stats.unwrap().cycles >= 2);

    let before = state.borrow().total_written_bytes;
    let idle = transmitter.run_cycle(&cfg).unwrap();
    let after = state.borrow().total_written_bytes;
    assert_eq!(after - before, 0);
    assert_eq!(idle.sent_wire_bytes, 0);
    assert_eq!(idle.pending_bytes, 0);
}

#[test]
fn transmitter_link_loss_clears_sent_and_sets_needs_flood() {
    let (mock, state) = TxMock::new();
    state.borrow_mut().fail_after_calls = Some(4);
    let mut transmitter = Transmitter::connect(tx_display(mock), 50).unwrap();
    transmitter.submit_frame(frame(320, 480, 0), false);
    let error = transmitter.run_cycle(&TxConfig::default()).unwrap_err();
    assert!(
        matches!(error, TransmitError::Display(DisplayError::LinkLost(_))),
        "unexpected error: {error:?}"
    );
    assert!(!transmitter.is_connected());
    assert!(transmitter.needs_flood());
    assert!(transmitter.screen_off().is_err());
    let error = transmitter.run_cycle(&TxConfig::default()).unwrap_err();
    assert!(matches!(
        error,
        TransmitError::Display(DisplayError::NotConnected)
    ));
}

#[test]
fn transmitter_invalidate_forces_full_refresh() {
    let (mock, _state) = TxMock::new();
    let mut transmitter = Transmitter::connect(tx_display(mock), 50).unwrap();
    transmitter.submit_frame(frame(320, 480, 0), false);
    let first = transmitter.run_cycle(&TxConfig::default()).unwrap();
    assert_eq!(first.critical, 1);

    let mut desired = frame(320, 480, 0);
    fill_rect_px(
        &mut desired,
        Rect {
            x: 0,
            y: 0,
            w: 320,
            h: 120,
        },
        0xF800,
    );
    transmitter.submit_frame(desired, false);
    let cfg = TxConfig {
        budget_bytes: 1024,
        refresh_band_px: 0,
        ..TxConfig::default()
    };
    let partial = transmitter.run_cycle(&cfg).unwrap();
    assert_eq!(partial.critical, 1);
    assert!(partial.pending_bytes > 0);
    transmitter.invalidate();
    let refreshed = transmitter.run_cycle(&cfg).unwrap();
    assert_eq!(refreshed.critical, 2);
    assert_eq!(refreshed.budget, 0);
    assert_eq!(refreshed.rects, 12);
    assert_eq!(refreshed.payload_bytes, 307_200);
    assert_eq!(refreshed.pending_bytes, 0);
    assert_eq!(refreshed.cycles, 3);
}

#[test]
fn transmitter_controls_encode_brightness_and_screen_commands() {
    let (mock, state) = TxMock::new();
    let mut transmitter = Transmitter::connect(tx_display(mock), 50).unwrap();
    transmitter.set_brightness(60).unwrap();
    transmitter.screen_off().unwrap();
    transmitter.screen_on().unwrap();
    transmitter.clear().unwrap();
    transmitter.reset().unwrap();
    let state = state.borrow();
    assert_eq!(state.writes.len(), 4 + 5);
    assert_eq!(state.writes[4], vec![25, 128, 0, 0, 0, 110]);
    assert_eq!(state.writes[5], vec![0, 0, 0, 0, 0, 108]);
    assert_eq!(state.writes[6], vec![0, 0, 0, 0, 0, 109]);
    assert_eq!(state.writes[7], vec![0, 0, 0, 0, 0, 102]);
    assert_eq!(state.writes[8], vec![0, 0, 0, 0, 0, 101]);
}

#[test]
fn slow_hold_noncritical_keeps_live_fields() {
    let prev = Snapshot {
        captured_at_ms: 100,
        cpu: CpuMetrics {
            name: "Prev CPU".to_string(),
            load_pct: 10.0,
            threads: vec![10.0, 20.0],
            temp_c: Some(40.0),
            temp_max_c: Some(45.0),
            clock_ghz: Some(2.0),
            power_w: Some(30.0),
        },
        gpu: Some(GpuMetrics {
            name: "Prev GPU".to_string(),
            ..GpuMetrics::default()
        }),
        memory: MemoryMetrics {
            total_bytes: 1000,
            used_bytes: 400,
            avail_bytes: 600,
            pct: 40.0,
            swap_total_bytes: 200,
            swap_used_bytes: 100,
            swap_pct: 50.0,
        },
        disks: vec![DiskMetrics {
            name: "prevdisk".to_string(),
            total_bytes: 10,
            ..DiskMetrics::default()
        }],
        network: NetworkMetrics {
            iface: "prev0".to_string(),
            ip: Some("10.0.0.1".to_string()),
            down_bps: 111.0,
            ..NetworkMetrics::default()
        },
        system: SystemMetrics {
            uptime_s: 100,
            procs: 50,
            load_avg: [1.0, 2.0, 3.0],
            now_unix: 5000,
            proc_cpu: vec![ProcMetric {
                name: "prevproc".to_string(),
                cpu_pct: 1.0,
                ..ProcMetric::default()
            }],
            proc_mem: vec![ProcMetric {
                name: "prevmem".to_string(),
                mem_pct: 2.0,
                ..ProcMetric::default()
            }],
        },
    };
    let cur = Snapshot {
        captured_at_ms: 200,
        cpu: CpuMetrics {
            name: "Cur CPU".to_string(),
            load_pct: 90.0,
            threads: vec![90.0],
            temp_c: Some(80.0),
            temp_max_c: Some(85.0),
            clock_ghz: Some(4.0),
            power_w: Some(70.0),
        },
        gpu: None,
        memory: MemoryMetrics {
            total_bytes: 2000,
            used_bytes: 1500,
            avail_bytes: 500,
            pct: 75.0,
            swap_total_bytes: 999,
            swap_used_bytes: 999,
            swap_pct: 99.0,
        },
        disks: vec![DiskMetrics {
            name: "curdisk".to_string(),
            total_bytes: 20,
            ..DiskMetrics::default()
        }],
        network: NetworkMetrics {
            iface: "cur0".to_string(),
            ip: Some("10.0.0.2".to_string()),
            down_bps: 222.0,
            ..NetworkMetrics::default()
        },
        system: SystemMetrics {
            uptime_s: 999,
            procs: 77,
            load_avg: [9.0, 8.0, 7.0],
            now_unix: 7000,
            proc_cpu: vec![ProcMetric {
                name: "curproc".to_string(),
                ..ProcMetric::default()
            }],
            proc_mem: vec![ProcMetric {
                name: "curmem".to_string(),
                ..ProcMetric::default()
            }],
        },
    };
    let cfg = SlowConfig {
        noncritical_s: 10.0,
        ..SlowConfig::default()
    };
    let (held, last) = hold_noncritical(&prev, cur.clone(), 5000, Some(1000), &cfg);
    assert_eq!(last, Some(1000));
    assert_eq!(held.captured_at_ms, 200);
    assert_eq!(held.cpu.name, "Cur CPU");
    assert_eq!(held.cpu.load_pct, 90.0);
    assert_eq!(held.cpu.threads, vec![10.0, 20.0]);
    assert_eq!(held.cpu.temp_c, Some(80.0));
    assert_eq!(held.cpu.temp_max_c, Some(85.0));
    assert_eq!(held.cpu.clock_ghz, Some(4.0));
    assert_eq!(held.cpu.power_w, Some(70.0));
    assert_eq!(held.gpu, None);
    assert_eq!(held.memory.total_bytes, 2000);
    assert_eq!(held.memory.used_bytes, 1500);
    assert_eq!(held.memory.avail_bytes, 500);
    assert_eq!(held.memory.pct, 75.0);
    assert_eq!(held.memory.swap_total_bytes, 200);
    assert_eq!(held.memory.swap_used_bytes, 100);
    assert_eq!(held.memory.swap_pct, 50.0);
    assert_eq!(held.disks, prev.disks);
    assert_eq!(held.network, prev.network);
    assert_eq!(held.system.uptime_s, 100);
    assert_eq!(held.system.procs, 50);
    assert_eq!(held.system.load_avg, [1.0, 2.0, 3.0]);
    assert_eq!(held.system.now_unix, 7000);
    assert_eq!(held.system.proc_cpu, prev.system.proc_cpu);
    assert_eq!(held.system.proc_mem, prev.system.proc_mem);

    let (accepted, last) = hold_noncritical(&prev, cur.clone(), 11000, Some(1000), &cfg);
    assert_eq!(last, Some(11000));
    assert_eq!(accepted, cur);

    let (fresh, last) = hold_noncritical(&prev, cur.clone(), 100, None, &cfg);
    assert_eq!(last, Some(100));
    assert_eq!(fresh, cur);

    let zero = SlowConfig {
        noncritical_s: 0.0,
        ..SlowConfig::default()
    };
    let (immediate, last) = hold_noncritical(&prev, cur.clone(), 5000, Some(1000), &zero);
    assert_eq!(last, Some(5000));
    assert_eq!(immediate, cur);
}

#[test]
fn effective_rotate_s_resolution() {
    let slow = SlowConfig::default();
    assert_eq!(effective_rotate_s(Some(0), TxMode::Slow, &slow), 0);
    assert_eq!(effective_rotate_s(Some(5), TxMode::Slow, &slow), 5);
    assert_eq!(effective_rotate_s(None, TxMode::Slow, &slow), 30);
    assert_eq!(effective_rotate_s(None, TxMode::Normal, &slow), 0);
}
