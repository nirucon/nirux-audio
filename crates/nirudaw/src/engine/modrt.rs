//! 1.6.1 mod: modulators on the audio thread (see `crate::modulate`).
//!
//! Modulators are worked out on the song's `AUTO_STEP` grid (every 32
//! samples, absolute): a slice holds the values at the grid points from
//! the one at or before its start to the one at or after its end. Between
//! two points a value runs in a straight line, read from the absolute
//! sample, so a fader, pan or send moves the same at any block size and
//! in any render. LFO, DRIFT and STEPS are worked out from the song
//! position (stopped: from a free running clock); a FOLLOWER's row is
//! written by the track it follows while that track is processed (the
//! program puts it before the tracks it moves) and runs one grid step
//! (0.7 ms) behind its envelope, so it never needs a sample not heard yet.
//! Plugin parameters get a value at the slice start and at every grid
//! point (`MOD_EVENT`), like automation.
use super::program::{PTarget, AUTO_STEP, BLOCK};
use super::rt::AF;
use crate::modulate::{self, Shape, MAX_MODS};
use crate::tempo::TempoMap;

/// The most grid points of a slice.
pub const MAXP: usize = BLOCK / AUTO_STEP + 3;
const STEP: i64 = AUTO_STEP as i64;

#[derive(Clone, Debug)]
pub enum PKind {
    Lfo {
        shape: Shape,
        /// Cycles a second, or (None) a cycle every `beats`.
        hz: Option<f64>,
        beats: f64,
        phase: f64,
        seed: u32,
    },
    Drift {
        secs: f32,
        seed: u32,
    },
    /// Written by the followed track (`PFollow`).
    Follow,
    Steps {
        values: [f32; modulate::MAX_STEPS],
        n: usize,
        beats: f64,
        glide: f32,
    },
}

#[derive(Clone, Debug)]
pub struct PMod {
    pub id: u32,
    pub kind: PKind,
}

/// One modulated target of a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PModT {
    /// Index into `Program::mods`.
    pub m: usize,
    pub target: PTarget,
    pub depth: f32,
}

/// A follower the track drives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PFollow {
    pub m: usize,
    pub att: f32,
    pub rel: f32,
    pub gain_db: f32,
    pub invert: bool,
}

/// The values of every modulator at the grid points of this slice. The
/// rows are atomics (relaxed: plain loads and stores on x86 and ARM)
/// because a follower's row is written by the thread that processes the
/// followed track while other threads read other rows; the tracks'
/// `wait` (an acquire and release on the mixed count) orders writer and
/// readers.
pub struct ModRows {
    /// The slice: where it starts on the clock and how long it is.
    pub pos: i64,
    pub len: usize,
    /// The first grid point's index (`grid * AUTO_STEP` <= `pos`).
    pub grid: i64,
    /// Grid points in this slice's rows.
    pub n: usize,
    /// `MAX_MODS` rows of `MAXP` values.
    v: Box<[AF]>,
    /// Followers: the envelope, its value at the last grid point and the
    /// one before (carried into the next slice).
    env: Box<[AF]>,
    last: Box<[AF]>,
    prev: Box<[AF]>,
    /// The modulator each row belongs to (a new program with other
    /// modulators starts them again).
    ids: [u32; MAX_MODS],
    /// The clock while stopped (samples).
    pub free: i64,
}

impl ModRows {
    pub fn new() -> Box<ModRows> {
        let row = |n: usize| (0..n).map(|_| AF::default()).collect::<Box<[AF]>>();
        Box::new(ModRows {
            pos: 0,
            len: 0,
            grid: 0,
            n: 0,
            v: row(MAX_MODS * MAXP),
            env: row(MAX_MODS),
            last: row(MAX_MODS),
            prev: row(MAX_MODS),
            ids: [0; MAX_MODS],
            free: 0,
        })
    }

    /// Modulator `m`'s value at grid point `p` of the slice.
    #[inline]
    pub fn get(&self, m: usize, p: usize) -> f32 {
        self.v[m * MAXP + p].get()
    }

    #[inline]
    fn put(&self, m: usize, p: usize, x: f32) {
        if p < MAXP {
            self.v[m * MAXP + p].set(x)
        }
    }

    /// The grid of a slice of `len` at clock sample `pos`.
    pub fn points(&mut self, pos: i64, len: usize) {
        self.pos = pos;
        self.len = len;
        self.grid = pos.div_euclid(STEP);
        let end = (pos + len as i64 + STEP - 1).div_euclid(STEP);
        self.n = ((end - self.grid + 1) as usize).clamp(2, MAXP);
    }

