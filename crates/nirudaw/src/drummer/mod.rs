//! 1.16 DRUMMER: drum parts written by role, not by raw note.
//!
//! A hit is a `Slot`: a drum (kick, snare, hi-hat, ride, tom, cymbal,
//! percussion), its articulation (closed, open, bell, rimshot ...) and
//! which one of that drum (the second crash, the third tom). `KitKeys`
//! knows the key of every slot in the kit a track plays: the NIRUSAMPLE
//! piece tracks of ONE MIDI TRACK, a NIRUDRUMS pack kit (its kit map and
//! character), the track's own row names, else General MIDI. Grooves,
//! fills, phrases and imported MIDI are written as slots and turned into
//! the keys of the kit, so switching kit or pack keeps every hit on its
//! drum (FIT TO KIT).
//!
//! The rest of DRUMMER: `grooves` (starter grooves and fills), `import`
//! (any .mid by role), `limbs` (what a drummer cannot play), `phrase`
//! (saved phrases and their variations), `rules` (a crash closes the
//! hi-hat, an accent after a fill) and `pads` (cleaning up hits played on
//! pads).
pub mod autofit;
pub mod grooves;
pub mod import;
pub mod limbs;
pub mod pads;
pub mod phrase;
pub mod rules;
#[cfg(test)]
mod tests;

use crate::model::{Note, Project, Track};
use std::collections::BTreeMap;
use std::path::Path;

/// `DrumView::rules_off`: a crash does not close an open hi-hat.
pub const RULE_CRASH_CLOSES_HAT: u8 = 1;
/// `DrumView::rules_off`: no accent on the beat after a fill.
pub const RULE_ACCENT_AFTER_FILL: u8 = 2;

/// The kind of drum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Drum {
    Kick,
    Snare,
    Hihat,
    Ride,
    Tom,
    Cymbal,
    Perc,
}

impl Drum {
    pub const ALL: [Drum; 7] = [
        Drum::Kick,
        Drum::Snare,
        Drum::Hihat,
        Drum::Ride,
        Drum::Tom,
        Drum::Cymbal,
        Drum::Perc,
    ];
    pub fn word(self) -> &'static str {
        match self {
            Drum::Kick => "kick",
            Drum::Snare => "snare",
            Drum::Hihat => "hihat",
            Drum::Ride => "ride",
            Drum::Tom => "tom",
            Drum::Cymbal => "cymbal",
            Drum::Perc => "perc",
        }
    }
    pub fn of_word(w: &str) -> Option<Drum> {
        Drum::ALL.into_iter().find(|d| d.word() == w)
    }
    /// The drum of a pack piece's role (`niruaudio::drumpack` roles).
    pub fn of_role(role: &str) -> Option<Drum> {
        Some(match role {
            "kick" => Drum::Kick,
            "snare" => Drum::Snare,
            "hihat" => Drum::Hihat,
            "ride" => Drum::Ride,
            "toms" => Drum::Tom,
            "cymbals" => Drum::Cymbal,
            "perc" => Drum::Perc,
            _ => return None,
        })
    }
}

/// How a drum is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Art {
    /// The plain hit (a kick, a snare's centre, a tom, a percussion).
    Hit,
    SideStick,
    Rimshot,
    Rim,
    Flam,
    Roll,
    Edge,
    // Hi-hat.
    Closed,
    TightClosed,
    HalfClosed,
    HalfOpen,
    Open,
    Pedal,
    FootSplash,
    Shank,
    // Ride and cymbals.
    Bow,
    Bell,
    Crash,
    China,
    Splash,
    Choke,
}

impl Art {
    pub const ALL: [Art; 21] = [
        Art::Hit,
        Art::SideStick,
        Art::Rimshot,
        Art::Rim,
        Art::Flam,
        Art::Roll,
        Art::Edge,
        Art::Closed,
        Art::TightClosed,
        Art::HalfClosed,
        Art::HalfOpen,
        Art::Open,
        Art::Pedal,
        Art::FootSplash,
        Art::Shank,
        Art::Bow,
        Art::Bell,
        Art::Crash,
        Art::China,
        Art::Splash,
        Art::Choke,
    ];
    pub fn word(self) -> &'static str {
        match self {
            Art::Hit => "hit",
            Art::SideStick => "sidestick",
            Art::Rimshot => "rimshot",
            Art::Rim => "rim",
            Art::Flam => "flam",
            Art::Roll => "roll",
            Art::Edge => "edge",
            Art::Closed => "closed",
            Art::TightClosed => "tightclosed",
            Art::HalfClosed => "halfclosed",
            Art::HalfOpen => "halfopen",
            Art::Open => "open",
            Art::Pedal => "pedal",
            Art::FootSplash => "footsplash",
            Art::Shank => "shank",
            Art::Bow => "bow",
            Art::Bell => "bell",
            Art::Crash => "crash",
            Art::China => "china",
            Art::Splash => "splash",
            Art::Choke => "choke",
        }
    }
    pub fn of_word(w: &str) -> Option<Art> {
        let n = w.to_ascii_lowercase().replace(['-', '_', ' '], "");
        Art::ALL
            .into_iter()
            .find(|a| a.word() == n)
            .or(match n.as_str() {
                "center" | "centre" | "head" => Some(Art::Hit),
                "crossstick" | "stick" => Some(Art::SideStick),
                "tip" | "ride" => Some(Art::Bow),
                "cup" => Some(Art::Bell),
                "trash" => Some(Art::China),
                "foot" | "chick" => Some(Art::Pedal),
                "loose" | "semiopen" => Some(Art::HalfOpen),
                "tight" => Some(Art::TightClosed),
                _ => None,
            })
    }
}

