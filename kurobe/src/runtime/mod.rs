pub mod away;
pub mod channels;
pub mod control;
pub mod engine;
pub mod logind;
pub mod schedule;
pub mod state;
pub mod watch;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, after, bounded, select, unbounded};

use crate::config::load::load_config_file;
use crate::config::model::{Config, DeviceSection};
use crate::config::pages::load_pages_file;
use crate::config::validate::{enforce_panel_rotation, validate_home_page};
use crate::display::device::{
    DeviceSelector, discover_rev_c_ports, enumerate_system_ports, select_port,
};
use crate::display::recovery::{clear_running, mark_running, running_flag_path, was_abnormal};
use crate::display::rev_c::RevCDisplay;
use crate::display::transport::RealSerialTransport;
use crate::display::{Display, DisplayConfig, DisplayError};
use crate::gfx::rgb565::Rgb565Frame;
use crate::render::theme::load_theme;
use crate::runtime::away::{AwayReason, install_shutdown_handler};
use crate::runtime::channels::{
    ControlRequest, FrameJob, IoCommand, LatestReceiver, LatestSender, RenderEvent, latest_channel,
};
use crate::runtime::control::{resolve_control_endpoint, spawn_control_server};
use crate::runtime::engine::Engine;
use crate::runtime::logind::LogindEvent;
#[cfg(target_os = "linux")]
use crate::runtime::logind::LogindListener;
use crate::runtime::schedule::validate_night_window;
use crate::runtime::state::DaemonLock;
use crate::runtime::watch::{ReloadEvent, ReloadWatcher};
use crate::sensors::Snapshot;
use crate::sensors::linux::PollConfig;
use crate::tx::scheduler::TxConfig;
use crate::tx::transmitter::{TransmitError, Transmitter, TxStats};

pub fn tx_config(config: &Config) -> TxConfig {
    TxConfig {
        budget_bytes: config.display.tx_budget_bytes,
        tile_px: config.display.tile,
        merge_gap_px: config.display.merge_gap,
        max_block_px: config.display.max_block_px,
        bulk_px: config.display.bulk_px,
        refresh_band_px: config.display.refresh_band,
        band_budget_bytes: config.display.band_budget,
        mode: config.display.mode,
        slow: config.display.slow.clone(),
    }
}

