//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
//!
//! The global and master rows come first (`G_COUNT` of them), then four
//! track strips of `T_STRIDE` rows each (`tp(track, row)` gives the id).
use niruaudio::param::{ParamInfo, Unit};

pub const TRACKS: usize = 4;

/// The sources a track can play.
pub const SOURCES: [&str; 11] = [
    "Abyss",
    "Choir",
    "Bowed Metal",
    "Felt Piano",
    "Vibraphone",
    "Strings",
    "Muted Brass",
    "Upright Bass",
    "Wavetable",
    "Tape Loop",
    "Atmosphere",
];
pub const SRC_ABYSS: usize = 0;
pub const SRC_CHOIR: usize = 1;
pub const SRC_METAL: usize = 2;
pub const SRC_PIANO: usize = 3;
pub const SRC_VIBES: usize = 4;
pub const SRC_STRINGS: usize = 5;
pub const SRC_BRASS: usize = 6;
pub const SRC_BASS: usize = 7;
pub const SRC_WAVETABLE: usize = 8;
pub const SRC_TAPE: usize = 9;
pub const SRC_ATMOS: usize = 10;

/// Six variants per source; the names are shown in the track's LCD.
pub const VARIANTS: [&str; 6] = ["1", "2", "3", "4", "5", "6"];
pub const VARIANT_NAMES: [[&str; 6]; 11] = [
    [
        "Fathom",
        "Slow FM",
        "Sub Drone",
        "Leviathan",
        "Pressure",
        "Black Glass",
    ],
    [
        "Low Monks",
        "Dark Vowels",
        "Ghost Choir",
        "Throat",
        "Dirge",
        "Whisper",
    ],
    [
        "Bowed Cymbal",
        "Bowed Gong",
        "Scraped Sheet",
        "Water Rods",
        "Struck Plate",
        "Struck Gong",
    ],
    [
        "Felt Grand",
        "Felt Upright",
        "Night Felt",
        "Muffled",
        "Distant",
        "Worn",
    ],
    [
        "Noir Vibes",
        "Slow Motor",
        "Soft Tines",
        "Dark Bars",
        "Glass Bars",
        "Still",
    ],
    [
        "Low Section",
        "Cello",
        "Cello Solo",
        "Tremolo",
        "Sul Pont",
        "Dark Divisi",
    ],
    [
        "Harmon",
        "Muted Horns",
        "Low Trombone",
        "Distant",
        "Tuba Choir",
        "Swell",
    ],
    [
        "Pizzicato",
        "Fingered",
        "Arco",
        "Muted",
        "Night Walk",
        "Deep Arco",
    ],
    ["Throat", "Rosin", "Plenum", "Glass", "Radio", "Tape Voice"],
    [
        "Synced Loop",
        "Pitched",
        "Stretched",
        "Grain Cloud",
        "Reverse",
        "Half Speed",
    ],
    [
        "Night Wind",
        "Rain on Glass",
        "Distant Radio",
        "Deep Earth",
        "Far Engine",
        "Cave Drip",
    ],
];

pub const FX_TYPES: [&str; 8] = [
    "Off",
    "Tape",
    "BBD Chorus",
    "Lo-fi",
    "Soft Drive",
    "Spring",
    "Freeze",
    "Granular",
];
pub const FX_OFF: usize = 0;
pub const FX_TAPE: usize = 1;
pub const FX_CHORUS: usize = 2;
pub const FX_LOFI: usize = 3;
pub const FX_DRIVE: usize = 4;
pub const FX_SPRING: usize = 5;
pub const FX_FREEZE: usize = 6;
pub const FX_GRAIN: usize = 7;

