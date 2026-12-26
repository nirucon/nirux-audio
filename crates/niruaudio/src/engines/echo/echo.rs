//! The echo machine.
//!
//! ```text
//! in -> stereo routing -> (+ feedback) -> drive saturation -> ceiling
//!    -> [+ hiss / bucket noise, gated by the loop] -> freeze blend -> tape
//! tape -> read head(s) (gliding, wow & flutter / crossfading / reverse grains)
//!      -> [BBD: clock sample and hold, anti-alias filters]
//!      -> low cut, high cut (+ tape darkening), diffusion -> echo
//! echo -> feedback (crossed for ping-pong) and -> ducking -> mix -> output
//! ```
//!
//! Everything runs per sample without allocation; filters and modulation
//! are updated per 32-sample slice.
use super::filter::Biquad;
use super::params::*;
use crate::dsp::{db_to_gain, time_coef, Noise, Ramp, Shape};

const SLICE: usize = 32;
const AP_LEN: usize = 8192;
/// Diffusion allpass lengths (ms); the right channel's are a little longer.
const AP_MS: [f32; 4] = [4.7, 9.3, 15.1, 23.9];
/// How long a mode, stereo or head change fades the echoes out and in.
const SWITCH_MS: f32 = 8.0;
/// The Digital mode's crossfade when the time changes.
const XFADE_MS: f32 = 50.0;
/// The Wide mode's right channel runs this much longer.
const WIDE: f32 = 1.06;
/// Buckets in the simulated BBD line (sets its clock for a delay time).
const BBD_STAGES: f32 = 4096.0;

/// A soft clipper with slope 1 at zero, limited to +-1.
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// A limiter for the loop: linear below `knee * c`, then a soft knee that
/// never passes `c`.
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
struct Allpass {
    buf: Box<[f32]>,
    pos: usize,
    len: usize,
}

impl Allpass {
    fn new() -> Self {
        Allpass {
            buf: vec![0.0; AP_LEN].into_boxed_slice(),
            pos: 0,
            len: 1,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let d = self.buf[(self.pos + AP_LEN - self.len) & (AP_LEN - 1)];
        let v = x - g * d;
        self.buf[self.pos] = v;
        self.pos = (self.pos + 1) & (AP_LEN - 1);
        g * v + d
    }
}

/// One reverse grain: reads backwards through the last `2 * len` samples.
#[derive(Clone, Copy)]
struct Grain {
    p: f32,
    len: f32,
}

struct Chan {
    buf: Box<[f32]>,
    lc: Biquad,
    hc: Biquad,
    tone: f32,
    bbd_pre: Biquad,
    bbd_post: [Biquad; 2],
    held: f32,
    clock: f32,
    ap: [Allpass; 4],
    noise: Noise,
    hiss: f32,
    /// Loop level follower that gates the hiss (silence stays silent).
    env: f32,
    grains: [Grain; 2],
}

impl Chan {
    fn new(len: usize, seed: u32) -> Self {
        Chan {
            buf: vec![0.0; len].into_boxed_slice(),
            lc: Biquad::default(),
            hc: Biquad::default(),
            tone: 0.0,
            bbd_pre: Biquad::default(),
            bbd_post: [Biquad::default(); 2],
            held: 0.0,
            clock: 0.0,
            ap: [
                Allpass::new(),
                Allpass::new(),
                Allpass::new(),
                Allpass::new(),
            ],
            noise: Noise::new(seed),
            hiss: 0.0,
            env: 0.0,
            grains: [Grain { p: 0.0, len: 1.0 }; 2],
        }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        for b in [&mut self.lc, &mut self.hc, &mut self.bbd_pre] {
            b.reset();
        }
        for b in self.bbd_post.iter_mut() {
            b.reset();
        }
        for a in self.ap.iter_mut() {
            a.buf.fill(0.0);
        }
        self.tone = 0.0;
        self.held = 0.0;
        self.clock = 0.0;
        self.hiss = 0.0;
        self.env = 0.0;
    }
}

/// The settings that change the structure of the loop; they switch with a
/// short fade of the echoes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Structure {
    mode: usize,
    stereo: usize,
    heads: usize,
}

