//! NIRUREF's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const LISTEN: usize = 0;
pub const SLOT: usize = 1;
pub const MATCH: usize = 2;
pub const TARGET: usize = 3;
pub const REF_TRIM: usize = 4;
pub const FADE: usize = 5;
pub const SYNC: usize = 6;
pub const OFFSET: usize = 7;
pub const LOOP: usize = 8;
pub const MONO: usize = 9;
pub const RESOLUTION: usize = 10;
pub const AVERAGE: usize = 11;
pub const COMPARE: usize = 12;
pub const GUIDANCE: usize = 13;

pub const COUNT: usize = 14;

pub const LISTENS: &[&str] = &["Mix", "Reference"];
pub const SLOTS: &[&str] = &["Ref 1", "Ref 2", "Ref 3", "Ref 4"];
/// Loudness matching.
pub const MATCH_OFF: usize = 0;
pub const MATCH_SHORT: usize = 1;
pub const MATCH_INTEGRATED: usize = 2;
pub const MATCH_TARGET: usize = 3;
pub const MATCHES: &[&str] = &["Off", "Short", "Integr.", "Target"];
/// Playback of the reference.
pub const SYNC_SONG: usize = 0;
pub const SYNC_FREE: usize = 1;
pub const SYNCS: &[&str] = &["Song", "Free"];
/// Spectrum smoothing in the display, in octaves.
pub const RESOLUTIONS: &[&str] = &["1/6 oct", "1/3 oct", "1 oct"];
/// Averaging of the spectrum, width and crest.
pub const AVG_FAST: usize = 0;
pub const AVG_SLOW: usize = 1;
pub const AVG_SONG: usize = 2;
pub const AVERAGES: &[&str] = &["Fast", "Slow", "Song"];
/// What the mix is compared with: the whole reference file or the part
/// of it playing now.
pub const COMPARE_FILE: usize = 0;
pub const COMPARE_LIVE: usize = 1;
pub const COMPARES: &[&str] = &["Whole ref", "As played"];
/// How large a difference must be before the guidance mentions it.
pub const GUIDANCES: &[&str] = &["Strict", "Normal", "Relaxed"];

/// The longest offset and loop (ms).
pub const MAX_MS: f32 = 1_200_000.0;

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("listen", "Listen", "Listen", LISTENS, 0)
        .help("Hear your mix or the reference"),
    ParamInfo::choice("slot", "Reference Slot", "Slot", SLOTS, 0)
        .keep()
        .help("Which of the four references plays"),
    ParamInfo::choice(
        "match",
        "Loudness Match",
        "Match",
        MATCHES,
        MATCH_INTEGRATED,
    )
    .help("How the reference level is matched"),
    ParamInfo::float("target", "Target", "Target", -30.0, -6.0, -14.0, Unit::Lufs)
        .help("Target mode: both play at this level"),
    ParamInfo::float(
        "ref_trim",
        "Reference Trim",
        "Trim",
        -12.0,
        12.0,
        0.0,
        Unit::Db,
    )
    .help("Extra level on the reference"),
    ParamInfo::float("fade", "Crossfade", "Fade", 5.0, 500.0, 30.0, Unit::Ms)
        .skewed(0.5)
        .help("Crossfade time between mix and ref"),
    ParamInfo::choice("sync", "Playback", "Play", SYNCS, SYNC_SONG)
        .help("Follow the song position or run free"),
    ParamInfo::float("offset", "Start", "Start", 0.0, MAX_MS, 0.0, Unit::Ms)
        .skewed(0.3)
        .keep()
        .help("Where in the reference to start"),
    ParamInfo::float("loop", "Loop Length", "Loop", 0.0, MAX_MS, 0.0, Unit::Ms)
        .skewed(0.3)
        .off_at_min()
        .keep()
        .help("Loop this much of the reference"),
    ParamInfo::toggle("mono", "Mono Check", "Mono", false).help("Hear mix and reference in mono"),
    ParamInfo::choice("resolution", "Resolution", "Res", RESOLUTIONS, 1)
        .help("Smoothing of the spectrum display"),
    ParamInfo::choice("average", "Averaging", "Average", AVERAGES, AVG_SLOW)
        .help("Spectrum and width: fast, slow, song"),
    ParamInfo::choice("compare", "Compare With", "Compare", COMPARES, COMPARE_FILE)
        .help("The whole reference or the part playing"),
    ParamInfo::choice("guidance", "Guidance", "Guide", GUIDANCES, 1)
        .help("How big a difference the hints report"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
