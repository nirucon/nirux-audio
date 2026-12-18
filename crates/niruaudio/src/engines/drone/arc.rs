//! The Arc (NIRUDRONE 2.0): a form over minutes that turns the drone into
//! a piece. Each form is a set of slow curves (lanes) over the piece's
//! position 0..1: brightness, level, motion, the layers coming and going,
//! a generated fifth that glides in and moves, the sub dropping a step,
//! freezes, how often events come and how far away it all is; plus a few
//! breaks (the upper layers hold their breath) and silences, and the named
//! moments the editor shows ("next: the sub drops a step").
//!
//! Everything here is a pure function of the form, the seed and the
//! position, so a host that starts in the middle of a song lands in the
//! right place of the form, and a bounce plays what playback played.
use super::dsp::hash32;

/// The lanes of a form.
pub const L_BRIGHT: usize = 0;
pub const L_LEVEL: usize = 1;
pub const L_MOTION: usize = 2;
pub const L_EVENTS: usize = 3;
pub const L_HARM: usize = 4;
pub const L_SUB: usize = 5;
pub const L_AIR: usize = 6;
pub const L_METAL: usize = 7;
pub const L_GRAIN: usize = 8;
pub const L_CHOIR: usize = 9;
pub const L_ABYSS: usize = 10;
pub const L_STRINGS: usize = 11;
pub const L_WEATHER: usize = 12;
pub const L_FIFTH: usize = 13;
pub const L_DROP: usize = 14;
pub const L_FREEZE: usize = 15;
pub const L_SPACE: usize = 16;
/// The generated voice's interval above the lowest note (semitones,
/// moved onto the scale), a step lane.
pub const L_GEN: usize = 17;
pub const LANES: usize = 18;

/// What a lane is when a form leaves it out.
const NEUTRAL: [f32; LANES] = [
    0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 7.0,
];

type Pts = &'static [(f32, f32)];

/// A break (the upper layers hold their breath) or a silence (the dry
/// drone stops, the space rings on), at a position, for some seconds.
#[derive(Clone, Copy)]
pub struct Gap {
    pub at: f32,
    pub secs: f32,
    pub silence: bool,
}

pub struct Form {
    pub name: &'static str,
    pub lanes: [Pts; LANES],
    pub gaps: &'static [Gap],
    /// Named moments (position, words) for the editor's timeline.
    pub marks: &'static [(f32, &'static str)],
}

const N: Pts = &[];

const fn gap(at: f32, secs: f32) -> Gap {
    Gap {
        at,
        secs,
        silence: false,
    }
}

const fn hush(at: f32, secs: f32) -> Gap {
    Gap {
        at,
        secs,
        silence: true,
    }
}

