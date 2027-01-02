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

After the device, NIRUDAW offers to test it (TEST SOUND AND MIDI) or to
start (`Enter`). The test page is also in Settings, DEVICE, TEST:

- **Outputs**: a 440 Hz tone on one output at a time, at -24 dBFS unless
  you choose another level (-36 to -12). Click the output again, or STOP
  THE TONE, to stop it. Use it to find which speaker or headphone is
  which on a UMC1820, a Scarlett or an Mbox.
- **Inputs**: a live meter on every input. Sing, play or tap the
  microphone and the right meter moves.
- **LOOPBACK TEST**: a cable from an output to an input checks the round
  trip and where recordings land (see [Loopback test](#loopback-test-check-the-interface-with-a-cable)).

### Inputs from another device (INPUT DEVICE)

The device list shows each device's inputs and outputs ("JACK · 0 in,
4 out · NO INPUTS"). PipeWire may show one card as two devices when its
input and its output use different profiles (a Focusrite Scarlett 4i4 on
"Analog Surround 4.0" out and "Analog Surround 2.1" in): one with the
outputs and no inputs, one with the inputs. NIRUDAW joins such a pair
when it can tell they are one card. When it cannot, or when you want the
inputs of another card:

- Settings, DEVICE, **INPUT**: SAME AS OUTPUT (the default) or any other
  device with inputs, shown with its count ("SCARLETT 4I4 USB PRO (4 IN)").
  The choice is kept per device in `devices.json`. JACK (PipeWire) only;
  an ALSA device always uses its own inputs.
- When the device in use has no inputs, the Device page says so: "This
  device has no inputs. Choose an INPUT DEVICE, or set the card to Pro
  Audio in NIRUIO (Cards)." The same line shows when you arm an audio
  track or give it an IN. The Pro Audio profile gives one device with
  every input and output of the card, which is usually the best choice.
- The list marks a screen's sound (HDMI, DisplayPort) as "HDMI (SCREEN):
  OUTPUT ONLY", and "THE COMPUTER ALONE (LAPTOP)" only on the computer's
  own sound, never on a USB interface or a screen.
- **HARDWARE CHECKLIST**: what to try on the interface and controllers
  that are connected, to tick off by hand (see
  [Hardware checklist](#hardware-checklist)).
- **MIDI**: every MIDI input with a lamp that blinks when it sends
  something. The AKAI MPK mini 3, the KORG nanoKONTROL2 (and the NIRUX
  nanoKONTROL2 service port) and the Behringer FCB1010 are named, with
  what NIRUDAW does with them.

The test stops when you leave the page. The first-start guide never shows
when NIRUDAW runs from a script or a test (`NIRUDAW_AUDIO` set).

### Inputs and outputs by name (Settings, I/O)

Settings, **I/O** says plainly where the sound comes in and goes out:
"IN+OUT: Scarlett 18i20" when one device does both, "IN: UMC1820 · OUT:
Scarlett 18i20" when the inputs come from another one. The same line is
under the project's name at the top right (a click there opens I/O; the
tooltip has the rate, the buffer and anything that went wrong), and the
status line says it when a device opens.

- **IN** and **OUT** are rows of buttons: SAME AS OUTPUT or another device
  with inputs for IN, every device that plays for OUT (choosing one opens
  it, as in DEVICE).
- **INPUTS** and **OUTPUTS** list every channel with its number, its port
  (what the system calls it: AUX0, FL ...), its name, MONO or STEREO and
  whether it shows in the menus.
  - Click a name and type ("GUITAR DI", "VOCAL MIC", "MONITORS",
    "PHONES"): `Enter` keeps it, `Tab` keeps it and goes on to the next
    channel (`Shift+Tab` the one before), `Escape` forgets it. A port with
    a name of its own ("Mic 1") shows it until you type another.
  - **MONO** on 1, 2, 3 ... links that channel with its neighbour into a
    stereo pair (1/2, 3/4 ...); **STEREO** unlinks it. A pair has one name
    and is one row in the menus.
  - **SHOWN** or **HIDDEN**: hidden channels (an unused ADAT input) leave
    the menus. A track already on one still shows it.
  - The wheel, UP and DOWN scroll a long list.
- The names are kept per device in `devices.json` (`io`, by device), so a
  Focusrite and a Behringer each keep their own. The inputs are named on
  the device they come from (the INPUT DEVICE when one is chosen).
- A track's **IN** button shows the name ("IN 1  GUITAR DI", "IN 3/4
  SYNTH"), and a click opens the IN menu: every shown input by name, a
  stereo pair as one row, then the other neighbours as pairs (IN 9/10)
  for a stereo source not linked yet. The one in use is marked `>`.
- The output pairs for cue mixes and speakers (DEVICE, CUE and OUTPUTS)
  show their names too ("3-4 PHONES").
- **A name follows the track.** A track set to a named input keeps the
  name with its channel numbers. Opened with another interface, it moves
  to the channel with the same name there (GUITAR DI on 1 of the
  Focusrite, on 5 of the Behringer): one undo step, and the status line
  says which tracks moved. Without a name, or a name not on that device,
  it stays on its number. Old projects open unchanged.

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
| `recjournal.json` | while takes are not saved yet: what records where, so a take survives a crash (see [Take recovery](#take-recovery-and-a-second-copy)) |
| `versions/` | a copy at every save (`project-*`) and, while you work, at most one autosave copy every two minutes (`auto-*`) |
| `media/` | recordings (32-bit float WAV) and imported audio |
| `live/` | Live recordings, one folder per take |
| `export/` | exported mixes and stems |
| `<name>.RPP` | the REAPER project, when exported |

Every change can be undone (`Ctrl+Z`) and redone (`Ctrl+Shift+Z`): edits,
mixing, plugin settings, automation. A fader drag or a knob turn is one
step.

### Quitting

Closing NIRUDAW (Super+Q in NIRUWM, the window's close button, `Ctrl+Q`,
or TOOLS > PROJECT > QUIT) quits at once when nothing would be lost. From
1.12.1 it asks first otherwise:

- **Unsaved changes**: "Save changes to PROJECT?" with **SAVE AND QUIT**
  (`Enter`, the default), **QUIT WITHOUT SAVING** (the autosave is still
  written, so PROJECTS... offers the changes next time) and **CANCEL**
  (`Esc`). `Tab`, `Left` and `Right` move between the buttons.
- **Recording, or playing in Live or show mode**: "Recording in progress"
  (or "Playing live") with **STOP AND SAVE, THEN QUIT** and **CANCEL**, and
  CANCEL is the default: a single Super+Q (or `Enter`) never cuts a take.
  STOP AND SAVE, THEN QUIT stops the recording, keeps the take and saves.

A second close request while the dialog is open does nothing. The sound
keeps running until you choose. Saving on the way out is a save as
`Ctrl+S` makes it (NIRUVAULT hears it, then the project closes there).

When the session ends (logout, shutdown, `kill`: SIGTERM, also SIGHUP and
SIGINT), nothing asks: the project is saved (or, if that fails, the
autosave written), NIRUDAW stops cleanly and both the window and the
engine say so in their logs (`$XDG_RUNTIME_DIR/nirudaw/engine.log` for the
engine). If the window crashes it comes back by itself, without the
dialog, and the engine never stops on its own.

From 1.16.2 a quitting engine closes its socket first, so a window
started meanwhile never attaches to it (1.16.1 could show "no project"
and "no audio device" then): the window starts a fresh engine, which
waits up to 15 seconds for the old one to exit ("waiting for the last
engine to stop" in the log). If closing the audio device takes longer
than 6 seconds (or the whole quit longer than 60), the engine logs
"still closing the audio device after 6 s; exiting now", gives studio
mode its buffer back and exits anyway (exit code 3). Your project is
saved (or autosaved) before that point.

### Undo history

`Ctrl+Alt+Z` (or a right click on the undo or redo button) lists the last
50 steps by name ("Volume SYNTH", "Edit 3 notes in SYNTH 2", "Preset Init
(NIRUSYNTH on SYNTH)") with a mark where the project is now; the steps
that can be redone follow, dimmed. Click a step (or Up/Down and Enter) to
undo or redo to just after it.

### Versions

`Ctrl+Alt+O`, or VERSIONS OF THIS PROJECT in the projects panel, lists the
versions of the open project, newest first ("20 min ago, 14 tracks").
RESTORE brings one back as a single undo step, and the project as it is
right then is kept as a version first, so a restore never loses anything.
An autosave version is only written when the project differs from the
newest version. Old versions are thinned out: every one of the last hour,
the newest of each hour for a day, the newest of each day for two weeks,
nothing older; the versions of a project use at most 200 MB, and the five
newest always stay.

### Disk and media: what takes the space, collect, archive

DISK AND MEDIA in the projects panel (`Ctrl+O`) shows what the project
folder holds and what can go:

- **Tracks**: per track, the audio of the takes that play and of the other
  takes (the biggest track first). DELETE n UNUSED TAKES... does DELETE
  UNUSED TAKES IN ALL CLIPS (see Take tools).
- **Audio the project does not use**: files nothing uses, files only undo
  steps keep, files only autosave versions keep, and files versions you
  saved with `Ctrl+S` keep (those always stay). CLEAN UP UNUSED AUDIO...
  opens the same confirm as for deleted takes, in whichever view you are.
- **Versions**: how many saved and autosave versions there are and their
  size; the waveform overviews, Live recordings, retro capture and exports.
- **Files from outside the folder**: samples and impulse responses that
  plugins (NIRUSAMPLE, NIRUSPACE ...) load from elsewhere. **COLLECT INTO
  THE PROJECT** copies each into `media/collected/` and points the plugin
  at the copy, in one undo step; the originals are never moved or deleted.
  After the project folder was moved, COLLECT points the plugins at the
  copies in the new place again.
- **ARCHIVE THE PROJECT** makes a copy beside your projects ("NAME archive
  DATE") with only the audio the project uses (every take of its clips),
  as FLAC where that is lossless, no versions, no autosave and no undo
  history. NIRUDAW records and imports as 32-bit float; a file whose every
  sample is exactly a 16 or 24-bit value (what an interface records,
  imported 16 and 24-bit files) becomes FLAC and is checked by decoding it
  again. Processed or rendered audio (true floats) stays WAV, because FLAC
  cannot hold it without changing it. The archive is listed with
  "(ARCHIVE)" in the projects panel; the first time it is opened it turns
  the FLAC files back into the exact WAV files, and it plays and renders
  bit for bit as the original. The open project is not changed.

The same from a terminal: `nirudaw disk DIR`, `nirudaw collect DIR` and
`nirudaw archive DIR [OUT]`.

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

### Project templates of your own

**SAVE AS TEMPLATE** (PROJECT panel, `Ctrl+O`, under SAVE AS): type a
name and the project's setup is kept as a template: the tracks, folders,
busses, sends and routing, inputs and outputs, instruments and plugins
with their sounds, the master chain, tempo and meter, colours and track
heights. Tick **WITH PARTS** to keep the parts, songs and markers too.
Never the music: no audio, no MIDI notes, no takes, no automation, no
media files. A template of the same name is replaced.

Under NEW PROJECT, **YOUR TEMPLATES** lists them with what they hold ("6
tracks, 2 busses, 1 folder, master chain, 84 BPM"). Click one for a new
project from it (named from the NEW PROJECT field, or the template and the
date). RENAME names it again; DELETE asks once more (SURE?). Projects made
from a template keep everything when it is deleted.

They are kept in `~/.config/nirudaw/project-templates/<name>.json`, beside
the [track templates](#track-templates). From a terminal:
`nirudaw templates` lists them and `nirudaw new NAME --template NAME`
makes a project from one. A plugin that plays a sample file keeps the
path it had; a sample in the old project's media folder is not copied.

### NIRUVAULT: the same project on every computer

Where NIRUX's `niruvault` is installed, NIRUDAW keeps the project folders
in step with the vault by itself:

- Opening a project first asks NIRUVAULT for the newest version; the
  window stays usable and the project opens as soon as the answer is there
  (at most 35 seconds). "Fetched the newest version from NIRUVAULT" means a
  newer copy came from another computer.
- "Open on niruxwork in REAPER since 19:10" (a warning): the project is
  open somewhere else. It opens here anyway; save in one place only.
- "Changed here and elsewhere: both kept, choose in NIRUVAULT": nothing
  was overwritten, pick the version in NIRUVAULT.
- Every save tells NIRUVAULT, which sends the project after a short quiet
  time; switching to another project or quitting releases it.
- The project NIRUDAW starts with and setlist songs open at once, and the
  vault is asked right after. If it fetched something newer, NIRUDAW opens
  it again only when nothing was changed, played or recorded yet;
  otherwise the status line asks you to open the project again.

Without `niruvault` none of this runs. `NIRUDAW_NIRUVAULT=none` turns it
off; `NIRUDAW_NIRUVAULT=/path/to/program` uses another program.

### The user library on every computer (1.17)

NIRUVAULT 0.3 also keeps NIRUDAW's user library the same on every computer
(`niruvault library status`): strip presets, track and project templates,
ASSIST recipes, DRUMMER phrases, quantize presets, changed keys, plugin
presets (saved NIRUDRUMS kits, master presets) and, of `ui.json` and
`settings.json`, only the desk settings (time display, snap, the Edit
split, follow, zero crossings, hints seen, the Mix view look per screen)
and the export artist and retro capture length. From NIRUDAW 1.19 with
NIRUVAULT 0.3.1 also the ACTION CHAINS (`action-chains.json`, one item
per chain), the media explorer's STARS (`media-stars.txt`, one item per
sound) and three more desk settings: where CONSOLE shows the returns,
RIPPLE and the COLOUR RULES. From NIRUDAW 1.20 with NIRUVAULT 0.3.2 also
the STRIP KITS (`kits/*.json`, one item per kit), NIRUSMARTEQ's own
styles and, as a library of their own synced as a folder (songs of any
size), the reference songs with `library.json`
(`<config>/references/`). A project's record journal (`recjournal.json`)
and the second copy folder (`second_copy`) stay on each computer. The audio device, rate,
buffer, channel names and I/O (`devices.json`), MIDI controllers, clock
and ports, window places, the setlist, ASSIST models and keys and recent
lists never move. `nirudaw library` shows where each part is here
(`--json` for scripts); `src/userlib.rs` is the list NIRUVAULT follows.

NIRUVAULT writes these files only while no NIRUDAW runs, because NIRUDAW
rewrites `ui.json`, `settings.json` and `keys.toml` from memory. When
NIRUDAW starts it first runs `niruvault library apply --pid PID` (at most
3 seconds, skipped with `NIRUDAW_NIRUVAULT=none`), so changes made on
another computer are in place before it reads its settings.

## The four views

`F1` to `F4` switch views everywhere (and the tabs at the top left). The
top bar always has the transport, the position (bars and beats, or minutes
and seconds in free time), the tempo and meter, and the device; the line at
the bottom shows hints for what you are doing, messages, and errors in red,
and at the right what is going on: the recording time, MIDI learn,
automation being written, the loop, which track MIDI from a keyboard goes
to, and whether the project is saved.
In a narrow window (the Record window beside a detached Mix, down to
about 640 pixels) the top bar gives up its least needed parts first, so
nothing ever draws over anything: the count-in and pre-roll cells, then
REC MODE shrinks to a short tag (CUR, PCH, CLP), then the meter cell,
undo and redo (`Ctrl+Z` still works) and the CPU number (the lamp stays,
its popover has the figures), last the tempo, and TOOLS shows only its
icon.
The project and device line takes what is left and is cut to fit.
Press `?` in any view for a card with every key of that view and the keys
that work everywhere; any key or click closes it.

- **Record (F1)**: tracks at the left (name, arm, input monitoring, mute,
  solo, the automation lanes, input, meter, and a line with the
  instrument, its preset and the effects; rest the mouse on a button and
  it says what it does and its key), the timeline at the right with the ruler, the song
  parts, markers, loop and punch, and the clips: notes in MIDI clips,
  waveforms in audio clips. Select, move (also to another track), trim the
  edges, fade, change a clip's gain with its top line, split (`S`), join,
  duplicate. Double-click a clip, or press `Enter`, to edit it in the bottom
  half (`F2` edits it in the whole window). **New MIDI clips**: drag on an
  empty part of an instrument track's lane: the clip follows the snap
  mode (below: the grid in SNAP GRID, whole bars in SNAP BAR, exactly as
  dragged in FREE; Alt swaps grid and bars) and shows its length as you drag; let go and it
  opens in Edit with draw mode on. Double-click an empty lane for a clip of
  one bar, or press `Insert` for a clip on the selected instrument track at
  the play position (one bar, or the loop when the loop is on). A plain
  click still only clears the selection; a right click offers NEW MIDI
  CLIP (one bar or four). New MIDI clips are named after the track and
  the take ("SYNTH T2"); `Shift+N` renames the selected clip. **Repeat a
  MIDI clip**: drag the small loop mark at its top right corner to the
  right. The repeats play the clip's notes and are drawn dimmed; edit the
  first copy and every repeat follows. Drag it back to the end of the
  first copy for no repeats. `Ctrl+D` still makes real copies. `Shift+Z`
  zooms to the selected clips, `Z` to the whole song (any length: the timeline zooms out to hours). Drop audio files from the file manager onto a track to import them; the whole file comes in, up to three hours at 96 kHz. See [Dropping several files](#dropping-several-audio-files-new-tracks).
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
  integrated), true peak, HEAT, a limiter with a ceiling, and Export. Three
  looks (`V`): DEFAULT, COMPACT and CONSOLE, a vintage desk (see
  [The mixer's looks](#the-mixers-looks-default-compact-console)).
- **Live (F4)**: the stage view: the part playing in very large type, the
  next part and how many bars until it comes (IN 3 BARS, LAST BAR in the
  accent colour), bar and beat, time, tempo, CPU and
  dropouts, and the parts as big tiles.

**Meters** show what the track plays. A track's input shows on its meter
only while the track is armed or its input monitoring is on, in a cool
blue with a small IN mark, so the room or a microphone does not keep the
meters (and the screen) moving while nothing plays.

Settings, projects, export and the plugin list slide over the view inside
the window, and slide out again when closed; the plugin list (the FX
panel) docks at the left and the views move over beside it. Nothing pops up while you
work. The zoom keys in Record and Edit (`+`, `-`, `Z`, `Shift+Z`) glide
to the new view instead of jumping (the mouse wheel zooms at once), and
the meters fall back like a needle.

`W` (like `Home`) goes to the start, as in REAPER.

**Colours**: sixteen named colours (AMBER, SKY, BRICK, MOSS, LILAC, TEAL,
STRAW, ROSE, RUST, PINE, NAVY, PLUM, SAND, SLATE, BLOOD, BONE). Click a
track's colour bar for the next one, or right click it for the list; the
track's right-click menu has them too. `Ctrl` + right click on a clip, a
marker or a part gives it its own colour (or "the track's colour" back).

**Wood**: with the plugins' cheeks setting on (walnut or ebony, in the
NIRUX AUDIO settings), Record and Edit get thin wooden cheeks at the sides
and the CONSOLE a wooden frame. Off, they are plain.

### TOOLS and COMMANDS: every action within reach

The top bar keeps only what you use all the time. Everything else is one
click or one key away, in two places that hold the same actions:

- **TOOLS** (the button beside the view tabs, or `F10`): a menu of kinds
  that open to the side: EDIT, RECORD, TIME AND TEMPO, AUDIO, MIDI,
  TRACKS, MIX, PROJECT, VIEW and LIVE. Every row shows its key, so the
  menu also teaches the keys. A dot marks what is on now (LOW LATENCY,
  CLICK, PRE-ROLL, LOOP, TIME ROW, FOLLOW, SHOW MODE, GROUP EDITING).
  Rows that cannot run now are greyed (COMMANDS says why). The arrows,
  `Enter` and `Escape` work in it; `F10` again or a click outside closes
  it. Three rows hold whole menus: EDIT > SELECTED CLIP is the selected
  clip's own menu (fades, gain, takes, render, colour ...), AUDIO >
  PROCESS SELECTED CLIP its PROCESS tools (denoise, align, tame ess, tape
  stop ...), TRACKS > SELECTED TRACK the selected track's menu (freeze,
  render, record safe, groups, folders, time offset ...). A row there
  runs exactly as if you picked it in that menu; a row with a page (TRACK
  SIZE >, RENDER / EXPORT >) opens the track menu at the header on that
  page.
- **COMMANDS** (`Ctrl+K`, or `Ctrl+Shift+P`, in every view): a search
  field over every action NIRUDAW has: the keys' actions, the TOOLS rows,
  the PROCESS tools, the selected clip's and track's menus, the panels.
  Type a few letters: the start of a word counts most (`glue`, `den` for
  DENOISE, `uh` for UNDO HISTORY, `zoom sel`); every word you type must
  be found. Each row shows where the action lives and its key; `Up` and
  `Down` (or the mouse) choose, `Enter` runs it on the selection as it is
  now, `Escape` closes. The ones you ran last come first. An action that
  cannot run now is greyed and says why at the right ("Select a track
  first", "Nothing to redo", "The clip in Edit is audio: this is for
  notes", "Show mode locks deleting"); `Enter` on it says the same in the
  status line and leaves COMMANDS open.

An action that works in one view (zoom, quantize, the setlist) switches to
that view first when it is not in sight. Nothing in TOOLS or COMMANDS has
its own logic: it runs the same code as the key or the menu row.

The rest of what is new in 1.11.0 is there too (and found by COMMANDS):

- PROJECT > SAVE PROJECT AS TEMPLATE... opens the PROJECT panel with the
  template's name in focus (see [Project templates of your
  own](#project-templates-of-your-own)).
- PROJECT > EXPORT: EXPORT... (`Ctrl+E`), EXPORT SELECTION..., EXPORT
  SONGS... and EXPORT PARTS... open the Export panel on that RANGE;
  QUICK MASTER: BANDCAMP, STREAMING, CD and DEMO open the Export panel
  with that bundle's button lit: check the RANGE, then press the lit
  button to make it (nothing is rendered before that; MIX > QUICK MASTER
  has them as well). SONGS and PARTS are greyed
  in a project without them, BANDCAMP and DEMO without the MP3 library.
- RECORD > NEXT COMP (`Alt+Shift+T`) and COMPS: the selected clip's
  comps to switch between, NEW COMP FROM TAKE N, DUPLICATE COMP, RENAME
  COMP... and DELETE COMP (greyed until a clip with takes is selected).
- RECORD > RAISE BUFFER FOR THIS DEVICE takes the CPU popover's advice
  (greyed while there is none), and CPU, DROPOUTS AND BUFFER... pins the
  popover; PROJECT has the AUDIO DEVICE AND I/O settings and RAISE BUFFER.
- VIEW > FOLLOW THE PLAYHEAD shows its key (`Ctrl+Shift+F`) and whether
  it is on; while following is paused by a hand scroll it brings it back.

`Shift+F10` in Record opens the menu of the selected clip at the clip, or
of the selected track at its header, so every clip and track tool is also
reachable without a right click (a touchpad without a second button).
`Alt+Shift+S` unsolos every track, `Alt+Shift+U` unmutes every track and
`Alt+Shift+A` disarms every track (one undo step each; TOOLS has them
under TRACKS, MIX and RECORD).

### Scrolling and finding your way in a big session

Made for a laptop with a touchpad as much as for a mouse, and for
sessions of an hour and more (an album of 47 minutes is 1471 bars).

- **Scroll bars.** Where there is more than fits, a slim bar shows how
  much is in view (the thumb's length) and where you are. Drag the thumb
  (it stays under the mouse where you took it), or click the bar beside
  it to move one view at a time (nine tenths of a view, so a little stays
  in sight). A bar lights under the mouse and is only there when the
  content does not fit. Mix has one under the channels in every look
  (DEFAULT, COMPACT, CONSOLE); Record one at the right of the tracks; Edit
  one under the piano roll or the wave when the clip is not all in view
  and one at the roll's right for the keys; long lists in the panels
  (projects, versions, undo history, presets, the setlist, markers) one at
  their right (the selection stays in view as the list moves).
- **Record's SONG row is the sideways scroll bar.** It always shows the
  whole song with a window for what the timeline shows, so Record needs
  no bar under the tracks (no room lost on a small screen):
  - drag the window to scroll (a press on it does not jump);
  - drag its left or right edge (the small grips, within 4 pixels) to
    zoom: the other edge stays where it is;
  - click outside the window to jump there (the view is centred on the
    click) and keep dragging to go on from there;
  - double-click shows the whole song; right-click shows or hides FORM.
- **Touchpad and wheel.** Two-finger scrolling is smooth (it moves by
  fractions, not in steps) in Record, Edit and Mix; sideways swipes,
  `Shift`+wheel and a tilting wheel scroll along the song (right and down
  are later in time, in Record and Edit alike). `Ctrl` zooms smoothly at
  the mouse. Where the wheel steps something (a fader or knob in Mix, a
  menu, the tempo row, a preset chip, `Alt` for the fine steps) the
  touchpad steps it once per wheel click, as a wheel would. A
  middle-button drag in Record pans the music both ways with the mouse.
  (Smooth scrolling needs XInput 2.1, which every current X server has;
  `NIRUDAW_NO_XI2=1` turns it off and gives the classic wheel clicks.)
- **Following the playhead and scrolling by hand.** While playing with
  following on, scrolling or zooming the timeline by hand (wheel,
  touchpad, the SONG row, a middle drag) pauses following, so the view
  stays where you put it; the line at the bottom says so once. It comes
  back when play starts again, or with `Ctrl+Shift+F` (while paused that
  key brings following back and shows the playhead; otherwise it turns
  following on or off as before). In Edit the same goes for FOLLOW (`F`
  turns it on or off and ends a pause). Scrolling up and down never
  pauses it.
- **A whole album in view.** Zoomed so far out that a clip is narrower
  than 8 pixels, Record draws the clips of each track as blocks in their
  colours, pixel column by pixel column, with the wave's outline from the
  coarse peaks (no names, fades or handles, which do not fit anyway). A
  47 minute album fully zoomed out scrolls and plays as smoothly as a
  single song; zoom in and every clip is drawn in full again.

### Dropping several audio files: new tracks

One file dropped on a track goes there at the beat under the mouse, as
always; dropped below the tracks it gets a new track. WAV, AIFF, FLAC,
MP3 and Ogg Vorbis files can be dropped, and from the media panel too
(see [MP3 and Ogg files](#mp3-and-ogg-files)). **Several files**
(stems from another DAW, a drum multitrack) open a small menu: **N FILES
ON NEW TRACKS** (`Enter`) or **ONE AFTER ANOTHER ON ONE TRACK**.

- New tracks: one audio track per file, all from the same beat. Dropped on
  a track, the first file goes there when that spot is free, else on a
  new track; the rest go on new tracks right below it, in name order
  ("2" before "10"). Dropped below the tracks, they go at the end, at the
  grid line under the mouse (else the play position). Dropped on a track
  in a folder, or on a folder, the new tracks go into that folder.
- The tracks are named from the files without what they all share:
  "TFO---Album-2027-Side-B-slagverk-261209---0004---Audio---OH L.wav"
  and the files beside it give the tracks "Kick", "Snare", "OH L" and
  "OH R". A file counter and the words every file has are left out.
- A stereo file gets a stereo input (1-2), a mono file input 1.
- One after another: the files follow each other on the track dropped on
  (else a new one), each starting where the one before ends.
- The whole drop is one undo step, and the status line says what happened
  ("4 files on 4 new tracks"). The files are read on their own thread with
  a progress bar, so the DAW keeps playing while ten long files come in;
  a file that cannot be read is named and the others still come in.
- On the Mix view one file is the [reference](#reference-ab) as before;
  several make new tracks below the others.

NIRUDAW has no file chooser of its own: drop the files from the file
manager.

### MP3 and Ogg files

From 1.21 an MP3 or Ogg Vorbis file (a demo, a rehearsal from a phone, a
finished song to play along to) goes in like a WAV, with the same naming,
placement, one undo step and progress, and comes in exactly on time:

- **Gapless.** An encoder adds silence before the music (MP3: LAME's 576
  samples, and the decoder's 529) and pads the end. NIRUDAW reads the
  LAME/Xing (Info) header of an MP3 and the granule positions of an Ogg
  file and takes both away, so the audio starts and ends on the same
  sample as the WAV it was made from (before 1.21 an MP3 came in about
  50 ms late). An MP3 without that header (rare: very low bit rates) only
  loses the decoder's 529 samples. ID3v1 and APE tags at the end are read
  past, so the last frame is not lost.
- **Named from the tags.** The title tag (ID3v2 or ID3v1, Vorbis
  TITLE) names the clip and a new track; without one, the file name.
- **Stored as a WAV.** Decoded on the import thread, resampled to the
  project's rate with the same resampler as a WAV and written into the
  project's `media/` folder as 32-bit float WAV like every import (the
  engine plays only that; float also keeps the peaks an MP3 can decode to
  above 0 dBFS). The original file is not touched.
- **LOSSY.** A clip from an MP3 or Ogg file has a small LOSSY badge in
  its lower left corner; its tooltip says the format. It is a reminder
  that a lossless source sounds better (project field
  `ext.lossy` on the clip: "MP3" or "OGG VORBIS").
- **Not supported:** Ogg Opus and M4A (AAC) have no decoder in NIRUDAW;
  such a file is named in the status line ("convert it to FLAC, WAV or
  MP3") and the other files of the drop still come in.

### Snap and the grid

The first chip in Record's toolbar is the snap mode, the second the grid.
Click the SNAP chip for the next mode, right click it for the one before,
or press `Alt+N` (a key you can change in Settings, KEYS):

- **SNAP GRID** (the default): the play position (a click on the ruler or
  a lane), clip moves, trims and splits (`S` at the mouse), new clips,
  time ranges and the loop and punch edges go to the grid.
- **SNAP BAR**: the same, to the bar lines.
- **FREE**: exactly where you click or let go.

Hold `Shift` while you click or drag for the other way for a moment: free
in GRID and BAR, the grid in FREE.

**Grids**: 1/1, 1/2, 1/4, 1/8, 1/16, 1/32 and 1/64, as triplets (1/4T,
1/8T, 1/16T, 1/32T) and dotted (1/4D, 1/8D, 1/16D). Keys in Record, as in
Edit: `1` to `7` for 1/1 to 1/64, `Shift+T` for straight, triplet and
dotted in turn, `0` for **ADAPTIVE**, the default: the grid follows the
zoom so its lines stay at least about 14 pixels apart, and the chip shows
the grid in use (`ADAPT 1/16`). Click the GRID chip to step through
ADAPTIVE and the grids (right click: back). The lanes draw the grid in
use: bar lines strongest, then beats, then the grid's lines. Edit shares
the grid. With ADAPTIVE on, Edit's piano roll, controller lanes and audio
editor snap to and draw the chosen grid, but never finer: zoomed out they
go to coarser lines that stay about 14 pixels apart. Quantize, step input
and new note lengths keep the chosen grid.

**Magnetic snap** (Settings, TIME, MAGNETIC SNAP, on by default): in SNAP
GRID and SNAP BAR a move, trim or click near (about 8 pixels) the edge of a
clip on another track, a marker, the play position or a loop edge goes to
it rather than to the grid, and a thin line shows where it caught. Clips on
hidden tracks, and inside closed folders, do not catch.

The snap mode, the grid, ADAPTIVE and MAGNETIC are kept between sessions
(`ui.json`).

### Glue: one clip from several

- **GLUE** (`Ctrl+J`, or GLUE in the clip menu): two or more selected
  clips on a track become one clip, from the first start to the last end;
  the gaps between them are silent. MIDI clips are merged at once (their
  notes as they play, loops and comps written out). Audio clips are
  rendered into a new file on a worker thread (the status line shows the
  progress): clip gain, fades, the gain envelope, the channel options,
  slip, stretch, comps and crossfades are baked in, so the glued clip
  sounds exactly like the clips did. The clip menu calls it GLUE INTO ONE
  CLIP (RENDER).
- **JOIN** (`J`, JOIN MIDI CLIPS (NO RENDER) in the clip menu): two or
  more MIDI clips on a track become one clip at once, their notes as they
  are, gaps left empty; nothing is rendered. It is for MIDI only: `J` on
  audio clips says to use GLUE.
- **Time range**: `Ctrl` + drag on an empty part of the lanes marks a time
  range over the tracks you drag across (it follows the snap; busses,
  folders and hidden tracks hold no clips and are left out). Right click
  inside it: GLUE TO RANGE, EXTEND CLIP TO RANGE, LOOP THE RANGE, CLEAR THE
  RANGE. `Ctrl+J` with a range glues to it; `Escape` or a click elsewhere
  clears it.
- **GLUE TO RANGE**: on each track, the clips in the range become one clip
  spanning exactly the range, empty space included (silence in audio,
  empty bars in MIDI). Parts of clips outside the range stay as they were.
- **EXTEND CLIP TO RANGE**: one clip per track (the selected one, or the
  only one there) grows to the range. MIDI clips and audio clips growing
  to the right (with no fade out) change at once, audio playing silence
  past its file; otherwise the clip is rendered to the range.

Every glue is one undo step: `Ctrl+Z` brings the clips back as they were
(their recordings stay in the project's media).

### Track sizes, FOCUS and views

Each track's header has a height, kept in the project. Four sizes are
ready to use:

| Size | Height | Shows |
| --- | --- | --- |
| COMPACT | 32 px | the name, arm, mute, solo and the meter on one line |
| MEDIUM | 64 px | as before: the buttons, the instrument, its preset and the effects (the default) |
| LARGE | 110 px | the same with room for the clips, and a line that says what the track is and where it goes |
| XL | 180 px | the same, taller still |

- **SIZE** in the toolbar at the left, beside TRACK + (the chip says
  which size all tracks have, `*` when they differ): a click opens the
  menu, with ALL TRACKS and SELECTED for each size, FIT, FOCUS and the
  views; a right click makes all tracks one size smaller. TRACK +, SIZE
  and FOCUS are the toolbar's track group, after SNAP, the grid and AUTO;
  every chip has a tooltip.
- **The track menu**: TRACK SIZE  > gives one track a size, or every
  selected track when the one you clicked is among them. On a folder it
  sizes the folder and everything in it, and FOCUS with a folder
  selected focuses the folder and its tracks.
- `Ctrl+Alt+Up` and `Ctrl+Alt+Down` make all tracks one size bigger or
  smaller; with `Shift` only the selected tracks. The selected tracks are
  the selected track (with its edit group while group editing is on) and
  the tracks of the selected clips.
- **Free zoom**: `Ctrl+Alt+wheel` makes every track a little taller or
  smaller (28 to 240 px); the track under the mouse stays under it.
  `Alt++` (or `Alt+=`) and `Alt+-` do the same from the keyboard.
  Dragging a track's bottom edge still sets that one track.
- **The zoom group** at the right end of the ruler, for a laptop without a
  wheel: `-` and `+` zoom the timeline out and in, FIT shows the whole
  song (`Z`), SEL the selected clips (`Shift+Z`), and the two buttons
  after the line make every track shorter or taller (`Alt+-`, `Alt++`).
  Each button's tooltip says its key. Edit has the same group at the
  right end of its ruler: `-`, `+`, FIT (the whole clip, `Z`) and SEL
  (the selected notes, `Shift+Z`); the status line names the button
  under the mouse and its key.
- **FIT** (`Ctrl+Alt+F`): every track shown (not hidden, not inside a
  closed folder) at the height that fills the window. With too many
  tracks for that they go COMPACT and the list scrolls.
- **FOCUS** (`Alt+F`, or the FOCUS chip): the selected tracks LARGE (or
  as they are when larger), the rest COMPACT. The chip is lit (FOCUS ON)
  while it is on; press it again and every track gets back the exact height it
  had before. Choosing another size ends FOCUS.
- **Views** (`F5` to `F8`): `Shift+F5` saves the view as it is (the
  track heights, how far down the list is scrolled, where the timeline
  is and how far it is zoomed) as VIEW 1, and `F5` brings it back;
  `F6` to `F8` are VIEW 2 to 4. A view is named after the tracks that
  are bigger than the rest ("VIEW 2: KICK, SNARE +2"). The SIZE menu
  lists them, can forget one and can rename one: RENAME VIEW 2... opens a
  field under the SIZE chip; `Enter` keeps the name (saved with the
  project, and kept when the view is saved again), an empty name gives
  the view its own name back, `Escape` leaves it as it was.
- **Layouts** (1.19): a view saved also keeps the rest of the screen:
  the view in the main window, the Mix look, which views were in their
  own windows and where those windows were, the panel that was open
  (TRACKS, NOTES, MARKERS, SETLIST, DISK, VERSIONS, HISTORY, MASTER
  PRESETS) and the Edit split with its share. `F5` to `F8` bring all of
  it back. Views saved before 1.19 bring back the tracks only, as before.
  The SIZE menu has a LAYOUTS heading over the views.

Sizes glide to their new height. They are saved with the project but are
not undo steps (like dragging a track's height), and they never change
the sound.

### The sample panel

`B` in Record opens the sample panel at the right: MUSIC (`~/Music`, or
`NIRUDAW_MUSIC`), DRUMS (`~/Music/Drum-machines`) and LIBRARY (the
NIRUSAMPLE library). Folders first, then the sounds (WAV, FLAC, AIFF, MP3,
OGG). Click a sound to hear it (it plays through the master, also while
the song stands still; click again or `Escape` to stop); `Up` and `Down`
walk the list.

Going back up the folder tree: the `..` row at the top, `Backspace` or
`Left` go up one folder, and the folder you came out of is selected and
scrolled into view. `Enter` or `Right` open the selected folder. The path
under the tabs is a row of crumbs (for example `DRUMS > NIRU Drum Samples
> NIRU-DS-BLACKWINTER > RIDES`); click any of them to go straight there.
Long names are cut short with `..`. Each tab remembers its last folder,
and the panel opens where you were the next time NIRUDAW starts.

Drag a sound out of the panel:

- onto an **audio track**: it is imported there, at the play position
  (MP3 and Ogg gapless, as [dropped files](#mp3-and-ogg-files));
- onto another track, or below the tracks: a new **NIRUSAMPLE** track
  named after the file, with the sound loaded (a sound shorter than two
  seconds plays as a drum hit, longer ones play as notes).

Each is one undo step.

**NEW KIT** (at the top right, when the folder shown has sounds) or a
right click on a folder in the list makes a NIRUDRUMS track with that
folder's drum samples as its kit (see Drum kits from tracks and folders).

**The media explorer** (1.19). Under the crumbs:

- **Search.** Click the field and type: every word must be in the path
  below the tab's root ("kick dark" finds `Kicks/Dark Kick 02.wav`), in
  any case, folders first, at most 500 hits. The tab's folders are walked
  by a worker thread (up to 100000 entries, ten levels deep, hidden ones
  left out; "Searching ..." until then) and walked again after two
  minutes. A found sound plays and drags like any other; a found folder
  opens, and the search is cleared. While the field has the keys, letters
  (`B` too) go to it; `Enter`, `Tab` or `Up`/`Down` leave it, `Escape`
  clears it (a second `Escape` leaves it).
- **LENGTH, BPM and KEY** at the end of each sound's row: its length, a
  loop's tempo (only when it is a loop: a whole number of beats with a
  clear pulse, `nirusample::analyze::detect_tempo`) and its key. The key
  and tempo a name says come first ("Dark Pad 90bpm Am.wav",
  "loop_120_F#m.flac"); otherwise KEY is the root note NIRUSAMPLE hears
  (`detect_pitch`, only when it is clear). Sounds up to a minute long are
  analysed, longer ones show their length. A worker thread reads them
  while the rows are drawn (".." until then) and keeps them in
  `~/.cache/nirux-audio/nirudaw-media-index.tsv`, checked against each
  file's size and time, so a folder shows them at once the next time.
- **STARS.** The star at the end of a row stars or unstars the sound (a
  click on it does not play it); STARS lists the starred sounds of every
  tab, by name. They are kept in `~/.config/nirudaw/media-stars.txt` as
  `~/` paths, and NIRUVAULT 0.3.1 keeps them the same on every computer
  (a starred sound that is not on another computer is still listed
  there, it just does not play).
- **VOL - and +** set the preview's level from 0 to 150 % in 10 % steps,
  also while it plays.
- **SYNC** (on by default): a loop with a BPM plays at the project's tempo
  (stretched with its pitch kept, cut to whole beats, up to 30 seconds),
  round and round until another sound or `Escape`; while the song plays it
  starts on the next bar. Sounds without a BPM play as before.
- **THRU**: the preview plays through the selected track (its effects,
  fader, pan and sends, added before the track's trim) instead of after
  the master; a bus, a muted track or no selection is heard as before.
  While the track is rendered ahead (1.18) the preview is heard after the
  master.

The preview is never recorded or exported.
### The track menu and duplicating a track

Right click a track's header in Record (or anywhere on a channel in Mix,
in every look, but its plugin slots and sends) for the track menu. Its
first group is the quick rows (1.6.6): **INSERT TRACK BELOW** (one more
track like this one right under it, see below), **ADD EFFECT...** (the
plugin list for this track, like `Shift+F`), **SHOW IN MIXER** (Record
only: Mix, scrolled to the track's channel) and **ARM FOR RECORDING** or
**DISARM** (tracks that record and are not record safe; arming is not an
undo step, as with the header's arm button). Then DUPLICATE TRACK,
DUPLICATE WITHOUT CLIPS, RENAME, FREEZE or UNFREEZE, RECORD SAFE,
REAMP... (audio tracks with clips, see [Reamp](#reamp)), **RENDER /
EXPORT >** (RENDER IN PLACE, RENDER IN PLACE DRY and EXPORT TRACK... on
their own page), the edit group rows (below), the folder and HIDE rows
(see [Folders](#folders-tracks-inside-a-track)), **STRIP...** and
**SAVE STRIP AS...** (1.8.0, see [Strip presets](#strip-presets)),
**STRIP KIT...** (1.20, see [Strip kits](#strip-kits)), SAVE AS
TEMPLATE and DELETE TRACK, with the sixteen colours as swatches below (the track's own
colour is marked). The arrow keys, `Return` and `Escape` work in it. The
colours show on the menu's own page only: RENDER / EXPORT, MOVE TO
FOLDER, TRACK SIZE, HIDE and the channel presets list just their rows and
BACK.

### New tracks from the empty room below the tracks

The room in Record below the last track (in the headers and in the lanes)
makes new tracks (1.6.6):

- **Double-click** it for one more track like the selected one, at the
  end (before the busses): the same kind, its instrument and effects with
  their sounds (a guitar track with NIRURIG gets NIRURIG with the same
  preset; the console's own strip is not copied), its colour, a name like
  GTR 2, and on an audio track the next input after the selected track's
  that no other track uses (IN 3 after IN 2, IN 3/4 after IN 1/2; round
  the device once, then simply the next one). With nothing selected (or a
  bus, folder or VCA selected) it is a plain audio track on the first
  free input. The new track is selected and scrolled into view; it is one
  undo step. **INSERT TRACK BELOW** in the track menu does the same right
  under that track.
- **Right click** it for a short menu: NEW AUDIO TRACK (on the first free
  input), NEW MIDI TRACK (NIRUSYNTH; choose another instrument from its
  chip), NEW TRACK WITH NIRURIG, NEW BUS, NEW FOLDER, FROM TEMPLATE...
  (the new track panel on its TEMPLATE list), **NEW TRACK FROM STRIP...**
  (1.8.0: the strip presets; Enter makes a new track with the strip, a
  bus for the return and bus strips) and, after COPY STRIP in
  Mix, **PASTE STRIP AS A NEW TRACK** (an audio track with the copied
  channel strip). Each is one undo step.

### Renaming tracks one after another

Double-click a track's name in Record (or RENAME in its track menu) and
type. `Enter` keeps the name, `Escape` leaves it as it was. **`Tab`**
keeps it and goes straight on to the next track shown, its name selected,
so you can name a whole session in one go; **`Shift+Tab`** goes back one.
At the last track `Tab` keeps the name and stops (it does not wrap).
Hidden tracks and the tracks of a closed folder are stepped over.

Mix does the same on the channels, in every look (DEFAULT, COMPACT and
CONSOLE): RENAME in a channel's menu, or a double-click on its name (the
scribble strip in CONSOLE), types the name right there; `Tab` and
`Shift+Tab` go along the channels shown, scrolling to them. A click
elsewhere keeps what you typed.

Clips still named after their track follow a rename: "AUDIO 1 T1" on the
track AUDIO 1 becomes "GIT AMBIENT L T1" when the track is renamed GIT
AMBIENT L (also a clip named just "AUDIO 1"). Names you typed yourself
stay. The rename and the clips are one undo step. A clip named after
its track that is copied, pasted or moved to another track takes that
track's name (1.17): "SAMPLE T1" pasted on SNARE becomes "SNARE T1".
Clips named before 1.17 keep their names; rename one to fix it.

### Picking several tracks

- **`Ctrl` + click** a track's header (in Record; a channel's name in
  Mix) adds it to the picked tracks, or drops it again.
- **`Shift` + click** picks every track from the selected one to the one
  clicked (`Ctrl+Shift` + click adds that range to what is picked).
- A plain click selects one track again.

Picked headers light up with a bar along their right edge; in Mix the
picked channels light up. With several tracks picked, the track menu of
any of them works on all of them: MOVE n TRACKS TO FOLDER > (INTO ...,
OUT OF ITS FOLDER), NEW FOLDER FROM n TRACKS (also `Ctrl+Shift+G`), a
colour, TRACK SIZE and DELETE n TRACKS. With two or more NIRUSAMPLE
tracks among them, MAKE KIT FROM n TRACKS makes one NIRUDRUMS kit of them
(see Drum kits from tracks and folders). Drag one of the picked headers
and they all go: onto a folder's header they go in at its end, onto a
line between tracks they land there together, in their order. Each is
one undo step. A picked folder takes its tracks along, and a folder never
goes into itself. SIZE, FOCUS and the size keys count the picked tracks
as selected too.

**RENDER IN PLACE** renders the track with its effects to a new audio
track right below it (named "SNARE RENDER"); the original is muted and
kept, and the whole thing is one undo step. **RENDER IN PLACE, DRY**
renders the instrument alone, without the effects ("SNARE DRY"). The new
track gets the original's fader, pan, sends and output.

**EXPORT TRACK...** turns the menu into three rows of choices and an
EXPORT button: SOUND (WITH FX: the track's plugins, fader and pan; DRY:
the instrument alone at unity; MASTER: the track soloed through its sends,
busses and the master chain), RANGE (SONG, LOOP, or the PART at the play
position) and FORMAT (WAV 24, WAV 32 float, MP3 320 when LAME is
installed). The file is "<Project> - <TRACK>.wav" in the project's
`export/` folder (a number is added rather than overwriting). The choices
are remembered for the next export.

DUPLICATE TRACK (`Ctrl+Alt+D`, also learnable in Settings, KEYS) copies
the track's sound exactly: the instrument and every effect with their
settings as they are this moment, volume, pan, trim, sends, input,
monitoring, colour and automation, and its clips (audio clips play the
same files, MIDI clips are copied). DUPLICATE WITHOUT CLIPS copies only
the sound. The copy goes right below the original, named on ("SNARE 2",
then "SNARE 3"), and is one undo step. `Alt` + drag a track header drops a
copy wherever you let go. A copy of a frozen track plays live, with its
plugins awake. DELETE TRACK asks once more when the track has clips;
`Ctrl+Z` brings it back.

### Folders: tracks inside a track

A **folder** is a bus that holds tracks: a drum kit's mics, the guitars,
the vocal stack. Its tracks are drawn indented under it in Record, with a
thin bracket in the folder's colour at their left; folders go inside
folders (up to three levels are indented, deeper ones still work). A
track in a folder plays into the folder automatically, and the folder has
its own effects, fader, pan, sends and automation like any bus. A track
you route somewhere else on purpose (its output set to another bus) keeps
that route while it sits in the folder.

Make one:

- **NEW FOLDER FROM SELECTED** in the track menu, or `Ctrl+Shift+G`: a new
  folder above the selected track, holding it and its edit group (with no
  track selected, `Ctrl+Shift+G` makes an empty folder at the end). With
  several tracks picked (`Ctrl` + click, `Shift` + click) it holds all of
  them, see [Picking several tracks](#picking-several-tracks).
  `Ctrl+G` stays GO TO.
- **NEW EMPTY FOLDER BELOW** in the track menu.
- Drag a track header onto the middle of a folder's header: the folder
  lights up with INTO and the name, and the track goes in at its end.
  Dropped on a line between tracks, a track lands at that depth: between
  two tracks of a folder it goes into the folder, below the folder's last
  track it comes out. The line starts at the depth it lands on.
- **MOVE TO FOLDER >** in the track menu lists the folders (INTO DRUMS,
  INTO GUITARS ...) and OUT OF ITS FOLDER.
- The new track panel's TEMPLATE tab has three folder templates, see
  [Track templates](#track-templates).

The arrow before a folder's name opens and closes it (OPEN FOLDER and CLOSE
FOLDER in the track menu too). A closed folder shows where its tracks play:
a thin bar per track in the track's colour, over the folder's own lane. The
folder's tag says FOLDER and how many tracks it holds.

Mute, solo and arm on a folder apply to everything in it: muting the folder
silences its tracks (and what they send to cue mixes), soloing the folder
lets all of them through, and its arm button arms every track inside that
records (a record safe track stays unarmed; lit when any is armed). Solo on
one track in a folder plays it through its folder, as with any bus.

Moving a folder takes its tracks along; DUPLICATE TRACK on a folder copies
the folder with everything in it (routing inside the copy points at the
copy) in one undo step; DELETE TRACK on a folder deletes its tracks too
(`Ctrl+Z` brings them all back); SAVE AS TEMPLATE on a folder saves the
folder with its tracks. **UNFOLDER (KEEP AS A BUS)** turns a folder back
into a plain bus: its tracks go up one level (into the folder around it, or
out of folders) and play there.

A VCA fader can sit in a folder (it carries no sound, so it is not routed
into it). Edit groups, sidechain keys, cue mixes and modulators work as
before across folders; a folder can never end up inside itself. An
exported REAPER project (`.rpp`) has real REAPER folders.

### Hide and show tracks

**HIDE >** in the track menu hides a track in Record, in Mix, or in both;
`Ctrl+H` hides the selected track in both. A hidden track still plays: mute
it to silence it. Where hidden tracks were, Record shows a thin row, "2
HIDDEN: CLICK, GUIDE VOX (click to show)", and a click on it brings them
back. While any track is hidden the status line has a **HIDDEN 2** chip;
a click on it opens the **TRACKS** panel (`Ctrl+Alt+H`): every track in its
folders, with an eye for Record (R) and one for Mix (M), the folder arrows,
a search field and SHOW ALL. `Ctrl+Shift+H` shows every hidden track at
once. Up and Down in Record (and Left and Right in Mix) step over what is
hidden. Hidden tracks are saved with the project.

### Edit groups: several mics edited as one

Tracks that belong together (a guitar's DI and its two mics, a drum kit's
close mics and rooms) go in an **edit group** from the track menu: GROUP
WITH THE NEXT TRACK, GROUP WITH THE ARMED TRACKS (arm the mics, then group
them) or JOIN GROUP G1 (G2, ...). A grouped track shows a small coloured
tag (G1) after its name in Record and Mix (in COMPACT under the name, on
the CONSOLE at the left of the scribble strip). LEAVE ITS EDIT GROUP takes one
track out (a group of one is no group); UNGROUP THE WHOLE GROUP ends it.

An edit on a clip of a grouped track is made on the matching clip of every
track of the group in the same undo step: comp swipes and the take that
plays, splits, trims, slips, moves and nudges, range edits (delete, silence,
crop, gain, fades), fades, crossfades, copies, pastes and deletes. The
matching clip is the one with the same start and length (what recording
the tracks together gives); splits, moves and deletes also take a clip
covering nearly the same time. Each track keeps its own audio, its clip
gain (a change is added to it), polarity and channel mode, so every cut
and crossfade lands on the same sample on every mic and nothing smears
the phase between them. Arming a grouped track arms the group (a record
safe track stays unarmed). Notes are each track's own: on MIDI tracks a
group follows takes, comps, moves, splits and deletes, not note edits.
Effects that read the audio (NORMALIZE, REVERSE, clip effects, PROCESS)
work on the clip you chose only.

`Ctrl+Alt+G` (also the track menu's GROUP EDITING OFF FOR NOW, learnable
in Settings, KEYS) turns group editing off for a while: edits touch one
track, the status line says GROUPS OFF and the tags dim. The same key turns
it on again. It is not saved with the project.

### The clip menu

Right click a clip in Record for the clip menu, anywhere on it: the
name strip, the wave or the notes (with several clips selected and the
clicked one among them, it works on all of them). A right click on
another clip while a menu is open opens that clip's menu. Each row shows
the key that does the same, where there is one:

- SPLIT HERE (`S`: where you clicked; the menu says SPLIT AT CURSOR when
  it was opened another way), DUPLICATE (`Ctrl+D`), JOIN MIDI CLIPS (NO
  RENDER) (`J`), GLUE INTO ONE CLIP (RENDER) (`Ctrl+J`, see
  [Glue](#glue-one-clip-from-several)), DELETE.
- MUTE CLIP / UNMUTE CLIP (a right click used to mute; it is a row now).
- FADES (audio): FADE IN and FADE OUT lengths (off, 10 ms, 50 ms, a
  quarter beat, a beat, a bar) and the CURVE: LINEAR, SMOOTH (equal power),
  FAST or SLOW.
- GAIN DB (audio): -6, -3, 0, +3, +6.
- NORMALIZE: audio clips get the gain that puts their peak at -1 dBFS;
  MIDI clips get velocities scaled so the loudest note is 127.
- REVERSE and CLIP FX: the clip effects (a new take, see Clip effects).
- PROCESS (audio): the audio tools in groups, each its own submenu:
  TIME AND PITCH (STRIP SILENCE, SLICE AT TRANSIENTS, QUANTIZE AUDIO,
  TIMING CHECK, STRETCH TO TEMPO, TEMPO FROM PLAYING, TEMPO MAP FROM
  TRACK, PITCH), ALIGN (VOCAL ALIGN,
  TIGHTEN DOUBLES, ALIGN PHASE), VOCAL (LOWER BREATHS, EVEN OUT VOCALS,
  TAME ESSES, TAME PLOSIVES, CLEAN VOCAL, SYNC LYRICS, TUNING CHECK, BEST
  TAKE PER PHRASE), CLEAN UP (REMOVE CLICKS, DENOISE, REMOVE HUM, CLEAN
  TOMS, CLEAR GAIN ENVELOPE), MIDI AND INSTRUMENTS (MAKE AN INSTRUMENT,
  DRUMS TO MIDI), TEXTURE (REVERSE REVERB, TAPE STOP, TAPE START,
  VARISPEED, FREEZE, LOFI; see Clip effects), STEMS (STEM SPLIT, 1.21;
  see Stem split),
  CHANNELS (the channels and POLARITY FLIPPED) and CROSSFADES (AUTO
  CROSSFADES, this clip's XFADE and LENGTH); see Audio tools. PROCESS
  SELECTION uses the same groups; its CLEAN UP also has LEARN NOISE FROM
  SELECTION (for DENOISE).
- TAKES: every take has its own row (play it, give it stars and a
  colour), then COMP LANES (`Alt+T`), SUGGEST A COMP..., TAKES TO TRACKS
  and DELETE UNUSED TAKES (see Take tools).
- RENDER CLIP: the clip through the track's instrument and effects to a
  new audio track below, at the same place; the clip (not the track) is
  muted.
- EXPORT CLIP...: the export choices of EXPORT TRACK for the clip's time,
  only that clip playing ("<Project> - <TRACK> - <CLIP>.wav").
- SET LOOP TO CLIP, MAKE PART FROM CLIP (a part over the clip, in the
  room the other parts leave), LOOP/REPEAT X2, X4, X8 (the clip loops:
  a MIDI clip repeats its notes, an audio clip plays its audio again with
  no copies; OFF ends it).
- RENAME (`Shift+N`), COLOUR (the swatches, or the track's colour), OPEN
  IN EDIT (`Enter`), SHOW FILE (audio: its folder in NIRUFM, or the
  desktop's file manager).
- AUDIO EDITING SETTINGS... (audio): opens Settings, TIME, where the
  switches for every clip are (see below).

**Audio editing** (Settings, TIME): ZERO CROSSINGS (on by default, kept
between sessions): splits, trims and the edges of a selection land on the
nearest place (within 5 ms) where the wave crosses zero, so a cut never
clicks. AUTO CROSSFADES and INSIDE PLAYS ON TOP are the project's (see
below and Audio tools).

A menu opens where it fits (1.6.5): down and to the right of the
pointer, or up and to the left near the bottom or right edge. A menu
of the Edit panel under Record may reach up over Record rather than
scroll. Only a menu taller than the whole window scrolls: the wheel over
it, the arrows at its top and bottom, or the keys past the last row
shown. Submenus open to
the right, or to the left when there is no room, and stay in the window.

The menu works from the keys too: `Up` and `Down` through the rows, `Right`
into a submenu or along a row of values, `Left` back, `Return` picks,
`Escape` closes. Every edit from it is one undo step.

### Editing audio

Everything here works on the clip, never on the file: a cut, a delete or
a gain change is one undo step and the recording stays as it was.

- **Select a range.** In Edit, drag on the wave (a click still moves the
  play position; Shift leaves the grid). In Record, `Ctrl+drag` inside an
  audio clip. The range shows lit with its length. Right click it for its
  edits, listed first in the menu (the clip's own rows are under CLIP):
  SPLIT AT ITS EDGES (`S`), DELETE (CLOSE THE GAP) (`Delete`: the rest of
  the clip moves up), SILENCE (`Shift+Delete`: the gap stays), CUT
  (`Ctrl+X`), COPY (`Ctrl+C`), PASTE AT THE PLAY POSITION (`Ctrl+V`), CROP
  TO SELECTION, GAIN DB -6 to +6, NORMALIZE (its peak to -1 dBFS), FADE IN
  or OUT over the range, REVERSE (a new take of that piece) and LOOP
  SELECTION (the transport loop over it). `Escape` drops the selection.
  PROCESS SELECTION also has QUANTIZE AUDIO, TIMING CHECK, TEMPO FROM
  PLAYING and TEMPO MAP FROM TRACK for the hits or beats inside the range, DRUMS TO MIDI for the hits inside it, and STRETCH TO TEMPO and PITCH for the range
  only (the rest of the clip stays as it was; a stretched range moves
  what comes after it in the clip), VOCAL ALIGN, TIGHTEN DOUBLES and
  ALIGN PHASE for the range only, and BEST TAKE PER PHRASE on a clip
  with stacked takes swipes the comp only inside the range.
- **Select across clips.** In Record, `Ctrl+drag` from one audio clip
  over others, up or down over other tracks: every clip the range
  touches is selected over the same stretch of time (the menu says
  SELECTION ON 3 CLIPS). DELETE, SILENCE, CUT, COPY, CROP, GAIN, the
  FADES, NORMALIZE, REVERSE, STRETCH and PITCH then work on all of them
  as one undo step, so a cut in a multitrack drum recording stays in
  phase (the edges snap to zero crossings on the clip you started on,
  and the same time is used on every other track). The PROCESS dialogs
  that need settings (strip silence and the like) work on the clip you
  clicked; the menu says so.
- **Split at the mouse.** `S` with the mouse over a clip splits it there
  (on the grid when SNAP is on); away from the clips it splits at the
  play position as before. `Alt+click` splits where you click, in Record
  and Edit.
- **Copy by dragging.** `Alt+drag` a clip in Record: a copy lands where
  you let go, the original stays.
- **Slip.** `Alt+drag` the wave in Edit (`Ctrl+Alt+drag` in Record) moves
  the audio inside the clip while the clip stays where it is (Shift:
  finer). Handy to line a late note up with the beat without moving the
  cut points.
- **Warp markers.** WARP in the Edit header (or `Shift+W`) shows the
  hits of an audio clip as markers on the wave: those QUANTIZE AUDIO
  made when the clip plays a quantized take (every hit it found, also
  the ones ONLY OFF BY left where they were played, so they hold the
  sound around the ones that moved), else the hits NIRUDAW finds
  in the recording (as the track's name suggests: drums, bass or
  guitar). Drag a marker to move that hit (on the grid when SNAP is on;
  `Shift`: free); the sound between it and the markers either side
  follows (drums as slices, bass and guitar stretched in the sustain, as
  QUANTIZE AUDIO does), and a moved hit shows a faint line where it was
  played. From 1.11.0 each marker's handle is coloured by how far its
  hit plays from the nearest grid line, as in TIMING CHECK (green under
  10 ms, yellow under 20, amber under 30, red from 30), so the worst
  hits stand out. `Alt+click` or a double-click on the wave adds a marker (it
  moves nothing until you drag it), `Delete` over a marker removes it
  (its hit goes back with its neighbours), and a double-click on a
  marker puts its hit back where it was played. Each drag is one render
  and one undo step, for the clip and the tracks recorded with it (its
  edit group, and the clips selected with it), and the recording stays
  under TAKES. The markers are in Edit, not in Record: Record shows many
  clips small, where a hit is too close to its neighbours to take.
- **Nudge.** `Left` and `Right` move the selected clips by the grid;
  `Shift` by 10 ms, `Alt+Shift` by 1 ms. In Edit they move the clip shown.
- **Loop an audio clip.** Drag the loop corner (top right) of an audio
  clip to the right, or LOOP/REPEAT in the menu: the clip plays its audio
  again and again, the repeats marked by thin lines. Nothing is copied:
  trim or slip the source and every repeat follows. A split keeps both
  halves looping in step.
- **A better look at the wave.** Edit draws stereo files as two channels
  (L and R), with dB lines (-3, -6, -12, -18, -24, and -36 and -48 when
  the wave is zoomed) and red marks where the file reaches full scale (it
  clipped when recorded). Each label sits on its line, and only as many
  labels show as fit the lane's height without touching. The WAVE button
  shows how tall the wave is drawn: WAVE AUTO (the default) fits the
  loudest point of the clip's audio to about 80 % of the lane, so a quiet
  take fills the lane too; click for X1, X2, X4 and X8 and round to AUTO
  again (right click: the other way). `Alt+wheel` steps the size up or
  down from where it is. Only the picture changes, never the sound, and
  the clip gain still shows on the wave. A trim edge lights up under the
  mouse. ZERO X in the Edit header turns the zero crossing snap on and
  off (the same switch as Settings, TIME, Audio editing).
- **SPECTRUM** (1.19). The button after WARP shows the clip as a
  spectrogram instead of the wave: time across, frequency up (a log
  scale from 30 Hz to 20 kHz or the file's Nyquist, marks at 100 Hz, 1 kHz
  and 10 kHz), brightness the level over 96 dB, shaded from the lane's
  dark through the track's colour and the accent to white. The clip gain
  moves the shading. A worker thread makes it from the file at three
  levels of detail (a column every 256, 1024 or 4096 frames; files over
  ten minutes start at 1024), the coarse one first, and the view reads the
  level its zoom needs: zoomed out a pixel shows the loudest of the
  columns under it. Until it is there the wave shows with "Making the
  spectrum...". The spectrograms stay in memory (up to 96 MB, the oldest
  go) and in `~/.cache/nirux-audio/nirudaw-spectra/`, checked against the
  file's size and time, so a clip opens at once the next time. Only the
  picture changes, never the sound.
- **The header names what is shown.** The clip's name, and under it the
  track's name. When the clip is named after its track (a frozen or
  rendered track, VOC FROZEN), the second line shows the file the take
  plays instead, and a MIDI clip named like its track shows one line.
- **Waveforms load in the background.** A long file's waveform is read
  on the same worker Record uses (Edit draws a light centre line and
  says "Loading the waveform" meanwhile, and the wave appears by itself
  when it is in), and a file that changes is read again. Moving to
  another clip before it is in stops reading the old one, so a long take
  you left never holds up the next.

### Track templates

SAVE AS TEMPLATE in the track menu the instrument with its
sound, the effects with theirs, the colour, height, volume and pan go to
`~/.config/nirudaw/templates/<name>.json` (`$NIRUDAW_CONFIG/templates`).
The new track panel (`N`) has a TEMPLATE tab (`Tab` cycles the tabs) with
yours and the built-in ones: Kick, Snare and Hat (NIRUSAMPLE from Init,
played as a drum: drop a sample on it), Drone bass (NIRUDRONE, Sunless
Deep), Dark pad (NIRUSYNTH, Mourning Veil) and Vocal (an audio track with
NIRUSTRIP and NIRUVERB). A name typed in the panel names the track. A track
from a template is one undo step. DELETE takes one of yours away.

Three built-in templates are folders, each made in one undo step with its
tracks routed into it: **Drums folder** (DRUMS with NIRUCOMP, holding KICK,
SNARE, TOMS, OH and ROOM), **Guitars folder** (GUITARS with GTR L and GTR R
panned wide and a DI) and **Vocals folder** (VOCALS with LEAD on NIRUSTRIP,
DOUBLE and HARMONY a little lower). SAVE AS TEMPLATE on a folder of your
own saves the folder with everything in it.

### Notes: the project's, a track's and a clip's

NOTES (`Ctrl+Alt+N`, again to close) keeps text with the project: the
lyrics, the tuning, the gear and the settings used, what is left to do.
Its tabs are PROJECT, TRACK (the selected track) and CLIP (the selected
clip). Type as in any text field; `Enter` starts a new line, `Up` and
`Down` move between lines, a paste of several lines keeps them. Every
change is kept at once, and the typing of one note is one undo step.

A track or clip with a note shows a small note mark (a page with lines)
on its header or in the clip's bottom right corner; the mouse over it
shows the note's first lines. COMMANDS (`Ctrl+K`) finds notes by any
word in them ("NOTE GTR L: capo 2"), and running one selects the track
or clip and opens NOTES on it. The project's note goes into the RPP
export as REAPER's Project Notes. Projects without notes are unchanged.

### Markers: drop, name, step through

- `Shift+M` in Record drops a marker at the play position (also while
  playing or recording) and opens its name for typing: `Enter` keeps it,
  `Escape` keeps the number it got (M1, M2...). A double-click on the
  ruler still drops one where you click.
- `Alt+Left` and `Alt+Right` go to the previous and the next marker
  (good moments too); the status line names it and its bar.
- MARKERS (`Ctrl+Alt+M`, formerly GOOD MOMENTS) lists every marker, part,
  song and good moment in time order with its bar, time and length. A
  click (or `Enter`) jumps there; NAME (or `F2`) renames it in the list,
  COL gives it the next colour, X (or `Delete`) removes it. All of them
  are undo steps. Good moments (`Ctrl+M`, `G` in Live) are in the same
  list, in their own colour.

Export can render "between markers" (see Export): the spans from one
marker to the next, the last one to the end of the song, good moments
left out.

### Ripple editing

RIPPLE in the toolbar (between the grid and AUTO, `Alt+P`) has three
settings. OFF (the default) edits as before. TRACK: a delete, a move or
trimming a clip's end moves the later clips on the same track (and its
edit group while group editing is on) by the same amount, so a gap
closes or opens. ALL: everything later follows, on every track: the
clips, the automation, the markers, the parts and songs, the lyrics, the
loop and punch, and tempo and meter changes, as deleting bars does. Each
edit with its ripple is one undo step. RIPPLE is kept in `ui.json` with
the other desk settings. Moving the left edge of a clip does
not ripple.

### Razor edits: time ranges over every kind of lane

`Ctrl` + drag makes a time range over the tracks it crosses: on an empty
part of a lane as before, and now also over MIDI clips and the open
automation lanes. `Ctrl+Shift` + drag adds another range and keeps the
ones there, so several pieces of the song can be lit at once. Then:

- drag a lit range along time to move what is in it (clips are cut at
  the range's edges, automation points come along); hold `Alt` while
  dragging for a copy. What was where it lands is replaced.
- `Delete` takes out what is in the ranges (clips of any kind and the
  open automation), with RIPPLE closing the gap when it is on.
- a right click on a range gives the same menu as before (GLUE,
  EXTEND, LOOP, CLEAR) with DELETE WHAT IS IN THE RANGE first.

Every razor edit is one undo step. `Escape` clears the ranges. Ranges
move in time only (not to other tracks).

### Lock

LOCK in the clip menu and the track menu (`Ctrl+L`: the selected clips,
else the selected track; again to unlock) keeps clips as they are: moves,
trims, nudges, splits, deletes, razor edits and ripple refuse to change
them and the status line says what is locked. A locked track also takes
no new clips. Locked clips and tracks show a padlock. Renaming, colour,
mute and notes still work on them. Insert and delete bars are not
stopped by a lock.

### Colour rules

Settings > TRACKS > COLOUR RULES gives new tracks a colour from their
name, and renamed ones whose colour still came from a rule. A rule is
words and a colour; the longest word that matches wins, short words
(OH, DI) only as a whole word (OH2 counts). The defaults suit the
owner's kind of sessions:

| Words | Colour |
| --- | --- |
| KICK, SNARE, OH, ROOM, DRUM, TOM | BLOOD |
| GTR, GUIT, DI | RUST |
| BASS | NAVY |
| VOC, VOX | BONE |
| SYNTH, DRONE, PAD | PLUM |
| SHAMAN, PERC, FRAME | MOSS |

ADD takes words (with commas) and the colour on the button beside them;
X removes a rule; THE DEFAULT RULES puts the defaults back. APPLY TO ALL
NOW colours every track of the project by the rules in one undo step. A
colour picked by hand in the track menu is never changed by a rule. No
rules: nothing is coloured. The rules are kept in `ui.json`.

## Instruments, presets and effects

The line under a track's buttons in Record shows:

- **the instrument** (NIRUSYNTH, NIRUDRONE ...): click it to open or close
  its window (`F`); right click, or Ctrl+click, to swap it for another
  instrument;
- **the preset** `◀ name ▶`: the arrows and the mouse wheel step through
  its presets (`Ctrl+Left`, `Ctrl+Right` for the selected track; both can
  be learned on a controller as PREVIOUS PRESET and NEXT PRESET). A `*`
  after the name means you changed it since. Click the name for the list:
  type to search, click a preset to hear it, `Enter` or a double-click to
  take it and close the list. The star keeps a preset among the favorites
  at the top, next to the recent ones; the plugins' own windows share
  them;
- **FX n**: the plugins of the track (`Shift+F`). A dot on it means a
  plugin is bypassed.

Audio tracks and busses show the FX button only (`F` opens their first
effect).

The FX panel slides out at the left: the instrument first, then the
effects in the order the sound goes through them. Each row has its bypass
(`B`), OPEN for its window (or a double-click), and remove (`Delete`); drag
a row to move an effect. `+ ADD EFFECT` adds one at the end. The master
has one too (1.10.0): **+N MORE** on the master's effects in Mix (every
look) opens it with all of them.

A preset change is one undo step, is saved with the project, and does not
write automation. Plugin windows open one per plugin, stay above NIRUDAW,
stay open when you change views, and open where they were the last time on
the same screen setup.

A new track (`N` or `Ctrl+T`) asks for the instrument and then its preset
in one go (NO PRESET keeps the plugin's default sound). A new instrument
from the FX panel asks for its preset too.

**Render and freeze** (the FX panel): RENDER plays the track (its MIDI
through its instrument and effects, without the track's fader, pan and
sends) into a new audio track under it, which takes over the fader, pan,
sends and their automation; the source track is muted. FREEZE does the
same and also bypasses the source's plugins, so they use no CPU. UNFREEZE
removes the frozen audio track and brings the source back as it was. Each
is one undo step.

Any view can have its own window (`Ctrl+Shift+D`, or the small arrow on its
tab), for example Mix on a second screen. NIRUDAW remembers where the
windows were for each screen setup; when a screen goes away, its windows
come back into the main window.

### Vary a preset

The die on a track (between the preset name and FX), or **Alt+V** with the
track selected, moves the preset's sound a little: filters, envelopes,
mixes and the like. Output and volume, tuning, seeds, switches and
choices never move, so the sound keeps its level and its character. The
mouse wheel over the die sets how far it goes (5 to 100 %, 20 % at
first). Every press is a new variation and one undo step (Ctrl+Z goes
back); a preset you like is kept with Save as usual. A track without an
instrument varies its first effect.

## Recording

Arm a track (`R`, or its arm button) and press `E`. The keys are REAPER's:

| Key | What |
| --- | --- |
| `E` | record; while recording, throw the take away and record again from the same start (with pre-roll and count-in) |
| `Alt+E` | stop and keep the take |
| `Shift+E` | keep the take and record again from the same start: a new take on top (`T2/2`) |
| `Ctrl+R` | record or stop recording while the song goes on; while it plays without a punch range, punch on the fly (below) |
| `Ctrl+Shift+R` | the record mode: FROM CURSOR, PUNCH RANGE, PUNCH CLIP (below) |
| `Ctrl+Shift+E` | REHEARSE: play the punch without recording |
| `Ctrl+Alt+I` / `Ctrl+Alt+P` | punch in / punch out at the play position (sets the punch range) |
| `Ctrl+Alt+Shift+P` | remove the punch range |
| `Ctrl+Alt+S` | SOUNDCHECK: how to set the input gain (below) |

While it records, the take grows on its track the way REAPER shows it: the
waveform of an audio take, drawn as it comes in, and the notes of a MIDI
take; with loop recording, the pass going on now. The click (`C`)
and a count-in of one or two bars (`Shift+C`) can go to the main outputs or
to a headphone pair (Settings, the device). With pre-roll (`Ctrl+Alt+C`) the
count-in plays the song as well, so you hear where you come in. With the loop on (`L`) and loop takes on, every
pass becomes a take; a clip with more than one take shows `T2/3`, and you
pick the take you want.

### FREE TIME recording: play freely, then let the take set the tempo

For music that breathes (a shaman drum, a ritual piece, a doom riff that
slows down), FREE TIME records without any click and makes the tempo map
from what you played afterwards. It is off until you turn it on:
RECORD > FREE TIME RECORDING in TOOLS (or COMMANDS), or FREE TIME in
Settings, TIME, Record mode. It is saved with the project.

- Turned on, the selected audio track is the **guide** (the track whose
  playing sets the tempo; else the first armed audio track, else the
  first audio track that records). Select another track and turn it on
  again to change it. The status line shows `FREE TIME REC · GUIDE DRUM`;
  a click on the chip turns it off.
- While it is on, the click and the count-in are silent (the click
  button keeps its setting for later). Record as usual: `E`, `Alt+E`,
  punch and loop work as always.
- When a take on the guide is kept, **TEMPO FROM PLAYING** opens on it
  (see Audio tools), titled FREE TIME. Correct the beats as usual;
  **PREVIEW** (`Space`) plays the take (up to two minutes) with a click
  on the map found, A/B (`A`) with a click on the map as it is.
  **KEEP** (`Enter`) sets the map over the take and turns FREE TIME off
  in the same undo step: the click comes back on the new map and what
  you record from then on follows it. **DISCARD** (`Esc`) leaves the map
  as it was and FREE TIME on, so you can record the guide again.
- The tempo is never followed while you play: the map is made after the
  take. For a take played close to the project's tempo, TEMPO MAP FROM
  TRACK (PROCESS > TIME AND PITCH) can follow it too.

### The click: level, sound and subdivision

Right click the click button in the top bar for the **CLICK** menu
(`Escape` or a click outside closes it). The same controls are in
Settings, TIME, Click. They are saved with the project and change the
click at once, also while it plays.

- **LEVEL**: the click's level, -40 to +6 dB (-12 dB by default).
- **ACCENT**: how much louder the first count of a bar is, 0 to 12 dB
  (about 4.4 dB by default, as the click always had).
- **SOUND**: BEEP (the click as it always was, the default), WOOD
  (woodblock), STICK (stick on a rim), CLAVE, HAT (a short closed hi-hat)
  and SOFT (a low, gentle tick for quiet takes). The first count of a bar
  plays a higher or brighter variant. Choosing a sound plays it once.
- **SUB**: OFF, 1/8 or 1/16: quieter clicks between the counts (6 dB
  under them). Off by default; in 6/8 the eighths are the counts already.
- **PREVIEW**: plays one count while the song stands still (the accent and
  a plain count in turn).

Double-click a slider to reset it; the wheel steps it by 1 dB (`Shift`:
0.5 dB). A slider drag is one undo step. The expression pedal for the
click volume (CC 28) still works on top of the level. The click is never
in an export, a render or a bounce, whatever these settings are; old
projects keep the click they had.

The click comes out with the mix (1.7.0): the mix reaches the outputs late
by its own delay (the slowest track's plugin latency, the master effects'
and the limiter's look-ahead, 1.5 ms at least), and the click, the count-in
and the voice cues are delayed by the same, so a hit on the grid and its
click sound together, and a take played tight to the click lands on the
grid (recordings are moved back by that delay, see [Recording](#recording)).
Before 1.7.0 the click was 1.5 ms (or more, with plugin latency) ahead.

### Record modes: from the cursor, a punch range or the selected clips

The **REC MODE** chip sits against the REC button, so the pair reads
`REC CURSOR`, `REC PUNCH` or `REC CLIP`. Click it (right click goes back)
or press `Ctrl+Shift+R` to change the mode; the ruler's right-click menu
has the modes too. In the punch modes the status line says `REC PUNCH` or
`REC CLIP` as well.

| Mode | Where recording starts and what it keeps | Pre-roll |
| --- | --- | --- |
| **FROM CURSOR** (default) | at the play position. The count-in is recorded too, hidden before the clip: if you came in early, drag the clip's left edge out and the early notes are there | COUNT bars (0 to 2; PRE ON lets the song play in them) |
| **PUNCH RANGE** | the punch range on the ruler, tape style (below) | PRE 0 to 4 bars, POST 0 to 2 bars |
| **PUNCH CLIP** | the span of the selected clips is the punch range, like REAPER's auto punch of selected items | the same PRE and POST |

While it records, the growing clip already starts at the cursor, as the
finished clip will. A clip with hidden audio beyond an edge (a count-in, the
round trip before the cursor, or a trimmed edge) has a small notch in that
bottom corner; rest the mouse on the edge and it says how much drags out
(for example `drag out: 480 ms more`). In Edit the dimmed wave beyond the
trim handles is that audio, and the handle under the mouse says the same.

The two small cells at the right of the LCD follow the mode: from the
cursor they are COUNT and PRE (the song in the count-in), in the punch
modes PRE and POST, the punch's pre-roll and post-roll in bars (click to
step, right click back). The same settings are in Settings, TIME.

**The punch range.** `Alt`+drag on the ruler sets it; drag either of its
edges to move it; `Alt`+click on the ruler removes it (FROM CURSOR comes
back). The ruler's right-click menu sets it from the loop, from the
selected clips or from a selection (`Ctrl`+drag over audio), and removes
it. `Ctrl+Alt+I` and `Ctrl+Alt+P` set its in and out at the play position.
Setting a range always switches to PUNCH RANGE, so a range you see bright
is the range that records; a range kept while another mode is on is drawn
dim. In PUNCH CLIP the selected clips' span is drawn red on the ruler.

**REHEARSE** (`Ctrl+Shift+E`) plays the punch pass, pre-roll to
post-roll, with the tape monitoring switching at the punch in and out,
and records nothing: practise the drop-in, then record it. Pressed while
a recording is still finishing (right after Stop) it waits for the clips
and then starts; while you still record it says to stop first. **AUTO REVIEW**
(Settings, TIME, Record mode; off by default) plays a punch back once,
from its pre-roll, right after you recorded it. Any transport key ends the
review. The mode cycle, REHEARSE, PUNCH IN, PUNCH OUT and PUNCH CLEAR can
be learned on a controller (an FCB1010 pedal, Settings, KEYS, LEARN) like
every other action.

Projects from NIRUDAW 1.4 keep working as they did: a project whose punch
range was on opens in PUNCH RANGE, any other in FROM CURSOR.

### Punch in and out (tape style)

In PUNCH RANGE or PUNCH CLIP a punch works like a tape machine:

- **Pre-roll and post-roll.** Record with the transport stopped and it
  starts 2 bars before the punch range (the pre-roll is the count-in) and
  stops 1 bar after it (the LCD's PRE and POST, or Settings, TIME, Punch:
  PRE-ROLL 0 to 4 bars, POST-ROLL 0 to 2 bars).
- **Tape monitoring.** An armed track that monitors on AUTO plays its own
  clips before and after the range and lets you hear your input only
  inside it, switching smoothly at each punch point.
- **A new take on the clip.** A punch over an audio clip does not lay a
  second clip on top: it becomes a new take of that clip, lined up in
  time, and the clip's comp plays old, new, old. The old take stays on its
  lane (`Alt+T` shows the lanes) and one undo puts everything back. Where
  the range has no clip, the punch becomes a clip of its own.
- **Record handles.** The whole pass is kept in the file, so each punch
  point is a crossfade centred on it, with sound from both sides: 20 ms
  equal power by default (Settings, Punch: CROSSFADE 5 to 80 ms).
- **Smart boundaries** (on by default): each punch point may move up to
  80 ms, to just before the next attack (a note's start is never
  crossfaded) or to a quiet place. It never moves off a clip's edge into
  empty space, never before bar 1, and a plain recording's take never
  starts before the point where recording started (what the round trip
  brought in before it stays in the file as a handle).
- **Loop and punch.** With the loop on, every pass is a take inside the
  range and the newest plays.
- **MIDI.** A MIDI punch inside a MIDI clip (MIDI over a clip set to NEW
  CLIP OR TAKE) becomes a new take of that clip, comped in over the range.
- **Grouped tracks** get the same punch points, so close and far
  microphones stay in phase.

**Punch on the fly.** From the cursor, press `Ctrl+R` (or the REC
button) while the song plays: recording punches in right there. Press it
again to punch out, and again to punch back in; Stop ends. Each stretch is
a take on the clip under it with the same crossfades. With the loop on,
the first in and out you play is the range of every pass after it.

**Record mode per track** (the track menu): **NEW TAKES** (the default)
puts recordings over clips on take lanes, the newest playing, and opens
the lanes when the recording ends so you can comp right away.
**REPLACE (TAPE)** makes a plain recording replace what it covers, like
tape: it becomes the playing take over just that stretch, the old one
kept as a hidden take (the lanes stay closed; `Alt+T` opens them).

**MIDI over a clip** (Settings, TIME, the button under LOOP RECORDING)
decides what a MIDI recording does where a MIDI clip
already is:

- **NEW CLIP OR TAKE** (the default): a new clip on top; one that starts
  where the old clip starts becomes its next take.
- **MERGE (OVERDUB)**: the notes you play go into the clip under them, and
  the clip grows to hold them. With the loop on, every pass adds to the
  same clip, so a drum pattern or an arpeggio builds up pass by pass (loop
  takes are not made in this mode).
- **REPLACE**: in the time you played over (from where the recording
  started to your last note, or the punch range, or the loop), the old
  notes and controller moves go and yours come in; notes held into that
  time end where it starts.

Each recording is one undo step.

Audio is written as 32-bit float WAV while it records, in a way that
survives a crash or a power cut. Recordings are moved back by the
interface's round trip latency, so they line up with what you heard: the
latency NIRUDAW measured with a cable (the LOOPBACK TEST in Settings, the
device), or the one the audio system reports. Since 1.5.0 they are also
moved back by the mix's own delay (the master limiter's look-ahead of 1.5
ms, and the latency of the slowest track's plugins): you play along to a
mix that reaches the outputs that much late. Recordings before 1.5.0
stay where they are.

Plugin delay compensation follows a latency that changes after a plugin
was made (1.7.0): NIRURIG reports its NAM capture's latency from the start
(the latency of a 48 kHz capture at the project's rate, as NIRUNAM does),
and a capture at another rate (a 44.1 kHz capture in a 48 kHz project)
changes it once it has loaded; NIRUDAW then lines the tracks up again as
soon as the transport stands still (never while playing, where the jump
would click). Exports and renders start again with the new latency, so
they are exact from the first sample, and they drop the whole mix delay
(plugin latency included), so a track with a latency plugin is on the
grid in an export too.

### Time offset

**TIME OFFSET** in the track menu (audio and instrument tracks) moves the
track's notes and audio clips later (positive) or earlier (negative),
-100 to +100 ms in 0.1 ms steps, sample accurate, in playback and in every
export, render and bounce alike. Use it for a sample with a slow attack,
a player who drags, or an instrument whose latency is not reported.
TIME OFFSET  +0.0 MS  > opens its page: 1 MS EARLIER, 0.1 MS EARLIER,
0.1 MS LATER, 1 MS LATER and NO OFFSET (the menu stays open; `Left` and
`Right` step 1 ms, with `Alt` 0.1 ms). The wheel on the row steps it too
(1 ms, `Alt`: 0.1 ms). A track with an offset shows it on its header
("+1.5 MS"); `Alt+wheel` on that mark steps it by 0.1 ms (`Alt+Shift`:
1 ms). A run of steps is one undo step. Earlier reads ahead: a clip that
starts the song plays from inside it. The clips stay where they are drawn
(the offset is the track's, not an edit), live input and automation are
not moved, and projects from before 1.7.0 have no offset.

MIDI from every keyboard goes to the armed instrument tracks, or to the
selected instrument track. When another track is armed, the status line
says once which track the keys play ("The keys play SYNTH (armed)").
The piano keys at the left of Edit, hearing notes and the drum rows
always play the clip's own track, armed or not. A tap shorter than an
audio block (a pad hit, a quick click) still sounds: its note-off waits
for the next block. **Always capture**: NIRUDAW keeps what you
played even when nothing records; `Shift+R` makes a clip of the last
phrase on that track, where you played it.

**Retro capture** does the same for audio. NIRUDAW always keeps the last
two minutes of every armed or monitored audio input, even when nothing
records. `Alt+R` makes an audio clip of what was just played on each of
those tracks: from the first sound to the last, placed where you played
it while the transport ran, or at the play position when it was stopped.
The files are called `<TRACK>-RETRO-<time>.wav`. How much is kept (off,
30 seconds, 1, 2 or 5 minutes) is in Settings, Audio; the memory is
reserved when a track is armed, about 46 MB per stereo input for two
minutes at 48 kHz.

### Cue mixes: a headphone mix for each player

Up to four cue (headphone) mixes, CUE 1 to CUE 4, each with its own level
and pan for every track, taken before the track's fader: the main mix and
the cue mixes do not move each other. A singer can have more voice and
less guitar while you mix on the speakers as you like. Cue mixes are what
the players hear only: an export, a render or a freeze never has them.

In Mix, the header has `MIX` and `CUE 1` to `CUE 4` (`Alt+Shift+C` steps
through them). With a cue shown, the strips' faders and pans set that cue
(a lit dot on the button means the cue plays), the master fader is the
cue's own level, and a row of buttons comes under the header:

- **CUE n ON / OFF**: the cue plays or not. Off, CUE 1's outputs carry
  the main mix as before.
- **COPY MAIN MIX**: the cue starts from the faders and pans as they
  stand, and turns on. Tracks that go to a bus are heard through the bus.
- **CLICK**: the click (and the voice cues) in this cue, at its level.
- **MORE ME +3**: the armed tracks 3 dB louder in this cue (a track not
  in it yet comes in at its fader level first).
- **-** and **+**: the whole cue a dB down or up.
- **CLEAR**: every track out of the cue.

A track that is not in a cue is silent in it (its fader at the bottom,
`-inf`), so a track added later is not in the cues until you raise it or
COPY MAIN MIX again. A muted track is out of every cue too, but a muted
or lowered VCA fader leaves the cues as they are (see VCA faders).

Where the cues play is per device, in Settings > Device > OUTPUTS: CUE 1
on the device's cue outputs (the same pair as the CUE row on the Device
page), CUE 2 to 4 on any other pair. On a UMC1820, for example: speakers
on 1-2, CUE 1 on 3-4 (the front headphone jack), CUE 2 on 5-6 and CUE 3
on 7-8 into a headphone amplifier. CUE 2 to 4 need JACK (PipeWire's JACK
is fine); on ALSA only the main outputs and CUE 1 play. On a device with
two outputs a cue can share them with the speakers.

The cue mixes are saved with the project; every change is one undo step
(a fader drag is one step).

### Loopback test: check the interface with a cable

Settings, DEVICE, **LOOPBACK TEST >** (also from the TEST page) checks
with one patch cable that recordings land exactly where they should on
this interface. It is a guided page:

1. Connect OUTPUT n to INPUT m with a cable (choose them with the OUTPUT
   and INPUT buttons). A second cable from OUTPUT n+1 to INPUT m+1 also
   checks grouped tracks; with one cable set SECOND to OFF (or leave it,
   the check is then skipped).
2. Turn the monitors down: the test plays clicks and noise on that output.
3. **TONE** plays a tone on the output; set the input gain so the input's
   meter shows about -12 dB, then stop the tone.
4. **RUN THE TEST**. It takes about half a minute; the device is the
   test's meanwhile (NIRUDAW closes it, the test opens it, NIRUDAW opens
   it again after), so nothing else plays. The page shows each step.

The test records through NIRUDAW's own recording path, on a test project
of its own (your project is not touched), and checks:

| Check | What it means |
|---|---|
| LATENCY | the round trip, measured five times; every run must hear the click and agree to 1 frame |
| LEVEL | how loud the cable brings it back; a quiet return (below -30 dB) is a warning, a clipping input a failure |
| RECORD ALIGNMENT | noise played through the mix and recorded back lands within 1 frame of where it was played |
| POLARITY | the signal does not come back upside down (a cable, a patch bay or the interface flipping it) |
| GROUP PHASE | two inputs recorded together in an edit group are on the same frame (needs the second cable, else SKIP) |
| REAMP ALIGNMENT | a reamp pass (the DI out, the return in) lands within 1 frame |
| PUNCH PLACEMENT | an auto punch becomes a take exactly from punch in to punch out |
| GROUP PUNCH | a grouped punch cuts both tracks at the same frames |
| CROSSFADES | around the punch boundaries the comped recording is as clean as elsewhere (no click, no dip) |

Each line says PASS, FAIL, WARN or SKIP with the number measured and the
limit, and what to do when it failed. The report is saved as text and
JSON in `~/.local/share/nirudaw/loopback/` (the file names are on the
page). When the measured round trip differs from the stored one, **USE
THIS ROUND TRIP** stores it for the device, and recordings move by it
from then on. **MEASURE THE ROUND TRIP ONLY** is the quick measurement
without the recording checks; it stores the round trip at once.

From a script: `nirudaw loopback-test --out 3 --in 8` (channels count
from 1; `--second 4,7` names the second cable, `--one-cable` leaves it
out, `--device ID` picks the device, `--latency FRAMES` checks a round
trip instead of measuring one, `--json` prints the report as JSON,
`--report FILE` saves it there, `--no-save` does not save it). The exit
code is 0 for PASS, 1 when a check failed, 3 when nothing came back (no
cable, the input turned down) and 2 when the test cannot run (no such
device or channel). Run it while NIRUDAW is closed, or from the page:
the device is used by one program at a time on ALSA.

### Reamp

A guitar recorded DI can be played out to an amp (through a reamp box)
and recorded back, lined up with the DI. Right click the DI track's
header, **REAMP...**:

1. Choose the OUTPUT the DI goes out on (to the reamp box or the amp) and
   the INPUT the amp comes back on (its microphone, or the box's return).
2. **MAKE THE REAMP TRACK** adds "GTR REAMP" right below the DI, in an
   edit group with it (so edits to one are made to both), recording that
   input, armed. The DI track is disarmed.
3. Press REC. While the reamp track records, the DI plays out on that
   output alone (nothing else is heard there: the DI as its clips play,
   before its effects and fader), and the return is recorded and moved by
   the measured round trip only, so it lines up with the DI to the frame.

Record again for another take, use a punch range or loop takes: the reamp
track records like any track, and the DI goes out whenever it records.
The DI goes out even when the DI track is muted, so mute it to hear only
the amp. An output above 2 uses the cue pair for the pass (headphones on
the cue outputs hear nothing then); outputs 1 and 2 carry only the DI on
that side while it records. Without a measured round trip the panel says
so: run the loopback test first, or the return lands late by the
interface's latency.

### Playing NIRURIG live with a foot controller

A MIDI foot controller (a Behringer FCB1010, a Morningstar, an M-Vave
Chocolate, any USB MIDI board) plays NIRURIG on an audio track while the
track is armed or monitored: NIRUDAW passes the live MIDI of its inputs to
the effects that ask for it (NIRURIG 1.4), so program changes pick
presets from NIRURIG's banks or set list, footswitches turn pedals on and
off, and an expression pedal moves the wah or the volume. A track that is
not played live does not hear it, and no other effect does. The banks,
set lists, mappings, LEARN and the stage view are in NIRURIG's LIVE and
MIDI pages (see `plugins/nirurig/NOTES.md`, Live).

### The DI is always kept

NIRUDAW records what comes in, before the track's effects. A guitar
played through NIRURIG or NIRUNAM (or any amp, pedal or effect on its
track) is recorded as the clean DI, and the amp plays on the take live. So
the amp can be changed at any time after recording: right click the track
header, **SWAP AMP (THE TAKE IS THE DI)...** opens the presets of the
track's amp (NIRURIG or NIRUNAM first, else its first effect), and every
take on the track plays through the new sound at once. REAMP sends these same takes out as the DI.
Takes, comps, TAKES TO TRACKS, BEST TAKE and DELETE UNUSED TAKES all work
on the DI takes; there is no second copy to keep track of.

The one recording that is not dry is Live recording: it writes every
track after its effects and fader, the show as it was heard. There a
track through an amp also writes its dry input next to it:
`03-GTR.wav` is the guitar with the amp and `03-GTR-DI.wav` the DI,
started and stopped on the same sample, so the two line up exactly (a
plugin's own delay stays in the amp file, as it was heard). A track
counts as "through an amp" when it has an effect that is on and changes
the sound; a tuner (NIRUTUNER), NIRUUTIL and the reference player alone do
not. **KEEP DI IN LIVE RECORDINGS** in the track menu turns it off for a
track (it is on by default). The DI files are in the Live take's folder,
so DISK AND MEDIA counts them with the Live recordings.

### Sample my instrument

**SAMPLE MY INSTRUMENT...** in an audio track's menu (1.19) makes a
NIRU-INST pack of the instrument that plays into that track (a frame
drum, a singing bowl, a bass, a drone) and a NIRUSAMPLE track that plays
it. The panel:

- **NAME**, then the kind: **PERCUSSION** (ZONES, CENTER, EDGE, RIM, RUB
  and MUTED by default, typed as a list or with ADD ZONE and REMOVE LAST;
  each zone is a key from C2 up), **PITCHED** (LOWEST NOTE, HIGHEST NOTE,
  EVERY n semitones; SUSTAINS for notes that are held and looped) or
  **DRONE / TEXTURE** (long takes with a loop). VELOCITY LAYERS and ROUND
  ROBINS are 1 to 5 each. SORT BY LEVEL files each hit under the layer its
  level says; DENOISE (off) takes a gentle 10 dB of the room's noise away.
- **RECORD** arms the track when it is not armed and records with the
  engine's own recording (a take on the track, as always). Play the cells
  in the order NEXT says ("HIT CENTER, SOFT, TAKE 1 OF 3"), then **STOP**:
  the take is read on a thread of its own and every hit is put in its cell.
  Another RECORD goes on from the next empty cell. The grid shows each
  cell (lit: recorded, framed: next); click a cell and REDO to record just
  that one again; NEW starts over.
- **MAKE PACK** (a thread of its own) trims every hit 2 ms before its
  attack, ends it where its tail is within 4 dB of the noise floor with a
  fade, brings the pack to one level (the loudest hit at -1 dBFS, at most
  +30 dB) so the layers keep their distance, names pitched notes by the
  pitch they have ("Planned A2, heard G#2" when they differ), finds a loop
  for drones and sustains, and writes 24-bit 48 kHz WAV files
  named as the NIRU-INST spec says (`NAME_NOTE_vN_rrN.wav`) with
  `pack.toml` (and an SFZ for percussion) into
  `~/Music/Instruments/NIRU Instruments/NAME` (NAME-2 when the name is
  taken by another pack). The pack is checked (names, format, attacks,
  that NIRUSAMPLE reads it); what it found is listed under the button.
  Then a NIRUSAMPLE track in MULTI plays it, as one undo step.

The recording and the session are kept in
`~/.local/share/nirux-audio/own-instruments/NAME/` on this computer only
(RESUME in NIRUSAMPLE's INSTRUMENT page goes on from there). NIRUSAMPLE
has the same wizard on its INSTRUMENT page, with a live grid, TRACK
INPUT, DESKTOP AUDIO or any audio input as RECORD FROM, and HARDWARE
(MIDI): autosampling of a hardware synth (see NIRUSAMPLE's notes).

### Soundcheck: set the input gain

Before a take, arm the track and press `Ctrl+Alt+S` (or right click the
track header, **SOUNDCHECK (SET THE GAIN)**), then play the loudest part
of the song for about ten seconds. NIRUDAW listens to the input (the
track does not need to be armed when you start it from its menu, and
every armed audio track is checked at the same time) and says, in words,
how to set the gain on the interface:

- *Good: peaks around -12 dBFS, average -24 dBFS. Leave the gain as it is*
  when the loudest peaks land between -15 and -9 dBFS. That leaves 9 dB or
  more for the loudest moment of a real take, and 24-bit or float
  recording has plenty of room below.
- *Too hot: turn the gain down about 4 dB* above -9 dBFS (it says when
  the headroom is very small, above -6 dBFS).
- *Too quiet: turn the gain up about 9 dB* below -15 dBFS.
- *It clipped: turn the gain down at least 12 dB, then check again* when
  the input reached full scale (how far over it went cannot be known).
- *No signal* below -60 dBFS: check the cable, the input and the preamp.

The panel shows a time bar, and for each track a meter with the good
range in green, the average as a bar, the true peak as a line (4x
oversampled, so peaks between samples count), and the numbers: PEAK, TRUE
peak and AVG (the average of the moments you played, so pauses do not
pull it down). Turn the gain and press AGAIN; STOP or closing the panel
ends it. The advice is rounded to whole dB and aims at -12 dBFS.

### Recording safely

**Low latency** (TOOLS > RECORD > LOW LATENCY, or `Ctrl+Alt+L`; while
it is on the status line shows LOW LATENCY, and a click on that chip
turns it off): plugins that delay the sound (a look-ahead limiter or
compressor, a linear-phase EQ, oversampling) make playing through an armed
track feel late. With low latency on, those plugins are left out of the
armed tracks while they are armed, and the other tracks no longer wait for
them, so what you hear while you play comes at once. The header's FX button
says `LL 1/3` (one of three left out), its tooltip and the FX panel name
them, and the status line says `LOW LATENCY 1 BYPASSED`. Nothing is
changed in the project: the recording is the dry input as always, and
saving, rendering and exporting play every plugin. Disarm the track or
turn low latency off and the plugins play again.

**Record safe** (the track menu: RECORD SAFE): the track cannot be armed
(its arm button shows a padlock), so a finished take is never recorded
over by mistake. RECORD SAFE OFF in the same menu unlocks it.

**Disk space**: while an audio track is armed, the status line shows how
much recording time the project's disk has left for the armed inputs
(`DISK 3 H 12 MIN`; 32-bit float files, so a mono input at 48 kHz uses
about 690 MB an hour). Under five minutes it turns amber and the status
line warns once; a recording that gets within ten seconds of a full disk
stops by itself, and every file is closed with a right header, so the take
is kept up to there. A recording does not start when there is no room. If
a file cannot be written at all (the disk filled up from somewhere else),
the recording stops the same clean way and says why.

**Clip warning**: while it records, a track whose input reaches full
scale shows `CLIP VOC 2` in red in the status line. The places are marked
on the take (small red flags on the clip, at most four a second), and
when the recording ends the status line says which tracks clipped.
`Alt+K` jumps the play position to the next mark (round to the first),
`Alt+Shift+K` to the previous one. The clip menu of a clip with marks has
CLIP MARKS (n): NEXT and PREVIOUS CLIP MARK (in that clip), each mark by
its bar and beat, and CLEAR THE CLIP MARKS (one undo step). The marks
TUNING CHECK leaves are in the same row (see Audio tools).

**Take recovery** (1.20): see [Take recovery and a second
copy](#take-recovery-and-a-second-copy) below.

**Tuner**: while the transport stands still, an armed audio track shows a
tuner in its header (the left of the plugin line, or next to the name in
a low track): the note, a needle and the cents, green within 3 cents. It
is NIRUTUNER's detector reading the track's input (A4 = 440 Hz); it goes
away while the song plays or records, and nothing runs when no audio
track is armed.

### Take recovery and a second copy

The audio of a take is on the disk while it records (its header is made
right every few seconds), but the clip is made when the recording stops
and reaches the project file at the next save or autosave. From 1.20 a
take is not lost when NIRUDAW stops in it or just after it (a crash, a
power cut, a killed engine):

- **The record journal.** When a recording starts, NIRUDAW writes
  `recjournal.json` in the project folder: per armed audio track the
  file, its channels and where it plays, and the count-in, punch and
  loop that shape its clip. It is updated when the audio really starts
  (the exact sample), at every loop pass and when the recording stops.
  It is written on a thread of its own (never the audio thread), so a
  recording starts at once whatever the disk is doing, and it costs
  nothing while nothing records. A save of the project
  (`Ctrl+S`) takes this session's finished takes out of it again; an
  autosave does not (you might open the older project file instead).
- **RECOVER n TAKES.** When a project opens and the journal names takes
  that a NIRUDAW which stopped recorded and the project does not have, a
  dialog lists them: the track, how long
  the take is, where it plays, when it was recorded, and CUT SHORT for a
  take NIRUDAW stopped in. **RECOVER ALL** (`Enter`) puts every take
  where it was recorded, as one undo step; tick takes (a click or
  `Space`, `Up`/`Down` to move) for **RECOVER CHOSEN**; **DISCARD**
  recovers none (their files stay until CLEAN UP UNUSED AUDIO removes
  them); **LATER** (`Esc`) asks again at the next open.
- **Where a recovered take goes.** The clip is the one the stop would
  have made: from the cursor (the count-in and the round trip before it
  hidden as handles), trimmed to a punch range, loop passes as takes.
  A take recorded where a clip starts becomes a take of that clip (like
  `Shift+E`); a tape-style punch comes back as a clip of the punch range
  on top, not as a take inside the old clip. A track deleted since comes
  back as a new audio track with its old name. A file whose header the
  crash left short is repaired first, so every written sample is kept.
- **MIDI takes too (1.21).** Recorded MIDI is held in memory until the
  recording stops; now every note, controller, pitch bend, aftertouch and
  program change played also goes to `recjournal/<take>.midi` in the
  project folder, a few times a second, on the journal's thread (the
  audio thread only hands the events over, as before). The dialog lists
  a MIDI take as `SYNTH MIDI, 24 NOTES` and recovering it makes the clip
  the stop would have made: from the bar where it was played (or the
  cursor, or the punch range, or the span punched in on the fly), loop
  passes as takes, with RECORD QUANTIZE and the MIDI record mode as they
  were when it started (MERGE adds to the clip there, REPLACE replaces
  in it, a punch inside a clip becomes a comped take of it). A MIDI take
  whose notes the project already has (it was saved or autosaved before
  the crash) is not offered. A deleted instrument track comes back with
  its old name and instrument. The `.midi` files go with their journal
  entries.

**Second copy** (Settings, the device, SECOND COPY WHILE RECORDING): type
a folder on another disk (a USB disk, say `/media/usbdata/rec-copy`) and
press USE (or `Enter`); OFF turns it off (the default). Every take is
then also written to `FOLDER/PROJECT/media/...` as it records, like
REAPER's secondary recording path: the disk thread hands the very bytes
it writes to a thread of the copy's own (never the audio thread), so the
copy is identical to the take and a slow or sleeping disk never holds the
take up. A second copy that cannot be made or stops (the disk is gone or
full, or more than about 20 minutes behind) is said in red once, and the
take itself records on as always. The folder
is a setting of this computer (settings.json `second_copy`), not of the
project. Live recordings are not copied.

### Comping: the best of every take

A clip with more than one take (loop passes, or `Shift+E` on top) can be
comped: the best sections of each take put together into one performance.
Select the track and press `Alt+T`: its clips open their takes as lanes
(T1, T2, ...), the sections that play lit in the track's colour.

- **Drag across a take's lane** and that stretch comes from that take; the
  edges follow the grid when snap is on.
- **Click a take's lane** and the whole section under the mouse comes from
  that take.
- Sections meet with a crossfade, so a cut never clicks. Each boundary
  has its own: drag the boundary (the line with the tab, on the lanes or
  at the bottom of the clip) to move it, drag the edges of its box to make
  the crossfade 5 to 200 ms long, and right click it for the length and
  the shape (LINEAR, SMOOTH equal power, FAST, SLOW). New comps cross over
  20 ms equal power; comps from NIRUDAW 1.2 to 1.4 keep their 10 ms until
  you edit them, so older projects sound exactly as they did.
- The badge reads `COMP`; clicking it turns the comp off (that take plays
  the whole clip, `Ctrl+Z` brings the comp back). Every swipe is one undo
  step. `Alt+T` again closes the lanes; the comp stays.
- In the audio editor (Edit), a comped clip has a comp strip under its
  wave: which take plays where, and every boundary's crossfade box. Drag
  a box to move the boundary, drag its edges for its length and right
  click it for the length and shape, as on the comp lanes. An edit group
  follows (each mic gets the same boundary).
- Audio and MIDI clips comp the same way (a MIDI comp takes the notes that
  start in each section from its take). Trimming, splitting and moving the
  clip keep the comp in place. The REAPER export (`.RPP`) carries the take
  that is shown, not the comp.

**Named comps.** A clip can keep several comps, COMP 1, COMP 2 ..., and
one of them plays: a verse comp and a wilder one, to choose later.

- The clip menu's **COMPS** (under TAKES) lists them with a tick on the one
  that plays; click another to hear it. NEW COMP FROM TAKE N starts a comp
  from the take that plays, whole (swipe the lanes to build it), DUPLICATE
  COMP copies the one that plays to try a change, RENAME COMP... names it
  ("CHORUS BEST"; empty gives the number back), DELETE COMP takes it away
  (never the last one).
- On the comp lanes the header has a **comp chip** with the name of the
  comp that plays; click it for the same list. The badge reads `C2` while
  COMP 2 plays.
- `Alt+Shift+T` plays the next comp of the selected clip (or of the clip
  at the play position on the selected track).
- Every step is one undo step. An edit group switches together (all the
  drum mics play COMP 2). Trims, splits and DELETE UNUSED TAKES keep every
  comp (the takes another comp uses stay). Glue, render, export and the
  REAPER export use the comp that plays. Every comp keeps its own
  boundary crossfades, so switching never clicks. Older projects open
  with their comp as COMP 1.

### Take tools: stars, colours, tracks, cleanup

The clip menu's TAKES submenu has a row per take: PLAY TAKE n, STARS (OFF
or 1 to 5) and a colour (NO COLOUR takes it away). The comp lanes show
each take's stars and colour, and a red CLIP where its input clipped
while it was recorded.

- **Alt+1 to Alt+5** give the take under the mouse that many stars
  (Alt+0 takes them away): the lane under the mouse in the comp lanes,
  else the take playing there in the clip, else the selected clip's take.
  The keys can be changed in Settings > KEYS.
- **TAKES TO TRACKS**: every take on a track of its own right below
  (copies of the track with its sound, without its other clips, named
  "VOC T1", "VOC T2"...), each a plain clip at the same place. One undo
  step; the original track stays as it was.
- **DELETE UNUSED TAKES** (and ...IN ALL CLIPS): keeps the take that plays
  and those a comp uses; the stars and colours stay with their takes.
  One undo step. Then NIRUDAW asks about the files of the takes that went
  (files another clip, in any song, still plays are never asked about).
  The menu says how much disk each choice frees:
  - DELETE n FILES: nothing uses them any more.
  - ... FORGET n UNDO STEPS: undo steps (or the saved project file) still
    have them. Those undo steps are forgotten and the project is saved
    first, so nothing points at a missing file.
  - ... FORGET n AUTOSAVES: autosave versions of the project
    (`Ctrl+Alt+O`) still have them; those autosave versions are deleted
    too (and the undo steps that have them).
  - KEEP THE FILES.
  Versions you saved with `Ctrl+S` are never deleted here: a file one of
  them uses stays, and the menu says how much they keep. After deleting,
  the status line says how much was freed and what was forgotten. The
  same menu opens in Mix and Live (from DISK AND MEDIA).
  Deleted files cannot be brought back. Only files in the project's media
  folder are ever deleted, never while recording, and show mode refuses.

**A clip inside another.** In a new project an audio clip placed wholly
inside another on the same track plays on top of it, with a 20 ms
crossfade at both of its edges (the clip's own crossfade length when it
has one). Projects from before 1.4.1 play both together, as they did;
Settings, TIME, INSIDE PLAYS ON TOP changes it (it was a row in the clip
menu before 1.6.3).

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
| `Q` / `Shift+Q` | quantize / the quantize strip (strength, what moves, swing, groove, record quantize, humanize) |
| `H` | humanize |
| `G` | legato |
| `S` / `J` | split at the mouse (audio) or the play position / join MIDI clips (no render; `Ctrl+J` glues and renders) |
| `Ctrl+D`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | duplicate, copy, cut, paste at the play position |
| `1` to `7`, `T` | grid, triplets |
| `D` | draw mode |
| `K` | scale lock |
| `Tab` | the next note (you hear it) |
| `Delete` | delete |
| `+` / `-` / `Shift+Z` | zoom in, out, to the selected notes (all notes with none) |
| `A` | hear notes on or off (on at the start) |
| `Insert` | step input on or off |
| `Shift+M` | mute or unmute the selected notes |
| `Shift+I` | the note inspector |
| `Shift+K` | only the scale's rows |
| `Shift+V` | notes coloured by velocity |
| `Ctrl+I` | invert the selection |

With the mouse: click to select (Shift adds), drag to move (Alt copies,
Shift keeps to one direction; a selected note moves the whole selection),
drag an edge to change the length, double-click to draw or delete,
right-drag over notes to erase them. `Ctrl`+click a note splits it there.

**Selecting many**: in select mode drag on empty space (Shift adds). In
DRAW (`D`; a new clip opens in it) a click on empty space draws a note,
and `Ctrl`+drag on empty space selects instead (`Shift`+drag or
`Ctrl+Shift`+drag adds to the selection). `Ctrl`+drag selects in select
mode too. The band starts once the pointer has moved 3 pixels, so a
`Ctrl`+click on empty space changes nothing. The hint line under the view
says what the mouse does in the mode you are in.
`Ctrl`+drag a selected note's edge stretches the whole selection in time
from its other end (drag the end twice as far: half speed). `Alt`+click
a ghost note (GHOSTS on) edits that track's clip and keeps the zoom, so
you can move between the parts of an arrangement without losing your
place.

**The header's groups** (1.17): the buttons stand in four groups, each
under a small label. **VIEW** is what shows (HITS, the key and scale or
the drum rows, the velocity and CC4 lanes, GHOSTS), **WRITE** is how new
notes go in (DRAW, STEP, VEL, DRUMMER or GENERATE), **GRID** is the grid,
triplets, SNAP and QUANTIZE, and **PLAY** is HEAR and FOLLOW. A toggle
that is on is filled with the theme's accent colour. In a narrow Edit
(the Record split, a small window) the groups go on two rows: VIEW and
WRITE above, GRID and PLAY below. The hint line under the view keeps
whole parts and ends with "? all keys" when it must be short; `?` shows
every key.

**A looped clip** (1.17): past its own length the editor shows the
repeats the loop plays, dimmed, with "LOOP 2 OF 4" over each (lit while
the playhead is in it). The repeats are the source played again: they
cannot be edited on their own. A click on a repeat scrolls back to the
source, and an edit there changes every repeat. The track's other MIDI
clips in view show as dimmed notes too, named "NAME: CLICK TO EDIT";
a click opens that clip.

**The Record split** (1.17): when a clip opens in the Edit pane under
Record, the pane takes the keys, and the strip over it says **KEYS:
EDIT** with a line in the accent colour. `Escape` gives the keys back to
the arrange (KEYS: ARRANGE), and a second `Escape` closes the pane; a
click in either pane gives it the keys.

**The note menu**: right click a note (it is selected, or the selection
it is in stays) for CUT, COPY, PASTE, DUPLICATE, DELETE, MUTE (a muted
note stays where it is, drawn as an outline, and is never played or
exported), SELECT (all in the bar, the same pitch, SOFT, MID or LOUD
velocities, every 2nd, 3rd or 4th note or chord, everything from the
play position on, INVERT), QUANTIZE at 25, 50, 75 or 100 %, HUMANIZE,
TRANSPOSE -12, -1, +1, +12, SNAP TO SCALE, VELOCITY (set 32 to 127, scale
50 to 150 %, SPREAD to compress or expand the differences around their
average, ramp up or down over the selection in time), LENGTH (FIXED to
the grid or a note value, LEGATO, SPLIT AT CURSOR, GLUE, FIX OVERLAPS so
a note ends where the next one of its key starts, REMOVE DUPLICATES),
TRANSFORM (STRUM UP or DOWN with 10 to 80 ms between the strings, the
chord still lets go together; ARPEGGIO UP, DOWN, UP-DOWN or RANDOM in the
grid's note value over each chord's length; REVERSE; INVERT AROUND the
clicked key; HALF or DOUBLE SPEED; FILL TO THE CLIP END, which repeats
the selected bars until the clip ends), VARY (about a third of the notes
move a step or two, in the scale when one is chosen, and velocities
change a little), GENERATE, CHORD FROM NOTE (major, minor, sus2, sus4,
7th, maj7, min7, power, octave, or a triad of the chosen scale) and VIEW
(the inspector, scale rows, velocity colours). Right click empty space
for PASTE HERE (at the click), SELECT ALL, SELECT FROM HERE ON, INSERT
BAR (the notes from that bar on move a bar later and the clip grows),
GENERATE and VIEW. Each is one undo step.

**The note inspector** (`Shift+I`, or VIEW > INSPECTOR) is a strip under
the header for the selected notes: how many, the chord they make (like
Am7 or C/E), and AT (bar.count.tick), LEN, KEY, VEL and CH. One value
when all notes share it, else the range. Drag a field up or down to move
every selected note by the same steps (Shift: finer), use the wheel for
one step, or double-click it and type one value for all (`3.2.480`,
`1/8` or `0.5`, `C4` or `60`, `100`, a channel 1 to 16) and press Enter.
CHANCE and RATCH (below) work the same way. MUTE mutes or unmutes them.
Without the inspector the chord name shows in the roll's corner when two
or more notes are selected.

**Chance and ratchet** (the note menu's PLAY, or the inspector): a note's
**CHANCE** is how many percent of the passes it plays (100 % always, 0 %
never). Which passes is decided from the note and the turn of the loop,
so the loop varies from one turn to the next, every start plays the same
way, and an export renders the same notes every time. A **RATCHET**
repeats the note 2 to 8 times inside its length (each hit 3/4 of its
step), for rolls and stutters. A note with a chance has a dotted top and
a fainter body; a ratchet shows a tick where each repeat starts. A MIDI
file or a REAPER project gets the ratchet's hits and every note with a
chance (chance is NIRUDAW's own). Projects with chance or ratchet notes
need NIRUDAW 1.4 or newer. A note with a chance that plays on this turn
also sounds when you start the song in the middle of it. **REROLL
CHANCE** (the note menu's PLAY in Edit) gives the clip a new roll of the dice:
other notes play on other turns, as reproducible as before (one undo
step; 1.4.0 opens such a project and plays the old roll).

**The quantize strip** (`Shift+Q`): STRENGTH; what moves (STARTS,
STARTS+ENDS, ENDS, or LENGTHS to whole grid steps); SWING (every second
grid step later, 54 to 75 %; 66 % is a triplet feel); GROOVE (take the
timing and accents of another clip: a MIDI clip's notes or the hits found
in an audio drum loop, on the current grid; Q then pulls the notes
toward that feel; a long audio clip is read for up to 16 bars or 90
seconds, from its first hit, and folded onto a one or two bar pattern); and REC Q, record quantize: recorded MIDI
lands on the grid (the setting is the project's; also in Settings >
TIME, RECORD QUANTIZE OFF, 1/16 or 1/8). The grid is the song's,
so a clip that starts off the grid still lands on it.

**Scale rows** (`Shift+K`): with a scale chosen the roll shows only its
keys, one row each, named. Drawing and moving stay in the scale. **Velocity
colours** (`Shift+V`) paints notes from blue (soft) to red (loud); zoomed
in, a note shows its name and its velocity. The header has the key and scale (major, minor,
the modes, harmonic minor, phrygian dominant, whole tone and more): the
rows of the scale are shaded, and LOCK keeps drawn and moved notes in the
scale. GHOSTS shows the other tracks' notes dimmed.

The lanes under the notes draw velocity, the mod wheel, pitch bend, the
knobs K1 to K8 (named after the instrument's own knobs), aftertouch and
program changes: drag to draw, Shift+drag for a straight line, right-drag
to erase. Click a lane's name for the next controller; **right click the
name for the lane menu**. Drag the line between the notes and the lanes
up or down to make the lanes taller or lower; the track keeps the height
in the project. Since 1.9.0 each lane can also be sized on its own: drag
the top edge of a lane (the line between two lanes) and only that lane
grows or shrinks, the lanes below it stay as they are (`Alt`+drag the line
over the lanes for the first lane alone). The line over the lanes still
sizes them all together, the ones sized on their own in proportion.
Double-click a lane's top edge to give it the shared height back, or the
line over the lanes for the default heights. The track keeps these
heights in the project too (projects from before open as they were). A
drum or one-shot track (one whose clips open as hits) starts with the
velocity lane alone.

**The velocity lane** shows a stem per note. Hover a stem to read its
velocity (VEL 96). Press within a few pixels of a selected note's stem
and drag up or down: every selected note changes by the same amount
(with nothing selected, just the note under the pointer). The readout by
the pointer says the change and the range (+12  64..112); the notes stop
at 1 and 127 together, so their differences stay. Hold `Alt` while you
drag to spread the velocities from their average (up: further apart,
down: closer together, x0.50 halves the differences) and `Shift` for a
quarter of the speed. `Ctrl`+drag in the lane selects the notes in that
stretch of time, on every key (`Ctrl+Shift` adds). A press away from the
stems paints as before (`Shift`+drag a line). Each drag is one undo step.

**One velocity for many notes** (1.9.0): double-click a selected note's
stem and drag up or down: every selected note takes the same velocity,
the one the pointer is at, and the readout says it (VEL 96). A
double-click without a drag sets them all to the velocity clicked;
`Shift` moves from the grabbed note's velocity at a quarter of the speed.
The double-click's first click sets that stem as a click always did, so
undo takes back the double-click in one step and that first click in
another. Or type it: **VELOCITY > SET...** in the note menu (beside 32,
64, 96 and 127), or **right click in the velocity lane** for the VELOCITY
menu, opens a small box with the selected notes' velocity: type 1 to 127,
`Up`/`Down` step by one (`Shift` or `Page Up`/`Page Down` by ten), `Enter`
sets it on every selected note in one undo step, `Escape` or a click
elsewhere closes it without a change. Both work the same in HITS and ALL
DRUMS (on the shown track's selected hits).

The lane menu:

- **SHOW**: every controller the lane can show, by name (the knobs as the
  instrument names them, `K3 DARKNESS`, the mod wheel, pitch bend,
  PRESSURE, PROGRAM, sustain and more).
- **RAMP UP**, **RAMP DOWN**, **SINE** and **DRIFT** (1, 2, 4 or 8 bars a
  cycle): the shape is written over the loop where it overlaps the clip,
  else over the whole clip, as steps every 32nd note (controllers are
  steps; repeats are left out).
- **THIN POINTS**: what a hand or a recording leaves (hundreds of points)
  thinned to the ones that change the value by more than one and a half
  steps; what plays stays within that.
- **CLEAR LANE** and **CLOSE LANE**.

**POLY AT** (in SHOW) is polyphonic aftertouch: the pressure of each
key on its own. The lane shows and draws the key of the first selected
note (POLY AT D4); with nothing selected, the one key that has any.
A keyboard that sends it records it, it plays to the instrument on the
key's channel, and MIDI files carry it both ways. It moves with the
notes when they are transposed. Projects with it open in 1.4.0 without
it.

Each is one undo step. **PROGRAM** sends program changes (the value is
the program number 0 to 127): NIRU 4T DARKNESS and NIRUDAMB answer them,
and so do hosted plugins that use them.

**Hear notes** (HEAR in the header, `A`): a note you draw, move to a new
pitch or pick sounds briefly on the track's instrument.

**Step input** (STEP in the header, `Insert`): play notes on a MIDI
keyboard and they are written at the cursor (the red line), one grid step
long, and the cursor moves on one step. Keys held together make a chord.
`0` is a rest; `Left` and `Right` move the cursor (when no note is
selected); `Insert` or `Escape` ends it. The grid (`1` to `7`, `T`) sets
the step. `F` in Edit stays "follow the play position"; open the
instrument from Record or the FX panel.

Audio clips show the waveform with handles for the start, the end, the
fades and the gain.

### Generate (NIRUOMEN)

**GENERATE** in the Edit header (or **Shift+G**) opens a strip under it
that writes notes for you, built on the NIRUOMEN composer: a part
(MELODY, CHORDS, BASS or ALL), the key and scale (they follow the roll's
key until you change them here), DENSITY, REGISTER (octave) and SEED.
Click a control to step it, right-click or the wheel to step back, drag
DENSITY up and down.

**Alt+G** writes a suggestion over the whole clip, or over a range you
draw with **Shift+drag in the ruler** (shown as a band; OVER BARS 5-6).
The clip's own notes stay. **Alt+Shift+G** tries another seed: the last
suggestion is replaced, not stacked, so you can press it until something
fits and then edit from there. Each one is a single undo step.

### Bass follow: a bass line from the kick or the guitar

**BASS FOLLOW...** (1.12.0) writes a bass line as an ordinary MIDI clip on
a NIRUBASS track (or any instrument track), from what the band plays. It
runs only when you ask for it, and the clip is yours to edit from then
on. Open it from the track's menu (**BASS FOLLOW...**), from TOOLS > MIDI,
from COMMANDS (Ctrl+K, type "bass") or with **Ctrl+Alt+B** for the
selected track. Without an instrument track selected it takes the track
playing NIRUBASS (or one named bass).

The rows:

- **RHYTHM**: what the line plays on. KICK OF a drum track: the kick
  notes (35 and 36) of a NIRUDRUMS track, or the kick of recorded drums
  (a kick close mic through DRUMS TO MIDI's hit finder; a drum mix or
  overheads heard below 150 Hz, so the snare and the hats are not taken
  for kicks). HITS OF a guitar track: QUANTIZE AUDIO's guitar onsets,
  each marked as a palm-muted chug when its sound dies fast. NOTES OF a
  MIDI track. NONE: the style's own grid.
- **PITCH**: where the roots come from. ROOTS OF a guitar track: the low
  note of each chord or riff stretch, read from the recording (also
  distorted, palm-muted power chords in E, B and F# tunings; only the
  root, never a melody). CHORDS OF a MIDI track: the root of the notes
  sounding together. THE KEY: the song's key (the SONG row) with a root
  picked per part on the PART rows (AUTO takes the chords of the LYRICS
  & CHORDS lane in the part, or the key's tonic).
- **RANGE**: THE SELECTION (the time selection or the selected clips),
  THE LOOP, a SONG, EVERY SONG, a PART, EVERY PART or THE WHOLE PROJECT.
- **STYLE**: FOLLOW KICK (a note on every kick), DOUBLE GUITAR (the
  guitar's rhythm and roots, chugs palm-muted), DOOM HOLD (one long note
  per chord with a natural release, sliding into a near change), EIGHTHS
  DRIVE (eighths on the root), ROOT AND FIFTH, POST-ROCK MELODIC (chord
  tones and passing tones in the key, walking into the next root) and
  WALKING (quarters with an approach note into each change).
- **TUNING**: E, B or F#, 4 or 5 strings, as NIRUBASS (read from the
  track's NIRUBASS when it says). No note goes below the lowest open
  string or above the top string's 24th fret.
- **OCTAVE**: AUTO (low for the heavy styles, one up for POST-ROCK and
  WALKING), LOW, MID, HIGH, or LOW + OCTAVE POPS on the off-beats.
- **DENSITY**: the style's few to many: FOLLOW KICK leaves the quieter
  kicks out below 50 % and fills long gaps with eighths above; DOUBLE
  GUITAR keeps only hits on the eighths below 50 %; DOOM HOLD restrikes
  on each bar (from 33 %) or half bar (from 66 %); EIGHTHS DRIVE plays
  quarters, eighths or sixteenths; POST-ROCK and WALKING move more.
- **FILLS AT PART ENDS**: the last beat (two above 50 % density) before
  each part (every 8 bars without parts) runs up or down the key into the
  next root, which slides in.
- **HUMANIZE**: up to 12 ms of timing and 12 of velocity, the same every
  time for a SEED. **STRICTNESS**: how strictly the line follows the
  source: at 100 % every hit where it was played and every root change;
  lower pulls the hits toward the sixteenths and lets short or unsure
  root changes go. **SENSITIVITY**: how soft a hit still counts.
- **KEYSWITCHES**: on for a NIRUBASS track: palm-muted chugs get PALM
  MUTE (C6) and slides into a change get SLIDE (F#6), written as
  NIRUBASS's note menu writes them (the keyswitch over its note, the
  note before held a 32nd into the slide). Turn it off for another
  instrument, where they would sound as notes.

The preview shows the rhythm's hits on top (chugs short, in the warning
colour), the roots under them (faint where the guitar was hard to read)
and the line over the bass's range with the lowest string drawn and the
keyswitches underlined. The line under it says how many notes, the key
and where it came from, how sure the roots are and the lowest note.
**PREVIEW** (Space) renders the sources and the line through the
track's own instrument (a plain sketch voice when it has none) and plays
the first 30 seconds; **A/B** (A) flips to the sources alone. **APPLY**
(Enter) adds the line as a clip named BASS FOLLOW in one undo step; clips
of the track under it are muted, not deleted. **CANCEL** (Esc) leaves
everything as it was.

### Trigger: samples and synth layers on the drum hits

**TRIGGER...** (1.13.0) beefs up or replaces recorded drums and
percussion with samples or NIRUTRIGGER's synth layers: a sub under the
kick, body under the snare, a tone under the toms, or a whole new sound
on a conga or a cymbow. It finds every hit, sorts the hits into slots
(also different sounds on one mic: conga open, slap and mute, or two toms
on one overhead) and makes the result you pick, sample exact and in one
undo step. Open it from an audio track's menu (**TRIGGER...**), from
TOOLS > AUDIO, from COMMANDS (Ctrl+K, type "trig") or with
**Ctrl+Alt+Shift+T**.

It takes the picked audio tracks (Ctrl+click or Shift+click their
headers: TOM L, TOM R and CONGAS recorded together), or the selected
track, or the tracks of the selected clips. It reads the time selection
(Record's), else the selected clips, else the whole tracks.

On top is the waveform of what the hits are found on, every hit a line
in its slot's colour (taller: harder), and the threshold line (drag it
up or down). Under it the slots are pads: a click picks a slot and plays
it once, **+** adds one (eight at most), `1` to `8` pick one too.

- **Click a hit**: it plays the picked slot. **Right click** a hit:
  it is left out (it plays nothing); again: it is back. **Click between
  hits**: a hit is added there.
- **LEARN** (`L`): clicks on hits are examples of the picked slot (a ring
  marks them). Pick slot 1, click two or three of its hits, pick slot 2,
  click a few of its, and every hit goes to the slot whose examples it
  sounds nearest to (band energies, brightness, decay and pitch). A hit
  too unlike any slot plays none.
- **AUTO SPLIT** (`N`): the hits in as many groups as there are slots
  (two at least), without examples. Click the odd one to move it.
- The wheel zooms the waveform, Shift+wheel scrolls it.

The rows on the left say where and how the hits are found and what you
get:

- **GUIDE**: THE SUM of the tracks, or one of them (as QUANTIZE AUDIO's
  GUIDE). With one track, that track.
- **KEY (SIDECHAIN)**: another track: a hit is not taken when that track
  has a louder hit at the same moment (snare bleed in a tom mic).
- **PRESET**: NIRUTRIGGER's presets (synth layers, no samples needed);
  CUSTOM is your own.
- **SENSITIVITY**, **THRESHOLD** (the line), **RETRIGGER** (the shortest
  time between two hits), **FLAM GUARD** (a second stroke this close is
  part of the first), **BLEED HIGH PASS** and **BLEED LOW PASS** (a
  filter on what the detector hears only).
- **MIX**: the original against the samples: 50 % (the default) both
  at full level, 0 % the original alone, 100 % the samples alone.
- **RESULT**:
  - **ADD AS PLUGIN**: NIRUTRIGGER after the track's effects with these
    settings (and the KEY as its sidechain), playing live from then on.
  - **NEW AUDIO TRACK**: the slots rendered into one new audio track
    right under the source, named "TOM L TRIG TOM TONE" (the track and
    the slot; "TOM L TRIG" for several slots). Its clip starts on the very
    sample the read starts on, so it lines up with the source to the
    sample; it rings out two seconds after the range.
  - **ONE TRACK PER SLOT**: a new track for each slot that plays, named
    "<track> TRIG <slot>", for mixing them apart.
  - **NEW MIDI TRACK WITH NIRUDRUMS**: a NIRUDRUMS track under the source
    with one note per hit and slot (the slot's **NIRUDRUMS NOTE**, the
    hit's velocity, as played: no humanize).
  - **REPLACE IN PLACE**: every clip of the track (of the GUIDE, or the
    first of the tracks) gets a new take that plays NIRUTRIGGER's output:
    the original with the slots, ducked where a slot is in REPLACE mode.
    The other tracks get a ducked take only when a slot is in REPLACE
    mode. The recording stays under TAKES, one click away.

The rows on the right are the slots: **SLOTS** (how many), **SLOT** (the
one shown, as the pads), and the slot's **SOURCE** (SYNTH SUB, NOISE, TOM
TONE, CLICK and BOOM, a piece of an installed NIRUDRUMS kit, or a folder
of samples from your libraries, `~/Music/Drum-machines` and
`~/Music/Samples`, played in turn), **MODE** (LAYER: the
original plus the sample; REPLACE: the original muted where the slot
plays; FILL: only the softer hits play it, to lift ghost notes),
**LEVEL**, **PITCH**, **DECAY** (the fade to silence in ms; 0 lets the
sound ring its own length), **TONE**, **PAN**, **NIRUDRUMS NOTE**
(for the MIDI result) and **SPLIT** (OFF: every hit plays every slot,
LEARN, AUTO 2 to AUTO 8).

The line under the waveform says how many hits, how many each slot has
and how many play none. **PREVIEW** (Space) renders the result as
NIRUTRIGGER plays it and plays 30 seconds from the start of the view;
**A/B** (A) flips to the original. **APPLY** (Enter) makes the RESULT:
one undo step takes all of it back (the new tracks, the plugin, the
takes). The audio results render in the background and come in when the
files are written. **CANCEL** (Esc) leaves everything as it was.

### Drum mode

A drum track's clip opens as a grid of hits instead of a piano roll:
NIRUPULSE, NIRUDRUMS and NIRUBEAT, and NIRUSAMPLE in Slice mode or with
the trigger Drum. `Shift+D` (or HITS in the header) switches any track
between notes and hits; the choice is saved with the track.

- A row per drum: the kit's pad names, the drum from DRUMMER's kit map,
  the slice numbers, a NIRUSAMPLE drum's sample name (with the semitones
  from its root on other keys, "SNAR -4"), or names you give
  (double-click a row name, Enter keeps it, an empty name gives the
  default back). A kit with no names of its own shows the drum each key
  plays in General MIDI (KICK, SNARE, HAT CLOSED, TOM 2) rather than a
  note name (1.17); the note and its number ("C1 36") are small at the
  right of the row name. The piano roll keeps note names.
- **ROWS: USED** / **ROWS: ALL** (one button, 1.17) says what shows: the
  drums with hits or every drum; a click switches. A one-sound drum
  (NIRUSAMPLE with one sample) whose clip already has hits opens with
  ROWS: USED; an empty clip shows every row and keeps them while you
  draw. Drum machines and slices always show the
  whole kit until you choose. The grid starts at the clip's start (no
  empty column before it).
- Click an empty cell to draw a hit, click a hit to delete it, drag along
  a row to draw a run on the grid (right-drag deletes), `Alt+click` to
  accent a hit (velocity 127) or take the accent away. Diamonds are
  shaded by velocity; accents have a ring. **VEL** in the header is the
  velocity of a new hit. It starts at **VEL HUMAN** (1.17): each new hit
  gets a player's velocity for its drum and place in the bar (a firm
  backbeat snare, a steady kick, closed hats softer off the beat, a small
  variation that is the same every time for the same clip). A click on
  VEL switches between HUMAN and a fixed velocity (**VEL 100**); the
  wheel steps a fixed velocity by 4 (`Shift`: 1), or drag it up and
  down. The last velocity you set in the velocity lane becomes the new
  hits' velocity too. HUMAN only gives new hits their velocity: hits
  already written never change. When FEEL plays the track, new hits get
  plain velocities (100, accents 124) so FEEL does not shape them twice.
- **Selecting hits**: `Ctrl`+drag over the grid selects the hits in the
  rows and cells it covers (`Ctrl+Shift` adds), `Ctrl`+click a hit selects
  it or takes it out, and `Ctrl+A` and `Tab` work as in the piano roll.
  Selected hits are lighter with a thick ring. Drag a selected hit to move
  the selection by whole cells and rows (`Alt` copies, `Shift` keeps to one
  direction); a click on it without a move still deletes it (with `Alt`:
  the accent). The arrows, `Ctrl+Up`/`Ctrl+Down` (velocity), `Ctrl+D`,
  `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Delete` and the velocity lane then work
  on the selected hits.
- `Alt+Left` and `Alt+Right` push or pull the selected hits off the grid by
  a 128th note (`Shift`: 5 ms) for a laid back or pushed feel. A hit off
  the grid still belongs to its cell: a click there deletes it.
- Hits are ordinary notes one grid step long, so export and the REAPER
  project see notes.
- NIRUSAMPLE with one sample on the KEYS trigger (1.7.0): a key other
  than the root plays the hit pitched, and a hit pitched down plays
  slower, so it sounds late (17 semitones down, a kick's peak comes 17 ms
  after the grid). The grid offers the root row (the sample's name, its
  own pitch; rows of keys already played stay, with their semitones), and
  a hit in an empty clip goes on the root. A short sample (under 2 s) on
  the trigger as it was by default (never chosen in the plugin) turns to
  the DRUM trigger when HITS is chosen or at the first click in its grid:
  the sample then plays at its own pitch on every row, and the notes stay
  as they are. Otherwise the chip **PITCHED ON KEYS: CLICK FOR DRUM (OWN
  PITCH)** at the top of the grid does it with one click. NIRUSAMPLE
  itself does the same when a short sample is loaded into it (see its
  notes); TRIM in its screen trims the start to where the sound starts.
- ALL DRUMS shows every drum track in one grid, a row per track (for one
  NIRUSAMPLE per drum, as in REAPER). A hit goes in that track's clip at
  the row's key (C4 when the clip is empty); a track with no clip there
  gets one as long as the shown clip. A stroke down the rows draws a hit
  on each, and one undo takes the whole stroke back.
- With a few rows each row grows to fill the height: up to 72 pixels for
  up to eight rows and 96 pixels for four or fewer (1.17). With ROWS:
  USED, a line under them says that the other drums are hidden.
- **VELOCITY** (in the header, on by default) shows the velocity lane
  under the rows: a bar per hit. Drag across it to set the hits you pass
  (only the selected ones when hits are selected), `Shift+drag` for a
  straight line, drag a stem to move the selected hits' velocities
  together (as in the piano roll), double-click a stem and drag to give
  them all one velocity, and right click in the lane for the VELOCITY
  menu (SET... types a value); `Alt+click` on a hit in the grid still
  accents it. The lane's X or the VELOCITY button hides it, and the line
  over it sizes it (double-click: the default height). In ALL DRUMS the lane shows every hit of every track
  in the grid, in its track's colour; a stroke or a line over several
  tracks is one undo step. Hits can be selected in the shown track's
  rows.

### DRUMMER: drum parts by role

DRUMMER (1.16) writes drum parts the way a drummer thinks: kick, snare,
hi-hat closed or open, the second crash, the floor tom, not note numbers.
It finds the keys of the kit the track plays, so the same groove lands on
the right drums of any kit, and a part follows its drums when you switch
kit or pack.

- **The first step**: open a drum clip (HITS) and press `B`, or click
  **DRUMMER  B** in the header (in the WRITE group, after VEL). The menu's
  title says where the kit's keys come from: THE PIECE TRACKS (ONE MIDI
  TRACK with NIRUSAMPLE piece tracks), THE DRUM PACK (a NIRUDRUMS pack
  kit, its kit map and character), THE ROW NAMES, or GENERAL MIDI.
- **Rows by limb**: a kit's rows are in three groups, with a line and a
  small name between them: CYMBALS (crashes, china, splash, hi-hat, ride)
  at the top, DRUMS (snare and its articulations, toms high to low,
  percussion) in the middle, and FEET (hi-hat pedal and kick) at the
  bottom. The rows have the kit's own names. A whole kit shows its main
  rows: the rare ways to play (chokes, flams, tight or half closed hat,
  foot splash, edges, a second key of the same drum) show when they have
  hits or a name, or when you choose every row (ROWS: ALL). After
  DRUMMER writes, ROWS: USED shows the rows with hits. NIRUDRUMS without
  a pack uses its own keys for those articulations (21 to 34). Pad
  machines (NIRUPULSE, NIRUBEAT), slices and one-sample tracks keep their
  own order.
- **Ghost notes**: a hit softer than velocity 50 is drawn small and
  hollow, so ghost notes stand apart from the backbeat.
- **HAT CC4** (in the header) shows the hi-hat openness lane (CC4) under
  the velocity lane; it shows by itself when the clip has CC4 already.
  Draw in it as in any controller lane.
- **GROOVE**: starter grooves for the styles NIRUDAW is made for: BLAST
  BEAT, D-BEAT, DOOM HALF TIME, FUNERAL DOOM, BLACK METAL TREMOLO, DEATH
  GALLOP and AMBIENT RITUAL. A groove fills the bars of the selected hits,
  or the whole clip when nothing is selected; the hits there are replaced.
  The status line says the tempo it is made for (the tempo is never
  changed).
- **FILL AT THE PLAYHEAD BAR**: TOMS DOWN, SNARE ROLL, FLAMS AND FLOOR
  and DOOM TOMS at the end of the bar with the playhead (the clip's last
  bar when the playhead is outside it). With ACCENT AFTER A FILL on, the
  1 after it gets a crash and the kick, and the hi-hat or ride hit there
  goes (the hand is on the crash). **SWAP FILL** puts the next fill in
  place of the one there.
- **VARY**: BUSIER (ghost notes on the snare, hats between, a second
  kick now and then), SPARSER (the soft hits off the beat go, the 1, the
  backbeat and the crashes stay), LONGER (twice as long, the second time a
  little louder at the end) and SHORTER (the first half). It works on the
  bars of the selected hits, or the whole clip.
- **SAVE PHRASE** keeps the selected hits by role as PHRASE 1, PHRASE 2
  and so on (in `drum-phrases.json` in NIRUDAW's settings folder, so they
  are there in every project). **PUT PHRASE AT THE PLAYHEAD** puts one
  back at the bar with the playhead, on whatever kit the track plays.
- **IMPORT .MID BY ROLE**: any Standard MIDI File, read as General MIDI
  drums (channel 10 when the file has it) and written on the kit's keys:
  a pack's demo MIDI (its `MIDI` and `Demos` folders) is listed first,
  then the project folder and `~/Music/MIDI`. It goes at the clip's
  start, or at the bar of the selected hits.
- **FIT TO KIT** happens by itself: when the NIRUDRUMS pack, kit map
  or character of a track DRUMMER writes to changes, or the piece of one
  of its KIT TO TRACKS piece tracks, every hit moves to the same role on
  the new kit (four toms spread over two, a third crash plays the second,
  a half open hat plays open), in the same undo step as the kit change,
  and the status line says "Moved 12 hits to the new kit (Ctrl+Z
  undoes)". When the roles the part uses keep their keys, nothing is
  touched. Hits whose drum the new kit lacks keep their notes, and the
  status line names them ("no china in this kit: 4 hits kept on key
  52"). FIT TO KIT in the menu does the same by hand, for a kit changed
  some other way (row names, an older project).
- **CLEAN UP PADS** (after recording from pads): a double trigger (the
  same pad twice within 35 ms) keeps the harder hit, and the hits move
  toward the grid by the quantize strength (the Q strip's STRENGTH). The
  velocities stay as played. It works on the selected hits, or all.
- **LIMB CHECK** (`Shift+B`; on for new drum tracks, kept per track in
  the project, and on in projects from before) marks with a soft orange
  line and dot where two hands and two feet could not play the part: three
  or more hands at once, an open hi-hat while the foot closes it, a foot
  splash while a hand hits the hat, strokes faster than two hands or two
  feet go, a double kick while the hi-hat foot plays. Double kick and blast
  beats are fine. It only marks; it never changes or blocks anything.
- **Rules**, each with a tick in the menu and kept per track:
  CRASH CLOSES THE HI-HAT (a crash after an open hat gets a pedal hit, so
  the open hat stops) and ACCENT AFTER A FILL.
- Every DRUMMER edit is one undo step (`Ctrl+Z`), and the status line
  says what was written.

### Drum kits from tracks and folders

Drums programmed as one NIRUSAMPLE per drum (a KICK, a SNARE and a HAT
track, each with its own clips) can become one NIRUDRUMS track; separate
NIRUSAMPLE tracks keep working as before.

**MAKE KIT FROM n TRACKS**: pick the drum tracks (`Ctrl` + click or
`Shift` + click their headers), right click one of them and choose MAKE
KIT FROM n TRACKS. NIRUSAMPLE tracks in Classic mode count; other picked
tracks are left as they are. In one undo step:

- A **DRUM KIT** track (NIRUDRUMS) comes where the first of them was.
- Each drum gets a General MIDI key from its track name, else its
  sample's name: kick 36, snare 38, rim or side stick 37, rimshot 40,
  clap 39, closed hat 42, pedal hat 44, open hat 46, crash 49, ride 51,
  china 52, ride bell 53, tambourine 54, splash 55, cowbell 56, crash 2
  57, shaker 70, conga 63 and the other GM percussion names, toms high to
  low on 48, 45, 43 and 41 (with five or six toms 50 and 47 too, a floor
  tom last). A second kick goes to 35, a second snare to 40, a second
  crash to 57; a sound with no drum name gets a free key from 60 up.
- Every drum is played once by its own NIRUSAMPLE as the track has it
  (start, end, reverse, envelope, filter, effects, output) at full
  velocity and its own pitch, and kept as a WAV in a kit folder of the
  project, `media/kits/drum-kit/` with `drum-kit.sfz`, which NIRUDRUMS
  loads (the project stays whole: nothing outside it is used). The
  track's fader and gain become the drum's level in the kit, its pan the
  drum's pan, a phase flip goes into the file. Velocity follows the
  NIRUSAMPLE's Velocity amount (exact at 0 % and 100 %, within about 3 dB
  in between).
- NIRUDRUMS plays the kit's own keys (Mapping: Kit) and adds nothing:
  Humanize, Variation and the room are at 0, every channel is in the
  middle and there is no look-ahead, so the kit sounds as the tracks did,
  hit for hit. Turn Humanize or the room up in NIRUDRUMS when you want
  them. A closed hat stops a ringing open hat, as on a real kit.
- The clips are merged onto the kit's keys: every note that played (loops
  written out, muted clips left out) at the same time, length and
  velocity, one clip for each stretch where the tracks' clips overlap.
  The rows are named after the samples.
- The old tracks are muted and put in a closed folder, KIT PARTS, so they
  can be heard again or deleted (DELETE TRACK on the folder). Their
  effects, sends and automation are not in the kit; the message says
  which tracks had some.

Each drum lands on NIRUDRUMS' own mixer channel (KICK, SNARE, TOM 1 to 4,
HI-HAT, RIDE, CYMBALS, PERC), whose faders are in its window. NIRUDAW does
not route an instrument's extra outputs to separate tracks; KIT TO
TRACKS (below) puts every drum on a track of its own instead.

**NEW KIT FROM FOLDER**: in the sample panel (`B`), NEW KIT for the
folder shown, or a right click on a folder. The folder becomes a
NIRUDRUMS track named after it with the folder as its kit, as NIRUDRUMS
reads a WAV or FLAC folder: drums by their file names (or a folder per
drum), velocity layers and round robins from names like `kick_v3_rr2`.
The rows are named after the files. A folder of up to 64 MB is copied
into the project (`media/kits/NAME`) so the project keeps it; a bigger
one, or an SFZ, Hydrogen or DrumGizmo kit, is used where it is. One undo
step.

Kit folders count as used audio while a track plays them (DISK does not
offer them for cleanup, ARCHIVE takes them along), and after the project
folder was moved, COLLECT points the kit at the project's own copy again.

### Layered drum packs and KIT TO TRACKS

A layered drum pack has every drum recorded at several velocities and
several takes per velocity (files named like `SNARE_FrozenLake_RAW_v3_rr2`,
the format is NIRU-DS drum pack v1.1, `docs/DRUMPACK.md`). 1.16.0 reads
every NIRU-DS pack without a sidecar file: one-sample packs, names that
start with their MIDI note (`47_GreatFrame.wav`), group folders with any
common name (`Kicks/`, `Hats/`), characters (variants such as RAW, ROOM,
GATED, MACHINE: a kit switches all its drums to one) and mic layers
(`RoomOnly/`, `CrushedOnly/`, `FarOnly/`: the room or crushed mic of each
hit plays with it at the kit map's level). A pack without kit maps gets an
AUTO KIT: its drums on General MIDI keys, everything else (bells, drones,
field recordings) on pads after them. `nirudaw pack-check DIR` says what
a pack holds.
NIRUSAMPLE plays one drum of it as one sound: a **drum piece**. Pick it on
NIRUSAMPLE's PACKS page: a layered pack (from the instrument folders, or
from `~/Music/Drum-machines/NIRU Drum Samples` and `~/Music/Drum-machines`)
opens to its pieces; a double click loads one.

- The velocity picks the layer (the pack's ranges, a kit SFZ's, or an
  even split). **X-FADE** fades two neighbouring layers into each other
  near their boundary; **CURVE** reaches the loud layers sooner (+) or
  later (-). Velocity sets the level within a layer as the pack says.
- Round robins: **RR RANDOM** never plays the same take twice in a row,
  **RR IN TURN** plays them in order (as an SFZ does).
- The hi-hat is one piece with all its articulations, each on a key
  (shown on the PLAYING panel: Closed 42, Pedal 44, Open 46, and from
  1.16.0 the others outside the General MIDI toms: TightClosed 64,
  HalfClosed 65, HalfOpen 66, FootSplash 67, Shank 68; a kit map wins). A closing hat stops a
  ringing open one with a short fade. **CC4 HAT** lets the pedal (CC4)
  pick how open every hit is and closing it stops the ring. The ride
  plays Bow, Bell and Edge by key; aftertouch chokes a cymbal.

**KIT TO TRACKS** puts a drum kit's pieces on tracks of their own, so each
drum gets its own effects, sends, fader and automation. Right click a
NIRUDRUMS track that plays an SFZ kit (a layered pack's `FROST.sfz`, any
SFZ) or a layered pack folder:

- **KIT TO TRACKS (ONE MIDI TRACK)**: one NIRUSAMPLE track per piece the
  clips play (the kick, each snare, the hi-hat with all its keys, the ride,
  each cymbal, each tom), all in a folder named after the kit. The
  NIRUDRUMS track stays first in the folder as the MIDI track (bypassed,
  renamed `... MIDI`): edit the drums there, in its drum grid, with FEEL;
  every piece track plays its notes, each only its own keys. 1.16.0: pads
  played into the MIDI track (armed, or the selected input track) reach
  the piece tracks live too, and muting or soloing the MIDI track mutes
  or solos the whole kit.
- **KIT TO TRACKS (SPLIT CLIPS)**: the same tracks, each with its own
  clips (the notes of its keys at the same places), in a folder; the
  NIRUDRUMS track is muted. With FEEL on, each piece track gets its role
  (kick, snare, hi-hat ...) with the kit's amount.

From an SFZ kit the tracks play exactly the kit's samples, layers, round
robins and chokes, on the keys NIRUDRUMS played them (its Mapping), and
their faders and pans carry NIRUDRUMS' piece levels, channel faders, pans
and output, so they sound as the kit did. NIRUDRUMS' humanizing,
variation, room and tuning do not carry over (the message says so). One
undo step either way. Deleting the MIDI track leaves the piece tracks
with their own clips only.

### KIT OUTPUTS: a track per drum from one NIRUDRUMS

NIRUDRUMS 2.0 has a stereo output per drum (kick, snare, six toms,
hi-hat, ride, cymbals) and for the overhead, room, crushed and far mics:
19 besides the main mix. Right click its track and choose
**KIT OUTPUTS (A TRACK PER DRUM)**: an audio track for every output the
kit uses, named after it (KICK, SNARE, ROOM ...), in a folder with the
NIRUDRUMS track first. Each output track plays its drum, right after
NIRUDRUMS and before the kit track's own effects, so it gets its own
effects, sends, fader and automation. The kit no longer plays those
drums on its main output, so nothing is heard twice; the outputs are
lined up with NIRUDRUMS' latency, so close and room mics stay in phase.
Muting or soloing the NIRUDRUMS track mutes or solos its outputs. One
undo step (`Ctrl+Z`). The same NIRUDRUMS in REAPER or another CLAP host
shows the outputs as extra audio ports.

### PART OUTPUTS: a track per part from one NIRUDDS (1.21)

NIRUDDS has sixteen parts, each with its own stereo output. On a NIRUDDS
track the same menu entry reads **PART OUTPUTS (A TRACK PER PART)**: an
audio track for every part that has played (else every part the MIDI
mode lets play: in KEYBOARD mode the parts marked KBD), named after
what the part plays (ORGAN, CHOIR, STRINGS, BRASS, FLUTE, HARP,
HARPSICHORD, KEYS, BELLS, WAR DRUMS, TIMPANI, DRONE, PAD, BASS, ATMOS; a
part's own sample by its file name, a second organ ORGAN 2), so STRIP
KIT... with DUNGEON SYNTH or DUNGEON WINTER finds every part, in a
folder with the NIRUDDS track, and those parts leave
the main output (their To Main switch goes off), so nothing is heard
twice. Sends inside NIRUDDS still reach its own reverb, chorus and
delay. **SHOW ALL OUTPUTS** makes a track for all sixteen. One undo step.

A NIRUDDS track plays the notes of its clips on their MIDI channel: with
the plugin in CHANNELS mode a clip recorded on channel 1 plays part 1.
To play a whole performance (several layered and split parts) from one
track, pick a performance preset (they use KEYBOARD mode) or set MIDI
Mode to KEYBOARD. NIRUDDS loads its voices on a thread of its own, so an
export with it runs on one thread and waits for every voice first.

### BAKE TO AUDIO and UNBAKE

When the drums are right, before the mix, bake them: right click a kit
output track, a piece track (KIT TO TRACKS), or the kit's folder to bake
every one in it, and choose:

- **BAKE TO AUDIO (WITH EFFECTS)**: rendered after the track's effects;
  the effects are bypassed while baked (they are in the audio).
- **BAKE TO AUDIO (BEFORE EFFECTS)**: rendered before them; the effects
  go on playing on the audio.

The audio has the notes as they play, with FEEL. A kit output track keeps
its place, fader, sends and output and gets the audio as a clip; a piece
track gets an audio track under it with its fader, pan, sends, output
and folder, and is itself muted and hidden. Nothing is thrown away: the
MIDI, NIRUDRUMS and NIRUSAMPLE stay in the project, so `Ctrl+Z`, or
**UNBAKE (PLAY THE INSTRUMENT AGAIN)** at any time later, brings them back
(on a folder: every baked track in it).

### NIRUBASS tracks: playing bass from MIDI

NIRUBASS (1.12.0) is the suite's modelled electric bass. Its MIDI is
played the way a bassist plays it, and Edit shows what the bass does with
every note.

**A new bass track.** `N` (or `Ctrl+T`), then `Tab` to **BASS**, or
**NEW BASS TRACK (NIRUBASS)...** in the right click menu of Record's empty
room. Choose the **tuning** (E, B or F# standard), **4 or 5 strings** (the
open strings are written on the buttons, such as `F#0 B0 E1 A1`) and the
**voice** (Up/Down: P-BASS FINGER, P-BASS PICK, RICKENBACKER FINGER,
RICKENBACKER PICK, JAZZ BASS, P-BASS FLATWOUND, FRETLESS), and press
`Enter`. The track (named BASS unless you type a name) comes with
NIRUBASS set that way, in one undo step.

**A SOUND for it.** Beside the voices, **SOUND** lists ready bass
channels (`Page Up`/`Page Down`, a click or the wheel): DI ONLY (the dry
bass, as before) and 20 sounds, each a voice, tuning and settings with a
NIRURIG bass amp, EQ and compression after it (and on some a send to a
reverb or delay return, made when the project has none). Choosing one
sets the voice, tuning and strings to the sound's; change them after and
the sound's settings stay on the new voice. `Enter` adds the track with
NIRUBASS, NIRURIG and the rest in one undo step. Every sound plays the
same riff at about the same loudness (-20 LUFS), so changing sounds
changes the tone, not the level. The line under the lists says what the
sound is and its chain.

In NEW TRACK the five kinds (INSTRUMENT, AUDIO, BUS, TEMPLATE, BASS) are
one row of equal tabs, with a line under them that says what BASS is:
"BASS: NIRUBASS with ready bass sounds".

The amps are captures from the NIRURIG packs (synced to NIRUX machines,
never in the repo). A sound names the capture it was voiced for and the
same capture in other packs, and plays the first one installed. On a
machine without the pack the sound still loads in full: NIRURIG's
LEVIATHAN bass amp stands in on the sound's channel and knobs at the
capture's level, the row says **NEEDS PACK classic-amps: LEVIATHAN
STANDS IN** in the warning colour, and the capture plays as soon as the
pack is synced in (the project keeps the capture's name).

| Sound | Tuning | Voice | Amp (NIRURIG) | After it |
|---|---|---|---|---|
| FUNERAL WALL | F# 5 | P-BASS FINGER | Sunn Model T (doom) with GRAVE FUZZ, 1x15 | NIRUEQ Bass Weight, NIRUCOMP Sludge Bass |
| SLUDGE PICK | B 5 | P-BASS PICK | Orange AD200 (gain 10), 8x10 | NIRUSTRIP Sludge Bass Iron, NIRUCOMP Sludge Bass |
| RICK GROWL | E 4 | RICKENBACKER PICK | Marshall Super Bass (crunch), 4x12 | NIRUEQ Goth Bass Clank, NIRUCOMP Bass Even |
| BLACK DOOM DRIVE | B 5 | P-BASS FINGER | Ampeg SVT (dirty), 8x10 | NIRUEQ Bass Weight, NIRUCOMP Sludge Bass, NIRUTAPE Bass Thickener |
| STONER FUZZ | B 4 | RICKENBACKER FINGER | MONOLITH fuzz into an Orange AD200 (gain 3), 8x10 | NIRUCOMP Sludge Bass |
| POST-METAL GRIND | B 5 | JAZZ BASS | Ampeg SVT (pushed), 8x10 | NIRUEQ Goth Bass Clank, NIRUCOMP Bass Even |
| ABYSS | F# 5 | P-BASS PICK | Matamp GT100 (dimed), 1x15 | NIRUEQ Bass Weight, NIRUCOMP Sludge Bass |
| SWEDISH SAW | E 4 | P-BASS PICK | STOCKHOLM SAW into LEVIATHAN (grind), 8x10 | NIRUCOMP Bass Even |
| DRONE BETA | F# 4 | P-BASS FINGER | Sunn Beta Bass (drive), 1x15, a big room | NIRUEQ Drone Darkener, NIRUCOMP Drone Glue, VERB -16 dB |
| CLASSIC DOOM FLATS | E 4 | P-BASS FLATWOUND | Ampeg B-15 (cranked), 1x15 | NIRUEQ Bass Weight, NIRUCOMP Bass Even |
| MOTOWN FLATS | E 4 | P-BASS FLATWOUND | Ampeg B-15 (clean), 1x15 | NIRUCOMP Bass Even |
| B-15 WARM | E 4 | P-BASS FINGER | Ampeg B-15 (clean, pushed), 1x15 | NIRUEQ Bass Weight, NIRUCOMP Bass Even |
| POST-ROCK JAZZ | E 4 | JAZZ BASS | Ampeg SVT (clean), 8x10 | NIRUCOMP Bass Even, VERB -20 dB |
| FRETLESS DRONE | B 5 | FRETLESS | Ampeg SVT (clean), 8x10, chorus and hall | NIRUCOMP Bass Even, VERB -12 dB, DLY -20 dB |
| AMBIENT SUB | F# 5 | P-BASS FLATWOUND | LEVIATHAN (clean), no cab | NIRUEQ Drone Darkener, NIRUCOMP Drone Glue, VERB -10 dB |
| PROG RICK | E 4 | RICKENBACKER FINGER | Ampeg SVT (clean), 8x10 | NIRUCOMP Bass Even |
| GOTH PICK | E 4 | P-BASS PICK | LEVIATHAN (growl), chorus, 8x10 | NIRUEQ Goth Bass Clank, NIRUCOMP Goth Bass Pick |
| STUDIO DI | E 4 | P-BASS FINGER | LEVIATHAN (clean), no cab | NIRUSTRIP Bass DI Thickener, NIRUCOMP Bass Even |
| DEEP CLEAN F# | F# 5 | P-BASS FINGER | Ampeg SVT (clean), 8x10 | NIRUEQ Bass Weight, NIRUCOMP Multiband Bass Control |
| ORANGE ROUND | B 5 | P-BASS FINGER | Orange AD200 (gain 3), 8x10 | NIRUCOMP Bass Even |

Each sets **LOW END** for its tuning: none in E, 15 to 25 in B, 40
to 60 in F#, so B0 and F#0 still read on headphones and small
speakers. SWEDISH SAW, AMBIENT SUB, GOTH PICK and STUDIO DI use
NIRURIG's own amp and need no pack.

**A sound on a track that has one (1.12.1).** A NIRUBASS track's preset
list (its preset name in the header, or the instrument's PRESETS) starts
with **SOUNDS (WHOLE CHANNEL)**: the 20 sounds, found by name, amp or
style when you type. A click puts the whole sound on the track to hear it
(as a click on a preset does), `Enter` or a double click takes it and
closes. The track menu has the same as **BASS SOUND...**: DI ONLY and the
20 sounds on their own page, the one on the track marked ON. Either way
it is one undo step and the clips stay: NIRUBASS gets the sound's voice,
tuning, strings and settings, NIRURIG and the effects after it are put in
the inserts, the reverb or delay sends are made (with a return when the
project has none), the fader goes to the sound's level, and the status
line says what changed. DI ONLY takes the sound's chain and sends away
and leaves NIRUBASS as it is.

Your own effects and sends are never wiped. The rule:

- what a bass sound places (NIRURIG, its effects, its sends) is marked on
  the track when it is placed (NEW TRACK marks it too);
- choosing another sound takes away only what is marked, wherever you
  moved it, and puts the new chain where the first of it was; the sends
  the last sound made go unless the new one sends there too;
- on a BASS track made before 1.12.1 (nothing marked), a NIRURIG first in
  the inserts is taken as the sound's amp, with the effects right after
  it when they are one of the sounds' (the same plugins in its order);
- otherwise the chain goes first, right after NIRUBASS and before your
  own effects.

**In REAPER** the same sounds are FX chains: the installer puts them in
REAPER's `FXChains/NIRUBASS` folder (and in
`~/.local/share/nirux-audio/reaper-fxchains/NIRUBASS`). Insert NIRUBASS
as an instrument, then FX > Add FX chain (or drag the chain onto a
track). Each chain is NIRUBASS, NIRURIG and the effects with their
states; sends and the fader are REAPER's own (the folder's README.txt
lists them). Without the pack LEVIATHAN stands in there too.
`nirudaw bass-sounds` lists every sound with its chain and the capture
it plays on this machine; `nirudaw bass-sounds --reaper DIR` writes the
chains.

**Playing.** Play from any keyboard: the MPK mini (use its octave buttons
to get down to the low strings) or a full-size one. Recording works as on
every instrument track. Every note goes where a player's hand would put
it:

- the lowest sensible position, with the least hand movement: a riff
  stays in one position, open strings are used where they are natural;
- a new note on a string stops the last one there; notes on other strings
  ring on (a double stop), and an open string left ringing is damped by
  the hand when the next note is played elsewhere, unless the sustain
  pedal (CC 64) or LET RING holds it;
- a note played while another is still held on a string that reaches it
  becomes a **hammer-on** (up) or **pull-off** (down) up to 4 frets away,
  or a **slide** further away (up to an octave). Notes that start
  together (within 30 ms) are a chord, never legato, and a fourth, fifth
  or octave over a held note stays a double stop. Let go of the top note
  of a hammer-on while the lower one is held and it pulls off back to it.
  On the FRETLESS every legato move is a glide;
- very soft notes (velocity below 8) are **dead notes**;
- a note below the lowest string is played an octave up (or skipped, as
  set in NIRUBASS), a note above the neck an octave lower;
- timing (only ever later, at most 6 ms at full Humanize), velocity and
  pluck position vary a little, and the fingers (or pick strokes)
  alternate, so two attacks are never the same.

**The bass's own controls.** Open NIRUBASS on the track (its editor
shows the neck with the notes lit). **Legato** (On by default) turns the
hammer-ons, pull-offs and slides from overlapping notes on or off;
**Dead Below** sets the velocity under which notes are dead notes (Off,
or 2 to 40; 8 by default); **Low Notes** plays a note under the lowest
string an octave up or skips it (TOO LOW in Edit). **Bend** is the pitch
bend range (1 to 12 semitones). The sound: **Voice**, **Tuning**,
**Strings**, **Wound** (flats or rounds on any bass), **Tone**,
**Pickup** (neck to bridge, on the two-pickup basses), **Pluck** (bridge
to neck), **Age**, **Mute** (palm mute on every note), **Noise** (fret,
slide and release noises), **Humanize**, **Dynamics**, **A4**, **LOW
END** (overtones of the lowest notes, so F#0 reads on small speakers),
**Low Cut** and **Output**. The output is a dry DI; put NIRURIG on the
track for an amp. Changing Voice, Tuning, Strings or Wound while notes
ring fades them out over 12 ms.

**Keyswitches.** Keys from C6 up never sound, so they never collide with
the low F#0. Hold one while a note starts (draw it over the note) and it
shapes that note. In Edit their rows have names.

| Key | Name | What it does |
|---|---|---|
| C6 (84) | PALM MUTE | the palm rests at the bridge: short and thuddy |
| C#6 (85) | DEAD NOTE | a percussive thud, no pitch |
| D6 (86) | HARMONIC | a natural harmonic sounding the note (12th, 7th, 5th, 4th or 3rd fret position), played plainly when there is none |
| D#6 (87) | HAMMER / PULL | hammer-on or pull-off from the note still held, at any interval in reach, even when they start together |
| E6 (88) | SLIDE IN | slide into the note from three frets away (never on an open string) |
| F6 (89) | SLIDE OUT | slide down and off at the end of the note (held at its start or its end) |
| F#6 (90) | SLIDE | slide from the note still held |
| G6 (91) | PLUCK | a plain pluck, never legato |
| G#6 (92) | LET RING | the note rings after it is let go, as with the sustain pedal |
| C7 to E7 (96 to 100) | STRING 1 (LOW) to STRING 5 | play the note on that string, counted from the lowest (ignored when the string cannot play it) |

Controllers: **CC 20** locks the string (0 automatic; 1 to 26 string 1,
27 to 52 string 2, and so on up), **CC 21** palm mutes the notes that
start by its amount, **CC 64** lets notes ring, and pitch bend bends the
sounding strings.

**String and fret in Edit.** On a NIRUBASS track each note shows its
string and fret after its name, as the bass plays it: `A0 F#|3` is the
F# string's 3rd fret, `C#1 B|2 H` a hammer-on to the B string's 2nd
fret. The marks: `PM` palm mute, `X` dead note, `<>` harmonic, `H`
hammer-on, `P` pull-off, `/` slide, `/>` slide in, `\` slide out, `8VA`
moved an octave to fit, and **TOO LOW** (in the warning colour) for a
note under the lowest string that NIRUBASS skips. Keyswitch notes show
their names. Short notes show only the string and fret. A bass clip opens
on the bass's range (the keyswitches far above do not count when it
fits the notes); the keyswitch rows are named in the keys column.

**Articulations from the note menu.** Right click notes on a NIRUBASS
track: **ARTICULATION** has PALM MUTE, DEAD NOTE, HARMONIC, HAMMER /
PULL, SLIDE IN, SLIDE OUT, SLIDE, PLUCK, LET RING, STRING 1 to 4 (or 5)
and CLEAR. Each writes the keyswitch as a note over every selected note,
in one undo step, and the selection stays. A new way of playing replaces
the one a note had (palm mute, dead, harmonic, hammer, slide, slide in
and pluck exclude each other; SLIDE OUT and LET RING go with any; a
string lock replaces another). A long keyswitch drawn over several notes
is cut around the chosen note, the others keep it. HAMMER / PULL and
SLIDE also hold the note before into the chosen one (a 1/32 overlap)
when it ended up to two beats earlier, since a legato note needs the
one before it held; the status line says when there was none. CLEAR
takes every keyswitch off the chosen notes.

## Clip effects

**Alt+right-click** a clip in Record (or **Alt+X** with clips selected)
opens CLIP EFFECTS:

- REVERSE: the clip backwards.
- HALF SPEED: twice as long, an octave down (tape style).
- STRETCH X4, X8, X16, X50: much longer at the same pitch, smeared into a
  pad or a drone (in the spirit of Paulstretch).
- TRANSPOSE -12 to +12: the pitch moves in semitones, the length stays.

Nothing is overwritten: each effect renders into a new take of the clip
(a new file in the project's media folder) while a progress line shows
how far it is; the original take is still there (**T** steps through
the takes) and **Ctrl+Z** takes the effect back. An effect works on the
take that plays. The result can be up to 30 minutes long. On a MIDI
clip the same effects apply to the notes at once (reverse, longer, or
moved in pitch).

### Texture effects

Below those, CLIP EFFECTS has the texture effects, for lofi, dark
ambient and lofi black metal (they are also in the clip menu's PROCESS,
TEXTURE, and in PROCESS SELECTION for a part of a clip). Each opens a
small window like the audio tools: the settings, a preview of the result
drawn over the original (the first 20 seconds; the end for TAPE STOP),
PLAY (or `Space`) to hear the preview, `Return` or APPLY to render it,
`Escape` to close. The settings move like the audio tools' (drag, `-`/`+`,
the wheel, the arrow keys, `Shift` for fine steps, a double click for the
default).

The result is a new take, rendered with the same progress line as the
other clip effects, one undo step, up to 30 minutes. With several clips
selected (Alt+X, or Alt+right-click one of them) the window shows the
clip you clicked and APPLY does the same to all of them. On a selection
inside a clip (PROCESS SELECTION) only the selection gets the new take.
Where the new audio starts or ends abruptly it gets a fade of a few
milliseconds (no clicks), and the level stays within 3 dB of the
original's peak. Renders are the same every time.

- REVERSE REVERB: the classic swell into every note or hit. The audio is
  played backwards through NIRUVERB's reverb, and the reverb backwards
  again, so it rises into each sound, which follows dry and on time.
  LENGTH (1 to 8 s) or IN BEATS (1 or 2 beats, 1 or 2 bars; this wins
  when it is on), SPACE (PLATE, HALL, CATHEDRAL, CAVE, ABYSS), TONE (dark
  to bright) and DRY (the level of the audio itself; 0 % leaves only the
  swell). The swell starts before the sound: on a whole clip the clip
  grows that much to the left (it starts earlier, the audio stays on its
  beat; at the project's start the swell is cut short). On a selection
  the swell is laid over the clip's own audio before the selection.
- TAPE STOP: speed and pitch fall together to a stop at the clip's end
  (or the selection's), like a tape machine whose motor is cut. TIME
  (0.2 to 4 s) or IN BEATS (1/4 bar to 2 bars), CURVE: INERTIA (a heavy
  reel, slows gently, then stops; the default), LINEAR, QUICK (drops at
  once, then a long low growl). The length stays; the last moment fades
  as the tape stops.
- TAPE START: the same backwards: from a stop up to speed at the start.
  AFTER THE RAMP: IN TIME (the audio after the ramp is where it was; the
  ramp starts a little way in) or DELAYED (it starts from the very first
  sound, the rest comes that much later and the clip grows).
- VARISPEED: any speed from 25 % to 200 %, set in SEMITONES (-24 to +12)
  and CENTS: pitch and length change together, like tape. The summary
  says the speed in per cent and the new length. On a MIDI clip it is
  in the menu too: the notes get longer (or shorter) and move by whole
  semitones.
- FREEZE: a moment turned into an endless, steady texture. MODE:
  SPECTRAL (the moment's spectrum held with new phases, slowly wandering
  through the moment) or GRAINS (a dense cloud of grains read from it).
  LENGTH (1 to 300 s) or IN BEATS (1 to 16 bars), SMEAR (more blur and a
  stiller sound; longer, softer grains), DRIFT (a slow pitch drift, in
  cents). On a whole clip GRAB says how long the moment is (50 ms to 2 s)
  and FROM where it is: the CLIP START or the PLAY POSITION (when it is in
  the clip). On a selection the selection is the moment (up to 60 s).
  The clip becomes the texture (as long as LENGTH); on a selection the
  rest of the clip moves to after it.
- LOFI: wear and tear in one window. PRESET: CASSETTE DUB, 8-BIT, WORN
  VHS, RADIO, DEMO TAPE (moving a row makes it CUSTOM). BITS (off, 16
  down to 4), RATE (4 to 44 kHz; 44 kHz is off), ANTI-ALIAS (GRIT: none,
  the held samples alias; VINTAGE; CLEAN), MEDIUM (NIRULOFI's VINYL, AM
  RADIO, VHS or FILM), WOW & FLUTTER, HISS and WEAR (NIRUTAPE's worn
  cassette: an unsteady, dull top), TOP (a low pass, 20 kHz is open) and
  MIX (against the dry sound, lined up to the sample).

On a MIDI clip only VARISPEED is offered; the others are for audio.
## Audio tools

The PROCESS submenu of an audio clip's menu holds the tools for audio,
in groups (TIME AND PITCH, ALIGN, VOCAL, CLEAN UP, MIDI AND INSTRUMENTS,
TEXTURE, CHANNELS, CROSSFADES; TEXTURE is described under Clip effects).
The ones with settings open a small window over NIRUDAW: it listens to
the clip once, then shows what the settings would do on the clip's
waveform at once while you change them (drag a slider, click `-`/`+`,
the wheel, or `Up`/`Down` and `Left`/`Right`, with `Shift` for fine
steps; a double-click on a slider gives its default back). `Return` (or
APPLY) does it, `Escape` closes without a change. Every tool is one undo
step.

- STRIP SILENCE: the clip is cut into the parts that sound. THRESHOLD
  (peak level, preset from the clip's noise floor), MIN SILENCE (a
  shorter gap stays), BEFORE and AFTER (kept round the sound). The parts
  that go are shaded, the line shows the threshold, and the line under
  the preview says how many parts stay and how much silence goes. The
  parts get short fades where they were cut.
- SLICE AT TRANSIENTS: a cut at every attack (on a zero crossing just
  before it). SENSITIVITY finds more or fewer, MIN GAP keeps cuts apart.
  Good for drum loops and plucked parts before you move the hits.
- QUANTIZE AUDIO: the hits of a drum, bass or guitar take moved toward
  the grid. SOURCE says what was played, and is preset from the track's
  name (KICK, OH, BASS, GTR, DI and so on; anything else is DRUMS /
  PERCUSSION):
  - DRUMS / PERCUSSION: each hit is found where the level jumps, cut on a
    zero crossing just before it and moved whole. The attack is never
    stretched or faded; where two hits move apart the gap is filled with
    the ring of the hit before (repeated when the gap is longer than the
    ring), where they move together the hit before ends a little sooner.
  - BASS and GUITAR: each note is found where a new note starts, also
    under a ringing one, on low strings (down to a drop tuned low E), on
    distorted chords, palm mutes and legato lines. A note that gets
    longer or shorter is stretched in its sustain, at least 30 ms after
    its attack, where the wave repeats itself (a whole number of periods,
    found by correlation): that piece plays twice or is left out, so the
    pitch stays and the attack is untouched.
  GRID (1/4 to 1/32, triplets too; preset to the view's grid), STRENGTH
  (100 %: on the line, 50 %: halfway), SWING (every second line later, up
  to a triplet feel at 100 %), WINDOW (only hits that close to a line
  move; 100 %: every hit), SENSITIVITY (finds more or fewer hits) and
  CROSSFADE (each cut, 1 to 20 ms; 4 ms is right for nearly everything).
  Every cut is a short crossfade just before an attack whose shape
  follows how alike the two sounds are (straight where they are the
  same, equal power where they are not), so the level neither dips nor
  bumps, nothing clicks, nothing goes silent and no hit plays twice. The
  preview shows the grid and each hit where it is (thin) and where it
  goes (bright); the wheel zooms it, `Shift`+wheel scrolls.
  Multitrack drums: the hits are found once, on the sum of the clip and
  the tracks recorded with it (its edit group, and the clips selected
  with it: `Ctrl`+click clips, or a `Ctrl+drag` range over several
  tracks in Record), and every track gets the very same cuts and moves,
  so the kick in and kick out, snare top and bottom, toms, overheads and
  room stay in phase. GUIDE (with more than one track) finds the hits on
  ALL of them or on one (the snare top, say). PREVIEW (or `Space`)
  plays the result before you apply it (the guide as it will sound, from
  the clip's start, through the master); A/B (or `A`) switches between
  the quantized and the original sound, and a changed setting is heard
  at once. STOP, APPLY or CANCEL ends it, and nothing in the project
  changes until APPLY.
  APPLY renders a new take for every track (a few seconds for a song;
  the status line says when it is done), one undo step for all of them;
  the recording stays one click away under TAKES. The take keeps its
  markers, so the hits can be moved one by one afterwards with WARP in
  Edit, and quantizing it again starts from the recording, never from a
  render of a render. In Edit on an audio clip `Q` opens it (for the
  selection when there is one), as `Q` quantizes notes.
  From 1.11.0 the settings sit in two columns, and more of them decide
  which hits move and how far:
  - REFERENCE: what a hit is moved toward. GRID is the grid line, as
    before. LOCAL GROOVE is the grid line plus how far the playing sits
    from the grid around it (the median over GROOVE OVER bars, 8 by
    default): a section played a steady 30 ms ahead stays 30 ms ahead,
    and only the hits that stray from that feel move. TRACK follows
    another track (FOLLOW names it: the congas follow the kick, say):
    a hit moves toward the nearest hit of that track, and a hit with no
    hit of the other track near it stays.
  - ONLY OFF BY (0 to 60 ms, 0 by default): hits closer than that to
    where they should be stay exactly as played (sample for sample, on
    every track); the others move by STRENGTH. The hits that stay still
    hold the sound around the ones that move, so nothing plays twice and
    no gap opens.
  - FLAM GUARD (0 to 120 ms, 45 by default): a hit that follows the one
    before within that time (a flam, a grace note, a double stroke)
    moves with it by the same amount, so the two keep their spacing. The
    louder of them decides how far both move.
  - PRESET: FIX THE WORST (LOCAL GROOVE, only hits off by more than
    20 ms, 75 %, WINDOW 50 %), TIGHTEN (LOCAL GROOVE, more than 10 ms,
    60 %), HAND PERCUSSION (LOCAL GROOVE, more than 25 ms, 70 %, WINDOW
    40 %, FLAM GUARD 60 ms), HUMAN (GRID, 30 %, every hit) and ON THE
    GRID (GRID, 100 %, WINDOW 100 %). Choosing one sets its values; PRESET
    shows the preset the settings match, or CUSTOM once one is changed.
    SAVE PRESET... (or `S`) asks for a name (`Enter` keeps it, `Escape`
    does not) and keeps the settings as your own preset in
    `~/.config/nirudaw/quantize-presets.json`; it is in PRESET from then
    on, here and for `nirudaw quantize --preset`.
  With the defaults (GRID, ONLY OFF BY 0) the moves are the very ones
  1.10 made; only two hits 40 to 45 ms apart on a drum take now move
  together (FLAM GUARD 0 turns that off too).
  The timing check is always on: each hit's line in the preview is
  coloured by how far it is from where REFERENCE puts it (green under
  10 ms, yellow under 20, amber under 30, red from 30), and the top of
  the preview sums the clip up: the hits, the median (p50) and the 90th
  percentile (p90) of how far they are off, and how many are over 20 and
  30 ms. REPORT (or `R`) shows the same per song instead of the wave (per
  part when the project has no songs), for the clip or the selection.
- TIMING CHECK: QUANTIZE AUDIO opened with its report, to see how tight
  a take is before deciding what to do with it (`Alt+Q` in Edit, for the
  selection when there is one). Nothing changes until APPLY. From 1.12.1
  it measures what plays: after QUANTIZE AUDIO, the quantized takes, not
  the recordings under them (the summary says "in the quantized takes as
  they play", and APPLY there points to QUANTIZE AUDIO..., which
  quantizes again from the recordings).
- STRETCH TO TEMPO: audio played at one tempo laid onto the project's
  tempo (the pitch stays). PLAYED AT is the clip's own tempo (NIRUDAW
  guesses it from the audio; a loop of 4, 8, 16 or 32 beats snaps
  exactly). The result follows the tempo map from the clip's start, ramps
  too, and is a new take (the original is one click away under TAKES).
  From 1.5.1 new STRETCH TO TEMPO and PITCH takes land on time; until
  1.5.0 they came out about 21 ms late. Takes made earlier keep their
  timing (render again to get the corrected one).
- TEMPO MAP FROM TRACK (1.11.0): the project's tempo map made from
  tracks already recorded, so a band can record to percussion played
  without a click and the bars still line up. GUIDE is the tracks the
  playing is heard on: the sum of the clip's track, its edit group and
  the tracks of the clips selected with it (TOM L, TOM R and CONGAS
  together, say), or one of them. RANGE is where the map changes: the
  clip (or its selection), the song the clip starts in, or every clip of
  the guide; one song at a time keeps the rest of the project exactly as
  it was. NIRUDAW follows the playing count by count and smooths it over
  SMOOTHING bars (4 by default; 1 follows every bar, 16 only the slow
  drift), writes a point per bar and one per count only where the tempo
  really moves inside a bar, and keeps the bar count and the meter: each
  bar line lands on the bar's first hit, so a song played a steady 30 ms
  ahead of the old grid moves the map, not the music. EDGES says where
  the map takes up the difference to the old one: OUTSIDE in the bar
  before and the bar after the range (the range itself follows the
  playing to its edges), INSIDE in its first and last bar. When the old
  map is far from the playing at the range's end (more than 60 ms), the
  line under the preview says so: check the bar count there. The
  preview shows the old bar lines above, the new ones below with the
  guide's hits between them, and the new tempo along the bottom; the
  line under it says how close the grid is to the playing before and
  after (p50, p90, the drift). PREVIEW (or `Space`) plays the guide with
  a click on the new map, A/B (or `A`) with the click on the old one,
  from the range's start (up to two minutes). APPLY sets the map in one
  undo step: audio keeps its seconds (the recordings do not move), MIDI,
  markers, parts and songs keep their bars, and the status line says how
  far MIDI moved in time ("4T DARKNESS notes moved by -38 to +12 ms").
  In Edit `Alt+Shift+Q` opens it. Then QUANTIZE AUDIO with GRID on the
  new map, ONLY OFF BY and 75 % fixes the worst hits and keeps the
  playing alive.
- TEMPO FROM PLAYING: record without a click, then let the music set
  the tempo. NIRUDAW follows the beat of the clip (it may speed up, slow
  down or jump) and shows each beat it found as a line over the waveform,
  the bar lines brighter with their numbers. Correct it where it went
  wrong: drag a beat, double-click to add one (it lands on the attack
  there), right-click a beat to remove it, `D` doubles (a beat between
  each two) and `H` halves the beats. TEMPO NEAR finds the beats again
  near another tempo (set it twice as high for double time), BAR LINE AT
  says which of the first beats is the bar's first (a pickup), SMOOTHING
  evens out a tempo that wobbles (0 %: every beat exactly where it was
  played). PREVIEW (`Space`, 1.20) plays the take with a click on the
  map APPLY would set, A/B (`A`) with the click on the map as it is.
  APPLY changes the tempo map over the take only (from 1.5.1):
  a change only where the tempo drifts more than 2 ms from a beat, so a
  steady part is one tempo, in the meter at the clip. Before the take
  every tempo and signature change stays; the take's first beat is
  reached from a bar line with whole bars (that lead-in gets its own
  tempo, close to the playing's; in an empty project where the playing
  starts too soon, everything moves later together instead and the
  status line says how much). After the take, when anything comes after
  it, the playing leads into a bar line that sounds exactly when the old
  bar line did, and from there the old tempo and every later tempo and
  signature change go on as before, so what comes after keeps its time
  and its bars. A take that crosses a song's start or end is refused
  (each song keeps its own tempo): analyse each song's part on its own.
  Everything keeps where it sounds: audio clips, MIDI clips note by note
  (the notes you played with it stay with it), controllers, automation,
  markers and lyrics keep their time; parts, songs, the loop and the
  punch stay on their bars over the take and move with their bars after
  it. One undo step. A project in minutes and seconds turns to bars and
  beats.
- PITCH: semitones and cents, the length kept: a new take.
- VOCAL ALIGN: a double or a harmony locked in time to the lead vocal,
  syllable by syllable. Open it on the double. GUIDE is the track to
  follow (NIRUDAW offers the audio tracks playing at the same time, a
  track called LEAD first), STRENGTH how far each syllable moves toward
  the guide (80 %: tight but still two voices; 100 %: on the guide),
  MAX MOVE the most a syllable may move (a syllable further off than
  that is left alone, as it is probably sung on purpose). NIRUDAW
  compares the two voices' sound every 5 ms and finds how they line
  up, then takes each attack of the double and the end of each phrase
  to where the guide has it. The preview shows the guide above (its
  attacks as ticks), the double below, and a line from each attack to
  where it goes: green where the guide has an attack there, in the warning colour where
  only the comparison placed it. The consonants stay as sharp as they
  were: each attack (from 20 ms before to 50 ms after it) is moved
  whole, never stretched, and only the vowels between are stretched or
  squeezed (at most to half or twice their length), with 2 ms joins.
  A new take; the old one stays under TAKES. In an edit group the
  double's other mics get the very same moves.
- TIGHTEN DOUBLES: the same for two rhythm guitars (or any two parts
  played together). WITH is the other guitar; MOVE is THIS ONE (this
  clip follows the other) or BOTH TO THE MIDDLE (each moves half way,
  so neither is the master; both get a new take); STRENGTH (100 %) and
  MAX MOVE (60 ms). The preview shows where they drift apart: each hit
  with how many ms it is off (shown from 10 ms), and the summary says
  how far off they are on average and at most.
- ALIGN PHASE: other mics of the same sound moved into phase with this
  clip (the reference): snare top and the overheads, the cab mic and the
  DI, kick in and kick out. Open it on the reference. ALIGN is the
  track to move, or the whole edit group (or ALL tracks playing then);
  POLARITY FIX IT also flips a track that sounds best upside down, KEEP
  IT only moves it. NIRUDAW finds the delay to a twentieth of a sample
  where the reference is loudest (up to 25 ms either way) and says
  what it did and why, for example "OH: was 1.37 ms (65.76 samples)
  later, moved, polarity flipped: +31 % low end, +12 % energy in the
  sum". A track that has no clear common sound with the reference is
  left alone ("no common sound found"). The move is rendered into a
  new take with a high quality fractional delay (flat within 0.1 dB to
  18 kHz); a move by whole samples without a flip needs no new file at
  all, the take just starts at another sample. A new take per clip,
  all in one undo step.
- LOWER BREATHS: finds the breaths in a vocal (noisy, unpitched, quieter
  than the singing) and lowers them by LOWER BY dB, with RAMP to get
  there; SENSITIVITY finds more or fewer. It writes gain envelope points (below), so every breath can be
  fixed by hand afterwards.
- EVEN OUT VOCALS: rides the clip's gain toward TARGET (preset to the
  level the singing mostly has), at most RANGE dB up or down, following
  as quickly as SPEED. The quiet gaps keep the gain of the singing before
  them, so the room noise is not pulled up. It writes the gain envelope
  too (it replaces the envelope in the clip or the range).
- CLEAN TOMS: on a close mic (a tom, the kick, the snare) the rest of the
  kit bleeds in between its own hits. CLEAN TOMS turns that bleed down
  and keeps every hit with its whole natural tail. It does not cut like a
  gate: each hit's decay is followed and the envelope closes only where
  the tail has sunk into the bleed, where nobody can hear it go, then it
  fades slowly over FADE. A gate closes at a fixed level and cuts a
  ringing tom while it can still be heard. Choose the SOURCE (TOM, KICK,
  SNARE or OTHER; the track's name picks it, TOM when the name says
  nothing): it sets the band the hits are found in, FADE and LOOKAHEAD.
  SENSITIVITY finds more or fewer hits, FLOOR is how far down the bleed
  goes (-40 dB by default; -80 is silent), LOOKAHEAD opens the envelope
  that early before each attack (with a 1 ms fade in, so the attack is
  never cut). When the track is in an edit group, the other mics of the
  group are used to tell a hit from bleed: a hit that is much louder on
  the snare mic than on this one is the snare. The window shows the
  envelope over the waveform, the closed parts shaded, and a mark on
  every hit found: bright marks open, dim ones are bleed. Click a mark to
  close a hit or open one it missed (a dot shows what you changed).
  APPLY writes the clip's gain envelope (four points a hit), one undo
  step. No new take is made and no audio changes: the envelope can be
  edited by hand (see The gain envelope) or cleared (CLEAR GAIN
  ENVELOPE). Only this mic gets it; the other mics of the edit group keep
  their own envelopes. On a selection (PROCESS SELECTION) the rest of
  the clip keeps its envelope. Comped and looped clips: render them
  first.
- TAME ESSES: finds every S and SH in a vocal and turns down only the
  band they sit in, not the whole sound, so the vowel under and around
  an S stays as it was. It is NIRUVOC's de-esser (the same detector and
  the same split-band shelf, run over the whole clip). FREQUENCY is where
  the S sits (6500 Hz to start with; lower for a dark voice), THRESHOLD
  the level of that band where it starts, RANGE the most it turns it
  down. Each S is a mark over the waveform with how many dB it gets.
- TAME PLOSIVES: finds the pops of P and B (a burst of lows at the start
  of a word) and turns down only the lows of each one, the rest of the
  voice untouched. It is NIRUREPAIR's de-plosive. AMOUNT finds more and
  takes more off. Each pop is a mark with its dB.
- REMOVE CLICKS: mouth and lip clicks redrawn from the sound around
  them, with NIRUREPAIR's de-click. AMOUNT finds smaller clicks. Each
  click is a mark.
- CLEAN VOCAL: one window for the whole vocal clean-up in the order that
  works: REMOVE CLICKS, TAME PLOSIVES, LOWER BREATHS, TAME ESSES, then
  EVEN OUT VOCALS (clicks and pops first, so the breath finder and the
  de-esser do not hear them; the breaths before the esses, so a breath's
  hiss is not taken for an S; the level last, on the cleaned voice). Each
  step has a switch; each runs with its usual settings (EVEN OUT VOCALS
  toward the level the singing mostly has). The marks of every step show
  together.

The four vocal tools work alike. Every hit they find is a small mark at
the top of the preview with its own amount; click a mark to skip that
hit (it turns hollow and that place keeps its sound), click it again to
take it back. The line under the preview counts the hits and the
skipped ones. `Space` (or PLAY) plays what is in the preview, at most
30 seconds from its left edge, as it will sound; set LISTEN to REMOVED
to hear only what the tool takes away (a good way to check that a
de-esser takes S and nothing else). The wheel zooms the preview,
`Shift`+wheel scrolls it. APPLY renders a new take, like the clip
effects: the original file is never changed and is one click away under
TAKES, and the whole change is one undo step. On a selection (PROCESS
SELECTION) only the selection gets the new take, and the clip is cut at
its edges. Outside the hits the new take is the original sound, sample
for sample. They work on the clip you chose only, not on the other
tracks of an edit group: each microphone hears its own esses, pops and
clicks, so a cut found on one would be wrong on another. A comped or
looped clip has to be rendered first (RENDER CLIP).
- DENOISE (in CLEAN UP): a steady noise (hiss, an amp's or a preamp's
  floor, the air of a room) learned and taken out, the music left as it
  was. NOISE FROM is QUIETEST PART (NIRUDAW finds the quietest half
  second of the clip itself, leaving digital silence out, and shows it as
  a NOISE mark on the waveform; the line under the preview says where it
  is, how loud the noise is and how much lower it is afterwards) or
  LEARNED: select a part with only the noise (the count-in, the gap
  before the singing) and choose LEARN NOISE FROM SELECTION in the
  selection's PROCESS SELECTION > CLEAN UP menu (one undo step). The
  noise is kept with the project, so DENOISE can take it out of every
  take recorded through the same amp or mic, at any sample rate; the
  window starts on LEARNED when the project has one. AMOUNT is how far
  the noise goes down (6 to 30 dB, 12 to start with: more sounds thinner
  and can leave a watery edge), SMOOTHING evens out the reduction over
  frequency and time (more: no twittering "birdies" in what is left,
  softer attacks in the noise). It is NIRUREPAIR's method made for
  offline work: a long frame (4096 samples at 44.1 and 48 kHz, 8192 at
  96 kHz, about 12 Hz per bin, 75 % overlap) with a gain per bin from
  the learned noise, smoothed in both directions of time, the same gain
  for both channels (the stereo image stays). The new take lines up with
  the original to the sample (nothing is delayed), and with AMOUNT at
  nothing it would be the original. LISTEN REMOVED plays only what goes,
  which should be noise and no music.
- REMOVE HUM (in CLEAN UP): mains hum and buzz taken out. MAINS is 50 HZ
  (Europe, to start with), 60 HZ or AUTO (NIRUDAW listens for both and
  does nothing when neither is there). HARMONICS is how many (1 to 16,
  8 to start with; the fundamental counts as one), BUZZ ON takes 40 (up
  to 2 kHz, the buzz of a single coil pickup or a ground loop), AMOUNT
  how much of the hum goes (100 %: all). NIRUDAW first measures the
  fundamental to a hundredth of a hertz and follows it as it drifts
  (49.9 to 50.1 Hz is common), then measures each harmonic's level and
  phase along it, slowly, and subtracts exactly that. There is no notch
  filter and no phase shift: a band about half a hertz wide that follows
  each harmonic goes, everything else stays as it was, so the low end and
  the attack of a bass are untouched. A bass note at 49 Hz (G) or 55 Hz
  (A) is a hertz or more away from the hum and is kept within a few
  tenths of a dB; while a note sounds in a harmonic's band it counts
  little in the measurement, so the hum is not taken for the note. Only a
  note held exactly on a harmonic for many seconds would go with it. The
  line under the preview shows the hum found, for example `Hum 50.01 Hz
  (49.93 to 50.08) · 8 harmonics, 6 stand out · -52 dBFS taken away`.

DENOISE and REMOVE HUM work like the vocal tools (PLAY, LISTEN REMOVED,
the wheel, a new take, one undo step, PROCESS SELECTION for a part) but
change the whole range, not single hits: on a selection their result
fades in from the original over 10 ms at each edge, so the new take
joins the rest of the clip without a click. Run REMOVE HUM before DENOISE
(the hum would be learned as noise).
- MAKE AN INSTRUMENT: the clip becomes a NIRUSAMPLE track: NIRUDAW finds
  its root key and, when the sound is long enough and has a steady part,
  a loop with a seamless crossfade, so a held key sustains without a
  click.
- DRUMS TO MIDI: the hits of a kick, snare or tom track become notes for
  NIRUDRUMS with their velocity, so a sample can be layered under each
  hit or replace it. Open it on the clip (or a selection) of one close
  mic at a time. PIECE comes from the track's name (KICK, BD, SNARE, SNR,
  TOM 1 to TOM 4, RACK, FLOOR, FT) or, when the name says nothing, from
  the sound, and gives the key: kick 36, snare 38, tom 1 48, tom 2 45,
  tom 3 43, floor tom 41. The window shows the clip with a mark on every
  hit: a filled mark becomes a note (its height is the velocity), a
  hollow one is held back as bleed, a crossed one you skipped. Click a
  mark to skip or keep it, click between marks to add a hit there (its
  attack is found nearby). SENSITIVITY lets quieter hits and smaller
  jumps count (ghost notes are found at 50 %). BLEED decides how much
  louder another close mic must be at the same moment for a hit to be
  its leak (0 % keeps everything); the other close mics are the tracks
  named kick, snare or tom (and the edit group's other tracks) with a
  clip at the same time, never overheads or room mics. MIN GAP is the
  shortest time between two hits (set by PIECE: 40 ms for the kick, 20
  for the snare, 30 for toms), so a ringing tom does not fire again.
  DYNAMICS is the velocity range: the loud hits are 127 and a hit that
  many dB quieter is 1 (30 dB: a ghost note 18 dB down plays at about
  51). MODE: LAYER keeps the audio playing, REPLACE mutes the clip (on a
  selection the part is split out and only that part is muted). TO
  (when the project has a NIRUDRUMS track): DRUM TRACK writes there, NEW
  TRACK adds a NIRUDRUMS track below this one with Humanize at 0, so
  the notes play where the drummer played. On the drum track the kick,
  the snare and the toms share one clip for the same span: running it
  again for a piece replaces that piece's notes. A note sits on the
  sample where the hit's attack starts (within a sample on test hits),
  and NIRUDRUMS plays a sample's attack at its note. APPLY is one undo
  step. About 0.7 s for 3 minutes with two other mics on othala. In an
  edit group only this mic is changed (REPLACE mutes and splits this
  clip only; the other mics keep their sound until you convert them).
  Inside a linked part the notes come in the linked parts too, also on
  a NEW TRACK, and the parts stay linked.
- TUNING CHECK: finds where a take sings or plays out of tune and marks
  it. The window shows the take's pitch as a line around the nearest
  note (the dotted lines are the tolerance) and each stretch that stays
  out of tune as an amber band with its note and cents, for example
  `A3 +33`. Choose the SOURCE and the rest follows: VOICE allows 25 cents
  for at least 150 ms (a singer's vibrato swinging around the note is in
  tune; holding the note sharp is not), GUITAR and BASS allow 12 cents
  for at least 120 or 150 ms. TOLERANCE and MIN LENGTH change that, and
  A4 sets the reference (440 Hz, or 432 for a band tuned there). The
  notes are the equal-tempered ones; the song's key is not used. On a
  clip with takes, TAKES chooses THE ONE THAT PLAYS or EVERY TAKE (each
  take its own lane). APPLY puts the marks on the take, one undo step:
  an amber strip along the clip's bottom in Record with the note and
  cents, a tooltip on it (`Out of tune: A3 +33 cents, 1.1 s`), and a
  TUNING part in the clip menu's CLIP MARKS row (NEXT, PREVIOUS, each
  mark, CLEAR THE TUNING MARKS). On a selection (PROCESS SELECTION) only
  the marks inside it are replaced. BEST TAKE PER PHRASE counts the time
  out of tune against a phrase. Chords and noise give no single pitch:
  those parts are not checked, and the line under the window says how
  long they were. A take is read once (about 1.5 s for 3 minutes on
  othala); changing a setting shows the result at once.
- BEST TAKE PER PHRASE (a clip with stacked takes): the takes are split
  into phrases and each phrase gets the take that is most complete, most
  in tune, not clipped and at a level like the others. The window shows
  every take with the phrases; click a phrase on another take to swap
  it. APPLY makes it the clip's comp (see Comping), so you can still
  change every phrase in the comp lanes. The stars you gave the takes
  count (each star is worth a little, never more than a clipped or
  missing phrase), a take with more noise between the phrases counts
  less, a phrase where the input clipped while it was recorded goes
  to another take, and so does a phrase with stretches TUNING CHECK
  marked (1.5 points a second, at most 4.5). On a selection (PROCESS SELECTION) only the comp
  inside the selection changes. TAKES > SUGGEST A COMP... opens the same
  window.

The rest of PROCESS works at once:

- CHANNELS: AS REC, MONO (left and right summed), LEFT or RIGHT on both
  sides, SWAP; POLARITY FLIPPED turns the sound upside down (for a second
  microphone that pushes when the first pulls).
- CLEAR GAIN ENVELOPE.
- CROSSFADES > AUTO CROSSFADES (for the whole project, also in Settings,
  TIME): where an audio clip starts
  inside an earlier one on the same track and goes on past its end, the
  two crossfade over the overlap and only the later one plays after it.
  The Record view draws an X over each crossfade. XFADE picks the shape
  of this clip's crossfade (SMOOTH by default: equal power, right for two
  different sounds; LINEAR keeps the level for the same sound cut in two)
  and LENGTH limits it (ALL, 10, 50 or 200 ms). A clip that lies wholly
  inside another plays together with it, as before. In Record drag the
  small handle at the end of a crossfade to make it shorter or longer
  (up to the whole overlap); double-click it for the whole overlap.
  New projects have
  AUTO CROSSFADES on; projects from before 1.4 keep their sound until it
  is turned on.

### Stem split: a finished recording in vocals, drums, bass and the rest

STEM SPLIT (1.21, PROCESS > STEMS on an audio clip, or PROCESS SELECTION
> STEMS for a part of it, also in TOOLS > AUDIO and COMMANDS) splits a
finished recording, a demo, a rehearsal on the phone, an old idea
bounced to one file, into VOCALS, DRUMS, BASS and OTHER, or with MODEL
5 STEMS (+ PIANO) also PIANO. APPLY adds them as new audio tracks in a
folder NAME STEMS right under the track, each stem a clip at the same
place as the original, to the frame, with the clip's fades, gain,
envelope and channel settings; the original clip (or the selection, cut
out of it) is muted, not deleted. It is one undo step. The stems add up
to the recording exactly: OTHER is what is left when the others are
taken away, so the folder with all stems on sounds like the clip did
(through the folder instead of the track's effects: put the effects on
the folder, or copy them to the stems).

The work runs on a worker thread of its own at the lowest priority
(nice 19), never on the audio thread, with a progress bar and the time
left; CANCEL (Esc) stops it and leaves nothing behind. It does not start
while the project records, and when a recording starts while a split
runs, the split waits until the recording stops. THREADS is how many
cores it may use (all but one to start with, at most 8). Long recordings
go in pieces of 12 seconds that overlap by 3 seconds and are crossfaded,
so the network's work never needs more memory than one piece; the audio
and the stems are kept whole (see below for how much; STEM SPLIT says so
and asks for a selection when there is not enough memory free). A comped clip has to be flattened first, a looped clip is
split as its loop (a selection of it: unloop it first).

The model is Spleeter's (Deezer Research), the 4 or 5 stem U-Nets, whose
code and trained models are under the MIT license. It is not part of
NIRUX: the first STEM SPLIT says that it is not on this computer and its
size, and APPLY fetches it once from Deezer's release on GitHub (146 MB
download and 157 MB on disk for 4 stems, 183 and 197 MB for 5), checks
its SHA-256 and unpacks only the two model files into
`~/.local/share/nirudaw/models/spleeter-4stems` (or `-5stems`, with a
SOURCE.txt saying where it came from); after that everything is offline.
From a shell: `nirudaw stems` (status), `nirudaw stems install 4` (or 5;
a package step can run this), `nirudaw stems remove 4` and `nirudaw
stems split FILE [--model 4|5] [--out DIR] [--threads N]`, which writes
FILE-vocals.wav and so on and says how long it took.
`$NIRUDAW_STEMS_DIR` puts the models elsewhere. The models belong to one
computer and are not synced by NIRUVAULT (fetch them on each computer).

NIRUDAW runs the networks with its own code (no Python, TensorFlow or
other runtime; the same results as TensorFlow to a few millionths): the
recording at 44.1 kHz, a 4096 point spectrum every 1024 samples, one
network per stem giving its magnitude, soft masks that add up to one,
and the masked spectra back to sound at the project's rate, nothing
delayed. Above 11 kHz, where the networks do not look, each stem keeps
the share it has at the top of their range (so cymbals and breath stay
with drums and voice instead of all going to OTHER).

What to expect: this is a separation for practising, remixing a demo,
taking the vocals down in an old rough mix or hearing what the bass
plays, not a studio multitrack. Vocals and drums come out best, bass
well where it has its own low end; OTHER holds guitars, keys and the
rest together. Every stem keeps a little of the others (cymbal wash in
the vocals, a breath of voice in OTHER), and a dense mix separates less
well: wall-of-sound black metal guitars with blast beats and buried
vocals leave more drums in OTHER and more guitar in the vocals than a
sparse mix does, and distorted bass under distorted guitars often ends
up in OTHER. PIANO (5 stems) is the weakest stem. Newer models separate
better than Spleeter (Demucs v4 by about 3 dB), but their trained
weights are for research only and are not offered.

Time and memory: a 4 minute stereo song at 48 kHz takes about 25 s with
8 threads on urdr (an i7-11700K, while other builds kept it busy: the
split yields to them), about 30 s with 4 and about a minute on one core;
a CPU without AVX2 is several times slower. The window's estimate
starts from these numbers and then follows the real progress. Memory
peaks at about 0.9 GB for that song (the 4 stem model takes 160 MB of
it; the rest is the audio and the stems, about 200 MB a minute at 48 kHz
stereo), so on an 8 GB computer split a long rehearsal a selection of
20 minutes or so at a time.

### The gain envelope

An audio clip can have a gain envelope on top of its gain: points on a
line, before the track's effects. In the Edit view (F2) it is the light
blue line over the gain line: **Shift+click** the gain line to put the
first point, click the blue line for more, drag a point (Shift: fine),
double-click it to take it away. The waveform follows it. In Record the
envelope shows as a thin line over the clip with its points when the
clip is tall enough: drag a point there too (Shift: fine), double-click
it to take it away, **Shift+click** the line to add one. Splits, trims and the tools
keep it on the sound it was drawn on.

## Arranging the song

### Parts, the song overview and the tempo

Above the tracks Record has these rows, top to bottom:

- **SONG**: the whole song in one thin strip, whatever the zoom: the parts
  in their colours, where there is music, markers, the loop, the playhead
  and a window for what the timeline shows. Drag the window to scroll,
  drag its edges to zoom, click outside it to jump there (see
  [Scrolling and finding your way in a big session](#scrolling-and-finding-your-way-in-a-big-session));
  double-click shows the whole song; right-click shows or hides the FORM
  row. A selected part is outlined here too.
- **FORM**: the song's form, its parts in order as tiles of the same
  width with their number, name and length (1 INTRO 4 BARS, 2 VERSE 8
  BARS ...). It shows as soon as the song has parts. Drag a tile before
  or after another to reorder the whole song (every track comes along),
  Alt+drag to copy it there, click it to go there and select it,
  double-click to rename it, right-click for the part menu. This is the
  quickest way to build INTRO VERSE CHORUS VERSE CHORUS BRIDGE CHORUS
  OUTRO from a few written parts. Bars between two parts that no part
  covers show as a narrow mark with their length; click it to go there.
- The **ruler**: bars (or time), loop and punch, markers.
- **TEMPO**: the tempo map as a line, with a point at each change and the
  signature (meter) changes as small tags (3/4, 7/8) on their bar lines.
  See "Tempo and signature changes" below.
- **SONGS**: the songs of a set or an album in one project (see below).
  A song whose tempo changes or ramps shows its range (80-120 BPM).
- **PARTS**: the song's sections as coloured, named blocks. Double-click
  or right-click an empty place to add one (right click offers INTRO,
  VERSE, CHORUS, BRIDGE, OUTRO and more; VERSE counts itself: VERSE 1,
  VERSE 2). Click a part to go to its start and select it (outlined), double-click to rename it,
  drag its edges to resize it, click its loop sign to loop it (again: the
  loop off). Dragging a part moves the music, as below.
- **LYRICS & CHORDS** (under the parts, see below).

SONGS, PARTS and LYRICS & CHORDS are thin rows while they are empty, so
the tracks get the room; hover one for what it is for. Double-click and
right-click work on the thin row as on a full one, and the row grows as
soon as it holds something (or while a lyric is typed).

Bars go in and out across every track at once: the clips (cut where the
edit begins), their automation, the master's automation, markers, parts,
the loop and punch, and tempo and meter changes all move together. Each
edit is one undo step.

| Key or click | What |
| --- | --- |
| `Ctrl+Insert` | insert empty bars: as many as the loop when it is on, else one bar at the play position |
| `Ctrl+Delete` | delete the bars of the loop (or the bar at the play position); everything after moves back |
| `Alt+D` | copy the part at the play position after itself (verse to verse 2); with the loop on, the loop's bars |
| drag a part | move the section: its bars with every track's music, automation, markers and tempo go where the bright line shows; what was after it closes up |
| `Alt`+drag a part | copy the section there (VERSE becomes VERSE 2) |
| `Ctrl`+drag a part | move only the part's block, not the music |
| right-click a part | names, rename, colour, loop, hold, DUPLICATE, REPEAT x2 / x4, COPY, PASTE (a copied part before, after or over it), insert a bar before it, delete it with its bars (the gap closes), or delete only the part |
| `Ctrl+D` on a selected part | duplicate it: CHORUS 2 right after it |
| `Ctrl+C` on a selected part | copy it with every track's music |
| `Ctrl+V` | put the copied part in at the bar of the play position; later bars move on. A part copied in another project (opened in the same window) comes in with its music: its clips go onto the tracks of the same name, a new track for the rest, its audio files are copied into this project. The copied part is kept in `part-clipboard.json` in the settings folder, so it can still be pasted after NIRUDAW is closed and opened again (in this project or another); when its recordings were deleted since, `Ctrl+V` says which one is gone and pastes nothing |
| `Ctrl+Shift+V` | the copied part over what is there (from the bar of the play position); nothing moves |
| `Ctrl+X` on a selected part | cut it: the next `Ctrl+V` moves its section to the bar of the play position and the gap closes (Escape keeps it where it is) |
| `Delete` on a selected part | delete it with its bars; the gap closes |
| right-click the ruler | insert 1 or 4 bars, delete the bar, copy the bar after itself, bars or time |

Inserted bars are empty: automation holds the value it had where they go
in. Deleted bars take their clips, notes, markers and tempo changes with
them; the tempo and meter that were in force after them go on. A copied
part is named one up ("VERSE" becomes "VERSE 2") and brings its clips,
automation, markers and tempo changes into new bars; what was after it
moves on.

**Building a song from parts.** A part is a whole section across every
track. Duplicating, repeating, copying, pasting, moving or deleting it
carries all tracks' MIDI and audio clips (cut at the part's edges; audio
clips keep playing the same files), the tracks' and the master's
automation, tempo and meter changes, lyrics and chords, markers and the
part block itself, named one up (CHORUS 2, CHORUS 3) with the same colour
and the same Live morph. Each is one undo step. A part is selected with a
click on it (in PARTS or FORM) until you click elsewhere; while clips are
selected the keys work on the clips. COPY remembers the part, so PASTE
brings what the part holds when you paste. Parts stay independent after a
copy: changing CHORUS 2 does not change CHORUS, unless you link them.

**Linked parts (1.5.0).** Linked parts share their music: an edit inside
one of them (new, moved, trimmed, split or deleted clips, notes, takes and
comps, PROCESS results, automation points between the part's edges) is
made in every part of its
link set in the same undo step, and the status line says where it went
("Linked: also CHORUS into CHORUS 2, CHORUS 3"). Linked parts carry a
chain mark with the set's size (x3) on their PARTS and FORM tiles; while
one is selected, the others are outlined.

- **DUPLICATE ... LINKED** in a part's menu puts a linked copy right after
  it. Duplicating, copying or pasting a part that is linked already makes
  another linked copy; **DUPLICATE ... UNLINKED** makes a free one.
- **LINK WITH ANOTHER PART...** lists the parts it can be linked with. A
  part with the same music links as it is. A part with other music says
  so: **LINK WITH VERSE: REPLACE ITS MUSIC WITH CHORUS'S** replaces it
  (undo brings it back). Only parts of the same length, tempo and meter
  can be linked; overlapping parts never are, and the pieces of clips that
  run across a part's edges must be the same (split such a clip at the
  part's edges first).
- **UNLINK** takes a part out of its set; its music stays as it is. A set
  left with one part is no longer a set.

So that music is never overwritten without asking:

- An edit that changes two linked parts in different ways, or changes a
  clip that runs across a linked part's edge, is refused, with a message
  saying why. Edit inside the part, or unlink first.
- Recording, captured phrases and written automation are never copied: the
  part you recorded into leaves its set (its new take stays), and the
  status line says so.
- Moving, inserting, deleting or copying bars, tempo and meter changes and
  track edits are never copied either. A part that is no longer the same
  as its set afterwards (cut shorter, another tempo, a part edge dragged
  over another linked part) leaves the set, with a message.
- A clip moved out of a linked part leaves every part of the set; a clip
  moved in comes into all of them.
- An automation point exactly on a part's first beat belongs to the edge
  (copying and deleting bars put held values there) and is not shared;
  put shared points after the first beat.


### Tempo and signature changes

A song can change its tempo and its signature (meter) at any bar, as a
jump or as a ramp that glides from one tempo to the next.

**Adding a change.** Right-click the TEMPO row or the ruler at a bar:

| Row | What it does |
|---|---|
| ADD TEMPO CHANGE AT BAR n... | a small field opens at that bar with the tempo heard there; type the new BPM and press Return (Escape adds nothing). A double-click on the TEMPO row does the same at the nearest bar line (Shift: on the grid). |
| ADD TEMPO RAMP TO BAR n... | the same, but the tempo before it glides to the new one instead of jumping |
| ADD SIGNATURE CHANGE AT BAR n... | a field with the signature at that bar; type 3/4, 6/8, 7/8, 5/4 ... and press Return |
| METER 3/4 FROM BAR n ... | (TEMPO row) the common signatures in one click |

**Changing one.** On the TEMPO row:

| Do | What happens |
|---|---|
| drag a point up or down | its BPM (Shift: in tenths) |
| drag a point sideways | it moves along the bars (Shift: on the grid) |
| turn the wheel over a point or a line | its BPM up or down by 1 (Shift: 0.1); a run of turns is one undo step |
| drag the line between two points up or down | that stretch's tempo; a ramp moves as a whole and keeps its slope |
| double-click a point | type its BPM |
| right-click a point | RAMP TO THE NEXT TEMPO on or off (jump or glide), set it, delete it |
| drag a signature tag along the bars | the change moves to another bar |
| turn the wheel over a signature tag, double-click it | the next or previous common signature; type one |
| Alt+click a point or a tag | delete that change (the first tempo and signature stay) |

The first point (bar 1) always stays; delete the others with Alt+click
or the right-click menu. Each edit is one undo step. The status line
explains the row when the mouse rests on it.

**What follows a change.** Audio keeps its place in time: a recording
plays at exactly the same moment after a tempo change before it, so a
take never slips against what was played (the automation of audio
tracks stays with it). MIDI, parts, songs, markers, the loop and punch
range, lyrics and chords and the automation of instrument tracks,
buses and the master follow the bars, so a MIDI part still starts on
its bar after the change. A signature change starts a bar; bars count
on across it (bar 6 in 7/8 after three bars of 3/4), and the grid and
the ruler count in the new signature.

**At the playhead.** The top bar shows the tempo and signature where
the playhead is, while playing too; inside a ramp the tempo's label
reads RAMP and the number glides (Live's tempo reads RAMP there too).
Typing a tempo in the top bar sets the change that governs the play
position; inside a ramp it sets the tempo at the bar the playhead is
in, a point the ramp glides through, so both ends of the ramp keep
their tempo (in the ramp's first bar it sets the ramp's start). The TEMPO row's label shows the song's
tempo and signature, or how many changes it has.

**Click, count-in, export.** The click counts in each signature and
accents the first count of every bar (an eighth in 7/8 and 6/8). A
plain count-in counts one or two bars in the tempo and signature where
the recording starts, even right after a change; with pre-roll the
song plays, so the click follows the song. Playing, recording, Live,
the WAV and MP3 export, the MIDI file export (a ramp is written as a
tempo every 16th that keeps time with the project), the .RPP export (a
ramp is a linear tempo point, signatures are on the tempo envelope)
and the MIDI clock out all follow the map.
### Bars and real time together

From 1.5.1 a song in bars also shows real time, so you always see both.

- **The TIME row** sits under the bars in Record and shows minutes and
  seconds where they fall, following the tempo map (ramps too). The labels
  get closer or wider as you zoom. A click on it goes to that exact time
  (no snap), a drag follows the mouse. `Ctrl+Alt+T` (or the ruler's right
  click menu, or a right click on the row) hides it and shows it again;
  NIRUDAW remembers your choice. In a free-time project the ruler itself
  is in minutes and seconds, so there is no TIME row.
- **The counter** in the top bar shows the position large in one unit and
  small in the other underneath: bar.beat.tick (`12.3.240`) and
  minutes:seconds.milliseconds (`1:02.345`). Click the small line to swap
  which one is large (remembered). Before bar 1 (a count-in or pre-roll)
  the bars count back from 0: `0.4.000` is the last beat before the song.
- **GO TO**: `Ctrl+G`, or a click on the large number, opens a field in the
  counter. Type a bar (`17`, `17.3`, `17.3.240`) or a time (`2:35`,
  `1:02.500`, `95s`) and press Return: the play position goes there and
  Record scrolls to show it. Escape closes the field. A wrong entry
  says what it expects and the field stays open. In free time it takes
  times only.
- **Lengths in both units**: the status line shows the loop
  (`LOOP 5.1 TO 9.1 · 4 BARS · 0:08.000`), the punch range in the punch
  modes, and the selected clips (`2 CLIPS · 3 BARS 2 BEATS · 0:07.000`). A
  range in an audio clip shows its length in the hint line, and the
  tooltip of a part says how long it is. Lengths count whole bars with the
  signature of each bar, so a length across a signature change is right.
- **The position under the mouse**: rest the mouse on the ruler or the
  TIME row and a tooltip shows the bar, the time, the tempo (with "ramp"
  inside one) and the signature there. The SONG strip's tooltip says how
  long the whole song is.
- **Follow the playhead**: Record pages along with the playhead while it
  plays. `Ctrl+Shift+F` turns that off (the status line says FOLLOW OFF)
  so the view stays where you are working, and on again.
- **What is new**: after an update, NIRUDAW shows one short hint per start
  about a new feature (the REC MODE chip, the TEMPO row's menu, the TIME
  row and GO TO, the loopback test), each only once.

### Songs: a whole tape reel in one project

One project can hold several songs side by side, like a reel of tape: an
EP, a live set or a night's jam. They share the tracks, the plugins and
the mixer; each song is a stretch of the timeline with its own name, key,
tempo and meter. The **SONGS** row sits between the ruler and the parts.

| Click | What |
| --- | --- |
| double-click an empty stretch | a new song there: over the run of parts under the mouse, else 8 bars |
| right-click an empty stretch | a song from the loop, from the parts not yet in a song, 8 bars here, EXPORT ALBUM |
| drag a song, its start or its end | move it or its ends (whole bars; Alt free); songs never overlap |
| double-click a song | rename it |
| right-click a song | go there, loop it, rename, TEMPO, METER, KEY, colour, EXPORT ALBUM, delete it (keep or delete its bars) |
| `Ctrl` + right-click a song | its colour |

A song's **TEMPO** and **METER** are a tempo or meter change at its start
in the project's tempo map, with a change back where it ends, so the songs
after it keep theirs. Changes inside a song stay. The row shows each
song's number, name, tempo, meter and key (KEY takes any text, a dash clears it). Inserting, deleting and copying
bars moves the songs with everything else. Every song edit is one undo
step.

### Lyrics and chords

Under the parts lane the Record view has a **LYRICS & CHORDS** lane:
chords on its top row (in the accent colour), lyric lines under them,
each at a beat.

| Key or click | What |
| --- | --- |
| double-click the lane | write a lyric line there (on the chord row, or with `Shift`, a chord) |
| `Enter` | keep it; `Escape` leaves it |
| `Tab` | keep it and write the next one a bar on |
| `" / "` in the text | spread it one line per bar: `the first line / the second line` |
| double-click an item | edit it (empty text deletes it) |
| drag an item | move it on the grid |
| right-click | edit, make it a chord or a lyric line, delete; on the empty lane write a line or a chord here, or clear them all |

Inserting, deleting and copying bars moves the lyrics and chords with
the song. Each edit is one undo step.

In the Live view the lines become a **teleprompter**: the line being sung
large and bright, the next ones under it, the chords above their words at
their place in the line. It scrolls on in the last eighth of each line.
It shows whenever the project has lyrics; `T` turns it off and on.

### Sync lyrics to a vocal take

**SYNC LYRICS...** (a vocal clip's right-click menu, PROCESS) listens to
the take and lays the lyric lines, and each of their words, onto it in
the LYRICS & CHORDS lane. The words are heard on this machine only: by
the installed NIRUDICTATE and its speech models (Swedish and English),
nothing is sent anywhere. Without NIRUDICTATE the dialog says so
(`nirux extras install nirudictate`), and without a model for the
language it names the one to install (`nirudictate models install
sv-small`).

| Setting | What |
| --- | --- |
| LANGUAGE | SWEDISH or ENGLISH (guessed from the lane's words, else from the desktop language); a change hears the take again |
| LINES | THE LANE'S, AS TYPED: your own lines (in the take's span, or with none there every line not synced yet) are matched to the words heard, and keep your spelling; AS HEARD: one line per sung phrase, the words as heard |

The preview shows each line's start on the take, the words under it and
the phrases found; the summary says how many lines and words land.
APPLY puts them in the lane in one undo step; chords and lines outside
the take stay. A word that was heard wrong, missed or extra does not
throw the rest off: the lines start where their phrases start, and a
missed word is placed between the words around it. The words are
placed on the sung syllables, which is close for clear singing; long
held notes, melisma and backing vocals in the same take make word times
less exact, and a drag fixes a word that landed wrong. A synced line
stays on the singing when the tempo changes (a tempo or meter edit, or
TEMPO FROM PLAYING), like the audio; lines that are not synced follow
the bars as before. In a linked part, syncing or comping a line works as
anywhere else: a line comped there is comped in the linked parts too
(it is the same music), while each part keeps its own lyric lines.

A synced line shows each word at its own place in the lane (when there
is room; zoomed out it shows the line as one text). Corrections by hand:

| Do | What |
| --- | --- |
| drag a line (its first word) | move the whole line, its words follow |
| drag a later word | move only that word, between its neighbours |
| double-click a line | edit its text; the word times stay when the number of words stays, else they are spread over the line |

### Comp per lyric line

With the comp lanes open (a clip with two takes or more), a thin mark and
**L1, L2, ...** show where each lyric line starts. Right-click a comp
lane under a line for **LINE 3  ...** with **FROM TAKE n** rows: that
line's span (from just before its first word to just before the next
line) is swiped from the take, with the usual crossfades, in one undo
step. The take that plays the whole line now is ticked. The same rows are
in the clip menu under **LYRIC LINES**, one submenu per line.

### Voice cues

With the click on, a voice says the **next part's name a bar before it**
("verse two", "chorus", "pre chorus") and **counts in** ("one, two,
three, four"). It goes only where the click goes (Settings > TIME >
Click: MAIN, CUE or BOTH, so set CUE to keep it off the PA), never into a
recording or an export, and only while the click sounds. In Live a
change you ask for is said at once, and a part on HOLD does not announce
the next one every time it repeats.

The voice is a small speech synthesizer inside NIRUDAW (no samples, no
network). It knows INTRO, VERSE, CHORUS, PRE, BRIDGE, OUTRO, SOLO,
BREAK, END, DROP, HOOK, PART and the numbers one to eight; REFRAIN says
"chorus", CODA "outro". A part whose name has none of these words is
called "part" and its number. Settings > TIME > Click: VOICE CUES on or
off and its level (0, -6, -12 or +6 dB against the click). It is on in
new and old projects; it only speaks when the click does.

## Feel

FEEL makes programmed drums, bass and keys sound played: a drummer's
accents and drift, a tired foot at the end of a long double kick part,
ghost notes that stay soft, a bassist on the kick or laid back, a pianist's
rolled chords. It is meant for music that should live (doom, funeral doom,
black, death, ambient and ritual), not for tight, straight music. Your
notes never move: FEEL changes what is played, and BAKE writes it into the
clips when you are happy.

FEEL is off until you start it.

1. Click **FEEL** in the top bar (after CLICK), or `Ctrl+Alt+Shift+F`. The
   chooser lists every MIDI track with the role FEEL suggests (from the
   track's name, its NIRUSAMPLE sample or pack, NIRUDRUMS as a whole kit,
   NIRUBASS as bass, synths as pads). None is ticked.
2. Tick the tracks that play in the band. Click a role to change it
   (KICK, SNARE, HI-HAT, RIDE, TOMS, CYMBALS, DRUM KIT, BASS, KEYS, PAD /
   SYNTH; a right click goes back). Drag a track's amount (100 % is the
   band's).
3. Pick a **STYLE**: DOOM, FUNERAL DOOM, BLACK RAW, BLACK ATMOSPHERIC,
   DEATH OLD SCHOOL, DEATH TIGHT, AMBIENT / RITUAL (ROCK 8 and ROCK 16 as
   extras). Each style sets its own AMOUNT (DEATH TIGHT is light).
4. Press **START FEEL** (or Enter). From now on every change in the
   chooser is heard at once and is an undo step.

Play and listen. **`F`** while it plays switches A/B: B is the band as
written, A with FEEL (the chip shows B; a right click on the chip does the
same). A/B is only what you hear: an export always has FEEL when it is on.

The controls:

- **AMOUNT**: how much feel. **ENERGY**: softer and laid back (low) to
  harder and pushing (high). Energy can follow the arrangement: each part
  can have its own (the project's `part_energy`), or a curve over the song.
- **NEW TAKE**: the same feel, played another time (a new seed). The
  same take always plays the same, in every playback and export, so you
  can record guitars against it.
- **MORE**: ACCENT, PUSH / LAY BACK, DRIFT (how much the band leans
  together), LENGTH, KEYS SPREAD (how chords are rolled) and TOP VOICE.
- **TEMPO BREATHING** (in MORE, off by default): the whole band breathes
  a little in tempo, and the click follows it. Audio you recorded does not
  move, so with audio in the project the chooser offers **LOCK FEEL**:
  locked, nothing that changes the sound can change until you unlock it.

What FEEL does, by role:

- drums: accents by the place in the bar (the downbeat, the backbeat, the
  offbeats); fast notes lower and more even, slow notes with a wide range;
  fatigue over long blasts and double kick (the velocity sinks and the
  timing wobbles, and it comes back after a break); the left foot and the
  other hand a little weaker in fast runs; the hi-hat lighter on the
  backbeat; ghost notes stay soft; fills rise; crashes speak at the start
  of a part; timing moves by a share of the note step, never by fixed
  milliseconds; the whole band leans together;
- bass: on the kick where they play together, or laid back in the doom
  styles, with its own feel for note lengths;
- keys: chords rolled a little, the top voice brought out, the left hand
  softer and a little later, lengths that vary, a slow rubato; pads and
  synths vary less.

Fine-tuning:

- The Edit view shows **shadows** where FEEL plays each note (stronger is
  louder) under the notes as you wrote them. Edit the notes; the shadows
  follow.
- **PIN (FEEL)** in the note menu or `Shift+P` keeps the selected notes
  exactly as written (a small mark on the note).
- In a clip's menu: **FEEL OFF FOR CLIP** (and on again), **BAKE FEEL
  INTO CLIP**. The track menu has **FEEL...** and **BAKE FEEL INTO
  CLIPS**; the chooser has **BAKE INTO CLIPS** for the whole band.
- BAKE writes real notes that play exactly as FEEL played them and turns
  FEEL off for those clips. `Ctrl+Z` undoes it. The clip from before is
  kept in the project: **RESTORE PRE-FEEL** brings it back later, even
  after saving, until you choose **DISCARD PRE-FEEL**.
- Each track in the band has a chip in its header ("HH 70%"); a click
  opens the chooser on that track. STOP FEEL turns FEEL off and keeps
  everything for the next time.

FEEL works on the notes NIRUDAW sends, before the instrument: NIRUSAMPLE,
NIRUBASS, every other instrument and MIDI out get the same notes, so
layered instruments stay together. Notes an instrument makes itself (an
arpeggiator, a sequencer inside a plugin) and live playing and monitoring
are never changed. MIDI that was played in (off the grid) gets half the
amount, as it has its own feel already.

On a whole kit track (NIRUDRUMS, or the MIDI track of KIT TO TRACKS) each
note gets the role of its drum: by its row's name in the drum grid (a
layered kit's own keys, `SNARE ...` on 70, `HAT HALFCLOSED` on 55), else by
its General MIDI key. Ghost notes stay soft, so on a piece with five
velocity layers they stay in the two soft layers, and the hi-hat's
articulation keys keep the hi-hat's role.

Settled for this version: `F` is the A/B key; one ENERGY for the whole
band (by part or as a curve); played-in MIDI gets half the amount.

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

Writing starts at your first move: taking a control (a click on a fader,
a pan or a plugin knob, a knob touched on a controller) and letting go
without moving it writes nothing, so a click never flattens what you drew.
TOUCH replaces only from the first move until you let go; LATCH from the
first move until you stop. A lane that is OFF is never written: the
control sets the value as if there were no lane, and the lane keeps its
points. When the play stops the status line names what was written (for
example `Automation written: PAN on BASS`), and `Ctrl+Z` takes it back.

With AUTO off, a lane that plays sets its control, so moving that fader or
knob is not heard. NIRUDAW says so in the status line (`PAN on BASS has
automation, the lane sets it: ...`): turn on TOUCH or LATCH and play to
write, draw in the lane, or turn the lane OFF with its lamp.

### Automation lanes: show, hide, keep

The lanes of a track open under it in Record. Which tracks have their
lanes open (and how tall the lanes are) is saved with the project, so a
project opens again with its lanes as you left them.

- **The lanes button** (the curve after M and S in the track header, in
  every track size, COMPACT too) shows or hides the track's lanes. It
  glows (an accent edge and the number of lanes) when the track has
  automation and its lanes are closed, and its tooltip names the lanes:
  `2 automation lanes: VOLUME, PAN`.
- **A closed track previews** its main lane (VOLUME, else the first one)
  as a thin line along the bottom of its row, so you can see that
  something is there and what it does.
- `Alt+A` shows or hides the selected track's lanes, `Ctrl+Shift+A` shows
  every track that has automation (SHOW ALL AUTOMATION) and
  `Ctrl+Alt+Shift+A` hides them all (HIDE ALL AUTOMATION). They are in
  TOOLS (VIEW, and MIX > AUTOMATION), in COMMANDS, on the `?` card and in
  Settings, KEYS. The track menu has SHOW AUTOMATION / HIDE AUTOMATION.
- **From Mix**: right-click a fader, a pan or a send (every look) for SHOW
  AUTOMATION LANE. Record opens, scrolled to the track, with the lane
  shown (made at the control's value now when the track had none).
- **ADD LANE FOR LAST TOUCHED** (TOOLS > MIX > AUTOMATION, COMMANDS): a
  lane for the plugin parameter you moved last, in its window or on Mix,
  shown in Record.
- **+ LANE** under the open lanes adds one. A new lane starts at the
  control's value now, so adding a lane never changes the sound.

A lane's header:

- **The lamp** at its left turns the lane on or OFF. An OFF lane is still
  drawn (greyer, with OFF on it); its points are kept and nothing plays
  them.
- **The name** selects the lane (it is lit); a click there changes
  nothing.
- **The X** at the right removes the lane. A lane with points asks first:
  the X turns into REMOVE?, a second click on it removes the lane (a
  click anywhere else keeps it), and the status line says `PAN lane
  removed (Ctrl+Z brings it back)`. Undo brings the lane back with every
  point, and shows it.
- **A right click** on the header or in the lane opens the lane's menu:
  CLEAR SELECTION RANGE (the time range made with `Ctrl` + drag over the
  lanes, else the loop; what is around it stays), CLEAR LANE... (asks
  first; the value at the play position stays), COPY POINTS (the range,
  else the whole lane) and PASTE POINTS at the play position (a shape
  copied from VOLUME pastes onto PAN as the same shape), TURN LANE OFF or
  ON, LANE HEIGHT (SMALL, NORMAL, LARGE, XL; saved), HIDE LANES and
  REMOVE LANE... (asks first). A right click never adds a point.

### Sidechain: one track's sound steers another's effect

NIRUCOMP, NIRUGATE and NIRUSHAPE have a key input: they can react to
another track instead of to their own sound. Typical uses: the bass ducks
under the kick, a pad pumps with a drum loop, a gate on a synth opens
only on the hi-hat, a vocal pushes a guitar wall down a little.

In the FX panel (`Shift+F`), these effects show a **KEY** button on their
row. Click it and pick the track or bus to listen to (NO KEY goes back
to the plugin's own input). The row then reads `KEY: KICK`, and the
plugin's own Key Source switches to Sidechain (NIRUCOMP, NIRUGATE; for
NIRUGATE's ducking set its duck mode to Key). Choosing a key is one undo
step and is saved with the project.

What the effect hears is the key track's sound **after its effects and
before its fader**. So moving the kick's fader, muting it or soloing
something else never changes how the bass ducks. A muted "ghost" kick
track (one only meant to steer the ducking) still works.

The key is lined up with the plugin delay compensation: when the kick's
own plugins delay it, the keyed track waits for it before the effect,
and the rest of the mix waits along. A key from a bus is on time when the
tracks feeding it have no delaying plugins (the usual case); otherwise it
can come a few milliseconds late. A track can not be keyed from a track
or bus it plays into (that would be a loop); NIRUDAW says so instead.

### VCA faders: one fader for a group of tracks

A VCA fader moves the level of several tracks at once without touching
their own faders or their automation. Each member plays at its own
fader plus the VCA's level, so the balance you set between the drums
stays as it is when you ride the whole kit down 3 dB.

- **Make one**: the track menu (right-click a track header in Record or
  a channel name in Mix), NEW VCA FROM SELECTED. The track and the rest
  of its edit group follow the new VCA.
- **Add or remove tracks**: the track menu of the track, FOLLOW VCA n or
  LEAVE VCA n. A track can follow more than one VCA; their levels add.
- **In Mix** the VCA has its own channel (in all three looks) with its
  fader, mute and solo, and how many tracks it moves. Members show a small
  `V1` tag beside their name (`V1+` when they follow more than one).
- **Mute and solo**: the VCA's mute mutes its members; its solo solos
  them.
- **Automation**: the VCA has a volume lane in the Record view like any
  track, drawn or written with TOUCH and LATCH. It plays on top of the
  members' own automation.

A VCA has no sound of its own: no plugins, sends, input or meter, and it
gets no stem when you export stems. An export to REAPER (.RPP) folds its
level and mute into the members.

The headphones are not moved by a VCA: cue mixes are taken before the
fader, so riding or muting a VCA changes the main mix only, like a send
before the fader. COPY MAIN MIX takes what the main mix plays: each
track's fader plus its VCA levels (silent when a VCA is muted). In a cue
view a VCA fader does nothing; set its tracks there. A VCA can not be
modulated or followed by a modulator (it has no sound of its own):
modulate its tracks instead.

### The monitor section: MONO, DIM, speakers, PHONE

The right end of the Mix header (in every look) changes what you hear
on the speakers, never the mix and never an export:

- **MONO** (`Alt+M`): both sides summed, to check that the mix holds
  together in mono.
- **DIM** (`Alt+Shift+M`): the speakers 20 dB down, to talk (the level is
  set in Settings > Device > OUTPUTS).
- **MUTE** (`Ctrl+Alt+0`): the speakers off.
- **PHONE** (`Alt+Shift+P`): a small speaker in mono, about 300 Hz to
  3.4 kHz with the honk such speakers have: does the song still read on a
  phone or a laptop?
- **A**, **B**, **C** (`Ctrl+Alt+1` to `3`): the speaker set. A plays on
  the main outputs; B and C on the pairs chosen in Settings > Device >
  OUTPUTS, each with a name (a click on it gives the next: MONITORS,
  SMALL, LAPTOP, MONO CUBE, CAR ...) and a trim, so the same mix plays
  equally loud on each. The change fades out and in.
- The **correlation** meter: right of the middle the two sides agree
  (all the way right is mono), around the middle they are wide, left of
  it they are out of phase and will cancel in mono.

The headphones (the cue outputs) are never dimmed, muted or summed by
these. The status line says MONO, DIM, SPEAKERS MUTED, PHONE CHECK or the
speaker set while one is on, so a dimmed speaker is never a mystery. The
device remembers the speaker set; the rest starts off each time. Each of
them is a key in Settings > KEYS, so a controller button (a nanoKONTROL2
button, for example) can be learned for MONO or DIM.

#### LISTEN: one more way to hear the mix

The **LISTEN** chip, between PHONE and the speaker sets, holds the other
checks in one place so the header stays clean. A click opens its menu,
**`Alt+L`** goes to the next mode, **`Alt+Shift+L`** (or a right click on
the chip) turns it off. The chip shows the mode while one is on, and the
status line says LISTEN and the mode.

- **SIDE**: L minus R, what MONO takes away (reverb tails, wide
  guitars, anything out of phase). A centred vocal or kick disappears.
- **LEFT**, **RIGHT**: one side in both speakers. **L-R SWAP**: the
  sides swapped, to hear whether the mix leans.
- **LOW**, **MID**, **HIGH**: a band solo. The bands are split with
  Linkwitz-Riley filters at two points, by default 150 Hz and 2.5 kHz
  (under 150 Hz the kick and the bass, above 2.5 kHz the pick attack,
  the fizz and the cymbals); the menu's chips set them (80 to 250 Hz and
  1.5 to 5 kHz). The device remembers them.
- **EARBUDS**, **LAPTOP**, **CAR**: approximations in the style of
  PHONE, not measurements of any real product. EARBUDS: little deep
  bass, a mid-bass bump and a hard peak around 3 kHz. LAPTOP: nothing
  under 200 Hz, a boxy middle and a narrow image. CAR: the cabin lifts
  the lows, a muddy low middle, the highs rolled off and the image half
  as wide.
- **X-FEED** (headphone crossfeed): a little of each side, low passed,
  in the other ear, after Bauer (the bs2b filters at 700 Hz and 4.5 dB),
  so a hard-panned guitar on headphones sounds more like speakers.

LISTEN works after MONO and PHONE and before DIM and the speaker set, on
the speakers only: never the headphones, an export, a render or a
recording. A change fades out and in like the speaker sets, and with
LISTEN off nothing runs.

### Reference A/B

Drop a finished song (WAV, FLAC, MP3, Ogg) on the Mix view to compare
your mix with it (one file; several files become new tracks). The REF button in the Mix header shows its name and
the gain used to match it. **Ctrl+Alt+R** (or a click on REF) switches
between your mix and the reference, with a short crossfade, at the same
place in the song; HEARING REF is lit while you hear it. A right click
on REF opens its menu (below).

The two are loudness-matched: the reference is measured once (integrated
LUFS) and played at your mix's integrated loudness since play started
(or at -14 LUFS before the mix has been measured), so you compare sound,
not volume. The reference is mixed after the master and only to your
speakers: it never reaches an export, a render or a recording.

#### Four references, a loop region, COMPARE (1.20)

- **Four slots.** Each song dropped on Mix takes the next free slot (up
  to four; with four, it takes the place of the one heard). The REF
  button says which one plays (`REF 2/3`). **`Ctrl+Alt+Shift+R`** goes to
  the next slot, with a short fade when you are hearing the reference;
  the REF menu picks one. Every slot is matched to the mix's loudness on
  its own. The project keeps its references (and opens with them).
- **A loop region of the reference's own.** Open **COMPARE** and drag on
  the reference's overview to loop a part of it, for example its chorus.
  While you hear it, the region plays from its start where your song
  started playing (or looped back), whatever the song position, so your
  chorus (with the song's loop on it) meets its chorus. WHOLE SONG (or
  LOOP: THE WHOLE SONG in the REF menu) goes back to playing the whole
  song at the song position.
- **COMPARE** (`Ctrl+Alt+Shift+C`, or COMPARE... in the REF menu): the
  spectrum of the mix and of the reference over each other (1/6 octave,
  smoothed, the reference moved to the mix's level so the curves show
  tone, not volume), and side by side the width (the side share, also
  under 150 Hz), the correlation, the crest (peak to RMS), the loudness
  range of the short-term loudness and the integrated loudness, with a
  few words where they differ. The mix is measured from where play
  starts (RESET MIX starts again), from a copy of the master taken while
  COMPARE is open, off the audio thread; the reference's loop region (or
  the whole song) is measured once on a thread of its own, with the same
  analyser as NIRUREF.
- **The personal reference library.** ADD n TO THE LIBRARY in the REF
  menu copies the song into `~/.config/nirudaw/references/` (the library
  keeps its loop region too, in `library.json` there); the project then
  names it in the library, so it is found on every computer the library
  follows you to with NIRUVAULT. FROM THE LIBRARY puts a library song in
  the next slot, with its loop region. A song dropped from that folder is
  named in the library as well.

The REF menu also has TAKE n OUT. A song that is not there (moved, or a
library not synced yet) shows why in the menu and stays in the project.

### Slow shapes: ramps, sines and drift over many bars

The chip at the bottom right of every automation lane's header picks how a
drag in a lane draws (right-click steps back):

- **POINTS**: as always, a click adds a point and a drag moves it.
- **RAMP**: a straight line from where the drag begins to where it ends (a
  drone that opens over 32 bars).
- **SINE**: a slow swell around where the drag begins; drag up or down for
  its depth. The chip beside it sets the period: 1, 2, 4, 8, 16 or 32 bars.
- **DRIFT**: a smooth random wander around where the drag begins, as deep
  as the drag is high, changing direction about once per period. Every
  drift is a new one.

A shape always covers whole bars, from the bar the drag began in to the
end of the bar it ends in; the span and its name show while you drag (for
example `16 BARS SINE`). The points it replaces are the ones under it;
points before and after stay. One shape is one undo step.

### Modulators: LFO, DRIFT, FOLLOWER and STEPS

A modulator moves a fader, a pan, a send or a plugin knob by itself, all
the time, without drawing automation. Open MODULATORS with `Ctrl+Alt+W`
(for the selected track) or choose MODULATE... in a track's menu (a
right-click on its name or on its strip in the mixer). Add one with the
buttons at the top:

- **LFO**: a wave that repeats. SHAPE is SINE, TRIANGLE, SQUARE, SAW,
  RANDOM (a new value each cycle) or SMOOTH (random values with smooth
  glides between them). RATE is in Hz (FREE) or a note length (IN TIME:
  1/16 up to 32 bars, also dotted and triplet values). PHASE moves where
  the cycle starts. OTHER VALUES gives RANDOM and SMOOTH a new row of
  values.
- **DRIFT**: a slow random wander. WANDER is about how long it takes to
  change direction (half a second up to 10 minutes). ANOTHER picks a new
  path.
- **FOLLOWER**: the level of another track or bus. FOLLOWS picks the
  track, ATTACK and RELEASE how fast it rises and falls, GAIN how much the
  level is lifted before it is used, INV turns it upside down (loud gives
  less).
- **STEPS**: up to 16 values in time. STEP is each step's length, STEPS
  their number, GLIDE how much each step slides into the next. Click in a
  step's column where its value should be.

The picture shows where the modulator goes next (a follower: where it has
been), and the dot is where it is now.

**What it moves.** Press LEARN and touch a fader, pan, send or a knob in a
plugin window: it joins the modulator. Or press + TARGET, step to the track
and to what (VOLUME, PAN, a SEND, or one of the plugins' knobs), and press
ADD. One modulator can move many things, and the same thing can be moved
by many modulators (they add up). Each target has its own DEPTH, stepped
with ‹ › or the wheel, 5 % a step, and it can be negative (the other way):

- on a fader or a send, full depth is 24 dB up and down (25 % is 6 dB);
- on a pan, full depth is from left to right;
- on a plugin knob, full depth is the whole knob.

The fader, the knob or the automation is the middle the modulator swings
around, so you can still move it while the modulator works. A fader or pan
that is modulated has a `~` above it in the mixer (`~P` for the pan), and
an automation lane that is modulated has a `~` after its name. The knob in
a plugin window does not move with the modulator, and the saved project
keeps the knob where you put it.

**Always the same.** LFO, STEPS and DRIFT follow the song position: a
render is the same every time, a render that starts in the middle of the
song is the same as those bars played through, and an LFO in time stays in
time after a jump. When the song is stopped, modulators keep moving on
their own clock, so you hear them while you set them up. A follower hears
its track after its effects and before its fader, so a muted track can
still drive it.

**Limits.** At most 64 modulators. A follower cannot follow a track it
moves, and modulators that follow each other in a circle are refused (a
sidechain key counts too: when the KICK keys the BASS, a follower of the
BASS can not move the KICK). A VCA
fader can be neither moved nor followed. A
follower is about a millisecond behind its source, and in a render from
the middle it starts from silence. Modulation is worked out every 32
samples and drawn as straight lines between. An LFO cannot restart on each
note yet.

**An ENSAMVERK recipe.** A dark drone that breathes by itself:

1. On the drone's instrument track add a **DRIFT**, WANDER 30 S, then
   LEARN and touch the filter's cutoff in the plugin window. Set the depth
   to about 20 %.
2. Add an **LFO**, SMOOTH, IN TIME, 8 BARS, + TARGET the drone's send to
   the reverb bus at about 25 % (6 dB): the room grows and shrinks.
3. Put a muted kick track under it (a "ghost kick" on every beat) and add
   a **FOLLOWER** that FOLLOWS the kick, ATTACK 1 MS, RELEASE 300 MS,
   moving the drone's VOLUME at about -40 %: the drone ducks in time with a
   kick nobody hears.
4. Add a slow **LFO** (SINE, 0.05 Hz) on the drone's PAN at 30 % for a
   little width that never repeats in step with the bars.

### The mixer's looks: DEFAULT, COMPACT, CONSOLE

`V` (or the buttons at the top left of Mix) steps through three looks;
NIRUDAW keeps the look per screen setup, so a laptop can be COMPACT and
the studio's big screen CONSOLE.

- **DEFAULT**: the strips described above. The fx slots show a small
  **macro knob**: the plugin's main control (DRIVE on NIRUDIST, MIX on a
  reverb ...). Drag it, `Shift` for fine; it is the same parameter as in
  the plugin's window, writes automation like any knob, and is one undo
  step per drag.
- **COMPACT**: narrow strips (56 to 76 pixels) for many tracks on a small
  screen: name, meter, fader, pan, mute and solo, the first inserts as
  chips (up to four on a tall screen, fewer on a short one, none on a
  very short one) and an **FX** chip over the level: how many effects the
  track has (FX 2, amber when one is bypassed); a click opens the track's
  FX panel, or the plugin list on **+ FX** when it has none.

**Inserts and sends in every look (1.6.6).** An insert is a chip: its
light (green on; a click bypasses it), a small colour mark for what kind
of effect it is (orange amp, rig, drive and tape; blue EQ; yellow
dynamics; teal reverb, delay and modulation; grey the rest) and its name.
A click opens the plugin's window, a drag moves it up or down (DEFAULT
and CONSOLE), and a **right click** gives its menu: OPEN, BYPASS,
**REPLACE...** (the plugin list; what you pick takes its place, one undo
step), REMOVE and **COPY TO SELECTED CHANNELS** (the plugin with its
settings at the end of each picked channel's effects, one undo step; pick
channels with `Ctrl`+click on their names first), then **STRIP...** (the
strip presets, 1.8.0; on the master **MASTER PRESETS...**). A send shows its bus by
a short name (VERB, DLY, ROOM). An empty send (+ SEND in DEFAULT, the
empty ring with a `+` in CONSOLE) offers **NEW REVERB RETURN** and **NEW
DELAY RETURN**: a new bus (VERB, DLY) after the tracks with NIRUVERB (Dark
Hall) or NIRUDELAY (Quarter Note Tape), fully wet, and this track's send
to it at -12 dB, all one undo step; below them the busses the track does
not feed yet.

In every look a folder's strip has an arrow at its top right that hides or
shows the strips of its tracks (SHOW and HIDE THE FOLDER'S STRIPS in the
track menu in Mix); a closed folder strip says how many it holds (+5).
In CONSOLE (1.10.0) the arrow sits in a box in the folder's colour that
lights under the pointer, answers a few pixels around it and says what a
click does. This
is Mix's own: a folder can be closed in Record and open in Mix. The strips
of a folder share a band in the folder's colour along their top. Tracks
hidden in Mix have no strip; the line under the look buttons says how many
are not shown.
- **CONSOLE**: a vintage desk. Each channel is a **NIRUSTRIP** channel
  strip: input, drive, the four band EQ with high and low cut, the
  compressor with its gain reduction meter, sends, pan and a long fader,
  with a VU meter above. The first time you touch a channel's knob,
  NIRUSTRIP is added to the track's effects (one undo step, a plugin like
  any other; remove it in the FX panel). Click a channel's name for a
  larger channel. The right side is the master section: the loudness
  line under its meters (M, S, I and true peak, as DEFAULT's LCD; GR
  while the limiter works), the desk model
  (ALBION, REGENT, COAST, VALVE, ROOK, GARAGE, PORTA, IRON, each with its
  own panel colour), SET EVERY CHANNEL TO THIS DESK, HEAT, the master's
  **INSERTS** (below), the master
  fader with its level in dB, the limiter with its ceiling (CEIL, drag or
  the wheel, a double-click for -1.0 dB), MASTER... and Export. With few tracks the
  channels grow wider, and the rest of the desk is one blanking plate
  with **+ TRACK** (the new track panel, like `N`) and **+ BUS** (a new
  bus, like `Ctrl+B`). Between DYN and SENDS every channel (busses and
  folders too) has **INSERTS**: its effects by short name (RIG, COMP,
  VERB), each with a light that bypasses it (green on, amber bypassed).
  Click a name to open the plugin, drag it up or down to change the
  order, `+` on the INSERTS line adds one (the plugin list), and when a
  channel has more than it shows (three on a laptop, four on a taller
  screen, fewer in a short window) the last row says **+2 MORE** and
  opens the FX panel. Each row has the kind's colour mark and the right
  click menu described above, and each send knob has its bus's short
  name under it.
  An instrument track's instrument is the first INSERTS row (tinted;
  a click opens it, its light bypasses it, the right click gives its
  menu; **+ INSTRUMENT** picks one), as it is DEFAULT's first slot.
  An effect with a main control (DRIVE on NIRUDIST, MIX on a reverb, as
  DEFAULT's macro knob) has a small **knob at the right end of its row**:
  drag it (`Shift` fine), the wheel, a double-click for the plugin's
  default. A click on the word **INSERTS** opens the FX panel (every
  insert, KEY for a sidechain, RENDER and FREEZE). A click on an insert
  makes it the one `Delete` removes and `Enter` opens, as in DEFAULT.
  The enlarged channel lists all of them beside its fader, and has the
  track's **Trim** knob beside PAN (before every effect, as DEFAULT's
  TRIM: drag, the wheel, a double-click for 0 dB).
- **The master's INSERTS in CONSOLE (1.10.0).** Between HEAT and the
  master fader the master has the same INSERTS block as a channel, with
  the whole name of each effect: the kind's colour mark, the light that
  bypasses it, a click opens it, a drag moves it, `+` on the title line
  (or **+ INSERT**) adds one from the plugin list (NIRURACK, NIRUMASTER, a
  hardware insert), **+N MORE** and the word INSERTS open the FX panel
  with every master effect, and the right click gives the insert menu
  with **MASTER PRESETS...**. A master character reads `HEAT 50%` and its
  knob turns AMOUNT (drag, the wheel in steps of 5 %, `Ctrl` 1 %, a
  double-click for 50 %), as in DEFAULT and COMPACT. It shows four rows on
  a laptop, six on a full HD screen and eight on a tall one. The wheel
  works on the master fader, HEAT, TONE, DRIFT and CEIL too.
- **More in CONSOLE (1.10.0)**, so nothing needs another look: the right
  click on a used send knob gives PRE FADER, BACK TO -12 DB and REMOVE
  SEND (the wheel moves a send); a track that follows a VCA fader has its
  tag (V1) at the right end of its scribble strip; a fader a modulator
  moves has the `~` mark in its top corner (`~P` for the pan); a
  hardware insert's row says how it is when you point at it; INPUT's `Ø`
  is lit when the channel is heard flipped, whether the desk or
  DEFAULT's `Ø` (the track's own) flipped it. Knob names are
  printed large enough to read, and a knob shows its value while you
  point at it or turn it. Double-click a knob to reset it, `Shift` while
  dragging for fine steps, the wheel steps it.

**Playing the desk (1.3.0).** Every control on a channel is heard at
once, the first touch included:

- **DYN and EQ switch themselves in.** Turning Thresh, Ratio (or, on the
  wide channel, Attack, Release, Makeup and Mix) switches the dynamics
  in (the DYN IN cap lights), and an EQ band switches the EQ in, in the
  same undo step as the knob. A section that is out draws its knobs
  dimmed; its IN cap switches it out again for a comparison. The gate,
  the filters, Input and Drive work on their own.
- **Drive is a colour you hear.** The default (30) is the desk's gentle
  colour; from the middle of the knob up the preamp is pushed harder, so
  the top half is a clearly heard saturation. AUTO beside the INPUT
  title (lit: on) keeps the level the same while you turn Input and
  Drive, for a fair comparison; switch it off and Input is a plain gain.
  The small LED by Drive glows with the harmonics the channel makes.
  Strips saved by NIRUDAW 1.2 (and REAPER projects) keep the old, gentler
  Drive curve so a finished mix sounds the same; turning Drive on the desk
  (or a paste, RESET STRIP, a channel preset) gives that strip the new
  curve, in the same undo step.
- **DESK** beside the model name takes the whole strip out of this
  channel (it reads OUT, amber): an A/B per channel.
- Each channel shows its fader in dB under the fader and has a **clip
  LED** in the meter that stays lit after the channel reached full scale
  (click the meter to forget it).
- **A frozen track's channel is grey** and says FROZEN: unfreeze it (the
  track menu) to change it; its knobs never move without sound.
- **The wide channel** (click the name): three knobs a row with Output,
  the mid bands' Q, Attack, Release, Makeup, Mix and the gate's Range; a
  small curve of the EQ and filters as they sound; three sends (`Alt`
  click a send for pre or post fader); and beside the fader ARM, MON
  (AUTO, ON, OFF), the OUTPUT (click for the next bus) and the channel's
  INSERTS (click a name to open it, the square bypasses it).
- **Right click anywhere on a channel** (in every look) for the track
  menu with the strip's own rows: COPY STRIP, PASTE STRIP, RESET STRIP
  and CHANNEL PRESET (VOCAL, KICK, SNARE, BASS, DRUM BUS, PAD, GUITAR,
  WARM: a start in the channel's desk model). Each is one undo step.
- With few tracks, DEFAULT and COMPACT leave the empty part of the mixer
  as one plain bay with + TRACK and + BUS, as CONSOLE does.
- The line beside the cue buttons (`V: next look`, the number of tracks,
  NOT SHOWN, HEAT, A/B) leaves out what does not fit, least needed first;
  point at it for the whole text.

![NIRUDAW, the CONSOLE look of Mix](screenshots/nirudaw-console.png)

**HEAT** (the master strip in every look) is the colour of an analogue
desk summed across the mix: each track gets a slightly different channel
(the desk's drive, a tolerance per channel set by DRIFT), and the master
bus its own stage. TONE tilts it warm or bright, NOISE adds the desk's
quiet hiss (it follows the music), XTALK a little crosstalk on the bus.
HEAT at 0 is off and costs nothing. **A/B** plays the mix without HEAT at
the same loudness, to judge it fairly; Export always includes HEAT. HEAT
is saved with the project and its changes are undo steps.

### Plugin CPU, insert MIX, role plates, ROUTING (1.19)

**Every insert's CPU.** While Mix is shown (or the CPU popover is open)
the engine times each plugin; every insert chip in every look gets a
thin bar along its bottom, green while light, through amber to red when
the plugin takes a quarter of the audio block. Point at a chip: the tip
says its exact share of the block, its latency (PDC, frames and ms),
whether its track renders AHEAD (anticipative rendering, 1.18) or runs
LIVE, and its MIX. With Mix hidden and the popover closed nothing is
timed, so it costs nothing.

**MIX on every insert.** An insert can be blended with the dry sound,
0 to 100 %: the right click menu's **MIX** row (100, 75, 50, 35, 20,
10 %), or `Alt` + the wheel on the chip (5 % steps, `Ctrl` for 1 %).
Below 100 % the chip shows its mix (`57%`). The dry sound is delayed by
the plugin's latency, so a blend never smears or combs, and the change
glides over one block without a click. At 100 % (the default) nothing
extra runs. Instruments and hardware inserts have no MIX. It is saved
with the project and each change is an undo step (a wheel run is one).
NIRUDAW 1.18 and older ignore it and play such an insert at 100 %.

**Role plates.** A bus shows what it is on its scribble strip, tinted
and with a small plate: FOLDER (as before), **RETURN** (a bus other
tracks send to, or named like one: VERB, DLY, FX, HALL ...), **GROUP** (a
bus tracks play through) and **VCA**. It is the same in DEFAULT, COMPACT
and CONSOLE. A return has a badge with how many tracks send to it.
Point at a return's strip in CONSOLE and the strips that send to it
light up; point at a send and the return it goes to lights up.

**RETURNS beside the master (CONSOLE).** The returns stand in their own
**RETURNS** section right of the master, so the reverbs and delays are
always at hand. Settings > TIME has **RETURNS: RIGHT** / **RETURNS: PLATE
ONLY**: plate only leaves them in track order with their plate. The
choice is kept with your NIRUDAW settings and synced with the library.

**ROUTING (`Ctrl+Alt+X` in Mix).** Every track's sends on one page: a
row per track, a column per return and bus (returns first) and per cue
mix (CUE 1 to 4). A click on an empty cell makes a send at -12 dB (a cue
at 0 dB); drag a cell up or down for its level (the wheel scrolls the page, `Shift` sideways); a
right click switches a send PRE or POST fader; a double-click removes it
(a cue: the track leaves the cue mix). `Alt` + click sends the track's
output to that bus (again: back to the master). A cell that would make a
loop cannot be used. Escape or `Ctrl+Alt+X` goes back to the channels.
Each change is one undo step.

**Picked tracks act together.** With several tracks picked (`Ctrl` +
click, `Shift` + click on their names), moving one's fader moves all of
them by as many dB (their balance stays), the pan moves them by as much,
and mute, solo and arm set them all; in every view, as one undo step.
Hold `Alt` on the control to move only that track. The track menu of a
picked track has **SEND n TRACKS TO >**: **NEW RETURN (NIRUVERB)** (a
new reverb return and a send at -12 dB from each, one undo step) or a
return there is (only the tracks not sending to it yet).

### Mix versions: A, B and C

The Mix header has three buttons, A, B and C, each a stored mix of the
same song. A version keeps every channel's fader, pan, trim, mute, solo,
phase and send levels, the effects' settings and bypass, and the
master's fader and effects; the clips and instruments are not in it.

- A click on an empty letter stores the mix as it is. A click on a
  stored one brings it back (HEAR MIX A), as one undo step; the letter
  of the version you hear is lit.
- A right click opens its menu: HEAR MIX A, STORE THE MIX AS A (REPLACE
  when one is stored), NAME... (such as LOUDER VOCALS), NOTE... (such as
  "more vocal, less guitar"), CLEAR and EXPORT ALL VERSIONS... The
  tooltip shows the name and the note.
- Export: ALL MIX VERSIONS (also EXPORT ALL MIX VERSIONS... in TOOLS >
  MIX and COMMANDS) renders every stored version to its own file named
  after it, with the same format and master settings. From the command
  line: `nirudaw export DIR --versions all` or `--versions A,C`.
- `nirudaw ctl store-mix A [NAME [NOTE]]` and `nirudaw ctl recall-mix A`
  do the same from a script.

The versions are kept in the project (the optional `mixing` field);
projects from before 1.17 load as before.

### Strip presets

A strip preset (1.8.0) is a ready channel for one job: an ordered chain
of NIRU effects with their settings, sends to a reverb or delay return,
the fader, the pan and, if chosen, the track's colour. It is the mix part
only: an amp (NIRURIG, NIRUNAM) is left alone, NIRURIG has its own
presets. Open the **STRIPS** panel with:

- **STRIP...** in the track menu (right click a track's header in Record,
  or a channel in Mix);
- **STRIP...** in the right click menu of an insert chip in Mix (every
  look);
- **NEW TRACK FROM STRIP...** in the right click menu of the empty room
  below the tracks;
- **SAVE STRIP AS...** in the track menu: the same panel with the name
  field ready (the track's name) to keep this channel as a strip of your
  own.

The panel works like the NIRURIG browser. FACTORY, USER and FAVOURITES
at the top; the categories (VOCALS, GUITARS, BASS, DRUMS, SYNTHS AND
PADS, RETURNS AND BUSSES) fold; typing searches names, descriptions and
plugins; the star beside a strip makes it a favourite. Under the list is
the chosen strip's description and its chain. `Up` and `Down` choose,
`Right` and `Left` open and fold a category, `Enter` (or LOAD, or a
second click) loads it, `Escape` closes.

- **REPLACE** (the default) takes out the track's effects first (its amp
  stays first); **ADD** puts the strip's effects after them. The choice
  is remembered.
- A send goes to the return of that name (VERB, DLY) or of that kind (a
  bus with NIRUVERB, NIRUSPACE or NIRUDELAY). A project without one gets
  the return made, the same as NEW REVERB RETURN and NEW DELAY RETURN
  (the next strip uses it).
- Loading is **one undo step**. The project keeps a copy of the strip,
  never a link: changing or deleting the preset later changes nothing.
- **A/B**: after a load, A/B (or `Ctrl+B`) goes back to the strip before
  and forth to the new one. While the song plays NIRUDAW measures both
  (a few seconds each) and plays B at A's loudness, so you judge the
  sound, not the level (the line beside it says the difference). KEEP
  (or closing the panel) keeps what you hear; on A that means the strip
  before. A change somewhere else ends the A/B.
- **SAVE AS** with a name keeps the channel (NIRU and other plugins with
  their settings, sends by their return's name, fader, pan, COLOUR when
  lit) as `~/.config/nirudaw/strips/NAME.json` under USER. DELETE removes
  a strip of your own.

The factory strips are built from the plugins' own presets:

| Strip | What it is for |
| --- | --- |
| VOCAL CLEAN | A clear lead vocal: low cut, presence, steady level, a little room and echo |
| VOCAL DARK | A dark, close vocal: warm mids, soft top, a long dark hall |
| VOCAL WHISPER | Whispers and spoken words: hiss tamed, lifted, close and dry |
| VOCAL SCREAM | Screams and growls: hard levelling, bite, short slap |
| VOCAL BUS | All the vocals as one: glue, air and a shared space |
| GUITAR DI | A clean or DI guitar: tight lows, a little sparkle |
| GUITAR WALL L, GUITAR WALL R | Double tracked rhythm: tight low cut, mids, opposite pans |
| GUITAR AMBIENT | Clean ambient guitar: soft top, a big send to the hall |
| GUITAR BUS | Every guitar as one wall: glue and a touch of tape |
| BASS DI | A DI bass: weight, even level, growl kept |
| BASS DRIVE | A driven bass: tape grit over a steady low end |
| KICK | A kick: thump, click, punch |
| SNARE | A snare: body, crack, gate |
| ROOM | Room mics: crushed and pumping, under the kit |
| DRUM BUS | The kit as one: bus glue and a parallel crush |
| PAD | Pads: low cut, gentle width, a long hall |
| DRONE | Drones: the low kept clean, slow tape movement |
| SYNTH LEAD | A synth lead: focus, level, a tempo delay |
| REVERB RETURN | A dark hall return (100% wet), low and high cut |
| DELAY RETURN | A tape delay return (100% wet) |
| MIX BUS | The mix bus: gentle glue, a little tape and air |

**Outboard strips** (1.9.0) start with NIRURACK, the rack of captured
analog units, in front of the suite's own effects. They use units from
the pack `nirurack-outboard` (synced to NIRUX machines, never in the
repo), each level calibrated, so a strip changes the colour and not the
loudness:

| Strip | Rack | What it is for |
| --- | --- | --- |
| VOCAL VINTAGE | Neve 1073 (line +10) into an LA-2A | The classic vocal colour, then presence and an even level, hall and echo |
| VOCAL TUBE | UA 610 into a Tube-Tech CL 1B | A warm, round valve vocal and a hall |
| GUITAR 610 | UA 610 pushed into a silver face 1176 | After NIRURIG: bite and body, mud tidied |
| BASS MOTOWN | Motown DI into an 1176 | Round, forward bass, an even level |
| BASS 4-710 | UA 4-710D, P bass voice | Weight and growl, the low end held |
| KICK FATSO | Fatso, kick setting | A gated kick, fat lows, a softened click |
| DRUM BUS FATSO | Fatso, bus focus | The drum bus, then a parallel crush |
| KEYS SHELFORD | Shelford, red silk | Keys and pads: an open top, fuller lows, a hall |
| DRONE IRON | EISEN iron tape, LOMO UP-27 mixed in | Drones and dark beds: weight and iron, darkened |
| LO-FI CASSETTE | Tascam 424 preamp into an Onkyo deck | Worn, dusty, narrow: textures and lo-fi parts |
| MIX BUS SSL | GSSL bus compressor's colour | A mix bus: SSL colour, then gentle bus glue |
| MIX BUS NEVE | Neve bus transformer and the 5059's silk | A mix bus: Neve iron and a kiss of tape |

On a machine without the pack an outboard strip still loads in full: its
NIRURACK passes the signal dry (and names the pack in its slots) while
the other effects work as usual, and it plays the units as soon as the
pack is synced in. The STRIPS panel says **NEEDS PACK
nirurack-outboard** in the strip's row and under the list instead of
its chain. A NAM capture keeps a compressor's tone, not its dynamics, so
those strips keep NIRUCOMP or NIRUSTRIP for the levelling.

Every factory strip is checked by a test that renders a test signal for
its job through it (a voice, a guitar, a bass, a kick, a snare, a drum
loop, a pad, a mix): none clips, none is silent, and the level stays
within about 3 dB of what goes in (the returns are quieter by design).
The outboard strips are checked with the real pack and without it, and
render the same bits every time.

### Strip kits

A strip kit (1.20) is a set of strips made to work together, put on
several tracks at once with the routing they need: the bus or folder
they play into and the shared returns. **STRIP KIT...** in the track menu
(right click a track's header in Record, or a channel in Mix) opens the
**STRIP KITS** panel for:

- the picked tracks (`Ctrl`+click or `Shift`+click their names first;
  a picked folder brings its tracks);
- else, opened on a folder, that folder and everything in it;
- else every track of the project (VCA faders and returns never).

The head of the panel says which (STRIP KIT FOR ALL TRACKS, FOR FOLDER
DRUMS, FOR 4 PICKED TRACKS).

GROUP, GENRE and USER at the top choose the list. Under the chosen kit's
description is the **confirm list**: every target track and the strip
its name gives it. NIRUDAW reads the names in English and Swedish (KICK,
KIK, BD, BASTRUMMA; SNR, VIRVEL; TOM, GOLVTOM; OH, HH, CYM; ROOM, RUM;
BAS, BASS DI, BASS AMP; GTR L, GITARR VÄNSTER, GUITAR R, HÖGER; LEAD,
SOLO; VOX, SÅNG, VOX 2, DBL, KÖR, SKRIK, GROWL; BERÄTTARE, NARRATOR;
PAD, DRONE, KEYS, SYNTH; RAMTRUMMA, SHAMAN DRUM; FLÖJT, NYCKELHARPA,
SKALLRA and more). Guitars without a side take L and R in turn, a second
plain vocal (VOX 2) gets the doubles' strip. A track nothing matches says
**untouched** and is left as it is. `PgUp` and `PgDn` choose a row,
`Left` and `Right` (or the row's arrows) give it another strip of the
kit or none. Busses and folders only get the kit's bus strips. The list
ends with the folders APPLY would make (+ NEW FOLDER DRUMS (5 tracks) >
DRUM BUS).

- **APPLY** (or `Enter`, or a second click on the kit) is **one undo
  step**. For each row: the strip, as a strip preset's REPLACE (the amp,
  NIRURIG or NIRUNAM, stays first). A bus part nothing matched gets a new
  folder with its tracks when at least two are there and none is in a
  folder yet (DRUMS, GUITARS, VOCALS, BASS); **FOLDERS** off makes none.
  Tracks in one folder of their own make that folder the bus. A track
  that plays straight to the master goes into its bus; one routed
  elsewhere on purpose keeps that. The kit's returns (DRUM ROOM, a
  genre's VERB and DLY) are made when the project has none of that name
  (a VERB or DLY it has, or another reverb or delay return, is used as it
  is, never changed).
- **A/B** (or `Ctrl+B`) after APPLY hears the whole kit against what was
  there, B at A's loudness once both were measured while playing, as the
  strips' A/B. KEEP (or closing the panel) keeps what you hear.
- **BALANCE** (kits with balance targets; all factory kits have them)
  listens to the kit's tracks while the song plays (about ten seconds of
  a loud part; stopping pauses it), then suggests fader moves toward the
  kit's balance: where the kick, the guitars, the vocal and the pads sit
  against each other in that genre. The moves add up to about nothing, so
  the whole stays as loud. Nothing moves until **ACCEPT** (one undo step,
  at most 9 dB a fader).
- **SAVE KIT** with a name keeps the target tracks as
  `~/.config/nirudaw/kits/NAME.json` under USER: each track's strip (as
  SAVE STRIP AS keeps it, colour included), its role by its name, the
  bus it plays into when that is one of them, and the returns it sends to.
  The file is whole on its own: the kit goes onto another song, the
  returns and folder are made there, and a track of the same name gets
  its part first. DELETE removes a kit of your own. A project copies a
  kit when it is applied and never links to the file. `nirudaw library`
  lists the kits folder, for NIRUVAULT to keep on every computer like the
  strip presets (a NIRUVAULT that knows the folder).

**Group kits:**

| Kit | Parts |
| --- | --- |
| DRUMS | KICK, SNARE, TOMS, OVERHEADS (also hats), ROOM, DRUM BUS; a shared DRUM ROOM return for the snare and toms |
| GUITAR PACK | GUITAR WALL L and R, GUITAR LEAD, GUITAR BUS |
| VOCALS | VOCAL CLEAN (lead), VOCAL DOUBLE, VOCAL SCREAM, VOCAL WHISPER (narration), VOCAL BUS |
| BASS | BASS DI, BASS DRIVE (the amp or drive side), BASS BUS |

**Genre band kits** carve the spectrum so the parts leave room for each
other. Every part's chain starts with a **KIT EQ** (NIRUEQ) before its
strip: the guitars cut the low end for the bass (from 90 Hz in DOOM to
140 Hz in BLACK METAL) and dip around 2.5 to 3 kHz, a presence pocket the
vocal fills with a small lift; the bass dips where the kick's sub sits
(55 to 60 Hz) and leaves the top to the guitars; the kick's click is lifted
where the genre needs it; pads and keys stay above 180 to 220 Hz and out
of the vocal's pocket; overheads and rooms leave the low end to the close
mics. Static EQ, the same every time; nothing is analysed.

| Kit | For | Returns |
| --- | --- | --- |
| DOOM | Slow and heavy: a guitar wall from 90 Hz, the bass owns the weight, a dark vocal | VERB Doom Riff Cavern, DLY Doom Riff Echo |
| BLACK METAL | Thin bright guitars wide, fizz tamed, a clicky kick | VERB Cathedral of Ash, DLY Dotted Eighth |
| DEATH/DOOM | Scooped guitars from 100 Hz, growls up front, the kick through | VERB Death Growl Chamber, DLY Death Vocal Throw |
| POST-BLACK | Wide shimmering walls, buried screams, pads | VERB Frozen Glacier, DLY Ambient Wash |
| DARK AMBIENT | Dark ambient and death industrial: drones own the low end, pads above, industrial hits, a whisper or a narrating voice in a pocket | VERB Endless Void, DLY Tape Loop Decay |
| PAGAN/RITUAL | Frame and shaman drums, rattles, natural instruments (flutes, lyres, fiddles, acoustic strings), chants and a narrating voice | VERB Stave Church, DLY Tape Echo Chants |
| AMBIENT | Open pads and guitars, soft keys, a voice in front | VERB Frozen Choir, DLY Ambient Wash |
| DUNGEON SYNTH | Dungeon synth (1.21): ORGAN, CHOIR, STRINGS, BRASS, LEAD (flutes, recorders, harpsichord), DRONE, DRUMS (war drums, timpani, gong) and ATMOS into DUNGEON BUS, a cassette (NIRUTAPE Lo-fi Cassette) and a slow glue | CRYPT The Abyss, CRYPT DLY BBD Murk |
| DUNGEON WINTER | The same parts colder and wider: more low cut, the air left on strings and choir, a four-track tape on WINTER BUS | FROST Frozen Glacier, FROST DLY Frozen Loop |

The metal kits have every part of a band: KICK, SNARE, TOMS, OVERHEADS,
ROOM, DRUM BUS, BASS DI, BASS DRIVE, GUITAR WALL L and R, GUITAR LEAD,
GUITAR BUS, a lead vocal (VOCAL DARK in DOOM, VOCAL CLEAN in the others),
VOCAL DOUBLE, VOCAL SCREAM, VOCAL BUS, PAD, DRONE and KEYS. A part may
take other roles too (in PAGAN/RITUAL the FRAME DRUM takes the toms and a
kick, NATURAL takes guitars and keys).

The DUNGEON SYNTH kits (1.21) are made for NIRUDDS on its own tracks
(multi-out) or one instrument per track, and for NIRUOMEN's DUNGEON mode.
Their parts also know **words of their own**, tried before the roles
(the kit file's `words`, optional): ORGAN, ORGEL, HARMONIUM; CHOIR, KÖR,
CHANT, VOICES, AAH; STRINGS, STRÅK, VIOLIN, CELLO, FIOL; BRASS, HORN,
TRUMPET, TROMBONE, TUBA, FANFARE, MÄSSING, LUR; FLUTE, FLÖJT, RECORDER,
LEAD, MELODY, HARPSICHORD, CEMBALO, HARP; BORDUN, PEDAL, DRONE; TIMPANI,
PAUKE, WAR DRUM, DRUM, TRUMMA, GONG, TAIKO, PERC; ATMOS, AMBIENCE, WIND,
VIND, STORM, FOG, DIMMA, RAIN, REGN, FIELD, CAVE, GROTTA, NOISE, FX; and
for the bus DUNGEON, DDS, NIRUDDS, SYNTH, ORCHESTRA, ORKESTER, KEYS. A PAD
gets the strings, a bass the drone, drum tracks the DRUMS part. Each part
sends to the kit's own big dark reverb (CRYPT or FROST, made when the
project has no bus of that name) and the choir, brass, lead and
atmosphere also to its murky delay. The NIRUSMARTEQ roles are keys
(organ), chant (choir), pad (strings), synth (brass, lead), drone, perc,
texture (atmosphere) and mix_bus (the bus), style DARK AMBIENT. The other
kits and the roles of track names are exactly as in 1.20.

**NIRUSMARTEQ** (1.20, see [NIRUSMARTEQ](#nirusmarteq-an-eq-that-listens-120)):
each part names the role and style a smart EQ starts from (`smarteq` in
the kit file: the role such as `kick`, `vocal`, `toms`, `perc`,
`narration`, `bass_bus`, and for genre kits the genre's style). APPLY
puts NIRUSMARTEQ first in each chain (after an amp, before the KIT EQ)
with that ROLE and STYLE. It stays NEUTRAL (every band off, it sounds
like nothing) until you press LEARN in it while the song plays; then it
proposes against that role and genre. DEATH/DOOM uses the DOOM /
DEATH-DOOM style (one curve for both). A saved kit whose strip already
has a NIRUSMARTEQ (what you learned on it included) keeps that one and
gets no second. **SMART EQ** in the panel's head
turns the slot off. A build without NIRUSMARTEQ plays the kit as
described.

Every factory kit is checked by a test that renders each part (its KIT
EQ and strip) on a test signal for its job and each bus on its parts
summed: none clips, none is silent, the level stays sane (within about 4
dB; gated drums and an overhead's low cut on a whole kit's signal by
design more), and a kit renders the same bits every time (with NIRUSTRIP
on console unit 1, as the audio gate plays it: a new NIRUSTRIP takes a
unit of its own, its analog tolerances, on purpose).

The kit file (`kits::Kit`): `name`, `category`, `description`, `style`,
`returns` (name, kind, effects, fader) and `parts`; a part is `role`,
`also` (more roles), `names` (track names it was saved from), `words`
(1.21, track-name words it takes first), `strip` (a
whole strip preset), `bus` (the role of the bus it plays into),
`smarteq` (`{"role": "kick", "style": "doom"}`, optional) and
`balance_db` (optional). Every field but the name, the parts and a part's
role and strip may be left out.

### NIRUSMARTEQ: an EQ that listens (1.20)

NIRUSMARTEQ is a NIRU effect like the others (FX panel, insert chips; it
counts as an EQ on the chips). Put it on a track, pick the track's
**ROLE** and **STYLE** (the genre) in its window, play the song and press
**LEARN**: after 15 seconds of signal it proposes a few bands (at most
six) with a reason each ("mud at 250 Hz", "ringing at 3.1 kHz"). It
listens to its input, so put it where the EQ belongs in the chain (after
NIRURIG, before the compressor).

- **AMOUNT** scales the proposal, each band has a switch in the list,
  **A/B** plays the input at the same loudness (**LEVEL MATCH**).
- Another ROLE or STYLE proposes again from what was heard, at once,
  until you change a band by hand, choose a preset or press **KEEP**.
- **KEEP** puts AMOUNT into the bands: a static EQ with the cost of
  NIRUEQ, to edit, save as a preset, or save as a NIRUEQ preset with **TO
  NIRUEQ**.
- **SAVE STYLE** keeps how this channel sounds now (what was learned,
  through the EQ as set) as an own style for its role, say "TFO"; pick it
  on other channels with OWN (click again for the next own style).

What was learned is saved with the project (the plugin's data), so the
curve view, the level match and new proposals work after reopening. The
learn thread sleeps unless LEARN listens; the audio thread only copies
the input into a ring while it does, so anticipative processing and
exports are unaffected.

Role and style ids for other code (STRIP KITS picks them per track):
roles `vocal`, `scream`, `chant`, `vocal_bus`, `guitar`, `guitar_lead`,
`guitar_bus`, `acoustic`, `bass`, `kick`, `snare`, `toms`, `overheads`,
`room`, `drum_bus`, `frame_drum`, `keys`, `synth`, `pad`, `drone`,
`texture`, `mix_bus`, `perc`, `narration`, `bass_bus` (the last three
from STRIP KITS, appended); styles `neutral`, `black_metal`, `doom`
(also `death_doom`), `post_black`, `dark_ambient`, `ambient`, `pagan`,
`own`. The parameters `role` and `style` take their index in these
lists; `nirusmarteq::api::role_style_params` gives the pair, and STRIP
KITS sets them with `nirusmarteq::api::role_index` and `style_index`.

Own styles live in `~/.config/nirux-audio/nirusmarteq/styles/`, and
NIRUVAULT 0.3.2 keeps them (and the strip kits and the reference songs)
the same on every computer.

### Master presets

**MASTER...** on the master channel (beside EXPORT, in every look of Mix,
the CONSOLE master section included; also MASTER PRESETS... in the right
click menu of the master's inserts) opens **MASTER PRESETS** (1.8.0):

- **Target**, one at a time: TRANSPARENT, STREAMING -14 LUFS, LOUD, DOOM
  LOUD, DARK AMBIENT HEADROOM, BLACK METAL, GOTH CLUB, CASSETTE RELEASE
  and VINYL PRE. A target is NIRUMASTER with that preset, last in the
  master's effects; choosing another replaces it, NO TARGET takes it out.
  Every target ends with NIRUMASTER's true peak limiter at -1 dBTP or
  lower.
- **Character**, any number, stacked before the target: HEAT (tube
  warmth), SMOOTH (soft tape rounding), GLUE (bus compression), SILK (a
  smooth, airy top), IRON (a transformer's weight and grit), TAPE 15 IPS,
  TAPE 7.5 IPS (more bump, softer top, more drift), CONSOLE (a desk's
  summing colour) and CASSETTE (a worn tape: hiss, wow, a dull top). Each
  is one plugin (NIRUMASTER, NIRUTAPE, NIRUEQ or NIRUSTRIP) on the master
  with an **AMOUNT** from 0 to 100% (it starts at 50%). Enter (or a click
  on its name) puts it on or takes it off.
- **Outboard characters** (1.9.0), NIRURACK playing one captured master
  unit from the pack `nirurack-outboard`: REAL TAPE (a Studer A807 tape
  machine, a stereo pair), NEVE BUSS (the Neve master bus processor's red
  silk), PULTEC AIR (a Pultec EQP-1 lifting 10 kHz), BIG SIX (an SSL Big
  Six and Fusion chain) and MANLEY (a Massive Passive, gentle weight).
  AMOUNT blends the unit in (the rack's MIX, 0 to 100%, the dry sound
  lined up with it) and pushes it a little harder (DRIVE up to 3 to 6 dB,
  taken back after the unit by its Auto gain, with a small output trim on
  the units that lose level when pushed), so the level stays within a dB
  or two and A/B still compares like for like. At 0% the master is
  untouched. They stack with the others like any character. Without the
  pack the rack passes the signal dry, and the panel says NEEDS PACK
  nirurack-outboard on the row and in the description.
- **AMOUNT** moves the character's settings together, from barely there
  to fully on. Set it on the panel's bar (click or drag it, the wheel,
  `Left` and `Right` in steps of 5%, `Shift` for 1%) or on the master
  in every look (CONSOLE's master INSERTS too, 1.10.0): a character's
  insert row says `HEAT 50%` and its knob turns
  AMOUNT (drag, the wheel, a double-click for 50%). One drag is one undo
  step. AMOUNT is saved with the project; projects made before 1.8.0 load
  with no master presets.
- **A/B** after a change works as for strips: the master before and after,
  level matched while the song plays.
- Removing a preset's plugin by hand takes the preset away too.

The HEAT character is not the master's HEAT knob: the knob is the desk
summed over every channel (see above), the character a tube stage on the
master bus. They can be used together.

### Hardware inserts: your own outboard in the chain

A **HARDWARE INSERT** puts a real unit (a compressor, an EQ, a pedal, a
tape machine) in a chain like any other insert: the sound goes out on
interface outputs, through the unit, and back in on inputs, lined up with
the rest of the mix. Add it from the plugin picker (Shift+F, or + on an
insert row), on a track, a bus or the master. It needs a JACK (PipeWire)
device with free outputs beyond OUT 1/2 (the main outputs).

Click its chip (or OPEN in its menu) for its panel:

- **OUT** and **IN**: the output and input channels (- and +), **MONO**
  or **STEREO** (a pair: OUT 3/4, IN 3/4). A mono insert sends the sum of
  left and right and returns the input to both sides. Outputs used by a
  CUE mix or the monitor section are refused with the reason.
- **SEND** (-60 to +12 dB) and **RETURN** (-60 to +24 dB): the level out
  to the unit and back from it.
- **MIX**: dry and wet (5 % steps). The dry sound is delayed by the round
  trip, so a parallel blend never combs.
- **PHASE**: flips the return (for units that invert).
- **NAME**: what the chip shows ("1176", "TAPE"); empty: "HW 3/4".
- **PING (P)**: plays eight clicks out and finds the round trip to the
  sample. Every click must agree, or nothing is stored and it says why
  (nothing came back, unclear, the clicks disagree, the input clipped).
  The latency is kept with the insert in the project and reported to the
  delay compensation, so every other track waits for it. Without a PING
  the device's own round trip is used. After a change of device, rate or
  buffer the chip turns amber and the panel says PING AGAIN.
- **SENT** and **BACK** meters, and a line with what the insert does now.
- **REARM**, **PRINT** and **CAPTURE** (below).

The chip's mark: green (on, pinged here), amber (not pinged here), red
(off or muted). The hint line says why when the mouse is over it.

**When the device lacks the channels** (another computer, a laptop), the
insert stays in the project but is off: the dry sound plays undelayed,
nothing is sent, and the chip and panel say "OFF: this device has no OUT
5". Plug the interface in again and it plays, with its PING.

**The safety**: if the return stays above +6 dBFS, keeps rising on its
own (feedback: a cable from the unit's output back to its input, or a
monitor loop), or the input clips for 50 ms, the insert mutes, nothing is
sent, and it says why. Fix the cause and REARM (the panel or the chip's
menu).

**Latency while playing**: a PING, a new route or a bypass changes the
delay compensation while the song plays. The change is applied at a block
boundary with a short crossfade (about 10 ms), so there is no click and
the tracks stay lined up. During a recording the change waits until it
stops. Offline renders are unchanged.

**PRINT TO A NEW TRACK** (the chip's menu, or PRINT in the panel): the
track plays through the unit in real time and is recorded to a new audio
track under it (as RENDER IN PLACE), then the insert is bypassed, in one
undo step. A progress bar shows; Escape or Stop cancels.

**Real-time renders**: export (mix, region, stems, album), RENDER,
FREEZE and PRINT of anything with a hardware insert on run in real time
through the unit, as long as the song plays. The export panel says so
("REAL TIME: 1176 on ...") and Escape cancels. Bypass the insert for a
fast offline export (the dry sound). The device must run at the
project's rate.

**CAPTURE: your unit as a NAM model** (in the panel): plays the NAM
training signal through the unit and records what comes back, lined up by
the PING (the click train plays first and must agree with it). The device
must run at 48 kHz and the insert must be pinged there. Levels are
checked: the return must not clip and must reach -30 dBFS. The files go to
`~/Music/NIRUDAW/captures/<name>/`: `input.wav` and `output.wav` (48 kHz
mono 24-bit, the same length, frame for frame) and `capture.json` (the
settings, the latency, the levels). The signal is the NAM project's
standard `input.wav` when it is in `~/.local/share/nirudaw/nam/` (fetch it
with `crates/nirudaw/tools/nam-input.sh`; NIRUDAW does not ship it), else
NIRUDAW's own signal (tones, sweeps and noise at stepped levels, about 3
minutes). Train the model on the computer with
`crates/nirudaw/tools/nam-train.sh <capture folder>`: it makes a Python
venv with the open source NAM trainer and writes
`~/.local/share/nirux-audio/rack/user/<name>/<name>.nam`, where NIRURACK
and NIRUNAM find user models. TONE3000 has no training API, so this is
done locally (on the CPU; a GPU is used when there is one).

## Export

`Ctrl+E` opens Export: one panel for every export (1.19). It opens on
what is selected: a time selection exports it (SELECTION); selected
clips export their time, and two or more clips of one track export each
clip on its own (EACH CLIP); a project with songs exports its songs
(SONGS); else the whole project with TAIL AUTO. EXPORT TRACK... in the
track menu opens it on PICKED TRACKS with that track (WITH FX), EXPORT
CLIP... in the clip menu on EACH CLIP with the selected clips, and
RELEASE INFO... in the song menu on its RELEASE INFO tab. A master
preset of a genre (below) on the master channel sets that genre's level
when none is chosen.

The panel has three tabs: **EXPORT**, **RELEASE INFO** and **QUEUE**.
On EXPORT, above the EXPORT button, one plain sentence says what it
will write: the files, the range, the source, the format (or the
deliverable), the level, the tail and the length in all ("2 files: all
2 songs, the mix through the master, WAV 24 at 48 kHz, DOOM level -10.5
LUFS, tail auto, 8:12 in all."). When something is missing the
sentence says what instead. Keys **1** to **7** choose the RANGE
(PROJECT, SELECTION, LOOP, SONGS, PARTS, MARKERS, SIDES) while no text
field is being typed in. From the top:

- **RANGE (1.11.0)**: what the export covers, in one place.
  - **PROJECT**: from the start to the end of the last clip, plus the
    tail.
  - **SELECTION**: the time selection (Ctrl+drag over audio in Record),
    or, without one, the selected clips from the first one's start to
    the last one's end.
  - **LOOP**: the loop range (whether the loop is on or not).
  - **SONGS**: songs of the SONGS row, one file each, named
    `01 Song.wav`, `02 Next Song.wav` and so on, in a folder
    `<Project>-album-<date>` (this is EXPORT ALBUM). Every song is lit at
    first; a click on a song picks that one alone, more clicks add or
    leave out songs, ALL takes them all again. A file keeps its song's
    number, so `03 Song.wav` stays 3 when only it is exported. Each file
    is its song with its own ring-out: the next song's clips are left
    out of the render, so its tail never carries the next song. **GAP**
    (next to TAIL) adds 2 or 4 s of silence after each song but the
    last. MP3s are tagged with the song as the title, the project as the
    album, the track number ("2/9") and the artist.
  - **PARTS**: parts of the parts lane, picked the same way, one file
    each (`01 Intro.wav`, `02 Verse.wav`) in `<Project>-parts-<date>`.
  - **MARKERS (1.19)**: a file from each marker to the next (the last
    to the end of the project), named after the marker, in
    `<Project>-markers-<date>`. Spans under a beat are left out.
  - **SIDES (1.19)**: the songs (the picked ones, or all) in order on the
    sides of a record or a tape, one file per side (`Side A.wav`) and a
    `sides.txt` listing. Choose the medium on the row under RANGE:
    **12" 33** (comfortable up to 18 minutes a side, at most about 22),
    **12" 45** and **10" 33** (12, at most 15), **7" 45** (5, at most
    6), **C46** (23 a side), **C60** (30) and **C90** (45). The songs go
    on the fewest sides with the longest side as short as possible (at
    least two); the line under RANGE shows the sides and warns when a
    side runs past the comfortable length (a record is then cut quieter
    with less bass), past what the medium holds, when a record gets an
    odd number of sides, or when a tape needs more than two.
  - The line under the buttons says what the range is in time.
- **TAIL (1.11.0)**: **AUTO** renders on after the end until the mix has
  stayed under -90 dBFS for a second (at most 30 s) and ends the file at
  its last sample above -90 dBFS; **OFF** cuts at the end of the range;
  **FIXED** renders exactly 5 s after it (click again for 10, 20 and 2
  s). A range in the middle of a song (SELECTION, LOOP, PARTS) rings out
  without what comes after it: clips that start at its end are left out,
  MIDI clips that play on over the end stop there (their notes end and
  ring out through the instrument's release), and audio clips over the
  end fade out over 10 ms after it, so the cut never clicks. Inside the
  range nothing changes.
- **SOURCE (1.19)**: what is heard in the files.
  - **MIX**: the mix through the master.
  - **PICKED TRACKS**: the tracks picked with Ctrl+click on their names
    (or the track of EXPORT TRACK...) as one submix in one file named
    `<Project> - A + B`. **THROUGH MASTER** (the default) plays them
    through the master chain, **WITH FX** with their effects and no
    master, **DRY** without effects.
  - **STEMS**: one file per track and per bus, each with its own reverb
    and echo tails, before the master; **THROUGH MASTER** runs each stem
    through the master chain instead. A button per track (every one lit
    at first) leaves a track out; ALL takes them all again. Stems follow
    the RANGE: with SONGS or PARTS each song or part gets a folder of
    its own inside the stems folder.
  - **BUS STEMS**: the same for the busses and returns only.
  - **EACH CLIP**: every selected clip as a file of its own
    (`<Project> - TRACK - CLIP.wav`), WITH FX (its track's effects, the
    default), DRY or THROUGH MASTER.
- **ALL MIX VERSIONS (1.17)**: with MIX and stored mix versions, THIS
  MIX or one file per version.
- **MIDI**: Export > MIDI FILE (.MID) writes the project's MIDI as a
  standard MIDI file (format 1): a file track per instrument track with
  MIDI clips (the clips as they play, repeats and comps included, muted
  clips left out), the tempo map (ramps as steps every 16th) and the
  meters. EXPORT AS MIDI FILE in the clip menu writes the chosen MIDI
  clips, from the first one's start, with the tempo and meter there. The
  files are `<Project>.mid` and `<Project> - <clip>.mid` in `export/`.
- **FORMAT**: **WAV 24**, **WAV 32F** (32-bit float) or **FLAC 24** for
  masters, **WAV 16** and **FLAC 16** (1.11.0) for CD and streaming, or
  MP3 for listening and sharing: **MP3 320** (320 kbps constant bit rate,
  the default MP3) or **MP3 V0** (the best variable bit rate). The MP3
  tag carries the project name as the title (stems: "PROJECT: STEM") and
  the **ARTIST** typed under the MP3 buttons (remembered in
  `settings.json`).
  - 16-bit files are dithered: **DITHER TPDF** (triangular, one step each
    way: the noise is -101 dBFS and never follows the music, so quiet
    fades keep no grit) or **DITHER SHAPED** (the same, noise shaped
    F-weighted: 12 to 25 dB less noise where the ear hears best, more
    above 14 kHz). Digital silence stays silence. 24-bit files keep
    their fine TPDF dither as before.
  - **RATE** converts the files to **44.1 K** or **48 K** with
    NIRUMASTERLAB's resampler (flat to 20 kHz, nothing folds back: more
    than 120 dB down). Click it to step PROJECT, 44.1 K, 48 K.
- **Speed (1.5.0)**: exports use the engine's worker threads for the
  tracks (one per core but one, at most seven), and the file is the same
  bit for bit as from one thread. `NIRUDAW_EXPORT_THREADS=0` (or DSP
  threads set to 0 in Settings) exports on one thread. A project with a
  plugin that loads or builds its sound on a thread of its own (NIRUSPACE,
  NIRUSAMPLE, NIRUDRUMS, NIRUKEYS, NIRUBEAT, NIRUNAM and others) is
  exported on one thread, as before 1.5.0, so the file never depends on
  the threads; the export message then ends with "one thread: NIRUSPACE
  loads in the background" (or the plugin it found).
- **LEVEL (1.19)**: **AS MIXED**, a genre level, or **OTHER** (click
  for -23, -16 and -9 LUFS). The genre levels are integrated loudness
  for the digital release at -1 dBTP, loud enough next to other releases
  of the kind while keeping room to breathe: **AMBIENT -14** (dark
  ambient and ambient, the dynamics kept), **PAGAN -13** (pagan, folk
  and acoustic with shaman drums), **INDUSTRIAL -11** (death
  industrial), **DOOM -10.5** (doom and death/doom, the low end held
  still) and **BLACK -10** (black metal and post-black). A genre turns
  LEVEL SONGS on. Without LEVEL SONGS one gain per file brings it to the
  target, but never above the **CEILING** (-1 dBTP; click for -0.3 and
  -2.0): then the file stays under the target and the message says so.
  Every song or part is treated on its own. The genres have master
  presets of the same names (DARK AMBIENT -14, PAGAN ACOUSTIC -13, DEATH
  INDUSTRIAL -11, DOOM DEATH-DOOM -10.5, BLACK METAL -10) in the master
  strip's presets: NIRUMASTER set for the genre; the export's level
  lands the exact loudness.
- **LEVEL SONGS (1.11.0)**: every file reaches the target: a gain, and
  where the peaks would go over the ceiling, a final true-peak limiter
  (NIRUMASTERLAB's, program dependent release) holds them, the gain
  corrected until the loudness is within a few hundredths of a LU. With
  AS MIXED the songs meet at their average loudness (so an album keeps
  its overall level and its songs sit together). Nothing else is done
  to the sound: no fades, and every tail rings out as rendered. Stems
  are never limited (they would no longer add up).
- **ONE FILE + CUE (1.19)**: with SONGS, the album is also written as
  one continuous file (the chosen format, the songs with their gaps)
  with a CUE sheet next to it (TITLE and PERFORMER as CD-TEXT, the
  ISRCs, the pregaps as INDEX 00, the UPC/EAN as CATALOG).
- **DELIVERABLES (QUICK MASTER, 1.11.0, 1.19)**: one click writes a
  folder `<Project>-<deliverable>-<date>` with the RANGE (one file for
  PROJECT, SELECTION or LOOP, named after the project; a file per song
  or part), at the level chosen above:
  - **BANDCAMP**: WAV 24 (FLAC 24 when a FLAC format is chosen) at the
    project's rate in `WAV/` (or `FLAC/`), and MP3 320 in `MP3/`, tagged
    with the release info and the cover.
  - **STREAMING**: WAV 16-bit 44.1 kHz, dithered, -1 dBTP, at the level
    chosen (-14 LUFS with AS MIXED). The same master goes to every
    service; the RELEASE CHECK says how loud each plays it: Spotify,
    YouTube, Tidal and Amazon at -14 LUFS, Deezer at -15, Apple Music at
    -16, SoundCloud as it is (a master louder than a service is turned
    down, a quieter one is left or turned up only as far as its peaks
    allow).
  - **MP3 320**: 320 kbps constant bit rate MP3s with the tags and the
    cover, -1 dBTP.
  - **CD**: WAV 16-bit 44.1 kHz, dithered, the true peak at most -0.3
    dBTP, with the album's gaps (GAP, 2 s when none is set, or each
    song's PREGAP). With songs the CD folder also has the album as one
    WAV (every track starting on a CD sector), its CUE sheet with
    CD-TEXT and the ISRCs, and a `DDP/` image for the pressing plant
    (DDPID, DDPMS, PQDESCR with the pregaps and ISRCs, CD-TEXT, the
    image). The Red Book checks (track count and lengths, total length,
    ISRC and UPC shape) show as warnings.
  - **VINYL**: WAV 24 at the project's rate, 1.75 LU under the level
    (a cutting engineer wants room), the side signal below 150 Hz
    removed so the bass is mono, sibilance above 5 kHz tamed, and with
    SONGS one file per side with its length warnings (the medium of
    SIDES, 12" 33 by default).
  - **TAPE**: WAV 24, 2.5 LU under the level, a gentle top (2 dB less
    above 10 kHz), sides A and B, and a mono check (a warning when the
    mix loses level summed to mono).
  - **ALL**: every deliverable in one go, a folder each (BANDCAMP,
    STREAMING, MP3 320, CD, VINYL, TAPE) inside `<Project>-all-<date>`.
  MP3s carry the tags as above. Without LAME, BANDCAMP and MP3 320 are
  greyed like the MP3 buttons, and ALL leaves them out.
- **EXPORT** writes the files; **ADD TO QUEUE (1.19)** keeps the
  export as a recipe in the QUEUE tab; **CHECK** renders and measures
  them first without writing anything (a long album takes as long as its
  export). **ANALYSE LOUDNESS** (bottom row) measures the mix over
  PROJECT, SELECTION or LOOP: integrated loudness (LUFS-I), short-term
  and momentary maximum, LRA and true peak, in the status line.
- **RELEASE CHECK (1.11.0)**: under the buttons, a line per file with
  its integrated loudness (LUFS), true peak (dBTP), loudness range (LRA,
  LU) and PLR (true peak minus loudness, dB), after CHECK or after every
  export (of the mix, songs, parts and bundles). Plain warnings in the
  accent colour: samples that clip at 0 dBFS, a true peak over -1 dBTP
  ("it can distort as MP3 or on streaming"), louder than streaming plays
  (-14 LUFS, and how much it is turned down), a limiter taking more than
  6 dB, little room for peaks (PLR under 7 dB), almost silent files, and
  songs further apart than 3 LU. The status line counts the warnings.
  Since 1.19 it also says the **dynamics left** (the lowest PLR and LRA,
  "open", "good", "dense" or "flat") and warns when a master is too
  flat for its genre (quiet genres want a PLR of 10 dB and an LRA of 4
  LU, the metal levels 7 dB and 2.5 LU), and, for STREAMING and ALL, how
  loud each streaming service plays it.
- **RELEASE INFO (1.19)**: the album's ARTIST, ALBUM, YEAR, GENRE,
  UPC/EAN, COVER (a JPEG or PNG path, relative to the project folder; a
  `cover.jpg` or `cover.png` there is used when it is empty) and
  COMMENT, and for each song its TITLE (the song's name when empty),
  ISRC and PREGAP (click: the export's GAP, 0, 1, 2, 3 or 5 s before
  the song). Kept in the project as it is typed (one undo step per
  change); Enter and Tab go to the next field. Invalid ISRCs and UPCs
  are named in the accent colour and left out of the files. Written
  into every export of the mix: WAV as BWF (bext, LIST/INFO, axml with
  the ISRC), FLAC as Vorbis comments (TITLE, ARTIST, ALBUM, ALBUMARTIST,
  TRACKNUMBER, TRACKTOTAL, DATE, GENRE, ISRC, BARCODE, COMMENT) with the
  cover as a PICTURE, MP3 as ID3v2.3 (TIT2, TPE1, TALB, TRCK, TYER,
  TCON, TSRC, TXXX BARCODE, COMM) with the cover as APIC. Renders,
  freezes and files without any release info stay plain.
- **QUEUE (1.19)**: the recipes kept with the project, each with its
  sentence; **RUN** one or **RUN ALL** in order (one progress bar, the
  RELEASE CHECK of all of them), **REMOVE**, and **ADD ALL
  DELIVERABLES** (the built-in recipe: ALL of the songs, or of the
  project, at the level chosen).
- **Clip loudness (1.19)**: next to NORMALIZE (the peak to -1 dBFS) the
  clip menu has **LOUDNESS >**: **NORMALIZE TO** -14, -18 or -23 LUFS
  integrated, or **MATCH SELECTED** (every selected clip as loud as the
  one clicked), set as clip gain in one undo step; the status line says
  when a clip then peaks over 0 dBFS. **ANALYSE LOUDNESS** in the clip
  menu's LOUDNESS submenu measures the clips as they play (take, gain and fades), in the
  track menu's RENDER submenu the track with its effects over the
  project, and in the Export panel the mix over the RANGE.
- **NEED MORE? NIRUMASTERLAB** (bottom row, after an export, when
  NIRUMASTERLAB is installed) opens NIRUMASTERLAB with the exported files
  (the lossless ones of a bundle) for a full master.
- **Real time (1.9.0)**: with a hardware insert on, the export plays
  through the unit in real time (see Hardware inserts) and the panel says
  so above EXPORT. Escape cancels.

Files go to the project's `export/` folder. MP3 uses the system's LAME
library (`libmp3lame.so.0`, LGPL), loaded when it is needed: NIRUDAW does
not link or ship an encoder. NIRUX installs it on every distribution
(Debian `libmp3lame0`, Arch and Void `lame`); without it the MP3 buttons
are greyed with a hint.

**MIDI files in**: drop a `.mid` file (from NIRUFM or any file manager)
on an instrument track in Record and its first track with notes lands
there as a clip, where you dropped it; the file's other tracks become new
instrument tracks under it (NIRUDRUMS for a drum track on channel 10,
NIRUSYNTH for the rest), named after the file's tracks. Dropped on an
audio track or on empty space, every track of the file becomes a new
instrument track. Format 0 files (one track, many channels) are split by
channel. On a project with no clips yet the file's tempo map and meters
are taken too. One undo step.

**REAPER**: Export > REAPER PROJECT (.RPP) writes `<name>.RPP` into the project folder:
tracks, busses and sends, volume, pan, mute and solo, the audio and MIDI
items, tempo and meter, markers, the parts as regions, the songs as
regions ("SONG Night Drive"), and each plugin as
the same NIRUX AUDIO CLAP plugin. Automation and the master limiter are
not carried over; REAPER may open a plugin with its default settings.

## Live

The Live view plays the project's **parts** (made in the Record view's
parts lane: double-click it). Without parts it shows the song's name and
says so. A part with HOLD repeats until you go on; the change then
happens at the next bar line, at the part's end, or at once with a short
crossfade, as the part says.

| Key | What |
| --- | --- |
| `Space` | play, stop |
| `Right`, `PgDn` | next part |
| `Left`, `PgUp` | previous part |
| `1` to `9` | that part (with songs in the project: of the song playing) |
| `Enter` | go now |
| `H` | hold on or off |
| `R` | Live recording on or off |
| `Shift+Right`, `Shift+PgDn` | next song of the setlist (no setlist: the project's next song) |
| `Shift+Left`, `Shift+PgUp` | previous song |
| `Alt+1` to `Alt+9` | song 1 to 9 of this project (instant) |
| `S` | the setlist |
| `V` | the big stage view |
| `G` | a good-moment marker |
| `T` | the lyrics teleprompter on or off |
| `Ctrl+Escape` | panic: every note off (also FCB1010 pedal 9, or a learned button) |
| `F3` | the Mix view, as everywhere |

**Live recording** is off until you turn it on with the red button (or
`R`). Then every track and the master record into `live/<date and time>/`,
after the faders, so you keep the whole show and each part of it; a
track through an amp also keeps its dry input (`NN-NAME-DI.wav`, see
"The DI is always kept"). If the
disk cannot keep up, the message when it stops says how much was lost, in
red; it is never kept quiet.

### Setlist

A setlist is the show's songs in order: projects, each with its own
tracks, parts and plugins. `S` in Live opens it: ADD THIS PROJECT, or
click a project in the list under it; UP, DN and `Alt+Up`/`Alt+Down`
move a song, X or `Delete` takes it out, GO, `Enter` or a double click
opens it. It is kept in `~/.config/nirudaw/setlist.json`.

While the Live view is open, NIRUDAW makes the **next song ready** in the
background: it reads the project, makes all its plugins (instruments read
their samples) and maps its audio files, without touching the song that
plays. The setlist shows READY when it is done (LOADING before). Going on
to it (`Shift+Right`, FCB1010 pedal 19, MPK bank B pad 2) then takes a few
milliseconds: the sound fades out over 30 ms, the songs are swapped, and
the new song waits at its start for you to play it. Going back
(`Shift+Left`, pedal 18, MPK bank B pad 1) reads the song then, which
takes as long as opening it. A running Live recording ends with the song
and goes on in a new take of the next one.

At the top of the stage a band shows the song, its number and the next
song (a click on the next song goes there, a click on the rest opens the
setlist).

**Songs inside a project.** A project with songs in its SONGS row shows
the song under the play position in the band (SONG 2 OF 5) and the next
one. `Shift+Right`/`Shift+Left` and `Alt+1` to `Alt+9` jump between them
at once: it is the same project, so nothing loads (while playing, the
sound dips for 30 ms around the jump so it does not click). The part
tiles show the parts of the song playing, numbered from 1 for the keys. In the setlist, ADD ITS
SONGS puts each song of the open project in as its own entry ("SONG ·
PROJECT"): going to an entry in the project that is open jumps there at
once, and an entry in another project opens that project (made ready like
any song) and starts at the song. The songs are kept by name in
`setlist.json` (`picks`), so an older NIRUDAW reads the file as whole
projects.

### Show mode

`Ctrl+Shift+L` (everywhere) turns show mode on or off. SHOW lights in the
status line and on the stage. In show mode nothing a stray key or pedal
could ruin a show with happens: deleting tracks, clips or plugins, new
tracks, moving or splitting clips, tempo changes, undo and redo (also the
FCB1010's undo pedal), opening or making another project, save as,
importing, rendering, and changes to the setlist. The window says so in
red. Playing, parts, hold, mute, faders, presets, markers, saving and
songs of the setlist all still work.

**CPU headroom.** The engine reports the heaviest audio block, not only
the average, so the warning comes early: from 70 % a large amber band on
the stage (and CPU in the status line in every view), from 85 % red
("DROPOUTS NEAR"). It holds for four seconds so a single spike is seen.

**CPU and xruns.** Hover the CPU lamp at the top right: a popover shows
the DSP load and the heaviest block, whether the tracks run on one
core or on worker threads (and what one thread would need), the
engine's and the UI's own CPU (% of one core), the three heaviest tracks,
the **five heaviest plugins** (1.19: each with its track, its share of the
audio block, its latency as PDC in frames and whether its track renders
AHEAD or runs LIVE; a plugin over 25 % is amber, and when one live plugin
alone is that heavy the popover suggests FREEZE on its track) and the
xruns with the time
of the last one and its likely cause (DSP overload with the heaviest
track, blocks too short, Bluetooth, or the system or device being late
while the DSP had room). A click pins it with RESET XRUNS (count from
zero again) and AUDIO SETTINGS; Escape or a click elsewhere closes it.

**RAISE BUFFER.** When the device or the system was late (not the DSP),
or the blocks were short with the DSP in time, the pinned popover offers
**RAISE BUFFER TO 512 FOR THIS DEVICE** (the next size up: 128, 256, 512,
1024). It raises the PLAY buffer (below) and the xruns count from zero.

**PLAY and RECORD buffer (1.16.1).** Each device keeps two sizes, by its
name (a USB dock that needs 512 gets 512 even when its ALSA card number
changes): PLAY BUFFER (Settings > Audio; listening and mixing) and RECORD
(AUTO, 64, 128, 256, 512). RECORD runs while a track is armed or a take
records, PLAY otherwise. AUTO is studio mode's record size (`[studio]
pipewire_quantum` in NIRUWM), else the PLAY buffer. The size changes only
while the transport stands still: arming during playback switches at the
stop ("The buffer changes to 128 when you stop"), and a take keeps one
size from its first block. A typical setup: RECORD AUTO with
`pipewire_quantum = 128` on the computer that records, PLAY 256 for
plugin-heavy mixes.

The size you choose is the size that runs. Under PipeWire's JACK
NIRUDAW changes its own quantum while it plays (no reopen). While
NIRUWM's studio mode forces PipeWire's buffer (`clock.force-quantum`,
which wins over every program) NIRUDAW asks studio mode for it instead
(`niructl studio buffer 256 --by nirudaw`, and `record --recording` while
armed), so the two never fight, and at quit studio mode gets its own size
back. When another program records through studio mode it holds the
buffer ("whoever records wins") and the popover says so; a by-hand
`niructl studio buffer` always wins. The CPU popover's BUFFER section
shows what runs ("Buffer 256 (5.3 ms), play size, set through studio
mode · PLAY 256 · RECORD AUTO (128, studio mode)") and why it differs when
it does; the top bar's device line shows the running size. With ALSA
(no PipeWire) the device keeps the size it opened with: a new PLAY
buffer opens it again, and RECORD needs JACK.

**One core or more.** A project that one core handles easily runs on one
core on purpose: handing work to other cores costs wake-ups and waiting,
so below about 65 % of the block one core is quicker and safer from
dropouts. The popover says how many worker threads wait (on a 12 core
machine, 7) and that they join above 65 %; they leave again under 40 %.
At 30 % the DSP load means 70 % of the block is still free. From 1.16.1 small blocks bring the workers in earlier: at 128 frames
from 28 % of the block (22 % at 64, 45 % at 256), and a single block
over 60 % on one core brings them in for 10 seconds. Under PipeWire a
USB interface needs the graph done in about 75 % of a 128-frame block,
so one core's slowest blocks were already too late there.

**The big stage view** (`V` in Live) leaves out the tiles and buttons and
shows only what you read from a distance: the part in huge letters, bar
and beat, the next part, the tempo and the clock, and RECORDING or the
coming change under them. `V` again brings the parts back; the keys and
pedals work the same in both.

### Good moments

While rehearsing, `G` in Live (or `Ctrl+M` in any view, the FCB1010's
marker pedal 7 and the nanoKONTROL2's MARKER SET in Live, MPK bank B pad 3)
drops a marker named GOOD 1, GOOD 2... at the play position, in moss
green, as one undo step. While Live records, the same moment is written
to the take's `markers.txt` (seconds into the files, as labels Audacity
and REAPER can import), because in Live the song position jumps between
parts. MARKERS (`Ctrl+Alt+M`) lists them with the other markers, parts
and songs: a click jumps there, X or `Delete` takes one away.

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

### Part morphing

A part can glide into its own mix. Right click a part in the parts lane:

* **SNAP: KEEP THE MIXER FOR THIS PART** keeps every track's fader, pan
  and send levels and the knobs of its plugins (the continuous ones, not
  switches or choices) as they are now. A white dot on the part shows it
  has a snapshot. FORGET THE SNAPSHOT takes it away.
* **MORPH IN** (at once, 1, 2, 4, 8 or 16 bars): when the part starts
  while playing, the mix glides from where it is to the part's snapshot
  over that many bars. A dark wedge at the start of the part shows the
  glide. Stopped, or when you locate, the part's values hold at once.

In Live, a part tile shows its glide (MORPH 2 BARS) and a dot for a
snapshot; a right click on a tile steps its glide through at once, 1, 2,
4, 8 and 16 bars. Morphing works in the Record view and in Live, also
when a Live part change jumps. A part without a snapshot leaves the faders where they stand.
Automation wins over a snapshot: a fader or knob with an automation lane
follows its lane. While a part's snapshot holds, moving a fader does not
change what plays until you take a new snapshot (or forget it).

### MIDI clock in

NIRUDAW can follow an external MIDI clock, such as the AKAI MPC One or a
drum machine (Settings, MIDI, "MIDI clock in"): FOLLOW, and FROM a port
(or any hardware input).

* Start, stop and continue on the leader start, stop and continue
  NIRUDAW; a song position from the leader moves the play position.
* The tempo follows the leader: the clock's tempo is measured over the
  last ticks (so a jittery clock still reads steady) and, once it has
  held for a moment, the project tempo is set to it (rounded to 0.1 BPM).
* The status line shows **FOLLOWING 98.0** while the leader plays,
  **CLOCK 98.0** when it sends clock but is stopped, and **NO CLOCK**
  when nothing comes.

Turn MIDI clock out off on the same port so the two do not loop.

## Controllers

They work without setting anything up:

- **AKAI MPK mini 3**: keys and pads play the armed instrument track, or
  the selected one; the knobs K1 to K8 move the instrument's main controls
  (written as automation while AutoWrite is on); the joystick bends and
  moves the mod wheel. With "MPK pads choose parts" (Settings, Controllers)
  pads 1 to 8 choose the parts in Live, and on bank B pads 1 to 3 are the
  previous song, the next song and a good moment.
- **KORG nanoKONTROL2** (factory scene, or through NIRUNANOK2): the faders
  are the volumes of the first eight tracks, the knobs their pans, S, M and
  R solo, mute and arm; the transport buttons play, stop, record (as `E`),
  rewind, forward and loop; TRACK selects tracks; the marker buttons set a
  marker and step through the parts. The strips follow the selected track
  in banks of eight: select track 9 and the faders are tracks 9 to 16.
  With NIRUNANOK2 running (NIRUX), NIRUDAW listens to its port
  "NIRUX nanoKONTROL2" only, and NIRUNANOK2 0.2 hands the box to NIRUDAW
  while NIRUDAW has the focus, just as it does for REAPER; the rest of the
  time the box is the desktop's.
- **Behringer FCB1010** (stock firmware, Program Change on channel 1). In
  Record, Edit and Mix the pedals are those of reaper-suite's FCB layout,
  so the same board records in REAPER and in NIRUDAW:

| Pedal (PC) | What | | Pedal (PC) | What |
| --- | --- | --- | --- | --- |
| 0 | record, or again (`E`) | | 10 | previous track |
| 1 | stop, keep the take (`Alt+E`) | | 11 | next track |
| 2 | keep and record again (`Shift+E`) | | 12 | arm the selected track |
| 3 | play / stop | | 13 | input monitoring of the selected track |
| 4 | undo | | 14 | mute the selected track |
| 5 | click | | 15 | solo the selected track |
| 6 | count-in | | 16 | previous take |
| 7 | rewind | | 17 | next take |
| 8 | loop | | 18 | (learn) |
| 9 | marker | | 19 | panic |

  In Live the pedals play the show:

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
| 8 | loop | | 18 | previous song |
| 9 | panic | | 19 | next song |

  The expression pedals are the master volume (CC 27) and the click volume
  (CC 28).

**MIDI learn** (Settings, Controllers): choose an action, move a control.
Learned controls are kept in `~/.config/nirudaw/controllers.json` and win
over the defaults. Plugging a controller in while NIRUDAW runs is fine.

**MIDI clock out** (Settings, Controllers): NIRUDAW can send MIDI clock and
start/stop, for example to an AKAI MPC One. Choose when (off, while
NIRUDAW leads NIRU SYNC, always) and where (every hardware output, or one
by name).

## ASSIST (optional AI help)

ASSIST is an optional helper for questions about NIRUDAW, for mixing and
for mastering. It is **off** until you turn it on. While it is off,
nothing is sent anywhere, no program is started, and NIRUDAW looks and
works as it always has: the only trace is the ASSIST tab in Settings.

Turn it on in Settings > ASSIST (ON). `Ctrl+Alt+A` then opens the ASSIST
panel; while ASSIST is off the same key opens Settings at the ASSIST tab.

### Levels

- **MANUAL**: old school. ASSIST sends nothing and offers nothing, even
  when it is on.
- **STEP**: help with one task at a time: a question, a recipe, a change
  you hear and apply on its own.
- **FULL**: a whole mix setup proposed at once (the Full mix setup
  recipe).
  APPLY ALL INTO AI MIX N applies every card you have not skipped, in
  order, into one AI version; each card stays its own undo step.

### The ASSIST panel

The first line says the level and which model answers (and whether it
runs on your own subscription). Three pages:

- **ASK**: type a question ("how do I punch in on a loop") and press
  Enter or ASK. The answer comes from this manual (the sections that match
  your question are sent with it) and the project's numbers.
- **RECIPES**: ready-made requests: Mix check, Full mix setup, Vocal
  placement, Low end, Gain staging, Harshness, Mono and width, Prepare for
  mastering, Master for a target, Dark ambient mix, Compare to a
  reference, Explain a plugin, How do I... and Session cleanup. Type a goal in the field first
  if you like ("darker, more room"), then click the recipe.
  - EDIT opens a recipe in your text editor. A built-in one is first
    copied to `~/.config/nirudaw/assist/recipes/NAME.recipe`, and your
    copy replaces the built-in from then on.
  - NEW RECIPE makes `my-recipe.recipe` there from a template; RELOAD
    reads the recipes again after you saved.
  - A project's own recipes go in `PROJECT/assist/recipes/`.
  - A recipe's head says what it sends (`scope`), which default model
    answers (`task`: help, mix or master), what comes back (`output`:
    answer, advice or actions, that is cards) and its `variables`.
- **CARDS**: the changes the model proposed. Each card has the reason,
  the change in words and A/B, APPLY, SKIP. UNDO takes an applied card
  back.

### What will be sent

Nothing leaves the machine before you have seen it. Every request first
shows WHAT WILL BE SENT: the model, the size, the cost estimate and the
exact text (scroll it with the wheel or Up and Down). SEND (or
`Ctrl+Enter`) sends it; CANCEL (or `Escape`) drops it. While an answer is
on its way the panel shows how long it has waited, and CANCEL stops
waiting.

By default a request carries **numbers only**: levels, pans, sends, which
plugins are where, the tempo and loudness. Settings > ASSIST adds, if you
want, NAMES (track, part and project names), PLUGIN SETTINGS and LYRICS.
Audio is never sent by default. With a model that takes audio
(`audio_in = true` in its entry), the preview has WITH AUDIO EXCERPT: it
renders a short excerpt of the mix (the loop when it is on, else the
start; at most 15 seconds, a WAV of about 1.3 MB) and attaches it
to that one request only. The preview then shows the excerpt and the new
size, and the next request is numbers only again.

Changes are never made by the model itself. It reads the project and
measures it through NIRUDAW's tools (levels, spectra, masking between
tracks, loudness and true peak, NIRUMASTERLAB's delivery checks), and
proposes changes; every proposal is checked (known tracks and plugins,
safe ranges) before it becomes a card, and a wrong one goes back to the
model to correct.

### Action cards and A/B

A/B lets you hear the change (B) and the mix without it (A). Play the
song: after about three seconds of each side NIRUDAW knows how much louder
or quieter B is, and from then on B is heard **level matched** (the master
is trimmed for the comparison only), so you judge the change, not the
level. The card shows HEARING B, LEVEL MATCHED (+1.8 dB).

APPLY keeps the change without the trim. The first card you apply keeps
your own mix as a version, then every applied card goes into an **AI
version** of the project, "AI mix 1" (`versions/ai-mix-1-...json`, in
VERSIONS with `Ctrl+Alt+O`; AI versions are never thinned away). Each
applied card is one undo step: UNDO on the card, or `Ctrl+Z` and
`Ctrl+Shift+Z`, and the cards follow (an undone card is pending again).
UNDO on a card works while it is the newest change; for an older one,
undo the newer ones first.

After APPLY the song is measured again and the card shows what changed,
for example `APPLIED: -0.6 LU, peak -0.9 dB, masking DRONE/LEAD 6.4 > 2.2
dB`. When the meters disagree with what the card meant (a track meant to
go 3 dB down measured only 1 dB down, because of a compressor after it),
the card says THE METERS DISAGREE and why.

USER MIX brings your own mix back (the version kept before the first
card); AI MIX N goes back to the AI version. Switch between them while
playing to compare the whole result.

Closing the panel while you hear a B goes back to A. A card that no
longer fits the project (a track or plugin it names is gone) says so and
can only be skipped.

### Models

Settings > ASSIST lists the models from
`~/.config/nirudaw/assist/models.toml` (the shipped list until you change
it). Each row shows the name, whether its key file is there or it runs on
your subscription, what it can take (tools, images, audio) and which task
uses it by default. Click a row (or Up and Down) and:

- TEST THIS MODEL sends a fixed one-word test, nothing from the project,
  and says whether it answered, how long it took and whether its tool
  call worked.
- FETCH MODELS asks the provider (or `opencode models`) for its current
  models and adds the new ones to `models.toml` as entries; your own
  entries are left as they are.
- FOR HELP, FOR MIX, FOR MASTER make it the default for that task.

The shipped defaults are Claude Haiku 5.5 for help and Claude Sonnet 5.5
for mix and master. Future models are a new entry in the file, no update
needed:

```toml
[[model]]
name = "Claude Sonnet 5.5"
provider = "anthropic"      # openai, google, deepseek, mistral, openai-compatible, agent-cli
model_id = "claude-sonnet-5-5"
key_file = "~/.config/nirudaw/assist/anthropic.key"
tools = true
price_in = 3.0              # USD per million tokens (optional: the cost estimate)
price_out = 15.0
```

**API keys**: one key per file, readable only by you (a file others can
read is refused). Keys are never written into projects, settings, logs or
command lines. To add one, for example for Anthropic:

```sh
mkdir -p ~/.config/nirudaw/assist
install -m 600 /dev/null ~/.config/nirudaw/assist/anthropic.key
nano ~/.config/nirudaw/assist/anthropic.key    # paste the key, save
```

The entry's `key_file` names the file. Settings > ASSIST then shows "key
file found" on the entry; TEST THIS MODEL checks it. The same works for
OpenAI, Google, DeepSeek and Mistral, and for a server of your own with
`provider = "openai-compatible"` and `base_url`.

**Monthly cost cap**: Settings > ASSIST, - and + (none, $1 to $100 a
month). A request to an API model that would pass the cap is stopped in
the preview. What was spent this month is shown beside it. Agent programs
run on your subscription and are not counted.

### Using Claude Code or OpenCode as the ASSIST model

If you have Claude Code or OpenCode (or Codex), ASSIST can use it instead
of an API key:

1. Install the program and log in to it yourself, as you normally do
   (`claude`, `opencode auth login`). NIRUDAW does not log in for you.
2. In Settings > ASSIST the program shows up in the list once it is
   installed (an entry whose program is missing is not shown). With no API
   key anywhere, ASSIST suggests it first: USE CLAUDE CODE makes it the
   model for help, mix and master.
3. TEST THIS MODEL checks that it answers.

NIRUDAW only starts the program (for example `claude -p` with NIRUDAW's
tools attached through `nirudaw mcp`, and the program's own tools for
files and commands turned off). Its proposals become cards in the panel
like any other. It never reads, copies or sends the
program's login files. Requests run on **your own subscription**, under
that program's terms and limits, and show no cost estimate here.

OpenCode reaches many models. Pick one with the entry's `model_id`, which
is passed to `opencode run -m`; `opencode models` lists the ids you can
use:

```toml
[[model]]
name = "OpenCode DeepSeek"
provider = "agent-cli"
program = "opencode"
model_id = "deepseek/deepseek-chat"
tools = true
```

**From your own terminal**: Claude Code, OpenCode or Codex can also drive
a running NIRUDAW directly, with `nirudaw mcp` as an MCP server (ASSIST
must be on, at STEP or FULL). Their proposals show up as cards in the
ASSIST panel; on FULL they are applied into the AI version at once, still
one undo step each. For Claude Code:

```sh
claude mcp add nirudaw -- nirudaw mcp
```

## Limits

Big projects play on several cores: the engine has worker threads for
the tracks (one less than the cores, at most 7) and uses them only while
one core would need more than about two thirds of the block time for the
tracks, and stops again under 40 %. A project one core plays easily never
wakes them, so it costs exactly what it cost on one thread. What you hear
is the same either way, bit for bit (tested). `"dsp_threads"` in
`settings.json` sets the number of workers (0 turns them off);
`NIRUDAW_DSP_THREADS` (a number, `auto` or 0) overrides it for one run.
The workers ask for the same real-time class as the audio thread; where
the system does not allow that, the engine stays on one thread rather
than wait for a worker that can be held up.

Measured on othala (a 12-core desktop, 48 kHz, 10 ms blocks, the null
device, while other builds ran), 30 s each, two runs, with HEAT on,
looping, and Live recording every track and the master:

| Project | One thread: DSP load (average, peak) | Worker threads: DSP load (average, peak) | Engine CPU (one, workers) |
| --- | --- | --- | --- |
| 64 tracks: 8 instruments, 56 audio with NIRUSTRIP | 82 %, 90 % | 18 to 30 %, 23 to 43 % | 94 %, 82 to 98 % |
| 64 tracks: 16 instruments, 48 audio with NIRUSTRIP | 86 %, 126 % (a dropout) | 23 to 32 %, 44 to 46 % | 96 %, 124 to 141 % |

The DSP load is the time the audio thread needs per block (over 100 % is
a dropout); with workers it falls to about a quarter, so the
16-instrument project that dropped out on one thread has room to spare.
Handing work over costs some CPU in all, which is why the workers stay
parked until a project needs them (ENSAMVERK and the like stay on one
thread).

Stopped, a track whose plugins all sleep is skipped whole, and sleeping
plugins are checked about every 2.5 s instead of every quarter second
until something changes (a note, input, a knob in their window): a
stopped project costs about half the engine CPU it did in 1.2.

Playing, a plugin that sleeps through a rest is woken a moment (about
150 ms) before its track's next clip or note, also across the loop end,
one track at a time: a guitar, a bass and keys that come in together
after a rest no longer make a dropout. Armed and monitoring tracks are
left as they are (their input keeps them awake), and sleeping saves as
much as before everywhere else.

Measured before the worker threads (1.1.0, one thread):

| Project | DSP load (average, peak) | Engine CPU | Memory |
| --- | --- | --- | --- |
| 64 audio tracks | 15 %, 19 % | 44 % | 280 MB |
| 64 audio tracks, NIRUSTRIP on each | 25 %, 38 % | 54 % | 290 MB |
| 48 tracks: 8 instruments, 40 audio with NIRUSTRIP | 61 %, 80 % | 73 % | 390 MB |
| 64 tracks: 8 instruments, 56 audio with NIRUSTRIP | 64 %, 79 % | 78 % | 460 MB |
| 64 tracks: 16 instruments, 48 audio with NIRUSTRIP | 82 %, 123 % | 94 % | 535 MB |

The last one was over the edge on one thread: a peak over 100 % is a
dropout on a real device. The 64-track project with 8 instruments also ran for an hour,
recorded live: 65 whole files (90 GB), nothing lost, the memory flat at
460 MB, DSP load 65 % on average with a peak of 96 % (while the same
machine built and measured other things). Eight instances of one instrument, playing notes, cost (DSP load):
NIRUSYNTH 10 %, NIRUKEYS 13 %, NIRUSAMPLE 37 %, NIRUMOOD 46 %, NIRUBEAT
and NIRUDRUMS 47 %, NIRUPULSE 56 %, NIRUSOUNDSCAPES 57 %, NIRUDRONE and
NIRU 4T DARKNESS 61 %, NIRUSVARTSYNTH 77 %, NIRUDAMB 92 %. Freeze heavy
instruments you are not changing (the FX panel): a frozen track costs what
an audio track costs. Live recording of 65 files writes about 1.5 GB a
minute; the engine CPU above the DSP load is mostly those writers.

### Recording at small buffers

NIRUDAW is made to record guitar and vocals through plugins at 128 frames
(2.7 ms at 48 kHz) without dropouts. Three things matter, and NIRUDAW
does what it can of them itself:

- **The CPUs wake in time.** Between blocks the processor sleeps, and its
  deepest sleep can take a millisecond to leave, a third of a 128 frame
  block. While sound runs (playing, recording, an armed track, or a track
  that monitors its input), NIRUDAW asks the system to keep the CPUs
  within 50 us of waking, and lets them sleep deeply again when you stop.
  The system must allow it: `nirux audio check` says whether it does and
  gives the one line rule that allows it. `"cpu_wake_us"` in
  `settings.json` sets the limit (0 turns it off); `NIRUDAW_CPU_WAKE_US`
  sets it for one run. It costs some power while sound runs, about what a
  playing video costs.
- **Real time all the way.** The audio thread runs at the priority
  PipeWire gives it, and NIRUDAW's worker threads now run one step under
  it, as REAPER's do, so interrupt threads and other real-time programs
  no longer hold up a busy project. The CPU popover says what they got:
  "Real time: audio thread 83, workers 82.", or that the threads are not
  real time with what to run.
- **Full clock speed.** On a laptop or desktop in a balanced power profile
  the cores slow down between short bursts of work; a big project then
  needs three times the time. Studio mode (on by itself when NIRUDAW
  opens, from NIRUWM 0.58) selects the performance profile on
  the charger.

The CPU popover also shows the slowest 1 % of blocks ("Slowest 1% of
blocks: 61% of the block time."): under about 80 % is safe at that
buffer. It says "CPUs kept within 50 us of waking while sound runs." when
the wake limit holds, and that the system does not allow it otherwise.

**Measure this computer.** `nirudaw rtbench` plays a generated project
(40 playing tracks with NIRUSTRIP and NIRUCOMP, 8 inputs that record and
monitor through NIRURIG or NIRUSTRIP, reverb, delay and bus compressor)
through the engine for 20 seconds at 128 frames, then stopped, and prints
how much of each block the DSP needed (average, the slowest 1 % and
0.1 %, the worst), the blocks that would have dropped out, how late the
audio thread woke, the CPU of each part, the cost of each plugin, memory
and whether recording lost anything. `--frames 64`, `--tracks 80`,
`--armed 0`, `--load 8` (programs streaming memory beside it) and
`--json` change the run; `--rig` plays a recording project instead (two
guitars and a bass through NIRURIG, eight sampled drum tracks, an input
recording through NIRURIG, with the guitars resting every other 8
seconds). It needs no audio device and touches none of your projects. Run it with the same rights as NIRUDAW (in your session)
to see what NIRUDAW gets.

**The sample rate.** Audio clips are frames of their files at the
project's rate, so the sound card has to run at it. Under PipeWire
NIRUDAW asks for the project's rate when it opens the device, and while
studio mode is on it holds it (NIRUWM 0.60 forces PipeWire's rate while
NIRUDAW holds the buffer and puts it back at quit). A player that plays
a 44.1 kHz file can still keep the card at 44.1 kHz: then NIRUDAW says
"The sound card runs at 44.1 kHz, the project is 48 kHz. Stop other
players or press FIX RATE." and does not play the project's audio or
record it (it would drift against the MIDI); a project with only MIDI
plays. FIX RATE (TOOLS, or Ctrl+K) forces the project's rate and opens
the device again; `nirudaw ctl fix-rate` does the same from a terminal.

**The perf gate.** `nirudaw perf-gate` is the same measurement as a
pass or fail: it runs `rtbench` and a plain one-thread client (how
REAPER looks to the system) at 128 and 256 frames with a busy desktop
beside them (a separate program that bursts memory traffic on every
CPU, as a browser and a mail program at their worst), and compares the
slowest blocks and the dropouts with `gate/perf-gate.txt`: no dropout
at all, the slowest 0.1 % of NIRUDAW's blocks under 85 %. `--jack`
plays through PipeWire at exactly that size, `--baseline` adds runs
without the busy desktop, `--shield` lets studio mode's shield (NIRUWM
0.60) lower the busy program, and `--json FILE` keeps the numbers. It
prints the CPU's power setting too: without `performance` the CPU
clocks down between blocks (studio mode selects it while a DAW is open).

Real time must be allowed for the numbers to mean anything (1.21): a
shell whose real-time priority limit is 0 (`ulimit -r`; a Tailscale SSH
login has it, and othala's numbers from one were far worse than the
desktop's) cannot give the audio thread and the workers SCHED_FIFO.
`rtbench`, `perf-gate` and `tools/reaper-compare.sh` then print a loud
WARNING at the start and at the end with the fix, `prlimit --pid $$
--rtprio=95` in that shell (with sudo when the hard limit is 0 too), or
a run from a desktop login. The perf gate reports `perf gate: INVALID`
and exits 3 instead of passing or failing, and `reaper-compare.sh` says
`results: INVALID` and exits 3. All three also warn when NIRUSCREENSAVER
is running (an animated screensaver raised the worst blocks on studio;
NIRUWM 0.61 keeps it off while studio mode is on, so turn studio mode on
before measuring; `--shield` shields only the test's own programs and
does not).

`tools/reaper-compare.sh` runs NIRUDAW's engine with anticipative
rendering with `--anticipative`, and passes any other `rtbench` flags
with `--rtbench-extra "ARGS"` (or `RTBENCH_EXTRA` in the environment).
REAPER's license, `reaper.ini` and CLAPs (`~/.clap`) are read from
`REAL_HOME` (or `--real-home DIR`), by default the account's home from
the password database, so a run with `HOME` pointed at a private folder
still finds them. `--dry-run` prints what it would run and exits.

After a `--jack` run the gate checks that PipeWire's graph still runs: it
plays a second of silence to the default output and looks at `pw-top`.
A driver that runs no cycles while streams wait on it (a stuck graph: no
program has sound) is restarted with NIRUX's `fixaudio` (or the systemd
user services), looked at again and reported loudly; a graph that stays
stuck fails the gate. The engine tests on a real PipeWire
(`NIRUDAW_TEST_PIPEWIRE`) do the same. `NIRUDAW_NO_GRAPH_CHECK=1` skips
the check.

Measured on an i7-11700K at 128 frames with 8 inputs recording: the
slowest 1 % of blocks went from 67 % to 59 % of the block and the worst
from 139 % (a dropout) to 77 %; with other real-time work on every core,
a 92 track project went from 370 dropouts in 20 seconds to none.
In 1.15.1, with `--rig` (one input recording, two guitars and a bass
through NIRURIG, eight drum tracks): 92 dropouts in 20 seconds became 4,
the slowest 1 % of blocks went from 113 % to 66 %. The CPU popover shows
"real time" with the audio thread's priority (PipeWire's, 83 on a tuned
system) and the workers one under.

### Rendering ahead (anticipative, 1.18, off by default)

NIRUDAW can render the tracks nothing live reaches ahead of the playhead,
as REAPER does: tracks that are not armed, not monitored and take no live
MIDI are rendered about 200 ms early by their own threads, and the audio
thread only mixes them. A heavy project then costs the device block much
less, and the armed and monitored tracks keep the latency they had. The
fader, pan, mute, solo, sends and meters still act at once; a plugin knob
on a track rendered ahead is heard within about 30 ms while you turn it.
Bounce and export do not use it.

It is off until it has been measured on more machines. To try it, add
`"anticipative": true` to `settings.json` (or start NIRUDAW with
`NIRUDAW_ANTICIPATIVE=1`); `"render_ahead_ms"` (200) sets the depth and
`"ahead_threads"` (2) the threads. Arming a track while playing moves it
to the live side within the depth, with no click. Busses, tracks with a
key input or a follower, and tracks through a hardware insert always run
live. `nirudaw rtbench --anticipative` measures it on this machine.

### This machine: the performance profile

At the first start NIRUDAW measures the computer it runs on, for about
half a second, a few seconds after the window opens (nothing waits for
it): the cores and threads it may use, the widest vector unit (SSE2,
AVX2 or AVX-512), how fast a DSP kernel like a channel strip runs and
how long a busy reference frame takes to draw. From that it picks a
profile:

| Profile | For | What it sets |
| --- | --- | --- |
| LIGHT | two cores (an old ThinkPad X240), or a slow kernel or frame | 24 frames a second while playing; a new device starts at a 512 buffer |
| STANDARD | the rest | 30 frames a second |
| FULL | six cores or more with AVX2 and fast frames | 30 frames a second |

`nirudaw --bench` also prints what the profile would suggest for the
buffer and the worker threads; those are not set for you.

Settings > Device shows it at the bottom, for example "This machine:
2 cores (4 threads), AVX2, LIGHT profile", with RE-MEASURE to measure
again (after a new computer or a BIOS change). The measurement is kept
in `settings.json` (`"machine"`). A profile only suggests: a buffer you
chose for a device, `"dsp_threads"` and `NIRUDAW_FPS` always win.

While playing the screen is drawn at the profile's rate, at 20 frames a
second on battery, and lower when the frames themselves get slow (a
busy machine), back up when they are cheap again. It never goes below
20: the meters and the clip lamps need that to read right.
`NIRUDAW_FPS=30` (20 to 120) fixes the rate for one run.

Waveforms are kept on disk in a `.peaks` folder beside the media files
(`media/.peaks/take.wav.npk`), with coarser levels for zoomed-out views,
so a project opens with its waveforms at once. A cache is used only while
the file's size and time still match; it is rebuilt in the background
otherwise. It is safe to delete (DISK AND MEDIA counts it as "waveform
overviews").

`nirudaw --bench` prints how NIRUDAW runs on this machine: the
processor, the DSP load of one track of each kind (audio, NIRUSTRIP,
NIRUSPACE, the heavy instruments), the frame times of Record, Edit, Mix
and Live drawn offscreen at 1920x1080 and 1366x768 (50th and 95th
percentile and the worst), and the start. `nirudaw --bench DIR` measures
the views with that project; `--json` prints the same as JSON.

## Hardware checklist

A pass to make on each interface and controller before relying on it at
a session or a gig. Settings, DEVICE, TEST, HARDWARE CHECKLIST shows the
lists of what is connected (EVERY DEVICE shows them all); tick each line
when it works. The ticks are kept in `checklist.json` beside the window's
settings.

**Behringer UMC1820**

- [ ] Opens at 48 kHz, 256 frames, with all its inputs and outputs
- [ ] A tone on outputs 1-2 is heard on the monitors
- [ ] CUE 3-4: the click and the tone in the headphones only
- [ ] Each input's meter moves (1 to 8 are the combo jacks at the front)
- [ ] LOOPBACK TEST with a cable out 3 to in 8 (and out 4 to in 7): PASS
- [ ] An 8-track recording of 10 minutes: no xruns, every file there
- [ ] USB out and back in: NIRUDAW says so in the status line

**Focusrite Scarlett**

- [ ] Opens at 48 kHz with its inputs and outputs
- [ ] A tone on outputs 1-2 is heard; the headphones follow 1-2
- [ ] Input 1 and 2 meters move (direct monitor off: no double sound)
- [ ] Air and the gain halo do not change what NIRUDAW records
- [ ] LOOPBACK TEST with a cable: PASS
- [ ] A 10 minute recording: no xruns

**Avid Mbox**

- [ ] Found and opened (class compliant on Linux, the 3rd gen and later)
- [ ] A tone on outputs 1-2 is heard
- [ ] Both input meters move; the mix knob does not reach the recording
- [ ] Its MIDI in plays the selected instrument
- [ ] A 10 minute recording: no xruns

**The laptop's own sound**

- [ ] A tone left then right from the speakers
- [ ] Headphones in: the speakers go quiet, the tone is in the headphones
- [ ] The built-in microphone's meter moves
- [ ] Bluetooth headphones: NIRUDAW warns that recording will not line up
- [ ] Play the Night Drive demo for 10 minutes on battery: no xruns

**AKAI MPK mini 3**

- [ ] Keys play the selected instrument; the octave buttons move them
- [ ] Pads (channel 10) play a NIRUSAMPLE or NIRUPULSE drum track
- [ ] Knobs K1-K8 (CC 70-77) move the instrument's first eight controls
- [ ] The joystick bends (left and right) and modulates (up)
- [ ] The sustain pedal holds notes
- [ ] Recording keeps every note and the bends

**KORG nanoKONTROL2**

- [ ] Faders 1-8 move tracks 1-8; the knobs pan them
- [ ] S, M and R buttons solo, mute and arm
- [ ] Play, stop, record, rewind and forward drive the transport
- [ ] TRACK selects tracks; track 9 selected: the faders are 9 to 16
- [ ] Cycle turns the loop on and off; the marker buttons set and step
- [ ] With NIRUNANOK2: the box is NIRUDAW's while it has the focus

**Behringer FCB1010**

- [ ] Its lamp on the TEST page blinks with every pedal (PC on channel 1)
- [ ] PC 0 records, again throws the take away and records again
- [ ] PC 2 keeps the take and records again; PC 1 stops and keeps
- [ ] PC 3 plays and stops; PC 4 undoes
- [ ] PC 10 and 11 select tracks, PC 12 arms the selected one
- [ ] The same pedals do the same in REAPER (reaper-suite's layout)
## Keys

Every key can be changed: Settings, KEYS lists every action with its key,
where it works and the controller it is learned to. Type to search. Click
an action's key and press the new one; if another action has it, SWAP
gives that action your old key and TAKE leaves it without one. RESET puts
one key back, RESET ALL every key. LEARN, on the same line, binds the
action to a pad, button or pedal (FORGET removes it). `?` shows the keys as
they are now.

Changed keys are kept in `~/.config/nirudaw/keys.toml`, one line per
action, which you can also edit by hand:

```toml
# NIRUDAW keys: action = ["Key", ...]; [] takes the key away.
record = ["F9"]
edit_clip = ["Enter", "Ctrl+Enter"]
capture = []
```

A key is written as `Ctrl+`, `Alt+` and `Shift+` before the key's name
(`A`, `F9`, `Space`, `Enter`, `Insert`, `+`). The action names are the ones
in the file Settings writes. A file that cannot be read is left alone and
the defaults are used; Settings says why.

### Action chains and cycle actions

Settings > KEYS > ACTION CHAINS: a chain runs several commands from one
key or MIDI control. NEW ACTION CHAIN makes one and opens its name;
ADD STEP opens COMMANDS to pick a step (any command, also one that is
greyed now), X removes a step. KEY waits for the key to give it (a key
another action or chain has is refused, and says who has it), LEARN
binds it to a pad, button or pedal like any action, TRY runs it. CYCLE
makes each press run the next step instead of all of them (a footswitch
that goes record, stop, play...). A step that cannot run when the chain
reaches it stops the chain and the status line says why. Chains are in
COMMANDS too, under CHAINS.

NEW VOCAL TAKE is built in: it keeps the take being recorded and starts
a new one (`stop_keep`, then `record`). Chains are kept in
`~/.config/nirudaw/action-chains.json` (one entry per chain), which
NIRUVAULT 0.3.1 keeps the same on every computer, chain by chain.

The defaults:

| Key | What | | Key | What |
| --- | --- | --- | --- | --- |
| `Space` | play / stop | | `F1` to `F4` | views |
| `E` | record, or again | | `Alt+E` | stop, keep the take |
| `Shift+E` | keep, record again | | `Ctrl+R` | record / stop recording |
| `Shift+R` | capture the last phrase | | `R` | arm the selected track |
| `Alt+R` | capture the audio just played (retro) | | `Ctrl+Alt+L` | low latency on or off |
| `Alt+K` | jump to the next clip mark | | `Alt+Shift+K` | the previous clip mark |
| `C`, `Shift+C` | click, count-in (0, 1, 2 bars) | | `Ctrl+Alt+C` | pre-roll |
| `I` | input monitoring (auto, on, off) | | `L` | loop |
| `Ctrl+Alt+Shift+F` | FEEL (the chooser) | | `F` (FEEL on, playing) | FEEL A/B |
| `Enter`, `F2` | edit the selected clip | | `Insert` | new MIDI clip |
| `M`, `Alt+S` | mute, solo the selected track | | `N`, `Ctrl+T` | new track |
| `Ctrl+B` | new bus | | `S`, `J` | split (at the mouse over a clip), join MIDI clips |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo | | `Delete` | delete |
| `Ctrl+S` | save | | `Ctrl+O` | projects |
| `Ctrl+Q` | quit (asks when work would be lost) | | | |
| `Ctrl+Alt+Z` | undo history | | `Ctrl+Alt+O` | versions of the project |
| `Home`, `W`, `End` | start, end | | `,` `.` | move the play position a bar |
| `F` | the selected track's instrument window | | `Shift+F` | the FX panel |
| `Ctrl+Left`, `Ctrl+Right` | previous, next preset | | `Shift+N` | rename the selected clip |
| `Z`, `Shift+Z` | zoom to the song, to the selection | | `+`, `-` | zoom |
| `Ctrl+E` | export | | `Ctrl+Shift+D` | the view in its own window |
| `Ctrl+Escape` | panic | | `Escape` | close a panel, clear the selection |
| `F3` | Mix | | `?` | every key of the view |
| `Ctrl+Alt+D` | duplicate the selected track | | `Shift+Delete` | silence the audio range |
| `Ctrl+Alt+G` | group editing off for a while, on again | | `Ctrl+Alt+A` | ASSIST (when it is on) |
| `Left`, `Right` | nudge the selected clips by the grid | | `Shift+Left`, `Shift+Right` | nudge 10 ms (`Alt+Shift`: 1 ms) |
| `Alt+M` | monitor: MONO | | `Alt+Shift+M` | monitor: DIM |
| `Alt+Shift+P` | monitor: PHONE check | | `Ctrl+Alt+0` | monitor: speakers off |
| `Ctrl+Alt+1` to `3` | speakers A, B, C | | `Alt+Shift+C` | Mix: the next cue mix |
| `Alt+L` | monitor: the next LISTEN mode | | `Alt+Shift+L` | monitor: LISTEN off |
| `Ctrl+Alt+R` | Mix A/B: the reference or the mix | | `Ctrl+Alt+Shift+R` | the next reference slot |
| `Ctrl+Alt+Shift+C` | COMPARE the mix with the reference | | | |
| `Ctrl+Alt+W` | MODULATORS for the selected track | | `Alt+N` | snap: GRID, BAR, FREE |
| `1` to `7`, `0` | Record: the grid 1/1 to 1/64, ADAPTIVE | | `Shift+T` | Record: straight, triplet, dotted grid |
| `Ctrl+J` | glue the selected clips (or the range) | | `Ctrl` + drag on an empty lane | a time range |
| `Ctrl+Shift+G` | new folder from the selected (or picked) tracks | | `Ctrl+H` | hide the selected track |
| `Ctrl` + click a header | pick a track (again: drop it) | | `Shift` + click a header | pick the tracks from the selected one |
| `Tab`, `Shift+Tab` | renaming a track: keep it, rename the next, the previous | | double-click a name | rename the track (Record and Mix) |
| `Ctrl+Shift+H` | show every hidden track | | `Ctrl+Alt+H` | TRACKS panel (hide, show, folders) |
| `Ctrl+Alt+W` | MODULATORS for the selected track | | `Ctrl+Alt+F` | Record: every track in the window (FIT) |
| `V`, `Shift+V` | Mix: the next look, the one before | | `Delete`, `Enter` | Mix: remove, open the insert clicked last (every look) |
| `Ctrl+Alt+Up`, `Ctrl+Alt+Down` | Record: all tracks one size bigger, smaller | | `Ctrl+Alt+Shift+Up`, `Ctrl+Alt+Shift+Down` | Record: the selected tracks one size bigger, smaller |
| `Alt+F` | Record: FOCUS on the selected tracks, and back | | `Ctrl+Alt+wheel` | Record: zoom the tracks' heights |
| `F5` to `F8` | Record: VIEW 1 to 4 | | `Shift+F5` to `Shift+F8` | Record: save VIEW 1 to 4 |
| `Ctrl+K`, `Ctrl+Shift+P` | COMMANDS: find any action and run it | | `F10` | the TOOLS menu |
| `Shift+F10` | Record: the menu of the selected clip (or track) | | `Alt++`, `Alt+-` | Record: every track taller, shorter |
| `Alt+Shift+S` | unsolo every track | | `Alt+Shift+U`, `Alt+Shift+A` | unmute, disarm every track |
| `Alt+T` | Record: the selected track's takes as comp lanes | | `Alt+Shift+T` | Record: the next named comp of the selected clip |
| `Alt+A` | Record: show or hide the selected track's automation lanes | | `Ctrl+Shift+A`, `Ctrl+Alt+Shift+A` | Record: show all automation, hide all automation |
| `Q` | Edit, audio: QUANTIZE AUDIO | | `Alt+Q` | Edit, audio: TIMING CHECK |
| `Alt+Shift+Q` | Edit, audio: TEMPO MAP FROM TRACK | | `R`, `S` | QUANTIZE AUDIO: the report, SAVE PRESET... |
| `Ctrl+Alt+B` | BASS FOLLOW for the selected track | | `Space`, `A` | BASS FOLLOW: PREVIEW, A/B |
| `Ctrl+Alt+Shift+T` | TRIGGER for the picked audio tracks | | `Space`, `A` | TRIGGER: PREVIEW, A/B |
| `L`, `N` | TRIGGER: LEARN, AUTO SPLIT | | `1` to `8` | TRIGGER: pick a slot and hear it |
| `Shift+M` | Record: a marker at the play position (type its name) | | `Alt+Left`, `Alt+Right` | Record: the previous, the next marker |
| `Ctrl+Alt+M` | MARKERS | | `Ctrl+Alt+N` | NOTES |
| `Ctrl+L` | Record: lock or unlock the selected clips (else the track) | | `Alt+P` | Record: RIPPLE OFF, TRACK, ALL |
| `Ctrl+Shift` + drag | Record: one more razor range | | drag a lit range (`Alt`: copy) | Record: move what is in it |

The version you run shows quietly at the right end of the status line, in
Settings and on the `?` card.

## For scripts

`nirudaw --help` lists the commands that work without a window:
`nirudaw new NAME --template ensamverk` (or one of your
[project templates](#project-templates-of-your-own); `nirudaw templates`
lists them), `nirudaw render DIR OUT.wav`,
`nirudaw export DIR --stems --flac --normalize -14` (or `--mp3`, `--mp3-v0`, `--artist NAME`; `--album [--gap SECS]` writes one file per song; `--midi` writes the project's MIDI as a `.mid`; 1.11.0: `--range project|loop|songs|parts|BEAT:BEAT`, `--songs all|1,3`, `--parts all|2`, `--tail auto|off|SECS`, `--wav16` or `--flac16` with `--shaped`, `--rate 44100|48000`, `--normalize LUFS --level-songs`, `--ceiling DBTP`, `--bundle bandcamp|streaming|cd|demo`, and `--check` for the RELEASE CHECK alone; every export prints the release check after the files; 1.19: `--bundle mp3|vinyl|tape|all`, `--genre dark-ambient|pagan|death-industrial|doom|black-metal`, `--markers`, `--sides 12-33|12-45|10-33|7-45|c46|c60|c90`, `--album-file`, `--picked A,B` and `--sound fx|dry|master`, `--only A,B` and `--bus-stems` and `--stems-master` for stems, `--each-clip TRACK|all`, `--queue` to run the project's export queue and `--recipe NAME` for one of its recipes; the summary sentence is printed first), `nirudaw rpp DIR`,
`nirudaw info DIR`, `nirudaw disk DIR`, `nirudaw collect DIR`,
`nirudaw archive DIR [OUT]`, `nirudaw devices`, `nirudaw bass-sounds
[--reaper DIR]` (the NIRUBASS sounds, see
[NIRUBASS tracks](#nirubass-tracks-playing-bass-from-midi)), `nirudaw --bench [DIR] [--json]` (see [This machine](#this-machine-the-performance-profile)), `nirudaw loopback-test --out N --in N`
(the cable test, see [Loopback test](#loopback-test-check-the-interface-with-a-cable)), and `nirudaw ctl ...`, which talks
to a running engine (`ctl play`, `ctl stop`, `ctl save`, `ctl status`).

Timing (1.11.0), on a closed project. `--tracks 'A,B'` names the tracks
(the first one's clips, with the clips of the others recorded with
them, move as one, as QUANTIZE AUDIO moves the clips selected together),
`--range BEAT:BEAT` (repeat it) or `--songs NAME,2` limits the work, and
without either it covers every clip:

- `nirudaw timing DIR --tracks 'TOM L,TOM R,CONGAS' [--guide TRACK]
  [--reference grid|local|track:NAME]` prints the timing check per song
  (per part without songs) as a table: `| song | hits | p50 | p90 |
  >20 ms | >30 ms |`. It measures the takes that play (1.12.1): run it
  after `nirudaw quantize --apply` to see the improvement.
- `nirudaw quantize DIR --tracks ... [--preset 'FIX THE WORST']
  [--reference ...] [--strength %] [--window %] [--swing %]
  [--only-off-by MS] [--groove-bars N] [--flam-guard MS] [--grid 1/16]
  [--source drums|bass|guitar] [--sensitivity %] [--crossfade MS]
  [--apply]` is QUANTIZE AUDIO as APPLY does it (a value given after
  `--preset` changes that preset value). Without `--apply` it prints
  what would move per song (`| song | hits | moved | median move |
  largest move |`); with it, it keeps the project as it was as a
  version, renders the new takes exactly as APPLY in the window does
  (the recordings stay under TAKES) and saves.
- `nirudaw tempo-from DIR --tracks 'TOM L,TOM R,CONGAS' [--smooth BARS]
  [--edges outside|inside] [--sensitivity %] [--apply]` is TEMPO MAP
  FROM TRACK, each range in turn. It prints what the map would be (bars,
  tempo, the fit before and after) and how far each MIDI track's notes
  would move; `--apply` keeps a version first and saves the new map.

Bass follow (1.12.0): `nirudaw bass-follow DIR --rhythm DRUMS|none
--pitch GUITAR|key --style doom-hold [--to BASS] [--range BEAT:BEAT]...
[--songs A,B] [--parts A,B] [--density %] [--octave
auto|low|mid|high|pops] [--fills on|off] [--humanize %] [--strict %]
[--sensitivity %] [--tuning E4|E5|B4|B5|F#4|F#5] [--keyswitches on|off]
[--chord PART=ROOT]... [--key 'E minor'] [--seed N] [--list] [--apply]`
is BASS FOLLOW as APPLY does it. `--rhythm` takes a track (its kind
decides: a drum track's kick, a guitar's hits, a MIDI track's notes) or
`kick:NAME`, `hits:NAME`, `notes:NAME`; the styles are `follow-kick`,
`double-guitar`, `doom-hold`, `eighths-drive`, `root-fifth`,
`post-rock` and `walking`. Without `--apply` it prints what it heard (the
hits, the roots and how sure, the key) and the line (`--list`: every
note and keyswitch); `--apply` keeps a version first, adds the clip and
saves.

Trigger (1.13.0): `nirudaw trigger DIR --tracks 'TOM L,TOM R'
[--guide TRACK|sum] [--range BEAT:BEAT] [--preset NAME]
[--slot NAME=SOURCE]... [--auto-split N] [--mode layer|replace|fill]
[--sensitivity %] [--retrigger MS] [--flam MS] [--key TRACK] [--mix %]
[--to plugin|audio|audio-per-slot|midi|replace] [--list] [--apply]` is
TRIGGER as APPLY does it. A SOURCE is `synth:sub`, `synth:noise`,
`synth:tom`, `synth:click`, `synth:boom`, a sample (`/path/kick.wav`,
or `file:/path/kick.wav`), a folder of samples played in turn
(`/path/kicks`, or `folder:/path/kicks`), an SFZ piece
(`/path/kit.sfz#Snare`) or a NIRUDRUMS kit's piece (`kit:KIT#Snare`);
`--auto-split N` adds slots up to N. Without `--apply` it prints the
hits per song (per part without songs) and per slot as a table (`| song
| hits | KICK | SUB | none |`; `--list`: every hit with its sample,
velocity and slot); `--apply` keeps a version first, makes the result
(`--to`, NEW AUDIO TRACK by default) and saves.

`quantize --apply`, `tempo-from --apply`, `bass-follow --apply` and
`trigger --apply` refuse a project that is open: in a running NIRUDAW here, or (with
NIRUVAULT) open on another computer.

Settings live in `~/.config/nirudaw/` (`devices.json` for the device
profiles, `controllers.json`, `settings.json`, `ui.json` for windows).
