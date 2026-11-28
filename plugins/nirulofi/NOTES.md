# NIRULOFI: LO-FI MEDIA

The sound of old and broken media and small devices, for vocals, drums,
synths, samples and whole mixes: an old sampler, broken media (dropouts,
stutters, stretches), a medium with its own generated noise (vinyl,
shellac, AM radio, shortwave, a low bit-rate codec, an optical film
soundtrack, VHS) and a playback device (pocket radio, telephone,
intercom, megaphone, walkie-talkie, television, radio cabinet). Made for
dark ambient, death industrial, lofi noir, retro dark, pagan and goth.

Tape is not here on purpose: NIRUTAPE has tape saturation, wow, flutter
and hiss. NIRUDARK's Rust and Static modules are blunt tools inside a dark
effects chain (a crusher and a noise layer); NIRULOFI models specific
media and devices, with their bands, mechanics, noise and failures.

## Signal flow

```
in -> Sampler (bits, rate, anti-alias) -> Broken media (drop, stutter,
stretch) -> Medium (band, movement, curve, its noise bed) -> Speaker
(band, resonances, overdrive, rattle) -> Mix with the dry input -> Output
-> safety soft limiter (transparent below 0.95) -> out
```

Controls are smoothed and filters designed once per sub-block of 32
samples (redesigns only when a value moved). Mix and Output ramp per
sample. A change of medium or speaker crossfades over 30 ms from the old
one to the new one, which starts with clean state. No latency, no
allocation, locking or I/O in `process`.

## Parameters

| Parameter | Range | What it does |
| --- | --- | --- |
| Medium | Off, Vinyl, Shellac, AM Radio, Shortwave, Codec, Film, VHS | What carries the sound |
| Age | 0 to 100 % | Wear: duller top, more crackle, more lost packets, deeper static |
| Drift | 0 to 100 % | Wow, warp, tuning drift, fading and flutter of the medium |
| Band | -100 to +100 | Narrows or widens the medium's band (0.8 octave each way) |
| Speaker | Off, Pocket, Phone, Intercom, Megaphone, Walkie, TV, Cabinet | The device it plays from |
| Drive | 0 to 100 % | The device's overdrive (16 to 30 dB of drive, level compensated) |
| Rattle | 0 to 100 % | A loose cone's buzz when loud lows push it |
| Size | -100 to +100 | A larger (down to 0.54x) or smaller (up to 1.87x) speaker |
| Bits | Off, 16, 14, 12, 10, 8, 6, 5, 4, 3, 2 | Sampler bit depth, no dither |
| Rate | 1 kHz to 48 kHz (Off at the top) | Sampler rate, sample and hold |
| Anti-alias | None, Vintage, Clean | Filters around the sampler |
| Dropout, Stutter, Stretch | 0 to 100 % | The chance of each glitch |
| Grid | Free, 1/2, 1/4, 1/8, 1/16, 1/8T, 1/16T | Glitches free or on the song's grid |
| Seed | 1 to 32 | Which glitch pattern (repeatable) |
| Amount | 0 to 100 % | Everything from clean (0) to the full setting (100) |
| Noise | -40 dB (Off) to +20 dB | The medium's own noise, separate from the processing |
| Noise Mode | Always, Follow (default) | Follow: the noise bed stops with the input (the Follow lamp in Master) |
| Mix | 0 to 100 % | Dry and lo-fi blend |
| Output | -24 to +24 dB | Output level |

Amount is a macro, not a blend: every band edge moves in log frequency
from wide open (10 Hz, 21 kHz) to the medium's or device's edge, every
resonance, curve, drive and movement depth scales with it, the sampler's
bits and rate move toward 24 bits and twice the host rate, and the glitch
chances scale with it. So turning it down never combs against the dry
signal the way Mix can. The Noise level is not touched by Amount. At
Amount 0 the output is within 0.5 dB of the input and every half-octave
band within 1.5 dB (tested).

## Noise Mode

The medium's noise bed (crackle, frying, static, hum, grain, hiss) is
generated, so it would play from silence. Noise Mode decides when:

- Follow (the default, and what a saved state without the key gets): a
  follower on the dry input, before anything else in the chain, keeps
  the bed at full level while the input is above -60 dBFS (quiet reverb
  tails still count), holds it 1 s after the input goes quiet (no pumping
  between notes or phrases), then fades it out over 2 s along a smooth S
  curve, like a record or a tape running down. When the input returns
  the bed comes back over 50 ms, without a click. The gain is worked out
  per sample and reaches the medium as a straight line per 32-sample
  sub-block. With the bed faded out its generators are not run at all.
  The plugin then reports no noise of its own (`self_noise` is false), so
  once the output has been silent for two seconds the kit lets the host
  put it to sleep; the reported tail is 3.2 s (hold, fade and a margin)
  so a host does not cut the fade short. Waking needs nothing: the bed
  is at zero and fades in with the new input.
- Always: the bed plays all the time, as before, and the plugin keeps
  the host from putting it to sleep.

The walkie's squelch noises are left as they are: the squelch already
gates itself on the signal it hears. With a loud bed in Follow the
squelch stays open (with its faint carrier hiss) until the bed has faded
under it, then closes with its usual burst, like a radio letting go.

Tested: in Follow the output is silent (under -120 dBFS) 3.5 s after the
input stops, for every medium and every preset, and the kit reports the
plugin silent two seconds after that; the bed is back within 100 ms of
a -54 dBFS input with no step larger than a quarter of the bed's own
around the onset; Always keeps the bed level in silence; a state
without the key loads as Follow.

## The sampler

Sample and hold with a phase accumulator at any rate, then a mid-tread
quantiser that clips at full scale (silence stays silent). Anti-alias:
None (no filter: the input aliases and the steps image, the gritty,
metallic early sampler sound), Vintage (12 dB/oct in at 0.5 of the rate
and out at 0.42: some alias, a soft top, the warm 12-bit sampler with a
sweepable filter), Clean (24 dB/oct Butterworth in and out at 0.45 of the
rate). Measured: a 15 kHz tone held at 8 kHz folds to a strong 1 kHz alias
with None (over 40 % of the tone's level) and is gone with Clean (below
-40 dB); 4 bits leave an error of step/sqrt(12).

## Broken media

A 4 second history buffer; the live signal is never delayed.

- Dropout: the signal falls silent (3 ms in, 6 ms out).
- Stutter: the last slice before the event repeats (2 ms window at each
  end of the slice), like a skipping CD or a stuck groove.
- Stretch: the read head slows from normal speed to 0.15 to 0.55 of it,
  so the sound drags down in pitch, then fades back to live.

Free: decisions every 80 to 580 ms from a generator seeded by Seed (and
restarted by reset, so a render from the start is repeatable); events
last 50 to 400 ms (stutters and stretches twice that). Grid: at every step
boundary a hash of the seed and the step's number in the song decides;
stutter slices are a half, a quarter or an eighth of the step, dropouts a
whole, half or quarter step. The same song position plays the same
glitches wherever playback starts (tested). Without a playing host the
grid runs on the plugin's own clock at the host tempo (120 when unknown).
The chance per step is (knob)^1.5 x Amount.

## The media

| Medium | Band (at Age 0 to 100) | Movement (Drift) | Curve | Noise bed (Noise 0 dB, Age 50) |
| --- | --- | --- | --- | --- |
| Vinyl | 22 Hz, 18 to 6 kHz (24 dB/oct), +1.5 dB at 110 Hz | warp wow at 33 1/3 rpm (0.556 Hz) with a second harmonic, up to 0.5 % | groove distortion of the highs above 4 kHz, image narrows with Age | crackle (power-law sizes), pops, faint hiss, rumble: -42 dBFS RMS |
| Shellac | 160 Hz to 5.2 to 3.2 kHz, horn peaks 750 Hz and 2.3 kHz, mono | 78 rpm wow (1.3 Hz), up to 0.7 % | heavy, slightly even | dense frying crackle, hiss swishing once per turn, pops: -37 dBFS |
| AM Radio | 120 Hz to 4.6 to 3.2 kHz, mono | slow fading (receiver AGC lifts the static as it fades) | broadcast compressor (ratio about 3:1 above -24 dBFS, up to +8.6 dB for quiet parts), detector curve | static, crashes in bursts, a 3.15 kHz heterodyne, buzzing 50 Hz hum: -43 dBFS |
| Shortwave | 330 Hz to 2.9 to 2.2 kHz, mono | mistuned single-sideband shift up to 55 Hz wandering, plus 12 Hz x Age; deep fading | multipath comb 0.6 to 2.4 ms moving (selective fading), compressor | louder static, crashes, two sliding whistles: -37 dBFS |
| Codec | 40 Hz to 11 to 3.5 kHz (24 dB/oct) | none | 8 sub-bands, levels quantised per 20 ms frame (1 to 9 dB steps), bands under the masking threshold dropped, random band drops; lost packets (up to 30 % at Age 100) concealed by repeating the last frame | bit-error clicks: -60 dBFS |
| Film | 70 Hz to 7.5 to 4 kHz, 2.6 kHz dip, mono | wow 1.7 Hz plus 24 Hz frame flutter | hard optical clipping | grain hiss, dust, projector clatter at 24 frames a second, 50 Hz hum: -42 dBFS |
| VHS | 90 Hz to 10 to 5 kHz, head bump at 180 Hz, mono | 0.9 Hz wow, 6.3 Hz flutter, mostly random | mild | bright hiss, 50 Hz head-switching buzz, 15.625 kHz line whine: -44 dBFS |

