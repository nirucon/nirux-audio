# NIRUMOOD notes

NIRUMOOD, "ANALOG LADDER SYNTHESIZER": a classic analog synthesizer in the
style of the American ladder-filter synths of the 1970s, on one front panel
you just turn knobs on. Three oscillators and noise into a mixer you can
overdrive, a 24 dB transistor ladder, two snappy contours, glide, an LFO,
a tempo-locked filter SWEEP, mono, legato, paraphonic and poly voices with
unison, an arpeggiator and a small chorus, echo and space. CLAP and VST3
instrument (no LV2: the kit builds instruments as CLAP and VST3 only),
built on the niruaudio kit. Editor 1120 x 486 logical pixels.

## Architecture

| File | Contents |
| --- | --- |
| `src/params.rs` | The parameter table (75 rows, append only, each with a hover help line) and the choice lists (append only) |
| `src/dsp.rs` | Fast curves (exp2, tan, sine), PolyBLEP/BLAMP oscillators, the ladder, the contours, drift and noise |
| `src/voice.rs` | An oscillator set (three oscillators and noise for one note) and a channel (mixer, ladder at 2x, contours, amplifier) |
| `src/arp.rs` | The arpeggiator: held keys in, notes out on their sample |
| `src/engine.rs` | Note handling (mono, legato, paraphonic, poly, unison), the arpeggiator's timing, the LFO and the sweep, per block settings, the effects |
| `src/fx.rs` | Chorus or ensemble, tape/BBD echo, plate or hall space, output level and soft limiter |
| `src/display.rs` | The scope (filter response with the live cutoff, the sweep shape with its position) and the row captions |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/tests.rs` | Engine tests (see below) |

Processing runs in slices of at most 16 samples. A block is also split at
every note and every arpeggiator step and gate end, so notes start on their
exact sample. Per slice the engine updates bend, the mod wheel depth and
glide; the LFO and the sweep are computed per sample for the slice; each
voice then renders the slice. Nothing in `process` allocates, locks or does
I/O (delay lines are allocated in `new`). Denormals are flushed by the
kit's guard around `process`.

## Oscillators and mixer

* Waves: Triangle, Shark (the triangle-saw hybrid: half of each), Saw,
  Square, Wide pulse (30 %) and Narrow pulse (12 %). Saw and pulses use
  two-sample PolyBLEP steps, triangle and shark PolyBLAMP corners. Pulses
  have their DC removed.
* Range 32' to 2' (8' plays the key as written) and Tune -7 to +7
  semitones per oscillator.
* Osc 3 Kbd off: osc 3 ignores the keys (and bend) and stays at its range
  and tune from middle C. Osc 3 Low: seven octaves down and not
  band-limited, a slow modulation source (about 2 Hz at 8').
* The oscillators run at the filter's rate (twice the host rate below 80
  kHz), so the steps are generated with half the aliasing and no upsampler
  is needed. A saw at C7 and G7 measures its inharmonic energy below 16 kHz
  at -60 and -58 dB.
* Mixer: Osc 1 to 3 (audio taper), Noise (white or pink, Paul Kellet's
  filter) and Feedback (the voice's own ladder output, saturated, fed back
  into the mixer like the classic cable from the output into the external
  input). Levels above about 60 % drive the ladder's input stage: three
  oscillators at 100 % saturate it hard, the classic trick.

## The ladder

A four-pole transistor ladder in zero-delay-feedback form: four TPT
one-poles, the feedback loop solved without a unit delay, the input stage
saturating like the differential pair at the bottom of the ladder (a
rational tanh) and each pole saturating softly. It runs at twice the host
rate below 80 kHz (a 10-coefficient polyphase half-band from the kit takes
it back down) and at the host rate above.

* Cutoff 20 Hz to 20 kHz, Emphasis (k = 4.4 at 100 %; it self-oscillates
  above about 91 %), Contour amount -100 to +100 % (5 octaves), Key
  tracking Off, 1/3, 2/3 or Full (relative to middle C), Velocity (soft
  notes darker, up to 3 octaves), Drive (0 to +24 dB into the ladder with
  partial make-up).
* Self-oscillation tracks the keyboard: with Full tracking and the cutoff at
  261.63 Hz every key sings at its own pitch (measured within 1 cent at
  44.1, 48 and 96 kHz from C2 to C6). A note start knocks the poles so a
  resonant ladder rings at once (kicks and toms).
* Bass loss: the DC gain falls as 1 / (1 + k) as on the original (-13.5 dB
  at 85 % emphasis, measured at 110 Hz); Bass Comp feeds 80 % of it back
  in (-1.4 dB).
* Slope: 24 dB (the fourth pole) or 12 dB (the second pole, the feedback
  still from the fourth, as in multimode ladders).
* Analog Vintage: per voice a fixed calibration error (up to 3 cents per
  oscillator, 0.1 octave of cutoff) and a slow smooth wander (6 cents,
  0.12 octave) scaled by Vintage.

## Contours

Filter and Loudness, each Attack, Decay, Sustain, Release, with the curves
of an RC contour generator: the attack charges towards 1.5 and turns into
the decay on reaching 1 (snappy), decay and release fall exponentially
(the time is to within 1 %). Retriggers continue from the current level.
Decay Rel makes both releases use their decay times (the classic switch).
Velocity to Amp sets how much the velocity sets the loudness.

## Voices

Eight channels (filter and amplifier) and eight oscillator sets.

* Mono: last note priority, every note retriggers the contours; releasing
  the top note returns to the one still held (no retrigger).
* Legato: as Mono, but notes that overlap do not retrigger.
* Glide (0 to 5 s, an RC curve that covers 95 % of the interval in the
  glide time) in mode Legato (only between overlapping notes) or Always.
* Para: paraphonic. Every key gets its own set of three oscillators (up to
  Voices), all through one ladder and one pair of contours, which every new
  key retriggers. A key let go while others are held fades its oscillators
  in 4 ms; the last key releases the shared contours.
* Poly: up to Voices notes (1 to 8). Stealing: a released voice (the
  quietest) first, else the oldest. A stolen voice continues its contours
  from where they are.
* Unison Off, 2, 3 or 4: each note takes that many channels, spread by
  Detune (up to 25 cents each side) and across the stereo field. In Poly
  the playable notes are 8 divided by the unison count.
* Pitch bend 1 to 24 semitones (smoothed over 4 ms), the mod wheel (CC 1)
  and the sustain pedal (CC 64) are handled.

## Modulation

One global LFO (Triangle, Square, Saw Up, Saw Down, S&H, Smooth random;
0.05 to 30 Hz or synced from 4 bars to 1/32 with dotted and triplet
lengths, locked to the song position while the host plays) or Osc 3 or
Noise as the Source, to Pitch (up to 12 semitones, square law so small
amounts are fine vibrato), Filter (3 octaves), Pulse Width (Square, Wide and
Narrow) and Amp (tremolo). Osc 3 and Noise work at audio rate (filter FM,
growl). Wheel sets how much the mod wheel controls the depth: at 100 % the
depths follow the wheel (silent with the wheel down), at 0 % they are fixed.

## Sweep

The tempo-synced filter sweep, separate from the LFO.

* Shapes: Sine and Triangle (starting at the bottom), Saw Up, Saw Down,
  Square, Steps (a built-in 16-step pattern: Pulse 8, Rise 16, Gallop,
  Berlin, Ritual, Stutter, Cascade, Heartbeat), S&H and Smooth random.
* Rate: Free (0.02 to 20 Hz) or 4 bars to 1/32 with dotted and triplet
  lengths. For Steps, S&H and Smooth the rate is the length of one step, so
  a 16-step pattern at 1/16 lasts one bar.
* Locking: while the host plays and gives a song position, the sweep's
  position is the song position divided by the cycle (a loop or a jump
  lands on the right spot; random values are a hash of the cycle number,
  so they repeat with the song). Otherwise it runs at the host tempo (120
  BPM without one) or the free rate, restarting with a note after silence.
* Depth -100 to +100 % (4 octaves on the cutoff), Amp Gate (the sweep
  gates the loudness: 100 % chops a held chord into pulses), Stereo (the
  right channel up to half a cycle later: with depth it runs a second
  ladder per voice, so cost rises a little), Smooth (rounds steps and edges,
  at least 1.5 ms so a gate never clicks).

## Arpeggiator

Off, Up, Down, Up-Down (the ends not repeated), Random (never the same
place twice in a row), Order (as played); Rate 1/4 to 1/32 with dotted and
triplet lengths; Octaves 1 to 3; Gate 5 to 100 % (100 % joins the notes,
so Legato with glide slides between steps); Latch.

* While the host plays with a song position, step k sits k steps from the
  song start; a run that starts mid-step waits for the next step unless the
  key came within 30 ms of a step. Otherwise it runs free at the tempo and
  the first step plays on the key.
* The keys of a chord arrive a sample or two apart: a key within 30 ms of
  the first step plays that step again with the whole chord.
* No stuck notes: the last key up ends the note, turning the arpeggiator
  off ends its note, all notes off resets it, Latch off drops keys no
  longer down. The sustain pedal latches while the arpeggiator runs.

## Effects and output

* Chorus: two swept taps (one per side, opposite phase) on the mono sum
  through a 7 kHz bucket-brigade low-pass. Ensemble: three taps per side with
  a slow sweep and a fast shimmer, the string machine's ensemble.
* Echo: synced times 1/16 to 1 bar (at most 4 s), Repeats up to 95 %
  through a two-pole 3.2 kHz low-pass, a 120 Hz high-pass and a saturating
  loop, with a slight wow and the repeats cross-fed between the sides
  (tape and BBD character).
* Space: Plate (short bright lines) or Hall (longer, darker, a pre-delay),
  an eight-line Hadamard feedback network after four diffusers per side,
  Decay as RT60 from 0.3 to 12 s.
* Output level (-24 to +12 dB) and the soft limiter (0.8 ms attack, 220
  ms release, peaks kept at or below 0.98).

Effects empty their lines when their mix reaches zero. Tail reported to the
host: the amp release x 1.2 + the echo's feedback tail + the space decay x
1.2.

## Parameters

75 parameters (keys in brackets): oscillators (`o1_*` to `o3_*`: wave,
range, tune; `o3_low`, `o3_kbd`), mixer (`o1_level`, `o2_level`,
`o3_level`, `noise_level`, `noise_color`, `feedback`), filter (`cutoff`,
`emphasis`, `contour`, `key_track`, `filter_mode`, `drive`, `bass_comp`,
`vel_filter`), contours (`f_attack`, `f_decay`, `f_sustain`, `f_release`,
`a_attack`, `a_decay`, `a_sustain`, `a_release`, `decay_rel`, `vel_amp`),
modulation (`lfo_shape`, `lfo_rate`, `lfo_sync`, `mod_src`, `mod_pitch`,
`mod_filter`, `mod_pw`, `mod_amp`, `mod_wheel`), sweep (`sweep_shape`,
`sweep_rate`, `sweep_free`, `sweep_depth`, `sweep_amp`, `sweep_phase`,
`sweep_smooth`, `sweep_pattern`), voice (`voice_mode`, `voices`, `unison`,
`detune`, `glide`, `glide_mode`, `bend_range`, `vintage`), arpeggiator
(`arp_mode`, `arp_rate`, `arp_oct`, `arp_gate`, `arp_latch`), effects
(`chorus_mode`, `chorus_mix`, `delay_time`, `delay_feedback`, `delay_mix`,
`space_mode`, `space_decay`, `space_mix`) and output (`output`,
`limiter`). Every parameter has a hover help line under 40 characters.

| Group | Controls |
| --- | --- |
| OSCILLATORS | Wave, Range, Tune for each; Kbd and Low for osc 3 |
| MIXER | Osc 1, Osc 2, Osc 3, Noise, Color, Feedback |
| FILTER | Cutoff, Emphasis, Contour (large), Key Trk, Slope, Drive, Velocity, Bass Comp |
| CONTOURS | Filter and Loud Attack, Decay, Sustain, Release; Decay Rel; Velocity (amp) |
| MODULATION | Source, Shape, Rate, Sync, Wheel; Pitch, Filter, Pulse W, Amp |
| SWEEP | Shape, Rate, Free, Pattern; Depth, Amp Gate, Stereo, Smooth |
| VOICE | Mode, Voices, Unison, Detune; Glide, Glide By, Bend, Vintage |
| ARPEGGIATOR | Mode, Rate, Octaves; Gate, Latch |
| FX | Chorus, Ch Mix, Echo, Repeats; Space, Decay, Sp Mix, Echo Mix |
| OUTPUT | Level, Limiter, reduction lamps |

## Editor

Two bands: OSCILLATORS (row captions OSC 1 to 3), MIXER, FILTER (three
large knobs), CONTOURS (rows FILTER and LOUD) and the scope on top;
MODULATION, SWEEP, VOICE, ARPEGGIATOR, FX and OUTPUT below. Choices with
many options are knobs that show the option's name. The scope shows the
ladder's response from the knobs (the linear model) with an accent line at
the cutoff the newest voice has now (contour, sweep and modulation
included), and below it the sweep's shape (two cycles, or the 16 steps of a
stepped shape) with a dot where it plays. It redraws on a parameter change
and when the live cutoff or the sweep position moves visibly. Hover help on
every control and on both halves of the scope.

## Presets (93)

93 factory presets in 9 categories (the menu lists them in this order). Each
file starts with a one-line `#` comment and carries a `tags = "..."` header
line (read by a coming kit feature; the kit ignores unknown header fields
today). Levels are measured on a three-note chord (48, 55, 60, velocity
0.8, held four seconds at 120 BPM, free running) and matched to -13 dBFS
RMS within 2 dB (short hits by their loudest 50 ms, 4 dB down); every
preset differs from every other in its print (spectral centre, swell, tail,
width, movement) or by more than 1.5 dB on average in its half-octave band
profile. 24 presets have a tempo-synced sweep. No preset uses Latch.

