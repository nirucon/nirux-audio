//! Restore an over-limited mix (0.15): a per clip repair for mixes that
//! came in already limited or clipped and cannot be rendered again.
//!
//! Two gentle steps, offline (the clip is read once, the file never
//! changes):
//!
//! 1. Declip: runs of three or more equal samples at the mix's highest
//!    level (a flat top: clipping, or a brickwall limiter's ceiling) are
//!    redrawn as a smooth curve through the samples around them (a cubic
//!    Hermite curve with the slopes on both sides), so the peak gets its
//!    round top back, at most 6 dB above the flat top.
//! 2. Peak expansion: the attack of each hit is lifted a little above
//!    the music's short-term level (up to about 4 dB at 100 %, on the
//!    mid, both channels alike so the image does not move), with a
//!    zero-phase smoothed gain, so it adds no distortion of its own.
//!
//! Both leave material that is not flat topped or squashed as it is: a
//! clean mix comes through declip untouched and loses nothing in step 2
//! but gains a little punch. The result can peak above full scale: the
//! chain's automatic input level and the limiter take care of that.

/// The shortest run of equal top samples taken for clipping.
pub const MIN_RUN: usize = 3;
/// The most a redrawn peak rises above the flat top (linear).
const MAX_RISE: f32 = 2.0;

/// Redraw the flat tops of one channel; `top` is the clip level (the
/// highest absolute sample of the mix). Returns the runs redrawn.
pub fn declip(x: &mut [f32], top: f32) -> usize {
    if top < 0.05 {
        return 0;
    }
    let thr = top * 0.9995;
    let n = x.len();
    let mut runs = 0;
    let mut i = 2;
    while i + 2 < n {
        if x[i].abs() < thr {
            i += 1;
            continue;
        }
        let sign = x[i].signum();
        let a = i;
        let mut b = i;
        // A flat top: samples at the top that are (nearly) the same value
        // (a smooth peak of a low note is not flat).
        let flat = top * 1e-5;
        while b < n && x[b].abs() >= thr && x[b].signum() == sign && (x[b] - x[a]).abs() <= flat {
            b += 1;
        }
        let len = b - a;
        if len >= MIN_RUN && a >= 2 && b + 1 < n {
            // Hermite from the sample before (a - 1) to the one after (b).
            let (p0, p1) = (x[a - 1], x[b]);
            let span = (b - a + 1) as f32;
            let m0 = (x[a - 1] - x[a - 2]) * span;
            let m1 = (x[b + 1] - x[b]) * span;
            for (k, v) in x[a..b].iter_mut().enumerate() {
                let t = (k + 1) as f32 / span;
                let (t2, t3) = (t * t, t * t * t);
                let h = (2.0 * t3 - 3.0 * t2 + 1.0) * p0
                    + (t3 - 2.0 * t2 + t) * m0
                    + (-2.0 * t3 + 3.0 * t2) * p1
                    + (t3 - t2) * m1;
                // Never below the flat top, never far above it.
                *v = sign * (h * sign).clamp(thr, top * MAX_RISE);
            }
            runs += 1;
        }
        i = b.max(i + 1);
    }
    runs
}

/// A one-pole forward then backward (zero phase).
fn smooth(x: &mut [f32], a: f32) {
    let mut y = x.first().copied().unwrap_or(0.0);
    for v in x.iter_mut() {
        y += a * (*v - y);
        *v = y;
    }
    let mut y = x.last().copied().unwrap_or(0.0);
    for v in x.iter_mut().rev() {
        y += a * (*v - y);
        *v = y;
    }
}

