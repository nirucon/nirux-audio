# NIRUBEAT notes

NIRUBEAT is the ritual drum machine of NIRUX AUDIO: twelve voices
synthesised from scratch (or played from user samples), a 32-step
sequencer with eight patterns that follows the host's song position, kits
as presets (sounds only), a pattern library, a master section (drive,
glue, tape, a dark room) and seven extra stereo outputs. CLAP and VST3 only (an instrument that loads files).
Editor: 1120 x 640 logical pixels, with three views in the top area
(GRID, MIXER, SONG, and PATTERNS since 0.7). Since 0.5: a mixer with solo and meters, song mode
(a chain of patterns), MIDI export, MIDI note names for REAPER and a help
line on every parameter. Since 0.6: nine heavy industrial and goth voice
types, three Industrial Goth kits, new patterns in the add-on kits and a
hover help line on every control NIRUBEAT draws itself. Since 0.7: kits
are sounds only (choosing one never changes the patterns), a PATTERNS view
with every kit's patterns, nine genre packs and the user's own pattern
files, a new instance starts with an empty grid, and ten fat layered voice
types with four kits built on them (orchestral and martial industrial, a
dark cathedral, Brooklyn gothic doom and a huge 1985 goth machine). Since
0.10: kits that carry a sample per voice, MAKE KIT FROM FOLDER, the
`nirux-audio kits` command for a whole drum machine collection, the
`< n/N >` sample variants and file previews (see "Sample kits (0.10)").

Every sound is synthesised in `src/voices.rs`; nothing is sampled or
copied. The aim is the cold, dark and ritual percussion of dark ambient,
death industrial and early gothic rock.

## Source files

| File | Contents |
| --- | --- |
| `src/lib.rs` | The plugin: notes and sequencer events, voices, routing, master, MIDI map |
| `src/params.rs` | The parameter table (13 global rows, then 11 per voice) |
| `src/voices.rs` | The synthesis engine and all 64 voice types (36 from 0.3.0, 19 add-on types of 0.4, 9 heavy types of 0.6) |
| `src/seq.rs` | Pattern storage in `Shared::data`, the step text format, the clock |
| `src/master.rs` | Drive, glue compressor, tape, the room (adapted from NIRUVERB) |
| `src/samples.rs` | Sample slots, the loader thread and the mailbox (from NIRUNAM) |
| `src/display.rs` | The editor layout and NIRUBEAT's own displays and mouse handling |
| `src/views.rs` | The MIXER, SONG and PATTERNS views (items, overlays, mouse) |
| `src/library.rs` | The pattern library: the kits' and packs' pattern sets, the user's pattern files (format, save, scan), loading |
| `src/packs.rs` | The nine genre packs as step text (eight patterns each) |
| `src/help.rs` | The hover help of NIRUBEAT's own controls (`Plugin::display_help`) and a line per voice type |
| `src/midi.rs` | MIDI export: patterns to a standard MIDI file |
| `src/wav.rs`, `src/resample.rs` | Copied unchanged from NIRUNAM |
| `src/kits.rs` | The factory kits as source (test only); the preset files are generated from it |
| `src/kitmap.rs` | Sample kits (0.10): names and sounds to drum roles, roles to the twelve voices, the choice of take, levels, variant kits, the SFZ key map |
| `src/kitgen.rs` | `nirux-audio kits`: machines and sets in a collection, kit and SFZ files, the hash that keeps edited kits, the summary table |
| `src/kitmake.rs` | MAKE KIT FROM FOLDER (on the loader thread) and the LCD's note |
| `src/variants.rs` | The `< n/N >` control: the samples of the same kind in a voice's folder |
| `src/bin/nirux-audio-kits.rs` | The command `nirux-audio kits` runs |
| `src/tests_010.rs` | Tests of the 0.10 additions, on generated sounds and folders only |
| `src/tests.rs` | The tests |
| `src/tests_addon.rs` | Tests of the add-on types and kits, and that 0.3.0 sounds as before |
| `src/tests_05.rs` | Tests of the 0.5 additions (note names, mixer, MIDI export, song mode, views) |
| `src/tests_06.rs` | Tests of the 0.6 additions (heavy types and kits, hover help, the seven-type panel) and that 0.5 sounds as before |
| `src/tests_07.rs` | Tests of the 0.7 additions (kits leave the patterns, the empty new instance, the library, the packs, pattern files, the PATTERNS view, the fat types and kits); `analyse_types` (ignored) prints band levels of chosen types: `TYPES="kick:doom,snare:cannon" cargo test -p nirubeat --release analyse_types -- --ignored --nocapture` |
| `examples/snap_views.rs` | Pictures of each view: `cargo run -p nirubeat --example snap_views -- THEME OUT.png grid/mixer/song/patterns/packs/mine/file [SCALE] [KIT] [VOICE] [X,Y]` (a kit by name, the voice the panel shows, a spot where the mouse rests so the help line shows; `mine` saves two example files into `$SNAP_PATTERN_DIR` or a temporary folder, never the library) |
| `src/legacy_fingerprints.txt` | Every 0.3.0 voice type and kit pattern as 50 ms level windows, written before the add-ons |
| `src/addon_fingerprints.txt` | Every add-on type of 0.4 and 0.5 and every pattern the add-on kits had in 0.5, written before the 0.6 types |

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

### Heavy types (0.6)

Appended after the 0.5 types of each voice, so every older kit and
project keeps its sound (`existing_kits_and_types_are_unchanged` for 0.3.0,
`addon_kits_and_types_of_05_are_unchanged` for 0.4 and 0.5). They are
built in `Inst::trigger_heavy` and bring two blocks of their own, off for
every older type: a distortion of the whole hit (a soft curve that clips
hard beyond three times its input, a bias for even harmonics, driven
harder by harder hits, level 1 kept at 1, before the post filter) and a
clean top (the modal bank and the click are added after the distortion,
so a clang stays clear over a clipped body).

