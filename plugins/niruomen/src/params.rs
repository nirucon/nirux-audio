//! NIRUOMEN's parameters. The order is the id in every format: append only.
use niruaudio::music::{NOTE_NAMES, SCALE_NAMES, SEEDS};
use niruaudio::param::{ParamInfo, Unit};

// Global.
pub const RUN: usize = 0;
pub const CLOCK: usize = 1;
pub const TEMPO: usize = 2;
pub const ROOT: usize = 3;
pub const SCALE: usize = 4;
pub const SEED: usize = 5;
pub const LOCK: usize = 6;
pub const TIE: usize = 7;
pub const CYCLE: usize = 8;
pub const FOLLOW: usize = 9;
pub const THRU: usize = 10;
pub const HOLD: usize = 11;
pub const HUMANIZE: usize = 12;
pub const SILENCE: usize = 13;

/// The four lanes, each with the same seven parameters from `lane(l)`.
pub const MELODY: usize = 0;
pub const CHORDS: usize = 1;
pub const BASS: usize = 2;
pub const PEDAL: usize = 3;
pub const LANES: usize = 4;
pub const LANE_NAMES: [&str; LANES] = ["Melody", "Chords", "Bass", "Pedal"];
pub const LANE0: usize = 14;
pub const L_ON: usize = 0;
pub const L_CHANNEL: usize = 1;
pub const L_RATE: usize = 2;
pub const L_LENGTH: usize = 3;
pub const L_REST: usize = 4;
pub const L_VELOCITY: usize = 5;
pub const L_OCTAVE: usize = 6;
pub const L_COUNT: usize = 7;

/// A lane's parameter.
pub const fn lane(l: usize, p: usize) -> usize {
    LANE0 + l * L_COUNT + p
}

// The melody's shape.
pub const LEAP: usize = 42;
pub const RANGE: usize = 43;
pub const MEMORY: usize = 44;
pub const VARY: usize = 45;
/// Weights of scale degrees 1 to 7 (`WEIGHT + d`).
pub const WEIGHT: usize = 46;
pub const DEGREES: usize = 7;
// Chords, bass and pedal.
pub const SIZE: usize = 53;
pub const CHANGE: usize = 54;
pub const WALK: usize = 55;
pub const DRONE: usize = 56;
// 1.21 DUNGEON mode (appended: the ids above never move).
pub const MODE: usize = 57;
pub const VOICING: usize = 58;
pub const FAN_ON: usize = 59;
pub const FAN_CH: usize = 60;
pub const FAN_RATE: usize = 61;
pub const FAN_FIG: usize = 62;
pub const FAN_REST: usize = 63;
pub const FAN_VEL: usize = 64;
pub const FAN_OCT: usize = 65;
pub const DBL_ON: usize = 66;
pub const DBL_CH: usize = 67;
pub const DBL_INT: usize = 68;
pub const DBL_VEL: usize = 69;
pub const DRM_ON: usize = 70;
pub const DRM_CH: usize = 71;
pub const DRM_FIG: usize = 72;
pub const DRM_VEL: usize = 73;
pub const DRM_FILL: usize = 74;

pub const COUNT: usize = 75;

/// OMEN: the slow dark composer as it always was. DUNGEON: medieval
/// harmony (modal progressions), and the fanfare, double and drum lanes.
pub const MODES: &[&str] = &["Omen", "Dungeon"];
pub const MODE_OMEN: usize = 0;
pub const MODE_DUNGEON: usize = 1;

/// How the chord lane stacks a chord: in thirds (voice-led), or open
/// fifths and bare fifths that move in parallel.
pub const VOICINGS: &[&str] = &["Thirds", "Open fifths", "Bare fifths"];
pub const VOI_THIRDS: usize = 0;
pub const VOI_OPEN: usize = 1;
pub const VOI_BARE: usize = 2;

/// The DUNGEON lanes after the four (their own parameters, not `lane()`).
pub const FANFARE: usize = 4;
pub const DOUBLE: usize = 5;
pub const DRUMS: usize = 6;
pub const ALL_LANES: usize = 7;
pub const ALL_LANE_NAMES: [&str; ALL_LANES] = [
    "Melody", "Chords", "Bass", "Pedal", "Fanfare", "Double", "Drums",
];

