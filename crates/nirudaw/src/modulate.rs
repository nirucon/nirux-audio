//! 1.6.1 mod: modulators. A project keeps a list of them; each moves one
//! or more targets (a track's fader, pan, a send or a plugin parameter)
//! around where they stand: the knob, the fader or its automation is the
//! centre, the modulator adds `depth` times its value on top.
//!
//! * **LFO**: a repeating shape, free in Hz or in note lengths (beats),
//!   with a phase. Its value comes from the song position alone, so a
//!   render from bar 9 sounds as the same bars do when played.
//! * **DRIFT**: a slow smooth random walk (seconds to minutes), from a
//!   seed, so every render is the same.
//! * **FOLLOWER**: the level of another track or bus (after its effects,
//!   before its fader), with attack and release: a pad that ducks under
//!   the kick, a reverb that grows when the vocal stops.
//! * **STEPS**: 1 to 16 values in note lengths, with a glide.
//!
//! LFO, DRIFT and STEPS give -1..1, FOLLOWER 0..1. Full depth (1.0) moves
//! a fader or a send by `DB_RANGE` dB, a pan from one side to the other
//! half way (1.0 of -1..1), a plugin parameter over its whole range
//! (normalised). Several modulators on one target add up.
//!
//! The engine works them out every `AUTO_STEP` samples of the song
//! (absolute, so the block size does not matter) and joins the values by
//! straight lines for faders and pans (no zipper noise).
use crate::model::{Project, Target};
use serde::{Deserialize, Serialize};

/// A fader or send at full depth moves this many dB either way.
pub const DB_RANGE: f32 = 24.0;
/// The most modulators the engine plays (more are ignored).
pub const MAX_MODS: usize = 64;
/// The most steps of a STEPS modulator.
pub const MAX_STEPS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Sine,
    Triangle,
    Square,
    /// Rising.
    Saw,
    /// A new random value each cycle, held (sample and hold).
    Random,
    /// A new random value each cycle, glided to.
    Smooth,
}

pub const SHAPES: [Shape; 6] = [
    Shape::Sine,
    Shape::Triangle,
    Shape::Square,
    Shape::Saw,
    Shape::Random,
    Shape::Smooth,
];

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Sine => "SINE",
            Shape::Triangle => "TRIANGLE",
            Shape::Square => "SQUARE",
            Shape::Saw => "SAW",
            Shape::Random => "RANDOM",
            Shape::Smooth => "SMOOTH RANDOM",
        }
    }
}

/// How fast: cycles a second, or one cycle every so many beats (quarter
/// notes) of the tempo map.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rate {
    Hz(f32),
    Beats(f64),
}

/// The note lengths offered for synced rates (beats), shortest first.
pub const SYNC_BEATS: [f64; 15] = [
    0.25,
    1.0 / 3.0,
    0.5,
    2.0 / 3.0,
    0.75,
    1.0,
    1.5,
    2.0,
    3.0,
    4.0,
    8.0,
    16.0,
    32.0,
    64.0,
    128.0,
];

impl Rate {
    /// "2 BARS", "1/8", "0.25 HZ" (`bar`: beats in a bar).
    pub fn label(self, bar: f64) -> String {
        match self {
            Rate::Hz(h) if h < 1.0 => format!("{h:.2} HZ"),
            Rate::Hz(h) => format!("{h:.1} HZ"),
            Rate::Beats(b) => beats_label(b, bar),
        }
    }
}

