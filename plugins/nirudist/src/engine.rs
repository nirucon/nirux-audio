//! The signal path (both channels side by side):
//!
//! ```text
//! in -> tight (low cut) -> [low keep high-pass] -> gate -> mode pre-voicing
//!    -> pre mid band -> [oversampled 2x/4x/8x: drive gain -> circuit,
//!       the final clipper with ADAA]
//!    -> mode post-voicing and tone (Muff tone stack, Crush hold and bits,
//!       Octave sub) -> DC blocker -> low shelf -> high cut
//!    -> makeup and auto level -> + clean low band (dry low-pass)
//!    -> mix with the dry (through the same oversampling filters, so the
//!       phase matches) -> mix level match -> output
//! ```
//!
//! No allocation in `process`; filters are redesigned per 32-sample slice
//! only when a setting moves; drive, character, gains, mix and output are
//! ramped per sample. Mode and quality changes fade the wet path out and
//! in over 4 ms.
use crate::circuits::{self, *};
use crate::os::{Adaa, Bq2, Lp2, Os, V};
use crate::params::*;
use niruaudio::dsp::{db_to_gain, time_coef, Noise, Ramp, Shape};
use niruaudio::shared::AtomicF32;

const SLICE: usize = 32;
/// Mode and quality changes fade over this long.
const FADE_MS: f32 = 4.0;

/// Slots in `Shared::scope`.
pub mod scope {
    /// Samples in each ring.
    pub const RING: usize = 2048;
    /// Counts blocks: the display redraws when it moves.
    pub const FRAME: usize = 0;
    /// The next write position in the rings.
    pub const WPOS: usize = 1;
    /// The peak level into the clipper over the last block (before drive).
    pub const PEAK: usize = 2;
    /// The gain Auto Level applies now, in dB.
    pub const AUTO_DB: usize = 3;
    /// 1 when the gate is open (or off).
    pub const GATE: usize = 4;
    /// The running oversampling factor.
    pub const FACTOR: usize = 5;
    /// The input and output rings (mono sums).
    pub const IN: usize = 8;
    pub const OUT: usize = IN + RING;
    pub const LEN: usize = OUT + RING;
}

/// The group delay of the oversampling filters in the low and mid range,
/// in samples at the base rate (it does not depend on the sample rate),
/// rounded: reported as latency so the host lines the track up.
/// Measured in `tests::latency_matches_the_group_delay`.
pub fn latency_for(factor: usize) -> u32 {
    match factor {
        0..=2 => LATENCY[0],
        3..=5 => LATENCY[1],
        _ => LATENCY[2],
    }
}

pub const LATENCY: [u32; 3] = [4, 6, 6];

/// One-pole coefficient at rate `fs`.
#[inline]
fn pole(fs: f32, f: f32) -> f32 {
    if f <= 0.0 {
        0.0
    } else {
        1.0 - (-std::f32::consts::TAU * f.min(fs * 0.45) / fs).exp()
    }
}

/// What the oversampled circuit reads per sample.
#[derive(Clone, Copy, Debug, Default)]
struct OsK {
    g: f32,
    /// sqrt(g), for the two-stage circuits.
    s: f32,
    /// The octave mode's two gains.
    g1: f32,
    g2: f32,
    ch: f32,
    d: f32,
    a: f32,
    b: f32,
    c: f32,
}

/// The state inside the oversampled stage, per channel.
#[derive(Clone, Copy, Debug)]
struct OsState {
    z: [f32; 3],
    env: f32,
    noise: Noise,
    a0: Adaa,
    a1: Adaa,
}

impl OsState {
    fn new(seed: u32) -> Self {
        OsState {
            z: [0.0; 3],
            env: 0.0,
            noise: Noise::new(seed),
            a0: Adaa::default(),
            a1: Adaa::default(),
        }
    }

    fn reset(&mut self) {
        self.z = [0.0; 3];
        self.env = 0.0;
        self.a0.reset();
        self.a1.reset();
    }
}

/// The cubic clipper with ADAA.
#[inline]
fn clip_aa(a: &mut Adaa, x: f32) -> f32 {
    a.run(x, clip_int, clip)
}

