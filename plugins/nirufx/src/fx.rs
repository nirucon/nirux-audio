//! The NIRUFX engine: one LFO family, nine modulation modes and the Sweep
//! filter (`crate::sweep`, which runs on its own clock).
//!
//! Signal flow (per channel):
//!
//! ```text
//! in -+-> Low Keep split --low--------------------------------------+
//!     |        |                                                    |
//!     |        +--high--> Drive --> mode (A, crossfading to B) --> Vintage (BBD dark,
//!     |                                                     sat, noise) --> Tone --+
//!     +--dry------------------------------------------------------------ Mix <-----+--> Output
//! ```
//!
//! Depth 0 means "no effect": the wet path fades in over the first 12 % of
//! Depth, so every mode is transparent at 0. Mode and Order changes
//! crossfade between two banks of state; the new bank's delay lines are
//! prefilled from the input history, so nothing starts from silence.
use crate::params::*;
use niruaudio::dsp::{Biquad, DenormalGuard, Noise, Shape};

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

/// sin(2 pi p), a fast polynomial (error about 0.001), any p.
#[inline]
pub fn sin_t(p: f32) -> f32 {
    let x = fract(p); // 0..1
    let t = 2.0 * x - 1.0; // -1..1, sin(2 pi x) = -sin(pi t)
    let y = 4.0 * t * (1.0 - t.abs());
    let y = 0.225 * (y * y.abs() - y) + y;
    -y
}

/// A soft clip that reaches exactly 1 at 3 (a rational tanh).
#[inline]
pub fn softclip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

#[inline]
fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// The LFO shapes, -1..1, all continuous (square and saw are rounded so a
/// modulated delay never jumps). `ph` counts whole cycles for Random.
pub fn shape_value(shape: usize, ph: f64, seed: u32) -> f32 {
    let mut n = ph as i64;
    if (n as f64) > ph {
        n -= 1;
    }
    let p = ((ph - n as f64) as f32).clamp(0.0, 1.0);
    match shape {
        0 => sin_t(p),
        1 => 1.0 - 4.0 * (fract(p + 0.25) - 0.5).abs(),
        2 => softclip(3.0 * sin_t(p)),
        3 => {
            if p < 0.9 {
                -1.0 + 2.0 * p / 0.9
            } else {
                // A quick cosine fall back to the start.
                sin_t((p - 0.9) * 5.0 + 0.25)
            }
        }
        4 => {
            let k = n as u32;
            let a = hash(k ^ seed.wrapping_mul(0x51ED_270B));
            let b = hash(k.wrapping_add(1) ^ seed.wrapping_mul(0x51ED_270B));
            let t = p * p * (3.0 - 2.0 * p);
            a + (b - a) * t
        }
        _ => {
            // A lamp and photocell: quick to light, slow to fade.
            let q = if p < 0.3 {
                p / 0.3 * 0.5
            } else {
                0.5 + (p - 0.3) / 0.7 * 0.5
            };
            let u = 0.5 - 0.5 * sin_t(q + 0.25);
            2.0 * u * u - 1.0
        }
    }
}

