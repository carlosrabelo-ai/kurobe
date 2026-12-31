# kurobe

Cross-platform system monitor daemon and CLI for TURZX / Turing 3.5" IPS USB displays (320×480) on Linux and Windows.

## Highlights

- Native Rust binary for Linux and Windows 10/11
- Rev A USB serial driver with auto-discovery via sysfs on Linux and COM/USB on Windows
- Dirty rectangle diffing with a 165 KB/s bandwidth budget and latest-frame coalescing
- Semantic colour scale and configurable alert tinting for thermal and load pressure
- Declarative YAML pages and widgets with format templates
- Theme presets, custom overrides, and debounced hot reload
- Night dimming/off schedule and critical away screen on lock, sleep, or shutdown
- Headless CLI preview and synthetic demo rendering without display hardware
- Local control channel via Unix socket on Linux or loopback TCP token on Windows, plus a Linux systemd user service
- Optional fixed-size control panel and system tray icon (`kurobe-panel`) built separately behind the `panel` feature

## Prerequisites

- **Linux (x86_64 or aarch64) or Windows 10/11 (x86_64)** — Linux uses `/proc`, `/sys`, and `/dev/ttyACM*`/`/dev/ttyUSB*`; Windows uses `COMx` USB serial ports and `sysinfo` telemetry (`preview` and `demo` work without a display on both)
- **Rust 1.85+** — build from source only; the Linux release is a statically linked binary and the Windows release is `kurobe.exe`
- **make** — build, test, and install entry point
- **mingw-w64 + `rustup target add x86_64-pc-windows-gnu`** — only needed for cross-building the Windows executable on Linux (`make build-windows`)
- **dpkg-deb** — only needed for `make deb`

## Installation

### Build from Source

```bash
git clone https://github.com/carlosrabelo-ai/kurobe.git
cd kurobe
make build-linux       # Linux release -> target/release/kurobe
make build-panel-linux # Optional control panel + tray -> target/release/kurobe-panel
make build-windows     # Windows release -> target/release/kurobe.exe (cross toolchain required)
make build-panel-windows # Optional Windows control panel -> target/release/kurobe-panel.exe
```

### Install

```bash
make install              # user-local install to ~/.local/bin
make uninstall            # remove from ~/.local/bin
make install-system       # system-wide copy to /usr/local/bin (sudo only if needed)
make uninstall-system     # remove from /usr/local/bin (sudo only if needed)
make deb                  # build dist/kurobe_<version>_<arch>.deb (binary at /usr/bin)
sudo dpkg -i dist/kurobe_*.deb
sudo dpkg -r kurobe
```

Rust 1.85+ and `make` are needed only to build from source; there are no runtime dependencies other than OS libraries and the panel's serial port. On Windows, run `target\release\kurobe.exe` directly.

## Quick Start

```bash
make build
./target/debug/kurobe preview --mock --out target/preview
./target/debug/kurobe run
```

## Usage

Run the daemon, render offline PNG previews or synthetic demo loops, and control a running daemon from the CLI:

```bash
# Daemon
kurobe run

# Headless preview (renders every page to <out>/<page-id>.png)
kurobe preview --mock --out target/preview
kurobe preview --mock --theme nebula --rotate 0 --out target/preview

# Synthetic demo loop (writes <out>/frame-<6-digit>-<page-id>.png)
kurobe demo --frames 3 --interval-ms 100 --out target/demo
kurobe demo --theme ember --rotate 90 --out target/demo

# Live daemon control (local endpoint: control.sock on Linux, control.addr on Windows)
kurobe brightness 60
kurobe page gpu
kurobe page next
kurobe page prev
kurobe off
kurobe on
kurobe theme nebula
kurobe status

# Optional GUI control panel and system tray (after make build-panel)
make run-panel
```

Control commands never touch the display directly; they connect to the local daemon control endpoint (`control.sock` Unix socket on Linux, `control.addr` loopback TCP address and 32-hex bearer token on Windows) and work even while the panel is disconnected.

