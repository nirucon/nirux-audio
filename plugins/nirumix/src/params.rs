//! NIRUMIX's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const ROLE: usize = 0;
pub const PRIORITY: usize = 1;
pub const GENRE: usize = 2;
pub const VIEW: usize = 3;
pub const TRIM: usize = 4;
pub const HPF: usize = 5;
pub const EQ1_FREQ: usize = 6;
pub const EQ1_GAIN: usize = 7;
pub const EQ1_Q: usize = 8;
pub const EQ2_FREQ: usize = 9;
pub const EQ2_GAIN: usize = 10;
pub const EQ2_Q: usize = 11;
pub const EQ3_FREQ: usize = 12;
pub const EQ3_GAIN: usize = 13;
pub const EQ3_Q: usize = 14;
pub const EQ4_FREQ: usize = 15;
pub const EQ4_GAIN: usize = 16;
pub const EQ4_Q: usize = 17;
pub const EQ1_SHELF: usize = 18;
pub const EQ4_SHELF: usize = 19;
pub const WIDTH: usize = 20;
pub const MONO_BASS: usize = 21;
pub const UNMASK: usize = 22;
pub const UNMASK_FREQ: usize = 23;
pub const UNMASK_Q: usize = 24;
pub const FIXES: usize = 25;

pub const N_PARAMS: usize = 26;

/// The (frequency, gain, Q) parameters of EQ band `b` (0..4).
pub const fn eq_params(b: usize) -> (usize, usize, usize) {
    let f = EQ1_FREQ + 3 * b;
    (f, f + 1, f + 2)
}

/// Default band frequencies (also where a free band is preferred).
pub const EQ_DEFAULT_HZ: [f32; 4] = [100.0, 400.0, 2000.0, 8000.0];

pub const ROLES: &[&str] = &[
    "Kick",
    "Snare",
    "Drums bus",
    "Bass",
    "Guitar",
    "Vocal lead",
    "Backing vocal",
    "Synth/Keys",
    "Pad/Drone",
    "FX/Ambience",
    "Percussion",
    "Master",
    "Other",
];

pub mod role {
    pub const KICK: usize = 0;
    pub const SNARE: usize = 1;
    pub const DRUM_BUS: usize = 2;
    pub const BASS: usize = 3;
    pub const GUITAR: usize = 4;
    pub const VOCAL: usize = 5;
    pub const BACKING: usize = 6;
    pub const SYNTH: usize = 7;
    pub const PAD: usize = 8;
    pub const FX: usize = 9;
    pub const PERC: usize = 10;
    pub const MASTER: usize = 11;
    pub const OTHER: usize = 12;
}

pub const PRIORITIES: &[&str] = &["1", "2", "3", "4", "5"];

pub const GENRES: &[&str] = &[
    "Doom/Sludge",
    "Death industrial",
    "Dark ambient",
    "Goth rock",
    "Black metal",
    "Folk/Pagan",
    "Rock/Pop",
    // Added in 0.6 (append only).
    "Lofi noir",
    "Retro dark",
    "Pagan/Martial",
];

pub const VIEWS: &[&str] = &["Spectrum", "Masking", "Balance", "Advice"];

pub mod view {
    pub const SPECTRUM: usize = 0;
    pub const MASKING: usize = 1;
    pub const BALANCE: usize = 2;
    pub const ADVICE: usize = 3;
}

const fn freq(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 20.0, 20000.0, d, Unit::Hz).skewed(0.3)
}

const fn gain(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, -15.0, 15.0, 0.0, Unit::Db)
}

const fn q(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.3, 8.0, 1.0, Unit::None).skewed(0.5)
}

const fn gui_only(mut p: ParamInfo) -> ParamInfo {
    p.automatable = false;
    p
}

pub static PARAMS: [ParamInfo; N_PARAMS] = [
    ParamInfo::choice("role", "Role", "Role", ROLES, role::OTHER)
        .help("What this track is, for the advice"),
    ParamInfo::choice("priority", "Priority", "Priority", PRIORITIES, 2)
        .help("How much it must be heard, 5 is most"),
    ParamInfo::choice("genre", "Genre", "Genre", GENRES, 0)
        .keep()
        .help("Genre for the balance targets"),
    gui_only(ParamInfo::choice("view", "View", "View", VIEWS, 0))
        .help("What the big display shows"),
    ParamInfo::float("trim", "Trim", "Trim", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level of this track for balance"),
    ParamInfo::float("hpf", "High-pass", "HPF", 20.0, 1000.0, 20.0, Unit::Hz)
        .skewed(0.4)
        .off_at_min()
        .help("Removes rumble below this"),
    freq("eq1_freq", "EQ 1 Frequency", "EQ1 Hz", 100.0).help("Centre of EQ band 1"),
    gain("eq1_gain", "EQ 1 Gain", "EQ1 dB").help("Boost or cut of EQ band 1"),
    q("eq1_q", "EQ 1 Q", "EQ1 Q").help("Width of band 1, high is narrow"),
    freq("eq2_freq", "EQ 2 Frequency", "EQ2 Hz", 400.0).help("Centre of EQ band 2"),
    gain("eq2_gain", "EQ 2 Gain", "EQ2 dB").help("Boost or cut of EQ band 2"),
    q("eq2_q", "EQ 2 Q", "EQ2 Q").help("Width of band 2, high is narrow"),
    freq("eq3_freq", "EQ 3 Frequency", "EQ3 Hz", 2000.0).help("Centre of EQ band 3"),
    gain("eq3_gain", "EQ 3 Gain", "EQ3 dB").help("Boost or cut of EQ band 3"),
    q("eq3_q", "EQ 3 Q", "EQ3 Q").help("Width of band 3, high is narrow"),
    freq("eq4_freq", "EQ 4 Frequency", "EQ4 Hz", 8000.0).help("Centre of EQ band 4"),
    gain("eq4_gain", "EQ 4 Gain", "EQ4 dB").help("Boost or cut of EQ band 4"),
    q("eq4_q", "EQ 4 Q", "EQ4 Q").help("Width of band 4, high is narrow"),
    ParamInfo::toggle("eq1_shelf", "EQ 1 Low Shelf", "EQ1 Shlf", false)
        .help("Band 1 as a low shelf"),
    ParamInfo::toggle("eq4_shelf", "EQ 4 High Shelf", "EQ4 Shlf", false)
        .help("Band 4 as a high shelf"),
    ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
        .help("Narrower or wider stereo image"),
    ParamInfo::float(
        "mono_bass",
        "Mono Bass",
        "Mono",
        20.0,
        400.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.6)
    .off_at_min()
    .help("Lows below this go mono"),
    ParamInfo::float("unmask", "Unmask Depth", "Unmask", 0.0, 12.0, 0.0, Unit::Db)
        .off_at_min()
        .help("Ducks this when a key track plays"),
    ParamInfo::float(
        "unmask_freq",
        "Unmask Frequency",
        "Unm Hz",
        30.0,
        12000.0,
        1000.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("Where the Unmask dip sits"),
    ParamInfo::float("unmask_q", "Unmask Q", "Unm Q", 0.5, 4.0, 1.2, Unit::None)
        .skewed(0.6)
        .help("Width of the Unmask dip"),
    ParamInfo::toggle("fixes", "Fixes", "Fixes", true).help("Off: compare without the fixes"),
];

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
