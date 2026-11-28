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
//!
//! The add-on types (index 3 and up, `Inst::trigger_addon`) bring a few
//! more blocks, all off for the 0.3.0 types so those sound exactly as
//! before: a post filter on the whole hit, a vinyl crackle layer, an
//! amplitude motion (a slow swirl, a random rumble or a fast flutter) on
//! the noise layer and the exciter, a sample-and-hold crush, a shaken
//! rattle for the events and a roll of soft mallet strokes on the modes.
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
    // Add-on blocks (all off for the 0.3.0 types).
    /// A filter on the whole hit (lofi types).
    post_f: Filt,
    /// Vinyl crackle: level, its decay, the chance of a pop per sample,
    /// the current pop and its decay, and a colour filter.
    crk: f32,
    crk_k: f32,
    crk_rate: f32,
    crk_x: f32,
    crk_xk: f32,
    crk_f: Filt,
    /// Amplitude motion: bit 0 on the noise layer, bit 1 on the exciter.
    am_on: u8,
    am_depth: f32,
    am_inc: f32,
    am_ph: f32,
    am_rand: f32,
    am_tgt: f32,
    am_v: f32,
    am_rk: f32,
    am_p: f32,
    am: f32,
    /// Rattle bursts: phase increment of the shake (cycles per sample).
    shake_inc: f32,
    shake_ph: f32,
    /// Sample-and-hold crush: hold length (samples), counter, value.
    crush_n: u32,
    crush_c: u32,
    crush_y: f32,
    /// Distortion of the whole hit (0.6 types): drive (0 = off), bias for
    /// the even harmonics, and what keeps the peak and the centre.
    dist_g: f32,
    dist_bias: f32,
    dist_dc: f32,
    dist_norm: f32,
    /// The modal bank and the click bypass the distortion (a clang that
    /// stays clear over a clipped body).
    clean_top: bool,
    // 0.7 blocks (fat layered types; all off for every older type).
    /// A sub layer: a second sine with its own pitch fall and attack.
    sub: f32,
    sub_k: f32,
    sub_ph: f32,
    sub_f: f32,
    sub_f_end: f32,
    sub_fk: f32,
    sub_att: u32,
    /// A room layer: filtered noise with an attack and a long decay (the
    /// room or hall of a natural drum), moved by the amplitude motion
    /// (bit 2).
    rm: f32,
    rm_k: f32,
    rm_att: u32,
    rm_f: Filt,
    rm_f2: Filt,
    /// An attack on the squares (a swelling cymbal), in samples.
    sq_att: u32,
    /// Delayed strikes on parts of the modal bank (an ensemble of drums
    /// played a few ms apart): when, how hard, which modes.
    nst: usize,
    st_next: usize,
    st_at: [u32; 4],
    st_amp: [f32; 4],
    st_lo: [u8; 4],
    st_hi: [u8; 4],
    /// Each mode's strike gain, and the click and noise a strike brings.
    st_gain: [f32; MAXM],
    st_click: f32,
    st_noise: f32,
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

/// Output trims by voice and type (one per entry of `TYPES`), measured so
/// each type peaks near -6 dBFS at full velocity and the knobs at noon.
const TRIM: [&[f32]; VOICES] = [
    &[
        0.483,
        0.472,
        0.479,
        TR_KICK_TAPE,
        TR_KICK_STEEL,
        TR_KICK_RUMBLE,
        TR_KICK_DOOM,
        TR_KICK_LAYER,
    ],
    &[
        0.247,
        0.262,
        0.365,
        TR_WAR_ODAIKO,
        TR_WAR_THUNDER,
        TR_WAR_ENSEMBLE,
        TR_WAR_CASSA,
        TR_WAR_KETTLE,
    ],
    &[
        0.339,
        0.354,
        0.302,
        TR_SNARE_PLATE,
        TR_SNARE_DUSTY,
        TR_SNARE_FOUNDRY,
        TR_SNARE_GOTHIC,
        TR_SNARE_DOOM,
        TR_SNARE_CANNON,
    ],
    &[0.819, 0.417, 0.231, TR_CLAP_STEAM, TR_CLAP_SLAM],
    &[
        0.426,
        0.262,
        0.374,
        TR_TOM_LO_SYNTH,
        TR_TOM_LO_SLIT,
        TR_TOM_LO_HUGE,
        TR_TOM_LO_FLOOR,
        TR_TOM_LO_KETTLE,
    ],
    &[
        0.421,
        0.256,
        0.379,
        TR_TOM_HI_SYNTH,
        TR_TOM_HI_SLIT,
        TR_TOM_HI_HUGE,
        TR_TOM_HI_FLOOR,
        TR_TOM_HI_KETTLE,
    ],
    &[0.346, 0.285, 0.265, TR_FRAME_BODHRAN],
    &[0.566, 0.385, 0.229, TR_HAT_C_DUST, TR_HAT_C_GRIT],
    &[0.493, 0.372, 0.279, TR_HAT_O_DUST, TR_HAT_O_GRIT],
    &[
        0.21,
        0.277,
        0.728,
        TR_METAL_STONE,
        TR_METAL_SCRAPE,
        TR_METAL_HAMMER,
    ],
    &[
        0.403,
        0.468,
        0.804,
        TR_CHAIN_ANTLER,
        TR_CHAIN_BRUSH,
        TR_CHAIN_HEAVY,
    ],
    &[
        0.09,
        0.239,
        0.281,
        TR_GONG_ROLL,
        TR_GONG_TEMPLE,
        TR_GONG_CRASH,
        TR_GONG_IMPACT,
    ],
];

// Trims of the add-on types.
const TR_KICK_TAPE: f32 = 0.461;
const TR_WAR_ODAIKO: f32 = 0.248;
const TR_WAR_THUNDER: f32 = 2.13;
const TR_SNARE_PLATE: f32 = 0.323;
const TR_SNARE_DUSTY: f32 = 0.375;
const TR_CLAP_STEAM: f32 = 1.07;
const TR_TOM_LO_SYNTH: f32 = 0.354;
const TR_TOM_LO_SLIT: f32 = 0.346;
const TR_TOM_HI_SYNTH: f32 = 0.334;
const TR_TOM_HI_SLIT: f32 = 0.327;
const TR_FRAME_BODHRAN: f32 = 0.358;
const TR_HAT_C_DUST: f32 = 0.555;
const TR_HAT_O_DUST: f32 = 0.371;
const TR_METAL_STONE: f32 = 0.204;
const TR_METAL_SCRAPE: f32 = 0.998;
const TR_CHAIN_ANTLER: f32 = 0.518;
const TR_CHAIN_BRUSH: f32 = 1.21;
const TR_GONG_ROLL: f32 = 0.421;
const TR_GONG_TEMPLE: f32 = 0.269;

