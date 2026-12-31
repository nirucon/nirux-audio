# NIRUDRUMS notes

NIRUDRUMS plays sampled acoustic drums from MIDI. It reads the NIRU-DS
drum packs (2.0, docs/DRUMPACK.md v1.1) and open kit formats (DrumGizmo,
SFZ, Hydrogen, plain WAV or FLAC folders), streams big kits from disk,
puts a drummer model between the MIDI part and the samples, and sends
nineteen mixer channels to their own stereo outputs. NIRUDRUMS 2.0.0
(`DRUMS_VERSION`; the plugin binary carries the suite's version). Without a
kit it plays its own synthesised starter kit. CLAP and VST3 only (an
instrument that loads files, like NIRUSAMPLE and NIRUBEAT). Editor: 980 x
560 logical pixels.

Superior Drummer and EZdrummer libraries are closed, encrypted formats
tied to Toontrack's license. NIRUDRUMS does not read them and never will.

## Source files

| File | Contents |
| --- | --- |
| `src/lib.rs` | The plugin: INFO, the `Plugin` impl, threads, latency |
| `src/params.rs` | The parameter table: 15 globals, 6 per piece (13), 8 per mixer channel (19: the 15 of 1.x, then Tom 5, Tom 6, Crushed, Far), then Audience view. Append only |
| `src/pack.rs` | 2.0: NIRU-DS kits: the kit text (`KitSpec`), kits from kit maps and characters, swaps, MATCH LEVEL, the kit library, the loader description with mic layers, the pack index |
| `src/kit.rs` | The kit model: articulations, pieces, mic routing by name, samples, layers, the choice of a hit |
| `src/formats.rs` | DrumGizmo, SFZ, Hydrogen and WAV folder parsers (text and names only) |
| `src/xml.rs` | A small XML reader |
| `src/wav.rs` | WAV headers, ranges of frames, every channel |
| `src/flac.rs` | FLAC headers, whole and indexed decoding (with `claxon`), a small FLAC writer for the tests |
| `src/resample.rs` | The polyphase windowed-sinc rate converter (kit rate to host rate) |
| `src/loader.rs` | The loader thread, streaming decision, heads, the mailbox, the kit summary for the editor |
| `src/stream.rs` | The lock-free streaming pool and the streamer thread |
| `src/builtin.rs` | The synthesised starter kit |
| `src/mapping.rs` | The mapping presets and the REAPER note names |
| `src/humanize.rs` | The drummer model |
| `src/engine.rs` | Event queue, voices, chokes, hi-hat pedal, mixer, synthetic room, meters |
| `src/ui.rs`, `src/help.rs` | The editor views, the kit browser, hover help |
| `src/ui/ds.rs` | 2.0: the KIT view of a pack kit: the drum table, the swap list, SAVE KIT, characters, the missing-pack dialog, undo |
| `src/tests.rs` | Plugin tests (fixtures are made in the tests) |
| `src/tests_ds.rs` | 2.0 tests: generated packs, mic layers, stacked SFZ regions, mixed packs, MATCH LEVEL, swaps, the library, the kit view |
| `examples/rtbench_kit.rs` | A real-time benchmark of a pack kit (and `nirusample` `examples/rtbench_drumkit.rs` for one NIRUSAMPLE a drum) |
| `examples/snap_views.rs` | Pictures of each view: `snap_views THEME OUT.png kit/mixer/humanize/mapping [SCALE] [KIT] [X,Y]` |
| `reaper/` | The REAPER note-name file and the two ReaScripts |

## Formats

The kit is chosen in the KIT view: KITS lists kits found in
`~/.local/share/nirux-audio/drumkits/` (KIT FOLDER), in DrumGizmo's
folders (`~/.local/share/drumgizmo`, `~/drumgizmo`, `/usr/share/drumgizmo`)
and in Hydrogen's (`~/.hydrogen/data/drumkits`,
`~/.local/share/hydrogen/data/drumkits`, `/usr/share/hydrogen/data/drumkits`);
BROWSE walks any folder. PLACES... (0.11) opens the kit's shared file
browser (`Shared::request_browse`: `.sfz` and `.xml` files, or USE THIS
FOLDER for a Hydrogen or WAV folder kit; starts in `~/Music/Drum-machines`
when it exists, remembers `nirudrums.kit`); the in-view browser stays for
its kit detection. The path is text slot `kit`, saved with the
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
`offset`, `group_label`. Other opcodes are ignored. WAV and FLAC
samples (others are skipped with a warning).

