use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use kurobe::display::recovery::{
    RUNNING_FLAG_FILE, clear_running, mark_running, running_flag_path, was_abnormal,
};
use kurobe::display::transport::{SerialError, SerialTransport};
use kurobe::display::{Display, DisplayConfig, DisplayError};
use kurobe::protocol::{
    FLOOD_BYTES, FLOOD_CHUNK, HELLO_DELAY, ProtocolError, encode_set_brightness_percent,
};

#[derive(Default)]
struct MockState {
    writes: Vec<Vec<u8>>,
    flush_calls: usize,
    reset_calls: usize,
    read_reply: Vec<u8>,
    read_error: bool,
    read_timeout_seen: Option<Duration>,
    accept_max: Option<usize>,
    fail_after_calls: Option<usize>,
    write_calls: usize,
}

struct MockTransport {
    state: Rc<RefCell<MockState>>,
}

impl MockTransport {
    fn new() -> (Self, Rc<RefCell<MockState>>) {
        let state = Rc::new(RefCell::new(MockState::default()));
        (
            Self {
                state: Rc::clone(&state),
            },
            state,
        )
    }
}

impl SerialTransport for MockTransport {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError> {
        let mut state = self.state.borrow_mut();
        if let Some(limit) = state.fail_after_calls
            && state.write_calls >= limit
        {
            return Err(SerialError::Io("link down".to_string()));
        }
        let count = state.accept_max.map_or(buf.len(), |max| buf.len().min(max));
        if count == 0 {
            if !buf.is_empty() {
                state.write_calls += 1;
            }
            return Ok(0);
        }
        state.writes.push(buf[..count].to_vec());
        state.write_calls += 1;
        Ok(count)
    }

    fn flush(&mut self) -> Result<(), SerialError> {
        self.state.borrow_mut().flush_calls += 1;
        Ok(())
    }

    fn reset_input(&mut self) -> Result<(), SerialError> {
        self.state.borrow_mut().reset_calls += 1;
        Ok(())
    }

    fn read_timeout(&mut self, timeout: Duration) -> Result<Vec<u8>, SerialError> {
        let mut state = self.state.borrow_mut();
        state.read_timeout_seen = Some(timeout);
        if state.read_error {
            Err(SerialError::Io("read failed".to_string()))
        } else {
            Ok(state.read_reply.clone())
        }
    }
}

fn fast_config() -> DisplayConfig {
    DisplayConfig {
        delays: false,
        ..DisplayConfig::default()
    }
}

fn orientation_packet() -> Vec<u8> {
    vec![0, 0, 0, 0, 0, 121, 100, 1, 64, 1, 224, 0, 0, 0, 0, 0]
}

#[test]
fn serial_error_display_messages() {
    assert_eq!(
        SerialError::Io("boom".to_string()).to_string(),
        "serial I/O error: boom"
    );
    assert_eq!(
        SerialError::Stalled {
            written: 3,
            total: 6
        }
        .to_string(),
        "serial write stalled after 3 of 6 bytes"
    );
}

#[test]
fn init_writes_hello_screen_on_orientation_brightness_in_order() {
    let (mock, state) = MockTransport::new();
    let mut display = Display::new(mock, fast_config(), false);
    display.connect(60).unwrap();
    let state = state.borrow();
    assert_eq!(
        state.writes,
        vec![
            vec![69, 69, 69, 69, 69, 69],
            vec![0, 0, 0, 0, 0, 109],
            orientation_packet(),
            vec![25, 128, 0, 0, 0, 110],
        ]
    );
    assert_eq!(state.flush_calls, 4);
    assert_eq!(state.reset_calls, 2);
    drop(state);
    assert!(display.connected());
    assert!(!display.needs_flood());
}

#[test]
fn orientation_packet_is_written_as_one_contiguous_block() {
    let (mock, state) = MockTransport::new();
    let mut display = Display::new(mock, fast_config(), false);
    display.connect(50).unwrap();
    let state = state.borrow();
    let orientation = orientation_packet();
    assert_eq!(
        state
            .writes
            .iter()
            .filter(|write| write.as_slice() == orientation.as_slice())
            .count(),
        1
    );
}

