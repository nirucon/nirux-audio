# NIRUBASS notes

NIRUBASS is a physically modelled electric bass: seven basses in E, B
and F# standard with four or five strings, each strung for its tuning,
played from MIDI by a bassist that chooses strings and frets. The output
is a clean DI for NIRURIG (or any amp), with LOW END so F#0 reads on any
speaker. A CLAP and VST3 instrument (no LV2: instruments in the suite are
CLAP and VST3, and the suite's LV2 wrapper has no MIDI input), built into
NIRUDAW. Editor 940 x 492 logical pixels. Latency 0.

## Architecture

| File | Contents |
| --- | --- |
| `src/perform.rs` | The types shared with the bassist: tunings and layouts, `StringEvent`, `EventSink`, `PlayConfig`, `Performer` |
| `src/play.rs` | The bassist (from the `bass-play` branch): strings and frets like a player, legato, keyswitches, humanize, the tab NIRUDAW shows |
| `src/gauges.rs` | The strings of each tuning: gauge, tension, inharmonicity B and slack |
| `src/voices.rs` | The seven basses: scale, pickups (position, coil, growl peak), decay, frets, attack, body |
| `src/string.rs` | One vibrating string: the waveguide loop, stiffness, loss, the fret barrier, excitation, pickups, legato and slides, harmonics, damping, noises |
| `src/lowend.rs` | LOW END (overtones of the lowest band) and Low Cut |
| `src/transients.rs` | Attack, release, squeak, dead note and hand noises cut from CC0 DI recordings (16 short clips, 110 KB) |
| `src/engine.rs` | The parameters read, three voices per string, the pickup mix, body, DC block, LOW END, output; the event queue and the performer |
| `src/display.rs` | The neck: frets, inlays, the strings with their notes, the fretted notes lit |
| `src/params.rs` | The parameter table (20 rows, append only) |
| `src/analysis.rs` | Measurements for the tests and the comparison (partials and B, decays, third octaves, centroid) |
| `src/tests.rs` | The audio tests (see below) |
| `examples/compare.rs` | NIRUBASS measured against the CC0 recordings (the table below) |
| `examples/survey.rs`, `examples/extract.rs` | The survey of the recordings, the transient clips |
| `examples/listen.rs` | The listening set: one riff per voice and tuning |
| `examples/snap.rs` | Editor screenshots (offscreen) |

## The string

Each sounding note is a digital waveguide (one delay loop) with:

- **Stiffness.** Six first-order allpasses make the partials sharp as a
  real string's, f_n = n f0 sqrt(1 + B n^2), with B from the string's
  gauge, tension and scale (`gauges.rs`). The allpasses are designed per
  note (B grows with the square of the stopped frequency) so the
  fundamental stays in tune and a partial near 600 Hz lands on the law.
  The six reach about 80 % of B over the first 30 partials, so they are
  designed for 1.25 B.
- **Loss.** A gain and a second-order Butterworth low pass, designed from
  two decay times (at the fundamental and at 2.5 kHz): flat in the lows,
  steep in the highs, as the recordings show (flats lose their 8th
  partial ten times faster than rounds). The loss runs as a
  state-variable filter whose coefficients are ramped per sample, so a
  hand damping the string never clicks.
- **The frets.** A one-sided barrier: the swing toward the frets past the
  clearance is cut (softly, by the voice's contact), and the cut part,
  high passed, is the clank. Clearance shrinks with the fret and with the
  string's slack, so the F# and B strings clank on hard notes as real
  slack strings do; soft notes never touch.
- **Tension modulation.** The pitch rises with the string's energy by the
  slack: a hard note on a slack low string starts a few cents sharp and
  settles.
- **Excitation.** A smoothed step minus itself delayed by the pluck
  position (a comb), its width from the finger or pick and the velocity.
  The recorded attack (finger, pick, Jazz or flat) goes to the output
  with it.
- **Pickups.** Combs at the pickup's position with an aperture, sensing
  velocity, bent by the magnet's field (the Rickenbacker bridge pickup's
  growl), then the coil's resonance (low pass with Q) and a peak.
- **Fretless.** No barrier; the mwah is a peak that sweeps down after
  the attack and with the note's energy, as the string's buzz on the
  wood fades.
- **Articulations.** Hammer-ons tap the string at the new fret (a raised
  cosine, smooth in displacement and velocity), pull-offs pluck it.
  Slides step through the frets (the string length jumps at each fret,
  taking at least 3 ms) or glide on the fretless, with friction noise
  and fret clicks. Slide out, harmonics (the excitation at the node),
  dead notes (a damped pluck and a recorded thud), palm mute (short and
  dark), mutes and releases (with an open-string ghost when the finger
  leaves a fret, by the Noise knob).

Control runs every 16 samples on a sample clock, so any block size gives
the same samples. Three voices per string let a re-plucked note fade
under the new one.

## Strings per tuning

The basses are strung for their tuning (as a player would), so the low
strings are heavier and slacker in the lower tunings:

| Tuning | Strings | Gauges (low to high) |
| --- | --- | --- |
| E, 4 | E1 A1 D2 G2 | .105 .085 .065 .045 |
| E, 5 | B0 E1 A1 D2 G2 | .130 .105 .085 .065 .045 |
| B, 4 | B0 E1 A1 D2 | .135 .110 .085 .065 |
| B, 5 | B0 E1 A1 D2 G2 | .135 .110 .085 .065 .050 |
| F#, 4 | F#0 B0 E1 A1 | .180 .140 .110 .085 |
| F#, 5 | F#0 B0 E1 A1 D2 | .180 .140 .110 .085 .065 |

Tension follows T = unit weight x (2 x scale x f)^2 / 386.4 (lb, in),
unit weight 0.16 d^2 for rounds and 0.19 d^2 for flats; every string is
within 25 to 50 lb.

## The basses

| Voice | Scale | Pickups | Character |
| --- | --- | --- | --- |
| P-Bass Finger | 34" | split coil at 0.185 | round, mids forward |
| P-Bass Pick | 34" | split coil | brighter attack, more mids |
| Rickenbacker Finger | 33.25" | neck and bridge | hollow mids |
| Rickenbacker Pick | 33.25" | neck and bridge (growl) | the clank and growl |
| Jazz Bass | 34" | two single coils | the bridge pickup's bark |
| P-Bass Flatwound | 34" | split coil, flats | dark, short thump |
| Fretless | 34" | two single coils | mwah, glides |

The Wound switch puts flats on any bass (or rounds on the flatwound P).

## Parameters

Keys (what NIRUDAW and `play::setup()` read): `voice` (the order above),
`tuning` (E, B, F#), `strings` (4, 5), `wound`, `tone`, `pickup`,
`position` (Pluck, percent: 0 at the bridge, 50 the voice's home, 100
near the neck), `mute`, `noise`, `humanize`, `dynamics`, `age`,
`low_end`, `low_cut`, `output`, `bend_range` (a choice of 1, 2, 3, 5, 7
or 12 semitones), `a4`, `legato` (Off, On), `dead_below` (a choice: Off, 2, 4, 6, 8, 10,
12, 16, 20, 24, 32, 40, the velocity under which notes are dead),
`low_notes` (Octave Up, Skip). `play::setup()` reads the plugin's own
table through the engine's `Settings`, so NIRUDAW's string and fret
labels follow the same scales as the sound.

## LOW END and Low Cut

LOW END splits off the band under 90 Hz, normalises it by its envelope
and makes its second and third harmonics (Chebyshev polynomials), band
passes them to 70 to 420 Hz and adds them by the knob: F#0 at 23 Hz
then speaks at 46 and 69 Hz, where a small speaker plays. Low Cut is a
fourth-order high pass (off at its minimum) for the infrasound under the
lowest note.

## Comparison with the CC0 recordings

`examples/compare.rs` plays the same note on the matching voice, string
and fret as each CC0 reference and measures both the same way: the first
partial, the inharmonicity B fitted over the partials found (with how
many were found), the decay of the whole note (50 ms RMS), of the
fundamental and of the 8th partial, the spectral centroid of the first
300 ms, and the distance between the two spectral envelopes in third
octaves from 40 Hz to 5 kHz (level matched; 0 is identical).

| reference | voice | f1 ref/model | B ref/model | decay dB/s ref/model | fundamental dB/s | 8th partial dB/s | centroid Hz | envelope distance dB |
|---|---|---|---|---|---|---|---|---|
| RBX finger E1 | P-Bass Finger | 41.03 / 41.25 | 8.91e-5 / 7.15e-5 (38/34) | -2.0 / -4.9 | -7.4 / -5.5 | -5.1 / -7.0 | 98 / 125 | 4.4 |
| RBX finger A1 | P-Bass Finger | 55.37 / 55.02 | 7.74e-5 / 5.16e-5 (40/37) | -2.2 / -5.5 | -8.8 / -5.7 | -3.5 / -7.7 | 115 / 142 | 3.9 |
| Darkblack finger B0 | P-Bass Finger | 30.90 / 30.92 | 1.56e-4 / 1.00e-4 (27/32) | -2.0 / -4.3 | -2.5 / -5.2 | -4.9 / -6.2 | 81 / 107 | 6.2 |
| Darkblack finger E1 | P-Bass Finger | 41.35 / 41.23 | 1.30e-4 / 6.50e-5 (33/36) | -2.6 / -5.0 | -13.5 / -5.3 | -10.5 / -6.6 | 111 / 115 | 4.3 |
| Darkblack finger A1 | P-Bass Finger | 54.90 / 55.01 | 2.22e-4 / 4.96e-5 (31/37) | -3.7 / -5.5 | -4.3 / -5.7 | -16.7 / -7.9 | 113 / 138 | 3.5 |
| Darkblack finger D2 | P-Bass Finger | 73.23 / 73.42 | 1.84e-4 / 5.04e-5 (33/36) | -5.3 / -6.2 | -4.2 / -6.2 | -9.2 / -8.7 | 157 / 174 | 7.1 |
| RBX pick E1 | P-Bass Pick | 41.41 / 41.24 | 8.90e-5 / 8.85e-5 (36/33) | -2.2 / -5.9 | -6.0 / -5.9 | 1.4 / -6.0 | 153 / 298 | 9.3 |
| RBX pick A1 | P-Bass Pick | 54.86 / 55.02 | 7.87e-5 / 6.03e-5 (40/36) | -1.4 / -6.4 | -7.4 / -6.2 | -1.8 / -7.3 | 199 / 287 | 9.2 |
| Babyblue pick B0 (bridge) | Rickenbacker Pick | 30.97 / 30.92 | 1.64e-4 / 1.17e-4 (26/29) | -2.1 / -6.7 | -2.8 / -6.6 | -6.2 / -6.8 | 116 / 333 | 13.2 |
| Babyblue pick E1 (bridge) | Rickenbacker Pick | 41.42 / 41.25 | 6.60e-5 / 6.90e-5 (27/36) | -1.9 / -7.0 | -5.5 / -6.9 | -17.5 / -7.4 | 138 / 339 | 11.2 |
| Babyblue pick A1 (bridge) | Rickenbacker Pick | 55.04 / 55.04 | 1.48e-4 / 6.66e-5 (25/35) | -4.0 / -7.8 | -3.4 / -7.3 | -7.5 / -8.5 | 152 / 408 | 12.6 |
| Growlybass Jazz E1 | Jazz Bass | 41.83 / 41.24 | 7.75e-5 / 6.39e-5 (34/37) | -5.3 / -5.5 | -7.3 / -5.9 | -24.1 / -5.4 | 218 / 231 | 5.6 |
| Growlybass Jazz A1 | Jazz Bass | 54.85 / 55.02 | 0.00e0 / 4.89e-5 (31/39) | -6.3 / -6.2 | -4.0 / -6.2 | -22.1 / -6.1 | 418 / 243 | 11.7 |
| Growlybass Jazz C2 | Jazz Bass | 65.27 / 65.43 | 0.00e0 / 6.49e-5 (22/39) | -5.3 / -7.7 | -3.6 / -7.7 | -18.3 / -8.0 | 496 / 242 | 12.2 |
| Swagbass flats C1 | P-Bass Flatwound | 33.19 / 32.75 | 0.00e0 / 1.67e-4 (25/24) | -4.9 / -6.6 | -5.1 / -6.9 | -124.8 / -8.7 | 134 / 111 | 3.9 |
| Swagbass flats G1 | P-Bass Flatwound | 49.66 / 49.03 | 0.00e0 / 1.36e-4 (24/26) | -5.4 / -7.4 | -0.9 / -7.6 | -26.4 / -10.7 | 207 / 113 | 5.5 |
| Swagbass flats D2 | P-Bass Flatwound | 73.94 / 73.42 | 0.00e0 / 7.88e-5 (23/21) | -5.3 / -7.3 | -1.4 / -7.3 | -20.9 / -14.8 | 334 / 161 | 11.0 |

mean envelope distance: 7.93 dB

What it shows:

- **Pitch** of the first partial within 0.2 Hz of the reference for
  every in-tune reference (the references are a few cents apart
  themselves).
- **B** is of the same order as the measured strings (5e-5 to 2e-4);
  where the reference finds no B (0.00e0) its partials were too few or
  too irregular to fit (flats and the Jazz Bass's upper notes).
- **Decays.** The fundamentals decay at -5 to -8 dB/s as the references
  (-1 to -13); the whole note decays somewhat faster in the model (-4 to
  -8 against -1 to -6 dB/s). The flats' 8th partial falls fastest of all
  voices, as in the recordings, though not as steeply as the Swagbass's
  old strings.
- **Spectral envelope.** P-Bass finger within 3.5 to 7 dB, the flats
  within 4 to 6 dB on the low notes, Jazz E1 5.6 dB. The pick voices are
  brighter than the references (9 dB for the P pick, centroid about 290
  Hz against 150 to 200), and the Jazz Bass's upper notes darker than the
  Growlybass, a Squier with every knob on 10 (12 dB). Babyblue is not a
  Rickenbacker (a pick on a bridge pickup): the Rickenbacker Pick
  voice is not fitted to it, it is listed for the pick attack and decay
  (11 to 13 dB, the Rickenbacker is much brighter by design).

## Tests

`cargo test --release -p nirubass` (49 tests, about 3 s):

- every string of every tuning and string count in tune (within 2.5
  cents, or the lowest partial found within the stiffness allowance on
  F#0, whose fundamental a pickup barely hears);
- B rises E < B < F#, the pitch sag of a hard note rises E < B < F#
  (about 2, 3 and 4 cents), the fret clank's energy rises E < B < F# by
  more than 1.5 times each, and a soft note never clanks;
- every voice, tuning and string count at a similar level (within 9 dB
  RMS), under clipping, no DC; the flats darkest and the picks brighter
  than the fingers;
- no click at a pluck, pick, re-pluck, hammer-on, pull-off, slide, slide
  out, release, mute, dead note or harmonic on every voice (the largest
  sample step against the note's peak and the note's own steps before,
  and the highs above 6 kHz in the 4 ms after against before), nor at a
  bend or a change of voice, tuning, strings or wound while a note rings;
- fretted slides step through the frets, the fretless glides; the
  fretless has its mwah (the mids fall over the note more than on the
  Jazz Bass); harmonics sound the octave and not the fundamental; dead
  notes are gone at once (30 dB down in a few frames); palm mute is shorter and darker;
- the noises follow the Noise knob and sit under the notes;
- any block size (1, 7, 64, 333, 512, 4096) renders bit-identical
  samples; renders repeat after a reset; no allocation while playing;
- the tails end in true silence and the engine stops;
- presets parse and name every voice; the editor holds every control;
- NIRUDAW's reading of the settings is the plugin's; Low Notes and Dead
  Below reach the bassist;
- the cost: five strings re-plucked every 100 ms with LOW END on, 2.4 %
  of a core at 48 kHz here (budget 8 %).

The audio gate (`xtask gate DIST nirubass`) also passes: the matrix of
sample rates and block sizes, denormals, silence, state, automation,
fuzz, the real-time check and CPU.

## Sounds (in NIRUDAW)

The 20 sounds (`crates/nirudaw/src/bass_sounds.rs`) pair NIRUBASS's
settings with NIRURIG and the suite's effects; NIRUDAW has them because
it links every plugin. Each sound's NIRURIG names its capture
(`pack_nam`, the first installed of the same model in several packs is
played) and `stand_in = "Leviathan DB"`, so without the packs LEVIATHAN
plays on the sound's channel and knobs at the capture's loudness. Amp
Level sets the capture's level; both numbers come from the
`bass_levels` example (`cargo run --release --manifest-path
crates/nirudaw/Cargo.toml --example bass_levels`, with the packs
installed) and the test
`sounds_render_level_matched_with_and_without_their_captures` keeps
every sound within 2 dB of -20 LUFS on the riff, under -1 dBTP, the
same bits twice, and the stand-in within 3 dB of its capture (with
`NIRURIG_TEST_PACKS` pointing at the packs; CI checks the stand-ins
only). NIRUSTRIP gets a fixed console unit there, so a sound renders
the same every time.

The listening pack (not in git) is made with the `bass_pack` example:
`riffs OUT` (the riff in every voice and tuning through its best sound,
a doom and an ambient demo), `follow-make DIR` and `follow-render` (a
BASS FOLLOW project with NIRUDRUMS and a synthetic distorted guitar),
`measure OUT` (LUFS and true peak of each file, anything over -1 dBTP
turned down).

## Credits

The attack, release, squeak, dead note and hand noise clips (16 short
clips, about 110 KB, cut and normalised by `examples/extract.rs`) and
the reference measurements come from these CC0 1.0 sample sets. Their
own licence files say CC0; the raw samples are not in this repository.

- **Black And Blue Basses** by Karoryfer Samples (darkblack: finger,
  neck pickup; babyblue: pick, bridge pickup), CC0 1.0.
- **Growlybass** by Karoryfer Samples (a Squier Jazz, both pickups),
  CC0 1.0.
- **Swagbass** by Karoryfer Samples (old flatwounds, neck pickup), CC0
  1.0.
- **Electric Bass YR** (finger and pick) by FreePats, CC0 1.0.
