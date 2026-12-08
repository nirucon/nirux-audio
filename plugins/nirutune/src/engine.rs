//! Live mode: detection, correction and the shifter, sample by sample,
//! plus the automatic key and what the display shows.
use crate::correct::{Corrector, Settings};
use crate::detect::Detector;
use crate::params::*;
use crate::psola::{Ctl, Psola};
use crate::scales;
use crate::*;
use niruaudio::shared::Shared;

/// Points in the live pitch trace (one every 20 ms).
pub const TRACE: usize = 200;

pub struct Engine {
    sr: f32,
    /// Samples in a row with both sides identical (mono detection).
    same_run: usize,
    pub det: Detector,
    pub cor: Corrector,
    pub ps: Psola,
    pub settings: Settings,
    phi: f32,
    mix: f32,
    mix_target: f32,
    mix_k: f32,
    hist: [f32; 12],
    hist_decay: f32,
    pub key_est: usize,
    pub key_conf: f32,
    key_timer: f32,
    hop_s: f32,
    scale: usize,
    // Display.
    sm_pitch: f32,
    sm_nv: f32,
    sm_out: f32,
    voiced_for: f32,
    trace_left: usize,
    trace_hop: usize,
    trace_pos: usize,
    pub hops: u64,
}

impl Engine {
    pub fn new(sr: f32, range: usize) -> Self {
        let (lo, hi) = range_hz(range);
        let det = Detector::new(sr, lo, hi);
        let hop_s = det.hop as f32 / sr;
        let lat = latency_for(range, sr);
        Engine {
            same_run: 0,
            sr,
            cor: Corrector::new(hop_s),
            ps: Psola::new(lat, sr / lo, sr, true),
            det,
            settings: Settings::default(),
            phi: 1.0,
            mix: 1.0,
            mix_target: 1.0,
            mix_k: 1.0 - (-1.0 / (0.01 * sr)).exp(),
            hist: [0.0; 12],
            hist_decay: (-hop_s / 40.0).exp(),
            key_est: 0,
            key_conf: 0.0,
            key_timer: 0.0,
            hop_s,
            scale: 0,
            sm_pitch: 0.0,
            sm_nv: 0.0,
            sm_out: 0.0,
            voiced_for: 0.0,
            trace_left: 1,
            trace_hop: ((0.02 * sr) as usize).max(1),
            trace_pos: 0,
            hops: 0,
        }
    }

    pub fn latency(&self) -> usize {
        self.ps.latency()
    }

    pub fn reset(&mut self) {
        self.same_run = 0;
        self.det.reset();
        self.cor.reset();
        self.ps.reset();
        self.mix = self.mix_target;
    }

    /// Read the knobs (once per block).
    pub fn set(&mut self, v: &[f32], mask: u16) {
        self.scale = v[SCALE] as usize;
        self.settings = Settings {
            style: v[STYLE] as usize,
            mask,
            amount: v[AMOUNT] * 0.01,
            speed_ms: v[SPEED],
            humanize: v[HUMANIZE] * 0.01,
            vibrato: v[VIBRATO] * 0.01,
            tolerance_cents: v[TOLERANCE],
            glide: v[GLIDE] * 0.01,
        };
        self.phi = 2f32.powf(v[FORMANT] / 12.0);
        self.det.set_sensitivity(v[DETECT] * 0.01);
        self.mix_target = v[MIX] * 0.01;
    }

    pub fn prime(&mut self) {
        self.mix = self.mix_target;
    }