/// The forms, by the Arc parameter (index 0, Off, has none).
pub static FORMS: [Form; 5] = [
    // Descent: from a full drone down into the dark and into silence.
    Form {
        name: "Descent",
        lanes: [
            &[
                (0.0, 0.3),
                (0.3, 0.2),
                (0.6, -0.5),
                (0.85, -1.3),
                (1.0, -1.8),
            ],
            &[
                (0.0, -14.0),
                (0.07, 0.0),
                (0.82, 0.0),
                (0.93, -4.0),
                (1.0, -40.0),
            ],
            &[(0.0, 0.0), (0.4, 0.12), (0.75, 0.0), (1.0, -0.25)],
            &[(0.0, 0.6), (0.4, 1.6), (0.7, 1.0), (1.0, 0.3)],
            &[(0.0, 1.0), (0.72, 1.0), (0.85, 0.55), (1.0, 0.4)],
            &[(0.0, 0.8), (0.4, 1.0), (1.0, 1.15)],
            &[(0.0, 1.0), (0.6, 1.0), (0.85, 0.5), (1.0, 0.35)],
            &[(0.0, 1.0), (0.5, 1.2), (0.8, 0.5), (1.0, 0.3)],
            &[(0.0, 0.5), (0.55, 1.0), (0.85, 1.3), (1.0, 0.6)],
            &[(0.0, 0.0), (0.3, 0.0), (0.42, 1.0), (0.7, 1.0), (0.85, 0.3)],
            &[(0.0, 0.3), (0.6, 0.5), (0.82, 1.4), (1.0, 1.6)],
            &[(0.0, 0.0), (0.5, 0.0), (0.62, 1.0), (0.85, 0.6), (1.0, 0.2)],
            &[(0.0, 0.6), (1.0, 1.0)],
            &[
                (0.0, 0.0),
                (0.15, 0.0),
                (0.27, 0.8),
                (0.68, 0.8),
                (0.8, 0.0),
            ],
            &[(0.0, 0.0), (0.45, 0.0), (0.52, 1.0)],
            &[(0.0, 0.0), (0.87, 0.0), (0.91, 0.8), (1.0, 1.0)],
            &[(0.0, 0.0), (0.6, 0.05), (1.0, 0.3)],
            &[(0.0, 7.0)],
        ],
        gaps: &[gap(0.63, 4.0), hush(0.77, 3.0)],
        marks: &[
            (0.0, "rising out of silence"),
            (0.15, "the fifth glides in"),
            (0.3, "the choir enters"),
            (0.45, "the sub drops a step"),
            (0.6, "the strings wake"),
            (0.63, "a held breath"),
            (0.7, "the fifth leaves"),
            (0.77, "a silence"),
            (0.8, "the abyss opens"),
            (0.87, "it freezes"),
            (0.93, "into silence"),
        ],
    },
    // Ritual Rising: a low hum that grows into a full ritual.
    Form {
        name: "Ritual Rising",
        lanes: [
            &[
                (0.0, -0.9),
                (0.3, -0.5),
                (0.6, 0.0),
                (0.82, 0.6),
                (1.0, 0.5),
            ],
            &[
                (0.0, -14.0),
                (0.06, -6.0),
                (0.5, -2.0),
                (0.8, 1.5),
                (0.95, 1.5),
                (1.0, -6.0),
            ],
            &[(0.0, -0.15), (0.5, 0.0), (0.8, 0.25), (1.0, 0.2)],
            &[(0.0, 0.3), (0.15, 1.0), (0.5, 1.4), (0.8, 2.6), (1.0, 1.5)],
            &[(0.0, 0.5), (0.35, 0.9), (1.0, 1.1)],
            &[(0.0, 1.2), (1.0, 1.0)],
            &[(0.0, 0.6), (0.6, 1.0), (1.0, 1.2)],
            &[(0.0, 0.2), (0.15, 1.0), (0.8, 1.3), (1.0, 1.0)],
            &[(0.0, 0.3), (0.7, 0.8), (1.0, 1.2)],
            &[(0.0, 0.0), (0.45, 0.0), (0.55, 1.2), (1.0, 1.3)],
            &[(0.0, 1.0), (0.6, 0.7), (1.0, 0.8)],
            &[(0.0, 0.0), (0.7, 0.0), (0.82, 1.2), (1.0, 1.0)],
            &[(0.0, 1.0)],
            &[(0.0, 0.0), (0.28, 0.0), (0.38, 0.8), (1.0, 0.9)],
            N,
            N,
            &[(0.0, 0.1), (0.8, 0.0), (1.0, 0.1)],
            &[
                (0.0, 7.0),
                (0.65, 7.0),
                (0.66, 12.0),
                (0.88, 12.0),
                (0.89, 15.0),
            ],
        ],
        gaps: &[hush(0.75, 3.0)],
        marks: &[
            (0.0, "a low hum"),
            (0.15, "the bells wake"),
            (0.3, "the fifth glides in"),
            (0.5, "the choir joins"),
            (0.65, "the fifth climbs"),
            (0.75, "a silence"),
            (0.8, "the full ritual"),
            (0.89, "the last climb"),
            (0.96, "the fire dies"),
        ],
    },
    // Storm and Void: storms that gather and pass, voids between them.
    Form {
        name: "Storm and Void",
        lanes: [
            &[
                (0.0, -0.3),
                (0.15, 0.5),
                (0.3, 0.4),
                (0.38, -1.2),
                (0.52, 0.6),
                (0.68, 0.5),
                (0.75, -1.4),
                (0.88, -0.6),
                (1.0, -1.0),
            ],
            &[
                (0.0, -12.0),
                (0.05, -3.0),
                (0.15, 1.0),
                (0.32, 1.0),
                (0.38, -5.0),
                (0.52, 1.5),
                (0.7, 1.0),
                (0.76, -6.0),
                (0.9, -3.0),
                (1.0, -30.0),
            ],
            &[
                (0.0, 0.0),
                (0.15, 0.3),
                (0.35, 0.3),
                (0.38, -0.3),
                (0.52, 0.35),
                (0.72, 0.3),
                (0.76, -0.3),
                (1.0, -0.2),
            ],
            &[
                (0.0, 0.5),
                (0.15, 2.5),
                (0.35, 2.0),
                (0.38, 0.2),
                (0.52, 3.0),
                (0.72, 2.0),
                (0.76, 0.2),
                (1.0, 0.5),
            ],
            &[
                (0.0, 1.0),
                (0.36, 1.0),
                (0.4, 0.35),
                (0.5, 1.0),
                (0.74, 1.0),
                (0.78, 0.3),
                (1.0, 0.4),
            ],
            &[(0.0, 1.0), (0.38, 0.6), (0.5, 1.0), (0.76, 0.6), (1.0, 0.8)],
            &[
                (0.0, 0.8),
                (0.15, 1.4),
                (0.35, 1.3),
                (0.38, 0.3),
                (0.52, 1.5),
                (0.72, 1.3),
                (0.76, 0.2),
                (1.0, 0.5),
            ],
            &[
                (0.0, 0.6),
                (0.2, 1.2),
                (0.38, 0.3),
                (0.55, 1.2),
                (0.76, 0.3),
                (1.0, 0.5),
            ],
            &[
                (0.0, 0.4),
                (0.15, 1.5),
                (0.35, 1.4),
                (0.38, 0.2),
                (0.52, 1.6),
                (0.72, 1.4),
                (0.76, 0.1),
                (1.0, 0.3),
            ],
            &[
                (0.0, 0.0),
                (0.38, 0.0),
                (0.42, 0.8),
                (0.5, 0.0),
                (0.76, 0.0),
                (0.8, 1.0),
                (1.0, 0.6),
            ],
            &[
                (0.0, 0.6),
                (0.36, 0.6),
                (0.4, 1.6),
                (0.5, 0.6),
                (0.74, 0.6),
                (0.78, 1.8),
                (1.0, 1.6),
            ],
            &[
                (0.0, 0.4),
                (0.2, 1.0),
                (0.38, 0.0),
                (0.55, 1.2),
                (0.76, 0.0),
                (1.0, 0.0),
            ],
            &[
                (0.0, 0.3),
                (0.13, 1.5),
                (0.34, 1.4),
                (0.38, 0.05),
                (0.5, 1.7),
                (0.72, 1.5),
                (0.76, 0.05),
                (0.9, 0.3),
                (1.0, 0.1),
            ],
            &[
                (0.0, 0.0),
                (0.4, 0.0),
                (0.45, 0.7),
                (0.5, 0.0),
                (0.8, 0.0),
                (0.85, 0.7),
            ],
            &[(0.0, 0.0), (0.74, 0.0), (0.78, 1.0)],
            &[
                (0.0, 0.0),
                (0.37, 0.0),
                (0.39, 0.7),
                (0.48, 0.7),
                (0.5, 0.0),
                (0.75, 0.0),
                (0.77, 0.8),
                (0.88, 0.0),
            ],
            &[
                (0.0, 0.0),
                (0.38, 0.25),
                (0.5, 0.0),
                (0.76, 0.3),
                (1.0, 0.35),
            ],
            &[(0.0, 7.0), (0.6, 7.0), (0.61, 5.0)],
        ],
        gaps: &[hush(0.37, 2.5), gap(0.6, 5.0), hush(0.75, 3.5)],
        marks: &[
            (0.0, "calm before"),
            (0.12, "the storm gathers"),
            (0.37, "into the void"),
            (0.5, "the second storm"),
            (0.6, "the eye of it"),
            (0.75, "the void again"),
            (0.78, "the sub drops a step"),
            (0.9, "the storm passes"),
        ],
    },
    // Ebb: slow tides that flood and fall back, gentle and wide.
    Form {
        name: "Ebb",
        lanes: [
            &[
                (0.0, -0.5),
                (0.12, 0.3),
                (0.25, -0.6),
                (0.38, 0.4),
                (0.5, -0.7),
                (0.62, 0.3),
                (0.75, -0.8),
                (0.88, 0.1),
                (1.0, -1.0),
            ],
            &[
                (0.0, -14.0),
                (0.06, -2.0),
                (0.12, 1.0),
                (0.25, -3.5),
                (0.38, 1.0),
                (0.5, -4.0),
                (0.62, 1.0),
                (0.75, -4.0),
                (0.88, 0.0),
                (1.0, -24.0),
            ],
            &[
                (0.0, 0.0),
                (0.12, 0.15),
                (0.25, -0.1),
                (0.38, 0.15),
                (0.5, -0.1),
                (0.62, 0.15),
                (0.75, -0.1),
                (1.0, 0.0),
            ],
            &[
                (0.0, 0.5),
                (0.12, 1.8),
                (0.25, 0.5),
                (0.38, 1.8),
                (0.5, 0.5),
                (0.62, 1.8),
                (0.75, 0.4),
                (1.0, 0.5),
            ],
            &[(0.0, 1.0)],
            &[(0.0, 1.0), (0.5, 1.2), (1.0, 1.0)],
            &[
                (0.0, 0.7),
                (0.12, 1.3),
                (0.25, 0.6),
                (0.38, 1.3),
                (0.5, 0.6),
                (0.62, 1.3),
                (0.75, 0.6),
                (1.0, 0.8),
            ],
            &[(0.0, 0.8), (0.4, 1.2), (1.0, 0.8)],
            &[(0.0, 0.6), (0.5, 1.0), (1.0, 0.7)],
            &[
                (0.0, 0.0),
                (0.2, 0.0),
                (0.38, 1.0),
                (0.5, 0.3),
                (0.62, 1.0),
                (0.8, 0.2),
            ],
            &[(0.0, 0.8), (0.5, 1.2), (1.0, 1.0)],
            &[
                (0.0, 0.0),
                (0.55, 0.0),
                (0.62, 0.8),
                (0.75, 0.2),
                (0.88, 0.8),
                (1.0, 0.3),
            ],
            &[(0.0, 0.6), (0.5, 1.0), (1.0, 0.6)],
            &[
                (0.0, 0.0),
                (0.1, 0.7),
                (0.25, 0.0),
                (0.36, 0.7),
                (0.5, 0.0),
                (0.62, 0.8),
                (0.75, 0.0),
                (0.86, 0.8),
                (1.0, 0.2),
            ],
            &[
                (0.0, 0.0),
                (0.48, 0.0),
                (0.52, 1.0),
                (0.72, 1.0),
                (0.78, 0.0),
            ],
            N,
            &[(0.0, 0.1), (0.5, 0.2), (1.0, 0.25)],
            &[
                (0.0, 7.0),
                (0.3, 7.0),
                (0.31, 3.0),
                (0.55, 3.0),
                (0.56, 7.0),
                (0.8, 7.0),
                (0.81, 12.0),
            ],
        ],
        gaps: &[gap(0.5, 3.0)],
        marks: &[
            (0.0, "the water rises"),
            (0.12, "high tide"),
            (0.25, "it falls back"),
            (0.38, "the second flood"),
            (0.5, "the tide turns"),
            (0.52, "the sub drops a step"),
            (0.62, "the third flood"),
            (0.75, "low water"),
            (0.88, "the last wave"),
        ],
    },
    // Long Night: very slow; darkens, thins, freezes and sees first light.
    Form {
        name: "Long Night",
        lanes: [
            &[
                (0.0, -0.2),
                (0.3, -0.6),
                (0.6, -1.2),
                (0.85, -1.0),
                (1.0, 0.2),
            ],
            &[
                (0.0, -16.0),
                (0.08, -1.0),
                (0.6, -2.0),
                (0.88, -1.0),
                (1.0, -10.0),
            ],
            &[(0.0, 0.0), (0.5, -0.2), (0.85, -0.1), (1.0, 0.1)],
            &[(0.0, 0.8), (0.5, 0.4), (0.85, 0.6), (1.0, 1.0)],
            &[(0.0, 1.0), (0.6, 0.7), (1.0, 1.0)],
            &[(0.0, 1.0), (0.6, 1.2), (1.0, 1.0)],
            &[(0.0, 1.0), (0.6, 0.6), (1.0, 1.0)],
            &[(0.0, 0.6), (0.85, 0.6), (1.0, 1.2)],
            &[(0.0, 0.6), (1.0, 0.8)],
            &[
                (0.0, 1.0),
                (0.25, 0.9),
                (0.55, 0.3),
                (0.85, 0.1),
                (1.0, 0.5),
            ],
            &[(0.0, 0.5), (0.6, 1.5), (0.85, 1.4), (1.0, 0.6)],
            &[(0.0, 0.0), (0.3, 0.0), (0.45, 0.8), (0.8, 1.0), (1.0, 0.6)],
            &[(0.0, 0.5), (0.6, 1.0), (1.0, 0.4)],
            &[(0.0, 0.0), (0.86, 0.0), (0.95, 0.8)],
            &[
                (0.0, 0.0),
                (0.48, 0.0),
                (0.56, 1.0),
                (0.86, 1.0),
                (0.92, 0.0),
            ],
            &[
                (0.0, 0.0),
                (0.66, 0.0),
                (0.7, 0.9),
                (0.78, 0.9),
                (0.82, 0.0),
            ],
            &[(0.0, 0.15), (0.6, 0.3), (1.0, 0.1)],
            &[(0.0, 7.0)],
        ],
        gaps: &[],
        marks: &[
            (0.0, "dusk"),
            (0.3, "the strings creep in"),
            (0.48, "the sub drops a step"),
            (0.55, "the choir thins"),
            (0.66, "deep night, frozen"),
            (0.86, "first light"),
        ],
    },
];

