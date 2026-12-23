# NIRUSTRIP: VINTAGE CONSOLE

NIRUSTRIP is a channel strip modelled on eight kinds of vintage mixing
console: a preamp with input transformer, the desk's high-pass and
low-pass filters, its EQ, its compressor and an expander/gate, and an
output transformer (or the desk's mix bus amplifier), with per-instance
analog tolerances and the desk's own noise. It is light enough for every
channel of a session, and it works on a channel, a subgroup or the mix bus.
CLAP, VST3 and LV2.

All of it is original modelling of the behaviour of classic desk types,
described by era and character. The plugin, its presets and these notes
name no brands or products.

## Signal flow

```
in -> Input, Phase
   -> PREAMP: input transformer and amplifier (oversampled 2x or 4x)
   -> High-pass (the desk's slope), Low-pass (12 dB/oct)
   -> EQ and DYNAMICS in the chosen Order
        EQ: low shelf, low-mid bell, high-mid bell, high shelf (Console),
            or the boost-and-cut shelves (Program)
        DYNAMICS: expander/gate, then the compressor (Makeup, parallel Mix)
   -> OUTPUT STAGE: output transformer and line amp, or the mix bus
      amplifier in Bus mode (oversampled 2x or 4x)
   -> + desk noise (hiss and hum, Noise Mode Follow)
   -> Output (Auto Gain undoes Input and the stages' level change)
```

- Stereo: both sides run through the same models with their own state;
  the dynamics are linked (one gain for both sides, the image never moves).
- Settings are read once per 32-sample slice. The EQ is redesigned only
  when its smoothed settings move (30 ms smoothing, frequencies and widths
  in the log domain), the colour stages walk their curves linearly through
  the slice, every gain ramps per sample.
- A change of Model, Mode, Order, EQ Mode, Stepped, Phase or Quality fades
  the output out (3 ms), switches and clears the state, and fades back in:
  no clicks (tested).
- Latency: 0 samples. The oversampling filters are the kit's minimum-phase
  polyphase IIR half-bands; an impulse's peak comes out on its own sample
  at 2x and 4x (tested).

## The models

Each model sets the preamp and transformer curves (headroom, bias for even
harmonics, knee hardness, how much harder the bass hits the iron, a little
hysteresis), the bass bloom and high softening that come with Drive, a band
limit on some desks, the EQ's shelves, bells and switch positions, the
compressor type for channels and for the bus, and the noise.

| Model | Era and type | Character |
| --- | --- | --- |
| Albion | British 1970s class-A desk with transformers | Thick and warm, a silky top. Strong second harmonic, the iron saturates the bass first, a little bass bloom. Inductor bells (cuts wider than boosts), resonant shelves that dip before they boost, third-order high-pass. Diode-bridge compressor. |
| Regent | British 1980s VCA console | Clean and punchy. A firm knee with mostly odd harmonics when pushed, little iron. Bells that narrow as they boost, plain shelves, continuous controls (stepped on third-octave points), third-order high-pass. Fast VCA compressor on channel and bus. |
| Coast | American 1970s discrete op-amp desk | Punchy, forward mids. Proportional-Q bells (the narrowest of the desks at full boost) with gains on switch steps of 2, 4, 6, 9, 12 and 15 dB and the classic switched frequencies. Aggressive VCA compressor. 60 Hz hum. |
| Valve | 1960s valve broadcast and studio desk | Tube warmth: the most even harmonics, soft knee, rounded broad bells, gentle shelves, a softened top and a 16 kHz band limit with Drive. Optical leveller on channels, vari-mu on the bus. |
| Rook | British 1960s and 1970s rock desk | A fat, idiosyncratic preamp with the most drive, a resonant bass shelf, a peaky high bell instead of a shelf, narrow mids. FET compressor on channels, vari-mu on the bus. |
| Garage | American 1990s affordable home-studio desk | Bright and a little hard: cheap op-amps that clip square (odd harmonics), no input transformer, a slight top lift with Drive, fixed 80 Hz and 12 kHz shelves with wide sweepable mids. VCA compressor. 60 Hz hum. |
| Porta | 1980s cassette portastudio | A narrow band (12 kHz limit and strong high softening with Drive), an input that saturates early, iron and tape-like memory, fixed 100 Hz and 10 kHz shelves. The loudest hiss of all (-70 dBFS). VCA on channels, opto on the bus. |
| Iron | Eastern Bloc broadcast desk | Cold and dense: the heaviest iron (bass saturates first by the widest margin), little even colour, a 15 kHz band limit, slow vari-mu compression, 50 Hz hum when you ask for noise. |

Each model has three stage settings: the preamp, the output stage of a
channel and the mix bus amplifier (Group mode uses halfway between the
last two).

### Measured harmonics (Drive 30 %, 1 kHz tone)

THD in dB relative to the fundamental at -18, -6 and 0 dBFS, and how far
the even harmonics are above the odd ones at -6 dBFS.

| Model | -18 dBFS | -6 dBFS | 0 dBFS | Even minus odd |
| --- | --- | --- | --- | --- |
| Albion | -45.4 | -33.4 | -27.5 | +12.6 dB |
| Regent | -60.6 | -46.0 | -36.4 | 0 dB (odd lead when hotter) |
| Coast | -52.0 | -39.6 | -32.5 | +7.6 dB |
| Valve | -39.2 | -27.4 | -22.0 | +22.2 dB |
| Rook | -44.4 | -32.5 | -26.6 | +13.7 dB |
| Garage | -66.0 | -48.7 | -37.8 | -5.0 dB |
| Porta | -46.4 | -34.3 | -28.1 | +10.7 dB |
| Iron | -51.9 | -39.2 | -31.6 | +5.5 dB |

The bass first: with Drive 40 % at -6 dBFS, a 41 Hz tone against a 1 kHz
tone: Albion -25.7 against -29.6 dB, Iron -28.2 against -34.9 dB, Valve
-21.6 against -23.9 dB; Garage (no input transformer) -44.2 against -44.0.

## Parameters

| Parameter | Range | What it does |
| --- | --- | --- |
| Model | 8 desks | The console (see above) |
| Mode | Channel, Group, Bus | Bus: the mix bus amplifier, the desk's bus compressor, a wider knee, program-dependent release (glue). Group: halfway |
| Order | EQ > Dyn, Dyn > EQ | The EQ before or after the dynamics |
| Input | -24 to +24 dB | Level into the preamp: hotter is dirtier |
| Drive | 0 to 100 % | The preamp's and the iron's colour. 0 is a clean wire |
| Phase | off, on | Polarity |
| High-pass | Off, 20 to 500 Hz | The desk's slope: third order (18 dB/oct) on Albion, Regent and Iron, second order on the others, each with its own resonance |
| Low-pass | 3 to 22 kHz, Off | 12 dB/oct |
| EQ In | off, on | The EQ in or out (the filters stay) |
| EQ Mode (Program) | Console, Program | Program: the low band boosts with a resonant shelf while Atten cuts with a broad shelf a little higher (the bump below, the dip above); the high band is a broad boost bell or a cut shelf |
| Stepped | off, on | Frequencies snap to the desk's switch positions (Coast: gains too). The display shows the frequencies in use |
| Low, Low Hz | +-16 dB, 25 to 500 Hz | Low shelf |
| Lo-Mid, LM Hz, LM Q | +-16 dB, 80 Hz to 4 kHz, 0.4 to 4 | Low-mid bell (the model scales the width and makes it proportional or inductor-like) |
| Hi-Mid, HM Hz, HM Q | +-16 dB, 400 Hz to 16 kHz, 0.4 to 4 | High-mid bell |
| High, High Hz | +-16 dB, 1.5 to 20 kHz | High shelf (a bell on Rook) |
| Atten | 0 to 16 dB | Program mode's low cut beside the boost |
| Comp In | off, on | The compressor in or out |
| Type | Desk, VCA, Diode, Opto, Vari-mu, FET | Desk: the model's own type (its bus type in Bus mode) |
| Thresh, Ratio | -40 to 0 dB, 1 to 20 | Where and how hard |
| Attack, Release | 0.1 to 100 ms, 20 ms to 2 s | Scaled by the type (FET: attack times 0.08) |
| Makeup, Mix | 0 to 24 dB, 0 to 100 % | Gain after the compressor, parallel blend |
| SC HPF | Off, 20 to 500 Hz | High-pass on the key of the compressor and the gate |
| Gate, Range | Off, -80 to 0 dB; 3 to 60 dB | Expander and gate: a steep (1:4) expander below the threshold, limited by Range (low Range: a gentle expander), 3 dB hysteresis, 30 ms hold, 0.4 ms open, 120 ms close |
| Output | -24 to +24 dB | Output level |
| Auto Gain | off, on | The output undoes Input and the colour stages' level change (measured on a -14 dBFS sine), so Drive and Input change the colour, not the level |
| Tolerance | 0 to 100 % | Analog part tolerance (see below) |
| Unit | Auto, 1 to 99 | Which channel of the desk this is: the seed of its tolerances. Auto uses the instance's own unit (saved with the project); kept when a preset is chosen, not automatable |
| Noise | Off, -30 to +20 dB | The desk's hiss and hum, relative to the model's own level |
| Noise Mode (Follow) | Always, Follow | Follow (default): the noise plays only while there is signal |
| Quality (4x OS) | 2x, 4x | Oversampling of the colour stages; no latency in either |

## The colour stages

- **Headroom.** At Drive 0 the curve's knee sits 18 dB above full scale and
  the stage is switched out (a wire: the whole strip nulls to better than
  -100 dB with Drive 0, EQ flat, dynamics out, Tolerance 0, in every model,
  mode and order). Drive moves the knee down linearly in dB, to 9 to 14 dB
  below full scale at 100 % (the preamp; the output stage less). Switching
  the stage in or out crossfades over 5 ms.
- **The curve.** A blend of the algebraic sigmoid and a rational tanh (the
  model's hardness), with a bias for the even harmonics, normalised to a
  slope of 1 at rest: quiet signals pass at unity, the harmonics grow with
  the level. One division and one square root per sample and lane.
- **The iron.** A low shelf lifts the bass before the curve and the exact
  inverse shelf takes it back after it (RBJ shelves of +G and -G cancel
  exactly), so loud bass reaches the curve first: it saturates, compresses
  and thickens the highs riding on it. The previous saturation error feeds
  a little into the next sample (zero at rest): a hint of hysteresis.
- **After the curve:** the de-emphasis (which also carries the static bass
  bloom), a DC blocker at 8 Hz, the high softening (a shelf) and the
  desk's band limit, all scaled by Drive.
- **Oversampling.** Both channels and both polyphase branches run as four
  lanes, and each stage works on a slice in three passes (up-sampling, the
  curve on every oversampled sample, down-sampling and filters) so the
  processor overlaps independent samples. The filters are the kit's (the
  same output as `niruaudio::dsp::oversample::Oversampler`, tested).
- **Compressor colour.** Desks whose compressor adds harmonics (diode
  bridge, vari-mu, opto) raise the output stage's bias with the gain
  reduction, so a hard-working compressor sounds thicker (with Drive above
  0).

### Aliasing

Tones at 4, 6, 7, 9 and 11 kHz (exact FFT bins, phase in f64), the
energy in every bin that is not a harmonic, relative to the fundamental,
worst case:

| Model | Drive 60 %, -6 dBFS, 2x | 4x | Drive 100 %, 0 dBFS, 2x | 4x |
| --- | --- | --- | --- | --- |
| Albion | -77 dB | -78 dB | -27 dB | -38 dB |
| Regent | -81 dB | -73 dB | -31 dB | -50 dB |
| Coast | -85 dB | -86 dB | -29 dB | -41 dB |
| Valve | -84 dB | -83 dB | -33 dB | -43 dB |
| Rook | -80 dB | -82 dB | -26 dB | -45 dB |
| Garage | -82 dB | -82 dB | -34 dB | -54 dB |
| Porta | -84 dB | -85 dB | -21 dB | -45 dB |
| Iron | -90 dB | -91 dB | -30 dB | -57 dB |

At normal settings aliasing is far below audibility in both modes. A
full-scale tone at 11 kHz into full Drive clips hard enough that its high
harmonics fold back at 2x; use 4x for extreme settings (the Portastudio
Grime and Death Industrial Strip presets do).

## The EQ

- **Console mode:** low shelf, two bells, high shelf with the model's
  slopes. Shelves with a Q above 0.707 overshoot: the dip before the boost
  of the class-A desk (Albion's 10 dB low boost at 110 Hz dips below -0.5
  dB between 150 and 600 Hz; Regent's does not). Proportional-Q bells
  narrow with gain (Coast: at +12 dB the bell is less than three quarters
  as wide, relative to Albion's constant-Q bell). Inductor bells cut wider
  than they boost (Albion, by 1.35).
- **Stepped:** each model's switch positions: Albion low 35, 60, 110, 220
  Hz, mids 220 Hz to 7.2 kHz, high 10, 12, 16 kHz; Coast the classic
  switched values and gains in steps of 2, 4, 6, 9, 12, 15 dB; Regent and
  Garage (continuous on the originals) third-octave points; the others
  their own few positions. Off: the knobs are continuous.
- **Program mode:** low boost +8 and Atten 8 at 60 Hz: +2.5 dB or more at
  30 Hz, -2 dB or less at 100 Hz (tested).
- Measured responses match the designed ones within 0.25 dB at 40 Hz to 14
  kHz for every model (tested); the display draws the same design.

## Dynamics

Feed-forward, gain computed in dB, keyed from the section's own input
through SC HPF, stereo linked.

| Type | Detector | Knee | Behaviour |
| --- | --- | --- | --- |
| VCA | peak | 3 dB | Attack and release as set; exact ratio (within 0.6 dB at 2:1 to 10:1, tested) |
| Diode | peak | 10 dB | The ratio rises as it digs in; attack no faster than 1 ms; colour with gain reduction |
| Opto | RMS (10 ms) | 12 dB | Attack no faster than 3 ms; release up to three times slower after long compression (program dependent, tested) |
| Vari-mu | RMS | 14 dB | Ratio grows with the reduction (soft first, firm deep in); slower attack and release; program dependent |
| FET | peak | 1 dB | Attack scaled to 8 microseconds .. 8 ms; bite |

Group mode adds 3 dB of knee and half the program dependence, Bus mode 6
dB of knee, a 20 ms RMS detector for the soft types and full program
dependence. Makeup is after the compressor, Mix blends the compressed and
the uncompressed signal of the same path (no delay, no comb). The gate
works before the compressor.

## Tolerance and Unit

Every part of a real desk is a little off, and every channel differently;
many channels together add depth. With Tolerance above 0 each instance
gets small fixed offsets from its Unit number: EQ and filter corners within
about +-4 %, EQ gains +-4 %, level +-0.2 dB, drive +-0.6 dB, even-harmonic
balance +-20 %, compressor threshold +-0.7 dB (at 100 %; the default is 50
%). Most of a part's error is shared by the two sides of an instance, a
fifth differs between left and right (a stereo channel pair of the same
desk).

A new instance takes a unit from 1 to 99 (a counter mixed with the clock,
so the channels of a session differ). It lives in the instance's saved data
word, not in a parameter (a plugin must not change its own parameters; the
CLAP validator checks this), so the Unit knob stays on Auto and the preset
shown is not marked modified. A loaded project or state brings its own unit
back, choosing a preset keeps it (presets never load the data word: the unit
belongs to the channel, not to the sound), and the Unit knob overrides it.
The same unit always sounds the same (tested), and Tolerance 0 makes every
unit identical. In LV2 the host keeps no data words, so the instance uses
its own pick for the session (not saved); set a unit by hand to keep it.

## Noise Mode

The hiss is white noise through a one-pole low-pass at the model's
brightness, at the model's level (from -92 dBFS for Regent to -70 dBFS
for Porta) plus Noise; the hum is the mains frequency (50 or 60 Hz) and a
third harmonic at the model's level relative to the hiss. In Follow mode
(the default, as NIRULOFI) the bed opens while the dry input is above
-60 dBFS, holds 1 s after it goes quiet and fades out in 2 s (a smooth S
curve), so the output is exactly silent and the host may let the plugin
sleep (tested); Always keeps the noise playing and tells the host so.

## The display

The model's name, era and character with the mode, order and compressor
type; the frequencies in use (stepped); the EQ curve with the filters as
this channel sets it (stepped, with its tolerances); a harmonics bar (the
level the curves add, slow fall) and a gain reduction bar (compressor
plus gate); a status line with the unit, tolerance, quality, gain mode and
noise state. Every part has hover help. VU meters for input and output and
the kit's gain reduction lamps sit beside it.

## Factory presets (42)

Level-matched on music-like material (drums, bass and a chord) against
the same material through the preset's own filters only (a vocal preset's
low cut takes away bass a voice never had, that is not a level change):
every preset within 1 dB, and every pair audibly different (tested).

| Category | Presets |
| --- | --- |
| Start | Init |
| Drums | Kick Weight, Snare Crack, Overheads Silk, Room Smash, Ritual Drum Channel |
| Drum bus | Drum Bus Glue Albion, Drum Bus Glue Regent, Drum Bus Glue Coast, Drum Bus Glue Valve, Iron Drum Hammer |
| Vocals | Warm Vocal Channel, Growl Vocal Grit, Broadcast Valve Voice, Goth Baritone, Noir Whisper, Choir and Strings Warmth |
| Bass | Bass DI Thickener, Sludge Bass Iron, Goth Bass Pick |
| Guitars | Doom Guitar Bus, Clean Goth Guitar, Pagan Acoustic |
| Synths | Synth Bus Analog, Ambient Pad Softening, Dark Ambient Drone, Retro Dark Lead, Eighties Goth Synth |
| Mix bus | Mix Bus Glue Albion, Mix Bus Glue Regent, Mix Bus Glue Coast, Mix Bus Glue Valve, Mix Bus Iron Curtain, Master Bus Gentle, Program EQ Low Lift |
| Character | Tape Console Demo, Portastudio Grime, Lofi Noir Desk, Eastern Bloc Broadcast, Death Industrial Strip, Funeral Organ Weight, Garage Demo Channel |

Every preset has a one-line description and tags for the browser. None
sets Unit.

## Cost

Thread CPU time, best of 12 runs of 2 s, 48 kHz stereo, music-like
material, release build, on the i7-1165G7 build machine while other builds
ran (a quiet core measures less):

| Setting | 2x | 4x |
| --- | --- | --- |
| Clean (Drive 0, EQ flat, dynamics out) | 0.07 % | 0.07 % |
| Drive only (both colour stages) | 0.36 % | |
| A vocal channel (Drive, filters, three bands, compressor) | 0.54 % | |
| Everything on (Drive, input, filters, EQ, FET, gate, noise) | 0.61 to 0.71 % | 0.82 to 0.87 % |

The test fails above 2 % (it runs beside other tests). The editor's moving
frame takes about 0.4 ms.

## Tests

`cargo test -p nirustrip --release`: null at minimum settings in every
model, mode and order; silence in gives silence out for every preset;
stability at 44.1 to 192 kHz with every control at an extreme, and with
denormal input; latency 0 and the impulse on time; harmonics per model
(ranges, rising with level and drive, even or odd lead), the bass first
in the iron desks; aliasing at two drive settings and both qualities; EQ
measured against its design; the declared EQ shapes (dip before boost,
proportional Q, inductor bells, filter slopes, Program bump and dip, EQ
In); stepped frequencies and gains; compressor ratio and threshold, soft
knees, attack and release, opto program dependence, Mix, Makeup, Bus knee,
Desk types; sidechain high-pass; gate and expander; Noise Mode Follow to
exact silence, Always, hum; tolerance deterministic per unit, small, off
at 0; a new instance's unit; switching without clicks; presets complete,
unique, tagged and level-matched; no brand names and no long dashes; every
parameter on the editor with no overlaps; the oversampler against the
kit's; the cost.

## Limits

- At full Drive with full-scale high tones the 2x mode aliases (see
  above); 4x is there for that.
- The hysteresis is a feel (a small feedback of the saturation error), not
  a magnetic model.
- LV2: no saved unit (see above).

## 1.3.0 of NIRUDAW (nirux-audio 0.41.0): the pushed top of Drive

Drive used to be a gentle colour over its whole range (THD at -18 dBFS,
1 kHz: 30 % -45 dB, 60 % -34 dB, 100 % -22 dB), so the upper half of the
knob was hard to hear. `stage::push_db` adds gain into the curve from 30 %
up (0 dB at 30 %, about 3.3 dB at 60 %, 10 dB at 100 %): now 60 % -31 dB,
80 % -22 dB, 100 % -15 dB. The default (30) sounds exactly as before.
Auto Gain gives back 0.15 dB per pushed dB on top of the sine estimate
(real material loses more to the flattened peaks); factory presets with
more than 30 % Drive had their Output trimmed so they stay level matched
(within 0.1 dB). HEAT in NIRUDAW turns the push off (`Engine::push`).

Old mixes keep their sound: the push is versioned in the saved data word
0 (`CURVE_PUSHED`, bit 16, beside the unit in the low bits). A state
saved before (REAPER projects, NIRUDAW 1.2 projects, LV2 aside) has no
flag and renders bit-identical to 0.40.1 (checked against that build,
and `a_state_saved_before_the_push_keeps_the_old_curve` checks it against
the unpushed path). A new instance gets the flag, so new strips, default
states and factory presets on a new instance use the new curve (the
Output trims are made for that). A factory preset chosen on an older
instance keeps the old curve (presets never load the data word), so its
level may be off by up to 2 dB there. In NIRUDAW, turning Drive on the
desk, a paste, RESET STRIP or a channel preset gives an older strip the
new curve, in the same undo step. LV2 saves no data word, so LV2 hosts
always get the new curve.
The aliasing limits of the extreme cases (Drive 100 at full scale) were
relaxed in the tests: those are past where a desk is run.
