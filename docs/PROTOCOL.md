# Serial Display Protocol

This document describes the USB serial protocol implemented by `kurobe` for TURZX / Turing 3.5" IPS displays (Rev A, `320×480` portrait panel), including device discovery, framing, command encoding, bandwidth budgeting, and black-screen recovery.

## Device Identification and Discovery

Default USB identifiers for Rev A panels:

| Field | Default Value |
| --- | --- |
| Vendor ID (VID) | `0x1A86` |
| Product ID (PID) | `0x5722` |
| Optional Serial | `USB35INCHIPSV2` |

Both VID and PID must match before any serial number, explicit port path, or index filter is applied. A serial number alone never makes a port eligible. Descriptors with `vid == 0` or `pid == 0` are ignored.

### Linux (sysfs)

`enumerate_ports` reads only from the sysfs root (`/sys` at runtime; caller-provided root in tests):

1. Scans `<sysfs_root>/class/tty/` for entries starting with `ttyACM` or `ttyUSB`.
2. Canonicalizes `<sysfs_root>/class/tty/<name>/device` and walks upward while staying within `<sysfs_root>`.
3. In the first ancestor containing both `idVendor` and `idProduct`, parses each file as a 4-digit hexadecimal `u16`. Malformed or unreadable values exclude the entry.
4. Reads the sibling `serial` file if present, trims whitespace, and stores `None` when missing or empty.
5. Emits `PortInfo { path: /dev/<name>, vid, pid, serial }` sorted ascending by path.

### Windows (`COMx` USB Enumeration)

On Windows, `enumerate_system_ports` calls `serialport::available_ports()`. For each `SerialPortType::UsbPort(info)` entry it constructs a `UsbPortDescriptor` using `port_name` (for example `COM3`), `vid`, `pid`, and `serial_number`. Non-USB ports are ignored. Both platforms convert descriptors through the shared `ports_from_usb_descriptors` helper, which drops zero-VID/zero-PID entries and sorts ascending by path.

### Selection Rules and Refusal of Non-Matching Ports

`select_port` filters candidates in order:

1. Matches `vid == selector.vid && pid == selector.pid` (and exact `serial` when configured as non-empty), sorted by path.
2. If `display.device.port` is set and matches a filtered candidate, returns it with no warning. Otherwise refuses to open any port and warns:
   `display.device.port <port> is not a compatible display (found: <list>): not opened`
3. If no candidates remain, returns `None` without warning.
4. If `display.device.index >= candidates.len()`, refuses to open any port and warns:
   `display.device.index <index> but only <n> compatible display(s) found (<list>): not opened`
5. If multiple candidates match, selects `candidates[index]` and warns:
   `<n> compatible displays found (<list>): using #<index>; choose with display.device.serial / port / index`

## Serial Transport

`RealSerialTransport` opens the selected port (`/dev/ttyACM*`, `/dev/ttyUSB*`, or `COMx`) at:

- Baud rate: `115200`
- Frame format: `8N1` (8 data bits, no parity, 1 stop bit)
- Flow control: RTS/CTS (`FlowControl::Hardware`) for Rev A
- Control signal: DTR asserted, input buffer reset on open

Every write loops until all bytes are transmitted, retrying partial writes so no byte is skipped or duplicated. If the transport accepts `0` bytes continuously for `write_stall_timeout` (default `2000 ms`), the driver fails with `SerialError::Stalled { written, total }` and treats the link as lost. Any `SerialError::Io` fails immediately.

## 6-Byte Header Bit Layout

Every Rev A command begins with a 6-byte header packing four 10-bit unsigned coordinates (`0..=1023`) and one 8-bit command opcode:

```text
b0 = (x >> 2) as u8
b1 = (((x & 3) << 6) | (y >> 4)) as u8
b2 = (((y & 15) << 4) | (ex >> 6)) as u8
b3 = (((ex & 63) << 2) | (ey >> 8)) as u8
b4 = (ey & 255) as u8
b5 = cmd
```

Inverse decoding:

```text
x   = (b0 << 2) | (b1 >> 6)
y   = ((b1 & 0x3F) << 4) | (b2 >> 4)
ex  = ((b2 & 0x0F) << 6) | (b3 >> 2)
ey  = ((b3 & 0x03) << 8) | b4
cmd = b5
```

