use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use kurobe::display::device::{PortInfo, discover_rev_c_ports};
use kurobe::display::rev_c::{
    RevCDisplay, canvas_to_rev_c_bgra, diff_bgra_rects, rgb565_portrait_to_rev_c_bgra,
};
use kurobe::display::transport::{SerialError, SerialTransport};
use kurobe::gfx::canvas::{Canvas, Rgba};
use kurobe::gfx::diff::Rect;
use kurobe::gfx::rgb565::Rgb565Frame;
use kurobe::gfx::rotate::Rotation;
use kurobe::protocol_rev_c::{
    MAX_REV_C_UPDATE_RAW_BYTES, REV_C_PACKET_SIZE, RevCModel, encode_display_bitmap_header,
    encode_full_image_payload, encode_hello, encode_options, encode_pre_update_bitmap,
    encode_query_status, encode_screen_off, encode_screen_on, encode_set_brightness,
    encode_start_display_bitmap, encode_stop_media, encode_stop_video, encode_update_band,
    encode_update_rects, finalize_update_packet,
};

#[test]
fn rev_c_command_packets_are_250_byte_aligned() {
    let hello = encode_hello();
    assert_eq!(hello.len(), REV_C_PACKET_SIZE);
    assert_eq!(
        &hello[..12],
        &[
            0x01, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xC5, 0xD3
        ]
    );

    for (percent, expected) in [(0, 0u8), (50, 127u8), (100, 255u8)] {
        let packet = encode_set_brightness(percent);
        assert_eq!(packet.len(), REV_C_PACKET_SIZE);
        assert_eq!(
            &packet[..11],
            &[
                0x7B, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, expected
            ]
        );
    }

    let options = encode_options(false);
    assert_eq!(options.len(), REV_C_PACKET_SIZE);
    assert_eq!(options[0], 0x7D);
    assert_eq!(options[13], 0x00);
    assert_eq!(encode_options(true)[13], 0x01);

    assert_eq!(encode_stop_video().len(), REV_C_PACKET_SIZE);
    assert_eq!(encode_stop_video()[0], 0x79);
    assert_eq!(encode_stop_media().len(), REV_C_PACKET_SIZE);
    assert_eq!(encode_stop_media()[0], 0x96);
    assert_eq!(encode_screen_off()[0], 0x83);
    assert_eq!(encode_screen_off()[6], 0x01);
    assert_eq!(encode_screen_on()[0], 0x83);
    assert_eq!(encode_screen_on()[6], 0x00);

    let start = encode_start_display_bitmap();
    assert_eq!(start.len(), REV_C_PACKET_SIZE);
    assert!(start.iter().all(|&byte| byte == 0x2C));

    for (model, tag) in [
        (RevCModel::Inch21, [0x0E, 0x10]),
        (RevCModel::Inch5, [0x17, 0x70]),
        (RevCModel::Inch88, [0x38, 0x40]),
    ] {
        let header = encode_display_bitmap_header(model);
        assert_eq!(header.len(), REV_C_PACKET_SIZE);
        assert_eq!(&header[..4], &[0xC8, 0xEF, 0x69, 0x00]);
        assert_eq!(&header[4..6], &tag);
        assert_eq!(&header[6..8], &[0x0E, 0x10]);
    }
}

