# Architecture

This guide describes the runtime thread/channel topology, module map, rendering and transmission pipeline, bandwidth scheduling, and Linux/Windows platform abstractions in `kurobe`.

## Thread and Channel Topology

`kurobe run` separates telemetry collection, page rendering, serial I/O, local control handling, and signal/lifecycle coordination onto dedicated threads connected by bounded latest-value mailboxes and ordered command channels:

```text
                         ┌──────────────────────────────┐
 signal/console thread ─►│                              │
                         │             main             │
 logind listener (Linux) │   signals / logind / join    │
                         └──────────────┬───────────────┘
                                        │ RenderEvent / Shutdown
                                        ▼
 control listener thread ──► ┌──────────────────────────────┐
 (local endpoint, 1 req/conn)│        render thread         │
                             │ Engine: Reloader, Power,     │
                             │ AlertTinter, ImageCache,     │
                             │ render_page, rotation        │
                             └──┬───────────┬───────────┬───┘
                    PollConfig  │           │ FrameJob  │ IoCommand
                    (ordered)   ▼           ▼ (latest)  ▼ (ordered)
                          ┌──────────┐ ┌──────────┐ ┌──────────────────┐
                          │  sensor  │ │  frame   │ │    serial I/O    │
                          │  thread  │ │ mailbox  │ │      thread      │
                          └────┬─────┘ └──────────┘ │  DisplaySession  │
                               │ Snapshot (latest)  │  Transmitter     │
                               └───────────────────►│  Display         │
                                                    └──────────────────┘
```

### Channel Inventory

| Channel | Direction | Type | Capacity | Policy |
| --- | --- | --- | --- | --- |
| `snapshot` | sensor → render | `LatestSender<Snapshot>` | 1 | newer replaces unsent |
| `frame` | render → serial I/O | `LatestSender<FrameJob>` | 1 | newer replaces unsent |
| `sensor_cfg` | render → sensor | `crossbeam_channel::unbounded<PollConfig>` | unbounded | ordered config updates |
| `io_ctl` | render/main → serial I/O | `crossbeam_channel::unbounded<IoCommand>` | unbounded | ordered controls |
| `render` | control listener + main → render | `crossbeam_channel::unbounded<RenderEvent>` | unbounded | ordered |
| `reload` | watcher → render | `crossbeam_channel::bounded<ReloadEvent>(1)` | 1 | debounced (200 ms) |
| `logind` | logind listener → main (Linux) | `crossbeam_channel::unbounded<LogindEvent>` | unbounded | ordered |
| `signal` | shutdown handler → main | `crossbeam_channel::unbounded<AwayReason>` | unbounded | ordered |

`LatestSender<T>` / `LatestReceiver<T>` stores a single `Option<T>` behind a `Mutex` paired with a wake signal channel. Sending overwrites any unconsumed value (returning `true` when it replaced one), so slow consumers never accumulate stale queues.

## Module Map (`kurobe/src/`)

| Path | Responsibility |
| --- | --- |
| `main.rs`, `lib.rs` | Binary entry point and library root exports |
| `cli.rs` | `clap` CLI parser, argument validation, `preview` runner, and control endpoint client |
| `demo.rs` | Headless synthetic-data demo loop (`mock_snapshot` → PNG frames) |
| `protocol.rs` | Rev A packet constants, 6-byte header encode/decode, brightness, orientation, bitmap validation |
| `protocol_rev_c.rs` | Rev C 250-byte-framed protocol helpers |
| `display/` | `SerialTransport` (`transport.rs`), USB/sysfs discovery (`device.rs`), Rev A driver (`mod.rs`), Rev C driver (`rev_c.rs`), `running.flag` recovery (`recovery.rs`) |
| `gfx/` | `Canvas` RGBA8 (`canvas.rs`), rotation (`rotate.rs`), RGB565 LE (`rgb565.rs`), PNG read/write (`png.rs`), dirty rectangles & healing band (`diff.rs`) |
| `sensors/` | `Snapshot` model (`mod.rs`), Linux collectors (`linux.rs`, `procfs.rs`, `hwmon.rs`, `disks.rs`, `gpu.rs`, `network.rs`), Windows collector (`windows.rs`), synthetic data (`mock.rs`) |
| `tx/` | Priority/budget scheduler (`scheduler.rs`), block builders (`builder.rs`), slow-mode snapshot hold (`slow.rs`), `Transmitter` (`transmitter.rs`) |
| `config/` | Typed config structs (`model.rs`), YAML validation/load (`load.rs`, `validate.rs`), page schema & `{key:format}` parser (`pages.rs`) |
| `render/` | Theme loading (`theme.rs`), colour scales (`palette.rs`), alert tint (`alert.rs`), text/font (`text.rs`), icons (`icons.rs`), widgets (`widgets.rs`), formatters (`format.rs`), page composition & `ImageCache` (`pages.rs`) |
| `runtime/` | Channels (`channels.rs`), `DaemonLock` (`state.rs`), control server (`control.rs`), render `Engine` (`engine.rs`), hot-reload watcher & `Reloader` (`watch.rs`), night schedule & `PowerController` (`schedule.rs`), away screen & shutdown handler (`away.rs`), Linux D-Bus listener (`logind.rs`), `IoWorker` & `SerialSession` (`mod.rs`) |

