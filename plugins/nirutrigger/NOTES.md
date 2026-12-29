# NIRUTRIGGER notes

NIRUTRIGGER is a drum and percussion trigger: it finds the hits in a
track and layers (or replaces) them with samples or synthesized layers,
sample exact. Up to eight slots, each with its own source, mode, level,
pan, pitch, decay, tone and output. A CLAP, VST3 and LV2 effect with a
sidechain key input and eight extra stereo outputs (one per slot). Editor
980 x 700 logical pixels. Latency: the LOOKAHEAD (0, 3, 5 (default), 10
or 30 ms), reported to the host.

The same detector, classifier and voices run in two forms: streaming in
the plugin, and offline over a whole track in `nirutrigger::api`, which
NIRUDAW's TRIGGER dialog and `nirudaw trigger` use. The offline path is
sample exact whatever the LOOKAHEAD is; a plugin with 10 ms of
look-ahead renders the same hits within -38 dB of it (tested).

## Architecture

| File | Contents |
| --- | --- |
| `src/api.rs` | The shared API: `Setup` (the plugin's whole state as plain values), `detect`, `Classifier`, `Slot`, `render`, `to_midi`, the hit view's drawing, re-exports. Only grows |
| `src/detect.rs` | The detector: bleed filters, the two envelopes, the attack band, the confirm step (sub-sample onset, the key's veto, the guards), streaming (`Detector`) and whole-track (`detect`) |
| `src/features.rs` | A hit's features over its first 25 ms: six band levels, centroid, decay, pitch (YIN), level |
| `src/classify.rs` | LEARN (nearest class mean on scaled features) and AUTO (k-means++ with fixed seeds), confidence, words for the plugin state |
| `src/synth.rs` | The SYNTH layers: SUB, NOISE, TOM TONE, CLICK, BOOM |
| `src/samples.rs` | Sources: a file, a folder (velocity layers and round robins), an SFZ piece, a NIRUDRUMS kit piece, the libraries; resampling |
| `src/slot.rs` | `Slot`, `Source`, `Mode`, the velocity curve, `Mix` |
| `src/voice.rs` | Voices and banks (round robin, stealing with a 3 ms fade), the slot bus (tilt, level, pan), the REPLACE duck, the room, PHASE ALIGN's correlation |
| `src/render.rs` | The offline render: every hit, every slot, the duck, the room, PHASE ALIGN |
| `src/midi.rs` | MIDI notes per slot (General MIDI keys from the slot names) and a standard MIDI file |
| `src/engine.rs` | The real-time engine: the detector, the look-ahead delay, voices scheduled at the hit plus the look-ahead, the duck, the outputs, the editor's history |
| `src/loader.rs` | Loads sample sources on a thread of its own and hands them to the audio thread without freeing anything there |
| `src/params.rs` | The parameter table (15 global rows, then 18 per slot; append only) |
| `src/layout.rs`, `src/ui.rs`, `src/view.rs` | The editor: SIMPLE and ADVANCED pages per slot, the hit view, the pads, the slot bar, the learn bar |
| `src/testkit.rs` | Synthetic drums with known hit times, bleed and noise (tests, examples, the listening set) |
| `src/tests.rs` | The tests (see below) |
| `examples/shots.rs` | Editor pictures with real hits in the view (offscreen) |
| `examples/listen.rs` | The listening set |
| `examples/snap.rs` | The suite's standard editor picture |

## Detection

The detector listens to the mono sum through the bleed filters (BLEED HP
and BLEED LP act on the detector only, never on the sound). Three things
follow it:

- **The level** (a peak held 15 ms, then falling slowly) and a
  **reference** that falls with it at once and rises in about 8 ms, so
  it rides on the ring of the last hit, on noise and on bleed. A hit
  starts when the level passes the THRESHOLD and rises over the
  reference by what SENSITIVITY sets (6 dB at 0 %, 3.75 dB at 50 %, 1.5
  dB at 100 %). The threshold the editor draws is the larger of the two.
- **The attack band**: the first difference of the signal (scaled to
  keep 3 kHz at its level), with the same two envelopes. A stick, a
  beater or a hand is a burst of highs that the ring of the last hit
  (low and tonal) hardly has, so a soft stroke right after a loud one,
  which barely lifts the level, still rises clearly here. It counts with
  3 dB more rise and only when it is at least -26 dB of the level (never
  the noise floor's flicker under a ring).
- **The confirm step**, 6 ms after the start (or later with FLAM GUARD):
  the unfiltered peak, then the onset. When the level rose clearly, the
  onset is where it first passes 20 % of the peak (and 1.5 times what
  rang before), interpolated between samples; when it did not (a soft
  stroke on a loud ring), where the attack band does the same. The
  RETRIGGER guard then holds off new hits. FLAM GUARD moves the hit to a
  louder stroke after a dip within its time.

The **sidechain key** (SIDECHAIN KEY on, a key on the sidechain input)
drops a hit when the key's attack around the onset (1 ms before to 2 ms
after) is harder than this track's by more than KEY MARGIN (default 12
dB). It compares attacks, not levels: the ring of this track's last hit
does not hide snare bleed on top of it, and a real tom stroke is loudest
in its own mic even when the snare plays with it. A vetoed hit does not
start the retrigger guard, so the track's own hit right after the bleed
still counts.

Velocity is absolute: 0 dBFS is 1, -48 dB is 0 (`velocity_of`). With
AUTO GAIN (each sample levelled to the same peak) and DYNAMICS at 48 dB,
a trigger peaks where the hit it follows peaked.

## Separation

Each hit's features come from its first 25 ms (`features.rs`): six band
levels relative to the total, the centroid, the decay from 5 to 10 ms
(past the stick's click) to 20 to 25 ms, the pitch (YIN at half rate,
70 to 1000 Hz, a hit with no clear pitch uses its centroid) and the
level. LEARN: click two or three hits of a sound with the slot's LEARN
armed; each slot's examples make a class. A hit goes to the nearest class
mean, the distance scaled per feature by the typical spread inside a
class (the median over the classes, so one sound that varies a lot on a
feature does not hide the others' differences there; floors per
feature), each feature's part capped (a pitch an octave off on a noisy
slap moves a hit, it does not throw it out), the level counting a fifth.
CONFIDENCE (default 10 %) sends hits whose nearest two classes are nearly
as close to no slot (drawn grey and hollow); clicking such a hit with
LEARN armed teaches it. AUTO 2, 3 or 4 sorts the hits in the view (or,
offline, the whole track) into groups with k-means++ (fixed seeds, eight
restarts), ordered by pitch, and turns SPLIT on. The classes are part of
the plugin state (data words), so a project reopens split as it was.

