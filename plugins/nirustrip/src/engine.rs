//! The strip:
//!
//! ```text
//! in -> Input gain, polarity -> PREAMP (input transformer and amplifier,
//!    oversampled) -> high-pass, low-pass -> EQ and DYNAMICS (in the chosen
//!    order; dynamics = expander/gate, compressor with parallel Mix and
//!    Makeup) -> OUTPUT STAGE (output transformer and line amp, or the mix
//!    bus amplifier in Bus mode, oversampled) -> + desk noise (Follow) ->
//!    Output (and Auto Gain) -> out
//! ```
//!
//! Settings are read once per 32-sample slice: the EQ is redesigned only
//! when its smoothed settings moved, the colour stages walk their curves
//! linearly through the slice, gains ramp per sample. A change of Model,
//! Mode, Order, EQ Mode, Stepped, Phase or Quality fades the output out
//! (3 ms), switches and clears the state, and fades back in.
use crate::dsp::{fast_db, hash_unit, Bq2, Coefs, Lerp};
use crate::dynamics::{self, Dynamics};
use crate::eq::{self, Tol, SECTIONS};
use crate::models::{model, Model, Stage as Spec};
use crate::params::*;
use crate::stage::{ColorStage, Curve};
use niruaudio::dsp::{Noise, OnePole};
use niruaudio::shared::Shared;

pub const SLICE: usize = 32;

/// Noise Mode Follow (as NIRULOFI): the bed opens while the input is
/// above -60 dBFS, holds 1 s after it goes quiet, then fades out in 2 s.
pub const FOLLOW_THRESHOLD: f32 = 0.001;
pub const FOLLOW_HOLD_S: f32 = 1.0;
pub const FOLLOW_FADE_OUT_S: f32 = 2.0;
pub const FOLLOW_FADE_IN_S: f32 = 0.05;

#[inline]
fn follow_gain(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}

/// Slots in `Shared::scope` for the display.
pub mod scope {
    /// Compressor reduction (dB), the gate's (dB).
    pub const GR: usize = 0;
    pub const GATE: usize = 1;
    /// Harmonics made by the colour stages relative to the signal (dB).
    pub const HARM: usize = 2;
    /// The noise follower's gain 0..1.
    pub const FOLLOW: usize = 3;
    /// The unit number in use (1..99).
    pub const UNIT: usize = 4;
    /// The output level (dBFS peak, slow) for the heat display.
    pub const LEVEL: usize = 5;
    pub const LEN: usize = 6;
}

/// The settings that switch with a fade.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Config {
    model: usize,
    mode: usize,
    order: usize,
    program: bool,
    stepped: bool,
    phase: bool,
    factor: usize,
}

impl Config {
    fn from(v: &[f32]) -> Config {
        Config {
            model: (v[MODEL] as usize).min(MODELS.len() - 1),
            mode: (v[MODE] as usize).min(MODES.len() - 1),
            order: (v[ORDER] as usize).min(1),
            program: v[EQ_MODE] as usize == EQ_PROGRAM,
            stepped: v[STEPPED] >= 0.5,
            phase: v[PHASE] >= 0.5,
            factor: if v[QUALITY] as usize == 1 { 4 } else { 2 },
        }
    }
}

/// The output stage's spec for a mode: the line amp, the bus amp, or
/// halfway for a subgroup.
pub fn out_spec(m: &Model, mode: usize) -> Spec {
    match mode {
        MODE_BUS => m.bus,
        MODE_GROUP => {
            let (a, b) = (m.out, m.bus);
            let h = |x: f32, y: f32| 0.5 * (x + y);
            Spec {
                drive_db: h(a.drive_db, b.drive_db),
                bias: h(a.bias, b.bias),
                hard: h(a.hard, b.hard),
                lf_hz: h(a.lf_hz, b.lf_hz),
                lf_db: h(a.lf_db, b.lf_db),
                hyst: h(a.hyst, b.hyst),
                bloom_db: h(a.bloom_db, b.bloom_db),
                bloom_hz: h(a.bloom_hz, b.bloom_hz),
                soft_db: h(a.soft_db, b.soft_db),
                soft_hz: h(a.soft_hz, b.soft_hz),
            }
        }
        _ => m.out,
    }
}

