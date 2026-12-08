# NIRUCOMP: notes

NIRUCOMP ("COMPRESSOR") is a stereo compressor with five characters:
Clean (VCA), FET, Opto, Tube (vari-mu) and Smash. It is made for fat
drums and beats, death and doom vocals, bass, guitar walls, drones and
buses in dark ambient, death industrial, doom, pagan and goth, and it
works as an everyday compressor on anything. It has a sidechain input, so
it is CLAP and VST3 only (no LV2 build, like NIRUGATE).

## Signal flow

```
in ──┬──────────── look-ahead delay ──┬── gain (and Thick low band) ── makeup ── colour ──┬─ mix ── output
     │                                 └──────────────────── dry ─────────────────────────┘
     └─ key (input or sidechain) ─ high-pass ─ detector ─ curve ─ ballistics ─ punch ┘
```

- The detector reads the undelayed key, the audio goes through the
  look-ahead delay, so with look-ahead the reduction is in place when a
  hit arrives. The dry signal for Mix comes from the same delay, so the
  blend never combs.
- The gain computer and the ballistics work in dB, per channel, and
  share one gain when Link is 100 %.
- Every stage is a gain or a filter of the input, so silence in gives
  silence out. The colour's DC blocker rings out in about 0.3 s, which
  `tail_samples` reports (plus the look-ahead).
- Nothing allocates after `new`; the look-ahead buffer has room for 6 ms
  at the running rate from the start.

## The characters

Each character is a detector, a knee, a release law and a colour circuit.
Drive at 0 % is clean in every character; the dynamics alone make the
feel. The display's curve is the true static curve of each character
(tests measure it).

| Character | Detector | Knee | Release | Colour (Drive) |
| --- | --- | --- | --- | --- |
| Clean | peak, held 12.5 ms | as set | one-pole in dB | gentle odd harmonics |
| FET | raw peak, every sample | half the setting | one-pole in dB | 2nd and 3rd harmonics, more as it works harder |
| Opto | RMS, 4 ms | setting + 6 dB | two stages with cell memory | gentle even harmonics |
| Tube | RMS, 10 ms | setting + 12 dB | one-pole in dB | strong even harmonics, more as it works harder |
| Smash | raw peak, every sample | a quarter of the setting | a straight line, 10 dB per release time | hard cubic ceiling |

- **Clean (VCA)**: precise, for bus glue and anything that should just be
  controlled. The 12.5 ms peak hold (copied from NIRUGATE) keeps the gain
  from rippling on low notes down to 41 Hz, so Clean stays clean on bass
  even with short releases. Releases start after the hold.
- **FET**: fast and aggressive. The detector reads every sample, so with
  a short attack the reduction grabs inside the first half wave and with
  a short release it rides the waveform of low notes (the grit of the
  hardware at its fastest settings). Its harder knee and harmonics that
  grow with the reduction give the bite. **All-in** is the "all buttons"
  mode: the ratio becomes at least 20:1, beyond 6 dB over the threshold
  the curve over-compresses (the output falls 0.3 dB per dB, louder in is
  quieter out), 35 % of Punch lets the first spike through, and 25 % of
  Drive is added. It works in every character but is made for FET.
- **Opto**: program dependent and smooth, for vocals, bass and anything
  that should not be heard working. Release has two stages: the reduction
  falls fast (half the release time) down to the cell's memory, then
  slowly (six times the release time) with it. The memory follows the
  reduction up in about 1.2 s and lets go in 2.5 s, so a short peak
  releases quickly and long, hard compression lets go slowly, like an
  optical cell that has warmed up. Measured with release 200 ms: 111 ms
  to 63 % recovery after a 40 ms burst, 1120 ms after 3 s.
- **Tube (vari-mu)**: the soft one, for masters, drones, pads and warm
  vocals. The knee is 12 dB wider than the setting, so the ratio grows
  gradually with the level, and the RMS detector is slow and smooth. The
  even harmonics of its colour grow as it works harder.
- **Smash**: for room mics and drum crush. A raw peak detector, a very
  hard knee and a release that climbs back in a straight line (10 dB per
  release time), so the room breathes back audibly between the hits. The
  colour is a hard cubic ceiling with up to 4 times the input gain.

**Auto release** (any character): the release time is scaled from 0.25
times (after short peaks) to 3 times (after reduction that has been held
for a while), from a one second average of the reduction. Measured with
200 ms: 74 ms to 63 % after a 30 ms burst, 614 ms after 3 s.

## Parameters

