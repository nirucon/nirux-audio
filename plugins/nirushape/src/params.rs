//! NIRUSHAPE's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const VOL_ON: usize = 0;
pub const VOL_PATTERN: usize = 1;
pub const VOL_RATE: usize = 2;
pub const VOL_DEPTH: usize = 3;
pub const FLT_ON: usize = 4;
pub const FLT_PATTERN: usize = 5;
pub const FLT_RATE: usize = 6;
pub const FLT_DEPTH: usize = 7;
pub const FLT_TYPE: usize = 8;
pub const FLT_MIN: usize = 9;
pub const FLT_MAX: usize = 10;
pub const FLT_RESO: usize = 11;
pub const PAN_ON: usize = 12;
pub const PAN_PATTERN: usize = 13;
pub const PAN_RATE: usize = 14;
pub const PAN_DEPTH: usize = 15;
pub const GATE_ON: usize = 16;
pub const GATE_PATTERN: usize = 17;
pub const GATE_RATE: usize = 18;
pub const GATE_STEPS: usize = 19;
pub const GATE_DEPTH: usize = 20;
pub const GATE_LENGTH: usize = 21;
pub const GATE_ATTACK: usize = 22;
pub const GATE_RELEASE: usize = 23;
pub const GATE_ACCENT: usize = 24;
pub const STUT_MODE: usize = 25;
pub const STUT_PATTERN: usize = 26;
pub const STUT_GRID: usize = 27;
pub const STUT_REPEAT: usize = 28;
pub const STUT_CHANCE: usize = 29;
pub const STUT_EDGE: usize = 30;
pub const TRIG_SOURCE: usize = 31;
pub const TRIG_MODE: usize = 32;
pub const TRIG_THRESHOLD: usize = 33;
pub const ENV_SOURCE: usize = 34;
pub const ENV_TARGET: usize = 35;
pub const ENV_AMOUNT: usize = 36;
pub const ENV_ATTACK: usize = 37;
pub const ENV_RELEASE: usize = 38;
pub const SMOOTH: usize = 39;
pub const MIX: usize = 40;
pub const OUTPUT: usize = 41;

pub const COUNT: usize = 42;

/// The pattern slots of every lane.
pub const PATTERNS: &[&str] = &["A", "B", "C", "D"];

/// Lane lengths and gate steps, shortest first, and their length in
/// quarter notes (a bar is four quarter notes).
pub const RATES: &[&str] = &[
    "1/64", "1/32", "1/16T", "1/16", "1/8T", "1/16D", "1/8", "1/4T", "1/8D", "1/4", "1/4D", "1/2",
    "1 bar", "2 bars", "4 bars",
];
pub const RATE_BEATS: [f64; 15] = [
    0.0625,
    0.125,
    1.0 / 6.0,
    0.25,
    1.0 / 3.0,
    0.375,
    0.5,
    2.0 / 3.0,
    0.75,
    1.0,
    1.5,
    2.0,
    4.0,
    8.0,
    16.0,
];
pub const RATE_1_16: usize = 3;
pub const RATE_1_8: usize = 6;
pub const RATE_1_4: usize = 9;
pub const RATE_1_2: usize = 11;
pub const RATE_BAR: usize = 12;
pub const RATE_2_BARS: usize = 13;
pub const RATE_4_BARS: usize = 14;

pub const FILTER_TYPES: &[&str] = &["LP", "BP", "HP"];
pub const GATE_STEP_COUNTS: &[&str] = &["8", "16", "32"];
pub const GATE_STEP_N: [usize; 3] = [8, 16, 32];

/// Stutter: when a grid step repeats.
pub const STUT_MODES: &[&str] = &["Off", "Pattern", "Random"];
pub const STUT_OFF: usize = 0;
pub const STUT_PATTERN_MODE: usize = 1;
pub const STUT_RANDOM: usize = 2;
/// Stutter grid (one bar holds 4 to 32 steps).
pub const GRIDS: &[&str] = &["1/4", "1/8", "1/16", "1/32"];
pub const GRID_BEATS: [f64; 4] = [1.0, 0.5, 0.25, 0.125];
/// The slice that repeats.
pub const REPEATS: &[&str] = &["1/4", "1/8", "1/8T", "1/16", "1/16T", "1/32", "1/64"];
pub const REPEAT_BEATS: [f64; 7] = [1.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0, 0.125, 0.0625];

/// What restarts the shapes.
pub const TRIG_SOURCES: &[&str] = &["Song", "Input", "Sidechain"];
pub const TRIG_SONG: usize = 0;
pub const TRIG_INPUT: usize = 1;
pub const TRIG_SIDECHAIN: usize = 2;
pub const TRIG_MODES: &[&str] = &["Loop", "One-shot"];

pub const ENV_SOURCES: &[&str] = &["Input", "Sidechain"];
pub const ENV_TARGETS: &[&str] = &["All", "Vol", "Filter", "Pan", "Cutoff"];
pub const ENV_ALL: usize = 0;
pub const ENV_VOL: usize = 1;
pub const ENV_FILTER: usize = 2;
pub const ENV_PAN: usize = 3;
pub const ENV_CUTOFF: usize = 4;

