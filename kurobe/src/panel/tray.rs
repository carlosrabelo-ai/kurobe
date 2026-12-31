use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;
use eframe::egui;

use crate::panel::PanelAction;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayState {
    pub window_visible: bool,
    pub daemon_running: bool,
    pub display_label: String,
    pub current_page: Option<String>,
    pub pages: Vec<String>,
    pub panel_on: bool,
    pub brightness: u8,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            window_visible: true,
            daemon_running: false,
            display_label: "Daemon parado".to_string(),
            current_page: None,
            pages: Vec::new(),
            panel_on: true,
            brightness: 100,
        }
    }
}

fn send_action(
    tx: &Sender<PanelAction>,
    egui_ctx: &Arc<Mutex<Option<egui::Context>>>,
    action: PanelAction,
    wake_window: bool,
) {
    let _ = tx.send(action);
    if let Ok(guard) = egui_ctx.lock()
        && let Some(ctx) = guard.as_ref()
    {
        if wake_window {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        ctx.request_repaint();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::sync::{Arc, Mutex};

    use crossbeam_channel::Sender;
    use eframe::egui;
    use ksni::blocking::{Handle, TrayMethods};
    use ksni::{Icon, MenuItem, ToolTip, Tray};

    use super::{TrayState, send_action};
    use crate::panel::PanelAction;
    use crate::panel::icon::icon_argb32;

    struct KurobeTray {
        state: TrayState,
        actions_tx: Sender<PanelAction>,
        egui_ctx: Arc<Mutex<Option<egui::Context>>>,
        icon_data: Vec<Icon>,
    }

    impl KurobeTray {
        fn emit(&self, action: PanelAction) {
            let wake_window = matches!(action, PanelAction::ShowWindow)
                || (matches!(action, PanelAction::ToggleWindow) && !self.state.window_visible);
            send_action(&self.actions_tx, &self.egui_ctx, action, wake_window);
        }
    }

    impl Tray for KurobeTray {
        fn id(&self) -> String {
            "kurobe-panel".to_string()
        }

        fn title(&self) -> String {
            "kurobe".to_string()
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            self.icon_data.clone()
        }

        fn tool_tip(&self) -> ToolTip {
            let page_text = self.state.current_page.as_deref().unwrap_or("—");
            let description = if self.state.daemon_running {
                format!(
                    "{} · Página: {page_text} · Brilho: {}%",
                    self.state.display_label, self.state.brightness
                )
            } else {
                "Daemon parado".to_string()
            };
            ToolTip {
                title: "kurobe".to_string(),
                description,
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32, _xdg_token: Option<String>) {
            self.emit(PanelAction::ToggleWindow);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            use ksni::menu::{CheckmarkItem, StandardItem, Submenu};

            let toggle_label = if self.state.window_visible {
                "Ocultar Painel"
            } else {
                "Abrir Painel"
            };
            let mut items: Vec<MenuItem<Self>> = vec![
                StandardItem {
                    label: toggle_label.to_string(),
                    activate: Box::new(|this: &mut Self, _| {
                        this.emit(PanelAction::ToggleWindow);
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Próxima Página".to_string(),
                    enabled: self.state.daemon_running,
                    activate: Box::new(|this: &mut Self, _| {
                        this.emit(PanelAction::NextPage);
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Página Anterior".to_string(),
                    enabled: self.state.daemon_running,
                    activate: Box::new(|this: &mut Self, _| {
                        this.emit(PanelAction::PrevPage);
                    }),
                    ..Default::default()
                }
                .into(),
            ];

            if !self.state.pages.is_empty() {
                let submenu_items: Vec<MenuItem<Self>> = self
                    .state
                    .pages
                    .iter()
                    .map(|page_id| {
                        let id = page_id.clone();
                        let checked = self.state.current_page.as_deref() == Some(page_id.as_str());
                        CheckmarkItem {
                            label: page_id.clone(),
                            checked,
                            enabled: self.state.daemon_running,
                            activate: Box::new(move |this: &mut Self, _| {
                                this.emit(PanelAction::SelectPage(id.clone()));
                            }),
                            ..Default::default()
                        }
                        .into()
                    })
                    .collect();
                items.push(
                    Submenu {
                        label: "Páginas".to_string(),
                        submenu: submenu_items,
                        ..Default::default()
                    }
                    .into(),
                );
            }

            items.push(
                CheckmarkItem {
                    label: "Tela Ligada".to_string(),
                    checked: self.state.panel_on,
                    enabled: self.state.daemon_running,
                    activate: Box::new(|this: &mut Self, _| {
                        this.emit(PanelAction::TogglePower);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);

            if self.state.daemon_running {
                items.push(
                    StandardItem {
                        label: "Parar Daemon".to_string(),
                        activate: Box::new(|this: &mut Self, _| {
                            this.emit(PanelAction::StopDaemon);
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            } else {
                items.push(
                    StandardItem {
                        label: "Iniciar Daemon".to_string(),
                        activate: Box::new(|this: &mut Self, _| {
                            this.emit(PanelAction::StartDaemon);
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }

            items.push(
                StandardItem {
                    label: "Sair".to_string(),
                    activate: Box::new(|this: &mut Self, _| {
                        this.emit(PanelAction::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            );

            items
        }
    }

    pub struct TrayController {
        handle: Handle<KurobeTray>,
    }

    impl TrayController {
        pub fn spawn(
            actions_tx: Sender<PanelAction>,
            initial_state: TrayState,
            egui_ctx: Arc<Mutex<Option<egui::Context>>>,
        ) -> Result<Self, String> {
            let (width, height, data) = icon_argb32();
            let tray = KurobeTray {
                state: initial_state,
                actions_tx,
                egui_ctx,
                icon_data: vec![Icon {
                    width,
                    height,
                    data,
                }],
            };
            let handle = tray
                .assume_sni_available(true)
                .spawn()
                .map_err(|error| format!("failed to start system tray: {error}"))?;
            Ok(Self { handle })
        }

        pub fn refresh(&self, state: TrayState) {
            let _ = self.handle.update(move |tray| {
                tray.state = state;
            });
        }

        pub fn shutdown(self) {
            self.handle.shutdown().wait();
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use crossbeam_channel::Sender;
    use eframe::egui;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    use super::{TrayState, send_action};
    use crate::panel::PanelAction;
    use crate::panel::icon::icon_rgba32;

    pub struct TrayController {
        tray: TrayIcon,
        state: Arc<Mutex<TrayState>>,
        stop: Arc<AtomicBool>,
        worker: Option<JoinHandle<()>>,
    }

    impl TrayController {
        pub fn spawn(
            actions_tx: Sender<PanelAction>,
            initial_state: TrayState,
            egui_ctx: Arc<Mutex<Option<egui::Context>>>,
        ) -> Result<Self, String> {
            let (w, h, rgba) = icon_rgba32();
            let icon = Icon::from_rgba(rgba, w, h)
                .map_err(|error| format!("invalid tray icon: {error}"))?;
            let menu = Menu::new();
            let toggle_item = MenuItem::with_id("toggle", "Abrir / Ocultar Painel", true, None);
            let next_item = MenuItem::with_id("next", "Próxima Página", true, None);
            let prev_item = MenuItem::with_id("prev", "Página Anterior", true, None);
            let power_item = MenuItem::with_id("power", "Ligar / Desligar Tela", true, None);
            let daemon_item = MenuItem::with_id("daemon", "Iniciar / Parar Daemon", true, None);
            let quit_item = MenuItem::with_id("quit", "Sair", true, None);
            let _ = menu.append(&toggle_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&next_item);
            let _ = menu.append(&prev_item);
            let _ = menu.append(&power_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&daemon_item);
            let _ = menu.append(&quit_item);

            let tray = TrayIconBuilder::new()
                .with_tooltip("kurobe")
                .with_icon(icon)
                .with_menu(Box::new(menu))
                .build()
                .map_err(|error| format!("failed to build system tray: {error}"))?;

            let stop = Arc::new(AtomicBool::new(false));
            let stop_flag = Arc::clone(&stop);
            let state_cell = Arc::new(Mutex::new(initial_state));
            let state_for_thread = Arc::clone(&state_cell);
            let worker = thread::spawn(move || {
                let menu_rx = MenuEvent::receiver();
                let tray_rx = TrayIconEvent::receiver();
                while !stop_flag.load(Ordering::Relaxed) {
                    if let Ok(event) = menu_rx.try_recv() {
                        let action = match event.id.0.as_str() {
                            "toggle" => Some(PanelAction::ToggleWindow),
                            "next" => Some(PanelAction::NextPage),
                            "prev" => Some(PanelAction::PrevPage),
                            "power" => Some(PanelAction::TogglePower),
                            "daemon" => {
                                let running = state_for_thread
                                    .lock()
                                    .map(|guard| guard.daemon_running)
                                    .unwrap_or(false);
                                if running {
                                    Some(PanelAction::StopDaemon)
                                } else {
                                    Some(PanelAction::StartDaemon)
                                }
                            }
                            "quit" => Some(PanelAction::Quit),
                            _ => None,
                        };
                        if let Some(action) = action {
                            let window_visible = state_for_thread
                                .lock()
                                .map(|guard| guard.window_visible)
                                .unwrap_or(true);
                            let wake_window = matches!(action, PanelAction::ShowWindow)
                                || (matches!(action, PanelAction::ToggleWindow) && !window_visible);
                            send_action(&actions_tx, &egui_ctx, action, wake_window);
                        }
                    }
                    if let Ok(TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }) = tray_rx.try_recv()
                    {
                        let window_visible = state_for_thread
                            .lock()
                            .map(|guard| guard.window_visible)
                            .unwrap_or(true);
                        send_action(
                            &actions_tx,
                            &egui_ctx,
                            PanelAction::ToggleWindow,
                            !window_visible,
                        );
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            });

            Ok(Self {
                tray,
                state: state_cell,
                stop,
                worker: Some(worker),
            })
        }

        pub fn refresh(&self, state: TrayState) {
            let text = if state.daemon_running {
                format!(
                    "kurobe — {} · {}%",
                    state.display_label, state.brightness
                )
            } else {
                "kurobe — Daemon parado".to_string()
            };
            if let Ok(mut guard) = self.state.lock() {
                *guard = state;
            }
            let _ = self.tray.set_tooltip(Some(text));
        }

        pub fn shutdown(mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.worker.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use std::sync::{Arc, Mutex};

    use crossbeam_channel::Sender;
    use eframe::egui;

    use super::TrayState;
    use crate::panel::PanelAction;

    pub struct TrayController;

    impl TrayController {
        pub fn spawn(
            _actions_tx: Sender<PanelAction>,
            _initial_state: TrayState,
            _egui_ctx: Arc<Mutex<Option<egui::Context>>>,
        ) -> Result<Self, String> {
            Ok(Self)
        }

        pub fn refresh(&self, _state: TrayState) {}

        pub fn shutdown(self) {}
    }
}

pub use platform::TrayController;
