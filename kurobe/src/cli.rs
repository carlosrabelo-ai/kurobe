use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clap::{Args, Parser, Subcommand};

use crate::config::load::load_config_file;
use crate::config::model::Config;
use crate::config::pages::load_pages_file;
use crate::demo::{DemoOptions, run_demo, validate_demo_interval, validate_demo_rotate};
use crate::gfx::canvas::GfxError;
use crate::gfx::png::write_png;
use crate::gfx::rotate::Rotation;
use crate::render::alert::AlertTinter;
use crate::render::pages::{ImageCache, render_page};
use crate::render::theme::load_theme;
use crate::runtime::away::install_shutdown_handler;
use crate::runtime::control::{
    ControlEndpoint, parse_control_addr, prefix_windows_request, resolve_control_endpoint,
};
use crate::runtime::run_daemon;
use crate::sensors::Snapshot;
use crate::sensors::mock::mock_snapshot;

const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
const CONTROL_MAX_RESPONSE_BYTES: usize = 4096;

#[derive(Parser, Debug)]
#[command(
    name = "kurobe",
    version,
    about = "System monitor daemon for TURZX / Turing 3.5-inch USB displays"
)]
#[command(arg_required_else_help = true)]
pub struct Cli {
    /// Configuration directory
    #[arg(long, global = true)]
    pub config_dir: Option<PathBuf>,
    /// State directory
    #[arg(long, global = true)]
    pub state_dir: Option<PathBuf>,
    /// Runtime directory (control endpoint)
    #[arg(long, global = true)]
    pub runtime_dir: Option<PathBuf>,
    /// Print info/debug messages to stderr
    #[arg(short, long, global = true)]
    pub verbose: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Run the display daemon
    Run,
    /// Render pages to PNG without a display
    Preview(PreviewArgs),
    /// Render a synthetic-data loop to PNG files
    Demo(DemoArgs),
    /// Set panel brightness (0-100)
    Brightness(BrightnessArgs),
    /// Select a page (name|next|prev)
    Page(PageArgs),
    /// Turn the panel off
    Off,
    /// Turn the panel on
    On,
    /// Switch active theme preset
    Theme(ThemeArgs),
    /// Print daemon status as JSON
    Status,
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

#[derive(Args, Debug)]
pub struct DemoArgs {
    #[arg(long, default_value = "target/demo")]
    pub out: PathBuf,
    #[arg(long, default_value_t = 0)]
    pub frames: u64,
    #[arg(long, default_value_t = 500)]
    pub interval_ms: u64,
    #[arg(long)]
    pub rotate: Option<u16>,
    #[arg(long)]
    pub theme: Option<String>,
}

#[derive(Args, Debug)]
pub struct BrightnessArgs {
    #[arg(allow_hyphen_values = true)]
    pub percent: String,
}

#[derive(Args, Debug)]
pub struct PageArgs {
    pub name: String,
}

#[derive(Args, Debug)]
pub struct ThemeArgs {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlClientError {
    NotRunning(PathBuf),
    Io(String),
    Server(String),
    InvalidResponse(String),
}

fn read_control_response<R: Read>(reader: &mut R) -> Result<String, ControlClientError> {
    let mut buffer = Vec::new();
    let mut saw_newline = false;
    loop {
        let mut byte = [0u8; 1];
        match reader.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    saw_newline = true;
                    break;
                }
                if buffer.len() >= CONTROL_MAX_RESPONSE_BYTES {
                    let raw = String::from_utf8_lossy(&buffer).into_owned();
                    return Err(ControlClientError::InvalidResponse(raw));
                }
                buffer.push(byte[0]);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(ControlClientError::Io(error.to_string())),
        }
    }
    if !saw_newline {
        let raw = String::from_utf8_lossy(&buffer).into_owned();
        return Err(ControlClientError::InvalidResponse(raw));
    }
    let text = String::from_utf8(buffer)
        .map_err(|_| ControlClientError::InvalidResponse(String::new()))?;
    let trimmed = text.trim_end_matches(['\r', '\n']);
    if trimmed == "OK" {
        Ok(String::new())
    } else if let Some(detail) = trimmed.strip_prefix("OK ") {
        Ok(detail.to_string())
    } else if let Some(message) = trimmed.strip_prefix("ERR ") {
        Err(ControlClientError::Server(message.to_string()))
    } else {
        Err(ControlClientError::InvalidResponse(trimmed.to_string()))
    }
}

