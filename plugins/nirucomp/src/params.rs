//! NIRUCOMP's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const CHARACTER: usize = 0;
pub const THRESHOLD: usize = 1;
pub const RATIO: usize = 2;
pub const ATTACK: usize = 3;
pub const RELEASE: usize = 4;
pub const AUTO_RELEASE: usize = 5;
pub const KNEE: usize = 6;
pub const MAKEUP: usize = 7;
pub const AUTO_MAKEUP: usize = 8;
/// Auto makeup: Off, Riding (the measured level match, the On of 0.15 and
/// earlier, so saved projects keep it) and Static (from the curve; it never
/// moves with the music). New instances start on Static.
pub const MAKEUP_MODES: &[&str] = &["Off", "Riding", "Static"];
pub const MK_RIDING: usize = 1;
pub const MK_STATIC: usize = 2;
/// The detector level Static makeup is worked out for: a loud track's
/// peaks (dBFS).
pub const STATIC_MK_REF_DB: f32 = -10.0;
pub const MIX: usize = 9;
pub const DRIVE: usize = 10;
pub const ALL_IN: usize = 11;
pub const KEY_HPF: usize = 12;
pub const KEY_SOURCE: usize = 13;
pub const KEY_LISTEN: usize = 14;
pub const LINK: usize = 15;
pub const LOOKAHEAD: usize = 16;
pub const PUNCH: usize = 17;
pub const THICK: usize = 18;
pub const OUTPUT: usize = 19;
// Multiband mode (0.16).
pub const BANDS: usize = 20;
pub const X_LOW: usize = 21;
pub const X_HIGH: usize = 22;
/// Threshold offsets of the low, mid and high band (in that order).
pub const LOW_THR: usize = 23;
pub const MID_THR: usize = 24;
pub const HIGH_THR: usize = 25;

pub const COUNT: usize = 26;

pub const BAND_MODES: &[&str] = &["Single", "Multiband"];

/// The characters.
pub const CLEAN: usize = 0;
pub const FET: usize = 1;
pub const OPTO: usize = 2;
pub const TUBE: usize = 3;
pub const SMASH: usize = 4;
pub const CHARACTERS: &[&str] = &["Clean", "FET", "Opto", "Tube", "Smash"];
/// One line per character for the display's hover help.
pub const CHARACTER_HELP: [&str; 5] = [
    "Clean VCA: precise, for bus glue",
    "FET: fast peak grab with bite",
    "Opto: smooth two-stage release",
    "Vari-mu tube: soft, slow and warm",
    "Smash: crush and pump for rooms",
];
/// Look-ahead choices and their times.
pub const LOOKAHEADS: &[&str] = &["Off", "1 ms", "3 ms", "6 ms"];
pub const LOOKAHEAD_MS: [f32; 4] = [0.0, 1.0, 3.0, 6.0];
pub const SOURCES: &[&str] = &["Internal", "Sidechain"];

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("character", "Character", "Char", CHARACTERS, CLEAN)
        .help("Clean, FET, Opto, Tube or Smash"),
    ParamInfo::float(
        "threshold",
        "Threshold",
        "Thresh",
        -60.0,
        0.0,
        -18.0,
        Unit::Db,
    )
    .help("Level where compression starts"),
    ParamInfo::float("ratio", "Ratio", "Ratio", 1.0, 20.0, 4.0, Unit::None)
        .skewed(0.4)
        .help("Input dB per output dB; 20 limits"),
    ParamInfo::float("attack", "Attack", "Attack", 0.02, 200.0, 10.0, Unit::Ms)
        .skewed(0.3)
        .help("How fast reduction grabs"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        5.0,
        3000.0,
        150.0,
        Unit::Ms,
    )
    .skewed(0.35)
    .help("How fast reduction lets go"),
    ParamInfo::toggle("auto_release", "Auto Release", "Auto Rel", false)
        .help("Quick after peaks, slow when held"),
    ParamInfo::float("knee", "Knee", "Knee", 0.0, 24.0, 6.0, Unit::Db)
        .help("Width of the soft bend at threshold"),
    ParamInfo::float("makeup", "Makeup", "Makeup", -12.0, 24.0, 0.0, Unit::Db)
        .help("Gain after compression (or trim)"),
    ParamInfo::choice(
        "auto_makeup",
        "Auto Makeup",
        "Auto Mk",
        MAKEUP_MODES,
        MK_STATIC,
    )
    .help("Off, riding level match, or static"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Dry and compressed blend (parallel)"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Colour of the character's circuit"),
    ParamInfo::toggle("all_in", "All-in", "All-in", false)
        .help("All buttons in: over-compress, bite"),
    ParamInfo::float(
        "key_hpf",
        "Key High-pass",
        "Key HP",
        20.0,
        500.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_min()
    .help("Detector ignores lows below this"),
    ParamInfo::choice("key_source", "Key Source", "Key", SOURCES, 0)
        .help("Detect this track or the sidechain"),
    ParamInfo::toggle("key_listen", "Key Listen", "Listen", false)
        .help("Hear what the detector hears"),
    ParamInfo::float(
        "link",
        "Stereo Link",
        "Link",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("Both sides share one reduction"),
    ParamInfo::choice("lookahead", "Look-ahead", "Look", LOOKAHEADS, 0)
        .help("Grabs early; adds the same latency"),
    ParamInfo::float("punch", "Punch", "Punch", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Lets the start of each hit through"),
    ParamInfo::float("thick", "Thick", "Thick", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Keeps lows under 120 Hz uncompressed"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::choice("bands", "Bands", "Bands", BAND_MODES, 0)
        .help("One band, or low, mid and high apart"),
    ParamInfo::float(
        "x_low",
        "Crossover Low",
        "X low",
        40.0,
        1000.0,
        150.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Where the low band ends"),
    ParamInfo::float(
        "x_high",
        "Crossover High",
        "X high",
        1000.0,
        12000.0,
        3000.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Where the high band starts"),
    ParamInfo::float(
        "low_thr",
        "Low Threshold",
        "Low thr",
        -24.0,
        24.0,
        0.0,
        Unit::Db,
    )
    .help("Moves the low band's threshold"),
    ParamInfo::float(
        "mid_thr",
        "Mid Threshold",
        "Mid thr",
        -24.0,
        24.0,
        0.0,
        Unit::Db,
    )
    .help("Moves the mid band's threshold"),
    ParamInfo::float(
        "high_thr",
        "High Threshold",
        "High thr",
        -24.0,
        24.0,
        0.0,
        Unit::Db,
    )
    .help("Moves the high band's threshold"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