/// The circuit of `mode` at the oversampled rate, one channel.
#[inline]
fn core(mode: usize, u: f32, k: &OsK, st: &mut OsState) -> f32 {
    let z = &mut st.z;
    match mode {
        M_DRIVE => {
            z[0] += k.a * (u - z[0]);
            let hp = u - z[0];
            z[1] += k.b * (k.g * hp - z[1]);
            0.5 * u + clip_aa(&mut st.a0, z[1])
        }
        M_DISTORT => {
            z[0] += k.a * (u - z[0]);
            z[1] += k.b * (u - z[1]);
            let v = (u - z[0]) + 1.5 * k.d * (u - z[1]);
            z[2] += k.c * (k.g * v - z[2]);
            let h = (0.3 + 0.7 * k.ch) as f64;
            st.a0.run(z[2], |x| knee_int(x, h), |x| knee(x, h))
        }
        M_CHAINSAW => {
            let s = k.s;
            let a = clip_aa(&mut st.a0, s * u);
            z[0] += k.a * (a - z[0]);
            st.a1
                .run(1.5 * s * z[0], |x| knee_int(x, 0.5), |x| knee(x, 0.5))
        }
        M_MUFF => {
            let s = k.s;
            z[0] += k.a * (u - z[0]);
            let a = clip_aa(&mut st.a0, s * (u - z[0]));
            z[1] += k.b * (a - z[1]);
            z[2] += k.c * (z[1] - z[2]);
            clip_aa(&mut st.a1, s * (z[1] - z[2]))
        }
        M_FUZZ => {
            let (b0, kk) = fuzz_bias(k.ch);
            // The bias sags towards cut-off with the level: sputter.
            let b = b0 - 0.25 * k.ch as f64 * st.env as f64;
            let w = k.g * u + b as f32;
            let y = st.a0.run(w, |t| asym_int(t, kk), |t| asym(t, kk)) - asym(b, kk) as f32;
            st.env += k.c * (y.abs() - st.env);
            z[0] += k.a * (y - z[0]);
            z[0]
        }
        M_VELCRO => {
            let gu = k.g * u;
            let d = velcro_dead(k.ch, st.env);
            let y = st.a0.run(gu, |x| velcro_int(x, d), |x| velcro(x, d));
            st.env += k.c * ((gu.abs() * 0.5).min(1.0) - st.env);
            z[0] += k.a * (y - z[0]);
            z[0]
        }
        M_OCTAVE => {
            let (g1, g2) = (k.g1, k.g2);
            let a = soft(g1 * u);
            let r = a.abs();
            z[0] += k.a * (r - z[0]);
            clip_aa(&mut st.a0, g2 * (1.4 * (r - z[0]) + 0.25 * a))
        }
        M_BASS => {
            let y = st.a0.run(
                k.g * u,
                |x| clip_int(x + BASS_BIAS) - x * clip(BASS_BIAS),
                |x| clip(x + BASS_BIAS) - clip(BASS_BIAS),
            );
            z[0] += k.a * (y - z[0]);
            z[0]
        }
        M_WARM => warm(k.g * u, k.ch),
        M_MIX_TAPE | M_MIX_CONSOLE => st.a0.run(k.g * u, mix_soft_int, mix_soft),
        M_MIX_TUBE => {
            let (b, kk) = tube_bias(k.ch);
            // Shaped around the bias point, so silence stays exactly silent.
            let rest = asym(b, kk);
            st.a0.run(
                k.g * u,
                |t| asym_int(t + b, kk) - t * rest,
                |t| asym(t + b, kk) - rest,
            )
        }
        M_INDUSTRIAL => {
            let f = st.a0.run(k.g * u, fold_int, fold);
            let r = f + (f.abs() - f) * 0.5 * k.ch;
            r + k.ch * 1.2 * st.noise.next() * r.abs()
        }
        _ => clip_aa(&mut st.a0, k.g * u),
    }
}

/// The settings that set filter coefficients.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    mode: usize,
    factor: usize,
    drive: f32,
    ch: f32,
    tone: f32,
    tight: f32,
    pre_mid: f32,
    pre_freq: f32,
    post_low: f32,
    high_cut: f32,
    low_keep: f32,
}

