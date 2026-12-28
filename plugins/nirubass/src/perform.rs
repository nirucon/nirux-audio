//! The interface between the performance and the sound.
//!
//! A [`Performer`] turns MIDI (notes, velocity, controllers, pitch bend,
//! keyswitches) into [`StringEvent`]s: which string is plucked where and
//! how, legato, slides, mutes, harmonics and hand noises. The engine
//! (the modelled strings) renders them through [`EventSink`]. Neither
//! side knows the other: the performer is tested against a fake sink, the
//! engine against hand-written events.
//!
//! Conventions:
//! - Strings are numbered from the lowest: 0 is the low B (or F#, or E)
//!   string, up to `Layout::strings - 1`.
//! - A semitone is a fret above the open string (0 = open, up to
//!   [`FRETS`]). On the fretless it is where the finger stops the string;
//!   continuous pitch goes through [`EventSink::bend`].
//! - Velocity is 0..1, as MIDI velocity / 127.
//! - Position is where the string is plucked, as a fraction of the
//!   scale length from the bridge: 0.04 is hard at the bridge, 0.12 over
//!   the bridge pickup, 0.25 over the neck pickup, 0.45 over the neck.
//! - Times (`ms`) are milliseconds.
//! - Every event comes with an offset in samples into the current block,
//!   in order.
//!
//! This file is shared by the engine and the performer. Change it only
//! in agreement with both.

/// Frets on the neck (and the highest semitone above an open string).
pub const FRETS: u8 = 24;
/// The most strings a bass has here.
pub const MAX_STRINGS: usize = 5;

/// The three standard tunings, each a fourth below the last, all strings
/// in fourths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tuning {
    /// E standard: E1 A1 D2 G2 (5 strings: B0 E1 A1 D2 G2).
    E,
    /// B standard: B0 E1 A1 D2 (5 strings: B0 E1 A1 D2 G2).
    B,
    /// F# standard: F#0 B0 E1 A1 (5 strings: F#0 B0 E1 A1 D2).
    FSharp,
}

impl Tuning {
    pub const ALL: [Tuning; 3] = [Tuning::E, Tuning::B, Tuning::FSharp];

    /// The index used by the Tuning parameter (0 E, 1 B, 2 F#).
    pub fn index(self) -> usize {
        match self {
            Tuning::E => 0,
            Tuning::B => 1,
            Tuning::FSharp => 2,
        }
    }

    pub fn from_index(i: usize) -> Tuning {
        match i {
            1 => Tuning::B,
            2 => Tuning::FSharp,
            _ => Tuning::E,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tuning::E => "E",
            Tuning::B => "B",
            Tuning::FSharp => "F#",
        }
    }
}

/// The strings of the bass being played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub tuning: Tuning,
    /// 4 or 5.
    pub strings: usize,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            tuning: Tuning::E,
            strings: 4,
        }
    }
}

impl Layout {
    pub fn new(tuning: Tuning, strings: usize) -> Layout {
        Layout {
            tuning,
            strings: strings.clamp(4, MAX_STRINGS),
        }
    }

    /// The MIDI key of each open string, lowest first (only the first
    /// `strings` are used).
    ///
    /// | Tuning | 4 strings | 5 strings |
    /// |---|---|---|
    /// | E | E1 A1 D2 G2 | B0 E1 A1 D2 G2 |
    /// | B | B0 E1 A1 D2 | B0 E1 A1 D2 G2 |
    /// | F# | F#0 B0 E1 A1 | F#0 B0 E1 A1 D2 |
    pub fn open_keys(&self) -> [u8; MAX_STRINGS] {
        // MIDI: B0 = 23, E1 = 28, F#0 = 18.
        let low = match (self.tuning, self.strings >= 5) {
            (Tuning::E, false) => 28,
            (Tuning::E, true) | (Tuning::B, _) => 23,
            (Tuning::FSharp, _) => 18,
        };
        let mut k = [0u8; MAX_STRINGS];
        for (i, key) in k.iter_mut().enumerate() {
            *key = low + 5 * i as u8;
        }
        k
    }

