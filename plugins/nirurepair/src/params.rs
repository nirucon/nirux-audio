//! NIRUREPAIR's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const DENOISE: usize = 0;
pub const LEARN: usize = 1;
pub const THRESHOLD: usize = 2;
pub const SMOOTHING: usize = 3;
pub const HUM: usize = 4;
pub const HARMONICS: usize = 5;
pub const DECLICK: usize = 6;
pub const DECRACKLE: usize = 7;
pub const DEPLOSIVE: usize = 8;
pub const DECLIP: usize = 9;
pub const CLIP_LEVEL: usize = 10;
pub const DELTA: usize = 11;
pub const OUTPUT: usize = 12;

pub const COUNT: usize = 13;

pub const HUM_OFF: usize = 0;
pub const HUM_AUTO: usize = 1;
pub const HUM_50: usize = 2;
pub const HUM_60: usize = 3;
pub const HUM_MODES: &[&str] = &["Off", "Auto", "50 Hz", "60 Hz"];

/// The most hum harmonics removed (the fundamental counts as one).
pub const MAX_HARMONICS: usize = 12;
/// How many harmonics (the fundamental counts as one).
pub const HARMONIC_COUNTS: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12",
];

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::float("denoise", "Denoise", "Denoise", 0.0, 40.0, 0.0, Unit::Db)
        .off_at_min()
        .help("Noise turned down by up to this"),
    ParamInfo::toggle("learn", "Learn Noise", "Learn", false)
        .help("On over a part with only noise"),
    ParamInfo::float(
        "threshold",
        "Threshold",
        "Thresh",
        -12.0,
        12.0,
        3.0,
        Unit::Db,
    )
    .help("How far above the noise is kept"),
    ParamInfo::float(
        "smoothing",
        "Smoothing",
        "Smooth",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Less musical noise, softer edges"),
    ParamInfo::choice("hum", "Hum", "Hum", HUM_MODES, HUM_OFF)
        .help("Mains hum: found, 50 Hz or 60 Hz"),
    ParamInfo::choice("harmonics", "Harmonics", "Harm", HARMONIC_COUNTS, 5)
        .help("Hum harmonics removed"),
    ParamInfo::float(
        "declick",
        "De-click",
        "Click",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Clicks and pops up to 2 ms"),
    ParamInfo::float(
        "decrackle",
        "De-crackle",
        "Crackle",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Small, dense crackle"),
    ParamInfo::float(
        "deplosive",
        "De-plosive",
        "Plosive",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Turns down P and B pops"),
    ParamInfo::toggle("declip", "De-clip", "Declip", false).help("Redraws clipped peaks"),
    ParamInfo::float(
        "clip_level",
        "Clip Level",
        "Clip",
        -24.0,
        0.0,
        -0.3,
        Unit::Db,
    )
    .help("Where the clipping starts"),
    ParamInfo::toggle("delta", "Listen to Removed", "Delta", false)
        .help("Hear only what is taken away"),
    ParamInfo::float("output", "Output", "Out", -12.0, 12.0, 0.0, Unit::Db).help("Output level"),
];
