//! NIRUNAM's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const INPUT: usize = 0;
pub const GATE: usize = 1;
pub const TIGHT: usize = 2;
pub const BASS: usize = 3;
pub const MID: usize = 4;
pub const TREBLE: usize = 5;
pub const PRESENCE: usize = 6;
pub const CAB: usize = 7;
pub const HICUT: usize = 8;
pub const NORMALIZE: usize = 9;
pub const OUTPUT: usize = 10;
pub const MIX: usize = 11;
pub const MODE: usize = 12;

pub const MODES: &[&str] = &["Mono", "Stereo"];

/// The gate is off at its lowest setting.
pub const GATE_OFF: f32 = -96.0;
/// Tight (a high-pass before the amp) is off at its lowest setting.
pub const TIGHT_OFF: f32 = 20.0;
/// High cut (a low-pass at the end) is off at its highest setting.
pub const HICUT_OFF: f32 = 20000.0;

pub static PARAMS: [ParamInfo; 13] = [
    ParamInfo::float("input", "Input", "Input", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level into the amp model"),
    ParamInfo::float("gate", "Gate", "Gate", GATE_OFF, -20.0, GATE_OFF, Unit::Db)
        .off_at_min()
        .help("Silences hum and noise between notes"),
    ParamInfo::float(
        "tight",
        "Tight",
        "Tight",
        TIGHT_OFF,
        400.0,
        TIGHT_OFF,
        Unit::Hz,
    )
    .skewed(0.5)
    .off_at_min()
    .help("Tightens the low end before the amp"),
    ParamInfo::float("bass", "Bass", "Bass", -12.0, 12.0, 0.0, Unit::Db)
        .help("Low end after the amp"),
    ParamInfo::float("mid", "Mid", "Mid", -12.0, 12.0, 0.0, Unit::Db).help("Mids after the amp"),
    ParamInfo::float("treble", "Treble", "Treble", -12.0, 12.0, 0.0, Unit::Db)
        .help("Highs after the amp"),
    ParamInfo::float(
        "presence",
        "Presence",
        "Presence",
        -12.0,
        12.0,
        0.0,
        Unit::Db,
    )
    .help("Upper bite and pick attack"),
    ParamInfo::toggle("cab", "Cab", "Cab", true).help("Speaker cabinet impulse on or off"),
    ParamInfo::float(
        "high_cut",
        "High Cut",
        "Hi Cut",
        2000.0,
        HICUT_OFF,
        HICUT_OFF,
        Unit::Hz,
    )
    .skewed(0.5)
    .off_at_max()
    .help("Tames fizz above this"),
    ParamInfo::toggle("normalize", "Normalize", "Norm", true)
        .help("Matches the loudness of each model"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level after the amp"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Blend of dry and amp"),
    ParamInfo::choice("mode", "Mode", "Mode", MODES, 0)
        .help("Mono saves CPU, stereo runs two amps"),
];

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