/// A note length in words: 1/16, 1/8T, 1/4, 1 BAR, 4 BARS.
pub fn beats_label(b: f64, bar: f64) -> String {
    let bar = if bar > 0.0 { bar } else { 4.0 };
    if b >= bar - 1e-9 {
        let n = b / bar;
        if (n - n.round()).abs() < 1e-6 {
            let n = n.round() as u64;
            return if n == 1 {
                "1 BAR".into()
            } else {
                format!("{n} BARS")
            };
        }
    }
    let whole = b / 4.0;
    for d in [1u32, 2, 4, 8, 16, 32, 64] {
        if (whole * d as f64 - 1.0).abs() < 1e-6 {
            return format!("1/{d}");
        }
        if (whole * d as f64 * 1.5 - 1.0).abs() < 1e-6 {
            return format!("1/{d}T");
        }
        if (whole * d as f64 / 1.5 - 1.0).abs() < 1e-6 {
            return format!("1/{d}.");
        }
    }
    format!("{b:.2} BEATS")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind")]
pub enum ModKind {
    Lfo {
        shape: Shape,
        rate: Rate,
        /// 0..1 of a cycle.
        #[serde(default)]
        phase: f32,
        /// For the random shapes.
        #[serde(default)]
        seed: u32,
    },
    Drift {
        /// About how long one wander takes (seconds).
        secs: f32,
        #[serde(default)]
        seed: u32,
    },
    Follower {
        /// The track or bus whose level it follows.
        source: u32,
        attack_ms: f32,
        release_ms: f32,
        /// Added to the level before it is read (dB).
        #[serde(default)]
        gain_db: f32,
        /// 1 when the source is silent, 0 when it is loud.
        #[serde(default)]
        invert: bool,
    },
    Steps {
        /// -1..1 each.
        steps: Vec<f32>,
        /// One step lasts this long (beats).
        beats: f64,
        /// 0..1 of a step spent gliding to the next value.
        #[serde(default)]
        glide: f32,
    },
}

impl ModKind {
    pub fn word(&self) -> &'static str {
        match self {
            ModKind::Lfo { .. } => "LFO",
            ModKind::Drift { .. } => "DRIFT",
            ModKind::Follower { .. } => "FOLLOWER",
            ModKind::Steps { .. } => "STEPS",
        }
    }

    /// Whether it gives 0..1 (a follower) instead of -1..1.
    pub fn unipolar(&self) -> bool {
        matches!(self, ModKind::Follower { .. })
    }

    /// A new modulator's settings of this kind ("lfo", "drift",
    /// "follower" with its source, "steps").
    pub fn new_of(word: &str, source: u32, seed: u32) -> Option<ModKind> {
        Some(match word {
            "lfo" => ModKind::Lfo {
                shape: Shape::Sine,
                rate: Rate::Beats(8.0),
                phase: 0.0,
                seed,
            },
            "drift" => ModKind::Drift { secs: 20.0, seed },
            "follower" => ModKind::Follower {
                source,
                attack_ms: 10.0,
                release_ms: 250.0,
                gain_db: 0.0,
                invert: false,
            },
            "steps" => ModKind::Steps {
                steps: vec![1.0, 0.0, -0.5, 0.25, -1.0, 0.5, 0.0, -0.25],
                beats: 1.0,
                glide: 0.0,
            },
            _ => return None,
        })
    }
}

/// What a modulator moves, and how far (-1..1; negative turns it over).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModTarget {
    pub track: u32,
    pub target: Target,
    pub depth: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Modulator {
    pub id: u32,
    pub name: String,
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(flatten)]
    pub kind: ModKind,
    #[serde(default)]
    pub targets: Vec<ModTarget>,
}

fn yes() -> bool {
    true
}

/// A new target's depth: a quarter (6 dB) for levels, half for a pan,
/// 30 % for a plugin parameter.
pub fn default_depth(t: &Target) -> f32 {
    match t {
        Target::Volume | Target::Send(_) => 0.25,
        Target::Pan => 0.5,
        Target::Param(..) => 0.3,
    }
}

/// Whether a modulator that is on moves `target` of `track` (the "~"
/// beside a fader or an automation lane).
pub fn moved(p: &Project, track: u32, target: &Target) -> bool {
    p.mods.iter().any(|m| {
        m.on && m
            .targets
            .iter()
            .any(|t| t.track == track && &t.target == target)
    })
}

