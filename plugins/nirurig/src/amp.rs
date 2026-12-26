//! The amp: modelled triode stages, the tone stack, the power amp with sag,
//! presence and depth, and the output transformer. Everything non-linear
//! runs oversampled (`tick` at the oversampled rate); the transformer and
//! the level run at the host rate (`post`).
use crate::voicing::{AmpVoicing, Channel, Stack, Stage, Tubes, MAX_STAGES};
use niruaudio::dsp::{db_to_gain, Biquad, Shape};

/// A smooth saturator: tanh through a rational approximation, exact
/// enough (0.02 % below |x| = 3) and cheap.
#[inline]
pub fn soft(x: f32) -> f32 {
    if x > 3.0 {
        1.0
    } else if x < -3.0 {
        -1.0
    } else {
        let x2 = x * x;
        x * (27.0 + x2) / (27.0 + 9.0 * x2)
    }
}

/// Asymmetric saturation with separate knees for the two halves.
#[inline]
pub fn asym(v: f32, kp: f32, kn: f32) -> f32 {
    if v >= 0.0 {
        kp * soft(v / kp)
    } else {
        kn * soft(v / kn)
    }
}

/// The antiderivative of `soft`, zero at 0 (f64: differences of it are
/// taken over one sample).
#[inline]
pub fn soft_int(x: f64) -> f64 {
    // 0.5 + 4/3 ln 4: the value at 3, where `soft` reaches 1.
    const AT3: f64 = 2.348_392_481_493_187_4;
    let a = x.abs();
    if a >= 3.0 {
        a - 3.0 + AT3
    } else {
        x * x / 18.0 + 4.0 / 3.0 * (x * x / 3.0).ln_1p()
    }
}

#[inline]
fn asym_int(v: f64, kp: f64, kn: f64) -> f64 {
    let k = if v >= 0.0 { kp } else { kn };
    k * k * soft_int(v / k)
}

/// First-order antiderivative anti-aliasing for `asym`: the average of
/// the curve over the step from the last input to this one. On top of
/// the oversampling it takes the aliases of hard drive down by another
/// 15 to 25 dB, for half a sample of delay.
///
/// Most steps stay on one half of the curve and inside its bend, where
/// the average has a closed form without a logarithm (see `asym`); the
/// rest (across zero, into or out of the flat part) take the difference
/// of the antiderivative in f64.
#[derive(Clone, Copy, Debug, Default)]
pub struct Adaa {
    /// The last input, and the same scaled by its half's knee.
    x1: f32,
    u1: f32,
    /// 1 / (3 + u1^2).
    q1: f32,
    /// The antiderivative at the last input (NaN: not known).
    f1: f64,
    kp: f32,
    kn: f32,
    ikp: f32,
    ikn: f32,
    primed: bool,
}

impl Adaa {
    #[inline]
    pub fn asym(&mut self, x: f32, kp: f32, kn: f32) -> f32 {
        if kp != self.kp || kn != self.kn {
            self.kp = kp;
            self.kn = kn;
            self.ikp = 1.0 / kp;
            self.ikn = 1.0 / kn;
        }
        let pos = x >= 0.0;
        let (k, ik) = if pos { (kp, self.ikp) } else { (kn, self.ikn) };
        let u = x * ik;
        if !self.primed {
            // The first sample has no step to average over.
            self.primed = true;
            self.f1 = f64::NAN;
            self.remember(x, u);
            return k * soft(u);
        }
        let x1 = self.x1;
        if pos == (x1 >= 0.0) {
            let w = self.u1;
            let (au, aw) = (u.abs(), w.abs());
            if au < 3.0 && aw < 3.0 {
                // Inside the bend, S(u) = u^2/18 + 4/3 ln(1 + u^2/3):
                //   (S(u) - S(w)) / (u - w) = (u + w)/18
                //       + 4/3 (u + w)/(3 + w^2) * ln(1 + z)/z,
                //   z = (u^2 - w^2)/(3 + w^2),
                // with ln(1 + z)/z from its series for small z: no
                // cancellation however small the step.
                let s = u + w;
                let q = self.q1;
                let z = s * (u - w) * q;
                let l = if z.abs() < 0.05 {
                    let z2 = z * z;
                    (1.0 - 0.5 * z) + z2 * ((1.0 / 3.0 - 0.25 * z) + 0.2 * z2)
                } else {
                    z.ln_1p() / z
                };
                self.f1 = f64::NAN;
                self.remember(x, u);
                return k * (s * (1.0 / 18.0) + (4.0 / 3.0) * s * q * l);
            }
            if au >= 3.0 && aw >= 3.0 {
                // Both on the flat part: the curve is at its limit.
                self.f1 = f64::NAN;
                self.remember(x, u);
                return if pos { k } else { -k };
            }
        }
        // The general case: the antiderivative at both ends.
        let (kp64, kn64) = (kp as f64, kn as f64);
        let xd = x as f64;
        let x1d = x1 as f64;
        let f = asym_int(xd, kp64, kn64);
        let f1 = if self.f1.is_nan() {
            asym_int(x1d, kp64, kn64)
        } else {
            self.f1
        };
        let d = xd - x1d;
        let y = if d.abs() > 1e-5 {
            (f - f1) / d
        } else {
            let m = 0.5 * (xd + x1d);
            let k = if m >= 0.0 { kp64 } else { kn64 };
            k * soft((m / k) as f32) as f64
        };
        self.f1 = f;
        self.remember(x, u);
        y as f32
    }

