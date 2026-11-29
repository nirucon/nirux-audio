//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release. Choice lists
//! are append only too (presets store choices by name).
use niruaudio::param::{ParamInfo, Unit};

pub const WAVES: [&str; 6] = ["Triangle", "Shark", "Saw", "Square", "Wide", "Narrow"];
/// Footages; 8' plays the key as written.
pub const RANGES: [&str; 5] = ["32'", "16'", "8'", "4'", "2'"];
pub const NOISE_COLORS: [&str; 2] = ["White", "Pink"];
pub const KEY_TRACKS: [&str; 4] = ["Off", "1/3", "2/3", "Full"];
pub const KEY_TRACK_AMOUNT: [f32; 4] = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
pub const FILTER_MODES: [&str; 2] = ["24 dB", "12 dB"];
pub const LFO_SHAPES: [&str; 6] = ["Triangle", "Square", "Saw Up", "Saw Down", "S&H", "Smooth"];
pub const MOD_SOURCES: [&str; 3] = ["LFO", "Osc 3", "Noise"];

/// Musical lengths, slowest first, and their length in quarter notes.
pub const NOTE_LENGTHS: [(&str, f64); 16] = [
    ("4 bars", 16.0),
    ("2 bars", 8.0),
    ("1 bar", 4.0),
    ("1/2", 2.0),
    ("1/2 D", 3.0),
    ("1/2 T", 4.0 / 3.0),
    ("1/4", 1.0),
    ("1/4 D", 1.5),
    ("1/4 T", 2.0 / 3.0),
    ("1/8", 0.5),
    ("1/8 D", 0.75),
    ("1/8 T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16 D", 0.375),
    ("1/16 T", 1.0 / 6.0),
    ("1/32", 0.125),
];

/// LFO sync: Off, then the note lengths.
pub const LFO_SYNCS: [&str; 17] = [
    "Off", "4 bars", "2 bars", "1 bar", "1/2", "1/2 D", "1/2 T", "1/4", "1/4 D", "1/4 T", "1/8",
    "1/8 D", "1/8 T", "1/16", "1/16 D", "1/16 T", "1/32",
];
/// Sweep rate: Free, then the note lengths.
pub const SWEEP_RATES: [&str; 17] = [
    "Free", "4 bars", "2 bars", "1 bar", "1/2", "1/2 D", "1/2 T", "1/4", "1/4 D", "1/4 T", "1/8",
    "1/8 D", "1/8 T", "1/16", "1/16 D", "1/16 T", "1/32",
];
pub const SWEEP_SHAPES: [&str; 8] = [
    "Sine", "Triangle", "Saw Up", "Saw Down", "Square", "Steps", "S&H", "Smooth",
];
pub const SWEEP_STEPS: usize = 5;
/// Built-in step patterns for the Steps shape.
pub const PATTERNS: [&str; 8] = [
    "Pulse 8",
    "Rise 16",
    "Gallop",
    "Berlin",
    "Ritual",
    "Stutter",
    "Cascade",
    "Heartbeat",
];
pub const VOICE_MODES: [&str; 4] = ["Mono", "Legato", "Para", "Poly"];
pub const MODE_MONO: usize = 0;
pub const MODE_LEGATO: usize = 1;
pub const MODE_PARA: usize = 2;
pub const MODE_POLY: usize = 3;
pub const VOICE_COUNTS: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];
pub const UNISONS: [&str; 4] = ["Off", "2", "3", "4"];
pub const GLIDE_MODES: [&str; 2] = ["Legato", "Always"];
pub const BEND_RANGES: [&str; 8] = ["1", "2", "3", "4", "5", "7", "12", "24"];
pub const BEND_SEMIS: [f32; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 12.0, 24.0];
pub const ARP_MODES: [&str; 6] = ["Off", "Up", "Down", "Up-Down", "Random", "Order"];
pub const ARP_RATES: [&str; 8] = [
    "1/4", "1/8 D", "1/8", "1/8 T", "1/16 D", "1/16", "1/16 T", "1/32",
];
pub const ARP_RATE_BEATS: [f64; 8] = [1.0, 0.75, 0.5, 1.0 / 3.0, 0.375, 0.25, 1.0 / 6.0, 0.125];
pub const ARP_OCTAVES: [&str; 3] = ["1", "2", "3"];
pub const CHORUS_MODES: [&str; 3] = ["Off", "Chorus", "Ensemble"];
pub const DELAY_TIMES: [&str; 10] = [
    "1/16", "1/16 D", "1/8 T", "1/8", "1/8 D", "1/4 T", "1/4", "1/4 D", "1/2", "1 bar",
];
pub const DELAY_BEATS: [f64; 10] = [
    0.25,
    0.375,
    1.0 / 3.0,
    0.5,
    0.75,
    2.0 / 3.0,
    1.0,
    1.5,
    2.0,
    4.0,
];
pub const SPACE_MODES: [&str; 2] = ["Plate", "Hall"];