/// A name for a new modulator of `kind`: "LFO 1", "LFO 2", "DRIFT 1".
pub fn new_name(p: &Project, kind: &ModKind) -> String {
    let w = kind.word();
    let mut n = 1;
    while p.mods.iter().any(|m| m.name == format!("{w} {n}")) {
        n += 1;
    }
    format!("{w} {n}")
}

/// Whether the project's modulators can be played: every follower's
/// source exists, and no track hears itself through a follower (the
/// source must be worked out before the track it moves, so the busses and
/// the followers together may not go round in a circle).
pub fn check(p: &Project) -> Result<(), String> {
    let vca = |id: u32| {
        p.track(id)
            .is_some_and(|t| t.kind == crate::model::TrackKind::Vca)
    };
    for m in &p.mods {
        // 1.6.1: a VCA fader is no track in the engine (it only scales its
        // members), so it can be neither moved nor followed.
        if m.targets.iter().any(|t| vca(t.track)) {
            return Err(format!(
                "{}: a VCA fader cannot be modulated; modulate its tracks",
                m.name
            ));
        }
        if let ModKind::Follower { source, .. } = m.kind {
            if vca(source) {
                return Err(format!("{}: a VCA fader has no sound to follow", m.name));
            }
            if p.track(source).is_none() {
                return Err(format!("{}: the track it follows is gone", m.name));
            }
            if m.targets.iter().any(|t| t.track == source) {
                return Err(format!("{}: a track cannot follow itself", m.name));
            }
        }
        if let ModKind::Steps { steps, .. } = &m.kind {
            if steps.is_empty() || steps.len() > MAX_STEPS {
                return Err(format!("{}: 1 to {MAX_STEPS} steps", m.name));
            }
        }
    }
    if cycle(p) {
        return Err("That would make a circle: a track would follow its own sound".into());
    }
    Ok(())
}

/// The order edges: a feeder before the bus it plays or sends into, a
/// key source before the track it keys, a followed track before the
/// tracks its follower moves (by project index).
pub fn edges(p: &Project) -> Vec<Vec<usize>> {
    let idx = |id: u32| p.track_index(id);
    let mut e: Vec<Vec<usize>> = p
        .tracks
        .iter()
        .map(|t| {
            t.sends
                .iter()
                .filter_map(|s| idx(s.to))
                .chain(t.output.and_then(idx))
                .collect()
        })
        .collect();
    // 1.6.1 route: a key's source before the track whose effect it keys.
    for (j, t) in p.tracks.iter().enumerate() {
        for k in &t.x.keys {
            if let Some(s) = idx(k.from) {
                if !e[s].contains(&j) {
                    e[s].push(j);
                }
            }
        }
    }
    for m in p.mods.iter().filter(|m| m.on) {
        let ModKind::Follower { source, .. } = m.kind else {
            continue;
        };
        let Some(s) = idx(source) else { continue };
        for t in &m.targets {
            if let Some(j) = idx(t.track) {
                if !e[s].contains(&j) {
                    e[s].push(j);
                }
            }
        }
    }
    e
}

/// Whether `edges` go round in a circle.
pub fn cycle(p: &Project) -> bool {
    let e = edges(p);
    let n = e.len();
    let mut state = vec![0u8; n];
    fn visit(i: usize, e: &[Vec<usize>], s: &mut [u8]) -> bool {
        if s[i] == 1 {
            return true;
        }
        if s[i] == 2 {
            return false;
        }
        s[i] = 1;
        for &j in &e[i] {
            if visit(j, e, s) {
                return true;
            }
        }
        s[i] = 2;
        false
    }
    (0..n).any(|i| visit(i, &e, &mut state))
}

/// Whether any modulator that is on is a follower with a target (only
/// then the engine's order may change).
pub fn has_followers(p: &Project) -> bool {
    p.mods
        .iter()
        .any(|m| m.on && matches!(m.kind, ModKind::Follower { .. }) && !m.targets.is_empty())
}

