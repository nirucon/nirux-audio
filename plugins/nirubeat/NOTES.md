# NIRUBEAT notes

NIRUBEAT is the ritual drum machine of NIRUX AUDIO: twelve voices
synthesised from scratch (or played from user samples), a 32-step
sequencer with eight patterns that follows the host's song position, kits
as presets, a master section (drive, glue, tape, a dark room) and seven
extra stereo outputs. CLAP and VST3 only (an instrument that loads files).
Editor: 1120 x 640 logical pixels.

Every sound is synthesised in `src/voices.rs`; nothing is sampled or
copied. The aim is the cold, dark and ritual percussion of dark ambient,
death industrial and early gothic rock.

## Source files

| File | Contents |
| --- | --- |
| `src/lib.rs` | The plugin: notes and sequencer events, voices, routing, master, MIDI map |
| `src/params.rs` | The parameter table (13 global rows, then 11 per voice) |
| `src/voices.rs` | The synthesis engine and all 55 voice types (36 from 0.3.0, 19 add-on types) |
| `src/seq.rs` | Pattern storage in `Shared::data`, the step text format, the clock |
| `src/master.rs` | Drive, glue compressor, tape, the room (adapted from NIRUVERB) |
| `src/samples.rs` | Sample slots, the loader thread and the mailbox (from NIRUNAM) |
| `src/display.rs` | The editor layout and NIRUBEAT's own displays and mouse handling |
| `src/wav.rs`, `src/resample.rs` | Copied unchanged from NIRUNAM |
| `src/kits.rs` | The factory kits as source (test only); the preset files are generated from it |
| `src/tests.rs` | The tests |
| `src/tests_addon.rs` | Tests of the add-on types and kits, and that 0.3.0 sounds as before |
| `src/legacy_fingerprints.txt` | Every 0.3.0 voice type and kit pattern as 50 ms level windows, written before the add-ons |

## The voices

Each hit is an instance built from a few blocks that a voice type switches
on: a body (sine with an exponential pitch sweep, an optional second
partial, saturation), a click (a filtered noise burst for the beater), a
noise layer (filter, attack, decay, gate, a sweeping band, or buzz that
follows the body), a modal bank (up to twelve decaying resonators in
rotation form, struck at the start and driven by a noise exciter that can
swell, with pitch glide and wobble), six band-limited square oscillators
at inharmonic ratios (plain or ring modulated), a clap burst train, and
random events that re-tune and strike the modal bank (chain links, bones,
shaker grains). The add-on types (see below) add a few more blocks. Each
voice has three instances; drums with one skin cut
their previous hit with a short fade, while War Drum, Metal, Chain and
Gong let it ring.

| Voice | Types | How it is made | Snap knob |
| --- | --- | --- | --- |
| Kick | Boom, Punch, Thud | Sine body at 47, 55 or 42 Hz with a pitch sweep from 5, 7.5 or 2.2 times; Punch is saturated, Thud has a felt beater and a second partial | Click |
| War Drum | Taiko, Timpani, Earth | Body at 68, 98 or 40 Hz with a slow skin glide plus membrane modes (Bessel ratios; timpani ratios for Timpani); Earth adds a long sub rumble | Mallet hardness |
| Snare | Natural, Gated, Machine | Two-tone body (185 and 330 Hz) and band-passed snare noise; Gated holds a dense burst open and shuts it (Decay sets the gate); Machine is a cold two-tone machine snare | Snares (noise amount) |
| Clap | Clap, Whip, Crack | Four noise bursts and a tail; a whip crack with a falling swish; a bone or wood crack (four short modes) | Spread |
| Tom Low, Tom High | Analog, Skin, Log | Swept sine at 92 or 150 Hz; sine with membrane modes and a stick; a wooden log drum (three modes at 2.4 times, with a small pitch drop) | Sweep |
| Frame Drum | Bass, Slap, Bendir | Open bass stroke with hand thump; rim slap (high modes and a slap); bass stroke with snare wires that buzz with the skin | Slap |
| Hat Closed, Hat Open | Metal, Machine, Rust | Six square oscillators (205 to 800 Hz) through band and high pass; filtered noise; ring-modulated pairs with noise, lower and dirtier. A closed hat chokes the open hat | Ring |
| Metal | Anvil, Pipe, Sheet | Modal anvil at 780 Hz with beating pairs; a hollow pipe at 360 Hz; a thunder sheet with twelve dense modes, shaken and wobbling | Strike |
| Chain | Chain, Bones, Shaker | Random clinks that strike three re-tuned metal modes; dry wooden clacks; noise grains with a shake envelope | Density |
| Gong | Gong, Bell, Bowl | Tam-tam with twelve modes: the mallet sounds the low ones, a swelling exciter brings the rest, the pitch sinks slightly; a church bell (hum, prime, minor tierce, quint, nominal); a singing bowl with beating pairs and a rubbed swell | Swell |

