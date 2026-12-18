# NIRUDAMB notes

NIRUDAMB ("niru dark ambient"), "DARK AMBIENT SCENE CONSOLE": an
instrument for building and playing a whole dark ambient piece from six
layered channels and PULSE, a rhythm channel, in a DAW or as a standalone
app on stage. Ritual and
industrial dark ambient, cosmic and psychedelic long-form ambient and noir
dark ambient, by genre character only: every sound is synthesized here (or
is your own sample), no artist's sounds, names or presets are copied, and
there is no vinyl crackle. CLAP and VST3 instrument (no LV2), main stereo
out plus six stereo channel outs, no latency. Editor 980 x 560 logical
pixels.

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (33 master rows, 24 per channel, then the 0.19 rows: the master's new stages, Input, Resample, five per channel for the FX slot and Stretch, PULSE's 27 rows and 11 per PULSE voice; append only, each with a hover help line), the choice lists, what a scene stores and the data word layout |
| `src/channel.rs` | One channel: its source engines, notes and play modes, Evolve, the strip (filter, drive, tape, pan, level, mute, sends) and its meters |
| `src/texture.rs` | The six textures: wind, cistern, distant machinery, chains, deep rumble and breath |
| `src/ambience.rs` | The Ambience source (0.23): six synthesized places that never repeat |
| `src/register.rs` | REGISTER (0.23): the app default, its file, the fold and the help |
| `src/kit.rs`, `src/ui_kit.rs` | PULSE kits (0.23): pad names, folder as kit, kit files, missing samples, collect, pad edits, round robin, the KIT page |
| `src/chop.rs` | CHOP TO PULSE and field recording (0.23) |
| `src/audiofile.rs` | Reading WAV, AIFF, FLAC, Ogg and MP3 (0.23) |
| `src/sampler.rs` | The Sample source: a WAV played from the keys in six ways |
| `src/master.rs` | The master bus: delay (send A), reverb (send B), modulation, distortion, sweep, tremolo, tape, wow and flutter, hiss, Darkness, width and the limiter |
| `src/damb.rs` | The whole instrument on the audio thread: two cores of six channels, patches and scenes, keyswitches, MIDI learn, the block loop |
| `src/live.rs` | Patches, banks and set lists, and the loader thread that reads files and samples |
| `src/fx.rs` | The FX slot: one effect per channel (and one for PULSE) |
| `src/masterfx.rs` | The master's 0.19 stages: Distance, Shimmer Down, Freeze, Space and Breath |
| `src/stretch.rs` | Time stretch for the Sample source |
| `src/pulse.rs` | PULSE on the audio thread: the pattern data words, the bar-by-bar pattern choice (scene, fill, variation), the step clock, the voices' drive, pan, level, choke and FX send, the drum bus and the sends |
| `src/routing.rs` | MIDI routing: per device in the app, per MIDI channel in the plugin |
| `src/undo.rs` | Undo and redo of editor edits |
| `src/ui2.rs` | The key map, the sound picker, the F1 sheet, the MIDI page (routing and pedal triggers), Input and Resample |
| `src/ui_pulse.rs` | The PULSE page (step grid and voice panel), its MIX strip, NIRUBEAT kit import |
| `src/ui_setup.rs` | The app's SETUP page |
| `src/ui.rs` | The console: the MIX page, the scene and set list page, MIDI learn, the standalone app's LIVE and SETUP pages |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/bin/nirudamb.rs` | The standalone app |
| `examples/scenes.rs` | Writes the scenes of the factory presets into their data line |
| `src/tests.rs` | Engine, live and editor tests and a listening aid |
| `src/tests019.rs`, `src/tests_routing.rs` | Tests of the 0.19 additions |
| `src/tests_pulse.rs` | PULSE: timing, patterns, live control, samples, clicks, allocation, cost |

The sources are the suite's own engines, shared through
`niruaudio::engines` (the `engines` feature) rather than copied: the drone
of NIRUDRONE (`engines::drone`), the choir, strings and brass ensemble of
NIRUSOUNDSCAPES (`engines::ensemble`), NIRUDELAY's echo (`engines::echo`)
and NIRUFX's chorus and drift (`engines::modfx`). Those plugins use the
same code unchanged (their golden renders did not move). The drone and the
ensemble gained a dry constructor (`new_dry`): no reverb, tape or output
stage of their own, since a channel strip and the master bus take over.
The tape stage and the dark reverb are NIRUDRONE's (originally NIRUTAPE and
NIRUVERB), the distortion curve is a soft asymmetric shaper in the spirit
of NIRUDIST's, the textures and the sampler are new.

PULSE runs on NIRUBEAT's drum building blocks and step clock, moved into
the kit in 0.19 (`niruaudio::engines::beat`: `inst`, `clock`, plus the
PULSE voices in `pulse`, the drum bus in `pulse_fx` and NIRUBEAT kit
reading in `kitfile`). NIRUBEAT plays the same code and renders
bit-identical to 0.18 (316 sounds hashed before and after, its 30 golden
renders unchanged).

## The sound

### Sources

Each channel plays one source with six voices:

