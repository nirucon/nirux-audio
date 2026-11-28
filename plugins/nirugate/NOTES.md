# NIRUGATE: notes

NIRUGATE ("GATE AND TRANSIENTS") is three dynamics tools in one plugin: a
gate and expander with a filtered key and an optional sidechain, a level
independent transient shaper, and a ducker that can follow a sidechain,
follow the input itself, or pump in time with the host tempo. It is made
for tight industrial and death industrial drums, doom guitars and pumping
dark ambient, and works on any material. CLAP and VST3 (a sidechain input
needs them; there is no LV2 build).

## Signal flow

```
in ──┬──────────── look-ahead delay ── gate ── transient ── ducker ──┬─ mix ── output ── clip guard
     │                                  ^                    ^       │
     └─ key (input or sidechain) ─ HP ─ LP     key or self ─ HP ─ LP (or the pump curve)
```

- Every stage is a gain applied to the delayed signal, so silence in gives
  silence out and the stereo image never moves (one gain for both sides).
- The detectors read the undelayed signal. With look-ahead the gate opens
  before the hit arrives, and the ducker turns down before the kick.
- Mix blends the delayed dry signal with the processed one, so they never
  comb. Output and Mix are smoothed (15 ms).

## Gate and expander

- Detector: the key (mono sum) through the key high-pass and low-pass (12
  dB/oct each, skipped when Off), then a peak follower that holds each
  peak for 12.5 ms (renewed by any peak within 1.5 dB of it) and then
  decays in 8 ms. The hold is new in 0.6 and a bug fix: before, the
  follower decayed between the peaks of a low note (13.6 dB between the
  peaks of a 40 Hz tone), so a bass or down-tuned guitar near the
  threshold made the gate flap at twice the note with a short Hold, and
  a keyed or self ducker ripple. Measured on E1 (41.2 Hz) 1 dB over the
  threshold, Hold 0, Release 20 ms: the gain dipped to -2.1 dB twice a
  cycle (sidebands at -24 dB) and now stays at 0 dB (-48 dB, the
  measurement's floor); a self ducker on the same note: -16 dB of
  ripple products before, -48 dB now. The gate and the ducker now let go
  up to 12.5 ms later than before on a falling key (under Hold and
  Release, which are usually longer). The ducker's key uses the same
  follower.
- Gate mode: opens when the key passes Threshold; closes only when it falls
  below Threshold minus Hysteresis and Hold has run out. A key that stays
  inside the band neither opens a closed gate nor closes an open one.
  Attack and Release are the times of the gain's movement, and Range is how
  far it closes (80 dB means fully shut).
- Exp 1:2 and Exp 1:4: below Threshold the gain falls 1 or 3 dB for every
  dB the key falls, down to Range. Hold keeps it open after the key drops;
  Hysteresis is not used.
- Look-ahead: Off, 1, 3, 5 or 10 ms. The latency is reported to the host
  exactly (the delay in samples, rounded at the sample rate). A change is
  applied when the host restarts the plugin (`needs_restart`), so the
  compensated latency is always true. The delay has room for 10 ms from the
  start, so a reset never allocates.
- Key source: Internal (this track) or Sidechain. When the host gives no
  sidechain, Sidechain falls back to Internal, and the display says
  "NO SIDECHAIN: INTERNAL".
- Listen: plays the filtered key (through the same delay, so the latency
  stays the same) to tune the key filters.

## Transient shaper

Three envelopes of the delayed signal (stereo linked by the larger side):

- a, the level: 0.2 ms attack, release 120 ms (Speed 0 %) to 25 ms (100 %).
- b follows a with a slow attack (30 ms to 4 ms) and drops with it at once.
  The ratio a/b is large just after each onset: the attack.
- c follows a up at once and falls slowly (4 times a's release). The ratio
  c/a is large while a hit decays: the sustain.

The ratios are taken in dB and scaled so 9 dB is full effect, so the shaper
depends on the shape of the sound and not on its level (a test runs the
same drums at -6 and -30 dBFS and gets the same change within 0.5 dB). The
sustain fades out below about -60 dBFS so the noise floor is not raised.
Measured on decaying hits: Attack +12 dB raises the first 6 ms by 12 dB and
leaves the tail alone; Sustain +12 dB raises the tail (60 to 200 ms) by about
8 dB and the first 6 ms by about 1 dB.

Clip guard is a soft ceiling on the output: unity below -1 dBFS, a tanh knee
above that never passes 0 dBFS. It sits with the shaper because big attack
boosts are what it is for.

## Ducker and pump

- Key: ducks this track from the sidechain (through the same key filter, so
  a low-pass picks out the kick). Without a sidechain it follows the input.
- Self: ducks from the input itself, an envelope follower: loud passages
  dip and come back, for choppy, breathing effects.
- In both, the amount rises over a 6 dB knee above Duck threshold and moves
  with Duck attack, Duck hold and Duck release; the gain is -Depth times it.
- Pump: no sidechain needed. A volume curve per note value (1/2, 1/4, 1/8,
  1/16, 1/4T, 1/8T) at the host tempo: down by Depth over Duck attack,
  held for Duck hold, then back over Duck release (cut to fit the period)
  along a curve set by Shape (low swells back slowly, high snaps back). With
  a playing host the position follows the song position, so beat one is
  always the deepest point; without one it runs free at the host tempo (120
  BPM when the host says nothing). A 0.3 ms smoother removes clicks.

## Display

The last 3.2 seconds on one dB scale (+12 to -84): the input as a shaded
area, the key level as a line, the threshold (and the close level of the
hysteresis, dashed) and the applied gain (gate, shaper and ducker) as the
bold line, which sits at 0 dB when nothing happens. At the top: gate state,
the key in use, the pump rate and tempo, the look-ahead. The gate and
ducker reduction also goes to the GR lamps (`Shared::meters.reduction`).

## Routing a sidechain in REAPER

NIRUGATE has a second stereo input, the sidechain, on channels 3 and 4.

1. On the track with NIRUGATE (for example the bass), open the track's
   routing (the ROUTE button) and set the track channels to 4.
2. On the key track (for example the kick), add a send to the bass track:
   in the kick's routing window, "Add new send", pick the bass track, and
   set the send's audio from channels 1/2 to channels 3/4 of the
   destination.
3. In NIRUGATE's plugin window, click the "2 in 2 out" (pin connector)
   button and check that inputs 3 and 4 of the track feed the plugin's
   sidechain pins (REAPER usually does this by itself for CLAP and VST3
   sidechains).
4. Set Duck mode to Key (or Key source to Sidechain for the gate). The
   display shows "KEY SIDECHAIN" when the sidechain arrives, and
   "NO SIDECHAIN: INTERNAL" when it does not.

The send can be pre-fader, so muting the kick in the mix still ducks the
bass. In other hosts, route a track to the plugin's sidechain bus (Bitwig:
the sidechain selector in the device header; Ardour: the plugin's pin
configuration, add a sidechain input).

## Presets

Init; Drums: Tight Industrial Kick, Snare Gate, Industrial Gated Snare
(0.6: crack and room pushed up by the shaper, cut dead after 90 ms), Tom
Cleaner, Gated Reverb Tail (keyed from a snare on the sidechain, falls back
to the reverb itself); Gate: Doom Guitar Gate, Death Metal Chug Gate (0.6:
shut between palm-muted stabs, 5 ms look-ahead), Noise Gate Vocal (1:4
expander), Growl Vocal Gate (0.6: a gentler 1:4 expander for growls and
screams); Transients: Punch Up, Soften Drums, Sustain Swell, Metal Hit
Choke (0.6: harder strike, ring choked, for scrap metal); Duck and pump:
Sidechain Duck (bass under kick), Kick Breathes Drone (0.6: a gentle,
slow dip of a drone under the kick), Pad Pump 1/4, Drone Breath 1/2 (0.6:
one slow, deep breath per half note), Pump 1/8 Triplet, Choppy Gate (1/16
chop, tremolo-like).

## Cost

About 0.7 % of one core at 48 kHz stereo with every stage on (gate with
look-ahead and both key filters, expander, shaper, keyed ducker), measured
in `cost_is_low` (the test fails above 1.5 %). The display frame takes
about 0.4 to 0.6 ms (snap, busy machine up to 0.9 ms).

## Tests (`cargo test -p nirugate --release`)

Silence in gives silence out for every preset; gate opens and closes at the
threshold with hysteresis and hold; a low note near the threshold does not
make the gate chatter or a self ducker ripple (measured against the old
detector); expander ratios; look-ahead latency
equals the measured impulse delay at 44.1 to 192 kHz and a change applies
on reset; look-ahead lets the start of a hit through; the key filter
changes detection; sidechain keying (feeding `Context::sidechain`) and the
fallback to internal; key listen; the transient shaper's attack and
sustain changes and their level independence; clip guard; ducking while
the key is present and recovery; self ducking; the pump follows the host
tempo (120, 90, 140 BPM, 1/4 and 1/8T) and runs free without a playing
host; stability with extreme settings at every rate; presets differ and
parse; every parameter has help and is in the editor without overlaps; the
scope and reduction are filled; cost.

