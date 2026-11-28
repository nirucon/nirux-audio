//! The media: what carries the sound, each with its own band, movement,
//! nonlinearity and generated noise bed.
//!
//! - Vinyl (33 rpm): warp wow at the turn rate, a dulling top with Age,
//!   groove distortion on the highs, a narrowing stereo image; crackle,
//!   pops, a little hiss and rumble.
//! - Shellac (78 rpm, gramophone): mono, 160 Hz to 5 kHz with horn
//!   resonances, heavy distortion, faster wow; dense frying surface noise
//!   that swishes with each turn.
//! - AM Radio: a broadcast compressor, a medium-wave band, slow fading
//!   with the receiver's AGC lifting the static as the signal fades,
//!   crashes, a heterodyne whistle and mains buzz.
//! - Shortwave: a narrow band, multipath (a moving comb, the selective
//!   fading), a mistuned single-sideband frequency shift that wanders
//!   (Drift), deep fading, static crashes and sliding whistles.
//! - Codec: a low bit-rate voice/music codec without its latency: eight
//!   sub-bands whose levels are quantised per 20 ms frame (the warble),
//!   bands under the masking threshold vanish (the holes and birdies),
//!   lost packets are concealed by repeating the last frame (the robot),
//!   and bit errors click.
//! - Film: an optical soundtrack: the Academy-like roll-off, hard optical
//!   clipping, sprocket and frame flutter; projector clatter at 24 frames
//!   a second, dust pops, hum and grain hiss.
//! - VHS: the linear audio track: head bump, a top that dulls with Age,
//!   flutter; bright hiss, the 50 Hz head-switching buzz and the 15.6 kHz
//!   line whine of the set.
//!
//! Amount moves every filter, curve and depth from wide open (0 %) to the
//! full medium (100 %); the noise bed has its own level (Noise).
use crate::dsp::*;
use crate::params::*;
use niruaudio::dsp::{db_to_gain, Noise, Shape};
use std::f32::consts::TAU;

/// Controls for a sub-block, all 0..1 except `band` (-1..1) and `noise`
/// (a linear gain, 0 when off).
#[derive(Clone, Copy, Debug, Default)]
pub struct MedCtl {
    pub a: f32,
    pub age: f32,
    pub drift: f32,
    pub band: f32,
    pub noise: f32,
    /// The noise follower's gain 0..1 at the end of the sub-block (1 in
    /// the Always mode); the bed ramps to it per sample.
    pub follow: f32,
}

/// Level corrections per medium (measured, see the tests).
const MAKEUP_DB: [f32; 8] = [0.0, -0.3, 1.1, 2.5, 6.5, 0.8, 0.1, 0.4];

/// Codec sub-band centres.
const BANDS: [f32; 8] = [150.0, 300.0, 600.0, 1200.0, 2400.0, 4800.0, 9000.0, 14000.0];

struct Spec {
    hp: f32,
    hp_st: u8,
    lp: f32,
    lp_st: u8,
    b1: (f32, f32, f32),
    b2: (f32, f32, f32),
    low_shelf: (f32, f32),
    sat: f32,
    /// Wow: rate in Hz and peak speed deviation at full Drift.
    wow: (f32, f32),
    /// Flutter: rate and deviation at full Drift.
    flutter: (f32, f32),
    /// How much of the wow is random rather than periodic.
    random: f32,
}

