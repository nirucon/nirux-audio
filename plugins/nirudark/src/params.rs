//! NIRUDARK's parameters. The order is the id in every format: append only.
//!
//! Five global controls, then four slots of six: the module, four generic
//! controls (A to D) whose meaning depends on the module, and the slot's
//! own dry/wet mix. The editor names A to D for the chosen module and shows
//! what each value means (`knob_names`, `knob_text`); the DSP reads the
//! same mappings from here, so the screen and the sound always agree.
pub use niruaudio::engines::dark::params::*;
use niruaudio::param::{ParamInfo, Unit};

pub const INPUT: usize = 0;
pub const DARKNESS: usize = 1;
pub const WIDTH: usize = 2;
pub const MIX: usize = 3;
pub const OUTPUT: usize = 4;

/// The first slot parameter; each slot has `PER_SLOT` in a row.
pub const SLOT_BASE: usize = 5;
pub const PER_SLOT: usize = 6;
pub const SLOTS: usize = 4;

/// Offsets inside a slot.
pub const S_MODULE: usize = 0;
pub const S_A: usize = 1;
pub const S_MIX: usize = 5;

/// The id of slot `k`'s parameter `j` (0 module, 1..4 A..D, 5 mix).
/// Appended in 0.6 after the slots: Tremor's rate and Ritual Voice's LFO
/// follow the host tempo in note values.
pub const SYNC: usize = SLOT_BASE + SLOTS * PER_SLOT;
pub const N_PARAMS: usize = SYNC + 1;

pub const fn slot_param(k: usize, j: usize) -> usize {
    SLOT_BASE + k * PER_SLOT + j
}

macro_rules! slot {
    ($n:literal, $module:expr) => {
        [
            ParamInfo::choice(
                concat!("s", $n, "_module"),
                concat!("Slot ", $n, " Module"),
                concat!($n, " Module"),
                MODULES,
                $module,
            )
            .help("Effect in this slot (run in order)"),
            ParamInfo::float(
                concat!("s", $n, "_a"),
                concat!("Slot ", $n, " A"),
                concat!($n, " A"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("First control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_b"),
                concat!("Slot ", $n, " B"),
                concat!($n, " B"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("Second control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_c"),
                concat!("Slot ", $n, " C"),
                concat!($n, " C"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("Third control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_d"),
                concat!("Slot ", $n, " D"),
                concat!($n, " D"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("Fourth control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_mix"),
                concat!("Slot ", $n, " Mix"),
                concat!($n, " Mix"),
                0.0,
                100.0,
                100.0,
                Unit::Percent,
            )
            .help("Dry and wet blend of this slot"),
        ]
    };
}

const fn table() -> [ParamInfo; N_PARAMS] {
    let head = [
        ParamInfo::float("input", "Input", "Input", -24.0, 24.0, 0.0, Unit::Db)
            .help("Level into the first slot"),
        ParamInfo::float(
            "darkness",
            "Darkness",
            "Darkness",
            0.0,
            100.0,
            0.0,
            Unit::Percent,
        )
        .help("Veils highs and thickens lows"),
        ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
            .help("Stereo width of the result"),
        ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
            .help("Blend of dry and the whole chain"),
        ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db)
            .help("Level after the chain"),
    ];
    let slots = [slot!("1", 0), slot!("2", 0), slot!("3", 0), slot!("4", 0)];
    let mut out = [head[0]; N_PARAMS];
    let mut i = 0;
    while i < SLOT_BASE {
        out[i] = head[i];
        i += 1;
    }
    let mut k = 0;
    while k < SLOTS {
        let mut j = 0;
        while j < PER_SLOT {
            out[SLOT_BASE + k * PER_SLOT + j] = slots[k][j];
            j += 1;
        }
        k += 1;
    }
    out[SYNC] = ParamInfo::toggle("sync", "Tempo Sync", "Sync", false)
        .help("Tremor and Voice rates follow tempo");
    out
}

pub static PARAMS: [ParamInfo; N_PARAMS] = table();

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
