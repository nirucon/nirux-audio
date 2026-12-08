# NIRUDARK: DARK MATTER

Obscure effects for dark ambient, death industrial, ritual and pagan
ambient: things to put on drums, percussion, synths, voices or anything
else to make them dirty, murky, ritualistic and vast. Four slots in series,
each holding one of ten modules (or Off), a Darkness macro over the whole
chain, and a Mutate button that rolls new settings within musical bounds.

## Signal flow

```
in -> Input gain -> Slot I -> Slot II -> Slot III -> Slot IV
   -> Darkness (low-pass veil + low shelf) -> Width (M/S) -> Mix with dry
   -> Output gain -> safety soft limiter (transparent below -0.2 dBFS) -> out
```

Each slot: the module makes a 100 % wet signal from the slot's input, then
the slot mixes it with its own dry signal (slot Mix). The global Mix blends
the whole chain with the untouched input (taken before Input gain).

Modules run in sub-blocks of 32 samples. A to D are smoothed per sub-block
(25 ms), slot Mix ramps per sample, global gains ramp over 20 ms, Darkness
glides over 50 ms. A module change crossfades (equal power, 40 ms) from the
old module's output to the new one's; the old module then has its buffers
cleared in the background (8192 samples per block), so a module that comes
back later never replays an old tail. If a module is chosen again before
its background clear is finished, the rest is cleared at once (one memset,
rare).

## Modules (A, B, C, D)

| Module | A | B | C | D |
| --- | --- | --- | --- | --- |
| Grain Cloud | Size 20 to 600 ms | Density 1 to 16 grains overlapping | Scatter: position spray up to 1 s, octaves and fifths, detune, stereo spread | Freeze: the buffer keeps part of what it had; 100 % stops recording |
| Smear | Blur 8 to 120 ms of diffusion | Fog: decay 0.4 to 20 s | Tone: loop low-pass 600 Hz to 15 kHz | Drift: loop modulation |
| Abyss Pitch | Pitch: -24, -19, -17, -12, -7, -5, 0, +5, +7, +12 semitones | Formant: 0 % moves with pitch (monster), 100 % kept (16-band vocoder) | Abyss: a second voice one octave below | Growl: rough flutter and drive |
| Metal | Root 30 to 810 Hz (shown as a note) | Decay T60 0.2 to 25 s | Body: pipe, chain, bell, tank (morphs between them) | Tone: high partials die fast (dark) or ring (bright) |
| Catacomb | Size (crypt, catacomb, tunnel, cistern; in iron: boiler, bunker, pipeline, water tower) | Decay T60 0.3 to 12 s | Material: stone to iron | Distance: pre-delay to 180 ms and a duller source |
| Rust | Fuzz 0 to 40 dB (2x oversampled) | Starve: bias shift, sputtering gate, supply sag, misfires | Bits: Off, then 16 down to 2 | Rate: Off, then 20 kHz down to 400 Hz (sample and hold, aliasing on purpose) |
| Ritual Voice | Vowel U, O, A, E, I | Rate: LFO 0.02 to 6 Hz | Depth: LFO and loudness move the vowel | Throat: lower, narrower, hoarser |
| Reverse Swell | Length 80 ms to 2 s | Repeats: feedback to 90 % | Swell: smooth reversal to rising swells that cut off | Decay: tape age (dropouts, wow, duller repeats) |
| Static | Wind | Crackle | Radio: up to 50 % mains hum, above it short-wave hiss, whistles and the input through a radio | Follow: 0 % constant noise, 100 % only as loud as the input |
| Tremor | Rate 0.1 to 12 Hz | Depth of the throb | Sub: octave divider on the low band | Rumble: low noise following the input |

How they work:

- Grain Cloud: 3 s stereo buffer, up to 24 grains with a sin squared window,
  pitch chosen per grain (unison, or -12, +12, -24, +7, -5 with Darkness
  biasing downwards). Freeze below 100 % mixes old buffer content with new
  input (sustained clouds); at 100 % the write head stops and grains scan
  a window behind it for ever.
- Smear: 8 first-order all-passes (dispersion, transients become chirps), 4
  long Schroeder all-passes (blur), then two cross-coupled loops of a
  modulated all-pass, a delay and a damping low-pass. Zero latency, no
  discrete echoes. Chosen over an STFT smear to keep latency at zero.
- Abyss Pitch: two crossfading read heads on a short delay line (70 ms
  window going down, 45 ms going up), Hermite interpolation, 40 ms pitch
  glide. Formant: a 16-band channel vocoder (90 Hz to 8 kHz) imposes the
  input's band envelopes on the shifted signal.
