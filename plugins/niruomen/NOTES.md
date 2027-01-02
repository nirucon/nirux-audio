# NIRUOMEN: SLOW DARK COMPOSER

A generative composer for slow music. NIRUOMEN writes a melody, chords, a
bass line and a pedal tone in a key you choose, each on its own MIDI
channel, for the instruments after it (NIRU 4T DARKNESS, NIRUKEYS,
NIRUSOUNDSCAPES, NIRUSYNTH, NIRUDRONE or anything else). Notes last bars,
not sixteenths; there are long rests and long silences; phrases come back
changed. The same seed plays the same music on every pass, so a song can
be built around it. Audio goes through untouched.

It is a CLAP note effect and a VST3 MIDI effect (an effect with a note
input and a note output). There is no LV2 build.

## How it composes

The music turns in cycles (4 to 64 bars). In a cycle:

- **Harmony**: a chord on every chord step (the Chords lane's Rate). The
  first is the tonic; then, with the chance set by Change, it moves,
  preferring fourths and fifths, then thirds, then steps, and the scale
  degrees you weight higher. Chords are stacked in thirds of the scale
  (2 to 5 notes) and voice-led: each voice moves to the nearest note of
  the next chord, kept in its register.
- **Melody**: phrases of about four bars, each a slow walk through the
  scale within Range, with steps more often than leaps (Leap), rests
  (Rest), held notes (Tie), and a pull home at the end of a phrase.
  Degree weights 1 to 7 decide which notes it likes. Where a chord
  starts, a note off the chord leans to the nearest chord tone.
- **Memory**: a new phrase is often an earlier one returning (from the
  same cycle or the one before), changed by Vary: notes moved by a step
  or two, a rest filled, a note dropped, sometimes the whole phrase a
  step higher or lower. The harmony of a cycle can return the same way.
- **Bass**: the chord's root on every bass step; Root and fifth
  alternates; Walking approaches the next chord's root by a step and
  moves through the chord between.
- **Pedal**: the key's tonic (or fifth, both, or octaves) held under it
  all, struck again on every pedal step. It ignores the silences.
- **Silence**: now and then two bars of silence for melody, chords and
  bass together.

Everything is a pure function of the settings, the seed and the song
position: playback from any bar lands in the same music, the block size
changes nothing, and the editor draws the notes still to come. **Lock**
makes every cycle the first one again (a fixed loop of the cycle's
length); off, each cycle is new music from the same seed, with returns.

**Humanize** plays notes up to 30 ms late and moves the velocity, chord
notes spread a little more (also reproducible).

## DUNGEON mode (1.21)

**Mode** switches between OMEN (everything above, exactly as before) and
DUNGEON, for dungeon synth: medieval, modal, slow. OMEN plays the same notes
it always played; the DUNGEON settings do nothing there, and a state saved
before 1.21 opens as OMEN.

In DUNGEON:

- **Harmony** walks modal progressions of four chords from the tonic: i VI
  VII i, i iv i VII, i VII VI VII, i VI iv v, i iv v i, i VII iv i, i VI III
  VII and i i VI VII (degrees of the scale you choose; Aeolian, Dorian,
  Phrygian and Harmonic minor suit it best). The degree weights pick among
  them; Chord Change is the chance the next four chords take another
  progression (otherwise the last one returns, as the genre does). Memory
  and Vary return and change whole progressions.
- **Chord Voicing** (in both modes): Thirds (voice-led, as before), Open
  fifths (root, fifth and octave) or Bare fifths (root and fifth). The
  fifths move in parallel, the medieval sound. Where the scale's fifth is
  diminished it is left out (root and octave), so it stays in the key and
  never sounds the tritone.
- **Fanfare**: brass calls on the chord that sounds where they start, one
  every Rate (2 to 16 bars) unless it rests: Call, Herald, Procession (four
  bars), Horn fifths (two voices) or Any (the seed picks each time). The
  first note is a little harder. Silences leave whole fanfares out.
- **Double**: the melody again, note for note, a fixed interval away:
  fifth below, fourth below, octave below or above, or fifth and octave
  below (organum). Parallel fifths and octaves, softer by its Velocity.
- **Drums** on General MIDI drum keys: Procession (a big drum on one, a
  second on three), March (with a processional snare and rolls), War
  (heavy war drums, tom fills), Timpani (tonic and fifth, rolls that
  swell) and Heartbeat (a slow pair). Fill is the chance the fourth bar of
  four gets its fill or roll. A gong opens most cycles (not with
  Heartbeat). The drums rest in the long silences with the rest.

The keys (channel 10 by default): 35 the big war drum, 36 a second war
drum, 38 the processional snare, 41 and 43 timpani low and high (tonic and
fifth), 49 a crash, 52 the gong. Any General MIDI kit plays them; a
NIRUDDS drum part maps them the same way.

### The NIRUDDS performance layout

The channels DUNGEON plays on by default are the layout of a NIRUDDS
performance (and of a general MIDI module), so one NIRUOMEN in front of
one NIRUDDS plays a whole piece:

| Channel | Lane | A NIRUDDS part for it |
| --- | --- | --- |
| 1 | Melody | lead: flute, recorder, organ lead, choir "ah" |
| 2 | Chords | pad: strings, choir, organ |
| 3 | Bass | low strings, organ pedal, bass synth |
| 4 | Pedal | the drone or bordun |
| 5 | Fanfare | brass, horns |
| 6 | Double | a second lead: strings, harpsichord, bells |
| 10 | Drums | war drums, timpani, gong (GM keys above) |

Channels 7 to 9 and 11 to 16 are free for your own parts (bells, harp,
atmosphere, a second choir). Every lane's channel can be changed.

Eight DUNGEON presets: Torchlit Procession (classic), Frozen Keep
(winter), Crypt Bordun, Banners at Dusk, War Drums Below, Hearth and
Candle (comfy), Before the Storm (an intro for black metal) and Abyss
Throne (the darkest and heaviest).

## Clock, Follow, Hold

- **Clock Host** follows the song: it plays while the transport runs and
  stops when it stops. **Free** runs at its own tempo (20 to 140 BPM)
  whenever Run is on, transport or not (from bar 1 each time Run starts).
- **Follow Root**: the last note you play on the input becomes the key's
  root. **Follow Chord**: hold notes and the chords take exactly them,
  the bass plays the lowest, the melody leans to them.
- **Thru** passes the notes coming in to the output.
- **Hold** freezes it: what sounds keeps sounding, nothing new starts.
- **New Seed** (the button on the screen) picks another seed: other music
  with the same character.

## Never a hanging note

Every note NIRUOMEN starts is tracked. They all end (note offs) when the
transport stops or jumps (a loop or a locate), when Run goes off, when a
setting that changes what plays moves (key, scale, seed, Lock, Cycle,
Follow mode, chord size, bass walk, pedal notes, or a lane's On, Channel,
Rate or Octave), and when the host stops or resets the plugin (bypass,
deactivate). The plugin kit also keeps its own list and ends anything
still sounding. A key struck again by the same lane ends first.

## In REAPER

NIRUOMEN sends MIDI to what comes after it.

**One instrument**: put NIRUOMEN first in the track's FX chain and the
instrument after it. Instruments that ignore the channel play all four
lanes; NIRU 4T DARKNESS with per-channel MIDI plays each lane on its own
track (melody 1, chords 2, bass 3, pedal 4).

**Four instruments on four tracks**:

1. Make a track for NIRUOMEN (the composer) and turn off its master send.
2. Make one track per instrument.
3. In the composer track's routing, add a send to each instrument track
   with Audio set to None and MIDI from the lane's channel (1 for melody,
   2 for chords, 3 for bass, 4 for pedal) to All.
