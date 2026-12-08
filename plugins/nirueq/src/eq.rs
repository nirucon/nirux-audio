//! The equaliser.
//!
//! ```text
//! in -> [M/S encode] -> low cut -> low boost, low atten -> low mid
//!    -> high mid -> high -> [oversampled] character saturation -> DC block
//!    -> character tone -> high cut -> auto gain -> [M/S decode] -> output
//!    -> analyser
//! ```
//!
//! Every filter is a minimum-phase IIR section run in f64, so there is no
//! latency. The sections are direct form I (their state is the signal
//! itself), so redesigning them while a setting glides leaves no steps. Continuous settings glide (frequencies in log space) and the
//! sections are redesigned every 16 samples while they move; changes of
//! structure (slopes, shapes, character, stereo mode) crossfade from the
//! old chain to the new one over 12 ms. Nothing allocates in `process`.
use crate::analyser::Analyser;
use crate::design::*;
use crate::params::*;
use niruaudio::dsp::db_to_gain;
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::shared::Shared;

pub const SLICE: usize = 16;
const FADE_MS: f32 = 12.0;
const GLIDE_MS: f32 = 25.0;

/// The parts of the settings that change the structure of the chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Topo {
    pub lowcut_order: usize,
    pub highcut_order: usize,
    pub high_bell: bool,
    pub character: usize,
    pub stereo: usize,
    /// The saturation stage runs (off only for Clean at zero drive).
    pub shaper: bool,
    pub os: usize,
}

impl Topo {
    pub fn from_values(v: &[f32], offline: bool) -> Topo {
        let s = Settings::from_values(v);
        Topo {
            lowcut_order: s.lowcut_order,
            highcut_order: s.highcut_order,
            high_bell: s.high_bell,
            character: s.character,
            stereo: (v[STEREO].max(0.0).round() as usize).min(2),
            shaper: !(s.character == 0 && v[DRIVE] <= 0.0),
            os: if offline { 4 } else { 2 },
        }
    }
}

/// A soft clipper with slope 1 at zero, limited to +-1 at +-3.
#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

fn soft_slope(x: f32) -> f32 {
    let d = 27.0 + 9.0 * x * x;
    ((27.0 + 3.0 * x * x) * d - (27.0 * x + x * x * x) * 18.0 * x) / (d * d)
}

const TUBE_BIAS: f32 = 0.08;
const TAPE_BIAS: f32 = 0.05;
const TAPE_KNEE: f32 = 1.3;

/// The character's transfer curve, slope 1 at zero.
#[derive(Clone, Copy, Debug)]
struct Shaper {
    character: usize,
    tube_off: f32,
    tube_norm: f32,
    tape_off: f32,
    tape_norm: f32,
}

impl Shaper {
    fn new() -> Self {
        Shaper {
            character: 0,
            tube_off: soft(TUBE_BIAS),
            tube_norm: 1.0 / soft_slope(TUBE_BIAS),
            tape_off: soft(TAPE_BIAS),
            tape_norm: 1.0 / (TAPE_KNEE * soft_slope(TAPE_BIAS)),
        }
    }

    #[inline]
    fn shape(&self, x: f32) -> f32 {
        match self.character {
            // Clean: straight until close to full scale, then a firm knee.
            0 => {
                let x = x.clamp(-8.0, 8.0);
                let x2 = x * x;
                x / (1.0 + x2 * x2).sqrt().sqrt()
            }
            // Console: round and symmetrical, odd harmonics.
            1 => soft(x),
            // Tube: biased, so even harmonics come first.
            2 => (soft(x + TUBE_BIAS) - self.tube_off) * self.tube_norm,
            // Tape: an earlier, rounder knee with a little asymmetry.
            _ => (soft(x * TAPE_KNEE + TAPE_BIAS) - self.tape_off) * self.tape_norm,
        }
    }
}

/// How hard each character drives its curve at Drive 0 (dB).
pub const BASE_DRIVE_DB: [f32; 4] = [0.0, 3.0, 4.0, 4.5];
/// Drive at 100 % adds this much (dB).
pub const DRIVE_DB: f32 = 18.0;

/// The gains around the character's curve for a drive (percent): the
/// signal goes in hotter and comes out quieter by the same amount.
fn drive_gains(character: usize, drive: f32) -> (f32, f32) {
    let pre = db_to_gain(BASE_DRIVE_DB[character.min(3)] + drive * 0.01 * DRIVE_DB);
    (pre, 1.0 / pre)
}

/// One complete chain (both channels) for one structure.
#[derive(Clone, Copy)]
struct Engine {
    topo: Topo,
    coefs: [Coefs; N_SECTIONS],
    /// Indices of the sections that are not the identity, in order;
    /// `n_pre` of them run before the character stage.
    act: [u8; N_SECTIONS],
    n_act: usize,
    n_pre: usize,
    /// Per channel and section: the last two inputs and outputs.
    z: [[[f64; 4]; N_SECTIONS]; 2],
    os: [Oversampler; 2],
    shaper: Shaper,
    dc: [[f32; 2]; 2],
    dc_r: f32,
}

impl Engine {
    fn new(sr: f32) -> Self {
        Engine {
            topo: Topo {
                lowcut_order: 0,
                highcut_order: 0,
                high_bell: false,
                character: 0,
                stereo: 0,
                shaper: false,
                os: 2,
            },
            coefs: [Coefs::IDENTITY; N_SECTIONS],
            act: [0; N_SECTIONS],
            n_act: 0,
            n_pre: 0,
            z: [[[0.0; 4]; N_SECTIONS]; 2],
            os: [Oversampler::new(); 2],
            shaper: Shaper::new(),
            dc: [[0.0; 2]; 2],
            dc_r: (-2.0 * std::f32::consts::PI * 8.0 / sr).exp(),
        }
    }