pub fn send_control(
    endpoint: &ControlEndpoint,
    request_line: &str,
) -> Result<String, ControlClientError> {
    match endpoint {
        #[cfg(unix)]
        ControlEndpoint::UnixSocket(path) => {
            use std::os::unix::net::UnixStream;

            let mut stream = UnixStream::connect(path)
                .map_err(|_| ControlClientError::NotRunning(path.clone()))?;
            let _ = stream.set_read_timeout(Some(CONTROL_TIMEOUT));
            let _ = stream.set_write_timeout(Some(CONTROL_TIMEOUT));
            stream
                .write_all(request_line.as_bytes())
                .map_err(|error| ControlClientError::Io(error.to_string()))?;
            stream
                .write_all(b"\n")
                .map_err(|error| ControlClientError::Io(error.to_string()))?;
            stream
                .flush()
                .map_err(|error| ControlClientError::Io(error.to_string()))?;
            read_control_response(&mut stream)
        }
        #[cfg(not(unix))]
        ControlEndpoint::UnixSocket(_) => Err(ControlClientError::Io(
            "unix socket control endpoint is not supported on this platform".to_string(),
        )),
        ControlEndpoint::WindowsTcp { addr_file } => {
            let text = fs::read_to_string(addr_file)
                .map_err(|_| ControlClientError::NotRunning(addr_file.clone()))?;
            let (addr, token) =
                parse_control_addr(&text).map_err(ControlClientError::InvalidResponse)?;
            let mut stream = TcpStream::connect(addr)
                .map_err(|_| ControlClientError::NotRunning(addr_file.clone()))?;
            let _ = stream.set_read_timeout(Some(CONTROL_TIMEOUT));
            let _ = stream.set_write_timeout(Some(CONTROL_TIMEOUT));
            let prefixed = prefix_windows_request(&token, request_line);
            stream
                .write_all(prefixed.as_bytes())
                .map_err(|error| ControlClientError::Io(error.to_string()))?;
            stream
                .write_all(b"\n")
                .map_err(|error| ControlClientError::Io(error.to_string()))?;
            stream
                .flush()
                .map_err(|error| ControlClientError::Io(error.to_string()))?;
            read_control_response(&mut stream)
        }
    }
}

fn dispatch_control(cli: &Cli, request_line: &str) -> i32 {
    let endpoint = resolve_control_endpoint(&resolve_runtime_dir(cli));
    match send_control(&endpoint, request_line) {
        Ok(detail) => {
            if !detail.is_empty() {
                println!("{detail}");
            }
            0
        }
        Err(ControlClientError::NotRunning(path)) => {
            eprintln!("kurobe: daemon not running (socket: {})", path.display());
            1
        }
        Err(ControlClientError::Io(message)) => {
            eprintln!("kurobe: control error: {message}");
            1
        }
        Err(ControlClientError::Server(message)) => {
            eprintln!("kurobe: {message}");
            1
        }
        Err(ControlClientError::InvalidResponse(message)) => {
            eprintln!("kurobe: invalid response from daemon: {message}");
            1
        }
    }
}

pub fn default_config_dir() -> PathBuf {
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

pub fn default_state_dir() -> PathBuf {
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

pub fn default_runtime_dir() -> PathBuf {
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

fn resolve_config_dir(cli: &Cli) -> PathBuf {
    cli.config_dir.clone().unwrap_or_else(default_config_dir)
}

fn resolve_state_dir(cli: &Cli) -> PathBuf {
    cli.state_dir.clone().unwrap_or_else(default_state_dir)
}

fn resolve_runtime_dir(cli: &Cli) -> PathBuf {
    cli.runtime_dir.clone().unwrap_or_else(default_runtime_dir)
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
        Command::Run => run_daemon(
            resolve_config_dir(cli),
            resolve_state_dir(cli),
            resolve_runtime_dir(cli),
            cli.verbose,
        ),
        Command::Preview(args) => run_preview(cli, args),
        Command::Demo(args) => run_demo_cli(cli, args),
        Command::Brightness(args) => {
            let value = &args.percent;
            let parsed = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
                value.parse::<u32>().ok().filter(|&n| n <= 100)
            } else {
                None
            };
            let Some(level) = parsed else {
                eprintln!("kurobe: invalid brightness: {value} (expected 0-100)");
                return 2;
            };
            dispatch_control(cli, &format!("brightness {level}"))
        }
        Command::Page(args) => {
            if args.name.trim().is_empty() {
                eprintln!("kurobe: page name must not be empty");
                return 2;
            }
            dispatch_control(cli, &format!("page {}", args.name))
        }
        Command::Off => dispatch_control(cli, "off"),
        Command::On => dispatch_control(cli, "on"),
        Command::Theme(args) => {
            if args.name.trim().is_empty() {
                eprintln!("kurobe: theme name must not be empty");
                return 2;
            }
            dispatch_control(cli, &format!("theme {}", args.name))
        }
        Command::Status => dispatch_control(cli, "status"),
    }
}

fn run_demo_cli(cli: &Cli, args: &DemoArgs) -> i32 {
    if let Err(message) = validate_demo_interval(args.interval_ms) {
        eprintln!("kurobe: {message}");
        return 2;
    }
    if let Some(degrees) = args.rotate
        && let Err(message) = validate_demo_rotate(degrees)
    {
        eprintln!("kurobe: {message}");
        return 2;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stop_signal = Arc::clone(&stop);
    if let Err(error) = install_shutdown_handler(move |_| {
        stop_signal.store(true, Ordering::Relaxed);
    }) {
        eprintln!("kurobe: {error}");
        return 1;
    }
    let options = DemoOptions {
        config_dir: resolve_config_dir(cli),
        out_dir: args.out.clone(),
        frames: args.frames,
        interval_ms: args.interval_ms,
        rotate: args.rotate,
        theme: args.theme.clone(),
    };
    let result = run_demo(
        &options,
        &|| stop.load(Ordering::Relaxed),
        &mut |warning| eprintln!("kurobe: {warning}"),
        &mut |frame| {
            println!(
                "frame {} page={} file={}",
                frame.number,
                frame.page_id,
                frame.path.display()
            );
        },
    );
    match result {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("kurobe: {message}");
            1
        }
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
