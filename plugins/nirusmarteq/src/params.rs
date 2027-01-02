//! NIRUSMARTEQ's parameters. The order is the id in every format: append
//! only. The ROLE and STYLE values are the indexes of `targets::ROLE_IDS`
//! and `targets::STYLE_IDS`.
use crate::targets::{ROLE_NAMES, STYLE_NAMES};
use niruaudio::param::{ParamInfo, Unit};

pub const ROLE: usize = 0;
pub const STYLE: usize = 1;
pub const AMOUNT: usize = 2;
/// A/B: 1 plays the input untouched (level matched against the EQ).
pub const BYPASS: usize = 3;
pub const MATCH: usize = 4;
pub const OUTPUT: usize = 5;
/// The first band parameter; band `b` has `BAND_PARAMS` from
/// `band(b, ..)`.
pub const BAND0: usize = 6;
pub const BANDS: usize = 6;
pub const BAND_PARAMS: usize = 5;
pub const B_TYPE: usize = 0;
pub const B_ON: usize = 1;
pub const B_FREQ: usize = 2;
pub const B_GAIN: usize = 3;
pub const B_Q: usize = 4;
pub const N_PARAMS: usize = BAND0 + BANDS * BAND_PARAMS;

/// A band parameter's index.
pub const fn band(b: usize, field: usize) -> usize {
    BAND0 + b * BAND_PARAMS + field
}

// Band types (the `bN_type` values). Append only.
pub const T_OFF: usize = 0;
pub const T_HP12: usize = 1;
pub const T_HP24: usize = 2;
pub const T_LOW_SHELF: usize = 3;
pub const T_BELL: usize = 4;
pub const T_HIGH_SHELF: usize = 5;
pub const T_LP12: usize = 6;
pub const T_LP24: usize = 7;

pub const BAND_TYPES: &[&str] = &[
    "Off",
    "Low Cut 12",
    "Low Cut 24",
    "Low Shelf",
    "Bell",
    "High Shelf",
    "High Cut 12",
    "High Cut 24",
];
/// Short names for the band list.
pub const TYPE_SHORT: [&str; 8] = [
    "OFF", "LC 12", "LC 24", "LOW SH", "BELL", "HIGH SH", "HC 12", "HC 24",
];

/// Whether a band type has a gain (the cuts do not).
pub fn has_gain(t: usize) -> bool {
    matches!(t, T_LOW_SHELF | T_BELL | T_HIGH_SHELF)
}

/// Default frequencies of the bands, low to high.
pub const BAND_FREQS: [f32; BANDS] = [80.0, 250.0, 700.0, 2000.0, 5000.0, 12000.0];

macro_rules! band_params {
    ($n:literal, $f:expr) => {
        [
            ParamInfo::choice(
                concat!("b", $n, "_type"),
                concat!("Band ", $n, " Type"),
                concat!("B", $n, " Type"),
                BAND_TYPES,
                T_OFF,
            )
            .help("Off, a cut, a shelf or a bell"),
            ParamInfo::toggle(
                concat!("b", $n, "_on"),
                concat!("Band ", $n, " On"),
                concat!("B", $n, " On"),
                true,
            )
            .help("Listen with and without this band"),
            ParamInfo::float(
                concat!("b", $n, "_freq"),
                concat!("Band ", $n, " Frequency"),
                concat!("B", $n, " Freq"),
                20.0,
                20000.0,
                $f,
                Unit::Hz,
            )
            .skewed(0.25)
            .help("The band's frequency"),
            ParamInfo::float(
                concat!("b", $n, "_gain"),
                concat!("Band ", $n, " Gain"),
                concat!("B", $n, " Gain"),
                -18.0,
                18.0,
                0.0,
                Unit::Db,
            )
            .help("Boost or cut (shelves and bells)"),
            ParamInfo::float(
                concat!("b", $n, "_q"),
                concat!("Band ", $n, " Q"),
                concat!("B", $n, " Q"),
                0.3,
                12.0,
                0.9,
                Unit::None,
            )
            .skewed(0.35)
            .help("Width: low is wide, high is narrow"),
        ]
    };
}

const B1: [ParamInfo; 5] = band_params!("1", 80.0);
const B2: [ParamInfo; 5] = band_params!("2", 250.0);
const B3: [ParamInfo; 5] = band_params!("3", 700.0);
const B4: [ParamInfo; 5] = band_params!("4", 2000.0);
const B5: [ParamInfo; 5] = band_params!("5", 5000.0);
const B6: [ParamInfo; 5] = band_params!("6", 12000.0);

pub static PARAMS: [ParamInfo; N_PARAMS] = [
    ParamInfo::choice("role", "Role", "Role", ROLE_NAMES, 0)
        .help("What the channel is: its target curve"),
    ParamInfo::choice("style", "Style", "Style", STYLE_NAMES, 0)
        .help("The genre the target curve is made for"),
    ParamInfo::float(
        "amount",
        "Amount",
        "Amount",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("How much of the EQ: 0 is none, 100 all"),
    ParamInfo::toggle("bypass", "A/B Bypass", "Bypass", false)
        .help("Hear the input untouched, level matched"),
    ParamInfo::toggle("level_match", "Level Match", "Match", true)
        .help("Keep the loudness when the EQ changes"),
    ParamInfo::float("output", "Output", "Output", -12.0, 12.0, 0.0, Unit::Db)
        .help("Output level, in A and B"),
    B1[0],
    B1[1],
    B1[2],
    B1[3],
    B1[4],
    B2[0],
    B2[1],
    B2[2],
    B2[3],
    B2[4],
    B3[0],
    B3[1],
    B3[2],
    B3[3],
    B3[4],
    B4[0],
    B4[1],
    B4[2],
    B4[3],
    B4[4],
    B5[0],
    B5[1],
    B5[2],
    B5[3],
    B5[4],
    B6[0],
    B6[1],
    B6[2],
    B6[3],
    B6[4],
];

// Text slots (`Plugin::strings`).
/// The reason of band `b` is slot `b`.
pub const S_REASON0: usize = 0;
/// The own style's name (STYLE = OWN).
pub const S_OWN_STYLE: usize = 6;
/// SAVE STYLE types the new style's name here.
pub const S_NEW_STYLE: usize = 7;
/// TO NIRUEQ types the preset's name here.
pub const S_NIRUEQ_NAME: usize = 8;

pub static STRING_KEYS: [&str; 9] = [
    "reason1",
    "reason2",
    "reason3",
    "reason4",
    "reason5",
    "reason6",
    "own_style",
    "new_style",
    "nirueq_name",
];

/// What a preset carries: the reasons and the own style.
pub static PRESET_STRINGS: [usize; 7] = [0, 1, 2, 3, 4, 5, 6];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_bands_line_up() {
        let mut seen = std::collections::HashSet::new();
        for p in PARAMS.iter() {
            assert!(seen.insert(p.key), "{}", p.key);
            assert!(p.short.len() <= 8, "{}", p.short);
        }
        for b in 0..BANDS {
            assert_eq!(PARAMS[band(b, B_TYPE)].key, format!("b{}_type", b + 1));
            assert_eq!(PARAMS[band(b, B_Q)].key, format!("b{}_q", b + 1));
            assert_eq!(PARAMS[band(b, B_FREQ)].default, BAND_FREQS[b]);
        }
        assert_eq!(BAND_TYPES.len(), TYPE_SHORT.len());
    }
}
