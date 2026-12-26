# NIRURIG notes

NIRURIG ("GUITAR RIG") is a whole amp rig in one plugin: input, up to four
pedals, a modelled tube amp, an effects loop, a cabinet with two placed
microphones, post effects and a stereo output. Mono in, stereo out. Made for
guitar first, and voiced to work on bass, synths and vocals too. CLAP and
VST3 only (`Plugin::lv2()` is false, since it loads files).

## The chain

```
INPUT (level, tuner, gate)
  -> PEDALS 1..4 (oversampled with the amp)
  -> AMP (or a NAM capture, or a pack amp)
  -> LOOP 1..2
  -> CAB + MICS (two mics, blend, position, distance, axis; or a user IR)
  -> POST (modulation, delay, reverb, room)
  -> OUTPUT (tone tilt, FX mix, level, width)
```

DUAL runs a second amp and cab on the right side (Amp B, Cab B and a gain
offset) from the same pedals: the left side plays amp A into cab A. Width
then spreads them.

## Views

- **SIMPLE**: the preset browser and four big knobs: GAIN, TONE (a tilt
  after the cab), ROOM and MIX (the dry or wet balance of delay, reverb and
  modulation). Input, Gate, Output, Tuner mute and Dual.
- **The preset browser** (1.1): a source column on the left (Favorites,
  Recent, Factory, one entry per installed pack by its `pack.toml` name,
  and User when there are user presets), each with its count. A source
  shows its presets by category; a category heading folds and opens. The
  search field looks through every preset's name, category and
  description (the first `# ...` line of the preset file), all words must
  match; a hit shows where it comes from. The bottom line shows the
  description of the preset under the keyboard (or the loaded one). Click
  a preset to load it; right click it, or click the star at its right
  end, to make it a favorite (the same list as the star in the header).
  The wheel scrolls. After a click in the panel the keyboard works there:
  typing searches, Up and Down move, Page Up, Page Down, Home and End
  jump, Enter loads, Escape clears the search and a second Escape gives
  the keys back to the editor (arrows step presets again). Favorites and
  Recent (the last eight loaded) are kept in
  `~/.config/nirux-audio/favorites/nirurig.txt` and
  `~/.config/nirux-audio/recent/nirurig.txt`, shared with the header's
  preset menu.
- **RIG**: the pedalboard (click a slot's name to choose a pedal, drag a
  pedal onto another slot of its row to swap them, footswitch to bypass), the
  amp with a face drawn from its voicing's colours (arrows change the amp,
  buttons the channel, the tube choice and Bright), the cabinet with the two
  microphones to drag over the cone (centre is bright, edge is dark),
  distance and blend bars, and the input, amp and mic settings.
- **POST**: Dual, modulation, delay (synced or free, seven types, stereo,
  character and LONG), reverb (with shimmer and freeze), room, tone, FX mix
  and output, and the list of installed packs.

The tuner reads the input all the time (YIN, shown on SIMPLE); Tuner mute
silences the output while tuning.

## Amps

Every amp is a circuit model driven by a voicing file (TOML), so a pack can
add amps without code:

- **Preamp**: up to five triode stages, each a gain, an asymmetric soft clip
  with a bias and blocking (grid current) shift, a coupling high pass and a
  low pass for the Miller capacitance, optional shelves between stages. Every
  clipper is first order antiderivative anti-aliased (ADAA) and runs
  oversampled 4x (or 2x with Quality 2x) together with the pedals.
- **Tone stack**: the passive FMV network (Yeh and Smith's analysis, with the
  component values of each amp, bilinear transform in f64) or an active
  Baxandall style stack (bass amps).
- **Power amp**: a push pull pair with the character of its tubes (6L6, EL34,
  both, EL84 or solid state), sag (supply droop with the signal), presence
  and depth (resonance) in the negative feedback, an output transformer band.

