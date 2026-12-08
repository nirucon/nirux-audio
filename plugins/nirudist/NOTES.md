# NIRUDIST: notes

NIRUDIST ("DISTORTION AND FUZZ") is the pedal and character stage of NIRUX
AUDIO: eleven circuits from a soft overdrive to a Swedish chainsaw, starved
and octave fuzzes, a bass drive with a clean low band, tape and tube warmth,
an industrial folder and a crusher. On guitar and bass it sits before
NIRUNAM (the amp model); on synths, drums, vocals and buses it works on its
own. CLAP, VST3 and LV2.

## Signal flow

```
in -> Tight (low cut) -> [Low Keep high-pass] -> gate -> circuit pre-voicing
   -> Pre Mid band -> [oversampled 2x/4x/8x: Drive gain -> circuit,
      final clipper with ADAA]
   -> circuit post-voicing and Tone -> DC blocker -> Low shelf -> High cut
   -> makeup and Auto Level -> + clean low band (dry below Low Keep)
   -> Mix with the dry (through the same oversampling filters)
   -> Auto Level on the blend -> Output
```

- Both channels run side by side and are processed independently; only the
  gate is linked (one gain for both sides, so the image never moves).
- The wet and dry signals go through the oversampler together as four
  lanes (wet left and right, dry left and right). The dry path therefore
  has exactly the filters and the delay of the wet one: Mix and Low Keep
  never comb (tested at 1 to 16 kHz with Mix at 50 %).
- Filters are redesigned once per 32-sample slice, and only when a setting
  that shapes them has moved. Drive and Character are ramped per sample
  over 20 ms, Mix, Output and Low Level over 10 ms, the makeup and auto
  gains per slice.
- A Circuit change fades the wet path out (4 ms), switches and clears the
  circuit's state, and fades it back in; the dry keeps playing. A Quality
  change fades the whole output for 8 ms, because its filters carry the dry
  path too, and asks the host for a restart (the latency changes).
- Silence in gives exact silence out in every circuit (tested for every
  preset and every circuit at its extremes): the noise of Industrial rides
  on the signal, the octave divider needs a signal to flip, the clippers
  are all zero at zero.

## The circuits

All of it is original modelling of the behaviour of classic circuit types,
not a copy of a product, and the interface names no brands. Levels are
normalised so that a clipper bends near 1.0 after the Drive gain. Character
is each circuit's own control; the display names it ("SAW 100 %") and its
hover help says what it does.

