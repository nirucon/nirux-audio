//! The parameter table: thirteen global rows, then eleven rows for each
//! of the twelve voices (`voice_param`), then the rows appended in 0.5:
//! Song mode and a Solo per voice (`solo_param`). Append only once
//! released.
use niruaudio::param::{ParamInfo, Unit};

pub const PATTERN: usize = 0;
pub const PLAY: usize = 1;
pub const SWING: usize = 2;
pub const VELOCITY: usize = 3;
pub const ACCENT: usize = 4;
pub const DRIVE: usize = 5;
pub const TAPE: usize = 6;
pub const GLUE: usize = 7;
pub const ROOM: usize = 8;
pub const ROOM_DECAY: usize = 9;
pub const ROOM_DARK: usize = 10;
pub const OUTPUT: usize = 11;
pub const HUMANIZE: usize = 12;
pub const GLOBALS: usize = 13;

/// The fields of a voice, in table order.
pub const F_TYPE: usize = 0;
pub const F_TUNE: usize = 1;
pub const F_DECAY: usize = 2;
pub const F_TONE: usize = 3;
pub const F_SNAP: usize = 4;
pub const F_DRIVE: usize = 5;
pub const F_LEVEL: usize = 6;
pub const F_PAN: usize = 7;
pub const F_ROOM: usize = 8;
pub const F_OUT: usize = 9;
pub const F_MUTE: usize = 10;
pub const FIELDS: usize = 11;

pub const VOICES: usize = 12;
/// The rows of 0.3 and 0.4.
pub const OLD_COUNT: usize = GLOBALS + VOICES * FIELDS;
/// Song mode: play the pattern chain (appended in 0.5).
pub const SONG: usize = OLD_COUNT;
/// The first Solo row (appended in 0.5), one per voice.
pub const SOLO0: usize = SONG + 1;
pub const COUNT: usize = SOLO0 + VOICES;

/// The Solo parameter of voice `v`.
pub const fn solo_param(v: usize) -> usize {
    SOLO0 + v
}

/// The parameter index of field `f` of voice `v`.
pub const fn voice_param(v: usize, f: usize) -> usize {
    GLOBALS + v * FIELDS + f
}

pub const KICK: usize = 0;
pub const WAR: usize = 1;
pub const SNARE: usize = 2;
pub const CLAP: usize = 3;
pub const TOM_LO: usize = 4;
pub const TOM_HI: usize = 5;
pub const FRAME: usize = 6;
pub const HAT_C: usize = 7;
pub const HAT_O: usize = 8;
pub const METAL: usize = 9;
pub const CHAIN: usize = 10;
pub const GONG: usize = 11;

/// Names as the editor shows them.
pub const VOICE_NAMES: [&str; VOICES] = [
    "Kick",
    "War Drum",
    "Snare",
    "Clap",
    "Tom Low",
    "Tom High",
    "Frame Drum",
    "Hat Closed",
    "Hat Open",
    "Metal",
    "Chain",
    "Gong",
];

/// What the Snap knob does on each voice.
pub const SNAP_NAMES: [&str; VOICES] = [
    "Click", "Mallet", "Snares", "Spread", "Sweep", "Sweep", "Slap", "Ring", "Ring", "Strike",
    "Density", "Swell",
];

pub const OUTPUTS: &[&str] = &[
    "Main", "Kick", "Snare", "Toms", "Hats", "Metal", "Perc", "Low",
];
/// The extra stereo outputs (`Plugin::aux_outputs`), Out choices 1 to 7.
pub const AUX: &[&str] = &["Kick", "Snare", "Toms", "Hats", "Metal", "Perc", "Low"];

pub const PATTERNS: &[&str] = &["A", "B", "C", "D", "E", "F", "G", "H"];
pub const PLAY_MODES: &[&str] = &["Host", "Free", "Off"];

