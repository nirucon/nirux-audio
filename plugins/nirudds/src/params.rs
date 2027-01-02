//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
//!
//! The global rows come first (`G_COUNT`), then sixteen part strips of
//! `P_STRIDE` rows each (`pp(part, row)` gives the id). Keys: `era`,
//! `darkness`, ... and `p01_voice` .. `p16_era`.
use crate::voices::{LAYER_NAMES, VOICE_NAMES};
use niruaudio::param::{ParamInfo, Unit};

pub const PARTS: usize = 16;

pub const MIDI_MODES: [&str; 3] = ["Channels", "Keyboard", "Selected"];
pub const MIDI_CHANNELS: usize = 0;
pub const MIDI_KEYBOARD: usize = 1;
pub const MIDI_SELECTED: usize = 2;
pub const PART_NAMES: [&str; PARTS] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
/// The eras, in the order of the ERA switch.
pub const ERAS: [&str; 4] = ["Home Keyboard 85", "Rompler 91", "GM Module 95", "Clean"];
pub const ERA_HK85: usize = 0;
pub const ERA_R91: usize = 1;
pub const ERA_GM95: usize = 2;
pub const ERA_CLEAN: usize = 3;
/// A part's era: the instance's or its own.
pub const PART_ERAS: [&str; 5] = [
    "Instance",
    "Home Keyboard 85",
    "Rompler 91",
    "GM Module 95",
    "Clean",
];
pub const REVERBS: [&str; 4] = ["Hall", "Cathedral", "Cavern", "Dungeon"];
pub const CHORUSES: [&str; 2] = ["BBD", "Digital"];
pub const DELAY_SYNCS: [&str; 8] = [
    "Free", "1/8", "1/8 D", "1/4", "1/4 D", "1/2", "1/2 D", "1 bar",
];
pub const DELAY_BEATS: [f64; 8] = [0.0, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
pub const GENERATIONS: [&str; 4] = ["1st", "2nd", "3rd", "4th"];
pub const ATMOS_KINDS: [&str; 6] = ["Off", "Wind", "Fire", "Rain", "Cave Drip", "Deep Earth"];
pub const BENDS: [&str; 6] = ["1", "2", "3", "5", "7", "12"];
pub const BEND_SEMIS: [f32; 6] = [1.0, 2.0, 3.0, 5.0, 7.0, 12.0];
pub const CHANNELS: [&str; 17] = [
    "Off", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
pub const OCTAVES: [&str; 7] = ["-3", "-2", "-1", "0", "+1", "+2", "+3"];
pub const TRANSPOSES: [&str; 25] = [
    "-12", "-11", "-10", "-9", "-8", "-7", "-6", "-5", "-4", "-3", "-2", "-1", "0", "+1", "+2",
    "+3", "+4", "+5", "+6", "+7", "+8", "+9", "+10", "+11", "+12",
];
/// Key names (C4 is 60).
pub const KEY_NAMES: [&str; 128] = [
    "C-1", "C#-1", "D-1", "D#-1", "E-1", "F-1", "F#-1", "G-1", "G#-1", "A-1", "A#-1", "B-1", "C0",
    "C#0", "D0", "D#0", "E0", "F0", "F#0", "G0", "G#0", "A0", "A#0", "B0", "C1", "C#1", "D1",
    "D#1", "E1", "F1", "F#1", "G1", "G#1", "A1", "A#1", "B1", "C2", "C#2", "D2", "D#2", "E2", "F2",
    "F#2", "G2", "G#2", "A2", "A#2", "B2", "C3", "C#3", "D3", "D#3", "E3", "F3", "F#3", "G3",
    "G#3", "A3", "A#3", "B3", "C4", "C#4", "D4", "D#4", "E4", "F4", "F#4", "G4", "G#4", "A4",
    "A#4", "B4", "C5", "C#5", "D5", "D#5", "E5", "F5", "F#5", "G5", "G#5", "A5", "A#5", "B5", "C6",
    "C#6", "D6", "D#6", "E6", "F6", "F#6", "G6", "G#6", "A6", "A#6", "B6", "C7", "C#7", "D7",
    "D#7", "E7", "F7", "F#7", "G7", "G#7", "A7", "A#7", "B7", "C8", "C#8", "D8", "D#8", "E8", "F8",
    "F#8", "G8", "G#8", "A8", "A#8", "B8", "C9", "C#9", "D9", "D#9", "E9", "F9", "F#9", "G9",
];
pub const MODES: [&str; 3] = ["Poly", "Mono", "Legato"];
pub const MODE_POLY: usize = 0;
pub const MODE_MONO: usize = 1;
pub const MODE_LEGATO: usize = 2;

// ---- Global rows ----------------------------------------------------------
pub const MIDI_MODE: usize = 0;
pub const SELECTED: usize = 1;
pub const ERA: usize = 2;
pub const DARKNESS: usize = 3;
pub const AGE: usize = 4;
pub const SPACE: usize = 5;
pub const MOTION: usize = 6;
pub const REV_TYPE: usize = 7;
pub const REV_TIME: usize = 8;
pub const REV_TONE: usize = 9;
pub const REV_PREDELAY: usize = 10;
pub const REV_FREEZE: usize = 11;
pub const REV_RETURN: usize = 12;
pub const CHO_TYPE: usize = 13;
pub const CHO_RATE: usize = 14;
pub const CHO_DEPTH: usize = 15;
pub const CHO_RETURN: usize = 16;
pub const DLY_TIME: usize = 17;
pub const DLY_SYNC: usize = 18;
pub const DLY_FEEDBACK: usize = 19;
pub const DLY_TONE: usize = 20;
pub const DLY_RETURN: usize = 21;
pub const TAPE_ON: usize = 22;
pub const TAPE_WOW: usize = 23;
pub const TAPE_FLUTTER: usize = 24;
pub const TAPE_HISS: usize = 25;
pub const TAPE_SAT: usize = 26;
pub const TAPE_GEN: usize = 27;
pub const EQ_LOW: usize = 28;
pub const EQ_HIGH: usize = 29;
pub const GLUE: usize = 30;
pub const LIMITER: usize = 31;
pub const MASTER: usize = 32;
pub const ATMOS_KIND: usize = 33;
pub const ATMOS_LEVEL: usize = 34;
pub const ATMOS_TONE: usize = 35;
pub const ATMOS_MOTION: usize = 36;
pub const ATMOS_SEND: usize = 37;
pub const SCENE: usize = 38;
pub const ERA_NOISE: usize = 39;
pub const ERA_DRIVE: usize = 40;
pub const BEND_RANGE: usize = 41;
pub const G_COUNT: usize = 42;

// ---- Part rows ------------------------------------------------------------
pub const P_VOICE: usize = 0;
pub const P_LAYER: usize = 1;
pub const P_LAYER_LEVEL: usize = 2;
pub const P_LAYER_TUNE: usize = 3;
pub const P_CHANNEL: usize = 4;
pub const P_KBD: usize = 5;
pub const P_KEY_LO: usize = 6;
pub const P_KEY_HI: usize = 7;
pub const P_OCTAVE: usize = 8;
pub const P_TRANSPOSE: usize = 9;
pub const P_FINE: usize = 10;
pub const P_MODE: usize = 11;
pub const P_PORTA: usize = 12;
pub const P_LEVEL: usize = 13;
pub const P_PAN: usize = 14;
pub const P_MUTE: usize = 15;
pub const P_MAIN: usize = 16;
pub const P_CUTOFF: usize = 17;
pub const P_RESO: usize = 18;
pub const P_ATTACK: usize = 19;
pub const P_DECAY: usize = 20;
pub const P_RELEASE: usize = 21;
pub const P_VELOCITY: usize = 22;
pub const P_LFO_RATE: usize = 23;
pub const P_VIBRATO: usize = 24;
pub const P_TREMOLO: usize = 25;
pub const P_LFO_DELAY: usize = 26;
pub const P_EQ_LOW: usize = 27;
pub const P_EQ_HIGH: usize = 28;
pub const P_DRIVE: usize = 29;
pub const P_REV: usize = 30;
pub const P_CHO: usize = 31;
pub const P_DLY: usize = 32;
pub const P_ERA: usize = 33;
pub const P_STRIDE: usize = 34;

pub const PARAM_COUNT: usize = G_COUNT + PARTS * P_STRIDE;

/// The id of part `p`'s row `row`.
#[inline]
pub const fn pp(p: usize, row: usize) -> usize {
    G_COUNT + p * P_STRIDE + row
}

/// (part, row) of a part parameter.
pub const fn part_of(id: usize) -> Option<(usize, usize)> {
    if id < G_COUNT || id >= PARAM_COUNT {
        None
    } else {
        Some(((id - G_COUNT) / P_STRIDE, (id - G_COUNT) % P_STRIDE))
    }
}

const fn ui(mut p: ParamInfo) -> ParamInfo {
    p.automatable = false;
    p
}
const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}
const fn sgn(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, -100.0, 100.0, 0.0, Unit::Signed)
}
const fn db(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    min: f32,
    max: f32,
    d: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, min, max, d, Unit::Db)
}