pub struct Engine {
    sr: f32,
    /// The running mode and oversampling factor.
    mode: usize,
    factor: usize,
    key: Option<Key>,
    // Filters, both channels each.
    tight: Bq2,
    keep_hp: [Bq2; 2],
    pre: [Bq2; 3],
    pre_mid: Bq2,
    os: Os,
    st: [OsState; 2],
    post: [Bq2; 4],
    muff_lp: Lp2,
    muff_hp: Lp2,
    dc: Lp2,
    post_low: Bq2,
    high_cut: Bq2,
    keep_lp: [Bq2; 2],
    pre_on: [bool; 3],
    post_on: [bool; 4],
    pre_mid_on: bool,
    tight_on: bool,
    keep_on: bool,
    high_cut_on: bool,
    post_low_on: bool,
    osk: OsK,
    // Octave down: a flip-flop on the low-passed input.
    sub_lp: Bq2,
    sub_out: Lp2,
    sub_env: [f32; 2],
    sub_ff: [f32; 2],
    sub_armed: [bool; 2],
    // Crush: sample and hold.
    hold_phase: [f32; 2],
    held: [f32; 2],
    crush_step: f32,
    crush_inc: f32,
    // Smoothed values.
    g: Ramp,
    ch: Ramp,
    gain: Ramp,
    mix_gain: Ramp,
    mix: Ramp,
    out: Ramp,
    low_level: Ramp,
    /// 0..1: the wet path fades for mode and quality changes.
    fade: f32,
    fade_step: f32,
    /// The fade covers the dry path too (a quality change).
    fade_all: bool,
    // Gate.
    gate_env: f32,
    gate_gain: f32,
    gate_hold: u32,
    pub gate_open: bool,
    // Auto level: the dry (above Low Keep), the wet, the final mix.
    auto_in: f32,
    /// Samples left in the current control slice: slices run on the
    /// sample clock, so the auto level moves the same whatever the host's
    /// block size (a render sounds like playback).
    slice_left: usize,
    auto_out: f32,
    auto_dry: f32,
    auto_mix: f32,
    pub auto_db: f32,
    pub mix_db: f32,
    // Scope.
    wpos: usize,
    frame: u32,
}

impl Engine {
    pub fn new(sr: f32, values: &[f32]) -> Self {
        let factor = Q_FACTOR[(values[QUALITY] as usize).min(2)];
        let ramp = |ms: f32| {
            let mut r = Ramp::new(0.0);
            r.set_len((ms * 0.001 * sr) as u32);
            r
        };
        let mut e = Engine {
            sr,
            mode: 0,
            factor,
            key: None,
            tight: Bq2::default(),
            keep_hp: [Bq2::default(); 2],
            pre: [Bq2::default(); 3],
            pre_mid: Bq2::default(),
            os: Os::new(factor),
            st: [OsState::new(0x1234_5678), OsState::new(0x0bad_cafe)],
            post: [Bq2::default(); 4],
            muff_lp: Lp2::default(),
            muff_hp: Lp2::default(),
            dc: Lp2::default(),
            post_low: Bq2::default(),
            high_cut: Bq2::default(),
            keep_lp: [Bq2::default(); 2],
            pre_on: [false; 3],
            post_on: [false; 4],
            pre_mid_on: false,
            tight_on: false,
            keep_on: false,
            high_cut_on: false,
            post_low_on: false,
            osk: OsK::default(),
            sub_lp: Bq2::default(),
            sub_out: Lp2::default(),
            sub_env: [0.0; 2],
            sub_ff: [1.0; 2],
            sub_armed: [true; 2],
            hold_phase: [0.0; 2],
            held: [0.0; 2],
            crush_step: 0.0,
            crush_inc: 1.0,
            g: ramp(20.0),
            ch: ramp(20.0),
            gain: ramp(0.0),
            mix_gain: ramp(0.0),
            mix: ramp(10.0),
            out: ramp(10.0),
            low_level: ramp(10.0),
            fade: 1.0,
            fade_step: 1.0 / (FADE_MS * 0.001 * sr),
            fade_all: false,
            gate_env: 0.0,
            gate_gain: 1.0,
            gate_hold: 0,
            gate_open: true,
            auto_in: 0.0,
            slice_left: 0,
            auto_out: 0.0,
            auto_dry: 0.0,
            auto_mix: 0.0,
            auto_db: 0.0,
            mix_db: 0.0,
            wpos: 0,
            frame: 0,
        };
        e.gain.set_len(SLICE as u32);
        e.mix_gain.set_len(SLICE as u32);
        e.reset(values);
        e
    }