    /// The same state to the bit (the same output for the same input).
    pub fn same(&self, o: &Adaa) -> bool {
        let a = [
            self.x1, self.u1, self.q1, self.kp, self.kn, self.ikp, self.ikn,
        ];
        let b = [o.x1, o.u1, o.q1, o.kp, o.kn, o.ikp, o.ikn];
        a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits())
            && self.f1.to_bits() == o.f1.to_bits()
            && self.primed == o.primed
    }

    #[inline(always)]
    fn remember(&mut self, x: f32, u: f32) {
        self.x1 = x;
        self.u1 = u;
        self.q1 = 1.0 / (3.0 + u * u);
    }

    #[inline]
    pub fn soft(&mut self, x: f32) -> f32 {
        self.asym(x, 1.0, 1.0)
    }

    pub fn reset(&mut self) {
        *self = Adaa::default();
    }
}

/// A one-pole low-pass by its coefficient.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp1 {
    a: f32,
    z: f32,
}

impl Lp1 {
    pub fn set(&mut self, sr: f32, hz: f32) {
        let f = hz.clamp(1.0, sr * 0.45);
        self.a = 1.0 - (-2.0 * std::f32::consts::PI * f / sr).exp();
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
    pub fn reset(&mut self) {
        self.z = 0.0;
    }
}

/// A one-pole high-pass (the input minus its low-pass).
#[derive(Clone, Copy, Debug, Default)]
pub struct Hp1 {
    lp: Lp1,
}

impl Hp1 {
    pub fn set(&mut self, sr: f32, hz: f32) {
        self.lp.set(sr, hz);
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        x - self.lp.tick(x)
    }
    pub fn reset(&mut self) {
        self.lp.reset();
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct StageDsp {
    adaa: Adaa,
    hp: Hp1,
    gain: f32,
    bias: f32,
    kp: f32,
    kn: f32,
    lp: Lp1,
    shelf: Lp1,
    shelf_g: f32,
    blocking: f32,
    bias_off: f32,
    env: f32,
    env_a: f32,
    env_r: f32,
}

impl StageDsp {
    fn set(&mut self, sr: f32, s: &Stage) {
        self.hp.set(sr, s.hp.max(5.0));
        self.lp.set(sr, s.lp.max(200.0));
        self.gain = db_to_gain(s.gain_db);
        self.bias = s.bias;
        self.kp = s.knee_pos.max(0.05);
        self.kn = s.knee_neg.max(0.05);
        if s.shelf_hz > 1.0 {
            self.shelf.set(sr, s.shelf_hz);
            self.shelf_g = db_to_gain(s.shelf_db.min(0.0)) - 1.0;
        } else {
            self.shelf_g = 0.0;
        }
        self.blocking = s.blocking.max(0.0);
        self.bias_off = asym(self.bias, self.kp, self.kn);
        self.env_a = 1.0 - (-1.0 / (0.002 * sr)).exp();
        self.env_r = 1.0 - (-1.0 / (0.08 * sr)).exp();
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let mut v = self.hp.tick(x);
        if self.shelf_g != 0.0 {
            v += self.shelf_g * self.shelf.tick(v);
        }
        v *= self.gain;
        // Blocking: strong positive swings charge the coupling cap and
        // pull the operating point toward cutoff for a moment.
        let e = v.clamp(0.0, 4.0);
        let c = if e > self.env { self.env_a } else { self.env_r };
        self.env += c * (e - self.env);
        let (b, off) = if self.blocking > 0.0 {
            let b = self.bias - self.blocking * 0.25 * self.env;
            (b, asym(b, self.kp, self.kn))
        } else {
            (self.bias, self.bias_off)
        };
        let y = self.adaa.asym(v + b, self.kp, self.kn) - off;
        // A triode inverts.
        self.lp.tick(-y)
    }

    fn reset(&mut self) {
        self.adaa.reset();
        self.hp.reset();
        self.lp.reset();
        self.shelf.reset();
        self.env = 0.0;
    }
}

/// The passive tone stack, third order, in f64 (well conditioned at the
/// oversampled rate).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fmv {
    b: [f64; 4],
    a: [f64; 4],
    z: [f64; 3],
}

impl Fmv {
    /// The analog coefficients (s domain, ascending powers) for the pots
    /// `t` treble, `m` mid, `l` bass in 0..1.
    #[allow(clippy::too_many_arguments)]
    pub fn analog(
        r1: f64,
        r2: f64,
        r3: f64,
        r4: f64,
        c1: f64,
        c2: f64,
        c3: f64,
        t: f64,
        m: f64,
        l: f64,
    ) -> ([f64; 4], [f64; 4]) {
        let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
        let b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            + (c1 * c2 * r1 * r3 + c1 * c2 * r3 * r4 + c1 * c3 * r3 * r4);
        let b3 = l * m * (c1 * c2 * c3 * r1 * r2 * r3 + c1 * c2 * c3 * r2 * r3 * r4)
            - m * m * (c1 * c2 * c3 * r1 * r3 * r3 + c1 * c2 * c3 * r3 * r3 * r4)
            + m * (c1 * c2 * c3 * r1 * r3 * r3 + c1 * c2 * c3 * r3 * r3 * r4)
            + t * c1 * c2 * c3 * r1 * r3 * r4
            - t * m * c1 * c2 * c3 * r1 * r3 * r4
            + t * l * c1 * c2 * c3 * r1 * r2 * r4;
        let a0 = 1.0;
        let a1 = (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4)
            + m * c3 * r3
            + l * (c1 * r2 + c2 * r2);
        let a2 = m
            * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
            + (c1 * c2 * r1 * r4
                + c1 * c3 * r1 * r4
                + c1 * c2 * r3 * r4
                + c1 * c2 * r1 * r3
                + c1 * c3 * r3 * r4
                + c2 * c3 * r3 * r4);
        let a3 = l * m * (c1 * c2 * c3 * r1 * r2 * r3 + c1 * c2 * c3 * r2 * r3 * r4)
            - m * m * (c1 * c2 * c3 * r1 * r3 * r3 + c1 * c2 * c3 * r3 * r3 * r4)
            + m * (c1 * c2 * c3 * r3 * r3 * r4 + c1 * c2 * c3 * r1 * r3 * r3
                - c1 * c2 * c3 * r1 * r3 * r4)
            + l * c1 * c2 * c3 * r1 * r2 * r4
            + c1 * c2 * c3 * r1 * r3 * r4;
        ([0.0, b1, b2, b3], [a0, a1, a2, a3])
    }

