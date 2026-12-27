//! The synth pedals (1.2): SPECTER (envelope filter), LATTICE (step
//! filter), HALO (ring modulator) and PULSAR (square wave synth). They
//! live in a `Pedal` (`pedals.rs`) and run one sample at a time at the
//! slot's rate, like every pedal.
//!
//! The filter is a state variable filter in Zavalishin's topology
//! preserving form: it stays stable however fast its cutoff moves (an
//! envelope, a stepped random value), and a soft limit on its band state
//! keeps the resonance from running away at any input level. The cutoff
//! is worked out every sample from a smoothed control (no zipper noise).
use crate::amp::{Hp1, Lp1};
use crate::params::{
    env_filter_decay_ms, env_filter_hz, env_filter_octaves, ring_hz, square_filter_hz,
    step_rate_hz, step_shape, Kind, StepShape,
};
use std::f32::consts::{PI, TAU};

/// Bounds a filter state softly (linear up to 2, never past 3).
#[inline]
fn bound(x: f32) -> f32 {
    let a = x.abs();
    if a <= 2.0 {
        x
    } else {
        let e = a - 2.0;
        (2.0 + e / (1.0 + e)).copysign(x)
    }
}

/// A smooth limiter for the outputs (linear to 0.8, never past 1.4).
#[inline]
fn limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else {
        let e = (a - 0.8) / 0.6;
        (0.8 + 0.6 * e / (1.0 + e)).copysign(x)
    }
}

/// The resonant low-pass.
#[derive(Clone, Copy, Debug, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// One sample through the low-pass at `g = tan(pi fc / sr)`, damping
    /// `k` (2 is no resonance, near 0 rings).
    #[inline]
    fn lp(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = bound(2.0 * v1 - self.ic1);
        self.ic2 = bound(2.0 * v2 - self.ic2);
        v2
    }

    fn reset(&mut self) {
        *self = Svf::default();
    }
}

/// A follower of the input's level: fast up, `release` down.
#[derive(Clone, Copy, Debug, Default)]
struct Follow {
    v: f32,
    a: f32,
    r: f32,
}

impl Follow {
    fn set(&mut self, sr: f32, att_ms: f32, rel_ms: f32) {
        self.a = 1.0 - (-1.0 / (att_ms.max(0.01) * 0.001 * sr)).exp();
        self.r = 1.0 - (-1.0 / (rel_ms.max(0.01) * 0.001 * sr)).exp();
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let e = x.abs();
        let c = if e > self.v { self.a } else { self.r };
        self.v += c * (e - self.v);
        self.v
    }
}

/// How hard the input level drives SPECTER's and PULSAR's envelopes:
/// a DI at -25 dBFS RMS gets most of the way.
const SENSE_GAIN: f32 = 40.0;

/// How much the filters turn down at full resonance (1 + this, squared
/// resonance).
const RESO_COMP: f32 = 1.0;

/// HALO's DC blocker (a one pole high pass), Hz.
const RING_DC_HZ: f32 = 8.0;

fn coef(sr: f32, ms: f32) -> f32 {
    1.0 - (-1.0 / (ms.max(0.01) * 0.001 * sr)).exp()
}

/// The state of every synth pedal (a slot holds one; nothing allocates).
#[derive(Clone, Debug)]
pub struct Synth {
    sr: f32,
    svf: Svf,
    hp: Hp1,
    lp: [Lp1; 3],
    follow: Follow,
    follow2: Follow,
    /// Smoothed controls and their targets.
    base: f32,
    base_t: f32,
    reso: f32,
    reso_t: f32,
    mix: f32,
    mix_t: f32,
    level: f32,
    level_t: f32,
    ks: f32,
    /// Envelope filter: octaves per unit of level.
    octaves: f32,
    /// Step filter.
    phase: f32,
    rate: f32,
    /// The RATE knob's rate, and whether the tempo sync sets `rate` (1.3).
    rate_free: f32,
    synced: bool,
    depth: f32,
    shape: StepShape,
    target: f32,
    modv: f32,
    glide: f32,
    jump: f32,
    rng: u32,
    /// Ring modulator.
    carrier: f32,
    hz: f32,
    hz_t: f32,
    drift: f32,
    drift_ph: f32,
    drift_v: f32,
    drift_t: f32,
    drift_k: f32,
    /// HALO's DC blocker (1.3): on when a NAM capture plays before it
    /// (a capture's DC offset would ring into a steady tone at the
    /// carrier), off otherwise so older chains play as they did.
    dc_on: bool,
    ring_dc: Hp1,
    /// Square synth: the square's and the sub's state, the samples held
    /// back one for the band-limited steps, the detector.
    sq: f32,
    sub: f32,
    held: [f32; 2],
    det: f32,
    sub_mix: f32,
    env_amt: f32,
    tr: Tracker,
}

