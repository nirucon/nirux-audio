//! NIRUUTIL's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const TRIM: usize = 0;
pub const INVERT_L: usize = 1;
pub const INVERT_R: usize = 2;
pub const SWAP: usize = 3;
pub const DC: usize = 4;
pub const MODE: usize = 5;
pub const WIDTH_PCT: usize = 6;
pub const BASS_MONO: usize = 7;
pub const BALANCE: usize = 8;
pub const GAIN: usize = 9;
pub const MONO_CHECK: usize = 10;

pub const COUNT: usize = 11;

/// What leaves the channel stage.
pub const M_STEREO: usize = 0;
pub const M_MONO: usize = 1;
pub const M_LEFT: usize = 2;
pub const M_RIGHT: usize = 3;
pub const M_MID: usize = 4;
pub const M_SIDE: usize = 5;
pub const M_ENCODE: usize = 6;
pub const M_DECODE: usize = 7;
pub const MODES: &[&str] = &[
    "Stereo",
    "Mono",
    "Left",
    "Right",
    "Mid",
    "Side",
    "M/S Encode",
    "M/S Decode",
];

/// The modes whose output is a stereo image (Width and Bass Mono act on it).
pub fn stereo_out(mode: usize) -> bool {
    mode == M_STEREO || mode == M_DECODE
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::float("trim", "Input Trim", "Trim", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level into the plugin"),
    ParamInfo::toggle("invert_l", "Invert Left", "Inv L", false)
        .help("Polarity of the left channel"),
    ParamInfo::toggle("invert_r", "Invert Right", "Inv R", false)
        .help("Polarity of the right channel"),
    ParamInfo::toggle("swap", "Swap", "Swap", false).help("Left and right change places"),
    ParamInfo::toggle("dc", "DC Filter", "DC", false).help("Removes DC and sub-sonic drift"),
    ParamInfo::choice("mode", "Channels", "Chan", MODES, M_STEREO)
        .help("Stereo, mono, one side, mid, side, M/S"),
    ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
        .help("0 mono, 100 as is, 200 twice the side"),
    ParamInfo::float(
        "bass_mono",
        "Bass Mono",
        "Bass M",
        20.0,
        500.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_min()
    .help("Mono below this frequency"),
    ParamInfo::float(
        "balance",
        "Balance",
        "Bal",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Turns one side down"),
    ParamInfo::float("gain", "Output Gain", "Gain", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level out of the plugin"),
    ParamInfo::toggle("mono_check", "Mono Check", "Mono", false)
        .help("Listen in mono (meters too)"),
];
