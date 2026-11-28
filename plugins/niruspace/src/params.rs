//! NIRUSPACE's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const SPACE: usize = 0;
pub const PREDELAY: usize = 1;
pub const TRIM: usize = 2;
pub const LENGTH: usize = 3;
pub const DECAY: usize = 4;
pub const REVERSE: usize = 5;
pub const LOW_CUT: usize = 6;
pub const HIGH_CUT: usize = 7;
pub const WIDTH: usize = 8;
pub const SWAP: usize = 9;
pub const DUCKING: usize = 10;
pub const MIX: usize = 11;
pub const OUTPUT: usize = 12;
pub const SPREAD: usize = 13;

/// "File" plays the loaded impulse response; the others are built in.
pub const SPACES: &[&str] = &[
    "File",
    "Stone Hall",
    "Iron Tank",
    "Tunnel",
    "Chamber",
    "Cathedral",
    "Bunker",
];

/// Low cut is off at its lowest setting, high cut at its highest.
pub const LOW_CUT_OFF: f32 = 20.0;
pub const HIGH_CUT_OFF: f32 = 20000.0;
pub const MAX_PREDELAY_MS: f32 = 500.0;

pub static PARAMS: [ParamInfo; 14] = [
    ParamInfo::choice("space", "Space", "Space", SPACES, 1)
        .help("The loaded file or a built-in space"),
    ParamInfo::float(
        "predelay",
        "Pre-delay",
        "Pre-dly",
        0.0,
        MAX_PREDELAY_MS,
        0.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Gap before the space answers"),
    ParamInfo::float("trim", "IR Start", "Start", 0.0, 500.0, 0.0, Unit::Ms)
        .skewed(0.5)
        .help("Cut the start of the IR (skip direct)"),
    ParamInfo::float(
        "length",
        "Length",
        "Length",
        5.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("How much of the IR plays, tail faded"),
    ParamInfo::float("decay", "Decay", "Decay", 25.0, 400.0, 100.0, Unit::Percent)
        .skewed(0.5)
        .help("Shorten or stretch the decay"),
    ParamInfo::toggle("reverse", "Reverse", "Reverse", false)
        .help("Play the IR backwards: a swell"),
    ParamInfo::float(
        "low_cut",
        "Low Cut",
        "Lo Cut",
        LOW_CUT_OFF,
        1000.0,
        LOW_CUT_OFF,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_min()
    .help("Thin the bass of the reverb"),
    ParamInfo::float(
        "high_cut",
        "High Cut",
        "Hi Cut",
        1000.0,
        HIGH_CUT_OFF,
        HIGH_CUT_OFF,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_max()
    .help("Damp the highs of the reverb"),
    ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
        .help("Reverb stereo width, 0 is mono"),
    ParamInfo::toggle("swap", "Swap", "Swap", false).help("Swap the reverb's left and right"),
    ParamInfo::float("ducking", "Ducking", "Duck", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Lower the reverb while you play"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 30.0, Unit::Percent)
        .help("Dry and reverb balance"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db)
        .help("Level after the mix"),
    ParamInfo::float(
        "spread",
        "Mono Spread",
        "Spread",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Make a mono IR a stereo space"),
];