    fn reset(&mut self) {
        self.z = [[[0.0; 4]; N_SECTIONS]; 2];
        for o in &mut self.os {
            o.reset();
        }
        self.dc = [[0.0; 2]; 2];
    }

    fn set_topo(&mut self, t: Topo) {
        if t.os != self.topo.os || t.shaper != self.topo.shaper {
            for o in &mut self.os {
                o.set_factor(t.os);
                o.reset();
            }
            self.dc = [[0.0; 2]; 2];
        }
        // The filters are linear, so their states convert between left and
        // right and mid and side exactly (the short oversampling filters
        // are covered by the crossfade).
        let was_ms = self.topo.stereo != 0;
        let is_ms = t.stereo != 0;
        if was_ms != is_ms {
            let k = if is_ms { 0.5 } else { 1.0 };
            for s in 0..N_SECTIONS {
                for j in 0..4 {
                    let (a, b) = (self.z[0][s][j], self.z[1][s][j]);
                    self.z[0][s][j] = (a + b) * k;
                    self.z[1][s][j] = (a - b) * k;
                }
            }
            // The oversamplers' states are private to the kit: start the
            // right one from the left (exact for mono material).
            if !is_ms {
                self.os[1] = self.os[0];
            }
            for j in 0..2 {
                let (a, b) = (self.dc[0][j], self.dc[1][j]);
                self.dc[0][j] = (a + b) * k as f32;
                self.dc[1][j] = (a - b) * k as f32;
            }
        }
        self.shaper.character = t.character;
        self.topo = t;
    }

    fn set_coefs(&mut self, c: &[Coefs; N_SECTIONS]) {
        self.coefs = *c;
        let mut n = 0;
        let mut pre = 0;
        for (k, s) in c.iter().enumerate() {
            if *s != Coefs::IDENTITY {
                self.act[n] = k as u8;
                n += 1;
                if k < PRE {
                    pre += 1;
                }
            } else {
                // A section that becomes the identity forgets its state, so
                // it starts clean if it comes back.
                self.z[0][k] = [0.0; 4];
                self.z[1][k] = [0.0; 4];
            }
        }
        self.n_act = n;
        self.n_pre = pre;
    }

    #[inline]
    fn sections(&mut self, ch: usize, mut v: f64, from: usize, to: usize) -> f64 {
        for i in from..to {
            let k = self.act[i] as usize;
            let c = &self.coefs[k];
            let z = &mut self.z[ch][k];
            let y = c.b0 * v + c.b1 * z[0] + c.b2 * z[1] - c.a1 * z[2] - c.a2 * z[3];
            *z = [v, z[0], y, z[2]];
            v = y;
        }
        v
    }

    #[inline]
    fn run(&mut self, ch: usize, x: f32, pre: f32, post: f32) -> f32 {
        let mut v = self.sections(ch, x as f64, 0, self.n_pre);
        if self.topo.shaper {
            let sh = self.shaper;
            // Drive scales inside the oversampled function, so the
            // up and down filters only ever see the plain signal.
            let y = self.os[ch].process(v as f32, |s| sh.shape(s * pre) * post);
            let y = if self.topo.character >= 2 {
                // The biased curves make a little DC: block it.
                let d = &mut self.dc[ch];
                let o = y - d[0] + self.dc_r * d[1];
                d[0] = y;
                d[1] = o;
                o
            } else {
                y
            };
            v = y as f64;
        }
        self.sections(ch, v, self.n_pre, self.n_act) as f32
    }

    /// One stereo frame; `ag` is the auto gain applied to what is processed.
    #[inline]
    fn frame(&mut self, l: f32, r: f32, pre: f32, post: f32, ag: f32) -> (f32, f32) {
        match self.topo.stereo {
            0 => (
                self.run(0, l, pre, post) * ag,
                self.run(1, r, pre, post) * ag,
            ),
            // Mid or Side: channel 0 runs on the mid, channel 1 on the
            // side. The one that is not heard still runs, so its state is
            // ready when the mode changes (see `set_topo`).
            1 => {
                let (m, s) = ((l + r) * 0.5, (l - r) * 0.5);
                let m = self.run(0, m, pre, post) * ag;
                self.run(1, s, pre, post);
                (m + s, m - s)
            }
            _ => {
                let (m, s) = ((l + r) * 0.5, (l - r) * 0.5);
                self.run(0, m, pre, post);
                let s = self.run(1, s, pre, post) * ag;
                (m + s, m - s)
            }
        }
    }
}

/// Settings that glide, by index into `Eq::target`.
const G_LC_FREQ: usize = 0;
const G_LOW_FREQ: usize = 1;
const G_BOOST: usize = 2;
const G_ATTEN: usize = 3;
const G_LM_FREQ: usize = 4;
const G_LM_GAIN: usize = 5;
const G_LM_Q: usize = 6;
const G_HM_FREQ: usize = 7;
const G_HM_GAIN: usize = 8;
const G_HM_Q: usize = 9;
const G_HIGH_FREQ: usize = 10;
const G_HIGH_GAIN: usize = 11;
const G_HC_FREQ: usize = 12;
const G_DRIVE: usize = 13;
const G_OUT: usize = 14;
const G_AUTO: usize = 15;
const N_GLIDE: usize = 16;
/// Glides in log space (frequencies, Q).
const LOG_GLIDE: [bool; N_GLIDE] = [
    true, true, false, false, true, false, true, true, false, true, true, false, true, false,
    false, false,
];

