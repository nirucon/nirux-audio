//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row (or a choice).
use niruaudio::param::{ParamInfo, Unit};

/// Key names with middle C = C4 = 60 (as in the rest of NIRUX AUDIO).
pub const NOTES: [&str; 128] = [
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

pub const MODES: [&str; 4] = ["Classic", "Granular", "Slice", "Multi"];
pub const M_CLASSIC: usize = 0;
pub const M_GRANULAR: usize = 1;
pub const M_SLICE: usize = 2;
/// A multisampled instrument pack (zones, layers, round robins).
pub const M_MULTI: usize = 3;
/// MULTI: how held notes sustain past their loop start.
pub const SUSTAINS: [&str; 2] = ["Loop", "Freeze"];
/// MULTI: the articulations one can choose (named by the pack).
pub const ARTS: [&str; 16] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

pub const SLICE_BY: [&str; 2] = ["Equal", "Transient"];
pub const SLICE_COUNTS: [&str; 9] = ["2", "4", "8", "12", "16", "24", "32", "48", "64"];
pub const SLICE_NUMBERS: [usize; 9] = [2, 4, 8, 12, 16, 24, 32, 48, 64];
/// The first slice plays on this key (C1), the next on the key above.
pub const SLICE_KEY: u8 = 24;

pub const VOICE_COUNTS: [&str; 3] = ["8", "12", "16"];
pub const VOICE_NUMBERS: [usize; 3] = [8, 12, 16];
pub const VOICE_MODES: [&str; 3] = ["Poly", "Mono", "Legato"];
/// How a note plays the sample (Classic): keys start and stop it, a
/// one-shot plays to its end, a drum plays to its end at its own pitch.
pub const TRIGGERS: [&str; 3] = ["Keys", "1-shot", "Drum"];
pub const T_KEYS: usize = 0;
pub const T_DRUM: usize = 2;
pub const BENDS: [&str; 7] = ["1", "2", "3", "5", "7", "12", "24"];
pub const BEND_SEMIS: [f32; 7] = [1.0, 2.0, 3.0, 5.0, 7.0, 12.0, 24.0];
pub const FILTER_TYPES: [&str; 5] = ["Off", "Ladder", "Low", "Band", "High"];
pub const LFO_SHAPES: [&str; 4] = ["Sine", "Triangle", "S&H", "Smooth"];

// Row indices.
pub const MODE: usize = 0;
pub const ROOT: usize = 1;
pub const TRANSPOSE: usize = 2;
pub const FINE: usize = 3;
pub const START: usize = 4;
pub const END: usize = 5;
pub const LOOP: usize = 6;
pub const LOOP_START: usize = 7;
pub const LOOP_END: usize = 8;
pub const XFADE: usize = 9;
pub const REVERSE: usize = 10;
pub const NORMALIZE: usize = 11;
pub const POSITION: usize = 12;
pub const SPRAY: usize = 13;
pub const SIZE: usize = 14;
pub const DENSITY: usize = 15;
pub const SCATTER: usize = 16;
pub const STRETCH: usize = 17;
pub const FREEZE: usize = 18;
pub const SLICE_MODE: usize = 19;
pub const SLICES: usize = 20;
pub const SENS: usize = 21;
pub const VOICES: usize = 22;
pub const VOICE_MODE: usize = 23;
pub const GLIDE: usize = 24;
pub const BEND: usize = 25;
pub const VELOCITY: usize = 26;
pub const ATTACK: usize = 27;
pub const DECAY: usize = 28;
pub const SUSTAIN: usize = 29;
pub const RELEASE: usize = 30;
pub const FILTER: usize = 31;
pub const CUTOFF: usize = 32;
pub const RESO: usize = 33;
pub const FENV: usize = 34;
pub const FATTACK: usize = 35;
pub const FDECAY: usize = 36;
pub const KEYTRACK: usize = 37;
pub const LFO_SHAPE: usize = 38;
pub const LFO_RATE: usize = 39;
pub const LFO_PITCH: usize = 40;
pub const LFO_FILTER: usize = 41;
pub const LFO_POS: usize = 42;
pub const DRIVE: usize = 43;
pub const AGE: usize = 44;
pub const REVERB: usize = 45;
pub const RV_SIZE: usize = 46;
pub const RV_DECAY: usize = 47;
pub const WIDTH: usize = 48;
pub const OUTPUT: usize = 49;
pub const TRIGGER: usize = 50;
pub const ARTICULATION: usize = 51;
pub const WHEEL_XF: usize = 52;
pub const SUSTAIN_MODE: usize = 53;
// Drum pieces (NIRU-DS layered drum packs, `multi::drumpack`).
pub const LAYER_XF: usize = 54;
pub const VEL_CURVE: usize = 55;
pub const RR_MODE: usize = 56;
pub const HAT_CC4: usize = 57;

pub const COUNT: usize = 58;

/// Drum pieces: how round robins are chosen.
pub const RR_MODES: [&str; 2] = ["Random", "Cycle"];

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("mode", "Play Mode", "Mode", &MODES, 0)
        .help("Classic, granular, slices or a pack"),
    ParamInfo::choice("root", "Root Key", "Root", &NOTES, 60)
        .help("The key that plays the sample as is"),
    ParamInfo::float(
        "transpose",
        "Transpose",
        "Transp",
        -24.0,
        24.0,
        0.0,
        Unit::Signed,
    )
    .help("Pitch shift in semitones"),
    ParamInfo::float(
        "fine",
        "Fine Tune",
        "Fine",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Fine tuning in cents"),
    ParamInfo::float("start", "Start", "Start", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Where the sample starts (drag S)"),
    ParamInfo::float("end", "End", "End", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Where the sample ends (drag E)"),
    ParamInfo::toggle("loop", "Loop", "Loop", false).help("Loop between the loop points"),
    ParamInfo::float(
        "loop_start",
        "Loop Start",
        "Loop In",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Loop start point (drag L)"),
    ParamInfo::float(
        "loop_end",
        "Loop End",
        "LoopOut",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("Loop end point (drag L)"),
    ParamInfo::float(
        "xfade",
        "Loop Crossfade",
        "X-Fade",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Crossfade at the loop seam"),
    ParamInfo::toggle("reverse", "Reverse", "Reverse", false).help("Play backwards"),
    ParamInfo::toggle("normalize", "Normalize", "Normal", true)
        .help("Bring the sample to full level"),
    ParamInfo::float(
        "position",
        "Grain Position",
        "Pos",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Where grains read (drag P)"),
    ParamInfo::float("spray", "Spray", "Spray", 0.0, 2000.0, 40.0, Unit::Ms)
        .skewed(0.4)
        .help("Random scatter of the read position"),
    ParamInfo::float(
        "grain_size",
        "Grain Size",
        "Size",
        5.0,
        1000.0,
        120.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Length of each grain"),
    ParamInfo::float("density", "Density", "Density", 1.0, 200.0, 30.0, Unit::Hz)
        .skewed(0.45)
        .help("Grains started per second"),
    ParamInfo::float(
        "scatter",
        "Pitch Scatter",
        "Scatter",
        0.0,
        12.0,
        0.0,
        Unit::None,
    )
    .skewed(0.6)
    .help("Random grain pitch, in semitones"),
    ParamInfo::float("stretch", "Stretch", "Stretch", 0.25, 64.0, 1.0, Unit::None)
        .skewed(0.35)
        .help("Time stretch: 8 plays 8 times slower"),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false).help("Hold the grains at the position"),
    ParamInfo::choice("slice_mode", "Slice By", "SliceBy", &SLICE_BY, 0)
        .help("Equal slices or cut at transients"),
    ParamInfo::choice("slices", "Slices", "Slices", &SLICE_COUNTS, 4)
        .help("Slices (most slices in Transient)"),
    ParamInfo::float(
        "sensitivity",
        "Transient Sensitivity",
        "Sense",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("How soft a hit still starts a slice"),
    ParamInfo::choice("voices", "Voices", "Voices", &VOICE_COUNTS, 0)
        .help("How many notes sound at once"),
    ParamInfo::choice("voice_mode", "Voice Mode", "V Mode", &VOICE_MODES, 0)
        .help("Poly, mono or legato"),
    ParamInfo::float("glide", "Glide", "Glide", 0.0, 2000.0, 0.0, Unit::Ms)
        .skewed(0.4)
        .off_at_min()
        .help("Pitch glide time in mono and legato"),
    ParamInfo::choice("bend", "Bend Range", "Bend", &BENDS, 1)
        .help("Pitch bend range in semitones"),
    ParamInfo::float(
        "velocity",
        "Velocity",
        "Velo",
        0.0,
        100.0,
        60.0,
        Unit::Percent,
    )
    .help("How much velocity sets the level"),
    ParamInfo::float("attack", "Attack", "Attack", 0.0, 20000.0, 2.0, Unit::Ms)
        .skewed(0.3)
        .help("Amp envelope attack"),
    ParamInfo::float("decay", "Decay", "Decay", 1.0, 20000.0, 600.0, Unit::Ms)
        .skewed(0.3)
        .help("Amp envelope decay"),
    ParamInfo::float(
        "sustain",
        "Sustain",
        "Sustain",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("Amp envelope sustain level"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        1.0,
        30000.0,
        300.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Amp envelope release"),
    ParamInfo::choice("filter", "Filter Type", "Filter", &FILTER_TYPES, 0)
        .help("Ladder low-pass or state-variable"),
    ParamInfo::float(
        "cutoff",
        "Cutoff",
        "Cutoff",
        20.0,
        20000.0,
        20000.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Filter cutoff frequency"),
    ParamInfo::float("reso", "Resonance", "Reso", 0.0, 100.0, 10.0, Unit::Percent)
        .help("Filter resonance"),
    ParamInfo::float(
        "fenv",
        "Filter Env Amount",
        "Env",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Filter envelope depth (100 = 5 oct)"),
    ParamInfo::float(
        "fenv_attack",
        "Filter Env Attack",
        "F Atk",
        0.0,
        20000.0,
        5.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Filter envelope attack"),
    ParamInfo::float(
        "fenv_decay",
        "Filter Env Decay",
        "F Dec",
        1.0,
        20000.0,
        800.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Filter envelope decay"),
    ParamInfo::float(
        "keytrack",
        "Key Tracking",
        "Key",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Cutoff follows the key"),
    ParamInfo::choice("lfo_shape", "LFO Shape", "LFO", &LFO_SHAPES, 0).help("LFO wave"),
    ParamInfo::float("lfo_rate", "LFO Rate", "Rate", 0.01, 20.0, 0.5, Unit::Hz)
        .skewed(0.35)
        .help("LFO speed"),
    ParamInfo::float(
        "lfo_pitch",
        "LFO to Pitch",
        "Pitch",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Vibrato depth (100 % = 1 octave)"),
    ParamInfo::float(
        "lfo_filter",
        "LFO to Filter",
        "LFO Cut",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Cutoff sweep (100 % = 3 octaves)"),
    ParamInfo::float(
        "lfo_position",
        "LFO to Position",
        "LFO Pos",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Moves the grain position"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Warm tape saturation"),
    ParamInfo::float("age", "Age", "Age", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Worn tape: dull, hiss, wow, dropouts"),
    ParamInfo::float(
        "reverb",
        "Reverb Send",
        "Reverb",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Send to the dark reverb"),
    ParamInfo::float(
        "reverb_size",
        "Reverb Size",
        "Rv Size",
        0.0,
        100.0,
        70.0,
        Unit::Percent,
    )
    .help("Size of the reverb space"),
    ParamInfo::float(
        "reverb_decay",
        "Reverb Decay",
        "Rv Dec",
        300.0,
        30000.0,
        6000.0,
        Unit::Ms,
    )
    .skewed(0.35)
    .help("Reverb decay time"),
    ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
        .help("Stereo width, grains spread wider"),
    ParamInfo::float("output", "Output", "Output", -36.0, 12.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::choice("trigger", "Trigger", "Trigger", &TRIGGERS, 0)
        .help("Hold, play to the end, or drum"),
    ParamInfo::choice("articulation", "Articulation", "Artic", &ARTS, 0)
        .help("MULTI: the pack's articulation"),
    ParamInfo::toggle("wheel_xfade", "Wheel X-Fade", "Wheel", false)
        .help("MULTI: wheel fades across articulations"),
    ParamInfo::choice("sustain_mode", "Sustain Mode", "Sustain", &SUSTAINS, 0)
        .help("MULTI: held notes loop or freeze"),
    ParamInfo::float(
        "layer_xfade",
        "Layer X-Fade",
        "Lyr XF",
        0.0,
        24.0,
        0.0,
        Unit::None,
    )
    .help("DRUMS: layer crossfade (velocity steps)"),
    ParamInfo::float(
        "vel_curve",
        "Velocity Curve",
        "V Curve",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("DRUMS: + reaches loud layers sooner"),
    ParamInfo::choice("rr_mode", "Round Robin", "RR", &RR_MODES, 0)
        .help("DRUMS: takes at random or in turn"),
    ParamInfo::toggle("hat_cc4", "Hi-Hat CC4", "CC4", false)
        .help("DRUMS: CC4 pedal sets hat openness"),
];
