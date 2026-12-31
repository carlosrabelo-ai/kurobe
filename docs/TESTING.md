# Testing and Verification

Every automated test in `kurobe` runs without physical display hardware. Serial transports, sensor trees, and D-Bus interactions are isolated behind traits, synthetic fixtures, or platform-gated tests.

## Quality Commands

```bash
make test              # Run cargo test across the test suite
make quality           # Check formatting (rustfmt), clippy lints, and run all tests
make build-windows     # Cross-compile check for Windows (x86_64-pc-windows-gnu)
```

- `make test` expects every non-ignored integration test in `kurobe/tests/` to pass with zero hardware attached.
- `make quality` must pass cleanly (`rustfmt --check`, `clippy`, and `cargo test`) before landing changes.
- `make build-windows` verifies that platform-gated Windows code (`WindowsCollector`, `COMx` USB discovery, `share_mode(0)` lock, loopback TCP control endpoint, and console shutdown handler) compiles cleanly with `mingw-w64`.

## Integration Test Layout (`kurobe/tests/`)

| Test File | Scope | Platform Gates |
| --- | --- | --- |
| `protocol_rev_a.rs` | Rev A 6-byte header, commands, brightness table, orientation packet, bitmap bounds | Cross-platform |
| `protocol_rev_c.rs` | Rev C framing, packet padding, chunking, and model descriptors | Cross-platform |
| `display_driver.rs` | `Display<T>` connect/flood/init/bitmap/stall/link-loss and `running.flag` recovery | Cross-platform (mock serial) |
| `device_discovery.rs` | USB descriptor mapping/selection rules and fake sysfs enumeration | sysfs fixture tests: `#[cfg(target_os = "linux")]` |
| `gfx_canvas.rs` | RGBA8 canvas drawing, rotation, RGB565 LE conversion, PNG round-trip | Cross-platform |
| `dirty_rects.rs` | Tile mask, merge/trim, strong/weak classification, block splitting, healing band | Cross-platform |
| `sensors_core.rs` | CPU, memory, and core telemetry parsing over fixture trees | Linux fixture tests: `#[cfg(target_os = "linux")]` |
| `sensors_peripherals.rs` | GPU, disks, network, and process telemetry collectors | Linux/Windows collector gates |
| `tx_scheduler.rs` | Priorities, `split_to_fit`, `take` budget, coalescing, healing band, slow mode, `Transmitter` | Cross-platform (mock serial) |
| `config_schema.rs` | `config.yaml` validation, warnings, fallbacks, `pages.yaml` schema, `{key:format}` parser | Cross-platform |
| `render_widgets.rs` | Theme loading, semantic/spectrum colours, widgets, alert tint, PNG assets | Cross-platform |
| `preview_cli.rs` | `kurobe preview --mock`, rotation, themes, output files, and warning behavior | Cross-platform |
| `hot_reload.rs` | `notify` watcher filtering, debounce, stop, `Reloader` fallback, invalidate/reconnect flags | Cross-platform |
| `schedule_and_away.rs` | Night window edges, `PowerController` precedence, away frame critical send, signal/logind mapping | Cross-platform |
| `control_socket.rs` | `latest_channel`, control grammar, Windows token helpers, server permissions/cleanup | Socket mode `0600`: `#[cfg(target_os = "linux")]`; `control.addr`: `#[cfg(windows)]` |
| `io_worker.rs` | `IoWorker` connect/reconnect backoff, power state, latest-frame consumption, away ack | Cross-platform (mock session) |
| `daemon_integration.rs` | `DaemonLock`, live control commands, hot reload, lock rejection, clean shutdown | `SIGTERM` lifecycle tests: `#[cfg(unix)]`; `control.addr` checks: `#[cfg(windows)]` |
| `systemd_unit.rs` | Validates required keys in `contrib/systemd/kurobe.service` | Cross-platform |
| `cli_commands.rs` | All 6 subcommands, exit codes, validation errors, control round-trip, `demo` loop | `SIGINT` demo stop test: `#[cfg(unix)]` |
| `smoke.rs` | Basic binary startup and version checks | Cross-platform |
| `perf_budget.rs` | Ignored release-mode micro-benchmarks | Cross-platform (`--ignored`) |

## Benchmarks (`perf_budget`)

Run the ignored micro-benchmarks in release mode:

```bash
cargo test --release --manifest-path kurobe/Cargo.toml --test perf_budget -- --ignored --nocapture
```

Included benchmark tests:

- `bench_rgb565_conversion` — average nanoseconds per `480×320` canvas → RGB565 conversion (100 iterations).
- `bench_dirty_diff` — average nanoseconds per `diff_rects` call on a `320×480` pair with 36 scattered changed tiles (100 iterations).
- `bench_scheduler_cycle` — average nanoseconds per `plan_cycle` on a full changed `320×480` frame with a `1024`-byte budget (1,000 iterations).
- `bench_render_frame` — average nanoseconds per `render_page` call on the built-in `overview` page (100 iterations).

## Headless Checkpoints (No Hardware)

Verify rendering and CLI behavior without a connected display on both platforms.

Linux:

```bash
make build
./target/debug/kurobe preview --mock --out target/preview
./target/debug/kurobe demo --frames 3 --interval-ms 10 --out target/demo
```

Windows (cross-built binary):

```powershell
make build-windows
.\target\release\kurobe.exe preview --mock --out target\preview
.\target\release\kurobe.exe demo --frames 3 --interval-ms 10 --out target\demo
```

Inspect the generated PNGs under `target/preview/<page-id>.png` and `target/demo/frame-000001-overview.png`, `frame-000002-cpu.png`, `frame-000003-gpu.png`. Default rotation (`90°`) emits `320×480` portrait images; pass `--rotate 0` for `480×320` landscape images.

## Mock Serial and Sensor Strategy

- **Serial layer**: `Display<T>` and `Transmitter<T>` are generic over `SerialTransport`. Tests inject in-memory mocks that record every byte and write boundary, simulate partial writes, stall timeouts, and I/O errors.
- **I/O worker**: `IoWorker` accepts `Box<dyn DisplaySession>`, allowing tests to verify reconnect backoff, desired power re-application, frame dropping while disconnected, and away-shutdown acknowledgements without touching `/dev` or `COMx`.
- **Sensors**: `LinuxCollector` reads from caller-supplied `proc_root` and `sys_root` directories built with `tempfile`. Headless rendering (`preview --mock` and `demo`) uses deterministic `mock_snapshot(index)` data instead of live OS probes.
- **Daemon integration**: integration tests spawn `kurobe run` with isolated temporary `--config-dir`, `--state-dir`, and `--runtime-dir` paths and a non-matching USB selector (`vid: 0x0000, pid: 0x0000`) so they never open a real panel plugged into the test host.