/// One drum of the kit played one way: the second crash, the hi-hat
/// open, the third tom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot {
    pub drum: Drum,
    pub art: Art,
    /// Which one of that drum, 0 the first: the main kick and snare, the
    /// first crash, the highest tom.
    pub index: u8,
}

impl Slot {
    pub const fn new(drum: Drum, art: Art, index: u8) -> Slot {
        Slot { drum, art, index }
    }
    /// "snare.0.hit" (as `DrumView::roles` keeps it).
    pub fn text(self) -> String {
        format!("{}.{}.{}", self.drum.word(), self.index, self.art.word())
    }
    pub fn parse(s: &str) -> Option<Slot> {
        let mut it = s.trim().split('.');
        let drum = Drum::of_word(it.next()?)?;
        let index = it.next()?.parse().ok()?;
        let art = Art::of_word(it.next()?)?;
        Some(Slot { drum, art, index })
    }
    /// The limb that plays it.
    pub fn limb(self) -> Limb {
        match (self.drum, self.art) {
            (Drum::Kick, _) => Limb::Foot,
            (Drum::Hihat, Art::Pedal | Art::FootSplash) => Limb::Foot,
            _ => Limb::Hand,
        }
    }
    /// The editor's group: cymbals, hi-hat and ride at the top; snare and
    /// toms in the middle; kick and hi-hat pedal at the bottom.
    pub fn group(self) -> Group {
        match (self.drum, self.art) {
            (Drum::Kick, _) | (Drum::Hihat, Art::Pedal | Art::FootSplash) => Group::Feet,
            (Drum::Cymbal | Drum::Ride | Drum::Hihat, _) => Group::Cymbals,
            _ => Group::Drums,
        }
    }
    /// The order of rows in the editor, top down.
    pub fn row_order(self) -> (u8, u8, u8, u8) {
        let (g, d) = match self.drum {
            Drum::Cymbal => (0, 0),
            Drum::Hihat if self.group() == Group::Cymbals => (0, 1),
            Drum::Ride => (0, 2),
            Drum::Snare => (1, 0),
            Drum::Tom => (1, 1),
            Drum::Perc => (1, 2),
            Drum::Hihat => (2, 0),
            Drum::Kick => (2, 1),
        };
        let art = Art::ALL.iter().position(|a| *a == self.art).unwrap_or(0) as u8;
        (g, d, self.index, art)
    }
    /// A short plain row name ("CRASH 2", "HAT OPEN", "TOM 3").
    pub fn label(self) -> String {
        let n = |base: &str| {
            if self.index == 0 {
                base.to_string()
            } else {
                format!("{base} {}", self.index + 1)
            }
        };
        match (self.drum, self.art) {
            (Drum::Kick, _) => n("KICK"),
            (Drum::Snare, Art::Hit) => n("SNARE"),
            (Drum::Snare, a) => format!("{} {}", n("SNARE"), art_label(a)),
            (Drum::Hihat, a) => format!("HAT {}", art_label(a)),
            (Drum::Ride, Art::Bow) => n("RIDE"),
            (Drum::Ride, a) => format!("{} {}", n("RIDE"), art_label(a)),
            (Drum::Tom, Art::Hit) => format!("TOM {}", self.index + 1),
            (Drum::Tom, a) => format!("TOM {} {}", self.index + 1, art_label(a)),
            (Drum::Cymbal, Art::Crash) => n("CRASH"),
            (Drum::Cymbal, Art::China) => n("CHINA"),
            (Drum::Cymbal, Art::Splash) => n("SPLASH"),
            (Drum::Cymbal, a) => format!("{} {}", n("CYMBAL"), art_label(a)),
            (Drum::Perc, _) => format!("PERC {}", self.index + 1),
        }
    }
}

fn art_label(a: Art) -> &'static str {
    match a {
        Art::Hit => "HIT",
        Art::SideStick => "SIDESTICK",
        Art::Rimshot => "RIMSHOT",
        Art::Rim => "RIM",
        Art::Flam => "FLAM",
        Art::Roll => "ROLL",
        Art::Edge => "EDGE",
        Art::Closed => "CLOSED",
        Art::TightClosed => "TIGHT",
        Art::HalfClosed => "HALF CLOSED",
        Art::HalfOpen => "HALF OPEN",
        Art::Open => "OPEN",
        Art::Pedal => "PEDAL",
        Art::FootSplash => "FOOT SPLASH",
        Art::Shank => "SHANK",
        Art::Bow => "BOW",
        Art::Bell => "BELL",
        Art::Crash => "CRASH",
        Art::China => "CHINA",
        Art::Splash => "SPLASH",
        Art::Choke => "CHOKE",
    }
}

/// Hands or feet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limb {
    Hand,
    Foot,
}

/// The editor's three groups of rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Cymbals,
    Drums,
    Feet,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Cymbals => "CYMBALS",
            Group::Drums => "DRUMS",
            Group::Feet => "FEET",
        }
    }
}

/// A hit written by role: where (beats in the clip), how long, which
/// slot, how hard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub at: f64,
    pub len: f64,
    pub slot: Slot,
    pub vel: u8,
}

