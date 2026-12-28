//! NIRURIG's parameters. The order is the id in every format: append only.
//!
//! The rig is a fixed chain of blocks: INPUT, four PEDAL slots before the
//! amp, the AMP, two LOOP slots, the CAB with two mics, the POST effects
//! (modulation, delay, reverb), the ROOM and the OUTPUT. A pedal slot has a
//! type, an on switch and four knobs whose meaning follows the type (the
//! editor names them; hosts see "Pedal 1 A" and so on).
use niruaudio::param::{ParamInfo, Unit};

// ---- Input ---------------------------------------------------------------
pub const INPUT: usize = 0;
pub const GATE: usize = 1;
pub const TUNER: usize = 2;

// ---- Pedals before the amp (4 slots of 6) ---------------------------------
pub const PRE0: usize = 3;
pub const SLOT_LEN: usize = 6;
pub const PRE_SLOTS: usize = 4;
/// Offsets inside a slot.
pub const S_TYPE: usize = 0;
pub const S_ON: usize = 1;
pub const S_A: usize = 2;
pub const S_B: usize = 3;
pub const S_C: usize = 4;
pub const S_D: usize = 5;

// ---- FX loop (2 slots of 6) -------------------------------------------------
pub const LOOP0: usize = PRE0 + PRE_SLOTS * SLOT_LEN; // 27
pub const LOOP_SLOTS: usize = 2;

// ---- Amp ----------------------------------------------------------------------
pub const AMP: usize = LOOP0 + LOOP_SLOTS * SLOT_LEN; // 39
pub const CHANNEL: usize = AMP + 1;
pub const GAIN: usize = AMP + 2;
pub const BASS: usize = AMP + 3;
pub const MID: usize = AMP + 4;
pub const TREBLE: usize = AMP + 5;
pub const PRESENCE: usize = AMP + 6;
pub const DEPTH: usize = AMP + 7;
pub const MASTER: usize = AMP + 8;
pub const SAG: usize = AMP + 9;
pub const BRIGHT: usize = AMP + 10;
pub const TUBES: usize = AMP + 11;
pub const AMP_LEVEL: usize = AMP + 12;
pub const QUALITY: usize = AMP + 13;

// ---- Cab and mics ------------------------------------------------------------------
pub const CAB: usize = AMP + 14; // 53
pub const MIC_A: usize = CAB + 1;
pub const MIC_A_POS: usize = CAB + 2;
pub const MIC_A_DIST: usize = CAB + 3;
pub const MIC_A_AXIS: usize = CAB + 4;
pub const MIC_B: usize = CAB + 5;
pub const MIC_B_POS: usize = CAB + 6;
pub const MIC_B_DIST: usize = CAB + 7;
pub const MIC_B_AXIS: usize = CAB + 8;
pub const MIC_BLEND: usize = CAB + 9;
pub const CAB_LOW: usize = CAB + 10;
pub const CAB_HIGH: usize = CAB + 11;

// ---- Dual ------------------------------------------------------------------------------
pub const DUAL: usize = CAB + 12; // 65
pub const AMP_B: usize = DUAL + 1;
pub const CAB_B: usize = DUAL + 2;
pub const GAIN_B: usize = DUAL + 3;

// ---- Post ------------------------------------------------------------------------------
pub const MOD_ON: usize = DUAL + 4; // 69
pub const MOD_MODE: usize = MOD_ON + 1;
pub const MOD_RATE: usize = MOD_ON + 2;
pub const MOD_DEPTH: usize = MOD_ON + 3;
pub const MOD_MIX: usize = MOD_ON + 4;
pub const DLY_ON: usize = MOD_ON + 5; // 74
pub const DLY_MODE: usize = DLY_ON + 1;
pub const DLY_TIME: usize = DLY_ON + 2;
pub const DLY_SYNC: usize = DLY_ON + 3;
pub const DLY_FB: usize = DLY_ON + 4;
pub const DLY_MIX: usize = DLY_ON + 5;
pub const REV_ON: usize = DLY_ON + 6; // 80
pub const REV_SPACE: usize = REV_ON + 1;
pub const REV_DECAY: usize = REV_ON + 2;
pub const REV_SHIMMER: usize = REV_ON + 3;
pub const REV_FREEZE: usize = REV_ON + 4;
pub const REV_MIX: usize = REV_ON + 5;

// ---- Output --------------------------------------------------------------------------
pub const ROOM: usize = REV_ON + 6; // 86
pub const TONE: usize = ROOM + 1;
pub const FX_MIX: usize = ROOM + 2;
pub const OUTPUT: usize = ROOM + 3;
pub const WIDTH: usize = ROOM + 4;

// ---- Appended in 1.1 --------------------------------------------------------------------
/// The post delay's character: Age for Tape, Multi, BBD, Digital and
/// Reverse (the old fixed 20 % is the default), Diffuse for Ambient, Duck
/// for Modern.
pub const DLY_CHAR: usize = WIDTH + 1; // 91
/// The post delay's stereo: Mono, Stereo (the old fixed one), Ping-pong, Wide.
pub const DLY_STEREO: usize = WIDTH + 2;
/// The post delay's range switch: Time x5 (up to 10 s), synced times up
/// to 10 s. Off is the 1.0 range (Delay Time keeps its 20 ms to 2 s, so
/// saved automation of it keeps its meaning in every host).
pub const DLY_LONG: usize = WIDTH + 3;

// ---- Appended in 1.3 --------------------------------------------------------------------
/// Tempo sync per pedal slot (`p1_sync` .. `p4_sync`, `l1_sync`,
/// `l2_sync`): a note value from `DLY_SYNCS` for the time of a delay
/// pedal or the rate of LATTICE and the loop's modulation pedals. Off (the
/// default) plays the knob, as before.
pub const SYNC0: usize = DLY_LONG + 1; // 94

pub const COUNT: usize = SYNC0 + SLOTS; // 100

/// The tempo sync parameter of slot `s`.
pub const fn slot_sync(s: usize) -> usize {
    SYNC0 + s
}

/// Whether a pedal of `kind` follows its slot's tempo sync (on its first
/// knob: a delay's TIME, a modulation's RATE).
pub fn syncs(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::TapeDelay
            | Kind::DigitalDelay
            | Kind::AmbientDelay
            | Kind::ModernDelay
            | Kind::StepFilter
            | Kind::Chorus
            | Kind::Flanger
            | Kind::Phaser
            | Kind::Tremolo
    )
}

/// A `DLY_SYNCS` entry's length in quarter notes (0 for Off).
pub fn sync_beats(i: usize) -> f64 {
    use niruaudio::engines::echo::params::SYNC_BEATS;
    SYNC_BEATS[i.min(SYNC_BEATS.len() - 1)]
}

