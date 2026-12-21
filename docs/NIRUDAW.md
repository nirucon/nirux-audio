# NIRUDAW

NIRUDAW is the lean DAW of NIRUX AUDIO. It records, edits, mixes and plays
live with the NIRUX AUDIO instruments and effects, and nothing else: every
plugin runs inside NIRUDAW itself, so there is no plugin scanning, no
bridging and no third-party plugin to crash it. When you need more, export
the project to REAPER (`.RPP`) with the same plugins.

![NIRUDAW, the Record view](screenshots/nirudaw-record.png)

## Start

Start NIRUDAW from the launcher, or run `nirudaw`. The first time, it asks
for one thing only: the audio device. The computer alone works (its own
sound card with a safe buffer); a USB interface (Behringer UMC1820,
Focusrite, Avid Mbox and others) gives more inputs and outputs. A Bluetooth
headset works for listening, with a warning: recording will not line up and
live playing lags.

NIRUDAW is two programs: the **engine**, which plays the sound, and the
**window** you work in. If the window crashes, the sound goes on and the
window comes back by itself within a second. Closing the window saves an
autosave and stops the engine.

## Projects

A project is a folder in `~/Music/NIRUDAW/<name>/`:

| Path | What |
| --- | --- |
| `project.json` | the project (plain JSON) |
| `autosave.json` | written a minute after a change; offered when it is newer than the project |
| `versions/` | a copy at every save (the last 50) |
| `media/` | recordings (32-bit float WAV) and imported audio |
| `live/` | Live recordings, one folder per take |
| `export/` | exported mixes and stems |
| `<name>.RPP` | the REAPER project, when exported |

Every change can be undone (`Ctrl+Z`) and redone (`Ctrl+Shift+Z`): edits,
mixing, plugin settings, automation. A fader drag or a knob turn is one
step.

New projects start from a template:

- **Empty**.
- **One synth and one audio track**: NIRUSYNTH on an instrument track and
  an audio track on input 1.
- **ENSAMVERK**: four instrument tracks (DRONE with NIRUDRONE, MELODY with
  NIRUSVARTSYNTH, PULSE with NIRUPULSE, TEXTURE with NIRUSOUNDSCAPES), four
  send busses (ROOM, a big dark reverb; TAPE, a tape echo; GRID, a digital
  echo; DIRT, distortion), and the parts INTRO, BUILD, CORE and DECAY, ready
  for the Live view. It starts as a sketch you can play at once: a long
  low D on the drone with a slowly breathing mod wheel, a chord texture
  from bar 5, a slow procession on the pulse through BUILD and CORE, a
  melody in CORE, and two lanes that swell the drone in and fade the
  texture up and away.

## The four views

`F1` to `F4` switch views everywhere (and the tabs at the top left). The
top bar always has the transport, the position (bars and beats, or minutes
and seconds in free time), the tempo and meter, and the device; the line at
the bottom shows hints for what you are doing, messages, and errors in red.
Press `?` in any view for a card with every key of that view and the keys
that work everywhere; any key or click closes it.

- **Record (F1)**: tracks at the left (name, arm, input monitoring, mute,
  solo, the automation lanes, input, meter; rest the mouse on a button and
  it says what it does and its key), the timeline at the right with the ruler, the song
  parts, markers, loop and punch, and the clips: notes in MIDI clips,
  waveforms in audio clips. Select, move (also to another track), trim the
  edges, fade, change a clip's gain with its top line, split (`S`), join,
  duplicate. Double-click a clip, or press `E`, to edit it in the bottom
  half. Drop audio files from the file manager onto a track to import them.
  Automation lanes open under each track: volume, pan, sends and any plugin
  parameter.
- **Edit (F2)**: the piano roll of the MIDI clip, or the audio clip editor.
  In Record it is the bottom half; `F2` gives it the whole window. With no
  clip chosen, `F2` opens the selected clip, else the selected track's clip
  under the play position, else the song's.
- **Mix (F3)**: a strip per track: input gain, the instrument and the
  effects (double-click a slot for the plugin's own window), sends (before
  or after the fader), pan, fader, mute, solo, phase and meters; the busses
  after the tracks; the master with loudness (momentary, short term,
  integrated), true peak, a limiter with a ceiling, and Export.
- **Live (F4)**: the stage view: the part playing in very large type, the
  next part and when the change comes, bar and beat, time, tempo, CPU and
  dropouts, and the parts as big tiles.

Settings, projects, export and the plugin list slide over the view inside
the window. Nothing pops up while you work.

Any view can have its own window (`Ctrl+Shift+D`, or the small arrow on its
tab), for example Mix on a second screen. NIRUDAW remembers where the
windows were for each screen setup; when a screen goes away, its windows
come back into the main window.

