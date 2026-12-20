//! The effects: drive (transformer, fuzz, transistor fuzz), bit rot, the
//! dark analog echo (BBD: smeared, darker and lower each repeat), the
//! crumbling digital echo and the hall (an eight-line feedback delay
//! network from a coffin to the abyss, tuned to the root, with freeze and
//! a tail that sinks in pitch). Buffers are made in `new` for 192 kHz.
use crate::dsp::{coef, soft, unit, Allpass, Delay, Drift, Lp1, Noise, Shifter};

// ------------------------------------------------------------------ drive

#[derive(Clone, Copy, Debug, Default)]
pub struct Drive {
    pre: [Lp1; 2],
    post: [Lp1; 2],
    dc: [f32; 2],
    dcx: [f32; 2],
    amt: f32,
}

impl Drive {
    pub fn set(&mut self, sr: f32, darker: f32) {
        for f in self.pre.iter_mut() {
            f.set(sr, 7000.0);
        }
        for f in self.post.iter_mut() {
            f.set(sr, 9000.0 - 6000.0 * darker);
        }
    }

    /// `amount` 0..1 (smoothed here), `kind` 0 transformer, 1 fuzz, 2
    /// transistor.
    pub fn tick(&mut self, c: usize, x: f32, amount: f32, kind: usize) -> f32 {
        if c == 0 {
            self.amt += (amount - self.amt) * 0.002;
        }
        let a = self.amt;
        if a < 1e-4 {
            return x;
        }
        let xi = self.pre[c].tick(x);
        let y = match kind {
            0 => {
                // A transformer: soft, a little even, mostly the lows.
                let k = 1.0 + 5.0 * a;
                (soft(k * xi + 0.15 * k * xi * xi.abs()) - 0.0) / k.sqrt()
            }
            1 => {
                // Fuzz: high gain into an asymmetric clip.
                let k = 2.0 + 45.0 * a * a;
                (soft(k * xi + 0.35) - soft(0.35)) * 0.55
            }
            _ => {
                // Transistor fuzz: part rectified, rough and gated.
                let k = 2.0 + 30.0 * a;
                let v = k * (0.55 * xi.abs() + 0.45 * xi);
                soft(v) * 0.5
            }
        };
        // Remove the offset the curves leave.
        let d = y - self.dcx[c] + 0.9995 * self.dc[c];
        self.dcx[c] = y;
        self.dc[c] = d;
        let wet = self.post[c].tick(d);
        let mix = (a * 2.0).min(1.0);
        x + (wet - x) * mix
    }
}

// ------------------------------------------------------------------ rot

/// Bit rot: fewer bits, a lower rate, dropouts and crackle, at `amount`.
pub struct Rot {
    sr: f32,
    hold: [f32; 2],
    phase: f32,
    gate: f32,
    gate_target: f32,
    gate_left: u32,
    noise: Noise,
    seed: u32,
    n: u64,
    /// How much is playing (crackle only on sound).
    env: f32,
}

impl Rot {
    pub fn new(sr: f32, seed: u32) -> Self {
        Rot {
            sr,
            hold: [0.0; 2],
            phase: 0.0,
            gate: 1.0,
            gate_target: 1.0,
            gate_left: 0,
            noise: Noise::new(seed ^ 0x2545_f491),
            seed,
            n: 0,
            env: 0.0,
        }
    }

    pub fn reset(&mut self) {
        *self = Rot::new(self.sr, self.seed);
    }