#[test]
fn rev_c_full_image_and_update_band_framing() {
    let mut bgra = vec![0xAAu8; 251];
    bgra[248] = 0x11;
    bgra[249] = 0x22;
    let full = encode_full_image_payload(&bgra);
    assert_eq!(full.len(), 500);
    assert_eq!(full[248], 0x11);
    assert_eq!(full[249], 0x00);
    assert_eq!(full[250], 0x22);

    let panel_bgra = vec![0x55u8; 480 * 480 * 4];
    let (hdr21, data21) = encode_update_band(RevCModel::Inch21, 95, 10, 1, &panel_bgra, 7);
    assert_eq!(hdr21.len(), REV_C_PACKET_SIZE);
    assert_eq!(hdr21[0], 0xCC);
    let expected_raw_len_21: usize = 5 + 480 * 3;
    let expected_size_21 = (expected_raw_len_21 + 2) as u32;
    assert_eq!(
        u32::from_be_bytes([0, hdr21[4], hdr21[5], hdr21[6]]),
        expected_size_21
    );
    assert_eq!(
        u32::from_be_bytes([hdr21[10], hdr21[11], hdr21[12], hdr21[13]]),
        7
    );
    assert_eq!(data21.len() % REV_C_PACKET_SIZE, 0);
    let expected_chunks_21 = expected_size_21 as usize / 249
        + usize::from(!(expected_size_21 as usize).is_multiple_of(249));
    let payload_end_21 = expected_raw_len_21 + (expected_chunks_21 - 1);
    assert_eq!(&data21[payload_end_21..payload_end_21 + 2], &[0xEF, 0x69]);
    assert_eq!(data21[249], 0x00);

    // Boundary safety: separator positions (every 250th byte before the end) are always 0x00.
    for len in (247..=253).chain(496..=502) {
        let raw = vec![0xAAu8; len];
        let (hdr, data) = finalize_update_packet(raw, 42);
        assert_eq!(
            u32::from_be_bytes([0, hdr[4], hdr[5], hdr[6]]),
            (len + 2) as u32
        );
        assert_eq!(data.len() % REV_C_PACKET_SIZE, 0);
        let unframed: Vec<u8> = data
            .chunks(REV_C_PACKET_SIZE)
            .enumerate()
            .flat_map(|(idx, chunk)| {
                let is_last = (idx + 1) * REV_C_PACKET_SIZE == data.len();
                if !is_last {
                    assert_eq!(chunk[249], 0x00, "separator collided for len={len}");
                    &chunk[..249]
                } else {
                    chunk
                }
            })
            .copied()
            .collect();
        assert_eq!(&unframed[len..len + 2], &[0xEF, 0x69]);
    }

    let panel_bgra_5 = vec![0x33u8; 800 * 480 * 4];
    let (hdr5, _data5) = encode_update_band(RevCModel::Inch5, 92, 0, 1, &panel_bgra_5, 1);
    let expected_raw_len_5 = 5 + 800 * 4;
    let expected_size_5 = (expected_raw_len_5 + 2) as u32;
    assert_eq!(
        u32::from_be_bytes([0, hdr5[4], hdr5[5], hdr5[6]]),
        expected_size_5
    );
    assert_eq!(
        RevCModel::from_hello_id("chs_21inch.dev1_rom1.88"),
        Some(RevCModel::Inch21)
    );
    assert_eq!(
        RevCModel::from_hello_id("chs_5inch.dev1_rom1.88"),
        Some(RevCModel::Inch5)
    );
    assert_eq!(
        RevCModel::from_hello_id("chs_88inch.dev1_rom1.90"),
        Some(RevCModel::Inch88)
    );
    assert_eq!(RevCModel::from_hello_id("unknown"), None);
}

#[test]
fn rev_c_encode_update_rects_batches_and_splits() {
    let panel_bgra = vec![0x44u8; 800 * 480 * 4];
    let rects = vec![
        Rect {
            x: 10,
            y: 5,
            w: 4,
            h: 2,
        },
        Rect {
            x: 300,
            y: 120,
            w: 3,
            h: 1,
        },
    ];
    let batches = encode_update_rects(RevCModel::Inch5, 88, &rects, &panel_bgra, 9);
    assert_eq!(batches.len(), 1);
    let (hdr, data) = &batches[0];
    let expected_raw_len = (5 + 4 * 3) * 2 + (5 + 3 * 3);
    assert_eq!(
        u32::from_be_bytes([0, hdr[4], hdr[5], hdr[6]]),
        (expected_raw_len + 2) as u32
    );
    assert_eq!(u32::from_be_bytes([hdr[10], hdr[11], hdr[12], hdr[13]]), 9);
    let first_offset = u32::from_be_bytes([0, data[0], data[1], data[2]]);
    let first_w = u16::from_be_bytes([data[3], data[4]]);
    assert_eq!(first_offset, 5 * 800 + 10);
    assert_eq!(first_w, 4);
    let third_row_pos = (5 + 4 * 3) * 2;
    let third_offset = u32::from_be_bytes([
        0,
        data[third_row_pos],
        data[third_row_pos + 1],
        data[third_row_pos + 2],
    ]);
    let third_w = u16::from_be_bytes([data[third_row_pos + 3], data[third_row_pos + 4]]);
    assert_eq!(third_offset, 120 * 800 + 300);
    assert_eq!(third_w, 3);

    let big_rect = [Rect {
        x: 0,
        y: 0,
        w: 800,
        h: 20,
    }];
    let split = encode_update_rects(RevCModel::Inch5, 88, &big_rect, &panel_bgra, 10);
    assert!(split.len() > 1);
    for (idx, (header, _)) in split.iter().enumerate() {
        let size = u32::from_be_bytes([0, header[4], header[5], header[6]]) as usize;
        assert!(size - 2 <= MAX_REV_C_UPDATE_RAW_BYTES);
        assert_eq!(
            u32::from_be_bytes([header[10], header[11], header[12], header[13]]),
            10 + idx as u32
        );
    }
}

