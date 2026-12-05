//! Dither and quantisation to 16 or 24 bits (any of 8 to 24).
//!
//! Output values lie on the integer grid of the target word length:
//! multiples of `1 / 2^(bits - 1)`, clamped to the legal range
//! `-1 ..= 1 - LSB`, so writing them as integers is exact.
//!
//! * `Off`: plain rounding to the grid (no dither).
//! * `Tpdf`: triangular dither of one LSB peak each way (two LSB peak to
//!   peak), then rounding. The total error then has the variance
//!   LSB^2/6 (the dither) + LSB^2/12 (the rounding) = LSB^2/4, an RMS of
//!   LSB/2 (-96.3 dBFS at 16 bits, -144.5 at 24), and its mean and power
//!   do not depend on the signal.
//! * `Shaped`: the same TPDF dither inside an error feedback loop with
//!   the 9-tap F-weighted noise shaping filter of Wannamaker
//!   ("Psychoacoustically optimal noise shaping", JAES 1992; the taps
//!   SoX also uses), designed for 44.1 kHz and fine at 48 kHz: the noise
//!   falls 12 to 25 dB below TPDF from DC to 6 kHz, where the ear is most
//!   sensitive, and rises above it from about 14 kHz (+25 dB at 20 kHz).
//!   Its total power is 18.4 dB above TPDF (about -78 dBFS at 16 bits),
//!   nearly all of it above 15 kHz. The fed back error is bounded, so a
//!   clipped sample cannot make the loop run away.
//!
//! Silence stays silence: after `hold` samples (default 16384, about
//! 0.37 s at 44.1 kHz) of exact digital zero in both channels the
//! dither stops and the shaper's memory is cleared, until a sample is
//! not zero again. Copied in spirit from NIRUMASTER's dither
//! (plugins/nirumaster/src/dither.rs: TPDF of one LSB each way, the
//! silence hold, the bounded error), rewritten with an exact grid, the
//! clamp, a seed and the 9-tap shaper.
use niruaudio::dsp::Noise;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DitherKind {
    /// Rounding only.
    Off,
    /// Triangular dither, two LSB peak to peak.
    #[default]
    Tpdf,
    /// TPDF with F-weighted noise shaping.
    Shaped,
    /// Gentler curves (0.15): Wannamaker's 3-tap F-weighted filter (less
    /// noise up top), Lipshitz's 5-tap E-weighted filter (deeper in the
    /// midrange), and a first-order high-pass (the plainest).
    ShapedLight,
    ShapedE,
    ShapedFirst,
}

/// Wannamaker's 3-tap F-weighted filter.
pub const SHAPE_LIGHT: [f64; 3] = [1.623, -0.982, 0.109];
/// Lipshitz, Vanderkooy and Wannamaker's 5-tap E-weighted filter.
pub const SHAPE_E: [f64; 5] = [2.033, -2.165, 1.959, -1.590, 0.6149];
/// A first-order high-pass (the error fed back once).
pub const SHAPE_FIRST: [f64; 1] = [1.0];

impl DitherKind {
    /// The error feedback taps of a shaped kind (empty: not shaped).
    pub fn taps(self) -> &'static [f64] {
        match self {
            DitherKind::Shaped => &SHAPE,
            DitherKind::ShapedLight => &SHAPE_LIGHT,
            DitherKind::ShapedE => &SHAPE_E,
            DitherKind::ShapedFirst => &SHAPE_FIRST,
            _ => &[],
        }
    }

    /// The shaped kind of a curve (`params::DITHER_SHAPES`).
    pub fn shaped(curve: usize) -> Self {
        match curve {
            1 => DitherKind::ShapedLight,
            2 => DitherKind::ShapedE,
            3 => DitherKind::ShapedFirst,
            _ => DitherKind::Shaped,
        }
    }
}

/// Wannamaker's 9-tap F-weighted error feedback filter: the output noise
/// is the error filtered by `1 - sum(c_k z^-k)`.
pub const SHAPE: [f64; 9] = [
    2.412, -3.370, 3.937, -4.174, 3.353, -2.205, 1.281, -0.569, 0.0847,
];

/// The default silence hold in samples.
pub const HOLD: usize = 16384;

/// The streaming quantiser of one stereo pair.
#[derive(Clone)]
pub struct Dither {
    bits: u32,
    kind: DitherKind,
    lsb: f64,
    lo: f64,
    hi: f64,
    noise: Noise,
    /// The last errors per channel (a ring of 16, the newest at `pos`).
    err: [[f64; 16]; 2],
    pos: usize,
    quiet: usize,
    hold: usize,
}