fn spec(kind: usize, t: f32, bw: f32) -> Spec {
    let none = (1000.0, 1.0, 0.0);
    match kind {
        M_VINYL => Spec {
            hp: 22.0 / bw,
            hp_st: 1,
            lp: (18000.0 - 12000.0 * t) * bw,
            lp_st: 2,
            b1: none,
            b2: none,
            low_shelf: (110.0, 1.5),
            sat: 0.0,
            wow: (0.5556, 0.005),
            flutter: (0.0, 0.0),
            random: 0.25,
        },
        M_SHELLAC => Spec {
            hp: 160.0 / bw,
            hp_st: 2,
            lp: (5200.0 - 2000.0 * t) * bw,
            lp_st: 2,
            b1: (750.0, 1.4, 4.0),
            b2: (2300.0, 2.0, 5.0),
            low_shelf: (200.0, 0.0),
            sat: 0.8 + 1.2 * t,
            wow: (1.3, 0.007),
            flutter: (0.0, 0.0),
            random: 0.3,
        },
        M_AM => Spec {
            hp: 120.0 / bw,
            hp_st: 2,
            lp: (4600.0 - 1400.0 * t) * bw,
            lp_st: 2,
            b1: (1600.0, 1.0, 2.0),
            b2: none,
            low_shelf: (200.0, 0.0),
            sat: 0.4 + 0.4 * t,
            wow: (0.0, 0.0),
            flutter: (0.0, 0.0),
            random: 0.0,
        },
        M_SHORTWAVE => Spec {
            hp: 330.0 / bw,
            hp_st: 2,
            lp: (2900.0 - 700.0 * t) * bw,
            lp_st: 2,
            b1: (1200.0, 0.9, 3.0),
            b2: none,
            low_shelf: (200.0, 0.0),
            sat: 0.6 + 0.6 * t,
            wow: (0.0, 0.0),
            flutter: (0.0, 0.0),
            random: 0.0,
        },
        M_CODEC => Spec {
            hp: 40.0 / bw,
            hp_st: 1,
            lp: (11000.0 - 7500.0 * t) * bw,
            lp_st: 2,
            b1: none,
            b2: none,
            low_shelf: (200.0, 0.0),
            sat: 0.0,
            wow: (0.0, 0.0),
            flutter: (0.0, 0.0),
            random: 0.0,
        },
        M_FILM => Spec {
            hp: 70.0 / bw,
            hp_st: 2,
            lp: (7500.0 - 3500.0 * t) * bw,
            lp_st: 2,
            b1: (2600.0, 0.8, -2.0),
            b2: (160.0, 1.0, 1.5),
            low_shelf: (200.0, 0.0),
            sat: 1.0 + 1.0 * t,
            wow: (1.7, 0.002),
            flutter: (24.0, 0.0012),
            random: 0.7,
        },
        M_VHS => Spec {
            hp: 90.0 / bw,
            hp_st: 1,
            lp: (10000.0 - 5000.0 * t) * bw,
            lp_st: 2,
            b1: (180.0, 0.8, 1.5),
            b2: none,
            low_shelf: (200.0, 0.0),
            sat: 0.5 + 0.5 * t,
            wow: (0.9, 0.002),
            flutter: (6.3, 0.003),
            random: 0.5,
        },
        _ => Spec {
            hp: 10.0,
            hp_st: 0,
            lp: 20000.0,
            lp_st: 0,
            b1: none,
            b2: none,
            low_shelf: (200.0, 0.0),
            sat: 0.0,
            wow: (0.0, 0.0),
            flutter: (0.0, 0.0),
            random: 0.0,
        },
    }
}

/// Whether a medium is mono.
pub fn is_mono(kind: usize) -> bool {
    !matches!(kind, M_OFF | M_VINYL | M_CODEC)
}

/// The turn, frame or reel rate of the mechanism (for the display).
pub fn mechanism_hz(kind: usize) -> f32 {
    match kind {
        M_VINYL => 0.5556,
        M_SHELLAC => 1.3,
        M_FILM => 24.0,
        M_VHS => 0.45,
        _ => 0.25,
    }
}

pub struct Medium {
    pub kind: usize,
    sr: f32,
    seed: u32,
    hp: [Edge; 2],
    lp: [Edge; 2],
    b1: [Bell; 2],
    b2: [Bell; 2],
    shelf: [Bell; 2],
    groove: [Lp1; 2],
    wow: [Line; 2],
    wow_phase: f32,
    flutter_phase: f32,
    wow_rand: Drift,
    // Per sub-block derived values.
    sat: f32,
    groove_g: f32,
    width: f32,
    wow_d: f32,
    flutter_d: f32,
    wow_inc: f32,
    flutter_inc: f32,
    random: f32,
    makeup: f32,
    // Radio.
    comp_env: Env,
    comp_now: f32,
    delay_now: f32,
    comp_e: f32,
    fade: Drift,
    pub fade_now: f32,
    fade_depth: f32,
    mp: Line,
    mp_drift: Drift,
    mp_g: f32,
    mp_d: f32,
    hil: Hilbert,
    rot: (f32, f32),
    rot_step: (f32, f32),
    shift_drift: Drift,
    pub shift_hz: f32,
    // Codec.
    bands: [Bank8; 2],
    gain: [[f32; 8]; 2],
    target: [[f32; 8]; 2],
    energy: [[f32; 8]; 2],
    frame_pos: usize,
    frame_len: usize,
    last_frame: [Vec<f32>; 2],
    cur_frame: [Vec<f32>; 2],
    lost: bool,
    lost_run: u32,
    pub lost_history: u32,
    gain_k: f32,
    sev: f32,
    pub band_gains: [f32; 8],
    // Noise.
    rng: Noise,
    crackle: [Crackle; 2],
    hiss: [Svf; 2],
    hiss_lp: [Lp1; 2],
    rumble: [Lp1; 2],
    hum_phase: f32,
    whistle_phase: [f32; 2],
    whistle: [Drift; 2],
    burst: Drift,
    burst_now: f32,
    clatter: Svf,
    clatter_hit: f32,
    buzz_lp: Lp1,
    tick_phase: f32,
    whine_phase: f32,
    noise_gain: f32,
    /// The follower's gain at the end of the last sub-block (< 0: none
    /// yet, start at the new one).
    follow: f32,
    age: f32,
    designed: [f32; 4],
    /// The mechanism's position 0..1 (for the display).
    pub phase: f32,
}

