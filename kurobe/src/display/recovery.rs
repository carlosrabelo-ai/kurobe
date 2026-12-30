use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const RUNNING_FLAG_FILE: &str = "running.flag";

pub fn running_flag_path(state_dir: &Path) -> PathBuf {
    state_dir.join(RUNNING_FLAG_FILE)
}

pub fn mark_running(flag_path: &Path, pid: u32, started_at_unix: u64) -> io::Result<()> {
    if let Some(parent) = flag_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut temporary = OsString::from(flag_path.as_os_str());
    temporary.push(".tmp");
    let temporary_path = PathBuf::from(temporary);
    fs::write(
        &temporary_path,
        format!("pid={pid}\nstarted_at={started_at_unix}\n"),
    )?;
    fs::rename(&temporary_path, flag_path)?;
    Ok(())
}

pub fn clear_running(flag_path: &Path) -> io::Result<()> {
    match fs::remove_file(flag_path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn was_abnormal(flag_path: &Path) -> bool {
    flag_path.exists()
}
