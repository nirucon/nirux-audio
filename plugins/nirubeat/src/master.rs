//! The master section: drive, glue compressor, tape and a dark room.
//!
//! The room is an eight-line feedback delay network adapted from
//! NIRUVERB (plugins/niruverb/src/reverb.rs): the Hadamard mixing, the
//! linear-interpolated reads, the gliding allpass diffusers and the soft
//! curve are copied from there and cut down to eight lines with one
//! damping band, which is what a drum room needs and a fraction of the cost.
// The tank walks parallel arrays by line index; that reads best as is.
#![allow(clippy::needless_range_loop)]
use crate::voices::soft;
use niruaudio::dsp::{db_to_gain, gain_to_db, Biquad, Shape};

const N: usize = 8;

/// Fast Walsh-Hadamard transform of eight values, unit gain (NIRUVERB's
/// 16-point version cut to 8).
#[inline]
fn fwht8(x: &mut [f32; N]) {
    let mut h = 1;
    while h < N {
        let mut i = 0;
        while i < N {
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
    let s = 1.0 / (N as f32).sqrt();
    for v in x.iter_mut() {
        *v *= s;
    }
}

/// Linear-interpolated read `d` samples behind write position `w` (from NIRUVERB).
#[inline]
fn read_lin(buf: &[f32], mask: usize, w: usize, d: f32) -> f32 {
    let di = d as usize;
    let f = d - di as f32;
    let a = buf[w.wrapping_sub(di) & mask];
    let b = buf[w.wrapping_sub(di + 1) & mask];
    a + f * (b - a)
}

/// A Schroeder allpass (from NIRUVERB).
struct Diffuser {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
    d: f32,
}

impl Diffuser {
    fn new(max: usize, d: f32) -> Self {
        let n = (max + 4).next_power_of_two();
        Diffuser {
            buf: vec![0.0; n],
            mask: n - 1,
            w: 0,
            d,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let dv = read_lin(&self.buf, self.mask, self.w, self.d);
        let v = x + g * dv;
        self.buf[self.w & self.mask] = v;
        self.w = self.w.wrapping_add(1);
        dv - g * v
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// Line lengths in milliseconds: a dark stone room.
const LINE_MS: [f32; N] = [31.7, 37.9, 43.1, 49.3, 55.7, 61.3, 68.9, 77.1];
const MOD_RATE: [f32; N] = [0.31, 0.47, 0.23, 0.39, 0.53, 0.29, 0.43, 0.37];

pub struct Room {
    sr: f32,
    lines: Vec<Vec<f32>>,
    masks: [usize; N],
    w: usize,
    len: [f32; N],
    gain: [f32; N],
    lp: [f32; N],
    lp_a: f32,
    hp: [f32; N],
    hp_a: f32,
    ph: [f32; N],
    inc: [f32; N],
    depth: f32,
    diff: [Diffuser; 4],
    pre: Vec<f32>,
    pre_w: usize,
    pre_len: usize,
    decay: f32,
    dark: f32,
    /// Samples since the input was last heard (for skipping a dead tank).
    idle: u32,
    energy: f32,
}

impl Room {
    pub fn new(sr: f32) -> Self {
        let mut masks = [0; N];
        let mut len = [0.0; N];
        let lines = (0..N)
            .map(|i| {
                len[i] = LINE_MS[i] * 0.001 * sr;
                let n = (len[i] as usize + 64).next_power_of_two();
                masks[i] = n - 1;
                vec![0.0; n]
            })
            .collect();
        let ms = |m: f32| m * 0.001 * sr;
        let pre_len = ms(14.0) as usize;
        let mut r = Room {
            sr,
            lines,
            masks,
            w: 0,
            len,
            gain: [0.0; N],
            lp: [0.0; N],
            lp_a: 0.5,
            hp: [0.0; N],
            hp_a: 0.0,
            ph: [0.0; N],
            inc: [0.0; N],
            depth: ms(0.35),
            diff: [
                Diffuser::new(ms(5.0) as usize, ms(4.7)),
                Diffuser::new(ms(4.0) as usize, ms(3.6)),
                Diffuser::new(ms(13.0) as usize, ms(12.7)),
                Diffuser::new(ms(10.0) as usize, ms(9.3)),
            ],
            pre: vec![0.0; (pre_len + 2).next_power_of_two()],
            pre_w: 0,
            pre_len,
            decay: -1.0,
            dark: -1.0,
            idle: u32::MAX,
            energy: 0.0,
        };
        for i in 0..N {
            r.ph[i] = i as f32 * 0.17;
            r.inc[i] = MOD_RATE[i] / sr;
        }
        r.set(2.5, 0.5);
        r
    }

    pub fn reset(&mut self) {
        for l in self.lines.iter_mut() {
            l.fill(0.0);
        }
        for d in self.diff.iter_mut() {
            d.clear();
        }
        self.pre.fill(0.0);
        self.lp = [0.0; N];
        self.hp = [0.0; N];
        self.idle = u32::MAX;
        self.energy = 0.0;
    }

    /// RT60 in seconds, darkness 0..1.
    pub fn set(&mut self, decay: f32, dark: f32) {
        if decay == self.decay && dark == self.dark {
            return;
        }
        self.decay = decay;
        self.dark = dark;
        let t = decay.max(0.1);
        for i in 0..N {
            self.gain[i] = 10f32.powf(-3.0 * (self.len[i] + self.depth) / (self.sr * t));
        }
        let fc = 11000.0 * (0.09f32).powf(dark);
        self.lp_a = 1.0 - (-std::f32::consts::TAU * fc.min(self.sr * 0.45) / self.sr).exp();
        self.hp_a = 1.0 - (-std::f32::consts::TAU * 60.0 / self.sr).exp();
    }

    /// The tank has rung out and nothing new came in.
    pub fn silent(&self) -> bool {
        self.idle > (self.sr * (self.decay + 0.5)) as u32 && self.energy < 1e-10
    }

    /// Add the room's answer to `inl`/`inr` (its input) into `outl`/`outr` at `wet`.
    pub fn process(
        &mut self,
        inl: &[f32],
        inr: &[f32],
        outl: &mut [f32],
        outr: &mut [f32],
        wet: f32,
    ) {
        // The room turned off: empty it once, then skip it.
        if wet <= 0.0 {
            if self.idle != u32::MAX {
                self.reset();
            }
            return;
        }
        let loud = inl.iter().chain(inr.iter()).any(|v| v.abs() > 1e-9);
        if loud {
            self.idle = 0;
        } else if self.silent() {
            return;
        }
        let n = inl.len();
        self.idle = self.idle.saturating_add(n as u32);
        let mut energy = 0.0;
        for k in 0..n {
            // Pre-delay and diffusion of the mono sum, with the stereo
            // difference fed to alternate lines.
            let m = 0.5 * (inl[k] + inr[k]);
            let side = 0.5 * (inl[k] - inr[k]);
            let pm = self.pre.len() - 1;
            self.pre[self.pre_w & pm] = m;
            let d = self.pre[self.pre_w.wrapping_sub(self.pre_len) & pm];
            self.pre_w = self.pre_w.wrapping_add(1);
            let mut x = d;
            for df in self.diff.iter_mut() {
                x = df.tick(x, 0.62);
            }
            let mut y = [0.0f32; N];
            for i in 0..N {
                let tri = {
                    let p = self.ph[i];
                    self.ph[i] = (p + self.inc[i]).fract();
                    (p * 2.0 - 1.0).abs() * 2.0 - 1.0
                };
                let dl = self.len[i] + self.depth * (1.0 + tri);
                let v = read_lin(&self.lines[i], self.masks[i], self.w, dl);
                self.lp[i] += self.lp_a * (v - self.lp[i]);
                self.hp[i] += self.hp_a * (self.lp[i] - self.hp[i]);
                y[i] = (self.lp[i] - self.hp[i]) * self.gain[i];
            }
            let mut out = y;
            let (mut ol, mut or) = (0.0, 0.0);
            for i in 0..N {
                if i % 2 == 0 {
                    ol += out[i] * if i % 4 == 0 { 1.0 } else { -1.0 };
                } else {
                    or += out[i] * if i % 4 == 1 { 1.0 } else { -1.0 };
                }
            }
            fwht8(&mut out);
            for i in 0..N {
                let input = if i % 2 == 0 { x + side } else { x - side };
                let v = soft(out[i] + input * 0.5);
                self.lines[i][self.w & self.masks[i]] = v;
                energy += v * v;
            }
            self.w = self.w.wrapping_add(1);
            outl[k] += ol * wet * 0.7;
            outr[k] += or * wet * 0.7;
        }
        self.energy = energy / n.max(1) as f32;
    }
}

/// A one-pole DC blocker.
#[derive(Clone, Copy, Default)]
struct DcBlock {
    x1: f32,
    y1: f32,
    r: f32,
}

impl DcBlock {
    fn new(sr: f32) -> Self {
        DcBlock {
            x1: 0.0,
            y1: 0.0,
            r: 1.0 - std::f32::consts::TAU * 12.0 / sr,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Below this Tape amount the tape filters fade in with the amount.
const TAPE_FULL: f32 = 0.05;

/// The bus: drive, glue, tape, output.
pub struct Bus {
    sr: f32,
    env_db: f32,
    att: f32,
    rel: f32,
    pub reduction: f32,
    bump: [Biquad; 2],
    hf: [Biquad; 2],
    dc: [DcBlock; 2],
    tape: f32,
    /// Tape as it glides (20 ms) and the amount its filters are designed
    /// for: a swept Tape no longer steps the curve and switches the head
    /// bump and high loss in and out at once (it clicked).
    ts: f32,
    designed: f32,
    out: f32,
    drive: f32,
    glue: f32,
    idle: u32,
}

impl Bus {
    pub fn new(sr: f32) -> Self {
        Bus {
            sr,
            env_db: -120.0,
            att: 1.0 - (-1.0 / (0.008 * sr)).exp(),
            rel: 1.0 - (-1.0 / (0.14 * sr)).exp(),
            reduction: 0.0,
            bump: [Biquad::default(); 2],
            hf: [Biquad::default(); 2],
            dc: [DcBlock::new(sr); 2],
            tape: -1.0,
            ts: 0.0,
            designed: -1.0,
            out: 1.0,
            drive: 0.0,
            glue: 0.0,
            idle: 0,
        }
    }

    pub fn reset(&mut self) {
        self.env_db = -120.0;
        for b in self.bump.iter_mut().chain(self.hf.iter_mut()) {
            b.reset();
        }
        self.dc = [DcBlock::new(self.sr); 2];
    }

    /// Start at the output level (no fade in from unity).
    pub fn prime(&mut self, out_db: f32) {
        self.out = db_to_gain(out_db);
    }

    /// drive, glue, tape 0..1, output dB.
    pub fn process(
        &mut self,
        drive: f32,
        glue: f32,
        tape: f32,
        out_db: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len();
        // Nothing in and everything rung out: nothing to do.
        if l.iter().chain(r.iter()).all(|v| *v == 0.0) {
            self.idle = self.idle.saturating_add(n as u32);
            if self.idle > (0.5 * self.sr) as u32 {
                self.reduction = 0.0;
                return;
            }
        } else {
            self.idle = 0;
        }
        if self.tape < 0.0 {
            // The first block starts at the value (no glide in).
            self.ts = tape;
        }
        self.tape = tape;
        if self.ts <= 0.0 && tape > 0.0 {
            // Tape comes in from off: its filters start clean (they fade in).
            for b in self.bump.iter_mut().chain(self.hf.iter_mut()) {
                b.reset();
            }
            self.dc = [DcBlock::new(self.sr); 2];
        }
        let k_tape = 1.0 - (-1.0 / (0.02 * self.sr)).exp();
        // Filters follow the glide per block (32 samples or so when swept).
        let t_design = if self.ts == tape { tape } else { self.ts };
        if t_design != self.designed {
            self.designed = t_design;
            for c in 0..2 {
                self.bump[c].design(Shape::Peak, self.sr, 72.0, 0.9, 3.0 * t_design);
                self.hf[c].design(
                    Shape::LowPass,
                    self.sr,
                    20000.0 - 11500.0 * t_design,
                    0.6,
                    0.0,
                );
            }
        }
        let k_out = 1.0 - (-1.0 / (0.02 * self.sr)).exp();
        let target_out = db_to_gain(out_db);
        // Drive: up to 24 dB into a soft curve, the level kept.
        let dg = db_to_gain(drive * 24.0);
        let dcomp = 1.0 / dg.powf(0.75);
        // Glue: threshold and ratio follow the amount, with make-up.
        let thr = -4.0 - 22.0 * glue;
        let ratio = 1.5 + 2.5 * glue;
        let makeup = db_to_gain(-thr * (1.0 - 1.0 / ratio) * 0.35 * glue.min(1.0));
        let mut most = 0.0f32;
        for k in 0..n {
            self.drive += 0.002 * (drive - self.drive);
            self.glue += 0.002 * (glue - self.glue);
            let (mut a, mut b) = (l[k], r[k]);
            if drive > 0.0 || self.drive > 1e-4 {
                let wet = self.drive.min(1.0) * 4.0;
                let wet = wet.min(1.0);
                a += wet * (soft(a * dg) * dcomp - a);
                b += wet * (soft(b * dg) * dcomp - b);
            }
            if glue > 0.0 || self.glue > 1e-4 {
                let det = a.abs().max(b.abs());
                let db = gain_to_db(det.max(1e-6));
                let c = if db > self.env_db { self.att } else { self.rel };
                self.env_db += c * (db - self.env_db);
                let over = self.env_db - thr;
                // A 6 dB soft knee.
                let red = if over <= -3.0 {
                    0.0
                } else if over < 3.0 {
                    (1.0 - 1.0 / ratio) * (over + 3.0) * (over + 3.0) / 12.0
                } else {
                    (1.0 - 1.0 / ratio) * over
                };
                most = most.max(red);
                let g = db_to_gain(-red) * makeup;
                let mix = (self.glue * 4.0).min(1.0);
                a *= 1.0 + mix * (g - 1.0);
                b *= 1.0 + mix * (g - 1.0);
            }
            if self.ts != tape {
                let d = tape - self.ts;
                self.ts = if d.abs() < 1e-6 {
                    tape
                } else {
                    self.ts + k_tape * d
                };
            }
            if self.ts > 0.0 {
                // Asymmetric tape curve, head bump, high loss.
                let t = self.ts;
                let bias = 0.12 * t;
                let pre = 1.0 + 1.5 * t;
                let off = soft(bias);
                let ta = (soft(a * pre + bias) - off) / pre;
                let tb = (soft(b * pre + bias) - off) / pre;
                let ya = self.dc[0].tick(self.hf[0].tick(self.bump[0].tick(a + t * (ta - a))));
                let yb = self.dc[1].tick(self.hf[1].tick(self.bump[1].tick(b + t * (tb - b))));
                if t >= TAPE_FULL {
                    a = ya;
                    b = yb;
                } else {
                    // Low amounts fade the filters in and out with the
                    // amount (no preset sits below 5 %).
                    let w = t / TAPE_FULL;
                    a += w * (ya - a);
                    b += w * (yb - b);
                }
            }
            self.out += k_out * (target_out - self.out);
            l[k] = a * self.out;
            r[k] = b * self.out;
        }
        self.reduction = most;
    }
}
