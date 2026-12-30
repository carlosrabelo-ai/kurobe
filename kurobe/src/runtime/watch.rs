use std::fmt::{self, Formatter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded, unbounded};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::config::load::load_config_file;
use crate::config::model::{Config, DeviceSection, DisplaySection};
use crate::config::pages::{Pages, load_pages_file};
use crate::config::validate::validate_home_page;
use crate::render::theme::{Theme, load_theme};

pub const DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadEvent {
    Reload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatcherError {
    MissingDirectory(PathBuf),
    Notify(String),
}

impl fmt::Display for WatcherError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDirectory(path) => write!(
                f,
                "config: watch disabled: directory not found: {}",
                path.display()
            ),
            Self::Notify(message) => write!(f, "config: watch failed: {message}"),
        }
    }
}

impl std::error::Error for WatcherError {}

pub fn is_relevant_path(path: &Path, config_dir: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(config_dir) else {
        return false;
    };
    if relative == Path::new("config.yaml") || relative == Path::new("pages.yaml") {
        return true;
    }
    let extension = relative
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("png") => true,
        Some("yaml" | "yml") => relative.starts_with("themes"),
        _ => false,
    }
}

pub struct ReloadWatcher {
    #[allow(dead_code)]
    watcher: RecommendedWatcher,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    receiver: Receiver<ReloadEvent>,
}

impl ReloadWatcher {
    pub fn start(config_dir: &Path) -> Result<Self, WatcherError> {
        if !config_dir.is_dir() {
            return Err(WatcherError::MissingDirectory(config_dir.to_path_buf()));
        }
        let (notify_sender, notify_receiver) = unbounded::<notify::Result<Event>>();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = notify_sender.send(event);
        })
        .map_err(|error| WatcherError::Notify(error.to_string()))?;
        watcher
            .watch(config_dir, RecursiveMode::Recursive)
            .map_err(|error| WatcherError::Notify(error.to_string()))?;

        let (event_sender, event_receiver) = bounded::<ReloadEvent>(1);
        let drain_receiver = event_receiver.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let watched_dir = config_dir.to_path_buf();
        let handle = std::thread::spawn(move || {
            let mut pending = false;
            let mut deadline = Instant::now();
            loop {
                if stop_thread.load(Ordering::Relaxed) {
                    break;
                }
                match notify_receiver.recv_timeout(Duration::from_millis(25)) {
                    Ok(Ok(event)) => {
                        if event
                            .paths
                            .iter()
                            .any(|path| is_relevant_path(path, &watched_dir))
                        {
                            pending = true;
                            deadline = Instant::now() + DEBOUNCE;
                        }
                    }
                    Ok(Err(_)) => {}
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        if stop_thread.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                        continue;
                    }
                }
                if pending && Instant::now() >= deadline {
                    let _ = drain_receiver.try_recv();
                    let _ = event_sender.send(ReloadEvent::Reload);
                    pending = false;
                }
            }
        });

        Ok(Self {
            watcher,
            stop,
            handle: Some(handle),
            receiver: event_receiver,
        })
    }

    pub fn receiver(&self) -> Receiver<ReloadEvent> {
        self.receiver.clone()
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ReloadWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReloadOutcome {
    pub config: Config,
    pub pages: Pages,
    pub theme: Theme,
    pub warnings: Vec<String>,
    pub config_changed: bool,
    pub pages_changed: bool,
    pub theme_changed: bool,
    pub display_invalidate: bool,
    pub device_changed: bool,
    pub removed_current_page: Option<String>,
    pub current_page: Option<String>,
}

fn home_page_id_for(config: &Config, page_ids: &[String]) -> Option<String> {
    if let Some(id) = &config.home_page
        && page_ids.contains(id)
    {
        return Some(id.clone());
    }
    page_ids.first().cloned()
}

pub struct Reloader {
    config_dir: PathBuf,
    config: Config,
    pages: Pages,
    theme: Theme,
    current_page: Option<String>,
}

pub fn display_requires_invalidate(old: &DisplaySection, new: &DisplaySection) -> bool {
    old.rotate != new.rotate
        || old.tile != new.tile
        || old.merge_gap != new.merge_gap
        || old.max_block_px != new.max_block_px
        || old.refresh_band != new.refresh_band
        || old.band_budget != new.band_budget
        || old.bulk_px != new.bulk_px
        || old.mode != new.mode
        || old.tx_budget_bytes != new.tx_budget_bytes
        || old.slow != new.slow
}

pub fn device_changed(old: &DeviceSection, new: &DeviceSection) -> bool {
    old != new
}

impl Reloader {
    pub fn new(config_dir: PathBuf, config: Config, pages: Pages, theme: Theme) -> Self {
        Self {
            config_dir,
            config,
            pages,
            theme,
            current_page: None,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn pages(&self) -> &Pages {
        &self.pages
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn current_page(&self) -> Option<&str> {
        self.current_page.as_deref()
    }

    pub fn set_current_page(&mut self, id: Option<&str>) {
        self.current_page = id.map(str::to_string);
    }

    pub fn home_page_id(&self) -> Option<String> {
        let page_ids: Vec<String> = self
            .pages
            .pages
            .iter()
            .map(|page| page.id.clone())
            .collect();
        home_page_id_for(&self.config, &page_ids)
    }

    pub fn reload(&mut self) -> ReloadOutcome {
        let loaded_config =
            load_config_file(&self.config_dir.join("config.yaml"), Some(&self.config));
        let loaded_pages = load_pages_file(&self.config_dir.join("pages.yaml"), Some(&self.pages));
        let config_warnings = loaded_config.warnings;
        let pages_warnings = loaded_pages.warnings;
        let mut new_config = loaded_config.config;
        let new_pages = loaded_pages.pages;
        let page_ids: Vec<String> = new_pages.pages.iter().map(|page| page.id.clone()).collect();
        let home_warning = validate_home_page(&mut new_config, &page_ids);
        let mut theme_warnings = Vec::new();
        let mut new_theme = load_theme(&new_config.theme, &self.config_dir, &mut theme_warnings);
        let mut retain_previous_theme = false;
        for warning in &mut theme_warnings {
            if warning.contains("could not be loaded") && warning.ends_with("; using default") {
                if let Some(prefix) = warning.strip_suffix("; using default") {
                    *warning = format!("{prefix}; keeping previous configuration");
                }
                retain_previous_theme = true;
            }
        }
        if retain_previous_theme {
            new_theme = self.theme.clone();
        }
        let mut warnings = config_warnings;
        warnings.extend(pages_warnings);
        if let Some(warning) = home_warning {
            warnings.push(warning);
        }
        warnings.extend(theme_warnings);

        let config_changed = new_config != self.config;
        let pages_changed = new_pages != self.pages;
        let theme_changed = new_theme != self.theme;
        let display_invalidate =
            display_requires_invalidate(&self.config.display, &new_config.display);
        let device_changed =
            device_changed(&self.config.display.device, &new_config.display.device);
        let mut removed_current_page = None;
        let new_current = match &self.current_page {
            Some(page) if !page_ids.contains(page) => {
                removed_current_page = Some(page.clone());
                home_page_id_for(&new_config, &page_ids)
            }
            _ => self.current_page.clone(),
        };

        self.config = new_config;
        self.pages = new_pages;
        self.theme = new_theme;
        self.current_page = new_current.clone();
        ReloadOutcome {
            config: self.config.clone(),
            pages: self.pages.clone(),
            theme: self.theme.clone(),
            warnings,
            config_changed,
            pages_changed,
            theme_changed,
            display_invalidate,
            device_changed,
            removed_current_page,
            current_page: new_current,
        }
    }
}
