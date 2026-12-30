use std::net::SocketAddr;

use kurobe::runtime::channels::{ControlCommand, latest_channel};
use kurobe::runtime::control::{
    format_control_addr, format_control_response, parse_control_addr, parse_control_request,
    prefix_windows_request, strip_windows_token,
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
