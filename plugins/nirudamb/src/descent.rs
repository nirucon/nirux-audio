//! DESCENT (0.22): one big macro that takes the patch down (darker,
//! further away, thinner, more worn), and gestures: a knob's movement
//! recorded over one to eight bars and played as a loop in step with the
//! bars.
//!
//! DESCENT never edits a parameter: its offsets are laid over the values
//! the sound engines read for one block and taken off again, so the patch,
//! its scenes and the host's automation keep their own values. Gestures
//! play by moving their knob (the host sees it), like a hand would.
use crate::params::*;

/// Mapping slots in a patch.
pub const DESC_SLOTS: usize = 8;
/// Gesture slots in a patch.
pub const GEST_SLOTS: usize = 4;
/// Points in a gesture (over its bars).
pub const GEST_POINTS: usize = 128;
/// Data words per gesture: a header, then four points per word.
pub const GEST_WORDS: usize = 1 + GEST_POINTS / 4;
pub const GEST_BARS: [&str; 4] = ["1 bar", "2 bars", "4 bars", "8 bars"];
pub const GEST_BAR_COUNT: [f64; 4] = [1.0, 2.0, 4.0, 8.0];

/// A mapping word: (id + 1) << 16 | (depth % + 128); 0 is a free slot.
pub fn map_word(id: usize, depth: f32) -> u32 {
    let d = (depth.clamp(-1.0, 1.0) * 100.0).round() as i32 + 128;
    ((id as u32 + 1) << 16) | d as u32
}

pub fn map_unpack(w: u32) -> Option<(usize, f32)> {
    if w == 0 {
        return None;
    }
    let id = (w >> 16) as usize;
    if id == 0 || id > COUNT {
        return None;
    }
    let d = (w & 0xff) as i32 - 128;
    Some((id - 1, d as f32 / 100.0))
}

/// What DESCENT moves: up to `DESC_SLOTS` parameters and how far (a share
/// of the knob's travel at DESCENT 100 %).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Map {
    pub n: usize,
    pub ids: [u16; DESC_SLOTS],
    pub depth: [f32; DESC_SLOTS],
    /// The patch's own (user) mapping, not the factory one.
    pub user: bool,
}

impl Map {
    pub fn push(&mut self, id: usize, depth: f32) {
        if self.n < DESC_SLOTS && depth != 0.0 && !self.ids[..self.n].contains(&(id as u16)) {
            self.ids[self.n] = id as u16;
            self.depth[self.n] = depth.clamp(-1.0, 1.0);
            self.n += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        (0..self.n).map(|i| (self.ids[i] as usize, self.depth[i]))
    }
}

/// The channels that sound in this patch (a source, not muted), lowest
/// first, without the sub (it is the floor DESCENT goes down to).
fn sounding(v: &[f32]) -> impl Iterator<Item = usize> + '_ {
    (0..CHANNELS).filter(move |&c| {
        let src = v[ch(c, C_SOURCE)] as usize;
        v[ch(c, C_MUTE)] < 0.5 && src != SRC_SUB && src != SRC_INPUT && src != SRC_AMBIENCE
    })
}

/// The factory mapping, from the patch itself: darker, further away (the
/// distance and the reverb), more worn (tape and wow), the two lowest
/// channels' filters closing and the highest one thinning out.
pub fn factory_map(v: &[f32]) -> Map {
    let mut m = Map::default();
    m.push(DARKNESS, 0.45);
    m.push(DIST, 0.40);
    m.push(REVERB_RETURN, 0.25);
    m.push(TAPE, 0.25);
    m.push(WOW, 0.20);
    let mut s = sounding(v);
    if let Some(c) = s.next() {
        m.push(ch(c, C_CUTOFF), -0.30);
    }
    if let Some(c) = s.next() {
        m.push(ch(c, C_CUTOFF), -0.30);
    }
    // 0.23: an ambience layer comes forward as the music goes down (the
    // place is what is left), its first channel only.
    if let Some(c) = (0..CHANNELS)
        .find(|&c| v[ch(c, C_MUTE)] < 0.5 && v[ch(c, C_SOURCE)] as usize == SRC_AMBIENCE)
    {
        m.push(ch(c, C_LEVEL), 0.12);
    }
    if let Some(c) = sounding(v).last() {
        m.push(ch(c, C_LEVEL), -0.15);
    }
    m
}

