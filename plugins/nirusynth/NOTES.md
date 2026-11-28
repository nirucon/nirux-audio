# NIRUSYNTH notes

NIRUSYNTH, "DARK SYNTHESIZER": a polyphonic synthesizer for dark ambient,
death industrial, pagan ambient and dark noir. CLAP and VST3 instrument
(no LV2), built on the niruaudio kit. Editor 1120 x 640 logical pixels.

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (125 rows, append only) and the choice lists |
| `src/tables.rs` | Band-limited single-cycle tables, built once per process with an inverse FFT |
| `src/dsp.rs` | Curves, the ADSR, LFOs, drift, the filters and their response for the display |
| `src/voice.rs` | One voice: oscillators, sub, noise, filters, envelopes, per-voice LFOs, the matrix |
| `src/synth.rs` | The engine: note handling, voice allocation and stealing, global LFOs, the frame of per-block settings, click-free structural changes |
| `src/fx.rs` | Tape, chorus/ensemble, delay, reverb, output level and soft limiter |
| `src/display.rs` | The main display, the keyboard and the row captions |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/tests.rs` | Engine tests (see below) |

Processing runs in control slices of at most 16 samples. A block is also
split at every note's offset, so notes start on their exact sample. At each
slice the engine updates pitch bend, the mod wheel and the global LFOs, and
every voice evaluates its modulation sources and the matrix, then renders
the slice. Everything that moves inside a slice (oscillator increments,
levels, table morph weights, all filter coefficients, amplitude and pan) is
ramped linearly per sample from the previous slice's value.

Nothing in `process` allocates, locks or does I/O. Buffers (comb lines,
delay, reverb) are allocated in `new`. The tables live in a process-wide
`OnceLock`, built on the first `Synth::new` (or by the editor), about 4 MB.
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

## Oscillators

Three per voice, each with Wave (Saw, Square, Triangle, Sine, Organ, Choir,
Metal, Drone), Shape, Octave (-3..+3), Semi, Fine (cents), Level, Unison (1,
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
* Output level (-24..+12 dB) and the soft limiter: a peak gain computer
  (0.8 ms attack, 220 ms release, threshold -1.9 dBFS) followed by a soft
  ceiling at -0.2 dBFS, so drones and big chords never clip hard. The
  reduction shows on the GR lamps.

Delay and reverb empty their lines when their Mix reaches zero, so turning
them on again never replays an old tail. Tail reported to the host: amp
release + reverb decay x 1.2 + the delay's feedback tail.

## Parameters

125 parameters in these groups (keys in brackets): OSC 1-3 (`o1_*` to
`o3_*`: wave, shape, oct, semi, fine, level, unison, detune), FM
(`fm_amount`, `fm_source`), sub (`sub_level`, `sub_mode`), noise
(`noise_level`, `noise_color`), filters (`f1_*`, `f2_*`: type, cutoff,
reso, drive, key, env; `filter_route`, `vowel`), envelopes (`amp_*`,
`fenv_*`, `env3_*`: attack, decay, sustain, release, curve), LFOs
(`lfo1_*` to `lfo3_*`: shape, rate, sync, phase, fade, mode), matrix
(`m1_*` to `m8_*`: src, dst, amount), voice (`voices`, `voice_mode`,
`glide`, `hold`, `bend_range`, `velocity`, `drift`, `spread`), effects
(`tape_drive`, `tape_mix`, `chorus_mode`, `chorus_rate`, `chorus_depth`,
`chorus_mix`, `delay_time`, `delay_feedback`, `delay_mix`, `delay_mode`,
`reverb_size`, `reverb_decay`, `reverb_tone`, `reverb_mix`) and output
(`output`, `limiter`). This is above the 80 to 110 first expected: the
three full LFOs and the eight matrix slots account for the difference.

## Editor

Three bands: OSC 1 / FM, OSC 2 / SUB, OSC 3 / NOISE, TAPE, CHORUS, DELAY and
REVERB on top (the effects are four small groups); FILTERS, ENVELOPES, LFO
and VOICE in the middle (rows named by small captions drawn as displays);
MOD MATRIX, the display and OUTPUT at the bottom. Choices with many options
are knobs that show the option's name; Routing is a switch, Hold and Limiter
are toggles.

The display shows the three oscillators' current cycles (wave and shape,
dimmed by level), the combined filter response of both filters (the linear
model, which the tests compare with the running filter) and the three
envelope shapes on a log time axis. Below it a keyboard (A0 to C8) lights
the sounding voices by level and shows the voice count, the mode and Hold.
The main display redraws only on a parameter change; the keyboard when a
voice's level moves by a twelfth. A moving frame takes 0.3 to 0.5 ms.

## Presets (32)

Levels are measured on a three-note chord and set to about -13 dBFS RMS.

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

## Tests

`cargo test -p nirusynth --release` (and in debug for overflow checks):
silence without notes for every preset; pitch at eight keys and three
sample rates within 1 cent; pitch bend at three ranges; notes start on
their sample offset; release ends within the release time; voice stealing
and structure changes do not click (max sample step); aliasing of high saw,
square, choir and metal notes below -70 dB (and a naive saw fails the same
measure); filter responses (ladder slope, resonance peak, self-oscillation
pitch, SVF modes, formant vowels, comb peaks, the display model); cutoff
darkens the sound; mono, legato, glide time, hold and the sustain pedal;
synced LFO periods at two tempos in both modes; finite and bounded output
for extreme settings and every preset at 44.1 to 192 kHz; the limiter keeps
peaks at or below 0.98; presets parse with known keys, are level matched
and differ in spectrum, swell, tail, width and movement; the editor fits,
uses every parameter and no two controls overlap; the cost.

## Measured CPU

48 kHz, one core of the development machine (other builds running):

* Eight voices of a rich pad (saw x5 unison, choir x5, square x3, sub,
  noise, ladder plus formant filter, two matrix slots, all four effects):
  7.6 to 8.4 % of a core, about 0.8 % per voice after the effects.
* One voice of the same patch with all effects: 2.4 to 2.8 %; the effects
  alone take about 1.5 to 2 %.

The kit's guideline of 2 % per instance is for effects; a polyphonic
synthesizer with unison costs more, roughly 1 % per rich voice.

## Unfinished and limits

* No arpeggiator.
* The FM modulator is the oscillator's unison average; a non-sine modulator
  still adds sidebands the Carson limit does not count, so very bright FM
  can alias a little at high notes.
* The global LFOs ignore the Rate 1 and Rate 2 matrix targets.
* No aftertouch or MPE; per-note expression is limited to velocity, key and
  Random.
* Linear table interpolation leaves images near -75 dB for notes that use
  the 128-harmonic level; inaudible, but not zero.
* The display draws the filter at its knob settings (without key tracking,
  envelope or modulation).
