//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
use niruaudio::param::{ParamInfo, Unit};

pub const MODES: [&str; 2] = ["Poly", "Legato"];
pub const CHORDS: [&str; 9] = [
    "Off", "Fifth", "Octave", "Minor", "Major", "Sus4", "Minor 7", "Tritone", "Cluster",
];
/// Intervals (semitones) each played key sounds, per `CHORDS` entry.
pub const CHORD_NOTES: [&[i32]; 9] = [
    &[0],
    &[0, 7],
    &[0, 12],
    &[0, 3, 7],
    &[0, 4, 7],
    &[0, 5, 7],
    &[0, 3, 7, 10],
    &[0, 6],
    &[0, 1, 2],
];
pub const SIZES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];
pub const CHOIR_TYPES: [&str; 5] = ["Male", "Female", "Mixed", "Monks", "Ghost"];
pub const ARTICULATIONS: [&str; 4] = ["Sustain", "Marcato", "Tremolo", "Spiccato"];
pub const DIVISI: [&str; 5] = ["Unison", "Oct Down", "Oct Up", "Fifths", "Full"];
pub const OCTAVES: [&str; 4] = ["-2", "-1", "0", "+1"];
pub const TEXTURES: [&str; 4] = ["Wind", "Rumble", "Cavern", "Embers"];

pub const MODE: usize = 0;
pub const GLIDE: usize = 1;
pub const HOLD: usize = 2;
pub const CHORD: usize = 3;
pub const ATTACK: usize = 4;
pub const RELEASE: usize = 5;
pub const VELOCITY: usize = 6;
pub const DYNAMICS: usize = 7;
pub const WHEEL: usize = 8;
pub const ENSEMBLE: usize = 9;
pub const SPREAD: usize = 10;
pub const SCATTER: usize = 11;
pub const VIBRATO: usize = 12;
pub const VIB_RATE: usize = 13;
pub const CLUSTER: usize = 14;
pub const MOTION: usize = 15;
pub const CHOIR: usize = 16;
pub const CHOIR_TYPE: usize = 17;
pub const VOWEL: usize = 18;
pub const BREATH: usize = 19;
pub const THROAT: usize = 20;
pub const OVERTONE: usize = 21;
pub const CHOIR_OCT: usize = 22;
pub const STRINGS: usize = 23;
pub const ARTIC: usize = 24;
pub const SECTION: usize = 25;
pub const BOW: usize = 26;
pub const PONTI: usize = 27;
pub const STR_TONE: usize = 28;
pub const STR_OCT: usize = 29;
pub const BRASS: usize = 30;
pub const BRASS_TONE: usize = 31;
pub const BRASS_OCT: usize = 32;
pub const TEXTURE: usize = 33;
pub const TEX_KIND: usize = 34;
pub const TEX_TONE: usize = 35;
pub const SPACE: usize = 36;
pub const ROOM: usize = 37;
pub const DECAY: usize = 38;
pub const SPACE_TONE: usize = 39;
pub const WIDTH: usize = 40;
pub const DRIVE: usize = 41;
pub const DARKNESS: usize = 42;
pub const AGE: usize = 43;
pub const OUTPUT: usize = 44;

