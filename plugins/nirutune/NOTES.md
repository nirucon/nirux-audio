# NIRUTUNE notes

Pitch correction for vocals and instruments: a Live mode that corrects in
real time, and an Edit mode that captures a take, finds its notes and
plays back a corrected render in place. CLAP and VST3 (it keeps files,
so no LV2).

## Sound design

### Pitch detection (`detect.rs`)

- YIN (cumulative mean normalised difference) on a copy low-passed at
  about 4 kHz and decimated to 11 to 12 kHz, so a frame costs little even
  for a 35 Hz bass. The lag found there is refined at the full rate
  (squared difference around the lag, parabolic interpolation), which
  gives under 3 cents median error and under 4 cents (95th percentile) on
  sines, saws and a formant vowel with noise at -30 dB, in every range.
- Octave protection: the first dip under the threshold wins (the YIN
  rule), but a dip at twice the lag that is much deeper (compared after
  interpolation, so whole-sample lags at high pitches do not fool it)
  takes over; continuity keeps the last period when it is nearly as good;
  a jump of more than 4 semitones must be seen twice before it is
  believed (attacks and releases are often read wrong once).
- Voicing: periodic enough (the threshold comes from Detect), loud enough
  (absolute and against the recent peak), most energy below 4 kHz (so S,
  T and SH are left alone), inside the range, with two frames of
  hysteresis. Breath, hiss and silence come out as unpitched.
- Input range sets the lags searched and the latency: Soprano 150 to
  1400 Hz, Alto/Tenor 80 to 1000, Low male 55 to 600, Instrument 70 to
  1600, Bass 35 to 400.

### Correction (`correct.rs`)

Once per 4 ms hop:

- The target is the nearest allowed note (key and scale, or the heard key
  with Auto key). It changes only when the pitch has been clearly closer
  to another note for a moment (Natural 60 ms and 0.3 semitone of
  hysteresis, Tight 35 ms and 0.16, Hard at once and 0.06), so vibrato
  near the middle of two notes does not flip it.
- The pitch is split into a slow part (a 2.2 Hz low-pass, restarted at
  each new note so it never lags a note change) and the vibrato (the
  rest). The slow part is pulled toward the target with a one-pole at the
  retune Speed; the output keeps the vibrato, minus what Vibrato removes.
  This is why a fast Speed still keeps a natural vibrato, and Vibrato 0 %
  flattens it completely.
