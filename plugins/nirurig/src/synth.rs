//! The synth pedals (1.2): SPECTER (envelope filter), LATTICE (step
//! filter), HALO (ring modulator) and PULSAR (square wave synth). They
//! live in a `Pedal` (`pedals.rs`) and run one sample at a time at the
//! slot's rate, like every pedal.
//!
//! The filter is a state variable filter in Zavalishin's topology
//! preserving form: it stays stable however fast its cutoff moves (an
//! envelope, a stepped random value), and a soft limit on its band state
//! keeps the resonance from running away at any input level. The cutoff
//! is worked out every sample from a smoothed control (no zipper noise).
use crate::amp::{Hp1, Lp1};
use crate::params::{
    env_filter_decay_ms, env_filter_hz, env_filter_octaves, ring_hz, square_filter_hz,
    step_rate_hz, step_shape, Kind, StepShape,
};
use std::f32::consts::{PI, TAU};

/// Bounds a filter state softly (linear up to 2, never past 3).
#[inline]
fn bound(x: f32) -> f32 {
    let a = x.abs();
    if a <= 2.0 {
        x
    } else {
        let e = a - 2.0;
        (2.0 + e / (1.0 + e)).copysign(x)
    }
}

/// A smooth limiter for the outputs (linear to 0.8, never past 1.4).
#[inline]
fn limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else {
        let e = (a - 0.8) / 0.6;
        (0.8 + 0.6 * e / (1.0 + e)).copysign(x)
    }
}

/// The resonant low-pass.
#[derive(Clone, Copy, Debug, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// One sample through the low-pass at `g = tan(pi fc / sr)`, damping
    /// `k` (2 is no resonance, near 0 rings).
    #[inline]
    fn lp(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = bound(2.0 * v1 - self.ic1);
        self.ic2 = bound(2.0 * v2 - self.ic2);
        v2
    }

    fn reset(&mut self) {
        *self = Svf::default();
    }
}

/// A follower of the input's level: fast up, `release` down.
#[derive(Clone, Copy, Debug, Default)]
struct Follow {
    v: f32,
    a: f32,
    r: f32,
}

impl Follow {
    fn set(&mut self, sr: f32, att_ms: f32, rel_ms: f32) {
        self.a = 1.0 - (-1.0 / (att_ms.max(0.01) * 0.001 * sr)).exp();
        self.r = 1.0 - (-1.0 / (rel_ms.max(0.01) * 0.001 * sr)).exp();
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let e = x.abs();
        let c = if e > self.v { self.a } else { self.r };
        self.v += c * (e - self.v);
        self.v
    }
}

fn coef(sr: f32, ms: f32) -> f32 {
    1.0 - (-1.0 / (ms.max(0.01) * 0.001 * sr)).exp()
}

/// The state of every synth pedal (a slot holds one; nothing allocates).
#[derive(Clone, Debug)]
pub struct Synth {
    sr: f32,
    svf: Svf,
    hp: Hp1,
    lp: [Lp1; 3],
    follow: Follow,
    follow2: Follow,
    /// Smoothed controls and their targets.
    base: f32,
    base_t: f32,
    reso: f32,
    reso_t: f32,
    mix: f32,
    mix_t: f32,
    level: f32,
    level_t: f32,
    ks: f32,
    /// Envelope filter: octaves per unit of level.
    octaves: f32,
    /// Step filter.
    phase: f32,
    rate: f32,
    depth: f32,
    shape: StepShape,
    target: f32,
    modv: f32,
    glide: f32,
    jump: f32,
    rng: u32,
    /// Ring modulator.
    carrier: f32,
    hz: f32,
    hz_t: f32,
    drift: f32,
    drift_ph: f32,
    drift_v: f32,
    drift_t: f32,
    drift_k: f32,
    /// Square synth: the square's and the sub's state, the samples held
    /// back one for the band-limited steps, the detector.
    sq: f32,
    sub: f32,
    held: [f32; 2],
    det: f32,
    sub_mix: f32,
    env_amt: f32,
}

