use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::panel::PanelClient;

pub fn daemon_exe_name() -> &'static str {
    if cfg!(windows) {
        "kurobe.exe"
    } else {
        "kurobe"
    }
}

pub fn locate_daemon_binary(current_exe: Option<&Path>) -> PathBuf {
    let exe_name = daemon_exe_name();
    if let Some(current) = current_exe
        && let Some(dir) = current.parent()
    {
        let sibling = dir.join(exe_name);
        if sibling.is_file() {
            return sibling;
        }
    }
    let release_candidate = PathBuf::from("target").join("release").join(exe_name);
    if release_candidate.is_file() {
        return release_candidate;
    }
    PathBuf::from(exe_name)
}

pub struct DaemonSupervisor {
    config_dir: PathBuf,
    state_dir: PathBuf,
    runtime_dir: PathBuf,
    child: Option<Child>,
    daemon_bin: PathBuf,
}

impl DaemonSupervisor {
    pub fn new(config_dir: PathBuf, state_dir: PathBuf, runtime_dir: PathBuf) -> Self {
        let current = std::env::current_exe().ok();
        let daemon_bin = locate_daemon_binary(current.as_deref());
        Self {
            config_dir,
            state_dir,
            runtime_dir,
            child: None,
            daemon_bin,
        }
    }

    pub fn with_binary(mut self, daemon_bin: PathBuf) -> Self {
        self.daemon_bin = daemon_bin;
        self
    }

    pub fn is_managed(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => return true,
                Ok(Some(_)) | Err(_) => {
                    self.child = None;
                }
            }
        }
        false
    }

    pub fn start(&mut self, client: &PanelClient) -> Result<(), String> {
        if client.fetch_status().is_ok() {
            return Ok(());
        }
        if self.is_managed() {
            return Ok(());
        }
        let child = Command::new(&self.daemon_bin)
            .arg("--config-dir")
            .arg(&self.config_dir)
            .arg("--state-dir")
            .arg(&self.state_dir)
            .arg("--runtime-dir")
            .arg(&self.runtime_dir)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("failed to start {}: {error}", self.daemon_bin.display()))?;
        self.child = Some(child);

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if client.fetch_status().is_ok() {
                return Ok(());
            }
            if !self.is_managed() {
                return Err("kurobe daemon exited immediately after launch".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        if let Some(mut child) = self.child.take() {
            #[cfg(unix)]
            {
                let pid = child.id().to_string();
                let _ = Command::new("kill").args(["-TERM", &pid]).status();
            }
            #[cfg(not(unix))]
            {
                let _ = child.kill();
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = child.try_wait() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }

        // External daemon: attempt clean SIGTERM on Unix via running.flag PID.
        #[cfg(unix)]
        {
            let flag = self.state_dir.join("running.flag");
            if let Ok(text) = std::fs::read_to_string(&flag)
                && let Some(pid_line) = text.lines().find_map(|line| line.strip_prefix("pid="))
                && pid_line.trim().bytes().all(|b| b.is_ascii_digit())
                && !pid_line.trim().is_empty()
            {
                let status = Command::new("kill")
                    .args(["-TERM", pid_line.trim()])
                    .status()
                    .map_err(|error| format!("failed to stop external daemon: {error}"))?;
                if status.success() {
                    return Ok(());
                }
            }
        }
        Err("no managed daemon process found".to_string())
    }

    pub fn stop_if_managed(&mut self) {
        if self.is_managed() {
            let _ = self.stop();
        }
    }
}
