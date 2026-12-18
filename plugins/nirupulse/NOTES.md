# NIRUPULSE: notes

Big ambient percussion played from MIDI (CLAP, VST3 and the app
`nirupulse`). This file says how it is built and what was measured.

## Signal flow

```text
MIDI (or the editor's pads, or the app's keys A to K) -> note map -> pads
   hit: choke group -> swell (when set) -> the hit
   per hit up to 3 real players (the model struck with a few cents and
   another seed, or the sample at a little other speed)
     -> drive -> the hit's low-pass (velocity darkens; the sweep moves it)
     -> each player's own short delay line (1 s)
   pad space: one tap per player of the ensemble (1 to 12), a few ms
     apart, drifting, spread across the stereo field around the pan;
     distance: pre-delay, three far echoes, two one-pole low-passes,
     less level and more reverb
   -> level -> main mix (or the pad's own stereo output)
             -> send A (reverb), send B (delay)
master: Tape Delay (send B; a quarter of it on into the reverb),
   Abyss Reverb (send A) -> sum -> DC block and 28 Hz low cut -> Drive
   -> Sweep -> Degrade -> Glue (compression, width, push) -> master level
   -> limiter and soft knee under -0.3 dBFS -> main out
```

Pads render in slices of at most 64 samples, cut at every MIDI event, a
due repeat and a waiting hit, so hits are sample accurate (a test checks
offsets 0 to 511). Pan, sends, the ensemble's spread, distance, the
far echoes, the drive amount, width and push move sample by sample, so
turning them never clicks (the gate sweeps 118 parameters).

## Engines (shared, not copied)

| Part | Engine |
| --- | --- |
| Models | NIRUBEAT's drum building block (`engines::beat::inst::Inst`): 30 recipes of our own in `models.rs` |
| Samples | `Inst`'s sample playback (cubic), layers in one buffer |
| Delay | NIRUDELAY's echo (tape mode, ping-pong) |
| Reverb | NIRUVERB's reverb (chamber to abyss by Size, up to 60 s, freeze) |
| Drive, Tape | NIRUTAPE's tape; tube and rust curves of our own |
| Kits, Find again | `niruaudio::samplekit`, moved out of NIRUDAMB in 0.28 |
| The app | `crates/niruapp`, moved out of NIRU 4T DARKNESS in 0.28 |

New in the shared code, additive only: `Inst::retune` (pitch bend on a
sounding hit), `Reverb::silence` (all sound off also clears the input's
pre-delay), and in the editor kit one page per pad under one tab
(`page_count`, `page_tab`, `tab_page`) and drops on an embedded editor
(`accept_drops`). The golden fingerprints of every other plugin are
unchanged.

## Models and levels