/// The General MIDI kit (and the block from 60 of docs/DRUMPACK.md for
/// the other articulations): (key, slot).
pub const GM: &[(u8, Slot)] = &[
    (36, Slot::new(Drum::Kick, Art::Hit, 0)),
    (35, Slot::new(Drum::Kick, Art::Hit, 1)),
    (38, Slot::new(Drum::Snare, Art::Hit, 0)),
    (37, Slot::new(Drum::Snare, Art::SideStick, 0)),
    (40, Slot::new(Drum::Snare, Art::Rimshot, 0)),
    (60, Slot::new(Drum::Snare, Art::Rim, 0)),
    (61, Slot::new(Drum::Snare, Art::Edge, 0)),
    (62, Slot::new(Drum::Snare, Art::Flam, 0)),
    (63, Slot::new(Drum::Snare, Art::Roll, 0)),
    (42, Slot::new(Drum::Hihat, Art::Closed, 0)),
    (44, Slot::new(Drum::Hihat, Art::Pedal, 0)),
    (46, Slot::new(Drum::Hihat, Art::Open, 0)),
    (64, Slot::new(Drum::Hihat, Art::TightClosed, 0)),
    (65, Slot::new(Drum::Hihat, Art::HalfClosed, 0)),
    (66, Slot::new(Drum::Hihat, Art::HalfOpen, 0)),
    (67, Slot::new(Drum::Hihat, Art::FootSplash, 0)),
    (68, Slot::new(Drum::Hihat, Art::Shank, 0)),
    (51, Slot::new(Drum::Ride, Art::Bow, 0)),
    (53, Slot::new(Drum::Ride, Art::Bell, 0)),
    (59, Slot::new(Drum::Ride, Art::Edge, 0)),
    (69, Slot::new(Drum::Ride, Art::Choke, 0)),
    (74, Slot::new(Drum::Ride, Art::Crash, 0)),
    (49, Slot::new(Drum::Cymbal, Art::Crash, 0)),
    (57, Slot::new(Drum::Cymbal, Art::Crash, 1)),
    (52, Slot::new(Drum::Cymbal, Art::China, 0)),
    (55, Slot::new(Drum::Cymbal, Art::Splash, 0)),
    (70, Slot::new(Drum::Cymbal, Art::Choke, 0)),
    (48, Slot::new(Drum::Tom, Art::Hit, 0)),
    (45, Slot::new(Drum::Tom, Art::Hit, 1)),
    (43, Slot::new(Drum::Tom, Art::Hit, 2)),
    (41, Slot::new(Drum::Tom, Art::Hit, 3)),
    (39, Slot::new(Drum::Perc, Art::Hit, 0)),
    (54, Slot::new(Drum::Perc, Art::Hit, 1)),
    (56, Slot::new(Drum::Perc, Art::Hit, 2)),
];

/// GM keys a .mid file (or an older project) may use beyond `GM`: the
/// six-tom keys, the second ride and other percussion.
fn gm_extra(key: u8) -> Option<Slot> {
    Some(match key {
        50 => Slot::new(Drum::Tom, Art::Hit, 0),
        47 => Slot::new(Drum::Tom, Art::Hit, 1),
        58 | 60..=81 => Slot::new(Drum::Perc, Art::Hit, 3),
        _ => return None,
    })
}

/// Where a kit's keys came from (said in the status line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitFrom {
    /// The NIRUSAMPLE piece tracks that play this MIDI track.
    PieceTracks,
    /// A NIRUDRUMS drum pack kit (its kit map).
    Pack,
    /// The track's own row names.
    Names,
    /// The instrument's own key names (NIRUDRUMS's built-in kit).
    Plugin,
    /// Nothing better: General MIDI.
    Gm,
}

/// The keys of a kit by slot, and the slot of each key.
#[derive(Clone, Debug, PartialEq)]
pub struct KitKeys {
    /// (key, slot, row name), one per key.
    pub rows: Vec<(u8, Slot, String)>,
    pub from: KitFrom,
}

impl KitKeys {
    /// The General MIDI kit.
    pub fn gm() -> KitKeys {
        KitKeys {
            rows: GM.iter().map(|(k, s)| (*k, *s, s.label())).collect(),
            from: KitFrom::Gm,
        }
    }

    /// The kit from `(key, slot)` pairs (row names from the slots); a
    /// key or a slot twice keeps the first.
    pub fn of(pairs: &[(u8, Slot, String)], from: KitFrom) -> KitKeys {
        let mut rows: Vec<(u8, Slot, String)> = Vec::new();
        for (k, s, n) in pairs {
            if rows.iter().any(|r| r.0 == *k || r.1 == *s) {
                continue;
            }
            rows.push((*k, *s, n.clone()));
        }
        KitKeys { rows, from }
    }

    /// The slot a key plays in this kit.
    pub fn slot(&self, key: u8) -> Option<Slot> {
        self.rows.iter().find(|r| r.0 == key).map(|r| r.1)
    }

    /// How many of `drum` the kit has (its highest index + 1).
    pub fn count(&self, drum: Drum) -> u8 {
        self.rows
            .iter()
            .filter(|r| r.1.drum == drum)
            .map(|r| r.1.index + 1)
            .max()
            .unwrap_or(0)
    }

