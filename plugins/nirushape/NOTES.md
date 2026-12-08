# NIRUSHAPE: notes

NIRUSHAPE ("SHAPES, GATE AND STUTTER") moves the volume, a filter's cutoff
and the pan with curves you draw, in time with the song, and adds a trance
gate, stutter repeats, an envelope follower and shapes restarted by hits on
the input or a sidechain. It is made for industrial, death industrial and
ritual music (machines, pistons, broken transmissions, processions) and does
the ordinary jobs too: sidechain-style pumping without a sidechain, trance
gates, tremolo and auto-pan. CLAP and VST3 (a sidechain input needs them;
there is no LV2 build). No latency.

## Signal flow

```
in ──┬─ stutter ── filter (shape) ── volume (shape) x gate ── pan (shape) ──┬─ mix ── output
     │                 ^                 ^                ^          ^      │
     │                 └──── envelope follower (input or sidechain) ─┘      │
     └──────────────────────────── dry ─────────────────────────────────────┘
clock: song position (playing), a free clock at the host tempo (stopped),
       or restarted by hits on the input or the sidechain
```

Every stage works on the current sample, so there is nothing to compensate.
The stutter comes first, so the shapes and the gate keep their rhythm over
the repeats.

## Shapes

- Three lanes (Volume, Filter, Pan) with four patterns each (A to D), chosen
  by an automatable parameter per lane, so a pattern change can be written
  in the song.
- A pattern is up to 16 nodes over one cycle. Between two nodes the value
  moves along a curve `y = ya + (yb - ya) * t^e` with `e = 4^tension`
  (tension -1 to 1: a fast rise that settles, a straight line, or a slow
  start). A node can be a step: its value holds until the next node. The
  last node runs on to the first one over the end of the cycle.
- Lengths: 1/64, 1/32, 1/16T, 1/16, 1/8T, 1/16D, 1/8, 1/4T, 1/8D, 1/4,
  1/4D, 1/2, 1, 2 and 4 bars (a bar is four quarter notes).
- Volume: gain = 1 - Depth x (1 - y). The top of the drawing is full volume.
- Filter: a TPT state-variable filter (Simper) with low-pass, band-pass
  (normalised to unity at the centre) and high-pass taken from the same
  state, so a Type change crossfades the three outputs over 8 ms instead
  of switching. The shape moves the cutoff between Min and Max on a log
  scale; the top of the drawing is "open" for every type (Max for LP and
  BP, Min for HP). Depth pulls the shape toward open. Resonance 0 to 100 %
  is k = 2 to 0.08. The coefficient is computed per sample (one `tan`),
  so fast shapes do not zipper.
- Pan: a balance, so a stereo source keeps its image in the centre: 0 dB
  in the middle, the far side fades out with a cosine law towards a hard
  pan. The top of the drawing is right.
- Smooth (0.5 to 50 ms) is a one-pole on every lane's value: a step in a
  drawing, a jump when the host loops, a pattern or rate change all become
  rounded. Measured: a full-depth square at 1/16 with Smooth at its minimum
  moves the gain at most 4 % per sample, and switching patterns and rates
  40 times a second with the default 4 ms at most 1 %.
- The lane switches fade in and out over 8 ms; depths, Min, Max,
  Resonance, Mix and Output glide over 20 ms.

## Clock

With the host playing, every phase is the song position divided by the
lane length, so beat one is always the start of a cycle (4/4 assumed: a bar
is four quarter notes). Stopped, a free clock runs at the host tempo (120
BPM when the host gives none). With Restart by Input or Sidechain, a hit
restarts the clock of every lane, the gate and the stutter: Loop keeps
going from there, One-shot plays each shape once and holds its last value
(the gate stays open, the stutter stops) until the next hit. Measured: the
pump's lowest point lands within 3 ms of each beat at 70, 120 and 143 BPM
from an odd start position, and with the free clock.

Hit detector: a peak follower (instant attack, 5 ms release) against a slow
level (30 ms up, 200 ms down). A hit is the peak passing Threshold and
jumping 6 dB over the slow level; it re-arms when the peak falls to 3 dB
over the slow level, and two hits are at least 30 ms apart. A steady sound
above the threshold never restarts the shapes. Without a sidechain the
Sidechain source falls back to the input (the display says so).

## Trance gate

Four patterns of 8, 16 or 32 steps; each step is off, on, accent or tie.
Step length from 1/64 to 4 bars. A step opens for Length of its time (a
step followed by a tie stays open into it), with Attack and Release as the
times of the gain's movement. When a pattern has accents, plain steps play
Accent dB lower; without accents every step is at full level. Depth sets
how far closed steps turn down. Measured at 120 BPM in sixteenths: accents
at 0 dB, plain steps at -5 dB (Accent 5), closed steps below -34 dB.

## Stutter

