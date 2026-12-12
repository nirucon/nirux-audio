//! KEY: global harmony. A root and a mode that every channel, the PULSE
//! voices with a pitch, the keyboard and RITUAL's own notes follow.
//!
//! A key the player presses becomes one or more notes per channel (its
//! "map"): the key moved onto the scale (Snap) or left out (Ignore), a
//! chord stacked from the mode on it (Chord), shifted by the harmonic
//! drift (a number of scale steps). A channel's Pitch is taken into
//! account, so a channel a fifth up still lands in the key. Several keys
//! (and RITUAL) may map onto the same note of a channel: a count per
//! channel and note starts it once and ends it when the last owner lets
//! go. With KEY off and no drift every key maps onto itself and the
//! events are exactly those of 0.20.
//!
//! Everything here is fixed-size: no allocation on the audio thread.

/// The modes (scales), in `KEY_MODES` order: the dark church modes, the
/// minor family, two exotic ones and two symmetric or sparse ones.
pub const MODES: [&str; 10] = [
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
];

/// Semitones of each mode from its root (ascending, first 0).
pub const MODE_STEPS: [&[u8]; 10] = [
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
];

/// Chord voicings, in scale steps above (and below) the key's own note.
pub const CHORDS: [&str; 8] = [
    "Off", "Fifth", "Triad", "Sus", "Seventh", "Cluster", "Open", "Abyss",
];
const CHORD_STEPS: [&[i8]; 8] = [
    &[0],
    &[0, 4],
    &[0, 2, 4],
    &[0, 3, 4],
    &[0, 2, 4, 6],
    &[0, 1, 2],
    &[0, 4, 9],
    &[-7, 0, 4],
];
/// The most notes one key can map to.
pub const MAX_MAP: usize = 4;

/// Drift moves: scale steps from the home chord with their weights (home
/// most often, then the fourth, the sixth below, the fifth below, and the
/// darker neighbours).
const DRIFT_STEPS: [(i8, u32); 6] = [(0, 8), (3, 4), (-2, 4), (-3, 2), (1, 2), (-1, 2)];

/// A root and a mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub root: u8,
    pub mode: usize,
}

impl Scale {
    pub fn new(root: usize, mode: usize) -> Scale {
        Scale {
            root: (root % 12) as u8,
            mode: mode.min(MODES.len() - 1),
        }
    }

    fn steps(&self) -> &'static [u8] {
        MODE_STEPS[self.mode]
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

    /// Scale degree (index into the mode, counted across octaves) of a
    /// scale note `n`.
    pub fn degree(&self, n: i32) -> i32 {
        let rel = n - self.root as i32;
        let oct = rel.div_euclid(12);
        let pc = rel.rem_euclid(12) as u8;
        let st = self.steps();
        let i = st.iter().position(|s| *s == pc).unwrap_or(0) as i32;
        oct * st.len() as i32 + i
    }

    /// The note of scale degree `d`.
    pub fn note(&self, d: i32) -> i32 {
        let st = self.steps();
        let len = st.len() as i32;
        self.root as i32 + d.div_euclid(len) * 12 + st[d.rem_euclid(len) as usize] as i32
    }

    /// Scale steps in an octave.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        self.steps().len()
    }
}

/// What KEY does to a key (from the parameters, once a block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyRule {
    /// 0 off, 1 snap, 2 ignore.
    pub on: u8,
    pub scale: Scale,
    pub chord: usize,
    /// Harmonic drift in scale steps (RITUAL or the drift clock).
    pub shift: i8,
    /// REGISTER (0.23): semitones (snapped back into the key with KEY on)
    /// and scale steps (KEY on only; `register::shift` turns them into
    /// semitones with KEY off).
    pub reg_semis: i8,
    pub reg_steps: i8,
    /// Every note folds by octaves into `floor..=ceil` (as heard, after
    /// the channel's Pitch).
    pub floor: u8,
    pub ceil: u8,
}

impl KeyRule {
    pub const OFF: KeyRule = KeyRule {
        on: 0,
        scale: Scale { root: 0, mode: 0 },
        chord: 0,
        shift: 0,
        reg_semis: 0,
        reg_steps: 0,
        floor: 0,
        ceil: 127,
    };

