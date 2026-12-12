//! The channel FX slot: one effect per channel, chosen from NIRUDARK's
//! modules (shared through `niruaudio::engines::dark`) and three small ones
//! of its own (ring modulator, wavefolder; Decay is NIRUDARK's Rust with
//! only its bit and rate reduction). Amount and Color are the effect's two
//! controls, Mix goes from dry to the effect. Changing the effect
//! crossfades over 30 ms, so it never clicks.
//!
//! Every module of every channel exists from the start (no allocation on
//! the audio thread); an effect that is not chosen costs nothing.
use crate::params::*;
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::engines::dark::modules::{
    abyss::Abyss, grain::GrainCloud, metal::Metal, reverse::Reverse, rust::Rust,
    spectral::Spectral, voice::Voice, Ctl, Module,
};
use niruaudio::engines::dark::util::SUB;

/// A ring modulator with a sine carrier tuned to the channel's key.
pub struct Ring {
    sr: f32,
    ph: f64,
    hz: f32,
    target: f32,
    depth: f32,
}

impl Ring {
    pub fn new(sr: f32) -> Self {
        Ring {
            sr,
            ph: 0.0,
            hz: 110.0,
            target: 110.0,
            depth: 1.0,
        }
    }
}

/// Carrier ratios to the key (Color): an octave down to two up, with the
/// dark fifths and the tritone in between.
const RING_RATIOS: [f32; 7] = [0.5, 0.75, 1.0, 1.414, 1.5, 2.0, 4.0];

impl Module for Ring {
    fn set(&mut self, c: &Ctl) {
        // The key's frequency arrives in `c` (kHz).
        self.target = (c.c * 1000.0).clamp(8.0, 8000.0);
        let k = (c.b * (RING_RATIOS.len() - 1) as f32).round() as usize;
        self.hz = self.target * RING_RATIOS[k.min(RING_RATIOS.len() - 1)];
        self.depth = c.a;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let step = self.hz as f64 / self.sr as f64;
        for i in 0..l.len() {
            self.ph = (self.ph + step).fract();
            let m = (std::f64::consts::TAU * self.ph).sin() as f32;
            let g = 1.0 - self.depth + self.depth * m;
            l[i] *= g * 1.3;
            r[i] *= g * 1.3;
        }
    }
    fn reset(&mut self) {
        self.ph = 0.0;
    }
}

/// A wavefolder at twice the rate: Amount drives into the folds, Color
/// adds a bias (even harmonics, a harsher edge).
pub struct Fold {
    os: [Oversampler; 2],
    drive: f32,
    bias: f32,
}

impl Fold {
    pub fn new() -> Self {
        let mut os = [Oversampler::new(), Oversampler::new()];
        for o in os.iter_mut() {
            o.set_factor(2);
        }
        Fold {
            os,
            drive: 1.0,
            bias: 0.0,
        }
    }
}

impl Default for Fold {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn fold(x: f32) -> f32 {
    // A sine fold: smooth, never above 1.
    (x * std::f32::consts::FRAC_PI_2).sin()
}

impl Module for Fold {
    fn set(&mut self, c: &Ctl) {
        self.drive = 1.0 + 9.0 * c.a * c.a;
        self.bias = 0.6 * c.b;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (d, b) = (self.drive, self.bias);
        let dc = fold(b);
        let post = 0.7 / (1.0 + 0.15 * d);
        for (k, buf) in [l, r].into_iter().enumerate() {
            for x in buf.iter_mut() {
                *x = (self.os[k].process(*x * d + b, fold) - dc) * post;
            }
        }
    }
    fn reset(&mut self) {
        for o in self.os.iter_mut() {
            o.reset();
        }
    }
}

/// Crossfade length when the effect changes (seconds).
const FADE_S: f32 = 0.03;

pub struct FxSlot {
    sr: f32,
    mods: [Box<dyn Module>; FX_NAMES.len()],
    cur: usize,
    prev: usize,
    fade: u32,
    fade_len: u32,
    mix: f32,
    started: bool,
    wet_l: [f32; SUB],
    wet_r: [f32; SUB],
    old_l: [f32; SUB],
    old_r: [f32; SUB],
}

/// Placeholder for "Off" (never processed).
struct Off;
impl Module for Off {
    fn set(&mut self, _c: &Ctl) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32]) {}
    fn reset(&mut self) {}
}

