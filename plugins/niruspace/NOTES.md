# NIRUSPACE notes

NIRUSPACE ("CONVOLUTION SPACE") is a convolution reverb for impulse
responses (IRs) of real spaces: churches, tunnels, shelters, tanks and
stairwells you record yourself with its capture tool, any IR WAV file, or
one of six built-in spaces generated from seeds. CLAP and VST3 only
(`Plugin::lv2()` is false, since it loads files).

## Using it

- **Space** (switch): `File` plays the loaded IR; `Stone Hall`, `Iron Tank`,
  `Tunnel`, `Chamber`, `Cathedral` and `Bunker` are built in, so the plugin
  works without any file. Picking or importing a file switches Space to
  `File` (except in the first 1.5 s of an instance, so a project that was
  saved with a built-in space selected opens as it was saved).
- **Impulse response file** (File slot 0, library `spaces`): WAV files or
  zips of them, loaded where they are from the kit's file browser (0.11),
  or copied (COPY TO LIBRARY) or unpacked into
  `~/.local/share/nirux-audio/spaces/`. The recorded sweep field (slot 1)
  uses the same browser. Mono,
  stereo and true stereo (4 channels in the order L to L, L to R, R to L,
  R to R); other channel counts use the first two. Any sample rate (resampled
  to the host rate with the polyphase resampler copied from NIRUNAM), PCM 8,
  16, 24, 32 bit or float 32 and 64, up to 20 s (longer files are cut with a
  10 ms fade).
- **Shape** (rebuilds the IR on the loader thread, at most every 150 ms
  while a knob moves): Pre-delay (0 to 500 ms, a delay line on the wet
  input, smoothed), IR start (cuts up to 500 ms from the start, with a 1 ms
  fade in), Length (5 to 100 % of the IR, the last 30 % of what is kept is
  faded), Decay (25 to 400 % of the IR's RT60), Reverse.
- **Reverb**: Low cut and High cut (12 dB/oct on the wet sound; Off at the
  ends), Width (0 is mono, 200 % doubles the side signal), Swap L/R,
  Ducking (the wet sound drops by up to 24 dB while the input plays, like
  NIRUVERB), Mix (equal power), Output. The GR lamps show the ducking.
- **Spread** (Mono Spread, 0.6, rebuilds the IR on the loader thread):
  turns a mono IR (or a stereo file whose two channels are the same, as
  most captures with one microphone are) into a stereo space, so Width
  works on it too. Mid stays the IR; the side is the IR through a
  velvet-noise decorrelator (about 45 signed pulses over 30 ms, falling
  20 dB, fixed seed; Alary, Politis and Valimaki 2017), high-passed at
  180 Hz so the bass stays centred and equal in both channels, and faded
  in over the 15 ms after the direct sound, which stays in the middle.
  Applied before Reverse. The mono sum is exactly the IR; the result is
  normalised like any IR. Measured on a noise IR: correlation of the tail
  above 400 Hz 0.59 at 50 % and -0.02 at 100 % (1.0 before); left and
  right within 0.5 dB below 80 Hz and 1 dB overall. Real stereo and true
  stereo IRs and the built-in spaces are left as they are. Default 0, so
  old projects sound as before. The IR screen says MONO SPREAD.
- There is no freeze: a convolution plays the IR it has.
- Every parameter has a hover help line.
- The IR screen shows the IR as it plays (after shaping): its level over
  time (peak per slice, in dB) and its energy decay curve (Schroeder), from
  the end of the pre-delay (the red line), with the name, channels, file
  rate, length and RT60 (T20).

Loudness: every shaped IR is scaled so pink noise comes out at the level it
went in (energy in three bands weighted by their share of pink noise), so
switching IRs, stretching or shortening keeps the reverb at the same level.
The factory presets measure between -2.9 and +1.2 dB through the plugin.

Presets (16): Init; Halls: Stone Hall, Cathedral Tail, Funeral Hall
(0.6); Rooms: Small Chamber, Dark Damped, Close Room, Crypt Whisper (0.6);
Industrial: Iron Tank, Long Tunnel, Bunker Snare, Abyssal Tank, Ritual
Tunnel (0.6); Effects: Reverse Swell, Reverse Cathedral (0.6); Ambience:
Wide Ambience.

## Capturing a space (step by step)

You need a speaker, a microphone and REAPER (or any host).

1. Put NIRUSPACE on a track whose input is the microphone. Turn on record
   arm and input monitoring (REAPER: Record monitoring On), so the plugin
   hears the microphone. Route the track's output to the speaker in the
   space. Use headphones or keep the control room quiet; nothing else should
   play on that output.
2. Set the capture: SWEEP length (4 s default; longer sweeps give less
   noise: 8 to 20 s for big or noisy spaces), LEVEL (-18 dBFS default) and
   TAIL (how long to keep recording after the sweep: longer than the space
   rings, 4 s default, 8 or 12 s for churches and tanks).
3. Press CAPTURE. A warning says how loud the sweep is: turn the monitors
   down first, then press START (or CANCEL).
4. Three quiet beeps count down, then the sweep plays on the track's output
   (the dry signal and the reverb are muted during the capture, so there is
   no feedback) while the microphone input is recorded. The screen shows the
   progress and the microphone's peak level: if it says CLIPPING, lower the
   microphone gain; if VERY QUIET, raise the sweep level or the gain.
   CANCEL stops at any time.
5. After the tail, the recording is turned into an IR (below), saved as a
   32-bit float WAV in `~/.local/share/nirux-audio/spaces/Captures/` named
   `Capture YYYY-MM-DD HH.MM.SS` (UTC), loaded, and Space switches to File.
   A mono microphone (or the same signal on both inputs) gives a mono IR, a
   stereo pair a stereo IR.

**Recording elsewhere** (a phone, a field recorder, another computer):

1. SAVE SWEEP writes the sweep with the current length and level to
   `~/.local/share/nirux-audio/space-sweeps/` (for example
   `NIRUSPACE sweep 4 s 48 kHz -18 dB.wav`).
2. Play that file through a speaker in the space and record it with any
   recorder: start recording before the sweep starts and stop a few seconds
   after it has rung out. Any sample rate from 44.1 kHz up works (the sweep
   runs from 20 Hz to 19.8 kHz at every such rate).
3. In NIRUSPACE set SWEEP to the same length, then click "Make IR from a
   recorded sweep" and import the recording (WAV, mono or stereo, up to 60 s
   are read). The IR is saved as `<recording name> IR.wav` in
   `spaces/Captures/` and loaded.