/// The note value slot `s` is synced to (an index in `DLY_SYNCS`, 0 off).
pub fn slot_sync_index(values: &[f32], s: usize) -> usize {
    values
        .get(slot_sync(s))
        .map(|v| (v.max(0.0) as usize).min(DLY_SYNCS.len() - 1))
        .unwrap_or(0)
}

/// The first parameter of pedal slot `s` (0..3 before the amp, 4..5 the loop).
pub const fn slot_base(s: usize) -> usize {
    if s < PRE_SLOTS {
        PRE0 + s * SLOT_LEN
    } else {
        LOOP0 + (s - PRE_SLOTS) * SLOT_LEN
    }
}
pub const SLOTS: usize = PRE_SLOTS + LOOP_SLOTS;

// ---- Pedal kinds ----------------------------------------------------------------------
/// Every pedal the rig has. A slot's type list maps into these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Empty,
    Overdrive,
    Distortion,
    Fuzz,
    Chainsaw,
    DoomFuzz,
    Octave,
    Boost,
    Compressor,
    Swell,
    Freeze,
    Chorus,
    Flanger,
    Phaser,
    Tremolo,
    // Appended in 1.1: the time pedals (`timefx.rs`).
    TapeDelay,
    DigitalDelay,
    AmbientDelay,
    ModernDelay,
    Spring,
    DarkPlate,
    Cloud,
    ReverseVerb,
    // Appended in 1.2: a NAM capture in a slot and the synth pedals.
    NamPedal,
    EnvFilter,
    StepFilter,
    RingMod,
    SquareSynth,
    // Appended in 1.3: the convolution reverb (`irverb.rs`).
    IrVerb,
    // Appended in 1.4: the wah (`pedals.rs`), for an expression pedal.
    Wah,
}

pub struct KindInfo {
    pub kind: Kind,
    /// The pedal's own name.
    pub name: &'static str,
    /// What it is.
    pub what: &'static str,
    /// The four knobs.
    pub knobs: [&'static str; 4],
    /// Hover help.
    pub help: &'static str,
    /// The enclosure colour (sRGB).
    pub color: (u8, u8, u8),
}

pub const KINDS: &[KindInfo] = &[
    KindInfo {
        kind: Kind::Empty,
        name: "EMPTY",
        what: "",
        knobs: ["", "", "", ""],
        help: "An empty slot: click to choose a pedal",
        color: (40, 40, 44),
    },
    KindInfo {
        kind: Kind::Overdrive,
        name: "EMBER",
        what: "OVERDRIVE",
        knobs: ["DRIVE", "TONE", "LEVEL", "TIGHT"],
        help: "A warm mid-hump overdrive, lows stay clean",
        color: (52, 120, 74),
    },
    KindInfo {
        kind: Kind::Distortion,
        name: "BLACK IRON",
        what: "DISTORTION",
        knobs: ["DIST", "FILTER", "LEVEL", "TIGHT"],
        help: "Op-amp distortion with hard diodes",
        color: (34, 34, 36),
    },
    KindInfo {
        kind: Kind::Fuzz,
        name: "GRAVE FUZZ",
        what: "FUZZ",
        knobs: ["FUZZ", "TONE", "LEVEL", "BIAS"],
        help: "Germanium-style fuzz; low bias sputters",
        color: (132, 40, 32),
    },
    KindInfo {
        kind: Kind::Chainsaw,
        name: "STOCKHOLM SAW",
        what: "CHAINSAW",
        knobs: ["DIST", "LOW", "HIGH", "LEVEL"],
        help: "The Swedish chainsaw: both EQ knobs up",
        color: (222, 104, 34),
    },
    KindInfo {
        kind: Kind::DoomFuzz,
        name: "MONOLITH",
        what: "DOOM FUZZ",
        knobs: ["SUSTAIN", "TONE", "LEVEL", "MIDS"],
        help: "Two-stage wall of fuzz with a mid scoop",
        color: (78, 70, 96),
    },
    KindInfo {
        kind: Kind::Octave,
        name: "TWIN MOON",
        what: "OCTAVE",
        knobs: ["SUB", "UP", "DRY", "TONE"],
        help: "An octave below and a ringing octave above",
        color: (40, 62, 110),
    },
    KindInfo {
        kind: Kind::Boost,
        name: "TORCH",
        what: "BOOST / EQ",
        knobs: ["BOOST", "BASS", "TREBLE", "MID"],
        help: "Clean boost with a three-band EQ",
        color: (176, 150, 70),
    },
    KindInfo {
        kind: Kind::Compressor,
        name: "VISE",
        what: "COMPRESSOR",
        knobs: ["SQUEEZE", "ATTACK", "LEVEL", "BLEND"],
        help: "Even sustain; Blend keeps the pick attack",
        color: (60, 110, 128),
    },
    KindInfo {
        kind: Kind::Swell,
        name: "TIDE",
        what: "VOLUME SWELL",
        knobs: ["RISE", "SENSE", "LEVEL", "RELEASE"],
        help: "Fades each note in: violin-like swells",
        color: (70, 96, 120),
    },
    KindInfo {
        kind: Kind::Freeze,
        name: "PERMAFROST",
        what: "FREEZE",
        knobs: ["LEVEL", "SENSE", "FADE", "DRY"],
        help: "Holds a note forever; a new note takes over",
        color: (150, 190, 214),
    },
    KindInfo {
        kind: Kind::Chorus,
        name: "MIRAGE",
        what: "CHORUS",
        knobs: ["RATE", "DEPTH", "MIX", "TONE"],
        help: "Shimmering chorus, wide in stereo",
        color: (90, 150, 170),
    },
    KindInfo {
        kind: Kind::Flanger,
        name: "COMET",
        what: "FLANGER",
        knobs: ["RATE", "DEPTH", "MIX", "FEEDBACK"],
        help: "Jet flanger",
        color: (120, 92, 150),
    },
    KindInfo {
        kind: Kind::Phaser,
        name: "ECLIPSE",
        what: "PHASER",
        knobs: ["RATE", "DEPTH", "MIX", "FEEDBACK"],
        help: "A slow, deep phaser",
        color: (150, 80, 40),
    },
    KindInfo {
        kind: Kind::Tremolo,
        name: "LANTERN",
        what: "TREMOLO",
        knobs: ["RATE", "DEPTH", "MIX", "SHAPE"],
        help: "Pulsing tremolo",
        color: (110, 40, 52),
    },
    KindInfo {
        kind: Kind::TapeDelay,
        name: "FERRIC",
        what: "TAPE DELAY",
        knobs: ["TIME", "FDBK", "MIX", "AGE"],
        help: "Worn tape echo up to 10 s; Age darkens and wobbles",
        color: (112, 74, 44),
    },
    KindInfo {
        kind: Kind::DigitalDelay,
        name: "QUARTZ",
        what: "DIGITAL DELAY",
        knobs: ["TIME", "FDBK", "MIX", "TONE"],
        help: "Clean, exact repeats up to 10 s",
        color: (178, 184, 190),
    },
    KindInfo {
        kind: Kind::AmbientDelay,
        name: "AURORA",
        what: "AMBIENT DELAY",
        knobs: ["TIME", "FDBK", "MIX", "DIFFUSE"],
        help: "Repeats that smear into a cloud",
        color: (46, 104, 98),
    },
    KindInfo {
        kind: Kind::ModernDelay,
        name: "ORBIT",
        what: "MODERN DELAY",
        knobs: ["TIME", "FDBK", "MIX", "DUCK"],
        help: "Filtered repeats that duck while you play",
        color: (58, 62, 120),
    },
    KindInfo {
        kind: Kind::Spring,
        name: "COIL",
        what: "SPRING REVERB",
        knobs: ["DWELL", "TONE", "MIX", "DRIP"],
        help: "A three spring tank: drip and boing",
        color: (140, 132, 112),
    },
    KindInfo {
        kind: Kind::DarkPlate,
        name: "OBSIDIAN",
        what: "DARK PLATE",
        knobs: ["DECAY", "DARK", "MIX", "PRE"],
        help: "A dense plate that darkens as it rings",
        color: (26, 26, 30),
    },
    KindInfo {
        kind: Kind::Cloud,
        name: "NEBULA",
        what: "CLOUD REVERB",
        knobs: ["DECAY", "TONE", "MIX", "BLOOM"],
        help: "A huge moving cloud up to 30 s; Bloom swells",
        color: (92, 64, 128),
    },
    KindInfo {
        kind: Kind::ReverseVerb,
        name: "WRAITH",
        what: "REVERSE REVERB",
        knobs: ["LENGTH", "TONE", "MIX", "DENSITY"],
        help: "Reverb played backwards: rising ghosts",
        color: (120, 128, 138),
    },
    KindInfo {
        kind: Kind::NamPedal,
        name: "RELIC",
        what: "NAM PEDAL",
        knobs: ["INPUT", "TONE", "LEVEL", "MIX"],
        help: "A NAM capture of a real pedal from a pack; click the capture to change it",
        color: (96, 84, 62),
    },
    KindInfo {
        kind: Kind::EnvFilter,
        name: "SPECTER",
        what: "ENVELOPE FILTER",
        knobs: ["FREQ", "RESO", "SENSE", "DECAY"],
        help: "A resonant synth filter your picking opens (right of noon) or closes (left)",
        color: (54, 128, 112),
    },
    KindInfo {
        kind: Kind::StepFilter,
        name: "LATTICE",
        what: "STEP FILTER",
        knobs: ["RATE", "DEPTH", "RESO", "SHAPE"],
        help: "A resonant filter moved by an LFO, gliding random steps or sample and hold",
        color: (164, 70, 120),
    },
    KindInfo {
        kind: Kind::RingMod,
        name: "HALO",
        what: "RING MOD",
        knobs: ["FREQ", "DRIFT", "MIX", "TONE"],
        help: "A ring modulator: bells, metal and broken radio; Drift wanders the carrier",
        color: (190, 160, 60),
    },
    KindInfo {
        kind: Kind::SquareSynth,
        name: "PULSAR",
        what: "SQUARE SYNTH",
        knobs: ["SUB", "FILTER", "ENV", "LEVEL"],
        help: "Your notes as a square wave synth with a sub octave and an envelope filter",
        color: (44, 76, 150),
    },
    KindInfo {
        kind: Kind::IrVerb,
        name: "GROTTO",
        what: "IR REVERB",
        knobs: ["LENGTH", "TONE", "MIX", "PRE"],
        help: "A convolution reverb playing a pack IR (up to 30 s); click the IR to change it",
        color: (70, 82, 78),
    },
    KindInfo {
        kind: Kind::Wah,
        name: "HOWL",
        what: "WAH",
        knobs: ["PEDAL", "Q", "LEVEL", "LOWS"],
        help:
            "A wah: PEDAL sweeps 350 Hz to 2.2 kHz; map an expression pedal to it (MIDI page: WAH)",
        color: (40, 40, 40),
    },
];

pub fn kind_info(k: Kind) -> &'static KindInfo {
    KINDS.iter().find(|i| i.kind == k).unwrap_or(&KINDS[0])
}