| Voice | Heavy types | How it is made | Snap knob |
| --- | --- | --- | --- |
| Kick | Steel, Rumble | A 44 Hz body swept from 6.5 times, saturated and clipped, a knock partial, a clean steel plate clang (four modes at 820 to 3390 Hz) on top, low passed at 4.5 kHz; a distorted 48 Hz kick and a dark rumble after it (low noise opening in 40 ms, a random motion on it, everything clipped and low passed at 2.5 kHz) | Click (Steel: the clang) |
| Snare | Foundry, Gothic | A 200 Hz snare with a steel sheet on it: nine inharmonic modes from 540 Hz struck and driven by the wires, distorted; the huge gated goth snare: a 165 Hz body, a wide noise burst and twelve dense hall modes from 420 Hz swelling in over 12 ms, held for 0.34 s and shut in 18 ms (Decay sets the gate) | Snares |
| Clap | Slam | A steel door slammed: a 75 Hz thud, a noise crack and eight clanging modes from 290 Hz, distorted | Spread (the clang) |
| Tom Low, Tom High | Huge | The big gated tom of the eighties: a body at 0.9 times the tom swept from up to 2.25 times, skin modes driven by a room burst, held for 0.42 s and shut | Sweep |
| Hat Closed, Hat Open | Grit | The six squares 15 % higher, ring modulated, with noise, crushed to 22 kHz, distorted and high passed at 3.5 kHz | Ring |
| Metal | Hammer | A sledgehammer on a girder: a 95 Hz thud, ten modes from 410 Hz (beating pairs), a stick click and grit, distorted | Strike |
| Chain | Heavy | A heavy chain dropped on steel: a cascade of big links (re-tuned modes 600 to 3200 Hz, 0.1 s each), a 110 Hz thump, distorted | Density |

Measured like the others (velocity 1, knobs at noon, room off):

| Voice / type | Peak | Decay to -40 dB | Pitch / centroid |
| --- | --- | --- | --- |
| Kick Steel / Rumble | -6 dBFS | 0.53 / 0.50 s | 44 Hz / 48 Hz |
| Snare Foundry / Gothic | -7.5 dBFS | 0.33 / 0.32 s (Gothic: held, then shut) | centroid 2.8 / 3.8 kHz |
| Clap Slam | -7.5 dBFS | 0.23 s | centroid 1.5 kHz |
| Tom Low / High Huge | -7.5 dBFS | 0.43 s | 83 / 135 Hz |
| Hat Closed / Open Grit | -7.5 dBFS | 0.06 / 0.58 s | centroid 10.7 kHz |
| Metal Hammer | -7.5 dBFS | 1.00 s | 410 Hz |
| Chain Heavy | -7 dBFS | 0.19 s | centroid 3.2 kHz |

### Fat types (0.7)

Appended after the 0.6 types of each voice (`TYPES_06` in `tests_07.rs`),
so every older kit and project keeps its sound. They are built in
`Inst::trigger_fat` as layers, the way a big drum is recorded and mixed: a
transient, a body, a sub and a room, glued by the soft distortion of 0.6.
Four blocks of their own, off for every older type (the fingerprint tests
of 0.3.0 and 0.5 still pass): a sub layer (a second sine with its own
pitch fall and attack), a room layer (filtered noise with an attack and a
long decay, moved by the random motion), delayed strikes on parts of the
modal bank (several drums a few ms apart, each with its mallet and slap)
and an attack on the squares (a swelling cymbal).

| Voice | Fat types | How it is made | Snap knob |
| --- | --- | --- | --- |
| Kick | Doom | The huge natural kick: a bright beater (high-passed, kept clean above the drive), a 56 Hz body swept from 2.6 times with its shell knock (1.62), a 42 Hz sub that rises in 6 ms and rings 1.2 s, four low shell and room modes, a room of low noise rising in 14 ms, glued (drive 1.9) | Click (the beater) |
| Kick | Layer | The eighties machine kick at its biggest: a tight 60 Hz punch swept from 6 times, a 46 Hz sub boom falling from 1.35 times, a short room burst and a sharp click, driven | Click |
| War Drum | Ensemble | Three taiko (62, 55 and 70 Hz) struck 11 and 23 ms apart (a little random), each with its skin modes, mallet and slap; a sub, a low bloom and a hall rumble | Mallet |
| War Drum | Cassa | The orchestral bass drum: a 46 Hz boom of 2.6 s, skin modes blooming from a low exciter, a 31 Hz sub swelling in, a hall of low noise, a felt mallet | Mallet (felt hardness) |
| War Drum, Tom Low, Tom High | Kettle | A concert timpani at F2 (the toms: F2 and C3; Tune sets the note): the principal and the harmonic partials (1.5, 1.98, 2.44, 2.94, 3.42), a quick thump, a felt mallet, the pitch settling 0.8 % after the stroke, a little hall | Mallet / Sweep (felt hardness) |
| Snare | Doom | The big wet snare: a 178 Hz body with its 1.68 partial, a 120 Hz shell layer under it, the wires, the stick, and a hall of twelve dense modes from 380 Hz plus a room of noise left ringing (no gate), glued | Snares |
| Snare | Cannon | The huge gated eighties snare: a 172 Hz body, a 110 Hz low layer, a clap of three bursts in the transient, the wires and a dense hall from 360 Hz held open for 0.42 s and shut in 14 ms (Decay sets the gate), driven | Snares |
| Tom Low, Tom High | Floor | A deep floor tom (74 / 110 Hz): the skin swept from up to 1.55 times, its modes blooming, a sub at 0.7 times, a room of noise | Sweep |
| Gong | Crash | A crash cymbal: ring-modulated squares, bright noise and twelve high modes from 1.45 kHz, ringing 3 to 4 s; Swell brings it in with soft mallets (0 struck with a stick, noon a 0.35 s swell, full 1.4 s) | Swell |
| Gong | Impact | A cinematic hit: a 52 Hz boom, a sub falling from 70 to 28 Hz, a crack of noise whose filter falls from 3 kHz to 120 Hz, a slab of metal (ten modes from 180 Hz) and a hall, driven | Swell (how much metal) |

