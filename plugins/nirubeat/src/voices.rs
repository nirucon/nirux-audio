//! The twelve drum voices, synthesised from scratch.
//!
//! Every hit is an `Inst`: a small set of building blocks that each voice
//! type switches on and tunes at the trigger (`Inst::trigger`):
//!
//! - a body: a sine with an exponential pitch sweep (kicks, toms, drums),
//!   an optional second partial, gentle saturation;
//! - a click: a burst of filtered noise for the beater or stick;
//! - a noise layer: filtered noise with attack, decay, a gate and a
//!   sweeping filter (snares, claps, whips, rumble, buzz);
//! - a modal bank: up to twelve decaying resonators in rotation form,
//!   struck at the start and driven by a noise exciter that can swell
//!   (metal, bells, gongs, membranes), with pitch glide and wobble;
//! - six band-limited square oscillators at inharmonic ratios, plain or
//!   ring modulated (hats);
//! - a burst train (hand claps) and random events (chain links, bones,
//!   shaker grains) that re-tune and strike the modal bank;
//! - sample playback when the voice has a user sample.
use crate::params::*;
use niruaudio::dsp::Noise;
use std::f32::consts::{PI, TAU};

pub const MAXM: usize = 12;
/// Control rate for filter sweeps and pitch glides.
const TICK: u32 = 16;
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
fn kglide(t: f32, sr: f32) -> f32 {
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
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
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
struct Filt {
    svf: Svf,
    mode: FMode,
    on: bool,
}

impl Filt {
    fn set(&mut self, sr: f32, mode: FMode, f: f32, q: f32) {
        self.svf.set(sr, f, q);
        self.svf.clear();
        self.mode = mode;
        self.on = true;
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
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
struct Mode {
    re: f32,
    im: f32,
    c: f32,
    s: f32,
    /// Radians per sample, before glide.
    w: f32,
    /// Per-sample radius.
    r: f32,
    /// Noise exciter gain (normalised by the decay).
    drive: f32,
}

impl Mode {
    fn tune(&mut self, w: f32) {
        let w = w.clamp(0.0, 3.0);
        self.c = self.r * w.cos();
        self.s = self.r * w.sin();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Events {
    #[default]
    None,
    /// Chain links: bright clinks on the modal bank.
    Chain,
    /// Bones: dry wooden clacks.
    Bones,
    /// Shaker grains (noise only).
    Grains,
}

/// One hit of a voice.
#[derive(Clone)]
pub struct Inst {
    pub active: bool,
    pub age: u32,
    /// Never ends before this many samples (swells, bursts).
    life_min: u32,
    /// Velocity and accent gain.
    gain: f32,
    /// Choke fade (1 = none).
    fade: f32,
    fade_k: f32,
    peak: f32,
    peak_n: u32,
    rng: Noise,
    sr: f32,
    tick: u32,
    ctl: u32,
    // Body.
    body: f32,
    body_k: f32,
    ph: f32,
    f: f32,
    f_end: f32,
    f_k: f32,
    sat: f32,
    sat_norm: f32,
    b2: f32,
    b2_k: f32,
    b2_ratio: f32,
    ph2: f32,
    // Click.
    click: f32,
    click_k: f32,
    click_f: Filt,
    // Noise layer.
    noise: f32,
    noise_k: f32,
    noise_att: u32,
    noise_f: Filt,
    noise_f2: Filt,
    noise_fq: f32,
    noise_sweep: f32,
    noise_sweep_end: f32,
    noise_sweep_k: f32,
    /// Noise follows the body's motion (snare wires on a frame drum).
    buzz: f32,
    // Gate on the whole hit.
    gate_hold: u32,
    gate: f32,
    gate_k: f32,
    // Modal bank.
    nm: usize,
    modes: [Mode; MAXM],
    ex: f32,
    ex_peak: f32,
    ex_att: u32,
    ex_k: f32,
    ex_f: Filt,
    glide: f32,
    glide_end: f32,
    glide_k: f32,
    wob: f32,
    wob_k: f32,
    wob_ph: f32,
    wob_inc: f32,
    // Squares.
    nsq: usize,
    sq_ph: [f32; 6],
    sq_inc: [f32; 6],
    ring: bool,
    sq_mix: f32,
    sq_noise: f32,
    sq_f1: Filt,
    sq_f2: Filt,
    sq: f32,
    sq_k: f32,
    // Claps.
    bursts: u32,
    burst_gap: u32,
    burst_t: u32,
    burst: f32,
    burst_k: f32,
    tail_level: f32,
    // Events.
    events: Events,
    ev_rate: f32,
    ev_rate_k: f32,
    ev_att: u32,
    ev_next: usize,
    ev_lo: f32,
    ev_hi: f32,
    ev_t60: f32,
    grain: f32,
    grain_k: f32,
    grain_lvl: f32,
    // Sample.
    smp: bool,
    pos: f64,
    rate: f64,
    smp_env: f32,
    smp_k: f32,
    /// Output trim of the voice type.
    trim: f32,
}

/// What a trigger needs to know.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub voice: usize,
    pub kind: usize,
    pub tune: f32,
    /// 0..100.
    pub decay: f32,
    /// 0..1.
    pub snap: f32,
    /// Velocity and accent gain.
    pub gain: f32,
    /// 0..1: how hard the hit is (brighter).
    pub hard: f32,
    pub seed: u32,
    pub sample: bool,
}

/// The decay knob as a factor on each voice's natural decay (1/4 to 4).
pub fn decay_scale(d: f32) -> f32 {
    2f32.powf((d - 50.0) / 25.0)
}

/// Output trims by voice and type, measured so each type peaks near
/// -6 dBFS at full velocity and the knobs at noon.
const TRIM: [[f32; 3]; VOICES] = [
    [0.483, 0.472, 0.479],
    [0.247, 0.262, 0.365],
    [0.339, 0.354, 0.302],
    [0.819, 0.417, 0.231],
    [0.426, 0.262, 0.374],
    [0.421, 0.256, 0.379],
    [0.346, 0.285, 0.265],
    [0.566, 0.385, 0.229],
    [0.493, 0.372, 0.279],
    [0.21, 0.277, 0.728],
    [0.403, 0.468, 0.804],
    [0.09, 0.239, 0.281],
];

/// Hat oscillator frequencies (Hz): inharmonic, after the classic
/// six-oscillator metal circuit.
const HAT_HZ: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

/// Band-limited step correction (PolyBLEP).
#[inline]
fn blep(t: f32, dt: f32) -> f32 {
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
fn square(ph: f32, dt: f32) -> f32 {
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
            trim: 0.5,
        }
    }

    /// Start a choke fade over `ms`.
    pub fn choke(&mut self, ms: f32) {
        if self.active {
            let k = k60(ms * 0.001, self.sr);
            self.fade_k = self.fade_k.min(k);
        }
    }

    /// The level the hit is fading at (for stealing the quietest).
    pub fn loudness(&self) -> f32 {
        self.peak.max(self.body) * self.fade
    }

    fn add_mode(&mut self, hz: f32, gain: f32, t60: f32, drive: f32) {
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

    fn set_click(&mut self, level: f32, t60: f32, mode: FMode, hz: f32, q: f32) {
        self.click = level;
        self.click_k = k60(t60, self.sr);
        self.click_f.set(self.sr, mode, hz, q);
    }

    #[allow(clippy::too_many_arguments)]
    fn set_noise(&mut self, level: f32, att_ms: f32, t60: f32, mode: FMode, hz: f32, q: f32) {
        self.noise = level;
        self.noise_att = (att_ms * 0.001 * self.sr) as u32;
        self.noise_k = k60(t60, self.sr);
        self.noise_f.set(self.sr, mode, hz, q);
        self.noise_fq = q;
        self.noise_sweep = 0.0;
    }

    fn set_body(&mut self, hz: f32, sweep: f32, tau: f32, t60: f32, level: f32) {
        let sr = self.sr;
        self.f_end = hz / sr;
        self.f = hz * sweep / sr;
        self.f_k = kglide(tau, sr);
        self.body = level;
        self.body_k = k60(t60, sr);
        self.ph = 0.0;
    }

    fn set_ex(&mut self, att: f32, t60: f32, mode: FMode, hz: f32, q: f32) {
        self.ex_att = (att * self.sr) as u32;
        self.ex_k = k60(t60, self.sr);
        self.ex = if self.ex_att == 0 { 1.0 } else { 0.0 };
        self.ex_peak = 1.0;
        self.ex_f.set(self.sr, mode, hz, q);
    }

    /// Start a hit (a voice type with its knobs, or the voice's sample).
    pub fn trigger(&mut self, h: &Hit, sample_rate_ratio: f64) {
        let seed = self.rng.next().to_bits() ^ h.seed;
        let sr = self.sr;
        *self = Inst::new(sr, seed | 1);
        self.active = true;
        self.gain = h.gain;
        let tr = 2f32.powf(h.tune / 12.0);
        let dk = decay_scale(h.decay);
        let s = h.snap.clamp(0.0, 1.0);
        let hard = h.hard.clamp(0.0, 1.0);
        let kind = h.kind.min(2);
        self.trim = TRIM[h.voice % VOICES][kind];
        self.life_min = (0.03 * sr) as u32;
        if h.sample {
            self.smp = true;
            self.pos = 0.0;
            self.rate = tr as f64 * sample_rate_ratio;
            self.smp_k = if h.decay >= 50.0 {
                1.0
            } else {
                k60(0.02 * 2f32.powf(h.decay / 8.0), sr)
            };
            self.trim = 1.0;
            return;
        }
        let ms = |x: f32| x * 0.001;
        match (h.voice, kind) {
            // ---------------------------------------------------- Kick
            (KICK, 0) => {
                self.set_body(47.0 * tr, 5.0, ms(28.0), 1.1 * dk, 1.0);
                self.sat = 0.25;
                self.set_click(
                    0.5 * s * (0.6 + 0.4 * hard),
                    ms(6.0),
                    FMode::High,
                    3500.0,
                    0.7,
                );
            }
            (KICK, 1) => {
                self.set_body(55.0 * tr, 7.5, ms(11.0), 0.45 * dk, 1.0);
                self.ph = 0.12;
                self.sat = 0.85;
                self.set_click(
                    0.8 * s * (0.6 + 0.4 * hard),
                    ms(10.0),
                    FMode::Band,
                    2200.0,
                    1.0,
                );
            }
            (KICK, _) => {
                self.set_body(42.0 * tr, 2.2, ms(22.0), 0.55 * dk, 1.0);
                self.sat = 0.1;
                self.b2 = 0.18;
                self.b2_ratio = 2.1;
                self.b2_k = k60(0.12 * dk, sr);
                self.set_click(0.7 * s, ms(15.0), FMode::Low, 900.0, 0.7);
            }
            // ------------------------------------------------ War drum
            (WAR, 0) => {
                let f0 = 68.0 * tr;
                self.set_body(f0, 1.35, ms(70.0), 1.6 * dk, 1.0);
                self.sat = 0.2;
                let ratios = [1.59, 2.14, 2.30, 2.65, 2.92, 3.16];
                let gains = [0.35, 0.25, 0.2, 0.15, 0.1, 0.08];
                let t = [0.9, 0.7, 0.6, 0.5, 0.4, 0.35];
                for k in 0..6 {
                    self.add_mode(f0 * ratios[k], gains[k], t[k] * dk, 0.0);
                }
                self.set_click(
                    0.6 * (0.3 + 0.7 * s),
                    ms(25.0),
                    FMode::Low,
                    500.0 + 3000.0 * s * (0.5 + 0.5 * hard),
                    0.7,
                );
            }
            (WAR, 1) => {
                let f0 = 98.0 * tr;
                self.set_body(f0, 1.08, ms(40.0), 2.4 * dk, 0.8);
                let ratios = [1.504, 1.742, 2.0, 2.245, 2.494];
                let gains = [0.5, 0.25, 0.3, 0.15, 0.12];
                let t = [2.0, 1.4, 1.5, 1.0, 0.8];
                for k in 0..5 {
                    self.add_mode(f0 * ratios[k], gains[k], t[k] * dk, 0.0);
                }
                self.set_click(
                    0.35 * (0.3 + 0.7 * s),
                    ms(12.0),
                    FMode::Low,
                    1200.0 * (0.5 + s) * (0.6 + 0.4 * hard),
                    0.7,
                );
            }
            (WAR, _) => {
                let f0 = 40.0 * tr;
                self.set_body(f0, 2.4, ms(120.0), 3.0 * dk, 1.0);
                self.sat = 0.6;
                self.add_mode(f0 * 1.51, 0.25, 1.2 * dk, 0.0);
                self.add_mode(f0 * 2.3, 0.15, 0.8 * dk, 0.0);
                self.set_noise(0.6 * s, 10.0, 1.8 * dk, FMode::Low, 180.0, 0.7);
                self.set_click(0.5, ms(15.0), FMode::Low, 600.0, 0.7);
            }
            // --------------------------------------------------- Snare
            (SNARE, 0) => {
                self.set_body(185.0 * tr, 1.4, ms(6.0), 0.22 * dk, 0.8);
                self.b2 = 0.4;
                self.b2_ratio = 1.78;
                self.b2_k = k60(0.15 * dk, sr);
                self.set_noise(
                    0.25 + 0.75 * s,
                    0.0,
                    0.32 * dk,
                    FMode::Band,
                    4200.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.6,
                );
                self.noise_f2.set(sr, FMode::High, 1200.0, 0.7);
                self.set_click(0.4, ms(4.0), FMode::High, 3000.0, 0.7);
            }
            (SNARE, 1) => {
                // The gated eighties snare: a dense burst held open, then shut.
                self.set_body(180.0 * tr, 1.5, ms(6.0), 0.5, 0.75);
                self.b2 = 0.35;
                self.b2_ratio = 1.8;
                self.b2_k = k60(0.3, sr);
                self.set_noise(
                    0.35 + 0.65 * s,
                    0.0,
                    1.2,
                    FMode::Band,
                    3000.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.45,
                );
                self.noise_f2.set(sr, FMode::High, 700.0, 0.7);
                self.gate_hold = (0.18 * dk * sr) as u32;
                self.gate_k = k60(ms(9.0), sr);
                self.set_click(0.35, ms(4.0), FMode::High, 2500.0, 0.7);
            }
            (SNARE, _) => {
                // A cold machine snare: two tones and bright noise.
                self.set_body(210.0 * tr, 1.25, ms(4.0), 0.16 * dk, 0.8);
                self.sat = 0.3;
                self.b2 = 0.45;
                self.b2_ratio = 1.47;
                self.b2_k = k60(0.12 * dk, sr);
                self.set_noise(
                    0.3 + 0.7 * s,
                    0.0,
                    0.2 * dk,
                    FMode::Band,
                    6500.0 * tr.sqrt(),
                    0.8,
                );
                self.noise_f2.set(sr, FMode::High, 1800.0, 0.7);
            }
            // ---------------------------------------------------- Clap
            (CLAP, 0) => {
                self.bursts = 4;
                self.burst_gap = (ms(6.0 + 10.0 * s) * sr) as u32;
                self.burst_t = 0;
                self.burst_k = k60(ms(14.0), sr);
                self.tail_level = 0.6;
                self.set_noise(0.0, 0.0, 0.25 * dk, FMode::Band, 1150.0 * tr, 1.6);
                self.noise_f2.set(sr, FMode::High, 600.0, 0.7);
                self.life_min = 5 * self.burst_gap + (0.02 * sr) as u32;
            }
            (CLAP, 1) => {
                // A whip: a crack and a falling swish.
                self.set_noise(1.0, 0.4, 0.07 * dk, FMode::Band, 7000.0 * tr, 1.2);
                self.noise_sweep = 7000.0 * tr;
                self.noise_sweep_end = 1200.0 * tr;
                self.noise_sweep_k = kglide(ms(14.0 + 30.0 * s) / TICK as f32, sr);
                self.set_click(0.9, ms(3.0), FMode::High, 3000.0, 0.7);
            }
            (CLAP, _) => {
                // A crack: wood or bone struck hard.
                let f = [1100.0, 2650.0, 4100.0, 5900.0];
                let g = [1.0, 0.6, 0.4, 0.25];
                let t = [0.07, 0.05, 0.04, 0.03];
                for k in 0..4 {
                    self.add_mode(f[k] * tr, g[k], t[k] * dk, 0.0);
                }
                self.set_click(0.4 + 0.6 * s, ms(5.0), FMode::High, 2000.0, 0.7);
            }
            // ---------------------------------------------------- Toms
            (TOM_LO | TOM_HI, k) => {
                let f0 = if h.voice == TOM_LO { 92.0 } else { 150.0 } * tr;
                match k {
                    0 => {
                        self.set_body(f0, 1.2 + 1.8 * s, ms(40.0), 0.7 * dk, 1.0);
                        self.sat = 0.2;
                        self.set_click(0.2, ms(5.0), FMode::Low, 3000.0, 0.7);
                    }
                    1 => {
                        self.set_body(f0, 1.15 + 0.4 * s, ms(30.0), 0.6 * dk, 1.0);
                        let r = [1.59, 2.14, 2.30, 2.65];
                        let g = [0.3, 0.22, 0.15, 0.1];
                        let t = [0.35, 0.3, 0.25, 0.2];
                        for i in 0..4 {
                            self.add_mode(f0 * r[i], g[i], t[i] * dk, 0.0);
                        }
                        self.set_click(
                            0.35 * (0.6 + 0.4 * hard),
                            ms(10.0),
                            FMode::Band,
                            2500.0,
                            0.8,
                        );
                    }
                    _ => {
                        let base = f0 * 2.4;
                        let r = [1.0, 2.03, 3.98];
                        let g = [1.0, 0.4, 0.15];
                        let t = [0.25, 0.12, 0.06];
                        for i in 0..3 {
                            self.add_mode(base * r[i], g[i], t[i] * dk, 0.0);
                        }
                        self.glide = 1.0 + 0.08 * s;
                        self.glide_end = 1.0;
                        self.glide_k = kglide(ms(25.0) / TICK as f32, sr);
                        self.set_click(0.5, ms(3.0), FMode::Band, 1500.0, 0.8);
                    }
                }
            }
            // ---------------------------------------------- Frame drum
            (FRAME, 1) => {
                let f0 = 82.0 * tr;
                self.set_body(f0, 1.1, ms(20.0), 0.25 * dk, 0.35);
                let r = [4.1, 5.3, 7.9, 9.6];
                let g = [0.5, 0.4, 0.3, 0.2];
                let t = [0.18, 0.15, 0.12, 0.1];
                for i in 0..4 {
                    self.add_mode(f0 * r[i], g[i], t[i] * dk, 0.0);
                }
                self.set_noise(
                    0.6 + 0.4 * s,
                    0.0,
                    0.025 * dk,
                    FMode::Band,
                    2200.0 * (0.8 + 0.4 * hard),
                    0.9,
                );
            }
            (FRAME, k) => {
                let f0 = 82.0 * tr;
                self.set_body(f0, 1.3, ms(50.0), 0.9 * dk, 1.0);
                let r = [1.59, 2.14, 2.65];
                for (i, ratio) in r.iter().enumerate() {
                    self.add_mode(f0 * ratio, 0.15 - 0.04 * i as f32, 0.4 * dk, 0.0);
                }
                // The hand: a soft thump, and the slap when Slap is up.
                self.set_click(0.4, ms(20.0), FMode::Low, 700.0, 0.7);
                if k == 2 {
                    // Bendir: snare wires that buzz with the skin.
                    self.set_noise(0.6 + s, 0.0, 0.9 * dk, FMode::Band, 3200.0, 0.7);
                    self.buzz = 4.0;
                } else {
                    self.set_noise(
                        0.5 * s,
                        0.0,
                        ms(12.0),
                        FMode::Band,
                        1800.0 * (0.8 + 0.4 * hard),
                        1.2,
                    );
                }
            }
            // ---------------------------------------------------- Hats
            (HAT_C | HAT_O, k) => {
                let open = h.voice == HAT_O;
                self.nsq = 6;
                let scale = if k == 2 { 0.8 } else { 1.0 };
                for i in 0..6 {
                    self.sq_inc[i] = HAT_HZ[i] * tr * scale / sr;
                    self.sq_ph[i] = (self.rng.next() * 0.5 + 0.5).fract();
                }
                let (t_c, t_o) = match k {
                    0 => (0.09, 0.9),
                    1 => (0.07, 0.65),
                    _ => (0.12, 1.2),
                };
                self.sq = 1.0;
                self.sq_k = k60(if open { t_o } else { t_c } * dk, sr);
                match k {
                    0 => {
                        self.sq_mix = 1.0;
                        self.sq_noise = 0.6 * (1.0 - s);
                        self.sq_f1
                            .set(sr, FMode::Band, 10000.0 * tr.sqrt(), 0.9 + 1.5 * s);
                        self.sq_f2.set(sr, FMode::High, 7000.0 * tr.sqrt(), 0.7);
                    }
                    1 => {
                        self.sq_mix = 0.5 * s;
                        self.sq_noise = 1.0;
                        self.sq_f1.set(sr, FMode::Band, 11000.0 * tr.sqrt(), 0.7);
                        self.sq_f2.set(sr, FMode::High, 7500.0 * tr.sqrt(), 0.7);
                    }
                    _ => {
                        self.ring = true;
                        self.sq_mix = 0.6 + 0.6 * s;
                        self.sq_noise = 0.5;
                        self.sq_f1.set(sr, FMode::Band, 5500.0 * tr.sqrt(), 1.2);
                        self.sq_f2.set(sr, FMode::High, 3000.0 * tr.sqrt(), 0.7);
                    }
                }
            }
            // --------------------------------------------------- Metal
            (METAL, 0) => {
                let f0 = 780.0 * tr;
                let r = [1.0, 1.006, 2.76, 2.77, 5.40, 8.93, 3.6];
                let g = [1.0, 0.8, 0.5, 0.4, 0.3, 0.2, 0.25];
                let t = [2.4, 2.4, 1.6, 1.6, 0.9, 0.5, 1.0];
                for i in 0..7 {
                    self.add_mode(f0 * r[i], g[i] * 0.6, t[i] * dk, 0.5);
                }
                self.set_ex(0.0, ms(4.0), FMode::High, 3000.0, 0.7);
                self.set_click(
                    0.4 + 0.6 * s * (0.5 + 0.5 * hard),
                    ms(4.0),
                    FMode::High,
                    4000.0,
                    0.7,
                );
            }
            (METAL, 1) => {
                let f0 = 360.0 * tr;
                let r = [1.0, 2.32, 2.33, 4.25, 6.63, 9.38];
                let g = [1.0, 0.7, 0.5, 0.45, 0.3, 0.2];
                let t = [1.6, 1.1, 1.1, 0.8, 0.6, 0.4];
                for i in 0..6 {
                    self.add_mode(f0 * r[i], g[i] * 0.6, t[i] * dk, 0.3);
                }
                self.set_ex(0.0, ms(6.0), FMode::Band, 3000.0, 0.8);
                self.set_click(0.4 * s + 0.1, ms(6.0), FMode::Band, 3000.0, 0.8);
            }
            (METAL, _) => {
                // A thunder sheet: dense modes, shaken, wobbling.
                let f0 = 95.0 * tr;
                let r = [
                    1.0, 1.37, 1.92, 2.41, 3.08, 3.77, 4.62, 5.51, 6.83, 8.12, 9.95, 12.4,
                ];
                for (i, ratio) in r.iter().enumerate() {
                    let g = 0.5 / (1.0 + 0.25 * i as f32);
                    let t = (2.5 - 0.15 * i as f32) * dk;
                    self.add_mode(f0 * ratio, g * 0.3, t, 1.6 / (1.0 + 0.1 * i as f32));
                }
                self.set_ex(ms(3.0), 0.12 * (0.5 + s), FMode::Band, 1500.0, 0.5);
                self.wob = 0.015;
                self.wob_k = k60(1.5 * dk, sr / TICK as f32);
                self.wob_inc = TAU * 5.0 / (sr / TICK as f32);
                self.set_click(0.3 + 0.4 * s, ms(8.0), FMode::Band, 2000.0, 0.7);
            }
            // --------------------------------------------------- Chain
            (CHAIN, k) => {
                match k {
                    0 => {
                        self.events = Events::Chain;
                        self.noise_f.set(sr, FMode::High, 4000.0 * tr, 0.7);
                        self.ev_rate = (150.0 + 450.0 * s) / sr;
                        self.ev_rate_k = k60(1.0 * dk, sr);
                        self.ev_lo = 2200.0 * tr;
                        self.ev_hi = 7000.0 * tr;
                        self.ev_t60 = 0.06;
                        self.grain_lvl = 0.3;
                        self.grain_k = k60(ms(3.0), sr);
                        self.set_click(0.4, ms(5.0), FMode::High, 4000.0, 0.7);
                    }
                    1 => {
                        self.events = Events::Bones;
                        self.noise_f.set(sr, FMode::Band, 1600.0 * tr, 0.9);
                        self.ev_rate = (60.0 + 200.0 * s) / sr;
                        self.ev_rate_k = k60(0.8 * dk, sr);
                        self.ev_lo = 700.0 * tr;
                        self.ev_hi = 2600.0 * tr;
                        self.ev_t60 = 0.03;
                        self.grain_lvl = 0.25;
                        self.grain_k = k60(ms(2.0), sr);
                        self.set_click(0.4, ms(4.0), FMode::Band, 1500.0, 0.8);
                    }
                    _ => {
                        self.events = Events::Grains;
                        self.ev_rate = (300.0 + 900.0 * s) / sr;
                        self.ev_rate_k = k60(0.6 * dk, sr);
                        self.ev_att = (ms(25.0) * sr) as u32;
                        self.grain_lvl = 1.0;
                        self.grain_k = k60(ms(3.0), sr);
                        self.set_noise(0.0, 0.0, 1.0, FMode::High, 5500.0 * tr, 0.7);
                        self.noise_f2.set(sr, FMode::Band, 8000.0 * tr, 0.8);
                    }
                }
                self.life_min = (0.06 * sr) as u32;
            }
            // ---------------------------------------------------- Gong
            (GONG, 0) => {
                let f0 = 98.0 * tr;
                let r = [
                    1.0, 1.47, 1.93, 2.52, 2.81, 3.36, 3.89, 4.47, 5.12, 5.93, 6.71, 7.8,
                ];
                let g = [
                    1.0, 0.8, 0.7, 0.6, 0.5, 0.45, 0.4, 0.35, 0.3, 0.25, 0.2, 0.18,
                ];
                let t = [7.0, 6.5, 6.0, 5.5, 5.0, 4.5, 4.0, 3.6, 3.2, 2.8, 2.5, 2.2];
                for i in 0..12 {
                    // The mallet sounds the low modes; the swell brings the rest.
                    let strike = if i < 5 { g[i] * 0.5 } else { 0.0 };
                    let drive = 0.4 + 0.12 * i as f32;
                    self.add_mode(f0 * r[i], strike, t[i] * dk, drive);
                }
                let att = 0.15 + 1.6 * s;
                self.set_ex(att, 2.0 * dk + att, FMode::Low, 4000.0, 0.7);
                self.glide = 1.0;
                self.glide_end = 0.985;
                self.glide_k = kglide(2.0 / TICK as f32, sr);
                self.set_click(0.3, ms(60.0), FMode::Low, 300.0, 0.7);
                self.life_min = ((att + 0.2) * sr) as u32;
            }
            (GONG, 1) => {
                // A bell: hum, prime, minor tierce, quint, nominal, upper partials.
                let f0 = 196.0 * tr;
                let r = [0.5, 1.0, 1.19, 1.5, 2.0, 2.003, 2.52, 2.66, 3.01, 4.0, 5.33];
                let g = [0.6, 0.7, 0.8, 0.4, 1.0, 0.5, 0.5, 0.35, 0.4, 0.25, 0.15];
                let t = [9.0, 6.0, 5.0, 4.0, 3.5, 3.5, 2.5, 2.0, 1.8, 1.3, 1.0];
                for i in 0..11 {
                    let drive = if i >= 4 { 0.3 * s } else { 0.0 };
                    self.add_mode(f0 * r[i], g[i] * 0.4, t[i] * dk, drive);
                }
                if s > 0.01 {
                    self.set_ex(0.3 + 1.0 * s, 2.0 * dk, FMode::High, 2000.0, 0.7);
                }
                self.set_click(0.25 + 0.3 * hard, ms(8.0), FMode::Band, 3000.0, 0.8);
            }
            (GONG, _) => {
                // A singing bowl: beating pairs, a soft strike, a rubbed swell.
                let f0 = 285.0 * tr;
                let r = [1.0, 1.0025, 2.71, 2.716, 5.15, 5.16, 8.17];
                let g = [1.0, 0.9, 0.45, 0.4, 0.2, 0.18, 0.08];
                let t = [10.0, 10.0, 6.0, 6.0, 3.5, 3.5, 2.0];
                for i in 0..7 {
                    let drive = if i < 2 { 0.8 * s } else { 0.15 * s };
                    self.add_mode(f0 * r[i], g[i] * 0.5, t[i] * dk, drive);
                }
                let att = 0.3 + 2.0 * s;
                if s > 0.01 {
                    self.set_ex(att, 3.0 * dk + att, FMode::Low, 1500.0, 0.7);
                    self.life_min = ((att + 0.2) * sr) as u32;
                }
                self.set_click(0.15, ms(10.0), FMode::Low, 1500.0, 0.7);
            }
            _ => {}
        }
        self.sat_norm = 1.0 / soft(1.0 + 2.5 * self.sat);
    }

    /// Control-rate updates (filter sweeps, pitch glides, wobble).
    fn control(&mut self) {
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
        self.ctl = self.ctl.wrapping_add(1);
        if (gliding || wobbling) && self.ctl % 4 == 0 {
            let g = self.glide * (1.0 + self.wob * self.wob_ph.sin());
            for m in self.modes[..self.nm].iter_mut() {
                m.tune(m.w * g);
            }
        }
    }

    /// An event (a chain link, a bone) strikes three modes, re-tuned.
    fn event(&mut self, strength: f32) {
        self.grain = self.grain.max(strength * self.grain_lvl);
        if self.events == Events::Grains {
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
        let g_all = self.gain * self.trim;
        for o in out.iter_mut() {
            if self.tick == 0 {
                self.control();
                self.tick = TICK;
            }
            self.tick -= 1;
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
            // Click.
            if self.click > 1e-6 {
                let n = self.rng.next();
                y += self.click_f.tick(n) * self.click;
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
                y += x * env;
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
                    drive = self.ex_f.tick(self.rng.next()) * self.ex;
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
                y += sum;
            }
            // Events.
            if self.events != Events::None {
                let mut rate = self.ev_rate;
                if self.ev_att > 0 && self.age < self.ev_att {
                    rate *= self.age as f32 / self.ev_att as f32;
                } else {
                    self.ev_rate *= self.ev_rate_k;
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
                y += x * self.sq * 2.0;
                self.sq *= self.sq_k;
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
