use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportCommand,
};

use crate::gfx::png::read_png;
use crate::panel::icon::icon_rgba32;
use crate::panel::supervisor::DaemonSupervisor;
use crate::panel::tray::{TrayController, TrayState};
use crate::panel::{PanelAction, PanelClient};
use crate::runtime::control::DaemonStatus;

pub const PANEL_WIDTH: f32 = 380.0;
pub const PANEL_HEIGHT: f32 = 540.0;
const PREVIEW_WIDTH: f32 = 356.0;
const PREVIEW_HEIGHT: f32 = 214.0;
const POLL_VISIBLE: Duration = Duration::from_millis(1000);
const POLL_HIDDEN: Duration = Duration::from_millis(3000);
const BRIGHTNESS_DEBOUNCE: Duration = Duration::from_millis(120);

const COLOR_BG: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x12);
const COLOR_SURFACE: Color32 = Color32::from_rgb(0x14, 0x14, 0x1f);
const COLOR_SURFACE_ALT: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x2b);
const COLOR_BORDER: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x44);
const COLOR_ACCENT: Color32 = Color32::from_rgb(0x00, 0xd7, 0xff);
const COLOR_GREEN: Color32 = Color32::from_rgb(0x5f, 0xdf, 0x5f);
const COLOR_WARN: Color32 = Color32::from_rgb(0xff, 0xc8, 0x4a);
const COLOR_ERROR: Color32 = Color32::from_rgb(0xff, 0x64, 0x64);
const COLOR_TEXT: Color32 = Color32::from_rgb(0xec, 0xee, 0xf6);
const COLOR_MUTED: Color32 = Color32::from_rgb(0x8e, 0x93, 0xb0);

#[derive(Debug, Clone)]
pub struct PanelOptions {
    pub config_dir: PathBuf,
    pub state_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub start_minimized: bool,
    pub autostart_daemon: bool,
}

enum WorkerCmd {
    Poll { want_snapshot: bool },
    Action(PanelAction),
    Stop { stop_managed_daemon: bool },
}

struct PreviewFrame {
    image: egui::ColorImage,
    dims: (u32, u32),
}

struct WorkerUpdate {
    daemon_running: bool,
    daemon_managed: bool,
    status: Option<DaemonStatus>,
    preview: Option<PreviewFrame>,
    error: Option<String>,
}

fn load_preview_frame(client: &PanelClient) -> Result<PreviewFrame, String> {
    let path = client.fetch_snapshot()?;
    let canvas = read_png(&path).map_err(|error| format!("falha ao ler preview: {error}"))?;
    let width = canvas.width() as usize;
    let height = canvas.height() as usize;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for px in canvas.pixels() {
        rgba.push(px.r);
        rgba.push(px.g);
        rgba.push(px.b);
        rgba.push(px.a);
    }
    Ok(PreviewFrame {
        image: egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba),
        dims: (canvas.width(), canvas.height()),
    })
}

fn cycle_page(
    status: Option<&DaemonStatus>,
    client: &PanelClient,
    delta: isize,
) -> Result<(), String> {
    let cmd = if delta >= 0 { "next" } else { "prev" };
    if let Some(st) = status
        && !st.pages.is_empty()
    {
        if let Some(current) = st.page.as_deref()
            && let Some(pos) = st.pages.iter().position(|p| p == current)
        {
            let len = st.pages.len() as isize;
            let next_idx = ((pos as isize + delta).rem_euclid(len)) as usize;
            let target = &st.pages[next_idx];
            client.set_page(target)?;
            return Ok(());
        }
        client.set_page(&st.pages[0])?;
        return Ok(());
    }
    client.set_page(cmd)?;
    Ok(())
}

fn send_worker_update(
    tx: &Sender<WorkerUpdate>,
    egui_ctx: &Arc<Mutex<Option<egui::Context>>>,
    update: WorkerUpdate,
) {
    let _ = tx.send(update);
    if let Ok(guard) = egui_ctx.lock()
        && let Some(ctx) = guard.as_ref()
    {
        ctx.request_repaint();
    }
}

