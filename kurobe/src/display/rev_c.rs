use std::time::{Duration, Instant};

use crate::display::DisplayError;
use crate::display::transport::{SerialError, SerialTransport};
use crate::gfx::rgb565::Rgb565Frame;
use crate::protocol_rev_c::{
    REV_C_DEFAULT_ROM_VERSION, RevCModel, encode_display_bitmap_header, encode_full_image_payload,
    encode_hello, encode_options, encode_pre_update_bitmap, encode_query_status, encode_restart,
    encode_screen_off, encode_set_brightness, encode_start_display_bitmap, encode_stop_media,
    encode_stop_video, encode_update_band, parse_hello_response,
};
use crate::tx::transmitter::{TransmitError, TxStats};

const LOGICAL_W: usize = 480;
const LOGICAL_H: usize = 320;
const UPDATE_BAND_MAX_ROWS: usize = 32;
const WRITE_STALL_TIMEOUT: Duration = Duration::from_secs(2);

fn rgb565_to_bgra(pixel: u16) -> [u8; 4] {
    let r5 = ((pixel >> 11) & 0x1F) as u8;
    let g6 = ((pixel >> 5) & 0x3F) as u8;
    let b5 = (pixel & 0x1F) as u8;
    let r = (r5 << 3) | (r5 >> 2);
    let g = (g6 << 2) | (g6 >> 4);
    let b = (b5 << 3) | (b5 >> 2);
    [b, g, r, 255]
}

fn sample_logical_pixel(frame: &Rgb565Frame, sx: usize, sy: usize, source_rotate: u16) -> u16 {
    let w = usize::from(frame.width);
    let h = usize::from(frame.height);
    if w == LOGICAL_W && h == LOGICAL_H {
        return frame.pixels[sy * w + sx];
    }
    let (px, py) = match source_rotate {
        270 => (sy, (LOGICAL_W - 1).saturating_sub(sx)),
        _ => ((LOGICAL_H - 1).saturating_sub(sy), sx),
    };
    let clamped_x = px.min(w.saturating_sub(1));
    let clamped_y = py.min(h.saturating_sub(1));
    frame.pixels[clamped_y * w + clamped_x]
}