## Render and Transmission Pipeline

Each render cycle converts the latest telemetry snapshot into budgeted serial writes:

```text
Snapshot
  └─► (slow mode: hold_noncritical)
        └─► render_page (480×320 RGBA8 Canvas + background + alert tint + ring + cards + logos)
              └─► Rotation::apply (90° or 270° enforced for `run`)
                    └─► Rgb565Frame (320×480, little-endian u16)
                          └─► FrameJob (latest-wins mailbox)
                                └─► diff_rects / diff_classes (tile, merge, trim)
                                      └─► Priority ordering (Critical > Data > Bulk > Healing)
                                            └─► take (bandwidth budget + split_to_fit)
                                                  └─► Display::send_bitmap + flush
```

### Dirty-Rectangle Rules

The diff engine (`kurobe/src/gfx/diff.rs`) compares the previous panel frame (`sent`) with the new target frame (`desired`) in physical panel coordinates (`320×480`):

1. **Tile mask**: divides the frame into `tile × tile` pixel cells (default `2×2`; must divide both `320` and `480`). A tile is dirty if any pixel differs as `u16`.
2. **Horizontal merge**: consecutive dirty tiles on the same tile row merge when the gap of unchanged tiles is at most `floor(merge_gap / tile)` (default `merge_gap = 4 px`, so up to 2 tiles).
3. **Vertical merge**: only identical horizontal pixel spans `(x0, x1)` on adjacent tile rows merge into one rectangle; mismatched spans remain separate.
4. **Trim**: each merged rectangle shrinks to the tightest bounding box containing actual differing pixels.
5. **Strong vs. bulk classification**: using `STRONG_THRESHOLD = 48` on the 0–255 channel scale (`max(|ΔR|*8, |ΔG|*4, |ΔB|*8)`), strong tiles merge separately. Strong rectangles with area `<= bulk_px` (default `6,000` px) become **Data**; larger strong rectangles and all weak (subtle) rectangles become **Bulk**.
6. **Block splitting**: every rectangle splits into row blocks containing at most `max_block_px` (default `12,800` px; `320×40` max for full width).

### Priority, Bandwidth Budget, and Coalescing

`kurobe/src/tx/scheduler.rs` orders work by priority:

1. `Critical` (0) — full-frame refreshes (first frame after connect, `invalidate()` after display/layout changes, away screen). Bypasses the budget completely and transmits all 12 `320×40` blocks.
2. `Data` (1) — compact strong changes sorted top-to-bottom, left-to-right `(y, x)`.
3. `Bulk` (2) — large or subtle regions sorted smallest-first `(area, y, x)`.
4. `Healing` (3) — optional full-width strip (`refresh_band`, default 8 rows) advancing across the panel (`y = 0, 8, …, 472`).

Budget math:

- Link estimate: `LINK_BPS = 165,000` bytes/s; `latency_s = pending_wire_bytes / 165_000.0`.
- Wire cost per block: `HEADER_BYTES (6) + w × h × BYTES_PER_PX (2)`.
- Effective budget: configured `tx_budget_bytes` (clamped up to `MIN_BUDGET = 1,024` if positive), else `SLOW_DEFAULT_BUDGET = 40,960` in slow mode, else `0` (unlimited) in normal mode.
- If a queued block exceeds the full budget, `split_to_fit` slices it into smaller pieces so at least one row always makes progress. If a block exceeds the *remaining* budget, `take` stops and defers it and all later blocks to the next cycle.