* **Drone** (NIRUDRONE's engine): Harmonic, Hollow, Organum, Stretched,
  Vowel (the Choir spectrum) and Abyss (Hollow, darker and denser).
  Character sets darkness and density, Motion the drift.
* **Choir**, **Strings** and **Brass** (NIRUSOUNDSCAPES' ensemble): male,
  female, mixed, monks, ghost and throat choirs; sustained, tremolo,
  ponticello, low divisi, cluster and marcato strings; low horns, tubas,
  distant, brassy, fifths and swell brass. Character is brightness and
  breath, Motion the vibrato and drift.
* **Metal**: the drone's bowed modal resonators (bowl, bell, plate, rust,
  gong, wire) with a little sub.
* **Sub**: sine, tremor (a slow amplitude tremor), pulse, quake (sub with
  rumble), organ and grit.
* **Texture**: wind (band-passed noise with gusts), cistern (dripping
  resonant combs), distant machinery (a low hum, a slow pump and a far
  clank), chains (irregular metallic rattles through tuned resonators),
  deep rumble and breath. A key starts a texture; its pitch tunes the
  resonances.
* **Ambience** (0.23): see below.
* **Sample**: your WAV (NIRUSAMPLE's library through the shared file
  browser), played as a loop (with an 80 ms crossfade), once, reversed, at
  half speed, ping-pong, or at a fixed pitch whatever the key.

Every voice is level matched (a table in `channel.rs`), so changing a
source keeps the mix; textures sit a few dB lower and sparse ones by their
peaks.

### Strip

Pitch (two octaves either way), a low cut and a filter (a 12 dB SVF that
Evolve, the mod wheel and aftertouch can open), drive (2x oversampled),
tape, equal-power pan, a fader (-60 to +6 dB), sends A (delay) and B
(reverb), mute and solo. Attack and release per channel (5 ms to 30 s and
20 ms to 60 s), velocity sensitivity and the mod wheel's depth. A key
range per channel splits or layers the keyboard. Play modes: Gate (keys
hold notes), Latch (a chord holds until the next chord; a single latched
key pressed again lets it go) and One-shot (the note plays its attack and
releases by itself). The sustain pedal holds Gate notes.

### Evolve

Five slow random walks per channel (filter, level, pan, drive and, on Sub
Tremor and Pulse, the tremor depth) move the channel over tens of seconds.
They are seeded: Seed plus the channel number. A note out of silence
restarts every walk from its start, so a bounce sounds like the playback
and the same playing repeats.

### Master bus

Send A runs through the delay (Tape, Digital or Ping-pong; 1/32 to 16 bars
synced), send B through the large dark reverb (size, decay up to 30 s,
tone); the delay also feeds the reverb. Then chorus or drift (Mod),
distortion, a filter sweep and a tremolo synced from 1/32 to 16 bars and
locked to the song position, tape saturation, wow and flutter (a
modulated delay of about 3 ms; the gate's `wow-delay` entry), optional
hiss that follows the music and fades three seconds after it stops,
Darkness, width, the master fader and a zero-latency peak limiter at
-0.3 dBFS. **Darkness** is the macro: it lowers the top (a low pass from
18 kHz down to about 1.5 kHz), adds up to 4 dB of weight below 120 Hz,
makes the reverb longer, louder and darker, the delay darker and the tape
harder.

## Scenes, patches and set lists

A **patch** is a preset: the six channels, the master and eight
**scenes**. A scene stores the mix: each channel's character, motion,
evolve, filter, low cut, drive, tape, pan, level, sends and mute, and the
master's Darkness, tape, wow, flutter, hiss, sweep, centre, tremolo, delay
feedback and return, reverb size and return, mod and distortion. Since
0.20 it also holds the 0.19 rows: Distance, Shimmer, Freeze, Space, Space
Mix, Breath and Breath Rate, each channel's FX type, amount, colour, mix
and Stretch, and PULSE's level, mute, sends and bus (saturation, wear,
pump, crush, filter, resonance, sweep, room, soften, FX type, amount,
colour and mix). A scene may leave any of these to the patch (a "held"
bit per row, in data words appended after the PULSE patterns): scenes
saved before 0.20 hold none, so old patches and projects play as before,
and a morph to a scene that does not hold a row goes back to the patch's
value (the value the row last had by hand on a scene that does not hold
it). STORE holds them all. Sources, voices, keys and play modes belong to
the patch. Choosing a scene morphs to it over Morph (cut, a beat to 32
bars, an S-curve): a channel (or PULSE) the scene unmutes comes in at the
start, one it mutes goes at the end, so they cross over the morph (before
0.20 it was the other way round, a gap instead of an overlap). The other
0.19 choices (FX type, Freeze, Space room, Breath Rate, PULSE FX) switch
at the morph's start, except a switch to "Off", which waits for the end,
so an effect being turned off is heard while its amounts glide down; the
FX slot, Freeze and Space fade on a switch, so none clicks. A control
moved by hand (or a learned controller, or a keyswitch) during a morph
stays where the hand put it. Scene 1 is the patch as saved. The scenes
live in the patch's data words, so they are saved with the project, the
preset and the session.

A **set list** is a text file of patches in playing order
(`~/.local/share/nirux-audio/nirudamb/sets/*.txt`):

```text
# NIRUDAMB set list: patches in playing order
name = "Winter tour"
patch = "Live Opening"
patch = "Blood Altar"
patch = "/home/me/presets/my patch.toml"
```

A patch is a preset name (user presets first, then factory) or a path.
Without a set list the bank is the factory presets in order. The SCENES
page opens and makes sets, adds the current sound as a user preset to the
set, removes and reorders. The same patch and set list files work in the
plugin and the app.

**Patch changes** come from the Patch parameter (automation), program
change (Program change: Patch), the keyswitches, a learned controller or
footswitch, the app's buttons and keys. A change never clicks and never
waits on a file: the loader thread reads the set list and every sample
when the set is chosen and hands the bank over (`Arc`, through a
try-locked inbox; the old bank goes back the same way and is freed on the
loader thread). The audio thread keeps two cores of six channels: on a
change the old core releases its notes and rings out (its own values, so
its tail keeps its reverb sends and level) while the new core takes the
patch, and the keys still held start again on the new sound. The old
patch plays on as it is for 3 seconds and then fades to -80 dB at 7
seconds, so a long release cannot pile up under the next patches. The master
bus is shared, so its delay and reverb tails carry across. Nothing on this
path allocates or locks; a test switches patches and scenes every 85 ms
for 20 seconds while playing and checks for allocations, clicks, gaps and
stuck notes.

When the host sets many parameters in one block together with Patch or
Scene (a restored project, a host or validator setting every value), the
values are taken as they are: the patch is not loaded over them. A single
Patch change (automation, the editor) loads the patch as usual.

## Live control

* **Keyswitches**: two octaves from Keyswitch zone (C-1 by default, below
  any musical key; Off, C0, C1 or C2): C to G scenes 1 to 8, G# and A scene
  back and next, A# and B patch back and next; in the next octave C to F
  mute and unmute channels 1 to 6 and F# to B step channels 1 to 6 to their
  next source. The names are in the host's note names (CLAP) and REAPER's
  MIDI note name file.
* **Program change**: a patch from the set list (default) or a scene.
* **MIDI learn** (SCENES page): next and previous patch or scene, panic, or
  any parameter (the last one moved). Learned controllers belong to the rig,
  not the patch: a patch change keeps them.
* **MIDI channel**: Omni or 1 to 16.
* **All Notes Off** (CC 123): every note (held, latched, sustained,
  RITUAL's) gets its note-off and ends with its normal release; the
  effect tails ring out; the loopers stop as before. **All Sound Off** (CC 120)
  is a hard stop: every voice and every tail (delay, reverb, shimmer,
  freeze, Space, PULSE, the loopers) fades to silence within 5 ms (no
  click) and starts afresh. The panic (MIDI learn) still stops the voices
  at once and lets the tails ring.
* **R**: RITUAL on or off (LIVE and RITUAL pages, KEYS off).
* **Keyboard**: velocity (per channel sensitivity), pitch bend (two
  semitones, all channels), mod wheel (opens each channel's filter by up
  to three octaves times its Wheel depth and deepens Evolve), sustain
  pedal, channel and poly
  aftertouch (opens the filter and lifts the level a little).
* **Tempo**: the host's tempo and song position; without a host tempo (or
  in the app) the patch rig's own Tempo, with tap tempo and MIDI clock in
  the app.

Every live control is a parameter or a data word, so in REAPER it is
automatable and recorded with the project. Values the audio thread changes
itself (a morph, a keyswitch, a program change) are reported to a CLAP
host as parameter events, so the host's view follows.

## The standalone app

`nirudamb` (installed to `~/.local/bin` with a desktop entry) is the same
engine with the LIVE and SETUP pages:

* **Audio**: JACK through PipeWire's libjack first, then ALSA, then a null
  device (niruio, loaded at run time). 256 frames at 48 kHz by default
  (5.3 ms); 64 to 2048 on the SETUP page. PipeWire takes a new buffer size
  at the next start of the app (it reads it from the first client).
* **MIDI**: the ALSA sequencer (PipeWire's MIDI bridge shows up there too),
  with the devices' own names and "All inputs". New keyboards appear in
  the list as they are plugged in, the chosen one reconnects by itself,
  the choice is remembered, and each input has an activity light. A MIDI
  channel filter (Omni by default). MIDI clock in, when chosen, drives the
  tempo and the song position (`src/clockin.rs`): the position runs on
  from one block to the next along a line through the last tick at the
  smoothed tick period, nudging the block's tempo by a few percent to stay
  on the line, so it never stands still between ticks, never steps back
  and PULSE hears each step once. Start, Stop, Continue and Song Position
  Pointer are followed. The input port is time stamped by the ALSA
  sequencer (a queue of its own), so a tick's time is when it arrived,
  not when the reader thread woke. A keyboard unplugged with keys or its
  sustain pedal down lets them go (the app remembers what each port
  holds).
* **One app**: a second `nirudamb` brings the running one's window up and
  exits (3). Without an X display it says so (stderr and a desktop
  notification) and exits (4); `--no-gui` plays without a window. A first
  start (no session) opens Init. SETUP's ADVANCED also lists raw hw: and
  HDMI outputs, the lists scroll, and XRUNS counts our own late JACK
  callbacks too (PipeWire's libjack does not report them). With `--midi
  none` or one `--midi` device the others show OFF until turned on.
* **LIVE page**: readable at a distance: the patch, its place in the set,
  the next one, the scene and morph, the tempo with a beat light, the six
  channels' levels and mutes, and big buttons for patch back and next,
  record, tap, panic and full screen. Keys: `[` `]` (or `,` `.`) patch, 1 to
  8 scene, T tap, P panic, F full screen.
* **Record**: the master out to a 32-bit float WAV in `~/Music/NIRUDAMB/`
  from a lock-free ring (a writer thread does the file I/O).
* **Stems** (0.21, SETUP: RECORD STEMS ON, 24-bit or 32-bit float):
  RECORD then writes a session folder `~/Music/NIRUDAMB/<time> <patch>/`:
  `00 Mix.wav`, `01 Ch1 <source>.wav` to `06 ...`, `07 PULSE.wav` and
  `08 FX Return.wav`, all stereo, all starting on the same sample: the
  first bar line after RECORD on the app's clock, so they drop onto a bar
  in REAPER at the session's tempo. `session.txt` holds the tempo (and
  says when it changed during the take), the time signature, the key
  (KEY's root and mode, or "free"), the patch and set, the rate, the
  format and the files. A channel stem is the channel post fader (its old
  patch's tail included) whatever its Output says, PULSE post fader
  likewise, and FX Return the master's delay and reverb returns with
  Shimmer Down and a reverb Freeze. The master bus (distortion,
  modulation, Space, sweep, tremolo, tape, wow and flutter, hiss,
  Darkness, width, limiter) is in the mix only, so the stems do not sum
  to the mix exactly (with a flat master bus they do, to -120 dB). The
  engine fills its stem buffers only while a take is armed; the audio
  thread copies each block into one preallocated lock-free ring (18
  samples a frame, about ten seconds) and never blocks or allocates; a
  writer thread converts and writes, fixes the headers on stop, and a
  full disk ends the take cleanly (LIVE says so). Lost frames are counted
  on LIVE and in `session.txt`. `--stems` starts a take at launch.
* **Session**: everything (patch, edits, scenes, set list, learned
  controllers) is saved every few seconds and on exit to
  `~/.config/nirux-audio/nirudamb/session.state` and restored at start;
  the app's own choices (output, buffer, MIDI input, clock) in `app.conf`.
* A dead output (a device unplugged) is opened again by itself.

```text
nirudamb [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
         [--buffer FRAMES] [--midi all|none|"Client: Port"]
         [--set FILE] [--record FILE.wav] [--stems] [--list-devices] [--list-midi]
```

## 0.19: more to play

* **Key map** on MIX and LIVE: the keyboard with each channel's key range
  as a coloured lane, the keyswitch zone and PULSE's live keys named; click
  or drag on a key to play (lower on the key is louder).
* **KEYS**: the computer keyboard plays (A to ' white keys, W to P black
  keys, Z X octave, C V velocity, Shift+1 to 6 mutes, Shift+7 to 9 PULSE
  mute, run and fill, Space tap, Esc panic). Off, the keyboard is the
  host's. A laptop alone is a whole rig: KEYS, the key map, the mouse or
  touchpad, scenes on 1 to 8, patches on `[` `]`.
* **Sound picker**: the sound name on a channel plate opens a list of every
  source and voice.
* **Input**: the audio input as a channel source (gain and gate on the
  INPUT page) through the channel's strip and FX: Stereo, Mono, Left or
  Right always, Keyed and Keyed mono only while the channel's keys are
  held.
* **Resample**: records 1 to 16 bars of a channel, the master or the input
  on the next bar line and loads it as a looping sample on a channel. The
  loader thread writes the WAV to
  `~/.local/share/nirux-audio/nirudamb/resampled/`, so the patch keeps it.
* **F1**: a help sheet of every key and mouse action.
* **Undo and redo** (Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y) of editor edits,
  parameters and (from 0.20) the data words too: PULSE steps (a paint
  stroke is one step), pattern lengths and resolution, the scene pattern
  map, stored and cleared scenes, the routing matrix, pedal triggers, MIDI
  and trigger learn and removing a learn mapping. Patch loads, program
  changes and loaded states are not undo steps. Such an edit also marks
  the host project changed (CLAP `mark_dirty` on the main thread, VST3
  `setDirty` from the editor's timer), so a save is asked for.
* **FX slot** per channel: Grain Cloud, Abyss Pitch, Metal, Ritual Voice,
  Reverse Swell, Spectral Freeze, Ring Mod, Wavefolder, Decay, with
  Amount, Color and Mix. Switching it crossfades.
* **Master**: Distance (far away), Shimmer Down (a reverb falling an octave
  each time; the octave-down return is high-passed at 35 Hz and held under
  a limiter and a soft clip inside the loop, so a held chord can never
  pile up into a runaway, and a non-finite state resets the reverb and the
  loop), Freeze (the reverb or the whole mix held to play over),
  Space (convolved rooms: Cistern, Crypt, Iron Tank, Cathedral or your
  own impulse response) and Breath
  (a slow pump in time).
  The room a patch starts with is made with the instance, not by the
  loader, so a patch renders the same however busy the machine is. The
  loader makes the other rooms in the background two seconds later, one
  at a time (up to 96 kHz; above that, all four would hold about 170 MB,
  so they are made when chosen), or at once when one is chosen first, and
  then keeps them. A room chosen before it is made never leaves Space
  silent: the room playing goes on until the new one arrives, then the
  usual short change. Room impulse responses are made once per process at
  48 kHz and resampled for other rates. Building all four rooms in every
  instance at activation made it slow enough that pluginval's VST3
  validator timed out. A user IR is read by the loader. The convolver
  spreads its large FFTs in pieces over its slack, so a 64-sample block
  costs about the same every time (the output is the same bit for bit).
* **Stretch** for the Sample source, 2x to 50x.
* **Routing**: in the app, the MIDI page (and SETUP) routes each MIDI
  device to channels 1 to 6, PULSE and Global (keyswitches, learn, program
  change), and under each column picks the MIDI channel that target
  listens to (AUTO: the MIDI Ch knob, OMNI or 1 to 16). In a host, the MIDI page picks the MIDI channels each NIRUDAMB channel
  and PULSE hears. In REAPER, give each keyboard its own MIDI channel (or
  map its input to a channel on the track) and route them there.
* **Pedal triggers** (MIDI page): a pedal or any CC starts a channel (a
  key and velocity, latch or held) or runs PULSE or a fill; LEARN, then
  press the pedal.

## RITUAL and KEY (0.21)

The RITUAL page (between P.FX and LIVE) holds both.

### RITUAL

One switch (Ritual, or R on the RITUAL and LIVE pages with KEYS off)
lets NIRUDAMB play the patch on its own for 10 to 40 minutes (Length).
It works in four-bar phrases: at each phrase it may move to another of
the patch's stored scenes (with that scene's morph, longer when calm,
shorter when busy), bring a channel or PULSE in or take one out with a
fade of two to eight bars, and move the harmony a step within the key.
Nothing is a parameter edit: the fades are a gain on top of each
channel's fader, so the patch, its scenes and the undo history are left
as they were, and switching RITUAL off brings every channel back.

* **Arc**: Rise, Arc, Plateau, Fall or Tide (two swells). The arc sets
  how many channels are in and which scenes are likely (the later scenes
  at the height), and Activity (0 to 100 %) how much changes per phrase
  and how fast the fades and morphs are.
* **Seed** (1 to 128): the same seed, patch and settings give the same
  ritual every time. Decisions depend only on the seed and the phrase
  number, so a jump in the host's timeline lands on the same ritual.
* **Ritual plays**: Off, Root or Chord. With Root or Chord RITUAL holds a
  note or a chord of the key on each channel that plays notes (not on
  input, resample or one-shot channels; one-shot samples are struck again
  at each phrase), near the middle of the channel's range. The notes end
  when RITUAL is switched off, the patch changes, the transport stops or
  on panic.
* **At the end**: Hold (the last state stays), Repeat (the arc starts
  again) or Next patch (the next patch of the set list, as a live set
  would go; the last patch holds).
* **Your hand comes first**: a fader, mute or scene you move (on screen,
  by MIDI learn or by keyswitch) is held for two phrases, and RITUAL works
  around it. A scene you pick becomes RITUAL's scene.
* **Clock**: in a host RITUAL follows the transport and the song
  position (it waits while the host is stopped); in the app it runs on
  the app's tempo from when it was switched on.

The page shows the arc with the playhead, the phase (rising, at the
height, falling), what the next phrase will change and when, and each
channel's fade. The LIVE page has a RITUAL line with the same (a click
on it switches RITUAL on or off).

Every factory patch has a ritual setup (length, activity, arc, seed and a
root and mode for its notes); RITUAL is off until it is switched on, so
the patches sound as before. The live set patches end on Next patch.
RITUAL and the KEY rows are stored in patches, sets and the plugin state;
the Ritual switch itself belongs to the rig (a patch change keeps it).

### KEY

* **Key**: Off (every key plays as it is, as before 0.21), Snap (a key
  off the scale plays the nearest scale note, the lower one on a tie) or
  Ignore (a key off the scale plays nothing).
* **Root** C to B and **Mode**: Aeolian, Dorian, Phrygian, Locrian,
  Harmonic minor, Phrygian dominant, Hungarian minor, Double harmonic,
  Octatonic (half, whole) and Dark five (a five-note scale of root, minor
  second, fourth, fifth and minor sixth).
* **Chord**: one key plays a voicing built from the mode: Fifth, Triad,
  Sus, Seventh, Cluster, Open (spread over two octaves) or Abyss (an
  octave below with the root and fifth).
* **Drift** (0 to 100 %): the chord moves slowly to other degrees of the
  mode (every 8 to 32 bars, mostly back home); RITUAL moves it itself
  when it runs.

A channel's Pitch is applied after the key, so a channel tuned a fifth
up still plays in the key. PULSE's tuned voices (Frame, Ritual, Taiko,
Heart, Clank) follow the key unless they play a sample. Held keys are
voiced again when the key, chord or drift changes, so nothing hangs. All
KEY rows can be MIDI learned.

## Loops, DESCENT and gestures (0.22)

### Decaying loopers

Every channel has a looper (the LOOPS page, a row each). It records the
channel (after its fader), the audio input or the whole mix, from the next
bar line, for 1, 2, 4 or 8 bars (halved until it fits in 32 seconds), then
plays it in step with the bars. On every pass the loop is written back a
little worn, like a tape loop: the highs go, wow and flutter grow, hiss
and dust creep in, the pitch wanders and the level sinks.

* **Decay** (0 to 100 %): how much each pass wears it (0: the loop stays
  as recorded). **Wear**: Tape (highs, wow and a little hiss), Dust
  (crackle and hiss), Drown (dark fast, the pitch sinks) or Ghost (the
  level fades, the highs stay longer). **Hold** stops the wear where it
  is.
* **Records**: Channel, Input or Mix (the mix before the master bus, the
  loops themselves left out). **Level**, and the loop plays through the
  channel's two sends, so it sits in the same space.
* The buttons: REC (from the next bar; a second press while it records
  ends the loop at the next bar line), PLAY, DUB (what the source plays is
  added as the loop goes round, held below clipping), STOP and CLEAR (with
  a short fade). A click elsewhere on the row presses it: record, then
  play, overdub, play.
* **Keys**: Ctrl+1 to Ctrl+6 press looper 1 to 6 on any page,
  Ctrl+Shift+1 to 6 clear it; on the LOOPS page (KEYS off) 1 to 6 and
  Shift+1 to 6.
* **Pedals and MIDI**: right-click a row, then press a pedal or move a
  controller: it presses that looper (right-click CLEAR: it clears it).
  The sustain pedal can be learned this way; it then no longer holds
  notes.
* The loopers belong to the rig: a patch change keeps them playing.
  Panic stops them (they keep the loop: PLAY plays it again).
* MIX shows a looper in use under its channel's fader, LIVE next to its
  channel.
* A channel's stem (the app's RECORD STEMS) includes its looper.
* The app keeps the loops with its session (`loop-N.wav` in its config
  folder) and brings them back stopped.
* A plugin keeps them in its state (0.23), so a REAPER project opens with
  its loops: each loop is stored as 16-bit samples (dithered; mono when
  both sides are the same), each side as differences from the sample
  before, deflated and written as base64 text in the state's slot
  `loopN`. A loop of noise at the longest (32 s stereo at 48 kHz) takes
  about 8 MB of text, a quiet or mono loop much less; a loop whose text
  would pass 12 MB is not kept and the LCD says so. The loader asks the
  engine for a copy when a loop changed (at once after it was recorded,
  then at most every 20 seconds while it wears or is overdubbed, so a
  project saved during a decaying pass keeps the loop as it was up to 20
  seconds before); the engine copies 16384 frames a block into a buffer
  the loader made and hands it back through the inbox (`try_lock`, no
  allocation), and the loader encodes it. On opening, the loader decodes
  the text (resampled when the project now runs at another rate) into a
  buffer of the engine's rate that the looper takes in place of its own;
  a loop saved playing plays again from the next bar line, any other
  comes back stopped. Patches do not carry loops (a loop belongs to the
  rig). The same copies feed CHOP TO PULSE.
* A loop's buffer is made by the loader the first time its looper
  records (12 MB at 48 kHz), so an instance that never loops costs no
  memory; the audio thread never allocates.

### DESCENT

One knob (the DESCENT page; learnable like any knob, for an expression
pedal) that takes the patch down: at 100 % every parameter of its mapping
moves by its depth (a share of the knob's travel). The factory mapping is
made from the patch: Darkness, Distance, the reverb return, tape and wow
up, the two lowest sounding channels' filters closing and the highest one
thinning out. A patch can have its own: ASSIGN, turn the knobs to where
DESCENT at 100 % should take them, DONE (the knobs go back; up to eight,
the largest moves first). FACTORY goes back to the made mapping. Keys on
the page (KEYS off): - and = DESCENT down and up, A assign or done, F
factory.

DESCENT never edits a parameter: its offsets are laid over the values the
sound engines read and taken off again, so the patch, its scenes, undo and
the host's automation keep their own values, and DESCENT at 0 sounds
exactly as before.

### Gestures

Four gestures per patch record a knob's movement over 1, 2, 4 or 8 bars
from the next bar line (128 points) and play it as a loop in step with the
bars, by moving the knob (the host sees it). A gesture plays DESCENT
unless another knob is chosen (click its name, then move the knob). REC,
PLAY or STOP, DUB (while it plays, a hand on the knob writes over the
points it passes) and CLEAR; without DUB a hand on the knob comes first
and the gesture waits a bar after it lets go. Right-click a lane to learn
a pedal or controller for it (record, then play and stop). Keys on the
page (KEYS off): 1 to 4 (record, play, stop), Shift+1 to 4 clear. Gestures
are stored in the patch; one left playing plays again when the patch
loads.

## Kits, Ambience and REGISTER (0.23)

### PULSE kits (the KIT page)

**Pad names.** A pad shows its own name when it has one, else its file's
name tidied, else the built-in voice name. The tidy-up removes leading
bracket tags (`[Kit 3]`), leading numbers (`01_`, `001 - `), a `Kit N`, a
pack code at the start (two to five capitals with digits, such as `BD-`,
only when the rest has lower-case letters) and trailing takes (final,
copy, edit, new, mono, stereo, norm, bounce, processed, a sample rate or
bit depth); `_ - . + ~ , =` become spaces and a name in one case is
capitalized. A lane shows up to 11 characters, the full name and file on
hover and on the KIT page. F2 or a double-click renames (Enter keeps, Esc
cancels; an empty name or the file's own name typed back returns to the
automatic name). An own name stays when the sample changes; an automatic
one follows the file. Own names are 24 bytes of UTF-8 in the patch's data
words (`PAD_NAME`), so they are in patches, set lists and projects, undo
like any data edit and mark the project changed.

**Folder as kit** (F). The files of a folder go to the lanes by this
table, first matching rule first. A rule word matches the start of a
word (a word under four letters only itself or with `s` or `es`); a short
form must be the whole word.

| Kind | Words | Short forms | Lanes, first choice first |
| --- | --- | --- | --- |
| Kick | kick kik bassdrum boom thump | bd kd bdr | 6 Heartbeat, 2 Ritual, 3 Taiko |
| Snare | snare snr | sd sn sna | 1 Frame, 4 Bones, 2 Ritual |
| Hat | hat hihat closedhat openhat | hh ch oh chh ohh phh cl op | 5 Chains, 4 Bones |
| Tom | tom floortom taiko conga bongo timpani drum | lt mt ht ft tm | 3 Taiko, 2 Ritual, 1 Frame |
| Clap or rim | clap rim rimshot snap sidestick crosstick | cp clp rs rm xs | 4 Bones, 1 Frame |
| Percussion | perc percussion wood block clave stick click knock bone tick cowbell tabla | prc pc wb cb | 4 Bones, 1 Frame, 7 Clank |
| Shaker | shaker shake tamb tambourine maraca rattle cabasa | shk sh tb | 4 Bones, 5 Chains |
| Cymbal | crash ride cymbal china splash gong bell | cy cym cr rd | 8 Thunder, 5 Chains |
| Metal | metal clank anvil chain pipe scrape hammer iron steel tin spring | | 7 Clank, 5 Chains |
| Noise and FX | noise fx sfx impact hit riser thunder rumble sweep texture atmo drone fall | nz imp | 8 Thunder, 7 Clank |

Files without a match, or whose lanes were taken, fill the free lanes
from 1; the rest wait in a spare list. The preview plays a file on a
click, moves it to another lane, or sends it back (X); a lane given
nothing keeps its pad. Read: WAV, AIFF, FLAC, Ogg and MP3, mono or
stereo, up to 600 s at 96 kHz.

**Kit files** (K load, Shift+K save) in
`~/.config/nirux-audio/nirudamb/kits/NAME.kit`, usable by any patch:

```text
# NIRUDAMB kit: eight PULSE pads (samples, names, edits)
name = "Night Kit"
pad1 = "/abs/path.wav"
pad1_rel = "relative/path.wav"      only when inside the kit's folder
pad1_name = "Own name"              only when set
pad1_edit = "40004000 001e0a05"     the two edit words, only when edited
pad1_file = "0000c350 9a3b11f2"     size and hash, when known
```

A kit whose absolute paths are gone uses the relative ones beside it.

**Missing samples.** A sample that does not load is named on the LCD and
marked red on its PULSE lane, the KIT page, FIND AGAIN and the channel's
info line. Each file is signed with its size and a hash of its first and
last 64 KiB (`PAD_SIZE`, `PAD_HASH`, `CHS_*`). FIND AGAIN (G; Shift+G
picks a folder to start in) looks, nearest first, in the old folder and
up to three above it, ~/Music, ~/Samples, ~/Audio, ~/Sounds, ~/Documents,
the NIRUSAMPLE library, NIRUDAMB's own folders and the home folder, at
most 60000 entries six folders deep, hidden folders left out: a file of
the same name (and size and hash when known) first, then any file with
the same size and hash. It runs on a worker thread.

**Collect** (Shift+C) copies every channel sample, pad (with its round
robin layers) and the Space IR into `FOLDER/samples/` (each file once; a
different file of the same name becomes `name 2.ext`) and points the
patch at them. With a set list open, each user patch it names is written
as `FOLDER/NAME.toml` with relative sample paths, and the set list is
rewritten with `./NAME.toml`, so the folder moves to another machine. Set
lists resolve relative references from their own folder.

**Audition.** A click on a pad (or 1 to 8, Space, Enter on KIT) plays it
at once through PULSE, transport stopped or not (the editor's note queue
to the audio thread).

**Pad edit.** START and END (0 to 100 %), REVERSE, FADE IN (0 to 510 ms)
and FADE OUT (0 to 1275 ms) on a waveform with markers to drag
(double-click: the whole file). Two data words per pad (`PAD_EDIT`):
start and one minus end as 16-bit fractions, then reverse, round robin
mode and the fades in 2 and 5 ms steps; all zero is the file as it is. The
loader bakes the edit into the sample the engine plays (and into every
patch of a set when it is built), so nothing is computed on the audio
thread; a cut inside a sound gets a 0.8 ms or 3 ms fade if none is set.

**Round robin.** Files named `kick_1`, `Kick-2`, `kick 03`, `snare_rr2`
or `hat-a` to `-h` in one folder are layers of one pad, up to eight, kept
in one buffer with a table of where each starts. Off, IN TURN, or RANDOM
(never the same layer twice running, the same order every time from the
seed). The engine picks the layer per hit (a slice of the pad's sample in
the kit's PULSE voice) without allocating.

**CHOP TO PULSE** (C). A looper's loop (its latest copy out of the
engine, see the loopers), any file or a recording of the input is cut at
its hits: about 5 ms frames, a hit where the level jumps at least
max(mean + (3 - 2.5 x sensitivity) x spread, 3 dB) over the frames
before, no quieter than 46 dB under the loudest and 60 ms after the last.
The start is always slice 1, the strongest hits fill the rest up to the
slice count (1 to 8). A slice ends at the next one, after 100 ms of quiet
or at 6 s, with 1 ms and 8 ms fades. Each can be heard in the dialog;
APPLY writes them to `~/.local/share/nirux-audio/nirudamb/chops/NAME
STAMP/NAME N.wav` and puts them on pads 1 to N. **FIELD** records the
input for 2, 4, 8, 15, 30 or 60 s at once (not while Resample records),
writes `chops/Field STAMP.wav` and opens it in the same dialog.

Keys on the KIT page (KEYS off): 1 to 8 pick and play, Up and Down pick,
Space or Enter play, F2 rename, A automatic name, R reverse, O round
robin, Tab and Shift+Tab pick an edit field, Left and Right change it
(Shift: fine), S sample, X or Delete clear, F folder as kit, K and Shift+K
load and save a kit, B NIRUBEAT kit, C chop, Shift+C collect, G and
Shift+G find.

### Ambience

A source (the tenth, after Input, so older values keep their meaning)
with its own engine slot, so it gets the whole channel for free: strip,
sends, FX slot, Evolve, scenes, RITUAL fades and notes, loopers, stems, a
crossfade on a source change and idle skipping; a texture is not
changed. Six layers, all synthesized from seeded slow random walks and
randomly timed events, never a loop, the same at any block size and for
the same seed. A key starts a layer; its tuned parts take the channel's
note (gliding about 0.3 s to a new one), so KEY, chords and REGISTER move
them.

| Layer | What it is | Character | Motion |
| --- | --- | --- | --- |
| Iron Wind | wind bands driving eight iron resonances | wind brightness and how much the metal sings | gusts |
| Far Engine | a hum on the note with a slightly detuned twin, its 2nd and 3rd, a far throbbing motor | overtones and brightness | how fast load and rotation wander |
| Tin Rain | drops striking eight tin resonances, hiss and a low roar | ring length and brightness | squalls |
| Shortwave | band noise that fades and flutters, a drifting whistle, faint tones on the note (octaves, fifth, twelfth), static | band brightness and how present the tones are | fade and drift speed |
| Deep Earth | rumble from 25 to 95 Hz, a sub an octave down, rare far cracks | weight and the cracks' edge | swell speed and crack rate |
| Cave Drip | plinks near the note's octaves, the cave answering on the note, low air | cave size (1 to 5.5 s ring) | drip rate |

Each sits 6 dB above the textures' median level (Cave Drip by its peaks).
DESCENT's factory mapping leaves ambience channels out of the closing
filters and brings the first one forward (+12 % of its fader's travel),
so the place comes up as the music goes down.

### REGISTER

A global transpose at note level, in `harmony::KeyRule::map`: with KEY
on, the key is put in the key first, then the register moves it (Octaves
exactly, Semitones snapped into the key again, Scale steps by degrees);
with KEY off a scale step counts as twelve semitones over the mode's
length. Then a note above CEILING folds down an octave until it is under
it and one below FLOOR folds up (the ceiling stays an octave above the
floor). Held keys and RITUAL's notes are voiced again when the register
moves, the notes both have keep sounding. PULSE's pitched voices take
the shift only (within 12.5 semitones), not the fold. The Input source,
the loopers, Resample and a Sample channel in Fixed mode are recorded
audio and are not moved.

Eight patch rows (MIDI learnable): Own (off: the app default), Register,
Unit, Ceiling, Floor, Ritual Sink, Sink On and Descent Register. RITUAL's
Sink lowers the register over the second half of a Fall or Tide arc (or
every arc), in key, by up to two octaves at the end; DESCENT Register
takes notes down in scale steps as DESCENT rises (with a little
hysteresis, so a note never flickers at a step). The RITUAL page shows
the register in force ("REGISTER -3 ST  C1 TO C4  APP", and NOW while
RITUAL or DESCENT moved it), LIVE the same line. G and Shift+G move it
on the RITUAL page (the first press with Own off copies the default into
the patch), U changes the unit.

**The app default** (SETUP: DEFAULT REGISTER) is kept in
`~/.config/nirux-audio/nirudamb/register.conf`, which the plugin reads
too (about once a second), so REAPER and the app play alike.
`NIRUDAMB_DEFAULTS=builtin` ignores the file (the gate and the tests use
the built-in default). A patch without its own register (every patch,
set list and project made before 0.23, and every factory patch) follows
it.

**Darker by default, from measurement.** An ignored test
(`tests_023_reg::factory_brightness_at_the_default`) renders every
factory patch with the loudness audit's chord and scenes and with a held
high hand (C4 E4 G4 C5 G5) and measures the notes played, the spectral
centroid above 150 Hz, the share above 2 kHz, below 120 Hz and from 120
to 400 Hz, and the loudness. Candidates for the default:

| Default | Chord centroid (median) | Hand centroid (median) | Hand above 2 kHz | Below 120 Hz | 120 to 400 Hz |
| --- | --- | --- | --- | --- | --- |
| 0.22 (none) | 551 Hz | 631 Hz | 4.2 % | 48 % | 29 % |
| -5 st, C4 and C1 | 499 Hz | 461 Hz | 2.4 % | 60 % | 23 % |
| -12 st, C4 and C1 | 487 Hz | 480 Hz | 2.5 % | 65 % | 22 % |
| -3 st, E4 and C1 | 492 Hz | 469 Hz | 2.8 % | 52 % | 27 % |
| **-3 st, C4 and C1, with the factory changes** | **492 Hz** | **449 Hz** | **1.1 %** | **52 %** | **27 %** |
| The same, all 57 patches of 0.23 | 493 Hz | 467 Hz | 1.1 % | 53 % | 26 % |

Lower than three semitones added only sub weight, not darkness, and the
low-mid share went down rather than up, so no low-mid tidy-up was
needed. The target window the test holds: chord centroid at most 900 Hz,
hand centroid at most 950 Hz and at most 12 % above 2 kHz, at most 86 %
below 120 Hz and 70 % from 120 to 400 Hz (Iron Lung and Live Input, made
for the low end, aside). Distant Signal, Whiteout and Live Opening were
over it and were darkened with Character and their filters; Iron Lung,
Pump Station, Night Shift, Rusted Psalter, Smoke Room Shuffle and
Precinct Tape were re-trimmed for loudness at the new default. Per patch:

Each cell is 0.22, then 0.23 at the default (the four Ambience patches,
marked *, are new: their first value is the same patch without a
register). Notes are the chord's median note, the other columns the
high hand and the loudness audit's render. Rust Gale Vigil, Drowned Relay
and Tin Roof Requiem were darkened with Character and their filters to
fit the window.

| Patch | Notes (median) | High hand centroid | Hand above 2 kHz | Below 120 Hz | 120 to 400 Hz | LUFS |
| --- | --- | --- | --- | --- | --- | --- |
| Init | C3 to A2 | 623 to 357 Hz | 3.0 % to 0.1 % | 74 % to 75 % | 21 % to 21 % | -19.1 to -18.8 |
| Blood Altar | G2 to E2 | 533 to 489 Hz | 1.8 % to 1.0 % | 52 % to 68 % | 19 % to 11 % | -15.2 to -16.0 |
| Bone Procession | C2 to A1 | 608 to 498 Hz | 3.1 % to 0.6 % | 60 % to 50 % | 12 % to 16 % | -19.1 to -19.6 |
| Ossuary Rite | G2 to E2 | 1031 to 783 Hz | 8.5 % to 2.2 % | 14 % to 26 % | 42 % to 39 % | -16.7 to -18.2 |
| Black Mass Drone | C2 to A1 | 485 to 467 Hz | 0.4 % to 0.2 % | 72 % to 83 % | 17 % to 10 % | -16.8 to -17.3 |
| Event Horizon | G2 to E2 | 361 to 293 Hz | 0.1 % to 0.0 % | 49 % to 65 % | 40 % to 24 % | -16.8 to -16.9 |
| Sunless Void | G2 to E2 | 259 to 267 Hz | 0.1 % to 0.2 % | 74 % to 72 % | 17 % to 19 % | -14.4 to -15.5 |
| Dead Satellite | G2 to E2 | 1038 to 514 Hz | 13.8 % to 0.1 % | 36 % to 33 % | 35 % to 37 % | -14.5 to -15.1 |
| Nebula Prayer | C3 to A2 | 805 to 686 Hz | 1.3 % to 0.1 % | 45 % to 56 % | 21 % to 15 % | -15.4 to -17.2 |
| Solar Wind | C3 to A2 | 630 to 420 Hz | 5.7 % to 1.3 % | 60 % to 59 % | 24 % to 28 % | -17.6 to -17.4 |
| Astral Tide | C3 to A2 | 873 to 489 Hz | 10.9 % to 2.6 % | 39 % to 46 % | 38 % to 31 % | -17.3 to -18.6 |
| Hall of Mirrors | C3 to A2 | 775 to 365 Hz | 3.4 % to 0.1 % | 55 % to 41 % | 31 % to 41 % | -16.1 to -16.2 |
| Rain on the Precinct | C3 to A2 | 380 to 378 Hz | 0.6 % to 0.6 % | 29 % to 58 % | 60 % to 26 % | -14.2 to -16.5 |
| Night Shift | C3 to A2 | 606 to 333 Hz | 5.6 % to 0.5 % | 44 % to 32 % | 43 % to 55 % | -15.7 to -15.4 |
| Smoke and Neon | C3 to A2 | 595 to 331 Hz | 3.4 % to 0.3 % | 42 % to 36 % | 47 % to 50 % | -15.2 to -14.9 |
| Foundry Hymn | G2 to E2 | 1305 to 804 Hz | 18.8 % to 2.1 % | 17 % to 41 % | 28 % to 26 % | -17.0 to -17.6 |
| Chain Gang | G2 to E2 | 399 to 347 Hz | 0.3 % to 0.1 % | 66 % to 68 % | 16 % to 14 % | -16.3 to -16.0 |
| Reactor Floor | G2 to E2 | 671 to 420 Hz | 4.5 % to 0.1 % | 57 % to 71 % | 26 % to 19 % | -17.1 to -17.0 |
| Pump Station | G2 to E2 | 323 to 297 Hz | 0.0 % to 0.0 % | 75 % to 83 % | 14 % to 11 % | -18.4 to -19.0 |
| Cistern Mass | C3 to A2 | 729 to 570 Hz | 4.7 % to 1.4 % | 22 % to 28 % | 29 % to 23 % | -16.7 to -17.0 |
| Vaulted Dark | C2 to E2 | 583 to 393 Hz | 5.3 % to 0.8 % | 52 % to 48 % | 38 % to 40 % | -15.4 to -15.2 |
| Crypt Choir | G2 to E2 | 794 to 612 Hz | 1.8 % to 1.9 % | 9 % to 25 % | 24 % to 16 % | -14.6 to -15.6 |
| Polar Station | C3 to A2 | 1025 to 622 Hz | 13.6 % to 4.1 % | 36 % to 53 % | 37 % to 27 % | -17.8 to -18.9 |
| Ice Shelf | C3 to A2 | 1341 to 510 Hz | 18.3 % to 4.3 % | 10 % to 12 % | 48 % to 49 % | -15.8 to -16.0 |
| Whiteout | C3 to A2 | 708 to 816 Hz | 6.0 % to 9.4 % | 33 % to 62 % | 32 % to 16 % | -15.5 to -15.0 |
| Live Opening | C3 to A2 | 1081 to 926 Hz | 2.8 % to 2.2 % | 54 % to 57 % | 15 % to 11 % | -20.1 to -20.6 |
| Live Descent | G2 to E2 | 631 to 402 Hz | 6.6 % to 1.1 % | 61 % to 44 % | 30 % to 45 % | -16.5 to -16.4 |
| Live Ritual Peak | G2 to E2 | 631 to 543 Hz | 2.5 % to 1.2 % | 59 % to 51 % | 15 % to 22 % | -16.5 to -17.4 |
| Live Afterglow | C3 to A2 | 765 to 629 Hz | 1.3 % to 0.1 % | 37 % to 46 % | 27 % to 30 % | -17.4 to -17.3 |
| Live Coda | C3 to A2 | 763 to 679 Hz | 1.4 % to 1.4 % | 18 % to 38 % | 15 % to 11 % | -17.6 to -18.0 |
| Live Input | G1 to A1 | 381 to 388 Hz | 0.5 % to 0.3 % | 63 % to 84 % | 9 % to 2 % | -22.1 to -21.7 |
| Live Resample | G2 to A2 | 643 to 401 Hz | 7.0 % to 1.2 % | 57 % to 38 % | 33 % to 49 % | -15.6 to -15.4 |
| Grain Reliquary | G2 to A2 | 701 to 593 Hz | 0.5 % to 0.6 % | 44 % to 59 % | 18 % to 10 % | -18.9 to -19.4 |
| Abyssal Psalm | G2 to E2 | 474 to 390 Hz | 1.1 % to 0.3 % | 19 % to 18 % | 67 % to 69 % | -16.1 to -15.8 |
| Iron Lung | G2 to E2 | 720 to 536 Hz | 0.1 % to 0.0 % | 93 % to 99 % | 6 % to 1 % | -21.0 to -17.0 |
| Throat of the Earth | G1 to A1 | 374 to 340 Hz | 0.1 % to 0.0 % | 22 % to 27 % | 67 % to 55 % | -16.5 to -16.7 |
| Backward Liturgy | G2 to E2 | 581 to 356 Hz | 5.5 % to 0.9 % | 53 % to 45 % | 29 % to 42 % | -16.9 to -16.1 |
| Frozen Hymn | G2 to E2 | 798 to 766 Hz | 0.2 % to 0.1 % | 51 % to 41 % | 11 % to 14 % | -16.4 to -19.5 |
| Ring of Saturn | G2 to E2 | 437 to 318 Hz | 0.8 % to 0.0 % | 70 % to 64 % | 28 % to 33 % | -17.2 to -18.3 |
| Folded Dark | G1 to A1 | 526 to 401 Hz | 1.8 % to 0.3 % | 72 % to 78 % | 18 % to 13 % | -17.4 to -17.5 |
| Rusted Psalter | G2 to E2 | 891 to 430 Hz | 6.3 % to 1.8 % | 52 % to 34 % | 35 % to 52 % | -15.5 to -15.1 |
| Distant Signal | C3 to A2 | 1160 to 797 Hz | 12.9 % to 5.4 % | 48 % to 24 % | 16 % to 30 % | -15.8 to -17.1 |
| Cathedral Breath | G2 to E2 | 586 to 449 Hz | 2.3 % to 0.9 % | 61 % to 52 % | 25 % to 31 % | -17.8 to -18.4 |
| Heartbeat Chamber | G2 to E2 | 225 to 220 Hz | 0.0 % to 0.0 % | 76 % to 74 % | 17 % to 18 % | -14.2 to -15.5 |
| Ritual Fire | G2 to E2 | 365 to 356 Hz | 0.5 % to 0.2 % | 69 % to 80 % | 18 % to 11 % | -16.6 to -17.4 |
| Procession of Bones | G2 to E2 | 758 to 574 Hz | 0.9 % to 0.8 % | 18 % to 30 % | 53 % to 46 % | -16.5 to -17.9 |
| Foundry Clock | G2 to E2 | 1670 to 904 Hz | 24.0 % to 2.7 % | 31 % to 51 % | 25 % to 23 % | -17.8 to -18.3 |
| Pressure Pump | G2 to E2 | 318 to 293 Hz | 0.0 % to 0.0 % | 77 % to 81 % | 15 % to 13 % | -17.7 to -18.3 |
| Precinct Tape | C3 to A2 | 333 to 368 Hz | 0.3 % to 0.7 % | 24 % to 53 % | 64 % to 29 % | -15.1 to -17.6 |
| Smoke Room Shuffle | C3 to A2 | 445 to 274 Hz | 0.2 % to 0.0 % | 44 % to 37 % | 49 % to 52 % | -15.5 to -15.1 |
| Distant Thunder | C3 to A2 | 763 to 569 Hz | 1.2 % to 0.0 % | 58 % to 60 % | 19 % to 17 % | -16.3 to -19.0 |
| Orbit Polymeter | C3 to A2 | 783 to 497 Hz | 8.0 % to 3.0 % | 40 % to 49 % | 38 % to 27 % | -14.8 to -16.5 |
| Ceremony of Ash | C2 to A1 | 511 to 484 Hz | 0.2 % to 0.1 % | 70 % to 76 % | 16 % to 13 % | -17.9 to -18.8 |
| Rust Gale Vigil * | C3 to A2 | 744 to 744 Hz | 0.9 % to 0.9 % | 49 % to 57 % | 15 % to 11 % | -17.3 to -17.4 |
| Drowned Relay * | C3 to A2 | 758 to 768 Hz | 0.4 % to 0.4 % | 63 % to 78 % | 13 % to 6 % | -18.1 to -18.0 |
| Tin Roof Requiem * | C3 to A2 | 996 to 883 Hz | 4.8 % to 3.3 % | 20 % to 17 % | 32 % to 31 % | -16.8 to -17.2 |
| Grotto of Echoes * | C3 to A2 | 476 to 350 Hz | 0.2 % to 0.0 % | 68 % to 71 % | 23 % to 21 % | -17.7 to -17.7 |

## PULSE, the rhythm channel

A seventh strip on MIX: a play light, the pattern and the beat in the bar,
a level fader, MUTE and PLAY. The plate opens the PULSE page.

**Voices**: frame drum, large ritual drum, low tom and taiko, bones and
sticks, chains and metal, sub heartbeat, industrial clank, and distant hit
and thunder. Each has four synthesized sounds or its own WAV (from the
NIRUSAMPLE library or any folder; it loads on the loader thread), and
tune, decay, tone, drive, pan, level, mute, a choke group (A, B, C: a hit
cuts the others of its group), velocity sensitivity and an FX send. IMPORT
KIT takes the samples of a NIRUBEAT kit for the eight voices (a kick goes
to the heartbeat, a gong to the thunder, and so on).

**Patterns**: eight patterns plus a variation and a fill per patch, 16
steps by default and up to 64, each voice with its own length
(polymeter), at 1/16, 1/8, 1/16 triplets or 1/32. A step has a velocity
(7 levels), a chance (100, 75, 50 or 25 %) and a ratchet (a flam, two or
three hits). Swing and Humanize (timing up to 12 ms late and velocity
spread, seeded, so a song plays the same every time). The patterns live
in the patch's data words (`params::PULSE_PAT_BASE`), not in parameters.

**Scenes**: each scene names its pattern (or none). A scene change takes
the new pattern at the next bar line; what rings goes on ringing, so
nothing clicks. Variation plays instead of the scene's pattern always,
every second or every fourth bar; Auto fill plays the fill on the last
bar of every 4, 8 or 16; FILL (the button, Shift+9, keyswitch 26 or a
pedal) plays it on the next bar once.

**The PULSE page**: the grid of 8 voices and 16 steps (four pages for 64).
Click a step to set or clear it, drag to paint, scroll on a step for its
velocity. The tools: STEP (on or off), VEL (the height in the cell is the
velocity, drag across to draw a curve), PROB and RATCHET (a click steps
through them). The voice names select a voice (and play it); M mutes it,
`-` and `+` (or the wheel) set its length. Beside the grid, the selected
voice: its sound, the knobs, the choke group and the sample. Below,
Level, Swing, Humanize, the sends, Variation, Auto fill and Notes. Every
action works with a left click, a drag or the wheel.

**PULSE FX** (its own page): drum bus saturation (tape or tube), an old
sampler (12 or 8 bits, 26, 22 or 11 kHz with the aliasing and its dull
filter), Crush (bitcrush and decimate), cassette Tape Wear (wow, flutter,
dropouts and dull highs, no crackle), Pump (lo-fi compressor), a resonant
filter with a sweep in time (1/32 to 16 bars), a short Room and Soften
(rounder attacks). One effect from the FX slot list for what the voices
send to it, and sends to the master delay and reverb (and through them
Shimmer, Space and Freeze).

**Live**: Play (the button, PLAY on the strip, Shift+8, keyswitch 25 or a
pedal); PULSE runs while the host's transport plays and follows its tempo
and song position (loops included). In the app it always runs, on the
app's own tempo, tap tempo or MIDI clock. Notes (Off, C0, C1, C2 or C3):
eight keys from there play the voices with velocity (those keys then do
not reach the channels). The app's routing has a PULSE column, the plugin's
MIDI page a PULSE row, and the pedal triggers PULSE RUN and PULSE FILL.

**Timing**: hits land on their sample: the clock works out each step's
sample from the song position inside each 64-sample chunk, and the chunk
is split at bar lines so a pattern change is exact. Tested at 60, 97.3,
128 and 174 BPM with blocks of 64, 256 and odd mixed sizes (the same hits
at every block size), across a tempo change and a jump backwards.
A step set ahead of the play position is heard in the same pass (the
bar is read again when the data changes), and a late swung or ratcheted
hit is kept across a change of resolution.

**Meter** (0.20): bars follow the host's time signature (CLAP tsig and
bar start, VST3 time signature and bar position) or the app's METER
setting on LIVE (4/4, 3/4, 5/4, 6/8, 7/8, 2/4, 12/8). Pattern changes,
variation and fill bars, sampler loop starts and Resample lengths fall on
those bar lines. A voice's own length still decides its loop, so in 3/4
a 16-step lane drifts across the bar lines; set 12 steps for one bar.

**Output** (0.20): Main, Main+Own or Own puts PULSE on the main out, its
own stereo out (the seventh aux port, "PULSE") or both. The LIVE page
shows the pattern and bar ("PULSE 3  BAR 2/4", VAR or FILL) or PULSE
STOPPED.

## Presets

30 patches, each with three or four stored scenes (written as changes in
the preset file, `scene2 = "c4_mute=Off darkness=60"`, and turned into the
data line by `cargo run -p nirudamb --example scenes -- presets/*.toml`):
Start (Init), Ritual (Blood Altar, Bone Procession, Ossuary Rite, Black
Mass Drone), Void (Event Horizon, Sunless Void, Dead Satellite), Cosmic
(Nebula Prayer, Solar Wind, Astral Tide, Hall of Mirrors), Noir (Rain on
the Precinct, Night Shift, Smoke and Neon), Industrial (Foundry Hymn, Chain
Gang, Reactor Floor, Pump Station), Cathedral (Cistern Mass, Vaulted Dark,
Crypt Choir), Arctic (Polar Station, Ice Shelf, Whiteout) and Live sets
(Live Opening, Live Descent, Live Ritual Peak, Live Afterglow, Live Coda:
an arc to play in order, each with scenes that build or fade). The rig
settings (keyswitch zone, MIDI channel, program change mode, tempo) are
not part of a patch.

0.19 added Live Input and Live Resample (Live sets), eleven Effects
patches built on the FX slot and the new master stages (Grain Reliquary,
Abyssal Psalm, Iron Lung, Throat of the Earth, Backward Liturgy, Frozen
Hymn, Ring of Saturn, Folded Dark, Rusted Psalter, Distant Signal,
Cathedral Breath) and ten Pulse patches with rhythm in their scenes:
Heartbeat Chamber, Ritual Fire, Procession of Bones, Foundry Clock,
Pressure Pump, Precinct Tape, Smoke Room Shuffle, Distant Thunder, Orbit
Polymeter and Ceremony of Ash (one drum, then the drums arrive, rise, break
and leave over eight scenes). Bone Procession, Chain Gang and Live Ritual
Peak got a quiet PULSE layer. A preset writes PULSE patterns as text
(`pulse1 = "res=1/16 v6=6..4............"`, one character a step: `.`
off, `1` to `7` velocity, `a` to `g` at 50 %, `A` to `G` a two-hit
ratchet) and `pulse_scenes = "- 1 1 2 2 1 - -"`; the scenes example turns
them into the data line. 53 patches in all, 57 with the four Ambience
patches of 0.23 (Rust Gale Vigil, Drowned Relay, Tin Roof Requiem and
Grotto of Echoes).

Since 0.20 a preset's scenes may set the 0.19 rows too
(`scene3 = "space_mix=50 c1_fx_amount=70"`): the Effects and Pulse
patches move FX amounts, Space Mix, Breath, Distance or the PULSE bus per
scene, modestly, and Frozen Hymn's scene 4 freezes the reverb. The
patches play at about the same loudness: the audit's render (a five note
chord for 30 s, scenes 1 to 4 every 7.5 s, PULSE playing, then the
release) measures -17 LUFS within 3.5 LU for every patch but Live Opening
and Live Input (meant to start quiet); the test
`factory_patches_sit_near_minus_17_lufs` (ignored in the normal run, CI
runs it alone) holds it there.

## Cost

All six channels playing a four-note chord with every strip and master
effect on: about 15 % of one othala core at 48 kHz (thread CPU time scaled
by the kit's reference workload; the test's ceiling is 25 %). One source
playing costs about 5 to 6 %, the master bus about 2.5 %. The audio gate
puts the default patch at about 9 % of an othala core (x240 about 19 %;
the heaviest patch, Ceremony of Ash with PULSE, about 14 %, x240 about 28 %;
NIRUDAMB has its own budget, 25 % and 35 %, as six instruments in one). PULSE adds about 1 % of a core while it plays (8 voices and its bus;
the budget line was not changed). A channel that is muted or silent for a quarter
of a second skips its engines. The default patch (three channels) costs
well under that. No latency.

The channel FX slot's Spectral Freeze (0.21) spreads each 2048-point frame
over the 512 samples after it, 10.7 ms later than before (the wet signal
already came 43 ms late): at 64-frame blocks Frozen Hymn's p99 block cost
went from about 24 to 42 % to 14.5 to 20 % of a block, the slot alone from
15.5 to 24 % to 3.6 to 5.2 %. RITUAL and KEY cost nothing measurable: a
few comparisons per 64 samples, and the fades are one multiply in the
channel's output loop.

The loopers, DESCENT and the gestures (0.22) leave the gate's numbers
where they were (default 9.15 %, Ceremony of Ash 14.25 % of an othala
core, against 9.24 % and 14.20 % in 0.21): a looper that is empty costs a
comparison per block, one that plays about a stereo filter and an
interpolated read per sample, and DESCENT a pass over at most eight
values per 64 samples while it is above 0.

0.23 (gate on othala, the same check as before): the default patch 9.10 %
of a core (9.15 % in 0.22), Ceremony of Ash 13.58 % (14.25 %), both within
the noise of a shared build host. An Ambience layer's engine costs 0.13 to
0.77 % of an othala core (Iron Wind 0.24, Far Engine 0.17, Tin Rain 0.77,
Shortwave 0.13, Deep Earth 0.13, Cave Drip 0.17 %), a channel playing one
with its strip and the master about 3.5 to 5.7 %, like the other sources.
REGISTER is a few integer steps per note, done when a note starts or the
register moves, never per sample. Pad edits, round robin layers and chops
are made by the loader; the engine picks a layer with one table lookup per
hit. A plugin keeping its loops copies 16384 frames per block at most into
a buffer the loader made, only every 20 seconds and while a loop changed.

## Tests

The 0.19.0 audit's findings (`tests_fix.rs`): every patch holds a chord
for 60 s without going quiet or non-finite, the shimmer loop pushed to 100
stays bounded and dies away, MIDI clock with jitter at buffers of 64, 256
and 1024 gives every step once within a millisecond (the 0.19.0 follow
fails the same check), Song Position Pointer and Continue, `--set` opens
the set's first patch, a keyboard unplugged lets its notes and pedal go,
KEYS notes end when the window loses the focus, and the key map's text
is clear of the buttons and readable.

The 0.19.1 audit's phase 2 (`tests_p2_a.rs` to `tests_p2_e.rs`): undo
and redo of every data edit and the host's dirty flag; scenes holding the
0.19 rows, their switch rule, mutes crossing over a morph and old scenes
leaving the rows to the patch; factory loudness within -17 LUFS plus or
minus 3.5 LU (ignored in the normal run, CI runs it alone); a step set
ahead heard in the same pass, time signatures and the host's bar start,
PULSE's own output, the LIVE page's PULSE line, late hits across a
resolution change, two editor clicks in one block and note-offs on a full
queue; no tick when Evolve lifts the Drive off zero, a room chosen before
it is made not leaving Space silent and rooms made in the background, a
host reset silencing at once; one app per user, own JACK overruns
counted, ADVANCED outputs, devices not heard shown OFF, a fresh start on
Init, the app's MIDI page as one routing view, small tiles showing the
whole editor, knob drags the same at every scale and the PULSE page
redrawing only what moves.

PULSE (`tests_pulse.rs`): hits on their sample at four tempos and three
block patterns and the same hits at each, a tempo change and a host
loop, nothing while the transport or PULSE is stopped, per-voice lengths
(3, 4 and 5 steps over 60), velocity, chance, ratchets and swing,
repeatable humanize, a scene change on the next bar and a scene without
rhythm, fill (asked and automatic), variation, the fill keyswitch, live
notes at their sample, every voice and sound finite and below full scale,
a WAV loaded off the audio thread and played without allocating, NIRUBEAT
kit import, fast pattern, scene, fill, effect and mute changes for 20 s
(no allocation, no click, everything rings out and goes idle), mute and
panic fade instead of cutting, the Pulse patches play, and the cost.

`cargo test -p nirudamb --release`: silence without notes, every source
and voice sounds and stays below full scale, the same sound at any block
size (64-sample control grid; the difference is below -80 dB), every rate
from 44.1 to 192 kHz at full drive stays finite and limited, key ranges,
gate, latch and one-shot, the sustain pedal, keyswitches, a scene morph
over one bar, program change, MIDI learn (kept across a patch change), the
channel filter, the channel outputs, panic, rapid patch and scene changes
(no allocation, no clicks, no gaps, no stuck notes), presets complete with
their scenes, level matched and distinct, the editor uses every parameter
without overlaps, the cost, the same tail at 48, 96 and 192 kHz, a bulk
parameter set keeping its values, and random settings and notes followed
by the defaults leaving no stuck note. `NIRUDAMB_LISTEN=dir cargo test -p
nirudamb --release listen` writes every voice and preset as WAV files.

The app was tested in a private PipeWire (null driver, no sound card), a
private X display and a virtual ALSA sequencer keyboard: notes, program
changes and keyswitches from the keyboard, the keyboard unplugged and
plugged in again (it reconnected), recording to WAV.

## Limits

* PULSE's patterns are not part of a scene's morph: a scene names a
  pattern, which starts on the next bar.
* Sources, voices, keys and play modes are patch settings, not stored per
  scene.
* Loading an old state into a running instance leaves the scene words
  beyond its length as they were (a fresh instance is clean).
* A window tile smaller than half the editor's size is cut off (the editor
  shrinks to fit down to 0.5).

* The sampler holds one sample per channel; a sample loads on the loader
  thread when it is chosen or when a set list is opened (a patch change
  then never waits).
* VST3 hosts see values the audio thread changed (a morph, a keyswitch)
  when they next read the parameter; CLAP hosts get them as events at once.
* The app's buffer size on PipeWire changes at the next start.
* Full screen is a request to the window manager (_NET_WM_STATE).
* After the audio gate's fuzz, NIRUDAMB rings out with its declared tail
  (released notes keep up to 60 s of release, the reverb up to about 20 s).
  The old warning (-31 dBFS 8 s later) was PULSE playing on with the gate's
  playing transport; the gate now listens with the transport stopped.
* A learn made on the audio thread reaches a VST3 host as a changed
  project when the host next calls in (with the editor closed there is no
  timer of our own); CLAP hosts get it at once.
* LV2 builds keep no data words (the wrapper has no state extension), so
  there is no dirty flag to raise there.
* The master Freeze still works its spectral frame in one block (the
  channel FX slot's Spectral Freeze spreads it).
* A plugin's project keeps a loop up to 12 MB of text (about 32 s of
  stereo noise); a loop that changes keeps changing after its last copy,
  so the project holds it as it was up to 20 s before the save. A host
  that sets a looper to Play or Overdub while it
  holds no loop gets that value back, and the looper stays silent and
  shows EMPTY until it records.
* A gesture moves its knob through the parameter, as a hand would: the
  host records it when it writes automation. The host's own automation
  of that knob counts as a hand: the gesture waits while it moves.

## Hardware controllers (0.30)

CC 70 to 77 on any channel move K1 to K8 (`niruaudio::hw`) with soft
takeover; the K tag sits on each of these controls in the editor, lit
while the knob moves it, with an arrow while the knob has to catch up. The
moves are parameter changes the host records.

K1 to K6 are the six channel levels, K7 Darkness and K8 Master. NIRUDAMB
has its own MIDI learn: a CC that learn holds (a learned slot, a learn in
progress, or a trigger word) stays with learn and the knob standard steps
aside for it (`hw_knob_taken`). The drone channels keep Bend Glide and the
Pad Channel off, so they sound as before. The app applies the knobs too,
after its routing table.
