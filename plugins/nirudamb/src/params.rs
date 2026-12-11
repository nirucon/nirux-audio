//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
//!
//! The master and performance rows come first, then six channel strips of
//! `CH_STRIDE` rows each (`ch(c, row)` gives the id).
use crate::names::{NOTE_NAMES, NUMBERS, SEMITONES};
use niruaudio::param::{ParamInfo, Unit};

pub const SOURCES: [&str; 8] = [
    "Drone", "Choir", "Strings", "Brass", "Metal", "Sub", "Texture", "Sample",
];
pub const SRC_DRONE: usize = 0;
pub const SRC_CHOIR: usize = 1;
pub const SRC_STRINGS: usize = 2;
pub const SRC_BRASS: usize = 3;
pub const SRC_METAL: usize = 4;
pub const SRC_SUB: usize = 5;
pub const SRC_TEXTURE: usize = 6;
pub const SRC_SAMPLE: usize = 7;

/// The voice (variant) names of each source, six per source.
pub const VOICE_NAMES: [[&str; 6]; 8] = [
    [
        "Harmonic",
        "Hollow",
        "Organum",
        "Stretched",
        "Vowel",
        "Abyss",
    ],
    ["Male", "Female", "Mixed", "Monks", "Ghost", "Throat"],
    [
        "Sustain",
        "Tremolo",
        "Ponticello",
        "Low Divisi",
        "Cluster",
        "Marcato",
    ],
    ["Low Horns", "Tubas", "Distant", "Brassy", "Fifths", "Swell"],
    ["Bowl", "Bell", "Plate", "Rust", "Gong", "Wire"],
    ["Sine", "Tremor", "Pulse", "Quake", "Organ", "Grit"],
    ["Wind", "Cistern", "Machinery", "Chains", "Rumble", "Breath"],
    [
        "Loop",
        "One pass",
        "Reverse",
        "Half speed",
        "Ping-pong",
        "Fixed",
    ],
];
pub const VOICES: [&str; 6] = ["1", "2", "3", "4", "5", "6"];
pub const PLAY_MODES: [&str; 3] = ["Gate", "Latch", "One-shot"];
pub const OUT_MODES: [&str; 3] = ["Main", "Main+Own", "Own"];
pub const SCENES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];
pub const MORPHS: [&str; 9] = [
    "Cut", "1 beat", "2 beats", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars", "32 bars",
];
/// Quarter notes per `MORPHS` entry.
pub const MORPH_BEATS: [f64; 9] = [0.0, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0];
/// Tempo-synced rates for the sweep, the tremolo and the delay.
pub const SYNCS: [&str; 16] = [
    "1/32", "1/16 T", "1/16", "1/8 T", "1/16 D", "1/8", "1/4 T", "1/8 D", "1/4", "1/4 D", "1/2",
    "1 bar", "2 bars", "4 bars", "8 bars", "16 bars",
];
/// Quarter notes per `SYNCS` entry.
pub const SYNC_BEATS: [f64; 16] = [
    0.125,
    1.0 / 6.0,
    0.25,
    1.0 / 3.0,
    0.375,
    0.5,
    2.0 / 3.0,
    0.75,
    1.0,
    1.5,
    2.0,
    4.0,
    8.0,
    16.0,
    32.0,
    64.0,
];
pub const MOD_MODES: [&str; 2] = ["Chorus", "Drift"];
pub const KS_ZONES: [&str; 5] = ["Off", "C-1", "C0", "C1", "C2"];
/// First key of each `KS_ZONES` entry (the zone is two octaves).
pub const KS_ROOTS: [u8; 5] = [0, 0, 12, 24, 36];
pub const MIDI_CHANNELS: [&str; 17] = [
    "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
pub const PC_MODES: [&str; 3] = ["Off", "Patch", "Scene"];
pub const DELAY_MODES: [&str; 3] = ["Tape", "Digital", "Ping-pong"];

// Master and performance rows.
pub const PATCH: usize = 0;
pub const SCENE: usize = 1;
pub const MORPH: usize = 2;
pub const DARKNESS: usize = 3;
pub const MASTER: usize = 4;
pub const TAPE: usize = 5;
pub const WOW: usize = 6;
pub const FLUTTER: usize = 7;
pub const HISS: usize = 8;
pub const SWEEP: usize = 9;
pub const SWEEP_RATE: usize = 10;
pub const SWEEP_CENTER: usize = 11;
pub const TREM: usize = 12;
pub const TREM_RATE: usize = 13;
pub const DELAY_TIME: usize = 14;
pub const DELAY_FB: usize = 15;
pub const DELAY_TONE: usize = 16;
pub const DELAY_RETURN: usize = 17;
pub const REVERB_SIZE: usize = 18;
pub const REVERB_DECAY: usize = 19;
pub const REVERB_TONE: usize = 20;
pub const REVERB_RETURN: usize = 21;
pub const MOD: usize = 22;
pub const MOD_MODE: usize = 23;
pub const DIST: usize = 24;
pub const WIDTH: usize = 25;
pub const LIMITER: usize = 26;
pub const KS_ZONE: usize = 27;
pub const MIDI_CH: usize = 28;
pub const PC_MODE: usize = 29;
pub const SEED: usize = 30;
pub const TEMPO: usize = 31;
pub const DELAY_MODE: usize = 32;
pub const MASTER_ROWS: usize = 33;

// Channel rows (offsets inside a strip).
pub const C_SOURCE: usize = 0;
pub const C_VOICE: usize = 1;
pub const C_PITCH: usize = 2;
pub const C_CHARACTER: usize = 3;
pub const C_MOTION: usize = 4;
pub const C_EVOLVE: usize = 5;
pub const C_CUTOFF: usize = 6;
pub const C_LOWCUT: usize = 7;
pub const C_DRIVE: usize = 8;
pub const C_TAPE: usize = 9;
pub const C_PAN: usize = 10;
pub const C_LEVEL: usize = 11;
pub const C_SEND_A: usize = 12;
pub const C_SEND_B: usize = 13;
pub const C_MUTE: usize = 14;
pub const C_SOLO: usize = 15;
pub const C_KEY_LO: usize = 16;
pub const C_KEY_HI: usize = 17;
pub const C_PLAY: usize = 18;
pub const C_ATTACK: usize = 19;
pub const C_RELEASE: usize = 20;
pub const C_VELOCITY: usize = 21;
pub const C_WHEEL: usize = 22;
pub const C_OUT: usize = 23;
pub const CH_STRIDE: usize = 24;
pub const CHANNELS: usize = 6;
pub const COUNT: usize = MASTER_ROWS + CHANNELS * CH_STRIDE;

/// The id of row `row` of channel `c` (0..6).
#[inline]
pub const fn ch(c: usize, row: usize) -> usize {
    MASTER_ROWS + c * CH_STRIDE + row
}

const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}

