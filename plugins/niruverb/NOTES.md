# NIRUVERB notes

NIRUVERB ("DARK SPACES") is an algorithmic stereo reverb for the NIRUX audio
family. It covers ordinary rooms, plates and halls, and it goes much further
than most reverbs: cathedrals, rocky caves and an "Abyss" with decays of up
to a minute, plus Freeze, a pitch layer inside the tail, drive inside the
tank and ducking. It has zero latency; pre-delay is a parameter.

## Signal flow

1. Input (NaN-safe) feeds a peak envelope (4 ms attack, 120 ms release) for
   Ducking, then an 18 Hz one-pole high-pass, then the pre-delay buffer.
2. Pre-delay: a fractional, gliding read (0 to 500 ms).
   Swell (0.6): when it is on, the way into the tank is 12 taps spread
   evenly over the swell time after the pre-delay, with gains rising
   1, 2, ... 12, so each sound builds its tail up over that time (the peak
   of the tail lands about at the swell time) instead of starting at once:
   a reverse-reverb style swell with no latency. The taps are normalised
   between amplitude (close taps add in phase) and power (far taps), so the
   level stays within 0.5 dB of the plain tail on noise. Below 15 ms the
   path fades back to the single pre-delay read; the spread glides.
3. Early reflections: 6 to 16 taps per channel (different sets for left and
   right), read from the same buffer after the pre-delay, scaled by Size and
   coloured by a one-pole low-pass per space. Cave taps bunch into clusters
   with uneven gains (rock walls); Abyss taps are few and far away.
4. Input diffusion: four Schroeder allpasses per side in series (right side
   with the opposite sign for decorrelation), lengths per space times Size.
5. Tank: a 16-line feedback delay network.
   * Each line is read with first-order allpass interpolation (lossless at
     any fraction), modulated by its own slow sine whose rate drifts at
     random (no two lines alike, no flutter).
   * An allpass sits inside every line (more echo density per pass).
   * Three-band decay per line: two complementary one-pole splits (low
     crossover and high crossover per space); each band gets its own loop
     gain from its RT60, so the decay is exact per band and exactly lossless
     when all gains are 1.
   * Optional drive: a smooth tanh-like curve, normalised for unity gain at
     small levels, with some make-up on the output.
   * Optional pitch layer: a unit pickup vector takes one component of the
     tank, a two-tap sin² granular shifter (60 ms window, 70 Hz to 6.5 kHz
     band) shifts it, and the shifted signal replaces that component in
     proportion to Amount. The rest of the loop is untouched, so the layer
     cascades (octave on octave) but can never add energy.
   * A 16 x 16 Hadamard matrix (fast Walsh transform) mixes the lines; the
     input is injected on two orthogonal Hadamard rows (left and right) and
     the output is read on two others.
6. Wet path: early plus late, ducking gain, 12 dB/oct low cut and high cut,
   mid/side width, then an equal-power dry/wet Mix and Output.

Control runs every 32 samples: one-pole smoothing towards targets, then
linear ramps per sample, so nothing zips. Size glides the line lengths
(a gentle pitch slide like a real change of room). A change of Space fades
the wet sound out over 30 ms, clears the tank and fades back in (no
whooping glide from 10 ms to 300 ms lines).

Freeze ramps the input (late and early) to zero over about 20 ms and the
loop gains of every band to 0.999995 (a guard against rounding growth), so
the tank holds for minutes. Drive and the pitch layer still act on a frozen
tank (both can only remove energy, so a frozen sound with them slowly
fades).

## Parameters (table order is the id; append only)