impl Synth {
    pub fn new(sr: f32) -> Synth {
        let mut s = Synth {
            sr,
            svf: Svf::default(),
            hp: Hp1::default(),
            lp: [Lp1::default(); 3],
            follow: Follow::default(),
            follow2: Follow::default(),
            base: 1000.0,
            base_t: 1000.0,
            reso: 0.0,
            reso_t: 0.0,
            mix: 1.0,
            mix_t: 1.0,
            level: 1.0,
            level_t: 1.0,
            ks: 0.0,
            octaves: 0.0,
            phase: 0.0,
            rate: 1.0,
            depth: 0.0,
            shape: StepShape::Lfo,
            target: 0.0,
            modv: 0.0,
            glide: 1.0,
            jump: 1.0,
            rng: 0x9e37_79b9,
            carrier: 0.0,
            hz: 200.0,
            hz_t: 200.0,
            drift: 0.0,
            drift_ph: 0.0,
            drift_v: 0.0,
            drift_t: 0.0,
            drift_k: 0.0,
            sq: 1.0,
            sub: 1.0,
            held: [0.0; 2],
            det: 0.0,
            sub_mix: 0.0,
            env_amt: 0.0,
        };
        s.set_rate(sr);
        s
    }

    pub fn set_rate(&mut self, sr: f32) {
        self.sr = sr;
        self.ks = coef(sr, 12.0);
        self.drift_k = coef(sr, 900.0);
    }

    pub fn reset(&mut self) {
        self.svf.reset();
        self.hp.reset();
        for l in &mut self.lp {
            l.reset();
        }
        self.follow.v = 0.0;
        self.follow2.v = 0.0;
        self.phase = 0.0;
        self.target = 0.0;
        self.modv = 0.0;
        self.rng = 0x9e37_79b9;
        self.carrier = 0.0;
        self.drift_ph = 0.0;
        self.drift_v = 0.0;
        self.drift_t = 0.0;
        self.sq = 1.0;
        self.sub = 1.0;
        self.held = [0.0; 2];
        self.det = 0.0;
    }

    /// A random value in -1..1 (deterministic: renders repeat).
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// Read the knobs (0..1). `snap`: jump to them (the first block).
    pub fn prepare(&mut self, kind: Kind, k: [f32; 4], snap: bool) {
        let sr = self.sr;
        let [a, b, c, d] = k;
        let pct = k.map(|v| v * 100.0);
        match kind {
            Kind::EnvFilter => {
                self.base_t = env_filter_hz(pct[0]);
                self.reso_t = b;
                self.octaves = env_filter_octaves(pct[2]);
                self.follow.set(sr, 2.0, env_filter_decay_ms(pct[3]));
                self.mix_t = 1.0;
                self.level_t = 1.0;
            }
            Kind::StepFilter => {
                self.rate = step_rate_hz(pct[0]);
                self.depth = 3.0 * b;
                self.reso_t = c;
                self.shape = step_shape(pct[3]);
                self.base_t = 900.0;
                // Glide: about a third of a step to settle; steps: 1.5 ms.
                self.glide = coef(sr, 1000.0 * 0.33 / self.rate);
                self.jump = coef(sr, 1.5);
                self.mix_t = 1.0;
                self.level_t = 1.0;
            }
            Kind::RingMod => {
                self.hz_t = ring_hz(pct[0]);
                self.drift = b;
                self.mix_t = c;
                self.lp[0].set(sr, 1200.0 * (16.0f32).powf(d));
                self.level_t = 1.0;
            }
            Kind::SquareSynth => {
                self.sub_mix = a;
                self.base_t = square_filter_hz(pct[1]);
                self.env_amt = 4.0 * c;
                self.level_t = niruaudio::dsp::db_to_gain(-18.0 + 24.0 * d);
                self.reso_t = 0.35;
                // The detector hears the fundamental: 80 Hz to 900 Hz.
                self.hp.set(sr, 80.0);
                self.lp[1].set(sr, 900.0);
                self.lp[2].set(sr, 900.0);
                self.follow.set(sr, 3.0, 300.0);
                self.follow2.set(sr, 2.0, 90.0);
                self.mix_t = 1.0;
            }
            _ => {}
        }
        if snap {
            self.base = self.base_t;
            self.reso = self.reso_t;
            self.mix = self.mix_t;
            self.level = self.level_t;
            self.hz = self.hz_t;
        }
    }

    /// The filter's `g` and `k` for a cutoff of `hz` and resonance `r`.
    #[inline]
    fn gk(&self, hz: f32, r: f32) -> (f32, f32) {
        let f = hz.clamp(20.0, (0.45 * self.sr).min(18000.0));
        ((PI * f / self.sr).tan(), 2.0 - 1.94 * r.clamp(0.0, 1.0))
    }

    #[inline]
    fn glide_controls(&mut self) {
        let k = self.ks;
        self.base += k * (self.base_t - self.base);
        self.reso += k * (self.reso_t - self.reso);
        self.mix += k * (self.mix_t - self.mix);
        self.level += k * (self.level_t - self.level);
        self.hz += k * (self.hz_t - self.hz);
    }

