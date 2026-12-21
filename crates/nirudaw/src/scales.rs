//! Scales for the piano roll's highlight and lock. (Owner: the offline
//! work.)

/// A scale: semitone steps from the root that belong to it (0 first).
#[derive(Debug, PartialEq, Eq)]
pub struct Scale {
    pub name: &'static str,
    pub steps: &'static [u8],
}

static ALL: &[Scale] = &[
    Scale {
        name: "Major",
        steps: &[0, 2, 4, 5, 7, 9, 11],
    },
    Scale {
        name: "Minor",
        steps: &[0, 2, 3, 5, 7, 8, 10],
    },
    Scale {
        name: "Harmonic minor",
        steps: &[0, 2, 3, 5, 7, 8, 11],
    },
    Scale {
        name: "Melodic minor",
        steps: &[0, 2, 3, 5, 7, 9, 11],
    },
    Scale {
        name: "Dorian",
        steps: &[0, 2, 3, 5, 7, 9, 10],
    },
    Scale {
        name: "Phrygian",
        steps: &[0, 1, 3, 5, 7, 8, 10],
    },
    Scale {
        name: "Phrygian dominant",
        steps: &[0, 1, 4, 5, 7, 8, 10],
    },
    Scale {
        name: "Lydian",
        steps: &[0, 2, 4, 6, 7, 9, 11],
    },
    Scale {
        name: "Mixolydian",
        steps: &[0, 2, 4, 5, 7, 9, 10],
    },
    Scale {
        name: "Locrian",
        steps: &[0, 1, 3, 5, 6, 8, 10],
    },
    Scale {
        name: "Pentatonic major",
        steps: &[0, 2, 4, 7, 9],
    },
    Scale {
        name: "Pentatonic minor",
        steps: &[0, 3, 5, 7, 10],
    },
    Scale {
        name: "Blues",
        steps: &[0, 3, 5, 6, 7, 10],
    },
    Scale {
        name: "Whole tone",
        steps: &[0, 2, 4, 6, 8, 10],
    },
    Scale {
        name: "Diminished (whole-half)",
        steps: &[0, 2, 3, 5, 6, 8, 9, 11],
    },
    Scale {
        name: "Diminished (half-whole)",
        steps: &[0, 1, 3, 4, 6, 7, 9, 10],
    },
    Scale {
        name: "Hungarian minor",
        steps: &[0, 2, 3, 6, 7, 8, 11],
    },
    Scale {
        name: "Double harmonic",
        steps: &[0, 1, 4, 5, 7, 8, 11],
    },
    Scale {
        name: "Chromatic",
        steps: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
];

/// Every scale, the common ones first (major, minor, ... phrygian,
/// locrian, harmonic minor, whole tone, ...).
pub fn all() -> &'static [Scale] {
    ALL
}

/// A scale by name, ignoring case, spaces, dashes and underscores
/// ("natural minor" and "aeolian" are the minor, "ionian" the major).
pub fn find(name: &str) -> Option<&'static Scale> {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let n = norm(name);
    let n = match n.as_str() {
        "naturalminor" | "aeolian" => "minor".to_string(),
        "ionian" => "major".to_string(),
        "diminished" | "octatonic" => "diminishedwholehalf".to_string(),
        _ => n,
    };
    ALL.iter().find(|s| norm(s.name) == n)
}

/// Whether `key` (0..127) is in the scale on `root` (0..11, 0 = C).
pub fn contains(s: &Scale, root: u8, key: u8) -> bool {
    let pc = (key as i32 - root as i32).rem_euclid(12) as u8;
    s.steps.contains(&pc)
}

