//! NIRUSTRIP's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const MODEL: usize = 0;
pub const MODE: usize = 1;
pub const ORDER: usize = 2;
pub const INPUT: usize = 3;
pub const DRIVE: usize = 4;
pub const PHASE: usize = 5;
pub const HPF: usize = 6;
pub const LPF: usize = 7;
pub const EQ_IN: usize = 8;
pub const EQ_MODE: usize = 9;
pub const STEPPED: usize = 10;
pub const LOW_GAIN: usize = 11;
pub const LOW_FREQ: usize = 12;
pub const LM_GAIN: usize = 13;
pub const LM_FREQ: usize = 14;
pub const LM_Q: usize = 15;
pub const HM_GAIN: usize = 16;
pub const HM_FREQ: usize = 17;
pub const HM_Q: usize = 18;
pub const HIGH_GAIN: usize = 19;
pub const HIGH_FREQ: usize = 20;
pub const ATTEN: usize = 21;
pub const COMP_IN: usize = 22;
pub const COMP_TYPE: usize = 23;
pub const THRESHOLD: usize = 24;
pub const RATIO: usize = 25;
pub const ATTACK: usize = 26;
pub const RELEASE: usize = 27;
pub const MAKEUP: usize = 28;
pub const COMP_MIX: usize = 29;
pub const SC_HPF: usize = 30;
pub const GATE: usize = 31;
pub const GATE_RANGE: usize = 32;
pub const OUTPUT: usize = 33;
pub const AUTO_GAIN: usize = 34;
pub const TOLERANCE: usize = 35;
pub const UNIT: usize = 36;
pub const NOISE: usize = 37;
pub const NOISE_MODE: usize = 38;
pub const QUALITY: usize = 39;

pub const COUNT: usize = 40;

/// The console models (see `models.rs`).
pub const MODELS: &[&str] = &[
    "Albion", "Regent", "Coast", "Valve", "Rook", "Garage", "Porta", "Iron",
];

/// Where the strip sits: a channel, a subgroup or the mix bus.
pub const MODE_CHANNEL: usize = 0;
pub const MODE_GROUP: usize = 1;
pub const MODE_BUS: usize = 2;
pub const MODES: &[&str] = &["Channel", "Group", "Bus"];

pub const ORDER_EQ_FIRST: usize = 0;
pub const ORDER_DYN_FIRST: usize = 1;
pub const ORDERS: &[&str] = &["EQ > Dyn", "Dyn > EQ"];

pub const EQ_CONSOLE: usize = 0;
pub const EQ_PROGRAM: usize = 1;
pub const EQ_MODES: &[&str] = &["Console", "Program"];

/// Compressor types: the desk's own, or one chosen.
pub const CT_DESK: usize = 0;
pub const CT_VCA: usize = 1;
pub const CT_DIODE: usize = 2;
pub const CT_OPTO: usize = 3;
pub const CT_VARIMU: usize = 4;
pub const CT_FET: usize = 5;
pub const COMP_TYPES: &[&str] = &["Desk", "VCA", "Diode", "Opto", "Vari-mu", "FET"];

pub const NM_ALWAYS: usize = 0;
pub const NM_FOLLOW: usize = 1;
pub const NOISE_MODES: &[&str] = &["Always", "Follow"];

pub const QUALITIES: &[&str] = &["2x", "4x"];

/// Unit numbers: "Auto" asks the plugin to pick one when it is created
/// (then saved with the project), 1 to 99 are the desk's channels.
pub const UNITS: &[&str] = &[
    "Auto", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
    "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48",
    "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63", "64",
    "65", "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79", "80",
    "81", "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95", "96",
    "97", "98", "99",
];

/// The filters' Off ends.
pub const HPF_OFF: f32 = 20.0;
pub const LPF_OFF: f32 = 22000.0;
pub const SC_OFF: f32 = 20.0;
pub const GATE_OFF: f32 = -80.0;
pub const NOISE_OFF: f32 = -30.0;

