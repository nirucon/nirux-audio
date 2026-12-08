//! The dynamics section: an expander/gate, then the compressor, both
//! keyed from the section's own input through the sidechain high-pass,
//! stereo linked (one gain for both sides, so the image never moves).
//!
//! Compressor types (feed-forward, gain computed in dB):
//! - VCA: a peak detector, a firm knee, the attack and release as set.
//!   Punchy and exact.
//! - Diode: the diode bridge. A wide knee whose ratio rises as it digs
//!   in, attack no faster than 1 ms; it adds even harmonics with the gain
//!   reduction (through the output stage).
//! - Opto: an RMS detector, a very soft knee, an attack no faster than
//!   3 ms and a release that slows the longer it has been compressing
//!   (program dependent), like a light cell that remembers.
//! - Vari-mu: an RMS detector, the ratio grows with the reduction (soft
//!   at first, firm deep in), slower attack, program-dependent release.
//! - FET: a peak detector, a hard knee and a very fast attack (the Attack
//!   knob is scaled to 8 microseconds .. 8 ms). Bite.
//!
//! Group and Bus modes widen the knee and make every release program
//! dependent (glue); Bus mode also uses the desk's bus compressor type.
use crate::dsp::{fast_db, fast_gain_db, Bq2, Coefs, Kind};
use crate::params::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub comp_on: bool,
    pub kind: usize,
    pub mode: usize,
    pub threshold: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub sc_hpf: f32,
    pub gate: f32,
    pub range: f32,
}

pub struct Dynamics {
    sr: f32,
    sc: Bq2,
    sc_on: bool,
    // Compressor.
    rms: f32,
    gr: f32,
    sustain: f32,
    knee: f32,
    slope: f32,
    thr: f32,
    kind: usize,
    rms_a: f32,
    att_a: f32,
    rel_a: f32,
    sus_a: f32,
    program: f32,
    comp_on: bool,
    // Gate.
    gate_on: bool,
    gate_thr: f32,
    gate_range: f32,
    gate_env: f32,
    gate_gr: f32,
    /// How fast a section that was switched off lets go of its reduction
    /// (about 15 ms): no jump when Comp In or the gate is turned off.
    off_a: f32,
    gate_hold: u32,
    hold_len: u32,
    g_env_a: f32,
    g_open_a: f32,
    g_close_a: f32,
    /// The largest reductions in the last slice (dB, positive).
    pub gr_peak: f32,
    pub gate_peak: f32,
    last: Option<Settings>,
}

fn coef(sr: f32, ms: f32) -> f32 {
    niruaudio::dsp::time_coef(sr, ms.max(0.001))
}

impl Dynamics {
    pub fn new(sr: f32) -> Self {
        Dynamics {
            sr,
            sc: Bq2::default(),
            sc_on: false,
            rms: 0.0,
            gr: 0.0,
            sustain: 0.0,
            knee: 3.0,
            slope: 0.5,
            thr: -16.0,
            kind: CT_VCA,
            rms_a: coef(sr, 10.0),
            att_a: coef(sr, 10.0),
            rel_a: coef(sr, 200.0),
            sus_a: coef(sr, 1500.0),
            program: 0.0,
            comp_on: false,
            gate_on: false,
            gate_thr: -80.0,
            gate_range: 20.0,
            gate_env: 0.0,
            gate_gr: 0.0,
            off_a: 0.0,
            gate_hold: 0,
            hold_len: (0.03 * sr) as u32,
            g_env_a: coef(sr, 1.0),
            g_open_a: coef(sr, 0.4),
            g_close_a: coef(sr, 120.0),
            gr_peak: 0.0,
            gate_peak: 0.0,
            last: None,
        }
    }

    pub fn reset(&mut self) {
        self.sc.reset();
        self.rms = 0.0;
        self.gr = 0.0;
        self.sustain = 0.0;
        self.gate_env = 0.0;
        self.gate_gr = 0.0;
        self.gate_hold = 0;
    }

    /// The gain reduction now (dB, positive).
    pub fn gr(&self) -> f32 {
        if self.comp_on {
            self.gr
        } else {
            0.0
        }
    }

    pub fn prepare(&mut self, s: &Settings) {
        self.gr_peak = 0.0;
        self.gate_peak = 0.0;
        if self.last == Some(*s) {
            return;
        }
        self.last = Some(*s);
        let sr = self.sr;
        self.off_a = coef(sr, 15.0);
        self.sc_on = s.sc_hpf > SC_OFF + 0.01;
        if self.sc_on {
            let c = Coefs::design(Kind::HighPass, sr, s.sc_hpf, 0.707, 0.0);
            self.sc.c = [c, c];
        }
        self.comp_on = s.comp_on;
        if !s.comp_on {
            self.sustain = 0.0;
        }
        let (glue_knee, program) = match s.mode {
            MODE_BUS => (6.0, 1.0),
            MODE_GROUP => (3.0, 0.5),
            _ => (0.0, 0.0),
        };
        let (knee, att, rel, prog) = match s.kind {
            CT_DIODE => (10.0, s.attack_ms.max(1.0), s.release_ms, 0.0),
            CT_OPTO => (12.0, s.attack_ms.max(3.0), s.release_ms, 1.0),
            CT_VARIMU => (14.0, s.attack_ms.max(2.0) * 1.5, s.release_ms * 1.2, 1.0),
            CT_FET => (1.0, s.attack_ms * 0.08, s.release_ms, 0.0),
            _ => (3.0, s.attack_ms, s.release_ms, 0.0),
        };
        self.kind = s.kind;
        self.knee = knee + glue_knee;
        self.program = f32::max(prog, program);
        self.thr = s.threshold;
        self.slope = 1.0 - 1.0 / s.ratio.max(1.0);
        let rms_ms = if s.mode == MODE_BUS { 20.0 } else { 10.0 };
        self.rms_a = coef(sr, rms_ms);
        self.att_a = coef(sr, att);
        self.rel_a = coef(sr, rel);
        self.gate_on = s.gate > GATE_OFF + 0.01;
        self.gate_thr = s.gate;
        self.gate_range = s.range;
    }

