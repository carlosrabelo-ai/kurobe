use std::fmt::{self, Formatter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded, unbounded};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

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
