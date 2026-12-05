//! Offline processing of one track: the linear phase tone EQ, the level
//! solver (Auto input and Auto drive) and the whole chain with its delay
//! removed.
//!
//! Auto level works in two steps. The input is brought to the loudness
//! the chain is voiced for (`params::NOMINAL_LUFS`), so presets behave
//! the same on quiet and hot mixes. Then the drive into the soft clip and
//! the limiter is solved so the result lands on the target: the pre part
//! of the chain (everything before the drive) runs once, and only the
//! post part (drive, clip, limiter) runs for each level tried, with a
//! secant search that converges in three or four tries to within 0.05 LU.
use crate::blocks::{tone_design, ToneSettings};
use crate::chain::{Chain, Profile, Settings, TrackTone};
use crate::loudness::Meter;
use crate::params::NOMINAL_LUFS;
use niruaudio::dsp::db_to_gain;
use niruaudio::dsp::fft::{Complex, Fft};

/// Integrated loudness (LUFS) without true peak (fast).
pub fn integrated(l: &[f32], r: &[f32], sr: u32) -> f32 {
    let mut m = Meter::new(sr as f32, 2);
    m.set_true_peak(false);
    m.process(l, r);
    m.integrated()
}

/// The linear phase FIR of a tone setting (odd length, centred).
pub fn tone_fir(t: &ToneSettings, sr: f32) -> Vec<f32> {
    let n = if sr <= 50_000.0 {
        8192
    } else if sr <= 100_000.0 {
        16384
    } else {
        32768
    };
    let c = tone_design(t, sr);
    let fft = Fft::new(n);
    let mut spec = vec![Complex::ZERO; n];
    for (k, s) in spec.iter_mut().enumerate() {
        let kk = if k <= n / 2 { k } else { n - k };
        let f = (kk as f32 * sr / n as f32).max(1.0);
        let mut m2 = 1.0f64;
        for sec in c.iter() {
            m2 *= sec.mag2(sr, f);
        }
        *s = Complex::new(m2.sqrt() as f32, 0.0);
    }
    fft.inverse(&mut spec);
    // Centre it and window (Blackman-Harris) to length n - 1 (odd).
    let len = n - 1;
    let half = (len / 2) as isize;
    let mut h = vec![0.0f32; len];
    for (i, v) in h.iter_mut().enumerate() {
        let k = (i as isize - half).rem_euclid(n as isize) as usize;
        let x = i as f64 / (len - 1) as f64;
        let w = 0.35875 - 0.48829 * (std::f64::consts::TAU * x).cos()
            + 0.14128 * (2.0 * std::f64::consts::TAU * x).cos()
            - 0.01168 * (3.0 * std::f64::consts::TAU * x).cos();
        *v = (spec[k].re as f64 * w) as f32;
    }
    h
}

/// Convolve with an odd, centred FIR: the output has the input's length
/// and timing (the filter's delay is taken out). FFT overlap-add.
pub fn convolve_centred(x: &[f32], h: &[f32]) -> Vec<f32> {
    let m = h.len();
    let half = m / 2;
    let n = (2 * m).next_power_of_two();
    let step = n - m + 1;
    let fft = Fft::new(n);
    let mut hf = vec![Complex::ZERO; n];
    for (i, v) in h.iter().enumerate() {
        hf[i] = Complex::new(*v, 0.0);
    }
    fft.forward(&mut hf);
    let total = x.len() + m - 1;
    let mut out = vec![0.0f32; total];
    let mut buf = vec![Complex::ZERO; n];
    let mut pos = 0;
    while pos < x.len() {
        let end = (pos + step).min(x.len());
        buf.fill(Complex::ZERO);
        for (i, v) in x[pos..end].iter().enumerate() {
            buf[i] = Complex::new(*v, 0.0);
        }
        fft.forward(&mut buf);
        for (a, b) in buf.iter_mut().zip(hf.iter()) {
            *a = a.mul(*b);
        }
        fft.inverse(&mut buf);
        for i in 0..(end - pos + m - 1) {
            out[pos + i] += buf[i].re;
        }
        pos = end;
    }
    out.drain(..half);
    out.truncate(x.len());
    out
}

