//! The signal path:
//!
//! in -> de-clip, de-click, de-crackle (look-ahead `AHEAD`) -> hum notches
//! -> spectral denoise and de-plosive (STFT, `N`) -> out
//!
//! The latency is `AHEAD + N` samples at every setting (2304: 48 ms at
//! 48 kHz), reported to the host so the track stays in time. Delta plays
//! the input (delayed the same) less the output: only what was removed.
//! With every module off the output is the input, delayed, bit for bit.
use crate::denoise::{self, Denoise, BANDS, BINS};
use crate::hum::Hum;
use crate::params::*;
use crate::restore::{self, Restorer, AHEAD};
use niruaudio::dsp::{db_to_gain, Ramp};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;

pub const LATENCY: usize = AHEAD + denoise::N;

pub mod scope {
    use crate::denoise::BANDS;
    /// The hum filter in use: 0, 50 or 60.
    pub const HUM: usize = 0;
    pub const CLICKS: usize = 1;
    pub const CLIPS: usize = 2;
    pub const PLOSIVE_DB: usize = 3;
    pub const CUT_DB: usize = 4;
    /// 0: following the floor, 1: learned profile, 2: learning.
    pub const STATE: usize = 5;
    pub const FRAMES: usize = 6;
    /// Seconds learned.
    pub const LEARNED_S: usize = 7;
    pub const IN: usize = 8;
    pub const OUT: usize = IN + BANDS;
    pub const NOISE: usize = OUT + BANDS;
    pub const LEN: usize = NOISE + BANDS;
}

/// Saved data: the learned profile (frames learned, the rate, the power
/// per bin as f32 bits).
pub const D_FRAMES: usize = 0;
pub const D_RATE: usize = 1;
pub const D_PROFILE: usize = 2;
pub const DATA_LEN: usize = D_PROFILE + BINS;

pub struct Engine {
    sr: f32,
    restore: [Restorer; 2],
    hum: Hum,
    pub denoise: Denoise,
    den_mix: Ramp,
    delta: Ramp,
    out: Ramp,
    dry: Vec<[f32; 2]>,
    dry_pos: usize,
    learning: bool,
    data_seen: u64,
    hum_base: f32,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(8000.0);
        let ramp = |v: f32, s: f32| {
            let mut r = Ramp::new(v);
            r.set_len((s * sr) as u32);
            r
        };
        Engine {
            sr,
            restore: [Restorer::new(sr), Restorer::new(sr)],
            hum: Hum::new(sr),
            denoise: Denoise::new(sr),
            den_mix: ramp(0.0, 0.05),
            delta: ramp(0.0, 0.02),
            out: ramp(1.0, 0.02),
            dry: vec![[0.0; 2]; LATENCY],
            dry_pos: 0,
            learning: false,
            data_seen: u64::MAX,
            hum_base: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for r in self.restore.iter_mut() {
            r.reset();
        }
        self.hum.reset();
        self.denoise.reset();
        self.dry.iter_mut().for_each(|d| *d = [0.0; 2]);
        self.dry_pos = 0;
    }

    /// Read the saved profile when the host restored it.
    fn load(&mut self, sh: &Shared) {
        let gen = sh.data_gen.load(Ordering::Acquire);
        if gen == self.data_seen || sh.data.len() < DATA_LEN {
            return;
        }
        self.data_seen = gen;
        if self.learning {
            return;
        }
        let frames = sh.data_get(D_FRAMES);
        let rate = f32::from_bits(sh.data_get(D_RATE));
        if frames == 0 || (rate - self.sr).abs() > 1.0 {
            self.denoise.learned = false;
            return;
        }
        for (k, p) in self.denoise.profile.iter_mut().enumerate() {
            *p = f32::from_bits(sh.data_get(D_PROFILE + k));
        }
        self.denoise.learned = true;
    }

    /// Keep what was learned: in the engine and in the saved data.
    fn store(&mut self, sh: Option<&Shared>) {
        if !self.denoise.take_learned() {
            return;
        }
        if let Some(sh) = sh.filter(|s| s.data.len() >= DATA_LEN) {
            for (k, v) in self.denoise.profile.iter().enumerate() {
                sh.data_set(D_PROFILE + k, v.to_bits());
            }
            sh.data_set(D_RATE, self.sr.to_bits());
            sh.data_set(D_FRAMES, self.denoise.acc_frames);
            self.data_seen = sh.data_gen.load(Ordering::Acquire);
        }
    }