/// The types a slot before the amp offers (index = the slot's Type value).
pub const PRE_KINDS: &[Kind] = &[
    Kind::Empty,
    Kind::Overdrive,
    Kind::Distortion,
    Kind::Fuzz,
    Kind::Chainsaw,
    Kind::DoomFuzz,
    Kind::Octave,
    Kind::Boost,
    Kind::Compressor,
    Kind::Swell,
    Kind::Freeze,
    Kind::TapeDelay,
    Kind::DigitalDelay,
    Kind::AmbientDelay,
    Kind::ModernDelay,
    Kind::Spring,
    Kind::DarkPlate,
    Kind::Cloud,
    Kind::ReverseVerb,
    Kind::NamPedal,
    Kind::EnvFilter,
    Kind::StepFilter,
    Kind::RingMod,
    Kind::SquareSynth,
    Kind::IrVerb,
    Kind::Wah,
];
pub const PRE_NAMES: &[&str] = &[
    "Empty",
    "Ember (overdrive)",
    "Black Iron (distortion)",
    "Grave Fuzz (fuzz)",
    "Stockholm Saw (chainsaw)",
    "Monolith (doom fuzz)",
    "Twin Moon (octave)",
    "Torch (boost)",
    "Vise (compressor)",
    "Tide (swell)",
    "Permafrost (freeze)",
    "Ferric (tape delay)",
    "Quartz (digital delay)",
    "Aurora (ambient delay)",
    "Orbit (modern delay)",
    "Coil (spring reverb)",
    "Obsidian (dark plate)",
    "Nebula (cloud reverb)",
    "Wraith (reverse reverb)",
    "Relic (NAM pedal)",
    "Specter (envelope filter)",
    "Lattice (step filter)",
    "Halo (ring mod)",
    "Pulsar (square synth)",
    "Grotto (IR reverb)",
    "Howl (wah)",
];
/// The types a loop slot offers.
pub const LOOP_KINDS: &[Kind] = &[
    Kind::Empty,
    Kind::Chorus,
    Kind::Flanger,
    Kind::Phaser,
    Kind::Tremolo,
    Kind::Boost,
    Kind::Compressor,
    Kind::Swell,
    Kind::Freeze,
    Kind::TapeDelay,
    Kind::DigitalDelay,
    Kind::AmbientDelay,
    Kind::ModernDelay,
    Kind::Spring,
    Kind::DarkPlate,
    Kind::Cloud,
    Kind::ReverseVerb,
    Kind::NamPedal,
    Kind::EnvFilter,
    Kind::StepFilter,
    Kind::RingMod,
    Kind::SquareSynth,
    Kind::IrVerb,
    Kind::Wah,
];
pub const LOOP_NAMES: &[&str] = &[
    "Empty",
    "Mirage (chorus)",
    "Comet (flanger)",
    "Eclipse (phaser)",
    "Lantern (tremolo)",
    "Torch (boost)",
    "Vise (compressor)",
    "Tide (swell)",
    "Permafrost (freeze)",
    "Ferric (tape delay)",
    "Quartz (digital delay)",
    "Aurora (ambient delay)",
    "Orbit (modern delay)",
    "Coil (spring reverb)",
    "Obsidian (dark plate)",
    "Nebula (cloud reverb)",
    "Wraith (reverse reverb)",
    "Relic (NAM pedal)",
    "Specter (envelope filter)",
    "Lattice (step filter)",
    "Halo (ring mod)",
    "Pulsar (square synth)",
    "Grotto (IR reverb)",
    "Howl (wah)",
];