/// The nearest key in the scale: `dir` > 0 searches up first, < 0 down
/// first, 0 the nearest (down on a tie). A key in the scale stays. "Up
/// first" means the nearest scale key above; only when there is none
/// (at the top of the MIDI range) the nearest below is taken (and the
/// other way round). The result is always 0..127.
pub fn snap(s: &Scale, root: u8, key: u8, dir: i32) -> u8 {
    let key = key.min(127);
    if s.steps.is_empty() || contains(s, root, key) {
        return key;
    }
    let up = (key..=127).find(|&k| contains(s, root, k));
    let down = (0..=key).rev().find(|&k| contains(s, root, k));
    match (dir.signum(), up, down) {
        (1, Some(u), _) => u,
        (-1, _, Some(d)) => d,
        (_, Some(u), Some(d)) => {
            if u - key < key - d {
                u
            } else {
                d
            }
        }
        (_, Some(u), None) => u,
        (_, None, Some(d)) => d,
        (_, None, None) => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scale_is_well_formed() {
        assert!(all().len() >= 19);
        for s in all() {
            assert_eq!(s.steps[0], 0, "{}", s.name);
            assert!(s.steps.windows(2).all(|w| w[0] < w[1]), "{}", s.name);
            assert!(s.steps.iter().all(|&x| x < 12), "{}", s.name);
            assert_eq!(find(s.name), Some(s));
        }
        assert_eq!(all()[0].name, "Major");
        assert_eq!(all()[1].name, "Minor");
        for n in [
            "major",
            "natural minor",
            "harmonic_minor",
            "Melodic-Minor",
            "dorian",
            "phrygian",
            "phrygian dominant",
            "lydian",
            "mixolydian",
            "locrian",
            "whole tone",
            "diminished",
            "diminished (half-whole)",
            "pentatonic major",
            "pentatonic minor",
            "blues",
            "hungarian minor",
            "double harmonic",
            "chromatic",
            "aeolian",
            "ionian",
        ] {
            assert!(find(n).is_some(), "{n}");
        }
        assert_eq!(find("nope"), None);
        // Modes of the major scale are rotations of it.
        let major = find("major").unwrap();
        for (mode, shift) in [
            ("dorian", 2),
            ("phrygian", 4),
            ("lydian", 5),
            ("mixolydian", 7),
            ("minor", 9),
            ("locrian", 11),
        ] {
            let m = find(mode).unwrap();
            for k in 0..12u8 {
                assert_eq!(contains(m, shift, k), contains(major, 0, k), "{mode} {k}");
            }
        }
    }

    #[test]
    fn contains_follows_the_root() {
        let major = find("major").unwrap();
        // C major: white keys.
        let white: Vec<u8> = (60..72).filter(|&k| contains(major, 0, k)).collect();
        assert_eq!(white, vec![60, 62, 64, 65, 67, 69, 71]);
        // D major has F# (66) and C# (61), not F (65).
        assert!(contains(major, 2, 66));
        assert!(contains(major, 2, 61));
        assert!(!contains(major, 2, 65));
        // Keys below the root's octave.
        assert!(contains(major, 11, 11));
        assert!(contains(major, 11, 1));
        assert!(contains(major, 0, 0));
        assert!(!contains(major, 0, 1));
    }

    #[test]
    fn snap_directions_and_ties() {
        let major = find("major").unwrap();
        // In the scale: stays.
        assert_eq!(snap(major, 0, 64, 1), 64);
        // C# (61): up first D, down first C, nearest: a tie, so down.
        assert_eq!(snap(major, 0, 61, 1), 62);
        assert_eq!(snap(major, 0, 61, -1), 60);
        assert_eq!(snap(major, 0, 61, 0), 60);
        // Pentatonic minor on A: A C D E G. B (71) is 2 above A, 1 below C.
        let pm = find("pentatonic minor").unwrap();
        assert_eq!(snap(pm, 9, 71, 0), 72);
        assert_eq!(snap(pm, 9, 71, -5), 69);
        // F (65) in A pentatonic minor: E (64) nearer than G (67).
        assert_eq!(snap(pm, 9, 65, 0), 64);
        assert_eq!(snap(pm, 9, 65, 1), 67);
        // Edges: nothing above 127 in C major at 127 (G), so down.
        assert_eq!(snap(major, 1, 127, 1), 126);
        assert_eq!(snap(major, 2, 0, -1), 1);
        assert_eq!(snap(major, 0, 200, 0), 127);
        let chrom = find("chromatic").unwrap();
        for k in 0..128 {
            assert_eq!(snap(chrom, 5, k, 0), k);
        }
    }
}
