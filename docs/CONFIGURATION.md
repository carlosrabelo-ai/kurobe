# Configuration

`kurobe` reads two YAML files from the configuration directory: `config.yaml` (runtime, display, sensor, schedule, alert, and theme settings) and `pages.yaml` (declarative page and widget definitions). Missing or invalid files never stop the daemon; warnings are printed to stderr and built-in defaults or the previous live configuration remain active.

## Default Directories

| Directory | Flag | Linux Default | Windows Default |
| --- | --- | --- | --- |
| Configuration | `--config-dir` | `$XDG_CONFIG_HOME/kurobe` or `$HOME/.config/kurobe` | `%APPDATA%\kurobe` |
| State | `--state-dir` | `$XDG_STATE_HOME/kurobe` or `$HOME/.local/state/kurobe` | `%LOCALAPPDATA%\kurobe` |
| Runtime | `--runtime-dir` | `$XDG_RUNTIME_DIR/kurobe` or `/tmp/kurobe-<uid>` | `%LOCALAPPDATA%\kurobe\run` |

## `config.yaml` Reference

Every key is optional; omitted keys use their built-in default. Unknown keys are ignored without warning.

| Key | Type / Constraint | Default | Meaning |
| --- | --- | --- | --- |
| `refresh_s` | number in `0.05..10` | `1` | Render loop interval in seconds |
| `home_page` | string or absent | absent | Initial page id (validated against enabled pages; falls back to first page) |
| `stay_on_selected` | boolean | `true` | Remain on a manually selected page |
| `peek_s` | number in `1..3600` | `30` | Temporary peek duration in seconds |
| `rotate_s` | integer in `0..86400` or absent | absent | Page rotation dwell (`0` disables; absent uses mode-aware default) |
| `layout.logo_h` | integer in `4..64` | `22` | Target height in pixels for bottom-corner PNG logos |
| `display.rotate` | `0`, `90`, `180`, or `270` | `90` | Canvas rotation in degrees (`run` enforces `90` or `270`; `0`/`180` warn and use `90`) |
| `display.brightness` | integer in `0..100` | `100` | Base panel brightness percentage |
| `display.tile` | divisor of `320` and `480` (`1,2,4,5,8,10,16,20,32,40,80,160`) | `2` | Dirty-rectangle tile size in pixels |
| `display.merge_gap` | integer in `0..40` | `4` | Maximum horizontal pixel gap to merge adjacent dirty tiles |
| `display.max_block_px` | integer in `320..51200` | `12800` | Maximum pixels per `DISPLAY_BITMAP` block |
| `display.refresh_band` | integer in `0..480` | `8` | Healing-band height in rows (`0` disables) |
| `display.band_budget` | integer in `0..10000000` | `24000` | Maximum changed payload bytes allowed while still sending a healing band |
| `display.bulk_px` | integer in `1..153600` | `6000` | Strong rectangles above this pixel area are classified as `Bulk` |
| `display.flood_bytes` | integer in `0..16000000` | `2200000` | Zero-byte recovery flood size on abnormal exit or link loss |
| `display.mode` | `normal` or `slow` | `normal` | Transmission mode (`slow` holds noncritical fields and defaults budget to `40960`) |
| `display.tx_budget_bytes` | integer in `0..10000000` (`1..1023` raised to `1024`) | `0` | Per-cycle wire byte ceiling including headers (`0` = unlimited in normal mode) |
| `display.slow.noncritical_s` | number in `0.5..3600` | `10` | Interval to refresh noncritical telemetry fields in slow mode |
| `display.slow.band_every` | integer in `1..1000` | `5` | Send healing band every N cycles in slow mode |
| `display.slow.rotate_s` | integer in `1..86400` | `30` | Default rotation dwell in slow mode when `rotate_s` is absent |
| `display.device.profile` | string (`turzx-rev-a`) | `turzx-rev-a` | Display protocol profile |
| `display.device.vid` | integer or hex string in `0..0xFFFF` | `0x1a86` | USB Vendor ID |
| `display.device.pid` | integer or hex string in `0..0xFFFF` | `0x5722` | USB Product ID |
| `display.device.serial` | string (trimmed; empty → absent) | absent | Optional exact USB serial filter |
| `display.device.port` | string (trimmed; empty → absent) | absent | Optional explicit serial port path (`/dev/ttyACM0`, `COM3`) |
| `display.device.index` | integer in `0..255` | `0` | Zero-based candidate index when multiple displays match |
| `sensors.fast_s` | number in `0.1..60` | `1` | Fast telemetry poll interval (CPU, GPU, RAM, network) |
| `sensors.storage_s` | number in `0.5..3600` | `10` | Disk usage and temperature poll interval |
| `sensors.procs_s` | number in `0.5..3600` | `3` | Process list poll interval |
| `network.interface` | non-empty string | `auto` | Network interface name or `auto` |
| `night.enabled` | boolean | `false` | Enable scheduled night mode |
| `night.from` | `HH:MM` (24-hour) | `"23:00"` | Night window start (inclusive, local time) |
| `night.to` | `HH:MM` (24-hour) | `"07:00"` | Night window end (exclusive; wraps midnight if `from > to`) |
| `night.mode` | `dim` or `off` | `dim` | Behavior during the night window |
| `night.brightness` | integer in `0..100` | `10` | Brightness used when `night.mode: dim` |
| `away.enabled` | boolean | `true` | Render critical away screen on lock, sleep, or shutdown |
| `away.text` | string (`1..=64` chars) | `"Bye"` | Main text shown on the away screen |
| `away.subtitle` | boolean | `true` | Show subtitle (`screen locked`, `sleeping`, `shutting down`) |
| `alerts.tint.enabled` | boolean | `true` | Enable alert red tint overlay |
| `alerts.tint.temp` | `[low, high]` ascending in `0..150` | `[75, 95]` | Temperature alert thresholds (°C) |
| `alerts.tint.load` | `[low, high]` ascending in `0..100` | `[85, 100]` | Load / memory alert thresholds (%) |
| `alerts.tint.strength` | number in `0..1` | `0.5` | Maximum tint opacity multiplier |
| `alerts.tint.steps` | integer in `1..16` | `6` | Quantization steps for tint level |
| `alerts.tint.style` | `background`, `border`, or `both` | `background` | Where alert tint is drawn |
| `theme.preset` | non-empty string | `default` | Built-in preset (`default`, `nebula`, `ember`) or `themes/<name>.yaml` |
| `theme.colors` | mapping of color name → `#RRGGBB` | empty | Individual palette overrides |
| `theme.scale` | 3 ascending numbers in `0..150` | absent | Override semantic `[white_below, green_until, red_at]` scale |
| `theme.background` | non-empty PNG path | absent | Background image (relative to config dir if not absolute) |
| `theme.logos` | list of up to `2` non-empty PNG paths | absent | Default bottom-corner logos (extra entries warn and are dropped) |
| `hot_reload` | boolean | `true` | Watch config dir and reload live on edits |

