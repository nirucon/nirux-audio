# NIRUMASTERLAB notes

NIRUMASTERLAB is the step after NIRUMASTER: from finished mixes to a
release in every format. It is three things sharing one Rust core:

* `crates/nirumasterlab-core`: the chain, analysis, offline render, sample
  rate conversion, dither, deliverable rules and checks, DDP write and read,
  CD-Text, CUE, FLAC, WAV/BWF, MP3, the project file and the presets.
* The plugin NIRUMASTERLAB (CLAP and VST3) for the master bus.
* The app `nirumasterlab` (in this crate: `src/lab`, the binary is
  `src/bin/nirumasterlab`): albums, playback, deliverables, the DDP reader
  and reports.

## The chain

```text
in -> input gain (Auto input + Input + track trim)
   -> DC block (5 Hz) -> tone EQ (minimum phase; a linear phase FIR of the
      same curve in app renders)
   -> dynamic EQ: mud (150-600 Hz), harshness (1.5-8 kHz), de-ess (4-12 kHz)
   -> multiband (LR4 split, each band held steady against its own 3 s level)
   -> glue (stereo linked, side-chain high-pass at 90 Hz, program release)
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
renders measure the real MP3 and AAC). Compare: Matched (the master at the
mix's loudness) and Bypass (the mix, in time) crossfade, so A/B is fair and
clean.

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

## Known limits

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