/// The compressor type in use.
pub fn comp_kind(m: &Model, chosen: usize, mode: usize) -> usize {
    if chosen != CT_DESK {
        chosen
    } else if mode == MODE_BUS {
        m.dynamics.bus_kind
    } else {
        m.dynamics.kind
    }
}

/// A channel's analog tolerances for a unit at `amount` (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub eq: [Tol; 2],
    /// Level offset (dB), drive offset (dB), bias scale, filter factor.
    pub gain_db: [f32; 2],
    pub drive_db: [f32; 2],
    pub bias: [f32; 2],
    pub hz: [f32; 2],
    /// The compressor threshold offset (dB, linked).
    pub thr_db: f32,
}

impl Tolerance {
    pub fn new(unit: u32, amount: f32) -> Tolerance {
        let a = amount.clamp(0.0, 1.0);
        // A channel pair of the same desk: most of a part's error is
        // shared, a little differs between the two sides.
        let r = |k: u32, c: usize| {
            0.8 * hash_unit(unit, k) + 0.2 * hash_unit(unit ^ 0x5bd1_e995, k * 2 + c as u32)
        };
        let mut t = Tolerance {
            eq: [Tol::default(); 2],
            gain_db: [0.0; 2],
            drive_db: [0.0; 2],
            bias: [1.0; 2],
            hz: [1.0; 2],
            thr_db: 0.7 * a * hash_unit(unit, 99),
        };
        if a == 0.0 {
            return t;
        }
        for c in 0..2 {
            for b in 0..6 {
                t.eq[c].f[b] = (2f32).powf(0.055 * a * r(b as u32, c));
                t.eq[c].g[b] = 1.0 + 0.04 * a * r(10 + b as u32, c);
            }
            t.gain_db[c] = 0.2 * a * r(20, c);
            t.drive_db[c] = 0.6 * a * r(21, c);
            t.bias[c] = 1.0 + 0.2 * a * r(22, c);
            t.hz[c] = (2f32).powf(0.08 * a * r(23, c));
        }
        t
    }
}

/// The level change of a colour stage on a -14 dBFS sine (for Auto Gain),
/// as a gain to multiply the output with.
pub fn stage_loudness(spec: &Spec, amount: f32, level: f32, push: f32) -> f32 {
    if amount <= 0.0 {
        return 1.0;
    }
    let c = Curve::pushed(spec, amount, 0.0, 1.0, push);
    let n = 48;
    let (mut e_in, mut e_out, mut mean) = (0.0f32, 0.0f32, 0.0f32);
    let mut ys = [0.0f32; 48];
    for (k, y) in ys.iter_mut().enumerate() {
        let x = level * (std::f32::consts::TAU * k as f32 / n as f32).sin();
        *y = c.apply(x, spec.hard);
        mean += *y;
        e_in += x * x;
    }
    mean /= n as f32;
    for y in ys {
        e_out += (y - mean) * (y - mean);
    }
    (e_in / e_out.max(1e-12)).sqrt().clamp(0.25, 4.0)
}