    /// Every key maps onto itself.
    pub fn identity(&self) -> bool {
        self.on == 0 && self.reg_semis == 0 && self.floor == 0 && self.ceil >= 127
    }

    /// A heard note after the register's semitones (back in the key with
    /// KEY on) and the fold into the range.
    pub fn place(&self, n: i32) -> i32 {
        let mut n = n + self.reg_semis as i32;
        if self.on > 0 && self.reg_semis % 12 != 0 {
            n = self.scale.snap(n);
        }
        crate::register::fold(n, self.floor, self.ceil)
    }

    /// The notes key `key` plays on a channel transposed by `pitch`
    /// semitones (the channel adds it itself): `out` gets them (before the
    /// channel's transposition), the count is returned. Notes outside
    /// 0..=127 are left out.
    pub fn map(&self, key: u8, pitch: i32, out: &mut [u8; MAX_MAP]) -> usize {
        if self.identity() {
            out[0] = key;
            return 1;
        }
        let heard = key as i32 + pitch;
        if self.on == 0 {
            // KEY off: only the register and the range.
            let note = self.place(heard) - pitch;
            if !(0..=127).contains(&note) {
                return 0;
            }
            out[0] = note as u8;
            return 1;
        }
        let base = if self.scale.contains(heard) {
            heard
        } else if self.on == 2 {
            return 0;
        } else {
            self.scale.snap(heard)
        };
        let d0 = self.scale.degree(base) + self.shift as i32 + self.reg_steps as i32;
        let mut n = 0;
        for st in CHORD_STEPS[self.chord.min(CHORDS.len() - 1)] {
            let note = self.place(self.scale.note(d0 + *st as i32)) - pitch;
            if (0..=127).contains(&note) && n < MAX_MAP && !out[..n].contains(&(note as u8)) {
                out[n] = note as u8;
                n += 1;
            }
        }
        n
    }
}

/// The drift's move for period `j` (a pure function of the seed and the
/// period, so a song plays the same from any position): scale steps from
/// home. `amount` 0..1 makes a move more likely.
pub fn drift_step(seed: u32, j: u64, amount: f32) -> i8 {
    let h = hash(seed, j);
    let p = (h & 0xffff) as f32 / 65536.0;
    if p >= amount.clamp(0.0, 1.0) * 0.85 + 0.1 * (amount > 0.0) as u32 as f32 {
        return 0;
    }
    weighted(h >> 16)
}

/// A drift move from a random word (weights `DRIFT_STEPS`).
pub fn weighted(r: u32) -> i8 {
    let total: u32 = DRIFT_STEPS.iter().map(|d| d.1).sum();
    let mut x = r % total;
    for (s, w) in DRIFT_STEPS {
        if x < w {
            return s;
        }
        x -= w;
    }
    0
}

/// Bars between drift moves at `amount` 0..1: 32 bars down to 8.
pub fn drift_bars(amount: f32) -> u64 {
    (32.0 - 24.0 * amount.clamp(0.0, 1.0)).round().max(8.0) as u64
}

/// A 32-bit hash of a seed and a counter (splitmix).
pub fn hash(seed: u32, j: u64) -> u32 {
    let mut z = (seed as u64) << 32 ^ j.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as u32
}

/// Roman numeral of a drift move for the displays ("i", "iv", "VI"...).
pub fn degree_name(shift: i8) -> &'static str {
    match shift.rem_euclid(7) {
        0 => "I",
        1 => "II",
        2 => "III",
        3 => "IV",
        4 => "V",
        5 => "VI",
        _ => "VII",
    }
}

/// The base frequency (Hz, tune 0) of a PULSE voice and variant that has
/// a clear pitch, from the kit's recipes (`engines::beat::pulse`).
/// Rattles, chains and thunder have none.
pub fn pulse_f0(voice: usize, variant: usize) -> Option<f32> {
    const F0: [[f32; 4]; 8] = [
        [92.0, 110.0, 96.0, 78.0],
        [52.0, 70.0, 64.0, 58.0],
        [44.0, 240.0, 82.0, 46.0],
        [0.0; 4],
        [0.0; 4],
        [52.0, 44.0, 48.0, 50.0],
        [920.0, 310.0, 120.0, 70.0],
        [0.0; 4],
    ];
    let f = *F0.get(voice)?.get(variant)?;
    (f > 0.0).then_some(f)
}

