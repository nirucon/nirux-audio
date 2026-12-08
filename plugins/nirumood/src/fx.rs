//! The small effects after the voices: an analog chorus or string
//! ensemble (modulated taps like a bucket-brigade chip), a dark tape/BBD
//! echo synced to the tempo, a plate or hall space (a small Hadamard
//! feedback network), the output level and a soft limiter. Lines are
//! allocated in `new`; nothing allocates while playing.
// The network walks small parallel arrays by line index.
#![allow(clippy::needless_range_loop)]
use crate::dsp::{ceiling, sin_t, soft};
use niruaudio::dsp::time_coef;

/// A one-pole smoother for a value read per sample.
#[derive(Clone, Copy, Debug)]
struct Sm {
    v: f32,
    a: f32,
}

impl Sm {
    fn new(v: f32, a: f32) -> Self {
        Sm { v, a }
    }
    #[inline]
    fn next(&mut self, t: f32) -> f32 {
        self.v += (t - self.v) * self.a;
        if (t - self.v).abs() < 1e-6 {
            self.v = t;
        }
        self.v
    }
}

/// The effect settings in engine units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxParams {
    /// 0 off, 1 chorus, 2 ensemble.
    pub chorus: usize,
    pub chorus_mix: f32,
    pub delay_s: f32,
    pub delay_fb: f32,
    pub delay_mix: f32,
    pub hall: bool,
    pub space_s: f32,
    pub space_mix: f32,
    pub out_gain: f32,
    pub limiter: bool,
}

#[inline]
fn tap(buf: &[f32], w: usize, d: f32, mask: usize) -> f32 {
    let di = d as usize;
    let f = d - di as f32;
    let a = buf[w.wrapping_sub(di) & mask];
    let b = buf[w.wrapping_sub(di + 1) & mask];
    a + (b - a) * f
}

// ------------------------------------------------------------ chorus

struct Chorus {
    buf: [Box<[f32]>; 2],
    mask: usize,
    w: usize,
    ph: f32,
    ph_fast: f32,
    mix: Sm,
    lp: [f32; 2],
    lp_a: f32,
    cleared: bool,
    sr: f32,
    /// Chorus (0) to Ensemble (1), crossfaded over 20 ms: switching the
    /// mode moves every tap, which would jump.
    ens: Sm,
}

impl Chorus {
    fn new(sr: f32) -> Self {
        let n = ((0.04 * sr) as usize).next_power_of_two();
        Chorus {
            buf: [
                vec![0.0; n].into_boxed_slice(),
                vec![0.0; n].into_boxed_slice(),
            ],
            mask: n - 1,
            w: 0,
            ph: 0.0,
            ph_fast: 0.0,
            mix: Sm::new(0.0, time_coef(sr, 20.0)),
            lp: [0.0; 2],
            // The bucket-brigade's dull top.
            lp_a: 1.0 - (-std::f32::consts::TAU * 7000.0f32.min(0.45 * sr) / sr).exp(),
            cleared: true,
            sr,
            ens: Sm::new(0.0, time_coef(sr, 20.0)),
        }
    }

    fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        self.lp = [0.0; 2];
    }

    fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        let target = if p.chorus == 0 { 0.0 } else { p.chorus_mix };
        if target <= 0.0 && self.mix.v <= 0.0 {
            if !self.cleared {
                self.reset();
                self.cleared = true;
            }
            return;
        }
        let ms = self.sr * 0.001;
        let ens_to = if p.chorus == 2 { 1.0 } else { 0.0 };
        if self.cleared {
            self.ens.v = ens_to;
        }
        self.cleared = false;
        let inc_fast = 5.8 / self.sr;
        let mask = self.mask;
        for i in 0..l.len() {
            let (xl, xr) = (l[i], r[i]);
            let w = self.w;
            // The chip sees the mono sum, like the classic units.
            let mono = 0.5 * (xl + xr);
            for c in 0..2 {
                self.lp[c] += self.lp_a * (mono - self.lp[c]);
                self.buf[c][w & mask] = self.lp[c];
            }
            let m = self.mix.next(target);
            let e = self.ens.next(ens_to);
            // The sweep rate glides with the mode (0.42 Hz to 0.55 Hz).
            self.ph = (self.ph + (0.42 + 0.13 * e) / self.sr).fract();
            self.ph_fast = (self.ph_fast + inc_fast).fract();
            let ensemble = |this: &Self| {
                let mut s = [0.0f32; 2];
                for (c, acc) in s.iter_mut().enumerate() {
                    for j in 0..3 {
                        let o = j as f32 / 3.0 + c as f32 / 6.0;
                        let d =
                            8.0 + 2.4 * sin_t(this.ph + o) + 0.35 * sin_t(this.ph_fast + o * 1.7);
                        *acc += tap(&this.buf[c], w, d * ms, mask);
                    }
                }
                (s[0] * 0.4, s[1] * 0.4)
            };
            let chorus = |this: &Self| {
                let a = tap(&this.buf[0], w, (7.5 + 3.2 * sin_t(this.ph)) * ms, mask);
                let b = tap(
                    &this.buf[1],
                    w,
                    (7.5 + 3.2 * sin_t(this.ph + 0.5)) * ms,
                    mask,
                );
                (a, b)
            };
            let (wl, wr) = if e >= 1.0 - 1e-6 {
                ensemble(self)
            } else if e <= 1e-6 {
                chorus(self)
            } else {
                let (el, er) = ensemble(self);
                let (cl, cr) = chorus(self);
                (cl + e * (el - cl), cr + e * (er - cr))
            };
            self.w = w.wrapping_add(1);
            let k = 0.7 * m;
            l[i] = xl * (1.0 - 0.3 * m) + wl * k;
            r[i] = xr * (1.0 - 0.3 * m) + wr * k;
        }
    }
}

// ------------------------------------------------------------ echo

struct Delay {
    buf: [Box<[f32]>; 2],
    len: usize,
    w: usize,
    time: f32,
    lp: [[f32; 2]; 2],
    hp: [f32; 2],
    mix: Sm,
    fb: Sm,
    time_a: f32,
    lp_a: f32,
    hp_a: f32,
    wow: f32,
    primed: bool,
    cleared: bool,
    /// What goes into the line fades in after it was cleared, so the
    /// first echo does not start with a step.
    wgain: f32,
    sr: f32,
}

impl Delay {
    pub const MAX_S: f32 = 4.0;

    fn new(sr: f32) -> Self {
        let len = (Self::MAX_S * sr) as usize + 16;
        Delay {
            buf: [
                vec![0.0; len].into_boxed_slice(),
                vec![0.0; len].into_boxed_slice(),
            ],
            len,
            w: 0,
            time: 0.0,
            lp: [[0.0; 2]; 2],
            hp: [0.0; 2],
            mix: Sm::new(0.0, time_coef(sr, 20.0)),
            fb: Sm::new(0.3, time_coef(sr, 20.0)),
            time_a: time_coef(sr, 150.0),
            lp_a: 1.0 - (-std::f32::consts::TAU * 3200.0f32.min(0.45 * sr) / sr).exp(),
            hp_a: 1.0 - (-std::f32::consts::TAU * 120.0 / sr).exp(),
            wow: 0.0,
            primed: false,
            cleared: true,
            // The line starts empty: the first echo fades in too.
            wgain: 0.0,
            sr,
        }
    }

    fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        self.lp = [[0.0; 2]; 2];
        self.hp = [0.0; 2];
    }

    #[inline]
    fn read(&self, c: usize, d: f32) -> f32 {
        let di = d as usize;
        let f = d - di as f32;
        let at = |k: usize| {
            let idx = if self.w >= k {
                self.w - k
            } else {
                self.w + self.len - k
            };
            self.buf[c][idx]
        };
        let a = at(di);
        let b = at(di + 1);
        a + (b - a) * f
    }

    fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        let target = (p.delay_s * self.sr).clamp(4.0, (self.len - 8) as f32);
        if !self.primed {
            self.time = target;
            self.primed = true;
        }
        if p.delay_mix <= 0.0 && self.mix.v <= 0.0 {
            self.time = target;
            if !self.cleared {
                self.reset();
                self.cleared = true;
                // The next start fades its input in (no step into the line).
                self.wgain = 0.0;
            }
            return;
        }
        self.cleared = false;
        let wg_step = 1.0 / (0.01 * self.sr);
        let wow_inc = 0.7 / self.sr;
        let wow_depth = 0.0006 * self.sr;
        for i in 0..l.len() {
            self.time += (target - self.time) * self.time_a;
            self.wow = (self.wow + wow_inc).fract();
            let m = self.mix.next(p.delay_mix);
            let fb = self.fb.next(p.delay_fb);
            let d = self.time + wow_depth * (1.0 + sin_t(self.wow));
            // The left echo is a little later: a wide, dotted feel.
            let y = [self.read(0, d), self.read(1, d * 1.012)];
            let mut back = [0.0; 2];
            for c in 0..2 {
                self.lp[c][0] += self.lp_a * (y[c] - self.lp[c][0]);
                self.lp[c][1] += self.lp_a * (self.lp[c][0] - self.lp[c][1]);
                self.hp[c] += self.hp_a * (self.lp[c][1] - self.hp[c]);
                back[c] = soft((self.lp[c][1] - self.hp[c]) * 1.2) * (fb / 1.2);
            }
            // Cross-fed: the repeats wander from side to side.
            self.wgain = (self.wgain + wg_step).min(1.0);
            let wl = l[i] * self.wgain + 0.7 * back[0] + 0.3 * back[1];
            let wr = r[i] * self.wgain + 0.7 * back[1] + 0.3 * back[0];
            self.buf[0][self.w] = ceiling(wl, 1.5, 0.6);
            self.buf[1][self.w] = ceiling(wr, 1.5, 0.6);
            self.w += 1;
            if self.w >= self.len {
                self.w = 0;
            }
            l[i] += y[0] * m * 0.8;
            r[i] += y[1] * m * 0.8;
        }
    }

    fn tail_s(p: &FxParams) -> f32 {
        if p.delay_mix <= 0.0 {
            return 0.0;
        }
        let fb = p.delay_fb.clamp(0.01, 0.95);
        p.delay_s * (0.001f32.ln() / fb.ln()) + p.delay_s
    }
}

// ------------------------------------------------------------ space

const LINES: usize = 8;
const PLATE_MS: [f32; LINES] = [11.3, 14.7, 17.9, 21.1, 24.7, 28.3, 31.9, 36.1];
const HALL_MS: [f32; LINES] = [37.3, 43.1, 50.9, 58.7, 66.1, 74.3, 83.9, 97.1];
const AP_MS: [f32; 4] = [3.1, 4.7, 7.3, 11.9];
const RATE: [f32; LINES] = [0.31, 0.47, 0.53, 0.67, 0.71, 0.83, 0.37, 0.59];

struct Allpass {
    buf: Box<[f32]>,
    w: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Allpass {
            buf: vec![0.0; len.max(1)].into_boxed_slice(),
            w: 0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let d = self.buf[self.w];
        let v = x + g * d;
        self.buf[self.w] = v;
        self.w += 1;
        if self.w >= self.buf.len() {
            self.w = 0;
        }
        d - g * v
    }
}

#[inline]
fn fwht8(x: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let a = x[j];
                let b = x[j + h];
                x[j] = a + b;
                x[j + h] = a - b;
            }
            i += h * 2;
        }
        h *= 2;
    }
    let k = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
    for v in x.iter_mut() {
        *v *= k;
    }
}

