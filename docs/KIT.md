# The niruaudio kit

Every NIRUX audio plugin is built on `crates/niruaudio`, so all of them look,
sound and behave as one family. A plugin crate contains only what makes it
different.

## A new plugin

1. `plugins/NAME/` with `crate-type = ["cdylib", "rlib"]` and a dependency on
   `niruaudio`.
2. A parameter table (`&'static [ParamInfo]`). The position of a row is its id
   in CLAP, VST3 and LV2: **append only**, never reorder or remove a row after
   a release.
3. A type implementing `niruaudio::plugin::Plugin`: `info()` (names, a new
   CLAP id, a new random VST3 class id, an LV2 URI), `params()`,
   `factory_presets()`, `editor()`, `new`, `reset`, `process`.
4. Presets as text files in the preset format (see `preset.rs`), included
   with `include_str!`.
5. `niruaudio::export_plugin!(Type);` at the end of `lib.rs`.
6. Add the plugin to `PLUGINS`, `ttl_for`, `name_for`, `hosttest` and `snap` in
   `xtask/src/main.rs`, and to `PLUGINS` in `uninstall.sh`.

## What the kit gives a plugin

| Module | Contents |
| --- | --- |
| `param` | Parameters: ranges, skew, choices, toggles, formatting and parsing |
| `shared` | Values and meters shared lock-free by the audio thread, the editor and the host |
| `plugin` | The `Plugin` trait and `Instance`: sample-accurate automation, mono/stereo, meters, sleep on silence |
| `preset` | The preset and state format, user presets on disk |
| `dsp` | Ramps, biquads, one-poles, noise, denormal protection, 2x/4x oversampling |
| `gui` | The NIRUX editor: theme, drawing, controls, menus, the X11 window |
| `wrap` | CLAP, VST3 (single component) and LV2 (with an X11 UI and generated Turtle) |

## Editor widgets

`Group`, `Knob`, `Switch` (one button per choice), `Toggle`, `Vu` (input or
output), `Reduction` (gain reduction lamps) and `Reels`. The header (logo,
LCD, A/B, SAVE, the gear menu) is always there. Coordinates are logical
pixels; the editor scales them.

## Rules

- The audio thread never allocates or locks (the editor queue is `try_lock`).
- The editor draws only what changed, and nothing when idle or closed.
- Report latency honestly; prefer designs with none.
- Every plugin passes `cargo test`, clap-validator and `xtask hosttest`.