How the IR is made (`src/sweep.rs`): an exponential sine sweep (Farina)
from 20 Hz to 19.8 kHz (0.45 of the rate below 44.1 kHz) with a 50 ms fade
in and a 10 ms fade out. The recording's spectrum is divided by the sweep's
with regularisation (1e-6 of the peak inside the swept band, rising to 0.1
outside it). Harmonic distortion from the speaker lands before the IR's
start and is cut off. The IR is cut from 2 ms before its loudest point to
where its level in 20 ms windows sinks to 6 dB above the noise floor (the
mean of the last quarter), faded at both ends, and normalised to -1 dBFS.

## How it works

- **Convolver** (`src/conv.rs`): non-uniformly partitioned, zero latency.
  The first 128 taps are a direct dot product per sample. Then FFT levels:
  128-sample blocks for IR samples 128 to 2048 (computed at once when a
  block is complete, as NIRUNAM's cab does), 1024-sample blocks for 2048 to
  16384 and 8192-sample blocks for the rest. Those two levels start two
  blocks into the IR, so their output is first needed one block after the
  input block is complete: the FFT, the multiply-adds (one step per
  partition) and the inverse FFT are spread evenly over that block. Both
  channels share each complex FFT; spectra are stored with real and
  imaginary parts apart so the multiply-adds vectorise. Routes cover mono,
  stereo and true stereo. Long silence (the IR length plus three 8192
  blocks) skips all work; the state is exactly zero then, so the tail
  resumes exactly. All buffers have their pages written when built, so the
  audio thread never takes a page fault.
- **FFT** (`src/fft.rs`): a radix-2 FFT with contiguous per-stage twiddle
  tables and a merged first two stages; about 3x faster than the kit's
  general FFT (306 us against 862 us for 16384 points here).
- **Loader thread** (`src/engine.rs`): reads and resamples files, generates
  the built-in spaces (cached), shapes, normalises, prepares the spectra and
  hands a finished convolver to the audio thread through a `try_lock` slot.
  The audio thread keeps the previous convolver for up to 0.5 s, fed silence
  so its tail rings out naturally while it fades; then it goes back through
  another slot and is freed on the loader thread. Nothing is allocated,
  locked (blocking) or freed in `process`. Capture jobs (sweep, recording
  buffers) are allocated on the loader thread, run on the audio thread and
  come back the same way.
- **Shaping** (`src/ir.rs`): Decay below 100 % multiplies by a falling
  exponential so RT60 scales exactly. Above 100 % the decay is taken out
  (up to the noise floor or -54 dB), the late sound is continued with grains
  of itself (sine windows at 50 % overlap, random positions and signs, so
  the power stays constant and the colour of the tail is kept), and the
  slower decay is put back in; the IR grows by the same factor (at most
  20 s). Measured: 50 %, 200 % and 300 % give RT60 0.60, 2.37 and 3.59 s
  for a 1.2 s IR.
- **Built-in spaces**: three bands of decorrelated noise per channel, each
  with its own RT60, a build-up, early reflections, flutter echoes (Iron
  Tank, Tunnel, Bunker) and ringing modes (Iron Tank, Bunker). RT60 (T20):
  Stone Hall 2.7 s, Iron Tank 4.2 s, Tunnel 4.8 s, Chamber 0.7 s,
  Cathedral 7.6 s, Bunker 1.8 s.
- Capture settings are saved with the project in `Shared::data` (3 words);
  capture state and commands go through `Shared::scope` (not saved, so a
  project can never start a sweep when it opens).

## Cost (release, this machine, 48 kHz)

- Convolver alone, stereo, 128-sample blocks: 128 taps 0.16 %, 2048 taps
  0.40 %, 16384 taps 0.68 %, 6 s 1.20 %, 20 s 1.92 % of one core; the
  slowest block about 0.3 ms (an 8192 level's FFT step) of the 2.67 ms a
  block lasts.
- The whole plugin with a 6 s stereo IR, pre-delay, filters and ducking:
  1.5 % of a core measured alone (2.7 % while the other tests run on the
  same machine), mean 61 us per 128-sample block, slowest 0.57 ms. The
  test (`cost_is_low`) requires under 4 % and every block under 1 ms (the
  least of three passes, so another program interrupting once does not
  count). A 20 s stereo IR: about 3 % under the same load.
- After an IR change the old convolver runs for up to 0.5 s more (twice the
  cost for that moment).
- Memory: about 20 MB for a 6 s stereo IR's spectra and input history,
  60 MB for 20 s; true stereo IRs double the spectra.

## Tests

`cargo test -p niruspace --release` (30, one benchmark ignored):

- `conv`: equals direct convolution (f64 reference) for IRs of 50 to 30000
  taps, mono, stereo and true stereo, blocks of 1 to 1024 samples (error
  below 2e-5 of the peak); skipping silence and resuming is exact.
- `fft`: matches the kit's FFT, inverse round trip.
- `ir`: RT60 measurement, shaping (decay 50/200/300 %, length, trim, reverse,
  loudness), built-ins distinct and stereo; Mono Spread (correlation at 50
  and 100 %, the mono sum is the IR, equal bass and level left and right,
  the direct sound centred, identical twin channels count as mono, real
  stereo untouched); through the plugin a mono file gives side/mid energy
  0.88 at full Spread (0 without) and Width 200 % widens it further.
- `sweep`: the deconvolution recovers a known two-channel room (with a 700
  sample delay, -80 dB noise in the recording) to -57 and -61 dB error; the
  cut starts 2 ms before the direct sound; a mono recording gives a mono IR.
- `wav`: every format, four channels; files written and read back exactly,
  resampled to the host rate.
- Plugin: latency reported (0) equals measured, with and without pre-delay;
  true stereo routing; a 20 s IR is stable (no NaN, bounded) and affordable;
  cost; silence in gives silence out and every built-in space at 44.1 to
  192 kHz with extreme settings stays finite and dies away to exact silence;
  width, high cut, swap and ducking measured; presets level matched
  (-2.9 to +1.2 dB) and distinct (RT60, length, decay shape); picking a file
  switches Space; a capture end to end (the plugin plays the sweep into a
  simulated room of two echoes, records it, the loader makes, saves and loads
  the IR, whose echo is measured at the right time and level); "Make IR from
  a recorded sweep" from a 44.1 kHz WAV with leading silence; presets parse
  with known keys; every parameter has help; the editor uses every parameter
  without overlaps; the displays redraw when their state changes.

Tests write files only under a temporary `XDG_DATA_HOME`.

## Editor

900 x 520 (the IR screen, the capture tool and two file choosers do not fit
820 x 480). Pictures checked in niru-noir, niru-carl-larsson, niru-nord, the
presets menu and the capture states (`snap ... - warn|countdown|sweep|work`,
`builtin` for a built-in space): no overlaps, a moving frame about 0.2 ms.

## Not done / ideas

- Spread works on mono IRs only; it does not narrow or re-widen real
  stereo IRs (Width does that).
- The capture records whatever the host delivers; round trip latency only
  moves the IR's start, which is cut anyway.
- Not run in a real REAPER session with a speaker and microphone here; the
  capture path is tested end to end with a simulated room.