    /// The open key of one string.
    pub fn open_key(&self, string: usize) -> u8 {
        self.open_keys()[string.min(MAX_STRINGS - 1)]
    }

    /// The lowest and highest MIDI key the bass can play.
    pub fn range(&self) -> (u8, u8) {
        (self.open_key(0), self.open_key(self.strings - 1) + FRETS)
    }
}

/// How a string is plucked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Fingertip: round, soft attack.
    Finger,
    /// Plectrum: click and bite.
    Pick,
}

/// How a legato note is reached on the same string.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LegatoKind {
    /// Hammer-on: a finger lands on the new fret.
    Hammer,
    /// Pull-off: the finger leaves and plucks the string a little.
    Pull,
    /// A slide along the string over `ms` milliseconds (frets click by on
    /// a fretted bass, a glide on the fretless).
    Slide { ms: f32 },
}

/// A hand noise that is not a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    /// A finger sliding along wound strings when the hand moves.
    FretSqueak,
    /// A string let go: the fretting finger leaves it.
    StringRelease,
    /// The hand landing on the strings to stop them.
    HandMute,
}

/// What happens on the strings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StringEvent {
    /// Pluck `string` stopped at `semitone`. `palm_mute` 0..1 rests the
    /// palm near the bridge (short, thuddy at 1).
    Pluck {
        string: u8,
        semitone: u8,
        velocity: f32,
        position: f32,
        style: Style,
        palm_mute: f32,
    },
    /// Move a sounding string to a new fret without plucking it again.
    Legato {
        string: u8,
        to_semitone: u8,
        kind: LegatoKind,
    },
    /// Slide down the neck and off the note over `ms` (the note fades as
    /// the finger lifts).
    SlideOut { string: u8, ms: f32 },
    /// A dead note: plucked with the fretting hand resting on the string
    /// (a percussive thud, no pitch).
    Dead { string: u8, velocity: f32 },
    /// A natural harmonic: the finger touches the string at 1/`node` of
    /// its length (2 = 12th fret, 3 = 7th, 4 = 5th, 5 = 4th fret).
    Harmonic { string: u8, node: u8, velocity: f32 },
    /// Stop a string over `ms` (hand or palm), quieter than a release.
    Mute { string: u8, ms: f32 },
    /// The note ends: the fretting finger lifts and damps the string.
    Release { string: u8 },
    /// A hand noise.
    Noise { kind: NoiseKind },
}

impl StringEvent {
    /// The string an event is about (`None` for noises).
    pub fn string(&self) -> Option<u8> {
        match *self {
            StringEvent::Pluck { string, .. }
            | StringEvent::Legato { string, .. }
            | StringEvent::SlideOut { string, .. }
            | StringEvent::Dead { string, .. }
            | StringEvent::Harmonic { string, .. }
            | StringEvent::Mute { string, .. }
            | StringEvent::Release { string } => Some(string),
            StringEvent::Noise { .. } => None,
        }
    }
}

/// Where a performer sends its events: the engine, or a test's recorder.
/// Called on the audio thread, never allocates.
pub trait EventSink {
    /// An event `offset` samples into the block.
    fn event(&mut self, offset: u32, event: StringEvent);
    /// The pitch of `string` moves by `semitones` from its fret (pitch
    /// bend, vibrato, fretless glides), from `offset` on, smoothed by
    /// the engine. 0 is in tune.
    fn bend(&mut self, offset: u32, string: u8, semitones: f32) {
        let _ = (offset, string, semitones);
    }
    /// Let every string ring out (`hard: false`) or stop at once without
    /// a click (`hard: true`): all notes off and all sound off.
    fn all_off(&mut self, offset: u32, hard: bool) {
        let _ = (offset, hard);
    }
}

/// A note below the lowest string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowNotes {
    /// Play it an octave (or two) up.
    OctaveUp,
    /// Do not play it (NIRUDAW marks it).
    Skip,
}