// Trims of the 0.6 types (heavy industrial and goth).
const TR_KICK_STEEL: f32 = 0.26;
const TR_KICK_RUMBLE: f32 = 0.407;
const TR_SNARE_FOUNDRY: f32 = 0.344;
const TR_SNARE_GOTHIC: f32 = 0.314;
const TR_CLAP_SLAM: f32 = 0.283;
const TR_TOM_LO_HUGE: f32 = 0.4;
const TR_TOM_HI_HUGE: f32 = 0.4;
const TR_HAT_C_GRIT: f32 = 0.187;
const TR_HAT_O_GRIT: f32 = 0.192;
const TR_METAL_HAMMER: f32 = 0.336;
const TR_CHAIN_HEAVY: f32 = 0.365;

// Trims of the 0.7 types (fat layered drums).
const TR_KICK_DOOM: f32 = 0.372;
const TR_KICK_LAYER: f32 = 0.409;
const TR_WAR_ENSEMBLE: f32 = 0.415;
const TR_WAR_CASSA: f32 = 0.333;
const TR_WAR_KETTLE: f32 = 0.241;
const TR_SNARE_DOOM: f32 = 0.352;
const TR_SNARE_CANNON: f32 = 0.341;
const TR_TOM_LO_FLOOR: f32 = 0.362;
const TR_TOM_HI_FLOOR: f32 = 0.354;
const TR_TOM_LO_KETTLE: f32 = 0.203;
const TR_TOM_HI_KETTLE: f32 = 0.199;
const TR_GONG_CRASH: f32 = 0.259;
const TR_GONG_IMPACT: f32 = 0.345;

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
        let trims = TRIM[h.voice % VOICES];
        let kind = h.kind.min(trims.len() - 1);
        self.trim = trims[kind];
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
        if kind >= 3 {
            self.trigger_addon(h.voice, kind, tr, dk, s, hard);
            self.sat_norm = 1.0 / soft(1.0 + 2.5 * self.sat);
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

    /// Amplitude motion on the noise layer (`on` bit 0) and the exciter
    /// (bit 1): a swirl of `depth` at `hz`, and a random motion of `rand`
    /// that picks a new target about `rand_hz` times a second, smoothed
    /// over `tau` seconds.
    fn set_am(&mut self, on: u8, depth: f32, hz: f32, rand: f32, rand_hz: f32, tau: f32) {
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
    fn set_crackle(&mut self, level: f32, rate: f32, t60: f32, hz: f32) {
        self.crk = level;
        self.crk_rate = rate / self.sr;
        self.crk_k = k60(t60, self.sr);
        self.crk_xk = k60(0.0015, self.sr);
        self.crk_f.set(self.sr, FMode::High, hz, 0.7);
    }

    /// Distortion of the whole hit: `g` the drive (harder hits drive it
    /// more), `bias` the asymmetry. A hit of level 1 stays at 1.
    fn set_dist(&mut self, g: f32, bias: f32, hard: f32) {
        let g = g * (0.7 + 0.6 * hard);
        self.dist_g = g;
        self.dist_bias = bias;
        self.dist_dc = soft(bias);
        self.dist_norm = 1.0 / (soft(g + bias) - self.dist_dc).max(1e-3);
    }

    /// The 0.6 types: heavy industrial and goth. Returns false for the
    /// other add-on types.
    fn trigger_heavy(
        &mut self,
        voice: usize,
        kind: usize,
        tr: f32,
        dk: f32,
        s: f32,
        hard: f32,
    ) -> bool {
        let sr = self.sr;
        let ms = |x: f32| x * 0.001;
        match (voice, kind) {
            (KICK, 4) => {
                // Steel: a huge kick struck on a steel plate, driven into
                // clipping; Click brings the clang of the plate.
                self.set_body(44.0 * tr, 6.5, ms(14.0), 0.7 * dk, 1.0);
                self.sat = 0.7;
                self.b2 = 0.25;
                self.b2_ratio = 2.6;
                self.b2_k = k60(0.06 * dk, sr);
                let r = [820.0, 1310.0, 2140.0, 3390.0];
                let t = [0.18, 0.14, 0.1, 0.08];
                for i in 0..4 {
                    let g = 0.9 * s * (0.5 + 0.5 * hard) / (1.0 + 0.4 * i as f32);
                    self.add_mode(r[i] * tr, g, t[i] * dk, 0.0);
                }
                self.set_click(
                    0.6 * s * (0.6 + 0.4 * hard),
                    ms(8.0),
                    FMode::High,
                    2500.0,
                    0.7,
                );
                self.set_dist(3.0, 0.15, hard);
                self.clean_top = true;
                self.post_f.set(sr, FMode::Low, 4500.0, 0.6);
            }
            (KICK, 5) => {
                // Rumble: a distorted kick and the dark rumble it leaves
                // in the room, the industrial techno way.
                self.set_body(48.0 * tr, 5.0, ms(16.0), 0.45 * dk, 1.0);
                self.sat = 0.8;
                self.set_noise(0.9, 40.0, 0.9 * dk, FMode::Low, 140.0 * tr, 0.9);
                self.noise_f2.set(sr, FMode::Low, 220.0 * tr, 0.7);
                self.set_am(1, 0.0, 0.0, 0.6, 14.0, ms(25.0));
                self.set_click(
                    0.7 * s * (0.6 + 0.4 * hard),
                    ms(9.0),
                    FMode::Band,
                    1200.0,
                    0.8,
                );
                self.set_dist(5.0, 0.1, hard);
                self.post_f.set(sr, FMode::Low, 2500.0, 0.6);
                self.life_min = (0.1 * sr) as u32;
            }
            (SNARE, 5) => {
                // Foundry: a snare with a sheet of steel on it, the anvil
                // ringing through the wires, driven.
                self.set_body(200.0 * tr, 1.5, ms(5.0), 0.18 * dk, 0.7);
                self.b2 = 0.3;
                self.b2_ratio = 1.6;
                self.b2_k = k60(0.12 * dk, sr);
                self.set_noise(
                    0.3 + 0.6 * s,
                    0.0,
                    0.24 * dk,
                    FMode::Band,
                    3800.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.6,
                );
                self.noise_f2.set(sr, FMode::High, 900.0, 0.7);
                let r = [1.0, 1.52, 2.03, 2.71, 3.33, 4.17, 5.06, 6.3, 7.9];
                for (i, ratio) in r.iter().enumerate() {
                    let g = 0.35 / (1.0 + 0.2 * i as f32);
                    let t = (0.45 - 0.03 * i as f32) * dk;
                    self.add_mode(540.0 * tr * ratio, g, t, 0.6);
                }
                self.set_ex(0.0, ms(30.0), FMode::Band, 3000.0, 0.7);
                self.set_click(0.5, ms(4.0), FMode::High, 3000.0, 0.7);
                self.set_dist(2.5, 0.1, hard);
                self.post_f.set(sr, FMode::Low, 9000.0, 0.6);
            }
            (SNARE, 6) => {
                // Gothic: the huge gated goth snare, a burst of hall
                // around it, shut hard (Decay sets the gate).
                self.set_body(165.0 * tr, 1.6, ms(7.0), 0.6, 0.85);
                self.b2 = 0.4;
                self.b2_ratio = 1.72;
                self.b2_k = k60(0.35, sr);
                self.set_noise(
                    0.4 + 0.6 * s,
                    0.0,
                    1.5,
                    FMode::Band,
                    2400.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.4,
                );
                self.noise_f2.set(sr, FMode::High, 350.0, 0.7);
                let r = [
                    1.0, 1.23, 1.61, 1.97, 2.38, 2.86, 3.41, 4.02, 4.77, 5.69, 6.8, 8.1,
                ];
                for (i, ratio) in r.iter().enumerate() {
                    let t = 1.3 - 0.06 * i as f32;
                    self.add_mode(420.0 * tr.sqrt() * ratio, 0.0, t, 1.2);
                }
                self.set_ex(ms(12.0), ms(600.0), FMode::Band, 3000.0, 0.5);
                self.set_am(3, 0.0, 0.0, 0.25, 40.0, ms(5.0));
                self.gate_hold = (0.34 * dk * sr) as u32;
                self.gate_k = k60(ms(18.0), sr);
                self.set_click(0.35, ms(4.0), FMode::High, 2500.0, 0.7);
            }
            (CLAP, 4) => {
                // Slam: a steel door slammed shut; Spread sets the clang.
                self.set_body(75.0 * tr, 2.0, ms(10.0), 0.22 * dk, 0.8);
                self.sat = 0.5;
                self.set_noise(1.0, 0.0, 0.09 * dk, FMode::Band, 1800.0 * tr, 0.5);
                self.noise_f2.set(sr, FMode::High, 250.0, 0.7);
                let r = [1.0, 1.41, 2.13, 2.76, 3.49, 4.62, 5.85, 7.3];
                for (i, ratio) in r.iter().enumerate() {
                    let g = 0.25 * (0.4 + s) / (1.0 + 0.2 * i as f32);
                    let t = (0.35 - 0.03 * i as f32) * dk;
                    self.add_mode(290.0 * tr * ratio, g, t, 0.0);
                }
                self.set_click(0.8, ms(4.0), FMode::High, 2000.0, 0.7);
                self.set_dist(3.0, 0.2, hard);
                self.post_f.set(sr, FMode::Low, 8000.0, 0.6);
            }
            (TOM_LO | TOM_HI, 5) => {
                // Huge: the big gated tom of the eighties, a room bursting
                // around the skin and shut.
                let f0 = if voice == TOM_LO { 92.0 } else { 150.0 } * tr * 0.9;
                self.set_body(f0, 1.35 + 0.9 * s, ms(70.0), 1.0 * dk, 1.0);
                self.sat = 0.35;
                let r = [1.59, 2.14, 2.30, 2.65];
                let g = [0.25, 0.18, 0.12, 0.08];
                for i in 0..4 {
                    self.add_mode(f0 * r[i], g[i], 0.5 * dk, 0.5);
                }
                self.set_ex(ms(5.0), ms(80.0), FMode::Low, 1200.0, 0.7);
                self.set_noise(0.25, 8.0, 0.5 * dk, FMode::Band, 1100.0, 0.5);
                self.gate_hold = (0.42 * dk * sr) as u32;
                self.gate_k = k60(ms(25.0), sr);
                self.set_click(0.35 * (0.6 + 0.4 * hard), ms(6.0), FMode::Band, 2200.0, 0.8);
                self.set_dist(1.5, 0.0, hard);
            }
            (HAT_C | HAT_O, 4) => {
                // Grit: ring-modulated metal and noise, distorted, the
                // hats of a factory.
                let open = voice == HAT_O;
                self.nsq = 6;
                self.ring = true;
                for i in 0..6 {
                    self.sq_inc[i] = HAT_HZ[i] * tr * 1.15 / sr;
                    self.sq_ph[i] = (self.rng.next() * 0.5 + 0.5).fract();
                }
                self.sq = 1.0;
                self.sq_k = k60(if open { 0.7 } else { 0.07 } * dk, sr);
                self.sq_mix = 0.8 + 0.4 * s;
                self.sq_noise = 0.8;
                self.sq_f1.set(sr, FMode::Band, 9000.0 * tr.sqrt(), 0.8);
                self.sq_f2.set(sr, FMode::High, 6000.0 * tr.sqrt(), 0.7);
                self.crush_n = (sr / 22000.0).round().max(1.0) as u32;
                self.set_dist(4.0, 0.25, hard);
                self.post_f.set(sr, FMode::High, 3500.0, 0.7);
            }
            (METAL, 5) => {
                // Hammer: a sledgehammer on a steel girder, the thud and
                // the ring, driven.
                self.set_body(95.0 * tr, 2.2, ms(6.0), 0.16 * dk, 0.7);
                let r = [1.0, 1.007, 2.31, 2.33, 3.62, 4.4, 5.71, 6.94, 8.6, 10.3];
                for (i, ratio) in r.iter().enumerate() {
                    let g = 0.6 / (1.0 + 0.3 * i as f32);
                    let t = (1.3 - 0.1 * i as f32) * dk;
                    self.add_mode(410.0 * tr * ratio, g, t, 0.5);
                }
                self.set_ex(0.0, ms(6.0), FMode::High, 2500.0, 0.7);
                self.set_click(
                    0.6 + 0.4 * s * (0.5 + 0.5 * hard),
                    ms(5.0),
                    FMode::High,
                    3500.0,
                    0.7,
                );
                self.set_noise(0.4, 0.0, ms(30.0), FMode::Band, 2000.0, 0.6);
                self.set_dist(2.2, 0.1, hard);
                self.post_f.set(sr, FMode::Low, 10000.0, 0.6);
            }
            (CHAIN, 5) => {
                // Heavy: a heavy chain dropped on steel, big links
                // clanging, a thump under them.
                self.events = Events::Chain;
                self.noise_f.set(sr, FMode::High, 2000.0 * tr, 0.7);
                self.ev_rate = (60.0 + 160.0 * s) / sr;
                self.ev_rate_k = k60(0.9 * dk, sr);
                self.ev_lo = 600.0 * tr;
                self.ev_hi = 3200.0 * tr;
                self.ev_t60 = 0.1;
                self.grain_lvl = 0.5;
                self.grain_k = k60(ms(4.0), sr);
                self.set_body(110.0 * tr, 1.5, ms(8.0), 0.12 * dk, 0.6);
                self.set_click(0.6, ms(5.0), FMode::Band, 1500.0, 0.8);
                self.set_dist(2.0, 0.1, hard);
                self.life_min = (0.08 * sr) as u32;
            }
            _ => return false,
        }
        true
    }

    /// A sub layer at `hz`, starting at `from` times it and falling with
    /// time constant `tau`, rising over `att` s and ringing for `t60` s.
    fn set_sub(&mut self, hz: f32, from: f32, tau: f32, att: f32, t60: f32, level: f32) {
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
    fn set_room(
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
    fn add_strike(&mut self, ms: f32, amp: f32, lo: usize, hi: usize) {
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
    fn strike(&mut self) {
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

    /// A concert timpani at `f0`: the principal and its harmonic partials,
    /// a quick low thump, a felt mallet, the pitch settling after the
    /// stroke and the hall blooming (War Drum and Tom Kettle).
    fn kettle(&mut self, f0: f32, dk: f32, s: f32, hard: f32) {
        let sr = self.sr;
        let ms = |x: f32| x * 0.001;
        self.set_body(f0, 1.02, ms(60.0), 3.0 * dk, 0.7);
        let r = [1.0, 1.504, 1.98, 2.44, 2.94, 3.42, 0.66];
        let g = [0.35, 0.5, 0.35, 0.22, 0.15, 0.1, 0.3];
        let t = [3.0, 2.0, 1.5, 1.1, 0.8, 0.6, 0.22];
        for i in 0..7 {
            let drive = if i < 3 { 0.3 } else { 0.0 };
            self.add_mode(f0 * r[i], g[i], t[i] * dk, drive);
        }
        self.set_ex(ms(30.0), ms(600.0), FMode::Low, 500.0, 0.7);
        let felt = (900.0 + 2600.0 * s) * (0.6 + 0.4 * hard);
        self.set_click(0.4 * (0.3 + 0.7 * s), ms(14.0), FMode::Low, felt, 0.7);
        self.glide = 1.008;
        self.glide_end = 1.0;
        self.glide_k = kglide(ms(150.0) / TICK as f32, sr);
        self.set_room(0.06, ms(50.0), 1.4 * dk, FMode::Band, f0 * 2.0, 0.5, None);
        self.life_min = (0.3 * sr) as u32;
    }

    /// The 0.7 types: fat layered kicks and snares, an ensemble, the
    /// orchestral drums, a floor tom, a crash and an impact. Each is built
    /// as layers: a transient, a body, a sub and a room, glued by a soft
    /// drive. Returns false for the other types.
    fn trigger_fat(
        &mut self,
        voice: usize,
        kind: usize,
        tr: f32,
        dk: f32,
        s: f32,
        hard: f32,
    ) -> bool {
        let sr = self.sr;
        let ms = |x: f32| x * 0.001;
        match (voice, kind) {
            (KICK, 6) => {
                // Doom: a huge natural kick. A felt beater, a 56 Hz body with
                // its shell knock, a sub under it and the room it fills.
                let f0 = 56.0 * tr;
                self.set_body(f0, 2.6, ms(22.0), 0.9 * dk, 1.0);
                self.sat = 0.35;
                self.b2 = 0.2;
                self.b2_ratio = 1.62;
                self.b2_k = k60(0.09 * dk, sr);
                self.set_sub(f0 * 0.75, 1.06, ms(40.0), ms(6.0), 1.2 * dk, 0.65);
                let r = [1.9, 2.62, 3.31, 4.4];
                let g = [0.05, 0.035, 0.025, 0.015];
                for i in 0..4 {
                    self.add_mode(f0 * r[i], g[i], (0.32 - 0.05 * i as f32) * dk, 0.25);
                }
                self.set_ex(ms(8.0), ms(140.0), FMode::Low, 700.0, 0.7);
                self.set_room(
                    0.16,
                    ms(14.0),
                    0.55 * dk,
                    FMode::Low,
                    420.0 * tr.sqrt(),
                    0.7,
                    Some((FMode::High, 45.0)),
                );
                self.set_am(4, 0.0, 0.0, 0.45, 18.0, ms(20.0));
                self.set_click(
                    2.2 * s * (0.6 + 0.4 * hard),
                    ms(6.0),
                    FMode::High,
                    2500.0,
                    0.7,
                );
                self.clean_top = true;
                self.set_dist(1.9, 0.06, hard);
                self.post_f.set(sr, FMode::Low, 10000.0, 0.6);
                self.life_min = (0.1 * sr) as u32;
            }
            (KICK, 7) => {
                // Layer: the eighties machine kick at its biggest. A tight
                // punch, a long falling sub boom and a sharp click, driven.
                self.set_body(60.0 * tr, 6.0, ms(9.0), 0.34 * dk, 1.0);
                self.sat = 0.8;
                self.set_sub(46.0 * tr, 1.35, ms(28.0), ms(2.0), 0.95 * dk, 0.72);
                self.set_room(0.12, ms(3.0), 0.14 * dk, FMode::Band, 520.0, 0.6, None);
                self.set_click(
                    0.7 * s * (0.6 + 0.4 * hard),
                    ms(4.0),
                    FMode::High,
                    3800.0,
                    0.7,
                );
                self.clean_top = true;
                self.set_dist(2.2, 0.1, hard);
                self.post_f.set(sr, FMode::Low, 9000.0, 0.6);
            }
            (WAR, 5) => {
                // Ensemble: three taiko played together, a few ms apart and a
                // little apart in pitch, under one low bloom.
                let f = [62.0 * tr, 55.0 * tr, 70.0 * tr];
                self.set_body(f[0], 1.4, ms(60.0), 1.4 * dk, 1.0);
                self.sat = 0.3;
                let r = [1.0, 1.59, 2.14, 2.65];
                let g = [0.35, 0.3, 0.2, 0.12];
                let t = [1.3, 0.75, 0.55, 0.4];
                for (d, fd) in f.iter().enumerate() {
                    for i in 0..4 {
                        let gain = if d == 0 { g[i] } else { 0.0 };
                        let drive = if i == 0 { 0.5 } else { 0.0 };
                        self.st_gain[4 * d + i] = g[i] * if i == 0 { 3.0 } else { 1.2 };
                        self.add_mode(fd * r[i], gain, t[i] * dk, drive);
                    }
                }
                let jit = |rng: &mut Noise| 1.0 + 0.25 * rng.next();
                let (a1, a2) = (11.0 * jit(&mut self.rng), 23.0 * jit(&mut self.rng));
                self.add_strike(a1, 1.0, 4, 8);
                self.add_strike(a2, 0.9, 8, 12);
                self.set_sub(f[0] * 0.62, 1.1, ms(60.0), ms(10.0), 1.2 * dk, 0.32);
                self.set_ex(ms(60.0), 0.5 * dk, FMode::Low, 250.0, 0.7);
                self.set_noise(0.25, 0.0, ms(30.0), FMode::Band, 900.0, 0.6);
                self.st_noise = 0.22;
                let mallet = 500.0 + 2600.0 * s * (0.5 + 0.5 * hard);
                self.set_click(0.6 * (0.3 + 0.7 * s), ms(22.0), FMode::Low, mallet, 0.7);
                self.st_click = 0.6 * (0.3 + 0.7 * s);
                self.glide = 1.03;
                self.glide_end = 1.0;
                self.glide_k = kglide(ms(80.0) / TICK as f32, sr);
                self.set_room(0.14, ms(40.0), 1.3 * dk, FMode::Low, 300.0, 0.7, None);
                self.set_am(4, 0.0, 0.0, 0.5, 10.0, ms(40.0));
                self.set_dist(1.3, 0.05, hard);
                self.life_min = (0.3 * sr) as u32;
            }
            (WAR, 6) => {
                // Cassa: the orchestral bass drum, a huge soft boom, the hall
                // blooming after the felt mallet.
                let f0 = 46.0 * tr;
                self.set_body(f0, 1.15, ms(50.0), 2.6 * dk, 1.0);
                self.sat = 0.15;
                let r = [1.47, 1.98, 2.44, 2.92, 3.38];
                let g = [0.25, 0.18, 0.12, 0.08, 0.05];
                let t = [1.6, 1.3, 1.0, 0.85, 0.7];
                for i in 0..5 {
                    self.add_mode(f0 * r[i], g[i], t[i] * dk, 0.6 - 0.1 * i as f32);
                }
                self.set_ex(ms(45.0), 0.6 * dk, FMode::Low, 300.0, 0.7);
                self.set_sub(31.0 * tr, 1.0, ms(30.0), ms(25.0), 2.2 * dk, 0.4);
                self.set_room(0.22, ms(60.0), 1.6 * dk, FMode::Low, 230.0, 0.7, None);
                self.set_am(4, 0.0, 0.0, 0.55, 7.0, ms(60.0));
                let felt = 400.0 + 1800.0 * s * (0.5 + 0.5 * hard);
                self.set_click(0.45, ms(25.0), FMode::Low, felt, 0.7);
                self.life_min = (0.4 * sr) as u32;
            }
            (WAR, 7) => self.kettle(87.3 * tr, dk, s, hard),
            (TOM_LO | TOM_HI, 7) => {
                // Kettle on the toms: a pair of timpani, F2 and C3.
                let f0 = if voice == TOM_LO { 87.3 } else { 130.8 } * tr;
                self.kettle(f0, dk, s, hard);
            }
            (SNARE, 7) => {
                // Doom: a big wet snare. A fat two-tone body with a low shell
                // under it, the wires, the stick, and a long hall left
                // ringing (no gate).
                self.set_body(178.0 * tr, 1.5, ms(6.0), 0.28 * dk, 0.85);
                self.sat = 0.3;
                self.b2 = 0.4;
                self.b2_ratio = 1.68;
                self.b2_k = k60(0.2 * dk, sr);
                self.set_sub(120.0 * tr, 1.2, ms(8.0), ms(1.0), 0.2 * dk, 0.35);
                self.set_noise(
                    0.3 + 0.7 * s,
                    0.0,
                    0.36 * dk,
                    FMode::Band,
                    3400.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.55,
                );
                self.noise_f2.set(sr, FMode::High, 900.0, 0.7);
                let r = [
                    1.0, 1.21, 1.58, 1.93, 2.36, 2.81, 3.37, 3.98, 4.71, 5.62, 6.7, 8.05,
                ];
                for (i, ratio) in r.iter().enumerate() {
                    let t = (1.7 - 0.08 * i as f32) * dk;
                    self.add_mode(380.0 * tr.sqrt() * ratio, 0.0, t, 0.55);
                }
                self.set_ex(ms(10.0), 0.9 * dk, FMode::Band, 2500.0, 0.5);
                self.set_room(0.1, ms(18.0), 1.3 * dk, FMode::Band, 1600.0, 0.4, None);
                self.set_am(6, 0.0, 0.0, 0.35, 20.0, ms(12.0));
                self.set_click(0.45, ms(4.0), FMode::High, 3000.0, 0.7);
                self.set_dist(1.6, 0.08, hard);
                self.life_min = (0.2 * sr) as u32;
            }
            (SNARE, 8) => {
                // Cannon: the eighties gated snare at its hugest. A body, a
                // low shell layer, a clap in the transient, the wires and a
                // dense hall held open, then shut (Decay sets the gate).
                self.set_body(172.0 * tr, 1.6, ms(7.0), 0.6, 0.85);
                self.b2 = 0.38;
                self.b2_ratio = 1.75;
                self.b2_k = k60(0.35, sr);
                self.set_sub(110.0 * tr, 1.3, ms(10.0), ms(1.0), 0.3, 0.45);
                self.set_noise(
                    0.45 + 0.55 * s,
                    0.0,
                    1.5,
                    FMode::Band,
                    2800.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.45,
                );
                self.noise_f2.set(sr, FMode::High, 400.0, 0.7);
                // The clap in the transient.
                self.bursts = 3;
                self.burst_gap = (ms(4.0) * sr) as u32;
                self.burst_k = k60(ms(9.0), sr);
                self.tail_level = self.noise;
                let r = [
                    1.0, 1.24, 1.6, 1.98, 2.4, 2.88, 3.43, 4.05, 4.8, 5.73, 6.84, 8.2,
                ];
                for (i, ratio) in r.iter().enumerate() {
                    let t = 1.4 - 0.06 * i as f32;
                    self.add_mode(360.0 * tr.sqrt() * ratio, 0.0, t, 1.3);
                }
                self.set_ex(ms(6.0), ms(800.0), FMode::Band, 2800.0, 0.5);
                self.set_room(0.22, ms(5.0), 1.5, FMode::Band, 1200.0, 0.5, None);
                self.set_am(7, 0.0, 0.0, 0.22, 40.0, ms(5.0));
                self.gate_hold = (0.42 * dk * sr) as u32;
                self.gate_k = k60(ms(14.0), sr);
                self.set_click(0.4, ms(4.0), FMode::High, 2600.0, 0.7);
                self.set_dist(2.0, 0.1, hard);
                self.life_min = 4 * self.burst_gap + (0.02 * sr) as u32;
            }
            (TOM_LO | TOM_HI, 6) => {
                // Floor: a deep floor tom, the skin, a sub and the room.
                let f0 = if voice == TOM_LO { 74.0 } else { 110.0 } * tr;
                self.set_body(f0, 1.25 + 0.6 * s, ms(45.0), 1.2 * dk, 1.0);
                self.sat = 0.3;
                let r = [1.59, 2.14, 2.30, 2.65];
                let g = [0.28, 0.2, 0.12, 0.08];
                for i in 0..4 {
                    self.add_mode(f0 * r[i], g[i], 0.7 * dk, 0.4);
                }
                self.set_ex(ms(6.0), ms(120.0), FMode::Low, 900.0, 0.7);
                self.set_sub(f0 * 0.7, 1.1, ms(40.0), ms(4.0), 0.9 * dk, 0.35);
                self.set_room(0.12, ms(10.0), 0.7 * dk, FMode::Band, 600.0, 0.5, None);
                self.set_am(4, 0.0, 0.0, 0.4, 16.0, ms(20.0));
                self.set_click(0.4 * (0.6 + 0.4 * hard), ms(8.0), FMode::Band, 1800.0, 0.8);
                self.set_dist(1.3, 0.04, hard);
            }
            (GONG, 5) => {
                // Crash: a big crash cymbal; Swell brings it in with soft
                // mallets instead of the stick (at noon a short swell).
                let att = 0.002 + 1.4 * s * s;
                self.nsq = 6;
                self.ring = true;
                for i in 0..6 {
                    self.sq_inc[i] = HAT_HZ[i] * tr * 0.62 / sr;
                    self.sq_ph[i] = (self.rng.next() * 0.5 + 0.5).fract();
                }
                self.sq = 1.0;
                self.sq_k = k60(4.2 * dk, sr);
                self.sq_att = (att * sr) as u32;
                self.sq_mix = 0.9;
                self.sq_noise = 0.5;
                self.sq_f1.set(sr, FMode::Band, 5200.0 * tr.sqrt(), 0.6);
                self.sq_f2.set(sr, FMode::High, 2500.0 * tr.sqrt(), 0.7);
                self.set_noise(
                    0.35,
                    att * 1000.0,
                    3.6 * dk,
                    FMode::Band,
                    6000.0 * tr.sqrt(),
                    0.5,
                );
                self.noise_f2.set(sr, FMode::High, 3000.0, 0.7);
                let r = [
                    1.0, 1.13, 1.37, 1.52, 1.81, 2.04, 2.29, 2.61, 2.93, 3.3, 3.71, 4.2,
                ];
                for (i, ratio) in r.iter().enumerate() {
                    let t = (3.4 - 0.15 * i as f32) * dk;
                    let strike = if att < 0.05 { 0.05 } else { 0.0 };
                    self.add_mode(1450.0 * tr * ratio, strike, t, 0.5);
                }
                self.set_ex(att, 1.0 * dk + att, FMode::High, 3000.0, 0.6);
                if att < 0.05 {
                    self.set_click(0.4 * (0.6 + 0.4 * hard), ms(5.0), FMode::High, 5000.0, 0.7);
                }
                self.life_min = ((att + 0.2) * sr) as u32;
            }
            (GONG, 6) => {
                // Impact: a cinematic hit. A deep boom whose sub falls to
                // 28 Hz, a crack of noise falling away, and a slab of metal
                // (Swell sets how much metal), driven.
                self.set_body(52.0 * tr, 3.5, ms(30.0), 2.0 * dk, 1.0);
                self.sat = 0.6;
                self.set_sub(28.0 * tr, 2.5, ms(220.0), ms(3.0), 3.0 * dk, 0.7);
                self.set_noise(0.9, 0.0, 1.4 * dk, FMode::Low, 3000.0 * tr, 0.7);
                self.noise_sweep = 3000.0 * tr;
                self.noise_sweep_end = 120.0 * tr;
                self.noise_sweep_k = kglide(0.18 / TICK as f32, sr);
                let r = [1.0, 1.008, 2.27, 2.31, 3.56, 4.33, 5.6, 6.82, 8.4, 10.1];
                for (i, ratio) in r.iter().enumerate() {
                    let g = 0.3 * (0.3 + s) / (1.0 + 0.3 * i as f32);
                    let t = (2.0 - 0.15 * i as f32) * dk;
                    self.add_mode(180.0 * tr * ratio, g, t, 0.4);
                }
                self.set_ex(0.0, ms(20.0), FMode::Band, 2000.0, 0.6);
                self.set_room(0.18, ms(80.0), 2.5 * dk, FMode::Low, 500.0, 0.6, None);
                self.set_am(4, 0.0, 0.0, 0.6, 6.0, ms(50.0));
                self.set_click(0.8 * (0.6 + 0.4 * hard), ms(6.0), FMode::Band, 1800.0, 0.7);
                self.set_dist(2.5, 0.1, hard);
                self.post_f.set(sr, FMode::Low, 9000.0, 0.6);
                self.life_min = (0.4 * sr) as u32;
            }
            _ => return false,
        }
        true
    }

    /// The add-on voice types: index 3 and up of each voice's type list.
    fn trigger_addon(&mut self, voice: usize, kind: usize, tr: f32, dk: f32, s: f32, hard: f32) {
        if self.trigger_heavy(voice, kind, tr, dk, s, hard)
            || self.trigger_fat(voice, kind, tr, dk, s, hard)
        {
            return;
        }
        let sr = self.sr;
        let ms = |x: f32| x * 0.001;
        let tick = TICK as f32;
        match (voice, kind) {
            (KICK, _) => {
                // Tape: a round kick printed hot to tape, its top worn off.
                self.set_body(52.0 * tr, 3.2, ms(20.0), 0.6 * dk, 1.0);
                self.sat = 0.9;
                self.b2 = 0.12;
                self.b2_ratio = 2.0;
                self.b2_k = k60(0.08 * dk, sr);
                self.set_click(
                    0.5 * s * (0.6 + 0.4 * hard),
                    ms(9.0),
                    FMode::Low,
                    1400.0,
                    0.7,
                );
                self.post_f.set(sr, FMode::Low, 1800.0, 0.6);
            }
            (WAR, 3) => {
                // Odaiko: the great drum, and the hall blooming after it.
                let f0 = 52.0 * tr;
                self.set_body(f0, 1.25, ms(90.0), 2.2 * dk, 1.0);
                self.sat = 0.35;
                let ratios = [1.59, 2.14, 2.30, 2.65, 2.92, 3.50];
                let gains = [0.3, 0.22, 0.16, 0.12, 0.08, 0.06];
                let t = [1.4, 1.1, 0.9, 0.8, 0.6, 0.5];
                for k in 0..6 {
                    let drive = 0.9 - 0.1 * k as f32;
                    self.add_mode(f0 * ratios[k], gains[k], t[k] * dk, drive);
                }
                // The bloom: low noise swelling into the skin's modes.
                self.set_ex(ms(70.0), 0.5 * dk, FMode::Low, 260.0, 0.7);
                self.set_noise(0.3, 60.0, 1.4 * dk, FMode::Low, 240.0, 0.7);
                self.set_click(
                    0.7 * (0.3 + 0.7 * s),
                    ms(30.0),
                    FMode::Low,
                    350.0 + 2200.0 * s * (0.5 + 0.5 * hard),
                    0.7,
                );
                self.life_min = (0.3 * sr) as u32;
            }
            (WAR, _) => {
                // Thunder: a far roll of thunder, rumbling as it passes.
                self.set_noise(1.0, 220.0, 3.2 * dk, FMode::Low, 700.0 * tr, 0.8);
                self.noise_f2.set(sr, FMode::Low, 900.0 * tr, 0.6);
                self.noise_sweep = 700.0 * tr;
                self.noise_sweep_end = 110.0 * tr;
                self.noise_sweep_k = kglide(0.9 / tick, sr);
                self.set_am(1, 0.0, 0.0, 0.75, 9.0, ms(40.0));
                // Mallet brings the first crack nearer.
                self.set_click(0.6 * s, ms(60.0), FMode::Band, 1200.0, 0.6);
                self.life_min = (0.25 * sr) as u32;
            }
            (SNARE, 3) => {
                // Plate: the eighties snare into a bright plate, gated.
                self.set_body(190.0 * tr, 1.4, ms(6.0), 0.35, 0.8);
                self.b2 = 0.35;
                self.b2_ratio = 1.75;
                self.b2_k = k60(0.25, sr);
                self.set_noise(
                    0.3 + 0.6 * s,
                    0.0,
                    0.7,
                    FMode::Band,
                    3600.0 * tr.sqrt() * (0.8 + 0.4 * hard),
                    0.5,
                );
                self.noise_f2.set(sr, FMode::High, 600.0, 0.7);
                let r = [
                    1.0, 1.31, 1.73, 2.08, 2.47, 2.95, 3.42, 4.11, 4.87, 5.6, 6.9, 8.3,
                ];
                for (i, ratio) in r.iter().enumerate() {
                    let t = 1.6 - 0.08 * i as f32;
                    self.add_mode(1100.0 * tr.sqrt() * ratio, 0.0, t, 1.4);
                }
                self.set_ex(0.0, ms(80.0), FMode::Band, 5500.0, 0.5);
                self.gate_hold = (0.26 * dk * sr) as u32;
                self.gate_k = k60(ms(14.0), sr);
                self.set_click(0.35, ms(4.0), FMode::High, 2500.0, 0.7);
            }
            (SNARE, _) => {
                // Dusty: a worn snare off an old record, crackle and all.
                self.set_body(172.0 * tr, 1.3, ms(6.0), 0.2 * dk, 0.8);
                self.sat = 0.5;
                self.b2 = 0.3;
                self.b2_ratio = 1.68;
                self.b2_k = k60(0.12 * dk, sr);
                self.set_noise(
                    0.3 + 0.6 * s,
                    0.0,
                    0.26 * dk,
                    FMode::Band,
                    2600.0 * tr.sqrt(),
                    0.6,
                );
                self.noise_f2.set(sr, FMode::High, 400.0, 0.7);
                self.post_f.set(sr, FMode::Low, 4200.0, 0.8);
                self.set_crackle(0.5, 90.0, 0.7 * dk, 1500.0);
                self.set_click(0.3, ms(5.0), FMode::Band, 1800.0, 0.8);
            }
            (CLAP, _) => {
                // Steam: a valve opens, pressure hisses out and rises.
                self.set_noise(1.0, 10.0, 0.55 * dk, FMode::Band, 1600.0 * tr, 0.9);
                self.noise_f2.set(sr, FMode::High, 900.0, 0.7);
                self.noise_sweep = 1600.0 * tr;
                self.noise_sweep_end = 6500.0 * tr;
                self.noise_sweep_k = kglide((0.05 + 0.2 * s) / tick, sr);
                self.set_am(1, 0.0, 0.0, 0.4, 60.0, ms(4.0));
                self.set_click(0.6, ms(4.0), FMode::Band, 2400.0, 1.0);
                self.life_min = (0.05 * sr) as u32;
            }
            (TOM_LO | TOM_HI, 3) => {
                // Synth: a cold synth tom, its pitch falling a long way.
                let f0 = if voice == TOM_LO { 92.0 } else { 150.0 } * tr;
                self.set_body(f0, 1.5 + 1.5 * s, ms(120.0), 0.7 * dk, 1.0);
                self.sat = 0.15;
                self.b2 = 0.15;
                self.b2_ratio = 1.5;
                self.b2_k = k60(0.25 * dk, sr);
                self.set_noise(0.3, 0.0, ms(50.0), FMode::Band, 3500.0, 0.6);
                self.set_click(0.25, ms(4.0), FMode::High, 3000.0, 0.7);
            }
            (TOM_LO | TOM_HI, _) => {
                // Slit: a hollow wooden slit drum, a tongue struck softly.
                let f0 = if voice == TOM_LO { 92.0 } else { 150.0 } * tr;
                let base = f0 * 1.6;
                let r = [1.0, 1.51, 2.69, 4.1];
                let g = [1.0, 0.45, 0.25, 0.1];
                let t = [0.6, 0.4, 0.22, 0.1];
                for i in 0..4 {
                    self.add_mode(base * r[i], g[i] * 0.8, t[i] * dk, 0.0);
                }
                // The hollow under the slit.
                self.set_body(base * 0.5, 1.05, ms(10.0), 0.3 * dk, 0.35);
                self.glide = 1.0 + 0.03 * s;
                self.glide_end = 1.0;
                self.glide_k = kglide(ms(40.0) / tick, sr);
                self.set_click(0.35 * (0.6 + 0.4 * hard), ms(4.0), FMode::Band, 1100.0, 0.8);
            }
            (FRAME, _) => {
                // Bodhran: goatskin and a tipper; the hand inside the skin
                // bends the tone up (Slap sets how far).
                let f0 = 92.0 * tr;
                let bend = 1.06 + 0.3 * s;
                self.set_body(f0 * bend, 1.0 / bend, ms(110.0), 0.5 * dk, 1.0);
                let r = [1.59, 2.14, 2.65];
                for (i, ratio) in r.iter().enumerate() {
                    self.add_mode(f0 * ratio, 0.18 - 0.05 * i as f32, 0.3 * dk, 0.0);
                }
                self.glide = 1.0;
                self.glide_end = bend;
                self.glide_k = kglide(ms(110.0) / tick, sr);
                self.set_click(0.55 * (0.6 + 0.4 * hard), ms(7.0), FMode::Band, 1300.0, 0.8);
                self.set_noise(0.2, 0.0, ms(20.0), FMode::Band, 2500.0, 0.8);
            }
            (HAT_C | HAT_O, _) => {
                // Dust: a worn hat, crushed and dulled, crackle in its tail.
                let open = voice == HAT_O;
                self.nsq = 6;
                for i in 0..6 {
                    self.sq_inc[i] = HAT_HZ[i] * tr * 0.92 / sr;
                    self.sq_ph[i] = (self.rng.next() * 0.5 + 0.5).fract();
                }
                self.sq = 1.0;
                self.sq_k = k60(if open { 0.75 } else { 0.08 } * dk, sr);
                self.sq_mix = 0.5 + 0.5 * s;
                self.sq_noise = 0.7;
                self.sq_f1.set(sr, FMode::Band, 8000.0 * tr.sqrt(), 0.8);
                self.sq_f2.set(sr, FMode::High, 5000.0 * tr.sqrt(), 0.7);
                self.crush_n = (sr / 16000.0).round().max(1.0) as u32;
                self.post_f.set(sr, FMode::Low, 11000.0, 0.7);
                let tail = if open { 0.8 } else { 0.15 };
                self.set_crackle(0.25, 60.0, tail * dk, 2500.0);
            }
            (METAL, 3) => {
                // Stone: slate struck with stone, dense and dead, a dull
                // thock under it.
                let f0 = 620.0 * tr;
                let r = [1.0, 1.43, 1.97, 2.61, 3.24, 4.05, 4.88, 6.1];
                let g = [1.0, 0.8, 0.7, 0.55, 0.45, 0.35, 0.3, 0.2];
                let t = [0.14, 0.11, 0.09, 0.08, 0.06, 0.05, 0.04, 0.03];
                for i in 0..8 {
                    self.add_mode(f0 * r[i], g[i] * 0.5, t[i] * dk, 0.0);
                }
                self.set_body(170.0 * tr, 1.3, ms(4.0), 0.09 * dk, 0.6);
                self.set_noise(0.35, 0.0, ms(30.0), FMode::Band, 2500.0, 0.5);
                self.set_click(
                    0.4 + 0.6 * s * (0.5 + 0.5 * hard),
                    ms(5.0),
                    FMode::High,
                    3000.0,
                    0.7,
                );
            }
            (METAL, _) => {
                // Scrape: metal dragged over metal, catching and sliding.
                let f0 = 310.0 * tr;
                let r = [1.0, 1.58, 2.31, 2.33, 3.7, 4.95, 6.2, 7.9, 9.6, 11.8];
                for (i, ratio) in r.iter().enumerate() {
                    let t = (1.3 - 0.1 * i as f32) * dk;
                    self.add_mode(f0 * ratio, 0.0, t, 1.3 / (1.0 + 0.1 * i as f32));
                }
                let att = 0.04 + 0.25 * s;
                self.set_ex(att, 0.8 * dk, FMode::Band, 3500.0, 0.6);
                self.set_am(3, 0.0, 0.0, 0.85, 35.0, ms(3.0));
                self.set_noise(0.15, att * 1000.0, 0.7 * dk, FMode::Band, 5000.0, 0.7);
                self.glide = 1.0;
                self.glide_end = 0.95;
                self.glide_k = kglide(0.5 / tick, sr);
                self.life_min = ((att + 0.1) * sr) as u32;
            }
            (CHAIN, 3) => {
                // Antler: bones and antlers on a cord, shaken in bursts.
                self.events = Events::Rattle;
                self.noise_f.set(sr, FMode::Band, 1200.0 * tr, 0.8);
                self.ev_rate = (120.0 + 300.0 * s) / sr;
                self.ev_rate_k = k60(0.9 * dk, sr);
                self.ev_lo = 480.0 * tr;
                self.ev_hi = 1900.0 * tr;
                self.ev_t60 = 0.05;
                self.shake_inc = 6.5 / sr;
                self.grain_lvl = 0.3;
                self.grain_k = k60(ms(2.5), sr);
                self.set_click(0.45, ms(5.0), FMode::Band, 1100.0, 0.8);
                // Quiet between the shakes, but not over.
                self.life_min = (0.6 * dk * sr) as u32;
            }
            (CHAIN, _) => {
                // Brush: wire brushes swirled on a snare skin (Density sets
                // the speed of the swirl).
                self.set_noise(0.8, 60.0, 1.8 * dk, FMode::Band, 4200.0 * tr, 0.5);
                self.noise_f2.set(sr, FMode::High, 1500.0, 0.7);
                self.set_am(1, 0.7, 1.5 + 2.5 * s, 0.3, 25.0, ms(8.0));
                self.life_min = (0.1 * sr) as u32;
            }
            (GONG, 3) => {
                // Roll: soft mallets rolled on a tam-tam, swelling and
                // fading like far thunder (Swell sets the crescendo).
                let f0 = 72.0 * tr;
                let r = [
                    1.0, 1.47, 1.93, 2.52, 2.81, 3.36, 3.89, 4.47, 5.12, 5.93, 6.71, 7.8,
                ];
                let t = [7.0, 6.5, 6.0, 5.5, 5.0, 4.5, 4.0, 3.6, 3.2, 2.8, 2.5, 2.2];
                for i in 0..12 {
                    self.add_mode(f0 * r[i], 0.0, t[i] * dk, 0.0);
                }
                let att = 0.8 + 1.6 * s;
                self.events = Events::Roll;
                self.ev_rate = (12.0 + 10.0 * s) / sr;
                self.ev_att = (att * sr) as u32;
                self.ev_rate_k = k60(1.5 * dk, sr);
                self.grain_lvl = 0.3;
                self.grain_k = k60(ms(12.0), sr);
                self.noise_f.set(sr, FMode::Low, 300.0, 0.7);
                self.glide = 1.0;
                self.glide_end = 0.99;
                self.glide_k = kglide(3.0 / tick, sr);
                self.life_min = ((att + 0.5) * sr) as u32;
            }
            (GONG, _) => {
                // Temple: a great bronze bowl struck with a padded mallet;
                // Swell adds a hum rising under it.
                let f0 = 147.0 * tr;
                let r = [1.0, 1.003, 2.74, 2.752, 5.21, 5.23, 8.42];
                let g = [1.0, 0.85, 0.5, 0.45, 0.25, 0.2, 0.08];
                let t = [12.0, 12.0, 7.0, 7.0, 4.0, 4.0, 2.2];
                for i in 0..7 {
                    let drive = if i < 2 { 0.5 * s } else { 0.0 };
                    self.add_mode(f0 * r[i], g[i] * 0.5, t[i] * dk, drive);
                }
                if s > 0.01 {
                    let att = 0.5 + 1.5 * s;
                    self.set_ex(att, 3.0 * dk + att, FMode::Low, 600.0, 0.7);
                    self.life_min = ((att + 0.2) * sr) as u32;
                }
                self.set_click(0.3 * (0.6 + 0.4 * hard), ms(12.0), FMode::Low, 900.0, 0.7);
            }
            _ => {}
        }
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
    fn event(&mut self, strength: f32) {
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
