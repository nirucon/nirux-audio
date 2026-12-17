//! NIRUDECAY's parameters. The order is the id in every format: append only.
use niruaudio::param::{ParamInfo, Unit};

pub const CAPTURE: usize = 0;
pub const AUTO: usize = 1;
pub const LENGTH_MODE: usize = 2;
pub const BARS: usize = 3;
pub const SECONDS: usize = 4;
pub const DECAY: usize = 5;
pub const EROSION: usize = 6;
pub const MINUTES: usize = 7;
pub const PASSES: usize = 8;
pub const FREEZE: usize = 9;
pub const RESET: usize = 10;
pub const REWIND: usize = 11;
pub const CHARACTER: usize = 12;
pub const FLAKING: usize = 13;
pub const WOBBLE: usize = 14;
pub const HISS: usize = 15;
pub const FADE: usize = 16;
pub const SAG: usize = 17;
pub const COLLAPSE: usize = 18;
pub const GRIT: usize = 19;
pub const PRINT: usize = 20;
pub const OVERDUB: usize = 21;
pub const DRY: usize = 22;
pub const LOOP: usize = 23;
pub const PLAY: usize = 24;
pub const OUTPUT: usize = 25;
pub const KEEP: usize = 26;

pub const COUNT: usize = 27;

/// When a capture starts by itself.
pub const AUTO_OFF: usize = 0;
pub const AUTO_EMPTY: usize = 1;
pub const AUTO_EVERY: usize = 2;
pub const AUTOS: &[&str] = &["Off", "When empty", "Every start"];

pub const LEN_BARS: usize = 0;
pub const LEN_SECONDS: usize = 1;
pub const LENGTH_MODES: &[&str] = &["Bars", "Seconds"];

/// Loop lengths in bars, and their bar counts.
pub const BAR_NAMES: &[&str] = &["1/2 bar", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars"];
pub const BAR_COUNTS: [f64; 6] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];

/// How the decay moves on its own.
pub const ER_MANUAL: usize = 0;
pub const ER_MINUTES: usize = 1;
pub const ER_PASSES: usize = 2;
pub const EROSIONS: &[&str] = &["Manual", "Minutes", "Passes"];

/// Time to full decay.
pub const MINUTE_NAMES: &[&str] = &[
    "1 min", "2 min", "3 min", "5 min", "8 min", "10 min", "15 min", "20 min", "30 min", "45 min",
    "60 min",
];
pub const MINUTE_COUNTS: [f32; 11] = [1.0, 2.0, 3.0, 5.0, 8.0, 10.0, 15.0, 20.0, 30.0, 45.0, 60.0];

/// Passes to full decay.
pub const PASS_NAMES: &[&str] = &[
    "2", "3", "4", "6", "8", "12", "16", "24", "32", "48", "64", "96", "128", "192", "256",
];
pub const PASS_COUNTS: [f32; 15] = [
    2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0, 128.0, 192.0, 256.0,
];

pub const PLAY_TRANSPORT: usize = 0;
pub const PLAY_ALWAYS: usize = 1;
pub const PLAYS: &[&str] = &["With transport", "Always"];

pub use crate::wear::CHARACTER_NAMES;

const fn pct(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 200.0, 100.0, Unit::Percent)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::toggle("capture", "Capture", "Capture", false)
        .help("Record a new loop (at the next bar)"),
    ParamInfo::choice("auto", "Auto Capture", "Auto", AUTOS, AUTO_EMPTY)
        .help("Capture when the transport starts"),
    ParamInfo::choice(
        "length_mode",
        "Length Mode",
        "Length",
        LENGTH_MODES,
        LEN_BARS,
    )
    .help("Loop length in bars or in seconds"),
    ParamInfo::choice("bars", "Bars", "Bars", BAR_NAMES, 2).help("Loop length on the song's grid"),
    ParamInfo::float(
        "seconds",
        "Seconds",
        "Seconds",
        500.0,
        32000.0,
        6000.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Free loop length, up to 32 s"),
    ParamInfo::float("decay", "Decay", "Decay", 0.0, 100.0, 0.0, Unit::Percent)
        .help("How worn the loop is: automate to scrub"),
    ParamInfo::choice("erosion", "Erosion", "Erosion", EROSIONS, ER_MINUTES)
        .help("Wear by itself over minutes or passes"),
    ParamInfo::choice("minutes", "Minutes", "Minutes", MINUTE_NAMES, 4)
        .help("Playing time from fresh to a ghost"),
    ParamInfo::choice("passes", "Passes", "Passes", PASS_NAMES, 7)
        .help("Passes from fresh to a ghost"),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false).help("Hold the wear where it is"),
    ParamInfo::toggle("reset", "Reset", "Reset", false).help("Restore the loop as it was captured"),
    ParamInfo::toggle("rewind", "Rewind", "Rewind", false).help("Take back a fifth of the wear"),
    ParamInfo::choice("character", "Character", "Medium", CHARACTER_NAMES, 0)
        .help("What the loop is recorded on"),
    pct("flaking", "Flaking", "Flaking").help("Oxide dropouts: gaps that grow"),
    pct("wobble", "Wobble", "Wobble").help("Wow, flutter and drift"),
    pct("hiss", "Hiss", "Hiss").help("The noise floor rising"),
    pct("fade", "Fade", "Fade").help("Level and highs lost"),
    pct("sag", "Sag", "Sag").help("The pitch sinking over a pass"),
    pct("collapse", "Collapse", "Collapse").help("Stereo falling to one worn channel"),
    pct("grit", "Grit", "Grit").help("Saturation of the worn medium"),
    ParamInfo::float("print", "Print", "Print", 0.0, 100.0, 0.0, Unit::Percent)
        .help("Write the worn sound back: generation loss"),
    ParamInfo::float(
        "overdub",
        "Overdub",
        "Overdub",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Record the input onto the loop as it plays"),
    ParamInfo::float("dry", "Dry", "Dry", -60.0, 6.0, 0.0, Unit::Db)
        .off_at_min()
        .help("The input you play through"),
    ParamInfo::float("loop", "Loop", "Loop", -60.0, 6.0, 0.0, Unit::Db)
        .off_at_min()
        .help("The loop's level"),
    ParamInfo::choice("play", "Play", "Play", PLAYS, PLAY_TRANSPORT)
        .help("Loop plays with the transport or always"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db)
        .help("Level after the safety limiter's input"),
    {
        let mut p = ParamInfo::toggle("keep", "Keep Loop", "Keep", true)
            .keep()
            .help("Save the loop's audio in the project");
        p.automatable = false;
        p
    },
];