The bar is split into a grid (1/4 to 1/32). At each grid step the stutter
decides (from the pattern's bits, Pattern mode, or by Chance, Random mode;
in Pattern mode Chance also applies) whether the step repeats. A repeating
step plays its first slice (1/4 to 1/64) live while it is recorded, then
plays the slice again until the step ends. There is no latency because the
first pass is the live input. Each seam crossfades over Edge (0.5 to 20 ms,
raised cosine) from the material that followed the slice into its start,
so the loop is smooth; the way out of a repeat (the step end, a host loop
or switching the mode off) removes the jump with a decaying offset over
about Edge / 2. Measured: the repeats match the recorded slice to 1e-5
outside the seams, and on a sine the largest sample step with repeats is
under 1.6 times the sine's own. The random sequence starts from the same
seed at every reset, so renders repeat. The buffer holds one quarter note
at 20 BPM (about 1.2 MB at 48 kHz, allocated when the plugin is created).

## Envelope follower

Follows the input or the sidechain (peak, Attack 0.1 to 200 ms, Release 5
to 2000 ms), mapped from -60 to 0 dBFS to 0 to 1, times Amount (-100 to
100 %). It adds depth to every lane (All), to one lane (Vol, which includes
the gate, Filter or Pan), or moves the cutoff up to 4 octaves (Cutoff).
Measured: with Depth 0 and Amount 100 %, a -3 dBFS input pumps by more than
6 dB and a -70 dBFS input not at all.

## Editor

980 x 560. Page tabs choose the lane being edited (VOLUME, FILTER, PAN,
GATE, STUTTER); the display shows that lane's current pattern, its clock
and tempo, and a playhead drawn as an overlay (two thin strips a frame).
The trigger, envelope and output controls are on every page.

- Curves: click an empty spot to add a node (snapped to the grid, Shift
  for none) and drag it, right-click a node to delete it, double-click to
  make it a step or a ramp again, drag the small ring in the middle of a
  segment (or turn the wheel over it) to bend it. Template buttons: saw
  down and up, triangle, sine, square, pump, steps and flat. SNAP cycles
  1/4, 1/8, 1/16, 1/32, 1/64 of the cycle and off.
- Gate: click a step on or off and drag to paint, right-click for an
  accent, Shift-click for a tie; templates and RANDOM.
- Stutter: click a step to repeat it; templates and RANDOM.
- COPY and PASTE copy a pattern to another slot or lane (curves between
  lanes, steps between gate patterns).

The patterns live in the plugin's data words (224 words: per lane and slot
a header and 16 nodes of 32 bits, gate steps in two bits, stutter steps in
one bit), saved with the project and in presets. A slot that was never
edited plays its built-in default, so a new instance has twelve curves,
four gate patterns and three stutter patterns ready.

## Presets

Start: Init. Pump and duck: Pump 1/4, Pump 1/8 Light, Kick Retrigger Duck
(sidechain, one-shot), Drone Breath 2 Bars. Gate: Trance Gate 1/16, Offbeat
Chop, Accented 32 Gate, Triplet Tremolo. Pan: Slow Autopan, Ping-pong 1/8,
Ritual Circle. Filter: Filter Sweep 2 Bars, Step Wah 1/16, Breathing Filter
(envelope filter). Industrial: Machine Press, Factory Conveyor, Piston
Stutter. Death industrial: Corroded Signal, Dying Machine, Bunker Pulse.
Ritual: Procession Swell, Trance State 1/8T, Drum Circle Breath (input
hits). Stutter: Glitch Repeats, Bar End Repeat.

The preset files are written by `cargo run -p nirushape --example
genpresets` from a table with the shapes in it (edit the table, not the
hex).

## Cost

Measured in `cost_is_low` at 48 kHz stereo on othala: every lane on
(volume, filter, pan, a 32-step gate, random stutter and the envelope
follower) 0.89 % of one core, the default (volume only) 0.46 %. The
quality gate measures 0.48 % and 0.89 % (heaviest preset Corroded Signal),
about 1.0 % and 1.8 % of an x240 core (budgets 5 % and 15 %). A display
frame takes about 0.14 to 0.3 ms.

## Tests (`cargo test -p nirushape --release`)

Nodes, steps and patterns round trip through the data words; curves and
bends; silence in gives silence out for every preset; stability with
random extreme settings at 44.1 to 192 kHz and odd block sizes; the song
position lock at three tempos and the free clock; the gate's steps, accents
and lengths; the stutter's slice timing and smooth seams; sidechain hits
restart a one-shot shape and a steady key does not; curve jumps and pattern
or rate switches are smoothed; the envelope follower; the three filter
types; pan; mix and output; editing in the display (add, drag, delete
nodes, templates, painting steps, accents); presets are complete, parse,
sound different from the input and from each other; every parameter has
help and is in the editor without overlaps on its page; the scope; cost.
