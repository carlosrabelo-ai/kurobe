use std::fs;
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use serde::{Deserialize, Serialize};

use crate::runtime::channels::{ControlCommand, ControlRequest};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub page: Option<String>,
    pub pages: Vec<String>,
    pub brightness: u8,
    pub panel_on: bool,
    pub theme: String,
    pub themes: Vec<String>,
    pub display_connected: bool,
    pub display_model: Option<String>,
    pub display_port: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEndpoint {
    UnixSocket(PathBuf),
    WindowsTcp { addr_file: PathBuf },
}

pub fn resolve_control_endpoint(runtime_dir: &std::path::Path) -> ControlEndpoint {
    #[cfg(target_os = "windows")]
    {
        ControlEndpoint::WindowsTcp {
            addr_file: runtime_dir.join("control.addr"),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        ControlEndpoint::UnixSocket(runtime_dir.join("control.sock"))
    }
}

pub fn format_control_addr(addr: SocketAddr, token: &str) -> String {
    format!("{addr}\n{token}\n")
}

pub fn parse_control_addr(text: &str) -> Result<(SocketAddr, String), String> {
    let error = || "invalid control address file".to_string();
    let trimmed = text.trim_end_matches(['\r', '\n']);
    let lines: Vec<&str> = trimmed
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    if lines.len() != 2 || lines[0].is_empty() || lines[1].is_empty() {
        return Err(error());
    }
    let addr: SocketAddr = lines[0].parse().map_err(|_| error())?;
    if !addr.ip().is_loopback() || addr.port() == 0 {
        return Err(error());
    }
    let token = lines[1];
    if token.len() != 32
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(error());
    }
    Ok((addr, token.to_string()))
}

pub fn prefix_windows_request(token: &str, line: &str) -> String {
    format!("{token} {line}")
}

pub fn strip_windows_token<'a>(line: &'a str, token: &str) -> Result<&'a str, String> {
    let Some((prefix, remainder)) = line.split_once(' ') else {
        return Err("invalid command".to_string());
    };
    if prefix == token && !remainder.is_empty() {
        Ok(remainder)
    } else {
        Err("invalid command".to_string())
    }
}

pub fn parse_control_request(line: &str) -> Result<ControlCommand, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("invalid command".to_string());
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    match tokens[0] {
        "brightness" => {
            if tokens.len() != 2 {
                return Err("invalid command".to_string());
            }
            let raw = tokens[1];
            match raw.parse::<u32>() {
                Ok(value) if value <= 100 => Ok(ControlCommand::Brightness(value as u8)),
                _ => Err(format!("brightness out of range: {raw} (expected 0-100)")),
            }
        }
        "page" => {
            if tokens.len() != 2 {
                return Err("invalid command".to_string());
            }
            Ok(ControlCommand::Page(tokens[1].to_string()))
        }
        "off" => {
            if tokens.len() != 1 {
                return Err("invalid command".to_string());
            }
            Ok(ControlCommand::Off)
        }
        "on" => {
            if tokens.len() != 1 {
                return Err("invalid command".to_string());
            }
            Ok(ControlCommand::On)
        }
        "theme" => {
            if tokens.len() != 2 {
                return Err("invalid command".to_string());
            }
            Ok(ControlCommand::Theme(tokens[1].to_string()))
        }
        "status" => {
            if tokens.len() != 1 {
                return Err("invalid command".to_string());
            }
            Ok(ControlCommand::Status)
        }
        "snapshot" => {
            if tokens.len() != 1 {
                return Err("invalid command".to_string());
            }
            Ok(ControlCommand::Snapshot)
        }
        other => Err(format!("unknown command: {other}")),
    }
}

pub fn format_control_response(result: Result<String, String>) -> String {
    match result {
        Ok(detail) if detail.is_empty() => "OK\n".to_string(),
        Ok(detail) => format!("OK {detail}\n"),
        Err(message) => format!("ERR {message}\n"),
    }
}

pub struct ControlServer {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    endpoint_path: PathBuf,
}

impl ControlServer {
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.endpoint_path);
    }
}

pub fn spawn_control_server(
    endpoint: ControlEndpoint,
    requests: Sender<ControlRequest>,
    stop: Arc<AtomicBool>,
) -> io::Result<ControlServer> {
    match endpoint {
        #[cfg(unix)]
        ControlEndpoint::UnixSocket(path) => spawn_unix(path, requests, stop),
        #[cfg(not(unix))]
        ControlEndpoint::UnixSocket(_) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unix socket control endpoint is not supported on this platform",
        )),
        ControlEndpoint::WindowsTcp { addr_file } => spawn_windows(addr_file, requests, stop),
    }
}