## Sound

Each slot plays its source on the hits it accepts (its class with SPLIT,
and under FILL only hits quieter than FILL BELOW):

- **Samples**: a file, a folder (files grouped by level into velocity
  layers 4 dB apart, round robins inside a layer), an SFZ piece (the
  `#piece` names a group label or a key) or a NIRUDRUMS kit piece
  (`kit:NAME#PIECE`). Each sample is trimmed to 1 ms before its start and
  placed so its own onset (by the detector's rule) lands on the hit's,
  to the sample's fraction. Resampled (Hermite) to the session rate.
- **SYNTH**: SUB (a sine dropping onto its pitch), NOISE (a filtered
  burst with a little body), TOM TONE (a sine and triangle that follow
  the detected pitch of each hit when FOLLOW PITCH is on), CLICK and
  BOOM (a long low sweep with rumble). Each starts at a zero crossing
  with a short raised-cosine attack.
- **Modes**: LAYER (the default) adds; REPLACE fades the original down
  before each hit it triggers on (DUCK sets the fade, a raised cosine
  ending 0.25 ms before the onset) and back up before a hit it does not
  play; FILL plays only the soft hits.
- Per slot: LEVEL, PAN, PITCH and FINE, DECAY (a fade-out to -60 dB),
  TONE (a tilt around 800 Hz), INVERT, PHASE ALIGN (each hit nudged up to
  2 ms so the lows sum with the original: correlation below 200 Hz over
  20 ms; offline always, live with the 30 ms look-ahead), ROOM (a small
  four-line room), CURVE and DYNAMICS (the velocity curve and range),
  ROUND ROBIN (in turn or random), AUTO GAIN, OUT (main, or the slot's
  own stereo output).
- MIX: 50 % is both at full level; below, the trigger comes down; above,
  the original. OUTPUT is the level after it all.

Voices: six per slot, a new hit steals the oldest with a 3 ms fade.

## Real time

The plugin delays the original by the LOOKAHEAD and schedules each voice
at the hit's onset plus the same amount, so a hit lands where it was. A
hit is confirmed 1.5 ms before it must start (or after 6 ms, whichever
is sooner), so with 3 ms the timing is exact to the sample for most
hits; with 0 ms the trigger plays as soon as a hit is confirmed (a few
ms late, for monitoring). With SPLIT, a hit needs its whole 25 ms window
before its class is known: live SPLIT, TOM TONE's pitch and PHASE ALIGN
are exact with the 30 ms look-ahead (the editor says so). Changing the
LOOKAHEAD asks the host for a restart (the latency changes).

The audio thread never allocates or frees: sample sets come from the
loader thread through a hand-off that keeps the old set until the editor
thread drops it, the history and scratch are reserved at start.

The editor reads the last four seconds from the engine: the waveform
(peak per column, in dB), the adaptive threshold, and the last 64 hits
with their slot (colour), velocity and features.

## The editor

- **Hit view**: the waveform mirrored in dB (0 to -66), the threshold
  in force (thin) and THRESHOLD (bold, drag it up or down), a marker per
  hit coloured by its slot (grey and hollow when SPLIT finds it unclear).
  Click a hit to select its slot; with LEARN armed, click hits to teach
  the selected slot.
- **Pads**: one per slot with its sound, mode and learned examples; it
  lights on each trigger. Click to select and hear it. Drop a sample or
  folder on a pad to load it.
- **SIMPLE**: SENSITIVITY and MIX, SPLIT with LEARN and AUTO, the
  selected slot's source and mode, LEVEL, PITCH, DECAY and TONE. Enough
  for "beef up my kick and snare" in under a minute: pick DOOM KICK SUB,
  turn SENSITIVITY until every kick has a marker, set MIX.
- **ADVANCED**: DETECT (threshold, retrigger, flam, bleed HP and LP, key
  margin, SIDECHAIN KEY, LOOK-AHEAD), the whole slot, MIX (mix, output,
  duck, room size, SPLIT, CONFIDENCE) and the learn bar.
- **Slot bar**: PLAY, BROWSE (a file, a folder or an SFZ; starts in the
  library), the kit piece arrows for an SFZ or kit, CLEAR.

## Libraries

BROWSE starts in `~/Music/Drum-machines` (with "NIRU Drum Samples"),
`~/Music/Samples` or the installed NIRUDRUMS kits. A source can also be
written relative to the library folders (`lib:NIRU Drum Samples/Kick 01.wav`
is looked for in each of them), so a preset
works on any machine that has the same library. Nothing from the
libraries ships with NIRUTRIGGER, and presets only name SYNTH layers or
leave the sample to choose (KICK REPLACE).

## Presets

INIT, DOOM KICK SUB, SNARE BODY, TOM TONE BOOST, HAND PERC ROOM,
CINEMATIC BOOM LAYER, KICK REPLACE (choose a sample on the pad) and
CONGA SPLIT 3 (three TOM TONE slots: AUTO 3, or LEARN each).

## For NIRUDAW

`nirutrigger::api` is the whole offline engine: `Setup::factory`,
`find_hits` (with an optional key track), `learn` and `auto_split`,
`render` (`main` is what the plugin plays, `samples` the trigger alone,
`slots[i]` each slot alone, `original` the ducked original), `to_midi`
and `to_smf` (one note per hit per playing slot, General MIDI keys from
the slot names), and `to_state` for ADD AS PLUGIN. The hit view's
drawing (`draw_view`) is shared with the dialog.

## Tests

`cargo test -p nirutrigger` (debug-optimized; about 4 s):

| Test | Result on othala |
| --- | --- |
| Detection on four synthetic tracks (24 bars: a doom kick with snare bleed, a rock snare with ghost notes and kick bleed, loose tom fills with snare bleed and the snare mic as key, congas open, slap and mute; 12 to 18 dB of dynamics, 18 ms of looseness, noise at -62 dB) | 675 hits, recall 99.4 %, 0 false triggers |
| The trigger's onset against the hit's (kick, snare, tom, slap) | worst 0.04 ms (limit 0.1) |
| Conga split after LEARN with 3 examples per class | 241 of 241 (limit 95 %); AUTO 3 groups all 241 |
| No clicks: the REPLACE duck over a steady tone (0.5, 2 and 10 ms fades) and every layer's starts and steals | under the smooth bound |
| Deterministic renders, state and preset round trips, MIDI | equal |
| The real-time engine against the offline render (64, 512 and 1000-sample blocks) | -38.7 dB |
| PHASE ALIGN live (30 ms) against offline | see the test output |
| CPU (`bench_8_slots`, release, `--ignored`): eight slots (every SYNTH layer and three sample slots, room and tone on all) on a busy tom track | 1.7 % of one othala core |

The synthetic drums (`testkit.rs`) model a skin: a strike a few dB over
the ring that follows, a broadband stick or beater click, and a new
stroke on the same skin stopping the last one's ring.

## Limits and open points

- Detection and the classes were measured on synthetic drums. Real
  recordings vary more: the threshold, the bleed filters and the key
  are there for it.
- LV2 has no sidechain key and no per-slot outputs (the suite's LV2
  wrapper has neither); CLAP and VST3 have both.
- PHASE ALIGN live works with the 30 ms look-ahead only.
- AUTO sorts only the hits in the view live (the last four seconds);
  NIRUDAW's dialog sorts the whole track.