pub fn slot_kinds(s: usize) -> &'static [Kind] {
    if s < PRE_SLOTS {
        PRE_KINDS
    } else {
        LOOP_KINDS
    }
}

pub fn slot_kind(values: &[f32], s: usize) -> Kind {
    let list = slot_kinds(s);
    list[(values[slot_base(s) + S_TYPE].max(0.0) as usize).min(list.len() - 1)]
}

// ---- Amps, cabs, mics -------------------------------------------------------------------
/// The built-in amps, then the two special entries.
pub const AMPS: &[&str] = &[
    "Thames",
    "Canyon",
    "Fjord",
    "Silverline",
    "Chime",
    "Crypt",
    "Leviathan",
    "NAM Capture",
    "Pack Amp",
];
/// Amps renamed since: (old name, index), still read from presets and
/// saved projects (THAMES was ALBION in NIRURIG 1.0; that name is NIRUDAW's
/// console model).
pub const AMP_ALIASES: &[(&str, usize)] = &[("Albion", 0)];
pub const BUILTIN_AMPS: usize = 7;
pub const AMP_NAM: usize = 7;
pub const AMP_PACK: usize = 8;
pub const CHANNELS: &[&str] = &["I", "II", "III", "IV"];
pub const TUBE_NAMES: &[&str] = &["Voicing", "6L6", "EL34", "Both"];
pub const QUALITIES: &[&str] = &["2x", "4x"];

pub const CABS: &[&str] = &[
    "British 4x12",
    "American 4x12",
    "Open 2x12",
    "Combo 1x12",
    "Bass 1x15",
    "Bass 8x10",
    "Tiny Radio",
    "User IR",
    "Off",
    "Pack Cab",
];
pub const BUILTIN_CABS: usize = 7;
pub const CAB_USER: usize = 7;
pub const CAB_OFF: usize = 8;
pub const CAB_PACK: usize = 9;
pub const MICS: &[&str] = &["Dynamic D7", "Ribbon R2", "Condenser C4"];

pub const MOD_MODES: &[&str] = &[
    "Chorus", "Ensemble", "Flanger", "Phaser", "Vibrato", "Tremolo", "Rotary",
];
/// The post delay's types: the first five are NIRUDELAY's echo engine,
/// Ambient and Modern (1.1) the rig's own delay engine (`delays.rs`).
pub const DLY_MODES: &[&str] = &[
    "Tape", "Multi", "BBD", "Digital", "Reverse", "Ambient", "Modern",
];
/// DLY_MODES below this run on the echo engine.
pub const DLY_ECHO_MODES: usize = 5;
pub const DLY_AMBIENT: usize = 5;
pub const DLY_MODERN: usize = 6;
pub const DLY_STEREOS: &[&str] = &["Mono", "Stereo", "Ping-pong", "Wide"];
pub const DLY_SYNCS: &[&str] = &[
    "Off", "1/1", "1/2", "1/2 D", "1/2 T", "1/4", "1/4 D", "1/4 T", "1/8", "1/8 D", "1/8 T",
    "1/16", "1/16 D", "1/16 T",
];
pub const REV_SPACES: &[&str] = &[
    "Room",
    "Chamber",
    "Plate",
    "Hall",
    "Cathedral",
    "Cave",
    "Abyss",
    "IR",
];
/// The reverb space (1.3) that plays a pack IR (`rev_ir`) instead of the
/// reverb engine.
pub const REV_IR: usize = 7;
pub const SHIMMERS: &[&str] = &["Off", "-1 Oct", "+1 Oct", "+5th"];

// ---- Strings saved with the project -------------------------------------------------
/// The NAM capture file for the NAM Capture amp.
pub const STR_NAM: usize = 0;
/// The user impulse response for the User IR cab.
pub const STR_IR: usize = 1;
/// The pack amp ("pack/amp id") for Pack Amp.
pub const STR_PACK_AMP: usize = 2;
/// The pack cab ("pack/cab id") for Pack Cab.
pub const STR_PACK_CAB: usize = 3;
/// Appended in 1.2: the capture of a NAM pedal (RELIC) in slot `s` is
/// `STR_SLOT_NAM0 + s` (`p1_nam` .. `p4_nam`, `l1_nam`, `l2_nam`): a pack
/// capture "pack/stem" (`<pack>/nam/<stem>.nam`) or a `.nam` file.
pub const STR_SLOT_NAM0: usize = 4;
/// A pack capture ("pack/stem", `<pack>/nam/<stem>.nam`) for the NAM
/// Capture amp. When set it plays instead of the `nam` file.
pub const STR_PACK_NAM: usize = 10;
/// A pack impulse response ("pack/stem", `<pack>/irs/<stem>.wav`) for the
/// User IR cab. When set it plays instead of the `ir` file.
pub const STR_PACK_IR: usize = 11;
/// Appended in 1.3: the IR of a GROTTO pedal in slot `s` is
/// `STR_SLOT_IR0 + s` (`p1_ir` .. `p4_ir`, `l1_ir`, `l2_ir`): a pack IR
/// "pack/stem" (`<pack>/irs/<stem>.wav`) or a `.wav` file.
pub const STR_SLOT_IR0: usize = 12;
/// The post reverb's IR (space IR), the same kind of reference.
pub const STR_REV_IR: usize = 18;
/// Appended in 1.4: a name typed on the LIVE page (a bank, a set list, a
/// song), taken by the editor at once (not a preset's).
pub const STR_ENTRY: usize = 19;
/// Appended in nirux-audio 0.62.0 (the NIRUBASS sounds): the built-in amp
/// that stands in for the NAM Capture amp while its capture is missing or
/// does not load, by name, with its level in dB after it ("Leviathan -3.5"
/// for a bass preset). Empty (or a name that is not a built-in amp):
/// THAMES, as before.
pub const STR_STAND_IN: usize = 20;
pub const STRINGS: &[&str] = &[
    "nam",
    "ir",
    "pack_amp",
    "pack_cab",
    "p1_nam",
    "p2_nam",
    "p3_nam",
    "p4_nam",
    "l1_nam",
    "l2_nam",
    "pack_nam",
    "pack_ir",
    "p1_ir",
    "p2_ir",
    "p3_ir",
    "p4_ir",
    "l1_ir",
    "l2_ir",
    "rev_ir",
    "live_entry",
    "stand_in",
];
/// The text slots a preset carries (and clears when it has none).
pub const PRESET_STRINGS: &[usize] = &[
    STR_PACK_AMP,
    STR_PACK_CAB,
    STR_SLOT_NAM0,
    STR_SLOT_NAM0 + 1,
    STR_SLOT_NAM0 + 2,
    STR_SLOT_NAM0 + 3,
    STR_SLOT_NAM0 + 4,
    STR_SLOT_NAM0 + 5,
    STR_PACK_NAM,
    STR_PACK_IR,
    STR_SLOT_IR0,
    STR_SLOT_IR0 + 1,
    STR_SLOT_IR0 + 2,
    STR_SLOT_IR0 + 3,
    STR_SLOT_IR0 + 4,
    STR_SLOT_IR0 + 5,
    STR_REV_IR,
    STR_STAND_IN,
];