fn worker_poll(
    supervisor: &mut DaemonSupervisor,
    client: &PanelClient,
    want_snapshot: bool,
    last_status: &mut Option<DaemonStatus>,
    error: Option<String>,
) -> WorkerUpdate {
    let mut final_error = error;
    let status = match client.fetch_status() {
        Ok(st) => {
            *last_status = Some(st.clone());
            Some(st)
        }
        Err(_) => {
            *last_status = None;
            None
        }
    };
    let daemon_running = status.is_some();
    let preview = if daemon_running && want_snapshot {
        match load_preview_frame(client) {
            Ok(frame) => Some(frame),
            Err(err) => {
                if final_error.is_none() {
                    final_error = Some(err);
                }
                None
            }
        }
    } else {
        None
    };

    WorkerUpdate {
        daemon_running,
        daemon_managed: supervisor.is_managed(),
        status,
        preview,
        error: final_error,
    }
}

fn spawn_worker(
    options: &PanelOptions,
    cmd_rx: Receiver<WorkerCmd>,
    update_tx: Sender<WorkerUpdate>,
    egui_ctx: Arc<Mutex<Option<egui::Context>>>,
) -> JoinHandle<()> {
    let config_dir = options.config_dir.clone();
    let state_dir = options.state_dir.clone();
    let runtime_dir = options.runtime_dir.clone();
    let autostart = options.autostart_daemon;
    let initial_snapshot = !options.start_minimized;

    thread::spawn(move || {
        let mut supervisor = DaemonSupervisor::new(config_dir, state_dir, runtime_dir.clone());
        let client = PanelClient::from_runtime_dir(&runtime_dir);
        let mut last_status: Option<DaemonStatus> = None;
        let mut window_visible = initial_snapshot;

        let boot_error = if autostart {
            supervisor.start(&client).err()
        } else {
            None
        };
        let initial = worker_poll(
            &mut supervisor,
            &client,
            window_visible,
            &mut last_status,
            boot_error,
        );
        send_worker_update(&update_tx, &egui_ctx, initial);

        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                WorkerCmd::Poll { want_snapshot } => {
                    window_visible = want_snapshot;
                    let update = worker_poll(
                        &mut supervisor,
                        &client,
                        want_snapshot,
                        &mut last_status,
                        None,
                    );
                    send_worker_update(&update_tx, &egui_ctx, update);
                }
                WorkerCmd::Action(action) => {
                    let result = match action {
                        PanelAction::SelectPage(name) => client.set_page(&name).map(|_| ()),
                        PanelAction::NextPage => cycle_page(last_status.as_ref(), &client, 1),
                        PanelAction::PrevPage => cycle_page(last_status.as_ref(), &client, -1),
                        PanelAction::SetBrightness(percent) => {
                            client.set_brightness(percent).map(|_| ())
                        }
                        PanelAction::SetTheme(name) => client.set_theme(&name).map(|_| ()),
                        PanelAction::TogglePower => {
                            let panel_on =
                                last_status.as_ref().map(|st| st.panel_on).unwrap_or(true);
                            if panel_on {
                                client.screen_off().map(|_| ())
                            } else {
                                client.screen_on().map(|_| ())
                            }
                        }
                        PanelAction::StartDaemon => supervisor.start(&client),
                        PanelAction::StopDaemon => supervisor.stop(),
                        PanelAction::ToggleWindow
                        | PanelAction::ShowWindow
                        | PanelAction::HideWindow
                        | PanelAction::Quit => continue,
                    };
                    let update = worker_poll(
                        &mut supervisor,
                        &client,
                        window_visible,
                        &mut last_status,
                        result.err(),
                    );
                    send_worker_update(&update_tx, &egui_ctx, update);
                }
                WorkerCmd::Stop {
                    stop_managed_daemon,
                } => {
                    if stop_managed_daemon {
                        supervisor.stop_if_managed();
                    }
                    break;
                }
            }
        }
    })
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = COLOR_BG;
    visuals.panel_fill = COLOR_BG;
    visuals.extreme_bg_color = COLOR_SURFACE;
    visuals.faint_bg_color = COLOR_SURFACE_ALT;
    visuals.override_text_color = Some(COLOR_TEXT);
    visuals.window_stroke = Stroke::new(1.0, COLOR_BORDER);
    visuals.selection.bg_fill = COLOR_ACCENT.gamma_multiply(0.28);
    visuals.selection.stroke = Stroke::new(1.0, COLOR_ACCENT);

    visuals.widgets.inactive.bg_fill = COLOR_SURFACE_ALT;
    visuals.widgets.inactive.weak_bg_fill = COLOR_SURFACE_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, COLOR_BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, COLOR_TEXT);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x25, 0x25, 0x3a);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x25, 0x25, 0x3a);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, COLOR_ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, COLOR_TEXT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = COLOR_ACCENT.gamma_multiply(0.25);
    visuals.widgets.active.weak_bg_fill = COLOR_ACCENT.gamma_multiply(0.25);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, COLOR_ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, COLOR_TEXT);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    ctx.set_visuals(visuals);
}