/// PULSAR's pitch tracker: a detector low-pass that follows the note (at
/// 1.6 times its frequency, at most 400 Hz, fourth order), hysteresis at
/// 10 % of the detector's own peak (30 ms release), and a hold-off of 45 %
/// of the last period before the next rising flip and 25 % before a
/// falling one, so overtones and noise do not add narrow pulses.
#[derive(Clone, Debug)]
struct Tracker {
    lp: [Svf; 2],
    /// The detector's cutoff (Hz), gliding to 1.6 times the tracked note.
    fc: f32,
    fc_k: f32,
    peak: f32,
    peak_r: f32,
    /// The tracked period and the samples since the last rising flip.
    per: f32,
    since: f32,
    /// The plain trigger's state, samples since its last rising edge, its
    /// last period and how many in a row agreed.
    cand_since: f32,
    cand_per: f32,
    raw: bool,
    agree: u32,
    /// The gate: open or not, and its gain.
    open: bool,
    gain: f32,
    att: f32,
    rel: f32,
    dc: Hp1,
    /// The input's own peak (before the detector), to notice a detector
    /// tuned below the note.
    ipk: f32,
    fc_up: f32,
}

impl Tracker {
    fn new(sr: f32) -> Tracker {
        let mut t = Tracker {
            lp: [Svf::default(); 2],
            fc: 600.0,
            fc_k: 0.0,
            peak: 0.0,
            peak_r: 0.0,
            per: sr / 300.0,
            since: 0.0,
            cand_since: 0.0,
            cand_per: 0.0,
            raw: false,
            agree: 0,
            open: false,
            gain: 0.0,
            att: 0.0,
            rel: 0.0,
            dc: Hp1::default(),
            ipk: 0.0,
            fc_up: 0.0,
        };
        t.set_rate(sr);
        t
    }

    fn set_rate(&mut self, sr: f32) {
        self.fc_k = coef(sr, 8.0);
        self.fc_up = coef(sr, 60.0);
        self.peak_r = (-1.0 / (0.030 * sr)).exp();
        self.att = coef(sr, 3.0);
        self.rel = coef(sr, 40.0);
        self.dc.set(sr, 15.0);
    }

    fn reset(&mut self, sr: f32) {
        *self = Tracker::new(sr);
    }
}

impl Synth {
    pub fn new(sr: f32) -> Synth {
        let mut s = Synth {
            sr,
            svf: Svf::default(),
            hp: Hp1::default(),
            lp: [Lp1::default(); 3],
            follow: Follow::default(),
            follow2: Follow::default(),
            base: 1000.0,
            base_t: 1000.0,
            reso: 0.0,
            reso_t: 0.0,
            mix: 1.0,
            mix_t: 1.0,
            level: 1.0,
            level_t: 1.0,
            ks: 0.0,
            octaves: 0.0,
            phase: 0.0,
            rate: 1.0,
            rate_free: 1.0,
            synced: false,
            depth: 0.0,
            shape: StepShape::Lfo,
            target: 0.0,
            modv: 0.0,
            glide: 1.0,
            jump: 1.0,
            rng: 0x9e37_79b9,
            carrier: 0.0,
            hz: 200.0,
            hz_t: 200.0,
            drift: 0.0,
            drift_ph: 0.0,
            drift_v: 0.0,
            drift_t: 0.0,
            drift_k: 0.0,
            dc_on: false,
            ring_dc: Hp1::default(),
            sq: 1.0,
            sub: 1.0,
            held: [0.0; 2],
            det: 0.0,
            sub_mix: 0.0,
            env_amt: 0.0,
            tr: Tracker::new(sr),
        };
        s.set_rate(sr);
        s
    }

    pub fn set_rate(&mut self, sr: f32) {
        self.sr = sr;
        self.ks = coef(sr, 12.0);
        self.drift_k = coef(sr, 900.0);
        self.ring_dc.set(sr, RING_DC_HZ);
        self.tr.set_rate(sr);
    }

    /// HALO's DC blocker on or off (see `dc_on`).
    pub fn set_dc_block(&mut self, on: bool) {
        if on != self.dc_on {
            self.dc_on = on;
            self.ring_dc.reset();
        }
    }

