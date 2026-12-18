# NIRUDRONE notes

NIRUDRONE, "GENERATIVE DRONES": a drone instrument for dark ambient,
ritual, pagan ambient, death industrial and old-school goth. Hold one key
or a chord and every note grows a drone that lives on its own: it breathes,
drifts, swells and changes over minutes, never as an obvious loop. CLAP and
VST3 instrument (no LV2) and the standalone app `nirudrone`, built on the
niruaudio kit. Editor 900 x 600 logical pixels. 2.0 adds the five macros,
the Arc, five new sources, the key, freeze and the app, without changing
what 1.x settings sound like.

## Architecture

Since 0.18 the engine lives in the kit (`niruaudio::engines::drone`, feature
`engines`) so NIRUDAMB plays it too; the plugin re-exports it unchanged.

| File | Contents |
| --- | --- |
| `crates/niruaudio/src/engines/drone/params.rs` | The parameter table (53 rows, append only, each with a hover help line) and the choice lists |
| `crates/niruaudio/src/engines/drone/arc.rs` | The Arc's forms: breakpoint lanes, silences and named moments; the lane values at a time |
| `crates/niruaudio/src/engines/drone/scale.rs` | Scales as masks, the guess from held notes, snapping and the step below |
| `crates/niruaudio/src/engines/drone/sources.rs` | The 2.0 sources: grains, choir, abyss, strings, weather, scale chimes |
| `crates/niruaudio/src/engines/drone/engine.rs` | Notes and voices, the four layers per note, the global wind, walks, tide and events, the filter, the block loop |
| `crates/niruaudio/src/engines/drone/dsp.rs` | Small parts: soft clip, fast sine, hash and random generator, the slow random walk, the SVF, the modal resonator |
| `crates/niruaudio/src/engines/drone/fx.rs` | Tape drive, tape age and wow, width and the drone's own space (copied from NIRUSAMPLE, see below) |
| `src/display.rs` | The life screen: what the audio thread publishes, the still background, the moving picture, hover help |
| `src/lib.rs` | Plugin info, presets, the `Plugin` and `AppPlugin` implementations, the editor's notes and PLAY |
| `src/layout.rs` | The editor layout: pages MAIN, SOUND, SHAPE (and SETUP in the app) |
| `src/ui.rs` | The key display, the macros' lines, the Arc's timeline, the keyboard row, the app's bar and SETUP |
| `src/bin/nirudrone.rs` | The standalone app (`niruapp`) |
| `examples/presets.txt`, `examples/presets.rs` | The preset definitions and the levelling tool |
| `examples/compat.rs` | Hashes of 1.x settings rendered, to compare with the 1.x code |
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
* **Mod wheel** (CC 1) adds Darkness (in 1.x it added a swell);
  **aftertouch** adds Motion; **pitch bend** is plus or minus two
  semitones; the **sustain pedal** holds like Hold and freezes the drift.

### 2.0: macros, the Arc, the new sources

Everything 2.0 adds is folded into the 1.x values in one place,
`Engine::resolve`, at each control step; with the new parameters at their
defaults (and no wheel, aftertouch or Arc) it returns the values bit for
bit, and every new code path is skipped. `examples/compat.rs` renders 48
random 1.x settings (notes, bends, chokes, odd block sizes, transport)
and every 1.x preset through the 2.0 engine and the 1.x engine: the
hashes match.

* **Macros**: Darkness and Motion are the 1.x parameters. Texture adds
  tape drive, air and grains. Distance at 50 % is neutral; above it adds
  space, size and decay, darkens and lowers the dry and far levels;
  below it dries and brightens. Decay (key `wear`) adds tape age, slow
  sags of the level (a random walk) and short tape gaps.
* **The Arc**: each form is eighteen lanes of breakpoints over the piece
  (brightness, level, motion, event rate, each layer's gain, the fifth,
  the sub's step down, freeze, space, the generated voice's step), joined
  with smoothsteps, inner points nudged a little by the Seed; plus
  silences and held breaths, and named moments for the timeline. Its
  position is the host's song position while it plays (rounded to the
  sample), else the time since the drone started (the app's PLAY restarts
  it). After the end it holds the end. The fifth is a generated voice on
  the scale above the lowest note, which glides between steps.