### Add-on types

Appended after the 0.3.0 types of each voice (index 3 and 4 of its Type
list), so projects and kits made with 0.3.0 keep their types and sound
exactly as before (`existing_kits_and_types_are_unchanged`). They are
built in `Inst::trigger_addon` and bring a few blocks of their own, all
off for the 0.3.0 types: a post filter on the whole hit, a vinyl crackle
layer (sparse random pops, mostly small, a few loud, with a little hiss),
an amplitude motion on the noise layer or the exciter (a sine swirl, a
smoothed random rumble or a fast flutter), a sample-and-hold crush, a
shaken rattle for the events (clacks come in bursts at 6.5 Hz) and a roll
of soft mallet strokes on the modal bank (no re-tuning, the rate swells
and then fades).

| Voice | Add-on types | How it is made | Snap knob |
| --- | --- | --- | --- |
| Kick | Tape | Saturated 52 Hz body with a short knock partial, a felt click, a 1.8 kHz low pass (worn tape top) | Click |
| War Drum | Odaiko, Thunder | A 52 Hz great drum whose skin modes bloom from a low noise exciter (70 ms swell) with a low rumble; far thunder: low noise swelling in over 220 ms, its filter falling from 700 to 110 Hz, a random rumble on it | Mallet (Thunder: the first crack) |
| Snare | Plate, Dusty | The eighties snare into twelve bright plate modes (1.1 to 9 kHz) driven by its noise, gated at 0.26 s; a worn 172 Hz snare, saturated, low passed at 4.2 kHz, with crackle in its tail | Snares |
| Clap | Steam | A hiss that opens in 10 ms and rises from 1.6 to 6.5 kHz with a fast flutter, a valve pop | Spread (how slowly it rises) |
| Tom Low, Tom High | Synth, Slit | A cold synth tom falling from 2.25 times its note with a 120 ms glide; a hollow slit drum: four wooden modes at 1.6 times the tom and the hollow below | Sweep |
| Frame Drum | Bodhran | A 92 Hz goatskin and a tipper; the body and modes bend up after the stroke (1.21 times at noon, up to 1.36) | Slap (the bend) |
| Hat Closed, Hat Open | Dust | The six squares a little lower, crushed to 16 kHz, low passed at 11 kHz, crackle in the tail | Ring |
| Metal | Stone, Scrape | Slate struck with stone: eight dense modes at 620 Hz, dead in 0.1 s, a 170 Hz thock and grit; metal dragged on metal: ten modes at 310 Hz driven by a friction exciter with a random stick and slip, sinking 5 % | Strike (Scrape: the drag) |
| Chain | Antler, Brush | Hollow bone and antler clacks (480 to 1900 Hz) shaken in bursts; wire brushes swirled on a skin: band-passed noise with a swirl of 2.75 Hz at noon | Density (Brush: swirl speed) |
| Gong | Roll, Temple | Soft mallets rolled on a 72 Hz tam-tam, swelling for 1.6 s and fading; a 147 Hz bronze temple bowl struck with a padded mallet, beating pairs, a hum that rises under it with Swell | Swell |

Measured at velocity 1, every knob at noon, room off (48 kHz; from
`every_voice_type_sounds_at_its_pitch_and_decay`):