/// How a track's level is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// Solve input and drive for this loudness (LUFS).
    Auto { target: f32 },
    /// Auto input, and this total drive (dB) (an album level).
    Fixed { auto_in: f32, drive: f32 },
    /// Manual: the parameters' Input and Drive only.
    Manual,
}

/// What a render found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rendered {
    pub auto_in: f32,
    /// The total drive used (dB).
    pub drive: f32,
    /// The integrated loudness of the result.
    pub lufs: f32,
}

fn padded(x: &[f32], extra: usize) -> Vec<f32> {
    let mut v = Vec::with_capacity(x.len() + extra);
    v.extend_from_slice(x);
    v.resize(x.len() + extra, 0.0);
    v
}

/// The automatic input gain for a mix (dB): to the nominal loudness.
pub fn auto_input(l: &[f32], r: &[f32], sr: u32, trim_db: f32) -> f32 {
    let g = db_to_gain(trim_db);
    let (a, b): (Vec<f32>, Vec<f32>) = l.iter().zip(r).map(|(x, y)| (x * g, y * g)).unzip();
    let i = integrated(&a, &b, sr);
    if i < -70.0 {
        0.0
    } else {
        (NOMINAL_LUFS - i).clamp(-24.0, 30.0)
    }
}

/// The pre part of the chain over a whole track (with the latency's worth
/// of silence added at the end, so the tail comes out).
pub fn run_pre(s: &Settings, l: &[f32], r: &[f32], sr: u32) -> (Vec<f32>, Vec<f32>, Chain) {
    let mut c = Chain::new(sr as f32);
    let lat = c.latency();
    let (mut a, mut b) = if s.linear {
        let h = tone_fir(&s.tone, sr as f32);
        let (a, b) = std::thread::scope(|sc| {
            let ja = sc.spawn(|| convolve_centred(l, &h));
            let b = convolve_centred(r, &h);
            (ja.join().unwrap_or_default(), b)
        });
        c.external_eq = true;
        (padded(&a, lat), padded(&b, lat))
    } else {
        (padded(l, lat), padded(r, lat))
    };
    c.prepare(s);
    for (x, y) in a
        .chunks_mut(crate::chain::MAX_BLOCK)
        .zip(b.chunks_mut(crate::chain::MAX_BLOCK))
    {
        c.process_pre(s, x, y);
    }
    (a, b, c)
}

/// The post part (drive, clip, limiter) on a copy of the pre signal,
/// with the chain's delay taken out.
pub fn run_post(
    s: &Settings,
    pre: &(Vec<f32>, Vec<f32>),
    drive: f32,
    sr: u32,
) -> (Vec<f32>, Vec<f32>) {
    let mut c = Chain::new(sr as f32);
    let lat = c.latency();
    let mut s2 = *s;
    s2.drive_db = drive;
    c.prepare(&s2);
    let (mut a, mut b) = (pre.0.clone(), pre.1.clone());
    for (x, y) in a
        .chunks_mut(crate::chain::MAX_BLOCK)
        .zip(b.chunks_mut(crate::chain::MAX_BLOCK))
    {
        c.process_post(&s2, drive, x, y);
    }
    a.drain(..lat);
    b.drain(..lat);
    (a, b)
}

/// Find the drive (dB) that brings the pre signal to `target`.
pub fn solve_drive(s: &Settings, pre: &(Vec<f32>, Vec<f32>), target: f32, sr: u32) -> (f32, f32) {
    let base = integrated(&pre.0, &pre.1, sr);
    if base < -70.0 {
        return (0.0, base);
    }
    let mut d = (target - base).clamp(-24.0, 30.0);
    let mut prev: Option<(f32, f32)> = None;
    let mut best = (d, f32::NEG_INFINITY);
    for _ in 0..7 {
        let (a, b) = run_post(s, pre, d, sr);
        let got = integrated(&a, &b, sr);
        if (got - target).abs() < (best.1 - target).abs() {
            best = (d, got);
        }
        if (got - target).abs() < 0.05 {
            break;
        }
        let next = match prev {
            Some((pd, pg)) if (got - pg).abs() > 0.01 => {
                let slope = ((got - pg) / (d - pd)).clamp(0.05, 1.5);
                d + (target - got) / slope
            }
            // A limiter takes back part of each step: overshoot a little.
            _ => d + (target - got) * 1.3,
        };
        prev = Some((d, got));
        d = next.clamp(-24.0, 30.0);
    }
    best
}

