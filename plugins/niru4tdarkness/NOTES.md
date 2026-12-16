# NIRU 4T DARKNESS: notes

A four-track composing and sound-design instrument (CLAP, VST3 and the app
`niru4tdarkness`). This file says how it is built and what was measured.

## Signal flow

```text
MIDI -> scale lock -> routing (armed tracks with key ranges, or one MIDI
        channel per track) -> four tracks:
   source (11 kinds, 6 variants) -> low-pass filter -> FX 1 -> FX 2
   -> trim -> EQ (low shelf 120 Hz, mid bell, high shelf 6 kHz)
   -> pan and fader (mute, solo) -> track output (aux out) and the sum
                                 -> send A (reverb), send B (tape delay)
master: delay (send B; a quarter of it on into the reverb), reverb (send A)
   -> sum -> DC block -> tape machine -> glue -> master level
   -> limiter and soft knee under the ceiling -> main out
```

The tracks render in slices of at most 64 samples, cut at every MIDI
event, so notes are sample accurate.

## Engines (shared, not copied)

| Part | Engine |
| --- | --- |
| Abyss, Wavetable | NIRUSYNTH's synth (`niruaudio::engines::synth`) |
| Choir, Strings, Muted Brass | NIRUSOUNDSCAPES' ensemble, dry |
| Felt Piano, Vibraphone | NIRUKEYS' modelled pianos and tines (`engines::keys`), dry |
| Bowed Metal, Upright Bass | new modal engine (`sources/modal.rs`) |
| Tape Loop | NIRUDAMB's sampler and stretcher (`engines::sampler`, `engines::stretch`) |
| Atmosphere | NIRUDAMB's Ambience places (`engines::ambience`) |
| Track effects | drone tape, NIRUFX chorus, NIRUDARK spectral freeze and grain cloud, new lo-fi, soft drive and spring |
| Master | NIRUVERB's reverb, NIRUDELAY's echo, NIRUTAPE's tape |

The engines moved into `crates/niruaudio` for this in 0.26; the plugins
that own them re-export them and their golden fingerprints did not move.

## Snapshots

Eight snapshots live in the data words (version word, then per snapshot a
flags word and the values of `params::snap_params()`: every track row but
the routing rows, and the master's sound). A recall morphs continuous
values with a smoothstep over Morph Time (0 to 60 s); choices and switches
change at the start. The engine writes the morphing values back to the
host about 25 times a second; a value the user or the host moves during
a morph leaves the morph. Program changes 0 to 7 recall snapshots.

## Bounce

The editor asks (scope slot); the loader thread makes the buffer (up to
32 s, bars halved until they fit), the audio thread waits for the next bar
line (or starts at once when the transport is stopped), records the
chosen tracks after their faders and hands the buffer back; the loader
encodes it with the shared audio text codec (16-bit, deflated, base64,
with a `4TB1 rate loop_beats start_beat` header) into the receiving
track's `bounce` text slot, sets that track to Tape Loop (Synced Loop,
plain strip, the average sends) and mutes and disarms the others. The
slot is saved with the project, a preset and the app's session.

## Real time

No allocation or locks in `process`: buffers are made in `new`, samples
arrive through `try_lock` mailboxes, old samples go back to the loader to
be freed. The tail is reported from the reverb decay, the delay feedback
and the sources' releases.
