//! NIRUFX's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const MODE: usize = 0;
pub const RATE: usize = 1;
pub const SYNC: usize = 2;
pub const DEPTH: usize = 3;
pub const FEEDBACK: usize = 4;
pub const ORDER: usize = 5;
pub const SHAPE: usize = 6;
pub const SPREAD: usize = 7;
pub const CENTER: usize = 8;
pub const TONE: usize = 9;
pub const CHARACTER: usize = 10;
pub const DRIVE: usize = 11;
pub const LOW_KEEP: usize = 12;
pub const MIX: usize = 13;
pub const OUTPUT: usize = 14;
/// Sweep mode only (appended after 0.7.1).
pub const SWEEP_TYPE: usize = 15;
pub const SWEEP_SHAPE: usize = 16;
pub const TRIGGER: usize = 17;
pub const ENVELOPE: usize = 18;

pub const MODES: &[&str] = &[
    "Chorus", "Ensemble", "Flanger", "Phaser", "Vibrato", "Tremolo", "Rotary", "Ring", "Drift",
    "Sweep",
];

pub const CHORUS: usize = 0;
pub const ENSEMBLE: usize = 1;
pub const FLANGER: usize = 2;
pub const PHASER: usize = 3;
pub const VIBRATO: usize = 4;
pub const TREMOLO: usize = 5;
pub const ROTARY: usize = 6;
pub const RING: usize = 7;
pub const DRIFT: usize = 8;
pub const SWEEP: usize = 9;

/// Note values for Sync, and their length in quarter notes.
pub const SYNCS: &[&str] = &[
    "Off", "8 bars", "4 bars", "2 bars", "1 bar", "1/2", "1/2 T", "1/4 D", "1/4", "1/4 T", "1/8 D",
    "1/8", "1/8 T", "1/16", "1/16 T", "1/32",
];
pub const SYNC_BEATS: [f64; 16] = [
    0.0,
    32.0,
    16.0,
    8.0,
    4.0,
    2.0,
    4.0 / 3.0,
    1.5,
    1.0,
    2.0 / 3.0,
    0.75,
    0.5,
    1.0 / 3.0,
    0.25,
    1.0 / 6.0,
    0.125,
];

/// What Order means depends on the mode (see `order_name`).
pub const ORDERS: &[&str] = &["I", "II", "III"];
pub const SHAPES: &[&str] = &["Sine", "Triangle", "Square", "Saw", "Random", "Throb"];
pub const CHARACTERS: &[&str] = &["Modern", "Vintage"];

pub static PARAMS: [ParamInfo; 19] = [
    ParamInfo::choice("mode", "Mode", "Mode", MODES, 0).help("Chorus, flanger, phaser and more"),
    ParamInfo::float("rate", "Rate", "Rate", 0.01, 20.0, 0.5, Unit::Hz)
        .skewed(0.3)
        .help("Speed of the modulation"),
    ParamInfo::choice("sync", "Sync", "Sync", SYNCS, 0).help("Speed in note values from the host"),
    ParamInfo::float("depth", "Depth", "Depth", 0.0, 100.0, 50.0, Unit::Percent)
        .help("How far it sweeps; 0 is no effect"),
    ParamInfo::float(
        "feedback",
        "Feedback",
        "Feedback",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Resonance; minus inverts polarity"),
    ParamInfo::choice("order", "Voices / Stages", "Order", ORDERS, 1)
        .help("Voices or stages, meaning per mode"),
    ParamInfo::choice("shape", "Shape", "Shape", SHAPES, 0)
        .help("LFO wave shape (Sweep: Sweep Shape)"),
    ParamInfo::float(
        "spread",
        "Spread",
        "Spread",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("LFO offset left to right, wider"),
    ParamInfo::float(
        "center",
        "Center",
        "Center",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Centre of the sweep"),
    ParamInfo::float("tone", "Tone", "Tone", -100.0, 100.0, 0.0, Unit::Signed)
        .help("Minus: darker wet, plus: thinner wet"),
    ParamInfo::choice("character", "Character", "Char", CHARACTERS, 0)
        .help("Modern clean, vintage BBD colour"),
    ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Saturation before the effect"),
    ParamInfo::float(
        "low_keep",
        "Low Keep",
        "LowKeep",
        20.0,
        500.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .help("Lows below this stay dry and solid"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 50.0, Unit::Percent)
        .help("Blend of dry and effect"),
    ParamInfo::float("output", "Output", "Output", -18.0, 18.0, 0.0, Unit::Db)
        .help("Level after the effect"),
    ParamInfo::choice(
        "sweep_type",
        "Sweep Type",
        "SwType",
        &crate::sweep::TYPES,
        0,
    )
    .help("Sweep mode: the filter that moves"),
    ParamInfo::choice(
        "sweep_shape",
        "Sweep Shape",
        "SwShape",
        &crate::sweep::SHAPES,
        0,
    )
    .help("Sweep mode: how the filter moves"),
    ParamInfo::choice("trigger", "Trigger", "Trigger", &crate::sweep::TRIGGERS, 0)
        .help("Sweep: lock to song or restart on hits"),
    ParamInfo::float(
        "envelope",
        "Envelope",
        "Env",
        -100.0,
        100.0,
        0.0,
        Unit::Signed,
    )
    .help("Sweep: input level opens the filter"),
];

/// What Order I, II and III do in each mode (for the display).
pub fn order_name(mode: usize, order: usize) -> &'static str {
    let o = order.min(2);
    match mode {
        CHORUS => ["1 VOICE", "2 VOICES", "3 VOICES"][o],
        ENSEMBLE => ["3 PHASE", "3 PHASE + SHIMMER", "6 PHASE"][o],
        FLANGER => ["CLASSIC", "THROUGH ZERO", "TWIN"][o],
        PHASER => ["4 STAGES", "8 STAGES", "12 STAGES"][o],
        VIBRATO => ["NARROW", "MEDIUM", "WIDE"][o],
        TREMOLO => ["AMPLITUDE", "HARMONIC", "PAN"][o],
        ROTARY => ["SLOW", "FAST", "BRAKE"][o],
        RING => ["SINE CARRIER", "SQUARE CARRIER", "BELL CARRIER"][o],
        DRIFT => ["WOW", "WOW + FLUTTER", "WARPED STEREO"][o],
        _ => ["SHARP", "SOFT", "GLIDE"][o],
    }
}

#[cfg(test)]
mod help {
    #[test]
    fn every_param_has_help() {
        for p in super::PARAMS.iter() {
            let n = p.help.chars().count();
            assert!(n > 0 && n < 40, "{}: help is {n} characters", p.key);
            assert!(
                !p.help.contains(['\u{2013}', '\u{2014}']),
                "{}: no long dashes",
                p.key
            );
        }
    }
}
