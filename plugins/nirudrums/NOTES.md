# NIRUDRUMS notes

NIRUDRUMS plays sampled acoustic drums from MIDI. It reads open kit
formats (DrumGizmo, SFZ, Hydrogen, plain WAV folders), streams big kits
from disk, puts a drummer model between the MIDI part and the samples,
and sends fifteen mixer channels to their own stereo outputs. Without a
kit it plays its own synthesised starter kit. CLAP and VST3 only (an
instrument that loads files, like NIRUSAMPLE and NIRUBEAT). Editor: 980 x
560 logical pixels.

Superior Drummer and EZdrummer libraries are closed, encrypted formats
tied to Toontrack's license. NIRUDRUMS does not read them and never will.

## Source files

| File | Contents |
| --- | --- |
| `src/lib.rs` | The plugin: INFO, the `Plugin` impl, threads, latency |
| `src/params.rs` | The parameter table: 15 globals, 6 per piece (13), 8 per mixer channel (15) |
| `src/kit.rs` | The kit model: articulations, pieces, mic routing by name, samples, layers, the choice of a hit |
| `src/formats.rs` | DrumGizmo, SFZ, Hydrogen and WAV folder parsers (text and names only) |
| `src/xml.rs` | A small XML reader |
| `src/wav.rs` | WAV headers, ranges of frames, every channel |
| `src/loader.rs` | The loader thread, streaming decision, heads, the mailbox, the kit summary for the editor |
| `src/stream.rs` | The lock-free streaming pool and the streamer thread |
| `src/builtin.rs` | The synthesised starter kit |
| `src/mapping.rs` | The mapping presets and the REAPER note names |
| `src/humanize.rs` | The drummer model |
| `src/engine.rs` | Event queue, voices, chokes, hi-hat pedal, mixer, synthetic room, meters |
| `src/ui.rs`, `src/help.rs` | The editor views, the kit browser, hover help |
| `src/tests.rs` | Plugin tests (fixtures are made in the tests) |
| `examples/snap_views.rs` | Pictures of each view: `snap_views THEME OUT.png kit/mixer/humanize/mapping [SCALE] [KIT] [X,Y]` |
| `reaper/` | The REAPER note-name file and the two ReaScripts |

## Formats

The kit is chosen in the KIT view: KITS lists kits found in
`~/.local/share/nirux-audio/drumkits/` (OPEN KIT FOLDER), in DrumGizmo's
folders (`~/.local/share/drumgizmo`, `~/drumgizmo`, `/usr/share/drumgizmo`)
and in Hydrogen's (`~/.hydrogen/data/drumkits`,
`~/.local/share/hydrogen/data/drumkits`, `/usr/share/hydrogen/data/drumkits`);
BROWSE walks any folder. The path is text slot `kit`, saved with the
project. Kits are not copied: a multi-gigabyte kit stays where it is.

**DrumGizmo** (the most complete): `drumkit.xml` (any name) with
`<channels>`, `<instruments>` (`file`, `group`, `channelmap in/out`,
`<chokes>`), the instrument files (`<sample>` with `<audiofile channel
file filechannel>`, version 1 and 2), and the kit's `midimap*.xml` (the
one matching the kit file's suffix, `Midimap_full.xml` for
`DRSKit_full.xml`). Multichannel WAV files, any number of mics up to 32 per
hit, recorded bleed kept. Hits are chosen by measured loudness (see
below); `power` attributes are not needed. Instruments recorded per hand
(`Snare-LH`, `Snare-RH`) become one instrument whose hits know their hand.
Hi-hat `group`s choke each other.

**SFZ** (a drum subset): `#define`, `#include`, comments, `<control>`
(`default_path`, `note_offset`, `octave_offset`), `<global>`, `<master>`,
`<group>`, `<region>`; `sample`, `key`, `lokey`, `hikey`,
`pitch_keycenter`, note names (`c4` = 60), `lovel`, `hivel`,
`seq_length`, `seq_position` (sequential round robin), `lorand`,
`hirand` (random round robin without repeats), `group`, `off_by`,
`trigger=attack` (release regions are skipped), `volume`, `pan`,
`amp_veltrack`, `ampeg_release` (choke fade), `tune`, `transpose`,
`offset`, `group_label`. Other opcodes are ignored. WAV samples only.