Exit codes: `0` on success, `1` on runtime or daemon errors (such as daemon not running or server `ERR` response), and `2` on usage or argument validation errors.

On Linux, an example systemd user unit is provided in [contrib/systemd/kurobe.service](contrib/systemd/kurobe.service) (set `ExecStart=/usr/bin/kurobe run` if installed via `.deb`). See [docs/CLI.md](docs/CLI.md) and [docs/CONFIGURATION.md](docs/CONFIGURATION.md) for full details.

## Configuration

Configuration lives in two YAML files, `config.yaml` and `pages.yaml`, inside the configuration directory:

- **Linux**: `$XDG_CONFIG_HOME/kurobe` or `$HOME/.config/kurobe` (override with `--config-dir`)
- **Windows**: `%APPDATA%\kurobe` (override with `--config-dir`)

State and runtime paths hold the daemon lock, abnormal-exit recovery flag, and control endpoint:

- `--state-dir` (`running.flag`, `daemon.lock`): `$XDG_STATE_HOME/kurobe` / `$HOME/.local/state/kurobe` on Linux; `%LOCALAPPDATA%\kurobe` on Windows
- `--runtime-dir` (`control.sock` on Linux, `control.addr` on Windows): `$XDG_RUNTIME_DIR/kurobe` / `/tmp/kurobe-<uid>` on Linux; `%LOCALAPPDATA%\kurobe\run` on Windows

Example `config.yaml` snippet:

```yaml
refresh_s: 1.0
home_page: overview
display:
  rotate: 90
  brightness: 100
  mode: normal
  device:
    profile: turzx-rev-a
    vid: 0x1a86
    pid: 0x5722
night:
  enabled: false
  from: "23:00"
  to: "07:00"
  mode: dim
  brightness: 10
theme:
  preset: default
hot_reload: true
```

When `hot_reload` is enabled, edits to `config.yaml`, `pages.yaml`, `themes/*.yaml`, and PNG assets reload after a 200 ms debounce. Invalid YAML keeps the previous configuration with warnings on stderr, and missing files fall back to built-in defaults. See [docs/CONFIGURATION.md](docs/CONFIGURATION.md) and [docs/THEMING.md](docs/THEMING.md) for the complete schema, page definitions, presets, and alert tint rules.

## Project Layout

```text
Makefile                 # Root orchestrator (delegates to kurobe/Makefile)
.make/                   # Build, test, install, and packaging scripts
.cargo/config.toml       # target-dir = "target"
target/                  # Build output (target/debug/, target/release/, kurobe.exe), git-ignored
kurobe/                  # Rust package (src/, tests/, examples/, assets/)
contrib/systemd/         # Example Linux systemd user unit
docs/                    # Public guides
specs/                   # Architectural specifications
```

## Development

```bash
make build             # Debug build into target/debug/kurobe
make build-linux       # Release build into target/release/kurobe
make build-windows     # Cross-build Windows release into target/release/kurobe.exe
make build-panel       # Debug build of kurobe-panel into target/debug/kurobe-panel
make build-panel-linux # Release build of kurobe-panel into target/release/kurobe-panel
make build-panel-windows # Cross-build Windows kurobe-panel.exe
make run-panel         # Run debug kurobe-panel binary
make test              # Run cargo test
make quality           # Format, clippy, and test
make install           # Install kurobe (and kurobe-panel if built) to ~/.local/bin
make uninstall         # Remove from ~/.local/bin
make install-system    # Install binary to /usr/local/bin
make uninstall-system  # Remove from /usr/local/bin
make deb               # Build .deb into dist/ (binary at /usr/bin)
```

## Contributing

1. Fork the repository
2. Create a feature branch: `git checkout -b feat/description`
3. Commit with Conventional Commits: `git commit -m "feat: add X"`
4. Push and open a pull request

## License

This project is licensed under the MIT License — see [LICENSE](LICENSE) for details.
