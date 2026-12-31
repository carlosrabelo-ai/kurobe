pub mod icon;
pub mod supervisor;

#[cfg(feature = "panel")]
pub mod app;
#[cfg(feature = "panel")]
pub mod tray;

use std::path::{Path, PathBuf};

use crate::cli::{ControlClientError, send_control};
use crate::runtime::control::{ControlEndpoint, DaemonStatus, resolve_control_endpoint};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelAction {
    ToggleWindow,
    ShowWindow,
    HideWindow,
    SelectPage(String),
    NextPage,
    PrevPage,
    SetBrightness(u8),
    SetTheme(String),
    TogglePower,
    StartDaemon,
    StopDaemon,
    Quit,
}

#[derive(Debug, Clone)]
pub struct PanelClient {
    endpoint: ControlEndpoint,
}

impl PanelClient {
    pub fn from_runtime_dir(runtime_dir: &Path) -> Self {
        Self {
            endpoint: resolve_control_endpoint(runtime_dir),
        }
    }

    pub fn endpoint(&self) -> &ControlEndpoint {
        &self.endpoint
    }

    fn send(&self, request: &str) -> Result<String, String> {
        send_control(&self.endpoint, request).map_err(|error| match error {
            ControlClientError::NotRunning(_) => "daemon not running".to_string(),
            ControlClientError::Io(msg) => format!("control I/O error: {msg}"),
            ControlClientError::Server(msg) => msg,
            ControlClientError::InvalidResponse(msg) => format!("invalid response: {msg}"),
        })
    }

    pub fn fetch_status(&self) -> Result<DaemonStatus, String> {
        let json = self.send("status")?;
        serde_json::from_str(&json).map_err(|error| format!("invalid status json: {error}"))
    }

    pub fn set_page(&self, name: &str) -> Result<String, String> {
        self.send(&format!("page {name}"))
    }

    pub fn set_brightness(&self, percent: u8) -> Result<String, String> {
        let clamped = percent.min(100);
        self.send(&format!("brightness {clamped}"))
    }

    pub fn set_theme(&self, name: &str) -> Result<String, String> {
        self.send(&format!("theme {name}"))
    }

    pub fn screen_on(&self) -> Result<String, String> {
        self.send("on")
    }

    pub fn screen_off(&self) -> Result<String, String> {
        self.send("off")
    }

    pub fn fetch_snapshot(&self) -> Result<PathBuf, String> {
        let path = self.send("snapshot")?;
        Ok(PathBuf::from(path))
    }
}