    /// The key of `s` in this kit: the slot itself, else the nearest the
    /// kit has (another one of that drum, the plain way to play it, a
    /// related drum), else None (the kit has no such drum at all).
    pub fn key(&self, s: Slot) -> Option<u8> {
        let find = |s: Slot| self.rows.iter().find(|r| r.1 == s).map(|r| r.0);
        if let Some(k) = find(s) {
            return Some(k);
        }
        // Another one of the drum: the last there is (a third crash on a
        // kit with two plays the second).
        let n = self.count(s.drum);
        if n > 0 && s.index >= n {
            if let Some(k) = find(Slot { index: n - 1, ..s }) {
                return Some(k);
            }
        }
        // The way the drum is played when that one is missing.
        for a in fallbacks(s.drum, s.art) {
            for i in std::iter::once(s.index.min(n.saturating_sub(1))).chain(0..n.max(1)) {
                if let Some(k) = find(Slot::new(s.drum, *a, i)) {
                    return Some(k);
                }
            }
        }
        // Another drum that stands in for it.
        let other = match (s.drum, s.art) {
            (Drum::Cymbal, _) => Some(Slot::new(Drum::Ride, Art::Crash, 0)),
            (Drum::Ride, _) => Some(Slot::new(Drum::Cymbal, Art::Crash, 0)),
            (Drum::Hihat, Art::Pedal | Art::FootSplash) => None,
            (Drum::Hihat, _) => Some(Slot::new(Drum::Ride, Art::Bow, 0)),
            (Drum::Perc, _) => Some(Slot::new(Drum::Snare, Art::SideStick, 0)),
            _ => None,
        };
        let o = other?;
        if o.drum == s.drum {
            return None;
        }
        self.rows
            .iter()
            .find(|r| r.1 == o)
            .or_else(|| self.rows.iter().find(|r| r.1.drum == o.drum))
            .map(|r| r.0)
    }

    /// `key` with each slot as text (for `DrumView::roles`).
    pub fn roles(&self) -> BTreeMap<u8, String> {
        self.rows.iter().map(|r| (r.0, r.1.text())).collect()
    }

    /// The kit `DrumView::roles` kept (None: empty).
    pub fn of_roles(roles: &BTreeMap<u8, String>) -> Option<KitKeys> {
        let pairs: Vec<(u8, Slot, String)> = roles
            .iter()
            .filter_map(|(k, s)| Slot::parse(s).map(|s| (*k, s, s.label())))
            .collect();
        (!pairs.is_empty()).then(|| KitKeys::of(&pairs, KitFrom::Names))
    }

    /// The row name of a key (the kit's).
    pub fn name(&self, key: u8) -> Option<&str> {
        self.rows.iter().find(|r| r.0 == key).map(|r| r.2.as_str())
    }
}

/// The articulations to try, in order, for a drum played `a` when the
/// kit lacks it.
fn fallbacks(d: Drum, a: Art) -> &'static [Art] {
    match (d, a) {
        (Drum::Hihat, Art::TightClosed | Art::HalfClosed | Art::Shank) => {
            &[Art::Closed, Art::Pedal]
        }
        (Drum::Hihat, Art::HalfOpen) => &[Art::Open, Art::Closed],
        (Drum::Hihat, Art::FootSplash) => &[Art::Pedal],
        (Drum::Hihat, Art::Open) => &[Art::HalfOpen, Art::Closed],
        (Drum::Hihat, Art::Pedal) => &[Art::FootSplash],
        (Drum::Hihat, _) => &[Art::Closed, Art::TightClosed, Art::Open],
        (Drum::Snare, Art::Hit) => &[Art::Rimshot, Art::Flam],
        (Drum::Snare, Art::Rimshot | Art::Flam | Art::Roll | Art::Edge) => &[Art::Hit],
        (Drum::Snare, Art::SideStick | Art::Rim) => &[Art::SideStick, Art::Rim, Art::Hit],
        (Drum::Ride, Art::Bow) => &[Art::Edge, Art::Bell],
        (Drum::Ride, _) => &[Art::Bow],
        (Drum::Cymbal, Art::China | Art::Splash | Art::Choke | Art::Bow | Art::Bell) => {
            &[Art::Crash]
        }
        (Drum::Cymbal, _) => &[Art::Crash, Art::China, Art::Splash],
        _ => &[Art::Hit, Art::Rim],
    }
}

/// The slot of a General MIDI key (or of the block from 60).
pub fn gm_slot(key: u8) -> Option<Slot> {
    GM.iter()
        .find(|(k, _)| *k == key)
        .map(|(_, s)| *s)
        .or_else(|| gm_extra(key))
}

