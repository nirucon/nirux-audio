# NIRUNAM notes

NIRUNAM ("AMP MODELER") plays Neural Amp Modeler captures (`.nam` files, as
shared on tone3000.com) through a cabinet impulse response. CLAP and VST3
only (`Plugin::lv2()` is false, since it loads files).

## Using it

- **Amp model** (File slot 0, library `nam`): the field opens the kit's file
  browser (0.11): load a `.nam` where it is, or COPY TO LIBRARY, or load a
  zip from tone3000.com (unpacked into `~/.local/share/nirux-audio/nam/`).
  The places list ends with a link to tone3000.com. `.nam` files have no
  preview and no length column.
- **Cabinet IR** (File slot 1, library `ir`): `.wav` files or zips of them,
  the same browser; an IR plays when clicked (Auto preview).
- The display shows the architecture and size (WaveNet Standard, Lite,
  Feather, Nano, A2, LSTM, ConvNet, Linear), the model's rate, its loudness
  and the normalisation applied, the weight count, extra latency if any, the
  file name, the IR (length, mono or stereo, file rate, the first 250 ms as a
  picture) and in/out level bars. Loads and failures flash in the LCD
  ("WaveNet Standard 48 kHz loaded", "Cab IR loaded, 0.20 s",
  "not a model file", "cannot read IR", "WaveNet with FiLM is not supported").
- No model loaded: the guitar passes straight through (EQ and cab still work).

## Supported model files

Versions 0.5.x, 0.6.x and 0.7.x (other versions are refused by name).

- **WaveNet**, ported from NeuralAmpModelerCore `NAM/wavenet` (MIT): any
  number of layer arrays, any channels, kernel sizes and dilations, so the
  standard, lite, feather and nano files, plus the newer options: `bottleneck`,
  per-layer `kernel_sizes`, per-layer activations (string or object form),
  `gating_mode` none / gated / blended with `secondary_activation` (and the old
  `gated` flag), grouped convolutions (`groups_input`, `groups_input_mixin`),
  `layer1x1` (on, off, grouped), `head1x1`, the head convolution object
  (`head: {out_channels, kernel_size, head_dilation, bias}`) and the post-stack
  `head` with kernel sizes. Activations: Tanh, Hardtanh, Fasttanh, ReLU,
  LeakyReLU, PReLU (one or per-channel slopes), Sigmoid, SiLU, Hardswish,
  LeakyHardtanh, Softsign.
- **SlimmableContainer** (the A2 files, version 0.7): the full-size (last)
  submodel plays.
- **LSTM** (any layers and hidden size), **ConvNet** (batch norm or bias,
  any activation, groups), **Linear**.
- Refused with a message: FiLM, `condition_dsp`, slimmable WaveNet layers,
  more than one input or output channel.
- `sample_rate` defaults to 48 kHz; metadata `loudness`, `input_level_dbu`,
  `output_level_dbu` and `name` are read. Python's `NaN` / `Infinity` in the
  JSON are accepted (own small JSON reader, `src/json.rs`, no new dependency).

The weights are read in exactly the reference order (PyTorch flattening of
each Conv1d as out, in / groups, kernel; then bias; per layer: dilated conv,
input mixin, layer1x1, head1x1; per array: rechannel first and head
rechannel last; head scale is the last weight). Every weight must be used:
one too many or too few is an error. Models settle on silence after loading
exactly as the reference prewarms them (1 + receptive fields for WaveNet,
half a second for LSTM).

## How correctness was checked

`cargo test -p nirunam --release` (28 tests; since 0.6 the cost test takes the best of three rounds in thread CPU time):

