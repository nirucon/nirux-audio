//! 1.12.0 bass sounds (NIRUBASS 0.1.0): ready bass channels. A sound is a
//! NIRUBASS voice, tuning and settings with a NIRURIG bass amp chain after
//! it (a capture from a NIRURIG pack, or one of NIRURIG's own amps), then
//! the suite's EQ and compression, sends and the fader, levelled so every
//! sound plays the same riff within a few dB of the same loudness.
//!
//! NEW TRACK's BASS tab offers them (SOUND); `nirudaw bass-sounds` lists
//! them and writes them as REAPER FX chains (`.RfxChain`, the bundle's
//! `reaper-fxchains/NIRUBASS/`). From 1.12.1 a NIRUBASS track's preset
//! browser (SOUNDS (WHOLE CHANNEL)) and its menu (BASS SOUND...) put one
//! on a track that has a bass already (`apply_ops`, `replaced`).
//!
//! The captures are never in the repository: they come with the private
//! NIRURIG packs (synced to the owner's machines). A sound names the
//! capture it was voiced for and others that are the same model in other
//! packs; the first one installed here is the one it plays. With none
//! installed, NIRURIG's `stand_in` plays: its LEVIATHAN bass amp on the
//! sound's channel and knobs at the capture's level, and the capture comes
//! in by itself when the pack is synced in.
use crate::model::{Project, TrackKind};
use crate::ops::{apply, Op};
use crate::strips::{self, Return, StripPreset, StripSend};
use crate::templates::TSlot;
use nirubass::perform::Tuning;

/// The categories, in the BASS tab's order.
pub const CATEGORIES: &[&str] = &["HEAVY", "CLEAN AND SPACE"];

/// An effect after the amp: a preset of it and values over it (NIRUSTRIP
/// with its console unit chosen, so the sound is the same every time).
struct Fx {
    plugin: &'static str,
    preset: &'static str,
    set: &'static [(&'static str, f32)],
}

const fn fx(plugin: &'static str, preset: &'static str, set: &'static [(&'static str, f32)]) -> Fx {
    Fx {
        plugin,
        preset,
        set,
    }
}

/// A sound as it is written here.
struct Def {
    name: &'static str,
    category: &'static str,
    description: &'static str,
    /// The amp in a few words (the chain line says it).
    amp: &'static str,
    /// NIRUBASS: the voice (`nirubass::play::VOICES`), tuning and strings.
    voice: usize,
    tuning: Tuning,
    strings: usize,
    /// NIRUBASS parameter lines (preset syntax) over its defaults.
    bass: &'static str,
    /// The NIRURIG captures ("pack/stem"), the one it is voiced for first,
    /// then the same model in other packs. Empty: a built-in amp.
    captures: &'static [&'static str],
    /// NIRURIG parameter lines over its defaults, then `[strings]` lines
    /// (`stand_in`).
    rig: &'static str,
    fx: &'static [Fx],
    sends: &'static [(Return, f32)],
    /// The fader (dB).
    volume: f32,
}

