//! NIRUDELAY's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const MODE: usize = 0;
pub const TIME: usize = 1;
pub const SYNC: usize = 2;
pub const FEEDBACK: usize = 3;
pub const HEADS: usize = 4;
pub const STEREO: usize = 5;
pub const WOW: usize = 6;
pub const AGE: usize = 7;
pub const DRIVE: usize = 8;
pub const LOW_CUT: usize = 9;
pub const HIGH_CUT: usize = 10;
pub const DIFFUSION: usize = 11;
pub const DUCKING: usize = 12;
pub const FREEZE: usize = 13;
pub const MIX: usize = 14;
pub const OUTPUT: usize = 15;

pub const MODE_TAPE: usize = 0;
pub const MODE_MULTI: usize = 1;
pub const MODE_BBD: usize = 2;
pub const MODE_DIGITAL: usize = 3;
pub const MODE_REVERSE: usize = 4;

pub const ST_MONO: usize = 0;
pub const ST_STEREO: usize = 1;
pub const ST_PINGPONG: usize = 2;
pub const ST_WIDE: usize = 3;

pub const MODES: &[&str] = &["Tape", "Multi", "BBD", "Digital", "Reverse"];
pub const SYNCS: &[&str] = &[
    "Off", "1/1", "1/2", "1/2 D", "1/2 T", "1/4", "1/4 D", "1/4 T", "1/8", "1/8 D", "1/8 T",
    "1/16", "1/16 D", "1/16 T",
];
/// Note lengths of `SYNCS` in quarter notes (index 0, Off, is unused).
pub const SYNC_BEATS: [f64; 14] = [
    0.0,
    4.0,
    2.0,
    3.0,
    4.0 / 3.0,
    1.0,
    1.5,
    2.0 / 3.0,
    0.5,
    0.75,
    1.0 / 3.0,
    0.25,
    0.375,
    1.0 / 6.0,
];
pub const HEAD_SETS: &[&str] = &["1", "2", "3", "1+2", "1+3", "2+3", "1+2+3"];
/// Which of the three playback heads each `HEAD_SETS` entry uses.
pub const HEAD_MASK: [[bool; 3]; 7] = [
    [true, false, false],
    [false, true, false],
    [false, false, true],
    [true, true, false],
    [true, false, true],
    [false, true, true],
    [true, true, true],
];
/// Head positions along the tape path as a share of Time (head 3 = Time).
/// The heads are evenly spaced, like a real three head machine.
pub const HEAD_POS: [f32; 3] = [1.0 / 3.0, 2.0 / 3.0, 1.0];
pub const STEREOS: &[&str] = &["Mono", "Stereo", "Ping-pong", "Wide"];

pub const MIN_MS: f32 = 1.0;
pub const MAX_MS: f32 = 2000.0;

pub static PARAMS: [ParamInfo; 16] = [
    ParamInfo::choice("mode", "Mode", "Mode", MODES, MODE_TAPE),
    ParamInfo::float("time", "Time", "Time", MIN_MS, MAX_MS, 350.0, Unit::Ms).skewed(0.4),
    ParamInfo::choice("sync", "Sync", "Sync", SYNCS, 0),
    ParamInfo::float(
        "feedback",
        "Feedback",
        "Feedback",
        0.0,
        120.0,
        40.0,
        Unit::Percent,
    ),
    ParamInfo::choice("heads", "Heads", "Heads", HEAD_SETS, 6),
    ParamInfo::choice("stereo", "Stereo", "Stereo", STEREOS, ST_STEREO),
    ParamInfo::float(
        "wow",
        "Wow & Flutter",
        "Wow",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    ),
    ParamInfo::float("age", "Age", "Age", 0.0, 100.0, 20.0, Unit::Percent),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent),
    ParamInfo::float(
        "low_cut",
        "Low Cut",
        "Low cut",
        20.0,
        1000.0,
        80.0,
        Unit::Hz,
    )
    .skewed(0.4),
    ParamInfo::float(
        "high_cut",
        "High Cut",
        "High cut",
        800.0,
        18000.0,
        5500.0,
        Unit::Hz,
    )
    .skewed(0.4),
    ParamInfo::float(
        "diffusion",
        "Diffusion",
        "Diffuse",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    ),
    ParamInfo::float("ducking", "Ducking", "Duck", 0.0, 100.0, 0.0, Unit::Percent),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 35.0, Unit::Percent),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db),
];

/// The delay time in milliseconds for the current settings and tempo.
pub fn time_ms(values: &[f32], bpm: f64) -> f32 {
    let sync = (values[SYNC] as usize).min(SYNC_BEATS.len() - 1);
    let ms = if sync == 0 {
        values[TIME]
    } else {
        (SYNC_BEATS[sync] * 60000.0 / bpm.max(1.0)) as f32
    };
    ms.clamp(MIN_MS, MAX_MS)
}