/// The tune (semitones) that puts a pitched PULSE voice on the nearest
/// note of the scale (the voice's own tune moved by under a semitone
/// either way); `tune` unchanged for a voice without a pitch.
pub fn pulse_tune(scale: &Scale, voice: usize, variant: usize, tune: f32) -> f32 {
    let Some(f0) = pulse_f0(voice, variant) else {
        return tune;
    };
    let pitch = 69.0 + 12.0 * (f0 / 440.0).log2() + tune;
    let near = pitch.round() as i32;
    let target = scale.snap(near) as f32;
    tune + (target - pitch)
}

/// A PULSE voice's tune with the register (0.23): KEY on, the voice
/// lands on the scale moved by `steps` degrees and `semis` (snapped);
/// KEY off, `semis` only. The move is held within an octave either way
/// (a drum two octaves down is gone); ceiling and floor do not apply to
/// PULSE. Voices without a pitch and sample voices keep their tune.
pub fn pulse_tune_reg(
    scale: Option<&Scale>,
    voice: usize,
    variant: usize,
    tune: f32,
    semis: i32,
    steps: i32,
) -> f32 {
    let Some(f0) = pulse_f0(voice, variant) else {
        return tune;
    };
    let pitch = 69.0 + 12.0 * (f0 / 440.0).log2() + tune;
    let target = match scale {
        Some(sc) => {
            let near = sc.snap(pitch.round() as i32);
            let d = sc.degree(near) + steps;
            let mut t = sc.note(d) + semis;
            if semis % 12 != 0 {
                t = sc.snap(t);
            }
            t as f32
        }
        None => pitch + semis as f32,
    };
    let moved = (target - pitch).clamp(-12.5, 12.5);
    tune + moved
}

/// Per channel: the notes each key maps to and how many owners each note
/// has (keys and RITUAL). Fixed size.
pub struct NoteMap {
    pub map: [[[u8; MAX_MAP]; 128]; crate::params::CHANNELS],
    pub len: [[u8; 128]; crate::params::CHANNELS],
    pub count: [[u8; 128]; crate::params::CHANNELS],
}

impl Default for NoteMap {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteMap {
    pub fn new() -> NoteMap {
        NoteMap {
            map: [[[0; MAX_MAP]; 128]; crate::params::CHANNELS],
            len: [[0; 128]; crate::params::CHANNELS],
            count: [[0; 128]; crate::params::CHANNELS],
        }
    }

    pub fn clear(&mut self) {
        self.len = [[0; 128]; crate::params::CHANNELS];
        self.count = [[0; 128]; crate::params::CHANNELS];
    }