    pub fn reset(&mut self) {
        self.svf.reset();
        self.hp.reset();
        for l in &mut self.lp {
            l.reset();
        }
        self.follow.v = 0.0;
        self.follow2.v = 0.0;
        self.phase = 0.0;
        self.target = 0.0;
        self.modv = 0.0;
        self.rng = 0x9e37_79b9;
        self.carrier = 0.0;
        self.drift_ph = 0.0;
        self.drift_v = 0.0;
        self.drift_t = 0.0;
        self.ring_dc.reset();
        self.sq = 1.0;
        self.sub = 1.0;
        self.held = [0.0; 2];
        self.det = 0.0;
        self.tr.reset(self.sr);
    }

    /// A random value in -1..1 (deterministic: renders repeat).
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// Read the knobs (0..1). `snap`: jump to them (the first block).
    pub fn prepare(&mut self, kind: Kind, k: [f32; 4], snap: bool) {
        let sr = self.sr;
        let [a, b, c, d] = k;
        let pct = k.map(|v| v * 100.0);
        match kind {
            Kind::EnvFilter => {
                self.base_t = env_filter_hz(pct[0]);
                self.reso_t = b;
                self.octaves = env_filter_octaves(pct[2]);
                self.follow.set(sr, 2.0, env_filter_decay_ms(pct[3]));
                self.mix_t = 1.0;
                self.level_t = 1.0;
            }
            Kind::StepFilter => {
                self.rate = step_rate_hz(pct[0]);
                self.rate_free = self.rate;
                self.depth = 3.0 * b;
                self.reso_t = c;
                self.shape = step_shape(pct[3]);
                self.base_t = 900.0;
                // Glide: about a third of a step to settle; steps: 1.5 ms.
                self.glide = coef(sr, 1000.0 * 0.33 / self.rate);
                self.jump = coef(sr, 1.5);
                self.mix_t = 1.0;
                self.level_t = 1.0;
            }
            Kind::RingMod => {
                self.hz_t = ring_hz(pct[0]);
                self.drift = b;
                self.mix_t = c;
                self.lp[0].set(sr, 1200.0 * (16.0f32).powf(d));
                self.level_t = 1.0;
            }
            Kind::SquareSynth => {
                self.sub_mix = a;
                self.base_t = square_filter_hz(pct[1]);
                self.env_amt = 4.0 * c;
                self.level_t = niruaudio::dsp::db_to_gain(-18.0 + 24.0 * d);
                self.reso_t = 0.35;
                // The detector hears the fundamental: 80 Hz to 900 Hz.
                // Below the lowest bass note.
                self.hp.set(sr, 30.0);
                self.follow.set(sr, 3.0, 300.0);
                self.follow2.set(sr, 2.0, 40.0);
                self.mix_t = 1.0;
            }
            _ => {}
        }
        if snap {
            self.base = self.base_t;
            self.reso = self.reso_t;
            self.mix = self.mix_t;
            self.level = self.level_t;
            self.hz = self.hz_t;
        }
    }

    /// Tests: where LATTICE's cycle is (0..1) and its rate.
    #[cfg(test)]
    pub fn step_phase(&self) -> (f32, f32) {
        (self.phase, self.rate)
    }

    /// LATTICE's tempo sync (once per block, after `prepare`): `hz` the
    /// rate of the note value (None: the RATE knob), `phase` where in its
    /// cycle the song is (0..1) when the host plays, to lock onto.
    pub fn set_step_sync(&mut self, hz: Option<f32>, phase: Option<f32>) {
        let want = hz.unwrap_or(self.rate_free);
        if hz.is_none() && !self.synced {
            return; // the knob's rate, as `prepare` set it
        }
        self.synced = hz.is_some();
        if want != self.rate {
            self.rate = want;
            self.glide = coef(self.sr, 1000.0 * 0.33 / self.rate);
        }
        if let (Some(_), Some(p)) = (hz, phase) {
            // The shortest way to the song's phase; crossing the end of a
            // cycle takes the step it would have taken.
            let mut d = p - self.phase;
            d -= d.round();
            let mut ph = self.phase + d;
            if ph >= 1.0 {
                ph -= 1.0;
                self.target = self.random();
            } else if ph < 0.0 {
                ph += 1.0;
            }
            self.phase = ph;
        }
    }

    /// The filter's `g` and `k` for a cutoff of `hz` and resonance `r`.
    #[inline]
    fn gk(&self, hz: f32, r: f32) -> (f32, f32) {
        let f = hz.clamp(20.0, (0.45 * self.sr).min(18000.0));
        ((PI * f / self.sr).tan(), 2.0 - 1.94 * r.clamp(0.0, 1.0))
    }