/// Lift the attacks a little above the short-term level (`amount` 0..1).
pub fn expand_peaks(l: &mut [f32], r: &mut [f32], rate: u32, amount: f32) {
    let n = l.len().min(r.len());
    if n == 0 || amount <= 0.0 {
        return;
    }
    let sr = rate.max(1) as f32;
    let fast_r = 1.0 - (-1.0 / (0.005 * sr)).exp();
    let slow_a = 1.0 - (-1.0 / (0.060 * sr)).exp();
    let mut fast = 0.0f32;
    let mut slow = 0.0f32;
    let mut g = vec![0.0f32; n];
    for i in 0..n {
        let m = 0.5 * (l[i] + r[i]);
        let p = m.abs();
        fast = if p > fast {
            p
        } else {
            fast + fast_r * (p - fast)
        };
        slow += slow_a * (m * m - slow);
        let rms = slow.max(1e-12).sqrt() * std::f32::consts::SQRT_2;
        // How far the peak rises over the level (dB); a squashed mix
        // has almost nothing, so its attacks get the most back.
        let over = 20.0 * (fast.max(1e-9) / rms.max(1e-9)).log10();
        g[i] = (amount * 4.0 * ((over - 1.0) / 6.0).clamp(0.0, 1.0)).max(0.0);
    }
    smooth(&mut g, 1.0 - (-1.0 / (0.002 * sr)).exp());
    for i in 0..n {
        let k = 10f32.powf(g[i] / 20.0);
        l[i] *= k;
        r[i] *= k;
    }
}

/// Both steps on a clip (`amount` 0 to 100; 0 changes nothing).
pub fn restore(l: &mut [f32], r: &mut [f32], rate: u32, amount: f32) -> usize {
    if amount <= 0.0 {
        return 0;
    }
    let top = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
    let runs = declip(l, top) + declip(r, top);
    expand_peaks(l, r, rate, (amount / 100.0).clamp(0.0, 1.0));
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(n: usize, f: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / 48000.0).sin())
            .collect()
    }

    #[test]
    fn declip_rounds_flat_tops_back_and_leaves_clean_audio_alone() {
        let clean = sine(4800, 100.0, 0.9);
        let mut c = clean.clone();
        assert_eq!(declip(&mut c, 0.9), 0);
        // A gentle sine peak spans a few samples near the top: untouched
        // within the threshold, or redrawn as itself.
        for (a, b) in c.iter().zip(&clean) {
            assert!((a - b).abs() < 1e-3);
        }
        // Clip a louder sine at 0.6: the tops go flat; declip brings them
        // back near the true sine.
        let loud = sine(4800, 100.0, 0.8);
        let mut x: Vec<f32> = loud.iter().map(|v| v.clamp(-0.6, 0.6)).collect();
        let err = |y: &[f32]| {
            y.iter()
                .zip(&loud)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
        };
        let before = err(&x);
        let runs = declip(&mut x, 0.6);
        assert!(runs >= 8, "{runs}");
        assert!(err(&x) < before * 0.25, "{} vs {before}", err(&x));
        assert!(x.iter().all(|v| v.abs() <= 1.2 + 1e-6));
    }

    #[test]
    fn restore_gives_a_squashed_mix_back_some_crest() {
        let n = 48000;
        // Decaying hits, then a brickwall limiter's flat tops.
        let mut l: Vec<f32> = (0..n)
            .map(|i| {
                let t = (i % 12000) as f32 / 48000.0;
                (std::f32::consts::TAU * 80.0 * t).sin() * (-t * 8.0).exp() * 2.0
            })
            .map(|v| v.clamp(-0.7, 0.7))
            .collect();
        let mut r = l.clone();
        let crest = |x: &[f32]| {
            let p = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
            20.0 * (p / rms).log10()
        };
        let before = crest(&l);
        let runs = restore(&mut l, &mut r, 48000, 80.0);
        assert!(runs > 0);
        assert!(crest(&l) > before + 1.0, "{} vs {before}", crest(&l));
        assert_eq!(l, r);
        // Zero is no change at all.
        let mut a = vec![0.3f32; 100];
        let mut b = a.clone();
        assert_eq!(restore(&mut a, &mut b, 48000, 0.0), 0);
        assert!(a.iter().all(|v| *v == 0.3));
    }
}