// The levels: every sound plays the test riff (`render_riff`) at about
// -20 LUFS, with its capture and with LEVIATHAN standing in: Amp Level
// sets the capture's level, the dB after `stand_in` LEVIATHAN's (the
// `bass_levels` example measures them; the level test checks them).
const DEFS: &[Def] = &[
    // ---------------------------------------------------------------- HEAVY
    Def {
        name: "FUNERAL WALL",
        category: "HEAVY",
        description: "F#, a Sunn Model T at doom settings with fuzz blended in: a slow, crushing wall that keeps its low end",
        amp: "Sunn Model T (doom) with GRAVE FUZZ, 1x15",
        voice: 0,
        tuning: Tuning::FSharp,
        strings: 5,
        bass: "tone = 72\nposition = 42\nage = 40\nnoise = 30\nlow_end = 45\nlow_cut = 18",
        captures: &["classic-amps/modelt-doom", "noir/sunn-t-reissue-doom"],
        rig: "p1_type = \"Grave Fuzz (fuzz)\"\np1_on = \"On\"\np1_a = 55\np1_b = 40\np1_c = 42\np1_d = 80\n\
              amp = \"NAM Capture\"\nchannel = \"III\"\ngain = 5\nbass = 7\nmid = 6\ntreble = 5\nmaster = 6\n\
              cab = \"Bass 1x15\"\ncab_low = 25\nroom = 8\ntone = 0\nwidth = 0\noutput = 0\namp_level = 0.0\n\
              [strings]\nstand_in = \"Leviathan -2.3\"",
        fx: &[
            fx("nirueq", "Bass Weight", &[]),
            fx("nirucomp", "Sludge Bass", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "SLUDGE PICK",
        category: "HEAVY",
        description: "B, a pick into an Orange AD200 bass head at full gain: grinding, clanky sludge",
        amp: "Orange AD200 (gain 10), 8x10",
        voice: 1,
        tuning: Tuning::B,
        strings: 5,
        bass: "tone = 80\nposition = 35\nage = 30\nlow_end = 25\nlow_cut = 25",
        captures: &["classic-amps/ad200-gain10"],
        rig: "amp = \"NAM Capture\"\nchannel = \"III\"\ngain = 5\nbass = 6\nmid = 6.5\ntreble = 5.5\npresence = 5.5\n\
              cab = \"Bass 8x10\"\ncab_low = 35\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -12.5\n\
              [strings]\nstand_in = \"Leviathan -2.4\"",
        fx: &[
            fx("nirustrip", "Sludge Bass Iron", &[("unit", 7.0)]),
            fx("nirucomp", "Sludge Bass", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "RICK GROWL",
        category: "HEAVY",
        description: "E, a picked Rickenbacker on the bridge pickup into a cranked Marshall Super Bass: growl and rasp",
        amp: "Marshall Super Bass (crunch), 4x12",
        voice: 3,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 90\npickup = 75\nposition = 40\nage = 15",
        captures: &["dub/superbass-crunch"],
        rig: "amp = \"NAM Capture\"\nchannel = \"II\"\ngain = 6\nbass = 5\nmid = 7\ntreble = 6.5\npresence = 6\n\
              cab = \"British 4x12\"\ncab_low = 40\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = 1.0\n\
              [strings]\nstand_in = \"Leviathan -6.2\"",
        fx: &[
            fx("nirueq", "Goth Bass Clank", &[]),
            fx("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "BLACK DOOM DRIVE",
        category: "HEAVY",
        description: "B, fingers into a dirty Ampeg SVT: black, driven doom with the low end held",
        amp: "Ampeg SVT (dirty), 8x10",
        voice: 0,
        tuning: Tuning::B,
        strings: 5,
        bass: "tone = 70\nposition = 45\nage = 45\nlow_end = 25\nlow_cut = 25",
        captures: &["classic-amps/svt-dirty", "osdm/svt-g8"],
        rig: "amp = \"NAM Capture\"\nchannel = \"III\"\ngain = 5\nbass = 6.5\nmid = 5.5\ntreble = 5\n\
              cab = \"Bass 8x10\"\ncab_low = 30\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = 0.0\n\
              [strings]\nstand_in = \"Leviathan -1.9\"",
        fx: &[
            fx("nirueq", "Bass Weight", &[]),
            fx("nirucomp", "Sludge Bass", &[]),
            fx("nirutape", "Bass Thickener", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "STONER FUZZ",
        category: "HEAVY",
        description: "B, a Rickenbacker with fingers through a doom fuzz into a clean Orange AD200: fat and fuzzy",
        amp: "MONOLITH fuzz into an Orange AD200 (gain 3), 8x10",
        voice: 2,
        tuning: Tuning::B,
        strings: 4,
        bass: "tone = 75\npickup = 40\nage = 30\nlow_end = 20\nlow_cut = 25",
        captures: &["classic-amps/ad200-gain3"],
        rig: "p1_type = \"Monolith (doom fuzz)\"\np1_on = \"On\"\np1_a = 60\np1_b = 45\np1_c = 50\np1_d = 55\n\
              amp = \"NAM Capture\"\nchannel = \"II\"\ngain = 5\nbass = 6\nmid = 6\ntreble = 5\n\
              cab = \"Bass 8x10\"\ncab_low = 35\nroom = 8\ntone = 0\nwidth = 0\noutput = 0\namp_level = -12.3\n\
              [strings]\nstand_in = \"Leviathan 7.1\"",
        fx: &[fx("nirucomp", "Sludge Bass", &[])],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "POST-METAL GRIND",
        category: "HEAVY",
        description: "B, a Jazz Bass on the bridge pickup into a pushed Ampeg SVT: bark and grind under big guitars",
        amp: "Ampeg SVT (pushed), 8x10",
        voice: 4,
        tuning: Tuning::B,
        strings: 5,
        bass: "tone = 80\npickup = 70\nage = 25\nlow_end = 20\nlow_cut = 25",
        captures: &[
            "classic-amps/svt-pushed",
            "the-funeral-orchestra/svt-pushed",
        ],
        rig: "amp = \"NAM Capture\"\nchannel = \"II\"\ngain = 5\nbass = 6\nmid = 6\ntreble = 5.5\n\
              cab = \"Bass 8x10\"\ncab_low = 30\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -1.6\n\
              [strings]\nstand_in = \"Leviathan -4.8\"",
        fx: &[
            fx("nirueq", "Goth Bass Clank", &[]),
            fx("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "ABYSS",
        category: "HEAVY",
        description: "F#, a pick into a dimed Matamp: the extreme end, a roaring wall for the slowest doom",
        amp: "Matamp GT100 (dimed), 1x15",
        voice: 1,
        tuning: Tuning::FSharp,
        strings: 5,
        bass: "tone = 70\nposition = 38\nage = 35\nlow_end = 50\nlow_cut = 18",
        captures: &["the-funeral-orchestra/matamp-dimed"],
        rig: "amp = \"NAM Capture\"\nchannel = \"III\"\ngain = 5\nbass = 7\nmid = 5\ntreble = 5\nmaster = 7\n\
              cab = \"Bass 1x15\"\ncab_low = 25\nroom = 8\ntone = -1\nwidth = 0\noutput = 0\namp_level = -1.0\n\
              [strings]\nstand_in = \"Leviathan 1.1\"",
        fx: &[
            fx("nirueq", "Bass Weight", &[]),
            fx("nirucomp", "Sludge Bass", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "SWEDISH SAW",
        category: "HEAVY",
        description: "E, a pick through the chainsaw pedal into LEVIATHAN's grind: Swedish death metal bass",
        amp: "STOCKHOLM SAW into LEVIATHAN (grind), 8x10",
        voice: 1,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 85\nposition = 35\nage = 20\nmute = 10",
        captures: &[],
        rig: "p1_type = \"Stockholm Saw (chainsaw)\"\np1_on = \"On\"\np1_a = 45\np1_b = 55\np1_c = 60\np1_d = 50\n\
              amp = \"Leviathan\"\nchannel = \"III\"\ngain = 5.5\nbass = 6\nmid = 6.5\ntreble = 6\npresence = 6\n\
              cab = \"Bass 8x10\"\ncab_low = 40\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -5.6",
        fx: &[fx("nirucomp", "Bass Even", &[])],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "DRONE BETA",
        category: "HEAVY",
        description: "F#, fingers into a driven Sunn Beta Bass and a big room: long, buzzing drone notes",
        amp: "Sunn Beta Bass (drive), 1x15",
        voice: 0,
        tuning: Tuning::FSharp,
        strings: 4,
        bass: "tone = 65\nposition = 55\nage = 50\nnoise = 25\nlow_end = 50\nlow_cut = 18",
        captures: &["classic-amps/betabass-drive", "noir/sunn-beta-bass"],
        rig: "amp = \"NAM Capture\"\nchannel = \"II\"\ngain = 5\nbass = 7\nmid = 5\ntreble = 4.5\n\
              cab = \"Bass 1x15\"\ncab_low = 25\nroom = 18\ntone = -1\nwidth = 40\noutput = 0\namp_level = 12.4\n\
              [strings]\nstand_in = \"Leviathan -17.6\"",
        fx: &[
            fx("nirueq", "Drone Darkener", &[]),
            fx("nirucomp", "Drone Glue", &[]),
        ],
        sends: &[(Return::Reverb, -16.0)],
        volume: 0.0,
    },
    Def {
        name: "CLASSIC DOOM FLATS",
        category: "HEAVY",
        description: "E, old flats into a cranked Ampeg B-15: thick, dark 70s doom",
        amp: "Ampeg B-15 (cranked), 1x15",
        voice: 5,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 70\nage = 55",
        captures: &["classic-amps/b15-max"],
        rig: "amp = \"NAM Capture\"\nchannel = \"II\"\ngain = 5\nbass = 6.5\nmid = 6\ntreble = 4.5\n\
              cab = \"Bass 1x15\"\ncab_low = 35\nroom = 8\ntone = 0\nwidth = 0\noutput = 0\namp_level = -4.7\n\
              [strings]\nstand_in = \"Leviathan 1.6\"",
        fx: &[
            fx("nirueq", "Bass Weight", &[]),
            fx("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    // ------------------------------------------------------ CLEAN AND SPACE
    Def {
        name: "MOTOWN FLATS",
        category: "CLEAN AND SPACE",
        description: "E, flats on a P-Bass with a little mute into a clean Ampeg B-15: round, short, warm",
        amp: "Ampeg B-15 (clean), 1x15",
        voice: 5,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 60\nmute = 15\nposition = 60\nage = 50",
        captures: &["classic-amps/b15-low"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 5\nbass = 6\nmid = 5\ntreble = 4.5\n\
              cab = \"Bass 1x15\"\ncab_low = 35\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -3.0\n\
              [strings]\nstand_in = \"Leviathan -2.4\"",
        fx: &[fx("nirucomp", "Bass Even", &[])],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "B-15 WARM",
        category: "CLEAN AND SPACE",
        description: "E, a P-Bass with fingers into an Ampeg B-15 pushed a little: the warm studio bass",
        amp: "Ampeg B-15 (clean, pushed), 1x15",
        voice: 0,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 78\nposition = 52\nage = 30",
        captures: &["classic-amps/b15-low"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 6.5\nbass = 6\nmid = 5.5\ntreble = 5\n\
              cab = \"Bass 1x15\"\ncab_low = 35\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -5.0\n\
              [strings]\nstand_in = \"Leviathan -0.4\"",
        fx: &[
            fx("nirueq", "Bass Weight", &[]),
            fx("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "POST-ROCK JAZZ",
        category: "CLEAN AND SPACE",
        description: "E, a Jazz Bass on the bridge pickup into a clean Ampeg SVT, a little hall: clear and singing",
        amp: "Ampeg SVT (clean), 8x10",
        voice: 4,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 85\npickup = 65\nage = 20",
        captures: &["classic-amps/svt-clean"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 5\nbass = 5.5\nmid = 5.5\ntreble = 5.5\n\
              cab = \"Bass 8x10\"\ncab_low = 35\nroom = 8\ntone = 0\nwidth = 0\noutput = 0\namp_level = -1.5\n\
              [strings]\nstand_in = \"Leviathan -3.1\"",
        fx: &[fx("nirucomp", "Bass Even", &[])],
        sends: &[(Return::Reverb, -20.0)],
        volume: 0.0,
    },
    Def {
        name: "FRETLESS DRONE",
        category: "CLEAN AND SPACE",
        description: "B, a fretless into a clean SVT with chorus, a long hall and echo: mwah and glides in a big space",
        amp: "Ampeg SVT (clean), 8x10, chorus and hall",
        voice: 6,
        tuning: Tuning::B,
        strings: 5,
        bass: "tone = 70\nposition = 55\nage = 25\nnoise = 30\nlow_end = 20\nlow_cut = 25",
        captures: &["classic-amps/svt-clean"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 4.5\nbass = 5.5\nmid = 5\ntreble = 5\n\
              cab = \"Bass 8x10\"\ncab_low = 35\nmod_on = \"On\"\nmod_mode = \"Chorus\"\nmod_rate = 0.4\n\
              rev_on = \"On\"\nrev_space = \"Hall\"\nrev_decay = 4500\nrev_mix = 22\n\
              room = 15\ntone = 0\nwidth = 80\noutput = 0\namp_level = -1.6\n\
              [strings]\nstand_in = \"Leviathan -2.3\"",
        fx: &[fx("nirucomp", "Bass Even", &[])],
        sends: &[(Return::Reverb, -12.0), (Return::Delay, -20.0)],
        volume: 0.0,
    },
    Def {
        name: "AMBIENT SUB",
        category: "CLEAN AND SPACE",
        description: "F#, dark flats and LOW END into LEVIATHAN clean, no cab, a long dark hall: a sub floor that still reads",
        amp: "LEVIATHAN (clean), no cab",
        voice: 5,
        tuning: Tuning::FSharp,
        strings: 5,
        bass: "tone = 45\nposition = 65\nage = 60\nnoise = 10\nlow_end = 60\nlow_cut = 18",
        captures: &[],
        rig: "amp = \"Leviathan\"\nchannel = \"I\"\ngain = 4.5\nbass = 6\nmid = 4.5\ntreble = 4\n\
              cab = \"Off\"\nroom = 0\ntone = -2\nwidth = 0\noutput = 0\namp_level = 0.0",
        fx: &[
            fx("nirueq", "Drone Darkener", &[]),
            fx("nirucomp", "Drone Glue", &[]),
        ],
        sends: &[(Return::Reverb, -10.0)],
        volume: 0.0,
    },
    Def {
        name: "PROG RICK",
        category: "CLEAN AND SPACE",
        description: "E, a Rickenbacker with fingers into a clean SVT: bright, hollow, 70s prog",
        amp: "Ampeg SVT (clean), 8x10",
        voice: 2,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 92\npickup = 60\nage = 10",
        captures: &["classic-amps/svt-clean"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 5.5\nbass = 5\nmid = 6\ntreble = 6\n\
              cab = \"Bass 8x10\"\ncab_low = 40\nroom = 6\ntone = 0.5\nwidth = 0\noutput = 0\namp_level = -3.6\n\
              [strings]\nstand_in = \"Leviathan -2.3\"",
        fx: &[fx("nirucomp", "Bass Even", &[])],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "GOTH PICK",
        category: "CLEAN AND SPACE",
        description: "E, a pick with chorus and clank: the 80s post-punk bass up front",
        amp: "LEVIATHAN (growl), chorus, 8x10",
        voice: 1,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 90\nposition = 30\nage = 10",
        captures: &[],
        rig: "amp = \"Leviathan\"\nchannel = \"II\"\ngain = 4.5\nbass = 5\nmid = 6\ntreble = 6.5\npresence = 6\n\
              cab = \"Bass 8x10\"\ncab_low = 45\nmod_on = \"On\"\nmod_mode = \"Chorus\"\nmod_rate = 0.6\n\
              room = 6\ntone = 0.5\nwidth = 50\noutput = 0\namp_level = -2.8",
        fx: &[
            fx("nirueq", "Goth Bass Clank", &[]),
            fx("nirucomp", "Goth Bass Pick", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "STUDIO DI",
        category: "CLEAN AND SPACE",
        description: "E, a P-Bass with fingers through LEVIATHAN's clean preamp, no cab: the tube DI, even and full",
        amp: "LEVIATHAN (clean), no cab",
        voice: 0,
        tuning: Tuning::E,
        strings: 4,
        bass: "tone = 80\nage = 25",
        captures: &[],
        rig: "amp = \"Leviathan\"\nchannel = \"I\"\ngain = 4.5\nbass = 5.5\nmid = 5\ntreble = 5\n\
              cab = \"Off\"\nroom = 0\ntone = 0\nwidth = 0\noutput = 0\namp_level = -7.4",
        fx: &[
            fx("nirustrip", "Bass DI Thickener", &[("unit", 12.0)]),
            fx("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "DEEP CLEAN F#",
        category: "CLEAN AND SPACE",
        description: "F#, five strings into a clean SVT with LOW END: clean, huge and readable on small speakers",
        amp: "Ampeg SVT (clean), 8x10",
        voice: 0,
        tuning: Tuning::FSharp,
        strings: 5,
        bass: "tone = 80\nposition = 48\nage = 25\nlow_end = 40\nlow_cut = 18",
        captures: &["classic-amps/svt-clean"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 5\nbass = 6\nmid = 5\ntreble = 5\n\
              cab = \"Bass 8x10\"\ncab_low = 25\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -4.8\n\
              [strings]\nstand_in = \"Leviathan -2.1\"",
        fx: &[
            fx("nirueq", "Bass Weight", &[]),
            fx("nirucomp", "Multiband Bass Control", &[]),
        ],
        sends: &[],
        volume: 0.0,
    },
    Def {
        name: "ORANGE ROUND",
        category: "CLEAN AND SPACE",
        description: "B, fingers into a clean Orange AD200: round, punchy rock bass, a little hair on hard notes",
        amp: "Orange AD200 (gain 3), 8x10",
        voice: 0,
        tuning: Tuning::B,
        strings: 5,
        bass: "tone = 78\nposition = 50\nage = 30\nlow_end = 15\nlow_cut = 25",
        captures: &["classic-amps/ad200-gain3"],
        rig: "amp = \"NAM Capture\"\nchannel = \"I\"\ngain = 5.5\nbass = 6\nmid = 5.5\ntreble = 5\n\
              cab = \"Bass 8x10\"\ncab_low = 35\nroom = 6\ntone = 0\nwidth = 0\noutput = 0\namp_level = -7.9\n\
              [strings]\nstand_in = \"Leviathan 0\"",
        fx: &[fx("nirucomp", "Bass Even", &[])],
        sends: &[],
        volume: 0.0,
    },
];

/// A bass sound, ready to put on a track.
#[derive(Clone, Debug, PartialEq)]
pub struct BassSound {
    pub name: String,
    pub category: String,
    /// One line: what it is.
    pub description: String,
    /// The amp in a few words.
    pub amp: String,
    pub voice: usize,
    pub tuning: Tuning,
    pub strings: usize,
    /// NIRUBASS's state.
    pub bass: String,
    /// NIRURIG's state, naming the first capture (when it has one).
    pub rig: String,
    /// The captures it can play ("pack/stem"), the one it is voiced for
    /// first.
    pub captures: Vec<String>,
    /// The effects after the amp.
    pub fx: Vec<TSlot>,
    pub sends: Vec<StripSend>,
    pub volume_db: f32,
}

/// `lines` (preset syntax, `[params]` first, then `[strings]`) over the
/// plugin's state `state`: only the parameters named change, then the
/// text slots named.
pub fn over(slug: &str, state: &str, lines: &str) -> Option<String> {
    let e = crate::plugins::find(slug)?;
    let text = format!("[params]\n{lines}\n");
    let keys = niruaudio::preset::param_keys(&text);
    let (_, values) = niruaudio::preset::parse(e.params, &text);
    let st = e.with_values(state, |v| {
        let mut v = v.to_vec();
        for k in &keys {
            if let Some(i) = e.param(k) {
                v[i] = values[i];
            }
        }
        v
    });
    let strings: Vec<(String, String)> = niruaudio::preset::parse_preset(e.params, &text, true)
        .strings
        .into_iter()
        .collect();
    if strings.is_empty() {
        return Some(st);
    }
    let set: Vec<(&str, &str)> = strings
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    Some(e.with_strings(&st, &set))
}

/// The NIRUBASS state of a sound played with `voice`, `tuning` and
/// `strings` (the BASS tab may change them after choosing the sound).
fn bass_state(lines: &str, voice: usize, tuning: Tuning, strings: usize) -> String {
    let base = crate::bass::new_state(voice, tuning, strings);
    over(crate::bass::SLUG, &base, lines).unwrap_or(base)
}

fn build() -> Vec<BassSound> {
    DEFS.iter()
        .map(|d| {
            let rig_lines = match d.captures.first() {
                Some(c) => format!("{}\npack_nam = \"{c}\"", d.rig),
                None => d.rig.to_string(),
            };
            let rig = crate::plugins::find("nirurig")
                .and_then(|e| over("nirurig", &e.default_state(), &rig_lines))
                .unwrap_or_default();
            BassSound {
                name: d.name.into(),
                category: d.category.into(),
                description: d.description.into(),
                amp: d.amp.into(),
                voice: d.voice,
                tuning: d.tuning,
                strings: d.strings,
                bass: bass_state(d.bass, d.voice, d.tuning, d.strings),
                rig,
                captures: d.captures.iter().map(|c| c.to_string()).collect(),
                fx: d
                    .fx
                    .iter()
                    .filter_map(|x| {
                        Some(TSlot {
                            plugin: x.plugin.into(),
                            state: strips::state_of(x.plugin, x.preset, x.set)?,
                            bypass: false,
                        })
                    })
                    .collect(),
                sends: d
                    .sends
                    .iter()
                    .map(|(k, db)| StripSend {
                        to: k.plugin().0.into(),
                        kind: Some(*k),
                        level_db: *db,
                        pre: false,
                    })
                    .collect(),
                volume_db: d.volume,
            }
        })
        .collect()
}

thread_local! {
    static SOUNDS: std::cell::RefCell<Option<std::rc::Rc<Vec<BassSound>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Every bass sound, in the BASS tab's order (built once per thread).
pub fn all() -> std::rc::Rc<Vec<BassSound>> {
    SOUNDS.with(|c| {
        c.borrow_mut()
            .get_or_insert_with(|| std::rc::Rc::new(build()))
            .clone()
    })
}

/// Sound `name` (any case).
pub fn find(name: &str) -> Option<BassSound> {
    all()
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name.trim()))
        .cloned()
}

/// Whether capture `r` ("pack/stem") is installed here.
pub fn installed(r: &str) -> bool {
    nirurig::packs::capture_path(r, nirurig::packs::CaptureKind::Nam).is_ok()
}

impl BassSound {
    /// The capture it plays here: the first one installed (None: none is,
    /// or it has none).
    pub fn capture_here(&self) -> Option<&str> {
        self.captures
            .iter()
            .map(String::as_str)
            .find(|c| installed(c))
    }

    /// It plays a capture that is not installed here (LEVIATHAN stands in
    /// until its pack is synced in).
    pub fn stands_in(&self) -> bool {
        !self.captures.is_empty() && self.capture_here().is_none()
    }

    /// The pack its capture comes in.
    pub fn pack(&self) -> Option<&str> {
        self.captures.first().and_then(|c| c.split('/').next())
    }

    /// What a list shows when its pack is missing ("NEEDS PACK
    /// classic-amps: LEVIATHAN STANDS IN").
    pub fn needs_note(&self) -> Option<String> {
        self.stands_in().then(|| {
            format!(
                "NEEDS PACK {}: LEVIATHAN STANDS IN",
                self.pack().unwrap_or("a NIRURIG pack")
            )
        })
    }

    /// NIRURIG's state here: the installed capture when the first is not.
    pub fn rig_here(&self) -> String {
        match (self.captures.first(), self.capture_here()) {
            (Some(first), Some(here)) if first != here => crate::plugins::find("nirurig")
                .map(|e| e.with_strings(&self.rig, &[("pack_nam", here)]))
                .unwrap_or_else(|| self.rig.clone()),
            _ => self.rig.clone(),
        }
    }

    /// NIRUBASS's state with another voice, tuning or strings.
    pub fn bass_with(&self, voice: usize, tuning: Tuning, strings: usize) -> String {
        if (voice, tuning, strings) == (self.voice, self.tuning, self.strings) {
            return self.bass.clone();
        }
        let d = DEFS.iter().find(|d| d.name == self.name);
        match d {
            Some(d) => bass_state(d.bass, voice, tuning, strings),
            None => crate::bass::new_state(voice, tuning, strings),
        }
    }

    /// The chain in a few words ("NIRUBASS > NIRURIG (Ampeg SVT ...) >
    /// NIRUCOMP, VERB -12 dB").
    pub fn chain(&self) -> String {
        let post = StripPreset {
            name: String::new(),
            category: String::new(),
            description: String::new(),
            fx: self.fx.clone(),
            sends: self.sends.clone(),
            volume_db: None,
            pan: None,
            color: None,
            bus: false,
            factory: true,
        };
        let rest = post.chain();
        if self.fx.is_empty() {
            format!("NIRUBASS > NIRURIG ({})", self.amp)
        } else {
            format!("NIRUBASS > NIRURIG ({}) > {rest}", self.amp)
        }
    }

    /// The effects, sends and fader after the amp as a strip (ADD).
    fn post(&self) -> StripPreset {
        StripPreset {
            name: self.name.clone(),
            category: "BASS".into(),
            description: self.description.clone(),
            fx: self.fx.clone(),
            sends: self.sends.clone(),
            volume_db: Some(self.volume_db),
            pan: Some(0.0),
            color: None,
            bus: false,
            factory: true,
        }
    }
}

/// The ops that put sound `s` on NIRUBASS track `track` of `p` (its
/// NIRUBASS already set): NIRURIG first, then the effects, sends (a return
/// made when the project has none) and the fader, and the mark of what it
/// placed (`TrackX::bass_sound`). With the returns made.
pub fn chain_ops(p: &Project, track: u32, s: &BassSound) -> Result<(Vec<Op>, Vec<u32>), String> {
    let t = p.track(track).ok_or("no such track")?;
    if t.kind != TrackKind::Instrument {
        return Err("a bass sound goes on an instrument track".into());
    }
    let mut q = p.clone();
    let mut ops = Vec::new();
    let at = q.track(track).map(|t| t.fx.len()).unwrap_or(0);
    let placed = place(&mut q, &mut ops, track, s, at, &[])?;
    Ok((ops, placed.made))
}

// 1.12.1 bass: a sound on a track that has one, or effects of its own.

/// What `place` put on a track.
struct Placed {
    /// The returns made.
    made: Vec<u32>,
    /// The effects of the sound that are not installed.
    missing: usize,
}

/// Sound `s`'s chain on `track` of `q` (applied as it goes, each op in
/// `ops`): NIRURIG and the effects at insert `at`, its sends (the
/// returns named `old_sends` the last sound sent to go, unless this one
/// sends there too), the fader, and the mark.
fn place(
    q: &mut Project,
    ops: &mut Vec<Op>,
    track: u32,
    s: &BassSound,
    at: usize,
    old_sends: &[u32],
) -> Result<Placed, String> {
    use crate::ops::TrackField;
    let mut push = |q: &mut Project, o: Op| -> Result<(), String> {
        apply(q, &o)?;
        ops.push(o);
        Ok(())
    };
    let mut slots = Vec::new();
    let mut missing = 0;
    let mut chain: Vec<(&str, String, bool)> = vec![("nirurig", s.rig_here(), false)];
    chain.extend(
        s.fx.iter()
            .map(|f| (f.plugin.as_str(), f.state.clone(), f.bypass)),
    );
    let mut i = at;
    for (plugin, state, bypass) in chain {
        if crate::plugins::find(plugin).is_none() {
            missing += 1;
            continue;
        }
        push(
            q,
            Op::AddSlot {
                track,
                plugin: plugin.into(),
                instrument: false,
                index: Some(i),
                state,
            },
        )?;
        let id = q
            .track(track)
            .and_then(|t| t.fx.get(i))
            .map(|x| x.id)
            .ok_or("the effect did not land")?;
        if bypass {
            push(q, Op::BypassSlot { id, on: true })?;
        }
        slots.push(id);
        i += 1;
    }
    // The last sound's sends that this one does not make go (from the
    // last, so the indexes hold).
    let new_to: Vec<u32> = s
        .sends
        .iter()
        .filter_map(|x| strips::return_for(q, track, x))
        .collect();
    let gone: Vec<usize> = q
        .track(track)
        .map(|t| {
            t.sends
                .iter()
                .enumerate()
                .filter(|(_, x)| old_sends.contains(&x.to) && !new_to.contains(&x.to))
                .map(|(k, _)| k)
                .collect()
        })
        .unwrap_or_default();
    for index in gone.into_iter().rev() {
        push(q, Op::RemoveSend { track, index })?;
    }
    let post = StripPreset {
        fx: Vec::new(),
        pan: None,
        ..s.post()
    };
    let a = strips::apply_ops(q, track, &post, strips::Mode::Add)?;
    if let Op::Batch { ops: more } = a.op {
        for o in more {
            push(q, o)?;
        }
    }
    let sends = s
        .sends
        .iter()
        .filter_map(|x| strips::return_for(q, track, x))
        .collect();
    push(
        q,
        Op::SetTrack {
            id: track,
            field: TrackField::BassSound(Some(crate::model::BassMark {
                name: s.name.clone(),
                slots,
                sends,
            })),
        },
    )?;
    Ok(Placed {
        made: a.made,
        missing,
    })
}

/// What a sound chosen on track `t` replaces, and where its chain goes
/// (an index into the inserts once those are gone):
///
/// - the slots the last sound placed (`TrackX::bass_sound`, marked when
///   placed) go wherever they were moved to, and the new chain takes the
///   place of the first of them;
/// - on a track without the mark (a BASS track made before 1.12.1), a
///   NIRURIG first in the inserts is the sound's amp, with the effects
///   right after it when they are a bass sound's (its plugins in its
///   order): those go;
/// - else nothing goes and the chain goes first, right after NIRUBASS
///   and before the user's own effects.
///
/// Every other effect stays, in its order.
pub fn replaced(t: &crate::model::Track) -> (Vec<u32>, usize) {
    let ids: Vec<u32> = match &t.x.bass_sound {
        Some(m) => {
            t.fx.iter()
                .filter(|x| m.slots.contains(&x.id))
                .map(|x| x.id)
                .collect()
        }
        None => match t.fx.first() {
            Some(f) if f.plugin == "nirurig" => {
                let after: Vec<&str> = t.fx[1..].iter().map(|x| x.plugin.as_str()).collect();
                let n = all()
                    .iter()
                    .map(|s| s.fx.iter().map(|x| x.plugin.as_str()).collect::<Vec<_>>())
                    .filter(|p| !p.is_empty() && after.starts_with(p))
                    .map(|p| p.len())
                    .max()
                    .unwrap_or(0);
                t.fx[..=n].iter().map(|x| x.id).collect()
            }
            _ => Vec::new(),
        },
    };
    let at = t.fx.iter().position(|x| ids.contains(&x.id)).unwrap_or(0);
    (ids, at)
}

/// The ops that make NIRUBASS track `track` play sound `s` as a whole
/// channel (None: DI ONLY, NIRUBASS alone): NIRUBASS's voice, tuning,
/// strings and settings, the chain in place of the last sound's
/// (`replaced`), its sends and fader. The clips stay. One Batch, the
/// returns made and what the status line says.
pub fn apply_ops(
    p: &Project,
    track: u32,
    s: Option<&BassSound>,
) -> Result<(Op, Vec<u32>, String), String> {
    use crate::ops::TrackField;
    let t = p.track(track).ok_or("no such track")?;
    if !crate::bass::is_bass(t) {
        return Err("a bass sound goes on a NIRUBASS track".into());
    }
    let tname = crate::ui::widgets::track_name(t);
    let inst = t.instrument.as_ref().map(|x| x.id).unwrap_or(0);
    let (gone, at) = replaced(t);
    let old_sends =
        t.x.bass_sound
            .as_ref()
            .map(|m| m.sends.clone())
            .unwrap_or_default();
    let kept = t.fx.len() - gone.len();
    let before = t.x.bass_sound.as_ref().map(|m| m.name.clone());
    let mut q = p.clone();
    let mut ops = Vec::new();
    for id in &gone {
        let o = Op::RemoveSlot { id: *id };
        apply(&mut q, &o)?;
        ops.push(o);
    }
    let mut words = vec![];
    let (made, missing) = match s {
        Some(s) => {
            let o = Op::SetSlotState {
                id: inst,
                state: s.bass.clone(),
            };
            apply(&mut q, &o)?;
            ops.push(o);
            let pl = place(&mut q, &mut ops, track, s, at, &old_sends)?;
            words.push(format!(
                "{}: bass sound {}: NIRUBASS {} {}{}, {}",
                tname,
                said(s),
                nirubass::play::VOICES[s.voice.min(nirubass::play::VOICES.len() - 1)],
                s.tuning.name(),
                if s.strings >= 5 { " 5" } else { "" },
                s.chain()
            ));
            (pl.made, pl.missing)
        }
        None => {
            // The last sound's sends go with its chain.
            let idx: Vec<usize> = q
                .track(track)
                .map(|t| {
                    t.sends
                        .iter()
                        .enumerate()
                        .filter(|(_, x)| old_sends.contains(&x.to))
                        .map(|(k, _)| k)
                        .collect()
                })
                .unwrap_or_default();
            for index in idx.into_iter().rev() {
                let o = Op::RemoveSend { track, index };
                apply(&mut q, &o)?;
                ops.push(o);
            }
            let o = Op::SetTrack {
                id: track,
                field: TrackField::BassSound(None),
            };
            apply(&mut q, &o)?;
            ops.push(o);
            words.push(format!("{tname}: DI ONLY, NIRUBASS alone"));
            (Vec::new(), 0)
        }
    };
    if !gone.is_empty() {
        words.push(format!(
            "{} {} replaced",
            match &before {
                Some(b) => format!("{b}'s"),
                None => "the amp chain's".into(),
            },
            if gone.len() == 1 {
                "1 effect".to_string()
            } else {
                format!("{} effects", gone.len())
            }
        ));
    }
    if kept > 0 {
        words.push(format!(
            "your {} kept",
            if kept == 1 {
                "effect".to_string()
            } else {
                format!("{kept} effects")
            }
        ));
    }
    if !made.is_empty() {
        let names: Vec<String> = made
            .iter()
            .filter_map(|id| q.track(*id).map(|b| b.name.clone()))
            .collect();
        words.push(format!("new return {}", names.join(" and ")));
    }
    if missing > 0 {
        words.push(format!("{missing} not installed"));
    }
    let say = format!("{} (Ctrl+Z takes it back)", words.join("; "));
    Ok((Op::Batch { ops }, made, say))
}

/// What the status line says of a sound put on a track: its name, and
/// LEVIATHAN standing in when its pack is missing.
pub fn said(s: &BassSound) -> String {
    if s.stands_in() {
        format!(
            "{} (pack {} not here: LEVIATHAN stands in)",
            s.name,
            s.pack().unwrap_or("?")
        )
    } else {
        s.name.clone()
    }
}

// ---------------------------------------------------------------- REAPER

/// Sound `s` as a REAPER FX chain (`.RfxChain`): NIRUBASS, NIRURIG and the
/// effects as the nirux-audio CLAP plugins with their states (the capture
/// it was voiced for, LEVIATHAN standing in where the pack is missing).
/// Sends and the fader are REAPER's own: the file says them in a comment.
pub fn rfxchain(s: &BassSound) -> String {
    use crate::model::Slot;
    let mut slots = vec![
        Slot {
            id: 1,
            plugin: crate::bass::SLUG.into(),
            state: s.bass.clone(),
            bypass: false,
        },
        Slot {
            id: 2,
            plugin: "nirurig".into(),
            state: s.rig.clone(),
            bypass: false,
        },
    ];
    for (k, f) in s.fx.iter().enumerate() {
        slots.push(Slot {
            id: 3 + k as u32,
            plugin: f.plugin.clone(),
            state: f.state.clone(),
            bypass: f.bypass,
        });
    }
    let mut o = String::new();
    crate::rpp::fx_chain_slots(slots.iter(), fnv(&s.name) as u32 & 0xfff, &mut o);
    o
}

/// The file name of sound `s`'s FX chain.
pub fn rfx_name(s: &BassSound) -> String {
    format!("NIRUBASS - {}.RfxChain", s.name)
}

/// Write every sound's FX chain into `dir` (made when missing), with a
/// README.txt saying the sends and faders; returns the files.
pub fn write_reaper(dir: &std::path::Path) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    let mut readme = String::from(
        "NIRUBASS sounds as REAPER FX chains (nirux-audio).\n\n\
         Insert one on a new track (Track > Insert virtual instrument on new track,\n\
         or the FX window's FX > Add FX chain), or put this folder in REAPER's\n\
         FXChains folder. Each chain is NIRUBASS, NIRURIG and the suite's effects.\n\
         The amp captures come from the NIRURIG packs; where a pack is missing\n\
         NIRURIG's LEVIATHAN stands in at the same level.\n\n\
         Sends and the fader are REAPER's own, set them by hand:\n\n",
    );
    for s in all().iter() {
        let f = dir.join(rfx_name(s));
        std::fs::write(&f, rfxchain(s)).map_err(|e| format!("{}: {e}", f.display()))?;
        out.push(f);
        readme.push_str(&format!("{}: {}\n  {}\n", s.name, s.description, s.chain()));
        if let Some(c) = s.captures.first() {
            readme.push_str(&format!("  capture {c}\n"));
        }
    }
    let f = dir.join("README.txt");
    std::fs::write(&f, readme).map_err(|e| format!("{}: {e}", f.display()))?;
    out.push(f);
    Ok(out)
}

fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

// ---------------------------------------------------------------- the command

/// `nirudaw bass-sounds [--reaper DIR]`: every sound, its chain and what
/// plays here; with `--reaper DIR` the REAPER FX chains written to DIR.
pub fn cli(args: &[String]) -> i32 {
    if let Some(i) = args.iter().position(|a| a == "--reaper") {
        let Some(dir) = args.get(i + 1) else {
            eprintln!("nirudaw: bass-sounds --reaper DIR");
            return 2;
        };
        return match write_reaper(std::path::Path::new(dir)) {
            Ok(files) => {
                println!("{} REAPER FX chains in {dir}", files.len() - 1);
                0
            }
            Err(e) => {
                eprintln!("nirudaw: {e}");
                1
            }
        };
    }
    if let Some(a) = args.first() {
        eprintln!("nirudaw: bass-sounds takes --reaper DIR, not {a:?}");
        return 2;
    }
    for cat in CATEGORIES {
        println!("{cat}");
        for s in all().iter().filter(|s| s.category == *cat) {
            let here = match (s.captures.is_empty(), s.capture_here()) {
                (true, _) => "built-in amp".to_string(),
                (false, Some(c)) => format!("plays {c}"),
                (false, None) => format!(
                    "needs {} (pack {}): LEVIATHAN stands in",
                    s.captures[0],
                    s.pack().unwrap_or("?")
                ),
            };
            println!(
                "  {:<18} {} {}  {}\n    {}\n    {here}",
                s.name,
                s.tuning.name(),
                s.strings,
                nirubass::play::VOICES[s.voice.min(6)],
                s.chain()
            );
        }
    }
    0
}

// ---------------------------------------------------------------- the riff

/// The test riff (the listening set's, NIRUBASS's `examples/listen.rs`)
/// from the lowest open string `low`, as (beat, key, velocity 1..127,
/// length in beats) notes and keyswitches: the open string, a hammer-on,
/// a slide to the octave, a fifth double stop, palm muted eighths, a dead
/// note, the low string left ringing. 16 beats.
pub fn riff(low: u8) -> Vec<(f64, u8, u8, f64)> {
    let mut n = vec![
        (0.0, low, 114, 0.9),
        (1.0, low, 89, 0.9),
        (2.0, low + 1, 102, 0.6),
        (2.5, low + 3, 89, 1.4),
        (4.0, low + 5, 108, 1.0),
        // SLIDE (F#6) into the octave.
        (4.9, 90, 102, 0.2),
        (4.95, low + 12, 102, 2.0),
        (8.0, low, 114, 1.8),
        (8.0, low + 7, 102, 1.8),
        // PALM MUTE (C6) over the eighths.
        (10.0, 84, 102, 1.95),
    ];
    for i in 0..4 {
        n.push((10.0 + 0.5 * i as f64, low, 95 + 6 * (i % 2) as u8, 0.4));
    }
    n.push((12.0, low + 3, 5, 0.3));
    n.push((12.5, low, 127, 3.0));
    n
}

/// The tempo the riff is played at (BPM).
pub const RIFF_BPM: f64 = 76.0;

/// The riff on sound `s` (its own tuning) through NIRUBASS, NIRURIG (as
/// `rig_here`) and the effects, no sends, on its fader: 16 beats at
/// `RIFF_BPM` and a 2 s tail, at 48 kHz, offline. The tests and the level
/// table measure this.
pub fn render_riff(s: &BassSound) -> (Vec<f32>, Vec<f32>) {
    use niruaudio::plugin::{Note, NoteKind, Transport};
    const RATE: f32 = 48000.0;
    let sample = |beat: f64| (beat * 60.0 / RIFF_BPM * RATE as f64).round() as usize;
    let low = nirubass::perform::Layout::new(s.tuning, s.strings).open_key(0);
    let mut events: Vec<(usize, NoteKind)> = Vec::new();
    for (at, key, vel, len) in riff(low) {
        let velocity = vel as f32 / 127.0;
        events.push((sample(at), NoteKind::On { key, velocity }));
        events.push((sample(at + len), NoteKind::Off { key, velocity: 0.0 }));
    }
    events.sort_by_key(|e| e.0);
    let mut chain: Vec<Box<dyn crate::plugins::Slot>> = Vec::new();
    let mut add = |slug: &str, state: &str| {
        if let Some(e) = crate::plugins::find(slug) {
            chain.push(e.instantiate(state, RATE, 512));
        }
    };
    add(crate::bass::SLUG, &s.bass);
    add("nirurig", &s.rig_here());
    for f in s.fx.iter().filter(|f| !f.bypass) {
        add(&f.plugin, &f.state);
    }
    let lat: usize = chain.iter().map(|c| c.latency() as usize).sum();
    let total = sample(16.0) + (2.0 * RATE) as usize + lat;
    let mut l = vec![0.0f32; total];
    let mut r = vec![0.0f32; total];
    let mut at = 0;
    let mut notes = Vec::new();
    while at < total {
        let n = 512.min(total - at);
        notes.clear();
        for (t, kind) in &events {
            if *t >= at && *t < at + n {
                notes.push(Note {
                    offset: (*t - at) as u32,
                    kind: *kind,
                    channel: 0,
                });
            }
        }
        let beats = at as f64 / RATE as f64 * RIFF_BPM / 60.0;
        let tr = Transport {
            offline: true,
            playing: true,
            tempo: RIFF_BPM,
            beats: Some(beats),
            tsig: Some((4, 4)),
            bar_start: Some((beats / 4.0).floor() * 4.0),
        };
        for (k, c) in chain.iter_mut().enumerate() {
            let ns: &[Note] = if k == 0 { &notes } else { &[] };
            c.process(&mut l[at..at + n], &mut r[at..at + n], ns, tr, &[]);
        }
        at += n;
    }
    l.drain(..lat);
    r.drain(..lat);
    let gain = crate::model::db_to_gain(s.volume_db);
    for x in l.iter_mut().chain(r.iter_mut()) {
        *x *= gain;
    }
    (l, r)
}

#[cfg(test)]
#[path = "bass_sounds_tests.rs"]
pub(crate) mod tests;
