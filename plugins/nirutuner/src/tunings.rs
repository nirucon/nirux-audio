//! Note names, the tunings and which string a pitch is aimed at.

/// The tunings, in the order of the `tuning` parameter. Strings are MIDI
/// notes from the lowest (thickest) string to the highest.
pub struct Tuning {
    pub name: &'static str,
    pub strings: &'static [u8],
}

pub const TUNINGS: &[Tuning] = &[
    Tuning {
        name: "Chromatic",
        strings: &[],
    },
    Tuning {
        name: "Guitar Standard",
        strings: &[40, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "Drop D",
        strings: &[38, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "D Standard",
        strings: &[38, 43, 48, 53, 57, 62],
    },
    Tuning {
        name: "Drop C",
        strings: &[36, 43, 48, 53, 57, 62],
    },
    Tuning {
        name: "C Standard",
        strings: &[36, 41, 46, 51, 55, 60],
    },
    Tuning {
        name: "Drop B",
        strings: &[35, 42, 47, 52, 56, 61],
    },
    Tuning {
        name: "B Standard",
        strings: &[35, 40, 45, 50, 54, 59],
    },
    Tuning {
        name: "Drop A",
        strings: &[33, 40, 45, 50, 54, 59],
    },
    Tuning {
        name: "Open D",
        strings: &[38, 45, 50, 54, 57, 62],
    },
    Tuning {
        name: "Open C",
        strings: &[36, 43, 48, 55, 60, 64],
    },
    Tuning {
        name: "DADGAD",
        strings: &[38, 45, 50, 55, 57, 62],
    },
    Tuning {
        name: "7-string B",
        strings: &[35, 40, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "7-string Drop A",
        strings: &[33, 40, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "8-string F#",
        strings: &[30, 35, 40, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "Baritone B",
        strings: &[35, 40, 45, 50, 54, 59],
    },
    Tuning {
        name: "Bass 4 Standard",
        strings: &[28, 33, 38, 43],
    },
    Tuning {
        name: "Bass Drop D",
        strings: &[26, 33, 38, 43],
    },
    Tuning {
        name: "Bass 5 Standard",
        strings: &[23, 28, 33, 38, 43],
    },
    Tuning {
        name: "Bass Drop A",
        strings: &[21, 28, 33, 38, 43],
    },
    Tuning {
        name: "Bass C Standard",
        strings: &[24, 29, 34, 39],
    },
    // Added in 0.6 (append only).
    Tuning {
        name: "C# Standard",
        strings: &[37, 42, 47, 52, 56, 61],
    },
    Tuning {
        name: "A Standard",
        strings: &[33, 38, 43, 48, 52, 57],
    },
    Tuning {
        name: "Open G",
        strings: &[38, 43, 50, 55, 59, 62],
    },
    Tuning {
        name: "Bass B Standard",
        strings: &[23, 28, 33, 38],
    },
];

/// The tuning names for the parameter (kept in step with `TUNINGS`).
pub const NAMES: &[&str] = &[
    "Chromatic",
    "Guitar Standard",
    "Drop D",
    "D Standard",
    "Drop C",
    "C Standard",
    "Drop B",
    "B Standard",
    "Drop A",
    "Open D",
    "Open C",
    "DADGAD",
    "7-string B",
    "7-string Drop A",
    "8-string F#",
    "Baritone B",
    "Bass 4 Standard",
    "Bass Drop D",
    "Bass 5 Standard",
    "Bass Drop A",
    "Bass C Standard",
    "C# Standard",
    "A Standard",
    "Open G",
    "Bass B Standard",
];

pub const CHROMATIC: usize = 0;

const PITCH: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// The pitch class name of a MIDI note ("C#").
pub fn pitch_name(midi: i32) -> &'static str {
    PITCH[midi.rem_euclid(12) as usize]
}

/// The octave in scientific pitch notation (MIDI 60 is C4).
pub fn octave(midi: i32) -> i32 {
    midi.div_euclid(12) - 1
}

/// "E2", "F#1".
pub fn note_name(midi: i32) -> String {
    format!("{}{}", pitch_name(midi), octave(midi))
}

/// The frequency of a MIDI note at reference `a4`.
pub fn note_hz(midi: f32, a4: f32) -> f32 {
    a4 * ((midi - 69.0) / 12.0).exp2()
}

/// A pitch as a fractional MIDI note at reference `a4`.
pub fn midi_of(hz: f32, a4: f32) -> f32 {
    69.0 + 12.0 * (hz / a4).log2()
}

/// What the tuner aims at for one reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// The target note (the nearest note, or the string's note).
    pub midi: i32,
    /// The targeted string (0 is the lowest), None in chromatic mode.
    pub string: Option<usize>,
    /// Cents from the target (positive is sharp).
    pub cents: f32,
}

/// The target for `hz` with reference `a4` in tuning `tuning`.
pub fn target(hz: f32, a4: f32, tuning: usize) -> Target {
    let m = midi_of(hz.max(1.0), a4);
    let strings = TUNINGS.get(tuning).map_or(&[][..], |t| t.strings);
    if strings.is_empty() {
        let midi = m.round() as i32;
        return Target {
            midi,
            string: None,
            cents: (m - midi as f32) * 100.0,
        };
    }
    let mut best = 0;
    for (i, &s) in strings.iter().enumerate() {
        if (m - s as f32).abs() < (m - strings[best] as f32).abs() {
            best = i;
        }
    }
    let midi = strings[best] as i32;
    Target {
        midi,
        string: Some(best),
        cents: (m - midi as f32) * 100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_table() {
        assert_eq!(NAMES.len(), TUNINGS.len());
        for (n, t) in NAMES.iter().zip(TUNINGS) {
            assert_eq!(*n, t.name);
        }
        assert_eq!(TUNINGS.len(), 25);
        for t in &TUNINGS[1..] {
            assert!(t.strings.windows(2).all(|w| w[0] < w[1]), "{}", t.name);
        }
    }

    #[test]
    fn note_names() {
        assert_eq!(note_name(69), "A4");
        assert_eq!(note_name(40), "E2");
        assert_eq!(note_name(23), "B0");
        assert_eq!(note_name(30), "F#1");
        assert_eq!(note_name(60), "C4");
        assert!((note_hz(23.0, 440.0) - 30.8677).abs() < 1e-3);
        assert!((note_hz(21.0, 440.0) - 27.5).abs() < 1e-4);
    }

    fn names(t: usize) -> Vec<String> {
        TUNINGS[t]
            .strings
            .iter()
            .map(|&s| note_name(s as i32))
            .collect()
    }

    #[test]
    fn the_tunings_have_the_right_notes() {
        let want: &[(&str, &str)] = &[
            ("Guitar Standard", "E2 A2 D3 G3 B3 E4"),
            ("Drop D", "D2 A2 D3 G3 B3 E4"),
            ("D Standard", "D2 G2 C3 F3 A3 D4"),
            ("Drop C", "C2 G2 C3 F3 A3 D4"),
            ("C Standard", "C2 F2 A#2 D#3 G3 C4"),
            ("Drop B", "B1 F#2 B2 E3 G#3 C#4"),
            ("B Standard", "B1 E2 A2 D3 F#3 B3"),
            ("Drop A", "A1 E2 A2 D3 F#3 B3"),
            ("Open D", "D2 A2 D3 F#3 A3 D4"),
            ("Open C", "C2 G2 C3 G3 C4 E4"),
            ("DADGAD", "D2 A2 D3 G3 A3 D4"),
            ("7-string B", "B1 E2 A2 D3 G3 B3 E4"),
            ("7-string Drop A", "A1 E2 A2 D3 G3 B3 E4"),
            ("8-string F#", "F#1 B1 E2 A2 D3 G3 B3 E4"),
            ("Baritone B", "B1 E2 A2 D3 F#3 B3"),
            ("Bass 4 Standard", "E1 A1 D2 G2"),
            ("Bass Drop D", "D1 A1 D2 G2"),
            ("Bass 5 Standard", "B0 E1 A1 D2 G2"),
            ("Bass Drop A", "A0 E1 A1 D2 G2"),
            ("Bass C Standard", "C1 F1 A#1 D#2"),
            ("C# Standard", "C#2 F#2 B2 E3 G#3 C#4"),
            ("A Standard", "A1 D2 G2 C3 E3 A3"),
            ("Open G", "D2 G2 D3 G3 B3 D4"),
            ("Bass B Standard", "B0 E1 A1 D2"),
        ];
        for (name, notes) in want {
            let t = NAMES.iter().position(|n| n == name).unwrap();
            assert_eq!(names(t).join(" "), *notes, "{name}");
        }
    }

    #[test]
    fn chromatic_takes_the_nearest_note() {
        let t = target(440.0, 440.0, CHROMATIC);
        assert_eq!((t.midi, t.string), (69, None));
        assert!(t.cents.abs() < 1e-3);
        // 20 cents sharp of A4.
        let t = target(440.0 * (0.2f32 / 12.0).exp2(), 440.0, CHROMATIC);
        assert_eq!(t.midi, 69);
        assert!((t.cents - 20.0).abs() < 0.01);
        // 40 cents flat of A#4 rounds to A#4.
        let t = target(note_hz(69.6, 440.0), 440.0, CHROMATIC);
        assert_eq!(t.midi, 70);
        assert!((t.cents + 40.0).abs() < 0.01);
        // Reference 432: 432 Hz is A4 in tune, 440 Hz is 31.8 cents sharp.
        let t = target(432.0, 432.0, CHROMATIC);
        assert_eq!(t.midi, 69);
        assert!(t.cents.abs() < 1e-3);
        let t = target(440.0, 432.0, CHROMATIC);
        assert!((t.cents - 31.77).abs() < 0.02, "{}", t.cents);
    }

    #[test]
    fn strings_are_targeted_per_tuning() {
        for (ti, t) in TUNINGS.iter().enumerate().skip(1) {
            for (si, &s) in t.strings.iter().enumerate() {
                // In tune, a little flat and a little sharp: always this string.
                for off in [0.0f32, -0.3, 0.3, -0.8, 0.8] {
                    let hz = note_hz(s as f32 + off, 440.0);
                    let tg = target(hz, 440.0, ti);
                    assert_eq!(tg.string, Some(si), "{} string {si} off {off}", t.name);
                    assert_eq!(tg.midi, s as i32);
                    assert!((tg.cents - off * 100.0).abs() < 0.05, "{}", tg.cents);
                }
            }
        }
        // Guitar standard: a G2 (two semitones under A2, three over E2) aims at A2.
        let gs = 1;
        let tg = target(note_hz(43.0, 440.0), 440.0, gs);
        assert_eq!(tg.string, Some(1));
        assert!((tg.cents + 200.0).abs() < 0.05);
        // Drop D: a low D2 is string 6 (index 0), E2 is 200 cents sharp of it.
        let dd = NAMES.iter().position(|n| *n == "Drop D").unwrap();
        let tg = target(note_hz(40.0, 440.0), 440.0, dd);
        assert_eq!(tg.string, Some(0));
        assert!((tg.cents - 200.0).abs() < 0.05);
        // Bass 5: the low B at 30.87 Hz.
        let b5 = NAMES.iter().position(|n| *n == "Bass 5 Standard").unwrap();
        let tg = target(30.87, 440.0, b5);
        assert_eq!((tg.midi, tg.string), (23, Some(0)));
        // A different reference moves every string target.
        let tg = target(note_hz(40.0, 415.0), 415.0, gs);
        assert_eq!(tg.string, Some(0));
        assert!(tg.cents.abs() < 0.05);
        let tg = target(note_hz(40.0, 440.0), 415.0, gs);
        assert!((tg.cents - 101.3).abs() < 0.2, "{}", tg.cents);
    }
}
