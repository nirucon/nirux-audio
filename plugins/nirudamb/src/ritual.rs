//! RITUAL: NIRUDAMB performs a patch on its own over a long arc.
//!
//! The arc (Rise, Arc, Plateau, Fall or Tide, 10 to 40 minutes) gives a
//! level from 0 to 1 at each point. RITUAL decides on phrase lines (every
//! `PHRASE_BARS` bars): it may morph to another of the patch's stored
//! scenes (one whose loudness and fullness suit the level), fade a channel
//! (or PULSE) in or out, and move the harmony a few scale steps (when the
//! patch's Harmonic Drift is up). Activity sets how often something
//! happens and how long the morphs and fades take.
//!
//! Every decision is a pure function of the seed, the settings, the
//! patch's scenes and the phrase number: phrase k's state comes from
//! phrase k - 1's with a random word made from (seed, k). A render
//! repeats, and a host that jumps (a loop, a click on the timeline) gets
//! the state that phrase has, worked out again from the arc's start.
//!
//! This file holds the decisions; `damb.rs` carries them out (the morph,
//! the fade gains on the strips, the notes RITUAL holds).
use crate::harmony::{hash, weighted};
use crate::params::*;

/// Six channels and PULSE.
pub const TARGETS: usize = CHANNELS + 1;
pub const PULSE_T: usize = CHANNELS;
/// Bars in a phrase.
pub const PHRASE_BARS: f64 = 4.0;
/// The most phrases worked through for a jump (40 minutes at 240 BPM in
/// 2/4 is 1200 phrases).
pub const MAX_PHRASES: u64 = 4096;

/// The ritual at one phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// The scene it plays (0..8).
    pub scene: u8,
    /// Who is in: bits 0..5 the channels, bit 6 PULSE.
    pub on: u8,
    /// The harmonic drift in scale steps.
    pub shift: i8,
    /// Phrases since the last scene change.
    pub since: u16,
}

impl State {
    /// The same sound (the scene, who is in, the harmony).
    pub fn sounds_as(&self, o: &State) -> bool {
        self.scene == o.scene && self.on == o.on && self.shift == o.shift
    }
}

/// What the patch offers: its stored scenes, how full each is (0..1) and
/// which channels each lets play.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub stored: u8,
    pub intensity: [f32; 8],
    pub avail: [u8; 8],
}

impl Shape {
    pub fn count(&self) -> u32 {
        self.stored.count_ones()
    }
    fn has(&self, s: usize) -> bool {
        s < 8 && self.stored >> s & 1 == 1
    }
    /// The channels scene `s` lets play (all six when it is not stored).
    pub fn avail_of(&self, s: usize) -> u8 {
        if self.has(s) {
            self.avail[s]
        } else {
            (1 << CHANNELS) - 1
        }
    }
}

/// The settings a ritual runs on (from the parameters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub seed: u32,
    /// The arc's length in seconds.
    pub length_s: f64,
    pub activity: f32,
    pub arc: usize,
    /// Harmonic Drift 0..1 (0: the harmony stays home).
    pub drift: f32,
    pub end: usize,
    /// A phrase's length in seconds (four bars at the tempo).
    pub phrase_s: f64,
}

impl Setup {
    pub fn from_vals(v: &[f32], phrase_s: f64) -> Setup {
        Setup {
            seed: v[R_SEED] as u32 + 1,
            length_s: R_LENGTH_MIN[(v[R_LENGTH] as usize).min(R_LENGTH_MIN.len() - 1)] * 60.0,
            activity: (v[R_ACTIVITY] * 0.01).clamp(0.0, 1.0),
            arc: (v[R_ARC] as usize).min(R_ARCS.len() - 1),
            drift: (v[K_DRIFT] * 0.01).clamp(0.0, 1.0),
            end: (v[R_END] as usize).min(R_ENDS.len() - 1),
            phrase_s: phrase_s.max(0.5),
        }
    }

    /// Where phrase `k` starts in the arc (0..1, past 1 after the end;
    /// Repeat wraps).
    pub fn u_of(&self, k: u64) -> f64 {
        let u = k as f64 * self.phrase_s / self.length_s.max(1.0);
        if self.end == 1 {
            u.fract()
        } else {
            u
        }
    }

    /// Phrases in one pass of the arc.
    pub fn phrases(&self) -> u64 {
        (self.length_s / self.phrase_s).ceil().max(1.0) as u64
    }

    /// The arc's level at phrase `k`.
    pub fn level(&self, k: u64) -> f32 {
        arc_level(self.arc, self.u_of(k).min(1.0))
    }