## Recording

Arm a track (`R`, or its arm button) and press `Ctrl+R`. The click (`C`)
and a count-in of one or two bars (`Shift+C`) can go to the main outputs or
to a headphone pair (Settings, the device). With pre-roll (`Ctrl+Alt+C`) the
count-in plays the song as well, so you hear where you come in. Punch in and out record only
inside the punch range. With the loop on (`L`) and loop takes on, every
pass becomes a take; a clip with more than one take shows `T2/3`, and you
pick the take you want.

Audio is written as 32-bit float WAV while it records, in a way that
survives a crash or a power cut. Recordings are moved back by the
interface's round trip latency, so they line up with what you heard: the
latency NIRUDAW measured with a cable (Settings, the device, one step in),
or the one the audio system reports.

MIDI from every keyboard goes to the armed instrument tracks, or to the
selected instrument track. **Always capture**: NIRUDAW keeps what you
played even when nothing records; `Shift+R` makes a clip of the last
phrase on that track, where you played it.

Starting to play in the middle of a clip starts the notes that are held
there, with the controllers and pitch bend they had (a drone note that
began bars earlier sounds at once). The same goes for loops, jumps,
Live part changes and exports of a range.

## Editing notes

The piano roll is made for the keyboard:

| Key | What |
| --- | --- |
| Arrows | move the selected notes by the grid and by semitones (Shift: by a bar, an octave) |
| `Alt+Left` / `Alt+Right` | shorter, longer |
| `Ctrl+Up` / `Ctrl+Down` | velocity |
| `Q` / `Shift+Q` | quantize / the quantize strip (grid, strength, ends, humanize) |
| `H` | humanize |
| `G` | legato |
| `S` / `J` | split at the play position / join |
| `Ctrl+D`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | duplicate, copy, cut, paste at the play position |
| `1` to `7`, `T` | grid, triplets |
| `D` | draw mode |
| `K` | scale lock |
| `Tab` | the next note (you hear it) |
| `Delete` | delete |

With the mouse: click to select (Shift adds), drag to move (Alt copies),
drag an edge to change the length, double-click to draw or delete, drag on
empty space to select many. The header has the key and scale (major, minor,
the modes, harmonic minor, phrygian dominant, whole tone and more): the
rows of the scale are shaded, and LOCK keeps drawn and moved notes in the
scale. GHOSTS shows the other tracks' notes dimmed.

The lanes under the notes draw velocity, the mod wheel, pitch bend, the
knobs K1 to K8 (named after the instrument's own knobs) and aftertouch:
drag to draw, Shift+drag for a straight line, right-drag to erase.

Audio clips show the waveform with handles for the start, the end, the
fades and the gain.

## Mixing and automation

Each track has a fader, pan, mute, solo and phase, sends to busses, and
plugin slots. Busses take sends and tracks; the master has a limiter (on by
default, ceiling adjustable) and loudness and true peak meters.

Automation plays volume, pan, sends and every plugin parameter. Draw it in
the lanes under a track in the Record view, or **write it while it plays**
with AUTO in the top bar:

- **TOUCH** writes while your hand is on a control, and the old automation
  comes back when you let go. A hardware knob or fader counts as let go
  after half a second without a move.
- **LATCH** writes from the first move until you stop.

What you move is written: the faders, pans and sends on screen or on a
nanoKONTROL2, the knobs in a plugin's own window, and the knobs K1 to K8
and the mod wheel of a keyboard such as the MPK mini 3 (these go into the
controller lanes of the instrument track's MIDI clip, where the Edit view
shows them, and a new clip is made where there is none). Everything
written in one play is one undo step.

## Export

`Ctrl+E` opens Export:

- **Mix**: the whole project, or **Region**: the loop or a part.
- **Stems**: one file per track and per bus, each with its own reverb and
  echo tails.
- **Format**: WAV 24-bit, WAV 32-bit float or FLAC 24-bit.
- **Loudness**: as it is, or normalized to an integrated loudness (for
  example -14 LUFS), never above -1 dB true peak.

Files go to the project's `export/` folder. MP3 is not offered: there is
no MP3 encoder of good enough quality that NIRUX AUDIO can build in.

**REAPER**: Export > REAPER PROJECT (.RPP) writes `<name>.RPP` into the project folder:
tracks, busses and sends, volume, pan, mute and solo, the audio and MIDI
items, tempo and meter, markers, the parts as regions, and each plugin as
the same NIRUX AUDIO CLAP plugin. Automation and the master limiter are
not carried over; REAPER may open a plugin with its default settings.

## Live

The Live view plays the project's **parts** (made in the Record view's
parts lane). A part with HOLD repeats until you go on; the change then
happens at the next bar line, at the part's end, or at once with a short
crossfade, as the part says.

