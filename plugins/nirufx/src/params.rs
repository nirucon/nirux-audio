//! NIRUFX's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const MODE: usize = 0;
pub const RATE: usize = 1;
pub const SYNC: usize = 2;
pub const DEPTH: usize = 3;
pub const FEEDBACK: usize = 4;
pub const ORDER: usize = 5;
pub const SHAPE: usize = 6;
pub const SPREAD: usize = 7;
pub const CENTER: usize = 8;
pub const TONE: usize = 9;
pub const CHARACTER: usize = 10;
pub const DRIVE: usize = 11;
pub const LOW_KEEP: usize = 12;
pub const MIX: usize = 13;
pub const OUTPUT: usize = 14;

pub const MODES: &[&str] = &[
    "Chorus", "Ensemble", "Flanger", "Phaser", "Vibrato", "Tremolo", "Rotary", "Ring", "Drift",
];

pub const CHORUS: usize = 0;
pub const ENSEMBLE: usize = 1;
pub const FLANGER: usize = 2;
pub const PHASER: usize = 3;
pub const VIBRATO: usize = 4;
pub const TREMOLO: usize = 5;
pub const ROTARY: usize = 6;
pub const RING: usize = 7;
pub const DRIFT: usize = 8;

/// Note values for Sync, and their length in quarter notes.
pub const SYNCS: &[&str] = &[
    "Off", "8 bars", "4 bars", "2 bars", "1 bar", "1/2", "1/2 T", "1/4 D", "1/4", "1/4 T", "1/8 D",
    "1/8", "1/8 T", "1/16", "1/16 T", "1/32",
];
pub const SYNC_BEATS: [f64; 16] = [
    0.0,
    32.0,
    16.0,
    8.0,
    4.0,
    2.0,
    4.0 / 3.0,
    1.5,
    1.0,
    2.0 / 3.0,
    0.75,
    0.5,
    1.0 / 3.0,
    0.25,
    1.0 / 6.0,
    0.125,
];

/// What Order means depends on the mode (see `order_name`).
pub const ORDERS: &[&str] = &["I", "II", "III"];
pub const SHAPES: &[&str] = &["Sine", "Triangle", "Square", "Saw", "Random", "Throb"];
pub const CHARACTERS: &[&str] = &["Modern", "Vintage"];

pub static PARAMS: [ParamInfo; 15] = [
    ParamInfo::choice("mode", "Mode", "Mode", MODES, 0),
    ParamInfo::float("rate", "Rate", "Rate", 0.01, 20.0, 0.5, Unit::Hz).skewed(0.3),
    ParamInfo::choice("sync", "Sync", "Sync", SYNCS, 0),
    ParamInfo::float("depth", "Depth", "Depth", 0.0, 100.0, 50.0, Unit::Percent),
    ParamInfo::float(
        "feedback",
        "Feedback",
        "Feedback",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    ),
    ParamInfo::choice("order", "Voices / Stages", "Order", ORDERS, 1),
    ParamInfo::choice("shape", "Shape", "Shape", SHAPES, 0),
    ParamInfo::float(
        "spread",
        "Spread",
        "Spread",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    ),
    ParamInfo::float(
        "center",
        "Center",
        "Center",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    ),
    ParamInfo::float("tone", "Tone", "Tone", -100.0, 100.0, 0.0, Unit::Signed),
    ParamInfo::choice("character", "Character", "Char", CHARACTERS, 0),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent),
    ParamInfo::float(
        "low_keep",
        "Low Keep",
        "LowKeep",
        20.0,
        500.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.5),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 50.0, Unit::Percent),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db),
];

/// What Order I, II and III do in each mode (for the display).
pub fn order_name(mode: usize, order: usize) -> &'static str {
    let o = order.min(2);
    match mode {
        CHORUS => ["1 VOICE", "2 VOICES", "3 VOICES"][o],
        ENSEMBLE => ["3 PHASE", "3 PHASE + SHIMMER", "6 PHASE"][o],
        FLANGER => ["CLASSIC", "THROUGH ZERO", "TWIN"][o],
        PHASER => ["4 STAGES", "8 STAGES", "12 STAGES"][o],
        VIBRATO => ["NARROW", "MEDIUM", "WIDE"][o],
        TREMOLO => ["AMPLITUDE", "HARMONIC", "PAN"][o],
        ROTARY => ["SLOW", "FAST", "BRAKE"][o],
        RING => ["SINE CARRIER", "SQUARE CARRIER", "BELL CARRIER"][o],
        _ => ["WOW", "WOW + FLUTTER", "WARPED STEREO"][o],
    }
}
