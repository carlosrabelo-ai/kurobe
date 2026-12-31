use std::path::PathBuf;

use clap::Parser;
use kurobe::cli::{default_config_dir, default_runtime_dir, default_state_dir};
use kurobe::panel::app::{PanelOptions, run_panel};

#[derive(Parser, Debug)]
#[command(
    name = "kurobe-panel",
    version,
    about = "Fixed-size control panel and system tray icon for kurobe"
)]
struct PanelCli {
    /// Configuration directory
    #[arg(long)]
    config_dir: Option<PathBuf>,
    /// State directory
    #[arg(long)]
    state_dir: Option<PathBuf>,
    /// Runtime directory (control endpoint)
    #[arg(long)]
    runtime_dir: Option<PathBuf>,
    /// Start hidden in the system tray
    #[arg(long)]
    minimized: bool,
    /// Do not automatically start the kurobe daemon
    #[arg(long)]
    no_autostart: bool,
}

fn main() {
    let cli = PanelCli::parse();
    let options = PanelOptions {
        config_dir: cli.config_dir.unwrap_or_else(default_config_dir),
        state_dir: cli.state_dir.unwrap_or_else(default_state_dir),
        runtime_dir: cli.runtime_dir.unwrap_or_else(default_runtime_dir),
        start_minimized: cli.minimized,
        autostart_daemon: !cli.no_autostart,
    };

    if let Err(error) = run_panel(options) {
        eprintln!("kurobe-panel: {error}");
        std::process::exit(1);
    }
}
