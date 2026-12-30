use kurobe::protocol::{DISPLAY_BITMAP, Header, ProtocolError, decode_header, encode_header};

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