/// How often a fanfare may sound.
pub const FAN_RATES: &[&str] = &["2 bars", "4 bars", "8 bars", "16 bars"];
pub const FAN_RATE_BARS: [f64; 4] = [2.0, 4.0, 8.0, 16.0];
pub const FAN_FIGS: &[&str] = &["Call", "Herald", "Procession", "Horn fifths", "Any"];
pub const FAN_ANY: usize = 4;

/// The double: the melody again, a fixed interval away (parallel motion).
pub const DBL_INTS: &[&str] = &[
    "Fifth below",
    "Fourth below",
    "Octave below",
    "Octave above",
    "Fifth and octave below",
];
/// In semitones (the last is two notes).
pub const DBL_SEMIS: [[i32; 2]; 5] = [[-7, 0], [-5, 0], [-12, 0], [12, 0], [-7, -12]];

pub const DRM_FIGS: &[&str] = &["Procession", "March", "War", "Timpani", "Heartbeat"];

/// The drum lane's keys (General MIDI drum map, channel 10 by default):
/// a NIRUDDS drum part, NIRUDRUMS or any GM kit plays them.
pub mod drum_keys {
    /// The big war drum (GM acoustic bass drum).
    pub const WAR_LOW: u8 = 35;
    /// A second war drum (GM bass drum 1).
    pub const WAR: u8 = 36;
    /// The processional snare (GM acoustic snare).
    pub const SNARE: u8 = 38;
    /// Timpani low and high (GM low and high floor tom): tonic and fifth.
    pub const TIMP_LOW: u8 = 41;
    pub const TIMP_HIGH: u8 = 43;
    /// A crash, and the gong at a cycle's start (GM chinese cymbal).
    pub const CRASH: u8 = 49;
    pub const GONG: u8 = 52;
}

pub const CLOCKS: &[&str] = &["Host", "Free"];
pub const CLK_HOST: usize = 0;
pub const CLK_FREE: usize = 1;

/// Free-running tempos.
pub const TEMPOS: &[&str] = &[
    "20 BPM", "24 BPM", "30 BPM", "36 BPM", "40 BPM", "45 BPM", "50 BPM", "54 BPM", "60 BPM",
    "66 BPM", "72 BPM", "80 BPM", "90 BPM", "100 BPM", "110 BPM", "120 BPM", "140 BPM",
];
pub const TEMPO_BPM: [f64; 17] = [
    20.0, 24.0, 30.0, 36.0, 40.0, 45.0, 50.0, 54.0, 60.0, 66.0, 72.0, 80.0, 90.0, 100.0, 110.0,
    120.0, 140.0,
];

/// How many bars the music runs before it turns (a new cycle).
pub const CYCLES: &[&str] = &["4 bars", "8 bars", "16 bars", "32 bars", "64 bars"];
pub const CYCLE_BARS: [u32; 5] = [4, 8, 16, 32, 64];

pub const FOLLOWS: &[&str] = &["Off", "Root", "Chord"];
pub const FOL_OFF: usize = 0;
pub const FOL_ROOT: usize = 1;
pub const FOL_CHORD: usize = 2;

pub const CHANNELS: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

/// A lane's step: how often it may play a new note.
pub const RATES: &[&str] = &[
    "1/8", "1/4", "1/2", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars",
];
/// The steps in bars.
pub const RATE_BARS: [f64; 8] = [0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];

pub const OCTAVES: &[&str] = &["0", "1", "2", "3", "4", "5", "6"];