    /// Design for pot positions at `sr` (bilinear transform).
    #[allow(clippy::too_many_arguments)]
    pub fn design(&mut self, st: &Stack, sr: f64, t: f64, m: f64, l: f64) {
        let Stack::Fmv {
            r1,
            r2,
            r3,
            r4,
            c1,
            c2,
            c3,
        } = *st
        else {
            return;
        };
        let (bs, as_) = Fmv::analog(r1, r2, r3, r4, c1, c2, c3, t, m, l);
        let c = 2.0 * sr;
        let (c2_, c3_) = (c * c, c * c * c);
        let (b1, b2, b3) = (bs[1], bs[2], bs[3]);
        let (a0, a1, a2, a3) = (as_[0], as_[1], as_[2], as_[3]);
        let bz = [
            -b1 * c - b2 * c2_ - b3 * c3_,
            -b1 * c + b2 * c2_ + 3.0 * b3 * c3_,
            b1 * c + b2 * c2_ - 3.0 * b3 * c3_,
            b1 * c - b2 * c2_ + b3 * c3_,
        ];
        let az = [
            -a0 - a1 * c - a2 * c2_ - a3 * c3_,
            -3.0 * a0 - a1 * c + a2 * c2_ + 3.0 * a3 * c3_,
            -3.0 * a0 + a1 * c + a2 * c2_ - 3.0 * a3 * c3_,
            -a0 + a1 * c - a2 * c2_ + a3 * c3_,
        ];
        let k = 1.0 / az[0];
        self.b = [bz[0] * k, bz[1] * k, bz[2] * k, bz[3] * k];
        self.a = [1.0, az[1] * k, az[2] * k, az[3] * k];
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[1] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[2] * y + self.z[2];
        self.z[2] = self.b[3] * x - self.a[3] * y;
        y as f32
    }

