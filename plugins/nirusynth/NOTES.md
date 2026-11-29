# NIRUSYNTH notes

NIRUSYNTH, "DARK SYNTHESIZER": a polyphonic synthesizer for dark ambient,
death industrial, pagan ambient and dark noir. CLAP and VST3 instrument
(no LV2), built on the niruaudio kit. Editor 1120 x 748 logical pixels
(640 before the arpeggiator band was added).

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (149 rows, append only, each with a hover help line) and the choice lists (append only) |
| `src/tables.rs` | Band-limited single-cycle tables, built once per process with an inverse FFT |
| `src/dsp.rs` | Curves, the ADSR, LFOs, drift, the filters and their response for the display |
| `src/voice.rs` | One voice: oscillators, sub, noise, filters, envelopes, per-voice LFOs, the matrix |
| `src/arp.rs` | The arpeggiator and step sequencer: held keys in, notes out on their sample |
| `src/synth.rs` | The engine: note handling, the arpeggiator's notes, voice allocation and stealing, global LFOs, the frame of per-block settings, click-free structural changes |
| `src/sweep.rs` | The sweep filter: a stereo, tempo-synced filter with its own modulator, self-contained (only `std`) so other plugins can reuse it |
| `src/fx.rs` | Tape, chorus/ensemble, delay, reverb, output level and soft limiter |
| `src/display.rs` | The main display, the keyboard, the step sequencer (drawn and edited with the mouse) and the row captions |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/tests.rs` | Engine tests (see below) |
| `testdata/presets-0.3.0.txt` | The sound of the 32 released presets, for the golden test |

Processing runs in control slices of at most 16 samples. A block is also
split at every note's offset, so notes start on their exact sample. At each
slice the engine updates pitch bend, the mod wheel and the global LFOs, and
every voice evaluates its modulation sources and the matrix, then renders
the slice. Everything that moves inside a slice (oscillator increments,
levels, table morph weights, all filter coefficients, amplitude and pan) is
ramped linearly per sample from the previous slice's value.

Nothing in `process` allocates, locks or does I/O. Buffers (comb lines,
delay, reverb) are allocated in `new`. The tables live in a process-wide
`OnceLock`, built on the first `Synth::new` (or by the editor), about 13 MB
(4 MB before the ten wavetables added after 0.3.0).
Denormals are flushed by the kit's guard around `process`; envelopes run in
f64.

## Voices

* A pool of 20 physical voices. The Voices parameter (2, 4, 6, 8, 12, 16)
  is the playing limit; the extra slots let a stolen voice fade out while
  the new note starts at once.
* Stealing: a released voice (the quietest) goes first, else the oldest
  held one. The stolen voice fades out over 4 ms. Choke and all notes off
  use the same fade. A voice is never cut without a fade.
* Poly, Mono and Legato modes. Mono and Legato keep a note stack (last note
  priority) and return to a held key on release. Mono retriggers the
  envelopes from their current level (no click) and always glides; Legato
  only retriggers on detached notes and only glides when notes overlap.
  Glide is constant time (the glide time covers any interval).
* Hold (drone): note offs are ignored; in Poly a new chord (a note while no
  key is down) releases the held one; in Mono the next note replaces it;
  turning Hold off releases every voice whose key is not down. The sustain
  pedal (CC 64) holds notes the same way until it is lifted.
* Pitch bend with a range of 1 to 24 semitones (smoothed over 4 ms). The mod
  wheel (CC 1) is a matrix source.
* Velocity sensitivity: amplitude gain is `1 - s + s * velocity^2`.

## Arpeggiator and step sequencer

Added after 0.3.0, off by default (Mode Off leaves the note path exactly
as before; a test renders the same samples with and without its other
settings). It sits between the notes in and the voice engine, so voice
mode, glide, stealing and everything after work on its notes as on played
ones.

* Mode: Off, Up, Down, Up-Down (the ends are not repeated), Random (never
  the same place twice in a row), As played (the order the keys came
  in), Chord (all held keys on every step). Octaves 1 to 4: the run goes
  through the keys, then the same an octave up, and so on; in Chord mode
  each step moves the chord an octave up, round the octaves.
* Rate: 1/4 D, 1/4, 1/8 D, 1/4 T, 1/8, 1/16 D, 1/8 T, 1/16, 1/32 D,
  1/16 T, 1/32, 1/32 T (slowest first), at the host tempo (120 BPM when
  the host gives none; clamped to 10 to 999).
* Timing is sample accurate: the engine splits its slices at every step
  and every gate end. A step plays on the first sample at or after its
  time. While the host plays with a song position, step k sits at k steps
  from the song start (the grid follows loops and jumps; a step is never
  played twice at a block border); a run that starts mid-step waits for
  the next step, unless the key came at most 30 ms (and a quarter step)
  after a step, which then plays at once. Otherwise it runs free at the
  host tempo and the first step plays on the key.
* Gate 5 to 100 % of each step (100 % is legato: the old note ends on the
  sample the next one starts). Swing 0 to 100 % delays every second step
  by up to half a step (66 % is triplet swing); the gate follows the
  shorter and longer steps.
* Latch: released keys keep playing; the first key after all were let go
  starts a new chord. Drone Hold and the sustain pedal latch the same way
  while the arpeggiator runs (the voices themselves are then not held).
* The keys of a chord seldom arrive on one sample: a key that joins
  within 30 ms of the first step joins it (Chord adds it, Up, Down and
  Up-Down replay the first step on the right note).
* Sequencer (Seq on): 16 steps in `Shared::data` (one word each, saved
  with the project and in presets as `data = "..."`), Steps 1 to 16 long.
  Each step: on or rest, accent, tie and transpose (-12..+12). Bit 0 is
  rest, bit 1 accent, bit 2 tie, bits 8 to 15 the transpose (signed), so
  a word of zero is a plain step. The pattern advances with the step
  count (song aligned while locked) and the arpeggio moves on only on
  steps that play. Plain steps play at 75 % of the key's velocity,
  accents at full velocity (route Velocity in the matrix to make accents
  brighter). A tied step plays no new note: the note before it goes on
  through it (its transpose is not used), ending at the tied step's gate.
* No stuck notes: a mode change ends the arpeggio's notes (turning it on
  takes over the keys that are down, turning it off ends its notes), the
  transport stopping ends them and forgets the keys, all notes off resets
  it, the last key up ends a tied note at once and a gated one at its
  gate, and latch off drops the keys no longer down. The tests release
  keys at every point of a step at three gates.
* The display (bottom right) shows the mode, rate and octaves, the 16
  steps (beyond Steps dimmed) and the step that plays. Click a step, its
  accent or its tie to switch it (drag to paint across steps); in the
  NOTE row the height sets the transpose (drag to draw), the wheel moves
  it a semitone, a right click or double click sets it to zero.
* Loading a preset without `data` keeps the current pattern (the kit
  only sets data a preset carries); every arpeggiator preset carries one.

## Oscillators

Three per voice, each with Wave (Saw, Square, Triangle, Sine, Organ, Choir,
Metal, Drone, and appended after 0.3.0: Throat, Rosin, Hurdy, Horn, Tape Vox,
Glass, Radio, Plenum, Cello, PCM), Shape, Octave (-3..+3), Semi, Fine (cents), Level, Unison (1,
2, 3, 4, 5, 7) and Detune (up to 50 cents spread).

* Every wave reads band-limited tables. Each cycle is stored at ten mip
  levels (512 harmonics halving down to 1) with at least sixteen samples per
  top harmonic (2048 to 8192 samples), read with a 32-bit fixed-point phase
  and linear interpolation. The level is chosen per slice from the
  frequency (including unison detune and FM bandwidth) so the highest
  harmonic stays below `sr - min(18 kHz, 0.42 sr)`: anything that folds
  over lands above 18 kHz (at 44.1 kHz above about 18 kHz as well), and the
  test measures the inharmonic energy below 16 kHz at under -70 dB.
* Shape: pulse width for Square (50 % down to 5 %, built as the difference
  of two saws, so PWM stays band-limited); a morph for the other analogue
  waves (saw to square, triangle to saw, sine to triangle); the table
  position for the wavetables (eight frames, crossfaded).
* Wavetables, generated from spectra in `tables.rs`:
  * Organ: stopped flute, diapason, 8' + 4', principal chorus, mixtures, a
    reed, full organ.
  * Choir: vowel formant spectra (U, O, O-A, A, A-E, E, I, a dark hum) on a
    glottal-like source.
  * Metal: bell (minor-third partials), free bar chime, gong, plate, anvil,
    ring-modulated pairs, scrape, industrial. Its cycle is four notes long,
    so partials sit on quarter-harmonic spacing and can be inharmonic.
  * Drone: bowed string from sul tasto to sul ponticello, then hollow reed
    drones with stronger odd harmonics.
  * Throat: overtone singing. A pressed drone with a low hum formant and
    one harmonic sharpened by a very narrow formant; the frames move that
    sung overtone from harmonic 6 to 13, so an LFO or envelope on Shape
    plays an overtone melody.
  * Rosin: a bowed horse-hair lyre (tagelharpa-like), with a fixed rosin
    grain (random harmonic roughness), a small nasal body and a weak
    fundamental. Frames 0 to 3 press the bow harder; frames 4 to 7 add the
    open drone strings an octave below and a fifth above. Half-harmonic
    spacing (the cycle is two notes long).
  * Hurdy: hurdy-gurdy. The bright, nasal melody string, then the bourdon
    (octave below) and mouche (fifth above), then the buzzing trompette (a
    narrow-pulse rasp) growing over frames 3 to 7. Half-harmonic spacing.
    A square LFO on Shape gives the rhythmic wheel strokes.
  * Horn: birch-bark horn (hollow, odd harmonics), soft and open, a goat
    horn (nasal), then a bronze lur from soft to blaring (the brass
    spectrum widens with level) and a rasping blare.
  * Tape Vox: tape choir. Sung vowels by a section (wide formants) as
    recorded on tape: a low head bump and a steep loss above 2.5 to 6 kHz;
    frames 5 and 6 are worn tapes with a honk near 1 kHz. Use Tape Wow and
    Age for the wobble and the hiss.
  * Glass: glass harmonica (almost a sine), rubbed wine glass, crystal
    bowl, struck crystal, glass bell, a frost cluster, glass rods, an ice
    shimmer. Quarter-harmonic spacing like Metal, nothing above the 16th
    partial.
  * Radio: shortwave. Everything sits in a narrow receiver band (about 380
    Hz to 2.7 kHz at C3): an AM buzz, single sideband mistuned up and down
    (every partial shifted by a quarter or half note harmonic, the
    inharmonic "duck voice"), a beating heterodyne whistle, a jammer, two
    teleprinter tones and periodic static. Quarter-harmonic spacing.
  * Plenum: the full cathedral organ, rank by rank: principals 16' and 8',
    4', the fifth and 2', a four-rank mixture, a high cymbel, a trumpet 8',
    a bombarde 16' and the tutti with the tierce. Half-harmonic spacing (the
    16' sounds an octave below the note).
  * Cello: cello and double bass bowed (Helmholtz bow spectrum with bow
    position notches) through bodies with a few strong resonances and fine
    roughness: cello sul tasto, normale, forte, ponticello, then the bass
    the same four ways with its resonances lower.
  * PCM: early digital samples. A cycle of 32, 16 or 8 samples at 8, 6 or
    4 bits, its breath noise looping with the cycle, held as a staircase;
    the staircase images around multiples of the sample count are kept
    (band-limited), which is the grain of early samplers. Frames: breath
    flute, airy vox, vox, digital bell, then cruder versions down to 8
    samples at 4 bits.
  * The new tables are generated like the old ones (spectra, inverse FFT,
    matched to RMS 0.5 with a peak limit). The old tables keep their data
    and order; a choice index never changes meaning.
* Unison: voices spread symmetrically (slightly uneven spacing), random
  start phases (the first voice starts at zero), panned across the stereo
  field by Spread, normalised by 1/sqrt(n).
* Drift: three slow smooth-random wanderers per voice (one per oscillator),
  up to 15 cents.
* FM: phase modulation of osc 1 by osc 2 or osc 3 (FM Src), amount up to an
  index of 12 radians (square law). The modulator sounds only at its own
  Level, so a silent osc 2 or 3 is a pure modulator. The index is limited
  so the Carson bandwidth stays below 0.45 sr, and osc 1's mip level
  follows the widened spectrum.
* Sub: sine or square, one or two octaves below the played note. Noise:
  stereo white noise through a one-pole low-pass (Color), with partial
  level make-up for dark settings.

## Filters

Two filters, Serial or Parallel, each with Type (Off, Ladder, Low, Band,
High, Notch, Formant, Comb), Cutoff, Reso, Drive, Key tracking (100 % =
follows the pitch) and Env (filter envelope, up to +-8 octaves). Each voice
filters in stereo.

* Ladder: a zero-delay-feedback four-pole (TPT one-poles) with the
  feedback sum saturated; 24 dB per octave, resonance up to k = 4.25 so it
  self-oscillates at the top of the range and stays bounded; partial bass
  make-up as resonance rises.
* Low, Band, High, Notch: Andrew Simper's SVF, Q from 0.7 to 50, input
  soft-clipped by Drive.
* Formant: three band-passes on the sung vowel formants, morphing A E I O U
  with Vowel; Cutoff shifts the formants (1 kHz = as sung), Reso narrows
  them.
* Comb: a feedback comb at the cutoff frequency (key track 100 % pitches it
  with the note), damped and saturating in the loop; Reso is the feedback.
* Drive is 0 to +24 dB into the saturating stage with partial make-up.
* All coefficients are computed per slice and ramped per sample. A change
  of filter type, wave, unison count, routing, sub mode or FM source while
  voices sound goes through a 3 ms dip: the voice bus fades out, the change
  is applied at the end of the slice where it reached silence, then it
  fades back in.

## Envelopes

Amp, Filter and Env 3, each Attack, Decay, Sustain, Release and Curve.
Times from 0.5 ms (attack) or 1 ms up to 120 s. The segments are
exponential with an overshoot ratio (Nigel Redmon's design): the time is
the time to cover the full range, Curve 0 is straight and 100 strongly
exponential. Retriggering continues from the current level. Running in f64
keeps minute-long segments exact at 192 kHz.

## LFOs

Three, each with Shape (Sine, Triangle, Saw, Square, S&H, Smooth random),
Rate (0.01 to 40 Hz), Sync (Off, 4 bars to 1/16, triplets, dotted eighth;
uses the host tempo, 120 BPM when the host gives none), Phase, Fade (fade
in from the note start, up to 20 s) and Mode:

* Voice: one LFO per voice, restarted at Phase on each note.
* Global: one LFO for all voices; when synced and the host plays with a
  song position, its phase is locked to the position (beats / cycle +
  Phase). Its fade restarts when a note starts after silence.

Matrix destinations Rate 1 and Rate 2 scale LFO 1 and 2 by up to +-4
octaves (per-voice mode only).

## Modulation matrix

Eight slots of Source, Target and Amount (-100..+100 %).

Sources: LFO 1-3 (bipolar), Amp Env, Filt Env, Env 3, Velocity, Wheel, Key
(-1 at C1 .. +1 at C7), Random (a fixed value per note).

Targets and the size of 100 %: Pitch, Pitch 1-3 (24 semitones, square law,
so small amounts are fine vibrato), Shape 1-3 (full range), FM (full
amount), Level 1-3 and Noise (full level, added), Cutoff (both filters),
Cutoff 1, Cutoff 2 (6 octaves), Reso, Vowel, Drive (full range), Pan,
Amp (gain x (1 + amount), 0 to 2), Rate 1, Rate 2 (4 octaves), Detune.

## Sweep

A tempo-synced sweep filter on the whole synth, added after 0.7.0 for
filter sweeps, gated and pulsing pads, wobbles and rhythmic filter steps.
It sits between the voices and the effects (after the voice bus and the
structural dip, before tape, chorus, delay and reverb), so the echoes and
the reverb tail are not chopped by a gate. It is off by default, and off
it returns without touching the samples: every preset and saved project
without the `sw_*` keys loads with it off and sounds as before (a test
renders the same samples with every other sweep setting moved).

`src/sweep.rs` depends only on `std`: `Sweep::new(sr)`, `process(&Settings,
Clock, l, r)` per slice, `note_on(first)`, `reset()`, `position()` and
`Sweep::tail_s`; the choice lists and their beat table live in the module
too, so another plugin can take the file as it is.

* Type: Ladder 24 (a TPT four-pole whose feedback stays just below self
  oscillation, k up to 3.8, with a bounded saturator on the input sum and
  partial bass make-up), Low 12, Band (unity peak), High, Notch (Simper
  SVFs; Q 0.6 to 24 for low and high, 0.8 to 24 for band, 0.35 to 7 for
  the notch), Phaser (six one-pole allpasses with feedback up to 0.88
  through a saturator, mixed with the input for three notches) and Vowel
  (two formant band-passes; the frequency picks the vowel, U at 200 Hz to
  I at 3.2 kHz, through O, A and E).
* Shape: Sine, Triangle (both start at Low), Saw Up, Saw Down (opens on the
  beat), Square (open for the first half), Steps 4 (a climbing staircase),
  Steps 8 (a Berlin school figure), Steps 16 (a wandering sequence), Gate
  3-3-2 (open on the tresillo of eight steps), S&H and Smooth (random). The
  random shapes take their values from the cycle number, so a song-locked
  S&H plays the same pattern on every pass.
* Rate: Free (the Free knob, 0.02 to 20 Hz) or 8 bars, 4 bars, 2 bars, 1
  bar, 1/2 D, 1/2, 1/2 T, 1/4 D, 1/4, 1/4 T, 1/8 D, 1/8, 1/8 T, 1/16 D, 1/16,
  1/16 T, 1/32 at the host tempo (120 BPM when the host gives none). For
  the step shapes the rate is one step (Steps 8 at 1/16 is a half-bar
  pattern), for the others one cycle.
* Low and High: the range in Hz; the position moves on a log scale between
  them (High below Low turns the movement over). Reso, Drive (0 to +18 dB
  into the saturator, with partial make-up) and Mix.
* Trigger: Song locks the phase to the host's song position while the host
  plays (song beats / beats per cycle + Phase, like the global LFOs; loops
  and jumps follow) and runs free at the tempo otherwise; First note
  restarts the cycle when a note starts while no key is down; Each note
  restarts it on every note (for mono basses). Phase sets where the cycle
  starts.
* Stereo: the right channel runs 0 to 180 degrees ahead of the left
  (choices 0, 30, 45, 60, 90, 120, 150, 180), so a sweep can roll across
  the stereo field.
* Smooth: a glide between steps and edges, up to half a rate unit.
* Click safety: the frequency moves at most 1600 octaves a second (a gate
  over six octaves opens in about 4 ms; the phaser glides at a quarter of
  that, as its allpass chain rings when the notches jump), then through a
  one-pole of at least 0.5 ms; range, resonance, drive and mix are smoothed
  over 20 ms; On and Off crossfade over 10 ms; a change of type fades the
  wet signal out, switches and fades back in (4 ms each way). No
  allocation in `process`; every cutoff is clamped to 0.45 of the sample
  rate (and 20 kHz); states decaying below 1e-20 with a silent input are
  set to zero, so silence stays exactly silent with no denormals; a
  non-finite state resets the filter.
* Cost: 0.25 to 0.5 % of a core at 48 kHz for the SVF types and the
  ladder, about 0.75 % for the phaser and the vowel filter (stereo, a
  sixteenth step pattern, measured with 10 ms CPU ticks).

## Effects and output

In this order after the voices:

* Tape (from NIRUTAPE's Warm curve): drive 0 to +24 dB into an
  asymmetric soft curve at 2x oversampling, darkening tone, DC blocker,
  output compensation, Mix. Off at 0 % drive.
* Chorus / Ensemble (after NIRUFX's modulated taps): Chorus has two
  swept taps per side; Ensemble a string-machine ensemble of three taps per
  side 120 degrees apart with a slow sweep and a fast shimmer. Rate, Depth,
  Mix.
* Delay (after NIRUDELAY's dark loop): synced times from 1/16 to one bar
  (at most 4 s), Feedback up to 95 % through a 3.8 kHz low-pass, a 110 Hz
  high-pass and a soft ceiling, Stereo or Ping-Pong, Mix. Time changes glide.
* Reverb (after NIRUVERB's Hadamard network): pre-delay, four input
  allpasses per side, an eight-line feedback delay network with a Hadamard
  matrix, modulated lines, a damping low-pass (Tone, 1.2 kHz to about 12
  kHz) and Decay as RT60 from 0.3 to 60 s; Size scales the lines.
* Tape Age and Wow (added after 0.3.0, right after the tape stage; they
  work with the Drive off too, and are bypassed exactly at zero).
  * Age is wear on the recording: two one-poles take the top off (from 18
    kHz down to about 3.6 kHz at 100 %), a high-pass thins the low end (20
    to 90 Hz), and bright hiss, dust crackle (up to about 25 ticks a second)
    and occasional level dips (up to about -5 dB) rise with it. Hiss and
    crackle follow the signal with a gate (5 ms attack, 400 ms release,
    -80 to -40 dBFS), so silence stays silent and the hiss fades with the
    tail. At 100 % the hiss is about -42 dBFS before the output level.
  * Wow and flutter: a short delay (4 ms centre) moved by a 0.55 Hz wow
    with a slow random wander and a 6.3 Hz flutter; at 100 % the pitch
    swings by about 8 to 12 cents each way. While on it delays the sound by
    4 ms; turning it on or off crossfades over 30 ms.
* Output level (-24..+12 dB) and the soft limiter: a peak gain computer
  (0.8 ms attack, 220 ms release, threshold -1.9 dBFS) followed by a soft
  ceiling at -0.2 dBFS, so drones and big chords never clip hard. The
  reduction shows on the GR lamps.

Delay and reverb empty their lines when their Mix reaches zero, so turning
them on again never replays an old tail. Tail reported to the host: amp
release + reverb decay x 1.2 + the delay's feedback tail (+ 2 s with Tape
Age for the hiss gate).

## Parameters

149 parameters in these groups (keys in brackets): OSC 1-3 (`o1_*` to
`o3_*`: wave, shape, oct, semi, fine, level, unison, detune), FM
(`fm_amount`, `fm_source`), sub (`sub_level`, `sub_mode`), noise
(`noise_level`, `noise_color`), filters (`f1_*`, `f2_*`: type, cutoff,
reso, drive, key, env; `filter_route`, `vowel`), envelopes (`amp_*`,
`fenv_*`, `env3_*`: attack, decay, sustain, release, curve), LFOs
(`lfo1_*` to `lfo3_*`: shape, rate, sync, phase, fade, mode), matrix
(`m1_*` to `m8_*`: src, dst, amount), voice (`voices`, `voice_mode`,
`glide`, `hold`, `bend_range`, `velocity`, `drift`, `spread`), effects
(`tape_drive`, `tape_mix`, `tape_age`, `tape_wow`, `chorus_mode`, `chorus_rate`, `chorus_depth`,
`chorus_mix`, `delay_time`, `delay_feedback`, `delay_mix`, `delay_mode`,
`reverb_size`, `reverb_decay`, `reverb_tone`, `reverb_mix`) and output
(`output`, `limiter`), arpeggiator (`arp_mode`, `arp_rate`, `arp_octaves`,
`arp_gate`, `arp_swing`, `arp_latch`, `arp_seq`, `arp_steps`) and the
sweep (`sw_on`, `sw_type`, `sw_shape`, `sw_rate`, `sw_hz`, `sw_low`,
`sw_high`, `sw_reso`, `sw_drive`, `sw_mix`, `sw_trigger`, `sw_phase`,
`sw_stereo`, `sw_smooth`). This is above the 80 to 110 first expected: the
three full LFOs and the eight matrix slots account for the difference.
`tape_age` and `tape_wow` were appended after 0.3.0 (rows 125 and 126),
the arpeggiator after them (rows 127 to 134), the sweep after 0.7.0
(rows 135 to 148). Every parameter has a short
hover help line (`ParamInfo::help`, under 40 characters) shown in the LCD.

Choice lists are append only too. Presets and saved projects store choices
by name, so appending is safe for them; a VST3 host that stored normalised
automation of an Osc Wave parameter would now map it onto the longer list
(the step count grew from 7 to 17).

## Editor

Three bands: OSC 1 / FM, OSC 2 / SUB, OSC 3 / NOISE, TAPE, CHORUS, DELAY and
REVERB on top (the effects are four small groups of 2 x 2 knobs, TAPE with
Drive, Age, Mix and Wow; the effect knobs sit 42 px apart); FILTERS, ENVELOPES, LFO
and VOICE in the middle (rows named by small captions drawn as displays);
MOD MATRIX (its knobs 41 px apart since the sweep came), the display,
SWEEP and OUTPUT below them; ARPEGGIATOR (Mode, Rate,
Octaves, Gate, Swing, Steps, the Latch and Seq toggles) and the step
sequencer display in a fourth band at the bottom. Choices with many options
are knobs that show the option's name; Routing is a switch, Hold, Limiter
and the sweep's On are toggles.

SWEEP is a group of three rows of five beside OUTPUT (which became 90 px
wide; the display gave up the rest of the room): On, Type, Shape, Rate and
Free (the rate in Hz when Rate is Free); Low, High, Reso, Drive and Mix;
Trigger, Phase, Stereo and Smooth. Every control has its hover help.

The display shows the three oscillators' current cycles (wave and shape,
dimmed by level), the combined filter response of both filters (the linear
model, which the tests compare with the running filter) and the three
envelope shapes on a log time axis. Below it a keyboard (A0 to C8) lights
the sounding voices by level and shows the voice count, the mode and Hold.
The main display redraws only on a parameter change; the keyboard when a
voice's level moves by a twelfth; the sequencer when the pattern, its
settings or the playing step change. A moving frame takes 0.3 to 0.5 ms.

## Presets (192)

Levels are measured on a three-note chord and set to about -13 dBFS RMS.
The 32 released with 0.3.0 come first and sound exactly as they did (the
golden test); the 33 added after them sit in new categories after the old
ones, so the menu (which scrolls) reads in order.

* Start: Init (a plain saw through the ladder).
* Drones: Cathedral Drone, Abyss Hum, Iron Rain Drone, Black Monolith
  (Hold on, opens over twenty seconds).
* Pads: Ash Choir, Frozen Steppe, Noir Strings, Mourning Veil, Eclipse Pad.
* Bass: Doom Sub, Industrial Grind Bass, Ritual Pulse (tempo-gated),
  Crypt Bass.
* Leads: Noir Saxophone (FM, brighter with velocity and the envelope),
  Wailing Spirit, Rust Lead.
* Pagan: Bone Flute, Horn of the North, Shaman Drone, Throat of the Earth.
* Bells and Metal: Funeral Bells, Rusted Chimes, Tank Hits, Anvil of Hel.
* Noise and Textures: Static Storm, Wind of the Wastes, Machine Breath.
* Keys: Dark Organ, Broken Music Box, Noir Piano Ghost.
* Sequences: Pulse of the Void (Hold on, tempo-gated with a bar-long filter
  sweep).

Added after 0.3.0, each built on something the first 32 did not have:

* Pagan Ambient: Throat Singer (the sung overtone wanders on an LFO),
  Tagelharpa Night (rosin lyre with its drone strings), Hurdy Drone (buzz
  struck in eighths with the tempo, Hold on), Birch Horn Call (legato,
  scoops up into each note), Bronze Lur (brightens as it swells and with
  velocity).
* Pagan Industrial: Forge Bellows (pumping noise over a bass bow and an
  anvil, Hold on), Iron Choir (tape choir through a pitched comb), Rusted
  Wheel (full hurdy buzz, driven, stepped by a sixteenth S&H).
* Old School Goth: Cold Wave Bass (chorused bass), 1984 Chorus Lead
  (digital lead, chorus and dotted echo), Gothic Strings (a string machine
  of cellos), Velvet Mausoleum (looped digital choir).
* Retro Dark: Neon Crypt Pad, VHS Lead (heavy wow and age), Analog Dread (a
  held chord sequenced by stepped filter and gate, no arpeggiator, Hold
  on), Neon Hearse Bass.
* Lofi Noir: Smoky Tines (electric piano tines with bark and stereo
  tremolo), Tape Choir Noir, Rain Window Pad (glass, rain patter, old
  tape), Late Night Muted Brass (a horn through a formant mute that opens
  on each note), Smoke Ring Bass (plucked upright).
* Old School Ambient: Ambient 1993 Pad, Floating Glass, Dub Space Chord (a
  stab into a long ping-pong echo), Satellite Breath.
* Dark Ambient: Necropolis Wind (noise through moving vowels, Hold on),
  Black Ice Drone (Hold on), Shortwave Requiem (mistuned sidebands, static,
  worn tape), Plenum of Ashes (full organ, Hold on).
* Death Industrial: Sirens of Rust, Iron Lung Engine (Hold on, tempo
  synced breath and piston chatter), Gallows Bow, Interference Grid.
* Arpeggios and Sequences (the arpeggiator; each carries a pattern):
  Cold Wave Arp (Up, two octaves, sixteenths, chorus and a dotted echo),
  Neon Crypt Sequence (16 steps with accents into the filter, rests and
  octave jumps), Ritual Pulse Arp (bowed lyre chords in swung eighths,
  accents and rests like a drum circle), Glass Rain Arp (Random over three
  octaves in thirty-seconds), Funeral March Sequence (organ chords, ties
  make the long-short march rhythm), Hearse Lights Arp (mono square
  gliding Up-Down three octaves, swung), Catacomb Bells Sequence (bells,
  12 steps Down with a minor figure), Blood Moon Choir Arp (tape choir in
  triplets, As played, latched), Iron Dance Sequence (driven mono bass,
  octave jumps, accents and ties), Black Ice Cascade (Down four octaves in
  dotted eighths into a frozen reverb). They are level matched like the
  others (measured free running at 120 BPM with the fingerprint chord).

Added in 0.6 (nine; each passes the same new-preset test: -13 dB within
1.5 dB, a print and a band profile unlike every other preset):

* Lofi Noir (placed with its category): Smoked Vibraphone (sine bars
  with a glass partial, a 4.5 Hz motor tremolo on the amp, worn tape).
* Doom: Monolith Fuzz Bass (mono, detuned saw and pulse, ladder drive 85
  and hot tape, to double down-tuned guitars), Funeral Choir Swell (a
  five-voice choir through the formant filter on O with a drifting vowel,
  a tape choir an octave below, opening over eight seconds), Lament Cello
  Lead (legato cello pair with a vibrato that fades in and a dotted echo).
* Ritual Percussion: Frame Drum (a sine whose pitch drops five semitones
  in 90 ms, a noise slap brighter with velocity; play it low), Iron Gong
  (metal frame of the gong, phase modulated by a silent fifth that flares
  with the amp envelope, twelve seconds of bloom).
* Dread: Rising Dread (scraped metal in a key-tracked comb while the bass
  oscillator and the second filter climb for 25 seconds), Seance Radio
  (shortwave hopping on a sample and hold, static, ping-pong eighths and
  worn tape), Catacomb Heartbeat (a sub sine and dark noise thumping twice
  a beat with the tempo, Hold on).

Added in 0.7 (65, placed with their categories; two new categories at the
end, 24 in all, so the menu's category list fits). Each passes the same
new-preset test, and was checked for limiter load (most below 5 dB of
gain reduction on the fingerprint chord, none above what the released
drones reach), pitch and envelope paths:

* Dark Ambient: Void Bass, Dread Swell (seven cellos opening, widening and
  growing over eight seconds), Cavern Breath (key-tracked band of breath,
  vowels on a sample and hold), Ossuary Drone (Hold on; the throat's
  overtone rises on Env 3), Glacial Halo, Ghost Signal Drift, Sepulchre
  Choir, Tidal Dread (one global wave on cutoff and level).
* Old School Goth: Chorused Pick Bass (Env 3 puts a noise click on the
  pick), Mausoleum String Machine, Obsidian Brass, Glass Tears Lead,
  Cold Bell Pluck (FM bell, index on the amp envelope), Post-Punk Eighths
  (sequenced mono bass, octave jumps), Black Lace Sequence (sixteenths,
  accents into the filter, dotted ping-pong), Syndrum Fall, Mourning Vox
  Pad.
* Death Industrial: Noise Wall (Hold on), Rivet Hammer (FM metal strike),
  Furnace Sub, Feedback Howl (a wandering resonant band-pass, kept below
  self-oscillation), Piston Pulse (Hold on, tempo-gated eighths with
  sixteenth chatter), Bunker Hum, Chain Drag, Grinder Sequence (Random
  over two octaves with rests and accents).
* Pagan Ambient: Spirit Throat Drone (Hold on), Bone Flute Lament, Jaw
  Harp (pulse through the formant filter, Env 3 and an LFO on Vowel),
  Frost Spirits, Ritual Fire (embers from Tape Age at 100 and an S&H on
  the noise), Shaman Circle Arp (Up-Down in swung triplets, 12 steps),
  Overtone Chant.
* Ritual Percussion: Deep Skin Drum, Bone Rattle, Barrow Tom, Slit Log
  Drum.
* Doom: Sludge Chord Bass (fuzz with a notch scooping the mids), Doom Wail
  Lead, Dirge Organ Bass, Tar Pit Drone (Hold on, sinks slowly), Funeral
  Doom Pad.
* Dread: Haunted Nursery, Under the Floorboards, Shrieking Strings,
  Possession Choir (FM ring tone and a pitch that sinks), Night Terror
  Pulse (Env 3 on Rate 1: the tremolo speeds up while held).
* Arpeggios and Sequences: War Drum Ostinato, Banner March (horn chords,
  ties for the dotted march rhythm), Legion Ostinato (triplet strings),
  Spirit Circle Arp (latched).
* Lofi Noir: Detective Piano, Midnight Celesta, Hazy Reed Piano, Smoke
  Room Organ.
* Dungeon Synth (new): Castle Hall Organ, Tower Choir, Wizard's Flute,
  Forest Kingdom Strings, Crypt Harpsichord, Dungeon Bell Keys.
* Cinematic (new): Abyss Riser (an octave up and the filter open over
  four seconds), Trailer Impact, Sub Drop, Reverse Swell, Dark Horizon
  Brass.

Added after 0.7.0 (23, for gothic, Satie-like piano and chip sounds; placed
with their categories, plus Retro SID at the end as the 25th category, the
most the menu test allows). Each passes the same new-preset test (level
within 1.5 dB of -13 dBFS, a print and band profile unlike every other
preset), is silent without notes and after its tail, and was checked for
limiter load on the fingerprint chord (peak without the limiter about 5
dB or less over its threshold, except the Gothic Harpsichord at about 8.5
dB on the attack of three pulses starting in phase, like the Crypt
Harpsichord).
None uses Hold:

* Old School Goth: Deathrock Lead (mono, pulse and saw through a fast
  chorus near a flanger, a vibrato that creeps in), Nave of Shadows (organ
  ranks and a hummed choir swelling in a stone nave), Flanged String
  Machine (thin saws, a chorus at 0.14 Hz and full mix sweeping like a jet
  flange, a slow filter wave), Batcave Bass (driven saw and narrow pulse,
  a picked snap and a long decay, no chorus), Tolling Choir Bell (a metal
  bell whose strike fades while Env 3 raises a choir), Gothic Harpsichord
  (two quilled pulses an octave apart and a soft sixteen-foot saw), Gothic
  Machine Stab (a short brassy chord stab for drum-machine songs, a big
  short room and an eighth echo).
* Lofi Noir, the Satie pianos (all velocity sensitive, decaying freely with
  no sustain, the key up damps them): Gymnopedie Upright (strings a few
  cents apart, gentle wow, nine seconds of decay), Felt Piano Room (round
  and close, opens a little when struck hard), Worn Parlour Piano (a third
  string mistuned, a high-pass, worn tape), Cafe 1926 Piano (a narrow band,
  quick fade, Tape Age 70 for crackle that only plays with the sound),
  Dusty Celesta Piano (a glassy bar an octave up, a sine ping on Env 3, a
  dotted echo), Cassette Piano (tape drive 60, wow 60, a dull top, Age only
  15 so the rest stays silent), Distant Hall Piano (dark body, slow hammer,
  a seven second hall).
* Retro SID (new; chip character from the engine's own means: pulses with
  width modulation, triangles, the 12 dB Low filter, phase modulation in
  place of ring modulation and hard sync, the arpeggiator for chord
  arpeggios): Noir SID Lead (mono pulse, slow PWM, delayed vibrato), SID
  PWM Pad (two pulses sweeping their widths against each other), Ring Mod
  SID Bells (a triangle phase modulated by a partner a tritone and an
  octave up, the clang on the amp envelope), SID Minor Chord Arp (Mono, Up,
  1/32 T at gate 100: one voice flickers through the held chord as trackers
  faked chords), SID Dark Bass (triangle over a pulse an octave down,
  plucked filter), SID Ambient Drone (triangle and a fifth pulse, a global
  wave on the filter, nine second reverb), Loader Screen Nocturne (16-step
  sequence with octaves, fifths, rests, a tie and accents, ping-pong echo),
  Sync Tear Lead (legato saw phase modulated by a pulse, Env 3 sweeping the
  index for a sync-like tear), Cold Tracker Echoes (Down over two octaves in
  eighths into long echoes).

Added after 0.7.0, the sweep batch (20, in a new category at the end,
Sweeps and Pulses, the 26th: the menu test's sanity bound on categories
went from 25 to 26 for it; the menu scrolls). Each uses the sweep filter,
passes the same new-preset test (level within 1.5 dB of -13 dBFS, a print
and band profile unlike every other preset), is silent without notes and
ends silent after its tail (a test), and was checked for limiter load on
the fingerprint chord (3.5 dB or less of reduction, most under 1 dB).
None uses Hold. They carry a `tags` header line (ignored until the kit
reads it):

* Synced Ladder Sweep Pad (saw pad, ladder Sine a bar, right side 90
  degrees ahead), Gated Sixteenths Pad (choir and saws, Low 12 Square
  1/16), Dotted Eighth Filter Pulse (ladder Saw Down 1/8 D with a dotted
  echo), Two Bar Ladder Swell (drone and saws, driven ladder Triangle two
  bars, resonance 65), Triplet Wobble Bass (mono, ladder Sine 1/8 T,
  restarted on each note), Sample and Hold Filter Sequence (band-pass S&H
  in sixteenths, the same pattern on every song pass), Berlin Step Filter
  Sequence (arpeggiator Up two octaves in sixteenths against Steps 8),
  Ping-Pong Sweep Drone (bowed drone, Low 12 Sine two bars, sides 180
  degrees apart), Notch Phaser Pad (string machine, phaser over four bars),
  Cold Wave Pulse (pulse and saw chord gated on Gate 3-3-2, chorused),
  Industrial Noise Sweep (metal and noise, driven high-pass Saw Up a bar),
  Ritual Breath Drone (throat drone breathing U to A on the vowel filter in
  half notes), Choir Quarter Pulse (choir, Low 12 Square quarters, Smooth
  55), Doom Half-Note Grind (mono fuzz saws, ladder Saw Down half notes,
  drive 80), Smoke Room Notch Organ (organ, notch on Smooth random a bar,
  worn tape), Smooth Random Haze (glass and PCM, Low 12 Smooth half notes,
  wide), Hurdy Gate Dance (hurdy through a band-pass Gate 3-3-2 in
  eighths), Vowel Step Choir (tape choir on Steps 4 through the vowels in
  quarters), Free Running Cello Swirl (cellos, phaser at a free 0.13 Hz,
  sides opposite), Furnace Step Pulse (sub, saw and dark noise, ladder Steps
  16 in sixteenths at full drive).

Wide, reverb-heavy patches measure low on the mid channel the tests use
(the reverb's wet signal is mostly side): keep their reverb mix moderate
or the level match pushes the output into the limiter.

## Tests

`cargo test -p nirusynth --release` (and in debug for overflow checks):
the 32 released presets render exactly as in 0.3.0 (a fixed performance
with a chord, a late note, the wheel and a bend; 40 block energies and 100
samples per channel compared with `testdata/presets-0.3.0.txt`, samples
within 1e-6; written before any change after 0.3.0, rewritten only with
`NIRUSYNTH_BLESS_GOLDEN=1`, which must never be used to accept a change to
a released preset); silence without notes for every preset; pitch at eight keys and three
sample rates within 1 cent; pitch bend at three ranges; notes start on
their sample offset; release ends within the release time; voice stealing
and structure changes do not click (max sample step); aliasing of high saw,
square, choir, metal, hurdy and PCM notes below -70 dB (radio below -68 dB) (and a naive saw fails the same
measure); filter responses (ladder slope, resonance peak, self-oscillation
pitch, SVF modes, formant vowels, comb peaks, the display model); cutoff
darkens the sound; mono, legato, glide time, hold and the sustain pedal;
synced LFO periods at two tempos in both modes; finite and bounded output
for extreme settings and every preset at 44.1 to 192 kHz; the limiter keeps
peaks at or below 0.98; presets parse with known keys (at least 140, in at most 26 categories), are level matched
and differ in spectrum, swell, tail, width and movement; every new preset
is within 1.5 dB of -13 dBFS, sits in a new category after the released
ones (contiguous with its category), and differs from every other preset both in that print and in its
half-octave band profile (more than 1.5 dB on average); the arpeggiator
plays each mode in its order (a chord arriving a sample apart), steps and
gates fall on their samples at 90 and 140 BPM with and without swing,
locked to the song and free running, latch holds until a new chord and
stops when let go, the sequencer rests, accents, ties and transposes,
nothing is left on after a transport stop, a mode change, arpeggiator off,
all notes off or a key release anywhere in a step, Off changes nothing,
every arpeggiator preset plays and ends, and the display edits the
pattern (click, drag, wheel, double click) which is saved with the
state; each new wavetable
has its intended spectrum (the throat's sung harmonic per frame, the rosin
grain and drone strings, the growing hurdy buzz, the hollow birch horn and
brightening lur, the tape loss, glass partials off the harmonic grid, the
radio band and sidebands, the plenum's 16' and ranks, the cello's bow
position and body, the PCM staircase images); Tape Age darkens, hisses
only while there is sound and ends silent, and Wow moves the pitch by a
few cents (none at zero); the editor fits,
uses every parameter and no two controls overlap; the cost. The sweep:
off it is bit-transparent (the same samples with every other sweep
setting moved, and the module leaves a buffer untouched) and the released
presets load with it off; its phase locks to the song position (a run
joining at beat 5.3 matches one from the song start, and both sit where
the shape says, the right side a quarter cycle ahead); rates follow the
tempo (square periods at 90 to 140 BPM for 1/4, 1/8 D, 1/8 T and a bar,
locked and free, Gate 3-3-2 opening on steps 0, 3 and 6 of eight, Free in
Hz, First note restarting the cycle); no clicks at step changes (a 110 Hz
tone through every type and five shapes at 1/32 and 180 BPM moves at most
three times as fast as the tone without resonance, bounded with it;
switching on, off and between types while it plays); every type at full
resonance and drive at 44.1 to 192 kHz with the fastest steps at 999 BPM
stays finite and bounded on loud noise and an impulse, and returns to
exactly zero; every sweep preset ends silent after its tail; its cost.

## Measured CPU

48 kHz, one core of the development machine (other builds running):

* Eight voices of a rich pad (saw x5 unison, choir x5, square x3, sub,
  noise, ladder plus formant filter, two matrix slots, all four effects):
  7.6 to 8.6 % of a core, about 0.8 % per voice after the effects. Tape Age
  and Wow cost nothing at zero.
* The sweep filter alone: 0.25 to 0.5 % of a core (ladder and SVF types),
  about 0.75 % (phaser, vowel); nothing when off.
* One voice of the same patch with all effects: 2.4 to 2.8 %; the effects
  alone take about 1.5 to 2 %.

The kit's guideline of 2 % per instance is for effects; a polyphonic
synthesizer with unison costs more, roughly 1 % per rich voice.

## Unfinished and limits

* The sweep follows the tempo at slice starts (16 samples at most), and a
  host tempo ramp is followed per slice; its patterns are built in (four
  step shapes), not editable, and the main display does not draw it.
* The sweep's ladder stops just short of self-oscillation on purpose, so
  every sweep preset ends silent; the voice filters keep the screaming
  ladder.

* The arpeggiator follows the tempo only at block (and slice) starts; a
  host tempo ramp within a block is heard at the next block.
* A tied step keeps the previous pitch; there is no slide (use Mono with
  Glide for 303-like slides on every step).
* The FM modulator is the oscillator's unison average; a non-sine modulator
  still adds sidebands the Carson limit does not count, so very bright FM
  can alias a little at high notes.
* The global LFOs ignore the Rate 1 and Rate 2 matrix targets.
* No aftertouch or MPE; per-note expression is limited to velocity, key and
  Random.
* Linear table interpolation leaves images near -75 dB for notes that use
  the 128-harmonic level; inaudible, but not zero. The Radio table puts its
  energy high in each level, where the images are strongest: about -70 dB
  at worst (key 84 at 44.1 kHz).
* The wavetables are static spectra: the moving parts of the new sounds
  (the throat's overtone melody, the hurdy strokes, the tape wobble) come
  from LFOs and envelopes on Shape and from Tape Wow, so they are set in
  the presets, not built into the waves.
* The display draws the filter at its knob settings (without key tracking,
  envelope or modulation).
