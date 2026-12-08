//! The vocal chain:
//!
//! low cut -> gate -> resonance suppressor (STFT) -> leveler -> tone EQ
//!   -> de-esser and consonant tamer (1 ms look-ahead) -> compressor
//!   -> warmth (2x oversampled) -> output
//!
//! The low cut comes first so rumble never opens the gate or drives the
//! dynamics. The leveler comes before the de-esser and the compressor so
//! their thresholds see the same level from take to take, and the tone EQ
//! comes before the de-esser so an Air or Presence boost is de-essed too.
//! Everything is in series (no dry path), so the latency is the STFT
//! frame, the de-esser look-ahead and the 4 samples of the oversampler
//! (a plain 4 sample delay stands in for it while Warmth is at zero, so
//! the chain is exactly transparent there), reported exactly.
//!
//! Work is done in chunks of 32 samples: parameters are smoothed and
//! filters redesigned per chunk (only while they move), the rest is per
//! sample. No allocation after `new`.
use crate::filter::Biquad;
use crate::params::*;
use crate::suppressor::{Settings, Suppressor, BANDS};
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::dsp::{db_to_gain, Shape};
use niruaudio::shared::AtomicF32;

const CHUNK: usize = 32;
/// Look-ahead of the de-esser and the consonant tamer.
const LOOKAHEAD_MS: f32 = 1.0;
const DELAY: usize = 256;
/// The low-frequency group delay of the kit's 2x oversampler (3.9
/// samples), rounded; the bypass path uses the same delay.
const OS_DELAY: usize = 4;

/// The scope slots shared with the editor.
pub mod scope {
    use super::BANDS;
    pub const SPEC: usize = 0;
    pub const RED: usize = BANDS;
    pub const HIST: usize = 2 * BANDS;
    pub const HIST_LEN: usize = 128;
    pub const HIST_POS: usize = HIST + HIST_LEN;
    pub const FRAME: usize = HIST_POS + 1;
    pub const LATENCY_MS: usize = FRAME + 1;
    pub const LEVEL_GAIN: usize = LATENCY_MS + 1;
    pub const DEESS_RED: usize = LEVEL_GAIN + 1;
    pub const COMP_RED: usize = DEESS_RED + 1;
    pub const RES_RED: usize = COMP_RED + 1;
    pub const LEN: usize = RES_RED + 1;
}

/// log2 with a small error (about 1e-4), for detectors.
#[inline]
pub fn fast_log2(x: f32) -> f32 {
    let x = x.max(1e-30);
    let bits = x.to_bits();
    let e = ((bits >> 23) & 255) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    // A quintic fit of log2(1 + t) on [0, 1): error below 3e-5 (as in NIRUTAPE).
    let t = m - 1.0;
    e as f32
        + t * (1.441_825_1
            + t * (-0.708_674_9 + t * (0.415_397_8 + t * (-0.194_390_4 + t * 0.045_870_75))))
}

/// 2^x with a small error, for gains.
#[inline]
pub fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    let i = x.floor();
    let f = x - i;
    let p = 1.0 + f * (0.695_976_1 + f * (0.224_554_5 + f * 0.079_440_24));
    f32::from_bits(((i as i32 + 127) as u32) << 23) * p
}

#[inline]
fn db_fast(x: f32) -> f32 {
    6.020_6 * fast_log2(x)
}

#[inline]
fn gain_fast(db: f32) -> f32 {
    fast_exp2(db * (1.0 / 6.020_6))
}