/// A slot from a pack piece: its role, articulation and name.
pub fn piece_slot(role: &str, art: &str, name: &str) -> Option<(Drum, Art)> {
    let d = Drum::of_role(role)?;
    let n = name.to_ascii_lowercase();
    let a = Art::of_word(art);
    Some(match d {
        Drum::Kick => (d, Art::Hit),
        Drum::Snare => (
            d,
            a.filter(|a| *a != Art::Crash && *a != Art::Hit)
                .or_else(|| {
                    if n.contains("sidestick") || n.contains("crossstick") {
                        Some(Art::SideStick)
                    } else if n.contains("rimshot") {
                        Some(Art::Rimshot)
                    } else {
                        None
                    }
                })
                .unwrap_or(Art::Hit),
        ),
        Drum::Hihat => (
            d,
            match a {
                Some(Art::Hit) | None => Art::of_word(name)
                    .filter(|a| hat_art(*a))
                    .or_else(|| hat_by_name(&n))
                    .unwrap_or(Art::Closed),
                Some(a) if hat_art(a) => a,
                _ => Art::Closed,
            },
        ),
        Drum::Ride => (
            d,
            match a {
                Some(Art::Hit) | None if n.contains("bell") => Art::Bell,
                Some(Art::Hit) | None => Art::Bow,
                Some(a) => a,
            },
        ),
        Drum::Cymbal => (
            d,
            if n.contains("china") || n.contains("trash") {
                Art::China
            } else if n.contains("splash") {
                Art::Splash
            } else {
                match a {
                    Some(Art::Choke) => Art::Choke,
                    Some(Art::Bow) => Art::Bow,
                    Some(Art::Bell) => Art::Bell,
                    _ => Art::Crash,
                }
            },
        ),
        Drum::Tom => (
            d,
            if a == Some(Art::Rim) {
                Art::Rim
            } else {
                Art::Hit
            },
        ),
        Drum::Perc => {
            if n.contains("sidestick") || n.contains("crossstick") {
                (Drum::Snare, Art::SideStick)
            } else if n.contains("rimshot") {
                (Drum::Snare, Art::Rimshot)
            } else {
                (d, Art::Hit)
            }
        }
    })
}

fn hat_art(a: Art) -> bool {
    matches!(
        a,
        Art::Closed
            | Art::TightClosed
            | Art::HalfClosed
            | Art::HalfOpen
            | Art::Open
            | Art::Pedal
            | Art::FootSplash
            | Art::Shank
    )
}

fn hat_by_name(n: &str) -> Option<Art> {
    let n = n.replace([' ', '_', '-'], "");
    Some(if n.contains("halfopen") || n.contains("loose") {
        Art::HalfOpen
    } else if n.contains("open") {
        Art::Open
    } else if n.contains("pedal") || n.contains("foot") {
        Art::Pedal
    } else if n.contains("tight") {
        Art::TightClosed
    } else if n.contains("closed") {
        Art::Closed
    } else {
        return None;
    })
}

/// Slots for a list of (key, drum, art, name, order) from a kit: the
/// index of each drum counted in the kit's order (toms high to low by
/// their key, others in key order), one slot per (drum, art, index).
pub fn index_kit(items: &[(u8, Drum, Art, String, String)]) -> Vec<(u8, Slot, String)> {
    // A piece is one drum: its articulations share an index. `items.4`
    // is the piece's id.
    let mut pieces: Vec<(Drum, String, u8)> = Vec::new();
    let mut order: Vec<&(u8, Drum, Art, String, String)> = items.iter().collect();
    order.sort_by_key(|x| {
        let k = if x.1 == Drum::Tom { 255 - x.0 } else { x.0 };
        (k, x.4.clone())
    });
    // The main kick and snare of a kit are on 36 and 38 when it has them.
    for want in [36u8, 38] {
        if let Some(x) = items.iter().find(|x| x.0 == want) {
            if !pieces.iter().any(|p| p.0 == x.1 && p.1 == x.4) {
                pieces.push((x.1, x.4.clone(), 0));
            }
        }
    }
    for x in &order {
        if !pieces.iter().any(|p| p.0 == x.1 && p.1 == x.4) {
            let n = pieces.iter().filter(|p| p.0 == x.1).count() as u8;
            pieces.push((x.1, x.4.clone(), n));
        }
    }
    // A cymbal's china or splash counts apart from its crashes.
    let mut out = Vec::new();
    let mut used: Vec<Slot> = Vec::new();
    for x in items {
        let mut idx = pieces
            .iter()
            .find(|p| p.0 == x.1 && p.1 == x.4)
            .map(|p| p.2)
            .unwrap_or(0);
        if x.1 == Drum::Cymbal || x.1 == Drum::Perc || x.1 == Drum::Kick {
            // Counted per articulation (two chinas, the second crash).
            idx = 0;
            while used.contains(&Slot::new(x.1, x.2, idx)) {
                idx += 1;
            }
        }
        let mut s = Slot::new(x.1, x.2, idx);
        while used.contains(&s) {
            s.index += 1;
        }
        used.push(s);
        out.push((x.0, s, x.3.clone()));
    }
    out
}

/// The kit `t` plays, from the best source there is (see the module).
pub fn kit_of(p: &Project, t: &Track, dir: &Path) -> KitKeys {
    if let Some(k) = from_piece_tracks(p, t) {
        return k;
    }
    if let Some(k) = from_spec(t) {
        return k;
    }
    if let Some(k) = from_pack(t, dir) {
        return k;
    }
    if let Some(k) = from_plugin(t) {
        return k;
    }
    if let Some(k) = from_names(t) {
        return k;
    }
    KitKeys::gm()
}