pub struct Engine {
    sr: f32,
    first: bool,
    cfg: Config,
    /// -1 fading out to a new config, +1 fading in, 0 steady.
    fade: f32,
    fade_dir: f32,
    fade_step: f32,
    pre: ColorStage,
    post: ColorStage,
    eq: [Bq2; SECTIONS],
    eq_active: [bool; SECTIONS],
    eq_set: eq::Settings,
    eq_smooth: eq::Settings,
    eq_tol: [Tol; 2],
    /// What the EQ was designed for (smoothed settings, model, rate).
    eq_key: Option<(eq::Settings, usize)>,
    dynamics: Dynamics,
    // Gains.
    in_gain: Lerp,
    out_gain: [Lerp; 2],
    makeup: Lerp,
    mix: Lerp,
    // Noise.
    hiss: [Noise; 2],
    hiss_lp: [OnePole; 2],
    hum_re: f32,
    hum_im: f32,
    hum_c: f32,
    hum_s: f32,
    hiss_level: Lerp,
    hum_level: Lerp,
    fol_phase: f32,
    fol_hold: u32,
    fol_hold_len: u32,
    fol_up: f32,
    fol_down: f32,
    follow_mode: bool,
    /// The unit used when the host keeps "Auto" (LV2: a value of this
    /// instance only).
    fallback_unit: u32,
    unit: u32,
    tol_key: (u32, u32),
    tol: Tolerance,
    auto_key: [u32; 5],
    auto_gain: f32,
    /// The upper half of Drive pushes harder (`stage::push_db`). Off by
    /// default (the curve before nirux-audio 0.41.0); the plugin turns it
    /// on for states with `CURVE_PUSHED`. HEAT in NIRUDAW keeps it off.
    pub push: bool,
    gr_color: f32,
    level: f32,
    gr_shown: f32,
}

impl Engine {
    /// The instance's own unit (from the saved data); 0 keeps the current.
    pub fn set_fallback_unit(&mut self, u: u32) {
        if u != 0 {
            self.fallback_unit = u.clamp(1, 99);
        }
    }

    pub fn new(sr: f32, fallback_unit: u32) -> Self {
        let v = defaults();
        let mut e = Engine {
            sr,
            first: true,
            cfg: Config::from(&v),
            fade: 1.0,
            fade_dir: 0.0,
            fade_step: 1.0 / (0.003 * sr),
            pre: ColorStage::new(sr),
            post: ColorStage::new(sr),
            eq: [Bq2::default(); SECTIONS],
            eq_active: [false; SECTIONS],
            eq_set: eq::Settings::from_values(&v),
            eq_smooth: eq::Settings::from_values(&v),
            eq_tol: [Tol::default(); 2],
            eq_key: None,
            dynamics: Dynamics::new(sr),
            in_gain: Lerp::new(1.0),
            out_gain: [Lerp::new(1.0); 2],
            makeup: Lerp::new(1.0),
            mix: Lerp::new(1.0),
            hiss: [Noise::new(0x1234_5678), Noise::new(0x0bad_cafe)],
            hiss_lp: [OnePole::default(); 2],
            hum_re: 1.0,
            hum_im: 0.0,
            hum_c: 1.0,
            hum_s: 0.0,
            hiss_level: Lerp::new(0.0),
            hum_level: Lerp::new(0.0),
            fol_phase: 0.0,
            fol_hold: 0,
            fol_hold_len: (FOLLOW_HOLD_S * sr) as u32,
            fol_up: 1.0 / (FOLLOW_FADE_IN_S * sr),
            fol_down: 1.0 / (FOLLOW_FADE_OUT_S * sr),
            follow_mode: true,
            fallback_unit: fallback_unit.clamp(1, 99),
            unit: 0,
            tol_key: (u32::MAX, u32::MAX),
            tol: Tolerance::new(1, 0.0),
            auto_key: [u32::MAX; 5],
            auto_gain: 1.0,
            push: false,
            gr_color: 0.0,
            level: 0.0,
            gr_shown: 0.0,
        };
        e.reset();
        e
    }

    pub fn reset(&mut self) {
        self.pre.reset();
        self.post.reset();
        for b in self.eq.iter_mut() {
            b.reset();
        }
        self.dynamics.reset();
        self.eq_key = None;
        self.fol_phase = 0.0;
        self.fol_hold = 0;
        self.first = true;
        self.fade = 1.0;
        self.fade_dir = 0.0;
    }

    /// The unit (1..99) the tolerances come from.
    pub fn unit(&self) -> u32 {
        self.unit
    }

    pub fn tolerance(&self) -> &Tolerance {
        &self.tol
    }

