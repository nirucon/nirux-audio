#![allow(clippy::needless_range_loop)]
//! The rig's own delay engine, shared by the delay pedals (any slot) and
//! the post DELAY block's Ambient and Modern modes.
//!
//! One line per channel, sized once for ten seconds (plus room for Wide
//! and modulation) when the rig is made: nothing is allocated while it
//! runs. Four voices plus a reverse reader:
//!
//! - **Tape**: wow, flutter and drift, a saturating record head (high
//!   feedback self-oscillates into it and stays bounded), each repeat
//!   darker; Age darkens, wobbles and hisses more.
//! - **Digital**: exact repeats, a tone filter in the loop (clean at the
//!   top), a short crossfade when the time changes.
//! - **Ambient**: four allpasses inside the loop, so every repeat smears
//!   further into a cloud, and a slow light modulation.
//! - **Modern**: band-limited repeats that duck while you play and bloom
//!   in the gaps.
//! - **Reverse**: two overlapping windowed grains read backwards (the
//!   WRAITH reverse reverb reads its reverb through it).
//!
//! `process` replaces its input with the wet signal only; the caller
//! mixes (dry stays exact).
use crate::amp::soft;
use niruaudio::dsp::{time_coef, Biquad, Noise, Shape};

/// The shortest and longest delay (ms).
pub const MIN_MS: f32 = 20.0;
pub const MAX_MS: f32 = 10_000.0;
/// The Wide mode's right channel runs this much longer.
const WIDE: f32 = 1.06;
/// Control updates (modulation, filters) every this many samples.
const SLICE: usize = 32;
/// The Ambient voice's allpasses inside the loop (ms; right a little longer).
const AP_MS: [f32; 4] = [8.9, 14.3, 23.7, 37.1];
/// Crossfade when the time changes (digital, ambient, modern).
const XFADE_MS: f32 = 60.0;
/// Fade when the voice changes.
const SWITCH_MS: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Tape,
    Digital,
    Ambient,
    Modern,
    Reverse,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub voice: Voice,
    /// The delay time (MIN_MS..MAX_MS).
    pub ms: f32,
    /// Loop gain. Below 1 every tail decays; Tape may go above 1 and
    /// self-oscillates into its saturation (bounded).
    pub feedback: f32,
    /// The character knob, 0..1: age, tone, diffusion or ducking.
    pub character: f32,
    /// 0 mono, 1 stereo, 2 ping-pong, 3 wide (only with two channels).
    pub stereo: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            voice: Voice::Digital,
            ms: 400.0,
            feedback: 0.4,
            character: 0.5,
            stereo: 1,
        }
    }
}

/// A soft-knee limiter: linear below `knee * c`, never past `c`.
#[inline]
fn ceiling(x: f32, c: f32, knee: f32) -> f32 {
    let k = knee * c;
    let a = x.abs();
    if a <= k {
        x
    } else {
        let room = c - k;
        (k + room * soft((a - k) / room)).copysign(x)
    }
}

/// A Schroeder allpass with a fixed buffer.
struct Ap {
    buf: Box<[f32]>,
    mask: usize,
    pos: usize,
    len: usize,
}

