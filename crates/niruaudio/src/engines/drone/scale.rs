//! Key and scale (NIRUDRONE 2.0): what the drone may add itself (scale
//! chimes, the generated fifth and its moves, the sub's step down) stays
//! on these notes. Played notes always set the pitch; Follow guesses the
//! key and the scale from the held notes.

/// Semitones of each scale over its root (`params::SCALES` from 1).
pub const STEPS: [&[u8]; 6] = [
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 1, 3, 5, 7, 8, 10],
    &[0, 1, 3, 5, 6, 8, 10],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 1, 4, 5, 7, 8, 11],
    &[0, 7],
];

/// Lower-case names for the editor ("D phrygian").
pub const NAMES: [&str; 6] = [
    "minor",
    "phrygian",
    "locrian",
    "harmonic minor",
    "double harmonic",
    "drone",
];

/// The pitch-class set of a scale on a root.
pub fn mask(root: u8, scale: usize) -> u16 {
    let mut m = 0u16;
    for s in STEPS[scale.min(STEPS.len() - 1)] {
        m |= 1 << ((root + s) % 12);
    }
    m
}

/// Guess a scale (index into `STEPS`) from the pitch classes held over a
/// root (bit k: k semitones over it), or None when they say nothing.
pub fn guess(rel: u16) -> Option<usize> {
    let has = |k: u8| rel & (1 << k) != 0;
    if has(4) && has(1) {
        Some(4)
    } else if has(11) && has(3) {
        Some(3)
    } else if has(6) && !has(7) {
        Some(2)
    } else if has(1) {
        Some(1)
    } else if has(3) || has(8) || has(10) || has(2) || has(5) {
        Some(0)
    } else if has(4) || has(11) {
        // A major third or a leading note in a drone: the darkest scale
        // that has it.
        Some(if has(4) { 4 } else { 3 })
    } else {
        None
    }
}

/// The note nearest `want` that is in the set (`mask`), searching down
/// first; `want` itself when the set is empty.
pub fn snap(want: i32, mask: u16) -> i32 {
    if mask == 0 {
        return want;
    }
    for d in 0..12 {
        for n in [want - d, want + d] {
            if mask & (1 << n.rem_euclid(12)) != 0 {
                return n;
            }
        }
    }
    want
}

/// The first note below `note` that is in the set (the sub's step down).
pub fn step_below(note: i32, mask: u16) -> i32 {
    for d in 1..12 {
        if mask & (1 << (note - d).rem_euclid(12)) != 0 {
            return note - d;
        }
    }
    note - 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_and_snaps() {
        // A minor third: minor; a flat second: phrygian; flat fifth
        // without a fifth: locrian.
        assert_eq!(guess(1 << 3 | 1 << 7), Some(0));
        assert_eq!(guess(1 << 1 | 1 << 7), Some(1));
        assert_eq!(guess(1 << 6 | 1 << 3), Some(2));
        assert_eq!(guess(1 << 7), None);
        let d_phr = mask(2, 1);
        // E flat is in D phrygian, E is not.
        assert_eq!(snap(64, d_phr), 63);
        assert_eq!(step_below(50, d_phr), 48);
        // Drone: the step below the root is the fifth below.
        assert_eq!(step_below(50, mask(2, 5)), 45);
    }
}
