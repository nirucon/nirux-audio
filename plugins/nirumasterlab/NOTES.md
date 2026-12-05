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
Apple Music -16, YouTube -14, Tidal -14 LUFS, approximations; quiet masters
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

## Presets (49)

Plain TOML in the kit's format, shared by the app and the plugin; your own
presets (SAVE in either) live in `~/.local/share/nirux-audio/presets/nirumasterlab/`.
The voicing intent:

* **Dark ambient:** dynamics kept, low loudness (-18 to -20 LUFS), wide,
  slow limiter release. Abyssal Space, Cold Cavern Drift, Ritual Ash Tape.
* **Death industrial:** dense and heavy, console or tube drive, soft clipped
  peaks, harshness held down so it stays a wall, not a hiss. Rust Furnace,
  Power Electronics Wall, Concrete Bunker.
* **Industrial and EBM:** punch through slow glue attacks, mono bass,
  bright synths. Steel Pulse EBM, Factory Floor, Cold Machine.
* **Death metal:** loud but articulate, harsh guitar resonances tamed,
  steady lows, mono below 140 Hz. Death Metal Modern, Old School Death,
  Brutal Low Tuned.
* **Black metal:** tremolo guitars clear without harshness (Clarity, the
  de-esser on the fizz), lean or thin on purpose. Raw Black Metal,
  Atmospheric Black Metal, Second Wave Frost.
* **Doom:** weight without mud (Weight with the mud band watched),
  transformer lows, slow glue. Doom Weight, Epic Doom Hall, Traditional
  Doom Valve.
* **Funeral doom:** enormous and slow, long releases, wide, dynamics kept.
  Funeral Procession, Mourning Cathedral, Grave Earth Tape.
* **Sludge and stoner:** thick console drive, clipped peaks, fuzz with room.
  Sludge Swamp, Stoner Fuzz Desert, Smoke Filled Reel.
* **Dungeon synth:** cassette with wow and hiss, or clean and roomy.
  Dungeon Tape Hiss, Castle Keep, Winter Crypt.
* **Pagan and neofolk:** natural, open, voices smooth. Pagan Hearth,
  Neofolk Acoustic, Forest Ritual.
* **Gothic and darkwave:** club loudness and air, or velvet warmth. Darkwave
  Club, Gothic Rock Velvet, Cold Wave Night.
* **Drone:** still and huge, barely limited. Drone Monolith, Feedback
  Altar, Endless Hum.
* **Vintage:** 70s Tape Warmth (a studio reel at 15 ips), 80s Cassette Demo
  (ferric, hiss, wow), 90s CD Era (louder, brighter, clipped a little),
  Rehearsal Tape Black Metal (a boombox cassette into the red), Warm Reel to
  Reel (a hot reel at 30 ips), Transformer Warmth (just iron).
* **Delivery:** Vinyl Doom, Vinyl Dark Ambient, Cassette Duplication
  Master, Streaming Dynamic, CD Loud Master.
* **Start:** Init and Transparent Master.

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
  display); the kit's row has zero width.
