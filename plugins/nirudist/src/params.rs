//! NIRUDIST's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const MODE: usize = 0;
pub const DRIVE: usize = 1;
pub const CHARACTER: usize = 2;
pub const TONE: usize = 3;
pub const TIGHT: usize = 4;
pub const GATE: usize = 5;
pub const PRE_MID: usize = 6;
pub const PRE_FREQ: usize = 7;
pub const POST_LOW: usize = 8;
pub const HIGH_CUT: usize = 9;
pub const LOW_KEEP: usize = 10;
pub const LOW_LEVEL: usize = 11;
pub const MIX: usize = 12;
pub const OUTPUT: usize = 13;
pub const AUTO_LEVEL: usize = 14;
/// Auto Level: Static (the calibrated makeup per circuit and Drive; the Off
/// of 0.15 and earlier) or Riding (that plus a slow correction from the
/// measured level; the On of 0.15). Saved projects keep theirs; new
/// instances start on Static.
pub const LEVEL_MODES: &[&str] = &["Static", "Riding"];
pub const QUALITY: usize = 15;

pub const COUNT: usize = 16;

/// The circuits, in switch order (see `circuits.rs`).
pub const MODES: &[&str] = &[
    "Drive",
    "Distort",
    "Chainsaw",
    "Muff",
    "Fuzz",
    "Velcro",
    "Octave",
    "Bass",
    "Warm",
    "Industrial",
    "Crush",
    "Mix Tape",
    "Mix Tube",
    "Mix Console",
];
pub const M_DRIVE: usize = 0;
pub const M_DISTORT: usize = 1;
pub const M_CHAINSAW: usize = 2;
pub const M_MUFF: usize = 3;
pub const M_FUZZ: usize = 4;
pub const M_VELCRO: usize = 5;
pub const M_OCTAVE: usize = 6;
pub const M_BASS: usize = 7;
pub const M_WARM: usize = 8;
pub const M_INDUSTRIAL: usize = 9;
pub const M_CRUSH: usize = 10;
/// The Mix family: gentle saturation for tracks and buses (0.16).
pub const M_MIX_TAPE: usize = 11;
pub const M_MIX_TUBE: usize = 12;
pub const M_MIX_CONSOLE: usize = 13;
/// How many circuits there are.
pub const N_MODES: usize = 14;

/// Oversampling of the non-linear stages.
pub const QUALITIES: &[&str] = &["2x", "4x", "8x"];
pub const Q_FACTOR: [usize; 3] = [2, 4, 8];

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("mode", "Mode", "Mode", MODES, 0).help("The circuit: each has its own sound"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 50.0, Unit::Percent)
        .help("Gain into the clipping stage"),
    ParamInfo::float(
        "character",
        "Character",
        "Char",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("The mode's own control (see display)"),
    ParamInfo::float("tone", "Tone", "Tone", 0.0, 100.0, 50.0, Unit::Percent)
        .help("Darker to brighter after the clip"),
    ParamInfo::float("tight", "Tight", "Tight", 20.0, 800.0, 20.0, Unit::Hz)
        .skewed(0.35)
        .off_at_min()
        .help("Low cut before the drive"),
    ParamInfo::float("gate", "Gate", "Gate", -90.0, -20.0, -90.0, Unit::Db)
        .off_at_min()
        .help("Noise gate before the drive"),
    ParamInfo::float("pre_mid", "Pre Mid", "Pre Mid", -12.0, 12.0, 0.0, Unit::Db)
        .help("Boost or cut a band into the drive"),
    ParamInfo::float(
        "pre_freq",
        "Pre Mid Frequency",
        "Focus",
        200.0,
        5000.0,
        1000.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Centre of the pre mid band"),
    ParamInfo::float("post_low", "Low", "Low", -12.0, 12.0, 0.0, Unit::Db)
        .help("Low shelf at 100 Hz after the clip"),
    ParamInfo::float(
        "high_cut",
        "High Cut",
        "High cut",
        1000.0,
        20000.0,
        20000.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_max()
    .help("Removes fizz above this"),
    ParamInfo::float(
        "low_keep",
        "Low Keep",
        "Low keep",
        30.0,
        400.0,
        30.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .off_at_min()
    .help("Clean lows below this, drive above"),
    ParamInfo::float(
        "low_level",
        "Low Level",
        "Low lvl",
        -24.0,
        6.0,
        0.0,
        Unit::Db,
    )
    .help("Level of the clean low band"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Dry and distorted blend"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::choice("auto_level", "Auto Level", "Auto", LEVEL_MODES, 0)
        .help("Static calibration, or riding the level"),
    ParamInfo::choice("quality", "Quality", "Quality", QUALITIES, 1)
        .help("Oversampling: higher is cleaner"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
const _: () = assert!(MODES.len() == N_MODES);