    pub fn reset(&mut self) {
        self.z = [0.0; 3];
    }

    /// The magnitude at `f` (tests, drawing).
    pub fn magnitude(&self, sr: f64, f: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * f / sr;
        let mut nr = 0.0;
        let mut ni = 0.0;
        let mut dr = 0.0;
        let mut di = 0.0;
        for k in 0..4 {
            let (s, c) = (-(w * k as f64)).sin_cos();
            nr += self.b[k] * c;
            ni += self.b[k] * s;
            dr += self.a[k] * c;
            di += self.a[k] * s;
        }
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

/// The audio taper of a bass pot.
pub fn log_taper(x: f32) -> f64 {
    let x = x.clamp(0.0, 1.0) as f64;
    (10f64.powf(2.0 * x) - 1.0) / 99.0
}

/// Knob settings the amp reads (0..10 knobs, as the parameters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knobs {
    pub gain: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub presence: f32,
    pub depth: f32,
    pub master: f32,
    /// 0..100, 50 is the voicing's own sag.
    pub sag: f32,
    pub bright: bool,
    pub tubes: Tubes,
    pub channel: usize,
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs {
            gain: 5.0,
            bass: 5.0,
            mid: 5.0,
            treble: 5.0,
            presence: 5.0,
            depth: 5.0,
            master: 5.0,
            sag: 50.0,
            bright: false,
            tubes: Tubes::T6L6,
            channel: 0,
        }
    }
}

/// A gain that glides per sample (no zipper on knob moves).
#[derive(Clone, Copy, Debug, Default)]
struct Glide {
    v: f32,
    t: f32,
    k: f32,
}

impl Glide {
    fn set(&mut self, t: f32, snap: bool) {
        self.t = t;
        if snap {
            self.v = t;
        }
    }
    #[inline]
    fn next(&mut self) -> f32 {
        self.v += self.k * (self.t - self.v);
        self.v
    }
}

/// The power tube character: knees and a voicing peak before them.
#[derive(Clone, Copy, Debug)]
struct PowerChar {
    kp: f32,
    kn: f32,
    eq_hz: f32,
    eq_db: f32,
}

fn power_char(t: Tubes) -> [PowerChar; 2] {
    let c6 = PowerChar {
        kp: 1.25,
        kn: 1.25,
        eq_hz: 650.0,
        eq_db: -1.5,
    };
    let c34 = PowerChar {
        kp: 0.92,
        kn: 1.04,
        eq_hz: 1100.0,
        eq_db: 2.0,
    };
    match t {
        Tubes::T6L6 => [c6, c6],
        Tubes::El34 => [c34, c34],
        Tubes::Both => [c6, c34],
        Tubes::El84 => {
            let c = PowerChar {
                kp: 0.78,
                kn: 0.92,
                eq_hz: 2200.0,
                eq_db: 2.5,
            };
            [c, c]
        }
        Tubes::Solid => {
            // Solid state: symmetric and firm.
            let c = PowerChar {
                kp: 0.62,
                kn: 0.62,
                eq_hz: 1000.0,
                eq_db: 0.0,
            };
            [c, c]
        }
    }
}

/// The amp at the oversampled rate.
#[derive(Clone, Debug)]
pub struct AmpDsp {
    sr: f32,
    host: f32,
    tight: [Biquad; 2],
    mid: Biquad,
    bright: Biquad,
    bright_on: bool,
    stages: [StageDsp; MAX_STAGES],
    n: usize,
    drive_at: usize,
    drive: Glide,
    fmv: Fmv,
    active: [Biquad; 3],
    is_active: bool,
    stack_g: Glide,
    tube_eq: [Biquad; 2],
    p_adaa: [Adaa; 2],
    pc: [PowerChar; 2],
    presence: Biquad,
    depth: Biquad,
    power: Glide,
    comp: Glide,
    sag_amt: f32,
    sag_env: f32,
    sag_a: f32,
    sag_r: f32,
    // Host rate.
    xfmr: [Biquad; 2],
    out: Glide,
    last: Option<(usize, Knobs)>,
    voicing_gen: u64,
}

impl AmpDsp {
    /// `sr` is the oversampled rate, `host` the host rate.
    pub fn new(sr: f32, host: f32) -> AmpDsp {
        let g = Glide {
            v: 0.0,
            t: 0.0,
            k: 1.0 - (-1.0 / (0.015 * sr)).exp(),
        };
        AmpDsp {
            sr,
            host,
            tight: [Biquad::default(); 2],
            mid: Biquad::default(),
            bright: Biquad::default(),
            bright_on: false,
            stages: [StageDsp::default(); MAX_STAGES],
            n: 0,
            drive_at: 0,
            drive: g,
            fmv: Fmv::default(),
            active: [Biquad::default(); 3],
            is_active: false,
            stack_g: g,
            tube_eq: [Biquad::default(); 2],
            p_adaa: [Adaa::default(); 2],
            pc: power_char(Tubes::T6L6),
            presence: Biquad::default(),
            depth: Biquad::default(),
            power: g,
            comp: g,
            sag_amt: 0.0,
            sag_env: 0.0,
            sag_a: 1.0 - (-1.0 / (0.02 * sr)).exp(),
            sag_r: 1.0 - (-1.0 / (0.25 * sr)).exp(),
            xfmr: [Biquad::default(); 2],
            out: Glide {
                v: 0.0,
                t: 0.0,
                k: 1.0 - (-1.0 / (0.015 * host)).exp(),
            },
            last: None,
            voicing_gen: u64::MAX,
        }
    }

