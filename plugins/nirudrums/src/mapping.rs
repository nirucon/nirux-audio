//! MIDI note layouts: which articulation (or choke, flam, CC4 hi-hat) a
//! key plays in each mapping preset. Sources and confidence are listed in
//! NOTES.md; the GM map is NIRUDRUMS' default and has REAPER note names.
use crate::kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Play an articulation.
    Art(u8),
    /// A flam: a soft grace note just before the main hit.
    Flam(u8),
    /// The hi-hat as the pedal (CC4) sets it: closed, tight, half, open.
    HatVar,
    /// Stop a piece ringing (a cymbal grab).
    Choke(u8),
    /// Stop every cymbal.
    ChokeAll,
}

impl Target {
    pub fn art(self) -> Option<u8> {
        match self {
            Target::Art(a) | Target::Flam(a) => Some(a),
            Target::HatVar => Some(HAT_HALF),
            _ => None,
        }
    }
}

pub struct Map {
    pub name: &'static str,
    pub entries: &'static [(u8, Target)],
}

impl Map {
    pub fn target(&self, key: u8) -> Option<Target> {
        self.entries.iter().find(|e| e.0 == key).map(|e| e.1)
    }
}

use Target::{Art as A, Choke as C, Flam as F};

/// Piece numbers for chokes (see `kit::P_*`).
const CR1: u8 = P_CRASH1 as u8;
const CR2: u8 = P_CRASH2 as u8;
const CHI: u8 = P_CHINA as u8;
const SPL: u8 = P_SPLASH as u8;
const RID: u8 = P_RIDE as u8;
const SNR: u8 = P_SNARE as u8;

/// General MIDI plus NIRUDRUMS' extras below key 35 (articulations GM
/// does not have, flams and cymbal chokes).
pub static GM: &[(u8, Target)] = &[
    (21, A(HAT_SPLASH)),
    (22, A(HAT_TIGHT)),
    (23, A(HAT_HALF)),
    (24, Target::HatVar),
    (25, F(SNARE)),
    (26, C(CR1)),
    (27, C(CR2)),
    (28, C(CHI)),
    (29, C(SPL)),
    (30, C(RID)),
    (31, Target::ChokeAll),
    (32, F(TOM1)),
    (33, F(TOM3)),
    (34, A(RIDE_EDGE)),
    (35, A(KICK)),
    (36, A(KICK)),
    (37, A(SNARE_STICK)),
    (38, A(SNARE)),
    (39, A(CLAP)),
    (40, A(SNARE_RIM)),
    (41, A(TOM4)),
    (42, A(HAT_CLOSED)),
    (43, A(TOM3)),
    (44, A(HAT_PEDAL)),
    (45, A(TOM2)),
    (46, A(HAT_OPEN)),
    (47, A(TOM2)),
    (48, A(TOM1)),
    (49, A(CRASH1)),
    (50, A(TOM1)),
    (51, A(RIDE)),
    (52, A(CHINA)),
    (53, A(RIDE_BELL)),
    (54, A(TAMBOURINE)),
    (55, A(SPLASH)),
    (56, A(COWBELL)),
    (57, A(CRASH2)),
    (59, A(RIDE_EDGE)),
];

