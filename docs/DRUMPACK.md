# NIRU-DS drum pack v1.1

A drum pack holds drums, from one sample per sound up to drums recorded
at several velocities, several takes per velocity and several mic
positions. NIRUSAMPLE plays each drum of it as one sound (a **piece**:
every layer, round robin and mic layer of it on one channel), NIRUDRUMS
plays a whole kit of it in one instance, and NIRUDAW's KIT TO TRACKS
puts a kit's pieces on tracks. This is the format, version 1.1. Nothing
in it is specific to one pack: any pack that follows these rules plays,
and `nirudaw pack-check DIR` says what a pack holds and what is wrong
with it.

No sidecar file is needed. What a sound is comes from, in this order:

1. a kit map (`.sfz` or `.csv` in the pack) that names the file;
2. the MIDI note at the start of its name (`47_GreatFrame.wav` is a tom);
3. a group word in its name or in a folder (`KICK_01_Pyre.wav`,
   `Kicks/Abyss28_v1_rr1.wav`);
4. otherwise the user assigns it (pack-check lists it under TO ASSIGN).

A pack without any kit map gets an AUTO KIT: the drums on General MIDI
keys, their other articulations in the block from 60 (see Articulations)
and every other sound on extra pads after them.

## Folder layout

```
NIRU-DS-<NAME>/
  pack.toml              optional: names, roles, keys, chokes, ranges
  <KIT>.sfz              optional kit maps (any number, any name)
  <KIT>.csv
  KICK/                  group folders
    KICK_<Name>_v1_rr1.wav
  SNARE/
    RAW/                 treatment folders (any name)
      SNARE_<Name>_RAW_v1_rr1.wav
  HAT/
    HAT_Closed_v1_rr1.wav
  RIDES/                 an add-on: a folder per piece, its own maps
    DarkWash20/
      RIDE_DarkWash20_v1_rr1.wav
    MIDI.csv
    <NAME>-RIDES.sfz
  Demos/  Docs/  MIDI/   not read for drums
```

- Pieces may sit at any depth up to four folders: group folders,
  treatment folders inside them, an add-on folder with a folder per
  piece. The file name says what a file is; the folders only help when
  the name has no group (`Shaker.wav` in `PERC/` is `PERC_Shaker`).