/// The drum, articulation and number (0 the first) a row name says:
/// "23 Hi-hat Half Open", "Crash 2 Choke", "Tom 3 Flam", "BD", "Clap".
pub fn guess(name: &str) -> Option<(Drum, Art, Option<u8>)> {
    let l = name.to_ascii_lowercase().replace(['-', '_'], " ");
    // A key number ("23 Hi-hat") is no index; a lone digit after the
    // drum is ("Tom 3", "Crash 2").
    let words: Vec<&str> = l
        .split_whitespace()
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()) || w.len() == 1)
        .collect();
    let joined: String = words.concat();
    let has = |x: &str| joined.contains(x);
    let index = words
        .iter()
        .find(|w| w.len() == 1 && w.chars().all(|c| c.is_ascii_digit()))
        .and_then(|d| d.parse::<u8>().ok())
        .filter(|d| *d >= 1)
        .map(|d| d - 1);
    let flam = has("flam");
    let choke = has("choke");
    Some(if has("kick") || words.contains(&"bd") || has("bassdrum") {
        (Drum::Kick, Art::Hit, index)
    } else if has("hihat") || has("hat") || words.contains(&"hh") {
        let a = if has("footsplash") || has("splash") {
            Art::FootSplash
        } else if has("pedal") || has("foot") {
            Art::Pedal
        } else if has("tight") {
            Art::TightClosed
        } else if has("halfopen") || has("loose") {
            Art::HalfOpen
        } else if has("halfclosed") {
            Art::HalfClosed
        } else if has("open") {
            Art::Open
        } else if has("shank") {
            Art::Shank
        } else {
            Art::Closed
        };
        (Drum::Hihat, a, None)
    } else if has("snare") || words.contains(&"sd") || has("sidestick") || has("crossstick") {
        let a = if has("sidestick") || has("crossstick") {
            Art::SideStick
        } else if has("rimshot") {
            Art::Rimshot
        } else if flam {
            Art::Flam
        } else if has("roll") {
            Art::Roll
        } else if has("rim") {
            Art::Rim
        } else if has("edge") {
            Art::Edge
        } else {
            Art::Hit
        };
        (Drum::Snare, a, index)
    } else if has("ride") {
        let a = if choke {
            Art::Choke
        } else if has("bell") {
            Art::Bell
        } else if has("edge") {
            Art::Edge
        } else if has("crash") {
            Art::Crash
        } else {
            Art::Bow
        };
        (Drum::Ride, a, index)
    } else if has("tom") || has("floor") {
        let a = if flam {
            Art::Flam
        } else if has("rim") {
            Art::Rim
        } else {
            Art::Hit
        };
        (Drum::Tom, a, index)
    } else if has("crash") || has("china") || has("splash") || has("cymbal") || has("cym") {
        let a = if choke {
            Art::Choke
        } else if has("china") || has("trash") {
            Art::China
        } else if has("splash") {
            Art::Splash
        } else {
            Art::Crash
        };
        (Drum::Cymbal, a, index)
    } else if [
        "clap", "tamb", "cowbell", "shaker", "perc", "conga", "bongo", "block", "clave",
    ]
    .iter()
    .any(|x| has(x))
    {
        (Drum::Perc, Art::Hit, None)
    } else {
        return None;
    })
}

/// NIRUDRUMS's built-in kit: General MIDI on the GM keys, its own keys
/// for the other articulations (by their names: half open, chokes,
/// flams), the track's own row names over them.
fn from_plugin(t: &Track) -> Option<KitKeys> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirudrums")?;
    let e = crate::plugins::find(&s.plugin)?;
    if e.note_names.is_empty() {
        return None;
    }
    let mut rows: Vec<(u8, Slot, String)> = Vec::new();
    let mut later: Vec<(u8, Drum, Art, Option<u8>, String)> = Vec::new();
    for (k, n) in e.note_names {
        let name = t.drum.names.get(k).cloned().unwrap_or_else(|| {
            n.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ')
                .to_uppercase()
        });
        let core = GM
            .iter()
            .find(|g| g.0 == *k && *k < EXTRA_FROM)
            .map(|g| g.1);
        match (core, guess(&name)) {
            (Some(s), Some((d, _, _))) if d == s.drum => rows.push((*k, s, name)),
            (Some(s), None) => rows.push((*k, s, name)),
            (_, Some((d, a, i))) => later.push((*k, d, a, i, name)),
            (None, None) => {}
        }
    }
    // The other keys: their slot, or the next free one of that drum.
    // A numbered drum already there ("50 Tom 1" after "48 Tom 1") is a
    // second key of it (a row, no slot of its own).
    for (k, d, a, i, name) in later {
        let mut s = Slot::new(d, a, i.unwrap_or(0));
        if i.is_some() && rows.iter().any(|r| r.1 == s) {
            continue;
        }
        while rows.iter().any(|r| r.1 == s) {
            s.index += 1;
        }
        rows.push((k, s, name));
    }
    Some(KitKeys::of(&rows, KitFrom::Plugin))
}

/// The first key of the block of other articulations (docs/DRUMPACK.md).
const EXTRA_FROM: u8 = 60;

/// The kit as DRUMMER last wrote the track (`DrumView::roles`), else
/// General MIDI: what the notes on the track mean now.
pub fn written_kit(t: &Track) -> KitKeys {
    KitKeys::of_roles(&t.drum.roles).unwrap_or_else(KitKeys::gm)
}

/// A string slot of a plugin state (`string.NAME = "..."`).
fn string_of(state: &str, key: &str) -> Option<String> {
    crate::drumkit::string_slot(state, key).filter(|s| !s.is_empty())
}