impl Ap {
    fn new(size: usize, len: usize) -> Ap {
        Ap {
            buf: niruaudio::dsp::touched_zeros(size),
            mask: size - 1,
            pos: 0,
            len: len.clamp(1, size - 1),
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let d = self.buf[(self.pos + self.mask + 1 - self.len) & self.mask];
        let v = x - g * d;
        self.buf[self.pos] = v;
        self.pos = (self.pos + 1) & self.mask;
        g * v + d
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

#[derive(Clone, Copy)]
struct Grain {
    p: f32,
    len: f32,
}

struct Line {
    buf: Box<[f32]>,
    hp: Biquad,
    lp: Biquad,
    tone: f32,
    ap: [Ap; 4],
    noise: Noise,
    hiss: f32,
    env: f32,
    grains: [Grain; 2],
}

impl Line {
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.hp.reset();
        self.lp.reset();
        self.tone = 0.0;
        for a in &mut self.ap {
            a.clear();
        }
        self.hiss = 0.0;
        self.env = 0.0;
    }
}

pub struct Delay {
    sr: f32,
    mask: usize,
    lines: Vec<Line>,
    w: usize,
    voice: Voice,
    fade: f32,
    fade_step: f32,
    d_cur: f32,
    d_a: f32,
    d_b: f32,
    xf: f32,
    xf_on: bool,
    xf_step: f32,
    glide: f32,
    fb: f32,
    chr: f32,
    k_par: f32,
    tone_a: f32,
    ap_g: f32,
    lp_on: bool,
    ph_wow: f32,
    ph_flut: f32,
    drift: f32,
    dn: Noise,
    m_prev: [f32; 2],
    m_next: [f32; 2],
    slice_left: usize,
    duck_env: f32,
    duck_att: f32,
    duck_rel: f32,
    env_rel: f32,
    hiss_a: f32,
    design: Option<(Voice, i32)>,
    primed: bool,
    /// The peak of the wet signal in the last block.
    pub wet_peak: f32,
}

impl Delay {
    /// A delay of `chans` (1 or 2) lines at `sr`, room for MAX_MS.
    pub fn new(sr: f32, chans: usize) -> Delay {
        let sr = sr.max(8000.0);
        let len = ((sr * (MAX_MS * 0.001 * WIDE + 0.06)) as usize).next_power_of_two();
        let ap_size = ((AP_MS[3] * 1.08 * 0.001 * sr) as usize + 8).next_power_of_two();
        let lines = (0..chans.clamp(1, 2))
            .map(|c| {
                let k = if c == 0 { 1.0 } else { 1.07 };
                Line {
                    buf: niruaudio::dsp::touched_zeros(len),
                    hp: Biquad::default(),
                    lp: Biquad::default(),
                    tone: 0.0,
                    ap: std::array::from_fn(|i| {
                        Ap::new(ap_size, (AP_MS[i] * k * 0.001 * sr) as usize)
                    }),
                    noise: Noise::new(0x51ed_270b ^ (c as u32 * 7919 + 1)),
                    hiss: 0.0,
                    env: 0.0,
                    grains: [Grain { p: 0.0, len: 1.0 }; 2],
                }
            })
            .collect();
        Delay {
            sr,
            mask: len - 1,
            lines,
            w: 0,
            voice: Voice::Digital,
            fade: 1.0,
            fade_step: 1.0 / (SWITCH_MS * 0.001 * sr),
            d_cur: 0.4 * sr,
            d_a: 0.4 * sr,
            d_b: 0.4 * sr,
            xf: 0.0,
            xf_on: false,
            xf_step: 1.0 / (XFADE_MS * 0.001 * sr),
            glide: time_coef(sr, 160.0),
            fb: 0.0,
            chr: 0.5,
            k_par: time_coef(sr, 20.0),
            tone_a: 1.0,
            ap_g: 0.5,
            lp_on: true,
            ph_wow: 0.0,
            ph_flut: 0.0,
            drift: 0.0,
            dn: Noise::new(0x0bad_cafe),
            m_prev: [0.0; 2],
            m_next: [0.0; 2],
            slice_left: 0,
            duck_env: 0.0,
            duck_att: time_coef(sr, 6.0),
            duck_rel: time_coef(sr, 120.0),
            env_rel: time_coef(sr, 250.0),
            hiss_a: 1.0 - (-std::f32::consts::TAU * 6000.0 / sr).exp(),
            design: None,
            primed: false,
            wet_peak: 0.0,
        }
    }

    pub fn channels(&self) -> usize {
        self.lines.len()
    }

    /// Bytes held (for the notes and tests).
    pub fn memory(&self) -> usize {
        self.lines
            .iter()
            .map(|l| (l.buf.len() + l.ap.iter().map(|a| a.buf.len()).sum::<usize>()) * 4)
            .sum()
    }

    pub fn reset(&mut self) {
        for l in &mut self.lines {
            l.clear();
        }
        self.w = 0;
        self.slice_left = 0;
        self.duck_env = 0.0;
        self.design = None;
        self.xf_on = false;
        self.xf = 0.0;
        self.fade = 1.0;
        self.primed = false;
        self.wet_peak = 0.0;
    }

    fn target(&self, s: &Settings) -> f32 {
        let max = (self.mask as f32 - 8.0) / WIDE - 0.05 * self.sr;
        (s.ms.clamp(MIN_MS * 0.1, MAX_MS) * 0.001 * self.sr).clamp(2.0, max)
    }

    /// Start a voice (the echoes are faded out): clean lines, no ghosts.
    fn enter(&mut self, v: Voice, target: f32) {
        for l in &mut self.lines {
            l.clear();
            l.grains = [
                Grain {
                    p: 0.0,
                    len: target,
                },
                Grain {
                    p: 0.5 * target,
                    len: target,
                },
            ];
        }
        self.d_cur = target;
        self.d_a = target;
        self.d_b = target;
        self.xf_on = false;
        self.design = None;
        self.voice = v;
    }

    /// Fractional read `d` samples behind the write head (cubic Hermite).
    #[inline]
    fn read(buf: &[f32], mask: usize, w: usize, d: f32) -> f32 {
        let d = d.clamp(2.0, (mask - 4) as f32);
        let di = d as usize;
        let f = d - di as f32;
        let at = |k: usize| buf[(w + mask + 1 - k) & mask];
        let xm1 = at(di - 1);
        let x0 = at(di);
        let x1 = at(di + 1);
        let x2 = at(di + 2);
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * f + c2) * f + c1) * f + x0
    }