/// The text slot of slot `s`'s NAM pedal capture.
pub const fn slot_nam(s: usize) -> usize {
    STR_SLOT_NAM0 + s
}

/// The text slot of slot `s`'s GROTTO IR.
pub const fn slot_ir(s: usize) -> usize {
    STR_SLOT_IR0 + s
}

/// Whether text slot `i` names an impulse response (else a NAM capture).
pub fn string_is_ir(i: usize) -> bool {
    i == STR_IR || i == STR_PACK_IR || (STR_SLOT_IR0..=STR_REV_IR).contains(&i)
}

macro_rules! slot {
    ($t:literal, $on:literal, $a:literal, $b:literal, $c:literal, $d:literal,
     $tn:literal, $on_n:literal, $an:literal, $bn:literal, $cn:literal, $dn:literal, $names:expr) => {
        [
            ParamInfo::choice($t, $tn, "Type", $names, 0).help("The pedal in this slot"),
            ParamInfo::toggle($on, $on_n, "On", true).help("Bypass or play the pedal"),
            ParamInfo::float($a, $an, "A", 0.0, 100.0, 50.0, Unit::Percent)
                .help("The pedal's first knob"),
            ParamInfo::float($b, $bn, "B", 0.0, 100.0, 50.0, Unit::Percent)
                .help("The pedal's second knob"),
            ParamInfo::float($c, $cn, "C", 0.0, 100.0, 50.0, Unit::Percent)
                .help("The pedal's third knob"),
            ParamInfo::float($d, $dn, "D", 0.0, 100.0, 50.0, Unit::Percent)
                .help("The pedal's fourth knob"),
        ]
    };
}

const P1: [ParamInfo; 6] = slot!(
    "p1_type",
    "p1_on",
    "p1_a",
    "p1_b",
    "p1_c",
    "p1_d",
    "Pedal 1 Type",
    "Pedal 1 On",
    "Pedal 1 A",
    "Pedal 1 B",
    "Pedal 1 C",
    "Pedal 1 D",
    PRE_NAMES
);
const P2: [ParamInfo; 6] = slot!(
    "p2_type",
    "p2_on",
    "p2_a",
    "p2_b",
    "p2_c",
    "p2_d",
    "Pedal 2 Type",
    "Pedal 2 On",
    "Pedal 2 A",
    "Pedal 2 B",
    "Pedal 2 C",
    "Pedal 2 D",
    PRE_NAMES
);
const P3: [ParamInfo; 6] = slot!(
    "p3_type",
    "p3_on",
    "p3_a",
    "p3_b",
    "p3_c",
    "p3_d",
    "Pedal 3 Type",
    "Pedal 3 On",
    "Pedal 3 A",
    "Pedal 3 B",
    "Pedal 3 C",
    "Pedal 3 D",
    PRE_NAMES
);
const P4: [ParamInfo; 6] = slot!(
    "p4_type",
    "p4_on",
    "p4_a",
    "p4_b",
    "p4_c",
    "p4_d",
    "Pedal 4 Type",
    "Pedal 4 On",
    "Pedal 4 A",
    "Pedal 4 B",
    "Pedal 4 C",
    "Pedal 4 D",
    PRE_NAMES
);
const L1: [ParamInfo; 6] = slot!(
    "l1_type",
    "l1_on",
    "l1_a",
    "l1_b",
    "l1_c",
    "l1_d",
    "Loop 1 Type",
    "Loop 1 On",
    "Loop 1 A",
    "Loop 1 B",
    "Loop 1 C",
    "Loop 1 D",
    LOOP_NAMES
);
const L2: [ParamInfo; 6] = slot!(
    "l2_type",
    "l2_on",
    "l2_a",
    "l2_b",
    "l2_c",
    "l2_d",
    "Loop 2 Type",
    "Loop 2 On",
    "Loop 2 A",
    "Loop 2 B",
    "Loop 2 C",
    "Loop 2 D",
    LOOP_NAMES
);

const fn knob10(key: &'static str, name: &'static str, short: &'static str) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 10.0, 5.0, Unit::None)
}