**Hydrogen**: `drumkit.xml` (`<drumkit_info>`), instruments with
layers (0.9.7 and later inside `instrumentComponent`, older ones
directly or a single `filename`), `min`/`max` velocity, `gain`, `pitch`,
`volume`, `pan` or `pan_L`/`pan_R`, `muteGroup`. Instrument n plays on key
36 + n (Hydrogen's order). WAV and FLAC layers (most Hydrogen kits are
FLAC); other files are skipped with a warning.

**WAV folders** (WAV or FLAC files): a folder per piece or files named by piece. Velocity and
round robin hints in names: `kick_v3_rr2`, `Snare_Hard_02`,
`hh-closed-vel4-rr1`, `layer2`, `l2`, words ghost, soft, medium, hard,
accent; a trailing number is a round robin. Without velocity hints the
hits are sorted by measured loudness.

WAV: PCM 8, 16, 24, 32 bit, float 32 and 64 bit, plain or extensible,
any channel count. FLAC: 8 to 32 bit, any channel count, any block size
(decoded by `claxon` 0.4.3, Apache-2.0, pure Rust; its license is in
`licenses/`). Files are recognised by their first bytes, not their
names. A FLAC frame header that leaves the sample size to STREAMINFO
(allowed, but no common encoder writes it) is not decoded. OGG Vorbis is
not read.

