//! Roles, styles and their target curves.
//!
//! A target is the long-term average spectrum a well-placed source of a
//! role has in a finished mix of a style: its energy per 1/24 octave band
//! in dB at ten octave anchors (31.5 Hz to 16 kHz), relative (only the
//! shape counts; the analysis lines the measured spectrum up with it over
//! the role's focus range). Pink noise is flat on this scale, so a target
//! that falls 3 dB per octave is a source a little darker than pink.
//!
//! A style is a delta over the NEUTRAL curve of a role family, plus how
//! high the role's low cut sits. The numbers are reasoned from how these
//! genres are mixed, not measured from anyone's records; NOTES.md explains
//! each one. Own styles (`crate::styles`) replace the curve of the roles
//! they learned.
//!
//! The ids (`ROLE_IDS`, `STYLE_IDS`) are stable: NIRUDAW's STRIP KITS and
//! saved projects refer to them. The order is the parameter value in every
//! format: append only, never reorder.

/// The anchor frequencies of every curve.
pub const ANCHORS: [f32; 10] = [
    31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub type Curve = [f32; 10];

/// A role: what the channel is.
#[derive(Clone, Copy, Debug)]
pub struct Role {
    /// The stable id ("guitar_lead").
    pub id: &'static str,
    /// The name on the button ("GUITAR LEAD").
    pub label: &'static str,
    pub family: Family,
    /// The NEUTRAL target.
    pub curve: Curve,
    /// Where the low cut goes (Hz) when there is rumble below it.
    pub hp_hz: f32,
    /// A high cut (Hz) offered when there is fizz far above the target
    /// (0: never; a shelf handles the top).
    pub lp_hz: f32,
    /// The range the level is lined up over and proposals are made in.
    pub focus: (f32, f32),
    /// The most a proposal boosts (dB).
    pub boost_cap: f32,
    /// Whether narrow peaks count as ringing (off for tonal sources whose
    /// peaks are the notes: drones, pads, bass, keys, the mix).
    pub resonances: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Voice,
    Guitar,
    Acoustic,
    Bass,
    Kick,
    Snare,
    Cymbals,
    DrumBus,
    Frame,
    Keys,
    Ambient,
    Mix,
}

#[allow(clippy::too_many_arguments)]
const fn role(
    id: &'static str,
    label: &'static str,
    family: Family,
    curve: Curve,
    hp_hz: f32,
    lp_hz: f32,
    focus: (f32, f32),
    boost_cap: f32,
    resonances: bool,
) -> Role {
    Role {
        id,
        label,
        family,
        curve,
        hp_hz,
        lp_hz,
        focus,
        boost_cap,
        resonances,
    }
}

use Family::*;

// Role indexes (the `role` parameter's values). Append only.
pub const ROLE_VOCAL: usize = 0;
pub const ROLE_SCREAM: usize = 1;
pub const ROLE_CHANT: usize = 2;
pub const ROLE_VOCAL_BUS: usize = 3;
pub const ROLE_GUITAR: usize = 4;
pub const ROLE_GUITAR_LEAD: usize = 5;
pub const ROLE_GUITAR_BUS: usize = 6;
pub const ROLE_ACOUSTIC: usize = 7;
pub const ROLE_BASS: usize = 8;
pub const ROLE_KICK: usize = 9;
pub const ROLE_SNARE: usize = 10;
pub const ROLE_TOMS: usize = 11;
pub const ROLE_OVERHEADS: usize = 12;
pub const ROLE_ROOM: usize = 13;
pub const ROLE_DRUM_BUS: usize = 14;
pub const ROLE_FRAME_DRUM: usize = 15;
pub const ROLE_KEYS: usize = 16;
pub const ROLE_SYNTH: usize = 17;
pub const ROLE_PAD: usize = 18;
pub const ROLE_DRONE: usize = 19;
pub const ROLE_TEXTURE: usize = 20;
pub const ROLE_MIX_BUS: usize = 21;
// 1.20 integration: the STRIP KITS roles the first list had not.
pub const ROLE_PERC: usize = 22;
pub const ROLE_NARRATION: usize = 23;
pub const ROLE_BASS_BUS: usize = 24;

/// Every role, in parameter order.
pub static ROLES: [Role; 25] = [
    // A lead vocal, clean or growled: body from 150 Hz, presence 2-4 kHz,
    // a soft top.
    role(
        "vocal",
        "VOCAL",
        Voice,
        [-30.0, -18.0, -6.0, -2.0, 0.0, 0.0, -2.0, -5.0, -10.0, -17.0],
        80.0,
        0.0,
        (100.0, 12000.0),
        4.0,
        true,
    ),
    // A shriek or scream: little body, the energy at 1-3 kHz.
    role(
        "scream",
        "SCREAM",
        Voice,
        [
            -36.0, -24.0, -12.0, -5.0, -2.0, 0.0, -1.0, -4.0, -10.0, -18.0,
        ],
        110.0,
        0.0,
        (150.0, 12000.0),
        3.5,
        true,
    ),
    // A low chant or choir: warm and round, a dark top.
    role(
        "chant",
        "CHANT",
        Voice,
        [-26.0, -12.0, -3.0, 0.0, 0.0, -2.0, -5.0, -9.0, -14.0, -21.0],
        70.0,
        0.0,
        (80.0, 10000.0),
        4.0,
        true,
    ),
    // Lead, doubles and screams summed.
    role(
        "vocal_bus",
        "VOCAL BUS",
        Voice,
        [-30.0, -17.0, -6.0, -2.0, 0.0, 0.0, -2.0, -5.0, -10.0, -17.0],
        80.0,
        0.0,
        (100.0, 12000.0),
        3.0,
        false,
    ),
    // A distorted rhythm guitar: weight to 120 Hz, the wall at 200 Hz to
    // 2 kHz, falling fast above 5 kHz (fizz is the usual problem).
    role(
        "guitar",
        "GUITAR",
        Guitar,
        [
            -30.0, -12.0, -3.0, -1.0, -1.0, -2.0, -3.0, -6.0, -14.0, -28.0,
        ],
        70.0,
        12000.0,
        (80.0, 10000.0),
        3.5,
        true,
    ),
    // A lead guitar: less low end, a forward middle.
    role(
        "guitar_lead",
        "GUITAR LEAD",
        Guitar,
        [-32.0, -18.0, -7.0, -2.0, 0.0, 0.0, -1.0, -5.0, -12.0, -24.0],
        100.0,
        14000.0,
        (120.0, 10000.0),
        3.5,
        true,
    ),
    // Rhythm guitars summed (left, right, doubles).
    role(
        "guitar_bus",
        "GUITAR BUS",
        Guitar,
        [
            -28.0, -11.0, -3.0, -1.0, -1.0, -2.0, -3.0, -6.0, -13.0, -26.0,
        ],
        60.0,
        14000.0,
        (80.0, 10000.0),
        3.0,
        false,
    ),
    // An acoustic guitar: body at 200 Hz, a long bright top.
    role(
        "acoustic",
        "ACOUSTIC",
        Acoustic,
        [
            -34.0, -20.0, -7.0, -2.0, -1.0, -1.0, -2.0, -4.0, -7.0, -13.0,
        ],
        80.0,
        0.0,
        (100.0, 14000.0),
        4.0,
        true,
    ),
    // A bass guitar or synth bass: flat to 125 Hz, then falling.
    role(
        "bass",
        "BASS",
        Bass,
        [
            -6.0, 0.0, 0.0, -3.0, -6.0, -10.0, -13.0, -17.0, -24.0, -34.0,
        ],
        30.0,
        0.0,
        (40.0, 4000.0),
        4.0,
        false,
    ),
    // A kick: sub and thump at 50-80 Hz, a scooped middle, the beater
    // click at 3-5 kHz.
    role(
        "kick",
        "KICK",
        Kick,
        [
            -3.0, 0.0, -4.0, -10.0, -14.0, -14.0, -11.0, -9.0, -13.0, -22.0,
        ],
        30.0,
        0.0,
        (40.0, 8000.0),
        4.0,
        true,
    ),
    // A snare: body at 200 Hz, crack to 5 kHz.
    role(
        "snare",
        "SNARE",
        Snare,
        [-26.0, -13.0, -3.0, 0.0, -3.0, -5.0, -5.0, -6.0, -9.0, -15.0],
        70.0,
        0.0,
        (100.0, 12000.0),
        4.0,
        true,
    ),
    // Toms: the tone at 80-200 Hz, attack at 3-5 kHz.
    role(
        "toms",
        "TOMS",
        Snare,
        [
            -16.0, -3.0, 0.0, -3.0, -7.0, -10.0, -11.0, -11.0, -15.0, -22.0,
        ],
        45.0,
        0.0,
        (60.0, 8000.0),
        4.0,
        true,
    ),
    // Overheads: cymbals and the kit from above, the top kept open.
    role(
        "overheads",
        "OVERHEADS",
        Cymbals,
        [
            -30.0, -18.0, -10.0, -7.0, -6.0, -6.0, -5.0, -4.0, -5.0, -9.0,
        ],
        120.0,
        0.0,
        (150.0, 16000.0),
        3.0,
        true,
    ),
    // Room mics: the kit in the room, darker and fuller.
    role(
        "room",
        "ROOM",
        Cymbals,
        [
            -22.0, -9.0, -4.0, -3.0, -3.0, -5.0, -6.0, -8.0, -12.0, -19.0,
        ],
        45.0,
        0.0,
        (60.0, 12000.0),
        3.0,
        true,
    ),
    // The whole kit summed.
    role(
        "drum_bus",
        "DRUM BUS",
        DrumBus,
        [-8.0, -1.0, 0.0, -3.0, -6.0, -7.0, -7.0, -7.0, -9.0, -14.0],
        30.0,
        0.0,
        (40.0, 14000.0),
        3.0,
        false,
    ),
    // A frame drum or shaman drum: a deep boom, the skin at 2-4 kHz.
    role(
        "frame_drum",
        "FRAME DRUM",
        Frame,
        [
            -9.0, -1.0, 0.0, -4.0, -9.0, -12.0, -13.0, -13.0, -16.0, -24.0,
        ],
        28.0,
        0.0,
        (35.0, 8000.0),
        4.0,
        true,
    ),
    // Piano, organ, electric piano.
    role(
        "keys",
        "KEYS",
        Keys,
        [
            -24.0, -10.0, -3.0, -1.0, 0.0, -1.0, -3.0, -6.0, -11.0, -18.0,
        ],
        35.0,
        0.0,
        (50.0, 12000.0),
        3.5,
        false,
    ),
    // A lead or poly synth.
    role(
        "synth",
        "SYNTH",
        Keys,
        [-20.0, -8.0, -2.0, -1.0, -1.0, -2.0, -3.0, -5.0, -9.0, -15.0],
        35.0,
        0.0,
        (50.0, 12000.0),
        3.5,
        false,
    ),
    // A pad: soft, full low middle, a dark top.
    role(
        "pad",
        "PAD",
        Ambient,
        [
            -14.0, -5.0, -1.0, 0.0, -1.0, -3.0, -6.0, -10.0, -15.0, -22.0,
        ],
        30.0,
        0.0,
        (40.0, 10000.0),
        3.0,
        false,
    ),
    // A drone: most of it low, the top a faint shimmer.
    role(
        "drone",
        "DRONE",
        Ambient,
        [
            -5.0, -1.0, 0.0, -1.0, -3.0, -6.0, -10.0, -14.0, -19.0, -26.0,
        ],
        22.0,
        0.0,
        (30.0, 8000.0),
        3.0,
        false,
    ),
    // Noise walls, field recordings, metal and machines (death
    // industrial): broad and even.
    role(
        "texture",
        "TEXTURE",
        Ambient,
        [-14.0, -6.0, -2.0, -1.0, -1.0, -2.0, -3.0, -5.0, -8.0, -14.0],
        30.0,
        0.0,
        (40.0, 14000.0),
        3.0,
        true,
    ),
    // The whole mix (or any summed bus): close to the long-term curve of
    // finished rock and metal records, a little darker than pink.
    role(
        "mix_bus",
        "MIX BUS",
        Mix,
        [-4.0, 0.0, 0.0, -1.0, -2.0, -3.0, -4.5, -6.0, -8.5, -13.0],
        22.0,
        0.0,
        (30.0, 16000.0),
        2.5,
        false,
    ),
    // Hand percussion, shakers, rattles, tambourine, bells: little
    // below 150 Hz, the energy in the jingle and the skin at 3-8 kHz.
    // Their peaks are often the sound (bells, jingles): no ringing cuts.
    role(
        "perc",
        "PERC",
        Cymbals,
        [
            -34.0, -24.0, -14.0, -9.0, -7.0, -6.0, -4.0, -3.0, -3.0, -7.0,
        ],
        150.0,
        0.0,
        (150.0, 16000.0),
        3.0,
        false,
    ),
    // Spoken word: closer and drier than a sung vocal, warm at 120-250
    // Hz, presence held back (speech needs no push to read), a soft top.
    role(
        "narration",
        "NARRATION",
        Voice,
        [
            -30.0, -16.0, -5.0, -1.0, 0.0, -1.0, -3.0, -6.0, -11.0, -18.0,
        ],
        75.0,
        0.0,
        (90.0, 10000.0),
        3.0,
        true,
    ),
    // DI and amp summed: the bass with a little more of the amp's growl
    // at 700 Hz to 1.5 kHz.
    role(
        "bass_bus",
        "BASS BUS",
        Bass,
        [-6.0, 0.0, 0.0, -2.0, -5.0, -8.0, -11.0, -15.0, -22.0, -32.0],
        28.0,
        0.0,
        (35.0, 6000.0),
        3.0,
        false,
    ),
];

/// The role ids in parameter order.
pub const ROLE_IDS: [&str; 25] = [
    "vocal",
    "scream",
    "chant",
    "vocal_bus",
    "guitar",
    "guitar_lead",
    "guitar_bus",
    "acoustic",
    "bass",
    "kick",
    "snare",
    "toms",
    "overheads",
    "room",
    "drum_bus",
    "frame_drum",
    "keys",
    "synth",
    "pad",
    "drone",
    "texture",
    "mix_bus",
    "perc",
    "narration",
    "bass_bus",
];

/// The role names as parameter options (hosts show these).
pub const ROLE_NAMES: &[&str] = &[
    "Vocal",
    "Scream",
    "Chant",
    "Vocal Bus",
    "Guitar",
    "Guitar Lead",
    "Guitar Bus",
    "Acoustic",
    "Bass",
    "Kick",
    "Snare",
    "Toms",
    "Overheads",
    "Room",
    "Drum Bus",
    "Frame Drum",
    "Keys",
    "Synth",
    "Pad",
    "Drone",
    "Texture",
    "Mix Bus",
    "Perc",
    "Narration",
    "Bass Bus",
];

// Style indexes (the `style` parameter's values). Append only.
pub const STYLE_NEUTRAL: usize = 0;
pub const STYLE_BLACK_METAL: usize = 1;
pub const STYLE_DOOM: usize = 2;
pub const STYLE_POST_BLACK: usize = 3;
pub const STYLE_DARK_AMBIENT: usize = 4;
pub const STYLE_AMBIENT: usize = 5;
pub const STYLE_PAGAN: usize = 6;
/// An own style, named in the `own_style` text (`crate::styles`).
pub const STYLE_OWN: usize = 7;

pub const STYLE_IDS: [&str; 8] = [
    "neutral",
    "black_metal",
    "doom",
    "post_black",
    "dark_ambient",
    "ambient",
    "pagan",
    "own",
];

pub const STYLE_NAMES: &[&str] = &[
    "Neutral",
    "Black Metal",
    "Doom / Death-Doom",
    "Post-Black",
    "Dark Ambient / Death Industrial",
    "Ambient",
    "Pagan / Ritual",
    "Own",
];

/// The style buttons: one or two lines.
pub const STYLE_LABELS: [(&str, &str); 8] = [
    ("NEUTRAL", ""),
    ("BLACK METAL", ""),
    ("DOOM", "DEATH-DOOM"),
    ("POST-BLACK", ""),
    ("DARK AMBIENT", "DEATH INDUSTRIAL"),
    ("AMBIENT", ""),
    ("PAGAN", "RITUAL"),
    ("OWN", ""),
];

/// How a style moves a role family's curve, and its low cut.
struct Style {
    /// The low cut of every role is multiplied by this.
    hp: f32,
    deltas: [(Family, Curve); 12],
}

const Z: Curve = [0.0; 10];

/// The built-in styles after NEUTRAL (index 1 to 6). See NOTES.md.
static STYLES: [Style; 6] = [
    // BLACK METAL: cold, thin and bright. Less low body everywhere, the
    // energy in the upper middle (buzzsaw guitars, shrieks with bite,
    // clicky kicks, thin bright snares), fizz above 8 kHz held back
    // rather than pushed (raw is the sound, not the problem).
    Style {
        hp: 1.25,
        deltas: [
            (
                Voice,
                [-4.0, -4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 1.5, 0.0, -1.0],
            ),
            (
                Guitar,
                [-4.0, -4.0, -3.0, -1.0, 0.5, 1.0, 1.5, 1.0, -1.0, -2.0],
            ),
            (
                Acoustic,
                [-2.0, -2.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0],
            ),
            (Bass, [-1.0, -1.0, 0.0, 0.0, 1.0, 1.5, 1.0, 0.5, 0.0, 0.0]),
            (Kick, [-3.0, -2.0, -1.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0, 0.0]),
            (
                Snare,
                [-3.0, -2.0, -1.0, -1.0, 0.0, 0.0, 1.0, 2.0, 1.0, 0.0],
            ),
            (
                Cymbals,
                [-2.0, -2.0, -1.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            ),
            (
                DrumBus,
                [-2.0, -2.0, -1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 1.0, 0.0],
            ),
            (Frame, Z),
            (Keys, [-2.0, -2.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]),
            (
                Ambient,
                [-2.0, -2.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ),
            (Mix, [-3.0, -2.0, -1.0, -1.0, 0.0, 0.0, 0.5, 1.0, 0.5, 0.0]),
        ],
    },
    // DOOM / DEATH-DOOM: heavy, warm and dark. More weight at 60-250 Hz
    // (guitar wall, growl body, deep snare, big kick sub), a softer top;
    // the bass keeps its growl at 1 kHz so it reads under the guitars.
    Style {
        hp: 0.8,
        deltas: [
            (
                Voice,
                [1.0, 2.0, 2.0, 1.5, 0.5, 0.0, -0.5, -1.0, -2.0, -3.0],
            ),
            (
                Guitar,
                [2.0, 3.0, 2.5, 1.5, 0.0, -1.0, -1.0, -1.5, -3.0, -5.0],
            ),
            (
                Acoustic,
                [0.0, 1.0, 1.5, 1.0, 0.0, 0.0, -0.5, -1.0, -2.0, -3.0],
            ),
            (Bass, [2.0, 2.0, 1.5, 0.0, -0.5, 0.5, 0.5, 0.0, -1.0, -2.0]),
            (
                Kick,
                [2.0, 2.0, 1.0, 0.0, -1.0, -1.0, -1.0, 0.0, -1.0, -2.0],
            ),
            (
                Snare,
                [1.0, 1.0, 2.0, 1.0, 0.0, -0.5, -1.0, -1.0, -1.0, -2.0],
            ),
            (
                Cymbals,
                [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, -1.0, -1.0, -2.0, -2.0],
            ),
            (
                DrumBus,
                [2.0, 2.0, 1.0, 0.5, 0.0, -0.5, -1.0, -1.0, -1.5, -2.0],
            ),
            (Frame, [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0]),
            (Keys, [1.0, 1.0, 1.0, 0.5, 0.0, 0.0, -0.5, -1.0, -2.0, -3.0]),
            (
                Ambient,
                [2.0, 1.5, 1.0, 0.5, 0.0, 0.0, -0.5, -1.0, -2.0, -3.0],
            ),
            (Mix, [2.0, 2.0, 1.5, 1.0, 0.0, -0.5, -1.0, -1.5, -2.0, -3.0]),
        ],
    },
    // POST-BLACK: wide and lush. Close to black metal in the lows, but
    // the top is open shimmer instead of buzz (tremolo guitars with air,
    // clean parts, pads); nothing pushed at 2-4 kHz.
    Style {
        hp: 1.1,
        deltas: [
            (
                Voice,
                [-2.0, -2.0, -1.0, -1.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5],
            ),
            (
                Guitar,
                [-2.0, -2.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0],
            ),
            (
                Acoustic,
                [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5],
            ),
            (Bass, Z),
            (Kick, [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.5, 1.0, 0.0]),
            (Snare, [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 0.5]),
            (
                Cymbals,
                [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5],
            ),
            (
                DrumBus,
                [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            ),
            (Frame, Z),
            (Keys, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5]),
            (Ambient, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5]),
            (Mix, [-1.0, -1.0, -0.5, -0.5, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5]),
        ],
    },
    // DARK AMBIENT / DEATH INDUSTRIAL: deep, dark and close. More sub and
    // low end under everything, the top rolled away; voices and guitars
    // keep a forward, gritty middle (distorted shouts, metal, machines).
    Style {
        hp: 0.75,
        deltas: [
            (Voice, [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, -1.0, -3.0, -5.0]),
            (
                Guitar,
                [1.0, 1.0, 1.0, 0.5, 0.0, 0.0, 0.0, -1.0, -3.0, -5.0],
            ),
            (
                Acoustic,
                [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, -1.0, -2.0, -3.0, -4.0],
            ),
            (Bass, [2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.0, -3.0]),
            (Kick, [2.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.0, -2.0, -3.0]),
            (
                Snare,
                [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, -1.0, -2.0, -2.0, -3.0],
            ),
            (
                Cymbals,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.0, -3.0, -4.0],
            ),
            (
                DrumBus,
                [2.0, 1.0, 0.5, 0.0, 0.0, 0.0, -1.0, -1.5, -2.5, -3.0],
            ),
            (
                Frame,
                [2.0, 1.5, 1.0, 0.0, 0.0, 0.0, -0.5, -1.0, -2.0, -3.0],
            ),
            (Keys, [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.0, -3.0, -4.0]),
            (
                Ambient,
                [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, -0.5, -1.5, -3.0, -5.0],
            ),
            (Mix, [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, -0.5, -1.5, -3.0, -4.0]),
        ],
    },
    // AMBIENT: open, airy and smooth. Softer at 2-4 kHz (nothing that
    // stings over long listening), more air above 8 kHz on voices, keys,
    // pads and cymbals.
    Style {
        hp: 1.0,
        deltas: [
            (
                Voice,
                [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 1.0, 2.0],
            ),
            (
                Guitar,
                [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.5, 1.5],
            ),
            (
                Acoustic,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.5, -1.0, 0.5, 1.5],
            ),
            (Bass, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, -1.0, -1.0]),
            (Kick, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, -1.0, -1.0]),
            (Snare, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.0, 0.0]),
            (
                Cymbals,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.5, 1.0],
            ),
            (
                DrumBus,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.0, 0.5],
            ),
            (Frame, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.0, 0.0]),
            (Keys, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.5, -1.0, 1.0, 2.0]),
            (
                Ambient,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.5, -1.0, 1.0, 2.0],
            ),
            (Mix, [0.0, 0.0, 0.0, 0.0, 0.0, -0.5, -1.0, -1.0, 0.5, 1.5]),
        ],
    },
    // PAGAN / RITUAL: organic and earthy. Warm low middle (chant body,
    // acoustic instruments, the drum's shell), the frame drum's boom and
    // its skin slap at 2-4 kHz, a soft top.
    Style {
        hp: 0.85,
        deltas: [
            (
                Voice,
                [0.0, 1.0, 2.0, 1.5, 0.5, 0.0, -0.5, -1.0, -1.0, -2.0],
            ),
            (
                Guitar,
                [0.0, 1.0, 1.0, 1.0, 0.0, 0.0, -0.5, -1.0, -2.0, -3.0],
            ),
            (
                Acoustic,
                [0.0, 1.0, 1.5, 1.0, 0.0, 0.0, 0.0, -0.5, -1.0, -1.5],
            ),
            (Bass, [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, -2.0]),
            (Kick, [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -2.0]),
            (Snare, [0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0]),
            (
                Cymbals,
                [0.0, 0.0, 0.0, 1.0, 0.5, 0.0, 0.0, -0.5, -1.0, -1.5],
            ),
            (
                DrumBus,
                [1.0, 1.5, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, -1.0, -1.5],
            ),
            (Frame, [1.5, 2.0, 1.0, 0.0, -0.5, 0.0, 0.5, 1.0, 0.0, -1.0]),
            (Keys, [0.0, 0.5, 1.0, 1.0, 0.0, 0.0, -0.5, -1.0, -1.5, -2.0]),
            (
                Ambient,
                [1.0, 1.0, 1.0, 0.5, 0.0, 0.0, -0.5, -1.0, -1.5, -2.0],
            ),
            (Mix, [1.0, 1.5, 1.5, 1.0, 0.0, 0.0, -0.5, -1.0, -1.5, -2.0]),
        ],
    },
];