| Parameter | Range | Notes |
| --- | --- | --- |
| Character | Clean, FET, Opto, Tube, Smash | switching fades the colour over 10 ms; the reduction carries on |
| Threshold | -60 .. 0 dB | levels are dBFS peak (an RMS detector reads a sine at its peak) |
| Ratio | 1 .. 20 | 20:1 is limit-like |
| Attack | 0.02 .. 200 ms | the time constant of the reduction rising (measured exactly) |
| Release | 5 .. 3000 ms | the time constant (or the line for Smash) of it falling |
| Auto release | on, off | program dependent, see above |
| Knee | 0 .. 24 dB | quadratic soft knee; each character changes it (table) |
| Makeup | -12 .. +24 dB | gain after compression; a trim on top of Auto makeup |
| Auto makeup | Off, Riding, Static | Riding: measured level matching; Static: from the curve (default for new instances); see below |
| Mix | 0 .. 100 % | parallel (New York) compression |
| Drive | 0 .. 100 % | the character's colour circuit |
| All-in | on, off | all buttons in |
| Key high-pass | Off, 20 .. 500 Hz | 12 dB/oct on the detector only |
| Key source | Internal, Sidechain | falls back to Internal when no sidechain is connected |
| Key listen | on, off | hear the filtered key (through the same delay) |
| Link | 0 .. 100 % | 100 %: one reduction for both sides |
| Look-ahead | Off, 1, 3, 6 ms | the latency is reported exactly; a change restarts the plugin |
| Punch | 0 .. 100 % | holds the reduction off at the start of each hit |
| Thick | 0 .. 100 % | the lows under 120 Hz get less reduction |
| Output | -24 .. +24 dB | |

All settings that change the sound are smoothed with two one-poles in a
row (10 ms each), so a jump becomes an S-curve without the corner a
single one-pole leaves. Tests jump the threshold by 30 dB, the mix,
makeup, output, auto makeup and the character on a 150 Hz tone and find
no step above the character's own roughness. When nothing moves, the
smoothing is skipped.

- **Punch**: two followers of the key, one fast (0.1 ms) and one slow
  (12 ms); while the fast one is above the slow one (the start of a hit)
  the reduction is lifted, by up to Punch, fading in over 10 dB of
  difference. Tested: the first 5 ms of a hit come through 6 dB louder
  at 100 %, and the rest of the hit is compressed as before.
- **Thick**: a 2nd order low-pass at 120 Hz splits the lows off the
  delayed signal; they get the reduction times (1 - Thick). The two parts
  sum back to the input exactly when the gains are equal. Tested at 100 %:
  a 40 Hz tone stays within 1.5 dB while 2 kHz is reduced 20 dB.
