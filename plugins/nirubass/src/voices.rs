//! The seven basses: scale, pickups and their coils, strings, how the
//! notes decay, the body and the neck, and the hands that play them.
use crate::perform::Style;

/// Which recorded attacks a voice's plucks use (`transients`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attack {
    Finger,
    Pick,
    Jazz,
    Flat,
}

/// One magnetic pickup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pickup {
    /// Distance from the bridge as a fraction of the scale, under the
    /// lowest and the highest string (a P-Bass's split coil sits further
    /// from the bridge under the E and A strings).
    pub pos_low: f32,
    pub pos_high: f32,
    /// The coil's resonance with a cable (Hz) and its Q.
    pub coil_hz: f32,
    pub coil_q: f32,
    /// How much the magnet's field bends the signal (pole pieces close
    /// to the strings): 0 is linear.
    pub nonlinear: f32,
    /// A peak in the mids (growl): Hz, Q, dB.
    pub peak: (f32, f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceSpec {
    pub name: &'static str,
    pub style: Style,
    /// Scale length in inches.
    pub scale_in: f32,
    pub flat: bool,
    pub fretless: bool,
    /// Neck and bridge pickup; `pickups` 1 is the neck one only.
    pub neck: Pickup,
    pub bridge: Pickup,
    pub pickups: usize,
    /// The blend the voice is built around (0 neck, 1 bridge).
    pub blend: f32,
    /// Fundamental decay (T60, seconds) of an open E string and of the
    /// partials near 2.5 kHz.
    pub t60_low: f32,
    pub t60_high: f32,
    /// Fret contact: the clearance (in pluck units) and how much of the
    /// swing past it stays (0 hard stop, 1 no fret).
    pub clearance: f32,
    pub contact: f32,
    /// The clank of a string on the frets, in the output.
    pub clank: f32,
    pub attack: Attack,
    /// The recorded attack's peak next to the note's (as measured in the
    /// recordings: about 0.05 for fingers, 0.25 for a pick).
    pub attack_level: f32,
    /// Finger or pick width in ms at full and at no velocity.
    pub width_ms: (f32, f32),
    /// The body and the neck: a low shelf (the fundamental's weight) and
    /// a peak (Hz, Q, dB).
    pub body: [(f32, f32, f32); 2],
    /// The neck's dead spot: Hz and how much shorter a note there rings.
    pub neck_mode: (f32, f32),
    /// Pluck position the voice is played at (fraction of the scale).
    pub position: f32,
    /// The output level that brings every voice to the same loudness.
    pub gain: f32,
}

const P_PICKUP: Pickup = Pickup {
    pos_low: 0.185,
    pos_high: 0.165,
    coil_hz: 3300.0,
    coil_q: 1.3,
    nonlinear: 0.05,
    peak: (250.0, 0.8, 1.5),
};

const J_NECK: Pickup = Pickup {
    pos_low: 0.168,
    pos_high: 0.168,
    coil_hz: 5600.0,
    coil_q: 2.0,
    nonlinear: 0.05,
    peak: (700.0, 0.9, 0.0),
};

const J_BRIDGE: Pickup = Pickup {
    pos_low: 0.104,
    pos_high: 0.104,
    coil_hz: 6000.0,
    coil_q: 2.1,
    nonlinear: 0.07,
    peak: (1100.0, 1.0, 2.5),
};

const RIC_NECK: Pickup = Pickup {
    pos_low: 0.205,
    pos_high: 0.205,
    coil_hz: 4200.0,
    coil_q: 1.4,
    nonlinear: 0.05,
    peak: (500.0, 0.9, 1.0),
};

/// The bridge "toaster" sits right at the bridge: thin, nasal, biting.
const RIC_BRIDGE: Pickup = Pickup {
    pos_low: 0.052,
    pos_high: 0.052,
    coil_hz: 6000.0,
    coil_q: 2.2,
    nonlinear: 0.16,
    peak: (1400.0, 1.2, 4.0),
};

pub const VOICES: [VoiceSpec; 7] = [
    // P-BASS FINGER: round and heavy.
    VoiceSpec {
        name: "P-Bass Finger",
        style: Style::Finger,
        scale_in: 34.0,
        flat: false,
        fretless: false,
        neck: P_PICKUP,
        bridge: P_PICKUP,
        pickups: 1,
        blend: 0.0,
        t60_low: 13.0,
        t60_high: 0.2,
        clearance: 0.85,
        contact: 0.35,
        clank: 0.25,
        attack: Attack::Finger,
        attack_level: 0.05,
        width_ms: (2.2, 5.0),
        body: [(70.0, 0.7, 4.0), (180.0, 1.5, 0.8)],
        neck_mode: (138.0, 0.35),
        position: 0.20,
        gain: 1.0,
    },
    // P-BASS PICK: click and drive.
    VoiceSpec {
        name: "P-Bass Pick",
        style: Style::Pick,
        scale_in: 34.0,
        flat: false,
        fretless: false,
        neck: P_PICKUP,
        bridge: P_PICKUP,
        pickups: 1,
        blend: 0.0,
        t60_low: 12.0,
        t60_high: 0.18,
        clearance: 0.85,
        contact: 0.3,
        clank: 0.35,
        attack: Attack::Pick,
        attack_level: 0.2,
        width_ms: (0.7, 1.6),
        body: [(70.0, 0.7, 4.0), (180.0, 1.5, 0.8)],
        neck_mode: (138.0, 0.35),
        position: 0.15,
        gain: 0.62,
    },
    // RICKENBACKER FINGER: growly treble.
    VoiceSpec {
        name: "Rickenbacker Finger",
        style: Style::Finger,
        scale_in: 33.25,
        flat: false,
        fretless: false,
        neck: RIC_NECK,
        bridge: RIC_BRIDGE,
        pickups: 2,
        blend: 0.6,
        t60_low: 11.0,
        t60_high: 0.16,
        clearance: 0.75,
        contact: 0.3,
        clank: 0.45,
        attack: Attack::Finger,
        attack_level: 0.06,
        width_ms: (1.8, 4.2),
        body: [(70.0, 0.7, 4.0), (230.0, 1.4, 1.5)],
        neck_mode: (150.0, 0.25),
        position: 0.16,
        gain: 0.79,
    },
    // RICKENBACKER PICK: rasp and bite.
    VoiceSpec {
        name: "Rickenbacker Pick",
        style: Style::Pick,
        scale_in: 33.25,
        flat: false,
        fretless: false,
        neck: RIC_NECK,
        bridge: RIC_BRIDGE,
        pickups: 2,
        blend: 0.7,
        t60_low: 10.5,
        t60_high: 0.18,
        clearance: 0.75,
        contact: 0.25,
        clank: 0.55,
        attack: Attack::Pick,
        attack_level: 0.18,
        width_ms: (0.55, 1.2),
        body: [(70.0, 0.7, 4.0), (230.0, 1.4, 1.5)],
        neck_mode: (150.0, 0.25),
        position: 0.09,
        gain: 0.42,
    },
    // JAZZ BASS: bridge pickup growl.
    VoiceSpec {
        name: "Jazz Bass",
        style: Style::Finger,
        scale_in: 34.0,
        flat: false,
        fretless: false,
        neck: J_NECK,
        bridge: J_BRIDGE,
        pickups: 2,
        blend: 0.65,
        t60_low: 12.0,
        t60_high: 0.6,
        clearance: 0.85,
        contact: 0.35,
        clank: 0.3,
        attack: Attack::Jazz,
        attack_level: 0.25,
        width_ms: (1.0, 2.6),
        body: [(70.0, 0.7, 4.0), (300.0, 1.2, -1.0)],
        neck_mode: (131.0, 0.3),
        position: 0.13,
        gain: 0.52,
    },
    // P-BASS FLATWOUND: dark, thuddy, short.
    VoiceSpec {
        name: "P-Bass Flatwound",
        style: Style::Finger,
        scale_in: 34.0,
        flat: true,
        fretless: false,
        neck: P_PICKUP,
        bridge: P_PICKUP,
        pickups: 1,
        blend: 0.0,
        t60_low: 11.0,
        t60_high: 0.12,
        clearance: 0.95,
        contact: 0.5,
        clank: 0.08,
        attack: Attack::Flat,
        attack_level: 0.12,
        width_ms: (2.4, 5.0),
        body: [(70.0, 0.7, 1.0), (170.0, 1.5, 1.0)],
        neck_mode: (138.0, 0.35),
        position: 0.24,
        gain: 1.22,
    },
    // FRETLESS: mwah and glides.
    VoiceSpec {
        name: "Fretless",
        style: Style::Finger,
        scale_in: 34.0,
        flat: false,
        fretless: true,
        neck: J_NECK,
        bridge: J_BRIDGE,
        pickups: 2,
        blend: 0.55,
        t60_low: 10.0,
        t60_high: 0.11,
        clearance: 10.0,
        contact: 1.0,
        clank: 0.0,
        attack: Attack::Finger,
        attack_level: 0.05,
        width_ms: (2.4, 5.0),
        body: [(70.0, 0.7, 4.0), (240.0, 1.2, 1.0)],
        neck_mode: (131.0, 0.25),
        position: 0.15,
        gain: 0.66,
    },
];

pub const NAMES: [&str; 7] = [
    VOICES[0].name,
    VOICES[1].name,
    VOICES[2].name,
    VOICES[3].name,
    VOICES[4].name,
    VOICES[5].name,
    VOICES[6].name,
];
