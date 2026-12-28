# NIRUMASTERLAB notes

NIRUMASTERLAB is the step after NIRUMASTER: from finished mixes to a
release in every format. It is three things sharing one Rust core:

* `crates/nirumasterlab-core`: the chain, analysis, offline render, sample
  rate conversion, dither, deliverable rules and checks, DDP write and read,
  CD-Text, CUE, FLAC, WAV/BWF, MP3, the project file and the presets.
* The plugin NIRUMASTERLAB (CLAP and VST3) for the master bus.
* The app `nirumasterlab` (in this crate: `src/lab`, the binary is
  `src/bin/nirumasterlab`): albums, the timeline, playback, inserts,
  deliverables, the DDP reader, CD burning and reports.
* `crates/niruhost` and its helper `nirumasterlab-host`: CLAP and VST3
  plugin hosting out of process, for the app's insert slots.

## The chain

```text
in -> input gain (Auto input + Input + track trim)
   -> DC block (5 Hz) -> tone EQ (minimum phase; a linear phase FIR of the
      same curve in app renders)
   -> M/S EQ (0.15, off by default; minimum phase everywhere)
   -> dynamic EQ: mud (150-600 Hz), harshness (1.5-8 kHz), de-ess (4-12 kHz;
      on both channels, the mid or the side)
   -> multiband (LR4 split, each band held steady against its own 3 s level)
   -> glue (stereo linked, side-chain high-pass at 90 Hz, program release)
   -> punch (0.15, an upward transient shaper, off by default)
   -> warmth (tube, console or transformer at 2x)
   -> tape (emphasis, saturation at 2x, head bump and dip, the speed's and
      formulation's top end, wow and flutter on a modulated delay, hiss)
   -> stereo (width in mid/side, mono below with LR4, air on the sides)
   -> drive (Auto drive + Drive) -> soft clip (2x) -> true-peak limiter
      (8x detection, look-ahead, from NIRUMASTER)
   -> preview (plugin and app playback only)
```

The oversampled stages use a 63 tap linear phase half-band (about 90 dB of
image rejection, flat to 0.42 of the rate): with every macro at zero the
chain is a pure delay, bit for bit (tested). A stage that is off is a plain
delay of the same length; switching it on rebuilds the filter history from
the kept inputs and crossfades, so nothing clicks or moves in time.

Latency: 356 samples at 48 kHz (7.4 ms: the tape line 3 ms, the limiter's
look-ahead and three oversamplers), always the same, reported exactly
(tested).

### The macros

| Macro | What it does |
| --- | --- |
| Loudness | The target (integrated LUFS). Auto level sets the input and the drive into the limiter for it. |
| Weight | Up: a low shelf at Low Hz (up to +3.5 dB), a gentle dip above it so it stays clear, a firmer low band. Down: leaner, the low cut rises. |
| Warmth | Tube, console or transformer harmonics (up to 10 dB into the curve, the same back out), a transformer bloom at 90 Hz, a softer top and a slight tilt down. |
| Air | A high shelf at High Hz (up to +-3.5 dB); more air also raises the de-esser. |
| Glue | Glue compression (threshold from -6 to -20 dBFS on the detector, the Glue ratio), and a little multiband. Slow attacks let the punch through. |
| Width | Side level from 50 to 160 %; Mono below keeps the lows centred. |
| Clarity | Dynamic cuts where mud and harshness stick out of the music's own balance (up to 4 and 3.5 dB), a light static de-mud, a steadier top band. |
| Tape | Drive into the tape curve with emphasis (highs saturate first), head bump, the machine's top end, wow and flutter: subtle to obvious. |

The Advanced page has the detail: Level (Auto or Manual, Input, Drive,
Ceiling, Release, Soft clip, Level match), EQ, Dynamics, Colour (warmth type,
tape speed and formulation: Ferric, Chrome, Metal, Studio reel, Hot reel;
wow and hiss), Stereo, DC block and Dither.

### Auto level

Every preset is voiced for a mix at about -18 LUFS (`NOMINAL_LUFS`): Auto
first brings the mix there, so the thresholds do the same on a quiet and a
hot mix. Then it drives the soft clip and the limiter so the master lands on
the Loudness target.

* App: exact, offline. The pre part of the chain runs once, the post part
  (drive, clip, limiter) for each level tried; a secant search lands within
  0.05 LU in three or four tries. Track mode: each track on the target plus
  its level offset. Album mode: the loudest mix lands on the target and every
  track gets the same input and drive, so the album keeps its dynamics.
* Plugin: it listens. In Auto it learns the input (8 s of music) and then
  the drive (two or three passes of 6 s) while the song plays, keeps them
  with the project (data words, not presets) and moves the drive with the
  Loudness knob. LEARN AGAIN listens again. It never learns while the host
  renders offline: print in Manual, or after learning.

## Previews (plugin and app)

CD 16-bit (dither to 16 bits, shaped or TPDF, at the session rate), Vinyl
(the vinyl profile: mono below 150 Hz, more de-essing, a gentler top, no soft
clip, at most -13 LUFS), Tape (a ferric cassette after the master: what a
duplicator's tape does), Streaming (the platform's level: Spotify -14,
Apple Music -16, YouTube -14, Tidal -14 LUFS and, since 0.15, Spotify Loud,
Amazon Music, Deezer and SoundCloud, see 0.15; quiet masters
are turned up only where the platform does and only as far as the peaks
allow) and Codec (the band an encoder keeps; the app's CODEC CHECK and the
renders measure the real MP3 and AAC). Compare (before and after, B in
the app): Matched (after) and Bypass (before, the mix in time) crossfade
and play at the loudness of the quieter of the two: the louder one is
turned down, never the quieter up, so nothing clips and louder never wins
(0.14; before, Matched could raise a quiet master and Bypass played a
loud mix as it was).

## Deliverables

| | Files | Checks |
| --- | --- | --- |
| Digital | WAV (BWF: bext v2 with loudness, LIST/INFO, ISRC in axml per EBU Tech 3352 and in INFO), FLAC (Vorbis comments, ISRC, barcode, front cover), MP3 (lame or ffmpeg, ID3v2.3 with TSRC and cover) at 44.1, 48 or 96 kHz, 16 or 24 bit | true peak under the ceiling (Auto: -1 dBTP, -2 for masters louder than -12 LUFS), loudness on target, clipping, DC, PLR, the MP3 decoded again (a delivered file: over 0 dBTP fails), AAC 256 decoded again (what platforms make: a warning), platform levels |
| CD | 16-bit 44.1 kHz image (dithered), DDP 2.0 (read back and verified after writing), CUE/BIN, CD-Text | Red Book: 1 to 99 tracks, at least 4 s each, the 2 s first pregap, at most about 79:57 (a warning above 74:00), indexes, ISRC syntax and duplicates, UPC/EAN check digit, CD-Text characters and sizes |
| Vinyl | 24-bit WAV per side (48 or 96 kHz), a timing sheet | side length for the size and speed (7, 10, 12 inch; 33, 45 rpm), lows mono below 150 Hz, phase, too much top end, sibilance, bright tracks near the label (inner grooves), peaks |
| Tape | 24-bit WAV per side, reference tones (1 kHz at 0 VU, 1 kHz and 40 Hz at -10 VU, 10 kHz at -20 VU, 0 VU = -18 dBFS by default), a timing sheet | side length (C46, C60, C90, reels), 3 dB of headroom, how much a ferric cassette would compress the top |

Every deliverable gets `Report.txt`, `Report.html` (print it to PDF from a
browser) and `checksums.md5`; a `Summary.txt` sits on top. Each track is
mastered at its deliverable's rate (the mix is converted first), so the
limiter is the last thing to touch the audio.

Album work: track order, gaps (CD pregaps), equal power crossfades, fades,
edit points, per track trim, level offset, tilt, low and air (the track
chain, before the album chain), CD index marks, sides (or automatic: the
fewest sides with the shortest longest side), reference tracks played level
matched.

## DDP

