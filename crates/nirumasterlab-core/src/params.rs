//! NIRUMASTERLAB's parameters, shared by the app and the plugin (so their
//! presets are the same files). The order is the id in CLAP, VST3 and
//! saved projects: append only, never reorder or remove a row.
//!
//! The first eight are the macros of the main page; the rest is the
//! detail behind them (the Advanced page) and the listening settings.
use niruaudio::param::{ParamInfo, Unit};

// Macros.
pub const LOUDNESS: usize = 0;
pub const WEIGHT: usize = 1;
pub const WARMTH: usize = 2;
pub const AIR: usize = 3;
pub const GLUE: usize = 4;
pub const WIDTH: usize = 5;
pub const CLARITY: usize = 6;
pub const TAPE: usize = 7;
// Level.
pub const LEVEL_MODE: usize = 8;
pub const INPUT: usize = 9;
pub const DRIVE: usize = 10;
pub const CEILING: usize = 11;
pub const LIM_RELEASE: usize = 12;
pub const CLIP: usize = 13;
// EQ.
pub const EQ_PHASE: usize = 14;
pub const LOWCUT: usize = 15;
pub const LOW_FREQ: usize = 16;
pub const LOW_GAIN: usize = 17;
pub const MID_FREQ: usize = 18;
pub const MID_GAIN: usize = 19;
pub const MID_Q: usize = 20;
pub const HIGH_FREQ: usize = 21;
pub const HIGH_GAIN: usize = 22;
pub const TILT: usize = 23;
pub const SIDE_AIR: usize = 24;
// Dynamic EQ.
pub const MUD_FREQ: usize = 25;
pub const RES_FREQ: usize = 26;
pub const DEESS: usize = 27;
pub const DEESS_FREQ: usize = 28;
// Compression.
pub const MB_AMOUNT: usize = 29;
pub const MB_XLOW: usize = 30;
pub const MB_XHIGH: usize = 31;
pub const GLUE_RATIO: usize = 32;
pub const GLUE_ATTACK: usize = 33;
pub const GLUE_RELEASE: usize = 34;
pub const GLUE_MIX: usize = 35;
// Colour.
pub const WARMTH_KIND: usize = 36;
pub const TAPE_SPEED: usize = 37;
pub const TAPE_FORMULA: usize = 38;
pub const TAPE_WOW: usize = 39;
pub const TAPE_HISS: usize = 40;
// Stereo and housekeeping.
pub const MONO_BELOW: usize = 41;
pub const DC_BLOCK: usize = 42;
// Output and listening.
pub const DITHER: usize = 43;
pub const PREVIEW: usize = 44;
pub const PLATFORM: usize = 45;
pub const COMPARE: usize = 46;
pub const LEVEL_MATCH: usize = 47;
// 0.15: each stage's ON switch (a bypass; on by default).
pub const EQ_ON: usize = 48;
pub const DYN_ON: usize = 49;
pub const MB_ON: usize = 50;
pub const GLUE_ON: usize = 51;
pub const COLOUR_ON: usize = 52;
pub const TAPE_ON: usize = 53;
pub const WIDTH_ON: usize = 54;
pub const CLIP_ON: usize = 55;
pub const LIMITER_ON: usize = 56;
// 0.15: the multiband's bands (low, mid, high), each: threshold, ratio,
// attack, release, gain. At their minimum ("Auto") the first four follow
// the Multiband amount as before.
pub const MB_BANDS: [usize; 3] = [57, 62, 67];
pub const B_THR: usize = 0;
pub const B_RATIO: usize = 1;
pub const B_ATTACK: usize = 2;
pub const B_RELEASE: usize = 3;
pub const B_GAIN: usize = 4;
// 0.15: the M/S EQ (off by default): a low shelf, a bell and a high
// shelf on the mid and on the side, a side low cut, and where the
// de-esser works (both channels, the mid or the side).
pub const MS_ON: usize = 72;
pub const MS_MID: usize = 73;
pub const MS_SIDE: usize = 79;
pub const M_LOW_HZ: usize = 0;
pub const M_LOW: usize = 1;
pub const M_BELL_HZ: usize = 2;
pub const M_BELL: usize = 3;
pub const M_HIGH_HZ: usize = 4;
pub const M_HIGH: usize = 5;
pub const SIDE_CUT: usize = 85;
pub const DEESS_MODE: usize = 86;
// 0.15: the limiter's character and look-ahead, the noise shaping curve.
pub const LIM_CHARACTER: usize = 87;
pub const LIM_LOOKAHEAD: usize = 88;
pub const DITHER_SHAPE: usize = 89;
// 0.15: punch (an upward transient shaper after the glue; 0 is off).
pub const PUNCH: usize = 90;
pub const PUNCH_SPEED: usize = 91;

