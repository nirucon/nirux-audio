# NIRUREF: notes

NIRUREF ("REFERENCE TRACKS") sits last on the master bus. It holds up to
four reference tracks (finished songs you want your mix to stand next
to), plays the chosen one in place of the mix at the same loudness, and
measures both side by side: tonal balance, loudness, dynamics and stereo
width, with short plain-English guidance on what differs. CLAP and VST3
(it loads files, so there is no LV2 build). It replaces paid reference
tools such as ADPTR Metric AB, Mastering The Mix REFERENCE and the
reference parts of Ozone and Tonal Balance Control.

## Signal flow

```
mix in ─┬──────────────────────────── x mix gain ─┐
        │                                         ├─ equal-power crossfade ─ mono check ─ out
        └─ analyser (mix)                         │
reference file ─ player ─┬─ x match gain ─────────┘
                         └─ analyser (reference as played)
whole file at load ─ analyser (reference file)
```

- **The mix path has no latency and is untouched.** While you listen to
  the mix (crossfade at rest, Mono off, Match not Target) `process` does
  not write the buffers at all, so the mix passes bit for bit (tested on
  every preset and block size, with and without a reference loaded).
  The analysers only read.
- **Renders get the mix only.** When the host renders offline
  (`Transport::offline` or the kit's offline flag) the plugin passes the
  mix untouched whatever Listen, Match or Mono say, so a reference can
  never end up in a bounce. A real-time ("online") render is not offline:
  leave Listen on Mix for those.
- **Listen** Mix or Reference: an equal-power crossfade over Crossfade (5
  to 500 ms) on a smoothstep-eased position, so neither end has a corner.
  A click on the guidance display switches too (instant A/B). With no
  reference loaded Listen has no effect. While the reference is heard the
  plugin tells the host it is busy, so it is not put to sleep on a silent
  mix.
- **Mono** sums both to mono (ramped over 10 ms).

## The reference player

- The file fields use the kit's file browser (library
  `~/.local/share/nirux-audio/references`, previews of the first 30
  seconds). The four paths are saved with the project. Formats: WAV,
  FLAC, Ogg Vorbis, MP3 and AIFF natively (pure Rust decoders), anything
  else through ffmpeg when it is installed (m4a, opus and others).
- Only the active slot is held in memory (a 5 minute song at 48 kHz is
  115 MB in 32-bit float); choosing another slot loads it, and the old one
  plays until the new one is ready, then they crossfade over 30 ms.
- A loader thread decodes, resamples to the host rate (the Kaiser
  windowed-sinc resampler of NIRUSPACE and NIRUNAM, `offline`), measures
  the whole file and hands it over through a `Slot` (a `Mutex` the audio
  thread only `try_lock`s; it never frees audio: a replaced reference goes
  back to the loader to be dropped there). Files longer than 20 minutes
  are cut. A broken file shows "COULD NOT LOAD" and the decoder's message
  in the LCD.
- **Follow Song**: the reference plays at the host's song position (from
  `Transport::beats` and the tempo) plus Start. Bar 1 of the project plays
  the reference from Start. A seek or a loop in the host jumps with it (a
  5 ms fade in). Tempo changes in the project are not followed (the
  conversion uses the current tempo). Past the end of the file it is
  silent unless Loop is set.
- **Follow Free**: the reference starts at Start every time the transport
  starts and loops the rest of the file (or the Loop length).
- **Loop**: plays Loop of the reference from Start over and over; the
  loop points fade 5 ms so they do not click.

## Loudness matching

- **Off**: the reference plays as it is (plus Ref trim).
- **Short**: the reference follows the mix moment by moment: the gain is
  the mix's short-term loudness minus the reference's short-term loudness
  as played, smoothed over 1.5 s. Good for comparing a chorus with a
  chorus.
- **Integrated** (default): the gain is the mix's integrated loudness
  (since the transport started; short-term until 3 s of sound have been
  measured) minus the whole reference file's integrated loudness,
  smoothed over 0.4 s.
- **Target**: both play at Target LUFS (-30 to -6): the reference by its
  file loudness, the mix by its measured loudness. This changes the level
  you hear from the mix (not in renders), for hearing a mix as a
  streaming service would play it.
- Gains are limited to ±30 dB, hold their value while there is nothing
  to measure, and ramp across each block. Ref trim adds to the reference.

## Measurements

One analyser type measures the mix, the reference as it plays and the
whole file when it loads, so all three are comparable.