/// The filter settings of a slice, to redesign only on change.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Design {
    mode: usize,
    lc: f32,
    hc: f32,
    bbd: f32,
}

pub struct Echo {
    sr: f32,
    mask: usize,
    ch: Box<[Chan; 2]>,
    wpos: usize,
    active: Structure,
    fade: f32,
    fade_step: f32,
    /// The current (gliding) delay in samples.
    d_cur: f32,
    // Digital crossfade.
    d_a: f32,
    d_b: f32,
    xf: f32,
    xf_on: bool,
    glide_a: f32,
    // Smoothed settings.
    feedback: Ramp,
    drive: Ramp,
    mix: Ramp,
    out: Ramp,
    duck: Ramp,
    diffuse: Ramp,
    freeze: Ramp,
    wow: Ramp,
    lc_s: f32,
    hc_s: f32,
    design: Option<Design>,
    tone_a: f32,
    // Modulation, interpolated across a slice.
    ph_wow: f32,
    ph_flut: f32,
    drift: f32,
    drift_noise: Noise,
    mod_prev: [[f32; 2]; 2],
    mod_next: [[f32; 2]; 2],
    /// Samples left in the current control slice. Slices run on the
    /// sample clock, not per host block, so the sound does not depend on
    /// the block size (a render and playback are the same).
    slice_left: usize,
    // Ducking.
    duck_env: f32,
    duck_att: f32,
    duck_rel: f32,
    env_rel: f32,
    hiss_a: f32,
    primed: bool,
    /// Honest tail in samples for the last settings.
    pub tail: u32,
    /// The peak of the echoes in the last block (for the display).
    pub wet_peak: f32,
    /// Delay in milliseconds right now (follows the glide).
    pub now_ms: f32,
    /// The longest free (and reversed) time and the longest synced time.
    max_ms: f32,
    sync_max_ms: f32,
    /// What the line has room for.
    cap_ms: f32,
}

impl Echo {
    pub fn new(sr: f32) -> Self {
        Self::make(sr, MAX_MS, SYNC_MAX_MS)
    }

    /// An echo with room for free, reversed and synced times up to
    /// `max_ms` (the line is sized once, here). It plays `new`'s limits
    /// until `set_limits` raises them, and the same sound as `new` for any
    /// time `new` allows.
    pub fn with_max(sr: f32, max_ms: f32) -> Self {
        let mut e = Self::make(sr, max_ms.max(MAX_MS), max_ms.max(SYNC_MAX_MS));
        e.cap_ms = e.max_ms;
        e.max_ms = MAX_MS;
        e.sync_max_ms = SYNC_MAX_MS;
        e
    }

    /// The longest free (and reversed) time and synced time from now on,
    /// within what the line was made for.
    pub fn set_limits(&mut self, max_ms: f32, sync_max_ms: f32) {
        self.max_ms = max_ms.clamp(MIN_MS, self.cap_ms);
        self.sync_max_ms = sync_max_ms.clamp(MIN_MS, self.cap_ms);
    }