fn display_status_label(daemon_running: bool, status: Option<&DaemonStatus>) -> String {
    if !daemon_running {
        return "Daemon parado".to_string();
    }
    match status {
        Some(st) if st.display_connected => {
            let model = st.display_model.as_deref().unwrap_or("Display");
            match st.display_port.as_deref() {
                Some(port) => format!("{model} ({port})"),
                None => model.to_string(),
            }
        }
        Some(_) => "Aguardando display".to_string(),
        None => "Conectando...".to_string(),
    }
}

fn card_frame() -> Frame {
    Frame::NONE
        .fill(COLOR_SURFACE)
        .stroke(Stroke::new(1.0, COLOR_BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

pub struct KurobePanelApp {
    actions_tx: Sender<PanelAction>,
    actions_rx: Receiver<PanelAction>,
    worker_cmd_tx: Sender<WorkerCmd>,
    worker_update_rx: Receiver<WorkerUpdate>,
    tray: Option<TrayController>,
    egui_ctx: Arc<Mutex<Option<egui::Context>>>,
    window_visible: bool,
    allow_close: bool,
    daemon_running: bool,
    daemon_managed: bool,
    status: Option<DaemonStatus>,
    last_error: Option<String>,
    preview_texture: Option<TextureHandle>,
    preview_dims: Option<(u32, u32)>,
    brightness_draft: u8,
    pending_brightness: Option<(u8, Instant)>,
    last_poll: Instant,
    last_tray_state: Option<TrayState>,
    theme_applied: bool,
}

impl KurobePanelApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        actions_tx: Sender<PanelAction>,
        actions_rx: Receiver<PanelAction>,
        worker_cmd_tx: Sender<WorkerCmd>,
        worker_update_rx: Receiver<WorkerUpdate>,
        tray: Option<TrayController>,
        egui_ctx: Arc<Mutex<Option<egui::Context>>>,
        start_minimized: bool,
    ) -> Self {
        Self {
            actions_tx,
            actions_rx,
            worker_cmd_tx,
            worker_update_rx,
            tray,
            egui_ctx,
            window_visible: !start_minimized,
            allow_close: false,
            daemon_running: false,
            daemon_managed: false,
            status: None,
            last_error: None,
            preview_texture: None,
            preview_dims: None,
            brightness_draft: 100,
            pending_brightness: None,
            last_poll: Instant::now(),
            last_tray_state: None,
            theme_applied: false,
        }
    }

    fn current_tray_state(&self) -> TrayState {
        TrayState {
            window_visible: self.window_visible,
            daemon_running: self.daemon_running,
            display_label: display_status_label(self.daemon_running, self.status.as_ref()),
            current_page: self.status.as_ref().and_then(|st| st.page.clone()),
            pages: self
                .status
                .as_ref()
                .map(|st| st.pages.clone())
                .unwrap_or_default(),
            panel_on: self.status.as_ref().map(|st| st.panel_on).unwrap_or(true),
            brightness: self
                .status
                .as_ref()
                .map(|st| st.brightness)
                .unwrap_or(self.brightness_draft),
        }
    }

    fn sync_tray(&mut self) {
        let next = self.current_tray_state();
        if self.last_tray_state.as_ref() != Some(&next) {
            if let Some(tray) = self.tray.as_ref() {
                tray.refresh(next.clone());
            }
            self.last_tray_state = Some(next);
        }
    }

    fn set_window_visible(&mut self, ctx: &egui::Context, visible: bool) {
        self.window_visible = visible;
        if visible {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            let _ = self.worker_cmd_tx.send(WorkerCmd::Poll {
                want_snapshot: true,
            });
            self.last_poll = Instant::now();
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.sync_tray();
    }

    fn queue_action(&self, action: PanelAction) {
        let _ = self.actions_tx.send(action);
    }

    fn drain_actions(&mut self, ctx: &egui::Context) {
        while let Ok(action) = self.actions_rx.try_recv() {
            match action {
                PanelAction::ToggleWindow => {
                    self.set_window_visible(ctx, !self.window_visible);
                }
                PanelAction::ShowWindow => {
                    self.set_window_visible(ctx, true);
                }
                PanelAction::HideWindow => {
                    self.set_window_visible(ctx, false);
                }
                PanelAction::Quit => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                other => {
                    let _ = self.worker_cmd_tx.send(WorkerCmd::Action(other));
                }
            }
        }
    }

    fn drain_updates(&mut self, ctx: &egui::Context) {
        while let Ok(update) = self.worker_update_rx.try_recv() {
            self.daemon_running = update.daemon_running;
            self.daemon_managed = update.daemon_managed;
            if let Some(st) = update.status {
                if self.pending_brightness.is_none() {
                    self.brightness_draft = st.brightness;
                }
                self.status = Some(st);
            } else {
                self.status = None;
                self.preview_texture = None;
                self.preview_dims = None;
            }
            if let Some(frame) = update.preview {
                self.preview_dims = Some(frame.dims);
                match self.preview_texture.as_mut() {
                    Some(tex) => tex.set(frame.image, TextureOptions::LINEAR),
                    None => {
                        self.preview_texture = Some(ctx.load_texture(
                            "kurobe-preview",
                            frame.image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            }
            self.last_error = update.error;
        }
        self.sync_tray();
    }

    fn flush_brightness_debounce(&mut self, force: bool) {
        if let Some((value, scheduled_at)) = self.pending_brightness
            && (force || scheduled_at.elapsed() >= BRIGHTNESS_DEBOUNCE)
        {
            self.pending_brightness = None;
            let _ = self
                .worker_cmd_tx
                .send(WorkerCmd::Action(PanelAction::SetBrightness(value)));
        }
    }

    fn draw_status_card(&self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let (dot_color, badge_text) = if !self.daemon_running {
                    (COLOR_ERROR, "Parado")
                } else if self.status.as_ref().is_some_and(|st| st.display_connected) {
                    (COLOR_GREEN, "Conectado")
                } else {
                    (COLOR_WARN, "Aguardando")
                };

                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("kurobe")
                                .font(FontId::proportional(16.0))
                                .strong()
                                .color(COLOR_TEXT),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("● {badge_text}"))
                                .font(FontId::proportional(11.5))
                                .color(dot_color),
                        );
                    });
                    let subtitle = display_status_label(self.daemon_running, self.status.as_ref());
                    ui.label(
                        RichText::new(subtitle)
                            .font(FontId::proportional(11.0))
                            .color(COLOR_MUTED),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (label, action) = if self.daemon_running {
                        ("Parar", PanelAction::StopDaemon)
                    } else {
                        ("Iniciar", PanelAction::StartDaemon)
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).size(11.5))
                                .min_size(Vec2::new(62.0, 26.0)),
                        )
                        .clicked()
                    {
                        self.queue_action(action);
                    }
                });
            });
        });
    }

    fn draw_preview(&self, ui: &mut egui::Ui) {
        let size = Vec2::new(PREVIEW_WIDTH, PREVIEW_HEIGHT);
        let (rect, _resp) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), COLOR_SURFACE);
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0, COLOR_BORDER),
            egui::StrokeKind::Inside,
        );

        let panel_on = self.status.as_ref().is_none_or(|st| st.panel_on);
        if self.daemon_running
            && panel_on
            && let Some(tex) = self.preview_texture.as_ref()
            && let Some((w, h)) = self.preview_dims
            && w > 0
            && h > 0
        {
            let inner = rect.shrink(3.0);
            let scale = (inner.width() / w as f32).min(inner.height() / h as f32);
            let draw_size = Vec2::new(w as f32 * scale, h as f32 * scale);
            let image_rect = egui::Rect::from_center_size(inner.center(), draw_size);
            painter.image(
                tex.id(),
                image_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let msg = if !self.daemon_running {
                "Daemon parado\nClique em Iniciar para exibir o painel"
            } else if !panel_on {
                "Tela desligada"
            } else {
                "Aguardando preview..."
            };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                msg,
                FontId::proportional(12.0),
                COLOR_MUTED,
            );
        }
    }

    fn draw_pages_card(&self, ui: &mut egui::Ui) {
        let enabled = self.daemon_running;
        let current_page = self.status.as_ref().and_then(|st| st.page.as_deref());
        let pages: &[String] = self
            .status
            .as_ref()
            .map(|st| st.pages.as_slice())
            .unwrap_or(&[]);

        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("PÁGINA")
                        .font(FontId::proportional(10.5))
                        .strong()
                        .color(COLOR_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        if ui
                            .add(egui::Button::new(">").min_size(Vec2::new(26.0, 22.0)))
                            .clicked()
                        {
                            self.queue_action(PanelAction::NextPage);
                        }
                        if ui
                            .add(egui::Button::new("<").min_size(Vec2::new(26.0, 22.0)))
                            .clicked()
                        {
                            self.queue_action(PanelAction::PrevPage);
                        }
                    });
                    if let Some(page) = current_page {
                        ui.label(
                            RichText::new(page)
                                .font(FontId::proportional(11.5))
                                .color(COLOR_ACCENT),
                        );
                    }
                });
            });
            ui.add_space(6.0);

            if pages.is_empty() {
                ui.label(
                    RichText::new("Nenhuma página disponível")
                        .font(FontId::proportional(11.0))
                        .color(COLOR_MUTED),
                );
                return;
            }

            let cols = 4;
            let gap = 6.0;
            let avail = ui.available_width();
            let btn_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);

            egui::Grid::new("pages-grid")
                .spacing(Vec2::new(gap, gap))
                .show(ui, |ui| {
                    for (idx, page_id) in pages.iter().enumerate() {
                        let active = current_page == Some(page_id.as_str());
                        let mut button =
                            egui::Button::new(RichText::new(page_id).size(11.0).color(if active {
                                COLOR_BG
                            } else {
                                COLOR_TEXT
                            }))
                            .min_size(Vec2::new(btn_w, 26.0));
                        if active {
                            button = button
                                .fill(COLOR_ACCENT)
                                .stroke(Stroke::new(1.0, COLOR_ACCENT));
                        }
                        if ui.add_enabled(enabled, button).clicked() {
                            self.queue_action(PanelAction::SelectPage(page_id.clone()));
                        }
                        if (idx + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        });
    }

    fn draw_brightness_card(&mut self, ui: &mut egui::Ui) {
        let enabled = self.daemon_running;
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("BRILHO")
                        .font(FontId::proportional(10.5))
                        .strong()
                        .color(COLOR_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", self.brightness_draft))
                            .font(FontId::proportional(12.0))
                            .strong()
                            .color(COLOR_ACCENT),
                    );
                });
            });
            ui.add_space(4.0);

            ui.add_enabled_ui(enabled, |ui| {
                ui.spacing_mut().slider_width = ui.available_width() - 8.0;
                let mut val = self.brightness_draft;
                let resp = ui.add(egui::Slider::new(&mut val, 0..=100).show_value(false));
                if resp.changed() {
                    self.brightness_draft = val;
                    self.pending_brightness = Some((val, Instant::now()));
                }
                if resp.drag_stopped() {
                    self.flush_brightness_debounce(true);
                }

                ui.add_space(6.0);
                let presets = [25u8, 50, 75, 100];
                let gap = 6.0;
                let btn_w = ((ui.available_width() - gap * 3.0) / 4.0).max(40.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for preset in presets {
                        let active = self.brightness_draft == preset;
                        let mut btn = egui::Button::new(
                            RichText::new(format!("{preset}%"))
                                .size(11.0)
                                .color(if active { COLOR_BG } else { COLOR_TEXT }),
                        )
                        .min_size(Vec2::new(btn_w, 24.0));
                        if active {
                            btn = btn
                                .fill(COLOR_ACCENT)
                                .stroke(Stroke::new(1.0, COLOR_ACCENT));
                        }
                        if ui.add(btn).clicked() {
                            self.brightness_draft = preset;
                            self.pending_brightness = None;
                            self.queue_action(PanelAction::SetBrightness(preset));
                        }
                    }
                });
            });
        });
    }

    fn draw_theme_and_power_card(&self, ui: &mut egui::Ui) {
        let enabled = self.daemon_running;
        let active_theme = self
            .status
            .as_ref()
            .map(|st| st.theme.as_str())
            .unwrap_or("—");
        let themes: &[String] = self
            .status
            .as_ref()
            .map(|st| st.themes.as_slice())
            .unwrap_or(&[]);
        let panel_on = self.status.as_ref().is_none_or(|st| st.panel_on);

        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("TEMA")
                            .font(FontId::proportional(10.5))
                            .strong()
                            .color(COLOR_MUTED),
                    );
                    ui.add_space(2.0);
                    ui.add_enabled_ui(enabled && !themes.is_empty(), |ui| {
                        egui::ComboBox::from_id_salt("theme-selector")
                            .width(196.0)
                            .selected_text(active_theme)
                            .show_ui(ui, |ui| {
                                for theme_name in themes {
                                    let selected = theme_name == active_theme;
                                    if ui.selectable_label(selected, theme_name).clicked()
                                        && !selected
                                    {
                                        self.queue_action(PanelAction::SetTheme(
                                            theme_name.clone(),
                                        ));
                                    }
                                }
                            });
                    });
                });

                ui.with_layout(Layout::right_to_left(Align::BOTTOM), |ui| {
                    let (label, fill, text_color) = if panel_on {
                        (
                            "Tela: Ligada",
                            COLOR_GREEN.gamma_multiply(0.22),
                            COLOR_GREEN,
                        )
                    } else {
                        ("Tela: Desligada", COLOR_SURFACE_ALT, COLOR_MUTED)
                    };
                    let btn = egui::Button::new(
                        RichText::new(label).size(11.5).strong().color(text_color),
                    )
                    .fill(fill)
                    .stroke(Stroke::new(
                        1.0,
                        if panel_on { COLOR_GREEN } else { COLOR_BORDER },
                    ))
                    .min_size(Vec2::new(124.0, 28.0));
                    if ui.add_enabled(enabled, btn).clicked() {
                        self.queue_action(PanelAction::TogglePower);
                    }
                });
            });
        });
    }

    fn draw_footer(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(error) = self.last_error.as_deref() {
                ui.add(
                    egui::Label::new(
                        RichText::new(error)
                            .font(FontId::proportional(10.5))
                            .color(COLOR_ERROR),
                    )
                    .truncate(),
                );
            } else {
                let managed_note = if self.daemon_managed {
                    "Daemon gerenciado"
                } else if self.daemon_running {
                    "Daemon externo"
                } else {
                    "Pronto"
                };
                ui.label(
                    RichText::new(managed_note)
                        .font(FontId::proportional(10.5))
                        .color(COLOR_MUTED),
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Sair").size(11.5).color(COLOR_ERROR))
                            .min_size(Vec2::new(56.0, 24.0)),
                    )
                    .clicked()
                {
                    self.queue_action(PanelAction::Quit);
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Ocultar").size(11.5))
                            .min_size(Vec2::new(66.0, 24.0)),
                    )
                    .clicked()
                {
                    self.queue_action(PanelAction::HideWindow);
                }
            });
        });
    }
}

