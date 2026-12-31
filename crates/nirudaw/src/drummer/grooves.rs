//! Starter grooves and fills, written by role (`super::Slot`), for the
//! styles NIRUDAW is made for: blast beat, d-beat, doom half time,
//! funeral doom, black metal tremolo, death gallop, ambient ritual.
//!
//! A pattern is lines of steps, one line per slot: `x` a hit, `X` an
//! accent, `g` a ghost note, `.` nothing. `steps` is the steps per beat
//! (4: sixteenths). A pattern is one or more bars of 4/4; it repeats
//! over the clip.
use super::{Art, Drum, Hit, Slot};

/// The velocities of `x`, `X` and `g`.
pub const VEL_HIT: u8 = 100;
pub const VEL_ACCENT: u8 = 124;
pub const VEL_GHOST: u8 = 38;

/// A pattern of steps by slot.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub name: &'static str,
    /// What it is, one line.
    pub about: &'static str,
    /// Steps per beat.
    pub steps: u32,
    /// The tempo it is meant for (only said, never set).
    pub bpm: u32,
    pub lines: Vec<(Slot, &'static str)>,
}

const fn s(d: Drum, a: Art, i: u8) -> Slot {
    Slot::new(d, a, i)
}
const KICK: Slot = s(Drum::Kick, Art::Hit, 0);
const SNARE: Slot = s(Drum::Snare, Art::Hit, 0);
const HAT: Slot = s(Drum::Hihat, Art::Closed, 0);
const HAT_OPEN: Slot = s(Drum::Hihat, Art::Open, 0);
const PEDAL: Slot = s(Drum::Hihat, Art::Pedal, 0);
const RIDE: Slot = s(Drum::Ride, Art::Bow, 0);
const BELL: Slot = s(Drum::Ride, Art::Bell, 0);
const CRASH: Slot = s(Drum::Cymbal, Art::Crash, 0);
const CHINA: Slot = s(Drum::Cymbal, Art::China, 0);
const TOM1: Slot = s(Drum::Tom, Art::Hit, 0);
const TOM2: Slot = s(Drum::Tom, Art::Hit, 1);
const TOM3: Slot = s(Drum::Tom, Art::Hit, 2);
const FLOOR: Slot = s(Drum::Tom, Art::Hit, 3);

/// The toms a pattern is written for (high to floor).
pub const PATTERN_TOMS: u8 = 4;

/// The starter grooves, in the menu's order.
pub fn starters() -> Vec<Pattern> {
    vec![
        Pattern {
            name: "BLAST BEAT",
            about: "Kick and ride together, the snare between (traditional blast)",
            steps: 4,
            bpm: 220,
            lines: vec![
                (CRASH, "X..............."),
                (RIDE, "x.x.x.x.x.x.x.x."),
                (SNARE, ".x.x.x.x.x.x.x.x"),
                (KICK, "x.x.x.x.x.x.x.x."),
            ],
        },
        Pattern {
            name: "D-BEAT",
            about: "Crust punk drive: kick before the snare, hats on eighths",
            steps: 4,
            bpm: 170,
            lines: vec![
                (CRASH, "X..............."),
                (HAT, "..x.x.x.x.x.x.x."),
                (SNARE, "....X.......X..."),
                (KICK, "x.x...x.x.x...x."),
            ],
        },
        Pattern {
            name: "DOOM HALF TIME",
            about: "Heavy and slow: snare on 3, kick on 1, hats on quarters",
            steps: 4,
            bpm: 70,
            lines: vec![
                (CRASH, "X..............."),
                (HAT_OPEN, "....x...x...x..."),
                (SNARE, "........X......."),
                (KICK, "x.........x....."),
            ],
        },
        Pattern {
            name: "FUNERAL DOOM",
            about: "Two slow bars: crash and kick together, the snare far apart",
            steps: 2,
            bpm: 45,
            lines: vec![
                (CRASH, "X.......X......."),
                (RIDE, "....x.......x.x."),
                (SNARE, "....X.........X."),
                (FLOOR, "......g......g.."),
                (KICK, "x.......x...x..."),
            ],
        },
        Pattern {
            name: "BLACK METAL TREMOLO",
            about: "Double kick on sixteenths under tremolo picking, snare on 2 and 4",
            steps: 4,
            bpm: 180,
            lines: vec![
                (CRASH, "X...x...x...x..."),
                (SNARE, "....X.......X..."),
                (KICK, "xxxxxxxxxxxxxxxx"),
            ],
        },
        Pattern {
            name: "DEATH GALLOP",
            about: "Kick in eighth and two sixteenths, snare on 2 and 4",
            steps: 4,
            bpm: 150,
            lines: vec![
                (CHINA, "X..............."),
                (RIDE, "x.x.x.x.x.x.x.x."),
                (SNARE, "....X.......X..."),
                (KICK, "x.xxx.xxx.xxx.xx"),
            ],
        },
        Pattern {
            name: "AMBIENT RITUAL",
            about: "Floor tom and kick like a slow procession, a bell now and then",
            steps: 4,
            bpm: 60,
            lines: vec![
                (BELL, "x..............."),
                (TOM3, "..........g....."),
                (FLOOR, "....x.......x.g."),
                (PEDAL, "........x......."),
                (KICK, "x.......x......."),
            ],
        },
    ]
}