    /// Filters for the voice and character (redesigned only on change).
    fn configure(&mut self, v: Voice, chr: f32) {
        let q = (chr * 256.0).round() as i32;
        if self.design == Some((v, q)) {
            return;
        }
        self.design = Some((v, q));
        let c = q as f32 / 256.0;
        let sr = self.sr;
        let (hp, lp, lq) = match v {
            // Age: 7.2 kHz down to about 2 kHz, darker every repeat.
            Voice::Tape => (75.0, 7200.0 * (1.0 - 0.72 * c), 0.6),
            // Tone: 900 Hz to 20 kHz; clean (no filter) at the top.
            Voice::Digital => (30.0, 900.0 * 22f32.powf(c), 0.6),
            Voice::Ambient => (120.0, 6200.0 * (1.0 - 0.3 * c), 0.6),
            Voice::Modern => (260.0, 4200.0, 0.75),
            // Reverse: the character is a tone, 1.5 kHz to 12 kHz.
            Voice::Reverse => (60.0, 1500.0 * 8f32.powf(c), 0.6),
        };
        self.lp_on = !(v == Voice::Digital && c >= 0.98);
        let lp = lp.min(0.45 * sr);
        self.tone_a = 1.0 - (-std::f32::consts::TAU * (lp * 1.5).min(0.45 * sr) / sr).exp();
        self.ap_g = 0.3 + 0.42 * c;
        for l in &mut self.lines {
            l.hp.design(Shape::HighPass, sr, hp, 0.6, 0.0);
            l.lp.design(Shape::LowPass, sr, lp, lq, 0.0);
        }
    }

    /// Delay modulation at the end of a slice, in samples, per channel.
    fn modulation(&mut self, v: Voice, stereo: usize, c: f32) -> [f32; 2] {
        let dt = SLICE as f32 / self.sr;
        let ms = self.sr * 0.001;
        let tau = std::f32::consts::TAU;
        let off = if stereo == 0 { 0.0 } else { 0.25 };
        match v {
            Voice::Tape => {
                self.ph_wow = (self.ph_wow + (0.55 + 0.1 * self.drift) * dt).fract();
                self.ph_flut = (self.ph_flut + 6.8 * dt).fract();
                self.drift += 0.01 * (self.dn.next() - self.drift);
                let wow = 0.35 + 2.2 * c;
                let flut = 0.03 + 0.09 * c;
                let dr = 0.4 + 1.5 * c;
                std::array::from_fn(|ch| {
                    let o = off * ch as f32;
                    let sw = (tau * (self.ph_wow + o)).sin();
                    let sf = (tau * (self.ph_flut + 0.7 * o)).sin();
                    (wow * (1.0 + sw) + flut * sf + dr * self.drift) * ms
                })
            }
            Voice::Ambient => {
                self.ph_wow = (self.ph_wow + 0.21 * dt).fract();
                self.ph_flut = (self.ph_flut + 0.33 * dt).fract();
                let depth = 0.6 + 2.0 * c;
                std::array::from_fn(|ch| {
                    let o = 0.37 * ch as f32;
                    let a = (tau * (self.ph_wow + o)).sin();
                    let b = (tau * (self.ph_flut + o)).sin();
                    depth * (1.0 + 0.6 * a + 0.4 * b) * ms
                })
            }
            _ => [0.0; 2],
        }
    }

