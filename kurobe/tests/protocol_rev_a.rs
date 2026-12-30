use kurobe::protocol::{
    CLEAR, DISPLAY_BITMAP, Header, PANEL_H, PANEL_ORIENTATION, PANEL_W, ProtocolError, RESET,
    SCREEN_OFF, SCREEN_ON, SET_BRIGHTNESS, brightness_raw, command_packet, decode_header,
    encode_header, encode_orientation, encode_set_brightness_percent, encode_set_brightness_raw,
    hello_packet,
};

#[test]
fn header_roundtrip_boundaries() {
    let values = [0u16, 1023];
    for x in values {
        for y in values {
            for ex in values {
                for ey in values {
                    let header = Header {
                        cmd: DISPLAY_BITMAP,
                        x,
                        y,
                        ex,
                        ey,
                    };
                    let encoded = encode_header(header).expect("boundary header must encode");
                    assert_eq!(decode_header(encoded), header);
                }
            }
        }
    }
}

#[test]
fn header_encoding_known_vector() {
    let header = Header {
        cmd: DISPLAY_BITMAP,
        x: 1,
        y: 2,
        ex: 3,
        ey: 4,
    };
    assert_eq!(encode_header(header).unwrap(), [0, 64, 32, 12, 4, 197]);
}

#[test]
fn encode_rejects_coordinates_above_1023() {
    let base = Header {
        cmd: DISPLAY_BITMAP,
        x: 0,
        y: 0,
        ex: 0,
        ey: 0,
    };
    let cases = [
        ("x", Header { x: 1024, ..base }),
        ("y", Header { y: 1024, ..base }),
        ("ex", Header { ex: 1024, ..base }),
        ("ey", Header { ey: 1024, ..base }),
    ];
    for (axis, header) in cases {
        let error = encode_header(header).unwrap_err();
        assert_eq!(
            error,
            ProtocolError::CoordinateOutOfRange { axis, value: 1024 }
        );
        assert_eq!(
            error.to_string(),
            format!("coordinate out of range: {axis} 1024 (max 1023)")
        );
    }
}

#[test]
fn control_command_wire_bytes() {
    assert_eq!(hello_packet(), [69, 69, 69, 69, 69, 69]);
    assert_eq!(command_packet(SCREEN_ON), [0, 0, 0, 0, 0, 109]);
    assert_eq!(command_packet(SCREEN_OFF), [0, 0, 0, 0, 0, 108]);
    assert_eq!(command_packet(CLEAR), [0, 0, 0, 0, 0, 102]);
    assert_eq!(command_packet(RESET), [0, 0, 0, 0, 0, 101]);
}

#[test]
fn brightness_percent_conversion_table() {
    for (percent, raw) in [(0, 255), (1, 252), (50, 128), (60, 102), (99, 3), (100, 0)] {
        assert_eq!(brightness_raw(percent).unwrap(), raw);
    }
    let error = brightness_raw(101).unwrap_err();
    assert_eq!(error, ProtocolError::BrightnessOutOfRange(101));
    assert_eq!(
        error.to_string(),
        "brightness out of range: 101 (expected 0-100)"
    );

    let brightness_60 = Header {
        cmd: 110,
        x: 102,
        y: 0,
        ex: 0,
        ey: 0,
    };
    assert_eq!(
        decode_header(encode_set_brightness_percent(60).unwrap()),
        brightness_60
    );
    assert_eq!(
        decode_header(encode_set_brightness_raw(102)),
        Header {
            cmd: SET_BRIGHTNESS,
            x: 102,
            y: 0,
            ex: 0,
            ey: 0,
        }
    );
    assert_eq!(
        encode_set_brightness_percent(101).unwrap_err().to_string(),
        "brightness out of range: 101 (expected 0-100)"
    );
}

#[test]
fn orientation_packet_known_bytes() {
    assert_eq!(
        encode_orientation(PANEL_ORIENTATION, PANEL_W, PANEL_H).unwrap(),
        [0, 0, 0, 0, 0, 121, 100, 1, 64, 1, 224, 0, 0, 0, 0, 0]
    );

    let error = encode_orientation(4, 320, 480).unwrap_err();
    assert_eq!(error, ProtocolError::OrientationOutOfRange(4));
    assert_eq!(
        error.to_string(),
        "orientation out of range: 4 (expected 0-3)"
    );

    let error = encode_orientation(0, 0, 480).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::DimensionOutOfRange {
            axis: "width",
            value: 0
        }
    );
    assert_eq!(
        error.to_string(),
        "dimension out of range: width 0 (expected 1-65535)"
    );

    let error = encode_orientation(0, 320, 0).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::DimensionOutOfRange {
            axis: "height",
            value: 0
        }
    );
    assert_eq!(
        error.to_string(),
        "dimension out of range: height 0 (expected 1-65535)"
    );
}
