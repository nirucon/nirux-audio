# Changelog

## 0.71.0 (2027-01-02, NIRUDAW 1.21.0)

NIRUDAW 1.21: NIRUDDS, an instrument for whole dungeon synth albums,
with NIRUOMEN's DUNGEON mode and the DUNGEON strip kits beside it; MIDI
takes that survive a crash, gapless MP3 and Ogg drops, STEM SPLIT, and
perf tools that refuse a verdict without real time (43 plugins).
Projects saved by 1.21 open in 1.20; what 1.20 does not know it ignores.

### NIRUDDS (new instrument)

- New instrument NIRUDDS (`nirudds`, CLAP and VST3, `io.github.nirucon.nirudds`):
  a dungeon synth ROMpler with sixteen parts on MIDI channels 1 to 16
  and an output per part. 153 voices in twelve categories (organ, choir,
  strings, brass, winds, plucked, keys, bells, drums, pads, atmos,
  heavy), rendered once from the suite's own engines into looped 16-bit
  multisamples and cached in `~/.cache/nirux-audio/nirudds/`; no vendor
  ROM samples. Per part: voice and layer, TVF, TVA, LFO, portamento,
  Poly/Mono/Legato, key range, insert EQ and drive, level, pan, sends,
  era, its own output.
- ERA engine: HOME KEYBOARD 85, ROMPLER 91, GM MODULE 95 and CLEAN (rate,
  word, interpolation, DAC filter, noise and output stage) per instance
  or per part.
- Master: HALL, CATHEDRAL, CAVERN and DUNGEON reverbs with freeze, BBD or
  digital chorus, tape delay, cassette (wow, flutter, hiss, saturation,
  generation loss), EQ, glue, limiter; the ATMOS part (wind, fire, rain,
  cave drip, deep earth); macros DARKNESS, AGE, SPACE and MOTION.
- MIDI modes CHANNELS, KEYBOARD (splits and layers from one keyboard) and
  SELECTED; program change, mod wheel, volume, pan, expression, sustain,
  CC 91 and 93 per part.
- Own sounds per part: SFZ, SoundFont 2 (a new reader), WAV (root and loop
  from `smpl`), FLAC, AIFF, Ogg, or a folder named by notes. Library
  folder `~/.local/share/nirux-audio/nirudds/samples`.
- Editor pages MAIN, PARTS (a page per part), FX and ERA, an LCD patch
  display, a voice list, and a small pixel scene that can be turned off.
- 59 factory presets: 32 performances and 26 voice presets, plus Init.
  The song kits and INIT follow NIRUOMEN's DUNGEON channel layout (melody
  1, chords 2, bass 3, drone 4, brass 5, second lead 6, drums on 10:
  war drums 35/36, snare 38, timpani 41/43, crash 49, gong 52).
- The NIRU CC0 dungeon pack (`~/Music/Instruments/CC0 Instruments/NIRU-CC0-*`)
  is linked into the NIRUDDS sample library, so the Own sample browser
  finds its SFZ files in Library.

### NIRUDAW

- NIRUDDS built in (43 plugins; it loads in the background, so renders
  with it run on one thread). PART OUTPUTS (A TRACK PER PART) in the
  track menu of a NIRUDDS track: an audio track per part that played,
  those parts off the main output (their To Main switch), one undo step.

### Dungeon synth companions

- **NIRUOMEN DUNGEON mode** (new `mode` parameter, OMEN by default and
  unchanged note for note): modal progressions of four chords (i VI VII i,
  i iv i VII, i VII VI VII ...), **Chord Voicing** (Thirds, Open fifths,
  Bare fifths; the fifths move in parallel and never sound a tritone) and
  three lanes: **Fanfare** (Call, Herald, Procession, Horn fifths or Any,
  on the chord, every 2 to 16 bars), **Double** (the melody in parallel
  fifths, fourths or octaves, or fifth and octave) and **Drums** on
  General MIDI keys, channel 10 (Procession, March, War, Timpani,
  Heartbeat, fills and rolls, a gong on the cycle). Default channels match
  a NIRUDDS performance: melody 1, chords 2, bass 3, pedal 4, fanfare 5,
  double 6, drums 10. 8 new presets (Torchlit Procession, Frozen Keep,
  Crypt Bordun, Banners at Dusk, War Drums Below, Hearth and Candle,
  Before the Storm, Abyss Throne). 18 parameters appended (ids 57 to 74);
  the editor grows a row. Gate: ids appended, golden lines for the new
  presets only.
- **STRIP KITS: DUNGEON SYNTH and DUNGEON WINTER**: organ, choir, strings,
  brass, lead, drone, drums and atmosphere into a bus with a cassette,
  their own big dark reverb (CRYPT The Abyss, FROST Frozen Glacier) and a
  murky delay, KIT EQ carving and balance targets, NIRUSMARTEQ roles keys,
  chant, pad, synth, drone, perc, texture and mix_bus with the DARK
  AMBIENT style. Kit parts may carry `words` of their own (ORGAN, KÖR,
  HORN, TIMPANI, WIND, NIRUDDS ...), tried before the roles; the roles of
  track names and the other kits are unchanged.

### Recording

- **MIDI take recovery**: the MIDI played into armed instrument tracks
  (notes, controllers, pitch bend, aftertouch, program changes) also goes
  to `recjournal/<take>.midi` in the project folder while recording, on
  the journal's thread. RECOVER n TAKES lists MIDI takes with their
  notes and places the clip the stop would have made (loop passes, FROM
  CURSOR, punch ranges and punches on the fly, RECORD QUANTIZE, MERGE and
  REPLACE); takes the project already has are not offered.

### Import

- **MP3 and Ogg Vorbis drops come in gapless**: the encoder delay and
  padding are taken away (the LAME/Xing Info header of an MP3, the
  granule positions of an Ogg file), so the audio starts on the sample it
  had (MP3s came in about 50 ms late before); an ID3v1 or APE tag no
  longer costs the last MP3 frame. Named from the title tag, a small
  LOSSY badge on the clip (clip field `ext.lossy`), stored as 32-bit
  float WAV like every import, the original untouched. One file dropped
  on a track is now decoded on the import thread too. Ogg Opus and M4A
  (AAC) are named as not supported.

### Stem split

- **STEM SPLIT** (PROCESS > STEMS on an audio clip, PROCESS SELECTION >
  STEMS, TOOLS > AUDIO, COMMANDS): a finished recording split into
  VOCALS, DRUMS, BASS and OTHER (MODEL 5 STEMS adds PIANO), added as
  audio tracks in a folder NAME STEMS under the track, time-aligned to
  the frame, the clip or selection muted (not deleted), one undo step.
  The stems add up to the recording exactly (OTHER is the rest). It runs
  on a worker thread at nice 19 with progress and CANCEL, never while
  recording (it will not start, and waits while a recording runs), in
  overlapping 12 s pieces; it refuses when the memory free is too little
  and asks for a selection. A 4 minute song at 48 kHz takes about 25 s
  with 8 threads on urdr (i7-11700K, busy with other builds), about a
  minute on one core; memory peaks at about 0.9 GB.
- The model is Spleeter's (Deezer Research, code and trained models
  MIT), run by NIRUDAW's own Rust code (the U-Nets, a tiled matrix
  product with AVX2/FMA when the CPU has it, the TensorFlow checkpoint
  reader; the same results as TensorFlow to a few millionths). It is not
  in the repository or the package: fetched once when asked for (146 MB
  for 4 stems, 183 MB for 5) from Deezer's GitHub release with curl,
  SHA-256 checked, into `~/.local/share/nirudaw/models/`
  (`$NIRUDAW_STEMS_DIR`), offline after that.
- `nirudaw stems [status|install 4|5|remove 4|5]` and `nirudaw stems
  split FILE [--model 4|5] [--out DIR] [--threads N]`.
- `tools/stems-ref.py`: TensorFlow's output of the nets for the tests
  (developers only).

### Perf tools

- **No real time, no verdict**: `nirudaw rtbench`, `nirudaw perf-gate` and
  `tools/reaper-compare.sh` print a loud WARNING, at the start and at the
  end, when the real-time priority limit is 0 (`ulimit -r`, as in a
  Tailscale SSH login), with the fix (`prlimit --pid $$ --rtprio=95`, with
  sudo when the hard limit is 0 too). The perf gate then says `perf gate:
  INVALID` and exits 3, and reaper-compare says `results: INVALID` and
  exits 3. All three warn when NIRUSCREENSAVER is running.
- **reaper-compare.sh**: `--anticipative` and `--rtbench-extra "ARGS"` (or
  `RTBENCH_EXTRA`) pass flags to NIRUDAW's engine runs; REAPER's files
  come from `REAL_HOME` (`--real-home`), by default the account's home,
  also when `HOME` is overridden; `--dry-run`. Test:
  `tests/reaper-compare.sh`.

### Studio mode (NIRUWM 0.61)

- The animated screensaver never starts while studio mode or the perf
  gate's real-time shield is on: a plain blank instead (it raised the
  worst audio blocks on studio). `[studio] screensaver = true` in NIRUWM
  brings the old behaviour back.

### Fixes

- **NIRUSMARTEQ**: LEARN, the role and style pickers, the band list and
  the curve handles took no click and showed no hover in the editor (the
  knobs and the preset list worked). The displays looked the point up as
  if it were absolute, but the editor gives it relative to the display.
  A learn thread made again over the same state also keeps its wake-up
  now (an old instance's end no longer removes the new one's).
- **PART OUTPUTS names the tracks after what the parts play**: ORGAN,
  CHOIR, STRINGS, BRASS, FLUTE, HARP, HARPSICHORD, KEYS, BELLS, WAR DRUMS,
  TIMPANI, DRONE, PAD, BASS or ATMOS from the part's voice (the HEAVY bank
  by each voice), a part playing its own sample by the file name, a
  second one of a kind ORGAN 2; so the DUNGEON SYNTH and DUNGEON WINTER
  strip kits find every part track (tested for every voice).
- **NIRUDDS reads a pack's `pack.toml`**: beside an SFZ, a WAV or in a
  sample folder, its `release_ms` (the release after note off, still
  scaled by the part's Release) and `gain_db` (one gain for the pack) are
  used, as the NIRU CC0 packs and the NIRU instrument pack format write
  them. Without one a sample plays as before.
- **A MIDI take recorded from a bar line starts on that bar**: the
  output latency moved the cursor back with the notes, so a take from
  the cursor (or from a start on a bar line) got a clip one bar early;
  the notes were right. Only new takes (and recovered ones) change;
  clips in saved projects stay as they are.

## 0.70.0 (2027-01-02, NIRUDAW 1.20.0)

NIRUDAW 1.20: takes that survive a crash, recording without a click,
four references with COMPARE, LISTEN modes in the monitor section,
STRIP KITS and the new NIRUSMARTEQ (42 plugins). Projects saved by 1.20
open in 1.19; what 1.19 does not know it ignores.

### Recording

- **Take recovery**: a record journal (`recjournal.json` in the project
  folder, written on a thread of its own when a recording starts,
  begins, loops and stops) lets a take survive an engine that stops in it or
  before the next save. The next open offers RECOVER n TAKES (RECOVER
  ALL, RECOVER CHOSEN, DISCARD, LATER): the takes go where they were
  recorded, one undo step, headers a crash left short repaired.
- **Second copy while recording** (Settings, the device; settings.json
  `second_copy`, off by default): every take is also written to a folder
  on another disk, byte for byte, by a thread of its own (a slow disk
  never holds the take up); a failing copy is said once and never stops
  the take.
- **FREE TIME recording** (RECORD > FREE TIME RECORDING, Settings, TIME,
  Record mode; project field `click.free_time`, `click.free_guide`; off
  by default): no click and no count-in; after a take on the guide track
  TEMPO FROM PLAYING opens with PREVIEW (a click on the map found), KEEP
  (the map, and FREE TIME off in the same undo step) and DISCARD.
  TEMPO FROM PLAYING has PREVIEW and A/B (`Space`, `A`) in general now.

### References

- **Four reference slots** per project (optional project field
  `references`), each loudness-matched on its own;
  `Ctrl+Alt+Shift+R` goes to the next, the REF chip says which
  (`REF 2/3`) and its right click opens the REF menu (slots, library,
  loop region, COMPARE, TAKE OUT).
- **Loop region per reference**, set by dragging on its overview in
  COMPARE: it plays from the region's start where the song started
  playing, independent of the song position.
- **COMPARE** (`Ctrl+Alt+Shift+C`): mix and reference spectrum overlaid
  (1/6 octave, smoothed, level-aligned), width, low width, correlation,
  crest, loudness range and loudness side by side, with words where they
  differ. The mix is measured from a tap of the master read off the
  audio thread, only while COMPARE is open.
- **Personal reference library** in `<config>/references/` (songs plus
  `library.json` with their loop regions); projects name its songs
  `library:<file>`, so they resolve on every computer NIRUVAULT syncs.

### Monitor

- **LISTEN** chip in the Mix header (menu; `Alt+L` next mode,
  `Alt+Shift+L` or a right click off): SIDE (L minus R), LEFT, RIGHT,
  L-R SWAP, band solo LOW / MID / HIGH (Linkwitz-Riley at 150 Hz and
  2.5 kHz, settable in the menu, kept per device as `xover` in
  devices.json), EARBUDS, LAPTOP and CAR approximations, headphone
  CROSSFEED (Bauer, bs2b 700 Hz / 4.5 dB). Speakers only, never an
  export; fades on change; nothing runs while it is off.

### Strip kits

- **STRIP KIT...** in the track menu opens STRIP KITS: matched strips
  for the picked tracks, a folder's tracks or every track, applied as
  one undo step with the routing they need (a new DRUMS, GUITARS,
  VOCALS or BASS folder for a bus part nothing matched, tracks routed
  in) and shared returns made when missing (DRUM ROOM, a genre's VERB
  and DLY). Track names are read in English and Swedish (KICK, SNR,
  VIRVEL, GTR L, VÄNSTER, VOX, SÅNG, KÖR, SKRIK, BAS ...) into a confirm
  list you can change row by row; unmatched tracks stay untouched.
- Group kits DRUMS, GUITAR PACK, VOCALS and BASS; genre band kits DOOM,
  BLACK METAL, DEATH/DOOM, POST-BLACK, DARK AMBIENT (with death
  industrial), PAGAN/RITUAL and AMBIENT, each with a KIT EQ that carves
  room (guitars leave the low end to the bass, the bass dips under the
  kick's sub, a presence pocket for the vocal) and genre returns.
- Whole-kit A/B at matched loudness (`Ctrl+B`), BALANCE (fader moves
  toward the genre's balance while the song plays, ACCEPT as one undo
  step), SAVE KIT to `~/.config/nirudaw/kits/NAME.json` (self
  contained; listed by `nirudaw library` for NIRUVAULT).
- Each kit part names a NIRUSMARTEQ role and style (`smarteq` in the
  kit file), and APPLY puts NIRUSMARTEQ first in each part's chain
  (after an amp, before the KIT EQ) with that role and the kit's genre as
  its style (DEATH/DOOM uses DOOM / DEATH-DOOM), NEUTRAL with every band
  off until you press LEARN (SMART EQ in the panel turns it off).
- A render test checks every factory kit part and bus: no clipping,
  never silent, a sane level, the same bits every time.

### NIRUSMARTEQ (new plugin)

- **NIRUSMARTEQ 0.70** (CLAP, VST3, and in NIRUDAW): an EQ that listens.
  ROLE (25: vocal, scream, chant, vocal bus, guitar, guitar lead, guitar
  bus, acoustic, bass, kick, snare, toms, overheads, room, drum bus,
  frame drum, keys, synth, pad, drone, texture, mix bus, perc, narration,
  bass bus) and STYLE
  (neutral, black metal, doom / death-doom, post-black, dark ambient /
  death industrial, ambient, pagan / ritual, own) choose a target curve;
  LEARN listens 15 s off the audio thread (the audio thread only copies
  into a lock-free ring while listening) and proposes at most six bands
  with a reason each. AMOUNT, per-band switches, level matched A/B,
  KEEP (a plain static EQ), SAVE STYLE (own styles in
  `~/.config/nirux-audio/nirusmarteq/styles/`), TO NIRUEQ (a NIRUEQ user
  preset), fifteen presets per role and genre. The role and style ids
  are stable for STRIP KITS and other code (`nirusmarteq::api`).
- NIRUEQ's filter sections moved to `niruaudio::dsp::sos` (shared with
  NIRUSMARTEQ); NIRUEQ sounds the same.
- Three more roles for STRIP KITS, appended (the ids stay stable):
  PERC (shakers, rattles, jingles and bells, no ringing cuts), NARRATION
  (spoken word) and BASS BUS. DEATH/DOOM is the DOOM / DEATH-DOOM style
  (`death_doom` is its alias; the two are mixed alike, see NOTES.md).

### Library

- `nirudaw library` also lists the strip kits, NIRUSMARTEQ's own styles
  and the reference songs. NIRUVAULT 0.3.2 keeps them the same on every
  computer (the reference songs as a library of their own, any size); a
  project's `recjournal.json` and `second_copy` stay on each computer.

## 0.69.0 (2027-01-02, NIRUDAW 1.19.0)

NIRUDAW 1.19: the load of every plugin, a console with its returns at
hand, the editing tools known from REAPER and SWS, one Export panel for
every file and release, and your own instruments sampled into packs.

### Mixer

- **Per-plugin CPU**, timed only while Mix or the CPU popover is shown
  (no clock reads otherwise): a load bar on every insert chip in every
  look, a tip with the share of the block, PDC and AHEAD or LIVE, and the
  popover lists the five heaviest plugins with a FREEZE hint for a heavy
  live one. `rtbench --no-plugin-times` measures the timing's cost.
- **MIX per insert** (0 to 100 %, chip menu or `Alt` + wheel): the dry
  path is delayed by the slot's latency and the blend glides; nothing
  extra runs at 100 %. Saved as the optional project field `fx_mix`.
- **Role plates** FOLDER, RETURN, GROUP and VCA in DEFAULT, COMPACT and
  CONSOLE, a send count on returns, senders and targets lit on hover; a
  **RETURNS** section right of the master in CONSOLE, or plate only
  (Settings > TIME, `returns_plate`, synced with the library by NIRUVAULT 0.3.1).
- **ROUTING** page in Mix (`Ctrl+Alt+X`): tracks against returns, busses
  and cue mixes; click, drag, right click PRE/POST, double-click removes,
  `Alt` + click sets the output.
- **Picked tracks act together**: fader (relative dB), pan, mute, solo
  and arm, `Alt` for one; SEND n TRACKS TO > NEW RETURN (NIRUVERB) or a
  return there is.

### Editing and workflow

- **NOTES** (`Ctrl+Alt+N`): the project's, the selected track's and the
  selected clip's notes, typed over several lines; typing one note is one
  undo step. A note mark on track headers and clips shows the note on
  hover; COMMANDS finds notes by their words; the project's note goes
  into the RPP export as REAPER's Project Notes.
- **Markers**: `Shift+M` drops a marker at the play position and opens
  its name, `Alt+Left`/`Alt+Right` step to the previous and next marker.
  MARKERS (`Ctrl+Alt+M`, was GOOD MOMENTS) lists markers, parts, songs
  and good moments in time order: jump, rename (`F2`), colour, delete.
  `editx::marker_spans` gives the spans between markers; Export's
  MARKERS range uses them (GOOD moments left out).
- **RIPPLE** chip (OFF, TRACK, ALL; `Alt+P`): a delete, move or trim of a
  clip's end moves the later clips of the track (and its edit group), or
  with ALL everything later: clips, automation, markers, parts, songs,
  lyrics, loop, punch, tempo and meter. One undo step each.
- **Razor edits**: `Ctrl` + drag also over MIDI clips and open
  automation lanes, `Ctrl+Shift` + drag adds ranges; drag a lit range to
  move what is in it (`Alt` copies), `Delete` removes it; the range menu
  has DELETE WHAT IS IN THE RANGE.
- **LOCK** for clips and tracks (clip and track menus, `Ctrl+L`, a
  padlock): moves, trims, nudges, splits, deletes, razor edits and ripple
  refuse locked material and say why.
- **COLOUR RULES** (Settings > TRACKS): new and renamed tracks get a
  colour from their name (KICK, SNARE, OH, ROOM, DRUM, TOM to BLOOD; GTR,
  GUIT, DI to RUST; BASS to NAVY; VOC, VOX to BONE; SYNTH, DRONE, PAD to
  PLUM; SHAMAN, PERC, FRAME to MOSS), APPLY TO ALL NOW; a colour picked
  by hand is never changed.
- **ACTION CHAINS** (Settings > KEYS > ACTION CHAINS): steps from
  COMMANDS run from one key or MIDI control, or one step per press with
  CYCLE; NEW VOCAL TAKE is built in. Kept in `action-chains.json`, synced
  with the library by NIRUVAULT 0.3.1.
- **Layouts**: VIEW 1 to 4 (`Shift+F5` to `F8`) also keep the main view,
  the Mix look, the detached windows and their places, the open panel and
  the Edit split; the SIZE menu has a LAYOUTS heading.
- The manual has a section on mix versions (A, B, C).

### Export, mastering and loudness

- **One Export panel for every export.** RANGE (keys 1 to 7): PROJECT,
  SELECTION, LOOP, SONGS, PARTS, **MARKERS** (a file from each marker to
  the next) and **SIDES** (the songs on the sides of a 12", 10", 7" or a
  C46, C60 or C90 tape, a file per side, with warnings for long sides,
  odd record sides and more than one tape). SOURCE: MIX, **PICKED
  TRACKS** (one submix, through the master, with effects or dry),
  STEMS (optionally **through the master**), **BUS STEMS** (busses and
  returns only) and **EACH CLIP**. EXPORT TRACK... and EXPORT CLIP...
  open the panel set for the track or the clips instead of their own
  menus. Ctrl+E chooses from what is selected: a time selection, the
  selected clips (each clip on its own when they share a track), the
  songs, else the project with TAIL AUTO.
- **The summary sentence** above EXPORT says what will be written (files,
  range, source, format, level, tail, length in all); `nirudaw export`
  prints it too.
- **Genre levels**: AMBIENT -14, PAGAN -13, INDUSTRIAL -11, DOOM -10.5
  and BLACK -10 LUFS, all -1 dBTP, with master presets of the same names
  (DARK AMBIENT -14, PAGAN ACOUSTIC -13, DEATH INDUSTRIAL -11, DOOM
  DEATH-DOOM -10.5, BLACK METAL -10) built on NIRUMASTER's genre presets.
- **Deliverables**: BANDCAMP, STREAMING (how loud Spotify, YouTube,
  Tidal, Amazon, Deezer, Apple Music and SoundCloud play it), **MP3 320**
  (was DEMO), CD (at most -0.3 dBTP; with songs also the album as one
  WAV with a CUE sheet with CD-TEXT and ISRCs, and a DDP image),
  **VINYL** (1.75 LU under, bass mono below 150 Hz, sibilance tamed, a
  file per side), **TAPE** (2.5 LU under, a gentle top, sides A and B, a
  mono check) and **ALL** (every one, a folder each).
- **ONE FILE + CUE**: SONGS can also write the album as one continuous
  file with a CUE sheet.
- **RELEASE INFO** tab: artist, album, year, genre, UPC/EAN, cover and
  comment, and per song title, ISRC and pregap; written as BWF bext,
  LIST/INFO and axml (WAV), Vorbis comments and PICTURE (FLAC) and
  ID3v2.3 with APIC (MP3). Invalid ISRCs and UPCs are named and left
  out. A `cover.jpg` or `cover.png` in the project folder is used when
  no cover is set.
- **QUEUE** tab: ADD TO QUEUE keeps an export as a named recipe in the
  project; RUN, RUN ALL, REMOVE and the built-in ALL DELIVERABLES.
  `nirudaw export DIR --queue` runs it, `--recipe NAME` one recipe.
- **RELEASE CHECK** also says the dynamics left (PLR, LRA) and warns
  when a master is too flat for its genre.
- **Loudness tools**: next to NORMALIZE (the peak to -1 dBFS) the clip
  menu has LOUDNESS >: NORMALIZE TO -14, -18 or -23 LUFS, or MATCH
  SELECTED (every clip as loud as the first), as clip gain in one undo
  step, with a note when a clip then peaks over 0 dBFS. ANALYSE LOUDNESS
  for clips (the same submenu), a track (track menu, RENDER submenu) and the
  mix over a range (Export panel): LUFS-I, S-max, M-max, LRA and true
  peak.
- `nirudaw export` flags: `--bundle mp3|vinyl|tape|all`, `--genre`,
  `--markers`, `--sides`, `--album-file`, `--picked`, `--sound`,
  `--only`, `--bus-stems`, `--stems-master`, `--each-clip`, `--queue`,
  `--recipe`.

### Sample my instrument, media explorer, spectrum

- **SAMPLE MY INSTRUMENT** (NIRUSAMPLE's new INSTRUMENT page, and an
  audio track's menu in NIRUDAW): a guided recording of a real instrument
  into a NIRU-INST pack. PERCUSSION (zones CENTER, EDGE, RIM, RUB, MUTED
  or your own), PITCHED (a note range and step, SUSTAINS) or DRONE /
  TEXTURE, 1 to 5 velocity layers and round robins, a progress grid with
  what to play next, REDO for one cell, NEW and RESUME. Hits are found as
  they come (a streaming onset detector with a pre-emphasised second
  track, so a roll on a ringing drum is separate hits), trimmed 2 ms
  before the attack, ended at the noise floor with a fade, levelled as
  one pack (the layers keep their distance), named by their real pitch,
  looped without a click (drones, sustains) and optionally denoised.
  MAKE PACK writes 24-bit 48 kHz WAV with `pack.toml` (new optional
  `kind` and `zones`) and an SFZ for percussion into the instrument home,
  checks it and loads it in MULTI; in NIRUDAW a NIRUSAMPLE track plays it
  (`ToEngine::PackTrack`, one undo step). NIRUDAW records through the
  engine on the track and reads the take after STOP. The raw recording
  and the session stay in `~/.local/share/nirux-audio/own-instruments/`.
- **Autosampling hardware** (INSTRUMENT page, HARDWARE (MIDI)): notes and
  velocities over a virtual ALSA port (`NIRUSAMPLE:autosample`, connected
  to the chosen output; `niruio::midi::VirtualKeys::connect_to`), the
  latency measured per note and taken out, All Notes Off at the end.
- NIRUSAMPLE can record from any PipeWire audio input
  (`capture::Target::Source`, RECORD FROM on the INSTRUMENT page).
- **Media explorer** in NIRUDAW's sample panel: search by name and
  folder below the tab (a background walk), LENGTH, BPM and KEY columns
  from a background index kept in `~/.cache/nirux-audio/
  nirudaw-media-index.tsv` (checked against size and time; the name's
  tempo and key first), stars and a STARS list
  (`~/.config/nirudaw/media-stars.txt`, synced with the library by
  NIRUVAULT 0.3.1; `nirudaw library` names it), the preview's volume (VOL, live
  through `ToEngine::PreviewLevel`), SYNC (a loop stretched to the
  project's tempo, looped, from the next bar while playing) and THRU
  (through the selected track's effects). New `ToEngine::AuditionWith`
  and `Cmd::PreviewOpts`; the audio thread fills the preview's slice
  once per block into preallocated buffers (no allocation).
- **SPECTRUM** in Edit's audio header: the clip as a spectrogram (log
  frequency, 96 dB), made by a worker at three levels of detail (256,
  1024 and 4096 frames a column), drawn at the level the zoom needs, kept
  in memory (96 MB) and in `~/.cache/nirux-audio/nirudaw-spectra/`.

### Library and projects

- The user library (`nirudaw library`) also names the media explorer's
  stars; with NIRUVAULT 0.3.1 the action chains, the stars and the desk
  keys `returns_plate`, `ripple` and `colour_rules` are the same on every
  computer.
- Projects: every new field is optional and left out when unused: `notes`,
  `lock`, `color_set` on tracks, `notes` and `lock` on clips, `layout` on
  views, `fx_mix` (insert MIX) and `release` (release info and the export
  queue). A 1.19 project without them opens in 1.18 unchanged; 1.18
  ignores them when present (and drops them if it saves the project, an
  insert then plays at 100 %).

## 0.68.0 (2027-01-01, NIRUDAW 1.18.0)

### Anticipative rendering

- **Anticipative rendering (off by default).** Tracks
  nothing live reaches (not armed, not monitored, no live MIDI, not a bus,
  no key input, follower or hardware insert) can be rendered up to their
  fader about 200 ms ahead of the playhead by a producer thread and its
  helpers; the audio thread copies them from a ring and runs the fader,
  pan, automation, meters, sends and the mix at play time. Live tracks
  keep their latency, mix edits act at once, plugin edits are heard
  within 30 ms while editing, and a track armed while playing moves to
  the live side at a chunk with no seam. An empty ring makes the audio
  thread render the chunk itself (counted); bounce and export are
  unchanged. Opt in with `"anticipative": true` in `settings.json` or
  `NIRUDAW_ANTICIPATIVE=1`; `render_ahead_ms` and `ahead_threads` tune it.
  Rendered ahead, a project nulls with the engine without it at 64, 128
  and 480 frames, across a loop, and with inline fallbacks.
- **`rtbench --anticipative` and `perf-gate --anticipative`** run the
  engine with it and report `ahead_underruns`, `inline_fallbacks`,
  resyncs, primings, the shallowest depth and the renderer's CPU;
  `gate/perf-gate.txt` fails a run with any `ahead_underruns`.
- Measured with `rtbench --jack` at 128 frames (40 tracks, 8 armed
  inputs recording, 20 seconds): on othala in the balanced power profile,
  quiet, about 200 dropouts without it and none with it (slowest 0.1 %
  of blocks 22 to 25 % of the block against about 90 %); with the busy
  desktop none either way, slowest 0.1 % 43 to 48 % against 59 to 61 %.
  On studio against REAPER 7.82 with the same project
  (`tools/reaper-compare.sh`, busy desktop, 128 frames): NIRUDAW none,
  REAPER 4. No run on either host had an `ahead_underruns` or an inline
  fallback. Bounce, export and the engine with it off are unchanged
  (start, play, record and quit checked on both hosts).

## 0.67.0 (2027-01-01, NIRUDAW 1.17.0)

### Mix, session and drums

- Mix: folder channels (DRUM FOLDER, KEYS FOLDER) have a tint and a
  FOLDER tag in their colour in DEFAULT, COMPACT and CONSOLE, and show
  their name without the trailing "FOLDER". Names shrink before they are
  cut; the pointer on a name shows it whole (in CONSOLE in the tape's
  tooltip).
- Mix: a peak and average meter with a peak hold by every fader, and a
  clip mark that stays until the meter is clicked (Shift: every meter).
  The average is the mean power of the engine's meter readings over
  300 ms, worked out in the window (no new work on the audio thread).
  Measured with 26 channels: 0.27 ms of a 2.2 ms overlay frame in
  DEFAULT, 0.23 ms of 3.6 ms in CONSOLE.
- MIX LEVEL: with no master effect on and the master over -12 LUFS
  integrated or -3 dBTP, the Mix header says how much to lower the
  channels ("lower the channels by about 7 dB; master later" for
  I -8.7 LUFS, TP -1.0). GAIN STAGE sets every channel's trim for an
  average near -18 dBFS as one undo step; the cross hides the hint for
  the project. Also in TOOLS > MIX and COMMANDS.
- Named mix versions A, B, C in the Mix header: store, hear (one undo
  step), name, note, clear. Export renders every version to its own
  file (ALL MIX VERSIONS, `nirudaw export DIR --versions all|A,C`);
  `nirudaw ctl store-mix` and `recall-mix`. Kept in the project's new
  optional `mixing` field; older projects load unchanged.
- The SESSION line in the status bar: what is left (ARM, RECORD, COMP,
  TUNE, EDIT, MIX, MASTER) read from the project; a click goes to the
  view, a right click marks a step done. Settings > TIME: SESSION LINE.
- LOADING: while a project opens, a card in the middle of the window
  with the project's name, what loads now and a thin bar (filled where
  the total is known: the plugins n of N, a kit's samples; a calm moving
  light where not). Play and record wait until it is ready and then
  start; the card fades out; what failed is listed instead of stopping
  the load. The engine tells the plugins and audio files as it makes
  them (`FromEngine::Loading`, at most about 20 a second, nothing on the
  audio thread) and then waits for the plugins' own background loads:
  `Shared::set_loading` / `end_loading` (niruaudio), told by NIRUDRUMS
  (its samples counted) and NIRUSAMPLE.
- BAKE ALL DRUMS and UNBAKE ALL (track menu of drum tracks, TOOLS >
  TRACKS, COMMANDS, `nirudaw ctl bake-drums [dry]`, `unbake-all`), one
  undo step each. Deleting a baked track whose source is muted and hidden
  asks to restore the source (the default) or keep it hidden.
- KIT OUTPUTS: a NIRUDRUMS 1.x kit gets tracks only for the outputs its
  notes and kit map use; SHOW ALL OUTPUTS adds the rest. 2.0 packs keep
  their output list.
- The track menu leaves out rows that would do nothing (DUPLICATE
  WITHOUT CLIPS and RENDER / EXPORT without clips, SPLIT CLIPS without
  drum clips, drum rows without drums).
- FIT TO KIT is no longer automatic: after a kit change that leaves
  notes silent the status line asks "N notes have no sound in this kit:
  FIT TO KIT?"; the FIT TO KIT? chip runs it as its own undo step, a
  right click dismisses it. LIMB CHECK stays saved per track (1.16).

### Library sync

- The user library on every computer: with NIRUVAULT 0.3 the strip
  presets, track and project templates, DRUMMER phrases, quantize presets,
  saved kits and plugin presets, ASSIST recipes, keys and desk settings are
  kept the same on every computer (NIRUVAULT does the syncing; the
  audio device, buffers, I/O, MIDI hardware and window places stay per
  computer). At its start NIRUDAW asks NIRUVAULT to put waiting changes in
  place before it reads its settings (`niruvault library apply`, at most
  3 seconds; `NIRUDAW_NIRUVAULT=none` skips it).
- `nirudaw library [--json]`: where the user library is on this computer.

### Editor

- Saved means saved: a plugin whose state only differs in derived lines
  (its version after an update, NIRUDRUMS' used outputs after a kit
  loads) no longer marks the project changed or adds a "Settings of"
  undo step. Opening an older project and saving it stays SAVED with no
  `*` in the title. A plugin edit made less than 0.7 s before a save is
  saved with it instead of arriving after it.
- A clip named after its track that is copied, pasted or moved to another
  track takes that track's name ("SAMPLE T1" pasted on SNARE becomes
  "SNARE T1"). Clips named before keep their names.