/// Toontrack (Superior Drummer 3, EZdrummer 2 and 3) GM-extended layout.
pub static SD3: &[(u8, Target)] = &[
    (1, A(CLAP)),
    (3, A(TAMBOURINE)),
    (11, A(HAT_CLOSED)),
    (12, A(HAT_TIGHT)),
    (13, A(HAT_HALF)),
    (14, A(HAT_HALF)),
    (15, A(HAT_OPEN)),
    (16, A(HAT_OPEN)),
    (17, A(HAT_OPEN)),
    (21, A(HAT_PEDAL)),
    (22, A(HAT_CLOSED)),
    (23, A(HAT_SPLASH)),
    (24, A(HAT_HALF)),
    (25, A(HAT_HALF)),
    (26, A(HAT_OPEN)),
    (33, A(SNARE)),
    (34, A(KICK)),
    (35, A(KICK)),
    (36, A(KICK)),
    (37, A(SNARE_STICK)),
    (38, A(SNARE)),
    (39, A(SNARE)),
    (40, A(SNARE_RIM)),
    (41, A(TOM4)),
    (42, A(HAT_CLOSED)),
    (43, A(TOM3)),
    (44, A(HAT_PEDAL)),
    (45, A(TOM2)),
    (46, A(HAT_OPEN)),
    (47, A(TOM2)),
    (48, A(TOM1)),
    (49, A(CRASH1)),
    (50, C(CR1)),
    (51, A(RIDE)),
    (52, A(CHINA)),
    (53, A(RIDE_BELL)),
    (54, C(CHI)),
    (55, A(CRASH2)),
    (56, C(CR2)),
    (57, A(SPLASH)),
    (58, C(SPL)),
    (59, A(RIDE_EDGE)),
    (60, A(HAT_OPEN)),
    (61, A(HAT_CLOSED)),
    (62, A(HAT_TIGHT)),
    (63, A(HAT_TIGHT)),
    (65, A(HAT_CLOSED)),
    (67, A(SNARE_STICK)),
    (69, F(SNARE)),
    (71, A(SNARE_STICK)),
];

/// GetGood Drums (Modern & Massive 2 default layout).
pub static GGD: &[(u8, Target)] = &[
    (36, A(KICK)),
    (37, A(SNARE_STICK)),
    (38, A(SNARE)),
    (39, A(SNARE)),
    (42, A(TOM1)),
    (43, A(TOM2)),
    (44, A(TOM2)),
    (45, A(TOM3)),
    (46, A(TOM3)),
    (47, A(TOM4)),
    (48, A(TOM4)),
    (49, A(HAT_TIGHT)),
    (50, A(HAT_TIGHT)),
    (51, A(HAT_CLOSED)),
    (52, A(HAT_CLOSED)),
    (53, A(HAT_HALF)),
    (54, A(HAT_OPEN)),
    (55, A(HAT_OPEN)),
    (56, A(HAT_PEDAL)),
    (57, A(HAT_SPLASH)),
    (58, A(CRASH1)),
    (59, C(CR1)),
    (60, A(CRASH2)),
    (61, C(CR2)),
    (64, A(CRASH2)),
    (65, C(CR2)),
    (68, A(RIDE)),
    (69, A(RIDE_BELL)),
    (70, A(RIDE_EDGE)),
    (71, C(RID)),
    (74, A(CHINA)),
    (75, C(CHI)),
    (76, A(SPLASH)),
    (77, C(SPL)),
];

/// Addictive Drums 2 default layout.
pub static AD2: &[(u8, Target)] = &[
    (7, Target::HatVar),
    (8, Target::HatVar),
    (9, Target::HatVar),
    (36, A(KICK)),
    (37, A(SNARE_RIM)),
    (38, A(SNARE)),
    (39, A(SNARE_RIM)),
    (40, A(SNARE)),
    (41, A(SNARE_RIM)),
    (42, A(SNARE_STICK)),
    (43, A(SNARE)),
    (44, A(SNARE_STICK)),
    (48, A(HAT_PEDAL)),
    (49, A(HAT_TIGHT)),
    (50, A(HAT_TIGHT)),
    (51, A(HAT_CLOSED)),
    (52, A(HAT_CLOSED)),
    (53, A(HAT_CLOSED)),
    (54, A(HAT_HALF)),
    (55, A(HAT_HALF)),
    (56, A(HAT_OPEN)),
    (57, A(HAT_OPEN)),
    (58, A(HAT_OPEN)),
    (59, A(HAT_SPLASH)),
    (60, A(RIDE)),
    (61, A(RIDE_BELL)),
    (62, A(RIDE_EDGE)),
    (63, C(RID)),
    (65, A(TOM4)),
    (66, A(TOM4)),
    (67, A(TOM3)),
    (68, A(TOM3)),
    (69, A(TOM2)),
    (70, A(TOM2)),
    (71, A(TOM1)),
    (72, A(TOM1)),
    (77, A(CRASH1)),
    (78, C(CR1)),
    (79, A(CRASH2)),
    (80, C(CR2)),
    (81, A(SPLASH)),
    (82, C(SPL)),
    (91, A(CHINA)),
    (92, C(CHI)),
];

