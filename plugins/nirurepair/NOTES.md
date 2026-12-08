# NIRUREPAIR: notes

NIRUREPAIR ("AUDIO REPAIR") cleans recordings: spectral noise reduction
from a learned noise profile, mains hum removal, de-click, de-crackle,
de-plosive and de-clip, with a switch to hear only what is removed. This
is a first version: it is made for real-time use on tracks and stems,
not for forensic restoration. CLAP and VST3 (the learned profile is saved
with the project, which the LV2 build could not carry).

## Signal flow

```
in ── de-clip, de-click, de-crackle (look-ahead 256) ── hum notches ── STFT: denoise and de-plosive (2048) ── output gain ── out
 └──────────────────────── delay (2304) ─────────────────────────────────────────────────────────────── delta = dry - out
```

## Latency

2304 samples at every setting and every sample rate (48 ms at 48 kHz,
52 ms at 44.1 kHz): 256 for the de-click look-ahead and 2048 for the
spectral stage. It is reported to the host, which moves the track back
in time; it never changes, so nothing jumps when a module is switched on.
With every module off the output is the input, delayed, bit for bit
(tested). The latency is verified with everything on by cross-correlation
(tested).

## Denoise

- A 2048 point STFT (Hann in and out, 75 % overlap) on each channel.
- The noise estimate:
  - Learn: turn Learn on over a part with only noise (a second or more),
    then off. The profile (the mean power per bin) is saved with the
    project and restored with it (tested); it is also saved now and then
    while learning. A profile learned at another sample rate is ignored.
    While learning, the noise reduction pauses.
  - Without a profile it follows the floor: the minimum of the smoothed
    power over two windows of 2 seconds. A steady noise is found within
    4 seconds; a note held longer than about 2 seconds can be taken for
    noise, so Learn is the better choice for music.
- The gain per bin is power subtraction (the noise estimate times the
  Threshold is taken away), floored at the Reduction (0 to 40 dB). The
  power is smoothed across 3 to 5 bins and over time, and gains fall at
  once and rise gently: Smoothing trades musical noise against softer
  transients.
- Measured: learned white noise comes down by more than 18 dB at 30 dB
  Reduction, and a 1 kHz tone 30 dB above it keeps its level within 0.5
  dB (tested).

## Hum

- Off, Auto, 50 Hz or 60 Hz, and the number of harmonics (1 to 12, the
  fundamental counts as one; harmonics above 45 % of the sample rate are
  skipped).
- Each harmonic is a true notch (zeros on the unit circle, poles just
  inside, in double precision), 3.5 Hz wide at the fundamental and 0.5 Hz
  wider for each harmonic (mains drifts, and the harmonics drift more).
  Away from the notches the level is unchanged (a 1 kHz tone within 0.2
  dB, tested); the phase moves slightly, so a delta of a hum filter
  carries the music about 30 dB down.
- Auto listens one second at a time for 50 or 60 Hz and the next three
  harmonics against the spectrum 5 Hz either side, and switches only
  after two seconds that agree. With nothing found, no notch is used.
- Each harmonic fades in and out over 50 ms, so changing the mode or the
  count never clicks.
- Measured: six harmonics of 50 or 60 Hz hum (Auto finds 60) come down by
  more than 25 dB (tested).

## De-click and de-crackle

- The detector is the second difference of the signal (it jumps at a
  click and stays small on music) against its own running level (5 ms).
  De-click looks for runs up to 2 ms with a threshold from 14 down to 5
  times the level; De-crackle for runs up to 0.25 ms from 8 down to 3
  times. A run longer than that is a transient in the music and is left
  alone.
- A found run is redrawn by a cubic through two good samples on each side,
  inside the 256 sample look-ahead, before it is played.
- Measured: clicks every 100 ms on a tone come down by more than 20 dB,
  and a clean tone is not touched at all (bit for bit, tested).
- Limits: a click longer than 2 ms is not repaired, and a click in a very
  bright, noisy passage may not stand out from it.

## De-plosive

- In the spectral stage: the energy below 160 Hz against the energy from
  160 Hz to 8 kHz, and against its own 400 ms average. A sudden burst of
  lows that stands far above the rest is a plosive; the lows come down by
  up to 24 dB (fading out over the octave above), at once, and come back
  in 60 ms.
- A steady bass line is left alone (it is not sudden; tested), and the
  voice above 320 Hz is untouched (tested).

## De-clip

- Two or more samples in a row at or above the Clip Level with the same
  sign are a clipped run (up to 2.5 ms). The run is redrawn by the cubic
  through the slopes on each side, never below the flat top and at most
  12 dB above it.
- The repaired peaks go over the clip level, and over 0 dBFS when the clip
  was at full scale: lower the Output (the presets take 3 dB off).
- Measured: a 200 Hz sine clipped 3 dB is drawn back with the error more
  than 6 dB lower (tested).

## Delta

Listen to Removed plays the delayed input less the output: only what the
plugin takes away. Output gain applies to it too. Switching fades over
20 ms.

## Presets

16 presets: Init, Learn and Clean, Gentle Hiss, Deep Clean, Hum Away
(Auto), Hum 50 Hz, Hum 60 Hz, Vinyl, Pops Only, Crackle, Vocal Plosives,
Podcast Voice, De-clip, De-clip Hot Recording, Field Recording and What
Is Removed.

## Tests

`cargo test -p nirurepair`: bit-exact delay with every module off, the
latency with every module on, learned and floor-following noise reduction,
the saved profile, hum (50, 60 and Auto), de-click with a clean tone
untouched, de-clip, de-plosive with a steady bass left alone, the delta,
switches without clicks, silence in gives silence out for every preset,
and the parameter texts.