/// Two channels.
type Stereo = (Vec<f32>, Vec<f32>);

/// One output of a track: the values (with its ceiling), the profile
/// and how its level is set.
#[derive(Clone, Copy, Debug)]
pub struct Job<'a> {
    pub values: &'a [f32],
    pub profile: Profile,
    pub level: Level,
}

/// The settings of a job and the part of them the pre chain depends on.
fn job_settings(j: &Job, tone: &TrackTone, l: &[f32], r: &[f32], sr: u32) -> (Settings, f32, bool) {
    let manual = j.values[crate::params::LEVEL_MODE] >= 0.5 || j.level == Level::Manual;
    let auto_in = match j.level {
        Level::Fixed { auto_in, .. } => auto_in,
        _ if manual => 0.0,
        _ => auto_input(l, r, sr, tone.trim_db),
    };
    (
        Settings::new(j.values, j.profile, tone, auto_in, 0.0),
        auto_in,
        manual,
    )
}

fn pre_key(s: &Settings) -> Settings {
    let mut k = *s;
    k.drive_db = 0.0;
    k.ceiling_db = 0.0;
    k.clip = 0.0;
    k.release_ms = 0.0;
    k.limiter = true;
    k.lim_character = 0;
    k.lookahead_ms = 0.0;
    k.target_lufs = 0.0;
    k
}