/// One channel strip's rows. `$src` is the default source, `$mute` whether
/// the channel starts muted.
macro_rules! strip {
    ($n:literal, $src:expr, $voice:expr, $mute:expr) => {
        [
            ParamInfo::choice(
                concat!("c", $n, "_source"),
                concat!("Ch ", $n, " Source"),
                "Source",
                &SOURCES,
                $src,
            )
            .help("What this channel plays"),
            ParamInfo::choice(
                concat!("c", $n, "_voice"),
                concat!("Ch ", $n, " Voice"),
                "Voice",
                &VOICES,
                $voice,
            )
            .help("The source's variant (six each)"),
            ParamInfo::choice(
                concat!("c", $n, "_pitch"),
                concat!("Ch ", $n, " Pitch"),
                "Pitch",
                &SEMITONES,
                24,
            )
            .help("Transpose in semitones"),
            pct(
                concat!("c", $n, "_character"),
                concat!("Ch ", $n, " Character"),
                "Char",
                50.0,
            )
            .help("The source's colour: dark to bright"),
            pct(
                concat!("c", $n, "_motion"),
                concat!("Ch ", $n, " Motion"),
                "Motion",
                35.0,
            )
            .help("Drift, vibrato and inner life"),
            pct(
                concat!("c", $n, "_evolve"),
                concat!("Ch ", $n, " Evolve"),
                "Evolve",
                30.0,
            )
            .help("Slow seeded wandering of the strip"),
            ParamInfo::float(
                concat!("c", $n, "_cutoff"),
                concat!("Ch ", $n, " Filter"),
                "Filter",
                60.0,
                18000.0,
                18000.0,
                Unit::Hz,
            )
            .skewed(0.25)
            .off_at_max()
            .help("Low-pass filter"),
            ParamInfo::float(
                concat!("c", $n, "_lowcut"),
                concat!("Ch ", $n, " Low Cut"),
                "Low Cut",
                20.0,
                1000.0,
                20.0,
                Unit::Hz,
            )
            .skewed(0.3)
            .off_at_min()
            .help("High-pass filter"),
            pct(
                concat!("c", $n, "_drive"),
                concat!("Ch ", $n, " Drive"),
                "Drive",
                0.0,
            )
            .help("Distortion, warm to broken"),
            pct(
                concat!("c", $n, "_tape"),
                concat!("Ch ", $n, " Tape"),
                "Tape",
                0.0,
            )
            .help("Tape saturation and wear"),
            ParamInfo::float(
                concat!("c", $n, "_pan"),
                concat!("Ch ", $n, " Pan"),
                "Pan",
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Left to right"),
            ParamInfo::float(
                concat!("c", $n, "_level"),
                concat!("Ch ", $n, " Level"),
                "Level",
                -60.0,
                6.0,
                -6.0,
                Unit::Db,
            )
            .skewed(2.2)
            .off_at_min()
            .help("Channel fader"),
            pct(
                concat!("c", $n, "_send_a"),
                concat!("Ch ", $n, " Send A"),
                "Send A",
                10.0,
            )
            .help("Send to the tempo delay"),
            pct(
                concat!("c", $n, "_send_b"),
                concat!("Ch ", $n, " Send B"),
                "Send B",
                35.0,
            )
            .help("Send to the dark reverb"),
            ParamInfo::toggle(
                concat!("c", $n, "_mute"),
                concat!("Ch ", $n, " Mute"),
                "Mute",
                $mute,
            )
            .help("Mute the channel"),
            ParamInfo::toggle(
                concat!("c", $n, "_solo"),
                concat!("Ch ", $n, " Solo"),
                "Solo",
                false,
            )
            .help("Hear only soloed channels"),
            ParamInfo::choice(
                concat!("c", $n, "_key_lo"),
                concat!("Ch ", $n, " Key Low"),
                "Key Lo",
                &NOTE_NAMES,
                0,
            )
            .help("Lowest key this channel plays"),
            ParamInfo::choice(
                concat!("c", $n, "_key_hi"),
                concat!("Ch ", $n, " Key High"),
                "Key Hi",
                &NOTE_NAMES,
                127,
            )
            .help("Highest key this channel plays"),
            ParamInfo::choice(
                concat!("c", $n, "_play"),
                concat!("Ch ", $n, " Play Mode"),
                "Play",
                &PLAY_MODES,
                0,
            )
            .help("Gate, latch or one-shot"),
            ParamInfo::float(
                concat!("c", $n, "_attack"),
                concat!("Ch ", $n, " Attack"),
                "Attack",
                5.0,
                30000.0,
                1500.0,
                Unit::Ms,
            )
            .skewed(0.3)
            .help("Fade-in of a note"),
            ParamInfo::float(
                concat!("c", $n, "_release"),
                concat!("Ch ", $n, " Release"),
                "Release",
                20.0,
                60000.0,
                6000.0,
                Unit::Ms,
            )
            .skewed(0.3)
            .help("Fade-out after the key"),
            pct(
                concat!("c", $n, "_velocity"),
                concat!("Ch ", $n, " Velocity"),
                "Velocity",
                50.0,
            )
            .help("How much velocity sets the level"),
            pct(
                concat!("c", $n, "_wheel"),
                concat!("Ch ", $n, " Wheel"),
                "Wheel",
                60.0,
            )
            .help("Mod wheel opens filter and Evolve"),
            ParamInfo::choice(
                concat!("c", $n, "_out"),
                concat!("Ch ", $n, " Output"),
                "Output",
                &OUT_MODES,
                0,
            )
            .help("Main mix, its own output, or both"),
        ]
    };
}

const MASTER_TABLE: [ParamInfo; MASTER_ROWS] = [
    ParamInfo::choice("patch", "Patch", "Patch", &NUMBERS, 0)
        .keep()
        .help("Patch in the set list (program change)"),
    ParamInfo::choice("scene", "Scene", "Scene", &SCENES, 0)
        .help("Scene 1 to 8, morphs over Morph"),
    ParamInfo::choice("morph", "Morph", "Morph", &MORPHS, 4).help("How long a scene change takes"),
    pct("darkness", "Darkness", "Dark", 40.0).help("Darker, deeper, wider, more worn"),
    ParamInfo::float("master", "Master", "Master", -60.0, 6.0, 0.0, Unit::Db)
        .skewed(2.2)
        .off_at_min()
        .help("Master level"),
    pct("tape", "Tape Saturation", "Tape", 25.0).help("Tape saturation on the master"),
    pct("wow", "Wow", "Wow", 15.0).help("Slow tape pitch wander"),
    pct("flutter", "Flutter", "Flutter", 10.0).help("Fast tape pitch flutter"),
    pct("hiss", "Hiss", "Hiss", 0.0).help("Tape hiss, off at zero"),
    pct("sweep", "Sweep", "Sweep", 0.0).help("Tempo-synced filter sweep depth"),
    ParamInfo::choice("sweep_rate", "Sweep Rate", "S.Rate", &SYNCS, 13)
        .help("Sweep cycle, 1/32 to 16 bars"),
    ParamInfo::float(
        "sweep_center",
        "Sweep Center",
        "Center",
        100.0,
        8000.0,
        900.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("Where the sweep sits"),
    pct("trem", "Tremolo", "Trem", 0.0).help("Tempo-synced tremolo depth"),
    ParamInfo::choice("trem_rate", "Tremolo Rate", "T.Rate", &SYNCS, 5)
        .help("Tremolo cycle, 1/32 to 16 bars"),
    ParamInfo::choice("delay_time", "Delay Time", "Time", &SYNCS, 9)
        .help("Delay time at the host tempo"),
    pct("delay_fb", "Delay Feedback", "Feedback", 45.0).help("Repeats"),
    pct("delay_tone", "Delay Tone", "D.Tone", 35.0).help("Darker to brighter repeats"),
    pct("delay_return", "Delay Return", "Delay", 60.0).help("Delay level in the mix"),
    pct("reverb_size", "Reverb Size", "Size", 85.0).help("From a chamber to a cavern"),
    ParamInfo::float(
        "reverb_decay",
        "Reverb Decay",
        "Decay",
        1000.0,
        30000.0,
        12000.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Reverb decay time"),
    pct("reverb_tone", "Reverb Tone", "R.Tone", 30.0).help("Darker to brighter reverb"),
    pct("reverb_return", "Reverb Return", "Reverb", 70.0).help("Reverb level in the mix"),
    pct("mod", "Modulation", "Mod", 15.0).help("Chorus or drift on the master"),
    ParamInfo::choice("mod_mode", "Mod Mode", "Mod", &MOD_MODES, 1).help("Chorus or slow drift"),
    pct("dist", "Distortion", "Dist", 0.0).help("Master distortion"),
    ParamInfo::float("width", "Width", "Width", 0.0, 150.0, 100.0, Unit::Percent)
        .help("Stereo width of the master"),
    ParamInfo::toggle("limiter", "Limiter", "Limit", true).help("Safety limiter on the master"),
    ParamInfo::choice("ks_zone", "Keyswitch Zone", "Keys", &KS_ZONES, 1)
        .keep()
        .help("Two octaves of keyswitches from here"),
    ParamInfo::choice("midi_ch", "MIDI Channel", "MIDI Ch", &MIDI_CHANNELS, 0)
        .keep()
        .help("MIDI channel to listen to"),
    ParamInfo::choice("pc_mode", "Program Change", "Prog Ch", &PC_MODES, 1)
        .keep()
        .help("Program change picks a patch or scene"),
    ParamInfo::choice("seed", "Seed", "Seed", &NUMBERS, 0).help("Same seed, same evolution"),
    ParamInfo::float("tempo", "Tempo", "Tempo", 30.0, 240.0, 70.0, Unit::None)
        .keep()
        .help("Tempo when no host tempo is given"),
    ParamInfo::choice("delay_mode", "Delay Mode", "D.Mode", &DELAY_MODES, 0)
        .help("Tape, digital or ping-pong repeats"),
];

const S1: [ParamInfo; CH_STRIDE] = strip!(1, SRC_DRONE, 0, false);
const S2: [ParamInfo; CH_STRIDE] = strip!(2, SRC_CHOIR, 3, false);
const S3: [ParamInfo; CH_STRIDE] = strip!(3, SRC_SUB, 0, false);
const S4: [ParamInfo; CH_STRIDE] = strip!(4, SRC_METAL, 0, true);
const S5: [ParamInfo; CH_STRIDE] = strip!(5, SRC_STRINGS, 0, true);
const S6: [ParamInfo; CH_STRIDE] = strip!(6, SRC_TEXTURE, 0, true);

const fn build() -> [ParamInfo; COUNT] {
    let mut t = [MASTER_TABLE[0]; COUNT];
    let mut i = 0;
    while i < MASTER_ROWS {
        t[i] = MASTER_TABLE[i];
        i += 1;
    }
    let strips = [S1, S2, S3, S4, S5, S6];
    let mut c = 0;
    while c < CHANNELS {
        let mut r = 0;
        while r < CH_STRIDE {
            t[ch(c, r)] = strips[c][r];
            r += 1;
        }
        c += 1;
    }
    t
}

pub static PARAMS: [ParamInfo; COUNT] = build();

/// Rows a scene stores and morphs (offsets inside a strip), and the
/// master rows it stores. Sources, voices, keys and play modes belong to
/// the patch, not to a scene.
pub const SCENE_CH_ROWS: [usize; 12] = [
    C_CHARACTER,
    C_MOTION,
    C_EVOLVE,
    C_CUTOFF,
    C_LOWCUT,
    C_DRIVE,
    C_TAPE,
    C_PAN,
    C_LEVEL,
    C_SEND_A,
    C_SEND_B,
    C_MUTE,
];
pub const SCENE_MASTER_ROWS: [usize; 14] = [
    DARKNESS,
    TAPE,
    WOW,
    FLUTTER,
    HISS,
    SWEEP,
    SWEEP_CENTER,
    TREM,
    DELAY_FB,
    DELAY_RETURN,
    REVERB_SIZE,
    REVERB_RETURN,
    MOD,
    DIST,
];
/// Parameter ids one scene holds, in storage order.
pub const SCENE_LEN: usize = SCENE_CH_ROWS.len() * CHANNELS + SCENE_MASTER_ROWS.len();

pub const fn scene_ids() -> [usize; SCENE_LEN] {
    let mut out = [0; SCENE_LEN];
    let mut k = 0;
    let mut c = 0;
    while c < CHANNELS {
        let mut r = 0;
        while r < SCENE_CH_ROWS.len() {
            out[k] = ch(c, SCENE_CH_ROWS[r]);
            k += 1;
            r += 1;
        }
        c += 1;
    }
    let mut m = 0;
    while m < SCENE_MASTER_ROWS.len() {
        out[k] = SCENE_MASTER_ROWS[m];
        k += 1;
        m += 1;
    }
    out
}
pub static SCENE_IDS: [usize; SCENE_LEN] = scene_ids();

/// Data words (`Plugin::data_len`): per scene a "stored" word and its
/// values (f32 bits), then the MIDI learn table.
pub const SCENE_COUNT: usize = 8;
pub const SCENE_WORDS: usize = 1 + SCENE_LEN;
/// MIDI learn: `LEARN_SLOTS` words, each (cc + 1) << 16 | param id, 0 when free.
pub const LEARN_SLOTS: usize = 32;
pub const LEARN_BASE: usize = SCENE_COUNT * SCENE_WORDS;
pub const DATA_LEN: usize = LEARN_BASE + LEARN_SLOTS;

/// Text slots: one sample file per channel, the set list file and a
/// scratch slot for names typed in the LCD.
pub const STR_SAMPLE: usize = 0;
pub const STR_SET: usize = 6;
pub const STR_ENTRY: usize = 7;
pub const STR_COUNT: usize = 8;
