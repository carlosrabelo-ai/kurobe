use std::collections::VecDeque;

use crate::gfx::diff::{
    DEFAULT_BAND_BUDGET_BYTES, DEFAULT_BULK_PX, DEFAULT_MAX_BLOCK_PX, DEFAULT_MERGE_GAP_PX,
    DEFAULT_REFRESH_BAND_PX, DEFAULT_TILE_PX, DiffConfig, Rect,
};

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