- Amount scales the pull (60 % keeps much of the singer's own tuning).
- Humanize: after 150 ms on a note the retune time grows (up to five
  times at 100 %), so note starts are pulled at the set speed and long
  notes keep their drift while their average is still corrected.
- Tolerance: a note whose average is within N cents is left exactly as
  sung (soft edge of 6 cents).
- Glide guard: when the slow pitch moves fast (speech, slides, bends) the
  pull is reduced, fully at 100 % in Natural, half as much in Tight.
- Hard style: no smoothing at all, and the shifter locks each grain's
  period to the target period itself (from the measured spacing of the
  pitch marks), so the output sits exactly on the note from the first
  grain and steps between notes: the deliberate robot effect.
- Auto key: time on each pitch class (steady notes count most, a 40 s
  memory) is matched against the chosen scale on every tonic: the scale
  shape (Krumhansl-Kessler profiles for major and minor, tonic and fifth
  stressed for the others) plus the share of time spent on the scale's
  own notes. Until it is sure (a few seconds of singing) correction is
  chromatic, never toward a guessed key. LOCK in the meter writes the
  heard key into Key and turns Auto key off.

### Shifting (`psola.rs`)

Time-domain PSOLA. Analysis marks are placed one period apart and refined
by normalised correlation with the previous mark's half period, so every
grain starts at the same point of the waveform (no phasiness on held
notes). Each output grain is two periods of input around a mark with a
Hann window, laid at the new period; marks are repeated or skipped as
the ratio asks. The grains keep the shape of each glottal pulse, so the
formants stay where they are (measured: F1 and F2 of a vowel move under
8 % for a 4 semitone shift, where resampling moves them 26 %). Reading
faster or slower inside the grains moves the formants on purpose
(Formant).

Two details make it transparent:

- Output samples are divided by the sum of the windows, so whatever the
  marks do, a ratio of 1 gives back the input exactly, delayed by the
  latency (tests check this sample for sample).
- A grain is built sample by sample, so it can start before the input
  after its mark has arrived: the latency is about 1.125 longest periods
  plus 1 ms, not two periods. After a shift the grains sit up to half a
  period off; at the next unpitched grain they go back to exactly the
  latency (inaudible in noise), so the output lines up with the input
  again.

Latency (reported exactly; a change of Input range asks the host for a
restart):

| Input range | 44.1 kHz | 48 kHz |
| --- | --- | --- |
| Soprano | 377 (8.6 ms) | 410 (8.5 ms) |
| Alto/Tenor | 667 (15.1 ms) | 725 (15.1 ms) |
| Low male | 949 (21.5 ms) | 1032 (21.5 ms) |
| Instrument | 755 (17.1 ms) | 822 (17.1 ms) |
| Bass | 1464 (33.2 ms) | 1593 (33.2 ms) |

## Edit mode

- Live or Edit is a saved data word (`data[0]`), not a parameter, so
  loading a preset never throws you out of Edit mode.
- CAPTURE arms; recording starts when the host plays with a song
  position. The audio thread writes the input (mono) and the host's beat
  and tempo into a lock-free ring (atomics only); the worker thread
  collects it. A stop, a jump (a loop or a locate), a full ring or 10
  minutes end the take. Without a song position nothing is recorded and
  the editor says that Edit mode needs a host timeline.
- The take is saved to `~/.local/share/nirux-audio/tune/<track>-<time>-0.ntake`
  (header, anchors, 32-bit float samples) and referenced by the `take`
  text slot, so it reloads with the project (resampled if the project
  runs at another rate). Old take files are not deleted automatically.
- Analysis (worker): the same detector every 5 ms, centred in time,
  cleaned (45 ms median outlier check, median of three, islands under 20
  ms dropped) and a zero-phase 4 Hz slow curve. Notes are voiced runs
  split where the slow pitch settles more than 0.65 semitone from the
  note so far, or where the level dips and comes back (a new syllable on
  the same pitch); pieces under 60 ms join a neighbour, and pitch cuts
  that leave both sides on one note are undone.
- Each note keeps: target (MIDI), correct (how far its average moves
  there), straighten (drift removed), vibrato (vibrato removed). They are
  saved in the `notes` slot as `v1;start_ms:end_ms:target_cents:correct:straighten:vibrato;...`.
- Render (worker): the same PSOLA fed with the analysed periods and the
  shift the notes ask for (smoothed 8 ms across note edges). After an
  edit only the touched span is rendered again, from and to a moment
  without pitch, and spliced into the previous render (tested equal to a
  full render outside the edited note).
- Playback: in Edit mode, while the host plays over the take, the output
  is the render at the host position minus the latency (sample exact,
  tested), with 5 ms linear fades at the edges. Outside the take, or when
  the host stops, the input passes through, delayed by the latency.

### The note editor

- Toolbar: CAPTURE, FOLLOW (the view pages with the playhead), the tools
  MOVE, AMOUNT, DRIFT, VIBRATO, SPLIT, and AUTO (every note toward the
  scale with the knobs' Amount, Humanize and Vibrato) and RESET.
- MOVE: drag a note up or down (snaps to the scale; hold Shift when
  pressing for free pitch), drag a note's edge to move its start or end
  (between touching notes this moves the split point). Double click: snap
  the note to the nearest scale note. Right click: the note as sung.
- AMOUNT, DRIFT, VIBRATO: drag up or down on a note to set its value
  (shown above each note).
- SPLIT: click inside a note to split it there; click the boundary of two
  touching notes to merge them.
- Wheel: zoom in time around the mouse; Shift and wheel (or the wheel
  over the note names): scroll in pitch. Drag on empty space: pan.
- The sung curve is drawn dim, the corrected curve bright over edited
  notes; a moved note leaves an outline where it was sung.

## Presets

Init, Natural Vocal, Gentle Doom Clean, Choir Tightener, Death Growl
Guard (Detect at 12 % so growls are not pitched and stay untouched),
Goth Baritone, Spoken Word Off (Glide guard 100 %, Tolerance 25 cents),
Ritual Chant Natural (0.6: Dorian, a slow 200 ms pull with Humanize 85,
Tolerance 15 and Glide guard 80, so chant ornaments and slides stay),
Doom Wail (0.6: harmonic minor, firm centres, the wide vibrato kept),
Kulning Call (0.6: soprano, pentatonic, Glide guard 90 for the swoops of
herding calls and high folk lines), Noir Croon (0.6: chromatic, only sour
notes nudged, scoops and fall-offs kept),
Tight Pop, Hard Tune, Robot Doom (E phrygian, formants down 3), Instrument
Lead, Bass Guitar, Fretless, Drone Lock.

## Measured

- Live mode (Natural Vocal, mono, 48 kHz): 0.8 % of one core.
- The Vocals presets are listed together in the menu; the tests find
  presets by name, not by position.
- Editor: a moving frame takes about 0.4 ms (1.2 % of a core at 30 fps).
- Detection: under 4 cents (95th percentile) across all ranges with noise.

## Tests

`cargo test -p nirutune --release`: detection accuracy (sine, saw,
vowel, five ranges, noise); breath, hiss and silence unpitched and passed
through exactly; Amount and Speed; Tolerance; Hard snapping at once and
stepping, and quantising a glide; scale snapping; vibrato kept and
flattened; formants kept by the shifter (LPC) and moved by Formant;
smooth level on shifted held notes; reported latency equals the measured
delay in every range; restart on a range change; silence; no NaN or
runaway at 44.1 to 192 kHz with extreme settings; the heard key; Edit
mode end to end (capture, notes found in a melody, playback sample exact
at the host position, a moved note sounds moved, the edit survives save
and load); a host without position; a loop ends a take; tempo anchors;
take files and note text round trips; split and merge; partial renders;
presets; the editor uses every parameter without overlaps; the cost.

## Development

`NIRUTUNE_DEMO=edit` (or `live`) with an empty `take` slot writes a
synthetic sung melody as `demo.ntake` in the library and opens it with
two edited notes, for pictures of the editor:

    XDG_DATA_HOME=/tmp/x NIRUTUNE_DEMO=edit cargo run -p nirutune --release --example snap -- niru-noir out.png

## Limits

- Monophonic: chords and doubled parts are not corrected (they read as
  unpitched or as their strongest voice).
- Shifts beyond about an octave down thin out (PSOLA grains no longer
  overlap); correction never asks for more than half an octave.
- The Formant control applies to Live mode; Edit renders keep formants.
- Edit mode needs a host that reports its song position and tempo.