**Frame coalescing**: pending work is never stored as a queue of frames. `plan_cycle` always diffs `desired` against `sent` (which is updated per block only after the transport accepts both header and payload). When a newer frame arrives before pending bytes finish sending, it replaces `desired` and increments `coalesced`. Any link loss clears `sent` and re-arms the recovery flood described in [PROTOCOL.md](PROTOCOL.md).

**Healing band**: appended after `take` only when `refresh_band > 0`, no pending blocks remain, total changed payload `<= band_budget` (default `24,000` bytes), the band fits within the remaining budget, and (in slow mode) `cycle % band_every == 0`.

### Slow Mode Holding

When `display.mode: slow`, `hold_noncritical` retains secondary telemetry fields for `display.slow.noncritical_s` seconds (default `10.0 s`) to reduce redraw churn while keeping primary metrics live:

- **Always live**: `captured_at_ms`, `system.now_unix`, CPU `name`/`load_pct`/`temp_c`/`temp_max_c`/`clock_ghz`/`power_w`, all `gpu` fields, RAM `total_bytes`/`used_bytes`/`avail_bytes`/`pct`.
- **Held until interval expires**: CPU `threads`, swap fields, `disks`, `network` (interface, IP, rates, histories), and `system` `uptime_s`/`procs`/`load_avg`/`proc_cpu`/`proc_mem`.

## Platform Split (Linux vs. Windows)

| Concern | Linux | Windows |
| --- | --- | --- |
| Sensor collector | `LinuxCollector` (`/proc`, `/sys`, `hwmon`, NVML) | `WindowsCollector` (`sysinfo`, NVML) |
| Serial port discovery | sysfs scan under `/sys/class/tty/ttyACM*`/`ttyUSB*` | `serialport::available_ports()` (`COMx` USB descriptors) |
| Daemon instance lock | Advisory non-blocking `flock` (`rustix`) on `daemon.lock` | Exclusive file open with `share_mode(0)` on `daemon.lock` |
| Control endpoint | Unix domain socket `control.sock` (dir `0700`, file `0600`) | Loopback TCP `127.0.0.1:<port>` + 32-hex token in `control.addr` |
| File watcher (`notify`) | `inotify` | `ReadDirectoryChangesW` |
| Shutdown signals (`ctrlc`) | `SIGINT`, `SIGTERM` | Ctrl-C, Ctrl-Break, console close |
| Session lock / sleep / shutdown | Best-effort `zbus` D-Bus listener (`logind`) | Not started (signals drive shutdown only) |

### Runtime Paths

| Directory | Override Flag | Linux Default | Windows Default | Contents |
| --- | --- | --- | --- | --- |
| Config | `--config-dir` | `$XDG_CONFIG_HOME/kurobe` or `$HOME/.config/kurobe` | `%APPDATA%\kurobe` | `config.yaml`, `pages.yaml`, `themes/`, PNG assets |
| State | `--state-dir` | `$XDG_STATE_HOME/kurobe` or `$HOME/.local/state/kurobe` | `%LOCALAPPDATA%\kurobe` | `daemon.lock`, `running.flag` |
| Runtime | `--runtime-dir` | `$XDG_RUNTIME_DIR/kurobe` or `/tmp/kurobe-<uid>` | `%LOCALAPPDATA%\kurobe\run` | `control.sock` (Linux) or `control.addr` (Windows) |

### Startup and Away Shutdown Lifecycle

1. **Startup**: resolve paths, load config/pages/theme (warnings to stderr), enforce panel rotation (`90`/`270`), validate night window, acquire `DaemonLock` (exits `1` if already held), read `running.flag` to set initial `needs_flood`, atomically write `running.flag`, start sensor/render/I/O/control threads, optionally start hot-reload watcher and (on Linux) `logind` listener, and install the shutdown handler.
2. **Power precedence**: `Away > UserOff > Night`. Night dimming overrides base brightness only inside `[from, to)` local time (supports midnight wrap).
3. **Away & Shutdown**: on `Lock`/`Sleep` (Linux `logind`) or `Shutdown` (signals or `logind`), the render thread stops normal frames and, when `away.enabled` is true, renders the away screen (`480×320`, background/logos, scaled text, subtitle `"screen locked"` / `"sleeping"` / `"shutting down"`). It sends `IoCommand::AwayShutdown` with `critical = true` so the frame bypasses the budget and flushes immediately. Main waits at most **5 seconds** for the acknowledgement, stops all threads and the control server (removing `control.sock` / `control.addr`), clears `running.flag`, drops `daemon.lock`, and exits `0`.