/// The role with index `i` (clamped).
pub fn role_at(i: usize) -> &'static Role {
    &ROLES[i.min(ROLES.len() - 1)]
}

/// A role's index from its id (also "bus" for the mix bus and the
/// option names hosts show, any case).
pub fn role_index(id: &str) -> Option<usize> {
    let t = id.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    if t == "bus" || t == "mix" || t == "master" {
        return Some(ROLE_MIX_BUS);
    }
    match t.as_str() {
        "tom" => return Some(ROLE_TOMS),
        "percussion" => return Some(ROLE_PERC),
        "spoken" | "speech" => return Some(ROLE_NARRATION),
        _ => {}
    }
    ROLE_IDS.iter().position(|r| *r == t)
}

/// A style's index from its id (or its option name, any case).
pub fn style_index(id: &str) -> Option<usize> {
    let t = id.trim().to_ascii_lowercase();
    if let Some(i) = STYLE_NAMES.iter().position(|n| n.to_ascii_lowercase() == t) {
        return Some(i);
    }
    let t = t.replace([' ', '-', '/'], "_");
    let t = t
        .split('_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    match t.as_str() {
        "death_doom" | "doom_death_doom" => return Some(STYLE_DOOM),
        "death_industrial" | "dark_ambient_death_industrial" => return Some(STYLE_DARK_AMBIENT),
        "ritual" | "pagan_ritual" => return Some(STYLE_PAGAN),
        "blackmetal" => return Some(STYLE_BLACK_METAL),
        "postblack" => return Some(STYLE_POST_BLACK),
        _ => {}
    }
    STYLE_IDS.iter().position(|s| *s == t)
}

