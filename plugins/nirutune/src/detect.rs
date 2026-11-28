//! Monophonic pitch detection: YIN (the cumulative mean normalised
//! difference) on a low-passed copy at about 11 to 12 kHz, refined to a
//! fraction of a sample at the full rate, with octave-error protection,
//! continuity with the last period and a voicing decision that leaves
//! breaths, sibilants and noise alone.
use niruaudio::dsp::{Biquad, Shape};

/// One estimate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pitch {
    pub voiced: bool,
    /// The period in samples at the full rate (0 when unvoiced).
    pub period: f32,
    /// 1 - the YIN aperiodicity at the chosen period (1 is a pure tone).
    pub clarity: f32,
    /// The level of the analysed band (linear RMS).
    pub rms: f32,
}

impl Pitch {
    pub fn hz(&self, sr: f32) -> f32 {
        if self.period > 0.0 {
            sr / self.period
        } else {
            0.0
        }
    }
}

pub struct Detector {
    sr: f32,
    d: usize,
    lp: [Biquad; 2],
    phase: usize,
    dec: Vec<f32>,
    dcount: usize,
    full: Vec<f32>,
    fcount: usize,
    w: usize,
    tau_min: usize,
    tau_max: usize,
    fmin: f32,
    fmax: f32,
    pub hop: usize,
    hop_left: usize,
    scratch: Vec<f32>,
    cmnd: Vec<f32>,
    e_full: f32,
    e_low: f32,
    env_a: f32,
    peak: f32,
    peak_fall: f32,
    run_v: u32,
    run_u: u32,
    state: bool,
    last_period: f32,
    candidate: f32,
    /// YIN threshold (from the sensitivity).
    thr: f32,
    pub out: Pitch,
}

const DEC_LEN: usize = 2048;
const FULL_LEN: usize = 16384;

impl Detector {
    /// A detector for fundamentals between `fmin` and `fmax` Hz.
    pub fn new(sr: f32, fmin: f32, fmax: f32) -> Self {
        let sr = sr.max(8000.0);
        let d = ((sr / 11000.0).floor() as usize).max(1);
        let rd = sr / d as f32;
        let mut lp = [Biquad::default(); 2];
        let fc = (rd * 0.36).min(sr * 0.45);
        lp[0].design(Shape::LowPass, sr, fc, 0.541, 0.0);
        lp[1].design(Shape::LowPass, sr, fc, 1.307, 0.0);
        let tau_max = ((rd / fmin).ceil() as usize + 2).min(DEC_LEN / 2 - 4);
        let tau_min = ((rd / fmax).floor() as usize).max(2);
        let w = tau_max.max(48);
        let hop = ((0.004 * sr).round() as usize).max(16);
        Detector {
            sr,
            d,
            lp,
            phase: 0,
            dec: vec![0.0; DEC_LEN],
            dcount: 0,
            full: vec![0.0; FULL_LEN],
            fcount: 0,
            w,
            tau_min,
            tau_max,
            fmin,
            fmax,
            hop,
            hop_left: hop,
            scratch: vec![0.0; w + tau_max + 2],
            cmnd: vec![1.0; tau_max + 2],
            e_full: 0.0,
            e_low: 0.0,
            env_a: 1.0 - (-1.0 / (0.008 * sr)).exp(),
            peak: 0.0,
            peak_fall: (-(hop as f32) / (2.0 * sr)).exp(),
            run_v: 0,
            run_u: 0,
            state: false,
            last_period: 0.0,
            candidate: 0.0,
            thr: 0.24,
            out: Pitch::default(),
        }
    }

    /// Sensitivity 0..1: strict (only clean, steady tones) to loose
    /// (rough or breathy voices count as pitched).
    pub fn set_sensitivity(&mut self, s: f32) {
        self.thr = 0.08 + 0.32 * s.clamp(0.0, 1.0);
    }

    pub fn reset(&mut self) {
        for b in self.lp.iter_mut() {
            b.reset();
        }
        self.dec.fill(0.0);
        self.full.fill(0.0);
        self.dcount = 0;
        self.fcount = 0;
        self.phase = 0;
        self.hop_left = self.hop;
        self.e_full = 0.0;
        self.e_low = 0.0;
        self.peak = 0.0;
        self.run_v = 0;
        self.run_u = 0;
        self.state = false;
        self.last_period = 0.0;
        self.candidate = 0.0;
        self.out = Pitch::default();
    }