/// MT Power Drum Kit 2 (the vendor's REAPER drum map).
pub static MTPOWER: &[(u8, Target)] = &[
    (35, A(KICK)),
    (36, A(KICK)),
    (37, A(SNARE_STICK)),
    (38, A(SNARE)),
    (39, A(SNARE)),
    (40, A(SNARE)),
    (41, A(TOM3)),
    (42, A(HAT_CLOSED)),
    (43, A(TOM3)),
    (44, A(HAT_HALF)),
    (45, A(TOM2)),
    (46, A(HAT_OPEN)),
    (47, A(TOM2)),
    (48, A(TOM1)),
    (49, A(CRASH1)),
    (50, A(TOM1)),
    (51, A(RIDE)),
    (52, A(CHINA)),
    (53, A(RIDE_BELL)),
    (55, A(SPLASH)),
    (57, A(CRASH2)),
    (58, C(CR2)),
    (60, A(HAT_OPEN)),
    (61, A(HAT_HALF)),
    (62, A(HAT_CLOSED)),
    (63, A(HAT_CLOSED)),
    (65, A(HAT_PEDAL)),
    (83, Target::ChokeAll),
];

/// DrumGizmo's DRSKit basic map, as articulations (for kits of another
/// format played from a DrumGizmo-style MIDI part).
pub static DRUMGIZMO: &[(u8, Target)] = &[
    (35, A(KICK)),
    (36, A(KICK)),
    (37, A(SNARE_STICK)),
    (38, A(SNARE)),
    (40, C(SNR)),
    (41, A(TOM3)),
    (42, A(HAT_CLOSED)),
    (43, A(TOM2)),
    (44, A(HAT_PEDAL)),
    (45, A(TOM2)),
    (46, A(HAT_HALF)),
    (47, A(TOM1)),
    (48, A(TOM1)),
    (49, A(CRASH1)),
    (51, A(RIDE)),
    (52, A(CHINA)),
    (53, A(RIDE_BELL)),
    (55, A(SPLASH)),
    (56, A(HAT_CLOSED)),
    (57, A(CRASH2)),
    (58, A(HAT_OPEN)),
    (61, A(HAT_OPEN)),
    (63, C(RID)),
    (66, A(RIDE_EDGE)),
];

pub static MAPS: [Map; 6] = [
    Map {
        name: "General MIDI",
        entries: GM,
    },
    Map {
        name: "Superior Drummer 3 / EZdrummer",
        entries: SD3,
    },
    Map {
        name: "GetGood Drums",
        entries: GGD,
    },
    Map {
        name: "Addictive Drums 2",
        entries: AD2,
    },
    Map {
        name: "MT Power Drum Kit 2",
        entries: MTPOWER,
    },
    Map {
        name: "DrumGizmo (DRSKit)",
        entries: DRUMGIZMO,
    },
];

/// The mapping choice that plays the kit's own map.
pub const KIT_MAP: usize = 6;

/// What a key does: through a mapping preset or the kit's own map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// An articulation (through the kit's art map and fallbacks).
    Target(Target),
    /// One of the kit's instruments directly (its own map).
    Instrument(usize, bool),
}