/// A delay line of a power-of-two length. Reads happen before the write
/// of the current sample; a delay of `d` samples reads x[n - d].
#[derive(Clone)]
pub struct Delay {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        let len = len.next_power_of_two();
        Delay {
            buf: vec![0.0; len],
            mask: len - 1,
            w: 0,
        }
    }
    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) & self.mask;
    }
    #[inline]
    fn read_int(&self, k: usize) -> f32 {
        self.buf[self.w.wrapping_sub(k) & self.mask]
    }
    /// Four-point Hermite read, `d` >= 2 samples.
    #[inline]
    fn read(&self, d: f32) -> f32 {
        let d = d.clamp(2.0, (self.mask - 4) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let m = self.mask;
        let base = self.w.wrapping_sub(i);
        let xm1 = self.buf[base.wrapping_add(1) & m];
        let x0 = self.buf[base & m];
        let x1 = self.buf[base.wrapping_sub(1) & m];
        let x2 = self.buf[base.wrapping_sub(2) & m];
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * f + c2) * f + c1) * f + x0
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    fn copy_from(&mut self, o: &Delay) {
        self.buf.copy_from_slice(&o.buf);
        self.w = o.w;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prog {
    pub mode: usize,
    pub order: usize,
    /// Sweep mode: the filter type (a change crossfades the banks); 0 in
    /// the other modes.
    pub kind: usize,
}

/// Everything a mode needs for one sample.
pub struct Frame {
    /// Main LFO phase (cycles) per channel, spread included.
    pub ph: [f64; 2],
    /// A fast LFO (ensemble shimmer, drift flutter).
    pub fast: [f64; 2],
    /// A second, slightly faster LFO (ensemble 6 phase).
    pub second: [f64; 2],
    /// A slow wander (drift).
    pub wander: [f64; 2],
    pub shape_a: usize,
    pub shape_b: usize,
    /// Weight of `shape_b` while the shape crossfades.
    pub shape_t: f32,
    pub depth: f32,
    pub fb: f32,
    pub pol: f32,
    pub center: f32,
    pub vint: f32,
    /// Stereo offset in cycles (0..0.5).
    pub spread: f32,
    /// Samples per millisecond.
    pub ms: f32,
    pub sr: f32,
    pub ring_hz: f32,
    pub tz_full: [f32; 2],
    pub tz_hi: [f32; 2],
    /// The input level (the larger channel) for the sweep's envelope.
    pub level: f32,
}

impl Frame {
    #[inline]
    pub fn lfo(&self, ph: f64, seed: u32) -> f32 {
        let a = shape_value(self.shape_a, ph, seed);
        if self.shape_t <= 0.0 {
            a
        } else {
            a + (shape_value(self.shape_b, ph, seed) - a) * self.shape_t
        }
    }
}

/// The fixed reference delay of the through-zero flanger.
pub const TZ_MS: f32 = 3.0;

/// The flanger's middle delay in ms for Center 0..1.
pub fn flanger_ms(center: f32) -> f32 {
    0.25 * (center * 5.0).exp2()
}

/// The phaser's middle break frequency for Center 0..1.
pub fn phaser_hz(center: f32) -> f32 {
    80.0 * (center * 5.0).exp2()
}

pub const PHASER_OCT: f32 = 2.6;
pub const FLANGER_OCT: f32 = 2.5;
const STAGGER: [f32; 12] = [
    0.0, 0.42, -0.18, 0.9, 0.2, -0.3, 0.6, 0.1, -0.12, 0.35, 0.75, -0.25,
];

/// One set of mode state; two banks crossfade on a mode change.
struct Bank {
    dl: [Delay; 2],
    /// Slewed delay per voice and channel (samples).
    d: [[f32; 6]; 2],
    fresh: bool,
    ap: [[f32; 12]; 2],
    a: [[f32; 12]; 2],
    da: [[f32; 12]; 2],
    tick_count: u32,
    /// Gliding voice targets and their steps per sample.
    m: [[f32; 6]; 2],
    dm: [[f32; 6]; 2],
    last: [f32; 2],
    damp: [f32; 2],
    damp_a: f32,
    xo: [Biquad; 2],
    horn_speed: f32,
    drum_speed: f32,
    horn: f64,
    drum: f64,
    ring: f64,
    ring2: f64,
    /// Sweep mode's filter and clock (each bank has one, so a type change
    /// crossfades like a mode change).
    sw: crate::sweep::Sweep,
}

/// The largest delay change per sample (pitch stays within 0.7..1.3).
const SLEW: f32 = 0.3;
/// The LFO is evaluated every `PLAN` samples and glided in between.
const PLAN: u32 = 8;

impl Bank {
    fn new(sr: f32, len: usize) -> Self {
        let mut b = Bank {
            dl: [Delay::new(len), Delay::new(len)],
            d: [[0.0; 6]; 2],
            fresh: true,
            ap: [[0.0; 12]; 2],
            a: [[0.0; 12]; 2],
            da: [[0.0; 12]; 2],
            tick_count: 0,
            m: [[0.0; 6]; 2],
            dm: [[0.0; 6]; 2],
            last: [0.0; 2],
            damp: [0.0; 2],
            damp_a: 1.0 - (-std::f32::consts::TAU * 4500.0 / sr).exp(),
            xo: [Biquad::default(); 2],
            horn_speed: 0.8,
            drum_speed: 0.65,
            horn: 0.0,
            drum: 0.0,
            ring: 0.0,
            ring2: 0.0,
            sw: crate::sweep::Sweep::new(sr),
        };
        b.design(
            sr,
            Prog {
                mode: 0,
                order: 0,
                kind: 0,
            },
        );
        b
    }

    fn design(&mut self, sr: f32, prog: Prog) {
        let f = if prog.mode == ROTARY { 800.0 } else { 650.0 };
        for x in &mut self.xo {
            x.design(Shape::LowPass, sr, f, 0.707, 0.0);
        }
    }

    /// Start `prog` from the input history `hist` (the driven high band).
    fn activate(&mut self, sr: f32, prog: Prog, hist: &[Delay; 2], rotary_speed: (f32, f32)) {
        if prog.mode == ROTARY {
            // Mono in: the horn line gets the average, the drum line too
            // (it carries the low band, close enough for a 40 ms fade).
            for k in 0..self.dl[0].buf.len() {
                let m = 0.5 * (hist[0].buf[k] + hist[1].buf[k]);
                self.dl[0].buf[k] = m;
                self.dl[1].buf[k] = 0.0;
            }
            self.dl[0].w = hist[0].w;
            self.dl[1].w = hist[0].w;
            self.horn_speed = rotary_speed.0;
            self.drum_speed = rotary_speed.1;
        } else if matches!(prog.mode, CHORUS | ENSEMBLE | FLANGER | VIBRATO | DRIFT) {
            self.dl[0].copy_from(&hist[0]);
            self.dl[1].copy_from(&hist[1]);
        }
        self.fresh = true;
        self.ap = [[0.0; 12]; 2];
        self.last = [0.0; 2];
        self.damp = [0.0; 2];
        self.tick_count = 0;
        for x in &mut self.xo {
            x.reset();
        }
        self.design(sr, prog);
    }

    fn clear(&mut self) {
        self.dl[0].clear();
        self.dl[1].clear();
        self.fresh = true;
        self.tick_count = 0;
        self.ap = [[0.0; 12]; 2];
        self.last = [0.0; 2];
        self.damp = [0.0; 2];
        for x in &mut self.xo {
            x.reset();
        }
    }

    #[inline]
    fn slew(&mut self, ch: usize, v: usize, target: f32) -> f32 {
        let d = &mut self.d[ch][v];
        if self.fresh {
            *d = target;
        } else {
            *d += (target - *d).clamp(-SLEW, SLEW);
        }
        *d
    }

    #[inline]
    fn fbclip(w: f32, vint: f32) -> f32 {
        let modern = 2.0 * softclip(0.5 * w);
        let vintage = softclip(w);
        modern + (vintage - modern) * vint
    }

    #[inline]
    fn damped(&mut self, ch: usize, v: f32, vint: f32) -> f32 {
        self.damp[ch] += self.damp_a * (v - self.damp[ch]);
        v + (self.damp[ch] - v) * vint
    }

    #[inline]
    fn aim(&mut self, ch: usize, k: usize, target: f32) {
        if self.fresh {
            self.m[ch][k] = target;
            self.dm[ch][k] = 0.0;
        } else {
            self.dm[ch][k] = (target - self.m[ch][k]) * (1.0 / PLAN as f32);
        }
    }

    #[inline]
    fn glide(&mut self, ch: usize, k: usize) -> f32 {
        self.m[ch][k] += self.dm[ch][k];
        self.m[ch][k]
    }

    /// The LFO work, once every `PLAN` samples: where each voice's delay
    /// (or gain) should be next; the samples in between glide there.
    fn plan(&mut self, prog: Prog, f: &Frame) {
        let o = prog.order.min(2);
        let ms = f.ms;
        match prog.mode {
            CHORUS => {
                let n = o + 1;
                let base = (4.0 + 20.0 * f.center) * ms;
                let sweep = f.depth * 4.0 * ms;
                for ch in 0..2 {
                    for k in 0..n {
                        let m = f.lfo(f.ph[ch] + k as f64 / n as f64, 7);
                        self.aim(ch, k, base + k as f32 * 1.7 * ms + sweep * m);
                    }
                }
            }
            ENSEMBLE => {
                let base = (5.0 + 9.0 * f.center) * ms;
                let slow = f.depth * 2.4 * ms;
                let fast = f.depth * [0.25, 0.6, 0.3][o] * ms;
                let taps = if o == 2 { 6 } else { 3 };
                for ch in 0..2 {
                    for k in 0..taps {
                        let off = (k % 3) as f64 / 3.0;
                        let m = if k < 3 {
                            f.lfo(f.ph[ch] + off, 7) * slow
                                + sin_t((f.fast[ch] + off) as f32) * fast
                        } else {
                            f.lfo(f.second[ch] + off + 1.0 / 6.0, 1) * slow * 0.8
                                + sin_t((f.fast[ch] + off + 1.0 / 6.0) as f32) * fast
                        };
                        self.aim(ch, k, base + m);
                    }
                }
            }
            FLANGER => {
                let mid = flanger_ms(f.center) * ms;
                let top = 25.0 * ms;
                for ch in 0..2 {
                    let m = f.lfo(f.ph[ch], 7);
                    match o {
                        0 => self.aim(ch, 0, (mid * (f.depth * FLANGER_OCT * m).exp2()).min(top)),
                        1 => {
                            let k = ((f.center - 0.5) * 1.2 + f.depth * 0.95 * m).clamp(-0.98, 1.5);
                            self.aim(ch, 0, TZ_MS * ms * (1.0 + k));
                        }
                        _ => {
                            let e = (f.depth * FLANGER_OCT * m).exp2();
                            self.aim(ch, 0, (mid * e).min(top));
                            self.aim(ch, 1, (mid * 1.07 / e).min(top));
                        }
                    }
                }
            }
            PHASER => {
                let n = [4, 8, 12][o];
                let fc = phaser_hz(f.center);
                for ch in 0..2 {
                    let m = f.lfo(f.ph[ch], 7);
                    let hz = fc * (f.depth * PHASER_OCT * m).exp2();
                    for (k, st) in STAGGER.iter().enumerate().take(n) {
                        let fk = (hz * (1.0 + f.vint * st)).clamp(15.0, 0.3 * f.sr);
                        let t = (std::f32::consts::PI * fk / f.sr).tan();
                        let a = (t - 1.0) / (t + 1.0);
                        if self.fresh {
                            self.a[ch][k] = a;
                            self.da[ch][k] = 0.0;
                        } else {
                            self.da[ch][k] = (a - self.a[ch][k]) * (1.0 / PLAN as f32);
                        }
                    }
                }
            }
            VIBRATO => {
                let range = [1.5, 3.5, 7.0][o] * ms;
                for ch in 0..2 {
                    let m = f.lfo(f.ph[ch], 7);
                    self.aim(ch, 0, range + 0.4 * ms + range * f.depth * m);
                }
            }
            TREMOLO => {
                for ch in 0..2 {
                    let u = 0.5 - 0.5 * f.lfo(f.ph[ch], 7);
                    self.aim(ch, 0, u);
                }
            }
            DRIFT => {
                let a = [6.0, 10.0, 16.0][o] * ms;
                for ch in 0..2 {
                    let seed = if o == 2 { 7 + ch as u32 * 31 } else { 7 };
                    let m = 0.65 * f.lfo(f.ph[ch], seed)
                        + 0.35 * shape_value(4, f.wander[ch], seed + 3);
                    let flutter = if o >= 1 {
                        0.1 * ms * f.depth * shape_value(4, f.fast[ch] * 1.3, seed + 5)
                    } else {
                        0.0
                    };
                    self.aim(ch, 0, 1.5 * ms + a + a * f.depth * m + flutter);
                }
            }
            _ => {}
        }
    }

    /// One stereo sample: returns (wet, reference full band, reference high band).
    #[inline]
    fn tick(
        &mut self,
        prog: Prog,
        f: &Frame,
        x: [f32; 2],
        hi: [f32; 2],
        dry: [f32; 2],
    ) -> ([f32; 2], [f32; 2], [f32; 2]) {
        if self.tick_count == 0 {
            self.plan(prog, f);
        }
        self.tick_count = (self.tick_count + 1) % PLAN;
        let mut wet = [0.0f32; 2];
        let mut ref_full = dry;
        let mut ref_hi = hi;
        let o = prog.order.min(2);
        let ms = f.ms;
        match prog.mode {
            CHORUS => {
                let n = o + 1;
                for ch in 0..2 {
                    let mut sum = 0.0;
                    let mut v0 = 0.0;
                    for k in 0..n {
                        let t = self.glide(ch, k);
                        let d = self.slew(ch, k, t);
                        let v = self.dl[ch].read(d);
                        if k == 0 {
                            v0 = v;
                        }
                        sum += v;
                    }
                    let v0 = self.damped(ch, v0, f.vint);
                    let w = Self::fbclip(x[ch] + 0.6 * f.fb * v0, f.vint);
                    self.dl[ch].write(w);
                    wet[ch] = sum * [1.0, 0.75, 0.62][o];
                }
            }
            ENSEMBLE => {
                let taps = if o == 2 { 6 } else { 3 };
                for ch in 0..2 {
                    let mut sum = 0.0;
                    for k in 0..taps {
                        let t = self.glide(ch, k);
                        let d = self.slew(ch, k, t);
                        sum += self.dl[ch].read(d);
                    }
                    self.dl[ch].write(x[ch]);
                    wet[ch] = sum * if taps == 6 { 0.42 } else { 0.58 };
                }
            }
            FLANGER => {
                let fbg = f.fb.abs() * 0.95;
                for ch in 0..2 {
                    let t = self.glide(ch, 0);
                    let d = self.slew(ch, 0, t);
                    let v = if o == 2 {
                        let t2 = self.glide(ch, 1);
                        let d2 = self.slew(ch, 1, t2);
                        0.5 * (self.dl[ch].read(d) + self.dl[ch].read(d2))
                    } else {
                        self.dl[ch].read(d)
                    };
                    if o == 1 {
                        ref_full[ch] = f.tz_full[ch];
                        ref_hi[ch] = f.tz_hi[ch];
                    }
                    let vd = self.damped(ch, v, f.vint);
                    let w = Self::fbclip(x[ch] + f.pol * fbg * vd, f.vint);
                    self.dl[ch].write(w);
                    wet[ch] = f.pol * v;
                }
            }
            PHASER => {
                let n = [4, 8, 12][o];
                let fbg = f.fb * 0.85;
                for ch in 0..2 {
                    let mut y = Self::fbclip(x[ch] + fbg * self.last[ch], f.vint);
                    let ap = &mut self.ap[ch];
                    let a = &mut self.a[ch];
                    let da = &self.da[ch];
                    for k in 0..n {
                        a[k] += da[k];
                        let v = y - a[k] * ap[k];
                        y = a[k] * v + ap[k];
                        ap[k] = v;
                    }
                    self.last[ch] = y;
                    wet[ch] = y;
                }
            }
            VIBRATO | DRIFT => {
                for ch in 0..2 {
                    let t = self.glide(ch, 0);
                    let d = self.slew(ch, 0, t);
                    wet[ch] = self.dl[ch].read(d);
                    self.dl[ch].write(x[ch]);
                }
            }
            TREMOLO => {
                let u = [self.glide(0, 0), self.glide(1, 0)];
                for ch in 0..2 {
                    wet[ch] = match o {
                        0 => x[ch] * (1.0 - f.depth * u[ch]),
                        1 => {
                            let low = self.xo[ch].tick(x[ch]);
                            let high = x[ch] - low;
                            low * (1.0 - f.depth * u[ch]) + high * (1.0 - f.depth * (1.0 - u[ch]))
                        }
                        _ => {
                            let uu = if ch == 0 { u[0] } else { 1.0 - u[0] };
                            x[ch] * (1.0 - f.depth * uu)
                        }
                    };
                }
            }
            ROTARY => {
                let (th, td) = [(0.8, 0.65), (6.6, 5.6), (0.0, 0.0)][o];
                // Horn spins up in about a second, the drum in several.
                let kh = if th > self.horn_speed { 1.6 } else { 1.0 } / f.sr;
                let kd = if td > self.drum_speed { 0.35 } else { 0.25 } / f.sr;
                self.horn_speed += (th - self.horn_speed) * kh;
                self.drum_speed += (td - self.drum_speed) * kd;
                self.horn = (self.horn + (self.horn_speed / f.sr) as f64).fract();
                self.drum = (self.drum + (self.drum_speed / f.sr) as f64).fract();
                let mono = 0.5 * (x[0] + x[1]);
                let low = self.xo[0].tick(mono);
                let high = mono - low;
                for (ch, out) in wet.iter_mut().enumerate() {
                    let mic = if ch == 0 { 0.0 } else { f.spread };
                    let a = self.horn as f32 - mic;
                    let dh = (0.6 + 0.35 * f.depth * sin_t(a)) * ms;
                    let gh = 1.0 - 0.55 * f.depth * (0.5 - 0.5 * sin_t(a + 0.25));
                    let b = self.drum as f32 - mic;
                    let dd = (0.5 + 0.12 * f.depth * sin_t(b)) * ms;
                    let gd = 1.0 - 0.3 * f.depth * (0.5 - 0.5 * sin_t(b + 0.25));
                    let dh = self.slew(ch, 0, dh);
                    let dd = self.slew(ch, 1, dd);
                    *out = 1.1 * gh * self.dl[0].read(dh) + gd * self.dl[1].read(dd);
                }
                self.dl[0].write(high);
                self.dl[1].write(low);
            }
            SWEEP => wet = self.sw.tick(x, f.level),
            _ => {
                let hz = f.ring_hz;
                self.ring = (self.ring + (hz / f.sr) as f64).fract();
                self.ring2 = (self.ring2 + (2.76 * hz / f.sr) as f64).fract();
                for ch in 0..2 {
                    let off = if ch == 0 { 0.0 } else { f.spread };
                    let p = self.ring as f32 + off;
                    let c = match o {
                        0 => sin_t(p),
                        1 => softclip(3.0 * sin_t(p)),
                        _ => 0.62 * sin_t(p) + 0.38 * sin_t(self.ring2 as f32 + off),
                    };
                    wet[ch] = x[ch] * (1.0 - f.depth + f.depth * c);
                }
            }
        }
        if prog.mode != SWEEP {
            self.sw.idle();
        }
        self.fresh = false;
        (wet, ref_full, ref_hi)
    }
}

/// A per-sample one-pole smoother.
#[derive(Clone, Copy)]
struct Sm {
    v: f32,
    t: f32,
}

impl Sm {
    fn new(v: f32) -> Self {
        Sm { v, t: v }
    }
    #[inline]
    fn next(&mut self, a: f32) -> f32 {
        let d = self.t - self.v;
        if d.abs() < 1e-6 {
            self.v = self.t;
        } else {
            self.v += a * d;
        }
        self.v
    }
}

pub struct Fx {
    sr: f32,
    banks: [Bank; 2],
    prog: [Prog; 2],
    cur: usize,
    started: bool,
    fade_left: u32,
    fade_len: u32,
    shape_cur: usize,
    shape_prev: usize,
    shape_left: u32,
    shape_len: u32,
    /// LFO phases in cycles (wrapped every 65536 cycles).
    phase: f64,
    fast: f64,
    second: f64,
    wander: f64,
    sweep: f64,
    freq: f32,
    lock_adj: f64,
    locked: bool,
    depth: Sm,
    fb: Sm,
    pol: Sm,
    spread: Sm,
    center: Sm,
    tone: Sm,
    vint: Sm,
    drive: Sm,
    mix: Sm,
    gain: Sm,
    rate: Sm,
    a_param: f32,
    a_freq: f32,
    hist_x: [Delay; 2],
    hist_low: [Delay; 2],
    hist_hi: [Delay; 2],
    tz: usize,
    low_keep: [crate::filter::Biquad; 2],
    low_keep_hz: f32,
    /// Tone: a 12 dB one-pole pair low-pass and a 6 dB high-pass, both
    /// exactly transparent at 0.
    tone_lp: [[f32; 2]; 2],
    tone_hp: [f32; 2],
    tone_a: [f32; 2],
    tone_k: [f32; 2],
    tone_last: f32,
    /// Tone coefficients move to their new values across a 32 sample slice.
    tone_a_inc: [f32; 2],
    tone_k_inc: [f32; 2],
    tone_left: u32,
    bbd: [Biquad; 2],
    env: f32,
    env_rel: f32,
    noise: Noise,
    counter: u32,
    /// For the display.
    pub phase_l: f32,
    pub phase_r: f32,
    pub lfo_hz: f32,
    pub synced: bool,
    pub bpm: f32,
}

impl Fx {
    /// The through-zero flanger's fixed delay in samples.
    pub fn tz_samples(&self) -> usize {
        self.tz
    }
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 768_000.0);
        let len = (sr * 0.06) as usize + 8;
        let mut bbd = [Biquad::default(); 2];
        for b in &mut bbd {
            b.design(Shape::LowPass, sr, 7500.0, 0.6, 0.0);
        }
        let mut fx = Fx {
            sr,
            banks: [Bank::new(sr, len), Bank::new(sr, len)],
            prog: [Prog {
                mode: 0,
                order: 1,
                kind: 0,
            }; 2],
            cur: 0,
            started: false,
            fade_left: 0,
            fade_len: (0.04 * sr) as u32,
            shape_cur: 0,
            shape_prev: 0,
            shape_left: 0,
            shape_len: (0.05 * sr) as u32,
            phase: 0.0,
            fast: 0.0,
            second: 0.0,
            wander: 0.0,
            sweep: 0.0,
            freq: 0.5,
            lock_adj: 0.0,
            locked: false,
            depth: Sm::new(0.5),
            fb: Sm::new(0.0),
            pol: Sm::new(1.0),
            spread: Sm::new(0.25),
            center: Sm::new(0.5),
            tone: Sm::new(0.0),
            vint: Sm::new(0.0),
            drive: Sm::new(0.0),
            mix: Sm::new(0.5),
            gain: Sm::new(1.0),
            rate: Sm::new(0.5),
            a_param: 1.0 - (-1.0 / (0.02 * sr)).exp(),
            a_freq: 1.0 - (-1.0 / (0.06 * sr)).exp(),
            hist_x: [Delay::new(len), Delay::new(len)],
            hist_low: [Delay::new(len), Delay::new(len)],
            hist_hi: [Delay::new(len), Delay::new(len)],
            tz: (TZ_MS * sr / 1000.0).round() as usize,
            low_keep: [crate::filter::Biquad::default(); 2],
            low_keep_hz: 0.0,
            tone_lp: [[0.0; 2]; 2],
            tone_hp: [0.0; 2],
            tone_a: [1.0, 0.0],
            tone_k: [0.0; 2],
            tone_last: f32::NAN,
            tone_a_inc: [0.0; 2],
            tone_k_inc: [0.0; 2],
            tone_left: 0,
            bbd,
            env: 0.0,
            env_rel: (-1.0 / (0.1 * sr)).exp(),
            noise: Noise::new(0x5EED),
            counter: 0,
            phase_l: 0.0,
            phase_r: 0.0,
            lfo_hz: 0.5,
            synced: false,
            bpm: 120.0,
        };
        fx.design_filters(20.0, 0.0);
        fx
    }

    pub fn reset(&mut self) {
        for b in &mut self.banks {
            b.clear();
        }
        for d in self
            .hist_x
            .iter_mut()
            .chain(self.hist_low.iter_mut())
            .chain(self.hist_hi.iter_mut())
        {
            d.clear();
        }
        for b in self.bbd.iter_mut() {
            b.reset();
        }
        self.tone_lp = [[0.0; 2]; 2];
        self.tone_hp = [0.0; 2];
        // The next block starts at its settings, not gliding from the past.
        self.low_keep_hz = 0.0;
        self.tone_last = f32::NAN;
        self.tone_left = 0;
        for b in &mut self.low_keep {
            b.reset();
        }
        self.fade_left = 0;
        self.shape_left = 0;
        self.started = false;
        self.locked = false;
        self.env = 0.0;
        for b in &mut self.banks {
            b.sw.reset();
        }
    }

    /// Called every 32 samples. Low keep glides (about 30 ms, in octaves)
    /// and the tone coefficients ramp across the next 32 samples, so
    /// neither knob zips.
    fn design_filters(&mut self, low_keep: f32, tone: f32) {
        let first = self.low_keep_hz <= 0.0;
        let k_glide = 1.0 - (-32.0 / (0.03 * self.sr)).exp();
        let lk = if first {
            low_keep
        } else {
            let s = self.low_keep_hz.ln();
            let next = (s + (low_keep.ln() - s) * k_glide).exp();
            if (next / low_keep - 1.0).abs() < 1e-3 {
                low_keep
            } else {
                next
            }
        };
        if lk != self.low_keep_hz {
            self.low_keep_hz = lk;
            for b in &mut self.low_keep {
                b.design(Shape::LowPass, self.sr, lk, 0.707, 0.0);
            }
        }
        self.tone_left = 0;
        if (tone - self.tone_last).abs() > 0.002 || self.tone_last.is_nan() {
            let jump = self.tone_last.is_nan();
            self.tone_last = tone;
            let lp = (16000.0 * (900.0f32 / 16000.0).powf((-tone).max(0.0))).min(0.45 * self.sr);
            let hp = 20.0 * 60.0f32.powf(tone.max(0.0));
            let k = |f: f32| 1.0 - (-std::f32::consts::TAU * f / self.sr).exp();
            let a = [k(lp), k(hp)];
            let kk = [
                ((-tone) * 5.0).clamp(0.0, 1.0),
                (tone * 5.0).clamp(0.0, 1.0),
            ];
            if jump {
                self.tone_a = a;
                self.tone_k = kk;
            } else {
                for j in 0..2 {
                    self.tone_a_inc[j] = (a[j] - self.tone_a[j]) / 32.0;
                    self.tone_k_inc[j] = (kk[j] - self.tone_k[j]) / 32.0;
                }
                self.tone_left = 32;
            }
        }
    }

    pub fn current_prog(&self) -> Prog {
        self.prog[self.cur]
    }

    /// Horn and drum angles (cycles) and speeds (Hz) of the rotary.
    pub fn rotary(&self) -> (f32, f32, f32, f32) {
        let b = &self.banks[self.cur];
        (b.horn as f32, b.drum as f32, b.horn_speed, b.drum_speed)
    }

    pub fn process(
        &mut self,
        values: &[f32],
        transport: &niruaudio::plugin::Transport,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let _guard = DenormalGuard::new();
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let sr = self.sr;
        let mode = (values[MODE] as usize).min(MODES.len() - 1);
        let target = Prog {
            mode,
            order: (values[ORDER] as usize).min(2),
            kind: if mode == SWEEP {
                (values[SWEEP_TYPE] as usize).min(crate::sweep::TYPES.len() - 1)
            } else {
                0
            },
        };
        if !self.started {
            self.started = true;
            self.prog = [target; 2];
            self.banks[self.cur].design(sr, target);
            self.shape_cur = values[SHAPE] as usize;
            self.depth.v = values[DEPTH] * 0.01;
            self.fb.v = values[FEEDBACK] * 0.01;
            self.pol.v = if values[FEEDBACK] < 0.0 { -1.0 } else { 1.0 };
            self.spread.v = values[SPREAD] * 0.005;
            self.center.v = values[CENTER] * 0.01;
            self.tone.v = values[TONE] * 0.01;
            self.vint.v = values[CHARACTER];
            self.drive.v = values[DRIVE] * 0.01;
            self.mix.v = values[MIX] * 0.01;
            self.gain.v = niruaudio::dsp::db_to_gain(values[OUTPUT]);
            self.rate.v = values[RATE];
        }
        let shape = (values[SHAPE] as usize).min(SHAPES.len() - 1);
        self.depth.t = values[DEPTH] * 0.01;
        self.fb.t = values[FEEDBACK] * 0.01;
        self.pol.t = if values[FEEDBACK] < 0.0 { -1.0 } else { 1.0 };
        self.spread.t = values[SPREAD] * 0.005;
        self.center.t = values[CENTER] * 0.01;
        self.tone.t = values[TONE] * 0.01;
        self.vint.t = values[CHARACTER].clamp(0.0, 1.0);
        self.drive.t = values[DRIVE] * 0.01;
        self.mix.t = values[MIX] * 0.01;
        self.gain.t = niruaudio::dsp::db_to_gain(values[OUTPUT]);
        self.rate.t = values[RATE];

        // The LFO rate: free, or a note value locked to the song position.
        let sync = (values[SYNC] as usize).min(SYNC_BEATS.len() - 1);
        let bpm = transport.bpm();
        self.bpm = bpm as f32;
        let free = matches!(target.mode, ROTARY | RING);
        let target_hz = if sync > 0 && !free {
            (bpm / 60.0 / SYNC_BEATS[sync]) as f32
        } else {
            values[RATE]
        };
        self.lock_adj = 0.0;
        self.synced = false;
        if sync > 0 && !free && transport.playing {
            if let Some(beats) = transport.beats {
                let want = (beats / SYNC_BEATS[sync]).rem_euclid(1.0);
                let whole = self.phase.floor();
                if !self.locked {
                    // The first lock after a reset jumps; later ones glide.
                    self.phase = whole + want;
                    self.freq = target_hz;
                    self.locked = true;
                } else {
                    let mut err = want - (self.phase - whole);
                    err -= err.round();
                    // Pull in over about 50 ms, spread over the block.
                    let k = (n as f64 / (0.05 * sr as f64)).min(1.0);
                    self.lock_adj = err * k / n as f64;
                }
                self.synced = true;
            }
        }

        let a = self.a_param;
        let mut frame = Frame {
            ph: [0.0; 2],
            fast: [0.0; 2],
            second: [0.0; 2],
            wander: [0.0; 2],
            shape_a: self.shape_cur,
            shape_b: self.shape_cur,
            shape_t: 0.0,
            depth: 0.0,
            fb: 0.0,
            pol: 1.0,
            center: 0.5,
            vint: 0.0,
            spread: 0.0,
            ms: sr / 1000.0,
            sr,
            ring_hz: 100.0,
            tz_full: [0.0; 2],
            tz_hi: [0.0; 2],
            level: 0.0,
        };
        let sweep_set = sweep_settings(values, sync);
        let clock = crate::sweep::Clock {
            bpm,
            song_beats: if transport.playing {
                transport.beats
            } else {
                None
            },
        };
        for (b, p) in self.banks.iter_mut().zip(self.prog) {
            // Each bank keeps the filter type it was started with.
            let kind = if p.mode == SWEEP {
                p.kind
            } else {
                sweep_set.kind
            };
            b.sw.begin(&crate::sweep::Settings { kind, ..sweep_set }, clock);
        }
        let low_keep = values[LOW_KEEP].clamp(20.0, 500.0);
        let inv_sr = 1.0 / sr as f64;
        let noise_lvl = 2.0e-4;
        for i in 0..n {
            if self.counter & 31 == 0 {
                self.design_filters(low_keep, self.tone.v);
            }
            self.counter = self.counter.wrapping_add(1);
            // A mode change: fade from the current bank to the other one.
            if self.fade_left == 0
                && target != self.prog[self.cur]
                && ((target.mode == ROTARY && self.prog[self.cur].mode == ROTARY)
                    || (target.mode == SWEEP
                        && self.prog[self.cur].mode == SWEEP
                        && target.kind == self.prog[self.cur].kind))
            {
                // Slow, fast and brake ramp the rotors themselves; the
                // sweep's smoothing changes without a fade.
                self.prog[self.cur] = target;
            }
            if self.fade_left == 0 && target != self.prog[self.cur] {
                let next = 1 - self.cur;
                let rs = (
                    self.banks[self.cur].horn_speed,
                    self.banks[self.cur].drum_speed,
                );
                self.banks[next].activate(sr, target, &self.hist_hi, rs);
                if target.mode == SWEEP {
                    // The filter starts from rest under the fade, the clock
                    // and the position carry on from the other bank.
                    let (a, b) = self.banks.split_at_mut(1);
                    let (to, from) = if next == 0 {
                        (&mut a[0], &b[0])
                    } else {
                        (&mut b[0], &a[0])
                    };
                    to.sw.start_from(&from.sw, target.kind);
                }
                self.prog[next] = target;
                self.cur = next;
                self.fade_left = self.fade_len;
            }
            if self.shape_left == 0 && shape != self.shape_cur {
                self.shape_prev = self.shape_cur;
                self.shape_cur = shape;
                self.shape_left = self.shape_len;
            }
            let depth = self.depth.next(a);
            frame.depth = depth;
            frame.fb = self.fb.next(a);
            frame.pol = self.pol.next(a);
            frame.spread = self.spread.next(a);
            frame.center = self.center.next(a);
            self.tone.next(a);
            let vint = self.vint.next(a);
            frame.vint = vint;
            let drive = self.drive.next(a);
            let mix = self.mix.next(a);
            let gain = self.gain.next(a);
            let rate = self.rate.next(self.a_freq);

            self.freq += self.a_freq * (target_hz - self.freq);
            let inc = self.freq as f64 * inv_sr + self.lock_adj;
            self.phase += inc;
            self.second += inc * 1.27;
            self.wander += inc * 0.43;
            self.fast += (self.freq * 9.7).clamp(3.0, 9.0) as f64 * inv_sr;
            if self.phase >= 65536.0 {
                self.phase -= 65536.0;
            }
            for p in [&mut self.second, &mut self.wander, &mut self.fast] {
                if *p >= 65536.0 {
                    *p -= 65536.0;
                }
            }
            let s = frame.spread as f64;
            frame.ph = [self.phase, self.phase + s];
            frame.fast = [self.fast, self.fast + s];
            frame.second = [self.second, self.second + s];
            frame.wander = [self.wander, self.wander + s];
            if self.shape_left > 0 {
                self.shape_left -= 1;
                let t = 1.0 - self.shape_left as f32 / self.shape_len as f32;
                frame.shape_a = self.shape_prev;
                frame.shape_b = self.shape_cur;
                frame.shape_t = t * t * (3.0 - 2.0 * t);
            } else {
                frame.shape_a = self.shape_cur;
                frame.shape_t = 0.0;
            }
            self.sweep = (self.sweep + 0.17 * inv_sr).fract();
            frame.ring_hz =
                (rate * 100.0 * (frame.fb * sin_t(self.sweep as f32)).exp2()).clamp(0.5, 0.45 * sr);

            let x = [l[i], r[i]];
            let lo = [self.low_keep[0].tick(x[0]), self.low_keep[1].tick(x[1])];
            let hi = [x[0] - lo[0], x[1] - lo[1]];
            for ch in 0..2 {
                let full = self.hist_x[ch].read_int(self.tz);
                frame.tz_full[ch] = full;
                frame.tz_hi[ch] = full - self.hist_low[ch].read_int(self.tz);
            }
            // Drive into the effect.
            let mut d = hi;
            if drive > 1e-4 {
                let g = 1.0 + 9.0 * drive;
                let norm = 1.0 / g.sqrt();
                let k = (drive * 4.0).min(1.0);
                for v in &mut d {
                    let s = softclip(g * *v) * norm;
                    *v += k * (s - *v);
                }
            }
            frame.level = x[0].abs().max(x[1].abs());
            let (mut wet, mut rf, mut rh) =
                self.banks[self.cur].tick(self.prog[self.cur], &frame, d, hi, x);
            if self.fade_left == 0 {
                self.banks[1 - self.cur].sw.idle();
            }
            if self.fade_left > 0 {
                self.fade_left -= 1;
                let t = 1.0 - self.fade_left as f32 / self.fade_len as f32;
                let g = t * t * (3.0 - 2.0 * t);
                let old = 1 - self.cur;
                let (w2, f2, h2) = self.banks[old].tick(self.prog[old], &frame, d, hi, x);
                for ch in 0..2 {
                    wet[ch] = w2[ch] + (wet[ch] - w2[ch]) * g;
                    rf[ch] = f2[ch] + (rf[ch] - f2[ch]) * g;
                    rh[ch] = h2[ch] + (rh[ch] - h2[ch]) * g;
                }
            }
            // Vintage: bucket-brigade darkening, gentle saturation and a
            // little noise that follows the signal (silence stays silent).
            let pk = x[0].abs().max(x[1].abs());
            self.env = if pk > self.env {
                pk
            } else {
                self.env * self.env_rel
            };
            if self.env < 1e-6 {
                self.env = 0.0;
            }
            let hiss = if vint > 1e-3 && self.env > 0.0 {
                vint * noise_lvl * (self.env * 4.0).min(1.0)
            } else {
                0.0
            };
            let dk = (depth / 0.12).clamp(0.0, 1.0);
            let wmix = mix * dk;
            let mut out = [0.0f32; 2];
            for ch in 0..2 {
                let mut w = wet[ch];
                if vint > 0.0 {
                    let dark = self.bbd[ch].tick(w);
                    w += (dark - w) * vint;
                    w += (softclip(1.3 * w) * (1.0 / 1.3) - w) * vint;
                }
                if hiss > 0.0 {
                    w += hiss * self.noise.next();
                }
                if ch == 0 && self.tone_left > 0 {
                    self.tone_left -= 1;
                    for j in 0..2 {
                        self.tone_a[j] += self.tone_a_inc[j];
                        self.tone_k[j] += self.tone_k_inc[j];
                    }
                }
                let [al, ah] = self.tone_a;
                let z = &mut self.tone_lp[ch];
                z[0] += al * (w - z[0]);
                z[1] += al * (z[0] - z[1]);
                w += (z[1] - w) * self.tone_k[0];
                self.tone_hp[ch] += ah * (w - self.tone_hp[ch]);
                w -= self.tone_hp[ch] * self.tone_k[1];
                out[ch] = (rf[ch] + wmix * (w - rh[ch])) * gain;
                self.hist_x[ch].write(x[ch]);
                self.hist_low[ch].write(lo[ch]);
                self.hist_hi[ch].write(d[ch]);
            }
            l[i] = out[0];
            r[i] = out[1];
        }
        self.lfo_hz = match target.mode {
            RING => frame.ring_hz,
            SWEEP => self.banks[self.cur].sw.cycle_hz(),
            _ => self.freq,
        };
        if target.mode == SWEEP {
            [self.phase_l, self.phase_r] = self.banks[self.cur].sw.phase();
            self.synced =
                sync > 0 && values[TRIGGER] < 0.5 && transport.playing && transport.beats.is_some();
        } else {
            let s = self.spread.v;
            self.phase_l = (self.phase - self.phase.floor()) as f32;
            let pr = self.phase + s as f64;
            self.phase_r = (pr - pr.floor()) as f32;
        }
    }

    /// Sweep mode: the filter frequency per channel (Hz) and the position
    /// in the range (0 = low, 1 = high).
    pub fn sweep_state(&self) -> ([f32; 2], [f32; 2]) {
        let sw = &self.banks[self.cur].sw;
        (sw.cutoff(), sw.position())
    }

    /// Sweep mode: transients the Input trigger has seen.
    pub fn sweep_triggers(&self) -> u32 {
        self.banks[0].sw.triggers + self.banks[1].sw.triggers
    }
}

