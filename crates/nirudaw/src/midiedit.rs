//! MIDI editing functions on a take: quantize (with strength), humanize,
//! transpose, legato, split and join notes, velocity and controller lines.
//! Pure functions, used by the Edit view. (Owner: the offline work.)
//!
//! Notes are addressed by their index in `MidiTake::notes`. Every function
//! that changes notes keeps the take sorted (`MidiTake::sort`) and returns
//! the indices the selected notes have afterwards.
//!
//! **How the selection is followed.** Each note is tagged (selected or
//! not) before the edit and the tagged list is sorted with the same order
//! as `MidiTake::sort` (start, then key; a stable sort, so equal notes keep
//! their order). The returned indices are the positions of the tagged
//! notes after that sort, in ascending order, so two identical notes are
//! never confused. Notes an edit creates (the second half of a split)
//! are selected; notes an edit removes (joined into one) are gone from
//! the result. Indices out of range and repeated indices in `sel` are
//! ignored.
use crate::model::{MidiTake, Note, CC_PITCHBEND};
use crate::scales::{snap, Scale};

/// Notes shorter than this are not made (beats).
pub const MIN_LEN: f64 = 1.0 / 256.0;

const EPS: f64 = 1e-9;

/// The selection as a flag per note.
pub(crate) fn flags(t: &MidiTake, sel: &[usize]) -> Vec<bool> {
    let mut f = vec![false; t.notes.len()];
    for &i in sel {
        if i < f.len() {
            f[i] = true;
        }
    }
    f
}

