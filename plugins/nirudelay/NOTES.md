# NIRUDELAY notes

NIRUDELAY ("TAPE ECHO") is a vintage echo with five modes: a single head
tape echo, an original three head tape echo, a bucket brigade (BBD) line,
a clean digital delay and a reverse delay. It is built for doom, dark
ambient, death industrial and ritual percussion, and works as an ordinary
delay too. Zero latency.

## Signal flow

```text
in -> stereo routing (Mono, Stereo, Ping-pong, Wide)
   -> + feedback (crossed L/R in Ping-pong)
   -> drive saturation (asymmetric on tape) -> loop ceiling (bounds runaway)
   -> + hiss / bucket noise, gated by the loop level (silence stays silent)
   -> freeze blend (recirculate the tape unchanged, input muted)
   -> tape buffer
tape -> read head(s):
        Tape, Multi: gliding head (pitch glide on time changes), wow & flutter
        BBD: gliding head, chorus modulation, clock sample and hold, 2x LP
        Digital: two taps with a 50 ms crossfade on time changes
        Reverse: two overlapping triangular grains reading backwards
     -> high cut (tape: extra one pole darkening per repeat) -> low cut
     -> diffusion (4 allpasses, mixed in) -> echo
echo -> feedback, and -> ducking (input follower) -> mix -> output
```

Mode, Stereo and Heads switch with an 8 ms fade of the echoes (and of the
feedback), so switching never clicks; filters that sat idle in the old mode
(the BBD chain, or the high cut and tape tone after BBD) start from rest.
Feedback, drive, mix, output, ducking, diffusion, wow and freeze are
ramped (20 to 30 ms); low and high cut glide per 32 sample slice.