| Amp | Family | Channels | In the spirit of |
| --- | --- | --- | --- |
| THAMES | british | Plexi, Crunch, Lead, Modern | British plexi and its hot rodded heirs |
| CANYON | american | Clean, Vintage, Modern, Raw | American high gain rectifier heads |
| FJORD | modern | Clean, Crunch, Hot, Hotter | a modern Swedish boutique 120 W head (6L6 and EL34) |
| SILVERLINE | clean | Normal, Vibrato, Pushed | American blackface cleans |
| CHIME | chime | Normal, Top Boost | British class A EL84 chime |
| CRYPT | raw | Clean, Dist | a raw, ugly solid state practice amp |
| LEVIATHAN | bass | Clean, Growl, Grind | an all tube 300 W bass head |

Plus **NAM Capture** (a `.nam` file through NIRUNAM's engine, which now lives
in `niruaudio::engines::nam`; GAIN drives it by up to 12 dB either way) and
**Pack Amp** (an amp from an installed pack, chosen in the packs list).

FJORD's Hot and Hotter channels are the "Metal Z" sound: tight low end,
aggressive upper mids, saturated but articulate. They were voiced from the
owner's description of the hot channels of a Swedish boutique 120 W head;
no capture of that amp was used or measured.

### Voicing files

`data/amps/*.toml` (built in) and `amps/*.toml` in a pack:

- identity: `id`, `name`, `family` (british, american, modern, clean, chime,
  raw, bass: picks the face), `tagline`, `tubes` (6l6, el34, both, el84,
  solid)
- face colours: `panel`, `face`, `knob`, `lamp`, `logo`, `text` ("#rrggbb")
- tone stack: `stack = "fmv"` with `r1..r4` (ohm) and `c1..c3` (farad), or
  `stack = "active"` with `bass_hz`, `mid_hz`, `treble_hz`, `range_db`,
  `mid_q`; `mid_lo` and `mid_hi` set the Middle knob's range
- power amp: `power_lo`, `power_hi` (drive in dB over the Master knob),
  `sag`, `presence_hz`, `presence_db`, `depth_hz`, `depth_db`, `xfmr_lo`,
  `xfmr_hi`