/// Sort tagged notes back into the take; the selected indices.
pub(crate) fn finish(t: &mut MidiTake, mut tagged: Vec<(Note, bool)>) -> Vec<usize> {
    tagged.sort_by(|a, b| a.0 .0.total_cmp(&b.0 .0).then(a.0 .2.cmp(&b.0 .2)));
    t.notes = tagged.iter().map(|x| x.0).collect();
    for l in &mut t.cc {
        l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    tagged
        .iter()
        .enumerate()
        .filter(|(_, x)| x.1)
        .map(|(i, _)| i)
        .collect()
}

/// Change each selected note with `f` (in index order) and sort.
pub(crate) fn each(t: &mut MidiTake, sel: &[usize], mut f: impl FnMut(&mut Note)) -> Vec<usize> {
    let fl = flags(t, sel);
    let tagged = t
        .notes
        .iter()
        .zip(fl)
        .map(|(n, s)| {
            let mut n = *n;
            if s {
                f(&mut n);
            }
            (n, s)
        })
        .collect();
    finish(t, tagged)
}

/// Move note starts (and with `ends` also the ends) toward the grid
/// (`grid` in beats) by `strength` 0..1.
///
/// Without `ends` the notes keep their lengths. With `ends` the end moves
/// toward its own nearest grid line too; a note whose quantized end would
/// not be after its quantized start ends one grid step after it (so a
/// full-strength quantize never makes a note vanish). Starts never go
/// below 0. A grid of 0 or less changes nothing.
pub fn quantize(
    t: &mut MidiTake,
    sel: &[usize],
    grid: f64,
    strength: f32,
    ends: bool,
) -> Vec<usize> {
    if grid.is_nan() || grid <= EPS {
        return each(t, sel, |_| {});
    }
    let k = strength.clamp(0.0, 1.0) as f64;
    each(t, sel, |n| {
        let qs = (n.0 / grid).round() * grid;
        let start = (n.0 + (qs - n.0) * k).max(0.0);
        let len = if ends {
            let mut qe = (n.end() / grid).round() * grid;
            if qe <= qs + EPS {
                qe = qs + grid;
            }
            let end = n.end() + (qe - n.end()) * k;
            (end - start).max(MIN_LEN)
        } else {
            n.1
        };
        n.0 = start;
        n.1 = len;
    })
}

/// A small deterministic random source (splitmix64).
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// -1..1.
    fn bipolar(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
    /// -n..=n.
    fn int(&mut self, n: u8) -> i32 {
        if n == 0 {
            return 0;
        }
        let span = 2 * n as u64 + 1;
        (self.next() % span) as i32 - n as i32
    }
}

/// Random small changes: start up to +-`time` beats, velocity up to
/// +-`vel`; the same `seed` gives the same result.
///
/// The selected notes are changed in index order, two random numbers per
/// note, so the same take, selection and seed always give the same
/// result. Starts stay >= 0, velocities 1..127, lengths unchanged.
pub fn humanize(t: &mut MidiTake, sel: &[usize], time: f64, vel: u8, seed: u64) -> Vec<usize> {
    let mut rng = Rng(seed);
    let time = time.abs();
    each(t, sel, |n| {
        let dt = rng.bipolar() * time;
        let dv = rng.int(vel);
        n.0 = (n.0 + dt).max(0.0);
        n.3 = (n.3 as i32 + dv).clamp(1, 127) as u8;
    })
}

/// Transpose by `semis`; with a scale (root 0..11) the result is moved
/// to the nearest key in the scale (in the direction of the move).
///
/// Keys are clamped to 0..127 per note (a note that hits the edge stays
/// there; the others move on). With `semis` 0 and a scale, notes outside
/// the scale snap to the nearest key in it (down on a tie).
pub fn transpose(
    t: &mut MidiTake,
    sel: &[usize],
    semis: i32,
    scale: Option<(u8, &Scale)>,
) -> Vec<usize> {
    each(t, sel, |n| {
        let k = (n.2 as i32 + semis).clamp(0, 127) as u8;
        n.2 = match scale {
            Some((root, s)) => snap(s, root % 12, k, semis.signum()),
            None => k,
        };
    })
}

/// Each selected note lasts until the next selected note starts (chords
/// stay chords).
///
/// Selected notes that start within 1e-6 beats of each other are a chord
/// and all end where the next later selected note starts. The last chord
/// keeps its lengths.
pub fn legato(t: &mut MidiTake, sel: &[usize]) -> Vec<usize> {
    let fl = flags(t, sel);
    let mut starts: Vec<f64> = t
        .notes
        .iter()
        .zip(&fl)
        .filter(|(_, s)| **s)
        .map(|(n, _)| n.0)
        .collect();
    starts.sort_by(f64::total_cmp);
    each(t, sel, |n| {
        let i = starts.partition_point(|&s| s <= n.0 + 1e-6);
        if let Some(&next) = starts.get(i) {
            n.1 = (next - n.0).max(MIN_LEN);
        }
    })
}

/// Cut the selected notes that cross `at` (beats from the clip start).
///
/// A note crosses `at` when it starts before it and ends after it (by
/// more than `MIN_LEN` on both sides). Both halves keep the key,
/// velocity and channel and are selected; selected notes that do not
/// cross stay selected.
pub fn split_notes(t: &mut MidiTake, sel: &[usize], at: f64) -> Vec<usize> {
    let fl = flags(t, sel);
    let mut tagged: Vec<(Note, bool)> = Vec::with_capacity(t.notes.len() + sel.len());
    for (n, s) in t.notes.iter().zip(fl) {
        if s && n.0 + MIN_LEN < at && at < n.end() - MIN_LEN {
            tagged.push((Note(n.0, at - n.0, n.2, n.3, n.4), true));
            tagged.push((Note(at, n.end() - at, n.2, n.3, n.4), true));
        } else {
            tagged.push((*n, s));
        }
    }
    finish(t, tagged)
}

/// Join selected notes of the same key that touch or overlap into one.
///
/// Notes join when they have the same key and channel and one starts at
/// or before the other's end. The joined note starts at the first start,
/// ends at the last end and keeps the first note's velocity. Selected
/// notes that join nothing stay as they are.
pub fn join_notes(t: &mut MidiTake, sel: &[usize]) -> Vec<usize> {
    let fl = flags(t, sel);
    let mut rest: Vec<(Note, bool)> = Vec::new();
    let mut picked: Vec<Note> = Vec::new();
    for (n, s) in t.notes.iter().zip(fl) {
        if s {
            picked.push(*n);
        } else {
            rest.push((*n, false));
        }
    }
    picked.sort_by(|a, b| (a.4, a.2).cmp(&(b.4, b.2)).then(a.0.total_cmp(&b.0)));
    let mut out: Vec<Note> = Vec::new();
    for n in picked {
        match out.last_mut() {
            Some(m) if m.4 == n.4 && m.2 == n.2 && n.0 <= m.end() + 1e-6 => {
                let end = m.end().max(n.end());
                m.1 = end - m.0;
            }
            _ => out.push(n),
        }
    }
    rest.extend(out.into_iter().map(|n| (n, true)));
    finish(t, rest)
}

/// Move selected notes by `beats` and `keys` (clamped to 0..127 and to
/// start >= 0).
///
/// The clamp works on the selection as a whole: the move is shortened so
/// the earliest selected note lands at 0 at most and the highest and
/// lowest keys stay in 0..127, so the selection keeps its shape.
pub fn nudge(t: &mut MidiTake, sel: &[usize], beats: f64, keys: i32) -> Vec<usize> {
    let fl = flags(t, sel);
    let chosen = || {
        t.notes
            .iter()
            .zip(fl.iter())
            .filter(|(_, s)| **s)
            .map(|(n, _)| *n)
    };
    let Some(first) = chosen().map(|n| n.0).reduce(f64::min) else {
        return Vec::new();
    };
    let lo = chosen().map(|n| n.2 as i32).min().unwrap_or(0);
    let hi = chosen().map(|n| n.2 as i32).max().unwrap_or(127);
    let beats = beats.max(-first);
    let keys = keys.clamp(-lo, 127 - hi);
    each(t, sel, |n| {
        n.0 = (n.0 + beats).max(0.0);
        n.2 = (n.2 as i32 + keys).clamp(0, 127) as u8;
    })
}

/// Change the length of selected notes by `beats` (at least `min`).
pub fn resize(t: &mut MidiTake, sel: &[usize], beats: f64, min: f64) -> Vec<usize> {
    let min = min.max(MIN_LEN);
    each(t, sel, |n| n.1 = (n.1 + beats).max(min))
}

/// Velocities of the selected notes along a straight line from
/// (beat, velocity) `a` to `b` (notes outside the span keep theirs).
///
/// A note is in the span when its start is between the two beats
/// (inclusive). Velocities are rounded and kept in 1..127.
pub fn velocity_line(t: &mut MidiTake, sel: &[usize], a: (f64, u8), b: (f64, u8)) {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let span = b.0 - a.0;
    let fl = flags(t, sel);
    for (n, s) in t.notes.iter_mut().zip(fl) {
        if !s || n.0 < a.0 - EPS || n.0 > b.0 + EPS {
            continue;
        }
        let k = if span > EPS { (n.0 - a.0) / span } else { 1.0 };
        let v = a.1 as f64 + (b.1 as f64 - a.1 as f64) * k.clamp(0.0, 1.0);
        n.3 = v.round().clamp(1.0, 127.0) as u8;
    }
}

/// The value range of a lane: -1..1 for pitch bend, else 0..1.
fn lane_range(cc: u8) -> (f32, f32) {
    if cc == CC_PITCHBEND {
        (-1.0, 1.0)
    } else {
        (0.0, 1.0)
    }
}

/// The most points one line makes.
pub const MAX_LINE_POINTS: usize = 4096;

/// A controller line from `a` to `b` (beat, value) in steps of `step`
/// beats, replacing the lane's points in that span. `cc` as in `CcLane`.
///
/// Points go at `a`, every `step` after it and at `b` (a step of 0 or
/// less gives only the two ends; at most `MAX_LINE_POINTS` points, the
/// step grows for very long lines). Values are clamped to the lane's
/// range (pitch bend -1..1, else 0..1). Beats below 0 are moved to 0.
pub fn cc_line(t: &mut MidiTake, cc: u8, a: (f64, f32), b: (f64, f32), step: f64) {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let (a, b) = ((a.0.max(0.0), a.1), (b.0.max(0.0), b.1));
    let (lo, hi) = lane_range(cc);
    let span = b.0 - a.0;
    let mut step = if step > EPS { step } else { span.max(EPS) };
    if span / step > (MAX_LINE_POINTS - 1) as f64 {
        step = span / (MAX_LINE_POINTS - 1) as f64;
    }
    let lane = t.lane_mut(cc);
    lane.points.retain(|p| p.0 < a.0 - EPS || p.0 > b.0 + EPS);
    let value = |x: f64| -> f32 {
        let k = if span > EPS {
            ((x - a.0) / span) as f32
        } else {
            1.0
        };
        (a.1 + (b.1 - a.1) * k).clamp(lo, hi)
    };
    let mut x = a.0;
    let mut i = 0u64;
    while x < b.0 - step * 1e-6 && span > EPS {
        lane.points.push((x, value(x)));
        i += 1;
        x = a.0 + step * i as f64;
    }
    lane.points.push((b.0, value(b.0)));
    lane.points.sort_by(|p, q| p.0.total_cmp(&q.0));
}

/// Remove a controller lane's points from `start` to `end` (beats).
///
/// Both ends are inclusive; a lane left without points is removed.
pub fn cc_erase(t: &mut MidiTake, cc: u8, start: f64, end: f64) {
    let (s, e) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    for l in t.cc.iter_mut().filter(|l| l.cc == cc && l.key.is_none()) {
        l.points.retain(|p| p.0 < s - EPS || p.0 > e + EPS);
    }
    t.cc.retain(|l| !l.points.is_empty());
}

/// Step input: notes played on a keyboard are written at a cursor that
/// moves on a step after each note or chord. A chord is every key held
/// down together; it is written when the last of them is let go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepInput {
    /// Where the next note goes (beats from the clip start).
    pub cursor: f64,
    held: Vec<u8>,
    chord: Vec<(u8, u8)>,
}

