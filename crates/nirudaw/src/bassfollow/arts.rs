//! 1.12.0 bass-follow: the articulations BASS FOLLOW writes for NIRUBASS
//! and the velocities it plays them with. One table, so a change in
//! NIRUBASS's keyswitches is made here and nowhere else.
//!
//! NIRUBASS 0.1.0 (`nirubass::play`, the KS_ constants): the keyswitches
//! sit at C6 and up, far above anything a bass plays. A keyswitch note
//! is held while the note it shapes starts (SLIDE OUT: while it ends),
//! so BASS FOLLOW writes it with the same start and length as its note,
//! as the note menu's ARTICULATION does. HAMMER and SLIDE play from the
//! note still held: the note before is held a 32nd into the next.
use super::Art;

/// One articulation: the keyswitch (a MIDI key) and its short name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub art: Art,
    pub key: u8,
    pub name: &'static str,
}

/// The keyswitches BASS FOLLOW uses (C6 = 84 with C4 = 60).
///
/// | Articulation | Key | Note |
/// |---|---|---|
/// | PALM MUTE | 84 | C6 |
/// | DEAD NOTE | 85 | C#6 |
/// | HARMONIC | 86 | D6 |
/// | HAMMER / PULL | 87 | D#6 |
/// | SLIDE OUT | 89 | F6 |
/// | SLIDE (from the note held) | 90 | F#6 |
pub const SWITCHES: [Switch; 6] = [
    Switch {
        art: Art::Palm,
        key: 84,
        name: "PALM MUTE",
    },
    Switch {
        art: Art::Dead,
        key: 85,
        name: "DEAD NOTE",
    },
    Switch {
        art: Art::Harmonic,
        key: 86,
        name: "HARMONIC",
    },
    Switch {
        art: Art::Legato,
        key: 87,
        name: "HAMMER / PULL",
    },
    Switch {
        art: Art::SlideOut,
        key: 89,
        name: "SLIDE OUT",
    },
    Switch {
        art: Art::Slide,
        key: 90,
        name: "SLIDE",
    },
];

/// The lowest keyswitch: every key from here up shapes notes and never
/// sounds.
pub const LOWEST: u8 = 84;

/// How far a note is held into the next one it slides or hammers into
/// (beats, a 32nd).
pub const HOLD_INTO: f64 = 1.0 / 32.0;
/// A keyswitch's velocity.
pub const VELOCITY: u8 = 100;

/// The keyswitch of `art` (None: a plain note has none).
pub fn key(art: Art) -> Option<u8> {
    SWITCHES.iter().find(|s| s.art == art).map(|s| s.key)
}

/// The articulation a keyswitch key stands for (None: a played note,
/// or a switch BASS FOLLOW does not write).
pub fn of_key(key: u8) -> Option<Art> {
    SWITCHES.iter().find(|s| s.key == key).map(|s| s.art)
}

/// The short name of `art` (the preview's marks, the CLI's list).
pub fn name(art: Art) -> &'static str {
    SWITCHES
        .iter()
        .find(|s| s.art == art)
        .map(|s| s.name)
        .unwrap_or("")
}

// ------------------------------------------------------------ velocities

/// The velocity conventions: a plain note, the first note of a chord or
/// one on a kick (dug in), a palm-muted chug, a re-strike under a held
/// chord, a passing note, a fill's first and last note.
pub const PLAIN: f32 = 96.0;
pub const ACCENT: f32 = 110.0;
pub const CHUG: f32 = 100.0;
pub const RESTRIKE: f32 = 90.0;
pub const PASSING: f32 = 84.0;
pub const FILL_FROM: f32 = 86.0;
pub const FILL_TO: f32 = 106.0;
/// DOOM HOLD's long notes: hard, so the string rings.
pub const HOLD: f32 = 112.0;
