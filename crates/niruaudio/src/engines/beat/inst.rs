//! The building blocks of a synthesised drum hit (moved here from
//! NIRUBEAT, which keeps its voice recipes; PULSE has its own in
//! `pulse`).
//!
//! Every hit is an `Inst`: a small set of building blocks a recipe
//! switches on and tunes at the trigger:
//!
//! - a body: a sine with an exponential pitch sweep, an optional second
//!   partial, gentle saturation;
//! - a click: a burst of filtered noise for the beater or stick;
//! - a noise layer: filtered noise with attack, decay, a gate and a
//!   sweeping filter;
//! - a modal bank: up to twelve decaying resonators in rotation form,
//!   struck at the start and driven by a noise exciter that can swell,
//!   with pitch glide and wobble;
//! - six band-limited square oscillators at inharmonic ratios;
//! - a burst train and random events (chain links, bones, grains,
//!   rattles, rolls) that re-tune and strike the modal bank;
//! - a post filter, a crackle layer, amplitude motion, a crush, a
//!   distortion, a sub and a short room;
//! - sample playback when the voice has a user sample.
#![allow(clippy::too_many_arguments)]
use crate::dsp::Noise;
use std::f32::consts::{PI, TAU};

pub const MAXM: usize = 12;
/// Control rate for filter sweeps and pitch glides.
pub const TICK: u32 = 16;
/// Instances per voice (a new hit lets the last ring or fades it).
pub const POLY: usize = 3;

/// Per-sample multiplier that falls 60 dB in `t` seconds.
#[inline]
pub fn k60(t: f32, sr: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else {
        (-6.907_755 / (t * sr)).exp()
    }
}

/// Per-sample coefficient of a one-pole glide with time constant `t` s.
#[inline]
pub fn kglide(t: f32, sr: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else {
        (-1.0 / (t * sr)).exp()
    }
}

/// sin(2 pi ph) for a phase in cycles (0..1): a ninth-order polynomial
/// on the folded quarter wave, error below 4e-6.
#[inline]
pub fn fsin(ph: f32) -> f32 {
    let mut t = ph - 0.5;
    if t > 0.25 {
        t = 0.5 - t;
    } else if t < -0.25 {
        t = -0.5 - t;
    }
    let x = TAU * t;
    let x2 = x * x;
    -(x * (1.0
        + x2 * (-1.0 / 6.0 + x2 * (1.0 / 120.0 + x2 * (-1.0 / 5040.0 + x2 * (1.0 / 362_880.0))))))
}

/// A smooth saturation, exactly 1 at |x| = 3.
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// A topology-preserving state variable filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    pub k: f32,
    pub a1: f32,
    pub a2: f32,
    pub a3: f32,
    pub ic1: f32,
    pub ic2: f32,
}