impl StepInput {
    pub fn new(cursor: f64) -> StepInput {
        StepInput {
            cursor: cursor.max(0.0),
            ..Default::default()
        }
    }

    /// A key pressed (`vel` > 0) or let go. When the chord is complete,
    /// its notes (start, length `step`, key, velocity) and the cursor
    /// moves on by `step`.
    pub fn note(&mut self, key: u8, vel: u8, step: f64) -> Option<Vec<Note>> {
        if vel > 0 {
            if !self.held.contains(&key) {
                self.held.push(key);
            }
            if !self.chord.iter().any(|c| c.0 == key) {
                self.chord.push((key, vel));
            }
            return None;
        }
        self.held.retain(|k| *k != key);
        if !self.held.is_empty() || self.chord.is_empty() {
            return None;
        }
        let at = self.cursor;
        let mut notes: Vec<Note> = self
            .chord
            .drain(..)
            .map(|(k, v)| Note(at, step, k, v, 0))
            .collect();
        notes.sort_by_key(|n| n.2);
        self.cursor += step;
        Some(notes)
    }

    /// A rest: the cursor moves on by `step` (back with a negative step,
    /// never before the clip).
    pub fn rest(&mut self, step: f64) {
        self.cursor = (self.cursor + step).max(0.0);
    }
}

