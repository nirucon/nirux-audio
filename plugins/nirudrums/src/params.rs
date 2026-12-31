//! The parameter table: fifteen global rows, then six rows for each of the
//! thirteen pieces (`piece_param`), then eight rows for each of the
//! nineteen mixer channels (`bus_param`; 2.0 appended four after the
//! fifteen of 1.x, so every 1.x index stays). Append only once released.
use niruaudio::param::{ParamInfo, Unit};

pub const OUTPUT: usize = 0;
pub const HUMANIZE: usize = 1;
pub const TIMING: usize = 2;
pub const VELOCITY: usize = 3;
pub const FEEL: usize = 4;
pub const DRUMMER: usize = 5;
pub const VARIATION: usize = 6;
pub const DYNAMICS: usize = 7;
pub const TAKE: usize = 8;
pub const MAPPING: usize = 9;
pub const LOOKAHEAD: usize = 10;
pub const STREAM: usize = 11;
pub const HAT_CC: usize = 12;
pub const ACCENT: usize = 13;
pub const DRIFT: usize = 14;
pub const GLOBALS: usize = 15;

/// The fields of a piece, in table order.
pub const P_LEVEL: usize = 0;
pub const P_TUNE: usize = 1;
pub const P_DECAY: usize = 2;
pub const P_OH: usize = 3;
pub const P_ROOM: usize = 4;
pub const P_BLEED: usize = 5;
pub const P_FIELDS: usize = 6;

/// The fields of a mixer channel, in table order.
pub const B_LEVEL: usize = 0;
pub const B_PAN: usize = 1;
pub const B_MUTE: usize = 2;
pub const B_SOLO: usize = 3;
pub const B_MAIN: usize = 4;
pub const B_HP: usize = 5;
pub const B_PUNCH: usize = 6;
pub const B_SAT: usize = 7;
pub const B_FIELDS: usize = 8;

pub const PIECES: usize = 13;
pub const BUSES: usize = 19;
/// The mixer channels of NIRUDRUMS 1.x (the first fifteen).
pub const BUSES_1X: usize = 15;
pub const PIECE0: usize = GLOBALS;
pub const BUS0: usize = PIECE0 + PIECES * P_FIELDS;
/// 2.0: rows after the mixer channels.
pub const TAIL0: usize = BUS0 + BUSES * B_FIELDS;
/// Mirror the stereo image (the audience's view of the kit).
pub const AUDIENCE: usize = TAIL0;
pub const COUNT: usize = TAIL0 + 1;

pub const fn piece_param(p: usize, f: usize) -> usize {
    PIECE0 + p * P_FIELDS + f
}

pub const fn bus_param(b: usize, f: usize) -> usize {
    BUS0 + b * B_FIELDS + f
}

pub const FEELS: &[&str] = &["Ahead", "On", "Behind"];
pub const DRUMMERS: &[&str] = &[
    "Tight Studio",
    "Live Doom",
    "Laid-back Goth",
    "Driving Rock",
    "Sloppy Punk",
    "Ritual",
];
pub const TAKES: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
/// Mapping presets (the order of `mapping::MAPS`).
pub const MAPPINGS: &[&str] = &[
    "GM",
    "SD3/EZD",
    "GGD",
    "AD2",
    "MT Power",
    "DrumGizmo",
    "Kit",
];
pub const STREAMS: &[&str] = &["Auto", "Always", "Never"];