    /// Change the oversampled rate (the quality switch).
    pub fn set_rate(&mut self, sr: f32) {
        if (sr - self.sr).abs() > 1.0 {
            *self = AmpDsp::new(sr, self.host);
        }
    }

    /// Set the voicing and the knobs (cheap when nothing changed; no
    /// allocation). `gen` changes whenever `v` is another voicing.
    /// `level_db` is the amp level parameter plus any calibration.
    pub fn configure(&mut self, v: &AmpVoicing, gen: u64, k: &Knobs, level_db: f32) {
        let ch_i = k.channel.min(v.channels.len() - 1);
        let first = self.last.is_none() || gen != self.voicing_gen;
        let changed = first || self.last != Some((ch_i, *k));
        self.out.set(
            db_to_gain(level_db + v.trim_db + v.channels[ch_i].trim_db),
            first,
        );
        if !changed {
            return;
        }
        let structural = first || self.last.map(|l| l.0) != Some(ch_i);
        let sr = self.sr;
        let ch: &Channel = &v.channels[ch_i];
        if structural {
            self.n = ch.stages.len().min(MAX_STAGES);
            for (i, s) in ch.stages.iter().take(self.n).enumerate() {
                self.stages[i].set(sr, s);
                if first {
                    self.stages[i].reset();
                }
            }
            self.drive_at = ch.drive_at.min(self.n);
            let q = std::f32::consts::FRAC_1_SQRT_2;
            for t in &mut self.tight {
                t.design(Shape::HighPass, sr, ch.tight.max(10.0), q, 0.0);
            }
            self.mid
                .design(Shape::Peak, sr, ch.mid_hz, ch.mid_q.max(0.2), ch.mid_db);
            self.xfmr[0].design(Shape::HighPass, self.host, v.xfmr_lo.max(10.0), 0.6, 0.0);
            self.xfmr[1].design(
                Shape::LowPass,
                self.host,
                v.xfmr_hi.min(self.host * 0.45),
                0.65,
                0.0,
            );
        }
        // The gain knob, on an audio taper.
        let gn = (k.gain / 10.0).clamp(0.0, 1.0);
        let drive_db = ch.drive_lo + (ch.drive_hi - ch.drive_lo) * gn;
        self.drive.set(db_to_gain(drive_db), first);
        // Bright: strongest at low gain, as a real bright cap.
        self.bright_on = k.bright;
        let bright_db = ch.bright_db * (1.0 - 0.7 * gn);
        self.bright
            .design(Shape::HighShelf, sr, ch.bright_hz, 0.7, bright_db.max(0.0));
        // The tone stack.
        match &v.stack {
            Stack::Fmv { .. } => {
                self.is_active = false;
                let t = (k.treble / 10.0).clamp(0.0, 1.0) as f64;
                let m = (v.mid_lo + (v.mid_hi - v.mid_lo) * (k.mid / 10.0).clamp(0.0, 1.0)) as f64;
                let l = log_taper(k.bass / 10.0);
                self.fmv.design(&v.stack, sr as f64, t, m, l);
            }
            Stack::Active {
                bass_hz,
                mid_hz,
                treble_hz,
                range_db,
                mid_q,
            } => {
                self.is_active = true;
                let g = |x: f32| (x - 5.0) / 5.0 * range_db;
                self.active[0].design(Shape::LowShelf, sr, *bass_hz, 0.7, g(k.bass));
                self.active[1].design(Shape::Peak, sr, *mid_hz, *mid_q, g(k.mid));
                self.active[2].design(Shape::HighShelf, sr, *treble_hz, 0.7, g(k.treble));
            }
        }
        self.stack_g.set(db_to_gain(ch.stack_db), first);
        // The power amp.
        self.pc = power_char(k.tubes);
        for (i, eq) in self.tube_eq.iter_mut().enumerate() {
            eq.design(Shape::Peak, sr, self.pc[i].eq_hz, 0.8, self.pc[i].eq_db);
        }
        let pres = (k.presence - 5.0) / 5.0 * v.presence_db;
        self.presence
            .design(Shape::HighShelf, sr, v.presence_hz, 0.7, pres);
        let dep = (k.depth / 10.0) * v.depth_db;
        self.depth.design(Shape::Peak, sr, v.depth_hz, 1.1, dep);
        let mn = (k.master / 10.0).clamp(0.0, 1.0);
        let p_db = v.power_lo + (v.power_hi - v.power_lo) * mn;
        self.power.set(db_to_gain(p_db), first);
        // Keep the level roughly steady as the master drives harder.
        self.comp.set(db_to_gain(-0.7 * p_db), first);
        self.sag_amt = (v.sag * k.sag / 50.0).clamp(0.0, 1.5);
        self.last = Some((ch_i, *k));
        self.voicing_gen = gen;
    }

