use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct DaemonLock {
    #[allow(dead_code)]
    file: File,
    path: PathBuf,
}

fn lock_error(path: &Path) -> String {
    format!(
        "another instance is already running (lock: {})",
        path.display()
    )
}

#[cfg(unix)]
fn open_lock_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| format!("cannot open lock file {}: {error}", path.display()))
}

#[cfg(windows)]
fn open_lock_file(path: &Path) -> Result<File, String> {
    use std::os::windows::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
        .map_err(|error| {
            if error.raw_os_error() == Some(32) {
                lock_error(path)
            } else {
                format!("cannot open lock file {}: {error}", path.display())
            }
        })
}

impl DaemonLock {
    pub fn acquire(state_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(state_dir).map_err(|error| {
            format!(
                "cannot create state directory {}: {error}",
                state_dir.display()
            )
        })?;
        let path = state_dir.join("daemon.lock");
        let file = open_lock_file(&path)?;
        #[cfg(unix)]
        {
            use rustix::fs::{FlockOperation, flock};

            if let Err(error) = flock(&file, FlockOperation::NonBlockingLockExclusive) {
                if error == rustix::io::Errno::WOULDBLOCK {
                    return Err(lock_error(&path));
                }
                return Err(format!("cannot lock {}: {error}", path.display()));
            }
        }
        Ok(Self { file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}
