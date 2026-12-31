use std::fs;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crossbeam_channel::unbounded;
use kurobe::runtime::channels::{ControlCommand, ControlRequest, latest_channel};
use kurobe::runtime::control::{
    ControlEndpoint, DaemonStatus, format_control_addr, format_control_response,
    parse_control_addr, parse_control_request, prefix_windows_request, resolve_control_endpoint,
    spawn_control_server, strip_windows_token,
};

#[test]
fn latest_channel_keeps_newest_and_reports_replacement() {
    let (sender, receiver) = latest_channel::<u32>();
    assert!(!sender.send(1));
    assert!(sender.send(2));
    assert_eq!(receiver.take(), Some(2));
    assert_eq!(receiver.take(), None);
    assert!(receiver.wake().try_recv().is_ok());
    assert!(receiver.wake().try_recv().is_err());
}

#[test]
fn parse_control_request_cases() {
    assert_eq!(
        parse_control_request("brightness 60"),
        Ok(ControlCommand::Brightness(60))
    );
    assert_eq!(
        parse_control_request("brightness 101"),
        Err("brightness out of range: 101 (expected 0-100)".to_string())
    );
    assert_eq!(
        parse_control_request("brightness abc"),
        Err("brightness out of range: abc (expected 0-100)".to_string())
    );
    assert_eq!(
        parse_control_request("brightness"),
        Err("invalid command".to_string())
    );
    assert_eq!(
        parse_control_request("brightness 50 extra"),
        Err("invalid command".to_string())
    );
    assert_eq!(
        parse_control_request("page gpu"),
        Ok(ControlCommand::Page("gpu".to_string()))
    );
    assert_eq!(
        parse_control_request("page next"),
        Ok(ControlCommand::Page("next".to_string()))
    );
    assert_eq!(
        parse_control_request("page"),
        Err("invalid command".to_string())
    );
    assert_eq!(parse_control_request("off"), Ok(ControlCommand::Off));
    assert_eq!(
        parse_control_request("off x"),
        Err("invalid command".to_string())
    );
    assert_eq!(
        parse_control_request("bogus"),
        Err("unknown command: bogus".to_string())
    );
    assert_eq!(
        parse_control_request(""),
        Err("invalid command".to_string())
    );
}

#[test]
fn parse_control_request_extended_commands() {
    assert_eq!(parse_control_request("on"), Ok(ControlCommand::On));
    assert_eq!(
        parse_control_request("on extra"),
        Err("invalid command".to_string())
    );
    assert_eq!(
        parse_control_request("theme nebula"),
        Ok(ControlCommand::Theme("nebula".to_string()))
    );
    assert_eq!(
        parse_control_request("theme"),
        Err("invalid command".to_string())
    );
    assert_eq!(
        parse_control_request("theme a b"),
        Err("invalid command".to_string())
    );
    assert_eq!(parse_control_request("status"), Ok(ControlCommand::Status));
    assert_eq!(
        parse_control_request("status extra"),
        Err("invalid command".to_string())
    );
    assert_eq!(
        parse_control_request("snapshot"),
        Ok(ControlCommand::Snapshot)
    );
    assert_eq!(
        parse_control_request("snapshot extra"),
        Err("invalid command".to_string())
    );
}

#[test]
fn daemon_status_json_roundtrip() {
    let status = DaemonStatus {
        page: Some("overview".to_string()),
        pages: vec!["overview".to_string(), "cpu".to_string()],
        brightness: 80,
        panel_on: true,
        theme: "nebula".to_string(),
        themes: vec![
            "default".to_string(),
            "nebula".to_string(),
            "ember".to_string(),
        ],
        display_connected: true,
        display_model: Some("turzx-rev-c 800x480".to_string()),
        display_port: Some("/dev/ttyACM0".to_string()),
    };
    let json = serde_json::to_string(&status).expect("serialize DaemonStatus");
    let decoded: DaemonStatus = serde_json::from_str(&json).expect("deserialize DaemonStatus");
    assert_eq!(decoded, status);
}

#[test]
fn format_control_response_cases() {
    assert_eq!(
        format_control_response(Ok("page gpu".to_string())),
        "OK page gpu\n"
    );
    assert_eq!(format_control_response(Ok(String::new())), "OK\n");
    assert_eq!(
        format_control_response(Err("invalid command".to_string())),
        "ERR invalid command\n"
    );
}

#[test]
fn control_addr_format_parse_roundtrip() {
    let address: SocketAddr = "127.0.0.1:54321".parse().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let text = format_control_addr(address, token);
    assert_eq!(text, "127.0.0.1:54321\n0123456789abcdef0123456789abcdef\n");
    assert_eq!(parse_control_addr(&text), Ok((address, token.to_string())));
    let invalid = "invalid control address file";
    for bad in [
        "127.0.0.1:54321\n".to_string(),
        format!("192.168.1.1:54321\n{token}\n"),
        format!("127.0.0.1:0\n{token}\n"),
        "127.0.0.1:54321\ndeadbeef\n".to_string(),
        "127.0.0.1:54321\n0123456789ABCDEF0123456789abcdef\n".to_string(),
        "127.0.0.1:54321\n0123456789abcdef0123456789abcdeg\n".to_string(),
        format!("127.0.0.1:54321\n{token}\nextra\n"),
    ] {
        assert_eq!(parse_control_addr(&bad), Err(invalid.to_string()));
    }
}