impl Medium {
    pub fn new(sr: f32, seed: u32) -> Self {
        let wow_len = ((sr * 0.02) as usize).next_power_of_two();
        let frame_len = ((sr * 0.02) as usize).max(64);
        let mut bands = [Bank8::default(); 2];
        for b in bands.iter_mut() {
            b.set(sr, &BANDS, 1.2);
        }
        let mut m = Medium {
            kind: M_OFF,
            seed,
            sr,
            hp: [Edge::default(); 2],
            lp: [Edge::default(); 2],
            b1: [Bell::default(); 2],
            b2: [Bell::default(); 2],
            shelf: [Bell::default(); 2],
            groove: [Lp1::default(); 2],
            wow: [Line::new(wow_len), Line::new(wow_len)],
            wow_phase: 0.0,
            flutter_phase: 0.0,
            wow_rand: Drift::new(seed ^ 0x77),
            sat: 0.0,
            groove_g: 1.0,
            width: 1.0,
            wow_d: 0.0,
            flutter_d: 0.0,
            wow_inc: 0.0,
            flutter_inc: 0.0,
            random: 0.0,
            makeup: 1.0,
            comp_env: Env::new(sr, 3.0, 250.0),
            comp_now: 1.0,
            delay_now: 0.0,
            comp_e: 0.0,
            fade: Drift::new(seed ^ 0x99),
            fade_now: 1.0,
            fade_depth: 0.0,
            mp: Line::new(((sr * 0.006) as usize).next_power_of_two()),
            mp_drift: Drift::new(seed ^ 0x3131),
            mp_g: 0.0,
            mp_d: 1.0,
            hil: Hilbert::default(),
            rot: (1.0, 0.0),
            rot_step: (1.0, 0.0),
            shift_drift: Drift::new(seed ^ 0x5151),
            shift_hz: 0.0,
            bands,
            gain: [[1.0; 8]; 2],
            target: [[1.0; 8]; 2],
            energy: [[0.0; 8]; 2],
            frame_pos: 0,
            frame_len,
            last_frame: [vec![0.0; frame_len], vec![0.0; frame_len]],
            cur_frame: [vec![0.0; frame_len], vec![0.0; frame_len]],
            lost: false,
            lost_run: 0,
            lost_history: 0,
            gain_k: niruaudio::dsp::time_coef(sr, 1.5),
            sev: 0.0,
            band_gains: [1.0; 8],
            rng: Noise::new(seed ^ 0xabcd),
            crackle: [Crackle::new(sr, seed ^ 0x11), Crackle::new(sr, seed ^ 0x22)],
            hiss: [Svf::default(); 2],
            hiss_lp: [Lp1::default(); 2],
            rumble: [Lp1::default(); 2],
            hum_phase: 0.0,
            whistle_phase: [0.0; 2],
            whistle: [Drift::new(seed ^ 0x4444), Drift::new(seed ^ 0x5555)],
            burst: Drift::new(seed ^ 0x6666),
            burst_now: 0.0,
            clatter: Svf::default(),
            clatter_hit: 0.0,
            buzz_lp: Lp1::default(),
            tick_phase: 0.0,
            whine_phase: 0.0,
            noise_gain: 0.0,
            follow: -1.0,
            age: 0.0,
            designed: [-1.0; 4],
            phase: 0.0,
        };
        for g in m.groove.iter_mut() {
            g.set(sr, 4000.0);
        }
        for r in m.rumble.iter_mut() {
            r.set(sr, 28.0);
        }
        m.clatter.set(sr, 1800.0, 4.0);
        m.buzz_lp.set(sr, 3500.0);
        m
    }

