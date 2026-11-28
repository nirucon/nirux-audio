//! NIRUVERB's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const SPACE: usize = 0;
pub const DECAY: usize = 1;
pub const SIZE: usize = 2;
pub const PREDELAY: usize = 3;
pub const LOW_DECAY: usize = 4;
pub const HIGH_DECAY: usize = 5;
pub const EARLY: usize = 6;
pub const MODULATION: usize = 7;
pub const PITCH: usize = 8;
pub const PITCH_AMOUNT: usize = 9;
pub const FREEZE: usize = 10;
pub const DUCKING: usize = 11;
pub const DRIVE: usize = 12;
pub const WIDTH: usize = 13;
pub const LOW_CUT: usize = 14;
pub const HIGH_CUT: usize = 15;
pub const MIX: usize = 16;
pub const OUTPUT: usize = 17;
pub const SWELL: usize = 18;

pub const SPACES: &[&str] = &[
    "Room",
    "Chamber",
    "Plate",
    "Hall",
    "Cathedral",
    "Cave",
    "Abyss",
];
pub const PITCHES: &[&str] = &["Off", "-1 Oct", "+1 Oct", "+5th"];

pub static PARAMS: [ParamInfo; 19] = [
    ParamInfo::choice("space", "Space", "Space", SPACES, 3)
        .help("Kind of space, from room to abyss"),
    // The RT60 of the mid band.
    ParamInfo::float("decay", "Decay", "Decay", 200.0, 60000.0, 2500.0, Unit::Ms)
        .skewed(0.3)
        .help("How long the tail rings (mid band)"),
    ParamInfo::float("size", "Size", "Size", 0.0, 100.0, 50.0, Unit::Percent)
        .help("Small and close to huge and far"),
    ParamInfo::float(
        "predelay",
        "Pre-delay",
        "PreDly",
        0.0,
        500.0,
        20.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Gap before the reverb starts"),
    ParamInfo::float(
        "low_decay",
        "Low Decay",
        "LowDec",
        25.0,
        300.0,
        120.0,
        Unit::Percent,
    )
    .skewed(0.53)
    .help("Bass tail length, relative to Decay"),
    ParamInfo::float(
        "high_decay",
        "High Decay",
        "HighDec",
        10.0,
        150.0,
        60.0,
        Unit::Percent,
    )
    .help("Treble tail length, lower is darker"),
    ParamInfo::float("early", "Early", "Early", 0.0, 100.0, 50.0, Unit::Percent)
        .help("Level of the first reflections"),
    ParamInfo::float(
        "modulation",
        "Modulation",
        "Mod",
        0.0,
        100.0,
        40.0,
        Unit::Percent,
    )
    .help("Slow movement, less metallic tail"),
    ParamInfo::choice("pitch", "Pitch", "Pitch", PITCHES, 0)
        .help("Pitch shift in the tail (shimmer)"),
    ParamInfo::float(
        "pitch_amount",
        "Pitch Amount",
        "PitchAmt",
        0.0,
        100.0,
        30.0,
        Unit::Percent,
    )
    .help("How much shifted tail is heard"),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false)
        .help("Holds the tail forever, input muted"),
    ParamInfo::float("ducking", "Ducking", "Duck", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Tucks the reverb under the dry"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Saturation inside the tail"),
    ParamInfo::float("width", "Width", "Width", 0.0, 150.0, 100.0, Unit::Percent)
        .help("Stereo width of the reverb"),
    ParamInfo::float("low_cut", "Low Cut", "LowCut", 20.0, 1000.0, 60.0, Unit::Hz)
        .skewed(0.4)
        .help("Removes reverb mud below this"),
    ParamInfo::float(
        "high_cut",
        "High Cut",
        "HighCut",
        1000.0,
        20000.0,
        12000.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("Darkens the reverb above this"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 30.0, Unit::Percent)
        .help("Blend of dry and reverb"),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level after the reverb"),
    // Appended in 0.6: the time the reverb takes to build up (0 = Off).
    ParamInfo::float("swell", "Swell", "Swell", 0.0, 1500.0, 0.0, Unit::Ms)
        .skewed(0.5)
        .off_at_min()
        .help("Reverb rises slowly, like reversed"),
];

/// The default values, in table order.
pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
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