The official DDP 2.0 specification belongs to DCA and is not public. The
writer follows the layout common mastering tools write, worked out from
public sources: the field order and widths from the ddplib loaders
(NonStaticEu/ddplib), values from DDP_master, reader variants from
cdda2img, the file set from the HOFA, makeDDP and kuon-rnd guides (details
and choices in `crates/nirumasterlab-core/src/ddp.rs`). Files: DDPID,
DDPMS (the audio stream, the PQ descriptor and CD-Text when used), PQDESCR,
IMAGE.DAT (16-bit little-endian, starting with track 1's 2 s pregap),
CDTEXT.BIN and CHECKSUM.MD5. Tests: write then read is bit exact, and a DDP
built by hand from literal field strings reads as expected. Check every
image in an established DDP player or with the plant before production.

## Design choices

* **Audio out (app):** JACK through PipeWire's own libjack (loaded by its
  path, as `pw-jack` does, so it joins the PipeWire graph next to REAPER
  with no setup on Void and Debian), then the system libjack (Arch's is
  PipeWire's), then ALSA ("default", which is PipeWire with pipewire-alsa),
  then a silent output. Libraries are loaded at run time, so building needs
  no -dev packages. `NIRUMASTERLAB_AUDIO=jack|alsa|null` forces one. The
  engine runs at the output's rate; mixes are converted when loaded.
* **FLAC:** an encoder of our own (fixed predictors 0 to 4, verbatim and
  constant subframes, Rice partitions with exact bit counts, all four stereo
  modes, frames encoded in parallel): about 400x realtime for 96 kHz
  24-bit stereo, checked bit exact against claxon and ffmpeg in the tests
  (and `flac -t` where installed). No LPC: files are a few percent larger
  than `flac -8`.
* **MP3:** lame when installed (`--preset insane` or `-V 0`, `-q 0`),
  else ffmpeg's libmp3lame, never linked. The ID3v2.3 tag is written by
  NIRUMASTERLAB (the same with either tool, covers of any size). ffmpeg's
  AAC check uses its "fast" coder: the default one puts spikes into dense
  masters (measured +7 dBTP from a -2 dBTP master).
* **SRC:** a Kaiser windowed-sinc (from NIRUNAM, improved): flat within
  0.00001 dB to 20 kHz, aliasing at least 128 dB down, exact lengths, no
  delay.
* **Dither:** TPDF (2 LSB peak to peak) or noise shaped (a 9 tap F-weighted
  filter), only when the bit depth is reduced; silence stays silence.

## Presets (70)

Plain TOML in the kit's format, shared by the app and the plugin; your own
presets (SAVE in either) live in `~/.local/share/nirux-audio/presets/nirumasterlab/`.
The voicing intent:

* **Dark Ambient:** dynamics kept, low loudness (-18 to -20 LUFS), wide,
  slow limiter release. Abyssal Space, Cold Cavern Drift, Ritual Ash Tape.
* **Death Industrial:** dense and heavy, console or tube drive, soft clipped
  peaks, harshness held down so it stays a wall, not a hiss. Rust Furnace,
  Power Electronics Wall, Concrete Bunker.
* **Industrial (EBM too):** punch through slow glue attacks, mono bass,
  bright synths. Steel Pulse EBM, Factory Floor, Cold Machine.
* **Death Metal:** loud but articulate, harsh guitar resonances tamed,
  steady lows, mono below 140 Hz. Death Metal Modern, Old School Death,
  Brutal Low Tuned.
* **Black Metal:** tremolo guitars clear without harshness (Clarity, the
  de-esser on the fizz), lean or thin on purpose. Raw Black Metal,
  Atmospheric Black Metal, Second Wave Frost.
* **Doom:** weight without mud (Weight with the mud band watched),
  transformer lows, slow glue. Doom Weight, Epic Doom Hall, Traditional
  Doom Valve.
* **Funeral Doom:** enormous and slow, long releases, wide, dynamics kept.
  Funeral Procession, Mourning Cathedral, Grave Earth Tape.
* **Sludge and Stoner:** thick console drive, clipped peaks, fuzz with room.
  Sludge Swamp, Stoner Fuzz Desert, Smoke Filled Reel.
* **Dungeon Synth:** cassette with wow and hiss, or clean and roomy.
  Dungeon Tape Hiss, Castle Keep, Winter Crypt.
* **Pagan and Neofolk:** natural, open, voices smooth. Pagan Hearth,
  Neofolk Acoustic, Forest Ritual.
* **Gothic and Darkwave:** club loudness and air, or velvet warmth. Darkwave
  Club, Gothic Rock Velvet, Cold Wave Night.
* **Drone:** still and huge, barely limited. Drone Monolith, Feedback
  Altar, Endless Hum.
* **Vintage:** 70s Tape Warmth (a studio reel at 15 ips), 80s Cassette Demo
  (ferric, hiss, wow), 90s CD Era (louder, brighter, clipped a little),
  Rehearsal Tape Black Metal (a boombox cassette into the red), Warm Reel to
  Reel (a hot reel at 30 ips), Transformer Warmth (just iron).
* **Delivery:** Vinyl Doom, Vinyl Dark Ambient, Cassette Duplication
  Master, Streaming Dynamic, CD Loud Master.
* **Start:** Init and Transparent Master (the Transparent style).
* **Rock (0.15):** Rock Arena (firm lows, open top, steady glue), Classic
  Rock Warmth (valve mids, a 15 ips reel), Garage Rock Edge (lean, bright,
  clipped hard).
* **Pop and Modern (0.15):** Modern Pop Sheen (bright, tight sub, wide),
  Radio Ready (dense and loud, multiband, the vocal forward), Indie Pop Air
  (airy, light glue).
* **Electronic (0.15):** Club Master (big mono sub, crisp top), Synthwave
  Glow (warm, wide, chrome tape), Deep House Space (round lows, space).
* **Hip Hop (0.15):** Hip Hop Boom (heavy round lows, clear vocal), Trap
  Sub (808 in mono below 180 Hz, the clipper working), Lo-fi Beat Tape
  (dusty cassette with wow, a darker top).
* **Acoustic and Folk (0.15):** Acoustic Natural, Singer Songwriter Warm,
  Folk Room: light or no glue, the dynamics kept.
* **Jazz and Classical (0.15):** Concert Hall, Jazz Club Warmth, Chamber
  Clarity: transparent, only the peaks caught; the style keeps the
  album's dynamics between songs.
* **Spoken Word and Podcast (0.15):** Podcast Voice (-16 LUFS, rumble cut,
  de-essed, narrow), Audiobook Clean (-18, gentle), Radio Voice (-14,
  dense and present).

Golden outputs: `crates/nirumasterlab-core/testdata/preset-goldens.txt`
holds every preset's fingerprint (band levels, side level, crest, peak on a
generated test mix); a preset whose sound changes fails the test. New
presets are added with `NIRUMASTERLAB_BLESS_NEW=1`, which only appends.

## REAPER

Render the mixes from REAPER as 24-bit WAV at the project rate, without
dither, normalisation or a limiter on the master, peaking below 0 dBFS
(File > Render: WAV, 24 bit PCM, Dither off, Normalize off). Save that as
a render preset in REAPER's render dialog (Presets > Save) if you like;
NIRUMASTERLAB does not touch REAPER's settings. The plugin on REAPER's
master bus: learn the level while playing, then render with Level on
Manual or after learning.

## Resource use (i7-1165G7, release)

* Plugin at 48 kHz with a busy preset (Doom Weight plus tape and soft clip):
  about 4.5 % of one core; neutral settings about 2 %. The 8x true-peak
  limiter (1.1 %) and the full metering with true peak (0.7 %) are the
  biggest parts; stages that are off cost almost nothing.
* App (measured on Xvfb with the silent output): stopped about 0.5 % of
  one core (the output renders silence without the chain, the window
  sleeps); playing about 9 %, the chain and meters as in the plugin plus
  the window drawing its moving meters 30 times a second.
* Render: about 6 to 7x realtime for an album to all four deliverables with
  a linear phase EQ on 8 threads (four masters per track: digital, CD at
  44.1 kHz, vinyl and tape), more for fewer deliverables. Analysis runs at
  about 700x realtime, FLAC encoding at about 400x.

## 0.13: the mastering suite

### Window and text

The app is the kit's editor in a top-level window with a `layout`
function (`lab::widgets_for`): on every new window size the kit picks the
largest scale step (0.75 to 3) at which the natural size (1200 x 780)
fits, falling back to the smallest at which the minimum (1080 x 700)
fits, and the app lays its pages out for the logical size left, so a tile
of any shape is filled and nothing is stretched. Margins (rounding) are
the theme's chassis colour. "Window: float at its own size" (gear menu,
`app_window = "float"` in `config.toml`) sets `_NET_WM_WINDOW_TYPE_DIALOG`,
which NIRUWM and most window managers float.

Text fields are the kit's `TextEdit` (`gui::textfield`), keys come from
the kit's XKB-style keymap with dead keys and the system's Compose table;
`lab::fields` adds the app's validation and Tab order. Invalid numbers are
not stored; identifiers (ISRC, UPC/EAN, ISWC, release date) are stored as
typed and shown red until they are right, so they can be finished later.

### The timeline

A track is one or more clips (`Project::tracks[i]`: the first clip's
fields are the track's `file`, `start`, `end`, `gain`, `repair`; more
clips in `clips`). The album is a sequence, never free placement: a track
starts its gap after the previous track ends (or overlaps it by its
crossfade); inside a track every clip starts `pre` seconds after the one
before (an overlap when negative). Moving a clip moves what follows
(ripple), and clips can never pile up three deep. Trimming a start keeps
the audio where it is. Reordering: drag a clip up or down out of the lane
and drop it.

* A track's outer fades (first clip in, last clip out) are applied after
  the master, as in 0.12, so the limiter never pumps against them. Joins
  between a track's clips (fades and overlaps) shape the mix going into
  the chain. Curves: linear, smooth (quarter sine, equal power), S (a
  raised cosine, the 0.12 shape and the default) and log (dB-linear over
  60 dB). Track crossfades stay equal power.
* Clip gain and repair (NIRUSAMPLE's de-click, hum filter and noise
  reduction, from its own source: `plugins/nirusample/src/repair.rs`) are
  applied when a track is composed (`timeline::compose_track`); the files
  are only read. Noise is learned from a range you give, else from the
  quietest half second of the clip.
* CD markers: index 1 sits at the first clip's start plus `marker`
  (seconds; below 0 into the gap or the previous track's tail, above 0
  later, which on track 1 puts a hidden track in its pregap). Index 0 is
  where the previous track ends. Indexes count from index 1. All snap to
  CD frames (1/75 s); the render rounds them to whole sectors. Digital
  files start at index 1 (the first one keeps a hidden track).
* Undo keeps whole project states (a project is a few kB), 200 steps.
* Playback: the player plays a program of the whole album (one segment
  per track, composed at the output's rate) on two engines (segment k on
  engine k % 2), so a crossfade runs two masters and mixes them after the
  chain as the render does; fades and crossfades follow the chain's delay.
  The worker composes the tracks near the playhead (and the selected one)
  and lets go of the others, so a long album is never all in memory.
* Measurements are kept by a track's content (its clips, gains, repair and
  inserts), not its position: reordering, undo and redo never measure
  again what was measured.

### Inserts

Each plugin instance runs in its own `nirumasterlab-host` process; the
app talks to it over a Unix socket and shares the audio through a memfd
with futex hand-over (about 5 us of the app's CPU per 256 frames, 40 to
50 us wall round trip). A late block plays dry; a dead helper is
reported and the slot plays dry until the inserts change. Album inserts
before the chain run twice (one per engine: a crossfade plays two
tracks), after the chain once on the sum; their editors are live. A
track's inserts are printed into the track when it is composed (their
editor's settings are taken every three seconds while it is open, and the
track is composed again). Renders spawn their own instances with the
saved states and compensate the latency (`niruhost::render_offline`). The
app measures its automatic level for playback without the album inserts;
renders include them.

Scanning runs each file in a helper with a timeout; the result is cached
in `~/.cache/nirux-audio/nirumasterlab-plugins.tsv` by path, size and
modification time; files that crash or hang are blocked until they change
or RESCAN ALL. Only effects are listed.

### Burning and plant documents

The TOC for cdrdao references the DDP's IMAGE.DAT with `FILE ... SWAP`
(little-endian samples), puts track 1 at 00:02:00 (a hidden track becomes
`START`), every pregap as `START`, indexes, ISRCs, the catalog number and
CD-Text (Latin-1 as octal escapes; a field used anywhere is written for
every track, as cdrdao requires). Burning uses cdrdao's own driver choice
(`generic-mmc:0x10` for CD-Text with cdrdao older than 1.2.5), `-n`,
`--buffers 64`, never `--eject` by default. SIMULATE runs the whole write
with the laser off. Verify reads with cdparanoia (it re-reads and checks
overlaps, so a mismatch is on the disc), finds the drive's read offset by
an exact match within 5000 samples, then compares every sample: "bit exact
with a read offset of +N samples", or the tracks and positions that
differ. The PDF writer is our own (PDF 1.4, the standard Helvetica and
Courier fonts with WinAnsi, so Latin-1 text prints; the (P) sign prints
as "(P)").

### Exports and tags