    /// The static reduction (dB, positive) for a level in dB.
    #[inline]
    fn curve(&self, level: f32) -> f32 {
        let over = level - self.thr;
        let k = self.knee;
        let base = if 2.0 * over <= -k {
            return 0.0;
        } else if k > 0.0 && 2.0 * over < k {
            let t = over + 0.5 * k;
            t * t / (2.0 * k)
        } else {
            over
        };
        let slope = match self.kind {
            // The bridge's ratio rises as it digs in.
            CT_DIODE => self.slope * (0.7 + (base / 20.0).min(0.6)),
            // Soft first, firm deep in.
            CT_VARIMU => self.slope * (0.35 + (base / 15.0).min(0.65)),
            _ => self.slope,
        };
        base * slope.min(0.995)
    }

    /// The static reduction for the display and the tests.
    pub fn static_gr(&self, level: f32) -> f32 {
        self.curve(level)
    }

    /// The linked gains for one stereo sample of the key: (compressor,
    /// gate), both linear.
    #[inline]
    pub fn tick(&mut self, key: [f32; 2]) -> (f32, f32) {
        if !self.comp_on && !self.gate_on && self.gr == 0.0 && self.gate_gr == 0.0 {
            return (1.0, 1.0);
        }
        let (a, b) = if self.sc_on {
            (self.sc.tick(0, key[0]), self.sc.tick(1, key[1]))
        } else {
            (key[0], key[1])
        };
        let peak = a.abs().max(b.abs());
        let mut gate_gain = 1.0;
        if self.gate_on {
            // A peak follower with a fast release for the gate's key.
            if peak > self.gate_env {
                self.gate_env = peak;
            } else {
                self.gate_env += self.g_env_a * 0.05 * (peak - self.gate_env);
            }
            let lv = fast_gain_db(self.gate_env + 1e-9);
            let open_at = if self.gate_gr > 0.5 {
                self.gate_thr + 3.0
            } else {
                self.gate_thr
            };
            let target = if lv >= open_at {
                self.gate_hold = self.hold_len;
                0.0
            } else if self.gate_hold > 0 {
                self.gate_hold -= 1;
                0.0
            } else {
                // A steep expander below the threshold, limited by Range.
                ((self.gate_thr - lv) * 3.0).min(self.gate_range)
            };
            let a = if target < self.gate_gr {
                self.g_open_a
            } else {
                self.g_close_a
            };
            self.gate_gr += a * (target - self.gate_gr);
            self.gate_peak = self.gate_peak.max(self.gate_gr);
            gate_gain = fast_db(-self.gate_gr);
        } else if self.gate_gr > 1e-3 {
            self.gate_gr -= self.off_a * self.gate_gr;
            gate_gain = fast_db(-self.gate_gr);
        } else {
            self.gate_gr = 0.0;
        }
        let mut comp_gain = 1.0;
        if self.comp_on {
            let level = match self.kind {
                CT_OPTO | CT_VARIMU => {
                    let p = peak * gate_gain;
                    self.rms += self.rms_a * (p * p - self.rms);
                    // RMS of a sine reads 3 dB under its peak: lift it.
                    3.0103 * fast_log2_safe(self.rms) + 3.0
                }
                _ => fast_gain_db(peak * gate_gain + 1e-9),
            };
            let target = self.curve(level);
            if target > self.gr {
                self.gr += self.att_a * (target - self.gr);
            } else {
                // Program dependent: the longer it has worked, the slower
                // it lets go (up to three times the release).
                let r = self.rel_a / (1.0 + 2.0 * self.program * self.sustain);
                self.gr += r * (target - self.gr);
            }
            let busy = if self.gr > 1.0 { 1.0 } else { 0.0 };
            self.sustain += self.sus_a * (busy - self.sustain);
            self.gr_peak = self.gr_peak.max(self.gr);
            comp_gain = fast_db(-self.gr);
        } else if self.gr > 1e-3 {
            self.gr -= self.off_a * self.gr;
            comp_gain = fast_db(-self.gr);
        } else {
            self.gr = 0.0;
        }
        (comp_gain, gate_gain)
    }
}

/// 10 * log10(x) helper on a mean square, via log2 (x >= 0).
#[inline]
fn fast_log2_safe(ms: f32) -> f32 {
    crate::dsp::fast_log2(ms + 1e-12)
}
