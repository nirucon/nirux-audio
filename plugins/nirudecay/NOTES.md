# NIRUDECAY: TAPE LOOP EROSION

A loop that wears out. NIRUDECAY captures a few bars or seconds of its
input and plays them again and again, and every pass is a little more
worn than the one before: the highs go first, then the level, the oxide
flakes off in gaps that grow, the speed starts to waver and sag, hiss
rises from under it, the stereo folds to one tired channel and the
medium starts to grit. Over minutes (or a number of passes) the loop
turns into a ghost of itself. Made for dark ambient, death industrial,
noir and anything that should feel like memory falling apart.

It is not a tape delay (NIRUDELAY) and not a lo-fi processor (NIRULOFI,
NIRUTAPE): those colour the sound going through them now. NIRUDECAY
holds on to one piece of sound and lets time act on it.

## How to use it

1. Put it on a track or a send. By default it captures two bars when the
   transport starts (Auto: When empty) and the Decay runs from fresh to a
   ghost over eight minutes of playing.
2. Press **Capture** to take a new loop: recording starts at the next
   bar (or at once with a length in seconds) and the loop plays as soon
   as it is closed. Capture again to replace it.
3. Choose how it wears: **Erosion** Minutes (1 to 60 minutes of playing
   time), Passes (2 to 256 passes) or Manual (Decay is yours to set or
   automate: draw Decay in the song to wear the loop and bring it back).
4. **Freeze** holds the wear where it is, **Rewind** takes back a fifth of
   it, **Reset** brings back the loop as it was captured (also after
   Print).
5. Choose the **Medium** and shape the wear with the nine knobs below it.

The loop plays with the transport (it stops when you stop and finds its
place again when you start) or, with Play set to Always, all the time.

## Signal flow

```
input -> (Dry) -----------------------------------------------+-> out
  |                                                           |
  +-> capture / Overdub -> the loop (working copy + original)  |
          |                                                   |
          +-> play head (wow, flutter, drift, sag, azimuth)    |
              -> flakes (gaps, soft-edged, mostly in the highs)
              -> grit (saturation) -> DC -> medium tone (high
                 loss, low cut, a resonance)
              -> stereo collapse (M/S) -> level loss -> smear
              -> hiss and crackle (relative to the loop's level)
              -> Print: written back onto the working copy
              -> (Loop) ---------------------------------------+
                                     safety limiter (0.94) <---+
```

## The decay

Everything follows one number, the decay position (0 to 100 %), and each
part of the wear has its own curve against it: the high loss and level
loss come early, flaking and hiss grow later, collapse and sag come last.
The flake map (where the gaps are, how wide and how deep) is a pure
function of the loop's seed, its length and the decay, so scrubbing,
Rewind and Reset are exact, and the editor draws the same gaps that you
hear. The first few percent of wear fade the medium's tone in, so a fresh
loop plays exactly as it was captured.

**Print** writes the worn sound back onto the loop at the play head, so
the next pass starts from that: true generation loss, which compounds
(Reset restores the original). **Overdub** records the input onto the
loop as it plays, under the wear.

## Media

| Medium | Character |
| --- | --- |
| Ferric Loop | A splice loop on an old reel machine: warm low end, slow wow, the top rolls off, flakes of oxide |
| Worn Cassette | Narrow and dull, fast flutter and hiss, many small dropouts, stereo goes first |
| Wax Acetate | A cut disc: a horn-like mid peak, no lows, crackle, long skips, little hiss |
| Steel Wire | A wire spool: thin and honking, kinks (short sharp gaps), sag and stretch, gritty |

Changing the medium glides over 0.3 s. Its flake map is another one by
design (a different medium wears in different places).

## Parameters

| Parameter | Range | What it does |
| --- | --- | --- |
| Capture | toggle | Record a new loop (at the next bar with Bars) |
| Auto | Off, When empty, Every start | Capture when the transport starts |
| Length | Bars, Seconds | The loop on the song's grid or free |
| Bars | 1/2 bar to 16 bars | Loop length on the grid |
| Seconds | 0.5 to 32 s | Free loop length |
| Decay | 0 to 100 % | How worn the loop is (Manual: set or automate it) |
| Erosion | Manual, Minutes, Passes | How the decay moves by itself |
| Minutes | 1 to 60 min | Playing time from fresh to a ghost |
| Passes | 2 to 256 | Passes from fresh to a ghost |
| Freeze, Reset, Rewind | toggles | Hold, restore, take back a fifth |
| Medium | four media | What the loop is recorded on |
| Flaking, Wobble, Hiss, Fade, Sag, Collapse, Grit | 0 to 200 % | Each part of the wear (100 % is the medium's own amount) |
| Print | 0 to 100 % | Write the worn sound back (generation loss) |
| Overdub | 0 to 100 % | Record the input onto the loop as it plays |
| Dry | -60 (Off) to +6 dB | The input you play through |
| Loop | -60 (Off) to +6 dB | The loop's level |
| Play | With transport, Always | When the loop plays |
| Output | -24 to +12 dB | Level into the safety limiter |
| Keep loop | toggle | Save the loop's audio in the project |

## The loop in the project

With Keep loop on (the default) the captured audio is saved in the
plugin's state, so the project opens with the same loop at the same wear
(the decay position, the pass count and the seed are saved too). The
audio is stored as text (the shared loop codec) at the project's rate, up
to 32 seconds of stereo: about 4 MB of state at 48 kHz for the longest
loop, much less for a few bars. After Print the original is saved as
well, so Reset still works after reopening. The state is written by a
helper thread, at most every 20 seconds while the loop changes; nothing
is encoded on the audio thread. Turn Keep loop off for a small state (the
loop is then captured again when the transport starts).

Presets never change the loop or its wear, only the settings.

## Safety

- Silence in gives silence out: the noise follows the loop's own level.
- The seam of the loop is crossfaded (15 ms), a new capture splices in
  over 40 ms, transport starts and stops fade over 15 ms.
- DC blocker after the saturation; Print and Overdub write through a soft
  ceiling so the loop can never build up; the output passes a safety
  limiter (ceiling 0.94).
- No allocation, locking or file I/O on the audio thread: the loop
  buffers (32 s, a working copy and the original, about 25 MB at 48 kHz)
  are allocated when the instance is made; a loop restored from the
  project is built on the helper thread and handed over without waiting.

## CPU

About 0.1 % of one core here at the default and 0.3 % for the heaviest
preset (x240: about 0.2 % and 0.5 %).

## Presets

18 presets in five groups: Start, Tape loops, Cassette, Wax, Wire,
Generation (Print and Overdub) and Song tools (fixed wear, Manual for
automation).

## Hardware controllers (0.30)

CC 70 to 77 on any channel move K1 to K8 (`niruaudio::hw`) with soft
takeover; the K tag sits on each of these controls in the editor, lit
while the knob moves it, with an arrow while the knob has to catch up. The
moves are parameter changes the host records.

K1 to K8: Decay, Flaking, Wobble, Hiss, Fade, Grit, Loop, Output.
NIRUDECAY is an effect: since 0.30 it has a MIDI (note) input in CLAP
and VST3 for the knobs (route the controller to its track).