    /// One oversampled sample through the preamp, the stack and the power amp.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let t0 = self.tight[0].tick(x);
        let mut y = self.tight[1].tick(t0);
        if self.bright_on {
            y = self.bright.tick(y);
        }
        y = self.mid.tick(y);
        let drive = self.drive.next();
        for i in 0..self.n {
            if i == self.drive_at {
                y *= drive;
            }
            y = self.stages[i].tick(y);
        }
        if self.drive_at >= self.n {
            y *= drive;
        }
        y = if self.is_active {
            let a0 = self.active[0].tick(y);
            let a1 = self.active[1].tick(a0);
            self.active[2].tick(a1)
        } else {
            self.fmv.tick(y)
        };
        y *= self.stack_g.next();
        // Power amp.
        y *= self.power.next();
        y = self.depth.tick(self.presence.tick(y));
        self.power_tick(y)
    }

    /// `tick` over a block, one part of the circuit after the other: the
    /// same operations on every sample in the same order (the samples to
    /// the bit), but each loop only waits on its own part's state, so the
    /// processor works on many samples at once instead of on one long
    /// chain per sample.
    pub fn process_block(&mut self, buf: &mut [f32]) {
        for v in buf.iter_mut() {
            *v = self.tight[0].tick(*v);
        }
        for v in buf.iter_mut() {
            *v = self.tight[1].tick(*v);
        }
        if self.bright_on {
            for v in buf.iter_mut() {
                *v = self.bright.tick(*v);
            }
        }
        for v in buf.iter_mut() {
            *v = self.mid.tick(*v);
        }
        for i in 0..self.n {
            if i == self.drive_at {
                for v in buf.iter_mut() {
                    *v *= self.drive.next();
                }
            }
            let st = &mut self.stages[i];
            for v in buf.iter_mut() {
                *v = st.tick(*v);
            }
        }
        if self.drive_at >= self.n {
            for v in buf.iter_mut() {
                *v *= self.drive.next();
            }
        }
        if self.is_active {
            for a in &mut self.active {
                for v in buf.iter_mut() {
                    *v = a.tick(*v);
                }
            }
        } else {
            for v in buf.iter_mut() {
                *v = self.fmv.tick(*v);
            }
        }
        for v in buf.iter_mut() {
            *v *= self.stack_g.next();
            *v *= self.power.next();
        }
        for v in buf.iter_mut() {
            *v = self.presence.tick(*v);
        }
        for v in buf.iter_mut() {
            *v = self.depth.tick(*v);
        }
        self.power_block(buf);
    }