Names become articulations by keywords (`kit::art_from_name`): kick,
kdrum, bd; snare, rimshot, side stick, rim click; hi-hat closed, tight,
half, semi, open, pedal, foot splash; tom, floor (ordered rack toms
first, then floor toms, by number and hi/mid/low); ride, bell, edge,
shank; crash (a second crash becomes Crash 2), china, splash;
tambourine, cowbell, clap. Names with choke, stop, rest, mute or whisker
are not used for an articulation (they stay on the kit's own map).

### Kits at another rate

Every sample is converted to the host rate when it is read, on the
loader thread for what lives in RAM and on the streamer thread for
streamed chunks (`resample.rs`): a polyphase windowed-sinc filter
(Kaiser, beta 9, 40 zero crossings each side) whose transition band ends
at the lower of the two Nyquist frequencies. The phase table has a row
per phase of the rate pair (`rout / gcd`: 160 for 44.1 to 48 kHz, 1 for
96 to 48), so the common pairs are exact; odd pairs round the phase to
1/4096 of a frame. The voices then play at the host rate, and per-piece
Tune still uses the cheap 4-point Hermite interpolator on data that is
already band-limited. The audio thread does no more work than before
(less: an untuned voice at the host rate copies instead of
interpolating).

Measured (release, `resample::tests`, one core of this machine):

| Rate pair | Taps | Alias of a tone above the new Nyquist | Cost per output frame and channel |
| --- | --- | --- | --- |
| 96 to 48 kHz (30 kHz tone) | 174 | -107.5 dB | 55 ns |
| 96 to 44.1 kHz (26 kHz) | 190 | -102.0 dB | 63 ns |
| 88.2 to 48 kHz (25 kHz) | 160 | -100.5 dB | 52 ns |
| 48 to 44.1 kHz (23 kHz) | 96 | -97.4 dB | 37 ns |
| 44.1 to 48 kHz | 88 | (upsampling) | 31 ns |

The passband is flat (a 15 kHz tone within 0.05 dB); the top of the band
rolls off from about 0.87 of the lower Nyquist (20.8 kHz at 48 kHz, 19.1
kHz at 44.1 kHz). Through the whole plugin a 30 kHz burst in a 96 kHz kit
comes out of a 48 kHz project 107 dB below a 1 kHz burst, loaded whole
or streamed (`high_rate_kits_do_not_alias`); plain decimation, as before,
would have let it through at full level. The conversion of a 44.1 kHz
kit for a 48 kHz project costs about 1 s of loader time per 35 million
sample frames (136 MB as floats). Each output frame depends only on its position
and the input, with a dot product in a fixed order, so a sample converted
whole and the same sample converted a chunk at a time are bit-identical:
streamed and RAM kits sound the same (tested at every output). SFZ
`offset` is converted with the sample. The built-in kit (made at 48 kHz)
is converted once per host rate with the same filter and shared.

### Kits from `nirux-audio kits` (0.10)

The command writes one SFZ file per drum machine into
`~/.local/share/nirux-audio/drumkits/Vintage <Group>/`: one opcode a line,
`default_path` relative to the SFZ file, `group_label` names, General MIDI
keys for the main sounds and every other sound on keys 84 to 127 grouped by
kind, with sequential round robins when a kind has more sounds than keys
(layout in `plugins/nirubeat/NOTES.md`, "Sample kits"). A kit folder now
lists up to 256 SFZ files (it was 12), and choosing KITS scans again, so a
new kit shows up without RESCAN.

## Loading and streaming

The loader thread parses, reads every WAV and FLAC header, then decides:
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
head and fades.

FLAC streams too, without a decoded copy in RAM or on disk: when a kit
streams, the loader decodes each streamed FLAC file once and keeps an
index of its frames (byte offset and first sample of each, 16 bytes per
FLAC frame of usually 4096 samples); the streamer reads and decodes only
the frames a chunk needs (plus one frame on each side for the rate
converter's window). Loading a streamed FLAC kit therefore reads the
whole kit once (compressed size); RAM held FLAC kits decode straight
into RAM. A converted chunk reads the input frames the filter needs on
both sides, so a chunk costs a little more than its share of the file. Underruns (a chunk not read in time) play silence and are
counted.

## NIRU-DS packs (2.0)

A pack kit is a list of drums, each from a pack (by `drumpack::pack_ref`,
relative to the sample root, `NIRU_SAMPLE_ROOT` or `~/Music/Drum-machines/NIRU
Drum Samples`) with its piece id, the keys of its articulations, its
level, tune, pan, velocity curve, Room, Crushed and Far levels (or off)
and, after a swap with MATCH LEVEL, the loudness it is brought to
(`pack::KitSpec`, TOML). It is the text slot `kitspec`. Choosing a kit
map in the list writes `kit` (the pack), `kitmap` ("ABYSS", "AUTO KIT")
and `character` and clears `kitspec`; the loader then makes the kit from
the pack (`drumpack::kit_choices`, `with_character`, the AUTO KIT of a
pack without maps). A swap or a trim writes `kitspec`.

`pack::desc` makes the loader's description: one instrument per
articulation of each drum, its layers and round robins from the pack,
every hit one sample whose channels are the close file and the file of
each mic layer that is on (`drumpack::mic_file`), on the Room, Crushed
or Far channel by the mic folder's name (another mic folder goes to
Ambience). A mic layer that is off is not in the description, so its
files are never opened. Hits of one drum may differ in length (a far
mic rings longer); each file is read to its own end. Mono files play in
the middle, other rates are converted on load (as every kit), a drum
from a pack without mic layers has no room sound (no synthetic room for
pack kits). Chokes come from the pack (closing hats, a cymbal's Choke).
The kit's own keys always play (the Mapping presets are for the other
formats).

Level, tune, pan, curve and the mic levels are live: the loader thread
writes them into a table of atomics the audio thread reads at each hit
(`kit::Trims`), without loading again. A swap, a mic layer turned on or
off or another kit is loaded on the loader thread while the old kit
plays, then handed over in one block. MATCH LEVEL measures each drum's
close mic peak in the first 30 ms of its hardest layer (`loudness`) and
brings a swapped drum to the loudness of the drum it replaced.

SAVE KIT writes `~/.local/share/nirux-audio/kits/NAME.toml`, never into
a pack. A kit whose pack is missing loads the rest and names the drums
that did not load with `drumpack::missing_pack_text` (a dialog in the
KIT view; NIRUDAW can show the same text).

Pack kits stream in Auto above 96 MB with heads of 0.1 to 0.25 s (a
128 MB budget). Measured on the synthetic mirror of NIRU-DS-MORBID
(5888 files of about 0.3 s, 42 drums a kit, 3 mic layers): all mics 1016
hits, 4064 files, 161 MB in RAM of 372 MB (streaming), RSS +152 MB; close
only 1016 files, 93 MB (all in RAM), RSS +94 to +121 MB. The real pack's
hits are about 4 s long: the heads stay at 0.1 s a hit, about 156 MB with
all mics and about 40 MB close only, and the rest streams. Reading the
pack the first time takes about 4 s (a cold folder scan), switching
between its kits 0.2 to 0.6 s on the loader thread.

Before 2.0 the SFZ reader took every region on the same key and velocity
range as a round robin; regions with the same `seq_position` are now one
hit heard from several mics (`RoomOnly/` stacked under the close region),
the others mic channels of the first at their own `volume`.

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

Twenty stereo outputs: Main (1/2) and nineteen channels: Kick, Kick Out,
Snare, Snare Bottom, Tom 1, Tom 2, Tom 3, Tom 4, Hi-hat, Ride, Cymbals,
Overheads, Room, Ambience, Percussion (outputs 3/4 to 31/32, in this
order, as in 1.x), then Tom 5, Tom 6, Crushed and Far (33/34 to 39/40,
2.0). The text slot `outputs_used` lists the channels the loaded kit
plays into ("0,2,12": 0 is Kick, output 3/4); the mixer and the meter
row dim the others. A channel with To Main off is only on its own
output, and the plugin counts sound on any output as sound, so a host
that puts silent plugins to sleep (NIRUDAW) keeps a stems-only kit
awake. In REAPER give the track 40 channels; the Build multichannel
tracks script (2.0) does that and builds the nineteen tracks. Audience
view mirrors every channel (image and pan) to the listener's side. Mic channels are routed by name (`kit::route_mics`): kick in or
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
Until the REAPER test the room was silent: it cleared itself whenever a
block's output was quiet, which was always the case while the first
input was still in its 7 ms pre-delay (longer than a 256-frame block). It
now holds until the input has passed the pre-delay and the longest line
(`builtin_kit_feeds_the_synthetic_room`).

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
`<track> Outputs` with fifteen named tracks (Kick to Percussion), each
with a send from the instrument track's pair (3/4 to 31/32) to its 1/2.
The folder is the drum bus. It goes right below the track at the
track's level: inside the same parent folder when the track is in one
(a folder the track closed now closes after the new folder), and after
the track's own children when the track is itself a folder (that track
keeps its master send, since its children go through it; its outputs
1/2 are silent with To Main off). A track that already sends to the
output tracks is refused with a message. One undo step.