| Circuit | Drive range | Character | What it is |
| --- | --- | --- | --- |
| Drive | 0 to 40 dB | Hump | Soft overdrive. The clipped path is high-passed first (200 Hz to 1.2 kHz by Hump) and low-passed by the op-amp's feedback, which closes as the gain rises; the clean input is added back, half level. A mid hump that keeps the low end tight: about 14 dB more mid than low at Hump 70. |
| Distort | 6 to 54 dB | Hardness | An op-amp into diodes to ground. Two gain branches (60 Hz and 1.5 kHz) make it mid-forward as Drive rises, and the op-amp's bandwidth falls with the gain (800 kHz / gain, 2.5 to 30 kHz). Hardness goes from a mostly soft knee to a hard clip (harmonics above 2 kHz of a 200 Hz tone: -54 dB soft, -43 dB hard). Tone is the filter (450 Hz to 14 kHz). |
| Chainsaw | 20 to 56 dB | Saw | The Swedish death metal pedal with every EQ knob up: boosts at 100 Hz (+12 dB) and 1.25 kHz (+14 dB) into two clipping stages, then again after them (+8 dB at 100 Hz, +9 dB at 1.4 kHz, a 5 dB dip at 420 Hz). Saw scales all of it from flat to maximum. Measured on noise: +18 dB at 100 Hz and +20 dB at 1.3 kHz relative to 400 Hz, from Saw 0 to 100. |
| Muff | 10 to 56 dB | Scoop | Two cascaded soft clipping stages with coupling and inter-stage filters, then the classic tone stack: a 408 Hz low-pass and a 1.8 kHz high-pass blended by Tone, whose phase difference digs the mid scoop. Scoop blends from flat to the full stack (about 6 dB deeper at 1 kHz at 100 %). |
| Fuzz | 0 to 36 dB | Bias | A germanium-style curve: symmetric at Bias 0 (no even harmonics), at 100 the positive half clips at 1 and the negative at 0.4, with the bias shifted and sagging with the level, so the fuzz sputters. Second harmonic -108 dB at Bias 0, -17 dB at 100. |
| Velcro | 10 to 50 dB | Starve | A starved fuzz: a dead zone before an asymmetric hard knee, growing with a slow sag of the supply. Notes break up into spitting pulses and gate as they decay (a plucked note: 57 % near-silent samples in its decay, a plain fuzz 1 %). |
| Octave | 6 to 42 dB | Octave down | A rectifier after a mild gain stage gives the octave up (+8 dB over the fundamental on a sine; a plain fuzz has none), then fuzz. Octave Down adds a flip-flop divider on the low-passed input: a sub an octave below that follows the playing, for doom leads. Play single notes on the neck pickup. |
| Bass | 0 to 40 dB | Grind | A bass drive with a mid growl (Grind boosts 800 Hz into the clipper) and a slight bias. Use it with Low Keep: the clean low band stays underneath. |
| Warm | -6 to 22 dB | Even | Tape and tube warmth: pre-emphasis, an asymmetric rational soft curve (Even sets the asymmetry, second harmonic), de-emphasis, a small low shelf; Tone is a tilt. The gentlest circuit (THD+N -26 dB on a sine where the others are -6 to -10 dB). |
| Industrial | 0 to 34 dB | Grit | A triangle wave folder, then rectification and crackle (noise multiplied by the signal) by Grit. No signal, no noise. |
| Crush | 0 to 18 dB | Rate | A soft clipper, then sample and hold (44.1 kHz down to 690 Hz by Rate) and a quantiser (Drive: 16 bits down to 3). The hold and the steps alias on purpose; Tone is a low-pass after them. |
| Mix Tape | -6 to 24 dB | Lows first | Gentle saturation for tracks and buses. A low shelf at 180 Hz (up to +9 dB by Character) before a soft cubic knee and the same shelf taken out after it: the lows saturate first and the clean tone is unchanged. A small low shelf after; Tone is a tilt at 4.5 kHz, flat at noon. |
| Mix Tube | -6 to 24 dB | Even | A biased triode-like curve, shaped around its bias point so silence stays silent: a little even harmonic content at 0, clearly even at 100. Tone is the same tilt. |
| Mix Console | -6 to 24 dB | Bright first | Like Mix Tape with a high shelf at 3.5 kHz instead: the top and the transients reach the curve first, with a slight weight at 60 Hz after. |

Drive maps linearly in dB over each range. Tone sweeps each circuit's own
post filter, always darker to brighter.

## Controls

- **Input:** Tight (low cut before everything, 12 dB/oct, 20 to 800 Hz, Off
  at the bottom), Gate (threshold, Off at -90 dB), Pre Mid and Focus (a bell
  of +-12 dB from 200 Hz to 5 kHz into the drive: push the mids for a lead,
  scoop for chugs).
- **Gate:** linked, on the input after Tight, before the drive, so it shuts
  the hiss that 50 dB of gain would turn into a roar. 6 dB of hysteresis,
  40 ms hold, 0.3 ms open, 60 ms close. Measured with Chainsaw at full Saw:
  the note at -13 dBFS, the hiss after it at -120 dBFS (with the gate off
  the hiss is driven up past -43 dBFS).
- **Drive:** Drive, Character, Tone (see above), Oversampling 2x, 4x
  (default) or 8x.
- **Post:** Low (a 100 Hz shelf, +-12 dB), High Cut (1 to 20 kHz, Off at
  the top; removes fizz), Low Keep and Low Level.
- **Low Keep:** a Linkwitz-Riley crossover (24 dB/oct, 30 to 400 Hz, Off at
  the bottom). Below it the dry signal passes clean at Low Level; above it
  goes into the drive. A 45 Hz tone through Bass at Drive 80: harmonics -7
  dB without Low Keep, -72 dB with it at 200 Hz, and the fundamental at the
  dry level (within 0.1 dB). For bass, and for doom guitar with fuzz.
