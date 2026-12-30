use std::fmt::{self, Display, Formatter};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SerialError {
    Io(String),
    Stalled { written: usize, total: usize },
}

impl Display for SerialError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "serial I/O error: {message}"),
            Self::Stalled { written, total } => {
                write!(f, "serial write stalled after {written} of {total} bytes")
            }
        }
    }
}

impl std::error::Error for SerialError {}

pub trait SerialTransport {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError>;
    fn flush(&mut self) -> Result<(), SerialError>;
    fn reset_input(&mut self) -> Result<(), SerialError>;
    fn read_timeout(&mut self, timeout: Duration) -> Result<Vec<u8>, SerialError>;
}

pub struct RealSerialTransport {
    port: Box<dyn serialport::SerialPort>,
}

impl RealSerialTransport {
    pub fn open(path: &Path) -> Result<Self, SerialError> {
        let mut port = serialport::new(path.to_string_lossy(), 115_200)
            .data_bits(serialport::DataBits::Eight)
            .parity(serialport::Parity::None)
            .stop_bits(serialport::StopBits::One)
            .flow_control(serialport::FlowControl::Hardware)
            .dtr_on_open(true)
            .open()
            .map_err(|e| SerialError::Io(e.to_string()))?;
        port.write_data_terminal_ready(true)
            .map_err(|e| SerialError::Io(e.to_string()))?;
        port.clear(serialport::ClearBuffer::Input)
            .map_err(|e| SerialError::Io(e.to_string()))?;
        Ok(Self { port })
    }
}

impl SerialTransport for RealSerialTransport {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError> {
        self.port
            .write(buf)
            .map_err(|e| SerialError::Io(e.to_string()))
    }

    fn flush(&mut self) -> Result<(), SerialError> {
        self.port
            .flush()
            .map_err(|e| SerialError::Io(e.to_string()))
    }

    fn reset_input(&mut self) -> Result<(), SerialError> {
        self.port
            .clear(serialport::ClearBuffer::Input)
            .map_err(|e| SerialError::Io(e.to_string()))
    }

    fn read_timeout(&mut self, timeout: Duration) -> Result<Vec<u8>, SerialError> {
        self.port
            .set_timeout(timeout)
            .map_err(|e| SerialError::Io(e.to_string()))?;
        let mut buf = [0u8; 64];
        match self.port.read(&mut buf) {
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e)
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                Ok(Vec::new())
            }
            Err(e) => Err(SerialError::Io(e.to_string())),
        }
    }
}
