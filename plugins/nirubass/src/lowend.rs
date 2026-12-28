//! LOW END: so F#0 (23 Hz) still reads on headphones and small speakers.
//! The lows below about 90 Hz are followed by an envelope and translated
//! up into their second and third harmonics (level-independent, so the
//! bass is not distorted, only given overtones a small speaker can play),
//! band-limited to where those speakers work and mixed in. A high pass
//! (Low Cut, 24 dB per octave) takes away what nobody hears.
use niruaudio::dsp::{Biquad, Shape};

/// Two filters in a row.
#[inline]
pub fn two(b: &mut [Biquad; 2], x: f32) -> f32 {
    let y = b[0].tick(x);
    b[1].tick(y)
}

pub struct LowEnd {
    sr: f32,
    split: [Biquad; 2],
    env: f32,
    att: f32,
    rel: f32,
    band: [Biquad; 2],
    cut: [Biquad; 2],
    cut_hz: f32,
    amount: f32,
}

impl LowEnd {
    pub fn new(sr: f32) -> LowEnd {
        let mut s = LowEnd {
            sr,
            split: [Biquad::default(); 2],
            env: 0.0,
            att: 1.0 - (-1.0 / (0.002 * sr)).exp(),
            rel: 1.0 - (-1.0 / (0.25 * sr)).exp(),
            band: [Biquad::default(); 2],
            cut: [Biquad::default(); 2],
            cut_hz: 0.0,
            amount: 0.0,
        };
        s.split[0].design(Shape::LowPass, sr, 90.0, 0.707, 0.0);
        s.split[1].design(Shape::LowPass, sr, 90.0, 0.707, 0.0);
        s.band[0].design(Shape::HighPass, sr, 70.0, 0.707, 0.0);
        s.band[1].design(Shape::LowPass, sr, 420.0, 0.707, 0.0);
        s
    }

    pub fn reset(&mut self) {
        for b in self
            .split
            .iter_mut()
            .chain(&mut self.band)
            .chain(&mut self.cut)
        {
            b.reset();
        }
        self.env = 0.0;
    }

    /// `amount` 0..1, `cut_hz` 0 for no high pass.
    pub fn set(&mut self, amount: f32, cut_hz: f32) {
        self.amount = amount;
        if (cut_hz - self.cut_hz).abs() > 0.01 {
            self.cut_hz = cut_hz;
            if cut_hz > 0.0 {
                // Butterworth, fourth order.
                self.cut[0].design(Shape::HighPass, self.sr, cut_hz, 0.541, 0.0);
                self.cut[1].design(Shape::HighPass, self.sr, cut_hz, 1.307, 0.0);
            }
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let mut y = x;
        if self.amount > 0.0 {
            let lo = two(&mut self.split, x);
            let a = lo.abs();
            // A peak follower: the lows over it make a full-scale sine.
            self.env = if a > self.env {
                self.env + (a - self.env) * self.att
            } else {
                self.env * (1.0 - self.rel)
            };
            let u = (lo / (self.env + 1e-5)).clamp(-1.0, 1.0);
            // Chebyshev polynomials: T2 and T3 turn a sine of the
            // envelope's level into its 2nd and 3rd harmonic.
            let h = 0.75 * (2.0 * u * u - 1.0) + 0.55 * (4.0 * u * u * u - 3.0 * u);
            let gen = two(&mut self.band, h * self.env);
            y += gen * self.amount * 1.6;
        }
        if self.cut_hz > 0.0 {
            y = two(&mut self.cut, y);
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(sr: f32, hz: f32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * hz * i as f32 / sr).sin())
            .collect()
    }

    /// The level at `hz` over the second half (a long window, so 23 Hz
    /// and its harmonics are apart).
    fn level_at(x: &[f32], sr: f32, hz: f64) -> f32 {
        let n = 1 << 16;
        let p = crate::analysis::power_spectrum(x, x.len() / 2, x.len() / 2, n);
        let bin = sr as f64 / n as f64;
        let c = (hz / bin).round() as usize;
        let e: f32 = p[c - 2..=c + 2].iter().sum();
        10.0 * e.max(1e-30).log10()
    }

    #[test]
    fn f_sharp_0_gets_overtones_a_small_speaker_plays() {
        let sr = 48000.0;
        let x = tone(sr, 23.12, 96000, 0.5);
        let mut le = LowEnd::new(sr);
        le.set(1.0, 0.0);
        let y: Vec<f32> = x.iter().map(|v| le.tick(*v)).collect();
        let dry2 = level_at(&x, sr, 46.24);
        let wet2 = level_at(&y, sr, 46.24);
        let wet3 = level_at(&y, sr, 69.36);
        let wet4 = level_at(&y, sr, 92.48);
        eprintln!("dry2 {dry2} wet2 {wet2} wet3 {wet3} wet4 {wet4}");
        assert!(wet2 - dry2 > 40.0, "{dry2} {wet2}");
        // The overtones sit within 20 dB of the fundamental.
        let f = level_at(&y, sr, 23.12);
        assert!(f - wet3 < 20.0 && f - wet4 < 30.0, "{f} {wet3} {wet4}");
        // The same overtones at a tenth of the level (level-independent).
        let mut le = LowEnd::new(sr);
        le.set(1.0, 0.0);
        let q: Vec<f32> = tone(sr, 23.12, 96000, 0.05)
            .iter()
            .map(|v| le.tick(*v))
            .collect();
        let q3 = level_at(&q, sr, 69.36);
        assert!((wet3 - q3 - 20.0).abs() < 1.5, "{wet3} {q3}");
    }

    #[test]
    fn low_cut_takes_away_the_infrasound() {
        let sr = 48000.0;
        let mut le = LowEnd::new(sr);
        le.set(0.0, 40.0);
        let x = tone(sr, 15.0, 96000, 0.5);
        let y: Vec<f32> = x.iter().map(|v| le.tick(*v)).collect();
        assert!(level_at(&x, sr, 15.0) - level_at(&y, sr, 15.0) > 30.0);
        let x = tone(sr, 200.0, 48000, 0.5);
        let mut le = LowEnd::new(sr);
        le.set(0.0, 40.0);
        let y: Vec<f32> = x.iter().map(|v| le.tick(*v)).collect();
        assert!((level_at(&x, sr, 200.0) - level_at(&y, sr, 200.0)).abs() < 0.3);
    }
}