- A looped clip shows its repeats in the editor, dimmed, with "LOOP 2 OF
  4" over each (lit while playing). A click on a repeat scrolls back to
  the source, where an edit changes every repeat. The track's other MIDI
  clips in view show dimmed, and a click opens one.
- The hint line keeps whole parts and ends with "? all keys" when the
  window is narrow, instead of being cut mid-word.
- The MIDI and drum editor's header buttons stand in four labelled
  groups: VIEW, WRITE, GRID and PLAY. A toggle that is on is filled with
  the accent colour (text contrast at least 4.5:1 in every NIRUX theme,
  Jussi included). A narrow Edit puts the groups on two rows.
- ROWS: USED / ROWS: ALL is one state button (was USED ROWS).
- A few drum rows fill the height: up to 72 pixels each for up to eight
  rows, 96 for four or fewer.
- VEL HUMAN (the new default for new hits): drawn hits and DRUMMER
  parts get a player's velocities by drum and place in the bar,
  the same each time for the same clip. Existing notes never change. A
  click on VEL switches to a fixed velocity (VEL 100). Step input keeps
  the velocities you play. A track played with FEEL gets plain
  velocities, so FEEL does not shape them twice.
- Drum rows say the drum (KICK, SNARE, HAT CLOSED) from DRUMMER's kit
  map or General MIDI instead of a note name; the note and its number
  are small beside it. The piano roll keeps note names.
- The Record split: a clip that opens in the Edit pane gives it the keys,
  and the strip says KEYS: EDIT with an accent line. Escape gives the
  keys back to the arrange; a second Escape closes the pane.

### Performance, sample rate and shielding

- **NIRUDAW records at 128 frames without dropouts on studio.** Three
  things in the worker switch put a heavy project on one thread for a
  block now and then, and one thread's block was longer than PipeWire
  gives a client (about 75 % of the block). Measured on studio (i5-8500,
  6 cores, UMC1820) with `rtbench --jack`, 40 tracks and 8 armed inputs
  at 128 frames: 12 dropouts in 20 seconds, the slowest 0.1 % at 76 % of
  the block, became none at 21 % (worst block 28 %); with the busy
  desktop 23 dropouts and a worst block of 127 % became none and 43 %.
  1.16.1 and 1.16.2 had it too; the pinning of 1.16.2 did not cause it.
  - The once-a-second probe on one thread (whether the workers are
    still worth it) is only tried while one thread's time is under the
    point where the workers come in (`probe_max`, the same as `par_on`),
    instead of under 70 %: on studio the probe was a 76 % block.
  - A heavy block at a small buffer now also lifts the estimate of one
    thread's time. Switched on by the first heavy block while the
    average was still low, the estimate stayed low on the workers (it
    only falls there), the workers went off when the 10 seconds of hold
    ran out and one thread took the next heavy block: one dropout every
    10 seconds.
  - A worker that looks held up no longer turns the workers off for 10
    seconds while the audio thread is kept off every worker's core (the
    usual case since 1.16.2): no inversion is possible there, and on
    studio the stalls seen there were the machine, at the price of 209
    dropouts in 20 seconds. Where the audio thread may share a core with
    a worker (1.16.1's quit hang) the switch still turns them off; waits
    stay bounded.
- **`rtbench` counts probes, stalls and one-thread slices**: `probes`
  (single-thread probe slices), `stalls` (workers seen held up) and
  `solo` (heavy blocks run on one thread while the workers exist, by
  reason) in the text and the JSON.
- **`gate/perf-gate.txt` per host class**: keys may start with `smt:` or
  `nosmt:` (two threads per core or one; the report names the class).
  The plain client must stay under 50 % (p99) and 60 % (p99.9) of the
  block with no dropout, the engine's heavy project under 40 % and 50 %
  on `nosmt` (studio measured 29 % and 35 % with the busy desktop) and
  50 % and 65 % on `smt` (othala 40 % and 51 %), a third tighter at
  256. The old 85 % let studio's probe blocks (76 %) through. A test
  checks that the built-in limits pass the measured hosts and catch the
  probe (1.16.2) and a late worker join (0.15.93).
- **`tools/reaper-compare.sh`: NIRUDAW against the real REAPER.** The
  same workload in both (40 looped tracks and 8 armed inputs recording
  and monitoring, NIRUSTRIP, NIRURIG, NIRUCOMP, NIRUEQ, NIRUTAPE,
  NIRUVERB and NIRUDELAY as CLAP plugins), the REAPER project built by a
  ReaScript (`tools/reaper-bench.lua`) in a private copy of the REAPER
  folder in a private Xvfb, played and recorded through PipeWire's JACK
  at 128 and 256 frames, with and without the busy desktop and the
  shield. It counts PipeWire's errors for each client (`pw-top`) and the
  driver, REAPER's own xruns and NIRUDAW's misses, checks after every
  run that PipeWire's graph still cycles (and clears a forced quantum
  left behind), and skips REAPER where it is not installed. `nirudaw
  perf-gate --child-calibrate` prints the plain client's calibration for
  it.
- **The pool's timing tests hold under a loaded machine.** The held-up
  worker and stall tests only judge rounds where the test's own threads
  were not taken off the CPU (a round that was is tried again, up to 40
  times, and reported as not checked if none was clean), so they keep
  their limits and no longer fail on a busy build host.

- **NIRUDAW never plays audio out of time at another sample rate.** A
  player with a 44.1 kHz file had switched PipeWire's graph to 44.1 kHz,
  NIRUDAW opened at it ("Scarlett 4i4 USB Pro 44.1 kHz 128") with a
  48 kHz project, and its audio clips played slower than the MIDI
  tracks: the guitars drifted against the drums. Now under JACK the
  engine asks for the project's rate (`PIPEWIRE_RATE`, the client's
  `node.rate`) and, while studio mode is on, names it when it holds the
  buffer (`NIRUX_BUFFER_RATE`; NIRUWM 0.60 forces PipeWire's rate to it
  and gives it back at quit). A device whose rate changes under the
  engine opens again. When the sound card still runs at another rate,
  PLAY refuses while the project has audio and RECORD while an audio
  track is armed, with "The sound card runs at 44.1 kHz, the project is
  48 kHz. Stop other players or press FIX RATE." (a MIDI-only project
  plays: its notes are in beats). FIX RATE (TOOLS and COMMANDS, `nirudaw
  ctl fix-rate`) forces the project's rate through studio mode, or by
  itself until NIRUDAW quits when studio mode is off, or opens ALSA at
  it, and opens the device again. The CPU popover and the status line
  say it, and `nirux audio check` reports it (`rate_off` in the status).
- **Perf runs leave PipeWire running.** A perf run on othala left its
  graph stuck (the Scarlett's driver ran no cycles, no program had
  sound). After a `--jack` run `nirudaw perf-gate` now plays a second of
  silence and looks at `pw-top`; a stuck graph is restarted (NIRUX's
  `fixaudio`, else the systemd user services), looked at again and
  reported loudly, and one that stays stuck fails the gate. The engine
  tests on a real PipeWire check the same (`NIRUDAW_NO_GRAPH_CHECK=1`
  skips it). New `pwgraph` module with unit tests.
