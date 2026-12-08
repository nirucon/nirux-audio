//! NIRUEQ's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const LOWCUT_SLOPE: usize = 0;
pub const LOWCUT_FREQ: usize = 1;
pub const LOW_FREQ: usize = 2;
pub const LOW_BOOST: usize = 3;
pub const LOW_ATTEN: usize = 4;
pub const LM_FREQ: usize = 5;
pub const LM_GAIN: usize = 6;
pub const LM_Q: usize = 7;
pub const HM_FREQ: usize = 8;
pub const HM_GAIN: usize = 9;
pub const HM_Q: usize = 10;
pub const HIGH_FREQ: usize = 11;
pub const HIGH_SHAPE: usize = 12;
pub const HIGH_GAIN: usize = 13;
pub const HIGHCUT_SLOPE: usize = 14;
pub const HIGHCUT_FREQ: usize = 15;
pub const CHARACTER: usize = 16;
pub const DRIVE: usize = 17;
pub const STEREO: usize = 18;
pub const AUTO_GAIN: usize = 19;
pub const OUTPUT: usize = 20;

// Dynamic bells (0.16): how far each middle bell moves when its band is
// loud, and the level where it starts.
pub const LM_DYN: usize = 21;
pub const LM_DYN_THR: usize = 22;
pub const HM_DYN: usize = 23;
pub const HM_DYN_THR: usize = 24;

pub const N_PARAMS: usize = 25;

pub const LOWCUT_SLOPES: &[&str] = &[
    "Off",
    "12 dB/oct",
    "18 dB/oct",
    "24 dB/oct",
    "36 dB/oct",
    "48 dB/oct",
];
/// Butterworth order of each low cut slope.
pub const LOWCUT_ORDERS: [usize; 6] = [0, 2, 3, 4, 6, 8];

pub const HIGHCUT_SLOPES: &[&str] = &["Off", "6 dB/oct", "12 dB/oct", "18 dB/oct", "24 dB/oct"];
pub const HIGHCUT_ORDERS: [usize; 5] = [0, 1, 2, 3, 4];

pub const LOW_FREQS: &[&str] = &["20 Hz", "30 Hz", "60 Hz", "100 Hz", "150 Hz", "220 Hz"];
pub const LOW_HZ: [f32; 6] = [20.0, 30.0, 60.0, 100.0, 150.0, 220.0];

pub const HIGH_FREQS: &[&str] = &["3 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz"];
pub const HIGH_HZ: [f32; 6] = [3000.0, 5000.0, 8000.0, 10000.0, 12000.0, 16000.0];

pub const HIGH_SHAPES: &[&str] = &["Shelf", "Bell"];
pub const CHARACTERS: &[&str] = &["Clean", "Console", "Tube", "Tape"];
pub const STEREO_MODES: &[&str] = &["Stereo", "Mid", "Side"];

pub static PARAMS: [ParamInfo; N_PARAMS] = [
    ParamInfo::choice(
        "lowcut_slope",
        "Low Cut Slope",
        "LC Slope",
        LOWCUT_SLOPES,
        0,
    )
    .help("Steepness of the low cut"),
    ParamInfo::float(
        "lowcut_freq",
        "Low Cut Frequency",
        "LC Freq",
        10.0,
        1000.0,
        30.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Removes rumble below this"),
    ParamInfo::choice("low_freq", "Low Frequency", "Low Hz", LOW_FREQS, 2)
        .help("Frequency of the low boost and atten"),
    ParamInfo::float(
        "low_boost",
        "Low Boost",
        "Boost",
        0.0,
        10.0,
        0.0,
        Unit::None,
    )
    .help("Low shelf boost, 1.5 dB a step"),
    ParamInfo::float(
        "low_atten",
        "Low Atten",
        "Atten",
        0.0,
        10.0,
        0.0,
        Unit::None,
    )
    .help("Wide cut above the boost, 1 dB steps"),
    ParamInfo::float(
        "lm_freq",
        "Low Mid Frequency",
        "LM Freq",
        40.0,
        3000.0,
        400.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Centre of the low mid bell"),
    ParamInfo::float(
        "lm_gain",
        "Low Mid Gain",
        "LM Gain",
        -18.0,
        18.0,
        0.0,
        Unit::Db,
    )
    .help("Boost or cut of the low mids"),
    ParamInfo::float("lm_q", "Low Mid Q", "LM Q", 0.3, 8.0, 1.0, Unit::None)
        .skewed(0.45)
        .help("Low mid bell width, high is narrow"),
    ParamInfo::float(
        "hm_freq",
        "High Mid Frequency",
        "HM Freq",
        300.0,
        16000.0,
        2500.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Centre of the high mid bell"),
    ParamInfo::float(
        "hm_gain",
        "High Mid Gain",
        "HM Gain",
        -18.0,
        18.0,
        0.0,
        Unit::Db,
    )
    .help("Boost or cut of the high mids"),
    ParamInfo::float("hm_q", "High Mid Q", "HM Q", 0.3, 8.0, 1.0, Unit::None)
        .skewed(0.45)
        .help("High mid bell width, high is narrow"),
    ParamInfo::choice("high_freq", "High Frequency", "High Hz", HIGH_FREQS, 3)
        .help("Frequency of the high band"),
    ParamInfo::choice("high_shape", "High Shape", "H Shape", HIGH_SHAPES, 0)
        .help("High band as shelf or bell"),
    ParamInfo::float("high_gain", "High Gain", "High", -18.0, 18.0, 0.0, Unit::Db)
        .help("Boost or cut of the highs"),
    ParamInfo::choice(
        "highcut_slope",
        "High Cut Slope",
        "HC Slope",
        HIGHCUT_SLOPES,
        0,
    )
    .help("Steepness of the high cut"),
    ParamInfo::float(
        "highcut_freq",
        "High Cut Frequency",
        "HC Freq",
        1000.0,
        22000.0,
        18000.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("Removes fizz above this"),
    ParamInfo::choice("character", "Character", "Char", CHARACTERS, 0)
        .help("Colour: clean, console, tube or tape"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent)
        .help("How hard the character is driven"),
    ParamInfo::choice("stereo", "Stereo Mode", "Stereo", STEREO_MODES, 0)
        .help("EQ both, only mid or only side"),
    ParamInfo::toggle("auto_gain", "Auto Gain", "Auto", false)
        .help("Keeps the level steady as you boost"),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level after the EQ"),
    ParamInfo::float(
        "lm_dyn",
        "Low Mid Dynamic",
        "LM dyn",
        -12.0,
        12.0,
        0.0,
        Unit::Db,
    )
    .help("Moves the bell when the band is loud"),
    ParamInfo::float(
        "lm_dyn_thr",
        "Low Mid Dyn Threshold",
        "LM thr",
        -60.0,
        0.0,
        -24.0,
        Unit::Db,
    )
    .help("Band level where the bell moves"),
    ParamInfo::float(
        "hm_dyn",
        "High Mid Dynamic",
        "HM dyn",
        -12.0,
        12.0,
        0.0,
        Unit::Db,
    )
    .help("Moves the bell when the band is loud"),
    ParamInfo::float(
        "hm_dyn_thr",
        "High Mid Dyn Threshold",
        "HM thr",
        -60.0,
        0.0,
        -24.0,
        Unit::Db,
    )
    .help("Band level where the bell moves"),
];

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
