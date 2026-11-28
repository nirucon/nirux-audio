# NIRUSAMPLE notes

NIRUSAMPLE, "SAMPLER": a sampler and granular instrument for field
recordings, ritual objects, scrap metal, voices and drones. CLAP and VST3
instrument (it loads files, so no LV2), built on the niruaudio kit. Editor
980 x 560 logical pixels.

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
| `examples/snap.rs` | Editor pictures with a generated demo sample |

## Loading samples

* `Widget::File` with library `samples` (`~/.local/share/nirux-audio/samples/`),
  extension `wav`, with the kit's import of single files and zip archives.
  The path is text slot 0 (`sample`), saved with the project.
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
* WAV only (no FLAC or AIFF yet).
* Loading a long file at another rate takes a few seconds on the loader
  thread, during which the old sample keeps playing.
