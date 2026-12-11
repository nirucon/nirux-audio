//! Smear: sound into fog without latency. A chain of first-order all-passes
//! disperses transients into chirps, long Schroeder all-passes blur them
//! into a wash, and a cross-coupled loop of modulated all-passes holds the
//! fog for as long as Fog says. There are no discrete echoes to hear.
//!
//! A: blur (8 .. 120 ms of diffusion), B: fog (decay 0.4 .. 20 s),
//! C: tone (a low-pass in the loop, 600 Hz .. 15 kHz), D: drift (how much
//! the loop's all-passes wander, from still to seasick).
use super::{Ctl, Module};
use crate::engines::dark::params::{smear_blur_ms, smear_fog_s, smear_tone_hz};
use crate::engines::dark::util::{allpass, clear_some, soft_limit, Drift, Line, Lp1};

const DISP: usize = 8;
const DIFF: [f32; 4] = [0.13, 0.19, 0.29, 0.39];

struct Side {
    disp: [f32; DISP],
    diff: [Line; 4],
    ap: Line,
    del: Line,
    damp: Lp1,
    drift: Drift,
    out: f32,
}

pub struct Smear {
    sr: f32,
    side: [Side; 2],
    blur: f32,
    blur_target: f32,
    disp_c: f32,
    diff_g: f32,
    fog: f32,
    tone: f32,
    drift: f32,
    lfo: f32,
    fresh: bool,
}

impl Smear {
    pub fn new(sr: f32) -> Self {
        let s = |seed| Side {
            disp: [0.0; DISP],
            diff: [
                Line::new((0.07 * sr) as usize),
                Line::new((0.07 * sr) as usize),
                Line::new((0.07 * sr) as usize),
                Line::new((0.07 * sr) as usize),
            ],
            ap: Line::new((0.09 * sr) as usize),
            del: Line::new((0.21 * sr) as usize),
            damp: Lp1::default(),
            drift: Drift::new(seed),
            out: 0.0,
        };
        Smear {
            sr,
            side: [s(17), s(23)],
            blur: 30.0,
            blur_target: 30.0,
            disp_c: -0.6,
            diff_g: 0.65,
            fog: 2.0,
            tone: 4000.0,
            drift: 0.0,
            lfo: 0.0,
            fresh: true,
        }
    }

    /// The loop lengths in samples for channel `ch` at blur `b` ms.
    fn tank(&self, ch: usize, b: f32) -> (f32, f32) {
        let k = if ch == 0 { 1.0 } else { 1.13 };
        (
            (22.0 + 0.4 * b) * 0.001 * self.sr * k,
            (60.0 + 0.9 * b) * 0.001 * self.sr * k,
        )
    }
}

impl Module for Smear {
    fn set(&mut self, c: &Ctl) {
        self.blur_target = smear_blur_ms(c.a);
        self.disp_c = -(0.45 + 0.45 * c.a);
        self.diff_g = 0.6 + 0.15 * c.a;
        self.fog = smear_fog_s(c.b) * (1.0 + 0.5 * c.dark);
        self.tone = smear_tone_hz(c.c) * (1.0 - 0.6 * c.dark);
        self.drift = c.d;
        for s in self.side.iter_mut() {
            s.damp.set(self.sr, self.tone);
        }
        if self.fresh {
            self.blur = self.blur_target;
            self.fresh = false;
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let k_blur = 1.0 - (-1.0 / (0.15 * sr)).exp();
        let lfo_step = std::f32::consts::TAU * 0.13 / sr;
        let mod_depth = (0.3 + 6.0 * self.drift) * 0.001 * sr;
        let n = l.len();
        let gains = [0, 1].map(|ch| {
            let (ap_len, del_len) = self.tank(ch, self.blur);
            10f32.powf(-3.0 * (ap_len + del_len) / (self.fog * sr))
        });
        for i in 0..n {
            self.blur += k_blur * (self.blur_target - self.blur);
            let b = self.blur;
            self.lfo += lfo_step;
            if self.lfo > std::f32::consts::TAU {
                self.lfo -= std::f32::consts::TAU;
            }
            // One loop pass covers both sides: the gain per side follows
            // the decay time over the length of that side.
            let x = [l[i], r[i]];
            let mut y = [0.0f32; 2];
            let cross = [self.side[1].out, self.side[0].out];
            for ch in 0..2 {
                let (ap_len, del_len) = self.tank(ch, b);
                let g = gains[ch];
                let c = self.disp_c;
                let dg = self.diff_g;
                let wob = self.side[ch].drift.tick((0.37 * sr) as u32, 4.0 / sr);
                let s = &mut self.side[ch];
                // Dispersion.
                let mut v = x[ch];
                for z in s.disp.iter_mut() {
                    let o = c * v + *z;
                    *z = v - c * o;
                    v = o;
                }
                // Diffusion.
                let kk = if ch == 0 { 1.0 } else { 1.07 };
                for (j, line) in s.diff.iter_mut().enumerate() {
                    let d = DIFF[j] * b * 0.001 * sr * kk;
                    v = allpass(line, d.max(2.0), dg, v);
                }
                let diffused = v;
                // The loop.
                let phase = if ch == 0 { self.lfo } else { self.lfo + 1.9 };
                let m = mod_depth * (0.6 * phase.sin() + 0.4 * wob);
                let into = diffused + cross[ch] * g;
                let a = allpass(&mut s.ap, (ap_len + m).max(2.0), 0.55, into);
                s.del.push(soft_limit(s.damp.tick(a), 1.5));
                s.out = s.del.read(del_len);
                y[ch] = 0.45 * diffused + 0.8 * s.out;
            }
            l[i] = y[0];
            r[i] = y[1];
        }
    }

    fn reset(&mut self) {
        for s in self.side.iter_mut() {
            s.disp = [0.0; DISP];
            s.damp.z = 0.0;
            s.out = 0.0;
        }
        self.fresh = true;
    }

    fn clear(&mut self, pos: &mut usize, budget: usize) -> bool {
        let [a, b] = &mut self.side;
        let bufs = a
            .diff
            .iter_mut()
            .chain(b.diff.iter_mut())
            .map(|l| &mut l.buf[..])
            .chain([
                &mut a.ap.buf[..],
                &mut a.del.buf[..],
                &mut b.ap.buf[..],
                &mut b.del.buf[..],
            ]);
        clear_some(bufs, pos, budget)
    }

    fn tail(&self) -> f32 {
        self.fog * 1.1 + self.blur * 0.004
    }
}
