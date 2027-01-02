//! The long-term spectrum LEARN measures: Hann-windowed FFT frames, half
//! overlapped, their power summed into 1/24 octave bands from 20 Hz to
//! 20 kHz and averaged over every frame with signal (silence and quiet
//! tails below `GATE_DB` do not count, in the average or in the time).
//!
//! Runs on the learn worker (or in tests and `api`), never on the audio
//! thread. Pure and deterministic: the same samples give the same bits.
use niruaudio::dsp::fft::{Complex, Fft};

/// Bands: `NB` centres `20 * 2^(k/24)` Hz, k = 0..240 (20 Hz to 20 kHz).
pub const NB: usize = 241;
pub const PER_OCT: f32 = 24.0;
pub const F0: f32 = 20.0;
/// Frames quieter than this (mean square, dBFS) are left out.
pub const GATE_DB: f32 = -65.0;
/// The floor of a band with nothing in it (dB).
pub const FLOOR: f32 = -200.0;

pub fn band_freq(k: usize) -> f32 {
    F0 * 2f32.powf(k as f32 / PER_OCT)
}

/// The band nearest `f`.
pub fn band_of(f: f32) -> usize {
    ((f.max(F0) / F0).log2() * PER_OCT)
        .round()
        .clamp(0.0, (NB - 1) as f32) as usize
}

/// The FFT size for a rate: about 5.9 Hz per bin.
pub fn fft_len(sr: f32) -> usize {
    if sr > 100_000.0 {
        32768
    } else if sr > 50_000.0 {
        16384
    } else {
        8192
    }
}

pub struct Analyzer {
    sr: f32,
    n: usize,
    fft: Fft,
    window: Vec<f32>,
    /// Samples waiting for a frame (at most `n`).
    pending: Vec<f32>,
    buf: Vec<Complex>,
    /// Per band: (first bin, weights of the bins from there).
    map: Vec<(usize, Vec<f32>)>,
    acc: Vec<f64>,
    frames: u64,
    /// Frames seen, with signal or not.
    seen: u64,
    /// The loudest frame (mean square).
    peak_ms: f64,
}