/// What the plugin's controls tell the performer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayConfig {
    pub layout: Layout,
    /// The sample rate (for times in milliseconds).
    pub sample_rate: f32,
    /// The voice's style (Finger or Pick voices).
    pub style: Style,
    /// The pluck position knob (see the module docs for the scale).
    pub position: f32,
    /// The Mute knob: palm mute 0..1 for every note.
    pub palm_mute: f32,
    /// Humanize 0..1: small variations in position, velocity and timing.
    pub humanize: f32,
    /// Pitch bend range in semitones.
    pub bend_range: f32,
    /// The fretless voice (slides and bends are glides, no fret clicks).
    pub fretless: bool,
    /// Overlapping notes in reach become legato (hammer, pull, slide).
    pub legato: bool,
    /// Velocities (1..127) below this are dead notes; 0 turns it off.
    pub dead_below: u8,
    /// What a note below the lowest string does.
    pub low_notes: LowNotes,
}

impl Default for PlayConfig {
    fn default() -> Self {
        PlayConfig {
            layout: Layout::default(),
            sample_rate: 48000.0,
            style: Style::Finger,
            position: 0.16,
            palm_mute: 0.0,
            humanize: 0.0,
            bend_range: 2.0,
            fretless: false,
            legato: true,
            dead_below: 8,
            low_notes: LowNotes::OctaveUp,
        }
    }
}

/// Turns MIDI into string events. Runs on the audio thread: no
/// allocation, no locks, deterministic (any randomness from a seeded
/// generator reset in `reset`).
pub trait Performer: Send {
    /// Forget everything (transport jump, activation).
    fn reset(&mut self);
    /// The controls changed (called before `midi` when they do).
    fn configure(&mut self, config: &PlayConfig);
    /// One MIDI event (`Note::offset` is into the current block).
    /// Events it sends are at offsets from `note.offset` up to the
    /// block's end.
    fn midi(&mut self, note: &niruaudio::plugin::Note, sink: &mut dyn EventSink);
    /// Called once per block, after the block's `midi` calls and before
    /// the block is rendered: time moves on by `frames` samples (for
    /// decisions that wait, such as a short legato window or humanized
    /// timing). Events it sends are in this block, at offsets below
    /// `frames`. The engine queues every event of a block and renders
    /// them at their offsets, so `midi` and `advance` may send them out
    /// of order.
    fn advance(&mut self, frames: u32, sink: &mut dyn EventSink) {
        let _ = (frames, sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tunings_are_fourths_from_the_table() {
        let names = |t, n| {
            let l = Layout::new(t, n);
            l.open_keys()[..n].to_vec()
        };
        assert_eq!(names(Tuning::E, 4), [28, 33, 38, 43]);
        assert_eq!(names(Tuning::E, 5), [23, 28, 33, 38, 43]);
        assert_eq!(names(Tuning::B, 4), [23, 28, 33, 38]);
        assert_eq!(names(Tuning::B, 5), [23, 28, 33, 38, 43]);
        assert_eq!(names(Tuning::FSharp, 4), [18, 23, 28, 33]);
        assert_eq!(names(Tuning::FSharp, 5), [18, 23, 28, 33, 38]);
        // F#0 is about 23 Hz.
        let f = 440.0 * 2f32.powf((18.0 - 69.0) / 12.0);
        assert!((f - 23.12).abs() < 0.01, "{f}");
        assert_eq!(Layout::new(Tuning::FSharp, 4).range(), (18, 57));
    }

    #[test]
    fn every_event_but_noise_names_its_string() {
        let e = StringEvent::Legato {
            string: 2,
            to_semitone: 5,
            kind: LegatoKind::Slide { ms: 80.0 },
        };
        assert_eq!(e.string(), Some(2));
        let n = StringEvent::Noise {
            kind: NoiseKind::FretSqueak,
        };
        assert_eq!(n.string(), None);
        for t in Tuning::ALL {
            assert_eq!(Tuning::from_index(t.index()), t);
        }
    }
}
