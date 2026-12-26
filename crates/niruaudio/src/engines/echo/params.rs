//! NIRUDELAY's parameters. The order is the id in every format: append only.
use crate::param::{ParamInfo, Unit};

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
/// The longest synced time (a whole note at 60 BPM): the buffer holds
/// 4.4 s, enough for it with Wide. Reverse reads twice as far back, so
/// it keeps MAX_MS.
pub const SYNC_MAX_MS: f32 = 4000.0;

pub static PARAMS: [ParamInfo; 16] = [
    ParamInfo::choice("mode", "Mode", "Mode", MODES, MODE_TAPE)
        .help("Tape, multi, BBD, digital or reverse"),
    ParamInfo::float("time", "Time", "Time", MIN_MS, MAX_MS, 350.0, Unit::Ms)
        .skewed(0.4)
        .help("Delay time when Sync is off"),
    ParamInfo::choice("sync", "Sync", "Sync", SYNCS, 0).help("Time in note values at host tempo"),
    ParamInfo::float(
        "feedback",
        "Feedback",
        "Feedback",
        0.0,
        120.0,
        40.0,
        Unit::Percent,
    )
    .help("Repeats; over 100 % they grow"),
    ParamInfo::choice("heads", "Heads", "Heads", HEAD_SETS, 6)
        .help("Multi mode: which tape heads play"),
    ParamInfo::choice("stereo", "Stereo", "Stereo", STEREOS, ST_STEREO)
        .help("Mono, stereo, ping-pong or wide"),
    ParamInfo::float(
        "wow",
        "Wow & Flutter",
        "Wow",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Pitch wobble of the tape"),
    ParamInfo::float("age", "Age", "Age", 0.0, 100.0, 20.0, Unit::Percent)
        .help("Worn sound: darker, noisier repeats"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent)
        .help("Saturation of the repeats"),
    ParamInfo::float(
        "low_cut",
        "Low Cut",
        "Low cut",
        20.0,
        1000.0,
        80.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Thins out the repeats below this"),
    ParamInfo::float(
        "high_cut",
        "High Cut",
        "High cut",
        800.0,
        18000.0,
        5500.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Darkens the repeats above this"),
    ParamInfo::float(
        "diffusion",
        "Diffusion",
        "Diffuse",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Smears each repeat toward a wash"),
    ParamInfo::float("ducking", "Ducking", "Duck", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Echoes duck while you play"),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false).help("Loops the echoes, input muted"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 35.0, Unit::Percent)
        .help("Blend of dry and echoes"),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level after the delay"),
];

/// The delay time in milliseconds for the current settings and tempo.
pub fn time_ms(values: &[f32], bpm: f64) -> f32 {
    time_ms_within(values, bpm, MAX_MS, SYNC_MAX_MS)
}

/// `time_ms` for an echo made with other limits (`Echo::with_max`):
/// `max` for a free time and a reversed one, `sync_max` for a synced one.
pub fn time_ms_within(values: &[f32], bpm: f64, max_ms: f32, sync_max: f32) -> f32 {
    let sync = (values[SYNC] as usize).min(SYNC_BEATS.len() - 1);
    if sync == 0 {
        return values[TIME].clamp(MIN_MS, max_ms);
    }
    let ms = (SYNC_BEATS[sync] * 60000.0 / bpm.max(1.0)) as f32;
    let max = if values[MODE] as usize == MODE_REVERSE {
        max_ms
    } else {
        sync_max
    };
    ms.clamp(MIN_MS, max)
}

#[cfg(test)]
mod help {
    #[test]
    fn every_param_has_help() {
        for p in super::PARAMS.iter() {
            let n = p.help.chars().count();
            assert!(n > 0 && n < 40, "{}: help is {n} characters", p.key);
            assert!(
                !p.help.contains(['\u{2013}', '\u{2014}']),
                "{}: no long dashes",
                p.key
            );
        }
    }
}