impl Svf {
    pub fn set(&mut self, sr: f32, f: f32, q: f32) {
        let f = f.clamp(10.0, sr * 0.45);
        let g = (PI * f / sr).tan();
        self.k = 1.0 / q.max(0.05);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    pub fn clear(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
    /// Low, band and high pass outputs.
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - self.k * v1 - v2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FMode {
    #[default]
    Low,
    Band,
    High,
}

/// A filter stage with a mode.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filt {
    pub svf: Svf,
    pub mode: FMode,
    pub on: bool,
}

impl Filt {
    pub fn set(&mut self, sr: f32, mode: FMode, f: f32, q: f32) {
        self.svf.set(sr, f, q);
        self.svf.clear();
        self.mode = mode;
        self.on = true;
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        if !self.on {
            return x;
        }
        let (l, b, h) = self.svf.tick(x);
        match self.mode {
            FMode::Low => l,
            FMode::Band => b,
            FMode::High => h,
        }
    }
}

/// A decaying resonator in rotation form (exact pitch in f32).
#[derive(Clone, Copy, Debug, Default)]
pub struct Mode {
    pub re: f32,
    pub im: f32,
    pub c: f32,
    pub s: f32,
    /// Radians per sample, before glide.
    pub w: f32,
    /// Per-sample radius.
    pub r: f32,
    /// Noise exciter gain (normalised by the decay).
    pub drive: f32,
}

impl Mode {
    pub fn tune(&mut self, w: f32) {
        let w = w.clamp(0.0, 3.0);
        self.c = self.r * w.cos();
        self.s = self.r * w.sin();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Events {
    #[default]
    None,
    /// Chain links: bright clinks on the modal bank.
    Chain,
    /// Bones: dry wooden clacks.
    Bones,
    /// Shaker grains (noise only).
    Grains,
    /// Antler and bone rattles: clacks in shaken bursts.
    Rattle,
    /// A roll of soft mallet strokes on the modal bank (no re-tuning).
    Roll,
}

/// One hit of a voice.
#[derive(Clone)]
pub struct Inst {
    pub active: bool,
    pub age: u32,
    /// Never ends before this many samples (swells, bursts).
    pub life_min: u32,
    /// Velocity and accent gain.
    pub gain: f32,
    /// Choke fade (1 = none).
    pub fade: f32,
    pub fade_k: f32,
    pub peak: f32,
    pub peak_n: u32,
    pub rng: Noise,
    pub sr: f32,
    pub tick: u32,
    pub ctl: u32,
    // Body.
    pub body: f32,
    pub body_k: f32,
    pub ph: f32,
    pub f: f32,
    pub f_end: f32,
    pub f_k: f32,
    pub sat: f32,
    pub sat_norm: f32,
    pub b2: f32,
    pub b2_k: f32,
    pub b2_ratio: f32,
    pub ph2: f32,
    // Click.
    pub click: f32,
    pub click_k: f32,
    pub click_f: Filt,
    // Noise layer.
    pub noise: f32,
    pub noise_k: f32,
    pub noise_att: u32,
    pub noise_f: Filt,
    pub noise_f2: Filt,
    pub noise_fq: f32,
    pub noise_sweep: f32,
    pub noise_sweep_end: f32,
    pub noise_sweep_k: f32,
    /// Noise follows the body's motion (snare wires on a frame drum).
    pub buzz: f32,
    // Gate on the whole hit.
    pub gate_hold: u32,
    pub gate: f32,
    pub gate_k: f32,
    // Modal bank.
    pub nm: usize,
    pub modes: [Mode; MAXM],
    pub ex: f32,
    pub ex_peak: f32,
    pub ex_att: u32,
    pub ex_k: f32,
    pub ex_f: Filt,
    pub glide: f32,
    pub glide_end: f32,
    pub glide_k: f32,
    pub wob: f32,
    pub wob_k: f32,
    pub wob_ph: f32,
    pub wob_inc: f32,
    // Squares.
    pub nsq: usize,
    pub sq_ph: [f32; 6],
    pub sq_inc: [f32; 6],
    pub ring: bool,
    pub sq_mix: f32,
    pub sq_noise: f32,
    pub sq_f1: Filt,
    pub sq_f2: Filt,
    pub sq: f32,
    pub sq_k: f32,
    // Claps.
    pub bursts: u32,
    pub burst_gap: u32,
    pub burst_t: u32,
    pub burst: f32,
    pub burst_k: f32,
    pub tail_level: f32,
    // Events.
    pub events: Events,
    pub ev_rate: f32,
    pub ev_rate_k: f32,
    pub ev_att: u32,
    pub ev_next: usize,
    pub ev_lo: f32,
    pub ev_hi: f32,
    pub ev_t60: f32,
    pub grain: f32,
    pub grain_k: f32,
    pub grain_lvl: f32,
    // Sample.
    pub smp: bool,
    pub pos: f64,
    pub rate: f64,
    pub smp_env: f32,
    pub smp_k: f32,
    /// The part of the sample slice this hit plays (`smp_lo..smp_hi`);
    /// equal (the default): the whole slice. A round robin layer.
    pub smp_lo: usize,
    pub smp_hi: usize,
    /// Output trim of the voice type.
    pub trim: f32,
    // Add-on blocks (all off for the 0.3.0 types).
    /// A filter on the whole hit (lofi types).
    pub post_f: Filt,
    /// Vinyl crackle: level, its decay, the chance of a pop per sample,
    /// the current pop and its decay, and a colour filter.
    pub crk: f32,
    pub crk_k: f32,
    pub crk_rate: f32,
    pub crk_x: f32,
    pub crk_xk: f32,
    pub crk_f: Filt,
    /// Amplitude motion: bit 0 on the noise layer, bit 1 on the exciter.
    pub am_on: u8,
    pub am_depth: f32,
    pub am_inc: f32,
    pub am_ph: f32,
    pub am_rand: f32,
    pub am_tgt: f32,
    pub am_v: f32,
    pub am_rk: f32,
    pub am_p: f32,
    pub am: f32,
    /// Rattle bursts: phase increment of the shake (cycles per sample).
    pub shake_inc: f32,
    pub shake_ph: f32,
    /// Sample-and-hold crush: hold length (samples), counter, value.
    pub crush_n: u32,
    pub crush_c: u32,
    pub crush_y: f32,
    /// Distortion of the whole hit (0.6 types): drive (0 = off), bias for
    /// the even harmonics, and what keeps the peak and the centre.
    pub dist_g: f32,
    pub dist_bias: f32,
    pub dist_dc: f32,
    pub dist_norm: f32,
    /// The modal bank and the click bypass the distortion (a clang that
    /// stays clear over a clipped body).
    pub clean_top: bool,
    // 0.7 blocks (fat layered types; all off for every older type).
    /// A sub layer: a second sine with its own pitch fall and attack.
    pub sub: f32,
    pub sub_k: f32,
    pub sub_ph: f32,
    pub sub_f: f32,
    pub sub_f_end: f32,
    pub sub_fk: f32,
    pub sub_att: u32,
    /// A room layer: filtered noise with an attack and a long decay (the
    /// room or hall of a natural drum), moved by the amplitude motion
    /// (bit 2).
    pub rm: f32,
    pub rm_k: f32,
    pub rm_att: u32,
    pub rm_f: Filt,
    pub rm_f2: Filt,
    /// An attack on the squares (a swelling cymbal), in samples.
    pub sq_att: u32,
    /// Delayed strikes on parts of the modal bank (an ensemble of drums
    /// played a few ms apart): when, how hard, which modes.
    pub nst: usize,
    pub st_next: usize,
    pub st_at: [u32; 4],
    pub st_amp: [f32; 4],
    pub st_lo: [u8; 4],
    pub st_hi: [u8; 4],
    /// Each mode's strike gain, and the click and noise a strike brings.
    pub st_gain: [f32; MAXM],
    pub st_click: f32,
    pub st_noise: f32,
}

/// Hat oscillator frequencies (Hz): inharmonic, after the classic
/// six-oscillator metal circuit.
pub const HAT_HZ: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

/// Band-limited step correction (PolyBLEP).
#[inline]
pub fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

#[inline]
pub fn square(ph: f32, dt: f32) -> f32 {
    let naive = if ph < 0.5 { 1.0 } else { -1.0 };
    let mut p2 = ph + 0.5;
    if p2 >= 1.0 {
        p2 -= 1.0;
    }
    naive + blep(ph, dt) - blep(p2, dt)
}

impl Inst {
    pub fn new(sr: f32, seed: u32) -> Self {
        Inst {
            active: false,
            age: 0,
            life_min: 0,
            gain: 0.0,
            fade: 1.0,
            fade_k: 1.0,
            peak: 0.0,
            peak_n: 0,
            rng: Noise::new(seed),
            sr,
            tick: 0,
            ctl: 0,
            body: 0.0,
            body_k: 0.0,
            ph: 0.0,
            f: 0.0,
            f_end: 0.0,
            f_k: 0.0,
            sat: 0.0,
            sat_norm: 1.0,
            b2: 0.0,
            b2_k: 0.0,
            b2_ratio: 1.0,
            ph2: 0.0,
            click: 0.0,
            click_k: 0.0,
            click_f: Filt::default(),
            noise: 0.0,
            noise_k: 0.0,
            noise_att: 0,
            noise_f: Filt::default(),
            noise_f2: Filt::default(),
            noise_fq: 0.7,
            noise_sweep: 0.0,
            noise_sweep_end: 0.0,
            noise_sweep_k: 0.0,
            buzz: 0.0,
            gate_hold: u32::MAX,
            gate: 1.0,
            gate_k: 1.0,
            nm: 0,
            modes: [Mode::default(); MAXM],
            ex: 0.0,
            ex_peak: 0.0,
            ex_att: 0,
            ex_k: 0.0,
            ex_f: Filt::default(),
            glide: 1.0,
            glide_end: 1.0,
            glide_k: 0.0,
            wob: 0.0,
            wob_k: 0.0,
            wob_ph: 0.0,
            wob_inc: 0.0,
            nsq: 0,
            sq_ph: [0.0; 6],
            sq_inc: [0.0; 6],
            ring: false,
            sq_mix: 0.0,
            sq_noise: 0.0,
            sq_f1: Filt::default(),
            sq_f2: Filt::default(),
            sq: 0.0,
            sq_k: 0.0,
            bursts: 0,
            burst_gap: 0,
            burst_t: 0,
            burst: 0.0,
            burst_k: 0.0,
            tail_level: 0.0,
            events: Events::None,
            ev_rate: 0.0,
            ev_rate_k: 0.0,
            ev_att: 0,
            ev_next: 0,
            ev_lo: 0.0,
            ev_hi: 0.0,
            ev_t60: 0.0,
            grain: 0.0,
            grain_k: 0.0,
            grain_lvl: 0.0,
            smp: false,
            pos: 0.0,
            rate: 1.0,
            smp_env: 1.0,
            smp_k: 1.0,
            smp_lo: 0,
            smp_hi: 0,
            trim: 0.5,
            post_f: Filt::default(),
            crk: 0.0,
            crk_k: 0.0,
            crk_rate: 0.0,
            crk_x: 0.0,
            crk_xk: 0.0,
            crk_f: Filt::default(),
            am_on: 0,
            am_depth: 0.0,
            am_inc: 0.0,
            am_ph: 0.0,
            am_rand: 0.0,
            am_tgt: 0.0,
            am_v: 0.0,
            am_rk: 0.0,
            am_p: 0.0,
            am: 1.0,
            shake_inc: 0.0,
            shake_ph: 0.0,
            crush_n: 0,
            crush_c: 0,
            crush_y: 0.0,
            dist_g: 0.0,
            dist_bias: 0.0,
            dist_dc: 0.0,
            dist_norm: 1.0,
            clean_top: false,
            sub: 0.0,
            sub_k: 0.0,
            sub_ph: 0.0,
            sub_f: 0.0,
            sub_f_end: 0.0,
            sub_fk: 0.0,
            sub_att: 0,
            rm: 0.0,
            rm_k: 0.0,
            rm_att: 0,
            rm_f: Filt::default(),
            rm_f2: Filt::default(),
            sq_att: 0,
            nst: 0,
            st_next: 0,
            st_at: [0; 4],
            st_amp: [0.0; 4],
            st_lo: [0; 4],
            st_hi: [0; 4],
            st_gain: [0.0; MAXM],
            st_click: 0.0,
            st_noise: 0.0,
        }
    }

    /// Start a choke fade over `ms`.
    pub fn choke(&mut self, ms: f32) {
        if self.active {
            let k = k60(ms * 0.001, self.sr);
            self.fade_k = self.fade_k.min(k);
        }
    }

    /// Bend a sounding hit by `ratio` (a pitch bend, since 0.28 for
    /// NIRUPULSE): the body, the sub, the modes, the squares, the events'
    /// range and a sample's rate move together. Called only by players
    /// that bend; nothing else changes.
    pub fn retune(&mut self, ratio: f32) {
        if ratio.is_nan() || ratio <= 0.0 || (ratio - 1.0).abs() < 1e-7 {
            return;
        }
        self.f *= ratio;
        self.f_end *= ratio;
        self.sub_f *= ratio;
        self.sub_f_end *= ratio;
        let g = self.glide;
        for m in self.modes[..self.nm].iter_mut() {
            m.w = (m.w * ratio).min(3.0);
            let w = m.w * g;
            m.tune(w);
        }
        for inc in self.sq_inc.iter_mut() {
            *inc = (*inc * ratio).min(0.45);
        }
        self.ev_lo *= ratio;
        self.ev_hi *= ratio;
        self.rate *= ratio as f64;
    }

    /// The level the hit is fading at (for stealing the quietest).
    pub fn loudness(&self) -> f32 {
        self.peak.max(self.body) * self.fade
    }

    pub fn add_mode(&mut self, hz: f32, gain: f32, t60: f32, drive: f32) {
        if self.nm >= MAXM {
            return;
        }
        let sr = self.sr;
        let hz = hz.min(sr * 0.45);
        let r = k60(t60.max(0.005), sr);
        let mut m = Mode {
            re: gain,
            im: 0.0,
            w: TAU * hz / sr,
            r,
            drive: drive * (1.0 - r * r).max(1e-9).sqrt(),
            ..Default::default()
        };
        m.tune(m.w);
        self.modes[self.nm] = m;
        self.nm += 1;
    }

    pub fn set_click(&mut self, level: f32, t60: f32, mode: FMode, hz: f32, q: f32) {
        self.click = level;
        self.click_k = k60(t60, self.sr);
        self.click_f.set(self.sr, mode, hz, q);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_noise(&mut self, level: f32, att_ms: f32, t60: f32, mode: FMode, hz: f32, q: f32) {
        self.noise = level;
        self.noise_att = (att_ms * 0.001 * self.sr) as u32;
        self.noise_k = k60(t60, self.sr);
        self.noise_f.set(self.sr, mode, hz, q);
        self.noise_fq = q;
        self.noise_sweep = 0.0;
    }

    pub fn set_body(&mut self, hz: f32, sweep: f32, tau: f32, t60: f32, level: f32) {
        let sr = self.sr;
        self.f_end = hz / sr;
        self.f = hz * sweep / sr;
        self.f_k = kglide(tau, sr);
        self.body = level;
        self.body_k = k60(t60, sr);
        self.ph = 0.0;
    }

    pub fn set_ex(&mut self, att: f32, t60: f32, mode: FMode, hz: f32, q: f32) {
        self.ex_att = (att * self.sr) as u32;
        self.ex_k = k60(t60, self.sr);
        self.ex = if self.ex_att == 0 { 1.0 } else { 0.0 };
        self.ex_peak = 1.0;
        self.ex_f.set(self.sr, mode, hz, q);
    }

    /// Amplitude motion on the noise layer (`on` bit 0) and the exciter
    /// (bit 1): a swirl of `depth` at `hz`, and a random motion of `rand`
    /// that picks a new target about `rand_hz` times a second, smoothed
    /// over `tau` seconds.
    pub fn set_am(&mut self, on: u8, depth: f32, hz: f32, rand: f32, rand_hz: f32, tau: f32) {
        let cr = self.sr / TICK as f32;
        self.am_on = on;
        self.am_depth = depth;
        self.am_inc = hz / cr;
        self.am_rand = rand;
        self.am_p = rand_hz / cr;
        self.am_rk = 1.0 - kglide(tau, cr);
        self.am = 1.0;
    }

    /// Vinyl crackle: `rate` pops a second, fading over `t60` s, through
    /// a high pass at `hz`.
    pub fn set_crackle(&mut self, level: f32, rate: f32, t60: f32, hz: f32) {
        self.crk = level;
        self.crk_rate = rate / self.sr;
        self.crk_k = k60(t60, self.sr);
        self.crk_xk = k60(0.0015, self.sr);
        self.crk_f.set(self.sr, FMode::High, hz, 0.7);
    }

    /// Distortion of the whole hit: `g` the drive (harder hits drive it
    /// more), `bias` the asymmetry. A hit of level 1 stays at 1.
    pub fn set_dist(&mut self, g: f32, bias: f32, hard: f32) {
        let g = g * (0.7 + 0.6 * hard);
        self.dist_g = g;
        self.dist_bias = bias;
        self.dist_dc = soft(bias);
        self.dist_norm = 1.0 / (soft(g + bias) - self.dist_dc).max(1e-3);
    }

    /// A sub layer at `hz`, starting at `from` times it and falling with
    /// time constant `tau`, rising over `att` s and ringing for `t60` s.
    pub fn set_sub(&mut self, hz: f32, from: f32, tau: f32, att: f32, t60: f32, level: f32) {
        let sr = self.sr;
        self.sub = level;
        self.sub_k = k60(t60, sr);
        self.sub_f_end = hz / sr;
        self.sub_f = hz * from / sr;
        self.sub_fk = kglide(tau, sr);
        self.sub_att = (att * sr) as u32;
        self.sub_ph = 0.0;
    }

    /// A room layer: noise through `f1` (and `f2` when given), rising over
    /// `att` s, ringing for `t60` s.
    #[allow(clippy::too_many_arguments)]
    pub fn set_room(
        &mut self,
        level: f32,
        att: f32,
        t60: f32,
        mode: FMode,
        hz: f32,
        q: f32,
        f2: Option<(FMode, f32)>,
    ) {
        let sr = self.sr;
        self.rm = level;
        self.rm_att = (att * sr) as u32;
        self.rm_k = k60(t60, sr);
        self.rm_f.set(sr, mode, hz, q);
        if let Some((m2, h2)) = f2 {
            self.rm_f2.set(sr, m2, h2, 0.7);
        }
    }

    /// A delayed strike `ms` after the hit on modes `lo..hi`.
    pub fn add_strike(&mut self, ms: f32, amp: f32, lo: usize, hi: usize) {
        if self.nst >= self.st_at.len() {
            return;
        }
        let k = self.nst;
        self.st_at[k] = (ms * 0.001 * self.sr) as u32;
        self.st_amp[k] = amp;
        self.st_lo[k] = lo as u8;
        self.st_hi[k] = hi as u8;
        self.nst += 1;
    }

    /// The next delayed strike: its modes ring again, with its click and
    /// noise.
    pub fn strike(&mut self) {
        let k = self.st_next;
        self.st_next += 1;
        let a = self.st_amp[k];
        let hi = (self.st_hi[k] as usize).min(self.nm);
        for i in self.st_lo[k] as usize..hi {
            self.modes[i].re += a * self.st_gain[i];
        }
        if self.st_click > 0.0 {
            self.click = self.click.max(a * self.st_click);
        }
        if self.st_noise > 0.0 {
            self.noise = self.noise.max(a * self.st_noise);
        }
    }

    /// Control-rate updates (filter sweeps, pitch glides, wobble).
    pub fn control(&mut self) {
        let sr = self.sr;
        if self.noise_sweep > 0.0 {
            self.noise_sweep = self.noise_sweep_end
                + (self.noise_sweep - self.noise_sweep_end) * self.noise_sweep_k;
            self.noise_f.svf.set(sr, self.noise_sweep, self.noise_fq);
        }
        let gliding = (self.glide - self.glide_end).abs() > 2e-4;
        if gliding {
            self.glide = self.glide_end + (self.glide - self.glide_end) * self.glide_k;
        }
        let wobbling = self.wob > 1e-5;
        if wobbling {
            self.wob *= self.wob_k;
            self.wob_ph = (self.wob_ph + self.wob_inc) % TAU;
        }
        if self.am_on != 0 {
            self.am_ph += self.am_inc;
            if self.am_ph >= 1.0 {
                self.am_ph -= 1.0;
            }
            if 0.5 + 0.5 * self.rng.next() < self.am_p {
                self.am_tgt = self.rng.next();
            }
            self.am_v += (self.am_tgt - self.am_v) * self.am_rk;
            let swirl = 0.5 - 0.5 * fsin((self.am_ph + 0.25).fract());
            let rand = 1.0 - self.am_rand * (0.5 + 0.5 * self.am_v);
            self.am = ((1.0 - self.am_depth * swirl) * rand).max(0.0);
        }
        self.ctl = self.ctl.wrapping_add(1);
        if (gliding || wobbling) && self.ctl % 4 == 0 {
            let g = self.glide * (1.0 + self.wob * self.wob_ph.sin());
            for m in self.modes[..self.nm].iter_mut() {
                m.tune(m.w * g);
            }
        }
    }

    /// An event (a chain link, a bone) strikes three modes, re-tuned.
    pub fn event(&mut self, strength: f32) {
        self.grain = self.grain.max(strength * self.grain_lvl);
        if self.events == Events::Grains {
            return;
        }
        if self.events == Events::Roll {
            // A soft stroke adds to every mode at a random phase.
            let a = if self.age == 0 { 0.4 } else { 1.0 } * strength;
            for i in 0..self.nm {
                let g = a * 0.25 / (1.0 + 0.25 * i as f32);
                let (c, s) = (self.rng.next(), self.rng.next());
                let m = &mut self.modes[i];
                m.re += g * c;
                m.im += g * s;
            }
            return;
        }
        let sr = self.sr;
        for _ in 0..3 {
            let u = 0.5 + 0.5 * self.rng.next();
            let hz = self.ev_lo * (self.ev_hi / self.ev_lo).powf(u);
            let amp = strength * (0.3 + 0.7 * (0.5 + 0.5 * self.rng.next()));
            let t60 = self.ev_t60 * (0.7 + 0.6 * (0.5 + 0.5 * self.rng.next()));
            let r = k60(t60, sr);
            let i = self.ev_next % MAXM;
            self.ev_next += 1;
            if self.nm < MAXM {
                self.nm = (i + 1).max(self.nm);
            }
            let m = &mut self.modes[i];
            m.r = r;
            m.w = TAU * hz.min(sr * 0.45) / sr;
            m.re += amp * 0.35;
            m.drive = 0.0;
            let w = m.w;
            m.tune(w);
        }
    }

    /// Add `out.len()` samples of this hit to `out`. `sample` is the
    /// voice's sample (when the hit plays it).
    pub fn render(&mut self, out: &mut [f32], sample: &[f32]) {
        if !self.active {
            return;
        }
        let sample = if self.smp_hi > self.smp_lo {
            &sample[self.smp_lo.min(sample.len())..self.smp_hi.min(sample.len())]
        } else {
            sample
        };
        let g_all = self.gain * self.trim;
        for o in out.iter_mut() {
            if self.tick == 0 {
                self.control();
                self.tick = TICK;
            }
            self.tick -= 1;
            if self.st_next < self.nst && self.age >= self.st_at[self.st_next] {
                self.strike();
            }
            let mut y = 0.0f32;
            if self.smp {
                let i = self.pos as usize;
                if i + 1 >= sample.len() {
                    self.active = false;
                    break;
                }
                let fr = (self.pos - i as f64) as f32;
                let a = if i > 0 { sample[i - 1] } else { sample[i] };
                let b = sample[i];
                let c = sample[i + 1];
                let d = if i + 2 < sample.len() {
                    sample[i + 2]
                } else {
                    c
                };
                // Cubic Hermite.
                let c1 = 0.5 * (c - a);
                let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
                let c3 = 0.5 * (d - a) + 1.5 * (b - c);
                y = ((c3 * fr + c2) * fr + c1) * fr + b;
                y *= self.smp_env;
                self.smp_env *= self.smp_k;
                self.pos += self.rate;
            }
            // Body.
            let mut body = 0.0;
            if self.body > 1e-6 {
                let s = fsin(self.ph);
                body = if self.sat > 0.0 {
                    soft(s * (1.0 + 2.5 * self.sat)) * self.sat_norm
                } else {
                    s
                } * self.body;
                self.ph += self.f;
                if self.ph >= 1.0 {
                    self.ph -= 1.0;
                }
                self.f = self.f_end + (self.f - self.f_end) * self.f_k;
                self.body *= self.body_k;
                if self.b2 > 1e-6 {
                    body += fsin(self.ph2) * self.b2;
                    self.ph2 += self.f * self.b2_ratio;
                    if self.ph2 >= 1.0 {
                        self.ph2 -= 1.0;
                    }
                    self.b2 *= self.b2_k;
                }
                y += body;
            }
            // The sub layer (0.7 types).
            if self.sub > 1e-6 {
                let mut a = self.sub;
                if self.sub_att > 0 && self.age < self.sub_att {
                    a *= self.age as f32 / self.sub_att as f32;
                }
                y += fsin(self.sub_ph) * a;
                self.sub_ph += self.sub_f;
                if self.sub_ph >= 1.0 {
                    self.sub_ph -= 1.0;
                }
                self.sub_f = self.sub_f_end + (self.sub_f - self.sub_f_end) * self.sub_fk;
                self.sub *= self.sub_k;
            }
            // Click.
            let mut top = 0.0;
            if self.click > 1e-6 {
                let n = self.rng.next();
                let c = self.click_f.tick(n) * self.click;
                if self.clean_top {
                    top += c;
                } else {
                    y += c;
                }
                self.click *= self.click_k;
            }
            // Noise layer (and clap bursts).
            if self.bursts > 0 || self.noise > 1e-6 || self.burst > 1e-6 {
                let mut env = self.noise;
                if self.bursts > 0 {
                    if self.burst_t == 0 {
                        self.burst = 0.8 + 0.2 * (0.5 + 0.5 * self.rng.next());
                        self.bursts -= 1;
                        self.burst_t = self.burst_gap;
                        if self.bursts == 0 {
                            self.noise = self.tail_level;
                        }
                    }
                    self.burst_t -= 1;
                }
                env += self.burst;
                self.burst *= self.burst_k;
                if self.noise_att > 0 && self.age < self.noise_att {
                    env *= self.age as f32 / self.noise_att as f32;
                } else {
                    self.noise *= self.noise_k;
                }
                let mut n = self.rng.next();
                if self.buzz > 0.0 {
                    n *= (body.abs() * self.buzz).min(1.0);
                }
                let x = self.noise_f2.tick(self.noise_f.tick(n));
                let am = if self.am_on & 1 != 0 { self.am } else { 1.0 };
                y += x * env * am;
            }
            // The room layer (0.7 types).
            if self.rm > 1e-6 {
                let mut env = self.rm;
                if self.rm_att > 0 && self.age < self.rm_att {
                    env *= self.age as f32 / self.rm_att as f32;
                } else {
                    self.rm *= self.rm_k;
                }
                let x = self.rm_f2.tick(self.rm_f.tick(self.rng.next()));
                let am = if self.am_on & 4 != 0 { self.am } else { 1.0 };
                y += x * env * am;
            }
            // Modal bank and its exciter.
            if self.nm > 0 {
                let mut drive = 0.0;
                if self.ex_peak > 0.0 {
                    if self.age < self.ex_att {
                        let t = self.age as f32 / self.ex_att as f32;
                        self.ex = t * t;
                    } else {
                        self.ex *= self.ex_k;
                    }
                    let am = if self.am_on & 2 != 0 { self.am } else { 1.0 };
                    drive = self.ex_f.tick(self.rng.next()) * self.ex * am;
                    if self.ex < 1e-5 && self.age > self.ex_att {
                        self.ex_peak = 0.0;
                    }
                }
                let mut sum = 0.0;
                for m in self.modes[..self.nm].iter_mut() {
                    let re = m.c * m.re - m.s * m.im + drive * m.drive;
                    let im = m.s * m.re + m.c * m.im;
                    m.re = re;
                    m.im = im;
                    sum += im;
                }
                if self.clean_top {
                    top += sum;
                } else {
                    y += sum;
                }
            }
            // Events.
            if self.events != Events::None {
                let mut rate = self.ev_rate;
                if self.ev_att > 0 && self.age < self.ev_att {
                    rate *= self.age as f32 / self.ev_att as f32;
                } else {
                    self.ev_rate *= self.ev_rate_k;
                }
                if self.events == Events::Rattle {
                    // Shaken: the clacks come in bursts.
                    self.shake_ph += self.shake_inc;
                    if self.shake_ph >= 1.0 {
                        self.shake_ph -= 1.0;
                    }
                    let sh = fsin(self.shake_ph).max(0.0);
                    rate *= 2.5 * sh * sh;
                }
                let u = 0.5 + 0.5 * self.rng.next();
                if self.age == 0 || u < rate {
                    let strength = if self.age == 0 {
                        1.0
                    } else {
                        (rate / self.ev_rate.max(1e-9)).min(1.0) * 0.8
                    };
                    self.event(strength);
                }
                if self.grain > 1e-6 {
                    let x = self.noise_f2.tick(self.noise_f.tick(self.rng.next()));
                    let lvl = if self.events == Events::Grains {
                        1.0
                    } else {
                        0.5
                    };
                    y += x * lvl * self.grain;
                    self.grain *= self.grain_k;
                }
            }
            // Squares (hats).
            if self.nsq > 0 && self.sq > 1e-6 {
                let mut m = 0.0;
                if self.ring {
                    for p in 0..3 {
                        let a = square(self.sq_ph[2 * p], self.sq_inc[2 * p]);
                        let b = square(self.sq_ph[2 * p + 1], self.sq_inc[2 * p + 1]);
                        m += a * b;
                    }
                    m *= 0.5;
                } else {
                    for i in 0..6 {
                        m += square(self.sq_ph[i], self.sq_inc[i]);
                    }
                    m *= 0.25;
                }
                for i in 0..6 {
                    self.sq_ph[i] += self.sq_inc[i];
                    if self.sq_ph[i] >= 1.0 {
                        self.sq_ph[i] -= 1.0;
                    }
                }
                let x = m * self.sq_mix + self.rng.next() * self.sq_noise;
                let x = self.sq_f2.tick(self.sq_f1.tick(x));
                if self.sq_att > 0 && self.age < self.sq_att {
                    // A swell: the squares rise before they decay.
                    let t = self.age as f32 / self.sq_att as f32;
                    y += x * self.sq * 2.0 * t * t;
                } else {
                    y += x * self.sq * 2.0;
                    self.sq *= self.sq_k;
                }
            }
            // Add-on blocks: crush, post filter, crackle.
            if self.crush_n > 1 {
                if self.crush_c == 0 {
                    self.crush_y = y;
                    self.crush_c = self.crush_n;
                }
                self.crush_c -= 1;
                y = self.crush_y;
            }
            if self.dist_g > 0.0 {
                y = (soft(y * self.dist_g + self.dist_bias) - self.dist_dc) * self.dist_norm;
            }
            y += top;
            if self.post_f.on {
                y = self.post_f.tick(y);
            }
            if self.crk > 1e-6 {
                if 0.5 + 0.5 * self.rng.next() < self.crk_rate {
                    let a = self.rng.next();
                    // Most pops are small, a few are loud.
                    self.crk_x = a * a * a * 3.0;
                }
                let hiss = self.rng.next() * 0.015;
                y += self.crk_f.tick(self.crk_x + hiss) * self.crk;
                self.crk_x *= self.crk_xk;
                self.crk *= self.crk_k;
            }
            // Gate.
            if self.age >= self.gate_hold {
                self.gate *= self.gate_k;
            }
            y *= self.gate * self.fade * g_all;
            self.fade *= self.fade_k;
            *o += y;
            self.age = self.age.wrapping_add(1);
            // The end: quiet for a while after the shortest life.
            let a = y.abs();
            if a > self.peak {
                self.peak = a;
            }
            self.peak_n += 1;
            if self.peak_n >= 256 {
                let done = (self.peak < 2e-6 && self.age > self.life_min)
                    || self.fade < 1e-4
                    || self.gate < 1e-4
                    || self.age > (self.sr * 40.0) as u32;
                if done {
                    self.active = false;
                    break;
                }
                self.peak = 0.0;
                self.peak_n = 0;
            }
        }
    }
}