When `night.from == night.to`, the schedule is disabled and `kurobe` emits: `config: night: from and to are equal ('<HH:MM>'); schedule disabled`.

### Complete Example (`config.yaml`)

This matches the embedded example at `kurobe/examples/config.yaml`:

```yaml
refresh_s: 1.0
home_page: overview
stay_on_selected: true
peek_s: 30
layout:
  logo_h: 22
display:
  rotate: 90
  brightness: 100
  tile: 2
  merge_gap: 4
  max_block_px: 12800
  refresh_band: 8
  band_budget: 24000
  bulk_px: 6000
  flood_bytes: 2200000
  mode: normal
  tx_budget_bytes: 0
  slow:
    noncritical_s: 10
    band_every: 5
    rotate_s: 30
  device:
    profile: turzx-rev-a
    vid: 0x1a86
    pid: 0x5722
    serial: ""
    port: ""
    index: 0
sensors:
  fast_s: 1.0
  storage_s: 10
  procs_s: 3
network:
  interface: auto
night:
  enabled: false
  from: "23:00"
  to: "07:00"
  mode: dim
  brightness: 10
away:
  enabled: true
  text: "Bye"
  subtitle: true
alerts:
  tint:
    enabled: true
    temp: [75, 95]
    load: [85, 100]
    strength: 0.5
    steps: 6
    style: background
theme:
  preset: default
hot_reload: true
```

## `pages.yaml` Schema

The root must be a mapping containing a non-empty `pages` list. Structural validation is strict: any error rejects the whole `pages.yaml` file and falls back to the built-in example (on startup) or the previous pages (on hot reload).

### Page Fields

| Field | Constraint | Description |
| --- | --- | --- |
| `id` | Unique, `[a-z][a-z0-9_-]*` (max 32 chars); `next` and `prev` are reserved | Page identifier used by `home_page` and `kurobe page <id>` |
| `title` | Required non-empty string (supports `{key}` templates) | Top-left header label |
| `logos` | Optional list of `0..=2` non-empty PNG paths | Overrides `theme.logos` for this page |
| `ring` | Optional mapping | Left-side circular ring gauge |
| `cards` | List of `0..=3` card mappings | Right-side card stack; `sum(h) + 8 * (cards.len() - 1) <= 288` px |

### `ring` Specification