    /// Run one block: `l` (and `r` with two lines) go in dry and come out
    /// wet. `in_gain` scales what enters the line (0 lets the echoes ring
    /// out: trails).
    pub fn process(&mut self, s: &Settings, in_gain: f32, l: &mut [f32], r: Option<&mut [f32]>) {
        let two = self.lines.len() == 2;
        let mut dummy = [0.0f32; 0];
        let (r, has_r) = match r {
            Some(r) if two => (r, true),
            _ => (&mut dummy[..], false),
        };
        let n = if has_r { l.len().min(r.len()) } else { l.len() };
        let target = self.target(s);
        if !self.primed {
            self.primed = true;
            self.enter(s.voice, target);
            self.fb = s.feedback;
            self.chr = s.character;
        }
        let stereo = if two { s.stereo.min(3) } else { 0 };
        let mask = self.mask;
        let mut peak = 0.0f32;
        let mut i = 0;
        while i < n {
            let fresh = self.slice_left == 0;
            if fresh {
                self.slice_left = SLICE;
            }
            let into = SLICE - self.slice_left;
            let end = (i + self.slice_left).min(n);
            self.slice_left -= end - i;
            let v = self.voice;
            if fresh {
                self.chr += (SLICE as f32 * self.k_par).min(1.0) * (s.character - self.chr);
                let c = self.chr;
                self.configure(v, c);
                self.m_prev = self.m_next;
                self.m_next = self.modulation(v, stereo, c);
            }
            let c = self.chr;
            let (m0, m1) = (self.m_prev, self.m_next);
            let spread = [1.0, if stereo == 3 { WIDE } else { 1.0 }];
            // Tape drives into its head harder with age (a lower ceiling);
            // the others limit just under full scale.
            let drv = 2.0 + 1.4 * c;
            let hiss_lvl = if v == Voice::Tape { c * 0.0012 } else { 0.0 };
            let duck_k = if v == Voice::Modern { 60.0 * c } else { 0.0 };
            let cross = if v == Voice::Ambient && has_r {
                0.3 * c
            } else {
                0.0
            };
            let (tone_a, ap_g, lp_on) = (self.tone_a, self.ap_g, self.lp_on);
            for k in i..end {
                let t = (into + k - i + 1) as f32 / SLICE as f32;
                if s.voice != self.voice {
                    self.fade -= self.fade_step;
                    if self.fade <= 0.0 {
                        self.fade = 0.0;
                        self.enter(s.voice, target);
                    }
                } else if self.fade < 1.0 {
                    self.fade = (self.fade + self.fade_step).min(1.0);
                }
                let fade = self.fade;
                match v {
                    Voice::Tape => {
                        let step = (self.glide * (target - self.d_cur)).clamp(-0.9, 0.9);
                        self.d_cur += step;
                    }
                    Voice::Reverse => self.d_cur = target,
                    _ => {
                        if !self.xf_on && (target - self.d_a).abs() > 0.5 {
                            self.d_b = target;
                            self.xf_on = true;
                            self.xf = 0.0;
                        }
                        if self.xf_on {
                            self.xf += self.xf_step;
                            if self.xf >= 1.0 {
                                self.d_a = self.d_b;
                                self.xf_on = false;
                                self.xf = 0.0;
                            }
                        }
                        self.d_cur = self.d_a;
                    }
                }
                self.fb += self.k_par * (s.feedback - self.fb);
                let fb = self.fb * fade;
                let dry = [l[k], if has_r { r[k] } else { 0.0 }];
                let lvl = dry[0].abs().max(dry[1].abs()) * in_gain;
                let a = if lvl > self.duck_env {
                    self.duck_att
                } else {
                    self.duck_rel
                };
                self.duck_env += a * (lvl - self.duck_env);
                let duck = 1.0 / (1.0 + duck_k * self.duck_env);
                let input = match stereo {
                    0 if has_r => {
                        let m = 0.5 * (dry[0] + dry[1]);
                        [m, m]
                    }
                    2 => [0.5 * (dry[0] + dry[1]), 0.0],
                    _ => dry,
                };
                let sm = self.xf * self.xf * (3.0 - 2.0 * self.xf);
                let mut echo = [0.0f32; 2];
                let chans = if has_r { 2 } else { 1 };
                for ch in 0..chans {
                    let md = m0[ch] + (m1[ch] - m0[ch]) * t;
                    let line = &mut self.lines[ch];
                    let buf = &line.buf[..];
                    let raw = match v {
                        Voice::Tape => Self::read(buf, mask, self.w, self.d_cur * spread[ch] + md),
                        Voice::Reverse => {
                            let mut y = 0.0;
                            for g in line.grains.iter_mut() {
                                let ph = g.p / g.len;
                                let win = 1.0 - (2.0 * ph - 1.0).abs();
                                y += win * Self::read(buf, mask, self.w, 2.0 * g.p + 2.0);
                                g.p += 1.0;
                                if g.p >= g.len {
                                    g.p -= g.len;
                                    g.len = (self.d_cur * spread[ch]).max(4.0);
                                }
                            }
                            y
                        }
                        _ => {
                            let ya = Self::read(buf, mask, self.w, self.d_a * spread[ch] + md);
                            if self.xf_on {
                                let yb = Self::read(buf, mask, self.w, self.d_b * spread[ch] + md);
                                ya + (yb - ya) * sm
                            } else {
                                ya
                            }
                        }
                    };
                    let mut e = line.hp.tick(raw);
                    if lp_on {
                        e = line.lp.tick(e);
                    }
                    match v {
                        Voice::Tape => {
                            line.tone += tone_a * (e - line.tone);
                            e = line.tone;
                        }
                        Voice::Ambient => {
                            for ap in line.ap.iter_mut() {
                                e = ap.tick(e, ap_g);
                            }
                        }
                        _ => {}
                    }
                    echo[ch] = e;
                }
                // Write the lines.
                for ch in 0..chans {
                    let src = if stereo == 2 { 1 - ch } else { ch };
                    let back = echo[src] + cross * (echo[1 - src] - echo[src]);
                    let x = input[ch] * in_gain + fb * back;
                    let line = &mut self.lines[ch];
                    let mut y = if v == Voice::Tape {
                        soft(drv * x) / drv
                    } else {
                        ceiling(x, 0.89, 0.7)
                    };
                    if hiss_lvl > 0.0 {
                        let wn = line.noise.next();
                        line.hiss += self.hiss_a * (wn - line.hiss);
                        let gate = (line.env * 25.0).min(1.0);
                        y += (line.hiss + 0.3 * wn) * hiss_lvl * gate;
                    }
                    let ay = y.abs();
                    line.env += if ay > line.env { 0.5 } else { self.env_rel } * (ay - line.env);
                    if line.env < 1e-20 {
                        line.env = 0.0;
                    }
                    line.buf[self.w] = y;
                }
                self.w = (self.w + 1) & mask;
                let g = fade * duck;
                let mut wet = [echo[0] * g, echo[1] * g];
                if has_r && stereo == 0 {
                    wet[1] = wet[0];
                }
                peak = peak.max(wet[0].abs()).max(wet[1].abs());
                l[k] = wet[0];
                if has_r {
                    r[k] = wet[1];
                }
            }
            i = end;
        }
        self.wet_peak = peak;
    }
}

/// The mix law of the rig's delays and reverb pedals: both full at 50 %,
/// dry only at 0, wet only at 100. Returns (dry, wet) gains.
pub fn mix_gains(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0);
    ((2.0 * (1.0 - m)).min(1.0), (2.0 * m).min(1.0))
}