**Hydrogen**: `drumkit.xml` (`<drumkit_info>`), instruments with
layers (0.9.7 and later inside `instrumentComponent`, older ones
directly or a single `filename`), `min`/`max` velocity, `gain`, `pitch`,
`volume`, `pan` or `pan_L`/`pan_R`, `muteGroup`. Instrument n plays on key
36 + n (Hydrogen's order). Hydrogen ships most kits as FLAC, which
NIRUDRUMS does not decode: those layers are skipped with a warning
(convert the kit to WAV).

**WAV folders**: a folder per piece or files named by piece. Velocity and
round robin hints in names: `kick_v3_rr2`, `Snare_Hard_02`,
`hh-closed-vel4-rr1`, `layer2`, `l2`, words ghost, soft, medium, hard,
accent; a trailing number is a round robin. Without velocity hints the
hits are sorted by measured loudness.

WAV: PCM 8, 16, 24, 32 bit, float 32 and 64 bit, plain or extensible,
any channel count. Kits at another rate than the host play resampled on
the fly (4-point Hermite, the same path as tuning). Kits at 88.2 or 96 kHz
in a 44.1 or 48 kHz project are read without an anti-aliasing filter; no
common kit is recorded like that.

Names become articulations by keywords (`kit::art_from_name`): kick,
kdrum, bd; snare, rimshot, side stick, rim click; hi-hat closed, tight,
half, semi, open, pedal, foot splash; tom, floor (ordered rack toms
first, then floor toms, by number and hi/mid/low); ride, bell, edge,
shank; crash (a second crash becomes Crash 2), china, splash;
tambourine, cowbell, clap. Names with choke, stop, rest, mute or whisker
are not used for an articulation (they stay on the kit's own map).

## Loading and streaming

The loader thread parses, reads every WAV header, then decides:
Disk streaming (MAPPING view) Auto streams kits larger than 640 MB (as
32-bit floats), Always streams every kit, RAM loads everything. A
streamed kit keeps the head of each hit in RAM: as long as fits 320 MB,
between 0.1 and 0.5 s (0.1 s with Always). Progress goes to the LCD (by
10 %) and the KIT view's bar; the new kit is handed to the audio thread
through a mailbox (`try_lock`), after the playing voices fade for 10 ms.
The old kit is freed on the loader thread.

Streaming (`stream.rs`): a pool of 32 slots, each with three chunks of
4096 frames for every mic channel, allocated with the kit. A hit that
outlives its head takes a slot at note-on; the streamer thread reads the
next chunks with `pread` while the head plays. The audio thread and the
streamer only exchange atomics (generation, wanted chunk, ready chunk;
the protocol is described at the top of `stream.rs`), so nothing locks
or allocates on the audio thread, and a slot reused by a new hit can
never deliver the old hit's audio. With no free slot a hit plays its
head and fades. Underruns (a chunk not read in time) play silence and are
counted.

## The built-in kit

Synthesised once per process at 48 kHz in four threads (0.18 s here),
shared by every instance: kick, snare, rimshot, side stick, four toms,
hi-hat closed, tight, half, open, pedal and foot splash, ride bow, bell
and edge, two crashes, china, splash, tambourine, cowbell and clap; 2 to 4
velocity layers each (softer is quieter and darker, 28 dB over the
layers), two round robins on kick, snare, closed hat and ride. Every hit
has a close mic and a stereo pair of overheads (delayed by distance,
panned by where the piece stands, less body on drums, a floor bounce).
84 hits, 47.6 MB. Nothing is sampled or copied.

## Outputs and the mixer

Sixteen stereo outputs: Main (1/2) and fifteen channels: Kick, Kick Out,
Snare, Snare Bottom, Tom 1, Tom 2, Tom 3, Tom 4, Hi-hat, Ride, Cymbals,
Overheads, Room, Ambience, Percussion (outputs 3/4 to 31/32, in this
order). Mic channels are routed by name (`kit::route_mics`): kick in or
out (sub, front, reso go to Kick Out), snare top or bottom, toms in order,
hi-hat, ride, cymbal spots, overheads (L/R found in names like OHL, OH L,
OH_Left), room and ambience (amb goes to Room unless the kit also has
room mics, far, hall, trash and mono go to Ambience). Mono kits (SFZ,
Hydrogen, WAV) send each piece to its own channel.

Each channel: fader, pan (balance for stereo), mute, solo, To Main (off:
only on its own output, for stems), high-pass, Punch (a transient
shaper, negative softens) and Saturation (unity for small signals). The
Main output is the sum of the channels with To Main on, times Output.

Per piece (KIT view): Level, Tune (resampled, plus or minus 12
semitones), Decay (shortens the ring: hold 8 ms, then a time constant
from 20 ms to 2.5 s; Off is natural), OH and Room (how much of the piece
the overhead and room mics carry, 0 to 200 %) and Bleed (the piece in the
other pieces' close mics). Kits without room mics (the built-in kit,
SFZ, Hydrogen, WAV) get a small synthetic room on the Room channel (a
four-line feedback delay network, about 0.75 s), fed by each piece's
close sound times its Room amount.

## Mapping

Mapping presets (MAPPING view, kept when a preset is chosen): GM (the
default, with REAPER note names), SD3/EZD (Toontrack's GM-extended
layout), GGD (GetGood Drums, Modern & Massive 2 default), AD2 (Addictive
Drums 2), MT Power (MT Power Drum Kit 2) and DrumGizmo (the DRSKit map as
articulations), plus Kit: the kit's own map (DrumGizmo midimap, SFZ keys,
Hydrogen order). A missing articulation falls back to the nearest one
(tight hat to closed, rimshot to snare, Tom 4 to Tom 3, ...).

Sources and confidence: MT Power from the vendor's REAPER drum map
(high); DrumGizmo from the kits' own midimap files (high); SD3/EZD from
community REAPER maps that agree with each other (medium to high, the
cymbal numbers past 49 differ between Toontrack kits); GGD and AD2 from
third-party tables (low to medium, check against the products' own map
windows). Aftertouch chokes are not available (see below), so every map
uses choke notes where the product has them.

The GM map, with NIRUDRUMS' extras below 35:

| Key | Plays | Key | Plays |
| --- | --- | --- | --- |
| 21 | Hi-hat Foot Splash | 41 | Tom 4 |
| 22 | Hi-hat Tight | 42 | Hi-hat Closed |
| 23 | Hi-hat Half Open | 43 | Tom 3 |
| 24 | Hi-hat by CC4 pedal | 44 | Hi-hat Pedal |
| 25 | Snare Flam | 45 | Tom 2 |
| 26 | Crash 1 Choke | 46 | Hi-hat Open |
| 27 | Crash 2 Choke | 47 | Tom 2 |
| 28 | China Choke | 48 | Tom 1 |
| 29 | Splash Choke | 49 | Crash 1 |
| 30 | Ride Choke | 50 | Tom 1 |
| 31 | All Cymbals Choke | 51 | Ride |
| 32 | Tom 1 Flam | 52 | China |
| 33 | Tom 3 Flam | 53 | Ride Bell |
| 34 | Ride Edge | 54 | Tambourine |
| 35, 36 | Kick | 55 | Splash |
| 37 | Snare Side Stick | 56 | Cowbell |
| 38 | Snare | 57 | Crash 2 |
| 39 | Clap | 59 | Ride Edge |
| 40 | Snare Rimshot | | |

Hi-hat: CC4 is the pedal (127 closed, 0 open, Hi-hat CC4 switch on).
Key 24 (and AD2's 7 to 9) plays closed, tight, half or open by the pedal;
closing the pedal chokes a ringing open hat; a closed, tight or pedal hit
chokes it too (kits with DrumGizmo groups or SFZ `off_by` use those
instead). CLAP note chokes stop the piece. A flam plays a grace note 18
to 28 ms before the main hit at 42 % of its velocity.

## The drummer (humanization)

A plugin cannot move notes in REAPER's MIDI items, so NIRUDRUMS reports
25 ms of latency (Look-ahead on) that the host makes up. Every event is
queued 25 ms ahead and a hit can be placed anywhere from 24.5 ms early to
25 ms late. With Humanize at 0 every hit lands exactly on its written
sample (tested at 44.1, 48 and 96 kHz). Without Look-ahead there is no
latency and hits can only come late.

The model (`humanize.rs`), all scaled by Humanize and by Timing or
Velocity:

- a feel per piece from the drummer style, plus Feel (Ahead minus 6 ms,
  Behind plus 6 ms);
- a slow drift of the time feel: two octaves of smooth value noise over
  16 and 4 beats of the song position (Drift scales it), so the time
  breathes rather than jitters (lag-1 autocorrelation above 0.5 in the
  tests, where white jitter would be 0);
- loud hits slightly later than soft ones;
- per-hit jitter, larger with fatigue;
- accents by the position in a 4/4 bar: downbeats up, beats a little,
  off-eighths a little down, off-sixteenths (ghosts) more; a backbeat
  lift for the snare on 2 and 4 (Accent scales it);
- fatigue: fast runs (under 160 ms apart) on one piece build up fatigue,
  which lowers the level up to 22 %, loosens the timing and drags; it
  recovers in rests;
- hand alternation for fast repeats (under 250 ms): the weak hand is a
  little softer and later, and on kits recorded per hand it plays that
  hand's samples;
- hits on two pieces at the same moment are spread by a few ms, like
  hands and feet;
- velocity jitter.

The jitter and the drift are functions of the song position and Take,
so a song plays the same way every time from any point, and a render
sounds like what was heard; Take picks another performance. Fatigue and
hands follow the hits as they come.

| Drummer | Feel (kick, snare, toms, hats, ride, cymbals) ms | Jitter | Drift | Velocity | Accent |
| --- | --- | --- | --- | --- | --- |
| Tight Studio | 0, +1, +0.5, -1, -0.5, +1 | 1.2 | 1.5 | 5 % | 6 % |
| Live Doom | +2, +6, +5, +2, +3, +7 | 3.0 | 4.5 | 8 % | 14 % |
| Laid-back Goth | +0.5, +8, +3, +1, +2, +3 | 1.8 | 2.5 | 5 % | 8 % |
| Driving Rock | -1.5, +2, 0, -4, -3, +0.5 | 2.0 | 3.0 | 7 % | 12 % |
| Sloppy Punk | -3, -2, -2, -5, -4, -1 | 5.5 | 6.0 | 14 % | 10 % |
| Ritual | +1, +3, +2, +2, +2, +4 | 3.5 | 5.0 | 11 % | 20 % |

## Choosing a hit

Ranged kits (SFZ, Hydrogen, named WAV layers): the layer by velocity, a
round robin by random choice that never repeats the last hit and rarely
the one before (sequential for SFZ `seq_length`). Level kits (DrumGizmo,
unnamed WAV folders, the built-in kit): every hit has its measured
loudness (the peak of the first 30 ms of its loudest mic); the hit
closest to the velocity's target wins, with a random spread (Variation)
and a penalty for the last three hits, and its level is nudged towards
the target (within 9 dB) so layers join smoothly. Dynamics sets how much
velocity changes the level on top (60 % is the kit's own response).
When a kit has fewer than three round robins (and always on level kits)
Variation also adds tiny per-hit differences: up to 7 cents of pitch, a
start up to 0.8 ms later, a gentle top-end filter and 0.5 dB of level.
Up to four voices per instrument (six for cymbals) and 64 in all.

## Factory presets

Init (the built-in kit, Tight Studio at 35 %), Live Doom, Laid-back
Goth, Driving Rock, Sloppy Punk, Ritual, Tight Studio, Quantized
(Humanize 0), Doom Tight Kick (short punchy kick, dry snare) and Stems
(every channel only on its own output). Each has a `tags` line. A preset
never changes the kit, the mapping, Look-ahead, streaming or the CC4
switch.

## REAPER

`reaper/NIRUDRUMS.txt` is the note-name file of the GM map. It is the
same text the kit writes from `Plugin::note_names()`
(`niruaudio_note_names`), so `xtask bundle` already produces
`midi-note-names/NIRUDRUMS.txt` and `install.sh` copies it to REAPER's
`MIDINoteNames` folder. A test keeps the file and the table equal.

`reaper/NIRUDRUMS - Build multichannel tracks.lua`: for the selected
track with NIRUDRUMS it sets 32 track channels, turns off the plugin's
To Main switches, turns off the track's master send and builds a folder
`<track> Outputs` right below with fifteen named tracks (Kick to
Percussion), each with a send from the instrument track's pair (3/4 to
31/32) to its 1/2. The folder is the drum bus. One undo step.

`reaper/NIRUDRUMS - Humanize selected MIDI items.lua`: asks for
Humanize, Drummer (1 to 6), Feel, the largest shift and Take, and moves
and re-velocities the notes of the selected items (or only the selected
notes) with the same model, keeping their lengths. Set NIRUDRUMS'
Humanize to 0 afterwards. One undo step.

Install both into REAPER's resource path `Scripts/NIRUX/` and load them
in the Actions list (New action > Load ReaScript). No Lua interpreter was
available on the build machine: the scripts were checked for balanced
blocks and brackets only, and against REAPER's API names.

## Cost and RAM

Measured with the tests in release on a busy 16th groove (hats every
16th, kick, snare backbeat, crashes, tom fills, 48 kHz, 256-frame blocks,
Humanize on), on this machine's thread CPU clock while other builds ran:

| Kit | CPU (one core) | RAM |
| --- | --- | --- |
| Built-in (3 mics per hit, synthetic room) | 1.1 % | 47.6 MB, shared by every instance |
| Six-mic DrumGizmo fixture, 44.1 kHz resampled, streamed, Punch on all channels | 2.3 % | heads + 12 MB pool |
| ShittyKit 1.2 (8 mics, 24 bit, 44.1 kHz; 47 of its 139 files) | 2.8 % in RAM, 2.8 to 3.1 % streamed | 136 MB in RAM, or 6.3 MB heads + 12 MB pool streamed |

Inaudible tails (under -110 dB for four sub-blocks after 0.2 s) end
early. The editor draws only what changed; a moving frame is about 0.3
ms. Silence in gives silence out and the plugin sleeps after its tail;
`tail_samples` reports 6 s.

## Tests

`cargo test -p nirudrums --release` (38 tests, one more ignored):
format parsers from fixtures made in the tests (a six-mic DrumGizmo kit
with a midimap and a hi-hat group, an SFZ with defines, sequential and
random round robins, release regions and `off_by`, a Hydrogen kit with a
FLAC layer, WAV folders with and without velocity names), velocity
layers getting louder, round robins never repeating, the hi-hat pedal
and chokes, flams, every mapping preset playing the built-in kit,
streaming bit-identical to full preload (every output, 0 underruns),
no allocation in `process` (a counting allocator), the look-ahead
keeping hits on the grid at Humanize 0, the drummer's mean offsets by
feel and style, bounded range and correlated drift, fatigue, routing
(each piece on its channel, bleed and OH amounts, To Main, the main
mix equal to the sum of the channels), mute, solo, pan, tuning and
decay, stability at 44.1 to 192 kHz with extreme settings, silence when
idle and after the tail, the loader thread, the browser, every factory
preset with known keys, every parameter in the editor, no overlapping
controls, hover help, and the cost. `real_kit` (ignored) loads a real kit:
`NIRUDRUMS_REAL_KIT=/path/kit.xml cargo test -p nirudrums --release
real_kit -- --ignored --nocapture`.

## Kit features that would help

- Aftertouch: `Note::from_midi` drops polyphonic aftertouch (0xA0) and
  channel pressure (0xD0), and the CLAP wrapper does not pass note
  pressure, so cymbal grabs by aftertouch (as e-drums and Superior
  Drummer send them) cannot work. A `NoteKind::Pressure { key, value }`
  would let NIRUDRUMS choke a cymbal on aftertouch.
- The `File` widget lists files three levels deep and imports by copying,
  which does not suit multi-gigabyte kit folders; NIRUDRUMS has its own
  browser in the KIT view instead.
