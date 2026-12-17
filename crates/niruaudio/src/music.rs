//! Scales and the seeded hash of the generative plugins (since 0.27).
//!
//! NIRUDAMB's KEY wrote these first (its ten modes are the first ten
//! here, unchanged, so its harmony and its golden fingerprints stay as
//! they were); NIRUOMEN uses the whole list. Everything here is plain
//! arithmetic on fixed tables: no allocation, safe on the audio thread.

/// The scales, by name. The first ten are NIRUDAMB's KEY modes in its
/// parameter order; never reorder them.
pub const SCALE_NAMES: [&str; 18] = [
    "Aeolian",
    "Dorian",
    "Phrygian",
    "Locrian",
    "Harmonic minor",
    "Phrygian dominant",
    "Hungarian minor",
    "Double harmonic",
    "Octatonic",
    "Dark five",
    "Melodic minor",
    "Neapolitan minor",
    "Persian",
    "Whole-tone",
    "Minor pentatonic",
    "Hirajoshi",
    "Ionian",
    "Lydian",
];

/// Semitones of each scale from its root (ascending, first 0).
pub const SCALE_STEPS: [&[u8]; 18] = [
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 9, 10],
    &[0, 1, 3, 5, 7, 8, 10],
    &[0, 1, 3, 5, 6, 8, 10],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 1, 4, 5, 7, 8, 10],
    &[0, 2, 3, 6, 7, 8, 11],
    &[0, 1, 4, 5, 7, 8, 11],
    &[0, 1, 3, 4, 6, 7, 9, 10],
    &[0, 1, 5, 7, 8],
    &[0, 2, 3, 5, 7, 9, 11],
    &[0, 1, 3, 5, 7, 8, 11],
    &[0, 1, 4, 5, 6, 8, 11],
    &[0, 2, 4, 6, 8, 10],
    &[0, 3, 5, 7, 10],
    &[0, 2, 3, 7, 8],
    &[0, 2, 4, 5, 7, 9, 11],
    &[0, 2, 4, 6, 7, 9, 11],
];

/// Note names from C.
pub const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Seeds 1 to 256 (a choice, so hosts step through whole numbers).
pub const SEEDS: [&str; 256] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17",
    "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33",
    "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49",
    "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63", "64", "65",
    "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79", "80", "81",
    "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95", "96", "97",
    "98", "99", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111",
    "112", "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124",
    "125", "126", "127", "128", "129", "130", "131", "132", "133", "134", "135", "136", "137",
    "138", "139", "140", "141", "142", "143", "144", "145", "146", "147", "148", "149", "150",
    "151", "152", "153", "154", "155", "156", "157", "158", "159", "160", "161", "162", "163",
    "164", "165", "166", "167", "168", "169", "170", "171", "172", "173", "174", "175", "176",
    "177", "178", "179", "180", "181", "182", "183", "184", "185", "186", "187", "188", "189",
    "190", "191", "192", "193", "194", "195", "196", "197", "198", "199", "200", "201", "202",
    "203", "204", "205", "206", "207", "208", "209", "210", "211", "212", "213", "214", "215",
    "216", "217", "218", "219", "220", "221", "222", "223", "224", "225", "226", "227", "228",
    "229", "230", "231", "232", "233", "234", "235", "236", "237", "238", "239", "240", "241",
    "242", "243", "244", "245", "246", "247", "248", "249", "250", "251", "252", "253", "254",
    "255", "256",
];

/// A root and a scale (`mode` indexes `SCALE_STEPS`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub root: u8,
    pub mode: usize,
}

impl Scale {
    pub fn new(root: usize, mode: usize) -> Scale {
        Scale {
            root: (root % 12) as u8,
            mode: mode.min(SCALE_STEPS.len() - 1),
        }
    }

    /// The scale's semitones from the root.
    pub fn steps(&self) -> &'static [u8] {
        SCALE_STEPS[self.mode.min(SCALE_STEPS.len() - 1)]
    }

    /// Whether note `n` (any octave) is in the scale.
    pub fn contains(&self, n: i32) -> bool {
        let pc = (n - self.root as i32).rem_euclid(12) as u8;
        self.steps().contains(&pc)
    }

    /// The scale note nearest `n` (a tie goes down: darker).
    pub fn snap(&self, n: i32) -> i32 {
        for d in 0..12 {
            if self.contains(n - d) {
                return n - d;
            }
            if self.contains(n + d) {
                return n + d;
            }
        }
        n
    }

    /// Scale degree (index into the scale, counted across octaves) of a
    /// scale note `n`.
    pub fn degree(&self, n: i32) -> i32 {
        let rel = n - self.root as i32;
        let oct = rel.div_euclid(12);
        let pc = rel.rem_euclid(12) as u8;
        let st = self.steps();
        let i = st.iter().position(|s| *s == pc).unwrap_or(0) as i32;
        oct * st.len() as i32 + i
    }

    /// The note of scale degree `d` (degree 0 is the root in octave -1,
    /// MIDI note `root`).
    pub fn note(&self, d: i32) -> i32 {
        let st = self.steps();
        let len = st.len() as i32;
        self.root as i32 + d.div_euclid(len) * 12 + st[d.rem_euclid(len) as usize] as i32
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Scale steps in an octave.
    pub fn len(&self) -> usize {
        self.steps().len()
    }
}

/// A 32-bit hash of a seed and a counter (splitmix).
pub fn hash(seed: u32, j: u64) -> u32 {
    let mut z = (seed as u64) << 32 ^ j.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as u32
}

/// A uniform number in [0, 1) from a seed and a counter.
pub fn unit(seed: u32, j: u64) -> f32 {
    (hash(seed, j) >> 8) as f32 / (1u32 << 24) as f32
}

/// A note's name with its octave ("A#2"; MIDI 60 is "C4").
pub fn note_name(key: u8) -> String {
    format!("{}{}", NOTE_NAMES[key as usize % 12], key as i32 / 12 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_ascending_and_start_on_the_root() {
        for (name, st) in SCALE_NAMES.iter().zip(SCALE_STEPS.iter()) {
            assert_eq!(st[0], 0, "{name}");
            assert!(st.windows(2).all(|w| w[0] < w[1]), "{name}");
            assert!(*st.last().unwrap() < 12, "{name}");
        }
    }

    #[test]
    fn degrees_and_notes_agree() {
        for mode in 0..SCALE_STEPS.len() {
            let s = Scale::new(9, mode);
            for d in -20..30 {
                let n = s.note(d);
                assert!(s.contains(n));
                assert_eq!(s.degree(n), d, "mode {mode} degree {d}");
            }
            for n in 20..100 {
                assert!(s.contains(s.snap(n)));
            }
        }
    }

    #[test]
    fn hash_is_stable() {
        // NIRUDAMB's drift and RITUAL depend on these exact values.
        assert_eq!(hash(0, 0), 0);
        assert_eq!(hash(1, 2), hash(1, 2));
        assert_ne!(hash(1, 2), hash(2, 1));
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(33), "A1");
    }
}