    /// Forget channel `c`'s notes (a new core took the patch).
    pub fn clear_channel(&mut self, c: usize) {
        self.len[c] = [0; 128];
        self.count[c] = [0; 128];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_ascending_and_start_on_the_root() {
        for (m, st) in MODE_STEPS.iter().enumerate() {
            assert_eq!(st[0], 0, "{}", MODES[m]);
            assert!(
                st.windows(2).all(|w| w[0] < w[1] && w[1] < 12),
                "{}",
                MODES[m]
            );
        }
        assert_eq!(MODES.len(), MODE_STEPS.len());
        assert_eq!(CHORDS.len(), CHORD_STEPS.len());
    }

    #[test]
    fn snap_goes_to_the_nearest_scale_note_and_ties_go_down() {
        // D phrygian: D Eb F G A Bb C.
        let s = Scale::new(2, 2);
        assert_eq!(s.snap(62), 62); // D
        assert_eq!(s.snap(64), 63); // E -> Eb (Eb and F are both 1 away: down)
        assert_eq!(s.snap(66), 65); // F# -> F (G is 1 away too: down)
        assert_eq!(s.snap(71), 70); // B -> Bb (C 1 away: down)
        assert_eq!(s.snap(61), 60); // C# -> C (D 1 away: down)
                                    // C major-free Dark five on C: C Db F G Ab. D (62): Db 1, F 3 -> Db.
        let s = Scale::new(0, 9);
        assert_eq!(s.snap(62), 61);
        // E (64): F is 1 up, Db 3 down -> F.
        assert_eq!(s.snap(64), 65);
        for (m, name) in MODES.iter().enumerate() {
            let s = Scale::new(5, m);
            for n in 0..128 {
                let t = s.snap(n);
                assert!(s.contains(t), "{name} {n}");
                assert!((t - n).abs() <= 2, "{name} {n} -> {t}");
            }
        }
    }

    #[test]
    fn degrees_and_notes_round_trip() {
        for (m, name) in MODES.iter().enumerate() {
            let s = Scale::new(9, m);
            for d in -30..30 {
                let n = s.note(d);
                assert!(s.contains(n));
                assert_eq!(s.degree(n), d, "{name} {d}");
            }
        }
    }

    #[test]
    fn off_maps_every_key_onto_itself() {
        let mut out = [0; MAX_MAP];
        for k in 0..128u8 {
            assert_eq!(KeyRule::OFF.map(k, 7, &mut out), 1);
            assert_eq!(out[0], k);
        }
    }

    #[test]
    fn snap_ignore_chord_and_pitch() {
        let mut out = [0; MAX_MAP];
        let snap = KeyRule {
            on: 1,
            scale: Scale::new(2, 0), // D aeolian: D E F G A Bb C
            chord: 0,
            shift: 0,
            ..KeyRule::OFF
        };
        assert_eq!(snap.map(63, 0, &mut out), 1); // Eb -> D (tie down)
        assert_eq!(out[0], 62);
        let ignore = KeyRule { on: 2, ..snap };
        assert_eq!(ignore.map(63, 0, &mut out), 0);
        assert_eq!(ignore.map(64, 0, &mut out), 1);
        // A channel a fifth up: key A (57) is heard as E (64), in the key.
        assert_eq!(snap.map(57, 7, &mut out), 1);
        assert_eq!(out[0], 57);
        // Key G# (56) is heard as D# (63): snapped to D (62), played as G (55).
        assert_eq!(snap.map(56, 7, &mut out), 1);
        assert_eq!(out[0], 55);
        // A triad on D: D F A.
        let triad = KeyRule { chord: 2, ..snap };
        let n = triad.map(62, 0, &mut out);
        assert_eq!(&out[..n], &[62, 65, 69]);
        // Abyss: the octave below, the key and the fifth.
        let abyss = KeyRule { chord: 7, ..snap };
        let n = abyss.map(62, 0, &mut out);
        assert_eq!(&out[..n], &[50, 62, 69]);
        // Drift up a fourth (three steps): D -> G.
        let drift = KeyRule { shift: 3, ..snap };
        assert_eq!(drift.map(62, 0, &mut out), 1);
        assert_eq!(out[0], 67);
        // Nothing outside the MIDI range.
        let n = abyss.map(2, 0, &mut out);
        assert!(out[..n].iter().all(|k| *k <= 127));
    }

    #[test]
    fn drift_is_repeatable_and_mostly_home() {
        let a: Vec<i8> = (0..400).map(|j| drift_step(7, j, 0.5)).collect();
        let b: Vec<i8> = (0..400).map(|j| drift_step(7, j, 0.5)).collect();
        assert_eq!(a, b);
        let home = a.iter().filter(|s| **s == 0).count();
        assert!(home > 150 && home < 400, "{home}");
        assert!((0..400).all(|j| drift_step(7, j, 0.0) == 0));
        assert_eq!(drift_bars(0.0), 32);
        assert_eq!(drift_bars(1.0), 8);
    }

    #[test]
    fn pulse_voices_with_a_pitch_land_on_the_scale() {
        let s = Scale::new(2, 2);
        for v in 0..8 {
            for k in 0..4 {
                let t = pulse_tune(&s, v, k, 0.0);
                match pulse_f0(v, k) {
                    Some(f0) => {
                        let p = 69.0 + 12.0 * (f0 / 440.0).log2() + t;
                        assert!((p - p.round()).abs() < 1e-3);
                        assert!(s.contains(p.round() as i32));
                        assert!(t.abs() <= 2.5, "{v} {k} {t}");
                    }
                    None => assert_eq!(t, 0.0),
                }
            }
        }
    }
}
