//! Section 7, dither: TPDF noise of one LSB peak each way and rounding to
//! 24 or 16 bits, optionally with noise shaping (error feedback through a
//! fixed three-tap filter that moves the noise up, away from the ear's
//! most sensitive range: about -12 dB at low frequencies, +11 dB at the
//! top). Applied last. It stays quiet on digital silence (after a short
//! hold), so silence in still gives silence out.
use niruaudio::dsp::Noise;

/// Noise shaping filter (error feedback taps).
const SHAPE: [f64; 3] = [1.623, -0.982, 0.109];

pub struct Dither {
    noise: Noise,
    err: [[f64; 3]; 2],
    /// Samples since the input was last not silent.
    quiet: usize,
    hold: usize,
}

impl Dither {
    pub fn new(sr: f32) -> Self {
        Dither {
            noise: Noise::new(0x2545_f491),
            err: [[0.0; 3]; 2],
            quiet: usize::MAX / 2,
            hold: (sr * 0.5) as usize,
        }
    }

    pub fn reset(&mut self) {
        self.err = [[0.0; 3]; 2];
        self.quiet = usize::MAX / 2;
    }

    /// `bits` 0 for off.
    #[inline]
    pub fn tick(&mut self, bits: u32, shape: bool, l: f32, r: f32) -> (f32, f32) {
        if bits == 0 {
            return (l, r);
        }
        if l != 0.0 || r != 0.0 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(1);
        }
        if self.quiet > self.hold {
            self.err = [[0.0; 3]; 2];
            return (l, r);
        }
        let lsb = 1.0 / (1u64 << (bits - 1)) as f64;
        let mut out = [0.0f32; 2];
        for (c, x) in [l, r].into_iter().enumerate() {
            let e = &mut self.err[c];
            let mut v = x as f64;
            if shape {
                v -= SHAPE[0] * e[0] + SHAPE[1] * e[1] + SHAPE[2] * e[2];
            }
            let d = (self.noise.next() as f64 + self.noise.next() as f64) * 0.5 * lsb;
            let q = ((v + d) / lsb).round() * lsb;
            if shape {
                // The error, bounded so a clipped sample cannot run away.
                let err = (q - v).clamp(-4.0 * lsb, 4.0 * lsb);
                e[2] = e[1];
                e[1] = e[0];
                e[0] = err;
            }
            out[c] = q as f32;
        }
        (out[0], out[1])
    }
}