| Field | Constraint / Default | Description |
| --- | --- | --- |
| `segments` | Optional metric list key (e.g. `cpu_threads`, `disk_temps`) | Draws outer radial segments |
| `seg_max` | Number (default `100`) | Upper bound for segment scaling |
| `seg_color` | Optional color name, `heat`, or `spectrum` | Segment color mode |
| `seg_warn`, `seg_crit` | Optional numbers | Fixed-color segment thresholds (orange / red) |
| `arcs` | List of `{value, min?, max?, color?, radius, width}` | Concentric progress arcs (`min=0`, `max=100` or key, `color=heat`, `radius: 1..=200`, `width: 1..=radius`) |
| `legend` | `1..=4` entries of `{icon: square\|dash, text}` | Compact legend below the title |
| `center` | `{label?, big?, big_px?, line1?, line2?}` | Centered text specs (`big_px: 7..=70`, default `28`) |

### Card Kinds (`cards`)

Each card requires `kind` and `h` (`16..=288`) and accepts an optional `title` (`TextSpec`):

- **`main`**: optional `big`, `mid`, `right` (`0..=2` `TextSpec`s), and either `bar` (one bar) or `bars` (`0..=2` bars), never both. Bar fields: `{label?, value, min=0, max=100|key, color=heat}`.
- **`stats`**: required `items` (`1..=4` entries of `{label, text: TextSpec}`), optional `footer: {left?, right?}` where each side is `{text: TextSpec, marker?: down|up}`.
- **`list`**: optional `row_h` (`10..=100`, default `20`). Use either `rows` (`1..=8` inline row templates) or `rows_from` (metric list key) + `row` template + optional `slice: [from, to]` (`from <= to`). Row template accepts optional `label`, `text`, `value` (coloring metric), and `bar` (at least one of `label`, `text`, `bar` required).
- **`spark`**: required `history` (metric history key); optional `big`, `right` (`0..=2` `TextSpec`s), `color` (default `cyan`), and `floor` (number).

### `TextSpec` and Format Grammar

A `TextSpec` is either a plain string scalar or a mapping:

```yaml
big:
  text: "{cpu_load:.0f}%"
  value: cpu_load        # optional metric key for semantic coloring
  color: heat            # optional fixed color name or scale mode
  warn: 75               # optional warning threshold
  crit: 90               # optional critical threshold
```

Format template grammar (`parse_format`):

- `{{` and `}}` emit literal `{` and `}`.
- `{key}` inserts the metric named `key` (matching `[A-Za-z_][A-Za-z0-9_]*`).
- `{key:.Nf}` or `{key:.N}` (single digit `0`–`9`) formats numeric values with `N` decimal places (for example `{cpu_load:.0f}`, `{cpu_clock:.2f}`, `{mem_used:.1}`).
- Malformed braces are emitted literally and never panic.

## Validation Warnings, Fallback, and Hot Reload

Validation warnings follow consistent prefixes on stderr (`kurobe: <warning>`):

- Config field warning: `config: <key>: <reason>; <action>`
  - On startup (`current = None`): `<action>` is `using <default>`.
  - On hot reload (`current = Some`): `<action>` is `keeping <current-value>`.
- Examples:
  - `config: refresh_s: 99 is out of range (0.05..10); using 1`
  - `config: display.tile: 3 does not divide 320 and 480; keeping 2`
  - `config: display.tx_budget_bytes: 512 is below 1024; using 1024`
  - `config: display.device.profile: 'other' is not supported (only turzx-rev-a); using turzx-rev-a`
  - `config: night.from: '25:00' is not a valid time (HH:MM); using 23:00`
  - `config: theme.logos: expected at most 2 entries; using first 2`
- Whole-file fallback:
  - Missing `config.yaml`: `config: <path>: file not found; using built-in defaults` (or `keeping previous configuration` on reload).
  - Missing `pages.yaml`: `pages: <path>: file not found; using built-in example`.
  - Syntax error / non-mapping root: `config: <source>: <error>; using built-in defaults` (or `keeping previous configuration`).
  - Invalid `pages.yaml`: `pages: <source>: <reason>; using built-in example` (or `keeping previous configuration`).

### Hot-Reload Semantics

When `hot_reload: true`, the watcher (`notify`: `inotify` on Linux, `ReadDirectoryChangesW` on Windows) monitors `config.yaml`, `pages.yaml`, `themes/**/*.yaml|yml`, and any `*.png` under the config directory with a **200 ms** debounce:

- A broken YAML file leaves the previous live `Config`, `Pages`, or `Theme` intact.
- An invalid present key in `config.yaml` keeps its current value and warns.
- A **removed** key reverts to its built-in default.
- Changes to `rotate`, `tile`, `merge_gap`, `max_block_px`, `refresh_band`, `band_budget`, `bulk_px`, `mode`, `tx_budget_bytes`, or `slow` call `Transmitter::invalidate()` to force a full refresh. Changes to `brightness` and `flood_bytes` do not invalidate.
- Changes to any `display.device.*` field disconnect and re-discover the display.
- If the currently displayed page id disappears from `pages.yaml`, the daemon switches to `home_page` (or the first page) and redraws immediately.
- Changes to `sensors.*` and `network.interface` apply on the next sensor poll without restart.