fn read_line_limited<R: Read>(reader: &mut R, max_bytes: usize) -> Option<Vec<u8>> {
    let mut buffer = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        match reader.read(&mut byte) {
            Ok(0) => return None,
            Ok(_) => {
                if byte[0] == b'\n' {
                    return Some(buffer);
                }
                if buffer.len() >= max_bytes {
                    return None;
                }
                buffer.push(byte[0]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
}

fn write_response<W: Write>(writer: &mut W, result: Result<String, String>) {
    let _ = writer.write_all(format_control_response(result).as_bytes());
    let _ = writer.flush();
}

fn handle_line<W: Write>(writer: &mut W, line: &str, requests: &Sender<ControlRequest>) {
    let command = match parse_control_request(line) {
        Ok(command) => command,
        Err(message) => {
            write_response(writer, Err(message));
            return;
        }
    };
    let (reply, reply_receiver) = bounded(1);
    if requests.send(ControlRequest { command, reply }).is_err() {
        write_response(writer, Err("daemon busy".to_string()));
        return;
    }
    match reply_receiver.recv_timeout(Duration::from_secs(1)) {
        Ok(result) => write_response(writer, result),
        Err(_) => write_response(writer, Err("daemon busy".to_string())),
    }
}

#[cfg(unix)]
fn spawn_unix(
    path: PathBuf,
    requests: Sender<ControlRequest>,
    stop: Arc<AtomicBool>,
) -> io::Result<ControlServer> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let runtime_dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&runtime_dir)?;
    fs::set_permissions(&runtime_dir, fs::Permissions::from_mode(0o700))?;
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let stop_thread = Arc::clone(&stop);
    let handle = thread::spawn(move || {
        loop {
            if stop_thread.load(Ordering::Relaxed) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    handle_unix_connection(stream, &requests);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
    });
    Ok(ControlServer {
        stop,
        handle: Some(handle),
        endpoint_path: path,
    })
}

#[cfg(unix)]
fn handle_unix_connection(
    mut stream: std::os::unix::net::UnixStream,
    requests: &Sender<ControlRequest>,
) {
    let Some(bytes) = read_line_limited(&mut stream, 256) else {
        write_response(&mut stream, Err("invalid command".to_string()));
        return;
    };
    let Ok(line) = String::from_utf8(bytes) else {
        write_response(&mut stream, Err("invalid command".to_string()));
        return;
    };
    let line = line.strip_suffix('\r').unwrap_or(&line);
    handle_line(&mut stream, line, requests);
}

fn generate_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("failed to generate control token: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn spawn_windows(
    addr_file: PathBuf,
    requests: Sender<ControlRequest>,
    stop: Arc<AtomicBool>,
) -> io::Result<ControlServer> {
    use std::net::TcpListener;

    let runtime_dir = addr_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&runtime_dir)?;
    match fs::remove_file(&addr_file) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let token = generate_token().map_err(io::Error::other)?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let local_addr = listener.local_addr()?;
    let mut temporary = addr_file.as_os_str().to_os_string();
    temporary.push(".tmp");
    let temporary_path = PathBuf::from(temporary);
    fs::write(&temporary_path, format_control_addr(local_addr, &token))?;
    fs::rename(&temporary_path, &addr_file)?;
    listener.set_nonblocking(true)?;
    let stop_thread = Arc::clone(&stop);
    let handle = thread::spawn(move || {
        loop {
            if stop_thread.load(Ordering::Relaxed) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    handle_windows_connection(stream, &token, &requests);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
    });
    Ok(ControlServer {
        stop,
        handle: Some(handle),
        endpoint_path: addr_file,
    })
}

fn handle_windows_connection(
    mut stream: std::net::TcpStream,
    token: &str,
    requests: &Sender<ControlRequest>,
) {
    let Some(bytes) = read_line_limited(&mut stream, 512) else {
        write_response(&mut stream, Err("invalid command".to_string()));
        return;
    };
    let Ok(raw_line) = String::from_utf8(bytes) else {
        write_response(&mut stream, Err("invalid command".to_string()));
        return;
    };
    let Ok(line) = strip_windows_token(&raw_line, token) else {
        write_response(&mut stream, Err("invalid command".to_string()));
        return;
    };
    if line.len() > 256 {
        write_response(&mut stream, Err("invalid command".to_string()));
        return;
    }
    let line = line.strip_suffix('\r').unwrap_or(line);
    handle_line(&mut stream, line, requests);
}
