//! The SYNTH layers: drum sounds made from oscillators and noise, so a
//! preset needs no samples and can be shared freely.
//!
//! - SUB: a sine thump that drops from 2.6 times its pitch to 50 Hz,
//!   under a kick.
//! - NOISE: a shaped noise burst over a low body tone, for a snare.
//! - TOM TONE: a sine and a triangle that drop a little to the tom's own
//!   pitch (the hit's detected pitch when it has one).
//! - CLICK: a beater or stick click, a few milliseconds long.
//! - BOOM: a long, low, cinematic hit with a slow drop and a rumble.
//!
//! A voice is a small state machine: `next` gives one sample (peak about
//! 1 at full level). Deterministic: the noise is seeded per voice.
use niruaudio::dsp::{Biquad, Noise, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SynthKind {
    Sub,
    Noise,
    TomTone,
    Click,
    Boom,
}

impl SynthKind {
    pub const ALL: [SynthKind; 5] = [
        SynthKind::Sub,
        SynthKind::Noise,
        SynthKind::TomTone,
        SynthKind::Click,
        SynthKind::Boom,
    ];

    /// The name shown on a pad ("SUB").
    pub fn name(self) -> &'static str {
        match self {
            SynthKind::Sub => "SUB",
            SynthKind::Noise => "NOISE",
            SynthKind::TomTone => "TOM TONE",
            SynthKind::Click => "CLICK",
            SynthKind::Boom => "BOOM",
        }
    }

    /// The pitch at 0 semitones (Hz).
    pub fn base_hz(self) -> f32 {
        match self {
            SynthKind::Sub => 50.0,
            SynthKind::Noise => 185.0,
            SynthKind::TomTone => 110.0,
            SynthKind::Click => 3200.0,
            SynthKind::Boom => 38.0,
        }
    }

    /// The natural length to -60 dB (ms), before DECAY.
    pub fn natural_ms(self) -> f32 {
        match self {
            SynthKind::Sub => 1100.0,
            SynthKind::Noise => 480.0,
            SynthKind::TomTone => 1500.0,
            SynthKind::Click => 18.0,
            SynthKind::Boom => 6000.0,
        }
    }

    /// Parse a name ("sub", "tom tone", "tom").
    pub fn parse(s: &str) -> Option<SynthKind> {
        let t: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        Some(match t.as_str() {
            "sub" => SynthKind::Sub,
            "noise" => SynthKind::Noise,
            "tom" | "tomtone" => SynthKind::TomTone,
            "click" => SynthKind::Click,
            "boom" => SynthKind::Boom,
            _ => return None,
        })
    }
}

/// One sounding synthetic hit.
#[derive(Clone, Debug)]
pub struct SynthVoice {
    kind: SynthKind,
    sr: f32,
    t: u32,
    phase: f32,
    phase2: f32,
    f_end: f32,
    f_drop: f32,
    drop_k: f32,
    att: u32,
    amp: f32,
    amp_k: f32,
    rumble: f32,
    rumble_k: f32,
    noise: Noise,
    bp: Biquad,
    lp: Biquad,
    done: bool,
}

/// A voice ends here (-66 dB under its start).
const END_AMP: f32 = 5e-4;

/// sin(2 pi p) for a phase `p` in 0..1: a parabola, refined (error under
/// 0.1 %, its harmonics some 60 dB down), far cheaper than `sin` for 40
/// voices at once.
#[inline]
pub fn sin_turn(p: f32) -> f32 {
    let x = p - (p + 0.5).floor();
    // x in -0.5..0.5: sin(2 pi x).
    let y = 8.0 * x - 16.0 * x * x.abs();
    0.225 * (y * y.abs() - y) + y
}

