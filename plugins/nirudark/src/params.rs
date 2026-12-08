//! NIRUDARK's parameters. The order is the id in every format: append only.
//!
//! Five global controls, then four slots of six: the module, four generic
//! controls (A to D) whose meaning depends on the module, and the slot's
//! own dry/wet mix. The editor names A to D for the chosen module and shows
//! what each value means (`knob_names`, `knob_text`); the DSP reads the
//! same mappings from here, so the screen and the sound always agree.
use niruaudio::param::{ParamInfo, Unit};

pub const INPUT: usize = 0;
pub const DARKNESS: usize = 1;
pub const WIDTH: usize = 2;
pub const MIX: usize = 3;
pub const OUTPUT: usize = 4;

/// The first slot parameter; each slot has `PER_SLOT` in a row.
pub const SLOT_BASE: usize = 5;
pub const PER_SLOT: usize = 6;
pub const SLOTS: usize = 4;

/// Offsets inside a slot.
pub const S_MODULE: usize = 0;
pub const S_A: usize = 1;
pub const S_MIX: usize = 5;

/// The id of slot `k`'s parameter `j` (0 module, 1..4 A..D, 5 mix).
/// Appended in 0.6 after the slots: Tremor's rate and Ritual Voice's LFO
/// follow the host tempo in note values.
pub const SYNC: usize = SLOT_BASE + SLOTS * PER_SLOT;
pub const N_PARAMS: usize = SYNC + 1;

pub const fn slot_param(k: usize, j: usize) -> usize {
    SLOT_BASE + k * PER_SLOT + j
}

pub const MODULES: &[&str] = &[
    "Off",
    "Grain Cloud",
    "Smear",
    "Abyss Pitch",
    "Metal",
    "Catacomb",
    "Rust",
    "Ritual Voice",
    "Reverse Swell",
    "Static",
    "Tremor",
    "Spectral Freeze",
];

pub const OFF: usize = 0;
pub const GRAIN: usize = 1;
pub const SMEAR: usize = 2;
pub const ABYSS: usize = 3;
pub const METAL: usize = 4;
pub const CATACOMB: usize = 5;
pub const RUST: usize = 6;
pub const VOICE: usize = 7;
pub const REVERSE: usize = 8;
pub const STATIC: usize = 9;
pub const TREMOR: usize = 10;
/// Appended in 0.16 (the list only grows: saved slots keep their module).
pub const SPECTRAL: usize = 11;
pub const MODULE_COUNT: usize = 12;