/// ONE MIDI TRACK: the NIRUSAMPLE piece tracks that play `t`'s notes,
/// each its piece and keys.
fn from_piece_tracks(p: &Project, t: &Track) -> Option<KitKeys> {
    let mut items = Vec::new();
    for pt in p.tracks.iter().filter(|x| x.x.midi_from == Some(t.id)) {
        let Some(s) = pt.instrument.as_ref().filter(|s| s.plugin == "nirusample") else {
            continue;
        };
        let piece = string_of(&s.state, "piece").unwrap_or_default();
        let map = string_of(&s.state, "piece_map").unwrap_or_default();
        // The pack's group of the piece id (`KICK_..`, `AUX_SideStick`),
        // else the FEEL role the track was given.
        let group = piece
            .split(['_', ' '])
            .find(|w| !w.is_empty())
            .map(|w| niruaudio::drumpack::group_kind(w).role)
            .filter(|r| !r.is_empty());
        let role = group.or_else(|| {
            pt.x.feel.as_ref().map(|f| match f.role {
                crate::feel::Role::Kick => "kick",
                crate::feel::Role::Snare => "snare",
                crate::feel::Role::Hihat => "hihat",
                crate::feel::Role::Ride => "ride",
                crate::feel::Role::Toms => "toms",
                crate::feel::Role::Cymbal => "cymbals",
                _ => "perc",
            })
        });
        let role_word = role.unwrap_or("perc");
        // `Closed=42,Open=46` or `=36`; a kit SFZ's keys
        // (`sfz:KIT.sfz:42,44,46`) are read by General MIDI.
        let mut keys: Vec<(String, Vec<u8>)> = nirusample::multi::drumpack::PieceMap::parse(&map)
            .keys
            .into_iter()
            .filter(|(a, _)| !a.eq_ignore_ascii_case("sfz"))
            .collect();
        if keys.is_empty() {
            if let Some(list) = piece.strip_prefix("sfz:").and_then(|r| r.rsplit_once(':')) {
                let ks: Vec<u8> = list
                    .1
                    .split(',')
                    .filter_map(|k| k.trim().parse().ok())
                    .collect();
                keys.push((String::new(), ks));
            }
        }
        for (art, ks) in keys {
            for k in ks {
                let name = t
                    .drum
                    .names
                    .get(&k)
                    .cloned()
                    .unwrap_or_else(|| pt.name.clone());
                let slot = match role {
                    Some(_) => piece_slot(role_word, &art, &piece),
                    None => gm_slot(k).map(|s| (s.drum, s.art)),
                };
                if let Some((d, a)) = slot {
                    items.push((k, d, a, name, format!("{}:{piece}", pt.id)));
                }
            }
        }
    }
    (!items.is_empty()).then(|| KitKeys::of(&index_kit(&items), KitFrom::PieceTracks))
}

/// A NIRUDRUMS track on a drum pack: its kit map's rows.
/// A NIRUDRUMS 2.0 kit (text slot `kitspec`, drums from any packs): each
/// drum's role and articulation keys as the kit says.
fn from_spec(t: &Track) -> Option<KitKeys> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirudrums")?;
    let text = string_of(&s.state, "kitspec").filter(|x| !x.trim().is_empty())?;
    let spec = nirudrums::pack::KitSpec::parse(&text);
    let mut items = Vec::new();
    for sp in &spec.pieces {
        let label = sp.piece.split('_').skip(1).collect::<Vec<_>>().join(" ");
        let label = if label.is_empty() {
            sp.piece.clone()
        } else {
            label
        };
        for (art, keys) in &sp.keys {
            let a = if art.is_empty() { "Hit" } else { art.as_str() };
            let Some((dr, ar)) = piece_slot(&sp.role, a, &sp.piece) else {
                continue;
            };
            let name = if art.is_empty() {
                label.to_uppercase()
            } else {
                format!("{label} {art}").to_uppercase()
            };
            for &k in keys {
                items.push((k, dr, ar, name.clone(), format!("{}/{}", sp.pack, sp.piece)));
            }
        }
    }
    (!items.is_empty()).then(|| KitKeys::of(&index_kit(&items), KitFrom::Pack))
}

fn from_pack(t: &Track, dir: &Path) -> Option<KitKeys> {
    use niruaudio::drumpack;
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirudrums")?;
    let kit = crate::drumkit::totracks::kit_path(t, dir)?;
    if !drumpack::is_kit_pack(&kit) {
        return None;
    }
    let d = drumpack::read(&kit).ok()?;
    let want = string_of(&s.state, "kitmap");
    // The kit maps it has, then AUTO KIT (from the names).
    let mut maps: Vec<drumpack::KitMap> = drumpack::kit_choices(&d)
        .into_iter()
        .map(|i| d.kits[i].clone())
        .collect();
    maps.extend(drumpack::auto_kit(&d));
    let km = want
        .as_deref()
        .and_then(|w| maps.iter().find(|k| k.name.eq_ignore_ascii_case(w)))
        .or(maps.first())?;
    let km = match string_of(&s.state, "character") {
        Some(c) => drumpack::with_character(&d, km, &c),
        None => km.clone(),
    };
    let mut items = Vec::new();
    for r in &km.rows {
        let pc = &d.pieces[r.piece];
        let art = pc.arts.get(r.art).map(|a| a.name.as_str()).unwrap_or("Hit");
        let Some((dr, a)) = piece_slot(&pc.role, art, &pc.name) else {
            continue;
        };
        let name = if pc.arts.len() > 1 {
            format!("{} {}", pc.label, art).to_uppercase()
        } else {
            pc.label.to_uppercase()
        };
        items.push((r.key, dr, a, name, pc.base.clone()));
    }
    (!items.is_empty()).then(|| KitKeys::of(&index_kit(&items), KitFrom::Pack))
}