- **Output:** Mix (dry and distorted, phase aligned), Output (+-24 dB), Auto
  Level.

## Auto Level

Louder always sounds better, so NIRUDIST keeps its output as loud as its
input when Auto Level is on (the default):

1. A static makeup per circuit, interpolated over Drive (a table measured
   with a guitar-like signal at -18 dBFS RMS: `tests::calibrate_static_makeup`
   prints it). With Auto Level off this is all there is: every circuit stays
   within 3 dB of the input level at that input level (tested).
2. A slow match of the distorted band to the dry signal above Low Keep: 1 s
   RMS detectors, the gain follows in 0.4 s, rises at most 10 dB per second
   (no blast after a pause), stays within -30 to +12 dB, and holds while the
   input is near silence or the gate is shut. It starts from zero on each
   circuit change.
3. The same on the final blend (within +-6 dB), because filters shift the
   phase and two equal levels blended at 70 % are not always equal.

Measured: every circuit at Drive 0, 50 and 100 % comes out within 1.5 dB of
the input level on the guitar signal, and every factory preset within 1.5
dB on material of its kind (most within 0.6 dB). The display shows the
gain Auto Level applies now ("AUTO -3.7 DB"). Output comes after it, for an
intended boost (Tight Amp Boost pushes NIRUNAM 6 dB harder).

## Oversampling, aliasing and latency

The non-linear stages run at 2x, 4x or 8x through the kit's polyphase IIR
half-band filters (`niruaudio::dsp::oversample`, after Laurent de Soras'
HIIR; 10, 6 and 4 coefficients per stage), four lanes at once. The final
clipper of each circuit (and both stages of Chainsaw and Muff) uses
first-order antiderivative anti-aliasing (ADAA, Parker, Zavalishin and Le
Bivic, DAFx 2016), with cubic and hard knees whose antiderivatives are
exact polynomials, computed in f64.

Aliasing, measured with a bin-exact sine at -12 dBFS, Drive 70 %,
Character 100 (Industrial 0, without crackle), Tone fully open: the
strongest alias / all aliases summed, in dB relative to the fundamental.
"None" is the same curve at the base rate with no oversampling.

| Tone | Circuit | None | 2x | 4x | 8x |
| --- | --- | --- | --- | --- | --- |
| 1 kHz | Distort, hard | -30 / -23 | -70 / -63 | -88 / -70 | -91 / -70 |
| 1 kHz | Chainsaw | -28 / -18 | -61 / -52 | -73 / -65 | -92 / -79 |
| 1 kHz | Muff | -28 / -19 | -62 / -54 | -88 / -69 | -88 / -69 |
| 1 kHz | Fuzz | -49 / -40 | -91 / -73 | -91 / -73 | -91 / -73 |
| 1 kHz | Industrial | -27 / -23 | -54 / -48 | -67 / -51 | -67 / -51 |
| 4 kHz | Distort, hard | -17 / -13 | -46 / -44 | -61 / -57 | -81 / -65 |
| 4 kHz | Chainsaw | -17 / -12 | -47 / -43 | -62 / -56 | -72 / -62 |
| 4 kHz | Muff | -17 / -12 | -51 / -46 | -69 / -62 | -81 / -66 |
| 4 kHz | Fuzz | -19 / -16 | -60 / -57 | -76 / -64 | -78 / -64 |
| 4 kHz | Industrial | -5 / -5 | -46 / -40 | -55 / -47 | -61 / -47 |

A 4 kHz fundamental at -12 dBFS into 50 dB of gain is a hard case (a real
guitar has little energy there); 4x keeps the strongest alias under -60 dB
for every clipper, 8x is for final renders. The folder's corners are the
point of Industrial and alias more; Crush aliases on purpose.

The half-band filters are minimum phase, so nothing is delayed on purpose,
but they have a group delay that is nearly flat through the low and mid
range: 3.9 samples at 2x, 5.5 at 4x, 6.1 at 8x (at 100 Hz to 1 kHz; 0.2 to
1.1 samples more at 10 kHz). NIRUDIST reports it rounded (4, 6 and 6
samples) as its latency so the host lines the track up with the others
(`tests::latency_matches_the_group_delay`). The quality is chosen when the
plugin starts; a change asks the host for a restart (`needs_restart`). The
ADAA stages add half a sample at the high rate (an eighth of a sample at
4x), which is not reported. The dry path has the same filters.