    /// Change the medium; the state starts clean.
    pub fn set_kind(&mut self, kind: usize) {
        self.kind = kind;
        self.designed = [-1.0; 4];
        self.reset();
        let sr = self.sr;
        let (hf, hq) = match kind {
            M_SHELLAC => (3000.0, 0.6),
            M_AM => (2000.0, 0.5),
            M_SHORTWAVE => (1500.0, 0.4),
            M_FILM => (3000.0, 0.5),
            _ => (6000.0, 0.5),
        };
        for (h, l) in self.hiss.iter_mut().zip(self.hiss_lp.iter_mut()) {
            h.set(sr, hf, hq);
            l.set(sr, if kind == M_VHS { 2500.0 } else { 9000.0 });
        }
    }

    pub fn reset(&mut self) {
        // Every random source starts again from its seed: a render from
        // the start sounds the same every time.
        let (seed, sr) = (self.seed, self.sr);
        self.wow_rand = Drift::new(seed ^ 0x77);
        self.fade = Drift::new(seed ^ 0x99);
        self.mp_drift = Drift::new(seed ^ 0x3131);
        self.shift_drift = Drift::new(seed ^ 0x5151);
        self.rng = Noise::new(seed ^ 0xabcd);
        self.crackle = [Crackle::new(sr, seed ^ 0x11), Crackle::new(sr, seed ^ 0x22)];
        self.whistle = [Drift::new(seed ^ 0x4444), Drift::new(seed ^ 0x5555)];
        self.burst = Drift::new(seed ^ 0x6666);
        self.wow_phase = 0.0;
        self.flutter_phase = 0.0;
        self.hum_phase = 0.0;
        self.whistle_phase = [0.0; 2];
        self.tick_phase = 0.0;
        self.whine_phase = 0.0;
        self.phase = 0.0;
        self.follow = -1.0;
        for c in 0..2 {
            self.hp[c].reset();
            self.lp[c].reset();
            self.b1[c].reset();
            self.b2[c].reset();
            self.shelf[c].reset();
            self.groove[c].z = 0.0;
            self.wow[c].clear();
            self.crackle[c].reset();
            self.hiss[c].reset();
            self.hiss_lp[c].z = 0.0;
            self.rumble[c].z = 0.0;
            self.bands[c].reset();
            self.gain[c] = [1.0; 8];
            self.target[c] = [1.0; 8];
            self.energy[c] = [0.0; 8];
            self.last_frame[c].fill(0.0);
            self.cur_frame[c].fill(0.0);
        }
        self.mp.clear();
        self.hil.reset();
        self.rot = (1.0, 0.0);
        self.comp_env.v = 0.0;
        self.comp_now = 1.0;
        self.delay_now = 0.0;
        self.frame_pos = 0;
        self.lost = false;
        self.lost_run = 0;
        self.lost_history = 0;
        self.clatter.reset();
        self.clatter_hit = 0.0;
        self.buzz_lp.z = 0.0;
        self.fade_now = 1.0;
    }