#[test]
fn windows_token_prefix_validation() {
    let token = "0123456789abcdef0123456789abcdef";
    let line = "page gpu";
    let prefixed = prefix_windows_request(token, line);
    assert_eq!(prefixed, format!("{token} page gpu"));
    assert_eq!(strip_windows_token(&prefixed, token), Ok("page gpu"));
    for bad in [
        String::new(),
        "page gpu".to_string(),
        token.to_string(),
        format!("00000000000000000000000000000000 {line}"),
        format!("{token} "),
    ] {
        assert_eq!(
            strip_windows_token(&bad, token),
            Err("invalid command".to_string())
        );
    }
}

#[cfg(unix)]
struct TestClient {
    stream: std::os::unix::net::UnixStream,
}

#[cfg(unix)]
impl TestClient {
    fn connect(endpoint: &ControlEndpoint) -> Self {
        let ControlEndpoint::UnixSocket(path) = endpoint else {
            panic!("expected unix socket endpoint");
        };
        let stream = std::os::unix::net::UnixStream::connect(path).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        Self { stream }
    }

    fn send_line(&mut self, line: &str) {
        self.stream.write_all(line.as_bytes()).unwrap();
        self.stream.write_all(b"\n").unwrap();
        self.stream.flush().unwrap();
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
        self.stream.flush().unwrap();
    }

    fn read_response(&mut self) -> String {
        let _ = self.stream.shutdown(std::net::Shutdown::Write);
        let mut text = String::new();
        self.stream.read_to_string(&mut text).unwrap();
        text
    }
}

#[cfg(windows)]
struct TestClient {
    stream: std::net::TcpStream,
    token: String,
}

#[cfg(windows)]
impl TestClient {
    fn connect(endpoint: &ControlEndpoint) -> Self {
        let ControlEndpoint::WindowsTcp { addr_file } = endpoint else {
            panic!("expected windows tcp endpoint");
        };
        let text = fs::read_to_string(addr_file).unwrap();
        let (addr, token) = parse_control_addr(&text).unwrap();
        let stream = std::net::TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        Self { stream, token }
    }

    fn send_line(&mut self, line: &str) {
        let text = prefix_windows_request(&self.token, line);
        self.stream.write_all(text.as_bytes()).unwrap();
        self.stream.write_all(b"\n").unwrap();
        self.stream.flush().unwrap();
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        let mut payload = format!("{} ", self.token).into_bytes();
        payload.extend_from_slice(bytes);
        self.stream.write_all(&payload).unwrap();
        self.stream.flush().unwrap();
    }

    fn read_response(&mut self) -> String {
        let _ = self.stream.shutdown(std::net::Shutdown::Write);
        let mut text = String::new();
        self.stream.read_to_string(&mut text).unwrap();
        text
    }
}

#[test]
fn control_server_handles_requests_and_errors() {
    let directory = tempfile::tempdir().unwrap();
    let runtime = directory.path().join("run");
    let endpoint = resolve_control_endpoint(&runtime);
    let (requests_tx, requests_rx) = unbounded::<ControlRequest>();
    let stop = Arc::new(AtomicBool::new(false));
    let server = spawn_control_server(endpoint.clone(), requests_tx, Arc::clone(&stop)).unwrap();

    let mut client = TestClient::connect(&endpoint);
    client.send_line("brightness 60");
    let request = requests_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(request.command, ControlCommand::Brightness(60));
    request.reply.send(Ok("brightness 60".to_string())).unwrap();
    assert_eq!(client.read_response(), "OK brightness 60\n");

    let mut client = TestClient::connect(&endpoint);
    client.send_line("");
    assert_eq!(client.read_response(), "ERR invalid command\n");
    assert!(requests_rx.try_recv().is_err());

    let mut client = TestClient::connect(&endpoint);
    client.send_raw(&vec![b'a'; 257]);
    assert_eq!(client.read_response(), "ERR invalid command\n");
    assert!(requests_rx.try_recv().is_err());

    server.stop();
}

#[cfg(unix)]
#[test]
fn control_socket_permissions_and_cleanup() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let runtime = directory.path().join("run");
    let endpoint = resolve_control_endpoint(&runtime);
    let ControlEndpoint::UnixSocket(socket_path) = endpoint.clone() else {
        panic!("expected unix socket endpoint");
    };
    let (requests_tx, _requests_rx) = unbounded::<ControlRequest>();
    let stop = Arc::new(AtomicBool::new(false));
    let server = spawn_control_server(endpoint, requests_tx, Arc::clone(&stop)).unwrap();
    assert_eq!(
        fs::metadata(&runtime).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&socket_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(socket_path.exists());
    server.stop();
    assert!(!socket_path.exists());
}

#[cfg(windows)]
#[test]
fn control_socket_permissions_and_cleanup() {
    let directory = tempfile::tempdir().unwrap();
    let runtime = directory.path().join("run");
    let endpoint = resolve_control_endpoint(&runtime);
    let ControlEndpoint::WindowsTcp { addr_file } = endpoint.clone() else {
        panic!("expected windows tcp endpoint");
    };
    let (requests_tx, _requests_rx) = unbounded::<ControlRequest>();
    let stop = Arc::new(AtomicBool::new(false));
    let server = spawn_control_server(endpoint, requests_tx, Arc::clone(&stop)).unwrap();
    assert!(addr_file.exists());
    let (addr, token) = parse_control_addr(&fs::read_to_string(&addr_file).unwrap()).unwrap();
    assert!(addr.ip().is_loopback());
    assert_eq!(token.len(), 32);
    server.stop();
    assert!(!addr_file.exists());
}
