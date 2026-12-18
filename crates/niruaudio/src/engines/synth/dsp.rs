//! Small building blocks: curves, envelopes, LFOs and the filters.
use super::params::SYNC_BEATS;
use super::tables::VOWELS;

/// A soft clipper with slope 1 at zero, limited to +-1 (from NIRUTAPE).
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Linear below `knee * c`, then a soft knee that never passes `c`
/// (from NIRUDELAY).
#[inline]
pub fn ceiling(x: f32, c: f32, knee: f32) -> f32 {
    let k = knee * c;
    let a = x.abs();
    if a <= k {
        x
    } else {
        let room = c - k;
        (k + room * soft((a - k) / room)).copysign(x)
    }
}

/// The fractional part (0..1) without a libm call (from NIRUFX).
#[inline]
pub fn fract(p: f32) -> f32 {
    let f = p - (p as i32) as f32;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

/// sin(2 pi p), a fast polynomial (error about 0.001), any p (from NIRUFX).
#[inline]
pub fn sin_t(p: f32) -> f32 {
    let x = fract(p);
    let t = 2.0 * x - 1.0;
    let y = 4.0 * t * (1.0 - t.abs());
    let y = 0.225 * (y * y.abs() - y) + y;
    -y
}

/// A hash to -1..1 (from NIRUFX).
#[inline]
pub fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// MIDI pitch (fractional) to Hz.
#[inline]
pub fn pitch_hz(semis: f32) -> f32 {
    440.0 * ((semis - 69.0) * (1.0 / 12.0)).exp2()
}

// ------------------------------------------------------------ envelopes

/// Coefficients of an ADSR with exponential segments (after Nigel
/// Redmon's design): each segment aims past its end by a small ratio, so
/// the time to cover the full range is exact and the curve is set by the
/// ratio. f64, so minute-long segments stay accurate at 192 kHz.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EnvCoefs {
    a_coef: f64,
    a_base: f64,
    d_coef: f64,
    d_base: f64,
    r_coef: f64,
    r_base: f64,
    pub sustain: f64,
}

fn seg(samples: f64, ratio: f64) -> f64 {
    (-((1.0 + ratio) / ratio).ln() / samples.max(1.0)).exp()
}