#[test]
fn flood_writes_exactly_2_2_mb_of_zero_bytes_in_chunks() {
    let (mock, state) = MockTransport::new();
    let mut display = Display::new(mock, fast_config(), true);
    display.connect(50).unwrap();
    let state = state.borrow();
    let zero_chunks: Vec<&Vec<u8>> = state
        .writes
        .iter()
        .filter(|write| !write.is_empty() && write.iter().all(|&byte| byte == 0))
        .collect();
    let zero_total: usize = zero_chunks.iter().map(|chunk| chunk.len()).sum();
    assert_eq!(zero_total, FLOOD_BYTES);
    assert!(zero_chunks.iter().all(|chunk| chunk.len() <= FLOOD_CHUNK));
    assert_eq!(zero_chunks.len(), 34);
    let init_start = zero_chunks.len();
    assert_eq!(state.writes[init_start], vec![69, 69, 69, 69, 69, 69]);
    assert_eq!(state.writes[init_start + 1], vec![0, 0, 0, 0, 0, 109]);
    assert_eq!(state.writes[init_start + 2], orientation_packet());
    assert_eq!(
        state.writes[init_start + 3],
        encode_set_brightness_percent(50).unwrap().to_vec()
    );
    drop(state);
    assert!(display.connected());
    assert!(!display.needs_flood());
}

#[test]
fn partial_writes_are_retried_until_complete() {
    let (mock, state) = MockTransport::new();
    state.borrow_mut().accept_max = Some(3);
    let mut display = Display::new(mock, fast_config(), false);
    display.connect(60).unwrap();
    let state = state.borrow();
    assert!(state.writes.iter().all(|write| write.len() <= 3));
    let actual: Vec<u8> = state.writes.iter().flatten().copied().collect();
    let mut expected = Vec::new();
    expected.extend([69u8; 6]);
    expected.extend([0, 0, 0, 0, 0, 109]);
    expected.extend(orientation_packet());
    expected.extend([25, 128, 0, 0, 0, 110]);
    assert_eq!(actual, expected);
    drop(state);
    assert!(display.connected());
}

#[test]
fn stall_is_reported_as_link_lost_and_requires_flood() {
    let (mock, state) = MockTransport::new();
    state.borrow_mut().accept_max = Some(0);
    let config = DisplayConfig {
        write_stall_timeout: Duration::from_millis(20),
        delays: false,
        ..DisplayConfig::default()
    };
    let mut display = Display::new(mock, config, false);
    let error = display.connect(50).unwrap_err();
    assert_eq!(
        error,
        DisplayError::LinkLost("serial write stalled after 0 of 6 bytes".to_string())
    );
    assert_eq!(
        error.to_string(),
        "display link lost: serial write stalled after 0 of 6 bytes"
    );
    assert!(!display.connected());
    assert!(display.needs_flood());
}

