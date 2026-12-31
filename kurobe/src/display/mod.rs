pub mod device;
pub mod recovery;
pub mod rev_c;
pub mod transport;

use std::fmt::{self, Formatter};
use std::time::{Duration, Instant};

use crate::protocol::{
    CLEAR, DEFAULT_WRITE_STALL_TIMEOUT, FLOOD_BYTES, FLOOD_CHUNK, HELLO_DELAY, INIT_STEP_DELAY,
    PANEL_H, PANEL_ORIENTATION, PANEL_W, ProtocolError, RESET, RevARevision, SCREEN_OFF, SCREEN_ON,
    classify_hello_reply, command_packet, encode_bitmap_header, encode_orientation,
    encode_set_brightness_percent, hello_packet, validate_bitmap_region,
};
use transport::{SerialError, SerialTransport};

#[derive(Debug, Clone)]
pub struct DisplayConfig {
    pub write_stall_timeout: Duration,
    pub flood_bytes: usize,
    pub delays: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            write_stall_timeout: DEFAULT_WRITE_STALL_TIMEOUT,
            flood_bytes: FLOOD_BYTES,
            delays: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayError {
    Protocol(ProtocolError),
    LinkLost(String),
    NotConnected,
}

impl fmt::Display for DisplayError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(error) => write!(f, "{error}"),
            Self::LinkLost(cause) => write!(f, "display link lost: {cause}"),
            Self::NotConnected => write!(f, "display not connected"),
        }
    }
}

impl std::error::Error for DisplayError {}

pub struct Display<T: SerialTransport> {
    transport: T,
    config: DisplayConfig,
    connected: bool,
    needs_flood: bool,
    revision: RevARevision,
}

impl<T: SerialTransport> Display<T> {
    pub fn new(transport: T, config: DisplayConfig, needs_flood: bool) -> Self {
        Self {
            transport,
            config,
            connected: false,
            needs_flood,
            revision: RevARevision::Unknown,
        }
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn needs_flood(&self) -> bool {
        self.needs_flood
    }

    pub fn revision(&self) -> RevARevision {
        self.revision
    }

    fn mark_link_lost(&mut self, error: SerialError) -> DisplayError {
        self.connected = false;
        self.needs_flood = true;
        DisplayError::LinkLost(error.to_string())
    }

    fn write_bytes(&mut self, data: &[u8]) -> Result<(), SerialError> {
        let mut offset = 0usize;
        let mut stall_start: Option<Instant> = None;
        while offset < data.len() {
            match self.transport.write(&data[offset..]) {
                Ok(0) => {
                    let start = *stall_start.get_or_insert_with(Instant::now);
                    if start.elapsed() >= self.config.write_stall_timeout {
                        return Err(SerialError::Stalled {
                            written: offset,
                            total: data.len(),
                        });
                    }
                    if self.config.delays {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                Ok(count) => {
                    offset += count.min(data.len() - offset);
                    stall_start = None;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), DisplayError> {
        match self.write_bytes(data) {
            Ok(()) => Ok(()),
            Err(error) => Err(self.mark_link_lost(error)),
        }
    }

    fn flush_transport(&mut self) -> Result<(), DisplayError> {
        let result = self.transport.flush();
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(self.mark_link_lost(error)),
        }
    }

    pub fn connect(&mut self, brightness_percent: u8) -> Result<Vec<u8>, DisplayError> {
        let result = self.connect_steps(brightness_percent);
        if result.is_err() {
            self.connected = false;
            self.needs_flood = true;
        }
        result
    }

    fn connect_steps(&mut self, brightness_percent: u8) -> Result<Vec<u8>, DisplayError> {
        if self.needs_flood {
            self.flood()?;
            self.needs_flood = false;
            if self.config.delays {
                std::thread::sleep(INIT_STEP_DELAY);
            }
        }

        let reply = self.send_hello()?;
        self.revision = classify_hello_reply(&reply);

        self.send_command(SCREEN_ON)?;
        if self.config.delays {
            std::thread::sleep(INIT_STEP_DELAY);
        }

        let orientation = encode_orientation(PANEL_ORIENTATION, PANEL_W, PANEL_H)
            .map_err(DisplayError::Protocol)?;
        self.write_all(&orientation)?;
        self.flush_transport()?;
        if self.config.delays {
            std::thread::sleep(INIT_STEP_DELAY);
        }

        let brightness =
            encode_set_brightness_percent(brightness_percent).map_err(DisplayError::Protocol)?;
        self.write_all(&brightness)?;
        self.flush_transport()?;
        if self.config.delays {
            std::thread::sleep(INIT_STEP_DELAY);
        }

        self.connected = true;
        Ok(reply)
    }

    pub fn disconnect(&mut self) {
        self.connected = false;
    }

    pub fn flood(&mut self) -> Result<(), DisplayError> {
        let zeros = vec![0u8; FLOOD_CHUNK];
        let mut remaining = self.config.flood_bytes;
        while remaining > 0 {
            let chunk = remaining.min(FLOOD_CHUNK);
            self.write_all(&zeros[..chunk])?;
            remaining -= chunk;
        }
        self.flush_transport()?;
        Ok(())
    }

    pub fn send_hello(&mut self) -> Result<Vec<u8>, DisplayError> {
        let _ = self.transport.reset_input();
        let packet = hello_packet();
        self.write_all(&packet)?;
        self.flush_transport()?;
        if self.config.delays {
            std::thread::sleep(HELLO_DELAY);
        }
        let mut reply = self.transport.read_timeout(HELLO_DELAY).unwrap_or_default();
        reply.truncate(6);
        let _ = self.transport.reset_input();
        Ok(reply)
    }

    pub fn send_command(&mut self, cmd: u8) -> Result<(), DisplayError> {
        let packet = command_packet(cmd);
        self.write_all(&packet)?;
        self.flush_transport()?;
        Ok(())
    }

    pub fn screen_on(&mut self) -> Result<(), DisplayError> {
        self.send_command(SCREEN_ON)
    }

    pub fn screen_off(&mut self) -> Result<(), DisplayError> {
        self.send_command(SCREEN_OFF)
    }

    pub fn clear(&mut self) -> Result<(), DisplayError> {
        self.send_command(CLEAR)
    }

    pub fn reset(&mut self) -> Result<(), DisplayError> {
        self.send_command(RESET)
    }

    pub fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        let packet = encode_set_brightness_percent(percent).map_err(DisplayError::Protocol)?;
        self.write_all(&packet)?;
        self.flush_transport()?;
        Ok(())
    }

    pub fn send_bitmap(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        payload: &[u8],
    ) -> Result<usize, DisplayError> {
        if !self.connected {
            return Err(DisplayError::NotConnected);
        }
        let (ex, ey) = validate_bitmap_region(x, y, w, h).map_err(DisplayError::Protocol)?;
        let expected = usize::from(w) * usize::from(h) * 2;
        if payload.len() != expected {
            return Err(DisplayError::Protocol(
                ProtocolError::PayloadLengthMismatch {
                    expected,
                    got: payload.len(),
                },
            ));
        }
        let header = encode_bitmap_header(x, y, ex, ey).map_err(DisplayError::Protocol)?;
        self.write_all(&header)?;
        if self.config.delays {
            let chunk_size = (usize::from(w) * 8).max(256);
            for chunk in payload.chunks(chunk_size) {
                self.write_all(chunk)?;
            }
        } else {
            self.write_all(payload)?;
        }
        Ok(payload.len())
    }

    pub fn flush(&mut self) -> Result<(), DisplayError> {
        self.flush_transport()
    }
}
