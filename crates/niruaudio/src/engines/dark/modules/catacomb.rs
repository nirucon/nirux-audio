//! Catacomb: procedural stone and iron spaces from an eight-line feedback
//! delay network (Hadamard mixing). Stone spreads the lines irregularly,
//! damps the highs and diffuses the input; iron pulls the lines onto
//! multiples of one period, so the space rings like a tank or a pipe.
//!
//! A: size (crypt, catacomb, tunnel, cistern; boiler, bunker, pipeline,
//! water tower in iron), B: decay (T60 0.3 .. 12 s), C: material (stone to
//! iron), D: distance (pre-delay up to 180 ms and a duller, farther source).
use super::{Ctl, Module};
use crate::engines::dark::params::{catacomb_decay_s, catacomb_predelay_ms};
use crate::engines::dark::util::{allpass, clear_some, soft_limit, Line, Lp1};

const N: usize = 8;
/// Stone line lengths in ms at size 1 (mutually prime-ish).
const STONE: [f32; N] = [31.0, 37.3, 41.9, 47.7, 53.1, 59.3, 67.1, 73.7];
/// Iron: multiples of one period.
const IRON: [f32; N] = [5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0];
const MAX_SCALE: f32 = 2.3;

pub struct Catacomb {
    sr: f32,
    lines: [Line; N],
    damp: [Lp1; N],
    len: [f32; N],
    target: [f32; N],
    gain: [f32; N],
    pre: [Line; 2],
    diff: [[Line; 2]; 2],
    far: [Lp1; 2],
    pre_len: f32,
    pre_target: f32,
    diff_g: f32,
    t60: f32,
    lfo: f32,
    fresh: bool,
}

impl Catacomb {
    pub fn new(sr: f32) -> Self {
        let max = (STONE[N - 1] * MAX_SCALE * 0.001 * sr) as usize + 64;
        let line = || Line::new(max);
        Catacomb {
            sr,
            lines: std::array::from_fn(|_| line()),
            damp: [Lp1::default(); N],
            len: [1000.0; N],
            target: [1000.0; N],
            gain: [0.5; N],
            pre: [
                Line::new((0.19 * sr) as usize),
                Line::new((0.19 * sr) as usize),
            ],
            diff: std::array::from_fn(|_| {
                [
                    Line::new((0.02 * sr) as usize),
                    Line::new((0.02 * sr) as usize),
                ]
            }),
            far: [Lp1::default(); 2],
            pre_len: 0.0,
            pre_target: 0.0,
            diff_g: 0.6,
            t60: 2.0,
            lfo: 0.0,
            fresh: true,
        }
    }

    /// Line lengths in samples for size `a` (0..1) and material `m`.
    pub fn lengths(sr: f32, a: f32, m: f32) -> [f32; N] {
        let scale = 0.22 + (MAX_SCALE - 0.22) * a.powf(1.3);
        let period = 6.1 * scale;
        std::array::from_fn(|i| {
            let stone = STONE[i] * scale;
            let iron = IRON[i] * period;
            (stone + (iron - stone) * m) * 0.001 * sr
        })
    }
}

impl Module for Catacomb {
    fn set(&mut self, c: &Ctl) {
        let sr = self.sr;
        let m = c.c;
        self.target = Self::lengths(sr, c.a, m);
        self.t60 = catacomb_decay_s(c.b) * (1.0 + 0.4 * c.dark);
        // Stone is dull, iron keeps its highs; Darkness dulls both.
        let cut = (2200.0 + 9000.0 * m * m) * (1.0 - 0.55 * c.dark);
        for d in self.damp.iter_mut() {
            d.set(sr, cut);
        }
        self.pre_target = catacomb_predelay_ms(c.d) * 0.001 * sr;
        let far = 16000.0 * (2200.0f32 / 16000.0).powf(c.d) * (1.0 - 0.3 * c.dark);
        for f in self.far.iter_mut() {
            f.set(sr, far);
        }
        self.diff_g = 0.68 * (1.0 - m) + 0.2;
        if self.fresh {
            self.len = self.target;
            self.pre_len = self.pre_target;
            self.fresh = false;
        }
        for i in 0..N {
            self.gain[i] = 10f32.powf(-3.0 * self.target[i] / (self.t60 * sr));
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let n = l.len();
        // Lengths glide (about 80 ms) so Size never clicks.
        let k = 1.0 - (-1.0 / (0.08 * sr)).exp();
        let lfo_step = std::f32::consts::TAU * 0.31 / sr;
        let wob = 0.0004 * sr;
        let dl = [7.1e-3 * sr, 11.3e-3 * sr];
        for i in 0..n {
            for j in 0..N {
                self.len[j] += k * (self.target[j] - self.len[j]);
            }
            self.pre_len += k * (self.pre_target - self.pre_len);
            self.lfo += lfo_step;
            if self.lfo > std::f32::consts::TAU {
                self.lfo -= std::f32::consts::TAU;
            }
            // The source: pre-delay, distance and a little diffusion.
            let mut src = [l[i], r[i]];
            for ch in 0..2 {
                self.pre[ch].push(src[ch]);
                let mut v = if self.pre_len >= 1.0 {
                    self.pre[ch].read(self.pre_len)
                } else {
                    src[ch]
                };
                v = self.far[ch].tick(v);
                for (q, line) in self.diff[ch].iter_mut().enumerate() {
                    v = allpass(line, dl[q] * (1.0 + 0.13 * ch as f32), self.diff_g, v);
                }
                src[ch] = v;
            }
            // Read the lines (two of them move slowly against ringing).
            let mut v = [0.0f32; N];
            for j in 0..N {
                let m = match j {
                    0 => wob * self.lfo.sin(),
                    5 => wob * self.lfo.cos(),
                    _ => 0.0,
                };
                v[j] = self.lines[j].read(self.len[j] + m);
            }
            let out_l = v[0] - v[2] + v[4] - v[6];
            let out_r = v[1] - v[3] + v[5] - v[7];
            // Hadamard mixing (fast Walsh-Hadamard, scaled to unitary).
            let mut h = 1;
            while h < N {
                let mut a = 0;
                while a < N {
                    for b in a..a + h {
                        let (x, y) = (v[b], v[b + h]);
                        v[b] = x + y;
                        v[b + h] = x - y;
                    }
                    a += 2 * h;
                }
                h *= 2;
            }
            let norm = 1.0 / (N as f32).sqrt();
            for j in 0..N {
                let inp = if j % 2 == 0 { src[0] } else { src[1] };
                let fb = self.damp[j].tick(v[j] * norm) * self.gain[j];
                self.lines[j].push(soft_limit(fb + inp * 0.5, 2.0));
            }
            l[i] = out_l * 0.55;
            r[i] = out_r * 0.55;
        }
    }

    fn reset(&mut self) {
        for d in self.damp.iter_mut() {
            d.z = 0.0;
        }
        for f in self.far.iter_mut() {
            f.z = 0.0;
        }
        self.fresh = true;
    }

    fn clear(&mut self, pos: &mut usize, budget: usize) -> bool {
        let [p0, p1] = &mut self.pre;
        let bufs = self
            .lines
            .iter_mut()
            .chain(self.diff.iter_mut().flat_map(|d| d.iter_mut()))
            .map(|l| &mut l.buf[..])
            .chain([&mut p0.buf[..], &mut p1.buf[..]]);
        clear_some(bufs, pos, budget)
    }

    fn tail(&self) -> f32 {
        self.t60 * 1.1 + self.pre_target / self.sr + 0.1
    }
}
