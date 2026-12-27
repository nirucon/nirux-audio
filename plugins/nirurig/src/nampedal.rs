#![allow(clippy::needless_range_loop)]
//! RELIC (1.2): a NAM capture of a pedal in a pedal slot. The model is
//! loaded on the loader thread (`engine.rs`) like the NAM amp's and handed
//! over through a mailbox; a new one comes in under a short crossfade to
//! the dry signal, so changing the capture never clicks. With no model (none
//! chosen, or its capture not fetched yet) the pedal passes the dry signal:
//! a missing capture bypasses it.
//!
//! Knobs: INPUT (-12 to +12 dB into the model), TONE (a tilt after it,
//! darker left, brighter right), LEVEL (-12 to +12 dB out), MIX (dry to
//! wet). Before the amp it runs at the host rate (the oversampled signal
//! comes down for it and the wet goes back up, the dry stays as it is);
//! in the loop it plays both sides in DUAL.
use crate::engine::{NamBox, CH};
use crate::params::{nam_pedal_db, Kind};
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::dsp::{db_to_gain, Biquad, Shape};

/// The crossfade to dry while a new model goes in, ms.
const SWAP_MS: f32 = 6.0;

pub struct NamSlot {
    sr: f32,
    chans: usize,
    on: bool,
    started: bool,
    knobs: [f32; 4],
    /// The playing model, the one waiting for the swap fade, and the old
    /// one to hand back to the loader.
    pub eng: Option<Box<NamBox>>,
    pub next: Option<Box<NamBox>>,
    pub pending: bool,
    pub old: Option<Box<NamBox>>,
    /// The model's share: 0 while a swap waits, else 1.
    swap: f32,
    swap_step: f32,
    /// Smoothed controls: bypass, input, output, mix.
    wet: f32,
    wet_t: f32,
    drive: f32,
    drive_t: f32,
    level: f32,
    level_t: f32,
    mix: f32,
    mix_t: f32,
    k: f32,
    tilt: f32,
    shelf: [[Biquad; 2]; 2],
    /// A DC blocker on the model's output, per side (1.3).
    dc: [crate::amp::Hp1; 2],
    down: Oversampler,
    up: Oversampler,
}

impl NamSlot {
    pub fn new(sr: f32, chans: usize) -> NamSlot {
        let mut s = NamSlot {
            sr,
            chans: chans.clamp(1, 2),
            on: false,
            started: false,
            knobs: [-1.0; 4],
            eng: None,
            next: None,
            pending: false,
            old: None,
            swap: 1.0,
            swap_step: 1.0 / (SWAP_MS * 0.001 * sr),
            wet: 0.0,
            wet_t: 0.0,
            drive: 1.0,
            drive_t: 1.0,
            level: 1.0,
            level_t: 1.0,
            mix: 1.0,
            mix_t: 1.0,
            k: 1.0 - (-1.0 / (0.01 * sr)).exp(),
            tilt: f32::NAN,
            shelf: [[Biquad::default(); 2]; 2],
            dc: {
                let mut h = crate::amp::Hp1::default();
                h.set(sr, crate::engine::NAM_DC_HZ);
                [h; 2]
            },
            down: Oversampler::new(),
            up: Oversampler::new(),
        };
        s.set_tilt(0.0);
        s
    }

    fn set_tilt(&mut self, t: f32) {
        if (t - self.tilt).abs() < 1e-4 {
            return;
        }
        self.tilt = t;
        for c in &mut self.shelf {
            c[0].design(Shape::LowShelf, self.sr, 400.0, 0.6, -6.0 * t);
            c[1].design(Shape::HighShelf, self.sr, 1600.0, 0.6, 6.0 * t);
        }
    }

    pub fn reset(&mut self) {
        for c in &mut self.shelf {
            for b in c {
                b.reset();
            }
        }
        for d in &mut self.dc {
            d.reset();
        }
        self.down.reset();
        self.up.reset();
    }

    /// The reference of the model playing ("" for none).
    pub fn playing(&self) -> &str {
        self.eng.as_ref().map(|e| e.path.as_str()).unwrap_or("")
    }

    /// Whether `process` has anything to do (on with a model, or fading).
    pub fn active(&self) -> bool {
        (self.on && (self.eng.is_some() || self.pending)) || self.wet > 1e-5
    }

    /// The host latency the model adds while it plays.
    pub fn latency(&self) -> u32 {
        match &self.eng {
            Some(e) if self.on => e.eng.latency as u32,
            _ => 0,
        }
    }

    /// A model from the loader (None: no model): it goes in under the swap
    /// fade, at once when the pedal is silent.
    pub fn offer(&mut self, m: Option<Box<NamBox>>) {
        self.next = m;
        self.pending = true;
        // Nothing playing (no model, or the pedal is silent): at once.
        if self.eng.is_none() || (self.wet <= 1e-5 && !self.on) {
            self.swap = 0.0;
            self.take_next();
        }
    }

    fn take_next(&mut self) {
        if self.old.is_some() {
            return; // the last one is not handed back yet: next block
        }
        self.old = std::mem::replace(&mut self.eng, self.next.take());
        self.pending = false;
        for c in &mut self.shelf {
            for b in c {
                b.reset();
            }
        }
    }

    /// Offline: put a model in at once (offline the audio thread may free).
    pub fn set_now(&mut self, m: Option<Box<NamBox>>) {
        self.eng = m;
        self.next = None;
        self.pending = false;
        self.old = None;
        self.swap = 1.0;
    }