pub const O1_WAVE: usize = 0;
pub const O1_RANGE: usize = 1;
pub const O1_TUNE: usize = 2;
pub const O2_WAVE: usize = 3;
pub const O2_RANGE: usize = 4;
pub const O2_TUNE: usize = 5;
pub const O3_WAVE: usize = 6;
pub const O3_RANGE: usize = 7;
pub const O3_TUNE: usize = 8;
/// Rows between one oscillator's wave, range and tune and the next's.
pub const OSC_STRIDE: usize = 3;
pub const O3_LOW: usize = 9;
pub const O3_KBD: usize = 10;
pub const O1_LEVEL: usize = 11;
pub const O2_LEVEL: usize = 12;
pub const O3_LEVEL: usize = 13;
pub const NOISE_LEVEL: usize = 14;
pub const NOISE_COLOR: usize = 15;
pub const FEEDBACK: usize = 16;
pub const CUTOFF: usize = 17;
pub const EMPHASIS: usize = 18;
pub const CONTOUR: usize = 19;
pub const KEY_TRACK: usize = 20;
pub const FILTER_MODE: usize = 21;
pub const DRIVE: usize = 22;
pub const BASS_COMP: usize = 23;
pub const F_ATTACK: usize = 24;
pub const F_DECAY: usize = 25;
pub const F_SUSTAIN: usize = 26;
pub const F_RELEASE: usize = 27;
pub const A_ATTACK: usize = 28;
pub const A_DECAY: usize = 29;
pub const A_SUSTAIN: usize = 30;
pub const A_RELEASE: usize = 31;
pub const DECAY_REL: usize = 32;
pub const VEL_AMP: usize = 33;
pub const VEL_FILTER: usize = 34;
pub const LFO_SHAPE: usize = 35;
pub const LFO_RATE: usize = 36;
pub const LFO_SYNC: usize = 37;
pub const MOD_SRC: usize = 38;
pub const MOD_PITCH: usize = 39;
pub const MOD_FILTER: usize = 40;
pub const MOD_PW: usize = 41;
pub const MOD_AMP: usize = 42;
pub const MOD_WHEEL: usize = 43;
pub const SWEEP_SHAPE: usize = 44;
pub const SWEEP_RATE: usize = 45;
pub const SWEEP_FREE: usize = 46;
pub const SWEEP_DEPTH: usize = 47;
pub const SWEEP_AMP: usize = 48;
pub const SWEEP_PHASE: usize = 49;
pub const SWEEP_SMOOTH: usize = 50;
pub const SWEEP_PATTERN: usize = 51;
pub const VOICE_MODE: usize = 52;
pub const VOICES: usize = 53;
pub const UNISON: usize = 54;
pub const DETUNE: usize = 55;
pub const GLIDE: usize = 56;
pub const GLIDE_MODE: usize = 57;
pub const BEND_RANGE: usize = 58;
pub const VINTAGE: usize = 59;
pub const ARP_MODE: usize = 60;
pub const ARP_RATE: usize = 61;
pub const ARP_OCT: usize = 62;
pub const ARP_GATE: usize = 63;
pub const ARP_LATCH: usize = 64;
pub const CHORUS_MODE: usize = 65;
pub const CHORUS_MIX: usize = 66;
pub const DELAY_TIME: usize = 67;
pub const DELAY_FEEDBACK: usize = 68;
pub const DELAY_MIX: usize = 69;
pub const SPACE_MODE: usize = 70;
pub const SPACE_DECAY: usize = 71;
pub const SPACE_MIX: usize = 72;
pub const OUTPUT: usize = 73;
pub const LIMITER: usize = 74;
pub const COUNT: usize = 75;