impl SynthVoice {
    /// A voice of `kind` at `pitch_hz` (the pitch its drop ends on), with
    /// `decay` scaling its length (1 natural).
    pub fn new(kind: SynthKind, sr: f32, pitch_hz: f32, decay: f32, seed: u32) -> SynthVoice {
        let sr = sr.max(8000.0);
        let f = pitch_hz.clamp(10.0, sr * 0.4);
        let d = decay.clamp(0.02, 4.0);
        let coef = |ms: f32| (-1.0 / (ms.max(0.05) * 0.001 * sr)).exp();
        // Amplitude time constant from the length to -60 dB.
        let tau = |ms60: f32| ms60 / 6.9;
        let (start_mul, drop_ms, att_ms) = match kind {
            SynthKind::Sub => (2.6, 12.0, 0.7),
            SynthKind::Noise => (1.6, 8.0, 0.3),
            SynthKind::TomTone => (1.25, 25.0, 0.5),
            SynthKind::Click => (1.0, 1.0, 0.1),
            SynthKind::Boom => (110.0 / 38.0, 90.0, 3.0),
        };
        let mut bp = Biquad::default();
        let mut lp = Biquad::default();
        match kind {
            SynthKind::Noise => {
                bp.design(Shape::HighPass, sr, 350.0, 0.7, 0.0);
                lp.design(Shape::LowPass, sr, 7500.0, 0.7, 0.0);
            }
            SynthKind::Click => {
                bp.design(Shape::HighPass, sr, 2500.0, 0.7, 0.0);
                lp.design(Shape::LowPass, sr, 12000.0, 0.7, 0.0);
            }
            SynthKind::Boom => {
                bp.design(Shape::LowPass, sr, 220.0, 0.7, 0.0);
                lp.design(Shape::LowPass, sr, 220.0, 0.7, 0.0);
            }
            _ => {}
        }
        SynthVoice {
            kind,
            sr,
            t: 0,
            phase: 0.0,
            phase2: 0.0,
            f_end: f,
            f_drop: f * (start_mul - 1.0),
            drop_k: coef(drop_ms),
            att: ((att_ms * 0.001 * sr) as u32).max(1),
            amp: 1.0,
            amp_k: coef(tau(kind.natural_ms() * d)),
            rumble: 0.35,
            rumble_k: coef(tau(2500.0 * d)),
            noise: Noise::new(seed.wrapping_mul(2_654_435_761).max(1)),
            bp,
            lp,
            done: false,
        }
    }

    pub fn kind(&self) -> SynthKind {
        self.kind
    }

    pub fn done(&self) -> bool {
        self.done
    }

    /// The next sample.
    #[inline]
    pub fn tick(&mut self) -> f32 {
        if self.done {
            return 0.0;
        }
        let f = self.f_end + self.f_drop;
        self.f_drop *= self.drop_k;
        let inc = f / self.sr;
        let a = if self.t < self.att {
            let x = self.t as f32 / self.att as f32;
            0.5 - 0.5 * (std::f32::consts::PI * x).cos()
        } else {
            self.amp *= self.amp_k;
            self.amp
        };
        self.t = self.t.saturating_add(1);
        let s = match self.kind {
            SynthKind::Sub => sin_turn(self.phase),
            SynthKind::Noise => {
                let n = self.lp.tick(self.bp.tick(self.noise.next()));
                1.6 * n + 0.35 * sin_turn(self.phase)
            }
            SynthKind::TomTone => {
                let tri = 1.0 - 4.0 * (self.phase - 0.5).abs();
                // The triangle starts at its zero crossing too.
                let tri = -tri;
                0.78 * sin_turn(self.phase) + 0.22 * tri
            }
            SynthKind::Click => {
                let n = self.lp.tick(self.bp.tick(self.noise.next()));
                0.55 * sin_turn(self.phase) + 0.9 * n
            }
            SynthKind::Boom => {
                self.rumble *= self.rumble_k;
                let n = self.lp.tick(self.bp.tick(self.noise.next()));
                sin_turn(self.phase) + 2.5 * self.rumble * n
            }
        };
        self.phase += inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.phase2 += inc * 2.0;
        if self.phase2 >= 1.0 {
            self.phase2 -= 1.0;
        }
        if self.t > self.att && self.amp < END_AMP {
            self.done = true;
        }
        s * a
    }

    /// The voice's own onset (samples, sub-sample), by the detector's rule
    /// (`detect::own_onset`), measured on a copy.
    pub fn onset(&self) -> f64 {
        let n = (0.03 * self.sr) as usize;
        let mut c = self.clone();
        let mut peak = 0.0f32;
        for _ in 0..n {
            peak = peak.max(c.tick().abs());
        }
        if peak <= 1e-9 {
            return 0.0;
        }
        let thr = crate::detect::ONSET_FRACTION * peak;
        let mut c = self.clone();
        let mut prev = 0.0f32;
        for i in 0..n {
            let v = c.tick().abs();
            if v >= thr {
                let f = if v > prev && prev < thr {
                    ((thr - prev) / (v - prev)) as f64
                } else {
                    1.0
                };
                return i as f64 - 1.0 + f;
            }
            prev = v;
        }
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layer_sounds_ends_and_stays_bounded() {
        for k in SynthKind::ALL {
            let mut v = SynthVoice::new(k, 48000.0, k.base_hz(), 1.0, 3);
            let mut peak = 0.0f32;
            let mut n = 0;
            while !v.done() && n < 48000 * 10 {
                let s = v.tick();
                assert!(s.is_finite());
                peak = peak.max(s.abs());
                n += 1;
            }
            assert!(v.done(), "{k:?} never ends");
            assert!(peak > 0.3 && peak < 2.5, "{k:?} peak {peak}");
        }
    }

    #[test]
    fn starts_without_a_step() {
        for k in SynthKind::ALL {
            let mut v = SynthVoice::new(k, 48000.0, k.base_hz(), 1.0, 9);
            assert!(v.tick().abs() < 0.05, "{k:?}");
        }
    }
}
