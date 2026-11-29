//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row.
use crate::sweep;
use niruaudio::param::{ParamInfo, Unit};

/// Append only: a wave's index is its stored value (presets and projects
/// save the name, hosts may automate the index).
pub const WAVES: [&str; 18] = [
    "Saw", "Square", "Triangle", "Sine", "Organ", "Choir", "Metal", "Drone", "Throat", "Rosin",
    "Hurdy", "Horn", "Tape Vox", "Glass", "Radio", "Plenum", "Cello", "PCM",
];
pub const OCTAVES: [&str; 7] = ["-3", "-2", "-1", "0", "+1", "+2", "+3"];
pub const UNISON: [&str; 6] = ["1", "2", "3", "4", "5", "7"];
pub const FM_SOURCES: [&str; 2] = ["Osc 2", "Osc 3"];
pub const SUB_MODES: [&str; 4] = ["-1 Sine", "-2 Sine", "-1 Square", "-2 Square"];
pub const FILTER_TYPES: [&str; 8] = [
    "Off", "Ladder", "Low", "Band", "High", "Notch", "Formant", "Comb",
];
pub const ROUTES: [&str; 2] = ["Serial", "Parallel"];
pub const LFO_SHAPES: [&str; 6] = ["Sine", "Triangle", "Saw", "Square", "S&H", "Smooth"];
pub const SYNCS: [&str; 11] = [
    "Off", "4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/4 T", "1/8 T", "1/8 D",
];
/// Quarter notes per LFO cycle for each `SYNCS` entry (0 = free).
pub const SYNC_BEATS: [f64; 11] = [
    0.0,
    16.0,
    8.0,
    4.0,
    2.0,
    1.0,
    0.5,
    0.25,
    2.0 / 3.0,
    1.0 / 3.0,
    0.75,
];
pub const LFO_MODES: [&str; 2] = ["Voice", "Global"];
pub const SOURCES: [&str; 11] = [
    "Off", "LFO 1", "LFO 2", "LFO 3", "Amp Env", "Filt Env", "Env 3", "Velocity", "Wheel", "Key",
    "Random",
];
pub const DESTS: [&str; 24] = [
    "Off", "Pitch", "Pitch 1", "Pitch 2", "Pitch 3", "Shape 1", "Shape 2", "Shape 3", "FM",
    "Level 1", "Level 2", "Level 3", "Noise", "Cutoff", "Cutoff 1", "Cutoff 2", "Reso", "Vowel",
    "Drive", "Pan", "Amp", "Rate 1", "Rate 2", "Detune",
];
pub const VOICE_COUNTS: [&str; 6] = ["2", "4", "6", "8", "12", "16"];
pub const VOICE_NUMBERS: [usize; 6] = [2, 4, 6, 8, 12, 16];
pub const VOICE_MODES: [&str; 3] = ["Poly", "Mono", "Legato"];
pub const BENDS: [&str; 7] = ["1", "2", "3", "5", "7", "12", "24"];
pub const BEND_SEMIS: [f32; 7] = [1.0, 2.0, 3.0, 5.0, 7.0, 12.0, 24.0];
pub const CHORUS_MODES: [&str; 2] = ["Chorus", "Ensemble"];
pub const DELAY_TIMES: [&str; 10] = [
    "1/16", "1/8 T", "1/8", "1/8 D", "1/4 T", "1/4", "1/4 D", "1/2", "1/2 D", "1 bar",
];
/// Quarter notes for each `DELAY_TIMES` entry.
pub const DELAY_BEATS: [f64; 10] = [
    0.25,
    1.0 / 3.0,
    0.5,
    0.75,
    2.0 / 3.0,
    1.0,
    1.5,
    2.0,
    3.0,
    4.0,
];
pub const DELAY_MODES: [&str; 2] = ["Stereo", "Ping-Pong"];
/// Arpeggiator modes (appended after 0.3.0; Off is the default).
pub const ARP_MODES: [&str; 7] = [
    "Off",
    "Up",
    "Down",
    "Up-Down",
    "Random",
    "As played",
    "Chord",
];
/// Arpeggiator rates, slowest first.
pub const ARP_RATES: [&str; 12] = [
    "1/4 D", "1/4", "1/8 D", "1/4 T", "1/8", "1/16 D", "1/8 T", "1/16", "1/32 D", "1/16 T", "1/32",
    "1/32 T",
];
/// Quarter notes per step for each `ARP_RATES` entry.
pub const ARP_BEATS: [f64; 12] = [
    1.5,
    1.0,
    0.75,
    2.0 / 3.0,
    0.5,
    0.375,
    1.0 / 3.0,
    0.25,
    0.1875,
    1.0 / 6.0,
    0.125,
    1.0 / 12.0,
];
pub const ARP_OCTAVES: [&str; 4] = ["1", "2", "3", "4"];
pub const ARP_STEP_COUNTS: [&str; 16] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