    /// The noise follower's gain now, 0..1 (1 in the Always mode).
    pub fn follow_gain(&self) -> f32 {
        follow_gain(self.fol_phase)
    }

    pub fn gr(&self) -> f32 {
        self.gr_shown
    }

    /// How long sound goes on after the input stops (seconds).
    pub fn tail_seconds(&self) -> f32 {
        if self.follow_mode {
            FOLLOW_HOLD_S + FOLLOW_FADE_OUT_S + 0.2
        } else {
            0.3
        }
    }

    /// Apply a config at once and clear what it changes.
    fn switch(&mut self, cfg: Config) {
        self.cfg = cfg;
        self.pre.set_factor(cfg.factor);
        self.post.set_factor(cfg.factor);
        self.pre.reset();
        self.post.reset();
        for b in self.eq.iter_mut() {
            b.reset();
        }
        self.dynamics.reset();
    }

    /// Read the settings for a slice of `n` samples.
    fn prepare(&mut self, v: &[f32], n: usize) {
        let want = Config::from(v);
        if self.first {
            self.switch(want);
        } else if want != self.cfg && self.fade_dir >= 0.0 {
            self.fade_dir = -1.0;
        }
        if self.fade_dir < 0.0 && self.fade <= 0.0 {
            self.switch(want);
            self.fade_dir = 1.0;
        }
        let cfg = self.cfg;
        let m = model(cfg.model);
        // The unit and the tolerances.
        let u = v[UNIT] as u32;
        self.unit = if u == 0 {
            self.fallback_unit
        } else {
            u.min(99)
        };
        let tol_amt = (v[TOLERANCE] * 0.01).clamp(0.0, 1.0);
        let key = (self.unit, tol_amt.to_bits());
        if key != self.tol_key {
            self.tol_key = key;
            self.tol = Tolerance::new(self.unit, tol_amt);
        }
        let tol = self.tol;
        // Gains.
        let pol = if cfg.phase { -1.0 } else { 1.0 };
        let in_db = v[INPUT];
        let amount = (v[DRIVE] * 0.01).clamp(0.0, 1.0);
        let push = if self.push {
            crate::stage::push_db(amount)
        } else {
            0.0
        };
        let spec_out = out_spec(m, cfg.mode);
        // Auto gain: undo Input and the stages' level change.
        let akey = [
            cfg.model as u32,
            cfg.mode as u32,
            v[DRIVE].to_bits(),
            v[INPUT].to_bits(),
            (v[AUTO_GAIN] >= 0.5) as u32 | (self.push as u32) << 1,
        ];
        if akey != self.auto_key {
            self.auto_key = akey;
            self.auto_gain = if v[AUTO_GAIN] >= 0.5 {
                let lv = fast_db(-14.0 + in_db);
                let a = stage_loudness(&m.pre, amount, lv, push);
                let b = stage_loudness(&spec_out, amount, lv / a, push);
                // The push flattens the peaks of real material more than
                // the sine above shows: a little more back.
                let back = 0.15 * push;
                fast_db(-in_db + back) * a * b
            } else {
                1.0
            };
        }
        let in_g = fast_db(in_db) * pol;
        let lerp = |l: &mut Lerp, t: f32, first: bool| {
            if first {
                l.jump(t)
            } else {
                l.to(t, n)
            }
        };
        let first = self.first;
        lerp(&mut self.in_gain, in_g, first);
        for c in 0..2 {
            let g = fast_db(v[OUTPUT] + tol.gain_db[c]) * self.auto_gain;
            lerp(&mut self.out_gain[c], g, first);
        }
        // The colour stages.
        let gr_bias = 1.0 + m.dynamics.gr_color * (self.gr_color / 6.0).min(2.0);
        let curves = |spec: &Spec, extra: f32| {
            [0, 1].map(|c| Curve::pushed(spec, amount, tol.drive_db[c], tol.bias[c] * extra, push))
        };
        let pre_curves = curves(&m.pre, 1.0);
        self.pre
            .prepare(&m.pre, amount, pre_curves, tol.hz, m.band_hz, n, first);
        let post_curves = curves(&spec_out, gr_bias);
        self.post
            .prepare(&spec_out, amount, post_curves, tol.hz, 0.0, n, first);
        // The EQ: smooth toward the effective settings, redesign on change.
        let target = eq::Settings::from_values(v).effective(m);
        self.eq_set = target;
        let k = if first {
            1.0
        } else {
            1.0 - (-(n as f32) / (0.03 * self.sr)).exp()
        };
        let s = &mut self.eq_smooth;
        let lin = |a: &mut f32, b: f32| {
            if *a != b {
                *a += k * (b - *a)
            }
        };
        let log = |a: &mut f32, b: f32| {
            if *a != b {
                *a *= (b / *a).powf(k)
            }
        };
        s.eq_in = target.eq_in;
        s.program = target.program;
        s.stepped = target.stepped;
        log(&mut s.hpf, target.hpf);
        log(&mut s.lpf, target.lpf);
        lin(&mut s.low_g, target.low_g);
        log(&mut s.low_f, target.low_f);
        lin(&mut s.lm_g, target.lm_g);
        log(&mut s.lm_f, target.lm_f);
        log(&mut s.lm_q, target.lm_q);
        lin(&mut s.hm_g, target.hm_g);
        log(&mut s.hm_f, target.hm_f);
        log(&mut s.hm_q, target.hm_q);
        lin(&mut s.high_g, target.high_g);
        log(&mut s.high_f, target.high_f);
        lin(&mut s.atten, target.atten);
        // Settle exactly (and let a zero gain become an identity section).
        let snap = |a: &mut f32, b: f32, tol: f32| {
            if (*a - b).abs() <= tol {
                *a = b
            }
        };
        snap(&mut s.hpf, target.hpf, 0.01);
        snap(&mut s.lpf, target.lpf, 0.5);
        for (a, b) in [
            (&mut s.low_g, target.low_g),
            (&mut s.lm_g, target.lm_g),
            (&mut s.hm_g, target.hm_g),
            (&mut s.high_g, target.high_g),
            (&mut s.atten, target.atten),
        ] {
            snap(a, b, 0.005);
        }
        for (a, b) in [
            (&mut s.low_f, target.low_f),
            (&mut s.lm_f, target.lm_f),
            (&mut s.hm_f, target.hm_f),
            (&mut s.high_f, target.high_f),
            (&mut s.lm_q, target.lm_q),
            (&mut s.hm_q, target.hm_q),
        ] {
            snap(a, b, b * 1e-4);
        }
        let smooth = *s;
        if self.eq_key != Some((smooth, cfg.model)) || self.eq_tol != tol.eq {
            self.eq_key = Some((smooth, cfg.model));
            self.eq_tol = tol.eq;
            for c in 0..2 {
                let coefs = eq::design(m, &smooth, self.sr, &tol.eq[c]);
                for (b, cf) in self.eq.iter_mut().zip(coefs.iter()) {
                    b.c[c] = *cf;
                }
            }
            for (a, b) in self.eq_active.iter_mut().zip(self.eq.iter()) {
                *a = !b.is_identity();
            }
        }
        // Dynamics.
        let kind = comp_kind(m, v[COMP_TYPE] as usize, cfg.mode);
        self.dynamics.prepare(&dynamics::Settings {
            comp_on: v[COMP_IN] >= 0.5,
            kind,
            mode: cfg.mode,
            threshold: v[THRESHOLD] + tol.thr_db,
            ratio: v[RATIO],
            attack_ms: v[ATTACK],
            release_ms: v[RELEASE],
            sc_hpf: v[SC_HPF],
            gate: v[GATE],
            range: v[GATE_RANGE],
        });
        let comp_on = v[COMP_IN] >= 0.5;
        lerp(
            &mut self.makeup,
            if comp_on { fast_db(v[MAKEUP]) } else { 1.0 },
            first,
        );
        lerp(
            &mut self.mix,
            if comp_on {
                (v[COMP_MIX] * 0.01).clamp(0.0, 1.0)
            } else {
                1.0
            },
            first,
        );
        // Noise.
        self.follow_mode = (v[NOISE_MODE] as usize).min(1) == NM_FOLLOW;
        let (hiss, hum) = if v[NOISE] > NOISE_OFF + 0.01 {
            let lv = m.hiss_db + v[NOISE];
            // Uniform noise has an RMS of 1/sqrt(3); the low-pass removes
            // a little more.
            (fast_db(lv) * 1.9, fast_db(lv + m.hum_db) * 1.414)
        } else {
            (0.0, 0.0)
        };
        lerp(&mut self.hiss_level, hiss, first);
        lerp(&mut self.hum_level, hum, first);
        for lp in self.hiss_lp.iter_mut() {
            lp.set_freq(self.sr, m.hiss_hz);
        }
        let w = std::f32::consts::TAU * m.hum_hz / self.sr;
        self.hum_c = w.cos();
        self.hum_s = w.sin();
        self.first = false;
    }

