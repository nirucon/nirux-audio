//! The effects after the voices: tape saturation, chorus or ensemble, a
//! tempo-synced delay, a large dark reverb, the output level and a soft
//! limiter. Each effect is a compact version of a sibling plugin's design
//! (NIRUTAPE's warm transfer curve, NIRUFX's modulated delay taps,
//! NIRUDELAY's dark feedback loop, NIRUVERB's Hadamard feedback network).
// The network walks small parallel arrays by line index.
#![allow(clippy::needless_range_loop)]
use crate::dsp::{ceiling, sin_t, soft};
use niruaudio::dsp::oversample::Oversampler;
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

/// The effect settings, in engine units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FxParams {
    pub tape_drive: f32,
    pub tape_mix: f32,
    pub ensemble: bool,
    pub chorus_rate: f32,
    pub chorus_depth: f32,
    pub chorus_mix: f32,
    /// Delay time in seconds.
    pub delay_s: f32,
    pub delay_fb: f32,
    pub delay_mix: f32,
    pub ping_pong: bool,
    pub rv_size: f32,
    pub rv_decay_s: f32,
    pub rv_tone: f32,
    pub rv_mix: f32,
    pub out_gain: f32,
    pub limiter: bool,
}

// ------------------------------------------------------------ tape

/// NIRUTAPE's "Warm" transfer curve: early, round and a little asymmetric
/// (second harmonic), slope 1 at zero.
#[inline]
fn tape_curve(x: f32) -> f32 {
    const ASYM: f32 = 0.11;
    let c = |v: f32| soft(v * 1.25) * 0.8;
    c(x + ASYM) - c(ASYM)
}

struct Tape {
    os: [Oversampler; 2],
    lp: [f32; 2],
    dc: [f32; 2],
    drive: Sm,
    mix: Sm,
    dc_a: f32,
    sr: f32,
}

impl Tape {
    fn new(sr: f32) -> Self {
        let mut os = [Oversampler::new(), Oversampler::new()];
        for o in os.iter_mut() {
            o.set_factor(2);
        }
        Tape {
            os,
            lp: [0.0; 2],
            dc: [0.0; 2],
            drive: Sm::new(0.0, time_coef(sr, 20.0)),
            mix: Sm::new(1.0, time_coef(sr, 20.0)),
            dc_a: 1.0 - (-std::f32::consts::TAU * 12.0 / sr).exp(),
            sr,
        }
    }

    fn reset(&mut self) {
        for o in self.os.iter_mut() {
            o.reset();
        }
        self.lp = [0.0; 2];
        self.dc = [0.0; 2];
    }

    fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        if p.tape_drive <= 0.0 && self.drive.v <= 1e-5 {
            self.drive.v = 0.0;
            return;
        }
        // The tone darkens as the tape is driven harder.
        let cut = 16000.0 - 8000.0 * p.tape_drive;
        let a = 1.0 - (-std::f32::consts::TAU * cut.min(0.45 * self.sr) / self.sr).exp();
        for i in 0..l.len() {
            let d = self.drive.next(p.tape_drive);
            let m = self.mix.next(p.tape_mix);
            let pre = (d * 24.0 * 0.115_129_25).exp();
            let post = 1.0 / pre.powf(0.75);
            for (c, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                let dry = *x;
                let y = self.os[c].process(dry * pre, tape_curve) * post;
                self.lp[c] += a * (y - self.lp[c]);
                self.dc[c] += self.dc_a * (self.lp[c] - self.dc[c]);
                let wet = self.lp[c] - self.dc[c];
                // Below a drive of a few percent fade the stage in, so
                // turning it on never jumps.
                let k = m * (d * 20.0).min(1.0);
                *x = dry + (wet - dry) * k;
            }
        }
    }
}

// ------------------------------------------------------------ chorus

const CH_LEN: usize = 8192;

struct Chorus {
    buf: [Box<[f32]>; 2],
    w: usize,
    ph: f32,
    ph_fast: f32,
    mix: Sm,
    depth: Sm,
    sr: f32,
}