- Metal: 12 two-pole resonators per side, noise gain normalised per mode,
  partial ratio tables for pipe, chain (bar-like), church bell (hum, prime,
  tierce, quint, nominal) and tank, morphed in the log domain; sides
  detuned by 0.15 % for width; a little of the strike is kept.
- Catacomb: 8-line FDN with fast Walsh-Hadamard mixing and per-line damping;
  stone uses irregular lengths and input diffusion, iron pulls the lengths
  onto multiples of one period so the space rings; sizes glide.
- Rust: asymmetric tanh fuzz at 2x (kit oversampler), DC blocker, tone
  low-pass; mid-tread quantiser so silence stays silent.
- Ritual Voice: four TPT state-variable band-passes per side on bass vowel
  formant tables (redesigned every 8 samples) plus a "chest" low-pass so
  drums keep their body.
- Reverse Swell: two read heads running backwards over the last chunk
  (delay grows two samples per sample), each latching its length at wrap.
- Static: noise layers with slow random movement; hum is a buzzing 50 Hz.
- Tremor: zero-crossing flip-flop with hysteresis on the 160 Hz low band,
  shaped by its envelope and a 110 Hz low-pass.

Darkness (0 to 100 %): the veil low-pass falls from 20 kHz to 1.8 kHz, a
110 Hz low shelf rises to +5 dB, and every module leans darker (grains
pitch down more, smear and catacomb last longer and duller, Abyss growls,
Metal and Rust lose highs, the voice throat lowers, Reverse repeats dull,
Static noise darkens, Tremor sub grows).

## Parameters (append only)

0 Input (-24 to +24 dB), 1 Darkness (%), 2 Width (0 to 200 %), 3 Mix (%),
4 Output (-24 to +24 dB), then per slot k (1 to 4) six rows:
`sk_module` (Off and the ten modules), `sk_a`, `sk_b`, `sk_c`, `sk_d`
(0 to 100 %, meaning per module), `sk_mix` (%). 29 parameters, then
(0.6) 29 `sync`: Tempo Sync, Off by default.

Tempo Sync (0.6): Tremor's Rate (A) and Ritual Voice's LFO rate (B) pick a
note value instead of Hz: 4 bars, 2 bars, 1 bar, 1/2, 1/2T, 1/4, 1/4T, 1/8,
1/8T, 1/16, 1/16T, 1/32 (slow to fast across the knob; the slot screen
shows the note). The rate follows the host tempo (120 BPM when the host
gives none), and while the host plays the LFO phase is pulled toward the
song position over about 50 ms, so the throb's peak sits on the beat
(tested: 1/8 at 120 BPM throbs every 0.250 s and peaks on every eighth
note after starting 0.3 beats off).

## Editor (1120 x 640)

- Signal chain display: IN and OUT level bars, the four slots with module,
  slot mix and a live energy bar; click a slot to open its module picker.
  The MUTATE button rolls all four slots (unique modules, sorted drive
  first and spaces last, musical ranges per module); Shift-click keeps the
  modules and rolls only the knobs. Mutations are written with
  `Shared::edit` so the host records them.
- Output spectrum: 48 bands from a 2048-point FFT every 1024 samples, with
  the Darkness veil drawn over the highs it removes.
- Global group: Darkness (big), Tempo Sync, Input, Output, Width, Mix.
- Four slot panels: a screen with `<` / `>` (and mouse wheel) to step the
  module, the name to open a picker, a dice to mutate only that slot, a
  short description, a picture of the module's settings (grain dashes,
  decay curves, pitch lines, partials, the fuzz transfer curve, the vowel
  response, swell windows, noise layers, the throb) and, over each knob,
  the knob's name and its real value ("A1", "1.2S", "TANK", "12BIT").
  Below: knobs A to D and Mix.
- A moving frame takes about 0.2 to 0.4 ms (snap, 48 kHz test signal).

## Presets (29)