`reaper/NIRUDRUMS - Humanize selected MIDI items.lua`: asks for
Humanize, Drummer (1 to 6), Feel, the largest shift and Take, and moves
and re-velocities the notes of the selected items (or only the selected
notes) with the same model, keeping their lengths. Notes never move
before the item's start (REAPER would cut them there and shorten them).
Set NIRUDRUMS' Humanize to 0 afterwards. One undo step.

Install both into REAPER's resource path `Scripts/NIRUX/` and load them
in the Actions list (New action > Load ReaScript).

### How the scripts were tested

In REAPER 7.86 on niruxwork (Debian 13, x86_64), in a throwaway copy
under `/tmp` (the program files only, a fresh `reaper.ini`, a temporary
HOME with only the freshly built `NIRUDRUMS.clap` in `~/.clap`, ALSA's
default device set to the null plugin, no audio device), started under
`xvfb-run` with `-nosplash -newinst`. A `Scripts/__startup.lua` built
each project, answered the scripts' dialogs (by replacing
`reaper.ShowMessageBox` and `reaper.GetUserInputs`), ran the scripts with
`dofile`, logged the track structure, sends and the plugin's To Main
switches, saved the project as RPP and rendered every track as a stem
plus the master (24-bit WAV, 48 kHz, 5 s, `RENDER_SETTINGS` 1). The
owner's REAPER, projects and plugins were not used or changed.

Results (two bars of a groove on the built-in kit, every piece):

- Build, plain track: 32 channels, master send off, `Drums Outputs`
  (folder start) with 15 children, the last closing the folder; sends
  3/4 to 31/32 into each child's 1/2, post-fader. Every child whose
  channel the kit has gets audio (Kick, Snare, Tom 1 to 4, Hi-hat, Ride,
  Cymbals, Overheads, Room, Percussion: peaks -4.6 to -15 dBFS); Kick
  Out, Snare Bottom and Ambience stay silent, as the built-in kit has no
  such mics. The instrument track's own stem (outputs 1/2) is silent and
  the master equals the folder exactly (same peak and RMS), so nothing
  is doubled. A control run without the script's switch-off (To Main on,
  master send off by hand) carries the whole kit on outputs 1/2 at the
  same level, which shows the switches act. REAPER applies the switches
  when the plugin next processes: read back before any processing (no
  audio device) they still show on, and off after the render.
- Build, track that closes a parent folder: the new folder lands inside
  the parent, its last child closes both folders, the track after stays
  outside; the parent's stem equals the master.
- Build, track that is a folder: the new folder comes after the track's
  children at the track's level (version 1.0 put it inside the track's
  own folder, where the bus fed back into the instrument track, and
  turned off the master send that the children need).
- Build twice: refused the second time (version 1.0 built a second
  folder). Undo removes everything in one step.
