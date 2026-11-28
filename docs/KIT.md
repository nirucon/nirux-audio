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
6. Add the slug to `PLUGINS` in `xtask/src/main.rs` and to `PLUGINS` in
   `uninstall.sh`, and copy `examples/snap.rs` from another plugin.

Instruments: `kind()` returns `PluginKind::Instrument` (no audio input, a
note input in CLAP and VST3); notes arrive in `Context::notes` with sample
offsets (`NoteKind::On/Off/Choke/Bend/Cc/AllOff`), already split with the
block. `aux_outputs()` names extra stereo outputs that the host can enable
(a drum machine's separate outputs); implement `process_aux` to fill them.
`data_len()` gives lock-free 32-bit words in `Shared::data`, saved with the
project and in presets (`data = "hex"` in a preset file), for patterns and
similar; `display_mouse` makes a `Widget::Display` interactive (clicks,
drags, wheel). Instruments and plugins with extra outputs are CLAP and VST3
only.

More in 0.5: `sidechain()` gives an effect a stereo sidechain input
(`Context::sidechain`, CLAP and VST3); `note_names()` names MIDI keys for
the host's MIDI editor (CLAP note names) and as a REAPER note-name file that
the installer puts in REAPER's MIDINoteNames folder; `Shared::request_text`
opens the LCD for typing into a text slot (Enter stores, Escape cancels);
`ParamInfo::help("...")` is a short line shown in the LCD when the mouse
rests on a control (keep it under about 40 characters); menus open upward
when there is no room below; the LV2 UI shares the plugin's state when the
host offers instance access, so displays work there too;
`Shared::track_name` is the host's name for the track.

Other hooks: `latency` and `needs_restart` (the host restarts the plugin when
its latency must change), `tail_samples`, `self_noise`, `lv2()` (false for
plugins that load files), `Context::transport` (tempo, song position,
offline rendering). Parameters have units (dB, %, Hz, ms), skew, and can show
"Off" at one end.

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
output), `Reduction` (gain reduction lamps), `Reels`, `Display` (drawn by the
plugin: `Plugin::draw_display` for what moves, `draw_display_background`
once for the screen and grid, `display_look` to say when to redraw; data from
the audio thread goes through `Shared::scope`) and `File` (a library under
`~/.local/share/nirux-audio/<library>/` with import of files and zip archives,
stored in a `Plugin::strings` slot). The header (logo,
LCD, A/B, SAVE, the gear menu) is always there. Coordinates are logical
pixels; the editor scales them.

## Rules

- The audio thread never allocates or locks (the editor queue is `try_lock`).
- The editor draws only what changed, and nothing when idle or closed.
- Report latency honestly; prefer designs with none.
- Every plugin passes `cargo test`, clap-validator and `xtask hosttest`.

## Building a plugin well (the house rules)

**Sound.** Each plugin must be clearly better than "good enough" for dark,
heavy music (doom, death, dark ambient, death industrial, ritual
percussion) and still sound right on ordinary material. Presets must be
audibly distinct out of the box, named and categorised by use, and tuned
by measurement (level, spectrum, decay) as well as by design. A preset file
starts with a one-line `#` comment that says what it is for.

**CPU.** No allocation, locking, I/O or logging in `process`. Smooth every
parameter that would click. Report latency (`Plugin::latency`) and tails
(`Plugin::tail_samples`) honestly. Measure the cost in a release test (see
NIRUTAPE's `cost_is_low`) and keep a normal instance under about 2 % of one
core at 48 kHz (heavy convolution or neural models may cost more, but say so).
Return silence for silence (the host may put the plugin to sleep) unless the
plugin has a tail.

**Editor.** Use the kit widgets; draw custom displays with `Widget::Display`
and `Plugin::draw_display`, keeping `display_look` cheap and changing only
when the picture changes. Layouts are 820 x 480 logical pixels unless a
plugin truly needs more (then at most 980 x 560). Follow NIRUTAPE: group
frames, big knobs for the main controls, switches for modes, the theme's
palette only (`Palette` fields), labels in English, no text overlapping at
100 % scale. Check every layout with
`cargo run -p NAME --example snap -- THEME out.png [SCALE] [presets|settings]`
in at least niru-noir, niru-carl-larsson (light) and niru-nord, and look at
the pictures.

**Tests.** `cargo test -p NAME --release` covers: silence in gives silence
out (or a decaying tail), stability at 44.1 to 192 kHz with extreme settings,
no NaN or runaway level, each mode doing what it claims (measure it), every
factory preset loading with known keys, every parameter used by the editor,
and the cost. `cargo clippy -p NAME --release --all-targets -- -D warnings`
and `cargo fmt` must be clean.

Controls a plugin draws itself inside a display get hover help too: implement
`Plugin::display_help(id, x, y, rect, shared)` and return one short line for
the spot under the mouse (under 40 characters, plain English).

A parameter that is a setting about the project rather than the sound (a
genre, a song key) is marked `.keep()`: choosing a preset in the editor
leaves it as it is. Loading a project still restores it.

A plugin whose presets carry data words it does not want replaced when a
preset is chosen (NIRUBEAT: a kit is sounds, patterns load from their own
menu) returns false from `Plugin::presets_load_data()`.