/// The melody's span in scale steps (3 to 15).
pub const RANGES: &[&str] = &[
    "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];

pub const SIZES: &[&str] = &["2 notes", "3 notes", "4 notes", "5 notes"];

pub const WALKS: &[&str] = &["Root", "Root and fifth", "Walking"];
pub const WALK_ROOT: usize = 0;
pub const WALK_FIFTH: usize = 1;
pub const WALK_WALK: usize = 2;

pub const DRONES: &[&str] = &["Tonic", "Fifth", "Tonic and fifth", "Octaves"];

#[allow(clippy::too_many_arguments)]
const fn lane_params(
    l: usize,
    on: bool,
    ch: usize,
    rate: usize,
    len: f32,
    rest: f32,
    vel: f32,
    oct: usize,
) -> [ParamInfo; L_COUNT] {
    match l {
        MELODY => [
            ParamInfo::toggle("mel_on", "Melody On", "Melody", on).help("Play the melody lane"),
            ParamInfo::choice("mel_ch", "Melody Channel", "Mel Ch", CHANNELS, ch)
                .help("The MIDI channel the melody plays on"),
            ParamInfo::choice("mel_rate", "Melody Rate", "Mel Rate", RATES, rate)
                .help("How often the melody may move"),
            ParamInfo::float(
                "mel_len",
                "Melody Length",
                "Mel Len",
                10.0,
                200.0,
                len,
                Unit::Percent,
            )
            .help("Note length against the step (over 100 overlaps)"),
            ParamInfo::float(
                "mel_rest",
                "Melody Rest",
                "Mel Rest",
                0.0,
                95.0,
                rest,
                Unit::Percent,
            )
            .help("Chance of a rest instead of a note"),
            ParamInfo::float(
                "mel_vel",
                "Melody Velocity",
                "Mel Vel",
                1.0,
                100.0,
                vel,
                Unit::Percent,
            )
            .help("How hard the melody plays"),
            ParamInfo::choice("mel_oct", "Melody Octave", "Mel Oct", OCTAVES, oct)
                .help("The melody's octave (4: middle C up)"),
        ],
        CHORDS => [
            ParamInfo::toggle("chd_on", "Chords On", "Chords", on).help("Play the chord lane"),
            ParamInfo::choice("chd_ch", "Chords Channel", "Chd Ch", CHANNELS, ch)
                .help("The MIDI channel the chords play on"),
            ParamInfo::choice("chd_rate", "Chords Rate", "Chd Rate", RATES, rate)
                .help("How often a chord may change"),
            ParamInfo::float(
                "chd_len",
                "Chords Length",
                "Chd Len",
                10.0,
                200.0,
                len,
                Unit::Percent,
            )
            .help("Chord length against the step"),
            ParamInfo::float(
                "chd_rest",
                "Chords Rest",
                "Chd Rest",
                0.0,
                95.0,
                rest,
                Unit::Percent,
            )
            .help("Chance of a rest instead of a chord"),
            ParamInfo::float(
                "chd_vel",
                "Chords Velocity",
                "Chd Vel",
                1.0,
                100.0,
                vel,
                Unit::Percent,
            )
            .help("How hard the chords play"),
            ParamInfo::choice("chd_oct", "Chords Octave", "Chd Oct", OCTAVES, oct)
                .help("Where the chords are voiced"),
        ],
        BASS => [
            ParamInfo::toggle("bas_on", "Bass On", "Bass", on).help("Play the bass lane"),
            ParamInfo::choice("bas_ch", "Bass Channel", "Bas Ch", CHANNELS, ch)
                .help("The MIDI channel the bass plays on"),
            ParamInfo::choice("bas_rate", "Bass Rate", "Bas Rate", RATES, rate)
                .help("How often the bass plays"),
            ParamInfo::float(
                "bas_len",
                "Bass Length",
                "Bas Len",
                10.0,
                200.0,
                len,
                Unit::Percent,
            )
            .help("Bass note length against the step"),
            ParamInfo::float(
                "bas_rest",
                "Bass Rest",
                "Bas Rest",
                0.0,
                95.0,
                rest,
                Unit::Percent,
            )
            .help("Chance of a rest instead of a note"),
            ParamInfo::float(
                "bas_vel",
                "Bass Velocity",
                "Bas Vel",
                1.0,
                100.0,
                vel,
                Unit::Percent,
            )
            .help("How hard the bass plays"),
            ParamInfo::choice("bas_oct", "Bass Octave", "Bas Oct", OCTAVES, oct)
                .help("The bass's octave"),
        ],
        _ => [
            ParamInfo::toggle("ped_on", "Pedal On", "Pedal", on).help("Play the pedal tone"),
            ParamInfo::choice("ped_ch", "Pedal Channel", "Ped Ch", CHANNELS, ch)
                .help("The MIDI channel the pedal plays on"),
            ParamInfo::choice("ped_rate", "Pedal Rate", "Ped Rate", RATES, rate)
                .help("How often the pedal is struck again"),
            ParamInfo::float(
                "ped_len",
                "Pedal Length",
                "Ped Len",
                10.0,
                200.0,
                len,
                Unit::Percent,
            )
            .help("Pedal length against the step"),
            ParamInfo::float(
                "ped_rest",
                "Pedal Rest",
                "Ped Rest",
                0.0,
                95.0,
                rest,
                Unit::Percent,
            )
            .help("Chance the pedal lets go for a step"),
            ParamInfo::float(
                "ped_vel",
                "Pedal Velocity",
                "Ped Vel",
                1.0,
                100.0,
                vel,
                Unit::Percent,
            )
            .help("How hard the pedal plays"),
            ParamInfo::choice("ped_oct", "Pedal Octave", "Ped Oct", OCTAVES, oct)
                .help("The pedal's octave"),
        ],
    }
}

const ML: [ParamInfo; L_COUNT] = lane_params(MELODY, true, 0, 3, 90.0, 30.0, 63.0, 4);
const CL: [ParamInfo; L_COUNT] = lane_params(CHORDS, true, 1, 4, 100.0, 10.0, 47.0, 3);
const BL: [ParamInfo; L_COUNT] = lane_params(BASS, true, 2, 3, 95.0, 25.0, 67.0, 2);
const PL: [ParamInfo; L_COUNT] = lane_params(PEDAL, false, 3, 6, 100.0, 0.0, 39.0, 1);

const fn weight(i: usize, default: f32) -> ParamInfo {
    let keys = ["w1", "w2", "w3", "w4", "w5", "w6", "w7"];
    let names = [
        "Degree 1 Weight",
        "Degree 2 Weight",
        "Degree 3 Weight",
        "Degree 4 Weight",
        "Degree 5 Weight",
        "Degree 6 Weight",
        "Degree 7 Weight",
    ];
    let shorts = ["1", "2", "3", "4", "5", "6", "7"];
    ParamInfo::float(
        keys[i],
        names[i],
        shorts[i],
        0.0,
        100.0,
        default,
        Unit::Percent,
    )
    .help("How much the melody likes this scale degree")
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::toggle("run", "Run", "Run", true).help("Compose (off: everything stops)"),
    ParamInfo::choice("clock", "Clock", "Clock", CLOCKS, CLK_HOST)
        .help("Host: with the transport. Free: its own tempo"),
    ParamInfo::choice("tempo", "Free Tempo", "Tempo", TEMPOS, 8)
        .help("The tempo when the clock is free"),
    ParamInfo::choice("root", "Root", "Root", &NOTE_NAMES, 9).help("The key's root"),
    ParamInfo::choice("scale", "Scale", "Scale", &SCALE_NAMES, 0).help("The key's scale"),
    ParamInfo::choice("seed", "Seed", "Seed", &SEEDS, 0)
        .help("Same seed, same music on every play"),
    ParamInfo::toggle("lock", "Lock", "Lock", false)
        .help("Every cycle the same (off: it keeps evolving)"),
    ParamInfo::float("tie", "Tie", "Tie", 0.0, 90.0, 25.0, Unit::Percent)
        .help("Chance a melody note is held over the next step"),
    ParamInfo::choice("cycle", "Cycle", "Cycle", CYCLES, 2).help("How long before the music turns"),
    ParamInfo::choice("follow", "Follow", "Follow", FOLLOWS, FOL_OFF)
        .help("Notes you play set the root or the chord"),
    ParamInfo::toggle("thru", "Thru", "Thru", true).help("Pass the notes coming in"),
    ParamInfo::toggle("hold", "Hold", "Hold", false).help("Freeze: what sounds keeps sounding"),
    ParamInfo::float(
        "humanize",
        "Humanize",
        "Human",
        0.0,
        100.0,
        25.0,
        Unit::Percent,
    )
    .help("Loose timing and velocity"),
    ParamInfo::float(
        "silence",
        "Silence",
        "Silence",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Chance of long silences across the lanes"),
    ML[0],
    ML[1],
    ML[2],
    ML[3],
    ML[4],
    ML[5],
    ML[6],
    CL[0],
    CL[1],
    CL[2],
    CL[3],
    CL[4],
    CL[5],
    CL[6],
    BL[0],
    BL[1],
    BL[2],
    BL[3],
    BL[4],
    BL[5],
    BL[6],
    PL[0],
    PL[1],
    PL[2],
    PL[3],
    PL[4],
    PL[5],
    PL[6],
    ParamInfo::float("leap", "Leap", "Leap", 0.0, 100.0, 25.0, Unit::Percent)
        .help("Leaps against steps in the melody"),
    ParamInfo::choice("range", "Range", "Range", RANGES, 5)
        .help("How many scale steps the melody spans"),
    ParamInfo::float(
        "memory",
        "Memory",
        "Memory",
        0.0,
        100.0,
        55.0,
        Unit::Percent,
    )
    .help("How often an earlier phrase returns"),
    ParamInfo::float("vary", "Vary", "Vary", 0.0, 100.0, 30.0, Unit::Percent)
        .help("How much a returning phrase changes"),
    weight(0, 100.0),
    weight(1, 35.0),
    weight(2, 70.0),
    weight(3, 45.0),
    weight(4, 80.0),
    weight(5, 50.0),
    weight(6, 30.0),
    ParamInfo::choice("size", "Chord Size", "Size", SIZES, 1).help("Notes in a chord"),
    ParamInfo::float(
        "change",
        "Chord Change",
        "Change",
        0.0,
        100.0,
        60.0,
        Unit::Percent,
    )
    .help("Chance the harmony moves on a chord step"),
    ParamInfo::choice("walk", "Bass Walk", "Walk", WALKS, WALK_ROOT)
        .help("What the bass plays under a chord"),
    ParamInfo::choice("drone", "Pedal Notes", "Drone", DRONES, 0)
        .help("Which notes the pedal holds"),
    ParamInfo::choice("mode", "Mode", "Mode", MODES, MODE_OMEN)
        .help("Omen: slow and dark. Dungeon: medieval harmony, fanfares, a double and drums"),
    ParamInfo::choice("voicing", "Chord Voicing", "Voicing", VOICINGS, VOI_THIRDS)
        .help("Thirds (voice-led) or open and bare fifths in parallel"),
    ParamInfo::toggle("fan_on", "Fanfare On", "Fanfare", true)
        .help("Dungeon: brass calls on the chord"),
    ParamInfo::choice("fan_ch", "Fanfare Channel", "Fan Ch", CHANNELS, 4)
        .help("The MIDI channel the fanfare plays on"),
    ParamInfo::choice("fan_rate", "Fanfare Rate", "Fan Rate", FAN_RATES, 2)
        .help("How often a fanfare may sound"),
    ParamInfo::choice("fan_fig", "Fanfare Figure", "Fan Fig", FAN_FIGS, FAN_ANY)
        .help("The call it plays (Any: the seed picks)"),
    ParamInfo::float(
        "fan_rest",
        "Fanfare Rest",
        "Fan Rest",
        0.0,
        95.0,
        40.0,
        Unit::Percent,
    )
    .help("Chance a fanfare stays silent"),
    ParamInfo::float(
        "fan_vel",
        "Fanfare Velocity",
        "Fan Vel",
        1.0,
        100.0,
        58.0,
        Unit::Percent,
    )
    .help("How hard the fanfare plays"),
    ParamInfo::choice("fan_oct", "Fanfare Octave", "Fan Oct", OCTAVES, 3)
        .help("The fanfare's octave"),
    ParamInfo::toggle("dbl_on", "Double On", "Double", true)
        .help("Dungeon: the melody again in parallel fifths or octaves"),
    ParamInfo::choice("dbl_ch", "Double Channel", "Dbl Ch", CHANNELS, 5)
        .help("The MIDI channel the double plays on"),
    ParamInfo::choice("dbl_int", "Double Interval", "Dbl Int", DBL_INTS, 0)
        .help("How far from the melody the double plays"),
    ParamInfo::float(
        "dbl_vel",
        "Double Velocity",
        "Dbl Vel",
        1.0,
        100.0,
        45.0,
        Unit::Percent,
    )
    .help("How hard the double plays"),
    ParamInfo::toggle("drm_on", "Drums On", "Drums", true)
        .help("Dungeon: war drums and timpani (General MIDI keys)"),
    ParamInfo::choice("drm_ch", "Drums Channel", "Drm Ch", CHANNELS, 9)
        .help("The MIDI channel the drums play on (10 for General MIDI)"),
    ParamInfo::choice("drm_fig", "Drums Figure", "Drm Fig", DRM_FIGS, 0)
        .help("What the drums play"),
    ParamInfo::float(
        "drm_vel",
        "Drums Velocity",
        "Drm Vel",
        1.0,
        100.0,
        70.0,
        Unit::Percent,
    )
    .help("How hard the drums play"),
    ParamInfo::float(
        "drm_fill",
        "Drums Fill",
        "Drm Fill",
        0.0,
        100.0,
        30.0,
        Unit::Percent,
    )
    .help("Chance of a fill or a roll at the end of four bars"),
];
