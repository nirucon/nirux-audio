# NIRURACK notes

NIRURACK ("OUTBOARD RACK") is a rack of captured analog outboard gear for
mixing: preamps and channel strips, the colour of compressors, tape
machines, bus and master processors, played from their Neural Amp Modeler
captures. It is meant for single instruments, folder and bus tracks and the
master. CLAP and VST3 only (`Plugin::lv2()` is false, since it loads files),
plus a standalone app (`nirurack`) through the shared `niruapp` host.

The plugin ships with no captures. The units come from:

- **rack packs** in `~/.local/share/nirux-audio/packs/`. A rack pack is a
  folder with `captures.toml` and `nam/`, whose entries have `category`
  (`channel`, `comp-colour`, `tape`, `bus` or `master`) and `unit`. On the
  owner's machines this is `nirurack-outboard` (40 units, 211 captures,
  synced from the depot like the NIRURIG packs) and `nirurack-user`
  (ADD FROM TONE3000). A pack without these fields (a NIRURIG pack) is no
  rack pack. An entry whose file is missing is left out, so a pack shows what
  is installed;
- **your own captures** in `~/.local/share/nirux-audio/rack/user/`: every
  subfolder is a unit with its `.nam` files as settings, and a loose `.nam`
  file is a unit of its own (category USER);
- **NIRU WIRE**, the one built-in unit: a tiny line amp warmth model of our
  own (`data/niru-wire.nam`, ten weights, made by `wire::text`, not a
  capture). It lets the rack, its tests and the audio gate work on a machine
  without packs.

The catalog (the scan of the rack packs and the user folder, stereo pairs,
setting names, the missing pack notes) is `niruaudio::outboard`, shared
with NIRURIG: since NIRURIG 1.4.1 its NAM slots (a RELIC pedal, the NAM
Capture amp) can play a rack unit too (`rack:<unit>/<setting>`). NIRUDAW
1.9.0 uses the rack in outboard strips and master characters.

TONE3000 captures are for the owner's own use on the owner's own machines:
they are never in git (the repo has only NIRU WIRE) and never passed on.

## Using it

- **Four slots in series.** Click a slot's unit to open the browser for that
  slot; right click it to empty the slot. The arrows beside the setting (or
  the wheel over it, or over the unit) step through the unit's captured
  settings; clicking the setting steps forward. Under the setting: the
  creator and licence, and the capture's TONE3000 page (click to open).
- **Tags**: the category, STEREO PAIR or DUAL MONO, and COLOUR ONLY on
  compressors (the comp-colour category, or a title that names a compressor,
  compression, a ratio, a limiter, an 1176 or an LA-2A). A NAM capture is a
  static snapshot: it keeps a compressor's tone and saturation, not its
  attack, release and gain riding.
- **Knobs per slot**: Input (-24 to +24 dB, into the unit), Drive (0 to
  +24 dB, pushes the unit harder; with Auto gain on, the slot takes the same
  dB back after the unit, so Drive changes the colour and not the level),
  Output (-24 to +24 dB), Mix (0 to 100 %, dry and unit latency aligned),
  and On (bypass: the dry signal, delayed by the slot's latency so the
  rack's timing stays the same).
- **The rack's strip**: in and out meters, the CPU of the whole rack, the
  latency, Output, Auto gain, A/B dry and Reference. Each slot shows its own
  CPU, its calibration gain, its stated dBu level and its latency.
- **A/B dry (Ctrl+B anywhere in the editor)**: the dry input, delayed like
  the rack and level matched to the rack's output (over about 1.5 s,
  within 24 dB), crossfaded in 10 ms. You hear the colour, not a level jump.
- **The browser**: tabs ALL, STARRED, CHANNEL, COMP COLOUR, TAPE, BUS,
  MASTER, USER and ADD FROM TONE3000; counts per tab; type to search over
  unit names, titles, creators, categories and setting names; Up, Down,
  Page Up, Page Down, Enter loads, Escape clears the search and then closes.
  The star (or a right click on a row) keeps a unit under STARRED
  (`~/.config/nirux-audio/nirurack/favourites.txt`). EMPTY SLOT and CLOSE
  at the top. The detail under the list: the tone's title, creator,
  licence, pack, link and the COLOUR ONLY note.