    /// Per sub-block: filters, depths and levels from the controls.
    fn update(&mut self, c: &MedCtl, n: usize) {
        let sr = self.sr;
        let kind = self.kind;
        let a = c.a;
        let t = c.age;
        let key = [a, t, c.band, 0.0];
        let moved = key
            .iter()
            .zip(self.designed.iter())
            .any(|(x, y)| (x - y).abs() > 0.002);
        let s = spec(kind, t, (c.band * 0.8).exp2());
        if moved {
            self.designed = key;
            let top = sr * 0.45;
            let hp = toward(10.0, s.hp.clamp(10.0, 2000.0), a);
            let lp = toward(top.min(21000.0), s.lp.clamp(800.0f32.min(top), top), a);
            for ch in 0..2 {
                self.hp[ch].design(Shape::HighPass, sr, hp, if a > 0.0 { s.hp_st } else { 0 });
                self.lp[ch].design(Shape::LowPass, sr, lp, if a > 0.0 { s.lp_st } else { 0 });
                self.b1[ch].design(sr, s.b1.0, s.b1.1, s.b1.2 * a);
                self.b2[ch].design(sr, s.b2.0, s.b2.1, s.b2.2 * a);
                self.shelf[ch].design_shape(
                    Shape::LowShelf,
                    sr,
                    s.low_shelf.0,
                    0.7,
                    s.low_shelf.1 * a,
                );
            }
        }
        self.sat = s.sat * a;
        self.groove_g = 1.0 + 8.0 * t * a * if kind == M_VINYL { 1.0 } else { 0.0 };
        self.width = if kind == M_VINYL {
            1.0 - 0.6 * t * a
        } else {
            1.0
        };
        let d = c.drift * a;
        self.wow_d = if s.wow.0 > 0.0 {
            s.wow.1 * d * sr / (TAU * s.wow.0)
        } else {
            0.0
        };
        self.flutter_d = if s.flutter.0 > 0.0 {
            s.flutter.1 * d * sr / (TAU * s.flutter.0)
        } else {
            0.0
        };
        self.wow_inc = s.wow.0 / sr;
        self.flutter_inc = s.flutter.0 / sr;
        self.random = s.random;
        let nn = n as u32;
        let sub_k = 1.0 - (-(n as f32) / (0.4 * sr)).exp();
        let rv = self.wow_rand.tick_n(nn, (sr * 0.7) as u32, sub_k);
        self.wow_rand.v = rv;
        self.makeup = db_to_gain(MAKEUP_DB[kind] * a);
        // Radio.
        self.comp_e = if matches!(kind, M_AM | M_SHORTWAVE) {
            0.7 * a
        } else {
            0.0
        };
        let (fade_period, depth) = match kind {
            M_AM => (1.6, 0.55),
            M_SHORTWAVE => (0.7, 0.85),
            _ => (1.0, 0.0),
        };
        let fk = 1.0 - (-(n as f32) / (fade_period * 0.5 * sr)).exp();
        let fv = self.fade.tick_n(nn, (sr * fade_period) as u32, fk);
        self.fade_depth = depth * c.drift * a;
        let u = 0.5 + 0.5 * fv;
        self.fade_now = 1.0 - self.fade_depth * u * u;
        if kind == M_SHORTWAVE {
            let mk = 1.0 - (-(n as f32) / (1.2 * sr)).exp();
            let mv = self.mp_drift.tick_n(nn, (sr * 2.5) as u32, mk);
            self.mp_d = sr * (0.0006 + 0.0018 * (0.5 + 0.5 * mv));
            self.mp_g = (0.35 + 0.4 * t) * a;
            let sk = 1.0 - (-(n as f32) / (0.9 * sr)).exp();
            let sv = self.shift_drift.tick_n(nn, (sr * 2.0) as u32, sk);
            self.shift_hz = a * (c.drift * 55.0 * sv + t * 12.0);
            let w = TAU * self.shift_hz / sr;
            self.rot_step = (w.cos(), w.sin());
            // Keep the phasor on the unit circle.
            let m = (self.rot.0 * self.rot.0 + self.rot.1 * self.rot.1).sqrt();
            if m > 0.0 {
                self.rot = (self.rot.0 / m, self.rot.1 / m);
            }
        } else {
            self.shift_hz = 0.0;
        }
        self.sev = t * a;
        // Noise.
        self.noise_gain = c.noise;
        if matches!(kind, M_AM | M_SHORTWAVE) {
            // The receiver's AGC lifts the static as the signal fades.
            self.noise_gain *= 1.0 + 2.5 * (1.0 - self.fade_now);
        }
        self.age = t;
        let bk = 1.0 - (-(n as f32) / (0.15 * sr)).exp();
        self.burst_now = self.burst.tick_n(nn, (sr * 0.4) as u32, bk);
        for w in self.whistle.iter_mut() {
            w.tick_n(nn, (sr * 1.5) as u32, sub_k);
        }
    }

    #[inline]
    fn sat_curve(&self, x: f32) -> f32 {
        if self.sat <= 0.001 {
            return x;
        }
        let g = 1.0 + 3.0 * self.sat;
        // A little even order for warmth (the DC goes in the high-pass).
        tanh_fast(g * x) / g * (1.0 + 0.25 * self.sat) + 0.08 * self.sat * x * x
    }