- The key high-pass is a direct form I section in f64 (copied from
  NIRUTAPE's `filter.rs`), so it can move without the small steps the
  kit's transposed biquad makes when its coefficients change.

## Auto makeup

Three choices. **Static** (the default for a new instance since 0.16) is
worked out from the curve: the reduction the threshold, ratio and knee give
a loud track's peaks (-10 dBFS on the detector) is made up once. It follows
the settings and never the music, so quiet passages stay quiet and nothing
pumps the level. **Riding** (the On of 0.15 and earlier; saved projects and
the factory presets keep it) is the measured match below. **Off** leaves the
level to Makeup.

Riding is honest level matching, not the usual guess from the threshold
and ratio: NIRUCOMP measures the long-term power of the input and of the compressed
signal (1.5 s averages; at the start a growing window, the last third of
the time so far, so it is right within a moment) and applies the square
root of their ratio, up to +30 dB. The colour circuit gets its own
measured correction, so heavy drive does not change the level either.
Silence leaves the ratio as it was. Both gains glide (30 ms), so switching
Auto makeup or Drive never steps. Makeup adds to it as a trim. With Mix
below 100 % the compressed part is matched, so the blend stays at the
input's level too.

Measured: a sine 22 dB over the threshold at 4:1 comes out within 0.3 dB
of the input in all five characters, with and without 60 % drive; the
drum test material within 0.6 dB at 100 % and 50 % mix; Makeup -3 dB
gives -3.0 dB. Because it follows the measured level it settles in about
1.5 s after big changes of the threshold or ratio (the display shows the
amount, "AUTO +4.2 DB").

## Display and meters

- History (4 s, 200 columns of 20 ms): the input peak as a dim line, the
  output peak as a lit line, and the gain reduction as a filled area
  hanging from the top (0 to 24 dB), with a reduction bar at the right
  and read-outs (key source, look-ahead, auto makeup).
- Transfer curve (-60 to 0 dBFS): the static curve of the character with
  its threshold, ratio, knee (a faint band) and all-in dip, the unity
  line, and a dot at the detector level and the reduction now (it leaves
  the curve while the attack and release move).
- Input and output VU meters and the kit's reduction lamps.
- Hover help on every parameter and on every part of both displays.
- Cost: the still parts are drawn once into the faceplate; a moving frame
  (both displays changing) takes about 0.4 to 0.5 ms of CPU at 100 %
  scale (tested under 1 ms). The history draws two columns per point and
  no filled input area, which halved its cost.

## Costs

Measured with thread CPU time (`clock_gettime(CLOCK_THREAD_CPUTIME_ID)`),
best of 20 runs, 48 kHz stereo, everything on (link 50 %, key high-pass,
3 ms look-ahead, punch, thick, drive, auto release, auto makeup, a
sidechain connected): 0.50 to 0.53 % of one core in every character.
Plain settings cost about 0.25 %. The test fails above 1.5 %.

Fast log2 and exp2 come from NIRUGATE (originally NIRUVOC's `chain.rs`);
exp2 truncates instead of calling `floor`. The auto makeup ratios are
recomputed every 16 samples.

## Presets (37)

Every preset has a one-line comment and is level matched by measurement:
on the test material (a kit with kick, snare, hats, bass and pad at 120
BPM) each comes out within 0.75 dB of the input (most within 0.3 dB).
Their frame levels and top end differ from the input by 0.27 dB or more
on average and from every other preset by 0.38 dB or more (tests).

- Start: Init.
- Drums: Fat Kick, Kick Punch, Snare Crack, Fat Snare, Tom Thunder, Room
  Smash, Drum Bus Glue, Parallel Drum Crush, NIRUBEAT Machine Bus,
  Industrial Squash, Doom Drum Weight, Overheads Tame.
- Beats and buses: Beat Glue, Kick Pump (sidechain from the kick), Mix
  Bus Glue, Master Gentle (1 ms look-ahead).
- Vocals: Clean Vocal Level, Death Growl Wall, Doom Chant, Whisper
  Upfront, Backing Vocals, Goth Baritone.
- Bass: Bass Even, Goth Bass Pick, Sludge Bass, Bass Under Kick (sidechain
  from the kick).
- Guitars: Guitar Wall, Clean Guitar Sustain, Acoustic Strum.
- Synths and pads: Pad Breathe, Drone Glue, Synth Lead.
- Dark: Crypt Pump, All Buttons Ritual, Black Tape Crush, Funeral Swell.

## Tests

`cargo test -p nirucomp --release` checks: silence in gives silence out
and decays to nothing after sound; the measured static curve of every
character (with and without all-in) against its formula, and Clean against
the textbook; all-in over-compresses; attack and release times measured
on DC steps at 44.1, 48, 96 and 192 kHz; Opto's two-stage release, auto
release, Smash's straight release; softer knees for Opto and Tube; auto
makeup accuracy; the sidechain key, its fallback and key listen; the key
high-pass; stereo link; Thick; Punch; look-ahead latency equal to the
measured delay at every rate and choice, and that it catches a hit;
moving settings without clicks; stability at extreme settings at 44.1 to
192 kHz with denormal-sized input; the same reduction at every rate;
preset levels and distinctness; preset files and parameters (keys,
ranges, help under 40 characters, no long dashes); hover help over both
displays; the editor layout (no overlaps, every parameter used); the
scope; the frame cost; the DSP cost; the fast maths; the copied filter
against the kit's.

## Limits

- No oversampling: the colour circuits are low-order polynomials (up to
  the 3rd harmonic until their ceiling), so aliasing is low, but heavy
  Smash or Tube drive on bright material does alias a little. This keeps
  the plugin at zero latency without look-ahead.
- FET and Smash read the raw peak: with very short attack and release on
  low notes they ride the waveform, which is their sound but not clean.
  Use Clean or Opto for transparent bass control.
- Riding auto makeup follows the measured level, so it takes about 1.5 s to
  settle after a big change of threshold or ratio, and it matches power
  (RMS), not perceived loudness weighting.
- The sidechain needs CLAP or VST3 and a host that routes it (REAPER:
  track channels 3-4 to the plugin's sidechain input).

## Multiband (0.16)

Bands = Multiband splits the input with fourth-order Linkwitz-Riley
crossovers at X low and X high (the high one kept at least an octave above
the low one). The low band also passes the upper crossover's all-pass, so
the three bands sum to an all-pass of the input: flat in level (tested
within 0.1 dB from 40 Hz to 16 kHz), not in phase, so Single and
Multiband do not null. Each band is a full copy of the compressor engine
with the plugin's settings and its threshold moved by Low, Mid or High
thr: character, ballistics, punch, makeup (Static makeup per band),
colour and mix all work per band. The display follows the middle band,
with the other bands' reduction and the whole signal's levels folded in.
Switching Bands crosses over in 20 ms; the incoming path starts from the
outgoing one's detector and reduction. Single runs the one engine exactly
as before 0.16 (tested sample for sample). Cost: up to four engines while
crossing over, three in Multiband.