impl Dither {
    /// `bits` is clamped to 8 ..= 24; `seed` picks the noise sequence.
    pub fn new(bits: u32, kind: DitherKind, seed: u32) -> Self {
        let bits = bits.clamp(8, 24);
        let lsb = 1.0 / (1u64 << (bits - 1)) as f64;
        Dither {
            bits,
            kind,
            lsb,
            lo: -1.0,
            hi: 1.0 - lsb,
            noise: Noise::new(seed ^ 0x9e37_79b9),
            err: [[0.0; 16]; 2],
            pos: 0,
            quiet: usize::MAX / 2,
            hold: HOLD,
        }
    }

    /// The word length in bits.
    pub fn bits(&self) -> u32 {
        self.bits
    }

    /// Change the word length (clamped to 8 ..= 24); realtime safe.
    pub fn set_bits(&mut self, bits: u32) {
        let bits = bits.clamp(8, 24);
        if bits != self.bits {
            self.bits = bits;
            self.lsb = 1.0 / (1u64 << (bits - 1)) as f64;
            self.hi = 1.0 - self.lsb;
            self.err = [[0.0; 16]; 2];
        }
    }

    pub fn kind(&self) -> DitherKind {
        self.kind
    }

    /// Change the kind; realtime safe (the shaper starts from zero).
    pub fn set_kind(&mut self, kind: DitherKind) {
        if kind != self.kind {
            self.kind = kind;
            self.err = [[0.0; 16]; 2];
        }
    }

    /// The size of one step of the grid.
    pub fn lsb(&self) -> f64 {
        self.lsb
    }

    /// Samples of digital silence after which the dither stops.
    pub fn set_hold(&mut self, samples: usize) {
        self.hold = samples;
    }

    /// Clear the shaper and start as after silence (the noise sequence
    /// goes on).
    pub fn reset(&mut self) {
        self.err = [[0.0; 16]; 2];
        self.quiet = usize::MAX / 2;
    }

    #[inline]
    fn tpdf(&mut self) -> f64 {
        (self.noise.next() as f64 + self.noise.next() as f64) * 0.5 * self.lsb
    }

    #[inline]
    fn round(&self, v: f64) -> f64 {
        ((v / self.lsb).round() * self.lsb).clamp(self.lo, self.hi)
    }

    /// Quantise one frame.
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        if l != 0.0 || r != 0.0 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(1);
        }
        if self.quiet > self.hold {
            if self.quiet == self.hold + 1 {
                self.err = [[0.0; 16]; 2];
            }
            return (0.0, 0.0);
        }
        let mut out = [0.0f32; 2];
        match self.kind {
            DitherKind::Off => {
                out = [self.round(l as f64) as f32, self.round(r as f64) as f32];
            }
            DitherKind::Tpdf => {
                for (c, x) in [l, r].into_iter().enumerate() {
                    let d = self.tpdf();
                    out[c] = self.round(x as f64 + d) as f32;
                }
            }
            DitherKind::Shaped
            | DitherKind::ShapedLight
            | DitherKind::ShapedE
            | DitherKind::ShapedFirst => {
                let taps = self.kind.taps();
                let pos = self.pos;
                self.pos = (pos + 15) % 16;
                let bound = 2.0 * self.lsb;
                for (c, x) in [l, r].into_iter().enumerate() {
                    let e = &self.err[c];
                    let mut fb = 0.0;
                    for (k, s) in taps.iter().enumerate() {
                        fb += s * e[(pos + k) % 16];
                    }
                    let v = x as f64 - fb;
                    let d = self.tpdf();
                    let q = self.round(v + d);
                    // The error, bounded so a clipped sample cannot run
                    // away (normal errors stay within 1.5 LSB).
                    self.err[c][self.pos] = (q - v).clamp(-bound, bound);
                    out[c] = q as f32;
                }
            }
        }
        (out[0], out[1])
    }
}