* Start: Init (a saw through the ladder, mono).
* Bass (14): Ladder Fat Bass, Sub Cellar, Doom Monolith Bass, Acid Grave,
  Cold Wave Pick, Deathrock Drive Bass, Noir Upright Pluck, Berlin Root
  Bass, Night Drive Bass, Rust Furnace Bass, Ritual Drum Bass, Glide
  Serpent Bass, Feedback Sludge, Wobble Dirge Bass.
* Leads (12): Solo Glide Lead, Torn Signal Lead (sync-like), Noir Theremin,
  Gothic Wail Lead, Neon Unison Lead, Berlin Flute Lead, Howling Iron Lead,
  Whistling Ladder (the self-oscillating filter plays), Pagan Horn Lead, Cold
  Steel Lead, Dread Siren Lead, Octave Bite Lead.
* Sequences and Arps (12): Berlin Pulse Arp, Cathedral Sequencer,
  Kosmische Ostinato, Coldwave Arp Lines, Synthwave Runner, Random Crypt
  Arp, Down Into The Well, Ritual Fire Arp, Sixteenth Dread, Legato Slide
  Arp, Night Bus Arp, Tangent Machine.
* Pads and Strings (10): Ladder String Machine, Funeral Velvet Pad, Cold
  Mist Pad, Synthwave Horizon Pad, Paraphonic Choir Ghost, Noir Smoke
  Strings, Breathing Fog Pad, Bleak Choir Strings, Iron Curtain Pad,
  Ancestral Hall Pad.