impl EnvCoefs {
    /// Times in ms, sustain 0..1, curve 0 (straight) .. 1 (strongly exponential).
    pub fn new(sr: f32, a_ms: f32, d_ms: f32, sustain: f32, r_ms: f32, curve: f32) -> Self {
        let sr = sr as f64;
        let c = curve.clamp(0.0, 1.0) as f64;
        let ra = 10f64.powf(2.0 - 2.5 * c);
        let rd = 10f64.powf(2.0 - 6.0 * c);
        let n = |ms: f32| ms.max(0.0) as f64 * 0.001 * sr;
        let a_coef = seg(n(a_ms), ra);
        let d_coef = seg(n(d_ms), rd);
        let r_coef = seg(n(r_ms), rd);
        let s = sustain.clamp(0.0, 1.0) as f64;
        EnvCoefs {
            a_coef,
            a_base: (1.0 + ra) * (1.0 - a_coef),
            d_coef,
            d_base: (s - rd) * (1.0 - d_coef),
            r_coef,
            r_base: -rd * (1.0 - r_coef),
            sustain: s,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    pub stage: Stage,
    pub out: f64,
}

impl Default for Env {
    fn default() -> Self {
        Env {
            stage: Stage::Idle,
            out: 0.0,
        }
    }
}

impl Env {
    /// Start (or restart from the current level: no click).
    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    #[inline]
    pub fn tick(&mut self, c: &EnvCoefs) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.out = c.a_base + self.out * c.a_coef;
                if self.out >= 1.0 {
                    self.out = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.out = c.d_base + self.out * c.d_coef;
                if self.out <= c.sustain {
                    self.out = c.sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => {
                // Follow a moving sustain knob smoothly.
                self.out += (c.sustain - self.out) * 0.002;
            }
            Stage::Release => {
                self.out = c.r_base + self.out * c.r_coef;
                if self.out <= 0.0 {
                    self.out = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.out as f32
    }

    /// Finished: silent and not coming back without a new gate.
    pub fn done(&self) -> bool {
        self.stage == Stage::Idle || (self.stage == Stage::Sustain && self.out <= 1e-7)
    }
}

// ------------------------------------------------------------ LFOs

pub const SHAPE_SINE: usize = 0;
pub const SHAPE_TRI: usize = 1;
pub const SHAPE_SAW: usize = 2;
pub const SHAPE_SQUARE: usize = 3;
pub const SHAPE_SH: usize = 4;

/// The rate of an LFO in Hz: free, or a note value at the tempo.
pub fn lfo_hz(rate: f32, sync: usize, bpm: f64) -> f64 {
    let beats = SYNC_BEATS[sync.min(SYNC_BEATS.len() - 1)];
    if beats > 0.0 {
        bpm / 60.0 / beats
    } else {
        rate as f64
    }
}

/// An LFO run at the control rate (phase in cycles, f64 for slow rates).
#[derive(Clone, Copy, Debug, Default)]
pub struct Lfo {
    pub phase: f64,
    /// Random values for S&H and Smooth: the current and the next.
    held: f32,
    next: f32,
    seed: u32,
    /// Samples since the note began (fade in).
    pub age: f64,
}

impl Lfo {
    pub fn new(seed: u32) -> Self {
        let mut l = Lfo {
            seed,
            ..Default::default()
        };
        l.held = hash(seed);
        l.next = hash(seed.wrapping_add(1));
        l
    }

    pub fn restart(&mut self, phase: f64, seed: u32) {
        self.phase = phase;
        self.age = 0.0;
        self.seed = seed;
        self.held = hash(seed);
        self.next = hash(seed.wrapping_add(0x51));
    }

    fn new_cycle(&mut self) {
        self.seed = self.seed.wrapping_add(0x9E37);
        self.held = self.next;
        self.next = hash(self.seed);
    }

    /// Advance by `dt` cycles (wrapping), counting cycles for the random shapes.
    pub fn advance(&mut self, dt: f64, samples: f64) {
        self.phase += dt;
        self.age += samples;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.new_cycle();
        }
    }

    /// Jump to `phase` (tempo lock); a wrap counts as a new cycle.
    pub fn lock(&mut self, phase: f64, samples: f64) {
        let p = phase.rem_euclid(1.0);
        if p < self.phase - 0.5 {
            self.new_cycle();
        }
        self.phase = p;
        self.age += samples;
    }

    /// The value, -1..1.
    pub fn value(&self, shape: usize) -> f32 {
        let p = self.phase as f32;
        match shape {
            SHAPE_SINE => sin_t(p),
            SHAPE_TRI => 1.0 - 4.0 * (p - 0.5).abs(),
            SHAPE_SAW => 1.0 - 2.0 * p,
            SHAPE_SQUARE => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            SHAPE_SH => self.held,
            _ => {
                let t = p * p * (3.0 - 2.0 * p);
                self.held + (self.next - self.held) * t
            }
        }
    }
}

/// A slow random wander (analogue drift), -1..1, smooth.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drift {
    lfo: Lfo,
    rate: f32,
}

impl Drift {
    pub fn new(seed: u32) -> Self {
        Drift {
            lfo: Lfo::new(seed),
            rate: 0.13 + 0.25 * (0.5 + 0.5 * hash(seed ^ 0xABCD)),
        }
    }

    pub fn tick(&mut self, samples: f32, inv_sr: f32) -> f32 {
        self.lfo
            .advance((self.rate * samples * inv_sr) as f64, samples as f64);
        self.lfo.value(5)
    }
}

// ------------------------------------------------------------ filters

pub const F_OFF: usize = 0;
pub const F_LADDER: usize = 1;
pub const F_LOW: usize = 2;
pub const F_BAND: usize = 3;
pub const F_HIGH: usize = 4;
pub const F_NOTCH: usize = 5;
pub const F_FORMANT: usize = 6;
pub const F_COMB: usize = 7;

/// Comb buffer length (a power of two).
pub const COMB_LEN: usize = 8192;

/// Coefficients of one filter for one control tick, as a flat array so a
/// slice can ramp them per sample without divisions:
/// 0 drive, 1 make-up, then per type:
/// ladder 2 G, 3 1/(1+g), 4 1/(1+k G^4), 5 k;
/// SVF 2 a1, 3 a2, 4 a3, 5 k;
/// formant bands b = 0..2 at 2+4b (a1, a2, a3, k), gains 14..16;
/// comb 2 delay, 3 feedback, 4 damping.
/// 17..19 the formant g, 20 g, 21 k (for the display).
pub const NC: usize = 22;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterCoefs {
    pub v: [f32; NC],
}

impl Default for FilterCoefs {
    fn default() -> Self {
        let mut v = [0.0; NC];
        v[0] = 1.0;
        v[1] = 1.0;
        FilterCoefs { v }
    }
}

/// How many of the coefficients (from the first) `FilterState::tick`
/// reads for filter `ty`: the rest need no per-sample ramp.
pub fn coefs_used(ty: usize) -> usize {
    match ty {
        F_LADDER | F_LOW | F_BAND | F_HIGH | F_NOTCH => 6,
        F_FORMANT => 17,
        F_COMB => 5,
        _ => 0,
    }
}

#[inline]
fn tan_g(fc: f32, sr: f32) -> f32 {
    (std::f32::consts::PI * fc.clamp(5.0, 0.45 * sr) / sr).tan()
}

fn svf_coefs(g: f32, k: f32) -> [f32; 4] {
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    [a1, a2, g * a2, k]
}

/// The coefficients for filter `ty` at cutoff `fc`, resonance and drive 0..1.
pub fn design(ty: usize, sr: f32, fc: f32, reso: f32, drive: f32, vowel: f32) -> FilterCoefs {
    design_driven(ty, sr, fc, reso, drive_gains(drive), vowel)
}

/// The drive's gains into and after the saturating stage (`design`'s
/// first two coefficients), for a caller that keeps them while the drive
/// stands still.
pub fn drive_gains(drive: f32) -> (f32, f32) {
    let drive = drive.clamp(0.0, 1.0);
    // Drive: 0..+24 dB into the saturating stage, partly made up after.
    let dg = (drive * 24.0 * 0.115_129_25).exp();
    (dg, 1.0 / dg.powf(0.6))
}

/// `design` with the drive's gains from `drive_gains`.
pub fn design_driven(
    ty: usize,
    sr: f32,
    fc: f32,
    reso: f32,
    gains: (f32, f32),
    vowel: f32,
) -> FilterCoefs {
    let reso = reso.clamp(0.0, 1.0);
    let mut c = FilterCoefs::default();
    let v = &mut c.v;
    v[0] = gains.0;
    v[1] = gains.1;
    match ty {
        F_LADDER => {
            let g = tan_g(fc, sr);
            let k = 4.25 * reso;
            let gg = g / (1.0 + g);
            let g4 = gg * gg * gg * gg;
            v[2] = gg;
            v[3] = 1.0 / (1.0 + g);
            v[4] = 1.0 / (1.0 + k * g4);
            v[5] = k;
            v[20] = g;
            v[21] = k;
            // Keep some of the bass a resonant ladder loses.
            v[1] *= 1.0 + 0.35 * k;
        }
        F_LOW | F_BAND | F_HIGH | F_NOTCH => {
            let g = tan_g(fc, sr);
            let k = 1.414 * (1.0 - reso) + 0.02;
            v[2..6].copy_from_slice(&svf_coefs(g, k));
            v[20] = g;
            v[21] = k;
            if ty == F_BAND {
                v[1] *= k.max(0.2);
            }
        }
        F_FORMANT => {
            // The cutoff shifts the formants (1 kHz = as sung), resonance
            // narrows them; vowel morphs A E I O U.
            let shift = (0.5 * (fc.max(20.0) / 1000.0).log2())
                .exp2()
                .clamp(0.35, 2.8);
            let x = vowel.clamp(0.0, 1.0) * 4.0;
            let i = (x as usize).min(3);
            let t = x - i as f32;
            for b in 0..3 {
                let (f0, bw0, db0) = VOWELS[i][b];
                let (f1, bw1, db1) = VOWELS[i + 1][b];
                let l = |a: f64, b: f64| (a + (b - a) * t as f64) as f32;
                let f = l(f0, f1) * shift;
                let bw = l(bw0, bw1) * shift.sqrt();
                let q = (f / bw) * (0.35 + 1.3 * reso);
                let g = tan_g(f, sr);
                let k = 1.0 / q.max(0.5);
                v[2 + 4 * b..6 + 4 * b].copy_from_slice(&svf_coefs(g, k));
                // Each band at unity peak (k * band) times its level.
                v[14 + b] = (l(db0, db1) * 0.115_129_25).exp() * k;
                v[17 + b] = g;
            }
            v[1] *= 2.2;
        }
        F_COMB => {
            let d = (sr / fc.max(sr / (COMB_LEN as f32 - 8.0))).clamp(2.0, COMB_LEN as f32 - 8.0);
            let fb = 0.985 * reso.sqrt();
            v[2] = d;
            v[3] = fb;
            v[4] = 1.0 - (-std::f32::consts::TAU * 7000.0f32.min(0.45 * sr) / sr).exp();
            v[1] *= (1.0 - fb * 0.9).sqrt();
        }
        _ => {}
    }
    c
}

/// A topology-preserving SVF (Andrew Simper's form) with precomputed
/// a1, a2, a3.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Returns (low, band, high).
    #[inline]
    pub fn tick(&mut self, x: f32, c: &[f32]) -> (f32, f32, f32) {
        let (a1, a2, a3, k) = (c[0], c[1], c[2], c[3]);
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - k * v1 - v2)
    }
}

/// The state of one filter slot for one channel.
pub struct FilterState {
    ladder: [f32; 4],
    svf: Svf,
    bands: [Svf; 3],
    comb: Box<[f32]>,
    comb_w: usize,
    comb_lp: f32,
}

impl FilterState {
    pub fn new() -> Self {
        FilterState {
            ladder: [0.0; 4],
            svf: Svf::default(),
            bands: [Svf::default(); 3],
            comb: vec![0.0; COMB_LEN].into_boxed_slice(),
            comb_w: 0,
            comb_lp: 0.0,
        }
    }