- **`nirudaw perf-gate`: the real-time release gate.** It runs the real
  audio path (`rtbench`, 40 tracks and 8 armed inputs recording) and a
  plain one-thread JACK client with fixed DSP (how REAPER or any program
  on PipeWire's JACK looks to the system) at 128 frames (recording) and
  256 (mixing), with a synthetic desktop load beside them: a separate
  normal-class process with one thread per CPU in bursts of random
  memory traffic through 64 MB, page-fault storms and, with `--io`,
  file writes. It reports the callback's p50, p99, p99.9 and max, the
  callbacks longer than the block and the dropouts (deadline misses or
  the device's xruns), compares them with `gate/perf-gate.txt` and
  exits 0 (pass) or 1 (fail); `--json` writes everything. `--jack`
  plays through PipeWire's JACK at exactly the size asked for,
  `--baseline` also runs without the load and `--shield` lowers the
  load with NIRUWM 0.60's studio mode shield (`niructl studio shield`),
  for this run's processes only. Measured with the load (20 s runs,
  PipeWire's JACK): othala (Scarlett 4i4, 6 cores / 12 threads) went
  from 35 dropouts in two rounds to 9 with the shield, the plain client
  from 18 to 0 (at 256 frames its slowest 0.1 % went from 132 and 109 %
  of the block to 40 %); studio (UMC1820, 6 cores without SMT) was unchanged, and its
  engine drops out at 128 frames without any load too (the slowest
  0.1 % of blocks at 75 %, 12 dropouts in 20 s, the plain client none).
- `rtbench --jack` is silent: the outputs are zeroed after the engine
  ran, so a benchmark never plays through the speakers.
- NIRUDAW started from a program the shield lowered (a terminal, the
  launcher) takes every CPU and a normal priority back at start
  (`$XDG_RUNTIME_DIR/nirux-shield`), so its thread plan sees the whole
  machine.

## 0.66.2 (2027-01-01)

nirux-audio 0.66.2: NIRUDAW 1.16.2. Quitting always ends the engine.

- NIRUDAW hung at quit (studio: i5-8500, 6 cores, UMC1820 under
  PipeWire, 5 worker threads). The engine never exited and sat at about
  90 % of one core, and the next window attached to it and showed no
  project and no audio device. The cause: each worker is pinned to its
  own core and runs one real-time priority under the audio thread, but
  the audio thread (PipeWire's data loop) could run on any core. When it
  waited for a track a worker on its own core had started, it spun there
  at the higher priority and the worker could never finish: the callback
  never returned, and `jack_deactivate` waited for it for ever. The same
  inversion reproduces with real-time threads on one CPU (a test, run as
  root). Now the audio thread keeps off the workers' cores, every wait
  on a worker is bounded (after 1 ms it naps 20 us between looks, which
  gives the worker its core; a worker that did not run meanwhile counts
  as a stall, which is logged, and with a real-time audio thread one
  thread does the tracks for 10 s), the workers stop taking slices before the device
  closes, and studio mode gets its buffer back after the close instead
  of before it.
- A quitting engine closes its socket first, so no window attaches to
  it; a new engine waits up to 15 s for the old one to exit. A watchdog
  ends an engine that cannot close its device within 6 s (60 s for the
  whole quit) after giving studio mode its buffer back (exit code 3).
- NIRUDAW names its process to studio mode (`NIRUX_BUFFER_PID`), so
  NIRUWM 0.59.1 ends NIRUDAW's buffer hold by itself if NIRUDAW is
  killed before it lets go.

## 0.66.1 (2027-01-01)

nirux-audio 0.66.1: NIRUDAW 1.16.1, NIRUDRUMS 2.0.1. Recording at 128
and mixing at 256 work as chosen, and crackles at 128 found and fixed.

- Crackles at 128 frames (othala, Scarlett 4i4): the cause was NIRUDAW
  itself. The worker threads joined only when one thread needed 65 % of
  the block on average, but under PipeWire a USB interface's driver
  writes the block when the graph is done and the hardware then holds
  little more than one block: at 128 frames the tracks must be done in
  about 75 % of it. A project at 40 % on one thread, with its slowest
  blocks at 70 to 100 %, underran the device (the Scarlett's ERR in
  pw-top, NIRUDAW's own node in time). The workers now come on at 28 %
  of a 128-frame block (22 % at 64, 45 % at 256; 65 % from 512 as
  before), and one block over 60 % on one thread brings them in for 10
  seconds. `nirudaw rtbench --jack --frames 128` on othala with the
  Scarlett: DSP mean 40 % to 14 %, slowest 1 % 55 % to 21 %, 10 driver
  xruns in 100 s to none. `NIRUDAW_DSP_PARALLEL=always|never` for tests.
- PLAY and RECORD buffer: the buffer NIRUDAW chooses is the one that
  runs. Settings > Audio has PLAY BUFFER (listening and mixing; RAISE
  BUFFER in the CPU popover raises it) and RECORD (AUTO, 64, 128, 256,
  512), both kept per device. RECORD runs while a track is armed or a
  take records, PLAY otherwise; AUTO is studio mode's record size
  (`[studio] pipewire_quantum`), else the play buffer. The size changes
  only while the transport stands still: arming during playback switches
  at the stop, and a take never changes size. Under PipeWire the change
  is live (no reopen); while NIRUWM's studio mode forces PipeWire's
  buffer NIRUDAW asks it (`niructl studio buffer N --by nirudaw`, NIRUWM
  0.59), so the two never fight, and gives it back at quit. Before, a
  buffer chosen in Settings or with RAISE BUFFER was only a request that
  studio mode's forced 128 overrode. The CPU popover's BUFFER section
  shows the size that runs, its milliseconds, PLAY and RECORD, and who
  holds it when it is not ours (another program recording through studio
  mode, a forced PipeWire setting); the top bar shows the running size.
  ALSA keeps the size the device opened with (PLAY opens it again;
  RECORD needs JACK).
- niruio: `MultiOutput::set_buffer_frames` and `Output::set_buffer_frames`
  change the block of a running JACK client under PipeWire
  (`jack_set_buffer_size`, the client's own `node.force-quantum`); a JACK2
  server is left alone.
- Drum editor: the mouse wheel and touchpad scroll the drum rows (3 rows
  per wheel click; before, smooth scrolling moved the hidden piano roll),
  also in the Record + Edit split pane. PgUp/PgDn move a page of rows,
  Up/Down one row when no hits are selected (with hits selected they
  still move the hits). Kits taller than the editor (MORBID, about 70
  rows) get a scroll bar at the right: drag it, or click beside the thumb
  for a page.
- NIRUDRUMS 2.0.1: MATCH LEVEL is saved with the project (2.0.0 projects
  open with it on, as before). Another character keeps your swaps and
  your level, tune, pan and curve; drums you did not swap take the new
  character's mic levels unless you changed them; Ctrl+Z undoes it. The
  missing-pack warning under the kit name no longer runs words together
  (drawn at 10 px instead of 9).

## 0.66.0 (2026-12-31)

nirux-audio 0.66.0: NIRUDAW 1.16.0, NIRUDRUMS 2.0.0 (drums 2).

- Drum packs: NIRU-DS drum pack v1.1 (`docs/DRUMPACK.md`), one reader for
  NIRUSAMPLE, NIRUDRUMS and NIRUDAW. Every NIRU pack is read without a
  sidecar file: one-sample packs, keys in the names, group folders with
  common names, characters, mic layers (`RoomOnly/`, `CrushedOnly/`,
  `FarOnly/`, with group subfolders) at the kit map's level against the
  close hit, a CSV row per mic layer, and an AUTO KIT for packs without
  kit maps (drums on General MIDI keys, other sounds on pads). The GM core
  stays GM; other articulations have their own keys from 60 (hi-hat
  TightClosed 64, HalfClosed 65, HalfOpen 66 instead of 41, 43, 45), and
  a kit map always wins. `nirudaw pack-check` lists sounds outside the drum
  table once per group.
- NIRUDRUMS 2.0.0: plays the NIRU-DS drum packs. KITS lists every pack's
  kit maps first; one click loads pack, kit map and character. The pack's
  mic layers (RoomOnly, CrushedOnly, FarOnly) play on the Room, Crushed
  and Far channels, and a mic layer that is off is not loaded. Each drum
  has its own level, tune, pan, velocity curve and Room, Crushed and Far
  levels, all live. Click a drum to hear it and swap it for one from any
  pack (the same kind first); a kit can mix packs at any sample rate, mono
  or stereo, and each drum keeps its own pack's layers, round robins,
  articulations and mic layers. MATCH LEVEL brings a swapped drum to the
  loudness of the one it replaces. SAVE KIT keeps kits in
  `~/.local/share/nirux-audio/kits`. Projects refer to packs by name in the
  sample root; a missing pack names the drums that did not load and the
  rest plays. Ctrl+Z undoes kit changes, and AUDIENCE mirrors the kit.
  Pack kits load only what they play and stream with short heads. Four
  outputs were added after the fifteen of 1.x (Tom 5, Tom 6, Crushed, Far:
  20 stereo outputs), the mixer dims the channels the kit does not use,
  and the REAPER script builds 19 tracks. SFZ kits: regions stacked on the
  same key, velocity and sequence position now play together as mic
  layers instead of round robins. A kit playing only on its own outputs
  no longer falls asleep in NIRUDAW. 1.x projects load and sound as
  before. nirux-audio: plugins can have up to 32 extra outputs (was 16).
- NIRUDAW KIT TO TRACKS (ONE MIDI TRACK): pads played into the MIDI track
  reach the piece tracks live, and muting or soloing the MIDI track mutes
  or solos the kit. A kit referenced by pack name is found under the
  sample root; a missing pack says to run `nirux samples sync`. A
  NIRUDRUMS 2.0 kit of several packs becomes piece tracks from each pack
  with the kit's levels, pans, mic layers and MATCH LEVEL.
- NIRUDAW: DRUMMER in the drum editor (`B`). Grooves, fills, phrases and
  any .mid written by role (kick, snare, hi-hat open, second crash) on the
  keys of the kit the track plays: piece tracks, a NIRUDRUMS kit (of one
  pack or several), NIRUDRUMS itself, row names or General MIDI. Seven
  starter grooves (blast beat, d-beat, doom half time, funeral doom, black
  metal tremolo, death gallop, ambient ritual), four fills with the crash
  on the 1 after, SWAP FILL, VARY (busier, sparser, longer, shorter), saved
  phrases, pack demo MIDI by role, FIT TO KIT by itself when a DRUMMER
  track's pack, kit map or character (or a piece track's piece) changes,
  in one undo step with the kit change (nothing is touched when the used
  roles keep their keys; roles the new kit lacks keep their notes and are
  named), and from the menu by hand,
  CLEAN UP PADS (double triggers out, quantize by strength, dynamics
  kept). Kit rows are grouped by limb (cymbals, drums, feet), ghost notes
  are drawn hollow, and a HAT CC4 lane sits under the hits. LIMB CHECK
  (`Shift+B`) marks what two hands and two feet cannot play, and never
  blocks; it is kept per track in the project, on for new tracks and in
  older projects. CRASH CLOSES THE HI-HAT and ACCENT AFTER A FILL can each be
  turned off. Every edit is one undo step.
- NIRUDAW KIT OUTPUTS: one click on a NIRUDRUMS track makes an audio track
  per drum output it uses, in a folder, each taking its drum straight from
  the plugin, lined up by latency, with the kit's main output for those
  drums turned off so nothing plays twice. One undo step.
- NIRUDAW BAKE TO AUDIO (with or before effects) and UNBAKE: kit output
  tracks, piece tracks or a whole kit folder rendered to audio with FEEL;
  the MIDI and the instruments stay, so Ctrl+Z or UNBAKE brings them back.

- File browsing: going back up the folder tree without starting over. The
  shared plugin browser (NIRUSAMPLE, NIRUDRUMS, NIRUTRIGGER and the rest)
  selects the folder you came out of and scrolls it into view when you go
  up (Backspace, Left, the up arrow or a path crumb), and each plugin
  instance now reopens where it was, besides the last folder kept for new
  instances. NIRUDAW's sample panel gets the same: a `..` row, Backspace or
  Left up, Enter or Right open, clickable crumbs (`DRUMS > NIRU Drum
  Samples > ... > RIDES`), the last folder per tab and across restarts.

- NIRUSAMPLE: drum pieces from layered drum packs (NIRU-DS layered drum
  pack v1, `docs/DRUMPACK.md`). One channel per drum: picking a piece on the
  PACKS page loads all its velocity layers and round robins as one sound.
  Velocity picks the layer (the pack's ranges, a kit SFZ's or an even
  split) with an optional crossfade and a velocity curve; round robins at
  random without repeating the last take, or in turn. The hi-hat is one
  piece with its articulations on keys (TightClosed 41, Closed 42,
  HalfClosed 43, Pedal 44, HalfOpen 45, Open 46 by default), closing
  articulations choke the open ones with a short fade, and CC4 HAT lets the
  pedal pick the openness. The ride plays Bow, Bell and Edge by key;
  aftertouch chokes cymbals. Any pack that follows the naming works: a
  keyword table for groups and articulations, unknown groups as plain
  pieces, pieces nested in folders (add-on folders too), CSV and SFZ kit
  maps found in the pack, `pack.toml` overrides. Old one-sample packs,
  single samples, MULTI instruments and the synths are unchanged.
- NIRUDAW: KIT TO TRACKS on a NIRUDRUMS track's menu: one NIRUSAMPLE track
  per drum piece, in a folder named after the kit. ONE MIDI TRACK keeps the
  NIRUDRUMS track as the MIDI track (bypassed) that every piece track plays
  (each its own keys); SPLIT CLIPS gives each piece its own clips and mutes
  the kit. From an SFZ kit the tracks play the kit's own samples, layers,
  round robins and chokes with its levels and pans, and render as the kit
  did. One undo step. FEEL roles follow the pieces.
- NIRUDAW: `nirudaw pack-check DIR` lists a layered drum pack's pieces,
  layers, round robins, articulations and kit maps and warns about gaps,
  mixed rates or channels and names it cannot read.
- NIRUDAW FEEL: notes on a kit track take the role of their drum grid row's
  name (a layered kit's own keys), else their GM key; ghosts stay in the
  soft layers of a layered piece.
- NIRUDAW: FEEL, a band's performance feel on MIDI tracks, off by
  default. The FEEL chip in the top bar opens a chooser with every MIDI
  track and a suggested role (kick, snare, hi-hat, ride, toms, cymbals, a
  whole kit, bass, keys, pad), all unticked; tick the band, pick a style
  (DOOM, FUNERAL DOOM, BLACK RAW, BLACK ATMOSPHERIC, DEATH OLD SCHOOL,
  DEATH TIGHT, AMBIENT / RITUAL, ROCK 8, ROCK 16) and START FEEL. Drums:
  accents by the place in the bar, a band stream the tracks share, dynamics
  that follow note density, fatigue in long blasts and double kick that
  recovers in breaks, the weaker foot and hand in fast runs, a lighter hat
  on the backbeat, soft ghosts, rising fills, crashes at part starts,
  timing as a share of the note step. Bass locks to the kick or lays back,
  with its own lengths. Keys roll chords, bring out the top voice, play
  the left hand softer and later, vary lengths and breathe (pads less).
  AMOUNT, ENERGY (per part or as a curve), MORE (accent, push, drift,
  length, keys spread, top voice), NEW TAKE, optional tempo breathing that
  the click follows, LOCK FEEL, A/B on `F` while it plays.
- NIRUDAW: FEEL never moves a stored note. It is worked out on the
  control thread and compiled in place of the clip's notes, so every
  instrument and MIDI out gets the same notes, live input and monitoring
  are never changed, the audio thread does no new work and an export plays
  what playback plays. The same seed always gives the same take.
- NIRUDAW: BAKE FEEL writes the feel into clips as real notes that play
  sample for sample as FEEL played them; `Ctrl+Z` undoes it and RESTORE
  PRE-FEEL brings the clip back later (kept in the project until DISCARD
  PRE-FEEL). PIN (FEEL) (`Shift+P`) keeps notes as written; FEEL OFF FOR
  CLIP; the Edit view shows shadows of where FEEL plays each note; track
  headers show a FEEL chip ("HH 70%").
- NIRUDAW: projects without FEEL load and save exactly as before (the
  format stays `nirudaw-project 1`; the new fields are optional).

- NIRUDAW: sleeping plugins wake ahead of their clips. A plugin that
  sleeps through a rest is cold when its track's clip starts, and the
  core's clock has dropped with the load: on urdr two guitars and a bass
  through NIRURIG whose clips start together made the first blocks
  138 to 144 % of a 128-frame block, for about 20 ms. The engine now
  looks 150 ms ahead on the timeline (clips and notes, across the loop
  end) and runs a sleeping plugin on the silence before its sound, one
  track at a time and 10 ms apart, so the load rises in steps. Armed,
  monitored and bus tracks are left as they are, and plugins sleep as
  before everywhere else. `nirudaw rtbench --rig --armed 1` in 20 s of
  playing (two runs): dropouts 4 and 6 to none at 64 frames, 5 and 5 to
  1 and 0 at 128, 19 and 31 to none at 256. rtbench reports where the
  slow blocks fall against the clip starts and how many tracks were
  woken ahead.

## 0.65.1 (2026-12-30)

- NIRUDAW 1.15.1: the audio thread is seen as real time. NIRUDAW read
  the audio thread's class through glibc's `pthread_getschedparam`,
  which keeps the class it saw first, and compared it without the
  `SCHED_RESET_ON_FORK` flag PipeWire and JACK set on their data loop
  (FIFO 83 reads as FIFO|RESET_ON_FORK). The CPU popover said "the audio
  thread is not real time" and the DSP workers stayed at priority 9
  under the interrupt threads. It now asks the kernel, every 100 ms
  until the thread is real time and every 2 s after, and the workers
  follow each change (also after the device opens again).
- NIRUDAW 1.15.1: sleeping plugins no longer make the rare slow block.
  A silent plugin that sleeps is checked now and then; plugins that fell
  asleep together were all checked in the same block, and a check of a
  cold NIRURIG costs a quarter of a 128-frame block, so two guitars and a
  bass on a quiet part turned a 48 % block into 113 % every 25 blocks.
  Each plugin now has its own offset, and an effect that sleeps while
  the song plays is checked as seldom as a stopped one until something
  is edited (an edit, an automation event or sound at its input wakes it
  at once). `nirudaw rtbench --rig` at 128 frames: dropouts in 20 s of
  playing 92 to 4, the slowest 1 % of blocks 113 % to 66 %, stopped
  119 % to 86 % at worst.
- NIRUDAW: `nirudaw rtbench --rig`, a recording project like the
  owner's: two guitars and a bass through NIRURIG (generated NAM
  captures, a user IR, 4x), eight NIRUSAMPLE drum tracks with generated
  hits, an input that records through NIRURIG. The report names the
  tracks in the slowest 1 % of blocks and the gaps between them.
  `crates/nirudaw/tools/rtfixtures.py` makes NIRURIG's `block_spread`
  fixtures.

## 0.65.0 (2026-12-30)

- NIRUDAW 1.15.0: recording at small buffers (below).

- NIRUDAW: recording at small buffers (128 frames) through plugins as
  safely as REAPER. The DSP worker threads follow the audio thread's own
  real-time priority at one under (they were fixed at 9, so interrupt
  threads and other real-time work held a busy project up: 370 dropouts
  in 20 s became none in the benchmark); `NIRUDAW_DSP_PRIO` fixes it.
- NIRUDAW: while sound runs (playing, recording, an armed or monitoring
  track) the engine asks the system to keep the CPUs within 50 us of
  waking (PM QoS, `/dev/cpu_dma_latency`), so blocks no longer start up
  to 230 us late out of deep C-states; released when stopped. Where the
  system allows it (the audio group may write the file). `cpu_wake_us` in
  settings.json (0: off) and `NIRUDAW_CPU_WAKE_US` set it.
- NIRUDAW: the CPU popover shows the slowest 1 % of blocks, whether the
  audio thread and the workers run real time (with their priorities) and
  whether the CPUs are kept awake, with what to run when not.
- NIRUDAW: `nirudaw rtbench`, a headless real-time benchmark of the
  engine with a generated project (playing tracks, recording inputs
  through NIRURIG and NIRUSTRIP, busses): DSP time against the block
  (p50, p99, p99.9, max), misses, wake latency, CPU and context switches
  per thread, faults on the audio thread, plugin costs, the share that
  could be rendered ahead, memory, load time; `--json`.
- niruaudio: `dsp::touched_zeros` and `dsp::prefault` make delay lines
  resident when they are made. NIRUDELAY's echo line and NIRURIG's delays
  and time effects use them: no more page faults on the audio thread on
  the first pass through the line (234 in 5 s at 128 frames before).

## 0.64.0 (2026-12-30)

- NIRUDAW 1.14.0: NIRUSAMPLE tracks play instrument packs (Multi, below).

- NIRUSAMPLE: play mode Multi plays multisampled instrument packs made
  elsewhere: SFZ, NIRU pack names (`NAME_C4_v2_rr1.flac`) with an
  optional `pack.toml`, or a folder of note-named files. Key zones fill
  the gaps from the nearest sample, velocity layers, round robins,
  articulation folders (choosable, numbers like "01 " only order them),
  an opt-in mod wheel crossfade over the articulations, loops, mono and
  legato with glide.
- NIRUSAMPLE: held notes sustain. Packs without loops get an automatic
  long loop in each sample's held part (cached under
  `~/.cache/nirux-audio/nirusample-loops/`); Sustain Mode Loop or Freeze
  (grains scanning the loop region), also set per pack with
  `sustain = "loop" | "freeze"` in pack.toml. Release inside the loop
  keeps sustaining under the amp release. A LOOP panel shows and adjusts
  each sample's loop (AUTO, OFF, crossfade, drag), saved in the project.
- NIRUSAMPLE: a PACKS page lists the packs in the instrument home
  (`~/Music/Instruments/NIRU Instruments`, `instruments.toml` sets another
  and more folders) with name, source, description and articulations.
  Projects keep the pack relative to the home with the absolute path as a
  fallback; a missing pack is named on screen and the settings stay.
- NIRUSAMPLE: big packs stream from disk (heads in RAM, nothing
  allocated or locked on the audio thread); packs at another rate are
  converted when they load. New parameters Articulation, Wheel X-Fade and
  Sustain Mode (appended).
- niruaudio: disk streaming, the FLAC and WAV readers, the resampler and
  the SFZ reader are shared by NIRUDRUMS and NIRUSAMPLE (`stream`
  feature); the WAV reader reads smpl loops.

- Gate: NIRUSAMPLE's ids re-blessed with `xtask gate DIST nirusample
  --bless`: Multi is appended as the fourth Play Mode choice (0..2 to
  0..3), and Trigger, Articulation, Wheel X-Fade and Sustain Mode are
  recorded at the end of the list. Saved projects and presets keep their
  mode; a VST3 automation lane of Play Mode, stored normalised, moves.
  No golden fingerprint changed.

## 0.63.1 (2026-12-29)

- NIRUDAW 1.13.1: two saves within the same second no longer overwrite
  each other's version in `versions/`; the second gets a `-2` suffix.

## 0.63.0 (2026-12-29)

- NIRUDAW 1.12.1: quitting asks first when work would be lost. Super+Q
  in NIRUWM, the window's close button (WM_DELETE_WINDOW), the new
  `Ctrl+Q` and TOOLS > PROJECT > QUIT quit at once with nothing unsaved;
  with unsaved changes a dialog "Save changes to PROJECT?" offers SAVE
  AND QUIT (`Enter`), QUIT WITHOUT SAVING (the autosave is still written)
  and CANCEL (`Esc`); while recording, or playing in Live or show mode,
  "Recording in progress" (or "Playing live") offers STOP AND SAVE, THEN
  QUIT and CANCEL, with CANCEL the default, so one Super+Q never cuts a
  take. A second close request while it is open does not quit, and the
  engine keeps playing until a choice is made.
- NIRUDAW 1.12.1: the session ending (logout, shutdown, SIGTERM, SIGHUP,
  SIGINT) saves the project, stops cleanly and logs it, in the window and
  in the engine, without a dialog. Before, SIGTERM stopped the engine
  without even the autosave. Saving on the way out calls NIRUVAULT's
  saved hook, then its close hook, as before.
- NIRUDAW 1.12.1: the 20 bass sounds everywhere. A NIRUBASS track's
  preset list starts with SOUNDS (WHOLE CHANNEL), and its track menu has
  BASS SOUND... (DI ONLY and the 20 sounds): a sound becomes the whole
  channel in one undo step (NIRUBASS's voice, tuning, strings and
  settings, NIRURIG and the effects, the sends with their returns, the
  fader), the clips stay and the status line says what changed. What a
  sound places is marked on the track, so choosing another replaces only
  that, in its place, and never the user's own effects or sends (tracks
  from 1.12.0: a NIRURIG first, with a sound's effects after it, is taken
  as the sound's). A click in the preset list hears it.
- NIRUDAW 1.12.1: NEW TRACK's kinds are one row of equal, taller tabs in
  a well, with the line "BASS: NIRUBASS with ready bass sounds" under
  them, so BASS is not overlooked.
- NIRUDAW 1.12.1: TIMING CHECK and `nirudaw timing` measure the takes
  that play. After QUANTIZE AUDIO they read the quantized takes
  (`*-warp.wav`), not the recordings under them, so the improvement
  shows; QUANTIZE AUDIO still quantizes again from the recordings, and
  APPLY in a TIMING CHECK of quantized takes says so instead of
  quantizing the quantized take.
- NIRUTRIGGER 0.1.0 (new plugin, CLAP, VST3 and LV2): a drum and
  percussion trigger. Finds the hits in a track (an adaptive threshold
  with SENSITIVITY, an attack band for soft strokes on a ringing drum,
  retrigger and flam guards, bleed filters on the detector, a sidechain
  key against bleed) and plays up to eight slots on them, sample exact
  with a reported look-ahead (0, 3, 5, 10 or 30 ms): samples (a file, a
  folder with round robins and velocity layers, an SFZ piece, a NIRUDRUMS
  kit piece) or SYNTH layers (SUB, NOISE, TOM TONE following each hit's
  pitch, CLICK, BOOM), each in LAYER, REPLACE (a crossfade duck) or FILL
  mode with level, pan, pitch, decay, tone, invert, PHASE ALIGN, room,
  velocity curve and range, round robin and its own output. SPLIT sorts
  the sounds on one track into slots by LEARN (two or three clicked
  examples) or AUTO 2/3/4. SIMPLE and ADVANCED pages, a hit view with
  the draggable threshold and coloured hit markers, pads that light and
  audition. Eight presets. The same engine offline as `nirutrigger::api`
  for NIRUDAW (hits, render per slot, MIDI, state).
- NIRUDAW 1.13.0: TRIGGER (an audio track's menu, TOOLS > AUDIO,
  COMMANDS, Ctrl+Alt+Shift+T): samples or NIRUTRIGGER's synth layers on
  the hits of recorded drums and percussion. It takes the picked tracks
  (several recorded together, such as TOM L, TOM R and CONGAS) over the
  time selection, the selected clips or the whole tracks, and finds the
  hits on a GUIDE track or the sum, with a sidechain KEY against bleed.
  The waveform shows every hit in its slot's colour and the threshold
  line (drag it); the slots are pads (a click auditions one). A click on
  a hit moves it to the picked slot, a right click leaves it out, a click
  between hits adds one. LEARN sorts the hits by a few clicked examples
  per slot, AUTO SPLIT into N groups. PREVIEW renders the result and
  plays it, A/B the original.
- NIRUDAW 1.13.0: TRIGGER's results, each one undo step: ADD AS PLUGIN
  (NIRUTRIGGER on the track with the dialog's settings), NEW AUDIO TRACK
  or ONE TRACK PER SLOT (rendered sample exact into new tracks under the
  source, named "<track> TRIG <slot>"), NEW MIDI TRACK WITH NIRUDRUMS (a
  note per hit and slot, the hit's velocity) and REPLACE IN PLACE (a new
  take; the recording stays under TAKES). The audio results render in the
  background.
- NIRUDAW 1.13.0: `nirudaw trigger DIR --tracks ... [--slot
  NAME=SOURCE]... [--auto-split N] [--to plugin|audio|audio-per-slot|
  midi|replace] [--apply]`: the dry run prints the hits per song and per
  slot; `--apply` keeps a version, makes the result and saves.

## 0.62.0 (2026-12-29)

- NIRUDAW 1.12.0: BASS FOLLOW (the track menu, TOOLS > MIDI, COMMANDS,
  Ctrl+Alt+B): a bass line written as a MIDI clip on a NIRUBASS track,
  from the kick of a drum track (NIRUDRUMS MIDI or recorded drums, a
  close mic or a whole kit) or the hits and palm-muted chugs of a guitar,
  with the roots read from the guitar (distorted power chords in E, B and
  F# tunings), a MIDI track's chords or the song's key with a chord per
  part. Seven styles (FOLLOW KICK, DOUBLE GUITAR, DOOM HOLD, EIGHTHS
  DRIVE, ROOT AND FIFTH, POST-ROCK MELODIC, WALKING) with density,
  octave, fills at part ends, humanize and strictness; never below the
  chosen tuning's lowest string; NIRUBASS keyswitches for palm mutes and
  slides, written as NIRUBASS 0.1.0 reads them (one table). A preview of
  the hits, roots and line, PREVIEW with the sources through the track's
  instrument, A/B, APPLY as one undo step. `nirudaw bass-follow` does the
  same from a shell.
- NIRUDAW 1.12.0: automation lanes are kept, shown and hidden simply.
  Which tracks have their lanes open (and the lane height) is saved with
  the project, so a project opens with its lanes as they were (older
  projects open closed). Alt+A shows or hides the selected track's lanes,
  Ctrl+Shift+A shows every track with automation, Ctrl+Alt+Shift+A hides
  them all; in TOOLS (VIEW, MIX > AUTOMATION), COMMANDS, the key card and
  the track menu (SHOW AUTOMATION / HIDE AUTOMATION).
- NIRUDAW 1.12.0: a track with automation and closed lanes glows on its
  lanes button (an accent edge and the number of lanes; the tooltip names
  them) and draws its main lane (VOLUME, else the first) as a thin line
  along the bottom of its row. The lanes button is in COMPACT rows too.
- NIRUDAW 1.12.0: nothing drawn is lost by one click. A lane's X asks
  again (REMOVE?) when the lane has points, then says "PAN lane removed
  (Ctrl+Z brings it back)", and undo shows the lane again. Only the lamp
  turns a lane on or off (a click on the name selects the lane), an OFF
  lane is drawn greyer with OFF on it, and a right click in a lane opens
  its menu instead of adding a point.
- NIRUDAW 1.12.0: the lane menu (right click): CLEAR SELECTION RANGE,
  CLEAR LANE... (asks), COPY POINTS and PASTE POINTS, TURN LANE OFF or
  ON, LANE HEIGHT, HIDE LANES and REMOVE LANE... (asks). Ctrl+drag over
  lanes makes the time range.
- NIRUDAW 1.12.0: writing starts at the first move. A click on a
  control in TOUCH or LATCH (taken and let go without a move) writes
  nothing; before, LATCH wrote the fader's plain value over the drawn
  lane until the stop. An OFF lane is never written (the control sets
  the value). With AUTO off, moving a control whose lane plays says so
  in the status line; "Automation written" names the lanes.
- NIRUDAW 1.12.0: Mix: a right click on a fader, a pan or a send (every
  look) gives SHOW AUTOMATION LANE (Record opens scrolled to it; the lane
  is made at the control's value when there is none). A right click on a
  send in DEFAULT and COMPACT gives the send's menu instead of removing
  it at once. ADD LANE FOR LAST TOUCHED (TOOLS, COMMANDS) makes a lane
  for the plugin parameter moved last. A new lane from + LANE starts at
  the control's value now instead of 0 dB or centre.
- NIRUDAW 1.12.0: a point dragged right after it was added no longer
  moves or drops a neighbouring point when the drag comes before the
  engine's answer.

## 0.61.0 (2026-12-28)

- NIRUBASS 0.1.0: a modelled electric bass (CLAP, VST3, built into
  NIRUDAW). Seven voices (P-BASS FINGER, P-BASS PICK, RICKENBACKER
  FINGER, RICKENBACKER PICK, JAZZ BASS, P-BASS FLATWOUND, FRETLESS) in E,
  B and F# standard with 4 or 5 strings, each strung for the tuning.
  Waveguide strings with stiffness from the gauges, a fret barrier (slack
  F# and B strings clank and sag on hard notes), pluck and pickup
  position, the coils, the Rickenbacker's growl, the fretless mwah;
  hammer-ons, pull-offs, fret-stepped slides, slide out, harmonics, dead
  notes, palm mute, release and hand noises from CC0 DI sets (credited
  in the notes). Controls: Voice, Tuning, Strings, Wound, Tone, Pickup,
  Pluck, Age, Mute, Noise, Humanize, Dynamics, Bend Range, Dead Below,
  A4, Legato, Low Notes, LOW END, Low Cut, Output; a neck display shows
  the fretted notes. Measured against the CC0 recordings (pitch, B,
  decays, spectral envelope) in `plugins/nirubass/NOTES.md`; 2.4 % of a
  core with five strings re-plucked.
- NIRUBASS 0.1.0: the bassist (`play.rs`) turns MIDI into string events
  the way a bass player plays: the lowest sensible position with the least
  hand movement and open strings where natural, the same string chokes and
  other strings ring, overlapping notes in reach become hammer-on,
  pull-off or slide (chords and fourths, fifths and octaves stay double
  stops), letting go of a hammered note pulls off back to the one held,
  dead notes below velocity 8, notes under the lowest string an octave up
  or skipped, humanized timing (only later), velocity and pluck position
  with alternating fingers or pick strokes. Keyswitches from C6 up (PALM
  MUTE, DEAD NOTE, HARMONIC, HAMMER / PULL, SLIDE IN, SLIDE OUT, SLIDE,
  PLUCK, LET RING, STRING 1 to 5), CC 20 string lock, CC 21 palm mute,
  CC 64 let ring. Order-independent at equal times and deterministic.
- NIRUBASS 0.1.0: 20 sounds, ready bass channels from extreme doom to
  ambient: FUNERAL WALL, SLUDGE PICK, RICK GROWL, BLACK DOOM DRIVE,
  STONER FUZZ, POST-METAL GRIND, ABYSS, SWEDISH SAW, DRONE BETA, CLASSIC
  DOOM FLATS, MOTOWN FLATS, B-15 WARM, POST-ROCK JAZZ, FRETLESS DRONE,
  AMBIENT SUB, PROG RICK, GOTH PICK, STUDIO DI, DEEP CLEAN F# and ORANGE
  ROUND. Each is a voice, tuning, settings and LOW END with a NIRURIG
  bass amp (Ampeg SVT and B-15, Sunn Model T and Beta Bass, Orange AD200,
  Marshall Super Bass and Matamp captures from the NIRURIG packs, or
  LEVIATHAN), NIRUEQ, NIRUCOMP, NIRUSTRIP or NIRUTAPE, and sends, levelled
  to the same loudness (-20 LUFS on the test riff, with and without the
  captures). A capture missing here falls back to the same capture in
  another pack, then to LEVIATHAN at the capture's level. For REAPER the
  installer puts them in `FXChains/NIRUBASS` (and
  `~/.local/share/nirux-audio/reaper-fxchains/NIRUBASS`).
- NIRUDAW 1.12.0: NEW TRACK's BASS tab has SOUND beside the voices (DI
  ONLY or one of the 20 sounds; Page Up/Down, click or wheel): the voice,
  tuning and strings follow the sound, and Enter adds NIRUBASS, NIRURIG,
  the effects, sends and returns in one undo step; NEEDS PACK in the
  warning colour when LEVIATHAN stands in. `nirudaw bass-sounds [--reaper
  DIR]` lists the sounds and what plays here, or writes the FX chains.
- NIRURIG: the text slot `stand_in` names the built-in amp, with its
  level, that plays for a missing capture (`"Leviathan -2.3"`); presets
  carry it. Empty is THAMES at 0 dB, as before.
- NIRUDAW 1.12.0: NIRUBASS tracks. NEW TRACK has a BASS tab (tuning E,
  B or F#, 4 or 5 strings, the seven voices; Enter adds the track in one
  undo step), also as NEW BASS TRACK (NIRUBASS)... in Record's empty room.
  Edit shows each note's string and fret as NIRUBASS plays it (`E|5 H`,
  `PM`, `X`, `<>`, `/`, `8VA`, TOO LOW), names the keyswitch rows, opens a
  bass clip on the bass's range, and the note menu has ARTICULATION, which
  writes the keyswitches over the selected notes in one undo step (and
  holds the note before into a HAMMER or SLIDE).
- NIRUDAW 1.11.0: COMMANDS (Ctrl+K or Ctrl+Shift+P, every view): a search
  field over every action (the keys' actions, the TOOLS rows, PROCESS
  tools, the selected clip's and track's menus, panels). Word starts weigh
  most, each row shows where it lives and its key, Enter runs it on the
  selection, the recently used come first, and what cannot run now is
  greyed with the reason.
- NIRUDAW 1.11.0: TOOLS in the top bar (F10): EDIT, RECORD, TIME AND TEMPO,
  AUDIO, MIDI, TRACKS, MIX, PROJECT, VIEW and LIVE as submenus with every
  row's key and ticks for what is on; SELECTED CLIP, PROCESS SELECTED CLIP
  and SELECTED TRACK hold those whole menus. Runs the same code as the
  keys and menus.
- NIRUDAW 1.11.0: a slimmer top bar: the low-latency button moved into
  TOOLS > RECORD (Ctrl+Alt+L as before; the LOW LATENCY status chip turns
  it off with a click), its room goes to TOOLS.
- NIRUDAW 1.11.0: a zoom group at the right end of Record's ruler for
  laptops: zoom out, zoom in, FIT, SEL, every track shorter and taller
  (Edit gets zoom out, zoom in, FIT and SEL at the end of its ruler).
  New keys: Alt+plus and Alt+minus (track heights), Shift+F10 (the
  selected clip's or track's menu), Alt+Shift+S unsolo all, Alt+Shift+U
  unmute all, Alt+Shift+A disarm all; all learnable in Settings, KEYS.
- NIRUDAW 1.11.0: slim scroll bars where content can be larger than
  the view: under Mix's channels in every look (DEFAULT, COMPACT,
  CONSOLE), at the right of Record's tracks, under Edit's piano roll and
  wave and at the roll's right, and in the panels' long lists. The thumb
  shows how much is in view and drags, a click beside it pages, the bar
  lights under the mouse and is only there when the content does not fit.
- NIRUDAW 1.11.0: Record's SONG row is the sideways navigator: drag
  the window to scroll, drag its edges to zoom (the other edge stays),
  click outside it to jump there and keep dragging; double-click still
  shows the whole song.
- NIRUDAW 1.11.0: smooth touchpad scrolling (XInput 2.1 scroll
  valuators) in Record, Edit and Mix, sideways swipes and Shift+wheel
  along the song, Ctrl zooms smoothly; knobs, menus and other stepped
  controls still step once per wheel click. `NIRUDAW_NO_XI2=1` turns it
  off. A middle-button drag pans Record. Edit's sideways wheel now goes
  the same way as Record's (right is later).
- NIRUDAW 1.11.0: scrolling or zooming by hand while playing pauses
  following the playhead until play starts again or Ctrl+Shift+F (Record)
  or F (Edit) brings it back, so following no longer pulls the view away
  while you look around.
- NIRUDAW 1.11.0: fixed a crash in Record when a MIDI clip with a
  controller line showed only a sliver (under 2 px) at the view's edge,
  found by the 75 minute, 40 track scrolling test.
- NIRUDAW 1.11.0: Export RANGE in one place: PROJECT, SELECTION (the
  time selection or the selected clips), LOOP, SONGS and PARTS (pick one
  or several, one file each: "03 Song.wav", "02 Verse.wav"). Stems
  follow the range (a folder per song or part).
- NIRUDAW 1.11.0: Export TAIL: AUTO (until the mix is under -90 dBFS, at
  most 30 s), OFF, or FIXED 2, 5, 10 or 20 s. A range in the middle of a
  song rings out without what comes after it: later clips are left out,
  MIDI clips stop at the end, audio clips fade out over 10 ms after it
  (no click), and the range itself is unchanged.
- NIRUDAW 1.11.0: QUICK MASTER in Export: WAV 16 and FLAC 16 with TPDF or
  noise shaped dither, RATE 44.1 or 48 kHz (NIRUMASTERLAB's resampler),
  LEVEL SONGS (every file reaches the target, or AS MIXED the songs'
  average, through a final true-peak limiter at the CEILING of -1, -0.3
  or -2 dBTP, within 0.2 LU), and one-click bundles into a folder:
  BANDCAMP (WAV 24 or FLAC 24 and MP3 320), STREAMING (WAV 16/44.1,
  -14 LUFS, -1 dBTP), CD (WAV 16/44.1 with gaps) and DEMO (MP3 320).
- NIRUDAW 1.11.0: RELEASE CHECK in Export: CHECK measures before
  export, and every export measures its files: integrated loudness,
  true peak, loudness range and PLR per file, with plain warnings
  (clipping, over -1 dBTP, louder than streaming plays, heavy limiting,
  little room for peaks, songs more than 3 LU apart). NEED MORE?
  NIRUMASTERLAB opens the exported files there.
- NIRUDAW 1.11.0: `nirudaw export` takes `--range`, `--songs`,
  `--parts`, `--tail`, `--wav16`, `--flac16`, `--shaped`, `--rate`,
  `--level-songs`, `--ceiling`, `--bundle` and `--check`, and prints the
  release check; `--artist NAME` and `--gap SECS` before the project
  folder no longer take the folder's place.
- NIRUDAW 1.11.0: project templates of your own. SAVE AS TEMPLATE in the
  PROJECT panel keeps the project's tracks, folders, busses, sends,
  routing, inputs and outputs, instruments and plugins with their sounds,
  the master chain, tempo and meter, colours and heights (WITH PARTS: the
  parts, songs and markers too), never audio, notes, takes or media.
  YOUR TEMPLATES under NEW PROJECT with RENAME and DELETE;
  `nirudaw new NAME --template NAME` and `nirudaw templates`.
- NIRUDAW 1.11.0: named comps. A clip keeps COMP 1, COMP 2 ...: COMPS in
  the clip menu (NEW COMP FROM TAKE N, DUPLICATE COMP, RENAME COMP...,
  DELETE COMP), the comp chip on the comp lanes' header, `Alt+Shift+T` for
  the next one. One undo step each, edit groups switch together, trims
  and splits keep every comp, glue, render and the REAPER export use the
  one that plays; older projects open with their comp as COMP 1.
- NIRUDAW 1.11.0: RAISE BUFFER in the CPU popover when xruns came from the
  device or the system (the next size up, 256 to 512 for a USB dock), and
  the buffer chosen is kept per device by its name and used whenever the
  device is picked again. Only NIRUDAW's own request changes.
- NIRUDAW 1.11.0: several audio files dropped at once make one new track
  each, from the same beat (below the track dropped on, in its folder, in
  name order), named from the files without what they share ("OH L"),
  mono or stereo as the file; or ONE AFTER ANOTHER on one track. One undo
  step; the files are read on a worker thread with progress. On Mix,
  several files make new tracks (one is still the reference).
- NIRUDAW 1.11.0: TOOLS and COMMANDS reach the release's other new things:
  PROJECT > SAVE PROJECT AS TEMPLATE..., PROJECT > EXPORT (EXPORT...,
  EXPORT SELECTION..., EXPORT SONGS..., EXPORT PARTS..., QUICK MASTER:
  BANDCAMP, STREAMING, CD, DEMO; QUICK MASTER also under MIX), RECORD >
  NEXT COMP and COMPS (the selected clip's comps), RECORD > RAISE BUFFER
  FOR THIS DEVICE and CPU, DROPOUTS AND BUFFER..., and VIEW > FOLLOW THE
  PLAYHEAD with its key. What cannot run says why ("Select a clip with
  takes in Record first", "No songs: mark them in Record's SONG row
  first").
- NIRUDAW 1.11.0: Record zoomed far out stays fast: clips narrower than
  8 pixels draw as blocks per track and pixel column with their waves
  from the coarse peaks and their notes as rows, and bar lines are never
  closer than 4 pixels. A 75 minute, 40 track session with 11,230 clips
  in view: the p95 frame went from 97 ms to 12 ms at 1920x1080 and from
  48 ms to 8 ms at 1366x768. Clips wide enough to see draw exactly as
  before.
- NIRUDAW 1.11.0: QUANTIZE AUDIO has REFERENCE (GRID, LOCAL GROOVE: the
  grid plus the section's own feel over GROOVE OVER bars, TRACK: another
  track's hits), ONLY OFF BY (hits closer than that stay sample for
  sample), FLAM GUARD (a hit right after another moves with it) and
  PRESET (FIX THE WORST, TIGHTEN, HAND PERCUSSION, HUMAN, ON THE GRID,
  SAVE PRESET... for your own; CUSTOM when changed). The defaults move
  the hits exactly as 1.10 did.
- NIRUDAW 1.11.0: TIMING CHECK. Every hit in QUANTIZE AUDIO's preview is
  coloured by how far it is off (10, 20, 30 ms), with p50, p90 and the
  share over 20 and 30 ms; REPORT (`R`) gives it per song; `Alt+Q` in
  Edit and PROCESS > TIME AND PITCH > TIMING CHECK... open it. WARP's
  markers in Edit are coloured the same way.
- NIRUDAW 1.11.0: TEMPO MAP FROM TRACK (`Alt+Shift+Q` in Edit). The tempo
  map from percussion already recorded, one or several tracks summed,
  over a clip, a song or every clip, smoothed over a number of bars, the
  bar count and meter kept with each bar on its downbeat, smooth joins to
  the map outside; PREVIEW and A/B play the guide with the new and the
  old click; audio keeps its seconds, MIDI follows the bars and the
  status line says how far it moved.
- NIRUDAW 1.11.0: `nirudaw timing`, `nirudaw quantize [--apply]` and
  `nirudaw tempo-from [--apply]` do the same from a shell on a closed
  project (a version is kept before anything is changed).

## 0.60.0 (2026-12-28)

- NIRUMASTERLAB: song starts (track markers). One mix file holding two
  songs becomes two album tracks while it is mastered as one piece (no
  limiter restart, no level jump): SONG START or Shift+M on the Timeline
  at the playhead, drag the triangle, type the song's title, artist and
  ISRC in the sidebar, Delete removes it. BEFORE THE ATTACK puts it 10 ms
  before the first clear hit within a second (a hi-hat count-in),
  QUIETEST POINT on the quietest moment. Digital files are cut on the
  sample and join gaplessly (bit exact with the unsplit master), CD
  tracks start on the nearest CD frame, vinyl and tape sides keep a file
  whole and list the songs in the timing sheet; the numbers count songs.
- NIRUMASTERLAB: HEAR JOIN (J on the Timeline and the Album page) plays
  the last 5 s of the selected song and the first 5 s of the next
  through the master.
- NIRUMASTERLAB: album batch. `--batch DIR --album [TITLE]` masters the
  files as one record (one style, target and level), in name order or
  `--order FILE`, songs from `--markers FILE` (`file, time, title` or
  TOML), titles from `--titles FILE`, sides by length or `--sides
  files`, `--between even|album`; `--artist`, `--year`, `--genre` for the
  tags; several bundles at once (`--bundle bandcamp,lp12,c60`). The
  project is saved next to the masters.
- NIRUMASTERLAB: plain ASCII file and folder names by default ("01 The
  Hill of Cachtice.flac") while the tags keep every character ("Č");
  `ascii_names = false` keeps the names as typed.
- NIRUMASTERLAB: IN NIRUDAW opens a track's mix in NIRUDAW (a project
  next to the album's, made the first time); a mix exported there is
  offered as the track's new mix with every setting kept.
- NIRUDAW: `nirudaw new NAME --audio FILE [--dir DIR]` (a project with
  the file on a track, at its rate) and `nirudaw open DIR [--no-ui]`.
- NIRUMASTERLAB, checks say where: true peak overs, clipping, DC, vinyl
  lows and out of phase moments, the top end, sibilance and the inner
  groove, tape headroom and top compression, and codec overs keep the
  times they happen ("1:01.2 to 1:04.8: correlation down to -0.96 (out of
  phase), track 2 at 0:12.2"). Report.txt, .html and .pdf list them under
  each check; on the Ready page they are chips (a click loops the place)
  and some checks get FIX ONLY THERE, one undo step.
- NIRUMASTERLAB, PROBLEM SPOTS (Ready page): the places in the mixes that
  need a mastering decision, against each song's own balance: lows piling
  up (the double kick case), a harsh top, sibilance, out of phase moments,
  level jumps, quiet passages and clipping, most important first, with
  PLAY (loops it; B for before and after at equal loudness), FIX (only at
  that place, dynamic, the rest of the song stays as it was), UNDO, FIX
  ALL and UNDO ALL. Amber marks on the Timeline's scan lane. The reports
  list the spots and the fixes made; `--render PROJECT --fix-spots` and
  `--batch ... --fix-spots` fix them before rendering.
- NIRUMASTERLAB, five steps on the Start page: 1 FILES, 2 WHAT IS IT,
  3 TRACKS AND JOINS, 4 SOUND, 5 DELIVER, each a plain question with big
  controls; the steps along the top show where you are and what is
  left, BACK and NEXT at the bottom, Alt+Left and Alt+Right (Page Up,
  Page Down) step through them and Tab, Up, Down and Enter work every
  control. WHAT IS IT has single, EP or album (AUTO from the lengths)
  and WHERE DOES IT GO tick boxes (Bandcamp, streaming, CD, 12-inch and
  7-inch vinyl, cassette) that make the matching deliverables.
- NIRUMASTERLAB, WHAT BOTHERS YOU? on the SOUND step: ten plain
  complaints (too boomy, muddy, thin, harsh, dull, sharp S sounds, too
  quiet, squashed, too wide, too narrow) move the macros a little, heard
  at once, with A/B without and with them at the same loudness.
- NIRUMASTERLAB, versions: every render keeps the settings as v1, v2...
  with a note; GO BACK to one, HEAR one or COMPARE A/B two at the same
  loudness. Kept in the project file.
- NIRUMASTERLAB, the client package: one click makes a folder and a .zip
  with MP3 previews (320 or V0, plain ASCII names), a summary (text and
  PDF: songs, times, loudness on each platform, what to listen for, the
  version notes) and a feedback sheet. READ THE CLIENT'S FEEDBACK turns
  its timed lines ("1:42 too loud", "0:24-0:31 bells too quiet") into
  notes on DELIVER and amber flags on the Timeline.
- NIRUMASTERLAB, AI ASSIST (optional, off until turned on; Ctrl+Alt+A or
  MORE > AI ASSIST), on NIRUDAW's ASSIST models, keys and levels (MANUAL
  sends nothing). Every request is shown first in WHAT WILL BE SENT and
  carries measurements and your text, never audio; names only with SEND
  NAMES. Four tasks:
  - CLIENT BRIEF: paste the client's e-mail (Swedish or English) and get
    the job as action cards: order, titles exactly as written, artist and
    album, formats, song starts (track markers) moved to the audio's
    nearest onset or gap, and special requests as notes.
  - FEEDBACK: say what you hear; the places in the music and small moves
    as cards, with level-matched A/B on every sound change.
  - EXPLAIN: checks, reports and words in plain language.
  - REPLY: a draft reply to the client with COPY and EDIT IN EDITOR.
  Every card is one undo step and follows Ctrl+Z; nothing changes
  without APPLY.
- NIRUMASTERLAB, `nirumasterlab mcp`: an MCP server for Claude Code and
  OpenCode that runs a whole job without the window (create or open a
  project, add files, analysis, checks, changes as one undo step,
  render, the report). It never deletes files and writes only the
  project and its deliverables.
- NIRUMASTERLAB, one list of notes for the job (`[[note]]`): the
  client's feedback, a brief's special requests and things to check,
  each on a song at a time or about a whole song or the release, shown
  on DELIVER and as flags on the Timeline.
- NIRUMASTERLAB, the five steps count songs: + MARKER on TRACKS AND
  JOINS starts a song at the playhead (a track marker, one undo step),
  the table lists every song with its own title, the client package has
  an MP3 and a feedback heading per song, and AI ASSIST's song starts are
  track markers too (the file stays one piece, cut on the sample). AI
  ASSIST's spots are the PROBLEM SPOTS finder's, with what helps.
- NIRUDAW ASSIST sends through the shared gate in `niruai` (no change in
  behaviour).

## 0.59.1 (2026-12-28)

- NIRUDAW 1.10.1 fixes three things found on a 46 minute album session:
  - Importing a long file kept only its first 20 minutes (48 kHz) without
    a word, the ten minute cap of the samplers. An import now reads the
    whole file, up to three hours at 96 kHz, and says so if a file is
    longer.
  - Playback could click the first time through a long recording: the
    clips are read from their files as they play, and a part of a file
    not yet in memory made the audio thread wait for the disk. A thread
    now reads every clip's next eight seconds ahead of the playhead (and
    a loop's start before the loop comes round), so the audio thread
    only reads what is already in memory.
  - Record zoomed out no further than about 600 bars. It now zooms out
    to hours, so `Z` and a double-click on the SONG row show a long
    session whole; the bar numbers and the time row thin out to every
    128, 256 or 512 bars and up to an hour.

## 0.59.0 (2026-12-28)

- NIRUDAW 1.10.0, texture clip effects (CLIP EFFECTS: Alt+right-click a
  clip or Alt+X; also PROCESS, TEXTURE and PROCESS SELECTION), each with
  a window (settings, a preview drawn over the original, PLAY), a new
  take, one undo step, on a whole clip or only a selection:
  - REVERSE REVERB: NIRUVERB backwards, a swell of 1 to 8 s (or 1 beat
    to 2 bars) into every sound; SPACE, TONE (dark to bright), DRY. The
    clip grows to the left so the hit stays on its beat.
  - TAPE STOP and TAPE START: speed and pitch ramp to a stop at the end
    or up from one at the start (0.2 to 4 s or 1/4 bar to 2 bars), with
    an INERTIA, LINEAR or QUICK curve, band-limited (no zipper). A start
    keeps the timing after the ramp, or starts from the first sound.
  - VARISPEED: 25 % to 200 % (-24 to +12 semitones and cents), pitch and
    length together; on MIDI clips the notes stretch and move.
  - FREEZE: a moment (the clip start, the play position or the
    selection) held as a steady spectral texture or a grain cloud of any
    length, with SMEAR and a slow pitch DRIFT.
  - LOFI: bits, rate (with or without anti-alias), NIRULOFI's media,
    NIRUTAPE's wow, flutter, hiss and wear, a dull top and MIX, with the
    presets CASSETTE DUB, 8-BIT, WORN VHS, RADIO and DEMO TAPE.
- NIRUDAW 1.10.0, CONSOLE without limits:
  - The CONSOLE master section has INSERTS, as every channel: the master's
    effects with their kind mark, bypass light, a click opens, a drag
    moves, `+` adds (NIRURACK and any other plugin, without switching to
    DEFAULT), +N MORE opens the FX panel, the right click gives the insert
    menu with MASTER PRESETS.... A master character reads `HEAT 50%` and
    its knob turns AMOUNT. Four rows on a laptop, six at full HD, eight on
    a tall screen.
  - The CONSOLE master also shows the loudness (M, S, I, true peak, GR)
    and the limiter's ceiling (CEIL), and the wheel works on its fader,
    HEAT, TONE, DRIFT, CEIL and AMOUNT (it scrolled the desk).
  - CONSOLE channels: an instrument track's instrument is the first
    INSERTS row (+ INSTRUMENT picks one); an effect's main control is a
    small macro knob on its row, as DEFAULT's; the word INSERTS opens the
    FX panel; the insert clicked last is the one Delete removes and Enter
    opens; a used send has a right click menu (PRE FADER, BACK TO -12 DB,
    REMOVE SEND) and turns on the wheel; the VCA tag (V1) on the scribble
    strip; the modulator mark (~) on the fader; the wide channel has the
    track's Trim knob beside PAN; a hardware insert's row says how it is;
    INPUT's Ø shows the phase as heard (DEFAULT's track Ø counts too).
  - The CONSOLE folder arrow is larger, lit in the folder's colour under
    the pointer, answers a few pixels around it, has a tooltip, and a
    closed folder says how many channels it holds (+5).
  - The FX panel can show the master (its effects, reorder, bypass,
    remove, add), and DEFAULT's "+N more" on the master opens it instead
    of acting on the hidden fourth effect.
- NIRURACK 1.0.1: `nirurack-fetch sync` succeeds quietly ("no user units
  on nifelheim yet") when the depot has no `nirurack-user` folder yet,
  instead of failing with "copying the user pack failed (rsync)"; a depot
  host that does not answer still fails, with ssh's reason. No
  `nirurack-user.sync` folder is left behind after a failure, and a stale
  one is cleared first.

- NIRUDAW 1.10.0, DENOISE and REMOVE HUM (PROCESS > CLEAN UP, and PROCESS
  SELECTION):
  - DENOISE learns a steady noise from the quietest part of the clip
    (shown on the waveform) or from a selection (LEARN NOISE FROM
    SELECTION, kept with the project for every take through the same amp)
    and takes it out: AMOUNT 6 to 30 dB, SMOOTHING, LISTEN REMOVED. A 4096
    point STFT at 48 kHz (75 % overlap, perfect reconstruction), the
    gains smoothed over frequency and both directions of time against
    musical noise, one gain for both channels, lined up to the sample.
  - REMOVE HUM: 50 Hz, 60 Hz or AUTO, 1 to 16 harmonics or BUZZ (40),
    AMOUNT. The fundamental is measured to 0.01 Hz and followed as it
    drifts, each harmonic's level and phase measured along it and
    subtracted: no notches and no phase shift, so a bass note at 49 or
    55 Hz keeps its level (within 0.5 dB, tested) and its attack.
  - Both render a new take in one undo step; a selection's result fades
    in and out over 10 ms at its edges.

- NIRUDAW 1.10.0, QUANTIZE AUDIO and warp markers:
  - QUANTIZE AUDIO has a SOURCE (DRUMS / PERCUSSION, BASS, GUITAR,
    preset from the track's name). Drums are sliced before each hit and
    moved whole (the attack is never stretched; gaps are filled with the
    ring before, looped when needed). Bass and guitar notes are found
    with a period based detector that also catches low strings (41 Hz),
    legato, distorted chords and palm mutes, and are stretched in the
    sustain by whole periods (the pitch and the attack stay).
  - Every cut is a correlation matched crossfade just before an attack:
    no dip, no bump, no click, no silence, no double attack. Measured on
    synthetic takes: drums within 0.4 ms of the grid, bass 0.0 ms (legato
    2.5 ms), guitar 0.75 ms, the spectral flux at the edits at most
    2.7 dB over the take's own, 0 frames of phase change between mics.
  - Multitrack: the clip, its edit group and the clips selected with it
    (also a `Ctrl+drag` range over several tracks) move by one plan,
    found on ALL or on one GUIDE track, so the mics stay in phase.
  - APPLY renders a new take per track from the recording (one undo
    step, the recording stays under TAKES); PREVIEW and A/B play the
    rendered guide.
  - WARP in Edit (`Shift+W`): the hits as markers on the wave. Drag one
    to move it (SNAP, `Shift` free), `Alt+click` or double-click adds one,
    `Delete` removes the one under the mouse, a double-click on a marker
    puts its hit back. One render and one undo step per drag, across the
    edit group and the selected clips; QUANTIZE AUDIO makes the same
    markers. A warped take is always rendered again from the recording.

## 0.58.0 (2026-12-28)

- NIRUDAW 1.9.0, hardware inserts:
  - HARDWARE INSERT in the plugin picker for tracks, busses and the
    master: OUT and IN channels (mono or a stereo pair), SEND, RETURN,
    MIX with the dry sound lined up, PHASE and a NAME, in its own panel
    (click the chip). Saved in the project; on a device without the
    channels it is kept but off, with the reason on the chip.
  - PING measures the round trip to the sample with a click train (every
    click must agree), stores it with the insert and reports it to the
    delay compensation. Amber chip and PING AGAIN after a device, rate or
    buffer change.
  - Safety: mutes the insert when the return stays above +6 dBFS, keeps
    rising on its own or clips, with the reason; REARM plays it again.
  - Delay compensation changes while playing crossfade at a block
    boundary (no click, the tracks stay together). Busses with latency
    are now compensated along the tracks' paths.
  - PRINT TO A NEW TRACK records a track through its hardware insert in
    real time, then bypasses the insert. Exports, stems, album, RENDER
    and FREEZE with a hardware insert on run in real time (the export
    panel says so); Escape cancels.
  - CAPTURE records the NAM training signal through the unit, lined up
    and level checked, into `~/Music/NIRUDAW/captures/<name>/`;
    `tools/nam-train.sh` trains a `.nam` locally into NIRURACK's user
    folder.
- NIRURACK 1.0.0, a new plugin and app: a rack of captured analog outboard
  gear for mixing (instruments, buses, the master). Four slots in series,
  each a unit played from its NAM captures with the unit's settings on
  arrows and the wheel, Input, Drive (compensated), Output, a latency
  aligned Mix and bypass; COLOUR ONLY on compressors; the creator, licence
  and TONE3000 link of every capture on screen. Every capture is measured
  once (pink noise at -18 dBFS, K-weighted, cached by file hash in
  `~/.cache/nirux-audio/nirurack/`) and played at that level; an optional
  reference feeds captures that state their input level at +4 dBu =
  -18 dBFS. Stereo pairs play as true stereo, the rest as linked dual mono.
  Models load on one loader thread per process and are shared between
  slots and instances; nothing allocates or locks on the audio thread. Units
  come from rack packs (`nirurack-outboard`, 40 units and 211 captures on
  NIRUX machines, never in the repo), `~/.local/share/nirux-audio/rack/user/`
  and ADD FROM TONE3000 (search and add one tone through the depot host,
  `nirurack-fetch` in a terminal); NIRU WIRE is built in. A browser with
  categories, search and favourites, level matched A/B against dry
  (Ctrl+B), 25 factory chains (a missing unit loads as an empty slot that
  names its pack), the CPU per slot. In NIRUDAW's plugin list.
- NIRUDAW 1.9.0, outboard strips and master characters:
  - 12 new factory strips with NIRURACK in front of the suite's effects:
    VOCAL VINTAGE, VOCAL TUBE, GUITAR 610, BASS MOTOWN, BASS 4-710, KICK
    FATSO, DRUM BUS FATSO, KEYS SHELFORD, DRONE IRON, LO-FI CASSETTE, MIX
    BUS SSL and MIX BUS NEVE. The 22 strips of 1.8.0 are unchanged.
  - 5 new master characters playing a captured master unit with AMOUNT
    (the rack's MIX and DRIVE, level kept): REAL TAPE, NEVE BUSS, PULTEC
    AIR, BIG SIX and MANLEY. The 1.8.0 characters and old projects are
    unchanged.
  - Without the pack `nirurack-outboard` they load and the rack passes
    dry; the STRIPS and MASTER PRESETS panels say NEEDS PACK
    nirurack-outboard.
- NIRURIG 1.4.1: a RELIC pedal (and the NAM Capture amp) can play a
  NIRURACK unit, from the installed rack packs or the rack's user folder:
  they follow the pack captures when stepping through captures (a Neve
  1073 or the Tascam 424 in front of the amp). Saved as
  `rack:<unit>/<setting>`; a unit that is not installed passes dry and
  says which pack it needs. Presets without one play as before.
- NIRURACK: its catalog of units is now shared code
  (`niruaudio::outboard`), read by NIRURACK and NIRURIG.
- niruaudio: `packs` reads pack folders and `captures.toml` (shared XDG
  paths).
- NIRUDAW 1.9.0, edit:
  - One velocity for many notes: double-click a selected note's stem in
    the velocity lane and drag, and every selected note takes the
    velocity the pointer is at (VEL 96). VELOCITY > SET... in the note
    menu, and a right click in the velocity lane (the piano roll, HITS and
    ALL DRUMS) for the VELOCITY menu, types one: 1 to 127, Up/Down step,
    Enter sets (one undo step), Escape cancels.
  - The lanes under the notes are sized one by one: drag a lane's top
    edge (Alt on the line over the lanes: the first lane), double-click
    it for the shared height back, double-click the line over the lanes
    for the default heights. Kept per track in the project (`lane_hs`;
    old projects load unchanged).
  - A click on the line over the lanes without a move no longer saves the
    default height in the track.
- NIRUDAW 1.9.0, repeatable renders:
  - NIRUMIX Unmask is the same bit for bit in every bounce: offline it
    keys by the render's own clock (the other track's band levels from
    the end of the previous block, stamped with the samples rendered),
    not the wall clock, whatever order the tracks run in, and never from
    a live instance (nor live from a bounce). Playback is unchanged.
  - The audio gate renders the block size matrix, the preset
    fingerprints and its state check offline, as a bounce: NIRUSPACE's
    response raced the preset renders, so its references held the dry
    signal only and a busy machine failed it now and then ("Small
    Chamber"). The NIRUSPACE references now hold the reverb (its sound
    did not change); NIRUREF, which passes the mix through when
    bouncing, is rendered in real time (`realtime` in gate/config.txt).
    The real-time check counts real-time renders only, and every preset
    is rendered in real time too for it and the CPU cost. The gate
    writes a bit-exact hash of every matrix and preset render
    (OUT/SLUG.hashes.txt) to compare runs and builds.
  - NIRUHOST tells hosted plugins about offline renders: `render_offline`
    sets CLAP `render` (VST3: set up again with `kOffline`) for the
    render and back to real time after (`Remote::set_offline`), so
    NIRUMASTERLAB's inserts (NIRUSPACE and every plugin that loads in the
    background) render the same every time.

## 0.57.0 (2026-12-27)

- NIRUDAW 1.8.0, strip and master presets:
  - Strip presets: a channel for one job (NIRU effects with settings,
    sends to a reverb or delay return, fader, pan, optionally colour).
    STRIP... in the track menu and the insert chips' menu, NEW TRACK FROM
    STRIP... in the empty room's menu, SAVE STRIP AS... keeps a channel
    under USER (`~/.config/nirudaw/strips`). The STRIPS panel: FACTORY,
    USER and FAVOURITES, folding categories, search, description, stars;
    REPLACE (the amp stays) or ADD, remembered. A load is one undo step,
    makes a missing return, and has a level matched A/B (Ctrl+B).
  - 22 factory strips: VOCAL CLEAN, VOCAL DARK, VOCAL WHISPER, VOCAL
    SCREAM, VOCAL BUS, GUITAR DI, GUITAR WALL L and R, GUITAR AMBIENT,
    GUITAR BUS, BASS DI, BASS DRIVE, KICK, SNARE, ROOM, DRUM BUS, PAD,
    DRONE, SYNTH LEAD, REVERB RETURN, DELAY RETURN, MIX BUS. A test
    renders each with a fitting signal: no clipping, no silence, the level
    within about 3 dB.
  - Master presets: MASTER... beside EXPORT on the master channel (every
    look). Nine targets on NIRUMASTER (TRANSPARENT, STREAMING -14 LUFS,
    LOUD, DOOM LOUD, DARK AMBIENT HEADROOM, BLACK METAL, GOTH CLUB,
    CASSETTE RELEASE, VINYL PRE) and nine stackable characters (HEAT,
    SMOOTH, GLUE, SILK, IRON, TAPE 15 IPS, TAPE 7.5 IPS, CONSOLE,
    CASSETTE), each with an AMOUNT shown and turned on its master insert
    row. AMOUNT is a host macro saved in the project (`master.look`, old
    projects load unchanged), one undo step per drag. Level matched A/B.
  - LOUD's limiter ceiling is -1 dBTP (the preset's own is -0.5).
- NIRURIG 1.4.0, LIVE:
  - MIDI control: program change picks presets (preset n of the bank list
    or song n, or switch n of the bank; Bank Select adds 128 per step),
    bank up and down, next and previous preset and song, A/B variants,
    pedal slots and the post effects on and off, an expression pedal on
    any knob (min, max, curve) or the wah, a live volume pedal, tap tempo,
    tuner and stage view. Switch modes toggle, value and momentary.
  - MIDI LEARN on every control: right click a knob, switch or toggle
    (MIDI LEARN, MIDI LEARN FOR the loaded preset, FORGET); a right click
    on a pedal's or the amp's knobs, a middle click on a pedal's
    footswitch. Mappings are global or per preset, in
    `~/.config/nirurig/midi.toml`; the eight knobs standard gives way to
    them.
  - Controller profiles on the new MIDI page: GENERIC MIDI, GENERIC 5
    SWITCH, GENERIC 10 SWITCH, BEHRINGER FCB1010 (factory), FCB1010 UNO,
    M-VAVE CHOCOLATE, MORNINGSTAR MC6, MORNINGSTAR MC8, LINE 6 FBV (MIDI),
    each default mappings and a bank size, editable.
  - Banks (4, 5 or 10 presets, your own in `~/.config/nirurig/banks.toml`
    or the library in order) and set lists (songs of one preset or several
    scenes, `~/.config/nirurig/setlists/`), made and played on the new LIVE
    page and shown in the preset browser as BANKS and SET: sources.
  - Switching without a gap: a preset picked live is made ready on a
    second rig (captures and IRs from a preload cache of the whole bank or
    set list) and crossfades in (10 to 30 ms); with SPILLOVER (default on)
    the old preset's delays and reverbs ring out. The LIVE page shows the
    preload, its memory, the switch time and the cost of two rigs.
  - STAGE view (F11, a button or a footswitch): the preset name huge in
    white on black, bank and switch, next song, tempo with tap, the
    effects' states and the footswitches; a big tuner while Tuner mute is
    on.
  - HOWL, a wah pedal (350 Hz to 2.2 kHz) for an expression pedal.
  - DUAL: the two sides are lined up in time and polarity after the cabs,
    so a mono sum no longer cancels (INDUSTRIAL 03 Conveyor Wall lost
    8.9 dB, now 1.5 dB as saved and 0.8 dB at width 100); presets without
    DUAL render bit for bit as before. It moves only on clear evidence:
    near lags (up to 16 samples at 48 kHz) as a cab IR's late start makes
    them, and a far lag or a polarity turn only when the sides match
    strongly and the mono sum rises by 3 dB or more, so two amps that
    hardly match (Drone Wall) keep the sides as they are and a render does
    not hang on the last bits of the arithmetic.
  - The standalone app passes its MIDI input to the rig.
- NIRUDAW: the live MIDI of an armed or monitored audio track reaches the
  effects that ask for it (NIRURIG), for foot controllers.
- niruaudio: `EditorSpec::param_menu` and `param_pick` (a plugin's own
  rows on a control's right click), `Plugin::live_midi`.

## 0.56.0 (2026-12-27)

- NIRUDAW 1.7.0, timing:
  - The click comes out with the mix: it, the count-in and the voice cues
    are delayed by the mix delay (plugin latency, master effects, the
    limiter's 1.5 ms look-ahead), so a hit on the grid and its click
    coincide at the outputs and a take tight to the click lands on the
    grid. It was 1.5 ms (or more) early.
  - Plugin delay compensation follows latencies that change after a
    plugin was made (`Back::Latency`): resynced while stopped; offline
    renders and exports start again with the latency known. Renders and
    exports drop the whole mix delay, so tracks with latency plugins are
    on the grid in them (they were late by the plugin latency).
  - NIRURIG reports the NAM capture latency from the start (the nominal
    48 kHz one while the capture loads) and the capture's own once
    loaded: a capture at another rate than the project is compensated.
  - TIME OFFSET per track (-100 to +100 ms, 0.1 ms steps): the track
    menu's page, the wheel on its row, a mark on the header with
    Alt+wheel. Notes and audio clips move sample accurately in playback
    and renders alike; `TrackX::time_offset_ms` (old projects: 0).
  - Drum grid: a one-sample NIRUSAMPLE on KEYS offers its root row (its
    own pitch) and puts new hits there; a short sample on the default
    trigger switches to DRUM when HITS is chosen or at the first click,
    otherwise a chip switches it with one click.
- NIRUSAMPLE: a sample under 2 s loaded into an instance on the default
  trigger becomes a drum one-shot (DRUM, Start 0) unless the trigger was
  chosen by hand (`trigger_set`, saved). The SHORT HIT hint shows for any
  short sample on KEYS. TRIM sets Start where the sound starts (-30 dB of
  the peak, 0.2 ms before); the drum hint trims too. Shift+drag moves a
  marker at 1/8 speed; S shows its time in ms while dragged.
- NIRUDAW 1.7.0, waveforms: Edit never reads a waveform on the UI
  thread. An Edit view made without the app's cache (tests, the bench)
  read it there: opening a 10 minute stereo take without its `.peaks`
  cache stalled one frame 130 to 150 ms; every Edit now asks a worker
  (first frame about 6 to 8 ms at 1920x1080). Meanwhile Edit draws a
  light centre line and "Loading the waveform", and the wave that
  arrives is the same as before. Moving to another clip (or a MIDI clip)
  before it is in stops building the old one part way unless Record also
  shows it, a file asked for by Edit and Record is built once, and an
  overview of a file that changed while it was read is dropped. An
  overview is cached under the stamp of the file it was read from (a
  file replaced while its overview was built could keep the old picture).
- Repeatable renders, the 1.7.0 audit of every plugin that loads or
  builds in the background (no change in sound or playback):
  - NIRURIG: a test renders a NAM pedal, GROTTO and the IR space twice
    offline from a fresh instance with its loader and compares bit for
    bit (they are built in the block that needs them).
  - NIRUDRUMS: the same test with a kit named after the plugin was made,
    streamed and preloaded.
  - NIRUKEYS: the same test for the sampled grand while its worker loads
    the set.

- NIRUDAW 1.7.0, Edit (MIDI and drums):
  - Band select in DRAW: `Ctrl`+drag on empty space selects (in both
    modes), `Ctrl+Shift`+drag adds, and in DRAW `Shift`+drag adds too; a
    plain click still draws. The band starts after 3 pixels, `Ctrl`+click
    on a note still splits it, and dragging a selected note moves the
    whole selection. New clips still open in DRAW.
  - The velocity lane: drag a selected note's stem up or down and every
    selected note changes by the same amount (stopping together at 1 and
    127, so the differences stay); `Alt` spreads them around their
    average, `Shift` is a quarter as fast; a readout shows the change and
    the range, and hovering a stem shows its velocity. `Ctrl`+drag in the
    lane selects the notes in that time on every key (`Ctrl+Shift` adds).
    One undo step per drag.
  - HITS: `Ctrl`+drag selects hits by rows and cells, `Ctrl`+click toggles
    one, dragging a selected hit moves the selection by cells and rows
    (`Alt` copies); selected hits are drawn lighter with a thick ring, and
    the keys and the velocity lane act on them. The selection stays on its
    hits when hits are drawn or deleted before them.
  - HITS: a VEL chip in the header sets the velocity of new hits (wheel or
    drag, 100 at the start); the last velocity set in the lane becomes it.
  - ALL DRUMS has a velocity lane: a stem per hit of every clip in the
    grid; painting, lines and stem drags over several clips are one undo
    step.
  - The line between the notes and the lanes drags to size them; the
    track keeps the height in the project (`lanes_h`, older projects load
    with the default). A drum or one-shot track starts with the velocity
    lane alone.
  - HITS: `Alt+Left`/`Alt+Right` push or pull the selected hits off the
    grid by a 128th note (`Shift`: 5 ms) instead of changing their length.
  - The hint line and the keys card follow the mode (DRAW, select, HITS,
    the velocity lane) and list the mouse gestures.

- NIRUDAW 1.7.0, drum kits:
  - MAKE KIT FROM n TRACKS (the track menu of two or more picked
    NIRUSAMPLE tracks): one NIRUDRUMS track instead of a NIRUSAMPLE per
    drum. Each drum gets a General MIDI key from its track or sample name
    (kick 36, snare 38, rim 37, clap 39, closed hat 42, open hat 46, toms
    48/45/43/41 high to low, crash 49, ride 51, other sounds free keys
    from 60), is played once by its NIRUSAMPLE (start, end, envelope,
    effects, output, at full velocity and its own pitch) into a kit
    folder in the project (`media/kits/drum-kit/drum-kit.sfz` and its
    WAVs), with the track's fader, gain and pan, and NIRUSAMPLE's
    velocity amount as `amp_veltrack`. NIRUDRUMS plays the kit's own keys
    with nothing added (no humanize, variation, room or look-ahead), so
    the kit renders as the tracks did. The clips are merged onto the keys
    (same times, lengths and velocities), the rows named after the
    samples, and the old tracks are muted in a closed KIT PARTS folder:
    one undo step.
  - NEW KIT in the sample panel (or a right click on a folder): a
    NIRUDRUMS track with the folder's drum samples as its kit, the rows
    named after the files; a folder up to 64 MB is copied into
    `media/kits/` first.
  - Kit folders in `media/kits/` count as used while a plugin names them
    (DISK, cleanup and ARCHIVE), and COLLECT points a moved project's kit
    at its own copy.
  - Fix: NIRUDRUMS faded a hit in the first block after it was loaded in
    over 10 ms (its channel faders started at silence), so an export or a
    bounce that starts on a hit lost a little of the first attack without
    look-ahead.
  - Fix: drum row names (a name given to a row in the drum grid, and the
    rows of a kit) did not parse in the messages between the window and
    the engine (JSON writes the keys as strings), so a message with them
    dropped the connection. They cross the socket now.

## 0.55.0 (2026-12-27)

- NIRURIG 1.3.0 (`RIG_VERSION`; packs can `requires = "nirurig >= 1.3"`).
  Older presets and sessions load as before and render to the same
  samples, except presets that play a NAM capture (see the DC fix
  below).
- GROTTO (IR reverb), a convolution reverb pedal for every slot (in the
  picker's REVERB group): it plays an impulse response from a pack, up to
  30 s, mono or stereo, with LENGTH (trims the IR with a smooth fade),
  TONE (darker or thinner, flat at noon), MIX and PRE (0 to 250 ms). The
  IR is `p1_ir` to `p4_ir`, `l1_ir`, `l2_ir` ("pack/stem" or a `.wav`);
  click the IR line on the pedal for the next pack IR. Zero latency,
  about 1.7 % of a core for a 20 s stereo IR at 48 kHz. A missing IR
  passes the dry signal and counts as a missing capture.
- The post reverb has an IR space: `rev_space = "IR"` plays `rev_ir` in
  stereo after the cab, Decay trims it; the IR line on POST picks it.
- Tempo sync for the pedals: `p1_sync` to `p4_sync`, `l1_sync`, `l2_sync`
  (the post delay's note values, default Off). The delay pedals' TIME and
  the rate of LATTICE, MIRAGE, COMET, ECLIPSE and LANTERN follow the
  host's tempo; LATTICE and the modulation pedals lock to the song
  position while the host plays. A SYNC chip on the pedal sets it.
- NAM captures no longer pass a DC offset: the NAM Capture amp and RELIC
  block DC (4 Hz) on the model's output, so it no longer reaches the
  reverbs and the output with the cab Off. Presets with a capture change
  below a few Hz (one pack preset with two RELICs in a row changes its
  lows by up to 1.6 dB in one band, as the second capture now gets no
  DC). HALO also blocks DC at its input after a NAM capture (it rang
  the offset into a steady tone).
- The `rigrender` example renders with a playing host at a tempo with
  `--bpm N`, and sets every capture and IR a preset names.

## 0.54.0 (2026-12-27)

- NIRURIG 1.2.0: real NAM captures in packs, a NAM pedal and four synth
  pedals. Every older preset and saved session loads and sounds exactly
  the same (all 28 factory presets and the installed packs render to the
  same samples).
- Packs can hold captures: NAM models in `<pack>/nam/*.nam` and impulse
  responses in `<pack>/irs/*.wav`, listed in `<pack>/captures.toml` and
  fetched to each machine (they are not part of the pack's files). A
  preset names one as "pack/stem": `pack_nam` for the NAM Capture amp,
  `pack_ir` for the User IR cab, `p1_nam` to `p4_nam`, `l1_nam` and
  `l2_nam` for a pedal slot.
- RELIC (NAM pedal) in every slot: a capture of a real pedal (an HM-2, a
  fuzz) with INPUT, TONE, LEVEL and MIX. Click the capture line on the
  pedal for the next pack capture.
- Synth pedals in every slot, in a new SYNTH group of the picker: SPECTER
  (envelope filter: FREQ, RESO, SENSE up or down, DECAY), LATTICE (step
  filter: RATE, DEPTH, RESO, SHAPE with LFO, GLIDE and STEPS), HALO (ring
  modulator: FREQ, DRIFT, MIX, TONE) and PULSAR (square wave synth with a
  sub octave: SUB, FILTER, ENV, LEVEL).
- A capture that is not on the machine yet never silences the rig: the
  NAM Capture amp plays THAMES in its place (on the preset's channel and
  knobs), a missing pedal capture bypasses its pedal, a missing pack IR
  plays the British 4x12. POST lists "N captures missing, run tools/t3k
  fetch" for such a pack, the browser marks the presets, and a capture
  fetched while the rig plays is picked up within a few seconds.
- The NAM Capture amp steps through the pack captures when its name is
  clicked; a file chosen below still plays (it clears the pack capture).

## 0.53.0 (2026-12-26)

- NIRURIG 1.1.0: a new preset browser, four delay pedals and four reverb
  pedals. Every older preset and saved session loads and sounds exactly
  the same.
- Preset browser on SIMPLE: a source column (Favorites, Recent, Factory,
  one entry per installed pack, User) with counts, categories that fold,
  and a search over names, categories and descriptions. The selected
  preset's description shows at the bottom. Wheel scrolling; after a click
  in it the keyboard searches, Up and Down move, Enter loads, Escape
  clears. Right click or the row's star makes a favorite.
- Delay pedals for every slot, before the amp and in the loop: Ferric
  (tape, AGE), Quartz (digital, TONE), Aurora (ambient, DIFFUSE) and Orbit
  (modern, DUCK), TIME from 20 ms to 10 s. Reverb pedals: Coil (spring),
  Obsidian (dark plate), Nebula (cloud) and Wraith (reverse). Bypass lets
  the trails ring out.
- The post DELAY has the types Ambient and Modern, a CHARACTER knob (Age,
  Diffuse or Duck), a STEREO choice (Mono, Stereo, Ping-pong, Wide) and
  LONG x5 for echoes up to 10 s, free or synced.

- NIRUDAW 1.6.6: new tracks from the empty room, quicker track menus,
  inserts and sends in every Mix look. Old projects open unchanged.
- Record: a double-click below the last track adds a track like the
  selected one (its instrument or rig and effects, the next free input);
  a right-click there offers NEW AUDIO TRACK, NEW MIDI TRACK, NEW TRACK
  WITH NIRURIG, NEW BUS, NEW FOLDER, FROM TEMPLATE... and PASTE STRIP AS A
  NEW TRACK.
- Track menu: INSERT TRACK BELOW, ADD EFFECT... (Shift+F), SHOW IN MIXER
  and ARM / DISARM; the render rows moved to RENDER / EXPORT >.
- Mix, every look: insert chips with a bypass light and a colour by kind;
  a click opens the plugin, a right-click gives OPEN, BYPASS, REPLACE...,
  REMOVE and COPY TO SELECTED CHANNELS. COMPACT shows up to four chips,
  CONSOLE up to four insert rows (three on a laptop).
- Sends show the bus's short name; an empty send offers NEW REVERB RETURN
  and NEW DELAY RETURN (a fully wet NIRUVERB or NIRUDELAY bus), then the
  existing busses.
- NIRURIG: picking a pedal opens a grouped picker (DRIVE, PITCH AND
  DYNAMICS, MODULATION, DELAY, REVERB).
- Fix: a take recorded right after arming could land one buffer early
  (the arm reached the audio thread after the record command).

## 0.52.0 (2026-12-26)

- NIRUDAW 1.6.5: I/O and tracks. Old projects open and render exactly
  as before.
- Settings has an I/O tab: which device the inputs and the outputs use,
  changeable right there, and every input and output channel with its
  number, a name you type (GUITAR DI, PHONES), MONO or STEREO (link
  1/2, 3/4 ...) and SHOWN or HIDDEN. The names are kept per device, so
  two interfaces each keep theirs. A track's IN menu and the output
  pairs show the names; a project opened on another device moves a
  track to the input with the same name (one undo step). The line under
  the project name reads "IN+OUT: device" or "IN: x · OUT: y" and opens
  the tab.
- The device list marks HDMI as a screen with outputs only, the LAPTOP
  tag is only on the computer's own sound, and the INPUT row agrees with
  the list.
- Tracks: Ctrl+click and Shift+click pick several tracks; moving into or
  out of a folder, a new folder from them, colour, size and delete then
  work on all of them in one undo step. Renaming, Tab goes on to the
  next track (Shift+Tab back), in Record and in Mix. Clips still named
  after the track take its new name. Empty SONGS, PARTS and LYRICS rows
  stay thin until used. The MOVE TO FOLDER menu no longer shows colours.
- Mix: CONSOLE channels show their effects (INSERTS: open, bypass,
  reorder, add); COMPACT has an FX chip. The top bar fits narrow windows
  without overlapping, and menus open where they fit instead of
  scrolling. The CPU popover says whether one core or several work and
  lists the heaviest plugins.
- NIRURIG 1.0.2: about 4% less CPU with exactly the same sound.

## 0.51.0 (2026-12-25)

- NIRUDAW 1.6.4: the click and audio inputs. Old projects open and
  render exactly as before.
- Right click the click button for the CLICK menu: LEVEL and ACCENT
  sliders, six sounds (BEEP, the old click and still the default, WOOD,
  STICK, CLAVE, HAT and SOFT), SUB for eighths or sixteenths, and
  PREVIEW. The same controls are in Settings, TIME, and are saved with
  the project. The expression pedal still trims the level on top.
- The click is never in a render: export, `nirudaw render`, bounce and
  freeze leave it out. Before, `nirudaw render` of a project with the
  click on included it.
- Settings, DEVICE has an INPUT row: SAME AS OUTPUT, or the inputs of
  another device with inputs. The device list marks devices with NO
  INPUTS, and NIRUDAW says so (and what to do) when the device in use
  has no inputs or a track is armed on one.

## 0.50.0 (2026-12-25)

- NIRUDAW 1.6.3 POLISH: fixes and finish from a first real session with
  1.6.2. Old projects open and render exactly as before.
- Audio interfaces whose input and output use different PipeWire
  profiles (a Scarlett 4i4 on "Analog Surround 4.0" out and "Analog
  Surround 2.1" in) are one device with both inputs and outputs. Before,
  NIRUDAW saw two devices and the chosen one had no inputs.
- NIRURIG 1.0.1: clicks now land where the controls are drawn. In 1.0 a
  click on a preset loaded one about four rows higher, and the top rows
  and many controls did nothing, most visibly at 1.5x scale. The amp
  ALBION is now THAMES (ALBION is NIRUDAW's console model); old projects
  and presets that use ALBION open with THAMES and sound the same. The
  standalone app's gear menu chooses the audio input, which input
  channels the rig hears and the audio output, and keeps the choice
  (every effect app gets this menu).
- The same click fix in NIRUTUNE (the key lock and the EDIT view did not
  answer), NIRUOMEN (the new-seed button), NIRUDRONE, NIRUSVARTSYNTH and
  NIRUPULSE (key row, macros, pads, keyboard and sound picker), with
  click tests for every plugin display.
- Repeatable renders: NIRU 4T DARKNESS, NIRUDAMB, NIRUDECAY, NIRUPULSE,
  NIRUNAM, NIRUTUNE and NIRURIG wait for what they load in the background
  (samples, kits, impulse responses, NAM models, kept loops, takes) when
  rendering offline, so the same project renders to the same file every
  time. Playback is unchanged.
- Record: track headers shorten plugin names (SVARTSYNTH, not NIRUSVA...)
  and show the full plugin and preset name on hover; clip headers never
  draw over their loop icon or take badge; SIZE and FOCUS moved to the
  toolbar; saved views (`F5` to `F8`) can be renamed.
- The clip menu fits small screens: PROCESS is grouped (TIME AND PITCH,
  ALIGN, VOCAL, CLEAN UP, MIDI AND INSTRUMENTS, CHANNELS, CROSSFADES) and
  any menu taller than the window scrolls. JOIN MIDI CLIPS (NO RENDER)
  and GLUE INTO ONE CLIP (RENDER) say what they do. Zero crossings, auto
  crossfades and inside plays on top live in Settings, TIME, Audio
  editing.
- Edit: the ADAPTIVE grid works in the piano roll and the audio editor
  too; WAVE AUTO (the default) fits a quiet take to its lane, display
  only; dB labels never touch; waveforms load in the background and a
  long clip draws much faster; the drum editor grows its rows and has a
  VELOCITY lane.
- Mix: the empty room after the last channel holds + TRACK and + BUS
  instead of blank plates, the console master shows its level in dB, and
  the header hint fits.

## 0.49.0 (2026-12-25)

- New plugin: NIRURIG 1.0, a guitar and bass rig (CLAP, VST3 and a
  standalone app that takes the audio input). Input with tuner and gate,
  four pedal slots (fourteen pedals), seven modelled tube and solid state
  amps or a NAM capture, two loop slots, cabinets with two placed mics or
  your own IR, then modulation, delay, reverb and room. DUAL runs a second
  amp and cab on the right. 28 presets, all at the same level, among them
  Metal Mara, Metal Mess, Metal Z, Metal Black, Mercy and the Fields set.
  Preset packs (presets, amps, cabs, IRs) install without a plugin update
  and show up without a restart. NIRUNAM's NAM engine is now shared with it.
- NIRUDAW 1.6.2 ARRANGE: tools for laying out bigger sessions.
- Snap: SNAP GRID, SNAP BAR or FREE (`Alt+N`), grids from 1/1 to 1/64,
  straight, triplet or dotted (`1` to `7` and `Shift+T` in Record), an
  ADAPTIVE grid that follows the zoom (`0`, the default), and magnetic
  snap: the edges of clips on other tracks, markers, the play position
  and the loop catch a move or trim. `Shift` turns the snap the other way
  for a moment.
- Glue: GLUE (`Ctrl+J`) makes one clip of the selected clips on a track,
  gaps as silence, sounding exactly as before. A time range (`Ctrl` +
  drag on an empty lane) offers GLUE TO RANGE and EXTEND CLIP TO RANGE:
  one clip per track over exactly that range, empty space included.
- Folder tracks: NEW FOLDER FROM SELECTED (`Ctrl+Shift+G`) puts tracks in
  a folder that is also their bus, with its own effects, fader and sends.
  Folders open and close, nest, and arm their tracks together.
- Hide and show: HIDE > in the track menu hides a track in Record, in Mix
  or both (`Ctrl+H`: both); it still plays. A thin row marks where tracks
  are hidden, `Ctrl+Shift+H` shows them all, and the TRACKS panel
  (`Ctrl+Alt+H`) lists every track in its folders with eyes for Record
  and Mix and a search.
- Track sizes: COMPACT, MEDIUM, LARGE and XL per track, per selection or
  for a folder with all its tracks; `Ctrl+Alt+wheel` steps the size, FIT
  (`Ctrl+Alt+F`) fills the window with the tracks shown, FOCUS (`Alt+F`)
  makes the selection large and the rest compact, and four views
  (`F5` to `F8`, save with `Shift+F5` to `Shift+F8`) keep the track
  heights, the scroll and the zoom.
- Renders that use NIRUSPACE are now the same on every run: offline it
  waits for its new space before it plays. Before, the first part of a
  render could miss the reverb by a few blocks, so two renders of the
  same project differed slightly (about -96 dB).

## 0.48.0 (2026-12-25)

- NIRUDAW 1.6.1 STUDIO: what a recording room and a mixing desk need.
  Nothing of it is on until you use it: old projects open and render
  exactly as in 1.6.0.
- Cue mixes: up to four headphone mixes, each with its own level and pan
  per track (before the fader, so the main mix never changes them).
  COPY MAIN MIX starts one from the faders, MORE ME +3 raises the armed
  tracks, CLICK puts the click in it. CUE 1 plays on the cue outputs;
  CUE 2 to 4 on their own output pairs with JACK. `Alt+Shift+C` shows a
  cue mix in Mix, where the faders and pans then set that cue. Cue mixes
  are never exported.
- The monitor section at the right of the Mix header: MONO (`Alt+M`), DIM
  (`Alt+Shift+M`, -20 dB by default), MUTE (`Ctrl+Alt+0`), PHONE
  (`Alt+Shift+P`, a small speaker check) and speaker sets A, B and C
  (`Ctrl+Alt+1` to `3`) with names and calibration trims, plus a
  correlation meter. It only changes what the speakers play: never the
  headphones and never an export. All of them can be learned on a
  controller button.
- Sidechain: NIRUCOMP, NIRUGATE and NIRUSHAPE get a KEY button in the FX
  panel to listen to another track or bus (the bass ducks under the kick).
  The key is the source after its effects and before its fader, lined up
  with the plugin delay compensation; loops are refused.
- VCA faders: NEW VCA FROM SELECTED in the track menu, FOLLOW VCA n and
  LEAVE VCA n. A VCA moves its tracks' level, mute and solo without
  touching their faders or automation, has its own automation, and shows
  in all three mixer looks. Cue mixes stay as they are when a VCA moves or
  mutes (like a send before the fader); COPY MAIN MIX takes the VCA level.
- Modulators (`Ctrl+Alt+W`, or MODULATE... in the track menu): LFO (six
  shapes, free or in time), DRIFT (a slow seeded wander), FOLLOWER (the
  level of another track, so a pad breathes with the kick) and STEPS, on
  faders, pans, sends and any automatable plugin knob, with LEARN, a live
  curve and a depth per target. Renders with modulators are the same
  every time. Keys and followers share one processing order, and a
  circle through them is refused.

## 0.47.0 (2026-12-24)

- NIRUDAW 1.6.0: ASSIST, an optional AI helper for questions, mixing and
  mastering. It is off until you turn it on in Settings > ASSIST; while it
  is off nothing is sent, no program is started and NIRUDAW looks and
  sounds exactly as 1.5.2 (old projects render bit-identically).
- Three levels: MANUAL (nothing is sent), STEP (one task at a time) and
  FULL (a whole mix setup proposed). `Ctrl+Alt+A` opens the ASSIST panel:
  ASK a question (answered from the NIRUDAW manual and the project's
  numbers), run a RECIPE, and go through the proposed changes as CARDS.
- Every request first shows WHAT WILL BE SENT: the model, the size, the
  cost estimate and the exact text. Numbers only by default; names,
  plugin settings and lyrics are opt-in, and an audio excerpt is approved
  for one request at a time (audio models only). A monthly cost cap stops
  paid requests before any key is read.
- The model reads and measures the project through NIRUDAW's tools
  (levels, eight bands, masking between tracks, loudness, true peak,
  NIRUMASTERLAB's delivery checks) and proposes changes, which are checked
  before they become cards. Level changes are relative (`change_volume`
  with `delta_db`).
- Action cards: each has its reason and a level-matched A/B (B is heard
  at the same loudness as A), and is applied on its own into an AI version
  of the project ("AI mix 1", kept in VERSIONS, never thinned). Your own
  mix is kept first; USER MIX brings it back. Every card is one undo step
  and the cards follow undo and redo. After APPLY the song is measured
  again and the card shows the change (for example masking 6.4 to 2.2 dB),
  and says so when the meters disagree with what it meant to do.
- Models in `~/.config/nirudaw/assist/models.toml`: Anthropic, OpenAI,
  Google, DeepSeek, Mistral and any openai-compatible server, with keys in
  0600 files (never in projects, logs or command lines), TEST THIS MODEL,
  FETCH MODELS and a default per task (Claude Haiku 5.5 for help, Claude
  Sonnet 5.5 for mix and master). Future models are a new entry.
- Claude Code, OpenCode and Codex work as ASSIST models on your own
  subscription, with no API key: NIRUDAW starts the program with its tools
  attached through `nirudaw mcp` and never reads the program's login. The
  same `nirudaw mcp` lets those programs drive a running NIRUDAW from a
  terminal.
- Fourteen recipes (Mix check, Full mix setup, Vocal placement, Low end,
  Gain staging, Harshness, Mono and width, Prepare for mastering, Master
  for a target, Dark ambient mix, Compare to a reference, Explain a
  plugin, How do I..., Session cleanup). EDIT and NEW RECIPE in the panel;
  a project can carry its own. A style profile from your finished songs
  keeps the advice from pulling toward a generic pop balance.
- `nirudaw assist models | test | fetch | spend | ask | recipe | cards |
  apply | skip | undo | user-mix` does the same from a terminal.

## 0.46.0 (2026-12-24)

- NIRUDAW 1.5.2: lyrics synced to the singing, drums to MIDI, clean toms,
  and a faster engine and UI on every machine.
- SYNC LYRICS (PROCESS on a vocal take) hears the take with NIRUDICTATE's
  local speech recognition (Swedish or English, nothing leaves the
  machine) and places each lyric line and word where it is sung. Lines
  typed in the lane keep their spelling; an empty lane gets the lines as
  heard. Words can be dragged one by one, and synced lines stay on the
  singing when the tempo changes.
- Comp per lyric line: comp lanes mark L1, L2 and so on, and a right-click
  under a line (or LYRIC LINES in the clip menu) picks the take for just
  that line, with the normal crossfades.
- DRUMS TO MIDI (PROCESS on a kick, snare or tom close mic) writes the
  hits as NIRUDRUMS notes, sample exact, with velocity from the level.
  Bleed from the other close mics is held back, and REPLACE or LAYER can
  swap or support the recorded drum.
- CLEAN TOMS turns the bleed between a close mic's own hits down with the
  clip's gain envelope and keeps every hit's tail. No new take: the
  envelope can be edited by hand afterwards, and a click on a mark in
  the preview opens or closes that hit.
- Faster on every machine: an AVX2 build of NIRUDAW is picked at start
  on processors that have it (2 to 8 % faster per plugin, NIRUMASTER
  30 %; NIRUAUDIO_SIMD=sse2 keeps the baseline), and the track workers
  follow the processor's layout (one per physical fast core of one cache
  group). Renders are bit-identical either way.
- The UI draws a full frame 2 to 3 times faster (Record at 1080p from
  about 19 ms to 6 ms, so no frame is over 16 ms, also on a 2-core
  laptop), Live no longer redraws its status line every frame, and
  waveform overviews are cached on disk (media/.peaks).
- A machine profile (LIGHT, STANDARD or FULL) is measured at the first
  start and sets only the UI frame rate and the buffer for new devices;
  Settings > Device shows it with RE-MEASURE. `nirudaw --bench` prints
  the measurements.
- Fixed: DRUMS TO MIDI with REPLACE muted every mic of an edit group, and
  a new track for the notes unlinked a linked part.

## 0.45.0 (2026-12-24)

- NIRUDAW 1.5.1: vocal and alignment tools, a tuning check, soundcheck,
  kept DI for Live recordings, and real time on the timeline.
- Vocal tools in PROCESS (and PROCESS SELECTION): TAME ESSES turns down
  only the band where each s or sh sits, TAME PLOSIVES the low pop of p
  and b, REMOVE CLICKS mouth and lip clicks, and CLEAN VOCAL runs clicks,
  plosives, breaths, esses and EVEN OUT VOCALS in that order with a
  switch for each. Every hit is a mark with its own amount that can be
  skipped; LISTEN REMOVED plays only what is taken away. They share the
  DSP of NIRUVOC and NIRUREPAIR (whose sound is unchanged) and render a
  new take in one undo step.
- VOCAL ALIGN locks a double or harmony to a guide syllable by syllable
  (attacks moved whole, only the vowels stretched), TIGHTEN DOUBLES
  brings two rhythm guitars together, and ALIGN PHASE finds the delay
  (to a fraction of a sample) and polarity between mics of one source and
  says what it moved and why. Each renders new takes in one undo step.
- TUNING CHECK marks the stretches of a take that are out of tune (voice,
  guitar or bass tolerances) with the note and cents; BEST TAKE weighs
  them. The marks are in the CLIP MARKS row.
- SOUNDCHECK (track menu, Ctrl+Alt+S) listens 10 seconds to the armed
  tracks and says in plain words how to set the preamp gain.
- KEEP DI: Live recordings also keep the dry input of tracks that play
  through an amp or other sound-changing effect; SWAP AMP opens the amp's
  presets for the dry takes (ordinary takes were already dry).
- Bars and real time together: a TIME row under the bars (Ctrl+Alt+T),
  a counter with bar.beat.tick and mm:ss.mmm (click to swap), GO TO
  (Ctrl+G or a click on the counter) for a bar or a time, lengths in bars
  and time for the loop, punch, selections, parts and clips, and a ruler
  tooltip with bar, time, tempo and signature. Follow playhead on/off
  (Ctrl+Shift+F) and one-time hints for the 1.5 features.
- Recording: takes start at the cursor and keep what came before as a
  hidden handle (a notch shows there is more), the growing clip starts at
  the cursor too, and REHEARSE pressed while a take is finishing starts
  when it is done.
- TEMPO FROM PLAYING changes the tempo map only over the take and keeps
  every tempo, signature and song after it; QUANTIZE AUDIO has an audible
  PREVIEW with A/B; Live and the top bar read RAMP inside a ramp, and a
  tempo typed inside a ramp sets the tempo at the playhead's bar.
- Fixed: STRETCH TO TEMPO, the tempo clip effect and PITCH rendered
  1024 samples (about 21 ms) late since 1.4.0; new renders are in time
  (takes rendered before keep their files).

## 0.44.0 (2026-12-24)

- NIRUDAW 1.5.0: record modes, tempo and signature changes anywhere, a
  cable loopback self-test, reamp, linked parts, audio quantize, tempo
  from playing and media tools.
- Record modes: a REC MODE chip next to REC (click or Ctrl+Shift+R
  cycles) chooses FROM CURSOR (default), PUNCH RANGE (the ruler range)
  or PUNCH CLIP (the selected clips' span, like an item auto-punch). The
  REC button and the status line say which. FROM CURSOR keeps the
  count-in as a hidden handle, so the clip's start can be dragged earlier
  when the player came in early. Each mode has its own pre-roll; the
  punch modes have a post-roll and stop by themselves. The punch range's
  edges drag, Alt+click on the ruler removes it, and the ruler menu sets
  it from the loop, the selected clips or a selection. REHEARSE
  (Ctrl+Shift+E) plays the punch pass with tape monitoring and records
  nothing; AUTO REVIEW (off by default) plays a punch back once. Mode,
  rehearse and punch in/out/clear are learnable for controllers. Older
  projects with a punch range record as before.
- Tempo and signature changes: right-click the TEMPO row or the ruler at
  a bar for ADD TEMPO CHANGE, ADD TEMPO RAMP TO BAR n or ADD SIGNATURE
  CHANGE, each with a small field; the wheel steps a change, Alt+click
  deletes it. Audio now stays at its time when the tempo changes (MIDI,
  parts, markers and the loop follow the bars as before). The count-in
  counts the tempo and meter where recording starts; the top bar reads
  RAMP inside a ramp and the SONGS row shows a ramp's range. MIDI file
  export keeps time on ramps; .RPP export keeps a ramp across a
  signature change.
- Loopback test: Settings > DEVICE > LOOPBACK TEST, or
  `nirudaw loopback-test`, plays known signals out of an output and
  records them back through a cable: round-trip latency, level, record
  alignment, polarity, group phase, reamp alignment, punch placement,
  grouped punch and crossfades, each PASS/FAIL/WARN/SKIP with the number
  and the limit, saved as text and JSON. USE THIS ROUND TRIP stores the
  latency as the device's record offset. Recordings are also no longer
  late by the mix's own delay (the master limiter look-ahead and plugin
  latency).
- Reamp: REAMP... in an audio track's menu plays the DI clips out of a
  chosen output and records the return as a new track grouped with the
  DI, lined up with the measured round trip; takes and punch work on it.
- Linked parts: DUPLICATE LINKED and LINK WITH... in the part menu; an
  edit inside one linked part is made in all of them in one undo step.
  Edits that would make them differ are refused with a message, never
  made silently. The part clipboard survives a restart.
- QUANTIZE AUDIO (PROCESS, or Q in Edit): hits found and moved to the
  grid with strength, swing and crossfades, one shared set of cuts for an
  edit group so the mics stay in phase, one undo step.
- TEMPO FROM PLAYING: play without a click, then build the tempo map from
  the beats found in the take (drag, add or remove beats, double or half
  time, bar line); the music stays where it was played and lines up with
  the bars.
- Media: a DISK AND MEDIA panel (space per track, take, version and
  unused file), COLLECT (copy outside files into the project) and ARCHIVE
  (a copy with only the used audio, as FLAC where lossless, no undo
  history); `nirudaw disk`, `collect` and `archive`.
- DELETE UNUSED TAKES now offers to forget only autosave versions; a
  version you saved is never touched. Every choice shows the files and
  space it frees first.
- Also: crossfade boxes in Edit's comp lanes, a CLIP MARKS row in the clip
  menu, group tags in Mix COMPACT and CONSOLE, the delete-files confirm in
  Mix and Live, and exports on the worker threads (bit-identical; projects
  with plugins that load in the background still export on one thread).

## 0.43.0 (2026-12-23)

- NIRUDAW 1.4.1: tape-style punch with take lanes, edit groups, safer
  recording and take tools.
- Punch: recording over an audio clip makes a new take on that clip,
  lined up in time, with the comp playing old, new, old; the old take
  stays on its lane and it is one undo step. Loop passes inside the
  punch range are takes too (the newest plays), and MIDI clips get a new
  comped take. The whole pass is kept in the file, so each crossfade is
  centred on the punch point with sound from both sides (default 20 ms,
  equal power). Smart boundaries (on by default) move a punch point up
  to 80 ms to a quiet place or just before the next attack. Auto punch
  has a pre-roll (2 bars) and post-roll (1 bar) with tape-style
  monitoring: playback before, the input during, playback after.
  Settings > TIME > Punch has PRE-ROLL, POST-ROLL, CROSSFADE and SMART.
- Punch on the fly: REC while playing punches in at that moment, REC again
  punches out; with the loop on, each later pass is a take in that range.
- Crossfades per comp boundary: in the Record comp lanes drag a boundary
  to move it and the edges of its box for 5 to 200 ms; the right-click
  menu has lengths and curves. Comps from 1.2 to 1.4 keep their 10 ms
  and render as before.
- Record mode per track (track menu): NEW TAKES (default, the take lanes
  open after recording) or REPLACE (tape: the old stays a hidden take).
- In new projects a clip placed wholly inside another on the same track
  plays on top with crossfades at both edges; older projects still play
  both (A CLIP INSIDE ANOTHER PLAYS ON TOP in the clip menu's PROCESS).
- Edit groups (track menu: GROUP WITH THE NEXT TRACK, WITH THE ARMED
  TRACKS, JOIN, LEAVE, UNGROUP): takes, comp swipes, crossfades, splits,
  trims, moves, nudges, slips, range edits, fades and deletes on one
  grouped clip land on the same frames on every track of the group (one
  undo step), and a punch picks one boundary for the whole group. Each
  track keeps its own files, level, polarity and channel mode.
  Ctrl+Alt+G turns group editing off for a while (GROUPS OFF chip).
- Low-latency recording (bolt button next to the click, Ctrl+Alt+L):
  armed tracks monitor without the plugins that add latency, the header
  says which (LL k/n) and they come back when the track is disarmed or
  the mode is off. Saving, rendering and exporting never see it.
- Record safety: RECORD SAFE per track (track menu, padlock on the arm
  button); a DISK chip with the recording time left while armed (amber
  under 5 minutes, red under 1), and a recording stops cleanly with its
  files finished before the disk is full (a full disk no longer loses
  the take). Clipping input is marked on the take (red flags, CLIP chip
  while recording); Alt+K jumps to the next mark.
- A tuner in the header of an armed audio track while the transport
  stands still (NIRUTUNER's detector): note, cents needle, green within
  3 cents.
- Take tools: stars (Alt+0 to Alt+5 on the take under the mouse) and a
  colour per take, shown on the comp lanes; TAKES TO TRACKS; DELETE
  UNUSED TAKES (and in all clips), then the files nothing uses can be
  deleted with the disk space shown, never files the project still
  plays. BEST TAKE also counts stars, noise and clip marks.
- Editing: range edits across several clips (Ctrl+drag over them in
  Record) in one undo step; poly aftertouch recorded, played, in MIDI
  files and in Edit's POLY AT lane; gain envelope points dragged, added
  (Shift+click) and deleted (double-click) in Record, and overlap
  crossfade handles there; STRETCH TO TEMPO, PITCH and BEST TAKE on a
  selection; chance notes sound when playback starts inside them, and
  REROLL CHANCE gives a clip a new roll; a copied part pastes into
  another project in the same window (its audio files copied along);
  FORM shows gaps no part covers; groove from audio reads up to 16 bars.
- Linked parts moved to 1.4.2.

## 0.42.0 (2026-12-23)

- NIRUDAW 1.4.0: song parts that build the song, audio and note editing.
- Song parts: a part is a section across every track, with its clips (cut
  at the part edges; audio keeps its files), automation, tempo and meter
  points, lyrics, chords and markers. Click a part to select it; Ctrl+D
  duplicates it (CHORUS 2), Ctrl+C / Ctrl+X and Ctrl+V put it in at the
  play position's bar and move the rest on, Ctrl+Shift+V pastes over what
  is there, Delete removes it and closes the gap. The part menu has
  DUPLICATE, REPEAT x2 / x4, COPY and PASTE before, after or over a part.
  Each is one undo step. A FORM row shows the parts in order as tiles:
  drag a tile to reorder the song, Alt+drag to copy it.
- The tempo line between two points can be dragged; Live shows the parts
  of the song that plays; a song jump dips the outputs for 30 ms instead
  of clicking; .RPP export writes songs as regions; the SONGS row shows a
  tempo range during a ramp.
- Right-click anywhere on a clip (audio and MIDI) opens the clip menu in
  Record, and on the wave in Edit (before, only the name strip in Record
  and nothing in Edit). The NIRUDAW version shows in the status line,
  Settings and the keys card.
- Audio editing: select part of a clip (drag in Edit, Ctrl+drag in
  Record) for DELETE (close the gap or not), SILENCE, CUT, COPY, PASTE,
  CROP, SPLIT at both edges, GAIN, NORMALIZE, FADE, REVERSE, LOOP and
  PROCESS SELECTION. S splits at the mouse, Alt+click splits, Alt+drag
  copies a clip (Record) or slips its audio (Edit), arrows nudge (grid,
  Shift 10 ms, Alt+Shift 1 ms), splits and trims snap to zero crossings
  (ZERO X). Edit's waveform: vertical zoom, dB lines, L/R apart, red clip
  marks, lit trim edges. LOOP/REPEAT really loops audio clips now.
- Audio tools (clip menu PROCESS, each with a preview and one undo step):
  STRIP SILENCE, SLICE AT TRANSIENTS, STRETCH TO TEMPO (tempo map), PITCH
  (semitones and cents), LOWER BREATHS, EVEN OUT VOCALS, MAKE AN
  INSTRUMENT (NIRUSAMPLE track with a seamless loop), BEST TAKE per
  phrase, CHANNELS (mono, left, right, swap), POLARITY. A clip gain
  envelope before the effects (Shift+click the gain line in Edit).
  Overlapping audio clips crossfade by themselves in new projects (curve
  and length per clip); older projects render bit for bit as before.
- Note editing: an inspector (Shift+I: position, length, key, velocity,
  channel, chance, ratchet; drag for relative, double-click to type) with
  the chord name; mute notes (Shift+M); SELECT by velocity, every Nth,
  from here on, invert (Ctrl+I); quantize swing, ends and lengths, groove
  from another clip or an audio drum loop, record quantize; STRUM,
  ARPEGGIO, reverse, invert, half/double speed, Ctrl+drag to stretch the
  selection; fix overlaps, remove duplicates, fill to the clip end, fixed
  length and velocity, velocity compress/expand; scale rows only
  (Shift+K); velocity colours (Shift+V) and note names when zoomed;
  Alt+click a ghost note to edit its clip.
- Per-note CHANCE and RATCHET, decided on the audio thread per loop turn
  from a hash, so every start and every export plays the same notes.
- MIDI files: drop a .mid on Record (format 0 and 1, tempo map), EXPORT AS
  MIDI FILE in the clip menu, MIDI FILE (.MID) in Export, `nirudaw export
  DIR --midi`. Controller lanes: right-click a lane name for RAMP, SINE,
  DRIFT, THIN POINTS and controllers named after the instrument's knobs; a
  PROGRAM lane. MIDI over a clip: NEW CLIP OR TAKE, MERGE (overdub, loop
  passes build up) or REPLACE (Settings > TIME).

## 0.41.0 (2026-12-23)

- NIRUDAW 1.3.0: songs, sections and a console you can hear.
- CONSOLE: Thresh, Ratio and the EQ bands switch DYN or EQ in by
  themselves (one undo step with the knob; before, the dynamics knobs did
  nothing until the small DYN IN was pressed, which was the main reason
  the desk sounded like it did little). Sections that are out draw
  dimmed. The top half of Drive is now a clearly heard colour (THD at
  Drive 80 from -27 to -22 dB, at 100 from -21.5 to -15 dB, level matched
  within about 1.3 dB); the default Drive 30 sounds as before, and strips
  saved before this (REAPER and NIRUDAW projects) keep the old curve until
  Drive is touched on the desk. An AUTO cap (auto gain), a colour LED by
  Drive, a DESK A/B cap, a clip LED and the fader dB on every channel;
  frozen channels are grey and say "FROZEN: unfreeze to change". The wide
  channel adds Attack, Release, Makeup, Mix, the Qs, the gate's Range, an
  EQ curve, three sends with pre/post, ARM, MON, OUTPUT and INSERTS.
  Right-click any channel in every Mix look for the track menu plus COPY,
  PASTE and RESET STRIP and channel presets (VOCAL, KICK, SNARE, BASS,
  DRUM BUS, PAD, GUITAR, WARM). DEFAULT and COMPACT get blanking plates.
- Tempo and meter over the song: a TEMPO row in Record (double-click adds
  a change, drag for BPM, right-click for ramps and meters). Playback,
  click, export, .RPP and MIDI clock out follow it; the top bar shows the
  tempo and meter at the playhead.
- Parts are song sections: quick names (INTRO, VERSE 1, CHORUS, BRIDGE,
  OUTRO ...), drag a part to move its music across every track, Alt+drag
  to copy it, delete it to close the gap, one click on its loop sign loops
  it. A SONG overview strip shows the whole form at any zoom, and Live
  counts the bars to the next part ("NEXT CHORUS IN 3 BARS").
- Songs in one project (a tape reel): a SONGS row above the parts with a
  name, tempo, meter and key per song. EXPORT ALBUM writes one numbered,
  tagged file per song with its own ring-out and an optional gap. Live
  shows the song and the next one, Alt+1 to 9 and Shift+Right/Left jump
  between songs at once, and a setlist entry can be a song inside a
  project.
- Right-click menus with their keys: clips in Record (split, fades with
  curves, gain, normalize, takes, render, export, loop to clip, part from
  clip, repeat, colour, show file) and notes in Edit (cut, copy, paste,
  select same pitch, quantize strength, humanize, legato, transpose, snap
  to scale, velocity set, scale and ramp, glue, vary, generate, chords,
  insert bar). The track menu has EXPORT TRACK... (with FX, dry or through
  the master; song, loop or part; WAV 24, WAV 32 float or MP3 320) and
  RENDER IN PLACE with or without effects. Export > Stems can leave tracks
  out.
- LYRICS & CHORDS lane in Record and a scrolling teleprompter in Live
  (`T`). Voice cues: with the click on, a small built-in speech synth says
  the next part a bar before it and counts in, only where the click goes,
  never into recordings or exports (Settings > TIME > Click).
- Worker threads: big projects play on several cores when one core would
  run short, bit for bit the same sound; normal projects stay on one
  thread. A stopped project costs about half the engine CPU (sleeping
  plugins and silent tracks rest).
- Drum hits: rows are named after a NIRUSAMPLE drum's sample, a clip with
  hits opens on its used rows and the grid starts at the clip. The CPU
  lamp shows a popover (DSP, engine and UI CPU, heaviest tracks, xruns
  with the last time and the likely cause; a click pins it with RESET
  XRUNS). Shift+letter keys in Edit no longer trigger the plain key.
  Status messages no longer follow you to the next view.
- NIRUSTRIP: the Drive push above, with a saved flag so old states keep
  their sound. NIRUSAMPLE: a race between the studio worker's queue and
  its busy flag (a flaky test) is gone.

## 0.40.1 (2026-12-23)

- NIRUDAW 1.2.3: a quieter engine while stopped. Once the stopped master
  has been silent for four seconds, its limiter, true peak and loudness
  meters rest (their windows are empty, their work changed nothing); the
  first sound wakes them in the same block. In the owner's project the
  stopped engine went from about 5 to about 3 percent of a core on
  othala's power-saving clock (an empty project from about 3 to under 1).
  Everything in 0.40.0 (NIRUDAW 1.2.2) below is included.

## 0.40.0 (2026-12-23)

- NIRUDAW 1.2.2: fixes and polish from the owner's first real session.
- Meters: the track meters in Record stay inside the track list (a half
  visible last track drew its meter over the Edit half and its toolbar,
  which made HITS read "TS"), and nothing that moves (meters, the playhead,
  a growing take) is drawn over a menu, tooltip, rename field or panel any
  more. A track's input shows on its meter only while the track is armed
  or monitoring, in its own cool blue with an IN mark; before, tracks with
  an input showed the room or the microphone all the time, even muted and
  stopped. The engine no longer reads the input of tracks that neither
  record nor monitor.
- Idle CPU: stopped, with a microphone on an input, the UI went from about
  33 wakeups a second to 3 to 8 (it no longer redraws for input noise).
  The plugins' worker threads (NIRUSAMPLE, NIRUSPACE, NIRUTUNE) rest after
  two seconds without work: the engine's wakeups in the owner's project
  went from about 520 to 200 a second (also in other hosts).
- The FX panel: OPEN, B (bypass), remove and swap work with one click
  (the row's own click area covered them, so only a double-click opened a
  plugin). The panel now docks at the left and the views move over beside
  it, so no toolbar is hidden under it.
- The track menu (right click a track header, or a channel name in Mix):
  DUPLICATE TRACK, DUPLICATE WITHOUT CLIPS, RENAME, FREEZE or UNFREEZE,
  SAVE AS TEMPLATE, DELETE TRACK, and one grid of colour swatches instead of
  eighteen lines of colour names; arrow keys, Return and Escape work.
- DUPLICATE TRACK (`Ctrl+Alt+D`, or `Alt` + drag a track header) copies a
  track's sound exactly (instrument and effects with their state, levels,
  sends, input, colour, automation) and its clips, right below as
  "SNARE 2", in one undo step; a test renders both and compares them.
- CONSOLE: channels grow wider when there are few, the rest of the desk is
  closed with blanking plates, and the knob names are larger and easier to
  read. Live without parts shows the song's name and how to mark parts. A
  track without a name shows its instrument's name. Busses carry a small
  BUS tag in Record and Mix instead of "BUS" in front of the name. The
  clip gain value ("+8.0 dB") sits on a small dark plate beside its line.
  `Shift+F` in Edit opens the FX panel (it toggled FOLLOW). The Edit
  toolbar fits narrow windows.

## 0.39.0 (2026-12-22)

- NIRUDAW 1.2.1: NIRUVAULT. Where the NIRUX program `niruvault` is
  installed, NIRUDAW asks it for the newest version before it opens a
  project (`niruvault open DIR --app nirudaw --json --wait 30`, on a
  worker thread: the window and the audio go on, and the project opens
  when the answer comes, at the latest after 35 seconds). The answer shows
  in the status line: "Fetched the newest version from NIRUVAULT", "Open
  on niruxwork in REAPER since 19:10" (a warning, the project still opens),
  "Changed here and elsewhere: both kept, choose in NIRUVAULT". After every
  save NIRUDAW runs `niruvault saved DIR`, and `niruvault close DIR` when it
  switches to another project or quits; both are detached and never wait.
- The project NIRUDAW starts with and setlist song changes open at once
  (a show never waits for the network); the vault is asked right after,
  and when it fetched a newer version the project is opened again only if
  nothing was changed, played or recorded yet, else the status line asks
  to open it again.
- Without `niruvault` nothing runs (`NIRUDAW_NIRUVAULT=none` turns it off,
  or names another program). Tested end to end with a fake `niruvault`
  that records its calls.

## 0.38.0 (2026-12-22)

- NIRUDAW 1.2.0: live and creativity.
- NIRUSAMPLE was silent in the owner's project. Two faults: the piano
  keys at the left of Edit (and HEAR) went to the armed track (SYNTH)
  instead of the clip's own track, and a tap shorter than an audio block
  reached the instrument as note-on and note-off at the same instant,
  which ended NIRUSAMPLE's voice before its attack began. Edit's keys,
  HEAR and the drum rows now always play the clip's track; a note-off in
  the same block as its note-on waits for the next block (MIDI keyboards,
  pads and clicks); NIRUSAMPLE holds such a note-off 5 ms in any host. When
  the keys play another (armed) track, the status line says so once. A
  test plays the owner's project (the Boss DR-55 kick, a path with spaces,
  44.1 kHz mono, a 512-frame period) from Edit, HEAR, a keyboard, an MPK
  port and a clip.
- Setlist in Live: projects in a queue (`setlist.json`), the next song
  made ready (plugins and audio) while the current one plays, a song
  change in about 40 ms with a 30 ms fade, `Shift+Right` / `Shift+Left`,
  FCB1010 programs 18 and 19 and MPK pads in bank B; a song band at the
  top of Live and a setlist panel (`S`).
- Show mode (`Ctrl+Shift+L`): deletes, new tracks, tempo changes, undo,
  open and the like are refused by the engine with a clear message; a
  big CPU headroom warning from 70 % (red from 85 %) of the heaviest
  block; a big stage view (`V` in Live) readable from a distance.
- Good moments: `G` in Live, `Ctrl+M` anywhere, the marker pedal or an MPK
  pad drop a GOOD n marker in the project and in a running Live
  recording's `markers.txt`; `Ctrl+Alt+M` lists them to jump to.
- Part morphing: SNAP keeps the mixer and the plugins' continuous knobs
  for a part, MORPH IN glides into it over 1 to 16 bars while playing
  (allocation-free in the audio thread).
- MIDI clock in: follow an external clock (an MPC One): start, stop,
  continue, song position and tempo (a fit over 96 ticks), with a
  FOLLOWING / CLOCK / NO CLOCK chip; Settings, MIDI.
- Song arrangement: insert, delete and copy bars across every track,
  automation, marker, part, loop and tempo change (`Ctrl+Insert`,
  `Ctrl+Delete`, `Alt+D`, and menus on parts and the ruler), one undo
  step each; a copied part is named one up (VERSE 2).
- Comping (`Alt+T`): a clip's takes as lanes, swipe the best sections
  into a comp with 10 ms crossfades; audio and MIDI; undoable.
- Clip effects (`Alt+X`, or Alt + right click): reverse, half speed,
  stretch x4 to x50 (Paulstretch style), transpose; rendered on a worker
  into a new take, the original kept.
- Retro capture (`Alt+R`): the last two minutes (off to 5 minutes) of
  every armed or monitored audio input are always kept; one key makes
  them clips where they were played.
- Generate in Edit (`Shift+G`, `Alt+G`, `Alt+Shift+G`): NIRUOMEN's
  generator writes a suggestion over the clip or a range (style, key,
  scale, density, register, seed), one undo step.
- Preset variation: the VARY die on a track header (`Alt+V`) nudges the
  continuous parameters by an amount (wheel), never output, tuning or
  switches; one undo step.
- Slow automation shapes: RAMP, SINE and DRIFT over whole bars in one
  drag (period 1 to 32 bars), one undo step.
- Reference A/B in Mix: drop a song on Mix, `Ctrl+Alt+R` switches at the
  same place, loudness-matched to the mix; never exported or recorded.
- Motion: the zoom keys glide in Record and Edit, closed panels slide out,
  and the meters fall by time like a needle. Nothing animates at rest.
- Worker threads for tracks were built and measured (a 64-track project's
  DSP load from 85 % to 22 %, bit-identical) but are not in this release:
  they would have rewritten the default audio loop for a feature that had
  to stay off by default. They move to NIRUDAW 1.3.
- Tests: the owner's NIRUSAMPLE project, setlist preload and change, show
  mode, good moments, clock in on a virtual ALSA port, retro capture,
  morphing, bar inserts, deletes and copies, comps, clip effects renders,
  preset variation, the reference never exported; the audio thread
  allocates nothing through all of them.

## 0.37.0 (2026-12-22)

- NIRUDAW 1.1.0: a mixer that looks like a desk, HEAT, MP3, drum mode,
  the sample panel, versions and the undo list.
- Mix has three looks, `V` or the buttons at its top left, kept per screen
  setup: DEFAULT, COMPACT (narrow strips for many tracks) and CONSOLE, a
  vintage desk on NIRUSTRIP: a channel strip per track with VU and gain
  reduction needles, the desk model with its panel colour (ALBION, REGENT,
  COAST, VALVE, ROOK, GARAGE, PORTA, IRON), a larger channel on a click of
  its name, SET EVERY CHANNEL TO THIS DESK, and blanking plates. NIRUSTRIP
  is added to a track the first time one of its knobs is touched (one undo
  step).
- HEAT in the master strip: an analogue desk's colour summed across the
  mix (a channel per track with its own tolerance, DRIFT, and the bus),
  TONE, NOISE that follows the music, XTALK, and A/B at the same loudness.
  Export keeps HEAT; off costs nothing; the same at any block size.
- Macro knobs on the mixer's effect slots: the plugin's main control,
  undoable and written as automation like the plugin's own knob. The
  engine sets plugin parameters from the window for both (one undo step
  per drag, safe with automation).
- MP3 export: MP3 320 (CBR) or MP3 V0, with title and ARTIST tags, through
  the system's LAME library loaded at run time (greyed with a hint when it
  is missing).
- Drum mode in Edit (`Shift+D`, HITS): a grid of hits for NIRUPULSE,
  NIRUDRUMS, NIRUBEAT and NIRUSAMPLE drums, named rows, accents, USED ROWS,
  and ALL DRUMS: every drum track in one grid.
- The sample panel (`B` in Record): MUSIC, DRUMS and LIBRARY; click a sound
  to hear it, drag it onto an audio track to import it or anywhere else
  for a new NIRUSAMPLE track with the sound loaded (short sounds as drum
  hits).
- Versions of a project (`Ctrl+Alt+O`): autosave versions thinned out over
  time, at most 200 MB, RESTORE as one undo step that keeps the current
  state first. The undo history list (`Ctrl+Alt+Z`, or a right click on
  undo or redo). Track templates: SAVE AS TEMPLATE, and a TEMPLATE tab in
  the new track panel with Kick, Snare, Hat, Drone bass, Dark pad and
  Vocal.
- Sixteen named colours for tracks, and a colour of its own for a clip, a
  marker or a part (`Ctrl` + right click). With the plugins' cheeks setting
  on, wooden cheeks beside Record and Edit and a wooden frame round the
  CONSOLE.
- The hardware checklist (Settings, DEVICE, TEST): what to try on a
  UMC1820, Scarlett, Mbox, the laptop's sound, an MPK mini 3, a
  nanoKONTROL2 and an FCB1010, ticked by hand and remembered; the same
  lists in docs/NIRUDAW.md. BACK on the test page works again.
- A new track starts on NO PRESET (the plugin's default sound) unless you
  choose a preset. NIRUSAMPLE: a sample shorter than two seconds in a
  granular, frozen, slow or looping setting shows a hint on its screen
  that sets the Classic drum one-shot with one click (no dialog); the
  trigger Drum plays a hit to its end on a short note. HEAR in Edit holds the note
  while the mouse button is down.
- Live recording says in red when the disk lost audio or a file failed,
  instead of keeping quiet.
- Tests: NIRUSAMPLE makes sound in the engine (loaded in a project, from
  the library, as drum hits across three tracks), parameter set and the
  strip on first touch, HEAT at any block size and without allocations,
  MP3 when LAME is there, a dropped sample, and a stress test (ignored by
  default) with 64 tracks recorded live.

## 0.36.0 (2026-12-21)

- NIRUDAW 1.0.3: instruments, presets and effects on every track, a
  hardware check, and the items moved from 1.0.2.
- Track headers in Record: the instrument (click opens its window, right
  click or Ctrl+click swaps it), the preset `◀ name ▶` (the arrows and the
  wheel step; click the name for a searchable list with favorites and
  recent presets, shared with the plugin windows) and `FX n` (a dot when a
  plugin is bypassed). Audio tracks and busses show the FX button.
- The FX panel slides out at the left: the instrument, then the effects,
  with bypass, OPEN, remove, drag to reorder, `+ ADD EFFECT`, and RENDER,
  FREEZE and UNFREEZE.
- Keys: `F` opens the selected track's instrument (an audio track's first
  effect), `Shift+F` the FX panel, `Ctrl+Left` and `Ctrl+Right` step
  presets; PREVIOUS PRESET and NEXT PRESET can be learned on a controller.
  `W` goes to the start (as `Home`). `F3` is the Mix view in Live too;
  panic is `Ctrl+Escape`, the FCB1010's pedal 9 in Live (19 elsewhere) or a
  learned button. `Shift+N` renames a clip, `Shift+Z` zooms to the
  selection in Record and Edit, `+` and `-` zoom in Edit.
- A preset change is one undo step, saved in the project, and writes no
  automation. Plugin windows: one per plugin, toggled, kept above NIRUDAW,
  open across view changes, at the position they had on that screen setup.
- A new track picks the instrument and then its preset in one flow.
- Render or freeze a track to audio: a new audio track takes over the
  fader, pan, sends and their automation; the source is muted (freeze also
  bypasses its plugins). Unfreeze brings it back. One undo step each.
- Repeat a MIDI clip with the loop mark at its top right corner; the
  repeats play the clip's notes and are drawn dimmed. A right click on an
  empty instrument lane offers NEW MIDI CLIP. New MIDI clips are named
  after the track and take ("SYNTH T2").
- Edit: HEAR (on at the start, `A`) plays a short note when you draw, move
  or pick one; STEP (`Insert`) writes notes and chords from a MIDI keyboard
  at a cursor that moves one grid step, `0` is a rest.
- Settings, DEVICE, TEST: a tone on one output at a time (-24 dBFS by
  default), live meters on every input, the latency measurement, and the
  MIDI inputs with an activity lamp, naming the MPK mini 3, nanoKONTROL2,
  NIRUX nanoKONTROL2 and FCB1010. The first start (no `devices.json`)
  offers the test after the device pick; never with `NIRUDAW_AUDIO` set.
- Not in this release: macro knobs per FX slot in Mix (the engine has no
  message to set a plugin parameter from the window yet; moved to 1.1).

## 0.35.0 (2026-12-21)

- NIRUDAW 1.0.2: recording, keys and controllers.
- Live recording: while it records, the take grows on its track the way
  REAPER shows it. The engine's writer thread (never the audio thread)
  sends min/max peaks every 10 ms; the window draws the growing waveform
  in the record colour, with the same envelope as the finished clip, and
  the notes of a MIDI take as they are played (with loop recording, the
  pass going on now).
- REAPER's studio recording keys: `E` records, and while recording throws
  the take away and records again from the same start (with pre-roll and
  count-in); `Alt+E` stops and keeps the take; `Shift+E` keeps it and
  records again, a new take on the same clip. Editing the selected clip
  moved from `E` to `Enter` (and double-click, and `F2`).
- New MIDI clips: drag on an empty part of an instrument lane and the clip
  follows in whole bars (Alt: the grid), with its length shown as you
  drag; let go and it opens in Edit with draw mode on. Double-click an
  empty lane for one bar; `Insert` makes one on the selected instrument
  track at the play position (or the loop).
- Every key can be changed: Settings, KEYS lists every action with
  search, its key and its controller. Click a key and press the new one;
  a key in use offers SWAP or TAKE. RESET puts one key back, RESET ALL
  every key; LEARN and FORGET bind the action to a controller. Changes
  are kept in `~/.config/nirudaw/keys.toml`, readable and editable by
  hand. The `?` card shows the keys as they are now.
- Behringer FCB1010: outside Live the pedals are reaper-suite's studio
  map (record or again, stop and keep, keep and again, play, undo, click,
  count-in, rewind, loop, marker, tracks, arm, monitoring, mute, solo,
  takes, panic), so the same board records in REAPER and NIRUDAW. In Live
  the show map stays.
- KORG nanoKONTROL2: the strips follow the selected track in banks of
  eight; record works as `E`. With NIRUNANOK2 running NIRUDAW listens to
  its port only (never both), and NIRUNANOK2 0.2.0 hands the box to
  NIRUDAW while NIRUDAW has the focus.
- AKAI MPK mini 3: with "MPK pads choose parts" (Settings, Controllers)
  pads 1 to 8 choose the parts in Live.
- Note names inside the piano roll's notes are larger and black or white
  by the note's colour. The status line shows what is going on: the
  recording time, MIDI learn, automation writing, the loop, where MIDI
  from a keyboard goes, and whether the project is saved.
- Tests: the FCB1010, the nanoKONTROL2 (through the NIRUX port) and the
  MPK mini 3 end to end against the engine on virtual ALSA sequencer
  ports, live peaks and stacked takes, the new clip gestures, the key
  file and its conflicts.

## 0.34.0 (2026-12-21)

- NIRUDAW 1.0.1, a polish release. Everything is drawn smooth
  (anti-aliased) at any zoom and at scale 2: waveforms are filled min/max
  envelopes (interpolated when zoomed in past the peaks), controller and
  automation lines are smooth curves, and grid lines, the playhead and the
  part edges sit on whole pixels so they stay sharp.
- The position, tempo, meter and loudness figures use clean
  seven-segment digits (a 0 no longer reads as an 8: ENSAMVERK's 70 BPM
  showed as "78"). The Live clock is in large smooth type. The small
  labels of the top bar, the meter scales and the mixer are bigger, for a
  1366x768 laptop.
- Track headers have clear icons (arm, input monitoring with AUTO and
  OFF marks, mute, solo, automation lanes); rest the mouse on one and a
  tooltip says what it does and its key. The piano roll header says KEY C
  and TRIPLET. The piano keys are a real keyboard (seams, black keys,
  C labels) and light up for the hovered and the played key.
- Record clips: MIDI clips show their notes (and a drone's mod wheel),
  audio clips their waveform, under a clean header.
- Mix: the strips share the width, so there is no gap before the master,
  and while playing the window sends only what changed (the meters and
  the clock). Measured while playing at 1920x1080, the window uses about
  40 % less CPU than 1.0.0 in Mix and Record, 30 % less in Live and half
  in Edit.
- `?` in any view shows every key of that view and the keys that work
  everywhere. The status line no longer repeats the CPU and dropouts of
  the top bar, and each view's hint line is short.
- F2 with no clip chosen opens the selected clip, the selected track's
  clip under the play position, or the song's.
- Playing from the middle of a clip starts the notes held there, with
  their controllers and pitch bend (chase), so a long drone sounds at
  once after a jump, a loop or a Live part change.
- ENSAMVERK starts as a sketch you can play: a drone with a breathing mod
  wheel, a chord texture, a slow procession on the pulse, a melody in
  CORE and two volume lanes.

## 0.33.0 (2026-12-21)

- NIRUDAW 1.0.0, a new app (`nirudaw`, NIRUDAW in the launcher): the
  lean DAW of NIRUX AUDIO. It records, edits, mixes and plays live with
  the thirty-seven NIRUX AUDIO plugins, every one hosted inside NIRUDAW
  (no plugin scanning, no third-party plugins). The engine and the window
  are two programs: the sound goes on when the window crashes, and the
  window comes back by itself. The audio thread never allocates or
  locks (a test proves it), renders are the same at any block size, and
  silent plugins sleep (as in a CLAP host), so an open ENSAMVERK project
  that is not playing uses about 6 % of one core on othala. The window
  shows its first frame in about 80 ms and uses nothing while nothing
  moves.
- Four views on F1 to F4: RECORD (tracks, timeline, song parts, markers,
  loop and punch, clips with notes and waveforms, automation lanes), EDIT
  (a keyboard-first piano roll with scale highlight and lock, ghost notes,
  quantize with strength, humanize, legato, and lanes for velocity, the
  mod wheel, pitch bend, K1 to K8 and aftertouch; the audio clip editor
  with trims, fades and gain), MIX (input gain, instrument and effect
  slots, sends before or after the fader, pan, fader, mute, solo, phase,
  meters, busses, a master with loudness, true peak and a limiter) and
  LIVE (the song parts played on stage: hold a part until a pedal or a
  key, then change on the bar, at the part's end or with a crossfade; a
  red button records every track and the master). Any view can have its
  own window, remembered per screen setup.
- Recording: arm, input monitoring, click and count-in (to the main or a
  headphone output), pre-roll, punch in and out, loop recording with a
  take per pass, crash-safe 32-bit float WAV, latency compensation from a
  measured round trip; MIDI always captured (Shift+R makes a clip of the
  last phrase).
- Automation of volume, pan, sends and every plugin parameter, drawn, or
  written while it plays (TOUCH or LATCH) from the faders on screen or on
  a nanoKONTROL2, a plugin's own knobs, and the MPK mini 3's knobs and
  mod wheel; one undo step per pass. Undo and redo for everything,
  autosave and versions.
- Projects in `~/Music/NIRUDAW/<name>/` (JSON and media), from three
  templates: Empty, one synth and one audio track, and ENSAMVERK (DRONE,
  MELODY, PULSE and TEXTURE with the ROOM, TAPE, GRID and DIRT busses and
  four parts).
- Export of the mix, a region or stems with their tails, as WAV 24-bit,
  WAV 32-bit float or FLAC 24-bit, with optional loudness normalize (never
  above -1 dB true peak), and the project as a REAPER project (`.RPP`)
  with the same plugins. No MP3 (there is no good enough encoder that
  NIRUX AUDIO can build in).
- Audio devices through JACK (PipeWire) with every input and a headphone
  pair, or ALSA; one profile per interface (rate, buffer, channel names,
  latency) remembered by itself. Controllers without setup: the AKAI MPK
  mini 3, the KORG nanoKONTROL2 (also through NIRUNANOK2) and the
  Behringer FCB1010, MIDI learn, hot-plug, MIDI clock out to a chosen
  output. A backup laptop can follow the main one over the network or a
  cable and take over at once.
- niruio: a multi-channel JACK stream (`multi`), a virtual MIDI keyboard
  for tests, and MIDI clock to outputs chosen by name.

## 0.32.0 (2026-12-20)

- NIRUSVARTSYNTH, a new instrument (CLAP, VST3 and the app
  `nirusvartsynth`): the room is the instrument. Eight impossible
  resonating objects (Salt Cistern, Corroded Firmament, Lamplost Shaft,
  Iron Sternum, Icebound Knell, Harp Over the Well, Marrow Flute, Basalt
  Larynx) are struck, bowed, scraped or breathed into by velocity, the mod
  wheel (joystick up) and aftertouch; the bed morphs between two of them.
  Two parts: VEIL, the bed (below the split, on its own MIDI channel, or
  latched from the melody with Hold; it lives on and slowly evolves, with
  a PHANTOM sub that implies a root an octave or two below) and WRAITH,
  the melody (glide, legato, mono, pitch bend), which makes the bed's
  object sing along where the pitches relate (sympathetic strings). A
  SHADOW field of dark noise lies under both with every played note
  carved out of it; the bed darkens, the shadow and the hall step back
  under the melody (Duck). GHOST remembers the melody's phrases and plays
  some back minutes later, slower, softer, detuned and half forgotten.
  Drive (transformer, fuzz, transistor fuzz), bit rot, an analog
  bucket-brigade echo with pitch drag, a crumbling digital echo and a
  hall from a coffin to an abyss with freeze and a sinking tail.
  Everything is tuned to one root (set, or following the bed's lowest
  note) and scale. Eight macros on the hardware standard (K1 to K8: Veil
  Depth, Shadow, Rot, Space, Wraith Body, Ghost, Drive, Darker), MIDI
  learn for each macro, and pads (channel 10): Hold, Strike, Freeze,
  Ghost, Omen (a new dark sound), Next object, Sink, Hush on bank A, the
  eight objects on bank B. 63 presets in thirteen categories, all at -18
  LUFS, every name new to the suite (a test compares them with every
  preset and patch name in the repository).

## 0.31.0 (2026-12-18)

- NIRU SYNC: the standalone apps (NIRUDRONE, NIRUPULSE, NIRU 4T DARKNESS,
  NIRUDAMB) share one tempo, one beat and one PLAY without a host. SYNC:
  AUTO (the default) or OFF in each app's bottom bar and on SETUP, with a
  line such as `LEAD 72 BPM` or `FOLLOW 72 BPM · BAR 3.2`. The first app
  leads, the last tempo change wins, PLAY and STOP reach every app, and
  when the leader quits the next one carries on without a jump. Two apps
  measured 2 to 11 µs apart (median), 26 µs at worst. Own protocol over
  UDP on 127.0.0.1 (no Ableton Link); LAN mode (multicast, off by
  default) on SETUP. `NIRUAPP_SYNC=off` turns it off for a run.
- MIDI clock out: CLOCK OUT on SETUP (LEADER by default, ALWAYS or OFF)
  sends MIDI clock, Start and Stop to the hardware MIDI outputs, ahead by
  the audio latency, so an AKAI MPK mini 3's arpeggiator (Clock set to
  External) or other gear plays in time with the apps. MIDI clock in
  still works and then leads the whole group.
- NIRUPULSE: Repeat Grid (Key, Beat). On Beat (the default) the repeats
  of a held pad land on the song's grid lines while the host plays (in
  the app with NIRU SYNC, always). Projects saved before 0.31 load on Key.
- NIRU 4T DARKNESS uses less CPU (about 6 to 10% on the heaviest
  presets) with the same sound to the bit: the shared engines run their
  stereo oversampling and tape filters side by side, the piano bank
  renders in runs, and the synth skips work whose inputs did not change.
  Every plugin's golden fingerprint is unchanged.
- Tests: the nirubeat kit test keeps the user's own presets out, and the
  nirusample PipeWire capture tests use fake tools without changing PATH
  (both were flaky under a parallel run).

## 0.30.0 (2026-12-18)

- Hardware controllers without MIDI learn: eight knobs sending CC 70 to
  77 (on any channel, as an AKAI MPK mini 3 does out of the box) move the
  eight main controls K1 to K8 of NIRUDRONE, NIRUPULSE, NIRUSOUNDSCAPES,
  NIRUMOOD, NIRU 4T DARKNESS, NIRUDAMB and NIRUDECAY. Soft takeover: a
  knob takes a control over only when it reaches its value, so nothing
  jumps; the editor shows the K tag on each of these controls, lit while
  it moves and with an arrow up or down while the knob has to catch up.
  The moves reach the host as parameter changes (automation). A CC that
  NIRUDAMB's own MIDI learn holds stays with it. NIRUDECAY (an effect)
  gets a MIDI input for this.
- NIRUDRONE: pitch bend is now a slow, dark glide (Bend Glide, 4 s by
  default, down to a fifth below, darker and lower in cutoff the further
  it bends). Pads 44 to 51 on the Pad Channel (10 by default) play eight
  Arc events by hand: Break, Silence, Sub drop, Fifth, Freeze (held),
  Swell, Sink and Storm; the keys on other channels still play those
  notes. Arc Depth sets how strongly the Arc shapes the piece (K6).
- NIRUPULSE: notes 44 to 51 (pad bank B) on the Ghost Channel (10 by
  default, the Ghosts knob) play the eight pads as ghosts (softer, darker,
  a step lower), where no pad is set to those notes. The
  sustain pedal holds: a pad let go while the pedal is down keeps
  repeating until the pedal comes up.
- The apps NIRUDRONE, NIRUPULSE and NIRU 4T DARKNESS listen to every
  hardware keyboard and controller by default (AUTO in the MIDI list),
  also one plugged in after the start, and never connect other programs'
  or virtual ports by themselves. A port picked in the list stays picked;
  a settings file from before 0.30 (which always said "all inputs") moves
  to AUTO. The NIRUDAMB app takes the knobs too.
- Compatibility: the three new NIRUDRONE parameters and NIRUPULSE's
  Ghost Channel are appended. A project saved before 0.30 keeps the quick
  bend and no pad or ghost channel, so it sounds as before; golden
  fingerprints are unchanged.

## 0.29.0 (2026-12-18)

- NIRUDRONE 2.0 (CLAP and VST3 instrument, and new: the standalone app
  `nirudrone` with a desktop entry). Pick a preset, hold a key, and it
  sounds finished.
- Five macros as the main controls, each with a line of text: Darkness,
  Texture (grit, grain and noise), Motion, Distance (near and dry to far
  in the space) and Decay (worn tape, sagging level and short gaps).
- The Arc: a form over 3 to 30 minutes, or 16 to 256 bars at the host's
  tempo: Descent, Ritual Rising, Storm and Void, Ebb, Long Night. It moves
  the filter and the darkness, brings layers in and out, glides a fifth
  in, drops the sub a step on the scale, thickens the events, freezes,
  breathes and falls silent at set moments. It follows the song position
  while the host plays (a bounce equals the playback) and the Seed (the
  same piece every time). A timeline shows where it is and what comes
  next.
- Five new sources: grains (a cloud of tiny tuned noise grains), choir
  (voices through wandering vowels that erode and sag), abyss (a sine
  folded down to 27 to 55 Hz with drift), strings (bowed strings that
  sing into feedback) and weather (rain, a howling wind, thunder far off).
  Every layer can be switched off and on.
- Key and Scale: Follow (the default, guessed from the held notes) or set
  (minor, phrygian, locrian, harmonic minor, double harmonic, Drone).
  Played notes always set the pitch; the key only steers what the drone
  adds itself (scale chimes, the Arc's fifth and its moves, the sub's
  step down).
- MIDI: the mod wheel now adds Darkness (in 1.x it added a swell),
  aftertouch adds Motion, the sustain pedal holds and now also freezes
  the drift. Freeze is also a switch.
- The editor is 900 x 600 in three levels: MAIN (the life screen with
  meters for all ten layers, the key, the five macros, the Arc), SOUND
  (layers and events) and SHAPE (life, envelope, tone, space, key), a
  keyboard row on every page and hover help everywhere.
- The app: PLAY plays a whole Arc from the key's root without MIDI, HOLD,
  RECORD to ~/Music/NIRUDRONE/, a MIDI input picker, computer keys (Z to
  M and comma one octave, Shift an octave up, arrows move the octave,
  printed on the keys), a SETUP page, the last session restored.
- 57 presets in twelve worlds (new: Abyss, Storm, Ruins), the 37 new ones
  levelled with BS.1770 loudness to the 1.x presets' median. The twenty
  1.x presets are unchanged.
- Compatibility: the parameters are appended with neutral defaults, so
  1.x projects and presets render the same samples as before (checked
  bit for bit on 48 random settings and every 1.x preset). NIRUDAMB, which
  plays the same engine, is unchanged (golden fingerprints).
- The output stage now takes its settings at the 32-sample control steps,
  so the Arc and the controllers move it at the same samples whatever the
  block size.

## 0.28.0 (2026-12-17)

- New instrument NIRUPULSE (`nirupulse`, CLAP and VST3 instrument, and
  the standalone app `nirupulse` with a desktop entry): big ambient
  percussion played from MIDI, every hit a small soundscape. Eight pads,
  each one of thirty original synthesized models in seven groups (skins,
  metal, wood and bone, earth and weather, industrial, body, noir) or the
  player's own samples (WAV, FLAC, OGG, MP3; dropped on a pad or browsed;
  trimmed and levelled; up to four layers by velocity, round robin or at
  random). Per pad: pitch, decay, tone, reverse (synthesized pads are
  baked backwards off the beat), distance (pre-delay, darkening, far
  echoes, reverb), 1 to 12 players, a tempo swell that lands the hit on
  the beat, pan, drive, filter sweep, choke groups A to D, velocity and
  vary; level and sends to the master's delay and reverb. Four macros
  (Distance, Size, Darkness, Decay). Master: Drive (tape, tube, rust),
  Sweep, Tape Delay, Abyss Reverb (up to 60 s, freeze), Degrade and Glue,
  a 28 Hz low cut and a ceiling at -0.3 dBFS. Hold to repeat every 1/4,
  1/2, 1 or 2 bars in time with the host. Mod wheel and aftertouch push
  the hits away, pitch bend bends them while they ring. Note map C1 to G1
  (36 to 43, middle C 60 called C3), white keys C3 to C4, or learned per
  pad. Main out plus eight stereo pad outputs. Save kit as a folder with
  copies of its sounds, Load kit, Find missing by name, size and content,
  relink. 41 factory kits in eight worlds, all at -20 LUFS with the level
  phrase. Pages KIT, PAD and FX (the app adds SETUP), hover help on
  every control.
- Shared app host `crates/niruapp`: the standalone host NIRU 4T DARKNESS
  had (JACK or ALSA, MIDI inputs, clock in, recording, the session, one
  instance per user) is now generic over `AppPlugin`; NIRU 4T DARKNESS
  and NIRUPULSE use it.
- Shared sample kit helpers `niruaudio::samplekit` (names, layers, file
  signatures, Find again, copying into a kit folder), moved out of
  NIRUDAMB, which re-exports them (its golden fingerprints are unchanged).
- The editor kit: more pages than tabs (`page_count`, `page_tab`,
  `tab_page`: one page per pad under one PAD tab), and files dropped on
  an embedded editor (`accept_drops`, XDND in the host's window).
- `Inst::retune` (pitch bend for NIRUBEAT's drum building block) and
  `Reverb::silence` (all sound off clears the pre-delay too): additive.

## 0.27.1 (2026-12-17)

- External plugins: NIRUX AUDIO installs TONE3000 0.0.14 (third-party,
  MIT, https://github.com/tone-3000/tone3000-plugin), a NAM guitar and bass
  amp plugin (CLAP, VST3, LV2) and standalone app, from its authors'
  release at a pinned version and SHA-256, for x86_64 and aarch64. It is
  not NIRUX code and is installed unchanged. The installer downloads and
  checks it, refuses archives with links or paths outside their folder,
  takes over a copy installed by hand and never fails the NIRUX AUDIO
  install over it (it warns and the next update tries again).
- `nirux-audio external [list|status|install|update|remove]`. `remove`
  deletes only what it installed (never your own TONE3000 presets, its
  settings or log) and turns the plugin off, so updates leave it out;
  `install` turns it on again. `NIRUX_AUDIO_EXTERNAL=off` skips all
  external plugins in one install. `list` and `doctor` show them, and
  warn when libcurl, ALSA or FreeType are missing.
- `./uninstall.sh` also removes the external plugins it installed.
- tests/external.sh tests the external plugin commands against a fake
  release (in CI).

## 0.27.0 (2026-12-17)

- New effect NIRUDECAY (`nirudecay`, CLAP and VST3): time-based
  disintegration. A captured loop (by hand, or when the transport starts;
  1/2 to 16 bars on the grid or 0.5 to 32 free seconds) plays on and
  wears a little on every pass, like a tape loop eroding, until only a
  ghost remains: high loss, level loss, oxide flakes that grow into gaps,
  wow, flutter and drift, pitch sag, a rising noise floor, stereo
  collapse and saturation. Four media of its own (Ferric Loop, Worn
  Cassette, Wax Acetate, Steel Wire). The wear runs over 1 to 60 minutes
  of playing or 2 to 256 passes, or is set by hand and automated; Freeze,
  Rewind and Reset. Print writes each worn pass back onto the loop
  (generation loss), Overdub records the input onto it. Seamless loop
  seams, a DC blocker, soft ceilings on every write and a safety limiter.
  The loop audio and its wear are kept in the project (up to 32 s of
  stereo, written by a helper thread). 18 presets.
- New MIDI effect NIRUOMEN (`niruomen`, CLAP note effect and VST3 MIDI
  effect): a slow generative composer. Melody, voice-led chords, bass and
  a pedal tone in a key (18 scales), each on its own MIDI channel; notes
  in bars, rests and long silences, phrases that return and change
  (Memory, Vary), degree weights, Leap, Range, Tie, Humanize. Host or free
  clock, seeded and reproducible (a locate lands in the same phrase,
  Lock repeats a cycle, a New Seed button), Follow root or chord from the
  input, Thru, Hold. It ends every note it started when the transport
  stops or jumps, on Run off, on a change that moves what plays and on
  bypass. The screen shows four bars played and four to come. 16 presets.
- The plugin kit can send notes: `Plugin::note_output` and
  `Plugin::take_notes`, a note output port in CLAP and an event output
  bus in VST3. The kit tracks every note a plugin sent and ends those
  still sounding when processing stops, the plugin is reset or
  deactivated.
- Shared music helpers (`niruaudio::music`): scales, note names, seeds and
  the seeded hash, used by NIRUDAMB (its golden fingerprints are
  unchanged), NIRUDRONE's engine and NIRUOMEN.
- Listening renders: `niruaudio::rack` (feature `snap`) runs one plugin
  offline with a preset, settings, notes in and out as text or MIDI
  files; `rack_*` examples for NIRUOMEN, NIRUDECAY, NIRUKEYS and NIRU 4T
  DARKNESS chain them in steps, and NIRUMASTERLAB's `level` example
  levels the results to one loudness.
- NIRU 4T DARKNESS: the loader thread never waits in the kernel for the
  hand-offs it shares with the audio thread (samples, old audio, bounce
  buffers); it tries again after 100 us instead, so the audio thread
  never has to wake it (a rare futex call the audio gate caught).

## 0.26.0 (2026-12-16)

- New instrument and app NIRU 4T DARKNESS (`niru4tdarkness`, CLAP and
  VST3, instrument): a four-track composing and sound-design instrument
  for dark ambient, noir and slow death industrial. Eleven sources in six
  variants each (Abyss, Choir, Bowed Metal, Felt Piano, Vibraphone,
  Strings, Muted Brass, Upright Bass, Wavetable, Tape Loop, Atmosphere),
  four macros, filter, envelopes up to 60 s, two effect slots per track
  (tape, BBD chorus, lo-fi, soft drive, spring, freeze, granular), a
  cassette console (trim, three-band EQ, reverb and delay sends, pan,
  fader, mute, solo, arm), a master with reverb to 60 s with freeze and a
  falling shimmer, tape delay, tape machine, glue and soft limiter. Eight
  morphing snapshots, Mutate, Bounce like a four-track (kept in the
  project), scale lock, layered, split or per-channel MIDI. Main out plus
  one stereo out per track. 62 presets in twelve categories (drone, noir,
  ritual, industrial, choir, metal, keys, strings, bass, atmosphere, tape
  and song kits), 15 of them with morphing snapshots, all at about the
  same loudness. The app: JACK or ALSA, MIDI picker and
  hot-plug, MIDI clock in, LIVE page, recording to 32-bit WAV in
  `~/Music/NIRU4TDARKNESS/`, the session back at the next start.
- New modal engine for bowed, scraped and struck metal and the upright bass.
- Shared engines: NIRUVERB's reverb, NIRUTAPE's tape, NIRUKEYS' and
  NIRUSYNTH's engines, NIRUDAMB's Ambience, sampler, stretcher, audio
  decoders and loop text codec moved into `niruaudio` (feature `engines`,
  `decoders`), the app lock and MIDI clock in into `niruio`. The plugins
  that own them re-export them; their golden fingerprints are unchanged.
- The editor kit has an optional header logo (`EditorSpec::logo`), so a
  plugin can show a name with spaces while its bundle name has none.

## 0.25.0 (2026-12-16)

- Wood cheeks on every plugin: a narrow walnut cheek (13 logical pixels,
  scaled with the editor) on each side, outside the panel. The window is
  wider by the two cheeks; the panel is drawn and placed exactly as
  before, and the mouse is moved by the cheek width before the editor
  sees it, so every control is hit where it always was. The wood is drawn
  once per size and scale and kept as ready X11 pixels (sent on Expose
  and resize only, nothing per frame). The grain, knot and screws come
  from a seed made of the plugin's name, so each plugin has its own piece.
- New shared setting `cheeks = "walnut" | "ebony" | "off"` in
  `~/.config/nirux-audio/config.toml` (default walnut; the plugins keep it
  when they rewrite the file). "off" gives the old window size and
  pixels. Open windows follow a change at once and report the new size
  to the host (CLAP `request_resize`, VST3 `resizeView`, LV2 `ui:resize`),
  as a scale change does; `get_size`/`getSize` include the cheeks.
  NIRUDAMB (its own cheeks) and NIRUMASTERLAB are left out.
- Snapshots: `NIRUAUDIO_SNAP_CHEEKS=walnut|ebony` draws the cheeks around
  the `examples/snap` pictures.
- Tests: an embedded editor sits between its cheeks (window size, panel
  pixels one cheek in, the cached wood on both sides, turning them off
  shrinks the window and tells the host); niruhost opens NIRUEQ (CLAP)
  and NIRUTAPE (VST3), switches walnut, off and ebony and checks that the
  host's window and the plugin's window follow (1006 to 980 pixels wide
  for NIRUEQ at 100 %); hosttest clicks move by the cheek width.

## 0.24.0 (2026-12-13)

- NIRUDAMB: All Notes Off (CC 123) is now a note-off for every note. Held,
  sustained, latched and RITUAL notes, and the old patch's tail, end with
  their normal release and the effect tails ring out (the loopers stop,
  as before).
  Until now CC 123 worked as the panic and stopped the voices at once.
  All Sound Off (CC 120) stays the hard stop: every voice and every tail
  (delay, reverb, shimmer, freeze, Space, PULSE, the loopers) fades to
  silence within 5 ms, without a click, and starts afresh. The same on
  the controller path and on the kit's `NoteKind::AllOff`. The MIDI help
  line says so. Tests compare CC 123 with letting the keys go, the pedal
  coming up and latched notes, and CC 120 with CC 123.
- NIRUDAMB: a hung-note fix. Changing a channel's Pitch, or its source
  within one engine (Drone to Metal, Choir to Strings), while keys were
  held sent the old notes' releases to a slot that engine never plays, so
  those notes hung after the keys came up (only a panic stopped them).
  Found because the audio gate's fuzz, which ends with All Notes Off, now
  relies on the normal releases. Test added.
- Spectral Freeze (NIRUDAMB's FX slot, spread mode): a frame's work is cut
  into 22 even pieces instead of 10 (the FFTs in two halves, the analysis,
  resynthesis and overlap-add in two halves of the bins or samples), and
  the overlap-add masks instead of dividing. The output is bit for bit the
  same (goldens unchanged). On othala at 64-sample blocks the module's own
  p99 went from 3.45 to 4.15 % of the block's time to 3.00 to 3.15 %
  (three rounds each); Frozen Hymn as a whole measured p99 12.9 to 17.7 %
  before and 12.7 to 13.8 % after.
- Kit: `Fft::run_half` does half of a transform (both halves are the whole
  transform bit for bit, tested).

## 0.23.0 (2026-12-12)

- NIRUDAMB: REGISTER, darker by default. A global transpose at note
  level (no audio pitch-shifting) in semitones, octaves or, with KEY on,
  scale steps, so notes stay in key. It moves every channel's notes, the
  keyboard, RITUAL's own notes and PULSE's pitched voices (PULSE takes the
  shift only, within 12 semitones, without ceiling and floor). CEILING and
  FLOOR fold notes above or below by octaves until they are inside; chords
  and RITUAL respect them. The Input source, the loopers, Resample and a
  Sample channel in Fixed mode are recorded audio and are not moved.
  RITUAL can sink: over the Fall and Tide arcs (or every arc) the register
  goes down in key towards the end, up to two octaves. DESCENT can drive
  it: notes go down in scale steps as DESCENT rises. On the RITUAL page
  (KEY and RITUAL) and on LIVE; MIDI learnable like every knob.
- NIRUDAMB: an app-wide default register on the SETUP page, used by the
  plugin too (`~/.config/nirux-audio/nirudamb/register.conf`). It ships
  darker than before: 3 semitones down, ceiling C4, floor C1, chosen by
  measuring every factory patch (see NOTES: the high-hand centroid went
  from a median 631 Hz to 449 Hz, the share above 2 kHz from 4.2 % to
  1.1 %, and the 120 to 400 Hz share went down, not up). **Patches, set
  lists and projects without a register of their own (every one made
  before 0.23) follow this default, so they now play 3 semitones lower
  and under C4.** Turn Own on in a patch to give it its own register, or
  set the default back to 0 and the ceiling to the top in SETUP for the
  0.22 sound. `NIRUDAMB_DEFAULTS=builtin` ignores the file.
- NIRUDAMB factory patches: Distant Signal, Whiteout and Live Opening
  made less bright (Character and filter); RITUAL sink in Event Horizon,
  Astral Tide, Live Afterglow and Live Coda; DESCENT register in Live
  Descent, Sunless Void, Live Coda and Distant Thunder; Iron Lung, Pump
  Station, Night Shift, Rusted Psalter, Smoke Room Shuffle and Precinct
  Tape re-trimmed for loudness at the new default. Golden renders
  re-blessed for the new default register.
- NIRUDAMB: custom PULSE kits done right, on the new KIT page.
  - A pad is named after its file, tidied (numbering, pack codes,
    brackets and take suffixes go; underscores and dashes become spaces;
    shortened to fit, the full name on hover); clearing the sample brings
    the built-in name back. Rename with F2 or a double-click (an empty name
    goes back to the file's); an own name stays when the sample changes.
    Names are stored in the patch, set and project, are undoable and mark
    the project changed. They show on the PULSE lanes, the voice panel,
    KIT, the key map and the help.
  - FOLDER AS KIT: files go to the lanes by a rule table of drum words and
    short forms (kick, snare, hat, tom, clap or rim, percussion, shaker,
    cymbal, metal, noise and FX); the rest fill free lanes. A preview lets
    you move files between lanes and hear them first. WAV, AIFF, FLAC, Ogg
    and MP3.
  - Kits are saved and loaded on their own (`~/.config/nirux-audio/
    nirudamb/kits/NAME.kit`), with names, edits and a path relative to the
    kit.
  - Missing samples are marked in red (lanes, KIT, channel pages) and
    named on the LCD; FIND AGAIN looks nearby and in moved folders by file
    name, then size and content.
  - COLLECT copies every sample of the patch (and the open set's patches
    and the Space IR) into a folder and rewrites the paths, relative to the
    set, so the set moves to another machine. Set lists resolve relative
    paths from their own folder.
  - A click on a pad plays it at once, transport stopped or not.
  - Per pad: start, end, reverse, fade in and out on a waveform, baked off
    the audio thread.
  - Round robin from names (kick_1, kick_2 or kick-a, kick-b): up to 8
    layers in one pad, in turn or random.
  - CHOP TO PULSE: a looper's loop, a file or a recording of the input is
    cut at its hits (sensitivity, 1 to 8 slices, each auditioned) into a
    new kit. FIELD records the input for 2 to 60 seconds and chops it.
- NIRUDAMB: Ambience, a new source with six synthesized places that never
  repeat: Iron Wind, Far Engine, Tin Rain, Shortwave, Deep Earth and Cave
  Drip. Their tuned parts follow the channel's note, so KEY and REGISTER
  move them; Character and Motion shape each one; RITUAL fades and morphs
  them like any channel and DESCENT brings an ambience layer forward as it
  goes down. Each costs under 1 % of an othala core. Four new patches:
  Rust Gale Vigil, Drowned Relay, Tin Roof Requiem and Grotto of Echoes
  (57 patches).
  Ambience is added at the end of each channel's Source list, so saved
  patches and CLAP automation keep their meaning; VST3 automation of a
  Source (stored normalised) moves.
- NIRUDAMB: a plugin now keeps its loops in the project (REAPER and every
  host): each loop is stored compressed in the plugin's state, up to about
  32 seconds of stereo; a loop that was playing plays again from the next
  bar line when the project opens. The app keeps them as before.
- NIRUDAMB: a patch change while a key is held no longer leaves a note
  hanging when the new patch's key differs (found by the CI while REGISTER
  made every patch's rule active).
- NIRUDAMB: Darkness no longer clicks when it is turned up from 0 (its
  filters fade in over the first 2 %).
- NIRUDAMB: the F1 sheet fills its columns in turn and tightens its lines
  a little when it is full.
- Kit (PULSE engine): a pad can play a part of its sample (round robin
  layers); NIRUBEAT renders as before.

## 0.22.0 (2026-12-12)

- NIRUDAMB: decaying memory loopers, one per channel (the new LOOPS page).
  A looper records its channel, the audio input or the mix from the next
  bar line for 1 to 8 bars and plays it in step with the bars; every pass
  wears it a little more (Decay, and the Wear: Tape, Dust, Drown or Ghost:
  the highs go, wow and flutter grow, hiss and dust creep in, the pitch
  wanders, the level sinks), unless Hold is on. Record, overdub, play,
  stop and clear on the page, with Ctrl+1 to 6 (Ctrl+Shift clears), or
  from a pedal or controller learned with a right-click (the sustain pedal
  too). The loopers belong to the rig and play on through patch changes;
  MIX and LIVE show them. The app keeps the loops with its session; in a
  plugin they are not stored (see NOTES). Buffers are made by the loader
  when a looper first records; the audio thread never allocates.
- NIRUDAMB: DESCENT, one macro that takes the patch down: darker, further
  away, thinner and more worn. Each patch gets a mapping made from itself,
  or its own (ASSIGN, turn the knobs, DONE). DESCENT never edits a
  parameter, and at 0 a patch sounds exactly as before. Learnable for an
  expression pedal.
- NIRUDAMB: gestures. Four per patch record DESCENT, or any knob, over 1
  to 8 bars and play it as a loop in step with the bars; DUB lets a hand
  write over it, and without DUB a hand comes first. Stored in the patch.
- NIRUDAMB: the LOOPS and DESCENT pages, with F1 help for both. A channel's
  stem (0.21) includes its looper.
- Kit: a page tab's name too wide for its tab (NIRUDAMB's DESCENT) is set
  tighter and smaller instead of running under the lamp.
- Gate: pluginval's per-test watchdog is 3 minutes instead of 30 seconds.
  On the shared CI runner, with every plugin gated at once, NIRUSAMPLE's
  processing at 192 kHz and 16-sample blocks sometimes went past 30
  seconds and failed the run. Real-time safety is still checked by the
  gate's own realtime and cpu checks.

## 0.21.0 (2026-12-12)

- NIRUDAMB: RITUAL. One switch (on the new RITUAL page, or R on the
  RITUAL and LIVE pages) lets the patch play on its own for 10 to 40
  minutes: in four-bar phrases it moves between the patch's scenes,
  fades channels and PULSE in and out over two to eight bars and moves
  the harmony within the key, following an arc (Rise, Arc, Plateau,
  Fall, Tide) and an Activity amount. The same seed gives the same
  ritual; a jump in the host's timeline lands on it. It can hold a root
  or a chord in the key itself, and at the end hold, repeat or go to the
  next patch. A fader, mute or scene moved by hand (on screen, learned
  MIDI or keyswitch) comes first for two phrases. In a host it follows
  the transport; in the app its own clock. The page shows the arc, the
  playhead, the next change and each fade; LIVE has a RITUAL line. Every
  factory patch has a ritual setup; it is off until switched on.
- NIRUDAMB: KEY. Root, mode (Aeolian, Dorian, Phrygian, Locrian, Harmonic
  minor, Phrygian dominant, Hungarian minor, Double harmonic, Octatonic,
  Dark five), Snap or Ignore for keys off the scale, dark chord voicings
  from the mode (Fifth, Triad, Sus, Seventh, Cluster, Open, Abyss) and a
  slow harmonic Drift that RITUAL drives when it runs. Channels, PULSE's
  tuned voices and the keyboard follow. Off by default: old patches and
  projects play exactly as before. All of it can be MIDI learned.
- NIRUDAMB: the Spectral Freeze FX slot spreads each frame's FFT work
  over the following blocks instead of doing it in one. The sound is the
  same, 10.7 ms later (the wet signal already came 43 ms late); at 64
  frame blocks Frozen Hymn's p99 block cost fell from about 24 to 42 %
  to 14.5 to 20 %, the slot alone from 15.5 to 24 % to 3.6 to 5.2 %.
- Kit: CC 120 (All Sound Off) is now its own message, apart from CC 123
  (All Notes Off). In NIRUDAMB, CC 123 lets the notes go and the tails
  ring as before; CC 120 fades everything to silence in 5 ms and clears
  every tail (reverb, delay, Space, Freeze, PULSE's bus). The other
  instruments stop at once on both, as before.
- Kit: the unsaved mark (`*` in the LCD, and in the app's title) now also
  follows data edits (PULSE steps, scenes, routing) and MIDI learn, and a
  learn made on the audio thread reaches the host as a changed project
  (CLAP through a main-thread callback, VST3 when the host next calls in,
  also with the editor closed).
- NIRUDAMB app: stem recording. With RECORD STEMS on (SETUP; 24-bit or
  32-bit float, remembered), RECORD writes `~/Music/NIRUDAMB/<time>
  <patch>/` with the mix, channels 1 to 6, PULSE and the FX return as
  stereo WAV files that all start on the first bar line after RECORD, and
  a `session.txt` (tempo and whether it changed, time signature, key,
  patch, set, rate, format, files). One lock-free ring from the audio
  thread, a writer thread for the disk, lost frames counted, a full disk
  ends the take cleanly; `--stems` records from the start. Tests: each
  stem nulls against the channel's (and PULSE's) own output, stems sum to
  the mix within -120 dB with a flat master bus, the take starts on the
  bar with every file the same length, both formats are valid WAV,
  `session.txt`, and no allocation on the audio thread while recording.

## 0.20.0 (2026-12-11)

Phase 2 of the NIRUDAMB 0.19.0 audit.

- NIRUDAMB: undo and redo (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y) now cover PULSE
  steps (a paint stroke is one step), pattern lengths and resolution, the
  scene pattern map, stored and cleared scenes, the MIDI routing matrix,
  pedal triggers, MIDI learn and trigger learn, and removing a learn
  mapping. Patch loads, program changes and loaded states are not undo
  steps.
- Kit: an editor edit of a data word marks the host project changed (CLAP
  `mark_dirty` on the main thread, VST3 `setDirty`), so the host asks to
  save it.
- NIRUDAMB: scenes now also hold Distance, Shimmer, Freeze, Space, Space
  Mix, Breath, Breath Rate, each channel's FX slot and Stretch, and
  PULSE's level, mute, sends and bus. Old patches and projects play as
  before: their scenes leave these to the patch. In a morph an FX type,
  Freeze, Space room or Breath Rate switches at the start, and a switch to
  Off waits for the end, without clicks.
- NIRUDAMB: in a morph a mute crosses over: a channel (or PULSE) a scene
  brings in is unmuted at the start and one it takes out is muted at the
  end. It was the other way round, so a channel let in by one scene and
  muted by the next played only a short burst (Dead Satellite, Reactor
  Floor).
- NIRUDAMB: Effects and Pulse patches move FX amounts, Space Mix, Breath,
  Distance or the PULSE bus per scene; Frozen Hymn's scene 4 freezes the
  reverb.
- NIRUDAMB: factory patches play at about the same loudness (-17 LUFS
  within 3 LU, except Live Opening and Live Input; the spread was -26.9 to
  -13.2). Ossuary Rite, Smoke and Neon, Smoke Room Shuffle and Procession
  of Bones are quieter; Pump Station, Iron Lung, Pressure Pump, Folded
  Dark, Ring of Saturn, Whiteout and a few others are louder. A test keeps
  it so (CI runs it on its own).
- NIRUDAMB: a PULSE step set ahead of the play position is heard in the
  same pass (it waited for the next pass).
- NIRUDAMB: PULSE and the sampler follow the time signature: the host's
  (CLAP and VST3, with its bar start) or the app's METER on LIVE (4/4,
  3/4, 5/4, 6/8, 7/8, 2/4, 12/8). Pattern changes, fills, variations,
  loop starts and Resample lengths fall on its bar lines.
- NIRUDAMB: PULSE has its own stereo out ("PULSE", the seventh aux port)
  with Output Main, Main+Own or Own on the PULSE page.
- NIRUDAMB: the LIVE page shows PULSE's pattern and bar (with VAR or FILL)
  or PULSE STOPPED, and the meter.
- NIRUDAMB: a late swung or ratcheted hit is kept across a change of step
  size, two editor clicks in one block both play, MIDI ports keep their
  slots after 64 different names, and note-offs always fit in a full note
  queue.
- NIRUDAMB: no more one-sample tick when Evolve lifts a channel's Drive
  off zero (the shaper fades in; the strip's filters crossfade when they
  switch).
- NIRUDAMB: Space rooms are made in the background two seconds after the
  instance starts (up to 96 kHz), and a room chosen before it is ready no
  longer leaves Space silent: the room playing goes on until it arrives.
- Space convolver (NIRUDAMB, NIRUSPACE): the large FFTs are spread evenly
  over blocks, so p99 at 64-frame blocks drops from about 20 % to 5 % of
  the block; the output is bit-identical.
- Audio gate: the fuzz check listens for quiet with the transport stopped
  and for the plugin's declared tail (8 to 75 s).
- NIRUDAMB app: only one runs per user; a second start brings the first
  window up (exit code 3).
- NIRUDAMB app: no window (no X display) is said on the terminal and as a
  desktop notification, with exit code 4, instead of playing silently
  without one; `--no-gui` still plays without a window.
- NIRUDAMB app: SETUP's XRUNS counts with JACK through PipeWire (process
  callbacks that overrun their period count; PipeWire's libjack never
  reported them).
- NIRUDAMB app: SETUP lists raw hw: and HDMI outputs only with ADVANCED;
  the output and input lists scroll.
- NIRUDAMB app: with `--midi none` (or one `--midi` device) the devices
  not heard show OFF; turning one on keeps the others off.
- NIRUDAMB app: a fresh start (no session) opens Init with its name and
  place in the bank.
- NIRUDAMB app: the MIDI page is one routing view, the devices' table
  with the MIDI channel each channel, PULSE and Global listen to under its
  column (the plugin keeps its per-MIDI-channel grid).
- Kit: a window tile smaller than the editor at 0.75 shrinks it to fit
  (down to 0.5) instead of cutting it off.
- NIRUDAMB: the PULSE page draws only the playhead and the voices' names
  while PULSE plays (8.6 ms to 0.5 ms a step at 980x560); the names'
  flash falls again; the editor no longer copies its widget list every
  frame.
- NIRUDAMB: the F1 sheet names the METER setting and PULSE's Output, and
  a heading no longer ends a column.

## 0.19.1 (2026-12-11)

Fixes from the NIRUDAMB 0.19.0 audit.

- NIRUDAMB: Shimmer Down no longer runs away. Its octave-down return is
  high-passed at 35 Hz and held by a limiter and a soft clip inside the
  loop, and a non-finite reverb or shimmer state starts both afresh. Grain
  Reliquary and Backward Liturgy with a chord held used to fall to -100 dB
  after about 12 seconds and then to silence; every patch now holds a chord
  for 60 seconds without going quiet, and the shimmer tail still dies away
  after the keys are let go.
- NIRUDAMB app: MIDI clock is followed between ticks. The song position
  runs on from block to block along the clock's smoothed tempo instead of
  standing still between ticks, so PULSE plays every step once and on time
  (it doubled or lost hits and was up to 21 ms off at 1024 frames). Song
  Position Pointer is honoured, so Continue resumes from the right place.
  MIDI input is time stamped by the ALSA sequencer when it arrives.
- NIRUDAMB app: `--set FILE` opens the set list on its first patch (it
  kept the last session's sound).
- NIRUDAMB: notes played on the computer keyboard (KEYS) end when the
  window loses the keyboard focus (they stuck after Alt+Tab).
- NIRUDAMB app: a MIDI keyboard unplugged while keys or the sustain pedal
  are down lets them go.
- NIRUDAMB: the octave and velocity under KEYS are no longer hidden by the
  - and + buttons, and the key map's lane names and octave names are larger.
- Kit: a help text too long for the LCD wraps onto two lines in a smaller
  font between the arrows and the star instead of running over them.

## 0.19.0 (2026-12-11)

- NIRUDAMB: PULSE, a rhythm channel and a seventh strip on MIX. Eight dark
  drum voices (frame drum, large ritual drum, low tom and taiko, bones and
  sticks, chains and metal, sub heartbeat, industrial clank, distant hit
  and thunder), four synthesized sounds each or a WAV (loaded off the
  audio thread), NIRUBEAT kit import, per voice tune, decay, tone, drive,
  pan, level, mute, choke group, velocity sensitivity and an FX send. A
  step sequencer with 16 to 64 steps and a length per voice, four step
  sizes, velocity, chance and ratchet per step, swing and humanize;
  patterns per scene that change on the next bar, a fill and a variation.
  A drum bus with tape or tube saturation, an old 12 or 8-bit sampler at
  26, 22 or 11 kHz, crush, cassette wear (no crackle), pump, a resonant
  filter with a tempo sweep, a short room, softened attacks, an FX slot
  and sends to the master delay and reverb. Sample-accurate with the
  host's transport and tempo, or the app's tempo, tap and MIDI clock. Run,
  mute, fill and variation from keyswitches, pedals, the routing and the
  computer keyboard; eight keys can play the voices live.
- NIRUDAMB: an FX slot per channel (Grain Cloud, Abyss Pitch, Metal,
  Ritual Voice, Reverse Swell, Spectral Freeze, Ring Mod, Wavefolder,
  Decay); Distance, Shimmer Down, Freeze, Space (convolved rooms or your
  own IR) and Breath on the master; the audio input as a source; Resample
  of 1 to 16 bars into a looping sample; Stretch for samples.
- NIRUDAMB: a key map on MIX and LIVE played with the mouse, KEYS (the
  computer keyboard plays), a sound picker on each channel plate, an F1
  help sheet, undo and redo, MIDI routing per device (app) or per MIDI
  channel (plugin), pedal triggers with latch and learn. A laptop alone
  plays a whole set.
- NIRUDAMB: the mouse lands where it points at every window size and
  scale (the editor took display coordinates as editor ones on MIX); every
  page has a mouse test.
- NIRUDAMB: 23 new patches: Live Input and Live Resample, eleven Effects
  patches and ten Pulse patches; three patches got a quiet PULSE layer.
- Kit: NIRUBEAT's step clock and drum building blocks moved into
  `niruaudio::engines::beat` (NIRUBEAT renders bit-identical), with the
  PULSE voices, the PULSE drum bus and NIRUBEAT kit reading. The clock
  gained four-hit ratchets.

## 0.18.0 (2026-12-11)

- NIRUDAMB, a new instrument and standalone app: a dark ambient scene
  console. Six channels, each a source (drone, choir, strings, low brass,
  bowed metal, sub and tremor, six textures or your own WAV) with pitch,
  filter, drive, tape, pan, fader, two sends, mute and solo, a key range,
  gate, latch or one-shot, and Evolve (seeded walks). A master bus with a
  tempo delay, a large dark reverb, chorus or drift, distortion, a synced
  sweep and tremolo (1/32 to 16 bars), tape wow, flutter and hiss, and the
  Darkness macro. Eight morphing scenes per patch, set lists, program
  change, keyswitches, MIDI learn, click-free patch changes, main plus six
  channel outputs, 30 patches with scenes. The app plays it through
  JACK/PipeWire or ALSA with a MIDI keyboard picker (real names, hot-plug,
  remembered), a LIVE page, tap tempo, MIDI clock, panic, full screen,
  recording and the last session restored.
- The engines of NIRUDRONE, NIRUSOUNDSCAPES, NIRUDELAY and NIRUFX moved
  into the kit (`niruaudio::engines`) so NIRUDAMB shares them; the four
  plugins sound exactly as before (golden renders unchanged).
- Kit: parameters changed by the audio thread reach CLAP hosts as events;
  instruments receive aftertouch, poly aftertouch and program change.
- NIRUIO (the apps' audio and MIDI) is its own crate; NIRUMASTERLAB uses
  it unchanged. Its tests that open JACK need `NIRUIO_TEST_JACK=1`, so a
  plain `cargo test` never joins a desktop's live audio graph.

## 0.17.1 (2026-12-08)

- No more clicks when these are automated or turned (the audio gate's
  sweep now passes for every plugin, 0 warnings):
  - NIRUMASTERLAB Weight: swept through zero it takes away the low cut it
    adds below zero, and the cut now fades out over 20 ms instead of
    stepping to flat (that left a click 40 dB over the music). The same
    holds when Low cut is turned to Off.
  - NIRUBEAT Tape: the amount glides (20 ms), the head bump and high loss
    follow it, and below 5 % the tape filters fade in and out with the
    amount instead of switching at once.
  - NIRUVERB Swell: a new Swell spread crossfades in over 20 ms instead of
    gliding the input taps (a fast glide pitched them far off).
- Saved projects, presets and renders at a steady setting sound exactly
  as before (the golden renders are unchanged).
- Tests: the CPU cost checks of NIRUSAMPLE and NIRUDARK hold on a busy
  machine. They count thread CPU time, take the best of three rounds and
  divide by how much slower a fixed reference workload runs right then,
  so a loaded CI runner passes and a plugin that got slower still fails.

## 0.17.0 (2026-12-08)

- NIRUKEYS: Grand (sampled), a ninth instrument and the new default: the
  Salamander Grand Piano V3 (Yamaha C5, Alexander Holm, CC BY 3.0) in 8
  velocity layers with release noises. With its pack installed a new
  NIRUKEYS (and Init) plays the sampled grand, otherwise exactly the
  modelled grand with a quiet hint on the screen. Saved projects and
  presets keep the instrument they name.
- The pack is installed separately with `nirux-audio piano install` (113
  MB, SHA-256 checked; `remove` and `status` too; `doctor` reports it). It
  is the release piano-salamander-1, made by `tools/piano-pack.sh`.
- Half a second of every note in RAM (31 MB, shared by every instance),
  the rest streamed from disk on a worker thread, nothing on the audio
  thread but atomics; offline renders wait for the samples. Hammer, Felt,
  soft pedal, Decay, Stretch, the pedals, Release noise, Resonance and
  every effect work on it. Two presets, Salamander Hall and Salamander
  Night. Instrument gets one choice at the end of its list, so VST3
  automation of Instrument moves.

## 0.16.0 (2026-12-08)

New plugins:

- NIRUREF: reference tracks on the master bus. Up to four references
  (WAV, FLAC, MP3, Ogg, AIFF), played in place of the mix loudness
  matched (integrated, short-term or a LUFS target) with a click-free
  crossfade, following the song position or free running with a start
  and a loop; tonal balance, LUFS (BS.1770-4), true peak, PLR, crest,
  correlation and width side by side, and guidance on what differs. Zero
  latency; the mix passes bit for bit and renders never contain the
  reference. 14 presets.
- NIRUKEYS (CLAP, VST3 instrument): playable keyboard instruments. A
  modelled grand and upright piano with pedals (half pedal, sostenuto, soft),
  tine and reed electric pianos, a tonewheel organ with drawbars,
  percussion, key click, scanner vibrato and a rotary speaker, and
  synthesized tape choir, strings and flute with tape age, wow and an
  8-second tape; drive, tremolo and autopan for every sound; 23 presets.
- NIRUSHAPE: drawn, tempo-synced shapes for volume, filter cutoff and pan
  (four patterns per lane, 1/64 to 4 bars), a trance gate with accents and
  ties, stutter repeats, an envelope follower and shapes restarted by hits
  on the input or a sidechain; 26 presets for pumping, gating, auto-pan and
  industrial, death industrial and ritual use. CLAP and VST3, no latency.

An audit of every plugin (docs/AUDIT-2026-12.md) and an audio quality gate
(`xtask gate`, also in CI), with the bugs it found fixed:

- State keeps every value exactly (it was rounded to 4 decimals, so a
  reloaded project could sound slightly different).
- No allocation or blocking on the audio thread in CLAP parameter flushes;
  a NaN from a plugin is silenced instead of reaching the host.
- VST3 reports the bus layout it accepted (pluginval).
- NIRUDARK: no crash when a long buffer is cleared at once.
- NIRUDELAY, NIRUDIST, NIRUTUNE: the sound no longer depends on the host's
  block size. NIRUDELAY synced times reach 4 seconds at slow tempos.
- NIRUFX: the through-zero flanger reports its latency.
- NIRUDRUMS: offline renders wait for the kit to load.
- Click-free switches: NIRUSTRIP Comp In and Gate, NIRUVOC De-ess Listen,
  NIRUMASTER Saturation On, NIRUGATE Duck Mode, NIRUTAPE Quality, NIRUMOOD
  Chorus mode and echo, NIRUBEAT voice Tone.
- NIRUDIST: three Mix circuits for gentle saturation on tracks and buses
  (Mix Tape, Mix Tube, Mix Console) with three presets.
- NIRUMASTERLAB: six presets had Side Air beyond its range; corrected.
  tools/ddp-check.py reads a DDP fileset independently of the writer.
- `audiogate listen DIST OUT` renders blind, loudness matched listening
  packs.
- VST3 instruments (NIRUSYNTH, NIRUMOOD, NIRUBEAT and the others with MIDI
  in) take MIDI CC 0 to 127 and pitch bend through IMidiMapping, so hosts
  that send CCs as parameters (Cubase, Bitwig, REAPER in VST3) reach them.
- NIRUBEAT and NIRUSAMPLE: offline renders wait for their samples to load
  (a bounce right after loading a kit or a sample was silent at the start).
- NIRUSPACE: a new or rebuilt response (Decay, Size, a new file) crosses
  over from the old one in 1.5 s on the live input, so the tail no longer
  falls away and builds up again; Swap L/R crosses over in 10 ms.
- NIRUNAM: a new cabinet crosses over from the old one in 30 ms (it was
  switched at once, a click).
- NIRUVERB: a Space change wipes the old room over about 40 ms while the
  wet sound is faded out, instead of clearing megabytes in one go (a CPU
  spike that could cause a dropout).
- NIRUEQ: bells and shelves are matched to the analog curves (after
  Vicanek) instead of the bilinear cookbook, so high bells and the High
  band keep their width and level up to Nyquist at 44.1 and 48 kHz (a
  12 kHz bell was squeezed and fell to 0 dB at the top). Low and middle
  settings are unchanged; settings near the top of the range sound a
  little brighter and wider, as the curve on the display always showed.
- NIRUMASTERLAB:
  - a NaN or inf in the input is silenced and a stage that blows up is
    restarted, instead of poisoning the filters until the project is
    reloaded;
  - the Ready lights show an invalid UPC/EAN or ISRC, duplicate ISRCs,
    CD-Text that ISO-8859-1 cannot carry or that is too long, and missing
    MP3, AAC or Opus encoders before the render (they were found only
    after a full render);
  - a 32-bit float WAV master (Bits 32F: the master undithered; FLAC stays
    24-bit);
  - MP3 is encoded from the float master, not from the dithered (possibly
    16-bit) WAV;
  - delivered AAC uses ffmpeg's better sounding default coder, falling
    back to the fast coder only when that keeps the decoded peaks lower
    (the codec previews still use the fast coder, as platforms' encoders
    behave);
  - the automatic digital ceiling is -2 dBTP for targets louder than
    -14 LUFS (it was -12 LUFS), as Spotify asks;
  - the Tape stage and the low cut no longer click when swept, and
    switching the EQ on or off no longer drops the low cut out for a moment
    in the middle of its glide.

More new plugins:

- NIRUUTIL: gain, trim, polarity per channel, swap, mono, left, right, mid,
  side, M/S encode and decode, width, bass mono, balance, a DC filter and a
  mono check, with BS.1770 loudness (momentary, short-term, integrated),
  true peak, correlation, a spectrum and a vectorscope. Zero latency.
  CLAP, VST3 and LV2.
- NIRUREPAIR: spectral denoise with a learned (and saved) noise profile,
  hum removal (Auto, 50 Hz, 60 Hz, up to 12 harmonics), de-click,
  de-crackle, de-plosive and de-clip, and a delta switch to hear what is
  removed. A fixed, reported latency of 2304 samples. CLAP and VST3.

New modes in existing plugins:

- NIRUMASTER: a clipper before the limiter (Limiter Clipper, the Clip
  knob). It shaves the sharpest peaks so the limiter works less: at 100 %
  it clips at the ceiling, at 50 % 3 dB above it, at 0 it is off. Soft
  knee, twice oversampled. Two presets: Clipped Loud and Punchy Clip
  Stream. NIRUMASTER reports 4 samples more latency for it (hosts
  compensate; a project without the clipper sounds as before).
  NIRUMASTERLAB already had a soft clip before its limiter (Clip).
- NIRUCOMP: multiband (Bands: Single or Multiband). Linkwitz-Riley
  crossovers (X low, X high) split low, mid and high; each band is the
  whole compressor with the same settings, its threshold moved by Low, Mid
  and High thr. Switching crosses over in 20 ms. Two presets: Multiband
  Mix Bus and Multiband Bass Control. The editor is taller for the new row.
- NIRUEQ: dynamic bells. The low mid and high mid bells move by up to
  Dynamic (cut or boost, up to 12 dB) as their band rises over Dyn thr
  (all the way 12 dB above it), measured on the input through a band-pass
  at the bell. Two presets: Dynamic De-harsh and Dynamic Mud Control. The
  editor is taller for the new row.
- NIRUDARK: a Spectral Freeze module (Freeze, Blur, Scatter, Tone): the
  spectrum held (an endless drone at full Freeze), smeared in time, blurred
  across frequency and scattered in phase, level matched. Its wet sound
  comes 2048 samples late (a short pre-delay); NIRUDARK still reports no
  latency. Two presets: Endless Moment and Spectral Fog. The module list
  grew at the end: as with NIRUDIST Mode, a VST3 automation lane on a slot
  Module (stored as a fraction of the list) can point at a neighbouring
  module; saved projects, CLAP and LV2 are not affected.

All new settings start where the sound is unchanged (Clip 0, Bands Single,
Dynamic 0 dB), so projects and presets from 0.15 sound as before.

Changed settings (old projects keep their sound):

- NIRUCOMP Auto Makeup is now a list: Off, Riding (what On was: it rides the
  level as it plays) and Static (a fixed makeup worked out from Threshold,
  Ratio and Knee, which does not move with the music). Static is the
  default for new instances. Saved projects and presets keep their stored
  value: On loads as Riding, Off as Off (tested). Every factory preset that
  had Auto Makeup on is Riding. Static starts at its level after a reset,
  so a render is the same however many blocks the host ran before it.
- NIRUDIST Auto Level is now a list: Static (the calibrated level per
  circuit, what Off was, the default) and Riding (what On was). Saved
  projects keep their sound (tested).
- NIRUDIST Mode has three more entries at the end of the list (Mix Tape,
  Mix Tube and Mix Console). Projects keep their circuit, but a VST3
  automation lane on Mode (stored as a fraction of the list) points at a
  different circuit after the list grew: redraw Mode automation in VST3
  projects. CLAP and LV2 store the circuit itself and are not affected.
- Choice parameters read saved On, True and Yes as the second entry, and
  Off, False and No as the first (a switch that became a list keeps its
  meaning in saved projects).

## 0.15.0 (2026-12-05)

NIRUMASTERLAB: you hear a style the moment you click it, the expert detail
is one page away, and the release sounds as the listener will hear it.
Every existing preset, style and project renders exactly as before, bit for
bit (tested); every new setting is neutral by default.

### Hear it immediately

- Choosing a style or a target on Start or in Assist plays it at once while
  the music plays, as the mix-fitted preset MASTER ALBUM applies, as one
  undo step. Stepping styles keeps the target word; an active reference
  match is taken off with a note. Stopped with songs in, it starts on the
  loop. `[` and `]` step the styles in the listed order, 1 2 3 are Dynamic,
  Balanced and Loud.
- Level matched auditions by default (LEVEL MATCHED on the Master page):
  every candidate plays at the level of the quietest one heard, in the
  monitor only, never in a render. A line says "Loud is 3.1 LU louder than
  Balanced, compensated -3.1 dB" and what changed.
- LOOP (L; Shift+L on the Timeline page): the loudest 15 seconds of the
  track, or a range dragged on the position bar, kept per track in the
  project. Switching style, variant or before/after keeps the place.
- Variants: a style's presets as chips (Start and Assist), and a Variants
  strip on the Master page with four slots (Alt+1 to Alt+4, matched to each
  other) and MAKE 3 VARIANTS from the mixes.
- A LISTEN side in the sound panel: listen through all styles (P), stars
  (F), compare the starred (C), blind listening with shuffled letters and
  REVEAL, and a listening log.
- Hold D for the delta (only what the master changes) or O for the
  original mix, level matched.
- Before/after (and the delta) match with a constant gain from the
  measured loudness of the mix and the master, so it no longer pumps.
- Measuring runs on its own low-priority thread; the Ready bar shows
  "MEASURING 3/10" while it works, and a new target is heard at once.

### Easier to find your way

- Ready is a main tab between Master and Deliver. MORE opens a menu under
  the tab row (Advanced, Tonal, Inserts, Disc, Report, Help). Ctrl+1 to
  Ctrl+9 follow the tabs as shown.
- A real Help page: how to master an album in five steps, WORDS EXPLAINED
  (a glossary of every term, from LUFS and true peak to delta, band solo,
  look-ahead, PSR and the streaming preview) and every key grouped by task.
  F1 or ? over a control opens its word.
- One key map for the whole app, without clashes: the codec keys (C,
  Shift+C, X, Shift+X) belong to the Deliver page, C compares the starred
  candidates everywhere else.
- One name per style everywhere, OK / CHECK / FIX for every check, and
  plain words for Drive (Push), PLR, the streaming check and the CD plant
  papers.
- Undo covers the sound: every knob or switch gesture (the detail settings
  too), preset arrows, A/B slots, snapshots, variants and auditions are
  single steps with readable names ("Sound: Weight +40 -> +55").
- Between songs: Even or Keep the album's dynamics, on the Start page and in
  Assist, with a default per style; heard at once.
- Seven general styles with three presets each: Rock, Pop and Modern,
  Electronic, Hip Hop, Acoustic and Folk, Jazz and Classical, Spoken Word
  and Podcast. The style list is grouped (Heavy and dark, General); dark and
  heavy mixes get the same suggestion as before.
- `nirumasterlab --batch DIR --style NAME --target WORD --bundle NAME`
  masters loose files without a window, with a report per file and a
  summary.

### The detail layer

- An ON switch on every stage of the chain (EQ, M/S EQ, dynamic EQ,
  multiband, glue, colour, tape, width, soft clip, limiter), in the group
  headers and in one row on the new Output page. The limiter's switch is
  marked unsafe.
- Band solo: hear only what one band works on (the EQ's bands, the dynamic
  EQ's mud, harshness and de-ess bands, each multiband band, each M/S
  band). Listening only: never saved, rendered or measured.
- The new Bands page: the multiband in full (threshold, ratio, attack,
  release and gain per band, and the crossovers; at "Auto" a band follows
  the Multiband amount as before), an M/S EQ (off by default) and an EQ
  curve. Bands and Output sit in Advanced's own row.
- Live analysis: spectrum with the style's target, spectrogram,
  vectorscope with correlation, short-term loudness and PSR, on Master
  (LIVE ANALYSIS), beside Advanced, Bands and Output, and on the plugin's
  Analysis page. Lock-free, and only while it is on screen.
- Limiter character (Transparent, Punchy, Smooth, Dense) and look-ahead;
  noise shaping curves for Shaped dither and "dither only once" notes;
  Punch, an upward transient shaper after the glue; Restore, a per track
  repair for over-limited or clipped mixes, offered as a FIX.

### Codec and streaming

- Listen through a real codec on the Deliver page: MP3 320, MP3 128, AAC
  256 or Opus 160 of the loop, encoded in the background with the exports'
  encoder and played in place of the master, sample aligned. X switches to
  the master and back, Shift+X plays only what the codec changes; the true
  peak after decoding is shown. Without an encoder it says so and plays an
  approximation.
- The streaming preview uses the measured loudness, so its gain is steady
  from the first moment. New platforms: Spotify Loud, Amazon Music, Deezer,
  SoundCloud; track or album normalisation where the platform has it;
  "Spotify turns this down by 4.2 dB" per track and for the album.
- References: a list on the Tonal page (add, pick, remove, reorder, kept
  in the project), Shift+R and Alt+R switch, each starts at the master's
  place in the song, level matched, with the difference in tone, width and
  punch.
- Report, LOUDNESS: each track's loudness over time against its target,
  the loudness range and punch, and every platform. Reports are also
  written as PDF.
- A listening package for clients and plants: FLAC or Opus files, MD5
  sums, the PQ list, ISRC, CD-Text, the loudness and an offline HTML
  player.

### Fixes

- Before/after, a preview, a platform, codec listening, a band solo, the
  loop, references and listening through the styles no longer measure the
  masters again, and no longer make the Ready bar forget the last render.
  Listening settings are not saved in projects and are not restored from
  old files.
- The meters' RESET (and the plugin's LEARN AGAIN) buttons compared the
  mouse with the wrong origin.
- The variant chips and the Between songs buttons no longer share a click
  code on the Start page and in Assist.

## 0.14.2 (2026-12-02)

- Every release now carries a prebuilt x86_64 Linux bundle,
  `nirux-audio-VERSION-x86_64-linux.tar.gz` with its `.sha256`. It is built on
  Debian 12 and needs glibc 2.36 or newer (Debian 12 and 13, Arch, Void
  glibc). NIRUX installs it in seconds instead of building with cargo.
- `./install.sh --prebuilt DIR` installs an unpacked bundle after checking
  every file against its MANIFEST, with the same files and steps as before.
  Plain `./install.sh` still builds from source.
- `tools/bundle.sh` makes the bundle; the release workflow runs it for
  every tag.

## 0.14.1 (2026-12-02)

- Fixed: NIRUX AUDIO 0.14.0 did not install on Debian 13. Its Rust 1.85
  (LLVM 19) failed while compiling the NIRUMASTERLAB app with link-time
  optimisation ("Cannot select: AtomicLoad"). The app's window pointer is
  now an exported symbol, which keeps LLVM from turning it into a flag it
  cannot compile. CI now also builds the release bundle with Rust 1.85, the
  way install.sh builds it on Debian.

## 0.14.0 (2026-12-02)

- **NIRUMASTERLAB: easy to use, easy to get good results, every setting
  still there.**
  - **Quick start:** on the first launch and with New: drop or add the
    songs, choose a style (the mixes' suggestion is marked) and how loud,
    choose what you release on, MASTER ALBUM. The master plays at once
    with the summary showing. "Open on the Album page" skips it from then
    on (remembered).
  - **Suggestions from the mixes:** each mix's tonal balance against the
    modern master curve, its loudness range, width, low end and how
    limited it already is give the closest style (or the album's genre
    does) and its preset with the macros moved toward the style, with the
    reasons in plain words. One click applies it; Ctrl+Z undoes it.
  - **Match a reference:** a reference track, a folder of masters or a
    project ("my previous album"): a smooth EQ curve limited to +-4 dB
    (a low shelf, seven bells, a high shelf in the tone EQ, in playback
    and renders, linear phase in renders) and the loudness, with an amount
    from 0 to 100 %. Matching again never stacks. The reference plays
    level matched.
  - **Ready to release:** a summary bar on every page, a light per
    deliverable and one for the mixes coming in, and a Ready page with
    every warning, what to do, and FIX buttons (Mono below, the ceiling,
    the digital ceiling for MP3 and AAC, the style's target, a track
    earlier on its side, the highs tamed, more de-essing, a track to
    another side, a longer tape), each heard at once and undoable. After a
    render of the same settings the render's reports decide.
  - **The target in words:** Dynamic, Balanced or Loud with the LUFS
    beside it, a default per style (dark ambient Dynamic, death metal
    Loud, black metal and doom Balanced...), the exact LUFS still typed or
    turned.
  - **Deliverable bundles:** Bandcamp + streaming, Spotify / Apple, CD +
    DDP, 12-inch LP, 7-inch single, Cassette C60, Everything. New projects
    put their masters in `~/Music/Masters/<Album>/<format>/`; the last
    bundle is remembered.
  - **Before and after at equal loudness** by default: the louder of the
    two is turned down, never the quieter up (nothing clips). B switches,
    Shift+B leaves. In the plugin too: Matched no longer turns a quieter
    master up, and Bypass turns a louder mix down.
  - **The mix input check:** limited, clipped, no headroom, DC, 16-bit, a
    different sample rate, with how to render a mix from REAPER.
  - **Drag and drop** of files and folders from a file manager onto the
    window (XDND), on any page; a dropped project opens.
  - **Send to MASTERLAB from REAPER:** `nirumasterlab --send LIST` makes
    or updates a project from the send list reaper-suite 1.5.0's action
    writes (a known title gets the new mix and keeps its settings).
  - **Listening simulations** in the monitor strip: phone, laptop, car,
    earbuds, a small Bluetooth speaker. Approximations, labelled so,
    monitor only, never rendered.
  - **Fewer tabs:** Start, Album, Timeline, Master and Deliver; MORE for
    Advanced, Tonal, Inserts, Disc, Report, Ready and Help; PRO shows them
    all (remembered). The Master page's right panel has ASSIST and
    PRESETS & SNAPSHOTS.
  - **A smooth playhead:** the timeline's line glides at the display's
    refresh rate (interpolated from the audio clock), and following the
    playhead glides a page.
  - Projects keep format 2: 0.12 and 0.13 projects open unchanged; the
    reference match is a new `[match]` table.
- **The kit:** files dropped on a top-level window (XDND 5,
  `Shared::take_drops`, `gui::xdnd`), `Plugin::frame_rate` for frames
  paced at the display's refresh rate (RandR), and a zero-width tab row
  for a plugin that draws its own tabs.

## 0.13.0 (2026-12-01)

- **NIRUMASTERLAB becomes a complete mastering suite** (in place of WaveLab,
  Studio One's Project page and HOFA CD-Burn):
  - **The window fills any size.** Tiled large by NIRUWM (or any tiling
    window manager) the app lays itself out for the tile and scales in the
    kit's steps, crisply, with the theme's colour in any margin; floating,
    it goes back to its own size. WM_NORMAL_HINTS give a sensible minimum.
    The gear menu can make it start floating at its own size instead.
  - **Typing happens in the field:** mixed case, a blinking caret,
    selection with the mouse and Shift, Ctrl+A/C/V/X with the X clipboard
    (and the middle-click selection), Tab between fields, Enter keeps and
    Escape undoes. Full Unicode input (å, ä, ö, dead keys, Compose).
    Fields check as you type: ISRC (upper case, format), UPC/EAN (the check
    digit, and what it should be), ISWC, dates, times and numbers; CD-Text
    warns about characters outside Latin-1. The LCD shows help only.
  - **Timeline page:** the whole album as clips with waveforms, the
    master's short-term loudness and true peaks under them, and the error
    scan. Move clips (and what follows), reorder by dragging out of the
    lane, trim edges, fades with handles and four curves (linear, smooth,
    S, log), crossfades by overlap, split at the playhead, a gain line per
    clip, and non-destructive repair per clip (NIRUSAMPLE's noise, hum and
    click removal). CD markers apart from the clip edges: track starts
    earlier or later than the audio, pregaps, index marks and a hidden
    track before track 1, snapped to CD frames. Vinyl and tape sides as
    sections with their lengths checked. Snap to frames, edges and a grid,
    zoom and scroll, undo and redo with a history list. Seamless playback
    of the whole album through gaps and crossfades with the master chain,
    click anywhere to play from there, play a selected range.
  - **Presets, snapshots, templates:** save (over your own preset), save as
    new with an optional style subfolder ("User/Doom"), rename, delete,
    star, with a modified mark; the files are shared with the plugin.
    Snapshots are named versions of the sound in a project, switched level
    matched. Templates keep everything but the audio; "New from" starts a
    project from one. Copy and paste a track's settings, or apply them to
    every track.
  - **Side A, then side B:** "Import mastering from project" takes another
    project's master settings and its album level (input and drive per
    deliverable) and locks it, so the second side, a cassette side or an EP
    is driven exactly like the first. Its references come along for a
    tonal and loudness comparison.
  - **Monitor section:** stereo, mono, mid, side, L/R swap, polarity per
    channel, dim, mute, the monitor volume, pink noise for calibration and
    the listening level in dB SPL with a target marker.
  - **Tonal page:** the master's long-term spectrum (a track or the album)
    against a target curve per style, derived from the presets' voicing,
    and against the reference track.
  - **Plugin inserts:** CLAP and VST3 effects (yours in `~/.clap` and
    `~/.vst3`, the system's, and the NIRUX AUDIO plugins) before and after
    the NIRUMASTERLAB chain for the album and before each track's chain.
    Each runs in its own helper process (`nirumasterlab-host`), so a
    crashing plugin never takes the app down; their editors open in their
    own windows; states are saved in the project; latency is compensated
    in playback and renders; bypass per slot; a scan cache with a
    blocklist for plugins that crash or hang while scanned.
  - **Mix revisions:** "Replace mix" swaps a clip's file and keeps every
    setting and edit (with a warning when the length changed). A watch
    folder (for example REAPER's Renders) offers new versions as they
    arrive.
  - **CD burning:** a reference CD in disc-at-once with CD-Text and ISRCs
    through cdrdao, from the DDP image, with progress; simulate first;
    read back with cdparanoia and compared with the image sample by
    sample (finding the drive's read offset). Plant documents: PQ sheet,
    ISRC list and label copy as text, HTML and PDF.
  - **More deliverables:** AAC (M4A) and Opus (Ogg) through ffmpeg with
    full tags and the cover; file name templates; a render queue; render
    of a selection or a range; the whole album as one file with track
    markers (WAV cue chunk, CUE sheet, a FLAC with a cue sheet); an
    "Apple Digital Masters"-style check report (an approximation, stated
    as one).
  - **More metadata:** composer, lyricist, ISWC, publisher, label,
    catalogue number, release date, explicit, (C) and (P) lines, a cover
    per track, written to FLAC, Ogg, MP3, M4A and Broadcast WAV.
  - **Collect and save** copies every source into one folder with the
    project (relative paths), for backups and other computers.
  - **Error scan:** clicks, dropouts, DC, unexpected silence, phase trouble,
    inter-sample peaks and clipping, as marks on the timeline and a list.
  - **Workflow:** keyboard shortcuts with a Help page (F1 or ?), undo
    history, recovery of unsaved work after a crash, recent projects.
  - Projects are format 2; 0.12.0 projects open unchanged.
  - Light while playing: the timeline's playhead is an overlay over its
    cached lanes (two thin strips a frame), the panels follow the meters
    at 2 to 10 Hz, and the true-peak limiter's detection and the meter
    use AVX where the CPU has it (bit for bit the same sound, a third
    faster; the plugin gains too).
- **The kit:** top-level windows that lay out for any size
  (`EditorSpec::layout`, `min_width`, `min_height`), real Unicode keyboard
  input with dead keys and Compose, a text field for plugin displays
  (`gui::textfield`) with the X clipboard, `Plugin::display_key`, and
  display overlays (`Plugin::draw_display_overlay`) drawn over cached
  content.
- `install.sh` also offers cdrdao and cdparanoia (best effort, like lame)
  and installs `nirumasterlab-host`; `nirux-audio doctor` reports them.

## 0.12.0 (2026-12-01)

- **NIRUMASTERLAB, a mastering lab:** from finished mixes to a release in
  every format, as an app (`nirumasterlab`, with a desktop entry and an
  icon) and a CLAP and VST3 plugin for the master bus, sharing one chain
  and the same presets.
  - Eight macros: Loudness (with Auto level), Weight, Warmth, Air, Glue,
    Width, Clarity and Tape; the detail on the Advanced page (EQ with a
    linear phase render, dynamic EQ, de-esser, multiband, glue, tube,
    console and transformer colour, a tape model with speed and
    formulation, stereo, soft clip, an 8x true-peak limiter, dither).
  - Album work: order, gaps, crossfades, fades, edit points, a track chain
    per track, metadata with ISRC, UPC/EAN and CD-Text, an overview of the
    album's loudness and consistency, Track or Album level matching,
    reference tracks.
  - Deliverables with automatic checks and reports (text, HTML, MD5):
    digital (WAV/BWF, FLAC, MP3 through lame or ffmpeg, with a true-peak
    check after MP3 and AAC encoding), CD (16-bit, DDP 2.0 read back after
    writing, CUE/BIN, Red Book checks), vinyl (sides, timing sheet, low end,
    phase, top end and inner groove checks) and tape (sides, reference
    tones, a saturation preview).
  - A DDP reader: verify, list, play and export as WAV or FLAC.
  - Playback through PipeWire's JACK, ALSA or a silent output; previews of
    CD, vinyl, tape, platform levels and the codec; level matched A/B.
  - Projects in TOML (`.nmlab`); `nirumasterlab --render` renders without a
    window. 49 presets for the dark and heavy styles and a vintage family,
    with golden outputs.
- `nirux-audio doctor` reports NIRUMASTERLAB, lame, ffmpeg and the JACK
  library; `install.sh` and `uninstall.sh` install and remove the app, its
  desktop entry and its icon.
- The kit: a top-level window for standalone apps (`window::run_app`), a
  LUFS unit for parameters, and `NIRUAUDIO_SNAP_PAGE` for pictures of a
  paged editor.
- Fixed: NIRUMASTER's RESET and AUTO GAIN buttons in the loudness display
  did not answer clicks (the display tested them in the wrong coordinates).
- `install.sh` adds lame (Debian, Arch and Void) for MP3 export from
  NIRUMASTERLAB when it is missing; the install goes on without it.

## 0.11.0 (2026-11-30)

- **A file browser for every plugin that loads files.** Clicking a file
  field (NIRUSAMPLE's sample, NIRUBEAT's voice sample, NIRUSPACE's impulse
  responses, NIRUNAM's model and cabinet) opens a browser over the plugin
  window instead of the library menu, and files load where they are (the
  project keeps the file's own path, as before):
  - **Places** on the left: the plugin's library, then your own places,
    which start as Drum machines (`~/Music/Drum-machines`), Music,
    Downloads (or Hämtningar) and Home. Add the folder you are in, rename,
    move up and down and remove them (right click); they are kept in
    `~/.config/nirux-audio/places.toml`, shared by all plugins and easy to
    edit by hand. A missing folder is shown dimmed and kept.
  - **Favourites** (star files and folders) and **Recent** (the files
    loaded last, shared by all plugins).
  - **Navigation**: a path bar to click, back, forward and up, folders
    opened with a double click or Enter, Backspace to go up, the arrows,
    Page Up and Down, Home and End, type-ahead, the wheel and a scrollbar,
    Ctrl+L to type a path, hidden files on request (Ctrl+H). The browser
    opens in the folder used last in that plugin with the loaded file
    selected.
  - **Filter and search**: the filter narrows the folder as you type; Enter
    or SEARCH SUBFOLDERS finds names in every folder below on a worker
    thread (up to 2000 hits, stops on Escape) and shows each hit's folder.
  - **Columns**: length, sample rate, channels, size and date, read from
    WAV, AIFF, FLAC and Ogg headers on a worker thread and kept in a cache;
    sort by name, length, size or date.
  - Auto preview as before (one click or an arrow key plays, a second click
    or Enter loads), plus LOAD, PREVIEW/STOP (or Space), COPY TO LIBRARY
    (the old import), NO FILE and FILE MANAGER. A zip in the list is
    imported into the library when loaded.
  - Folders with thousands of files stay quick: the list draws only the
    rows on screen, folders are read on a worker thread, and the editor
    still sends the X server only the pixels that changed.
- **NIRUBEAT:** MAKE KIT FROM FOLDER uses the same browser to choose the
  folder (USE THIS FOLDER), with the places, search and previews.
- **NIRUDRUMS:** PLACES... in the KIT view opens the browser to pick a kit
  file or a kit folder; OPEN KIT FOLDER is now KIT FOLDER.
- `nirux-audio doctor` shows the places file.
- The kit: `Shared::request_browse` lets a plugin open the browser for a
  file or a folder; `filebrowse` holds the browser's logic (places,
  listings, search, headers, recent and favourites) with its tests.
  Dragging files onto the plugin window is not supported: the window is a
  child of the DAW's window, which takes drops itself.

## 0.10.0 (2026-11-30)

- **NIRUBEAT sample kits.** A kit (factory or your own) can carry the
  sample of each voice next to every parameter; SAVE stores the samples
  with your kit, and a kit without samples sets the voices back to their
  synthesised sound. Paths may be absolute, `~/` or relative to the kit
  file. A missing file leaves that voice on its synth and the LCD names
  the file; the LCD, the voice column and the voice panel show which
  voices play samples.
- **Easy new kits, without a new NIRUBEAT:** kit files are read again
  (subfolders as categories) every time the kit menu opens; MAKE KIT FROM
  FOLDER maps a folder of WAV files to the voices; and
  `nirux-audio kits` makes kits for a whole drum machine collection in
  `~/Music/Drum-machines` (up to eight per machine with many sounds, one
  per set or kit folder, in a category per group and a submenu per big
  machine), keeps the kits you edited, and prints a table of what it did.
- **NIRUBEAT sample variants:** `< n/N >` next to the voice sample steps
  the selected voice through the samples of the same kind in its folder
  and plays each at once.
- **NIRUDRUMS:** `nirux-audio kits` writes an SFZ file per machine with the
  General MIDI keys and every other sound on keys 84 to 127; a kit folder
  lists all its SFZ files, and KITS looks for new kits again when chosen.
- **File preview:** with Auto preview on (the default), one click or the
  up and down keys in a file menu play the file through the plugin's
  output; a second click or Enter loads it. Decoded on a worker thread,
  the first 10 s, a small cache.
- **NIRUSAMPLE:** PLAY/STOP and LOOP next to the page tabs, on every page
  (the selection on EDIT); file previews read every format it loads.
- The editor sends the X server only the pixels that changed (a moving
  playhead is a thin strip, not the whole display), through MIT-SHM on a
  local display, one frame at a time.
- The kit: presets carry text slots (`Plugin::preset_strings`), user
  presets in subfolders, a folder picker, an LCD note and file previews
  for every plugin that loads files.

## 0.9.0 (2026-11-29)

- **NIRUSAMPLE** becomes a sample studio, on pages next to PLAY:
  - RECORD from the track input (microphone, turntable), the desktop or
    one application through PipeWire, with a threshold start, a level
    meter and a clip lamp.
  - EDIT: zoom, selection with zero-crossing snap, cut, copy, paste,
    crop, auto trim, peak and loudness normalize, fades with curves, gain,
    DC removal, mono and stereo, reverse, root note and tempo detection,
    best loop search with a baked crossfade, and repair (learned noise
    reduction, hum filter, de-clicker). Undo and redo; the edit plays on
    the keys at once and a project reopens with it.
  - EFFECTS: 35 effects printed into the selection or the whole sample
    after a preview, from EQ, dynamics and drive to reverbs, convolution,
    pitch shift, time stretch, granular freeze and formant shift.
  - LIBRARY: the shared sample folder with categories and tags, search,
    preview, load, rename and delete; saved as 24-bit WAV with the root
    note, loop and tempo in the file, and linked as ~/Music/NIRUX Samples.
  - Loads FLAC, Ogg Vorbis, MP3 and AIFF as well as WAV (and more through
    ffmpeg when it is installed).
- The kit: editor pages (tabs), instruments with a track input, a way to
  keep the host from letting a plugin sleep while it previews or records,
  and the kit's knobs and buttons for plugins that draw their own pages.

## 0.8.0 (2026-11-29)

- **NIRUMOOD**: classic ladder-filter analog synthesizer (three oscillators,
  mixer overdrive, a self-oscillating 24 dB ladder, Mono, Legato,
  Paraphonic and Poly, arpeggiator, tempo-locked SWEEP) with 93 presets.
- **NIRUSTRIP**: vintage console channel strip with eight desk models,
  preamp and transformers, console EQ curves, six compressor types, gate,
  Channel, Group and Bus modes and analog tolerance; 42 presets.
- **NIRUDRUMS**: sampled acoustic drums from DrumGizmo, SFZ, Hydrogen and
  WAV kits, disk streaming, a humanizing drummer with look-ahead, 15 stereo
  outputs, mapping presets and REAPER scripts for multichannel tracks and
  baked humanization.
- Tempo-locked sweeps: a Sweep stage in NIRUSYNTH with 20 Sweeps and Pulses
  presets (192), and a Sweep mode in NIRUFX with 18 presets.
- The preset browser: search, favorites, recent, tags across categories,
  and arrows that step within the list you browsed.
- The installer puts REAPER scripts in REAPER's Scripts/NIRUX folder.

## 0.7.1 (2026-11-28)

- NIRULOFI: Noise Mode. In Follow (the default) the medium's noise bed
  follows the input: it holds 1 s after the input stops, fades out over
  2 s and comes back in 50 ms, and the plugin can sleep in silence. Always
  keeps the bed running; Dead Channel, Numbers Station, Late Night AM,
  Haunted Radio Pad, Signal from the Crypt and Last Transmission use it.
  Quieter beds in 1930s Gramophone, Warped and Worn and VHS Nightmare.
- NIRUSYNTH: 23 new presets (172): seven gothic sounds, seven Satie and
  lofi pianos, and a new Retro SID category with nine noir and ambient
  sounds.

## 0.7.0 (2026-11-28)

- **NIRUCOMP**: compressor with Clean, FET, Opto, Tube and Smash
  characters, sidechain, parallel mix and 37 presets for drums, beats,
  vocals, bass, guitars and synths.
- **NIRUSOUNDSCAPES**: synthesized dark choirs, strings, brass and textures
  with 53 presets.
- NIRUBEAT: a kit is sounds only (choosing one keeps your patterns), a new
  instance starts empty, and a PATTERNS view loads the kits' grooves, nine
  genre packs and your own saved patterns. Four fat kits (Slaughter Hall,
  Black Basilica, Velvet Doom, Gated Cathedral 1985) and ten fat voice
  types.
- NIRUSYNTH: 65 new presets (149), with Dungeon Synth and Cinematic.
- The kit: large preset libraries open by category; long plugin names get
  a smaller logo; presets can leave a plugin's data alone.

## 0.6.0 (2026-11-28)

- **NIRUDRONE**: generative drone instrument with four evolving layers,
  events, a tide and its own space; repeatable with a Seed.
- **NIRUDIST**: eleven oversampled distortion circuits, from overdrive and
  the Swedish chainsaw to octave fuzz, industrial and crush.
- **NIRULOFI**: lo-fi media and devices: sampler, broken media, vinyl,
  shellac, radio, shortwave, codec, film, VHS and small speakers.
- NIRUBEAT: three heavy industrial and goth kits (Steel Cathedral, Black
  Factory, Gothic Machine 1986), nine new voice types, more patterns, and
  hover help in the grid, mixer and song views.
- About 150 new presets across the suite, fitted to dark ambient, doom,
  death industrial, pagan and goth.
- NIRUTAPE, NIRUDELAY, NIRUEQ, NIRUFX, NIRUVOC and NIRUMASTER: filters that
  glide without zipper noise. NIRUTAPE: no click when Wow turns on or off,
  presets level-matched.
- NIRUVERB: Swell, a reverse-reverb build-up without latency. NIRUDARK:
  tempo sync for Tremor and Ritual Voice.
- NIRUSAMPLE: band-limited playback (no aliasing high up the keyboard).
  NIRUSPACE: Mono Spread makes a mono impulse response stereo.
- NIRUGATE: no chatter on low notes near the threshold. NIRUNAM: no jump
  from mono to stereo.
- NIRUMIX: Lofi noir, Retro dark and Pagan/Martial genres. NIRUTUNER: 25
  tunings.
- The kit: hover help for controls a plugin draws itself, presets keep
  project settings (NIRUMIX's genre, NIRUTUNE's key), long knob values fit.
- NIRULOFI no longer crashes at very low sample rates; clap-validator runs
  on every plugin in CI.

## 0.5.1 (2026-11-28)

- CLAP: a host that sets more than 64 parameters at once while not playing
  (NIRUBEAT and NIRUSYNTH have over 130) had the rest ignored. Every
  change is now applied. All 17 plugins pass clap-validator.
- NIRUBEAT: a new instance starts on Init's 4/4 beat (kick, snare, hats),
  as the LCD says; before, the grid was empty until a kit was chosen.

## 0.5.0 (2026-11-28)

- **NIRUSAMPLE**: sampler and granular instrument (classic, granular,
  slice) with a waveform editor.
- **NIRUSPACE**: zero-latency convolution reverb with built-in spaces and
  impulse-response capture.
- **NIRUGATE**: gate, transient shaper and ducker with sidechain and pump.
- **NIRUTUNER**: strobe tuner with 21 guitar and bass tunings.
- NIRUBEAT: MIDI notes shown per voice and named for REAPER (CLAP note
  names and a note-name file), a mixer view with solo and meters, help for
  separate outputs, MIDI export, a song chain.
- NIRUSYNTH: arpeggiator and 16-step sequencer, 10 presets.
- Every plugin: a help line for every control, shown in the LCD.
- NIRUMIX: type the name and the AI goal straight into the LCD.
- The kit: sidechain inputs, typing into the LCD, menus that open upward
  (NIRUBEAT's sample menu could not be seen), 75 and 90 % sizes, LV2 displays
  with instance access, top-level files first in library menus.

## 0.4.0 (2026-11-28)

- **NIRUTUNE**: natural pitch correction with Live and Edit modes, formant
  keeping, Natural, Tight and Hard styles, and 14 presets.
- **NIRUMIX**: a mix assistant across tracks (spectra, masking, balance by
  genre, one-click fixes, Unmask) with optional AI advice from Claude,
  ChatGPT, DeepSeek or a compatible server.
- NIRUBEAT: 10 add-on kits and 19 new voice types; the released kits sound
  exactly as before.
- NIRUSYNTH: 10 new wavetables, tape Age and Wow, and 33 new presets; the
  released presets sound exactly as before.
- The kit: the host's track name reaches the plugins.

## 0.3.0 (2026-11-28)

Four new plugins, two of them instruments.

- **NIRUMASTER**: mastering chain (EQ with linear phase, multiband, glue,
  saturation, stereo, true-peak limiter, dither) with BS.1770 loudness
  metering, targets and a level-matched compare.
- **NIRUDARK**: ten obscure dark modules in four slots (grains, smear, pitch,
  metal, catacombs, rust, ritual voice, reverse swells, static, tremor), with
  Darkness and Mutate.
- **NIRUSYNTH**: a dark synthesizer with wavetables, FM, four filter types,
  a modulation matrix, drone hold and built-in effects; 32 presets.
- **NIRUBEAT**: a ritual drum machine with 12 synthesised voices or your own
  samples, a sequencer locked to the host, MIDI, and seven extra outputs.
- NIRUVOC: its level detector was off by up to 1.8 dB; fixed.
- The kit: notes and instruments in CLAP and VST3, extra outputs, data saved
  with projects and presets, interactive displays.

## 0.2.0 (2026-11-28)

Six new plugins, the same editor, one package.

- **NIRUVERB**: dark algorithmic reverb with seven spaces (Room to Abyss),
  decays up to 60 s, a pitch layer, Freeze, Ducking and Drive.
- **NIRUDELAY**: Tape, Multi-head, BBD, Digital and Reverse echo, tempo sync,
  self-oscillation, Freeze and Diffusion.
- **NIRUEQ**: vintage and modern EQ with a curve display and analyser,
  Character, Mid/Side and Auto gain.
- **NIRUFX**: nine modulation modes with sync and an LFO display.
- **NIRUVOC**: vocal chain with a resonance suppressor, de-esser, consonant
  tamer, leveller and compressor; 18 presets for heavy and clean vocals.
- **NIRUNAM**: NAM model player with cabinet IRs, a model library with zip
  import from tone3000.com (CLAP and VST3).
- NIRUTAPE: menus stay on top of the turning reels; a hotter drive range and
  stronger presets.
- The kit: tempo, tails, latency changes, text slots, custom displays,
  file libraries, FFT, time units, "Off" at a knob's end.

## 0.1.0 (2026-11-28)

The first release of NIRUX AUDIO, with one plugin.

- **NIRUTAPE**: tape saturation and compression with Input, Drive, Bias,
  Compression, Tape (Warm, Hot, Clean), Speed (7.5, 15, 30 ips), Age, Wow,
  Hiss, Mix, Output, Auto gain and Quality (Eco, Mix, Render), 16 factory
  presets, and no latency.
- **The NIRUX editor** shared by all future plugins: retro LCD preset display,
  A/B, saving your own presets, VU meters, tape reels, the NIRUX and Omarchy
  theme colours, 100 to 200 % size.
- CLAP, VST3 and LV2 from one library, installed in `~/.clap`, `~/.vst3` and
  `~/.lv2`; the `nirux-audio` command (`list`, `doctor`, `presets`).