| Key | What |
| --- | --- |
| `Space` | play, stop |
| `Right`, `PgDn` | next part |
| `Left`, `PgUp` | previous part |
| `1` to `9` | that part |
| `Enter` | go now |
| `H` | hold on or off |
| `R` | Live recording on or off |
| `F3`, `Ctrl+Escape` | panic: every note off |

**Live recording** is off until you turn it on with the red button (or
`R`). Then every track and the master record into `live/<date and time>/`,
after the faders, so you keep the whole show and each part of it.

### A backup laptop

A second laptop with NIRUDAW can follow the main one, so it can take over
at once if the main one fails (Settings, Mirror, off by default):

1. On the main laptop: LEAD.
2. On the backup: FIND LEADERS, then FOLLOW. It copies the project and its
   media, then follows every change, the play position, the part and the
   plugin knobs. The status line says FOLLOWING and the timing.
3. If the main laptop stops (LEADER LOST), the backup keeps playing; TAKE
   OVER makes it independent.

Both laptops need to reach each other: a network, or a direct ethernet
cable with both ends set to "Link-Local Only" (or "Shared") in the network
settings. With a firewall, the backup must allow UDP port 47690 and the
main laptop TCP port 47691. There is no password: lead only on a network
you trust.

## Controllers

They work without setting anything up:

- **AKAI MPK mini 3**: keys and pads play the input track; the knobs K1 to
  K8 move the instrument's main controls; the joystick bends and moves the
  mod wheel.
- **KORG nanoKONTROL2** (factory scene, or through NIRUNANOK2): the faders
  are the volumes of the first eight tracks, the knobs their pans, S, M and
  R solo, mute and arm; the transport buttons play, stop, record, rewind,
  forward and loop; TRACK selects tracks; the marker buttons set a marker
  and step through the parts.
- **Behringer FCB1010** (stock firmware, Program Change on channel 1):

| Pedal (PC) | What | | Pedal (PC) | What |
| --- | --- | --- | --- | --- |
| 0 | previous part | | 10 | record |
| 1 | next part | | 11 | stop |
| 2 | play / stop | | 12 | count-in |
| 3 | hold | | 13 | previous track |
| 4 | Live recording | | 14 | next track |
| 5 | click | | 15 | arm the selected track |
| 6 | undo | | 16 | rewind |
| 7 | marker | | 17 | forward |
| 8 | loop | | | |
| 9 | panic | | | |

  The expression pedals are the master volume (CC 27) and the click volume
  (CC 28).

**MIDI learn** (Settings, Controllers): choose an action, move a control.
Learned controls are kept in `~/.config/nirudaw/controllers.json` and win
over the defaults. Plugging a controller in while NIRUDAW runs is fine.

**MIDI clock out** (Settings, Controllers): NIRUDAW can send MIDI clock and
start/stop, for example to an AKAI MPC One. Choose when (off, while
NIRUDAW leads NIRU SYNC, always) and where (every hardware output, or one
by name).

## Keys

| Key | What | | Key | What |
| --- | --- | --- | --- | --- |
| `Space` | play / stop | | `F1` to `F4` | views |
| `Ctrl+R` | record / stop recording | | `R` | arm the selected track |
| `Shift+R` | capture the last phrase | | `I` | input monitoring (auto, on, off) |
| `C`, `Shift+C` | click, count-in (0, 1, 2 bars) | | `Ctrl+Alt+C` | pre-roll |
| `L` | loop | | `E` | edit the selected clip |
| `M`, `Alt+S` | mute, solo the selected track | | `N`, `Ctrl+T` | new track |
| `Ctrl+B` | new bus | | `S`, `J` | split, join |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo | | `Delete` | delete |
| `Ctrl+S` | save | | `Ctrl+O` | projects |
| `Home`, `End` | start, end | | `,` `.` | move the play position a bar |
| `Ctrl+E` | export | | `Ctrl+Shift+D` | the view in its own window |
| `Ctrl+Escape` | panic | | `Escape` | close a panel, clear the selection |
| `?` | every key of the view | | | |

## For scripts

`nirudaw --help` lists the commands that work without a window:
`nirudaw new NAME --template ensamverk`, `nirudaw render DIR OUT.wav`,
`nirudaw export DIR --stems --flac --normalize -14`, `nirudaw rpp DIR`,
`nirudaw info DIR`, `nirudaw devices`, and `nirudaw ctl ...`, which talks
to a running engine (`ctl play`, `ctl stop`, `ctl save`, `ctl status`).

Settings live in `~/.config/nirudaw/` (`devices.json` for the device
profiles, `controllers.json`, `settings.json`, `ui.json` for windows).