pub const OCTAVES: [&str; 7] = ["-3", "-2", "-1", "0", "+1", "+2", "+3"];
pub const POLYS: [&str; 7] = ["Mono", "2", "4", "6", "8", "12", "16"];
pub const POLY_N: [usize; 7] = [1, 2, 4, 6, 8, 12, 16];
pub const MIDI_CHANNELS: [&str; 17] = [
    "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
/// Where the mod wheel or aftertouch goes on a track.
pub const MOD_TARGETS: [&str; 6] = ["Off", "Darkness", "Motion", "Length", "Texture", "Filter"];
pub const MIDI_MODES: [&str; 2] = ["Armed tracks", "Channel per track"];
pub const SCALES: [&str; 9] = [
    "Off",
    "Aeolian",
    "Dorian",
    "Phrygian",
    "Harmonic Minor",
    "Locrian",
    "Hungarian Minor",
    "Minor Pentatonic",
    "Phrygian Dominant",
];
/// The scale steps (semitones above the root) of each `SCALES` entry.
pub const SCALE_STEPS: [&[u8]; 9] = [
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 9, 10],
    &[0, 1, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 1, 3, 5, 6, 8, 10],
    &[0, 2, 3, 6, 7, 8, 11],
    &[0, 3, 5, 7, 10],
    &[0, 1, 4, 5, 7, 8, 10],
];
pub const ROOTS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
pub const BENDS: [&str; 7] = ["Off", "1", "2", "3", "5", "7", "12"];
pub const BEND_SEMIS: [f32; 7] = [0.0, 1.0, 2.0, 3.0, 5.0, 7.0, 12.0];
pub const SNAPSHOTS: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];
pub const SPACES: [&str; 7] = [
    "Room",
    "Chamber",
    "Plate",
    "Hall",
    "Cathedral",
    "Cave",
    "Abyss",
];
pub const DELAY_SYNCS: [&str; 10] = [
    "Free", "1/8", "1/8 D", "1/4", "1/4 D", "1/2", "1/2 D", "1 bar", "2 bars", "4 bars",
];
/// Quarter notes per `DELAY_SYNCS` entry (0: free, the Time knob).
pub const DELAY_SYNC_BEATS: [f64; 10] = [0.0, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 8.0, 16.0];
pub const HEADS: [&str; 7] = ["1", "2", "3", "1+2", "1+3", "2+3", "1+2+3"];
pub const MACHINES: [&str; 4] = ["Off", "Cassette", "Reel 15", "Reel 30"];
pub const BOUNCE_BARS: [&str; 6] = ["1 bar", "2 bars", "4 bars", "8 bars", "16 bars", "32 bars"];
pub const BOUNCE_BAR_N: [f64; 6] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
pub const TRACK_NAMES: [&str; TRACKS] = ["Track 1", "Track 2", "Track 3", "Track 4"];

// ---- Global rows ----------------------------------------------------------
pub const MIDI_MODE: usize = 0;
pub const SCALE: usize = 1;
pub const ROOT: usize = 2;
pub const BEND_RANGE: usize = 3;
pub const SNAPSHOT: usize = 4;
pub const MORPH_TIME: usize = 5;
pub const REV_SPACE: usize = 6;
pub const REV_DECAY: usize = 7;
pub const REV_SIZE: usize = 8;
pub const REV_TONE: usize = 9;
pub const REV_SHIMMER: usize = 10;
pub const REV_FREEZE: usize = 11;
pub const REV_RETURN: usize = 12;
pub const DLY_TIME: usize = 13;
pub const DLY_SYNC: usize = 14;
pub const DLY_FEEDBACK: usize = 15;
pub const DLY_HEADS: usize = 16;
pub const DLY_WOW: usize = 17;
pub const DLY_TONE: usize = 18;
pub const DLY_RETURN: usize = 19;
pub const TAPE_MACHINE: usize = 20;
pub const TAPE_DRIVE: usize = 21;
pub const TAPE_HISS: usize = 22;
pub const GLUE: usize = 23;
pub const CEILING: usize = 24;
pub const MASTER: usize = 25;
pub const TEMPO: usize = 26;
pub const BOUNCE_TO: usize = 27;
pub const BOUNCE_LEN: usize = 28;
/// Four toggles: which tracks a bounce takes.
pub const BOUNCE_FROM: usize = 29;
pub const MUTATE_AMOUNT: usize = 33;
pub const REV_PREDELAY: usize = 34;
pub const DLY_PINGPONG: usize = 35;
pub const G_COUNT: usize = 36;

