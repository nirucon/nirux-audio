//! NIRUMASTER's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

// 1. EQ
pub const EQ_ON: usize = 0;
pub const EQ_PHASE: usize = 1;
pub const EQ_TILT: usize = 2;
pub const EQ_LOWCUT: usize = 3;
pub const EQ_LOWCUT_SLOPE: usize = 4;
pub const EQ_LOW_FREQ: usize = 5;
pub const EQ_LOW_GAIN: usize = 6;
pub const EQ_HIGH_FREQ: usize = 7;
pub const EQ_HIGH_GAIN: usize = 8;
// 2. Multiband compressor
pub const MB_ON: usize = 9;
pub const MB_XLOW: usize = 10;
pub const MB_XHIGH: usize = 11;
pub const MB_ATTACK: usize = 12;
pub const MB_RELEASE: usize = 13;
/// First parameter of each band: threshold, ratio, gain, solo.
pub const MB_BAND: [usize; 3] = [14, 18, 22];
pub const B_THRESH: usize = 0;
pub const B_RATIO: usize = 1;
pub const B_GAIN: usize = 2;
pub const B_SOLO: usize = 3;
// 3. Glue
pub const GLUE_ON: usize = 26;
pub const GLUE_THRESH: usize = 27;
pub const GLUE_RATIO: usize = 28;
pub const GLUE_ATTACK: usize = 29;
pub const GLUE_RELEASE: usize = 30;
pub const GLUE_SC_HPF: usize = 31;
pub const GLUE_MIX: usize = 32;
pub const GLUE_MAKEUP: usize = 33;
// 4. Saturation
pub const SAT_ON: usize = 34;
pub const SAT_FLAVOUR: usize = 35;
pub const SAT_DRIVE: usize = 36;
pub const SAT_AUTO: usize = 37;
// 5. Stereo
pub const ST_ON: usize = 38;
pub const ST_WIDTH: usize = 39;
pub const ST_MONO: usize = 40;
pub const ST_BALANCE: usize = 41;
// 6. Limiter
pub const LIM_ON: usize = 42;
pub const LIM_GAIN: usize = 43;
pub const LIM_CEILING: usize = 44;
pub const LIM_RELEASE: usize = 45;
pub const LIM_AUTO: usize = 46;
// 7. Dither
pub const DITHER: usize = 47;
pub const DITHER_SHAPE: usize = 48;
// 8, 9. Metering and compare
pub const TARGET: usize = 49;
pub const COMPARE: usize = 50;
// 6b. The clipper before the limiter (0.16)
pub const LIM_CLIP: usize = 51;

pub const N_PARAMS: usize = 52;

pub const PHASES: &[&str] = &["Minimum", "Linear"];
pub const LOWCUT_SLOPES: &[&str] = &["12", "24", "48"];
/// Butterworth order of each low cut slope.
pub const LOWCUT_ORDERS: [usize; 3] = [2, 4, 8];
pub const GLUE_RATIOS: &[&str] = &["1.5", "2", "4"];
pub const GLUE_RATIO_VALUES: [f32; 3] = [1.5, 2.0, 4.0];
pub const GLUE_ATTACKS: &[&str] = &["0.1", "0.3", "1", "3", "10", "30"];
pub const GLUE_ATTACK_MS: [f32; 6] = [0.1, 0.3, 1.0, 3.0, 10.0, 30.0];
pub const GLUE_RELEASES: &[&str] = &["0.1", "0.3", "0.6", "1.2", "Auto"];
pub const GLUE_RELEASE_MS: [f32; 4] = [100.0, 300.0, 600.0, 1200.0];
pub const FLAVOURS: &[&str] = &["Tape", "Tube"];
pub const DITHERS: &[&str] = &["Off", "24-bit", "16-bit"];
pub const TARGETS: &[&str] = &["Stream", "Loud", "Club", "Vinyl", "Dynamic"];
/// Integrated loudness of each target (LUFS).
pub const TARGET_LUFS: [f32; 5] = [-14.0, -9.0, -8.0, -12.0, -16.0];
pub const TARGET_NAMES: [&str; 5] = ["STREAMING", "LOUD", "CD / CLUB", "VINYL", "DYNAMIC"];
pub const COMPARES: &[&str] = &["Off", "Matched", "Bypass"];

