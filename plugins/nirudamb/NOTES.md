# NIRUDAMB notes

NIRUDAMB ("niru dark ambient"), "DARK AMBIENT SCENE CONSOLE": an
instrument for building and playing a whole dark ambient piece from six
layered channels, in a DAW or as a standalone app on stage. Ritual and
industrial dark ambient, cosmic and psychedelic long-form ambient and noir
dark ambient, by genre character only: every sound is synthesized here (or
is your own sample), no artist's sounds, names or presets are copied, and
there is no vinyl crackle. CLAP and VST3 instrument (no LV2), main stereo
out plus six stereo channel outs, no latency. Editor 980 x 560 logical
pixels.

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (33 master rows, then 24 per channel; append only, each with a hover help line), the choice lists, what a scene stores and the data word layout |
| `src/channel.rs` | One channel: its source engines, notes and play modes, Evolve, the strip (filter, drive, tape, pan, level, mute, sends) and its meters |
| `src/texture.rs` | The six textures: wind, cistern, distant machinery, chains, deep rumble and breath |
| `src/sampler.rs` | The Sample source: a WAV played from the keys in six ways |
| `src/master.rs` | The master bus: delay (send A), reverb (send B), modulation, distortion, sweep, tremolo, tape, wow and flutter, hiss, Darkness, width and the limiter |
| `src/damb.rs` | The whole instrument on the audio thread: two cores of six channels, patches and scenes, keyswitches, MIDI learn, the block loop |
| `src/live.rs` | Patches, banks and set lists, and the loader thread that reads files and samples |
| `src/ui.rs` | The console: the MIX page, the scene and set list page, MIDI learn, the standalone app's LIVE and SETUP pages |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/bin/nirudamb.rs` | The standalone app |
| `examples/scenes.rs` | Writes the scenes of the factory presets into their data line |
| `src/tests.rs` | Engine, live and editor tests and a listening aid |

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
feedback and return, reverb size and return, mod and distortion. Sources,
voices, keys and play modes belong to the patch. Choosing a scene morphs
to it over Morph (cut, a beat to 32 bars, an S-curve): a channel the scene
unmutes comes in at the start, one it mutes goes at the end. A control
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
* **All Sound Off / All Notes Off** (CC 120, 123) work as panic.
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
  tempo and the song position.
* **LIVE page**: readable at a distance: the patch, its place in the set,
  the next one, the scene and morph, the tempo with a beat light, the six
  channels' levels and mutes, and big buttons for patch back and next,
  record, tap, panic and full screen. Keys: `[` `]` (or `,` `.`) patch, 1 to
  8 scene, T tap, P panic, F full screen.
* **Record**: the master out to a 32-bit float WAV in `~/Music/NIRUDAMB/`
  from a lock-free ring (a writer thread does the file I/O).
* **Session**: everything (patch, edits, scenes, set list, learned
  controllers) is saved every few seconds and on exit to
  `~/.config/nirux-audio/nirudamb/session.state` and restored at start;
  the app's own choices (output, buffer, MIDI input, clock) in `app.conf`.
* A dead output (a device unplugged) is opened again by itself.

```text
nirudamb [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
         [--buffer FRAMES] [--midi all|none|"Client: Port"]
         [--set FILE] [--record FILE.wav] [--list-devices] [--list-midi]
```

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

## Cost

All six channels playing a four-note chord with every strip and master
effect on: about 15 % of one othala core at 48 kHz (thread CPU time scaled
by the kit's reference workload; the test's ceiling is 25 %). One source
playing costs about 5 to 6 %, the master bus about 2.5 %. The audio gate
puts the default patch at about 9 % of an othala core (x240 about 19 %;
NIRUDAMB has its own budget, 25 % and 35 %, as six instruments in one). A channel that is muted or silent for a quarter
of a second skips its engines. The default patch (three channels) costs
well under that. No latency.

## Tests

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

* The sampler holds one sample per channel; a sample loads on the loader
  thread when it is chosen or when a set list is opened (a patch change
  then never waits).
* VST3 hosts see values the audio thread changed (a morph, a keyswitch)
  when they next read the parameter; CLAP hosts get them as events at once.
* The app's buffer size on PipeWire changes at the next start.
* Full screen is a request to the window manager (_NET_WM_STATE).
* The audio gate's fuzz check warns that the plugin is still about -50
  dBFS 8 seconds after random settings: the default reverb decays over
  12 seconds and a source keeps ringing with the release it was given (up
  to 60 seconds). Both are on purpose for dark ambient.