    fn hop(&mut self) {
        self.hops += 1;
        let sr = self.sr;
        let p = self.det.out;
        let midi = p.voiced.then(|| scales::hz_to_midi(p.hz(sr)));
        self.cor.update(midi, &self.settings);
        let c = &self.cor;
        self.ps.ctl = Ctl {
            voiced: p.voiced,
            period: p.period,
            ratio: 2f32.powf(c.shift.clamp(-12.0, 12.0) / 12.0),
            formant: self.phi,
            lock: if c.lock_hz > 0.0 { sr / c.lock_hz } else { 0.0 },
            lock_amount: c.lock_amount,
        };
        // The automatic key: time on each pitch class, steady notes count most.
        let dt = self.hop_s;
        for h in self.hist.iter_mut() {
            *h *= self.hist_decay;
        }
        if midi.is_some() && c.pitch > 0.0 {
            let pc = (c.pitch.round() as i32).rem_euclid(12) as usize;
            let steady = if (c.pitch - c.pitch.round()).abs() < 0.35 {
                1.0
            } else {
                0.3
            };
            self.hist[pc] += dt * p.clarity * steady;
        }
        self.key_timer += dt;
        if self.key_timer >= 0.25 {
            self.key_timer = 0.0;
            let total: f32 = self.hist.iter().sum();
            let (k, conf) = scales::estimate_key(&self.hist, self.scale);
            self.key_est = k;
            // Trust grows with a few seconds of singing.
            self.key_conf = conf * (total / 3.0).clamp(0.0, 1.0);
        }
        // Smoothed values for the meter.
        if midi.is_some() {
            self.voiced_for += dt;
            let out = c.raw + c.shift;
            if self.voiced_for <= dt * 1.5 {
                self.sm_pitch = c.raw;
                self.sm_nv = c.pitch;
                self.sm_out = out;
            } else {
                let k = 1.0 - (-dt / 0.04).exp();
                self.sm_pitch += k * (c.raw - self.sm_pitch);
                self.sm_nv += k * (c.pitch - self.sm_nv);
                self.sm_out += k * (out - self.sm_out);
            }
        } else {
            self.voiced_for = 0.0;
        }
    }

    /// Process a block in place: Live correction when `live`, else the
    /// input delayed by the latency (Edit mode).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], live: bool, shared: &Shared) {
        // Mono once both sides have been the same for longer than any
        // grain reaches back, per sample: never by host block, so the sound
        // does not depend on the block size and a stereo tail is never
        // collapsed by a block of digital silence.
        let mono_after = (0.05 * self.sr) as usize;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if a.to_bits() == b.to_bits() {
                self.same_run = self.same_run.saturating_add(1);
            } else {
                self.same_run = 0;
            }
            let mono = self.same_run > mono_after;
            self.ps.mono = mono;
            let x = if mono { *a } else { 0.5 * (*a + *b) };
            if self.det.push(x) {
                self.hop();
            }
            let (wl, wr) = self.ps.process(*a, *b);
            let (dl, dr) = (self.ps.dry(0), self.ps.dry(1));
            if live {
                self.mix += self.mix_k * (self.mix_target - self.mix);
                *a = dl + self.mix * (wl - dl);
                *b = dr + self.mix * (wr - dr);
            } else {
                *a = dl;
                *b = dr;
            }
            self.trace_left -= 1;
            if self.trace_left == 0 {
                self.trace_left = self.trace_hop;
                let v = self.voiced_for > 0.0;
                let k = self.trace_pos % TRACE;
                let put = |slot: usize, x: f32| {
                    if let Some(s) = shared.scope.get(slot + k) {
                        s.set(x);
                    }
                };
                put(SC_TRACE_IN, if v { self.sm_pitch } else { 0.0 });
                put(SC_TRACE_OUT, if v { self.sm_out } else { 0.0 });
                put(SC_TRACE_TGT, if v { self.cor.target } else { 0.0 });
                self.trace_pos += 1;
                shared.scope[SC_TRACE_POS].set((self.trace_pos % (1 << 20)) as f32);
            }
        }
    }

    /// The meter values for the display.
    pub fn publish(&self, shared: &Shared) {
        let v = self.voiced_for > 0.0;
        let sc = &shared.scope;
        sc[SC_VOICED].set(if v { 1.0 } else { 0.0 });
        sc[SC_PITCH].set(if v { self.sm_pitch } else { 0.0 });
        sc[SC_NV].set(if v { self.sm_nv } else { 0.0 });
        sc[SC_OUT].set(if v { self.sm_out } else { 0.0 });
        sc[SC_TARGET].set(if v { self.cor.target } else { 0.0 });
        sc[SC_KEY_EST].set(self.key_est as f32);
        sc[SC_KEY_CONF].set(self.key_conf);
        sc[SC_LATENCY].set(self.latency() as f32 * 1000.0 / self.sr);
    }
}