const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::toggle("vol_on", "Volume On", "Volume", true).help("Volume lane on or off"),
    ParamInfo::choice("vol_pattern", "Volume Pattern", "V Patt", PATTERNS, 0)
        .help("Which drawn volume shape plays"),
    ParamInfo::choice("vol_rate", "Volume Rate", "V Rate", RATES, RATE_1_4)
        .help("Length of the volume shape"),
    pct("vol_depth", "Volume Depth", "V Depth", 50.0).help("How far the volume shape dips"),
    ParamInfo::toggle("flt_on", "Filter On", "Filter", false).help("Filter lane on or off"),
    ParamInfo::choice("flt_pattern", "Filter Pattern", "F Patt", PATTERNS, 0)
        .help("Which drawn cutoff shape plays"),
    ParamInfo::choice("flt_rate", "Filter Rate", "F Rate", RATES, RATE_BAR)
        .help("Length of the cutoff shape"),
    pct("flt_depth", "Filter Depth", "F Depth", 100.0).help("How far the cutoff shape moves"),
    ParamInfo::choice("flt_type", "Filter Type", "F Type", FILTER_TYPES, 0)
        .help("Low-pass, band-pass or high-pass"),
    ParamInfo::float(
        "flt_min",
        "Filter Min",
        "F Min",
        20.0,
        20000.0,
        150.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("Cutoff at the bottom of the shape"),
    ParamInfo::float(
        "flt_max",
        "Filter Max",
        "F Max",
        20.0,
        20000.0,
        9000.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("Cutoff at the top of the shape"),
    pct("flt_reso", "Resonance", "Reso", 25.0).help("Filter resonance"),
    ParamInfo::toggle("pan_on", "Pan On", "Pan", false).help("Pan lane on or off"),
    ParamInfo::choice("pan_pattern", "Pan Pattern", "P Patt", PATTERNS, 0)
        .help("Which drawn pan shape plays"),
    ParamInfo::choice("pan_rate", "Pan Rate", "P Rate", RATES, RATE_BAR)
        .help("Length of the pan shape"),
    pct("pan_depth", "Pan Depth", "P Depth", 100.0).help("How far the pan shape swings"),
    ParamInfo::toggle("gate_on", "Gate On", "Gate", false).help("Trance gate on or off"),
    ParamInfo::choice("gate_pattern", "Gate Pattern", "G Patt", PATTERNS, 0)
        .help("Which step pattern plays"),
    ParamInfo::choice("gate_rate", "Gate Step", "G Step", RATES, RATE_1_16)
        .help("Length of one gate step"),
    ParamInfo::choice("gate_steps", "Gate Steps", "G Steps", GATE_STEP_COUNTS, 1)
        .help("Steps in the gate pattern"),
    pct("gate_depth", "Gate Depth", "G Depth", 100.0).help("How far closed steps turn down"),
    ParamInfo::float(
        "gate_length",
        "Gate Length",
        "G Len",
        5.0,
        100.0,
        70.0,
        Unit::Percent,
    )
    .help("How much of each step is open"),
    ParamInfo::float(
        "gate_attack",
        "Gate Attack",
        "G Att",
        0.1,
        50.0,
        1.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast a step opens"),
    ParamInfo::float(
        "gate_release",
        "Gate Release",
        "G Rel",
        0.5,
        500.0,
        12.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast a step closes"),
    ParamInfo::float(
        "gate_accent",
        "Gate Accent",
        "Accent",
        0.0,
        24.0,
        6.0,
        Unit::Db,
    )
    .help("Plain steps this far below accents"),
    ParamInfo::choice("stut_mode", "Stutter Mode", "Stutter", STUT_MODES, 0)
        .help("Repeat steps by pattern or by chance"),
    ParamInfo::choice("stut_pattern", "Stutter Pattern", "S Patt", PATTERNS, 0)
        .help("Which stutter pattern plays"),
    ParamInfo::choice("stut_grid", "Stutter Grid", "S Grid", GRIDS, 1)
        .help("Length of one stutter step"),
    ParamInfo::choice("stut_repeat", "Stutter Repeat", "Repeat", REPEATS, 5)
        .help("Length of the slice that repeats"),
    pct("stut_chance", "Stutter Chance", "Chance", 100.0).help("Chance that a step repeats"),
    ParamInfo::float(
        "stut_edge",
        "Stutter Edge",
        "Edge",
        0.5,
        20.0,
        3.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Crossfade at every repeat"),
    ParamInfo::choice("trig_source", "Trigger Source", "Trigger", TRIG_SOURCES, 0)
        .help("Song position or a hit restarts shapes"),
    ParamInfo::choice("trig_mode", "Trigger Mode", "T Mode", TRIG_MODES, 0)
        .help("After a hit: loop or play once"),
    ParamInfo::float(
        "trig_threshold",
        "Trigger Threshold",
        "T Thresh",
        -60.0,
        0.0,
        -24.0,
        Unit::Db,
    )
    .help("Hit level that restarts the shapes"),
    ParamInfo::choice("env_source", "Envelope Source", "Env Src", ENV_SOURCES, 0)
        .help("Envelope follows the input or sidechain"),
    ParamInfo::choice("env_target", "Envelope Target", "Env Tgt", ENV_TARGETS, 0)
        .help("Depth of all lanes, one lane, or cutoff"),
    ParamInfo::float(
        "env_amount",
        "Envelope Amount",
        "Env Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Loud input adds or takes depth"),
    ParamInfo::float(
        "env_attack",
        "Envelope Attack",
        "Env Att",
        0.1,
        200.0,
        5.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the envelope rises"),
    ParamInfo::float(
        "env_release",
        "Envelope Release",
        "Env Rel",
        5.0,
        2000.0,
        150.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the envelope falls"),
    ParamInfo::float("smooth", "Smooth", "Smooth", 0.5, 50.0, 4.0, Unit::Ms)
        .skewed(0.5)
        .help("Rounds every edge so nothing clicks"),
    pct("mix", "Mix", "Mix", 100.0).help("Dry and shaped blend"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db).help("Output level"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// The index of a stepped value, clamped to `n` choices.
#[inline]
pub fn idx(v: f32, n: usize) -> usize {
    (v.max(0.0) as usize).min(n - 1)
}
