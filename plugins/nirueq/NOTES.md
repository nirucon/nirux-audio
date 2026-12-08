# NIRUEQ notes

NIRUEQ ("EQUALISER") is a six band equaliser with a vintage passive style
low band, two bells, a stepped high band, steep cuts, a character stage
(Clean, Console, Tube, Tape) and a large curve display with a live output
spectrum. It is meant for vocals, instruments and the mix, with presets for
doom, death, dark ambient and death industrial material as well as
ordinary mixing.

## Signal flow

```text
in -> [M/S encode] -> low cut -> low boost, low atten -> low mid bell
   -> high mid bell -> high shelf or bell
   -> [2x oversampled, 4x offline] character curve -> DC block (Tube, Tape)
   -> character tone -> high cut -> auto gain -> [M/S decode] -> output
   -> analyser (mono sum of the output)
```

* Every filter is a minimum phase IIR section (RBJ designs, Butterworth
  cascades for the cuts) run in f64 as direct form I, so the latency is
  zero and low shelves stay exact at 192 kHz. Until 0.5 the sections were
  transposed direct form II, whose state is not the signal: redesigning
  them every 16 samples while a setting glided left small steps, a zipper.
  A high cut swept from 22 kHz to 1.5 kHz with a 150 Hz tone playing
  measured 0.037 in the second difference of the output (8 to 1 kHz:
  0.0037, a high mid gain sweep 0.0012); in direct form I it is 0.001,
  0.0002 and 0.0001, the level of the tone itself. The curves are the
  same; flat settings still null below -100 dB.
* The design lives in `src/design.rs` and is shared by the audio thread,
  the display curve and auto gain, so the curve on screen is the curve you
  hear (the tests check the display against sine measurements).
* Continuous settings glide over about 25 ms (frequencies and Q in log
  space). Sections are redesigned every 16 samples while something moves;
  output and auto gain are interpolated per sample.
* Changes of structure (cut slopes, high shape, character, stereo mode,
  the character stage switching on or off) crossfade from a copy of the old
  chain to the new one over 12 ms with a raised cosine. Filter states carry
  over, and between Stereo and Mid/Side they are converted exactly (the
  filters are linear). In Mid or Side mode the unheard channel still runs
  so its state is ready when the mode changes.
* Drive scales the signal inside the oversampled function (not around the
  up and down filters), so drive changes cannot step the filter states.
* Clean with Drive at 0 bypasses the character stage completely: flat
  settings null to below -100 dB.

## Bands

| Band | Design |
| --- | --- |
| Low cut | Off, 12, 18, 24, 36, 48 dB/oct Butterworth, 10 Hz to 1 kHz |
| Low | Stepped 20, 30, 60, 100, 150, 220 Hz. Boost (0 to 10, 1.5 dB a step) is a slightly resonant low shelf at the frequency; Atten (0 to 10, 1 dB a step) is a broader low shelf three times higher. Both up gives the old passive trick: boost 8 and atten 6 at 60 Hz measures +7 dB at 30 Hz and -4.6 dB at 130 Hz, flat again by 1 kHz. Original implementation. |
| Low mid | Bell, 40 Hz to 3 kHz, +-18 dB, Q 0.3 to 8 |
| High mid | Bell, 300 Hz to 16 kHz, +-18 dB, Q 0.3 to 8 |
| High | Stepped 3, 5, 8, 10, 12, 16 kHz, Shelf (Q 0.6) or Bell (Q 0.7), +-18 dB |
| High cut | Off, 6, 12, 18, 24 dB/oct Butterworth, 1 to 22 kHz |

## Character

Each curve has slope 1 at zero, so small signals keep their level, and the
signal is driven in and brought back out by the same amount (Drive adds up
to 18 dB). Measured distortion of a 1 kHz sine:

| Character | -20 dBFS, Drive 0 | -6 dBFS, Drive 100 | Tone |
| --- | --- | --- | --- |
| Clean | none (bypassed) | firm knee near full scale | none |
| Console | -57 dB (odd) | -22 dB | +0.5 dB at 35 Hz, -0.6 dB top shelf at 16 kHz |
| Tube | -45 dB (even first) | -23 dB | +0.8 dB low shelf at 110 Hz, -1 dB above 11 kHz |
| Tape | -45 dB | -25 dB | +1.4 dB head bump at 70 Hz, -1.8 dB above 10 kHz |

## Other controls

* Stereo mode: Stereo, Mid or Side. In Mid or Side only that part is
  equalised (and saturated and auto gained); the other part is untouched
  (tested to 1e-6).
* Auto gain: a static gain from the weighted power of the curve (40
  log-spaced points, 20 Hz to 20 kHz, the extremes weighted less, limited to
  +-12 dB), recomputed only when the curve changes. With pink noise it keeps
  moderate boosts within about 1.3 dB. The display shows the gain it applies.
* Output: -18 to +18 dB.

## Parameters (append only)

0 lowcut_slope, 1 lowcut_freq, 2 low_freq, 3 low_boost, 4 low_atten,
5 lm_freq, 6 lm_gain, 7 lm_q, 8 hm_freq, 9 hm_gain, 10 hm_q, 11 high_freq,
12 high_shape, 13 high_gain, 14 highcut_slope, 15 highcut_freq,
16 character, 17 drive, 18 stereo, 19 auto_gain, 20 output (21 in all).