/// Set the selected notes' velocity to `v` (1..127).
pub fn velocity_set(t: &mut MidiTake, sel: &[usize], v: u8) -> Vec<usize> {
    let v = v.clamp(1, 127);
    each(t, sel, |n| n.3 = v)
}

/// Scale the selected notes' velocity by `f` (kept in 1..127).
pub fn velocity_scale(t: &mut MidiTake, sel: &[usize], f: f32) -> Vec<usize> {
    each(t, sel, |n| {
        n.3 = ((n.3 as f32 * f).round() as i32).clamp(1, 127) as u8;
    })
}

/// A velocity ramp over the selected notes in time order: from `a` at
/// the first start to `b` at the last (a chord shares one value).
pub fn velocity_ramp(t: &mut MidiTake, sel: &[usize], a: u8, b: u8) -> Vec<usize> {
    let fl = flags(t, sel);
    let (mut s0, mut s1) = (f64::MAX, f64::MIN);
    for (n, s) in t.notes.iter().zip(&fl) {
        if *s {
            s0 = s0.min(n.0);
            s1 = s1.max(n.0);
        }
    }
    let span = (s1 - s0).max(EPS);
    each(t, sel, |n| {
        let k = if s1 > s0 { (n.0 - s0) / span } else { 1.0 };
        n.3 = ((a as f64 + (b as f64 - a as f64) * k).round() as i32).clamp(1, 127) as u8;
    })
}

/// Chords on the selected notes: for each, notes at `intervals`
/// semitones above it (same start, length, velocity and channel). With
/// a scale (root 0..11) and no intervals: a triad of the scale (the
/// third and fifth scale steps above). The new notes are selected with
/// the old ones; keys above 127 are left out.
pub fn chord_from(
    t: &mut MidiTake,
    sel: &[usize],
    intervals: &[i32],
    scale: Option<(u8, &Scale)>,
) -> Vec<usize> {
    let fl = flags(t, sel);
    let mut tagged: Vec<(Note, bool)> = t
        .notes
        .iter()
        .zip(fl.iter())
        .map(|(n, s)| (*n, *s))
        .collect();
    for (n, s) in t.notes.iter().zip(fl) {
        if !s {
            continue;
        }
        let keys: Vec<i32> = match (intervals.is_empty(), scale) {
            (true, Some((root, sc))) => {
                // Two and four scale steps up from the note's own place.
                let up = |from: u8, steps: usize| -> Option<u8> {
                    let mut k = from;
                    let mut left = steps;
                    while left > 0 {
                        k = k.checked_add(1).filter(|k| *k <= 127)?;
                        if crate::scales::contains(sc, root % 12, k) {
                            left -= 1;
                        }
                    }
                    Some(k)
                };
                let base = snap(sc, root % 12, n.2, 0);
                [up(base, 2), up(base, 4)]
                    .iter()
                    .flatten()
                    .map(|k| *k as i32)
                    .collect()
            }
            _ => intervals.iter().map(|i| n.2 as i32 + i).collect(),
        };
        for k in keys.into_iter().filter(|k| (0..=127).contains(k)) {
            let k = k as u8;
            if !tagged
                .iter()
                .any(|(m, _)| m.2 == k && (m.0 - n.0).abs() < EPS && m.4 == n.4)
            {
                tagged.push((Note(n.0, n.1, k, n.3, n.4), true));
            }
        }
    }
    finish(t, tagged)
}

/// Make room: every note starting at or after `at` (beats from the clip
/// start) and every controller point after it moves `len` later; notes
/// that cross `at` are left where they are. The selection follows.
pub fn insert_time(t: &mut MidiTake, sel: &[usize], at: f64, len: f64) -> Vec<usize> {
    for l in t.cc.iter_mut() {
        for p in l.points.iter_mut() {
            if p.0 >= at - EPS {
                p.0 += len;
            }
        }
    }
    let fl = flags(t, sel);
    let tagged = t
        .notes
        .iter()
        .zip(fl)
        .map(|(n, s)| {
            let mut n = *n;
            if n.0 >= at - EPS {
                n.0 += len;
            }
            (n, s)
        })
        .collect();
    finish(t, tagged)
}

