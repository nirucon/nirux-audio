//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
//!
//! The master and performance rows come first, then six channel strips of
//! `CH_STRIDE` rows each (`ch(c, row)` gives the id).
use crate::names::{NOTE_NAMES, NUMBERS, SEMITONES};
use niruaudio::param::{ParamInfo, Unit};

pub const SOURCES: [&str; 10] = [
    "Drone", "Choir", "Strings", "Brass", "Metal", "Sub", "Texture", "Sample", "Input", "Ambience",
];
pub const SRC_DRONE: usize = 0;
pub const SRC_CHOIR: usize = 1;
pub const SRC_STRINGS: usize = 2;
pub const SRC_BRASS: usize = 3;
pub const SRC_METAL: usize = 4;
pub const SRC_SUB: usize = 5;
pub const SRC_TEXTURE: usize = 6;
pub const SRC_SAMPLE: usize = 7;
pub const SRC_INPUT: usize = 8;
/// The ambience layers (0.23), appended after Input.
pub const SRC_AMBIENCE: usize = 9;

/// The voice (variant) names of each source, six per source.
pub const VOICE_NAMES: [[&str; 6]; 10] = [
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
    ["Stereo", "Mono", "Left", "Right", "Keyed", "Keyed mono"],
    crate::ambience::LAYERS,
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
/// First key of each `KS_ZONES` entry (the zone is two octaves and four
/// keys: the last four run, fill, mute and vary PULSE).
pub const KS_ROOTS: [u8; 5] = [0, 0, 12, 24, 36];
pub const KS_KEYS: usize = 28;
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
/// The rows of 0.18 (master and the six strips).
pub const BASE_COUNT: usize = MASTER_ROWS + CHANNELS * CH_STRIDE;

// Rows added in 0.19, after the 0.18 table: the new master rows, then
// `CX_STRIDE` more rows per channel (`cx(c, row)` gives the id).
pub const DISTANCE: usize = BASE_COUNT;
pub const SHIMMER: usize = BASE_COUNT + 1;
pub const FREEZE: usize = BASE_COUNT + 2;
pub const SPACE: usize = BASE_COUNT + 3;
pub const SPACE_MIX: usize = BASE_COUNT + 4;
pub const BREATH: usize = BASE_COUNT + 5;
pub const BREATH_RATE: usize = BASE_COUNT + 6;
pub const IN_GAIN: usize = BASE_COUNT + 7;
pub const IN_GATE: usize = BASE_COUNT + 8;
pub const RS_SOURCE: usize = BASE_COUNT + 9;
pub const RS_DEST: usize = BASE_COUNT + 10;
pub const RS_BARS: usize = BASE_COUNT + 11;
pub const MASTER2_ROWS: usize = 12;
pub const CX_BASE: usize = BASE_COUNT + MASTER2_ROWS;
pub const CX_FX: usize = 0;
pub const CX_AMOUNT: usize = 1;
pub const CX_COLOR: usize = 2;
pub const CX_FX_MIX: usize = 3;
pub const CX_STRETCH: usize = 4;
pub const CX_STRIDE: usize = 5;
pub const CX_END: usize = CX_BASE + CHANNELS * CX_STRIDE;

// ------------------------------------------------------------- PULSE (0.19)

pub use niruaudio::engines::beat::pulse::{PULSE_NAMES, PULSE_VARIANT_NAMES, PULSE_VOICES};

/// PULSE's own rows (the rhythm channel and its bus).
pub const P_RUN: usize = CX_END;
pub const P_LEVEL: usize = CX_END + 1;
pub const P_MUTE: usize = CX_END + 2;
pub const P_SWING: usize = CX_END + 3;
pub const P_HUMAN: usize = CX_END + 4;
pub const P_VAR: usize = CX_END + 5;
pub const P_FILL: usize = CX_END + 6;
pub const P_NOTES: usize = CX_END + 7;
pub const P_SEND_A: usize = CX_END + 8;
pub const P_SEND_B: usize = CX_END + 9;
pub const P_SAT_KIND: usize = CX_END + 10;
pub const P_SAT: usize = CX_END + 11;
pub const P_BITS: usize = CX_END + 12;
pub const P_RATE: usize = CX_END + 13;
pub const P_WEAR: usize = CX_END + 14;
pub const P_PUMP: usize = CX_END + 15;
pub const P_CRUSH: usize = CX_END + 16;
pub const P_CUTOFF: usize = CX_END + 17;
pub const P_RESO: usize = CX_END + 18;
pub const P_SWEEP: usize = CX_END + 19;
pub const P_SWEEP_RATE: usize = CX_END + 20;
pub const P_ROOM: usize = CX_END + 21;
pub const P_SOFTEN: usize = CX_END + 22;
pub const P_FX: usize = CX_END + 23;
pub const P_FX_AMOUNT: usize = CX_END + 24;
pub const P_FX_COLOR: usize = CX_END + 25;
pub const P_FX_MIX: usize = CX_END + 26;
pub const P_ROWS: usize = 27;

/// Per PULSE voice: rows of `pv(v, row)`.
pub const PV_BASE: usize = CX_END + P_ROWS;
pub const PV_VARIANT: usize = 0;
pub const PV_TUNE: usize = 1;
pub const PV_DECAY: usize = 2;
pub const PV_TONE: usize = 3;
pub const PV_DRIVE: usize = 4;
pub const PV_PAN: usize = 5;
pub const PV_LEVEL: usize = 6;
pub const PV_MUTE: usize = 7;
pub const PV_CHOKE: usize = 8;
pub const PV_VEL: usize = 9;
pub const PV_FX: usize = 10;
pub const PV_STRIDE: usize = 11;

/// The id of row `row` of PULSE voice `v`.
#[inline]
pub const fn pv(v: usize, row: usize) -> usize {
    PV_BASE + v * PV_STRIDE + row
}

/// 0.20 rows, appended after the PULSE voices.
pub const P2_BASE: usize = PV_BASE + PULSE_VOICES * PV_STRIDE;
/// PULSE's output (`OUT_MODES`): the main mix, its own (the 7th aux
/// output, "PULSE") or both.
pub const P_OUT: usize = P2_BASE;
pub const P2_ROWS: usize = 1;

/// 0.21 rows, appended after the 0.20 rows: RITUAL (the self-evolving
/// performance) and KEY (global harmony).
pub const P3_BASE: usize = P2_BASE + P2_ROWS;
/// RITUAL on or off (a rig setting, like the keyswitch zone: a patch
/// change keeps it).
pub const R_ON: usize = P3_BASE;
/// The arc's length (`R_LENGTHS`, minutes).
pub const R_LENGTH: usize = P3_BASE + 1;
/// How much happens: how often a phrase brings a change, how many
/// channels move at once and how short the fades and morphs are.
pub const R_ACTIVITY: usize = P3_BASE + 2;
/// The arc's shape (`R_ARCS`).
pub const R_ARC: usize = P3_BASE + 3;
/// The ritual's own seed: the same seed, the same performance.
pub const R_SEED: usize = P3_BASE + 4;
/// What RITUAL plays itself (`R_PLAYS`): nothing, the root, or a chord
/// from the mode.
pub const R_PLAY: usize = P3_BASE + 5;
/// What happens at the end of the arc (`R_ENDS`).
pub const R_END: usize = P3_BASE + 6;
/// KEY (`KEY_MODES`): Off, or what to do with a key off the scale.
pub const K_ON: usize = P3_BASE + 7;
pub const K_ROOT: usize = P3_BASE + 8;
pub const K_MODE: usize = P3_BASE + 9;
/// Chord mode (`CHORDS`): one key plays a voicing from the mode.
pub const K_CHORD: usize = P3_BASE + 10;
/// Slow harmonic drift: the chord wanders within the mode.
pub const K_DRIFT: usize = P3_BASE + 11;
pub const P3_ROWS: usize = 12;

/// 0.22 rows, appended after the 0.21 rows: DESCENT (the macro) and the
/// six decaying loopers (rig settings: a patch change keeps them and the
/// loops play on).
pub const P4_BASE: usize = P3_BASE + P3_ROWS;
/// DESCENT 0..100 %: the patch's mapping (`descent::Map`) at that depth.
pub const DESCENT: usize = P4_BASE;
/// Per looper: rows of `lp(c, row)`.
pub const LP_BASE: usize = P4_BASE + 1;
/// The loop's state (`looper::LOOP_STATES`): Empty clears it.
pub const LP_STATE: usize = 0;
/// Bars to record (`looper::LOOP_BARS`).
pub const LP_BARS: usize = 1;
/// What it records (`looper::LOOP_SOURCES`): the channel, the input or the
/// mix.
pub const LP_SOURCE: usize = 2;
/// How much each pass wears the loop.
pub const LP_DECAY: usize = 3;
/// How it wears (`looper::LOOP_CHARS`).
pub const LP_CHAR: usize = 4;
/// Hold: the loop stops wearing.
pub const LP_HOLD: usize = 5;
pub const LP_LEVEL: usize = 6;
pub const LP_STRIDE: usize = 7;
pub const P4_ROWS: usize = 1 + CHANNELS * LP_STRIDE;

/// 0.23 rows, appended after the 0.22 rows: REGISTER (a global
/// transpose at note level with a ceiling and a floor), RITUAL's sink and
/// DESCENT's register depth. Patch settings. A patch without them (every
/// patch, set and state from before 0.23) follows the app's default
/// register (`register::Defaults`).
pub const P5_BASE: usize = P4_BASE + P4_ROWS;
/// Off: the app's default register, ceiling and floor; on: the patch's
/// own (the next four rows).
pub const REG_OWN: usize = P5_BASE;
/// The register in `REG_UNIT`s (`SEMITONES` -24..+24, index 24 is 0).
pub const REG_AMOUNT: usize = P5_BASE + 1;
/// `REG_UNITS`: semitones, octaves or scale steps.
pub const REG_UNIT: usize = P5_BASE + 2;
/// The ceiling (`REG_CEILS`, C2 to C8) and the floor (`REG_FLOORS`, C-1
/// to C4): notes fold by octaves into this range.
pub const REG_CEIL: usize = P5_BASE + 3;
pub const REG_FLOOR: usize = P5_BASE + 4;
/// RITUAL lowers the register through the arc by this many scale steps
/// (`R_SINKS`), on the arcs `R_SINK_ARCS` says.
pub const R_SINK: usize = P5_BASE + 5;
pub const R_SINK_ARCS: usize = P5_BASE + 6;
/// DESCENT at 100 % lowers the register by this many scale steps
/// (`REG_DESCS`).
pub const REG_DESC: usize = P5_BASE + 7;
pub const P5_ROWS: usize = 8;

pub const COUNT: usize = P5_BASE + P5_ROWS;

pub const REG_UNITS: [&str; 3] = ["Semitones", "Octaves", "Scale steps"];
/// The first note of `REG_CEILS` and `REG_FLOORS`.
pub const REG_CEIL_LO: u8 = 36;
pub const REG_FLOOR_LO: u8 = 0;
pub const REG_CEILS: &[&str] = NOTE_NAMES.split_at(36).1.split_at(73).0;
pub const REG_FLOORS: &[&str] = NOTE_NAMES.split_at(61).0;
pub const R_SINKS: [&str; 7] = [
    "Off",
    "2 steps",
    "3 steps",
    "5 steps",
    "An octave",
    "10 steps",
    "2 octaves",
];
/// Scale steps of each `R_SINKS` choice (an octave is 7 steps of a
/// seven-note mode).
pub const R_SINK_STEPS: [i32; 7] = [0, 2, 3, 5, 7, 10, 14];
pub const R_SINK_ARC_NAMES: [&str; 2] = ["Fall and Tide", "Every arc"];
pub const REG_DESCS: [&str; 6] = [
    "Off",
    "1 step",
    "2 steps",
    "3 steps",
    "5 steps",
    "An octave",
];
pub const REG_DESC_STEPS: [i32; 6] = [0, 1, 2, 3, 5, 7];

/// Looper `c`'s row.
pub const fn lp(c: usize, row: usize) -> usize {
    LP_BASE + c * LP_STRIDE + row
}

pub const R_LENGTHS: [&str; 7] = [
    "10 min", "15 min", "20 min", "25 min", "30 min", "35 min", "40 min",
];
/// Minutes per `R_LENGTHS` entry.
pub const R_LENGTH_MIN: [f64; 7] = [10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0];
pub const R_ARCS: [&str; 5] = ["Rise", "Arc", "Plateau", "Fall", "Tide"];
pub const R_PLAYS: [&str; 3] = ["Off", "Root", "Chord"];
pub const R_ENDS: [&str; 3] = ["Hold", "Repeat", "Next patch"];
pub const KEY_MODES: [&str; 3] = ["Off", "Snap", "Ignore"];
pub const ROOTS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
pub use crate::harmony::{CHORDS, MODES};

pub const RUN_NAMES: [&str; 2] = ["Stop", "Play"];
pub const VAR_NAMES: [&str; 4] = ["Off", "On", "Every 2nd bar", "Every 4th bar"];
pub const FILL_NAMES: [&str; 4] = ["Off", "Every 4 bars", "Every 8 bars", "Every 16 bars"];
pub const FILL_BARS: [i64; 4] = [0, 4, 8, 16];
pub const NOTE_ROOTS: [&str; 5] = ["Off", "C0", "C1", "C2", "C3"];
/// First note of each `NOTE_ROOTS` entry (eight notes play the voices).
pub const NOTE_ROOT_KEYS: [u8; 5] = [0, 12, 24, 36, 48];
pub const SAT_KINDS: [&str; 2] = ["Tape", "Tube"];
pub const BITS_NAMES: [&str; 3] = ["Off", "12-bit", "8-bit"];
pub const RATE_NAMES: [&str; 4] = ["Off", "26 kHz", "22 kHz", "11 kHz"];
pub const CHOKES: [&str; 4] = ["None", "A", "B", "C"];

/// The id of 0.19 row `row` of channel `c`.
#[inline]
pub const fn cx(c: usize, row: usize) -> usize {
    CX_BASE + c * CX_STRIDE + row
}

pub const FX_NAMES: [&str; 10] = [
    "Off",
    "Grain Cloud",
    "Abyss Pitch",
    "Metal",
    "Ritual Voice",
    "Reverse Swell",
    "Spectral Freeze",
    "Ring Mod",
    "Wavefolder",
    "Decay",
];
pub const FX_OFF: usize = 0;
pub const FX_GRAIN: usize = 1;
pub const FX_ABYSS: usize = 2;
pub const FX_METAL: usize = 3;
pub const FX_VOICE: usize = 4;
pub const FX_REVERSE: usize = 5;
pub const FX_SPECTRAL: usize = 6;
pub const FX_RING: usize = 7;
pub const FX_FOLD: usize = 8;
pub const FX_DECAY: usize = 9;
pub const FREEZES: [&str; 3] = ["Off", "Reverb", "Mix"];
pub const SPACES: [&str; 6] = [
    "Off",
    "Cistern",
    "Crypt",
    "Iron Tank",
    "Cathedral",
    "User IR",
];
pub const RS_SOURCES: [&str; 8] = [
    "Ch 1", "Ch 2", "Ch 3", "Ch 4", "Ch 5", "Ch 6", "Master", "Input",
];
pub const CH_NAMES: [&str; 6] = ["Ch 1", "Ch 2", "Ch 3", "Ch 4", "Ch 5", "Ch 6"];
pub const RS_BAR_NAMES: [&str; 5] = ["1 bar", "2 bars", "4 bars", "8 bars", "16 bars"];
pub const RS_BAR_COUNT: [u32; 5] = [1, 2, 4, 8, 16];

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
const S2: [ParamInfo; CH_STRIDE] = strip!(2, SRC_CHOIR, 3, true);
const S3: [ParamInfo; CH_STRIDE] = strip!(3, SRC_SUB, 0, false);
const S4: [ParamInfo; CH_STRIDE] = strip!(4, SRC_METAL, 0, true);
const S5: [ParamInfo; CH_STRIDE] = strip!(5, SRC_STRINGS, 0, true);
const S6: [ParamInfo; CH_STRIDE] = strip!(6, SRC_TEXTURE, 0, true);

const MASTER2_TABLE: [ParamInfo; MASTER2_ROWS] = [
    pct("distance", "Distance", "Distance", 0.0).help("Push everything far away"),
    pct("shimmer", "Shimmer Down", "Shimmer", 0.0).help("Reverb falling an octave each time"),
    ParamInfo::choice("freeze", "Freeze", "Freeze", &FREEZES, 0)
        .help("Hold the reverb or the mix to play over"),
    ParamInfo::choice("space", "Space", "Space", &SPACES, 0).help("A convolved room on the master"),
    pct("space_mix", "Space Mix", "Space", 35.0).help("How much of the room you hear"),
    pct("breath", "Breath", "Breath", 0.0).help("A slow pump in time, like breathing"),
    ParamInfo::choice("breath_rate", "Breath Rate", "B.Rate", &SYNCS, 11)
        .help("One breath, 1/32 to 16 bars"),
    ParamInfo::float(
        "in_gain",
        "Input Gain",
        "In Gain",
        -24.0,
        24.0,
        0.0,
        Unit::Db,
    )
    .help("Level of the audio input"),
    ParamInfo::float(
        "in_gate",
        "Input Gate",
        "In Gate",
        -80.0,
        -20.0,
        -80.0,
        Unit::Db,
    )
    .off_at_min()
    .help("Silence the input below this level"),
    ParamInfo::choice("rs_source", "Resample Source", "Rec From", &RS_SOURCES, 6)
        .keep()
        .help("What Resample records"),
    ParamInfo::choice("rs_dest", "Resample Target", "Rec To", &CH_NAMES, 5)
        .keep()
        .help("The channel that gets the loop"),
    ParamInfo::choice("rs_bars", "Resample Length", "Rec Len", &RS_BAR_NAMES, 2)
        .keep()
        .help("How many bars Resample records"),
];

macro_rules! strip2 {
    ($n:literal) => {
        [
            ParamInfo::choice(
                concat!("c", $n, "_fx"),
                concat!("Ch ", $n, " FX"),
                "FX",
                &FX_NAMES,
                0,
            )
            .help("One effect on this channel"),
            pct(
                concat!("c", $n, "_fx_amount"),
                concat!("Ch ", $n, " FX Amount"),
                "Amount",
                50.0,
            )
            .help("The effect's main control"),
            pct(
                concat!("c", $n, "_fx_color"),
                concat!("Ch ", $n, " FX Color"),
                "Color",
                50.0,
            )
            .help("The effect's second control"),
            pct(
                concat!("c", $n, "_fx_mix"),
                concat!("Ch ", $n, " FX Mix"),
                "FX Mix",
                50.0,
            )
            .help("Dry to effect"),
            ParamInfo::float(
                concat!("c", $n, "_stretch"),
                concat!("Ch ", $n, " Stretch"),
                "Stretch",
                1.0,
                50.0,
                1.0,
                Unit::None,
            )
            .skewed(0.35)
            .off_at_min()
            .help("Sample time stretch, 2x to 50x"),
        ]
    };
}
const X1: [ParamInfo; CX_STRIDE] = strip2!(1);
const X2: [ParamInfo; CX_STRIDE] = strip2!(2);
const X3: [ParamInfo; CX_STRIDE] = strip2!(3);
const X4: [ParamInfo; CX_STRIDE] = strip2!(4);
const X5: [ParamInfo; CX_STRIDE] = strip2!(5);
const X6: [ParamInfo; CX_STRIDE] = strip2!(6);

const fn build() -> [ParamInfo; CX_END] {
    let mut t = [MASTER_TABLE[0]; CX_END];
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
    let mut i = 0;
    while i < MASTER2_ROWS {
        t[BASE_COUNT + i] = MASTER2_TABLE[i];
        i += 1;
    }
    let extra = [X1, X2, X3, X4, X5, X6];
    let mut c = 0;
    while c < CHANNELS {
        let mut r = 0;
        while r < CX_STRIDE {
            t[cx(c, r)] = extra[c][r];
            r += 1;
        }
        c += 1;
    }
    t
}

const P_TABLE: [ParamInfo; P_ROWS] = [
    ParamInfo::choice("pulse_run", "PULSE Run", "Run", &RUN_NAMES, 1)
        .help("Play with the transport, or stop"),
    ParamInfo::float(
        "pulse_level",
        "PULSE Level",
        "Level",
        -60.0,
        6.0,
        -6.0,
        Unit::Db,
    )
    .skewed(2.2)
    .off_at_min()
    .help("The rhythm channel's level"),
    ParamInfo::toggle("pulse_mute", "PULSE Mute", "Mute", false).help("Mute the rhythm"),
    pct("pulse_swing", "PULSE Swing", "Swing", 0.0).help("Every second step later"),
    pct("pulse_human", "PULSE Humanize", "Human", 20.0).help("Timing and velocity drift"),
    ParamInfo::choice("pulse_var", "PULSE Variation", "Var", &VAR_NAMES, 0)
        .help("The variation instead of the scene's"),
    ParamInfo::choice("pulse_fill", "PULSE Auto Fill", "Fill", &FILL_NAMES, 0)
        .help("The fill on the last of 4, 8, 16 bars"),
    ParamInfo::choice("pulse_notes", "PULSE Notes", "Notes", &NOTE_ROOTS, 0)
        .help("Eight keys from here play the voices"),
    pct("pulse_send_a", "PULSE Delay Send", "Delay", 0.0).help("Send to the master delay"),
    pct("pulse_send_b", "PULSE Reverb Send", "Reverb", 20.0).help("Send to the master reverb"),
    ParamInfo::choice(
        "pulse_sat_kind",
        "PULSE Saturation Type",
        "Sat Type",
        &SAT_KINDS,
        0,
    )
    .help("Tape or tube saturation on the drum bus"),
    pct("pulse_sat", "PULSE Saturation", "Saturate", 0.0).help("Drum bus saturation"),
    ParamInfo::choice("pulse_bits", "PULSE Bits", "Bits", &BITS_NAMES, 0)
        .help("An old sampler's 12 or 8 bits"),
    ParamInfo::choice("pulse_rate", "PULSE Sample Rate", "S.Rate", &RATE_NAMES, 0)
        .help("An old sampler's rate and filter"),
    pct("pulse_wear", "PULSE Tape Wear", "Wear", 0.0).help("Cassette wow, flutter and dropouts"),
    pct("pulse_pump", "PULSE Pump", "Pump", 0.0).help("Lo-fi compressor, glue to pumping"),
    pct("pulse_crush", "PULSE Crush", "Crush", 0.0).help("Bitcrush and decimate"),
    pct("pulse_cutoff", "PULSE Filter", "Filter", 100.0).help("A resonant low-pass on the drums"),
    pct("pulse_reso", "PULSE Resonance", "Reso", 0.0).help("The filter's resonance"),
    pct("pulse_sweep", "PULSE Sweep", "Sweep", 0.0).help("The filter sweeps in time"),
    ParamInfo::choice(
        "pulse_sweep_rate",
        "PULSE Sweep Rate",
        "Sw.Rate",
        &SYNCS,
        12,
    )
    .help("One sweep, 1/32 to 16 bars"),
    pct("pulse_room", "PULSE Room", "Room", 0.0).help("A short room around the drums"),
    pct("pulse_soften", "PULSE Soften", "Soften", 0.0)
        .help("Rounds the attacks, for drums far away"),
    ParamInfo::choice("pulse_fx", "PULSE FX", "FX", &FX_NAMES, 0)
        .help("An effect for each voice's FX send"),
    pct("pulse_fx_amount", "PULSE FX Amount", "Amount", 50.0).help("The effect's main control"),
    pct("pulse_fx_color", "PULSE FX Color", "Color", 50.0).help("The effect's second control"),
    pct("pulse_fx_mix", "PULSE FX Mix", "FX Mix", 100.0).help("Dry to effect, of what is sent"),
];

macro_rules! pvoice {
    ($n:literal, $pan:expr, $lvl:expr) => {
        [
            ParamInfo::choice(
                concat!("p", $n, "_variant"),
                concat!("PULSE ", $n, " Sound"),
                "Sound",
                &PULSE_VARIANT_NAMES[$n - 1],
                0,
            )
            .help("The voice's synthesized sound"),
            ParamInfo::float(
                concat!("p", $n, "_tune"),
                concat!("PULSE ", $n, " Tune"),
                "Tune",
                -24.0,
                24.0,
                0.0,
                Unit::Signed,
            )
            .help("Tune in semitones"),
            pct(
                concat!("p", $n, "_decay"),
                concat!("PULSE ", $n, " Decay"),
                "Decay",
                50.0,
            )
            .help("Shorter or longer"),
            pct(
                concat!("p", $n, "_tone"),
                concat!("PULSE ", $n, " Tone"),
                "Tone",
                50.0,
            )
            .help("Darker or brighter"),
            pct(
                concat!("p", $n, "_drive"),
                concat!("PULSE ", $n, " Drive"),
                "Drive",
                0.0,
            )
            .help("Saturation on this voice"),
            ParamInfo::float(
                concat!("p", $n, "_pan"),
                concat!("PULSE ", $n, " Pan"),
                "Pan",
                -100.0,
                100.0,
                $pan,
                Unit::Signed,
            )
            .help("Left to right"),
            ParamInfo::float(
                concat!("p", $n, "_level"),
                concat!("PULSE ", $n, " Level"),
                "Level",
                -60.0,
                6.0,
                $lvl,
                Unit::Db,
            )
            .skewed(2.2)
            .off_at_min()
            .help("The voice's level"),
            ParamInfo::toggle(
                concat!("p", $n, "_mute"),
                concat!("PULSE ", $n, " Mute"),
                "Mute",
                false,
            )
            .help("Mute the voice"),
            ParamInfo::choice(
                concat!("p", $n, "_choke"),
                concat!("PULSE ", $n, " Choke"),
                "Choke",
                &CHOKES,
                0,
            )
            .help("Voices in one group cut each other"),
            pct(
                concat!("p", $n, "_vel"),
                concat!("PULSE ", $n, " Velocity"),
                "Velocity",
                70.0,
            )
            .help("How much velocity changes the level"),
            pct(
                concat!("p", $n, "_fx"),
                concat!("PULSE ", $n, " FX Send"),
                "FX Send",
                0.0,
            )
            .help("This voice into the PULSE FX"),
        ]
    };
}
const V1: [ParamInfo; PV_STRIDE] = pvoice!(1, 0.0, -6.0);
const V2: [ParamInfo; PV_STRIDE] = pvoice!(2, 0.0, -6.0);
const V3: [ParamInfo; PV_STRIDE] = pvoice!(3, -15.0, -6.0);
const V4: [ParamInfo; PV_STRIDE] = pvoice!(4, 25.0, -9.0);
const V5: [ParamInfo; PV_STRIDE] = pvoice!(5, -25.0, -9.0);
const V6: [ParamInfo; PV_STRIDE] = pvoice!(6, 0.0, -6.0);
const V7: [ParamInfo; PV_STRIDE] = pvoice!(7, 15.0, -9.0);
const V8: [ParamInfo; PV_STRIDE] = pvoice!(8, 0.0, -6.0);

const fn build_all() -> [ParamInfo; COUNT] {
    let base = build();
    let mut t = [MASTER_TABLE[0]; COUNT];
    let mut i = 0;
    while i < CX_END {
        t[i] = base[i];
        i += 1;
    }
    let mut i = 0;
    while i < P_ROWS {
        t[CX_END + i] = P_TABLE[i];
        i += 1;
    }
    let vs = [V1, V2, V3, V4, V5, V6, V7, V8];
    let mut v = 0;
    while v < PULSE_VOICES {
        let mut r = 0;
        while r < PV_STRIDE {
            t[pv(v, r)] = vs[v][r];
            r += 1;
        }
        v += 1;
    }
    let mut i = 0;
    while i < P2_ROWS {
        t[P2_BASE + i] = P2_TABLE[i];
        i += 1;
    }
    let mut i = 0;
    while i < P3_ROWS {
        t[P3_BASE + i] = P3_TABLE[i];
        i += 1;
    }
    t[DESCENT] =
        pct("descent", "Descent", "Descent", 0.0).help("Takes the patch down, all at once");
    let mut i = 0;
    while i < P5_ROWS {
        t[P5_BASE + i] = P5_TABLE[i];
        i += 1;
    }
    let loops = [L1, L2, L3, L4, L5, L6];
    let mut c = 0;
    while c < CHANNELS {
        let mut r = 0;
        while r < LP_STRIDE {
            t[lp(c, r)] = loops[c][r];
            r += 1;
        }
        c += 1;
    }
    t
}

/// One looper's rows (`LP_*`), all rig settings.
macro_rules! looper_rows {
    ($n:literal) => {
        [
            ParamInfo::choice(
                concat!("l", $n, "_state"),
                concat!("Loop ", $n),
                "Loop",
                &crate::looper::LOOP_STATES,
                0,
            )
            .keep()
            .help("Record, play, overdub, stop"),
            ParamInfo::choice(
                concat!("l", $n, "_bars"),
                concat!("Loop ", $n, " Bars"),
                "Bars",
                &crate::looper::LOOP_BARS,
                2,
            )
            .keep()
            .help("How many bars it records"),
            ParamInfo::choice(
                concat!("l", $n, "_source"),
                concat!("Loop ", $n, " Source"),
                "Source",
                &crate::looper::LOOP_SOURCES,
                0,
            )
            .keep()
            .help("Records the channel, input or mix"),
            pct(
                concat!("l", $n, "_decay"),
                concat!("Loop ", $n, " Decay"),
                "Decay",
                35.0,
            )
            .keep()
            .help("How much each pass wears it"),
            ParamInfo::choice(
                concat!("l", $n, "_char"),
                concat!("Loop ", $n, " Character"),
                "Wear",
                &crate::looper::LOOP_CHARS,
                0,
            )
            .keep()
            .help("How it wears: tape, dust..."),
            ParamInfo::toggle(
                concat!("l", $n, "_hold"),
                concat!("Loop ", $n, " Hold"),
                "Hold",
                false,
            )
            .keep()
            .help("The loop stops wearing"),
            ParamInfo::float(
                concat!("l", $n, "_level"),
                concat!("Loop ", $n, " Level"),
                "Level",
                -60.0,
                6.0,
                0.0,
                Unit::Db,
            )
            .skewed(2.2)
            .off_at_min()
            .keep()
            .help("The loop's level"),
        ]
    };
}
const L1: [ParamInfo; LP_STRIDE] = looper_rows!(1);
const L2: [ParamInfo; LP_STRIDE] = looper_rows!(2);
const L3: [ParamInfo; LP_STRIDE] = looper_rows!(3);
const L4: [ParamInfo; LP_STRIDE] = looper_rows!(4);
const L5: [ParamInfo; LP_STRIDE] = looper_rows!(5);
const L6: [ParamInfo; LP_STRIDE] = looper_rows!(6);

/// The 0.21 rows (`P3_BASE`), in id order. Their defaults leave a patch
/// as it was: RITUAL off, KEY off.
const P3_TABLE: [ParamInfo; P3_ROWS] = [
    ParamInfo::toggle("ritual", "Ritual", "Ritual", false)
        .keep()
        .help("Plays the scenes on its own"),
    ParamInfo::choice("ritual_length", "Ritual Length", "Length", &R_LENGTHS, 2)
        .help("How long the ritual's arc lasts"),
    pct("ritual_activity", "Ritual Activity", "Activity", 40.0).help("How much changes, how fast"),
    ParamInfo::choice("ritual_arc", "Ritual Arc", "Arc", &R_ARCS, 1)
        .help("The shape of the ritual's arc"),
    ParamInfo::choice("ritual_seed", "Ritual Seed", "R.Seed", &NUMBERS, 0)
        .help("Same seed, same ritual"),
    ParamInfo::choice("ritual_play", "Ritual Play", "R.Play", &R_PLAYS, 2)
        .help("What the ritual plays itself"),
    ParamInfo::choice("ritual_end", "Ritual End", "R.End", &R_ENDS, 0)
        .help("At the end: hold, repeat or next"),
    ParamInfo::choice("key", "Key", "Key", &KEY_MODES, 0).help("Keys in the key: snap or ignore"),
    ParamInfo::choice("key_root", "Key Root", "Root", &ROOTS, 2).help("The key's root note"),
    ParamInfo::choice("key_mode", "Key Mode", "Mode", &MODES, 0).help("The scale of the key"),
    ParamInfo::choice("key_chord", "Chord", "Chord", &CHORDS, 0)
        .help("One key plays a dark voicing"),
    pct("key_drift", "Harmonic Drift", "Drift", 0.0).help("The chord wanders in the mode"),
];

/// The 0.23 rows (`P5_BASE`), in id order. Their defaults follow the
/// app's default register; sink and DESCENT's register are off.
const P5_TABLE: [ParamInfo; P5_ROWS] = [
    ParamInfo::toggle("register_own", "Own Register", "Own", false)
        .help("Own register, or the app default"),
    ParamInfo::choice("register", "Register", "Register", &SEMITONES, 24)
        .help("Moves every note up or down, in key"),
    ParamInfo::choice("register_unit", "Register Unit", "Unit", &REG_UNITS, 0)
        .help("Semitones, octaves or scale steps"),
    ParamInfo::choice("register_ceiling", "Ceiling", "Ceiling", REG_CEILS, 24)
        .help("Notes above it fold down an octave"),
    ParamInfo::choice("register_floor", "Floor", "Floor", REG_FLOORS, 24)
        .help("Notes below it fold up an octave"),
    ParamInfo::choice("ritual_sink", "Ritual Sink", "Sink", &R_SINKS, 0)
        .help("RITUAL lowers notes through the arc"),
    ParamInfo::choice(
        "ritual_sink_arcs",
        "Sink Arcs",
        "Sinks",
        &R_SINK_ARC_NAMES,
        0,
    )
    .help("The arcs that sink"),
    ParamInfo::choice(
        "descent_register",
        "Descent Register",
        "D.Reg",
        &REG_DESCS,
        0,
    )
    .help("DESCENT lowers the notes in steps"),
];

/// The 0.20 rows (`P2_BASE`), in id order.
const P2_TABLE: [ParamInfo; P2_ROWS] =
    [
        ParamInfo::choice("pulse_out", "PULSE Output", "Output", &OUT_MODES, 0)
            .help("Main mix, the PULSE output, or both"),
    ];

pub static PARAMS: [ParamInfo; COUNT] = build_all();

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
/// MIDI routing (0.19): one word per target (channels 1 to 6, then the
/// global controls): 0 = as before (every MIDI channel, through the MIDI
/// Channel filter), else bit k = MIDI channel k + 1, bit 16 = any channel.
pub const ROUTE_BASE: usize = LEARN_BASE + LEARN_SLOTS;
pub const ROUTE_TARGETS: usize = CHANNELS + 2;
/// PULSE's routing word (its live notes, run, fill).
pub const ROUTE_PULSE: usize = CHANNELS;
pub const ROUTE_GLOBAL: usize = CHANNELS + 1;
pub const ROUTE_ANY: u32 = 1 << 16;
/// Triggers (0.19): two words per channel. Word 0: 0 = none, else
/// kind << 24 | midi channel mask bits (17) ... see `damb::Trigger`.
pub const TRIG_BASE: usize = ROUTE_BASE + ROUTE_TARGETS;
pub const TRIG_WORDS: usize = 2;
/// Triggers: one per channel, then PULSE run/stop and PULSE fill.
pub const TRIG_COUNT: usize = CHANNELS + 2;
pub const TRIG_PULSE_RUN: usize = CHANNELS;
pub const TRIG_PULSE_FILL: usize = CHANNELS + 1;

/// PULSE (0.19): per scene the pattern it plays (`pulse::scene_pattern`),
/// then the patterns: eight main ones, the variation and the fill. A
/// pattern is a header (resolution, then the eight voices' lengths) and
/// per voice seven bit planes of 64 steps (two words each): velocity
/// (3 bits, 0 = off), probability (2 bits), ratchet (2 bits).
pub const PULSE_MAP: usize = TRIG_BASE + TRIG_COUNT * TRIG_WORDS;
pub const PULSE_PATTERNS: usize = 10;
pub const PAT_VAR: usize = 8;
pub const PAT_FILL: usize = 9;
pub const PAT_HEADER: usize = 3;
pub const PAT_PLANES: usize = 7;
pub const PAT_STEPS: usize = 64;
pub const PAT_WORDS: usize = PAT_HEADER + PULSE_VOICES * PAT_PLANES * 2;
pub const PULSE_PAT_BASE: usize = PULSE_MAP + SCENE_COUNT;

/// The 0.19 rows a scene stores (0.20), after the 0.18 ones: Distance,
/// Shimmer, Freeze, Space and Breath, each channel's FX slot and Stretch,
/// and PULSE's bus. A scene may leave any of them to the patch.
pub const SCENE2_MASTER_ROWS: [usize; 7] = [
    DISTANCE,
    SHIMMER,
    FREEZE,
    SPACE,
    SPACE_MIX,
    BREATH,
    BREATH_RATE,
];
pub const SCENE2_CH_ROWS: [usize; 5] = [CX_FX, CX_AMOUNT, CX_COLOR, CX_FX_MIX, CX_STRETCH];
pub const SCENE2_PULSE_ROWS: [usize; 17] = [
    P_LEVEL,
    P_MUTE,
    P_SEND_A,
    P_SEND_B,
    P_SAT,
    P_WEAR,
    P_PUMP,
    P_CRUSH,
    P_CUTOFF,
    P_RESO,
    P_SWEEP,
    P_ROOM,
    P_SOFTEN,
    P_FX,
    P_FX_AMOUNT,
    P_FX_COLOR,
    P_FX_MIX,
];
pub const SCENE2_LEN: usize =
    SCENE2_MASTER_ROWS.len() + SCENE2_CH_ROWS.len() * CHANNELS + SCENE2_PULSE_ROWS.len();

pub const fn scene2_ids() -> [usize; SCENE2_LEN] {
    let mut out = [0; SCENE2_LEN];
    let mut k = 0;
    let mut m = 0;
    while m < SCENE2_MASTER_ROWS.len() {
        out[k] = SCENE2_MASTER_ROWS[m];
        k += 1;
        m += 1;
    }
    let mut c = 0;
    while c < CHANNELS {
        let mut r = 0;
        while r < SCENE2_CH_ROWS.len() {
            out[k] = cx(c, SCENE2_CH_ROWS[r]);
            k += 1;
            r += 1;
        }
        c += 1;
    }
    let mut p = 0;
    while p < SCENE2_PULSE_ROWS.len() {
        out[k] = SCENE2_PULSE_ROWS[p];
        k += 1;
        p += 1;
    }
    out
}
pub static SCENE2_IDS: [usize; SCENE2_LEN] = scene2_ids();

/// Every parameter a scene can hold: `SCENE_IDS`, then `SCENE2_IDS`.
pub const SCENE_ALL: usize = SCENE_LEN + SCENE2_LEN;

/// Per parameter id: 1 + its place in the `SCENE_ALL` order, 0 when no
/// scene holds it.
pub const fn scene_slots() -> [u16; COUNT] {
    let mut out = [0u16; COUNT];
    let a = scene_ids();
    let mut k = 0;
    while k < SCENE_LEN {
        out[a[k]] = k as u16 + 1;
        k += 1;
    }
    let b = scene2_ids();
    let mut k = 0;
    while k < SCENE2_LEN {
        out[b[k]] = (SCENE_LEN + k) as u16 + 1;
        k += 1;
    }
    out
}
pub static SCENE_SLOT: [u16; COUNT] = scene_slots();

/// The scenes' 0.19 rows (0.20), appended after the 0.19 data: per scene
/// `SCENE2_MASK` words of "the scene holds row k" bits (bit k % 32 of word
/// k / 32), then the values (f32 bits). No bits (an older patch or state)
/// leaves every row to the patch.
pub const SCENE2_BASE: usize = PULSE_PAT_BASE + PULSE_PATTERNS * PAT_WORDS;
pub const SCENE2_MASK: usize = SCENE2_LEN.div_ceil(32);
pub const SCENE2_WORDS: usize = SCENE2_MASK + SCENE2_LEN;
pub const DATA_021_LEN: usize = SCENE2_BASE + SCENE_COUNT * SCENE2_WORDS;
/// DESCENT's mapping (0.22): `descent::DESC_SLOTS` words, each
/// (id + 1) << 16 | depth % + 128; none: the factory mapping.
pub const DESC_BASE: usize = DATA_021_LEN;
/// Gestures (0.22): per slot a header (`descent::Gest`) and the points.
pub const GEST_BASE: usize = DESC_BASE + crate::descent::DESC_SLOTS;
/// The end of the 0.22 data words.
pub const DATA_022_LEN: usize = GEST_BASE + crate::descent::GEST_SLOTS * crate::descent::GEST_WORDS;
/// PULSE pads (0.23), `PAD_WORDS` per voice (`pad_word(v, w)`): the
/// player's own name (`PAD_NAME_WORDS` words of UTF-8, zero padded; all
/// zero: the name comes from the file), the sample edit (two words, see
/// `kit::PadEdit`), the file's size and a hash of it (to find it again
/// when it moved). All zero is the 0.22 pad: the file as it is, named
/// after it.
pub const PAD_BASE: usize = DATA_022_LEN;
pub const PAD_NAME: usize = 0;
pub const PAD_NAME_WORDS: usize = 6;
pub const PAD_EDIT: usize = PAD_NAME_WORDS;
pub const PAD_SIZE: usize = PAD_EDIT + 2;
pub const PAD_HASH: usize = PAD_SIZE + 1;
pub const PAD_WORDS: usize = PAD_HASH + 1;
/// The channels' samples (0.23): their size and hash (`chs_word(c, w)`).
pub const CHS_BASE: usize = PAD_BASE + PULSE_VOICES * PAD_WORDS;
pub const CHS_SIZE: usize = 0;
pub const CHS_HASH: usize = 1;
pub const CHS_WORDS: usize = 2;
pub const DATA_LEN: usize = CHS_BASE + CHANNELS * CHS_WORDS;

/// Pad `v`'s word `w` (`PAD_*`).
pub const fn pad_word(v: usize, w: usize) -> usize {
    PAD_BASE + v * PAD_WORDS + w
}

/// Channel `c`'s sample word `w` (`CHS_*`).
pub const fn chs_word(c: usize, w: usize) -> usize {
    CHS_BASE + c * CHS_WORDS + w
}

/// The data word of scene `s`'s mask word `w`.
pub const fn scene2_mask_word(s: usize, w: usize) -> usize {
    SCENE2_BASE + s * SCENE2_WORDS + w
}

/// The data word of scene `s`'s value of `SCENE2_IDS[k]`.
pub const fn scene2_value_word(s: usize, k: usize) -> usize {
    SCENE2_BASE + s * SCENE2_WORDS + SCENE2_MASK + k
}

/// Text slots: one sample file per channel, the set list file and a
/// scratch slot for names typed in the LCD.
pub const STR_SAMPLE: usize = 0;
pub const STR_SET: usize = 6;
pub const STR_ENTRY: usize = 7;
/// A user impulse response for Space (0.19).
pub const STR_IR: usize = 8;
/// PULSE voice samples (0.19).
pub const STR_PULSE: usize = 9;
/// A NIRUBEAT kit to import (the editor's browser fills it, the editor
/// takes it).
pub const STR_PULSE_KIT: usize = STR_PULSE + PULSE_VOICES;
/// The loopers' loops kept in a plugin's state (0.23): one encoded loop
/// per looper (`looper::encode`), written by the loader, empty: none.
/// Not part of a patch.
pub const STR_LOOP: usize = STR_PULSE_KIT + 1;
/// 0.23 kits: a folder chosen to load as a kit, a kit file to load, a
/// kit name typed to save the pads as, a folder chosen to collect the
/// samples into, a file to chop to PULSE and a folder to look in for
/// missing samples (the editor's browser fills them, the editor takes
/// them).
pub const STR_KIT_FOLDER: usize = STR_LOOP + CHANNELS;
pub const STR_KIT_FILE: usize = STR_KIT_FOLDER + 1;
pub const STR_KIT_NAME: usize = STR_KIT_FOLDER + 2;
pub const STR_COLLECT: usize = STR_KIT_FOLDER + 3;
pub const STR_CHOP: usize = STR_KIT_FOLDER + 4;
pub const STR_FIND: usize = STR_KIT_FOLDER + 5;
pub const STR_COUNT: usize = STR_KIT_FOLDER + 6;
