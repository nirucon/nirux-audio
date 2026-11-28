# NIRUX AUDIO

Audio plugins for the NIRUX desktop and every Linux DAW: native CLAP, VST3
and LV2, light on the CPU, and with one recognisable NIRUX look that follows
your desktop theme. The first plugin is **NIRUTAPE**, warm vintage tape
saturation and compression.

**Status: NIRUTAPE 0.1.0** · Part of the [NIRUX](https://github.com/nirucon/nirux) suite · [MIT License](LICENSE)

![NIRUTAPE in Niru Noir](docs/screenshots/main.png)

More pictures: [Niru Carl Larsson](docs/screenshots/carl-larsson.png),
[Niru Nord](docs/screenshots/nord.png),
[Niru Blood of Urdr](docs/screenshots/blood-of-urdr.png),
[the preset list](docs/screenshots/presets.png),
[the settings menu](docs/screenshots/settings.png).

## NIRUTAPE

A tape machine for single instruments, vocals and the mix bus. Drive it
gently for warmth and glue, or hard for grit and density.

| Control | What it does |
| --- | --- |
| Input | Level before the tape (-18 to +18 dB) |
| Drive | How hot the tape is recorded: more drive, more saturation and tape compression |
| Bias | Negative: under-biased, brighter and grittier. Positive: over-biased, darker and cleaner |
| Compression | A program-dependent glue compressor after the tape (RMS, soft knee, two-stage release) |
| Tape | Warm (round, rich in the 2nd harmonic), Hot (more headroom, firmer), Clean (transparent) |
| Speed | 7.5, 15 or 30 ips: the head bump and the high end move with the speed |
| Age | A worn tape: less top end, a little more hysteresis and flutter |
| Wow | Wow and flutter: slow and fast pitch movement (off by default) |
| Hiss | Tape noise (off by default) |
| Mix | Dry and wet, for parallel saturation |
| Output | Level after everything |
| Auto gain | Keeps the level about the same while you change Drive, so you compare by ear and not by loudness |
| Quality | Eco (no oversampling), Mix (2x, 4x when the DAW renders), Render (always 4x) |

The meters show the input and output level as VU (0 VU = -18 dBFS) with peak
lamps, and the lamps under Compression show its gain reduction.

**Presets** (16, by use): Init; Vocal Warmth, Vocal Tape Crush, Whisper Glue;
Drum Bus Smash, Kick and Snare Thump; Bass Thickener, Acoustic Gentle, Keys
Vintage, Guitar Edge; Mix Bus Glue, Mastering Kiss, Parallel Grit; Lo-fi
Cassette, Broken Four-Track, Old Radio.

### How it sounds and what it costs

The tape stage is a hysteresis model (a play operator) followed by an
asymmetric saturation curve, between record and playback equalisation, so
the highs saturate first, as on real tape. At normal level and low drive it
adds about 1 % distortion; hard drive gives dense, mostly odd harmonics. The
saturation runs oversampled with half-band IIR filters, so there is **no
latency** in any quality mode.

One instance costs under 1 % of one CPU core in Mix quality (48 kHz stereo).
On silence it tells the DAW it can sleep. The editor costs nothing while it
is closed or idle and about 1 % of a core while the meters and reels move.

## The editor

Every NIRUX audio plugin shares the same editor: a retro LCD with the preset
name in the NIRUX 8x8 font, A/B compare, SAVE, analogue VU meters and turning
tape reels, in the colours of your desktop theme.

- **Colours** follow the NIRUX theme inside NIRUX, the current Omarchy theme
  on Omarchy, and Niru Noir elsewhere. A theme change shows within a second.
  The gear menu can also pick a fixed NIRUX theme.
- **Size**: 100, 125, 150 or 200 % from the gear menu; the first size follows
  the screen's DPI.
- **Knobs**: drag up and down (hold Shift for fine steps), scroll, double click
  for the default, right click to type a value into the LCD.
- **Presets**: click the LCD for the list, or the arrows for the previous and
  next. SAVE stores your own preset; right click one of yours in the list to
  delete it. Your presets are files in `~/.local/share/nirux-audio/presets/`.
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
removes them (`--purge` also removes your presets and the settings).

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
cargo run --release -p xtask -- bundle dist          # CLAP, VST3 and LV2 bundles
DISPLAY=:99 target/release/xtask hosttest dist      # load them like a DAW (use a private Xvfb)
cargo run --release -p xtask --features snap -- snap nirutape niru-nord out.png
```

The tests check the DSP (level, harmonics, stability at every sample rate,
the compressor, the cost), the presets, the parameters and the theme
palettes. `xtask hosttest` loads the built library the way a DAW does: it
processes audio with automation, saves and restores the state, opens the
editor inside an X11 window, drags a knob and clicks a button with xdotool,
and does the same for VST3 and the LV2 UI. The CLAP build also passes
[clap-validator](https://github.com/free-audio/clap-validator).

The shared kit (`crates/niruaudio`) is described in
[docs/KIT.md](docs/KIT.md): a new plugin is its DSP, a parameter table,
presets and an editor layout. The code has no framework: thin wrappers over
the CLAP, VST3 and LV2 C interfaces, `tiny-skia` and `ab_glyph` for drawing,
and `x11rb` for the window.

## License

MIT. See [LICENSE](LICENSE). The embedded fonts are Ubuntu Light (Ubuntu
Font Licence, `assets/fonts/UFL.txt`) and Hack (MIT and Bitstream Vera
licence, `assets/fonts/Hack-Regular.txt`).