impl Analyzer {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(8000.0);
        let n = fft_len(sr);
        let window: Vec<f32> = (0..n)
            .map(|i| {
                let x = std::f64::consts::TAU * i as f64 / n as f64;
                (0.5 - 0.5 * x.cos()) as f32
            })
            .collect();
        // Power of a bin counts for the part of the bin inside a band.
        let bin_hz = sr / n as f32;
        let half = 2f32.powf(0.5 / PER_OCT);
        let map = (0..NB)
            .map(|k| {
                let fc = band_freq(k);
                let (lo, hi) = (fc / half, (fc * half).min(sr * 0.5));
                if lo >= hi {
                    return (0, Vec::new());
                }
                // Bin j covers [(j - 0.5) * bin_hz, (j + 0.5) * bin_hz].
                let j0 = ((lo / bin_hz) + 0.5).floor().max(1.0) as usize;
                let j1 = ((hi / bin_hz) + 0.5).floor() as usize;
                let w = (j0..=j1)
                    .map(|j| {
                        let (a, b) = ((j as f32 - 0.5) * bin_hz, (j as f32 + 0.5) * bin_hz);
                        ((hi.min(b) - lo.max(a)) / bin_hz).max(0.0)
                    })
                    .collect();
                (j0, w)
            })
            .collect();
        Analyzer {
            sr,
            n,
            fft: Fft::new(n),
            window,
            pending: Vec::with_capacity(n),
            buf: vec![Complex::ZERO; n],
            map,
            acc: vec![0.0; NB],
            frames: 0,
            seen: 0,
            peak_ms: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.acc.iter_mut().for_each(|a| *a = 0.0);
        self.frames = 0;
        self.seen = 0;
        self.peak_ms = 0.0;
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// Feed mono samples.
    pub fn push(&mut self, x: &[f32]) {
        let hop = self.n / 2;
        let mut x = x;
        while !x.is_empty() {
            let take = (self.n - self.pending.len()).min(x.len());
            self.pending.extend_from_slice(&x[..take]);
            x = &x[take..];
            if self.pending.len() == self.n {
                self.frame();
                self.pending.drain(..hop);
            }
        }
    }

    fn frame(&mut self) {
        self.seen += 1;
        let ms = self
            .pending
            .iter()
            .map(|v| (*v as f64).powi(2))
            .sum::<f64>()
            / self.n as f64;
        if ms < 10f64.powf(GATE_DB as f64 / 10.0) {
            return;
        }
        self.peak_ms = self.peak_ms.max(ms);
        for (i, b) in self.buf.iter_mut().enumerate() {
            *b = Complex::new(self.pending[i] * self.window[i], 0.0);
        }
        self.fft.forward(&mut self.buf);
        for (k, (j0, w)) in self.map.iter().enumerate() {
            let mut p = 0.0f64;
            for (d, wt) in w.iter().enumerate() {
                p += (*wt as f64) * self.buf[j0 + d].norm_sqr() as f64;
            }
            self.acc[k] += p;
        }
        self.frames += 1;
    }

    /// Seconds of signal analysed (frames with signal times the hop).
    pub fn seconds(&self) -> f32 {
        self.frames as f32 * (self.n / 2) as f32 / self.sr
    }

    /// Seconds heard, with or without signal.
    pub fn heard(&self) -> f32 {
        self.seen as f32 * (self.n / 2) as f32 / self.sr
    }

    /// The average band powers in dB (full scale sine about 0 dB in its
    /// band), `FLOOR` where there is nothing.
    pub fn spectrum(&self) -> [f32; NB] {
        let mut out = [FLOOR; NB];
        if self.frames == 0 {
            return out;
        }
        // Mean square from the positive bins (Parseval, a Hann window's
        // power gain 3/8): ms = 2 * sum |X|^2 / (n * 3n/8).
        let norm = 16.0 / (3.0 * self.frames as f64 * (self.n as f64).powi(2));
        for (o, a) in out.iter_mut().zip(&self.acc) {
            let p = a * norm;
            *o = if p > 1e-20 {
                (10.0 * p.log10()) as f32
            } else {
                FLOOR
            };
        }
        out
    }
}

/// Smooth a band spectrum over `half` bands either side (power average).
pub fn smooth(s: &[f32; NB], half: usize) -> [f32; NB] {
    let mut p = [0.0f64; NB];
    for (a, b) in p.iter_mut().zip(s) {
        *a = if *b <= FLOOR {
            0.0
        } else {
            10f64.powf(*b as f64 / 10.0)
        };
    }
    let mut out = [FLOOR; NB];
    for (k, o) in out.iter_mut().enumerate() {
        let (a, b) = (k.saturating_sub(half), (k + half).min(NB - 1));
        let m = p[a..=b].iter().sum::<f64>() / (b - a + 1) as f64;
        *o = if m > 1e-20 {
            (10.0 * m.log10()) as f32
        } else {
            FLOOR
        };
    }
    out
}

/// A spectrum from a whole mono signal (tests, `api`).
pub fn analyse(x: &[f32], sr: f32) -> ([f32; NB], f32) {
    let mut a = Analyzer::new(sr);
    a.push(x);
    (a.spectrum(), a.seconds())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;

    #[test]
    fn a_sine_lands_in_its_band_at_full_level() {
        let sr = 48000.0;
        let x: Vec<f32> = (0..sr as usize * 2)
            .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / sr).sin())
            .collect();
        let (s, secs) = analyse(&x, sr);
        let k = band_of(1000.0);
        let peak = (0..NB).max_by(|a, b| s[*a].total_cmp(&s[*b])).unwrap();
        assert!((peak as i32 - k as i32).abs() <= 1, "{peak} {k}");
        // The sine's power is split over a band or two; together ~ -3 dB
        // (a sine's mean square is 1/2).
        let p: f32 = (k - 2..=k + 2).map(|j| 10f32.powf(s[j] / 10.0)).sum();
        assert!((10.0 * p.log10() + 3.0).abs() < 1.0, "{}", 10.0 * p.log10());
        assert!(secs > 1.5);
    }

    #[test]
    fn pink_noise_is_flat_and_silence_does_not_count() {
        let sr = 48000.0;
        let mut x = testkit::pink(sr, 8.0, 3);
        let (s, secs) = analyse(&x, sr);
        let (lo, hi) = (band_of(40.0), band_of(16000.0));
        let sm = smooth(&s, 6);
        let mean = sm[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
        for (k, v) in sm.iter().enumerate().take(hi + 1).skip(lo) {
            assert!((v - mean).abs() < 2.0, "{} Hz: {v} vs {mean}", band_freq(k));
        }
        x.extend(std::iter::repeat_n(0.0, sr as usize * 4));
        let (s2, secs2) = analyse(&x, sr);
        assert!((secs2 - secs).abs() < 0.2, "{secs} {secs2}");
        assert!((s2[band_of(1000.0)] - s[band_of(1000.0)]).abs() < 0.5);
    }

    #[test]
    fn the_same_samples_give_the_same_bits() {
        let sr = 44100.0;
        let x = testkit::pink(sr, 3.0, 9);
        let a = analyse(&x, sr).0;
        let mut an = Analyzer::new(sr);
        for c in x.chunks(733) {
            an.push(c);
        }
        let b = an.spectrum();
        assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
    }
}