macro_rules! table {
    ([$($g:expr),* $(,)?]
     [$( ($pkey:literal, $pname:literal, $pshort:literal) ),* $(,)?]
     [$( ($bkey:literal, $bname:literal, $bshort:literal, $pan:literal) ),* $(,)?]
     [$($t:expr),* $(,)?]) => {
        [ $($g,)* $(
            ParamInfo::float(concat!($pkey, "_level"), concat!($pname, " Level"), concat!($pshort, " Lvl"), -36.0, 12.0, 0.0, Unit::Db)
                .off_at_min()
                .help(concat!("Volume of the ", $pname, " in every mic")),
            ParamInfo::float(concat!($pkey, "_tune"), concat!($pname, " Tune"), concat!($pshort, " Tune"), -12.0, 12.0, 0.0, Unit::None)
                .help("Pitch in semitones (resampled)"),
            ParamInfo::float(concat!($pkey, "_decay"), concat!($pname, " Decay"), concat!($pshort, " Dec"), 0.0, 100.0, 100.0, Unit::Percent)
                .off_at_max()
                .help("Shorten the ring (Off: natural)"),
            ParamInfo::float(concat!($pkey, "_oh"), concat!($pname, " Overheads"), concat!($pshort, " OH"), 0.0, 200.0, 100.0, Unit::Percent)
                .help("How much it sounds in the overheads"),
            ParamInfo::float(concat!($pkey, "_room"), concat!($pname, " Room"), concat!($pshort, " Room"), 0.0, 200.0, 100.0, Unit::Percent)
                .help("How much it sounds in the room mics"),
            ParamInfo::float(concat!($pkey, "_bleed"), concat!($pname, " Bleed"), concat!($pshort, " Bleed"), 0.0, 200.0, 100.0, Unit::Percent)
                .help("Its bleed into the other close mics"),
        )* $(
            ParamInfo::float(concat!($bkey, "_level"), concat!($bname, " Level"), concat!($bshort, " Lvl"), -48.0, 12.0, 0.0, Unit::Db)
                .off_at_min()
                .help(concat!("Fader of the ", $bname, " channel")),
            ParamInfo::float(concat!($bkey, "_pan"), concat!($bname, " Pan"), concat!($bshort, " Pan"), -100.0, 100.0, $pan, Unit::Signed)
                .help("Left or right (stereo: balance)"),
            ParamInfo::toggle(concat!($bkey, "_mute"), concat!($bname, " Mute"), concat!($bshort, " Mute"), false)
                .help("Silence this channel"),
            ParamInfo::toggle(concat!($bkey, "_solo"), concat!($bname, " Solo"), concat!($bshort, " Solo"), false)
                .help("Hear only the soloed channels"),
            ParamInfo::toggle(concat!($bkey, "_main"), concat!($bname, " To Main"), concat!($bshort, " Main"), true)
                .help("Off: only on its own output (stems)"),
            ParamInfo::float(concat!($bkey, "_hp"), concat!($bname, " High-pass"), concat!($bshort, " HP"), 20.0, 500.0, 20.0, Unit::Hz)
                .skewed(0.5)
                .off_at_min()
                .help("Cut the lows below this"),
            ParamInfo::float(concat!($bkey, "_punch"), concat!($bname, " Punch"), concat!($bshort, " Punch"), -100.0, 100.0, 0.0, Unit::Signed)
                .help("More attack (or softer, below 0)"),
            ParamInfo::float(concat!($bkey, "_sat"), concat!($bname, " Saturation"), concat!($bshort, " Sat"), 0.0, 100.0, 0.0, Unit::Percent)
                .help("Warm tape-like saturation"),
        )* $($t,)* ]
    };
}

