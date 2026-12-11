# NIRUFX notes

NIRUFX ("MODULATION") puts the whole chorus, flanger and phaser family in one
plugin with a mode switch: Chorus, Ensemble, Flanger, Phaser, Vibrato,
Tremolo, Rotary, Ring, Drift and Sweep (a tempo-synced auto-filter). Every mode has a vintage character
(bucket-brigade darkening, gentle saturation and a little noise that follows
the signal) and a clean modern one. It is tuned for doom, dark ambient, death
industrial and ritual music, and it works just as well on ordinary material.

## Signal flow (per channel)

```text
in -> Low Keep split -> low band ------------------------------------------+
            |                                                              |
            +-> high band -> Drive -> mode (bank A, crossfading to bank B)  |
                         -> Vintage (BBD low-pass, saturation, noise)       |
                         -> Tone -> wet                                     |
out = (low + dry high) + Mix x DepthFade x (wet - dry high), then Output   <+
```

* **Depth 0 means no effect.** The wet path fades in over the first 12 % of
  Depth, so every mode is exactly transparent at Depth 0 (tested).
* **Mix 50 %** is the classic sound for chorus, flanger and phaser (equal dry
  and wet gives the deepest notches); 100 % is pure wet (vibrato, drift,
  tremolo, rotary and ring presets use 100 %).
* **Mode and Order changes** crossfade over 40 ms between two banks of
  state. The new bank's delay lines are prefilled from an input history, so
  nothing starts from silence and nothing clicks (tested with a max sample
  step bound over every mode pair). A change that arrives during a fade
  waits for it to finish. Rotary Slow/Fast/Brake does not crossfade: the
  rotors ramp themselves.
* **Shape changes** crossfade the LFO value over 50 ms.
* All shapes are continuous (square and saw are rounded) and every
  modulated delay is slew-limited to 0.3 samples per sample, so a delay never
  jumps even at 20 Hz with full depth.
* The LFO is evaluated every 8 samples and glided in between (rates are at
  most 20 Hz), which keeps the cost low.
* Feedback loops pass through a soft clip (modern: higher headroom, vintage:
  lower), so feedback at plus or minus 100 % stays bounded.
* Vintage noise is about -74 dBFS and follows an envelope of the input:
  silence in gives exactly silence out.