    pub fn tick(&mut self, l: f32, r: f32, a: f32) -> (f32, f32) {
        if a < 1e-3 {
            return (l, r);
        }
        // A lower rate (held samples).
        let rate = 1.0 / (1.0 + a * a * 14.0);
        self.phase += rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            let bits = 16.0 - 12.0 * a;
            let q = (2.0f32).powf(-bits);
            self.hold[0] = (l / q).round() * q;
            self.hold[1] = (r / q).round() * q;
        }
        // Dropouts: now and then the signal falls away for a moment.
        if self.gate_left == 0 {
            self.n += 1;
            let u = unit(self.seed, self.n);
            let per_s = a * a * 0.8;
            if u < per_s * 0.01 {
                self.gate_target = 0.05 * unit(self.seed, self.n + 7_777);
                self.gate_left = (self.sr * (0.015 + 0.08 * unit(self.seed, self.n + 99))) as u32;
            } else {
                self.gate_target = 1.0;
                self.gate_left = (self.sr * 0.01) as u32;
            }
        } else {
            self.gate_left -= 1;
        }
        self.gate += (self.gate_target - self.gate) * 0.01;
        self.env += ((l.abs() + r.abs()) - self.env) * 0.0005;
        let crack = if self.noise.next() > 1.0 - a * 0.0006 {
            self.noise.next() * 0.15 * a * (self.env * 30.0).min(1.0)
        } else {
            0.0
        };
        let w = (a * 1.6).min(1.0);
        let yl = l + (self.hold[0] * self.gate - l) * w + crack;
        let yr = r + (self.hold[1] * self.gate - r) * w + crack;
        (yl, yr)
    }
}

// ------------------------------------------------------------------ echo

/// The dark analog echo: a bucket-brigade line whose repeats are smeared
/// (two allpasses), darker each time (a lowpass that falls with DARKER)
/// and dragged down in pitch (a shifter in the loop); with Tuning a short
/// comb at the root's period makes the repeats ring on the root.
pub struct Bbd {
    sr: f32,
    line: [Delay; 2],
    smear: [[Allpass; 2]; 2],
    lp: [Lp1; 2],
    shift: [Shifter; 2],
    comb: [Delay; 2],
    time: f32,
    wow: Drift,
    fb: [f32; 2],
    noise: Noise,
    /// How much comes in (the hiss only rides on sound).
    env: f32,
}

impl Bbd {
    pub fn new(sr: f32) -> Self {
        let max = (1.6 * 192000.0f32.max(sr)) as usize;
        let ap = |ms: f32| Allpass::new((ms * 0.001 * 192000.0f32.max(sr)) as usize, 0.55);
        let mut b = Bbd {
            sr,
            line: [Delay::new(max), Delay::new(max)],
            smear: [[ap(7.3), ap(11.9)], [ap(8.1), ap(13.7)]],
            lp: [Lp1::default(); 2],
            shift: [
                Shifter::new((0.05 * sr) as usize),
                Shifter::new((0.061 * sr) as usize),
            ],
            comb: [
                Delay::new((sr / 25.0) as usize + 8),
                Delay::new((sr / 25.0) as usize + 8),
            ],
            time: 0.48 * sr,
            wow: Drift::new(5151),
            fb: [0.0; 2],
            noise: Noise::new(4242),
            env: 0.0,
        };
        for (c, s) in b.smear.iter_mut().enumerate() {
            s[0].len = (7.3 + c as f32 * 0.8) * 0.001 * sr;
            s[1].len = (11.9 + c as f32 * 1.8) * 0.001 * sr;
        }
        b
    }

    pub fn reset(&mut self) {
        for d in self.line.iter_mut().chain(self.comb.iter_mut()) {
            d.clear();
        }
        for s in self.smear.iter_mut().flatten() {
            s.clear();
        }
        for s in self.shift.iter_mut() {
            s.clear();
        }
        self.fb = [0.0; 2];
        self.env = 0.0;
    }

    pub fn set(&mut self, darker: f32) {
        for f in self.lp.iter_mut() {
            f.set(self.sr, 3800.0 - 2600.0 * darker);
        }
    }

    /// One control step of the time's wander.
    pub fn control(&mut self, dt: f32) -> f32 {
        self.wow.step(dt, 0.3)
    }