    /// How far (samples) the middle of the analysed span lies behind the
    /// newest sample.
    pub fn delay(&self) -> usize {
        (self.w + self.tau_max) * self.d / 2
    }

    /// Feed one sample; true when a new estimate is in `out`.
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        let y0 = self.lp[0].tick(x);
        let y = self.lp[1].tick(y0);
        self.e_full += self.env_a * (x * x - self.e_full);
        self.e_low += self.env_a * (y * y - self.e_low);
        self.full[self.fcount & (FULL_LEN - 1)] = y;
        self.fcount += 1;
        self.phase += 1;
        if self.phase >= self.d {
            self.phase = 0;
            self.dec[self.dcount & (DEC_LEN - 1)] = y;
            self.dcount += 1;
        }
        self.hop_left -= 1;
        if self.hop_left == 0 {
            self.hop_left = self.hop;
            self.analyze();
            return true;
        }
        false
    }

    fn analyze(&mut self) {
        let n = self.w + self.tau_max;
        if self.dcount < n {
            self.out = Pitch::default();
            return;
        }
        let start = self.dcount - n;
        let mut energy = 0.0f32;
        for (k, s) in self.scratch[..n].iter_mut().enumerate() {
            *s = self.dec[(start + k) & (DEC_LEN - 1)];
            energy += *s * *s;
        }
        let rms = (energy / n as f32).sqrt();
        self.peak = (self.peak * self.peak_fall).max(rms);
        let (raw, period, clarity) = self.yin();
        // Gates: level (absolute and against the recent peak) and the
        // share of energy below ~4 kHz (sibilants live above it).
        let loud = rms > 0.002 && rms > self.peak * 0.0056;
        let tonal = self.e_low > 0.2 * self.e_full;
        let hz = if period > 0.0 { self.sr / period } else { 0.0 };
        let in_range = hz >= self.fmin * 0.97 && hz <= self.fmax * 1.03;
        let v = raw && loud && tonal && in_range;
        if v {
            self.run_v += 1;
            self.run_u = 0;
        } else {
            self.run_u += 1;
            self.run_v = 0;
        }
        if !loud {
            self.state = false;
        } else if v && (self.run_v >= 2 || self.state) {
            self.state = true;
        } else if !v && self.run_u >= 2 {
            self.state = false;
        }
        let voiced = self.state && period > 0.0;
        let mut period = period;
        if voiced {
            // A big jump must be seen twice before it is believed; once,
            // it is more likely a release or an attack read wrong.
            let jump = self.out.voiced && (12.0 * (period / self.out.period).log2()).abs() > 4.0;
            if jump {
                let again =
                    self.candidate > 0.0 && (12.0 * (period / self.candidate).log2()).abs() < 1.0;
                if again {
                    self.candidate = 0.0;
                } else {
                    self.candidate = period;
                    period = self.out.period;
                }
            } else {
                self.candidate = 0.0;
            }
            self.last_period = period;
        } else if self.run_u > 12 {
            self.last_period = 0.0;
        }
        self.out = Pitch {
            voiced,
            period: if voiced { period } else { 0.0 },
            clarity,
            rms,
        };
    }

    /// YIN on the scratch window: (periodic enough, period at the full
    /// rate, clarity).
    fn yin(&mut self) -> (bool, f32, f32) {
        let (w, tmax, tmin) = (self.w, self.tau_max, self.tau_min);
        let x = &self.scratch;
        self.cmnd[0] = 1.0;
        let mut run = 0.0f32;
        for tau in 1..=tmax {
            let a = &x[..w];
            let b = &x[tau..tau + w];
            let mut s = 0.0f32;
            for (p, q) in a.iter().zip(b) {
                let d = p - q;
                s += d * d;
            }
            run += s;
            self.cmnd[tau] = if run > 1e-20 {
                s * tau as f32 / run
            } else {
                1.0
            };
        }
        let c = &self.cmnd;
        let local_min = |mut t: usize| {
            while t < tmax && c[t + 1] < c[t] {
                t += 1;
            }
            t
        };
        // The first dip under the threshold, else the deepest one.
        let best = c[tmin..=tmax]
            .iter()
            .position(|&v| v < self.thr)
            .map_or(0, |k| local_min(tmin + k));
        let mut best = best;
        if best == 0 {
            best = tmin;
            for t in tmin..=tmax {
                if c[t] < c[best] {
                    best = t;
                }
            }
        }
        // Octave protection: a much deeper dip at twice the lag means the
        // first dip was the second harmonic.
        let twice = best * 2;
        if twice + 2 <= tmax {
            let lo = twice - 2;
            let mut t2 = lo;
            for t in lo..=twice + 2 {
                if c[t] < c[t2] {
                    t2 = t;
                }
            }
            // Compare the interpolated dips: at high pitches a whole-sample
            // lag can sit far from the true period and look shallow.
            let dip = |t: usize| {
                if t == 0 || t >= tmax {
                    return c[t];
                }
                let (a, b, cc) = (c[t - 1], c[t], c[t + 1]);
                let den = a - 2.0 * b + cc;
                if den > 1e-9 {
                    (b - (a - cc) * (a - cc) / (8.0 * den)).max(0.0)
                } else {
                    b
                }
            };
            let (d1, d2) = (dip(best), dip(t2));
            if d1 > 0.1 && d2 < 0.5 * d1 {
                best = t2;
            }
        }
        // Continuity: stay with the last period when it is nearly as good.
        if self.last_period > 0.0 && self.run_v >= 3 {
            let tp = self.last_period / self.d as f32;
            let lo = ((tp * 0.93).floor() as usize).max(tmin);
            let hi = ((tp * 1.07).ceil() as usize).min(tmax);
            if lo < hi && (best < lo || best > hi) {
                let mut tc = lo;
                for t in lo..=hi {
                    if c[t] < c[tc] {
                        tc = t;
                    }
                }
                let jump = (best as f32 / tp).log2().abs();
                if jump > 0.4
                    && tc > lo
                    && tc < hi
                    && c[tc] < c[best] + 0.1
                    && c[tc] < self.thr * 1.5
                {
                    best = tc;
                }
            }
        }
        let cl = 1.0 - c[best].clamp(0.0, 1.0);
        let periodic = c[best] < self.thr;
        // Parabolic interpolation.
        let mut tf = best as f32;
        if best > 1 && best < tmax {
            let (a, b, cc) = (c[best - 1], c[best], c[best + 1]);
            let den = a - 2.0 * b + cc;
            if den > 1e-9 {
                tf += (0.5 * (a - cc) / den).clamp(-0.5, 0.5);
            }
        }
        (periodic, self.refine(tf * self.d as f32), cl)
    }

    /// Refine a period at the full rate around `t0` samples.
    fn refine(&self, t0: f32) -> f32 {
        if self.d == 1 {
            return t0;
        }
        let d = self.d as f32;
        let lo = ((t0 - d - 1.0).floor() as usize).max(2);
        let hi = (t0 + d + 1.0).ceil() as usize;
        let wf = self.w * self.d;
        let need = wf + hi + 1;
        if self.fcount < need || need >= FULL_LEN || hi - lo > 64 {
            return t0;
        }
        let start = self.fcount - need;
        let step = (self.d / 2).max(1);
        let f = |i: usize| self.full[(start + i) & (FULL_LEN - 1)];
        let mut vals = [0.0f32; 72];
        let mut best = lo;
        for lag in lo..=hi {
            let mut s = 0.0f32;
            let mut j = 0;
            while j < wf {
                let e = f(j) - f(j + lag);
                s += e * e;
                j += step;
            }
            vals[lag - lo] = s;
            if s < vals[best - lo] {
                best = lag;
            }
        }
        if best == lo || best == hi {
            return t0;
        }
        let k = best - lo;
        let (a, b, c) = (vals[k - 1], vals[k], vals[k + 1]);
        let den = a - 2.0 * b + c;
        let off = if den > 1e-12 {
            (0.5 * (a - c) / den).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        best as f32 + off
    }
}