pub const COUNT: usize = 92;

/// The stages with an ON switch, in signal order, with their names (the
/// M/S EQ is off by default, every other stage on).
pub const STAGE_SWITCHES: [(usize, &str); 10] = [
    (EQ_ON, "EQ"),
    (MS_ON, "M/S EQ"),
    (DYN_ON, "Dynamic EQ"),
    (MB_ON, "Multiband"),
    (GLUE_ON, "Glue"),
    (COLOUR_ON, "Colour"),
    (TAPE_ON, "Tape"),
    (WIDTH_ON, "Width"),
    (CLIP_ON, "Soft clip"),
    (LIMITER_ON, "Limiter"),
];

/// What only changes what is heard while listening (a preview, the
/// platform it imitates, before/after): never part of what a master is
/// measured or rendered with, never restored from a file, a snapshot or
/// a preset.
pub const LISTENING: [usize; 3] = [PREVIEW, PLATFORM, COMPARE];

/// Whether parameter `i` is a listening setting (`LISTENING`).
pub fn is_listening(i: usize) -> bool {
    LISTENING.contains(&i)
}

/// Put the listening settings back to their defaults (preview off,
/// compare off): what a project, a snapshot or a preset brings never
/// starts a preview or a before/after.
pub fn neutral_listening(values: &mut [f32]) {
    for i in LISTENING {
        if let Some(v) = values.get_mut(i) {
            *v = PARAMS[i].default;
        }
    }
}

pub const MACROS: [usize; 8] = [LOUDNESS, WEIGHT, WARMTH, AIR, GLUE, WIDTH, CLARITY, TAPE];

pub const LEVEL_MODES: &[&str] = &["Auto", "Manual"];
pub const PHASES: &[&str] = &["Minimum", "Linear"];
pub const GLUE_RATIOS: &[&str] = &["1.5", "2", "3", "4"];
pub const GLUE_RATIO_VALUES: [f32; 4] = [1.5, 2.0, 3.0, 4.0];
pub const GLUE_RELEASES: &[&str] = &["Auto", "0.1", "0.3", "0.6", "1.2"];
pub const GLUE_RELEASE_MS: [f32; 5] = [0.0, 100.0, 300.0, 600.0, 1200.0];
pub const WARMTH_KINDS: &[&str] = &["Tube", "Console", "Transformer"];
pub const TAPE_SPEEDS: &[&str] = &["Cassette", "7.5 ips", "15 ips", "30 ips"];
pub const TAPE_FORMULAS: &[&str] = &["Ferric", "Chrome", "Metal", "Studio reel", "Hot reel"];
pub const DITHERS: &[&str] = &["Auto", "Off", "TPDF", "Shaped"];
pub const PREVIEWS: &[&str] = &["Off", "CD 16-bit", "Vinyl", "Tape", "Streaming", "Codec"];
pub const PREVIEW_OFF: usize = 0;
pub const PREVIEW_CD: usize = 1;
pub const PREVIEW_VINYL: usize = 2;
pub const PREVIEW_TAPE: usize = 3;
pub const PREVIEW_STREAM: usize = 4;
pub const PREVIEW_CODEC: usize = 5;
/// Append only (projects and presets store the name): the streaming
/// preview's platforms, `deliver::STREAMING` in the same order.
pub const PLATFORMS: &[&str] = &[
    "Spotify",
    "Apple Music",
    "YouTube",
    "Tidal",
    "Spotify Loud",
    "Amazon Music",
    "Deezer",
    "SoundCloud",
];
pub const COMPARES: &[&str] = &["Off", "Matched", "Bypass"];
pub const LEVEL_MATCHES: &[&str] = &["Track", "Album"];
pub const DEESS_MODES: &[&str] = &["Stereo", "Mid", "Side"];
pub const LIM_CHARACTERS: &[&str] = &["Transparent", "Punchy", "Smooth", "Dense"];
/// Per character: the share of the look-ahead the gain ramps over, and
/// the release scale. Transparent is the limiter as it always was.
pub const LIM_SHAPES: [(f32, f32); 4] = [(1.0, 1.0), (0.35, 0.7), (1.0, 1.8), (0.6, 0.45)];
pub const DITHER_SHAPES: &[&str] = &["F-weighted", "Light", "E-weighted", "First order"];
pub const PUNCH_SPEEDS: &[&str] = &["Fast", "Medium", "Slow"];
/// The longest look-ahead (ms): the limiter's delay, which never changes.
pub const LOOKAHEAD_MAX_MS: f32 = 1.5;