4. Press play: the composer follows the transport.

**Record what it played**: arm the composer track with Record: output
(MIDI) and record; the notes become a MIDI item you can edit.

If a plugin after NIRUOMEN should not get the input notes, turn Thru off.
REAPER's FX pin connector (the "2 in 2 out" button) has the MIDI output
setting for each plugin: Merge with MIDI bus (the default) keeps the
notes coming in as well; Replace MIDI bus passes only NIRUOMEN's notes.

## Parameters

| Parameter | Range | What it does |
| --- | --- | --- |
| Run | toggle | Compose (off: everything ends) |
| Hold | toggle | Freeze what sounds |
| Clock | Host, Free | With the transport, or its own tempo |
| Tempo | 20 to 140 BPM | The free clock's tempo |
| Thru | toggle | Pass the input notes |
| Root, Scale | 12 roots, 18 scales | The key: Aeolian, Dorian, Phrygian, Locrian, Harmonic minor, Phrygian dominant, Hungarian minor, Double harmonic, Octatonic, Dark five, Melodic minor, Neapolitan minor, Persian, Whole-tone, Minor pentatonic, Hirajoshi, Ionian, Lydian |
| Seed | 1 to 256 | Which music |
| Cycle | 4 to 64 bars | How long before the music turns |
| Lock | toggle | Every cycle the same |
| Follow | Off, Root, Chord | The input sets the root or the chord |
| Leap | 0 to 100 % | Leaps against steps |
| Range | 3 to 15 steps | Scale steps the melody spans |
| Memory | 0 to 100 % | How often an earlier phrase returns |
| Vary | 0 to 100 % | How much a returning phrase changes |
| Tie | 0 to 90 % | A melody note held over the next step |
| Humanize | 0 to 100 % | Loose timing and velocity |
| Silence | 0 to 100 % | Long silences across the lanes |
| Lane: On, Channel | toggle, 1 to 16 | Each of Melody, Chords, Bass, Pedal |
| Lane: Rate | 1/8 to 16 bars | How often the lane may play |
| Lane: Length | 10 to 200 % | Note length against the step |
| Lane: Rest | 0 to 95 % | Chance of a rest |
| Lane: Velocity | 1 to 100 % | How hard it plays |
| Lane: Octave | 0 to 6 | The lane's register (4: middle C up) |
| Chord Size | 2 to 5 notes | Notes in a chord |
| Chord Change | 0 to 100 % | Chance the harmony moves on a chord step |
| Bass Walk | Root, Root and fifth, Walking | What the bass plays |
| Pedal Notes | Tonic, Fifth, Tonic and fifth, Octaves | What the pedal holds |
| Degree 1 to 7 | 0 to 100 % | How much the melody (and harmony) like each degree |
| Mode | Omen, Dungeon | Slow and dark, or medieval with fanfares, a double and drums |
| Chord Voicing | Thirds, Open fifths, Bare fifths | How the chords are stacked |
| Fanfare: On, Channel | toggle, 1 to 16 | DUNGEON's brass calls (channel 5) |
| Fanfare: Rate, Figure | 2 to 16 bars; Call, Herald, Procession, Horn fifths, Any | How often, and which call |
| Fanfare: Rest, Velocity, Octave | 0 to 95 %, 1 to 100 %, 0 to 6 | Silent fanfares, strength, register |
| Double: On, Channel | toggle, 1 to 16 | The melody in parallel (channel 6) |
| Double: Interval, Velocity | fifth, fourth or octave below, octave above, fifth and octave below; 1 to 100 % | How far, how hard |
| Drums: On, Channel | toggle, 1 to 16 | DUNGEON's drums (channel 10) |
| Drums: Figure, Velocity, Fill | Procession, March, War, Timpani, Heartbeat; 1 to 100 %; 0 to 100 % | What they play, how hard, how often a fill |

## CPU

Next to nothing: it computes a step when one starts (and the editor's
view a few times a second).

## Presets

24 presets: Start, Ambient, Noir, Industrial, Drone, Live (Follow my
hand, a free-time ritual, a walking bass for a drum machine) and Dungeon
(eight for the DUNGEON mode).