/// The patch's mapping from its data words (`DESC_BASE`), or the factory
/// one when it has none.
pub fn mapping(words: &[u32; DESC_SLOTS], v: &[f32]) -> Map {
    let mut m = Map::default();
    for w in words {
        if let Some((id, d)) = map_unpack(*w) {
            if assignable(id) {
                m.push(id, d);
            }
        }
    }
    if m.n == 0 {
        return factory_map(v);
    }
    m.user = true;
    m
}

/// A parameter DESCENT (or a gesture) may move: a continuous one of the
/// patch, not the rig.
pub fn assignable(id: usize) -> bool {
    id < COUNT
        && id != DESCENT
        && !PARAMS[id].keep
        && !PARAMS[id].is_stepped()
        && id != MASTER
        && id != TEMPO
}

/// Gestures may also move a stepped parameter and DESCENT itself.
pub fn gesturable(id: usize) -> bool {
    id < COUNT && !PARAMS[id].keep && id != PATCH && id != SCENE && id != TEMPO
}

/// The values DESCENT takes the mapped parameters to at `amount` (0..1).
pub fn target(v: &[f32], m: &Map, amount: f32, out: &mut [(u16, f32); DESC_SLOTS]) -> usize {
    let a = amount.clamp(0.0, 1.0);
    for (k, (id, d)) in m.iter().enumerate() {
        let p = &PARAMS[id];
        let n = (p.to_normalized(v[id]) + d * a).clamp(0.0, 1.0);
        out[k] = (id as u16, p.from_normalized(n));
    }
    m.n
}

/// Assign mode: the knobs moved since `before` become the mapping (their
/// change is the depth at DESCENT 100 %), the largest moves first.
pub fn assign(before: &[f32], after: &[f32]) -> Map {
    let mut moved: Vec<(usize, f32)> = (0..COUNT)
        .filter(|&i| assignable(i))
        .filter_map(|i| {
            let p = &PARAMS[i];
            let d = p.to_normalized(after[i]) - p.to_normalized(before[i]);
            (d.abs() > 0.005).then_some((i, d))
        })
        .collect();
    moved.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    let mut m = Map {
        user: true,
        ..Map::default()
    };
    for (i, d) in moved {
        m.push(i, d);
    }
    m
}

// ---------------------------------------------------------------- gestures

/// A gesture's header word: target id + 1 (16 bits), bars (2 bits at 16),
/// recorded (bit 20), on (bit 21).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gest {
    pub target: Option<usize>,
    pub bars: usize,
    pub recorded: bool,
    pub on: bool,
}

impl Gest {
    pub fn unpack(w: u32) -> Self {
        let t = (w & 0xffff) as usize;
        Self {
            target: (t > 0 && t <= COUNT).then(|| t - 1),
            bars: ((w >> 16) & 3) as usize,
            recorded: w >> 20 & 1 == 1,
            on: w >> 21 & 1 == 1,
        }
    }

    pub fn pack(&self) -> u32 {
        self.target.map_or(0, |t| t as u32 + 1)
            | (self.bars.min(3) as u32) << 16
            | (self.recorded as u32) << 20
            | (self.on as u32) << 21
    }
}

/// Point `i` (0..255, a normalized value) of a gesture's point words.
pub fn point(words: &[u32], i: usize) -> u8 {
    (words[i / 4] >> ((i % 4) * 8)) as u8
}