    /// The codec on one channel, one sample.
    #[inline]
    fn codec(&mut self, ch: usize, y: f32) -> f32 {
        let k = self.gain_k;
        let mut v = [0.0f32; 8];
        self.bands[ch].bp(y, &mut v);
        let (e, g, t) = (&mut self.energy[ch], &mut self.gain[ch], &self.target[ch]);
        let mut add = [0.0f32; 8];
        for b in 0..8 {
            e[b] += v[b] * v[b];
            g[b] += (t[b] - g[b]) * k;
            add[b] = (g[b] - 1.0) * v[b];
        }
        let acc = y + add.iter().sum::<f32>();
        let pos = self.frame_pos;
        let out = if self.lost {
            let edge = (0.002 * self.sr).max(1.0);
            let w = (pos as f32 / edge)
                .min((self.frame_len - pos) as f32 / edge)
                .min(1.0);
            let plc = self.last_frame[ch][pos] * 0.8f32.powi(self.lost_run as i32);
            acc + (plc - acc) * w
        } else {
            acc
        };
        self.cur_frame[ch][pos] = out;
        out
    }

    /// The end of a codec frame: new band gains and packet fate.
    fn codec_frame(&mut self, nch: usize) {
        let sev = self.sev;
        let len = self.frame_len as f32;
        let mut lmax = -200.0f32;
        let mut lev = [[-200.0f32; 8]; 2];
        for ch in 0..nch {
            for b in 0..8 {
                let e = self.energy[ch][b] / len;
                lev[ch][b] = 10.0 * (e + 1e-14).log10();
                lmax = lmax.max(lev[ch][b]);
                self.energy[ch][b] = 0.0;
            }
        }
        let thr = lmax - (42.0 - 30.0 * sev);
        let step = 1.0 + 8.0 * sev;
        let p_drop = 0.25 * sev * sev.sqrt();
        for ch in 0..nch {
            for b in 0..8 {
                let l = lev[ch][b];
                let g = if sev <= 0.001 {
                    1.0
                } else if l < thr || l < -80.0 || rand01(&mut self.rng) < p_drop {
                    0.0
                } else {
                    let q = (l / step).round() * step;
                    db_to_gain(q - l).clamp(0.3, 2.0)
                };
                self.target[ch][b] = g;
            }
        }
        for b in 0..8 {
            self.band_gains[b] = self.target[0][b];
        }
        if !self.lost {
            for ch in 0..nch {
                std::mem::swap(&mut self.last_frame[ch], &mut self.cur_frame[ch]);
            }
        }
        let p_loss = 0.3 * sev.powf(1.6);
        self.lost = lmax > -90.0 && rand01(&mut self.rng) < p_loss;
        self.lost_run = if self.lost { self.lost_run + 1 } else { 0 };
        self.lost_history = (self.lost_history << 1) | self.lost as u32;
    }

