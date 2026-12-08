# NIRUUTIL: notes

NIRUUTIL ("UTILITY AND METERS") is the plugin for every track and bus: the
level, polarity and channel tools you reach for many times a day, and a
full set of meters (loudness, true peak, correlation, spectrum and
vectorscope). It has no latency, costs next to nothing, and with its
default settings the output is the input, bit for bit. CLAP, VST3 and LV2.

## Signal flow

```
in ── trim ── DC filter ── polarity L/R ── swap ── channels ── width ── bass mono ── balance ── gain ── mono check ── out
                                                                                                                  └── meters
```

- Trim and Gain: -24 to +24 dB each, smoothed over 20 ms.
- DC filter: a one-pole high-pass at 5 Hz (removes DC and sub-sonic
  drift). It always runs, so switching it in is seamless.
- Polarity per channel, and Swap (left and right change places).
- Channels: Stereo, Mono (the sum at half level each side), Left or Right
  on both sides, Mid or Side on both sides, M/S Encode (mid on the left,
  side on the right, both at half level) and M/S Decode (left = mid +
  side, right = mid - side). Encode and then Decode gives the input back
  exactly, so M/S processing goes between two instances.
- Width: 0 % is mono, 100 % as is, 200 % twice the side. The mid never
  changes.
- Bass mono: a 4th-order (Linkwitz-Riley slope) high-pass on the side, so
  everything below the frequency is mono and nothing above it moves. Off
  at the lowest position. 40 Hz in the side comes down by more than 18 dB
  at 120 Hz (tested), 2 kHz is untouched.
- Width and Bass mono act on stereo output only (Stereo and M/S Decode);
  in the other modes they are ignored.
- Balance: turns one side down (it never boosts).
- Mono check: listen to the mono sum, meters included. It is after
  everything else, so it shows what a mono speaker plays.
- Every switch (polarity, swap, channels, DC, mono check) crossfades over
  10 ms from the old routing to the new: no clicks (tested by flipping a
  switch every 10 ms on a 1 kHz tone).

## Meters

Measured on the output, after mono check.

- Loudness, ITU-R BS.1770-4 and EBU R 128: the K-weighting is computed
  for the actual sample rate. Momentary (400 ms), short-term (3 s) and
  integrated (gated: blocks above -70 LUFS, then above the mean less
  10 LU, in a 0.1 LU histogram with no allocation). Tested against EBU
  Tech 3341 cases 1 to 3 (within 0.1 LU).
- True peak: a 4x interpolator (48-tap windowed sinc, 12 per phase) on
  both channels; the maximum is held. A quarter-rate sine at 45 degrees
  (samples at -3 dB) reads 0 dBTP (tested). Over -1 dBTP it turns red.
- Integrated loudness and the true peak maximum start again when the host
  starts playing and when the plugin is reset.
- Correlation: +1 is mono, 0 unrelated, -1 out of phase (it would cancel
  in mono); 300 ms integration.
- Spectrum: a 4096 point FFT of the mono sum with a Hann window,
  drawn on the editor thread (the audio thread only writes a ring), log
  frequency from 20 Hz to 20 kHz, 0 to -96 dB. A full-scale sine reads 0 dB.
- Vectorscope: 384 point pairs (every second sample), mid up and side
  across; a mono signal is a vertical line.

## Cost

The audio thread does a few multiplies a sample for the tools, and for the
meters two K-weighting biquads and a 4x12 tap interpolator per channel.
Measured in the gate (see gate/report).

## Presets

16 presets: Init, Mono Check, Fold to Mono, Bass Mono 120, Wider, Narrower,
M/S Encode, M/S Decode, Swap Sides, Flip Polarity, Left Only, Right Only,
Listen to Side, Gain Stage -12, Clean DC and Vinyl Ready.

## Tests

`cargo test -p niruutil`: bit-exact passthrough at every block size, every
routing against its formula, the M/S round trip, width and bass mono, the
DC filter, switches without clicks, EBU Tech 3341 loudness, true peak,
correlation, the meters reaching the editor, silence in gives silence out
for every preset, and the parameter texts.