macro_rules! slot {
    ($n:literal, $module:expr) => {
        [
            ParamInfo::choice(
                concat!("s", $n, "_module"),
                concat!("Slot ", $n, " Module"),
                concat!($n, " Module"),
                MODULES,
                $module,
            )
            .help("Effect in this slot (run in order)"),
            ParamInfo::float(
                concat!("s", $n, "_a"),
                concat!("Slot ", $n, " A"),
                concat!($n, " A"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("First control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_b"),
                concat!("Slot ", $n, " B"),
                concat!($n, " B"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("Second control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_c"),
                concat!("Slot ", $n, " C"),
                concat!($n, " C"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("Third control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_d"),
                concat!("Slot ", $n, " D"),
                concat!($n, " D"),
                0.0,
                100.0,
                50.0,
                Unit::Percent,
            )
            .help("Fourth control of this slot's module"),
            ParamInfo::float(
                concat!("s", $n, "_mix"),
                concat!("Slot ", $n, " Mix"),
                concat!($n, " Mix"),
                0.0,
                100.0,
                100.0,
                Unit::Percent,
            )
            .help("Dry and wet blend of this slot"),
        ]
    };
}

const fn table() -> [ParamInfo; N_PARAMS] {
    let head = [
        ParamInfo::float("input", "Input", "Input", -24.0, 24.0, 0.0, Unit::Db)
            .help("Level into the first slot"),
        ParamInfo::float(
            "darkness",
            "Darkness",
            "Darkness",
            0.0,
            100.0,
            0.0,
            Unit::Percent,
        )
        .help("Veils highs and thickens lows"),
        ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
            .help("Stereo width of the result"),
        ParamInfo::float("mix", "Mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent)
            .help("Blend of dry and the whole chain"),
        ParamInfo::float("output", "Output", "Output", -24.0, 24.0, 0.0, Unit::Db)
            .help("Level after the chain"),
    ];
    let slots = [slot!("1", 0), slot!("2", 0), slot!("3", 0), slot!("4", 0)];
    let mut out = [head[0]; N_PARAMS];
    let mut i = 0;
    while i < SLOT_BASE {
        out[i] = head[i];
        i += 1;
    }
    let mut k = 0;
    while k < SLOTS {
        let mut j = 0;
        while j < PER_SLOT {
            out[SLOT_BASE + k * PER_SLOT + j] = slots[k][j];
            j += 1;
        }
        k += 1;
    }
    out[SYNC] = ParamInfo::toggle("sync", "Tempo Sync", "Sync", false)
        .help("Tremor and Voice rates follow tempo");
    out
}

pub static PARAMS: [ParamInfo; N_PARAMS] = table();

/// Note values for a synced rate knob, slow to fast, and their length in
/// quarter notes.
pub const SYNC_NOTES: [(&str, f64); 12] = [
    ("4 BARS", 16.0),
    ("2 BARS", 8.0),
    ("1 BAR", 4.0),
    ("1/2", 2.0),
    ("1/2T", 4.0 / 3.0),
    ("1/4", 1.0),
    ("1/4T", 2.0 / 3.0),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
];

/// The note value a synced rate knob at `x` (0..1) picks.
pub fn sync_note(x: f32) -> (&'static str, f64) {
    SYNC_NOTES[((x.clamp(0.0, 1.0) * 11.0).round() as usize).min(11)]
}

// ---------------------------------------------------------------------------
// What A to D mean for each module. All take 0..1 (the knob's percent / 100).

/// Grain size in milliseconds (20 ms .. 600 ms).
pub fn grain_size_ms(a: f32) -> f32 {
    20.0 * 30f32.powf(a)
}
/// How many grains overlap (1 .. 16).
pub fn grain_overlap(b: f32) -> f32 {
    1.0 + 15.0 * b
}

/// Smear: the diffusion length in ms (8 .. 120 ms).
pub fn smear_blur_ms(a: f32) -> f32 {
    8.0 * 15f32.powf(a)
}
/// Smear: the fog's decay time in seconds (0.4 .. 20 s).
pub fn smear_fog_s(b: f32) -> f32 {
    0.4 * 50f32.powf(b)
}
/// Smear: the fog's tone, a low-pass in Hz (600 Hz .. 15 kHz).
pub fn smear_tone_hz(c: f32) -> f32 {
    600.0 * 25f32.powf(c)
}

/// Abyss Pitch: the transposition steps in semitones.
pub const PITCH_STEPS: [f32; 10] = [-24.0, -19.0, -17.0, -12.0, -7.0, -5.0, 0.0, 5.0, 7.0, 12.0];
pub fn abyss_semitones(a: f32) -> f32 {
    PITCH_STEPS[((a * 9.0).round() as usize).min(9)]
}

/// Metal: the root in Hz (30 Hz .. 810 Hz).
pub fn metal_root_hz(a: f32) -> f32 {
    30.0 * 27f32.powf(a)
}
/// Metal: the decay (T60) in seconds (0.2 .. 25 s).
pub fn metal_decay_s(b: f32) -> f32 {
    0.2 * 125f32.powf(b)
}
pub const METAL_BODIES: [&str; 4] = ["PIPE", "CHAIN", "BELL", "TANK"];
pub fn metal_body(c: f32) -> &'static str {
    METAL_BODIES[((c * 3.0).round() as usize).min(3)]
}

/// Catacomb: the decay (T60) in seconds (0.3 .. 12 s).
pub fn catacomb_decay_s(b: f32) -> f32 {
    0.3 * 40f32.powf(b)
}
/// Catacomb: the pre-delay for Distance, in ms (0 .. 180 ms).
pub fn catacomb_predelay_ms(d: f32) -> f32 {
    180.0 * d * d
}
/// The name of the space a size and material make.
pub fn catacomb_space(a: f32, c: f32) -> &'static str {
    let k = ((a * 4.0) as usize).min(3);
    if c < 0.5 {
        ["CRYPT", "CATACOMB", "TUNNEL", "CISTERN"][k]
    } else {
        ["BOILER", "BUNKER", "PIPELINE", "WATER TOWER"][k]
    }
}

/// Rust: fuzz gain in dB (0 .. 40 dB).
pub fn rust_fuzz_db(a: f32) -> f32 {
    40.0 * a
}
/// Rust: bit depth (Off at 0, then 16 down to 2 bits).
pub fn rust_bits(c: f32) -> Option<f32> {
    (c > 0.0).then_some(16.0 - 14.0 * c)
}
/// Rust: the reduced sample rate (Off at 0, then 20 kHz down to 400 Hz).
pub fn rust_rate_hz(d: f32) -> Option<f32> {
    (d > 0.0).then(|| 20000.0 * (400.0f32 / 20000.0).powf(d))
}

pub const VOWELS: [&str; 5] = ["U", "O", "A", "E", "I"];
/// Ritual Voice: LFO rate in Hz (0.02 .. 6 Hz).
pub fn voice_rate_hz(b: f32) -> f32 {
    0.02 * 300f32.powf(b)
}

/// Reverse Swell: chunk length in ms (80 ms .. 2 s).
pub fn reverse_len_ms(a: f32) -> f32 {
    80.0 * 25f32.powf(a)
}
/// Reverse Swell: feedback gain (0 .. 0.9).
pub fn reverse_feedback(b: f32) -> f32 {
    0.9 * b
}

/// Tremor: throb rate in Hz (0.1 .. 12 Hz).
pub fn tremor_rate_hz(a: f32) -> f32 {
    0.1 * 120f32.powf(a)
}

/// The names of A, B, C and D for a module.
pub fn knob_names(module: usize) -> [&'static str; 4] {
    match module {
        GRAIN => ["SIZE", "DENSITY", "SCATTER", "FREEZE"],
        SMEAR => ["BLUR", "FOG", "TONE", "DRIFT"],
        ABYSS => ["PITCH", "FORMANT", "ABYSS", "GROWL"],
        METAL => ["ROOT", "DECAY", "BODY", "TONE"],
        CATACOMB => ["SIZE", "DECAY", "MATERIAL", "DISTANCE"],
        RUST => ["FUZZ", "STARVE", "BITS", "RATE"],
        VOICE => ["VOWEL", "RATE", "DEPTH", "THROAT"],
        REVERSE => ["LENGTH", "REPEATS", "SWELL", "DECAY"],
        STATIC => ["WIND", "CRACKLE", "RADIO", "FOLLOW"],
        TREMOR => ["RATE", "DEPTH", "SUB", "RUMBLE"],
        SPECTRAL => ["FREEZE", "BLUR", "SCATTER", "TONE"],
        _ => ["A", "B", "C", "D"],
    }
}

/// One line about each module, for the slot display.
pub fn module_blurb(module: usize) -> [&'static str; 2] {
    match module {
        GRAIN => [
            "A cloud of grains from the last",
            "seconds; freeze holds it forever",
        ],
        SMEAR => ["Dispersion and dense diffusion", "turn any sound into fog"],
        ABYSS => [
            "Pitch down to the abyss, with",
            "formants kept or dragged down",
        ],
        METAL => ["Tuned pipes, chains, bells and", "tanks rung by the input"],
        CATACOMB => ["Stone and iron spaces from a", "crypt to a water tower"],
        RUST => [
            "Fuzz, a starved transistor,",
            "bit crushing and rate reduction",
        ],
        VOICE => ["A vowel filter that makes", "anything chant"],
        REVERSE => ["Backwards swells with tape", "dropouts in the repeats"],
        STATIC => ["Wind, crackle, mains hum and", "a distant radio"],
        TREMOR => [
            "A slow throb with a sub octave",
            "and rumble that follow the input",
        ],
        SPECTRAL => [
            "The spectrum held, smeared and",
            "blurred into an endless drone",
        ],
        _ => ["Empty slot: the sound", "passes untouched"],
    }
}

fn pct(x: f32) -> String {
    format!("{:.0}%", x * 100.0)
}

fn ms(v: f32) -> String {
    if v >= 1000.0 {
        format!("{:.1}S", v / 1000.0)
    } else {
        format!("{v:.0}MS")
    }
}

fn hz(v: f32) -> String {
    if v >= 1000.0 {
        format!("{:.1}K", v / 1000.0)
    } else if v >= 10.0 {
        format!("{v:.0}HZ")
    } else {
        format!("{v:.2}HZ")
    }
}

/// The note name nearest to a frequency ("A1").
pub fn note_name(f: f32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let n = (12.0 * (f / 440.0).log2() + 69.0).round() as i32;
    let n = n.clamp(0, 127);
    format!("{}{}", NAMES[(n % 12) as usize], n / 12 - 1)
}

/// What knob `j` (0 = A .. 3 = D) of `module` means at value `x` (0..1).
pub fn knob_text(module: usize, j: usize, x: f32) -> String {
    knob_text_synced(module, j, x, false)
}

/// As `knob_text`, with Tempo Sync on or off (rates read as note values).
pub fn knob_text_synced(module: usize, j: usize, x: f32, sync: bool) -> String {
    let x = x.clamp(0.0, 1.0);
    match (module, j) {
        (VOICE, 1) | (TREMOR, 0) if sync => sync_note(x).0.into(),
        (GRAIN, 0) => ms(grain_size_ms(x)),
        (GRAIN, 1) => format!("{:.0}X", grain_overlap(x)),
        (GRAIN, 3) if x >= 0.999 => "FROZEN".into(),
        (SMEAR, 0) => ms(smear_blur_ms(x)),
        (SMEAR, 1) => format!("{:.1}S", smear_fog_s(x)),
        (SMEAR, 2) => hz(smear_tone_hz(x)),
        (ABYSS, 0) => format!("{:+.0}ST", abyss_semitones(x)),
        (METAL, 0) => note_name(metal_root_hz(x)),
        (METAL, 1) => format!("{:.1}S", metal_decay_s(x)),
        (METAL, 2) => metal_body(x).into(),
        (CATACOMB, 0) => catacomb_space(x, 0.0).into(),
        (CATACOMB, 1) => format!("{:.1}S", catacomb_decay_s(x)),
        (CATACOMB, 2) => if x < 0.5 { "STONE" } else { "IRON" }.into(),
        (CATACOMB, 3) => ms(catacomb_predelay_ms(x)),
        (RUST, 0) => format!("{:.0}DB", rust_fuzz_db(x)),
        (RUST, 2) => rust_bits(x)
            .map(|b| format!("{b:.0}BIT"))
            .unwrap_or_else(|| "OFF".into()),
        (RUST, 3) => rust_rate_hz(x).map(hz).unwrap_or_else(|| "OFF".into()),
        (VOICE, 0) => VOWELS[((x * 4.0).round() as usize).min(4)].into(),
        (VOICE, 1) => hz(voice_rate_hz(x)),
        (REVERSE, 0) => ms(reverse_len_ms(x)),
        (STATIC, 2) => {
            if x <= 0.0 {
                "OFF".into()
            } else if x < 0.5 {
                "HUM".into()
            } else {
                "RADIO".into()
            }
        }
        (STATIC, 3) => {
            if x <= 0.0 {
                "ALWAYS".into()
            } else {
                pct(x)
            }
        }
        (TREMOR, 0) => hz(tremor_rate_hz(x)),
        (SPECTRAL, 0) if x >= 0.995 => "FROZEN".into(),
        (SPECTRAL, 3) => format!("{:+.1}DB/OCT", (x - 0.5) * 6.0),
        _ => pct(x),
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
