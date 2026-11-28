//! NIRUTAPE's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const INPUT: usize = 0;
pub const DRIVE: usize = 1;
pub const BIAS: usize = 2;
pub const COMP: usize = 3;
pub const TAPE: usize = 4;
pub const SPEED: usize = 5;
pub const AGE: usize = 6;
pub const WOW: usize = 7;
pub const HISS: usize = 8;
pub const MIX: usize = 9;
pub const OUTPUT: usize = 10;
pub const AUTO_GAIN: usize = 11;
pub const QUALITY: usize = 12;

pub const TAPES: &[&str] = &["Warm", "Hot", "Clean"];
pub const SPEEDS: &[&str] = &["7.5 ips", "15 ips", "30 ips"];
pub const QUALITIES: &[&str] = &["Eco", "Mix", "Render"];

pub static PARAMS: [ParamInfo; 13] = [
    ParamInfo::float("input", "Input", "Input", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level into the tape"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 35.0, Unit::Percent)
        .help("How hot the tape is driven"),
    ParamInfo::float("bias", "Bias", "Bias", -100.0, 100.0, 0.0, Unit::Signed)
        .help("Minus: gritty, plus: dark and clean"),
    ParamInfo::float(
        "compression",
        "Compression",
        "Comp",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Tape squash that evens out peaks"),
    ParamInfo::choice("tape", "Tape", "Tape", TAPES, 0).help("Formula: Warm, Hot or Clean"),
    ParamInfo::choice("speed", "Speed", "Speed", SPEEDS, 1)
        .help("Slower: more head bump, fewer highs"),
    ParamInfo::float("age", "Age", "Age", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Worn tape: duller and less steady"),
    ParamInfo::float(
        "wow",
        "Wow & Flutter",
        "Wow",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Pitch wobble of an old transport"),
    ParamInfo::float("hiss", "Hiss", "Hiss", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Tape noise floor, more at slow speed"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Blend of dry and taped signal"),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level after the tape"),
    ParamInfo::toggle("auto_gain", "Auto Gain", "Auto", true)
        .help("Keeps the level steady as you drive"),
    ParamInfo::choice("quality", "Quality", "Quality", QUALITIES, 1)
        .help("Oversampling: Eco light, Render best"),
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