Measured like the others (velocity 1, knobs at noon, room off):

| Voice / type | Peak | Decay to -40 dB | Pitch / centroid |
| --- | --- | --- | --- |
| Kick Doom / Layer | -6 dBFS | 0.80 / 0.68 s | 56 Hz / centroid 1.7 kHz |
| War Drum Ensemble / Cassa / Kettle | -6 dBFS | 0.96 / 1.59 / 1.77 s | centroid 1.3 kHz / 46 Hz / 88 Hz |
| Snare Doom / Cannon | -7.5 dBFS | 0.94 / 0.41 s (Cannon: held, then shut) | centroid 4.1 / 3.9 kHz |
| Tom Low / High Floor | -7.5 dBFS | 0.83 s | 76 / 113 Hz |
| Tom Low / High Kettle | -7.5 dBFS | 1.7 s | 88 / 131 Hz |
| Gong Crash / Impact | -7.5 dBFS | 2.5 / 2.2 s | centroid 8 kHz / 1.6 kHz |

What makes them fat, measured against the older types
(`fat_types_have_their_character`): the Doom kick has 2.4 dB more sub at
42 Hz than Boom from 0.15 to 0.5 s, 4 dB more room after it and a beater 4
dB brighter than Boom's that is gone 20 dB later; Layer's boom at 46 Hz is
14 dB above Punch's; the Doom snare's body at 150 Hz is 7 dB above
Natural's and its hall still rings at -31 dB at half a second; Cannon is
held 7 dB denser than Gothic with 4 dB more low end; Ensemble weighs 7 dB
more than Taiko over its first 0.3 s and its three strokes are heard.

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

## Sample kits (0.10)

### Kits carry samples

`Plugin::preset_strings` is the twelve voice slots (`samples::PRESET_STRINGS`).
A kit file keeps them in a `[strings]` section with the slot keys
(`sample_kick` to `sample_gong`), next to `[params]`. Choosing a kit in the
editor sets every voice slot: the kit's file, or "" when it has none, so a
factory kit (none has samples) puts every voice back on its synth. The
patterns are never touched (`presets_load_data` stays false). SAVE writes
the slots of the voices that have a sample, as `~/...` inside the home
folder. Saving under the name of an existing user kit replaces that file
where it is (in its subfolder, keeping its category). Old kits and
projects load as before: a project keeps its `string.sample_*` lines, and a
reader before 0.10 sees the `[strings]` lines as unknown header lines.

Paths: absolute, `~/` (the home folder of the computer the kit is used
on) or relative to the kit file's folder (`preset::resolve_path`). The
loader also expands `~/` in a project's slots. A missing or broken file
leaves the voice on its synth (scope state 2), and the status line names
it ("Snare: missing SD01.wav", "(+2 more)"). The LCD's note
(`Plugin::lcd_note`) counts the voices: "10 samples, 1 missing"; the voice
column shows S or !, the panel SAMPLE, SYNTH or NO FILE. The loader keeps
the editor's file slot equal to the selected voice's sample also when a
kit changes it.

Kit files are read from `~/.local/share/nirux-audio/presets/nirubeat/` and
three levels of subfolders each time the kit menu opens
(`preset::list_user`); a file's `category` wins, else the folder's name.

### The mapping rule (`kitmap`)

A file name is cut into words (at spaces, `_`, `-`, digits and lower to
upper case: "BassDrum_Room_1" is bass, drum, room, 1). The leftmost word
(or two words together, "Bass" "Drum") that names a drum gives the role;
generic words (perc, fx, bass, cy) give way to a specific one anywhere.
Hi-hats look for a hat word and an open, closed or pedal mark anywhere
("Hat_O01", "hh brs_op1", "Hi Hat Closed", "Clhh", "HHCD4"); the 909 sample
set's coded names (BT0A0D7, ST3T7S0, LT7DA) are read as kick, snare and
toms. Heights come from hi, mid, lo, l, h, floor and words such as Tomhh,
Congal, Hagog. Words for loops, fills, grooves, synth bass, whistles,
stabs and chimes skip the file. A file named only by a number (or only
"Perc", "FX", "Drum") is heard instead: band energies below 150 Hz, to
1 kHz, to 5 kHz and above, the length to -40 dB, the pitch (autocorrelation
past its first dip) and the noise bursts of the first 60 ms (three or more
is a clap) give kick, tom, hat, crash, rim, snare, clap, cowbell, bell or
perc. Such guesses only fill voices no named file fills, and the summary
says how many voices were guessed.

Voices: Kick, Snare, Clap (or a finger snap), Hat Closed (or the shortest
unnamed hat), Hat Open (or a hat 1.5 times longer); War Drum: a great drum
(taiko, daiko, surdo, timpani), a floor tom, the longest other kick, the
lowest of three toms, a low conga; Tom Low and Tom High: the lowest and
highest tom by name or by measured pitch (a quarter in from each end of a
big bank; a single tom plays both, the high one 5 semitones up), timbales
when there are no toms; Frame Drum: a conga (not muted), bongo, hand drum,
timbale, rim or tambourine; Metal: cowbell, agogo, clave, block, triangle,
bell, ride bell, a rim (not when Frame Drum already has one); Chain: shaker,
maracas, cabasa, tambourine, guiro; Gong: gong, crash, china, cymbal, ride,
splash; still empty: a perc for Frame Drum, Metal, Chain.

The take (`pick`): the plainest names first (effects, reverb, rooms,
gates, rolls, brushes, soft or hard hits lose; real, dry, standard, orig
win), then of one file itself, of two the louder (velocity layers), of more
the median length (decay and tune variants, banks).