    /// The noise follower over the dry input of a slice.
    fn follow(&mut self, l: &[f32], r: &[f32]) {
        if !self.follow_mode {
            self.fol_hold = self.fol_hold_len;
            self.fol_phase = (self.fol_phase + self.fol_up * l.len() as f32).min(1.0);
            return;
        }
        for (a, b) in l.iter().zip(r) {
            if a.abs() > FOLLOW_THRESHOLD || b.abs() > FOLLOW_THRESHOLD {
                self.fol_hold = self.fol_hold_len;
            } else {
                self.fol_hold = self.fol_hold.saturating_sub(1);
            }
            if self.fol_hold > 0 {
                self.fol_phase = (self.fol_phase + self.fol_up).min(1.0);
            } else {
                self.fol_phase = (self.fol_phase - self.fol_down).max(0.0);
            }
        }
    }

    /// EQ sections `from..to` over a slice, one section at a time.
    fn run_sections(&mut self, x: &mut [[f32; 2]], from: usize, to: usize) {
        for s in from..to {
            if self.eq_active[s] {
                let b = &mut self.eq[s];
                for v in x.iter_mut() {
                    *v = [b.tick(0, v[0]), b.tick(1, v[1])];
                }
            }
        }
    }

    /// The dynamics over a slice.
    fn run_dyn(&mut self, x: &mut [[f32; 2]]) {
        for v in x.iter_mut() {
            let (cg, gg) = self.dynamics.tick(*v);
            let mk = self.makeup.advance();
            let mix = self.mix.advance();
            for s in v.iter_mut() {
                let dry = *s * gg;
                let wet = dry * cg * mk;
                *s = dry + mix * (wet - dry);
            }
        }
    }