impl eframe::App for KurobePanelApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.theme_applied {
            configure_theme(&ctx);
            self.theme_applied = true;
            if let Ok(mut guard) = self.egui_ctx.lock() {
                *guard = Some(ctx.clone());
            }
        }

        if ctx.input(|input| input.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.set_window_visible(&ctx, false);
            ctx.request_repaint_after(POLL_HIDDEN);
            return;
        }

        self.drain_actions(&ctx);
        self.drain_updates(&ctx);
        self.flush_brightness_debounce(false);

        let poll_interval = if self.window_visible {
            POLL_VISIBLE
        } else {
            POLL_HIDDEN
        };
        if self.last_poll.elapsed() >= poll_interval {
            let _ = self.worker_cmd_tx.send(WorkerCmd::Poll {
                want_snapshot: self.window_visible,
            });
            self.last_poll = Instant::now();
        }
        ctx.request_repaint_after(poll_interval);

        if !self.window_visible {
            return;
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(COLOR_BG).inner_margin(Margin::same(12)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                self.draw_status_card(ui);
                self.draw_preview(ui);
                self.draw_pages_card(ui);
                self.draw_brightness_card(ui);
                self.draw_theme_and_power_card(ui);
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    self.draw_footer(ui);
                });
            });
    }
}

impl Drop for KurobePanelApp {
    fn drop(&mut self) {
        if let Some(controller) = self.tray.take() {
            controller.shutdown();
        }
    }
}

