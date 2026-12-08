# NIRUMASTER notes

NIRUMASTER ("MASTERING") is a complete mastering chain for the master bus:
EQ with a linear phase option, a three band compressor, a glue compressor,
saturation, stereo width and mono bass, a true-peak limiter, dither,
loudness meters after ITU-R BS.1770-4 and EBU R128 with loudness targets,
and a level matched compare. It is tuned for doom, death industrial and dark
ambient masters as well as ordinary music.

## Signal flow

```text
in -> 1 EQ (minimum phase sections, or the same curve as a linear phase FIR)
   -> 2 multiband: LR4 split at X low and X high, three linked compressors, solo
   -> 3 glue: stepped bus compressor, sidechain high-pass, parallel mix
   -> 4 saturation: Tape or Tube at 2x (a 4 sample delay while it is off)
   -> 5 stereo: mid/side width, mono below (LR4 high-pass on the side), balance
   -> 6 limiter: gain, 8x true-peak detection, look-ahead, ceiling
   -> 7 dither: TPDF to 24 or 16 bits, optional noise shaping
   -> 8 meters (what the plugin delivers)
   -> 9 compare: Off, Matched (output brought to the input loudness), Bypass (dry, delayed)
```

* Every section has an On button. Switching crossfades over 10 to 30 ms;
  a section that is off costs nothing and its state is cleared before it
  fades back in.
* Filters are second-order sections in f64, direct form I since 0.6
  (their state is the signal, so redesigning them every chunk while a
  setting glides leaves no steps; the transposed form zipped: a High gain
  jump from -12 to +12 dB measured 0.029 in the second difference of a
  150 Hz tone, now 0.0004). The tilt's level offset ramps per sample, and
  a section that passes the identity while gliding (Tilt through 0 dB)
  keeps running instead of restarting (a Tilt jump measured 0.007, now
  0.0002). Frequencies glide in octaves over about 25 ms (redesign per 32
  sample chunk while they move), gains and mixes are smoothed per sample. A change
  of the low cut's slope or on/off crossfades from a copy of the old chain.
* With neutral settings (flat EQ, the other sections off or neutral, the
  limiter not reached) the output is the input delayed by the latency,
  bit for bit in minimum phase and below -100 dB in linear phase.
* Source code copied from other plugins: `Coefs` and the magnitude helper
  from NIRUEQ's `design.rs`; `fast_log2`, `fast_exp2` and `soft_tanh` from
  NIRUVOC's `chain.rs` (with a fix, see below).

## Sections and parameters

| Section | Parameters |
| --- | --- |
| 1 EQ | On, Phase (Minimum, Linear), Tilt +-6 dB around 700 Hz (half down, half up), Low cut 10 to 300 Hz (Off at 10) with 12, 24 or 48 dB/oct Butterworth, Low shelf 20 to 400 Hz +-12 dB, High shelf ("Air") 1 to 20 kHz +-12 dB |
| 2 Multiband | On, X low 40 to 500 Hz, X high 1 to 8 kHz (kept an octave above X low), Attack 0.5 to 100 ms, Release 20 to 1000 ms, per band Threshold -40 to 0 dB, Ratio 1 to 10, Gain +-12 dB, Solo. The low band runs 1.6x slower and the high band 0.6x faster than the knobs. Soft knee 6 dB, linked stereo, peak detection. |
| 3 Glue | On, Threshold -40 to 0 dB, Ratio 1.5, 2, 4, Attack 0.1, 0.3, 1, 3, 10, 30 ms, Release 0.1, 0.3, 0.6, 1.2 s or Auto, SC HPF 20 (Off) to 300 Hz, Mix 0 to 100 % (parallel), Makeup -6 to +12 dB (on the compressed path). Auto release: about 100 ms after a short peak, up to 1.2 s when reduction has lasted (from a 1.5 s average of the reduction). |
| 4 Saturation | On, Flavour (Tape: symmetric soft curve with a +3 dB 6 kHz emphasis around it, odd harmonics; Tube: offset curve, even and odd harmonics, DC blocked), Drive 0 to 100 % (up to 15 dB into the curve and the same back out), Auto gain (measured, 400 ms, makes up what the curve takes off loud material). |
| 5 Stereo | On, Width 0 to 200 %, Mono below 20 (Off) to 300 Hz, Balance -100 to +100 |
| 6 Limiter | On, Gain 0 to 24 dB, Ceiling -12 to 0 dBTP (default -1.0), Release 1 to 1000 ms, Auto release (0.3x the release after a short peak, up to 2x when limiting is steady) |
| 7 Dither | Off, 24-bit, 16-bit; Noise shaping |
| Meters | Loudness target: Stream -14, Loud -9, Club -8 (CD/club), Vinyl -12, Dynamic -16 LUFS. Compare: Off, Matched, Bypass. |