Any coordinate greater than `1023` is rejected with `coordinate out of range: <axis> <value> (max 1023)`.

Known vector: `Header { cmd: 197, x: 1, y: 2, ex: 3, ey: 4 }` encodes to `[0, 64, 32, 12, 4, 197]`.

## Command Table

| Command | Opcode | Packet Size | Wire Bytes / Format |
| --- | --- | --- | --- |
| `HELLO` | `69` (`0x45`) | 6 bytes | `[69, 69, 69, 69, 69, 69]` |
| `RESET` | `101` (`0x65`) | 6 bytes | `[0, 0, 0, 0, 0, 101]` |
| `CLEAR` | `102` (`0x66`) | 6 bytes | `[0, 0, 0, 0, 0, 102]` |
| `SCREEN_OFF` | `108` (`0x6C`) | 6 bytes | `[0, 0, 0, 0, 0, 108]` |
| `SCREEN_ON` | `109` (`0x6D`) | 6 bytes | `[0, 0, 0, 0, 0, 109]` |
| `SET_BRIGHTNESS` | `110` (`0x6E`) | 6 bytes | Header with inverted raw value in `x`, `y=ex=ey=0`, `cmd=110` |
| `SET_ORIENTATION` | `121` (`0x79`) | 16 bytes | 6-byte header (`cmd=121`, zero coords) + orientation byte + BE width/height + 5 zero bytes |
| `DISPLAY_BITMAP` | `197` (`0xC5`) | 6 + payload | Header with inclusive `(x, y, ex, ey)` + RGB565 LE pixel payload |

## Brightness Encoding

Brightness accepts integer percentages `0..=100` (values above `100` fail with `brightness out of range: <value> (expected 0-100)`). The Rev A firmware uses an inverted raw byte stored in the 10-bit `x` field (spanning bytes `0` and `1`):

```text
raw = round(255.0 - percent * 2.55) as u8
```

Conversion table:

| Percent | Raw Value |
| --- | --- |
| `0%` | `255` |
| `1%` | `252` |
| `50%` | `128` |
| `60%` | `102` |
| `99%` | `3` |
| `100%` | `0` |

## Orientation Packet and Init Sequence

`SET_ORIENTATION` is a 16-byte packet always written in a single contiguous `write_all` call without interleaving other bytes:

| Byte Range | Content |
| --- | --- |
| `0..6` | `encode_header(Header { cmd: 121, x: 0, y: 0, ex: 0, ey: 0 })` |
| `6` | `orientation + 100` (valid orientations: `0..=3`) |
| `7..9` | `width.to_be_bytes()` |
| `9..11` | `height.to_be_bytes()` |
| `11..16` | Five zero bytes (`0x00`) |

The panel is always initialized in portrait orientation `0` at `320×480`, producing exactly:

```text
[0, 0, 0, 0, 0, 121, 100, 1, 64, 1, 224, 0, 0, 0, 0, 0]
```

Connection sequence (`Display::connect`):

1. If `needs_flood` is set, run the zero-byte recovery flood and flush.
2. Reset input, send `HELLO` (`[69; 6]`), flush, wait `120 ms` (when delays are enabled), read up to 6 reply bytes with a `120 ms` timeout, and reset input. The reply classifies the panel revision: empty → `Turing35`, `[1; 6]` → `UsbMonitor35`, `[2; 6]` → `UsbMonitor5`, `[3; 6]` → `UsbMonitor7`, otherwise `Unknown`.
3. Send `SCREEN_ON`, flush, wait `50 ms`.
4. Send the 16-byte `SET_ORIENTATION` packet in one contiguous write, flush, wait `50 ms`.
5. Send `SET_BRIGHTNESS` for the desired percentage, flush, wait `50 ms`.
6. Mark the driver connected.

## `DISPLAY_BITMAP`

Bitmap updates transmit a 6-byte header followed immediately by raw RGB565 little-endian pixels (`[lo, hi]` per pixel, row-major):