* Low Keep glides (about 30 ms, in octaves) and its split is a direct form
  I section (`crates/niruaudio/src/engines/modfx/filter.rs`, the kit's design), and the Tone filter's
  coefficients ramp across each 32 sample update. Before 0.6 a jump of Low
  Keep from 120 to 20 Hz measured 0.0015 in the second difference of a
  150 Hz tone through Lush Chorus and a Tone move from +10 to -30 0.0027
  (the new values every 32 samples were steps); now 0.0001 and 0.0002, the
  level of the tone itself.

## Modes and what Order (Voices / Stages) does

| Mode | Order I / II / III | Notes |
| --- | --- | --- |
| Chorus | 1 / 2 / 3 voices per side | Base delay 4 to 24 ms (Center), sweep up to 4 ms, Feedback into voice 1 |
| Ensemble | 3 phase / 3 phase + shimmer / 6 phase | String-ensemble style: three taps 120 degrees apart, slow LFO plus a fast vibrato layer |
| Flanger | Classic / Through zero / Twin | Center 0.25 to 8 ms, exponential sweep. Negative feedback also inverts the wet polarity. Through zero sweeps around a fixed 3 ms reference (the dry path is delayed by the same 3 ms in that setting only; it is not reported as latency) |
| Phaser | 4 / 8 / 12 stages | First-order all-pass chain, center 80 Hz to 2.5 kHz, 2.6 octave sweep. Vintage staggers the stage frequencies (photocell style); Throb shape gives the lamp throb |
| Vibrato | Narrow / Medium / Wide | Pure pitch modulation (1.5, 3.5, 7 ms sweep) |
| Tremolo | Amplitude / Harmonic / Pan | Harmonic splits at 650 Hz and moves the bands against each other |
| Rotary | Slow / Fast / Brake | Mono in, horn and drum split at 800 Hz, Doppler and amplitude per mic, horn ramps in about a second, drum in several. Spread sets the mic angle. Rate and Sync are not used |
| Ring | Sine / Square / Bell carrier | Carrier = Rate x 100 Hz (1 Hz to 2 kHz, shown on the display). Feedback sweeps the carrier plus or minus one octave with a slow 0.17 Hz sine. Sync and Shape are not used |
| Drift | Wow / Wow + flutter / Warped stereo | Slow, deep, seasick tape pitch drift: the LFO shape plus a slow random wander, 6 to 16 ms swing; Warped uses independent random for left and right |
| Sweep | Sharp / Soft / Glide | A filter moved by its own modulator (see below). Order sets the smoothing of the movement (none, 0.35 or 0.7 of NIRUSYNTH's Smooth); an Order change does not crossfade |

## Sweep mode (added after 0.7.1)

An auto-filter: `crates/niruaudio/src/engines/modfx/sweep.rs` mirrors NIRUSYNTH's `sweep.rs` (copied, not
shared) with the changes an effect needs. The shared controls map onto it:

* **Rate / Sync**: the speed. Synced, the rate is one cycle, or one step for
  the step shapes (Steps 8 at 1/16 repeats every half bar).
* **Center and Depth**: the range. Center puts the middle between 40 Hz
  and 10 kHz (50 % is 640 Hz), Depth spans up to 8 octaves (100 %: plus and
  minus 4 octaves). Depth 0 is still exactly transparent (the 12 % fade).
* **Feedback**: resonance (its size; the sign is ignored). The resonance
  fades out below 80 Hz, so a sub-bass peak never rumbles on.
* **Spread**: the right channel's lead, 0 to 180 degrees.
* **Tone, Character, Drive, Low Keep, Mix, Output** work as in every mode.

Its own parameters (they do nothing in the other modes, the editor shows
them in a "Sweep mode" row at the bottom):

* **Sweep Type**: Ladder 24, Low 12, Band, High, Notch, Phaser, Vowel.
* **Sweep Shape**: Sine, Triangle, Saw Up, Saw Down, Square, Steps 4,
  Steps 8, Steps 16, Gate 3-3-2, S&H, Smooth, Hold (Hold, NIRUFX only,
  parks the filter at the centre for a pure envelope filter).
* **Trigger**: Song locks the cycle to the song position while the host
  plays (and Sync is on) and runs free otherwise; Input restarts the cycle
  on transients (a fast and a slow envelope follower, at least 6 dB over
  the slow one, above about -40 dBFS, at most one restart per 60 ms).
* **Envelope**: the input level moves the filter, plus or minus 5 octaves
  at full level (about -50 dBFS does nothing, -6 dBFS is full): auto-wah.

Click safety: the filter frequency moves at most 1600 octaves a second
(400 for Phaser and Vowel, which ring when they leap) through a 0.5 ms
slew (more with Soft and Glide); the envelope offset is limited the same
way. A Sweep Type change crossfades the two banks like a mode change (each
bank has its own filter, the clock and position carry over). Measured:
square, gate, S&H and step jumps at a 32nd note at 180 BPM step at most
1.46 times what a slow sweep of the same filter does on a held 220 Hz tone
(a real click would be over 30 times).

Stability: the ladder stays below self-oscillation (k up to 3.8), the
SVFs are trapezoidal, the phaser feedback is under 0.9 through a
saturator, every cutoff is clamped to 0.45 of the sample rate. Tested at
full resonance, Drive and Envelope with every type at 44.1 to 192 kHz:
finite, bounded, and silent again within half a second.

## Parameters (append only, ids are positions)

0 Mode, 1 Rate (0.01 to 20 Hz, skewed), 2 Sync (Off, 8 bars to 1/32 with
dotted and triplet values), 3 Depth, 4 Feedback (plus or minus), 5 Order
("Voices / Stages", I/II/III), 6 Shape (Sine, Triangle, Square, Saw, Random,
Throb), 7 Spread (right channel LFO offset 0 to 180 degrees), 8 Center,
9 Tone (minus: low-pass down to 900 Hz, plus: high-pass up to 1.2 kHz; exact
bypass at 0), 10 Character (Modern, Vintage), 11 Drive (saturation into the
effect), 12 Low Keep (20 to 500 Hz, the band below stays dry; 20 is off),
13 Mix, 14 Output. Added after 0.7.1 (Sweep mode only): 15 Sweep Type, 16 Sweep
Shape, 17 Trigger (Song, Input), 18 Envelope (plus or minus 100 %). Their
defaults (Ladder 24, Sine, Song, 0) change nothing in the other modes, and
Sweep is the last mode, so saved states and presets load unchanged.

Sync uses `transport.bpm()`; while the host plays and gives a song position,
the LFO phase locks to it (the first lock after a reset jumps, later
corrections glide over about 50 ms, tested to within 1 % of a cycle).

## Presets (44, level-matched within 1 dB on a music-like test signal)

Init; Lush Chorus, 80s Shimmer; Dark Ensemble Strings; Jet Flanger,
Through-Zero Swoosh, Metallic Doom Flange; Slow Phase 12, Funeral Phaser
(synced, 2 bars), Psychedelic Throb; Vibrato Ghost; Seasick Drift; Pulse
Tremolo, Ritual Tremolo (synced, quarter note, harmonic); Rotary Slow,
Rotary Fast; Ring Mod Bells, Industrial Ring. Added in 0.6: Goth Bass
Chorus (the low end stays dry below 180 Hz), Ritual Pad Phaser (12
stages on a random LFO, wide), Cold Wave Ensemble, Undertow Vibrato, Tape
Warble Noir (Drift), Rusted Jet (flanger at 92 % feedback), Tribal Pan
(synced eighth-note auto-pan) and Gong Ring (a 55 Hz carrier blended
under the dry). Added after 0.7.1, category Sweep (all with tags): Synced Pad
Sweep (1 bar ladder), Drone Gate 16ths, Dotted Eighth Pulse (guitar), Doom
Half-Note Swell (guitar bus, Low Keep 90 Hz), Berlin Step Filter (Steps 8
in sixteenths), Sample And Hold Drums, Auto-Wah Bass (Hold plus Envelope),
Choir Phase Sweep, Vowel Ghost, Industrial Chop (driven band-pass steps),
Four Bar Build (low-pass opening for transitions), Tresillo Gate, Noir Smoke
Wah, Pagan Drum Trigger (Input trigger), Cold Notch Drift (180 degrees),
Synthwave High Rise, Death Industrial Grinder and Dark Ambient Breath (8
bars, a little Envelope). Sweep presets run cycles up to 8 bars, so their
level is measured over 16 seconds (whole cycles at 120 BPM) instead of the
first second; the other presets are measured as before.

A test switches from every preset to the next with a tone playing and
checks that the switch adds no click (at most twice what the two settings
make on their own; worst 1.7). The exception is a Flanger change from
Classic to Through zero: its dry path moves by 3 ms under the 40 ms
crossfade and the new delay slews into place, which measures up to about
4 times (a short swish, allowed up to 5).

## Editor

820 x 586. Mode as one Switch row across the top (ten short labels fit),
the LFO display on the left, big Rate, Depth and Mix knobs on the right,
a row of eight small knobs (Sync, Feedback, Center, Spread, Tone, Drive,
Low Keep, Output), then Switches for Order, Character and Shape, and at the bottom a "Sweep
mode" row: the Sweep Type switch, a Sweep Shape knob, the Trigger switch
and an Envelope knob (the kit has no conditional sections; their hover
help starts with "Sweep").

The display (`Widget::Display` id 0) shows the mode, what Order means in it,
the rate (Hz, note value at the tempo, carrier or horn speed), the LFO
waveform with a filled left and a ring right phase marker, and a mode hint:
phaser notch positions or the flanger comb on a 20 Hz to 20 kHz axis, the
sweep's range and both channels' filter frequency on the same axis (with
type, trigger and envelope), voice
delay positions (0 to 40 ms) for chorus, ensemble, vibrato and drift, gain
bars for tremolo, spinning rotors for rotary and the carrier for ring.
In Sweep mode the waveform is one cycle of the sweep shape (low at the
bottom, high at the top) and the title gives the rate per step for the
step shapes. The audio thread publishes phases, rates, rotor angles and the
sweep's two filter frequencies in 11 scope slots;
`display_look` hashes the parameter generation and the phases quantised to
about a pixel, so the display redraws only when something visibly moves.

## Cost (one core, 48 kHz stereo, release build)

Measured by `cost_is_low` with the heaviest settings per mode (Order III,
Vintage, Drive, Random shape, Low Keep on), best of 8 runs on a shared,
loaded build machine:

| Mode | Cost |
| --- | --- |
| Chorus | 0.7 to 1.0 % |
| Ensemble | 1.0 to 1.3 % |
| Flanger | 0.7 to 1.0 % |
| Phaser | 0.9 to 1.1 % |
| Vibrato | 0.5 to 0.7 % |
| Tremolo | 0.4 to 0.6 % |
| Rotary | 0.9 to 1.1 % |
| Ring | 0.6 to 0.7 % |
| Drift | 0.5 to 0.7 % |
| Sweep | 1.2 % (Vowel, S&H, Envelope, Input trigger) |

During a 40 ms mode crossfade both banks run (about twice the cost).

## Latency and tail

Latency 0. Tail reported as 1.5 s (feedback flanger and phaser ring out).

## Tests (`cargo test -p nirufx --release`)

Presets parse with known keys, start with a comment, sound different and are
level-matched; the editor uses every parameter; silence in gives silence out
in every mode and order; Depth 0 is transparent in every mode; tremolo
modulates at the set rate (envelope period, three rates and shapes);
harmonic tremolo moves the bands in opposition; synced rate follows the
tempo and locks to the song position; flanger and phaser notches are deep
(over 15 dB) and move; extremes stay finite and bounded at 44.1 to 192 kHz;
full feedback stays bounded; mode, order and shape changes do not click;
rotary ramps between speeds; ring modulation produces the sum and
difference frequencies; Spread puts the right channel in antiphase; the
cost per mode; Sweep locks to the song position (phase error under 0.001
of a cycle, step patterns too) and follows the tempo when stopped, step
jumps do not click, full resonance is stable and rings out at 44.1 to 192
kHz, the Input trigger restarts once per hit, the Envelope opens the
filter. Tests run one at a time so the cost measurement is not
disturbed.

## Unfinished and kit requests

* The snap tool picks a preset with `NIRUAUDIO_SNAP_PRESET=N`.
* Rate and Sync are not used in Rotary mode, Shape and Sync not in Ring
  (the display says what applies).
* Sync has no 1/2 D or 1/16 D (NIRUSYNTH's sweep has them); the list is
  append only and shared by every mode.
* The Classic to Through zero crossfade could be softer (fade the dry
  delay separately, longer); not done in 0.6.