* Brass and Keys (9): Brass Section Stab, Black Brass Swell, Mono Brass
  Lead, Synth Clav Pluck, Ladder Organ, Glass Bell Keys, Electric Noir Keys,
  Retro Poly Stab, Funeral Harmonium.
* Sweeps and Pulses (17, all tempo synced): Quarter Pump Sweep, Eighth Note
  Throb, Berlin Steps Filter, Gallop Gate, Ritual Heartbeat, Stutter
  Machine, Cascade Rain, Rising Tide Saw, Falling Ash Saw, Stereo Spiral,
  Random Static Hold, Smoke Drift Random, Dotted Pulse Wave, Triplet
  Shiver, Four Bar Bloom, Pulse Eight Gate, Rise Sixteen Build.
* Drones and Atmospheres (9): Abyssal Ladder Drone, Wind Over Barrows,
  Ocean Of Ash, Monastery Hum, Death Industrial Hum, Shortwave Void, Self
  Oscillating Choir, Catacomb Breath, Black Sun Drone.
* FX and Percussion (9): Ladder Kick, Ritual Tom, Iron Snare Hiss, Rusted
  Hat, Signal Zap, Thunder Roll, Siren From The Fog, Geiger Crackle, Pagan
  Clap.

## Measured CPU

48 kHz, one core of the development machine (with other builds running, so
the numbers vary by a third between runs). The test patch is a heavy one:
three oscillators and noise, emphasis, LFO to the filter and a stereo sweep
(two ladders per voice):