    /// Grid point `p`'s clock sample.
    #[inline]
    pub fn sample(&self, p: usize) -> i64 {
        (self.grid + p as i64) * STEP
    }

    /// Where in the rows offset `k` of the slice is: (point, 0..1 to the
    /// next), from the absolute sample.
    #[inline]
    pub fn place(&self, k: usize) -> (usize, f32) {
        let s = self.pos + k as i64;
        let i = (s.div_euclid(STEP) - self.grid) as usize;
        let f = s.rem_euclid(STEP) as f32 / STEP as f32;
        (i.min(self.n.saturating_sub(2)), f)
    }

    /// Work out the modulators that do not follow a track for a slice of
    /// `len` frames at `pos` (stopped: at the free clock). Allocation-free.
    pub fn step(
        &mut self,
        mods: &[PMod],
        tm: &TempoMap,
        rate: f32,
        pos: i64,
        len: usize,
        rolling: bool,
    ) {
        let base = if rolling { pos } else { self.free };
        if !rolling {
            self.free += len as i64;
        }
        self.points(base, len);
        let n = self.n;
        for (j, m) in mods.iter().enumerate().take(MAX_MODS) {
            if self.ids[j] != m.id {
                self.ids[j] = m.id;
                for a in [&self.env[j], &self.last[j], &self.prev[j]] {
                    a.set(0.0);
                }
                for p in 0..MAXP {
                    self.put(j, p, 0.0);
                }
            }
            for p in 0..n {
                let s = self.sample(p);
                let x = match &m.kind {
                    PKind::Follow => break,
                    PKind::Lfo {
                        shape,
                        hz,
                        beats,
                        phase,
                        seed,
                    } => {
                        let cycles = match hz {
                            Some(h) => s as f64 / rate as f64 * h,
                            None => tm.sample_to_beat(s.max(0) as f64) / beats.max(1e-6),
                        } + phase;
                        modulate::lfo(*shape, cycles, *seed)
                    }
                    PKind::Drift { secs, seed } => {
                        modulate::drift(*secs, s as f64 / rate as f64, *seed)
                    }
                    PKind::Steps {
                        values,
                        n: count,
                        beats,
                        glide,
                    } => {
                        let b = tm.sample_to_beat(s.max(0) as f64);
                        modulate::steps(&values[..*count], *beats, *glide, b)
                    }
                };
                self.put(j, p, x);
            }
        }
    }

    /// A follower `f` over this slice's (pre-fader) signal. Its row's
    /// point `p` holds the envelope's value at grid point `p - 1` (one
    /// grid step behind). Only the followed track's thread calls it for
    /// `f.m`.
    pub fn follow(&self, f: &PFollow, l: &[f32], r: &[f32]) {
        let m = f.m;
        if m >= MAX_MODS {
            return;
        }
        let val = |e: f32| modulate::follower_value(e, f.gain_db, f.invert);
        let mut env = self.env[m].get();
        let (mut last, mut prev) = (self.last[m].get(), self.prev[m].get());
        let on_grid = self.pos.rem_euclid(STEP) == 0;
        if !on_grid {
            // Points 0 and 1: grid points before the slice (prev, last).
            self.put(m, 0, prev);
            self.put(m, 1, last);
        } else {
            self.put(m, 0, last);
        }
        let len = l.len().min(r.len()).min(self.len);
        for k in 0..len {
            let s = self.pos + k as i64;
            if s.rem_euclid(STEP) == 0 {
                let g = val(env);
                prev = last;
                last = g;
                let p = (s.div_euclid(STEP) - self.grid) as usize + 1;
                self.put(m, p, g);
            }
            let x = l[k].abs().max(r[k].abs());
            let c = if x > env { f.att } else { f.rel };
            env += (x - env) * c;
        }
        // An envelope this low is silence (and no denormals).
        if env < 1e-9 {
            env = 0.0;
        }
        self.env[m].set(env);
        self.last[m].set(last);
        self.prev[m].set(prev);
    }

    /// The summed offset (times `scale`) of `target` at every grid point
    /// from a track's `mods`; false when nothing moves it.
    #[inline]
    pub fn sum(&self, mods: &[PModT], target: PTarget, scale: f32, out: &mut [f32; MAXP]) -> bool {
        let mut any = false;
        for mt in mods.iter().filter(|m| m.target == target && m.m < MAX_MODS) {
            if !any {
                out[..self.n].fill(0.0);
                any = true;
            }
            let d = mt.depth * scale;
            for (p, o) in out.iter_mut().enumerate().take(self.n) {
                *o += d * self.get(mt.m, p);
            }
        }
        any
    }

