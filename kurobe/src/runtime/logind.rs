use std::fmt::{self, Formatter};

#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogindEvent {
    Lock,
    Unlock,
    Sleep,
    Resume,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogindError(pub String);

impl fmt::Display for LogindError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "logind: {}; continuing with signals only", self.0)
    }
}

impl std::error::Error for LogindError {}

pub fn map_logind_signal(
    interface: &str,
    member: &str,
    payload_bool: Option<bool>,
) -> Option<LogindEvent> {
    match interface {
        "org.freedesktop.login1.Manager" => match member {
            "PrepareForSleep" => match payload_bool {
                Some(true) => Some(LogindEvent::Sleep),
                Some(false) => Some(LogindEvent::Resume),
                None => None,
            },
            "PrepareForShutdown" => match payload_bool {
                Some(true) => Some(LogindEvent::Shutdown),
                _ => None,
            },
            _ => None,
        },
        "org.freedesktop.login1.Session" => match member {
            "Lock" => Some(LogindEvent::Lock),
            "Unlock" => Some(LogindEvent::Unlock),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(target_os = "linux")]
pub struct LogindListener {
    stop: Arc<AtomicBool>,
    connection: Option<zbus::blocking::Connection>,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl LogindListener {
    pub fn spawn(tx: Sender<LogindEvent>) -> Result<Self, LogindError> {
        let connection =
            zbus::blocking::Connection::system().map_err(|error| LogindError(error.to_string()))?;
        let iterator = zbus::blocking::MessageIterator::from(connection.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            for message in iterator {
                if stop_thread.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(message) = message else {
                    break;
                };
                let header = message.header();
                let interface = header.interface().map(|name| name.as_str()).unwrap_or("");
                let member = header.member().map(|name| name.as_str()).unwrap_or("");
                let payload = if interface == "org.freedesktop.login1.Manager"
                    && (member == "PrepareForSleep" || member == "PrepareForShutdown")
                {
                    message.body().deserialize::<bool>().ok()
                } else {
                    None
                };
                let Some(event) = map_logind_signal(interface, member, payload) else {
                    continue;
                };
                if tx.send(event).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            stop,
            connection: Some(connection),
            handle: Some(handle),
        })
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(connection) = self.connection.take() {
            let _ = connection.close();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct LogindListener {
    _private: (),
}

#[cfg(not(target_os = "linux"))]
impl LogindListener {
    pub fn spawn(_tx: Sender<LogindEvent>) -> Result<Self, LogindError> {
        Err(LogindError("logind is Linux-only".to_string()))
    }

    pub fn stop(self) {}
}
