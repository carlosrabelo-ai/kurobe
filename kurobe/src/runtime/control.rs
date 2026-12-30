use std::net::SocketAddr;
use std::path::PathBuf;

use crate::runtime::channels::ControlCommand;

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
