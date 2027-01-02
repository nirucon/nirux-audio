//! Synthetic test signals with a known long-term spectrum: noise shaped in
//! the frequency domain (random phases, a fixed seed), so a test can make
//! "a guitar that matches its target, plus mud at 250 Hz" and check the
//! proposal. Used by the tests and the CPU measurement; no recordings.
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::dsp::Noise;

/// Noise of `secs` seconds whose energy per 1/24 octave band follows
/// `db(f)` (0 dB per band at about -20 dBFS overall for a flat curve),
/// normalised to `rms_db` dBFS.
pub fn shaped(sr: f32, secs: f32, seed: u32, rms_db: f32, db: impl Fn(f32) -> f32) -> Vec<f32> {
    let want = (sr * secs) as usize;
    let n = want.next_power_of_two().max(1024);
    let mut nz = Noise::new(seed);
    let fft = Fft::new(n);
    let mut x: Vec<Complex> = (0..n).map(|_| Complex::new(nz.next(), 0.0)).collect();
    fft.forward(&mut x);
    let bin = sr / n as f32;
    for (j, c) in x.iter_mut().enumerate() {
        let jj = if j <= n / 2 { j } else { n - j };
        let f = jj as f32 * bin;
        // White noise has equal power per Hz; a 1/24 octave band is wider
        // in proportion to f, so 1/sqrt(f) makes it flat per band.
        let g = if f < 10.0 {
            0.0
        } else {
            10f32.powf(db(f) / 20.0) / f.sqrt()
        };
        *c = Complex::new(c.re * g, c.im * g);
    }
    fft.inverse(&mut x);
    let mut y: Vec<f32> = x[..want].iter().map(|c| c.re).collect();
    let rms = (y.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / y.len().max(1) as f64).sqrt();
    let g = if rms > 0.0 {
        10f64.powf(rms_db as f64 / 20.0) / rms
    } else {
        0.0
    };
    for v in &mut y {
        *v = (*v as f64 * g) as f32;
    }
    y
}

/// Pink noise (flat per band) at -20 dBFS.
pub fn pink(sr: f32, secs: f32, seed: u32) -> Vec<f32> {
    shaped(sr, secs, seed, -20.0, |_| 0.0)
}

/// A bell-shaped bump of `db` at `f` over `oct` octaves (half width), for
/// shaping test spectra.
pub fn bump(f: f32, centre: f32, db: f32, oct: f32) -> f32 {
    let d = (f / centre).log2() / oct;
    db * (-d * d * 2.0).exp()
}

/// A sine added to `x` at `db` dBFS peak.
pub fn add_sine(x: &mut [f32], sr: f32, f: f32, db: f32) {
    let a = 10f32.powf(db / 20.0);
    for (i, v) in x.iter_mut().enumerate() {
        *v += a * (std::f32::consts::TAU * f * i as f32 / sr).sin();
    }
}