The editor (1120 x 640) shows the sections as groups in signal order under
the loudness display, two VU meters (input, output) and the target and
compare switches.

## The limiter

* The driven signal is interpolated at 8x with a 48 tap per phase Kaiser
  windowed sinc (flat within 0.01 dB up to 0.46 of the sample rate) and
  the largest point of each sample interval is refined with a parabola.
* The required gain (ceiling / peak, 0.02 dB below the ceiling) is held at
  its minimum for W + 2K samples (W = 1.5 ms, K = 24), released, and
  smoothed with a W sample moving average, so the gain ramps down into each
  peak and is flat at or below the required gain over the interpolator's
  span. The audio is delayed by 2K + W - 1 samples.
* Measured: the 4x meter never reads above the ceiling, and an independent
  16x measurement (128 taps per phase) stays within 0.05 dB of it on
  quarter rate sines at 45 degrees, tones at 11, 15 and 19 kHz, square
  waves, single sample clicks, loud program and noise, at 44.1, 48 and
  96 kHz, ceilings -0.1, -1 and -6 dBTP, with 12 dB of gain and a 5 ms
  release. Content above 0.46 of the rate (above 20.3 kHz at 44.1 kHz)
  is rebuilt differently by every converter; the tests band limit noise
  and program to 20 kHz, and fade tones in (a full scale 19 kHz tone out
  of digital silence is a step whose ringing reaches beyond any short
  interpolator).

## Metering

* K-weighting re-derived for every rate (as libebur128); at 48 kHz it
  equals the BS.1770 coefficients to 1e-7.
* 100 ms steps. Momentary is the last 400 ms, short-term the last 3 s.
  Integrated: 400 ms blocks with 75 % overlap, absolute gate -70 LUFS,
  relative gate -10 LU; LRA (EBU Tech 3342): short-term values, gates -70
  LUFS and -20 LU, 10th to 95th percentile. Both keep histograms (0.02 LU
  bins with the exact energy of the blocks in each), so memory does not
  grow.
* True peak: 4x (the BS.1770 method) with the limiter's interpolator,
  maximum since reset. Correlation over about 300 ms.
* Verified: a 1 kHz sine at -23 dBFS RMS reads -23.0 LUFS in one channel
  and -20.0 in two; EBU Tech 3341 case 1 (stereo -23 dBFS) reads -23.0,
  cases 3 and 4 (gating) -23.0; Tech 3342 cases 1 and 2 give LRA 10 and 5.
* The meters reset with RESET in the display and when the transport
  starts. AUTO GAIN in the display moves the limiter gain by the distance
  from the measured loudness (integrated, else short-term) to the target
  and restarts the measurement; press again after a few seconds to refine.
* The display shows the short-term loudness of the last 60 s with the
  target line, gain reduction of glue, limiter and the three bands (peak
  per 100 ms) and the correlation. It redraws ten times a second while
  audio runs and not at all when idle.

## Compare

Matched brings the processed output to the input's loudness (K-weighted,
3 s averages, frozen while the input is below -60 LUFS, at most +-24 dB),
Bypass plays the dry input delayed by the latency. Switching between
Matched and Bypass compares sound, not level. The meters always measure
the processed output.

## Dither

TPDF noise of one LSB peak each way, then rounding to the grid. Measured
noise: LSB/2 RMS (-96.3 dBFS at 16 bits, -144.5 at 24). Noise shaping is
error feedback through three taps (1.623, -0.982, 0.109): about -12 dB at
low frequencies, +11 dB at the top. Dither stops after half a second of
digital silence, so silence in gives silence out.

## Presets

Tuned so a typical mix at about -17 LUFS lands near the preset's target.

