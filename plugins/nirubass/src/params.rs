//! The parameter table. A row's position is its id in CLAP, VST3 and LV2:
//! append only, never reorder or remove a row after a release.
use crate::voices::NAMES;
use niruaudio::param::{ParamInfo, Unit};

pub const TUNINGS: [&str; 3] = ["E", "B", "F#"];
pub const STRING_COUNTS: [&str; 2] = ["4", "5"];
pub const WOUNDS: [&str; 3] = ["Voice", "Roundwound", "Flatwound"];
pub const BENDS: [&str; 6] = ["1 st", "2 st", "3 st", "5 st", "7 st", "12 st"];
pub const BEND_ST: [f32; 6] = [1.0, 2.0, 3.0, 5.0, 7.0, 12.0];

pub const VOICE: usize = 0;
pub const TUNING: usize = 1;
pub const STRINGS: usize = 2;
pub const WOUND: usize = 3;
pub const TONE: usize = 4;
pub const PICKUP: usize = 5;
pub const POSITION: usize = 6;
pub const MUTE: usize = 7;
pub const NOISE: usize = 8;
pub const HUMANIZE: usize = 9;
pub const DYNAMICS: usize = 10;
pub const AGE: usize = 11;
pub const LOW_END: usize = 12;
pub const LOW_CUT: usize = 13;
pub const OUTPUT: usize = 14;
pub const BEND: usize = 15;
pub const A4: usize = 16;
pub const LEGATO: usize = 17;
pub const DEAD_BELOW: usize = 18;
pub const LOW_NOTES: usize = 19;

pub const COUNT: usize = 20;

pub const LEGATOS: [&str; 2] = ["Off", "On"];
pub const LOW_NOTE_RULES: [&str; 2] = ["Octave Up", "Skip"];
pub const DEAD_NAMES: [&str; 12] = [
    "Off", "2", "4", "6", "8", "10", "12", "16", "20", "24", "32", "40",
];
/// The Dead Below choices as MIDI velocities (0: off).
pub const DEAD_VELOCITY: [u8; 12] = [0, 2, 4, 6, 8, 10, 12, 16, 20, 24, 32, 40];

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("voice", "Voice", "Voice", &NAMES, 0)
        .help("The bass: P, Rickenbacker, Jazz, flats, fretless"),
    ParamInfo::choice("tuning", "Tuning", "Tuning", &TUNINGS, 0)
        .help("E, B or F# standard, strung for it"),
    ParamInfo::choice("strings", "Strings", "Strings", &STRING_COUNTS, 0)
        .help("Four strings, or five with a low string"),
    ParamInfo::choice("wound", "Wound", "Wound", &WOUNDS, 0)
        .help("Roundwound or flatwound strings"),
    pct("tone", "Tone", "Tone", 85.0).help("The bass's tone knob"),
    pct("pickup", "Pickup", "Pickup", 50.0).help("Neck to bridge pickup (two-pickup basses)"),
    pct("position", "Pluck", "Pluck", 50.0).help("Where the string is plucked: bridge to neck"),
    pct("mute", "Mute", "Mute", 0.0).help("Palm mute: short and thuddy"),
    pct("noise", "Noise", "Noise", 40.0).help("Fret, slide and release noises"),
    pct("humanize", "Humanize", "Human", 25.0).help("Small changes in touch and timing"),
    pct("dynamics", "Dynamics", "Dynamics", 70.0).help("How much velocity changes the touch"),
    pct("age", "Age", "Age", 25.0).help("Fresh, bright strings to old dead ones"),
    pct("low_end", "Low End", "Low End", 0.0).help("Overtones so the low notes read anywhere"),
    ParamInfo::float("low_cut", "Low Cut", "Low Cut", 15.0, 120.0, 15.0, Unit::Hz)
        .skewed(0.5)
        .off_at_min()
        .help("A high pass under the lowest notes"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db),
    ParamInfo::choice("bend_range", "Bend Range", "Bend", &BENDS, 1).help("Pitch bend range"),
    ParamInfo::float("a4", "A4", "A4", 430.0, 450.0, 440.0, Unit::Hz).help("Concert pitch"),
    ParamInfo::choice("legato", "Legato", "Legato", &LEGATOS, 1)
        .help("Overlapping notes: hammer-on, pull-off, slide"),
    ParamInfo::choice("dead_below", "Dead Below", "Dead", &DEAD_NAMES, 4)
        .help("Velocities under this play dead notes"),
    ParamInfo::choice("low_notes", "Low Notes", "Low Notes", &LOW_NOTE_RULES, 0)
        .help("A note under the lowest string"),
];