/// The fills, one beat to two long (the last two beats of a bar),
/// in the order SWAP FILL steps through them.
pub fn fills() -> Vec<Pattern> {
    vec![
        Pattern {
            name: "TOMS DOWN",
            about: "Sixteenths from the high tom to the floor",
            steps: 4,
            bpm: 0,
            lines: vec![
                (TOM1, "xx......"),
                (TOM2, "..xx...."),
                (TOM3, "....xx.."),
                (FLOOR, "......xx"),
                (KICK, "x...x..."),
            ],
        },
        Pattern {
            name: "SNARE ROLL",
            about: "Sixteenths on the snare, growing",
            steps: 4,
            bpm: 0,
            lines: vec![(SNARE, "gxgxxxXX"), (KICK, "x...x...")],
        },
        Pattern {
            name: "FLAMS AND FLOOR",
            about: "Snare and floor tom together, eighths",
            steps: 4,
            bpm: 0,
            lines: vec![(SNARE, "x.x.X.X."), (FLOOR, "x.x.X.X."), (KICK, "x...x...")],
        },
        Pattern {
            name: "DOOM TOMS",
            about: "Big slow toms, quarters",
            steps: 4,
            bpm: 0,
            lines: vec![(TOM2, "X......."), (FLOOR, "....X..."), (KICK, "x...x...")],
        },
    ]
}

impl Pattern {
    /// Its length in beats.
    pub fn beats(&self) -> f64 {
        let n = self.lines.iter().map(|l| l.1.len()).max().unwrap_or(0);
        n as f64 / self.steps.max(1) as f64
    }

    /// Its hits from beat `from` (in the clip) on, repeated until `to`.
    pub fn hits(&self, from: f64, to: f64) -> Vec<Hit> {
        let step = 1.0 / self.steps.max(1) as f64;
        let len = self.beats();
        let mut out = Vec::new();
        if len <= 0.0 {
            return out;
        }
        let mut start = from;
        while start < to - 1e-9 {
            for (slot, line) in &self.lines {
                for (i, ch) in line.chars().enumerate() {
                    let vel = match ch {
                        'x' => VEL_HIT,
                        'X' => VEL_ACCENT,
                        'g' => VEL_GHOST,
                        _ => continue,
                    };
                    let at = start + i as f64 * step;
                    if at < to - 1e-9 {
                        out.push(Hit {
                            at,
                            len: step,
                            slot: *slot,
                            vel,
                        });
                    }
                }
            }
            start += len;
        }
        out.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
        out
    }
}

/// The starter groove called `name`.
pub fn starter(name: &str) -> Option<Pattern> {
    starters().into_iter().find(|p| p.name == name)
}