- Coordinates `(x, y, ex, ey)` are **inclusive**, where `ex = x + w - 1` and `ey = y + h - 1`.
- Valid bounds require `w > 0`, `h > 0`, `x <= ex`, `y <= ey`, `x + w <= 320`, and `y + h <= 480`.
- Expected payload length is `w * h * 2` bytes. Any mismatch returns `bitmap payload length mismatch: expected <expected>, got <got>`.
- When delays are enabled (live daemon), the payload is written in slices of `max(w * 8, 256)` bytes (4 rows per write) to avoid saturating the USB-serial buffer.
- `send_bitmap` does not flush automatically; callers flush once after writing a batch of blocks.
- Maximum recommended block size (`display.max_block_px`) is **12,800 pixels** (`320×40` = 25,600 payload bytes + 6 header bytes). A full `320×480` frame splits into 12 blocks of `320×40`.

## Bandwidth Budget and Healing Band

The USB serial link sustains roughly **165 KB/s** (`165,000 B/s`):

- Full `320×480` RGB565 frame payload: `320 × 480 × 2 = 307,200 bytes` (~`1.86 s` wire time).
- Per-block header overhead: `6 bytes` (`12 × 6 = 72 bytes` for a full 12-block refresh).
- Wire cost of any rectangle: `6 + w × h × 2` bytes.
- Latency estimate: `pending_wire_bytes / 165_000.0` seconds.

To recover silently corrupted panel memory without redrawing the entire screen, the scheduler optionally appends one full-width **healing band** (`display.refresh_band`, default `8` rows = `320×8`, 5,126 wire bytes, 60 bands per panel cycle) when spare budget remains and total changed payload does not exceed `display.band_budget` (default `24,000` bytes).

## Black-Screen Recovery

If the previous daemon process exited abnormally (power loss, crash, or serial disconnect mid-bitmap), the Rev A controller can stay stuck expecting remaining bytes from an incomplete `DISPLAY_BITMAP` payload.

Recovery uses two mechanisms:

1. **`running.flag`** in `<state-dir>`: atomically written (temp file + rename) before the first serial write with `pid=<pid>\nstarted_at=<unix>\n`, and removed only after a clean shutdown. On startup, `was_abnormal` checks whether the flag already exists; if so, `needs_flood` is set to `true`.
2. **Zero-byte flood (`FLOOD_BYTES = 2,200,000`)**: before sending `HELLO`, `Display::flood` writes `2,200,000` zero bytes in chunks of at most `FLOOD_CHUNK = 65,536` bytes and flushes. This flushes any leftover bitmap state inside the display firmware.

Any `SerialError` while connected or initializing immediately sets `connected = false` and re-arms `needs_flood = true`, ensuring the next reconnect performs the recovery flood before re-initializing.

## Turing Rev C Support

In addition to Rev A (`320×480`), the repository includes a separate Rev C driver (`kurobe/src/protocol_rev_c.rs`, `kurobe/src/display/rev_c.rs`) for 250-byte-framed Turing Rev C panels (`480×480`, `800×480`, and `1920×480`), using 249-byte chunks separated by `0x00` and no hardware flow control. Rev A remains the default profile (`turzx-rev-a`).

Key Rev C framing and reliability rules:

- **Boundary-safe `0xCC` (`UPDATE_BITMAP`) framing**: the `[0xEF, 0x69]` terminator is appended to the raw row payload *before* inserting `0x00` packet separators at every 249-byte boundary, preventing delimiter collisions.
- **2D dirty-rectangle batching**: `diff_bgra_rects` extracts trimmed 2D dirty regions (`8×8` tiles, `16 px` merge gap) directly from the panel-sized BGRA buffer; `encode_update_rects` packs multiple regions into `0xCC` batches capped at `16,384` raw bytes.
- **Automatic full-frame promotion**: if partial `0xCC` updates would exceed `40%` of a full `0xC8` frame or `24` batches — or on page switches and hot reloads (`critical = true`) — the driver sends a clean `0xC8` full frame instead.
- **Direct RGBA8 crisp scaling**: the engine delivers the unrotated `480×320` RGBA8 `Canvas` directly to Rev C, which scales with nearest-neighbour sampling to preserve sharp bitmap text and full 24-bit colour.
- **Status synchronization and idempotent power**: `RealSerialTransport::read_timeout` restores the default `2 s` timeout after every read, `wait_for_status` avoids unconditional tail sleeps, three consecutive silent `QUERY_STATUS` checks report `DisplayError::LinkLost`, and redundant `set_brightness`/`screen_on`/`screen_off` calls are skipped on the wire.