    /// Clear the state and jump every smoothed value to `values`.
    pub fn reset(&mut self, values: &[f32]) {
        self.mode = (values[MODE] as usize).min(MODES.len() - 1);
        self.factor = Q_FACTOR[(values[QUALITY] as usize).min(2)];
        self.os.set_factor(self.factor);
        self.os.reset();
        self.clear();
        self.key = None;
        self.design(values);
        self.g
            .reset(db_to_gain(circuits::gain_db(self.mode, values[DRIVE])));
        self.ch.reset(values[CHARACTER] * 0.01);
        self.auto_db = 0.0;
        self.mix_db = 0.0;
        self.gain
            .reset(db_to_gain(circuits::makeup_db(self.mode, values[DRIVE])));
        self.mix_gain.reset(1.0);
        self.mix.reset(values[MIX] * 0.01);
        self.out.reset(db_to_gain(values[OUTPUT]));
        self.low_level.reset(db_to_gain(values[LOW_LEVEL]));
        self.fade = 1.0;
        self.fade_all = false;
        self.gate_env = 0.0;
        self.gate_open = values[GATE] <= PARAMS[GATE].min + 0.01;
        self.gate_gain = if self.gate_open { 1.0 } else { 0.0 };
        self.gate_hold = 0;
        self.auto_in = 0.0;
        self.slice_left = 0;
        self.auto_out = 0.0;
        self.auto_dry = 0.0;
        self.auto_mix = 0.0;
    }

    /// Clear the filter and circuit state (a mode or quality change).
    fn clear(&mut self) {
        for b in self
            .keep_hp
            .iter_mut()
            .chain(self.pre.iter_mut())
            .chain(self.post.iter_mut())
            .chain(self.keep_lp.iter_mut())
        {
            b.reset();
        }
        for b in [
            &mut self.tight,
            &mut self.pre_mid,
            &mut self.post_low,
            &mut self.high_cut,
            &mut self.sub_lp,
        ] {
            b.reset();
        }
        for s in self.st.iter_mut() {
            s.reset();
        }
        self.muff_lp.z = [0.0; 2];
        self.muff_hp.z = [0.0; 2];
        self.dc.z = [0.0; 2];
        self.sub_out.z = [0.0; 2];
        self.sub_env = [0.0; 2];
        self.sub_ff = [1.0; 2];
        self.sub_armed = [true; 2];
        self.hold_phase = [0.0; 2];
        self.held = [0.0; 2];
    }

    pub fn mode(&self) -> usize {
        self.mode
    }

    pub fn factor(&self) -> usize {
        self.factor
    }

    /// The latency the host should compensate, in samples.
    pub fn latency(&self) -> u32 {
        latency_for(self.factor)
    }