    /// Less in at high resonance (the peak stays in reach of the limit)
    /// and a level that stays about the same as the resonance rises.
    #[inline]
    fn reso_in(&self) -> f32 {
        1.0 - 0.45 * self.reso
    }
    #[inline]
    fn reso_out(&self) -> f32 {
        let r = self.reso;
        1.0 / (self.reso_in().sqrt() * (1.0 + RESO_COMP * r * r))
    }

    #[inline]
    fn glide_controls(&mut self) {
        let k = self.ks;
        self.base += k * (self.base_t - self.base);
        self.reso += k * (self.reso_t - self.reso);
        self.mix += k * (self.mix_t - self.mix);
        self.level += k * (self.level_t - self.level);
        self.hz += k * (self.hz_t - self.hz);
    }

    /// One sample of pedal `kind`.
    #[inline]
    pub fn run(&mut self, kind: Kind, x: f32) -> f32 {
        self.glide_controls();
        match kind {
            Kind::EnvFilter => {
                // The level of the playing, 0..1 (saturating: a hard pick
                // and a soft one both move it, the hard one further).
                // Scaled for a DI: playing at -25 dBFS RMS moves it most
                // of the way, a hard pick all of it.
                let e = self.follow.tick(x);
                let m = 1.0 - (-e * SENSE_GAIN).exp();
                let hz = self.base * (self.octaves * m).exp2();
                let (g, k) = self.gk(hz, self.reso);
                limit(self.svf.lp(x * self.reso_in(), g, k) * self.reso_out())
            }
            Kind::StepFilter => {
                self.phase += self.rate / self.sr;
                let wrapped = self.phase >= 1.0;
                if wrapped {
                    self.phase -= 1.0;
                    self.target = self.random();
                }
                let (goal, c) = match self.shape {
                    StepShape::Lfo => ((TAU * self.phase).sin(), 1.0),
                    StepShape::Glide => (self.target, self.glide),
                    StepShape::Steps => (self.target, self.jump),
                };
                self.modv += c * (goal - self.modv);
                let hz = self.base * (self.depth * self.modv).exp2();
                let (g, k) = self.gk(hz, self.reso);
                limit(self.svf.lp(x * self.reso_in(), g, k) * self.reso_out())
            }
            Kind::RingMod => {
                // Drift: a slow random wander of up to an octave.
                self.drift_ph += 0.35 / self.sr;
                if self.drift_ph >= 1.0 {
                    self.drift_ph -= 1.0;
                    self.drift_t = self.random();
                }
                self.drift_v += self.drift_k * (self.drift_t - self.drift_v);
                let hz = self.hz * (self.drift * self.drift_v).exp2();
                self.carrier += hz / self.sr;
                if self.carrier >= 1.0 {
                    self.carrier -= 1.0;
                }
                // After a NAM capture the carrier hears no DC (it would
                // come out as a steady tone at the carrier).
                let xm = if self.dc_on { self.ring_dc.tick(x) } else { x };
                // x sin: half the power, so the wet is lifted 3 dB.
                let wet =
                    self.lp[0].tick(xm * (TAU * self.carrier).sin()) * std::f32::consts::SQRT_2;
                x + self.mix * (wet - x)
            }
            Kind::SquareSynth => self.square(x),
            _ => x,
        }
    }