- `nam::tests::wavenet_matches_the_reference` and
  `lstm_convnet_and_linear_match_the_reference`: a separate, deliberately
  naive reference in the test code (per sample, in f64, the whole past kept
  in plain vectors, its own reading of the weight list, exact `tanh`) against
  the optimised engine, on random-weight models: WaveNet standard, lite,
  feather, nano, gated, A2 shape and a file with every newer option at once
  (bottleneck, groups, head1x1, grouped layer1x1, gated and blended layers,
  PReLU, LeakyHardtanh, a dilated head convolution, a 3-layer post-stack
  head); LSTM 1x8 and 3x5; ConvNet with and without batch norm; Linear.
  Blocks of 1, 2, 7, 13, 64, 128, 129, 300 and 512 samples, both kernel
  paths (AVX2/FMA and portable). Worst relative error 2e-6 (standard
  WaveNet), mostly below 1e-7; the limit is 1e-5.
- `tiny_models_by_hand`: a Linear model, a one-channel WaveNet and a one-unit
  LSTM whose outputs are worked out by hand in the test.
- `weight_counts_must_match_exactly`: counts from the layer shapes (13802 for
  the standard WaveNet, 12146 for A2 full), and N-1 / N+1 weights refused.
- `real_model_files_when_given`: with `NIRUNAM_MODELS=dir`, every `.nam` there
  is loaded and checked against the reference. Run during development on
  NeuralAmpModelerCore's `example_models` (not committed): `wavenet_a1_standard.nam`
  and `my_model.nam` (Standard, 13802 weights, error 4.5e-7), `A2.nam`
  (SlimmableContainer, full size, error 5.3e-8), `lstm.nam` and `wavenet.nam`
  load and match; `wavenet_a2_feature_test.nam` is refused (it uses FiLM and a
  conditioning DSP).
- The resampler round trip, IR convolution against direct convolution, WAV
  formats, EQ bands, gate, delay, and the plugin as a whole (below).

Note: the NAM plugin itself switches `Tanh` to a fast approximation;
NIRUNAM uses an accurate tanh (error below 6e-7), so it follows the trained
network more closely than the reference plugin does.

## Signal flow

Mode Mono sums the input once ((L+R)/2), processes one channel and copies it
to both; Stereo runs two independent model states.

input gain -> Tight (high-pass before the amp) -> gate detector ->
[host rate to model rate] -> NAM model -> [back to host rate] -> DC blocker
(8 Hz) -> gate gain -> loudness normalisation -> Bass / Mid / Treble /
Presence -> cabinet IR (crossfaded on/off) -> High cut -> dry/wet Mix (dry
path delayed like the model) -> output gain.

- Gate: listens to the guitar before the amp, closes after it (so amp hiss
  is cut too): 6 dB hysteresis, 50 ms hold, 0.4 ms open, 70 ms close.
- EQ: low shelf 110 Hz, peak 650 Hz (Q 0.7), high shelf 2.4 kHz, presence peak
  5.2 kHz (Q 0.8), each +-12 dB.