struct Space {
    ap: [[Allpass; 4]; 2],
    lines: Vec<Box<[f32]>>,
    mask: usize,
    w: usize,
    len: [f32; LINES],
    lp: [f32; LINES],
    ph: [f32; LINES],
    mix: Sm,
    pre: [Box<[f32]>; 2],
    pre_w: usize,
    primed: bool,
    cleared: bool,
    sr: f32,
}

impl Space {
    fn new(sr: f32) -> Self {
        let n = ((0.11 * sr) as usize + 64).next_power_of_two();
        let ap = |s: f32| {
            [
                Allpass::new((AP_MS[0] * s * sr * 0.001) as usize),
                Allpass::new((AP_MS[1] * s * sr * 0.001) as usize),
                Allpass::new((AP_MS[2] * s * sr * 0.001) as usize),
                Allpass::new((AP_MS[3] * s * sr * 0.001) as usize),
            ]
        };
        let pre_len = (0.03 * sr) as usize + 4;
        Space {
            ap: [ap(1.0), ap(1.13)],
            lines: (0..LINES)
                .map(|_| vec![0.0; n].into_boxed_slice())
                .collect(),
            mask: n - 1,
            w: 0,
            len: [0.0; LINES],
            lp: [0.0; LINES],
            ph: [0.0, 0.13, 0.27, 0.41, 0.55, 0.69, 0.83, 0.97],
            mix: Sm::new(0.0, time_coef(sr, 20.0)),
            pre: [
                vec![0.0; pre_len].into_boxed_slice(),
                vec![0.0; pre_len].into_boxed_slice(),
            ],
            pre_w: 0,
            primed: false,
            cleared: true,
            sr,
        }
    }

    fn reset(&mut self) {
        for side in self.ap.iter_mut() {
            for a in side.iter_mut() {
                a.buf.fill(0.0);
            }
        }
        for l in self.lines.iter_mut() {
            l.fill(0.0);
        }
        for p in self.pre.iter_mut() {
            p.fill(0.0);
        }
        self.lp = [0.0; LINES];
    }

    fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let table = if p.hall { &HALL_MS } else { &PLATE_MS };
        let mut target = [0.0f32; LINES];
        for i in 0..LINES {
            target[i] = (table[i] * 0.001 * sr).min(self.mask as f32 - 64.0);
        }
        if !self.primed {
            self.len = target;
            self.primed = true;
        }
        if p.space_mix <= 0.0 && self.mix.v <= 0.0 {
            self.len = target;
            if !self.cleared {
                self.reset();
                self.cleared = true;
            }
            return;
        }
        self.cleared = false;
        let t60 = p.space_s.max(0.1);
        let mut g = [0.0f32; LINES];
        for i in 0..LINES {
            g[i] = 10f32.powf(-3.0 * target[i] / (t60 * sr));
        }
        // A plate is bright, a hall darker.
        let cut: f32 = if p.hall { 4200.0 } else { 7500.0 };
        let da = 1.0 - (-std::f32::consts::TAU * cut.min(0.45 * sr) / sr).exp();
        let pre_len = self.pre[0].len();
        let pre_d = if p.hall {
            ((0.022 * sr) as usize).min(pre_len - 1)
        } else {
            ((0.004 * sr) as usize).min(pre_len - 1)
        };
        let la = 1.0 / (0.2 * sr);
        let mod_depth = 0.0003 * sr;
        let inv_sr = 1.0 / sr;
        for s in 0..l.len() {
            let m = self.mix.next(p.space_mix);
            let mut inp = [0.0f32; 2];
            for c in 0..2 {
                let x = if c == 0 { l[s] } else { r[s] };
                self.pre[c][self.pre_w] = x;
                let ri = (self.pre_w + pre_len - pre_d) % pre_len;
                let mut v = self.pre[c][ri];
                for a in self.ap[c].iter_mut() {
                    v = a.tick(v, 0.6);
                }
                inp[c] = v;
            }
            self.pre_w += 1;
            if self.pre_w >= pre_len {
                self.pre_w = 0;
            }
            let mut v = [0.0f32; LINES];
            for i in 0..LINES {
                self.len[i] += (target[i] - self.len[i]) * la;
                self.ph[i] = (self.ph[i] + RATE[i] * inv_sr).fract();
                let d = self.len[i] + mod_depth * (1.0 + sin_t(self.ph[i]));
                let x = tap(&self.lines[i], self.w, d, self.mask);
                self.lp[i] += da * (x - self.lp[i]);
                v[i] = self.lp[i] * g[i];
            }
            let ol = 0.5 * (v[0] - v[1] + v[2] - v[3] + v[4] - v[5] + v[6] - v[7]);
            let or = 0.5 * (v[0] + v[1] - v[2] - v[3] + v[4] + v[5] - v[6] - v[7]);
            fwht8(&mut v);
            for i in 0..LINES {
                let x = if i % 2 == 0 { inp[0] } else { inp[1] };
                self.lines[i][self.w & self.mask] = v[i] + 0.5 * x;
            }
            self.w = self.w.wrapping_add(1);
            l[s] = l[s] * (1.0 - 0.4 * m) + ol * 1.3 * m;
            r[s] = r[s] * (1.0 - 0.4 * m) + or * 1.3 * m;
        }
    }
}