    /// PULSAR: the fundamental's zero crossings (`Tracker`) flip a square
    /// and, every other rising one, its sub octave. Each flip is a
    /// band-limited step (polyBLEP, the output one sample late), so the
    /// square does not alias even at the host rate. Its level hardly
    /// follows the picking (a gentle velocity), a gate opens above
    /// -50 dBFS and closes softly below -56, and the envelope opens the
    /// low-pass.
    fn square(&mut self, x: f32) -> f32 {
        let sr = self.sr;
        let lvl = self.follow2.tick(x);
        let tr = &mut self.tr;
        // The detector: the input low-passed just above the tracked note.
        let want = (1.6 * sr / tr.per).clamp(60.0, 400.0);
        // When the detector hears much less than the input, it is tuned
        // below the note: open it up again.
        let h = self.hp.tick(x);
        tr.ipk = (tr.ipk * tr.peak_r).max(h.abs());
        let want = if tr.peak < 0.1 * tr.ipk { 1200.0 } else { want };
        // Down fast to a lower note, up slowly (an overtone does not pull
        // it up).
        let k = if want > tr.fc { tr.fc_up } else { tr.fc_k };
        tr.fc += k * (want - tr.fc);
        let g = (PI * tr.fc.min(0.45 * sr) / sr).tan();
        let d1 = tr.lp[0].lp(h, g, 1.414);
        let d = tr.lp[1].lp(d1, g, 1.414);
        tr.peak = (tr.peak * tr.peak_r).max(d.abs());
        let th = 0.1 * tr.peak + 1e-5;
        let prev = self.det;
        self.det = d;
        tr.since += 1.0;
        tr.cand_since += 1.0;
        // Steps this sample: (height, fraction of the sample since it).
        let mut steps = [(0.0f32, 0.0f32); 2];
        let flip = |s: &mut f32, to: f32, level: f32| -> (f32, f32) {
            let h = to - *s;
            *s = to;
            let span = d - prev;
            let at = if span.abs() > 1e-12 {
                ((level - prev) / span).clamp(0.0, 1.0)
            } else {
                1.0
            };
            (h, 1.0 - at)
        };
        let rising = prev <= th && d > th;
        let falling = prev >= -th && d < -th;
        // A plain Schmitt trigger beside the square: three of its rising
        // edges that agree on a period shorter than the hold-off mean the
        // note went up, and that is the new period.
        if rising && !tr.raw {
            tr.raw = true;
            let c = tr.cand_since;
            tr.cand_since = 0.0;
            if c < 0.45 * tr.per && tr.cand_per > 0.0 && (c / tr.cand_per - 1.0).abs() < 0.12 {
                tr.agree += 1;
                if tr.agree >= 2 {
                    tr.per = c.max(sr / 1500.0);
                    tr.agree = 0;
                }
            } else {
                tr.agree = 0;
            }
            tr.cand_per = c;
        } else if falling {
            tr.raw = false;
        }
        if rising && self.sq < 0.0 && tr.since >= 0.45 * tr.per {
            tr.per = tr.since.clamp(sr / 1500.0, sr / 30.0);
            tr.since = 0.0;
            steps[0] = flip(&mut self.sq, 1.0, th);
            let to = -self.sub;
            steps[1] = flip(&mut self.sub, to, th);
        } else if falling && self.sq > 0.0 && tr.since >= 0.25 * tr.per {
            steps[0] = flip(&mut self.sq, -1.0, -th);
        }
        let w_sub = self.sub_mix;
        let mut out = self.held[0];
        let mut now = self.sq * (1.0 - w_sub) + self.sub * w_sub;
        for (i, (h, f)) in steps.iter().enumerate() {
            if *h == 0.0 {
                continue;
            }
            let w = if i == 0 { 1.0 - w_sub } else { w_sub };
            // The step at f before this sample: the held (earlier)
            // sample rises toward it, this one starts below it.
            let t = 1.0 - f;
            out += w * 0.5 * h * (1.0 - t) * (1.0 - t);
            now -= w * 0.5 * h * t * t;
        }
        self.held[0] = now;
        // The gate: open above -50 dBFS, closed below -56, a soft fade.
        if lvl > 0.003_16 {
            tr.open = true;
        } else if lvl < 0.001_58 {
            tr.open = false;
        }
        let gt = if tr.open { 1.0 } else { 0.0 };
        tr.gain += if gt > tr.gain { tr.att } else { tr.rel } * (gt - tr.gain);
        // A synth's level: the picking moves it only a little (a fifth
        // power: ten times harder is 4 dB louder).
        let vel = (lvl / 0.05).max(1e-9).powf(0.2).clamp(0.4, 1.3);
        let amp = 0.25 * vel * tr.gain;
        let sig = tr.dc.tick(out * amp);
        let e = self.follow.tick(x);
        let m = 1.0 - (-e * SENSE_GAIN).exp();
        let hz = self.base * (self.env_amt * m).exp2();
        let (g, k) = self.gk(hz, self.reso);
        limit(self.svf.lp(sig, g, k) * self.level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well PULSAR's square follows `x`: (share of frames that
    /// track, pitched frames, median square flips per period). A frame
    /// (4096 samples, above -45 dBFS RMS) is pitched when the tuner (YIN)
    /// finds a note in it, and it tracks when the square's rising edges
    /// there count the tuner's periods within one and none of its high or
    /// low parts is shorter than a fifth of a period: no chatter, no
    /// octave slips.
    pub(crate) fn tracking(x: &[f32], sr: f32) -> (f32, usize, f32) {
        let mut s = Synth::new(sr);
        s.prepare(Kind::SquareSynth, [0.0, 0.5, 0.5, 0.5], true);
        let sq: Vec<f32> = x
            .iter()
            .map(|v| {
                s.run(Kind::SquareSynth, *v);
                s.sq
            })
            .collect();
        let n = 4096;
        let dec = 4;
        let (mut pitched, mut good) = (0usize, 0usize);
        let mut fpp = Vec::new();
        for f in 0..x.len() / n {
            let a = f * n;
            let lvl = (x[a..a + n].iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
            if lvl < 10f32.powf(-45.0 / 20.0) {
                continue;
            }
            let low: Vec<f32> = x[a..a + n]
                .chunks(dec)
                .map(|c| c.iter().sum::<f32>() / c.len() as f32)
                .collect();
            let Some(t) = crate::tuner::detect(&low, sr / dec as f32) else {
                continue;
            };
            pitched += 1;
            let per = sr / t.hz;
            let mut edges = Vec::new();
            for i in a + 1..a + n {
                if sq[i] != sq[i - 1] {
                    edges.push(i);
                }
            }
            let periods = n as f32 / per;
            fpp.push(edges.len() as f32 / 2.0 / periods);
            let count = (edges.len() as f32 / 2.0 - periods).abs() <= 1.0;
            let wide = edges.windows(2).all(|w| (w[1] - w[0]) as f32 > 0.2 * per);
            if count && wide {
                good += 1;
            }
            if std::env::var("PULSAR_DUMP").is_ok() {
                let minp = edges.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(0);
                println!(
                    "F {f} {:.0} Hz periods {periods:.1} halfedges {:.1} minpart {:.2} lvl {:.1}",
                    t.hz,
                    edges.len() as f32 / 2.0,
                    minp as f32 / per,
                    20.0 * lvl.log10()
                );
            }
        }
        fpp.sort_by(|p, q| p.total_cmp(q));
        (
            good as f32 / pitched.max(1) as f32,
            pitched,
            fpp.get(fpp.len() / 2).copied().unwrap_or(0.0),
        )
    }

    /// The owner's DIs: `NIRURIG_DI_DIR=~/nirurig-packs-work/di cargo test
    /// -p nirurig --release -- --ignored pulsar_tracking --nocapture`.
    #[test]
    #[ignore]
    fn pulsar_tracking() {
        let Ok(dir) = std::env::var("NIRURIG_DI_DIR") else {
            return;
        };
        for f in [
            "tfo-intro",
            "tfo-quiet",
            "tfo-mid",
            "bass-quiet",
            "bass-heavy",
        ] {
            let p = std::path::Path::new(&dir).join(format!("{f}.wav"));
            if !p.exists() {
                continue;
            }
            let (sr, l, _) = niruaudio::rack::read_wav(&p);
            let (c, n, fpp) = tracking(&l, sr);
            println!(
                "TRACK {f:12} tracks {:5.1} % of {n} pitched frames, flips per period {fpp:.2}",
                100.0 * c
            );
        }
    }

    fn run(kind: Kind, k: [f32; 4], x: &[f32], sr: f32) -> Vec<f32> {
        let mut s = Synth::new(sr);
        s.prepare(kind, k, true);
        x.iter().map(|v| s.run(kind, *v)).collect()
    }

    fn noise(n: usize, amp: f32) -> Vec<f32> {
        let mut r = 1u32;
        (0..n)
            .map(|_| {
                r ^= r << 13;
                r ^= r >> 17;
                r ^= r << 5;
                amp * ((r >> 8) as f32 / (1u32 << 23) as f32 - 1.0)
            })
            .collect()
    }

    #[test]
    fn the_filter_stays_bounded_at_full_resonance_and_any_level() {
        let sr = 48000.0;
        for kind in [Kind::EnvFilter, Kind::StepFilter, Kind::SquareSynth] {
            for amp in [0.01, 0.5, 4.0, 40.0] {
                let x = noise(48000, amp);
                let y = run(kind, [1.0, 1.0, 1.0, 1.0], &x, sr);
                let p = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(p.is_finite() && p <= 1.41, "{kind:?} at {amp}: peak {p}");
            }
        }
    }

    #[test]
    fn the_ring_modulator_moves_a_sine_to_sum_and_difference() {
        let sr = 48000.0;
        let n = 16384;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.5 * (TAU * 1000.0 * i as f32 / sr).sin())
            .collect();
        // Carrier at 50 %: 20 * 120^0.5, about 219 Hz; no drift, all wet.
        let y = run(Kind::RingMod, [0.5, 0.0, 1.0, 1.0], &x, sr);
        let fc = ring_hz(50.0);
        let mag = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in y.iter().enumerate().skip(2048) {
                let w = (TAU * f * i as f32 / sr) as f64;
                re += *v as f64 * w.cos();
                im += *v as f64 * w.sin();
            }
            (re * re + im * im).sqrt()
        };
        let carrier = mag(1000.0);
        let sum = mag(1000.0 + fc);
        let diff = mag(1000.0 - fc);
        assert!(
            sum > 20.0 * carrier && diff > 20.0 * carrier,
            "{carrier} {sum} {diff}"
        );
    }

    #[test]
    fn the_square_synth_follows_the_note_and_has_a_sub_octave() {
        let sr = 48000.0;
        let n = 48000;
        let f0 = 220.0;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.3 * (TAU * f0 * i as f32 / sr).sin())
            .collect();
        // Sub only: a square at half the note.
        let y = run(Kind::SquareSynth, [1.0, 1.0, 0.0, 0.5], &x, sr);
        let crossings = y[4800..]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count() as f32;
        let secs = (n - 4800) as f32 / sr;
        let f = crossings / secs;
        assert!((f - f0 / 2.0).abs() < 4.0, "sub at {f} Hz");
        // Silence in, silence out (the gate).
        let z = run(
            Kind::SquareSynth,
            [0.5, 0.5, 0.5, 0.5],
            &noise(48000, 1e-4),
            sr,
        );
        let p = z[2400..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(p < 1e-3, "gate leaks {p}");
    }

    /// A plucked string as a pickup hears it: twelve partials, the second
    /// and third stronger than the fundamental, the higher ones decaying
    /// faster, a short pick noise and a noise floor around -63 dBFS.
    const PARTIALS: [f32; 12] = [
        0.5, 0.9, 0.75, 0.4, 0.45, 0.3, 0.25, 0.2, 0.15, 0.12, 0.1, 0.08,
    ];

    pub(crate) fn plucked(notes: &[(f32, f32)], sr: f32) -> Vec<f32> {
        let len = sr as usize;
        let hiss = noise(len * notes.len(), 1.7e-3);
        let pick = noise(len, 1.0);
        let mut x = Vec::with_capacity(len * notes.len());
        for (j, &(f0, amp)) in notes.iter().enumerate() {
            for i in 0..len {
                let t = i as f32 / sr;
                let mut v = 0.0;
                for k in 1..=12 {
                    let kf = k as f32;
                    // A little stiffness: the partials run slightly sharp.
                    let f = f0 * kf * (1.0 + 0.0004 * kf * kf).sqrt();
                    if f > 0.45 * sr {
                        break;
                    }
                    let a = PARTIALS[k - 1] * (-t * (1.2 + 0.9 * kf)).exp();
                    v += a * (TAU * f * t + 1.9 * kf * kf).sin();
                }
                let attack = if i < 240 {
                    pick[i] * (1.0 - i as f32 / 240.0)
                } else {
                    0.0
                };
                x.push(amp * (v + 0.5 * attack) + hiss[j * len + i]);
            }
        }
        x
    }

    #[test]
    fn pulsar_tracks_a_plucked_string_without_chatter() {
        let sr = 48000.0;
        // Guitar and bass notes at picking strengths 30 dB apart.
        let notes = [
            (82.41, 0.25),
            (110.0, 0.04),
            (146.83, 0.12),
            (196.0, 0.02),
            (246.94, 0.08),
            (55.0, 0.15),
            (41.2, 0.06),
            (61.74, 0.02),
        ];
        let x = plucked(&notes, sr);
        let (good, pitched, fpp) = tracking(&x, sr);
        println!(
            "PLUCK tracks {:.1} % of {pitched}, flips per period {fpp:.2}",
            100.0 * good
        );
        assert!(pitched > 40, "{pitched} pitched frames");
        assert!(
            good >= 0.85,
            "tracks only {:.0} % of the frames",
            100.0 * good
        );
        assert!((fpp - 1.0).abs() < 0.05, "{fpp} flips per period");
    }

    fn rms(y: &[f32]) -> f32 {
        (y.iter().map(|v| v * v).sum::<f32>() / y.len().max(1) as f32).sqrt()
    }

    #[test]
    fn pulsar_level_barely_follows_the_picking() {
        let sr = 48000.0;
        let note = |amp: f32| -> Vec<f32> {
            (0..48000)
                .map(|i| {
                    let t = i as f32 / sr;
                    amp * ((TAU * 110.0 * t).sin() + 0.4 * (TAU * 220.0 * t).sin())
                })
                .collect()
        };
        let k = [0.0, 0.6, 0.0, 0.5];
        let loud = rms(&run(Kind::SquareSynth, k, &note(0.3), sr)[9600..]);
        let soft = rms(&run(Kind::SquareSynth, k, &note(0.03), sr)[9600..]);
        let db = 20.0 * (loud / soft).log10();
        // 20 dB softer picking: only a few dB quieter.
        assert!(db > 0.5 && db < 6.0, "{db} dB apart");
    }

    #[test]
    fn pulsar_stays_shut_on_hiss_and_fades_out() {
        let sr = 48000.0;
        // Hiss at -60 dBFS RMS: no blips.
        let y = run(
            Kind::SquareSynth,
            [0.5, 0.5, 0.5, 0.5],
            &noise(48000, 1.7e-3),
            sr,
        );
        let p = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(p < 1e-4, "hiss opens the gate: {p}");
        // A note that stops: the square fades, no hard stop.
        let mut x = plucked(&[(110.0, 0.2)], sr);
        x.truncate(24000);
        x.extend(std::iter::repeat_n(0.0, 36000));
        let y = run(Kind::SquareSynth, [0.0, 0.6, 0.0, 0.5], &x, sr);
        let step = y
            .windows(2)
            .skip(24000)
            .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        // Gone within a third of a second.
        let tail = y[40000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(step < 0.2, "a click of {step} at the stop");
        assert!(tail < 1e-3, "still {tail} after the stop");
    }

    #[test]
    fn the_envelope_filter_opens_at_di_level() {
        let sr = 48000.0;
        // Soft playing, about -35 dBFS RMS.
        let x = plucked(&[(110.0, 0.035), (146.83, 0.035)], sr);
        let lvl = 20.0 * rms(&x).log10();
        assert!(lvl < -30.0, "{lvl}");
        let mut s = Synth::new(sr);
        s.prepare(Kind::EnvFilter, [0.2, 0.3, 1.0, 0.3], true);
        let mut most = 0.0f32;
        for v in &x {
            s.run(Kind::EnvFilter, *v);
            most = most.max(s.octaves * (1.0 - (-s.follow.v * SENSE_GAIN).exp()));
        }
        assert!(most > 3.0, "full SENSE opens only {most} octaves");
    }

    #[test]
    fn resonance_keeps_the_level() {
        let sr = 48000.0;
        let x = plucked(&[(110.0, 0.1), (82.41, 0.1)], sr);
        for (kind, r) in [(Kind::EnvFilter, 1), (Kind::StepFilter, 2)] {
            let mut k = [0.5; 4];
            k[r] = 0.0;
            let lo = run(kind, k, &x, sr);
            k[r] = 1.0;
            let hi = run(kind, k, &x, sr);
            let pk = |y: &[f32]| y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let db = 20.0 * (pk(&hi) / pk(&lo)).log10();
            let rdb = 20.0 * (rms(&hi) / rms(&lo)).log10();
            println!("RESO {kind:?} peak {db:.1} dB rms {rdb:.1} dB");
            assert!(db.abs() < 4.0, "{kind:?}: RESO 100 moves the peaks {db} dB");
        }
    }

    #[test]
    fn the_envelope_filter_opens_up_and_closes_down() {
        let sr = 48000.0;
        let n = 24000;
        let x = noise(n, 0.3);
        let bright = |y: &[f32]| {
            let d: f32 = y.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            let a: f32 = y.iter().map(|v| v.abs()).sum();
            d / a.max(1e-9)
        };
        let rest = run(Kind::EnvFilter, [0.3, 0.3, 0.5, 0.3], &x, sr);
        let up = run(Kind::EnvFilter, [0.3, 0.3, 1.0, 0.3], &x, sr);
        let down = run(Kind::EnvFilter, [0.3, 0.3, 0.0, 0.3], &x, sr);
        assert!(bright(&up) > bright(&rest) * 1.5);
        assert!(bright(&down) < bright(&rest) * 0.8);
    }

    #[test]
    fn the_step_filter_moves_without_clicks() {
        // A sine through hard steps: the cutoff moves in 1.5 ms, never in
        // one sample, so the output has no jumps bigger than the sine's.
        let sr = 48000.0;
        let x: Vec<f32> = (0..96000)
            .map(|i| 0.3 * (TAU * 330.0 * i as f32 / sr).sin())
            .collect();
        let y = run(Kind::StepFilter, [0.9, 1.0, 0.7, 1.0], &x, sr);
        let jump = y.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(jump < 0.2, "largest step {jump}");
    }
}
