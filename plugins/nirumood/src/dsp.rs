//! The building blocks of a voice: fast curves, the band-limited
//! oscillators, the transistor-ladder filter, the contour generators and
//! small random sources. Everything here is allocation free and cheap.

/// A soft saturator close to tanh for |x| < 3, exactly bounded at +-1.
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Linear below `knee * c`, then a soft knee that never passes `c`.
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

/// 2^x for |x| < 60, relative error under 2e-6 (no libm call).
#[inline]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-60.0, 60.0);
    let i = x.floor();
    let f = x - i;
    // Minimax-style polynomial for 2^f on 0..1.
    let p = 1.0
        + f * (0.693_153_1
            + f * (0.240_153_6 + f * (0.055_826_32 + f * (0.008_989_34 + f * 0.001_877_57))));
    p * f32::from_bits(((i as i32 + 127) as u32) << 23)
}

/// tan(x) for 0 <= x < 1.2 by a [5/4] Pade approximant (error < 1e-6 at 0.8).
#[inline]
pub fn tan_pade(x: f32) -> f32 {
    let x2 = x * x;
    x * (945.0 - 105.0 * x2 + x2 * x2) / (945.0 - 420.0 * x2 + 15.0 * x2 * x2)
}

/// The fractional part (0..1) without a libm call.
#[inline]
pub fn fract(p: f32) -> f32 {
    let f = p - (p as i32) as f32;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

/// A sine of `p` cycles (parabolic approximation, error about 0.1 %).
#[inline]
pub fn sin_t(p: f32) -> f32 {
    let x = fract(p);
    let t = 2.0 * x - 1.0;
    let y = 4.0 * t * (1.0 - t.abs());
    let y = 0.225 * (y * y.abs() - y) + y;
    -y
}

/// A hash of an integer to -1..1.
#[inline]
pub fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / 8_388_608.0 - 1.0
}

/// A fast noise source (xorshift32), uniform in -1..1.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    #[inline]
    pub fn bi(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as i32) as f32 * (1.0 / 2_147_483_648.0)
    }
    /// 0..1
    #[inline]
    pub fn uni(&mut self) -> f32 {
        0.5 * (self.bi() + 1.0)
    }
}

/// White and pink noise (Paul Kellet's economy pink filter).
#[derive(Clone, Copy, Debug)]
pub struct NoiseGen {
    rng: Rng,
    b: [f32; 3],
}

impl NoiseGen {
    pub fn new(seed: u32) -> Self {
        NoiseGen {
            rng: Rng(seed.max(1)),
            b: [0.0; 3],
        }
    }
    #[inline]
    pub fn white(&mut self) -> f32 {
        self.rng.bi()
    }
    #[inline]
    pub fn pink(&mut self) -> f32 {
        let w = self.rng.bi();
        self.b[0] = 0.99765 * self.b[0] + w * 0.099_046;
        self.b[1] = 0.96300 * self.b[1] + w * 0.296_516_4;
        self.b[2] = 0.57000 * self.b[2] + w * 1.052_691_3;
        (self.b[0] + self.b[1] + self.b[2] + w * 0.1848) * 0.25
    }
    pub fn reset(&mut self) {
        self.b = [0.0; 3];
    }
}

// ------------------------------------------------------------ oscillators

/// Two-sample polynomial band-limited step residual.
#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

/// Two-sample polynomial band-limited ramp residual (for corners).
#[inline]
fn blamp(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt - 1.0;
        -x * x * x / 3.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt + 1.0;
        x * x * x / 3.0
    } else {
        0.0
    }
}

pub const W_TRI: usize = 0;
pub const W_SHARK: usize = 1;
pub const W_SAW: usize = 2;
pub const W_SQUARE: usize = 3;
pub const W_WIDE: usize = 4;
pub const W_NARROW: usize = 5;
/// The pulse width of Square, Wide and Narrow.
pub const PULSE_WIDTHS: [f32; 3] = [0.5, 0.3, 0.12];

#[inline]
fn tri(p: f32, dt: f32) -> f32 {
    // -1 at phase 0, +1 at phase 0.5.
    let naive = if p < 0.5 {
        4.0 * p - 1.0
    } else {
        3.0 - 4.0 * p
    };
    let k = 8.0 * dt;
    naive + k * blamp(p, dt) - k * blamp(fract(p + 0.5), dt)
}

#[inline]
fn saw(p: f32, dt: f32) -> f32 {
    2.0 * p - 1.0 - blep(p, dt)
}

