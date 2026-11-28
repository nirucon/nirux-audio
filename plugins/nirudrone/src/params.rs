//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
use niruaudio::param::{ParamInfo, Unit};

pub const SPECTRA: [&str; 5] = ["Harmonic", "Hollow", "Organum", "Stretched", "Choir"];
pub const SUB_OCTAVES: [&str; 2] = ["-1", "-2"];
pub const METALS: [&str; 4] = ["Bowl", "Bell", "Plate", "Rust"];
pub const EVENT_KINDS: [&str; 4] = ["Mixed", "Hits", "Chimes", "Swells"];
pub const SYNCS: [&str; 6] = ["Free", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars"];
/// Bars per tide cycle for each `SYNCS` entry (0 = free).
pub const SYNC_BARS: [f64; 6] = [0.0, 1.0, 2.0, 4.0, 8.0, 16.0];
pub const OCTAVES: [&str; 4] = ["-2", "-1", "0", "+1"];
/// Seeds 1 to 256 (a choice, so hosts step through whole numbers).
pub const SEEDS: [&str; 256] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17",
    "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33",
    "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49",
    "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63", "64", "65",
    "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79", "80", "81",
    "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95", "96", "97",
    "98", "99", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111",
    "112", "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124",
    "125", "126", "127", "128", "129", "130", "131", "132", "133", "134", "135", "136", "137",
    "138", "139", "140", "141", "142", "143", "144", "145", "146", "147", "148", "149", "150",
    "151", "152", "153", "154", "155", "156", "157", "158", "159", "160", "161", "162", "163",
    "164", "165", "166", "167", "168", "169", "170", "171", "172", "173", "174", "175", "176",
    "177", "178", "179", "180", "181", "182", "183", "184", "185", "186", "187", "188", "189",
    "190", "191", "192", "193", "194", "195", "196", "197", "198", "199", "200", "201", "202",
    "203", "204", "205", "206", "207", "208", "209", "210", "211", "212", "213", "214", "215",
    "216", "217", "218", "219", "220", "221", "222", "223", "224", "225", "226", "227", "228",
    "229", "230", "231", "232", "233", "234", "235", "236", "237", "238", "239", "240", "241",
    "242", "243", "244", "245", "246", "247", "248", "249", "250", "251", "252", "253", "254",
    "255", "256",
];

pub const EVOLUTION: usize = 0;
pub const DARKNESS: usize = 1;
pub const DENSITY: usize = 2;
pub const MOTION: usize = 3;
pub const WIDTH: usize = 4;
pub const SEED: usize = 5;
pub const SYNC: usize = 6;
pub const ATTACK: usize = 7;
pub const RELEASE: usize = 8;
pub const OCTAVE: usize = 9;
pub const HOLD: usize = 10;
pub const HARMONIC: usize = 11;
pub const SPECTRUM: usize = 12;
pub const SUB: usize = 13;
pub const SUB_OCT: usize = 14;
pub const AIR: usize = 15;
pub const AIR_TUNE: usize = 16;
pub const METAL: usize = 17;
pub const METAL_KIND: usize = 18;
pub const EVENTS: usize = 19;
pub const EVENT_KIND: usize = 20;
pub const EVENT_RATE: usize = 21;
pub const CUTOFF: usize = 22;
pub const RESONANCE: usize = 23;
pub const DRIVE: usize = 24;
pub const AGE: usize = 25;
pub const SPACE: usize = 26;
pub const SIZE: usize = 27;
pub const DECAY: usize = 28;
pub const OUTPUT: usize = 29;

pub const COUNT: usize = 30;

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    pct("evolution", "Evolution", "Evolve", 50.0).help("How much and how fast it changes"),
    pct("darkness", "Darkness", "Dark", 55.0).help("Darker and warmer to the right"),
    pct("density", "Density", "Density", 50.0).help("Partials, modes and air bands in play"),
    pct("motion", "Motion", "Motion", 35.0).help("Beating, drift and shimmer"),
    ParamInfo::float("width", "Width", "Width", 0.0, 150.0, 100.0, Unit::Percent)
        .help("Stereo width"),
    ParamInfo::choice("seed", "Seed", "Seed", &SEEDS, 0).help("Same seed, same life on every play"),
    ParamInfo::choice("sync", "Tide Sync", "Sync", &SYNCS, 0)
        .help("Slow tide: free or a number of bars"),
    ParamInfo::float(
        "attack",
        "Attack",
        "Attack",
        10.0,
        30000.0,
        3000.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Fade-in time of a note"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        50.0,
        60000.0,
        8000.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Fade-out time after the key is lifted"),
    ParamInfo::choice("octave", "Octave", "Octave", &OCTAVES, 2)
        .help("Play octaves lower or higher"),
    ParamInfo::toggle("hold", "Hold", "Hold", false).help("Latch: keep sounding without keys"),
    pct("harmonic", "Harmonic Level", "Harmon", 80.0).help("Level of the breathing overtones"),
    ParamInfo::choice("spectrum", "Spectrum", "Spectrum", &SPECTRA, 0)
        .help("Which overtones the notes have"),
    pct("sub", "Sub Level", "Sub", 35.0).help("Sub tone under the lowest note"),
    ParamInfo::choice("sub_oct", "Sub Octave", "Sub Oct", &SUB_OCTAVES, 0)
        .help("Sub one or two octaves down"),
    pct("air", "Air Level", "Air", 25.0).help("Wind, breath and rumble"),
    pct("air_tune", "Air Tuning", "Tuned", 50.0).help("Free wind or air tuned to the notes"),
    pct("metal", "Metal Level", "Metal", 20.0).help("Bowed metal resonances"),
    ParamInfo::choice("metal_kind", "Metal Kind", "Metal K", &METALS, 0)
        .help("Bowl, bell, plate or rusted scrap"),
    pct("events", "Events Level", "Events", 0.0)
        .off_at_min()
        .help("Rare distant hits, chimes and swells"),
    ParamInfo::choice("event_kind", "Event Kind", "Ev Kind", &EVENT_KINDS, 0)
        .help("Which events may happen"),
    ParamInfo::float(
        "event_rate",
        "Event Spacing",
        "Spacing",
        2000.0,
        120000.0,
        20000.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Average time between events"),
    ParamInfo::float(
        "cutoff",
        "Cutoff",
        "Cutoff",
        80.0,
        18000.0,
        9000.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Low-pass filter on the drone"),
    pct("resonance", "Resonance", "Reso", 10.0).help("Filter resonance"),
    pct("drive", "Drive", "Drive", 10.0).help("Warm tape saturation"),
    pct("age", "Tape Age", "Age", 0.0).help("Worn tape: dull top, hiss, wow"),
    pct("space", "Space", "Space", 45.0).help("Level of the drone's own reverb"),
    pct("size", "Space Size", "Size", 75.0).help("Size of the space"),
    ParamInfo::float(
        "decay",
        "Space Decay",
        "Decay",
        1000.0,
        30000.0,
        10000.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Reverb decay time"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
];
