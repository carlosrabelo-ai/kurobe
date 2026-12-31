use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};

use crate::config::load::load_config_file;
use crate::config::model::Config;
use crate::config::pages::load_pages_file;
use crate::gfx::canvas::GfxError;
use crate::gfx::png::write_png;
use crate::gfx::rotate::Rotation;
use crate::render::alert::AlertTinter;
use crate::render::pages::{ImageCache, render_page};
use crate::render::theme::load_theme;
use crate::runtime::run_daemon;
use crate::sensors::Snapshot;
use crate::sensors::mock::mock_snapshot;

#[derive(Parser, Debug)]
#[command(
    name = "kurobe",
    version,
    about = "System monitor daemon for TURZX / Turing 3.5-inch USB displays"
)]
#[command(arg_required_else_help = true)]
pub struct Cli {
    #[arg(long, global = true)]
    pub config_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub state_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub runtime_dir: Option<PathBuf>,
    #[arg(short, long, global = true)]
    pub verbose: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    Preview(PreviewArgs),
    Run,
}

#[derive(Args, Debug)]
pub struct PreviewArgs {
    #[arg(long)]
    pub mock: bool,
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[arg(long)]
    pub theme: Option<String>,
    #[arg(long)]
    pub rotate: Option<u16>,
}

fn resolve_config_dir(cli: &Cli) -> PathBuf {
    if let Some(dir) = &cli.config_dir {
        return dir.clone();
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("kurobe");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".config").join("kurobe");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("kurobe");
        }
    }
    PathBuf::from("kurobe")
}

fn resolve_state_dir(cli: &Cli) -> PathBuf {
    if let Some(dir) = &cli.state_dir {
        return dir.clone();
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("kurobe");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("kurobe");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("kurobe");
        }
    }
    PathBuf::from("kurobe-state")
}

fn resolve_runtime_dir(cli: &Cli) -> PathBuf {
    if let Some(dir) = &cli.runtime_dir {
        return dir.clone();
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("kurobe");
        }
        let uid = rustix::process::getuid().as_raw();
        return PathBuf::from(format!("/tmp/kurobe-{uid}"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("kurobe").join("run");
        }
    }
    #[allow(unreachable_code)]
    PathBuf::from("kurobe-run")
}

fn preview_snapshot(config: &Config, mock: bool) -> Snapshot {
    if mock {
        return mock_snapshot(0);
    }
    #[cfg(target_os = "linux")]
    {
        let poll = crate::sensors::linux::PollConfig {
            fast_s: config.sensors.fast_s,
            storage_s: config.sensors.storage_s,
            procs_s: config.sensors.procs_s,
            network_interface: config.network.interface.clone(),
        };
        let mut collector = crate::sensors::linux::LinuxCollector::new(
            PathBuf::from("/proc"),
            PathBuf::from("/sys"),
            poll,
        );
        collector.collect(0)
    }
    #[cfg(target_os = "windows")]
    {
        let poll = crate::sensors::linux::PollConfig {
            fast_s: config.sensors.fast_s,
            storage_s: config.sensors.storage_s,
            procs_s: config.sensors.procs_s,
            network_interface: config.network.interface.clone(),
        };
        let mut collector = crate::sensors::windows::WindowsCollector::new(poll);
        collector.collect(0)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = config;
        Snapshot::default()
    }
}

fn write_png_error(path: &Path, cause: &str) {
    eprintln!("kurobe: failed to write png {}: {cause}", path.display());
}

pub fn run(cli: &Cli) -> i32 {
    match &cli.command {
        Command::Preview(args) => run_preview(cli, args),
        Command::Run => run_daemon(
            resolve_config_dir(cli),
            resolve_state_dir(cli),
            resolve_runtime_dir(cli),
            cli.verbose,
        ),
    }
}

fn run_preview(cli: &Cli, args: &PreviewArgs) -> i32 {
    let config_dir = resolve_config_dir(cli);
    let loaded_config = load_config_file(&config_dir.join("config.yaml"), None);
    let loaded_pages = load_pages_file(&config_dir.join("pages.yaml"), None);
    let mut config = loaded_config.config;
    let mut warnings = loaded_config.warnings;
    warnings.extend(loaded_pages.warnings);

    if let Some(theme) = &args.theme {
        config.theme.preset = theme.clone();
    }
    let rotation = match args.rotate {
        Some(degrees) => match Rotation::from_degrees(degrees) {
            Ok(rotation) => rotation,
            Err(_) => {
                eprintln!("kurobe: invalid rotation: {degrees} (expected 0, 90, 180, or 270)");
                return 2;
            }
        },
        None => Rotation::from_degrees(config.display.rotate).unwrap_or(Rotation::Deg0),
    };

    let theme = load_theme(&config.theme, &config_dir, &mut warnings);
    let snapshot = preview_snapshot(&config, args.mock);
    let tint = AlertTinter::new().update(&snapshot, &config.alerts.tint, 10.0);
    let out_dir = args
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("target/preview"));
    let mut images = ImageCache::new();
    for page in &loaded_pages.pages.pages {
        let canvas = render_page(page, &snapshot, &theme, &config.layout, &tint, &mut images);
        let rotated = rotation.apply(&canvas);
        let path = out_dir.join(format!("{}.png", page.id));
        if let Err(error) = fs::create_dir_all(&out_dir) {
            write_png_error(&path, &error.to_string());
            return 1;
        }
        if let Err(error) = write_png(&path, &rotated) {
            let cause = match error {
                GfxError::PngWrite { cause, .. } => cause,
                other => other.to_string(),
            };
            write_png_error(&path, &cause);
            return 1;
        }
        println!("{}", path.display());
    }
    warnings.extend(images.take_warnings());
    for warning in warnings {
        eprintln!("kurobe: {warning}");
    }
    0
}