How:

- Movement is one modulated delay per medium (no latency: the delay
  only grows from zero, like NIRUTAPE's wow), its length interpolated
  linearly across each sub-block. Periodic and random parts are mixed
  per medium (Film and VHS are mostly random).
- The shortwave shift is a frequency shifter: Olli Niemitalo's polyphase
  IIR Hilbert pair (two chains of four second-order all-passes, the first
  one delayed by a sample) and a rotating phasor. Within 1.7 degrees of
  quadrature from 300 Hz to 8 kHz at 48 kHz (tested); measured shift
  1012 Hz for a 1 kHz tone at 12 Hz.
- The codec runs without latency: eight band-passes (150 Hz to 14 kHz,
  Q 1.2) in a vectorised bank; the output is the input plus the sum of
  (gain - 1) x band, so at unity gains it is exactly the input. Per frame
  each band's level is measured and quantised; the gain applied is the
  quantisation error (the warble). Bands more than 42 - 30 x (Age x
  Amount) dB under the loudest vanish (the holes). Packet loss is decided
  per frame; a lost frame plays the last good one (fading 0.8 per repeat,
  2 ms crossfades), which gives the robotic buzz.
- Crackle is generated: a chance per sample for a tick whose size is
  drawn from a cubic power law (many small, few large), shaped by a
  700 Hz to 7 kHz band, plus rarer round pops (a 1.6 kHz low-pass, DC
  removed). xorshift sources never repeat within a day; no two 1 second
  windows of a 12 s bed correlate above 0.6 (tested; hum and clatter are
  periodic on purpose).

Levels: each medium has a measured makeup so that it plays at the input's
loudness (K-weighted, BS.1770 style, within 0.4 dB at Ages 0, 40, 80 on a
music-like test signal). Every random source restarts from its seed on
reset, so a render from the start is identical every time (tested).

## The devices

All mono. A high-pass and a low-pass (24 dB/oct each), two bells, and the
device's overdrive with its level compensated (1/drive gain after the
curve). Size multiplies every frequency by 2^(0.9 x Size).

| Device | Band | Resonances | Overdrive |
| --- | --- | --- | --- |
| Pocket | 420 Hz to 4.5 kHz | +7 dB 1.1 kHz, +3 dB 2.8 kHz | class-B crossover distortion, then the supply limit |
| Phone | 300 Hz to 3.4 kHz | +4 dB 1.7 kHz | carbon microphone curve; the line is 8 kHz, 8-bit mu-law (G.711 style) with filters before and after the converter |
| Intercom | 450 Hz to 3 kHz | +6 dB 900 Hz (Q 3.5, boxy), +4 dB 2.2 kHz | hard clip |
| Megaphone | 550 Hz to 4.2 kHz | +9 dB 1.3 kHz, +6 dB 2.8 kHz, throat reflection 0.6 ms | hard clip, lowest ceiling |
| Walkie | 380 Hz to 2.7 kHz | +5 dB 1.5 kHz | hard clip; a squelch that shuts below -40 dBFS and closes with a 170 ms burst of noise 120 ms after a phrase, a click when it opens |
| TV | 180 Hz to 6.5 kHz | +4 dB 3 kHz, +3 dB 220 Hz cabinet boom | soft |
| Cabinet | 75 Hz to 5.5 kHz | +5 dB 140 Hz, -3 dB 1 kHz | valve-like, soft and even |