- **Loudness** after ITU-R BS.1770-4 / EBU R 128: K-weighting (the
  standard's two stages, designed for any rate from the analog prototypes
  as libebur128 does, in f64), 100 ms sub-blocks, momentary (400 ms),
  short-term (3 s) and integrated with the absolute gate (-70 LUFS) and
  the relative gate (-10 LU) from a histogram of 400 ms block loudness
  every 100 ms (0.05 LU bins, so the integrated value costs nothing per
  sample and is exact to the bin's mean). Tested: a stereo 997 Hz sine
  at -23 dBFS reads -23.0 LUFS at 44.1 to 192 kHz (EBU Tech 3341), a
  -36/-23/-36 dBFS sequence integrates to -23.0, silence does not count.
  The mix's measurement starts again when the transport starts and when
  the meters are clicked.
- **True peak**: 4x oversampling (2x at 88.2 and 96 kHz, none above, as
  BS.1770-4 annex 2 allows) through a 48-tap Blackman windowed sinc,
  12 taps per phase. A sine at a quarter of the rate with its samples at
  -3 dB reads 0 dBTP (within 0.6 dB).
- **PLR** (peak to loudness ratio): highest true peak minus integrated
  loudness. **Crest**: sample peak over RMS in 3 s windows, averaged.
- **Correlation** (-1 to +1) and **Width**: the side signal's share of
  mid plus side energy, 0 % mono, 50 % two unrelated channels, 100 % out
  of phase. **Low width**: the same below 150 Hz (both through a 150 Hz
  low-pass), where heavy music wants mono.
- **Spectrum**: the mid signal through a Hann window, an FFT of about
  170 ms (8192 points at 44.1 and 48 kHz, up to 32768 at 192 kHz) every
  half frame, summed into 60 bands of 1/6 octave from 20 Hz with each
  bin weighted by its overlap with the band, so the lowest bands are right
  even when they are narrower than a bin. Frames start once the buffer is
  full and frames under -70 dBFS do not count.
- **Averaging** for the spectrum, width, correlation and crest: Fast (1 s
  exponential), Slow (4 s) or Song (the plain mean since the measurement
  started). The reference file is always measured with Song.
- **Resolution** smooths the drawn spectrum over 1/6, 1/3 or 1 octave
  (the analysis keeps 1/6).
- **Compare with**: the whole reference file, or the part of it that is
  playing (as played, measured like the mix). The meters' REF column
  shows momentary and short-term as played and the rest from the chosen
  source.

## Guidance

Built on the editor thread from the published values (`guide.rs`).
Spectra are compared by balance: each is taken relative to its own mean
level from 100 Hz to 8 kHz, so a quieter mix does not read as "less of
everything". Six regions are compared (sub lows below 50 Hz, low end 50 to
120 Hz, low mids, mids, presence 2 to 6 kHz, air above 8 kHz), plus
loudness, PLR (or crest), width and low width, true peak above -1 dBTP and
correlation under 0.1. Only differences past the Guidance threshold are
said (Strict 1.5 dB and 6 width points, Normal 2.5 and 10, Relaxed 4 and
15), the largest first, four at a time. With nothing to say: "Close to the
reference".

## Display

- Tonal balance: the reference shaded, the mix as a line, both relative
  (+15 to -33 dB around the 100 Hz to 8 kHz mean); below them the
  difference mix minus reference per band, bars past the threshold in the
  warning colour.
- Meters: MIX and REF columns; the mix's correlation as a bar; the match
  gains. A click resets the measurement.
- Guidance: the listening state, the reference (name, rate, channels),
  the hints, and the reference's playhead with the Start/Loop region. A
  click switches between mix and reference.

## Presets

Start: Init (Integrated match, Slow). Compare: Quick A/B (Short match,
10 ms, Fast), Smooth Swap (300 ms, 1 octave), Mono Check, Section Loop
(free running, compare as played). Genre: Doom Master, Death Industrial
(1 octave, Relaxed so dense noise does not trigger every hint), Dark
Ambient (Song averaging, 1/6 octave, Strict), Ritual Percussion (Fast,
Short match), Death Metal. Loudness targets: Streaming -14 LUFS, Apple
Music -16 LUFS, Loud Master -9 LUFS, Broadcast -23 LUFS. Presets never
change the slot, Start or Loop (project settings, `.keep()`).

## Cost

Measured in `cost_is_low` (release build, othala, 48 kHz stereo):
analysing the mix only 0.75 % of one core; listening to a loaded
reference with the mix and the reference both analysed and Mono on
0.89 %. The quality gate measured 0.52 % (default) and 0.56 % (heaviest
preset, Mono Check) here, about 1.0 and 1.1 % of an X240 core (budgets 5
and 15 %). Most of it is the true-peak interpolator (48 multiply-adds per
sample per channel and analyser). Loading a 5 minute 44.1 kHz WAV at 48 kHz takes
about 2.3 s on the loader thread (`load_time`, ignored by default). An editor frame takes about 0.2 ms.

## Tests (`cargo test -p niruref --release`)

Silence in gives silence out for every preset; the mix passes bit for bit
with no latency (every preset that does not change the mix, block sizes
64, 333 and 1024, with and without a reference); loudness of known
signals at 44.1 to 192 kHz (EBU style sine, gating, absolute gate, one
channel); true peak between samples, PLR and crest; correlation and width
(mono, inverted, unrelated, wide highs over mono lows); the spectrum puts
a 1 kHz and a 40 Hz tone in their bands with the right power; loading a
44.1 kHz file resamples it and the matching is right in Integrated,
Target and Short mode; offline renders pass the mix while listening; the
crossfade does not click at 5, 30 and 300 ms; playback follows the song
position, Start, Loop, the end of the file and free running; WAV, MP3
and Ogg through the loader; a broken file is reported; guidance cases;
stability at 44.1 to 192 kHz with extreme settings and NaN, infinite and
huge input; presets complete, distinct and contiguous; parameters with
help; the editor fits and uses every parameter and slot; the plugin
publishes its measurements and the display clicks work; cost. The
decoder's own tests (FLAC, AIFF, Ogg, MP3, hostile input, ffmpeg) come
with the copied `decode.rs`.

## Licences

`decode.rs` is copied from NIRUSAMPLE and `resample.rs` from NIRUSPACE
(both this repository, MIT). Decoders: claxon (FLAC, Apache-2.0), lewton
(Ogg Vorbis, MIT or Apache-2.0) with ogg (BSD-3-Clause), nanomp3 (MP3, MIT
or Apache-2.0, a port of minimp3, CC0). The test files in `testdata/` are
copied from NIRUSAMPLE. Your reference tracks are only read, never copied
or changed.