// ------------------------------------------------------------ limiter

struct Limiter {
    g: f32,
    att: f32,
    rel: f32,
    reduction: f32,
}

impl Limiter {
    const THRESHOLD: f32 = 0.8;

    fn new(sr: f32) -> Self {
        Limiter {
            g: 1.0,
            att: time_coef(sr, 0.8),
            rel: time_coef(sr, 220.0),
            reduction: 0.0,
        }
    }

    fn process(&mut self, on: bool, l: &mut [f32], r: &mut [f32]) {
        if !on {
            self.g = 1.0;
            return;
        }
        for i in 0..l.len() {
            let peak = l[i].abs().max(r[i].abs());
            let t = if peak > Self::THRESHOLD {
                Self::THRESHOLD / peak
            } else {
                1.0
            };
            let a = if t < self.g { self.att } else { self.rel };
            self.g += (t - self.g) * a;
            l[i] = ceiling(l[i] * self.g, 0.98, 0.85);
            r[i] = ceiling(r[i] * self.g, 0.98, 0.85);
        }
        let db = -20.0 * self.g.max(1e-6).log10();
        self.reduction = self.reduction.max(db);
    }
}

// ------------------------------------------------------------ the chain

pub struct Effects {
    chorus: Chorus,
    delay: Delay,
    space: Space,
    lim: Limiter,
    out: Sm,
}

impl Effects {
    pub fn new(sr: f32) -> Self {
        Effects {
            chorus: Chorus::new(sr),
            delay: Delay::new(sr),
            space: Space::new(sr),
            lim: Limiter::new(sr),
            out: Sm::new(1.0, time_coef(sr, 20.0)),
        }
    }

    pub fn reset(&mut self) {
        self.chorus.reset();
        self.delay.reset();
        self.space.reset();
    }

    pub fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        self.chorus.process(p, l, r);
        self.delay.process(p, l, r);
        self.space.process(p, l, r);
        for i in 0..l.len() {
            let g = self.out.next(p.out_gain);
            l[i] *= g;
            r[i] *= g;
        }
        self.lim.process(p.limiter, l, r);
    }

    pub fn take_reduction(&mut self) -> f32 {
        std::mem::take(&mut self.lim.reduction)
    }

    pub fn tail_s(p: &FxParams) -> f32 {
        let sp = if p.space_mix > 0.0 {
            p.space_s * 1.2
        } else {
            0.0
        };
        sp + Delay::tail_s(p) + 0.05
    }
}