#[inline]
fn pulse(p: f32, dt: f32, w: f32) -> f32 {
    let naive = if p < w { 1.0 } else { -1.0 };
    // DC removed, so a narrow pulse sits around zero like after a coupling cap.
    naive + blep(p, dt) - blep(fract(p - w + 1.0), dt) - (2.0 * w - 1.0)
}

/// One band-limited oscillator sample of `wave` at phase `p` (0..1) with
/// increment `dt`; `pw` adds to the pulse width.
#[inline]
pub fn wave(wave: usize, p: f32, dt: f32, pw: f32) -> f32 {
    match wave {
        W_TRI => tri(p, dt),
        // The triangle-saw hybrid: half of each, band-limited.
        W_SHARK => 0.62 * (tri(p, dt) + saw(fract(p + 0.25), dt)),
        W_SAW => saw(p, dt),
        _ => {
            let w0 = PULSE_WIDTHS[(wave - W_SQUARE).min(2)];
            let w = (w0 + pw).clamp(0.04, 0.96);
            pulse(p, dt.min(0.5 * w.min(1.0 - w)), w)
        }
    }
}

/// A naive (not band-limited) wave for slow modulation use, -1..1.
#[inline]
pub fn wave_lfo(wave: usize, p: f32, pw: f32) -> f32 {
    match wave {
        W_TRI => {
            if p < 0.5 {
                4.0 * p - 1.0
            } else {
                3.0 - 4.0 * p
            }
        }
        W_SHARK => {
            let t = if p < 0.5 {
                4.0 * p - 1.0
            } else {
                3.0 - 4.0 * p
            };
            0.5 * (t + 2.0 * fract(p + 0.25) - 1.0)
        }
        W_SAW => 2.0 * p - 1.0,
        _ => {
            let w0 = PULSE_WIDTHS[(wave - W_SQUARE).min(2)];
            if p < (w0 + pw).clamp(0.04, 0.96) {
                1.0
            } else {
                -1.0
            }
        }
    }
}

// ------------------------------------------------------------ the ladder

/// A four-pole transistor ladder in zero-delay-feedback form (TPT one-poles):
/// the feedback loop is solved without a unit delay, the input pair
/// saturates like the differential stage at the bottom of the ladder and
/// each pole saturates softly. Resonance above k = 4 oscillates at the
/// cutoff, bounded by the saturation. DC gain falls as 1 / (1 + k) (the
/// bass loss of the original) unless compensated.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ladder {
    s: [f32; 4],
}

impl Ladder {
    pub fn reset(&mut self) {
        self.s = [0.0; 4];
    }

    /// One sample. `g` = tan(pi fc / fs), `k` 0..4.4, `comp` 0..1 bass
    /// compensation, `two_pole` taps the second pole.
    #[inline]
    pub fn tick(&mut self, x: f32, g: f32, k: f32, comp: f32, two_pole: bool) -> f32 {
        let gg = g / (1.0 + g);
        let b = 1.0 - gg;
        let [s1, s2, s3, s4] = self.s;
        let g2 = gg * gg;
        let g4 = g2 * g2;
        let sigma = b * (gg * g2 * s1 + g2 * s2 + gg * s3 + s4);
        let xin = x * (1.0 + comp * k);
        let y4 = (g4 * xin + sigma) / (1.0 + k * g4);
        let u = soft(xin - k * y4);
        let mut inp = u;
        let mut out2 = 0.0;
        for (i, s) in self.s.iter_mut().enumerate() {
            let v = (inp - *s) * gg;
            let y = v + *s;
            *s = y + v;
            inp = if i < 3 {
                soft(y * 1.15) * (1.0 / 1.15)
            } else {
                y
            };
            if i == 1 {
                out2 = y;
            }
        }
        if two_pole {
            out2
        } else {
            inp
        }
    }

    /// Knock the poles off rest, so a resonant ladder rings at once.
    pub fn kick(&mut self, a: f32) {
        self.s[0] += a;
        self.s[1] += 0.5 * a;
    }

    pub fn is_quiet(&self) -> bool {
        self.s.iter().all(|v| v.abs() < 1e-6)
    }
}