- **A unit that is not installed** (a preset or a session from another
  machine): the slot keeps the name, says NOT INSTALLED: pack
  nirurack-outboard (or nirurack-user), passes the signal dry at the slot's
  latency, and plays the unit as soon as the pack is synced in (the loader
  looks again every two seconds).

## Level calibration

Every capture is measured once with a fixed signal, and the slot plays it
at that signal's level, so a change of unit or setting is a change of
colour and not of loudness:

- The signal: pink noise (Paul Kellet's filter on a fixed white noise
  seed) at **-18 dBFS RMS**, 2 s at the capture's own rate.
- The measure: K-weighted (a 38 Hz high-pass and a +4 dB high shelf at
  1681 Hz, like BS.1770) RMS from 0.5 s on, of the input and of the
  capture's output with its DC removed. The calibration gain is input minus
  output, within 30 dB. The model runs with its portable kernels (no FMA),
  so the number is the same on every processor.
- The cache: `~/.cache/nirux-audio/nirurack/calib/<hash>.v1` (three numbers:
  the gain, the output level, the peak), keyed by an FNV-1a hash of the
  file's bytes, so a renamed file keeps its calibration and a changed one is
  measured again. Measuring a capture takes a moment on the loader thread,
  once per machine.
- **Auto gain** (on by default) applies the calibration and Drive's
  compensation; off, every unit plays at the level it was captured at.

### Reference level

The rack's working level is **-18 dBFS RMS = +4 dBu = 0 VU**, so 0 dBFS is
+22 dBu: the usual line level calibration of a studio converter, at which
an analog unit sees a normal signal when your track peaks around -10 dBFS.

The Reference switch says how a capture is fed:

- **As captured** (default): the capture's input as it is. Most captures
  are made with a signal at a sensible level for the unit, and most say
  nothing about their converter.
- **+4 dBu = -18 dBFS**: a capture that states its input calibration
  (`input_level_dbu` in the `.nam` metadata, the dBu that 0 dBFS was at the
  unit's input; 32 of the 211 outboard captures, the Fatso at -8 dBu, the
  Neve master bus processor at +22 and the Pultec at +8.6) is fed so that
  -18 dBFS in the rack is +4 dBu at the unit: the input is trimmed by
  22 dBu minus the stated level (within 12 dB), and with Auto gain the same
  trim is taken back after the unit. A capture with no stated level is fed
  as captured.

## Stereo

A setting is a **stereo pair** when two captures are the left and right
sides of one unit: an explicit `side = "L"` or `"R"` in `captures.toml`
wins; otherwise a side mark in the title (L, R, left or right at the end
after a space, `_`, `-` or `(`; `[L Ch.]`; left or right as a word inside
the title, "API 512c - left mic gain 8", but not "Right Unit"); otherwise
channel numbers ("(CH1)", "chan 2", "SN.924") paired only when exactly two
share the rest of the title (the lower number plays left; four console
channels are four mono settings). A pair needs exactly one left and one
right. A pair plays its left capture on the left and its right capture on
the right, each with its own calibration; everything else plays as linked
dual mono (the same capture on both sides). A mono signal in gives a
stereo signal out from a pair; a dual mono unit keeps it mono.

Setting names come from the capture titles: the words every setting of a
unit starts with go (keeping the last word before a number, "Pre 70"), so
does a unit name before " - " ("Avalon - 54 dB" is "54 dB"), a bracket the
title was cut short in and a web address in brackets.

## Performance

- Captures are read and built on one loader thread for the whole process
  (it starts with the first instance and stops with the last), and a
  capture loaded by several slots or instances is read and measured once
  (`models::load`, a process-wide table of weak references).
- The audio thread never allocates, locks or waits in real time: a built
  slot model comes through a mailbox (`niruaudio::engines::nam::Mailbox`),
  the old one goes back to the loader to be dropped. A swap fades the model
  out over 8 ms, swaps and fades in. Rendering faster than real time, the
  process waits until what the text slots name is in, so every render is
  the same.
- When a session or preset is loaded, the plugin builds what the slots name
  before the first block (`Plugin::new`), so a render plays it from the
  first sample.