pub fn poll_config(config: &Config) -> PollConfig {
    PollConfig {
        fast_s: config.sensors.fast_s,
        storage_s: config.sensors.storage_s,
        procs_s: config.sensors.procs_s,
        network_interface: config.network.interface.clone(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayState {
    pub connected: bool,
    pub model: Option<String>,
    pub port: Option<String>,
}

pub trait DisplaySession: Send {
    fn try_connect(&mut self) -> bool;
    fn disconnect(&mut self);
    fn is_connected(&self) -> bool;
    fn needs_flood(&self) -> bool;
    fn display_state(&self) -> DisplayState {
        DisplayState {
            connected: self.is_connected(),
            model: None,
            port: None,
        }
    }
    fn target_dimensions(&self) -> (u32, u32) {
        (480, 320)
    }
    fn submit_frame(&mut self, frame: Rgb565Frame, critical: bool);
    fn submit_job(&mut self, job: FrameJob) {
        self.submit_frame(job.frame, job.critical);
    }
    fn invalidate(&mut self);
    fn run_cycle(&mut self, cfg: &TxConfig) -> Result<TxStats, TransmitError>;
    fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError>;
    fn screen_on(&mut self) -> Result<(), DisplayError>;
    fn screen_off(&mut self) -> Result<(), DisplayError>;
    fn clear(&mut self) -> Result<(), DisplayError>;
    fn reset(&mut self) -> Result<(), DisplayError>;
}

enum ActiveBackend {
    RevA(Transmitter<RealSerialTransport>),
    RevC(RevCDisplay<RealSerialTransport>),
}

pub struct SerialSession {
    profile: String,
    selector: DeviceSelector,
    flood_bytes: usize,
    brightness_percent: u8,
    source_rotate: u16,
    needs_flood: bool,
    backend: Option<ActiveBackend>,
    connected_port: Option<String>,
    connected_model: Option<String>,
    printed_warnings: HashSet<String>,
    waiting_printed: bool,
    last_wake_at: Option<Instant>,
    rev_c_waited_for_companion: bool,
}

impl SerialSession {
    pub fn new(
        device: &DeviceSection,
        flood_bytes: usize,
        brightness_percent: u8,
        source_rotate: u16,
        needs_flood: bool,
    ) -> Self {
        Self {
            profile: device.profile.clone(),
            selector: DeviceSelector {
                vid: device.vid,
                pid: device.pid,
                serial: device.serial.clone(),
                port: device.port.clone(),
                index: device.index,
            },
            flood_bytes,
            brightness_percent,
            source_rotate,
            needs_flood,
            backend: None,
            connected_port: None,
            connected_model: None,
            printed_warnings: HashSet::new(),
            waiting_printed: false,
            last_wake_at: None,
            rev_c_waited_for_companion: false,
        }
    }

    fn print_warning_once(&mut self, warning: &str) {
        if self.printed_warnings.insert(warning.to_string()) {
            eprintln!("kurobe: {warning}");
        }
    }

    fn uses_default_rev_a_selector(&self) -> bool {
        self.selector.vid == 0x1A86
            && self.selector.pid == 0x5722
            && self.selector.serial.is_none()
            && self.selector.port.is_none()
    }

    fn try_connect_rev_a(&mut self, candidates: &[crate::display::device::PortInfo]) -> bool {
        let selection = select_port(candidates, &self.selector);
        for warning in selection.warnings {
            self.print_warning_once(&warning);
        }
        let Some(port) = selection.port else {
            return false;
        };
        let transport = match RealSerialTransport::open(&port.path) {
            Ok(transport) => transport,
            Err(error) => {
                self.needs_flood = true;
                eprintln!("kurobe: display link lost: {error}");
                return false;
            }
        };
        let display = Display::new(
            transport,
            DisplayConfig {
                write_stall_timeout: Duration::from_secs(2),
                flood_bytes: self.flood_bytes,
                delays: true,
            },
            self.needs_flood,
        );
        match Transmitter::connect(display, self.brightness_percent) {
            Ok(transmitter) => {
                let revision = transmitter.revision();
                let port_str = port.path.display().to_string();
                let model_str = format!("turzx-rev-a ({revision})");
                self.backend = Some(ActiveBackend::RevA(transmitter));
                self.connected_port = Some(port_str.clone());
                self.connected_model = Some(model_str);
                self.needs_flood = false;
                self.waiting_printed = false;
                eprintln!("kurobe: display: connected on {port_str} (turzx-rev-a, {revision})");
                true
            }
            Err(error) => {
                self.needs_flood = true;
                eprintln!("kurobe: {error}");
                false
            }
        }
    }

    fn try_connect_rev_c(
        &mut self,
        candidates: &[crate::display::device::PortInfo],
        model_override: Option<crate::protocol_rev_c::RevCModel>,
    ) -> bool {
        let discovery = discover_rev_c_ports(candidates, self.selector.port.as_deref());
        let Some(port) = discovery.awake else {
            if let Some(trigger) = discovery.wake_trigger {
                let due = self
                    .last_wake_at
                    .is_none_or(|last| last.elapsed() >= Duration::from_secs(10));
                if due {
                    eprintln!(
                        "kurobe: display: waking Turing Rev C device on {}",
                        trigger.path.display()
                    );
                    let _ = RealSerialTransport::open_no_flow_control(&trigger.path);
                    self.last_wake_at = Some(Instant::now());
                }
            }
            return false;
        };
        if discovery.wake_trigger.is_none()
            && self.selector.port.is_none()
            && !self.rev_c_waited_for_companion
        {
            self.rev_c_waited_for_companion = true;
            return false;
        }
        let transport = match RealSerialTransport::open_no_flow_control(&port.path) {
            Ok(transport) => transport,
            Err(error) => {
                eprintln!("kurobe: display link lost: {error}");
                return false;
            }
        };
        match RevCDisplay::connect(
            transport,
            discovery.model,
            model_override,
            self.brightness_percent,
            self.source_rotate,
            true,
        ) {
            Ok(display) => {
                let model_name = display.model().name();
                let port_str = port.path.display().to_string();
                self.backend = Some(ActiveBackend::RevC(display));
                self.connected_port = Some(port_str.clone());
                self.connected_model = Some(format!("turzx-rev-c {model_name}"));
                self.needs_flood = false;
                self.waiting_printed = false;
                self.rev_c_waited_for_companion = false;
                eprintln!("kurobe: display: connected on {port_str} (turzx-rev-c {model_name})");
                true
            }
            Err(error) => {
                eprintln!("kurobe: {error}");
                false
            }
        }
    }

    fn delegate_control<F>(&mut self, action: F) -> Result<(), DisplayError>
    where
        F: FnOnce(&mut ActiveBackend, u8) -> Result<(), DisplayError>,
    {
        let brightness = self.brightness_percent;
        let result = match self.backend.as_mut() {
            Some(backend) => action(backend, brightness),
            None => Ok(()),
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                self.disconnect();
                Err(error)
            }
        }
    }
}

impl DisplaySession for SerialSession {
    fn try_connect(&mut self) -> bool {
        let candidates = enumerate_system_ports();
        match self.profile.as_str() {
            "turzx-rev-c" => {
                if self.try_connect_rev_c(&candidates, None) {
                    return true;
                }
            }
            "turzx-rev-c-2inch" => {
                if self
                    .try_connect_rev_c(&candidates, Some(crate::protocol_rev_c::RevCModel::Inch21))
                {
                    return true;
                }
            }
            "turzx-rev-c-5inch" => {
                if self
                    .try_connect_rev_c(&candidates, Some(crate::protocol_rev_c::RevCModel::Inch5))
                {
                    return true;
                }
            }
            "turzx-rev-c-8inch" => {
                if self
                    .try_connect_rev_c(&candidates, Some(crate::protocol_rev_c::RevCModel::Inch88))
                {
                    return true;
                }
            }
            "auto" => {
                if self.try_connect_rev_a(&candidates) || self.try_connect_rev_c(&candidates, None)
                {
                    return true;
                }
            }
            "turzx-rev-a" => {
                if self.try_connect_rev_a(&candidates) {
                    return true;
                }
                if self.uses_default_rev_a_selector() && self.try_connect_rev_c(&candidates, None) {
                    return true;
                }
            }
            other => {
                let profile = other.to_string();
                self.print_warning_once(&format!(
                    "display.device.profile '{profile}' is not supported (expected turzx-rev-a, turzx-rev-c, turzx-rev-c-2inch, turzx-rev-c-5inch, turzx-rev-c-8inch, or auto)"
                ));
                return false;
            }
        }
        if !self.waiting_printed {
            if self.profile.starts_with("turzx-rev-c") {
                eprintln!("kurobe: display: waiting for a compatible Turing Rev C device");
            } else {
                eprintln!(
                    "kurobe: display: waiting for a compatible device (VID 0x{:04x} PID 0x{:04x} or Turing Rev C)",
                    self.selector.vid, self.selector.pid
                );
            }
            self.waiting_printed = true;
        }
        false
    }

    fn disconnect(&mut self) {
        if let Some(ActiveBackend::RevA(transmitter)) = self.backend.take() {
            self.needs_flood = self.needs_flood || transmitter.needs_flood();
        }
        self.connected_port = None;
        self.connected_model = None;
        self.waiting_printed = false;
        self.rev_c_waited_for_companion = false;
    }

    fn is_connected(&self) -> bool {
        match self.backend.as_ref() {
            Some(ActiveBackend::RevA(transmitter)) => transmitter.is_connected(),
            Some(ActiveBackend::RevC(display)) => display.is_connected(),
            None => false,
        }
    }

    fn needs_flood(&self) -> bool {
        self.needs_flood
            || match self.backend.as_ref() {
                Some(ActiveBackend::RevA(transmitter)) => transmitter.needs_flood(),
                Some(ActiveBackend::RevC(_)) | None => false,
            }
    }

    fn target_dimensions(&self) -> (u32, u32) {
        match self.backend.as_ref() {
            Some(ActiveBackend::RevC(display)) => (
                u32::from(display.model().width()),
                u32::from(display.model().height()),
            ),
            Some(ActiveBackend::RevA(_)) | None => (480, 320),
        }
    }

    fn display_state(&self) -> DisplayState {
        DisplayState {
            connected: self.is_connected(),
            model: self.connected_model.clone(),
            port: self.connected_port.clone(),
        }
    }

    fn submit_frame(&mut self, frame: Rgb565Frame, critical: bool) {
        match self.backend.as_mut() {
            Some(ActiveBackend::RevA(transmitter)) => transmitter.submit_frame(frame, critical),
            Some(ActiveBackend::RevC(display)) => display.submit_frame(frame, critical),
            None => {}
        }
    }

    fn submit_job(&mut self, job: FrameJob) {
        match self.backend.as_mut() {
            Some(ActiveBackend::RevA(transmitter)) => {
                transmitter.submit_frame(job.frame, job.critical)
            }
            Some(ActiveBackend::RevC(display)) => {
                if let Some(canvas) = job.canvas.as_ref() {
                    display.submit_canvas(canvas, job.critical);
                } else {
                    display.submit_frame(job.frame, job.critical);
                }
            }
            None => {}
        }
    }

    fn invalidate(&mut self) {
        match self.backend.as_mut() {
            Some(ActiveBackend::RevA(transmitter)) => transmitter.invalidate(),
            Some(ActiveBackend::RevC(display)) => display.invalidate(),
            None => {}
        }
    }

    fn run_cycle(&mut self, cfg: &TxConfig) -> Result<TxStats, TransmitError> {
        match self.backend.as_mut() {
            Some(ActiveBackend::RevA(transmitter)) => transmitter.run_cycle(cfg),
            Some(ActiveBackend::RevC(display)) => display.run_cycle(),
            None => Err(TransmitError::Display(DisplayError::NotConnected)),
        }
    }

    fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError> {
        self.brightness_percent = percent;
        self.delegate_control(|backend, value| match backend {
            ActiveBackend::RevA(transmitter) => transmitter.set_brightness(value),
            ActiveBackend::RevC(display) => display.set_brightness(value),
        })
    }

    fn screen_on(&mut self) -> Result<(), DisplayError> {
        self.delegate_control(|backend, brightness| match backend {
            ActiveBackend::RevA(transmitter) => transmitter.screen_on(),
            ActiveBackend::RevC(display) => display.screen_on(brightness),
        })
    }

    fn screen_off(&mut self) -> Result<(), DisplayError> {
        self.delegate_control(|backend, _| match backend {
            ActiveBackend::RevA(transmitter) => transmitter.screen_off(),
            ActiveBackend::RevC(display) => display.screen_off(),
        })
    }

    fn clear(&mut self) -> Result<(), DisplayError> {
        self.delegate_control(|backend, _| match backend {
            ActiveBackend::RevA(transmitter) => transmitter.clear(),
            ActiveBackend::RevC(display) => display.clear(),
        })
    }

    fn reset(&mut self) -> Result<(), DisplayError> {
        self.delegate_control(|backend, _| match backend {
            ActiveBackend::RevA(transmitter) => transmitter.reset(),
            ActiveBackend::RevC(display) => display.reset(),
        })
    }
}

pub trait SensorSource: Send {
    fn poll(&mut self, now_ms: u64) -> Snapshot;
    fn set_poll(&mut self, poll: PollConfig);
}

#[cfg(target_os = "linux")]
pub struct LinuxSensor {
    proc_root: PathBuf,
    sys_root: PathBuf,
    collector: crate::sensors::linux::LinuxCollector,
}

#[cfg(target_os = "linux")]
impl LinuxSensor {
    pub fn new(proc_root: PathBuf, sys_root: PathBuf, poll: PollConfig) -> Self {
        let collector =
            crate::sensors::linux::LinuxCollector::new(proc_root.clone(), sys_root.clone(), poll);
        Self {
            proc_root,
            sys_root,
            collector,
        }
    }
}

#[cfg(target_os = "linux")]
impl SensorSource for LinuxSensor {
    fn poll(&mut self, now_ms: u64) -> Snapshot {
        self.collector.collect(now_ms)
    }

    fn set_poll(&mut self, poll: PollConfig) {
        self.collector = crate::sensors::linux::LinuxCollector::new(
            self.proc_root.clone(),
            self.sys_root.clone(),
            poll,
        );
    }
}

#[cfg(windows)]
pub struct WindowsSensor {
    collector: crate::sensors::windows::WindowsCollector,
}

#[cfg(windows)]
impl WindowsSensor {
    pub fn new(poll: PollConfig) -> Self {
        Self {
            collector: crate::sensors::windows::WindowsCollector::new(poll),
        }
    }
}

#[cfg(windows)]
impl SensorSource for WindowsSensor {
    fn poll(&mut self, now_ms: u64) -> Snapshot {
        self.collector.collect(now_ms)
    }

    fn set_poll(&mut self, poll: PollConfig) {
        self.collector = crate::sensors::windows::WindowsCollector::new(poll);
    }
}

#[cfg(target_os = "linux")]
fn platform_sensor(poll: PollConfig) -> Box<dyn SensorSource> {
    Box::new(LinuxSensor::new(
        PathBuf::from("/proc"),
        PathBuf::from("/sys"),
        poll,
    ))
}

#[cfg(windows)]
fn platform_sensor(poll: PollConfig) -> Box<dyn SensorSource> {
    Box::new(WindowsSensor::new(poll))
}

pub fn sensor_thread(
    mut source: Box<dyn SensorSource>,
    mut poll: PollConfig,
    snapshot_tx: LatestSender<Snapshot>,
    config_rx: Receiver<PollConfig>,
) {
    let mut next_poll = Instant::now();
    loop {
        let now = Instant::now();
        if now >= next_poll {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
            let snapshot = source.poll(now_ms);
            snapshot_tx.send(snapshot);
            next_poll = now + Duration::from_secs_f64(poll.fast_s.max(0.05));
        }
        let timeout = next_poll.saturating_duration_since(Instant::now());
        select! {
            recv(config_rx) -> message => match message {
                Ok(new_poll) => {
                    poll = new_poll;
                    source.set_poll(poll.clone());
                    next_poll = Instant::now();
                }
                Err(_) => break,
            },
            recv(after(timeout)) -> _ => {}
        }
    }
}

pub struct IoWorker {
    session: Box<dyn DisplaySession>,
    frames: LatestReceiver<FrameJob>,
    control: Receiver<IoCommand>,
    resize_tx: Option<crossbeam_channel::Sender<RenderEvent>>,
    display_state: Option<Arc<Mutex<DisplayState>>>,
    desired_brightness: u8,
    desired_panel_on: bool,
    connected: bool,
    next_connect_at: Instant,
    reconnect_delay: Duration,
}

impl IoWorker {
    pub fn new(
        session: Box<dyn DisplaySession>,
        frames: LatestReceiver<FrameJob>,
        control: Receiver<IoCommand>,
        initial_brightness: u8,
    ) -> Self {
        Self {
            session,
            frames,
            control,
            resize_tx: None,
            display_state: None,
            desired_brightness: initial_brightness,
            desired_panel_on: true,
            connected: false,
            next_connect_at: Instant::now(),
            reconnect_delay: Duration::from_secs(1),
        }
    }

    pub fn with_resize_sender(mut self, tx: crossbeam_channel::Sender<RenderEvent>) -> Self {
        self.resize_tx = Some(tx);
        self
    }

    pub fn with_display_state(mut self, state: Arc<Mutex<DisplayState>>) -> Self {
        self.display_state = Some(state);
        self
    }

    fn publish_display_state(&self) {
        if let Some(shared) = &self.display_state {
            let snapshot = self.session.display_state();
            if let Ok(mut guard) = shared.lock() {
                *guard = snapshot;
            }
        }
    }

    fn mark_link_lost(&mut self) {
        if self.connected || self.session.is_connected() {
            self.session.disconnect();
        }
        self.connected = false;
        self.publish_display_state();
        eprintln!("kurobe: display link lost; reconnecting");
        self.next_connect_at = Instant::now() + self.reconnect_delay;
    }

    fn try_connect_and_apply(&mut self, now: Instant) {
        if !self.session.try_connect() {
            self.publish_display_state();
            self.next_connect_at = now + self.reconnect_delay;
            return;
        }
        self.connected = true;
        let mut ok = self.session.set_brightness(self.desired_brightness).is_ok();
        if ok {
            let result = if self.desired_panel_on {
                self.session.screen_on()
            } else {
                self.session.screen_off()
            };
            ok = result.is_ok();
        }
        if !ok {
            self.mark_link_lost();
            return;
        }
        self.publish_display_state();
        if let Some(tx) = &self.resize_tx {
            let (w, h) = self.session.target_dimensions();
            let _ = tx.send(RenderEvent::Resize(w, h));
        }
    }

    fn handle_command(&mut self, command: IoCommand) -> bool {
        match command {
            IoCommand::SetBrightness(percent) => {
                self.desired_brightness = percent;
                if self.connected && self.session.set_brightness(percent).is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::ScreenOn => {
                self.desired_panel_on = true;
                if self.connected && self.session.screen_on().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::ScreenOff => {
                self.desired_panel_on = false;
                if self.connected && self.session.screen_off().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::Clear => {
                if self.connected && self.session.clear().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::Reset => {
                if self.connected && self.session.reset().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::Invalidate => {
                if self.connected {
                    self.session.invalidate();
                }
            }
            IoCommand::Reconnect => {
                self.session.disconnect();
                self.connected = false;
                self.publish_display_state();
                self.next_connect_at = Instant::now();
            }
            IoCommand::AwayShutdown {
                frame,
                canvas,
                cfg,
                ack,
            } => {
                if self.connected
                    && let Some(frame) = frame
                {
                    let job = FrameJob {
                        frame,
                        canvas,
                        critical: true,
                        cfg: cfg.clone(),
                    };
                    self.session.submit_job(job);
                    match self.session.run_cycle(&cfg) {
                        Ok(_) => {}
                        Err(TransmitError::Display(_)) => self.mark_link_lost(),
                        Err(TransmitError::Diff(error)) => {
                            eprintln!("kurobe: render: {error}");
                        }
                    }
                }
                let _ = ack.send(());
            }
            IoCommand::Stop => {
                self.publish_display_state();
                return false;
            }
        }
        true
    }

    pub fn run(mut self) {
        loop {
            let now = Instant::now();
            if !self.connected && now >= self.next_connect_at {
                self.try_connect_and_apply(now);
            }
            let frames_wake = self.frames.wake();
            select! {
                recv(self.control) -> message => match message {
                    Ok(command) => {
                        if !self.handle_command(command) {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                recv(frames_wake) -> _ => {
                    if let Some(job) = self.frames.take()
                        && self.connected
                    {
                        let cfg = job.cfg.clone();
                        self.session.submit_job(job);
                        match self.session.run_cycle(&cfg) {
                            Ok(_) => {}
                            Err(TransmitError::Display(_)) => self.mark_link_lost(),
                            Err(TransmitError::Diff(error)) => {
                                eprintln!("kurobe: render: {error}");
                            }
                        }
                    }
                },
                recv(after(Duration::from_millis(100))) -> _ => {}
            }
        }
    }
}

pub fn run_daemon(
    config_dir: PathBuf,
    state_dir: PathBuf,
    runtime_dir: PathBuf,
    verbose: bool,
) -> i32 {
    let loaded_config = load_config_file(&config_dir.join("config.yaml"), None);
    let loaded_pages = load_pages_file(&config_dir.join("pages.yaml"), None);
    let mut config = loaded_config.config;
    let pages = loaded_pages.pages;
    let mut warnings = loaded_config.warnings;
    warnings.extend(loaded_pages.warnings);
    if let Some(warning) = enforce_panel_rotation(&mut config) {
        warnings.push(warning);
    }
    if let Some(warning) = validate_night_window(&config.night) {
        warnings.push(warning);
    }
    let page_ids: Vec<String> = pages.pages.iter().map(|page| page.id.clone()).collect();
    if let Some(warning) = validate_home_page(&mut config, &page_ids) {
        warnings.push(warning);
    }
    let mut theme_warnings = Vec::new();
    let theme = load_theme(&config.theme, &config_dir, &mut theme_warnings);
    warnings.extend(theme_warnings);
    for warning in &warnings {
        eprintln!("kurobe: {warning}");
    }
    let current_page = config
        .home_page
        .clone()
        .or_else(|| pages.pages.first().map(|page| page.id.clone()));

    let lock = match DaemonLock::acquire(&state_dir) {
        Ok(lock) => lock,
        Err(message) => {
            eprintln!("kurobe: {message}");
            return 1;
        }
    };
    let flag_path = running_flag_path(&state_dir);
    let needs_flood = was_abnormal(&flag_path);
    let started_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Err(error) = mark_running(&flag_path, std::process::id(), started_at) {
        eprintln!("kurobe: {error}");
        return 1;
    }

    let (snapshot_tx, snapshot_rx) = latest_channel::<Snapshot>();
    let (frame_tx, frame_rx) = latest_channel::<FrameJob>();
    let (sensor_cfg_tx, sensor_cfg_rx) = unbounded::<PollConfig>();
    let (io_tx, io_rx) = unbounded::<IoCommand>();
    let (render_tx, render_rx) = unbounded::<RenderEvent>();
    let (control_request_tx, control_request_rx) = unbounded::<ControlRequest>();
    let control_stop = Arc::new(AtomicBool::new(false));
    let endpoint = resolve_control_endpoint(&runtime_dir);
    let control_server =
        match spawn_control_server(endpoint, control_request_tx, Arc::clone(&control_stop)) {
            Ok(server) => server,
            Err(error) => {
                eprintln!("kurobe: {error}");
                let _ = clear_running(&flag_path);
                return 1;
            }
        };
    let bridge_render_tx = render_tx.clone();
    let bridge_handle = thread::spawn(move || {
        for request in control_request_rx {
            if bridge_render_tx
                .send(RenderEvent::Control(request))
                .is_err()
            {
                break;
            }
        }
    });

    if verbose {
        eprintln!(
            "kurobe: starting daemon (config={}, state={}, runtime={})",
            config_dir.display(),
            state_dir.display(),
            runtime_dir.display()
        );
    }

    let display_state = Arc::new(Mutex::new(DisplayState::default()));
    let session = SerialSession::new(
        &config.display.device,
        config.display.flood_bytes,
        config.display.brightness,
        config.display.rotate,
        needs_flood,
    );
    let worker = IoWorker::new(
        Box::new(session),
        frame_rx,
        io_rx,
        config.display.brightness,
    )
    .with_resize_sender(render_tx.clone())
    .with_display_state(Arc::clone(&display_state));
    let io_handle = thread::spawn(move || worker.run());

    let poll = poll_config(&config);
    let source = platform_sensor(poll.clone());
    let sensor_handle = thread::spawn(move || {
        sensor_thread(source, poll, snapshot_tx, sensor_cfg_rx);
    });

    let watcher = if config.hot_reload {
        match ReloadWatcher::start(&config_dir) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                eprintln!("kurobe: {error}");
                None
            }
        }
    } else {
        None
    };
    let (reload_rx, dummy_reload_tx) = match &watcher {
        Some(watcher) => (watcher.receiver(), None),
        None => {
            let (tx, rx) = bounded::<ReloadEvent>(1);
            (rx, Some(tx))
        }
    };

    let engine = Engine::new(
        config_dir.clone(),
        config,
        pages,
        theme,
        current_page,
        snapshot_rx,
        render_rx,
        reload_rx,
        dummy_reload_tx,
        sensor_cfg_tx,
        frame_tx,
        io_tx.clone(),
    )
    .with_runtime_state(runtime_dir.clone(), Arc::clone(&display_state));
    let render_handle = thread::spawn(move || engine.run());

    #[cfg(target_os = "linux")]
    let (logind_rx, logind_listener, _logind_dummy_sender) = {
        let (tx, rx) = unbounded::<LogindEvent>();
        match LogindListener::spawn(tx) {
            Ok(listener) => (rx, Some(listener), None),
            Err(error) => {
                eprintln!("kurobe: {error}");
                let (dummy_tx, dummy_rx) = unbounded::<LogindEvent>();
                (dummy_rx, None, Some(dummy_tx))
            }
        }
    };
    #[cfg(not(target_os = "linux"))]
    let (logind_rx, _logind_dummy_sender) = {
        let (tx, rx) = unbounded::<LogindEvent>();
        (rx, Some(tx))
    };

    let (signal_rx, _signal_dummy_sender) = {
        let (tx, rx) = unbounded::<AwayReason>();
        match install_shutdown_handler(move |reason| {
            let _ = tx.send(reason);
        }) {
            Ok(()) => (rx, None),
            Err(error) => {
                eprintln!("kurobe: {error}");
                let (dummy_tx, dummy_rx) = unbounded::<AwayReason>();
                (dummy_rx, Some(dummy_tx))
            }
        }
    };

    let mut shutdown = false;
    while !shutdown {
        select! {
            recv(signal_rx) -> message => {
                if message.is_ok() {
                    shutdown = true;
                }
            },
            recv(logind_rx) -> message => {
                if let Ok(event) = message {
                    match event {
                        LogindEvent::Shutdown => shutdown = true,
                        LogindEvent::Lock => {
                            let _ = render_tx.send(RenderEvent::Away(AwayReason::Lock));
                        }
                        LogindEvent::Sleep => {
                            let _ = render_tx.send(RenderEvent::Away(AwayReason::Sleep));
                        }
                        LogindEvent::Unlock | LogindEvent::Resume => {
                            let _ = render_tx.send(RenderEvent::AwayEnd);
                        }
                    }
                }
            }
        }
    }

    if verbose {
        eprintln!("kurobe: shutting down");
    }

    let (done_tx, done_rx) = bounded(1);
    let _ = render_tx.send(RenderEvent::Shutdown {
        reason: AwayReason::Shutdown,
        done: done_tx,
    });
    if done_rx.recv_timeout(Duration::from_secs(5)).is_err() {
        eprintln!("kurobe: shutdown away screen timed out");
    }
    control_server.stop();
    let _ = bridge_handle.join();
    let _ = io_tx.send(IoCommand::Stop);
    drop(render_tx);
    drop(io_tx);
    let _ = render_handle.join();
    let _ = io_handle.join();
    let _ = sensor_handle.join();
    if let Some(watcher) = watcher {
        watcher.stop();
    }
    #[cfg(target_os = "linux")]
    if let Some(listener) = logind_listener {
        listener.stop();
    }
    drop(_logind_dummy_sender);
    drop(_signal_dummy_sender);
    if let Err(error) = clear_running(&flag_path) {
        eprintln!("kurobe: {error}");
    }
    let _ = std::fs::remove_file(runtime_dir.join("preview.png"));
    drop(lock);
    0
}