    /// One stereo sample. `time` in samples (glides: a moved time drags
    /// the pitch like tape), `fb` 0..0.95, `drag` 0..1, `tune` 0..1 and the
    /// root's period in samples, `wow` -1..1.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        l: f32,
        r: f32,
        time: f32,
        fb: f32,
        drag: f32,
        tune: f32,
        period: f32,
        wow: f32,
    ) -> (f32, f32) {
        self.time += (time - self.time) * 0.00004 * 48000.0 / self.sr;
        let ratio = (-(drag * 38.0) / 1200.0).exp2();
        let mut out = [0.0f32; 2];
        let input = [l, r];
        self.env += ((l.abs() + r.abs()) - self.env) * 0.0002;
        let hiss = 2e-5 * fb * (self.env * 50.0).min(1.0);
        for c in 0..2 {
            let t = self.time * if c == 0 { 1.0 } else { 1.31 } * (1.0 + 0.003 * wow);
            let y = self.line[c].read(t);
            out[c] = y;
        }
        for c in 0..2 {
            // Ping-pong: each side feeds the other.
            let mut v = out[1 - c] * fb;
            v = self.smear[c][0].tick(v);
            v = self.smear[c][1].tick(v);
            v = self.lp[c].tick(v);
            if drag > 0.001 {
                let sh = self.shift[c].tick(v, ratio);
                v += (sh - v) * (drag * 2.0).min(1.0);
            }
            if tune > 0.001 {
                let p = period.clamp(8.0, self.comb[c].len() as f32 - 4.0);
                let ring = self.comb[c].read(p - 1.0);
                self.comb[c].push(v + ring * 0.72);
                v += (ring * 0.6 - v * 0.2) * tune;
            }
            v = soft(v * 1.1) / 1.1 + self.noise.next() * hiss;
            self.line[c].push(input[c] * 0.8 + v);
        }
        (out[0], out[1])
    }
}

/// The crumbling digital echo: each pass loses bits and rate, gaps open
/// in it and now and then it stutters.
pub struct Crumble {
    sr: f32,
    line: [Delay; 2],
    hold: [f32; 2],
    phase: f32,
    gate: f32,
    gate_left: u32,
    jump: f32,
    seed: u32,
    n: u64,
    hp: [f32; 2],
}

impl Crumble {
    pub fn new(sr: f32, seed: u32) -> Self {
        let max = (1.6 * 192000.0f32.max(sr)) as usize;
        Crumble {
            sr,
            line: [Delay::new(max), Delay::new(max)],
            hold: [0.0; 2],
            phase: 0.0,
            gate: 1.0,
            gate_left: 0,
            jump: 0.0,
            seed,
            n: 0,
            hp: [0.0; 2],
        }
    }

    pub fn reset(&mut self) {
        for d in self.line.iter_mut() {
            d.clear();
        }
        self.hold = [0.0; 2];
        self.hp = [0.0; 2];
    }

    pub fn tick(&mut self, l: f32, r: f32, time: f32, fb: f32, rot: f32) -> (f32, f32) {
        // Now and then a gap or a stutter.
        if self.gate_left == 0 {
            self.n += 1;
            let u = unit(self.seed, self.n);
            if u < 0.08 + 0.3 * rot {
                self.gate = 0.0;
                self.gate_left = (self.sr * (0.02 + 0.1 * unit(self.seed, self.n + 31))) as u32;
            } else if u < 0.16 + 0.35 * rot {
                self.jump = self.sr * 0.03 * (1.0 + 3.0 * unit(self.seed, self.n + 63));
                self.gate = 1.0;
                self.gate_left = (self.sr * 0.06) as u32;
            } else {
                self.gate = 1.0;
                self.jump = 0.0;
                self.gate_left = (self.sr * (0.05 + 0.1 * unit(self.seed, self.n + 5))) as u32;
            }
        } else {
            self.gate_left -= 1;
        }
        let rate = 1.0 / (1.0 + 2.0 + 6.0 * rot);
        self.phase += rate;
        let take = self.phase >= 1.0;
        if take {
            self.phase -= 1.0;
        }
        let bits = 10.0 - 5.0 * rot;
        let q = (2.0f32).powf(-bits);
        let mut out = [0.0f32; 2];
        let input = [l, r];
        for c in 0..2 {
            let t = time * if c == 0 { 1.0 } else { 1.5 } + self.jump;
            let y = self.line[c].read(t);
            if take {
                self.hold[c] = (y / q).round() * q;
            }
            let y = self.hold[c] * self.gate;
            // A little highpass in the loop: the repeats thin out.
            self.hp[c] += (y - self.hp[c]) * 0.01;
            out[c] = y - self.hp[c];
        }
        for c in 0..2 {
            self.line[c].push(input[c] + soft(out[c] * fb));
        }
        (out[0], out[1])
    }
}