/// A dynamic bell's detector (0.16): the input through a band-pass at
/// the bell's frequency and Q, and its level.
#[derive(Clone, Copy, Default)]
struct DynDet {
    c: [f64; 4],
    s: [f64; 2],
    for_fq: (f32, f32),
    env: f32,
}

impl DynDet {
    fn design(&mut self, sr: f32, f: f32, q: f32) {
        if self.for_fq == (f, q) {
            return;
        }
        self.for_fq = (f, q);
        let w = std::f64::consts::TAU * (f as f64).clamp(10.0, sr as f64 * 0.45) / sr as f64;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * (q as f64).max(0.1));
        let a0 = 1.0 + alpha;
        // RBJ band-pass, 0 dB at the centre.
        self.c = [alpha / a0, -alpha / a0, -2.0 * c / a0, (1.0 - alpha) / a0];
    }
    #[inline]
    fn tick(&mut self, x: f32, att: f32, rel: f32) {
        let x = x as f64;
        let y = self.c[0] * x + self.s[0];
        self.s[0] = self.s[1] - self.c[2] * y;
        self.s[1] = self.c[1] * x - self.c[3] * y;
        let a = (y as f32).abs();
        let k = if a > self.env { att } else { rel };
        self.env += k * (a - self.env);
    }
    fn reset(&mut self) {
        self.s = [0.0; 2];
        self.env = 0.0;
    }
}

/// The level above the threshold where a dynamic bell has moved all the
/// way (dB).
const DYN_SPAN_DB: f32 = 12.0;

pub struct Eq {
    sr: f32,
    /// Dynamic bells: detectors and the offsets in use (dB) for the low
    /// and the high mid.
    dyn_det: [DynDet; 2],
    dyn_db: [f32; 2],
    dyn_att: f32,
    dyn_rel: f32,
    eng: Engine,
    old: Engine,
    fade: u32,
    fade_len: u32,
    target: [f32; N_GLIDE],
    value: [f32; N_GLIDE],
    k_slice: f32,
    first: bool,
    /// The values auto gain was last computed for.
    auto_for: [f32; N_PARAMS],
    auto_table: [(f64, f64, f64); AUTO_POINTS],
    auto_lin: f32,
    analyser: Analyser,
}

