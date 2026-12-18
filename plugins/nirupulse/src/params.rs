//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
//!
//! The global rows come first (`G_COUNT`): the four macros, playing, and
//! the master chain. Then eight pads of `P_COUNT` rows each (`pp(pad,
//! row)` gives the id).
use crate::models::MODEL_NAMES;
use niruaudio::param::{ParamInfo, Unit};

pub const PADS: usize = 8;

/// What a pad plays: nothing, the user's sample, or a synthesized model.
/// New models are appended (`models::MODEL_NAMES`).
pub const SRC_EMPTY: usize = 0;
pub const SRC_SAMPLE: usize = 1;
pub const SRC_FIRST_MODEL: usize = 2;
pub const SOURCE_COUNT: usize = SRC_FIRST_MODEL + MODEL_NAMES.len();
pub static SOURCES: [&str; SOURCE_COUNT] = sources();

const fn sources() -> [&'static str; SOURCE_COUNT] {
    let mut out = ["Empty"; SOURCE_COUNT];
    out[SRC_SAMPLE] = "Sample";
    let mut i = 0;
    while i < MODEL_NAMES.len() {
        out[SRC_FIRST_MODEL + i] = MODEL_NAMES[i];
        i += 1;
    }
    out
}

pub const PLAYERS: [&str; 12] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12",
];
/// Swell lengths (beats in `SWELL_BEATS`).
pub const SWELLS: [&str; 5] = ["Off", "1/8", "1/4", "1/2", "1 bar"];
pub const SWELL_BEATS: [f64; 5] = [0.0, 0.5, 1.0, 2.0, 4.0];
pub const CHOKES: [&str; 5] = ["Off", "A", "B", "C", "D"];
/// How a sample pad with several layers picks one.
pub const LAYER_MODES: [&str; 3] = ["Round robin", "Velocity", "Random"];
pub const LAYERS_RR: usize = 0;
pub const LAYERS_VEL: usize = 1;
pub const LAYERS_RANDOM: usize = 2;

/// Hold and repeat (beats in `REPEAT_BEATS`, a bar of the host's meter for
/// the bars).
pub const REPEATS: [&str; 5] = ["Off", "1/4", "1/2", "1 bar", "2 bars"];
/// The note maps.
pub const NOTE_MAPS: [&str; 3] = ["C1 to G1", "White keys", "Learned"];
pub const MAP_DRUM: usize = 0;
pub const MAP_WHITE: usize = 1;
pub const MAP_LEARNED: usize = 2;
/// The drum map's keys (C1 = 36 to G1 = 43) and the white keys C3 = 60
/// to C4 = 72 (middle C is C3 here, as in REAPER's drum mode; some hosts
/// call 60 C4).
pub const DRUM_KEYS: [u8; PADS] = [36, 37, 38, 39, 40, 41, 42, 43];
pub const WHITE_KEYS: [u8; PADS] = [60, 62, 64, 65, 67, 69, 71, 72];

pub const DRIVES: [&str; 3] = ["Tape", "Tube", "Rust"];
pub const SWEEP_RATES: [&str; 7] = ["8 s", "16 s", "32 s", "1 bar", "2 bars", "4 bars", "8 bars"];
pub const DELAY_TIMES: [&str; 7] = ["1/8", "1/8 D", "1/4", "1/4 D", "1/2", "1/2 D", "1 bar"];

// ---------------------------------------------------------------- globals

pub const MACRO_DISTANCE: usize = 0;
pub const MACRO_SIZE: usize = 1;
pub const MACRO_DARKNESS: usize = 2;
pub const MACRO_DECAY: usize = 3;
pub const MASTER: usize = 4;
pub const REPEAT: usize = 5;
pub const TEMPO: usize = 6;
pub const NOTE_MAP: usize = 7;
pub const BEND: usize = 8;
pub const PRESSURE: usize = 9;
pub const DRV_ON: usize = 10;
pub const DRV_TYPE: usize = 11;
pub const DRV_AMOUNT: usize = 12;
pub const DRV_TONE: usize = 13;
pub const SWP_ON: usize = 14;
pub const SWP_RATE: usize = 15;
pub const SWP_DEPTH: usize = 16;
pub const SWP_CUTOFF: usize = 17;
pub const DLY_ON: usize = 18;
pub const DLY_TIME: usize = 19;
pub const DLY_FEEDBACK: usize = 20;
pub const DLY_WEAR: usize = 21;
pub const REV_ON: usize = 22;
pub const REV_SIZE: usize = 23;
pub const REV_DARK: usize = 24;
pub const REV_FREEZE: usize = 25;
pub const DEG_ON: usize = 26;
pub const DEG_BITS: usize = 27;
pub const DEG_RATE: usize = 28;
pub const DEG_NOISE: usize = 29;
pub const GLUE_ON: usize = 30;
pub const GLUE_COMP: usize = 31;
pub const GLUE_WIDTH: usize = 32;
pub const GLUE_LIMIT: usize = 33;
pub const G_COUNT: usize = 34;