    /// Redesign the filters when a setting that shapes them has moved.
    fn design(&mut self, values: &[f32]) {
        let key = Key {
            mode: self.mode,
            factor: self.factor,
            drive: values[DRIVE],
            ch: values[CHARACTER],
            tone: values[TONE],
            tight: values[TIGHT],
            pre_mid: values[PRE_MID],
            pre_freq: values[PRE_FREQ],
            post_low: values[POST_LOW],
            high_cut: values[HIGH_CUT],
            low_keep: values[LOW_KEEP],
        };
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        let sr = self.sr;
        let ch = key.ch * 0.01;
        let v = circuits::voicing(key.mode, ch, key.tone * 0.01);
        self.tight_on = key.tight > PARAMS[TIGHT].min + 0.5;
        self.keep_on = key.low_keep > PARAMS[LOW_KEEP].min + 0.5;
        self.high_cut_on = key.high_cut < PARAMS[HIGH_CUT].max - 1.0;
        self.pre_mid_on = key.pre_mid.abs() > 0.05;
        self.post_low_on = key.post_low.abs() > 0.05;
        let g = db_to_gain(circuits::gain_db(key.mode, key.drive));
        let f = circuits::os_freqs(key.mode, key.drive, ch, g);
        let fs = sr * self.factor as f32;
        self.osk.a = pole(fs, f.a);
        self.osk.b = pole(fs, f.b);
        self.osk.c = pole(fs, f.c);
        self.osk.d = key.drive * 0.01;
        self.crush_step = circuits::crush_step(key.drive * 0.01);
        self.crush_inc = (circuits::crush_rate(ch) / sr).min(1.0);
        self.tight
            .design(Shape::HighPass, sr, key.tight, 0.707, 0.0);
        for b in self.keep_hp.iter_mut() {
            b.design(Shape::HighPass, sr, key.low_keep, 0.707, 0.0);
        }
        for b in self.keep_lp.iter_mut() {
            b.design(Shape::LowPass, sr, key.low_keep, 0.707, 0.0);
        }
        for (i, (b, s)) in self.pre.iter_mut().zip(v.pre.iter()).enumerate() {
            self.pre_on[i] = s.is_some();
            if let Some((shape, f, q, db)) = *s {
                b.design(shape, sr, f, q, db);
            }
        }
        for (i, (b, s)) in self.post.iter_mut().zip(v.post.iter()).enumerate() {
            self.post_on[i] = s.is_some();
            if let Some((shape, f, q, db)) = *s {
                b.design(shape, sr, f, q, db);
            }
        }
        self.pre_mid
            .design(Shape::Peak, sr, key.pre_freq, 0.9, key.pre_mid);
        self.post_low
            .design(Shape::LowShelf, sr, 100.0, 0.6, key.post_low);
        self.high_cut
            .design(Shape::LowPass, sr, key.high_cut, 0.707, 0.0);
        // The classic two-path tone stack: a low-pass and a high-pass.
        self.muff_lp.set_freq(sr, 408.0);
        self.muff_hp.set_freq(sr, 1800.0);
        self.dc.set_freq(sr, 12.0);
        self.sub_lp.design(Shape::LowPass, sr, 300.0, 0.7, 0.0);
        self.sub_out.set_freq(sr, 350.0);
    }