pub static PARAMS: [ParamInfo; COUNT] = [
    ParamInfo::float("input", "Input", "Input", -24.0, 24.0, 0.0, Unit::Db)
        .help("Level into the rig"),
    ParamInfo::float("gate", "Gate", "Gate", -96.0, -20.0, -96.0, Unit::Db)
        .off_at_min()
        .help("Silences hum and noise between notes"),
    ParamInfo::toggle("tuner", "Tuner Mute", "Tune", false).help("Mutes the output while tuning"),
    P1[0],
    P1[1],
    P1[2],
    P1[3],
    P1[4],
    P1[5],
    P2[0],
    P2[1],
    P2[2],
    P2[3],
    P2[4],
    P2[5],
    P3[0],
    P3[1],
    P3[2],
    P3[3],
    P3[4],
    P3[5],
    P4[0],
    P4[1],
    P4[2],
    P4[3],
    P4[4],
    P4[5],
    L1[0],
    L1[1],
    L1[2],
    L1[3],
    L1[4],
    L1[5],
    L2[0],
    L2[1],
    L2[2],
    L2[3],
    L2[4],
    L2[5],
    ParamInfo::choice("amp", "Amp", "Amp", AMPS, 0)
        .aliases(AMP_ALIASES)
        .help("The amp: each has its own circuit"),
    ParamInfo::choice("channel", "Channel", "Channel", CHANNELS, 1)
        .help("The amp's channel, from clean to hottest"),
    knob10("gain", "Gain", "Gain").help("Preamp gain"),
    knob10("bass", "Bass", "Bass").help("The amp's tone stack"),
    knob10("mid", "Middle", "Mid").help("The amp's tone stack"),
    knob10("treble", "Treble", "Treble").help("The amp's tone stack"),
    knob10("presence", "Presence", "Presence").help("Upper bite from the power amp"),
    knob10("depth", "Depth", "Depth").help("Low resonance from the power amp"),
    knob10("master", "Master", "Master").help("Power amp drive: higher breaks up more"),
    ParamInfo::float("sag", "Sag", "Sag", 0.0, 100.0, 50.0, Unit::Percent)
        .help("How much the power supply sags on hard hits"),
    ParamInfo::toggle("bright", "Bright", "Bright", false).help("Adds sparkle at lower gain"),
    ParamInfo::choice("tubes", "Power Tubes", "Tubes", TUBE_NAMES, 0)
        .help("Power tubes: tighter 6L6, earlier EL34"),
    ParamInfo::float(
        "amp_level",
        "Amp Level",
        "AmpLvl",
        -18.0,
        18.0,
        0.0,
        Unit::Db,
    )
    .help("Level after the amp"),
    ParamInfo::choice("quality", "Quality", "Quality", QUALITIES, 1)
        .help("Oversampling of the amp and pedals"),
    ParamInfo::choice("cab", "Cab", "Cab", CABS, 0).help("The speaker cabinet"),
    ParamInfo::choice("mic_a", "Mic A", "Mic A", MICS, 0).help("The first mic"),
    ParamInfo::float(
        "mic_a_pos",
        "Mic A Position",
        "A Pos",
        0.0,
        100.0,
        30.0,
        Unit::Percent,
    )
    .help("From the centre of the cone to its edge"),
    ParamInfo::float(
        "mic_a_dist",
        "Mic A Distance",
        "A Dist",
        0.0,
        60.0,
        2.0,
        Unit::None,
    )
    .skewed(0.5)
    .help("Centimetres from the grille"),
    ParamInfo::float(
        "mic_a_axis",
        "Mic A Off Axis",
        "A Axis",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Angled away: darker and smoother"),
    ParamInfo::choice("mic_b", "Mic B", "Mic B", MICS, 1).help("The second mic"),
    ParamInfo::float(
        "mic_b_pos",
        "Mic B Position",
        "B Pos",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("From the centre of the cone to its edge"),
    ParamInfo::float(
        "mic_b_dist",
        "Mic B Distance",
        "B Dist",
        0.0,
        60.0,
        8.0,
        Unit::None,
    )
    .skewed(0.5)
    .help("Centimetres from the grille"),
    ParamInfo::float(
        "mic_b_axis",
        "Mic B Off Axis",
        "B Axis",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Angled away: darker and smoother"),
    ParamInfo::float(
        "mic_blend",
        "Mic Blend",
        "Blend",
        0.0,
        100.0,
        0.0,
        Unit::Percent,
    )
    .help("Mic A only at 0, both at 50, mic B at 100"),
    ParamInfo::float(
        "cab_low",
        "Cab Low Cut",
        "LowCut",
        20.0,
        300.0,
        20.0,
        Unit::Hz,
    )
    .skewed(0.5)
    .off_at_min()
    .help("Removes boom below this"),
    ParamInfo::float(
        "cab_high",
        "Cab High Cut",
        "HighCut",
        2000.0,
        20000.0,
        20000.0,
        Unit::Hz,
    )
    .skewed(0.4)
    .off_at_max()
    .help("Removes fizz above this"),
    ParamInfo::toggle("dual", "Dual", "Dual", false)
        .help("Two amps and cabs, left and right, from one take"),
    ParamInfo::choice("amp_b", "Amp B", "Amp B", AMPS, 1)
        .aliases(AMP_ALIASES)
        .help("The right side's amp"),
    ParamInfo::choice("cab_b", "Cab B", "Cab B", CABS, 1).help("The right side's cab"),
    ParamInfo::float("gain_b", "Gain B", "Gain B", -5.0, 5.0, 0.0, Unit::Signed)
        .help("Amp B's gain against amp A's"),
    ParamInfo::toggle("mod_on", "Mod On", "Mod", false).help("The modulation after the cab"),
    ParamInfo::choice("mod_mode", "Mod Type", "ModType", MOD_MODES, 0).help("Chorus and friends"),
    ParamInfo::float("mod_rate", "Mod Rate", "Rate", 0.01, 10.0, 0.6, Unit::Hz)
        .skewed(0.3)
        .help("Speed of the sweep"),
    ParamInfo::float(
        "mod_depth",
        "Mod Depth",
        "Depth",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("How far it sweeps"),
    ParamInfo::float(
        "mod_mix",
        "Mod Mix",
        "ModMix",
        0.0,
        100.0,
        50.0,
        Unit::Percent,
    )
    .help("Blend of dry and effect"),
    ParamInfo::toggle("dly_on", "Delay On", "Delay", false).help("The delay after the cab"),
    ParamInfo::choice("dly_mode", "Delay Type", "DlyType", DLY_MODES, 0).help("Tape to reverse"),
    ParamInfo::float(
        "dly_time",
        "Delay Time",
        "Time",
        20.0,
        2000.0,
        380.0,
        Unit::Ms,
    )
    .skewed(0.5)
    .help("Time between echoes"),
    ParamInfo::choice("dly_sync", "Delay Sync", "Sync", DLY_SYNCS, 0)
        .help("Time in note values at the song's tempo"),
    ParamInfo::float(
        "dly_fb",
        "Delay Feedback",
        "Fdbk",
        0.0,
        100.0,
        35.0,
        Unit::Percent,
    )
    .help("How many repeats"),
    ParamInfo::float(
        "dly_mix",
        "Delay Mix",
        "DlyMix",
        0.0,
        100.0,
        25.0,
        Unit::Percent,
    )
    .help("Level of the echoes"),
    ParamInfo::toggle("rev_on", "Reverb On", "Reverb", false).help("The reverb after the cab"),
    ParamInfo::choice("rev_space", "Reverb Space", "Space", REV_SPACES, 3)
        .help("Room to abyss, or IR: a pack impulse response"),
    ParamInfo::float(
        "rev_decay",
        "Reverb Decay",
        "Decay",
        200.0,
        30000.0,
        2500.0,
        Unit::Ms,
    )
    .skewed(0.3)
    .help("How long it rings"),
    ParamInfo::choice("rev_shimmer", "Shimmer", "Shimmer", SHIMMERS, 0)
        .help("Pitch shifted tails: +1 Oct is shimmer"),
    ParamInfo::toggle("rev_freeze", "Reverb Freeze", "Freeze", false)
        .help("Holds the reverb forever"),
    ParamInfo::float(
        "rev_mix",
        "Reverb Mix",
        "RevMix",
        0.0,
        100.0,
        25.0,
        Unit::Percent,
    )
    .help("Level of the reverb"),
    ParamInfo::float("room", "Room", "Room", 0.0, 100.0, 15.0, Unit::Percent)
        .help("The room the cab stands in"),
    ParamInfo::float("tone", "Tone", "Tone", -100.0, 100.0, 0.0, Unit::Signed)
        .help("Darker or brighter, the whole rig"),
    ParamInfo::float(
        "fx_mix",
        "FX Mix",
        "FX Mix",
        0.0,
        200.0,
        100.0,
        Unit::Percent,
    )
    .help("Scales every effect after the cab"),
    ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db).help("Output level"),
    ParamInfo::float("width", "Width", "Width", 0.0, 200.0, 100.0, Unit::Percent)
        .help("Stereo width of the effects and dual"),
    ParamInfo::float(
        "dly_char",
        "Delay Character",
        "DlyChar",
        0.0,
        100.0,
        20.0,
        Unit::Percent,
    )
    .help("Age, or Diffuse (Ambient), Duck (Modern)"),
    ParamInfo::choice("dly_stereo", "Delay Stereo", "DlyStereo", DLY_STEREOS, 1)
        .help("Mono, stereo, ping-pong or wide"),
    ParamInfo::toggle("dly_long", "Delay Long", "Long", false)
        .help("Time range x5: echoes up to 10 s"),
    sync_param("p1_sync", "Pedal 1 Sync"),
    sync_param("p2_sync", "Pedal 2 Sync"),
    sync_param("p3_sync", "Pedal 3 Sync"),
    sync_param("p4_sync", "Pedal 4 Sync"),
    sync_param("l1_sync", "Loop 1 Sync"),
    sync_param("l2_sync", "Loop 2 Sync"),
];

const fn sync_param(key: &'static str, name: &'static str) -> ParamInfo {
    ParamInfo::choice(key, name, "Sync", DLY_SYNCS, 0)
        .help("The pedal's time or rate in note values at the song's tempo")
}

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

const _: () = assert!(PRE_KINDS.len() == PRE_NAMES.len());
const _: () = assert!(LOOP_KINDS.len() == LOOP_NAMES.len());
const _: () = assert!(COUNT == 100);
const _: () = assert!(DLY_SYNCS.len() == niruaudio::engines::echo::params::SYNC_BEATS.len());
const _: () = assert!(STRINGS.len() == STR_STAND_IN + 1);
const _: () = assert!(STR_SLOT_IR0 + SLOTS == STR_REV_IR);
const _: () = assert!(REV_SPACES.len() == REV_IR + 1);
const _: () = assert!(STR_SLOT_NAM0 + SLOTS == STR_PACK_NAM);

/// The built-in amp a `stand_in` text names (by its name in `AMPS`, case
/// ignored) and its level in dB after it, else THAMES
/// (`engine::NAM_STAND_IN`) at 0 dB: "Leviathan -3.5" is LEVIATHAN 3.5 dB
/// down (a stand-in that plays as loud as the capture it stands in for).
pub fn stand_in_amp(text: &str) -> (usize, f32) {
    let t = text.trim();
    let bare = t
        .strip_suffix("dB")
        .or_else(|| t.strip_suffix("db"))
        .map(str::trim_end)
        .unwrap_or(t);
    let (name, db) = match bare.rsplit_once(' ') {
        Some((n, d)) => match d.parse::<f32>() {
            Ok(x) if x.is_finite() => (n.trim(), x.clamp(-24.0, 24.0)),
            _ => (t, 0.0),
        },
        None => (t, 0.0),
    };
    match AMPS[..BUILTIN_AMPS]
        .iter()
        .position(|a| a.eq_ignore_ascii_case(name))
    {
        Some(a) => (a, db),
        None => (0, 0.0),
    }
}

/// The post delay's free time in ms (Delay Time, x5 with Long).
pub fn post_delay_ms(values: &[f32]) -> f32 {
    let t = values[DLY_TIME].clamp(20.0, 2000.0);
    if values[DLY_LONG] > 0.5 {
        t * 5.0
    } else {
        t
    }
}

/// The longest free and synced post delay (ms): the 1.0 limits, or 10 s
/// with Long.
pub fn post_delay_limits(values: &[f32]) -> (f32, f32) {
    if values[DLY_LONG] > 0.5 {
        (10_000.0, 10_000.0)
    } else {
        (2000.0, 4000.0)
    }
}

// ---- The time pedals' knobs ----------------------------------------------------------
/// The delay pedals' TIME knob (0..100): 20 ms to 10 s, exponential
/// (50 % is about 450 ms, 70 % 1.4 s).
pub fn pedal_delay_ms(knob: f32) -> f32 {
    20.0 * 500f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// COIL's DWELL: an RT60 of 0.6 s to 6 s.
pub fn spring_rt(knob: f32) -> f32 {
    0.6 * 10f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// OBSIDIAN's DECAY: 0.6 s to 12 s (ms).
pub fn plate_ms(knob: f32) -> f32 {
    600.0 * 20f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// OBSIDIAN's PRE: a pre-delay of 0 to 250 ms.
pub fn plate_pre_ms(knob: f32) -> f32 {
    let k = (knob / 100.0).clamp(0.0, 1.0);
    250.0 * k * k
}

/// NEBULA's DECAY: 2 s to 30 s (ms).
pub fn cloud_ms(knob: f32) -> f32 {
    2000.0 * 15f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// WRAITH's LENGTH: each backwards swell, 150 ms to 2.5 s.
pub fn reverse_ms(knob: f32) -> f32 {
    150.0 * (2500.0f32 / 150.0).powf((knob / 100.0).clamp(0.0, 1.0))
}

pub fn fmt_ms(ms: f32) -> String {
    if ms < 1000.0 {
        format!("{} ms", ms.round())
    } else {
        format!("{:.2} s", ms / 1000.0)
    }
}

/// The text under a pedal knob when it is not a plain percentage (a
/// time pedal's time, decay or pre-delay).
pub fn knob_text(kind: Kind, k: usize, v: f32) -> Option<String> {
    match (kind, k) {
        (Kind::TapeDelay | Kind::DigitalDelay | Kind::AmbientDelay | Kind::ModernDelay, 0) => {
            Some(fmt_ms(pedal_delay_ms(v)))
        }
        (Kind::Spring, 0) => Some(fmt_ms(spring_rt(v) * 1000.0)),
        (Kind::DarkPlate, 0) => Some(fmt_ms(plate_ms(v))),
        (Kind::DarkPlate, 3) => Some(fmt_ms(plate_pre_ms(v))),
        (Kind::Cloud, 0) => Some(fmt_ms(cloud_ms(v))),
        (Kind::ReverseVerb, 0) => Some(fmt_ms(reverse_ms(v))),
        (Kind::NamPedal, 0) | (Kind::NamPedal, 2) => Some(fmt_db(nam_pedal_db(v))),
        (Kind::EnvFilter, 0) => Some(fmt_hz(env_filter_hz(v))),
        (Kind::EnvFilter, 2) => Some(sense_text(v)),
        (Kind::EnvFilter, 3) => Some(fmt_ms(env_filter_decay_ms(v))),
        (Kind::StepFilter, 0) => Some(fmt_hz(step_rate_hz(v))),
        (Kind::StepFilter, 3) => Some(step_shape(v).name().into()),
        (Kind::RingMod, 0) => Some(fmt_hz(ring_hz(v))),
        (Kind::SquareSynth, 1) => Some(fmt_hz(square_filter_hz(v))),
        (Kind::IrVerb, 1) => Some(ir_tone_text(v)),
        (Kind::IrVerb, 3) => Some(fmt_ms(crate::irverb::pre_ms(v))),
        (Kind::Wah, 0) => Some(fmt_hz(wah_hz(v))),
        (Kind::Wah, 2) => Some(fmt_db(wah_level_db(v))),
        _ => None,
    }
}

// ---- The 1.2 pedals' knobs ----------------------------------------------------------
/// HOWL's PEDAL: the peak from 350 Hz (heel) to 2.2 kHz (toe).
pub fn wah_hz(knob: f32) -> f32 {
    350.0 * (2200.0f32 / 350.0).powf((knob / 100.0).clamp(0.0, 1.0))
}

/// HOWL's Q (2 to 10) and LEVEL (-12 dB to +6 dB).
pub fn wah_q(knob: f32) -> f32 {
    2.0 + 8.0 * (knob / 100.0).clamp(0.0, 1.0)
}

pub fn wah_level_db(knob: f32) -> f32 {
    -12.0 + 18.0 * (knob / 100.0).clamp(0.0, 1.0)
}

/// RELIC's INPUT and LEVEL: -12 dB to +12 dB, 0 dB at noon.
pub fn nam_pedal_db(knob: f32) -> f32 {
    ((knob / 100.0).clamp(0.0, 1.0) - 0.5) * 24.0
}

/// SPECTER's FREQ: where the filter rests, 120 Hz to 4 kHz.
pub fn env_filter_hz(knob: f32) -> f32 {
    120.0 * (4000.0f32 / 120.0).powf((knob / 100.0).clamp(0.0, 1.0))
}

/// SPECTER's SENSE: how far (octaves, signed) a hard pick moves the
/// filter: down left of noon, up right of it, nothing at noon.
pub fn env_filter_octaves(knob: f32) -> f32 {
    let s = ((knob / 100.0).clamp(0.0, 1.0) - 0.5) * 2.0;
    // A small dead zone at noon, then up to five octaves either way.
    let m = ((s.abs() - 0.04) / 0.96).max(0.0);
    5.0 * m * s.signum()
}

fn sense_text(knob: f32) -> String {
    let o = env_filter_octaves(knob);
    if o.abs() < 0.05 {
        "OFF".into()
    } else if o > 0.0 {
        format!("UP {o:.1}")
    } else {
        format!("DOWN {:.1}", -o)
    }
}

/// SPECTER's DECAY: how fast the filter falls back, 40 ms to 1.2 s.
pub fn env_filter_decay_ms(knob: f32) -> f32 {
    40.0 * 30f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// LATTICE's RATE: 0.05 Hz to 16 Hz.
pub fn step_rate_hz(knob: f32) -> f32 {
    0.05 * 320f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// LATTICE's SHAPE has three zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepShape {
    /// A smooth sine LFO.
    Lfo,
    /// Random steps the filter glides between.
    Glide,
    /// Sample and hold: random steps, jumped.
    Steps,
}

impl StepShape {
    pub fn name(self) -> &'static str {
        match self {
            StepShape::Lfo => "LFO",
            StepShape::Glide => "GLIDE",
            StepShape::Steps => "STEPS",
        }
    }
}

pub fn step_shape(knob: f32) -> StepShape {
    if knob < 100.0 / 3.0 {
        StepShape::Lfo
    } else if knob < 200.0 / 3.0 {
        StepShape::Glide
    } else {
        StepShape::Steps
    }
}

/// HALO's FREQ: the carrier, 20 Hz to 2.4 kHz.
pub fn ring_hz(knob: f32) -> f32 {
    20.0 * 120f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// PULSAR's FILTER: where its low pass rests, 150 Hz to 6 kHz.
pub fn square_filter_hz(knob: f32) -> f32 {
    150.0 * 40f32.powf((knob / 100.0).clamp(0.0, 1.0))
}

/// GROTTO's TONE as shown: DARK left of noon, THIN right of it.
fn ir_tone_text(knob: f32) -> String {
    let t = (knob / 100.0).clamp(0.0, 1.0) - 0.5;
    if t.abs() < 0.01 {
        "FLAT".into()
    } else if t < 0.0 {
        format!("DARK {}", (-t * 200.0).round())
    } else {
        format!("THIN {}", (t * 200.0).round())
    }
}

pub fn fmt_hz(hz: f32) -> String {
    if hz < 1.0 {
        format!("{hz:.2} Hz")
    } else if hz < 10.0 {
        format!("{hz:.1} Hz")
    } else if hz < 1000.0 {
        format!("{} Hz", hz.round())
    } else {
        format!("{:.1} kHz", hz / 1000.0)
    }
}

pub fn fmt_db(db: f32) -> String {
    if db.abs() < 0.05 {
        "0 dB".into()
    } else {
        format!("{db:+.1} dB")
    }
}

/// The knobs a pedal of `kind` starts with when it is picked (the 1.2
/// pedals; the older ones keep the knobs the slot has).
pub fn kind_defaults(kind: Kind) -> Option<[f32; 4]> {
    match kind {
        Kind::NamPedal => Some([50.0, 50.0, 50.0, 100.0]),
        Kind::EnvFilter => Some([30.0, 55.0, 80.0, 35.0]),
        Kind::StepFilter => Some([45.0, 60.0, 55.0, 85.0]),
        Kind::RingMod => Some([45.0, 20.0, 60.0, 60.0]),
        Kind::SquareSynth => Some([40.0, 35.0, 60.0, 50.0]),
        Kind::IrVerb => Some([100.0, 50.0, 40.0, 0.0]),
        Kind::Wah => Some([50.0, 55.0, 65.0, 30.0]),
        _ => None,
    }
}