- Kit maps (`.sfz`, `.csv`) are found in the top folder and in its
  folders (an add-on's own map next to its pieces). A pack may have
  several. A map is named by its path in the pack without the extension:
  `FROST`, `RIDES/MIDI`.
- Folders called `Demo`, `Demos`, `Docs`, `Doc` or `MIDI` in the top
  folder are skipped; so are hidden files and files that are not audio.
- v1.1: a group folder may have any common name: `Kicks`, `Snares`,
  `Hats`, `Rides`, `Cymbals`, `Toms`, `Aux` are KICK, SNARE, HAT, RIDE,
  CYM, TOM and AUX. A folder of capitals that is not a group (`RAW`,
  `ROOM`, `GATED`, `MACHINE`) is a **character** of the sounds in it.
- v1.1: a folder whose name ends in `Only` (`RoomOnly`, `CrushedOnly`)
  holds a **mic layer**: the same hits from another mic, named like the
  close hits (`RoomOnly/Grim24_v2_rr1.wav` is the room mic of
  `Kicks/Grim24_v2_rr1.wav`). See Mic layers.

### The four naming styles

All of these are read as they are:

```
NIRU-DS-<NAME>/                    1: the key in the name, one SFZ
  WAV/47_GreatFrame.wav
  NIRU-DS-<NAME>.sfz

NIRU-DS-<NAME>/                    2: key + group, a folder per character
  MACHINE/58_CYM_02_CrashBright.wav
  <NAME>-MACHINE.sfz  MIDI.csv     (MIDI,Sample)
  MIDI/<tempo>-MACHINE.mid         demo grooves

NIRU-DS-<NAME>/                    3: group + character, no maps
  RAW/KICK_01_Pyre_RAW.wav
  RAW/BELL_02_Toll_RAW.wav         not a drum: an extra pad

NIRU-DS-<NAME>/                    4: layered, kit maps, mic layers
  Kicks/Grim24_v1_rr1.wav
  RAW/Oak_v1_rr1.wav  ROOM/Oak_v1_rr1.wav
  RoomOnly/Grim24_v1_rr1.wav
  BLACK-DOOM.sfz  BLACK-DOOM.csv   (MIDI,Sample,Channel,Additional)
```

A pack is recognised as layered when most of its audio files end in
`_v<N>` or `_rr<N>` (or its `pack.toml` has a `[drums]` table).

## File names

```
[<Key>_][<GROUP>_][<Order>_]<Name>[_<Variant>][_<Articulation>][_<Layer>][_v<N>][_rr<N>].wav
```

- v1.1: `Key`: a MIDI note (`36_`) at the start: that is the sound's key
  in the AUTO KIT, and when the name has no group, its group (35 and 36
  kick, 37, 38 and 40 snare, 42, 44 and 46 hi-hat, 41, 43, 45, 47, 48 and
  50 toms, 49, 52, 55 and 57 cymbals, 51, 53 and 59 ride).
- v1.1: `Order`: a number after the group (`KICK_02_Dominion`) sorts the
  pieces and is not part of the name.
- v1.1: `Layer`: `SOFT`, `MEDIUM`, `HARD` (and `PP`, `MF`, `FF`)
  are velocity layers, soft to hard, like `_v1`, `_v2`, `_v3`.

- `GROUP`: the kind of drum. Known words (any case, `-` and `_` ignored):
  - KICK: kick, bd, bassdrum;
  - SNARE: snare, sd, sn;
  - HAT: hat, hh, hihat;
  - RIDE: ride, rd;
  - CYM: cym, cymbal, crash, china, splash, stack;
  - TOM: tom, toms, floortom, rack;
  - AUX: aux, perc, percussion, rim, clap.

  v1.1: plurals (`Kicks`, `Toms`, `Cymbals`, `Chinas`) are the same
  words.

  Any other group (FX, GONG, anything) loads as a plain layered piece
  with no articulations.
- `Name`: the drum (`BlackEarth`, `DarkWash20`). Several words are
  joined (`Big Kick` is `BigKick`).
- `Variant`: an all-capitals word after the name (`RAW`, `GATED`,
  `CAVERN`), or the character folder it sits in: another piece of the
  same drum. v1.1: the variants of a pack are its **characters**: a kit
  starts in one (NATURAL, DRY, RAW, CLEAN, DIRECT, ORIGIN, CLOSE or
  STUDIO when there is one, else the most common; `character = "WET"`
  in pack.toml says), and the kit can switch every drum to another.
- `Articulation`: a known word of the group as the last word before
  `_v`. Then all the group's files with that name are one piece with
  articulations, for example:
  - HAT: TightClosed, Closed, HalfClosed, Pedal, HalfOpen, Open,
    FootSplash, Shank;
  - RIDE: Bow, Bell, Edge, Crash, Choke; CYM: Crash, Bow, Bell, Choke;
  - SNARE: Center, SideStick, Rim, Rimshot, Edge, Flam, Roll;
  - TOM: Center, Rim.

  Without a known articulation word each name is its own piece
  (`RIDE_DarkWash20` is a ride of its own, `RIDE_Bow` an articulation of
  the pack's ride).
- `_v<N>`: the velocity layer, 1 the softest. Any number of layers.
- `_rr<N>`: the round robin (take). Any number.
- `_v` or `_rr` may be missing (one layer, or one take), and their order
  does not matter (`_rr2_v1` is read too).

## Velocity layers

Ranges, in this order (the first that applies wins):

1. `pack.toml`: `layers = [30, 55, 80, 105]` (the top velocity of every
   layer but the last) for one piece or for the whole pack.
2. A kit SFZ's `lovel`/`hivel` for those files.
3. An even split over 1 to 127 (5 layers: 1-25, 26-50, 51-76, 77-101,
   102-127).

A missing layer (v1, v3 but no v2) is reported, and the layers that are
there share the range.

## Round robins

By default a take is chosen at random and never the same take twice in a
row. In turn (rr1, rr2, rr3, ...) when `round_robin = "cycle"`, and always
for pieces taken from an SFZ (`seq_length`/`seq_position`).

## Articulations, keys and chokes

- Each articulation of a piece has a key. The General MIDI core (35 to
  59) keeps only General MIDI sounds, so toms and hats never collide:
  - snare: 38 (Center), 37 (SideStick), 40 (Rimshot);
  - hi-hat: 42 (Closed), 44 (Pedal), 46 (Open);
  - ride: 51 (Bow), 53 (Bell), 59 (Edge);
  - cymbals: 49 and 57 (crashes), 52 (china), 55 (splash);
  - toms: 41, 43, 45, 47, 48, 50, low to high.

  v1.1: the other articulations sit in one block from 60: snare Rim 60,
  Edge 61, Flam 62, Roll 63; hi-hat TightClosed 64, HalfClosed 65,
  HalfOpen 66, FootSplash 67, Shank 68; ride Choke 69; cymbal Choke 70,
  Bow 71, Bell 72; tom Rim 73; ride Crash 74. An AUTO KIT's extra pads
  come after the block, from 75 (from 36 in a pack with no drums). A kit map always wins (a pack may put its alternates anywhere,
  70 to 123 for example). A piece with one articulation plays on every
  key. DRUMMER writes by role and articulation and finds the key in the
  kit in use.
- The hi-hat articulations that close (TightClosed, Closed, HalfClosed,
  Pedal, Shank) choke the ones that ring (HalfOpen, Open, FootSplash),
  with a short fade (30 ms). An SFZ's `group`/`off_by` wins.
- The hi-hat pedal (CC4, 0 open, 127 closed) can choose how open each hit
  is (NIRUSAMPLE's CC4 HAT), and closing it chokes a ringing hat.
- Aftertouch chokes a cymbal or ride.

## Kit maps

A kit map says which key plays which piece and articulation.

- SFZ: `<region> key=38 lovel=1 hivel=30 seq_length=3 seq_position=1
  sample=SNARE/RAW/SNARE_Name_RAW_v1_rr1.wav`. Paths are relative to the
  SFZ (or its `default_path`). Its velocity ranges and `amp_veltrack`
  are used for the files it names.
- CSV: a header line and one row per key. A key column (`MIDI`, `Key`,
  `Note`) and a name column (`Instrument`, `Name`, `Piece`, or any other
  word, such as `Ride`), optionally `Version`, `Layers` and `RR`. Both
  `MIDI,Instrument,Version,Layers,RR` and `MIDI,Ride` are maps. A name is
  a piece's name (with its version) or an articulation's name (`Closed`,
  `Bow`). When the layer or round robin count differs from the files, the
  check says so.

## Mic layers (v1.1)

A mic layer is the same hit from another mic position. It plays with the
close hit, at the same velocity layer and the same round robin, on the
same channel.

- Its folder ends in `Only` (`RoomOnly/`, `CrushedOnly/`); the layer is
  named without it (`Room`, `Crushed`). pack.toml may name other
  folders: `mics = ["FAR"]` (under `[drums]`).
- A file in it is the mic of the close hit with the same name (its
  group folder may differ).
- A kit SFZ stacks it on the close region, at the same key, `lovel`,
  `hivel` and `seq_position`, with `volume` for its level:
  `<region> key=36 volume=-12 ... sample=RoomOnly/Grim24_v1_rr1.wav`.
  The level counts against the close region's own `volume` (close -12
  and room -20 is the room 8 dB under the close hit).
- A mic layer folder may hold group folders (`RoomOnly/KICK/...`) or
  the files directly (`RoomOnly/Grim24_v1_rr1.wav`).
- A CSV may have one row per key and mic layer (`35,Rotten24,KICK,` and
  `35,Rotten24,KICK,RoomOnly`): they are one key with its mics.
- A kit CSV says which layer plays with a key in an `Additional` (or
  `Mic`) column; its level comes from the SFZ with the same name, else
  -12 dB.
- The start delay of a far mic is the sound: it is never trimmed, so
  close and room stay in phase.
- Without a kit map a pack's mic layers are on at -12 dB. A kit map that
  uses a layer turns the others off for its keys. NIRUSAMPLE and
  NIRUDRUMS can set each mic layer per piece (a level, or off).

## Kit maps, v1.1

- CSV `MIDI,Sample,Channel,Additional`: `Sample` is the piece name
  without its group (`Grim24`), `Channel` the folder it is in (`Kicks`,
  or the character `RAW`), `Additional` the mic layer folder.
- CSV `MIDI,Sample` with full names (`KICK_05_Overdrive`): found
  without the key and the character.
- An SFZ and a CSV with the same name are one kit (`BLACK-DOOM`).
- `amp_veltrack` in a `<group>` and `seq_length`/`seq_position` with 3,
  4 or 5 velocity layers in `lovel`/`hivel` are read as in v1.

## Audio

- WAV (16, 24 or 32-bit, integer or float) or FLAC, mono or stereo.
- One sample rate and one channel count across the pack (48 kHz, 24-bit
  is a good choice); the check reports a pack that mixes them.
- Trim the silence before the close hit; leave the tail. Never trim a
  mic layer (its delay is the distance to the mic).
- Layers should rise in level; NIRUSAMPLE plays every file at its own
  level, so the recording is the dynamics.

## pack.toml

Optional. Everything has a default.

```toml
name = "Black Winter"

[drums]
crossfade = 0          # velocity steps two layers fade over (0..40)
velocity = 22          # how much velocity sets the level in a layer (%)
round_robin = "random" # or "cycle"
layers = [30, 55, 80, 105]
kits = ["FROST.csv", "RIDES/MIDI.csv"]  # the maps to list (empty: all)
choke_ms = 30

[piece.HAT]
name = "Hi-hat"
keys = ["Closed=42", "Open=46", "Pedal=44", "TightClosed=54"]
chokes = ["Closed,Pedal,TightClosed>Open,HalfOpen"]

[piece.SNARE_FrozenLake_RAW]
role = "snare"         # kick, snare, hihat, ride, toms, cymbals, perc
layers = [20, 45, 75, 100]
crossfade = 4
velocity = 30
```

A piece is named by its id: `GROUP_Name[_Variant]`, or `GROUP` alone for a
piece with articulations (`HAT`, `RIDE`).

## An example pack

```
NIRU-DS-EXAMPLE/
  pack.toml
  EXAMPLE.csv           MIDI,Instrument,Version,Layers,RR
  EXAMPLE.sfz
  KICK/KICK_Thud_v1_rr1.wav ... KICK_Thud_v3_rr2.wav
  SNARE/RAW/SNARE_Crack_RAW_v1_rr1.wav ... _v5_rr3.wav
  SNARE/ROOM/SNARE_Crack_ROOM_v1_rr1.wav ... _v5_rr3.wav
  HAT/HAT_Closed_v1_rr1.wav ... HAT_Open_v5_rr3.wav, HAT_Pedal_v1_rr1.wav
  RIDE/RIDE_Bow_v1_rr1.wav ... RIDE_Bell_v3_rr2.wav
  TOM/TOM_Floor_v1_rr1.wav ... TOM_High_v4_rr2.wav
  CYM/CYM_Crash18_v1_rr1.wav ... _v4_rr3.wav
  AUX/AUX_SideStick_v1_rr1.wav ...
  RIDES/Wash20/RIDE_Wash20_v1_rr1.wav ...
  RIDES/MIDI.csv        MIDI,Ride
  Demos/EXAMPLE-demo.wav
```

## Checking a pack

```
nirudaw pack-check ~/Music/Drum-machines/NIRU\ Drum\ Samples/NIRU-DS-EXAMPLE
```

It lists the characters and mic layers, the kits (an SFZ and a CSV of
the same name as one, with their keys, extra pads and mic levels, or the
AUTO KIT it builds), every piece with its layers and round robins per
articulation and their keys and where its group came from, the sounds
that are not drums (once per group), and warns about missing layers,
uneven takes, mixed sample rates or channel counts, map rows that name
nothing, and file names it cannot read. It exits 1 when the folder holds
no playable piece.

## Versions

- v1 (NIRUSAMPLE drum pieces, NIRUDAW 1.15).
- v1.1 (NIRUDRUMS 2.0, NIRUDAW 1.16): one-sample packs, the MIDI note in
  a name, group folders with any common name, characters, mic layers,
  the `MIDI,Sample,Channel,Additional` CSV, the AUTO KIT. Every v1 pack
  reads the same.
