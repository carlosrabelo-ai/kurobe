# Theming, Palettes, and Alert Tint

This guide explains how `kurobe` loads theme presets and overrides, maps metric values onto semantic and spectrum colours, places background and logo PNG assets, and renders the alert tint overlay.

## Theme Colours and Built-In Presets

Every theme defines 12 named RGB colours (`#RRGGBB`, parsed strictly as `#` followed by 6 ASCII hexadecimal digits). Three presets are embedded in the binary under `kurobe/assets/themes/`:

| Colour | `default` | `nebula` | `ember` |
| --- | --- | --- | --- |
| `white` | `#f5f5f5` | *(inherits `#f5f5f5`)* | *(inherits `#f5f5f5`)* |
| `dim` | `#8a8a99` | *(inherits `#8a8a99`)* | *(inherits `#8a8a99`)* |
| `cyan` | `#00d7ff` | `#7af7ff` | *(inherits `#00d7ff`)* |
| `blue` | `#5f87ff` | `#8b9dff` | *(inherits `#5f87ff`)* |
| `green` | `#5fdf5f` | `#7affb0` | *(inherits `#5fdf5f`)* |
| `yellow` | `#ffd75f` | *(inherits `#ffd75f`)* | `#ffd166` |
| `orange` | `#ffaf00` | *(inherits `#ffaf00`)* | `#ff9a3c` |
| `magenta` | `#ff5fff` | `#ff7ae0` | *(inherits `#ff5fff`)* |
| `red` | `#ff5f5f` | *(inherits `#ff5f5f`)* | `#ff4d3c` |
| `panel` | `#14141f` | `#1a1230` | `#241410` |
| `border` | `#2e2e44` | `#3a2a5e` | `#5a3122` |
| `bg` | `#0a0a12` | `#0d0618` | `#120a06` |

All three built-in presets define `scale: [50, 60, 100]`.

## Preset Resolution and Override Precedence

`load_theme` resolves values in this exact order (later steps override earlier ones):

1. Built-in `Theme::default()` colours and `scale: [50, 60, 100]`.
2. User preset file at `<config-dir>/themes/<preset>.yaml` if it exists; otherwise the embedded preset matching `default`, `nebula`, or `ember`.
3. `theme.colors` entries in `config.yaml` (unknown colour names warn and are ignored; invalid `#RRGGBB` strings warn and keep the current colour).
4. `theme.scale` in `config.yaml` (if set and valid).

A user file named `themes/default.yaml`, `themes/nebula.yaml`, or `themes/ember.yaml` overrides the built-in preset with the same name.

Failure behavior:

- **Missing preset** (`not found; using default`): falls back to the default theme.
- **Unreadable or invalid preset YAML** (`could not be loaded (...); using default` on startup): during hot reload, `Reloader` retains the previous live `Theme` and rewrites the warning suffix to `; keeping previous configuration`.

## Semantic Scale and Spectrum Colour Rules

### Semantic `scale: [white_below, green_until, red_at]`

`scale` requires three strictly ascending numbers in `0..150` (default `[50, 60, 100]`). `scale_color(scale, value, theme)` evaluates:

- `value < scale[0]` → `theme.colors.white`
- `scale[0] <= value <= scale[1]` → `theme.colors.green`
- `value >= scale[2]` → `theme.colors.red`
- Between `scale[1]` and `scale[2]`, let `t = (value - scale[1]) / (scale[2] - scale[1])`:
  - `t < 1/3`: linear RGB interpolation `green → yellow` (`t * 3`)
  - `1/3 <= t < 2/3`: linear RGB interpolation `yellow → orange` (`(t - 1/3) * 3`)
  - `t >= 2/3`: linear RGB interpolation `orange → red` (`(t - 2/3) * 3`)

### Continuous Spectrum

`spectrum_color(t, theme)` clamps `t` to `[0, 1]` and interpolates across four equal bands:

- `0.00..=0.25`: `cyan → green`
- `0.25..=0.50`: `green → yellow`
- `0.50..=0.75`: `yellow → orange`
- `0.75..=1.00`: `orange → red`

`heat_color(value, min, max, theme)` normalizes `t = clamp((value - min) / (max - min), 0, 1)` and feeds it to `spectrum_color`.

### Widget Colour Selection

| Element | `heat` | `spectrum` | Fixed Palette Name |
| --- | --- | --- | --- |
| Bars (`bar_color`) | `scale_color(theme.scale, value)` | `heat_color(value, min, max)` | Named colour (fallback `white`) |
| Arcs (`arc_color`) | `heat_color(value, min, max)` | `heat_color(value, min, max)` | Named colour (fallback `white`) |
| Ring segments (`segment_color`) | `spectrum_color(clamp(value / seg_max))` | `spectrum_color(clamp(value / seg_max))` | `red` if `>= seg_crit`, `orange` if `>= seg_warn`, else named colour |

## Background and Logo Assets

Image assets are configured in `config.yaml` (`theme.background`, `theme.logos`) or overridden per page (`page.logos`). Relative paths resolve against `--config-dir` (or the platform default config directory). Only PNG files are supported and decoded once through `ImageCache`; unreadable files emit `render: failed to read png <path>: <cause>` and are cached as absent until reload.

- **Background (`theme.background`)**: rendered onto the `480×320` logical canvas using nearest-neighbour cover scaling and centre cropping so the full canvas is filled without distortion.
- **Logos (`theme.logos` / `page.logos`, 0..=2 entries)**: scaled proportionally to height `layout.logo_h` (range `4..=64`, default `22` px) using nearest-neighbour sampling and blended into the bottom corners:
  - First logo: bottom-left at `(x = 8, y = 312 - h)`
  - Second logo: bottom-right aligned against `x = 232` at `(x = 232 - w, y = 312 - h)`

Both the normal page renderer and the away screen reuse this background/logo pipeline (the away screen does not draw alert tint).

## Alert Tint

`alerts.tint` overlays a translucent red warning wash (`rgba(255, 0, 0, alpha)`) when thermal or load metrics approach configured limits. See [CONFIGURATION.md](CONFIGURATION.md) for YAML keys and defaults.

### Monitored Readings and Severity

Each reading contributes `clamp((value - low) / (high - low), 0, 1)` (or `0` when `high <= low`). Severity is the maximum across all present readings:

- Compared against `alerts.tint.temp` (default `[75, 95]` °C): `cpu.temp_c`, `cpu.temp_max_c`, `gpu.temp_c`
- Compared against `alerts.tint.load` (default `[85, 100]` %): `cpu.load_pct`, `gpu.load_pct`, `memory.pct`

### Asymmetric Smoothing and Quantization

`AlertTinter::update(snapshot, cfg, dt_s)` smooths severity with faster attack than decay:

- Rising (`target > level`): `level += (target - level) * min(dt_s / 0.5, 1.0)` (0.5 s attack time constant)
- Falling (`target <= level`): `level += (target - level) * min(dt_s / 5.0, 1.0)` (5.0 s decay time constant)

To avoid unnecessary dirty rectangles on tiny fluctuations, `level` is quantized into `steps` discrete levels (range `1..=16`, default `6`):

```text
quantized = round(level * steps) / steps
alpha     = clamp(strength * quantized, 0.0, 1.0)
```

When `alerts.tint.enabled` is `false`, `level`, `quantized`, and `alpha` reset to `0`.

### Tint Styles

| Style | Rendering |
| --- | --- |
| `background` | Full `480×320` translucent red fill over the background (behind ring/cards) |
| `border` | Translucent red **4 px** border around all four edges of the `480×320` canvas |
| `both` | Full background fill plus the **4 px** outer border |
