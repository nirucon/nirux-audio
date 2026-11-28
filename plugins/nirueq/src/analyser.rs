//! The output spectrum for the display.
//!
//! The audio thread keeps the last few thousand output samples (mono) and,
//! twenty times a second, runs a Hann-windowed FFT over them. The power is
//! summed into log-spaced bins (so pink noise reads flat and a sine reads
//! at its level) and written to `Shared::scope` as dB. The editor smooths
//! the bins with meter ballistics (see `display.rs`).
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::shared::Shared;

/// Analyser bins from `LO_HZ` to `HI_HZ`.
pub const BINS: usize = 84;
pub const LO_HZ: f32 = 20.0;
pub const HI_HZ: f32 = 20000.0;
/// Scope slots: raw bins (audio thread), then a frame counter, then the
/// editor's own smoothed bins and bookkeeping.
pub const SCOPE_RAW: usize = 0;
pub const SCOPE_COUNT: usize = BINS;
pub const SCOPE_SMOOTH: usize = BINS + 1;
pub const SCOPE_TIME: usize = 2 * BINS + 1;
pub const SCOPE_SEEN: usize = 2 * BINS + 2;
pub const SCOPE_SEEN_AT: usize = 2 * BINS + 3;
pub const SCOPE_LEN: usize = 2 * BINS + 4;
pub const FLOOR_DB: f32 = -120.0;
const RATE_HZ: f32 = 20.0;

/// The centre frequency of bin `i`.
pub fn bin_freq(i: usize) -> f32 {
    LO_HZ * (HI_HZ / LO_HZ).powf((i as f32 + 0.5) / BINS as f32)
}

pub struct Analyser {
    n: usize,
    fft: Fft,
    win: Vec<f32>,
    ring: Vec<f32>,
    pos: usize,
    buf: Vec<Complex>,
    hop: usize,
    since: usize,
    peak: f32,
    /// Per bin: FFT index range [k0, k1) and the fractional centre index.
    edges: Vec<(usize, usize, f32)>,
    count: u32,
    norm: f32,
}

impl Analyser {
    pub fn new(sr: f32) -> Self {
        let n = if sr <= 50000.0 {
            4096
        } else if sr <= 100000.0 {
            8192
        } else {
            16384
        };
        let res = sr / n as f32;
        let edges = (0..BINS)
            .map(|i| {
                let f0 = LO_HZ * (HI_HZ / LO_HZ).powf(i as f32 / BINS as f32);
                let f1 = LO_HZ * (HI_HZ / LO_HZ).powf((i + 1) as f32 / BINS as f32);
                let k0 = (f0 / res).ceil() as usize;
                let k1 = ((f1 / res).ceil() as usize).min(n / 2);
                (k0.min(n / 2), k1, bin_freq(i) / res)
            })
            .collect();
        Analyser {
            n,
            fft: Fft::new(n),
            win: hann(n),
            ring: vec![0.0; n],
            pos: 0,
            buf: vec![Complex::ZERO; n],
            hop: (sr / RATE_HZ) as usize,
            since: 0,
            peak: 0.0,
            edges,
            count: 0,
            // A full-scale sine sums to (N/4)^2 * 1.5 over its Hann lobe.
            norm: 16.0 / (1.5 * (n as f32) * (n as f32)),
        }
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.since = 0;
        self.peak = 0.0;
    }

    pub fn feed(&mut self, l: &[f32], r: &[f32], shared: &Shared) {
        if shared.scope.len() < SCOPE_LEN {
            return;
        }
        let mask = self.n - 1;
        for (a, b) in l.iter().zip(r.iter()) {
            let x = (a + b) * 0.5;
            self.ring[self.pos] = x;
            self.pos = (self.pos + 1) & mask;
            self.peak = self.peak.max(x.abs());
        }
        self.since += l.len().min(r.len());
        if self.since >= self.hop {
            self.since = 0;
            self.analyse(shared);
        }
    }

    fn analyse(&mut self, shared: &Shared) {
        let scope = &shared.scope;
        if self.peak < 1e-7 {
            for i in 0..BINS {
                scope[SCOPE_RAW + i].set(FLOOR_DB);
            }
        } else {
            let mask = self.n - 1;
            for i in 0..self.n {
                let x = self.ring[(self.pos + i) & mask] * self.win[i];
                self.buf[i] = Complex::new(x, 0.0);
            }
            self.fft.forward(&mut self.buf);
            let half = self.n / 2;
            for (i, &(k0, k1, kc)) in self.edges.iter().enumerate() {
                let p = if k1 > k0 {
                    self.buf[k0..k1].iter().map(|c| c.norm_sqr()).sum::<f32>()
                } else {
                    // Narrower than one FFT bin: interpolate between bins.
                    let k = (kc.floor() as usize).min(half - 1);
                    let t = kc - k as f32;
                    let a = self.buf[k].norm_sqr();
                    let b = self.buf[k + 1].norm_sqr();
                    a + (b - a) * t
                };
                let db = 10.0 * (p * self.norm + 1e-14).log10();
                let db = if db.is_finite() { db } else { FLOOR_DB };
                scope[SCOPE_RAW + i].set(db.max(FLOOR_DB));
            }
        }
        self.peak = 0.0;
        self.count = self.count.wrapping_add(1) % 1_000_000;
        scope[SCOPE_COUNT].set(self.count as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::PARAMS;

    #[test]
    fn a_sine_shows_at_its_level_and_frequency() {
        for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
            let shared = Shared::with_extras(&PARAMS, 0, SCOPE_LEN);
            let mut a = Analyser::new(sr);
            let f = 1000.0;
            let x: Vec<f32> = (0..(sr as usize / 2))
                .map(|i| 0.5 * (2.0 * std::f32::consts::PI * f * i as f32 / sr).sin())
                .collect();
            a.feed(&x, &x, &shared);
            let bins: Vec<f32> = (0..BINS).map(|i| shared.scope[i].get()).collect();
            let (best, lvl) =
                bins.iter().enumerate().fold(
                    (0, f32::MIN),
                    |b, (i, v)| if *v > b.1 { (i, *v) } else { b },
                );
            assert!(
                (bin_freq(best) / f - 1.0).abs() < 0.1,
                "{sr}: peak at {}",
                bin_freq(best)
            );
            assert!((lvl + 6.02).abs() < 2.0, "{sr}: level {lvl}");
            assert!(bins[5] < lvl - 60.0, "{sr}: leakage {}", bins[5]);
            assert!(shared.scope[SCOPE_COUNT].get() > 0.0);
        }
    }
}