Since 0.6 the loop filters are direct form I sections (`crates/niruaudio/src/engines/echo/filter.rs` since 0.18, when the echo
moved into the kit for NIRUDAMB,
the kit's RBJ designs, so the same curves): a transposed biquad whose
coefficients move every slice left a small step each time (a sweep of
High cut from 18 kHz to 5.5 kHz measured 0.004 in the second difference of
a 150 Hz tone, 0.0002 now; Age 0.0016 to 0.0001). The diffusion allpasses
always run, so raising Diffusion never replays an old buffer (0.0013 to
0.0001).

## Parameters (append only)

| # | Key | Range | Notes |
| --- | --- | --- | --- |
| 0 | mode | Tape, Multi, BBD, Digital, Reverse | |
| 1 | time | 1 to 2000 ms | Ignored when Sync is not Off |
| 2 | sync | Off, 1/1 to 1/16 with dotted (D) and triplet (T) | Uses the host tempo (120 when unknown), clamped to 2 s |
| 3 | feedback | 0 to 120 % | Past 100 % the loop self-oscillates, bounded by the saturation |
| 4 | heads | 1, 2, 3, 1+2, 1+3, 2+3, 1+2+3 | Multi only. Heads at 1/3, 2/3 and 1 of Time |
| 5 | stereo | Mono, Stereo, Ping-pong, Wide | Wide: right side 6 % longer, opposite wow |
| 6 | wow | 0 to 100 % | Tape: wow, flutter and drift relative to the time. BBD and Digital: chorus style modulation. Reverse: none |
| 7 | age | 0 to 100 % | Lowers the high cut (to 28 %), adds gated hiss (tape) or more bucket noise (BBD), more flutter |
| 8 | drive | 0 to 100 % | Saturation in the loop (-6 to +18 dB into the curve) |
| 9 | low_cut | 20 to 1000 Hz | In the loop, 12 dB/oct |
| 10 | high_cut | 800 to 18000 Hz | In the loop; BBD also has its clock dependent filter |
| 11 | diffusion | 0 to 100 % | Smears each repeat toward a wash |
| 12 | ducking | 0 to 100 % | Lowers the echoes while the input plays |
| 13 | freeze | Off, On | Holds the loop forever |
| 14 | mix | 0 to 100 % | Dry at full level up to 50 %, wet at full level from 50 % |
| 15 | output | -18 to +18 dB | |

Multi-head: the three heads are evenly spaced on the tape path; output is
the sum of the active heads scaled by 1/sqrt(n) and the feedback takes the
same sum scaled again (1/n in all), so Feedback below 100 % is always
stable. Freeze in Multi recirculates the longest active head.

BBD: the clock of a 4096 stage line follows the delay time
(fclk = 2048 / time), so long delays are darker and grittier: the read is
sampled and held at the clock rate after a half clock low pass, then two
low passes at 0.42 fclk (or the high cut). Bucket noise "breathes" with
the signal like a compander.

## Presets

Init (Start); Slapback, Quarter Note Tape, Dotted Eighth (Classic Tape);
Space Echo Swirl, Haunted Heads, Runaway Oscillation (Multi-Head);
BBD Murk, Rusty Chorus Echo (Bucket Brigade); Doom Riff Echo (Doom and
Sludge); Funeral Bells, Ambient Wash, Frozen Loop, Reverse Ghosts (Dark
Ambient); Ritual Drum Echo (Ritual Percussion); Industrial Feedback (Death
Industrial); Clean Digital (Digital). Added in 0.6: Tape Echo Chants and
Death Vocal Throw (Vocals), Dub of the Dead (Dub), Ping-Pong Catacomb,
Reverse Prayer and Tape Loop Decay (Dark Ambient), Post-Punk Ghost (Goth
and Post-Punk), Smoke Room Slap (Classic Tape), Machine Room Echo (Death
Industrial). Industrial Feedback and Runaway Oscillation were trimmed
louder to sit within 3 dB of the input like the rest. Frozen Loop is not frozen on load (a
frozen empty loop would be silent): it is a 97 % feedback, 1.8 s loop and
the comment says to press Freeze.

`cargo test -p nirudelay --release preset_report -- --ignored --nocapture`
prints each preset's echo level at 0.25 to 1 s, 2 to 3 s and 5 to 6 s after
a pink burst, and a brightness figure; presets were tuned with it (for
example Runaway Oscillation settles near -30 dBFS RMS, Ambient Wash is
still at -40 dB after 5 s, Slapback is gone after 1 s).

A test measures every preset (level on a steady phrase, which must stay
within 4 dB of the input, measured -3.2 to +1.7 dB; echo level at 0.25 to
1 s, 2 to 3 s and 5 to 6 s, brightness and stereo spread) and asserts no
two measure within 1.5 dB of each other on all of them. Another switches
from every preset to the next with a tone playing and checks that the
switch adds no click (worst 1.3 times what the settings make alone; up to
9 times before 0.6).

## Measurements

- CPU (release, 48 kHz stereo, one core of the build host, from
  `cost_is_low`): Tape 0.46 %, Multi with diffusion 0.83 %, BBD 0.55 %,
  Digital 0.38 %, Reverse 0.50 %. 0.6 against 0.5.1 in one binary (A/B,
  same load): Tape 0.42 to 0.54 %, Multi diffused 0.71 to 0.73 %, BBD 0.33
  to 0.42 %, Digital 0.30 to 0.43 % (the always running allpasses and the
  direct form filters).
- Editor: a moving frame takes about 0.15 to 0.2 ms.
- Latency: 0.
- Tail: the time until the repeats fall about 80 dB (from Feedback and
  the delay time, plus diffusion and a margin), capped; `u32::MAX` when
  Freeze is on or Feedback is 100 % or more. `self_noise` is true in the
  same two cases. Hiss and bucket noise are gated by the loop level, so
  silence in gives exact silence out otherwise.
- Memory: a tape buffer of the next power of two above 4.4 s per channel
  (1 MB per channel at 48 kHz, 4 MB at 192 kHz) plus 4 x 8192 sample
  allpasses per channel, allocated in `new`.

## Tests

Silence in gives silence out (all modes and stereo modes, high feedback
and age); the echo arrives at the set time (Digital within one sample, at
unity level) and at the synced time for several tempos; multi-head taps
land on the heads; repeats decay by the feedback ratio; feedback 120 %
self-oscillates but stays bounded in every mode; finite at 44.1 to 192 kHz
with extreme settings; Freeze holds and releases; Digital time changes
crossfade without clicks or pitch change; Tape time changes glide the
pitch and settle; ping-pong alternates sides; ducking works; reverse
plays backwards; every preset parses with known keys, is stable and
audible; the editor uses every parameter; the tail is honest; cost.

## Unfinished and kit wishes

- Heads only matter in Multi mode; the knob stays visible in other modes.
- Age does not add noise in Digital and Reverse (only bandwidth loss).
- The display does not know the host tempo until audio has run (it then
  reads it from a scope slot); before that it assumes 120 BPM.
- The kit's `Biquad` is a transposed form; a direct form (or an SVF) in
  the kit would let NIRUTAPE and NIRUDELAY drop their copies.
