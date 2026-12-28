//! DENOISE (1.10.0): a steady noise (hiss, an amp's or a preamp's floor,
//! a room's air) learned from a quiet part and taken out of a clip.
//!
//! The method is NIRUREPAIR's (power subtraction of a learned noise
//! profile per bin, floored at the reduction, the power smoothed over
//! frequency and time so the leftover noise does not twitter), made for
//! offline work: the frame is twice as long (4096 at 44.1 and 48 kHz,
//! 8192 at 88.2 and 96 kHz: about 12 Hz per bin), the gains are smoothed
//! in both directions of time (the plugin can only look back), and the
//! result is lined up with the input to the sample: Hann in and out at
//! 75 % overlap sum to a constant, so with no reduction the output is the
//! input (within float rounding), and nothing is delayed.
//!
//! The noise comes from the quietest stretch of the audio itself (found
//! here, shown in the dialog) or from a profile learned from a selection
//! (LEARN NOISE FROM SELECTION) and kept with the project, so every take
//! recorded through the same amp can use it. One gain per bin serves both
//! channels, so the stereo image does not wander.
use niruaudio::dsp::fft::{hann, Complex, Fft};
use serde::{Deserialize, Serialize};

/// The AMOUNT range and default (dB of reduction at most).
pub const AMOUNT_MIN: f32 = 6.0;
pub const AMOUNT_MAX: f32 = 30.0;
pub const AMOUNT_DEFAULT: f32 = 12.0;
/// The quietest stretch looked for (seconds).
pub const STRETCH_S: f64 = 0.5;
/// The noise estimate times this is taken away (power: 3 to 6 dB over
/// the mean, more for a deeper cut, so the noise's own peaks come down
/// to the floor too and do not leak through as twitter).
fn over(amount_db: f32) -> f32 {
    (1.5 + amount_db / 12.0).max(2.0)
}
/// A learned profile holds at most this much audio (seconds).
pub const LEARN_MAX_S: f64 = 30.0;

/// The frame length at `rate`: about 12 Hz per bin.
pub fn frame_len(rate: u32) -> usize {
    if rate <= 50_000 {
        4096
    } else if rate <= 100_000 {
        8192
    } else {
        16384
    }
}

/// A learned noise: its power density per bin (the power of a windowed
/// frame divided by the window's energy, so white noise of variance v
/// reads v in every bin), on the bins of `n` at `rate`. Kept with the
/// project (`Project::noise`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub rate: u32,
    pub n: u32,
    /// dB per bin, 0..=n/2 (rounded to 0.01 dB).
    pub db: Vec<f32>,
    /// The clip it was learned from, and how much audio (seconds).
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub secs: f32,
}

impl Profile {
    /// The power density at `hz` (linear in dB between bins).
    pub fn at(&self, hz: f64) -> f32 {
        if self.db.is_empty() || self.rate == 0 || self.n == 0 {
            return 0.0;
        }
        let pos = (hz * self.n as f64 / self.rate as f64).max(0.0);
        let i = (pos.floor() as usize).min(self.db.len() - 1);
        let j = (i + 1).min(self.db.len() - 1);
        let t = (pos - i as f64).clamp(0.0, 1.0) as f32;
        let db = self.db[i] + t * (self.db[j] - self.db[i]);
        10f32.powf(db / 10.0)
    }

    /// On the bins of `n` at `rate` (linear power density).
    pub fn bins(&self, rate: u32, n: usize) -> Vec<f32> {
        (0..=n / 2)
            .map(|k| self.at(k as f64 * rate as f64 / n as f64))
            .collect()
    }

    /// The noise level the profile stands for (dBFS, RMS).
    pub fn level_db(&self) -> f32 {
        if self.db.is_empty() {
            return -200.0;
        }
        // The variance is the mean density over the bins.
        let mean = self
            .db
            .iter()
            .map(|d| 10f64.powf(*d as f64 / 10.0))
            .sum::<f64>()
            / self.db.len() as f64;
        10.0 * mean.max(1e-30).log10() as f32
    }
}