- Normalize: `-18 dB - loudness` (the reference plugin's target), clamped to
  +-30 dB; nothing when the file has no loudness.
- Model changes fade out (12 ms), swap, and fade in.
- Mono to Stereo (0.6): in Mono the right side's model, filters and
  cabinet idle with an old state, so on the switch the right side plays
  the left for 100 ms and then fades over to its own in 150 ms (smooth
  step). Measured with an LSTM model after a loud stereo passage and a
  quiet mono one: the right side strayed from the left by -5.5 dB in the
  first 300 ms before, -75 dB now. Stereo to Mono needs nothing.

## Parameters

| # | key | range | default |
| --- | --- | --- | --- |
| 0 | input | -24..24 dB | 0 |
| 1 | gate | -96 (off)..-20 dB | off |
| 2 | tight | 20 (off)..400 Hz | off |
| 3-6 | bass, mid, treble, presence | -12..12 dB | 0 |
| 7 | cab | on/off | on |
| 8 | high_cut | 2 kHz..20 kHz (off) | off |
| 9 | normalize | on/off | on |
| 10 | output | -24..24 dB | 0 |
| 11 | mix | 0..100 % | 100 |
| 12 | mode | Mono, Stereo | Mono |

Text slots (saved with the project): `model`, `ir` (file paths).

## Presets (parameters only)

Init; Clean: Clean DI, Ambient Clean, Post-Punk Jangle (0.6); Rhythm:
Crunch Rhythm; Heavy: Doom Wall, Funeral Doom (0.6), Death Tight, Sludge
Fuzz, Black Buzz; Lead: Lead Wail (0.6); Bass: Bass Grind, Doom Bass
(0.6); Texture: Ritual Drone, Industrial Grind (0.6). The menu groups them
by category (the list order, not the file numbers). They are designed, not
measured against a particular capture (the sound depends on the model the
user loads); each file starts with a one-line comment saying what it is for.

## Sample rate and latency

At the model's rate (almost always 48 kHz) there is no resampling and no
latency. Otherwise a windowed-sinc (Kaiser, 64 taps at the lower rate,
cutoff at 90 % of the lower Nyquist frequency) polyphase resampler with exact
rational positions converts in and out; the pair delays by exactly a whole
number of host samples: 65 at 44.1 kHz, 118 at 88.2 kHz, 128 at 96 kHz
(about 1.4 ms). Round trip: level within 0.0002 dB, error about 1e-5.

The latency is reported at activation, for a 48 kHz model (the kit has no
way to announce a change later). A model at another rate is padded with a
delay to the same total; if it needs more (for example a 44.1 kHz model in a
48 kHz session), the extra is shown on the display ("+N smp latency") and is
not reported to the host. Tested in `reported_latency_is_the_real_delay`.

The cabinet adds no latency (zero-latency partitioned convolution: the first
128 taps directly, the rest by FFT one block ahead). IRs are read as PCM 8/16/24/32-bit,
float 32/64, plain or WAVE_FORMAT_EXTENSIBLE, mono or stereo (first two
channels), converted to the host rate, trimmed of trailing silence, cut at
5 s with a 10 ms fade, and scaled to unity energy.

## Threads and real-time safety

`process` never allocates, locks or does I/O. Each instance starts a loader
thread (`engine::spawn`) that watches `shared.strings_gen`, reads and builds
models and IRs (weights, state, resamplers, FFT spectra, buffers), settles
the model, and posts the engine in a `Mailbox`; the audio thread takes it with
`try_lock` and leaves the old one there, and the loader drops it. The thread
stops when the instance is dropped.

## CPU (i7-1165G7, one core, 48 kHz, 64-sample blocks)

| model | AVX2/FMA | portable kernels |
| --- | --- | --- |
| WaveNet Standard | 2.7 % | 20 % |
| WaveNet Lite | 1.9 % | 12 % |
| WaveNet Feather | 1.4 % | 6 % |
| WaveNet Nano | 0.5 % | 2.1 % |
| A2 full (8 channels, 23 layers) | 2.2 % | 18 % |
| LSTM 1x16 | 1.1 % | 1.5 % |

Whole plugin, standard WaveNet and a 200 ms IR: 3.9 % mono, 7.8 % stereo at
48 kHz, 4.2 % mono at 44.1 kHz (with resampling). The AVX2/FMA kernels are
chosen at run time (`is_x86_feature_detected!`); the portable path is the
fallback for older CPUs. Editor: a moving frame takes about 0.25 to 0.5 ms
(the level bars are their own display, the rest is drawn only on loads).

## Checking the editor

`cargo run -p nirunam --release --example snap -- THEME OUT.png [SCALE] [MENU|-] [empty]`
loads a demo model (a standard WaveNet with made-up weights) and a demo
cabinet so the display shows a real state; `empty` shows the empty state.

## Unfinished or limited

- No size choice for SlimmableContainer files: the full size always plays.
- FiLM and conditioning DSPs (in NeuralAmpModelerCore's newest feature test
  file, not in published captures) are not supported.
- `input_level_dbu` calibration is read but not used.
- A model at a rate needing more latency than reported adds unreported
  latency (shown on the display), as described above.
- The portable (non-AVX2) kernels are about 7x slower than the FMA ones.
- xtask (`PLUGINS`, `name_for`, `hosttest`, `snap`), `uninstall.sh` and the
  docs are not touched (lead's files); clap-validator and `xtask hosttest`
  were not run from here.
