//! The parameter table. A row's position is its id in CLAP and VST3:
//! append only, never reorder or remove a row after a release.
use crate::param::{ParamInfo, Unit};

pub const SPECTRA: [&str; 5] = ["Harmonic", "Hollow", "Organum", "Stretched", "Choir"];
pub const SUB_OCTAVES: [&str; 2] = ["-1", "-2"];
pub const METALS: [&str; 4] = ["Bowl", "Bell", "Plate", "Rust"];
pub const EVENT_KINDS: [&str; 4] = ["Mixed", "Hits", "Chimes", "Swells"];
pub const SYNCS: [&str; 6] = ["Free", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars"];
/// Bars per tide cycle for each `SYNCS` entry (0 = free).
pub const SYNC_BARS: [f64; 6] = [0.0, 1.0, 2.0, 4.0, 8.0, 16.0];
pub const OCTAVES: [&str; 4] = ["-2", "-1", "0", "+1"];
/// Seeds 1 to 256 (a choice, so hosts step through whole numbers).
pub use crate::music::SEEDS;

pub const EVOLUTION: usize = 0;
pub const DARKNESS: usize = 1;
pub const DENSITY: usize = 2;
pub const MOTION: usize = 3;
pub const WIDTH: usize = 4;
pub const SEED: usize = 5;
pub const SYNC: usize = 6;
pub const ATTACK: usize = 7;
pub const RELEASE: usize = 8;
pub const OCTAVE: usize = 9;
pub const HOLD: usize = 10;
pub const HARMONIC: usize = 11;
pub const SPECTRUM: usize = 12;
pub const SUB: usize = 13;
pub const SUB_OCT: usize = 14;
pub const AIR: usize = 15;
pub const AIR_TUNE: usize = 16;
pub const METAL: usize = 17;
pub const METAL_KIND: usize = 18;
pub const EVENTS: usize = 19;
pub const EVENT_KIND: usize = 20;
pub const EVENT_RATE: usize = 21;
pub const CUTOFF: usize = 22;
pub const RESONANCE: usize = 23;
pub const DRIVE: usize = 24;
pub const AGE: usize = 25;
pub const SPACE: usize = 26;
pub const SIZE: usize = 27;
pub const DECAY: usize = 28;
pub const OUTPUT: usize = 29;

// Added in 2.0 (nirux-audio 0.29): every default leaves the 1.x sound
// exactly as it was, so old projects, presets and NIRUDAMB are unchanged.
pub const TEXTURE: usize = 30;
pub const DISTANCE: usize = 31;
pub const WEAR: usize = 32;
pub const ARC: usize = 33;
pub const ARC_LEN: usize = 34;
pub const ARC_BARS: usize = 35;
pub const KEY: usize = 36;
pub const SCALE: usize = 37;
pub const GRAIN: usize = 38;
pub const CHOIR: usize = 39;
pub const ABYSS: usize = 40;
pub const STRINGS: usize = 41;
pub const WEATHER: usize = 42;
pub const HARMONIC_ON: usize = 43;
pub const SUB_ON: usize = 44;
pub const AIR_ON: usize = 45;
pub const METAL_ON: usize = 46;
pub const GRAIN_ON: usize = 47;
pub const CHOIR_ON: usize = 48;
pub const ABYSS_ON: usize = 49;
pub const STRINGS_ON: usize = 50;
pub const WEATHER_ON: usize = 51;
pub const FREEZE: usize = 52;

// Added in nirux-audio 0.30 (hardware controllers). A project saved before
// gets the legacy values (`ParamInfo::legacy`): the quick bend and no pad
// channel, so it plays as it did.
pub const ARC_DEPTH: usize = 53;
pub const BEND_GLIDE: usize = 54;
pub const PAD_CH: usize = 55;

pub const COUNT: usize = 56;

/// The pad channel's choices: Off or a MIDI channel 1 to 16.
pub const PAD_CHANNELS: [&str; 17] = [
    "Off", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

/// The hand-played Arc events, by pad (notes 44 to 51 on the pad channel).
pub const HAND_EVENTS: [&str; 8] = [
    "Break", "Silence", "Sub drop", "Fifth", "Freeze", "Swell", "Sink", "Storm",
];

/// The parameters of NIRUDRONE 1.x (before 2.0).
pub const COUNT_1X: usize = 30;

/// The Arc's forms (0 is Off: the free life of 1.x).
pub const ARCS: [&str; 6] = [
    "Off",
    "Descent",
    "Ritual Rising",
    "Storm and Void",
    "Ebb",
    "Long Night",
];
/// The Arc's length in minutes.
pub const ARC_MINUTES: [&str; 11] = [
    "3 min", "4 min", "5 min", "6 min", "8 min", "10 min", "12 min", "15 min", "20 min", "25 min",
    "30 min",
];
pub const ARC_MINUTES_VAL: [f32; 11] =
    [3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0, 20.0, 25.0, 30.0];
/// The Arc's length in bars at the host's tempo (0: in minutes).
pub const ARC_BAR_CHOICES: [&str; 10] = [
    "Minutes", "16 bars", "24 bars", "32 bars", "48 bars", "64 bars", "96 bars", "128 bars",
    "192 bars", "256 bars",
];
pub const ARC_BAR_VAL: [f64; 10] = [0.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0, 128.0, 192.0, 256.0];
/// The key: Follow (guessed from the held notes) or a root.
pub const KEYS: [&str; 13] = [
    "Follow", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// The scales (Follow: guessed from the held notes).
pub const SCALES: [&str; 7] = [
    "Follow",
    "Minor",
    "Phrygian",
    "Locrian",
    "Harmonic Minor",
    "Double Harmonic",
    "Drone",
];

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    pct("evolution", "Evolution", "Evolve", 50.0).help("How much and how fast it changes"),
    pct("darkness", "Darkness", "Dark", 55.0).help("Darker and warmer to the right"),
    pct("density", "Density", "Density", 50.0).help("Partials, modes and air bands in play"),
    pct("motion", "Motion", "Motion", 35.0).help("Beating, drift and shimmer"),
    ParamInfo::float("width", "Width", "Width", 0.0, 150.0, 100.0, Unit::Percent)
        .help("Stereo width"),
    ParamInfo::choice("seed", "Seed", "Seed", &SEEDS, 0).help("Same seed, same life on every play"),
    ParamInfo::choice("sync", "Tide Sync", "Sync", &SYNCS, 0)
        .help("Slow tide: free or a number of bars"),
    ParamInfo::float(
        "attack",
        "Attack",
        "Attack",
        10.0,
        30000.0,
        3000.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Fade-in time of a note"),
    ParamInfo::float(
        "release",
        "Release",
        "Release",
        50.0,
        60000.0,
        8000.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("Fade-out time after the key is lifted"),
    ParamInfo::choice("octave", "Octave", "Octave", &OCTAVES, 2)
        .help("Play octaves lower or higher"),
    ParamInfo::toggle("hold", "Hold", "Hold", false).help("Latch: keep sounding without keys"),
    pct("harmonic", "Harmonic Level", "Harmon", 80.0).help("Level of the breathing overtones"),
    ParamInfo::choice("spectrum", "Spectrum", "Spectrum", &SPECTRA, 0)
        .help("Which overtones the notes have"),
    pct("sub", "Sub Level", "Sub", 35.0).help("Sub tone under the lowest note"),
    ParamInfo::choice("sub_oct", "Sub Octave", "Sub Oct", &SUB_OCTAVES, 0)
        .help("Sub one or two octaves down"),
    pct("air", "Air Level", "Air", 25.0).help("Wind, breath and rumble"),
    pct("air_tune", "Air Tuning", "Tuned", 50.0).help("Free wind or air tuned to the notes"),
    pct("metal", "Metal Level", "Metal", 20.0).help("Bowed metal resonances"),
    ParamInfo::choice("metal_kind", "Metal Kind", "Metal K", &METALS, 0)
        .help("Bowl, bell, plate or rusted scrap"),
    pct("events", "Events Level", "Events", 0.0)
        .off_at_min()
        .help("Rare distant hits, chimes and swells"),
    ParamInfo::choice("event_kind", "Event Kind", "Ev Kind", &EVENT_KINDS, 0)
        .help("Which events may happen"),
    ParamInfo::float(
        "event_rate",
        "Event Spacing",
        "Spacing",
        2000.0,
        120000.0,
        20000.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Average time between events"),
    ParamInfo::float(
        "cutoff",
        "Cutoff",
        "Cutoff",
        80.0,
        18000.0,
        9000.0,
        Unit::Hz,
    )
    .skewed(0.25)
    .help("Low-pass filter on the drone"),
    pct("resonance", "Resonance", "Reso", 10.0).help("Filter resonance"),
    pct("drive", "Drive", "Drive", 10.0).help("Warm tape saturation"),
    pct("age", "Tape Age", "Age", 0.0).help("Worn tape: dull top, hiss, wow"),
    pct("space", "Space", "Space", 45.0).help("Level of the drone's own reverb"),
    pct("size", "Space Size", "Size", 75.0).help("Size of the space"),
    ParamInfo::float(
        "decay",
        "Space Decay",
        "Decay",
        1000.0,
        30000.0,
        10000.0,
        Unit::Ms,
    )
    .skewed(0.4)
    .help("Reverb decay time"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
    // ---- 2.0
    pct("texture", "Texture", "Texture", 0.0).help("Grit, grain and noise in the sound"),
    pct("distance", "Distance", "Distance", 50.0).help("Near and dry, or far away in the space"),
    pct("wear", "Decay", "Decay", 0.0).help("Worn tape, gaps and slow ruin"),
    ParamInfo::choice("arc", "Arc", "Arc", &ARCS, 0).help("A form over minutes: a whole piece"),
    ParamInfo::choice("arc_len", "Arc Length", "Length", &ARC_MINUTES, 4)
        .help("How long the piece takes"),
    ParamInfo::choice("arc_bars", "Arc in Bars", "Bars", &ARC_BAR_CHOICES, 0)
        .help("Length in bars at the song's tempo"),
    ParamInfo::choice("key", "Key", "Key", &KEYS, 0).help("Root for what the drone adds itself"),
    ParamInfo::choice("scale", "Scale", "Scale", &SCALES, 0).help("Notes the drone may add itself"),
    pct("grain", "Grain Level", "Grain", 0.0).help("A cloud of tiny noise grains"),
    pct("choir", "Choir Level", "Choir", 0.0).help("A distant choir that slowly decays"),
    pct("abyss", "Abyss Level", "Abyss", 0.0).help("A very deep tone that drifts"),
    pct("strings", "Strings Level", "Strings", 0.0).help("Strings singing in feedback"),
    pct("weather", "Weather Level", "Weather", 0.0).help("Rain, howling wind and far thunder"),
    ParamInfo::toggle("harmonic_on", "Harmonic On", "Harm On", true).help("Overtones on or off"),
    ParamInfo::toggle("sub_on", "Sub On", "Sub On", true).help("Sub tone on or off"),
    ParamInfo::toggle("air_on", "Air On", "Air On", true).help("Air on or off"),
    ParamInfo::toggle("metal_on", "Metal On", "Metal On", true).help("Metal on or off"),
    ParamInfo::toggle("grain_on", "Grain On", "Grain On", true).help("Grains on or off"),
    ParamInfo::toggle("choir_on", "Choir On", "Choir On", true).help("Choir on or off"),
    ParamInfo::toggle("abyss_on", "Abyss On", "Abyss On", true).help("Abyss tone on or off"),
    ParamInfo::toggle("strings_on", "Strings On", "StrOn", true).help("Strings on or off"),
    ParamInfo::toggle("weather_on", "Weather On", "Wthr On", true).help("Weather on or off"),
    ParamInfo::toggle("freeze", "Freeze", "Freeze", false).help("Stop all movement where it is"),
    // ---- 0.30
    pct("arc_depth", "Arc Depth", "Depth", 100.0).help("How strongly the Arc shapes the piece"),
    ParamInfo::float(
        "bend_glide",
        "Bend Glide",
        "Glide",
        0.0,
        20000.0,
        4000.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .off_at_min()
    .legacy(0.0)
    .help("Pitch bend as a slow, dark glide"),
    ParamInfo::choice("pad_channel", "Pad Channel", "Pads", &PAD_CHANNELS, 10)
        .keep()
        .legacy(0.0)
        .help("Pads 44-51 there play Arc events"),
];
