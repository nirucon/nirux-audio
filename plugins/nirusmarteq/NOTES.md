# NIRUSMARTEQ notes

An EQ that listens (NIRUDAW 1.20, nirux-audio 0.70). Step 1 of the plan:
LEARN, roles, styles with genre targets, own styles, AMOUNT, per-band
switches, level matched A/B, KEEP, TO NIRUEQ. Not here: step 2 (linked
groups, LEARN ALL, clash marks; the data words keep a group id, always 0)
and step 3 (dynamic bands).

## Signal path

Input, six bands in series (NIRUEQ's matched f64 sections from
`niruaudio::dsp::sos`), the level match gain, the A/B blend with the
input, the output gain. No latency, no tail. A band that is off costs
nothing; a busy band is one or two biquads per channel.

Band types: OFF, LOW CUT 12 / 24, LOW SHELF, BELL, HIGH SHELF, HIGH CUT
12 / 24. AMOUNT scales the gains and slides a low cut towards 10 Hz and
a high cut towards 22 kHz (0 % is transparent). Frequency, gain, Q and
the level match glide over about 20 ms, recomputed every 32 samples while
they move; a band switched, or changed to another type, fades out and in.

Level match: the EQ path is scaled by 1/sqrt of the power ratio the
curve makes on the learned spectrum (pink noise before LEARN), weighted
with the shape of K-weighting (a +4 dB shelf above 2 kHz, a cut below
60 Hz), every 1/6 octave, at most +-12 dB. A/B therefore compares at the
same loudness, and so does AMOUNT.

## LEARN

- The audio thread copies (L+R)/2 into a lock-free ring (AtomicU32
  slots, half a second) only while LEARN listens: one relaxed store per
  sample, nothing else. It learns the input, before the EQ.
- The learn thread (one per instance, parked when idle, woken by the
  editor) reads the ring every 40 ms into the analyser: Hann frames of
  about 5.9 Hz per bin (8192 at 48 kHz), half overlapped, power summed
  into 241 bands of 1/24 octave from 20 Hz to 20 kHz, averaged over every
  frame louder than -65 dBFS. After 15 s of signal (STOP proposes
  earlier, from 3 s) it proposes.
- The learned spectrum is stored in the data words (saved with the
  project), so the view, the level match and a new proposal for another
  ROLE or STYLE need no new listening. A new role or style proposes again
  only while the bands are still exactly the last proposal (a hash in the
  data words); bands edited by hand, a preset or KEEP end that.

## The proposal (`propose.rs`)

1. Ringing: peaks 6 dB or more over the median of the third of an octave
   around them, not lower than 30 dB under the loudest band, get a narrow
   cut (80 % of the height, 3 to 10 dB, Q 2.5 to 10 from the width) and
   are clipped from a copy of the spectrum so they do not count again.
   Tonal roles (bass, keys, synth, pad, drone, summed busses) skip this:
   their peaks are notes.
2. The copy is smoothed to about a third of an octave and lined up with
   the target by the median difference over the role's focus range: D is
   what remains (positive: too much).
3. A low cut at the role's frequency (times the style's factor) when D
   averages over 3 dB between a third of it and it (24 dB/oct above
   9 dB); a high cut for guitars when D averages over 4 dB above the
   role's high cut.
4. Humps and dips of D (smoothed over 2/3 octave) of 2 dB or more (dips
   2.5 dB) become bells (Q from the width between the half points, 0.5 to
   2.5), or shelves at the ends of the focus range. Cuts take 65 % of the
   excess up to 8 dB, boosts 50 % of the lack up to the role's cap (2.5
   to 4 dB), never where the signal is 40 dB under its loudest band (no
   boosting noise) or above the focus range.
5. The strongest win: at most six bands, at most two boosts, none within a
   third of an octave of a stronger one. Sorted low to high.