## Display

`Widget::Display` 948 x 204 at the top: the combined curve (220 points from
the shared design), a +-18 dB grid with the 0 dB line, frequency labels,
handles at each band, the stereo mode and auto gain read-out, and the output
spectrum behind it. The analyser runs on the audio thread: a Hann windowed
FFT of the last 4096 samples (8192 above 50 kHz, 16384 above 100 kHz)
twenty times a second, power summed into 84 log-spaced bins (pink noise
reads flat, a sine reads at its level), written to `Shared::scope` as dB.
Silence skips the FFT. The editor smooths the bins in `display_look`
(35 ms rise, 30 dB/s fall, kept in further scope slots) and returns a hash of
the parameters and the bins quantised to 0.5 dB, so an idle editor does not
redraw; when no new analysis arrives for 0.4 s the spectrum falls away.
All colours come from the LCD part of the theme palette.

## Presets

Init; Vocal Presence, Death Growl Body, Doom Clean Vocal Air, Whisper
Clarity (Vocals); Kick Thump, Snare Crack, Ritual Drums (Drums); Doom
Guitar Wall (Guitars); Bass Weight (Bass); Drone Darkener, Dark Ambient Haze
(Ambient); Mix Bus Polish (Mix); Master Air (Mastering); Industrial Grind,
Telephone Old Radio (Effects). Added in 0.6: Growl Clarity and Ritual
Chant Body (Vocals), Guitar Wall Width (Side only: the sides of a doubled
wall lose mud and gain air) and Black Metal Fizz Tamer (Guitars), Goth
Bass Clank (Bass), Drum Machine Snap and Pagan Frame Drum (Drums),
Cassette Noir (Effects) and Mono Bass Master (Side only: no stereo below
150 Hz). A test checks that every pair differs by at least 2 dB somewhere
in the curve, or in stereo mode, or in character or drive together with
at least 1 dB of curve (before 0.6 character or drive alone was enough),
and that each keeps pink noise within 4 dB (measured: 0 to -3 dB, the
cuts remove some low energy; the new presets are trimmed to within
0.3 dB).

## Cost and latency

* Latency 0, no tail, silence in gives silence out.
* `cost_is_low` (Tape, low cut, both low controls, both bells, high band,
  high cut, auto gain, analyser, 48 kHz stereo, 256 sample blocks): 0.7 % of
  one core on an idle machine, up to 1.3 % with other builds running. The
  direct form I sections cost about 0.1 % more (0.72 % against 0.82 % in an
  A/B run of both versions in one binary).
  Mid or Side mode costs the same as Stereo (both channels run).
* The editor: about 3.3 ms for a moving frame in the snap tool.

## Tests

`cargo test -p nirueq --release`: flat null (< -100 dB at 44.1, 48, 96 kHz,
auto gain on and off), every band hits its gain at its frequency by sine
RMS (and the display agrees within 0.1 dB), low and high cut slopes in
dB/oct, Mid/Side leaves the other part untouched, auto gain with pink noise,
no NaN or runaway at 44.1 to 192 kHz with extreme settings and automation,
silence, no clicks when settings and structure jump every block, no
zipper when filters sweep, character distortion levels, analyser level
and frequency, presets parse, are distinct and keep their level, the editor uses every parameter without
overlaps, `display_look` stays still when idle, cost.

## Unfinished and kit wishes

* The kit `Biquad` keeps its coefficients private (and is a transposed
  form), so NIRUEQ has its own section type. A `Biquad::coefs()` / `from_coefs()` (and a first-order
  design) in the kit would let it share code.
* The kit `Oversampler` state is private, so on a switch from Mid/Side to
  Stereo the right channel's oversampler starts from the left one (exact for
  mono material, covered by the crossfade otherwise).
* `draw_display` and `display_look` have no per-instance editor state, so
  the analyser ballistics live in extra `Shared::scope` slots written by the
  editor. A small per-display state in the kit would be cleaner.
* Bells and the 16 kHz band use plain bilinear designs, so they narrow a
  little near Nyquist at 44.1 and 48 kHz (the display shows this honestly).
  A matched (de-cramped) design is a possible later improvement.
* Not yet run through clap-validator or `xtask hosttest` from this crate's
  side (the xtask belongs to the lead).

## Matched curves and dynamic bells (0.16)

Bells and shelves are designed by matching the analog prototype's
magnitude at DC, the corner and Nyquist, with impulse-invariant poles
(M. Vicanek, "Matched Second Order Digital Filters", 2016); a cut bell is
the inverse of the boost, so its narrow notch comes from the pole match.
Within 1 dB of the analog curve up to Nyquist at 44.1, 48 and 96 kHz for
the tested bells and shelves (the bilinear cookbook was up to 9 dB off at
the top). Low and middle settings are as before within hundredths of a dB.

Dynamic bells: each middle bell has a detector, the input (mid of left and
right) through an RBJ band-pass at the bell's frequency and Q, with a peak
envelope (3 ms attack, 80 ms release). The bell's gain is its static gain
plus Dynamic times (level - Dyn thr) / 12 dB, limited to 0..1, updated
every 16 samples (the section is redesigned when the offset moves by more
than 0.02 dB). Auto gain ignores the dynamic part. Dynamic 0 leaves the
bell static and the output identical to before (tested).