/// Distance between the parameters of two oscillators, filters, envelopes, LFOs and matrix slots.
pub const OSC_STRIDE: usize = 8;
pub const FILTER_STRIDE: usize = 6;
pub const ENV_STRIDE: usize = 5;
pub const LFO_STRIDE: usize = 6;
pub const MOD_STRIDE: usize = 3;

pub const O1_WAVE: usize = 0;
pub const O1_SHAPE: usize = 1;
pub const O1_OCT: usize = 2;
pub const O1_SEMI: usize = 3;
pub const O1_FINE: usize = 4;
pub const O1_LEVEL: usize = 5;
pub const O1_UNISON: usize = 6;
pub const O1_DETUNE: usize = 7;
pub const O2_WAVE: usize = 8;
pub const O2_SHAPE: usize = 9;
pub const O2_OCT: usize = 10;
pub const O2_SEMI: usize = 11;
pub const O2_FINE: usize = 12;
pub const O2_LEVEL: usize = 13;
pub const O2_UNISON: usize = 14;
pub const O2_DETUNE: usize = 15;
pub const O3_WAVE: usize = 16;
pub const O3_SHAPE: usize = 17;
pub const O3_OCT: usize = 18;
pub const O3_SEMI: usize = 19;
pub const O3_FINE: usize = 20;
pub const O3_LEVEL: usize = 21;
pub const O3_UNISON: usize = 22;
pub const O3_DETUNE: usize = 23;
pub const FM_AMOUNT: usize = 24;
pub const FM_SOURCE: usize = 25;
pub const SUB_LEVEL: usize = 26;
pub const SUB_MODE: usize = 27;
pub const NOISE_LEVEL: usize = 28;
pub const NOISE_COLOR: usize = 29;
pub const F1_TYPE: usize = 30;
pub const F1_CUTOFF: usize = 31;
pub const F1_RESO: usize = 32;
pub const F1_DRIVE: usize = 33;
pub const F1_KEY: usize = 34;
pub const F1_ENV: usize = 35;
pub const F2_TYPE: usize = 36;
pub const F2_CUTOFF: usize = 37;
pub const F2_RESO: usize = 38;
pub const F2_DRIVE: usize = 39;
pub const F2_KEY: usize = 40;
pub const F2_ENV: usize = 41;
pub const FILTER_ROUTE: usize = 42;
pub const VOWEL: usize = 43;
pub const AMP_ATTACK: usize = 44;
pub const AMP_DECAY: usize = 45;
pub const AMP_SUSTAIN: usize = 46;
pub const AMP_RELEASE: usize = 47;
pub const AMP_CURVE: usize = 48;
pub const FENV_ATTACK: usize = 49;
pub const FENV_DECAY: usize = 50;
pub const FENV_SUSTAIN: usize = 51;
pub const FENV_RELEASE: usize = 52;
pub const FENV_CURVE: usize = 53;
pub const ENV3_ATTACK: usize = 54;
pub const ENV3_DECAY: usize = 55;
pub const ENV3_SUSTAIN: usize = 56;
pub const ENV3_RELEASE: usize = 57;
pub const ENV3_CURVE: usize = 58;
pub const LFO1_SHAPE: usize = 59;
pub const LFO1_RATE: usize = 60;
pub const LFO1_SYNC: usize = 61;
pub const LFO1_PHASE: usize = 62;
pub const LFO1_FADE: usize = 63;
pub const LFO1_MODE: usize = 64;
pub const LFO2_SHAPE: usize = 65;
pub const LFO2_RATE: usize = 66;
pub const LFO2_SYNC: usize = 67;
pub const LFO2_PHASE: usize = 68;
pub const LFO2_FADE: usize = 69;
pub const LFO2_MODE: usize = 70;
pub const LFO3_SHAPE: usize = 71;
pub const LFO3_RATE: usize = 72;
pub const LFO3_SYNC: usize = 73;
pub const LFO3_PHASE: usize = 74;
pub const LFO3_FADE: usize = 75;
pub const LFO3_MODE: usize = 76;
pub const M1_SRC: usize = 77;
pub const M1_DST: usize = 78;
pub const M1_AMOUNT: usize = 79;
pub const M2_SRC: usize = 80;
pub const M2_DST: usize = 81;
pub const M2_AMOUNT: usize = 82;
pub const M3_SRC: usize = 83;
pub const M3_DST: usize = 84;
pub const M3_AMOUNT: usize = 85;
pub const M4_SRC: usize = 86;
pub const M4_DST: usize = 87;
pub const M4_AMOUNT: usize = 88;
pub const M5_SRC: usize = 89;
pub const M5_DST: usize = 90;
pub const M5_AMOUNT: usize = 91;
pub const M6_SRC: usize = 92;
pub const M6_DST: usize = 93;
pub const M6_AMOUNT: usize = 94;
pub const M7_SRC: usize = 95;
pub const M7_DST: usize = 96;
pub const M7_AMOUNT: usize = 97;
pub const M8_SRC: usize = 98;
pub const M8_DST: usize = 99;
pub const M8_AMOUNT: usize = 100;
pub const VOICES: usize = 101;
pub const VOICE_MODE: usize = 102;
pub const GLIDE: usize = 103;
pub const HOLD: usize = 104;
pub const BEND_RANGE: usize = 105;
pub const VELOCITY: usize = 106;
pub const DRIFT: usize = 107;
pub const SPREAD: usize = 108;
pub const TAPE_DRIVE: usize = 109;
pub const TAPE_MIX: usize = 110;
pub const CHORUS_MODE: usize = 111;
pub const CHORUS_RATE: usize = 112;
pub const CHORUS_DEPTH: usize = 113;
pub const CHORUS_MIX: usize = 114;
pub const DELAY_TIME: usize = 115;
pub const DELAY_FEEDBACK: usize = 116;
pub const DELAY_MIX: usize = 117;
pub const DELAY_MODE: usize = 118;
pub const REVERB_SIZE: usize = 119;
pub const REVERB_DECAY: usize = 120;
pub const REVERB_TONE: usize = 121;
pub const REVERB_MIX: usize = 122;
pub const OUTPUT: usize = 123;
pub const LIMITER: usize = 124;
// Appended after 0.3.0.
pub const TAPE_AGE: usize = 125;
pub const TAPE_WOW: usize = 126;
pub const ARP_MODE: usize = 127;
pub const ARP_RATE: usize = 128;
pub const ARP_OCT: usize = 129;
pub const ARP_GATE: usize = 130;
pub const ARP_SWING: usize = 131;
pub const ARP_LATCH: usize = 132;
pub const ARP_SEQ: usize = 133;
pub const ARP_STEPS: usize = 134;
// The sweep filter (appended after 0.7.0; off by default).
pub const SW_ON: usize = 135;
pub const SW_TYPE: usize = 136;
pub const SW_SHAPE: usize = 137;
pub const SW_RATE: usize = 138;
pub const SW_HZ: usize = 139;
pub const SW_LOW: usize = 140;
pub const SW_HIGH: usize = 141;
pub const SW_RESO: usize = 142;
pub const SW_DRIVE: usize = 143;
pub const SW_MIX: usize = 144;
pub const SW_TRIGGER: usize = 145;
pub const SW_PHASE: usize = 146;
pub const SW_STEREO: usize = 147;
pub const SW_SMOOTH: usize = 148;