    fn make(sr: f32, max_ms: f32, sync_max_ms: f32) -> Self {
        let sr = sr.max(8000.0);
        // Room for 2 x 2 s (reverse grains) plus Wide and modulation; a
        // longer echo for twice its reversed time, Wide and modulation.
        let secs = if max_ms <= MAX_MS && sync_max_ms <= SYNC_MAX_MS {
            4.4
        } else {
            (2.0 * max_ms.max(sync_max_ms) * 0.001 * WIDE + 0.3).max(4.4)
        };
        let len = ((sr * secs) as usize).next_power_of_two();
        let mut e = Echo {
            sr,
            mask: len - 1,
            ch: Box::new([Chan::new(len, 0x1357_9bdf), Chan::new(len, 0x2468_ace1)]),
            wpos: 0,
            active: Structure {
                mode: MODE_TAPE,
                stereo: ST_STEREO,
                heads: 6,
            },
            fade: 1.0,
            fade_step: 1.0 / (SWITCH_MS * 0.001 * sr),
            d_cur: 0.35 * sr,
            d_a: 0.35 * sr,
            d_b: 0.35 * sr,
            xf: 0.0,
            xf_on: false,
            glide_a: time_coef(sr, 160.0),
            feedback: Ramp::new(0.4),
            drive: Ramp::new(1.0),
            mix: Ramp::new(0.35),
            out: Ramp::new(1.0),
            duck: Ramp::new(0.0),
            diffuse: Ramp::new(0.0),
            freeze: Ramp::new(0.0),
            wow: Ramp::new(0.0),
            lc_s: 80.0,
            hc_s: 5500.0,
            design: None,
            tone_a: 1.0,
            ph_wow: 0.0,
            ph_flut: 0.0,
            drift: 0.0,
            drift_noise: Noise::new(77),
            mod_prev: [[0.0; 2]; 2],
            mod_next: [[0.0; 2]; 2],
            slice_left: 0,
            duck_env: 0.0,
            duck_att: time_coef(sr, 2.0),
            duck_rel: time_coef(sr, 300.0),
            env_rel: time_coef(sr, 250.0),
            hiss_a: 1.0 - (-std::f32::consts::TAU * 6500.0 / sr).exp(),
            primed: false,
            tail: 0,
            wet_peak: 0.0,
            now_ms: 350.0,
            max_ms,
            sync_max_ms,
            cap_ms: max_ms.max(sync_max_ms),
        };
        let ramp = (sr * 0.02) as u32;
        for r in [
            &mut e.feedback,
            &mut e.drive,
            &mut e.mix,
            &mut e.out,
            &mut e.duck,
            &mut e.diffuse,
            &mut e.wow,
        ] {
            r.set_len(ramp);
        }
        e.freeze.set_len((sr * 0.03) as u32);
        for (c, ch) in e.ch.iter_mut().enumerate() {
            let k = if c == 0 { 1.0 } else { 1.09 };
            for (a, ms) in ch.ap.iter_mut().zip(AP_MS) {
                a.len = ((ms * k * 0.001 * sr) as usize).clamp(1, AP_LEN - 1);
            }
        }
        e
    }

    pub fn reset(&mut self) {
        for c in self.ch.iter_mut() {
            c.clear();
        }
        self.slice_left = 0;
        self.wpos = 0;
        self.duck_env = 0.0;
        self.design = None;
        self.xf_on = false;
        self.xf = 0.0;
        self.primed = false;
    }