    pub fn reset(&mut self, ty: usize) {
        self.ladder = [0.0; 4];
        self.svf = Svf::default();
        self.bands = [Svf::default(); 3];
        self.comb_lp = 0.0;
        if ty == F_COMB {
            self.comb.fill(0.0);
        }
    }

    #[inline]
    pub fn tick(&mut self, ty: usize, x: f32, c: &FilterCoefs) -> f32 {
        let v = &c.v;
        match ty {
            F_LADDER => self.ladder(x, v),
            F_LOW | F_BAND | F_HIGH | F_NOTCH => {
                let xd = 1.5 * soft(x * v[0] * (1.0 / 1.5));
                let (lp, bp, hp) = self.svf.tick(xd, &v[2..6]);
                let y = match ty {
                    F_LOW => lp,
                    F_BAND => bp,
                    F_HIGH => hp,
                    _ => lp + hp,
                };
                y * v[1]
            }
            F_FORMANT => {
                let xd = 1.5 * soft(x * v[0] * (1.0 / 1.5));
                let mut y = 0.0;
                for b in 0..3 {
                    let (_, bp, _) = self.bands[b].tick(xd, &v[2 + 4 * b..6 + 4 * b]);
                    y += bp * v[14 + b];
                }
                y * v[1]
            }
            F_COMB => self.comb(x, v),
            _ => x,
        }
    }