Rattle follows the lows of the device's input (the cone is pushed by
lows the box cannot play): above an envelope of 0.12 it adds a
high-passed, clipped buzz. The walkie's squelch noises follow the Noise
level (Off silences them). Device makeups are measured the same way as
the media (within 1.3 dB from Drive 0 to 80).

## The display

980 x 560 editor. The screen shows the medium on the left: a turntable
(the record turns at its speed, a spark at the stylus on each crackle and
pop) or a gramophone with its horn; a radio dial whose needle moves with
the shortwave mistuning and a signal meter that falls as the station
fades; the codec's last 24 packets (lost ones in red) and its eight band
gains; a film strip running at 24 frames with the optical soundtrack as a
variable-area trace; a VHS cassette with turning hubs. Beside them the
recent output as an envelope, on the right the device (its grille glows
with the level, the walkie's lamp shows when it is open), and a status
line: medium, Age, Drift, Amount, the sampler, the glitch now playing,
grid and seed. Hover help covers every spot of the screen.

The kit draws `draw_display_background` once per theme, but this still
picture depends on the medium and the device, so `draw_display` draws it
on the first frame after a change and keeps the pixels (a small cache per
medium, device, theme and size, eight entries); every later frame copies
them back and draws only what moves. A moving frame of the whole editor
takes 0.15 to 0.46 ms (snap example, every theme).

## Factory presets (26)

Level-matched by measurement: every preset within 0.7 dB of the input
(K-weighted, on a music-like signal), the Output values trimmed from the
measurements. Distinct by test: on the program and on two steady tones,
every pair differs by more than 3 dB in at least one half-octave band (or
in how much the level moves).

- Start: Init
- Vocals: Payphone Ghost, Megaphone Sermon, Intercom Confession, Last
  Transmission, Shellac Choir
- Drums: Broken Sampler Drums, Twelve-Bit Crypt, Skipping Disc Beat,
  Pocket Radio Drums
- Synths: Haunted Radio Pad, Dead Channel, VHS Nightmare, Numbers Station
- Samples: Dusty Crate, 1930s Gramophone, Cold War Film Reel, Eight-Bit
  Ghosts
- Mix bus: Noir Vinyl Bus, Late Night AM, Old Cinema, Jukebox in the Next
  Room
- Broken: Dying Stream, Bit Rot, Warped and Worn, Signal from the Crypt

Noise Mode: the presets where the noise is the point play their bed
always: Last Transmission, Haunted Radio Pad, Dead Channel, Numbers
Station, Late Night AM and Signal from the Crypt. Every other preset
follows the input, and its bed sits at least 20 dB under the program
(K-weighted, tested). To get there 1930s Gramophone went from +2 to
-7 dB, Warped and Worn from +4 to -2 dB and VHS Nightmare from +2 to
0 dB.

## Cost

Thread CPU time (`/proc/thread-self/schedstat`), 48 kHz stereo, a
music-like signal, release build, denormals flushed as in the host:

| Setting | % of one core |
| --- | --- |
| Medium Off, nothing on | 0.03 |
| Vinyl / Shellac / AM / Shortwave | 0.47 / 0.33 / 0.33 / 0.53 |
| Codec / Film / VHS | 0.30 / 0.33 / 0.30 |
| A device alone | 0.17 to 0.23 |
| Everything on (sampler, glitches, shortwave, walkie, rattle) | 0.77 |
| Heaviest preset (Signal from the Crypt) | 0.70 |

Memory: 4 s of stereo history for the glitches (8 MB at 192 kHz), small
delay lines and two 20 ms codec frames per medium instance (two
instances for crossfades).

## Limits

- The medium's crossfade and the glitch decisions are per sub-block or
  per sample, but a change of medium while another crossfade runs waits
  for it to finish (30 ms).
- The codec is a model of the artefacts, not a real codec: no transform,
  no pre-echo, so it costs no latency.
- Grid glitches follow the host's song position only while it plays; when
  stopped they run on the plugin's own clock.
- The Hilbert pair loses quadrature below about 200 Hz at 48 kHz, which
  the shortwave band (from 330 Hz) does not reach.

## Credits

`dsp.rs` copies `tanh_fast`, `soft_limit`, `Line`, `Svf`, `Lp1`, `Env` and
`Drift` from NIRUDARK's `util.rs`. The Hilbert pair uses Olli Niemitalo's
published polyphase IIR coefficients. The test layout (preset checks,
editor overlap check, cost) follows NIRUGATE's and NIRUDARK's tests.