* The Master page's right panel has ASSIST (below) and PRESETS &
  SNAPSHOTS (0.13's panel). The Listen row lost its group title (16 px)
  and the track panel 16 px to make room; the smallest window is 26 px
  taller (the summary bar), so every page keeps its 0.13 height there.

### Styles and targets (`easy`)

Fourteen styles, each a preset category with a starting preset and three
targets. The default word lands within 1.5 LU of the preset's own
Loudness (tested), so a style never fights its preset:

| Style | Preset | Dynamic | Balanced | Loud | Default |
| --- | --- | --- | --- | --- | --- |
| Dark ambient | Abyssal Space | -20 | -17 | -14 | Dynamic |
| Drone | Drone Monolith | -16 | -14 | -12 | Dynamic |
| Dungeon synth | Dungeon Tape Hiss | -18 | -14 | -12 | Balanced |
| Funeral doom | Funeral Procession | -18 | -15 | -12 | Balanced |
| Doom | Doom Weight | -14 | -11 | -9.5 | Balanced |
| Sludge and stoner | Sludge Swamp | -13 | -11 | -9.5 | Loud |
| Death metal | Death Metal Modern | -13 | -10.5 | -9 | Loud |
| Black metal | Second Wave Frost | -14 | -11 | -9.5 | Balanced |
| Death industrial | Rust Furnace | -14 | -11 | -9 | Balanced |
| Industrial and EBM | Steel Pulse EBM | -13 | -10.5 | -9 | Loud |
| Gothic and darkwave | Gothic Rock Velvet | -14 | -11 | -9.5 | Balanced |
| Pagan and neofolk | Pagan Hearth | -18 | -14 | -12 | Balanced |
| Vintage tape | 70s Tape Warmth | -16 | -14 | -11 | Balanced |
| Transparent | Transparent Master | -18 | -14 | -10 | Balanced |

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

## 0.15: the detail layer

Everything below is neutral by default: a project or preset from before
plays exactly as it did, bit for bit. `bitident.rs` (the chain for every
factory preset, the profiles, a track tone with a match, everything on,
offline renders with the level solver and linear phase, the previews and
the dither) and `detail_tests.rs` in the plugin (the real-time engine) hold
FNV hashes of the output recorded with 0.14.2's code; they are append only.

### Stage switches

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

### Band solo

`listen` and the display slot `ui::scope::SOLO` (never a parameter, so
never saved, rendered or part of a measurement key). One band at a time;
clicking it again plays everything. The multiband's bands are soloed inside
the multiband (the band as compressed, through its crossovers, 15 ms
crossfades); every other band is heard through a filter after the meters:
a 12 dB/oct low-pass under a low shelf, a band-pass around a bell or a
dynamic band (the detector's Q), a high-pass over a high shelf and the
de-esser, M/S bands in their channel only (the mid in the centre, the side
as a side signal). A change fades the old choice out and the new one in.

### Multiband per band

`mb_{low,mid,high}_{thr,ratio,attack,release,gain}`. Threshold, ratio,
attack and release have "Auto" at their minimum: the amount's values as
before (threshold 4.5 - 2.5 a dB over the band's own 3 s level, ratio
1 + 3 a, the band's own times). A threshold or ratio set by hand holds the
band even with the amount at zero, with room for 24 dB. Gain is the band's
level after it (glides, 20 ms). With every band on Auto and no gain the
multiband runs exactly as in 0.14 (and does not run at all at amount 0).

### M/S EQ

Mid and side each: a low shelf (30-400 Hz), a bell (150 Hz-8 kHz, Q 0.9)
and a high shelf (2-20 kHz), plus a 24 dB/oct side low cut. After the tone
EQ and before the dynamic EQ; minimum phase in the plugin and in renders.
Off it does not touch the audio. `deess_mode` puts the de-esser on the mid
or the side: it listens and cuts in that channel only (Stereo is the 0.14
code path).

### EQ curve

The Bands page draws the album chain's static EQ from the same design the
audio uses (`tone_response_db`, `ms_response_db` at 48 kHz): one line, or
the mid and the side apart with the M/S EQ on. The dynamic EQ's cuts are
drawn live as shaded dips from the meters' reduction (mud and harshness as
bells, the de-esser as a shelf). Listen chips solo the EQ's and the dynamic
EQ's bands.

### Live analysis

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

### Limiter character and look-ahead

`lim_character` (Transparent, Punchy, Smooth, Dense) and `lim_lookahead`
(0.2 to 1.5 ms). The limiter's delay and hold never change (the latency
stays 356 samples at 48 kHz): a shorter look-ahead or a punchier character
shortens the gain's ramp into a peak, which then starts later and is
steeper; the character also scales the release (Punchy 0.7, Smooth 1.8,
Dense 0.45). Transparent at 1.5 ms is the 0.14 limiter. Every character and
look-ahead holds the ceiling (tested).

### Dither

`dither_shape`: the curve Shaped dither uses (F-weighted 9 taps, the
default and the 0.14 one; Light, Wannamaker's 3-tap F-weighted; E-weighted,
the 5-tap Lipshitz filter; First order, a plain high-pass), at 16 and 24
bit, in renders and in the CD preview. The Output page's notes say "dither
only once": every file is dithered once from the 32-bit master at its own
word length; plugin inserts after the master that dither too, and 16-bit
files with dither Off, are pointed out. The plugin never dithers its
output (only its CD preview).

### Punch

`punch` (0 to 100 %, off at 0) and `punch_speed`: after the glue, a fast
and a slow peak envelope; where the fast one rises over the slow one (an
attack) the gain goes up by up to 6 dB, back as the slow one catches up.
Upward only, gated below about -50 dBFS.

### Restore

A per clip repair (`Repair::restore`, 0 to 100, in the Timeline's repair
fields; saved only when used). Offline, before declick: runs of three or
more samples at the mix's highest level are redrawn as a cubic Hermite
curve through the samples around them (at most 6 dB above the flat top),
then the attacks are lifted up to about 4 dB over the short-term level with
a zero-phase smoothed gain. The mixes check (Ready page) offers it as a fix
for a clipped or already limited mix; the fix is one undo step.

### Pages

The plugin has Master, Advanced, Bands, Output, Analysis and Checks. The
app shows Bands and Output as sub-pages of Advanced (a row at the top of
each; `detail::tab_page` keeps the Advanced tab lit).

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

* The DDP writer follows public descriptions; verify images with a DDP
  player or the plant.
* The plugin's linear phase setting applies to app renders; the plugin
  itself always runs the minimum phase EQ (no extra latency).
* The plugin's codec preview is a band limit; the real codec check is in
  the app and the renders.
* JACK playback was tested without a running server here (the code path
  that finds no server, and ALSA and the silent output); try it on a
  PipeWire machine.
* The lame command lines follow its documentation but lame was not
  installed on the build host; the CI installs it.
* The file browser's auto preview does not play in the app.
* A FLAC has no LPC subframes (a few percent larger than `flac -8`).