pub const COUNT: usize = 45;

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("mode", "Play Mode", "Mode", &MODES, 0).help("Chords, or one gliding line"),
    ParamInfo::float("glide", "Glide", "Glide", 0.0, 3000.0, 0.0, Unit::Ms)
        .skewed(0.4)
        .off_at_min()
        .help("Slide time between legato notes"),
    ParamInfo::toggle("hold", "Hold", "Hold", false).help("Latch: notes ring on without keys"),
    ParamInfo::choice("chord", "Chord", "Chord", &CHORDS, 0).help("One key plays this chord"),
    ParamInfo::float("attack", "Attack", "Attack", 5.0, 20000.0, 600.0, Unit::Ms)
        .skewed(0.3)
        .help("Fade-in time of a note"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        20.0,
        30000.0,
        2500.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Fade-out after the key is lifted"),
    pct("velocity", "Velocity", "Velo", 50.0).help("How much key force sets the level"),
    pct("dynamics", "Dynamics", "Dynamic", 70.0).help("Soft and dark to loud and bright"),
    pct("wheel", "Mod Wheel", "Wheel", 100.0).help("How much the mod wheel sets dynamics"),
    ParamInfo::choice("ensemble", "Ensemble", "Ensembl", &SIZES, 5)
        .help("Singers and players per note"),
    pct("spread", "Spread", "Spread", 40.0).help("Detune between the ensemble voices"),
    pct("scatter", "Scatter", "Scatter", 40.0).help("Loose timing and pitch, like people"),
    pct("vibrato", "Vibrato", "Vibrato", 35.0).help("Vibrato depth, different per voice"),
    ParamInfo::float(
        "vib_rate",
        "Vibrato Rate",
        "Vib Rate",
        3.0,
        8.0,
        5.2,
        Unit::Hz,
    )
    .help("Mean vibrato speed"),
    pct("cluster", "Cluster", "Cluster", 0.0).help("Voices fan out to semitone clusters"),
    pct("motion", "Motion", "Motion", 40.0).help("Slow drift of vowels, overtones, wind"),
    pct("choir", "Choir Level", "Choir", 70.0).help("Level of the choir"),
    ParamInfo::choice("choir_type", "Choir Type", "Voices", &CHOIR_TYPES, 2)
        .help("Who sings: men, women, monks, ghosts"),
    pct("vowel", "Vowel", "Vowel", 25.0).help("Vowel: OO, OH, AH, EH, EE"),
    pct("breath", "Breath", "Breath", 20.0).help("Air and breath in the voices"),
    pct("throat", "Throat", "Throat", 0.0).help("Undertone an octave down (kargyraa)"),
    pct("overtone", "Overtone", "Overtone", 0.0).help("Whistling overtone singing"),
    ParamInfo::choice("choir_oct", "Choir Octave", "Ch Oct", &OCTAVES, 2)
        .help("Choir octaves lower or higher"),
    pct("strings", "Strings Level", "Strings", 60.0).help("Level of the string section"),
    ParamInfo::choice("artic", "Articulation", "Artic", &ARTICULATIONS, 0)
        .help("Bowing: long, accented, trem, short"),
    ParamInfo::choice("section", "Section", "Section", &DIVISI, 0)
        .help("Divisi: octaves or fifths added"),
    pct("bow", "Bow Noise", "Bow", 30.0).help("Bow hair, rosin and scrape"),
    pct("ponti", "Sul Ponticello", "Ponti", 0.0).help("Bow near the bridge: glassy, thin"),
    pct("str_tone", "Strings Tone", "Tone", 50.0).help("Darker or brighter strings"),
    ParamInfo::choice("str_oct", "Strings Octave", "St Oct", &OCTAVES, 2)
        .help("Strings octaves lower or higher"),
    pct("brass", "Brass Level", "Brass", 0.0).help("Low horn swells"),
    pct("brass_tone", "Brass Tone", "Brassy", 50.0).help("Mellow horn to blaring brass"),
    ParamInfo::choice("brass_oct", "Brass Octave", "Br Oct", &OCTAVES, 1)
        .help("Brass octaves lower or higher"),
    pct("texture", "Texture Level", "Texture", 0.0).help("Wind, rumble or fire under it"),
    ParamInfo::choice("tex_kind", "Texture Kind", "Kind", &TEXTURES, 0)
        .help("Wind, rumble, cavern or embers"),
    pct("tex_tone", "Texture Tone", "Tex Tone", 50.0).help("Darker or brighter texture"),
    pct("space", "Space", "Space", 45.0).help("Level of the hall"),
    pct("room", "Room Size", "Size", 75.0).help("Chapel to cathedral"),
    ParamInfo::float("decay", "Decay", "Decay", 1000.0, 30000.0, 6000.0, Unit::Ms)
        .skewed(0.4)
        .help("Reverb decay time"),
    pct("space_tone", "Space Tone", "Rv Tone", 40.0).help("Stone dark to bright hall"),
    ParamInfo::float("width", "Width", "Width", 0.0, 150.0, 100.0, Unit::Percent)
        .help("How wide the sections sit"),
    pct("drive", "Drive", "Drive", 0.0).help("Warm tape saturation"),
    pct("darkness", "Darkness", "Dark", 20.0).help("Low-pass over the whole sound"),
    pct("age", "Tape Age", "Age", 0.0).help("Worn tape: dull top, hiss, wow"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
];
