//! NIRUKEYS' parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const INSTRUMENT: usize = 0;
pub const TONE: usize = 1;
pub const DYNAMICS: usize = 2;
pub const VEL_CURVE: usize = 3;
pub const POLYPHONY: usize = 4;
pub const TUNE: usize = 5;
pub const STRETCH: usize = 6;
pub const BEND_RANGE: usize = 7;
pub const RELEASE_NOISE: usize = 8;
pub const WIDTH: usize = 9;
pub const OUTPUT: usize = 10;
pub const HAMMER: usize = 11;
pub const FELT: usize = 12;
pub const UNISON: usize = 13;
pub const DECAY: usize = 14;
pub const BODY: usize = 15;
pub const RESONANCE: usize = 16;
pub const BARK: usize = 17;
pub const BELL: usize = 18;
pub const TREM_MODE: usize = 19;
pub const TREM_RATE: usize = 20;
pub const TREM_SYNC: usize = 21;
pub const TREM_DEPTH: usize = 22;
/// The nine drawbars, 16' first.
pub const DRAWBAR: usize = 23;
pub const PERC: usize = 32;
pub const PERC_SOFT: usize = 33;
pub const PERC_FAST: usize = 34;
pub const CLICK: usize = 35;
pub const VIBRATO: usize = 36;
pub const LEAKAGE: usize = 37;
pub const DRIVE: usize = 38;
pub const ROTARY: usize = 39;
pub const SPREAD: usize = 40;
pub const TAPE_AGE: usize = 41;
pub const TAPE_WOW: usize = 42;
pub const TAPE_LIMIT: usize = 43;

pub const COUNT: usize = 44;

/// Instruments.
pub const GRAND: usize = 0;
pub const UPRIGHT: usize = 1;
pub const TINE: usize = 2;
pub const REED: usize = 3;
pub const ORGAN: usize = 4;
pub const CHOIR: usize = 5;
pub const STRINGS: usize = 6;
pub const FLUTE: usize = 7;
/// The Salamander Grand Piano from its sample pack (the modelled grand
/// when the pack is not installed), the default since 0.17.0; the list is append only.
pub const SAMPLED: usize = 8;
pub const INSTRUMENTS: &[&str] = &[
    "Grand",
    "Upright",
    "Tine EP",
    "Reed EP",
    "Organ",
    "Choir",
    "Strings",
    "Flute",
    "Grand (sampled)",
];
pub const POLYPHONIES: &[&str] = &["8", "16", "24", "32", "48", "64"];
pub const POLY_NUMBERS: [usize; 6] = [8, 16, 24, 32, 48, 64];
pub const BENDS: &[&str] = &["Off", "1", "2", "3", "5", "7", "12"];
pub const BEND_SEMIS: [f32; 7] = [0.0, 1.0, 2.0, 3.0, 5.0, 7.0, 12.0];
pub const TREM_MODES: &[&str] = &["Off", "Tremolo", "Autopan"];
pub const SYNCS: &[&str] = &["Free", "1/1", "1/2", "1/4", "1/8", "1/8T", "1/16", "1/16T"];
/// Sync lengths in quarter notes (0: free).
pub const SYNC_BEATS: [f64; 8] = [0.0, 4.0, 2.0, 1.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0];
pub const STOPS: &[&str] = &["0", "1", "2", "3", "4", "5", "6", "7", "8"];
/// Drawbar footages and their pitch above the key in semitones.
pub const FOOTAGES: [&str; 9] = [
    "16'", "5 1/3'", "8'", "4'", "2 2/3'", "2'", "1 3/5'", "1 1/3'", "1'",
];
pub const DRAWBAR_SEMIS: [i32; 9] = [-12, 7, 0, 12, 19, 24, 28, 31, 36];
pub const PERCS: &[&str] = &["Off", "2nd", "3rd"];
pub const VIBRATOS: &[&str] = &["Off", "V1", "V2", "V3", "C1", "C2", "C3"];
pub const ROTARIES: &[&str] = &["Off", "Slow", "Fast", "Brake"];
pub const ROT_OFF: usize = 0;
pub const ROT_SLOW: usize = 1;
pub const ROT_FAST: usize = 2;

const fn pct(key: &'static str, name: &'static str, short: &'static str, d: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, d, Unit::Percent)
}

