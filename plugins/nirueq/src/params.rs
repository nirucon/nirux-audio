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

pub const N_PARAMS: usize = 21;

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
    ),
    ParamInfo::float(
        "lowcut_freq",
        "Low Cut Frequency",
        "LC Freq",
        10.0,
        1000.0,
        30.0,
        Unit::Hz,
    )
    .skewed(0.4),
    ParamInfo::choice("low_freq", "Low Frequency", "Low Hz", LOW_FREQS, 2),
    ParamInfo::float(
        "low_boost",
        "Low Boost",
        "Boost",
        0.0,
        10.0,
        0.0,
        Unit::None,
    ),
    ParamInfo::float(
        "low_atten",
        "Low Atten",
        "Atten",
        0.0,
        10.0,
        0.0,
        Unit::None,
    ),
    ParamInfo::float(
        "lm_freq",
        "Low Mid Frequency",
        "LM Freq",
        40.0,
        3000.0,
        400.0,
        Unit::Hz,
    )
    .skewed(0.4),
    ParamInfo::float(
        "lm_gain",
        "Low Mid Gain",
        "LM Gain",
        -18.0,
        18.0,
        0.0,
        Unit::Db,
    ),
    ParamInfo::float("lm_q", "Low Mid Q", "LM Q", 0.3, 8.0, 1.0, Unit::None).skewed(0.45),
    ParamInfo::float(
        "hm_freq",
        "High Mid Frequency",
        "HM Freq",
        300.0,
        16000.0,
        2500.0,
        Unit::Hz,
    )
    .skewed(0.4),
    ParamInfo::float(
        "hm_gain",
        "High Mid Gain",
        "HM Gain",
        -18.0,
        18.0,
        0.0,
        Unit::Db,
    ),
    ParamInfo::float("hm_q", "High Mid Q", "HM Q", 0.3, 8.0, 1.0, Unit::None).skewed(0.45),
    ParamInfo::choice("high_freq", "High Frequency", "High Hz", HIGH_FREQS, 3),
    ParamInfo::choice("high_shape", "High Shape", "H Shape", HIGH_SHAPES, 0),
    ParamInfo::float("high_gain", "High Gain", "High", -18.0, 18.0, 0.0, Unit::Db),
    ParamInfo::choice(
        "highcut_slope",
        "High Cut Slope",
        "HC Slope",
        HIGHCUT_SLOPES,
        0,
    ),
    ParamInfo::float(
        "highcut_freq",
        "High Cut Frequency",
        "HC Freq",
        1000.0,
        22000.0,
        18000.0,
        Unit::Hz,
    )
    .skewed(0.5),
    ParamInfo::choice("character", "Character", "Char", CHARACTERS, 0),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent),
    ParamInfo::choice("stereo", "Stereo Mode", "Stereo", STEREO_MODES, 0),
    ParamInfo::toggle("auto_gain", "Auto Gain", "Auto", false),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db),
];