    /// A zero-delay-feedback ladder (four TPT one-poles) with the
    /// feedback sum saturated: resonant, self-oscillating at the top of the
    /// range and bounded.
    #[inline]
    fn ladder(&mut self, x: f32, v: &[f32; NC]) -> f32 {
        let (gg, inv, den, k) = (v[2], v[3], v[4], v[5]);
        let s = &mut self.ladder;
        let g2 = gg * gg;
        let g3 = g2 * gg;
        let g4 = g2 * g2;
        let sigma = (g3 * s[0] + g2 * s[1] + gg * s[2] + s[3]) * inv;
        let xd = x * v[0];
        let y4 = (g4 * xd + sigma) * den;
        let u = 1.6 * soft((xd - k * y4) * (1.0 / 1.6));
        let mut y = u;
        for st in s.iter_mut() {
            let w = (y - *st) * gg;
            let o = w + *st;
            *st = o + w;
            y = o;
        }
        y * v[1]
    }

    /// A feedback comb with a damped, saturating loop (metallic resonances).
    #[inline]
    fn comb(&mut self, x: f32, v: &[f32; NC]) -> f32 {
        let d = v[2];
        let di = d as usize;
        let f = d - di as f32;
        let m = COMB_LEN - 1;
        let a = self.comb[self.comb_w.wrapping_sub(di) & m];
        let b = self.comb[self.comb_w.wrapping_sub(di + 1) & m];
        let delayed = a + (b - a) * f;
        self.comb_lp += v[4] * (delayed - self.comb_lp);
        let y = x * v[0] + v[3] * self.comb_lp;
        let y = 2.0 * soft(y * 0.5);
        self.comb[self.comb_w & m] = y;
        self.comb_w = self.comb_w.wrapping_add(1);
        y * v[1]
    }
}

impl Default for FilterState {
    fn default() -> Self {
        Self::new()
    }
}

/// The magnitude of filter `ty` at `f` Hz (linear model, for the display
/// and tests).
pub fn magnitude(ty: usize, c: &FilterCoefs, sr: f32, f: f32) -> f32 {
    use std::f64::consts::PI;
    let v = &c.v;
    // Bilinear-domain analogue prototypes: s = j * tan(pi f / sr) / g.
    let w = (PI * (f as f64).min(sr as f64 * 0.499) / sr as f64).tan();
    let cmul = |a: (f64, f64), b: (f64, f64)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let cdiv = |n: (f64, f64), d: (f64, f64)| {
        let dd = d.0 * d.0 + d.1 * d.1;
        ((n.0 * d.0 + n.1 * d.1) / dd, (n.1 * d.0 - n.0 * d.1) / dd)
    };
    let mag = |a: (f64, f64)| (a.0 * a.0 + a.1 * a.1).sqrt();
    let svf = |g: f64, k: f64| -> [(f64, f64); 3] {
        let s = (0.0, w / g);
        let s2 = cmul(s, s);
        let den = (1.0 + s2.0 + k * s.0, s2.1 + k * s.1);
        [cdiv((1.0, 0.0), den), cdiv(s, den), cdiv(s2, den)]
    };
    let gain = (v[0] * v[1]) as f64;
    let m = match ty {
        F_LADDER => {
            let p = cdiv((1.0, 0.0), (1.0, w / v[20] as f64));
            let p4 = cmul(cmul(p, p), cmul(p, p));
            let k = v[21] as f64;
            mag(cdiv(p4, (1.0 + k * p4.0, k * p4.1)))
        }
        F_LOW | F_BAND | F_HIGH | F_NOTCH => {
            let [lp, bp, hp] = svf(v[20] as f64, v[21] as f64);
            match ty {
                F_LOW => mag(lp),
                F_BAND => mag(bp),
                F_HIGH => mag(hp),
                _ => mag((lp.0 + hp.0, lp.1 + hp.1)),
            }
        }
        F_FORMANT => {
            let mut acc = (0.0, 0.0);
            for b in 0..3 {
                let [_, bp, _] = svf(v[17 + b] as f64, v[5 + 4 * b] as f64);
                acc.0 += bp.0 * v[14 + b] as f64;
                acc.1 += bp.1 * v[14 + b] as f64;
            }
            mag(acc)
        }
        F_COMB => {
            let ph = 2.0 * PI * f as f64 * v[2] as f64 / sr as f64;
            let k = v[3] as f64;
            1.0 / ((1.0 - k * ph.cos()).powi(2) + (k * ph.sin()).powi(2)).sqrt()
        }
        _ => return 1.0,
    };
    (m * gain) as f32
}
