use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender, after, bounded, select};

use crate::config::model::Config;
use crate::config::pages::Pages;
use crate::config::validate::enforce_panel_rotation;
use crate::gfx::canvas::Canvas;
use crate::gfx::png::write_png;
use crate::gfx::rgb565::Rgb565Frame;
use crate::gfx::rotate::Rotation;
use crate::render::alert::AlertTinter;
use crate::render::pages::{CANVAS_H, CANVAS_W, ImageCache, render_page_sized};
use crate::render::theme::{BUILTIN_THEMES, Theme, load_theme};
use crate::runtime::away::{AwayReason, render_away_sized};
use crate::runtime::channels::{
    ControlCommand, ControlRequest, FrameJob, IoCommand, LatestReceiver, LatestSender, RenderEvent,
};
use crate::runtime::control::DaemonStatus;
use crate::runtime::schedule::{
    PowerCommand, PowerController, PowerInput, current_time_of_day, validate_night_window,
};
use crate::runtime::watch::{ReloadEvent, Reloader};
use crate::runtime::{DisplayState, poll_config, tx_config};
use crate::sensors::Snapshot;
use crate::sensors::linux::PollConfig;
use crate::tx::scheduler::TxMode;
use crate::tx::slow::hold_noncritical;

pub fn available_themes(config_dir: &Path) -> Vec<String> {
    let mut themes: Vec<String> = BUILTIN_THEMES.iter().map(|name| name.to_string()).collect();
    let themes_dir = config_dir.join("themes");
    if let Ok(entries) = fs::read_dir(themes_dir) {
        let mut custom = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| value.to_ascii_lowercase());
            if !matches!(ext.as_deref(), Some("yaml" | "yml")) {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|value| value.to_str())
                && !stem.is_empty()
                && !themes.iter().any(|existing| existing == stem)
                && !custom.iter().any(|existing| existing == stem)
            {
                custom.push(stem.to_string());
            }
        }
        custom.sort();
        themes.extend(custom);
    }
    themes
}

pub struct Engine {
    config_dir: PathBuf,
    runtime_dir: PathBuf,
    display_state: Arc<Mutex<DisplayState>>,
    last_canvas: Option<Canvas>,
    reloader: Reloader,
    config: Config,
    pages: Pages,
    theme: Theme,
    current_page: Option<String>,
    alert: AlertTinter,
    power: PowerController,
    images: ImageCache,
    last_snapshot: Snapshot,
    pending_snapshot: Option<Snapshot>,
    last_noncritical_ms: Option<u64>,
    away: Option<AwayReason>,
    next_refresh: Instant,
    snapshots: LatestReceiver<Snapshot>,
    render_rx: Receiver<RenderEvent>,
    reload_rx: Receiver<ReloadEvent>,
    _dummy_reload_tx: Option<Sender<ReloadEvent>>,
    sensor_cfg_tx: Sender<PollConfig>,
    frame_tx: LatestSender<FrameJob>,
    io_tx: Sender<IoCommand>,
    target_w: u32,
    target_h: u32,
    shutting_down: bool,
}