    /// Jump straight to the settings (first block after creation or reset).
    fn prime(&mut self, values: &[f32], s: Structure, target: f32) {
        self.d_cur = target;
        self.d_a = target;
        self.d_b = target;
        self.fade = 1.0;
        self.enter(s, target);
        self.feedback.reset(values[FEEDBACK] / 100.0);
        self.drive
            .reset(db_to_gain(-6.0 + 24.0 * values[DRIVE] / 100.0));
        self.mix.reset(values[MIX] / 100.0);
        self.out.reset(db_to_gain(values[OUTPUT]));
        self.duck.reset(values[DUCKING] / 100.0);
        self.diffuse.reset(values[DIFFUSION] / 100.0);
        self.freeze
            .reset(if values[FREEZE] >= 0.5 { 1.0 } else { 0.0 });
        self.wow.reset(values[WOW] / 100.0);
        self.lc_s = values[LOW_CUT].clamp(20.0, 1000.0);
        self.hc_s = (values[HIGH_CUT] * (1.0 - 0.72 * values[AGE] / 100.0)).clamp(300.0, 18000.0);
        self.primed = true;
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

    fn enter(&mut self, s: Structure, target: f32) {
        // The echoes are faded out here. Filters that sat idle in the old
        // mode start from rest, not from what they held when last used.
        let (was, now) = (self.active.mode == MODE_BBD, s.mode == MODE_BBD);
        if was != now {
            for ch in self.ch.iter_mut() {
                if now {
                    ch.bbd_pre.reset();
                    for b in ch.bbd_post.iter_mut() {
                        b.reset();
                    }
                    ch.held = 0.0;
                    ch.clock = 0.0;
                } else {
                    ch.hc.reset();
                }
            }
        }
        let tape = |m: usize| m == MODE_TAPE || m == MODE_MULTI;
        if tape(s.mode) && !tape(self.active.mode) {
            for ch in self.ch.iter_mut() {
                ch.tone = 0.0;
            }
        }
        if s.mode == MODE_DIGITAL {
            self.d_a = self.d_cur;
            self.xf_on = false;
        }
        if s.mode == MODE_REVERSE {
            for (c, ch) in self.ch.iter_mut().enumerate() {
                let len = target
                    * if c == 1 && s.stereo == ST_WIDE {
                        WIDE
                    } else {
                        1.0
                    };
                ch.grains = [Grain { p: 0.0, len }, Grain { p: 0.5 * len, len }];
            }
        }
        self.active = s;
    }

    /// Modulation at the end of a slice: (relative, absolute samples) per channel.
    fn modulation(&mut self, mode: usize, stereo: usize, wow: f32, age: f32) -> [[f32; 2]; 2] {
        let dt = SLICE as f32 / self.sr;
        let (fw, ff) = match mode {
            MODE_BBD => (0.75, 0.0),
            MODE_DIGITAL => (0.5, 0.0),
            _ => (0.45 + 0.1 * self.drift, 6.3),
        };
        self.ph_wow = (self.ph_wow + fw * dt).fract();
        self.ph_flut = (self.ph_flut + ff * dt).fract();
        self.drift += 0.01 * (self.drift_noise.next() - self.drift);
        let off = match stereo {
            ST_STEREO => 0.23,
            ST_WIDE => 0.5,
            _ => 0.0,
        };
        let tau = std::f32::consts::TAU;
        let mut m = [[0.0f32; 2]; 2];
        for (c, mc) in m.iter_mut().enumerate() {
            let o = off * c as f32;
            let sw = (tau * (self.ph_wow + o)).sin();
            let sf = (tau * (self.ph_flut + o * 0.7)).sin();
            *mc = match mode {
                MODE_TAPE | MODE_MULTI => [
                    wow * (0.0032 * sw + 0.0009 * (1.0 + 1.5 * age) * sf + 0.004 * self.drift),
                    wow * 0.0003 * self.sr * sw,
                ],
                MODE_BBD => [0.0, wow * 0.0035 * self.sr * sw],
                MODE_DIGITAL => [0.0, wow * 0.002 * self.sr * sw],
                _ => [0.0, 0.0],
            };
        }
        m
    }

    fn configure(&mut self, d: Design) {
        if self.design == Some(d) {
            return;
        }
        let sr = self.sr;
        let mode = d.mode;
        let fclk = d.bbd;
        self.tone_a = 1.0 - (-std::f32::consts::TAU * (d.hc * 1.6).min(0.45 * sr) / sr).exp();
        for ch in self.ch.iter_mut() {
            ch.lc.design(Shape::HighPass, sr, d.lc, 0.6, 0.0);
            ch.hc.design(Shape::LowPass, sr, d.hc, 0.62, 0.0);
            if mode == MODE_BBD {
                let post = (fclk * 0.42).min(d.hc);
                ch.bbd_pre.design(Shape::LowPass, sr, fclk * 0.5, 0.6, 0.0);
                ch.bbd_post[0].design(Shape::LowPass, sr, post, 0.54, 0.0);
                ch.bbd_post[1].design(Shape::LowPass, sr, post * 1.1, 1.3, 0.0);
            }
        }
        self.design = Some(d);
    }

    /// Process a stereo block in place. `bpm` is the host tempo.
    pub fn process(&mut self, values: &[f32], bpm: f64, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let sr = self.sr;
        let want = Structure {
            mode: (values[MODE] as usize).min(MODE_REVERSE),
            stereo: (values[STEREO] as usize).min(ST_WIDE),
            heads: (values[HEADS] as usize).min(HEAD_MASK.len() - 1),
        };
        let ms = time_ms_within(values, bpm, self.max_ms, self.sync_max_ms);
        let target = (ms * 0.001 * sr).max(2.0);
        let fb = values[FEEDBACK] / 100.0;
        let drive = values[DRIVE] / 100.0;
        let age = values[AGE] / 100.0;
        let frozen = values[FREEZE] >= 0.5;
        if !self.primed {
            self.prime(values, want, target);
        }
        self.feedback.set(fb);
        self.drive.set(db_to_gain(-6.0 + 24.0 * drive));
        self.mix.set(values[MIX] / 100.0);
        self.out.set(db_to_gain(values[OUTPUT]));
        self.duck.set(values[DUCKING] / 100.0);
        self.diffuse.set(values[DIFFUSION] / 100.0);
        self.freeze.set(if frozen { 1.0 } else { 0.0 });
        self.wow.set(values[WOW] / 100.0);
        // Filter targets glide per slice (no zipper).
        let lc_t = values[LOW_CUT].clamp(20.0, 1000.0);
        let hc_t = (values[HIGH_CUT] * (1.0 - 0.72 * age)).clamp(300.0, 18000.0);
        let k_slice = 1.0 - (-(SLICE as f32) / (0.03 * sr)).exp();
        let mut peak = 0.0f32;
        let mask = self.mask;
        let mut i = 0;
        while i < n {
            let fresh = self.slice_left == 0;
            if fresh {
                self.slice_left = SLICE;
            }
            let into = SLICE - self.slice_left;
            let end = (i + self.slice_left).min(n);
            self.slice_left -= end - i;
            // Structure changes: fade the echoes out, switch, fade in.
            let s = self.active;
            let mode = s.mode;
            let tape_like = mode == MODE_TAPE || mode == MODE_MULTI;
            if fresh {
                self.lc_s += k_slice * (lc_t - self.lc_s);
                self.hc_s += k_slice * (hc_t - self.hc_s);
            }
            let fclk = if mode == MODE_BBD {
                (BBD_STAGES * 0.5 * sr / self.d_cur.max(2.0)).clamp(400.0, sr)
            } else {
                0.0
            };
            let q = |v: f32| (v.ln() * 200.0).round();
            if fresh {
                self.configure(Design {
                    mode,
                    lc: (q(self.lc_s) / 200.0).exp(),
                    hc: (q(self.hc_s) / 200.0).exp(),
                    bbd: if fclk > 0.0 {
                        (q(fclk) / 200.0).exp()
                    } else {
                        0.0
                    },
                });
            }
            if fresh {
                let wow = self.wow.value() * (1.0 - self.freeze.value());
                let m = self.modulation(mode, s.stereo, wow, age);
                self.mod_prev = self.mod_next;
                self.mod_next = m;
            }
            let (m_start, m_end) = (self.mod_prev, self.mod_next);
            let heads = HEAD_MASK[s.heads];
            let nheads = heads.iter().filter(|h| **h).count().max(1) as f32;
            let (out_scale, fb_scale) = if mode == MODE_MULTI {
                (1.0 / nheads.sqrt(), 1.0 / nheads.sqrt())
            } else {
                (1.0, 1.0)
            };
            let longest = if mode == MODE_MULTI {
                HEAD_POS[(0..3).rev().find(|&h| heads[h]).unwrap_or(2)]
            } else {
                1.0
            };
            let spread = [1.0, if s.stereo == ST_WIDE { WIDE } else { 1.0 }];
            let tone_a = self.tone_a;
            let clock_step = if fclk > 0.0 { fclk / sr } else { 1.0 };
            // Hiss: tape hiss with Age, bucket noise in BBD (always a little).
            let hiss_lvl = match mode {
                MODE_TAPE | MODE_MULTI => age * db_to_gain(-56.0),
                MODE_BBD => (0.3 + age) * db_to_gain(-54.0),
                _ => 0.0,
            };
            let (ceil_c, ceil_knee, drive_k, asym) = match mode {
                MODE_TAPE | MODE_MULTI => (1.1, 0.0, 1.0, 0.12f32),
                MODE_BBD => (0.9, 0.3, 1.3, 0.0),
                MODE_DIGITAL => (1.4, 0.7, 0.5, 0.0),
                _ => (1.2, 0.6, 0.6, 0.0),
            };
            let asym_off = soft(asym);
            let asym_slope = (soft(asym + 1e-3) - soft(asym - 1e-3)) / 2e-3;
            let xf_step = 1.0 / (XFADE_MS * 0.001 * sr);
            let ap_g = 0.62;
            for k in i..end {
                let t = (into + k - i + 1) as f32 / SLICE as f32;
                // Structure fade.
                if want != self.active || self.fade < 1.0 {
                    if want != self.active {
                        self.fade -= self.fade_step;
                        if self.fade <= 0.0 {
                            self.fade = 0.0;
                            self.enter(want, target);
                        }
                    } else {
                        self.fade = (self.fade + self.fade_step).min(1.0);
                    }
                }
                let sfade = self.fade;
                // Delay time: glide (tape, BBD), crossfade (digital) or jump.
                match mode {
                    MODE_DIGITAL => {
                        if !self.xf_on && (target - self.d_a).abs() > 0.5 {
                            self.d_b = target;
                            self.xf_on = true;
                            self.xf = 0.0;
                        }
                        if self.xf_on {
                            self.xf += xf_step;
                            if self.xf >= 1.0 {
                                self.d_a = self.d_b;
                                self.xf_on = false;
                                self.xf = 0.0;
                            }
                        }
                        let sm = self.xf * self.xf * (3.0 - 2.0 * self.xf);
                        self.d_cur =
                            self.d_a + (self.d_b - self.d_a) * if self.xf_on { sm } else { 0.0 };
                    }
                    MODE_REVERSE => self.d_cur = target,
                    _ => {
                        let step = (self.glide_a * (target - self.d_cur)).clamp(-0.6, 0.6);
                        self.d_cur += step;
                    }
                }
                let fbg = self.feedback.next();
                let g = self.drive.next() * drive_k;
                let mx = self.mix.next();
                let og = self.out.next();
                let dk = self.duck.next();
                let dm = self.diffuse.next();
                let fz = self.freeze.next();
                let _ = self.wow.next();
                let w = self.wpos;
                let dry = [l[k], r[k]];
                // Ducking follows the input.
                let lvl = dry[0].abs().max(dry[1].abs());
                let a = if lvl > self.duck_env {
                    self.duck_att
                } else {
                    self.duck_rel
                };
                self.duck_env += a * (lvl - self.duck_env);
                let duck_g = 1.0 / (1.0 + dk * 24.0 * self.duck_env);
                let mono = 0.5 * (dry[0] + dry[1]);
                let input = match s.stereo {
                    ST_MONO => [mono, mono],
                    ST_PINGPONG => [mono, 0.0],
                    _ => dry,
                };
                // Read the heads.
                let mut echo = [0.0f32; 2];
                let mut main = [0.0f32; 2];
                for c in 0..2 {
                    let mf = m_start[c][0] + (m_end[c][0] - m_start[c][0]) * t;
                    let ma = m_start[c][1] + (m_end[c][1] - m_start[c][1]) * t;
                    let dc = self.d_cur * spread[c];
                    let ch = &mut self.ch[c];
                    let buf = &ch.buf[..];
                    let (raw, raw_main) = match mode {
                        MODE_MULTI => {
                            let mut sum = 0.0;
                            for (on, pos) in heads.iter().zip(HEAD_POS) {
                                if *on {
                                    sum += Self::read(buf, mask, w, pos * dc * (1.0 + mf) + ma);
                                }
                            }
                            (
                                sum * out_scale,
                                Self::read(buf, mask, w, longest * dc * (1.0 + mf) + ma),
                            )
                        }
                        MODE_DIGITAL => {
                            let ya = Self::read(buf, mask, w, self.d_a * spread[c] + ma);
                            let y = if self.xf_on {
                                let yb = Self::read(buf, mask, w, self.d_b * spread[c] + ma);
                                let sm = self.xf * self.xf * (3.0 - 2.0 * self.xf);
                                ya + (yb - ya) * sm
                            } else {
                                ya
                            };
                            (y, y)
                        }
                        MODE_REVERSE => {
                            let mut y = 0.0;
                            for gr in ch.grains.iter_mut() {
                                let ph = gr.p / gr.len;
                                let win = 1.0 - (2.0 * ph - 1.0).abs();
                                y += win * Self::read(buf, mask, w, 2.0 * gr.p + 2.0);
                                gr.p += 1.0;
                                if gr.p >= gr.len {
                                    gr.p -= gr.len;
                                    gr.len = dc.max(4.0);
                                }
                            }
                            (y, Self::read(buf, mask, w, dc))
                        }
                        _ => {
                            let y = Self::read(buf, mask, w, dc * (1.0 + mf) + ma);
                            (y, y)
                        }
                    };
                    // The playback chain.
                    let mut v = raw;
                    if mode == MODE_BBD {
                        let pre = ch.bbd_pre.tick(v);
                        ch.clock += clock_step;
                        if ch.clock >= 1.0 {
                            ch.clock -= ch.clock.floor();
                            ch.held = pre;
                        }
                        let a = ch.bbd_post[0].tick(ch.held);
                        v = ch.bbd_post[1].tick(a);
                    } else {
                        v = ch.hc.tick(v);
                    }
                    if tape_like {
                        ch.tone += tone_a * (v - ch.tone);
                        v = ch.tone;
                    }
                    v = ch.lc.tick(v);
                    // The allpasses always run, so turning Diffusion up
                    // never replays an old buffer or starts from cold.
                    let mut d = v;
                    for ap in ch.ap.iter_mut() {
                        d = ap.tick(d, ap_g);
                    }
                    v += dm * (d - v);
                    echo[c] = v;
                    main[c] = raw_main;
                }
                // Write the tape.
                for c in 0..2 {
                    let src = if s.stereo == ST_PINGPONG { 1 - c } else { c };
                    let x = input[c] + fbg * fb_scale * sfade * echo[src];
                    let mut y = if asym > 0.0 {
                        (soft(g * x + asym) - asym_off) / (g * asym_slope)
                    } else {
                        soft(g * x) / g
                    };
                    y = ceiling(y, ceil_c, ceil_knee);
                    let ch = &mut self.ch[c];
                    if hiss_lvl > 0.0 {
                        let wn = ch.noise.next();
                        ch.hiss += self.hiss_a * (wn - ch.hiss);
                        let gate = (ch.env * 25.0).min(1.0);
                        y += (ch.hiss + 0.3 * wn) * hiss_lvl * gate;
                    }
                    let ay = y.abs();
                    ch.env += if ay > ch.env { 0.5 } else { self.env_rel } * (ay - ch.env);
                    if ch.env < 1e-20 {
                        ch.env = 0.0;
                    }
                    let held = if s.stereo == ST_PINGPONG {
                        main[1 - c]
                    } else {
                        main[c]
                    };
                    let wv = y + (held - y) * fz;
                    ch.buf[w] = wv;
                }
                self.wpos = (w + 1) & mask;
                let mut wet = [echo[0] * sfade, echo[1] * sfade];
                if s.stereo == ST_MONO {
                    wet[1] = wet[0];
                }
                let dg = (2.0 * (1.0 - mx)).min(1.0);
                let wg = (2.0 * mx).min(1.0) * duck_g;
                peak = peak.max(wet[0].abs()).max(wet[1].abs());
                l[k] = (dry[0] * dg + wet[0] * wg) * og;
                r[k] = (dry[1] * dg + wet[1] * wg) * og;
            }
            i = end;
        }
        self.wet_peak = peak;
        self.now_ms = self.d_cur / sr * 1000.0;
        // Tail: until the repeats fall 80 dB below, forever when they do not.
        let reverse = if self.active.mode == MODE_REVERSE {
            2.0
        } else {
            1.0
        };
        let d = self.d_cur.max(target) * WIDE * reverse;
        let diff = values[DIFFUSION] / 100.0 * 0.3 * sr;
        self.tail = if frozen || fb >= 0.999 {
            u32::MAX
        } else {
            let repeats = if fb > 0.001 {
                (-9.2 / fb.ln()).min(400.0)
            } else {
                1.0
            };
            (d * (repeats + 1.0) + diff + 0.3 * sr).min(u32::MAX as f32 / 2.0) as u32
        };
    }
}