// ------------------------------------------------------------------ hall

const LINES: usize = 8;
/// Line lengths at the largest size, in ms (mutually prime-ish).
const BASE_MS: [f32; LINES] = [53.1, 61.7, 71.3, 83.9, 97.1, 109.3, 127.9, 151.3];
const AP_MS: [f32; 4] = [4.7, 6.1, 8.3, 11.9];

/// The hall: eight lines mixed by a Hadamard matrix, each with its own
/// damping; sizes from a coffin (a few ms) to the abyss (a third of a
/// second a line). With Tuning the lines are whole multiples of the root's
/// period, so the hall rings on the root's overtones. Freeze keeps what it
/// holds; Sink feeds the tail back through a shifter so it sinks.
pub struct Space {
    sr: f32,
    lines: Vec<Delay>,
    len: [f32; LINES],
    len_target: [f32; LINES],
    damp: [Lp1; LINES],
    gain: [f32; LINES],
    diff: [Allpass; 4],
    shifter: Shifter,
    sink_fb: f32,
    mods: [Drift; 2],
    frozen: f32,
    pub level: f32,
}

impl Space {
    pub fn new(sr: f32) -> Self {
        let big = 192000.0f32.max(sr);
        let lines = (0..LINES)
            .map(|k| Delay::new((BASE_MS[k] * 0.001 * 2.4 * big) as usize + 64))
            .collect();
        Space {
            sr,
            lines,
            len: [1000.0; LINES],
            len_target: [1000.0; LINES],
            damp: [Lp1::default(); LINES],
            gain: [0.5; LINES],
            diff: std::array::from_fn(|k| Allpass::new((AP_MS[k] * 0.001 * big) as usize, 0.62)),
            shifter: Shifter::new((0.09 * sr) as usize),
            sink_fb: 0.0,
            mods: [Drift::new(7001), Drift::new(7002)],
            frozen: 0.0,
            level: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for d in self.lines.iter_mut() {
            d.clear();
        }
        for a in self.diff.iter_mut() {
            a.clear();
        }
        self.shifter.clear();
        self.level = 0.0;
    }

    /// A control step: size 0..1, decay seconds, damping 0..1, tuning 0..1
    /// with the root's period in samples, freeze, sink.
    #[allow(clippy::too_many_arguments)]
    pub fn control(
        &mut self,
        dt: f32,
        size: f32,
        decay_s: f32,
        damp: f32,
        tune: f32,
        period: f32,
        freeze: bool,
        sink: f32,
    ) {
        let sr = self.sr;
        let scale = 0.06 + 2.3 * size * size;
        for k in 0..LINES {
            let mut l = BASE_MS[k] * 0.001 * scale * sr;
            if tune > 0.02 && period > 4.0 {
                let m = (l / period).round().max(1.0);
                l += (m * period - l) * tune.min(1.0);
            }
            let max = (self.lines[k].len() - 8) as f32;
            self.len_target[k] = l.clamp(16.0, max);
        }
        for (k, d) in self.mods.iter_mut().enumerate() {
            let m = d.step(dt, 0.2 + 0.1 * k as f32);
            let i = if k == 0 { 1 } else { 6 };
            self.len_target[i] *= 1.0 + 0.004 * m;
        }
        self.frozen += ((freeze as u8 as f32) - self.frozen) * (dt / 0.08).min(1.0);
        for k in 0..LINES {
            let t = decay_s.max(0.05);
            let g = (10f32).powf(-3.0 * self.len_target[k] / (sr * t));
            // Sinking: part of the recirculation goes through the shifter
            // instead, so the tail keeps falling without growing.
            self.gain[k] = (g + (1.0 - g) * self.frozen) * (1.0 - 0.5 * sink);
            let cut = (14000.0 * (1.0 - damp).powf(1.6) + 900.0) * (1.0 - 0.6 * self.frozen)
                + 20000.0 * self.frozen;
            self.damp[k].set(sr, cut);
        }
        let gm = self.gain.iter().sum::<f32>() / LINES as f32;
        self.sink_fb = sink * gm;
    }

    /// One stereo sample in, the hall's stereo out. `sink_ratio` below 1
    /// lowers the tail each time it comes around.
    pub fn tick(&mut self, l: f32, r: f32, sink_ratio: f32) -> (f32, f32) {
        let a = 0.0005;
        for k in 0..LINES {
            self.len[k] += (self.len_target[k] - self.len[k]) * a;
        }
        let mut x = (l + r) * 0.5 * (1.0 - self.frozen);
        for d in self.diff.iter_mut() {
            x = d.tick(x);
        }
        let mut y = [0.0f32; LINES];
        for k in 0..LINES {
            y[k] = self.lines[k].read(self.len[k]);
        }
        let out_l = (y[0] - y[2] + y[4] - y[6]) * 0.5;
        let out_r = (y[1] - y[3] + y[5] - y[7]) * 0.5;
        // The sinking tail: the hall's own output, lowered, fed back in.
        if self.sink_fb > 0.001 {
            let s = self.shifter.tick((out_l + out_r) * 0.5, sink_ratio);
            x += crate::dsp::soft(s * self.sink_fb * 0.4);
        }
        // Hadamard 8 (normalised): three butterfly stages.
        let mut h = y;
        let mut step = 1;
        while step < LINES {
            for i in (0..LINES).step_by(step * 2) {
                for j in i..i + step {
                    let (p, q) = (h[j], h[j + step]);
                    h[j] = p + q;
                    h[j + step] = p - q;
                }
            }
            step *= 2;
        }
        let norm = 1.0 / (LINES as f32).sqrt();
        for k in 0..LINES {
            let mut v = h[k] * norm;
            v = if self.frozen > 0.99 {
                v
            } else {
                let d = self.damp[k].tick(v);
                d + (v - d) * self.frozen
            };
            let input = if k % 2 == 0 { x } else { -x };
            self.lines[k].push(v * self.gain[k] + input * 0.6);
        }
        self.level += ((out_l.abs() + out_r.abs()) * 0.5 - self.level) * 0.0005;
        (out_l, out_r)
    }
}

/// The duck: follows the melody, lets the hall and echoes step back.
#[derive(Clone, Copy, Debug, Default)]
pub struct Duck {
    env: f32,
    pub gain: f32,
}

impl Duck {
    pub fn new() -> Self {
        Duck {
            env: 0.0,
            gain: 1.0,
        }
    }
    pub fn tick(&mut self, sr: f32, x: f32, amount: f32) -> f32 {
        let a = x.abs();
        let c = if a > self.env {
            coef(sr, 0.02)
        } else {
            coef(sr, 0.9)
        };
        self.env += (a - self.env) * c;
        let target = 1.0 / (1.0 + amount * 9.0 * self.env.min(1.0));
        self.gain += (target - self.gain) * coef(sr, 0.05);
        self.gain
    }
}