impl Engine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config_dir: PathBuf,
        config: Config,
        pages: Pages,
        theme: Theme,
        current_page: Option<String>,
        snapshots: LatestReceiver<Snapshot>,
        render_rx: Receiver<RenderEvent>,
        reload_rx: Receiver<ReloadEvent>,
        dummy_reload_tx: Option<Sender<ReloadEvent>>,
        sensor_cfg_tx: Sender<PollConfig>,
        frame_tx: LatestSender<FrameJob>,
        io_tx: Sender<IoCommand>,
    ) -> Self {
        let mut reloader = Reloader::new(
            config_dir.clone(),
            config.clone(),
            pages.clone(),
            theme.clone(),
        );
        reloader.set_current_page(current_page.as_deref());
        let power = PowerController::new(&config);
        Self {
            config_dir,
            runtime_dir: PathBuf::from("kurobe-run"),
            display_state: Arc::new(Mutex::new(DisplayState::default())),
            last_canvas: None,
            reloader,
            config,
            pages,
            theme,
            current_page,
            alert: AlertTinter::new(),
            power,
            images: ImageCache::new(),
            last_snapshot: Snapshot::default(),
            pending_snapshot: None,
            last_noncritical_ms: None,
            away: None,
            next_refresh: Instant::now(),
            snapshots,
            render_rx,
            reload_rx,
            _dummy_reload_tx: dummy_reload_tx,
            sensor_cfg_tx,
            frame_tx,
            io_tx,
            target_w: CANVAS_W,
            target_h: CANVAS_H,
            shutting_down: false,
        }
    }

    pub fn with_runtime_state(
        mut self,
        runtime_dir: PathBuf,
        display_state: Arc<Mutex<DisplayState>>,
    ) -> Self {
        self.runtime_dir = runtime_dir;
        self.display_state = display_state;
        self
    }

    pub fn run(mut self) {
        loop {
            let now = Instant::now();
            if !self.shutting_down && self.away.is_none() && now >= self.next_refresh {
                self.render_current();
            }
            let timeout = self.next_refresh.saturating_duration_since(Instant::now());
            let snap_wake = self.snapshots.wake();
            select! {
                recv(snap_wake) -> _ => {
                    if let Some(snapshot) = self.snapshots.take() {
                        self.pending_snapshot = Some(snapshot);
                    }
                },
                recv(self.render_rx) -> message => match message {
                    Ok(event) => {
                        if !self.handle_render_event(event) {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                recv(self.reload_rx) -> message => {
                    if let Ok(ReloadEvent::Reload) = message {
                        self.handle_reload();
                    }
                },
                recv(after(timeout)) -> _ => {}
            }
        }
    }

    fn send_power(&self, commands: Vec<PowerCommand>) {
        for command in commands {
            let io_command = match command {
                PowerCommand::ScreenOn => IoCommand::ScreenOn,
                PowerCommand::ScreenOff => IoCommand::ScreenOff,
                PowerCommand::SetBrightness(percent) => IoCommand::SetBrightness(percent),
            };
            let _ = self.io_tx.send(io_command);
        }
    }

    fn render_current(&mut self) {
        self.render_current_with_critical(false);
    }

    fn render_current_with_critical(&mut self, critical: bool) {
        self.next_refresh =
            Instant::now() + Duration::from_secs_f64(self.config.refresh_s.max(0.05));
        if self.pages.pages.is_empty() {
            return;
        }
        let index = self
            .current_page
            .as_deref()
            .and_then(|id| self.pages.pages.iter().position(|page| page.id == id))
            .unwrap_or(0);
        let page = self.pages.pages[index].clone();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        let incoming = self
            .pending_snapshot
            .take()
            .or_else(|| self.snapshots.take())
            .unwrap_or_else(|| self.last_snapshot.clone());
        let snapshot = if self.config.display.mode == TxMode::Slow {
            let (merged, last) = hold_noncritical(
                &self.last_snapshot,
                incoming,
                now_ms,
                self.last_noncritical_ms,
                &self.config.display.slow,
            );
            self.last_noncritical_ms = last;
            merged
        } else {
            incoming
        };
        let tint = self
            .alert
            .update(&snapshot, &self.config.alerts.tint, self.config.refresh_s);
        let rotation =
            Rotation::from_degrees(self.config.display.rotate).unwrap_or(Rotation::Deg90);
        let canvas = render_page_sized(
            &page,
            &snapshot,
            &self.theme,
            &self.config.layout,
            &tint,
            &mut self.images,
            self.target_w,
            self.target_h,
        );
        let frame_rot = if self.target_w == CANVAS_W && self.target_h == CANVAS_H {
            rotation
        } else {
            Rotation::Deg0
        };
        let frame = Rgb565Frame::from_canvas(&canvas, frame_rot);
        self.last_canvas = Some(canvas.clone());
        self.frame_tx.send(FrameJob {
            frame,
            canvas: Some(canvas),
            critical,
            cfg: tx_config(&self.config),
        });
        self.last_snapshot = snapshot;
        let commands = self.power.tick(&self.config, current_time_of_day());
        self.send_power(commands);
    }

    fn render_away_frame(&mut self, reason: AwayReason) {
        if !self.config.away.enabled {
            return;
        }
        let rotation =
            Rotation::from_degrees(self.config.display.rotate).unwrap_or(Rotation::Deg90);
        let canvas = render_away_sized(
            &self.config.away,
            reason,
            &self.theme,
            &self.config.layout,
            &mut self.images,
            self.target_w,
            self.target_h,
        );
        let frame_rot = if self.target_w == CANVAS_W && self.target_h == CANVAS_H {
            rotation
        } else {
            Rotation::Deg0
        };
        let frame = Rgb565Frame::from_canvas(&canvas, frame_rot);
        self.last_canvas = Some(canvas.clone());
        self.frame_tx.send(FrameJob {
            frame,
            canvas: Some(canvas),
            critical: true,
            cfg: tx_config(&self.config),
        });
    }

    fn handle_render_event(&mut self, event: RenderEvent) -> bool {
        match event {
            RenderEvent::Control(request) => {
                self.handle_control(request);
                true
            }
            RenderEvent::Away(reason) => {
                self.away = Some(reason);
                if let Ok(commands) =
                    self.power
                        .apply(PowerInput::Away, &self.config, current_time_of_day())
                {
                    self.send_power(commands);
                }
                self.render_away_frame(reason);
                true
            }
            RenderEvent::AwayEnd => {
                self.away = None;
                if let Ok(commands) =
                    self.power
                        .apply(PowerInput::AwayEnd, &self.config, current_time_of_day())
                {
                    self.send_power(commands);
                }
                self.render_current_with_critical(true);
                true
            }
            RenderEvent::Resize(w, h) => {
                if (w, h) != (self.target_w, self.target_h) && w > 0 && h > 0 {
                    self.target_w = w;
                    self.target_h = h;
                    self.render_current_with_critical(true);
                }
                true
            }
            RenderEvent::Shutdown { reason, done } => {
                self.handle_shutdown(reason, done);
                false
            }
        }
    }

    fn handle_shutdown(&mut self, reason: AwayReason, done: Sender<()>) {
        self.shutting_down = true;
        let (frame, canvas) = if self.config.away.enabled {
            let rotation =
                Rotation::from_degrees(self.config.display.rotate).unwrap_or(Rotation::Deg90);
            let canvas = render_away_sized(
                &self.config.away,
                reason,
                &self.theme,
                &self.config.layout,
                &mut self.images,
                self.target_w,
                self.target_h,
            );
            let frame_rot = if self.target_w == CANVAS_W && self.target_h == CANVAS_H {
                rotation
            } else {
                Rotation::Deg0
            };
            let frame = Rgb565Frame::from_canvas(&canvas, frame_rot);
            (Some(frame), Some(canvas))
        } else {
            (None, None)
        };
        let (ack_tx, ack_rx) = bounded(1);
        let command = IoCommand::AwayShutdown {
            frame,
            canvas,
            cfg: tx_config(&self.config),
            ack: ack_tx,
        };
        if self.io_tx.send(command).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(5));
        }
        let _ = done.send(());
    }

    fn handle_control(&mut self, request: ControlRequest) {
        let result = match request.command {
            ControlCommand::Brightness(percent) => match self.power.apply(
                PowerInput::Brightness(percent),
                &self.config,
                current_time_of_day(),
            ) {
                Ok(commands) => {
                    self.send_power(commands);
                    Ok(format!("brightness {percent}"))
                }
                Err(message) => Err(message),
            },
            ControlCommand::Off => {
                match self
                    .power
                    .apply(PowerInput::UserOff, &self.config, current_time_of_day())
                {
                    Ok(commands) => {
                        self.send_power(commands);
                        Ok("off".to_string())
                    }
                    Err(message) => Err(message),
                }
            }
            ControlCommand::Page(value) => self.handle_page(value),
            ControlCommand::On => match self.power.apply(
                PowerInput::PageSelected,
                &self.config,
                current_time_of_day(),
            ) {
                Ok(commands) => {
                    self.send_power(commands);
                    self.render_current_with_critical(true);
                    Ok("on".to_string())
                }
                Err(message) => Err(message),
            },
            ControlCommand::Theme(name) => self.handle_theme(name),
            ControlCommand::Status => self.handle_status(),
            ControlCommand::Snapshot => self.handle_snapshot(),
        };
        let _ = request.reply.send(result);
    }

    fn handle_theme(&mut self, name: String) -> Result<String, String> {
        let themes = available_themes(&self.config_dir);
        if !themes.iter().any(|candidate| candidate == &name) {
            return Err(format!("unknown theme: {name}"));
        }
        self.config.theme.preset = name.clone();
        let mut warnings = Vec::new();
        self.theme = load_theme(&self.config.theme, &self.config_dir, &mut warnings);
        for warning in warnings {
            eprintln!("kurobe: {warning}");
        }
        self.render_current_with_critical(true);
        Ok(format!("theme {name}"))
    }

    fn handle_status(&self) -> Result<String, String> {
        let display = self
            .display_state
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let pages: Vec<String> = self
            .pages
            .pages
            .iter()
            .map(|page| page.id.clone())
            .collect();
        let themes = available_themes(&self.config_dir);
        let status = DaemonStatus {
            page: self.current_page.clone(),
            pages,
            brightness: self.power.base_brightness(),
            panel_on: !self.power.user_off() && self.power.effective().panel_on,
            theme: self.config.theme.preset.clone(),
            themes,
            display_connected: display.connected,
            display_model: display.model,
            display_port: display.port,
        };
        serde_json::to_string(&status).map_err(|error| error.to_string())
    }

    fn handle_snapshot(&mut self) -> Result<String, String> {
        if self.last_canvas.is_none() {
            self.render_current_with_critical(false);
        }
        let Some(canvas) = self.last_canvas.as_ref() else {
            return Err("no frame available".to_string());
        };
        fs::create_dir_all(&self.runtime_dir)
            .map_err(|error| format!("failed to create runtime dir: {error}"))?;
        let preview_path = self.runtime_dir.join("preview.png");
        let temp_path = self.runtime_dir.join("preview.png.tmp");
        write_png(&temp_path, canvas).map_err(|error| error.to_string())?;
        fs::rename(&temp_path, &preview_path)
            .map_err(|error| format!("failed to save preview png: {error}"))?;
        Ok(preview_path.display().to_string())
    }

    fn handle_page(&mut self, value: String) -> Result<String, String> {
        if self.pages.pages.is_empty() {
            return Err("no enabled pages".to_string());
        }
        let ids: Vec<String> = self
            .pages
            .pages
            .iter()
            .map(|page| page.id.clone())
            .collect();
        let resolved = match value.as_str() {
            "next" => {
                let index = self
                    .current_page
                    .as_deref()
                    .and_then(|id| ids.iter().position(|candidate| candidate == id))
                    .map(|position| (position + 1) % ids.len())
                    .unwrap_or(0);
                ids[index].clone()
            }
            "prev" => {
                let index = self
                    .current_page
                    .as_deref()
                    .and_then(|id| ids.iter().position(|candidate| candidate == id))
                    .map(|position| (position + ids.len() - 1) % ids.len())
                    .unwrap_or(ids.len() - 1);
                ids[index].clone()
            }
            other => {
                if ids.iter().any(|id| id == other) {
                    other.to_string()
                } else {
                    return Err(format!("unknown page: {value}"));
                }
            }
        };
        self.current_page = Some(resolved.clone());
        self.reloader.set_current_page(Some(&resolved));
        if let Ok(commands) = self.power.apply(
            PowerInput::PageSelected,
            &self.config,
            current_time_of_day(),
        ) {
            self.send_power(commands);
        }
        self.render_current_with_critical(true);
        Ok(format!("page {resolved}"))
    }

    fn handle_reload(&mut self) {
        if !self.config.hot_reload {
            return;
        }
        let outcome = self.reloader.reload();
        for warning in &outcome.warnings {
            eprintln!("kurobe: {warning}");
        }
        let mut new_config = outcome.config;
        if let Some(warning) = enforce_panel_rotation(&mut new_config) {
            eprintln!("kurobe: {warning}");
        }
        if let Some(warning) = validate_night_window(&new_config.night) {
            eprintln!("kurobe: {warning}");
        }
        self.config = new_config;
        self.pages = outcome.pages;
        self.theme = outcome.theme;
        self.current_page = outcome.current_page;
        self.reloader.set_current_page(self.current_page.as_deref());
        let _ = self.sensor_cfg_tx.send(poll_config(&self.config));
        if outcome.display_invalidate {
            let _ = self.io_tx.send(IoCommand::Invalidate);
        }
        if outcome.device_changed {
            let _ = self.io_tx.send(IoCommand::Reconnect);
        }
        self.render_current_with_critical(true);
    }
}
