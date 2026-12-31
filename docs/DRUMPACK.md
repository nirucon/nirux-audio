# NIRU-DS layered drum pack v1

A layered drum pack holds drums recorded (or rendered) at several
velocities and several takes per velocity. NIRUSAMPLE plays each drum of
it as one sound (a **piece**: every layer and round robin of it on one
channel), and NIRUDAW's KIT TO TRACKS puts a kit's pieces on tracks. This
is the format, version 1. Nothing in it is specific to one pack: any pack
that follows these rules plays, and `nirudaw pack-check DIR` says what a
pack holds and what is wrong with it.

Old one-sample NIRU-DS packs (`KICK_01_Monolith_WET.wav`, one file per
sound) are not layered packs and play as they always did.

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

A pack is recognised as layered when most of its audio files end in
`_v<N>` or `_rr<N>` (or its `pack.toml` has a `[drums]` table).

## File names

```
<GROUP>_<Name>[_<Variant>][_<Articulation>]_v<N>_rr<N>.wav
```

- `GROUP`: the kind of drum. Known words (any case, `-` and `_` ignored):
  - KICK: kick, bd, bassdrum;
  - SNARE: snare, sd, sn;
  - HAT: hat, hh, hihat;
  - RIDE: ride, rd;
  - CYM: cym, cymbal, crash, china, splash, stack;
  - TOM: tom, toms, floortom, rack;
  - AUX: aux, perc, percussion.

  Any other group (FX, GONG, anything) loads as a plain layered piece
  with no articulations.
- `Name`: the drum (`BlackEarth`, `DarkWash20`). Several words are
  joined (`Big Kick` is `BigKick`).
- `Variant`: an all-capitals word after the name (`RAW`, `GATED`,
  `CAVERN`): another piece of the same drum.
- `Articulation`: a known word of the group as the last word before
  `_v`. Then all the group's files with that name are one piece with
  articulations, for example:
  - HAT: TightClosed, Closed, HalfClosed, Pedal, HalfOpen, Open,
    FootSplash, Shank;
  - RIDE and CYM: Bow, Bell, Edge, Crash, Choke;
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

- Each articulation of a piece has a key. Defaults from the table: the
  hi-hat on 41 (TightClosed), 42 (Closed), 43 (HalfClosed), 44 (Pedal),
  45 (HalfOpen), 46 (Open), 47 (FootSplash), 48 (Shank); the ride on 51
  (Bow), 53 (Bell), 59 (Edge), 50 (Choke). A piece with one articulation
  plays on every key.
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

## Audio

- WAV (16, 24 or 32-bit, integer or float) or FLAC, mono or stereo.
- One sample rate and one channel count across the pack (48 kHz, 24-bit
  is a good choice); the check reports a pack that mixes them.
- Trim the silence before the hit; leave the tail.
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

It lists every piece with its layers and round robins per articulation
and their keys, the kit maps and their rows, and warns about missing
layers, uneven takes, mixed sample rates or channel counts, map rows
that name nothing, and file names it cannot read. It exits 1 when the
folder holds no playable piece.

## Versions

- v1 (NIRUSAMPLE drum pieces, NIRUDAW 1.16): this document.