fn lerp_channel(c00: u8, c10: u8, c01: u8, c11: u8, tx: f64, ty: f64) -> u8 {
    let top = f64::from(c00) * (1.0 - tx) + f64::from(c10) * tx;
    let bottom = f64::from(c01) * (1.0 - tx) + f64::from(c11) * tx;
    (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8
}

fn sample_logical_bilinear(
    logical: &[[u8; 4]],
    dst_x: usize,
    dst_y: usize,
    dst_w: usize,
    dst_h: usize,
) -> [u8; 4] {
    if dst_w == LOGICAL_W && dst_h == LOGICAL_H {
        return logical[dst_y * LOGICAL_W + dst_x];
    }
    let sx = if dst_w > 1 {
        dst_x as f64 * (LOGICAL_W - 1) as f64 / (dst_w - 1) as f64
    } else {
        0.0
    };
    let sy = if dst_h > 1 {
        dst_y as f64 * (LOGICAL_H - 1) as f64 / (dst_h - 1) as f64
    } else {
        0.0
    };
    let x0 = sx.floor() as usize;
    let y0 = sy.floor() as usize;
    let x1 = (x0 + 1).min(LOGICAL_W - 1);
    let y1 = (y0 + 1).min(LOGICAL_H - 1);
    let tx = sx - x0 as f64;
    let ty = sy - y0 as f64;
    let p00 = logical[y0 * LOGICAL_W + x0];
    let p10 = logical[y0 * LOGICAL_W + x1];
    let p01 = logical[y1 * LOGICAL_W + x0];
    let p11 = logical[y1 * LOGICAL_W + x1];
    [
        lerp_channel(p00[0], p10[0], p01[0], p11[0], tx, ty),
        lerp_channel(p00[1], p10[1], p01[1], p11[1], tx, ty),
        lerp_channel(p00[2], p10[2], p01[2], p11[2], tx, ty),
        255,
    ]
}

pub fn rgb565_portrait_to_rev_c_bgra(
    frame: &Rgb565Frame,
    model: RevCModel,
    source_rotate: u16,
) -> Vec<u8> {
    let panel_w = usize::from(model.width());
    let panel_h = usize::from(model.height());
    let bg = if frame.pixels.is_empty() {
        [0, 0, 0, 255]
    } else {
        rgb565_to_bgra(sample_logical_pixel(frame, 0, 0, source_rotate))
    };
    let mut out = Vec::with_capacity(panel_w * panel_h * 4);
    for _ in 0..(panel_w * panel_h) {
        out.extend_from_slice(&bg);
    }

    if frame.pixels.is_empty() {
        return out;
    }

    let mut logical = Vec::with_capacity(LOGICAL_W * LOGICAL_H);
    for sy in 0..LOGICAL_H {
        for sx in 0..LOGICAL_W {
            logical.push(rgb565_to_bgra(sample_logical_pixel(
                frame,
                sx,
                sy,
                source_rotate,
            )));
        }
    }

    let scale_x = panel_w as f64 / LOGICAL_W as f64;
    let scale_y = panel_h as f64 / LOGICAL_H as f64;
    let scale = scale_x.min(scale_y);
    let dst_w = ((LOGICAL_W as f64 * scale).round() as usize).clamp(1, panel_w);
    let dst_h = ((LOGICAL_H as f64 * scale).round() as usize).clamp(1, panel_h);
    let ox = (panel_w - dst_w) / 2;
    let oy = (panel_h - dst_h) / 2;

    for dy in 0..dst_h {
        let py = oy + dy;
        for dx in 0..dst_w {
            let px = ox + dx;
            let bgra = sample_logical_bilinear(&logical, dx, dy, dst_w, dst_h);
            let index = (py * panel_w + px) * 4;
            out[index..index + 4].copy_from_slice(&bgra);
        }
    }
    out
}

pub struct RevCDisplay<T: SerialTransport> {
    transport: T,
    model: RevCModel,
    rom_version: u16,
    source_rotate: u16,
    delays: bool,
    connected: bool,
    prev_bgra: Option<Vec<u8>>,
    desired_bgra: Option<Vec<u8>>,
    desired_critical: bool,
    update_count: u32,
}

impl<T: SerialTransport> RevCDisplay<T> {
    pub fn connect(
        transport: T,
        fallback_model: RevCModel,
        model_override: Option<RevCModel>,
        brightness_percent: u8,
        source_rotate: u16,
        delays: bool,
    ) -> Result<Self, DisplayError> {
        let mut display = Self {
            transport,
            model: model_override.unwrap_or(fallback_model),
            rom_version: REV_C_DEFAULT_ROM_VERSION,
            source_rotate,
            delays,
            connected: false,
            prev_bgra: None,
            desired_bgra: None,
            desired_critical: false,
            update_count: 0,
        };

        let _ = display.transport.reset_input();
        let hello = encode_hello();
        let mut detected: Option<(String, u16)> = None;
        for _ in 0..2 {
            display.write_all(&hello)?;
            let reply = display
                .transport
                .read_timeout(Duration::from_millis(300))
                .unwrap_or_default();
            if let Some(parsed) = parse_hello_response(&reply) {
                detected = Some(parsed);
                break;
            }
            if !reply.is_empty() {
                break;
            }
            if display.delays {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let _ = display.transport.reset_input();
        let Some((id, rom_version)) = detected else {
            return Err(DisplayError::LinkLost(
                "rev-c display did not reply to HELLO".to_string(),
            ));
        };
        display.rom_version = rom_version;
        if let Some(override_model) = model_override {
            display.model = override_model;
        } else if let Some(detected_model) = RevCModel::from_hello_id(&id) {
            display.model = detected_model;
        }
        eprintln!(
            "kurobe: display: rev-c id: {id} (rom {rom_version}, model {})",
            display.model.name()
        );

        display.write_all(&encode_stop_video())?;
        display.write_all(&encode_stop_media())?;
        display.drain_read(Duration::from_millis(300));
        display.write_all(&encode_set_brightness(brightness_percent))?;
        display.write_all(&encode_options(false))?;
        display.connected = true;
        Ok(display)
    }

    pub fn model(&self) -> RevCModel {
        self.model
    }

    pub fn rom_version(&self) -> u16 {
        self.rom_version
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn submit_frame(&mut self, frame: Rgb565Frame, critical: bool) {
        let bgra = rgb565_portrait_to_rev_c_bgra(&frame, self.model, self.source_rotate);
        self.desired_bgra = Some(bgra);
        self.desired_critical = self.desired_critical || critical;
    }

    pub fn invalidate(&mut self) {
        self.prev_bgra = None;
    }

    pub fn run_cycle(&mut self) -> Result<TxStats, TransmitError> {
        if !self.connected {
            return Err(TransmitError::Display(DisplayError::NotConnected));
        }
        let Some(bgra) = self.desired_bgra.take() else {
            return Ok(TxStats::default());
        };
        let full = self.desired_critical || self.prev_bgra.is_none();
        let panel_w = usize::from(self.model.width());
        let panel_h = usize::from(self.model.height());
        let row_bytes = panel_w * 4;

        let result = if full {
            self.send_full_bgra(&bgra)
        } else {
            let prev = self.prev_bgra.as_ref().expect("checked above");
            let mut y_min: Option<usize> = None;
            let mut y_max: usize = 0;
            for y in 0..panel_h {
                let start = y * row_bytes;
                let end = start + row_bytes;
                if prev[start..end] != bgra[start..end] {
                    if y_min.is_none() {
                        y_min = Some(y);
                    }
                    y_max = y;
                }
            }
            let Some(start_y) = y_min else {
                self.desired_bgra = Some(bgra);
                return Ok(TxStats::default());
            };
            let mut sent_wire_bytes = 0usize;
            let mut rects = 0u32;
            let mut y = start_y;
            let mut write_result = Ok(());
            while y <= y_max {
                let band_h = (y_max - y + 1).min(UPDATE_BAND_MAX_ROWS);
                let (header, data) = encode_update_band(
                    self.model,
                    self.rom_version,
                    y as u16,
                    band_h as u16,
                    &bgra,
                    self.update_count,
                );
                self.update_count = self.update_count.wrapping_add(1);
                let query = encode_query_status();
                sent_wire_bytes += header.len() + data.len() + query.len();
                rects += 1;
                if let Err(error) = self
                    .write_all(&header)
                    .and_then(|()| self.write_all(&data))
                    .and_then(|()| self.write_all(&query))
                {
                    write_result = Err(error);
                    break;
                }
                self.drain_read(Duration::from_millis(200));
                y += band_h;
            }
            write_result.map(|()| (sent_wire_bytes, rects))
        };

        match result {
            Ok((sent_wire_bytes, rects)) => {
                self.prev_bgra = Some(bgra.clone());
                self.desired_bgra = Some(bgra);
                self.desired_critical = false;
                Ok(TxStats {
                    sent_wire_bytes,
                    payload_bytes: sent_wire_bytes,
                    rects,
                    critical: u64::from(full),
                    cycles: 1,
                    ..TxStats::default()
                })
            }
            Err(error) => {
                self.prev_bgra = None;
                self.desired_bgra = Some(bgra);
                Err(TransmitError::Display(error))
            }
        }
    }

    fn send_full_bgra(&mut self, bgra: &[u8]) -> Result<(usize, u32), DisplayError> {
        let pre = encode_pre_update_bitmap();
        let start = encode_start_display_bitmap();
        let header = encode_display_bitmap_header(self.model);
        let payload = encode_full_image_payload(bgra);
        let query = encode_query_status();
        self.write_all(&pre)?;
        self.write_all(&start)?;
        self.write_all(&header)?;
        self.write_all(&payload)?;
        self.drain_read(Duration::from_millis(500));
        self.write_all(&query)?;
        self.drain_read(Duration::from_millis(300));
        let wire = pre.len() + start.len() + header.len() + payload.len() + query.len();
        Ok((wire, 1))
    }

    pub fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        self.write_all(&encode_set_brightness(percent))
    }

    pub fn screen_off(&mut self) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        self.write_all(&encode_stop_video())?;
        self.write_all(&encode_stop_media())?;
        self.drain_read(Duration::from_millis(200));
        self.write_all(&encode_screen_off())
    }

    pub fn screen_on(&mut self, brightness_percent: u8) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        self.write_all(&encode_stop_video())?;
        self.write_all(&encode_stop_media())?;
        self.drain_read(Duration::from_millis(300));
        self.write_all(&encode_set_brightness(brightness_percent))?;
        self.write_all(&encode_options(false))
    }

    pub fn clear(&mut self) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        let pixels = usize::from(self.model.width()) * usize::from(self.model.height());
        let white = vec![0xFFu8; pixels * 4];
        let _ = self.send_full_bgra(&white)?;
        self.prev_bgra = Some(white);
        Ok(())
    }

    pub fn reset(&mut self) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        let result = self.write_all(&encode_restart());
        self.connected = false;
        self.prev_bgra = None;
        result
    }

    fn drain_read(&mut self, timeout: Duration) {
        let mut total = 0usize;
        let first = self.transport.read_timeout(timeout).unwrap_or_default();
        if first.is_empty() {
            return;
        }
        total += first.len();
        for _ in 1..16 {
            if total >= 16_384 {
                break;
            }
            let next = self
                .transport
                .read_timeout(Duration::from_millis(50))
                .unwrap_or_default();
            if next.is_empty() {
                break;
            }
            total += next.len();
        }
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), DisplayError> {
        let mut offset = 0usize;
        let mut stall_start: Option<Instant> = None;
        while offset < data.len() {
            let chunk_end = (offset + 4096).min(data.len());
            match self.transport.write(&data[offset..chunk_end]) {
                Ok(0) => {
                    let start = *stall_start.get_or_insert_with(Instant::now);
                    if start.elapsed() >= WRITE_STALL_TIMEOUT {
                        let error = SerialError::Stalled {
                            written: offset,
                            total: data.len(),
                        };
                        eprintln!("kurobe: display: rev-c write error: {error}");
                        self.connected = false;
                        self.prev_bgra = None;
                        return Err(DisplayError::LinkLost(error.to_string()));
                    }
                    if self.delays {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                Ok(count) => {
                    offset += count.min(chunk_end - offset);
                    stall_start = None;
                }
                Err(error) => {
                    eprintln!("kurobe: display: rev-c write error: {error}");
                    self.connected = false;
                    self.prev_bgra = None;
                    return Err(DisplayError::LinkLost(error.to_string()));
                }
            }
        }
        Ok(())
    }
}