Levels (`level_for`): RMS over the first 150 ms is brought to a target per
voice (-15 dB kick to -24 dB hats and gong), at most -3 dBFS peak, half-dB
steps. Every other parameter is its default; a voice without a sample is
muted (its level stays at 0 dB, so unmuting gives the synth at its usual
level). Choice: muting keeps a vintage kit coherent instead of mixing in
synthesised gongs.

### Several kits from a big machine (`variants`)

A set with 40 files or more and at least three takes of its deepest kind
(kick, snare or closed hat) gives several kits: the representative one,
then one per name family (a word that names takes of three kinds or more,
a kick or a snare among them, such as Real, 808, House, Brs, Rev, Amb on a
Boss DR-660), then the next takes of every kind in turn (`ranked`: the
plainest and most typical first; kit 2 has the second kick, snare and hat).
A kit with the same kick, snare and closed hat as an earlier one is left
out. A machine gives eight kits at most (`kitgen::MAX_KITS`), shared by its
sets (the 909's three sets get two each; a machine with eight sets or more,
such as the ER-1's 22 kit folders, one per set). A machine with more than
one kit has its own category, "Vintage: <Group> / <Machine>" (a submenu in
the kit menu) and folder.

### `nirux-audio kits` (`kitgen`)

`ROOT/<Group>/<Machine>/` (folders starting with `_` or `.`, such as
`_zip`, are skipped; a folder directly under the root with WAV files is a
machine of its own, category "Vintage"). A machine's subfolders that fill
three voices by name are kits of their own ("Roland TR-909 Set1", "Korg
Electribe ER-1 Kit 4", "Simmons SDS5 Kits"); the others join the files of
the machine folder. Kits go to `presets/nirubeat/Vintage <Group>/`
(`/<Machine>/` for a machine with several), SFZ files to
`drumkits/Vintage <Group>/<Set>.sfz` with `default_path` relative to the
SFZ file (so a home folder with another name works). A file written
carries `generator = "nirux-audio kits 1"` and a hash of its text (FNV-1a);
a run replaces a file only while its hash still matches. A kit saved from
NIRUBEAT has no marker and is kept, as is any edited one, unless `--force`.
The table prints the kit, voices filled, files read, what happened to the
kit and SFZ file (new, updated, unchanged, kept, would write) and warnings
(guessed voices, no kick, no snare, unreadable files, files left out of
the SFZ). `--voices` lists each voice's file and level, `--explain` every
file with its role and measures.

SFZ (`gm_map`): the kit's takes on 36, 38, 39, 42, 46, 35 (second kick or
great drum), 49 and the percussion keys; up to six toms on 41 to 50; the
best take of every other kind on its General MIDI key (37 rim, 40 second
snare, 44 pedal, 51 ride, 52 china, 53 bell, 54 tamb, 55 splash, 56 cowbell,
57 second crash, 59 second ride, 60 to 68 bongos, congas, timbales, agogos,
69 cabasa, 70 maracas, 75 claves, 76 and 77 blocks, 81 triangle, 82
shaker); every sound left goes to keys 84 to 127 grouped by kind (kicks,
snares, claps, rims, hats, toms, hand drums and percussion, cymbals), and
when there are more sounds than keys, a key gets several of one kind as a
sequential round robin. Hats choke (46 in group 1, off by group 2). Files
whose names start or end with a space (all of the Pollard Syndrum set) or
hold `=` cannot be written in SFZ and are left out with a warning.

### MAKE KIT FROM FOLDER and the variants

The button asks the editor for a folder (`Shared::request_folder`, starting
in `~/Music/Drum-machines`); since 0.11 that opens the kit's file browser in
folder mode (places, favourites, search, WAV files listed and playable,
USE THIS FOLDER; the last folder is remembered as `nirubeat.folder`). The
voice sample field (slot `EDIT_SLOT`) opens the same browser for files.
The folder goes to text slot `kit_folder`
(appended in 0.10) and the loader thread maps it (subfolders three levels
down) and loads it like a kit, named after the folder; the host hears every
change. SAVE offers that name. `< n/N >` (`variants`): the files of the
same kind (by name) in the folder of the selected voice's sample, in
natural order; files named only by numbers step through each other. Names
only, on the editor thread; the loader loads the file, and the file plays
at once through the kit's preview.

### File previews

The kit plays files from the file browser and from `< n/N >` through the
plugin's main output (`niruaudio::preview`): a worker thread per instance
decodes WAV (NIRUSAMPLE gives its own decoders), keeps the first 10 s at
the host rate in a cache of eight, and the audio thread takes it from a
mailbox with `try_lock` and mixes it after `process`. The plugin is not put
to sleep while a preview plays.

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

A new instance starts with an empty grid (since 0.7): in Host mode it
plays only the MIDI it gets until patterns are drawn or loaded, so a
MIDI-only user hears nothing unexpected, and Host stays the default
(an empty grid makes it the same as Off, and a pattern loaded later
follows REAPER at once). Before 0.7 a new instance started on Init's beat.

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

### Data layout (`Shared::data`, 593 words, saved with the project and in presets)

| Words | Contents |
| --- | --- |
| 0 | Editor state: bits 0-3 selected voice, bits 8-9 the right-click tool |
| 1-3 | Reserved (zero) |
| 4-11 | Pattern headers A to H: bits 0-5 length (0 means 16), bits 8-10 resolution |
| 12-587 | Steps: pattern p, voice v at `12 + (p * 12 + v) * 6`, six bit planes (bit s = step s): on, accent, chance low, chance high, ratchet low, ratchet high |
| 588 | Song chain length, 0 to 32 (appended in 0.5) |
| 589-592 | Song chain: entry i in bits `4 * (i % 8)` of word `589 + i / 8`, the pattern 0 to 7 (appended in 0.5) |

All zero is an empty 16-step pattern and an empty chain (a new
instance's grid). A project or
preset of 0.4 (588 words) loads with an empty chain; the factory kits
were rewritten with the five new words as zeros (only the data string grew;
`existing_kits_and_types_are_unchanged` still passes). Chance codes: 0 = 100 %, 1 = 75 %,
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
  every hit; next to the name is the voice's General MIDI key and its note
  name ("36 C2", with middle C = C4 = 60 as REAPER shows it by default);
  "*" marks a soloed voice, "S" a voice with a sample ("!" a failed one), a
  digit its extra output. Voices silenced by another voice's solo are dim.
- The voice panel shows the selected voice: type buttons (up to seven in
  a row, more in two rows; click to hear it), eight knobs (drag, Shift for fine, double or right click for the
  default, wheel), the output buttons and a one-line reminder of how to
  route the extra outputs in REAPER. Under the voice name: SYNTH or
  SAMPLE and both keys of the voice ("36 C2 / 24 C1").
- GRID / MIXER / SONG / PATTERNS (above the voice column) switch the top
  area.
- The step strip above the grid shows the play position.

## Patterns (PATTERNS view, 0.7)

A kit is sounds only: choosing one in the preset menu (or with the LCD's
arrows) changes the voices and the master and leaves the patterns, the
song chain, the Pattern buttons, Play mode, Swing, Humanize and Song mode
as they are (`Plugin::presets_load_data` is false, and those five
parameters are `keep`). A saved project still restores everything. Grooves
load from the PATTERNS view instead:

- LOAD FROM: KITS (the patterns every factory kit carries, listed under
  the kit's name with its tempo), GENRE PACKS and MY PATTERNS. The list
  shows ten sets a page (< > or the wheel turn the pages); each row has the
  set's name, its tempo, its letters A to H (dim where it has none) and
  LOAD ALL.
- A letter loads that pattern into the pattern the Pattern buttons show
  (it fills that one slot, length and resolution included).
- LOAD ALL A TO H replaces every slot (slots the set leaves empty become
  empty) and sets Swing and Humanize to the set's.
- Loading never changes a sound, the song chain or anything else.
- SAVE PATTERN x writes the pattern shown, SAVE ALL PATTERNS every filled
  pattern with Swing and Humanize. The LCD asks for a name (Enter saves,
  Escape cancels); the file goes to
  `~/.local/share/nirux-audio/nirubeat-patterns/` (under `$XDG_DATA_HOME`
  when set) as `name.nbpat`. A file is never overwritten: a name that
  exists gets `-2`, `-3` (and the set's name " 2", " 3"). OPEN FOLDER opens
  the folder (to rename or delete files). The files load in any project
  and any instance.
- Every control has a hover line (the letters say which pattern goes
  where: "Load B (32 steps) into A").

The name is typed into the text slot `pattern_name` (appended to the
strings in 0.7, emptied again once the file is written); the editor thread
writes the file (`library::poll`, once a frame). The user's list is read
again when the view opens, when MY PATTERNS is clicked and after a save.

A pattern file is plain text:

```text
# NIRUBEAT patterns (load them from the PATTERNS view)
name = "Doom crawl"
patterns = "all"            (or "one": a SAVE PATTERN file)
swing = 0
humanize = 20

[A]
length = 16
resolution = "1/16"
kick = X . . .  . . . .  x . . .  . . . .
snare = . . . .  . . . .  X . . .  . . . x?
```

One token per step: `.` a rest, `x` a hit, `X` an accent, followed by `?`
(50 %), `:` (75 %) or `;` (25 %) and `f` (a flam), `2` or `3` (a ratchet).
Voice keys are the parameter prefixes (`kick`, `war`, `snare`, `clap`,
`tom_low`, `tom_high`, `frame`, `hat_closed`, `hat_open`, `metal`,
`chain`, `gong`).

### Genre packs

Nine packs of eight grooves (A to H), written for any kit
(`src/packs.rs`), with accents, flams, ratchets and chance steps where they
belong; LOAD ALL also sets the pack's Swing and Humanize.

| Pack | Tempo | Grooves |
| --- | --- | --- |
| Doom Half-Time | 60 to 80 BPM | The crawl with the snare on three, a pickup, dragging double kicks, a two-bar tom descent, kicks under a riff with crashes, a triplet shuffle (1/16T), a tom-and-kick breakdown with a flam, a sixteenth fill |
| Funeral Doom | 40 to 60 BPM | In eighths: the dirge, a war drum toll, a 3/4 dirge, a procession with chance toms, toms and gong alone, double-time kicks under it, four bars of tolling, the last fill into the gong |
| EBM | 115 to 130 BPM | Four on the floor, the body beat, the gallop, metal on the offbeats, broken, a two-bar build into a roll, half-time, a 1/32 machine roll |
| Martial Industrial | 70 to 100 BPM | A field-snare march, drum corps triplet rolls, a war drum and anvil call, a funeral march in eighths, two bars with chains, a triplet march (1/16T), flams on every beat, the ending |
| Goth 4/4 | 120 to 150 BPM | Driving eighths, accented sixteenths, tribal floor toms, open hats, the gallop, a verse into a tom fill, half-time, a tom fill with a flam |
| 80s Drum Machine | 100 to 130 BPM | The classic, a syncopated kick, synth pop, a ballad with a gated tom, the fill, a sixteenth shuffle, two bars with a crash, hand claps |
| Ritual and Tribal | 80 to 110 BPM | 6/8 in twelve steps, three against four on the toms, a procession, the frenzy, call and answer, a triplet frame roll, five against four, the climax |
| Death Industrial | 60 to 90 BPM | A heavy pulse with chance metal, machinery, two sparse bars, pounding, hammering into ratchets, a 1/32 grind, a slow slam, the blast |
| Odd Meters | 5/4 to 15/16 | 5/4 (3 + 2), 7/8, 9/8, 11/8, 13/16, 15/16, 7/4, 3-3-2 against 4/4 |

## Mixer (MIXER view)

Thirteen strips side by side: the twelve voices, then MAIN. A voice strip
has its name and key, OUT (click: the next output, right click: the one
before), Pan, Room (the send to the room), a level fader (the voice's Level
parameter: drag, Shift for fine, double or right click for 0 dB, wheel) with
a live meter beside it (green to -12 dB, the accent colour to -1 dB, then
the warning colour; it falls 20 dB a second), M (Mute) and S (Solo). MAIN
has the room return (Room), the room decay and the main output level, with
the main output's meter. Everything is a parameter, so the host records
automation.

Solo (one appended parameter per voice, `kick_solo` and so on, Off by
default): while any voice is soloed, every voice that is not soloed is
silent on every output (as if muted). With no solo the gains are exactly
as before. The meters come from the audio thread through `Shared::scope`
(each voice's peak after its level and pan, and the main output's).

The editor's view is not saved; the editor opens on GRID.

## Song mode (SONG view)

The appended parameter Song mode (`song`, Off by default, automatable)
plays the chain instead of the Pattern buttons. The chain holds up to 32
slots, each a pattern A to H, in data words 588 to 592 (saved with the
project). Each slot plays one pass of its pattern (its own length and
resolution, so a 32-step pattern takes two bars and a 12-step 1/16 pattern
three beats), then the next slot; after the last slot the chain starts
again. The chain follows the host position: it starts at the project's
start (song position 0), so a jump, a loop or a render lands on the slot
that belongs there. Swing, flams and ratchets of a slot's last step still
sound when they fall into the next slot; chance steps draw anew in every
slot. With song mode on but an empty chain the Pattern buttons play. Free
mode plays the chain from where its internal clock started.

Editing: the empty slot after the end adds a slot (the last slot's pattern,
or the Pattern buttons' for the first); click a slot for the next pattern,
right click for the one before, the wheel too; Shift+click ends the chain
there; - and + change the length, CLEAR CHAIN empties it. The playing slot
is lit, and the line under CLEAR CHAIN says which slot plays.

## MIDI export (SONG view)

PATTERN x (the pattern the Pattern buttons show), ALL PATTERNS (every
pattern with steps, A to H, one pass each) and SONG CHAIN (the chain once
through) write a standard MIDI file from the editor thread (never the
audio thread): format 0, 960 ticks per quarter note, one track with a
track name, the tempo, 4/4, a marker at the start of every pattern ("Pattern
A", or "3 B" for the song's third slot), and the voices on their General
MIDI keys (`GM_NOTE`) on channel 10. Accents are velocity 127, other steps
104 (flam grace notes and ratchets softer, as they play). The notes come
from the sequencer's own clock, so swing, flams and ratchets are where they
play; chance steps are written as they fall on the first pass; humanize is
left out. A note lasts a sixteenth, or until the same key comes again. The
tempo is the host's (the last one the plugin saw, 120 before it has played).

Files go to `~/Music/NIRUBEAT/` (made when needed; if that fails,
`~/.local/share/nirux-audio/nirubeat-midi/`), named after the kit, what was
exported and the tempo, for example `nirubeat-ritual-pattern-a-100bpm.mid`;
an existing file is never overwritten (`-2`, `-3` are added). The LCD
flashes the path, the SONG view keeps it under the buttons, and OPEN FOLDER
opens the folder in the file manager (`xdg-open`), from where the file can
be dragged onto a REAPER track.

## MIDI note names in REAPER

`Plugin::note_names` names every key that plays a voice: the chromatic map
24 to 35 and the General MIDI keys, one name per key with its number, such
as "36 Kick" and "38 Snare" (the two maps share no key). The kit gives the
names to hosts as CLAP note names, and the build writes them as a REAPER
note-name file, `midi-note-names/NIRUBEAT.txt`, which the installer copies
to REAPER's `MIDINoteNames` folder (and to
`~/.local/share/nirux-audio/midi-note-names/`).

In REAPER: open the MIDI editor on the item (double click it), choose File
> Note names > Load note names from file and pick `NIRUBEAT.txt` (in
REAPER's resource folder under `MIDINoteNames`), then View > Mode: Named
notes for a drum view with only the named keys. Hosts that read CLAP note
names show them without the file.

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
defaults to Main. Suggested routing by nature: Kick to Kick, Snare and Clap
to Snare, toms to Toms, hats to Hats, Metal to Metal, Frame Drum and Chain
to Perc, War Drum and Gong to Low.

Separate outputs in REAPER (the editor says the same in the voice panel and
on top of the MIXER view):

1. Set a voice's OUTPUT (voice panel) or OUT (mixer strip) to an extra
   output, for example the kick to Kick.
2. Give the REAPER track 16 channels: the track's routing button (or the
   plugin window's "2 in 16 out" pins), Track channels: 16. Main is
   channels 1/2, Kick 3/4, Snare 5/6, Toms 7/8, Hats 9/10, Metal 11/12,
   Perc 13/14, Low 15/16.
3. Right-click the track (its number or its name area) and choose Build
   multichannel routing for output of selected tracks. REAPER makes one
   receiving track per stereo output pair (it names them after the
   outputs the plugin reports).

Without step 3 the extra outputs only reach the track's own channels 3 to
16, which the master does not play.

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
Output, Mute (keys like `kick_tune`, `war_snap`, `hat_open_out`); 145 rows
up to 0.4. Appended in 0.5: Song mode (`song`), then a Solo per voice
(`kick_solo` to `gong_solo`); 158 in all. Since 0.7 Pattern, Play mode,
Swing, Humanize and Song mode are `keep`: they belong to the patterns, so
choosing a kit leaves them (a project still restores them). Every parameter has a help line
(`ParamInfo::help`, under 40 characters, plain English); the kit shows it
in the LCD when the mouse rests on one of its own widgets (the Pattern and
Play buttons, Swing, Humanize and the master knobs). Since 0.6 every
control NIRUBEAT draws itself has a hover line too (`src/help.rs`, through
`Plugin::display_help`): the steps (what the right click does with the
chosen tool), the voice column (select, mute, the key, the tags), the
panel (a line per voice type, each knob's parameter help, the outputs),
the pattern tools, the VIEW buttons, every mixer strip item and every
item of the song view and the MIDI export. The voice panel and the voice column edit the voice rows through
`Shared::edit`, so the host records automation for them like any knob.

## Kits (factory presets)

Grouped by category in the menu. Each preset file still carries its
patterns in `data`, but since 0.7 choosing a kit loads only its sounds:
the patterns are in the PATTERNS view under the kit's name (KITS).
Patterns A to D (some up to H) are filled.
Levels are matched to about -17 to -22 dB RMS with peaks below -1.5 dBFS
on pattern A at 100 BPM; the add-on and heavy kits keep every filled
pattern at or below -1.5 dBFS.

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

The heavy kits of 0.6 (category Industrial Goth, after every other; each
plays six patterns with accents, flams and ratchets):

| Kit | Character | Pattern A at 100 BPM |
| --- | --- | --- |
| Steel Cathedral | Industrial goth on a grand scale: the clipped Steel kick, the gated Gothic snare, Hammer on girders, Heavy chains, Huge toms, Slam, Grit hats, Odaiko and a tam-tam. A groove, a 3-3-2 drive with a flam, a 32-step Laibach march (odaiko, snare rolls with ratchets), a gated tom fill, a half-time doom in eighths and a hammer and slam call-and-response (95 to 115 BPM) | -19.9 dB RMS, -5.4 dB peak |
| Black Factory | EBM and industrial dance: the distorted Rumble kick, Foundry snare layered with Slam, Grit hats on the offbeats, Hammer, Heavy chain, falling synth toms. A four on the floor, a gallop, a broken Skinny Puppy beat with ratchets and chance, a 32-step thrash run, a tom fill and a 1/32 factory press (110 to 128 BPM) | -18.8 dB RMS, -5.4 dB peak |
| Gothic Machine 1986 | A goth rock drum machine: punch kick, the gated Gothic snare, Huge toms, machine hats, a tambourine shaker and a rim crack. A driving 4/4, a gallop with sixteenth hats, a tom and rim figure, a tom fill with a flam, a half-time ballad and a punk-goth run (125 to 150 BPM) | -19.2 dB RMS, -2.6 dB peak |

The fat kits of 0.7 (categories Orchestral Industrial and Doom Goth, after
every other; each has seven or eight patterns with accents, flams and
ratchets; levels on pattern A at 100 BPM, every pattern peaks at or below
-2.5 dBFS):

| Kit | Character | Pattern A at 100 BPM |
| --- | --- | --- |
| Slaughter Hall | Orchestral martial industrial in the In Slaughter Natives spirit: the taiko Ensemble on the War Drum, a pair of Kettle timpani on the toms (F2 and B flat 2), the Doom kick as the great drum, a field snare (Doom, tuned up, more wires), Impact, Anvil and Heavy chains in a 5.5 s hall. A two-bar march, an anvil march, a timpani call, ensemble rolls, a triplet procession, impacts on every bar, a timpani and snare roll build-up, a ritual of anvil and chains (60 to 90 BPM) | -19.1 dB RMS, -3.7 dB peak |
| Black Basilica | A dark cathedral: the Cassa orchestral bass drum, the Doom kick and a dark Doom snare in an 8 s stone church, a tolling Bell, Floor toms, bones in the crypt, a thunder sheet. A procession, a dirge, bell and bass drum in eighths, toms, a triplet crawl, a fill, a sparse groove with chance (50 to 75 BPM) | -18.3 dB RMS, -3.7 dB peak |
| Velvet Doom | Gothic doom in the Type O Negative spirit: the huge natural Doom kick, the big wet Doom snare in a long room, deep Floor toms, swelling Crash, a ride on the open hat, a low Kettle under the riff. The half-time crawl, a two-bar riff, a floor tom groove, the stomp, a fill, 3/4, a double-time drive, a swell intro (60 to 80 BPM) | -19.0 dB RMS, -7.8 dB peak |
| Gated Cathedral 1985 | A heavy goth drum machine: the Layer kick, the gated Cannon snare, Huge toms, a struck Crash, machine hats, a clap. A driving 4/4, sixteenth hats, a tom groove, the gallop, a verse into a fill, half-time, a snare roll, crashes on the bar (110 to 140 BPM) | -18.0 dB RMS, -5.3 dB peak |

Their low crest (Velvet Doom pattern A: 11 dB from peak to RMS where
Gothic 1983 has 21) is the fatness: the kick and the snare carry body,
sub and room instead of a thin spike.

Patterns added in 0.6 to the add-on kits, in slots they left empty (their
released patterns are unchanged and guarded by `addon_fingerprints.txt`):
Bone Orchard F (5/4 in twenty steps, rattles and slit drums), Monolith F
(a 1/16T machine pulse against the odaiko, ratchets), Northern Fires F (7/8
in fourteen steps), Stone Circle E (thirteen steps, a 3-3-2-3-2 stone
figure), Iron Forge Rite F (anvil hammering that quickens into a ratchet),
Cold Cathedral 1984 F (a 3-3-2 gallop with synth toms), Neon Funeral F (a
triplet shuffle), Ambient Temple 1993 E (chance on nearly every stroke, so
each pass is new), Smoke Room Noir E (5/4 noir) and Tape Ghosts F (7/8
lofi). The 0.3.0 kits cannot gain patterns: their fingerprints cover every
filled pattern, so a new one would change the promise.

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
| Slaughter Hall / Black Basilica / Velvet Doom / Gated Cathedral 1985 pattern A | 2.6 / 1.9 / 2.2 / 1.9 % |
| Idle (host stopped) | 0.03 % |
| Editor: a frame while playing (step strip and lamps) | 0.1 ms |
| Editor: a frame after a step edit (one row) | 0.4 to 0.6 ms |
| Editor: snap's moving frame | 0.3 ms |
| Editor: a MIXER frame with all thirteen meters moving | 0.2 ms |
| Editor: a SONG frame while playing | 0.01 ms |

The CPU shares in `cost` are the test thread's own time on a CPU (from
`/proc/thread-self/schedstat`), so other work on the machine does not
count; the editor frame tests take the median frame.

How the views stay cheap: every display of the top area draws the whole
current content of the active view inside its rect, so overlapping
displays agree pixel for pixel. The column, the lamps and the rows tile
the area and change only with the view; each item that moves (a meter, a
fader, a knob, a button, a slot) has a small overlay display of its own
whose look is that item's state. A meter's overlay is the meter's own
whole-pixel rect and draws only the meter.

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
Since 0.6 (`tests_06.rs`): every add-on type and released add-on kit
pattern of 0.5 renders as before; the heavy types come after the 0.5 types
and have their character (Steel denser than Boom, at 44 Hz, its clang on
Click; Rumble's late low tail; Foundry's ringing sheet; the Gothic gate
held and shut, fuller than Plate; Slam's thud and clang; Huge held and
shut; Grit dense and bright; Hammer's thud and 410 Hz ring; Heavy's
cascade lower than Chain); the heavy kits use heavy types, play six
patterns with accents and ratchets and sit in their own category; the
add-on kits gained patterns only in empty slots; every control NIRUBEAT
draws (each step under each tool, the column, the strip, the VIEW
buttons, every voice's panel, the tools, every mixer and song item through
its tile and its overlay) has a help line under 40 characters; the panel
fits seven types and each button picks its type.
Since 0.5 (`tests_05.rs`): the note names cover exactly the keys that play
and name the voice each plays; every parameter has a short help line; the
appended rows keep the old table and default to Off; solo, mute and level
change only their own voices (measured on the extra outputs and the main
mix); the mixer's buttons, faders and knobs edit the right voice with the
mouse; the MIDI export is a valid file (parsed back: header, tempo,
markers, every note's tick, key and velocity, note offs, the file name, no
overwrite, all patterns, the song) and matches what the sequencer plays to
the sample; the song chain is off by default, plays the right patterns at
the right bars, follows a start in the middle and a host loop, keeps late
ratchets in their slot and falls back to the Pattern buttons when empty;
the SONG view edits the chain and the chain survives a save, and a 0.4
project loads with song mode off; the views' frame cost and that a moving
meter redraws one small display.

Since 0.7 (`tests_07.rs`): a new instance is empty and silent in Host
mode while MIDI plays; choosing a kit with the LCD's arrows changes the
sounds and keeps the patterns, the chain, Pattern, Play mode and Swing,
and a saved project still restores everything; the nine packs are
complete (eight slots, every lane as long as its pattern, modifiers only
after hits, odd meters odd); every kit's patterns are in the library as
its preset carries them; LOAD ALL replaces A to H and the groove and
changes no other parameter and not the chain; a letter fills only the
pattern shown; pattern files round-trip every step state, never
overwrite, list and load into another instance; the PATTERNS view pages,
loads and saves with the mouse and the LCD's text entry (Escape saves
nothing); the fat types are after the 0.6 types and have their character
(above); the fat kits use at least three fat types, a fat kick and snare,
seven or more patterns and new categories.

## Unfinished and limits

- Sounds were tuned by measurement and design, not by ear on this
  machine: a listening pass in REAPER is the most useful next step
  (especially Clap, Chain, Sheet and the Gong swell, and of the add-ons
  Thunder, Scrape, Steam, the Roll and the crackle amount).
- Adding types changed the number of entries of each Type choice. CLAP
  hosts and presets are unaffected (plain index, and presets store the
  name), but a VST3 host's normalised automation of a Type parameter
  recorded with 0.3.0 (or 0.5, for the voices that gained heavy types in
  0.6) now maps to different types.
- The heavy types and kits were tuned by measurement, not by ear: the
  amount of clipping on Steel and Rumble, the Gothic snare's gate and the
  Heavy chain's cascade want a listening pass in REAPER.
- Patterns E to H of most kits are empty.
- The File widget follows the selected voice through the loader thread,
  so it only updates while the plugin is active in the host.
- A sample voice is mono (stereo files are mixed down); Snap and Type do
  nothing for samples.
- A voice on an extra output loses its room send (clean separation); a
  per-output room is not there.
- Choosing a user preset made with the kit's SAVE button also leaves the
  patterns (presets are sounds since 0.7); grooves are saved and loaded in
  the PATTERNS view.
- Pattern files are listed by name; renaming or deleting them is done in
  the folder (OPEN FOLDER).
- The fat types and kits were tuned by measurement, not by ear: the Doom
  kick's beater and room, the Doom snare's hall, Cannon's gate, the
  ensemble's spread and the crash's swell want a listening pass in REAPER.
- Slaughter Hall pattern A costs 2.6 % of a core (the ensemble, two
  timpani, impacts and anvils all ring at once); the other fat kits 1.9 to
  2.2 %.
- Pattern edits (`Shared::data`) mark the project changed but have no
  host undo steps (the host only sees parameter edits).
- The last exported path shown in the SONG view is shared by every
  NIRUBEAT editor in the process.
- Song mode counts from the project start; a song that should start at a
  later bar needs empty slots (an empty pattern) in front.
- The MIDI export writes humanize as none and chance steps as they fall
  on the first pass.
- Not yet checked in REAPER by ear and eye: the MIDI file import, the
  note-name file and Build multichannel routing were written from REAPER's
  documented behaviour.
- Not yet checked with clap-validator and `xtask hosttest` (outside this
  folder's scope); the slug is already in `xtask` and `uninstall.sh`.
