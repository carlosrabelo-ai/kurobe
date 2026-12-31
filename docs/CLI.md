# CLI, Control Channel, and Service Usage

This guide documents all `kurobe` CLI options and subcommands, exit codes, the local control protocol on Linux and Windows, offline PNG output naming, Linux `systemd` user-service setup, and direct Windows usage.

## Global Options

Global options are accepted before or after any subcommand:

| Option | Description |
| --- | --- |
| `--config-dir <DIR>` | Override configuration directory (see [CONFIGURATION.md](CONFIGURATION.md)) |
| `--state-dir <DIR>` | Override state directory (`daemon.lock`, `running.flag`) |
| `--runtime-dir <DIR>` | Override runtime directory (`control.sock` on Linux, `control.addr` on Windows) |
| `-v`, `--verbose` | Print info/debug messages to stderr |
| `-h`, `--help` | Print help and exit `0` |
| `-V`, `--version` | Print version (`kurobe 0.1.0`) and exit `0` |

Invoking bare `kurobe` with no subcommand prints help and exits `2`.

## Subcommands

### `run`

Runs the multi-threaded display daemon. Takes no subcommand-specific flags:

```bash
kurobe run
kurobe --config-dir /path/to/cfg --state-dir /path/to/state --runtime-dir /path/to/run run
```

Only one instance may hold `<state-dir>/daemon.lock`; a second instance prints `kurobe: another instance is already running (lock: <path>)` and exits `1`.

### `preview`

Renders every configured page once to PNG files without opening any serial port:

| Option | Default | Description |
| --- | --- | --- |
| `--mock` | off | Use deterministic synthetic telemetry instead of live sensors |
| `--out <DIR>` | `target/preview` | Output directory |
| `--theme <NAME>` | config preset | Override theme preset name (unknown preset warns and uses `default`) |
| `--rotate <DEG>` | `config.display.rotate` | Rotation override (`0`, `90`, `180`, or `270`) |

```bash
kurobe preview --mock --out target/preview
kurobe preview --mock --theme nebula --rotate 0 --out target/preview
```

### `demo`

Loops over configured pages using synthetic telemetry (`mock_snapshot(frame)`) and writes numbered PNG frames until `--frames` is reached or an interrupt signal arrives (`SIGINT`/`SIGTERM` on Linux, Ctrl-C/Ctrl-Break/console close on Windows):

| Option | Default | Description |
| --- | --- | --- |
| `--out <DIR>` | `target/demo` | Output directory |
| `--frames <N>` | `0` (infinite) | Number of frames to write before exiting |
| `--interval-ms <MS>` | `500` | Delay between frames (`10..=60000`) |
| `--rotate <DEG>` | `config.display.rotate` | Rotation override (`0`, `90`, `180`, or `270`) |
| `--theme <NAME>` | config preset | Override theme preset name |

```bash
kurobe demo --frames 3 --interval-ms 100 --out target/demo
kurobe demo --theme ember --rotate 90 --out target/demo
```

Each emitted frame prints one line to stdout:

```text
frame 1 page=overview file=target/demo/frame-000001-overview.png
```

### `brightness <0-100>`

Sets the panel's base brightness percentage through the running daemon:

```bash
kurobe brightness 60
# stdout: brightness 60
```

During an active night dim window, the base brightness is stored and applied once the window ends.

### `page <name|next|prev>`

Selects a page by id or steps forward/backward (wrapping around the page list) and wakes the panel if it was turned off with `off`:

```bash
kurobe page gpu
kurobe page next
kurobe page prev
```

### `off`

Turns the panel off until woken by `kurobe on`, `kurobe page <...>`, or `kurobe brightness <...>`:

```bash
kurobe off
# stdout: off
```

### `on`

Turns the panel back on without changing the current page or brightness:

```bash
kurobe on
# stdout: on
```

### `theme <name>`

Switches the active theme preset on the running daemon:

```bash
kurobe theme nebula
# stdout: theme nebula
```

### `status`

Prints the daemon's current status as JSON (active page, available pages, brightness, panel power state, active theme, available themes, and display connection metadata):

```bash
kurobe status
```

`brightness`, `page`, `off`, `on`, `theme`, and `status` never read config files, sensors, or serial ports; they communicate solely with the local control endpoint.

## Control Panel and System Tray (`kurobe-panel`)

The optional `kurobe-panel` binary (built with `--features panel` via `make build-panel` or `make build-panel-linux`) provides a fixed-size (`380×540`) control panel window and system tray icon (`ksni` StatusNotifierItem on Linux, Win32 tray icon on Windows):

| Option | Description |
| --- | --- |
| `--config-dir <DIR>` | Override configuration directory |
| `--state-dir <DIR>` | Override state directory |
| `--runtime-dir <DIR>` | Override runtime directory |
| `--minimized` | Start hidden in the system tray |
| `--no-autostart` | Do not automatically start `kurobe run` if no daemon is running |

Closing the window hides it to the tray and pauses thumbnail snapshots (`<runtime-dir>/preview.png`); use **Sair** in the footer or tray menu to exit completely (stopping the daemon only if `kurobe-panel` started it).