Each model's trim (`models::TRIM`) comes from `examples/models.rs
--trim`: the loudest 400 ms of one dry hit at velocity 0.8 with the knobs
at noon, brought to -16 LUFS (momentary), never lifting a peak past
+2 dBFS. The factory kits are written by `examples/presets.rs` from
`examples/presets.txt`: each kit's master level is set so the level
phrase (60 BPM, every pad that sounds, 10 s) sits at -20 LUFS
integrated; the preset tests hold every kit within 1 LU of that.
Measured: every kit at -20.0 to -20.2 LUFS. The master's 28 Hz low cut
keeps rumble from eating headroom; no kit puts more than 1.5 % of its
energy above 6 kHz.

## Reverse

A reversed sample plays a reversed copy the loader made. A reversed
synthesized pad is baked: the engine renders the pad's hit a little at a
time (four times real time, in the audio thread's slices, into a buffer
of up to 6 s made at start) and turns it around; a hit waits until the
bake is ready (the PAD page says PREPARING). A change of model, pitch,
decay or tone bakes again once the reversed hits of the old sound have
faded.

## Timing

Swell lengths are beats of the host's tempo (the Tempo knob without a
host, or the app's own clock): the swell starts at the key and the hit
lands one swell later.

**Repeat Grid (0.31).** On Beat (the default) the repeats of a held pad
land on the lines of the song's grid: every beat (1/4), every second beat
(1/2), every bar or every second bar, bar lines counted from the host's
bar start (else from beat 0) in its meter. The press itself sounds at
once; a press on a line or up to 5 % of an interval before it is that
line's hit, so the first repeat comes on the line after (no double hit).
The grid is the block's song position while the transport plays, and
also while it is stopped when the position runs on by the block's length
(the standalone apps' NIRU SYNC timeline); a stopped host's standing
position, or none at all, falls back to counting from the press. Each
held pad keeps the next line in beats (`rep_next`), so tempo changes move
it with the song; a jump back (a loop), a skip ahead or a shorter interval
places it again on the next line after the new position, never a burst of
catch-up hits. The slice ends on the sample of the line, as for the other
events (tests check every block size from 1 sample to 1000 at 60, 97.3
and 133 BPM, 3/4 bars from an odd bar start, a loop back, the pedal, and a
running versus a standing position while stopped).

Key counts from the press as before 0.31: with the host playing it keeps
the interval in samples, so repeats stay in time with the song if the
press was. Projects saved before 0.31 get Key (`legacy`), so they play
as they did, sample for sample (a test compares Key with and without a
song position); new instances and the factory kits get Beat. The
parameter has no control of its own in the editor (the host's parameter
list shows it as Repeat Grid).

## Samples

The loader thread decodes up to four layers a pad (WAV, FLAC, OGG, MP3,
AIFF), mixes them to mono, trims the silence (from just before -48 dB of
the peak to the last sample over -66 dB), levels them (peaks to -3 dBFS,
dense files a little lower), fades the cut ends, resamples later layers
to the first layer's rate and makes a reversed copy. The audio thread
takes new samples with `try_lock` and hands the old ones back to be
freed on the loader thread. Each layer's file size and hash are kept in
the saved data, so Find missing can find a moved file by content.

## CPU

Measured by the gate (one ThinkPad X240 core is about twice the build
host's): default kit about 9.1 % of an X240 core, heaviest factory kit
(Bonfire Circle: six pads, up to ten players) about 11.3 %. Budgets 20 %
and 35 %. The engine idles at no cost once the tails have died: silent
pads and a quiet master are skipped.

## Real time

No allocation, lock or free on the audio thread (the gate's realtime
check): everything is allocated in `Engine::new` (8 pads, 4 hits each,
3 players each, 3 delay lines of 1 s and a 6 s reverse buffer per pad).

## Hardware controllers (0.30)

CC 70 to 77 on any channel move K1 to K8 (`niruaudio::hw`) with soft
takeover; the K tag sits on each of these controls in the editor, lit
while the knob moves it, with an arrow while the knob has to catch up. The
moves are parameter changes the host records.

K1 to K8: Distance, Size, Darkness, Decay (the macros), Reverb (its size),
Delay (its feedback), Sweep (its depth), Master.

**Bank B.** Notes 44 to 51 on the Ghost Channel (`ghost_channel`,
appended in 0.30: Off or 1 to 16, 10 by default, kept across presets, the
Ghosts knob under PLAY) play pads 1 to 8 as ghosts when no pad is set to
that note: 0.4 of the gain, a darker tone (0.354 of the filter), a whole
step lower (x0.891); measured about 4.4 dB lower in RMS on a dry Wood Log.
The pad's own player plays them, so choke groups and round robin work as
for the pad. On other channels these notes stay nothing, as before. A
project saved before 0.30 gets Off (`legacy`), so it plays as it did; the
gate's golden program (notes 36 to 51 on channel 1) is unchanged.

**Pedal.** CC 64 holds: a pad let go while the pedal is down stays held (a
repeat or a roll goes on) until the pedal comes up. All notes off and a
reset let the pedal go.
