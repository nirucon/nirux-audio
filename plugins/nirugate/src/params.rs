//! NIRUGATE's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const GATE_ON: usize = 0;
pub const GATE_MODE: usize = 1;
pub const THRESHOLD: usize = 2;
pub const RANGE: usize = 3;
pub const ATTACK: usize = 4;
pub const HOLD: usize = 5;
pub const RELEASE: usize = 6;
pub const HYSTERESIS: usize = 7;
pub const LOOKAHEAD: usize = 8;
pub const KEY_HPF: usize = 9;
pub const KEY_LPF: usize = 10;
pub const KEY_SOURCE: usize = 11;
pub const KEY_LISTEN: usize = 12;
pub const SHAPE_ON: usize = 13;
pub const TR_ATTACK: usize = 14;
pub const TR_SUSTAIN: usize = 15;
pub const TR_SPEED: usize = 16;
pub const CLIP_GUARD: usize = 17;
pub const DUCK_MODE: usize = 18;
pub const DUCK_DEPTH: usize = 19;
pub const DUCK_THRESHOLD: usize = 20;
pub const DUCK_ATTACK: usize = 21;
pub const DUCK_HOLD: usize = 22;
pub const DUCK_RELEASE: usize = 23;
pub const PUMP_RATE: usize = 24;
pub const PUMP_SHAPE: usize = 25;
pub const MIX: usize = 26;
pub const OUTPUT: usize = 27;

pub const COUNT: usize = 28;

/// Gate modes.
pub const MODE_GATE: usize = 0;
pub const MODES: &[&str] = &["Gate", "Exp 1:2", "Exp 1:4"];
/// Look-ahead choices and their times.
pub const LOOKAHEADS: &[&str] = &["Off", "1 ms", "3 ms", "5 ms", "10 ms"];
pub const LOOKAHEAD_MS: [f32; 5] = [0.0, 1.0, 3.0, 5.0, 10.0];
pub const SOURCES: &[&str] = &["Internal", "Sidechain"];
/// Ducker modes.
pub const DUCK_OFF: usize = 0;
pub const DUCK_KEY: usize = 1;
pub const DUCK_SELF: usize = 2;
pub const DUCK_PUMP: usize = 3;
pub const DUCK_MODES: &[&str] = &["Off", "Key", "Self", "Pump"];
/// Pump rates and their length in quarter notes.
pub const RATES: &[&str] = &["1/2", "1/4", "1/8", "1/16", "1/4T", "1/8T"];
pub const RATE_BEATS: [f64; 6] = [2.0, 1.0, 0.5, 0.25, 2.0 / 3.0, 1.0 / 3.0];

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::toggle("gate_on", "Gate On", "Gate", true).help("Gate or expander on or off"),
    ParamInfo::choice("gate_mode", "Gate Mode", "Mode", MODES, 0)
        .help("Hard gate, or a soft 1:2 or 1:4 expander"),
    ParamInfo::float(
        "threshold",
        "Threshold",
        "Thresh",
        -80.0,
        0.0,
        -40.0,
        Unit::Db,
    )
    .help("Key level that opens the gate"),
    ParamInfo::float("range", "Range", "Range", 0.0, 80.0, 60.0, Unit::Db)
        .help("How far the closed gate turns down"),
    ParamInfo::float("attack", "Attack", "Attack", 0.05, 50.0, 0.5, Unit::Ms)
        .skewed(0.4)
        .help("How fast the gate opens"),
    ParamInfo::float("hold", "Hold", "Hold", 0.0, 500.0, 30.0, Unit::Ms)
        .skewed(0.5)
        .help("Time open after the key falls"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        5.0,
        2000.0,
        120.0,
        Unit::Ms,
    )
    .skewed(0.35)
    .help("How fast the gate closes"),
    ParamInfo::float("hysteresis", "Hysteresis", "Hyst", 0.0, 12.0, 4.0, Unit::Db)
        .help("Closes this far below threshold"),
    ParamInfo::choice("lookahead", "Look-ahead", "Look", LOOKAHEADS, 0)
        .help("Opens early; adds the same latency"),
    ParamInfo::float(
        "key_hpf",
        "Key High-pass",
        "Key HP",
        20.0,
        2000.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .off_at_min()
    .help("Detector ignores lows below this"),
    ParamInfo::float(
        "key_lpf",
        "Key Low-pass",
        "Key LP",
        50.0,
        20000.0,
        20000.0,
        Unit::Hz,
    )
    .skewed(0.3)
    .off_at_max()
    .help("Detector ignores highs above this"),
    ParamInfo::choice("key_source", "Key Source", "Key", SOURCES, 0)
        .help("Gate on this track or the sidechain"),
    ParamInfo::toggle("key_listen", "Key Listen", "Listen", false)
        .help("Hear the filtered key signal"),
    ParamInfo::toggle("shape_on", "Shaper On", "Shaper", false).help("Transient shaper on or off"),
    ParamInfo::float(
        "tr_attack",
        "Transient Attack",
        "Punch",
        -15.0,
        15.0,
        0.0,
        Unit::Db,
    )
    .help("Boost or cut the start of each hit"),
    ParamInfo::float(
        "tr_sustain",
        "Transient Sustain",
        "Sustain",
        -15.0,
        15.0,
        0.0,
        Unit::Db,
    )
    .help("Boost or cut the ring after each hit"),
    ParamInfo::float(
        "tr_speed",
        "Transient Speed",
        "Speed",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Detector speed: high for tight hits"),
    ParamInfo::toggle("clip_guard", "Clip Guard", "Guard", false)
        .help("Soft ceiling at 0 dBFS on the output"),
    ParamInfo::choice("duck_mode", "Duck Mode", "Duck", DUCK_MODES, 0)
        .help("Duck from key, from itself, or pump"),
    ParamInfo::float(
        "duck_depth",
        "Duck Depth",
        "Depth",
        0.0,
        40.0,
        12.0,
        Unit::Db,
    )
    .help("How far the ducker turns down"),
    ParamInfo::float(
        "duck_threshold",
        "Duck Threshold",
        "D Thresh",
        -60.0,
        0.0,
        -30.0,
        Unit::Db,
    )
    .help("Key level where ducking starts"),
    ParamInfo::float(
        "duck_attack",
        "Duck Attack",
        "D Att",
        0.1,
        200.0,
        5.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the ducker turns down"),
    ParamInfo::float(
        "duck_hold",
        "Duck Hold",
        "D Hold",
        0.0,
        500.0,
        20.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Time held down after the key"),
    ParamInfo::float(
        "duck_release",
        "Duck Release",
        "D Rel",
        10.0,
        2000.0,
        200.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("How fast the level comes back"),
    ParamInfo::choice("pump_rate", "Pump Rate", "Rate", RATES, 1)
        .help("Pump length in notes, host tempo"),
    ParamInfo::float(
        "pump_shape",
        "Pump Shape",
        "Shape",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Recovery curve: low swells, high snaps"),
    ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
        .help("Dry and processed blend"),
    ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db).help("Output level"),
];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
