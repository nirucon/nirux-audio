# NIRUSVARTSYNTH notes

NIRUSVARTSYNTH, "THE ROOM IS THE INSTRUMENT": a dark instrument built on
modal resonance. Only the name is Swedish ("svart", black); the
instrument, its parameters and presets are in English. CLAP and VST3
instrument (no LV2: instruments with hardware knobs and note input are
CLAP and VST3 in the suite) and the standalone app `nirusvartsynth`, on
the niruaudio kit and the shared app host (`niruapp`). Editor 900 x 600
logical pixels. Latency 0.

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (67 rows, append only, each with a hover help line), choice lists, pad actions |
| `src/objects.rs` | The eight objects: 16 modes each (ratio, level, length), tilt, brightness, wobble, rattle, crackle, spread, formants; the morph between two |
| `src/voice.rs` | One voice: 16 complex one-pole modes, the touch (strike burst), bow (pulse train and noise), scrape (grains), breath (pink noise and a jet), crackle and rattle, release, stealing with a fade, the phantom (four sines over the voice's level) |
| `src/shadow.rs` | The shadow field: brown and pink noise, its tone, a faint pull to the root's chord, up to 16 notches that follow the notes |
| `src/ghost.rs` | The ghost: phrases recorded from the melody, chosen by the Ghost amount, played back after the wait, worn (slower, softer, notes dropped, detuned, a step lower), remembered again up to three times |
| `src/fx.rs` | Drive (transformer, fuzz, transistor), Rot, the analog echo (bucket brigade with smear, darkening, pitch drag, root comb), the crumbling echo, the hall (8-line FDN tuned to the root, freeze, sinking tail), the duck |
| `src/engine.rs` | Notes and routing (zone, channel, latch; Hold and the pedal), pads and OMEN, sympathy, the control grid, the mix, the effects and the master |
| `src/display.rs` | The void screen: what the audio thread publishes, the still axis, voices as lines, the shadow with its holes, the ghost's line |
| `src/ui.rs` | The key display, the macros' lines, MIDI learn, the pads, the keyboard row, the app's bar and SETUP |
| `src/layout.rs` | Pages MAIN, VEIL, WRAITH, SPACE (and SETUP in the app) |
| `src/lib.rs` | Plugin info, presets, MIDI learn, the editor's notes and pads, PLAY, the `Plugin` and `AppPlugin` implementations |
| `src/bin/nirusvartsynth.rs` | The standalone app |
| `examples/presets.txt`, `examples/presets.rs` | The preset definitions and the levelling tool |
| `examples/common/audition.rs` | The level phrase, stems, spectra, centroid, the masking margin |
| `examples/probe.rs` | One sound measured (level, peak, centroid, infrasound, the melody's margin by stem) |
| `examples/listen.rs` | The listening pack (every preset, the macros, the pads) |
| `src/tests.rs` | The tests (see below) |

## Sound

**Objects.** Each object is 16 modes with a ratio to the note, a level
and a length; the length falls with frequency by the object's tilt
(decay ~ (200 Hz / f)^tilt, limited to 0.12 to 5 times), so highs die
first like in a real body. The morph interpolates ratios on a log scale,
levels and lengths. Modes are complex one-pole resonators (rotation by
r e^(jw)): exact frequencies, no cramping, cheap. Inputs are scaled so a
mode's level does not depend on its length: a touch is an impulse (full
level at once), noise is scaled by sqrt(2 (1 - r^2)) and a periodic drive
by (1 - r). Modes outside 22 Hz to 0.45 fs are off.

**Excitation.** Strike: a raised-sine burst, harder and shorter with
velocity. Bow: a pulse train at the note (width 0.12) and noise, the
continuous pressure from the part's Pressure plus the mod wheel and
aftertouch. Scrape: noise grains at a rate that rises with pressure.
Breath: pinkish noise and a little jet at the pitch. The levels of the
four were matched so presets of each sit near each other before
levelling.

**Two parts.** VEIL: six voices, Hold, the pedal and the app's PLAY keep
them, a new chord replaces a held one, Evolve touches a held voice again
now and then. WRAITH: four voices or mono with a note stack, legato
glides. GHOST: three voices on WRAITH's object, darker and softer. Two
sympathetic voices sit on the root and its fifth (C2 to B2) on the bed's
object; a melody note touches them and the bed's voices in proportion to
how the pitches relate (octave and unison 1, fifth 0.6, fourth 0.35,
within about 25 cents) and keeps them singing while it is held.

**The shadow follows the voices.** Its level rides on how loud the
voices sound (their level at the last control step), so the field fades
with a releasing note instead of staying until the last voice ends.

**Stealing.** A stolen voice fades for 6 ms before the new note starts;
it belongs to the new key at once, so a note-off (or all notes off) in
those milliseconds cancels the waiting note instead of leaving it hanging
(the gate's fuzz found this at 192 kHz; a test keeps it fixed).

**Room for the melody.** The bed and the shadow pass a 4-pole lowpass
that closes toward 0.6 times the melody's lowest note while it sounds
(by Duck), the shadow also falls to 40%, and the effects' returns duck
under the melody's dry level.

**Determinism.** Everything runs on a control grid of 32 samples counted
from the start; events split the block at their sample; a voice decides
whether it is rendered only at control steps (or when touched). The same
notes give the same samples at any block size (tested bit for bit with
blocks of 1, 7, 33, 64, 128, 512 and 4096).

**Silence.** No notes, no sound (true zeros: the shadow, crackle and the
echo's hiss only ride on sound). Feedback lines flush values below 1e-20
and the output gate is -200 dB, so every tail ends in zeros.

## Measurements

The level phrase: a bed of D2 and A2 below the split and a slow melody
in D Phrygian above it (one note every 2.5 s held 1.8 s), 40 s, measured
from 10 s, at 48 kHz.

| Measure | Result |
| --- | --- |
| Loudness, 63 presets | -18.0 LUFS integrated, all within 0.1 LU |
| True peak | at most -1.0 dBFS (fuzz presets around -7.5) |
| Below 18 Hz | at most 0.16% of the power |
| Spectral centroid | 154 to 386 Hz, median 204 Hz |
| Darker than the suite | Beds 186 Hz against 210 Hz for NIRUSYNTH's Cathedral Drone, Abyss Hum and Mourning Veil and NIRUSOUNDSCAPES' Void Cathedral, Lightless Sea and Catacomb Air (geometric mean) |
| The melody over the rest in its bands | +1.9 to +25.1 dB, median +8.3 dB; the default +7 dB |
| CPU, ten voices and every effect | 7.1% of one othala core at 48 kHz, 64 and 128 frames |
| CPU, one bed voice and the effects | 2.6%, about 0.5% a further voice |
| Block size | the same samples, bit for bit |

The masking measure compares the dry melody stem with every other stem
in bands one semitone either side of each melody note's fundamental and
second harmonic, only while a melody note sounds.

## Tests

`cargo test --release -p nirusvartsynth`: silence, block-size
independence, digital silence after the tails (no denormals), the
melody's pitch above the split, the bed below it and the octave, the
bed's own channel, Hold and the pedal, Latch, the pads on channel 10,
OMEN (repeatable, dark, leaves output and routing alone), the ghost's
return, the shadow's holes, the phantom, sympathy, ducking, extremes
finite and below full scale, all notes off, a note released while its
stolen voice fades; presets complete, every name
new to the suite (against every preset and patch name in the repository:
the same name, the same words, an edit distance under 20% or one name's
words inside the other's), level-matched to -18 LUFS, peaks below -0.5
dBFS, no infrasound below 18 Hz, distinct, the melody above the rest in
its bands, darker than NIRUSYNTH's and NIRUSOUNDSCAPES' dark pads; the
editor, the screen's help and motion, the hardware knobs, MIDI learn,
the tail and the cost.
