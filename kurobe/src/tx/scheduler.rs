use std::collections::VecDeque;

use crate::gfx::diff::{
    DEFAULT_BAND_BUDGET_BYTES, DEFAULT_BULK_PX, DEFAULT_MAX_BLOCK_PX, DEFAULT_MERGE_GAP_PX,
    DEFAULT_REFRESH_BAND_PX, DEFAULT_TILE_PX, DiffConfig, HealingBand, Rect, diff_classes,
    diff_rects,
};
use crate::gfx::rgb565::Rgb565Frame;
use crate::tx::builder::{blocks_for, blocks_for_unlimited, full_frame_blocks};

pub const LINK_BPS: f64 = 165_000.0;
pub const BYTES_PER_PX: usize = 2;
pub const HEADER_BYTES: usize = 6;
pub const MIN_BUDGET: usize = 1024;
pub const SLOW_DEFAULT_BUDGET: usize = 40_960;
pub const DEFAULT_NONCRITICAL_S: f64 = 10.0;
pub const DEFAULT_BAND_EVERY: u32 = 5;
pub const DEFAULT_SLOW_ROTATE_S: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Critical = 0,
    Data = 1,
    Bulk = 2,
    Healing = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub priority: Priority,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxMode {
    Normal,
    Slow,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlowConfig {
    pub noncritical_s: f64,
    pub band_every: u32,
    pub rotate_s: u32,
}

impl Default for SlowConfig {
    fn default() -> Self {
        Self {
            noncritical_s: DEFAULT_NONCRITICAL_S,
            band_every: DEFAULT_BAND_EVERY,
            rotate_s: DEFAULT_SLOW_ROTATE_S,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TxConfig {
    pub budget_bytes: usize,
    pub tile_px: u32,
    pub merge_gap_px: u32,
    pub max_block_px: u32,
    pub bulk_px: u32,
    pub refresh_band_px: u32,
    pub band_budget_bytes: usize,
    pub mode: TxMode,
    pub slow: SlowConfig,
}

impl Default for TxConfig {
    fn default() -> Self {
        Self {
            budget_bytes: 0,
            tile_px: DEFAULT_TILE_PX,
            merge_gap_px: DEFAULT_MERGE_GAP_PX,
            max_block_px: DEFAULT_MAX_BLOCK_PX,
            bulk_px: DEFAULT_BULK_PX,
            refresh_band_px: DEFAULT_REFRESH_BAND_PX,
            band_budget_bytes: DEFAULT_BAND_BUDGET_BYTES,
            mode: TxMode::Normal,
            slow: SlowConfig::default(),
        }
    }
}

impl TxConfig {
    pub fn effective_budget(&self) -> usize {
        if self.budget_bytes > 0 {
            self.budget_bytes.max(MIN_BUDGET)
        } else if self.mode == TxMode::Slow {
            SLOW_DEFAULT_BUDGET
        } else {
            0
        }
    }

    pub fn diff_config(&self) -> DiffConfig {
        DiffConfig {
            tile_px: self.tile_px,
            merge_gap_px: self.merge_gap_px,
            max_block_px: self.max_block_px,
            bulk_px: self.bulk_px,
            refresh_band_px: self.refresh_band_px,
            band_budget_bytes: self.band_budget_bytes,
        }
    }
}

pub fn rect_bytes(rect: Rect) -> usize {
    rect.payload_bytes()
}

pub fn wire_bytes(rect: Rect) -> usize {
    HEADER_BYTES + rect_bytes(rect)
}

pub fn latency_estimate(pending_bytes: usize) -> f64 {
    pending_bytes as f64 / LINK_BPS
}

pub fn split_to_fit(rect: Rect, budget: usize) -> Vec<Rect> {
    if budget == 0 {
        return vec![rect];
    }
    let budget = budget.max(MIN_BUDGET);
    if rect.w == 0 || rect.h == 0 {
        return Vec::new();
    }
    if wire_bytes(rect) <= budget {
        return vec![rect];
    }
    let max_px = ((budget - HEADER_BYTES) / BYTES_PER_PX).max(1);
    let mut blocks = Vec::new();
    if max_px >= rect.w as usize {
        let max_px = max_px.min(u32::MAX as usize) as u32;
        let rows = (max_px / rect.w).max(1);
        let y_end = rect.y + rect.h;
        let mut y0 = rect.y;
        while y0 < y_end {
            let height = rows.min(y_end - y0);
            blocks.push(Rect {
                x: rect.x,
                y: y0,
                w: rect.w,
                h: height,
            });
            y0 += rows;
        }
    } else {
        let piece_width = max_px.min(u32::MAX as usize) as u32;
        let x_end = rect.x + rect.w;
        for y in rect.y..rect.y + rect.h {
            let mut x0 = rect.x;
            while x0 < x_end {
                let width = piece_width.min(x_end - x0);
                blocks.push(Rect {
                    x: x0,
                    y,
                    w: width,
                    h: 1,
                });
                x0 += piece_width;
            }
        }
    }
    blocks
}

pub fn take(blocks: Vec<Block>, budget: usize) -> (Vec<Block>, Vec<Block>) {
    if budget == 0 {
        return (blocks, Vec::new());
    }
    let budget = budget.max(MIN_BUDGET);
    let mut queue: VecDeque<Block> = blocks.into();
    let mut chosen = Vec::new();
    let mut used = 0usize;
    while let Some(front) = queue.front().copied() {
        let size = wire_bytes(front.rect);
        if size > budget {
            queue.pop_front();
            let pieces = split_to_fit(front.rect, budget);
            for rect in pieces.into_iter().rev() {
                queue.push_front(Block {
                    priority: front.priority,
                    rect,
                });
            }
            continue;
        }
        if used.saturating_add(size) > budget {
            break;
        }
        queue.pop_front();
        used += size;
        chosen.push(front);
    }
    (chosen, queue.into_iter().collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerState {
    pub cycle: u64,
    pub band: HealingBand,
    pub pending_bytes: usize,
    pub coalesced: u64,
    pub critical_count: u64,
    pub band_skipped: u64,
}

impl SchedulerState {
    pub fn new(refresh_band_px: u32) -> Self {
        Self {
            cycle: 0,
            band: HealingBand::new(refresh_band_px),
            pending_bytes: 0,
            coalesced: 0,
            critical_count: 0,
            band_skipped: 0,
        }
    }

    pub fn sync_band(&mut self, refresh_band_px: u32) {
        if self.band.rows() != refresh_band_px {
            self.band = HealingBand::new(refresh_band_px);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CyclePlan {
    pub blocks: Vec<Block>,
    pub budget: usize,
    pub critical: bool,
    pub changed_payload_bytes: usize,
    pub pending_bytes: usize,
    pub sent_wire_bytes: usize,
    pub band_rect: Option<Rect>,
}

pub fn plan_cycle(
    sent: Option<&Rgb565Frame>,
    desired: &Rgb565Frame,
    cfg: &TxConfig,
    state: &mut SchedulerState,
    frame_critical: bool,
) -> Result<CyclePlan, crate::gfx::diff::DiffError> {
    state.cycle += 1;
    if state.pending_bytes > 0 {
        state.coalesced += 1;
    }
    if sent.is_none() || frame_critical {
        state.critical_count += 1;
        let blocks = full_frame_blocks(desired.width, desired.height, cfg.max_block_px);
        let sent_wire_bytes: usize = blocks.iter().map(|block| wire_bytes(block.rect)).sum();
        let changed_payload_bytes =
            usize::from(desired.width) * usize::from(desired.height) * BYTES_PER_PX;
        state.pending_bytes = 0;
        return Ok(CyclePlan {
            blocks,
            budget: 0,
            critical: true,
            changed_payload_bytes,
            pending_bytes: 0,
            sent_wire_bytes,
            band_rect: None,
        });
    }

    let sent_frame = sent.unwrap_or(desired);
    let budget = cfg.effective_budget();
    let diff_cfg = cfg.diff_config();
    let (blocks, changed_payload_bytes) = if budget > 0 {
        let (data, bulk) = diff_classes(sent_frame, desired, &diff_cfg)?;
        let changed_payload_bytes = data
            .iter()
            .chain(bulk.iter())
            .map(|rect| rect_bytes(*rect))
            .sum();
        (
            blocks_for(&data, &bulk, cfg.max_block_px),
            changed_payload_bytes,
        )
    } else {
        let rects = diff_rects(sent_frame, desired, &diff_cfg)?;
        let changed_payload_bytes = rects.iter().map(|rect| rect_bytes(*rect)).sum();
        (
            blocks_for_unlimited(&rects, cfg.max_block_px),
            changed_payload_bytes,
        )
    };
    let (chosen, rest) = take(blocks, budget);
    let mut sent_wire_bytes: usize = chosen.iter().map(|block| wire_bytes(block.rect)).sum();
    let pending_bytes: usize = rest.iter().map(|block| wire_bytes(block.rect)).sum();
    let rest_empty = rest.is_empty();
    let mut blocks = chosen;
    let mut band_rect = None;
    if cfg.refresh_band_px > 0 {
        let slow_skip = cfg.mode == TxMode::Slow
            && !state
                .cycle
                .is_multiple_of(u64::from(cfg.slow.band_every.max(1)));
        let width = u32::from(desired.width);
        let height = u32::from(desired.height);
        let mut included = false;
        if let Some(band) = state.band.peek_rect(width, height) {
            let fits = budget == 0 || sent_wire_bytes.saturating_add(wire_bytes(band)) <= budget;
            if !slow_skip
                && rest_empty
                && changed_payload_bytes <= cfg.band_budget_bytes
                && fits
                && let Some(rect) = state.band.next_rect(width, height)
            {
                blocks.push(Block {
                    priority: Priority::Healing,
                    rect,
                });
                sent_wire_bytes += wire_bytes(rect);
                band_rect = Some(rect);
                included = true;
            }
        }
        if !included {
            state.band_skipped += 1;
        }
    }
    state.pending_bytes = pending_bytes;
    Ok(CyclePlan {
        blocks,
        budget,
        critical: false,
        changed_payload_bytes,
        pending_bytes,
        sent_wire_bytes,
        band_rect,
    })
}

pub fn apply_sent_block(sent: &mut Rgb565Frame, desired: &Rgb565Frame, rect: Rect) {
    assert_eq!(sent.width, desired.width);
    assert_eq!(sent.height, desired.height);
    assert!(rect.x + rect.w <= u32::from(sent.width));
    assert!(rect.y + rect.h <= u32::from(sent.height));
    let width = usize::from(sent.width);
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            let index = y as usize * width + x as usize;
            sent.pixels[index] = desired.pixels[index];
        }
    }
}