pub static PARAMS: [ParamInfo; COUNT] = table!(
    [
        ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db)
            .help("Level of the main output"),
        ParamInfo::float("humanize", "Humanize", "Human", 0.0, 100.0, 35.0, Unit::Percent)
            .help("How much the drummer is human"),
        ParamInfo::float("timing", "Timing", "Timing", 0.0, 200.0, 100.0, Unit::Percent)
            .help("Scale of the timing feel and drift"),
        ParamInfo::float("velocity", "Velocity", "Velo", 0.0, 200.0, 100.0, Unit::Percent)
            .help("Scale of the velocity humanizing"),
        ParamInfo::choice("feel", "Feel", "Feel", FEELS, 1)
            .help("Play ahead of, on or behind the beat"),
        ParamInfo::choice("drummer", "Drummer", "Drummer", DRUMMERS, 0)
            .help("The style of the virtual drummer"),
        ParamInfo::float("variation", "Variation", "Var", 0.0, 100.0, 50.0, Unit::Percent)
            .help("Round robin spread and tone variation"),
        ParamInfo::float("dynamics", "Dynamics", "Dyn", 0.0, 100.0, 60.0, Unit::Percent)
            .help("How much velocity changes the level"),
        ParamInfo::choice("take", "Take", "Take", TAKES, 0)
            .help("Another take of the same performance"),
        ParamInfo::choice("mapping", "Mapping", "Map", MAPPINGS, 0)
            .help("MIDI note layout")
            .keep(),
        ParamInfo::toggle("lookahead", "Look-ahead", "Ahead", true)
            .help("25 ms latency so hits can come early")
            .keep(),
        ParamInfo::choice("stream", "Disk streaming", "Stream", STREAMS, 0)
            .help("Stream big kits from disk")
            .keep(),
        ParamInfo::toggle("hat_cc", "Hi-hat CC4", "CC4", true)
            .help("Pedal CC4 opens and closes the hi-hat")
            .keep(),
        ParamInfo::float("accent", "Accent", "Accent", 0.0, 200.0, 100.0, Unit::Percent)
            .help("Strength of downbeats over ghosts"),
        ParamInfo::float("drift", "Drift", "Drift", 0.0, 200.0, 100.0, Unit::Percent)
            .help("Slow wander of the time feel"),
    ]
    [
        ("kick", "Kick", "BD"),
        ("snare", "Snare", "SD"),
        ("tom1", "Tom 1", "T1"),
        ("tom2", "Tom 2", "T2"),
        ("tom3", "Tom 3", "T3"),
        ("tom4", "Tom 4", "T4"),
        ("hihat", "Hi-hat", "HH"),
        ("ride", "Ride", "RD"),
        ("crash1", "Crash 1", "CR1"),
        ("crash2", "Crash 2", "CR2"),
        ("china", "China", "CH"),
        ("splash", "Splash", "SP"),
        ("perc", "Percussion", "PC"),
    ]
    [
        ("ch_kick", "Kick", "Kick", 0.0),
        ("ch_kickout", "Kick Out", "KOut", 0.0),
        ("ch_snare", "Snare", "Snr", -5.0),
        ("ch_snarebot", "Snare Bottom", "SnB", -5.0),
        ("ch_tom1", "Tom 1", "Tom1", -25.0),
        ("ch_tom2", "Tom 2", "Tom2", 5.0),
        ("ch_tom3", "Tom 3", "Tom3", 35.0),
        ("ch_tom4", "Tom 4", "Tom4", 50.0),
        ("ch_hihat", "Hi-hat", "Hat", -45.0),
        ("ch_ride", "Ride", "Ride", 45.0),
        ("ch_cymbals", "Cymbals", "Cym", 0.0),
        ("ch_oh", "Overheads", "OH", 0.0),
        ("ch_room", "Room", "Room", 0.0),
        ("ch_amb", "Ambience", "Amb", 0.0),
        ("ch_perc", "Percussion", "Perc", 20.0),
        // 2.0: appended (1.x projects keep every index).
        ("ch_tom5", "Tom 5", "Tom5", 60.0),
        ("ch_tom6", "Tom 6", "Tom6", 70.0),
        ("ch_crushed", "Crushed", "Crsh", 0.0),
        ("ch_far", "Far", "Far", 0.0),
    ]
    [
        ParamInfo::toggle("audience", "Audience view", "Audience", false)
            .help("Mirror the kit (the audience's view)"),
    ]
);

/// Piece names as the editor shows them.
pub const PIECE_NAMES: [&str; PIECES] = [
    "Kick", "Snare", "Tom 1", "Tom 2", "Tom 3", "Tom 4", "Hi-hat", "Ride", "Crash 1", "Crash 2",
    "China", "Splash", "Perc",
];

/// Mixer channel names: the aux outputs in this order (output 2 is Kick).
pub const BUS_NAMES: [&str; BUSES] = [
    "Kick",
    "Kick Out",
    "Snare",
    "Snare Bottom",
    "Tom 1",
    "Tom 2",
    "Tom 3",
    "Tom 4",
    "Hi-hat",
    "Ride",
    "Cymbals",
    "Overheads",
    "Room",
    "Ambience",
    "Percussion",
    "Tom 5",
    "Tom 6",
    "Crushed",
    "Far",
];

/// Short channel names for the mixer strips and meters.
pub const BUS_SHORT: [&str; BUSES] = [
    "KICK", "K.OUT", "SNARE", "SN.BOT", "TOM 1", "TOM 2", "TOM 3", "TOM 4", "HI-HAT", "RIDE",
    "CYMBAL", "OH", "ROOM", "AMB", "PERC", "TOM 5", "TOM 6", "CRUSH", "FAR",
];

/// The extra stereo outputs (`Plugin::aux_outputs`).
pub static AUX: [&str; BUSES] = BUS_NAMES;
