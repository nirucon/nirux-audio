# NIRUVOC: notes

NIRUVOC ("VOCAL CHAIN") is a complete vocal channel strip: gate, an
original dynamic resonance suppressor, a split-band de-esser with a
consonant (T, K, P) tamer, a slow leveler, a compressor, tone EQ and
oversampled warmth. It is tuned for death, doom and other dark vocals, and
for a voice with very pronounced S and T sounds, but works on any voice.

## Signal flow

```
in -> low cut (24 dB/oct) -> gate -> RESONANCE (STFT) -> leveler -> tone EQ
   -> de-esser + consonant tamer (1 ms look-ahead) -> compressor
   -> warmth (2x oversampled) -> output gain
```

Why this order (it differs a little from the editor's group order):

- The low cut runs first so rumble never opens the gate or drives the
  dynamics.
- The leveler runs before the de-esser and the compressor, so their
  thresholds see the same level from take to take.
- The tone EQ runs before the de-esser, so an Air or Presence boost is
  de-essed too.
- Everything is in series (no dry path), so nothing can comb.

### Resonance suppressor (src/suppressor.rs)

- STFT with Hann analysis and synthesis windows at 75 % overlap. The frame
  is 1024 at 44.1/48 kHz, 2048 at 88.2/96 kHz and 4096 at 176.4/192 kHz, so
  the resolution stays about 47 Hz per bin. Low latency halves the frame.
- Stereo is packed into one complex FFT (left real, right imaginary). The
  gains are real and symmetric, so they are applied to the packed spectrum
  directly and the result is stereo-linked (the image never wanders).
- A local split-format FFT (src/fft.rs) is used. It is about twice as fast
  as the kit's interleaved `Fft`, and a test checks it against the kit's.
- Each hop:
  1. The linked power spectrum is taken in dB.
  2. The spectral envelope follows the peaks: a running maximum of about
     +-94 Hz joins the harmonics of a voice, then a mean over a window a
     fraction of an octave wide (Sharpness: 1.5 octaves down to 0.25
     octave) is taken. It is repeated twice with the peaks clipped to the
     envelope + 1.5 dB, so a resonance cannot lift its own reference.
  3. A bin is reduced only by what it sticks out above the envelope +
     Selectivity (0 to 12 dB), times 2.5 x Depth, never below the envelope
     itself. There is a 2 dB soft knee.
  4. Focus: Low and High limits with a 1/3 octave taper.
  5. Speed sets attack (40 ms down to 2 ms) and release (400 ms down to
     33 ms) per bin.
  6. Each bin's reduction spreads 70 % to its neighbours, so a partial's
     main lobe moves as one.
- When nothing is reduced in a hop, the inverse FFT is skipped (the output
  is the windowed input), which saves CPU on quiet or clean material.

### De-esser and consonant tamer (src/chain.rs)

- Detection runs 1 ms ahead of the audio (look-ahead delay), so the gain is
  already down when an S or a T arrives.
- De-esser:
  - The detector is a 4th-order high-pass at Freq, with fast peak
    smoothing (0.3 ms attack, 25 ms release).
  - Reduction is only allowed when the band carries the sound (band level
    within 6 to 15 dB of the full-band level, smooth), so the bright edge
    of a loud vowel is not de-essed. This, together with the split band,
    keeps it from sounding lispy.
  - The reduction is applied with a dynamic state-variable high shelf
    (Simper's SVF; midpoint at 0.75 x Freq so the full range is reached at
    Freq). It is exactly the input when nothing is reduced, and it never
    boosts.
  - The ratio is about 5:1 above Threshold with a soft knee, at most Range
    dB, with 0.5 ms attack and 40 ms release.
  - Listen plays only what the de-esser removes.
- Consonant tamer:
  - It compares a fast (0.25 ms) and a slow (30 ms) energy of 2 to 9 kHz.
    A jump of more than 6 dB is a T, K or P.
  - The jump is pulled down with a Regalia-Mitra bell (4.5 kHz centre,
    8 kHz wide) whose depth moves every sample without redesigning. It is
    transparent at rest.
  - Release is 15 ms. Steady S and growl noise do not trigger it.

### Other stages

- Gate:
  - Peak detector with 4 dB of hysteresis, Hold, 0.5 ms opening and 70 ms
    closing, down to Range.
  - Range 0 turns it off; threshold -80 dB is effectively off.
- Leveler:
  - 400 ms RMS, gain ridden toward Target within +-Range.
  - Speed sets the riding time constant (3 s down to 0.18 s).
  - It freezes when the signal is 30 dB under the target, below -60 dBFS,
    or the gate is closed, so breaths and silence are not pumped up.
- Compressor:
  - Feed-forward and stereo-linked, peak detection in dB with a 6 dB soft
    knee.
  - Auto makeup is half the static reduction at a typical vocal peak (the
    leveler's target + 9 dB, or -11 dBFS when the leveler is off).
- Tone:
  - Body is a bell at 250 Hz, Presence a bell at 4 kHz and Air a shelf at
    12 kHz.
  - Low cut is a 4th-order Butterworth high-pass.
- Warmth:
  - Asymmetric rational-tanh saturation, level compensated, in the kit's
    2x oversampler.
  - While Warmth is 0, a plain 4 sample delay stands in for the
    oversampler (crossfaded over 10 ms), so the chain is exactly
    transparent with neutral settings and the latency stays the same.
- All continuous parameters are smoothed per 32-sample chunk. Filters are
  redesigned only while they move, and gains are interpolated per sample.
- Since 0.6 the filters (low cut, tone, de-esser detector, consonant band)
  are direct form I sections in f64 (`src/filter.rs`, the kit's RBJ
  designs, so the same curves). The kit's transposed biquad left a small
  step at every chunk while a knob glided: Air from -12 to +12 dB
  measured 0.010 in the second difference of a 150 Hz tone, Presence
  0.0037; now both 0.0002, the level of the tone itself.
- No allocation, locks or I/O in `process`.

## Latency

Latency = STFT frame + 1 ms look-ahead + 4 samples (the oversampler's 3.9
sample low-frequency group delay, rounded). A test measures that the
impulse peak lands exactly on the reported value for both modes at 44.1,
48, 96 and 192 kHz.

| Rate | Normal | Low latency |
| --- | --- | --- |
| 44.1 kHz | 1072 (24.3 ms) | 560 (12.7 ms) |
| 48 kHz | 1076 (22.4 ms) | 564 (11.8 ms) |
| 96 kHz | 2148 (22.4 ms) | 1124 (11.7 ms) |
| 192 kHz | 4292 (22.4 ms) | 2244 (11.7 ms) |

Low latency asks the host to restart the plugin (`needs_restart`), which
then reports the new latency; the frame size changes on that restart,
never while processing.

## Parameters (append only, 28)

| # | Key | Range |
| --- | --- | --- |
| 0 | gate_threshold | -80 to -10 dB |
| 1 | gate_range | 0 to 60 dB |
| 2 | gate_hold | 5 to 500 ms |
| 3 | res_depth | 0 to 100 % |
| 4 | res_sharpness | 0 to 100 % |
| 5 | res_selectivity | 0 to 100 % |
| 6 | res_speed | 0 to 100 % |
| 7 | res_low | 40 to 2000 Hz |
| 8 | res_high | 1 to 20 kHz |
| 9 | res_low_latency | toggle |
| 10 | deess_freq | 3 to 12 kHz |
| 11 | deess_threshold | -60 to 0 dB |
| 12 | deess_range | 0 to 24 dB |
| 13 | consonant | 0 to 100 % |
| 14 | deess_listen | toggle |
| 15 | level_target | -36 to -6 dB |
| 16 | level_range | 0 to 12 dB |
| 17 | level_speed | 0 to 100 % |
| 18 | comp_threshold | -48 to 0 dB |
| 19 | comp_ratio | 1 to 12 |
| 20 | comp_attack | 0.3 to 80 ms |
| 21 | comp_release | 20 to 800 ms |
| 22 | low_cut | 20 to 400 Hz |
| 23 | body | +-12 dB |
| 24 | presence | +-12 dB |
| 25 | air | +-12 dB |
| 26 | warmth | 0 to 100 % |
| 27 | output | +-18 dB |

## Presets (26, by use)

- Start: Init.
- Extreme: Death Growl, Guttural Low, Black Metal Shriek, Hardcore Shout,
  Growl Wall Double (the darker double behind a lead growl), Industrial
  Scream (crushed, saturated screams).
- Doom and Goth: Doom Clean, Doom Chant, Goth Baritone, Doom Clean Choir
  (stacked clean parts that blend), Goth Croon 1985.
- Dark and Ritual: Dark Ambient Whisper, Ritual Chant, Choir Pad Vocal,
  Whisper Ritual (close incantations, consonants held down hard), Throat
  Singing (the suppressor only works below 1.2 kHz, so the overtones stay).
- Fix: Harsh S and T Control, Even Takes.
- Speech: Spoken Word, Podcast Voice, Incantation Speech (fast riding).
- Mix: Backing Vocals, Radio Lead, Gentle Polish, Lo-fi Noir Croon.

Categories are kept together in the list (a test checks it), so the menu
shows each heading once. The presets added in 0.6 were trimmed with Output
so the reference vocal lands at -18.4 to -19.6 dBFS like the others; the
test now asserts -21 to -16 dB for every preset.

### How they were tuned

The presets were tuned on a synthetic test vocal: a 140 Hz buzzy voice
with growl noise, three formants, a +12 dB Q14 resonance at 3.2 kHz,
5 to 9 kHz sibilants and phrases, with the second half 9 dB quieter. On
that material:

- The resonance comes down 1.4 dB (Init, Gentle Polish) to 5 dB (Black
  Metal Shriek). The 1.2 kHz partials and the overall level change by
  0.2 dB or less.
- The S band comes down 3.4 dB (Gentle Polish) to 10.3 dB (Harsh S and T
  Control), with vowels unchanged (0.1 dB or less).
- With the leveler on, the 9 dB step comes out as 0.5 to 3.5 dB.
- Outputs land around -19 to -21 dBFS RMS.

A test checks that every preset differs audibly from every other on a
reference vocal (at least 0.7 dB in level or one of seven spectral
bands).

## Measured

These are from `cargo test -p niruvoc --release`:

- Resonance test: a harmonic voice with one partial +12 dB. At Depth 100
  and Selectivity 30, the resonance comes down 10.0 dB (9.8 dB in low
  latency), its neighbours 0.1 dB or less, and far partials 0.1 dB or less.
- De-esser: 5 to 9 kHz noise at range 10 comes down 9.5 dB. A 1 kHz tone
  alone changes less than 0.2 dB, and the 1 kHz tone under the sibilant
  changes 0.14 dB.
- Consonant tamer at 100 %: clicks (2 ms bursts of 2.5 to 8 kHz noise)
  come down 5.5 dB, and the tone between them is unchanged.
- Leveler: passages at -11.7 and -21.7 dB come out at -18.0 and -18.2 dB.
- Gate: hiss 20 dB under the threshold comes down more than 25 dB, and a
  voice passes unchanged.
- Silence gives exact silence for every preset in both modes.
- No NaN and bounded output with all parameters at minimum, at maximum and
  random, at 44.1 to 192 kHz.

### CPU

- Death Growl (everything on, warmth oversampled), 48 kHz stereo: about
  1.7 to 2.3 % of one core alone (best of five 2 s runs). It reads up to
  about 4 % while other builds run in parallel; the test asserts under
  5 %.
- The suppressor alone is about 0.8 %.
- A moving editor frame takes about 0.3 ms (under 1 % of a core at 30 fps).

## Editor

980 x 560 logical pixels, all kit widgets plus two displays:

- Spectrum display: the live, stereo-linked spectrum (30 Hz to 20 kHz,
  96 log bands) in a neutral tone, with the suppressor's per-band
  reduction hanging from the top in the theme's warning colour. The caption
  shows the current maximum reduction and the latency in ms.
- Leveler display: the leveler's gain history (about 13 s), the current
  leveler gain, and the de-esser and compressor reduction.
- Groups: GATE, RESONANCE (with Low latency), DE-ESS (with Listen), LEVEL,
  COMP (with the kit Reduction lamps), TONE, OUTPUT. In/out VU meters.
- The reduction meter (`Shared::meters.reduction`) is the block maximum of
  de-esser or tamer + compressor + leveler cut, in dB.

The scope holds 327 slots: spectrum, reduction, leveler history and
values. It is written about 20 times a second. The glass, grid and
labels are drawn once into the faceplate (`draw_display_background`);
`draw_display` draws only the curves (as `polyline` strokes) and the
read-outs.

The layout was checked with the snap example in niru-noir,
niru-carl-larsson, niru-nord and with the presets and settings menus. No
text overlaps.

## Unfinished and known limits

- Low latency changes the frame size on the restart it asks for (see
  "Latency").
- Low latency halves the frequency resolution (94 Hz bins), so partials
  closer than about 250 Hz are not separated there. This is inherent.
- The presets were tuned on synthetic vocals. They still need listening on
  real death, doom and whisper takes from the owner, especially the
  de-esser thresholds, which depend on recording level when the leveler is
  off.

## Kit requests

1. A direct form (or SVF) section in the kit, so the copies in
   NIRUTAPE, NIRUDELAY, NIRUFX and NIRUVOC could go.
2. Optionally, the split-format FFT in src/fft.rs could move to
   `niruaudio::dsp::fft`. It is about twice as fast as the current `Fft`
   for spectral plugins.
