use std::collections::BTreeMap;
use std::fmt::{self, Formatter};

use crate::gfx::rgb565::Rgb565Frame;
use crate::protocol::{PANEL_H, PANEL_W};

pub const STRONG_THRESHOLD: i32 = 48;
pub const DEFAULT_TILE_PX: u32 = 2;
pub const DEFAULT_MERGE_GAP_PX: u32 = 4;
pub const DEFAULT_MAX_BLOCK_PX: u32 = 12_800;
pub const DEFAULT_BULK_PX: u32 = 6_000;
pub const DEFAULT_REFRESH_BAND_PX: u32 = 8;
pub const DEFAULT_BAND_BUDGET_BYTES: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn area(self) -> u32 {
        self.w * self.h
    }

    pub fn pixel_count(self) -> usize {
        self.area() as usize
    }

    pub fn payload_bytes(self) -> usize {
        self.pixel_count() * 2
    }

    pub fn wire_bytes(self) -> usize {
        6 + self.payload_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffConfig {
    pub tile_px: u32,
    pub merge_gap_px: u32,
    pub max_block_px: u32,
    pub bulk_px: u32,
    pub refresh_band_px: u32,
    pub band_budget_bytes: usize,
}

impl Default for DiffConfig {
    fn default() -> Self {
        Self {
            tile_px: DEFAULT_TILE_PX,
            merge_gap_px: DEFAULT_MERGE_GAP_PX,
            max_block_px: DEFAULT_MAX_BLOCK_PX,
            bulk_px: DEFAULT_BULK_PX,
            refresh_band_px: DEFAULT_REFRESH_BAND_PX,
            band_budget_bytes: DEFAULT_BAND_BUDGET_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffError {
    FrameSizeMismatch {
        prev_w: u16,
        prev_h: u16,
        cur_w: u16,
        cur_h: u16,
    },
    TileNotDivisible {
        tile: u32,
        width: u32,
        height: u32,
    },
    MergeGapOutOfRange {
        value: u32,
    },
    MaxBlockPxOutOfRange {
        value: u32,
    },
    BulkPxOutOfRange {
        value: u32,
    },
    RefreshBandOutOfRange {
        value: u32,
    },
}

impl fmt::Display for DiffError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameSizeMismatch {
                prev_w,
                prev_h,
                cur_w,
                cur_h,
            } => write!(
                f,
                "frame dimensions differ: {prev_w}x{prev_h} != {cur_w}x{cur_h}"
            ),
            Self::TileNotDivisible {
                tile,
                width,
                height,
            } => write!(f, "tile {tile} does not divide frame {width}x{height}"),
            Self::MergeGapOutOfRange { value } => {
                write!(f, "display.merge_gap: {value} is out of range (0..40)")
            }
            Self::MaxBlockPxOutOfRange { value } => {
                write!(
                    f,
                    "display.max_block_px: {value} is out of range (320..51200)"
                )
            }
            Self::BulkPxOutOfRange { value } => {
                write!(f, "display.bulk_px: {value} is out of range (1..153600)")
            }
            Self::RefreshBandOutOfRange { value } => {
                write!(f, "display.refresh_band: {value} is out of range (0..480)")
            }
        }
    }
}

impl std::error::Error for DiffError {}

impl DiffConfig {
    pub fn validate_panel(&self) -> Result<(), DiffError> {
        if self.merge_gap_px > 40 {
            return Err(DiffError::MergeGapOutOfRange {
                value: self.merge_gap_px,
            });
        }
        if !(320..=51_200).contains(&self.max_block_px) {
            return Err(DiffError::MaxBlockPxOutOfRange {
                value: self.max_block_px,
            });
        }
        if !(1..=153_600).contains(&self.bulk_px) {
            return Err(DiffError::BulkPxOutOfRange {
                value: self.bulk_px,
            });
        }
        if self.refresh_band_px > 480 {
            return Err(DiffError::RefreshBandOutOfRange {
                value: self.refresh_band_px,
            });
        }
        let width = u32::from(PANEL_W);
        let height = u32::from(PANEL_H);
        if self.tile_px == 0 || width % self.tile_px != 0 || height % self.tile_px != 0 {
            return Err(DiffError::TileNotDivisible {
                tile: self.tile_px,
                width,
                height,
            });
        }
        Ok(())
    }
}

fn frame_validate(prev: &Rgb565Frame, cur: &Rgb565Frame, tile_px: u32) -> Result<(), DiffError> {
    if prev.width != cur.width || prev.height != cur.height {
        return Err(DiffError::FrameSizeMismatch {
            prev_w: prev.width,
            prev_h: prev.height,
            cur_w: cur.width,
            cur_h: cur.height,
        });
    }
    let width = u32::from(cur.width);
    let height = u32::from(cur.height);
    if tile_px == 0 || width % tile_px != 0 || height % tile_px != 0 {
        return Err(DiffError::TileNotDivisible {
            tile: tile_px,
            width,
            height,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileMask {
    pub cols: usize,
    pub rows: usize,
    pub tiles: Vec<bool>,
}

pub fn changed_tiles(
    prev: &Rgb565Frame,
    cur: &Rgb565Frame,
    tile_px: u32,
) -> Result<TileMask, DiffError> {
    frame_validate(prev, cur, tile_px)?;
    let width = u32::from(cur.width);
    let height = u32::from(cur.height);
    let cols = (width / tile_px) as usize;
    let rows = (height / tile_px) as usize;
    let mut tiles = vec![false; cols * rows];
    for ty in 0..rows {
        for tx in 0..cols {
            let x0 = tx as u32 * tile_px;
            let y0 = ty as u32 * tile_px;
            let mut changed = false;
            'pixels: for y in y0..y0 + tile_px {
                for x in x0..x0 + tile_px {
                    if prev.pixel(x, y) != cur.pixel(x, y) {
                        changed = true;
                        break 'pixels;
                    }
                }
            }
            tiles[ty * cols + tx] = changed;
        }
    }
    Ok(TileMask { cols, rows, tiles })
}

fn merge_tile_mask(mask: &TileMask, tile_px: u32, gap_tiles: u32) -> Vec<Rect> {
    let gap_limit = gap_tiles as usize;
    let mut open: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    let mut rects: Vec<Rect> = Vec::new();
    for ty in 0..mask.rows {
        let mut spans: Vec<(u32, u32)> = Vec::new();
        let mut span_start: Option<usize> = None;
        let mut span_last = 0usize;
        let row = &mask.tiles[ty * mask.cols..(ty + 1) * mask.cols];
        for (tx, &changed) in row.iter().enumerate() {
            if !changed {
                continue;
            }
            if let Some(first) = span_start {
                if tx - span_last > gap_limit.saturating_add(1) {
                    spans.push((first as u32 * tile_px, (span_last as u32 + 1) * tile_px));
                    span_start = Some(tx);
                }
                span_last = tx;
            } else {
                span_start = Some(tx);
                span_last = tx;
            }
        }
        if let Some(first) = span_start {
            spans.push((first as u32 * tile_px, (span_last as u32 + 1) * tile_px));
        }

        let y0 = ty as u32 * tile_px;
        let y1 = y0 + tile_px;
        let mut current: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
        for (x0, x1) in spans {
            let start_y = open.remove(&(x0, x1)).map_or(y0, |(old_y0, _)| old_y0);
            current.insert((x0, x1), (start_y, y1));
        }
        for ((x0, x1), (ry0, ry1)) in open {
            rects.push(Rect {
                x: x0,
                y: ry0,
                w: x1 - x0,
                h: ry1 - ry0,
            });
        }
        open = current;
    }
    for ((x0, x1), (ry0, ry1)) in open {
        rects.push(Rect {
            x: x0,
            y: ry0,
            w: x1 - x0,
            h: ry1 - ry0,
        });
    }
    rects.sort_by_key(|rect| (rect.y, rect.x));
    rects
}

fn trim_rect(prev: &Rgb565Frame, cur: &Rgb565Frame, rect: Rect) -> Option<Rect> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            if prev.pixel(x, y) != cur.pixel(x, y) {
                bounds = Some(match bounds {
                    Some((min_x, min_y, max_x, max_y)) => {
                        (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                    }
                    None => (x, y, x, y),
                });
            }
        }
    }
    bounds.map(|(min_x, min_y, max_x, max_y)| Rect {
        x: min_x,
        y: min_y,
        w: max_x - min_x + 1,
        h: max_y - min_y + 1,
    })
}

pub fn diff_rects(
    prev: &Rgb565Frame,
    cur: &Rgb565Frame,
    cfg: &DiffConfig,
) -> Result<Vec<Rect>, DiffError> {
    let mask = changed_tiles(prev, cur, cfg.tile_px)?;
    let gap_tiles = cfg.merge_gap_px / cfg.tile_px;
    let raw = merge_tile_mask(&mask, cfg.tile_px, gap_tiles);
    let mut rects: Vec<Rect> = raw
        .into_iter()
        .filter_map(|rect| trim_rect(prev, cur, rect))
        .collect();
    rects.sort_by_key(|rect| (rect.y, rect.x));
    Ok(rects)
}

fn pixel_magnitude(prev: u16, cur: u16) -> i32 {
    let r1 = i32::from((prev >> 11) & 0x1F);
    let g1 = i32::from((prev >> 5) & 0x3F);
    let b1 = i32::from(prev & 0x1F);
    let r2 = i32::from((cur >> 11) & 0x1F);
    let g2 = i32::from((cur >> 5) & 0x3F);
    let b2 = i32::from(cur & 0x1F);
    ((r1 - r2) * 8)
        .abs()
        .max(((g1 - g2) * 4).abs())
        .max(((b1 - b2) * 8).abs())
}

pub fn diff_classes(
    prev: &Rgb565Frame,
    cur: &Rgb565Frame,
    cfg: &DiffConfig,
) -> Result<(Vec<Rect>, Vec<Rect>), DiffError> {
    let changed = changed_tiles(prev, cur, cfg.tile_px)?;
    if !changed.tiles.iter().any(|&tile| tile) {
        return Ok((Vec::new(), Vec::new()));
    }
    let tile = cfg.tile_px;
    let width = u32::from(cur.width);
    let cols = changed.cols;
    let rows = changed.rows;
    let mut strong = TileMask {
        cols,
        rows,
        tiles: vec![false; cols * rows],
    };
    for ty in 0..rows {
        for tx in 0..cols {
            let index = ty * cols + tx;
            if !changed.tiles[index] {
                continue;
            }
            let x0 = tx as u32 * tile;
            let y0 = ty as u32 * tile;
            'pixels: for y in y0..y0 + tile {
                for x in x0..x0 + tile {
                    let pixel_index = (y * width + x) as usize;
                    if pixel_magnitude(prev.pixels[pixel_index], cur.pixels[pixel_index])
                        >= STRONG_THRESHOLD
                    {
                        strong.tiles[index] = true;
                        break 'pixels;
                    }
                }
            }
        }
    }
    let weak = TileMask {
        cols,
        rows,
        tiles: (0..cols * rows)
            .map(|index| changed.tiles[index] && !strong.tiles[index])
            .collect(),
    };
    let gap = cfg.merge_gap_px / tile;
    let mut data = Vec::new();
    let mut bulk = Vec::new();
    for rect in merge_tile_mask(&strong, tile, gap) {
        if let Some(trimmed) = trim_rect(prev, cur, rect) {
            if rect.area() <= cfg.bulk_px {
                data.push(trimmed);
            } else {
                bulk.push(trimmed);
            }
        }
    }
    for rect in merge_tile_mask(&weak, tile, gap) {
        if let Some(trimmed) = trim_rect(prev, cur, rect) {
            bulk.push(trimmed);
        }
    }
    data.sort_by_key(|rect| (rect.y, rect.x));
    bulk.sort_by_key(|rect| (rect.y, rect.x));
    Ok((data, bulk))
}

pub fn split_rect(rect: Rect, max_block_px: u32) -> Vec<Rect> {
    if rect.w == 0 || rect.h == 0 {
        return Vec::new();
    }
    let rows_per_block = (max_block_px / rect.w).max(1);
    let y_end = rect.y + rect.h;
    let mut blocks = Vec::new();
    let mut y0 = rect.y;
    while y0 < y_end {
        let height = rows_per_block.min(y_end - y0);
        blocks.push(Rect {
            x: rect.x,
            y: y0,
            w: rect.w,
            h: height,
        });
        y0 += rows_per_block;
    }
    blocks
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealingBand {
    rows: u32,
    y: u32,
}

impl HealingBand {
    pub fn new(rows: u32) -> Self {
        Self { rows, y: 0 }
    }

    pub fn enabled(&self) -> bool {
        self.rows > 0
    }

    pub fn rows(&self) -> u32 {
        self.rows
    }

    pub fn current_y(&self) -> u32 {
        self.y
    }

    pub fn peek_rect(&self, panel_w: u32, panel_h: u32) -> Option<Rect> {
        if self.rows == 0 {
            return None;
        }
        let height = self.rows.min(panel_h.saturating_sub(self.y));
        Some(Rect {
            x: 0,
            y: self.y,
            w: panel_w,
            h: height,
        })
    }

    pub fn next_rect(&mut self, panel_w: u32, panel_h: u32) -> Option<Rect> {
        let rect = self.peek_rect(panel_w, panel_h)?;
        if panel_h > 0 {
            self.y = (self.y + self.rows) % panel_h;
        }
        Some(rect)
    }
}