const fn not_automatable(p: ParamInfo) -> ParamInfo {
    let mut p = p;
    p.automatable = false;
    p
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("model", "Model", "Model", MODELS, 0)
        .help("The console: preamp, EQ and dynamics"),
    ParamInfo::choice("mode", "Mode", "Mode", MODES, MODE_CHANNEL)
        .help("Channel, subgroup or mix bus character"),
    ParamInfo::choice("order", "Order", "Order", ORDERS, ORDER_EQ_FIRST)
        .help("EQ before or after the dynamics"),
    ParamInfo::float("input", "Input", "Input", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level into the preamp: hotter is dirtier"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent)
        .help("Preamp and transformer colour, 0 is clean"),
    ParamInfo::toggle("phase", "Phase", "Phase", false).help("Flip the polarity"),
    ParamInfo::float("hpf", "High-pass", "HPF", HPF_OFF, 500.0, HPF_OFF, Unit::Hz)
        .skewed(0.4)
        .off_at_min()
        .help("Low cut with the desk's own slope"),
    ParamInfo::float("lpf", "Low-pass", "LPF", 3000.0, LPF_OFF, LPF_OFF, Unit::Hz)
        .skewed(0.6)
        .off_at_max()
        .help("High cut, 12 dB per octave"),
    ParamInfo::toggle("eq_in", "EQ In", "EQ In", true).help("Switch the EQ in or out"),
    ParamInfo::choice("eq_mode", "EQ Mode", "EQ Mode", EQ_MODES, EQ_CONSOLE)
        .help("Program: boost and cut shelves at once"),
    ParamInfo::toggle("stepped", "Stepped", "Stepped", true)
        .help("Snap to the desk's switch positions"),
    ParamInfo::float("low_gain", "Low", "Low", -16.0, 16.0, 0.0, Unit::Db)
        .help("Low shelf boost or cut"),
    ParamInfo::float(
        "low_freq",
        "Low Freq",
        "Low Hz",
        25.0,
        500.0,
        100.0,
        Unit::Hz,
    )
    .skewed(0.45)
    .help("Low shelf frequency"),
    ParamInfo::float("lm_gain", "Low-Mid", "LoMid", -16.0, 16.0, 0.0, Unit::Db)
        .help("Low-mid bell boost or cut"),
    ParamInfo::float(
        "lm_freq",
        "Low-Mid Freq",
        "LM Hz",
        80.0,
        4000.0,
        500.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("Low-mid frequency"),
    ParamInfo::float("lm_q", "Low-Mid Q", "LM Q", 0.4, 4.0, 1.0, Unit::None)
        .skewed(0.6)
        .help("Low-mid width: high is narrow"),
    ParamInfo::float("hm_gain", "High-Mid", "HiMid", -16.0, 16.0, 0.0, Unit::Db)
        .help("High-mid bell boost or cut"),
    ParamInfo::float(
        "hm_freq",
        "High-Mid Freq",
        "HM Hz",
        400.0,
        16000.0,
        3000.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("High-mid frequency"),
    ParamInfo::float("hm_q", "High-Mid Q", "HM Q", 0.4, 4.0, 1.0, Unit::None)
        .skewed(0.6)
        .help("High-mid width: high is narrow"),
    ParamInfo::float("high_gain", "High", "High", -16.0, 16.0, 0.0, Unit::Db)
        .help("High shelf boost or cut"),
    ParamInfo::float(
        "high_freq",
        "High Freq",
        "High Hz",
        1500.0,
        20000.0,
        10000.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("High shelf frequency"),
    ParamInfo::float("atten", "Atten", "Atten", 0.0, 16.0, 0.0, Unit::Db)
        .help("Program mode: low cut beside the boost"),
    ParamInfo::toggle("comp_in", "Comp In", "Comp", false).help("Switch the compressor in or out"),
    ParamInfo::choice("comp_type", "Comp Type", "Type", COMP_TYPES, CT_DESK)
        .help("The desk's own compressor or another"),
    ParamInfo::float(
        "threshold",
        "Threshold",
        "Thresh",
        -40.0,
        0.0,
        -16.0,
        Unit::Db,
    )
    .help("Level where compression starts"),
    ParamInfo::float("ratio", "Ratio", "Ratio", 1.0, 20.0, 3.0, Unit::None)
        .skewed(0.4)
        .help("How hard it compresses above it"),
    ParamInfo::float("attack", "Attack", "Attack", 0.1, 100.0, 10.0, Unit::Ms)
        .skewed(0.35)
        .help("How fast it grabs"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        20.0,
        2000.0,
        200.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast it lets go"),
    ParamInfo::float("makeup", "Makeup", "Makeup", 0.0, 24.0, 0.0, Unit::Db)
        .help("Gain after the compressor"),
    ParamInfo::float("comp_mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Parallel blend of the compressor"),
    ParamInfo::float(
        "sc_hpf",
        "SC High-pass",
        "SC HPF",
        SC_OFF,
        500.0,
        SC_OFF,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_min()
    .help("Keeps lows from pumping the dynamics"),
    ParamInfo::float("gate", "Gate", "Gate", GATE_OFF, 0.0, GATE_OFF, Unit::Db)
        .off_at_min()
        .help("Expander and gate threshold"),
    ParamInfo::float("gate_range", "Range", "Range", 3.0, 60.0, 20.0, Unit::Db)
        .help("How far the gate closes: low expands"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::toggle("auto_gain", "Auto Gain", "Auto", true)
        .help("Output follows Input and Drive"),
    ParamInfo::float(
        "tolerance",
        "Tolerance",
        "Toler",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Analog part tolerance of this channel"),
    not_automatable(
        ParamInfo::choice("unit", "Unit", "Unit", UNITS, 0)
            .keep()
            .help("This channel's parts: set per instance"),
    ),
    ParamInfo::float(
        "noise",
        "Noise",
        "Noise",
        NOISE_OFF,
        20.0,
        NOISE_OFF,
        Unit::Db,
    )
    .off_at_min()
    .help("The desk's hiss and hum"),
    ParamInfo::choice(
        "noise_mode",
        "Noise Mode",
        "NoiseMod",
        NOISE_MODES,
        NM_FOLLOW,
    )
    .help("Follow: the noise stops with the input"),
    ParamInfo::choice("quality", "Quality", "Quality", QUALITIES, 0)
        .help("Oversampling of the colour stages"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