    /// One sample of pedal `kind`.
    #[inline]
    pub fn run(&mut self, kind: Kind, x: f32) -> f32 {
        self.glide_controls();
        match kind {
            Kind::EnvFilter => {
                // The level of the playing, 0..1 (saturating: a hard pick
                // and a soft one both move it, the hard one further).
                let e = self.follow.tick(x);
                let m = 1.0 - (-e * 9.0).exp();
                let hz = self.base * (self.octaves * m).exp2();
                let (g, k) = self.gk(hz, self.reso);
                // Less in at high resonance: the peak stays in reach.
                let drive = 1.0 - 0.45 * self.reso;
                limit(self.svf.lp(x * drive, g, k) / drive.sqrt())
            }
            Kind::StepFilter => {
                self.phase += self.rate / self.sr;
                let wrapped = self.phase >= 1.0;
                if wrapped {
                    self.phase -= 1.0;
                    self.target = self.random();
                }
                let (goal, c) = match self.shape {
                    StepShape::Lfo => ((TAU * self.phase).sin(), 1.0),
                    StepShape::Glide => (self.target, self.glide),
                    StepShape::Steps => (self.target, self.jump),
                };
                self.modv += c * (goal - self.modv);
                let hz = self.base * (self.depth * self.modv).exp2();
                let (g, k) = self.gk(hz, self.reso);
                let drive = 1.0 - 0.45 * self.reso;
                limit(self.svf.lp(x * drive, g, k) / drive.sqrt())
            }
            Kind::RingMod => {
                // Drift: a slow random wander of up to an octave.
                self.drift_ph += 0.35 / self.sr;
                if self.drift_ph >= 1.0 {
                    self.drift_ph -= 1.0;
                    self.drift_t = self.random();
                }
                self.drift_v += self.drift_k * (self.drift_t - self.drift_v);
                let hz = self.hz * (self.drift * self.drift_v).exp2();
                self.carrier += hz / self.sr;
                if self.carrier >= 1.0 {
                    self.carrier -= 1.0;
                }
                // x sin: half the power, so the wet is lifted 3 dB.
                let wet =
                    self.lp[0].tick(x * (TAU * self.carrier).sin()) * std::f32::consts::SQRT_2;
                x + self.mix * (wet - x)
            }
            Kind::SquareSynth => self.square(x),
            _ => x,
        }
    }

