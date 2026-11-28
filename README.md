# NIRUX AUDIO

Audio plugins for the NIRUX desktop and every Linux DAW: native CLAP, VST3
and LV2, light on the CPU, and with one recognisable NIRUX look that follows
your desktop theme. Made for dark, heavy music (doom, death, dark ambient,
death industrial, ritual percussion) and just as much at home on ordinary
tracks and mixes.

**Status: 0.2.0, seven plugins** · Part of the [NIRUX](https://github.com/nirucon/nirux) suite · [MIT License](LICENSE)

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

Every plugin has presets grouped by use, A/B compare, your own presets, and
no latency unless it says so (NIRUVOC's resonance suppressor, and NIRUNAM
with a model at another sample rate). Each one costs a few percent of one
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