// ---- Track rows (`tp(t, row)`) ---------------------------------------------
pub const T_SOURCE: usize = 0;
pub const T_VARIANT: usize = 1;
pub const T_DARKNESS: usize = 2;
pub const T_MOTION: usize = 3;
pub const T_LENGTH: usize = 4;
pub const T_TEXTURE: usize = 5;
pub const T_CUTOFF: usize = 6;
pub const T_RESO: usize = 7;
pub const T_ATTACK: usize = 8;
pub const T_DECAY: usize = 9;
pub const T_SUSTAIN: usize = 10;
pub const T_RELEASE: usize = 11;
pub const T_OCTAVE: usize = 12;
pub const T_TUNE: usize = 13;
pub const T_POLY: usize = 14;
pub const T_GLIDE: usize = 15;
pub const T_LEGATO: usize = 16;
pub const T_FX1: usize = 17;
pub const T_FX1_AMT: usize = 18;
pub const T_FX2: usize = 19;
pub const T_FX2_AMT: usize = 20;
pub const T_TRIM: usize = 21;
pub const T_EQ_LOW: usize = 22;
pub const T_EQ_MID: usize = 23;
pub const T_EQ_HIGH: usize = 24;
pub const T_SEND_A: usize = 25;
pub const T_SEND_B: usize = 26;
pub const T_PAN: usize = 27;
pub const T_FADER: usize = 28;
pub const T_MUTE: usize = 29;
pub const T_SOLO: usize = 30;
pub const T_ARM: usize = 31;
pub const T_KEY_LO: usize = 32;
pub const T_KEY_HI: usize = 33;
pub const T_CHANNEL: usize = 34;
pub const T_VELOCITY: usize = 35;
pub const T_WHEEL: usize = 36;
pub const T_PRESSURE: usize = 37;
pub const T_MID_FREQ: usize = 38;
pub const T_STRIDE: usize = 39;

pub const PARAM_COUNT: usize = G_COUNT + TRACKS * T_STRIDE;

/// The id of row `row` of track `t`.
#[inline]
pub const fn tp(t: usize, row: usize) -> usize {
    G_COUNT + t * T_STRIDE + row
}

/// The track and row of a track parameter id.
pub const fn track_of(id: usize) -> Option<(usize, usize)> {
    if id < G_COUNT || id >= PARAM_COUNT {
        None
    } else {
        Some(((id - G_COUNT) / T_STRIDE, (id - G_COUNT) % T_STRIDE))
    }
}

/// A setting the host does not automate (the bounce choices, Mutate).
const fn ui(mut p: ParamInfo) -> ParamInfo {
    p.automatable = false;
    p
}

const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}

const fn ms(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    min: f32,
    max: f32,
    d: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, min, max, d, Unit::Ms).skewed(0.3)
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