    /// One sample of the medium's noise bed (unscaled), channel `ch`.
    #[inline]
    fn noise_bed(&mut self, ch: usize) -> f32 {
        let sr = self.sr;
        let t = self.age;
        let ps = 1.0 / sr;
        let white = self.rng.next();
        match self.kind {
            M_VINYL => {
                let k = self.crackle[ch].next(
                    (3.0 + 120.0 * t * t.sqrt()) * ps,
                    0.25 * (0.4 + 0.6 * t),
                    (0.08 + 1.2 * t * t) * ps,
                    0.35,
                );
                let hiss = self.hiss_lp[ch].tick(white) * 0.004 * (0.5 + t);
                let rumble = self.rumble[ch].tick(white) * 0.25 * (0.4 + t);
                k + hiss + rumble
            }
            M_SHELLAC => {
                let k = self.crackle[ch].next(
                    (1500.0 + 2500.0 * t) * ps,
                    0.06,
                    (0.5 + 3.0 * t) * ps,
                    0.3,
                );
                let swish = 1.0 + 0.5 * (TAU * self.phase).sin() + 0.3 * self.burst_now;
                let hiss = self.hiss[ch].bp(white) * 0.03 * (0.6 + t) * swish;
                let rumble = self.rumble[ch].tick(white) * 0.3;
                k + hiss + rumble
            }
            M_AM | M_SHORTWAVE => {
                let sw = self.kind == M_SHORTWAVE;
                let hiss = self.hiss[ch].bp(white) * if sw { 0.03 } else { 0.015 } * (0.5 + t);
                let burst = (self.burst_now - 0.2).max(0.0);
                let k = self.crackle[ch].next(
                    (5.0 + 600.0 * burst * (0.3 + t)) * ps,
                    if sw { 0.35 } else { 0.25 },
                    0.0,
                    0.0,
                );
                let mut tones = 0.0;
                if ch == 0 {
                    let (f0, f1) = if sw {
                        (
                            900.0 + 700.0 * self.whistle[0].v,
                            1900.0 + 500.0 * self.whistle[1].v,
                        )
                    } else {
                        (3150.0 + 25.0 * self.whistle[0].v, 0.0)
                    };
                    self.whistle_phase[0] = (self.whistle_phase[0] + f0 * ps).fract();
                    self.whistle_phase[1] = (self.whistle_phase[1] + f1 * ps).fract();
                    let amp = if sw { 0.008 } else { 0.004 } * (0.3 + t);
                    tones = amp
                        * ((TAU * self.whistle_phase[0]).sin()
                            + if sw {
                                (TAU * self.whistle_phase[1]).sin()
                            } else {
                                0.0
                            });
                    self.hum_phase = (self.hum_phase + 50.0 * ps).fract();
                    let h = (TAU * self.hum_phase).sin();
                    // A buzzing hum: rich in harmonics.
                    tones += 0.004 * (0.3 + t) * (h * h * h * h * h);
                }
                hiss + k + tones
            }
            M_CODEC => self.crackle[ch].next((0.3 + 8.0 * t) * ps, 0.25, 0.0, 0.0),
            M_FILM => {
                let hiss = self.hiss[ch].bp(white) * 0.012 * (0.5 + t);
                let k =
                    self.crackle[ch].next((1.0 + 12.0 * t) * ps, 0.3, (0.2 + 2.0 * t) * ps, 0.25);
                let mut mech = 0.0;
                if ch == 0 {
                    self.tick_phase += 24.0 * ps;
                    if self.tick_phase >= 1.0 {
                        self.tick_phase -= 1.0;
                        self.clatter_hit = 0.03 * (0.5 + 0.5 * rand01(&mut self.rng));
                    }
                    let hit = self.clatter_hit;
                    self.clatter_hit = 0.0;
                    mech = self.clatter.bp(hit * 40.0) * (0.4 + t);
                    self.hum_phase = (self.hum_phase + 50.0 * ps).fract();
                    mech += 0.003 * (TAU * self.hum_phase).sin();
                }
                hiss + k + mech
            }
            M_VHS => {
                let hiss = (white - self.hiss_lp[ch].tick(white)) * 0.012 * (0.6 + t);
                let mut mech = 0.0;
                if ch == 0 {
                    self.tick_phase += 50.0 * ps;
                    let hit = if self.tick_phase >= 1.0 {
                        self.tick_phase -= 1.0;
                        0.5
                    } else {
                        0.0
                    };
                    mech = self.buzz_lp.tick(hit) * 0.25 * (0.3 + t);
                    if sr > 36000.0 {
                        self.whine_phase = (self.whine_phase + 15625.0 * ps).fract();
                        mech += 0.0015 * (0.3 + t) * (TAU * self.whine_phase).sin();
                    }
                }
                let k = self.crackle[ch].next(0.5 * t * ps, 0.2, 0.0, 0.0);
                hiss + mech + k
            }
            _ => 0.0,
        }
    }

