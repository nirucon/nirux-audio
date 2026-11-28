//! The parameter table. The position of a row is its id in CLAP and VST3:
//! append only.
use niruaudio::param::{ParamInfo, Unit};

pub const STYLE: usize = 0;
pub const KEY: usize = 1;
pub const SCALE: usize = 2;
pub const AUTO_KEY: usize = 3;
pub const RANGE: usize = 4;
pub const AMOUNT: usize = 5;
pub const SPEED: usize = 6;
pub const HUMANIZE: usize = 7;
pub const VIBRATO: usize = 8;
pub const TOLERANCE: usize = 9;
pub const FORMANT: usize = 10;
pub const DETECT: usize = 11;
pub const GLIDE: usize = 12;
pub const MIX: usize = 13;
pub const OUTPUT: usize = 14;
pub const COUNT: usize = 15;

pub const STYLES: &[&str] = &["Natural", "Tight", "Hard"];
pub const NATURAL: usize = 0;
pub const TIGHT: usize = 1;
pub const HARD: usize = 2;

pub const KEYS: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub const RANGES: &[&str] = &["Soprano", "Alto/Tenor", "Low male", "Instrument", "Bass"];

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("style", "Style", "Style", STYLES, NATURAL),
    ParamInfo::choice("key", "Key", "Key", KEYS, 0),
    ParamInfo::choice("scale", "Scale", "Scale", crate::scales::NAMES, 0),
    ParamInfo::toggle("auto_key", "Auto key", "Auto key", false),
    ParamInfo::choice("range", "Input range", "Range", RANGES, 1),
    ParamInfo::float(
        "amount",
        "Amount",
        "Amount",
        0.0,
        100.0,
        80.0,
        Unit::Percent,
    ),
    ParamInfo::float("speed", "Speed", "Speed", 0.0, 400.0, 60.0, Unit::Ms).skewed(0.5),
    ParamInfo::float(
        "humanize",
        "Humanize",
        "Humanize",
        0.0,
        100.0,
        40.0,
        Unit::Percent,
    ),
    ParamInfo::float(
        "vibrato",
        "Vibrato kept",
        "Vibrato",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    ),
    ParamInfo::float(
        "tolerance",
        "Tolerance (cents)",
        "Toleranc",
        0.0,
        50.0,
        0.0,
        Unit::Signed,
    ),
    ParamInfo::float(
        "formant",
        "Formant (semitones)",
        "Formant",
        -6.0,
        6.0,
        0.0,
        Unit::Signed,
    ),
    ParamInfo::float(
        "detect",
        "Detect sensitivity",
        "Detect",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    ),
    ParamInfo::float(
        "glide",
        "Glide guard",
        "Glide",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    ),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent),
    ParamInfo::float("output", "Output", "Output", -12.0, 12.0, 0.0, Unit::Db),
];

/// Data words saved with the project (`Shared::data`).
pub const D_MODE: usize = 0;
pub const DATA_LEN: usize = 1;
/// The view: Live (real time) or Edit (captured notes).
pub const LIVE: u32 = 0;
pub const EDIT: u32 = 1;

/// Pitch range of each Input range: lowest and highest fundamental (Hz).
pub fn range_hz(range: usize) -> (f32, f32) {
    match range {
        0 => (150.0, 1400.0),
        2 => (55.0, 600.0),
        3 => (70.0, 1600.0),
        4 => (35.0, 400.0),
        _ => (80.0, 1000.0),
    }
}

/// The latency (samples) for a range: a little over one longest period
/// (the pitch-synchronous grains reach one period back and one forward)
/// plus a millisecond for the pitch marks.
pub fn latency_for(range: usize, sr: f32) -> usize {
    let (lo, _) = range_hz(range);
    (1.125 * sr / lo + 0.001 * sr).ceil() as usize + 2
}