## Output Naming and Dimensions

| Subcommand | Output Path Pattern | Dimensions (`0°` / `180°`) | Dimensions (`90°` / `270°`) |
| --- | --- | --- | --- |
| `preview` | `<out>/<page-id>.png` | `480×320` | `320×480` |
| `demo` | `<out>/frame-<6-digit>-<page-id>.png` | `480×320` | `320×480` |

Note that the default `config.yaml` sets `display.rotate: 90`, so both `preview` and `demo` produce `320×480` portrait PNGs unless overridden with `--rotate 0` or `--rotate 180`.

## Exit Codes and Client Errors

| Exit Code | Meaning |
| --- | --- |
| `0` | Success (or clean interrupt exit for `run` and `demo`) |
| `1` | Runtime error, daemon not running, I/O error, or server `ERR` response |
| `2` | Usage error or client-side argument validation failure |

Client-side validation errors (checked before contacting the daemon, exit `2`):

| Condition | stderr |
| --- | --- |
| `brightness` not an integer in `0..=100` | `kurobe: invalid brightness: <value> (expected 0-100)` |
| `page` name empty | `kurobe: page name must not be empty` |
| Invalid `--rotate` | `kurobe: invalid rotation: <deg> (expected 0, 90, 180, or 270)` |
| Invalid `--interval-ms` | `kurobe: invalid interval: <ms> (expected 10-60000)` |

Control client errors (exit `1`):

| Condition | stderr |
| --- | --- |
| Missing/unreachable endpoint | `kurobe: daemon not running (socket: <path>)` |
| Transport I/O error | `kurobe: control error: <message>` |
| Server `ERR <message>` | `kurobe: <message>` |
| Malformed/truncated/non-UTF-8 reply or bad `control.addr` | `kurobe: invalid response from daemon: <raw>` |

## Control Endpoint Protocol

The daemon listens on a platform-specific local endpoint inside `--runtime-dir`, handling one newline-terminated request per connection:

- **Linux (`control.sock`)**: Unix domain socket at `<runtime-dir>/control.sock`. The runtime directory permissions are set to `0700` and the socket file to `0600`. Request lines are limited to `256` bytes (excluding `\n`).
- **Windows (`control.addr`)**: TCP listener bound strictly to `127.0.0.1:0`. At startup the daemon generates a fresh 16-byte random token (`getrandom`), formatted as 32 lowercase hex characters, and atomically writes two lines to `<runtime-dir>/control.addr`:

  ```text
  127.0.0.1:<port>
  <32-hex-token>
  ```

  Every Windows request line must be prefixed with the token and a single space: `<token> <command>\n` (maximum `512` bytes total, `256` bytes for the command payload after the token).

Server timeouts are `1 s` for read/write; client timeouts are `5 s` (response read limit `4096` bytes). Any stale endpoint file is replaced on startup and deleted on clean shutdown.

### Requests and Responses

| Request | Success Response |
| --- | --- |
| `brightness <0-100>` | `OK brightness <0-100>\n` |
| `page <name\|next\|prev>` | `OK page <resolved-id>\n` |
| `off` | `OK off\n` |
| `on` | `OK on\n` |
| `theme <name>` | `OK theme <name>\n` |
| `status` | `OK <json>\n` |
| `snapshot` | `OK <path-to-preview.png>\n` |

Error responses use `ERR <message>\n`:

| Error String | Cause |
| --- | --- |
| `invalid command` | Empty line, wrong arity, oversize line, bad UTF-8, or missing/wrong Windows token |
| `unknown command: <verb>` | Unrecognized command verb |
| `brightness out of range: <value> (expected 0-100)` | Non-numeric or out-of-range brightness value |
| `unknown page: <name>` | Requested page id does not exist in active `pages.yaml` |
| `daemon busy` | Render thread did not reply within `1 s` or is shutting down |
| `invalid control address file` | Client failed to parse Windows `control.addr` (must be loopback IP, non-zero port, and 32 lowercase hex chars) |

## Linux `systemd` User Service

An example user unit is provided at [contrib/systemd/kurobe.service](../contrib/systemd/kurobe.service):

```ini
[Unit]
Description=kurobe system monitor daemon
After=default.target

[Service]
Type=simple
ExecStart=%h/.local/bin/kurobe run
Restart=on-failure
RestartSec=2
KillSignal=SIGTERM
TimeoutStopSec=10

[Install]
WantedBy=default.target
```

Enable it for a user-local `make install` (`~/.local/bin/kurobe`):

```bash
mkdir -p ~/.config/systemd/user
cp contrib/systemd/kurobe.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now kurobe.service
```

When installed from the `.deb` package, edit `ExecStart` to `/usr/bin/kurobe run` before enabling.

## Windows Direct Usage

No Windows installer is packaged; run the release executable directly from a terminal or schedule it with Windows Task Scheduler:

```powershell
.\target\release\kurobe.exe run
.\target\release\kurobe.exe page next
.\target\release\kurobe.exe brightness 60
.\target\release\kurobe.exe off
```

Press Ctrl-C (or close the console window) to trigger the away-screen shutdown flow and clean removal of `running.flag` and `control.addr`.