/// The linear ladder's magnitude at `f` (for the display).
pub fn ladder_magnitude(fc: f32, k: f32, comp: f32, two_pole: bool, f: f32) -> f32 {
    // Analog prototype: H = 1 / ((1 + s)^4 + k), s = j f / fc.
    let w = (f / fc.max(1.0)) as f64;
    let (re, im) = (1.0f64, w);
    // (1 + jw)^2
    let (a, b) = (re * re - im * im, 2.0 * re * im);
    // ^4
    let (c, d) = (a * a - b * b, 2.0 * a * b);
    let k = k as f64;
    let den = ((c + k).powi(2) + d * d).sqrt();
    let num = (1.0 + comp as f64 * k)
        * if two_pole {
            (a * a + b * b).sqrt()
        } else {
            1.0
        };
    (num / den) as f32
}

// ------------------------------------------------------------ contours

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Attack,
    Decay,
    Release,
}

/// An ADSR with the snappy curves of an RC contour generator: the attack
/// charges towards 1.5 and turns into the decay on reaching 1, decay and
/// release fall exponentially (the time is to within 1 %).
#[derive(Clone, Copy, Debug)]
pub struct Contour {
    pub level: f32,
    pub stage: Stage,
}

impl Default for Contour {
    fn default() -> Self {
        Contour {
            level: 0.0,
            stage: Stage::Idle,
        }
    }
}

/// Per-sample coefficients for one contour.
#[derive(Clone, Copy, Debug, Default)]
pub struct ContourCoefs {
    pub att: f32,
    pub dec: f32,
    pub sus: f32,
    pub rel: f32,
}

impl ContourCoefs {
    pub fn new(sr: f32, a_ms: f32, d_ms: f32, s: f32, r_ms: f32) -> Self {
        // Attack: 1 - exp(-t/tau) towards 1.5 reaches 1 at t = tau ln 3.
        let att = 1.0 - (-1.0986 / (a_ms.max(0.3) * 0.001 * sr)).exp();
        let dec = 1.0 - (-4.6 / (d_ms.max(0.5) * 0.001 * sr)).exp();
        let rel = 1.0 - (-4.6 / (r_ms.max(0.5) * 0.001 * sr)).exp();
        ContourCoefs {
            att,
            dec,
            sus: s.clamp(0.0, 1.0),
            rel,
        }
    }
}

impl Contour {
    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }
    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }
    #[inline]
    pub fn tick(&mut self, c: &ContourCoefs) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += (1.5 - self.level) * c.att;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level += (c.sus - self.level) * c.dec;
            }
            Stage::Release => {
                self.level -= self.level * c.rel;
                if self.level < 1e-5 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

/// A slow smooth random wanderer in -1..1 (analog drift).
#[derive(Clone, Copy, Debug)]
pub struct Drift {
    pub v: f32,
    target: f32,
    count: u32,
    rng: Rng,
}

impl Drift {
    pub fn new(seed: u32) -> Self {
        let mut rng = Rng(seed.max(1));
        let v = rng.bi() * 0.5;
        Drift {
            v,
            target: v,
            count: 0,
            rng,
        }
    }
    /// Advance by `n` samples with a new target every `period` samples.
    #[inline]
    pub fn step(&mut self, n: u32, period: u32, a: f32) -> f32 {
        if self.count <= n {
            self.target = self.rng.bi();
            self.count = period.max(1);
        } else {
            self.count -= n;
        }
        self.v += (self.target - self.v) * a;
        self.v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_curves_are_accurate() {
        for i in -200..200 {
            let x = i as f32 * 0.1;
            let e = (exp2(x) / x.exp2() - 1.0).abs();
            assert!(e < 1e-5, "exp2 {x}: {e}");
        }
        for i in 0..100 {
            let x = i as f32 * 0.011;
            assert!((tan_pade(x) / x.tan().max(1e-9) - 1.0).abs() < 1e-5 || x == 0.0);
        }
    }

    #[test]
    fn contour_reaches_its_levels() {
        let sr = 48000.0;
        let c = ContourCoefs::new(sr, 10.0, 100.0, 0.5, 100.0);
        let mut e = Contour::default();
        e.gate_on();
        let mut n = 0;
        while e.stage == Stage::Attack {
            e.tick(&c);
            n += 1;
        }
        // Reaches the top at the attack time.
        assert!((n as f32 - 480.0).abs() < 10.0, "{n}");
        for _ in 0..4800 {
            e.tick(&c);
        }
        assert!((e.level - 0.5).abs() < 0.01);
        e.gate_off();
        for _ in 0..4800 {
            e.tick(&c);
        }
        assert!(e.level < 0.006);
    }
}