/// The processing order with followers: `order` (project indices) kept
/// as it is wherever it can be, each followed track moved before the
/// tracks it moves. Busses still come after what feeds them. A circle
/// (which `check` refuses) keeps `order`.
pub fn reorder(p: &Project, order: &[usize]) -> Vec<usize> {
    let e = edges(p);
    let n = p.tracks.len();
    let rank: Vec<usize> = {
        let mut r = vec![usize::MAX; n];
        for (k, &i) in order.iter().enumerate() {
            r[i] = k;
        }
        r
    };
    let mut indeg = vec![0usize; n];
    for (i, out) in e.iter().enumerate() {
        if rank[i] == usize::MAX {
            continue;
        }
        for &j in out {
            if rank[j] != usize::MAX {
                indeg[j] += 1;
            }
        }
    }
    let mut done = vec![false; n];
    let mut out = Vec::with_capacity(order.len());
    while out.len() < order.len() {
        // The ready track that comes first in the old order.
        let next = order.iter().copied().find(|&i| !done[i] && indeg[i] == 0);
        let Some(i) = next else {
            return order.to_vec();
        };
        done[i] = true;
        out.push(i);
        for &j in &e[i] {
            if rank[j] != usize::MAX && indeg[j] > 0 {
                indeg[j] -= 1;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- the maths

/// A number from (seed, n) spread over -1..1 (the same every time).
#[inline]
pub fn hash11(seed: u32, n: i64) -> f32 {
    let mut x = (n as u64) ^ ((seed as u64) << 32) ^ 0x9e37_79b9_7f4a_7c15;
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    ((x >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
}

/// Smooth 0..1 (`3t² - 2t³`).
#[inline]
fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// The steep edges of SQUARE and RANDOM take this share of a cycle, so a
/// fader they move does not click.
const EDGE: f64 = 0.01;

/// An LFO's value (-1..1) after `cycles` cycles (phase included).
#[inline]
pub fn lfo(shape: Shape, cycles: f64, seed: u32) -> f32 {
    let n = cycles.floor();
    let x = cycles - n;
    match shape {
        Shape::Sine => (x * std::f64::consts::TAU).sin() as f32,
        Shape::Triangle => {
            // 0 at the start, up to 1 at a quarter, -1 at three quarters.
            let v = if x < 0.25 {
                4.0 * x
            } else if x < 0.75 {
                2.0 - 4.0 * x
            } else {
                4.0 * x - 4.0
            };
            v as f32
        }
        Shape::Square => {
            let e = |t: f64| (t / EDGE).clamp(0.0, 1.0);
            // Up over the first edge, down at the middle.
            let v = if x < 0.5 {
                -1.0 + 2.0 * e(x)
            } else {
                1.0 - 2.0 * e(x - 0.5)
            };
            v as f32
        }
        Shape::Saw => {
            // Rising -1..1, falling back over the last edge.
            if x > 1.0 - EDGE {
                (1.0 - 2.0 * (x - (1.0 - EDGE)) / EDGE) as f32
            } else {
                (-1.0 + 2.0 * x / (1.0 - EDGE)) as f32
            }
        }
        Shape::Random => {
            let now = hash11(seed, n as i64);
            if x < EDGE {
                let was = hash11(seed, n as i64 - 1);
                was + (now - was) * smooth((x / EDGE) as f32)
            } else {
                now
            }
        }
        Shape::Smooth => {
            let a = hash11(seed, n as i64);
            let b = hash11(seed, n as i64 + 1);
            a + (b - a) * smooth(x as f32)
        }
    }
}

/// DRIFT's value (-1..1) at `secs` seconds into the song: two layers of
/// smooth noise, the slow one about `period` seconds a wander.
#[inline]
pub fn drift(period: f32, secs: f64, seed: u32) -> f32 {
    let period = period.max(0.05) as f64;
    let layer = |p: f64, s: u32| {
        let t = secs / p;
        let n = t.floor();
        let x = (t - n) as f32;
        let a = hash11(s, n as i64);
        let b = hash11(s, n as i64 + 1);
        a + (b - a) * smooth(x)
    };
    let v = 0.7 * layer(period, seed) + 0.3 * layer(period / 2.7, seed.wrapping_add(0x5bd1));
    v.clamp(-1.0, 1.0)
}

/// STEPS' value at `beats` into the song.
#[inline]
pub fn steps(values: &[f32], step_beats: f64, glide: f32, beats: f64) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let t = beats / step_beats.max(1e-6);
    let n = t.floor();
    let x = (t - n) as f32;
    let len = values.len() as i64;
    let i = (n as i64).rem_euclid(len) as usize;
    let now = values[i];
    let g = glide.clamp(0.0, 1.0);
    if g > 0.0 && x > 1.0 - g {
        let next = values[(i + 1) % values.len()];
        now + (next - now) * smooth((x - (1.0 - g)) / g)
    } else {
        now
    }
}

/// An envelope follower's one-pole coefficients (attack, release) per
/// sample.
pub fn follower_coefs(attack_ms: f32, release_ms: f32, rate: f32) -> (f32, f32) {
    let c = |ms: f32| {
        let n = (ms.max(0.1) * 0.001 * rate).max(1.0);
        1.0 - (-1.0 / n).exp()
    };
    (c(attack_ms), c(release_ms))
}

/// A follower's value 0..1 from its envelope (linear level): 48 dB of
/// level read from silence (0) to full scale (1), after `gain_db`.
#[inline]
pub fn follower_value(env: f32, gain_db: f32, invert: bool) -> f32 {
    let db = 20.0 * env.max(1e-9).log10() + gain_db;
    let v = ((db + 48.0) / 48.0).clamp(0.0, 1.0);
    if invert {
        1.0 - v
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shapes_go_where_they_should() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(lfo(Shape::Sine, 0.0, 0), 0.0));
        assert!(near(lfo(Shape::Sine, 0.25, 0), 1.0));
        assert!(near(lfo(Shape::Sine, 0.75, 0), -1.0));
        assert!(near(lfo(Shape::Sine, 3.25, 0), 1.0));
        assert!(near(lfo(Shape::Triangle, 0.25, 0), 1.0));
        assert!(near(lfo(Shape::Triangle, 0.5, 0), 0.0));
        assert!(near(lfo(Shape::Triangle, 0.75, 0), -1.0));
        assert!(near(lfo(Shape::Square, 0.25, 0), 1.0));
        assert!(near(lfo(Shape::Square, 0.75, 0), -1.0));
        assert!(near(lfo(Shape::Saw, 0.0, 0), -1.0));
        assert!(lfo(Shape::Saw, 0.5, 0).abs() < 0.02);
        assert!(lfo(Shape::Saw, 0.98, 0) > 0.9);
        // Random holds a value through a cycle, a new one each cycle.
        let a = lfo(Shape::Random, 2.3, 7);
        assert!(near(a, lfo(Shape::Random, 2.9, 7)));
        assert!(!near(a, lfo(Shape::Random, 3.5, 7)));
        // Smooth random is continuous: no jump at a cycle edge.
        let (x, y) = (lfo(Shape::Smooth, 4.9999, 3), lfo(Shape::Smooth, 5.0001, 3));
        assert!((x - y).abs() < 1e-3);
        for s in SHAPES {
            for k in 0..1000 {
                let v = lfo(s, k as f64 * 0.0137, 11);
                assert!((-1.0..=1.0).contains(&v), "{s:?} {v}");
            }
        }
    }

    #[test]
    fn square_and_random_edges_are_short_ramps() {
        // Within the edge the square moves gradually, not in one jump.
        let a = lfo(Shape::Square, 0.5, 0);
        let b = lfo(Shape::Square, 0.5 + EDGE * 0.5, 0);
        let c = lfo(Shape::Square, 0.5 + EDGE, 0);
        assert!(a > b && b > c, "{a} {b} {c}");
    }

    #[test]
    fn drift_is_smooth_repeatable_and_in_range() {
        let a: Vec<f32> = (0..2000)
            .map(|k| drift(10.0, k as f64 * 0.05, 42))
            .collect();
        let b: Vec<f32> = (0..2000)
            .map(|k| drift(10.0, k as f64 * 0.05, 42))
            .collect();
        assert_eq!(a, b, "the same seed gives the same walk");
        let c: Vec<f32> = (0..2000)
            .map(|k| drift(10.0, k as f64 * 0.05, 43))
            .collect();
        assert_ne!(a, c, "another seed another walk");
        assert!(a.iter().all(|v| (-1.0..=1.0).contains(v)));
        // Smooth: neighbours 50 ms apart differ little for a 10 s drift.
        let most = a
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(most < 0.05, "{most}");
        // It wanders: it covers a fair part of the range in 100 s.
        let (lo, hi) = a
            .iter()
            .fold((1.0f32, -1.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi - lo > 0.5, "{lo} {hi}");
    }

    #[test]
    fn steps_play_in_order_and_glide() {
        let v = [1.0, -1.0, 0.5];
        assert_eq!(steps(&v, 1.0, 0.0, 0.5), 1.0);
        assert_eq!(steps(&v, 1.0, 0.0, 1.5), -1.0);
        assert_eq!(steps(&v, 1.0, 0.0, 2.5), 0.5);
        assert_eq!(steps(&v, 1.0, 0.0, 3.5), 1.0);
        // Gliding over the last half of a step: half way into the glide
        // is half way to the next value.
        let g = steps(&v, 1.0, 0.5, 0.75);
        assert!((g - 0.0).abs() < 1e-4, "{g}");
    }

    #[test]
    fn follower_attack_and_release() {
        let rate = 48000.0;
        let (a, r) = follower_coefs(10.0, 200.0, rate);
        // A full-scale signal reaches about 63 % of its level in the attack.
        let mut env = 0.0f32;
        for _ in 0..480 {
            env += (1.0 - env) * a;
        }
        assert!((env - 0.632).abs() < 0.01, "{env}");
        // And falls to about 37 % in the release.
        let mut e = 1.0f32;
        for _ in 0..9600 {
            e += (0.0 - e) * r;
        }
        assert!((e - 0.368).abs() < 0.01, "{e}");
        assert_eq!(follower_value(1.0, 0.0, false), 1.0);
        assert_eq!(follower_value(0.0, 0.0, false), 0.0);
        assert!((follower_value(db(-24.0), 0.0, false) - 0.5).abs() < 1e-4);
        assert!((follower_value(db(-24.0), 0.0, true) - 0.5).abs() < 1e-4);
        assert_eq!(follower_value(1.0, 0.0, true), 0.0);
    }

    fn db(d: f32) -> f32 {
        10f32.powf(d / 20.0)
    }

    #[test]
    fn labels_name_note_lengths() {
        assert_eq!(beats_label(0.25, 4.0), "1/16");
        assert_eq!(beats_label(1.0, 4.0), "1/4");
        assert_eq!(beats_label(4.0, 4.0), "1 BAR");
        assert_eq!(beats_label(8.0, 4.0), "2 BARS");
        assert_eq!(beats_label(3.0, 3.0), "1 BAR");
        assert_eq!(beats_label(1.0 / 3.0 * 2.0, 4.0), "1/4T");
        assert_eq!(beats_label(1.5, 4.0), "1/4.");
        assert_eq!(Rate::Hz(0.25).label(4.0), "0.25 HZ");
    }
}