pub const COUNT: usize = 149;

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("o1_wave", "Osc 1 Wave", "O1 Wave", &WAVES, 0)
        .help("Waveform or wavetable of oscillator 1"),
    ParamInfo::float(
        "o1_shape",
        "Osc 1 Shape",
        "O1 Shap",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Pulse width, morph or table position"),
    ParamInfo::choice("o1_oct", "Osc 1 Octave", "O1 Oct", &OCTAVES, 3)
        .help("Octave shift of the oscillator"),
    ParamInfo::float(
        "o1_semi",
        "Osc 1 Semitone",
        "O1 Semi",
        -12.0,
        12.0,
        0.0,
        Unit::Signed,
    )
    .help("Tuning in semitones"),
    ParamInfo::float(
        "o1_fine",
        "Osc 1 Fine",
        "O1 Fine",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Fine tuning in cents"),
    ParamInfo::float(
        "o1_level",
        "Osc 1 Level",
        "O1 Lvl",
        0.0,
        100.0,
        80.0,
        Unit::Percent,
    )
    .help("Volume of oscillator 1"),
    ParamInfo::choice("o1_unison", "Osc 1 Unison", "O1 Uni", &UNISON, 0)
        .help("Stacked detuned copies per note"),
    ParamInfo::float(
        "o1_detune",
        "Osc 1 Detune",
        "O1 Det",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Spread of the unison copies"),
    ParamInfo::choice("o2_wave", "Osc 2 Wave", "O2 Wave", &WAVES, 0)
        .help("Waveform or wavetable of oscillator 2"),
    ParamInfo::float(
        "o2_shape",
        "Osc 2 Shape",
        "O2 Shap",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Pulse width, morph or table position"),
    ParamInfo::choice("o2_oct", "Osc 2 Octave", "O2 Oct", &OCTAVES, 3)
        .help("Octave shift of the oscillator"),
    ParamInfo::float(
        "o2_semi",
        "Osc 2 Semitone",
        "O2 Semi",
        -12.0,
        12.0,
        0.0,
        Unit::Signed,
    )
    .help("Tuning in semitones"),
    ParamInfo::float(
        "o2_fine",
        "Osc 2 Fine",
        "O2 Fine",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Fine tuning in cents"),
    ParamInfo::float(
        "o2_level",
        "Osc 2 Level",
        "O2 Lvl",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Volume of oscillator 2"),
    ParamInfo::choice("o2_unison", "Osc 2 Unison", "O2 Uni", &UNISON, 0)
        .help("Stacked detuned copies per note"),
    ParamInfo::float(
        "o2_detune",
        "Osc 2 Detune",
        "O2 Det",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Spread of the unison copies"),
    ParamInfo::choice("o3_wave", "Osc 3 Wave", "O3 Wave", &WAVES, 0)
        .help("Waveform or wavetable of oscillator 3"),
    ParamInfo::float(
        "o3_shape",
        "Osc 3 Shape",
        "O3 Shap",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Pulse width, morph or table position"),
    ParamInfo::choice("o3_oct", "Osc 3 Octave", "O3 Oct", &OCTAVES, 3)
        .help("Octave shift of the oscillator"),
    ParamInfo::float(
        "o3_semi",
        "Osc 3 Semitone",
        "O3 Semi",
        -12.0,
        12.0,
        0.0,
        Unit::Signed,
    )
    .help("Tuning in semitones"),
    ParamInfo::float(
        "o3_fine",
        "Osc 3 Fine",
        "O3 Fine",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Fine tuning in cents"),
    ParamInfo::float(
        "o3_level",
        "Osc 3 Level",
        "O3 Lvl",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Volume of oscillator 3"),
    ParamInfo::choice("o3_unison", "Osc 3 Unison", "O3 Uni", &UNISON, 0)
        .help("Stacked detuned copies per note"),
    ParamInfo::float(
        "o3_detune",
        "Osc 3 Detune",
        "O3 Det",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Spread of the unison copies"),
    ParamInfo::float(
        "fm_amount",
        "FM Amount",
        "FM",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Phase modulation of osc 1"),
    ParamInfo::choice("fm_source", "FM Source", "FM Src", &FM_SOURCES, 0)
        .help("Oscillator that modulates osc 1"),
    ParamInfo::float(
        "sub_level",
        "Sub Level",
        "Sub",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Sub oscillator volume"),
    ParamInfo::choice("sub_mode", "Sub Mode", "Sub Mode", &SUB_MODES, 0)
        .help("Sub octave and wave"),
    ParamInfo::float(
        "noise_level",
        "Noise Level",
        "Noise",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Noise volume"),
    ParamInfo::float(
        "noise_color",
        "Noise Color",
        "N Color",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Noise from dark to bright"),
    ParamInfo::choice("f1_type", "Filter 1 Type", "F1 Type", &FILTER_TYPES, 1)
        .help("Filter 1 type, Off to bypass"),
    ParamInfo::float(
        "f1_cutoff",
        "Filter 1 Cutoff",
        "F1 Cut",
        20.0,
        20000.0,
        2000.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Cutoff frequency"),
    ParamInfo::float(
        "f1_reso",
        "Filter 1 Resonance",
        "F1 Res",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Resonance, peak at the cutoff"),
    ParamInfo::float(
        "f1_drive",
        "Filter 1 Drive",
        "F1 Drv",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Saturation into the filter"),
    ParamInfo::float(
        "f1_key",
        "Filter 1 Key Track",
        "F1 Key",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Cutoff follows the played note"),
    ParamInfo::float(
        "f1_env",
        "Filter 1 Env Amount",
        "F1 Env",
        -100.0,
        100.0,
        30.0,
        Unit::Signed,
    )
    .help("Filter envelope amount"),
    ParamInfo::choice("f2_type", "Filter 2 Type", "F2 Type", &FILTER_TYPES, 0)
        .help("Filter 2 type, Off to bypass"),
    ParamInfo::float(
        "f2_cutoff",
        "Filter 2 Cutoff",
        "F2 Cut",
        20.0,
        20000.0,
        2000.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Cutoff frequency"),
    ParamInfo::float(
        "f2_reso",
        "Filter 2 Resonance",
        "F2 Res",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Resonance, peak at the cutoff"),
    ParamInfo::float(
        "f2_drive",
        "Filter 2 Drive",
        "F2 Drv",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Saturation into the filter"),
    ParamInfo::float(
        "f2_key",
        "Filter 2 Key Track",
        "F2 Key",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Cutoff follows the played note"),
    ParamInfo::float(
        "f2_env",
        "Filter 2 Env Amount",
        "F2 Env",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Filter envelope amount"),
    ParamInfo::choice("filter_route", "Filter Routing", "Routing", &ROUTES, 0)
        .help("Filters in series or in parallel"),
    ParamInfo::float(
        "vowel",
        "Formant Vowel",
        "Vowel",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Formant vowel, A E I O U"),
    ParamInfo::float(
        "amp_attack",
        "Amp Attack",
        "Amp A",
        0.5,
        120000.0,
        5.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Rise time of the amplitude envelope"),
    ParamInfo::float(
        "amp_decay",
        "Amp Decay",
        "Amp D",
        1.0,
        120000.0,
        400.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Fall time to the sustain level"),
    ParamInfo::float(
        "amp_sustain",
        "Amp Sustain",
        "Amp S",
        0.0,
        100.0,
        80.0,
        Unit::Percent,
    )
    .help("Level while the key is held"),
    ParamInfo::float(
        "amp_release",
        "Amp Release",
        "Amp R",
        1.0,
        120000.0,
        300.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Fade time after the key is up"),
    ParamInfo::float(
        "amp_curve",
        "Amp Curve",
        "Amp Crv",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Straight to strongly exponential"),
    ParamInfo::float(
        "fenv_attack",
        "Filter Env Attack",
        "FEnv A",
        0.5,
        120000.0,
        5.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Rise time of the filter envelope"),
    ParamInfo::float(
        "fenv_decay",
        "Filter Env Decay",
        "FEnv D",
        1.0,
        120000.0,
        600.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Fall time to the sustain level"),
    ParamInfo::float(
        "fenv_sustain",
        "Filter Env Sustain",
        "FEnv S",
        0.0,
        100.0,
        30.0,
        Unit::Percent,
    )
    .help("Level while the key is held"),
    ParamInfo::float(
        "fenv_release",
        "Filter Env Release",
        "FEnv R",
        1.0,
        120000.0,
        400.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Fade time after the key is up"),
    ParamInfo::float(
        "fenv_curve",
        "Filter Env Curve",
        "FEnv Crv",
        0.0,
        100.0,
        60.0,
        Unit::Percent,
    )
    .help("Straight to strongly exponential"),
    ParamInfo::float(
        "env3_attack",
        "Env 3 Attack",
        "Env3 A",
        0.5,
        120000.0,
        1000.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Rise time of the env 3 envelope"),
    ParamInfo::float(
        "env3_decay",
        "Env 3 Decay",
        "Env3 D",
        1.0,
        120000.0,
        2000.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Fall time to the sustain level"),
    ParamInfo::float(
        "env3_sustain",
        "Env 3 Sustain",
        "Env3 S",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Level while the key is held"),
    ParamInfo::float(
        "env3_release",
        "Env 3 Release",
        "Env3 R",
        1.0,
        120000.0,
        2000.0,
        Unit::Ms,
    )
    .skewed(0.2)
    .help("Fade time after the key is up"),
    ParamInfo::float(
        "env3_curve",
        "Env 3 Curve",
        "Env3 Crv",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Straight to strongly exponential"),
    ParamInfo::choice("lfo1_shape", "LFO 1 Shape", "L1 Shape", &LFO_SHAPES, 0)
        .help("Waveform of LFO 1"),
    ParamInfo::float(
        "lfo1_rate",
        "LFO 1 Rate",
        "L1 Rate",
        0.0,
        40.0,
        0.3,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("LFO speed when not synced"),
    ParamInfo::choice("lfo1_sync", "LFO 1 Sync", "L1 Sync", &SYNCS, 0)
        .help("LFO cycle locked to the tempo"),
    ParamInfo::float(
        "lfo1_phase",
        "LFO 1 Phase",
        "L1 Phs",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Start point of the LFO cycle"),
    ParamInfo::float(
        "lfo1_fade",
        "LFO 1 Fade In",
        "L1 Fade",
        0.0,
        20000.0,
        0.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .off_at_min()
    .help("LFO fades in after the note"),
    ParamInfo::choice("lfo1_mode", "LFO 1 Mode", "L1 Mode", &LFO_MODES, 0)
        .help("Per voice or one for all voices"),
    ParamInfo::choice("lfo2_shape", "LFO 2 Shape", "L2 Shape", &LFO_SHAPES, 1)
        .help("Waveform of LFO 2"),
    ParamInfo::float(
        "lfo2_rate",
        "LFO 2 Rate",
        "L2 Rate",
        0.0,
        40.0,
        2.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("LFO speed when not synced"),
    ParamInfo::choice("lfo2_sync", "LFO 2 Sync", "L2 Sync", &SYNCS, 0)
        .help("LFO cycle locked to the tempo"),
    ParamInfo::float(
        "lfo2_phase",
        "LFO 2 Phase",
        "L2 Phs",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Start point of the LFO cycle"),
    ParamInfo::float(
        "lfo2_fade",
        "LFO 2 Fade In",
        "L2 Fade",
        0.0,
        20000.0,
        0.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .off_at_min()
    .help("LFO fades in after the note"),
    ParamInfo::choice("lfo2_mode", "LFO 2 Mode", "L2 Mode", &LFO_MODES, 0)
        .help("Per voice or one for all voices"),
    ParamInfo::choice("lfo3_shape", "LFO 3 Shape", "L3 Shape", &LFO_SHAPES, 5)
        .help("Waveform of LFO 3"),
    ParamInfo::float(
        "lfo3_rate",
        "LFO 3 Rate",
        "L3 Rate",
        0.0,
        40.0,
        0.1,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("LFO speed when not synced"),
    ParamInfo::choice("lfo3_sync", "LFO 3 Sync", "L3 Sync", &SYNCS, 0)
        .help("LFO cycle locked to the tempo"),
    ParamInfo::float(
        "lfo3_phase",
        "LFO 3 Phase",
        "L3 Phs",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Start point of the LFO cycle"),
    ParamInfo::float(
        "lfo3_fade",
        "LFO 3 Fade In",
        "L3 Fade",
        0.0,
        20000.0,
        0.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .off_at_min()
    .help("LFO fades in after the note"),
    ParamInfo::choice("lfo3_mode", "LFO 3 Mode", "L3 Mode", &LFO_MODES, 1)
        .help("Per voice or one for all voices"),
    ParamInfo::choice("m1_src", "Mod 1 Source", "M1 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m1_dst", "Mod 1 Destination", "M1 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m1_amount",
        "Mod 1 Amount",
        "M1 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m2_src", "Mod 2 Source", "M2 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m2_dst", "Mod 2 Destination", "M2 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m2_amount",
        "Mod 2 Amount",
        "M2 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m3_src", "Mod 3 Source", "M3 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m3_dst", "Mod 3 Destination", "M3 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m3_amount",
        "Mod 3 Amount",
        "M3 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m4_src", "Mod 4 Source", "M4 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m4_dst", "Mod 4 Destination", "M4 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m4_amount",
        "Mod 4 Amount",
        "M4 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m5_src", "Mod 5 Source", "M5 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m5_dst", "Mod 5 Destination", "M5 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m5_amount",
        "Mod 5 Amount",
        "M5 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m6_src", "Mod 6 Source", "M6 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m6_dst", "Mod 6 Destination", "M6 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m6_amount",
        "Mod 6 Amount",
        "M6 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m7_src", "Mod 7 Source", "M7 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m7_dst", "Mod 7 Destination", "M7 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m7_amount",
        "Mod 7 Amount",
        "M7 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("m8_src", "Mod 8 Source", "M8 Src", &SOURCES, 0).help("Modulation source"),
    ParamInfo::choice("m8_dst", "Mod 8 Destination", "M8 Dst", &DESTS, 0)
        .help("What the source moves"),
    ParamInfo::float(
        "m8_amount",
        "Mod 8 Amount",
        "M8 Amt",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Modulation amount and direction"),
    ParamInfo::choice("voices", "Voices", "Voices", &VOICE_COUNTS, 3)
        .help("Most notes that sound at once"),
    ParamInfo::choice("voice_mode", "Voice Mode", "Mode", &VOICE_MODES, 0)
        .help("Poly, mono or legato playing"),
    ParamInfo::float("glide", "Glide", "Glide", 0.0, 5000.0, 0.0, Unit::Ms)
        .skewed(0.3)
        .off_at_min()
        .help("Time to slide between notes"),
    ParamInfo::toggle("hold", "Drone Hold", "Hold", false)
        .help("Notes keep sounding after release"),
    ParamInfo::choice("bend_range", "Pitch Bend Range", "Bend", &BENDS, 1)
        .help("Pitch bend range in semitones"),
    ParamInfo::float(
        "velocity",
        "Velocity Sensitivity",
        "Velocity",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("How much velocity sets the level"),
    ParamInfo::float(
        "drift",
        "Analogue Drift",
        "Drift",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Slow analogue pitch wander"),
    ParamInfo::float(
        "spread",
        "Stereo Spread",
        "Spread",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Stereo width of unison and voices"),
    ParamInfo::float(
        "tape_drive",
        "Tape Drive",
        "Tape",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Tape saturation, off at zero"),
    ParamInfo::float(
        "tape_mix",
        "Tape Mix",
        "Tape Mix",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("Blend of the saturated tape"),
    ParamInfo::choice("chorus_mode", "Chorus Mode", "Ch Mode", &CHORUS_MODES, 0)
        .help("Chorus or string ensemble"),
    ParamInfo::float(
        "chorus_rate",
        "Chorus Rate",
        "Ch Rate",
        0.1,
        5.0,
        0.4,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("Speed of the chorus sweep"),
    ParamInfo::float(
        "chorus_depth",
        "Chorus Depth",
        "Ch Depth",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Depth of the chorus sweep"),
    ParamInfo::float(
        "chorus_mix",
        "Chorus Mix",
        "Ch Mix",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Chorus amount, off at zero"),
    ParamInfo::choice("delay_time", "Delay Time", "Dly Time", &DELAY_TIMES, 5)
        .help("Echo time synced to the tempo"),
    ParamInfo::float(
        "delay_feedback",
        "Delay Feedback",
        "Dly Fb",
        0.0,
        95.0,
        35.0,
        Unit::Percent,
    )
    .help("How long the echoes repeat"),
    ParamInfo::float(
        "delay_mix",
        "Delay Mix",
        "Dly Mix",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Echo amount, off at zero"),
    ParamInfo::choice("delay_mode", "Delay Mode", "Dly Mode", &DELAY_MODES, 1)
        .help("Stereo or ping-pong echoes"),
    ParamInfo::float(
        "reverb_size",
        "Reverb Size",
        "Rv Size",
        0.0,
        100.0,
        60.0,
        Unit::Percent,
    )
    .help("Size of the reverb space"),
    ParamInfo::float(
        "reverb_decay",
        "Reverb Decay",
        "Rv Decay",
        300.0,
        60000.0,
        4000.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Reverb decay time (RT60)"),
    ParamInfo::float(
        "reverb_tone",
        "Reverb Tone",
        "Rv Tone",
        0.0,
        100.0,
        40.0,
        Unit::Percent,
    )
    .help("Reverb from dark to bright"),
    ParamInfo::float(
        "reverb_mix",
        "Reverb Mix",
        "Rv Mix",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Reverb amount, off at zero"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::toggle("limiter", "Soft Limiter", "Limiter", true)
        .help("Soft limiter against clipping"),
    ParamInfo::float(
        "tape_age",
        "Tape Age",
        "Tape Age",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Worn tape: dull top, hiss, crackle"),
    ParamInfo::float(
        "tape_wow",
        "Tape Wow and Flutter",
        "Tape Wow",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .off_at_min()
    .help("Tape pitch wobble"),
    ParamInfo::choice("arp_mode", "Arpeggiator Mode", "Arp Mode", &ARP_MODES, 0)
        .help("Arpeggio order; Off plays normally"),
    ParamInfo::choice("arp_rate", "Arpeggiator Rate", "Arp Rate", &ARP_RATES, 7)
        .help("Step length synced to the tempo"),
    ParamInfo::choice(
        "arp_octaves",
        "Arpeggiator Octaves",
        "Arp Oct",
        &ARP_OCTAVES,
        0,
    )
    .help("Octaves the arpeggio climbs"),
    ParamInfo::float(
        "arp_gate",
        "Arpeggiator Gate",
        "Arp Gate",
        5.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Note length within each step"),
    ParamInfo::float(
        "arp_swing",
        "Arpeggiator Swing",
        "Swing",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Delays every second step"),
    ParamInfo::toggle("arp_latch", "Arpeggiator Latch", "Latch", false)
        .help("Arpeggio keeps going after release"),
    ParamInfo::toggle("arp_seq", "Step Sequencer", "Seq", false).help("Play the 16-step pattern"),
    ParamInfo::choice(
        "arp_steps",
        "Sequencer Steps",
        "Steps",
        &ARP_STEP_COUNTS,
        15,
    )
    .help("Length of the step pattern"),
    ParamInfo::toggle("sw_on", "Sweep On", "Sw On", false)
        .help("Tempo-synced sweep filter on the mix"),
    ParamInfo::choice("sw_type", "Sweep Type", "Sw Type", &sweep::TYPES, 0)
        .help("Filter the sweep moves"),
    ParamInfo::choice("sw_shape", "Sweep Shape", "Sw Shape", &sweep::SHAPES, 0)
        .help("Movement: wave, steps or random"),
    ParamInfo::choice("sw_rate", "Sweep Rate", "Sw Rate", &sweep::RATES, 4)
        .help("Cycle (steps: one step) in tempo"),
    ParamInfo::float(
        "sw_hz",
        "Sweep Free Rate",
        "Sw Hz",
        0.02,
        20.0,
        0.5,
        Unit::Hz,
    )
    .skewed(0.3)
    .help("Speed when the rate is Free"),
    ParamInfo::float(
        "sw_low",
        "Sweep Low",
        "Sw Low",
        20.0,
        20000.0,
        250.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Frequency at the bottom of the sweep"),
    ParamInfo::float(
        "sw_high",
        "Sweep High",
        "Sw High",
        20.0,
        20000.0,
        4000.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Frequency at the top of the sweep"),
    ParamInfo::float(
        "sw_reso",
        "Sweep Resonance",
        "Sw Reso",
        0.0,
        100.0,
        30.0,
        Unit::Percent,
    )
    .help("Resonance or phaser feedback"),
    ParamInfo::float(
        "sw_drive",
        "Sweep Drive",
        "Sw Drive",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Saturation into the sweep filter"),
    ParamInfo::float(
        "sw_mix",
        "Sweep Mix",
        "Sw Mix",
        0.0,
        100.0,
        100.0,
        Unit::Percent,
    )
    .help("Swept sound against the dry sound"),
    ParamInfo::choice(
        "sw_trigger",
        "Sweep Trigger",
        "Sw Trig",
        &sweep::TRIGGERS,
        0,
    )
    .help("Lock to the song or restart on notes"),
    ParamInfo::float(
        "sw_phase",
        "Sweep Phase",
        "Sw Phase",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Where in the cycle the sweep starts"),
    ParamInfo::choice("sw_stereo", "Sweep Stereo", "SwStereo", &sweep::STEREO, 0)
        .help("Right channel runs ahead of the left"),
    ParamInfo::float(
        "sw_smooth",
        "Sweep Smooth",
        "SwSmooth",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Glide between steps and edges"),
];
