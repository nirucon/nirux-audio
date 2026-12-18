# NIRUSOUNDSCAPES notes

NIRUSOUNDSCAPES, "DARK CHOIRS AND STRINGS": an ensemble instrument for
dark ambient, death industrial, doom, pagan and shamanic ambient and
old-school goth. A choir, a string section, low brass, a texture layer and
its own hall, all synthesized (no samples). CLAP and VST3 instrument (no
LV2), built on the niruaudio kit. Editor 980 x 560 logical pixels.

It complements its neighbours: NIRUSYNTH is a synthesizer with choir and
cello wavetables (one timbre per voice), NIRUDRONE is a generative drone
of partials. NIRUSOUNDSCAPES plays *people*: every singer and every player
is a voice of its own, with its own detune, vibrato, timing and seat, and
the sections have vowels and wooden bodies.

## Architecture

Since 0.18 the engine lives in the kit (`niruaudio::engines::ensemble`,
feature `engines`) so NIRUDAMB plays it too; the plugin re-exports it
unchanged.

| File | Contents |
| --- | --- |
| `crates/niruaudio/src/engines/ensemble/params.rs` | The parameter table (45 rows, append only, each with a hover help line) and the choice lists |
| `crates/niruaudio/src/engines/ensemble/engine.rs` | Notes and slots, the ensembles (`Unison`), brass, texture, the banks per section, control and audio |
| `crates/niruaudio/src/engines/ensemble/dsp.rs` | Curves, random sources, walks, the SVF, PolyBLEP, the resonator bank (`Bank`) |
| `crates/niruaudio/src/engines/ensemble/tables.rs` | Sung vowel formants (bass, tenor, alto, soprano), string bodies, seating, cluster and spread patterns |
| `crates/niruaudio/src/engines/ensemble/fx.rs` | Tape drive, tape age and wow, width and the hall (copied from NIRUDRONE, see below) |
| `src/display.rs` | The section screen: what the audio thread publishes, the still background, the moving picture, hover help |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/tests.rs` | Tests (see below), a cost breakdown and a listening aid that writes the presets as WAV files |

Borrowed code, credited in each file: `soft`, `ceiling`, `fract`, `sin01`,
`hash32`, `Rng` and `Walk` from NIRUDRONE (itself from NIRUSAMPLE,
NIRUSYNTH, NIRUTAPE, NIRUDELAY and NIRUFX); the SVF is NIRUSYNTH's
(Andrew Simper's form); `fx.rs` is NIRUDRONE's effects (NIRUTAPE's warm
curve and tape wear, NIRUVERB's Hadamard network) without the separate
"far" send and with a little more side in the hall. The vowel formants
are the classic sung-vowel tables published with Csound's FOF examples
(bass EE's second formant raised from -30 to -18 dB, which parallel
synthesis needs to show it).

## How it works

### Voices and banks

A played note owns a *slot*: up to eight singers, up to eight string
players and three brass voices. A singer or player is a band-limited
sawtooth (PolyBLEP) with a one-pole low-pass of its own whose corner
follows the dynamics: soft is dark, loud is bright (for the voice, a
sawtooth through a low corner is the soft glottal source; a high corner is
the pressed, bright one). The voices carry no filters beyond that.

Each section has eight **banks**: four parts (bass, tenor, alto, soprano;
or violins, seconds, violas, cellos and basses), each part on two sides of
its seat. A bank is a parallel resonator: five vowel formants (plus the
overtone peak) for the choir, six body modes (air mode, main wood modes,
bridge hill) for the strings, a three-band bell for the brass, every other
band inverted so neighbours add between their centres (as in Klatt's
parallel formant synthesizer). The banks are linear, so every note of a
section shares them: a full choir costs eight formant filters, not one per
singer. A voice is routed at its note's start to the part that sings or
plays its pitch best (a Gaussian weight around each part's key, the
voices of one note spread over the nearest parts by a golden-ratio
sequence) and alternates sides, so one note already sits in several
places. The two sides of a part differ a little (tract length 1.2 %, body
2.5 %), as two singers or two instruments do.

### Ensemble

Per voice, set when its note starts: a static detune (a shuffled spread
pattern times Spread: up to 22 cents for the choir, 16 for strings), a
vibrato rate (0.82 to 1.18 times Vibrato Rate), depth (0.55 to 1.45 times
Vibrato) and onset (the vibrato fades in 0.15 to 0.75 s after the voice
starts), an entry delay (up to 150 ms times Scatter; 25 ms for marcato and
spiccato), an attack length (0.7 to 1.3 times Attack, by Scatter), an
onset scoop (the voice starts flat, up to 52 cents for the choir, and
rises in about 90 ms), a slow pitch drift (a random walk of up to 8.5
cents) and a random start phase. String voices also get a rosin jitter
(fast random pitch noise with Bow), and a tremolo rate of their own
(11 to 16 strokes a second).

Cluster fans the voices out to quarter tones and semitones (up to two
semitones) around the note. Divisi (Section) moves every other string
voice an octave down, an octave up or a fifth up, or splits them into
octaves both ways (Full).

The ensemble size is per note, but a section has at most 48 voices: with
more than six held notes each note gets fewer (divisi, as in a real
section). Voices that leave or join fade over 40 ms.

### Choir

* **Voices**: Male (basses and tenors), Female (altos and sopranos), Mixed
  (SATB, seated soprano to bass from left to right), Monks (low voices
  close together, a strong singer's formant near 2.5 to 3 kHz, little
  vibrato) and Ghost (high voices far apart, wide formants, much breath,
  darker source).
* **Vowel** morphs OO, OH, AH, EH, EE (formant frequency, bandwidth and
  level interpolated). Motion lets each bank wander up to 0.45 vowel steps
  and its tract length up to 3 %. The vowel glides (60 ms), so automating
  it never steps.
* **Breath**: aspiration noise, partly steady and partly pulsed with each
  voice's own glottal cycle, through the formants (so it whispers the
  vowel). Breath also widens the formants.
* **Throat**: the kargyraa undertone. Each voice's source is amplitude
  modulated by a sine at half its pitch (the false vocal folds closing on
  every other cycle), which adds a subharmonic series an octave below
  with the same vowel. Throat also lengthens the tract a little.
* **Overtone**: a narrow peak (12 Hz wide, +20 dB) on one harmonic (6, 8,
  9, 10 or 12) of the lowest held note, kept between 0.7 and 2.6 kHz,
  moving to another harmonic every few seconds (faster with Motion); the
  other formants are pulled down. This is the whistle of Tuvan and
  Mongolian overtone singing.
* Octave: -2 to +1.

### Strings

* **Bowing**: Sustain; Marcato (a fast attack and an accent that settles,
  brighter at the start); Tremolo (each player bows 11 to 16 strokes a
  second on its own, so the section shimmers); Spiccato (a bounce of about
  a third of a second, whatever the key length, for ostinati).
* **Bow**: bow hair and rosin: noise bursts at each slip of the bow (the
  fourth power of the phase) plus a steady hiss, through the bodies, and
  the rosin pitch jitter.
* **Ponticello**: playing near the bridge: a high-pass branch at 1.7 kHz
  replaces most of the body, and the voices' own low-pass opens up to four
  times; glassy and thin.
* **Tone**: the section's darkness (the low-pass before the bodies and the
  brightness of each player).
* Octave -2 to +1; the double basses' body (62, 105 and 145 Hz modes)
  takes the lowest notes.

### Brass

Three saws per note (detune with Spread) through a low-pass that opens
with the swell: the cutoff is 1 to 15 times the pitch, following the
envelope to the power 1.5, the dynamics, Brassy and the velocity (a horn
gets brassier as it gets louder), then a soft clip and a horn bell (300,
950 and 2300 Hz). A lip scoop of 35 cents at each start. The brass
attack is 1.3 times Attack.

### Texture

One global layer that follows the loudest sounding note (it swells and
fades with the chord): **Wind** (four band-passes wandering 0.25 to 2 kHz,
with gusts), **Rumble** (low noise, 45 to 140 Hz, slow swells), **Cavern**
(breath through a pipe tuned an octave below the lowest note, a comb with
feedback) and **Embers** (crackle and the roar of a fire). Tone moves it
darker or brighter; Motion sets how fast it wanders.

### After the sections

Darkness (a 12 dB low-pass from 20 kHz down to 2 kHz), tape drive (2x
oversampled), tape age (dull top, hiss, crackle, wow), width, the hall
(Space, Size, Decay, Tone) and the output, with a soft ceiling at
-0.2 dBFS.

## Playing

* **Mode**: Poly (up to 8 held notes; 12 slots so stolen notes fade over
  30 ms) or Legato (one line: overlapping keys glide over Glide with no
  new attack; letting go of the top key returns to the one still held).
* **Chord**: one key plays Fifth, Octave, Minor, Major, Sus4, Minor 7,
  Tritone or Cluster (the chord memory; in Legato the whole chord glides).
* **Hold**: latch; a new chord (after all keys are up) replaces the held
  one; turning Hold off releases what no key holds. The sustain pedal
  (CC 64) does the same.
* **Dynamics and the mod wheel**: Dynamics sets the level (18 dB range)
  and brightness of every section. Once the host sends the mod wheel
  (CC 1), it takes over Dynamics by the Wheel amount (100 %: the wheel
  is the dynamics, as in orchestral libraries). The display shows the
  dynamics as a bar above the section meters. CC 11 (expression) is a
  plain volume.
* **Velocity** sets the level (up to 20 dB) and the accent: brighter
  starts, the marcato bite, the brass blare.
* Pitch bend is plus or minus two semitones.

## Parameters

| Group | Parameter | Range | What it does |
| --- | --- | --- | --- |
| Choir | Level, Voices, Vowel | 0 to 100 %, 5 types, OO to EE | The choir |
| | Breath, Throat, Overtone | 0 to 100 % | Air, kargyraa undertone, whistle |
| | Octave | -2 to +1 | The choir's octave |
| Strings | Level, Bowing, Section | 0 to 100 %, 4 bowings, 5 divisi | The section |
| | Bow, Ponticello, Tone | 0 to 100 % | Hair and rosin, bridge, darkness |
| | Octave | -2 to +1 | The strings' octave |
| Brass | Level, Brassy, Octave | 0 to 100 %, -2 to +1 | Low horn swells |
| Texture | Level, Kind, Tone | Wind, Rumble, Cavern, Embers | The layer under it |
| Ensemble | Size | 1 to 8 | Singers and players per note |
| | Spread, Scatter, Vibrato | 0 to 100 % | Detune; timing and drift; vibrato depth |
| | Vib Rate | 3 to 8 Hz | Mean vibrato speed |
| | Cluster, Motion | 0 to 100 % | Semitone clusters; slow life |
| | Width | 0 to 150 % | How far apart the seats are |
| Play | Mode, Glide, Chord, Hold | | See Playing |
| | Attack, Release | 5 ms to 20 s, 20 ms to 30 s | S-curve rise; exponential fall (time to -60 dB) |
| | Velocity, Dynamics, Wheel | 0 to 100 % | See Playing |
| Hall | Space, Size, Decay, Tone | 0 to 100 %, 1 to 30 s | The instrument's hall |
| Output | Drive, Dark, Age, Level | 0 to 100 %, -24 to +12 dB | Tape, low-pass, wear, output |

## Display

One screen, cached: frames, grids, the vowel stations, the frequency
grid and the meter wells are the background, drawn once per theme and
size. A moving frame draws the vowel markers (one per bank, the first
part's bigger), the formant curve of the first part (72 points), a dot per
singer and a bar per string player at its seat (left to right) and its
pitch away from the note (60 cents either way), the sounding notes, the
choir type and bowing, a meter per section (choir, strings, brass,
texture, hall) and the dynamics. Every spot has hover help.
`display_look` hashes the quantised picture, so an idle instrument draws
nothing. A moving frame with six notes and full ensembles takes about
0.4 to 0.7 ms.

## Presets

53, level-matched by measurement to -14.5 dBFS RMS (gated, within 10 dB
of the loudest 100 ms, so a spiccato bounce is measured while it sounds)
on a four-note chord (A2 E3 A3 C4), and checked to differ from each
other in at least one of: spectral centre, low end, width, flatness,
attack time, level motion and tail.

* **Start**: Init
* **Choirs**: Monastery, Funeral Choir, Black Mass, Ghost Choir, Throat
  Chant, Vespers in Ash, Sunken Abbey, Ossuary Hymn, Cold Cloister, Basso
  Profundo
* **Strings**: Dread Cellos, Requiem Strings, Sul Ponticello Fear, War
  Strings Ostinato, Bone Spiccato, Tremolo Storm, Basses of the Pit,
  Cluster Lament, Ashen Adagio
* **Orch Industrial**: Slaughter Hymn, Iron Requiem, Martial Choir and
  Strings, Foundry Chorale, Bunker Liturgy, Rust Cathedral, Steel
  Procession
* **Dark Ambient**: Void Cathedral, Abyssal Hymn, Lightless Sea, Catacomb
  Air, Distant Rite, Black Horizon, Ash Nebula
* **Pagan**: Throat Spirit, Frost Choir, Northern Rite, Ancestor Fire,
  Birch Grove Chant, Horn of the Fells, Raven Circle
* **Goth**: Tape Choir 1983 (a few voices on worn tape, like the old
  tape-replay choirs), Cathedral Pad, Velvet Crypt Strings, Moonlit
  Chapel, Widow's Veil, Cold Wave Strings
* **Horror**: Under the Floor, Whispering Walls, Sanatorium, Breathing
  Dark, Red Room Strings, Hymn for the Hanged

## Cost

Thread CPU time, best of five 4 s runs, release build, 48 kHz, four held
notes, measured while other builds ran on the machine:

| Patch | % of one core |
| --- | --- |
| Full choir and full strings, 8 voices each per note, hall | 3.5 to 4.1 |
| Everything (plus brass, texture, throat, overtone, ponticello, tape) | 5.2 to 5.9 |
| Default patch with Ensemble 3 | 2.4 to 3.1 |
| Idle (no notes) | silence out, so the host may put it to sleep |

The budget, and the trade-offs that keep it:

* **Shared banks instead of filters per voice.** Formants and bodies are
  linear, so one bank per part and side serves every note: 16 banks of
  five or six band-passes per sample, whatever the number of voices. The
  price: two voices of a part on the same side share a vocal tract or a
  body. The sides, the slow formant walks and each voice's own source
  brightness hide it.
* **Control rate.** Pitch, vibrato, envelopes, tremolo and brightness of
  every voice are computed every 64 samples (1.3 ms at 48 kHz) and ramped
  linearly in between. The vowel formants move every fourth step; the
  string and brass bodies are computed once and only their tone when it
  changes.
* **Voice limits.** At most 8 held notes (12 slots with the fading ones),
  8 voices per note and section and 48 per section (more notes divide the
  section). Worst case, twelve sounding notes with everything on, about
  twice the four-note figure.
* Noise is generated only for a section that breathes or bows; silent
  banks, layers and the hall are skipped.

## Tests

`cargo test -p nirusoundscapes --release`: silence without notes; a note
rises, holds and fades to silence; pitch in every section (autocorrelation,
within 8 cents, ensemble 1 and 8); octaves and bend; a chord sounds its
notes and the chord memory plays three; vowels measured (AH has its first
formant region 25 dB above OO's and EE's, EE's second formant region
above OO's, AH's strongest region between 450 and 1250 Hz); the ensemble
decorrelated (L/R correlation 0.74 with eight voices against 1.0 with one
or at zero width, and the level beats); voices enter at their own times
(8 of 8 at once without Scatter, 3 of 8 after 30 ms at full Scatter);
throat adds an undertone (from -79 to -8 dB under the fundamental);
overtone makes one harmonic stand 19 dB above its neighbours; ponticello
and the mod wheel brighten (wheel range 21 dB); spiccato, tremolo and
marcato measured; no stuck notes in Poly, Legato, chords and Hold with
random playing; legato glides without a new attack; hold and the pedal;
stealing beyond eight notes without clicks; stability at 44.1, 48, 88.2,
96 and 192 kHz with every control at its extreme and every texture; block
sizes do not change the sound; presets complete, grouped, level-matched
and distinct; the editor fits, uses every parameter once, no overlaps,
help under 40 characters; the screen has help everywhere, moves only while
it sounds and a frame stays under 1 ms; the tail covers release and hall;
the cost.

`NIRUSOUNDSCAPES_WAV_DIR=/some/dir cargo test -p nirusoundscapes --release
render_wavs -- --ignored` writes every preset as a WAV file;
`cost_breakdown -- --ignored` prints the cost per section.

## Limits

* Synthesized, not sampled: there are no consonants or words, and the
  strings have no real bow-string physics (a sawtooth with a body and bow
  noise). It aims at a section heard in a hall, not at a solo violin.
* Female and ghost voices sing whatever key is played; for a natural
  register play them higher or set the choir octave.
* The overtone whistle follows the lowest held note.
* The 15-letter name is wider than the kit's header leaves room for at
  980 pixels: the logo's last letter runs under the preset display.

## Hardware controllers (0.30)

CC 70 to 77 on any channel move K1 to K8 (`niruaudio::hw`) with soft
takeover; the K tag sits on each of these controls in the editor, lit
while the knob moves it, with an arrow while the knob has to catch up. The
moves are parameter changes the host records.

K1 to K8: Choir, Strings, Brass, Texture, Motion, Space, Darkness, Output.