* **Key**: Follow takes the lowest held note as the root and picks the
  scale whose mask holds the most held notes; set, it is fixed. Scale
  chimes (events and the Arc's) ring on the scale when the Arc is on or
  the key is set; else events are the 1.x chimes.
* **Sources**: grains are band-passed noise bursts on harmonics of the
  held notes (lower when dark); the choir is three polyBLEP saws per note
  through three formant filters, eroding and sagging; the abyss is a sine
  under the lowest note folded into 27 to 55 Hz with drift; the strings
  (the four lowest notes) are delay loops with a damping filter, a DC
  blocker, a soft clip and a breathy bow, their feedback walking just
  under and over one; the weather is rain bursts, two howling resonant
  noises and thunder sent far. Each has its own noise source, so any
  block size gives the same samples. The string loops are allocated in
  `new`, never in `process` or `reset`.
* **Freeze** (the switch, the sustain pedal or the Arc) stops every walk,
  the tide and the events where they are, over 0.4 s.
* **Controllers**: the mod wheel adds Darkness, aftertouch (channel or
  poly) adds Motion, the sustain pedal holds and freezes.
* The output stage (effects, width, levels) takes its settings at the
  control steps, so time-varying settings move at the same samples
  whatever the block size.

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
| Macros (2.0) | Texture, Distance, Decay | 0 to 100 % | Grit and grain; near to far (50 neutral); wear |
| Arc (2.0) | Arc | Off, Descent, Ritual Rising, Storm and Void, Ebb, Long Night | The form |
| | Length | 3 to 30 min | The piece's length |
| | In Bars | Minutes, 16 to 256 bars | Length in bars at the host's tempo instead |
| Key (2.0) | Key, Scale | Follow or C to B; Follow, Minor, Phrygian, Locrian, Harmonic Minor, Double Harmonic, Drone | What the drone adds itself |
| Layers (2.0) | Grain, Choir, Abyss, Strings, Weather | 0 to 100 % | The new sources (1.5 power curve) |
| | Harmonic On ... Weather On | Off, On | Each layer on or off |
| | Freeze | Off, On | Stop all movement where it is |
| Controller (0.30) | Arc Depth | 0 to 100 % | How strongly the Arc shapes the piece: the Arc's lanes are pulled toward neutral (100 = the full Arc, K6) |
| | Bend Glide | Off, up to 20 s | Pitch bend as a slow glide (the time constant is a quarter of it) down to a fifth below; the bend also darkens (+25 Darkness) and lowers the cutoff (1.5 octaves) at full bend. Off: the 1.x quick bend of two semitones |
| | Pad Channel | Off, 1 to 16 (10) | Notes 44 to 51 there play Arc events; kept across presets |

### Hardware controllers (0.30)

K1 to K8 (CC 70 to 77, any channel, `niruaudio::hw`): Darkness, Texture,
Motion, Distance, Decay, Arc depth, Space, Output. Soft takeover, tags on
the knobs; the mod wheel stays Darkness and the pedal hold and freeze.

**Pads (bank B).** Notes 44 to 51 on the Pad Channel are not notes but
events by hand, each an envelope (attack, hold, release in seconds) that
bends the Arc's lanes the same way the Arc does, on top of it, and works
without an Arc too (on the neutral lanes):

| Note | Event | Shape | What it does |
| --- | --- | --- | --- |
| 44 | Break | 0.4 / 4 / 0.6 | The breath drops out (a gap) |
| 45 | Silence | 0.8 / 3 / 1.2 | The voices fall silent |
| 46 | Sub drop | 2 / 20 / 3 | The sub drops a step on the scale |
| 47 | Fifth | 3 / 20 / 4 | A fifth glides in |
| 48 | Freeze | 0.3 / held / 0.8 | Freezes while the pad is held |
| 49 | Swell | 3 / 2 / 5 | Brighter and up to 3 dB louder |
| 50 | Sink | 4 / 6 / 6 | Darker and down to 2 dB lower |
| 51 | Storm | 1 / 8 / 4 | More motion, events and weather |

Velocity sets the depth (half to full). A retrigger does not jump. On
any other channel these notes are notes (so a keyboard's own range is
untouched); with the Pad Channel Off every note is a note.

**Compatibility.** Bend Glide and Pad Channel have a legacy value (Off)
for project and preset states saved before 0.30: those keep the 1.x
quick bend and no pad channel. A new instance, a 0.30 preset and the
app's session get the defaults (4 s, channel 10). NIRUDAMB's drone
channels keep both off.

## Display

The MAIN page has the life screen, an output VU, the five macros with a
line each and the Arc (the form, a timeline with the named moments, its
length, bars and seed). The key display (on every page) shows the key
and FOLLOW, SET or PART SET; click, right-click or scroll the root and the
scale, click FOLLOW to keep what it found or to follow again. The keyboard
row (every page) plays notes with the mouse (lower on a key is softer) and
lights the sounding keys; beside it Hold and Freeze, and in the plugin the
controller map, in the app PLAY, RECORD and the MIDI input.

The life screen: **Partials**: every sounding partial of every held note
as a bar at its frequency (log scale, 25 Hz to 12 kHz) and level (54 dB
range, scaled to the loudest), the sub as a wider bar, the metal modes as
diamonds at their ring level; the held notes are named top right.
**Layers**: a meter per layer (the ten layers). **Life**: the last minute,
one point a second: brightness as a bright line, level as a faint line,
events as marks; the latest event is named top right for six seconds, a
running swell shows as a bar and FROZEN shows while frozen. The frame,
grid and labels are the still background; a moving frame takes 0.6 to
1.0 ms (snap tool, 1x). Hover help covers every part.

## Presets

57 in twelve worlds. The twenty 1.x presets are kept word for word (their
sound must not change); the 37 new ones are made by
`cargo run --release -p nirudrone --example presets` from
`examples/presets.txt`, which sets each one's Output so it sits at the
1.x presets' median loudness, -12.3 LUFS (BS.1770 integrated, as
NIRUPULSE's kits: F2 C3 F3 held 45 s, the last 30 s, the Arc off). The
tests check they are within a few LU of each other and differ in spectral
centre, low-end share, width, noisiness and how fast they move.

| World | Presets |
| --- | --- |
| Start | Init, First Light Below (a 6 min Descent) |
| Dark Ambient | Sunless Deep, The Long Dark, Ashes on Black Water, Below the Lamps, Slow Burial (12 min Descent) |
| Void | Void Hymn, Event Horizon, Dead Star, Hollow Orbit, Null Choir, The Last Signal (20 min Long Night) |
| Cathedral | Cathedral of Ash, Nave of Bells, Crypt Organum, Requiem Vault, Sunken Basilica, Candles Gutter (Ebb) |
| Ritual | Blood Offering, Bone Circle (latched), Ashen Procession (Ritual Rising, the app's first), Smoke Over Altars, Night Rite (128 bars) |
| Pagan | Runestone, Birch and Frost, Mead Hall Ghosts, Barrow Wind, Ninth Night, Wolf Moon (Ebb) |
| Arctic | Polar Night, Glacier Voice, Whiteout, Ice Shelf Groan, Aurora Hum |
| Industrial | Iron Lung, Furnace Hymn, Rust Choir, Dead Factory, Cooling Tower, Wire and Grit |
| Goth | Veil of Mourning (tide on four bars), Widow Strings, Black Lace Choir (harmonic minor), Crumbling Manor |
| Abyss | Abyssal Plain, Trench Pressure, Leviathan Sleep, The Drowned Bell (D phrygian) |
| Storm | Eye of the Storm (Storm and Void), Black Rain, Thunder Far Off, Gale Over Graves |
| Ruins | Rotten Reels, Forgotten Tape, Dust of Hymns (Descent), Memory Erosion (30 min Long Night) |

To listen outside a host:
`NIRUDRONE_WAV_DIR=/some/dir cargo test -p nirudrone --release render_wavs -- --ignored`
writes each preset (the chord held 50 s, then 10 s of tail) as a WAV file.

## Cost

Measured as thread CPU time (best of five runs, the test alone on its
core) at 48 kHz: a three-note chord with every 1.x layer, events, drive,
age and the space on takes 3.3 to 3.9 % of one core on the development
machine (an 8-thread desktop shared with other builds); about 1.4 % of
that is the partials, 0.8 % the space. Silent partial groups, silent air
and silent 2.0 sources are skipped (with the new levels at 0 the sources
are not even controlled). The audio gate on othala (0.29.0, alone):
default 3.9 % of a core (x240 about 7.9 %, budget 20 %), heaviest preset
Forgotten Tape 5.1 % (x240 about 10.1 %, budget 35 %); in the full gate
with six plugins at once, default 6.0 % and heaviest Rust Choir 7.6 %.
A moving frame of the screen takes 0.6 to 1.0 ms. Nothing in `process`
allocates, locks or does I/O; `reset` allocates nothing either (the
string loops are allocated in `new`). The plugin reports its tail
(release, space, tape, metal ring plus 3 s, 12 s more with weather) and
returns exact silence without notes.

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
position; 2.0: the new sources sound like themselves, the new parameters
at their defaults change nothing, the Arc shapes a piece (rises, ends in
silence) and repeats, follows the song position and gives the same
samples at any block size, the key follows the held notes or is set,
played notes keep their pitch with a set key, the wheel darkens, freeze
stops the drift, the macros move the sound; presets are complete,
grouped, level-matched and distinct; the
editor fits, uses every parameter without overlaps, and every help line is
under 40 characters; the screen has help where it draws and moves only
while the drone lives; the tail covers release and space; the cost.

## Limits

* Notes are tuned in equal temperament; there is no microtuning or
  per-note pitch expression (MPE).
* The tide assumes 4/4 when synced to the song position.
* Mod wheel and bend are global (no matrix): the wheel adds Darkness,
  aftertouch Motion.
* The Arc scales the layers a preset has: a layer at 0 stays silent even
  where the timeline names it (the factory presets with an Arc have the
  layers their form uses).
* The app's PLAY holds one note (the key's root in the second octave);
  chords come from MIDI or the computer keys.
* Starting a note while the previous drone still rings continues its life
  rather than restarting it, so a take that starts inside an old tail can
  differ from a bounce that starts in silence.