/// Render several outputs of one track: outputs whose pre chain is the
/// same (a digital and a tape master differ only after the drive) share
/// it, and the level solving and the post chain run in parallel.
pub fn render_jobs(
    jobs: &[Job],
    tone: &TrackTone,
    l: &[f32],
    r: &[f32],
    sr: u32,
) -> Vec<(Vec<f32>, Vec<f32>, Rendered)> {
    let setts: Vec<(Settings, f32, bool)> = jobs
        .iter()
        .map(|j| job_settings(j, tone, l, r, sr))
        .collect();
    let mut pres: Vec<(Settings, Stereo)> = Vec::new();
    for (s, _, _) in &setts {
        let k = pre_key(s);
        if !pres.iter().any(|(p, _)| *p == k) {
            let (a, b, _) = run_pre(s, l, r, sr);
            pres.push((k, (a, b)));
        }
    }
    std::thread::scope(|sc| {
        let hs: Vec<_> = jobs
            .iter()
            .zip(&setts)
            .map(|(j, (s, auto_in, manual))| {
                let pre = &pres.iter().find(|(p, _)| *p == pre_key(s)).expect("pre").1;
                sc.spawn(move || {
                    let drive = match j.level {
                        Level::Fixed { drive, .. } => drive,
                        Level::Auto { target } if !*manual => {
                            // Vinyl and tape masters are never driven past their cap.
                            let cap = match j.profile {
                                Profile::Master => f32::INFINITY,
                                Profile::Vinyl => crate::chain::VINYL_MAX_LUFS,
                                Profile::Tape => crate::chain::TAPE_MAX_LUFS,
                            };
                            let (d, _) = solve_drive(s, pre, target.min(cap), sr);
                            // Drive is an offset on top of Auto.
                            d + j.values[crate::params::DRIVE]
                        }
                        _ => s.drive_db,
                    };
                    let (a, b) = run_post(s, pre, drive, sr);
                    let lufs = integrated(&a, &b, sr);
                    (
                        a,
                        b,
                        Rendered {
                            auto_in: *auto_in,
                            drive,
                            lufs,
                        },
                    )
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("render thread"))
            .collect()
    })
}

/// Render one track through the whole chain.
pub fn render_track(
    values: &[f32],
    profile: Profile,
    tone: &TrackTone,
    l: &[f32],
    r: &[f32],
    sr: u32,
    level: Level,
) -> (Vec<f32>, Vec<f32>, Rendered) {
    let job = Job {
        values,
        profile,
        level,
    };
    render_jobs(&[job], tone, l, r, sr)
        .pop()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::*;

    #[test]
    fn fir_matches_the_minimum_phase_magnitude() {
        let t = ToneSettings {
            low_db: 3.0,
            high_db: -2.0,
            mid_db: 1.5,
            lowcut: 30.0,
            ..Default::default()
        };
        let sr = 48000.0;
        let h = tone_fir(&t, sr);
        for f in [60.0f32, 100.0, 1000.0, 5000.0, 15000.0] {
            let x: Vec<f32> = (0..48000)
                .map(|i| (std::f32::consts::TAU * f * i as f32 / sr).sin())
                .collect();
            let y = convolve_centred(&x, &h);
            let rms = |v: &[f32]| (v.iter().map(|a| a * a).sum::<f32>() / v.len() as f32).sqrt();
            let got = 20.0 * (rms(&y[12000..36000]) / rms(&x[12000..36000])).log10();
            let want = crate::blocks::tone_response_db(&t, sr, f);
            assert!((got - want).abs() < 0.15, "{f}: {got} vs {want}");
        }
        // Centred: an impulse stays in place.
        let mut x = vec![0.0f32; 20000];
        x[10000] = 1.0;
        let flat = tone_fir(&ToneSettings::default(), sr);
        let y = convolve_centred(&x, &flat);
        assert!((y[10000] - 1.0).abs() < 1e-3 && y[9999].abs() < 1e-3);
    }

    #[test]
    fn auto_level_hits_the_target_on_quiet_and_hot_mixes() {
        let sr = 48000;
        for (gain, target) in [(0.25f32, -14.0f32), (1.0, -10.0), (0.6, -18.0)] {
            let (mut l, mut r) = crate::presets::test_mix(sr as f32, 12.0);
            for v in l.iter_mut().chain(r.iter_mut()) {
                *v *= gain;
            }
            let mut v = defaults();
            v[LOUDNESS] = target;
            v[GLUE] = 40.0;
            v[WARMTH] = 30.0;
            let (a, b, info) = render_track(
                &v,
                Profile::Master,
                &TrackTone::default(),
                &l,
                &r,
                sr,
                Level::Auto { target },
            );
            assert_eq!(a.len(), l.len());
            let got = integrated(&a, &b, sr);
            assert!(
                (got - target).abs() < 0.2,
                "gain {gain}: {got} vs {target} ({info:?})"
            );
            let tp = crate::truepeak::true_peak_db(&a, &b);
            assert!(tp <= -1.0 + 0.05, "tp {tp}");
        }
    }

    #[test]
    fn linear_phase_render_lines_up_with_minimum_phase() {
        let sr = 48000;
        let (l, r) = crate::presets::test_mix(sr as f32, 4.0);
        let mut v = defaults();
        v[WEIGHT] = 30.0;
        v[LEVEL_MODE] = 1.0;
        let (a, _, _) = render_track(
            &v,
            Profile::Master,
            &TrackTone::default(),
            &l,
            &r,
            sr,
            Level::Manual,
        );
        v[EQ_PHASE] = 1.0;
        let (b, _, _) = render_track(
            &v,
            Profile::Master,
            &TrackTone::default(),
            &l,
            &r,
            sr,
            Level::Manual,
        );
        // The same length, about the same level, and no shift: the
        // correlation at lag 0 beats the neighbours.
        assert_eq!(a.len(), b.len());
        let corr =
            |lag: usize| -> f64 { (20000..150000).map(|i| (a[i] * b[i + lag]) as f64).sum() };
        assert!(corr(0) > corr(5) && corr(0) > 0.0);
    }
}