const T_KICK: &[&str] = &[
    "Boom", "Punch", "Thud", "Tape", "Steel", "Rumble", "Doom", "Layer",
];
const T_WAR: &[&str] = &[
    "Taiko", "Timpani", "Earth", "Odaiko", "Thunder", "Ensemble", "Cassa", "Kettle",
];
const T_SNARE: &[&str] = &[
    "Natural", "Gated", "Machine", "Plate", "Dusty", "Foundry", "Gothic", "Doom", "Cannon",
];
const T_CLAP: &[&str] = &["Clap", "Whip", "Crack", "Steam", "Slam"];
const T_TOM: &[&str] = &[
    "Analog", "Skin", "Log", "Synth", "Slit", "Huge", "Floor", "Kettle",
];
const T_FRAME: &[&str] = &["Bass", "Slap", "Bendir", "Bodhran"];
const T_HAT: &[&str] = &["Metal", "Machine", "Rust", "Dust", "Grit"];
const T_METAL: &[&str] = &["Anvil", "Pipe", "Sheet", "Stone", "Scrape", "Hammer"];
const T_CHAIN: &[&str] = &["Chain", "Bones", "Shaker", "Antler", "Brush", "Heavy"];
const T_GONG: &[&str] = &["Gong", "Bell", "Bowl", "Roll", "Temple", "Crash", "Impact"];

// Type lists are append only: kits and projects store the index (and
// presets the name), so a new type goes at the end of its list.

/// The type names of each voice.
pub const TYPES: [&[&str]; VOICES] = [
    T_KICK, T_WAR, T_SNARE, T_CLAP, T_TOM, T_TOM, T_FRAME, T_HAT, T_HAT, T_METAL, T_CHAIN, T_GONG,
];

macro_rules! table {
    ([$($g:expr),* $(,)?] [$($tail:expr),* $(,)?]
     $( ($key:literal, $name:literal, $short:literal, $snap:literal, $snap_help:literal, $types:expr) ),* $(,)?) => {
        [ $($g,)* $(
            ParamInfo::choice(concat!($key, "_type"), concat!($name, " Type"), concat!($short, " Type"), $types, 0)
                .help(concat!("Sound of the ", $name)),
            ParamInfo::float(concat!($key, "_tune"), concat!($name, " Tune"), concat!($short, " Tune"), -24.0, 24.0, 0.0, Unit::Signed)
                .help("Pitch in semitones"),
            ParamInfo::float(concat!($key, "_decay"), concat!($name, " Decay"), concat!($short, " Dec"), 0.0, 100.0, 50.0, Unit::Percent)
                .help("Shorter or longer ring"),
            ParamInfo::float(concat!($key, "_tone"), concat!($name, " Tone"), concat!($short, " Tone"), 0.0, 100.0, 50.0, Unit::Percent)
                .help("Darker below noon, brighter above"),
            ParamInfo::float(concat!($key, "_snap"), concat!($name, " ", $snap), concat!($short, " Snap"), 0.0, 100.0, 50.0, Unit::Percent)
                .help($snap_help),
            ParamInfo::float(concat!($key, "_drive"), concat!($name, " Drive"), concat!($short, " Drv"), 0.0, 100.0, 0.0, Unit::Percent)
                .help("Saturation of this voice"),
            ParamInfo::float(concat!($key, "_level"), concat!($name, " Level"), concat!($short, " Lvl"), -48.0, 6.0, 0.0, Unit::Db).off_at_min()
                .help("Volume of this voice"),
            ParamInfo::float(concat!($key, "_pan"), concat!($name, " Pan"), concat!($short, " Pan"), -100.0, 100.0, 0.0, Unit::Signed)
                .help("Left or right in the stereo mix"),
            ParamInfo::float(concat!($key, "_room"), concat!($name, " Room"), concat!($short, " Room"), 0.0, 100.0, 20.0, Unit::Percent)
                .help("Send to the room (main output only)"),
            ParamInfo::choice(concat!($key, "_out"), concat!($name, " Output"), concat!($short, " Out"), OUTPUTS, 0)
                .help("Main mix or an extra output"),
            ParamInfo::toggle(concat!($key, "_mute"), concat!($name, " Mute"), concat!($short, " Mute"), false)
                .help("Silence this voice"),
        )* $($tail,)* $(
            ParamInfo::toggle(concat!($key, "_solo"), concat!($name, " Solo"), concat!($short, " Solo"), false)
                .help("Hear only the soloed voices"),
        )* ]
    };
}

