use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::display::DisplayError;
use crate::display::transport::{SerialError, SerialTransport};
use crate::gfx::canvas::Canvas;
use crate::gfx::diff::Rect;
use crate::gfx::rgb565::Rgb565Frame;
use crate::protocol_rev_c::{
    REV_C_DEFAULT_ROM_VERSION, RevCModel, encode_display_bitmap_header, encode_full_image_payload,
    encode_hello, encode_options, encode_pre_update_bitmap, encode_query_status, encode_restart,
    encode_screen_off, encode_set_brightness, encode_start_display_bitmap, encode_stop_media,
    encode_stop_video, encode_update_rects, parse_hello_response,
};
use crate::tx::transmitter::{TransmitError, TxStats};

const LOGICAL_W: usize = 480;
const LOGICAL_H: usize = 320;
const DIFF_TILE_PX: usize = 8;
const DIFF_MERGE_GAP_PX: usize = 16;
const MAX_PARTIAL_BATCHES: usize = 24;
const MAX_SILENT_STATUS: u8 = 3;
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

fn scale_bgra_nearest(src: &[[u8; 4]], src_w: usize, src_h: usize, model: RevCModel) -> Vec<u8> {
    let panel_w = usize::from(model.width());
    let panel_h = usize::from(model.height());
    let bg = src.first().copied().unwrap_or([0, 0, 0, 255]);
    let mut out = Vec::with_capacity(panel_w * panel_h * 4);
    for _ in 0..(panel_w * panel_h) {
        out.extend_from_slice(&bg);
    }

    if src.is_empty() || src_w == 0 || src_h == 0 {
        return out;
    }

    let scale_x = panel_w as f64 / src_w as f64;
    let scale_y = panel_h as f64 / src_h as f64;
    let scale = scale_x.min(scale_y);
    let dst_w = ((src_w as f64 * scale).round() as usize).clamp(1, panel_w);
    let dst_h = ((src_h as f64 * scale).round() as usize).clamp(1, panel_h);
    let ox = (panel_w - dst_w) / 2;
    let oy = (panel_h - dst_h) / 2;

    for dy in 0..dst_h {
        let sy = (dy * src_h) / dst_h;
        let py = oy + dy;
        for dx in 0..dst_w {
            let sx = (dx * src_w) / dst_w;
            let px = ox + dx;
            let bgra = src[sy * src_w + sx];
            let index = (py * panel_w + px) * 4;
            out[index..index + 4].copy_from_slice(&bgra);
        }
    }
    out
}

pub fn canvas_to_rev_c_bgra(canvas: &Canvas, model: RevCModel) -> Vec<u8> {
    let src_w = canvas.width() as usize;
    let src_h = canvas.height() as usize;
    let panel_w = usize::from(model.width());
    let panel_h = usize::from(model.height());
    if src_w == panel_w && src_h == panel_h {
        let mut out = Vec::with_capacity(panel_w * panel_h * 4);
        for pixel in canvas.pixels() {
            out.extend_from_slice(&[pixel.b, pixel.g, pixel.r, 255]);
        }
        return out;
    }
    let mut src = Vec::with_capacity(src_w * src_h);
    for pixel in canvas.pixels() {
        src.push([pixel.b, pixel.g, pixel.r, 255]);
    }
    scale_bgra_nearest(&src, src_w, src_h, model)
}