- Humanize, whole item, Humanize 50, Live Doom: 31 of 36 notes moved,
  at most 5.7 ms (mean 2.4 ms), lengths kept, velocities 1 to 127; undo
  restores every note.
- Humanize, only the selected snares, 100, Sloppy Punk, behind, at most
  8 ms: the 3 snares moved 7.8 ms, nothing else changed.
- Humanize, everything ahead at 100 (up to 14.6 ms): version 1.0 moved
  notes at the item start before it, REAPER cut them at the start and 2
  notes lost length; they now stay at the start and keep their length.

## Cost and RAM

Measured with the tests in release on a busy 16th groove (hats every
16th, kick, snare backbeat, crashes, tom fills, 48 kHz, 256-frame blocks,
Humanize on), on this machine's thread CPU clock while other builds ran:

| Kit | CPU (one core) | RAM |
| --- | --- | --- |
| Built-in (3 mics per hit, synthetic room) | 1.2 % | 47.6 MB, shared by every instance (another 44 MB per other host rate, converted once in 0.18 s) |
| Six-mic DrumGizmo fixture, 44.1 kHz converted to 48 kHz, streamed, Punch on all channels | 1.3 % (2.3 % when it was interpolated on the audio thread) | heads + 12 MB pool |
| ShittyKit 1.2 (8 mics, 24 bit, 44.1 kHz; 47 of its 139 files), measured before the rate converter | 2.8 % in RAM, 2.8 to 3.1 % streamed | 136 MB in RAM, or 6.3 MB heads + 12 MB pool streamed |

The rate converter runs on the loader and streamer threads (see Kits at
another rate); the audio thread only copies untuned voices.

2.0, a whole pack kit against one NIRUSAMPLE a drum (`examples/rtbench_kit`
and `nirusample` `examples/rtbench_drumkit`): the MORBID kit of the
synthetic NIRU-DS-MORBID mirror (42 drums, close, Room, Crushed and Far),
a two-bar groove at 120 BPM, 128-frame blocks at 48 kHz (2667 us), a
driver loop at SCHED_FIFO 80 waking at the block deadlines, 20 s after 3
s of warm-up, on urdr while another build ran:

| | DSP per block p50 / p99 / max | RSS for the kit | Load |
| --- | --- | --- | --- |
| One NIRUDRUMS, 19 outputs | 44 / 74 / 108 us (1.6 / 2.8 / 4.0 %) | +211 MB | 4.2 s |
| 42 NIRUSAMPLE, one a drum | 133 / 192 / 319 us (5.0 / 7.2 / 12.0 %) | +797 MB | 168 s |

No block went over its time in either. Every NIRUSAMPLE reads the pack
and keeps its own copy of its drum's hits; NIRUDRUMS reads the pack
once and streams.

Inaudible tails (under -110 dB for four sub-blocks after 0.2 s) end
early. The editor draws only what changed; a moving frame is about 0.3
ms. Silence in gives silence out and the plugin sleeps after its tail;
`tail_samples` reports 6 s.

## Tests

`cargo test -p nirudrums --release` (57 tests, two more ignored; 14 of
them in `tests_ds.rs` for 2.0: a pack kit map with its room mic and its
delay, a mic layer off not read, stacked SFZ regions, mixed rates and
mono, no made-up room, MATCH LEVEL, swaps keeping keys, trims and
outputs, the library and missing packs, the swap list order, 1.x
parameter places, audience view, the loader thread with live trims, a
stems-only kit staying awake, the kit view clicked through, the REAPER
script's tracks; `real_ds_pack` (ignored) measures a real pack with
`NIRUDRUMS_DS_PACK=folder`):
format parsers from fixtures made in the tests (a six-mic DrumGizmo kit
with a midimap and a hi-hat group, an SFZ with defines, sequential and
random round robins, release regions and `off_by`, a Hydrogen kit with a
FLAC layer and a skipped OGG layer, WAV folders with and without
velocity names), FLAC decoding (16 and 24 bit, compressed and verbatim
frames from a small FLAC writer in `flac.rs`, whole and through the
frame index), the fixture kit as FLAC sounding bit-identical to the
same kit as WAV, loaded whole and streamed, the rate converter (aliases
of tones above the new Nyquist below -60 dB for 96, 88.2 and 48 kHz
sources, a flat passband, chunks bit-identical to whole), a 96 kHz kit
in a 48 kHz project through the whole plugin, the built-in kit at 44.1
kHz, the synthetic room, velocity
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