AAC is ffmpeg's AAC (the fast coder) in M4A with iTunes-style atoms that
NIRUMASTERLAB writes itself (ffmpeg's muxer drops the ISRC and other
custom keys); Opus is ffmpeg's libopus with the OpusTags rewritten to
carry the cover (ffmpeg cannot put a picture into Ogg). Both start from
the same master as WAV, FLAC and MP3 (converted by our own SRC, never by
ffmpeg), and are decoded again and checked. Tag keys follow Picard's
mapping (details in `crates/nirumasterlab-core/src/export.rs`); the (P)
line is `PRODUCEDNOTICE`, explicit is `ITUNESADVISORY=1` (and `rtng` in
M4A). iXML is not written (a location-recording format with no release
fields). The ADM-style check encodes AAC 256 at 44.1 kHz, decodes and
counts clips and inter-sample overs and the codec error: it approximates
Apple's afconvert and afclip, which are macOS only.

### Analysis

* Tonal balance: a Welch long-term spectrum in 1/3 octaves, normalised to
  the 500 Hz to 2 kHz band. A style's target is a modelled modern master
  slope plus the mean voicing of the style's presets (the test mix through
  each preset against Init), with a tolerance from their spread. The
  styles differ by only one or two dB (the driven limiter evens the tone);
  the targets show what the presets do, they are not measured records.
* Error scan: clicks (a linear prediction residual), dropouts, DC,
  silence, phase, inter-sample peaks and clipping, merged and capped per
  kind; tuned for no false alarms on dense metal and quiet ambient.
* Monitor: MONO is (L+R) x 0.71 (power kept), MID is (L+R)/2 (the M of
  M/S, 3 dB lower); every change is a 20 ms ramp. The SPL estimate uses
  the one-speaker pink noise calibration (-20 dBFS RMS reads 83 dB SPL by
  default) and assumes program weighs like pink noise (about 1 to 2 dB).

### Resource use in 0.13 (i7-1165G7, release, Xvfb, the silent output)

A generated album of 10 tracks (7 min 15 s) with Doom Weight (a busy
preset: warmth, tape, soft clip), measured per thread from `/proc` over
20 s, playing in 10 ms blocks:

| | before the tuning | now |
| --- | --- | --- |
| Idle (Album or Timeline page) | 0.8 % | 0.7 to 0.8 % |
| Playing, Timeline page | 21.4 % (window 7.4 %, audio 13.8 %) | 12.8 % (window 0.6 %, audio 12.0 %) |
| Playing, Master page | 16.1 % (window 2.1 %, audio 13.6 %) | 13.2 % (window 1.5 %, audio 11.2 %) |

