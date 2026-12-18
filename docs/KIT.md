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

More in 0.9: pages. `EditorSpec::pages` names the tabs, drawn as a row of
buttons in `page_tabs`; `widget_page` gives each widget its page
(`ALL_PAGES` for every page) and the current page lives in the scope slot
`page_slot`, so the plugin can read it and switch pages itself. An
instrument can have the track's audio as its input
(`Plugin::instrument_input`: its `process` gets the input in `l` and `r`,
for a sampler that records); `Plugin::busy` keeps the host from letting the
plugin sleep while it plays a preview or records, and `Shared::wake` asks a
CLAP host that let it sleep to process again. `gui::editor::{button, lamp,
knob, label}` draw the kit's own controls for plugins that draw their pages
themselves.

More in 0.12: `gui::window::run_app` runs an editor as a standalone app's
main window (a top-level X11 window with a title, an icon, the window
manager's close button and a fixed size) on the calling thread; the app's
own pages are `Widget::Display`s and its type implements `Plugin` only to
describe the editor (NIRUMASTERLAB's `src/lab`). `Unit::Lufs` shows a
loudness ("-14.0 LUFS"). `NIRUAUDIO_SNAP_PAGE=N` makes `snap` show page N.

More in 0.13: a top-level window (`run_app`) fills whatever size the window
manager gives it, always drawn sharp at the device size. The kit picks the
largest of its scale steps (75 % to 300 %) at which the editor's natural
size fits, else the largest at which `EditorSpec::min_width`/`min_height`
fits, never above a `scale` set in config.toml; with `EditorSpec::layout`
the plugin moves its widgets for the new logical size, without one the
editor is centred on the theme's background. `app_window = "float"` in
config.toml (or the gear menu, "Window: float at its own size") makes the
app a dialog window that NIRUWM floats at its natural size; a NIRUWM rule
`[[rules]] class = "nirumasterlab" floating = true` does the same. Keys
arrive as `gui::keys::KeyEvent` (Unicode text after Shift, Caps Lock, AltGr,
the XKB group, dead keys and Compose, plus the editing keys and Ctrl/Alt);
`Plugin::display_key` gets every key first while no LCD entry, menu or file
browser is open (return true to take it). `gui::textfield` has a one-line
field for displays: `TextEdit` (caret, selection, word moves, clipboard
keys, a maximum length, caret from a mouse x) and `draw_text_field` (glass
look, blinking caret, `FieldState::Warn`/`Error` with a reason line). While
a field is edited the plugin sets `Shared::text_focus` (the window takes the
keyboard focus and the caret blinks). `Shared::set_clipboard` offers text as
CLIPBOARD or PRIMARY to other X apps and `Shared::request_paste` fetches it;
the text arrives at `display_key` as a `KeyEvent` with `paste`.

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
| `engines` | (feature `engines`) Sound engines shared by several plugins: `drone` (NIRUDRONE), `ensemble` (NIRUSOUNDSCAPES' choir, strings, brass and textures), `echo` (NIRUDELAY) and `modfx` (NIRUFX). The drone and the ensemble have `new_dry` for use inside a larger instrument (NIRUDAMB). Since 0.26 also `verb` (NIRUVERB), `tape` (NIRUTAPE), `keys` (NIRUKEYS), `synth` (NIRUSYNTH), and from NIRUDAMB `ambience`, `sampler` and `stretch`; the owners re-export them under their old module names |

`audiotext` keeps audio in a plugin's state as text (deflated 16-bit, base64), and the feature `decoders` adds `audiofile` (WAV, AIFF, FLAC, Ogg Vorbis and MP3, pure Rust).

Standalone apps get their audio and MIDI from `crates/niruio`: JACK
(PipeWire) or ALSA output with device and buffer choice, ALSA sequencer
MIDI input with real port names, hot-plug, reconnection and activity
counters, a lock-free event ring for the audio thread and a WAV recorder, plus `app` (one running app per user, messages) and `clockin` (following MIDI clock).
Libraries are opened at run time.

### The engine changing its own parameters

A plugin whose audio thread moves a parameter itself (a scene morph, a
keyswitch, a program change) calls `Shared::set_from_audio(i, v)`: it is
lock-free, stores the value and marks it, and the CLAP wrapper sends the
marked values to the host as parameter events after the block (VST3 hosts
read the new value when they next ask). Keep the host's last value apart
from the engine's own, so a stale value in a later slice of the same block
changes nothing (see NIRUDAMB's `damb.rs`).

Instruments also get `NoteKind::Pressure` (channel aftertouch),
`NoteKind::PolyPressure` and `NoteKind::Program` (program change), from
CLAP MIDI and the VST3 controller slots. A standalone app asks its window
for full screen with `Shared::fullscreen_request` (2 on, 1 off).

### Hardware knobs K1 to K8

`Plugin::hw_knobs()` names up to eight parameters (`hw::knob(param,
"Label")`, labels of at most ten characters) that CC 70 to 77 move on any
channel, with no MIDI learn (`niruaudio::hw`). `Instance::process_full`
takes those CCs out of the notes and moves the parameter at its sample
with soft takeover (a knob catches the value before it moves it; a change
from elsewhere lets go of it), through `set_from_audio`, so the host
records it. A standalone app built on `niruapp` gets the same through
`hw::BlockKnobs`. The editor draws the K tag on each such `Widget::Knob`
(lit while it moves, an arrow while it waits); a plugin that draws its
controls in its own displays draws `hw::draw_tag` itself and adds
`shared.hw.look()` to its display look. `hw::check` (a test in each
plugin) makes sure every K is shown. A plugin with its own MIDI learn
returns true from `hw_knob_taken` for the CCs learn holds. A plugin with
knobs has a note input (`plugin::note_input`) and no LV2 build.

`ParamInfo::legacy(v)`: the value a project state saved before the
parameter existed gets (where the new default would change how an old
project sounds); presets and `load_session` take the default.

## The preset browser

Every plugin gets the same preset browser in the LCD; a plugin does nothing
to have it, but good names, categories, description comments and tags make
it work well.

- **Menu.** A click on the LCD opens it. A bank of more than 48 presets in
  more than 3 categories opens on a front page: Search, Add to (or Remove
  from) favorites, the favorites (inline up to 5, else a Favorites
  submenu), Recent, Tags, All presets and the categories. A bank of 17 to
  48 presets shows its presets under category headers with Search, the
  favorite entry, the favorites and Recent above them (Tags too from 25
  presets). A bank of 16 or fewer shows only its presets, with the
  favorites above them when there are any and the favorite entry at the
  bottom. Long menus scroll with the wheel; menus use logical pixels and
  scale with the editor (75 to 200 %).
- **Search.** The Search entry, the `/` key or typing while the preset menu
  is open puts `FIND:` in the LCD. The menu shows the hits as you type:
  every word must be found (case does not matter) in the name, the
  category, the tags or the description comment, and presets whose name
  has every word come first. Enter loads the selected hit (the first one
  unless the arrow keys or the mouse chose another), Escape closes. Keys
  reach the editor only when the host lets the plugin window take the
  focus; without keys the menu still lists every preset under the search
  and works with the mouse.
- **Keys.** With the editor focused: Up, Down, Page Up, Page Down, Home and
  End move in an open menu, Enter picks, Right opens a submenu, Left goes
  back, Escape closes. With no menu open the arrow keys step through
  presets like the LCD arrows.
- **Favorites.** The star at the right of the LCD (or the menu entry) marks
  the current preset. Favorites are kept per plugin in
  `$XDG_CONFIG_HOME/nirux-audio/favorites/<slug>.txt` (or
  `~/.config/...`), one preset name per line, factory or user presets,
  written atomically. Deleting a user preset removes it from the
  favorites.
- **Recent.** The last 8 presets picked in the menu or the search (not the
  arrow steps) are kept in `$XDG_CONFIG_HOME/nirux-audio/recent/<slug>.txt`.
- **Tags.** The Tags page lists the tags in use with their counts, grouped
  as Sound, Style and More tags; a tag lists its presets across categories.
- **Arrows.** The LCD arrows (and the wheel over the LCD) step through the
  list you browsed last, wrapping around: in a large bank the current
  preset's category, or the favorites, a tag or the hits of a search when
  the preset was picked there, or every preset after a pick in All
  presets. A small bank steps through every preset as before. Shift and an
  arrow always step through every preset. The line under the preset name
  shows the category or the list and the position in it ("DOOM  3/8",
  "FAVORITES  2/5").

### Tags in a preset file

A preset may have a `tags` header field, words or short phrases separated
by commas (a TOML array of strings works too):

```toml
# A slow, heavy bass that opens like a gate.
name = "Iron Gate"
category = "Bass"
tags = "bass, doom, sweep"
```

Without the field (every older preset) tags are derived from the category,
the name and the description comment: sounds (bass, lead, pad, keys,
piano, organ, bell, drone, choir, strings, brass, arp, sequence, sweep,
pulse, perc, fx) and styles (doom, goth, ambient, industrial, noir, pagan,
ritual, sid, retro, lofi, cinematic, dungeon). Words that describe
synthesis more often than a sound (sub, pulse, hum, bowed, noise, voice,
chip) count only in the category and the name, so "a sub oscillator" in a
comment does not make a bass. A given `tags` field replaces the derived
tags. A user preset saved in the editor gets the tags of the preset it was
made from. Presets and projects without the field load as before.

## Editor widgets

`Group`, `Knob`, `Switch` (one button per choice), `Toggle`, `Vu` (input or
output), `Reduction` (gain reduction lamps), `Reels`, `Display` (drawn by the
plugin: `Plugin::draw_display` for what moves, `draw_display_background`
once for the screen and grid, `display_look` to say when to redraw; data from
the audio thread goes through `Shared::scope`) and `File` (a file chosen in the file browser, below, stored as its absolute
path in a `Plugin::strings` slot; the plugin's library is
`~/.local/share/nirux-audio/<library>/`). The header (logo,
LCD, A/B, SAVE, the gear menu) is always there. Coordinates are logical
pixels; the editor scales them.

## The file browser

Every `Widget::File` opens the kit's file browser (`gui::filebrowser`, its
logic in `filebrowse`) over the editor, below the header. A plugin does
nothing to have it; it gets:

- Places: the widget's library, then the user's places from
  `$XDG_CONFIG_HOME/nirux-audio/places.toml` (shared by all plugins; without
  the file the defaults that exist: `~/Music/Drum-machines`, `~/Music`,
  `~/Downloads`, `~/Hämtningar`, `~/`), Favourites and Recent
  (`$XDG_CONFIG_HOME/nirux-audio/browser/favourites.txt` and `recent.txt`,
  one absolute path per line, shared) and the widget's `link`. The last
  folder of each plugin and slot is kept in `browser/last-folders.txt`.
- A listing of folders and the widget's `exts` (and zip archives) read on a
  worker thread, a virtual list, a filter, a recursive search on a worker
  thread (cancelable, at most 2000 hits), headers (length, rate, channels)
  of WAV, AIFF, FLAC and Ogg read lazily on a worker thread and cached, and
  sorting by name (numbers by value), length, size or date.
- Auto preview through `Shared::request_preview`, LOAD (the absolute path
  goes into the slot), COPY TO LIBRARY and zip import (`files::import`).

The places file:

```toml
[[place]]
name = "Drum machines"
path = "~/Music/Drum-machines"
```

One `[[place]]` table per place, in the order shown; `path` may start with
`~/`; a place without `name` is named after its folder; unknown keys and
tables are ignored; a missing folder is shown dimmed and kept. The browser
writes the whole file (atomically) when places are added, renamed, moved or
removed, and reads it again when it changes on disk.

A plugin that draws its own controls opens the browser with
`Shared::request_folder(slot, start)` (a folder for the slot: USE THIS
FOLDER, files can be heard) or `Shared::request_browse(BrowseRequest {
slot, start, exts, folders, title, key })` (a file with one of `exts`, and
with `folders` a folder too; `key` names the remembered last folder). The
editor picks the request up on its next frame. NIRUBEAT's MAKE KIT FROM
FOLDER uses the first, NIRUDRUMS' PLACES... the second. For pictures,
`snap` takes the menu `browser` (the first file field) or `folder` (the
folder picker) and shows a made-up collection of generated sounds.

## NIRU SYNC (the apps)

`niruio::sync` keeps one shared timeline between the standalone apps:
`beat(t) = anchor_beat + (t - anchor_ns) * tempo / 60e9` on
CLOCK_MONOTONIC, with the play state. Every app computes its beat from
that formula, so nothing is streamed: only changes and heartbeats travel.

- **Messages.** 112-byte UDP datagrams (`NSY1`, Hello, Bye, Ping, Pong)
  carry the timeline, a version (a Lamport counter, the writer's id on a
  tie) and the sender's age. The newest version wins everywhere, so the
  last tempo or PLAY made in any app wins.
- **Finding each other.** Locally: a `<port>.peer` file per app in
  `$XDG_RUNTIME_DIR/nirux-audio-sync/` (0700) and a random token file that
  every local packet must carry; sockets bind to 127.0.0.1. LAN (opt-in):
  multicast 239.255.73.77:47677, TTL 1, with ping and pong for the clock
  offset between the machines (the lowest round trip of eight).
- **Leader.** An app following MIDI clock leads, else the oldest, else
  the lowest id. Heartbeat 100 ms, a peer is gone after 700 ms; a new app
  listens 300 ms before it may lead.
- **No jumps.** PLAY anchors beat 0 and tempo changes anchor the new
  tempo 50 ms ahead (`START_LEAD_NS`), so every app switches at the same
  instant. The audio thread reads the timeline through a seqlock
  (`sync::Shared`) and a `Follower`: a DLL (0.5 Hz) on the audio
  callback's clock gives the time each block is heard (plus the output
  latency); the follower slews at most 3 % over 0.5 s to stay on the
  timeline and jumps only past 80 ms.
- **MIDI clock out** (`niruio::clockout`): a thread with absolute
  `clock_nanosleep` sends 24 ticks per beat, Start before tick 0,
  Continue when it starts mid-song, Stop, early by the audio latency plus
  one block. A new leader takes over the ticks without a Start.
- **In an app.** `niruio::syncapp::AppSync` holds the sync, the clock out
  and the status line; `niruapp` and the NIRUDAMB host use it. Under sync
  the block's `Transport` always has `beats` (the timeline runs while
  stopped), `playing` is the group's play state and the tempo is the
  group's. `AppPlugin::app_tempo_param` names the parameter that sets the
  group's tempo (NIRUPULSE, NIRU 4T DARKNESS); without it the app follows
  only.
- **Tests.** `crates/niruio/tests/sync_two_apps.rs` runs two child
  processes with a private sync directory: following, the last tempo
  winning, PLAY at beat 0, the phase between them (median 2 to 11 µs,
  worst 26 µs on othala) and the leader quitting without a jump.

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
`cargo run -p NAME --example snap -- THEME out.png [SCALE] [MENU]`
in at least niru-noir, niru-carl-larsson (light) and niru-nord, and look at
the pictures. MENU is `presets`, `settings` or a page of the preset browser:
`all`, `tags`, `tag:doom`, `category:Bass`, `search:doom bass`, `favorites`
or `recent` (the last two fill the lists in memory and write nothing), or
`browser` and `folder` for the file browser (a made-up collection of
generated sounds, nothing written).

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

Data words the editor changes go through `Shared::data_edit`: an undo
step and the host's "project changed" (CLAP `mark_dirty`, VST3
`setDirty`), and `Shared::modified` (the LCD's `*`) stays true until a
preset is loaded or saved (`Shared::mark_preset`). A word the plugin sets
itself on the audio thread that the user would want saved (a MIDI learn)
calls `Shared::mark_dirty_rt`: lock-free; CLAP asks for a main-thread call
after the block, VST3 passes it on from the controller's next main-thread
call (the editor's timer, `getParamNormalized`, `setParamNormalized`).
LV2 builds carry no data words (the wrapper has no state extension: only
control ports, which the host tracks itself), so there is nothing to mark.

MIDI: CC 120 (All Sound Off) arrives as `NoteKind::AllOff { sound: true }`
and CC 123 (All Notes Off) as `NoteKind::AllOff { sound: false }`. A
plugin that can stop its tails at once does so for `sound: true`; others
match `AllOff { .. }` and treat both alike.

More in 0.14: a top-level window takes files dropped from a file
manager (XDND version 5, `text/uri-list`): `Shared::take_drops` gives
the absolute paths and where they were dropped (logical pixels), and
`Shared::drag_over` is true while files are dragged over the window so a
drop zone can light up. `gui::xdnd::send_files` is a small drag source for
tests. `Plugin::frame_rate` asks for frames at a rate (a smooth playhead);
the window paces them, capped at the display's refresh rate from RandR
(`NIRUAUDIO_FPS` overrides it), and goes back to its own pace at 0. An
`EditorSpec::page_tabs` of zero width hides the kit's tab row for a plugin
that draws its own tabs in a display. `EditorSpec::logo` (0.26) is the
name the header shows when it differs from `PluginInfo::name`, which also
names the bundles and so has no spaces (NIRU4TDARKNESS shows "NIRU 4T
DARKNESS").

A display can have an overlay (a playhead): `Plugin::draw_display_overlay`
draws it over the display's cached content and returns the rectangles it
covered, and `Plugin::display_overlay_look` says when it moved. When only
the overlay's look changes, the kit restores those rectangles from the
cache and draws the overlay again, so a moving playhead costs two thin
strips instead of the whole display.
