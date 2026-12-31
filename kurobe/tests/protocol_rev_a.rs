use kurobe::protocol::{
    CLEAR, DISPLAY_BITMAP, Header, PANEL_H, PANEL_ORIENTATION, PANEL_W, ProtocolError, RESET,
    RevARevision, SCREEN_OFF, SCREEN_ON, SET_BRIGHTNESS, brightness_raw, classify_hello_reply,
    command_packet, decode_header, encode_bitmap_header, encode_header, encode_orientation,
    encode_set_brightness_percent, encode_set_brightness_raw, hello_packet, validate_bitmap_region,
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

#[test]
fn bitmap_region_and_header_validation() {
    assert_eq!(validate_bitmap_region(0, 0, 320, 480).unwrap(), (319, 479));
    assert_eq!(validate_bitmap_region(10, 20, 5, 7).unwrap(), (14, 26));
    assert_eq!(validate_bitmap_region(319, 479, 1, 1).unwrap(), (319, 479));

    let error = validate_bitmap_region(0, 0, 0, 0).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::EmptyRegion {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0
        }
    );
    assert_eq!(
        error.to_string(),
        "bitmap region is empty: x0=0 y0=0 x1=0 y1=0"
    );

    let error = validate_bitmap_region(0, 0, 0, 10).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::EmptyRegion {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 9
        }
    );
    assert_eq!(
        error.to_string(),
        "bitmap region is empty: x0=0 y0=0 x1=0 y1=9"
    );

    let error = validate_bitmap_region(0, 0, 10, 0).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::EmptyRegion {
            x0: 0,
            y0: 0,
            x1: 9,
            y1: 0
        }
    );
    assert_eq!(
        error.to_string(),
        "bitmap region is empty: x0=0 y0=0 x1=9 y1=0"
    );

    let error = validate_bitmap_region(0, 0, 321, 10).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::RegionOutOfPanel {
            x: 0,
            y: 0,
            w: 321,
            h: 10
        }
    );
    assert_eq!(error.to_string(), "bitmap region out of panel: 0,0 321x10");

    let error = validate_bitmap_region(10, 470, 20, 20).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::RegionOutOfPanel {
            x: 10,
            y: 470,
            w: 20,
            h: 20
        }
    );
    assert_eq!(
        error.to_string(),
        "bitmap region out of panel: 10,470 20x20"
    );

    let header = encode_bitmap_header(1, 2, 3, 4).unwrap();
    assert_eq!(header, [0, 64, 32, 12, 4, 197]);
    assert_eq!(
        decode_header(header),
        Header {
            cmd: DISPLAY_BITMAP,
            x: 1,
            y: 2,
            ex: 3,
            ey: 4
        }
    );

    let error = encode_bitmap_header(5, 5, 4, 9).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::EmptyRegion {
            x0: 5,
            y0: 5,
            x1: 4,
            y1: 9
        }
    );
    assert_eq!(
        error.to_string(),
        "bitmap region is empty: x0=5 y0=5 x1=4 y1=9"
    );

    let error = encode_bitmap_header(5, 6, 9, 5).unwrap_err();
    assert_eq!(
        error,
        ProtocolError::EmptyRegion {
            x0: 5,
            y0: 6,
            x1: 9,
            y1: 5
        }
    );
    assert_eq!(
        error.to_string(),
        "bitmap region is empty: x0=5 y0=6 x1=9 y1=5"
    );
}

#[test]
fn classify_hello_reply_revisions() {
    assert_eq!(classify_hello_reply(&[]), RevARevision::Turing35);
    assert_eq!(classify_hello_reply(&[1; 6]), RevARevision::UsbMonitor35);
    assert_eq!(classify_hello_reply(&[2; 6]), RevARevision::UsbMonitor5);
    assert_eq!(classify_hello_reply(&[3; 6]), RevARevision::UsbMonitor7);
    assert_eq!(classify_hello_reply(&[9; 6]), RevARevision::Unknown);
    assert_eq!(classify_hello_reply(&[1, 1, 1]), RevARevision::Unknown);
}