/// Where the Arc stands now.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArcNow {
    pub lanes: [f32; LANES],
    /// The upper layers' breath (1 open, 0 holding it).
    pub breath: f32,
    /// The dry drone (1, 0 in a silence).
    pub voice: f32,
    /// The next named moment (index into the form's marks), if any.
    pub next: Option<usize>,
}

impl ArcNow {
    /// No form: every lane neutral, nothing holding its breath (the base
    /// the hand-played events act on when the Arc is Off).
    pub fn neutral() -> ArcNow {
        ArcNow {
            lanes: NEUTRAL,
            breath: 1.0,
            voice: 1.0,
            next: None,
        }
    }

    /// Only `depth` (0..1) of the form: lanes toward neutral, breaks and
    /// silences shallower (Arc Depth, since 0.30).
    pub fn scaled(&mut self, depth: f32) {
        let d = depth.clamp(0.0, 1.0);
        for (x, n) in self.lanes.iter_mut().zip(NEUTRAL.iter()) {
            *x = n + (*x - n) * d;
        }
        self.lanes[L_GEN] = NEUTRAL[L_GEN] + (self.lanes[L_GEN] - NEUTRAL[L_GEN]).round();
        self.breath = 1.0 - (1.0 - self.breath) * d;
        self.voice = 1.0 - (1.0 - self.voice) * d;
    }
}