## Cost

Thread CPU time (`/proc/thread-self/schedstat`), 48 kHz stereo, a guitar
signal, with every stage on (gate, Tight, Pre Mid, Low, High Cut, Low Keep,
Mix 80 %), best of five 1 s runs. On a quiet core:

| Circuit | 2x | 4x | 8x |
| --- | --- | --- | --- |
| Drive, Distort, Bass, Warm, Crush | 0.5 to 0.6 % | 0.7 to 0.9 % | 1.1 to 1.4 % |
| Muff, Fuzz, Velcro, Octave, Industrial | 0.6 % | 1.0 to 1.1 % | 1.5 to 1.8 % |
| Chainsaw | 0.9 % | 1.3 % | 2.1 % |

The same test on this build machine while other builds ran (clock
scaling included) measured up to 2.2 % (2x), 3.5 % (4x) and 5.4 % (8x) for
Chainsaw; the heaviest factory preset (Swedish Chainsaw) 2.5 %. The test
fails above 4 % at 4x.
The cost is the oversampler's all-pass chains (about 0.35 % at 4x for all
four lanes), the circuits at the high rate (two f64 divisions per ADAA
stage), and about 0.4 % of base-rate work (filters, gate, detectors).

The editor's moving frame (transfer curve, two 2048-point FFTs, curves)
takes about 0.3 to 0.4 ms (snap example).

## Display

On the left the transfer curve of the current circuit at the current Drive
and Character, with the input axis stretched near zero (asinh, ticks at -40
and -20 dBFS, edges at -12 dBFS) so the knee shows even at high gain; a band
and a dot mark how far the signal reaches now ("OVER" past the edge). On the
right the input spectrum (grey area) and the output spectrum (lit line),
from 2048-sample rings the audio thread fills (two relaxed atomic stores per
sample), with an FFT on the editor thread. Across the top: the circuit and
its Character, the gate state, the Auto Level gain and the oversampling.
The glass, grids and scales are drawn once as the still background. Every
part has hover help (`display_help`).

## Presets

27 factory presets, all with Auto Level on, matched within 1.5 dB on
material of their kind (guitar, bass, drums, a voice, a synth drone, a bus
mix), and distinct (each pair differs by at least 5 dB in an octave band
or in how much the decays are compressed, on a guitar and a drone).

- **Start:** Init.
- **Guitar:** Swedish Chainsaw, Old School Death Buzz, Funeral Doom Fuzz,
  Thrash Rhythm Clip, Tight Amp Boost (+6 dB on purpose, into NIRUNAM),
  Cold Goth Edge, Dying Battery Velcro, Octave Doom Lead, Pagan Bonfire
  Fuzz.
- **Bass:** Sludge Bass, Goth Bass Grit, Doom Bass Fuzz, Industrial Bass
  Rip (all with Low Keep).
- **Synth:** Analog Synth Burn, Death Industrial Drone, Rectified Drone,
  Broken Console.
- **Drums:** Industrial Snare Crush, Ritual Drum Heat, Drum Bus Destroy,
  Metal Junk Percussion.
- **Vocals:** Radio Vocal Burn, Demon Vocal Fuzz, Whisper Grit.
- **Bus:** Tape Bus Warmth, Parallel Bus Crunch.

## Tests

`cargo test -p nirudist --release` covers: silence in gives silence out
(every preset, every circuit at its extremes), stability at 44.1 to 192 kHz
with every boost at its top, each circuit doing what it claims (the hump,
hardness, the chainsaw EQ, the scoop, even harmonics, sputter, octave up and
down, the clean low band, bits and rate, crackle only with signal, the
gate), circuits that differ from each other, Auto Level and the static
makeup, the phase-aligned Mix, aliasing per quality, latency against the
measured group delay, click-free circuit and quality changes, presets
(complete, contiguous categories, level-matched, distinct), parameters and
display help (under 40 characters), the editor layout and the cost.