#[test]
fn bitmap_validates_region_and_payload() {
    let (mock, state) = MockTransport::new();
    let mut display = Display::new(mock, fast_config(), false);
    display.connect(50).unwrap();

    let error = display.send_bitmap(0, 0, 321, 10, &[]).unwrap_err();
    assert_eq!(
        error,
        DisplayError::Protocol(ProtocolError::RegionOutOfPanel {
            x: 0,
            y: 0,
            w: 321,
            h: 10
        })
    );
    assert_eq!(error.to_string(), "bitmap region out of panel: 0,0 321x10");
    assert!(display.connected());

    let error = display.send_bitmap(0, 0, 2, 2, &[0, 1, 2]).unwrap_err();
    assert_eq!(
        error,
        DisplayError::Protocol(ProtocolError::PayloadLengthMismatch {
            expected: 8,
            got: 3
        })
    );
    assert_eq!(
        error.to_string(),
        "bitmap payload length mismatch: expected 8, got 3"
    );
    assert!(display.connected());

    let payload = [1u8, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(display.send_bitmap(0, 0, 2, 2, &payload).unwrap(), 8);
    let state = state.borrow();
    assert_eq!(state.writes.len(), 6);
    assert_eq!(state.writes[4], vec![0, 0, 0, 4, 1, 197]);
    assert_eq!(state.writes[5], payload.to_vec());
    assert_eq!(state.flush_calls, 4);
}

#[test]
fn control_commands_encode_zero_coordinate_packets() {
    let (mock, state) = MockTransport::new();
    let mut display = Display::new(mock, fast_config(), false);
    display.connect(50).unwrap();
    display.screen_off().unwrap();
    display.clear().unwrap();
    display.reset().unwrap();
    display.flush().unwrap();
    let state = state.borrow();
    assert_eq!(state.writes.len(), 7);
    assert_eq!(state.writes[4], vec![0, 0, 0, 0, 0, 108]);
    assert_eq!(state.writes[5], vec![0, 0, 0, 0, 0, 102]);
    assert_eq!(state.writes[6], vec![0, 0, 0, 0, 0, 101]);
    assert_eq!(state.flush_calls, 8);
}

#[test]
fn hello_reply_is_returned_when_present() {
    let (mock, state) = MockTransport::new();
    state.borrow_mut().read_reply = vec![1, 2, 3, 4, 5, 6];
    let mut display = Display::new(mock, fast_config(), false);
    let reply = display.connect(50).unwrap();
    assert_eq!(reply, vec![1, 2, 3, 4, 5, 6]);
    assert!(display.connected());
    assert_eq!(state.borrow().read_timeout_seen, Some(HELLO_DELAY));

    let (mock, _state) = MockTransport::new();
    let mut display = Display::new(mock, fast_config(), false);
    assert!(display.connect(50).unwrap().is_empty());
    assert!(display.connected());

    let (mock, state) = MockTransport::new();
    state.borrow_mut().read_error = true;
    let mut display = Display::new(mock, fast_config(), false);
    assert!(display.connect(50).unwrap().is_empty());
    assert!(display.connected());
}

#[test]
fn link_loss_on_bitmap_marks_disconnected() {
    let (mock, state) = MockTransport::new();
    state.borrow_mut().fail_after_calls = Some(5);
    let mut display = Display::new(mock, fast_config(), false);
    display.connect(50).unwrap();
    assert!(display.connected());
    let error = display.send_bitmap(0, 0, 2, 2, &[0u8; 8]).unwrap_err();
    assert_eq!(
        error,
        DisplayError::LinkLost("serial I/O error: link down".to_string())
    );
    assert_eq!(
        error.to_string(),
        "display link lost: serial I/O error: link down"
    );
    assert!(!display.connected());
    assert!(display.needs_flood());
}

#[test]
fn running_flag_mark_clear_and_abnormal_detection() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("state");
    let flag_path = running_flag_path(&state_dir);
    assert_eq!(flag_path, state_dir.join("running.flag"));
    assert_eq!(RUNNING_FLAG_FILE, "running.flag");
    assert!(!was_abnormal(&flag_path));

    let temporary = PathBuf::from(format!("{}.tmp", flag_path.display()));
    mark_running(&flag_path, 4321, 1_700_000_000).unwrap();
    assert_eq!(
        fs::read_to_string(&flag_path).unwrap(),
        "pid=4321\nstarted_at=1700000000\n"
    );
    assert!(was_abnormal(&flag_path));
    assert!(!temporary.exists());

    mark_running(&flag_path, 8765, 1_700_000_001).unwrap();
    assert_eq!(
        fs::read_to_string(&flag_path).unwrap(),
        "pid=8765\nstarted_at=1700000001\n"
    );
    assert!(!temporary.exists());
    assert!(was_abnormal(&flag_path));

    fs::write(&flag_path, "junk").unwrap();
    assert!(was_abnormal(&flag_path));

    clear_running(&flag_path).unwrap();
    assert!(!flag_path.exists());
    assert!(!was_abnormal(&flag_path));
    clear_running(&flag_path).unwrap();
}

#[test]
fn serial_transport_default_bytes_to_read_is_zero() {
    let (mut mock, _state) = MockTransport::new();
    assert_eq!(mock.bytes_to_read().unwrap(), 0);
}

#[test]
fn send_bitmap_chunks_payload_when_delays_enabled() {
    let (mock, state) = MockTransport::new();
    let mut display = Display::new(mock, DisplayConfig::default(), false);
    display.connect(50).unwrap();
    state.borrow_mut().writes.clear();
    let payload = vec![0x5Au8; 100 * 10 * 2]; // 100x10 px = 2000 bytes; chunk = 100*8 = 800 bytes
    assert_eq!(display.send_bitmap(0, 0, 100, 10, &payload).unwrap(), 2000);
    let writes = &state.borrow().writes;
    assert_eq!(writes.len(), 4); // 6-byte header + 800 + 800 + 400
    assert_eq!(writes[1].len(), 800);
    assert_eq!(writes[2].len(), 800);
    assert_eq!(writes[3].len(), 400);
}