const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}

const fn ms(
    key: &'static str,
    name: &'static str,
    short: &'static str,
    lo: f32,
    d: f32,
) -> ParamInfo {
    ParamInfo::float(key, name, short, lo, 10000.0, d, Unit::Ms).skewed(0.3)
}

const fn tune(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, -7.0, 7.0, 0.0, Unit::None)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::choice("o1_wave", "Osc 1 Wave", "Wave 1", &WAVES, 2).help("Osc 1 waveform"),
    ParamInfo::choice("o1_range", "Osc 1 Range", "Range 1", &RANGES, 2)
        .help("Osc 1 footage, 32' (low) to 2'"),
    tune("o1_tune", "Osc 1 Tune", "Tune 1").help("Osc 1 tuning in semitones"),
    ParamInfo::choice("o2_wave", "Osc 2 Wave", "Wave 2", &WAVES, 2).help("Osc 2 waveform"),
    ParamInfo::choice("o2_range", "Osc 2 Range", "Range 2", &RANGES, 2)
        .help("Osc 2 footage, 32' (low) to 2'"),
    tune("o2_tune", "Osc 2 Tune", "Tune 2").help("Osc 2 tuning, detune it for beats"),
    ParamInfo::choice("o3_wave", "Osc 3 Wave", "Wave 3", &WAVES, 0).help("Osc 3 waveform"),
    ParamInfo::choice("o3_range", "Osc 3 Range", "Range 3", &RANGES, 2)
        .help("Osc 3 footage, 32' (low) to 2'"),
    tune("o3_tune", "Osc 3 Tune", "Tune 3").help("Osc 3 tuning in semitones"),
    ParamInfo::toggle("o3_low", "Osc 3 Low", "Osc3 Lo", false)
        .help("Osc 3 slow, as a modulation source"),
    ParamInfo::toggle("o3_kbd", "Osc 3 Keyboard", "Osc3 Kbd", true)
        .help("Osc 3 follows the keys (off: fixed)"),
    pct("o1_level", "Osc 1 Level", "Level 1", 60.0).help("Osc 1 into the mixer, high drives"),
    pct("o2_level", "Osc 2 Level", "Level 2", 0.0).help("Osc 2 into the mixer, high drives"),
    pct("o3_level", "Osc 3 Level", "Level 3", 0.0).help("Osc 3 into the mixer, high drives"),
    pct("noise_level", "Noise Level", "Noise", 0.0).help("Noise into the mixer"),
    ParamInfo::choice("noise_color", "Noise Color", "Color", &NOISE_COLORS, 0)
        .help("White or pink noise"),
    pct("feedback", "Feedback", "Feedbk", 0.0).help("Output fed back into the mixer: grit"),
    ParamInfo::float(
        "cutoff",
        "Cutoff",
        "Cutoff",
        20.0,
        20000.0,
        1500.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Ladder filter cutoff frequency"),
    pct("emphasis", "Emphasis", "Emphas", 0.0).help("Resonance; sings by itself near the top"),
    ParamInfo::float(
        "contour",
        "Contour Amount",
        "Contour",
        -100.0,
        100.0,
        30.0,
        Unit::Percent,
    )
    .help("Filter envelope amount, up to 5 octaves"),
    ParamInfo::choice("key_track", "Key Tracking", "KeyTrk", &KEY_TRACKS, 1)
        .help("Cutoff follows the keys"),
    ParamInfo::choice("filter_mode", "Filter Slope", "Slope", &FILTER_MODES, 0)
        .help("24 dB ladder or a softer 12 dB tap"),
    pct("drive", "Filter Drive", "Drive", 0.0).help("Push the ladder harder"),
    ParamInfo::toggle("bass_comp", "Bass Compensation", "BassComp", false)
        .help("Keeps the lows at high emphasis"),
    ms("f_attack", "Filter Attack", "F Att", 0.5, 2.0).help("Filter contour attack time"),
    ms("f_decay", "Filter Decay", "F Dec", 1.0, 400.0).help("Filter contour decay time"),
    pct("f_sustain", "Filter Sustain", "F Sus", 30.0).help("Filter contour sustain level"),
    ms("f_release", "Filter Release", "F Rel", 1.0, 300.0).help("Filter contour release time"),
    ms("a_attack", "Amp Attack", "A Att", 0.5, 2.0).help("Loudness attack time"),
    ms("a_decay", "Amp Decay", "A Dec", 1.0, 600.0).help("Loudness decay time"),
    pct("a_sustain", "Amp Sustain", "A Sus", 80.0).help("Loudness sustain level"),
    ms("a_release", "Amp Release", "A Rel", 1.0, 200.0).help("Loudness release time"),
    ParamInfo::toggle("decay_rel", "Decay on Release", "DecayRel", false)
        .help("Release uses the decay times"),
    pct("vel_amp", "Velocity to Amp", "Vel Amp", 30.0).help("How much velocity sets loudness"),
    pct("vel_filter", "Velocity to Filter", "Vel Filt", 30.0)
        .help("Soft notes darker, hard brighter"),
    ParamInfo::choice("lfo_shape", "LFO Shape", "LFO Shp", &LFO_SHAPES, 0).help("LFO waveform"),
    ParamInfo::float(
        "lfo_rate",
        "LFO Rate",
        "LFO Rate",
        0.05,
        30.0,
        5.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .help("LFO speed when not synced"),
    ParamInfo::choice("lfo_sync", "LFO Sync", "LFO Sync", &LFO_SYNCS, 0)
        .help("Lock the LFO to the song tempo"),
    ParamInfo::choice("mod_src", "Mod Source", "Mod Src", &MOD_SOURCES, 0)
        .help("Modulation from LFO, Osc 3 or noise"),
    pct("mod_pitch", "Mod to Pitch", "M Pitch", 0.0).help("Modulation to pitch (vibrato)"),
    pct("mod_filter", "Mod to Filter", "M Filt", 0.0).help("Modulation to the cutoff"),
    pct("mod_pw", "Mod to Pulse Width", "M PW", 0.0).help("Modulation to pulse widths"),
    pct("mod_amp", "Mod to Amp", "M Amp", 0.0).help("Modulation to loudness (tremolo)"),
    pct("mod_wheel", "Wheel Control", "Wheel", 100.0).help("How much the mod wheel sets the depth"),
    ParamInfo::choice("sweep_shape", "Sweep Shape", "Sw Shape", &SWEEP_SHAPES, 0)
        .help("Shape of the tempo sweep"),
    ParamInfo::choice("sweep_rate", "Sweep Rate", "Sw Rate", &SWEEP_RATES, 3)
        .help("Sweep cycle (Steps, S&H: step length)"),
    ParamInfo::float(
        "sweep_free",
        "Sweep Free Rate",
        "Sw Free",
        0.02,
        20.0,
        0.5,
        Unit::Hz,
    )
    .skewed(0.35)
    .help("Sweep speed when the rate is Free"),
    ParamInfo::float(
        "sweep_depth",
        "Sweep Depth",
        "Sw Depth",
        -100.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Sweep range on the cutoff, 4 octaves"),
    pct("sweep_amp", "Sweep to Amp", "Sw Amp", 0.0).help("Sweep gates the loudness too"),
    pct("sweep_phase", "Sweep Stereo Phase", "Sw Phase", 0.0)
        .help("Right channel offset, 100 % = half"),
    pct("sweep_smooth", "Sweep Smoothing", "Sw Smoot", 10.0).help("Rounds steps and edges"),
    ParamInfo::choice("sweep_pattern", "Sweep Pattern", "Pattern", &PATTERNS, 0)
        .help("Step pattern for the Steps shape"),
    ParamInfo::choice("voice_mode", "Voice Mode", "Mode", &VOICE_MODES, 0)
        .help("Mono, legato, paraphonic or poly"),
    ParamInfo::choice("voices", "Voices", "Voices", &VOICE_COUNTS, 7)
        .help("Notes at once in Para and Poly"),
    ParamInfo::choice("unison", "Unison", "Unison", &UNISONS, 0).help("Stack voices on each note"),
    pct("detune", "Unison Detune", "Detune", 20.0).help("Spread of the stacked voices"),
    ParamInfo::float("glide", "Glide", "Glide", 0.0, 5000.0, 0.0, Unit::Ms)
        .skewed(0.3)
        .off_at_min()
        .help("Portamento time"),
    ParamInfo::choice("glide_mode", "Glide Mode", "GlideMod", &GLIDE_MODES, 1)
        .help("Glide only when legato, or always"),
    ParamInfo::choice("bend_range", "Bend Range", "Bend", &BEND_RANGES, 1)
        .help("Pitch bend range in semitones"),
    pct("vintage", "Vintage", "Vintage", 30.0).help("Analog drift of pitch and filter"),
    ParamInfo::choice("arp_mode", "Arp Mode", "Arp", &ARP_MODES, 0)
        .help("Arpeggiator off or its order"),
    ParamInfo::choice("arp_rate", "Arp Rate", "Arp Rate", &ARP_RATES, 5)
        .help("Arpeggiator step at the song tempo"),
    ParamInfo::choice("arp_oct", "Arp Octaves", "Arp Oct", &ARP_OCTAVES, 0)
        .help("Octaves the arpeggio climbs"),
    ParamInfo::float(
        "arp_gate",
        "Arp Gate",
        "Arp Gate",
        5.0,
        100.0,
        60.0,
        Unit::Percent,
    )
    .help("Note length of each step"),
    ParamInfo::toggle("arp_latch", "Arp Latch", "Latch", false)
        .help("Keeps playing after the keys go up"),
    ParamInfo::choice("chorus_mode", "Chorus Mode", "Chorus", &CHORUS_MODES, 0)
        .help("Analog chorus or string ensemble"),
    pct("chorus_mix", "Chorus Mix", "Ch Mix", 50.0).help("Chorus amount"),
    ParamInfo::choice("delay_time", "Delay Time", "Dly Time", &DELAY_TIMES, 4)
        .help("Echo time at the song tempo"),
    ParamInfo::float(
        "delay_feedback",
        "Delay Feedback",
        "Dly Fb",
        0.0,
        95.0,
        35.0,
        Unit::Percent,
    )
    .help("Echo repeats"),
    pct("delay_mix", "Delay Mix", "Dly Mix", 0.0).help("Echo level (dark tape and BBD tone)"),
    ParamInfo::choice("space_mode", "Space Mode", "Space", &SPACE_MODES, 0)
        .help("Plate or hall reverb"),
    ParamInfo::float(
        "space_decay",
        "Space Decay",
        "Sp Decay",
        300.0,
        12000.0,
        2500.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Reverb decay time"),
    pct("space_mix", "Space Mix", "Sp Mix", 0.0).help("Reverb amount"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::toggle("limiter", "Limiter", "Limiter", true).help("Soft limiter against clipping"),
];