#[inline]
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A small seeded nudge (-1..1) for point `k` of lane `lane`.
fn nudge(seed: u32, form: usize, lane: usize, k: usize) -> f32 {
    let h = hash32(seed ^ hash32((form * 131 + lane * 17 + k) as u32 + 0x7f4a_7c15));
    (h >> 8) as f32 / 8_388_608.0 - 1.0
}

/// A lane's value at `u` (0..1). Inner points move a little with the
/// seed, so two seeds give two versions of one form.
pub fn lane(form: usize, lane: usize, seed: u32, u: f32) -> f32 {
    let pts = FORMS[form].lanes[lane];
    if pts.is_empty() {
        return NEUTRAL[lane];
    }
    let at = |k: usize| -> f32 {
        let (x, _) = pts[k];
        if k == 0 || k + 1 == pts.len() || lane == L_GEN {
            x
        } else {
            x + 0.012 * nudge(seed, form, lane, k)
        }
    };
    if u <= at(0) {
        return pts[0].1;
    }
    for k in 1..pts.len() {
        let x1 = at(k);
        if u < x1 {
            if lane == L_GEN {
                return pts[k - 1].1;
            }
            let x0 = at(k - 1);
            let t = (u - x0) / (x1 - x0).max(1e-6);
            return pts[k - 1].1 + (pts[k].1 - pts[k - 1].1) * smooth(t);
        }
    }
    pts[pts.len() - 1].1
}

