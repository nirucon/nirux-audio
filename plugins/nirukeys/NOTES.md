# NIRUKEYS: notes

NIRUKEYS ("KEYBOARD INSTRUMENTS") is a set of playable keyboard
instruments: the sounds of real pianos, electric pianos, an organ and the
old tape keyboards, played from the keys with pedals. NIRUSYNTH, NIRUMOOD
and NIRUDRONE are synthesizers (oscillators, filters, envelopes to design a
sound); NIRUKEYS has no oscillator section: each instrument is a model of
how the real one makes its sound, with the few controls that instrument
has. CLAP and VST3 (an instrument; no LV2 build).

## Signal flow

```
notes, pedals ── voices (pianos, EPs, tape) ──┬─ piano bus ─ body ─ sympathetic strings ─┐
            └── organ (91 tonewheels) ─ scanner vibrato ─────────────────────────────────┤
                                                                                         v
            tone tilt ─ tube drive ─ rotary speaker ─ tremolo/autopan ─ tape ─ width ─ output
```

Every stage after the instruments works on every instrument (a tine piano
through the rotary, a piano on worn tape). Every control is smoothed per
sample and starts at its value (no ramp at the first block), so automation
does not click (the gate sweeps all 44 parameters).

## Pianos (Grand, Upright)

Modal synthesis: up to 64 partials per note, each a decaying sine made by a
complex rotation (four multiplies a sample), eight in a lane so they
vectorise; 128 oscillators per note at most.

- Partials sit at `n f0 sqrt(1 + B n^2)`: the inharmonicity B of a real
  string, about 1e-4 in the bass rising to 1e-2 at the top, 2.2 times more
  for the upright's shorter strings (measured: A2's 10th partial at 10.11
  times the fundamental, the upright's higher).
- The strike point (about 1/8 of the string) shapes the partial
  amplitudes; the hammer is a low-pass whose corner rises with velocity,
  the Hammer control, and falls with Felt and the soft pedal (350 Hz to
  about 7.7 kHz). The hammer's contact time (0.8 to 4 ms, shorter when hard)
  fades the note in. Partial phases are spread as dispersion spreads them,
  which keeps the attack's crest natural.
- Two to three strings per note above the bass: each partial is a fast
  "prompt" component and a slow "aftersound" one detuned by the Strings
  control (0.05 to 1.7 cents, 3.2 on the upright): beating and the two-stage
  decay of a real piano (measured on C3: 9 dB in the first 0.8 s, then
  3.2 dB per 0.8 s). Decay times follow the key (about 30 s in the low
  bass to under a second at the top), higher partials faster; Decay scales
  them by 0.35 to 2.8.
- Dampers: a released key's partials fall to 0.2 to 0.45 s (faster for high
  partials); the top 20 keys (from F6) have no dampers. The sustain pedal is
  continuous: half pedal lets the dampers only touch the strings (measured
  on C4 one second after release: -85 dB released, -73 dB half pedal,
  -46 dB full pedal). Sostenuto (CC66) holds the notes held when it went
  down; soft (CC67) makes new notes darker and about 3 dB quieter.
- Hammer thump (low noise burst, more with velocity and Hammer, less with
  Felt) and release noise (the damper felt, Release noise).
- Body: three resonances per side of the soundboard (grand) or cabinet
  (upright), scaled by Body.
- Sympathetic strings: twelve tuned combs (C2 to B2, every harmonic above
  them) fed by the piano, normalised so their energy gain is about one,
  ringing about 2.6 s; their level follows Resonance and opens with the
  sustain pedal (measured: +28 dB with the pedal down).
- Stretch: Railsback-like octave stretch, up to about +14 cents at C7 and
  about -40 cents at A0 at 100 %.

## Electric pianos (Tine EP, Reed EP)

- Tine: the tine (a long decay by key), the tonebar a hair off it (a slow
  shimmer), and the cantilever's upper modes (6.27 and 17.55 times) for the
  bell, set by Bell and velocity. The pickup is an asymmetric soft curve:
  played softly almost a sine, played hard it barks (measured on A3: the
  2nd harmonic -24 dB soft, -15.5 dB hard).
- Reed: a shorter reed with its upper modes, through an electrostatic-style
  pickup `x / (1 - c x)` (strong even harmonics, grit when played hard) and
  a nasal resonance near 1 kHz.
- Felt dampers stop a released note in about 0.12 s.

## Organ

- 91 tonewheels (C1 up) turn all the time while the organ sounds, each a
  complex rotation with a little 3rd harmonic (more on the lowest twelve):
  91 rotations a sample, shared by all keys.
