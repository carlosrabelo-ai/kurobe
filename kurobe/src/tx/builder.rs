use crate::gfx::diff::{Rect, split_rect};
use crate::tx::scheduler::{Block, Priority, rect_bytes};

pub fn blocks_for(data: &[Rect], bulk: &[Rect], max_block_px: u32) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut data_rects: Vec<Rect> = data.to_vec();
    data_rects.sort_by_key(|rect| (rect.y, rect.x));
    for rect in data_rects {
        for piece in split_rect(rect, max_block_px) {
            blocks.push(Block {
                priority: Priority::Data,
                rect: piece,
            });
        }
    }
    let mut bulk_rects: Vec<Rect> = bulk.to_vec();
    bulk_rects.sort_by_key(|rect| (rect_bytes(*rect), rect.y, rect.x));
    for rect in bulk_rects {
        for piece in split_rect(rect, max_block_px) {
            blocks.push(Block {
                priority: Priority::Bulk,
                rect: piece,
            });
        }
    }
    blocks
}

pub fn blocks_for_unlimited(rects: &[Rect], max_block_px: u32) -> Vec<Block> {
    let mut sorted: Vec<Rect> = rects.to_vec();
    sorted.sort_by_key(|rect| (rect.y, rect.x));
    let mut blocks = Vec::new();
    for rect in sorted {
        for piece in split_rect(rect, max_block_px) {
            blocks.push(Block {
                priority: Priority::Data,
                rect: piece,
            });
        }
    }
    blocks
}

pub fn full_frame_blocks(width: u16, height: u16, max_block_px: u32) -> Vec<Block> {
    let rect = Rect {
        x: 0,
        y: 0,
        w: u32::from(width),
        h: u32::from(height),
    };
    split_rect(rect, max_block_px)
        .into_iter()
        .map(|piece| Block {
            priority: Priority::Critical,
            rect: piece,
        })
        .collect()
}