#[inline]
fn coef(sr: f32, ms: f32) -> f32 {
    niruaudio::dsp::time_coef(sr, ms)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A rational tanh, exact enough for a saturator and cheap.
#[inline]
fn soft_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// A second-order all-pass (for a Regalia-Mitra bell whose depth can move
/// every sample without redesigning anything).
#[derive(Clone, Copy, Default)]
struct Allpass2 {
    k1: f32,
    k2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Allpass2 {
    fn design(&mut self, sr: f32, centre: f32, bandwidth: f32) {
        let w0 = std::f32::consts::TAU * centre.min(sr * 0.45) / sr;
        let bw = (std::f32::consts::TAU * bandwidth / sr).min(2.8);
        let t = (bw * 0.5).tan();
        self.k1 = -w0.cos();
        self.k2 = (1.0 - t) / (1.0 + t);
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let c = self.k1 * (1.0 + self.k2);
        let y = self.k2 * x + c * self.x1 + self.x2 - c * self.y1 - self.k2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Smoothed copies of the continuous parameters (per chunk).
#[derive(Clone, Copy, Default)]
struct Smooth {
    low_cut: f32,
    body: f32,
    presence: f32,
    air: f32,
    ds_freq: f32,
    warmth: f32,
    output: f32,
    makeup: f32,
}

pub struct Chain {
    sr: f32,
    la: usize,
    fresh: bool,
    s: Smooth,
    designed: Smooth,
    // Low cut: 4th-order Butterworth.
    hpf: [[Biquad; 2]; 2],
    // Gate.
    gate_env: f32,
    gate_open: bool,
    gate_hold: u32,
    gate_gain: f32,
    // Suppressor.
    pub sup: Suppressor,
    // Leveler.
    lev_ms: f32,
    lev_db: f32,
    lev_gain: f32,
    // Tone.
    body: [Biquad; 2],
    presence: [Biquad; 2],
    air: [Biquad; 2],
    // De-esser: a 4th-order high-pass detector on the undelayed signal,
    // a dynamic state-variable high shelf on the delayed one.
    ds_det: [[Biquad; 2]; 2],
    ds_g0: f32,
    ds_ic: [[f32; 2]; 2],
    ds_band: f32,
    ds_full: f32,
    ds_red: f32,
    xd: [[f32; DELAY]; 2],
    dpos: usize,
    /// How much of the de-esser's Listen signal is heard (0..1): Listen
    /// crossfades over 10 ms instead of switching paths at once.
    listen_mix: f32,
    // Consonant tamer.
    ct_hp: [Biquad; 2],
    ct_lp: [Biquad; 2],
    ct_fast: f32,
    ct_slow: f32,
    ct_red: f32,
    ct_ap: [Allpass2; 2],
    // Compressor.
    comp_red: f32,
    // Warmth.
    os: [Oversampler; 2],
    os_mix: f32,
    byp: [[f32; 8]; 2],
    bpos: usize,
    // Meters and display.
    pub reduction_db: f32,
    pub deess_db: f32,
    pub comp_db: f32,
    disp_spec: [f32; BANDS],
    disp_red: [f32; BANDS],
    frame: u32,
    hist_pos: usize,
    hist_count: usize,
    hist_min: f32,
    hist_max: f32,
}

impl Chain {
    pub fn new(sr: f32, low_latency: bool) -> Self {
        let mut os = Oversampler::new();
        os.set_factor(2);
        let la = ((LOOKAHEAD_MS * 0.001 * sr).round() as usize).clamp(1, DELAY - 1);
        let mut c = Chain {
            sr,
            la,
            fresh: true,
            s: Smooth::default(),
            designed: Smooth::default(),
            hpf: [[Biquad::default(); 2]; 2],
            gate_env: 0.0,
            gate_open: false,
            gate_hold: 0,
            gate_gain: 1.0,
            sup: Suppressor::new(sr, low_latency),
            lev_ms: 0.0,
            lev_db: 0.0,
            lev_gain: 1.0,
            body: [Biquad::default(); 2],
            presence: [Biquad::default(); 2],
            air: [Biquad::default(); 2],
            ds_det: [[Biquad::default(); 2]; 2],
            ds_g0: 0.5,
            ds_ic: [[0.0; 2]; 2],
            ds_band: 0.0,
            ds_full: 0.0,
            ds_red: 0.0,
            xd: [[0.0; DELAY]; 2],
            dpos: 0,
            listen_mix: 0.0,
            ct_hp: [Biquad::default(); 2],
            ct_lp: [Biquad::default(); 2],
            ct_fast: 0.0,
            ct_slow: 0.0,
            ct_red: 0.0,
            ct_ap: [Allpass2::default(); 2],
            comp_red: 0.0,
            os: [os; 2],
            os_mix: 0.0,
            byp: [[0.0; 8]; 2],
            bpos: 0,
            reduction_db: 0.0,
            deess_db: 0.0,
            comp_db: 0.0,
            disp_spec: [-120.0; BANDS],
            disp_red: [0.0; BANDS],
            frame: 0,
            hist_pos: 0,
            hist_count: 0,
            hist_min: 0.0,
            hist_max: 0.0,
        };
        for ch in 0..2 {
            c.ct_hp[ch].design(Shape::HighPass, sr, 2000.0, 0.707, 0.0);
            c.ct_lp[ch].design(Shape::LowPass, sr, 9000.0, 0.707, 0.0);
            c.ct_ap[ch].design(sr, 4500.0, 8000.0);
        }
        c
    }

    /// Switch the STFT size (outside `process`: on activation or reset).
    pub fn set_low_latency(&mut self, on: bool) {
        if (self.sup.frame() != crate::suppressor::frame_len(self.sr, false)) != on {
            self.sup.configure(on);
        }
    }

    pub fn latency(&self) -> usize {
        self.sup.latency() + self.la + OS_DELAY
    }

    /// Whether the suppressor runs its short (low latency) frame.
    pub fn is_low_latency(&self) -> bool {
        self.sup.frame() != crate::suppressor::frame_len(self.sr, false)
    }

    pub fn reset(&mut self) {
        self.fresh = true;
        for st in self.hpf.iter_mut().chain(self.ds_det.iter_mut()) {
            for b in st.iter_mut() {
                b.reset();
            }
        }
        for b in self
            .body
            .iter_mut()
            .chain(self.presence.iter_mut())
            .chain(self.air.iter_mut())
            .chain(self.ct_hp.iter_mut())
            .chain(self.ct_lp.iter_mut())
        {
            b.reset();
        }
        for a in self.ct_ap.iter_mut() {
            a.reset();
        }
        for o in self.os.iter_mut() {
            o.reset();
        }
        self.gate_env = 0.0;
        self.gate_open = false;
        self.gate_hold = 0;
        self.gate_gain = 1.0;
        self.sup.reset();
        self.lev_ms = 0.0;
        self.lev_db = 0.0;
        self.lev_gain = 1.0;
        self.ds_band = 0.0;
        self.ds_full = 0.0;
        self.ds_red = 0.0;
        self.ds_ic = [[0.0; 2]; 2];
        self.xd = [[0.0; DELAY]; 2];
        self.dpos = 0;
        self.listen_mix = 0.0;
        self.os_mix = 0.0;
        self.byp = [[0.0; 8]; 2];
        self.bpos = 0;
        self.ct_fast = 0.0;
        self.ct_slow = 0.0;
        self.ct_red = 0.0;
        self.comp_red = 0.0;
        self.reduction_db = 0.0;
        self.deess_db = 0.0;
        self.comp_db = 0.0;
    }

    fn targets(v: &[f32]) -> Smooth {
        let comp_ratio = v[COMP_RATIO].max(1.0);
        // Auto makeup: half the static reduction at a typical vocal peak
        // (the leveler's target plus a crest of 9 dB when it rides).
        let ref_db = if v[LEVEL_RANGE] > 0.05 {
            v[LEVEL_TARGET]
        } else {
            -20.0
        } + 9.0;
        let makeup = 0.5 * comp_static(ref_db - v[COMP_THRESHOLD], comp_ratio);
        Smooth {
            low_cut: v[LOW_CUT].log2(),
            body: v[BODY],
            presence: v[PRESENCE],
            air: v[AIR],
            ds_freq: v[DEESS_FREQ].log2(),
            warmth: v[WARMTH] * 0.01,
            output: v[OUTPUT],
            makeup,
        }
    }

    fn smooth_params(&mut self, v: &[f32]) {
        let t = Self::targets(v);
        if self.fresh {
            self.s = t;
        } else {
            let a = coef(self.sr, 25.0 / CHUNK as f32);
            let step = |s: &mut f32, t: f32, eps: f32| {
                *s += a * (t - *s);
                if (t - *s).abs() < eps {
                    *s = t;
                }
            };
            step(&mut self.s.low_cut, t.low_cut, 1e-4);
            step(&mut self.s.body, t.body, 1e-3);
            step(&mut self.s.presence, t.presence, 1e-3);
            step(&mut self.s.air, t.air, 1e-3);
            step(&mut self.s.ds_freq, t.ds_freq, 1e-4);
            step(&mut self.s.warmth, t.warmth, 1e-5);
            step(&mut self.s.output, t.output, 1e-4);
            step(&mut self.s.makeup, t.makeup, 1e-4);
        }
        let sr = self.sr;
        let force = self.fresh;
        let d = &mut self.designed;
        if force || d.low_cut != self.s.low_cut {
            let f = self.s.low_cut.exp2();
            for ch in 0..2 {
                self.hpf[0][ch].design(Shape::HighPass, sr, f, 0.541_2, 0.0);
                self.hpf[1][ch].design(Shape::HighPass, sr, f, 1.306_6, 0.0);
            }
            d.low_cut = self.s.low_cut;
        }
        if force || d.body != self.s.body {
            for b in self.body.iter_mut() {
                b.design(Shape::Peak, sr, 250.0, 0.9, self.s.body);
            }
            d.body = self.s.body;
        }
        if force || d.presence != self.s.presence {
            for b in self.presence.iter_mut() {
                b.design(Shape::Peak, sr, 4000.0, 0.8, self.s.presence);
            }
            d.presence = self.s.presence;
        }
        if force || d.air != self.s.air {
            for b in self.air.iter_mut() {
                b.design(Shape::HighShelf, sr, 12000.0, 0.707, self.s.air);
            }
            d.air = self.s.air;
        }
        if force || d.ds_freq != self.s.ds_freq {
            let f = self.s.ds_freq.exp2();
            for ch in 0..2 {
                self.ds_det[0][ch].design(Shape::HighPass, sr, f, 0.541_2, 0.0);
                self.ds_det[1][ch].design(Shape::HighPass, sr, f, 1.306_6, 0.0);
            }
            // The shelf's midpoint sits a little below the frequency so
            // the full range is reached at it.
            let fc = (0.75 * f).min(0.45 * sr);
            self.ds_g0 = (std::f32::consts::PI * fc / sr).tan();
            d.ds_freq = self.s.ds_freq;
        }
        self.fresh = false;
    }

    /// Process a stereo block in place. `scope` receives the display data.
    pub fn process(
        &mut self,
        v: &[f32],
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        let sr = self.sr;
        self.sup.settings = Settings {
            depth: v[RES_DEPTH] * 0.01,
            sharpness: v[RES_SHARPNESS] * 0.01,
            selectivity: v[RES_SELECTIVITY] * 0.01,
            speed: v[RES_SPEED] * 0.01,
            low_hz: v[RES_LOW],
            high_hz: v[RES_HIGH],
        };
        // Gate.
        let gate_on = v[GATE_RANGE] > 0.05;
        let g_open = db_to_gain(v[GATE_THRESHOLD]);
        let g_close = db_to_gain(v[GATE_THRESHOLD] - 4.0);
        let g_floor = db_to_gain(-v[GATE_RANGE]);
        let g_hold = (v[GATE_HOLD] * 0.001 * sr) as u32;
        let g_env_rel = 1.0 - coef(sr, 10.0);
        let g_att = coef(sr, 0.5);
        let g_rel = coef(sr, 70.0);
        // Leveler.
        let lev_range = v[LEVEL_RANGE];
        let lev_target = v[LEVEL_TARGET];
        let lev_det = coef(sr, 400.0);
        let lev_tau_ms = 3000.0 * 0.06f32.powf(v[LEVEL_SPEED] * 0.01);
        let lev_a = coef(sr, lev_tau_ms / CHUNK as f32);
        // De-esser.
        let ds_thr = v[DEESS_THRESHOLD];
        let ds_range = v[DEESS_RANGE];
        let ds_det_att = coef(sr, 0.3);
        let ds_det_rel = coef(sr, 25.0);
        let ds_att = coef(sr, 0.5);
        let ds_rel = coef(sr, 40.0);
        let listen_to = if v[DEESS_LISTEN] >= 0.5 { 1.0 } else { 0.0 };
        let listen_step = 1.0 / (0.01 * sr);
        // Consonant tamer.
        let ct_amt = v[CONSONANT] * 0.01;
        let ct_fast_a = coef(sr, 0.25);
        let ct_slow_a = coef(sr, 30.0);
        let ct_att = coef(sr, 0.2);
        let ct_rel = coef(sr, 15.0);
        // Compressor.
        let c_thr = v[COMP_THRESHOLD];
        let c_ratio = v[COMP_RATIO].max(1.0);
        let c_on = c_ratio > 1.001;
        let c_att = coef(sr, v[COMP_ATTACK]);
        let c_rel = coef(sr, v[COMP_RELEASE]);

        let la = self.la;
        let mut max_ds = 0.0f32;
        let mut max_comp = 0.0f32;
        let mut max_total = 0.0f32;
        let n = l.len().min(r.len());
        let mut start = 0;
        while start < n {
            let end = (start + CHUNK).min(n);
            let len = end - start;
            let prev = self.s;
            self.smooth_params(v);
            let s = self.s;
            // Leveler gain for this chunk.
            let lev_start = self.lev_gain;
            if lev_range > 0.01 {
                let rms_db = 10.0 * (self.lev_ms + 1e-20).log10();
                let active = rms_db > lev_target - 30.0 && rms_db > -60.0 && self.gate_gain > 0.5;
                if active {
                    let want = (lev_target - rms_db).clamp(-lev_range, lev_range);
                    self.lev_db += lev_a * (want - self.lev_db);
                }
                self.lev_db = self.lev_db.clamp(-lev_range, lev_range);
            } else {
                self.lev_db += lev_a.max(0.05) * (0.0 - self.lev_db);
                if self.lev_db.abs() < 1e-4 {
                    self.lev_db = 0.0;
                }
            }
            self.lev_gain = db_to_gain(self.lev_db);
            let lev_step = (self.lev_gain - lev_start) / len as f32;
            let out_start = db_to_gain(prev.output);
            let out_step = (db_to_gain(s.output) - out_start) / len as f32;
            let mk_start = prev.makeup;
            let mk_step = (s.makeup - prev.makeup) / len as f32;
            let w_start = prev.warmth;
            let w_step = (s.warmth - prev.warmth) / len as f32;
            let os_target = if v[WARMTH] > 0.0 || s.warmth > 1e-5 {
                1.0
            } else {
                0.0
            };
            if os_target > 0.0 && self.os_mix == 0.0 {
                for o in self.os.iter_mut() {
                    o.reset();
                }
            }
            let os_run = os_target > 0.0 || self.os_mix > 0.0;
            let os_end = {
                let step = len as f32 / (0.01 * sr);
                if os_target > self.os_mix {
                    (self.os_mix + step).min(1.0)
                } else {
                    (self.os_mix - step).max(0.0)
                }
            };
            let os_step = (os_end - self.os_mix) / len as f32;
            for i in 0..len {
                let k = start + i;
                let fi = (i + 1) as f32;
                let mut x = [l[k], r[k]];
                // Low cut.
                for (ch, xc) in x.iter_mut().enumerate() {
                    let t = self.hpf[0][ch].tick(*xc);
                    *xc = self.hpf[1][ch].tick(t);
                }
                // Gate.
                if gate_on {
                    let lvl = x[0].abs().max(x[1].abs());
                    self.gate_env = lvl.max(self.gate_env * g_env_rel);
                    if self.gate_env > g_open {
                        self.gate_open = true;
                        self.gate_hold = g_hold;
                    } else if self.gate_env < g_close {
                        if self.gate_hold > 0 {
                            self.gate_hold -= 1;
                        } else {
                            self.gate_open = false;
                        }
                    }
                    let t = if self.gate_open { 1.0 } else { g_floor };
                    self.gate_gain +=
                        if t > self.gate_gain { g_att } else { g_rel } * (t - self.gate_gain);
                } else {
                    self.gate_gain += g_att * (1.0 - self.gate_gain);
                }
                x[0] *= self.gate_gain;
                x[1] *= self.gate_gain;
                // Resonance suppressor.
                let (a, b) = self.sup.tick(x[0], x[1]);
                x = [a, b];
                // Leveler.
                self.lev_ms += lev_det * (0.5 * (x[0] * x[0] + x[1] * x[1]) - self.lev_ms);
                let lg = lev_start + lev_step * fi;
                x[0] *= lg;
                x[1] *= lg;
                // Tone.
                for (ch, xc) in x.iter_mut().enumerate() {
                    *xc = self.air[ch].tick(self.presence[ch].tick(self.body[ch].tick(*xc)));
                }
                // De-esser detector and split (undelayed).
                let mut hi = [0.0f32; 2];
                let mut ct = [0.0f32; 2];
                for ch in 0..2 {
                    let t = self.ds_det[0][ch].tick(x[ch]);
                    hi[ch] = self.ds_det[1][ch].tick(t);
                    let t = self.ct_hp[ch].tick(x[ch]);
                    ct[ch] = self.ct_lp[ch].tick(t);
                }
                let band = (hi[0] * hi[0]).max(hi[1] * hi[1]);
                let full = (x[0] * x[0]).max(x[1] * x[1]);
                self.ds_band += if band > self.ds_band {
                    ds_det_att
                } else {
                    ds_det_rel
                } * (band - self.ds_band);
                self.ds_full += if full > self.ds_full {
                    ds_det_att
                } else {
                    ds_det_rel
                } * (full - self.ds_full);
                let mut ds_t = 0.0;
                if ds_range > 0.01 {
                    let band_db = 0.5 * db_fast(self.ds_band + 1e-20);
                    let full_db = 0.5 * db_fast(self.ds_full + 1e-20);
                    // Only when the band carries the sound (an S), not
                    // when it is the bright edge of a loud vowel.
                    let w = smoothstep(-15.0, -6.0, band_db - full_db);
                    let over = band_db - ds_thr;
                    let soft = if over <= -3.0 {
                        0.0
                    } else if over < 3.0 {
                        (over + 3.0) * (over + 3.0) / 12.0
                    } else {
                        over
                    };
                    ds_t = (0.8 * soft).min(ds_range) * w;
                }
                self.ds_red +=
                    if ds_t > self.ds_red { ds_att } else { ds_rel } * (ds_t - self.ds_red);
                // Consonant tamer detector: a fast against a slow energy
                // in 2-9 kHz; a jump is a T, K or P.
                let mut ct_t = 0.0;
                if ct_amt > 0.0 {
                    let e = (ct[0] * ct[0]).max(ct[1] * ct[1]);
                    self.ct_fast += ct_fast_a * (e - self.ct_fast);
                    self.ct_slow += ct_slow_a * (e - self.ct_slow);
                    if self.ct_fast > 1e-8 {
                        let jump = 0.5 * db_fast((self.ct_fast + 1e-20) / (self.ct_slow + 1e-12));
                        ct_t = ((jump - 6.0) * 1.5).clamp(0.0, 20.0) * ct_amt;
                    }
                } else {
                    self.ct_fast = 0.0;
                    self.ct_slow = 0.0;
                }
                self.ct_red +=
                    if ct_t > self.ct_red { ct_att } else { ct_rel } * (ct_t - self.ct_red);
                // Delayed path.
                let p = self.dpos;
                let q = (p + DELAY - la) % DELAY;
                let mut heard = [0.0f32; 2];
                let ctg = gain_fast(-self.ct_red);
                // Simper's high shelf, A = 10^(-red/40); exactly the input
                // when nothing is reduced.
                let sqa = gain_fast(-0.25 * self.ds_red);
                let a = sqa * sqa;
                const K: f32 = std::f32::consts::SQRT_2;
                let g = self.ds_g0 * sqa;
                let a1 = 1.0 / (1.0 + g * (g + K));
                let a2 = g * a1;
                let a3 = g * a2;
                let (m0, m1, m2) = (a * a, K * (1.0 - a) * a, 1.0 - a * a);
                for ch in 0..2 {
                    self.xd[ch][p] = x[ch];
                    let v0 = self.xd[ch][q];
                    let ic = &mut self.ds_ic[ch];
                    let v3 = v0 - ic[1];
                    let v1 = a1 * ic[0] + a2 * v3;
                    let v2 = ic[1] + a2 * ic[0] + a3 * v3;
                    ic[0] = 2.0 * v1 - ic[0];
                    ic[1] = 2.0 * v2 - ic[1];
                    let y = m0 * v0 + m1 * v1 + m2 * v2;
                    heard[ch] = v0 - y;
                    let bp = 0.5 * (y - self.ct_ap[ch].tick(y));
                    x[ch] = y - (1.0 - ctg) * bp;
                }
                self.dpos = (p + 1) % DELAY;
                let dsr = self.ds_red.max(self.ct_red);
                max_ds = max_ds.max(dsr);
                // Compressor.
                let mut cr = 0.0;
                {
                    if c_on {
                        let lvl = db_fast(x[0].abs().max(x[1].abs()) + 1e-12);
                        let t = comp_static(lvl - c_thr, c_ratio);
                        self.comp_red +=
                            if t > self.comp_red { c_att } else { c_rel } * (t - self.comp_red);
                        cr = self.comp_red;
                        let g = gain_fast(mk_start + mk_step * fi - self.comp_red);
                        x[0] *= g;
                        x[1] *= g;
                    } else {
                        self.comp_red = 0.0;
                    }
                    // Warmth, crossfaded with a plain delay of the same
                    // length while it is at zero.
                    let w = w_start + w_step * fi;
                    let mix = self.os_mix + os_step * fi;
                    let drive = 1.0 + 4.0 * w;
                    let bias = 0.2 * w;
                    let tb = soft_tanh(bias);
                    let norm = 1.0 / (drive * (1.0 - tb * tb));
                    let bp = self.bpos;
                    let bq = (bp + 8 - OS_DELAY) % 8;
                    for (ch, xc) in x.iter_mut().enumerate() {
                        let dry = *xc;
                        self.byp[ch][bp] = dry;
                        let delayed = self.byp[ch][bq];
                        if os_run {
                            let wet = self.os[ch].process(dry, |u| {
                                let sat = (soft_tanh(drive * u + bias) - tb) * norm;
                                u + w * (sat - u)
                            });
                            *xc = delayed + mix * (wet - delayed);
                        } else {
                            *xc = delayed;
                        }
                    }
                    self.bpos = (bp + 1) % 8;
                }
                max_comp = max_comp.max(cr);
                let total = dsr + cr + (-self.lev_db).max(0.0);
                max_total = max_total.max(total);
                // Listen: what the de-esser removes, faded in and out.
                if self.listen_mix != listen_to {
                    self.listen_mix = if listen_to > self.listen_mix {
                        (self.listen_mix + listen_step).min(1.0)
                    } else {
                        (self.listen_mix - listen_step).max(0.0)
                    };
                }
                if self.listen_mix > 0.0 {
                    for (xc, h) in x.iter_mut().zip(heard) {
                        *xc += self.listen_mix * (h - *xc);
                    }
                }
                let og = out_start + out_step * fi;
                l[k] = x[0] * og;
                r[k] = x[1] * og;
            }
            self.os_mix = os_end;
            start = end;
        }
        self.reduction_db = max_total;
        self.deess_db = max_ds;
        self.comp_db = max_comp;
        if let Some(sc) = scope {
            self.publish(sc, n);
        }
    }

    fn publish(&mut self, sc: &[AtomicF32], n: usize) {
        if sc.len() < scope::LEN {
            return;
        }
        // About 20 pictures a second.
        let per = ((self.sr / 20.0) / self.sup.hop_len() as f32).max(1.0) as u32;
        if self.sup.hops >= per {
            for b in 0..BANDS {
                let s = self.sup.spec_acc[b].max(-120.0);
                let d = &mut self.disp_spec[b];
                *d = if s > *d { s } else { *d + 0.3 * (s - *d) };
                let rd = self.sup.red_acc[b];
                let e = &mut self.disp_red[b];
                *e = if rd > *e { rd } else { *e + 0.35 * (rd - *e) };
                sc[scope::SPEC + b].set(*d);
                sc[scope::RED + b].set(*e);
                self.sup.spec_acc[b] = -200.0;
                self.sup.red_acc[b] = 0.0;
            }
            self.sup.hops = 0;
            self.frame = self.frame.wrapping_add(1);
            sc[scope::FRAME].set(self.frame as f32);
            sc[scope::LATENCY_MS].set(self.latency() as f32 * 1000.0 / self.sr);
            sc[scope::LEVEL_GAIN].set(self.lev_db);
            sc[scope::DEESS_RED].set(self.deess_db);
            sc[scope::COMP_RED].set(self.comp_db);
            sc[scope::RES_RED].set(self.sup.max_red);
        }
        // Leveler history: one point every 0.1 s (min/max of the gain).
        if self.hist_count == 0 {
            self.hist_min = self.lev_db;
            self.hist_max = self.lev_db;
        }
        self.hist_min = self.hist_min.min(self.lev_db);
        self.hist_max = self.hist_max.max(self.lev_db);
        self.hist_count += n;
        if self.hist_count as f32 >= 0.1 * self.sr {
            let mid = 0.5 * (self.hist_min + self.hist_max);
            sc[scope::HIST + self.hist_pos].set(mid);
            self.hist_pos = (self.hist_pos + 1) % scope::HIST_LEN;
            sc[scope::HIST_POS].set(self.hist_pos as f32);
            self.hist_count = 0;
        }
    }
}

/// The compressor's static reduction (dB, positive) for a level `over`
/// the threshold, with a 6 dB soft knee.
pub fn comp_static(over: f32, ratio: f32) -> f32 {
    const KNEE: f32 = 6.0;
    let s = 1.0 - 1.0 / ratio.max(1.0);
    if over <= -KNEE * 0.5 {
        0.0
    } else if over < KNEE * 0.5 {
        let t = over + KNEE * 0.5;
        s * t * t / (2.0 * KNEE)
    } else {
        s * over
    }
}
