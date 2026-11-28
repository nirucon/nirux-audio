# NIRUX AUDIO

Audio plugins for the NIRUX desktop and every Linux DAW: native CLAP, VST3
and LV2, light on the CPU, and with one recognisable NIRUX look that follows
your desktop theme. Made for dark, heavy music (doom, death, dark ambient,
death industrial, ritual percussion) and just as much at home on ordinary
tracks and mixes.

**Status: 0.3.0, eleven plugins** · Part of the [NIRUX](https://github.com/nirucon/nirux) suite · [MIT License](LICENSE)

![NIRUVERB in Niru Noir](docs/screenshots/niruverb.png)

| Plugin | What it is | Formats |
| --- | --- | --- |
| [NIRUTAPE](#nirutape) | Warm vintage tape saturation and compression | CLAP, VST3, LV2 |
| [NIRUVERB](#niruverb) | Dark reverb: rooms and plates to cathedrals, caves and the abyss | CLAP, VST3, LV2 |
| [NIRUDELAY](#nirudelay) | Tape, multi-head, bucket brigade, digital and reverse echo | CLAP, VST3, LV2 |
| [NIRUEQ](#nirueq) | Vintage and modern equaliser with a curve and an analyser | CLAP, VST3, LV2 |
| [NIRUFX](#nirufx) | Chorus, ensemble, flanger, phaser, vibrato, tremolo, rotary, ring and drift | CLAP, VST3, LV2 |
| [NIRUVOC](#niruvoc) | Vocal chain: resonance suppressor, de-esser, consonant tamer, leveller | CLAP, VST3, LV2 |
| [NIRUNAM](#nirunam) | Neural Amp Modeler (NAM) player with cabinet IRs and a TONE3000 library | CLAP, VST3 |
| [NIRUMASTER](#nirumaster) | Mastering chain with loudness metering and a true-peak limiter | CLAP, VST3, LV2 |
| [NIRUDARK](#nirudark) | Obscure dark ambient and death industrial effects for anything | CLAP, VST3, LV2 |
| [NIRUSYNTH](#nirusynth) | Synthesizer for dark ambient, death industrial, pagan ambient and noir | CLAP, VST3 (instrument) |
| [NIRUBEAT](#nirubeat) | Ritual drum machine with its own sequencer and separate outputs | CLAP, VST3 (instrument) |

Every plugin has presets grouped by use, A/B compare, your own presets, and
no latency unless it says so (NIRUVOC's resonance suppressor, NIRUMASTER's
look-ahead and linear-phase EQ, and NIRUNAM with a model at another sample
rate). Each one costs a few percent of one
CPU core at most; the numbers are in each plugin's notes.

## NIRUTAPE

![NIRUTAPE](docs/screenshots/nirutape.png)

A tape machine for single instruments, vocals and the mix bus: Input, Drive,
Bias, Compression, Tape (Warm, Hot, Clean), Speed (7.5, 15, 30 ips), Age, Wow,
Hiss, Mix, Output, Auto gain and Quality (Eco, Mix, Render). The tape stage is
a hysteresis model and an asymmetric curve between record and playback
equalisation, oversampled without latency. 16 presets from Vocal Warmth to
Broken Four-Track. [Notes](plugins/nirutape/src/tape.rs)

## NIRUVERB

An algorithmic reverb with seven spaces: Room, Chamber, Plate, Hall,
Cathedral, Cave and Abyss, with decays from 0.2 to 60 seconds. A 16-line
feedback network with slow, drifting modulation keeps even minute-long tails
dense and free of ringing. Separate low and high decay, early reflections,
pre-delay, a pitch layer in the tail (an octave down, an octave up or a
fifth), Freeze, Ducking, Drive inside the tank, Width, Low cut and High cut.
The display draws the decay per band and the live wet level. 16 presets such
as Cathedral of Ash, Bone Cave, The Abyss, Frozen Choir and Ritual Drums.
[Notes](plugins/niruverb/NOTES.md)

## NIRUDELAY

![NIRUDELAY](docs/screenshots/nirudelay.png)

Echo with a vintage heart. Tape saturates and darkens every repeat and glides
in pitch when you change the time; Multi has three playback heads in seven
combinations; BBD gets darker and grittier as the delay grows; Digital is
clean; Reverse plays backwards. Time in ms or synced to the tempo, Feedback up
to 120 % with bounded self-oscillation, Freeze, Ping-pong and Wide stereo,
Wow, Age, Drive, Diffusion and Ducking. 17 presets from Slapback to Funeral
Bells. [Notes](plugins/nirudelay/NOTES.md)

## NIRUEQ

![NIRUEQ](docs/screenshots/nirueq.png)

Low cut (up to 48 dB/oct), a vintage low band whose Boost and Atten together
give the classic passive-EQ low end, two bells, a high shelf or bell with air
frequencies, and a high cut. Character Clean, Console, Tube or Tape with Drive,
Stereo, Mid or Side processing, and Auto gain. A large display shows the curve
over a live spectrum. 16 presets for vocals, drums, guitars, bass and the mix
bus. [Notes](plugins/nirueq/NOTES.md)

## NIRUFX

![NIRUFX](docs/screenshots/nirufx.png)

One plugin for the whole modulation family: Chorus, Ensemble, Flanger
(classic, through-zero, twin), Phaser (4, 8 or 12 stages), Vibrato, Tremolo
(amplitude, harmonic, pan), Rotary (slow, fast, brake), Ring and Drift (slow,
seasick tape wobble). Rate in Hz or synced and phase-locked to the song,
Shape, Spread, Feedback, Vintage character with darkening and grit, and Low
keep so the bass stays solid. Mode changes crossfade. 18 presets.
[Notes](plugins/nirufx/NOTES.md)

## NIRUVOC

![NIRUVOC](docs/screenshots/niruvoc.png)

A vocal channel strip for heavy vocals and clear speech:

- **Resonance:** a dynamic resonance suppressor that pulls down only the
  harsh peaks above the voice's spectrum, as they happen.
- **De-ess:** a split-band de-esser for strong S sounds, plus a consonant
  tamer for sharp T, K and P clicks. Listen plays what it removes.
- **Level:** a leveller that rides every take toward the same level, then a
  compressor, so tracks sit evenly.
- Gate, tone (low cut, body, presence, air) and warmth.

18 presets from Death Growl and Doom Chant to Harsh S and T Control, Even
Takes and Podcast Voice. The suppressor adds 22 ms of latency (12 ms in Low
latency mode), reported to the DAW. [Notes](plugins/niruvoc/NOTES.md)

## NIRUNAM

![NIRUNAM](docs/screenshots/nirunam.png)

Plays Neural Amp Modeler models (`.nam`, as shared on
[tone3000.com](https://www.tone3000.com)): WaveNet in every size, A2, LSTM,
ConvNet and Linear. Click the model or cabinet field to pick from your
library, import a downloaded `.nam`, an impulse response (`.wav`) or a whole
zip in one go, or open tone3000.com. Input, Gate, Tight, an amp-style Bass,
Mid, Treble and Presence, cabinet IR with High cut, Normalize (models play at
the same level), Mix and Mono or Stereo. A standard WaveNet costs about 3 %
of one core. Models and IRs live in `~/.local/share/nirux-audio/nam` and
`~/.local/share/nirux-audio/ir`. CLAP and VST3 only.
[Notes](plugins/nirunam/NOTES.md)

## NIRUMASTER

![NIRUMASTER](docs/screenshots/nirumaster.png)

A mastering chain for the master bus, in signal order, every section with
its own On switch: EQ (tilt, low cut up to 48 dB/oct, low shelf, air; minimum
or linear phase), a three-band multiband compressor with phase-coherent
crossovers and solo, a glue compressor (ratio 1.5, 2 or 4, auto release,
sidechain high-pass, mix), tape or tube saturation, stereo width with mono
bass below a frequency, a true-peak limiter (default ceiling -1 dBTP) and
TPDF dither to 24 or 16 bits with optional noise shaping. The display shows
BS.1770 loudness (momentary, short-term, integrated, LRA), true peak, a 60 s
history, gain reduction per stage and correlation, against a target
(Streaming, Loud, Club, Vinyl, Dynamic). Compare plays the input either
matched in loudness or bypassed, so you judge the sound and not the volume.
2.6 ms of latency (109 ms with linear phase). 16 presets from Transparent
Master to Death Industrial Crush. [Notes](plugins/nirumaster/NOTES.md)

## NIRUDARK

![NIRUDARK](docs/screenshots/nirudark.png)

Obscure effects to make anything dirty, murky, ritual and vast: drums,
percussion, synths, vocals. Four slots in series, each holding one of ten
modules: Grain Cloud (granular cloud and freeze), Smear (fog), Abyss Pitch
(down to two octaves, with formants and growl), Metal (tuned pipes, chains,
bells and tanks), Catacomb (stone and iron spaces), Rust (fuzz, a starved
transistor, bit and rate crushing), Ritual Voice (vowel filter), Reverse
Swell, Static (wind, crackle, hum, distant radio) and Tremor (throb, sub,
rumble). Darkness pushes everything darker at once; Mutate rolls new
settings within musical limits. 20 presets such as Iron Lung Drums,
Catacomb Chant, Black Mass Choir and Void Drone. No latency.
[Notes](plugins/nirudark/NOTES.md)

## NIRUSYNTH

![NIRUSYNTH](docs/screenshots/nirusynth.png)

A synthesizer for drones, pads, basses, bells and pagan sounds: three
oscillators with analogue waves and its own wavetables (dark organ, choir,
metal, bowed drone), FM, unison and drift, plus sub and noise; two filters
(a self-oscillating ladder, state-variable, a vowel formant filter and a
metallic comb); three envelopes up to two minutes long; three LFOs (synced or
free, per voice or global); an 8-slot modulation matrix; 2 to 16 voices,
mono, legato with glide and Drone hold; tape, chorus, delay and a dark
reverb built in. 32 presets such as Cathedral Drone, Ash Choir, Horn of the
North, Bone Flute and Funeral Bells. [Notes](plugins/nirusynth/NOTES.md)

## NIRUBEAT

![NIRUBEAT](docs/screenshots/nirubeat.png)

A drum machine for ritual, industrial and gothic music. Twelve synthesised
voices with three types each: Kick, War Drum, Snare, Clap, two Toms, Frame
Drum, closed and open Hats, Metal (anvil, pipe, sheet), Chain (chains, bones,
shaker) and Gong (gong, bell, bowl); any voice can play your own WAV
instead. The sequencer has 8 patterns of up to 32 steps with accent, chance
and ratchets, swing and humanize; it follows REAPER's position exactly, or
runs free, or stays off so only MIDI plays (General MIDI drum map). Every
voice can go to the main mix or to one of seven extra stereo outputs (Kick,
Snare, Toms, Hats, Metal, Perc, Low) for separate tracks. A room, drive,
glue and tape on the master. 12 kits with their own patterns: Ritual, Pagan
Gathering, Foundry, Machine Liturgy, Blood Rite, Gothic 1983, Wasteland
March, Catacomb, Noir, Ashes and Funeral Doom. [Notes](plugins/nirubeat/NOTES.md)

## The editor

Every plugin shares the same editor: the logo, a retro LCD with the preset
name in the NIRUX 8x8 font, A/B, SAVE and the gear menu, in the colours of
your desktop theme.

![NIRUTAPE in Niru Carl Larsson](docs/screenshots/nirutape-carl-larsson.png)

- **Colours** follow the NIRUX theme inside NIRUX, the current Omarchy theme
  on Omarchy, and Niru Noir elsewhere. The gear menu can also pick a fixed
  NIRUX theme.
- **Size**: 100, 125, 150 or 200 % from the gear menu; the first size follows
  the screen's DPI.
- **Knobs**: drag up and down (hold Shift for fine steps), scroll, double click
  for the default, right click to type a value into the LCD.
- **Presets**: click the LCD for the list, or the arrows for the previous and
  next. SAVE stores your own; right click one of yours in the list to delete
  it. Your presets are files in `~/.local/share/nirux-audio/presets/`.
- **A/B**: two settings to compare; the first click on B copies A.

The settings live in `~/.config/nirux-audio/config.toml` and are shared by all
NIRUX audio plugins.

## Install

On NIRUX:

```sh
nirux extras install nirux-audio
```

From this repository: `./install.sh` builds the plugins with cargo (it offers
to install cargo when it is missing) and installs them in `~/.clap`,
`~/.vst3` and `~/.lv2`, plus the `nirux-audio` command. `./uninstall.sh`
removes them (`--purge` also removes your presets, libraries and settings).

Then let the DAW rescan its plugins (REAPER: Options > Preferences >
Plug-ins > Re-scan). The plugins are listed under the vendor NIRUX.

```text
nirux-audio list       the installed plugins and their formats
nirux-audio doctor     check that a DAW will find them
nirux-audio presets    open the folder with your own presets
nirux-audio --version
```

The plugins need X11 (or XWayland) for the editor and nothing else.
NIRUSYNTH and NIRUBEAT are instruments: put them on a track and send it MIDI.
To use NIRUBEAT's separate outputs in REAPER, give the track more channels
and route its outputs (Routing > Audio hardware/track outputs, or
Track > Build multichannel routing for output of selected tracks).

## Development

```sh
cargo fmt --all -- --check
cargo clippy --release --all-targets -- -D warnings
cargo test --release
cargo run --release -p xtask -- bundle dist          # every plugin as CLAP, VST3 (and LV2)
DISPLAY=:99 target/release/xtask hosttest dist      # load them like a DAW (use a private Xvfb)
cargo run --release -p niruverb --example snap -- niru-nord out.png
```

The tests check every plugin's DSP by measurement (levels, harmonics, decay
times, notches, latency, stability at every sample rate, cost), its presets
and its editor. `xtask hosttest` loads each built library the way a DAW does:
it processes audio with automation, saves and restores the state, opens the
editor inside an X11 window, and does the same for VST3 and the LV2 UI. Every
CLAP build passes [clap-validator](https://github.com/free-audio/clap-validator).

The shared kit (`crates/niruaudio`) is described in
[docs/KIT.md](docs/KIT.md): a new plugin is its DSP, a parameter table,
presets and an editor layout. There is no framework: thin wrappers over the
CLAP, VST3 and LV2 C interfaces, `tiny-skia` and `ab_glyph` for drawing, and
`x11rb` for the window.

## License

MIT. See [LICENSE](LICENSE). The embedded fonts are Ubuntu Light (Ubuntu
Font Licence, `assets/fonts/UFL.txt`) and Hack (MIT and Bitstream Vera
licence, `assets/fonts/Hack-Regular.txt`). NIRUNAM's model engine follows the
MIT-licensed NeuralAmpModelerCore.