/// The loudness the chain's thresholds are voiced for: in Auto every
/// track is brought to this integrated loudness before the chain.
pub const NOMINAL_LUFS: f32 = -18.0;

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

const fn signed(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, -100.0, 100.0, 0.0, Unit::Signed)
}

const fn db(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    min: f32,
    max: f32,
    def: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, min, max, def, Unit::Db)
}

const fn hz(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    min: f32,
    max: f32,
    def: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, min, max, def, Unit::Hz).skewed(0.35)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::float(
        "loudness",
        "Loudness",
        "Loudness",
        -24.0,
        -6.0,
        -14.0,
        Unit::Lufs,
    )
    .help("Target loudness: the level is set for you"),
    signed("weight", "Weight", "Weight").help("Low end: more body, or leaner"),
    pct("warmth", "Warmth", "Warmth", 0.0).help("Tube harmonics and a softer top"),
    signed("air", "Air", "Air").help("Top end: open air, or darker"),
    pct("glue", "Glue", "Glue", 0.0).help("Glue and punch: gentle bus compression"),
    signed("width", "Width", "Width").help("Stereo width; Mono below keeps lows centred"),
    pct("clarity", "Clarity", "Clarity", 0.0).help("Tames mud and harsh resonances"),
    pct("tape", "Tape", "Tape", 0.0).help("Tape: saturation, bump, wow, softer top"),
    ParamInfo::choice("level_mode", "Level", "Level", LEVEL_MODES, 0)
        .help("Auto: input and level follow the target"),
    db("input", "Input", "Input", -24.0, 24.0, 0.0).help("Trim into the chain (on top of Auto)"),
    db("drive", "Drive", "Drive", -12.0, 24.0, 0.0).help("Push: how hard into the limiter (dB)"),
    db("ceiling", "Ceiling", "Ceiling", -6.0, 0.0, -1.0).help("Highest true peak, dBTP"),
    ParamInfo::float(
        "lim_release",
        "Release",
        "Release",
        10.0,
        1000.0,
        150.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Limiter release (program dependent)"),
    pct("clip", "Soft clip", "Clip", 0.0).help("Shaves the sharpest peaks first"),
    ParamInfo::choice("eq_phase", "EQ phase", "Phase", PHASES, 0)
        .help("Linear phase applies to app renders"),
    hz("lowcut", "Low cut", "Low cut", 10.0, 120.0, 10.0)
        .off_at_min()
        .help("Cuts rumble below this"),
    hz("low_freq", "Low Hz", "Low Hz", 30.0, 250.0, 80.0).help("Where Weight works"),
    db("low_gain", "Low", "Low", -6.0, 6.0, 0.0).help("Low shelf on top of Weight"),
    hz("mid_freq", "Mid Hz", "Mid Hz", 100.0, 8000.0, 800.0).help("A broad mid band"),
    db("mid_gain", "Mid", "Mid", -6.0, 6.0, 0.0).help("Mid band gain"),
    ParamInfo::float("mid_q", "Mid Q", "Mid Q", 0.3, 4.0, 0.8, Unit::None)
        .skewed(0.5)
        .help("Mid band width (low is broad)"),
    hz("high_freq", "High Hz", "High Hz", 2000.0, 20000.0, 12000.0).help("Where Air works"),
    db("high_gain", "High", "High", -6.0, 6.0, 0.0).help("High shelf on top of Air"),
    db("tilt", "Tilt", "Tilt", -3.0, 3.0, 0.0).help("Tilts the whole spectrum around 1 kHz"),
    db("side_air", "Side air", "S air", -6.0, 6.0, 0.0).help("Air on the sides only (mid/side)"),
    hz("mud_freq", "Mud Hz", "Mud Hz", 150.0, 600.0, 300.0).help("Where Clarity looks for mud"),
    hz("res_freq", "Harsh Hz", "Harsh", 1500.0, 8000.0, 3500.0)
        .help("Where Clarity tames harshness"),
    pct("deess", "De-ess", "De-ess", 0.0).help("Mastering de-esser"),
    hz("deess_freq", "De-ess Hz", "Ess Hz", 4000.0, 12000.0, 7000.0).help("De-esser frequency"),
    pct("mb_amount", "Multiband", "MB", 0.0).help("Holds lows, mids and highs steady"),
    hz("mb_xlow", "X low", "X low", 60.0, 400.0, 150.0).help("Multiband low split"),
    hz("mb_xhigh", "X high", "X high", 1500.0, 8000.0, 4000.0).help("Multiband high split"),
    ParamInfo::choice("glue_ratio", "Glue ratio", "Ratio", GLUE_RATIOS, 1)
        .help("Glue compressor ratio"),
    ParamInfo::float(
        "glue_attack",
        "Glue attack",
        "Attack",
        0.3,
        50.0,
        10.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Slower attack lets the punch through"),
    ParamInfo::choice("glue_release", "Glue release", "Release", GLUE_RELEASES, 0)
        .help("Glue release in seconds, or Auto"),
    pct("glue_mix", "Glue mix", "Mix", 100.0).help("Parallel glue: dry under the glued"),
    ParamInfo::choice("warmth_kind", "Warmth type", "Type", WARMTH_KINDS, 0)
        .help("Tube, console or transformer colour"),
    ParamInfo::choice("tape_speed", "Tape speed", "Speed", TAPE_SPEEDS, 2)
        .help("Slower: more bump, darker top"),
    ParamInfo::choice("tape_formula", "Tape", "Formula", TAPE_FORMULAS, 3)
        .help("Tape formulation (headroom, top end)"),
    ParamInfo::float("tape_wow", "Wow", "Wow", 0.0, 200.0, 100.0, Unit::Percent)
        .help("Wow and flutter, of the Tape amount"),
    db("tape_hiss", "Hiss", "Hiss", -90.0, -50.0, -90.0)
        .off_at_min()
        .help("Tape hiss level (Off at the left)"),
    hz("mono_below", "Mono below", "Mono", 20.0, 300.0, 20.0)
        .off_at_min()
        .help("Lows below this are made mono"),
    ParamInfo::toggle("dc_block", "DC block", "DC", true).help("Removes DC and sub-sonic drift"),
    ParamInfo::choice("dither", "Dither", "Dither", DITHERS, 0)
        .help("Auto: shaped for 16-bit, TPDF for 24")
        .keep(),
    ParamInfo::choice("preview", "Preview", "Preview", PREVIEWS, 0)
        .help("Hear a deliverable: CD, vinyl, tape...")
        .keep(),
    ParamInfo::choice("platform", "Platform", "Platform", PLATFORMS, 0)
        .help("Streaming preview: whose normalisation")
        .keep(),
    ParamInfo::choice("compare", "Compare", "Compare", COMPARES, 0)
        .help("Matched: the mix at the same loudness")
        .keep(),
    ParamInfo::choice("level_match", "Level match", "Match", LEVEL_MATCHES, 0)
        .help("Between songs: Track even, Album dynamics")
        .keep(),
    ParamInfo::toggle("eq_on", "EQ on", "EQ", true).help("Off: the tone EQ is skipped"),
    ParamInfo::toggle("dyn_on", "Dynamic EQ on", "Dyn EQ", true)
        .help("Off: no mud, harsh or de-ess cuts"),
    ParamInfo::toggle("mb_on", "Multiband on", "MB", true).help("Off: the multiband is skipped"),
    ParamInfo::toggle("glue_on", "Glue on", "Glue", true)
        .help("Off: the glue compressor is skipped"),
    ParamInfo::toggle("colour_on", "Colour on", "Colour", true)
        .help("Off: no tube, console or transformer"),
    ParamInfo::toggle("tape_on", "Tape on", "Tape", true).help("Off: the tape stage is skipped"),
    ParamInfo::toggle("width_on", "Width on", "Width", true)
        .help("Off: width, mono below and side air"),
    ParamInfo::toggle("clip_on", "Soft clip on", "Clip", true)
        .help("Off: the soft clip is skipped"),
    ParamInfo::toggle("limiter_on", "Limiter on", "Limiter", true)
        .help("Off is unsafe: peaks pass the ceiling"),
    band_thr("mb_low_thr", "Low band threshold"),
    band_ratio("mb_low_ratio", "Low band ratio"),
    band_attack("mb_low_attack", "Low band attack"),
    band_release("mb_low_release", "Low band release"),
    band_gain("mb_low_gain", "Low band gain"),
    band_thr("mb_mid_thr", "Mid band threshold"),
    band_ratio("mb_mid_ratio", "Mid band ratio"),
    band_attack("mb_mid_attack", "Mid band attack"),
    band_release("mb_mid_release", "Mid band release"),
    band_gain("mb_mid_gain", "Mid band gain"),
    band_thr("mb_high_thr", "High band threshold"),
    band_ratio("mb_high_ratio", "High band ratio"),
    band_attack("mb_high_attack", "High band attack"),
    band_release("mb_high_release", "High band release"),
    band_gain("mb_high_gain", "High band gain"),
    ParamInfo::toggle("ms_on", "M/S EQ on", "M/S EQ", false)
        .help("EQ for the centre and the sides apart"),
    hz("mid_low_hz", "Mid low Hz", "Low Hz", 30.0, 400.0, 100.0).help("Mid low shelf frequency"),
    db("mid_low", "Mid low", "Low", -6.0, 6.0, 0.0).help("Mid low shelf: the centre's lows"),
    hz(
        "mid_bell_hz",
        "Mid bell Hz",
        "Bell Hz",
        150.0,
        8000.0,
        1000.0,
    )
    .help("Mid bell frequency"),
    db("mid_bell", "Mid bell", "Bell", -6.0, 6.0, 0.0).help("Mid bell: vocals, snare, bass"),
    hz(
        "mid_high_hz",
        "Mid high Hz",
        "High Hz",
        2000.0,
        20000.0,
        10000.0,
    )
    .help("Mid high shelf frequency"),
    db("mid_high", "Mid high", "High", -6.0, 6.0, 0.0).help("Mid high shelf: the centre's top"),
    hz("side_low_hz", "Side low Hz", "Low Hz", 30.0, 400.0, 100.0).help("Side low shelf frequency"),
    db("side_low", "Side low", "Low", -6.0, 6.0, 0.0).help("Side low shelf: the sides' lows"),
    hz(
        "side_bell_hz",
        "Side bell Hz",
        "Bell Hz",
        150.0,
        8000.0,
        1000.0,
    )
    .help("Side bell frequency"),
    db("side_bell", "Side bell", "Bell", -6.0, 6.0, 0.0).help("Side bell: guitars, keys, room"),
    hz(
        "side_high_hz",
        "Side high Hz",
        "High Hz",
        2000.0,
        20000.0,
        10000.0,
    )
    .help("Side high shelf frequency"),
    db("side_high", "Side high", "High", -6.0, 6.0, 0.0).help("Side high shelf: width up top"),
    hz("side_cut", "Side low cut", "S cut", 10.0, 300.0, 10.0)
        .off_at_min()
        .help("Cuts the sides below this (tight lows)"),
    ParamInfo::choice("deess_mode", "De-ess on", "Ess on", DEESS_MODES, 0)
        .help("De-ess both channels, the mid or the side"),
    ParamInfo::choice(
        "lim_character",
        "Limiter character",
        "Limit",
        LIM_CHARACTERS,
        0,
    )
    .help("How the limiter catches peaks"),
    ParamInfo::float(
        "lim_lookahead",
        "Look-ahead",
        "Look",
        0.2,
        LOOKAHEAD_MAX_MS,
        LOOKAHEAD_MAX_MS,
        Unit::Ms,
    )
    .help("Shorter: punchier attack, more grit"),
    ParamInfo::choice("dither_shape", "Noise shaping", "Shaping", DITHER_SHAPES, 0)
        .help("Shaped dither's curve, 16 and 24 bit"),
    pct("punch", "Punch", "Punch", 0.0).help("Lifts the attack of each hit (0: off)"),
    ParamInfo::choice("punch_speed", "Punch speed", "Speed", PUNCH_SPEEDS, 1)
        .help("How long the lifted attack lasts"),
];

const fn band_thr(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, "Thr", 0.0, 12.0, 0.0, Unit::Db)
        .auto_at_min()
        .help("Peaks over the band's level it holds")
}