impl Eq {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(8000.0);
        Eq {
            sr,
            dyn_det: [DynDet::default(); 2],
            dyn_db: [0.0; 2],
            dyn_att: 1.0 - (-1.0 / (0.003 * sr)).exp(),
            dyn_rel: 1.0 - (-1.0 / (0.08 * sr)).exp(),
            eng: Engine::new(sr),
            old: Engine::new(sr),
            fade: 0,
            fade_len: (FADE_MS * 0.001 * sr) as u32,
            target: [0.0; N_GLIDE],
            value: [0.0; N_GLIDE],
            k_slice: 1.0 - (-(SLICE as f32) / (GLIDE_MS * 0.001 * sr)).exp(),
            first: true,
            auto_for: [f32::NAN; N_PARAMS],
            auto_table: auto_table(sr),
            auto_lin: 1.0,
            analyser: Analyser::new(sr),
        }
    }

    pub fn reset(&mut self) {
        self.eng.reset();
        self.old.reset();
        self.fade = 0;
        self.first = true;
        self.analyser.reset();
        for d in self.dyn_det.iter_mut() {
            d.reset();
        }
        self.dyn_db = [0.0; 2];
    }

    fn targets(&mut self, v: &[f32]) {
        let s = Settings::from_values(v);
        let t = &mut self.target;
        t[G_LC_FREQ] = s.lowcut_freq.max(1.0).ln();
        t[G_LOW_FREQ] = s.low_freq.ln();
        t[G_BOOST] = s.low_boost;
        t[G_ATTEN] = s.low_atten;
        t[G_LM_FREQ] = s.lm_freq.max(1.0).ln();
        t[G_LM_GAIN] = s.lm_gain;
        t[G_LM_Q] = s.lm_q.max(0.01).ln();
        t[G_HM_FREQ] = s.hm_freq.max(1.0).ln();
        t[G_HM_GAIN] = s.hm_gain;
        t[G_HM_Q] = s.hm_q.max(0.01).ln();
        t[G_HIGH_FREQ] = s.high_freq.ln();
        t[G_HIGH_GAIN] = s.high_gain;
        t[G_HC_FREQ] = s.highcut_freq.max(1.0).ln();
        t[G_DRIVE] = v[DRIVE];
        t[G_OUT] = db_to_gain(v[OUTPUT]);
        // Auto gain: recomputed from the target design only when a setting
        // that shapes the curve changed.
        let curve_changed = (0..N_PARAMS)
            .filter(|&i| i != OUTPUT && i != DRIVE && i != STEREO && i != AUTO_GAIN)
            .any(|i| v[i].to_bits() != self.auto_for[i].to_bits());
        if curve_changed {
            self.auto_for.copy_from_slice(&v[..N_PARAMS]);
            let c = design(&s, self.sr);
            self.auto_lin = auto_gain(&c, &self.auto_table);
        }
        t[G_AUTO] = if v[AUTO_GAIN] >= 0.5 {
            self.auto_lin
        } else {
            1.0
        };
    }

    /// Move the glides one slice on; true when a filter setting moved.
    fn glide(&mut self) -> bool {
        let mut moved = false;
        for (i, &log) in LOG_GLIDE.iter().enumerate() {
            let (t, v) = (self.target[i], self.value[i]);
            if t == v {
                continue;
            }
            let nv = v + (t - v) * self.k_slice;
            let eps = if log { 1e-4 } else { 1e-4 * (1.0 + t.abs()) };
            self.value[i] = if (t - nv).abs() < eps { t } else { nv };
            if i < G_DRIVE {
                moved = true;
            }
        }
        moved
    }

    fn redesign(&mut self, v: &[f32]) {
        let g = &self.value;
        let mut s = Settings::from_values(v);
        s.lowcut_freq = g[G_LC_FREQ].exp();
        s.low_freq = g[G_LOW_FREQ].exp();
        s.low_boost = g[G_BOOST];
        s.low_atten = g[G_ATTEN];
        s.lm_freq = g[G_LM_FREQ].exp();
        s.lm_gain = g[G_LM_GAIN] + self.dyn_db[0];
        s.lm_q = g[G_LM_Q].exp();
        s.hm_freq = g[G_HM_FREQ].exp();
        s.hm_gain = g[G_HM_GAIN] + self.dyn_db[1];
        s.hm_q = g[G_HM_Q].exp();
        s.high_freq = g[G_HIGH_FREQ].exp();
        s.high_gain = g[G_HIGH_GAIN];
        s.highcut_freq = g[G_HC_FREQ].exp();
        // The structure follows the engine (it may lag the values while a
        // crossfade starts).
        let t = self.eng.topo;
        s.lowcut_order = t.lowcut_order;
        s.highcut_order = t.highcut_order;
        s.high_bell = t.high_bell;
        s.character = t.character;
        let c = design(&s, self.sr);
        self.eng.set_coefs(&c);
    }

    pub fn process(
        &mut self,
        v: &[f32],
        offline: bool,
        shared: Option<&Shared>,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.targets(v);
        let topo = Topo::from_values(v, offline);
        if self.first {
            self.first = false;
            self.value = self.target;
            self.eng.set_topo(topo);
            self.redesign(v);
            self.fade = 0;
        } else if topo != self.eng.topo {
            self.old = self.eng;
            self.eng.set_topo(topo);
            self.redesign(v);
            self.fade = self.fade_len.max(1);
        }
        let n = l.len().min(r.len());
        let mut start = 0;
        while start < n {
            let end = (start + SLICE).min(n);
            let (out0, ag0) = (self.value[G_OUT], self.value[G_AUTO]);
            let mut moved = self.glide();
            // Dynamic bells: the offset from the band's level (measured up
            // to the last slice); off (0 dB range) leaves the bell static.
            let ranges = [v[LM_DYN], v[HM_DYN]];
            let thrs = [v[LM_DYN_THR], v[HM_DYN_THR]];
            for b in 0..2 {
                let want = if ranges[b] != 0.0 {
                    let lvl = 20.0 * self.dyn_det[b].env.max(1e-9).log10();
                    ranges[b] * ((lvl - thrs[b]) / DYN_SPAN_DB).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if (want - self.dyn_db[b]).abs() > 0.02 || (want == 0.0 && self.dyn_db[b] != 0.0) {
                    self.dyn_db[b] = want;
                    moved = true;
                }
            }
            if moved {
                self.redesign(v);
            }
            let dyn_on = [ranges[0] != 0.0, ranges[1] != 0.0];
            if dyn_on[0] || dyn_on[1] {
                let fq = [
                    (self.value[G_LM_FREQ].exp(), self.value[G_LM_Q].exp()),
                    (self.value[G_HM_FREQ].exp(), self.value[G_HM_Q].exp()),
                ];
                let (att, rel) = (self.dyn_att, self.dyn_rel);
                for b in 0..2 {
                    if !dyn_on[b] {
                        continue;
                    }
                    let d = &mut self.dyn_det[b];
                    d.design(self.sr, fq[b].0, fq[b].1);
                    for i in start..end {
                        d.tick(0.5 * (l[i] + r[i]), att, rel);
                    }
                }
            }
            let (out1, ag1) = (self.value[G_OUT], self.value[G_AUTO]);
            let drive = self.value[G_DRIVE];
            let (pre, post) = drive_gains(self.eng.topo.character, drive);
            let (old_pre, old_post) = drive_gains(self.old.topo.character, drive);
            let len = (end - start) as f32;
            for (k, i) in (start..end).enumerate() {
                let t = (k + 1) as f32 / len;
                let ag = ag0 + (ag1 - ag0) * t;
                let og = out0 + (out1 - out0) * t;
                let (mut a, mut b) = self.eng.frame(l[i], r[i], pre, post, ag);
                if self.fade > 0 {
                    let (oa, ob) = self.old.frame(l[i], r[i], old_pre, old_post, ag);
                    // A raised-cosine fade: the new chain comes in gently,
                    // which hides its first samples (filters starting up).
                    let t = self.fade as f32 / self.fade_len.max(1) as f32;
                    let m = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
                    a += (oa - a) * m;
                    b += (ob - b) * m;
                    self.fade -= 1;
                }
                l[i] = a * og;
                r[i] = b * og;
            }
            start = end;
        }
        if let Some(sh) = shared {
            self.analyser.feed(l, r, sh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::{gain_to_db, Noise};

    pub fn defaults() -> Vec<f32> {
        PARAMS.iter().map(|p| p.default).collect()
    }

    fn sine(sr: f32, f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                amp * (2.0 * std::f64::consts::PI * f as f64 * i as f64 / sr as f64).sin() as f32
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
    }

    fn run(eq: &mut Eq, v: &[f32], l: &mut [f32], r: &mut [f32]) {
        let _g = niruaudio::dsp::DenormalGuard::new();
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            eq.process(v, false, None, a, b);
        }
    }

    /// The gain (dB) of a sine at `f` through the settings `v`.
    fn sine_gain(v: &[f32], sr: f32, f: f32) -> f32 {
        let n = (sr * 1.0) as usize + (sr / f * 20.0) as usize;
        let x = sine(sr, f, 0.05, n);
        let mut l = x.clone();
        let mut r = x.clone();
        let mut eq = Eq::new(sr);
        run(&mut eq, v, &mut l, &mut r);
        let skip = n / 2;
        gain_to_db(rms(&l[skip..]) / rms(&x[skip..]))
    }

    /// The gain (dB) of a sine at `f` and amplitude `amp`, settled.
    fn sine_gain_at(v: &[f32], sr: f32, f: f32, amp: f32) -> f32 {
        let n = sr as usize;
        let x = sine(sr, f, amp, n);
        let (mut l, mut r) = (x.clone(), x.clone());
        let mut eq = Eq::new(sr);
        run(&mut eq, v, &mut l, &mut r);
        gain_to_db(rms(&l[n / 2..]) / rms(&x[n / 2..]))
    }

    #[test]
    fn dynamic_bells_move_only_when_the_band_is_loud() {
        let sr = 48000.0;
        let mut v = defaults();
        v[HM_FREQ] = 3000.0;
        v[HM_Q] = 2.0;
        v[HM_DYN] = -9.0;
        v[HM_DYN_THR] = -30.0;
        // Quiet (-46 dBFS, well under the threshold): no cut.
        let quiet = sine_gain_at(&v, sr, 3000.0, 0.005);
        // Loud (-6 dBFS, over the threshold by more than the span): the
        // whole range.
        let loud = sine_gain_at(&v, sr, 3000.0, 0.5);
        // Loud but far from the band: the bell stays (the detector only
        // hears its band).
        let away = sine_gain_at(&v, sr, 300.0, 0.5);
        assert!(quiet.abs() < 0.1, "quiet {quiet}");
        assert!((loud + 9.0).abs() < 0.3, "loud {loud}");
        assert!(away.abs() < 0.3, "away {away}");
        // A boost works the other way round.
        v[HM_DYN] = 6.0;
        let up = sine_gain_at(&v, sr, 3000.0, 0.3);
        assert!((up - 6.0).abs() < 0.3, "up {up}");
    }

    #[test]
    fn no_dynamic_range_is_the_static_eq() {
        // Projects from before 0.16 (range 0): the thresholds do nothing.
        let sr = 48000.0;
        let mut v = defaults();
        v[LM_FREQ] = 400.0;
        v[LM_GAIN] = -4.0;
        let x = sine(sr, 400.0, 0.5, 24000);
        let go = |v: &[f32]| {
            let (mut l, mut r) = (x.clone(), x.clone());
            let mut eq = Eq::new(sr);
            run(&mut eq, v, &mut l, &mut r);
            l
        };
        let a = go(&v);
        v[LM_DYN_THR] = -60.0;
        v[HM_DYN_THR] = -60.0;
        assert_eq!(a, go(&v));
    }

    #[test]
    fn flat_settings_null() {
        for sr in [44100.0, 48000.0, 96000.0] {
            for auto in [0.0, 1.0] {
                let mut v = defaults();
                v[AUTO_GAIN] = auto;
                let mut nz = Noise::new(5);
                let x: Vec<f32> = (0..20000).map(|_| 0.5 * nz.next()).collect();
                let y: Vec<f32> = x.iter().map(|s| s * 0.7).collect();
                let (mut l, mut r) = (x.clone(), y.clone());
                let mut eq = Eq::new(sr);
                run(&mut eq, &v, &mut l, &mut r);
                let dl: Vec<f32> = l.iter().zip(&x).map(|(a, b)| a - b).collect();
                let dr: Vec<f32> = r.iter().zip(&y).map(|(a, b)| a - b).collect();
                let null = gain_to_db(rms(&dl).max(rms(&dr)) / rms(&x));
                assert!(null < -100.0, "{sr} auto {auto}: null {null} dB");
            }
        }
    }

    #[test]
    fn bands_hit_their_gain_at_their_frequency() {
        for sr in [44100.0, 48000.0, 96000.0] {
            type Case = (usize, f32, Vec<(usize, f32)>, f32, f32);
            let cases: Vec<Case> = vec![
                // (label param, frequency, settings, expected dB, tolerance)
                (
                    LM_GAIN,
                    500.0,
                    vec![(LM_FREQ, 500.0), (LM_GAIN, 9.0)],
                    9.0,
                    0.25,
                ),
                (
                    LM_GAIN,
                    150.0,
                    vec![(LM_FREQ, 150.0), (LM_GAIN, -12.0), (LM_Q, 4.0)],
                    -12.0,
                    0.3,
                ),
                (
                    HM_GAIN,
                    4000.0,
                    vec![(HM_FREQ, 4000.0), (HM_GAIN, -6.0)],
                    -6.0,
                    0.25,
                ),
                (
                    HM_GAIN,
                    1200.0,
                    vec![(HM_FREQ, 1200.0), (HM_GAIN, 12.0), (HM_Q, 0.5)],
                    12.0,
                    0.3,
                ),
                (
                    HIGH_GAIN,
                    10000.0,
                    vec![(HIGH_FREQ, 3.0), (HIGH_SHAPE, 1.0), (HIGH_GAIN, 6.0)],
                    6.0,
                    0.25,
                ),
                // A shelf: full gain well above its corner, half at it.
                (
                    HIGH_GAIN,
                    16000.0,
                    vec![(HIGH_FREQ, 0.0), (HIGH_GAIN, 8.0)],
                    8.0,
                    0.8,
                ),
                (
                    HIGH_GAIN,
                    3000.0,
                    vec![(HIGH_FREQ, 0.0), (HIGH_GAIN, 8.0)],
                    4.0,
                    0.4,
                ),
                // The low band (100 Hz): boost 6 = +9 dB and atten 6 = -6 dB,
                // measured well below the corner.
                (
                    LOW_BOOST,
                    20.0,
                    vec![(LOW_FREQ, 3.0), (LOW_BOOST, 6.0)],
                    9.0,
                    1.0,
                ),
                (
                    LOW_ATTEN,
                    30.0,
                    vec![(LOW_FREQ, 3.0), (LOW_ATTEN, 6.0)],
                    -6.0,
                    1.0,
                ),
            ];
            for (p, f, set, want, tol) in cases {
                let mut v = defaults();
                for (k, x) in set {
                    v[k] = x;
                }
                let g = sine_gain(&v, sr, f);
                assert!(
                    (g - want).abs() < tol,
                    "{sr}: {} at {f} Hz: {g:.2} dB, want {want}",
                    PARAMS[p].key
                );
                // The curve on the display says the same.
                let c = design(&Settings::from_values(&v), sr);
                let d = response_db(&c, sr, f);
                assert!((d - g).abs() < 0.1, "display {d} vs measured {g}");
            }
        }
    }

    #[test]
    fn low_cut_slopes_are_right() {
        let sr = 48000.0;
        for (slope, order) in LOWCUT_ORDERS.iter().enumerate().skip(1) {
            let mut v = defaults();
            v[LOWCUT_SLOPE] = slope as f32;
            v[LOWCUT_FREQ] = 800.0;
            let g1 = sine_gain(&v, sr, 400.0);
            let g2 = sine_gain(&v, sr, 200.0);
            let per_oct = g1 - g2;
            let want = 6.0 * *order as f32;
            assert!(
                (per_oct - want).abs() < 0.6,
                "{}: {per_oct:.2} dB/oct (at 200: {g1:.1}, 100: {g2:.1})",
                LOWCUT_SLOPES[slope]
            );
            // -3 dB at the corner, flat an octave above... nearly.
            let corner = sine_gain(&v, sr, 800.0);
            assert!((corner + 3.01).abs() < 0.2, "corner {corner}");
        }
        for (slope, order) in HIGHCUT_ORDERS.iter().enumerate().skip(1) {
            let mut v = defaults();
            v[HIGHCUT_SLOPE] = slope as f32;
            v[HIGHCUT_FREQ] = 1000.0;
            let per_oct = sine_gain(&v, sr, 2000.0) - sine_gain(&v, sr, 4000.0);
            let want = 6.0 * *order as f32;
            // The bilinear transform makes it a little steeper up high.
            assert!(
                per_oct > want - 0.6 && per_oct < want + 2.5,
                "high cut {}: {per_oct:.2} dB/oct",
                HIGHCUT_SLOPES[slope]
            );
        }
    }

    #[test]
    fn mid_and_side_modes_leave_the_other_alone() {
        let sr = 48000.0;
        for mode in [1.0, 2.0] {
            let mut v = defaults();
            v[STEREO] = mode;
            v[LM_GAIN] = 12.0;
            v[HIGH_GAIN] = -10.0;
            v[LOWCUT_SLOPE] = 3.0;
            v[LOWCUT_FREQ] = 300.0;
            v[CHARACTER] = 2.0;
            v[DRIVE] = 60.0;
            v[AUTO_GAIN] = 1.0;
            let mut nz = Noise::new(11);
            let l0: Vec<f32> = (0..24000).map(|_| 0.3 * nz.next()).collect();
            let r0: Vec<f32> = (0..24000).map(|_| 0.3 * nz.next()).collect();
            let (mut l, mut r) = (l0.clone(), r0.clone());
            let mut eq = Eq::new(sr);
            run(&mut eq, &v, &mut l, &mut r);
            let mut untouched = 0.0f32;
            let mut changed = 0.0f32;
            for i in 0..l.len() {
                let (m0, s0) = ((l0[i] + r0[i]) * 0.5, (l0[i] - r0[i]) * 0.5);
                let (m1, s1) = ((l[i] + r[i]) * 0.5, (l[i] - r[i]) * 0.5);
                let (keep, proc) = if mode == 1.0 {
                    ((s1 - s0).abs(), (m1 - m0).abs())
                } else {
                    ((m1 - m0).abs(), (s1 - s0).abs())
                };
                untouched = untouched.max(keep);
                changed = changed.max(proc);
            }
            assert!(
                untouched < 1e-6,
                "mode {mode}: other channel moved {untouched}"
            );
            assert!(changed > 0.05, "mode {mode}: nothing happened");
        }
    }

    /// Pink-ish noise (Paul Kellet's economy filter).
    fn pink(n: usize, seed: u32) -> Vec<f32> {
        let mut nz = Noise::new(seed);
        let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
        (0..n)
            .map(|_| {
                let w = nz.next();
                b0 = 0.99765 * b0 + w * 0.0990460;
                b1 = 0.96300 * b1 + w * 0.2965164;
                b2 = 0.57000 * b2 + w * 1.0526913;
                (b0 + b1 + b2 + w * 0.1848) * 0.1
            })
            .collect()
    }

    #[test]
    fn auto_gain_keeps_the_level() {
        let sr = 48000.0;
        let x = pink(sr as usize * 4, 9);
        let cases: Vec<Vec<(usize, f32)>> = vec![
            vec![(LM_FREQ, 1000.0), (LM_GAIN, 6.0)],
            vec![(HIGH_FREQ, 2.0), (HIGH_GAIN, 6.0)],
            vec![(LOW_FREQ, 3.0), (LOW_BOOST, 4.0)],
            vec![
                (HM_FREQ, 3000.0),
                (HM_GAIN, 8.0),
                (HM_Q, 0.7),
                (LM_GAIN, 4.0),
            ],
            vec![(LM_FREQ, 300.0), (LM_GAIN, -8.0), (HIGH_GAIN, 5.0)],
        ];
        for set in cases {
            let mut v = defaults();
            for (k, val) in &set {
                v[*k] = *val;
            }
            let level = |auto: f32| {
                let mut v = v.clone();
                v[AUTO_GAIN] = auto;
                let (mut l, mut r) = (x.clone(), x.clone());
                let mut eq = Eq::new(sr);
                run(&mut eq, &v, &mut l, &mut r);
                gain_to_db(rms(&l[4800..]) / rms(&x[4800..]))
            };
            let (off, on) = (level(0.0), level(1.0));
            eprintln!("auto gain {set:?}: off {off:+.2} dB, on {on:+.2} dB");
            assert!(on.abs() < 1.5, "{set:?}: {on:.2} dB with auto gain");
            if off.abs() > 1.0 {
                assert!(on.abs() < off.abs(), "{set:?}: auto gain made it worse");
            }
        }
    }

    fn extreme(sr: f32, k: usize) -> Vec<f32> {
        let mut v = defaults();
        v[LOWCUT_SLOPE] = (k % 6) as f32;
        v[LOWCUT_FREQ] = if k % 2 == 0 { 1000.0 } else { 10.0 };
        v[LOW_FREQ] = (k % 6) as f32;
        v[LOW_BOOST] = 10.0;
        v[LOW_ATTEN] = if k % 3 == 0 { 10.0 } else { 0.0 };
        v[LM_FREQ] = if k % 2 == 0 { 40.0 } else { 3000.0 };
        v[LM_GAIN] = 18.0;
        v[LM_Q] = 8.0;
        v[HM_FREQ] = if k % 2 == 0 { 16000.0 } else { 300.0 };
        v[HM_GAIN] = if k % 2 == 0 { 18.0 } else { -18.0 };
        v[HM_Q] = if k % 2 == 0 { 8.0 } else { 0.3 };
        v[HIGH_FREQ] = 5.0;
        v[HIGH_SHAPE] = (k % 2) as f32;
        v[HIGH_GAIN] = 18.0;
        v[HIGHCUT_SLOPE] = (k % 5) as f32;
        v[HIGHCUT_FREQ] = if k % 2 == 0 { 22000.0 } else { 1000.0 };
        v[CHARACTER] = (k % 4) as f32;
        v[DRIVE] = 100.0;
        v[STEREO] = (k % 3) as f32;
        v[AUTO_GAIN] = (k % 2) as f32;
        v[OUTPUT] = 18.0;
        let _ = sr;
        v
    }

    #[test]
    fn stable_at_every_rate_and_extreme() {
        for sr in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
            let shared = Shared::with_extras(&PARAMS, 0, crate::analyser::SCOPE_LEN);
            let mut eq = Eq::new(sr);
            let mut nz = Noise::new(3);
            let mut peak = 0.0f32;
            for k in 0..48 {
                let v = extreme(sr, k);
                let mut l: Vec<f32> = (0..1024)
                    .map(|i| {
                        if k % 4 == 3 {
                            nz.next()
                        } else {
                            (2.0 * std::f32::consts::PI * 37.0 * (k * 1024 + i) as f32 / sr).sin()
                        }
                    })
                    .collect();
                let mut r: Vec<f32> = l.iter().map(|x| -x).collect();
                let _g = niruaudio::dsp::DenormalGuard::new();
                eq.process(&v, k % 7 == 0, Some(&shared), &mut l, &mut r);
                for x in l.iter().chain(r.iter()) {
                    assert!(x.is_finite(), "{sr} block {k}");
                    peak = peak.max(x.abs());
                }
            }
            // +18 dB of gain on top of shelves and bells is loud, but bounded.
            assert!(peak < 3000.0, "{sr}: peak {peak}");
            for i in 0..shared.scope.len() {
                assert!(shared.scope[i].get().is_finite());
            }
        }
    }

    #[test]
    fn silence_gives_silence() {
        for ch in 0..4 {
            let mut v = defaults();
            v[CHARACTER] = ch as f32;
            v[DRIVE] = 80.0;
            v[LOW_BOOST] = 6.0;
            v[LOWCUT_SLOPE] = 2.0;
            let mut eq = Eq::new(48000.0);
            let mut l = vec![0.0f32; 48000];
            let mut r = l.clone();
            run(&mut eq, &v, &mut l, &mut r);
            assert!(
                l.iter().chain(r.iter()).all(|x| *x == 0.0),
                "character {ch}"
            );
        }
    }

    /// Automation and switches move without clicks: a low sine stays
    /// smooth (its second difference stays near that of the sine).
    #[test]
    fn changes_do_not_click() {
        let sr = 48000.0;
        let n = 512 * 120;
        let x = sine(sr, 80.0, 0.05, n);
        let mut l = x.clone();
        let mut r = x.clone();
        let mut eq = Eq::new(sr);
        let mut v = defaults();
        v[LM_FREQ] = 100.0;
        v[CHARACTER] = 1.0;
        let _g = niruaudio::dsp::DenormalGuard::new();
        for (k, (a, b)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            // Jump settings every block.
            v[LM_GAIN] = if k % 2 == 0 { 12.0 } else { -12.0 };
            v[LOW_FREQ] = (k % 6) as f32;
            v[LOW_BOOST] = if k % 3 == 0 { 8.0 } else { 0.0 };
            v[OUTPUT] = if k % 4 == 0 { 6.0 } else { -6.0 };
            v[AUTO_GAIN] = (k % 5 == 0) as u8 as f32;
            if k % 10 == 0 {
                v[CHARACTER] = ((k / 10) % 4) as f32;
                v[LOWCUT_SLOPE] = ((k / 10) % 6) as f32;
                v[LOWCUT_FREQ] = 20.0;
                v[HIGH_SHAPE] = ((k / 10) % 2) as f32;
                v[STEREO] = ((k / 10) % 3) as f32;
            }
            eq.process(&v, false, None, a, b);
        }
        let d2 = |y: &[f32]| {
            y.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let sine_d2 = d2(&x);
        let worst = d2(&l[512..]).max(d2(&r[512..]));
        for k in 1..l.len() / 512 {
            let b = d2(&l[k * 512 - 2..(k + 1) * 512]).max(d2(&r[k * 512 - 2..(k + 1) * 512]));
            if b > sine_d2 * 40.0 {
                eprintln!("block {k}: {b}");
            }
        }
        // A gain of +12 dB on a sine scales its second difference by 4;
        // a click would be orders of magnitude above that.
        assert!(worst < sine_d2 * 40.0, "worst {worst} vs sine {sine_d2}");
    }

    /// The character stage is subtle at Drive 0 and grows with Drive.
    #[test]
    fn character_saturates_with_level() {
        let sr = 48000.0;
        let thd = |ch: usize, drive: f32, amp: f32| {
            let mut v = defaults();
            v[CHARACTER] = ch as f32;
            v[DRIVE] = drive;
            let x = sine(sr, 1000.0, amp, 48000);
            let (mut l, mut r) = (x.clone(), x.clone());
            let mut eq = Eq::new(sr);
            run(&mut eq, &v, &mut l, &mut r);
            // Remove the fundamental by projection, what is left is distortion
            // (and the small tone shaping, which is linear and also projected).
            let (mut s, mut c) = (0.0f64, 0.0f64);
            let w = 2.0 * std::f64::consts::PI * 1000.0 / sr as f64;
            for (i, y) in l.iter().enumerate().skip(24000) {
                s += *y as f64 * (w * i as f64).sin();
                c += *y as f64 * (w * i as f64).cos();
            }
            let k = 2.0 / 24000.0;
            let (s, c) = (s * k, c * k);
            let res: Vec<f32> = l
                .iter()
                .enumerate()
                .skip(24000)
                .map(|(i, y)| y - (s * (w * i as f64).sin() + c * (w * i as f64).cos()) as f32)
                .collect();
            gain_to_db(rms(&res) / rms(&x[24000..]))
        };
        for (ch, name) in CHARACTERS.iter().enumerate().skip(1) {
            let quiet = thd(ch, 0.0, 0.1);
            let loud = thd(ch, 100.0, 0.5);
            eprintln!(
                "{}: distortion {quiet:.1} dB quiet, {loud:.1} dB driven",
                name
            );
            assert!(quiet < -40.0 && quiet > -110.0, "{} quiet {quiet}", name);
            assert!(loud > -30.0, "{} loud {loud}", name);
        }
        let clean = thd(0, 0.0, 0.5);
        assert!(clean < -100.0, "clean {clean}");
    }

    /// The cost per stereo second, analyser included (run with --release).
    #[test]
    fn cost_is_low() {
        let sr = 48000.0;
        let mut v = defaults();
        v[LOWCUT_SLOPE] = 3.0;
        v[LOWCUT_FREQ] = 40.0;
        v[LOW_BOOST] = 4.0;
        v[LOW_ATTEN] = 3.0;
        v[LM_GAIN] = -3.0;
        v[HM_GAIN] = 3.0;
        v[HIGH_GAIN] = 2.0;
        v[HIGHCUT_SLOPE] = 2.0;
        v[CHARACTER] = 3.0;
        v[DRIVE] = 40.0;
        v[AUTO_GAIN] = 1.0;
        let shared = Shared::with_extras(&PARAMS, 0, crate::analyser::SCOPE_LEN);
        let mut eq = Eq::new(sr);
        let x = pink(48000, 4);
        let (mut l, mut r) = (x.clone(), x.clone());
        let _g = niruaudio::dsp::DenormalGuard::new();
        // Warm up, then ten seconds in 256-sample blocks.
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            eq.process(&v, false, Some(&shared), a, b);
        }
        let start = std::time::Instant::now();
        for _ in 0..10 {
            l.copy_from_slice(&x);
            r.copy_from_slice(&x);
            for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                eq.process(&v, false, Some(&shared), a, b);
            }
        }
        let secs = start.elapsed().as_secs_f64();
        eprintln!(
            "NIRUEQ (Tape, every band, analyser): {:.2} % of a core",
            secs / 10.0 * 100.0
        );
        if !cfg!(debug_assertions) {
            assert!(secs < 0.25, "{secs} s for 10 s of audio");
        }
    }
}