// ---------------------------------------------------------------- pads

pub const P_SOURCE: usize = 0;
pub const P_LEVEL: usize = 1;
pub const P_REVERB: usize = 2;
pub const P_DELAY: usize = 3;
pub const P_PITCH: usize = 4;
pub const P_DECAY: usize = 5;
pub const P_TONE: usize = 6;
pub const P_REVERSE: usize = 7;
pub const P_DISTANCE: usize = 8;
pub const P_ENSEMBLE: usize = 9;
pub const P_SWELL: usize = 10;
pub const P_PAN: usize = 11;
pub const P_DRIVE: usize = 12;
pub const P_SWEEP: usize = 13;
pub const P_CHOKE: usize = 14;
pub const P_VELSENS: usize = 15;
pub const P_VARY: usize = 16;
pub const P_NOTE: usize = 17;
pub const P_LAYERS: usize = 18;
pub const P_OUTPUT: usize = 19;
pub const P_COUNT: usize = 20;

/// Where a pad plays: the main mix or its own output.
pub const OUTPUTS: [&str; 2] = ["Main", "Own out"];

/// The globals and the pads (the parameters up to 0.29).
pub const BASE_COUNT: usize = G_COUNT + PADS * P_COUNT;
/// Since 0.30 (appended): the channel whose notes 44 to 51 (a pad
/// controller's bank B) play the pads' ghosts. Off for projects saved
/// before (`legacy`), so they play as they did.
pub const GHOST_CH: usize = BASE_COUNT;
/// Since 0.31 (appended): where the repeats of a held pad land. Beat:
/// on the lines of the bar and beat grid of the song position (the
/// host's while it plays, NIRU SYNC's in the app), the press itself at
/// once. Key: counted from the press, as before 0.31 (projects saved
/// before keep it, `legacy`). Without a running song position Beat
/// counts from the press too.
pub const REPEAT_GRID: usize = BASE_COUNT + 1;
pub const PARAM_COUNT: usize = BASE_COUNT + 2;

/// The values of `REPEAT_GRID`.
pub const REPEAT_GRIDS: [&str; 2] = ["Key", "Beat"];
pub const GRID_KEY: usize = 0;
pub const GRID_BEAT: usize = 1;

/// The id of row `row` of pad `pad`.
pub const fn pp(pad: usize, row: usize) -> usize {
    G_COUNT + pad * P_COUNT + row
}

/// (pad, row) of a pad parameter.
pub const fn pad_of(id: usize) -> Option<(usize, usize)> {
    if id < G_COUNT || id >= BASE_COUNT {
        None
    } else {
        Some(((id - G_COUNT) / P_COUNT, (id - G_COUNT) % P_COUNT))
    }
}

const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}