* One voice: 1.0 to 1.6 % of a core.
* Eight voices (Poly): 7.2 to 9.0 % (about 1 % per voice).
* Eight voices with ensemble, echo and hall: 8.4 to 9.6 %.

Without the stereo sweep a voice runs one ladder and costs about a third
less. The ladder and oscillators run at 2x below 80 kHz; at 88.2 kHz and
above they run at the host rate.

## Tests

`cargo test -p nirumood --release` (35 tests): the parameter table is
stable (75 keys in order, short names, help lines under 40 characters
without long dashes); no trademark names anywhere; silence without notes
for every preset; pitch of four waves at six keys and three rates within 1
cent; ranges, tune and bend; a saw at C7 and G7 has its inharmonic energy
below -50 dB (measured -60 and -58 dB); the ladder's model (-12 dB at the
cutoff, 24 and 12 dB per octave), a low cutoff darkens, emphasis peaks, the
bass loss and its compensation; self-oscillation pitch follows the keys
within 5 cents (measured within 1 cent) at 44.1, 48 and 96 kHz and starts
at once; cutoff and contour change the brightness; the sweep's gate edges
fall on the song's beats at 90, 120 and 140 BPM from odd start positions
and its position equals the song position, it runs free at the tempo from
the note, moves the cutoff by its depth and the stereo phase splits the
channels; mono retriggers, legato does not, glide in both glide modes,
return to a held key; unison stacks and spreads; poly allocation and
stealing; paraphonic sets through one filter; the arpeggiator's order for
each mode (a chord arriving a sample apart), its timing free and locked
to the song, latch, no stuck notes after a key release, arpeggiator off
or all notes off; finite and bounded output with extreme settings and every
preset at 44.1 to 192 kHz; the limiter keeps peaks below 0.98; presets are
complete (at least 85, at most 10 categories, contiguous, tags, comment, at
least 15 tempo sweeps), level matched, distinct, never above 0.99 peak and
silent once their tail has ended; the editor fits, uses every parameter, no
controls or groups overlap; the scope has hover help; the cost. The ignored
`preset_levels` test prints the measurements for tuning presets.
`cargo clippy -p nirumood --release --all-targets -- -D warnings` and
`cargo fmt` are clean.

## Hardware controllers (0.30)

CC 70 to 77 on any channel move K1 to K8 (`niruaudio::hw`) with soft
takeover; the K tag sits on each of these controls in the editor, lit
while the knob moves it, with an arrow while the knob has to catch up. The
moves are parameter changes the host records.

K1 to K8: Cutoff, Emphasis, Contour, Flt decay (the filter envelope's
decay), Release (the amp envelope's), Glide, Space (its mix), Output.