#[inline]
fn tap(buf: &[f32], w: usize, d: f32, mask: usize) -> f32 {
    let di = d as usize;
    let f = d - di as f32;
    let a = buf[w.wrapping_sub(di) & mask];
    let b = buf[w.wrapping_sub(di + 1) & mask];
    a + (b - a) * f
}

impl Chorus {
    fn new(sr: f32) -> Self {
        Chorus {
            buf: [
                vec![0.0; CH_LEN].into_boxed_slice(),
                vec![0.0; CH_LEN].into_boxed_slice(),
            ],
            w: 0,
            ph: 0.0,
            ph_fast: 0.0,
            mix: Sm::new(0.0, time_coef(sr, 20.0)),
            depth: Sm::new(0.5, time_coef(sr, 30.0)),
            sr,
        }
    }

    fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
    }

    fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        let ms = self.sr * 0.001;
        let mask = CH_LEN - 1;
        let inc = p.chorus_rate / self.sr;
        let inc_fast = p.chorus_rate * 6.3 / self.sr;
        for i in 0..l.len() {
            let (xl, xr) = (l[i], r[i]);
            let w = self.w;
            if p.ensemble {
                let mono = 0.5 * (xl + xr);
                self.buf[0][w & mask] = mono;
                self.buf[1][w & mask] = mono;
            } else {
                self.buf[0][w & mask] = xl;
                self.buf[1][w & mask] = xr;
            }
            let m = self.mix.next(p.chorus_mix);
            let dep = self.depth.next(p.chorus_depth);
            self.ph = (self.ph + inc).fract();
            self.ph_fast = (self.ph_fast + inc_fast).fract();
            let (wl, wr) = if m <= 0.0 {
                (xl, xr)
            } else if p.ensemble {
                // Three taps per side, 120 degrees apart, each with a slow
                // sweep and a fast shimmer (a string machine's ensemble).
                let mut s = [0.0f32; 2];
                for (c, acc) in s.iter_mut().enumerate() {
                    for j in 0..3 {
                        let o = j as f32 / 3.0 + c as f32 / 6.0;
                        let d = 9.0
                            + dep
                                * (2.6 * sin_t(self.ph + o) + 0.3 * sin_t(self.ph_fast + o * 1.7));
                        *acc += tap(&self.buf[c], w, d * ms, mask);
                    }
                }
                (s[0] * 0.42, s[1] * 0.42)
            } else {
                let d = |o: f32, base: f32| (base + dep * 3.5 * sin_t(self.ph + o)) * ms;
                let a = tap(&self.buf[0], w, d(0.0, 7.0), mask)
                    + tap(&self.buf[0], w, d(0.5, 12.0), mask);
                let b = tap(&self.buf[1], w, d(0.25, 7.0), mask)
                    + tap(&self.buf[1], w, d(0.75, 12.0), mask);
                (a * 0.5, b * 0.5)
            };
            self.w = w.wrapping_add(1);
            let k = 0.6 * m;
            l[i] = xl + (wl - xl) * k;
            r[i] = xr + (wr - xr) * k;
        }
    }
}

// ------------------------------------------------------------ delay

struct Delay {
    buf: [Box<[f32]>; 2],
    len: usize,
    w: usize,
    time: f32,
    lp: [f32; 2],
    hp: [f32; 2],
    mix: Sm,
    fb: Sm,
    time_a: f32,
    lp_a: f32,
    hp_a: f32,
    primed: bool,
    cleared: bool,
    sr: f32,
}

impl Delay {
    /// The longest delay in seconds.
    pub const MAX_S: f32 = 4.0;

    fn new(sr: f32) -> Self {
        let len = (Self::MAX_S * sr) as usize + 8;
        Delay {
            buf: [
                vec![0.0; len].into_boxed_slice(),
                vec![0.0; len].into_boxed_slice(),
            ],
            len,
            w: 0,
            time: 0.0,
            lp: [0.0; 2],
            hp: [0.0; 2],
            mix: Sm::new(0.0, time_coef(sr, 20.0)),
            fb: Sm::new(0.3, time_coef(sr, 20.0)),
            time_a: time_coef(sr, 120.0),
            lp_a: 1.0 - (-std::f32::consts::TAU * 3800.0f32.min(0.45 * sr) / sr).exp(),
            hp_a: 1.0 - (-std::f32::consts::TAU * 110.0 / sr).exp(),
            primed: false,
            cleared: true,
            sr,
        }
    }

    fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        self.lp = [0.0; 2];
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
        let target = (p.delay_s * self.sr).clamp(1.0, (self.len - 4) as f32);
        if !self.primed {
            self.time = target;
            self.primed = true;
        }
        if p.delay_mix <= 0.0 && self.mix.v <= 0.0 {
            // Off: empty the line once, so turning it on starts clean.
            self.time = target;
            if !self.cleared {
                self.reset();
                self.cleared = true;
            }
            return;
        }
        self.cleared = false;
        for i in 0..l.len() {
            self.time += (target - self.time) * self.time_a;
            let m = self.mix.next(p.delay_mix);
            let fb = self.fb.next(p.delay_fb);
            let y = [self.read(0, self.time), self.read(1, self.time)];
            let mut back = [0.0; 2];
            for c in 0..2 {
                self.lp[c] += self.lp_a * (y[c] - self.lp[c]);
                self.hp[c] += self.hp_a * (self.lp[c] - self.hp[c]);
                back[c] = (self.lp[c] - self.hp[c]) * fb;
            }
            let (wl, wr) = if p.ping_pong {
                (0.5 * (l[i] + r[i]) + back[1], back[0])
            } else {
                (l[i] + back[0], r[i] + back[1])
            };
            self.buf[0][self.w] = ceiling(wl, 1.6, 0.6);
            self.buf[1][self.w] = ceiling(wr, 1.6, 0.6);
            self.w += 1;
            if self.w >= self.len {
                self.w = 0;
            }
            l[i] = l[i] * (1.0 - 0.4 * m) + y[0] * m;
            r[i] = r[i] * (1.0 - 0.4 * m) + y[1] * m;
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

// ------------------------------------------------------------ reverb

const LINES: usize = 8;
/// Line lengths at size 0.5 (ms), mutually prime-ish.
const LINE_MS: [f32; LINES] = [37.3, 43.1, 50.9, 58.7, 66.1, 74.3, 83.9, 97.1];
const AP_MS: [f32; 4] = [4.1, 6.3, 9.7, 13.9];
const RATE: [f32; LINES] = [0.31, 0.47, 0.53, 0.67, 0.71, 0.83, 0.37, 0.59];

/// A Schroeder allpass with a fixed buffer.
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

struct Reverb {
    pre: [Box<[f32]>; 2],
    pre_w: usize,
    ap: [[Allpass; 4]; 2],
    lines: Vec<Box<[f32]>>,
    mask: usize,
    w: usize,
    len: [f32; LINES],
    lp: [f32; LINES],
    ph: [f32; LINES],
    mix: Sm,
    in_lp: [f32; 2],
    primed: bool,
    cleared: bool,
    sr: f32,
}

impl Reverb {
    fn new(sr: f32) -> Self {
        let max = (0.22 * sr) as usize + 64;
        let n = max.next_power_of_two();
        let pre_len = (0.08 * sr) as usize + 4;
        let ap = |s: f32| {
            [
                Allpass::new((AP_MS[0] * s * sr * 0.001) as usize),
                Allpass::new((AP_MS[1] * s * sr * 0.001) as usize),
                Allpass::new((AP_MS[2] * s * sr * 0.001) as usize),
                Allpass::new((AP_MS[3] * s * sr * 0.001) as usize),
            ]
        };
        Reverb {
            pre: [
                vec![0.0; pre_len].into_boxed_slice(),
                vec![0.0; pre_len].into_boxed_slice(),
            ],
            pre_w: 0,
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
            in_lp: [0.0; 2],
            primed: false,
            cleared: true,
            sr,
        }
    }

    fn reset(&mut self) {
        for b in self.pre.iter_mut() {
            b.fill(0.0);
        }
        for side in self.ap.iter_mut() {
            for a in side.iter_mut() {
                a.buf.fill(0.0);
            }
        }
        for l in self.lines.iter_mut() {
            l.fill(0.0);
        }
        self.lp = [0.0; LINES];
        self.in_lp = [0.0; 2];
    }

    fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let scale = 0.5 + 1.6 * p.rv_size;
        let mut target = [0.0f32; LINES];
        for i in 0..LINES {
            target[i] = (LINE_MS[i] * scale * 0.001 * sr).min(self.mask as f32 - 64.0);
        }
        if !self.primed {
            self.len = target;
            self.primed = true;
        }
        if p.rv_mix <= 0.0 && self.mix.v <= 0.0 {
            self.len = target;
            if !self.cleared {
                self.reset();
                self.cleared = true;
            }
            return;
        }
        self.cleared = false;
        let t60 = p.rv_decay_s.max(0.1);
        let mut g = [0.0f32; LINES];
        for i in 0..LINES {
            g[i] = 10f32.powf(-3.0 * target[i] / (t60 * sr));
        }
        // Tone: the loop's low-pass, from dark stone (1.2 kHz) to bright.
        let cut = (1200.0 * (p.rv_tone * 3.4).exp2()).min(0.45 * sr);
        let da = 1.0 - (-std::f32::consts::TAU * cut / sr).exp();
        let ia = 1.0 - (-std::f32::consts::TAU * (cut * 1.5).min(0.45 * sr) / sr).exp();
        let pre_d = ((0.008 + 0.05 * p.rv_size) * sr) as usize;
        let pre_len = self.pre[0].len();
        let la = 1.0 / (0.25 * sr);
        let mod_depth = 0.0004 * sr;
        let inv_sr = 1.0 / sr;
        for s in 0..l.len() {
            let m = self.mix.next(p.rv_mix);
            // Pre-delay, a gentle input low-pass and the diffusers.
            let mut inp = [0.0f32; 2];
            for c in 0..2 {
                let x = if c == 0 { l[s] } else { r[s] };
                self.pre[c][self.pre_w] = x;
                let ri = (self.pre_w + pre_len - pre_d.min(pre_len - 1)) % pre_len;
                let mut v = self.pre[c][ri];
                self.in_lp[c] += ia * (v - self.in_lp[c]);
                v = self.in_lp[c];
                for a in self.ap[c].iter_mut() {
                    v = a.tick(v, 0.62);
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
            let wet = 1.4;
            l[s] = l[s] * (1.0 - 0.5 * m) + ol * wet * m;
            r[s] = r[s] * (1.0 - 0.5 * m) + or * wet * m;
        }
    }
}

// ------------------------------------------------------------ limiter

struct Limiter {
    g: f32,
    att: f32,
    rel: f32,
    /// The deepest reduction since last read (dB).
    pub reduction: f32,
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
    tape: Tape,
    chorus: Chorus,
    delay: Delay,
    reverb: Reverb,
    lim: Limiter,
    out: Sm,
}

impl Effects {
    pub fn new(sr: f32) -> Self {
        Effects {
            tape: Tape::new(sr),
            chorus: Chorus::new(sr),
            delay: Delay::new(sr),
            reverb: Reverb::new(sr),
            lim: Limiter::new(sr),
            out: Sm::new(1.0, time_coef(sr, 20.0)),
        }
    }

    pub fn reset(&mut self) {
        self.tape.reset();
        self.chorus.reset();
        self.delay.reset();
        self.reverb.reset();
    }

    /// Process a slice in place.
    pub fn process(&mut self, p: &FxParams, l: &mut [f32], r: &mut [f32]) {
        self.tape.process(p, l, r);
        self.chorus.process(p, l, r);
        self.delay.process(p, l, r);
        self.reverb.process(p, l, r);
        for i in 0..l.len() {
            let g = self.out.next(p.out_gain);
            l[i] *= g;
            r[i] *= g;
        }
        self.lim.process(p.limiter, l, r);
    }

    /// The limiter's deepest reduction since the last call (dB).
    pub fn take_reduction(&mut self) -> f32 {
        std::mem::take(&mut self.lim.reduction)
    }

    /// How long the effects ring after the voices stop (seconds).
    pub fn tail_s(p: &FxParams) -> f32 {
        let rv = if p.rv_mix > 0.0 {
            p.rv_decay_s * 1.2
        } else {
            0.0
        };
        rv + Delay::tail_s(p) + 0.05
    }
}