    /// Process a sub-block in place.
    pub fn process(&mut self, c: &MedCtl, l: &mut [f32], r: &mut [f32]) {
        if self.kind == M_OFF {
            return;
        }
        let n = l.len();
        self.update(c, n);
        let mono = is_mono(self.kind);
        let nch = if mono { 1 } else { 2 };
        let ng = self.noise_gain;
        // The follower's gain in a straight line over the sub-block.
        let mut fg = if self.follow < 0.0 {
            c.follow
        } else {
            self.follow
        };
        let fg_step = (c.follow - fg) / n as f32;
        self.follow = c.follow;
        let bed = ng > 0.0 && (fg > 0.0 || c.follow > 0.0);
        let kind = self.kind;
        let hz = mechanism_hz(kind);
        // Movement: the delay at the end of the sub-block, reached in a
        // straight line (wow and flutter are far slower than a sub-block).
        let moving = self.wow_d > 0.0 || self.flutter_d > 0.0 || self.delay_now > 0.0;
        let mut delay = self.delay_now;
        let mut d_step = 0.0;
        if moving {
            self.wow_phase = (self.wow_phase + self.wow_inc * n as f32).fract();
            self.flutter_phase = (self.flutter_phase + self.flutter_inc * n as f32).fract();
            let p = TAU * self.wow_phase;
            let per = 0.8 * p.sin() + 0.2 * (2.0 * p + 1.0).sin();
            let m = per * (1.0 - self.random) + self.wow_rand.v * self.random;
            let f = (TAU * self.flutter_phase).sin();
            let end = self.wow_d * (1.0 + m) + self.flutter_d * (1.0 + f);
            d_step = (end - delay) / n as f32;
            self.delay_now = end;
        }
        // Radio: the transmitter's compressor sees the mono sum; its gain
        // moves in a straight line to the value for this sub-block.
        let mut comp = self.comp_now;
        let mut c_step = 0.0;
        if self.comp_e > 0.0 {
            for i in 0..n {
                let x = if mono { 0.5 * (l[i] + r[i]) } else { l[i] };
                self.comp_env.tick(x);
            }
            let e = self.comp_env.v.max(0.06);
            let target = (0.25 / e).powf(self.comp_e);
            c_step = (target - comp) / n as f32;
            self.comp_now = target;
        } else {
            comp = 1.0;
            self.comp_now = 1.0;
        }
        for i in 0..n {
            let mut x = if mono {
                [0.5 * (l[i] + r[i]), 0.0]
            } else {
                [l[i], r[i]]
            };
            delay += d_step;
            comp += c_step;
            for (ch, v) in x.iter_mut().enumerate().take(nch) {
                let mut y = *v;
                if moving {
                    self.wow[ch].push(y);
                    y = self.wow[ch].read(delay);
                }
                y *= comp;
                if self.groove_g > 1.0 {
                    let h = y - self.groove[ch].tick(y);
                    y = y - h + tanh_fast(h * self.groove_g) / self.groove_g;
                }
                y = self.sat_curve(y);
                y = self.hp[ch].tick(y);
                y = self.lp[ch].tick(y);
                y = self.b1[ch].tick(y);
                y = self.b2[ch].tick(y);
                y = self.shelf[ch].tick(y);
                if kind == M_CODEC {
                    y = self.codec(ch, y);
                }
                *v = y;
            }
            if kind == M_SHORTWAVE {
                let y = x[0];
                self.mp.push(y);
                let y = (y + self.mp_g * self.mp.read(self.mp_d)) / (1.0 + 0.5 * self.mp_g);
                let (re, im) = self.hil.tick(y);
                let (c0, s0) = self.rot;
                let (dc, ds) = self.rot_step;
                self.rot = (c0 * dc - s0 * ds, c0 * ds + s0 * dc);
                x[0] = re * c0 + im * s0;
            }
            if kind == M_CODEC {
                self.frame_pos += 1;
                if self.frame_pos >= self.frame_len {
                    self.frame_pos = 0;
                    self.codec_frame(nch);
                }
            }
            let g = self.makeup * self.fade_now;
            fg += fg_step;
            let ngi = ng * fg;
            if mono {
                let y = x[0] * g;
                let nz = if bed { self.noise_bed(0) * ngi } else { 0.0 };
                l[i] = y + nz;
                r[i] = y + nz;
            } else {
                let (mut a, mut b) = (x[0] * g, x[1] * g);
                if self.width < 1.0 {
                    let m = 0.5 * (a + b);
                    let s = 0.5 * (a - b) * self.width;
                    a = m + s;
                    b = m - s;
                }
                if bed {
                    a += self.noise_bed(0) * ngi;
                    b += self.noise_bed(1) * ngi;
                }
                l[i] = a;
                r[i] = b;
            }
        }
        self.phase = (self.phase + hz * n as f32 / self.sr).fract();
    }

    /// The largest crackle since the last call, 0..1 (for the display).
    pub fn take_spark(&mut self) -> f32 {
        let s = self.crackle[0].spark.max(self.crackle[1].spark);
        self.crackle[0].spark = 0.0;
        self.crackle[1].spark = 0.0;
        s.min(1.0)
    }
}