/// A gentle variation of the selected notes (the same `seed`, the same
/// result): about one note in three moves one or two steps (in the scale
/// when one is given), velocities change up to +-12.
pub fn vary(t: &mut MidiTake, sel: &[usize], seed: u64, scale: Option<(u8, &Scale)>) -> Vec<usize> {
    let mut rng = Rng(seed);
    each(t, sel, |n| {
        let moves = rng.next() % 3 == 0;
        let step = if rng.next() % 2 == 0 { 1 } else { 2 };
        let dir = if rng.next() % 2 == 0 { 1 } else { -1 };
        let dv = rng.int(12);
        if moves {
            let k = (n.2 as i32 + step * dir).clamp(0, 127) as u8;
            n.2 = match scale {
                Some((root, s)) => snap(s, root % 12, k, dir),
                None => k,
            };
        }
        n.3 = (n.3 as i32 + dv).clamp(1, 127) as u8;
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CcLane;
    use crate::scales::find;

    fn take(notes: &[(f64, f64, u8, u8)]) -> MidiTake {
        let mut t = MidiTake {
            notes: notes
                .iter()
                .map(|&(s, l, k, v)| Note(s, l, k, v, 0))
                .collect(),
            cc: Vec::new(),
        };
        t.sort();
        t
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn quantize_full_and_half_strength() {
        let mut t = take(&[
            (0.1, 0.5, 60, 100),
            (0.9, 0.3, 62, 100),
            (1.6, 1.0, 64, 100),
        ]);
        let sel = quantize(&mut t, &[0, 1, 2], 0.5, 1.0, false);
        assert_eq!(sel, vec![0, 1, 2]);
        assert!(close(t.notes[0].0, 0.0) && close(t.notes[0].1, 0.5));
        assert!(close(t.notes[1].0, 1.0) && close(t.notes[1].1, 0.3));
        assert!(close(t.notes[2].0, 1.5));
        let mut t = take(&[(0.1, 0.5, 60, 100)]);
        quantize(&mut t, &[0], 0.5, 0.5, false);
        assert!(close(t.notes[0].0, 0.05));
        // Zero strength and a zero grid change nothing.
        let before = t.clone();
        quantize(&mut t, &[0], 0.5, 0.0, true);
        assert_eq!(t, before);
        quantize(&mut t, &[0], 0.0, 1.0, true);
        assert_eq!(t, before);
    }

    #[test]
    fn quantize_ends_never_lose_a_note() {
        let mut t = take(&[(0.1, 0.8, 60, 100), (2.02, 0.05, 62, 100)]);
        quantize(&mut t, &[0, 1], 0.5, 1.0, true);
        assert!(close(t.notes[0].0, 0.0) && close(t.notes[0].1, 1.0));
        // A very short note gets one grid step.
        assert!(close(t.notes[1].0, 2.0) && close(t.notes[1].1, 0.5));
    }

    #[test]
    fn quantize_follows_the_selection_through_the_sort() {
        // Note 1 (selected, at 1.4) moves to 1.0, before note 0 (1.2? no):
        // notes 0: 1.1 key 70 (not selected), 1: 1.4 key 60 (selected).
        let mut t = take(&[(1.1, 0.2, 70, 90), (1.4, 0.2, 60, 90)]);
        let sel = quantize(&mut t, &[1], 1.0, 1.0, false);
        assert_eq!(t.notes[0], Note(1.0, 0.2, 60, 90, 0));
        assert_eq!(sel, vec![0]);
        // Out of range and repeated indices are ignored.
        let sel = quantize(&mut t, &[0, 0, 9], 1.0, 1.0, false);
        assert_eq!(sel, vec![0]);
    }

    #[test]
    fn identical_notes_are_told_apart() {
        let mut t = take(&[(0.0, 1.0, 60, 100), (0.0, 1.0, 60, 100)]);
        let sel = resize(&mut t, &[1], 1.0, 0.1);
        assert_eq!(sel, vec![1]);
        assert!(close(t.notes[1].1, 2.0) && close(t.notes[0].1, 1.0));
    }

    #[test]
    fn humanize_is_deterministic_and_bounded() {
        let base = take(&[(0.0, 1.0, 60, 1), (1.0, 1.0, 62, 127), (2.0, 1.0, 64, 64)]);
        let mut a = base.clone();
        let mut b = base.clone();
        humanize(&mut a, &[0, 1, 2], 0.05, 10, 42);
        humanize(&mut b, &[0, 1, 2], 0.05, 10, 42);
        assert_eq!(a, b);
        let mut c = base.clone();
        humanize(&mut c, &[0, 1, 2], 0.05, 10, 43);
        assert_ne!(a, c);
        for (n, o) in a.notes.iter().zip(&base.notes) {
            assert!(n.0 >= 0.0 && (n.0 - o.0).abs() <= 0.05 + 1e-12);
            assert!((1..=127).contains(&n.3));
            assert!((n.3 as i32 - o.3 as i32).abs() <= 10);
            assert_eq!(n.1, o.1);
        }
        // Unselected notes stay.
        let mut d = base.clone();
        humanize(&mut d, &[1], 0.05, 10, 1);
        assert_eq!(d.notes[0], base.notes[0]);
        assert_eq!(d.notes[2], base.notes[2]);
    }

    #[test]
    fn transpose_clamps_and_locks_to_the_scale() {
        let mut t = take(&[
            (0.0, 1.0, 60, 100),
            (1.0, 1.0, 126, 100),
            (2.0, 1.0, 1, 100),
        ]);
        transpose(&mut t, &[0, 1, 2], 3, None);
        assert_eq!(
            t.notes.iter().map(|n| n.2).collect::<Vec<_>>(),
            vec![63, 127, 4]
        );
        transpose(&mut t, &[0, 1, 2], -10, None);
        assert_eq!(
            t.notes.iter().map(|n| n.2).collect::<Vec<_>>(),
            vec![53, 117, 0]
        );
        // C major lock: E (64) up 1 is F (65, in), up 2 is F# -> G (67).
        let major = find("major").unwrap();
        let mut t = take(&[(0.0, 1.0, 64, 100)]);
        transpose(&mut t, &[0], 2, Some((0, major)));
        assert_eq!(t.notes[0].2, 67);
        transpose(&mut t, &[0], -2, Some((0, major)));
        // G down 2 is F (65), in the scale.
        assert_eq!(t.notes[0].2, 65);
        transpose(&mut t, &[0], -1, Some((0, major)));
        assert_eq!(t.notes[0].2, 64);
        // Zero with a scale snaps outsiders.
        let mut t = take(&[(0.0, 1.0, 61, 100)]);
        transpose(&mut t, &[0], 0, Some((0, major)));
        assert_eq!(t.notes[0].2, 60);
    }

    #[test]
    fn legato_keeps_chords() {
        // A chord at 0 (60, 64), a note at 1.5, a chord at 3 (two notes).
        let mut t = take(&[
            (0.0, 0.25, 60, 100),
            (0.0, 0.5, 64, 100),
            (1.5, 0.1, 62, 100),
            (3.0, 0.5, 60, 100),
            (3.0, 2.0, 67, 100),
            (2.0, 0.1, 50, 100),
        ]);
        // Select everything but the note at 2.0 (index 3 after sorting).
        assert!(close(t.notes[3].0, 2.0));
        let sel = legato(&mut t, &[0, 1, 2, 4, 5]);
        assert_eq!(sel, vec![0, 1, 2, 4, 5]);
        assert!(close(t.notes[0].1, 1.5) && close(t.notes[1].1, 1.5));
        assert!(close(t.notes[2].1, 1.5));
        // The unselected note is untouched, the last chord keeps lengths.
        assert!(close(t.notes[3].1, 0.1));
        assert!(close(t.notes[4].1, 0.5) && close(t.notes[5].1, 2.0));
        // Overlapping notes are shortened too.
        let mut t = take(&[(0.0, 4.0, 60, 100), (1.0, 4.0, 62, 100)]);
        legato(&mut t, &[0, 1]);
        assert!(close(t.notes[0].1, 1.0) && close(t.notes[1].1, 4.0));
    }

    #[test]
    fn split_and_join() {
        let mut t = take(&[(0.0, 2.0, 60, 100), (0.5, 0.5, 64, 90), (1.0, 2.0, 67, 80)]);
        let sel = split_notes(&mut t, &[0, 1, 2], 1.0);
        // 60 splits, 64 ends at 1.0 (does not cross), 67 starts there.
        assert_eq!(t.notes.len(), 4);
        assert_eq!(sel, vec![0, 1, 2, 3]);
        assert_eq!(t.notes[0], Note(0.0, 1.0, 60, 100, 0));
        assert_eq!(t.notes[2], Note(1.0, 1.0, 60, 100, 0));
        // Join them back.
        let sel = join_notes(&mut t, &[0, 1, 2, 3]);
        assert_eq!(t.notes.len(), 3);
        assert_eq!(t.notes[0], Note(0.0, 2.0, 60, 100, 0));
        assert_eq!(sel, vec![0, 1, 2]);
        // Overlapping notes of a key join; other keys, gaps and channels
        // do not; the first velocity stays.
        let mut t = take(&[
            (0.0, 1.0, 60, 50),
            (0.5, 2.0, 60, 90),
            (4.0, 1.0, 60, 90),
            (0.5, 1.0, 61, 90),
        ]);
        t.notes.push(Note(1.0, 1.0, 60, 70, 3));
        t.sort();
        let all: Vec<usize> = (0..t.notes.len()).collect();
        let sel = join_notes(&mut t, &all);
        assert_eq!(t.notes.len(), 4);
        assert_eq!(sel.len(), 4);
        assert_eq!(t.notes[0], Note(0.0, 2.5, 60, 50, 0));
        // Unselected notes are not joined.
        let mut t = take(&[(0.0, 1.0, 60, 50), (1.0, 1.0, 60, 90)]);
        let sel = join_notes(&mut t, &[1]);
        assert_eq!(t.notes.len(), 2);
        assert_eq!(sel, vec![1]);
        // Splitting at a note's start or end cuts nothing.
        let mut t = take(&[(0.0, 1.0, 60, 50)]);
        split_notes(&mut t, &[0], 0.0);
        split_notes(&mut t, &[0], 1.0);
        assert_eq!(t.notes.len(), 1);
    }

    #[test]
    fn nudge_keeps_the_shape() {
        let mut t = take(&[(0.0, 1.0, 60, 100), (1.0, 1.0, 64, 100), (0.5, 1.0, 120, 1)]);
        // Notes 0 (0.0, 60) and 2 (1.0, 64): move left by 2 is clamped to 0.
        let sel = nudge(&mut t, &[0, 2], -2.0, 0);
        assert_eq!(sel, vec![0, 2]);
        assert!(close(t.notes[0].0, 0.0) && close(t.notes[2].0, 1.0));
        let sel = nudge(&mut t, &[2], -0.75, 0);
        // The note at 1.0 moves to 0.25, before the one at 0.5.
        assert_eq!(sel, vec![1]);
        assert!(close(t.notes[1].0, 0.25));
        // Keys: 120 up 10 is clamped to +7 for the whole selection.
        let mut t = take(&[(0.0, 1.0, 60, 100), (1.0, 1.0, 120, 100)]);
        nudge(&mut t, &[0, 1], 0.0, 10);
        assert_eq!((t.notes[0].2, t.notes[1].2), (67, 127));
        nudge(&mut t, &[0, 1], 0.0, -100);
        assert_eq!((t.notes[0].2, t.notes[1].2), (0, 60));
        assert!(nudge(&mut t, &[], 1.0, 1).is_empty());
    }

    #[test]
    fn resize_has_a_minimum() {
        let mut t = take(&[(0.0, 1.0, 60, 100)]);
        resize(&mut t, &[0], 0.5, 0.25);
        assert!(close(t.notes[0].1, 1.5));
        resize(&mut t, &[0], -5.0, 0.25);
        assert!(close(t.notes[0].1, 0.25));
        resize(&mut t, &[0], -5.0, 0.0);
        assert!(close(t.notes[0].1, MIN_LEN));
    }

    #[test]
    fn velocity_lines() {
        let mut t = take(&[
            (0.0, 1.0, 60, 100),
            (1.0, 1.0, 60, 100),
            (2.0, 1.0, 60, 100),
            (3.0, 1.0, 60, 100),
        ]);
        // From (2, 127) to (0, 1), reversed ends; note 3 outside.
        velocity_line(&mut t, &[0, 1, 2, 3], (2.0, 127), (0.0, 1));
        let v: Vec<u8> = t.notes.iter().map(|n| n.3).collect();
        assert_eq!(v, vec![1, 64, 127, 100]);
        // Zero velocity is never made; unselected notes stay.
        velocity_line(&mut t, &[1], (0.0, 0), (3.0, 0));
        assert_eq!(t.notes[1].3, 1);
        assert_eq!(t.notes[0].3, 1);
        assert_eq!(t.notes[2].3, 127);
    }

    #[test]
    fn controller_lines_and_erase() {
        let mut t = take(&[]);
        t.cc.push(CcLane {
            cc: 74,
            key: None,
            points: vec![(0.0, 0.1), (1.0, 0.2), (3.0, 0.3), (5.0, 0.4)],
        });
        cc_line(&mut t, 74, (4.0, 1.0), (2.0, 0.0), 0.5);
        let l = t.lane(74).unwrap();
        let beats: Vec<f64> = l.points.iter().map(|p| p.0).collect();
        assert_eq!(beats, vec![0.0, 1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0]);
        assert!((l.points[2].1 - 0.0).abs() < 1e-6);
        assert!((l.points[4].1 - 0.5).abs() < 1e-6);
        assert!((l.points[6].1 - 1.0).abs() < 1e-6);
        // Values are clamped to the lane's range; pitch bend goes to -1.
        cc_line(&mut t, 1, (0.0, -2.0), (1.0, 2.0), 0.0);
        assert_eq!(t.lane(1).unwrap().points, vec![(0.0, 0.0), (1.0, 1.0)]);
        cc_line(&mut t, CC_PITCHBEND, (0.0, -2.0), (1.0, 0.0), 0.25);
        let pb = t.lane(CC_PITCHBEND).unwrap();
        assert_eq!(pb.points.len(), 5);
        assert_eq!(pb.points[0].1, -1.0);
        // A very fine step is capped.
        cc_line(&mut t, 2, (0.0, 0.0), (1000.0, 1.0), 1e-6);
        assert_eq!(t.lane(2).unwrap().points.len(), MAX_LINE_POINTS);
        // A point line (a == b).
        cc_line(&mut t, 3, (2.0, 0.5), (2.0, 0.7), 0.1);
        assert_eq!(t.lane(3).unwrap().points, vec![(2.0, 0.7)]);
        // Erase (reversed ends, inclusive); an emptied lane goes away.
        cc_erase(&mut t, 74, 4.0, 1.0);
        let beats: Vec<f64> = t.lane(74).unwrap().points.iter().map(|p| p.0).collect();
        assert_eq!(beats, vec![0.0, 5.0]);
        cc_erase(&mut t, 1, 0.0, 10.0);
        assert!(t.lane(1).is_none());
        cc_erase(&mut t, 99, 0.0, 10.0);
    }

    #[test]
    fn step_input_writes_notes_and_chords_and_moves_on() {
        let mut st = StepInput::new(1.0);
        // One note: written when it is let go, the cursor moves a step.
        assert!(st.note(60, 100, 0.5).is_none());
        let n = st.note(60, 0, 0.5).unwrap();
        assert_eq!(n, vec![Note(1.0, 0.5, 60, 100, 0)]);
        assert_eq!(st.cursor, 1.5);
        // A chord: three keys down, written once the last goes up.
        st.note(67, 90, 0.5);
        st.note(64, 80, 0.5);
        st.note(60, 70, 0.5);
        assert!(st.note(64, 0, 0.5).is_none());
        assert!(st.note(60, 0, 0.5).is_none());
        let c = st.note(67, 0, 0.5).unwrap();
        let keys: Vec<u8> = c.iter().map(|n| n.2).collect();
        assert_eq!(keys, vec![60, 64, 67]);
        assert!(c.iter().all(|n| n.0 == 1.5));
        assert_eq!(st.cursor, 2.0);
        // A rest, and back again (never before the clip).
        st.rest(0.25);
        assert_eq!(st.cursor, 2.25);
        st.rest(-9.0);
        assert_eq!(st.cursor, 0.0);
        // A stray release writes nothing.
        assert!(st.note(50, 0, 0.5).is_none());
    }

    #[test]
    fn velocity_set_scale_and_ramp() {
        let mut t = take(&[
            (0.0, 1.0, 60, 100),
            (1.0, 1.0, 62, 100),
            (2.0, 1.0, 64, 100),
        ]);
        velocity_set(&mut t, &[0, 1, 2], 90);
        assert!(t.notes.iter().all(|n| n.3 == 90));
        velocity_scale(&mut t, &[1], 1.5);
        assert_eq!(t.notes[1].3, 127);
        velocity_scale(&mut t, &[0], 0.0);
        assert_eq!(t.notes[0].3, 1);
        let s = velocity_ramp(&mut t, &[0, 1, 2], 20, 120);
        assert_eq!(s, vec![0, 1, 2]);
        let v: Vec<u8> = t.notes.iter().map(|n| n.3).collect();
        assert_eq!(v, vec![20, 70, 120]);
    }

    #[test]
    fn chords_from_notes_with_intervals_and_in_a_scale() {
        let mut t = take(&[(0.0, 1.0, 60, 100), (1.0, 1.0, 62, 100)]);
        let s = chord_from(&mut t, &[0], &[4, 7], None);
        let keys: Vec<u8> = t.notes.iter().filter(|n| n.0 == 0.0).map(|n| n.2).collect();
        assert_eq!(keys, vec![60, 64, 67]);
        assert_eq!(s.len(), 3);
        // Again on the root: no doubled notes.
        chord_from(&mut t, &[0], &[4, 7], None);
        assert_eq!(t.notes.iter().filter(|n| n.0 == 0.0).count(), 3);
        // C major, on D: D F A (a minor triad of the scale).
        let mut t = take(&[(0.0, 1.0, 62, 100)]);
        let major = crate::scales::find("major").unwrap();
        chord_from(&mut t, &[0], &[], Some((0, major)));
        let keys: Vec<u8> = t.notes.iter().map(|n| n.2).collect();
        assert_eq!(keys, vec![62, 65, 69]);
    }

    #[test]
    fn insert_time_moves_what_comes_after() {
        let mut t = take(&[
            (0.0, 1.0, 60, 100),
            (4.0, 1.0, 62, 100),
            (3.5, 1.0, 64, 100),
        ]);
        t.cc.push(crate::model::CcLane {
            cc: 1,
            key: None,
            points: vec![(1.0, 0.5), (5.0, 1.0)],
        });
        insert_time(&mut t, &[], 4.0, 4.0);
        let starts: Vec<f64> = t.notes.iter().map(|n| n.0).collect();
        assert_eq!(starts, vec![0.0, 3.5, 8.0]);
        assert_eq!(t.cc[0].points, vec![(1.0, 0.5), (9.0, 1.0)]);
    }

    #[test]
    fn vary_is_repeatable_and_stays_in_the_scale() {
        let notes: Vec<(f64, f64, u8, u8)> = (0..24)
            .map(|i| (i as f64, 1.0, 60 + (i % 8) as u8, 100))
            .collect();
        let major = crate::scales::find("major").unwrap();
        let mut a = take(&notes);
        let all: Vec<usize> = (0..a.notes.len()).collect();
        for k in &mut a.notes {
            k.2 = crate::scales::snap(major, 0, k.2, 0);
        }
        let mut b = a.clone();
        let before = a.clone();
        vary(&mut a, &all, 7, Some((0, major)));
        vary(&mut b, &all, 7, Some((0, major)));
        assert_eq!(a, b);
        assert_ne!(a, before);
        assert!(a
            .notes
            .iter()
            .all(|n| crate::scales::contains(major, 0, n.2)));
    }
}