| Voice / type | Peak | Decay to -40 dB | Pitch |
| --- | --- | --- | --- |
| Kick Boom / Punch / Thud | -6 dBFS | 0.73 / 0.30 / 0.36 s | 48 / 55 / 42 Hz |
| War Drum Taiko / Timpani / Earth | -6 dBFS | 0.90 / 1.38 / 1.86 s | 71 / 98 / 41 Hz |
| Snare Natural / Gated / Machine | -7.5 dBFS | 0.17 / 0.18 / 0.12 s | |
| Clap Clap / Whip / Crack | -7.5 dBFS | 0.14 / 0.05 / 0.05 s | |
| Tom Low Analog / Skin / Log | -7.5 dBFS | 0.47 / 0.36 / 0.17 s | 95 / 93 / 221 Hz |
| Tom High Analog / Skin / Log | -7.5 dBFS | 0.47 / 0.36 / 0.17 s | 154 / 151 / 361 Hz |
| Frame Drum Bass / Slap / Bendir | -7.5 dBFS | 0.57 / 0.12 / 0.54 s | 83 Hz (Bass, Bendir) |
| Hat Closed Metal / Machine / Rust | -7.5 dBFS | 0.06 / 0.05 / 0.08 s | centroid 7 to 13 kHz |
| Hat Open Metal / Machine / Rust | -7.5 dBFS | 0.60 / 0.42 / 0.82 s | centroid 8 to 13 kHz |
| Metal Anvil / Pipe / Sheet | -7.5 dBFS | 1.32 / 0.87 / 1.42 s | 782 / 359 Hz |
| Chain Chain / Bones / Shaker | -6 to -7.5 dBFS | 0.31 / 0.12 / 0.11 s | |
| Gong Gong / Bell / Bowl | -7.5 dBFS | 3.2 / 3.7 / 5.9 s | 98 / 286 Hz (Gong, Bowl) |
| Kick Tape | -6 dBFS | 0.40 s | 52 Hz |
| War Drum Odaiko / Thunder | -6 / -7.5 dBFS | 1.15 / 1.87 s (thunder peaks after 0.2 s) | 54 Hz (Odaiko) |
| Snare Plate / Dusty | -7.5 dBFS | 0.26 / 0.44 s | |
| Clap Steam | -7.5 dBFS | 0.41 s | |
| Tom Low Synth / Slit | -7.5 dBFS | 0.45 / 0.37 s | falls 186 to 94 Hz / 148 Hz |
| Tom High Synth / Slit | -7.5 dBFS | 0.44 / 0.35 s | falls 303 to 153 Hz / 241 Hz |
| Frame Drum Bodhran | -7.5 dBFS | 0.32 s | bends 95 to 110 Hz |
| Hat Closed / Open Dust | -7.5 dBFS | 0.05 / 0.49 s | centroid about 6 kHz |
| Metal Stone / Scrape | -7.5 dBFS | 0.08 / 0.68 s | 619 Hz / sinks from 304 Hz |
| Chain Antler / Brush | -7 / -7.5 dBFS | 0.39 / 1.11 s | |
| Gong Roll / Temple | -7.5 dBFS | 4.0 / 7.0 s | 72 / 147 Hz |

The knobs of each voice: Type, Tune (+-24 semitones), Decay (a factor of
1/4 to 4 on the natural decay, noon = 1), Tone (below noon a low pass from
20 kHz down to 250 Hz, above noon a high shelf at 3.2 kHz up to +12 dB),
Snap (see above), Drive (a soft curve with up to 22 dB more gain), Level
(-48 dB = Off to +6 dB), Pan, Room (send to the room), Output (Main or an
extra output) and Mute. Velocity sensitivity and the accent amount are
global: an accent adds up to 8 dB and makes the hit harder and brighter.

## User samples