| # | Key | Range | Notes |
| --- | --- | --- | --- |
| 0 | space | Room, Chamber, Plate, Hall, Cathedral, Cave, Abyss | line lengths, diffusion, reflections, damping, modulation |
| 1 | decay | 200 ms to 60 s | RT60 of the mid band, exact (measured within 1 %) |
| 2 | size | 0 to 100 % | scales all lengths 0.45x to 1.55x |
| 3 | predelay | 0 to 500 ms | |
| 4 | low_decay | 25 to 300 % | decay of the low band relative to Decay |
| 5 | high_decay | 10 to 150 % | decay of the high band relative to Decay |
| 6 | early | 0 to 100 % | early reflection level (50 % is the space's natural level) |
| 7 | modulation | 0 to 100 % | depth of the line modulation |
| 8 | pitch | Off, -1 Oct, +1 Oct, +5th | the pitch layer |
| 9 | pitch_amount | 0 to 100 % | how much of the pickup is replaced each pass |
| 10 | freeze | Off/On | infinite hold, input muted |
| 11 | ducking | 0 to 100 % | up to 24 dB less wet while the input is loud |
| 12 | drive | 0 to 100 % | saturation inside the tank |
| 13 | width | 0 to 150 % | stereo width of the wet sound |
| 14 | low_cut | 20 Hz to 1 kHz | on the wet sound |
| 15 | high_cut | 1 to 20 kHz | on the wet sound |
| 16 | mix | 0 to 100 % | equal-power dry/wet |
| 17 | output | -18 to +18 dB | |
| 18 | swell | Off, up to 1500 ms | build-up time of the tail (0.6) |

## Presets

Start: Init (Hall, 2.5 s).
Halls & Cathedrals: Cathedral of Ash, Dark Hall, Sunken Cathedral.
Vocals & Mixing: Small Room, Vocal Plate, Doom Vocal Hall (ducks under the
voice).
Drums & Percussion: Drum Room, Ritual Drums (big stone space with heavy
ducking), Bone Cave.
Dark Ambient: Glacier Cave, The Abyss, Endless Void (60 s, size 100 %,
300 ms pre-delay).
Pitch & Freeze: Frozen Choir (+1 octave shimmer, press Freeze to hold a
chord), Octave Below (sinking -1 octave tail).
Industrial: Death Industrial Chamber (drive 65 %).
Added in 0.6: Frozen Glacier (a 40 s bright cave that swells in), Tunnel
of Bones (narrow, hard early walls), Goth Snare Plate (the 80s plate),
Death Growl Chamber (ducks under growls), Doom Riff Cavern (short clean
lows, ducking), Stave Church (wooden chamber), Smoky Back Room (lo-fi
noir), and in a new Swell category Reverse Ritual Swell (1.2 s build-up)
and The Descent (Abyss, -1 octave, 1.5 s swell).

Freeze is off in every preset on purpose: a preset that loads frozen would
hold silence. The preset test measures each preset (level through it on
pink-ish noise, the fall of the wet tail over the first second, and its
brightness), checks the level is within -9 to +3 dB of the input and no
peak exceeds 1.0, and that no two presets measure alike.

## The editor

820 x 480. Two displays at the top: the decay picture (RT60 lines for the
low, mid and high bands drawn from the parameters on a square-root time
axis, the early reflections as spikes after the pre-delay, the pitch
setting, FROZEN when held) and a live wet level history (6 s, written by
the audio thread into `Shared::scope` as atomics, with the ducking amount).
Each display has a background drawn once; the decay view redraws only when
its parameters change, the live view only when a new history slot arrives
(16 per second while there is sound, nothing when silent). Curves use
`Canvas::polyline`, the history is one polygon. The snap tool measures a
moving frame at about 0.25 to 0.3 ms.

## Measured

* Cost (cost test, thread CPU time, one core at 48 kHz stereo): Hall
  default about 1.9 to 2.1 %; Abyss with the pitch layer, drive and ducking
  about 2.1 to 2.3 %. On a heavily loaded machine (other tests and builds
  running) this rises to about 4.5 to 5 %.
* RT60 (Schroeder fit, -5 to -35 dB) matches Decay within 1 % for Room,
  Hall, Cathedral, Cave and Abyss at 48 and 96 kHz.
* Density: kurtosis of the impulse response in 50 ms windows is 2.7 to 3.6
  (Gaussian is 3) from 1.25 times the longest line onwards in every space.
* No ringing: averaged tail spectra show no narrow peak more than 6 dB above
  its third-octave neighbourhood.
* Freeze holds within 0.3 dB over 12 s with input still playing.
* Swell: with 1 s the tail peaks at 1.1 s (0.1 s without), and the level
  on noise is within 0.4 dB of the plain tail. It costs about 0.3 % of a
  core more while it is on, nothing when off (A/B against 0.5.1 in one
  binary: 2.03 % against 2.06 % for the default Hall).
* Ducking: -24 dB while a loud input plays, fully back 0.5 s after it stops.
* Pitch layer: +1 oct adds 58 dB at the octave, -1 oct 46 dB, +5th 38 dB on a
  300 Hz tone.
* Memory: about 2.3 MB at 48 kHz, about 9 MB at 192 kHz (all allocated in
  `new`).

## Latency and tail

Latency is 0. `tail_samples` is u32::MAX while frozen; otherwise 1.5 times the
slowest band's RT60 (the -90 dB point) plus pre-delay, Swell and 0.7 s. The test
checks the impulse response really is below -60 dB of its peak by then.
`self_noise` is true while frozen.

## Unfinished or worth knowing

* The pitch layer is a simple granular shifter; on dry, exposed material the
  grain can be heard, inside a tail it blends. A better (but costlier)
  shifter could be added later as another Pitch choice (append only).
* In freeze, drive and the pitch layer slowly drain the held sound (by
  design they cannot add energy).
* The cost test serialises itself against the other audio tests of this
  crate with an RwLock so parallel tests do not distort the timing.
