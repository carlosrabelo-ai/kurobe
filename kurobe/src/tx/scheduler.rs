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
