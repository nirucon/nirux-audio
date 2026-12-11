# NIRUDRONE notes

NIRUDRONE, "GENERATIVE DRONES": a drone instrument for dark ambient,
ritual, pagan ambient, death industrial and old-school goth. Hold one key
or a chord and every note grows a drone that lives on its own: it breathes,
drifts, swells and changes over minutes, never as an obvious loop. CLAP and
VST3 instrument (no LV2), built on the niruaudio kit. Editor 820 x 480
logical pixels.

## Architecture

Since 0.18 the engine lives in the kit (`niruaudio::engines::drone`, feature
`engines`) so NIRUDAMB plays it too; the plugin re-exports it unchanged.

| File | Contents |
| --- | --- |
| `crates/niruaudio/src/engines/drone/params.rs` | The parameter table (30 rows, append only, each with a hover help line) and the choice lists |
| `crates/niruaudio/src/engines/drone/engine.rs` | Notes and voices, the four layers per note, the global wind, walks, tide and events, the filter, the block loop |
| `crates/niruaudio/src/engines/drone/dsp.rs` | Small parts: soft clip, fast sine, hash and random generator, the slow random walk, the SVF, the modal resonator |
| `crates/niruaudio/src/engines/drone/fx.rs` | Tape drive, tape age and wow, width and the drone's own space (copied from NIRUSAMPLE, see below) |
| `src/display.rs` | The life screen: what the audio thread publishes, the still background, the moving picture, hover help |
| `src/lib.rs` | Plugin info, presets, the editor layout, the `Plugin` implementation |
| `src/tests.rs` | Engine tests (see below) and a listening aid that writes the presets as WAV files |

Borrowed code, credited in each file: the soft clip, ceiling, fast sine,
hash and random generator come from NIRUSAMPLE (itself from NIRUSYNTH,
NIRUTAPE, NIRUDELAY and NIRUFX); the SVF is NIRUSYNTH's (Andrew Simper's
form); the tape stage, tape age and the reverb are NIRUSAMPLE's copies of
NIRUTAPE and NIRUVERB. Changes to the effects: the reverb takes its own
send (events are sent harder than they are heard dry, so they sound far
away), its wet level no longer grows with long decays on held notes, its
side is narrowed (the network made the side louder than the middle on low
drones), the tape age's tone follows a sample counter, the drive's gains
are worked out only while the drive moves, and every effect has a full
restart that allocates nothing.

## The sound

Each held note (up to eight, ten slots so stolen notes fade out) has four
layers:

* **Harmonic**: sixteen sine partials. Each has its own slow random walk
  for its level (it breathes), one for its pitch (drift of up to 9 cents
  with Motion) and one for a twin: the lower eight partials each have a
  copy a fraction of a hertz away, which beats slowly against it (left and
  right lean on the two copies, with 30 % shared, so the image is wide but
  holds in mono). The upper eight are single. Spectrum picks the partials:
  Harmonic (1 to 16), Hollow (odd only, clarinet and throat), Organum
  (octaves and fifths, the lower ones doubled a few cents apart), Stretched
  (k^1.045, the shimmer of a long string or bell) and Choir (harmonic, shaped
  by two wandering vowel formants and a singer's formant). Darkness sets the
  slope of the partial levels; Density sets how many partials sound (2 to
  16); the total is normalised so Darkness and Density change colour, not
  loudness.
* **Sub**: a sine one or two octaves down with a touch of second harmonic
  (so it speaks on small speakers), under the lowest held note only, so a
  chord does not turn to mud. When the lowest note changes the sub moves
  over in about a second.
* **Air**: two band-passed noises per note centred on wandering harmonics
  of the note (Tuned pulls them onto whole harmonics and narrows them into
  whistles), plus one global wind across all notes: band-passed noise whose
  centre wanders, with gusts, and a low rumble that grows with Darkness.
  Tuned crossfades between the two. Noise is normalised by bandwidth so
  narrow and wide air have the same power.
* **Metal**: six modal resonators per note (Bowl: singing bowl partials;
  Bell: hum, prime, tierce, quint, nominal, superquint; Plate; Rust: six
  ratios drawn from the Seed), tuned an octave above the note, bowed by
  noise whose pressure wanders. Which modes sing wanders too; Density sets
  how many (2 to 6). Each mode has its own place in the stereo field.

Then, for all notes together: a low-pass SVF (Cutoff, Resonance), tape
drive, tape age (dull top, hiss, crackle, wow), Width (mid and side), the
space (Space, Size, Decay) and the output level, with a soft ceiling at
-0.2 dBFS.

### Life

* **Walks**: every moving value is a slow random walk: smooth glides
  between random points, each glide 0.4 to 1.6 times a mean period, so
  nothing lines up or repeats. Evolution sets both how far they go (8 % to
  100 % of their range) and how fast (partials breathe over 26 s at 0 and
  3 s at 100; the global walks over 120 s and 20 s).
* **Global walks** (over minutes): brightness (the filter, up to 0.8
  octave either way, and the partial slope), the balance of the four layers
  (up to 6 dB each), the wind's centre and gusts, the vowel formants.
* **Tide**: a slow sine that brightens and darkens the drone and lifts its
  level a little; its depth is Motion. Free, each cycle has a new length
  (90 s at Evolution 0, 20 s at 100, times 0.7 to 1.3). Synced (1 to 16
  bars), it follows the song position while the host plays, so it lines up
  with the bars; when the host gives no position it runs at the tempo.
* **Events** (optional, Events level above Off): at random times (an
  exponential spread around Spacing, never closer than 0.3 times it), only
  while notes are held: a distant **hit** (a low thump falling from 2.2
  times to the lowest note folded into 35 to 70 Hz, with a short noise
  burst, sent mostly into the space), a **chime** (one to three metal modes
  of a held note struck) or a **swell** (a slow rise over 3 to 8 s and fall
  over 5 to 12 s that brightens the partials, opens the filter, lifts the
  air and bows the metal harder). Type picks Mixed (40 % hits, 35 % chimes,
  25 % swells) or one kind.
* **Mod wheel** (CC 1) adds a swell by hand; **pitch bend** is plus or
  minus two semitones; the **sustain pedal** holds like Hold.

### Seed, and repeatable playing

Everything random follows the Seed (1 to 256): the global walks, the tide's
start and lengths, the events, the rusted metal, and each note's own walks
(from the seed, its key and how many notes came before it since the drone
started). The engine works in control steps of 32 samples counted from the
start of the drone, never from block borders, and every layer has its own
noise source, so any block size renders bit for bit the same samples.

A note out of silence (nothing sounding and the longest possible tail of
what last sounded over) restarts the life from the top, effects included,
exactly as a new instance would. So an idle plugin waiting for the host to
press play, or a bounce that starts at another time, gives the same drone
for the same notes. Tests check both. What does change the life: another
seed, other notes or their order, and starting a new note while the last
drone still rings (then the life simply continues).

## Parameters

| Group | Parameter | Range | What it does |
| --- | --- | --- | --- |
| Drone | Evolution | 0 to 100 % | How much and how fast everything wanders |
| | Darkness | 0 to 100 % | Partial slope, filter offset, air colour, metal tilt, rumble, reverb tone |
| | Density | 0 to 100 % | Partials (2 to 16), metal modes (2 to 6), how high the air wanders |
| | Motion | 0 to 100 % | Drift, beating, tide depth |
| | Width | 0 to 150 % | Side level before the space |
| | Seed | 1 to 256 | Same seed, same life |
| | Tide | Free, 1, 2, 4, 8, 16 bars | The tide's period |
| Envelope | Attack | 10 ms to 30 s | S-curve fade in |
| | Release | 50 ms to 60 s | Exponential fade out (time to -60 dB) |
| | Octave | -2 to +1 | Transposes the played notes |
| | Hold | Off, On | Latch: notes sound on; a new chord (after all keys are up) replaces them; turning Hold off releases notes no key holds |
| Layers | Harmonic, Sub, Air, Metal, Events | 0 to 100 % | Layer levels (a 1.5 power curve) |
| | Spectrum | Harmonic, Hollow, Organum, Stretched, Choir | The partials |
| | Sub Oct | -1, -2 | Sub octave |
| | Tuned | 0 to 100 % | Free wind or air tuned to the notes |
| | Kind | Bowl, Bell, Plate, Rust | Metal mode ratios and ring time (6, 7, 3, 2.2 s) |
| | Type | Mixed, Hits, Chimes, Swells | Which events happen |
| | Spacing | 2 to 120 s | Average time between events |
| Tone | Cutoff, Reso | 80 Hz to 18 kHz, 0 to 100 % | Low-pass on the drone (before drive) |
| | Drive, Age | 0 to 100 % | Tape saturation; tape wear and wow |
| Space | Space, Size, Decay | 0 to 100 %, 0 to 100 %, 1 to 30 s | The drone's own reverb |
| Output | Level | -24 to +12 dB | Output |

## Display

One screen, three parts. **Partials**: every sounding partial of every
held note as a bar at its frequency (log scale, 25 Hz to 12 kHz) and level
(54 dB range, scaled to the loudest), the sub as a wider bar, the metal
modes as diamonds at their ring level; the held notes are named top right.
**Layers**: a meter per layer (Harm, Sub, Air, Metal, Event). **Life**:
the last minute, one point a second: brightness (the amplitude-weighted
mean partial) as a bright line, level as a faint line, events as marks; the
latest event is named top right for six seconds and a running swell shows
as a bar. The frame, grid and labels are the still background (drawn once
per theme and size); a moving frame takes 0.3 ms (snap tool, 1x). The
screen is redrawn only when what it shows changes: never while idle.
Hover help covers every part of the screen and every control.

## Presets

Twenty, grouped by use, level-matched to -14.0 dBFS RMS (a three-note
chord F2 C3 F3 held, the last 12 of 40 seconds) and tested to differ in
spectral centre, low-end share, width, noisiness and how fast they move.

| Category | Presets |
| --- | --- |
| Start | Init |
| Dark Ambient | Sunless Deep, The Long Dark |
| Void | Void Hymn, Event Horizon, Dead Star |
| Cathedral | Cathedral of Ash, Nave of Bells, Crypt Organum |
| Ritual | Blood Offering, Bone Circle (latched) |
| Pagan | Runestone, Birch and Frost, Mead Hall Ghosts |
| Arctic | Polar Night, Glacier Voice |
| Industrial | Iron Lung, Furnace Hymn, Rust Choir |
| Goth | Veil of Mourning (tide on four bars) |

To listen outside a host:
`NIRUDRONE_WAV_DIR=/some/dir cargo test -p nirudrone --release render_wavs -- --ignored`
writes each preset (the chord held 50 s, then 10 s of tail) as a WAV file.

## Cost

Measured as thread CPU time (best of five runs, the test alone on its
core) at 48 kHz: a three-note chord with every layer, events, drive, age
and the space on takes 3.3 to 3.9 % of one core on the development machine
(an 8-thread desktop shared with other builds); about 1.4 % of that is the
partials, 0.8 % the space. Silent partial groups and silent air are
skipped. A moving frame of the screen takes about 0.3 ms. Nothing in
`process` allocates, locks or does I/O; `reset` allocates nothing either.
The plugin reports its tail (release, space, tape, metal ring plus 3 s)
and returns exact silence without notes.

## Tests

`cargo test -p nirudrone --release` checks: silence without notes; a
note rises, holds and fades to below -100 dB; pitch follows key, Octave and
bend; any block size gives the same samples; the same seed repeats (also
after `reset`), another seed differs; a preroll (an idle plugin, an old
drone long gone) does not change the drone; the drone keeps changing over
three minutes and no lag from 6 to 80 s brings it back (no loop);
Evolution scales the change; Darkness and Cutoff darken; Density adds
partials; each layer sounds like itself (sub below the note, wind noisy,
tuned air much less so, metal above the note); the sub sits under the
lowest note only; events come at about the Spacing and not at all when
off; hits are low; Hold and the sustain pedal latch and let go; stealing
and chokes add no step larger than the signal's own; extremes stay finite
and below full scale at 44.1 to 192 kHz; the tide follows the song
position; presets are complete, grouped, level-matched and distinct; the
editor fits, uses every parameter without overlaps, and every help line is
under 40 characters; the screen has help where it draws and moves only
while the drone lives; the tail covers release and space; the cost.

## Limits

* Notes are tuned in equal temperament; there is no microtuning or
  per-note pitch expression (MPE).
* The tide assumes 4/4 when synced to the song position.
* Mod wheel and bend are global (no matrix): the wheel only adds a swell.
* Starting a note while the previous drone still rings continues its life
  rather than restarting it, so a take that starts inside an old tail can
  differ from a bounce that starts in silence.
