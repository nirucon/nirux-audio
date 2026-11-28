//! NIRUVOC's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const GATE_THRESHOLD: usize = 0;
pub const GATE_RANGE: usize = 1;
pub const GATE_HOLD: usize = 2;
pub const RES_DEPTH: usize = 3;
pub const RES_SHARPNESS: usize = 4;
pub const RES_SELECTIVITY: usize = 5;
pub const RES_SPEED: usize = 6;
pub const RES_LOW: usize = 7;
pub const RES_HIGH: usize = 8;
pub const RES_LOW_LATENCY: usize = 9;
pub const DEESS_FREQ: usize = 10;
pub const DEESS_THRESHOLD: usize = 11;
pub const DEESS_RANGE: usize = 12;
pub const CONSONANT: usize = 13;
pub const DEESS_LISTEN: usize = 14;
pub const LEVEL_TARGET: usize = 15;
pub const LEVEL_RANGE: usize = 16;
pub const LEVEL_SPEED: usize = 17;
pub const COMP_THRESHOLD: usize = 18;
pub const COMP_RATIO: usize = 19;
pub const COMP_ATTACK: usize = 20;
pub const COMP_RELEASE: usize = 21;
pub const LOW_CUT: usize = 22;
pub const BODY: usize = 23;
pub const PRESENCE: usize = 24;
pub const AIR: usize = 25;
pub const WARMTH: usize = 26;
pub const OUTPUT: usize = 27;

pub const COUNT: usize = 28;

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::float(
        "gate_threshold",
        "Gate Threshold",
        "Gate",
        -80.0,
        -10.0,
        -80.0,
        Unit::Db,
    )
    .help("Quieter than this is gated (breaths)"),
    ParamInfo::float(
        "gate_range",
        "Gate Range",
        "G Range",
        0.0,
        60.0,
        12.0,
        Unit::Db,
    )
    .help("How far the gate turns down"),
    ParamInfo::float("gate_hold", "Gate Hold", "Hold", 5.0, 500.0, 80.0, Unit::Ms)
        .skewed(0.5)
        .help("How long the gate stays open"),
    ParamInfo::float(
        "res_depth",
        "Resonance Depth",
        "Depth",
        0.0,
        100.0,
        35.0,
        Unit::Percent,
    )
    .help("How much resonances are tamed"),
    ParamInfo::float(
        "res_sharpness",
        "Resonance Sharpness",
        "Sharp",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Narrow at high, broad at low"),
    ParamInfo::float(
        "res_selectivity",
        "Resonance Selectivity",
        "Select",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Higher: only the worst peaks are cut"),
    ParamInfo::float(
        "res_speed",
        "Resonance Speed",
        "Speed",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("How fast resonances are followed"),
    ParamInfo::float(
        "res_low",
        "Resonance Low Limit",
        "Res Low",
        40.0,
        2000.0,
        150.0,
        Unit::Hz,
    )
    .skewed(0.35)
    .help("No resonance taming below this"),
    ParamInfo::float(
        "res_high",
        "Resonance High Limit",
        "Res High",
        1000.0,
        20000.0,
        14000.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("No resonance taming above this"),
    ParamInfo::toggle("res_low_latency", "Low Latency", "Low Lat", false)
        .help("Half the latency, coarser detection"),
    ParamInfo::float(
        "deess_freq",
        "De-ess Frequency",
        "DS Freq",
        3000.0,
        12000.0,
        6000.0,
        Unit::Hz,
    )
    .skewed(0.6)
    .help("Where the sibilance is"),
    ParamInfo::float(
        "deess_threshold",
        "De-ess Threshold",
        "DS Thr",
        -60.0,
        0.0,
        -30.0,
        Unit::Db,
    )
    .help("S sounds above this are reduced"),
    ParamInfo::float(
        "deess_range",
        "De-ess Range",
        "DS Range",
        0.0,
        24.0,
        6.0,
        Unit::Db,
    )
    .help("Most the de-esser cuts"),
    ParamInfo::float(
        "consonant",
        "Consonant Tamer",
        "Conson",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Softens hard T, K and P sounds"),
    ParamInfo::toggle("deess_listen", "De-ess Listen", "Listen", false)
        .help("Hear only what the de-esser removes"),
    ParamInfo::float(
        "level_target",
        "Leveler Target",
        "Target",
        -36.0,
        -6.0,
        -18.0,
        Unit::Db,
    )
    .help("Level the leveler rides toward"),
    ParamInfo::float(
        "level_range",
        "Leveler Range",
        "L Range",
        0.0,
        12.0,
        0.0,
        Unit::Db,
    )
    .help("Most the leveler may ride, 0 is off"),
    ParamInfo::float(
        "level_speed",
        "Leveler Speed",
        "L Speed",
        0.0,
        100.0,
        40.0,
        Unit::Percent,
    )
    .help("How fast the leveler rides"),
    ParamInfo::float(
        "comp_threshold",
        "Compressor Threshold",
        "Comp",
        -48.0,
        0.0,
        -18.0,
        Unit::Db,
    )
    .help("Level where compression starts"),
    ParamInfo::float(
        "comp_ratio",
        "Compressor Ratio",
        "Ratio",
        1.0,
        12.0,
        2.0,
        Unit::None,
    )
    .skewed(0.5)
    .help("How hard the compressor squeezes"),
    ParamInfo::float(
        "comp_attack",
        "Compressor Attack",
        "Attack",
        0.3,
        80.0,
        8.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the compressor grabs"),
    ParamInfo::float(
        "comp_release",
        "Compressor Release",
        "Release",
        20.0,
        800.0,
        140.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("How fast the compressor lets go"),
    ParamInfo::float("low_cut", "Low Cut", "Low Cut", 20.0, 400.0, 60.0, Unit::Hz)
        .skewed(0.5)
        .help("Removes rumble and pops below this"),
    ParamInfo::float("body", "Body", "Body", -12.0, 12.0, 0.0, Unit::Db).help("Chest and fullness"),
    ParamInfo::float(
        "presence",
        "Presence",
        "Presence",
        -12.0,
        12.0,
        0.0,
        Unit::Db,
    )
    .help("Clarity and forwardness"),
    ParamInfo::float("air", "Air", "Air", -12.0, 12.0, 0.0, Unit::Db)
        .help("Breath and sheen at the top"),
    ParamInfo::float("warmth", "Warmth", "Warmth", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Gentle saturation for a fuller voice"),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level after the chain"),
];

/// Plain default values, for tests and tools.
pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

#[cfg(test)]
mod help {
    #[test]
    fn every_param_has_help() {
        for p in super::PARAMS.iter() {
            let n = p.help.chars().count();
            assert!(n > 0 && n <= 44, "{}: help is {n} characters", p.key);
            assert!(
                !p.help.contains(['\u{2013}', '\u{2014}']),
                "{}: no long dashes",
                p.key
            );
        }
    }
}