- Nine drawbars per key (16', 5 1/3', 8', 4', 2 2/3', 2', 1 3/5', 1 1/3',
  1'), 3 dB a step, with foldback at both ends of the wheel range.
- Key contacts close one by one over up to 1.6 ms; Click sets how sharp
  they are (0.15 ms to 5 ms) and adds a short burst of contact noise
  (measured: +21 dB of energy at 2 to 4.4 kHz with Click at 100 %).
- Percussion: 2nd or 3rd harmonic, single trigger (only when no key is
  held), soft or normal, fast (0.75 s) or slow (2.2 s); it takes the 1'
  drawbar and, at normal level, a little of the drawbar level, as on the
  real organ.
- Leakage: every wheel faintly, only while the organ
  plays.
- Scanner vibrato V1 to V3 and chorus C1 to C3: a modulated delay at
  6.86 Hz (0.12 to 0.36 ms deep), the chorus mixing it with the dry sound,
  with the line box's gentle top cut.
- The organ has no velocity (as the real one). Sustain holds its keys.

## Tape choir, strings and flute

Synthesized in the spirit of the 1960s tape keyboards; no tape recordings
are used or needed. Choir: three detuned band-limited saws and breath
through four vowel formants that follow the register. Strings: three saws
through body resonances. Flute: a sine with a little 2nd and 3rd harmonic,
pitched breath noise and an attack chiff. Each note has its own tape: a
small fixed detune and a slow wobble of its own (Wow makes both larger),
a delayed vibrato, a pinch-roller attack and a pad release. With 8 s Tape on
a note runs out after eight seconds, as on the old machines.

## Effects

- Tone: a tilt around 900 Hz (-6 dB lows and +8 dB highs at the ends).
- Drive: a tube-like asymmetric soft clip with a tone low-pass that closes
  as it drives; off at 0 %.
- Rotary: the signal split at 800 Hz (4th order), the horn and the drum each
  a modulated delay (doppler, 0.52 and 0.15 ms) with amplitude modulation,
  two microphones set apart by Spread. Slow 50/40 rpm, Fast 405/354 rpm; the
  light horn changes speed in about a second, the heavy drum in 3 to 4.5
  seconds, Brake stops both (measured: horn at 1.5 to 6 Hz half a second
  after switching to fast, the drum slower). The mod wheel (CC1 over half)
  makes Slow fast. Off crossfades to the dry sound.
- Tremolo and autopan: a sine at Rate or synced to the tempo (1/1 to 1/16T);
  synced, the phase is pulled gently to the song position (no jump).
- Tape: wow and flutter (a modulated delay that is zero when Wow is 0, so
  there is no latency), Age (two-pole high cut from 19 kHz down to about
  2.3 kHz, gentle saturation, and hiss that sounds only while notes play).
- Width (mid/side) and Output.

## Voices

8 to 64 voices (Voices). When a new note needs a voice, a released note
fades out over 12 ms first, the oldest held one only when no released
one is left; a repeated key fades its earlier note over 60 ms (30 ms for
tape). Changing Instrument fades the sounding notes over 30 ms. All notes
off (CC120, CC123) fades everything and clears the sympathetic strings.
Pitch bend (Bend: off to 12 semitones) moves every instrument; A4 sets the
tuning of new notes (and the organ at once).

## Levels

Presets are level matched on a phrase (a chord, then a melody): the loudest
second between -24 and -16 dB RMS, peaks below -0.5 dBFS (a test). Pianos
sit about 3 dB lower in RMS than the other instruments because their attack
has a higher crest.

## Cost

Measured in `cost_is_low` (release build, 48 kHz, best of five; with
rotary, tape, drive and tremolo all on):

| Instrument | 4 notes | 32 notes held with the pedal |
| --- | --- | --- |
| Grand | 1.8 % | 4.2 % |
| Upright | 1.4 % | 3.4 % |
| Tine EP | 1.2 % | 1.6 % |
| Reed EP | 1.0 % | 1.0 % |
| Organ (all drawbars, percussion, C3) | 2.2 % | 4.2 % |
| Choir | 1.4 % | 3.8 % |
| Strings | 1.4 % | 3.6 % |
| Flute | 1.4 % | 4.4 % |

The audio quality gate measures 1.7 % of a core with the default settings
and 2.0 % for the heaviest preset (Noir Bar Upright) on othala, about 3.4 %
and 4.0 % of an X240 core (budget 20 % and 35 %). A frame of the screen
takes about 0.2 ms.

## Tests (`cargo test -p nirukeys --release`)

Silence without notes; every instrument plays at its pitch; notes end after
release; any block size renders the same samples; extremes stay finite at
44.1 to 192 kHz; piano inharmonicity (grand and upright), stretch, velocity
brightness and level, felt and soft pedal, two-stage decay, sustain, half
pedal and sostenuto, sympathetic strings with the pedal; EP bark with
velocity; drawbars, percussion single trigger, key click; rotary speed-up
times and stereo movement; tape limit, tape voice spectra, age and wow;
tremolo and autopan; stealing and switching without clicks; all notes off;
presets complete, level matched, peaks and distinct; the editor fits and
uses every parameter; help on the screen; cost.
`NIRUKEYS_WAV_DIR=/tmp/x cargo test -p nirukeys --release render_wavs --
--ignored` writes every preset playing a phrase as WAV files to listen to.

## Licences

All sound is synthesized in the plugin's own code (MIT, as the package).
No samples, no tape recordings. A sampled grand (Salamander Grand Piano,
CC-BY 3.0) is not included.
