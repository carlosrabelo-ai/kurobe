use kurobe::display::transport::SerialError;

#[test]
fn serial_error_display_messages() {
    assert_eq!(
        SerialError::Io("boom".to_string()).to_string(),
        "serial I/O error: boom"
    );
    assert_eq!(
        SerialError::Stalled {
            written: 3,
            total: 6
        }
        .to_string(),
        "serial write stalled after 3 of 6 bytes"
    );
}