    /// Read the slot (once per block). Not a NAM pedal: it goes quiet.
    pub fn prepare(&mut self, kind: Kind, on: bool, k: [f32; 4]) {
        let first = !self.started;
        self.started = true;
        self.on = on && kind == Kind::NamPedal;
        self.wet_t = if self.on && self.eng.is_some() {
            1.0
        } else {
            0.0
        };
        if first {
            self.wet = self.wet_t;
        }
        if k != self.knobs {
            self.knobs = k;
            self.drive_t = db_to_gain(nam_pedal_db(k[0]));
            self.set_tilt(((k[1] / 100.0).clamp(0.0, 1.0) - 0.5) * 2.0);
            self.level_t = db_to_gain(nam_pedal_db(k[2]));
            self.mix_t = (k[3] / 100.0).clamp(0.0, 1.0);
            if first {
                self.drive = self.drive_t;
                self.level = self.level_t;
                self.mix = self.mix_t;
            }
        }
    }

    /// The per-sample gains: (into the model, the pedal's share against
    /// the bypass, the model's share in the pedal). Moves the swap fade
    /// and the smoothing one sample.
    #[inline]
    fn step(&mut self) -> (f32, f32, f32) {
        let k = self.k;
        self.wet += k * (self.wet_t - self.wet);
        if self.wet < 1e-6 && self.wet_t == 0.0 {
            self.wet = 0.0;
        }
        self.drive += k * (self.drive_t - self.drive);
        self.level += k * (self.level_t - self.level);
        self.mix += k * (self.mix_t - self.mix);
        if self.pending {
            self.swap = (self.swap - self.swap_step).max(0.0);
        } else {
            self.swap = (self.swap + self.swap_step).min(1.0);
        }
        let ms = if self.eng.is_some() {
            self.mix * self.swap
        } else {
            0.0
        };
        (self.drive, self.wet, ms)
    }

    /// Channel `c` of `h` (host rate, at most `CH`) through the pedal in
    /// place: the model with its tone and level, mixed with `h` by MIX
    /// (and the swap fade). `wet` gets each sample's share against the
    /// bypass. Side 1 plays the gains side 0 moved to.
    fn model(&mut self, c: usize, h: &mut [f32], wet: &mut [f32], g: &mut [[f32; 2]; CH]) {
        let n = h.len();
        if c == 0 {
            for i in 0..n {
                let (d, w, ms) = self.step();
                g[i] = [d, ms];
                wet[i] = w;
            }
        }
        let level = self.level;
        let Some(e) = self.eng.as_mut() else {
            return;
        };
        let mut y = [0.0f32; CH];
        for i in 0..n {
            y[i] = h[i] * g[i][0];
        }
        e.eng.process(c, &mut y[..n]);
        let [lo, hi] = &mut self.shelf[c];
        let dc = &mut self.dc[c];
        for i in 0..n {
            let m = hi.tick(lo.tick(dc.tick(y[i]))) * level;
            h[i] += g[i][1] * (m - h[i]);
        }
    }

    fn after_block(&mut self) {
        if self.pending && self.swap <= 0.0 {
            self.take_next();
        }
    }

    /// In the loop: `a` (and `b` in DUAL) at the host rate, in place.
    pub fn process(&mut self, a: &mut [f32], b: Option<&mut [f32]>) {
        let n = a.len().min(CH);
        let mut g = [[0.0f32; 2]; CH];
        let mut w = [0.0f32; CH];
        let mut h = [0.0f32; CH];
        h[..n].copy_from_slice(&a[..n]);
        self.model(0, &mut h[..n], &mut w[..n], &mut g);
        for i in 0..n {
            a[i] += w[i] * (h[i] - a[i]);
        }
        if let Some(b) = b.filter(|_| self.chans > 1) {
            let mut h2 = [0.0f32; CH];
            let mut w2 = [0.0f32; CH];
            h2[..n].copy_from_slice(&b[..n]);
            self.model(1, &mut h2[..n], &mut w2[..n], &mut g);
            for i in 0..n {
                b[i] += w[i] * (h2[i] - b[i]);
            }
        }
        // The old model played this whole block; the new one starts the
        // next from silence.
        self.after_block();
    }

    /// Before the amp: `x` at `factor` times the host rate, in place. The
    /// pedal (its dry and wet, so MIX blends in phase) runs at the host
    /// rate and comes back up; the bypass crossfades it with the
    /// oversampled signal as it was.
    pub fn process_os(&mut self, x: &mut [f32], factor: usize) {
        self.down.set_factor(factor);
        self.up.set_factor(factor);
        let f = self.down.factor();
        let n = (x.len() / f).min(CH);
        let mut h = [0.0f32; CH];
        self.down.down_block(&x[..n * f], &mut h[..n]);
        let mut g = [[0.0f32; 2]; CH];
        let mut w = [0.0f32; CH];
        self.model(0, &mut h[..n], &mut w[..n], &mut g);
        let mut u = [0.0f32; CH * 4];
        self.up.up_block(&h[..n], &mut u[..n * f]);
        for k in 0..n {
            let wk = w[k];
            for j in 0..f {
                let i = k * f + j;
                x[i] += wk * (u[i] - x[i]);
            }
        }
        self.after_block();
    }
}