* The window: the timeline keeps its lanes as a cached layer and the
  playhead is an overlay (the kit's `draw_display_overlay`): playing
  uploads two thin strips a frame instead of the whole page (a test
  keeps it under 1.5 % of the window per frame); the track panel follows
  the meters at 2 Hz, the transport at 10 Hz; following the playhead
  scrolls a page at a time.
* The audio: what is left is the mastering chain itself, the same as the
  plugin's. The 8x true-peak detection of the limiter and the 4x meter
  run in 256-bit registers when the CPU has AVX (the same operations in
  the same order: bit for bit the same output, tested; about a third
  faster). Nothing heavy runs per block apart from the chain: the
  waveforms, lanes and spectra are computed on the worker.
* About the percentages: at a load this light the CPU stays at a low
  clock (the "powersave" governor), so the same work reads about three
  to four times the percentage of a busy machine. The player alone with
  blocks paced like an audio device, and in a tight loop (the clock up):

| Preset | paced | tight loop |
| --- | --- | --- |
| Doom Weight | 12.3 % | 3.3 % |
| Abyssal Space | 8.9 % | 2.4 % |
| Init | 6.1 % | 1.6 % |

  (`cargo test --release -p nirumasterlab --lib player_cost -- --ignored
  --nocapture`, with `BENCH_SLEEP=1` for paced and `BENCH_PRESET=name`.)
* Measuring the masters after opening a project (one time, in the
  background): about 3 to 4 s of CPU per track of half a minute.
* Render to all four deliverables: 63 s for 435 s of audio (6.9x
  realtime) on 8 threads.

### Runtime packages

| | Debian 13 | Arch | Void |
| --- | --- | --- | --- |
| MP3 | lame | lame | lame |
| AAC, Opus, codec checks | ffmpeg | ffmpeg | ffmpeg |
| Burn | cdrdao (1.2.5) | cdrdao (1.2.6) | cdrdao (1.2.5) |
| Verify | cdparanoia | cdparanoia | cdparanoia |
| Playback | pipewire-jack (or ALSA) | pipewire-jack | pipewire (its JACK) |

`install.sh` offers lame, cdrdao and cdparanoia (best effort, never
failing the install); ffmpeg is left to you.

## 0.14: the easy path

The owner's brief: "easy to get a good master without a lot of settings,
but if you want, you can tweak lots of settings too." Everything below is
on top of 0.13; nothing was removed.

### The quick start and the tabs

* The Start page is four steps (songs, style and how loud, release on,
  MASTER ALBUM). MASTER ALBUM applies the style's preset with the
  suggestion's moves for that style (when the mixes are measured), the
  target word and the bundle, goes to the Master page and plays from the
  top. It does not render: listening comes first; RENDER ALL is on the
  summary bar.
* It opens when a new project starts (the first launch, New, a send list
  or mixes on the command line) unless "Open on the Album page" is on.
  The user's choices live in `$XDG_CONFIG_HOME/nirux-audio/nirumasterlab.conf`
  (`skip_quickstart`, `pro`, `bundle`, `style`), not in projects.
* Tabs: Start, Album, Timeline, Master and Deliver stay visible (the
  owner likes the Timeline; it is where an album is shaped). MORE swaps
  the row for Ready, Advanced, Tonal, Inserts, Disc, Report and Help
  (BACK returns); PRO shows every page in one row. The page indexes and
  Ctrl+1 to Ctrl+9 are as in 0.13. The app draws its own tab row (a
  display); the kit's row has zero width. (0.15 changed this, below.)
* The Master page's right panel has ASSIST (below) and PRESETS &
  SNAPSHOTS (0.13's panel). The Listen row lost its group title (16 px)
  and the track panel 16 px to make room; the smallest window is 26 px
  taller (the summary bar), so every page keeps its 0.13 height there.

### Styles and targets (`easy`)

Fourteen styles (21 since 0.15, below), each a preset category with a
starting preset and three targets. The default word lands within 1.5 LU of the preset's own
Loudness (tested), so a style never fights its preset:

| Style | Preset | Dynamic | Balanced | Loud | Default |
| --- | --- | --- | --- | --- | --- |
| Dark Ambient | Abyssal Space | -20 | -17 | -14 | Dynamic |
| Drone | Drone Monolith | -16 | -14 | -12 | Dynamic |
| Dungeon Synth | Dungeon Tape Hiss | -18 | -14 | -12 | Balanced |
| Funeral Doom | Funeral Procession | -18 | -15 | -12 | Balanced |
| Doom | Doom Weight | -14 | -11 | -9.5 | Balanced |
| Sludge and Stoner | Sludge Swamp | -13 | -11 | -9.5 | Loud |
| Death Metal | Death Metal Modern | -13 | -10.5 | -9 | Loud |
| Black Metal | Second Wave Frost | -14 | -11 | -9.5 | Balanced |
| Death Industrial | Rust Furnace | -14 | -11 | -9 | Balanced |
| Industrial | Steel Pulse EBM | -13 | -10.5 | -9 | Loud |
| Gothic and Darkwave | Gothic Rock Velvet | -14 | -11 | -9.5 | Balanced |
| Pagan and Neofolk | Pagan Hearth | -18 | -14 | -12 | Balanced |
| Vintage | 70s Tape Warmth | -16 | -14 | -11 | Balanced |
| Transparent | Transparent Master | -18 | -14 | -10 | Balanced |
| Rock | Rock Arena | -13 | -10.5 | -9 | Balanced |
| Pop and Modern | Modern Pop Sheen | -12 | -10 | -8.5 | Balanced |
| Electronic | Club Master | -12 | -10 | -8 | Balanced |
| Hip Hop | Hip Hop Boom | -12 | -9.5 | -8 | Balanced |
| Acoustic and Folk | Acoustic Natural | -18 | -15 | -12 | Balanced |
| Jazz and Classical | Concert Hall | -23 | -18 | -14 | Balanced |
| Spoken Word and Podcast | Podcast Voice | -19 | -16 | -14 | Balanced |

(Names as of 0.15; 0.14 wrote them in sentence case and called two of
them Industrial and EBM and Vintage tape, which still open.)

A loudness within 0.75 LU of a word shows that word lit; the exact LUFS
is a field beside them (and the Loudness knob).

### The suggestion (`suggest`)

Each mix is described by its long-term spectrum against the modern
master curve (`tonal::base_db`, both normalised to 500 Hz to 2 kHz): the
low end (40 to 125 Hz), the top (4 to 12.5 kHz) and mud (200 to 400 Hz
against its neighbours); plus its loudness range, correlation, side level
below 150 Hz and PLR. The album's features are the tracks' by length.
Each style has a hand-voiced prior of what its mixes look like (from the
presets' intent in this file, not measured records); the closest style
wins (squared distance in units of 2.5 dB, 3 LU and 0.2 correlation),
and an album genre that names a style ("Funeral Doom") overrides it. The
moves go 60 % of the way past a dead band of 1 dB and stay within 35 % of
Weight or Air: Weight and Air by the low end and the top, Width by the
correlation, Mono below 120 Hz for a wide low end, Clarity for mud, less
Glue for a mix already limited (PLR under 9 dB), a little more for one
much more dynamic than its style. Each move has its sentence.

### Matching a reference (`refmatch`)

The curve is the reference's normalised spectrum minus the album
master's (the tracks' measured masters by length), plus the match
already in use (so matching again never stacks), smoothed over five 1/3
octave bands, taken from 31.5 Hz to 16 kHz, centred on the mids and
limited to +-4 dB. A low shelf at 60 Hz, bells from 125 Hz to 8 kHz an
octave apart (Q 1) and a high shelf at 12 kHz are fitted to it (40
Jacobi steps on the dB responses). The sections live in the tone EQ
(`blocks::MATCH_BANDS`): they glide like the other tone settings, are in
the linear phase FIR of renders, and do not run at all while the match
is flat (the plugin never has one, so it costs it nothing). The loudness
moves from the target before the match toward the reference's by the
amount (`[match] base_lufs`). "My previous album" is a folder of masters
(its `Digital` folder when it has one) or a project: its rendered digital
masters, else its mixes through its own chain. The reference keeps
playing level matched to the master.

### Ready to release (`readiness`)

Before a render, a preflight from the measured masters and the project:
digital (a true peak with no room, MP3 and AAC that would clip a loud
master with a ceiling above -1.5 dBTP, too loud for the style, a low end
far from mono), CD (track count, total and minimum lengths, ISRC syntax,
peaks), vinyl (side lengths with the track to move and where, bright or
sibilant tracks in the last 40 % of a side, sibilance), tape (side
lengths, a longer tape). After a render of the same project and sound (a
hash of the project file's text with the master's values), the render's
reports decide and the preflight adds what they do not say. Fixes are
pure changes of the project and the values (`readiness::apply`), so each
is one undo step; a step that changed the sound puts the master's values
back when undone (`App::edit_sound`, the "Sound: " steps of the history).

The mix input check: clipped samples in runs, already limited (louder
than -13 LUFS with a PLR under 9 dB), no headroom (a sample peak above
-0.3 dBFS), DC above 0.002, under 24 bits, a sample rate other than the
album's; with how to render from REAPER.

### Listening

* Before and after at equal loudness (see Previews above).
* Listening simulations (`monitor::ListenSim`), after the master and
  before the monitor matrix, never rendered or metered, crossfaded over
  30 ms, about as loud as the speakers: PHONE (mono, nothing below about
  400 Hz, a presence peak, no top), LAPTOP (more low end, a boxy mid, a
  hard top), CAR (cabin gain in the lows, a low-mid dip, a masked top),
  EARBUDS (a bass lift, a bright 3 kHz, a dark top), BT SPEAKER (mono, a
  port bump at 130 Hz over a steep cut). Approximations, labelled so in
  the monitor strip; never saved (the app starts on the speakers).

### Drops and REAPER

* Files and folders dropped on the window from a file manager (XDND 5 in
  the kit) are added as mixes on any page (folders give their audio files
  in natural order); a dropped `.nmlab` opens.
* `nirumasterlab --send LIST` reads the send list of reaper-suite's
  action NIRUX - Send to MASTERLAB (`sendlist`: `project`, `album`,
  `artist`, `rate`, `track` and `note` lines), creates the project (the
  masters folder `~/Music/Masters`, the last bundle) or updates it (a
  known title gets the new mix in its first clip and keeps its settings,
  new titles are added), saves it and opens it on the quick start.
  Release nirux-audio 0.14.0 before reaper-suite 1.5.0, whose action
  checks for it.

### The playhead

`playhead::Interp` draws the line from the last play position seen and
the time since (at most 0.2 s ahead), moving by the frame time plus 15 %
of the error each frame, never backward while playing, snapping on a seek
(over 0.3 s) or a stop. The app asks the kit for frames at the display's
refresh rate (`Plugin::frame_rate`, RandR, capped) only while it plays on
the Timeline page; the overlay moves in quarter pixels, drawn
anti-aliased. Following glides a page (0.35 s, smoothstep) when the line
passes 85 % of the width, to a third of it. Continuous scrolling would
redraw and upload the whole lane area every frame.

### Resource use in 0.14 (i7-1165G7, release, Xvfb, the silent output)

The same generated album of 10 tracks with Doom Weight as in 0.13,
measured per thread from `/proc` over 20 s each, 0.13.0 and 0.14.0
built from this repository and run alternately twice (the figures are
the means; at this light load the CPU stays at a low clock, see 0.13):

| | 0.13.0 | 0.14.0 |
| --- | --- | --- |
| Idle (Album page) | 0.8 % | 0.8 % |
| Playing, Master page | 14.5 % (window 1.5 %) | 13.8 % (window 1.4 %) |
| Playing, Timeline, the whole album in view | 12.8 % (window 0.9 %) | 12.9 % (window 1.2 %) |
| Playing, Timeline zoomed in (the line moves about 100 px/s) | 13.5 % (window 1.0 %, the line steps) | 16.5 % (window 4.2 %, the line glides at 60 frames/s) |

* The audio thread is unchanged (the match sections do not run while
  flat; the before/after level match is two more smoothed gains).
* The window asks for frames only as fast as the playhead needs to move
  a quarter pixel each (`timeline_view::wanted_fps`): with the whole
  album in view that is under the kit's own 30 frames a second, so a
  smooth line costs nothing extra; zoomed in it is the display's rate,
  about 3 % of a core more for the window. Each frame still uploads only
  the two thin strips: the upload budget test (1.5 % of the window per
  frame) passes unchanged, its budget was not raised.
* The summary bar, the tabs and the quick start draw only when the app
  changes (their looks follow the app's change counter).

## 0.15: hear it, find your way, go deeper

0.15 was built in four parts that meet in one app: clarity (pages, words,
help, undo), hearing it immediately (auditions, level matching, the loop,
variants), hearing it as the listener will (codecs, streaming, references)
and the detail layer (stage switches, bands, analysis). Every factory
preset and old project renders bit for bit as in 0.14.2
(`core/bitident.rs`, `src/detail_tests.rs` and the golden tests; never
blessed again).

### How the parts fit

* **One key map** (`lab/keymap.rs`): every shortcut with the pages it
  works on. The codec keys (C, Shift+C, X, Shift+X) work on the Deliver
  page only, so C compares the starred candidates everywhere else; L
  plays the selected range on the Timeline and loops elsewhere (Shift+L
  loops there). A test checks that no two actions share a key on a page
  and that the Help page lists every key.
* **Listening is never measured:** before/after, the preview, the
  platform (`params::LISTENING`), codec listening (`player::Control`), a
  band solo (the display slot `ui::scope::SOLO`), the loop, the held delta
  and original, references and variants kept are outside `sound_key`,
  `master_key` and `easy_ops::key_of`. Listening through the styles (P)
  changes the sound every few seconds; the measuring thread waits until
  it stops instead of measuring the album for every style. Every other
  parameter, the detail layer's included, is a sound change (tested).
* **Undo:** the detail parameters are ordinary sound parameters for
  `sound_undo` (a gesture is a step); auditions and variant recalls go
  through `App::edit_sound`, whose `Applying` guard keeps the poll from
  recording them twice.
* **Pages:** Bands and Output are Advanced's sub-pages (its own row;
  `detail::tab_page` keeps the Advanced tab lit), so `tabs::ORDER` and
  Ctrl+1 to Ctrl+9 are unchanged. The LISTEN side shares the sound panel
  with Assist and Presets; the codec panel is on Deliver, the reference
  list on Tonal, LOUDNESS on Report.
* **The loop:** codec listening and the references start from the
  listening loop while LOOP is on (`codec_view::listen_loop`), unless a
  timeline range is selected.
* **Names:** the core's band solo is `solo` (`BandSolo`), the codec
  round trip is `codec_audition`; `audition` (core) and `lab/listen` are
  the auditions.
* **Between songs:** a style heard at once takes the Between songs choice
  made on Start for that style, else the style's default, like MASTER
  ALBUM; a choice on Start is heard at once when songs are in.

### Clarity

#### Pages and keys

* The tab row is Start, Album, Timeline, Master, Ready and Deliver, in the
  order of the work; Ready (every check and its fix) is a main tab
  between Master and Deliver. MORE opens a menu of Advanced, Tonal,
  Inserts, Disc, Report and Help that drops down over the summary bar
  under the row; the tabs stay where they are, the button names the
  menu's page that is shown, Escape or a click elsewhere closes it. PRO
  still shows every page in one row, in the same order.
* Ctrl+1 to Ctrl+9 follow the order on screen (`tabs::ORDER`): Start,
  Album, Timeline, Master, Ready, Deliver, Advanced, Tonal, Inserts; the
  tab's hover line names its key. The page indexes inside are as before
  (pictures, tests).
* Help (F1 or ?) has three parts: how to master an album in five steps,
  WORDS EXPLAINED (a glossary of LUFS, LU, true peak, dBTP, PLR, LRA,
  crest factor, dither, noise shaping, mid and side, ISRC, UPC/EAN, DDP,
  CD-Text, PQ sheet, pregap, codec, normalisation, push, the streaming
  check and between songs) and the keys grouped by task. F1 or ? over a
  control opens the glossary at its word: a knob or switch through the
  kit's `Shared::hover_param`, a control of the app's own pages through
  its hover line (the longest matching word picks the entry).

#### Words

* One name per style everywhere: the style's name is its preset category
  (the preset menu, the Tonal page, Start, Assist, these notes), except
  Transparent, whose presets are under Start. A test checks it.
* The states are OK, CHECK and FIX (and NOTE for information) on the
  Ready page, the summary bar, the live checks and the batch summary. The
  rendered reports keep PASS, WARN and FAIL (files for plants and
  engineers).
* Drive is shown as Push (the knob) with its help line; PLR is "peak to
  loudness (PLR)"; ADM-STYLE CHECK is STREAMING CHECK with Apple Digital
  Masters in its help; PLANT DOCS is CD PLANT PAPERS. Every one of them
  has a glossary entry. Parameter keys and names in hosts are unchanged.

#### Undo for the sound

* Every change of the sound is an undo step: knob and switch gestures on
  Master and Advanced, preset arrows, the kit's A/B slots (`sound_undo`).
  The worker polls the kit's edit queue: while a gesture is open nothing
  is recorded; after it, what differs from the last known values is one
  step labelled "Sound: Weight +40 -> +55" (one control), "Sound: preset
  Epic Doom Hall" or "Sound: Air, Glue". Wheel notches on the same knob
  within 1.5 s join the step before. Listening settings (before/after,
  preview, platform) are not steps; Between songs is.
* The app's own sound actions (styles, fixes, undo, opening) hold a guard
  so they are not recorded twice. Snapshot recall is a step of its own.

#### Between songs

* "Between songs: Even / Keep the album's dynamics" sits on the Start page
  (a choice for MASTER ALBUM) and in the Assist panel (one undo step). It
  is the master's Level match (Track or Album), the same switch as on
  Advanced, now labelled Between songs. Each style has a default: Dark
  Ambient, Drone, Funeral Doom and Jazz and Classical keep the album's
  dynamics; the others are even. Applying a style sets its default.

#### General styles

* Seven general styles join the heavy and dark ones, listed under their
  own caption: Rock, Pop and Modern, Electronic, Hip Hop, Acoustic and
  Folk, Jazz and Classical, Spoken Word and Podcast, three presets each
  (golden outputs added, the old ones untouched). Their tonal targets come
  from their presets like every style's.
* The suggestion adds `GENERAL_MARGIN` (0.75) to a general style's
  distance, so it wins only when a mix fits it clearly better than every
  heavy and dark style. A test walks a grid around every dark style's
  typical mix and finds the same winner as without the general styles.
  Genre words reach them too ("Indie Rock", "Techno", "Podcast"); the
  longest word still wins ("Gothic Rock" stays Gothic and Darkwave).

#### Batch

* `nirumasterlab --batch DIR --style NAME --target Dynamic|Balanced|Loud
  --bundle NAME [--out DIR]` masters every audio file in DIR on its own
  without a window: the style's preset with the moves the mix suggests,
  each file even on the target, the bundle's deliverables through the
  same render as `--render`. Each file gets OUT/<title>/ with the render's
  reports and Summary.txt; OUT/Batch summary.txt lists every file. Exit
  code 0 when all were made without a FIX, 1 when one failed or has a FIX,
  2 for a wrong command line. `--batch --help` lists the styles and
  bundles. `--fix-spots` fixes each mix's problem spots first, only
  where they are. A watch folder that masters new files by itself is not
  there yet. 0.60 adds `--album` (one album; see "Album batch" below).

#### Track chain

* The Master page's track panel and the Album page draw the track's chain
  numbers with one component (`views::track_fields`), the same fields and
  number format. The empty right part of Advanced is left for the detail
  work of this release.
### Hearing it as the listener will

#### Listening through a codec (`codec_audition`, `lab/codec_view`)

On the Deliver page, LISTEN AS A CODEC: OFF, MP3 320, MP3 128, AAC 256,
OPUS 160 (keys: C the next codec, Shift+C off, X the codec or the master,
Shift+X the codec's difference).

* The region: the timeline selection when there is one, else the
  listening loop while LOOP is on (at most 30 s;
  `codec_view::listen_loop` is the one place that decides, the
  references start from it too), else 25 s around the playhead (from 5 s
  before it), inside the track under the playhead.
* On a thread of its own (the GUI, the audio thread and the worker never
  wait): the region of the master is rendered offline with 4 s of
  pre-roll (dropped, so the compressors and the limiter have settled),
  with the same automatic levels the player uses (`Level::Fixed` from the
  measured auto input and drive; the level lock or Manual as set), 10 ms
  edge fades, then encoded and decoded with the exports' encoder
  (`codec::roundtrip_with`: lame or ffmpeg's libmp3lame for MP3, ffmpeg's
  AAC or libfdk_aac, ffmpeg's libopus at 48 kHz for Opus, converted with
  our SRC), the encoder delay trimmed and checked by cross-correlation.
* The player (`player::CodecClip`, `Control::codec_hear`) plays the clip
  in place of the master in its region, at the timeline frame the master
  is heard (segment start plus the chain's and the inserts' latency plus
  the region's start), so it is sample aligned: the test plays the
  offline master of the region as the "codec" and finds it within -30 dB
  of the live master, and one sample off is clearly worse. The switch is
  a 20 ms crossfade; outside the region the master plays. The region
  loops while the codec (or its difference) is heard: the playhead jumps
  back without resetting the chain.
* The difference (codec minus master, both from the same offline render)
  is what the codec changes; the panel shows how far below the master it
  is (RMS) and the true peak after decoding against the master's.
* Without an encoder for the codec the band an encoder keeps is imitated
  (the old band-limit preview, run offline on the region), labelled "an
  approximation" with what to install. `NIRUMASTERLAB_CODEC_TOOLS=none`
  pretends nothing is installed (also `codec_view::NO_TOOLS` in tests).
* The Preview switch's "Codec" in the app turns into MP3 320 through the
  real encoder when there is one (the plugin keeps the band limit).
* Listening only: the clip and what is heard are never saved and are not
  part of what the masters are measured with.

#### Streaming normalisation (`deliver::STREAMING`)

The streaming preview's gain comes from the master's measured integrated
loudness and true peak (the offline measurement of the track, or of the
album), not from the live meter that started at full level and drifted
while it played (the plugin, with no offline measurement, still uses the
live meter). The Master page shows the platform with arrows (click, the
wheel), TRACK or ALBUM, and what the platform does ("down 4.2 dB").
Report, LOUDNESS says it in a sentence per platform for the track and
for the album played as an album ("Spotify turns this down by 4.2 dB.
The extra loudness gains nothing there.").

The Platform parameter's choices were appended (projects and presets
store the name, so old ones load as before): Spotify Loud, Amazon Music,
Deezer, SoundCloud.

| Platform | Level | Quiet tracks | Album mode | Source |
| --- | --- | --- | --- | --- |
| Spotify (Normal) | -14 LUFS | up, until 1 dB of headroom is left (modelled as -1 dBTP) | yes, when an album is played | official [1] |
| Spotify Loud | -11 LUFS | up regardless of the peaks, a limiter at -1 dB (5 ms, 100 ms) | yes | official [1] |
| Apple Music (Sound Check) | -16 LUFS | up as far as the peaks allow | yes (Apple says it can set the volume per album) | level secondary [3][4], Apple publishes no number [2] |
| YouTube | -14 LUFS | never up | no | secondary [4][5][6] |
| Tidal | -14 LUFS | never up | yes, album normalisation by default, also in playlists | secondary [4][7][8] |
| Amazon Music | -14 LUFS | never up | no | secondary [4]; other sources say -13 or -9 to -13: uncertain |
| Deezer | -15 LUFS | never up | no | secondary (a Deezer moderator, 2019) [9][4] |
| SoundCloud | no normalisation modelled | | | uncertain: SoundCloud's help says it normalises, others say it does not; no level is published [10] |

Platforms marked uncertain show "(approx.)" in the readout. The preview
has no limiter: Spotify Loud's gain is heard only as far as the peaks
allow (-1 dBTP), while the readout gives the platform's full step. The
album's loudness is the time-weighted power mean of the tracks'
integrated loudness (`deliver::album_loudness`), its peak the highest
track peak; Spotify does not publish how it computes the album gain, and
Tidal sets it from the loudest track, so the album figures are
approximations.

Sources (checked 2026-12-05):
1. Spotify for Artists, Loudness normalization:
   https://support.spotify.com/us/artists/article/loudness-normalization/
2. Apple Digital Masters, Loudness Normalization:
   https://www.apple.com/apple-music/apple-digital-masters/docs/apple-digital-masters.pdf
3. MeterPlugs, Apple switch to LUFS (2022):
   https://www.meterplugs.com/blog/2022/03/23/apple-switch-to-lufs.html
4. iZotope, How to master for streaming platforms (2025):
   https://www.izotope.com/en/learn/mastering-for-streaming-platforms.html
5. MeterPlugs, YouTube changes loudness reference to -14 LUFS (2019):
   https://www.meterplugs.com/blog/2019/09/18/youtube-changes-loudness-reference-to-14-lufs.html
6. Production Advice, YouTube "stats for nerds" (2017):
   https://productionadvice.co.uk/stats-for-nerds/
7. MeterPlugs, Tidal adds loudness normalization (2016):
   https://meterplugs.com/blog/2016/10/07/tidal-adds-loudness-normalization.html
8. AllStudios, TIDAL's solution to loudness normalisation (2017):
   https://www.allstudios.co.uk/?p=3471
9. Deezer Community, how the normalise volume option works (2019):
   https://en.deezercommunity.com/features-feedback-44/how-does-the-normalise-volume-option-work-57025
10. SoundCloud Help, Will SoundCloud play my track at the level it's
    mastered: https://help.soundcloud.com/hc/en-us/articles/360053660014

#### References (`lab/refs`, `refdiff`)

The Tonal page's right column has STYLE TARGET and REFERENCES. The list:
ADD, REMOVE, UP, DOWN (undo steps), PLAY (R), a click picks one. The list
and the one chosen are kept in the project: `[[reference]]` entries as
before, with `selected = true` on the chosen one when it is not the
first, so a project without a choice is written exactly as in 0.14 and a
0.14 project opens with the first chosen. Shift+R plays the next
reference, Alt+R the one before. A reference starts at the master's place
in its song (the same fraction of the track, from the loop's start when
there is a loop) whenever it is switched to, and plays level matched to
the master under the playhead. Decoded references are kept (the last
six), so switching is quick.

The master against the chosen reference (under the graph): tone (mean
difference of the normalised long-term spectra in the lows 30 to 250 Hz,
mids 250 Hz to 4 kHz and highs 4 to 16.5 kHz), width (stereo correlation,
lower is wider) and punch (PLR and crest factor), with the loudness. In
ALBUM view the master is the album's average spectrum and its loudest
track.

#### Loudness over time (`loudhist`, Report, LOUDNESS)

Report, LOUDNESS: the track list (click one); the short-term loudness
each second against the integrated loudness, the target (dashed) and
the chosen platform's level, with the loudness range shaded; a histogram
of the gated short-term loudness (-70 LUFS and 20 LU below the
integrated, as LRA; the 10th to 95th percentile lit) and one of the peak
to short-term loudness ratio (the true peak of the same 3 s over the
short-term loudness: how much punch is left at each moment), with its
median and the PLR; the platforms for the track and for the album.

Every deliverable report is also written as `Report.pdf` (our PDF
writer): the settings, the measurements, each track's short-term
loudness lane with its integrated loudness and range, the checks, the
notes and the files with their MD5 sums. OPEN PDF beside OPEN HTML.

#### The listening package (`package`, `lab/listen_package`)

Deliver, PACKAGE FLAC or PACKAGE OPUS (after a render with digital WAV or
FLAC masters): the folder `Listening package` (or `Listening package
(Opus)`) beside the deliverables, with the tracks (FLAC copied, or
encoded from the WAV masters with our encoder at their bit depth; Opus
160 with ffmpeg as the Opus export does), `checksums.md5`, the digital
report (text, HTML, PDF) and `index.html`: a player that works offline
(previous, next, a click on a track, space; it plays on through the
album), the tracks with length and loudness, the loudness table, the PQ
list (index 1 start, pregap, length), ISRC, CD-Text and UPC, and the
files with their MD5. The page refers to nothing outside the folder (no
scheme, no absolute address, no web fonts); the test checks every
address in it is a file in the package.
### Hear it immediately

#### Measuring

* What a master is measured with is its values (`app::sound_key`)
  without the listening settings (`params::LISTENING`: Preview, Platform,
  Compare), its track chain and content, the album level and the match
  (`app::master_key`); the render key (`easy_ops::key_of`) also leaves
  them out, with the listening loops and the snapshots. Pressing B or
  choosing a preview measures nothing and keeps the last render's
  reports. The listening settings are written neutral to project files
  and set neutral when a file opens (old files with them still open);
  presets and snapshots never carried them (`ParamInfo::keep`).
* The measuring thread (`app::measurer`, nice 10, started and joined by
  the worker): new mixes first (the playing or selected one first), then
  every master measured with other settings once the settings rest for
  700 ms. The worker only composes and plays, so the next tracks load
  while a master is measured. `App::measuring` counts the masters
  measured with the settings now; the summary bar shows MEASURING n/N
  in amber until all are.
* Until a master is measured again its drive moves by the target's
  change (`Info::measured_target`), so a new target is heard at once.

#### Level matching

* Before/after, the original (hold O) and the delta (hold D) match with
  a constant gain from the integrated loudness of the mix and the master
  (`audition::compare_gains`: the louder one down, nothing up), which the
  program carries per track (`Seg::mix_lufs`, `master_lufs`, the master's
  moved with the target as above, plus the streaming preview's gain); the
  plugin, and a track not measured yet, follow the 3 s short-term meters
  as before. The delta is the master minus the dry ring (the mix delayed
  by the latency) at the master's loudness: silence at neutral settings
  (tested), a plain gain change leaves under -34 dB.
* Auditions (`listen`): every candidate heard (a style, a target, a
  preset chip, a variant, a log entry) is logged by its values. The
  auditioner thread (nice 10) measures each on the loop: the loop's audio
  (the composed track at the output's rate) with up to 3 s before it,
  rendered offline with the levels the player uses for it (the measured
  ones, the drive moved by the target's change), integrated over the
  loop; others heard before or measured ahead (variants, every style of a
  cycle) with the same estimate. The player's match gain (monitor only,
  after the master, not over before/after or a held key) brings the one
  playing to the quietest of the set on this loop
  (`audition::compensation`, never up). A new loop or track measures
  again (cached per place).

#### The loop

`Control::looping`, `loop_a`, `loop_b` (timeline frames). Past the end
the player jumps back without resetting the chain: a 10 ms fade out, the
chain's delay muted, a 10 ms fade in. The default is the loudest 15 s
(`audition::loudest_window` on the mix's short-term lane, whole seconds;
a short track loops whole); a range dragged on the transport's bar is
kept per track (`loop = [a, b]` in `[[track]]`, seconds from the track's
start). With the loop on, the bar shows the selected track. The
auditioner pulls the playhead back into the loop after a seek outside.

#### Keys and the kit

The kit's window now reports keys let go (`EditorSpec::key_up`, the
unshifted keysym, auto-repeat filtered: a release counts when no press of
the same key follows within 30 ms), for the held D and O. Keys: `[` `]`
styles, 1 2 3 targets (Start: the whole style at that target, mix
fitted; elsewhere only the loudness), Alt+1..4 variants, L loop (Shift+L
on the Timeline, where L plays the range), P listen through all styles,
F star, C compare the starred, D and O held.

#### Blind

BLIND gives every logged candidate a letter in a shuffled order (and new
ones the next letters; a cycle visits the styles shuffled), shows
"Candidate B" in the log, the strip and the LCD (the preset mark is
renamed until REVEAL), and hides what changed. REVEAL lists the letters.
### The detail layer

Everything below is neutral by default: a project or preset from before
plays exactly as it did, bit for bit. `bitident.rs` (the chain for every
factory preset, the profiles, a track tone with a match, everything on,
offline renders with the level solver and linear phase, the previews and
the dither) and `detail_tests.rs` in the plugin (the real-time engine) hold
FNV hashes of the output recorded with 0.14.2's code; they are append only.

#### Stage switches

`eq_on`, `dyn_on`, `mb_on`, `glue_on`, `colour_on`, `tape_on`, `width_on`,
`clip_on`, `limiter_on` (on by default) and `ms_on` (the M/S EQ, off by
default). Off takes a stage out exactly as its amount at zero would (the
same crossfades, the same delay; tested equal for colour, tape and clip):
EQ off is a flat tone EQ (with the track tone and the reference match),
colour off removes the warmth stage with its bloom, soft top and tilt, tape
off the tape stage with its soft top, width off the width and side air (the
vinyl profile's mono lows stay: a cutting rule). The limiter off passes the
audio through the same delay and holds only full scale (a hard clamp at
0 dBFS for ears and speakers); the switch's help, the meters, the notes and
the live checks warn in red, and a render fails its true peak check. The
switches are sound: saved, in presets, snapshots and undo.

#### Band solo

`solo` (core; `BandSolo` in the engine) and the display slot
`ui::scope::SOLO` (never a parameter, so
never saved, rendered or part of a measurement key). One band at a time;
clicking it again plays everything. The multiband's bands are soloed inside
the multiband (the band as compressed, through its crossovers, 15 ms
crossfades); every other band is heard through a filter after the meters:
a 12 dB/oct low-pass under a low shelf, a band-pass around a bell or a
dynamic band (the detector's Q), a high-pass over a high shelf and the
de-esser, M/S bands in their channel only (the mid in the centre, the side
as a side signal). A change fades the old choice out and the new one in.

#### Multiband per band

`mb_{low,mid,high}_{thr,ratio,attack,release,gain}`. Threshold, ratio,
attack and release have "Auto" at their minimum: the amount's values as
before (threshold 4.5 - 2.5 a dB over the band's own 3 s level, ratio
1 + 3 a, the band's own times). A threshold or ratio set by hand holds the
band even with the amount at zero, with room for 24 dB. Gain is the band's
level after it (glides, 20 ms). With every band on Auto and no gain the
multiband runs exactly as in 0.14 (and does not run at all at amount 0).

#### M/S EQ

Mid and side each: a low shelf (30-400 Hz), a bell (150 Hz-8 kHz, Q 0.9)
and a high shelf (2-20 kHz), plus a 24 dB/oct side low cut. After the tone
EQ and before the dynamic EQ; minimum phase in the plugin and in renders.
Off it does not touch the audio. `deess_mode` puts the de-esser on the mid
or the side: it listens and cuts in that channel only (Stereo is the 0.14
code path).

#### EQ curve

The Bands page draws the album chain's static EQ from the same design the
audio uses (`tone_response_db`, `ms_response_db` at 48 kHz): one line, or
the mid and the side apart with the M/S EQ on. The dynamic EQ's cuts are
drawn live as shaded dips from the meters' reduction (mud and harshness as
bells, the de-esser as a shelf). Listen chips solo the EQ's and the dynamic
EQ's bands.

#### Live analysis

`livetap` hands the engine's output (what plays, before a band solo) to
the editor through `livetap::SLOTS` display slots: an 8192 frame ring of
atomic floats, the write position and a frame counter. The audio thread
only stores (two relaxed stores per frame, no allocation, lock or wait;
tested with a counting allocator) and only for a second after the editor
asked: an analysis that is not on screen costs one atomic load per block.
The editor, at the meters' pace (10 frames a second while playing, none
while stopped), takes the newest 4096 frames: a Hann windowed FFT of the
mid gives a 1/12 octave spectrum (falling 20 dB a second) and a slow 1/3
octave balance, normalised like the Tonal page (500 Hz to 2 kHz at 0 dB)
so the style's target (computed once on its own thread) lies under it; a
spectrogram (40 rows, 150 columns, 60 dB); a vectorscope (mid up, side
across) with the correlation; the short-term loudness and the PSR (the
peak of the last 3 s over the short-term loudness) over the last minute.
The app shows it on Master (LIVE ANALYSIS swaps the meters) and in the room
right of Advanced; the plugin on its Analysis page.

#### Limiter character and look-ahead

`lim_character` (Transparent, Punchy, Smooth, Dense) and `lim_lookahead`
(0.2 to 1.5 ms). The limiter's delay and hold never change (the latency
stays 356 samples at 48 kHz): a shorter look-ahead or a punchier character
shortens the gain's ramp into a peak, which then starts later and is
steeper; the character also scales the release (Punchy 0.7, Smooth 1.8,
Dense 0.45). Transparent at 1.5 ms is the 0.14 limiter. Every character and
look-ahead holds the ceiling (tested).

#### Dither

`dither_shape`: the curve Shaped dither uses (F-weighted 9 taps, the
default and the 0.14 one; Light, Wannamaker's 3-tap F-weighted; E-weighted,
the 5-tap Lipshitz filter; First order, a plain high-pass), at 16 and 24
bit, in renders and in the CD preview. The Output page's notes say "dither
only once": every file is dithered once from the 32-bit master at its own
word length; plugin inserts after the master that dither too, and 16-bit
files with dither Off, are pointed out. The plugin never dithers its
output (only its CD preview).

#### Punch

`punch` (0 to 100 %, off at 0) and `punch_speed`: after the glue, a fast
and a slow peak envelope; where the fast one rises over the slow one (an
attack) the gain goes up by up to 6 dB, back as the slow one catches up.
Upward only, gated below about -50 dBFS.

#### Restore

A per clip repair (`Repair::restore`, 0 to 100, in the Timeline's repair
fields; saved only when used). Offline, before declick: runs of three or
more samples at the mix's highest level are redrawn as a cubic Hermite
curve through the samples around them (at most 6 dB above the flat top),
then the attacks are lifted up to about 4 dB over the short-term level with
a zero-phase smoothed gain. The mixes check (Ready page) offers it as a fix
for a clipped or already limited mix; the fix is one undo step.

#### Problem spots and places (0.60)

Checks say where. Every check that can point at a time keeps its places
(`checks::Span`: start, end, the worst value, plain words, the track it
lies in): true peak overs and clipping, DC, vinyl lows not mono and out
of phase moments, the top end and sibilance (also near the inner groove),
tape headroom and top compression, codec overs (from the decoded audio).
`analysis::Lanes` keeps 100 ms lanes (true peak, clipped samples, RMS,
correlation, low correlation, sibilance, the top's share, DC); a check
asks for the ranges over or under its limit, near ones merged (1 s), the
worst five kept. Side and program checks name the track and its own time
(", track 2 at 0:12.2"). Report.txt, Report.html and Report.pdf list them
under each check ("at 1:01.2 to 1:04.8: correlation down to -0.96 (out
of phase)"); on the Ready page they are chips under the check, and a
click loops the place. Checks whose problem a place fix can treat get
FIX ONLY THERE (out of phase: the side down there; lows not mono: mono
below 200 Hz there; sibilance: de-essed there; a clipped mix: Restore
there), one undo step.

PROBLEM SPOTS (`spots`): each mix is measured over time against its own
norm (the median of the song, 2 s windows with the edges refined on 1 s):
lows piling up (60 to 250 Hz over the rest of the mix, more than 3 dB for
at least 1 s: the double kick case), a harsh top (2 to 6 kHz, the same),
sibilance (5 to 9 kHz bursts of 20 ms over the 97th percentile, two or
more within a second), out of phase moments (correlation under -0.2; the
lows only, the whole stereo, or one channel upside down), level jumps
(more than 10 dB over the 2 s before), quiet passages (4 s or more 18 dB
under the loud parts, not at the ends) and clipping (runs of three flat
samples). They are sorted by importance (clipping, phase, then how much
and how long) and shown on the Ready page under Problem spots: big rows
with the time, what it is and how much, the suggested fix, PLAY (loops
the place with a little air; B compares before and after at equal
loudness), FIX and UNDO, FIX ALL and UNDO ALL. Each is one undo step. The
spots are found on the mix without its spot fixes (the row stays, marked
FIXED with the value still found there), and drawn as amber marks on the
Timeline's scan lane (click: loop it).

A spot fix (`spots::SpotFix`, saved per track as `spot_fixes = ["lows
72.25 91.65 4", ...]`) works only in its range, with 300 ms raised
cosine ramps, after the track's inserts, in playback and render alike;
outside it the mix is bit exact. The band fixes are dynamic: a zero-phase
band (lows 35 to 320 Hz, harsh 1.6 to 7.5 kHz, de-ess 4 to 14 kHz) is
turned down by the measured excess over the song's norm, step by step,
up to the fix's amount, so a passage is tamed only as far as it stands
out (the song does not get thinner). Mono below 200 Hz (zero-phase low
pass of the side), narrow (the side down), gain, Restore, and flip (one
channel's polarity, edges found within 10 ms) are the others. A level
jump is a decision and gets no fix. The tests plant each problem in a
generated mix at a known time, find it there, check that the fix reduces
it and the rest stays within 0.5 dB, and that the fixes do not click.

`--render PROJECT --fix-spots` and `--batch ... --fix-spots` add every
suggested spot fix first (the project file is not changed); the reports
list the spots of each mix with the fixes made either way.

#### Pages

The plugin has Master, Advanced, Bands, Output, Analysis and Checks. The
app shows Bands and Output as sub-pages of Advanced (a row at the top of
each; `detail::tab_page` keeps the Advanced tab lit).

## 0.60: songs inside a mix, albums in one go, NIRUDAW round trips

### Song starts (track markers)

* A track can hold more than one song: `Track::markers` (each with
  `at`, seconds after the track's start, and the song's title, artist,
  composer and ISRC; the audio before the first marker is the track's
  own song). Saved as `[[track.marker]]` tables after the track. The
  album numbers count songs (`Project::song_number`), so the CD flags
  and clip names on the Timeline show album numbers.
* The track is mastered as one piece (one chain run, one level: no
  limiter or compressor restart, no level jump). `Project::by_song`
  makes the per-song view the writers use, and `render::Songs` splits
  each program's marks at the markers after mastering: digital files
  cut on the marker's sample (the songs of a track join back into the
  unsplit master bit for bit, so gapless players play it as one piece),
  CD tracks on the nearest CD frame (index 1, no pregap), CD index marks
  of the track moved to the song they fall in. Measured on generated
  songs (a count-in over a ringing chord, the owner's case): the step at
  the join is no larger than the steps around it in 32-bit float and in
  dithered 24-bit FLAC, so no edge fades are made (a fade would break
  the gapless join; a player that is not gapless plays a short silence,
  as with any album). A song cut from a track is not checked against the
  loudness target on its own (its track is).
* Vinyl and tape sides hold whole tracks: the songs of a track never
  land on two sides (automatic sides split by track, explicit sides are
  per track). The timing sheet lists every song with its start.
* Timeline: SONG START (Shift+M) puts a marker at the playhead; a
  triangle in the marker lane and a line with "number title" on the
  waveform show it. Click the triangle or the label to select it (the
  sidebar then shows the song: TITLE, ARTIST, ISRC, STARTS AT, BEFORE
  THE ATTACK, QUIETEST POINT, HEAR JOIN, DELETE), drag to move (sample
  exact, the grid when one is on), Delete removes it. Trimming the
  track's first clip start keeps the markers on the audio.
* BEFORE THE ATTACK (`timeline::snap_to_attack`): attacks are where the
  first-differenced mono signal (the highs) rises 9 dB or more over the
  100 ms before (4 ms frames every 2 ms); the earliest one rising 20 dB
  or more (a hit out of a quieter moment, as a count-in after a ringing
  chord) wins, else the strongest; the marker goes 10 ms before its
  first sample. Within a second of the marker. QUIETEST POINT
  (`snap_to_quiet`): the middle of the quietest 10 ms within 0.25 s.
* HEAR JOIN (J; on the Album page J hears the join after the selected
  track): the last 5 s of the selected song and the first 5 s of the
  next, through the master, then it stops (`timeline::join_range`; a
  track change includes the gap).

### Album batch

`--batch DIR ... --album [TITLE]` makes one project of the folder's
files (name order, or `--order FILE`) and renders it once: the style's
preset with the moves the whole record suggests (its first 20 minutes),
one target, Between songs from `--between even|album` or the style.
`--markers FILE` (lines `file, time, title`, time 0 naming the first
song, or TOML `[[marker]]` tables) and `--titles FILE` (a title a line
in album order; the markers file's titles win) name the songs. Sides:
automatic by length (whole files) or `--sides files`. `--artist`,
`--year` and `--genre` set the tags (also per-file batches). `--bundle`
takes several (`bandcamp,lp12,c60`). The project is saved next to the
deliverables (`<album>.nmlab`) to open and adjust; Batch summary.txt
lists every song with its file and start.

### Names and tags

Tags keep every character (WAV LIST/INFO and axml in UTF-8, bext folded
to ASCII as before; FLAC and Opus Vorbis comments; ID3v2.3 in UTF-16
where Latin-1 is not enough; MP4). File and folder names are plain ASCII
by default (`Deliver::ascii_names`, `ascii_names = false` in the project
keeps them as typed): letters with accents lose them ("The Hill of
Čachtice" is written "01 The Hill of Cachtice.flac"), characters with no
plain form are left out (`wav::ascii_only`).

### NIRUDAW round trip

"IN NIRUDAW" (Timeline, the clip panel) runs `nirudaw new TITLE --audio
MIX --dir <project folder>/NIRUDAW/<title>` the first time (a NIRUDAW
project at the mix's rate with the mix on a track called MIX; the
folder is kept in `Track::nirudaw`), then `nirudaw open DIR` (the
running engine opens it, or one starts with it, and the DAW's window).
The app watches every such project's `export` folder: a mix exported
there is offered as "New mix for track N" (USE NEW MIX in the clip
panel, USE IT on the Album page), which replaces the mix and keeps every
setting, marker and edit. `NIRUDAW_BIN` names another `nirudaw`.

## 0.60: five steps, versions and the client package

### The five steps (Start)

The Start page is now the whole job in five steps, each a plain
question with big controls. The step buttons along the top show where
you are, a tick on each step that is done and, in amber, what is left
("left: the title, where it goes"). BACK and NEXT sit at the bottom; a
step's button goes straight to it once there are mixes. It all works
without the AI assistant, and every other page stays one click away
(FULL APP, or the tabs).

1. FILES: drop the mixes (or their folder) anywhere on the window, or
   ADD FILES / ADD FOLDER. Each shows as a song with its file, length
   and a lamp for what came in (a peak near 0 dBFS, a clip, a short
   file). The x on a row removes it.
2. WHAT IS IT: AUTO, SINGLE, EP or ALBUM (AUTO counts the songs and
   lengths as the stores do: up to 3 songs under 30 minutes and none of
   10 minutes or more is a single, up to 6 under 30 minutes an EP, else
   an album; the choice is kept as `kind` in `[album]`), the artist,
   title, year and genre, and WHERE DOES IT GO with six tick boxes:
   Bandcamp, Streaming, CD, 12-inch vinyl, 7-inch vinyl and Cassette.
   Each tick is one of the deliverable bundles (Bandcamp and streaming,
   Spotify / Apple, CD (DDP), 12-inch LP, 7-inch single, C60 cassette);
   several ticks add up (12-inch and 7-inch are one vinyl master, so
   ticking one unticks the other). Rates, ceilings and the rest stay on
   the Deliver page.
3. TRACKS AND JOINS: the songs in a table with their titles (click a
   row, then type), the file and the part of it they come from, where
   each starts on the release, its length, and the join before it: GAP
   (2 s), NO GAP or CROSSFADE (3 s); UP and DN move a song. The selected
   song has number fields for the gap, crossfade and fade out, and
   + MARKER: A SONG STARTS HERE for one file that holds several songs.
4. SOUND: the style and target the mixes suggest play as soon as the
   step opens (the style marked *); the styles by group, HOW LOUD
   (Dynamic, Balanced, Loud with their LUFS), between songs and the
   style's other takes. WHAT BOTHERS YOU? has ten tick boxes in plain
   words: too boomy, muddy, thin, harsh, dull, sharp S sounds, too
   quiet, squashed, too wide, too narrow. Each moves the macros a little
   from the sound before the first tick (boomy: Weight -20 and Clarity
   +10; muddy: Clarity +25; thin: Weight +25; harsh: Clarity +15 and Air
   -15; dull: Air +25; sharp S: De-ess +30; quiet: +2 LU; squashed: -2
   LU and Glue -15; wide: Width -15 and mono below 120 Hz; narrow: Width
   +15), heard at once and logged in the listening log, so A: WITHOUT
   THE FIXES and B: WITH THE FIXES are compared at the same loudness.
   Opposites untick each other; every tick is one undo step. MASTER
   PAGE, DETAIL and TONAL BALANCE open the knobs.
5. DELIVER: what will be made in plain lines and where, the release
   checks (OK, CHECK, FIX with a FIX button where one helps), RENDER
   (the folder opens when it is done; NIRUMASTERLAB_NO_OPEN=1 keeps it
   shut), the versions and the client.

Which step is shown is not saved; which steps were looked at is (`seen`
in `[flow]`), with the destinations ticked and the complaints. A project
opens on the first step that is not done.

The keyboard on Start: Tab or Down to the next control, Shift+Tab or Up
to the one before (a ring shows it), Enter presses it or types in a
field (with no control chosen Enter is NEXT), Alt+Right and Alt+Left or
Page Down and Page Up change steps, Escape lets go of the control.

### Versions

Every render keeps the settings as a version (v1, v2...), with the time,
the album loudness, the folder it went to and a note (WHAT CHANGED IN
V2, typed on DELIVER; KEEP AS A VERSION NOW keeps one without
rendering). The same settings twice make no new version. A version is
the whole project as TOML, kept in the project file as `[[version]]`
(without the other versions, the feedback, the snapshots and the
references). GO BACK puts every setting back as it was (one undo step;
the versions, notes and feedback stay). HEAR plays a version's sound
(master and track chains) on the songs now, level matched; COMPARE A/B
swaps between the two picked (the newest two by default). Versions,
notes and the steps do not make a render stale.

### The client package

PACKAGE MP3 320 or PACKAGE MP3 V0 (after a render with digital masters)
makes `<Artist>-<Title>-v<N>-client/` beside the masters and a `.zip` of
it: an MP3 per song (`01_The_Hill_of_Cachtice.mp3`, plain ASCII names,
ID3 tags), Summary.txt and Summary.pdf (the songs with their starts,
lengths, loudness, true peak and PLR, what each streaming platform does
with the loudness, what to listen for, the version notes) and
Feedback.txt, a sheet with a heading per song. The zip is stored (MP3
does not shrink), with CRCs checked by `unzip -t`.

### The client's feedback

READ THE CLIENT'S FEEDBACK... reads the filled-in sheet (or any text):
a line with a time (`1:42 too loud`) or a range (`0:24-0:31 bells too
quiet`, also with "to" or a dash) becomes a note at that time in the
song whose heading it is under (`[2]`, `Track 2`, `Song 2` or its
title); a line without a time is about the whole song; `#` lines are
skipped. The notes show on DELIVER (PLAY from the time, DONE) and as
amber flags on the Timeline, are kept in the project as `[[note]]` (the
same notes AI ASSIST adds) and come in one undo step. The headings
count songs: a song a track marker starts inside a file has its own
heading, number and MP3 in the package, and + MARKER on TRACKS AND JOINS
puts a song start at the playhead (as SONG START on the Timeline). A time past a song's end is kept and says so.

## AI ASSIST and the MCP server

Optional AI help, built on NIRUDAW's ASSIST (the `niruai` crate: the
model list, the clients, the agent programs, the cost ledger and, new
here, the send gate and a small MCP server core, all shared). It is OFF
until it is turned on, and the app works the same without it.

### Turning it on

Ctrl+Alt+A (or MORE > AI ASSIST) opens the page; while it is off the page
shows its settings: ON/OFF, the level (MANUAL sends nothing and offers
nothing, STEP is one task and one card at a time, FULL adds APPLY ALL),
SEND NAMES (off: requests carry track numbers, not titles, artist or
file names), the monthly cost cap for API models, and the model list.
The list is `~/.config/nirux-audio/nirumasterlab/assist/models.toml` when
there is one, else NIRUDAW's (`~/.config/nirudaw/assist/models.toml`),
else the shipped one; keys are NIRUDAW's key files (one per file, chmod
600). Claude Code and OpenCode count as models and use your own login;
in the app they answer text only (no tools), so what WHAT WILL BE SENT
shows is all they get. FOR MASTER picks the model for briefs, feedback
and replies, FOR HELP the one for explanations; TEST THIS MODEL sends a
fixed one-word test. The settings are in `assist.conf` beside the list.

### What is sent

Every request is shown first (WHAT WILL BE SENT: the model, the size, the
cost or "your subscription", a one-line summary and the exact text,
wheel to scroll); SEND (Ctrl+Enter) or CANCEL (Escape). A request
carries numbers and your text, never audio: the album and its tracks
(lengths, where each starts in its file, gaps, fades, which tracks share
a file), each track's mix and master analysis (loudness, true peak, PLR,
tonal balance), rows over time (`ai::measure`: level and the low, mud,
harsh and top bands every 2 s, doubled until at most 150 rows), the
spots that stand out (a band 3 dB over its median, a level 6 dB off),
the Ready checks, the master's style, macros and deliverables, and the
notes. Names only with SEND NAMES. The gate (`niruai::gate`) refuses
before anything is made when AI ASSIST is off or the cap is reached;
NIRUDAW now sends through the same gate.

### The four tasks

* CLIENT BRIEF: paste the client's e-mail (PASTE or Ctrl+V; Swedish or
  English) and PROPOSE THE JOB. The answer is a short
  summary and ACTION CARDS: the order, titles and artist exactly as
  written (Č, å, ö kept), album fields, the format list
  (`set_deliverables`), song starts (track markers) for files that hold
  several songs,
  and special requests as notes (with a word when it is better done in
  the mix: a NIRUDAW round trip). A song start's time is moved to the audio
  (`ai::refine`): to the nearest onset (the strongest rise within 1.5 s)
  or the nearest quiet 50 ms, unless the time was given to the
  millisecond ("1:42.477") or the card says it is exact; the card says
  where it moved and why.
* FEEDBACK: say what you hear ("the lows get boomy in the second song",
  chips for common words) and FIND AND FIX. The answer names the places
  (from the rows and spots) and proposes small moves as cards.
* EXPLAIN: a check, a report, a number or a word in plain language, in
  the language you wrote in.
* REPLY: a draft reply to the client (the pasted e-mail gives the
  language and the asks); COPY puts it on the clipboard, EDIT IN EDITOR
  opens it as a text file next to the project and the page follows the
  saved file.

### Action cards and the command layer

Cards are lists of commands (`nirumasterlab_core::command`):
`set_album`, `set_track`, `move_track`, `add_marker` (alias
`split_track`), `set_style`, `set_target`, `set_param` (alias
`set_macro`), `set_deliverables` and `add_note`, each with JSON in and
out, a check against the project, a plain description and `apply`.
Unknown ops or fields drop the card (the answer says what was left out).
Each card is checked in order against the project as the cards before
it leave it; one that needs an earlier card says "apply the cards above
it first", one that cannot fit says why. APPLY is one undo step named
"AI 3: title" (Ctrl+Z takes it back and the card shows PROPOSED again;
UNDO on the card works while it is the newest change). SKIP leaves it.
A card that changes the sound has A/B: B is the card heard, A the sound
before, both in the listening log, so they play level matched; APPLY
while B plays keeps it as the one step. Nothing changes without APPLY.

A file holding two songs gets a song start (a track marker,
`add_marker`; `split_track` is read as the same): the file stays one
track, mastered as one piece and cut on the sample when the files are
written, so the album plays on bit exact. The command numbers count
songs as the album does (song 2 of a file holding two is track 2): a
song's title, artist, composer and ISRC are its own, its gap, fades and
place are its file's (a file moves whole). An `at` counts from the
song's start; times from the e-mail are refined on the file's audio.

Notes are one list (`Project::notes`, saved as `[[note]]`): the
client's feedback read on Start, a brief's special requests from AI
ASSIST and the ones typed, each with its song number (0: the release),
a time or a range, where it came from and whether it is done. They show
as amber flags on the Timeline and on DELIVER, and go to the model.

The spots in the data are the problem spot finder's (`spots::find`, as
on the Ready page, with the words and the fix for each); the simpler
spots from the rows stay where they say something the finder does not.
The data also lists the versions kept with their notes, so a reply can
name the version sent. Commands for the five steps, versions and the
client package are not in the command layer yet.

### `nirumasterlab mcp`

An MCP server on stdin and stdout (protocol 2025-06-18) for agent
programs, for a whole job without the window:

```sh
claude mcp add nirumasterlab -- nirumasterlab mcp
claude mcp add nirumasterlab -- nirumasterlab mcp --project ~/Jobs/EP/EP.nmlab
```

OpenCode (`~/.config/opencode/opencode.json`):

```json
{ "mcp": { "nirumasterlab": { "type": "local",
  "command": ["nirumasterlab", "mcp"], "enabled": true } } }
```

Tools: `create_project`, `open_project`, `save_project`, `add_files`,
`read_project`, `analyze` (the same data as a request, with names),
`checks`, `options` (styles, targets, settings, formats), `change` (a
list of commands, one undo step, all or nothing), `refine_time` (a time
moved to the nearest onset or quiet), `undo`, `render` and
`read_report`. It is safe by default: it never deletes a file; it writes
only the open project's own file (`save_project`, and `render`, which
saves first) and the deliverables folder (`render`); `create_project`
refuses an existing file and makes only `.nmlab` files; `add_files`
only reads. The server does
not depend on the AI ASSIST setting: it runs only when an agent program
you set up starts it.

## Known limits

* The suggestion's style priors are hand voiced from the presets' intent,
  not learned from measured records: a starting point, which the album's
  genre overrides.
* XDND was tested with the kit's own drag source on Xvfb (the protocol a
  file manager speaks), not with Thunar, Nautilus or Dolphin here.
* The REAPER action (reaper-suite 1.5.0) was tested against a mock of
  REAPER's API; a render in a running REAPER is still to be tried.
* The refresh rate comes from RandR 1.0 (one rate for the screen); with
  monitors at different rates the window uses the screen's, and
  `NIRUAUDIO_FPS` sets it by hand.

* Plugin hosting was tested with the NIRUX AUDIO plugins (CLAP and VST3,
  bit exact against loading them in process); VST3 plugins with a
  separate controller and CLAP timer and fd support are written but were
  not run against a third-party plugin here. Plugin GUIs that need their
  own GTK or Qt main loop are not served.
* CD burning and verify ran only against fake cdrdao and cdparanoia here
  (the drive on hand reads but cannot write CDs); try SIMULATE first.
  The CD-Text on a burned disc is not read back, only the audio.
* Playback's automatic level is measured without album inserts (renders
  include them); a pre-chain insert that changes the level shows in the
  meters until the render.
* xdotool cannot type capital Å, Ä or Ö on a bare X server (it binds them
  to a spare key without a capital), so the GUI smoke test types them in
  lower case; real keyboards type them.

* AI ASSIST was tested with canned answers (no model, no network); the
  quality of real answers depends on the model. A split that is two
  tracks from one file renders each track's master on its own, so a
  limiter's state is not carried over the split.

* The DDP writer follows public descriptions; verify images with a DDP
  player or the plant.
* The plugin's linear phase setting applies to app renders; the plugin
  itself always runs the minimum phase EQ (no extra latency).
* The plugin's codec preview is a band limit; the real codec check is in
  the app and the renders, and the app listens through the real codecs.
* Codec listening renders its region without album inserts (as the
  measurements do); the master side of the A/B is the live master with
  them.
* The streaming platforms' figures change; only Spotify's are published
  in full (see the table in 0.15).
* JACK playback was tested without a running server here (the code path
  that finds no server, and ALSA and the silent output); try it on a
  PipeWire machine.
* The lame command lines follow its documentation but lame was not
  installed on the build host; the CI installs it.
* The file browser's auto preview does not play in the app.
* A FLAC has no LPC subframes (a few percent larger than `flac -8`).
* + MARKER on TRACKS AND JOINS points to the Timeline until the track
  markers land; the client package and the feedback count one song per
  track until then.
* The summary PDF has Latin-1 text: other letters are written as their
  plain ASCII form (Č as C).