Start: Init. Drums: Iron Lung Drums, Sub Ritual, War Drums in the Fog,
Funeral March. Vocals: Catacomb Chant, Black Mass Choir, Abyssal Voice.
Ritual: Shaman Trance. Resonators: Pipe Organ Ruins, Bell Tower Collapse.
Industrial: Rusted Machinery, Fallout Shelter. Synths: Cold Iron Synth.
Atmosphere: Smoke and Ash, Dust Storm. Drones: Frozen Prayer, Void Drone.
Lo-fi: Radio from the Dead, Ghost Tape. Added in 0.6: Pagan Fire Drums
(Drums, synced quarter-note throb), Funeral Bell Choir and Iron Throat
(Vocals; Iron Throat's vowel moves on the half note), Bone Rattle Ritual
(Ritual, synced eighth notes), Machine Heart (Industrial, synced), Black
Ice Cathedral (Atmosphere), Sinking Choir (Drones), Gothic Tape Ghost
(Lo-fi) and, in a new Guitars category, Doom Riff Abyss. The list keeps
each category together (a test checks it).

Output trims were set by measurement so every preset is within 1.5 dB of
the input level on a drum and tone test signal (the test allows 6 dB);
every pair differs audibly (RMS difference test).

## CPU (release, 48 kHz stereo, one core, this machine)

Per module alone in slot I (A to D at 60 %): Grain Cloud 0.9 %, Smear
0.8 %, Abyss Pitch 1.9 % (vocoder on), Metal 0.4 %, Catacomb 0.8 %, Rust
0.6 %, Ritual Voice 0.5 %, Reverse Swell 0.5 %, Static 0.6 %, Tremor 0.3 %.
Empty chain (spectrum analysis and globals): 0.24 %.
Presets: 0.9 % to 3.5 % (heaviest: Black Mass Choir 3.5 %, Catacomb Chant
2.5 %, Void Drone 2.4 %). The test asserts the heaviest stays under 5 %.

Memory: every slot holds all ten modules so switching never allocates:
about 3.4 MB per slot at 48 kHz (14 MB per instance), four times that at
192 kHz. The largest buffers are Reverse Swell (4.2 s) and Grain Cloud (3 s).

## Latency and tail

Latency: zero (no lookahead, no STFT; pitch, reverse and grains are
effects with their own inherent delay, not reported latency).

`tail_samples` is the sum of the slots' tails (they are in series), each
from its module's current settings: Smear 1.1 x fog, Catacomb 1.1 x T60 plus
pre-delay, Metal 1.1 x decay, Reverse 2 x length times the number of
repeats to -60 dB, Grain size and spray (plus buffer passes when it holds),
u32::MAX when a Grain Cloud is frozen. `self_noise` is true while a Static
slot (with slot and global mix above zero) has a layer on and Follow below
100 %.

## Tests

`cargo test -p nirudark --release` (and debug): presets parse and are
unique; the editor fits and uses every parameter (module choices through
the slot screens); slot screen clicks and the picker choose modules;
Mutate writes host edits within the parameter ranges; silence in gives
exact silence out for every module at corners, 44.1 and 192 kHz (Static
at Follow 100 %); Static makes noise from silence and says so; stability
at 44.1 to 192 kHz with all four slots at extremes and +24 dB in and out
(finite, peak at most 1.5); Abyss pitch ratios (-24, -12, -7, +12) and the
abyss voice; formant keeping (spectral centroid); Metal peaks 20 dB above
the gaps for pipe and bell; Rust 3-bit levels, 1 kHz sample hold, fuzz
harmonics; freeze holds the cloud after 3 s of silence and a free cloud
dies within its tail; vowels; reverse playback; tremor sub octave and
throb depth; reported tails reach -55 dB; module and control changes do
not click; a switched-off module comes back clean; module and preset
levels; cost.

## Unfinished or worth knowing

- The delay-line pitch shifter smears the pitch by up to its crossfade rate
  (for example 440 Hz down 24 semitones measures 118.6 Hz by zero crossings
  instead of 110 Hz, with the energy spread around 110 Hz). It sounds like
  the classic rotating-head shifter; a pitch-synchronous shifter would be
  cleaner on pure tones.
- The module picker state and the Mutate counter live in editor-only scope
  slots, so they work in every format. The kit's LV2 wrapper does not pass
  `Shared::scope` from the DSP to the UI, so under LV2 the energy bars and
  the spectrum stay empty (CLAP and VST3 show them).
- Generic knobs show their percent under the knob (kit read-out); the real
  meaning is printed above each knob by the slot screen, and the host's
  automation lists them as "Slot N A" to "Slot N D".
- Not yet run through clap-validator or `xtask hosttest` (workspace-wide
  commands were out of bounds for this job; the slug is already in
  `xtask` and `uninstall.sh`).

## Spectral Freeze (0.16)

A 2048-point FFT with a periodic Hann window at 75 % overlap (hop 512),
analysis and synthesis windowed, overlap-add scaled by 1/1.5. Per bin the
magnitude follows the input at a rate of (1 - Freeze)^3 per frame (held
for ever at full Freeze) and the output phase advances by a blend of the
input's own advance and the bin's centre frequency plus random scatter
(the blend is the larger of Freeze and Scatter). Blur runs up to twelve
passes of a 1-2-1 smoother across bins; Tone tilts by -3 to +3 dB per
octave. At Freeze, Blur and Scatter 0 it resynthesises the input exactly,
2048 samples late (tested within 2e-3). A level match keeps the smeared
and scattered output at the input's power; a held spectrum keeps its gain.
The delay is not reported as latency: the module is a wet effect, and the
dry sound and the other slots stay in time.