const fn band_ratio(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, "Ratio", 1.0, 8.0, 1.0, Unit::None)
        .skewed(0.6)
        .auto_at_min()
        .help("How firmly it holds them (Auto: Amount)")
}

const fn band_attack(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, "Attack", 0.5, 100.0, 0.5, Unit::Ms)
        .skewed(0.4)
        .auto_at_min()
        .help("How fast it reacts (Auto: per band)")
}

const fn band_release(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, "Release", 20.0, 2000.0, 20.0, Unit::Ms)
        .skewed(0.4)
        .auto_at_min()
        .help("How fast it lets go (Auto: per band)")
}

const fn band_gain(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, "Gain", -12.0, 12.0, 0.0, Unit::Db)
        .help("The band's level after it")
}

// The platforms' levels and rules: `deliver::STREAMING`.

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// The value of `key` (for tests and the project file).
pub fn index(key: &str) -> Option<usize> {
    niruaudio::param::find(&PARAMS, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_symbols() {
        for (i, p) in PARAMS.iter().enumerate() {
            assert!(
                p.key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{}",
                p.key
            );
            assert_eq!(index(p.key), Some(i), "{}", p.key);
            assert!(!p.help.is_empty(), "{} has help", p.key);
            assert!(p.help.len() <= 44, "{} help too long", p.key);
            assert!(p.short.len() <= 8, "{} short name", p.key);
            assert!(p.default >= p.min && p.default <= p.max, "{}", p.key);
        }
    }

    #[test]
    fn the_table_is_append_only() {
        // Ids that shipped can never move. (Update this list only by
        // appending when parameters are added.)
        let keys: Vec<&str> = PARAMS.iter().map(|p| p.key).collect();
        let first = [
            "loudness", "weight", "warmth", "air", "glue", "width", "clarity", "tape",
        ];
        assert_eq!(&keys[..8], &first);
        assert_eq!(keys[LEVEL_MATCH], "level_match");
        assert_eq!(keys[EQ_ON], "eq_on");
        assert_eq!(keys[LIMITER_ON], "limiter_on");
        assert_eq!(keys[MB_BANDS[2] + B_GAIN], "mb_high_gain");
        assert_eq!(keys[MS_SIDE + M_HIGH], "side_high");
        assert_eq!(keys[DEESS_MODE], "deess_mode");
        assert_eq!(keys[DITHER_SHAPE], "dither_shape");
        assert_eq!(keys[PUNCH_SPEED], "punch_speed");
        assert_eq!(keys.len(), COUNT);
    }
}