/// DENOISE's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The most the noise is turned down (dB).
    pub amount_db: f32,
    /// 0..1: more smoothing over frequency and time (less twitter, softer
    /// attacks in the noise).
    pub smooth: f32,
    /// The noise to take away; None: the quietest stretch of the audio.
    #[serde(default)]
    pub profile: Option<Profile>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            amount_db: AMOUNT_DEFAULT,
            smooth: 0.5,
            profile: None,
        }
    }
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The quietest stretch (frames of the audio), when the noise was
    /// learned from it.
    pub stretch: Option<(u64, u64)>,
    /// The noise's level (dBFS, RMS).
    pub noise_db: f32,
    /// How much quieter the quietest stretch is afterwards (dB, positive).
    pub less_db: f32,
    /// The noise came from a learned profile.
    pub learned: bool,
}

/// The quietest stretch of `chans` (about `STRETCH_S`, frames), the parts
/// that are digitally silent left out (silence is no noise to learn).
pub fn quietest(chans: &[Vec<f32>], rate: u32) -> Option<(u64, u64)> {
    let n = chans.first().map(|c| c.len()).unwrap_or(0);
    if n == 0 || rate == 0 {
        return None;
    }
    // The energy of blocks of 10 ms, then the quietest run of them.
    let blk = (rate as usize / 100).max(1);
    let nb = n / blk;
    let want = ((STRETCH_S * rate as f64) as usize / blk).max(1);
    if nb <= want {
        return Some((0, n as u64));
    }
    let e: Vec<f64> = (0..nb)
        .map(|b| {
            chans
                .iter()
                .map(|c| {
                    c[b * blk..(b + 1) * blk]
                        .iter()
                        .map(|v| (*v as f64).powi(2))
                        .sum::<f64>()
                })
                .sum::<f64>()
        })
        .collect();
    // A block under -140 dBFS is silence.
    let silent = |v: f64| v < 1e-14 * (blk * chans.len()) as f64;
    let mut best: Option<(f64, usize)> = None;
    let mut sum = 0.0f64;
    let mut dead = 0usize;
    for b in 0..nb {
        sum += e[b];
        dead += silent(e[b]) as usize;
        if b >= want {
            sum -= e[b - want];
            dead -= silent(e[b - want]) as usize;
        }
        if b + 1 >= want && dead == 0 && best.is_none_or(|(s, _)| sum < s * (1.0 - 1e-12)) {
            best = Some((sum, b + 1 - want));
        }
    }
    let (_, a) = best?;
    Some(((a * blk) as u64, ((a + want) * blk) as u64))
}

/// The noise's power density per bin from frames `a..b` of `chans` (the
/// mean of every frame's power, averaged over the channels and over 5
/// bins).
pub fn learn(chans: &[Vec<f32>], rate: u32, a: u64, b: u64) -> Option<Vec<f32>> {
    let n = chans.first().map(|c| c.len()).unwrap_or(0) as u64;
    let (a, b) = (a.min(n) as usize, b.min(n) as usize);
    let fl = frame_len(rate);
    let hop = fl / 4;
    if b <= a || chans.is_empty() {
        return None;
    }
    let fft = Fft::new(fl);
    let win = hann(fl);
    let wsum2: f32 = win.iter().map(|w| w * w).sum();
    let bins = fl / 2 + 1;
    let mut acc = vec![0.0f64; bins];
    let mut frames = 0usize;
    let mut spec = vec![Complex::ZERO; fl];
    // Frames inside the stretch (one, zero padded, when it is shorter).
    let mut s = a;
    loop {
        for c in chans.iter().take(2) {
            for (i, z) in spec.iter_mut().enumerate() {
                let m = s + i;
                let v = if m < b { c[m] } else { 0.0 };
                *z = Complex::new(v * win[i], 0.0);
            }
            fft.forward(&mut spec);
            // A short stretch: its energy over the part of the window it
            // fills.
            let fill: f32 = win[..(b - s).min(fl)].iter().map(|w| w * w).sum();
            for (k, ac) in acc.iter_mut().enumerate() {
                *ac += (spec[k].norm_sqr() / fill.max(wsum2 * 1e-3)) as f64;
            }
            frames += 1;
        }
        if s + fl >= b {
            break;
        }
        s += hop;
    }
    let mean: Vec<f32> = acc.iter().map(|v| (*v / frames as f64) as f32).collect();
    Some(smooth_bins(&mean, 2))
}

