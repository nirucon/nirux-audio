//! The chain's filters (low cut, tone, de-esser detector, consonant band):
//! the kit's RBJ designs (the same curves), run as a direct form I section.
//! Its state is the signal itself, so the coefficients can move every
//! chunk while a knob glides without the small steps a transposed form
//! makes when its coefficients change. (A copy of NIRUTAPE's.)
use niruaudio::dsp::Shape;
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Default for Biquad {
    fn default() -> Self {
        Biquad {
            b: [1.0, 0.0, 0.0],
            a: [0.0, 0.0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }
}

impl Biquad {
    /// Design in place, keeping the state.
    pub fn design(&mut self, shape: Shape, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let sr = sr as f64;
        let f = (freq as f64).clamp(5.0, sr * 0.49);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let q = (q as f64).max(0.05);
        let alpha = s / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::LowPass => (
                (1.0 - c) / 2.0,
                1.0 - c,
                (1.0 - c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Shape::HighPass => (
                (1.0 + c) / 2.0,
                -(1.0 + c),
                (1.0 + c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Shape::Peak => (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            ),
            Shape::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - sq),
                    (a + 1.0) + (a - 1.0) * c + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - sq,
                )
            }
            Shape::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - sq),
                    (a + 1.0) - (a - 1.0) * c + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - sq,
                )
            }
        };
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }

    pub fn reset(&mut self) {
        self.x = [0.0; 2];
        self.y = [0.0; 2];
    }

    /// In f64: a direct form in f32 would amplify rounding in low, sharp
    /// sections (a 20 Hz cut at 192 kHz). Denormals are flushed by the
    /// kit's guard (FTZ covers double precision too).
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same curves as the kit's biquad.
    #[test]
    fn matches_the_kit_designs() {
        for (shape, f, q, g) in [
            (Shape::HighShelf, 3200.0, 0.6, 7.0),
            (Shape::Peak, 75.0, 1.3, 2.6),
            (Shape::HighPass, 24.0, 0.6, 0.0),
            (Shape::LowPass, 12000.0, 0.62, 0.0),
        ] {
            let mut a = Biquad::default();
            let mut b = niruaudio::dsp::Biquad::default();
            a.design(shape, 48000.0, f, q, g);
            b.design(shape, 48000.0, f, q, g);
            let mut n = niruaudio::dsp::Noise::new(3);
            for _ in 0..4800 {
                let x = n.next();
                let (ya, yb) = (a.tick(x), b.tick(x));
                // Only rounding differs (the kit runs in f32).
                assert!((ya - yb).abs() < 1e-3, "{shape:?}: {ya} {yb}");
            }
        }
    }
}
