# NIRUSAMPLE notes

NIRUSAMPLE, "SAMPLER": a sampler and granular instrument for field
recordings, ritual objects, scrap metal, voices and drones. CLAP and VST3
instrument (it loads files, so no LV2), built on the niruaudio kit. Editor
980 x 594 logical pixels on five pages: PLAY (the sampler), EDIT, EFFECTS,
RECORD and LIBRARY (0.9, see "The studio" below).

One strong sample slot (no layers). The owner loads a WAV and plays it in
one of three modes: Classic, Granular or Slice.

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (50 rows, append only) and the choice lists (append only) |
| `src/sample.rs` | `Sample` (host-rate audio, normalize gain, transient candidates, band-limited copies), loading, the waveform for the display, the mailbox and the loader thread |
| `src/wav.rs` | WAV reading, copied from NIRUNAM |
| `src/resample.rs` | Windowed-sinc offline resampler, copied from NIRUNAM (its host/model pair left out) |
| `src/engine.rs` | Voices, note handling, the three play modes, grains, slices |
| `src/dsp.rs` | Soft clip, ADSR, LFO, ladder and state-variable filters (copied from NIRUSYNTH, trimmed) |
| `src/fx.rs` | Drive, tape age, width and the dark reverb send (compact versions copied from NIRUSYNTH's effects) |
| `src/display.rs` | The waveform screen and its mouse handling |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/tests.rs` | Engine and plugin tests (see below) |
| `src/audio.rs` | `Audio` (planar channels at one rate) and `Job` (progress, cancel) for the studio |
| `src/decode.rs` | WAV, FLAC (claxon), Ogg Vorbis (lewton), MP3 (nanomp3), AIFF/AIFC; ffmpeg for the rest |
| `src/studio.rs` | The studio: the work with undo, the worker thread, the recorder, the work file, library actions, the registry |
| `src/ui.rs` | The EDIT, EFFECTS, RECORD and LIBRARY pages (drawing, mouse, help) |
| `src/edit.rs` | Edit operations (delete, crop, paste, fades, gain, normalize, DC, reverse, mono, zero crossings) |
| `src/analyze.rs` | Root note (YIN), tempo, loudness (BS.1770-4), best loop, loop crossfade, trim bounds |
| `src/repair.rs` | Spectral noise reduction, hum filter, de-clicker |
| `src/print/` | The printed effects: `tone.rs` (18) and `space.rs` (17) behind one interface in `mod.rs` |
| `src/player.rs` | The preview player on the audio thread |
| `src/peaks.rs` | Min and max per block at several sizes, for drawing long samples |
| `src/meta.rs` | 24-bit WAV writer with INFO, smpl and acid chunks; metadata reader |
| `src/library.rs` | The sample library: scan, filter, tags, save, rename, move, delete, the Music link |
| `src/capture.rs`, `src/json.rs` | PipeWire: `pw-dump` parsing (a small JSON parser) and `pw-record` capture |
| `src/tests_studio.rs` | Studio tests (recording, edits, work file, effects, repair, library, pages, fake PipeWire) |
| `examples/snap.rs` | Editor pictures with a generated demo sample |

## Loading samples

* `Widget::File` with library `samples` (`~/.local/share/nirux-audio/samples/`),
  extensions wav, flac, ogg, mp3 and aiff (0.9), with the kit's import of
  single files and zip archives.
  The path is text slot 0 (`sample`), saved with the project.
* 0.11: the field opens the kit's file browser (places, favourites, recent,
  filter, recursive search, length and rate columns, Auto preview through
  `decode_preview`, so every format above plays). A file loads where it is:
  slot 0 gets its absolute path; COPY TO LIBRARY is the old import. The
  browser starts in the folder used last (key `nirusample.0`). Pictures:
  `snap THEME OUT.png 1 browser` (a made-up collection of generated sounds;
  never the owner's files). `xtask hosttest` opens the browser in a private
  Xvfb, types a folder's path, loads a file by type-ahead and Enter, then
  another with two clicks, and checks the saved state.
* WAV: PCM 8, 16, 24 and 32 bit, float 32 and 64 bit, plain or
  WAVE_FORMAT_EXTENSIBLE, mono or stereo (more channels: the first two).
  Any rate: converted to the host rate on load (Kaiser windowed sinc, 64
  taps at the lower rate). At most 23 040 000 frames at the host rate
  (8 minutes at 48 kHz); longer files are trimmed and the LCD says so.
* A loader thread per instance watches `Shared::strings_gen`, reads,
  converts and analyses the file (normalize gain, 400 waveform bins,
  transient candidates) and posts the `Sample` in a mailbox (copied from
  NIRUNAM). The audio thread opens it with `try_lock`; voices still
  playing fade out over 10 ms first, then the sample is swapped and every
  voice stops. The replaced sample waits in the mailbox and the loader
  drops it: nothing is freed on the audio thread.
* Normalize (on by default) brings the sample's peak to -1 dBFS (at most
  +30 dB), so recordings at very different levels play alike.
* The LCD shows "7.0 s, 44.1 kHz stereo loaded" or the reason it failed.
* Short hits play as drums (NIRUDAW 1.7.0): a sample under 2 s loaded
  into a running instance (the file browser, a drop, a new path from the
  host) whose trigger is still the default KEYS and was never chosen by
  hand gets TRIGGER DRUM and Start 0 (`sample::auto_drum`): it plays at
  its own pitch on every key, so a hit on any key sounds at once (a kick
  on a key 17 semitones under the root played 0.37 times as fast, its
  peak 17 ms late). The sample an instance is made with (a project's, a
  preset's) keeps its trigger, so saved projects play as they did. A
  trigger changed while the instance runs counts as chosen: text slot
  `trigger_set` ("1", saved with the state; older states have none) keeps
  KEYS for people who pitch their hits on purpose.

## Play modes

All modes play the region between Start and End.

**Classic.** Pitched across the keyboard: the Root key plays the sample as
is, other keys transpose by equal-tempered semitones (plus Transpose, Fine,
bend, the LFO). Reads use 4-point cubic Hermite interpolation of the
sample, or of band-limited copies far above the root (see below). One-shot:
the voice plays the region once (with a 3 ms fade at the far end) and ends
even with the key held. Loop: from Start into the loop, then between Loop
In and Loop Out until the release ends. The seam is crossfaded with equal
power: over the last X samples before Loop Out the end fades out while the
material after Loop In fades in, then the read jumps to Loop In + X (X is
X-Fade times half the loop). No material before the loop is needed, so a
loop starting at 0 also works. Reverse plays from End backwards and loops
backwards the same way.

**Band-limited playback (0.6).** On load the loader thread also builds
five band-limited copies: each is the one before low-passed (a 97-tap
Kaiser-windowed sinc, flat to 0.2 of its rate, at least 80 dB down from
0.25) and decimated by two, so copy k sits at 1/2^k of the rate and
playing it 2^k times faster is alias free. They cost 0.97 x the sample's
memory and about 0.4 s of loader time per minute of stereo. Classic and
Slice choose per control slice (16 samples, so bends and the LFO follow):
the sample itself up to half an octave above the root (unchanged, and
downward), a blend that reaches the first copy at exactly an octave, and
from there within each octave the copy of that octave up to 0.4 of it and
the next copy from 0.6 on (blended between; the top of the sound stays at
14 kHz or more at 48 kHz). Each grain reads one copy, chosen when it
starts. Measured on a band-limited sawtooth at 201.3 Hz (energy away from
its harmonics, relative to all of it; old: plain cubic reads):

| Above the root | +5 | +9 | +12 | +14 | +17 | +19 | +21 | +24 | +28 | +31 | +36 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Old (dB) | -30 | -26 | -23 | -23 | -22 | -21 | -20 | -18 | -17 | -16 | -14 |
| Now (dB) | -30 | -32 | -65 | -47 | -29 | -33 | -32 | -63 | -27 | -30 | -62 |

Its harmonics above 8 kHz stay within 2.5 dB of an ideal sawtooth's. What
remains between octaves is Hermite imaging of each copy's top (as near the
root today); a 2x-oversampled pyramid would remove it at twice the memory.
Old projects play as before up to half an octave above the root and
downward; higher up they play cleaner (a fix, not a new sound).

**Granular.** Each voice has a playhead that starts at Position (a fraction
of the region) and moves at 1 / Stretch of real time (Stretch 8 plays the
region 8 times slower at the same pitch; below 1 it plays faster), wrapping
in the region; Reverse moves it backwards and plays grains backwards.
Freeze holds the playhead at Position (smoothed over 30 ms, so dragging P
or the LFO scans it). Grains start Density times per second (jittered by
25 %), each Size long with a Hann window, read from the playhead plus a
random offset of up to Spray, at the key's pitch plus a random Scatter (in
semitones), panned at random by Width. At most 24 grains per voice; the
level is scaled by 1 / sqrt(0.375 x overlap) so dense clouds do not grow
louder. Per slice the window is interpolated in a straight line (grains are
at least 240 samples long, the error stays under half a percent).

**Slice.** The region is cut into Slices equal parts, or (Slice by
Transient) at transients: up to Slices pieces, a cut wherever a hit rises
more than 30 - 0.27 x Sense dB (Sense 50: 16.5 dB) and at least 40 ms after
the last cut. Slice k plays on key C1 + k (MIDI 24 + k, with C4 = 60 as in
the rest of NIRUX AUDIO), at Transpose and Fine (not keyed), once through
with a 3 ms fade at its end. A slice retriggers itself.

Transient candidates are found on load: the level in 2.5 ms hops,
broadband and of the first difference (which leans to the highs, where
metal and wood stand out over a low drone); the rise of each over the
quietest of the three hops before; local peaks of the larger rise within
10 ms; hops more than 50 dB below the loudest are ignored. A candidate sits
at the first sample above a quarter of the hit's peak, minus 0.5 ms.
Changing Sense or Slices only filters the stored candidates (cheap, on the
audio thread, no allocation).

## Voices

* 20 physical voices; Voices (8, 12, 16) is the playing limit, the rest
  lets stolen voices fade out (4 ms) while the new note starts at once.
  Stealing: the quietest released voice first, else the oldest.
* Poly, Mono, Legato. Mono fades the old note out and starts the new one
  (gliding from the old pitch when Glide is set). Legato keeps the voice
  and its position and only glides the pitch while keys overlap (in Slice
  it behaves like Mono). Both return to a held key on release. Glide is
  constant time.
* Sustain pedal (CC 64), pitch bend with a range of 1 to 24 semitones
  (smoothed over 4 ms), choke and all notes off.
* Amp ADSR (exponential segments in f64, after NIRUSYNTH; attack at least
  1 ms against clicks), up to 20 s attack and decay and 30 s release.
  Velocity: gain = 1 - s + s x velocity^2.
* Filter per voice (stereo): Off, Ladder (zero-delay-feedback four-pole
  with saturated feedback), Low, Band, High (state-variable). Cutoff moves
  with its own AD envelope (Env, up to +-5 octaves), Key tracking (from C4)
  and the LFO. Coefficients are updated every 16 samples.
* One global LFO (Sine, Triangle, S&H, Smooth) to pitch (100 % = 1 octave,
  squared curve), cutoff (100 % = 3 octaves) and grain position (100 % =
  a quarter of the region).

## Character

Drive (NIRUTAPE's warm curve at 2x oversampling), Age (tape wear: tone
loss, hiss and crackle that follow the signal, dropouts, wow and flutter),
Width (mid/side; also spreads grains), a dark reverb send (an 8-line
Hadamard feedback network with a dark loop filter: Reverb is the send
level, the dry signal stays at full level, Size and Decay), Output, and a
soft ceiling at -0.2 dBFS. All copied from NIRUSYNTH (which condensed
NIRUTAPE and NIRUVERB).

## Display

The waveform (min and max per bin of both channels, scaled to the peak),
dimmed outside Start and End, the loop region shaded, slice lines with
numbers, flags at the bottom of each marker (S, E, L, L, P) and a pale line
with a small triangle for each sounding voice. Drag a flag to move it
(Start stays before End, loop points and Position stay inside); in
Granular a click away from the flags moves Position there. The markers
are parameters, so they are automatable, saved and undoable, and the host
records the drag as one gesture.

1.7.0 (NIRUDAW timing): a drag begun with `Shift` moves the marker at 1/8
speed from where it is (one pixel of an 816 pixel wide screen is 0.3 ms of
a 258 ms kick; fine, it is 0.04 ms), and while S is dragged a readout
next to it says where it is in ms ("S 3.2 MS"). **TRIM** (top left, next
to the hint) puts Start where the sound starts: the first frame over
-30 dB of the peak, less 0.2 ms so the transient stays (`sample::trim_point`,
worked out on load into scope slot `S_TRIM`); the drum one-shot hint does
the same as part of its settings. The hint "SHORT HIT: CLICK FOR DRUM
ONE-SHOT" now shows for any short sample on the KEYS trigger (Classic),
unless KEYS was chosen by hand.

The still part of the screen is kept as pixels (keyed by everything it
shows); while only the playheads move, a frame pastes it back and draws
the lines. A moving frame takes about 0.15 ms (snap tool, 1x).

## Presets

Parameters only (presets cannot ship samples): every preset works on
whatever is loaded. Good pairings:

| Preset | Category | Load |
| --- | --- | --- |
| Init | Start | anything |
| Field Drone | Drones | wind, rain, traffic, machine rooms, forest at night |
| Glacier Grains | Drones | ice, water, creaking wood, long bowed tones |
| Bowed Metal | Drones | struck or scraped metal, bells, cymbals |
| Chant Pad | Pads | a held sung or hummed note, throat singing, a bowed string |
| Infinite Bell | Pads | a single bell, bowl or gong strike (set the loop in its ring) |
| Stretched Voice | Voices | speech, prayers, radio voices |
| Distant Choir | Voices | choirs, crowds, layered voices |
| Reverse Ghost | Atmospheres | piano notes, guitar chords, voices, bells |
| Tape Loop | Atmospheres | a phrase or chord with a steady middle |
| Granular Storm | Atmospheres | noise, rain, gravel, breaking glass, debris |
| Scrap Metal Keys | Slices | a recording of hits on metal, one hit per key |
| Ritual Objects | Slices | bowls, bones, rattles, drums, wood |
| Rust Rhythm | Slices | any drum loop or rhythmic recording, 16 equal pieces |
| Sub Rumble | Drones | anything: two octaves down, looped and darkened (0.6) |
| Frozen Breath | Drones | breath, a voice, a cymbal: one instant as a buzzing hold (0.6) |
| Noir Keys | Keys | a piano, guitar or vibraphone note: smoky lofi keys (0.6) |
| Haunted Music Box | Keys | a bell, glockenspiel or bright pluck, an octave up (0.6) |
| Throat of the Earth | Voices | a sung, chanted or growled voice, an octave down (0.6) |
| Litany Loop | Voices | chant, a drone or a held word: a tight backwards loop (0.6) |
| Cavern Drip | Atmospheres | water, glass, bells: sparse drips in a huge cave (0.6) |
| Furnace Hits | Slices | metal, drums, objects: a fifth lower, crushed hot (0.6) |

Measured with a struck-metal-over-drone test recording (the loudest half
second of a three-note chord): every preset between -20 and -12 dB RMS,
peaks below -0.2 dBFS.

## Tests

`cargo test -p nirusample --release` (the tests run one at a time):

* WAV files in 16, 24, 32 bit and float, mono and stereo, at 44.1, 48 and
  96 kHz load at the host rate with their pitch and level; broken and
  missing files fail cleanly; the resampler keeps a tone and removes
  what is above the new Nyquist frequency.
* The loader thread loads a file, the plugin plays it, a broken file
  replaces it (voices fade, state "failed").
* Classic pitch per key from the root (within 0.2 %), transpose, fine and
  bend; a 44.1 kHz file plays at the right pitch at 48 kHz.
* Band-limited playback: the aliasing table above (whole octaves below
  -55 dB, everything above +12 at least 6 dB better than before), the highs
  kept, building the copies of a minute of stereo in under 6 s.
* Loops: a seam with very different values plays without a step larger
  than the tone's own (forward and reverse), and clicks without X-Fade.
* Reverse plays a ramp downwards; one-shots end and free the voice.
* Equal slices land on C1 upward with the right content and end; keys
  outside the slices are silent.
* Transients of a synthetic hit sequence are found within 3 ms; more
  Sense finds more hits over a drone; each key starts its hit.
* Granular stretch 8 keeps 440 Hz (and follows the key); the playhead
  moves at 1/8 speed; the sound has no gaps.
* Freeze holds a sweep at the frozen spot; unfrozen it moves on.
* Envelopes (attack, release, voice freed), velocity, the voice limit,
  Mono and Legato with glide and the return to a held key.
* No stuck notes: random notes, releases and pedal in every mode and voice
  mode end silent; choke and all notes off stop at once.
* Silence in gives silence out; no sample, no sound.
* 44.1 to 192 kHz with every parameter at its minimum, maximum or mixed:
  finite and within +-1.
* Dragging the markers in the display.
* Presets parse with known keys, are unique and play at a sensible level.
* The editor uses every parameter, nothing overlaps, every parameter has
  a short help line.
* Cost (best of three rounds, thread CPU time): 8 voices granular with 15
  grains each (Size 250 ms, Density 60), Ladder filter, LFO, drive, age and
  reverb: about 6.5 % of one core at 48 kHz on an i7-1165G7 (limit 8.5 %);
  8 looping Classic voices with the same effects: about 3 %. The grains
  are most of it: each grain sample costs one cubic read per channel.
  At the extreme (24 grains per voice, 192 in all) expect roughly 10 %.

## Pictures

```
cargo run -p nirusample --release --example snap -- THEME OUT.png [SCALE] [presets|-] [empty]
```

A generated demo sample (seven seconds of struck metal over a low drone)
is written to a temporary library and loaded; three notes play so the
playheads show. `NIRUAUDIO_SNAP_PRESET=N` picks the preset (default 1,
Field Drone; 18 is Scrap Metal Keys).

## Limits and ideas

* One sample slot; layers were left out to keep the instrument simple.
* Between whole octaves far above the root some Hermite imaging of the
  band-limited copies remains (about -30 dB on a sawtooth, see above).
* Desktop and application recording need PipeWire's `pw-record` and
  `pw-dump`; they were tested with fake tools only (no PipeWire on the
  build host).
* Pitch detection gives the periodicity for bells and other inharmonic
  sounds (not always the heard strike tone); tempo detection folds into
  70 to 180 BPM.
* Loading a long file at another rate takes a few seconds on the loader
  thread, during which the old sample keeps playing.

## The studio (0.9)

### Pages

The kit's tabs (`EditorSpec::pages`) switch between PLAY (the sampler as
before, 34 px lower) and four pages that are each one display the plugin
draws (`ui.rs`). A page is a list of items (buttons, knobs, text, the
waveform, list rows) built from the studio's state; drawing, the mouse
and the hover help walk the same list. Buttons, lamps and knobs are the
kit's own (`niruaudio::gui::editor::{button, lamp, knob}`), so the pages
follow the theme. The editor tools' settings (fade curve, gain, levels,
repair and effect settings) are the studio's, not host parameters: the
parameter table is unchanged (50 rows) and projects sound the same.

### The work, undo and the work file

The studio keeps the sample being edited as `Audio` at the host rate.
Every file the loader loads (and the built-in sound) becomes the work.
Edits run on the studio's worker thread; each result replaces the work,
the old audio becomes an undo step (at most 40 steps or 1 GB) and the new
audio goes to the engine through the loader's mailbox, so the keys play
it at once in every mode. The original file is never written.

About a second after the last edit the worker writes the work to
`~/.local/share/nirux-audio/nirusample/edits/<name> <date time>.wav`
(32-bit float, one file per instance life) and points text slot 0 at it,
so a saved project reopens with the edit; slot 1 remembers the original.
The loader skips a path the studio set itself. SAVE on LIBRARY points the
project at the saved library file instead. Old work files are not deleted
automatically (a saved project may use one); the folder can be emptied by
hand when no project needs it.

Text slots (append only): sample, original, save_name, save_tags, search,
rename, entry_tags.

### Recording

* Track input: NIRUSAMPLE has an audio input since 0.9
  (`Plugin::instrument_input`); the audio thread copies it into a lock-free
  ring while recording (no allocation, no lock) and measures its peak for
  the meter while the RECORD page is open. MONITOR adds the input to the
  output (off by default). In REAPER: arm the track, choose the input and
  turn on record monitoring.
* Desktop and one application: the worker runs
  `pw-record --rate R --channels 2 --format f32 --raw --media-category
  Capture -P "{ node.name=nirusample-capture ... }" --target X -` and reads
  raw float frames from its standard output. Desktop: the default sink's
  monitor (`stream.capture.sink=true`, target the default sink from
  `pw-dump`'s metadata). One application: target the application's
  `Stream/Output/Audio` node by its serial, listed from `pw-dump` (our own
  capture and other recorders left out). No routing in REAPER is needed.
  Missing tools give "PipeWire tools not found: install pipewire (pw-dump,
  pw-record)". Hosts checked (2026-11-29): othala and niruxwork (Debian 13,
  pipewire 1.4.2, package pipewire-bin) and void (pipewire 1.6.12, package
  pipewire) all have both tools.
* Threshold start keeps 100 ms before the first sample above the level.
  The take is stereo, or mono when both sides are equal; at most
  `MAX_FRAMES` (8 minutes at 48 kHz); the clip lamp lights at 0 dBFS. When
  it stops, the take becomes the work and the EDIT page opens.
* The host is kept from letting the plugin sleep while it records or
  previews (`Plugin::busy`), and a CLAP host that let it sleep is asked to
  process again (`Shared::wake`).

### Editing

Selections snap to zero crossings (within 10 ms) when SNAP ZERO is on.
With no selection the tools act on the whole sample (fades, cut, delete,
crop, silence and learn need a selection). Auto trim keeps 2 ms before and
4 ms after the parts above the Trim level. Loudness uses BS.1770-4
integrated loudness and holds the gain back so the peak stays at -0.1
dBFS. DC removal subtracts the mean and runs an 8 Hz high-pass forward and
backward. DETECT ROOT runs YIN over the loudest steady frames; SET ROOT
sets Root and Fine on PLAY. DETECT TEMPO scores the onset envelope's
autocorrelation from 60 to 200 BPM and snaps loops to whole beats. FIND
LOOP compares 30 ms before candidate ends and starts (upward zero
crossings, coarse to fine); CROSSFADE bakes an equal-power crossfade before
the loop end; USE LOOP sets Loop In, Loop Out and Loop on PLAY.

Repair (each part switched on or off, applied in the order clicks, hum,
noise): the de-clicker finds outliers of an AR(20) prediction error and
rebuilds them by least-squares AR interpolation (up to 2 ms); the hum
filter notches 50 or 60 Hz (or what it finds) and its harmonics forward
and backward; noise reduction uses the profile LEARNed from a noise-only
selection, an STFT (2048 at 48 kHz, hop 512) with smoothed gains against
musical noise. PREVIEW plays up to 20 s of the result without applying it.

### Printed effects

35 effects in `print/` behind one interface (`Effect`: name, group, help,
up to six knobs, tail, `render(values, input, job)`). PREVIEW renders up to
20 s of the selection on the worker and plays it; PRINT reuses the preview
when it covered the whole selection with the same settings, otherwise
renders it. Effects with a tail (reverbs, delays, resonator) add their
tail to the audio after the selection (the sample grows at the end);
length-changing effects (time stretch, varispeed, granular freeze, reverse
reverb) replace the selection. Inside the sample the printed part is
crossfaded with the untouched audio over 3 ms at its edges. The page's
MIX knob shows for effects without a Mix of their own. Convolution uses an
impulse response from NIRUSPACE's library (`~/.local/share/nirux-audio/ir/`)
or a built-in dark hall.

Render times for one minute of stereo at 48 kHz in release: most effects
0.02 to 0.8 s, pitch shift 1.4 s (up to 2.9 s at the extremes).

### Library

`~/.local/share/nirux-audio/samples/<Category>/<name>.wav`, the kit's
library folder for NIRUSAMPLE, so the File widget's import lands there too.
SAVE writes 24-bit PCM (plain rounding, no dither) with LIST/INFO (INAM
name, IGNR category, IKEY tags, ISFT NIRUSAMPLE), `smpl` (unity note, pitch
fraction, one loop) and `acid` (root, beats, tempo) before the data, and
creates `~/Music/NIRUX Samples` as a link to the library when the music
folder exists and nothing has that name. LOAD (or a double click) sets the
sample and applies the file's root (Root and Fine), loop and tempo; a file
picked with the Sample button on PLAY gets them when the editor is open.
No source or licence fields (owner decision).

### PLAY and LOOP on every page (0.10)

Display `ui::ID_TRANSPORT` next to the tabs, on every page: PLAY plays the
work (the loaded or edited sample) from start to end at its root, or the
selection when the EDIT page shows one, through the preview player
(`Studio::play_range`, the same clip path as EDIT's PLAY, which stays);
while it plays the button is STOP. LOOP (`State::loop_all`) makes it loop
until STOP. The plugin reports itself busy while it plays, so the host
keeps calling it. File menus preview with `Plugin::decode_preview`, which
NIRUSAMPLE gives its own decoders (FLAC, Ogg, MP3, AIFF, ffmpeg).

### Decoders

| Format | Crate | Licence |
| --- | --- | --- |
| WAV | own (`wav.rs`) | MIT |
| FLAC | claxon 0.4.3 | Apache-2.0 |
| Ogg Vorbis | lewton 0.10.2, ogg 0.8.0 | MIT or Apache-2.0, BSD-3-Clause |
| MP3 | nanomp3 0.1.1 (a port of minimp3; 0.2 needs Rust 1.89) | MIT or Apache-2.0 |
| AIFF, AIFC | own (`decode.rs`) | MIT |
| others | `ffmpeg` and `ffprobe` on PATH, when installed | (a separate program) |

Transitive: byteorder (Unlicense or MIT), tinyvec (Zlib, Apache-2.0 or MIT).
Test files in `testdata/` are made with ffmpeg (the commands are in the
tests).

### Studio tests

`tests_studio.rs` (in a private data home): the track input recorded
exactly and kept from the output without monitoring; the threshold start
with its pre-roll and a mono take; monitoring; an edit that plays on a key
at once, undo and redo; the work file a new instance reopens with, and no
reload of the studio's own file; preview and print with a tail and every
effect on a short piece; noise learned and reduced; the library round
trip (24-bit file, category folder, root, fine, loop, tags) and LOAD
applying them; every page drawn and every button clicked, with help on
every control; one application recorded through fake `pw-dump` and
`pw-record` scripts, and the message when the tools are missing. Each
module has its own unit tests (edits, effects, repair, analysis, decoders,
WAV metadata, library, JSON, PipeWire parsing and the capture plumbing).

Pictures of the pages: `NIRUAUDIO_SNAP_PAGE=1..4` with the snap tool (run
it with a temporary `HOME` and `XDG_DATA_HOME`: page 4 writes demo entries
into the library).

## MULTI: instrument packs

Code in `src/multi/`:

* `pack.rs` reads a pack folder into a `PackDesc`: SFZ first (the
  shared `niruaudio::sfz` reader, as NIRUDRUMS), else spec names
  (`NAME_NOTE[_vL][_rrT]`, parsed from the end), else loose names (the
  last note word in the name). Key ranges reach halfway to the
  neighbouring sampled notes (a tie goes to the higher one), the ends to 0
  and 127; layers split velocity 1..127 evenly. Articulation folders sort
  naturally and show without a leading number. `pack.toml` is read by a
  small TOML reader (strings, numbers, booleans, arrays over lines and the
  `[loops]` table); unknown values give a warning, never a failure.
* `inst.rs` builds the instrument at the host rate: unique files, a
  resampler per source rate (the shared polyphase sinc), the loops, the
  heads and the key maps. Up to `FULL_LIMIT` (512 MB as f32) everything is
  in RAM; above it the heads take `HEAD_BUDGET` (256 MB) at 0.15 to 0.5 s
  each, plus everything up to the loop end of looped samples (a loop is
  always played from RAM), and the rest streams through the shared
  `niruaudio::stream` pool (64 slots, 3 chunks of 4096 frames each). The
  streamer thread fills it; the audio thread only reads chunks it owns and
  hands them back. `select` picks the zones of a note without allocating.
* `autoloop.rs`: the automatic sustain loop. RMS envelope in 50 ms hops,
  smoothed over 1 s (a slow LFO does not count); the attack ends where it
  comes within 3 dB of its peak; the decay starts where it never again
  comes within 2.5 dB of it (a file whose last 50 ms are within 12 dB of
  the peak "ends loud" and has no decay). The loop runs from 0.25 s after
  the attack to 0.5 s before the decay (0.1 s before the end of a loud
  file), at least 1.5 s where the file allows; `analyze::find_loop` puts
  both ends on upward zero crossings whose 30 ms before them match best,
  with a minimum length of 70 % of that span. The crossfade is a quarter
  of the loop, 100 to 500 ms. The result is cached per file in
  `$XDG_CACHE_HOME/nirux-audio/nirusample-loops/` keyed by path, size and
  modification time.
* `LoopCell` (per sample, atomics) is the loop the audio thread plays:
  auto, from the file, set by hand or off. The editor writes it at once
  and saves the changes in the `loops` text slot (`path<TAB>off` or
  `path<TAB>start<TAB>end<TAB>xfade`, seconds); the loader applies the
  slot again after every load and every slot change.
* The loop seam: the frames before the loop end fade (equal power) into
  the frames before the loop start, then the read jumps back by the loop
  length, so the sound is continuous at both ends of the crossfade.
* Freeze: when a held note reaches its loop start, a cloud of 200 ms
  sine-windowed grains (half overlapping, at most 3) takes over in 0.2 s;
  their start scans the loop region at a quarter of real time, back and
  forth, with 15 ms of spray. Release behaves as with the loop.
* Note-off: a Held zone released inside its loop keeps looping (or
  freezing) under the amp release; released before the loop start it plays
  on into the file's own tail. File ends get a 15 ms fade.
* `mod.rs`: the loader thread (watches the text slots `pack`, `pack_abs`,
  `loops`), the mailbox to the audio thread, the `View` and `Status` the
  editor reads, and the settings a pack brings when it is chosen (mode,
  articulation 1, release, glide and mono, sustain). A pack picked by path
  (an absolute path in `pack` that differs from `pack_abs`) counts as
  chosen; a project that opens keeps its own settings. A missing pack is
  looked for again every 2 s.
* `home.rs`: the instrument home and `instruments.toml`, the browser's
  scan, and the relative and absolute paths a project keeps.
* `page.rs`: the PACKS page and the PLAY display in Multi mode.

Offline renders wait for the pack loader and, before every block, for the
stream chunks the voices want. Measured on urdr: 16 streamed stereo notes
cost 0.27 % of a core per voice; no allocation while playing a streamed
pack (Loop and Freeze, the mod wheel, releases).

## Drum pieces: layered drum packs (NIRU-DS layered drum pack v1)

A layered drum pack (`docs/DRUMPACK.md`: `GROUP_Name[_Variant][_Art]_vN_rrN`
files in group folders, kit maps as CSV or SFZ) is played one drum at a
time: a **piece** (`KICK_BlackEarth`, `SNARE_FrozenLake_RAW`, `HAT` with
every hi-hat articulation, `RIDE` with bow, bell and edge) is one sound on
one channel with all its velocity layers and round robins. Old one-sample
packs, single samples, MULTI instruments and the synths are unchanged.

Code: `src/multi/drumpack.rs` (names, pieces, kit maps, pack.toml, the
check) and the drum path of `inst.rs` and `engine.rs`.

* Names are read from the end: `_rrN` and `_vN` (either may be missing,
  in any order), then an articulation word of the group's table, then
  all-capital words as the variant, the rest is the name. Group and
  articulation words come from one keyword table (`GROUPS`); an unknown
  group is a plain layered piece. Nothing in the code knows a pack.
* `read` walks the pack (pieces up to four folders deep, add-on folders
  with a folder per piece), groups the files into pieces, finds kit maps
  (`.sfz`, `.csv`) in the top folder and its folders, and reads
  `pack.toml` (`[drums]`, `[piece.ID]`). CSV maps need a key column and a
  name column whatever they are called (`MIDI,Instrument,Version,Layers,RR`,
  `MIDI,Ride`).
* `piece_desc` turns a piece into zones (one art, one zone per file and
  key, one-shot, no key tracking) and a `DrumDesc` (articulations and
  their keys, openness, closes or rings, cymbal, crossfade, velocity
  amount, round robin order, choke time). `sfz_piece` does the same from
  keys of a kit SFZ exactly as the SFZ has them (`sfz:FROST.sfz:42,44,46`,
  `42>46` plays the SFZ's 42 on 46); NIRUDAW's KIT TO TRACKS uses it.
* The text slots `piece` and `piece_map` (`Closed=42,Open=46+47`, `=36`)
  name the piece and its keys; the pack slots as for MULTI.
* Playing (`Engine::start_drum`, no allocation): the key gives the
  articulation (`Drum::key_art`), the velocity curve (`vel_curve`, an
  exponent) and the layer (`Inst::select_drum`, an equal power crossfade
  over `layer_xfade` velocity steps across a boundary); the round robin is
  random and never the last take (an xorshift per engine, so a render is
  repeatable) or in turn (`rr_mode` Cycle, per key, as NIRUDRUMS). The
  level is `v^(2 * Velocity)` as NIRUDRUMS' `amp_veltrack`. Note offs do
  nothing; at most 4 voices per articulation (6 for cymbals), the oldest
  fades in 30 ms.
* Chokes: a closing hi-hat articulation fades the ringing ones, an SFZ
  `group`/`off_by` its group (over its release, at least 30 ms); CC4 with
  `hat_cc4` on picks the articulation by openness and a pedal closing
  below 15 % chokes a ringing hat (35 ms); channel aftertouch over 0.5
  chokes cymbals (50 ms), poly aftertouch the cymbal on that key.
* PACKS page: layered drum packs from the instrument folders and from
  `~/Music/Drum-machines/NIRU Drum Samples` and `~/Music/Drum-machines`
  open to a list of their pieces (a click opens, a double click loads);
  the PLAYING panel shows the articulations and their keys, X-FADE,
  CURVE, RR RANDOM / IN TURN and CC4 HAT; the LAYERS panel the velocity
  ranges and round robins of each articulation. A chosen piece brings
  its settings (Velocity from the pack or the kit SFZ, crossfade, round
  robin order, 16 voices, no envelope).
* Parameters appended: `layer_xfade` (0 to 24), `vel_curve` (-100 to
  100), `rr_mode` (Random, Cycle), `hat_cc4`.
* Memory: a piece loads only its own files (a 600-file pack is never
  loaded whole); big pieces stream as MULTI does.
* Tests: `tests_drums.rs`, four generated packs (one shaped like the
  owner's first layered pack, a minimal one with two layers and no round
  robins, an odd one with FLAC, unknown groups and a pack.toml, an add-on
  folder with its own CSV and SFZ maps) and an old one-sample pack that
  must not be read as layered: names, pieces, ranges, kit maps, layers
  and crossfade, round robins, chokes, CC4, aftertouch, SFZ pieces, no
  allocation while a streamed piece plays, and a piece chosen through the
  plugin.

## INSTRUMENT: sample my instrument (1.19)

The INSTRUMENT page (`ownsample/`) records a real instrument into a
NIRU-INST pack and loads it in MULTI.

* `mod.rs`: the plan (kind PERCUSSION, PITCHED, DRONE / TEXTURE; zones or
  a note range and step; 1 to 5 velocity layers and round robins; the
  cells in order row, layer, round robin) and the session (the audio of
  every pass, each cell's hit, the next cell, REDO, SORT BY LEVEL).
* `onset.rs`: a streaming detector on 1 ms blocks. A 12 ms max-hold
  envelope (a low note's ripple is no onset) on two tracks, plain and
  pre-emphasised (`x[n] - 0.9 x[n-1]`, so a second hit on a drum that
  still rings shows), each with its own floor (the 25th percentile of the
  first 20 ms, falling at once, creeping up 3 dB/s). Hits: 18 dB over the
  floor and 5 dB over the envelope of 5 ms ago, 60 ms apart at least.
  Notes: 18 dB over the floor after 120 ms of quiet, placed where the
  signal left the floor.
* `process.rs`: the noise floor (10th percentile of 20 ms RMS), the
  attack (the first sample over the floor + 12 dB or 3 % of the peak),
  2 ms pre-roll with a fade in, the tail end (10 ms RMS within 4 dB of the
  floor for 50 ms) with a cosine fade of 10 % of the tail (5 to 200 ms),
  one pack gain (the loudest hit at -1 dBFS, at most +30 dB), DENOISE
  (`repair`, 10 dB, learnt from the quiet between the hits), pitch names
  by `analyze::detect_pitch` (a median vote per row) and loops by
  `multi::autoloop::find`, scored by `loop_quality` (the correlation of
  20 ms before the loop end and after its start).
* `write.rs`: the pack in the instrument home (`NAME`, `NAME-2` when the
  name is taken; a folder is only rewritten when it has the `.ownsample`
  marker), 24-bit 48 kHz WAV named `NAME_NOTE_vN_rrN.wav` (no `_v` or
  `_rr` when there is only one) with root and loop in the smpl chunk,
  `pack.toml` with `kind` and `zones`, and for percussion an SFZ
  (one-shot, velocity ranges, `seq_length` round robins). `check_pack`
  checks names, format, channels, attacks and that `multi::pack::read`
  reads it.
* `auto.rs`: autosampling of hardware (HARDWARE (MIDI)): a schedule of
  notes and velocities sent by the recorded frame through a virtual ALSA
  sequencer port (`NIRUSAMPLE:autosample`, connected to the chosen
  output), each step's latency found from its attack (the median for a
  quiet one), All Notes Off and CC 123 at the end.
* `keep.rs`: the raw recording (32-bit float WAV) and a tab-separated
  session in `data_root()/own-instruments/NAME/`, read back by RESUME.
  Never in the pack folder.
* `page.rs`: the wizard. RECORD FROM is TRACK INPUT, DESKTOP AUDIO or any
  PipeWire audio input (`capture::Target::Source`); the studio worker
  hands the recorder's audio to the session as it comes, so the grid
  fills live. A right click on a cell redoes it.
* NIRUDAW opens the same wizard from an audio track's menu (SAMPLE MY
  INSTRUMENT...): it records with the engine on that track (an
  instrument track has no audio input in NIRUDAW) and reads the take
  after STOP.
* Tests (`ownsample/tests.rs`): synthetic hit sequences only (cell
  order, trims at the attack, rolls on a ringing drum, REDO and layer
  order, pitch names, a drone loop with quality over 0.9, gentle denoise,
  a loopback MIDI device with 31 ms of latency, a kept session, the page
  recording the track input into a pack that plays, and help for every
  button).
