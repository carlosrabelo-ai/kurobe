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
    fn bytes_to_read(&mut self) -> Result<usize, SerialError> {
        Ok(0)
    }
}

pub struct RealSerialTransport {
    port: Box<dyn serialport::SerialPort>,
    default_timeout: Duration,
}

impl RealSerialTransport {
    pub fn open(path: &Path) -> Result<Self, SerialError> {
        Self::open_with_flow_control(
            path,
            serialport::FlowControl::Hardware,
            serialport::ClearBuffer::Input,
            true,
        )
    }

    pub fn open_no_flow_control(path: &Path) -> Result<Self, SerialError> {
        Self::open_with_flow_control(
            path,
            serialport::FlowControl::None,
            serialport::ClearBuffer::All,
            false,
        )
    }

    fn open_with_flow_control(
        path: &Path,
        flow_control: serialport::FlowControl,
        clear_buffer: serialport::ClearBuffer,
        assert_dtr: bool,
    ) -> Result<Self, SerialError> {
        let default_timeout = Duration::from_secs(2);
        let mut port = serialport::new(path.to_string_lossy(), 115_200)
            .data_bits(serialport::DataBits::Eight)
            .parity(serialport::Parity::None)
            .stop_bits(serialport::StopBits::One)
            .flow_control(flow_control)
            .timeout(default_timeout)
            .dtr_on_open(assert_dtr)
            .open()
            .map_err(|e| SerialError::Io(e.to_string()))?;
        if assert_dtr {
            port.write_data_terminal_ready(true)
                .map_err(|e| SerialError::Io(e.to_string()))?;
        }
        port.clear(clear_buffer)
            .map_err(|e| SerialError::Io(e.to_string()))?;
        Ok(Self {
            port,
            default_timeout,
        })
    }
}

impl SerialTransport for RealSerialTransport {
    fn write(&mut self, buf: &[u8]) -> Result<usize, SerialError> {
        match self.port.write(buf) {
            Ok(count) => Ok(count),
            Err(e)
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::Interrupted =>
            {
                Ok(0)
            }
            Err(e) => Err(SerialError::Io(e.to_string())),
        }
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
        let mut buf = [0u8; 1024];
        let result = match self.port.read(&mut buf) {
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e)
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                Ok(Vec::new())
            }
            Err(e) => Err(SerialError::Io(e.to_string())),
        };
        let _ = self.port.set_timeout(self.default_timeout);
        result
    }

    fn bytes_to_read(&mut self) -> Result<usize, SerialError> {
        self.port
            .bytes_to_read()
            .map(|count| count as usize)
            .map_err(|e| SerialError::Io(e.to_string()))
    }
}