    /// The power amp over a block. With the same tube on both sides
    /// (every setting but BOTH) the two halves have the same filter and
    /// curve in the same state, so they give the same sample: it is
    /// worked out once and added twice, the same sums to the bit.
    fn power_block(&mut self, buf: &mut [f32]) {
        let twin = self.pc[0].kp.to_bits() == self.pc[1].kp.to_bits()
            && self.pc[0].kn.to_bits() == self.pc[1].kn.to_bits()
            && self.tube_eq[0].same(&self.tube_eq[1])
            && self.p_adaa[0].same(&self.p_adaa[1]);
        if !twin {
            for v in buf.iter_mut() {
                *v = self.power_tick(*v);
            }
            return;
        }
        let (kp, kn) = (self.pc[0].kp, self.pc[0].kn);
        for v in buf.iter_mut() {
            let h = (1.0 - 0.45 * self.sag_amt * self.sag_env).max(0.35);
            let ih = 1.0 / h;
            let u = self.tube_eq[0].tick(*v) * ih;
            let t = 0.5 * h * self.p_adaa[0].asym(u, kp, kn);
            let mut out = 0.0;
            out += t;
            out += t;
            let e = out.abs();
            let a = if e > self.sag_env {
                self.sag_a
            } else {
                self.sag_r
            };
            self.sag_env += a * (e - self.sag_env);
            *v = out * self.comp.next();
        }
        self.tube_eq[1] = self.tube_eq[0];
        self.p_adaa[1] = self.p_adaa[0];
    }

    /// The power amp for one sample (after presence and depth).
    #[inline(always)]
    fn power_tick(&mut self, y: f32) -> f32 {
        let h = (1.0 - 0.45 * self.sag_amt * self.sag_env).max(0.35);
        let ih = 1.0 / h;
        let mut out = 0.0;
        for ((c, eq), ad) in self
            .pc
            .iter()
            .zip(self.tube_eq.iter_mut())
            .zip(self.p_adaa.iter_mut())
        {
            let u = eq.tick(y) * ih;
            out += 0.5 * h * ad.asym(u, c.kp, c.kn);
        }
        let e = out.abs();
        let a = if e > self.sag_env {
            self.sag_a
        } else {
            self.sag_r
        };
        self.sag_env += a * (e - self.sag_env);
        out * self.comp.next()
    }

    /// The output transformer and level, at the host rate.
    #[inline]
    pub fn post(&mut self, x: f32) -> f32 {
        let h = self.xfmr[0].tick(x);
        self.xfmr[1].tick(h) * self.out.next()
    }

    pub fn reset(&mut self) {
        for t in &mut self.tight {
            t.reset();
        }
        self.mid.reset();
        self.bright.reset();
        for s in &mut self.stages {
            s.reset();
        }
        self.fmv.reset();
        for a in &mut self.active {
            a.reset();
        }
        for t in &mut self.tube_eq {
            t.reset();
        }
        for a in &mut self.p_adaa {
            a.reset();
        }
        self.presence.reset();
        self.depth.reset();
        for x in &mut self.xfmr {
            x.reset();
        }
        self.sag_env = 0.0;
    }
}