const fn bar(key: &'static str, name: &'static str, short: &'static str, d: usize) -> ParamInfo {
    ParamInfo::choice(key, name, short, STOPS, d)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    // The default is the sampled grand: the Salamander pack when it is
    // installed, the modelled grand otherwise (saved states and presets
    // always name their instrument, so they keep their sound).
    ParamInfo::choice("instrument", "Instrument", "Instr", INSTRUMENTS, SAMPLED)
        .help("Which keyboard instrument plays"),
    ParamInfo::float("tone", "Tone", "Tone", -100.0, 100.0, 0.0, Unit::Signed)
        .help("Darker to the left, brighter right"),
    pct("dynamics", "Dynamics", "Dynamic", 70.0).help("How much velocity changes the level"),
    ParamInfo::float(
        "vel_curve",
        "Velocity Curve",
        "Curve",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Left: light touch. Right: heavy touch"),
    ParamInfo::choice("polyphony", "Polyphony", "Voices", POLYPHONIES, 3)
        .help("Most notes at once; oldest fade out"),
    ParamInfo::float("tune", "Tuning A4", "A4", 415.0, 466.0, 440.0, Unit::Hz)
        .help("Pitch of A above middle C"),
    pct("stretch", "Stretch", "Stretch", 50.0).help("Piano stretch tuning of the octaves"),
    ParamInfo::choice("bend_range", "Bend Range", "Bend", BENDS, 2)
        .help("Pitch bend range in semitones"),
    pct("release_noise", "Release Noise", "Rel Nz", 40.0)
        .help("Damper, felt and key noise on release"),
    pct("width", "Width", "Width", 70.0).help("Stereo width of the keyboard"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
    pct("hammer", "Hammer", "Hammer", 50.0).help("Hammer hardness: soft to bright"),
    pct("felt", "Felt", "Felt", 0.0).help("Felt strip: muted, soft, dark piano"),
    pct("unison", "Strings Detune", "Strings", 40.0).help("Detune between strings: beating"),
    pct("decay", "Decay", "Decay", 50.0).help("Sustain length of pianos and EPs"),
    pct("body", "Body", "Body", 50.0).help("Soundboard and cabinet resonance"),
    pct("resonance", "Resonance", "Reson", 40.0).help("Sympathetic strings, more with pedal"),
    pct("bark", "Bark", "Bark", 40.0).help("EP pickup growl when played hard"),
    pct("bell", "Bell", "Bell", 40.0).help("EP bell and tine attack"),
    ParamInfo::choice("trem_mode", "Tremolo Mode", "Trem", TREM_MODES, 0)
        .help("Off, tremolo or autopan"),
    ParamInfo::float(
        "trem_rate",
        "Tremolo Rate",
        "Rate",
        0.3,
        12.0,
        4.5,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("Tremolo speed when not synced"),
    ParamInfo::choice("trem_sync", "Tremolo Sync", "Sync", SYNCS, 0)
        .help("Free rate or a note value at the tempo"),
    pct("trem_depth", "Tremolo Depth", "Depth", 50.0).help("How deep the tremolo or pan goes"),
    bar("db16", "Drawbar 16'", "16'", 8).help("Sub octave drawbar"),
    bar("db513", "Drawbar 5 1/3'", "5 1/3'", 8).help("Fifth drawbar"),
    bar("db8", "Drawbar 8'", "8'", 8).help("Fundamental drawbar"),
    bar("db4", "Drawbar 4'", "4'", 0).help("Octave drawbar"),
    bar("db223", "Drawbar 2 2/3'", "2 2/3'", 0).help("Twelfth drawbar"),
    bar("db2", "Drawbar 2'", "2'", 0).help("Fifteenth drawbar"),
    bar("db135", "Drawbar 1 3/5'", "1 3/5'", 0).help("Seventeenth (third) drawbar"),
    bar("db113", "Drawbar 1 1/3'", "1 1/3'", 0).help("Nineteenth drawbar"),
    bar("db1", "Drawbar 1'", "1'", 0).help("Top drawbar (off with percussion)"),
    ParamInfo::choice("perc", "Percussion", "Perc", PERCS, 0)
        .help("Organ percussion: 2nd or 3rd harmonic"),
    ParamInfo::toggle("perc_soft", "Percussion Soft", "Soft", false).help("Quieter percussion"),
    ParamInfo::toggle("perc_fast", "Percussion Fast", "Fast", true).help("Short percussion decay"),
    pct("click", "Key Click", "Click", 50.0).help("Organ key contact click"),
    ParamInfo::choice("vibrato", "Vibrato", "Vibrato", VIBRATOS, 0)
        .help("Organ scanner vibrato or chorus"),
    pct("leakage", "Leakage", "Leak", 30.0).help("Tonewheel crosstalk hum"),
    pct("drive", "Drive", "Drive", 0.0).help("Tube amp overdrive"),
    ParamInfo::choice("rotary", "Rotary", "Rotary", ROTARIES, 0)
        .help("Rotary speaker: slow, fast or brake"),
    pct("spread", "Mic Spread", "Spread", 70.0).help("Rotary microphones apart in stereo"),
    pct("tape_age", "Tape Age", "Age", 0.0).help("Worn tape: dull, hiss and saturation"),
    pct("tape_wow", "Wow", "Wow", 0.0).help("Tape wow and flutter"),
    ParamInfo::toggle("tape_limit", "8 s Tape", "8 s", false)
        .help("Tape sounds stop after 8 seconds"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