    /// `v` (grid point values) at offset `k` of the slice.
    #[inline]
    pub fn line(&self, v: &[f32; MAXP], k: usize) -> f32 {
        let (i, f) = self.place(k);
        v[i] + (v[i + 1] - v[i]) * f
    }
}

/// The parameter events of slot `slot` from the track's modulators: the
/// summed normalised offset at the slice start and at every grid point
/// in it, as `MOD_EVENT`s.
pub fn param_events(
    rows: &ModRows,
    mods: &[PModT],
    slot: usize,
    events: &mut Vec<(usize, usize, f32)>,
) {
    for (i, mt) in mods.iter().enumerate() {
        let PTarget::Param(s, p) = mt.target else {
            continue;
        };
        if s != slot || mods[..i].iter().any(|o| o.target == mt.target) {
            continue;
        }
        let value = |k: usize| {
            let (pt, f) = rows.place(k);
            let mut d = 0.0;
            for o in mods
                .iter()
                .filter(|o| o.target == mt.target && o.m < MAX_MODS)
            {
                let (a, b) = (rows.get(o.m, pt), rows.get(o.m, pt + 1));
                d += o.depth * (a + (b - a) * f);
            }
            d
        };
        let mut k = 0usize;
        while k < rows.len {
            if events.len() < events.capacity() {
                events.push((k, p | niruaudio::plugin::MOD_EVENT, value(k)));
            }
            let s = rows.pos + k as i64;
            let next = (s.div_euclid(STEP) + 1) * STEP;
            k += (next - s) as usize;
        }
    }
}

/// `mods` of a track have a target of this kind.
pub fn has(mods: &[PModT], f: impl Fn(PTarget) -> bool) -> bool {
    mods.iter().any(|m| f(m.target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_covers_the_slice() {
        let mut r = ModRows::new();
        r.points(10, 100);
        assert_eq!((r.grid, r.n), (0, 5));
        assert_eq!(r.sample(0), 0);
        assert_eq!(r.sample(4), 128);
        assert_eq!(r.place(0), (0, 10.0 / 32.0));
        assert_eq!(r.place(22), (1, 0.0));
        r.points(0, 64);
        assert_eq!((r.grid, r.n), (0, 3));
        assert_eq!(r.place(63).0, 1);
        r.points(-5, 1024);
        assert!(r.n <= MAXP);
        r.points(7, BLOCK);
        assert!(r.n <= MAXP, "{}", r.n);
    }

    #[test]
    fn a_line_reads_the_same_whatever_the_slice() {
        let mut v = [0.0f32; MAXP];
        // Values at grid points 0, 32, 64, 96: 0, 1, 0, 1.
        let mut r = ModRows::new();
        r.points(0, 96);
        v[..4].copy_from_slice(&[0.0, 1.0, 0.0, 1.0]);
        let whole: Vec<f32> = (0..96).map(|k| r.line(&v, k)).collect();
        assert!((whole[16] - 0.5).abs() < 1e-6);
        // A slice from 40: grid from 32.
        r.points(40, 50);
        let mut w = [0.0f32; MAXP];
        w[..3].copy_from_slice(&[1.0, 0.0, 1.0]);
        for k in 0..50 {
            assert_eq!(r.line(&w, k), whole[40 + k], "{k}");
        }
    }

    #[test]
    fn a_follower_rises_with_its_source() {
        let mut r = ModRows::new();
        r.points(0, 256);
        let f = PFollow {
            m: 0,
            att: 0.5,
            rel: 0.001,
            gain_db: 0.0,
            invert: false,
        };
        let loud = vec![1.0f32; 256];
        r.follow(&f, &loud, &loud);
        assert_eq!(r.get(0, 0), 0.0);
        assert_eq!(r.get(0, 1), 0.0);
        assert!(r.get(0, r.n - 1) > 0.99);
        r.points(256, 256);
        let quiet = vec![0.0f32; 256];
        r.follow(&f, &quiet, &quiet);
        // Releasing slowly: still high, falling.
        let (a, b) = (r.get(0, 1), r.get(0, r.n - 1));
        assert!(b < a && b > 0.9, "{a} {b}");
    }
}