    pub fn process(&mut self, v: &[f32], shared: Option<&Shared>, l: &mut [f32], r: &mut [f32]) {
        if let Some(sh) = shared {
            self.load(sh);
        }
        let learn = v[LEARN] >= 0.5;
        if learn && !self.learning {
            self.denoise.start_learning();
        }
        if !learn && self.learning {
            self.store(shared);
        }
        self.learning = learn;
        let rs = restore::Settings::new(
            self.sr,
            v[DECLICK],
            v[DECRACKLE],
            v[DECLIP] >= 0.5,
            v[CLIP_LEVEL],
        );
        let hum_mode = (v[HUM].max(0.0) as usize).min(HUM_MODES.len() - 1);
        let bank = match hum_mode {
            HUM_50 => Some(0),
            HUM_60 => Some(1),
            HUM_AUTO => self.hum.detector.found,
            _ => None,
        };
        self.hum_base = match bank {
            Some(0) => 50.0,
            Some(_) => 60.0,
            None => 0.0,
        };
        self.hum.set(
            bank,
            (v[HARMONICS].round().max(0.0) as usize + 1).min(MAX_HARMONICS),
        );
        let amount = v[DEPLOSIVE];
        let denoise_on = v[DENOISE] > PARAMS[DENOISE].min + 0.05;
        let spectral = (denoise_on && !learn) || amount > 0.0 || self.denoise.plosive < 1.0;
        self.den_mix.set(if spectral { 1.0 } else { 0.0 });
        let ds = denoise::Settings {
            floor: if denoise_on {
                db_to_gain(-v[DENOISE])
            } else {
                1.0
            },
            over: db_to_gain(2.0 * v[THRESHOLD]),
            smooth: (v[SMOOTHING] * 0.01).clamp(0.0, 1.0),
            learning: learn,
            plosive: amount,
        };
        self.delta.set(if v[DELTA] >= 0.5 { 1.0 } else { 0.0 });
        self.out.set(db_to_gain(v[OUTPUT]));
        let auto = hum_mode == HUM_AUTO;
        let n = l.len().min(r.len());
        let frames_before = self.denoise.acc_frames;
        for i in 0..n {
            let x = [l[i], r[i]];
            let d = std::mem::replace(&mut self.dry[self.dry_pos], x);
            self.dry_pos = (self.dry_pos + 1) % LATENCY;
            let mut y = [
                self.restore[0].push(x[0], &rs),
                self.restore[1].push(x[1], &rs),
            ];
            if auto {
                self.hum.detector.tick(0.5 * (y[0] + y[1]));
            }
            if !self.hum.idle() {
                let (a, b) = self.hum.tick(y[0], y[1]);
                y = [a, b];
            }
            let (wet, plain) = self.denoise.tick(y, &ds);
            let m = self.den_mix.next();
            let mut o = if m == 0.0 && !self.den_mix.is_moving() {
                plain
            } else {
                [
                    plain[0] + m * (wet[0] - plain[0]),
                    plain[1] + m * (wet[1] - plain[1]),
                ]
            };
            let dl = self.delta.next();
            if dl > 0.0 || self.delta.is_moving() {
                for c in 0..2 {
                    o[c] += dl * ((d[c] - o[c]) - o[c]);
                }
            }
            let g = self.out.next();
            if g != 1.0 {
                o[0] *= g;
                o[1] *= g;
            }
            l[i] = o[0];
            r[i] = o[1];
        }
        // Save the profile now and then while learning (a project saved
        // mid-learn keeps what was heard).
        if learn && self.denoise.acc_frames / 32 != frames_before / 32 {
            self.store(shared);
        }
        if let Some(s) = shared.map(|s| &s.scope).filter(|s| s.len() >= scope::LEN) {
            let dn = &self.denoise;
            s[scope::HUM].set(self.hum_base);
            s[scope::CLICKS].set(self.restore.iter().map(|r| r.clicks as f32).sum());
            s[scope::CLIPS].set(self.restore.iter().map(|r| r.clips as f32).sum());
            s[scope::PLOSIVE_DB].set(20.0 * dn.plosive.max(1e-6).log10());
            s[scope::CUT_DB].set(if denoise_on { dn.cut_db } else { 0.0 });
            s[scope::STATE].set(if learn {
                2.0
            } else if dn.learned {
                1.0
            } else {
                0.0
            });
            s[scope::FRAMES].set(dn.frames as f32);
            s[scope::LEARNED_S].set(dn.acc_frames as f32 * denoise::HOP as f32 / self.sr);
            for b in 0..BANDS {
                s[scope::IN + b].set(dn.band_in[b]);
                s[scope::OUT + b].set(if denoise_on {
                    dn.band_out[b]
                } else {
                    dn.band_in[b]
                });
                s[scope::NOISE + b].set(dn.band_noise[b]);
            }
        }
    }
}

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}