/// A gap's shape at `t` seconds: 0 outside, 1 inside, with soft edges.
fn gap_depth(g: &Gap, start: f32, t: f32) -> f32 {
    let ramp = if g.silence { 0.8 } else { 0.4 };
    let end = start + g.secs;
    if t < start - ramp || t > end + ramp {
        return 0.0;
    }
    if t < start {
        smooth((t - (start - ramp)) / ramp)
    } else if t > end {
        1.0 - smooth((t - end) / ramp)
    } else {
        1.0
    }
}

/// The Arc at `secs` into a piece of `len` seconds (form index into
/// `FORMS`, 0-based).
pub fn at(form: usize, seed: u32, secs: f32, len: f32) -> ArcNow {
    let f = &FORMS[form];
    let len = len.max(1.0);
    let u = (secs / len).clamp(0.0, 1.0);
    let mut lanes = [0.0f32; LANES];
    for (k, x) in lanes.iter_mut().enumerate() {
        *x = lane(form, k, seed, u);
    }
    let (mut breath, mut voice) = (1.0f32, 1.0f32);
    for (k, g) in f.gaps.iter().enumerate() {
        let start = (g.at + 0.015 * nudge(seed, form, LANES + k, 0)) * len;
        let d = gap_depth(g, start, secs);
        if g.silence {
            voice = voice.min(1.0 - d);
        } else {
            breath = breath.min(1.0 - d);
        }
    }
    let next = f.marks.iter().position(|(x, _)| *x > u + 1e-4);
    ArcNow {
        lanes,
        breath,
        voice,
        next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_are_complete_and_ordered() {
        for (i, f) in FORMS.iter().enumerate() {
            for (k, l) in f.lanes.iter().enumerate() {
                for w in l.windows(2) {
                    assert!(w[0].0 < w[1].0, "{} lane {k}", f.name);
                }
                for p in l.iter() {
                    assert!((0.0..=1.0).contains(&p.0), "{} lane {k}", f.name);
                }
            }
            for w in f.marks.windows(2) {
                assert!(w[0].0 < w[1].0, "{}", f.name);
            }
            for m in f.marks {
                assert!(m.1.len() < 26, "{}", m.1);
            }
            // The same position, the same values; seeds differ a little.
            let a = at(i, 3, 100.0, 480.0);
            let b = at(i, 3, 100.0, 480.0);
            assert_eq!(a.lanes, b.lanes);
        }
    }

    #[test]
    fn lanes_hold_their_ends() {
        assert_eq!(lane(0, L_LEVEL, 1, 0.0), -14.0);
        assert_eq!(lane(0, L_LEVEL, 1, 1.0), -40.0);
        assert_eq!(lane(0, L_LEVEL, 1, 2.0), -40.0);
        // A lane a form leaves out stays neutral.
        assert_eq!(lane(1, L_DROP, 9, 0.5), 0.0);
        assert_eq!(lane(4, L_GEN, 9, 0.5), 7.0);
    }

    #[test]
    fn gaps_open_and_close() {
        let len = 600.0;
        let f = &FORMS[0];
        let g = f.gaps[1];
        let mid = (g.at + 0.015 * nudge(5, 0, LANES + 1, 0)) * len + 1.0;
        assert!(at(0, 5, mid, len).voice < 0.01);
        assert!(at(0, 5, mid + 20.0, len).voice > 0.99);
    }
}
