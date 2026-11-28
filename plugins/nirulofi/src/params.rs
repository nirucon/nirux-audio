//! NIRULOFI's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const MEDIUM: usize = 0;
pub const AGE: usize = 1;
pub const DRIFT: usize = 2;
pub const BAND: usize = 3;
pub const SPEAKER: usize = 4;
pub const DRIVE: usize = 5;
pub const RATTLE: usize = 6;
pub const SIZE: usize = 7;
pub const BITS: usize = 8;
pub const RATE: usize = 9;
pub const AA: usize = 10;
pub const DROPOUT: usize = 11;
pub const STUTTER: usize = 12;
pub const STRETCH: usize = 13;
pub const GRID: usize = 14;
pub const SEED: usize = 15;
pub const AMOUNT: usize = 16;
pub const NOISE: usize = 17;
pub const MIX: usize = 18;
pub const OUTPUT: usize = 19;
pub const NOISE_MODE: usize = 20;

pub const COUNT: usize = 21;

/// Noise modes: the bed plays all the time, or follows the input (it
/// fades out after the input goes quiet and comes back with it).
pub const NM_ALWAYS: usize = 0;
pub const NM_FOLLOW: usize = 1;
pub const NOISE_MODES: &[&str] = &["Always", "Follow"];

/// Media (what carries the sound).
pub const M_OFF: usize = 0;
pub const M_VINYL: usize = 1;
pub const M_SHELLAC: usize = 2;
pub const M_AM: usize = 3;
pub const M_SHORTWAVE: usize = 4;
pub const M_CODEC: usize = 5;
pub const M_FILM: usize = 6;
pub const M_VHS: usize = 7;
pub const MEDIA: &[&str] = &[
    "Off",
    "Vinyl",
    "Shellac",
    "AM Radio",
    "Shortwave",
    "Codec",
    "Film",
    "VHS",
];

/// Devices (what plays it back).
pub const S_OFF: usize = 0;
pub const S_POCKET: usize = 1;
pub const S_PHONE: usize = 2;
pub const S_INTERCOM: usize = 3;
pub const S_MEGAPHONE: usize = 4;
pub const S_WALKIE: usize = 5;
pub const S_TV: usize = 6;
pub const S_CABINET: usize = 7;
pub const SPEAKERS: &[&str] = &[
    "Off",
    "Pocket",
    "Phone",
    "Intercom",
    "Megaphone",
    "Walkie",
    "TV",
    "Cabinet",
];

/// Sampler bit depths (Off is a clean 24 bits).
pub const BIT_NAMES: &[&str] = &["Off", "16", "14", "12", "10", "8", "6", "5", "4", "3", "2"];
pub const BIT_DEPTHS: [f32; 11] = [24.0, 16.0, 14.0, 12.0, 10.0, 8.0, 6.0, 5.0, 4.0, 3.0, 2.0];

/// Anti-alias filters around the sampler.
pub const AA_NONE: usize = 0;
pub const AA_VINTAGE: usize = 1;
pub const AA_CLEAN: usize = 2;
pub const AA_NAMES: &[&str] = &["None", "Vintage", "Clean"];

/// The glitch grid: free, or note lengths in quarter notes.
pub const GRID_FREE: usize = 0;
pub const GRIDS: &[&str] = &["Free", "1/2", "1/4", "1/8", "1/16", "1/8T", "1/16T"];
pub const GRID_BEATS: [f64; 7] = [0.0, 2.0, 1.0, 0.5, 0.25, 1.0 / 3.0, 1.0 / 6.0];

pub const SEEDS: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17",
    "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
];

/// The Rate value that means "no sample rate reduction".
pub const RATE_OFF: f32 = 48000.0;

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("medium", "Medium", "Medium", MEDIA, M_VINYL).help("What carries the sound"),
    ParamInfo::float("age", "Age", "Age", 0.0, 100.0, 30.0, Unit::Percent)
        .help("Wear: dull top, crackle, drops, fades"),
    ParamInfo::float("drift", "Drift", "Drift", 0.0, 100.0, 25.0, Unit::Percent)
        .help("Wow, warp, tuning drift and flutter"),
    ParamInfo::float("band", "Band", "Band", -100.0, 100.0, 0.0, Unit::Signed)
        .help("Narrows or widens the medium's band"),
    ParamInfo::choice("speaker", "Speaker", "Speaker", SPEAKERS, S_OFF)
        .help("The device the sound comes out of"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent)
        .help("Overdrive of the device's little amp"),
    ParamInfo::float("rattle", "Rattle", "Rattle", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Loose cone buzz on loud low notes"),
    ParamInfo::float("size", "Size", "Size", -100.0, 100.0, 0.0, Unit::Signed)
        .help("A smaller or a larger speaker"),
    ParamInfo::choice("bits", "Bits", "Bits", BIT_NAMES, 0).help("Sampler bit depth, no dither"),
    ParamInfo::float("rate", "Rate", "Rate", 1000.0, RATE_OFF, RATE_OFF, Unit::Hz)
        .skewed(0.35)
        .off_at_max()
        .help("Sampler rate: held samples alias"),
    ParamInfo::choice("aa", "Anti-alias", "AA", AA_NAMES, AA_VINTAGE)
        .help("Filters around the sampler"),
    ParamInfo::float(
        "dropout",
        "Dropout",
        "Dropout",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Random gaps in the sound"),
    ParamInfo::float(
        "stutter",
        "Stutter",
        "Stutter",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Repeats a slice like a skipping disc"),
    ParamInfo::float(
        "stretch",
        "Stretch",
        "Stretch",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Drags slower and lower, then lets go"),
    ParamInfo::choice("grid", "Grid", "Grid", GRIDS, GRID_FREE)
        .help("Glitches free or on the song's grid"),
    ParamInfo::choice("seed", "Seed", "Seed", SEEDS, 0).help("Which glitch pattern (repeatable)"),
    ParamInfo::float(
        "amount",
        "Amount",
        "Amount",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("From clean to the full setting"),
    ParamInfo::float("noise", "Noise", "Noise", -40.0, 20.0, 0.0, Unit::Db)
        .off_at_min()
        .help("Level of the medium's own noise"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Dry and lo-fi blend"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::choice(
        "noise_mode",
        "Noise Mode",
        "NoiseMod",
        NOISE_MODES,
        NM_FOLLOW,
    )
    .help("Follow: the noise stops with the input"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