/// Quantise a stereo block in place (the shorter length counts) with a
/// fresh `Dither`.
pub fn quantize_block(l: &mut [f32], r: &mut [f32], bits: u32, kind: DitherKind, seed: u32) {
    let mut d = Dither::new(bits, kind, seed);
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        (*a, *b) = d.tick(*a, *b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::fft::{hann, Complex, Fft};
    use std::f64::consts::PI;

    fn n() -> usize {
        if cfg!(debug_assertions) {
            1 << 18
        } else {
            1 << 20
        }
    }

    fn on_grid(v: f32, bits: u32) -> bool {
        let s = v as f64 * (1u64 << (bits - 1)) as f64;
        s == s.round() && s >= -((1u64 << (bits - 1)) as f64) && s < (1u64 << (bits - 1)) as f64
    }

    /// Errors `out - in` of a channel through a `Dither`.
    fn errors(x: &[f32], bits: u32, kind: DitherKind) -> Vec<f64> {
        let mut d = Dither::new(bits, kind, 7);
        x.iter()
            .map(|&v| {
                let (q, _) = d.tick(v, v);
                assert!(on_grid(q, bits), "{q}");
                q as f64 - v as f64
            })
            .collect()
    }

    fn low_sine(n: usize, db: f64) -> Vec<f32> {
        let a = 10f64.powf(db / 20.0);
        (0..n)
            .map(|i| (a * (2.0 * PI * 997.0 * i as f64 / 44100.0).sin()) as f32)
            .collect()
    }

    #[test]
    fn tpdf_statistics() {
        let n = n();
        for bits in [16u32, 24] {
            let lsb = 1.0 / (1u64 << (bits - 1)) as f64;
            // A -110 dBFS sine (0.1 LSB at 16 bits) and a DC of 0.3 LSB.
            let s = low_sine(n, -110.0);
            let e = errors(&s, bits, DitherKind::Tpdf);
            let mean = e.iter().sum::<f64>() / n as f64;
            let var = e.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64;
            assert!(mean.abs() < 0.01 * lsb, "{bits}: mean {}", mean / lsb);
            assert!(
                (var / (lsb * lsb) - 0.25).abs() < 0.01,
                "{bits}: variance {} LSB^2",
                var / (lsb * lsb)
            );
            // The error is independent of the signal.
            let cross: f64 = e.iter().zip(&s).map(|(a, b)| a * *b as f64).sum();
            let ss: f64 = s.iter().map(|v| (*v as f64).powi(2)).sum();
            let corr = cross / (ss * e.iter().map(|v| v * v).sum::<f64>()).sqrt();
            assert!(corr.abs() < 4.0 / (n as f64).sqrt(), "{bits}: {corr}");
            let dc = vec![(0.3 * lsb) as f32; n];
            let e2 = errors(&dc, bits, DitherKind::Tpdf);
            let m2 = e2.iter().sum::<f64>() / n as f64;
            let v2 = e2.iter().map(|v| (v - m2).powi(2)).sum::<f64>() / n as f64;
            assert!(m2.abs() < 0.01 * lsb, "{bits}: DC mean {}", m2 / lsb);
            assert!(
                (v2 / (lsb * lsb) - 0.25).abs() < 0.01,
                "{bits}: {}",
                v2 / (lsb * lsb)
            );
        }
        // Without dither the -110 dBFS sine vanishes into zeros.
        let s = low_sine(1000, -110.0);
        let mut d = Dither::new(16, DitherKind::Off, 1);
        assert!(s.iter().all(|&v| d.tick(v, v) == (0.0, 0.0)));
    }

    /// Mean noise power (relative to LSB^2) in bands, from Welch averages.
    fn band_powers(e: &[f64], lsb: f64, bands: &[(f64, f64)]) -> Vec<f64> {
        let size = 4096;
        let fft = Fft::new(size);
        let w = hann(size);
        let mut psd = vec![0.0f64; size / 2];
        let mut frames = 0;
        let mut buf = vec![Complex::ZERO; size];
        for c in e.chunks_exact(size) {
            for i in 0..size {
                buf[i] = Complex::new((c[i] / lsb) as f32 * w[i], 0.0);
            }
            fft.forward(&mut buf);
            for k in 0..size / 2 {
                psd[k] += buf[k].norm_sqr() as f64;
            }
            frames += 1;
        }
        bands
            .iter()
            .map(|&(lo, hi)| {
                let (a, b) = (
                    (lo / 44100.0 * size as f64) as usize,
                    (hi / 44100.0 * size as f64) as usize,
                );
                psd[a..b].iter().sum::<f64>() / ((b - a) * frames) as f64
            })
            .collect()
    }

    #[test]
    fn shaping_moves_the_noise_up() {
        let n = n();
        let bits = 16;
        let lsb = 1.0 / 32768.0;
        let s = low_sine(n, -60.0);
        let flat = errors(&s, bits, DitherKind::Tpdf);
        let shaped = errors(&s, bits, DitherKind::Shaped);
        // The shaped error contains the shaped noise only (the signal
        // passes untouched), so compare the error spectra.
        let bands = [(50.0, 4000.0), (1000.0, 5000.0), (16000.0, 21000.0)];
        let f = band_powers(&flat, lsb, &bands);
        let g = band_powers(&shaped, lsb, &bands);
        let db: Vec<f64> = f
            .iter()
            .zip(&g)
            .map(|(a, b)| 10.0 * (b / a).log10())
            .collect();
        eprintln!(
            "shaped vs TPDF: below 4 kHz {:.1} dB, 1-5 kHz {:.1} dB, 16-21 kHz {:.1} dB",
            db[0], db[1], db[2]
        );
        assert!(db[0] < -10.0, "{db:?}");
        assert!(db[1] < -12.0, "{db:?}");
        assert!(db[2] > 15.0, "{db:?}");
        // Total power: the filter's noise gain (18.4 dB) and no more.
        let pf = flat.iter().map(|v| v * v).sum::<f64>();
        let ps = shaped.iter().map(|v| v * v).sum::<f64>();
        let total = 10.0 * (ps / pf).log10();
        eprintln!("shaped total noise {total:.1} dB above TPDF");
        assert!((total - 18.4).abs() < 0.5, "{total}");
        let mean = shaped.iter().sum::<f64>() / n as f64;
        assert!(mean.abs() < 0.01 * lsb, "{}", mean / lsb);
        // Bounded and stable even with a full scale square wave that
        // clips at the top of the grid.
        let mut d = Dither::new(16, DitherKind::Shaped, 3);
        for i in 0..100_000 {
            let v = if (i / 50) % 2 == 0 { 1.0 } else { -1.0 };
            let (q, _) = d.tick(v, v);
            assert!(on_grid(q, 16));
            assert!((q - v).abs() < 0.01, "{i}: {q}");
        }
    }

    #[test]
    fn silence_stays_silent_and_blocks_work() {
        let mut l: Vec<f32> = vec![0.0; 50_000];
        let mut r = l.clone();
        // A short sound, then silence.
        for i in 1000..2000 {
            l[i] = 0.25 * ((i as f32) * 0.05).sin();
            r[i] = -l[i];
        }
        for kind in [DitherKind::Off, DitherKind::Tpdf, DitherKind::Shaped] {
            let (mut a, mut b) = (l.clone(), r.clone());
            quantize_block(&mut a, &mut b, 16, kind, 11);
            // Silence before the sound and after the hold.
            assert!(a[..1000].iter().all(|&v| v == 0.0), "{kind:?}");
            assert!(a[2000 + HOLD..].iter().all(|&v| v == 0.0), "{kind:?}");
            assert!(b[2000 + HOLD..].iter().all(|&v| v == 0.0), "{kind:?}");
            assert!(a.iter().chain(&b).all(|&v| on_grid(v, 16)));
            if kind != DitherKind::Off {
                // Dither runs through the hold.
                assert!(a[2100..2000 + HOLD].iter().any(|&v| v != 0.0), "{kind:?}");
            }
            // The same seed gives the same result, another seed differs.
            let (mut c, mut d) = (l.clone(), r.clone());
            quantize_block(&mut c, &mut d, 16, kind, 11);
            assert_eq!(a, c);
            if kind != DitherKind::Off {
                let (mut c, mut d) = (l.clone(), r.clone());
                quantize_block(&mut c, &mut d, 16, kind, 12);
                assert_ne!(a, c);
            }
        }
        // 24 bits: the grid is exact in f32, full scale clamps.
        let mut d = Dither::new(24, DitherKind::Tpdf, 5);
        for i in 0..10_000 {
            let v = (i as f32 * 0.37).sin();
            let (q, _) = d.tick(v, 1.0);
            assert!(on_grid(q, 24) && (q - v).abs() < 4.0 / 8388608.0);
        }
        let (_, top) = d.tick(0.5, 1.0);
        assert_eq!(top, 1.0 - 1.0 / 8388608.0);
        // Switching word length and kind on the fly.
        d.set_bits(16);
        d.set_kind(DitherKind::Shaped);
        assert_eq!((d.bits(), d.kind()), (16, DitherKind::Shaped));
        for i in 0..1000 {
            let (q, _) = d.tick((i as f32 * 0.1).sin() * 0.5, 0.0);
            assert!(on_grid(q, 16));
        }
    }
}
