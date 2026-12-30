use crate::gfx::canvas::{Canvas, Rgba};

pub fn draw_square(canvas: &mut Canvas, x: u32, y: u32, size: u32, color: Rgba) {
    canvas.fill_rect(x, y, size, size, color);
}

pub fn draw_dash(canvas: &mut Canvas, x: u32, y: u32, width: u32, height: u32, color: Rgba) {
    canvas.fill_rect(x, y, width, height, color);
}

pub fn draw_arrow(canvas: &mut Canvas, x: u32, y: u32, size: u32, down: bool, color: Rgba) {
    let size = size.max(1);
    for row in 0..size {
        let step = if down { row } else { size - 1 - row };
        let width = (size - 2 * (step / 2)).max(1);
        let start = x + (size - width) / 2;
        canvas.fill_rect(start, y + row, width, 1, color);
    }
}
