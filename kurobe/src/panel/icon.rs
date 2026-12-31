pub const ICON_SIZE: u32 = 32;

/// Generates a 32x32 RGBA icon (dark rounded panel, cyan ring, green arc, white dot).
pub fn icon_rgba32() -> (u32, u32, Vec<u8>) {
    let size = ICON_SIZE;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let center = (size as f32 - 1.0) / 2.0;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 - center;
            let fy = y as f32 - center;

            // Rounded square background mask (corner radius ~6 px)
            let corner_dx = (fx.abs() - 9.5).max(0.0);
            let corner_dy = (fy.abs() - 9.5).max(0.0);
            let inside_bg = (corner_dx * corner_dx + corner_dy * corner_dy).sqrt() <= 6.0;
            if !inside_bg {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            let dist = (fx * fx + fy * fy).sqrt();
            let color = if dist <= 2.6 {
                // White center indicator dot (#f5f5f5)
                [0xf5, 0xf5, 0xf5, 0xff]
            } else if (8.0..=11.4).contains(&dist) {
                // Upper-right quadrant uses green accent (#5fdf5f), rest cyan (#00d7ff)
                if fx >= 0.0 && fy <= 0.0 {
                    [0x5f, 0xdf, 0x5f, 0xff]
                } else {
                    [0x00, 0xd7, 0xff, 0xff]
                }
            } else if (14.2..=15.8).contains(&fx.abs().max(fy.abs()))
                || (corner_dx * corner_dx + corner_dy * corner_dy).sqrt() >= 5.0
            {
                // Subtle border (#2e2e44)
                [0x2e, 0x2e, 0x44, 0xff]
            } else {
                // Dark background (#0a0a12)
                [0x0a, 0x0a, 0x12, 0xff]
            };
            out.extend_from_slice(&color);
        }
    }

    (size, size, out)
}

/// Converts the 32x32 RGBA icon into ARGB32 big-endian bytes for StatusNotifierItem/ksni.
pub fn icon_argb32() -> (i32, i32, Vec<u8>) {
    let (w, h, rgba) = icon_rgba32();
    let mut argb = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        argb.push(px[3]);
        argb.push(px[0]);
        argb.push(px[1]);
        argb.push(px[2]);
    }
    (w as i32, h as i32, argb)
}