    /// PULSAR: the fundamental's zero crossings (with hysteresis) flip a
    /// square and, every other rising one, its sub octave. Each flip is a
    /// band-limited step (polyBLEP, the output one sample late), so the
    /// square does not alias even at the host rate. The input's level
    /// shapes it and opens the low-pass.
    fn square(&mut self, x: f32) -> f32 {
        let lvl = self.follow2.tick(x);
        let d1 = self.lp[1].tick(self.hp.tick(x));
        let d = self.lp[2].tick(d1);
        let th = 0.06 * lvl + 1e-4;
        let prev = self.det;
        self.det = d;
        // Steps this sample: (height, fraction of the sample since it).
        let mut steps = [(0.0f32, 0.0f32); 2];
        let flip = |s: &mut f32, to: f32, level: f32| -> (f32, f32) {
            let h = to - *s;
            *s = to;
            let span = d - prev;
            let at = if span.abs() > 1e-12 {
                ((level - prev) / span).clamp(0.0, 1.0)
            } else {
                1.0
            };
            (h, 1.0 - at)
        };
        if self.sq < 0.0 && d > th {
            steps[0] = flip(&mut self.sq, 1.0, th);
            let to = -self.sub;
            steps[1] = flip(&mut self.sub, to, th);
        } else if self.sq > 0.0 && d < -th {
            steps[0] = flip(&mut self.sq, -1.0, -th);
        }
        let w_sub = self.sub_mix;
        let mut out = self.held[0];
        let mut now = self.sq * (1.0 - w_sub) + self.sub * w_sub;
        for (i, (h, f)) in steps.iter().enumerate() {
            if *h == 0.0 {
                continue;
            }
            let w = if i == 0 { 1.0 - w_sub } else { w_sub };
            // The step at f before this sample: the held (earlier)
            // sample rises toward it, this one starts below it.
            let t = 1.0 - f;
            out += w * 0.5 * h * (1.0 - t) * (1.0 - t);
            now -= w * 0.5 * h * t * t;
        }
        self.held[0] = now;
        // A synth's sustain: the level compressed, gated below -66 dBFS.
        let gate = ((lvl - 5e-4) / 1.5e-3).clamp(0.0, 1.0);
        let amp = 0.5 * (1.0 - (-lvl * 12.0).exp()) * gate;
        let e = self.follow.tick(x);
        let m = 1.0 - (-e * 9.0).exp();
        let hz = self.base * (self.env_amt * m).exp2();
        let (g, k) = self.gk(hz, self.reso);
        limit(self.svf.lp(out * amp, g, k) * self.level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: Kind, k: [f32; 4], x: &[f32], sr: f32) -> Vec<f32> {
        let mut s = Synth::new(sr);
        s.prepare(kind, k, true);
        x.iter().map(|v| s.run(kind, *v)).collect()
    }

    fn noise(n: usize, amp: f32) -> Vec<f32> {
        let mut r = 1u32;
        (0..n)
            .map(|_| {
                r ^= r << 13;
                r ^= r >> 17;
                r ^= r << 5;
                amp * ((r >> 8) as f32 / (1u32 << 23) as f32 - 1.0)
            })
            .collect()
    }

    #[test]
    fn the_filter_stays_bounded_at_full_resonance_and_any_level() {
        let sr = 48000.0;
        for kind in [Kind::EnvFilter, Kind::StepFilter, Kind::SquareSynth] {
            for amp in [0.01, 0.5, 4.0, 40.0] {
                let x = noise(48000, amp);
                let y = run(kind, [1.0, 1.0, 1.0, 1.0], &x, sr);
                let p = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(p.is_finite() && p <= 1.41, "{kind:?} at {amp}: peak {p}");
            }
        }
    }

    #[test]
    fn the_ring_modulator_moves_a_sine_to_sum_and_difference() {
        let sr = 48000.0;
        let n = 16384;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.5 * (TAU * 1000.0 * i as f32 / sr).sin())
            .collect();
        // Carrier at 50 %: 20 * 120^0.5, about 219 Hz; no drift, all wet.
        let y = run(Kind::RingMod, [0.5, 0.0, 1.0, 1.0], &x, sr);
        let fc = ring_hz(50.0);
        let mag = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in y.iter().enumerate().skip(2048) {
                let w = (TAU * f * i as f32 / sr) as f64;
                re += *v as f64 * w.cos();
                im += *v as f64 * w.sin();
            }
            (re * re + im * im).sqrt()
        };
        let carrier = mag(1000.0);
        let sum = mag(1000.0 + fc);
        let diff = mag(1000.0 - fc);
        assert!(
            sum > 20.0 * carrier && diff > 20.0 * carrier,
            "{carrier} {sum} {diff}"
        );
    }

    #[test]
    fn the_square_synth_follows_the_note_and_has_a_sub_octave() {
        let sr = 48000.0;
        let n = 48000;
        let f0 = 220.0;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.3 * (TAU * f0 * i as f32 / sr).sin())
            .collect();
        // Sub only: a square at half the note.
        let y = run(Kind::SquareSynth, [1.0, 1.0, 0.0, 0.5], &x, sr);
        let crossings = y[4800..]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count() as f32;
        let secs = (n - 4800) as f32 / sr;
        let f = crossings / secs;
        assert!((f - f0 / 2.0).abs() < 4.0, "sub at {f} Hz");
        // Silence in, silence out (the gate).
        let z = run(
            Kind::SquareSynth,
            [0.5, 0.5, 0.5, 0.5],
            &noise(48000, 1e-4),
            sr,
        );
        let p = z[2400..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(p < 1e-3, "gate leaks {p}");
    }

    #[test]
    fn the_envelope_filter_opens_up_and_closes_down() {
        let sr = 48000.0;
        let n = 24000;
        let x = noise(n, 0.3);
        let bright = |y: &[f32]| {
            let d: f32 = y.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            let a: f32 = y.iter().map(|v| v.abs()).sum();
            d / a.max(1e-9)
        };
        let rest = run(Kind::EnvFilter, [0.3, 0.3, 0.5, 0.3], &x, sr);
        let up = run(Kind::EnvFilter, [0.3, 0.3, 1.0, 0.3], &x, sr);
        let down = run(Kind::EnvFilter, [0.3, 0.3, 0.0, 0.3], &x, sr);
        assert!(bright(&up) > bright(&rest) * 1.5);
        assert!(bright(&down) < bright(&rest) * 0.8);
    }

    #[test]
    fn the_step_filter_moves_without_clicks() {
        // A sine through hard steps: the cutoff moves in 1.5 ms, never in
        // one sample, so the output has no jumps bigger than the sine's.
        let sr = 48000.0;
        let x: Vec<f32> = (0..96000)
            .map(|i| 0.3 * (TAU * 330.0 * i as f32 / sr).sin())
            .collect();
        let y = run(Kind::StepFilter, [0.9, 1.0, 0.7, 1.0], &x, sr);
        let jump = y.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(jump < 0.2, "largest step {jump}");
    }
}