pub fn run_panel(options: PanelOptions) -> Result<(), String> {
    let (actions_tx, actions_rx) = unbounded::<PanelAction>();
    let (worker_cmd_tx, worker_cmd_rx) = unbounded::<WorkerCmd>();
    let (worker_update_tx, worker_update_rx) = unbounded::<WorkerUpdate>();
    let egui_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

    let worker_handle = spawn_worker(
        &options,
        worker_cmd_rx,
        worker_update_tx,
        Arc::clone(&egui_ctx),
    );

    let initial_tray_state = TrayState {
        window_visible: !options.start_minimized,
        ..TrayState::default()
    };
    let tray = match TrayController::spawn(
        actions_tx.clone(),
        initial_tray_state,
        Arc::clone(&egui_ctx),
    ) {
        Ok(controller) => Some(controller),
        Err(error) => {
            eprintln!("kurobe-panel: aviso: {error}");
            None
        }
    };

    let (icon_w, icon_h, icon_rgba) = icon_rgba32();
    let viewport = ViewportBuilder::default()
        .with_title("kurobe — Painel de Controle")
        .with_inner_size([PANEL_WIDTH, PANEL_HEIGHT])
        .with_min_inner_size([PANEL_WIDTH, PANEL_HEIGHT])
        .with_max_inner_size([PANEL_WIDTH, PANEL_HEIGHT])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_visible(!options.start_minimized)
        .with_icon(Arc::new(egui::IconData {
            rgba: icon_rgba,
            width: icon_w,
            height: icon_h,
        }));

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    let start_minimized = options.start_minimized;
    let worker_cmd_tx_for_app = worker_cmd_tx.clone();
    let app_result = eframe::run_native(
        "kurobe-panel",
        native_options,
        Box::new(move |_cc| {
            Ok(Box::new(KurobePanelApp::new(
                actions_tx,
                actions_rx,
                worker_cmd_tx_for_app,
                worker_update_rx,
                tray,
                egui_ctx,
                start_minimized,
            )))
        }),
    );

    let _ = worker_cmd_tx.send(WorkerCmd::Stop {
        stop_managed_daemon: true,
    });
    let _ = worker_handle.join();

    app_result.map_err(|error| format!("eframe error: {error}"))
}
