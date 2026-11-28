//! The parameter table. The position of a row is its id in CLAP, VST3 and
//! LV2: append only, never reorder or remove a row after a release.
use crate::tunings::NAMES;
use niruaudio::param::{ParamInfo, Unit};

pub const REFERENCE: usize = 0;
pub const TUNING: usize = 1;
pub const MUTE: usize = 2;
pub const RESPONSE: usize = 3;
pub const COUNT: usize = 4;

pub const RESPONSES: &[&str] = &["Fast", "Medium", "Steady"];
pub const FAST: usize = 0;
pub const MEDIUM: usize = 1;
pub const STEADY: usize = 2;

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::float(
        "reference",
        "Reference A4",
        "A4",
        415.0,
        466.0,
        440.0,
        Unit::Hz,
    )
    .help("Concert pitch of A4, 440 Hz is standard"),
    ParamInfo::choice("tuning", "Tuning", "Tuning", NAMES, 0)
        .help("Chromatic, or the strings of a tuning"),
    ParamInfo::toggle("mute", "Mute", "Mute", false).help("Silences the output while you tune"),
    ParamInfo::choice("response", "Response", "Response", RESPONSES, MEDIUM)
        .help("How quickly the reading follows"),
];

/// The reference pitch in whole hertz, as the knob shows it.
pub fn reference(v: f32) -> f32 {
    PARAMS[REFERENCE].sanitize(v).round()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_param_has_help() {
        for p in super::PARAMS.iter() {
            let n = p.help.chars().count();
            assert!(n > 0 && n <= 42, "{}: help is {n} characters", p.key);
            assert!(
                !p.help.contains(['\u{2013}', '\u{2014}']),
                "{}: no long dashes",
                p.key
            );
        }
    }

    #[test]
    fn the_reference_reads_in_whole_hertz() {
        assert_eq!(super::reference(440.4), 440.0);
        assert_eq!(super::reference(432.6), 433.0);
        assert_eq!(super::reference(9999.0), 466.0);
        assert_eq!(super::PARAMS[super::REFERENCE].format(440.0), "440 Hz");
    }
}