Reasons name the problem and where: "rumble below 80 Hz", "mud at
250 Hz", "boxy at 600 Hz", "honk at 1.2 kHz", "harsh at 3.1 kHz", "fizz
at 7 kHz" (guitars; "sibilance" for voices, "brittle" otherwise),
"ringing at 3.1 kHz", "dull above 8 kHz", "needs air above 10 kHz",
"thin at 100 Hz", "lacks body at 250 Hz", "lacks presence at 3 kHz".

## Targets (`targets.rs`)

Ten anchors, 31.5 Hz to 16 kHz, in dB per 1/24 octave band (pink noise is
flat). Only the shape counts. Each role has a NEUTRAL curve, a low cut
frequency, an optional high cut, a focus range, a boost cap and whether
it can ring. Each style adds a delta per role family and moves the low
cuts:

| Style | Low cuts | What it does, and why |
|---|---|---|
| NEUTRAL | x1 | The role as it sits in a balanced rock or metal mix. |
| BLACK METAL | x1.25 | Cold, thin, bright: less low body everywhere, energy at 1-4 kHz (buzzsaw guitars, shrieks with bite, clicky kicks, thin snares), fizz above 8 kHz held back rather than pushed. |
| DOOM / DEATH-DOOM | x0.8 | Heavy, warm, dark: more at 60-250 Hz (the guitar wall, growl body, deep snare, kick sub), softer top; the bass keeps its growl at 1 kHz so it reads under the guitars. |
| POST-BLACK | x1.1 | Wide and lush: thin lows like black metal, but open shimmer at 8-16 kHz instead of buzz, nothing pushed at 2-4 kHz. |
| DARK AMBIENT / DEATH INDUSTRIAL | x0.75 | Deep, dark, close: more sub and low end under everything, the top rolled away; voices and guitars keep a forward, gritty middle (distorted shouts, metal, machines). |
| AMBIENT | x1 | Open and smooth: softer at 2-4 kHz for long listening, more air above 8 kHz on voices, keys, pads and cymbals. |
| PAGAN / RITUAL | x0.85 | Organic and earthy: warm low middle (chant, acoustic instruments, drum shells), the frame drum's boom and its skin slap at 2-4 kHz, a soft top. |
| OWN | the base style's | Curves learned with SAVE STYLE. |

The numbers are reasoned from how these genres are mixed, not measured
from anyone's records. Family deltas stay within 5 dB.

## Stable ids

Roles (the `role` values, in order): vocal, scream, chant, vocal_bus,
guitar, guitar_lead, guitar_bus, acoustic, bass, kick, snare, toms,
overheads, room, drum_bus, frame_drum, keys, synth, pad, drone, texture,
mix_bus, perc, narration, bass_bus ("bus" also finds mix_bus, "tom" toms,
"percussion" perc, "spoken" narration). Styles: neutral, black_metal,
doom, post_black, dark_ambient, ambient, pagan, own. Append only.

perc, narration and bass_bus (1.20, for STRIP KITS) came after the first
list and are appended. perc is a Cymbals family curve (shakers, rattles,
jingles and bells, no ringing cuts since their peaks are the sound),
narration a Voice curve with less presence than a sung vocal, bass_bus a
Bass curve with a little more amp growl. STRIP KITS' style death_doom is
DOOM / DEATH-DOOM: the two are mixed alike (the same weight at 60-250 Hz,
the same softer top; the growl instead of a clean voice is already the
role's job), so a curve of its own would differ by less than 1 dB and
only make the list longer. "death_doom" is an alias of doom.

## Own styles

SAVE STYLE asks for a name and saves what the channel sounds like now
(the learned input through the EQ as set), smoothed to a third of an
octave and lined up at 0 dB, as the curve for the channel's role, in
`$XDG_CONFIG_HOME/nirux-audio/nirusmarteq/styles/NAME.toml` (every 1/6
octave, a role per line; another role saved under the same name is
added). Roles the style has not learned use its base style (the built-in
style of the first channel saved). A project that names an own style the
computer does not have uses NEUTRAL and says so.

## Measured (urdr, dev test profile; the gate measures release)

See the test `cpu_per_instance` for six busy bands, stereo, 48 kHz.