    pub fn process(&mut self, v: &[f32], l: &mut [f32], r: &mut [f32], shared: Option<&Shared>) {
        let n = l.len().min(r.len());
        let mut start = 0;
        let mut gr_max = 0.0f32;
        let mut gate_max = 0.0f32;
        let (mut harm, mut sig) = (0.0f32, 0.0f32);
        let mut peak = 0.0f32;
        while start < n {
            let end = (start + SLICE).min(n);
            let len = end - start;
            self.prepare(v, len);
            self.follow(&l[start..end], &r[start..end]);
            let noise_on = self.hiss_level.v > 0.0 || self.hum_level.v > 0.0;
            let fg = follow_gain(self.fol_phase);
            let dyn_first = self.cfg.order == ORDER_DYN_FIRST;
            let mut buf = [[0.0f32; 2]; SLICE];
            let x = &mut buf[..len];
            for (k, v) in x.iter_mut().enumerate() {
                let ig = self.in_gain.advance();
                *v = [l[start + k] * ig, r[start + k] * ig];
            }
            self.pre.process(x);
            self.run_sections(x, 0, eq::S_LOW);
            if dyn_first {
                self.run_dyn(x);
                self.run_sections(x, eq::S_LOW, SECTIONS);
            } else {
                self.run_sections(x, eq::S_LOW, SECTIONS);
                self.run_dyn(x);
            }
            self.post.process(x);
            for (k, v) in x.iter().enumerate() {
                let i = start + k;
                let mut y = *v;
                let hs = self.hiss_level.advance();
                let hm = self.hum_level.advance();
                if noise_on {
                    // The hum: a turning phasor and its third harmonic.
                    let (re, im) = (self.hum_re, self.hum_im);
                    self.hum_re = re * self.hum_c - im * self.hum_s;
                    self.hum_im = re * self.hum_s + im * self.hum_c;
                    let s = self.hum_im;
                    let hum = hm * fg * (s + 0.3 * (3.0 * s - 4.0 * s * s * s));
                    for (c, yc) in y.iter_mut().enumerate() {
                        let w = self.hiss[c].next();
                        *yc += hs * fg * self.hiss_lp[c].tick(w) + hum;
                    }
                }
                // Fade for switching.
                if self.fade_dir != 0.0 {
                    self.fade = (self.fade + self.fade_dir * self.fade_step).clamp(0.0, 1.0);
                    if self.fade_dir > 0.0 && self.fade >= 1.0 {
                        self.fade_dir = 0.0;
                    }
                }
                let f = self.fade;
                let o0 = self.out_gain[0].advance() * f;
                let o1 = self.out_gain[1].advance() * f;
                l[i] = y[0] * o0;
                r[i] = y[1] * o1;
                peak = peak.max(l[i].abs()).max(r[i].abs());
            }
            // Keep the phasor on the unit circle.
            let mag = (self.hum_re * self.hum_re + self.hum_im * self.hum_im).sqrt();
            if mag > 0.0 {
                self.hum_re /= mag;
                self.hum_im /= mag;
            }
            self.gr_color = self.dynamics.gr();
            gr_max = gr_max.max(self.dynamics.gr_peak);
            gate_max = gate_max.max(self.dynamics.gate_peak);
            harm += self.pre.harm + self.post.harm;
            sig += self.pre.sig + self.post.sig;
            start = end;
        }
        self.gr_shown = gr_max;
        let k = 1.0 - (-(n as f32) / (0.3 * self.sr)).exp();
        self.level += k * (peak - self.level);
        if let Some(sh) = shared {
            let set = |i: usize, x: f32| {
                if let Some(s) = sh.scope.get(i) {
                    s.set(x);
                }
            };
            set(scope::GR, gr_max);
            set(scope::GATE, gate_max);
            let h = if sig > 1e-12 && harm > 0.0 {
                10.0 * (harm / sig).log10()
            } else {
                -120.0
            };
            // A slow needle for the heat display.
            let old = sh.scope.get(scope::HARM).map(|s| s.get()).unwrap_or(-120.0);
            let hh = if h > old { h } else { old + 0.15 * (h - old) };
            set(scope::HARM, hh.max(-120.0));
            set(
                scope::FOLLOW,
                if self.hiss_level.v > 0.0 {
                    fg_now(self)
                } else {
                    0.0
                },
            );
            set(scope::UNIT, self.unit as f32);
            set(scope::LEVEL, self.level);
        }
    }

    /// The EQ coefficients of a channel now (tests).
    pub fn eq_coefs(&self, c: usize) -> [Coefs; SECTIONS] {
        let mut out = [Coefs::IDENTITY; SECTIONS];
        for (o, b) in out.iter_mut().zip(self.eq.iter()) {
            *o = b.c[c];
        }
        out
    }

    /// The EQ settings in use (after stepping).
    pub fn eq_settings(&self) -> eq::Settings {
        self.eq_set
    }

    pub fn dynamics(&self) -> &Dynamics {
        &self.dynamics
    }
}

fn fg_now(e: &Engine) -> f32 {
    follow_gain(e.fol_phase)
}