pub static PARAMS: [ParamInfo; COUNT] = table!(
    [
        // Pattern, Play mode, Swing, Humanize and Song mode belong to the
        // patterns, not the sound: choosing a kit leaves them (`keep`).
        ParamInfo::choice("pattern", "Pattern", "Pattern", PATTERNS, 0)
            .help("The pattern that plays and is edited")
            .keep(),
        ParamInfo::choice("play", "Play mode", "Play", PLAY_MODES, 0)
            .help("Follow the host, run free or MIDI only")
            .keep(),
        ParamInfo::float("swing", "Swing", "Swing", 0.0, 100.0, 0.0, Unit::Percent)
            .help("Delays every second step")
            .keep(),
        ParamInfo::float(
            "velocity",
            "Velocity",
            "Velocity",
            0.0,
            100.0,
            70.0,
            Unit::Percent
        )
        .help("How much velocity changes the level"),
        ParamInfo::float(
            "accent",
            "Accent",
            "Accent",
            0.0,
            100.0,
            50.0,
            Unit::Percent
        )
        .help("Extra level and bite of accents"),
        ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent)
            .help("Saturation of the main mix"),
        ParamInfo::float("tape", "Tape", "Tape", 0.0, 100.0, 20.0, Unit::Percent)
            .help("Tape warmth on the main mix"),
        ParamInfo::float("glue", "Glue", "Glue", 0.0, 100.0, 20.0, Unit::Percent)
            .help("Bus compression of the main mix"),
        ParamInfo::float("room", "Room", "Room", 0.0, 100.0, 50.0, Unit::Percent)
            .help("Level of the room return"),
        ParamInfo::float(
            "room_decay",
            "Room decay",
            "Decay",
            300.0,
            12000.0,
            2500.0,
            Unit::Ms
        )
        .skewed(0.5)
        .help("How long the room rings"),
        ParamInfo::float(
            "room_dark",
            "Room darkness",
            "Dark",
            0.0,
            100.0,
            50.0,
            Unit::Percent
        )
        .help("Damping of the room's high end"),
        ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db)
            .help("Level of the main output"),
        ParamInfo::float(
            "humanize",
            "Humanize",
            "Human",
            0.0,
            100.0,
            0.0,
            Unit::Percent
        )
        .help("Random timing and velocity")
        .keep(),
    ][ParamInfo::toggle("song", "Song mode", "Song", false)
        .help("Play the pattern chain (SONG view)")
        .keep()]("kick", "Kick", "BD", "Click", "The beater click", T_KICK),
    ("war", "War Drum", "WD", "Mallet", "Mallet hardness", T_WAR),
    (
        "snare",
        "Snare",
        "SD",
        "Snares",
        "Amount of snare wires",
        T_SNARE
    ),
    (
        "clap",
        "Clap",
        "CP",
        "Spread",
        "Spread of the hand claps",
        T_CLAP
    ),
    (
        "tom_low",
        "Tom Low",
        "LT",
        "Sweep",
        "Depth of the pitch sweep",
        T_TOM
    ),
    (
        "tom_high",
        "Tom High",
        "HT",
        "Sweep",
        "Depth of the pitch sweep",
        T_TOM
    ),
    (
        "frame",
        "Frame Drum",
        "FD",
        "Slap",
        "Hand slap (Bodhran: the bend)",
        T_FRAME
    ),
    (
        "hat_closed",
        "Hat Closed",
        "CH",
        "Ring",
        "Metallic ring",
        T_HAT
    ),
    ("hat_open", "Hat Open", "OH", "Ring", "Metallic ring", T_HAT),
    (
        "metal",
        "Metal",
        "MT",
        "Strike",
        "Strike hardness (Scrape: drag)",
        T_METAL
    ),
    (
        "chain",
        "Chain",
        "CN",
        "Density",
        "Density (Brush: swirl speed)",
        T_CHAIN
    ),
    (
        "gong",
        "Gong",
        "GG",
        "Swell",
        "Swell of the upper modes",
        T_GONG
    ),
);

/// The extra output each voice belongs to by its nature (for NOTES and
/// the editor's hint; the Out parameter defaults to Main).
pub const NATURAL_OUT: [usize; VOICES] = [1, 7, 2, 2, 3, 3, 6, 4, 4, 5, 6, 7];
