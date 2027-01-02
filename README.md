# NIRUX AUDIO

Audio plugins for the NIRUX desktop and every Linux DAW: native CLAP, VST3
and LV2, light on the CPU, and with one recognisable NIRUX look that follows
your desktop theme. Made for dark, heavy music (doom, death, dark ambient,
death industrial, ritual percussion) and just as much at home on ordinary
tracks and mixes.

**Status: 0.71.0 (NIRUDAW 1.21.0: NIRUDDS, NIRUOMEN DUNGEON mode and the DUNGEON strip kits, MIDI take recovery, gapless MP3 and Ogg drops, STEM SPLIT, perf tools that need real time; 1.20.0: take recovery and a second copy while recording, FREE TIME recording, four references with COMPARE and a reference library, LISTEN monitor modes, STRIP KITS, NIRUSMARTEQ; 1.19.0: per-plugin CPU, console returns and ROUTING, markers, ripple, razor, lock, action chains, one Export panel with genre masters and deliverables (Bandcamp, streaming, MP3 320, CD, vinyl, tape), SAMPLE MY INSTRUMENT, the media explorer; 1.18.0: anticipative rendering, off by default; 1.17.0: the real-time shield, the project rate, CPU at full speed, the NIRUDAW library in NIRUVAULT, LIMB CHECK, FIT TO KIT, perf runs that leave PipeWire running; 1.16.2: quitting always ends the engine; 1.16.1: PLAY and RECORD buffer that really run, worker threads early at 128 frames, drum rows that scroll; 1.16.0 and NIRUDRUMS 2.0: every NIRU drum pack, KIT OUTPUTS, BAKE TO AUDIO, DRUMMER; 1.15.1: the audio thread seen as real time, sleeping plugins checked apart; 1.15.0: recording at 128 frames through plugins, real-time worker threads, CPUs kept awake while sound runs, nirudaw rtbench), forty-three plugins, the NIRUDAW app and the NIRUMASTERLAB, NIRURACK, NIRUDAMB, NIRU 4T DARKNESS, NIRUPULSE, NIRUDRONE and NIRUSVARTSYNTH apps** · Part of the [NIRUX](https://github.com/nirucon/nirux) suite · [MIT License](LICENSE)

![NIRUVERB in Niru Noir](docs/screenshots/niruverb.png)

| Plugin | What it is | Formats |
| --- | --- | --- |
| [NIRUTAPE](#nirutape) | Warm vintage tape saturation and compression | CLAP, VST3, LV2 |
| [NIRUVERB](#niruverb) | Dark reverb: rooms and plates to cathedrals, caves and the abyss | CLAP, VST3, LV2 |
| [NIRUDELAY](#nirudelay) | Tape, multi-head, bucket brigade, digital and reverse echo | CLAP, VST3, LV2 |
| [NIRUEQ](#nirueq) | Vintage and modern equaliser with a curve and an analyser | CLAP, VST3, LV2 |
| [NIRUFX](#nirufx) | Chorus, ensemble, flanger, phaser, vibrato, tremolo, rotary, ring, drift and tempo sweeps | CLAP, VST3, LV2 |
| [NIRUVOC](#niruvoc) | Vocal chain: resonance suppressor, de-esser, consonant tamer, leveller | CLAP, VST3, LV2 |
| [NIRUNAM](#nirunam) | Neural Amp Modeler (NAM) player with cabinet IRs and a TONE3000 library | CLAP, VST3 |
| [NIRURIG](#nirurig) | Guitar rig: pedals, modelled tube amps, cabinets with placed mics, post effects and preset packs | CLAP, VST3 |
| [NIRURACK](#nirurack) | A rack of captured analog outboard gear (preamps, compressors' colour, tape, bus and master), level matched | CLAP, VST3 |
| [NIRUMASTER](#nirumaster) | Mastering chain with loudness metering and a true-peak limiter | CLAP, VST3, LV2 |
| [NIRUDARK](#nirudark) | Obscure dark ambient and death industrial effects for anything | CLAP, VST3, LV2 |
| [NIRUSYNTH](#nirusynth) | Synthesizer for dark ambient, death industrial, pagan ambient and noir | CLAP, VST3 (instrument) |
| [NIRUBEAT](#nirubeat) | Ritual drum machine with its own sequencer, separate outputs and sample kits made from your drum machine samples | CLAP, VST3 (instrument) |
| [NIRUTUNE](#nirutune) | Natural pitch correction, live or edited note by note | CLAP, VST3 |
| [NIRUMIX](#nirumix) | Mix assistant: every track's balance, frequencies and masking, with fixes and optional AI advice | CLAP, VST3 |
| [NIRUSAMPLE](#nirusample) | Sampler, granular instrument, recorder and sample editor with printed effects and a sample library | CLAP, VST3 (instrument) |
| [NIRUSPACE](#niruspace) | Convolution reverb with your own impulse responses, and a tool to record them | CLAP, VST3 |
| [NIRUGATE](#nirugate) | Gate, transient shaper and ducker with a sidechain input and a tempo pump | CLAP, VST3 |
| [NIRUTUNER](#nirutuner) | Strobe tuner for guitar and bass with 25 tunings | CLAP, VST3, LV2 |
| [NIRUDRONE](#nirudrone) | Generative drone instrument: living drones from one key or a chord, five macros, and the Arc that turns a held chord into a whole piece over minutes, in a DAW or as a standalone app | App, CLAP, VST3 (instrument) |
| [NIRUDIST](#nirudist) | Eleven oversampled distortion, fuzz and overdrive circuits | CLAP, VST3, LV2 |
| [NIRULOFI](#nirulofi) | Lo-fi media and devices: radio, phone, vinyl, sampler, broken media | CLAP, VST3, LV2 |
| [NIRUCOMP](#nirucomp) | Compressor with Clean, FET, Opto, Tube and Smash characters, sidechain and parallel mix | CLAP, VST3 |
| [NIRUSOUNDSCAPES](#nirusoundscapes) | Synthesized dark choirs, strings, brass and textures | CLAP, VST3 (instrument) |
| [NIRUMOOD](#nirumood) | Classic ladder-filter analog synthesizer with tempo sweeps and an arpeggiator | CLAP, VST3 (instrument) |
| [NIRUSTRIP](#nirustrip) | Vintage console channel strip: eight desks, preamp, transformers, EQ and dynamics | CLAP, VST3, LV2 |
| [NIRUDRUMS](#nirudrums) | Sampled acoustic drums with multi-mic kits, a human drummer, 15 outputs and SFZ kits of your drum machines | CLAP, VST3 (instrument) |
| [NIRUMASTERLAB](#nirumasterlab) | Mastering suite: an app for albums (timeline, CD markers, inserts, deliverables for digital, CD/DDP, vinyl and tape, CD burning) and a master bus plugin with eight macros | App, CLAP, VST3 |
| [NIRUUTIL](#niruutil) | Utility and meters: gain, polarity, channels, M/S, width, bass mono, loudness, true peak, correlation, spectrum and vectorscope | CLAP, VST3, LV2 |
| [NIRUREPAIR](#nirurepair) | Audio repair: spectral denoise with learn, hum removal, de-click, de-crackle, de-plosive and de-clip | CLAP, VST3 |
| [NIRUSHAPE](#nirushape) | Drawn volume, filter and pan shapes, trance gate, stutter and envelope follower, tempo synced or restarted by hits | CLAP, VST3 |
| [NIRUREF](#niruref) | Reference tracks: loudness-matched A/B with your mix, tonal balance, loudness, dynamics, width and plain guidance | CLAP, VST3 |
| [NIRUKEYS](#nirukeys) | Keyboard instruments: modelled grand and upright piano, a sampled grand (optional download), tine and reed electric pianos, tonewheel organ with a rotary speaker, and tape choir, strings and flute | CLAP, VST3 (instrument) |
| [NIRUDAMB](#nirudamb) | Dark ambient scene console: six layered channels (drones, choirs, strings, brass, metal, sub, textures, your samples, the input) and PULSE, a dark rhythm channel, morphing scenes and set lists, played live from a keyboard or a laptop in a DAW or as a standalone app | App, CLAP, VST3 (instrument) |
| [NIRU 4T DARKNESS](#niru-4t-darkness) | Four-track composing instrument: eleven deep sources (abyss, choir, bowed metal, felt piano, vibraphone, strings, muted brass, upright bass, wavetables, tape loops, atmospheres), a cassette console with a huge reverb and tape delay, morphing snapshots and four-track bounce, in a DAW or as a standalone app | App, CLAP, VST3 (instrument) |
| [NIRUDECAY](#nirudecay) | A captured loop that wears out pass by pass, like an old tape loop, until only a ghost remains: four media, minutes or passes, generation loss, kept in the project | CLAP, VST3 |
| [NIRUOMEN](#niruomen) | Slow generative composer: dark melodies, voice-led chords, a bass line and a pedal tone in a key, as MIDI on four channels, seeded and reproducible | CLAP, VST3 (MIDI effect) |
| [NIRUPULSE](#nirupulse) | Big ambient percussion: every hit a small soundscape (up to twelve players, near or far across a valley, a swell that lands on the beat), eight pads of synthesized skins, metal, wood, bone, earth, weather and noir or your own samples, in a DAW or as a standalone app | App, CLAP, VST3 (instrument) |
| [NIRUSVARTSYNTH](#nirusvartsynth) | Dark instrument where the room is the instrument: eight impossible resonating objects struck, bowed, scraped or breathed, a bed and a melody part, a shadow of noise with the notes carved out of it, a ghost that plays your phrases back half forgotten, in a DAW or as a standalone app | App, CLAP, VST3 (instrument) |
| [NIRUBASS](#nirubass) | Modelled electric bass: P-Bass (fingers, pick, flatwounds), Rickenbacker (fingers, pick), Jazz Bass and fretless in E, B and F# standard with four or five strings, played from MIDI by a bassist that chooses strings and frets; a clean DI for NIRURIG | CLAP, VST3 (instrument) |
| [NIRUTRIGGER](#nirutrigger) | Drum and percussion trigger: finds the hits in a track and layers or replaces them with samples, a kit piece or synthesized SUB, NOISE, TOM TONE, CLICK and BOOM layers, sample exact; eight slots, LEARN or AUTO to split congas or a kit mic into sounds, sidechain key against bleed | CLAP, VST3, LV2 |
| [NIRUSMARTEQ](#nirusmarteq) | An EQ that listens: pick the channel's role (vocal, scream, guitar, bass, kick, frame drum, drone and more) and its genre (black metal, doom, post-black, dark ambient and death industrial, ambient, pagan), LEARN 15 seconds and get a few bands with a reason each; AMOUNT, level matched A/B, KEEP, your own styles | CLAP, VST3 |
| [NIRUDDS](#nirudds) | Dungeon synth ROMpler: sixteen parts on MIDI channels 1 to 16 playing a ROM of 153 voices of its own (organs, choirs, strings, brass, winds, harpsichords and lutes, bells, war drums, dark pads, atmospheres and a heavy bank), four 80s and 90s machine eras, dark 90s reverbs, a cassette master, your own SFZ, SoundFont, WAV or FLAC per part, an output per part | CLAP, VST3 (instrument) |
| [NIRUDAW](#nirudaw) | The lean DAW of the suite: record, edit, mix and play live with every plugin above hosted inside it; piano roll, mixer, automation, stems, REAPER export, and a Live view for the stage | App |

Every plugin has presets grouped by use, A/B compare, your own presets, and
no latency unless it says so (NIRUVOC's resonance suppressor, NIRUMASTER's
look-ahead and linear-phase EQ, NIRUNAM with a model at another sample
rate, and NIRUREPAIR). Each one costs a few percent of one
CPU core at most; the numbers are in each plugin's notes.

## NIRUTAPE

![NIRUTAPE](docs/screenshots/nirutape.png)

A tape machine for single instruments, vocals and the mix bus: Input, Drive,
Bias, Compression, Tape (Warm, Hot, Clean), Speed (7.5, 15, 30 ips), Age, Wow,
Hiss, Mix, Output, Auto gain and Quality (Eco, Mix, Render). The tape stage is
a hysteresis model and an asymmetric curve between record and playback
equalisation, oversampled without latency. 25 presets from Vocal Warmth and 4-Track Demo 1987 to
Broken Four-Track and Cassette Release Master. [Notes](plugins/nirutape/src/tape.rs)

## NIRUVERB

An algorithmic reverb with seven spaces: Room, Chamber, Plate, Hall,
Cathedral, Cave and Abyss, with decays from 0.2 to 60 seconds. A 16-line
feedback network with slow, drifting modulation keeps even minute-long tails
dense and free of ringing. Separate low and high decay, early reflections,
pre-delay, a pitch layer in the tail (an octave down, an octave up or a
fifth), Freeze, Ducking, Drive inside the tank, Width, Low cut and High cut.
The display draws the decay per band and the live wet level. Swell builds
the tail up like a reverse reverb, without latency. 25 presets such
as Cathedral of Ash, Bone Cave, The Abyss, Frozen Choir and Ritual Drums.
[Notes](plugins/niruverb/NOTES.md)

## NIRUDELAY

![NIRUDELAY](docs/screenshots/nirudelay.png)

Echo with a vintage heart. Tape saturates and darkens every repeat and glides
in pitch when you change the time; Multi has three playback heads in seven
combinations; BBD gets darker and grittier as the delay grows; Digital is
clean; Reverse plays backwards. Time in ms or synced to the tempo, Feedback up
to 120 % with bounded self-oscillation, Freeze, Ping-pong and Wide stereo,
Wow, Age, Drive, Diffusion and Ducking. 26 presets from Slapback to Funeral
Bells. [Notes](plugins/nirudelay/NOTES.md)

## NIRUEQ

![NIRUEQ](docs/screenshots/nirueq.png)

Low cut (up to 48 dB/oct), a vintage low band whose Boost and Atten together
give the classic passive-EQ low end, two bells, a high shelf or bell with air
frequencies, and a high cut. The bells and shelves follow the analog curves
all the way to the top (no squeezing near Nyquist). Both bells can be
dynamic: Dynamic sets how far a bell moves (cut or boost) when its band gets
loud, Dyn thr where it starts, so harshness or mud is only touched when it
is there. Character Clean, Console, Tube or Tape with Drive, Stereo, Mid or
Side processing, and Auto gain. A large display shows the curve over a live
spectrum. 27 presets for vocals, drums, guitars, bass and the mix bus, among
them Dynamic De-harsh and Dynamic Mud Control. [Notes](plugins/nirueq/NOTES.md)

## NIRUFX

![NIRUFX](docs/screenshots/nirufx.png)

One plugin for the whole modulation family: Chorus, Ensemble, Flanger
(classic, through-zero, twin), Phaser (4, 8 or 12 stages), Vibrato, Tremolo
(amplitude, harmonic, pan), Rotary (slow, fast, brake), Ring and Drift (slow,
seasick tape wobble). Rate in Hz or synced and phase-locked to the song,
Shape, Spread, Feedback, Vintage character with darkening and grit, and Low
keep so the bass stays solid. Sweep mode is a tempo-locked auto-filter
(ladder, low, band, high, notch, phaser or vowel) with step patterns, a
3-3-2 gate, sample and hold, an Input trigger that restarts it on every hit
and an envelope for auto-wah. Mode changes crossfade. 44 presets.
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

26 presets from Death Growl and Doom Chant to Harsh S and T Control, Even
Takes and Podcast Voice. The suppressor adds 22 ms of latency (12 ms in Low
latency mode), reported to the DAW. [Notes](plugins/niruvoc/NOTES.md)

## NIRUNAM

![NIRUNAM](docs/screenshots/nirunam.png)

Plays Neural Amp Modeler models (`.nam`, as shared on
[tone3000.com](https://www.tone3000.com)): WaveNet in every size, A2, LSTM,
ConvNet and Linear. Click the model or cabinet field to open the file
browser: load a `.nam` or an impulse response (`.wav`) from anywhere, copy
it into your library, import a downloaded zip in one go, or open
tone3000.com from the places. Input, Gate, Tight, an amp-style Bass,
Mid, Treble and Presence, cabinet IR with High cut, Normalize (models play at
the same level), Mix and Mono or Stereo. A standard WaveNet costs about 3 %
of one core. Models and IRs live in `~/.local/share/nirux-audio/nam` and
`~/.local/share/nirux-audio/ir`. CLAP and VST3 only.
[Notes](plugins/nirunam/NOTES.md)

## NIRURIG

![NIRURIG](docs/screenshots/nirurig.png)

A whole amp rig in one plugin, for guitar first and just as usable on bass,
synths and vocals: input with a tuner and gate, up to four pedals (Ember,
Black Iron, Grave Fuzz, Stockholm Saw, Monolith, Twin Moon and more), seven
modelled tube amps (oversampled triode stages, the tone stack of each
family, a power amp with sag, presence and depth), an effects loop, a
cabinet with two microphones you drag over the cone, a user IR or a NAM
capture, then modulation, delay, reverb and room, and DUAL for two amps
left and right. Four delay pedals (tape, digital, ambient and modern, up to
10 s) and four reverb pedals (spring, dark plate, cloud and reverse) fit any
slot. Amps and cabs are TOML voicings, so preset packs in
`~/.local/share/nirux-audio/packs` can add amps, cabs and presets. 28 level
matched presets from Metal Z and Saw Sweden to Bass Goth, Fog Bank and Radio
Voice, in a browser with favorites, recent presets, a column per pack, folding
categories and a search over names and descriptions. SIMPLE view with four
big knobs, RIG and POST for everything. Made to play live too (1.4): MIDI
control with LEARN on every control and ready profiles for the Behringer
FCB1010, Morningstar MC6 and MC8, M-Vave Chocolate, Line 6 FBV and generic
boards, banks of 4, 5 or 10 and set lists of songs and scenes, preset
switches without a gap (every capture of the bank preloaded, a short
crossfade, delay and reverb tails spilling over), a Howl wah for an
expression pedal and a stage view readable from two metres. DUAL lines its
two sides up so they keep their body in mono. No
latency (a NAM capture reports its own). CLAP and VST3 only.
[Notes](plugins/nirurig/NOTES.md)

## NIRURACK

![NIRURACK](docs/screenshots/nirurack.png)

A rack of captured analog outboard gear for mixing single instruments,
folder and bus tracks and the master: four slots in series, each a unit
(preamps and channel strips such as the Neve 1073, API 512c and UA 610, the
colour of compressors such as the LA-2A and 1176, tape machines, bus and
master processors such as the Fatso, GSSL and Pultec) played from its Neural
Amp Modeler captures, with the unit's settings a click or a wheel turn away.
Input, Drive (pushes the unit harder at the same level), Output, a latency
aligned Mix and bypass per slot, COLOUR ONLY on compressors (a capture keeps
the tone, not the movement). Every capture is measured once at -18 dBFS and
played at that level, so switching units changes the colour and not the
loudness, and A/B against the dry signal (Ctrl+B) is level matched. Stereo
pairs play as true stereo, everything else as linked dual mono. The plugin
ships without captures: the units come from rack packs (on NIRUX machines
the 40 unit `nirurack-outboard` pack), your own `.nam` files in
`~/.local/share/nirux-audio/rack/user/`, and ADD FROM TONE3000, which
searches TONE3000's outboard captures and adds the one you pick (for your
own use, credited). A unit browser with categories, search and favourites,
25 chains from Vocal Vintage to Drum Bus Fatso, Mix Bus SSL and Master
Tape, the cost per slot on screen, a standalone app. CLAP and VST3 only.
[Notes](plugins/nirurack/NOTES.md)

## NIRUMASTER

![NIRUMASTER](docs/screenshots/nirumaster.png)

A mastering chain for the master bus, in signal order, every section with
its own On switch: EQ (tilt, low cut up to 48 dB/oct, low shelf, air; minimum
or linear phase), a three-band multiband compressor with phase-coherent
crossovers and solo, a glue compressor (ratio 1.5, 2 or 4, auto release,
sidechain high-pass, mix), tape or tube saturation, stereo width with mono
bass below a frequency, a clipper that can shave the sharpest peaks before
the limiter (Clip: off by default; at 100 % it clips at the ceiling), a
true-peak limiter (default ceiling -1 dBTP) and TPDF dither to 24 or 16 bits with optional noise shaping. The display shows
BS.1770 loudness (momentary, short-term, integrated, LRA), true peak, a 60 s
history, gain reduction per stage and correlation, against a target
(Streaming, Loud, Club, Vinyl, Dynamic). Compare plays the input either
matched in loudness or bypassed, so you judge the sound and not the volume.
2.7 ms of latency (109 ms with linear phase). 25 presets from Transparent
Master to Death Industrial Crush, among them Clipped Loud and Punchy Clip
Stream. [Notes](plugins/nirumaster/NOTES.md)

## NIRUDARK

![NIRUDARK](docs/screenshots/nirudark.png)

Obscure effects to make anything dirty, murky, ritual and vast: drums,
percussion, synths, vocals. Four slots in series, each holding one of eleven
modules: Grain Cloud (granular cloud and freeze), Smear (fog), Abyss Pitch
(down to two octaves, with formants and growl), Metal (tuned pipes, chains,
bells and tanks), Catacomb (stone and iron spaces), Rust (fuzz, a starved
transistor, bit and rate crushing), Ritual Voice (vowel filter), Reverse
Swell, Static (wind, crackle, hum, distant radio), Tremor (throb, sub,
rumble) and Spectral Freeze (the spectrum held for ever, smeared in time,
blurred in pitch and scattered in phase; its wet sound comes 43 ms late,
like a short pre-delay). Darkness pushes everything darker at once; Mutate
rolls new settings within musical limits. 31 presets such as Iron Lung
Drums, Catacomb Chant, Black Mass Choir, Void Drone and Endless Moment. No
latency.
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
reverb built in. Ten more wavetables for pagan, goth and lofi sounds (throat singing, a
bowed lyre, hurdy-gurdy, birch horn and lur, tape choir, glass, shortwave
radio, a full cathedral organ, cello and early PCM) and tape Age and Wow.
65 presets such as Cathedral Drone, Ash Choir, Throat Singer, Bronze Lur,
Cold Wave Bass, Smoky Tines and Funeral Bells, and an arpeggiator with a
16-step sequencer locked to the song (192 presets in all, with a tempo-locked Sweep stage and a Sweeps and Pulses bank; from dark ambient, 80s goth, Satie pianos and retro SID to death industrial, pagan, doom, dungeon synth and cinematic; the menu opens by category). [Notes](plugins/nirusynth/NOTES.md)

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
glue and tape on the master. 29 kits, from Ritual, Foundry,
Gothic 1983 and Funeral Doom to the add-on kits Bone Orchard, Monolith,
Northern Fires, Stone Circle, Iron Forge Rite, Cold Cathedral 1984, Neon
Funeral, Ambient Temple 1993, Smoke Room Noir and Tape Ghosts, with new
sounds such as a tape kick, odaiko, distant thunder, an 80s gated plate
snare, a bending bodhran, slate, metal scrapes, antler rattles, brushes and
a tam-tam roll. Each voice shows its MIDI note, and a REAPER note-name
file is installed for a drum view in the MIDI editor. A mixer view has
every voice's fader, meter, pan, room, mute and solo; patterns export as
MIDI files to drag into REAPER; a song chain plays patterns in order.

A kit is sounds only: choosing one never touches your patterns, and a new
NIRUBEAT starts with an empty grid, so it plays your REAPER MIDI and nothing
else. The PATTERNS view loads grooves when you want them: every kit's own
patterns, nine genre packs (Doom Half-Time, Funeral Doom, EBM, Martial
Industrial, Goth 4/4, 80s Drum Machine, Ritual and Tribal, Death Industrial,
Odd Meters) and your own saved patterns, one pattern at a time or all eight.
The fat kits Slaughter Hall, Black Basilica, Velvet Doom and Gated Cathedral
1985 bring layered doom kicks and snares, a gated cannon snare, timpani, a
taiko ensemble, an orchestral bass drum, floor toms and swelling cymbals.

Since 0.10 a kit can be made of samples. A kit then carries the sample of
each voice together with every knob (level, tune, decay, tone and so on),
and SAVE stores the samples with your kit. A kit without samples (every
factory kit) sets the voices back to their synthesised sound, so each kit
is complete on its own. The LCD says how many voices play samples (and how
many files are missing), the voice column marks them with S (and ! for a
missing file), and the voice panel says SAMPLE, SYNTH or NO FILE. A missing
file never stops anything: that voice plays its synthesised sound and the
LCD names the file. Next to the voice sample, `< 3/40 >` steps the selected
voice through the other samples of its kind in the same folder (every kick
for the Kick voice) and plays each one at once, so you can audition forty
kicks without leaving the kit and then SAVE the result as your own.

![NIRUBEAT with a sample kit](docs/screenshots/nirubeat-samples.png)

### Add your own kits

There are three ways, and none needs a new NIRUBEAT:

1. **Make kits from a whole collection.** Put your drum machine samples in
   `~/Music/Drum-machines/<Group>/<Machine>/` (WAV files, sets and kit
   folders inside a machine are fine) and run:

   ```sh
   nirux-audio kits
   ```

   It makes a NIRUBEAT kit for every machine (one per set, such as Set1 to
   Set3, and up to eight for a machine with many sounds) in the kit menu
   under "Vintage: <Group>", and an SFZ file per machine for NIRUDRUMS. It
   prints a table of every kit with the voices it filled, the files it read
   and any warnings. Run it again whenever you add samples: it updates the
   kits it made and keeps every kit you changed (`--force` replaces those
   too, `--dry-run` only shows what it would do, `--root DIR` reads another
   folder, `--voices` lists the sample of each voice).
2. **Make one kit from a folder.** Click MAKE KIT FROM FOLDER in the voice
   panel, find a folder of WAV files in the file browser (your places,
   search and favourites work here too; click a file to hear it) and
   press USE THIS FOLDER. NIRUBEAT maps the files to its voices and loads
   the kit; change what you like and SAVE it.
3. **Drop a kit file in.** Kits are small text files in
   `~/.local/share/nirux-audio/presets/nirubeat/` (subfolders become
   categories). A file you put there shows up the next time you open the
   kit menu. Sample paths may be absolute, start with `~/`, or be relative
   to the kit file's own folder:

   ```toml
   name = "My Machine"
   category = "Vintage: Mine"
   [strings]
   sample_kick = "~/Music/Drum-machines/Mine/My Machine/BD01.wav"
   sample_snare = "samples/SD.wav"
   [params]
   kick_level = -6
   snare_tune = -2
   ```

   The voices are `sample_kick`, `sample_war`, `sample_snare`,
   `sample_clap`, `sample_tom_low`, `sample_tom_high`, `sample_frame`,
   `sample_hat_closed`, `sample_hat_open`, `sample_metal`, `sample_chain`
   and `sample_gong`; any parameter left out keeps its default.

![Sample kits in NIRUBEAT's kit menu](docs/screenshots/nirubeat-kits.png)

How files find their voice: names such as BD, Kick, BassDrum, SD, Snare,
Rim, Clap, CP, CH, OH, HT, MT, LT, Conga, Cowbell, CB, Tamb, Shaker, Crash,
Ride and CY give the kind (files named only by a number are recognised by
their sound). War Drum gets a great drum (taiko, timpani), a floor tom, a
second kick or a low conga; Frame Drum a conga, bongo, rim or tambourine;
Metal a cowbell, agogo or clave; Chain a shaker, maracas or cabasa; Gong a
gong, crash or cymbal. Of many takes of one kind the most typical one is
chosen (the median length of the plainest names; effects, rooms and
rolls come last), every voice gets a level near the synthesised voices, and
a voice with no sample is muted (unmute it to hear its synth). Kits live
on your computer only, made from your own files.

![NIRUBEAT patterns](docs/screenshots/nirubeat-patterns.png)

![NIRUBEAT mixer](docs/screenshots/nirubeat-mixer.png) [Notes](plugins/nirubeat/NOTES.md)

## NIRUTUNE

![NIRUTUNE](docs/screenshots/nirutune.png)

Pitch correction that keeps the singer human. **Live** corrects in real
time: Key and Scale (or Auto key), Amount (60 % keeps character), Speed,
Humanize (long notes keep their natural drift), Vibrato (keep or flatten),
Tolerance and a style switch: Natural, Tight or Hard (the deliberate robot
effect). Breaths and S, T and SH sounds pass untouched, and the shifter
keeps the voice's formants. **Edit** captures a take while the DAW plays and
shows it as notes with their pitch curves: drag a note to another pitch,
straighten its drift, tame its vibrato, split or merge, or snap it with a
double click; it plays back corrected in time with the song and is saved
with the project. 8 to 33 ms of latency depending on the voice range,
reported to the DAW. 18 presets from Natural Vocal and Death Growl Guard to
Hard Tune and Drone Lock. [Notes](plugins/nirutune/NOTES.md)

## NIRUMIX

![NIRUMIX](docs/screenshots/nirumix.png)

Put NIRUMIX last on each track you want in the picture. The instances find
each other inside the DAW and take the track names from it, and every one
shows the whole mix: the spectra of all tracks, where they mask each other,
the level balance against a genre profile (Doom/Sludge, Death industrial,
Dark ambient, Goth rock, Black metal, Folk/Pagan, Rock/Pop), headroom and
low-end mono checks, and concrete suggestions ("Bass masks Kick at 60 Hz").
APPLY sets the fix on that track (Trim, high-pass, four EQ bands, width and
mono bass), UNDO takes it back, and Unmask dips a track only while a more
important one plays in the same range. **ASK AI** can send a text summary of
the mix (never audio, and only after you have seen it and pressed SEND) to
Claude, ChatGPT, DeepSeek or a local OpenAI-compatible server, with your own
key in `~/.config/nirux-audio/ai.toml`; its suggestions can be applied the
same way. Everything else works without AI. [Notes](plugins/nirumix/NOTES.md)

## NIRUSAMPLE

![NIRUSAMPLE](docs/screenshots/nirusample.png)

Load a recording from anywhere with the file browser (see
[Browsing your sounds](#browsing-your-sounds)), or import a zip, and play it: Classic (pitched across the
keyboard, one-shot or looped, reverse), Granular (position, spray, grain
size, density, pitch scatter, freeze, and stretch up to 64 times without
changing the pitch) or Slice (equal parts or cut at the hits, mapped from
C1 upward). Drag start, end, loop and position on the waveform. Voices with
glide, envelope, ladder and state-variable filters, an LFO, drive, tape age
and a dark reverb. Until you load a sample it plays a built-in sound.
22 presets such as Field Drone, Stretched Voice, Scrap Metal Keys and Rust
Rhythm. It loads WAV, FLAC, Ogg Vorbis, MP3 and AIFF (more formats through
ffmpeg when it is installed).

Since 0.9 NIRUSAMPLE is also a small sample studio, on pages next to PLAY:

* **RECORD** from the track's input (a microphone or a turntable through
  the audio interface: arm the track in REAPER with record monitoring on),
  from the desktop (everything that goes to the speakers) or from one
  application only (the browser, without system sounds or chat pings).
  Desktop and application recording go through PipeWire's `pw-record`, so
  no routing is needed in REAPER. Arm with a threshold start, watch the
  level meter and the clip lamp; takes are 32-bit float at the project's
  rate, up to 8 minutes at 48 kHz.
* **EDIT**: zoom and scroll, select (edges snap to zero crossings), cut,
  copy, paste, delete, crop and silence; auto trim, normalize (peak or
  loudness in LUFS), fades with four curves, gain, DC removal, mono and
  stereo, reverse; detect the root note and the tempo, find the best loop
  and bake a crossfade into it; repair with noise reduction learned from a
  selection, a 50/60 Hz hum filter and a vinyl de-clicker. Undo and redo in
  many steps, and the edit plays on the keys at once (Classic, Granular and
  Slice). The original file is never changed.
* **EFFECTS**: 35 effects printed into the selection or the whole sample
  after a preview: EQ, filters, tilt, compressor, limiter, gate, transient
  shaper, drive, tape, exciter, sub bass, lo-fi, bitcrush, ring modulation,
  tremolo, volume envelope, pan and width, stutter, chorus, flanger, phaser,
  delay, tape echo, dark reverb, reverb, convolution with NIRUSPACE's
  impulse responses, reverse reverb, pitch shift and time stretch (each on
  its own), varispeed, granular freeze and smear, formant shift, resonator
  and comb.
* **LIBRARY**: one shared folder, `~/.local/share/nirux-audio/samples/`,
  with a folder per category (Drums, Vocal, Texture, Metal, Field, Vinyl,
  Synth, Loop, Other) and a link `~/Music/NIRUX Samples` so REAPER's Media
  Explorer finds it. Samples are saved as 24-bit WAV with a name, a
  category and free tags; the root note, loop and tempo go into the file
  (smpl and acid chunks), so NIRUSAMPLE maps it right when it is loaded
  again. Search, filter by category and tag, preview, load, rename,
  re-tag and delete (after a second click).

* **PACKS** and the **Multi** play mode: multisampled instruments that you
  record elsewhere (a vintage synth, a pad, an organ) play across the
  keyboard. See [Instrument packs](#instrument-packs-multi) below.

PLAY and LOOP next to the page tabs work on every page, without a MIDI
keyboard: PLAY plays the sample as it is (on EDIT the selection, when there
is one) through the plugin's output, and turns into STOP while it plays.

### Instrument packs (MULTI)

Play mode **Multi** plays an instrument pack: a folder of samples, one or
more per note. The PACKS page lists the packs in the instrument home,
`~/Music/Instruments/NIRU Instruments` (on NIRUX it is synced from the home
server), and in any folder you add with OTHER FOLDER.... Pick one and press
LOAD (or double-click it): the mode switches to Multi and the pack brings
its own release, glide, mono and sustain settings.

A pack is read in this order:

1. a ready `.sfz` in its top folder, used as it is (`sample`, `lokey`,
   `hikey`, `pitch_keycenter`, `lovel`, `hivel`, `seq_length`,
   `seq_position`, `loop_mode`, `loop_start`, `loop_end`, `ampeg_release`,
   `tune`, `transpose`, `volume`, `offset`, `group`, `off_by`); several
   `.sfz` files are several articulations;
2. else files named `<NAME>_<NOTE>_v<LAYER>_rr<TAKE>.flac` (or `.wav`),
   with `C4` = MIDI 60, `v1` the softest layer and `rr` the round robin
   take (both left out when there is one), plus an optional `pack.toml`;
3. else any folder of files with a note in their name.

Keys between sampled notes play the nearest sample, pitched (a tie goes to
the higher one). Velocity chooses the layer, round robins take turns per
key, and subfolders are articulations: a leading number ("01 Dark") only
orders them and is not shown. The Articulation choice plays one of them,
and WHEEL X-FADE (off by default) lets the mod wheel crossfade all of them
in folder order. The pack name is its folder name without `NIRU-INST-`.
Filter, envelopes, LFO, drive, tape and reverb work on top as usual.

Optional `pack.toml` keys: `name`, `source`, `description`, `tuning`
(440), `mono`, `glide_ms`, `release_ms`, `loop` (`"auto"`, `"none"` or
`"file"`), `sustain` (`"loop"` or `"freeze"`), `modwheel` (articulation
names, a mod wheel set of its own), `loop_crossfade_ms` and a `[loops]`
table (`"FILE.wav" = [start, end]` in frames).

Held notes sustain. A pack's own loops come from the WAV smpl chunk or
`[loops]`; without them (`loop = "auto"`, the default) NIRUSAMPLE finds a
long loop in the held part of each sample: it ends well before the sound
starts to fade for good, starts after the attack, sits on matching zero
crossings and is crossfaded with equal power over 100 to 500 ms. Found
loops are cached in `~/.cache/nirux-audio/nirusample-loops/`, never in the
pack. Sustain **Loop** plays the loop; **Freeze** turns into grains that
slowly scan the loop region, so there is no audible loop. A note let go
inside the loop keeps sustaining while the amp release fades it; one let
go before the loop plays on into the file's own tail. A file that was cut
while it still sounded ends with a short fade. The LOOP panel shows each
sample with its loop and where it starts to decay: AUTO, OFF, XF - and
XF +, and drag a marker to adjust it; changes are saved in the project.

Big packs stream from disk: up to 512 MB (as 32-bit samples) load whole;
bigger ones keep the first 0.15 to 0.5 s of every sample in RAM (and, for
looped samples, everything up to the loop end) and stream the rest. Packs
at another rate are converted when they load. A project keeps its pack
relative to the instrument home, with the absolute path as a fallback, so
it opens on every machine that has the pack; a missing pack says
PACK NOT FOUND and keeps every setting. `~/.config/nirux-audio/instruments.toml`
can set another `home = "..."` and more `[[folder]] path = "..."`.

[Notes](plugins/nirusample/NOTES.md)

![NIRUSAMPLE EDIT page](docs/screenshots/nirusample-edit.png)

## NIRUSPACE

![NIRUSPACE](docs/screenshots/niruspace.png)

Convolution reverb for your own spaces: load an impulse response (WAV, mono,
stereo or true stereo, up to 20 s) or use the six built-in spaces (Stone
Hall, Iron Tank, Tunnel, Chamber, Cathedral, Bunker). Trim, length, decay
reshaping, reverse, pre-delay, filters, width and ducking; zero latency.
CAPTURE records a space yourself: the plugin plays a sweep through your
speaker while your microphone records on the same track, then turns the
recording into an impulse response and loads it. A sweep recorded elsewhere
can be turned into one too. [Notes](plugins/niruspace/NOTES.md)

## NIRUGATE

![NIRUGATE](docs/screenshots/nirugate.png)

A gate and expander (look-ahead, hysteresis, key filter, internal or
sidechain key), a level-independent transient shaper (attack and sustain),
and a ducker keyed from the sidechain, from itself, or a Pump synced to the
tempo. 20 presets from Tight Industrial Kick and Gated Reverb Tail to
Sidechain Duck and Pad Pump. [Notes](plugins/nirugate/NOTES.md)

## NIRUTUNER

![NIRUTUNER](docs/screenshots/nirutuner.png)

A strobe tuner for guitar and bass, accurate to a fraction of a cent from
low A on a five-string bass upward: the note in big retro letters, cents,
a three-band strobe and the target string of 25 tunings (Standard, Drop D,
D and C Standard, Drop C, B Standard, Drop A, open tunings, 7 and 8 strings,
baritone, bass 4 and 5 strings). Reference 415 to 466 Hz, and a mute.
[Notes](plugins/nirutuner/NOTES.md)

## NIRUDRONE

![NIRUDRONE, the MAIN page](docs/screenshots/nirudrone.png)

Pick a preset, hold a key, and it sounds finished. Hold one key or a chord
and the drone lives on its own: 16 partials that breathe and drift
(Harmonic, Hollow, Organum, Stretched or Choir), a sub under the lowest
note, wind and air tuned to the note, bowed metal (bowl, bell, plate,
rust), and since 2.0 a cloud of grains, a decaying choir, an abyss tone
drifting far below, strings singing in feedback and weather (rain, a
howling wind, thunder far off). Slow walks move it over minutes, a Tide
swells it, optional events add distant hits, chimes and swells.

**Five macros** are the main controls, each with a line of text under it:
Darkness, Texture, Motion, Distance and Decay (worn tape, gaps and slow
ruin).

**The Arc** turns the drone into a piece: Descent, Ritual Rising, Storm
and Void, Ebb or Long Night, 3 to 30 minutes or 16 to 256 bars at the
host's tempo. It moves the filter, brings layers in and out, glides a
fifth in, drops the sub a step, thickens the events, freezes, breathes and
falls silent at set moments, which the timeline names ("Descent  04:12 /
12:00  next: the sub drops a step"). It follows the song position, so a
bounce sounds like the playback, and the Seed makes every life
repeatable.

**Key and Scale**: Follow (the default) guesses them from the held notes,
or set them (minor, phrygian, locrian, harmonic minor, double harmonic,
Drone). Played notes always set the pitch; the key only steers what the
drone adds itself (chimes, the Arc's fifth and its moves, the sub's step).

**From a keyboard**: a held chord is a chord drone, the sustain pedal holds
and freezes it, the mod wheel adds Darkness and aftertouch adds Motion.
Every parameter is automatable under a plain name.

Pages MAIN (the life screen, the key, the macros and the Arc), SOUND (each
layer on or off with its level, and the events) and SHAPE (life,
envelope, tone, space, key); a keyboard row at the bottom on every page;
hover help on everything. 57 presets in twelve worlds (Start, Dark
Ambient, Void, Cathedral, Ritual, Pagan, Arctic, Industrial, Goth, Abyss,
Storm, Ruins), all at the same loudness. Projects and presets from 1.x
sound as before. [Notes](plugins/nirudrone/NOTES.md)

![NIRUDRONE, the SOUND page](docs/screenshots/nirudrone-sound.png)

**The app** (`nirudrone`, NIRUDRONE in the menu) is the same instrument
without a DAW: PLAY plays a whole Arc from the key's root with no MIDI at
all, HOLD keeps notes sounding, RECORD writes to `~/Music/NIRUDRONE/`, and
a MIDI input picker sits beside them. The computer keys play notes (Z S X
D C V G B H N J M and comma are C to C, Shift an octave up, the arrow keys
move the octave), printed on the keyboard row. The SETUP page chooses the
output, the buffer and the MIDI input; the last session comes back at the
next start (the first start opens Ashen Procession, ready for PLAY).

![NIRUDRONE, the app](docs/screenshots/nirudrone-app.png)

## NIRUDIST

![NIRUDIST](docs/screenshots/nirudist.png)

Fourteen circuits, each with its own Character: Drive, Distort, Chainsaw (the
Swedish death metal pedal sound), Muff, Fuzz, Velcro, Octave, Bass, Warm,
Industrial and Crush, and three gentle Mix circuits for tracks and buses:
Mix Tape (the lows saturate first), Mix Tube (even harmonics) and Mix
Console (the highs saturate first). A gate and Tight before the drive, Low Keep that keeps
the clean lows of a bass, oversampling (2, 4 or 8 times) with antiderivative
anti-aliasing, and Auto Level so louder does not fool you (Static, the
calibrated level per circuit, or Riding, which follows the input). Put it before
NIRUNAM for guitar and bass, or on synths, drums, vocals and buses.
30 presets such as Swedish Chainsaw, Funeral Doom Fuzz, Sludge Bass,
Industrial Snare Crush, Goth Bass Grit and Mix Tape Glue. [Notes](plugins/nirudist/NOTES.md)

## NIRULOFI

![NIRULOFI](docs/screenshots/nirulofi.png)

Lo-fi beyond tape: a sampler (bits, rate, anti-alias), broken media
(dropouts, stutter like a skipping disc and stretch, on the song's grid and
repeatable with a Seed), a medium (vinyl, shellac, AM radio, shortwave,
codec, film, VHS) with its own generated noise that by default follows the
input and fades out in silence, and a speaker (pocket radio,
phone, intercom, megaphone, walkie-talkie, TV, cabinet). Amount takes it all
from clean to worn. 26 presets such as Numbers Station, Payphone Ghost,
Shellac Choir, Megaphone Sermon and Haunted Radio Pad.
[Notes](plugins/nirulofi/NOTES.md)

## NIRUCOMP

![NIRUCOMP](docs/screenshots/nirucomp.png)

A compressor with five characters: Clean (precise VCA glue), FET (fast and
aggressive, with All-in for the all-buttons smash), Opto (smooth, program
dependent, for vocals and bass), Tube (vari-mu warmth for masters and pads)
and Smash (crushes rooms and lets them breathe back). Punch lets the start
of each hit through, Thick keeps the lows uncompressed, a sidechain key with
high-pass and listen, link, look-ahead, auto release, auto makeup (Static
from the settings, or Riding, which matches the level as it plays) and a
Mix for parallel compression. Bands switches to multiband: low, mid and
high split by phase-coherent crossovers (X low, X high), each compressed on
its own with the same settings and its threshold moved by Low, Mid and High
thr. 39 presets such as Fat Kick, Fat Snare, Room Smash, Parallel Drum
Crush, NIRUBEAT Machine Bus, Kick Pump, Death Growl Wall, Goth Bass Pick,
Funeral Swell, Multiband Mix Bus and Multiband Bass Control. [Notes](plugins/nirucomp/NOTES.md)

## NIRUSOUNDSCAPES

![NIRUSOUNDSCAPES](docs/screenshots/nirusoundscapes.png)

Dark choirs and strings, synthesized: a choir (male, female, SATB, monks or
ghosts) singing vowels that morph from OO to EE, with breath, throat
undertones and overtone singing; strings (sustain, marcato, tremolo,
spiccato, divisi, ponticello); low brass swells; and a texture (wind,
rumble, cavern, embers). Every singer and player has its own vibrato,
entry and drift, the mod wheel plays the dynamics, and a hall of its own.
53 presets in Choirs, Strings, Orchestral Industrial, Dark Ambient, Pagan,
Goth and Horror, such as Monastery, Black Mass, Dread Cellos, Slaughter
Hymn, Throat Spirit and Tape Choir 1983.
[Notes](plugins/nirusoundscapes/NOTES.md)

## NIRUMOOD

![NIRUMOOD](docs/screenshots/nirumood.png)

NIRUMOOD is a classic analog synthesizer in the spirit of the American
ladder-filter synths, on one front panel you just turn knobs on. Three
band-limited oscillators (Triangle, Shark, Saw and three pulse widths, 32' to
2', with osc 3 as a slow modulation source) and noise feed a mixer you can
push into a self-oscillating 24 dB transistor ladder that tracks the
keyboard, with drive, a feedback path and the original's bass loss at high
emphasis. Two snappy contours, glide, an LFO and a tempo-locked SWEEP
section shape it: the sweep follows the song position and gives rhythmic
filter sweeps, step patterns and gated pulses from 4 bars to 1/32, with a
stereo phase offset. Play it Mono, Legato, Paraphonic or Poly with unison
stacks, run Berlin school lines from the arpeggiator, and finish with chorus
or ensemble, a tape-style echo and a plate or hall. 93 presets cover fat
basses, solo leads, sequences, pads, brass, 17 tempo sweeps and pulses,
drones, and kicks and toms from the singing filter. About 1 % of a core per
voice. [Notes](plugins/nirumood/NOTES.md)

## NIRUSTRIP

![NIRUSTRIP](docs/screenshots/nirustrip.png)

A channel strip with the sound of eight kinds of vintage mixing console: a
British 1970s class-A desk, a British 1980s VCA desk, an American 1970s
discrete desk, a 1960s valve broadcast desk, a British 1960s rock desk, a
1990s home-studio desk, a 1980s cassette portastudio and an Eastern Bloc
broadcast desk. Each has its own preamp and transformers (harmonics that
grow with the level, bass that saturates first, oversampled), its own
filters and EQ curves (resonant shelves, proportional or inductor bells,
stepped switch positions, a program EQ mode) and its own compressor (VCA,
diode bridge, opto, vari-mu or FET), plus an expander/gate. Channel, Group
and Bus modes turn it into a mix bus amplifier with glue compression.
Analog tolerance makes every instance a slightly different channel of the
desk, desk hiss and hum follow the signal and fade out in silence, Auto Gain
keeps A/B fair, latency is zero, and a full channel costs about half a
percent of one core, so it can sit on every track. 42 presets for channels,
drum buses and the mix bus. [Notes](plugins/nirustrip/NOTES.md)

## NIRUDRUMS

![NIRUDRUMS](docs/screenshots/nirudrums.png)

Real sampled drums played from MIDI, with a drummer that makes them sound
alive. It loads DrumGizmo kits with all their microphones and recorded
bleed, SFZ drum kits, Hydrogen kits and plain folders of WAV or FLAC files,
converted to the project's rate with a clean sinc resampler; kits of
several gigabytes stream from disk and keep only a short head of each hit in
memory. Without a kit it plays its own synthesized starter kit. The drummer
plays the notes you draw in REAPER: snare behind, hats pushing, a slowly
breathing time feel, accents, fatigue in fast rolls, alternating hands and
natural flams. A fixed 25 ms look-ahead, which the host compensates, lets
hits land early as well as late, and Humanize 0 keeps every hit on the
grid. Nineteen mixer channels (kick in and out, snare top and bottom, six
toms, hi-hat, ride, cymbals, overheads, room, ambience, percussion,
crushed, far) have their own stereo outputs, and a REAPER script builds the matching tracks in
one click. Mapping presets cover General MIDI, Superior Drummer and
EZdrummer, GetGood Drums, Addictive Drums, MT Power Drum Kit and
DrumGizmo, with hi-hat pedal (CC4) and choke notes. Superior Drummer and
EZdrummer libraries are closed formats and are not supported.

`nirux-audio kits` (see [Add your own kits](#add-your-own-kits)) also
writes an SFZ file for each drum machine in
`~/.local/share/nirux-audio/drumkits/Vintage <Group>/`, which the KIT view
lists under KITS. The machine's main sounds sit on the General MIDI keys
(36 kick, 38 snare, 42, 44 and 46 hats, the toms, 49 crash, 51 ride and the
percussion keys), and every other sound of the machine is on keys 84 to
127, grouped by kind (kicks first, then snares, claps, rims, hats, toms,
percussion and cymbals). When a machine has more sounds than keys, a key
plays several sounds of its kind in turn, so nothing is left out.
Besides KITS and BROWSE in the KIT view, PLACES... opens the shared file
browser to pick a kit file (SFZ, DrumGizmo) or a kit folder (USE THIS
FOLDER) from your places, favourites or a search.

NIRUDRUMS 2.0 plays the NIRU-DS drum packs (docs/DRUMPACK.md) that
`nirux samples sync` puts in `~/Music/Drum-machines/NIRU Drum Samples`.
KITS lists every kit map of every pack first ("MORBID / ABYSS", or a pack
without maps as its AUTO KIT): one click loads the pack, the kit map and
its starting character, and a pack with characters (RAW, ROOM, GATED)
shows them as buttons. The pack's mic layers (RoomOnly, CrushedOnly,
FarOnly) play with each hit on the Room, Crushed and Far channels, and the
drum table shows every drum with its pack, level, tune, pan, velocity
curve and Room, Crushed and Far levels (drag a value; at the bottom a mic
layer is off and is not read at all). Click a drum to hear it: the list
turns into the swap list, the same kind of drum from every pack first, and
USE swaps it in with the same keys, output and trims. One kit can hold a
kick of one pack, a snare of another and hats of a third: other rates are
converted on load, mono plays in the middle, and a drum keeps its own
pack's layers, round robins, articulations and mic layers (a drum from a
pack without room mics has no room sound). MATCH LEVEL (on) brings a
swapped drum to the loudness of the one it replaces. SAVE KIT keeps the
kit in `~/.local/share/nirux-audio/kits/`, never in a pack; a project
refers to packs by their name in the sample root, and when a pack is
missing NIRUDRUMS names the drums that did not load and plays the rest.
Ctrl+Z undoes a kit change, AUDIENCE mirrors the kit. A pack kit loads only
the drums, layers and mic layers it plays and streams them from disk with
short heads in memory, so a pack of several gigabytes never sits in RAM.
Four channels were added after the fifteen of 1.x (Tom 5, Tom 6, Crushed,
Far): nineteen outputs in all, and the mixer dims the ones the kit does
not use. Projects made with 1.x load and sound as before.
[Notes](plugins/nirudrums/NOTES.md)

## NIRUSHAPE

![NIRUSHAPE](docs/screenshots/nirushape.png)

Draw how the volume, a filter's cutoff (low-pass, band-pass or high-pass
with resonance) and the pan move, in time with the song: four patterns per
lane, each up to 16 nodes with bendable curves and steps, from 1/64 to 4
bars, straight, triplet or dotted. A trance gate (8, 16 or 32 steps with
accents and ties), stutter repeats from a pattern or by chance, an envelope
follower that adds depth or opens the filter, and shapes restarted by hits
on the input or a sidechain (one-shot or loop). Smoothing on every edge so
nothing clicks, no latency. 26 presets from Pump 1/4 and Trance Gate 1/16
to Machine Press, Corroded Signal, Dying Machine and Procession Swell.
[Notes](plugins/nirushape/NOTES.md)

## NIRUREF

![NIRUREF](docs/screenshots/niruref.png)

Reference tracks on the master bus. Load up to four finished songs (WAV,
FLAC, MP3, Ogg, AIFF; more with ffmpeg), click to hear one in place of
your mix at the same loudness (integrated, short-term, or both at a
target such as -14 LUFS) with a smooth crossfade, following the song
position or running free, with a start point and a loop. Side by side:
tonal balance in 1/6-octave bands with the difference, LUFS momentary,
short-term and integrated, true peak, PLR, crest, correlation, width and
the width of the lows, and plain guidance such as "Your mix has 3.1 dB
less low end (50 to 120 Hz) than the reference". The mix path has no
latency and passes bit for bit, and offline renders always get the mix
only. 14 presets for doom, death industrial, dark ambient, ritual
percussion and loudness targets. [Notes](plugins/niruref/NOTES.md)

## NIRUKEYS

![NIRUKEYS](docs/screenshots/nirukeys.png)

Playable keyboard instruments, where NIRUSYNTH is a synthesizer. A modelled
Grand and Upright piano (inharmonic, stretched strings with beating and a
two-stage decay, a hammer that gets harder and brighter with velocity, Felt,
soundboard Body, sympathetic Resonance that opens with the pedal, damper and
release noise), a Tine EP and a Reed EP (modal tines and reeds through a
pickup that barks when played hard), a tonewheel Organ (91 wheels, nine
drawbars, single-trigger percussion, key click, scanner vibrato and chorus,
leakage) and tape Choir, Strings and Flute in the spirit of the old tape
keyboards, synthesized (no tape recordings), with tape age, wow and an
optional 8-second tape. Every sound can go through the tube Drive, the
rotary speaker (slow, fast, brake, the mod wheel speeds it up), tremolo or
autopan (free or synced) and tape. Sustain with half pedal, sostenuto and
soft pedal, velocity curve, A4 tuning and stretch, 8 to 64 voices with
click-free stealing. 25 presets for the studio, doom, dark ambient, ritual,
noir and the sampled grand, from Init (the sampled grand), Concert Grand and Jazz Organ 888 to Funeral
Grand, Doom Organ, Abyss Tape Choir and Bone Upright.
[Notes](plugins/nirukeys/NOTES.md)

**Grand (sampled)** plays the Salamander Grand Piano (a Yamaha C5 recorded
by Alexander Holm, CC BY 3.0) from a sample pack that is not part of the
plugin download. It is the default instrument: with the pack installed a
new NIRUKEYS plays the sampled grand, without it the modelled grand
(exactly as the Grand instrument), with a quiet hint on the screen. Saved
projects and presets keep the instrument they name. Install it once with `nirux-audio piano install` (about
113 MB, checked against its SHA-256, into
`~/.local/share/nirux-audio/pianos/`); `nirux-audio piano remove` takes it
away. The pack keeps 8 of the 16 velocity layers in 16 bit. NIRUKEYS
keeps the first half second of every note in RAM (about 31 MB, shared by
every instance) and streams the rest from disk on a worker thread, so
nothing waits on the disk in the audio thread. Without the pack the
instrument plays the modelled grand and the screen hints how to install it.
Hammer picks a harder or softer layer, Felt and the soft pedal darken,
Decay shortens the notes, Stretch takes the piano's own stretch out or adds
more, and the pedals, release noise, sympathetic Resonance and every effect
work as on the other pianos.

## NIRUDAMB

![NIRUDAMB, the console](docs/screenshots/nirudamb.png)

A dark ambient piece on one console, built and played live: six channels,
each a source (a drone, a choir, strings, low brass, bowed metal, sub and
tremor, a texture such as wind, a cistern, distant machinery, chains,
rumble or breath, an Ambience place, or your own WAV) with its own pitch, filter, drive, tape,
pan, fader, two sends, mute and solo, a key range, a play mode (gate,
latch or one-shot) and Evolve, slow seeded walks that keep it alive, plus
PULSE, a rhythm channel. A
master bus with a tempo delay, a large dark reverb, chorus or drift,
distortion, a filter sweep and tremolo synced from 1/32 to 16 bars, tape
wow, flutter and optional hiss, and the Darkness macro. Ritual, industrial,
cosmic and noir in character, all synthesized here (no vinyl crackle).
The main page shows only what you play live: the channels, faders, mute
and solo, the scenes and Darkness; each channel's details are on its own
page.

Every patch has eight **scenes** that morph over a beat to 32 bars. Play a
whole set with nothing else: **set lists** put patches in order, and
program change, keyswitches on the lowest octaves (scenes, patches, mutes
and sources), MIDI learn for any controller or footswitch, or the computer
keyboard step through them, with click-free changes (the old patch rings
out while the new one starts, nothing loads during the change). Velocity,
pitch bend, mod wheel, sustain pedal and aftertouch are mapped to each
channel. Main stereo out plus one stereo out per channel. 57 patches with
their scenes in Ritual, Void, Cosmic, Noir, Industrial, Cathedral, Arctic,
Live sets, Effects, Pulse and Ambience, the Live sets (an opening, a descent, a ritual peak, an afterglow and a
coda to play in order). [Notes](plugins/nirudamb/NOTES.md)

**PULSE**, the rhythm channel (0.19), is a seventh strip on MIX: eight dark
drum voices (frame drum, ritual drum, taiko, bones and sticks, chains,
a sub heartbeat, industrial clank, distant thunder), each with four
synthesized sounds or your own WAV, tune, decay, tone, drive, pan, level, a
choke group and velocity sensitivity, or a NIRUBEAT kit imported. A step
grid of 16 to 64 steps per voice (polymeter), velocity, chance and ratchet
per step, swing and humanize; each scene names its pattern and changes it
on the next bar, with a fill and a variation. Its own drum bus: tape or
tube saturation, an old 12 or 8-bit sampler at 26, 22 or 11 kHz, crush,
cassette wear, pump, a filter that sweeps in time, a short room, softened
attacks, an effect from the FX slot and sends to the master. It follows
the host's transport sample-accurately, or the app's tempo, tap and MIDI
clock, and plays live from keys, keyswitches, pedals and the computer
keyboard.

![NIRUDAMB, the PULSE page](docs/screenshots/nirudamb-pulse.png)

0.19 also brings an effect slot per channel (grain cloud, abyss pitch,
metal, ritual voice, reverse swell, spectral freeze, ring mod, wavefolder,
decay), Distance, Shimmer Down, Freeze, convolved Spaces and Breath on the
master, the audio input as a source, Resample (bars of a channel, the
master or the input into a looping sample), Stretch for samples, a key map
you can play with the mouse, the computer keyboard as a keyboard (KEYS),
a sound picker on each channel, F1 help, undo, routing several keyboards
and pedal triggers, and 23 new patches. A laptop alone is enough to play
a set.

0.20 lets scenes hold the 0.19 settings too (effects, Space, Breath,
PULSE's bus), crosses mutes over a morph, brings the factory patches to
about the same loudness, follows the host's or the app's time signature,
gives PULSE its own output, and makes undo cover steps, scenes, routing
and learn. The app runs once per user, routes keyboards on one MIDI page
and fits a small window tile.

0.21 brings RITUAL: switched on, the patch plays itself for 10 to 40
minutes, moving between its scenes, fading channels and PULSE in and out
and moving the harmony over a long arc (rise, arc, plateau, fall or
tide), the same every time with the same seed, and you play on top: a
hand on a fader, mute or scene comes first. KEY puts every channel, PULSE
and the keyboard in a root and mode (aeolian, phrygian, locrian, harmonic
minor, phrygian dominant, hungarian minor, double harmonic and more),
with dark chord voicings from one key and a slow harmonic drift. The app
records stems, and Spectral Freeze costs far less at small buffers.

0.22 gives every channel a decaying memory looper (LOOPS): it records the
channel, the input or the mix from the bar line and plays it in step,
and every pass wears the loop a little more, like tape (the highs go,
wow, flutter, hiss and dust creep in, the pitch wanders), unless Hold
keeps it. DESCENT is one knob, or an expression pedal, that takes a patch
down: darker, further away, thinner and more worn, with a mapping made
from each patch or your own. Gestures record DESCENT or any knob over 1
to 8 bars and play it back as a loop.

0.23 is darker from the first note. REGISTER moves every note (in
semitones, octaves or steps of the key) and folds anything above a
CEILING or below a FLOOR back by octaves; the app's default, which the
plugin follows too, now sits three semitones lower under a ceiling of C4,
chosen by measuring every patch, and RITUAL can sink the register over a
falling arc while DESCENT can take it down step by step. Custom PULSE
kits are done right on the new KIT page: pads named after their files
(rename with F2), a folder becomes a kit by a drum-word table with a
preview, kits saved and loaded on their own, missing samples marked and
found again, COLLECT for moving a set to another machine, a waveform
editor per pad, round robin from numbered files, and CHOP TO PULSE, which
cuts a loop or a field recording at its hits into a new kit. Ambience is
a new source of six endless, synthesized places (iron wind, a far engine,
rain on tin, shortwave with faint tones, deep earth, a cave drip) whose
tones follow the key. And a REAPER project now keeps its loops.

![NIRUDAMB, the KIT page](docs/screenshots/nirudamb-kit.png)

![NIRUDAMB, a channel playing Ambience (Tin Rain)](docs/screenshots/nirudamb-ambience.png)

![NIRUDAMB, the RITUAL page with KEY and REGISTER](docs/screenshots/nirudamb-ritual.png)

![NIRUDAMB, the LOOPS page](docs/screenshots/nirudamb-loops.png)

![NIRUDAMB, the DESCENT page](docs/screenshots/nirudamb-descent.png)

![NIRUDAMB, the LIVE page of the app](docs/screenshots/nirudamb-live.png)

**The app** (`nirudamb`, in the menu as NIRUDAMB) is the same instrument
for the stage, without a DAW: JACK through PipeWire or ALSA with a safe
256-frame default, a MIDI input picker with your keyboards' own names and
All inputs (new keyboards show up by themselves, the chosen one reconnects
and is remembered, a light blinks with each note, an optional MIDI channel
filter), a LIVE page readable at a distance (the patch, the next one, the
scene, the tempo), tap tempo or MIDI clock, a panic button, full screen,
recording the set to WAV in `~/Music/NIRUDAMB`, and the last session back
when it starts. The same patch and set list files work in the app and in
REAPER, so you choose on the night.

With RECORD STEMS on (SETUP), RECORD writes a session folder instead: the
mix, each channel, PULSE and the FX return as stereo WAV files (24-bit or
32-bit float), all starting on the same bar line, and a `session.txt` with
the tempo, time signature, key and patch, ready to drop onto a bar in
REAPER. The master bus stages are in the mix only, so the stems do not sum
to it exactly.

## NIRU 4T DARKNESS

![NIRU 4T DARKNESS, the deck](docs/screenshots/niru4tdarkness.png)

A four-track instrument for composing and designing dark sounds: slow
melodies, drones, noir and slow death industrial, whole songs made with
nothing else. Where NIRUDAMB is a live console whose layers move by
themselves, NIRU 4T DARKNESS is a quiet room with a cassette four-track:
you pick four deep sources, shape them, play them in layers, split or
on their own MIDI channels, and bounce them down like tape.

**Sources**, one per track, all synthesized here (or your own samples):
Abyss (deep oscillators, slow FM and sub, for drones and basses), Choir
(dark vowels), Bowed Metal (modal synthesis of a bowed cymbal, a gong, a
scraped sheet, water rods and struck plates, velocity sensitive), Felt
Piano, Vibraphone (long noir rings), Strings (a low section and cello),
Muted Brass, Upright Bass, Wavetable (NIRUSYNTH's dark tables), Tape Loop
(your WAV, FLAC, Ogg or MP3, or a bounce, looped in step, pitched,
stretched or as a grain cloud) and Atmosphere (night wind, rain on glass,
a distant radio, deep earth, a far engine, a cave drip, filtered so they
stay music). Each has six variants.

**Each track** has four macros (Darkness, Motion, Length, Texture), a
filter with resonance, an envelope up to a minute, octave and tune,
voices, glide and legato, two effect slots (tape, BBD chorus, lo-fi, soft
drive, spring reverb, freeze, granular), and the strip of a small
cassette console: trim, a three-band EQ, send A (reverb), send B (tape
delay), pan, a fader, mute, solo and arm. The mod wheel and aftertouch
move a macro or the filter, the sustain pedal holds.

**The master** has a huge reverb (a room to the abyss, up to a minute,
freeze, a tail that sinks an octave), a tape delay (one to three heads,
synced to the tempo, wow, flutter and age), a tape machine (cassette or
reel, saturation, squash, an optional faint hiss), glue and a soft limiter
under a ceiling, so it never clips and never turns into noise.

**Composing.** Arm the tracks the keyboard plays (layered, or split by
key ranges), or give each track its own MIDI channel. A scale lock keeps
every key in one of eight dark scales. Eight **snapshots** hold the whole
sound and morph over up to a minute (program changes 0 to 7 recall
them). **Mutate** moves the sound a little in a musical direction.
**Bounce** records chosen tracks for 1 to 32 bars from the next bar line
into one track, which then plays the recording as its Tape Loop in step
with the song, and frees the others for new parts, like a real
four-track; the bounce is saved with the project (up to 32 seconds).

![NIRU 4T DARKNESS, a track page](docs/screenshots/niru4tdarkness-track.png)

![NIRU 4T DARKNESS, the SNAPSHOTS page](docs/screenshots/niru4tdarkness-snapshots.png)

Main stereo out plus one stereo out per track, no latency, host tempo
and time signature. 62 presets in twelve categories, from drones and noir
to ritual, industrial and song kits (one MIDI channel per track), 15 of
them with morphing snapshots. CLAP and VST3 instrument. [Notes](plugins/niru4tdarkness/NOTES.md)

![NIRU 4T DARKNESS, the LIVE page of the app](docs/screenshots/niru4tdarkness-live.png)

**The app** (`niru4tdarkness`, NIRU 4T DARKNESS in the menu) is the same
instrument without a DAW: JACK through PipeWire or ALSA, a MIDI input
picker with your keyboards' own names and All inputs (hot-plug), MIDI
clock in, a LIVE page readable at a distance (snapshots, presets, panic,
full screen), RECORD of the master as a 32-bit float WAV in
`~/Music/NIRU4TDARKNESS/`, and the last session back at the next start.

In REAPER: insert it as an instrument, arm track 1 and play. For the
track outputs give the REAPER track 10 channels and add sends from
channels 3/4 to 9/10 (tracks 1 to 4) to their own tracks. Keys in the
editor: D the deck, 1 to 4 the tracks, M master, S snapshots, P play,
F1 to F8 recall a snapshot (Shift stores), X mutate, Escape panic.


## NIRUDECAY

![NIRUDECAY](docs/screenshots/nirudecay.png)

A loop that wears out. NIRUDECAY captures a few bars (or up to 32 free
seconds) of its input and plays them again and again, and every pass is
more worn than the last: the highs go first, then the level, the oxide
flakes off in gaps that grow, the speed wavers and sags, hiss rises from
under it, the stereo folds to one tired channel and the medium starts to
grit, until a ghost is left. Capture by hand or when the transport
starts; let it wear over 1 to 60 minutes of playing or 2 to 256 passes, or
set and automate the Decay yourself. Freeze, Rewind and Reset (back to the
loop as captured). Four media of its own: Ferric Loop, Worn Cassette, Wax
Acetate and Steel Wire. Print writes each worn pass back onto the loop for
true generation loss; Overdub records what you play onto it. The loop and
its wear are saved with the project. The screen shows the loop as a ring
and unrolled, as captured and as it plays now, with the worn spots, the
pass count and the time left. 18 presets such as The Last Hymn on Tape,
Noir Cassette in the Glovebox, Confession on Wax, Wire from the Front,
Generation Loss and Furnace Loop.
[Notes](plugins/nirudecay/NOTES.md)

## NIRUOMEN

![NIRUOMEN](docs/screenshots/niruomen.png)

A composer for slow, dark music, as MIDI for the instruments after it.
NIRUOMEN writes a melody, chords, a bass line and a pedal tone in a key
(18 scales, most of them dark: Aeolian, Phrygian, Locrian, harmonic and
Hungarian minor, Double harmonic, Octatonic, Whole-tone and more), each on
its own MIDI channel. Notes last bars; there are rests and long silences;
phrases return and change (Memory and Vary); chords are voice-led. Degree
weights, Leap, Range, Tie and Humanize shape it. It follows the song
(host clock) or runs at its own tempo, and the same seed always plays the
same music, so a locate lands in the same phrase; Lock repeats one cycle.
Follow lets the notes you play set the root or the whole chord, Hold
freezes it, and it never leaves a note hanging. The screen shows four bars
played and four to come. A CLAP note effect and a VST3 MIDI effect; how to
route it to four instruments in REAPER is in the notes. DUNGEON mode (1.21)
turns it medieval for dungeon synth: modal progressions (i VI VII i, i iv i
VII ...), open or bare fifths moving in parallel, and three more lanes: a
fanfare (brass calls on the chord), a double (the melody in parallel fifths,
fourths or octaves) and drums (war drums, a march, timpani rolls and a gong
on General MIDI keys, channel 10), on the channels of a NIRUDDS performance.
24 presets such as Vigil in Aeolian, Procession of the Hooded, Rain on the
Detective, Follow My Hand, Torchlit Procession, Frozen Keep, War Drums Below
and Abyss Throne.
[Notes](plugins/niruomen/NOTES.md)

## NIRUPULSE

![NIRUPULSE, the KIT page](docs/screenshots/nirupulse.png)

Big ambient percussion played from MIDI. One key gives one huge hit, and
every hit is a small soundscape: a war drum struck by six players at
once, a bell from the next valley, thunder rolling in, a heartbeat in a
small dark room. Where NIRUBEAT and NIRUDRUMS play drum parts and
NIRUDAMB's PULSE is a rhythm layer of a scene, NIRUPULSE plays one big
event per key and makes its space: slow music at 40 to 70 BPM.

**Three pages.** KIT shows the eight pads: click one to hear it (lower on
the pad is softer), drop a sound file on it, set its level and its sends
to the reverb and the delay. PAD edits one pad: its sound (source, pitch,
decay, tone, reverse), its space (distance, players, swell, pan) and its
character (drive, filter sweep, choke group, velocity, vary), with its
waveform. FX is the master: Drive (tape, tube or rust), Sweep (a slow or
synced low-pass), Tape Delay, Abyss Reverb (up to a minute, darkness,
freeze), Degrade (bits, rate, noise) and Glue (compression, width,
limiter), each on or off with two or three knobs. Four macros at the top
move the whole kit: Distance, Size, Darkness and Decay.

**Sounds.** Thirty synthesized models of our own in seven groups: skins
(frame drum, war drum, great drum, heartbeat, floor stomp, tomb drum),
metal (anvil, chains, dark bell, gong, rust sheet, iron pipe), wood and
bone, earth and weather (thunder, sub drop, rockfall, wind, mine drip),
industrial, body (breath, chest thump) and noir (felt kick, brushes, rim,
upright thud). Or your own: drop a WAV, FLAC, OGG or MP3 on a pad (or
browse for one); it is trimmed and levelled. Up to four files make a
pad's layers, played by velocity, in turn (round robin) or at random.

**Space.** Distance moves a hit away: later, darker, quieter, with far
echoes and more reverb. Players (1 to 12) strike together a few
milliseconds apart across the stereo field. Swell (1/8 to 1 bar, on the
host's tempo) rises before the hit so the hit lands on the beat you
played. Velocity sets how big and how near a hit is; the mod wheel (and
aftertouch, when on) pushes the hits further away, pitch bend bends them
while they ring. Hold a key with Repeat set to 1/4, 1/2, 1 or 2 bars and
the hit repeats in time with the host (the app's own tempo without one).
Repeat Grid (since 0.31) chooses where the repeats land: on Beat (the
default) they fall on the song's grid lines, every beat, every second
beat, every bar or every second bar, while the host plays (and in the app
with NIRU SYNC, always); on Key they count from the press as before.
Projects saved before 0.31 load on Key.

**Playing it.** Pads 1 to 8 play on keys 36 to 43, which NIRUPULSE calls
C1 to G1: here middle C (key 60) is C3, as in many drum machines and
REAPER's drum view (some hosts call key 60 C4; the key numbers are the
same). The note map can be "White keys" instead (C3 to C4, keys 60 to 72),
or Learned: press Learn key on the PAD page and play any key. Every pad
shows its key, the strip at the bottom lights the keys that play, and
the host's MIDI editor gets the pad names.

![NIRUPULSE, the PAD page](docs/screenshots/nirupulse-pad.png)

**Kits.** Presets carry their samples. Save kit writes a folder with the
kit file and a copy of every sound, so it moves to another computer
whole; Load kit opens one. A sample that moved shows as missing on its
pad, and Find missing looks for it by name, size and content (or relink
it on the PAD page). 41 factory kits in eight worlds (procession, ritual,
forge, cavern, bells, weather, body, noir) such as Burial Procession,
Cold Cathedral Floor, Iron Lung Forge, Chainyard, Frost Ritual, Heart of
the Barrow, Bonfire Circle, Cavern Drips, Mine Shaft Echo, Anvil Below,
Bell Tower in Fog, Distant Thunder Line, Landslide, Heartbeat Chamber,
Breath and Bone, Rain Alley Pulse and Smoke Room, all at the same
loudness.

![NIRUPULSE, the FX page](docs/screenshots/nirupulse-fx.png)

Main stereo out plus eight stereo pad outputs (a pad set to Own out plays
there; its sends still reach the master's reverb and delay), no latency,
host tempo and time signature. CLAP and VST3 instrument.
[Notes](plugins/nirupulse/NOTES.md)

**The app** (`nirupulse`, NIRUPULSE in the menu) is the same instrument
without a DAW: JACK through PipeWire or ALSA, a MIDI input picker, MIDI
clock in, the computer keys A S D F G H J K for the pads (Shift plays
harder), RECORD to `~/Music/NIRUPULSE/` and the last session back at the
next start. The SETUP page chooses the output, the buffer and the MIDI
input.

## NIRUSVARTSYNTH

![NIRUSVARTSYNTH, the MAIN page](docs/screenshots/nirusvartsynth.png)

The room is the instrument. Eight objects that cannot exist ring under
your hands: a **Salt Cistern**, a **Corroded Firmament** (a sky of
corroded plate), a **Lamplost Shaft** (a mine shaft and its galleries),
an **Iron Sternum** (ribs of iron), an **Icebound Knell** (a bell of ice
that crackles), a **Harp Over the Well**, a **Marrow Flute** (two bone
flutes) and a **Basalt Larynx** (a throat of stone with its formants).
Each is a set of modal resonances; you strike it (velocity), bow it,
scrape it or breathe into it, and the mod wheel (the MPK's joystick up)
and aftertouch press harder. The bed morphs between two objects.

**Two parts.** VEIL is the bed: the keys below the split (C4 by
default), its own MIDI channel, or Latch, where the chord you play on
the melody becomes the bed when you press Hold. Hold (or the sustain
pedal) keeps it forever; it evolves slowly, touched again now and then.
PHANTOM adds a sub you feel rather than hear: the overtones of a root an
octave or two below the bed, never the root itself. WRAITH is the
melody: glide, legato, mono and pitch bend. Where a melody note relates
to the bed (octaves, fifths, fourths), the bed's object answers it like
sympathetic strings.

**The shadow.** A field of dark noise under both parts with every
sounding note carved out of it as a hole: you hear the notes also as
absence. Under the melody the bed darkens and the shadow and the hall
step back (Duck), so the melody stays on top; the tests measure it.

**The ghost.** GHOST remembers the melody's phrases and, after the wait
(seconds to minutes), plays some back: slower, softer, notes lost, out of
tune and sometimes a step lower. A ghost can come back again, more worn.

**Effects.** Drive (transformer, fuzz or transistor fuzz), Rot (bits,
rate, dropouts and crackle), an analog bucket-brigade echo whose repeats
smear, darken and sink in pitch (Drag), a crumbling digital echo, and a
hall from a coffin to an abyss with Freeze and Sink (the tail falls in
pitch). Everything is tuned to one root and scale: the root follows the
bed's lowest note or is set; Tuning makes the echoes and the hall ring
on it.

**Eight macros** (K1 to K8 on a controller, and MIDI learn under each):
Veil Depth, Shadow, Rot, Space, Wraith Body, Ghost, Drive and Darker.
**Pads** on channel 10: bank A is Hold, Strike (the bed's object), Freeze,
Ghost (call the last phrase back now), Omen (a new dark sound from the
Seed), Next object, Sink and Hush; bank B picks the bed's object.

Pages MAIN (the screen, the macros, MIDI learn, the pads), VEIL, WRAITH
(with the ghost) and SPACE (shadow, drive, key, echoes, hall, master);
the keyboard row with Hold and Freeze on every page. 63 presets in
thirteen categories (Beds, Laments, Iron and Plate, Ice and Bells,
Breath and Bone, Shadow Fields, Ghost Pieces, Abyss Halls, Rot, Burnt
Wires, Morphs, Rigs), all at -18 LUFS. Latency 0.
[Notes](plugins/nirusvartsynth/NOTES.md)

**The app** (`nirusvartsynth`, NIRUSVARTSYNTH in the menu): PLAY holds the
bed on the root with no MIDI at all, RECORD writes to
`~/Music/NIRUSVARTSYNTH/`, NIRU SYNC and the computer keys (Z to M) as in
the other apps, SETUP for the output, buffer and MIDI input. The first
start opens Lanternless Descent.

![NIRUSVARTSYNTH, the app](docs/screenshots/nirusvartsynth-app.png)

## NIRUBASS

![NIRUBASS](docs/screenshots/nirubass.png)

A modelled electric bass for everything from the slowest, heaviest doom
to clean ambient lines. Seven basses: **P-Bass** with fingers, a pick or
flatwounds, **Rickenbacker** with fingers or a pick (its growl and
clank), **Jazz Bass** and **Fretless** (its mwah and glides). Each comes
in **E, B or F# standard** with **four or five strings** (F#0 B0 E1 A1,
or with D2 on top), strung for the tuning: heavier, slacker low strings
in the lower tunings, which clank on the frets and sag in pitch on hard
notes as real ones do.

Every note is a string model (stiffness, frets, pluck and pickup
position, the pickups' coils), not a sample; the attacks and the noises
of the hands come from CC0 DI recordings. A bassist plays your MIDI: it
chooses the string and fret a player would, plays overlapping notes as
hammer-ons, pull-offs and slides, very soft notes as dead notes, and
keyswitches from C6 up add palm mute, harmonics, slides and a chosen
string (see NIRUDAW's NIRUBASS tracks in [the manual](docs/NIRUDAW.md)).

Controls: **Voice**, **Tuning**, **Strings**, **Wound** (flats or rounds
on any bass), **Tone**, **Pickup** (neck to bridge), **Pluck** (bridge to
neck), **Age** (fresh to dead strings), **Mute**, **Noise**,
**Humanize**, **Dynamics**, **Bend** range, **Dead Below**, **A4**,
**Legato**, **Low Notes** (octave up or skip), **LOW END** (overtones so
F#0 reads on small speakers), **Low Cut** and **Output**. The output is
a dry DI: put NIRURIG (or any amp) after it, or NIRUSTRIP for a clean
DI sound.

**Sounds.** 20 ready bass channels pair a voice, tuning and settings
with a NIRURIG bass amp, EQ and compression, levelled to the same
loudness: from FUNERAL WALL (F#, a Sunn Model T with fuzz), SLUDGE PICK,
RICK GROWL, BLACK DOOM DRIVE, STONER FUZZ and ABYSS to MOTOWN FLATS, B-15
WARM, POST-ROCK JAZZ, FRETLESS DRONE and AMBIENT SUB. In NIRUDAW they are
the SOUND list of NEW TRACK's BASS tab; for REAPER the installer puts them
in `FXChains/NIRUBASS` (FX > Add FX chain). The amps are captures from
the NIRURIG packs; on a machine without a pack, NIRURIG's LEVIATHAN
stands in at the same level until the pack is synced in. `nirudaw
bass-sounds` lists them and says what plays on this machine.

[Notes](plugins/nirubass/NOTES.md)

## NIRUTRIGGER

![NIRUTRIGGER](docs/screenshots/nirutrigger.png)

A drum trigger for fattening or replacing hits: it finds every hit in a
kick, snare, tom or percussion track and plays a sample or a synthesized
layer on it, at the hit's own moment and strength. Up to eight slots,
each a **sample** (a file, a folder of round robins and velocity layers,
an SFZ piece or a NIRUDRUMS kit piece) or a **SYNTH** layer: **SUB** (a
deep sine thump), **NOISE** (snare body), **TOM TONE** (follows each
hit's pitch), **CLICK** and **BOOM**. A slot **LAYERS** under the
original, **REPLACES** it (a short crossfade before each hit) or
**FILLS** in only the soft hits.

**SIMPLE** is enough to beef up a kick or a snare in a minute: choose a
preset, turn **SENSITIVITY** until every hit has a marker in the view,
set **MIX**. The view shows the last four seconds with a marker per hit
in its slot's colour and the **THRESHOLD** line to drag; the pads light
on each trigger and play when clicked. **ADVANCED** adds the bleed
filters, the retrigger and flam guards, a **sidechain key** (the snare
mic, so snare bleed in a tom mic does not trigger), the look-ahead and
every slot setting: pan, pitch, decay, tone, invert, **PHASE ALIGN** (the
lows sum with the original), a room, the velocity curve and range,
round robin and the slot's own output.

**Split** sends different sounds on one track to different slots: arm
**LEARN** and click two or three hits of each sound (open, slap and mute
of a conga), or let **AUTO 2/3/4** sort them. Unclear hits go nowhere.

The look-ahead (0 to 30 ms, 5 by default) is reported to the host, so the
triggers land where the hits were. In NIRUDAW, the TRIGGER dialog does
the same offline, sample exact, to a new track, a track per slot, in
place or as MIDI for NIRUDRUMS. Presets: DOOM KICK SUB, SNARE BODY, TOM
TONE BOOST, HAND PERC ROOM, CINEMATIC BOOM LAYER, KICK REPLACE and CONGA
SPLIT 3. Samples are your own: BROWSE starts in `~/Music/Drum-machines`,
`~/Music/Samples` and the NIRUDRUMS kits; nothing ships with it.

[Notes](plugins/nirutrigger/NOTES.md)

## NIRUSMARTEQ

![NIRUSMARTEQ](docs/screenshots/nirusmarteq.png)

An EQ that listens. Pick what the channel is (**ROLE**: VOCAL, SCREAM,
CHANT, VOCAL BUS, GUITAR, GUITAR LEAD, GUITAR BUS, ACOUSTIC, BASS, KICK,
SNARE, TOMS, OVERHEADS, ROOM, DRUM BUS, FRAME DRUM, KEYS, SYNTH, PAD,
DRONE, TEXTURE, MIX BUS, PERC, NARRATION, BASS BUS) and what it is for (**STYLE**: NEUTRAL, BLACK
METAL, DOOM / DEATH-DOOM, POST-BLACK, DARK AMBIENT / DEATH INDUSTRIAL,
AMBIENT, PAGAN / RITUAL, or an OWN style), play the track and press
**LEARN**. After 15 seconds of signal (STOP proposes earlier) it compares
the track's long-term spectrum with the role's target curve for the style
and proposes a few bands, at most six (a low or high cut, shelves,
bells, narrow cuts where it rings), each with its reason: "rumble below
80 Hz", "mud at 250 Hz", "ringing at 3.1 kHz", "dull above 8 kHz".

The curve view shows the learned spectrum, the target (dashed), the
spectrum through the EQ and the EQ itself; drag a band's handle, turn its
Q with the wheel, double-click it off. **AMOUNT** scales the whole
proposal, every band has its own switch, **A/B** compares with the input
at the same loudness (**LEVEL MATCH**), and another role or style
proposes again at once from what was heard. **KEEP** puts AMOUNT into the
bands: a plain static EQ (the cost of NIRUEQ's filters, no latency) to
edit or save as a preset. **TO NIRUEQ** saves the bands as a NIRUEQ user
preset. **SAVE STYLE** keeps how a channel you like sounds as a style of
your own for its role ("TFO"), to pick under OWN on other channels.

The analysis runs on its own thread, never on the audio thread; nothing
is sent anywhere. Fifteen presets are starting points per role and genre
with their reasons (BLACK METAL GUITAR, DOOM GUITAR WALL, GROWL VOCAL,
BLACK METAL SHRIEK, RITUAL CHANT, SHAMAN DRUM, DOOM BASS, DARK AMBIENT
DRONE, DEATH INDUSTRIAL TEXTURE and more). CLAP and VST3. In NIRUDAW,
STRIP KITS put it first on every part of a kit with the part's role and
the kit's genre, ready to LEARN.

[Notes](plugins/nirusmarteq/NOTES.md)

## NIRUDDS

![NIRUDDS](docs/screenshots/nirudds.png)

A dungeon synth ROMpler: the keyboard of a cold winter night in 1993,
and a whole album in one plugin. Sixteen **parts** play on MIDI channels
1 to 16, each a **voice** from a ROM of 153: organs (CRYPT ORGAN,
CATHEDRAL ORGAN, FUNERAL ORGAN), choirs (CRYPT CHOIR, MONK CHANT, FROST
MAIDENS), strings (DUNGEON STRINGS, CELLO LAMENT, STRING MACHINE, the
TAGELHARPA), brass (NORTH HORN, BRONZE LUR, FUNERAL TROMBONES), winds
(WIZARD FLUTE, BONE FLUTE, SHAWM), harpsichords, lutes and harps, keys,
bells, timpani, frame and war drums, dark pads and drones, atmospheres,
and a bank of **heavy** ones: ABYSS ORGAN, SUB CHOIR, DOOM BRASS, WAR
DRUMS, IRON DRONE, BLACK MASS, FUNERAL BELL, LEVIATHAN, BLACK MONOLITH,
HELL CHOIR and more.

The ROM is NIRUDDS's own: every voice is rendered once from the suite's
engines (NIRUSYNTH, NIRUSOUNDSCAPES, NIRUKEYS) into short looped 16-bit
multisamples at 32 kHz, the way a module's ROM was made, and kept in
`~/.cache/nirux-audio/nirudds/` (a voice takes a moment the very first
time, then loads at once; a deleted cache is made again). No vendor ROM,
no samples of unclear origin. It plays like a 90s module: per part a
**layer** voice, **TVF** (cutoff, resonance), **TVA** (attack, decay,
release, velocity), an **LFO** for vibrato and tremolo with a delay,
**portamento**, Poly, Mono or Legato, octave, transpose and fine tune,
an insert (low and high shelf, drive), level, pan and three sends.

**ERA** puts a machine between the ROM and the output: HOME KEYBOARD 85
(22 kHz, 8-bit companded words, drop-sample pitch, a dull DAC and its
hiss), ROMPLER 91 (32 kHz, 12 bits, linear), GM MODULE 95 (16 bits,
four-point, a steeper DAC) or CLEAN, for the whole instance or per part.
The master has dark 90s reverbs (**HALL**, **CATHEDRAL**, **CAVERN**,
**DUNGEON**, with long tails and freeze), a **BBD** or **digital**
chorus, a **tape delay**, a **cassette** (wow, flutter, hiss,
saturation, generation loss), EQ, glue and a limiter, and an **ATMOS**
bed with no notes: wind, fire, rain, cave drips or the deep earth. Four
macros do the most: **DARKNESS**, **AGE**, **SPACE**, **MOTION**.

**MIDI**: CHANNELS (part N hears its channel), KEYBOARD (every part
marked KBD plays from one keyboard, split and layered by key range: a
whole performance from one track) or SELECTED. Program change picks the
voice; mod wheel, volume, pan, expression, sustain and CC 91/93 work per
part. Every part has its own stereo output; in NIRUDAW, PART OUTPUTS (A
TRACK PER PART) in the track menu makes an audio track per part that
played, named after what it plays (ORGAN, CHOIR, WAR DRUMS ...), so the
DUNGEON strip kits find them, and takes those parts off the main output.

**Your own sounds**: any part plays an **SFZ**, a **SoundFont 2** preset
(`file.sf2#N` picks the preset), a **WAV**, **FLAC**, AIFF or Ogg file
(its root and loop from the `smpl` chunk or its name) or a folder of
files named by their notes, through the same TVF, TVA, era and effects
(voice USER SAMPLE, Own sample on the PARTS page). The library folder is
`~/.local/share/nirux-audio/nirudds/samples`; the NIRU CC0 dungeon pack
(`~/Music/Instruments/CC0 Instruments/NIRU-CC0-DUNGEON`, its SFZ files)
shows up in it by itself. A `pack.toml` beside the sample (as the CC0
packs and NIRU instrument packs have) gives its release after note off
(`release_ms`) and one gain for the pack (`gain_db`).

Pages: **MAIN** (the sixteen parts with level, pan and reverb), **PARTS**
(a page per part, the voice list with `,` and `.` to step, `[` and `]` for
the part), **FX** and **ERA**. The LCD shows the part and its voice; a
small pixel scene (a keep at night, torches that flicker with the music,
fog that follows SPACE, snow, rain or embers with the ATMOS part) can be
turned off. Presets: 32 performances (Classic Dungeon, Winter, Comfy,
Black Metal Intro, Crypt And Ritual, Doom Intro, Death Industrial,
Heavy, and three sixteen-part song kits on NIRUOMEN's DUNGEON channels:
melody 1, chords 2, bass 3, drone 4, brass 5, second lead 6, drums on 10
with war drums on 35 and 36, snare 38, timpani 41 and 43, crash 49, gong
52) and 26 voice presets. INIT uses the same layout. CLAP and
VST3.

[Notes](plugins/nirudds/NOTES.md)

## NIRUDAW

![NIRUDAW, the Record view](docs/screenshots/nirudaw-record.png)

The lean DAW of NIRUX AUDIO (`nirudaw`, NIRUDAW in the launcher): it
records, edits, mixes and plays live with the plugins of this package,
each one hosted inside NIRUDAW. Four views on F1 to F4 (RECORD, EDIT, MIX
and LIVE), undo for everything, automation written by hand or drawn,
export of mixes and stems (WAV, FLAC, MP3) and of a REAPER project, the AKAI MPK
mini 3, KORG nanoKONTROL2 and Behringer FCB1010 without setup, and a backup
laptop that follows the main one on stage. Each track shows its
instrument, its preset (step with the arrows or `Ctrl+Left/Right`, or pick
from a searchable list) and its effects; a track can be rendered or frozen
to audio, and Settings has a TEST page for the outputs, inputs and MIDI
devices with a hardware checklist. Mix has three looks: DEFAULT, COMPACT
and CONSOLE, a vintage desk built on NIRUSTRIP with VU needles, and HEAT
gives the mix an analogue desk's colour with a loudness-matched A/B. Edit
has a drum grid with DRUMMER (grooves, fills and phrases written by role on
whatever kit the track plays, rows by limb, LIMB CHECK, .mid import by
role), Record a sample panel, projects keep versions and an
undo history list. For the stage (1.2): a setlist with the next song made
ready, show mode, good-moment markers, parts that glide into their mix and
MIDI clock from an MPC One; for writing: bars inserted, deleted and copied
across the song, comping, clip effects (reverse, half speed, extreme
stretch), retro capture of what was just played, NIRUOMEN's Generate in
Edit, preset variation, slow automation shapes and a loudness-matched
reference A/B. The engine and the window are
separate programs, so the sound goes on if the window crashes. It records
through plugins at 128 frames: the worker threads run real time just
under the audio thread, the CPUs are kept awake while sound runs, and
`nirudaw rtbench` measures what this computer can do. The full
guide: [docs/NIRUDAW.md](docs/NIRUDAW.md).

![NIRUDAW, the piano roll](docs/screenshots/nirudaw-edit.png)

![NIRUDAW, the mixer](docs/screenshots/nirudaw-mix.png)

![NIRUDAW, the mixer as a CONSOLE](docs/screenshots/nirudaw-console.png)

![NIRUDAW, the Live view](docs/screenshots/nirudaw-live.png)

## NIRUMASTERLAB

![NIRUMASTERLAB, the quick start](docs/screenshots/nirumasterlab-app-start.png)

From finished mixes to a release in every format: an app for whole albums
and a plugin for the master bus, sharing one mastering chain and the same
presets.

### Quick start

A good master without a lot of settings:

1. Open NIRUMASTERLAB. The quick start opens on the first launch and with
   New (or press START).
2. **Your songs:** drop the mixes or their folder on the window from your
   file manager, or ADD FILES. Each mix is checked as it comes in
   (limited, clipped, no headroom, DC, 16-bit), with how to render it again
   from REAPER. From REAPER itself, the action **NIRUX - Send to
   MASTERLAB** (reaper-suite 1.5.0) renders the regions as premasters and
   opens them here, in order and named.
3. **Style:** the one the mixes sound like is marked with a star (or the
   one the album's genre names); pick any, from the heavy and dark ones or
   the general ones (Rock, Pop and Modern, Electronic, Hip Hop, Acoustic
   and Folk, Jazz and Classical, Spoken Word and Podcast). **How loud:**
   Dynamic, Balanced or Loud, with the LUFS beside each word. **Between
   songs:** Even, or Keep the album's dynamics so quiet songs stay quiet
   (the style chooses one for you).
4. **Release on:** Bandcamp + streaming, Spotify / Apple, CD + DDP,
   12-inch LP, 7-inch single, Cassette C60 or Everything.
5. **MASTER ALBUM.** It plays at once on the Master page. The bar on top
   says what is ready to release (a light per deliverable); click a light
   for the details and the FIX buttons. RENDER ALL puts the masters in
   `~/Music/Masters/<Album>/<format>/`.

Everything else is still there for fine-tuning: the macros, the Assist
panel (style, target, the suggestion from the mixes, matching a reference
or your previous album), the Ready tab, and Tonal, Inserts, Advanced,
Disc, Report and Help in the MORE menu, or every tab at once with PRO.
Press B for before and after at the same loudness. Every turn of a knob is
an undo step. Help (F1) has a five step guide and explains the words
(LUFS, true peak, PLR, dither, DDP...); F1 over a control opens its word.

**Hear it at once.** With songs in, clicking a style or a target (on Start
or in Assist) plays it straight away from the loudest 15 seconds of the
track, looped, and every choice plays at the same loudness as the others
(LEVEL MATCHED), so the louder one never wins by being louder; a line
says how much was compensated and what changed. `[` and `]` step through
the styles, 1 2 3 choose Dynamic, Balanced or Loud, P listens through
every style in turn, F stars what you like and C switches between the
starred ones (BLIND hides their names until REVEAL). The Variants strip
keeps up to four versions (Alt+1 to Alt+4); MAKE 3 VARIANTS fills them
from the mixes. Hold D to hear only what the master changes, or O for the
original mix. L loops; drag on the position bar to loop another part.

![NIRUMASTERLAB, the app's album page](docs/screenshots/nirumasterlab-app-album.png)

**Eight macros** do the musical work: **Loudness** (the target; Auto level
sets the input and the drive into the true-peak limiter for it),
**Weight** (body without mud, or leaner), **Warmth** (tube, console or
transformer harmonics and a softer top), **Air**, **Glue** (bus
compression that keeps the punch), **Width** (with mono lows), **Clarity**
(mud and harsh resonances cut only when they stick out) and **Tape**
(saturation, head bump, the top end of a cassette or a reel, wow and
flutter, from subtle to obvious). The Advanced page has the detail: EQ
(minimum phase, linear phase in renders, mid/side air), dynamic EQ, a
mastering de-esser, multiband and glue, tape speed and formulation, soft
clip, ceiling, dither.

**The app** (`nirumasterlab`, in the application menu):

* **Album:** add mixes (WAV, RF64/BWF, FLAC, AIFF, MP3, Ogg), order them,
  gaps, crossfades, fades and edit points, a track chain per track (trim,
  level offset, tilt, low, air) before the album chain, metadata (titles,
  artists, ISRC, UPC/EAN, CD-Text), and an overview of every track's
  loudness with the album's consistency. Track mode puts each track on the
  target; Album mode keeps the record's own dynamics.
* **Listen:** playback through PipeWire (its JACK, or ALSA), the master
  live as you turn the macros, level matched A/B against the mix and a
  reference track, and previews of the deliverables: CD 16-bit, vinyl,
  tape, the streaming platforms' levels (Spotify Normal and Loud, Apple
  Music, YouTube, Tidal, Amazon Music, Deezer, SoundCloud; from the
  measured loudness, per track or per album) and the codec: MP3 320, MP3
  128, AAC 256 or Opus 160 through the real encoder, in time with the
  master, with the codec's difference.
* **Deliver**, all at once, each with automatic checks and a report (text
  and HTML, with MD5 checksums):
  * Digital: WAV (BWF, ISRC, loudness) and FLAC (tags, ISRC, cover) at 44.1,
    48 or 96 kHz, MP3 320 or V0 with ID3 (needs `lame` or `ffmpeg`), the
    true peak checked again after MP3 and AAC encoding.
  * CD: 16-bit with dither, frame aligned, pregaps, indexes, ISRC, UPC and
    CD-Text, Red Book checks, a DDP 2.0 image and CUE/BIN.
  * Vinyl: a 24-bit WAV per side for 7, 10 or 12 inch at 33 or 45, a timing
    sheet, checks of the low end, phase, top end, sibilance and the inner
    grooves; no hard limiting.
  * Tape: a WAV per side for C46, C60, C90 or a reel, reference tones and a
    saturation preview.
* **DDP:** open a DDP image, verify its checksums, see its tracks, PQ codes,
  ISRCs and CD-Text, play it and export it as WAV or FLAC. The official DDP
  specification is not public: check images in an established DDP player
  or with the plant before production.
* Projects are plain TOML (`.nmlab`) with relative paths. `nirumasterlab
  --render album.nmlab` renders without a window. `nirumasterlab --batch
  DIR --style Rock --target Balanced --bundle streaming` masters every loose
  file in a folder on its own, with a report per file and a summary.

![NIRUMASTERLAB, the timeline](docs/screenshots/nirumasterlab-app-timeline.png)

**New in 0.15: hear it, find your way, go deeper.**

* **Hear it immediately** (above): styles, targets and variants play the
  moment you click them, level matched, on a loop of the loudest 15
  seconds; listen through every style, star, compare blind; hold D for the
  delta or O for the original. Before and after no longer pumps, and
  listening never starts a new measurement of the album.
* **Clearer:** Ready is a main tab, MORE is a menu under the tabs, Help
  explains every word (F1 over a control opens it) and lists every key in
  one key map without clashes. Every knob gesture, preset, variant and
  audition is one undo step.
* **The detail layer** (Advanced, with Bands and Output in its own row):
  an ON switch on every stage, band solo to hear what one band works on,
  the multiband's threshold, ratio, attack, release and gain per band, an
  M/S EQ, the EQ curve with the dynamic EQ live, limiter character and
  look-ahead, noise shaping curves, Punch, and Restore for over-limited
  mixes. LIVE ANALYSIS on Master shows the spectrum against the style's
  target, a spectrogram, a vectorscope and the loudness with its PSR.
* **As the listener hears it:** listen through a real codec on the Deliver
  page (C picks MP3 320, MP3 128, AAC 256 or Opus 160; X switches to the
  master and back, Shift+X plays what the codec changes); the streaming
  preview from the measured loudness for eight platforms, per track or per
  album ("Spotify turns this down by 4.2 dB"); a reference list on the
  Tonal page (Shift+R and Alt+R switch, each level matched at the master's
  place in the song, with the difference in tone, width and punch);
  Report, LOUDNESS with each track's loudness over time, its range and
  punch and every platform, also as PDF; a listening package for clients
  and plants (FLAC or Opus, MD5 sums, PQ list, ISRC, CD-Text and an
  offline HTML player).
* **Batch:** `nirumasterlab --batch` masters a folder of loose files.

![NIRUMASTERLAB, the Listen side: styles, stars, blind and the log](docs/screenshots/nirumasterlab-app-listen.png)

![NIRUMASTERLAB, the Bands page: the EQ curve, the multiband per band and the M/S EQ](docs/screenshots/nirumasterlab-app-bands.png)

![NIRUMASTERLAB, the live analysis on the Master page](docs/screenshots/nirumasterlab-app-analysis.png)

![NIRUMASTERLAB, listening through a codec on the Deliver page](docs/screenshots/nirumasterlab-app-codec.png)

**New in 0.14: easy to use, easy to get good results.**

* **Quick start** (above): songs, style, release, MASTER ALBUM; skip it
  from then on with "Open on the Album page" (remembered).
* **Ready to release:** a bar on every page with a light per deliverable
  (green, amber, red) and one for the mixes coming in. Every warning has a
  suggestion and, where it can, a FIX button, heard at once and undone
  with Ctrl+Z: the low end not mono (Mono below), a true peak over (the
  ceiling), MP3 or AAC that would clip (a lower ceiling for the digital
  files), too loud for the style (its Balanced target), a bright track
  near a record's label (earlier on the side, or the highs tamed), a side
  too long (which track to move to which side), a tape too short.
* **Assist** on the Master page: the style with its preset, the target in
  words (Dynamic, Balanced, Loud) with the LUFS and an exact field, the
  suggestion from the mixes with its reasons ("more low end than typical
  doom; Weight lowered") and APPLY, and **match a reference**: a reference
  track or your previous album (a folder of masters or a project) by a
  smooth, limited EQ curve (+-4 dB) and the loudness, with an amount.
* **Before and after at equal loudness:** B switches; the louder one is
  turned down, never the quieter up. Shift+B leaves the comparison.
* **Listening simulations** in the monitor strip: phone, laptop, car,
  earbuds and a small Bluetooth speaker (approximations, monitor only,
  never rendered).
* **Deliverable bundles** with one click, the masters in
  `~/Music/Masters/<Album>/` by default, the last choice remembered.
* **Tabs:** Start, Album, Timeline, Master, Ready and Deliver; the MORE
  menu for the rest, or PRO for every tab (remembered). Nothing was
  removed.
* The timeline's playhead glides at the display's refresh rate, and the
  view glides a page when the playhead nears its edge.

![NIRUMASTERLAB, ready to release: the checks and their fixes](docs/screenshots/nirumasterlab-app-ready.png)

![NIRUMASTERLAB, the Assist panel with a reference matched](docs/screenshots/nirumasterlab-app-match.png)

**New in 0.13: a complete mastering suite.** The pages are Album,
Timeline, Master, Advanced, Tonal, Inserts, Deliver, Disc, Report and Help.

* **Any window size:** tiled by NIRUWM the app fills the tile, laid out
  for it and scaled crisply; floating, it has its own size. Gear menu >
  Window: "float at its own size" makes it start floating (or add a NIRUWM
  rule `[[rules]] class = "nirumasterlab" floating = true`).
* **Text fields** are typed into in place, in mixed case with the X
  clipboard, and checked as you type: ISRC, UPC/EAN check digit, ISWC,
  dates and times; CD-Text warns about characters outside Latin-1 (å, ä
  and ö are fine).
* **Timeline:** clips with waveforms, the master's short-term loudness and
  true peaks, the error scan. Drag clips (what follows moves along), drag
  one up or down out of the lane to reorder, trim edges, fade handles with
  linear, smooth, S and log curves, crossfades by overlap, split (S), a
  gain line, repair per clip (noise, hum, clicks; nothing is written to
  your files). CD markers apart from the clips: track starts, pregaps,
  index marks (M), a hidden track before track 1. Vinyl and tape sides
  with their lengths. Snap to CD frames, edges and a grid; undo and redo
  with a history.
* **Master:** the macros, Listen, and a panel for presets (save, save as
  new in a style subfolder, rename, delete, star, shared with the plugin),
  snapshots (named versions of the sound, switched level matched to each
  other; the first four are the Variants strip) and templates (everything
  but the audio).
* **Side A, then side B:** put both sides in one project with a side per
  track, or master side B in its own project and use "Import mastering
  from project" on side A's: the same settings and the same album level,
  locked.
* **Tonal:** the master's spectrum against a target curve per style and
  against the reference; the monitor calibration.
* **Monitor strip** on every page: stereo, mono, mid, side, L/R swap,
  polarity, dim, mute, volume, pink noise, and the listening level in dB
  SPL.
* **Inserts:** CLAP and VST3 effects before and after the NIRUMASTERLAB
  chain and before each track's chain, each in its own process (a crash
  takes only the plugin down), with their editors, saved states, latency
  compensation and bypass.
* **Deliver:** also AAC (M4A) and Opus, file name templates, the album as
  one file with track markers, a render queue, a range or track render,
  an "Apple Digital Masters"-style check (an approximation), plant
  documents, Collect (every source into the project's folder).
* **Disc:** the DDP reader, burning a reference CD (DAO, CD-Text, ISRC)
  with cdrdao, simulate, and a verify that reads the disc back with
  cdparanoia and compares every sample.
* **Mix revisions:** Replace mix keeps every edit; a watch folder (such as
  REAPER's Renders) offers new versions.

| Keys | |
| --- | --- |
| Space, B, R | Play or stop, master or mix, the reference |
| Shift+R, Alt+R | The next or the previous reference |
| L, [ ], 1 2 3 | Loop, the style before or after, Dynamic, Balanced or Loud |
| Alt+1 ... Alt+4 | Variant 1 to 4 |
| P, F, C | Listen through all styles, star, compare the starred |
| Hold D, hold O | The delta, the original mix |
| Deliver: C, Shift+C | Listen through the next codec, back to the master |
| Deliver: X, Shift+X | Codec or master, the codec's difference |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+S, Ctrl+O, Ctrl+N, Ctrl+R | Save, open, new, render |
| Ctrl+1 ... Ctrl+9 | The pages as shown: Start, Album, Timeline, Master, Ready, Deliver, Advanced, Tonal, Inserts |
| F1 or ? | Help: five steps, the words explained, every key (over a control: its word) |
| Timeline: S, M, T | Split, index mark, track start at the playhead |
| Timeline: arrows | Nudge a clip (Shift: 1 s), previous and next clip |
| Timeline: + - 0, G, L | Zoom, the whole album, snap, play the range |

**The plugin** (CLAP, VST3) puts the same chain on the master bus with
every meter (BS.1770 loudness, LRA, true peak, PLR, correlation, the lows'
correlation, band balance), live checks for the deliverable you preview and
Auto level that learns while the song plays. Its Bands, Output and Analysis
pages have the detail layer and the live analysis. About 2 to 4.5 % of one core
at 48 kHz, 7.4 ms of latency (reported).

70 presets: three or more for Dark Ambient, Death Industrial, Industrial,
Death Metal, Black Metal, Doom, Funeral Doom, Sludge and Stoner, Dungeon
Synth, Pagan and Neofolk, Gothic and Darkwave and Drone, three each for
Rock, Pop and Modern, Electronic, Hip Hop, Acoustic and Folk, Jazz and
Classical and Spoken Word and Podcast, a Vintage
family (70s Tape Warmth, 80s Cassette Demo, 90s CD Era, Rehearsal Tape
Black Metal, Warm Reel to Reel, Transformer Warmth) and delivery presets
such as Vinyl Doom. [Notes](plugins/nirumasterlab/NOTES.md)

![NIRUMASTERLAB, the deliverables](docs/screenshots/nirumasterlab-app-deliver.png)

## NIRUUTIL

![NIRUUTIL](docs/screenshots/niruutil.png)

The utility for every track and bus, with no latency and next to no CPU:
input Trim and output Gain, polarity per channel, Swap, a DC filter,
Channels (Stereo, Mono, Left, Right, Mid, Side, M/S Encode and M/S Decode),
Width (0 to 200 %), Bass Mono below a frequency, Balance and a Mono Check.
The meters show loudness to EBU R 128 (momentary, short-term and
integrated, which starts again when you press play), true peak, the
correlation, a spectrum and a vectorscope. At its default settings the
output is the input, bit for bit. 16 presets such as Mono Check, Bass Mono
120, M/S Encode and Vinyl Ready. [Notes](plugins/niruutil/NOTES.md)

## NIRUREPAIR

![NIRUREPAIR](docs/screenshots/nirurepair.png)

Repair for recordings: spectral Denoise from a learned noise profile (turn
Learn on over a part with only noise; the profile is saved with the
project) or by following the noise floor, Hum removal (Auto, 50 or 60 Hz
with up to 12 harmonics), De-click, De-crackle, De-plosive and De-clip, and
Delta to hear only what is removed. The latency is fixed at 2304 samples
(48 ms at 48 kHz) and reported to the host. A first version for tracks and
stems in real time. 16 presets such as Learn and Clean, Hum Away (Auto),
Vinyl, Vocal Plosives, Podcast Voice and De-clip.
[Notes](plugins/nirurepair/NOTES.md)

## Hardware controllers

Eight instruments and effects answer a small MIDI controller without any
MIDI learn: eight knobs sending CC 70 to 77 (on any channel) move the eight
main controls, called K1 to K8. Each of those controls shows its tag (K1
to K8) in the editor; the tag lights while the knob moves it.

**Soft takeover.** A hardware knob takes a control over only when it
reaches the control's current value, so a preset or automation never
jumps. Until then the tag shows an arrow up or down: turn the knob that
way until it catches. Moves from the knobs are written like any other
parameter change, so the host records them as automation.

**MIDI learn wins.** Where a plugin has its own MIDI learn (NIRUDAMB,
NIRUSVARTSYNTH), a
CC learned there is left to it and the knob standard steps aside for that
CC.

| Instrument | K1 | K2 | K3 | K4 | K5 | K6 | K7 | K8 |
|---|---|---|---|---|---|---|---|---|
| NIRUDRONE | Darkness | Texture | Motion | Distance | Decay | Arc depth | Space | Output |
| NIRUPULSE | Distance | Size | Darkness | Decay | Reverb | Delay | Sweep | Master |
| NIRUSOUNDSCAPES | Choir | Strings | Brass | Texture | Motion | Space | Darkness | Output |
| NIRUMOOD | Cutoff | Emphasis | Contour | Flt decay | Release | Glide | Space | Output |
| NIRU 4T DARKNESS | Track 1 | Track 2 | Track 3 | Track 4 | Reverb | Delay | Tape | Master |
| NIRUDAMB | Ch 1 | Ch 2 | Ch 3 | Ch 4 | Ch 5 | Ch 6 | Darkness | Master |
| NIRUDECAY | Decay | Flaking | Wobble | Hiss | Fade | Grit | Loop | Output |
| NIRUSVARTSYNTH | Veil depth | Shadow | Rot | Space | Wraith | Ghost | Drive | Darker |

NIRUDECAY is an effect: since 0.30 it has a MIDI input for the knobs (in
REAPER, send the controller's MIDI to its track).

### AKAI MPK mini 3

The factory setup of the MPK mini 3 fits as it is:

| Control | Sends | What it does |
|---|---|---|
| Knobs K1 to K8 | CC 70 to 77, channel 1 | The table above |
| Keys | Notes, channel 1 | Notes |
| Joystick up | CC 1 (mod wheel) | NIRUDRONE: Darkness; NIRUSVARTSYNTH: bow and scrape pressure |
| Joystick left and right | Pitch bend | NIRUDRONE: a slow, dark glide down to a fifth below (Bend Glide); NIRUSVARTSYNTH: bends the melody |
| Sustain pedal | CC 64 | NIRUDRONE: hold and freeze; NIRUPULSE: hold (a held pad keeps repeating) |
| Pads, bank A | Notes 36 to 43, channel 10 | NIRUPULSE: pads 1 to 8; NIRUSVARTSYNTH: Hold, Strike, Freeze, Ghost, Omen, Next, Sink, Hush |
| Pads, bank B | Notes 44 to 51, channel 10 | NIRUPULSE: pads 1 to 8 as ghosts (softer, darker, a step lower); NIRUDRONE: Arc events; NIRUSVARTSYNTH: the bed's eight objects |

NIRUDRONE's bank B plays eight events on the Pad Channel (10 by default,
SHAPE page): Break, Silence, Sub drop, Fifth, Freeze (held), Swell, Sink
and Storm. NIRUPULSE's ghosts come on its Ghost Channel (10 by default,
the Ghosts knob under PLAY). Notes 44 to 51 on any other channel (the
keys) stay notes. Projects saved before 0.30 keep both off.

**The apps** NIRUDRONE, NIRUPULSE, NIRU 4T DARKNESS and NIRUSVARTSYNTH listen to every
hardware keyboard and controller by default (AUTO in the MIDI list): plug one in and it plays, also when
it is plugged in after the start. Other programs' and virtual ports are
never connected by themselves; pick them in the list. A port chosen in
the list stays chosen. (The NIRUDAMB app hears every input and routes each
one in its own table, as before; the knobs work there too.)

## NIRU SYNC

The standalone apps (NIRUDRONE, NIRUPULSE, NIRU 4T DARKNESS and NIRUDAMB)
keep one tempo, one beat and one PLAY between them, without REAPER or any
other host. Start two apps and they play together: the first one leads,
the next ones follow its tempo and its bar.

- **SYNC: AUTO** (the default) or **SYNC: OFF**: the button in each app's
  bottom bar (and on SETUP). The line next to it says what the app does:
  `LEAD 72 BPM`, `FOLLOW 72 BPM · BAR 3.2` or `SYNC OFF`.
- **Tempo.** Change the tempo in any app and every app takes it (the last
  change wins). A tempo change starts 50 ms after it is made, at the same
  moment in every app, so the beat never jumps.
- **Play and stop.** PLAY or STOP in any app starts or stops them all;
  PLAY starts bar 1 in every app at the same moment.
- **The leader.** The first app started leads. When it quits, the next
  oldest takes over where the beat was, without a jump. An app following
  a MIDI clock (MIDI clock in) leads the group.
- **Accuracy.** Measured on a Linux PC with two apps: the beat of the two
  differs by 2 to 11 microseconds (median) and at most 26 microseconds,
  about one sample at 48 kHz.
- **Per app.** NIRUPULSE: the repeats of held pads (Repeat Grid on Beat)
  and the delay follow the group's tempo and grid. NIRUDRONE: the Arc
  counts its bars and its tempo-synced parts on the group's beat; a piece
  that ends stops NIRUDRONE alone, not the group. NIRU 4T DARKNESS: its
  tempo is the group's tempo, its LIVE page shows SYNC LEAD or SYNC FOLLOW.
  NIRUDAMB: its tempo, PULSE and loops follow the group. Apps without a
  tempo show the line and nothing more.
- **LAN.** Off by default. Turn LAN on (SETUP) in the apps on two
  computers on the same network and they sync with each other too (UDP
  multicast 239.255.73.77, port 47677, on the local network only). Any
  app on the network can then change the tempo: use it at home or in the
  studio, not on a shared network.
- **The plugins** in a DAW are not touched: there they follow the host.
- `NIRUAPP_SYNC=off` starts an app with sync off for that run.

The apps find each other through small files in
`$XDG_RUNTIME_DIR/nirux-audio-sync/` (your user only) and talk over UDP on
127.0.0.1. Nothing else is installed or needed; the protocol is the suite's
own (no Ableton Link).

### MIDI clock out

**CLOCK OUT** on SETUP sends MIDI clock (24 ticks per beat) and Start and
Stop to every hardware MIDI output, so a drum machine, an arpeggiator or a
sequencer plays in time with the apps:

- **LEADER** (the default): only the app that leads sends, so the clock
  comes from one place. When the leader quits, the next one carries on
  without a Start.
- **ALWAYS**: this app sends whether it leads or follows (for a second
  MIDI output with other gear).
- **OFF**: no clock.

The clock is sent ahead by the audio latency, so the hardware hears its
ticks together with the apps' sound. MIDI clock in (SETUP) still works the
other way: the app follows a clock from the hardware, and then the whole
group follows it.

### AKAI MPK mini 3 with NIRU SYNC

The MPK mini 3's arpeggiator follows its own tempo until it is set to
an external clock:

1. Open the **MPK mini MK3 Program Editor** (from Akai's download page).
2. In the arpeggiator settings, set **Clock** to **External**.
3. Send it to the MPK: **File > Send Program > RAM** (or to one of the
   programs, which then keeps it).
4. In the app that leads, set **CLOCK OUT** to LEADER (the default) or
   ALWAYS, and press PLAY.

The arpeggiator now runs at the apps' tempo and starts and stops with
them. Tap Tempo stops working while the clock is external; that shows
the setting took. The MPK only follows while clock is arriving: press PLAY
in the apps before playing the arpeggiator.

## The editor

Every plugin shares the same editor: the logo, a retro LCD with the preset
name in the NIRUX 8x8 font, A/B, SAVE and the gear menu, in the colours of
your desktop theme.

![NIRUTAPE in Niru Carl Larsson](docs/screenshots/nirutape-carl-larsson.png)

- **Colours** follow the NIRUX theme inside NIRUX, the current Omarchy theme
  on Omarchy, and Niru Noir elsewhere. The gear menu can also pick a fixed
  NIRUX theme.
- **Size**: 75 to 200 % from the gear menu; the first size follows the
  screen's DPI.
- **Help**: rest the mouse on a control and the LCD says what it does.
- **Knobs**: drag up and down (hold Shift for fine steps), scroll, double click
  for the default, right click to type a value into the LCD.
- **Presets**: click the LCD for the list, or the arrows for the previous and
  next. Large banks open by category, with Search (or type `/`), Favorites
  (the star in the LCD), Recent and Tags (such as Bass, Pad, Sweep, Doom or
  Goth) across categories; the arrows step within the list you browsed
  (Shift for all presets). Presets may carry `tags = "..."`. SAVE stores your own; right click one of yours in the list to delete
  it. Your presets are files in `~/.local/share/nirux-audio/presets/`.
- **A/B**: two settings to compare; the first click on B copies A.
- **Files** (a NIRUBEAT voice sample, a NIRUSAMPLE sample, an impulse
  response, a NAM model): click the file field for the file browser, below.

The settings live in `~/.config/nirux-audio/config.toml` and are shared by all
NIRUX audio plugins.

### Wood cheeks

Every plugin window sits between two narrow wooden cheeks, 13 pixels each
at 100 % (scaled with the editor), placed outside the panel: the window
gets wider, and the panel, its controls and where you click stay exactly
where they were. Each plugin's grain comes from its own name, so no two
are the same piece of wood. The cheeks are drawn once per size and kept,
so they cost nothing while the editor runs.

```toml
cheeks = "walnut"   # the default; "ebony" for nearly black wood, "off" for none
```

Open plugin windows follow a change at once and ask the host for their new
width. NIRUSETTINGS offers the same choice under Studio. NIRUDAMB keeps its
own cheeks, and NIRUMASTERLAB (an app) has none.

## Browsing your sounds

Every plugin that loads files (NIRUSAMPLE, NIRUBEAT's voice samples and
MAKE KIT FROM FOLDER, NIRUSPACE, NIRUNAM, and NIRUDRUMS' PLACES button)
opens the same file browser over its window. Files load where they are:
the project remembers the file's own path, nothing is copied unless you ask.

![The file browser in NIRUSAMPLE](docs/screenshots/nirusample-browser.png)

- **Places** on the left: the plugin's own library, then your places. The
  first time they are Drum machines (`~/Music/Drum-machines`), Music,
  Downloads (or Hämtningar) and Home, when those folders exist. "+ Add this
  folder" (or Ctrl+D) adds the folder you are in; right click a place to
  rename it, move it up or down, remove it or open it in the file manager.
  A place whose folder is missing (an unplugged drive) is shown dimmed and
  kept. Below the places: **Favourites** (star a file or a folder with the
  star at the left of its row, or the folder you are in with the star in
  the path bar) and **Recent** (the files you loaded last, in any plugin).
- **Moving around**: click a folder twice (or Enter, or the right arrow) to
  open it, Backspace or the left arrow to go up, the arrows at the top (or
  Alt+Left and Alt+Right) for back and forward, and any part of the path bar
  to jump there. Ctrl+L lets you type a path (`~/Music/...` or `/media/...`)
  and Enter goes there. Up, Down, Page Up, Page Down, Home and End move;
  typing the first letters of a name jumps to it; the wheel and the
  scrollbar scroll. Going up (Backspace, the left arrow, the up arrow at
  the top or a part of the path) selects the folder you came out of and
  scrolls it into view, so you can go on next door instead of starting
  over. Hidden files stay hidden until HIDDEN (or Ctrl+H). Each plugin
  instance opens its browser where it was last time (for each field), and
  a new instance opens in the folder any instance of that plugin used last,
  with the loaded file selected.
- **Finding**: the filter (click it, or type `/` or Ctrl+F) narrows the
  folder as you type, every word must be in the name. Enter (or SEARCH
  SUBFOLDERS) looks through every folder below for names with those words,
  and lists what it finds with the folder each one is in; Escape or STOP
  SEARCH stops it. It shows at most 2000 hits.
- **Files** show their length, sample rate, channels, size and date (WAV,
  AIFF, FLAC and Ogg headers are read in the background). Click a column
  title to sort by name, length, size or date, again to reverse.
- **Hearing and loading**: with AUTO PREVIEW on (the default), one click on
  a file or an arrow key plays it through the plugin's output at once, so
  you hear it in REAPER without routing; a second click or Enter loads it.
  Space or PREVIEW plays the selected file, STOP stops it. LOAD loads it,
  COPY TO LIBRARY copies it into the plugin's library first (the old import),
  and a zip in the list is imported into the library when you load it.
  NO FILE unloads, FILE MANAGER opens the folder you are in. Right click a
  row for more (show a search hit in its folder, add a folder as a place).

Places are kept in `~/.config/nirux-audio/places.toml`, shared by every
plugin, and you can edit it by hand (`nirux-audio doctor` shows it):

```toml
[[place]]
name = "Drum machines"
path = "~/Music/Drum-machines"

[[place]]
name = "Field recordings"
path = "/media/usb/Field Recordings"
```

Each `[[place]]` is shown in this order; `~/` is your home folder, a place
without a `name` is named after its folder. Favourites, Recent and the last
folder of each plugin are kept in `~/.config/nirux-audio/browser/`. Dragging
files from a file manager onto the plugin window is not supported (the
plugin window lives inside the DAW's window, which handles drops itself).

## External plugins

NIRUX AUDIO also installs a few free plugins by other authors and keeps
them at a pinned version. They are third-party software, not NIRUX code:
each comes unchanged from its authors' own Linux release, keeps its own
name, look and license, and is not themed. Today there is one:

| Plugin | What | License | Upstream |
| --- | --- | --- | --- |
| TONE3000 | NAM guitar and bass amp captures and IRs, browsed and downloaded from tone3000.com, as CLAP, VST3, LV2 and a standalone app | MIT | [tone-3000/tone3000-plugin](https://github.com/tone-3000/tone3000-plugin) |

The installer (and so `nirux extras install nirux-audio` and every update)
downloads the pinned release, checks its SHA-256 and that the archive holds
only plain files in its own folder, and copies it to the places TONE3000's
own installer uses: `~/.clap/TONE3000.clap`, `~/.vst3/TONE3000.vst3`,
`~/.lv2/TONE3000.lv2`, the app `~/.local/bin/TONE3000` with a desktop entry
and icon, and the factory presets in `~/.config/TONE3000/Presets/Factory`.
A copy you installed by hand in the same places is taken over. A download
that fails or does not match its checksum changes nothing and never stops
the NIRUX AUDIO install; the next update tries again. Upstream's
`install.sh` is not run (it may ask questions and install packages): the
installer only warns when libcurl, ALSA or FreeType, which TONE3000 opens
at run time, are missing.

```text
nirux-audio external list                the external plugins and their state
nirux-audio external status [NAME]       installed, off, or installed by hand
nirux-audio external install tone3000    install (or repair) it and turn it on
nirux-audio external update              bring every one that is on to its pin
nirux-audio external remove tone3000     remove it and turn it off
```

`remove` deletes only what NIRUX AUDIO installed: the plugin files, the app
and its desktop entry, and the factory presets it copied. Your own TONE3000
presets, its settings and its log in `~/.config/TONE3000` stay. A plugin
you removed stays off on later updates (`~/.config/nirux-audio/external.conf`
says `tone3000 off`) until `nirux-audio external install tone3000`. To skip
all external plugins in one install, run it with `NIRUX_AUDIO_EXTERNAL=off`.
`./uninstall.sh` removes them too, but leaves the choice as it was.

## Install

NIRUX installs the prebuilt bundle from the GitHub release
(`nirux-audio-VERSION-x86_64-linux.tar.gz`, checked against the SHA-256 that
NIRUX pins): no cargo and no build, a few seconds. To install a
downloaded bundle yourself, unpack it and run
`./install.sh --prebuilt .` in its folder. The steps below build from
source.

On NIRUX:

```sh
nirux extras install nirux-audio
```

From this repository: `./install.sh` builds the plugins with cargo (it offers
to install cargo when it is missing) and installs them in `~/.clap`,
`~/.vst3` and `~/.lv2`, plus the `nirux-audio` command and the
apps NIRUDAW, NIRUMASTERLAB, NIRUDAMB, NIRU 4T DARKNESS, NIRUPULSE,
NIRUDRONE and NIRUSVARTSYNTH (`~/.local/bin/nirudaw` and so on, each with
a desktop entry and an icon). `./uninstall.sh`
removes them (`--purge` also removes your presets, libraries and settings).

Then let the DAW rescan its plugins (REAPER: Options > Preferences >
Plug-ins > Re-scan). The plugins are listed under the vendor NIRUX.

```text
nirux-audio list       the installed plugins and their formats
nirux-audio doctor     check that a DAW will find them
nirux-audio presets    open the folder with your own presets
nirux-audio kits       NIRUBEAT and NIRUDRUMS kits from ~/Music/Drum-machines
nirux-audio external   the third-party plugins it installs (TONE3000)
nirux-audio --version
```

The plugins need X11 (or XWayland) for the editor and nothing else.
NIRUSAMPLE records the desktop or one application with `pw-record` and
`pw-dump` from PipeWire (Debian: `pipewire-bin`, Void: `pipewire`), and
uses `ffmpeg` for audio formats it does not read itself, when they are
installed; everything else works without them.
NIRUMASTERLAB writes MP3 with `lame` (or ffmpeg's libmp3lame), AAC and
Opus with `ffmpeg`, burns CDs with `cdrdao` and verifies them with
`cdparanoia` when they are installed (the same package names on Debian,
Arch and Void; `nirux-audio doctor` says which it found); it plays through
PipeWire's JACK library (`pipewire-jack`) or ALSA, and hosts plugin
inserts with `nirumasterlab-host`, installed next to it.
NIRUSYNTH and NIRUBEAT are instruments: put them on a track and send it MIDI.
To use NIRUBEAT's separate outputs in REAPER: set a voice's OUT to an extra
output, give the track 16 channels (the track's Route button), then
right-click the track > Build multichannel routing for output of selected
tracks. For NIRUBEAT's note names, open the MIDI editor and choose File >
Note names > Load note names from file > NIRUBEAT (the installer puts the
file in REAPER's MIDINoteNames folder), then View > Mode: Named notes.
NIRUGATE's sidechain is its inputs 3 and 4: give the track 4 channels and
send the key track to channels 3/4.
NIRUDRUMS: select its track and run the REAPER action "NIRUDRUMS - Build
multichannel tracks" (Actions > New action > Load ReaScript, from
`Scripts/NIRUX` in REAPER's resource folder, where the installer puts it):
it gives the track 32 channels and builds a folder of named tracks, one per
output. "NIRUDRUMS - Humanize selected MIDI items" bakes the drummer's
timing into the notes if you want to see and edit it.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --release --all-targets -- -D warnings
cargo test --release
cargo run --release -p xtask -- bundle dist          # every plugin as CLAP, VST3 (and LV2)
DISPLAY=:99 target/release/xtask hosttest dist      # load them like a DAW (use a private Xvfb)
AUDIOGATE_DISPLAY=:99 cargo run --release -p xtask -- gate dist --out gate-out   # the audio quality gate
cargo run --release -p niruverb --example snap -- niru-nord out.png
```

`xtask gate` is the release gate for sound: every plugin and every factory
preset at 44.1 to 192 kHz and block sizes 16 to 4096, NaN and denormal checks,
silence, reported against measured latency, state and old-state loading,
golden fingerprints of every preset, clicks on automation and switches, a
fuzz pass, no allocation or locks on the audio thread, CPU against a
ThinkPad X240 budget, and clap-validator, pluginval (VST3) and the LV2
validators when they are installed. `--bless` records new baselines in
`gate/` after a deliberate change of sound. See
[docs/AUDIT-2026-12.md](docs/AUDIT-2026-12.md) for what it found.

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
MIT-licensed NeuralAmpModelerCore. NIRUDRUMS and NIRUKEYS decode FLAC with claxon (Apache-2.0,
`plugins/nirudrums/licenses/claxon-Apache-2.0.txt`).

The sample pack of NIRUKEYS' Grand (sampled), downloaded separately by
`nirux-audio piano install`, is the Salamander Grand Piano V3 by Alexander
Holm, licensed under Creative Commons Attribution 3.0
(https://creativecommons.org/licenses/by/3.0/), from FreePats
(https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html). The pack is
changed: 8 of the 16 velocity layers, converted to 16 bit, renamed and
listed for NIRUKEYS (`tools/piano-pack.sh` makes it). Its README.txt carries
the credit. No samples are in this repository or the plugin releases.

TONE3000, installed by `nirux-audio external`, is third-party software by
TONE3000 under the MIT license (https://github.com/tone-3000/tone3000-plugin).
It is downloaded from its own releases and is not part of this repository
or the NIRUX AUDIO releases.