pub fn rgb565_portrait_to_rev_c_bgra(
    frame: &Rgb565Frame,
    model: RevCModel,
    source_rotate: u16,
) -> Vec<u8> {
    if frame.pixels.is_empty() {
        return scale_bgra_nearest(&[], 0, 0, model);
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
    scale_bgra_nearest(&logical, LOGICAL_W, LOGICAL_H, model)
}

fn trim_bgra_rect(
    prev: &[u8],
    cur: &[u8],
    panel_w: usize,
    rect: (usize, usize, usize, usize),
) -> Option<Rect> {
    let (x0, y0, x1, y1) = rect;
    let mut min_x = usize::MAX;
    let mut min_y = usize::MAX;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut found = false;
    for y in y0..y1 {
        let row_base = y * panel_w * 4;
        for x in x0..x1 {
            let idx = row_base + x * 4;
            if prev[idx..idx + 4] != cur[idx..idx + 4] {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !found {
        return None;
    }
    Some(Rect {
        x: min_x as u32,
        y: min_y as u32,
        w: (max_x - min_x + 1) as u32,
        h: (max_y - min_y + 1) as u32,
    })
}

pub fn diff_bgra_rects(
    prev: &[u8],
    cur: &[u8],
    panel_w: usize,
    panel_h: usize,
    tile_px: usize,
    merge_gap_px: usize,
) -> Vec<Rect> {
    let expected = panel_w * panel_h * 4;
    if prev.len() != expected || cur.len() != expected || panel_w == 0 || panel_h == 0 {
        return Vec::new();
    }
    let tile = tile_px.max(1);
    let cols = panel_w.div_ceil(tile);
    let rows = panel_h.div_ceil(tile);
    let gap_tiles = merge_gap_px / tile;
    let mut open: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    let mut raw_rects: Vec<(usize, usize, usize, usize)> = Vec::new();

    for ty in 0..rows {
        let y0 = ty * tile;
        let y1 = (y0 + tile).min(panel_h);
        let mut dirty_cols = Vec::new();
        for tx in 0..cols {
            let x0 = tx * tile;
            let x1 = (x0 + tile).min(panel_w);
            let mut changed = false;
            for y in y0..y1 {
                let start = (y * panel_w + x0) * 4;
                let end = (y * panel_w + x1) * 4;
                if prev[start..end] != cur[start..end] {
                    changed = true;
                    break;
                }
            }
            if changed {
                dirty_cols.push(tx);
            }
        }

        let mut spans: Vec<(usize, usize)> = Vec::new();
        if let Some(&first) = dirty_cols.first() {
            let mut span_start = first;
            let mut span_end = first;
            for &col in &dirty_cols[1..] {
                if col - span_end - 1 <= gap_tiles {
                    span_end = col;
                } else {
                    let px0 = span_start * tile;
                    let px1 = ((span_end + 1) * tile).min(panel_w);
                    spans.push((px0, px1));
                    span_start = col;
                    span_end = col;
                }
            }
            let px0 = span_start * tile;
            let px1 = ((span_end + 1) * tile).min(panel_w);
            spans.push((px0, px1));
        }

        let mut next_open: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
        for span in spans {
            if let Some((oy0, _)) = open.remove(&span) {
                next_open.insert(span, (oy0, y1));
            } else {
                next_open.insert(span, (y0, y1));
            }
        }
        for ((ox0, ox1), (oy0, oy1)) in open.drain() {
            raw_rects.push((ox0, oy0, ox1, oy1));
        }
        open = next_open;
    }

    for ((ox0, ox1), (oy0, oy1)) in open.drain() {
        raw_rects.push((ox0, oy0, ox1, oy1));
    }

    let mut trimmed: Vec<Rect> = raw_rects
        .into_iter()
        .filter_map(|rect| trim_bgra_rect(prev, cur, panel_w, rect))
        .collect();
    trimmed.sort_by_key(|rect| (rect.y, rect.x));
    trimmed
}

pub struct RevCDisplay<T: SerialTransport> {
    transport: T,
    model: RevCModel,
    rom_version: u16,
    source_rotate: u16,
    delays: bool,
    connected: bool,
    panel_on: bool,
    brightness_percent: Option<u8>,
    consecutive_silent_status: u8,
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
            panel_on: false,
            brightness_percent: None,
            consecutive_silent_status: 0,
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
        let _ = display.wait_for_status(Duration::from_millis(300));
        display.write_all(&encode_set_brightness(brightness_percent))?;
        display.write_all(&encode_options(false))?;
        display.connected = true;
        display.panel_on = true;
        display.brightness_percent = Some(brightness_percent);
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

    pub fn submit_canvas(&mut self, canvas: &Canvas, critical: bool) {
        let bgra = canvas_to_rev_c_bgra(canvas, self.model);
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
        let full_frame_wire_estimate = panel_w * panel_h * 4 + 1_000;

        let result = if full {
            self.send_full_bgra(&bgra)
        } else {
            let prev = self.prev_bgra.as_ref().expect("checked above");
            let rects = diff_bgra_rects(
                prev,
                &bgra,
                panel_w,
                panel_h,
                DIFF_TILE_PX,
                DIFF_MERGE_GAP_PX,
            );
            if rects.is_empty() {
                self.desired_bgra = Some(bgra);
                return Ok(TxStats::default());
            }
            let batches = encode_update_rects(
                self.model,
                self.rom_version,
                &rects,
                &bgra,
                self.update_count,
            );
            let total_wire: usize = batches
                .iter()
                .map(|(header, data)| header.len() + data.len() + 250)
                .sum();
            if batches.len() > MAX_PARTIAL_BATCHES || total_wire * 5 > full_frame_wire_estimate * 2
            {
                self.send_full_bgra(&bgra)
            } else {
                let mut sent_wire_bytes = 0usize;
                let rects_count = batches.len() as u32;
                let mut write_result = Ok(());
                for (header, data) in batches {
                    self.update_count = self.update_count.wrapping_add(1);
                    let query = encode_query_status();
                    sent_wire_bytes += header.len() + data.len() + query.len();
                    if let Err(error) = self
                        .write_all(&header)
                        .and_then(|()| self.write_all(&data))
                        .and_then(|()| self.write_all(&query))
                    {
                        write_result = Err(error);
                        break;
                    }
                    let got_reply = self.wait_for_status(Duration::from_millis(400));
                    if self.delays {
                        if got_reply {
                            self.consecutive_silent_status = 0;
                        } else {
                            self.consecutive_silent_status =
                                self.consecutive_silent_status.saturating_add(1);
                            if self.consecutive_silent_status >= MAX_SILENT_STATUS {
                                self.connected = false;
                                self.prev_bgra = None;
                                write_result = Err(DisplayError::LinkLost(
                                    "rev-c display stopped responding to status queries"
                                        .to_string(),
                                ));
                                break;
                            }
                        }
                    }
                }
                write_result.map(|()| (sent_wire_bytes, rects_count))
            }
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
        let _ = self.wait_for_status(Duration::from_millis(800));
        self.write_all(&query)?;
        if self.wait_for_status(Duration::from_millis(400)) {
            self.consecutive_silent_status = 0;
        }
        let wire = pre.len() + start.len() + header.len() + payload.len() + query.len();
        Ok((wire, 1))
    }

    pub fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        if self.brightness_percent == Some(percent) {
            return Ok(());
        }
        self.write_all(&encode_set_brightness(percent))?;
        self.brightness_percent = Some(percent);
        Ok(())
    }

    pub fn screen_off(&mut self) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        if !self.panel_on {
            return Ok(());
        }
        self.write_all(&encode_stop_video())?;
        self.write_all(&encode_stop_media())?;
        let _ = self.wait_for_status(Duration::from_millis(250));
        self.write_all(&encode_screen_off())?;
        self.panel_on = false;
        Ok(())
    }

    pub fn screen_on(&mut self, brightness_percent: u8) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        if self.panel_on {
            return self.set_brightness(brightness_percent);
        }
        self.write_all(&encode_stop_video())?;
        self.write_all(&encode_stop_media())?;
        let _ = self.wait_for_status(Duration::from_millis(300));
        self.write_all(&encode_set_brightness(brightness_percent))?;
        self.write_all(&encode_options(false))?;
        self.panel_on = true;
        self.brightness_percent = Some(brightness_percent);
        self.prev_bgra = None;
        Ok(())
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
        self.panel_on = false;
        self.prev_bgra = None;
        result
    }

    fn wait_for_status(&mut self, timeout: Duration) -> bool {
        let first = self.transport.read_timeout(timeout).unwrap_or_default();
        if first.is_empty() {
            return false;
        }
        if !self.delays {
            return true;
        }
        let mut total = first.len();
        for _ in 0..8 {
            if total >= 16_384 {
                break;
            }
            let pending = self.transport.bytes_to_read().unwrap_or(0);
            if pending == 0 {
                break;
            }
            let next = self
                .transport
                .read_timeout(Duration::from_millis(10))
                .unwrap_or_default();
            if next.is_empty() {
                break;
            }
            total += next.len();
        }
        true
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