| Preset | Category | Integrated on the test mix |
| --- | --- | --- |
| Init | Start | unchanged (limiter at -1 dBTP, no gain) |
| Transparent Master | Clean | -15 LUFS, linear phase EQ |
| Gentle Limit | Clean | -15 |
| Streaming Ready | Loudness | -14 |
| Loud and Dense | Loudness | -9 |
| Demo Loudness | Loudness | -8 |
| Doom Weight | Dark | -10 |
| Death Industrial Crush | Dark | -8 |
| Dark Ambient Space | Dark | -16 |
| Ritual Drums Punch | Dark | -14 |
| Analog Glue | Color | -15 |
| Bright Air | Color | -14 |
| Warm Tape Master | Color | -15 |
| Vinyl Pre-master | Delivery | -13.5, -2 dBTP, mono below 150 Hz |
| Mono Bass Tight | Delivery | -10 |
| Podcast Final | Delivery | -16, mono, 16-bit shaped dither |
| Pagan Folk Master (0.6) | Clean | -14, barely limited, a little air |
| Goth Club Master (0.6) | Loudness | -8.6, wide pads, bright top |
| Dark Ambient Headroom (0.6) | Dark | -17.5, peaks at -3 dBTP |
| Doom Master Loud (0.6) | Dark | -9.7, mono below 140 Hz, tube |
| Black Metal Master (0.6) | Dark | -9.1, the high band holds the fizz |
| Lo-fi Noir Master (0.6) | Color | -14, narrow, dark, saturated tape |
| Cassette Release Master (0.6) | Delivery | -14, tape, softer top, -1.5 dBTP |

Categories stay together in the list (a test checks it), so the menu
shows each heading once.

A test checks that every pair differs by more than 0.7 dB in loudness,
spectral balance, width, crest factor or low side content, that every
preset stays under its ceiling and that presets that name a target land
within 2.5 LU of it.

## Latency (reported exactly, tested against the measured delay)

| Rate | Minimum phase | Linear phase |
| --- | --- | --- |
| 44.1 kHz | 117 (2.7 ms) | 5237 (118.8 ms) |
| 48 kHz | 123 (2.6 ms) | 5243 (109.2 ms) |
| 96 kHz | 195 (2.0 ms) | 10435 (108.7 ms) |
| 192 kHz | 339 (1.8 ms) | 20819 (108.4 ms) |

Minimum phase: the limiter's look-ahead (2K + W - 1) plus 4 samples for
the saturation's oversampler (always reported). Linear phase adds the FIR
centre (L/2) and one partition (L/8), with L = 8192 at 44.1 and 48 kHz,
16384 at 88.2 and 96 kHz, 32768 above. Switching the phase mode asks the
host to restart the plugin (`needs_restart`); the mode is chosen when the
instance is created.

## CPU (i7-1165G7, 48 kHz stereo, release build, measured alone)

* Everything on (Death Industrial Crush with dither and shaping, minimum
  phase): 3.2 % of one core.
* The same in linear phase: 3.8 %.
* A moving frame of the editor: 0.4 to 0.9 ms.

The linear phase filter is redesigned in steps (at most one FFT per
process call, at most 25 designs a second while a knob moves) and faded
in over one partition, so a knob move never costs one long block.

## Unfinished and notes for the lead

* NIRUVOC's `fast_log2` (`plugins/niruvoc/src/chain.rs`) evaluates a
  polynomial for ln(m) but adds it to the log2 exponent without the
  factor log2(e), so its results are off by up to about 0.3 in log2 (up
  to 1.8 dB). NIRUMASTER's copy has the fix; NIRUVOC was not touched.
* Saturation runs at 2x also when rendering offline (4x would change the
  latency).
* The linear phase low cut is less steep than the minimum phase one below
  about 30 Hz at 44.1 and 48 kHz (the FIR is 8192 taps).
* The kit's `Reduction` widget shows one value, so gain reduction is drawn
  in the loudness display instead; `reduction_db` returns 0.
* Not run here: clap-validator and `xtask hosttest`.

## Clipper (0.16)

Limiter Clipper (Clip) runs after the limiter's drive and before its
detection, at twice the sample rate (the kit's oversampler), linear to
80 % of its level and then bending smoothly to it. Its level is the
ceiling plus 6 dB x (1 - Clip): at 100 % it clips at the ceiling and the
limiter only catches what lies between the samples. The ceiling holds
with the clipper on (tested at 16x). The oversampler's 4 samples are
always reported (a plain delay while Clip is 0), so the latency grew from
2.6 to 2.7 ms at 48 kHz and projects without the clipper sound as before.
