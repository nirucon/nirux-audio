//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
use crate::objects::OBJECT_NAMES;
use niruaudio::param::{ParamInfo, Unit};

pub use niruaudio::music::SEEDS;

/// How a part's object is played.
pub const EXCITES: [&str; 4] = ["Strike", "Bow", "Scrape", "Breath"];
pub const EX_STRIKE: usize = 0;
pub const EX_BOW: usize = 1;
pub const EX_SCRAPE: usize = 2;
pub const EX_BREATH: usize = 3;

pub const OCTAVES: [&str; 4] = ["-2", "-1", "0", "+1"];
/// Where the VEIL's notes come from.
pub const SOURCES: [&str; 3] = ["Zone", "Channel", "Latch"];
pub const SRC_ZONE: usize = 0;
pub const SRC_CHANNEL: usize = 1;
pub const SRC_LATCH: usize = 2;
pub const CHANNELS: [&str; 16] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
/// The pad channel: Off or a MIDI channel.
pub const PAD_CHANNELS: [&str; 17] = [
    "Off", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
/// The split key (the VEIL's zone is below it): C1 to C6.
pub const SPLIT_LO: u8 = 24;
pub const SPLITS: [&str; 61] = [
    "C1", "C#1", "D1", "D#1", "E1", "F1", "F#1", "G1", "G#1", "A1", "A#1", "B1", "C2", "C#2", "D2",
    "D#2", "E2", "F2", "F#2", "G2", "G#2", "A2", "A#2", "B2", "C3", "C#3", "D3", "D#3", "E3", "F3",
    "F#3", "G3", "G#3", "A3", "A#3", "B3", "C4", "C#4", "D4", "D#4", "E4", "F4", "F#4", "G4",
    "G#4", "A4", "A#4", "B4", "C5", "C#5", "D5", "D#5", "E5", "F5", "F#5", "G5", "G#5", "A5",
    "A#5", "B5", "C6",
];
pub const PHANTOM_DEPTHS: [&str; 2] = ["1 octave", "2 octaves"];
pub const BENDS: [&str; 6] = ["1 st", "2 st", "3 st", "5 st", "7 st", "12 st"];
pub const BEND_ST: [f32; 6] = [1.0, 2.0, 3.0, 5.0, 7.0, 12.0];
pub const DRIVES: [&str; 3] = ["Transformer", "Fuzz", "Transistor"];
/// The key: Follow (the VEIL's lowest note) or a root.
pub const KEYS: [&str; 13] = [
    "Follow", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// The scales, as names, and their index in `niruaudio::music`.
pub const SCALES: [&str; 8] = [
    "Aeolian",
    "Phrygian",
    "Locrian",
    "Harmonic minor",
    "Phrygian dominant",
    "Hungarian minor",
    "Double harmonic",
    "Dark five",
];
pub const SCALE_MUSIC: [usize; 8] = [0, 2, 3, 4, 5, 6, 7, 9];

// The eight macros (K1 to K8).
pub const VEIL_DEPTH: usize = 0;
pub const SHADOW: usize = 1;
pub const ROT: usize = 2;
pub const SPACE: usize = 3;
pub const WRAITH_BODY: usize = 4;
pub const GHOST: usize = 5;
pub const DRIVE: usize = 6;
pub const DARKER: usize = 7;
// VEIL.
pub const VEIL_OBJECT: usize = 8;
pub const VEIL_MORPH_TO: usize = 9;
pub const VEIL_MORPH: usize = 10;
pub const VEIL_EXCITE: usize = 11;
pub const VEIL_PRESSURE: usize = 12;
pub const VEIL_DECAY: usize = 13;
pub const VEIL_ATTACK: usize = 14;
pub const VEIL_RELEASE: usize = 15;
pub const VEIL_OCTAVE: usize = 16;
pub const VEIL_EVOLVE: usize = 17;
pub const PHANTOM: usize = 18;
pub const PHANTOM_DEPTH: usize = 19;
pub const SYMPATHY: usize = 20;
pub const VEIL_SPACE: usize = 21;
pub const VEIL_DELAY: usize = 22;
pub const VEIL_SOURCE: usize = 23;
pub const VEIL_CHANNEL: usize = 24;
pub const SPLIT: usize = 25;
pub const HOLD: usize = 26;
// WRAITH.
pub const WRAITH_OBJECT: usize = 27;
pub const WRAITH_EXCITE: usize = 28;
pub const WRAITH_PRESSURE: usize = 29;
pub const WRAITH_DECAY: usize = 30;
pub const WRAITH_ATTACK: usize = 31;
pub const WRAITH_RELEASE: usize = 32;
pub const WRAITH_OCTAVE: usize = 33;
pub const WRAITH_MONO: usize = 34;
pub const WRAITH_GLIDE: usize = 35;
pub const WRAITH_SPACE: usize = 36;
pub const WRAITH_DELAY: usize = 37;
pub const BEND_RANGE: usize = 38;
pub const DUCK: usize = 39;
// SHADOW.
pub const SHADOW_TONE: usize = 40;
pub const SHADOW_CARVE: usize = 41;
pub const SHADOW_MOTION: usize = 42;
// The key.
pub const ROOT: usize = 43;
pub const SCALE: usize = 44;
// GHOST.
pub const GHOST_WAIT: usize = 45;
pub const GHOST_FORGET: usize = 46;
pub const GHOST_DRIFT: usize = 47;
// Effects.
pub const DRIVE_TYPE: usize = 48;
pub const BBD_TIME: usize = 49;
pub const BBD_FEEDBACK: usize = 50;
pub const BBD_DRAG: usize = 51;
pub const BBD_MIX: usize = 52;
pub const CRUMBLE_TIME: usize = 53;
pub const CRUMBLE_FEEDBACK: usize = 54;
pub const CRUMBLE_MIX: usize = 55;
pub const TUNING: usize = 56;
pub const SPACE_SIZE: usize = 57;
pub const SPACE_DECAY: usize = 58;
pub const SPACE_DAMP: usize = 59;
pub const FREEZE: usize = 60;
pub const SINK: usize = 61;
pub const SINK_RATE: usize = 62;
pub const WIDTH: usize = 63;
pub const SEED: usize = 64;
pub const PAD_CH: usize = 65;
pub const OUTPUT: usize = 66;

pub const COUNT: usize = 67;

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

const fn ms(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    lo: f32,
    hi: f32,
    def: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, lo, hi, def, Unit::Ms).skewed(0.3)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    pct("veil_depth", "Veil Depth", "Veil", 60.0).help("The bed: level, weight and length"),
    pct("shadow", "Shadow", "Shadow", 30.0).help("Darkness with the notes carved out"),
    pct("rot", "Rot", "Rot", 10.0).help("Bit rot, dropouts and a crumbling echo"),
    pct("space", "Space", "Space", 55.0).help("How much of the hall you hear"),
    pct("wraith_body", "Wraith Body", "Wraith", 60.0).help("The melody: level and ring"),
    pct("ghost", "Ghost", "Ghost", 25.0).help("How often old phrases come back"),
    pct("drive", "Drive", "Drive", 10.0).help("Saturation of both parts"),
    pct("darker", "Darker", "Darker", 55.0).help("One knob that darkens everything"),
    ParamInfo::choice("veil_object", "Veil Object", "V Obj", &OBJECT_NAMES, 0)
        .help("The object the bed resonates in"),
    ParamInfo::choice("veil_morph_to", "Veil Morph To", "V To", &OBJECT_NAMES, 1)
        .help("The object it morphs toward"),
    pct("veil_morph", "Veil Morph", "V Morph", 0.0).help("Between the object and the other"),
    ParamInfo::choice("veil_excite", "Veil Excite", "V Excite", &EXCITES, 1)
        .help("Strike, bow, scrape or breathe it"),
    pct("veil_pressure", "Veil Pressure", "V Press", 55.0).help("Bow, scrape or breath pressure"),
    ms(
        "veil_decay",
        "Veil Decay",
        "V Decay",
        300.0,
        60000.0,
        12000.0,
    )
    .help("How long the object rings"),
    ms("veil_attack", "Veil Attack", "V Att", 5.0, 20000.0, 2500.0).help("Fade in of a bed note"),
    ms(
        "veil_release",
        "Veil Release",
        "V Rel",
        50.0,
        40000.0,
        9000.0,
    )
    .help("Fade out after the bed lets go"),
    ParamInfo::choice("veil_octave", "Veil Octave", "V Oct", &OCTAVES, 2)
        .help("The bed octaves lower or higher"),
    pct("veil_evolve", "Veil Evolve", "Evolve", 50.0).help("Slow drift and life of the bed"),
    pct("phantom", "Phantom", "Phantom", 40.0).help("A felt sub made of overtones"),
    ParamInfo::choice(
        "phantom_depth",
        "Phantom Depth",
        "Ph Depth",
        &PHANTOM_DEPTHS,
        0,
    )
    .help("Implied root one or two octaves down"),
    pct("sympathy", "Sympathy", "Sympath", 35.0).help("Melody rings the bed's object"),
    pct("veil_space", "Veil Space Send", "V Space", 60.0).help("The bed's send to the hall"),
    pct("veil_delay", "Veil Delay Send", "V Delay", 15.0).help("The bed's send to the echoes"),
    ParamInfo::choice("veil_source", "Veil Source", "Source", &SOURCES, 0)
        .keep()
        .help("Below the split, a channel, or latch"),
    ParamInfo::choice("veil_channel", "Veil Channel", "V Chan", &CHANNELS, 1)
        .keep()
        .help("The bed's MIDI channel (Channel source)"),
    ParamInfo::choice("split", "Split", "Split", &SPLITS, 36)
        .keep()
        .help("Keys below play the bed (Zone source)"),
    ParamInfo::toggle("hold", "Hold", "Hold", false).help("The bed keeps sounding forever"),
    ParamInfo::choice("wraith_object", "Wraith Object", "W Obj", &OBJECT_NAMES, 4)
        .help("The object the melody rings in"),
    ParamInfo::choice("wraith_excite", "Wraith Excite", "W Excite", &EXCITES, 0)
        .help("Strike, bow, scrape or breathe it"),
    pct("wraith_pressure", "Wraith Pressure", "W Press", 25.0)
        .help("Bow, scrape or breath pressure"),
    ms(
        "wraith_decay",
        "Wraith Decay",
        "W Decay",
        200.0,
        30000.0,
        4500.0,
    )
    .help("How long a melody note rings"),
    ms("wraith_attack", "Wraith Attack", "W Att", 1.0, 8000.0, 8.0)
        .help("Fade in of a melody note"),
    ms(
        "wraith_release",
        "Wraith Release",
        "W Rel",
        30.0,
        20000.0,
        2500.0,
    )
    .help("Fade out after a key is lifted"),
    ParamInfo::choice("wraith_octave", "Wraith Octave", "W Oct", &OCTAVES, 2)
        .help("The melody octaves lower or higher"),
    ParamInfo::toggle("wraith_mono", "Wraith Mono", "Mono", false)
        .help("One note at a time, legato"),
    ParamInfo::float(
        "wraith_glide",
        "Wraith Glide",
        "Glide",
        0.0,
        2000.0,
        120.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .off_at_min()
    .help("Slide from the last note"),
    pct("wraith_space", "Wraith Space Send", "W Space", 40.0).help("The melody's send to the hall"),
    pct("wraith_delay", "Wraith Delay Send", "W Delay", 30.0)
        .help("The melody's send to the echoes"),
    ParamInfo::choice("bend_range", "Bend Range", "Bend", &BENDS, 1)
        .help("Pitch bend range of the melody"),
    pct("duck", "Duck", "Duck", 50.0).help("The hall steps back under the melody"),
    ParamInfo::float(
        "shadow_tone",
        "Shadow Tone",
        "Sh Tone",
        60.0,
        6000.0,
        900.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("How deep the darkness sits"),
    pct("shadow_carve", "Shadow Carve", "Carve", 70.0).help("How deep the notes cut into it"),
    pct("shadow_motion", "Shadow Motion", "Sh Move", 40.0).help("The darkness breathes and drifts"),
    ParamInfo::choice("root", "Root", "Root", &KEYS, 0)
        .help("Follow the bed's lowest note, or set"),
    ParamInfo::choice("scale", "Scale", "Scale", &SCALES, 1)
        .help("The scale everything is tuned to"),
    ms(
        "ghost_wait",
        "Ghost Wait",
        "Wait",
        5000.0,
        300000.0,
        40000.0,
    )
    .help("How long before a phrase returns"),
    pct("ghost_forget", "Ghost Forget", "Forget", 45.0).help("How much of a phrase is lost"),
    pct("ghost_drift", "Ghost Drift", "Drift", 30.0).help("How far out of tune it comes back"),
    ParamInfo::choice("drive_type", "Drive Type", "Drv Type", &DRIVES, 0)
        .help("Transformer, fuzz or transistor fuzz"),
    ParamInfo::float(
        "bbd_time",
        "Echo Time",
        "Echo",
        40.0,
        1500.0,
        480.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Time of the dark analog echo"),
    ParamInfo::float(
        "bbd_feedback",
        "Echo Feedback",
        "Echo FB",
        0.0,
        95.0,
        45.0,
        Unit::Percent,
    )
    .help("How many repeats"),
    pct("bbd_drag", "Echo Drag", "Drag", 35.0).help("Each repeat sinks in pitch"),
    pct("bbd_mix", "Echo Level", "Echo Lv", 35.0).help("Level of the analog echo"),
    ParamInfo::float(
        "crumble_time",
        "Crumble Time",
        "Crumble",
        30.0,
        1500.0,
        330.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Time of the crumbling digital echo"),
    ParamInfo::float(
        "crumble_feedback",
        "Crumble Feedback",
        "Crum FB",
        0.0,
        95.0,
        40.0,
        Unit::Percent,
    )
    .help("How many crumbling repeats"),
    pct("crumble_mix", "Crumble Level", "Crum Lv", 0.0)
        .off_at_min()
        .help("Level of the crumbling echo"),
    pct("tuning", "Tuning", "Tuning", 30.0).help("Echoes and hall ring on the root"),
    pct("space_size", "Space Size", "Size", 70.0).help("From a coffin to the abyss"),
    ms(
        "space_decay",
        "Space Decay",
        "Decay",
        400.0,
        60000.0,
        9000.0,
    )
    .help("Length of the hall"),
    pct("space_damp", "Space Damping", "Damp", 50.0).help("Darker hall tail"),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false).help("The hall holds what it has"),
    ParamInfo::toggle("sink", "Sink", "Sink", false).help("The hall's tail sinks in pitch"),
    pct("sink_rate", "Sink Rate", "Sink Rt", 30.0).help("How fast the tail sinks"),
    ParamInfo::float("width", "Width", "Width", 0.0, 150.0, 100.0, Unit::Percent)
        .help("Stereo width"),
    ParamInfo::choice("seed", "Seed", "Seed", &SEEDS, 0).help("Same seed, same life every time"),
    ParamInfo::choice("pad_ch", "Pad Channel", "Pads", &PAD_CHANNELS, 10)
        .keep()
        .help("Pads 36 to 51 on this channel act"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
];

/// The pad actions, bank A (notes 36 to 43 on the pad channel); bank B
/// (44 to 51) picks the VEIL's object.
pub const PAD_ACTIONS: [&str; 8] = [
    "Hold", "Strike", "Freeze", "Ghost", "Omen", "Next", "Sink", "Hush",
];