impl FxSlot {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mods: [Box<dyn Module>; FX_NAMES.len()] = [
            Box::new(Off),
            Box::new(GrainCloud::new(sr, seed)),
            Box::new(Abyss::new(sr, seed ^ 0x51)),
            Box::new(Metal::new(sr)),
            Box::new(Voice::new(sr)),
            Box::new(Reverse::new(sr, seed ^ 0x77)),
            Box::new(Spectral::new_spread(sr, seed ^ 0x3d)),
            Box::new(Ring::new(sr)),
            Box::new(Fold::new()),
            Box::new(Rust::new(sr, seed ^ 0x19)),
        ];
        FxSlot {
            sr,
            mods,
            cur: FX_OFF,
            prev: FX_OFF,
            fade: 0,
            fade_len: (FADE_S * sr) as u32,
            mix: 0.0,
            started: false,
            wet_l: [0.0; SUB],
            wet_r: [0.0; SUB],
            old_l: [0.0; SUB],
            old_r: [0.0; SUB],
        }
    }

    pub fn reset(&mut self) {
        for m in self.mods.iter_mut() {
            m.reset();
        }
        self.fade = 0;
        self.started = false;
    }

    /// Nothing to do: off and not fading.
    pub fn off(&self) -> bool {
        self.cur == FX_OFF && self.fade == 0
    }

    /// The longest the chosen effect rings on (seconds).
    pub fn tail(&self) -> f32 {
        if self.cur == FX_OFF {
            0.0
        } else {
            self.mods[self.cur].tail().min(30.0)
        }
    }

    /// The four module controls for effect `fx` from Amount and Color.
    fn ctl(fx: usize, amount: f32, color: f32, key_hz: f32, dark: f32, len: usize) -> Ctl {
        let (a, b, c, d) = match fx {
            FX_GRAIN => (0.25 + 0.5 * color, 0.2 + 0.7 * amount, 0.45, 0.0),
            // An octave down, formants kept, Amount the second voice below,
            // Color the growl.
            FX_ABYSS => (3.0 / 9.0, 0.85, amount, color),
            FX_METAL => {
                // Tuned to the key: fold the key into the module's range.
                let mut f = key_hz;
                while f > 810.0 {
                    f *= 0.5;
                }
                while f < 30.0 {
                    f *= 2.0;
                }
                let root = ((f / 30.0).ln() / 27f32.ln()).clamp(0.0, 1.0);
                (root, 0.3 + 0.6 * amount, color, 0.35)
            }
            FX_VOICE => (color, 0.25, amount, 0.6),
            FX_REVERSE => (0.3 + 0.6 * amount, 0.8 * color, 0.7, 0.3),
            FX_SPECTRAL => (amount, color, 0.3, 0.4),
            FX_RING => (amount, color, key_hz * 0.001, 0.0),
            FX_FOLD => (amount, color, 0.0, 0.0),
            // Decay: Rust with no fuzz, bits from Amount, rate from Color.
            FX_DECAY => (0.0, 0.0, 0.15 + 0.85 * amount, 0.05 + 0.9 * color),
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        Ctl {
            a,
            b,
            c,
            d,
            dark,
            tempo: None,
            len,
        }
    }

    /// Run the slot over `l`, `r` in place. `key_hz` tunes Metal and the
    /// ring modulator (the channel's lowest key sounding, or the last).
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        fx: usize,
        amount: f32,
        color: f32,
        mix: f32,
        key_hz: f32,
        dark: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let fx = fx.min(FX_NAMES.len() - 1);
        // A new effect (once the last change has faded).
        if fx != self.cur && self.fade == 0 {
            self.prev = self.cur;
            self.cur = fx;
            self.mods[fx].reset();
            self.fade = self.fade_len.max(1);
        }
        if !self.started {
            self.mix = mix;
            self.started = true;
        }
        if self.cur == FX_OFF && self.fade == 0 {
            self.mix = mix;
            return;
        }
        let n = l.len().min(r.len());
        let k = 1.0 - (-(SUB as f32) / (0.02 * self.sr)).exp();
        let mut at = 0;
        while at < n {
            let len = (n - at).min(SUB);
            let m0 = self.mix;
            self.mix += (mix - self.mix) * k;
            let m1 = self.mix;
            let fade0 = self.fade;
            let cur = self.cur;
            let prev = self.prev;
            // The new effect.
            self.wet_l[..len].copy_from_slice(&l[at..at + len]);
            self.wet_r[..len].copy_from_slice(&r[at..at + len]);
            if cur != FX_OFF {
                let c = Self::ctl(cur, amount, color, key_hz, dark, len);
                self.mods[cur].set(&c);
                self.mods[cur].process(&mut self.wet_l[..len], &mut self.wet_r[..len]);
            }
            // The old one, while the crossfade runs.
            if fade0 > 0 {
                self.old_l[..len].copy_from_slice(&l[at..at + len]);
                self.old_r[..len].copy_from_slice(&r[at..at + len]);
                if prev != FX_OFF {
                    let c = Self::ctl(prev, amount, color, key_hz, dark, len);
                    self.mods[prev].set(&c);
                    self.mods[prev].process(&mut self.old_l[..len], &mut self.old_r[..len]);
                }
            }
            for i in 0..len {
                let t = (i + 1) as f32 / len as f32;
                let m = m0 + (m1 - m0) * t;
                let dry_l = l[at + i];
                let dry_r = r[at + i];
                let new_l = if cur == FX_OFF { dry_l } else { self.wet_l[i] };
                let new_r = if cur == FX_OFF { dry_r } else { self.wet_r[i] };
                let (mut wl, mut wr) = (new_l, new_r);
                if fade0 > 0 {
                    let left = fade0.saturating_sub(i as u32) as f32 / self.fade_len.max(1) as f32;
                    let left = left.clamp(0.0, 1.0);
                    let (ol, or) = if prev == FX_OFF {
                        (dry_l, dry_r)
                    } else {
                        (self.old_l[i], self.old_r[i])
                    };
                    wl = wl * (1.0 - left) + ol * left;
                    wr = wr * (1.0 - left) + or * left;
                }
                l[at + i] = dry_l + (wl - dry_l) * m;
                r[at + i] = dry_r + (wr - dry_r) * m;
            }
            self.fade = fade0.saturating_sub(len as u32);
            at += len;
        }
    }
}