/// The track's row names ("HAT OPEN", "TOM 2"): slots by their words,
/// the rest of the keys by General MIDI.
fn from_names(t: &Track) -> Option<KitKeys> {
    if t.drum.names.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    for (k, n) in &t.drum.names {
        let l = n.to_ascii_lowercase();
        let w: Vec<&str> = l.split([' ', '_', '-']).filter(|w| !w.is_empty()).collect();
        let has = |x: &str| w.iter().any(|y| y.contains(x));
        let drum = if has("kick") || has("bd") || has("bass") {
            Some(Drum::Kick)
        } else if has("snare") || has("sd") {
            Some(Drum::Snare)
        } else if has("hat") || has("hh") {
            Some(Drum::Hihat)
        } else if has("ride") {
            Some(Drum::Ride)
        } else if has("tom") || has("floor") {
            Some(Drum::Tom)
        } else if has("crash") || has("china") || has("splash") || has("cym") {
            Some(Drum::Cymbal)
        } else {
            None
        };
        let Some(d) = drum else {
            if let Some(s) = gm_slot(*k) {
                items.push((*k, s.drum, s.art, n.clone(), format!("gm{k}")));
            }
            continue;
        };
        let role = match d {
            Drum::Kick => "kick",
            Drum::Snare => "snare",
            Drum::Hihat => "hihat",
            Drum::Ride => "ride",
            Drum::Tom => "toms",
            Drum::Cymbal => "cymbals",
            Drum::Perc => "perc",
        };
        let art = w.last().copied().unwrap_or("hit");
        if let Some((d, a)) = piece_slot(role, art, &l) {
            // Each name is its own drum, unless it is an articulation of
            // a hi-hat or a ride (one drum).
            let id = match d {
                Drum::Hihat | Drum::Ride => d.word().to_string(),
                _ => n.clone(),
            };
            items.push((*k, d, a, n.clone(), id));
        }
    }
    (!items.is_empty()).then(|| KitKeys::of(&index_kit(&items), KitFrom::Names))
}

/// The hits of notes as `from` plays them (notes on keys the kit does
/// not know are left out: `None` in the second list keeps their index).
pub fn to_hits(notes: &[Note], from: &KitKeys) -> (Vec<Hit>, Vec<usize>) {
    let mut hits = Vec::new();
    let mut left = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        match from
            .slot(n.2)
            .or_else(|| (from.from == KitFrom::Gm).then(|| gm_slot(n.2)).flatten())
        {
            Some(s) => hits.push(Hit {
                at: n.0,
                len: n.1,
                slot: s,
                vel: n.3,
            }),
            None => left.push(i),
        }
    }
    (hits, left)
}

/// Notes of `hits` in `kit` (a hit whose drum the kit lacks is dropped;
/// the count is returned). Toms and crashes beyond the kit's count map to
/// the nearest the kit has, toms spread over the kit's toms.
pub fn to_notes(hits: &[Hit], kit: &KitKeys, from_toms: u8) -> (Vec<Note>, usize) {
    let toms = kit.count(Drum::Tom);
    let mut out = Vec::new();
    let mut dropped = 0;
    for h in hits {
        let mut s = h.slot;
        if s.drum == Drum::Tom && from_toms > 1 && toms > 0 && from_toms != toms {
            let f = s.index as f64 / (from_toms - 1) as f64;
            s.index = (f * (toms - 1) as f64).round() as u8;
        }
        match kit.key(s) {
            Some(k) => out.push(Note(h.at, h.len, k, h.vel, 0)),
            None => dropped += 1,
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    (out, dropped)
}

/// FIT TO KIT: notes written for `from` moved to the keys of `to`; notes
/// on keys `from` does not know stay as they are. Returns the notes and
/// how many hits had no drum in the new kit (left on their keys).
pub fn retarget(notes: &[Note], from: &KitKeys, to: &KitKeys) -> (Vec<Note>, usize) {
    let (out, missing) = retarget_report(notes, from, to);
    (out, missing.iter().map(|m| m.2).sum())
}

/// FIT TO KIT with what the new kit lacks: the notes, and per drum the
/// new kit has no key for (slot, the key its hits stay on, how many).
pub fn retarget_report(
    notes: &[Note],
    from: &KitKeys,
    to: &KitKeys,
) -> (Vec<Note>, Vec<(Slot, u8, usize)>) {
    let toms = from.count(Drum::Tom).max(
        notes
            .iter()
            .filter_map(|n| from.slot(n.2))
            .filter(|s| s.drum == Drum::Tom)
            .map(|s| s.index + 1)
            .max()
            .unwrap_or(0),
    );
    let mut out = Vec::with_capacity(notes.len());
    let mut missing: Vec<(Slot, u8, usize)> = Vec::new();
    for n in notes {
        let s = from
            .slot(n.2)
            .or_else(|| (from.from == KitFrom::Gm).then(|| gm_slot(n.2)).flatten());
        let Some(s) = s else {
            out.push(*n);
            continue;
        };
        let (v, _) = to_notes(
            &[Hit {
                at: n.0,
                len: n.1,
                slot: s,
                vel: n.3,
            }],
            to,
            toms,
        );
        match v.first() {
            Some(m) => {
                let mut m2 = *n;
                m2.2 = m.2;
                out.push(m2);
            }
            None => {
                match missing.iter_mut().find(|m| m.0 == s && m.1 == n.2) {
                    Some(m) => m.2 += 1,
                    None => missing.push((s, n.2, 1)),
                }
                out.push(*n);
            }
        }
    }
    (out, missing)
}
