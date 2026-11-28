# NIRUFX notes

NIRUFX ("MODULATION") puts the whole chorus, flanger and phaser family in one
plugin with a mode switch: Chorus, Ensemble, Flanger, Phaser, Vibrato,
Tremolo, Rotary, Ring and Drift. Every mode has a vintage character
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
  I section (`src/filter.rs`, the kit's design), and the Tone filter's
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

## Parameters (append only, ids are positions)

0 Mode, 1 Rate (0.01 to 20 Hz, skewed), 2 Sync (Off, 8 bars to 1/32 with
dotted and triplet values), 3 Depth, 4 Feedback (plus or minus), 5 Order
("Voices / Stages", I/II/III), 6 Shape (Sine, Triangle, Square, Saw, Random,
Throb), 7 Spread (right channel LFO offset 0 to 180 degrees), 8 Center,
9 Tone (minus: low-pass down to 900 Hz, plus: high-pass up to 1.2 kHz; exact
bypass at 0), 10 Character (Modern, Vintage), 11 Drive (saturation into the
effect), 12 Low Keep (20 to 500 Hz, the band below stays dry; 20 is off),
13 Mix, 14 Output.

Sync uses `transport.bpm()`; while the host plays and gives a song position,
the LFO phase locks to it (the first lock after a reset jumps, later
corrections glide over about 50 ms, tested to within 1 % of a cycle).

## Presets (26, level-matched within 1 dB on a music-like test signal)

Init; Lush Chorus, 80s Shimmer; Dark Ensemble Strings; Jet Flanger,
Through-Zero Swoosh, Metallic Doom Flange; Slow Phase 12, Funeral Phaser
(synced, 2 bars), Psychedelic Throb; Vibrato Ghost; Seasick Drift; Pulse
Tremolo, Ritual Tremolo (synced, quarter note, harmonic); Rotary Slow,
Rotary Fast; Ring Mod Bells, Industrial Ring. Added in 0.6: Goth Bass
Chorus (the low end stays dry below 180 Hz), Ritual Pad Phaser (12
stages on a random LFO, wide), Cold Wave Ensemble, Undertow Vibrato, Tape
Warble Noir (Drift), Rusted Jet (flanger at 92 % feedback), Tribal Pan
(synced eighth-note auto-pan) and Gong Ring (a 55 Hz carrier blended
under the dry).

A test switches from every preset to the next with a tone playing and
checks that the switch adds no click (at most twice what the two settings
make on their own; worst 1.7). The exception is a Flanger change from
Classic to Through zero: its dry path moves by 3 ms under the 40 ms
crossfade and the new delay slews into place, which measures up to about
4 times (a short swish, allowed up to 5).

## Editor

820 x 480. Mode as one Switch row across the top (nine short labels fit),
the LFO display on the left, big Rate, Depth and Mix knobs on the right,
a row of eight small knobs (Sync, Feedback, Center, Spread, Tone, Drive,
Low Keep, Output), then Switches for Order, Character and Shape.

The display (`Widget::Display` id 0) shows the mode, what Order means in it,
the rate (Hz, note value at the tempo, carrier or horn speed), the LFO
waveform with a filled left and a ring right phase marker, and a mode hint:
phaser notch positions or the flanger comb on a 20 Hz to 20 kHz axis, voice
delay positions (0 to 40 ms) for chorus, ensemble, vibrato and drift, gain
bars for tremolo, spinning rotors for rotary and the carrier for ring.
The audio thread publishes phases, rates and rotor angles in 9 scope slots;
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
cost per mode. Tests run one at a time so the cost measurement is not
disturbed.

## Unfinished and kit requests

* The snap tool picks a preset with `NIRUAUDIO_SNAP_PRESET=N`.
* Rate and Sync are not used in Rotary mode, Shape and Sync not in Ring
  (the display says what applies).
* The Classic to Through zero crossfade could be softer (fade the dry
  delay separately, longer); not done in 0.6.
