//! NIRURACK's parameters. The order is the id in every format: append only.
//!
//! Four slots of five (On, Input, Drive, Output, Mix), then the rack's
//! own: Output, Auto Gain, Compare (A/B against the dry signal) and the
//! input Reference.
use niruaudio::param::{ParamInfo, Unit};

/// Slots in the rack.
pub const SLOTS: usize = 4;
/// Parameters per slot.
pub const PER_SLOT: usize = 5;

// Offsets within a slot.
pub const S_ON: usize = 0;
pub const S_INPUT: usize = 1;
pub const S_DRIVE: usize = 2;
pub const S_OUTPUT: usize = 3;
pub const S_MIX: usize = 4;

/// The id of slot `s`'s parameter at offset `o`.
pub const fn sp(s: usize, o: usize) -> usize {
    s * PER_SLOT + o
}

pub const OUTPUT: usize = SLOTS * PER_SLOT;
pub const AUTO_GAIN: usize = OUTPUT + 1;
pub const COMPARE: usize = OUTPUT + 2;
pub const REFERENCE: usize = OUTPUT + 3;
pub const COUNT: usize = REFERENCE + 1;

/// The input reference: play the capture at the level it was captured at
/// (0 dB into the model), or honour a stated calibration (the capture's
/// `input_level_dbu`) so that -18 dBFS in is +4 dBu at the unit.
pub const REFERENCES: &[&str] = &["As captured", "+4 dBu = -18 dBFS"];
pub const REF_CAPTURED: usize = 0;
pub const REF_DBU: usize = 1;

macro_rules! slot {
    ($n:literal) => {
        [
            ParamInfo::toggle(
                concat!("s", $n, "_on"),
                concat!("Slot ", $n, " On"),
                concat!("S", $n, " On"),
                true,
            )
            .help("The slot on, or bypassed"),
            ParamInfo::float(
                concat!("s", $n, "_input"),
                concat!("Slot ", $n, " Input"),
                concat!("S", $n, " In"),
                -24.0,
                24.0,
                0.0,
                Unit::Db,
            )
            .help("Level into the slot"),
            ParamInfo::float(
                concat!("s", $n, "_drive"),
                concat!("Slot ", $n, " Drive"),
                concat!("S", $n, " Drive"),
                0.0,
                24.0,
                0.0,
                Unit::Db,
            )
            .help("Pushes the unit harder"),
            ParamInfo::float(
                concat!("s", $n, "_output"),
                concat!("Slot ", $n, " Output"),
                concat!("S", $n, " Out"),
                -24.0,
                24.0,
                0.0,
                Unit::Db,
            )
            .help("Level out of the slot"),
            ParamInfo::float(
                concat!("s", $n, "_mix"),
                concat!("Slot ", $n, " Mix"),
                concat!("S", $n, " Mix"),
                0.0,
                100.0,
                100.0,
                Unit::Percent,
            )
            .help("Blend of dry and unit"),
        ]
    };
}

const fn all() -> [ParamInfo; COUNT] {
    let s1 = slot!("1");
    let s2 = slot!("2");
    let s3 = slot!("3");
    let s4 = slot!("4");
    [
        s1[0],
        s1[1],
        s1[2],
        s1[3],
        s1[4],
        s2[0],
        s2[1],
        s2[2],
        s2[3],
        s2[4],
        s3[0],
        s3[1],
        s3[2],
        s3[3],
        s3[4],
        s4[0],
        s4[1],
        s4[2],
        s4[3],
        s4[4],
        ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db)
            .help("Level out of the rack"),
        ParamInfo::toggle("auto_gain", "Auto Gain", "Auto", true)
            .help("Every unit plays at the same level"),
        ParamInfo::toggle("compare", "Compare", "A/B", false)
            .keep()
            .help("Hear the dry signal, level matched"),
        ParamInfo::choice("reference", "Reference", "Ref", REFERENCES, REF_CAPTURED)
            .help("The level the units are driven at"),
    ]
}

pub static PARAMS: [ParamInfo; COUNT] = all();

/// Text slots saved with the project and carried by presets: each slot's
/// unit and setting.
pub const STRINGS: &[&str] = &[
    "s1_unit", "s1_set", "s2_unit", "s2_set", "s3_unit", "s3_set", "s4_unit", "s4_set",
];

/// The text slot of slot `s`'s unit.
pub const fn str_unit(s: usize) -> usize {
    2 * s
}

/// The text slot of slot `s`'s setting.
pub const fn str_set(s: usize) -> usize {
    2 * s + 1
}

pub const PRESET_STRINGS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7];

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

    #[test]
    fn ids_are_where_the_constants_say() {
        use super::*;
        assert_eq!(PARAMS[sp(2, S_DRIVE)].key, "s3_drive");
        assert_eq!(PARAMS[OUTPUT].key, "output");
        assert_eq!(PARAMS[REFERENCE].key, "reference");
        assert_eq!(STRINGS[str_set(3)], "s4_set");
    }
}