- `[channel1]` to `[channel4]`: `name`, `trim_db` (level so every channel
  plays at about the same loudness), `tight` (input high pass, Hz),
  `drive_lo` and `drive_hi` (the Gain knob's range in dB), per stage lists
  `gain`, `bias`, `hp`, `lp`, `blocking`, `knee_pos`, `knee_neg`,
  `shelf_hz`, `shelf_db`, and `mid_hz`, `mid_db`, `mid_q`, `bright_hz`,
  `bright_db`, `stack_db`

The parser is a small TOML subset: `key = value`, strings, numbers, lists
of numbers, `[sections]` and `#` comments.

## Cabinets

The cabinet IRs are made by NIRURIG itself, when a cab or mic changes, on a
loader thread: a magnitude model of the speaker (resonance, cone break up,
cap, peaks and roll off from `data/cabs/*.toml`) shaped by each microphone's
type, its position over the cone (centre to edge), distance (0 to 60 cm:
proximity bass, the box and floor reflections, delay) and axis, made minimum
phase (cepstrum), then the two mics blended with the right delay between
them. Every IR is level matched on pink noise (80 Hz to 8 kHz), so moving a
mic changes the tone and not the loudness. A new IR crossfades in over
1024 samples.

| Cab | | Mics |
| --- | --- | --- |
| British 4x12 | closed, 25 W style speakers | Dynamic D7 (a classic dynamic) |
| American 4x12 | closed, tight, big low end | Ribbon R2 (a dark figure 8 ribbon) |
| Open 2x12 | open back, airy | Condenser C4 (a bright condenser) |
| Combo 1x12 | open back combo | |
| Bass 1x15, Bass 8x10 | bass cabinets | |
| Tiny Radio | a small radio speaker (vocals, lo-fi) | |

**User IR** plays any `.wav` (mono or stereo, resampled) from the `ir`
library instead; **Off** skips the cab (for a real cab or another IR
plugin). Cab keys in a pack: `id`, `name`, `speakers`, `size`, `res_hz`,
`res_q`, `hf_hz`, `hf_order`, `cap_hz`, `cap_db`, `peaks_hz`, `peaks_db`,
`peaks_q`, `box_ms`, `box_db`, `spread_m`, `tolex`, `grille`, `piping`, and
`ir = "file.wav"` (in the pack's `irs/`) to use a recorded IR instead of the
model.

## Pedals

Before the amp (oversampled with it): **Ember** (overdrive), **Black Iron**
(distortion), **Grave Fuzz** (fuzz), **Stockholm Saw** (the Swedish
chainsaw sound), **Monolith** (doom fuzz), **Twin Moon** (octave down and up),
**Torch** (boost), **Vise** (compressor), **Tide** (volume swell),
**Permafrost** (freeze: holds a grain of the sound).

In the loop (after the amp): **Mirage** (chorus), **Comet** (flanger),
**Eclipse** (phaser), **Lantern** (tremolo), and Torch, Vise, Tide and
Permafrost. Every pedal has four knobs and a footswitch with a short
crossfade.

A click on a pedal's name, or on an empty slot, opens the pedal picker
over the board: the kinds that slot takes in groups (Drive, Pitch and
dynamics, Modulation, Delay, Reverb) and EMPTY SLOT. A click picks one (a
pedal put in an empty slot is switched on); Escape, the close mark, a
right click or a click elsewhere closes it. The wheel over the name and a
right click on it still step through the kinds.

### Time pedals (1.1)

Four delays and four reverbs, in every slot (before the amp and in the
loop), appended to both type lists:

| Pedal | Type | Knobs | |
| --- | --- | --- | --- |
| **Ferric** | tape delay | TIME, FDBK, MIX, AGE | wow, flutter and drift, a saturating record head, every repeat darker; AGE darkens (7.2 kHz down to 2 kHz), wobbles more and adds a little hiss. FDBK reaches a loop gain of 0.97 at 90 % and 1.15 at 100 %: from about 92 % it runs away into the head's saturation, which holds it (the wet peaks around -6 dBFS at the slot, always under -3). |
| **Quartz** | digital delay | TIME, FDBK, MIX, TONE | exact repeats; TONE is a low pass in the loop from 900 Hz to 20 kHz and off at the top (clean). A time change crossfades over 60 ms. |
| **Aurora** | ambient delay | TIME, FDBK, MIX, DIFFUSE | four allpasses inside the loop, so every repeat smears further into a cloud, a slow light modulation; DIFFUSE sets the smear (allpass gain 0.3 to 0.72), the depth and, in stereo, a crossfeed. |
| **Orbit** | modern delay | TIME, FDBK, MIX, DUCK | band limited repeats (260 Hz to 4.2 kHz) that duck while you play (6 ms attack) and bloom in the gaps (120 ms release); DUCK sets how deep. |
| **Coil** | spring reverb | DWELL, TONE, MIX, DRIP | a three spring tank per channel: each spring a delay line with a dispersive allpass chain (the chirp) and the tank's band limits in its loop; DWELL is an RT60 of 0.6 s to 6 s, DRIP the chirp and how hard transients hit the springs. |
| **Obsidian** | dark plate | DECAY, DARK, MIX, PRE | the shared reverb engine's Plate, dense, darkening as it rings; DECAY 0.6 s to 12 s, DARK takes the high decay and a high cut down (10 kHz to 1.6 kHz), PRE a pre-delay of 0 to 250 ms. |
| **Nebula** | cloud reverb | DECAY, TONE, MIX, BLOOM | the reverb engine's Abyss at full size, a huge moving cloud; DECAY 2 s to 30 s, BLOOM a slow swell in (up to 1.2 s) and more movement. |
| **Wraith** | reverse reverb | LENGTH, TONE, MIX, DENSITY | a hall played backwards in overlapping windows: every note comes back as a rising ghost; LENGTH 150 ms to 2.5 s, DENSITY the hall's decay and size. |

TIME on the delays is exponential: 20 ms at 0, about 450 ms at 50 %, 1.4 s
at 70 % and 10 s at 100 % (the knob shows the time). Below 100 % FDBK every
delay's tail dies away (Ferric: below about 92 %); Quartz, Aurora and Orbit
at 100 % hold their repeats, limited just under full scale. MIX: dry and
wet both full at 50 %, dry only at 0, wet only at 100. Each reverb's wet sits
about 3 dB under the dry at noon.

Bypass keeps the trails: the input fades out over 10 ms and the echoes or
the reverb ring on. Changing the type starts the new pedal clean.

The time pedals run at the host rate. In a slot before the amp the
oversampled signal goes down to the host rate for the effect and its wet
comes back up (the dry stays at the oversampled rate); in the loop they
run on the amp's side, in stereo in DUAL. A slot before the amp is mono, a
loop slot has two lines. Every slot holds a ten second line, the spring
and a reverb from the start (about 17 MB per instance at 48 kHz for the six
slots), so nothing is allocated while playing (a test counts it).

Preset keys: the slot's type by name, `p1_type = "Ferric (tape delay)"`
(also `"Quartz (digital delay)"`, `"Aurora (ambient delay)"`, `"Orbit
(modern delay)"`, `"Coil (spring reverb)"`, `"Obsidian (dark plate)"`,
`"Nebula (cloud reverb)"`, `"Wraith (reverse reverb)"`), then `p1_a` to
`p1_d` (0 to 100) in the knob order above; `l1_` and `l2_` for the loop.

## The post delay

Types: Tape, Multi, BBD, Digital and Reverse (NIRUDELAY's echo engine, as
in 1.0), and since 1.1 **Ambient** and **Modern** (the delay pedals'
engine: Aurora's and Orbit's voices, in stereo). Parameters appended in
1.1, after every older one:

- `dly_char` (Character, 0 to 100 %, default 20): the echo engine's Age for
  the first five types (1.0 had it fixed at 20 %, so old presets sound the
  same), Diffuse for Ambient, Duck for Modern.
- `dly_stereo` (Mono, Stereo, Ping-pong, Wide; default Stereo, the fixed
  1.0 setting).
- `dly_long` (Long x5, default off): Delay Time times five, up to 10 s,
  and synced times up to 10 s (off: 2 s free, 4 s synced, as in 1.0).
  Delay Time itself keeps its 20 ms to 2 s range so saved automation of it
  means the same in every host.

```toml
dly_on = "On"
dly_mode = "Ambient"
dly_time = 1400       # x5 with Long: 7 s
dly_long = "On"
dly_fb = 70
dly_char = 80         # Diffuse
dly_stereo = "Ping-pong"
```

The echo engine is made with room for 10 s (`Echo::with_max`) and plays
1.0's limits until Long raises them, so every 1.0 setting renders to the
same samples. Switching between an echo type and Ambient or Modern lets
the other engine's tail ring out.

## Presets

28 factory presets, all level matched to about -18 dBFS RMS on a test riff:

- the owner's: Metal Mara, Metal Mess, Metal Z, Metal Black, Mercy, Fields
  Dist, Fields Clean, Fields Ambient
- guitar: Saw Sweden, Doom Ember, Cold Wave, Velvet Crypt, Frozen Lake, Fog
  Bank, Runestone, Glass Drone, Drone Wall, Void, Distant Bells
- bass: Bass Goth, Bass Grind, Bass Clean DI, Bass Fuzz
- voice: Radio Voice, Industrial Vox, Megaphone
- synth: Synth Through Stack
- Init

The owner's presets are interpretations of their names; they want the
owner's ears.

## The standalone app

`nirurig` (in the application menu as NIRURIG) plays the guitar on the
audio input through the same rig, presets, packs and pages as the plugin,
out through JACK (PipeWire) or ALSA. The host is the shared `niruapp`, like
NIRUDRONE's and NIRUPULSE's apps; for an effect it opens a duplex stream.

```
nirurig [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
        [--input ID] [--input-mode left|right|mono|stereo]
        [--buffer FRAMES] [--record FILE.wav] [--list-devices]
        [--list-inputs] [--version]
```

The rig hears input 1 (left) on both sides unless `--input-mode` says
otherwise; `--input` picks a capture device from `--list-inputs` (default:
the first physical inputs). Both are kept in
`~/.config/nirux-audio/nirurig/app.conf` (`input =`, `input_mode =`), next
to the session. In the window, the gear menu chooses them too (AUDIO
INPUT, INPUT CHANNELS) and the output (AUDIO OUTPUT), and keeps the choice
in the same file. A buffer of 64 or 128 frames keeps the delay from string to
speaker short. RECORD writes the output to `~/Music/NIRURIG`.

## Packs

A pack is a folder in `~/.local/share/nirux-audio/packs/<pack>/`:

```
pack.toml          name, version, requires, author
presets/*.toml     NIRURIG presets
amps/*.toml        amp voicings (as above)
cabs/*.toml        cab voicings
irs/*.wav          IRs the cabs name
```

```toml
name = "Northern Doom"
version = "1.0.0"
requires = "nirurig >= 1.0"
author = "..."
```

`requires` takes `nirurig >= X.Y[.Z]` or `nirurig = X.Y[.Z]`. A pack this
NIRURIG cannot use is listed on POST with the reason ("needs NIRURIG 1.2 or
newer (this is 1.0.0)") and left out: its presets, amps and cabs do not
load. A usable pack's presets appear in the browser as a category of their
own (a link in the user preset folder that NIRURIG keeps up to date). A pack
copied in while the host runs shows up within a few seconds while the
preset list is open: no restart needed. A
preset uses a pack amp with `amp = "Pack Amp"` and the string
`pack_amp = "<pack folder>/<amp id>"` (the same for `cab = "Pack Cab"` and
`pack_cab`). The built in pack is compiled into the plugin.

### Releasing a pack (spec)

Packs are released like the piano samples (`piano-salamander-1`): a GitHub
release in nirux-audio that is not a version, so the release cleanup keeps
it.

- Tag `rig-pack-<id>-<n>` (for example `rig-pack-northern-doom-1`), title
  "NIRURIG pack: Northern Doom 1", marked not latest.
- One asset `<id>-<n>.tar.zst` holding the pack folder, and its `.minisig`
  signed with the NIRUX release key; the notes give the pack's `requires`.
- A new version of a pack is a new release (`-2`); the old one stays while
  a pinned NIRUX needs it.

NIRUX fetch (spec only, not built yet): `nirux audio packs` lists the
releases tagged `rig-pack-*`; `nirux audio pack get <id>` downloads the
newest, checks the signature, refuses it when its `requires` is newer than
the installed NIRURIG (and says which NIRURIG it needs), unpacks it into
`~/.local/share/nirux-audio/packs/<id>/` (replacing an older copy only
after the new one unpacks) and prints what it added. `nirux audio pack
remove <id>` deletes the folder. A plugin instance reads the packs when it
starts, so a new pack shows in the next instance (or after reopening the
project).

## Real time

Nothing on the audio thread allocates, locks or waits. The cab IRs, NAM
captures, user IRs and pack voicings are built or read on the loader thread
and handed over through lock free mailboxes; the old one goes back to the
loader to be freed. Renders for export (offline) build them on the spot,
so a render is the same every time.

Latency is 0 for the modelled amps and the generated cabs (minimum phase
IRs, and the oversampler's filters have no look ahead). A NAM capture
reports its engine's latency, only while NAM Capture is chosen.

## Measurements

See the report in the 1.6.2 build notes; the tests (`cargo test -p
nirurig`) check them on every build:

- every preset within 3 dB of -18 dBFS RMS on the test riff
- high gain presets: less than -30 dB of their energy above 8 kHz and less
  than -20 dB below 60 Hz
- aliasing of a 2489 Hz sine through FJORD Hotter: below -55 dB at 4x,
  below -38 dB at 2x
- noise floor with the gate open and no input: below -70 dBFS
- automation of every knob without clicks, the same render at any block
  size, state round trips

## Left out of 1.0

- A standalone app (the NIRUX audio apps are for instruments).
- Cab sims other than the generated ones and the user IR (a spring reverb
  came in 1.1 as the Coil pedal).
- LV2 (the plugin loads files).
- Skin colour files in packs: an amp's voicing carries its colours.
- The FULL view is split in two tabs, RIG and POST, to stay readable.
