# NIRUTUNER notes

A tuner for guitar and bass: a big note name in the retro LCD font, a cents
meter, a three band strobe, the frequency, and the strings of the chosen
tuning with the targeted string lit. The audio passes through bit for bit
unless Mute is on. No latency, no tail.

## Parameters (append only)

| # | Key | Range | Default | Notes |
| --- | --- | --- | --- | --- |
| 0 | `reference` | 415 to 466 Hz | 440 | A4; read in whole hertz (`params::reference`) |
| 1 | `tuning` | 25 choices | Chromatic | see `tunings::TUNINGS` (MIDI notes, low string first); 0.6 appended C# Standard, A Standard, Open G and Bass B Standard |
| 2 | `mute` | toggle | Off | 5 ms ramp; analysis keeps running while muted |
| 3 | `response` | Fast, Medium, Steady | Medium | smoothing and how many readings confirm a new note |

Every parameter has a help line and a kit widget (knob, switch or toggle).
The tuning can also be picked by clicking or scrolling the TUNINGS list (a
`Widget::Display` with `display_mouse`, which calls `Shared::edit`, so the
host hears the change).

## Detection (`src/detect.rs`)

Mono copy (L+R)/2, a DC blocker, a 4th order low-pass and decimation to 11
to 12 kHz (factor 4 at 44.1 and 48 kHz, 8 at 96 kHz). Every 20 ms:

1. Coarse: YIN with octave protection, continuity and voicing, adapted from
   NIRUTUNE's detector (`plugins/nirutune/src/detect.rs`, copied, not a
   dependency), range 24 Hz to 1.7 kHz, summed in eight lanes so it
   vectorises.
2. Fine: the newest window is low-passed at about three times the
   fundamental (upper partials of a stiff string run sharp) and correlated
   (normalised by both windows' energy) with the signal 1, 4, 16 ... periods
   back, each step predicted from the last, up to a lag of 768 to 2048
   decimated samples (0.06 to 0.17 s). A peak interpolated at a lag of
   hundreds of samples is that many times more precise than one at a single
   period, and the energy normalisation makes a decaying note read as true
   as a steady one.

The reader (`Reader` in `lib.rs`) smooths in the log domain, needs a new
note confirmed 1 to 3 times (by Response) before it jumps, and holds the
last reading (shown dimmed, "HOLD") when the note ends. The reference only
moves the target, never the measurement, so changing it while a reading is
held updates the display at once.

Measured (release tests): worst raw reading 0.02 cents for sines, about 0.06
for band-limited saws, about 0.27 for plucks (harmonics decaying at
different rates, the worst near 30 Hz), at 44.1, 48 and 96 kHz from 30 Hz to
1.3 kHz; 27.5 Hz (Bass Drop A) also within 0.5. Stiff strings (B up to
1.5e-4 on a low B) read within 0.3 cents of the first partial. Half a cent
steps are resolved; a steady reading moves under 0.1 cent.

The audio thread cost is about 0.3 % of one core at 48 kHz alone (the test
allows 1 % because other tests run beside it). The analysis buffers are all
allocated in `new`.

## Presets

Init; Guitar: Guitar Standard, Drop D, C# Standard (0.6), Drop C, B
Standard, Baritone B, A Standard (0.6), Open G (0.6); Bass: Bass Standard,
Bass B Standard (0.6), Bass 5 Standard; Reference: Chromatic 432 Hz (0.6,
for drones, bowls and instruments tuned to A4 = 432 Hz).

## Display

Scope slots: state (none, live, held), smoothed Hz, strobe phase, input
peak. The audio thread writes them 30 times a second; the strobe phase is
integrated there (0.12 turns a second of the slowest band per cent off; the
other bands move 2 and 4 times faster; a band too fast to follow becomes a
blur, like a real strobe). Each pane is its own display with its own look,
so the note, the strings and the list redraw only when they change and the
meter and strobe at most 30 times a second while a note sounds. Moving
parts are drawn with direct pixel fills (`display::fill`, `display::dot`)
into the region pixmap: a moving frame measures about 0.05 to 0.2 ms.

In tune means within 1 cent (`display::IN_TUNE`): the IN TUNE word, the
centre segment and the string box light. String numbers count from the
highest string (1) as players do.

## Not done / ideas

- No partial selection for basses with a very weak fundamental (the coarse
  stage's octave protection handles the usual case).
- The tuning knob shows the tuning name under the knob; it is 64 px so the
  longest names fit.
- The TUNINGS list gives every tuning a row: 18 px for the first 21,
  about 15 px since 0.6 added four (`display::ROW_H` follows the count).
  More tunings would need a scrolling list.