#[test]
fn rev_c_discover_ports_identifies_companion_and_awake() {
    let ports = vec![
        PortInfo {
            path: PathBuf::from("/dev/ttyACM0"),
            vid: 0x1D6B,
            pid: 0x0106,
            serial: Some("20080411".to_string()),
        },
        PortInfo {
            path: PathBuf::from("/dev/ttyACM1"),
            vid: 0x1A86,
            pid: 0xCA21,
            serial: Some("CT21INCH".to_string()),
        },
    ];
    let discovery = discover_rev_c_ports(&ports, None);
    assert_eq!(discovery.model, RevCModel::Inch21);
    assert_eq!(
        discovery.awake.as_ref().map(|p| p.path.as_path()),
        Some(PathBuf::from("/dev/ttyACM0").as_path())
    );
    assert_eq!(
        discovery.wake_trigger.as_ref().map(|p| p.path.as_path()),
        Some(PathBuf::from("/dev/ttyACM1").as_path())
    );
}

#[derive(Default)]
struct MockState {
    writes: Vec<Vec<u8>>,
    hello_reply: Vec<u8>,
}

struct MockTransport {
    state: Rc<RefCell<MockState>>,
}

impl SerialTransport for MockTransport {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError> {
        self.state.borrow_mut().writes.push(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<(), SerialError> {
        Ok(())
    }

    fn reset_input(&mut self) -> Result<(), SerialError> {
        Ok(())
    }

    fn read_timeout(&mut self, _timeout: Duration) -> Result<Vec<u8>, SerialError> {
        Ok(std::mem::take(&mut self.state.borrow_mut().hello_reply))
    }
}

#[test]
fn rev_c_display_connect_full_frame_and_partial_update() {
    let state = Rc::new(RefCell::new(MockState {
        writes: Vec::new(),
        hello_reply: b"chs_5inch.dev1_rom1.87\0".to_vec(),
    }));
    let transport = MockTransport {
        state: Rc::clone(&state),
    };
    let mut display = RevCDisplay::connect(
        transport,
        RevCModel::Inch21,
        Some(RevCModel::Inch21),
        50,
        90,
        false,
    )
    .unwrap();
    assert_eq!(display.rom_version(), 87);
    {
        let writes = &state.borrow().writes;
        assert_eq!(writes[0], encode_hello());
        assert_eq!(writes[1], encode_stop_video());
        assert_eq!(writes[2], encode_stop_media());
        assert_eq!(writes[3], encode_set_brightness(50));
        assert_eq!(writes[4], encode_options(false));
    }

    state.borrow_mut().writes.clear();
    let canvas = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    let frame = Rgb565Frame::from_canvas(&canvas, Rotation::Deg90);
    display.submit_frame(frame, false);
    let stats = display.run_cycle().unwrap();
    assert_eq!(stats.critical, 1);
    assert_eq!(stats.rects, 1);
    {
        let writes = &state.borrow().writes;
        assert_eq!(writes[0], encode_pre_update_bitmap());
        assert_eq!(writes[1], encode_start_display_bitmap());
        assert_eq!(writes[2], encode_display_bitmap_header(RevCModel::Inch21));
        assert_eq!(writes[writes.len() - 1], encode_query_status());
        let payload_len: usize = writes[3..writes.len() - 1].iter().map(Vec::len).sum();
        assert_eq!(payload_len % REV_C_PACKET_SIZE, 0);
        assert!(payload_len > 480 * 480 * 4);
    }

    state.borrow_mut().writes.clear();
    let mut changed = canvas.clone();
    changed.put_pixel(10, 10, Rgba::rgb(255, 0, 0));
    let frame2 = Rgb565Frame::from_canvas(&changed, Rotation::Deg90);
    display.submit_frame(frame2, false);
    let stats2 = display.run_cycle().unwrap();
    assert_eq!(stats2.critical, 0);
    assert_eq!(stats2.rects, 1);
    {
        let writes = &state.borrow().writes;
        assert_eq!(writes.len(), 3);
        assert_eq!(writes[0][0], 0xCC);
        assert_eq!(writes[2], encode_query_status());
    }
}

#[test]
fn rgb565_portrait_to_rev_c_bgra_unrotates_and_centers() {
    let mut canvas = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    canvas.put_pixel(12, 34, Rgba::rgb(255, 0, 0));
    for rotation in [Rotation::Deg90, Rotation::Deg270] {
        let frame = Rgb565Frame::from_canvas(&canvas, rotation);
        let bgra = rgb565_portrait_to_rev_c_bgra(&frame, RevCModel::Inch21, rotation.degrees());
        assert_eq!(bgra.len(), 480 * 480 * 4);
        let index = ((34 + 80) * 480 + 12) * 4;
        assert_eq!(&bgra[index..index + 4], &[0, 0, 255, 255]);
    }

    let full_red = Canvas::new(480, 320, Rgba::rgb(255, 0, 0)).unwrap();
    let frame5 = Rgb565Frame::from_canvas(&full_red, Rotation::Deg90);
    let mut bgra5_canvas = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    bgra5_canvas.put_pixel(0, 0, Rgba::rgb(0, 0, 0));
    bgra5_canvas.put_pixel(240, 160, Rgba::rgb(255, 0, 0));
    let bgra5 = rgb565_portrait_to_rev_c_bgra(&frame5, RevCModel::Inch5, 90);
    assert_eq!(bgra5.len(), 800 * 480 * 4);
    let center_5 = (240 * 800 + 400) * 4;
    assert_eq!(&bgra5[center_5..center_5 + 4], &[0, 0, 255, 255]);

    let frame5_margin = Rgb565Frame::from_canvas(&bgra5_canvas, Rotation::Deg90);
    let bgra5_margin = rgb565_portrait_to_rev_c_bgra(&frame5_margin, RevCModel::Inch5, 90);
    assert_eq!(&bgra5_margin[0..4], &[0, 0, 0, 255]);
    assert_eq!(
        &bgra5_margin[(240 * 800 + 40) * 4..(240 * 800 + 40) * 4 + 4],
        &[0, 0, 0, 255]
    );
}

#[test]
fn rev_c_diff_bgra_rects_detects_disjoint_2d_regions() {
    let w = 80;
    let h = 40;
    let prev = vec![0u8; w * h * 4];
    let mut cur = prev.clone();
    // Two disjoint changed pixels separated beyond merge_gap (16 px)
    let p1 = (4 * w + 6) * 4;
    cur[p1..p1 + 4].copy_from_slice(&[10, 20, 255, 255]);
    let p2 = (30 * w + 60) * 4;
    cur[p2..p2 + 4].copy_from_slice(&[200, 100, 50, 255]);

    let rects = diff_bgra_rects(&prev, &cur, w, h, 8, 16);
    assert_eq!(
        rects,
        vec![
            Rect {
                x: 6,
                y: 4,
                w: 1,
                h: 1
            },
            Rect {
                x: 60,
                y: 30,
                w: 1,
                h: 1
            },
        ]
    );
    assert!(diff_bgra_rects(&prev, &prev, w, h, 8, 16).is_empty());
}

#[test]
fn rev_c_canvas_scaling_is_pixel_crisp_and_preserves_full_color() {
    let mut canvas = Canvas::new(480, 320, Rgba::rgb(10, 20, 30)).unwrap();
    // Non-RGB565-aligned colour (low bits set) must survive intact on Rev C.
    let exact = Rgba::rgb(123, 211, 45);
    canvas.put_pixel(10, 10, exact);
    let bgra = canvas_to_rev_c_bgra(&canvas, RevCModel::Inch21);
    assert_eq!(bgra.len(), 480 * 480 * 4);
    let idx = ((10 + 80) * 480 + 10) * 4;
    assert_eq!(&bgra[idx..idx + 4], &[exact.b, exact.g, exact.r, 255]);
    // Neighbouring pixel must stay exact background (no bilinear bleed).
    let n_idx = ((10 + 80) * 480 + 11) * 4;
    assert_eq!(&bgra[n_idx..n_idx + 4], &[30, 20, 10, 255]);
}

#[test]
fn rev_c_redundant_screen_on_and_brightness_are_noops() {
    let state = Rc::new(RefCell::new(MockState {
        writes: Vec::new(),
        hello_reply: b"chs_5inch.dev1_rom1.88\0".to_vec(),
    }));
    let transport = MockTransport {
        state: Rc::clone(&state),
    };
    let mut display =
        RevCDisplay::connect(transport, RevCModel::Inch5, None, 75, 90, false).unwrap();
    state.borrow_mut().writes.clear();

    // Already on at 75%: no wire traffic.
    display.set_brightness(75).unwrap();
    display.screen_on(75).unwrap();
    assert!(state.borrow().writes.is_empty());

    // Changing brightness while on emits only one SET_BRIGHTNESS packet.
    display.set_brightness(40).unwrap();
    assert_eq!(state.borrow().writes.len(), 1);
    assert_eq!(state.borrow().writes[0], encode_set_brightness(40));

    // screen_off then redundant screen_off only transmits once.
    state.borrow_mut().writes.clear();
    display.screen_off().unwrap();
    display.screen_off().unwrap();
    assert_eq!(state.borrow().writes.len(), 3);
    assert_eq!(state.borrow().writes[0], encode_stop_video());
    assert_eq!(state.borrow().writes[1], encode_stop_media());
    assert_eq!(state.borrow().writes[2], encode_screen_off());

    // Waking back up re-initializes and updates brightness.
    state.borrow_mut().writes.clear();
    display.screen_on(80).unwrap();
    assert_eq!(state.borrow().writes.len(), 4);
    assert_eq!(state.borrow().writes[2], encode_set_brightness(80));
    assert_eq!(state.borrow().writes[3], encode_options(false));
}

#[test]
fn rev_c_large_diff_promotes_to_full_frame() {
    let state = Rc::new(RefCell::new(MockState {
        writes: Vec::new(),
        hello_reply: b"chs_5inch.dev1_rom1.88\0".to_vec(),
    }));
    let transport = MockTransport {
        state: Rc::clone(&state),
    };
    let mut display =
        RevCDisplay::connect(transport, RevCModel::Inch5, None, 100, 90, false).unwrap();

    let black = Canvas::new(480, 320, Rgba::rgb(0, 0, 0)).unwrap();
    display.submit_canvas(&black, false);
    assert_eq!(display.run_cycle().unwrap().critical, 1);

    state.borrow_mut().writes.clear();
    // Flip entire canvas -> must promote to 0xC8 full frame instead of many 0xCC bands.
    let white = Canvas::new(480, 320, Rgba::rgb(255, 255, 255)).unwrap();
    display.submit_canvas(&white, false);
    let stats = display.run_cycle().unwrap();
    assert_eq!(stats.rects, 1);
    let writes = &state.borrow().writes;
    assert_eq!(writes[0], encode_pre_update_bitmap());
    assert_eq!(writes[1], encode_start_display_bitmap());
    assert_eq!(writes[2], encode_display_bitmap_header(RevCModel::Inch5));
    assert_eq!(writes[writes.len() - 1], encode_query_status());
}

#[test]
fn rev_c_canvas_native_800x480_copies_1to1() {
    let mut canvas = Canvas::new(800, 480, Rgba::rgb(12, 34, 56)).unwrap();
    canvas.put_pixel(799, 479, Rgba::rgb(201, 102, 53));
    let bgra = canvas_to_rev_c_bgra(&canvas, RevCModel::Inch5);
    assert_eq!(bgra.len(), 800 * 480 * 4);
    assert_eq!(&bgra[0..4], &[56, 34, 12, 255]);
    let last = (479 * 800 + 799) * 4;
    assert_eq!(&bgra[last..last + 4], &[53, 102, 201, 255]);
}
