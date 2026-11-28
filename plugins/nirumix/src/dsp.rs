//! The corrective section on the track itself: Trim, a 24 dB/oct
//! high-pass, a 4-band EQ (bells, band 1 and 4 also shelves), Unmask (a
//! dynamic bell that dips this track while a higher-priority track is
//! active in the same band), and stereo width with mono bass.
//!
//! It also measures ten octave bands (31 Hz to 16 kHz) of its own signal
//! after the EQ, at block rate, which other instances read for their
//! Unmask and this one uses to judge how loud it is in the Unmask band.
//!
//! Everything is smoothed per 32-sample step, so automation and applied
//! suggestions never click. "Fixes" off moves every setting smoothly to
//! neutral.
use crate::analysis::Bq;
use crate::params::*;
use crate::registry::{fast_freq, fast_interp, FAST};
use niruaudio::dsp::{db_to_gain, Biquad, Shape};

const STEP: usize = 32;
/// Unmask: full dip when the key is at most this far below this track.
const DUCK_FULL_DB: f32 = 6.0;
/// No dip when the key is this far below.
const DUCK_NONE_DB: f32 = 24.0;
/// Keys quieter than this never duck.
const KEY_GATE_DB: f32 = -60.0;

/// How much Unmask dips (0..1) for a key level and this track's level in
/// the band (both dB).
pub fn duck_amount(key_db: f32, own_db: f32) -> f32 {
    if key_db < KEY_GATE_DB || own_db < -80.0 {
        return 0.0;
    }
    ((key_db - own_db + DUCK_NONE_DB) / (DUCK_NONE_DB - DUCK_FULL_DB)).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct Band {
    f: f32,
    g: f32,
    q: f32,
    shelf: bool,
    designed: (f32, f32, f32, bool),
    bq: [Biquad; 2],
}

impl Band {
    fn new(f: f32) -> Band {
        Band {
            f,
            g: 0.0,
            q: 1.0,
            shelf: false,
            designed: (0.0, 99.0, 0.0, false),
            bq: [Biquad::default(); 2],
        }
    }
}

pub struct Chain {
    sr: f32,
    a: f32,
    a_attack: f32,
    a_release: f32,
    env_attack: f32,
    env_release: f32,
    trim: f32,
    hpf_f: f32,
    hpf_designed: f32,
    hpf: [[Biquad; 2]; 2],
    bands: [Band; 4],
    unm_f: f32,
    unm_q: f32,
    unm_depth: f32,
    unm: Band,
    duck: f32,
    width: f32,
    mono_f: f32,
    mono_designed: f32,
    mono: [Biquad; 2],
    fast: [Bq; FAST],
    fast_env: [f32; FAST],
    /// The fast band levels in dB, after the last block.
    pub fast_db: [f32; FAST],
    /// The current Unmask dip in dB (positive).
    pub duck_db: f32,
}

fn smooth_log(cur: f32, target: f32, a: f32) -> f32 {
    let r = (target / cur.max(1e-3)).max(1e-6);
    if (r - 1.0).abs() < 1e-4 {
        target
    } else {
        cur * r.powf(a)
    }
}

fn smooth(cur: f32, target: f32, a: f32, snap: f32) -> f32 {
    let v = cur + (target - cur) * a;
    if (v - target).abs() < snap {
        target
    } else {
        v
    }
}

impl Chain {
    pub fn new(sr: f32) -> Chain {
        let sr = sr.max(8000.0);
        let k = |ms: f32| 1.0 - (-(STEP as f32) / (ms * 0.001 * sr)).exp();
        let fast = std::array::from_fn(|i| Bq::bandpass(sr, fast_freq(i), 1.414));
        Chain {
            sr,
            a: k(25.0),
            a_attack: k(10.0),
            a_release: k(150.0),
            env_attack: k(5.0),
            env_release: k(50.0),
            trim: 1.0,
            hpf_f: 20.0,
            hpf_designed: 0.0,
            hpf: [[Biquad::default(); 2]; 2],
            bands: std::array::from_fn(|b| Band::new(EQ_DEFAULT_HZ[b])),
            unm_f: 1000.0,
            unm_q: 1.2,
            unm_depth: 0.0,
            unm: Band::new(1000.0),
            duck: 0.0,
            width: 1.0,
            mono_f: 20.0,
            mono_designed: 0.0,
            mono: [Biquad::default(); 2],
            fast,
            fast_env: [0.0; FAST],
            fast_db: [crate::analysis::FLOOR_DB; FAST],
            duck_db: 0.0,
        }
    }

    pub fn reset(&mut self) {
        let sr = self.sr;
        *self = Chain::new(sr);
    }

    /// The own level in the Unmask band (dB, from the fast bands).
    pub fn own_level(&self, f: f32) -> f32 {
        fast_interp(|k| self.fast_db[k], f)
    }

    /// Process in place. `key_db` is the loudest higher-priority track's
    /// level at the Unmask frequency (from the registry).
    pub fn process(&mut self, v: &[f32], key_db: f32, l: &mut [f32], r: &mut [f32]) {
        let on = v[FIXES] >= 0.5;
        let n = l.len().min(r.len());
        let mut start = 0;
        while start < n {
            let end = (start + STEP).min(n);
            self.step(v, on, key_db, &mut l[start..end], &mut r[start..end]);
            start = end;
        }
        for k in 0..FAST {
            self.fast_db[k] = if self.fast_env[k] > 1e-12 {
                10.0 * (2.0 * self.fast_env[k]).log10()
            } else {
                crate::analysis::FLOOR_DB
            };
        }
        self.duck_db = self.unm_depth * self.duck;
    }

    fn step(&mut self, v: &[f32], on: bool, key_db: f32, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let a = self.a;
        let len = l.len();
        // Targets ("Fixes" off: neutral).
        let pick = |i: usize, neutral: f32| if on { v[i] } else { neutral };
        // Trim, interpolated per sample.
        let g0 = self.trim;
        let g1 = smooth(g0, db_to_gain(pick(TRIM, 0.0)), a, 1e-6);
        self.trim = g1;
        // High-pass.
        let hpf_t = pick(HPF, 20.0);
        self.hpf_f = smooth_log(self.hpf_f, hpf_t, a);
        let hpf_on = self.hpf_f > 20.5;
        if hpf_on && (self.hpf_f / self.hpf_designed - 1.0).abs() > 1e-4 {
            for ch in self.hpf.iter_mut() {
                ch[0].design(Shape::HighPass, sr, self.hpf_f, 0.541_196_1, 0.0);
                ch[1].design(Shape::HighPass, sr, self.hpf_f, 1.306_563, 0.0);
            }
            self.hpf_designed = self.hpf_f;
        }
        // EQ.
        let mut eq_on = [false; 4];
        for (b, on_b) in eq_on.iter_mut().enumerate() {
            let (fi, gi, qi) = eq_params(b);
            let band = &mut self.bands[b];
            band.f = smooth_log(band.f, v[fi], a);
            band.g = smooth(band.g, pick(gi, 0.0), a, 0.005);
            band.q = smooth_log(band.q, v[qi], a);
            band.shelf = match b {
                0 => v[EQ1_SHELF] >= 0.5,
                3 => v[EQ4_SHELF] >= 0.5,
                _ => false,
            };
            *on_b = band.g.abs() > 0.004;
            let want = (band.f, band.g, band.q, band.shelf);
            if *on_b && want != band.designed {
                let shape = match (b, band.shelf) {
                    (0, true) => Shape::LowShelf,
                    (3, true) => Shape::HighShelf,
                    _ => Shape::Peak,
                };
                let q = if band.shelf { band.q.min(2.0) } else { band.q };
                for bq in band.bq.iter_mut() {
                    bq.design(shape, sr, band.f, q, band.g);
                }
                band.designed = want;
            }
        }
        // Width and mono bass.
        let w_t = pick(WIDTH, 100.0) * 0.01;
        let w0 = self.width;
        let w1 = smooth(w0, w_t, a, 1e-4);
        self.width = w1;
        self.mono_f = smooth_log(self.mono_f, pick(MONO_BASS, 20.0), a);
        let mono_on = self.mono_f > 20.5;
        if mono_on && (self.mono_f / self.mono_designed - 1.0).abs() > 1e-4 {
            self.mono[0].design(Shape::HighPass, sr, self.mono_f, 0.541_196_1, 0.0);
            self.mono[1].design(Shape::HighPass, sr, self.mono_f, 1.306_563, 0.0);
            self.mono_designed = self.mono_f;
        }
        let ms = mono_on || (w0 - 1.0).abs() > 1e-4 || (w1 - 1.0).abs() > 1e-4;
        // Unmask: the dip follows the key (fast attack, slow release).
        self.unm_f = smooth_log(self.unm_f, v[UNMASK_FREQ], a);
        self.unm_q = smooth_log(self.unm_q, v[UNMASK_Q], a);
        self.unm_depth = smooth(self.unm_depth, pick(UNMASK, 0.0), a, 0.005);
        let target = if self.unm_depth > 0.01 {
            duck_amount(key_db, self.own_level(self.unm_f))
        } else {
            0.0
        };
        let k = if target > self.duck {
            self.a_attack
        } else {
            self.a_release
        };
        self.duck = smooth(self.duck, target, k, 1e-4);
        let dip = self.unm_depth * self.duck;
        let unm_on = dip > 0.01;
        if unm_on {
            let want = (self.unm_f, -dip, self.unm_q, false);
            if want != self.unm.designed {
                for bq in self.unm.bq.iter_mut() {
                    bq.design(Shape::Peak, sr, self.unm_f, self.unm_q, -dip);
                }
                self.unm.designed = want;
            }
        }
        // Sections that are off start again from rest when they come on.
        if !hpf_on {
            self.hpf.iter_mut().flatten().for_each(Biquad::reset);
        }
        if !mono_on {
            self.mono.iter_mut().for_each(Biquad::reset);
        }
        if !unm_on {
            self.unm.bq.iter_mut().for_each(Biquad::reset);
        }
        for (b, band) in self.bands.iter_mut().enumerate() {
            if !eq_on[b] {
                band.bq.iter_mut().for_each(Biquad::reset);
            }
        }
        let inv = 1.0 / len.max(1) as f32;
        let mut acc = [0.0f32; FAST];
        for i in 0..len {
            let t = (i + 1) as f32 * inv;
            let g = g0 + (g1 - g0) * t;
            let (mut x, mut y) = (l[i] * g, r[i] * g);
            if hpf_on {
                x = {
                    let t = self.hpf[0][0].tick(x);
                    self.hpf[0][1].tick(t)
                };
                y = {
                    let t = self.hpf[1][0].tick(y);
                    self.hpf[1][1].tick(t)
                };
            }
            for (b, band) in self.bands.iter_mut().enumerate() {
                if eq_on[b] {
                    x = band.bq[0].tick(x);
                    y = band.bq[1].tick(y);
                }
            }
            let m = 0.5 * (x + y);
            for (k, f) in self.fast.iter_mut().enumerate() {
                let o = f.tick(m);
                acc[k] += o * o;
            }
            if unm_on {
                x = self.unm.bq[0].tick(x);
                y = self.unm.bq[1].tick(y);
            }
            if ms {
                let w = w0 + (w1 - w0) * t;
                let m = 0.5 * (x + y);
                let mut s = 0.5 * (x - y);
                if mono_on {
                    s = {
                        let t = self.mono[0].tick(s);
                        self.mono[1].tick(t)
                    };
                }
                s *= w;
                x = m + s;
                y = m - s;
            }
            l[i] = x;
            r[i] = y;
        }
        for k in 0..FAST {
            let p = acc[k] * inv;
            let e = &mut self.fast_env[k];
            let c = if p > *e {
                self.env_attack
            } else {
                self.env_release
            };
            *e += (p - *e) * c;
            if !e.is_finite() {
                *e = 0.0;
            }
        }
    }
}