/// The voice each part starts with (a new instance, INIT), on NIRUOMEN's
/// DUNGEON layout: melody 1 (flute), chords 2 (organ), bass 3, drone 4,
/// brass 5, second lead 6 (harpsichord), choir 7, strings 8, lute 9, war
/// drums 10 (the drum channel), timpani, frame drum, bells, music box,
/// wind and voices on 11 to 16.
pub const PART_VOICE_DEFAULT: [usize; PARTS] = [
    52, 0, 146, 108, 40, 64, 12, 26, 66, 139, 96, 97, 84, 77, 124, 25,
];

macro_rules! part_rows {
    ($n:literal, $i:expr) => {
        [
            ParamInfo::choice(
                concat!("p", $n, "_voice"),
                concat!("Part ", $n, " Voice"),
                concat!("Voice", $n),
                &VOICE_NAMES,
                PART_VOICE_DEFAULT[$i],
            )
            .help("The voice this part plays"),
            ParamInfo::choice(
                concat!("p", $n, "_layer"),
                concat!("Part ", $n, " Layer"),
                concat!("Layer", $n),
                &LAYER_NAMES,
                0,
            )
            .help("A second voice on every note"),
            db(
                concat!("p", $n, "_layer_level"),
                concat!("Part ", $n, " Layer Level"),
                concat!("LyLv", $n),
                -24.0,
                6.0,
                -6.0,
            )
            .help("Level of the layer voice"),
            ParamInfo::float(
                concat!("p", $n, "_layer_tune"),
                concat!("Part ", $n, " Layer Tune"),
                concat!("LyTn", $n),
                -24.0,
                24.0,
                0.0,
                Unit::None,
            )
            .help("Layer pitch in semitones (fractions detune)"),
            ParamInfo::choice(
                concat!("p", $n, "_channel"),
                concat!("Part ", $n, " MIDI Channel"),
                concat!("Chan", $n),
                &CHANNELS,
                $i + 1,
            )
            .help("The MIDI channel this part hears"),
            ParamInfo::toggle(
                concat!("p", $n, "_kbd"),
                concat!("Part ", $n, " Keyboard"),
                concat!("Kbd", $n),
                $i == 0,
            )
            .help("Keyboard mode: plays from any channel"),
            ParamInfo::choice(
                concat!("p", $n, "_key_lo"),
                concat!("Part ", $n, " Key Low"),
                concat!("KLo", $n),
                &KEY_NAMES,
                0,
            )
            .help("Lowest key (splits)"),
            ParamInfo::choice(
                concat!("p", $n, "_key_hi"),
                concat!("Part ", $n, " Key High"),
                concat!("KHi", $n),
                &KEY_NAMES,
                127,
            )
            .help("Highest key (splits)"),
            ParamInfo::choice(
                concat!("p", $n, "_octave"),
                concat!("Part ", $n, " Octave"),
                concat!("Oct", $n),
                &OCTAVES,
                3,
            )
            .help("Octave shift"),
            ParamInfo::choice(
                concat!("p", $n, "_transpose"),
                concat!("Part ", $n, " Transpose"),
                concat!("Trns", $n),
                &TRANSPOSES,
                12,
            )
            .help("Semitones up or down"),
            ParamInfo::float(
                concat!("p", $n, "_fine"),
                concat!("Part ", $n, " Fine Tune"),
                concat!("Fine", $n),
                -50.0,
                50.0,
                0.0,
                Unit::Signed,
            )
            .help("Fine tune in cents"),
            ParamInfo::choice(
                concat!("p", $n, "_mode"),
                concat!("Part ", $n, " Mode"),
                concat!("Mode", $n),
                &MODES,
                0,
            )
            .help("Chords, one note, or one gliding line"),
            ParamInfo::float(
                concat!("p", $n, "_porta"),
                concat!("Part ", $n, " Portamento"),
                concat!("Port", $n),
                0.0,
                3000.0,
                0.0,
                Unit::Ms,
            )
            .skewed(0.35)
            .off_at_min()
            .help("Glide between notes"),
            ParamInfo::float(
                concat!("p", $n, "_level"),
                concat!("Part ", $n, " Level"),
                concat!("Levl", $n),
                -60.0,
                6.0,
                0.0,
                Unit::Db,
            )
            .skewed(2.2)
            .off_at_min()
            .help("Part level"),
            ParamInfo::float(
                concat!("p", $n, "_pan"),
                concat!("Part ", $n, " Pan"),
                concat!("Pan", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Left and right"),
            ParamInfo::toggle(
                concat!("p", $n, "_mute"),
                concat!("Part ", $n, " Mute"),
                concat!("Mute", $n),
                false,
            )
            .help("Silence this part"),
            ParamInfo::toggle(
                concat!("p", $n, "_main"),
                concat!("Part ", $n, " To Main"),
                concat!("Main", $n),
                true,
            )
            .help("Off: only on its own output"),
            sgn(
                concat!("p", $n, "_cutoff"),
                concat!("Part ", $n, " Cutoff"),
                concat!("Cut", $n),
            )
            .help("TVF cutoff, darker or brighter"),
            sgn(
                concat!("p", $n, "_reso"),
                concat!("Part ", $n, " Resonance"),
                concat!("Reso", $n),
            )
            .help("TVF resonance"),
            sgn(
                concat!("p", $n, "_attack"),
                concat!("Part ", $n, " Attack"),
                concat!("Att", $n),
            )
            .help("TVA attack, slower or faster"),
            sgn(
                concat!("p", $n, "_decay"),
                concat!("Part ", $n, " Decay"),
                concat!("Dec", $n),
            )
            .help("TVA decay, longer or shorter"),
            sgn(
                concat!("p", $n, "_release"),
                concat!("Part ", $n, " Release"),
                concat!("Rel", $n),
            )
            .help("TVA release, longer or shorter"),
            sgn(
                concat!("p", $n, "_velocity"),
                concat!("Part ", $n, " Velocity"),
                concat!("Velo", $n),
            )
            .help("How much key force counts"),
            ParamInfo::float(
                concat!("p", $n, "_lfo_rate"),
                concat!("Part ", $n, " LFO Rate"),
                concat!("LfoR", $n),
                0.1,
                12.0,
                5.0,
                Unit::Hz,
            )
            .skewed(0.5)
            .help("Vibrato and tremolo speed"),
            ParamInfo::float(
                concat!("p", $n, "_vibrato"),
                concat!("Part ", $n, " Vibrato"),
                concat!("Vib", $n),
                0.0,
                100.0,
                0.0,
                Unit::None,
            )
            .help("Extra vibrato depth in cents"),
            pct(
                concat!("p", $n, "_tremolo"),
                concat!("Part ", $n, " Tremolo"),
                concat!("Trem", $n),
                0.0,
            )
            .help("Level wobble"),
            ParamInfo::float(
                concat!("p", $n, "_lfo_delay"),
                concat!("Part ", $n, " LFO Delay"),
                concat!("LfoD", $n),
                0.0,
                3000.0,
                300.0,
                Unit::Ms,
            )
            .skewed(0.5)
            .help("The LFO fades in after this"),
            db(
                concat!("p", $n, "_eq_low"),
                concat!("Part ", $n, " EQ Low"),
                concat!("Low", $n),
                -15.0,
                15.0,
                0.0,
            )
            .help("Low shelf at 150 Hz"),
            db(
                concat!("p", $n, "_eq_high"),
                concat!("Part ", $n, " EQ High"),
                concat!("High", $n),
                -15.0,
                15.0,
                0.0,
            )
            .help("High shelf at 5 kHz"),
            pct(
                concat!("p", $n, "_drive"),
                concat!("Part ", $n, " Drive"),
                concat!("Drv", $n),
                0.0,
            )
            .help("Warm to broken overdrive"),
            pct(
                concat!("p", $n, "_rev"),
                concat!("Part ", $n, " Reverb Send"),
                concat!("Rev", $n),
                35.0,
            )
            .help("Send to the reverb"),
            pct(
                concat!("p", $n, "_cho"),
                concat!("Part ", $n, " Chorus Send"),
                concat!("Cho", $n),
                0.0,
            )
            .help("Send to the chorus"),
            pct(
                concat!("p", $n, "_dly"),
                concat!("Part ", $n, " Delay Send"),
                concat!("Dly", $n),
                0.0,
            )
            .help("Send to the tape delay"),
            ParamInfo::choice(
                concat!("p", $n, "_era"),
                concat!("Part ", $n, " Era"),
                concat!("Era", $n),
                &PART_ERAS,
                0,
            )
            .help("This part's own era"),
        ]
    };
}

const GLOBAL: [ParamInfo; G_COUNT] = [
    ParamInfo::choice("midi_mode", "MIDI Mode", "MIDI", &MIDI_MODES, 0)
        .help("Parts by channel, keyboard parts, or the selected part"),
    ui(ParamInfo::choice("selected", "Selected Part", "Part", &PART_NAMES, 0).keep())
        .help("The part the PARTS page shows"),
    ParamInfo::choice("era", "Era", "Era", &ERAS, 1).help("The machine the ROM plays on"),
    pct("darkness", "Darkness", "Dark", 25.0).help("Darker, lower, colder"),
    pct("age", "Age", "Age", 25.0).help("Older machine, older tape"),
    pct("space", "Space", "Space", 40.0).help("Bigger, longer, further away"),
    pct("motion", "Motion", "Motion", 20.0).help("Vibrato, chorus and drift"),
    ParamInfo::choice("rev_type", "Reverb", "Reverb", &REVERBS, 1)
        .help("Hall, cathedral, cavern or dungeon"),
    ParamInfo::float(
        "rev_time",
        "Reverb Time",
        "RvTime",
        500.0,
        30000.0,
        5500.0,
        Unit::Ms,
    )
    .skewed(0.35)
    .help("How long the space rings"),
    pct("rev_tone", "Reverb Tone", "RvTone", 35.0).help("Stone dark to bright"),
    ParamInfo::float(
        "rev_predelay",
        "Reverb Predelay",
        "RvPre",
        0.0,
        250.0,
        25.0,
        Unit::Ms,
    )
    .help("Gap before the space answers"),
    ParamInfo::toggle("rev_freeze", "Reverb Freeze", "Freeze", false)
        .help("Hold the space forever"),
    db("rev_return", "Reverb Return", "RvRet", -60.0, 6.0, -3.0)
        .off_at_min()
        .help("Level of the reverb"),
    ParamInfo::choice("cho_type", "Chorus", "Chorus", &CHORUSES, 0)
        .help("Bucket brigade or 90s digital"),
    ParamInfo::float(
        "cho_rate",
        "Chorus Rate",
        "ChRate",
        0.05,
        6.0,
        0.45,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("Chorus speed"),
    pct("cho_depth", "Chorus Depth", "ChDep", 45.0).help("Chorus depth"),
    db("cho_return", "Chorus Return", "ChRet", -60.0, 6.0, -3.0)
        .off_at_min()
        .help("Level of the chorus"),
    ParamInfo::float(
        "dly_time",
        "Delay Time",
        "DlTime",
        20.0,
        2000.0,
        420.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Echo time (Free)"),
    ParamInfo::choice("dly_sync", "Delay Sync", "DlSync", &DELAY_SYNCS, 0)
        .help("Echo time in notes of the tempo"),
    pct("dly_feedback", "Delay Feedback", "DlFb", 40.0).help("How many echoes"),
    pct("dly_tone", "Delay Tone", "DlTone", 35.0).help("Dark worn tape to bright"),
    db("dly_return", "Delay Return", "DlRet", -60.0, 6.0, -6.0)
        .off_at_min()
        .help("Level of the delay"),
    ParamInfo::toggle("tape_on", "Cassette", "Tape", true).help("The cassette master"),
    pct("tape_wow", "Wow", "Wow", 25.0).help("Slow pitch drift of the tape"),
    pct("tape_flutter", "Flutter", "Flutter", 20.0).help("Fast pitch wobble"),
    pct("tape_hiss", "Hiss", "Hiss", 20.0).help("Tape hiss"),
    pct("tape_sat", "Saturation", "Sat", 30.0).help("Tape saturation"),
    ParamInfo::choice("tape_gen", "Generation", "Gen", &GENERATIONS, 0)
        .help("Copies of copies: duller, noisier"),
    db("eq_low", "Master Low", "MLow", -12.0, 12.0, 0.0).help("Master low shelf at 120 Hz"),
    db("eq_high", "Master High", "MHigh", -12.0, 12.0, 0.0).help("Master high shelf at 6 kHz"),
    pct("glue", "Glue", "Glue", 20.0).help("Bus compression that holds it together"),
    ParamInfo::toggle("limiter", "Limiter", "Limit", true).help("Keeps the master below 0 dB"),
    db("master", "Master", "Master", -30.0, 6.0, -3.0).help("Output level"),
    ParamInfo::choice("atmos_kind", "Atmos", "Atmos", &ATMOS_KINDS, 0)
        .help("A bed of wind, fire, rain or cave"),
    db("atmos_level", "Atmos Level", "AtLvl", -40.0, 6.0, -12.0).help("Level of the atmosphere"),
    pct("atmos_tone", "Atmos Tone", "AtTone", 50.0).help("Its character"),
    pct("atmos_motion", "Atmos Motion", "AtMot", 40.0).help("How much it moves"),
    pct("atmos_send", "Atmos Reverb", "AtRev", 30.0).help("Atmosphere into the reverb"),
    ui(ParamInfo::toggle("scene", "Scene", "Scene", true).keep())
        .help("The pixel scene over the LCD"),
    pct("era_noise", "Era Noise", "Noise", 50.0).help("The machine's noise floor"),
    pct("era_drive", "Era Output", "Output", 30.0).help("How hard the output stage is hit"),
    ParamInfo::choice("bend_range", "Bend Range", "Bend", &BENDS, 1)
        .help("Pitch bend in semitones"),
];

const fn concat_params() -> [ParamInfo; PARAM_COUNT] {
    let strips: [[ParamInfo; P_STRIDE]; PARTS] = [
        part_rows!("01", 0),
        part_rows!("02", 1),
        part_rows!("03", 2),
        part_rows!("04", 3),
        part_rows!("05", 4),
        part_rows!("06", 5),
        part_rows!("07", 6),
        part_rows!("08", 7),
        part_rows!("09", 8),
        part_rows!("10", 9),
        part_rows!("11", 10),
        part_rows!("12", 11),
        part_rows!("13", 12),
        part_rows!("14", 13),
        part_rows!("15", 14),
        part_rows!("16", 15),
    ];
    let mut out = [GLOBAL[0]; PARAM_COUNT];
    let mut i = 0;
    while i < G_COUNT {
        out[i] = GLOBAL[i];
        i += 1;
    }
    let mut p = 0;
    while p < PARTS {
        let mut r = 0;
        while r < P_STRIDE {
            out[G_COUNT + p * P_STRIDE + r] = strips[p][r];
            r += 1;
        }
        p += 1;
    }
    out
}

pub static PARAMS: [ParamInfo; PARAM_COUNT] = concat_params();

/// The text slots: each part's own sample (an SFZ, SF2, WAV or FLAC file,
/// or a folder of them), then what the plugin says to NIRUDAW.
pub const STRING_KEYS: [&str; PARTS + 1] = [
    "p01_sample",
    "p02_sample",
    "p03_sample",
    "p04_sample",
    "p05_sample",
    "p06_sample",
    "p07_sample",
    "p08_sample",
    "p09_sample",
    "p10_sample",
    "p11_sample",
    "p12_sample",
    "p13_sample",
    "p14_sample",
    "p15_sample",
    "p16_sample",
    "outputs_used",
];
pub const S_OUTPUTS_USED: usize = PARTS;

/// The part outputs (`Plugin::aux_outputs`).
pub const OUTPUT_NAMES: [&str; PARTS] = [
    "Part 1", "Part 2", "Part 3", "Part 4", "Part 5", "Part 6", "Part 7", "Part 8", "Part 9",
    "Part 10", "Part 11", "Part 12", "Part 13", "Part 14", "Part 15", "Part 16",
];