/// The lowest and highest sweep frequency for Center and Depth (0..1):
/// the centre runs from 40 Hz to 10 kHz, Depth spans up to 8 octaves.
pub fn sweep_range(center: f32, depth: f32) -> (f32, f32) {
    let c = 40f32.log2() + 8.0 * center.clamp(0.0, 1.0);
    let half = 4.0 * depth.clamp(0.0, 1.0);
    ((c - half).exp2(), (c + half).exp2())
}

/// The sweep's smoothing for Order I, II and III.
pub const SWEEP_SMOOTH: [f32; 3] = [0.0, 0.35, 0.7];

/// The shared controls mapped onto the sweep filter: Rate and Sync, Center
/// and Depth (the range), Feedback (resonance), Spread (the right
/// channel's lead, up to half a cycle) and Order (smoothing).
fn sweep_settings(values: &[f32], sync: usize) -> crate::sweep::Settings {
    let (low_hz, high_hz) = sweep_range(values[CENTER] * 0.01, values[DEPTH] * 0.01);
    crate::sweep::Settings {
        kind: (values[SWEEP_TYPE] as usize).min(crate::sweep::TYPES.len() - 1),
        shape: (values[SWEEP_SHAPE] as usize).min(crate::sweep::SHAPES.len() - 1),
        beats: SYNC_BEATS[sync],
        hz: values[RATE],
        low_hz,
        high_hz,
        reso: (values[FEEDBACK] * 0.01).abs().min(1.0),
        stereo_deg: (values[SPREAD] * 1.8).clamp(0.0, 180.0),
        trigger: (values[TRIGGER] as usize).min(crate::sweep::TRIGGERS.len() - 1),
        smooth: SWEEP_SMOOTH[(values[ORDER] as usize).min(2)],
        env_oct: values[ENVELOPE] * 0.05,
    }
}