const fn global_rows() -> [ParamInfo; G_COUNT] {
    [
        pct("m_distance", "Distance", "Distance", 50.0).help("Every pad nearer or further away"),
        pct("m_size", "Size", "Size", 50.0).help("The space: smaller rooms to vast halls"),
        pct("m_darkness", "Darkness", "Dark", 50.0).help("Every pad brighter or darker"),
        pct("m_decay", "Decay", "Decay", 50.0).help("Every pad shorter or longer"),
        ParamInfo::float("master", "Master", "Master", -24.0, 6.0, 0.0, Unit::Db)
            .help("Output level"),
        ParamInfo::choice("repeat", "Repeat", "Repeat", &REPEATS, 0)
            .help("Hold a key: the hit repeats in time"),
        ParamInfo::float("tempo", "Tempo", "Tempo", 30.0, 200.0, 60.0, Unit::None)
            .help("Tempo when the host gives none"),
        ParamInfo::choice("note_map", "Note Map", "Notes", &NOTE_MAPS, MAP_DRUM)
            .keep()
            .help("Which keys play the pads"),
        ParamInfo::float("bend", "Bend Range", "Bend", 0.0, 12.0, 2.0, Unit::None)
            .help("Pitch bend range in semitones"),
        ParamInfo::toggle("pressure", "Aftertouch", "Press", false)
            .help("Pressure pushes the hits further away"),
        // The master chain.
        ParamInfo::toggle("drv_on", "Drive On", "Drive", false).help("Drive the whole kit"),
        ParamInfo::choice("drv_type", "Drive Type", "DrvType", &DRIVES, 0)
            .help("Tape warmth, tube bloom or rusted grit"),
        pct("drv_amount", "Drive Amount", "DrvAmt", 35.0).help("How hard it is driven"),
        pct("drv_tone", "Drive Tone", "DrvTone", 40.0).help("Darker to brighter after the drive"),
        ParamInfo::toggle("swp_on", "Sweep On", "Sweep", false)
            .help("A slow low-pass sweep over the kit"),
        ParamInfo::choice("swp_rate", "Sweep Rate", "SwpRate", &SWEEP_RATES, 4)
            .help("Seconds, or bars of the host's tempo"),
        pct("swp_depth", "Sweep Depth", "SwpDep", 50.0).help("How far the filter moves"),
        pct("swp_cutoff", "Sweep Cutoff", "SwpCut", 55.0).help("Where the filter sits"),
        ParamInfo::toggle("dly_on", "Delay On", "Delay", true)
            .help("The tape delay the pads send to"),
        ParamInfo::choice("dly_time", "Delay Time", "DlyTime", &DELAY_TIMES, 2)
            .help("Echo time in notes of the tempo"),
        ParamInfo::float(
            "dly_feedback",
            "Delay Feedback",
            "DlyFb",
            0.0,
            95.0,
            35.0,
            Unit::Percent,
        )
        .help("How many echoes come back"),
        pct("dly_wear", "Delay Wear", "DlyWear", 35.0).help("Worn tape: wow, darkness, age"),
        ParamInfo::toggle("rev_on", "Reverb On", "Reverb", true)
            .help("The abyss reverb the pads send to"),
        pct("rev_size", "Reverb Size", "RevSize", 55.0).help("From a stone room to a minute long"),
        pct("rev_dark", "Reverb Darkness", "RevDark", 55.0).help("How dark the tail is"),
        ParamInfo::toggle("rev_freeze", "Reverb Freeze", "Freeze", false)
            .help("Hold the tail forever"),
        ParamInfo::toggle("deg_on", "Degrade On", "Degrade", false)
            .help("Fewer bits, lower rate, noise"),
        pct("deg_bits", "Degrade Bits", "Bits", 30.0).help("Fewer bits: coarser"),
        pct("deg_rate", "Degrade Rate", "Rate", 20.0).help("A lower sample rate: duller, aliased"),
        pct("deg_noise", "Degrade Noise", "Noise", 15.0).help("Hiss and crackle under the kit"),
        ParamInfo::toggle("glue_on", "Glue On", "Glue", true).help("Compressor, width and limiter"),
        pct("glue_comp", "Glue Compress", "Comp", 30.0).help("Slow bus compression"),
        ParamInfo::float(
            "glue_width",
            "Glue Width",
            "Width",
            0.0,
            200.0,
            100.0,
            Unit::Percent,
        )
        .help("Narrower or wider stereo"),
        pct("glue_limit", "Glue Limit", "Limit", 20.0)
            .help("Push into the limiter: louder, denser"),
    ]
}