pub fn set_point(words: &mut [u32], i: usize, v: u8) {
    let sh = (i % 4) * 8;
    words[i / 4] = (words[i / 4] & !(0xff << sh)) | (v as u32) << sh;
}

/// The gesture's normalized value at `phase` (0..1 over its bars), the
/// points joined by straight lines (round the loop).
pub fn value_at(words: &[u32], phase: f64) -> f32 {
    let x = phase.rem_euclid(1.0) * GEST_POINTS as f64;
    let i = x.floor() as usize % GEST_POINTS;
    let f = (x - x.floor()) as f32;
    let a = point(words, i) as f32;
    let b = point(words, (i + 1) % GEST_POINTS) as f32;
    (a + (b - a) * f) / 255.0
}

pub fn to_point(norm: f32) -> u8 {
    (norm.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A gesture on the audio thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GestPhase {
    Idle,
    /// Waits for the bar line; records the target from then.
    Armed,
    /// Recording since `start` (beats).
    Recording,
    Playing,
}

#[derive(Clone, Copy, Debug)]
pub struct GestRun {
    pub phase: GestPhase,
    /// The beat the gesture's loop started on.
    pub start: f64,
    /// The last point written.
    pub last: Option<usize>,
    /// Overdub: a hand on the target writes over the points it passes.
    pub dub: bool,
    /// A hand moved the target lately (beats): playing waits, overdub
    /// writes.
    pub hand_until: f64,
}

impl Default for GestRun {
    fn default() -> Self {
        Self {
            phase: GestPhase::Idle,
            start: 0.0,
            last: None,
            dub: false,
            hand_until: f64::NEG_INFINITY,
        }
    }
}

/// Write the points from the last one written up to `i` (a fast move
/// leaves no holes), going forward round the loop.
pub fn write_through(words: &mut [u32], last: Option<usize>, i: usize, v: u8) {
    match last {
        Some(l) if l != i => {
            let mut k = (l + 1) % GEST_POINTS;
            let mut guard = 0;
            loop {
                set_point(words, k, v);
                if k == i || guard > GEST_POINTS {
                    break;
                }
                k = (k + 1) % GEST_POINTS;
                guard += 1;
            }
        }
        _ => set_point(words, i, v),
    }
}

/// The gesture command codes the editor writes in `scope::GEST_CMD + k`.
pub const G_NONE: u32 = 0;
pub const G_RECORD: u32 = 1;
pub const G_PLAY: u32 = 2;
pub const G_STOP: u32 = 3;
pub const G_DUB: u32 = 4;
pub const G_CLEAR: u32 = 5;
/// The press of a pedal or a learned controller: record, then play and
/// stop.
pub const G_PRESS: u32 = 6;

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Vec<f32> {
        PARAMS.iter().map(|p| p.default).collect()
    }

    #[test]
    fn words_round_trip() {
        for (id, d) in [(DARKNESS, 0.45), (ch(3, C_CUTOFF), -0.3), (COUNT - 1, 1.0)] {
            assert_eq!(map_unpack(map_word(id, d)), Some((id, d)));
        }
        assert_eq!(map_unpack(0), None);
        let g = Gest {
            target: Some(DESCENT),
            bars: 2,
            recorded: true,
            on: false,
        };
        assert_eq!(Gest::unpack(g.pack()), g);
        assert_eq!(Gest::unpack(0), Gest::default());
        let mut w = [0u32; GEST_WORDS - 1];
        for i in 0..GEST_POINTS {
            set_point(&mut w, i, (i * 2) as u8);
        }
        for i in 0..GEST_POINTS {
            assert_eq!(point(&w, i), (i * 2) as u8);
        }
    }

    #[test]
    fn the_factory_mapping_follows_the_patch() {
        let mut v = defaults();
        for c in 0..CHANNELS {
            v[ch(c, C_MUTE)] = 1.0;
        }
        v[ch(1, C_MUTE)] = 0.0;
        v[ch(4, C_MUTE)] = 0.0;
        let m = factory_map(&v);
        let ids: Vec<usize> = m.iter().map(|x| x.0).collect();
        assert!(ids.contains(&DARKNESS) && ids.contains(&DIST));
        assert!(ids.contains(&ch(1, C_CUTOFF)) && ids.contains(&ch(4, C_CUTOFF)));
        assert!(ids.contains(&ch(4, C_LEVEL)));
        assert!(!m.user);
        assert!(m.iter().all(|(id, _)| assignable(id)), "{ids:?}");
        // No mapping words: the factory mapping; words: the user's.
        assert_eq!(mapping(&[0; DESC_SLOTS], &v), m);
        let mut w = [0u32; DESC_SLOTS];
        w[3] = map_word(ch(2, C_EVOLVE), 0.5);
        let u = mapping(&w, &v);
        assert!(u.user && u.n == 1);
    }

    #[test]
    fn descent_moves_by_the_knobs_travel_and_stays_in_range() {
        let v = defaults();
        let m = factory_map(&v);
        let mut out = [(0u16, 0.0f32); DESC_SLOTS];
        let n = target(&v, &m, 0.0, &mut out);
        for &(id, x) in &out[..n] {
            assert!(
                (x - v[id as usize]).abs()
                    < 1e-3 * (PARAMS[id as usize].max - PARAMS[id as usize].min).max(1.0)
            );
        }
        target(&v, &m, 1.0, &mut out);
        for (k, (id, d)) in m.iter().enumerate() {
            let p = &PARAMS[id];
            let want = (p.to_normalized(v[id]) + d).clamp(0.0, 1.0);
            assert!((p.to_normalized(out[k].1) - want).abs() < 1e-3, "{}", p.key);
            assert!(out[k].1 >= p.min && out[k].1 <= p.max);
        }
    }

    #[test]
    fn assign_takes_the_knobs_moved_largest_first() {
        let a = defaults();
        let mut b = a.clone();
        let p = &PARAMS[DARKNESS];
        b[DARKNESS] = p.from_normalized(p.to_normalized(a[DARKNESS]) + 0.2);
        let q = &PARAMS[ch(0, C_CUTOFF)];
        b[ch(0, C_CUTOFF)] = q.from_normalized(q.to_normalized(a[ch(0, C_CUTOFF)]) - 0.5);
        b[PATCH] = 3.0; // not assignable
        let m = assign(&a, &b);
        assert_eq!(m.n, 2);
        assert_eq!(m.ids[0] as usize, ch(0, C_CUTOFF));
        assert!((m.depth[0] + 0.5).abs() < 0.01 && (m.depth[1] - 0.2).abs() < 0.01);
    }

    #[test]
    fn a_gesture_plays_its_points_round_the_loop() {
        let mut w = [0u32; GEST_WORDS - 1];
        for i in 0..GEST_POINTS {
            set_point(&mut w, i, if i < 64 { 0 } else { 255 });
        }
        assert!(value_at(&w, 0.1) < 1e-6);
        assert!((value_at(&w, 0.75) - 1.0).abs() < 1e-6);
        // Between the last point and the first: halfway down.
        let x = value_at(&w, (GEST_POINTS as f64 - 0.5) / GEST_POINTS as f64);
        assert!((x - 0.5).abs() < 0.01, "{x}");
        assert_eq!(value_at(&w, 1.25), value_at(&w, 0.25));
        // A fast move leaves no holes.
        let mut w = [0u32; GEST_WORDS - 1];
        write_through(&mut w, Some(10), 20, 200);
        assert!((11..=20).all(|i| point(&w, i) == 200));
        assert_eq!(point(&w, 10), 0);
        assert_eq!(point(&w, 21), 0);
        write_through(&mut w, Some(GEST_POINTS - 2), 1, 9);
        assert!([GEST_POINTS - 1, 0, 1].iter().all(|&i| point(&w, i) == 9));
    }
}