    /// The arc has ended at phrase `k` (Hold and Next patch).
    pub fn ended(&self, k: u64) -> bool {
        self.end != 1 && self.u_of(k) >= 1.0
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The level 0..1 of arc `arc` at `u` 0..1.
pub fn arc_level(arc: usize, u: f64) -> f32 {
    let u = u.clamp(0.0, 1.0);
    let l = match arc {
        // Rise: from a whisper to everything.
        0 => 0.12 + 0.88 * smooth(u / 0.92),
        // Arc: rise, a long top, fall away.
        1 => {
            if u < 0.32 {
                0.15 + 0.85 * smooth(u / 0.32)
            } else if u < 0.66 {
                1.0 - 0.1 * (std::f64::consts::PI * (u - 0.32) / 0.34).sin()
            } else {
                1.0 - 0.9 * smooth((u - 0.66) / 0.34)
            }
        }
        // Plateau: up soon, then a high field that breathes.
        2 => {
            if u < 0.12 {
                0.15 + 0.7 * smooth(u / 0.12)
            } else {
                0.85 - 0.1 * (1.0 - (std::f64::consts::TAU * 3.0 * (u - 0.12) / 0.88).cos()) * 0.5
            }
        }
        // Fall: everything at first, then down into the dark.
        3 => 0.95 - 0.87 * smooth(u),
        // Tide: two slow swells.
        _ => 0.5 - 0.4 * (std::f64::consts::TAU * 2.0 * u).cos(),
    };
    l.clamp(0.0, 1.0) as f32
}

/// The phase name of the arc at `u` (for the displays).
pub fn phase_name(arc: usize, u: f64) -> &'static str {
    if u >= 1.0 {
        return "ENDED";
    }
    let a = arc_level(arc, u);
    let b = arc_level(arc, (u + 0.02).min(1.0));
    if b > a + 0.004 {
        "RISING"
    } else if b < a - 0.004 {
        "FALLING"
    } else if a > 0.6 {
        "HIGH"
    } else {
        "STILL"
    }
}

/// A small random source over one phrase.
struct Rng(u32, u64);

impl Rng {
    fn new(seed: u32, k: u64) -> Rng {
        Rng(seed, k.wrapping_mul(64))
    }
    fn u32(&mut self) -> u32 {
        self.1 += 1;
        hash(self.0, self.1)
    }
    fn f(&mut self) -> f32 {
        (self.u32() >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn bits(m: u8, n: usize) -> u32 {
    (m & ((1u16 << n) - 1) as u8).count_ones()
}

/// The `i`-th set bit of `m` (counted from bit 0).
fn nth_bit(m: u8, i: u32) -> usize {
    let mut seen = 0;
    for b in 0..8 {
        if m >> b & 1 == 1 {
            if seen == i {
                return b;
            }
            seen += 1;
        }
    }
    0
}

/// The stored scene whose fullness is nearest `level` (ties: the lowest),
/// or a weighted draw around it when `r` is given.
fn pick_scene(shape: &Shape, level: f32, r: Option<&mut Rng>, avoid: Option<u8>) -> u8 {
    if shape.count() == 0 {
        return 0;
    }
    match r {
        None => {
            let mut best = (f32::MAX, 0u8);
            for s in 0..8 {
                if shape.has(s) {
                    let d = (shape.intensity[s] - level).abs();
                    if d < best.0 - 1e-6 {
                        best = (d, s as u8);
                    }
                }
            }
            best.1
        }
        Some(r) => {
            let mut w = [0f32; 8];
            let mut total = 0.0;
            for (s, ws) in w.iter_mut().enumerate() {
                if shape.has(s) && Some(s as u8) != avoid {
                    let d = (shape.intensity[s] - level) / 0.22;
                    *ws = (-d * d).exp() + 0.02;
                    total += *ws;
                }
            }
            if total <= 0.0 {
                return avoid.unwrap_or(0);
            }
            let mut x = r.f() * total;
            for (s, ws) in w.iter().enumerate() {
                if *ws > 0.0 {
                    if x < *ws {
                        return s as u8;
                    }
                    x -= *ws;
                }
            }
            avoid.unwrap_or(0)
        }
    }
}

/// Channels in for `level` out of `avail`: the lowest first (the bed).
fn density(level: f32, avail: u8) -> u8 {
    let n = bits(avail, CHANNELS);
    if n == 0 {
        return 0;
    }
    let want = ((level * n as f32).round() as u32).clamp(1, n);
    let mut m = 0u8;
    for i in 0..want {
        m |= 1 << nth_bit(avail, i);
    }
    m
}

fn pulse_wanted(level: f32, activity: f32, was_on: bool) -> bool {
    let th = 0.62 - 0.15 * activity;
    if was_on {
        level > th - 0.08
    } else {
        level > th
    }
}

/// The ritual's first phrase.
pub fn first(setup: &Setup, shape: &Shape) -> State {
    let level = setup.level(0);
    let scene = pick_scene(shape, level, None, None);
    let avail = shape.avail_of(scene as usize);
    let mut on = density(level, avail) | !avail & ((1 << CHANNELS) - 1);
    if pulse_wanted(level, setup.activity, false) {
        on |= 1 << PULSE_T;
    }
    State {
        scene,
        on,
        shift: 0,
        since: 0,
    }
}

/// Phrase `k`'s state from phrase `k - 1`'s.
pub fn step(prev: State, k: u64, setup: &Setup, shape: &Shape) -> State {
    if setup.ended(k) {
        // Hold (and Next patch, until the patch changes): as it was.
        return prev;
    }
    let mut r = Rng::new(setup.seed, k);
    let level = setup.level(k);
    let a = setup.activity;
    let mut st = prev;
    st.since = st.since.saturating_add(1);
    let p_any = 0.2 + 0.65 * a;
    let roll = r.f();
    let mut scene_moved = false;
    if roll < p_any && shape.count() >= 2 {
        // A scene change: more likely when the scene no longer fits the
        // arc, never sooner than a few phrases after the last.
        let min_gap = (3.0 - 2.0 * a).round() as u16;
        let misfit = (shape.intensity[st.scene as usize & 7] - level).abs();
        if st.since >= min_gap && r.f() < 0.3 + 0.9 * misfit {
            let s = pick_scene(shape, level, Some(&mut r), Some(st.scene));
            if s != st.scene {
                let before = shape.avail_of(st.scene as usize);
                let after = shape.avail_of(s as usize);
                // Channels the new scene brings in come in with it.
                st.on |= after & !before;
                st.scene = s;
                st.since = 0;
                scene_moved = true;
            }
        }
    }
    // Density: one channel in or out towards what the level asks (two at
    // high activity), not in the phrase a scene changes.
    let avail = shape.avail_of(st.scene as usize);
    let chans = st.on & avail;
    let have = bits(chans, CHANNELS);
    let n_av = bits(avail, CHANNELS);
    if !scene_moved && n_av > 0 && r.f() < p_any {
        let jitter = (r.f() - 0.5) * 0.3 * a;
        let want = (((level + jitter) * n_av as f32).round() as u32).clamp(1, n_av);
        let moves = if a > 0.7 && r.f() < 0.5 { 2 } else { 1 };
        for _ in 0..moves {
            let chans = st.on & avail;
            let have = bits(chans, CHANNELS);
            if have < want {
                let off = avail & !st.on;
                if off != 0 {
                    let i = r.u32() % off.count_ones();
                    st.on |= 1 << nth_bit(off, i);
                }
            } else if have > want && have > 1 {
                let i = r.u32() % chans.count_ones();
                st.on &= !(1 << nth_bit(chans, i));
            }
        }
    }
    let _ = have;
    // Unavailable channels stay "in" (their scene mutes them).
    st.on |= !avail & ((1 << CHANNELS) - 1);
    let pulse_on = pulse_wanted(level, a, st.on >> PULSE_T & 1 == 1);
    if pulse_on {
        st.on |= 1 << PULSE_T;
    } else {
        st.on &= !(1 << PULSE_T);
    }
    // Harmony: a move within the mode, more often near the top.
    if setup.drift > 0.0 && r.f() < setup.drift * (0.25 + 0.5 * level) {
        st.shift = weighted(r.u32());
    }
    st
}

/// Phrase `k`'s state, worked out from the start.
pub fn state_at(k: u64, setup: &Setup, shape: &Shape) -> State {
    let mut st = first(setup, shape);
    let k = k.min(MAX_PHRASES);
    for j in 1..=k {
        st = step(st, j, setup, shape);
    }
    st
}

/// How long (in bars) a fade and a morph take at `activity`.
pub fn fade_bars(activity: f32) -> f64 {
    (8.0 - 6.0 * activity as f64).round().max(2.0)
}
pub fn morph_bars(activity: f32) -> f64 {
    (16.0 - 12.0 * activity as f64).round().max(4.0)
}

/// A gain gliding on an S-curve from `from` to `to` over `dur` beats
/// from `t0` (ritual beats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub from: f32,
    pub to: f32,
    pub t0: f64,
    pub dur: f64,
}

impl Ramp {
    pub const ONE: Ramp = Ramp {
        from: 1.0,
        to: 1.0,
        t0: 0.0,
        dur: 0.0,
    };
    pub fn at(&self, t: f64) -> f32 {
        if self.dur <= 0.0 || t >= self.t0 + self.dur {
            return self.to;
        }
        if t <= self.t0 {
            return self.from;
        }
        let s = smooth((t - self.t0) / self.dur) as f32;
        self.from + (self.to - self.from) * s
    }
    /// Glide to `to` from the value at `t`.
    pub fn go(&mut self, to: f32, t: f64, dur: f64) {
        if (self.to - to).abs() < 1e-6 && (self.at(t) - to).abs() < 1e-6 {
            return;
        }
        let from = self.at(t);
        *self = Ramp {
            from,
            to,
            t0: t,
            dur,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(arc: usize, a: f32) -> Setup {
        Setup {
            seed: 3,
            length_s: 600.0,
            activity: a,
            arc,
            drift: 0.5,
            end: 0,
            phrase_s: 13.7,
        }
    }

    fn shape() -> Shape {
        Shape {
            stored: 0b1111,
            intensity: [0.2, 0.45, 0.7, 1.0, 0.0, 0.0, 0.0, 0.0],
            avail: [0b000011, 0b000111, 0b011111, 0b111111, 0, 0, 0, 0],
        }
    }

    #[test]
    fn arcs_have_their_shapes() {
        let at = |a, u| arc_level(a, u);
        assert!(at(0, 0.0) < 0.2 && at(0, 1.0) > 0.95);
        assert!(at(1, 0.0) < 0.2 && at(1, 0.5) > 0.85 && at(1, 1.0) < 0.15);
        assert!(at(2, 0.5) > 0.7 && at(2, 0.9) > 0.7);
        assert!(at(3, 0.0) > 0.9 && at(3, 1.0) < 0.1);
        assert!(at(4, 0.25) > 0.85 && at(4, 0.5) < 0.15);
        for a in 0..R_ARCS.len() {
            let mut prev = at(a, 0.0);
            for i in 1..=1000 {
                let v = at(a, i as f64 / 1000.0);
                assert!((0.0..=1.0).contains(&v));
                // Smooth: no jump between neighbouring points.
                assert!((v - prev).abs() < 0.02, "{a} {i}");
                prev = v;
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_ritual_and_a_jump_lands_on_it() {
        let (s, sh) = (setup(1, 0.6), shape());
        let mut st = first(&s, &sh);
        let mut line = vec![st];
        for k in 1..200 {
            st = step(st, k, &s, &sh);
            line.push(st);
        }
        for k in [0u64, 1, 17, 43, 120, 199] {
            assert_eq!(state_at(k, &s, &sh), line[k as usize], "{k}");
        }
        let other = Setup { seed: 4, ..s };
        let differs = (1..200).any(|k| state_at(k, &other, &sh) != line[k as usize]);
        assert!(differs);
    }

    #[test]
    fn activity_moves_more_and_scenes_follow_the_arc() {
        let sh = shape();
        let changes = |a: f32| {
            let s = setup(1, a);
            let mut st = first(&s, &sh);
            let mut n = 0;
            for k in 1..s.phrases() {
                let nx = step(st, k, &s, &sh);
                if !nx.sounds_as(&st) {
                    n += 1;
                }
                st = nx;
            }
            n
        };
        assert!(
            changes(0.9) > changes(0.1) + 5,
            "{} {}",
            changes(0.9),
            changes(0.1)
        );
        // At the top of the arc the ritual sits in the fuller scenes.
        let s = setup(1, 0.6);
        let mut st = first(&s, &sh);
        assert_eq!(st.scene, 0);
        let mut full = 0;
        let mut n = 0;
        for k in 1..s.phrases() {
            st = step(st, k, &s, &sh);
            let u = s.u_of(k);
            if (0.4..0.6).contains(&u) {
                n += 1;
                if st.scene >= 2 {
                    full += 1;
                }
            }
        }
        assert!(full * 2 > n, "{full} of {n}");
    }

    #[test]
    fn a_hold_end_stops_changing() {
        let s = Setup {
            length_s: 120.0,
            ..setup(0, 1.0)
        };
        let sh = shape();
        let k_end = s.phrases() + 1;
        let a = state_at(k_end, &s, &sh);
        for k in k_end..k_end + 50 {
            assert_eq!(state_at(k, &s, &sh), a);
        }
        let rep = Setup { end: 1, ..s };
        assert!((rep.u_of(rep.phrases() * 3 / 2) - 0.5).abs() < 0.1);
    }

    #[test]
    fn ramps_glide_and_end_where_asked() {
        let mut r = Ramp::ONE;
        r.go(0.0, 10.0, 8.0);
        assert_eq!(r.at(10.0), 1.0);
        assert!((r.at(14.0) - 0.5).abs() < 1e-6);
        assert_eq!(r.at(18.0), 0.0);
        r.go(1.0, 14.0, 8.0);
        assert!((r.at(14.0) - 0.5).abs() < 1e-6);
        assert_eq!(r.at(30.0), 1.0);
    }
}