pub fn resolve(map: usize, key: u8, kit: &KitData) -> Option<Play> {
    if map >= KIT_MAP || kit.own_map {
        let i = kit.key_map[key as usize & 127];
        if i != NONE {
            return Some(Play::Instrument(i as usize, false));
        }
        // A kit without its own map (the built-in kit, WAV folders): GM.
        if kit.key_map.iter().all(|&k| k == NONE) {
            return MAPS[0].target(key).map(Play::Target);
        }
        return None;
    }
    MAPS[map.min(MAPS.len() - 1)].target(key).map(Play::Target)
}

/// REAPER and CLAP note names of the default (GM) map.
pub static NOTE_NAMES: [(u8, &str); 38] = [
    (21, "21 Hi-hat Foot Splash"),
    (22, "22 Hi-hat Tight"),
    (23, "23 Hi-hat Half Open"),
    (24, "24 Hi-hat CC4 Pedal"),
    (25, "25 Snare Flam"),
    (26, "26 Crash 1 Choke"),
    (27, "27 Crash 2 Choke"),
    (28, "28 China Choke"),
    (29, "29 Splash Choke"),
    (30, "30 Ride Choke"),
    (31, "31 All Cymbals Choke"),
    (32, "32 Tom 1 Flam"),
    (33, "33 Tom 3 Flam"),
    (34, "34 Ride Edge"),
    (35, "35 Kick"),
    (36, "36 Kick"),
    (37, "37 Snare Side Stick"),
    (38, "38 Snare"),
    (39, "39 Clap"),
    (40, "40 Snare Rimshot"),
    (41, "41 Tom 4"),
    (42, "42 Hi-hat Closed"),
    (43, "43 Tom 3"),
    (44, "44 Hi-hat Pedal"),
    (45, "45 Tom 2"),
    (46, "46 Hi-hat Open"),
    (47, "47 Tom 2"),
    (48, "48 Tom 1"),
    (49, "49 Crash 1"),
    (50, "50 Tom 1"),
    (51, "51 Ride"),
    (52, "52 China"),
    (53, "53 Ride Bell"),
    (54, "54 Tambourine"),
    (55, "55 Splash"),
    (56, "56 Cowbell"),
    (57, "57 Crash 2"),
    (59, "59 Ride Edge"),
];

/// A target as the Mapping view names it.
pub fn target_name(t: Target) -> String {
    match t {
        Target::Art(a) => ART_NAMES[a as usize].to_string(),
        Target::Flam(a) => format!("{} Flam", ART_NAMES[a as usize]),
        Target::HatVar => "Hi-hat CC4 Pedal".into(),
        Target::Choke(p) => format!("{} Choke", crate::params::PIECE_NAMES[p as usize]),
        Target::ChokeAll => "All Cymbals Choke".into(),
    }
}

/// The note name of a key with middle C = C4 = 60 (REAPER's default).
pub fn key_name(key: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[key as usize % 12], key as i32 / 12 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names_match_the_gm_map() {
        assert_eq!(NOTE_NAMES.len(), GM.len());
        for ((k, name), (gk, t)) in NOTE_NAMES.iter().zip(GM.iter()) {
            assert_eq!(k, gk);
            assert_eq!(*name, format!("{k} {}", target_name(*t)));
        }
        // The shipped REAPER file is the same list.
        let file = include_str!("../reaper/NIRUDRUMS.txt");
        let lines: Vec<&str> = file.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(lines.len(), NOTE_NAMES.len());
        for (l, (k, n)) in lines.iter().zip(NOTE_NAMES.iter()) {
            assert_eq!(*l, format!("{k} {n}"));
        }
    }

    #[test]
    fn every_map_has_unique_keys() {
        for m in &MAPS {
            for (i, a) in m.entries.iter().enumerate() {
                assert!(a.0 < 128);
                assert!(
                    m.entries[i + 1..].iter().all(|b| b.0 != a.0),
                    "{} {}",
                    m.name,
                    a.0
                );
            }
            assert!(m.entries.iter().any(|e| e.1 == A(KICK)), "{}", m.name);
            assert!(m.entries.iter().any(|e| e.1 == A(SNARE)), "{}", m.name);
        }
    }
}