const fn db(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    lo: f32,
    hi: f32,
    d: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, lo, hi, d, Unit::Db)
}

const fn hz(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    lo: f32,
    hi: f32,
    d: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, lo, hi, d, Unit::Hz).skewed(0.4)
}

const fn ratio(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, "Ratio", 1.0, 10.0, 2.0, Unit::None).skewed(0.5)
}

const fn toggle(key: &'static str, name: &'static str, short: &'static str, on: bool) -> ParamInfo {
    ParamInfo::toggle(key, name, short, on)
}

pub static PARAMS: [ParamInfo; N_PARAMS] = [
    toggle("eq_on", "EQ On", "EQ", true).help("Turns the EQ stage on"),
    ParamInfo::choice("eq_phase", "EQ Phase", "Phase", PHASES, 0)
        .help("Linear phase keeps transients exact"),
    db("eq_tilt", "EQ Tilt", "Tilt", -6.0, 6.0, 0.0).help("Tilts the mix darker or brighter"),
    hz("eq_lowcut", "EQ Low Cut", "Low cut", 10.0, 300.0, 10.0)
        .off_at_min()
        .help("Removes sub rumble below this"),
    ParamInfo::choice(
        "eq_lowcut_slope",
        "EQ Low Cut Slope (dB/oct)",
        "LC slope",
        LOWCUT_SLOPES,
        1,
    )
    .help("Steepness of the low cut"),
    hz(
        "eq_low_freq",
        "EQ Low Shelf Frequency",
        "Low Hz",
        20.0,
        400.0,
        80.0,
    )
    .help("Corner of the low shelf"),
    db("eq_low_gain", "EQ Low Shelf Gain", "Low", -12.0, 12.0, 0.0)
        .help("Boost or cut of the lows"),
    hz(
        "eq_high_freq",
        "EQ High Shelf Frequency",
        "High Hz",
        1000.0,
        20000.0,
        12000.0,
    )
    .help("Corner of the high shelf"),
    db(
        "eq_high_gain",
        "EQ High Shelf Gain",
        "High",
        -12.0,
        12.0,
        0.0,
    )
    .help("Boost or cut of the highs"),
    // Multiband
    toggle("mb_on", "Multiband On", "MB", false).help("Turns the multiband compressor on"),
    hz(
        "mb_xover_low",
        "Multiband Low Crossover",
        "X low",
        40.0,
        500.0,
        150.0,
    )
    .help("Split between low and mid band"),
    hz(
        "mb_xover_high",
        "Multiband High Crossover",
        "X high",
        1000.0,
        8000.0,
        3000.0,
    )
    .help("Split between mid and high band"),
    ParamInfo::float(
        "mb_attack",
        "Multiband Attack",
        "Attack",
        0.5,
        100.0,
        10.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the bands compress"),
    ParamInfo::float(
        "mb_release",
        "Multiband Release",
        "Release",
        20.0,
        1000.0,
        150.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the bands let go"),
    db(
        "mb_low_thresh",
        "Low Band Threshold",
        "Thresh",
        -40.0,
        0.0,
        -18.0,
    )
    .help("Level where the low band compresses"),
    ratio("mb_low_ratio", "Low Band Ratio").help("How hard the low band compresses"),
    db("mb_low_gain", "Low Band Gain", "Gain", -12.0, 12.0, 0.0).help("Level of the low band"),
    toggle("mb_low_solo", "Low Band Solo", "Solo", false).help("Hear only the low band"),
    db(
        "mb_mid_thresh",
        "Mid Band Threshold",
        "Thresh",
        -40.0,
        0.0,
        -18.0,
    )
    .help("Level where the mid band compresses"),
    ratio("mb_mid_ratio", "Mid Band Ratio").help("How hard the mid band compresses"),
    db("mb_mid_gain", "Mid Band Gain", "Gain", -12.0, 12.0, 0.0).help("Level of the mid band"),
    toggle("mb_mid_solo", "Mid Band Solo", "Solo", false).help("Hear only the mid band"),
    db(
        "mb_high_thresh",
        "High Band Threshold",
        "Thresh",
        -40.0,
        0.0,
        -18.0,
    )
    .help("Level where the high band compresses"),
    ratio("mb_high_ratio", "High Band Ratio").help("How hard the high band compresses"),
    db("mb_high_gain", "High Band Gain", "Gain", -12.0, 12.0, 0.0).help("Level of the high band"),
    toggle("mb_high_solo", "High Band Solo", "Solo", false).help("Hear only the high band"),
    // Glue
    toggle("glue_on", "Glue On", "Glue", false).help("Turns the bus compressor on"),
    db("glue_thresh", "Glue Threshold", "Thresh", -40.0, 0.0, -12.0)
        .help("Level where the glue starts"),
    ParamInfo::choice("glue_ratio", "Glue Ratio", "Ratio", GLUE_RATIOS, 1)
        .help("How hard the glue compresses"),
    ParamInfo::choice("glue_attack", "Glue Attack (ms)", "Attack", GLUE_ATTACKS, 4)
        .help("Slow attack lets the punch through"),
    ParamInfo::choice(
        "glue_release",
        "Glue Release (s)",
        "Release",
        GLUE_RELEASES,
        4,
    )
    .help("How fast it lets go; Auto adapts"),
    hz(
        "glue_sc_hpf",
        "Glue Sidechain High-pass",
        "SC HPF",
        20.0,
        300.0,
        20.0,
    )
    .off_at_min()
    .help("Lows below this do not trigger glue"),
    ParamInfo::float(
        "glue_mix",
        "Glue Mix",
        "Mix",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("Parallel blend of the glue"),
    db("glue_makeup", "Glue Makeup", "Makeup", -6.0, 12.0, 0.0).help("Gain after the glue"),
    // Saturation
    toggle("sat_on", "Saturation On", "Sat", false).help("Turns the saturation on"),
    ParamInfo::choice("sat_flavour", "Saturation Flavour", "Flavour", FLAVOURS, 0)
        .help("Tape is smooth, tube is richer"),
    ParamInfo::float(
        "sat_drive",
        "Saturation Drive",
        "Drive",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("How hard the saturation is driven"),
    toggle("sat_auto", "Saturation Auto Gain", "Auto", true)
        .help("Keeps the level steady as you drive"),
    // Stereo
    toggle("st_on", "Stereo On", "Stereo", true).help("Turns the stereo stage on"),
    ParamInfo::float(
        "st_width",
        "Stereo Width",
        "Width",
        0.0,
        200.0,
        100.0,
        Unit::Percent,
    )
    .help("Narrower or wider stereo image"),
    hz("st_mono_below", "Mono Below", "Mono", 20.0, 300.0, 20.0)
        .off_at_min()
        .help("Lows below this go mono"),
    ParamInfo::float(
        "st_balance",
        "Balance",
        "Balance",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Left and right balance"),
    // Limiter
    toggle("lim_on", "Limiter On", "Limiter", true).help("Turns the limiter on"),
    db("lim_gain", "Limiter Gain", "Gain", 0.0, 24.0, 0.0).help("Drives the mix into the limiter"),
    db(
        "lim_ceiling",
        "Limiter Ceiling (dBTP)",
        "Ceiling",
        -12.0,
        0.0,
        -1.0,
    )
    .help("Highest true peak allowed out"),
    ParamInfo::float(
        "lim_release",
        "Limiter Release",
        "Release",
        1.0,
        1000.0,
        100.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the limiter lets go"),
    toggle("lim_auto", "Limiter Auto Release", "Auto", true)
        .help("Release that adapts to the material"),
    // Dither
    ParamInfo::choice("dither", "Dither", "Dither", DITHERS, 0)
        .help("For 24 or 16 bit exports only"),
    toggle("dither_shape", "Dither Noise Shaping", "Shaping", false)
        .help("Moves dither noise out of the way"),
    // Metering and compare
    ParamInfo::choice("target", "Loudness Target", "Target", TARGETS, 0)
        .help("Loudness the meter aims for"),
    ParamInfo::choice("compare", "Compare", "Compare", COMPARES, 0)
        .help("Matched: same loudness, fair compare"),
    ParamInfo::float(
        "lim_clip",
        "Limiter Clipper",
        "Clip",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Shaves peaks before the limiter"),
];

/// The default values.
pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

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