/// The built-in target of `role` in built-in style `style` (OWN counts as
/// NEUTRAL here; `styles::target` looks own styles up).
pub fn builtin_curve(role: usize, style: usize) -> Curve {
    let r = role_at(role);
    let mut c = r.curve;
    if (1..=STYLES.len()).contains(&style) {
        let s = &STYLES[style - 1];
        if let Some((_, d)) = s.deltas.iter().find(|(f, _)| *f == r.family) {
            for (a, b) in c.iter_mut().zip(d) {
                *a += b;
            }
        }
    }
    c
}

/// The low cut frequency of `role` in built-in style `style`.
pub fn hp_hz(role: usize, style: usize) -> f32 {
    let m = if (1..=STYLES.len()).contains(&style) {
        STYLES[style - 1].hp
    } else {
        1.0
    };
    role_at(role).hp_hz * m
}

/// A curve's value at `f` (linear in log frequency between the anchors;
/// below and above them it goes on with the slope of the outer pair, at
/// most 12 dB per octave down).
pub fn curve_at(c: &Curve, f: f32) -> f32 {
    let n = ANCHORS.len();
    let f = f.max(1.0);
    if f <= ANCHORS[0] {
        let slope = (c[1] - c[0]).clamp(0.0, 12.0);
        return c[0] + (f / ANCHORS[0]).log2() * slope;
    }
    if f >= ANCHORS[n - 1] {
        let slope = (c[n - 1] - c[n - 2]).clamp(-12.0, 0.0);
        return c[n - 1] + (f / ANCHORS[n - 1]).log2() * slope;
    }
    let i = (0..n - 1).rfind(|i| ANCHORS[*i] <= f).unwrap_or(0);
    let t = (f / ANCHORS[i]).log2() / (ANCHORS[i + 1] / ANCHORS[i]).log2();
    c[i] + (c[i + 1] - c[i]) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::PARAMS;

    #[test]
    fn ids_names_and_roles_line_up() {
        assert_eq!(ROLES.len(), ROLE_IDS.len());
        assert_eq!(ROLES.len(), ROLE_NAMES.len());
        for (i, r) in ROLES.iter().enumerate() {
            assert_eq!(r.id, ROLE_IDS[i]);
            assert_eq!(role_index(r.id), Some(i));
            assert_eq!(role_index(ROLE_NAMES[i]), Some(i), "{}", ROLE_NAMES[i]);
            assert!(r.focus.0 < r.focus.1 && r.hp_hz > 10.0);
        }
        assert_eq!(STYLE_IDS.len(), STYLE_NAMES.len());
        for (i, s) in STYLE_IDS.iter().enumerate() {
            assert_eq!(style_index(s), Some(i));
            assert_eq!(style_index(STYLE_NAMES[i]), Some(i));
        }
        assert_eq!(style_index("death-doom"), Some(STYLE_DOOM));
        assert_eq!(style_index("Death Industrial"), Some(STYLE_DARK_AMBIENT));
        assert_eq!(role_index("bus"), Some(ROLE_MIX_BUS));
        assert_eq!(role_index("GUITAR LEAD"), Some(ROLE_GUITAR_LEAD));
        // The parameters offer exactly these.
        assert_eq!(PARAMS[crate::params::ROLE].max as usize + 1, ROLES.len());
        assert_eq!(
            PARAMS[crate::params::STYLE].max as usize + 1,
            STYLE_IDS.len()
        );
    }

    /// The stable ids: other code (STRIP KITS) and projects keep them.
    #[test]
    fn ids_are_stable() {
        assert_eq!(ROLE_IDS[ROLE_GUITAR], "guitar");
        assert_eq!(ROLE_IDS[ROLE_FRAME_DRUM], "frame_drum");
        assert_eq!(ROLE_IDS[ROLE_MIX_BUS], "mix_bus");
        assert_eq!(ROLE_IDS[ROLE_PERC], "perc");
        assert_eq!(ROLE_IDS[ROLE_NARRATION], "narration");
        assert_eq!(ROLE_IDS[ROLE_BASS_BUS], "bass_bus");
        assert_eq!(role_index("tom"), Some(ROLE_TOMS));
        assert_eq!(STYLE_IDS[STYLE_BLACK_METAL], "black_metal");
        assert_eq!(STYLE_IDS[STYLE_PAGAN], "pagan");
        assert_eq!(STYLE_IDS[STYLE_OWN], "own");
    }

    #[test]
    fn every_style_has_every_family_once_and_moves_gently() {
        let fams = [
            Voice, Guitar, Acoustic, Bass, Kick, Snare, Cymbals, DrumBus, Frame, Keys, Ambient, Mix,
        ];
        for s in &STYLES {
            for f in fams {
                assert_eq!(s.deltas.iter().filter(|(g, _)| *g == f).count(), 1);
            }
            for (_, d) in &s.deltas {
                assert!(d.iter().all(|v| v.abs() <= 5.0));
            }
        }
        // Styles differ from neutral and from each other for guitars.
        for a in 0..7 {
            for b in a + 1..7 {
                let (x, y) = (builtin_curve(ROLE_GUITAR, a), builtin_curve(ROLE_GUITAR, b));
                let d = x
                    .iter()
                    .zip(&y)
                    .map(|(p, q)| (p - q).abs())
                    .fold(0.0, f32::max);
                assert!(d >= 1.0, "styles {a} and {b}");
            }
        }
    }

    #[test]
    fn curves_interpolate_and_fall_outside() {
        let c = ROLES[ROLE_VOCAL].curve;
        assert_eq!(curve_at(&c, 1000.0), 0.0);
        assert!((curve_at(&c, 1414.2) - -1.0).abs() < 0.01);
        assert!(curve_at(&c, 20.0) < c[0]);
        assert!(curve_at(&c, 20000.0) < c[9]);
    }
}