/// The rows of one pad, keys made unique by the pad number.
macro_rules! pad_rows {
    ($n:literal, $src:expr) => {
        [
            ParamInfo::choice(
                concat!("p", $n, "_source"),
                concat!("Pad ", $n, " Source"),
                concat!("Src", $n),
                &SOURCES,
                $src,
            )
            .help("A synthesized sound or your sample"),
            ParamInfo::float(
                concat!("p", $n, "_level"),
                concat!("Pad ", $n, " Level"),
                concat!("Lvl", $n),
                -60.0,
                6.0,
                0.0,
                Unit::Db,
            )
            .off_at_min()
            .help("The pad's level"),
            pct(
                concat!("p", $n, "_reverb"),
                concat!("Pad ", $n, " Reverb"),
                concat!("Rev", $n),
                30.0,
            )
            .help("How much goes to the abyss reverb"),
            pct(
                concat!("p", $n, "_delay"),
                concat!("Pad ", $n, " Delay"),
                concat!("Dly", $n),
                0.0,
            )
            .help("How much goes to the tape delay"),
            ParamInfo::float(
                concat!("p", $n, "_pitch"),
                concat!("Pad ", $n, " Pitch"),
                concat!("Pitch", $n),
                -24.0,
                24.0,
                0.0,
                Unit::None,
            )
            .help("Pitch in semitones"),
            pct(
                concat!("p", $n, "_decay"),
                concat!("Pad ", $n, " Decay"),
                concat!("Dec", $n),
                50.0,
            )
            .help("Shorter or longer ring"),
            pct(
                concat!("p", $n, "_tone"),
                concat!("Pad ", $n, " Tone"),
                concat!("Tone", $n),
                50.0,
            )
            .help("Darker and softer, or harder"),
            ParamInfo::toggle(
                concat!("p", $n, "_reverse"),
                concat!("Pad ", $n, " Reverse"),
                concat!("Rvs", $n),
                false,
            )
            .help("Play the sound backwards"),
            pct(
                concat!("p", $n, "_distance"),
                concat!("Pad ", $n, " Distance"),
                concat!("Dist", $n),
                25.0,
            )
            .help("Near, or far across the valley"),
            ParamInfo::choice(
                concat!("p", $n, "_ensemble"),
                concat!("Pad ", $n, " Ensemble"),
                concat!("Ens", $n),
                &PLAYERS,
                0,
            )
            .help("How many players strike together"),
            ParamInfo::choice(
                concat!("p", $n, "_swell"),
                concat!("Pad ", $n, " Swell"),
                concat!("Swl", $n),
                &SWELLS,
                0,
            )
            .help("A rising swell; the hit lands after it"),
            ParamInfo::float(
                concat!("p", $n, "_pan"),
                concat!("Pad ", $n, " Pan"),
                concat!("Pan", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Left or right"),
            pct(
                concat!("p", $n, "_drive"),
                concat!("Pad ", $n, " Drive"),
                concat!("Drv", $n),
                0.0,
            )
            .help("Saturate the hit"),
            ParamInfo::float(
                concat!("p", $n, "_sweep"),
                concat!("Pad ", $n, " Filter Sweep"),
                concat!("Swp", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Left closes over the hit, right opens"),
            ParamInfo::choice(
                concat!("p", $n, "_choke"),
                concat!("Pad ", $n, " Choke"),
                concat!("Chk", $n),
                &CHOKES,
                0,
            )
            .help("A hit silences its group"),
            pct(
                concat!("p", $n, "_velsens"),
                concat!("Pad ", $n, " Velocity"),
                concat!("Vel", $n),
                60.0,
            )
            .help("How much velocity changes size and distance"),
            pct(
                concat!("p", $n, "_vary"),
                concat!("Pad ", $n, " Vary"),
                concat!("Vary", $n),
                20.0,
            )
            .help("A little different every hit"),
            ParamInfo::float(
                concat!("p", $n, "_note"),
                concat!("Pad ", $n, " Learned Note"),
                concat!("Note", $n),
                0.0,
                127.0,
                35.0 + $n as f32,
                Unit::None,
            )
            .keep()
            .help("The key this pad learned"),
            ParamInfo::choice(
                concat!("p", $n, "_layers"),
                concat!("Pad ", $n, " Layers"),
                concat!("Lay", $n),
                &LAYER_MODES,
                0,
            )
            .help("How a sample pad picks its layers"),
            ParamInfo::choice(
                concat!("p", $n, "_output"),
                concat!("Pad ", $n, " Output"),
                concat!("Out", $n),
                &OUTPUTS,
                0,
            )
            .help("The main mix, or the pad's own output"),
        ]
    };
}

const G: [ParamInfo; G_COUNT] = global_rows();
const P1: [ParamInfo; P_COUNT] = pad_rows!(1, SRC_FIRST_MODEL + 2);
const P2: [ParamInfo; P_COUNT] = pad_rows!(2, SRC_FIRST_MODEL);
const P3: [ParamInfo; P_COUNT] = pad_rows!(3, SRC_FIRST_MODEL + 3);
const P4: [ParamInfo; P_COUNT] = pad_rows!(4, SRC_FIRST_MODEL + 1);
const P5: [ParamInfo; P_COUNT] = pad_rows!(5, SRC_FIRST_MODEL + 6);
const P6: [ParamInfo; P_COUNT] = pad_rows!(6, SRC_FIRST_MODEL + 8);
const P7: [ParamInfo; P_COUNT] = pad_rows!(7, SRC_FIRST_MODEL + 16);
const P8: [ParamInfo; P_COUNT] = pad_rows!(8, SRC_EMPTY);

const fn build() -> [ParamInfo; PARAM_COUNT] {
    let mut out = [G[0]; PARAM_COUNT];
    let mut i = 0;
    while i < G_COUNT {
        out[i] = G[i];
        i += 1;
    }
    let mut r = 0;
    while r < P_COUNT {
        out[pp(0, r)] = P1[r];
        out[pp(1, r)] = P2[r];
        out[pp(2, r)] = P3[r];
        out[pp(3, r)] = P4[r];
        out[pp(4, r)] = P5[r];
        out[pp(5, r)] = P6[r];
        out[pp(6, r)] = P7[r];
        out[pp(7, r)] = P8[r];
        r += 1;
    }
    out[GHOST_CH] = ParamInfo::choice(
        "ghost_channel",
        "Ghost Channel",
        "Ghosts",
        &niruaudio::engines::drone::params::PAD_CHANNELS,
        10,
    )
    .keep()
    .legacy(0.0)
    .help("Notes 44-51 there play the pads' ghosts (a pad controller's bank B)");
    out[REPEAT_GRID] = ParamInfo::choice(
        "repeat_grid",
        "Repeat Grid",
        "Grid",
        &REPEAT_GRIDS,
        GRID_BEAT,
    )
    .legacy(GRID_KEY as f32)
    .help("Repeats on the song's beats, or counted from the press");
    out
}

pub static PARAMS: [ParamInfo; PARAM_COUNT] = build();

/// The default values.
pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// Text slots (`Plugin::strings`): per pad its sample files, up to
/// `LAYERS` of them (layer 1 first). Presets carry them.
pub const LAYERS: usize = 4;
pub const STR_COUNT: usize = PADS * LAYERS;
/// The editor's requests through the file browser (not in presets):
/// a kit to load, a folder to save the kit into, a folder to look in.
pub const STR_KIT_LOAD: usize = STR_COUNT;
pub const STR_KIT_SAVE: usize = STR_COUNT + 1;
pub const STR_FIND: usize = STR_COUNT + 2;
pub const STR_ALL: usize = STR_COUNT + 3;
pub const fn str_slot(pad: usize, layer: usize) -> usize {
    pad * LAYERS + layer
}
pub const STRING_KEYS: [&str; STR_ALL] = [
    "pad1_sample1",
    "pad1_sample2",
    "pad1_sample3",
    "pad1_sample4",
    "pad2_sample1",
    "pad2_sample2",
    "pad2_sample3",
    "pad2_sample4",
    "pad3_sample1",
    "pad3_sample2",
    "pad3_sample3",
    "pad3_sample4",
    "pad4_sample1",
    "pad4_sample2",
    "pad4_sample3",
    "pad4_sample4",
    "pad5_sample1",
    "pad5_sample2",
    "pad5_sample3",
    "pad5_sample4",
    "pad6_sample1",
    "pad6_sample2",
    "pad6_sample3",
    "pad6_sample4",
    "pad7_sample1",
    "pad7_sample2",
    "pad7_sample3",
    "pad7_sample4",
    "pad8_sample1",
    "pad8_sample2",
    "pad8_sample3",
    "pad8_sample4",
    "kit_load",
    "kit_save",
    "find_in",
];
pub const PRESET_STRINGS: [usize; STR_COUNT] = {
    let mut v = [0usize; STR_COUNT];
    let mut i = 0;
    while i < STR_COUNT {
        v[i] = i;
        i += 1;
    }
    v
};

/// Data words (`Plugin::data_len`): per pad its own name (8 words of
/// UTF-8, "" the source's name) and, per layer, the file's size and hash
/// (to find it again when it moved). Word 0 is the layout version.
pub const DATA_VERSION: u32 = 1;
pub const NAME_WORDS: usize = 8;
pub const PAD_WORDS: usize = NAME_WORDS + 2 * LAYERS;
pub const DATA_LEN: usize = 1 + PADS * PAD_WORDS;
pub const fn name_word(pad: usize, k: usize) -> usize {
    1 + pad * PAD_WORDS + k
}
pub const fn sig_word(pad: usize, layer: usize) -> usize {
    1 + pad * PAD_WORDS + NAME_WORDS + 2 * layer
}

/// The key that plays pad `pad` with note map `map` (learned keys come
/// from the pad's note row).
pub fn pad_key(values: &[f32], map: usize, pad: usize) -> u8 {
    match map {
        MAP_WHITE => WHITE_KEYS[pad],
        MAP_LEARNED => values[pp(pad, P_NOTE)].round().clamp(0.0, 127.0) as u8,
        _ => DRUM_KEYS[pad],
    }
}

/// "C1" for 36: middle C (60) is C3 (REAPER's drum mode and many drum
/// machines; some hosts call 60 C4).
pub fn note_name(key: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[key as usize % 12], key as i32 / 12 - 2)
}