- Latency: the captures are 48 kHz (all 211 outboard ones); at another
  host rate a slot resamples (`AmpEngine`), and the rack reports the sum of
  its slots' latencies (0 at 48 kHz). The dry path (Mix, bypass, a missing
  unit) is delayed by the same amount.
- Cost: one A2 capture (SlimmableContainer) is about 15 to 27 times faster
  than real time on othala (a Xeon W-1250, other builds running), so a slot is
  about 4 to 7 % of one core; a stereo pair costs two models.

## ADD FROM TONE3000

Only the depot host (nifelheim, or `T3K_HOST`) holds the TONE3000 login.
The last tab of the browser searches TONE3000's outboard captures: Enter
runs `t3k search QUERY --gear outboard --n 25 --json` there over ssh
(`BatchMode`, so it never asks for a password), in a thread of its own.
ADD on a result writes a request
(`~/.local/share/nirux-audio/rack/requests/<tone id>.toml`) and runs it:
`t3k rack-add TONE_ID --category CAT` on the host fetches that one tone's
NAM captures (at most 24) into the depot pack `nirurack-user`, and the pack
is copied back here (as `t3k sync` does). The category is guessed from the
title (compressor words, tape, master, bus, else channel). `nirurack-fetch`
does the same from a terminal (`nirurack-fetch search 1176`,
`nirurack-fetch add 71281 comp-colour`, `nirurack-fetch sync`), and runs
requests left behind when the editor closed (`nirurack-fetch`).

- The query keeps only letters, digits, spaces and `-.+&'`; the tone id is a
  number, the category one of five words: nothing else reaches the remote
  shell.
- Off-line, or without t3k on the host, or with a t3k from before NIRURACK
  (no `--json` or `rack-add`), the tab says why and the rest of the rack
  works as before. Requests wait for the next try.
- Tokens never leave the depot host; neither the plugin nor t3k prints one.
- TONE3000's terms: only the tone asked for is downloaded, nothing is
  mirrored, nothing is passed on; creator, licence and link of every capture
  stay in `captures.toml` and on screen.

## Factory presets

25 chains, among them VOCAL VINTAGE (1073 at line level into an LA-2A),
VOCAL CHAIN, BASS MOTOWN, DRUM BUS FATSO, KICK and SNARE FATSO, ROOM SMASH,
MIX BUS SSL (the GSSL's colour), MIX BUS NEVE, MASTER TAPE (Studer A807 into
the Neve master bus processor), MASTER PULTEC, MASTER BIG SIX, CASSETTE and
FOUR TRACK. All but INIT and WIRE WARMTH use the pack nirurack-outboard: on a
machine without it a preset loads with those slots empty and says which pack
is missing.

## Tools

- `cargo run --release -p nirurack --example rackcheck -- --list`: the
  installed units and their setting ids (for presets).
- `rackcheck` without `--list`: plays a fixed programme (pink noise with a
  slow 12 dB swell and a 55 Hz tone, -18 dBFS RMS) through every setting of
  every unit at 48 kHz and prints the calibration gain, the output's RMS and
  peak, flags (SILENT, CLIP, NAN, LOAD), the speed and a hash of the output
  per setting, then a summary per unit. Two runs with empty caches give the
  same numbers and hashes.

### The outboard pack, measured (rackcheck, 2026-12-27)

166 settings (120 dual mono, 46 stereo pairs, 211 captures plus NIRU WIRE):
no NaN, no silence, no load failure. With Auto gain every setting plays
within -16.7 to -22.8 dBFS RMS for the -18 dBFS programme (compressors a
little lower, as their peaks are held), most within a dB of -19.
Calibration gains run from -9.1 dB (the hottest Shelford push) to +16.3 dB
(the quietest Onkyo cassette setting); the D-Box sums need +6.6 to +12.6 dB.
Six of the nineteen Onkyo cassette settings (the extreme ones, +233 to
+900 % saturation, "m" and "rm" variants) peak over 0 dBFS (+1.1 to
+5.9 dB) on the programme's swell: they play louder on loud passages than
the noise measure says, so turn their Output down. The audio is floating
point, so nothing clips inside the rack.