/// The rows of one track, keys made unique by the track number.
macro_rules! track_rows {
    ($n:literal) => {
        [
            ParamInfo::choice(
                concat!("t", $n, "_source"),
                concat!("Track ", $n, " Source"),
                concat!("Src", $n),
                &SOURCES,
                0,
            )
            .help("What this track plays"),
            ParamInfo::choice(
                concat!("t", $n, "_variant"),
                concat!("Track ", $n, " Variant"),
                concat!("Var", $n),
                &VARIANTS,
                0,
            )
            .help("A flavour of the source"),
            pct(
                concat!("t", $n, "_darkness"),
                concat!("Track ", $n, " Darkness"),
                concat!("Dark", $n),
                40.0,
            )
            .help("Darker, lower, more shadow"),
            pct(
                concat!("t", $n, "_motion"),
                concat!("Track ", $n, " Motion"),
                concat!("Motn", $n),
                30.0,
            )
            .help("Slow movement inside the sound"),
            pct(
                concat!("t", $n, "_length"),
                concat!("Track ", $n, " Length"),
                concat!("Len", $n),
                50.0,
            )
            .help("How long notes ring and fade"),
            pct(
                concat!("t", $n, "_texture"),
                concat!("Track ", $n, " Texture"),
                concat!("Text", $n),
                30.0,
            )
            .help("Grain, breath, bow and wear"),
            ParamInfo::float(
                concat!("t", $n, "_cutoff"),
                concat!("Track ", $n, " Filter"),
                concat!("Filt", $n),
                40.0,
                18000.0,
                6000.0,
                Unit::Hz,
            )
            .skewed(0.25)
            .help("Low-pass filter cutoff"),
            pct(
                concat!("t", $n, "_reso"),
                concat!("Track ", $n, " Resonance"),
                concat!("Reso", $n),
                10.0,
            )
            .help("Filter resonance"),
            ms(
                concat!("t", $n, "_attack"),
                concat!("Track ", $n, " Attack"),
                concat!("Att", $n),
                1.0,
                60000.0,
                20.0,
            )
            .help("Fade in, up to a minute"),
            ms(
                concat!("t", $n, "_decay"),
                concat!("Track ", $n, " Decay"),
                concat!("Dec", $n),
                10.0,
                60000.0,
                2000.0,
            )
            .help("Fall to the sustain level"),
            pct(
                concat!("t", $n, "_sustain"),
                concat!("Track ", $n, " Sustain"),
                concat!("Sus", $n),
                100.0,
            )
            .help("Level while the key is held"),
            ms(
                concat!("t", $n, "_release"),
                concat!("Track ", $n, " Release"),
                concat!("Rel", $n),
                10.0,
                60000.0,
                1500.0,
            )
            .help("Fade out after the key, up to a minute"),
            ParamInfo::choice(
                concat!("t", $n, "_octave"),
                concat!("Track ", $n, " Octave"),
                concat!("Oct", $n),
                &OCTAVES,
                3,
            )
            .help("Octave shift"),
            ParamInfo::float(
                concat!("t", $n, "_tune"),
                concat!("Track ", $n, " Tune"),
                concat!("Tune", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Fine tune in cents"),
            ParamInfo::choice(
                concat!("t", $n, "_poly"),
                concat!("Track ", $n, " Voices"),
                concat!("Poly", $n),
                &POLYS,
                4,
            )
            .help("How many notes at once"),
            ParamInfo::float(
                concat!("t", $n, "_glide"),
                concat!("Track ", $n, " Glide"),
                concat!("Glid", $n),
                0.0,
                5000.0,
                0.0,
                Unit::Ms,
            )
            .skewed(0.35)
            .off_at_min()
            .help("Slow slide between notes"),
            ParamInfo::toggle(
                concat!("t", $n, "_legato"),
                concat!("Track ", $n, " Legato"),
                concat!("Leg", $n),
                false,
            )
            .help("Glide only while a key is held"),
            ParamInfo::choice(
                concat!("t", $n, "_fx1"),
                concat!("Track ", $n, " FX 1"),
                concat!("FxA", $n),
                &FX_TYPES,
                0,
            )
            .help("First effect slot"),
            pct(
                concat!("t", $n, "_fx1_amount"),
                concat!("Track ", $n, " FX 1 Amount"),
                concat!("FxAm", $n),
                40.0,
            )
            .help("How much of the first effect"),
            ParamInfo::choice(
                concat!("t", $n, "_fx2"),
                concat!("Track ", $n, " FX 2"),
                concat!("FxB", $n),
                &FX_TYPES,
                0,
            )
            .help("Second effect slot"),
            pct(
                concat!("t", $n, "_fx2_amount"),
                concat!("Track ", $n, " FX 2 Amount"),
                concat!("FxBm", $n),
                40.0,
            )
            .help("How much of the second effect"),
            db(
                concat!("t", $n, "_trim"),
                concat!("Track ", $n, " Trim"),
                concat!("Trim", $n),
                -24.0,
                24.0,
                0.0,
            )
            .help("Input gain before the EQ"),
            db(
                concat!("t", $n, "_eq_low"),
                concat!("Track ", $n, " EQ Low"),
                concat!("Low", $n),
                -15.0,
                15.0,
                0.0,
            )
            .help("Low shelf at 120 Hz"),
            db(
                concat!("t", $n, "_eq_mid"),
                concat!("Track ", $n, " EQ Mid"),
                concat!("Mid", $n),
                -15.0,
                15.0,
                0.0,
            )
            .help("Mid bell at the Mid Freq"),
            db(
                concat!("t", $n, "_eq_high"),
                concat!("Track ", $n, " EQ High"),
                concat!("High", $n),
                -15.0,
                15.0,
                0.0,
            )
            .help("High shelf at 6 kHz"),
            pct(
                concat!("t", $n, "_send_a"),
                concat!("Track ", $n, " Send A"),
                concat!("SndA", $n),
                25.0,
            )
            .help("Send A: the master reverb"),
            pct(
                concat!("t", $n, "_send_b"),
                concat!("Track ", $n, " Send B"),
                concat!("SndB", $n),
                10.0,
            )
            .help("Send B: the master tape delay"),
            ParamInfo::float(
                concat!("t", $n, "_pan"),
                concat!("Track ", $n, " Pan"),
                concat!("Pan", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Left and right"),
            ParamInfo::float(
                concat!("t", $n, "_fader"),
                concat!("Track ", $n, " Fader"),
                concat!("Fadr", $n),
                -60.0,
                6.0,
                -6.0,
                Unit::Db,
            )
            .skewed(2.2)
            .off_at_min()
            .help("Track level"),
            ParamInfo::toggle(
                concat!("t", $n, "_mute"),
                concat!("Track ", $n, " Mute"),
                concat!("Mute", $n),
                false,
            )
            .help("Silence this track"),
            ParamInfo::toggle(
                concat!("t", $n, "_solo"),
                concat!("Track ", $n, " Solo"),
                concat!("Solo", $n),
                false,
            )
            .help("Hear only the soloed tracks"),
            ParamInfo::toggle(
                concat!("t", $n, "_arm"),
                concat!("Track ", $n, " Arm"),
                concat!("Arm", $n),
                false,
            )
            .help("The keyboard plays this track"),
            ParamInfo::float(
                concat!("t", $n, "_key_lo"),
                concat!("Track ", $n, " Key Low"),
                concat!("KLo", $n),
                0.0,
                127.0,
                0.0,
                Unit::None,
            )
            .help("Lowest key this track hears"),
            ParamInfo::float(
                concat!("t", $n, "_key_hi"),
                concat!("Track ", $n, " Key High"),
                concat!("KHi", $n),
                0.0,
                127.0,
                127.0,
                Unit::None,
            )
            .help("Highest key this track hears"),
            ParamInfo::choice(
                concat!("t", $n, "_channel"),
                concat!("Track ", $n, " MIDI Channel"),
                concat!("Chan", $n),
                &MIDI_CHANNELS,
                $n,
            )
            .help("MIDI channel (Channel per track)"),
            pct(
                concat!("t", $n, "_velocity"),
                concat!("Track ", $n, " Velocity"),
                concat!("Vel", $n),
                60.0,
            )
            .help("How much velocity changes the level"),
            ParamInfo::choice(
                concat!("t", $n, "_wheel"),
                concat!("Track ", $n, " Wheel To"),
                concat!("Whl", $n),
                &MOD_TARGETS,
                2,
            )
            .help("What the mod wheel moves"),
            ParamInfo::choice(
                concat!("t", $n, "_pressure"),
                concat!("Track ", $n, " Pressure To"),
                concat!("Prs", $n),
                &MOD_TARGETS,
                5,
            )
            .help("What aftertouch moves"),
            ParamInfo::float(
                concat!("t", $n, "_mid_freq"),
                concat!("Track ", $n, " Mid Freq"),
                concat!("MidF", $n),
                150.0,
                6000.0,
                800.0,
                Unit::Hz,
            )
            .skewed(0.3)
            .help("Centre of the mid EQ band"),
        ]
    };
}

const fn global_rows() -> [ParamInfo; G_COUNT] {
    [
        ParamInfo::choice("midi_mode", "MIDI Mode", "MIDI", &MIDI_MODES, 0)
            .keep()
            .help("Armed tracks, or one channel per track"),
        ParamInfo::choice("scale", "Scale", "Scale", &SCALES, 0).help("Keys snap into this scale"),
        ParamInfo::choice("root", "Root", "Root", &ROOTS, 9).help("The scale's root note"),
        ParamInfo::choice("bend_range", "Bend Range", "Bend", &BENDS, 2)
            .help("Pitch bend in semitones"),
        ParamInfo::choice("snapshot", "Snapshot", "Snap", &SNAPSHOTS, 0)
            .help("Recall a snapshot (morphs over Morph)"),
        ParamInfo::float(
            "morph_time",
            "Morph Time",
            "Morph",
            0.0,
            60000.0,
            4000.0,
            Unit::Ms,
        )
        .skewed(0.35)
        .help("How slowly snapshots morph"),
        ParamInfo::choice("rev_space", "Reverb Space", "Space", &SPACES, 4)
            .help("Kind of space, room to abyss"),
        ParamInfo::float(
            "rev_decay",
            "Reverb Decay",
            "RevDec",
            200.0,
            60000.0,
            9000.0,
            Unit::Ms,
        )
        .skewed(0.3)
        .help("Reverb tail, up to a minute"),
        pct("rev_size", "Reverb Size", "RevSize", 70.0).help("Small and close to enormous"),
        pct("rev_tone", "Reverb Tone", "RevTone", 35.0).help("Dark to open tail"),
        pct("rev_shimmer", "Reverb Shimmer", "Shimmr", 0.0).help("Tail sinking an octave down"),
        ParamInfo::toggle("rev_freeze", "Reverb Freeze", "Freeze", false)
            .help("Hold the reverb tail forever"),
        db("rev_return", "Reverb Return", "RevRet", -60.0, 6.0, -3.0)
            .off_at_min()
            .help("Level of the reverb return"),
        ParamInfo::float(
            "dly_time",
            "Delay Time",
            "DlyTime",
            40.0,
            4000.0,
            700.0,
            Unit::Ms,
        )
        .skewed(0.4)
        .help("Echo time when not synced"),
        ParamInfo::choice("dly_sync", "Delay Sync", "DlySync", &DELAY_SYNCS, 4)
            .help("Echo time in notes of the tempo"),
        pct("dly_feedback", "Delay Feedback", "DlyFb", 45.0).help("How many echoes"),
        ParamInfo::choice("dly_heads", "Delay Heads", "Heads", &HEADS, 3)
            .help("Which tape heads play"),
        pct("dly_wow", "Delay Wear", "DlyWear", 35.0).help("Wow, flutter and tape age"),
        pct("dly_tone", "Delay Tone", "DlyTone", 35.0).help("Dark to bright echoes"),
        db("dly_return", "Delay Return", "DlyRet", -60.0, 6.0, -6.0)
            .off_at_min()
            .help("Level of the delay return"),
        ParamInfo::choice("tape_machine", "Tape Machine", "Machine", &MACHINES, 1)
            .help("Cassette or reel on the master"),
        pct("tape_drive", "Tape Drive", "TpDrive", 30.0).help("Saturation and squash"),
        pct("tape_hiss", "Tape Hiss", "Hiss", 0.0).help("A faint tape hiss"),
        pct("glue", "Glue", "Glue", 30.0).help("Gentle bus compression"),
        db("ceiling", "Ceiling", "Ceil", -12.0, 0.0, -1.0).help("The soft limiter's ceiling"),
        db("master", "Master", "Master", -36.0, 6.0, 0.0).help("Master level"),
        ParamInfo::float("tempo", "Tempo", "Tempo", 30.0, 240.0, 72.0, Unit::None)
            .keep()
            .help("Tempo without a host"),
        ui(ParamInfo::choice(
            "bounce_to",
            "Bounce To",
            "BncTo",
            &TRACK_NAMES,
            3,
        ))
        .keep()
        .help("The track that receives the bounce"),
        ui(ParamInfo::choice(
            "bounce_len",
            "Bounce Length",
            "BncLen",
            &BOUNCE_BARS,
            2,
        ))
        .keep()
        .help("How many bars to bounce"),
        ui(ParamInfo::toggle(
            "bounce_1",
            "Bounce Track 1",
            "Bnc1",
            true,
        ))
        .keep()
        .help("Track 1 goes into the bounce"),
        ui(ParamInfo::toggle(
            "bounce_2",
            "Bounce Track 2",
            "Bnc2",
            true,
        ))
        .keep()
        .help("Track 2 goes into the bounce"),
        ui(ParamInfo::toggle(
            "bounce_3",
            "Bounce Track 3",
            "Bnc3",
            true,
        ))
        .keep()
        .help("Track 3 goes into the bounce"),
        ui(ParamInfo::toggle(
            "bounce_4",
            "Bounce Track 4",
            "Bnc4",
            false,
        ))
        .keep()
        .help("Track 4 goes into the bounce"),
        ui(pct("mutate", "Mutate Amount", "Mutate", 35.0))
            .keep()
            .help("How far Mutate moves things"),
        ParamInfo::float(
            "rev_predelay",
            "Reverb Pre-delay",
            "PreDly",
            0.0,
            500.0,
            40.0,
            Unit::Ms,
        )
        .skewed(0.5)
        .help("Gap before the reverb"),
        ParamInfo::toggle("dly_pingpong", "Delay Ping-pong", "PingPg", false)
            .help("Echoes cross left and right"),
    ]
}

const G: [ParamInfo; G_COUNT] = global_rows();
const T1: [ParamInfo; T_STRIDE] = track_rows!(1);
const T2: [ParamInfo; T_STRIDE] = track_rows!(2);
const T3: [ParamInfo; T_STRIDE] = track_rows!(3);
const T4: [ParamInfo; T_STRIDE] = track_rows!(4);

const fn build() -> [ParamInfo; PARAM_COUNT] {
    let mut out = [G[0]; PARAM_COUNT];
    let mut i = 0;
    while i < G_COUNT {
        out[i] = G[i];
        i += 1;
    }
    let mut r = 0;
    while r < T_STRIDE {
        out[tp(0, r)] = T1[r];
        out[tp(1, r)] = T2[r];
        out[tp(2, r)] = T3[r];
        out[tp(3, r)] = T4[r];
        r += 1;
    }
    out
}

pub static PARAMS: [ParamInfo; PARAM_COUNT] = build();

/// Text slots (`Plugin::strings`): a sample file per track, then the
/// bounced audio per track (encoded, see `niruaudio`'s audio text codec).
pub const STR_SAMPLE: usize = 0;
pub const STR_BOUNCE: usize = STR_SAMPLE + TRACKS;
pub const STR_COUNT: usize = STR_BOUNCE + TRACKS;
pub const STRING_KEYS: [&str; STR_COUNT] = [
    "sample1", "sample2", "sample3", "sample4", "bounce1", "bounce2", "bounce3", "bounce4",
];

/// Data words (`Plugin::data_len`): the eight snapshots. Word 0 is the
/// layout version; then per snapshot one word of flags (bit 0: stored)
/// and `SNAP_PARAMS.len()` values as f32 bits.
pub const DATA_VERSION: u32 = 1;
pub const SNAP_WORDS: usize = 1 + SNAP_COUNT;
pub const DATA_LEN: usize = 1 + 8 * SNAP_WORDS;

/// The parameters a snapshot holds: every track row but the MIDI routing,
/// and the master's sound.
pub const SNAP_GLOBAL: [usize; 20] = [
    REV_SPACE,
    REV_DECAY,
    REV_SIZE,
    REV_TONE,
    REV_SHIMMER,
    REV_FREEZE,
    REV_RETURN,
    REV_PREDELAY,
    DLY_TIME,
    DLY_SYNC,
    DLY_FEEDBACK,
    DLY_HEADS,
    DLY_WOW,
    DLY_TONE,
    DLY_RETURN,
    DLY_PINGPONG,
    TAPE_DRIVE,
    TAPE_HISS,
    GLUE,
    MASTER,
];
/// Track rows left out of snapshots (how the keyboard reaches a track).
pub const SNAP_SKIP_ROWS: [usize; 6] = [T_ARM, T_KEY_LO, T_KEY_HI, T_CHANNEL, T_WHEEL, T_PRESSURE];
pub const SNAP_COUNT: usize = SNAP_GLOBAL.len() + TRACKS * (T_STRIDE - SNAP_SKIP_ROWS.len());

/// The parameter ids a snapshot holds, in storage order.
pub fn snap_params() -> [usize; SNAP_COUNT] {
    let mut out = [0usize; SNAP_COUNT];
    let mut n = 0;
    for &g in SNAP_GLOBAL.iter() {
        out[n] = g;
        n += 1;
    }
    for t in 0..TRACKS {
        for r in 0..T_STRIDE {
            if !SNAP_SKIP_ROWS.contains(&r) {
                out[n] = tp(t, r);
                n += 1;
            }
        }
    }
    out
}

/// The default values, in table order.
pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_tidy() {
        let mut seen = std::collections::HashSet::new();
        for p in PARAMS.iter() {
            assert!(seen.insert(p.key), "duplicate key {}", p.key);
            assert!(p
                .key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
            assert!(p.short.len() <= 8, "{} short name too long", p.key);
            assert!(p.default >= p.min && p.default <= p.max, "{}", p.key);
        }
        assert_eq!(PARAMS.len(), PARAM_COUNT);
    }

    #[test]
    fn track_ids_round_trip() {
        for t in 0..TRACKS {
            for r in 0..T_STRIDE {
                assert_eq!(track_of(tp(t, r)), Some((t, r)));
            }
        }
        assert_eq!(track_of(MASTER), None);
        assert_eq!(PARAMS[tp(2, T_FADER)].key, "t3_fader");
        assert_eq!(PARAMS[tp(0, T_CHANNEL)].default, 1.0);
        assert_eq!(PARAMS[tp(3, T_CHANNEL)].default, 4.0);
    }

    #[test]
    fn snapshots_hold_the_sound_not_the_routing() {
        let s = snap_params();
        assert!(s.contains(&tp(1, T_DARKNESS)));
        assert!(!s.contains(&tp(1, T_ARM)));
        assert!(!s.contains(&SNAPSHOT));
        let mut u = s.to_vec();
        u.sort();
        u.dedup();
        assert_eq!(u.len(), SNAP_COUNT);
    }
}