    /// Process a block in place. `scope`: the shared display slots.
    pub fn process(
        &mut self,
        values: &[f32],
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        let _guard = niruaudio::dsp::DenormalGuard::new();
        let n = l.len().min(r.len());
        let want_mode = (values[MODE] as usize).min(MODES.len() - 1);
        let want_factor = Q_FACTOR[(values[QUALITY] as usize).min(2)];
        let sr = self.sr;
        // Gate: 6 dB of hysteresis, 40 ms hold, fast open, 60 ms close.
        let gate_on = values[GATE] > PARAMS[GATE].min + 0.01;
        let thr = db_to_gain(values[GATE]);
        let thr_close = thr * 0.5;
        let det_rel = (-1.0 / (0.02 * sr)).exp();
        let g_att = time_coef(sr, 0.3);
        let g_rel = time_coef(sr, 60.0);
        let hold = (0.04 * sr) as u32;
        // Auto level: 1 s detectors (a few notes); the gain follows in 0.4 s and
        // rises at most 10 dB per second (no blast after a pause).
        let det = time_coef(sr, 1000.0);
        let auto_on = values[AUTO_LEVEL] >= 0.5;
        let slice_s = SLICE as f32 / sr;
        let follow = 1.0 - (-slice_s / 0.4).exp();
        let max_rise = 10.0 * slice_s;
        let tone = values[TONE] * 0.01;
        // Octave down.
        let sub_rel = (-1.0 / (0.03 * sr)).exp();
        let mut peak = 0.0f32;
        let sc = scope.filter(|s| s.len() >= scope::LEN);

        let mut start = 0;
        while start < n {
            let fresh = self.slice_left == 0;
            if fresh {
                self.slice_left = SLICE;
            }
            let end = (start + self.slice_left).min(n);
            self.slice_left -= end - start;
            // A pending mode or quality change: switch once faded out.
            if (want_mode != self.mode || want_factor != self.factor) && self.fade <= 0.0 {
                self.mode = want_mode;
                if want_factor != self.factor {
                    // New filters: the dry path faded too (see `all`).
                    self.factor = want_factor;
                    self.os.set_factor(want_factor);
                    self.os.reset();
                }
                self.clear();
                self.key = None;
                self.g
                    .reset(db_to_gain(circuits::gain_db(self.mode, values[DRIVE])));
                // The new circuit starts from its own calibrated makeup.
                self.auto_db = 0.0;
                self.gain
                    .reset(db_to_gain(circuits::makeup_db(self.mode, values[DRIVE])));
            }
            let pending = want_mode != self.mode || want_factor != self.factor;
            // A quality change fades everything (its filters carry the dry).
            if want_factor != self.factor {
                self.fade_all = true;
            } else if self.fade >= 1.0 {
                self.fade_all = false;
            }
            self.design(values);
            let mode = self.mode;
            self.g
                .set(db_to_gain(circuits::gain_db(mode, values[DRIVE])));
            self.ch.set(values[CHARACTER] * 0.01);
            self.mix.set(values[MIX] * 0.01);
            self.out.set(db_to_gain(values[OUTPUT]));
            self.low_level.set(db_to_gain(values[LOW_LEVEL]));
            // Auto level, held while the input is near silence or the gate
            // is shut. Two stages: the wet matched to the dry, then the
            // blend matched to the dry (filters shift the phase, so a
            // blend of two equal levels is not always equal).
            if !fresh {
                // Mid-slice (the host block ended inside it): keep going.
            } else if auto_on {
                let step = |have: &mut f32, num: f32, den: f32, top: f32| {
                    if num > 1e-7 && den > 1e-9 {
                        let target = (10.0 * (num / den).log10()).clamp(-30.0, top);
                        let d = ((target - *have) * follow).min(max_rise);
                        *have += d;
                    }
                };
                if self.gate_gain > 0.5 {
                    step(&mut self.auto_db, self.auto_in, self.auto_out, 12.0);
                    step(&mut self.mix_db, self.auto_dry, self.auto_mix, 6.0);
                }
            } else {
                self.auto_db = 0.0;
                self.mix_db = 0.0;
            }
            let makeup = db_to_gain(circuits::makeup_db(mode, values[DRIVE]));
            self.gain.set(makeup * db_to_gain(self.auto_db));
            self.mix_gain.set(db_to_gain(self.mix_db));

            let mut osk = self.osk;
            for i in start..end {
                let g = self.g.next();
                let ch = self.ch.next();
                let gain = self.gain.next();
                let mix_gain = self.mix_gain.next();
                let mix = self.mix.next();
                let outg = self.out.next();
                let low_level = self.low_level.next();
                if pending {
                    self.fade = (self.fade - self.fade_step).max(0.0);
                } else {
                    self.fade = (self.fade + self.fade_step).min(1.0);
                }
                osk.g = g;
                osk.s = g.sqrt();
                (osk.g1, osk.g2) = octave_gains(g);
                osk.ch = ch;
                let all = if self.fade_all { self.fade } else { 1.0 };
                let xin = [l[i], r[i]];
                let mut v = xin;
                if self.tight_on {
                    v = self.tight.tick(v);
                }
                // The gate, linked across the channels.
                if gate_on {
                    let lvl = v[0].abs().max(v[1].abs());
                    self.gate_env = if lvl > self.gate_env {
                        lvl
                    } else {
                        self.gate_env * det_rel
                    };
                    if self.gate_env > thr {
                        self.gate_open = true;
                        self.gate_hold = hold;
                    } else if self.gate_env < thr_close {
                        if self.gate_hold > 0 {
                            self.gate_hold -= 1;
                        } else {
                            self.gate_open = false;
                        }
                    }
                    let t = if self.gate_open { 1.0 } else { 0.0 };
                    let k = if t > self.gate_gain { g_att } else { g_rel };
                    self.gate_gain += (t - self.gate_gain) * k;
                }
                if self.keep_on {
                    v = self.keep_hp[0].tick(v);
                    v = self.keep_hp[1].tick(v);
                }
                for x in v.iter_mut() {
                    *x *= self.gate_gain;
                }
                for (b, on) in self.pre.iter_mut().zip(self.pre_on) {
                    if on {
                        v = b.tick(v);
                    }
                }
                if self.pre_mid_on {
                    v = self.pre_mid.tick(v);
                }
                peak = peak.max(v[0].abs()).max(v[1].abs());
                // Wet and dry through the oversampler together.
                let st = &mut self.st;
                let frame: V = [v[0], v[1], xin[0], xin[1]];
                let o = self.os.process(frame, |u| {
                    [
                        core(mode, u[0], &osk, &mut st[0]),
                        core(mode, u[1], &osk, &mut st[1]),
                        u[2],
                        u[3],
                    ]
                });
                let mut y = [o[0], o[1]];
                let dry = [o[2], o[3]];
                match mode {
                    M_MUFF => {
                        let lo = self.muff_lp.tick(y);
                        let hi = self.muff_hp.tick(y);
                        for k in 0..2 {
                            let stack = 2.0 * (lo[k] * (1.0 - tone) + (y[k] - hi[k]) * tone);
                            y[k] += (stack - y[k]) * ch;
                        }
                    }
                    M_OCTAVE => {
                        let s = self.sub_lp.tick(v);
                        let mut sub = [0.0; 2];
                        for k in 0..2 {
                            self.sub_env[k] = s[k].abs().max(self.sub_env[k] * sub_rel);
                            let th = 0.15 * self.sub_env[k];
                            if self.sub_armed[k] && s[k] > th {
                                self.sub_ff[k] = -self.sub_ff[k];
                                self.sub_armed[k] = false;
                            } else if !self.sub_armed[k] && s[k] < -th {
                                self.sub_armed[k] = true;
                            }
                            sub[k] = self.sub_ff[k] * soft(g * 1.5 * s[k].abs());
                        }
                        let sub = self.sub_out.tick(sub);
                        for k in 0..2 {
                            y[k] += ch * 0.9 * soft(2.0 * sub[k]);
                        }
                    }
                    M_CRUSH => {
                        for k in 0..2 {
                            self.hold_phase[k] += self.crush_inc;
                            if self.hold_phase[k] >= 1.0 {
                                self.hold_phase[k] -= 1.0;
                                self.held[k] = y[k];
                            }
                            y[k] = crush_quant(self.held[k], self.crush_step);
                        }
                    }
                    _ => {}
                }
                for (b, on) in self.post.iter_mut().zip(self.post_on) {
                    if on {
                        y = b.tick(y);
                    }
                }
                let dc = self.dc.tick(y);
                for k in 0..2 {
                    y[k] -= dc[k];
                }
                if self.post_low_on {
                    y = self.post_low.tick(y);
                }
                if self.high_cut_on {
                    y = self.high_cut.tick(y);
                }
                // The detectors see the wet with its makeup but before the
                // auto gain, so there is no loop.
                let mut low = [0.0; 2];
                if self.keep_on {
                    low = self.keep_lp[0].tick(dry);
                    low = self.keep_lp[1].tick(low);
                }
                let mut sq = [0.0f32; 4];
                let mut out = [0.0f32; 2];
                for k in 0..2 {
                    let ym = y[k] * makeup;
                    sq[0] += dry[k] * dry[k] - low[k] * low[k];
                    sq[1] += ym * ym;
                    let wet = y[k] * gain + low[k] * low_level;
                    let blend = dry[k] + (wet - dry[k]) * (mix * self.fade);
                    sq[2] += dry[k] * dry[k];
                    sq[3] += blend * blend;
                    out[k] = blend * mix_gain * outg * all;
                }
                self.auto_in += (sq[0].max(0.0) - self.auto_in) * det;
                self.auto_out += (sq[1] - self.auto_out) * det;
                self.auto_dry += (sq[2] - self.auto_dry) * det;
                self.auto_mix += (sq[3] - self.auto_mix) * det;
                if let Some(s) = sc {
                    let p = self.wpos;
                    s[scope::IN + p].set(0.5 * (xin[0] + xin[1]));
                    s[scope::OUT + p].set(0.5 * (out[0] + out[1]));
                    self.wpos = (p + 1) % scope::RING;
                }
                l[i] = out[0];
                r[i] = out[1];
            }
            self.osk = osk;
            start = end;
        }
        if let Some(s) = sc {
            self.frame = self.frame.wrapping_add(1) % 1_000_000;
            s[scope::FRAME].set(self.frame as f32);
            s[scope::WPOS].set(self.wpos as f32);
            s[scope::PEAK].set(peak);
            s[scope::AUTO_DB].set(self.auto_db + self.mix_db);
            s[scope::GATE].set(if self.gate_open { 1.0 } else { 0.0 });
            s[scope::FACTOR].set(self.factor as f32);
        }
    }
}