Each voice can play a WAV file instead of its synthesised sound (PCM 8 to
32 bit or float, any rate, mono or stereo mixed to mono, up to 30 s). Text
slots `sample_kick` to `sample_gong` hold the paths; the File widget
("Voice sample") shows slot `sample_edit`, which the loader thread keeps
equal to the selected voice's slot: picking a file there gives it to the
selected voice, picking "None" removes it. The loader reads the file,
resamples it to the host rate (NIRUNAM's windowed sinc), fades the last
2 ms and posts it in a mailbox; the audio thread takes it with `try_lock`
only once the voice's sample hits have faded (5 ms), and the old buffer
goes back to the loader to be dropped. A sample voice uses Tune (pitch by
cubic interpolation), Decay (100 to 50 %: the whole sample; below: an
exponential fade from 20 ms upward), Tone, Drive, Level, Pan, Room,
Output; Type and Snap do nothing. When no sample is set, or the file is
broken, the synthesised voice stays (the status line says why). Library:
`~/.local/share/nirux-audio/beat/`.

## Sequencer

- 12 voices x up to 32 steps, 8 patterns (A to H) chosen by the automatable
  Pattern parameter, so REAPER automation can switch them.
- Per pattern: length 1 to 32 steps and a resolution (1/16, 1/8, 1/16T,
  1/32). Per step: on, accent, chance (100, 75, 50, 25 %) and ratchet
  (one hit, flam, two or three hits inside the step).
- Swing moves odd steps later by up to half a step (66 % is a triplet
  shuffle). Humanize adds up to 12 ms of lateness and a velocity spread,
  decided by a hash of the step position, so a render is repeatable.
- Chance steps draw from a hash of (step position, voice, loop pass); the
  pass counts backward jumps, so each loop is new and a linear render is
  the same every time.

### Sync

Play mode Host (default): the sequencer runs while the host plays and
reads the host's song position each block: the position of sample i of a
slice is `beats + (block_offset + i) * tempo / 60 / rate`. Every step,
flam and ratchet has a time in quarter notes; a hit fires on the first
sample at or after its time (with a 1e-6 sample tolerance so a hit on a
block edge lands in exactly one block). A loop or a jump in REAPER is
followed at once; when the transport stops nothing new is triggered
(ringing hits fade naturally). A host without a song position gets the
internal clock at its tempo. Free: an internal clock at the host tempo
that always runs. Off: only MIDI notes play. The plugin never asks the host
to sleep in Host and Free modes (the sequencer must hear the transport);
idle it costs 0.03 % of a core.

### Data layout (`Shared::data`, 588 words, saved with the project and in presets)

| Words | Contents |
| --- | --- |
| 0 | Editor state: bits 0-3 selected voice, bits 8-9 the right-click tool |
| 1-3 | Reserved (zero) |
| 4-11 | Pattern headers A to H: bits 0-5 length (0 means 16), bits 8-10 resolution |
| 12-587 | Steps: pattern p, voice v at `12 + (p * 12 + v) * 6`, six bit planes (bit s = step s): on, accent, chance low, chance high, ratchet low, ratchet high |

All zero is an empty 16-step pattern. Chance codes: 0 = 100 %, 1 = 75 %,
2 = 50 %, 3 = 25 %. Ratchet codes: 0 = one hit, 1 = flam (a grace note
and the main hit 18 ms later), 2 = two hits, 3 = three hits.

### Editing (the grid)

- Left click toggles a step (and selects the voice); dragging paints on or
  off, across rows too.
- Right click or Shift+click applies the tool (Accent, Chance, Ratchet:
  buttons in the pattern panel): toggles the accent, steps the chance or
  the ratchet; on an empty step it turns the step on with that property.
- The wheel over a step changes its chance.
- Pattern tools: length - / + (Shift: by 4; wheel), resolution, Copy,
  Paste (also between instances), Clear, Shift < and Shift > (rotate).
- The voice column: click a name to select and audition the voice, M mutes
  it (the Mute parameter); the wheel moves the selection. The lamps flash on
  every hit; "S" marks a voice with a sample ("!" a failed one), a digit
  its extra output.
- The voice panel shows the selected voice: type buttons (up to five;
  click to hear it), eight knobs (drag, Shift for fine, double or right click for the
  default, wheel), and the output buttons.
- The step strip above the grid shows the play position.

## MIDI

Notes trigger voices at their sample offset; velocity is used, note offs
are ignored, a CLAP choke or all-notes-off stops voices.

General MIDI drum map: 36 Kick; 37 and 39 Clap; 38 and 40 Snare; 41, 43,
45 Tom Low; 47, 48, 50 Tom High; 42 and 44 Hat Closed; 46 Hat Open; 49,
52, 55, 57 Gong; 51, 53, 56, 59 Metal; 54, 69, 70, 82 Chain; 60 to 64
Frame Drum; 65 and 66 War Drum.

Chromatic map from C1 (note 24, with middle C = C4 = 60): 24 Kick, 25 War
Drum, 26 Snare, 27 Clap, 28 Tom Low, 29 Tom High, 30 Frame Drum, 31 Hat
Closed, 32 Hat Open, 33 Metal, 34 Chain, 35 Gong. Note 35 belongs to the
chromatic map (Gong), not to the General MIDI bass drum.

## Outputs

Main stereo plus seven extra stereo outputs: Kick, Snare, Toms, Hats,
Metal, Perc, Low. Each voice's Output parameter picks Main or one of them;
a voice on an extra output is removed from the main mix completely, room
send included (its output is the dry voice after its own drive, tone,
level and pan; the master section only works on Main). Every voice
defaults to Main; enable the outputs in REAPER and route the voices you
want separate. Suggested routing by nature: Kick to Kick, Snare and Clap
to Snare, toms to Toms, hats to Hats, Metal to Metal, Frame Drum and Chain
to Perc, War Drum and Gong to Low.

## Master section

Room: an eight-line feedback delay network (Hadamard mixing, modulated
lines, four input diffusers, 14 ms pre-delay, damping) adapted from
NIRUVERB; Room is the return level, Decay its RT60 (0.3 to 12 s), Dark its
damping. Then Drive (up to 24 dB into a soft curve, level kept), Glue
(a stereo-linked compressor whose threshold, ratio and make-up follow the
amount, 8 ms attack, 140 ms release, 6 dB knee; its gain reduction is
reported through `Plugin::reduction_db`), Tape (asymmetric saturation, head bump at 72 Hz, high loss,
DC blocker) and Output.

## Parameters

13 global rows: Pattern, Play mode, Swing, Velocity, Accent, Drive, Tape,
Glue, Room, Room decay, Room darkness, Output, Humanize. Then 11 rows per
voice in the order Type, Tune, Decay, Tone, Snap, Drive, Level, Pan, Room,
Output, Mute (keys like `kick_tune`, `war_snap`, `hat_open_out`); 145 in
all. The voice panel and the voice column edit the voice rows through
`Shared::edit`, so the host records automation for them like any knob.

## Kits (factory presets)

Grouped by category in the menu; each carries its patterns in `data`.
Patterns A to D (some up to F) are filled; the rest are free for the user.
Levels are matched to about -17 to -22 dB RMS with peaks below -1.5 dBFS
on pattern A at 100 BPM; the add-on kits keep every filled pattern at or
below -1.5 dBFS.

| Kit | Category | Character |
| --- | --- | --- |
| Init | Start | Every voice at noon, a plain 4/4 |
| Ritual | Ritual | War drums, frame drum, bones, a gong every second bar (32 steps) |
| Pagan Gathering | Ritual | 6/8 in twelve steps: frame drums, log drums, claps, shaker, bell |
| Foundry | Industrial | Punched kick, machine snare, anvils, chains, driven |
| Machine Liturgy | Industrial | Rigid sixteenths, pipes, rusty hats, bones, bell; a 1/32 fill pattern |
| Blood Rite | Death Industrial | Driven kick blasts, machine snare, sheet metal, ratchet rolls |
| Gothic 1983 | Gothic | Cold machine 4/4: punchy kick, gated snare, eighth and sixteenth hats |
| Wasteland March | Martial | Timpani, field snare with flams and rolls, dragging chains |
| Catacomb | Dark Ambient | Earth drum, singing bowl, far snares and chains in a long dark room, many chance steps |
| Noir | Noir | Soft wire snare, felt kick, ride-like hat, shaker swirl, swung |
| Ashes | Doom | Half-time doom with a long boom, snare on three, swelling gong |
| Funeral Doom | Doom | A crawl in eighths: timpani, boom kick, distant snare, a tolling bell |

The add-on kits (categories after the 0.3.0 ones, so the menu groups
them; each uses at least two add-on types and plays four or five
patterns):

| Kit | Category | Character |
| --- | --- | --- |
| Bone Orchard | Abyss | Dark ambient: antler rattles, slit drums, struck stone, far thunder, a rolled tam-tam, long dark room (60 to 75 BPM) |
| Monolith | Abyss | Death industrial: driven odaiko and punch kick, scraped metal, steam bursts, a 1/32 machine pattern, a tam-tam roll (70 to 90 BPM) |
| Northern Fires | Pagan | Pagan ambient: a bending bodhran in 12/8 triplets (1/16T), odaiko, antler rattles, a slow roll (90 to 110 BPM) |
| Stone Circle | Pagan | Pagan ambient: struck slate leads in 3-3-4 figures, slit drums answer, odaiko and bodhran under them (85 to 100 BPM) |
| Iron Forge Rite | Pagan | Pagan industrial: anvil hammering, steam from the quench, odaiko, bodhran rolls, chains, driven (95 to 110 BPM) |
| Cold Cathedral 1984 | Old School | Old school goth: punch kick, gated plate snare, falling synth toms, machine hats, a far bell (125 to 140 BPM) |
| Neon Funeral | Old School | Retro dark: four on the floor, offbeat hats, bright gated plate, synth tom calls, steam risers, a roll (105 to 120 BPM) |
| Ambient Temple 1993 | Old School | Old school ambient: temple bowl, slit drum melodies, brush swirls, a soft lazy break, thunder far off (80 to 95 BPM) |
| Smoke Room Noir | Lofi Noir | Lofi noir: brush swirls, dusty snare with crackle, tape kick, a worn ride, shuffled in eighths (70 to 90 BPM) |
| Tape Ghosts | Lofi Noir | Dark lofi: lazy tape kick and dusty snare, crushed hats, a ghost temple bell, bone rattles, thunder (75 to 88 BPM) |

To change a kit, edit `src/kits.rs` and run
`cargo test -p nirubeat --release write_kit_presets -- --ignored`; the test
`presets_are_the_kits` keeps the files and the source equal.

The promise of 0.3.0: `src/legacy_fingerprints.txt` holds every 0.3.0
voice type (velocity 1 and 0.5) and every filled pattern of every 0.3.0
kit as the level and top-end level of each 50 ms window, written by
`write_legacy_fingerprints` (ignored) before the add-ons existed.
`existing_kits_and_types_are_unchanged` renders them again and allows
0.02 dB. Never regenerate that file to make the test pass: a difference
means an old sound changed. New sounds go in new types at the end of a
Type list, new kits at the end of `KITS` with new categories after the
old ones.

## Measured cost (release, 48 kHz, this machine)

| Case | Share of one core |
| --- | --- |
| All twelve voices on every other sixteenth at 140 BPM, drive, glue and tape on | 2.3 to 3.6 % |
| Ritual pattern A at 120 BPM | 1.5 % |
| Gothic 1983 / Blood Rite / Catacomb pattern A | 1.0 / 1.3 / 1.3 % |
| Monolith / Bone Orchard / Smoke Room Noir pattern A | 2.0 / 1.5 / 1.5 % |
| Idle (host stopped) | 0.03 % |
| Editor: a frame while playing (step strip and lamps) | 0.1 ms |
| Editor: a frame after a step edit (one row) | 0.4 to 0.6 ms |
| Editor: snap's moving frame | 0.3 ms |

## Tests (`cargo test -p nirubeat --release`)

Silence with the transport stopped, in Off mode and with an empty pattern,
and a hit dying to silence; every voice type's level, decay and pitch;
Tune and Decay; every MIDI note and the hat choke; the sequencer on exact
samples (straight, starting mid-step, a host loop, swing, a slice inside
the host block, pattern switching, ratchets and flams, stopped and Free);
chance steps; patterns through a save and load of the state; routing to
each extra output and back; a sample through the loader (resampled,
pitch, length, voice selection, removal, a broken file); NaN and level at
44.1 to 192 kHz at the corners of every knob; presets, their keys and
data; kit levels; the editor's bounds and that it reaches every parameter;
the add-on types' pitch, decay and character (Odaiko's bloom, Thunder's
late peak and low end, the Plate's ringing modes and gate, Dusty's
crackle, Steam rising, the Synth tom's fall, the Bodhran's bend, Stone's
dead decay, Scrape sinking, Antler's bursts, Brush's swirls, the Roll's
crescendo, Temple's pitch); the add-on kits' levels on every pattern, that
each uses add-on types and differs from every other kit, that categories
are grouped; that every 0.3.0 type and kit renders as before;
grid, panel, column and tool mouse handling; editor frame cost; CPU cost.

## Unfinished and limits

- Sounds were tuned by measurement and design, not by ear on this
  machine: a listening pass in REAPER is the most useful next step
  (especially Clap, Chain, Sheet and the Gong swell, and of the add-ons
  Thunder, Scrape, Steam, the Roll and the crackle amount).
- Adding types changed the number of entries of each Type choice. CLAP
  hosts and presets are unaffected (plain index, and presets store the
  name), but a VST3 host's normalised automation of a Type parameter
  recorded with 0.3.0 now maps to different types.
- Patterns E to H of most kits are empty.
- The File widget follows the selected voice through the loader thread,
  so it only updates while the plugin is active in the host.
- A sample voice is mono (stereo files are mixed down); Snap and Type do
  nothing for samples.
- A voice on an extra output loses its room send (clean separation); a
  per-output room is not there.
- Loading a kit resets the selected voice to Kick (the editor state is a
  data word that kits also carry).
- Pattern edits (`Shared::data`) mark the project changed but have no
  host undo steps (the host only sees parameter edits).
- Not yet checked with clap-validator and `xtask hosttest` (outside this
  folder's scope); the slug is already in `xtask` and `uninstall.sh`.