/// The mean over 2 w + 1 bins (fewer at the edges).
fn smooth_bins(x: &[f32], w: usize) -> Vec<f32> {
    let n = x.len();
    (0..n)
        .map(|k| {
            let (lo, hi) = (k.saturating_sub(w), (k + w).min(n - 1));
            x[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32
        })
        .collect()
}

/// A profile from frames `a..b` (at most `LEARN_MAX_S`) of `chans`.
pub fn profile(chans: &[Vec<f32>], rate: u32, a: u64, b: u64, from: &str) -> Option<Profile> {
    let b = b.min(a + (LEARN_MAX_S * rate as f64) as u64);
    let p = learn(chans, rate, a, b)?;
    Some(Profile {
        rate,
        n: frame_len(rate) as u32,
        db: p
            .iter()
            .map(|v| (10.0 * v.max(1e-30).log10() * 100.0).round() / 100.0)
            .collect(),
        from: from.to_string(),
        secs: ((b - a) as f64 / rate as f64) as f32,
    })
}

/// DENOISE over `chans` (one or two channels of equal length) at `rate`.
/// Deterministic: the dialog and the render get the same result.
pub fn run(
    chans: &[Vec<f32>],
    rate: u32,
    s: &Settings,
    progress: &mut dyn FnMut(f32),
) -> (Vec<Vec<f32>>, Report) {
    let chans: Vec<&Vec<f32>> = chans.iter().take(2).collect();
    let n = chans.first().map(|c| c.len()).unwrap_or(0);
    let mut out: Vec<Vec<f32>> = chans.iter().map(|c| (*c).clone()).collect();
    let mut rep = Report::default();
    if n == 0 || rate == 0 {
        return (out, rep);
    }
    let owned: Vec<Vec<f32>> = chans.iter().map(|c| (*c).clone()).collect();
    let fl = frame_len(rate);
    let stretch = quietest(&owned, rate);
    let noise = match &s.profile {
        Some(p) if !p.db.is_empty() => {
            rep.learned = true;
            p.bins(rate, fl)
        }
        _ => match stretch.and_then(|(a, b)| learn(&owned, rate, a, b)) {
            Some(p) => {
                rep.stretch = stretch;
                p
            }
            None => return (out, rep),
        },
    };
    rep.noise_db = 10.0
        * (noise.iter().map(|v| *v as f64).sum::<f64>() / noise.len() as f64)
            .max(1e-30)
            .log10() as f32;
    process(&chans, fl, &noise, s, &mut out, progress);
    if let Some((a, b)) = stretch {
        let e = |c: &[Vec<f32>]| {
            c.iter()
                .map(|x| {
                    x[a as usize..b as usize]
                        .iter()
                        .map(|v| (*v as f64).powi(2))
                        .sum::<f64>()
                })
                .sum::<f64>()
        };
        let (before, after) = (e(&owned), e(&out));
        if before > 0.0 {
            rep.less_db = (10.0 * (before / after.max(1e-30)).log10()) as f32;
        }
    }
    (out, rep)
}

/// The spectral stage: frames of `fl` every `fl / 4`, one gain per bin
/// for both channels (two channels share one complex FFT, left in the
/// real part and right in the imaginary part; a real gain that is the
/// same for bin k and n - k keeps them apart).
fn process(
    chans: &[&Vec<f32>],
    fl: usize,
    noise: &[f32],
    s: &Settings,
    out: &mut [Vec<f32>],
    progress: &mut dyn FnMut(f32),
) {
    let n = chans[0].len();
    let stereo = chans.len() > 1;
    let hop = fl / 4;
    let bins = fl / 2 + 1;
    let fft = Fft::new(fl);
    let win = hann(fl);
    let wsum2: f32 = win.iter().map(|w| w * w).sum();
    let floor = 10f32.powf(-s.amount_db.max(0.0) / 20.0);
    let ov = over(s.amount_db);
    let sm = s.smooth.clamp(0.0, 1.0);
    // Over frequency: the power over 2 w + 1 bins.
    let wf = 1 + (2.0 * sm).round() as usize;
    // Over time: the gains over five frames (none at 0 %).
    let tri = [1.0f32, 2.0, 3.0, 2.0, 1.0];
    let kt: Vec<f32> = (0..5)
        .map(|d| (1.0 - sm) * (d == 2) as u8 as f32 + sm * tri[d] / 9.0)
        .collect();
    // The signal is padded with `fl` zeros on each side, so every sample
    // of it is covered by four whole frames.
    let frames = (n + 2 * fl) / hop + 1;
    let total = (frames - 1) * hop + fl;
    let pad = |c: &Vec<f32>, i: usize| -> f32 {
        if i >= fl && i - fl < n {
            c[i - fl]
        } else {
            0.0
        }
    };
    const R: usize = 8;
    let mut spec: Vec<Vec<Complex>> = vec![vec![Complex::ZERO; fl]; R];
    let mut pow: Vec<Vec<f32>> = vec![vec![0.0; bins]; R];
    let mut gain: Vec<Vec<f32>> = vec![vec![1.0; bins]; R];
    let mut tmp = vec![0.0f32; bins];
    let mut mask = vec![0.0f32; bins];
    let mut y: Vec<Vec<f32>> = vec![vec![0.0; total]; chans.len()];
    let clamp = |j: i64| j.clamp(0, frames as i64 - 1) as usize;
    let norm = 1.0 / 1.5;
    for f in 0..frames + 3 {
        if f < frames {
            // The frame's spectrum and its power (per channel).
            let z = &mut spec[f % R];
            for (i, v) in z.iter_mut().enumerate() {
                let m = f * hop + i;
                let l = pad(chans[0], m);
                let r = if stereo { pad(chans[1], m) } else { 0.0 };
                *v = Complex::new(l * win[i], r * win[i]);
            }
            fft.forward(z);
            for (k, t) in tmp.iter_mut().enumerate() {
                *t = if stereo {
                    (z[k].norm_sqr() + z[(fl - k) % fl].norm_sqr()) / 4.0
                } else {
                    z[k].norm_sqr()
                } / wsum2;
            }
            let p = smooth_bins(&tmp, wf);
            pow[f % R].copy_from_slice(&p);
        }
        // The gains of frame g from its power and its neighbours'.
        let g = f as i64 - 1;
        if g >= 0 && (g as usize) < frames {
            let (pa, pb, pc) = (clamp(g - 1) % R, g as usize % R, clamp(g + 1) % R);
            let gk = &mut gain[g as usize % R];
            for k in 0..bins {
                let p = (0.25 * pow[pa][k] + 0.5 * pow[pb][k] + 0.25 * pow[pc][k]).max(1e-30);
                gk[k] = (1.0 - ov * noise[k] / p).max(0.0).sqrt().max(floor);
            }
        }
        // Frame a: its gains smoothed over five frames, applied.
        let a = f as i64 - 3;
        if a >= 0 && (a as usize) < frames {
            mask.iter_mut().for_each(|m| *m = 0.0);
            for (d, w) in kt.iter().enumerate() {
                if *w == 0.0 {
                    continue;
                }
                let gj = &gain[clamp(a + d as i64 - 2) % R];
                for (m, gv) in mask.iter_mut().zip(gj.iter()) {
                    *m += w * gv;
                }
            }
            let a = a as usize;
            let z = &mut spec[a % R];
            for k in 0..bins {
                let gk = mask[k].max(floor);
                z[k] = Complex::new(z[k].re * gk, z[k].im * gk);
                if k > 0 && k < fl / 2 {
                    let j = fl - k;
                    z[j] = Complex::new(z[j].re * gk, z[j].im * gk);
                }
            }
            fft.inverse(z);
            let base = a * hop;
            for i in 0..fl {
                y[0][base + i] += z[i].re * win[i] * norm;
                if stereo {
                    y[1][base + i] += z[i].im * win[i] * norm;
                }
            }
            if a % 64 == 0 {
                progress(a as f32 / frames as f32);
            }
        }
    }
    for (o, yc) in out.iter_mut().zip(y.iter()) {
        o.copy_from_slice(&yc[fl..fl + n]);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A reproducible white noise in -1..1 (variance 1/3).
    pub(crate) fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed.max(1);
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn energy(x: &[f32]) -> f64 {
        x.iter().map(|v| (*v as f64).powi(2)).sum()
    }

    fn db(a: f64, b: f64) -> f32 {
        (10.0 * (a / b.max(1e-30)).log10()) as f32
    }

    /// A plucked guitar-like note: harmonics of `f` dying away, from `at`.
    pub(crate) fn pluck(x: &mut [f32], rate: u32, at: usize, f: f32, amp: f32, secs: f32) {
        let len = ((secs * rate as f32) as usize).min(x.len().saturating_sub(at));
        for i in 0..len {
            let t = i as f32 / rate as f32;
            // A 2 ms attack, then the decay.
            let env = (i as f32 / (0.002 * rate as f32)).min(1.0) * (-t * 3.0).exp();
            let mut v = 0.0;
            for h in 1..=8 {
                let hz = f * h as f32;
                if hz < 0.45 * rate as f32 {
                    v += (std::f32::consts::TAU * hz * t).sin() / h as f32 * (-t * h as f32).exp();
                }
            }
            x[at + i] += amp * env * v;
        }
    }

    /// Guitar notes from 1 s on (the first second is only noise) and the
    /// noise at `noise_amp` (white, uniform).
    fn take(rate: u32, secs: f32, noise_amp: f32, stereo: bool) -> (Vec<Vec<f32>>, Vec<Vec<f32>>) {
        let n = (secs * rate as f32) as usize;
        let mut clean = vec![0.0f32; n];
        let notes = [196.0, 247.0, 294.0, 392.0, 330.0, 220.0];
        let mut t = rate as usize;
        let mut k = 0;
        while t + rate as usize / 2 < n {
            pluck(&mut clean, rate, t, notes[k % notes.len()], 0.25, 0.6);
            t += rate as usize * 3 / 4;
            k += 1;
        }
        let cl: Vec<Vec<f32>> = if stereo {
            vec![clean.clone(), clean.iter().map(|v| 0.7 * v).collect()]
        } else {
            vec![clean]
        };
        let noisy = cl
            .iter()
            .enumerate()
            .map(|(c, x)| {
                x.iter()
                    .zip(noise(n, 11 + c as u32))
                    .map(|(a, b)| a + noise_amp * b)
                    .collect()
            })
            .collect();
        (cl, noisy)
    }

    #[test]
    fn with_no_reduction_the_output_is_the_input() {
        for rate in [44_100, 48_000, 96_000] {
            let (_, x) = take(rate, 3.0, 0.01, true);
            let s = Settings {
                amount_db: 0.0,
                ..Default::default()
            };
            let (y, _) = run(&x, rate, &s, &mut |_| {});
            for (a, b) in x.iter().zip(&y) {
                let worst = a
                    .iter()
                    .zip(b)
                    .map(|(p, q)| (p - q).abs())
                    .fold(0.0f32, f32::max);
                assert!(worst < 2e-6, "{rate}: off by {worst}");
            }
        }
    }

    #[test]
    fn the_quietest_stretch_is_found_and_skips_digital_silence() {
        let rate = 48_000;
        let (_, mut x) = take(rate, 6.0, 0.003, false);
        // A digitally silent start: not noise.
        x[0][..rate as usize / 2].iter_mut().for_each(|v| *v = 0.0);
        let (a, b) = quietest(&x, rate).expect("a stretch");
        assert!(a >= rate as u64 / 2, "{a}..{b}");
        assert_eq!(b - a, (STRETCH_S * rate as f64) as u64);
        // Only noise in it: its level is the noise's (0.003 uniform).
        let e = x[0][a as usize..b as usize]
            .iter()
            .map(|v| (*v as f64).powi(2))
            .sum::<f64>()
            / (b - a) as f64;
        let want = 0.003f64 * 0.003 / 3.0;
        assert!((10.0 * (e / want).log10()).abs() < 0.5, "{e} {want}");
    }

    /// The numbers the report quotes: noise floor down, music kept, at
    /// each rate, mono and stereo.
    #[test]
    fn the_noise_comes_down_and_the_music_stays() {
        for rate in [44_100u32, 48_000, 96_000] {
            for stereo in [false, true] {
                let (clean, x) = take(rate, 8.0, 0.01, stereo);
                let s = Settings::default();
                let (y, rep) = run(&x, rate, &s, &mut |_| {});
                let r = rate as usize;
                // The noise alone (the first second, edges left out).
                let gap = r / 10..r * 9 / 10;
                let (mut en_in, mut en_out) = (0.0, 0.0);
                for (a, b) in x.iter().zip(&y) {
                    en_in += energy(&a[gap.clone()]);
                    en_out += energy(&b[gap.clone()]);
                }
                let floor = db(en_in, en_out);
                // The music: the error against the clean guitar, before and
                // after (SNR), over the notes.
                let notes = r..x[0].len() - r / 2;
                let (mut sig, mut e_in, mut e_out, mut dot, mut yy) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for c in 0..x.len() {
                    for i in notes.clone() {
                        let (s0, xi, yi) = (clean[c][i] as f64, x[c][i] as f64, y[c][i] as f64);
                        sig += s0 * s0;
                        e_in += (xi - s0).powi(2);
                        e_out += (yi - s0).powi(2);
                        dot += s0 * yi;
                        yy += yi * yi;
                    }
                }
                let corr = dot / (sig * yy).sqrt();
                let (snr_in, snr_out) = (db(sig, e_in), db(sig, e_out));
                eprintln!(
                    "DENOISE {rate} Hz {}: noise floor -{floor:.1} dB (report {:.1}), SNR {snr_in:.1} -> {snr_out:.1} dB, correlation {corr:.5}",
                    if stereo { "stereo" } else { "mono" },
                    rep.less_db
                );
                assert!(
                    floor > 10.5,
                    "{rate}: the noise only came down {floor:.1} dB"
                );
                assert!(floor < 12.5, "{rate}: more than AMOUNT: {floor:.1} dB");
                assert!(
                    snr_out > snr_in + 5.0,
                    "{rate}: SNR {snr_in:.1} -> {snr_out:.1}"
                );
                assert!(corr > 0.995, "{rate}: correlation {corr}");
                assert!(rep
                    .stretch
                    .is_some_and(|(a, b)| b as usize <= r + r / 20 && a < b));
            }
        }
    }

    #[test]
    fn amount_sets_how_far_the_noise_goes_down() {
        let rate = 48_000;
        let (_, x) = take(rate, 4.0, 0.01, false);
        let r = rate as usize;
        for amount in [6.0f32, 12.0, 20.0, 30.0] {
            let s = Settings {
                amount_db: amount,
                ..Default::default()
            };
            let (y, _) = run(&x, rate, &s, &mut |_| {});
            // The noise alone, away from the first note.
            let gap = r / 10..r * 7 / 10;
            let d = db(energy(&x[0][gap.clone()]), energy(&y[0][gap]));
            eprintln!("DENOISE AMOUNT {amount} dB: noise down {d:.1} dB");
            assert!(d > amount - 1.5 && d < amount + 0.5, "{amount}: {d}");
        }
    }

    #[test]
    fn the_output_lines_up_with_the_input_to_the_sample() {
        let rate = 48_000;
        let n = 3 * rate as usize;
        // Clicks on a quiet noise floor: they must come out where they
        // went in, at full height.
        let mut x: Vec<f32> = noise(n, 5).iter().map(|v| 0.002 * v).collect();
        let at = [rate as usize + 123, 2 * rate as usize + 7];
        for a in at {
            for (i, v) in [0.2f32, 0.6, 0.9, 0.6, 0.2].iter().enumerate() {
                x[a + i] += v;
            }
        }
        let (y, _) = run(&[x.clone()], rate, &Settings::default(), &mut |_| {});
        for a in at {
            // The cross-correlation peaks at lag 0.
            let lag = (-20i64..=20)
                .max_by(|p, q| {
                    let c = |l: i64| -> f64 {
                        (a - 50..a + 50)
                            .map(|i| x[i] as f64 * y[0][(i as i64 + l) as usize] as f64)
                            .sum()
                    };
                    c(*p).total_cmp(&c(*q))
                })
                .unwrap();
            assert_eq!(lag, 0);
            assert!((y[0][a + 2] - x[a + 2]).abs() < 0.05, "{}", y[0][a + 2]);
        }
    }

    #[test]
    fn a_learned_profile_works_at_another_rate() {
        let (_, x) = take(48_000, 4.0, 0.01, false);
        let p = profile(&x, 48_000, 0, 48_000, "amp").expect("a profile");
        assert_eq!(p.db.len(), 4096 / 2 + 1);
        // White noise of 0.01 * uniform: variance 0.0001 / 3.
        let want = 10.0 * (0.0001f32 / 3.0).log10();
        assert!((p.level_db() - want).abs() < 0.5, "{} {want}", p.level_db());
        // The same noise at 96 kHz, cleaned with the 48 kHz profile.
        let (_, x96) = take(96_000, 4.0, 0.01, false);
        let s = Settings {
            profile: Some(p),
            ..Default::default()
        };
        let (y, rep) = run(&x96, 96_000, &s, &mut |_| {});
        assert!(rep.learned && rep.stretch.is_none());
        let gap = 9_600..86_400;
        let d = db(energy(&x96[0][gap.clone()]), energy(&y[0][gap]));
        assert!(d > 10.0, "{d}");
    }

    #[test]
    fn renders_are_deterministic() {
        let (_, x) = take(48_000, 3.0, 0.01, true);
        let s = Settings::default();
        let (a, _) = run(&x, 48_000, &s, &mut |_| {});
        let (b, _) = run(&x, 48_000, &s, &mut |_| {});
        assert_eq!(a, b);
    }
}
