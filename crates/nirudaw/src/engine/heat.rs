//! HEAT: the whole desk driven harder from one knob in the master section.
//!
//! Every track has a stage at its input (after the instrument, the clips
//! or the input, before its effects) and the master has one on the
//! summing bus. A stage is NIRUSTRIP's own channel (its desk model's
//! transformer and amplifier, the colour stage, with the EQ, compressor
//! and gate out): Drive follows HEAT, Tolerance follows DRIFT and every
//! track is a unit of its own (its parts differ a little), the noise
//! follows the signal (silent in silence). TONE tilts the result warm or
//! bright with two gentle shelves. Auto gain keeps the level close to the
//! clean one, and COMPARE (A/B) plays each stage clean at the loudness the
//! stage measured, so only the colour changes.
//!
//! HEAT at 0 costs nothing: the stages are not called. A silent track's
//! stage is not called either (unless the desk noise is on). Real time:
//! no allocation and no lock after `new`.
use crate::model::Heat;
use nirustrip::params as sp;

/// A biquad (RBJ shelves), two channels.
#[derive(Clone, Copy, Default)]
struct Shelf {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z: [[f32; 2]; 2],
}

impl Shelf {
    fn set(&mut self, rate: f32, freq: f32, db: f32, high: bool) {
        let a = 10f32.powf(db / 40.0);
        let w = std::f32::consts::TAU * freq / rate;
        let (sw, cw) = w.sin_cos();
        let s = 1.0f32;
        let alpha = sw / 2.0 * ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt();
        let sq = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = if high {
            (
                a * ((a + 1.0) + (a - 1.0) * cw + sq),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                a * ((a + 1.0) + (a - 1.0) * cw - sq),
                (a + 1.0) - (a - 1.0) * cw + sq,
                2.0 * ((a - 1.0) - (a + 1.0) * cw),
                (a + 1.0) - (a - 1.0) * cw - sq,
            )
        } else {
            (
                a * ((a + 1.0) - (a - 1.0) * cw + sq),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                a * ((a + 1.0) - (a - 1.0) * cw - sq),
                (a + 1.0) + (a - 1.0) * cw + sq,
                -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                (a + 1.0) + (a - 1.0) * cw - sq,
            )
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    fn run(&mut self, c: usize, x: f32) -> f32 {
        let z = &mut self.z[c];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y
    }
}

/// The largest block a stage takes at once.
pub const MAX: usize = super::program::BLOCK;

pub struct HeatStage {
    rate: f32,
    bus: bool,
    unit: u32,
    strip: Box<nirustrip::engine::Engine>,
    v: [f32; sp::COUNT],
    /// What `v` and the shelves were made for.
    key: (u32, u32, u32, u8, bool),
    low: Shelf,
    high: Shelf,
    tone_on: bool,
    /// The clean input, for COMPARE.
    dry: [Vec<f32>; 2],
    /// Smoothed mean squares in and out (loudness match for COMPARE).
    ms_in: f32,
    ms_out: f32,
    smooth: f32,
    /// Crosstalk (bus only): the other side's highs, a trace.
    xt_lp: [f32; 2],
    /// Frames since the input was last not silent (a tail runs out).
    quiet: u64,
    /// Resting: not called until a sound comes.
    rest: bool,
}

impl HeatStage {
    /// A stage for a track (`unit` 1..99, its parts) or the summing bus.
    pub fn new(rate: f32, unit: u32, bus: bool) -> HeatStage {
        let mut v = [0.0f32; sp::COUNT];
        for (i, p) in sp::PARAMS.iter().enumerate() {
            v[i] = p.default;
        }
        HeatStage {
            rate,
            bus,
            unit: unit.clamp(1, 99),
            strip: {
                let mut e = Box::new(nirustrip::engine::Engine::new(rate, unit.clamp(1, 99)));
                // HEAT keeps its own gentle scale: no push at the top.
                e.push = false;
                e
            },
            v,
            key: (u32::MAX, 0, 0, 0, false),
            low: Shelf::default(),
            high: Shelf::default(),
            tone_on: false,
            dry: [vec![0.0; MAX], vec![0.0; MAX]],
            ms_in: 0.0,
            ms_out: 0.0,
            smooth: 1.0 - (-1.0 / (0.4 * rate / 64.0)).exp(),
            xt_lp: [0.0; 2],
            quiet: 0,
            rest: true,
        }
    }

    /// Resting: silence in, silence out (it wakes exactly at the first
    /// sound, so skipping it while nothing reaches it changes nothing).
    pub fn resting(&self) -> bool {
        self.rest
    }

    pub fn reset(&mut self) {
        self.strip.reset();
        self.low.z = [[0.0; 2]; 2];
        self.high.z = [[0.0; 2]; 2];
        self.ms_in = 0.0;
        self.ms_out = 0.0;
        self.xt_lp = [0.0; 2];
    }

    fn prepare(&mut self, h: &Heat, desk: u8) {
        let key = (
            h.amount.to_bits(),
            h.tone.to_bits(),
            h.drift.to_bits(),
            desk,
            h.noise,
        );
        if key == self.key {
            return;
        }
        self.key = key;
        let a = h.amount.clamp(0.0, 1.0);
        let v = &mut self.v;
        v[sp::MODEL] = (desk as usize).min(sp::MODELS.len() - 1) as f32;
        v[sp::MODE] = if self.bus {
            sp::MODE_BUS as f32
        } else {
            sp::MODE_CHANNEL as f32
        };
        v[sp::EQ_IN] = 0.0;
        v[sp::COMP_IN] = 0.0;
        v[sp::GATE] = sp::GATE_OFF;
        v[sp::HPF] = sp::HPF_OFF;
        v[sp::LPF] = sp::LPF_OFF;
        v[sp::PHASE] = 0.0;
        v[sp::INPUT] = 0.0;
        v[sp::OUTPUT] = 0.0;
        v[sp::AUTO_GAIN] = 1.0;
        // The summing bus is driven a little less than the channels; the
        // curve is level dependent, so a full mix still heats it more.
        // Full HEAT is a desk pushed hard, not a distortion box.
        v[sp::DRIVE] = 100.0 * a * if self.bus { 0.5 } else { 0.75 };
        v[sp::TOLERANCE] = 100.0 * h.drift.clamp(0.0, 1.0);
        v[sp::UNIT] = self.unit as f32;
        v[sp::NOISE] = if h.noise {
            -14.0 + 10.0 * a
        } else {
            sp::NOISE_OFF
        };
        v[sp::NOISE_MODE] = sp::NM_FOLLOW as f32;
        v[sp::QUALITY] = 0.0;
        let t = h.tone.clamp(-1.0, 1.0) * (0.35 + 0.65 * a);
        self.tone_on = t.abs() > 0.01;
        self.high.set(self.rate, 4500.0, 4.0 * t, true);
        self.low.set(self.rate, 140.0, -1.5 * t, false);
    }

    /// Run on `l`, `r` (at most `MAX` frames). `compare`: heard clean at
    /// the loudness the stage makes. `crosstalk` (the bus only).
    pub fn process(
        &mut self,
        h: &Heat,
        desk: u8,
        l: &mut [f32],
        r: &mut [f32],
        compare: bool,
        crosstalk: bool,
    ) {
        let n = l.len().min(r.len()).min(MAX);
        if n == 0 {
            return;
        }
        // Where the sound is: the last frame that is not silent.
        let last = (0..n).rev().find(|&k| l[k] != 0.0 || r[k] != 0.0);
        let from = if self.rest {
            // Resting: wake at the first sound, exactly at its frame and
            // from a clean state, so where a block starts never matters
            // (playback and export are the same).
            let Some(k) = (0..n).find(|&k| l[k] != 0.0 || r[k] != 0.0) else {
                return;
            };
            self.reset();
            self.rest = false;
            k
        } else {
            0
        };
        match last {
            Some(k) => self.quiet = (n - 1 - k) as u64,
            None => self.quiet += n as u64,
        }
        // A tail runs out for a second after the sound, then the stage
        // rests (the desk noise follows the signal, so it is silent too).
        if self.quiet as f32 > self.rate {
            self.rest = true;
        }
        let (l, r) = (&mut l[from..n], &mut r[from..n]);
        let n = n - from;
        self.prepare(h, desk);
        self.dry[0][..n].copy_from_slice(&l[..n]);
        self.dry[1][..n].copy_from_slice(&r[..n]);
        self.strip.process(&self.v, &mut l[..n], &mut r[..n], None);
        if self.tone_on {
            for k in 0..n {
                l[k] = self.high.run(0, self.low.run(0, l[k]));
                r[k] = self.high.run(1, self.low.run(1, r[k]));
            }
        }
        if crosstalk && self.bus {
            // About -60 dB of the other side's highs, -45 dB at full HEAT.
            let g = 10f32.powf((-60.0 + 15.0 * h.amount.clamp(0.0, 1.0)) / 20.0);
            let c = 0.15f32;
            for k in 0..n {
                let (a, b) = (l[k], r[k]);
                self.xt_lp[0] += c * (b - self.xt_lp[0]);
                self.xt_lp[1] += c * (a - self.xt_lp[1]);
                l[k] = a + g * (b - self.xt_lp[0]);
                r[k] = b + g * (a - self.xt_lp[1]);
            }
        }
        // Loudness of both sides (blocks of 64, one pole).
        let (mut si, mut so) = (0.0f32, 0.0f32);
        for k in 0..n {
            si += self.dry[0][k] * self.dry[0][k] + self.dry[1][k] * self.dry[1][k];
            so += l[k] * l[k] + r[k] * r[k];
        }
        let steps = (n as f32 / 64.0).max(1.0);
        let a = 1.0 - (1.0 - self.smooth).powf(steps);
        self.ms_in += a * (si / n as f32 - self.ms_in);
        self.ms_out += a * (so / n as f32 - self.ms_out);
        if compare {
            let g = if self.ms_in > 1e-10 {
                (self.ms_out / self.ms_in).sqrt().clamp(0.25, 4.0)
            } else {
                1.0
            };
            l[..n].copy_from_slice(&self.dry[0][..n]);
            r[..n].copy_from_slice(&self.dry[1][..n]);
            for k in 0..n {
                l[k] *= g;
                r[k] *= g;
            }
        }
        for x in l[..n].iter_mut().chain(r[..n].iter_mut()) {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(n: usize, f: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / 48000.0).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(h: &Heat, compare: bool, x: &[f32]) -> Vec<f32> {
        let mut s = HeatStage::new(48000.0, 3, false);
        let mut out = Vec::new();
        for c in x.chunks(480) {
            let mut l = c.to_vec();
            let mut r = c.to_vec();
            s.process(h, 0, &mut l, &mut r, compare, false);
            out.extend_from_slice(&l);
        }
        out
    }

    #[test]
    fn heat_colours_and_compare_matches_the_loudness() {
        // A channel at a healthy level (-15 dBFS RMS).
        let x = sine(48000, 110.0, 0.25);
        let hot = Heat {
            amount: 1.0,
            ..Heat::default()
        };
        let y = run(&hot, false, &x);
        let diff: f32 = x
            .iter()
            .zip(&y)
            .skip(24000)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(diff > 0.002, "HEAT changes the sound: {diff}");
        // Auto gain keeps it near the clean level.
        let (rx, ry) = (rms(&x[24000..]), rms(&y[24000..]));
        assert!((ry / rx).log10().abs() * 20.0 < 3.0, "{rx} {ry}");
        // COMPARE: the clean signal at the heated loudness.
        let z = run(&hot, true, &x);
        let rz = rms(&z[24000..]);
        assert!((rz / ry).log10().abs() * 20.0 < 0.5, "{rz} {ry}");
    }

    #[test]
    fn the_same_at_any_block_size_and_nothing_in_silence() {
        let x = sine(24000, 220.0, 0.5);
        let h = Heat {
            amount: 0.6,
            tone: 0.5,
            ..Heat::default()
        };
        let mut a = HeatStage::new(48000.0, 5, false);
        let mut b = HeatStage::new(48000.0, 5, false);
        let (mut ya, mut yb) = (Vec::new(), Vec::new());
        for c in x.chunks(480) {
            let (mut l, mut r) = (c.to_vec(), c.to_vec());
            a.process(&h, 2, &mut l, &mut r, false, false);
            ya.extend_from_slice(&l);
        }
        for c in x.chunks(1000) {
            let (mut l, mut r) = (c.to_vec(), c.to_vec());
            b.process(&h, 2, &mut l, &mut r, false, false);
            yb.extend_from_slice(&l);
        }
        let d = ya
            .iter()
            .zip(&yb)
            .map(|(p, q)| (p - q).abs())
            .fold(0.0, f32::max);
        assert!(d < 1e-4, "block size changes the output: {d}");
        let mut s = HeatStage::new(48000.0, 5, false);
        for _ in 0..300 {
            let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
            s.process(&h, 0, &mut l, &mut r, false, false);
            assert!(l.iter().chain(&r).all(|v| *v == 0.0));
        }
    }
}
