//! NIRUTUNE tests: run with `cargo test -p nirutune --release`.
#![allow(clippy::needless_range_loop)]
use crate::capture::{self, Anchor, Ring, Take};
use crate::detect::Detector;
use crate::display;
use crate::notes;
use crate::psola::{Ctl, Psola};
use crate::scales;
use crate::session::{self, CAP_ARMED, CAP_IDLE};
use crate::*;
use niruaudio::dsp::Noise;
use niruaudio::gui::canvas::R;
use niruaudio::gui::Widget;
use niruaudio::plugin::{load_state, new_shared, save_state, Context, Transport};
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// Tests run one at a time (the cost test, the environment of the library).
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A private library folder for takes.
fn private_library() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // One folder, emptied at the start of each run.
        let dir = std::env::temp_dir().join("nirutune-tests");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("XDG_DATA_HOME", &dir);
        std::env::remove_var("NIRUTUNE_DEMO");
    });
}

const RATES: [f32; 5] = [44100.0, 48000.0, 88200.0, 96000.0, 192000.0];

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn with(pairs: &[(usize, f32)]) -> Vec<f32> {
    let mut v = defaults();
    for &(i, x) in pairs {
        v[i] = x;
    }
    v
}

fn sine(sr: f32, hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (TAU * hz * i as f32 / sr).sin())
        .collect()
}

/// A band-limited sawtooth (additive).
fn saw(sr: f32, hz: f32, amp: f32, n: usize) -> Vec<f32> {
    let k_max = ((sr * 0.45 / hz) as usize).clamp(1, 60);
    (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let mut s = 0.0;
            for k in 1..=k_max {
                s += (TAU * hz * k as f32 * t).sin() / k as f32;
            }
            amp * 0.6 * s
        })
        .collect()
}

/// A vowel ("ah"): a glottal-like pulse train through three formants.
fn vowel(sr: f32, hz: &dyn Fn(usize) -> f32, amp: f32, n: usize) -> Vec<f32> {
    let forms = [
        (700.0f32, 90.0f32, 1.0f32),
        (1150.0, 110.0, 0.6),
        (2600.0, 160.0, 0.25),
    ];
    let co: Vec<(f32, f32, f32)> = forms
        .iter()
        .map(|&(f, bw, g)| {
            let r = (-std::f32::consts::PI * bw / sr).exp();
            (2.0 * r * (TAU * f / sr).cos(), -r * r, g * (1.0 - r))
        })
        .collect();
    let mut z = [(0.0f32, 0.0f32); 3];
    let mut phase = 0.0f32;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        phase += hz(i) / sr;
        let mut x = 0.0;
        if phase >= 1.0 {
            phase -= 1.0;
            // A sub-sample placed pulse (two taps) to avoid jitter.
            x = 1.0;
        }
        let mut y = 0.0;
        for (j, &(a1, a2, g)) in co.iter().enumerate() {
            let (z1, z2) = z[j];
            let o = x + a1 * z1 + a2 * z2;
            z[j] = (o, z1);
            y += g * o;
        }
        out.push(y);
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    out.iter().map(|v| v * amp / peak).collect()
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut g = Noise::new(seed);
    (0..n).map(|_| amp * g.next()).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

/// The fundamental of `x` by normalised autocorrelation (independent of
/// the plugin's detector), parabolic interpolation.
fn pitch_of(x: &[f32], sr: f32, lo: f32, hi: f32) -> f32 {
    let tmin = (sr / hi).floor() as usize;
    let tmax = (sr / lo).ceil() as usize;
    let w = x.len() - tmax - 1;
    let e0: f32 = x[..w].iter().map(|v| v * v).sum();
    let mut r = vec![0.0f32; tmax + 2];
    for tau in tmin.saturating_sub(1).max(1)..=tmax + 1 {
        let (mut num, mut et) = (0.0f32, 0.0f32);
        for j in 0..w {
            num += x[j] * x[j + tau];
            et += x[j + tau] * x[j + tau];
        }
        r[tau] = num / (e0 * et).sqrt().max(1e-20);
    }
    let best = (tmin..=tmax).fold(tmin, |b, t| if r[t] > r[b] { t } else { b });
    // The shortest lag nearly as good (avoid octave-down picks).
    let mut pick = best;
    for t in tmin..best {
        if r[t] > r[best] * 0.97 && r[t] >= r[t - 1] && r[t] >= r[t + 1] {
            pick = t;
            break;
        }
    }
    let (a, b, c) = (r[pick - 1], r[pick], r[pick + 1]);
    let den = a - 2.0 * b + c;
    let off = if den.abs() > 1e-12 {
        (0.5 * (a - c) / den).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    sr / (pick as f32 + off)
}

struct Rig {
    shared: std::sync::Arc<niruaudio::shared::Shared>,
    p: NiruTune,
    sr: f32,
}

impl Rig {
    fn new(sr: f32, values: &[f32]) -> Rig {
        private_library();
        let shared = new_shared::<NiruTune>();
        shared.apply(values, "Test", false);
        let p = NiruTune::new(sr, 512, shared.clone());
        Rig { shared, p, sr }
    }

    fn block(&mut self, l: &mut [f32], r: &mut [f32], t: Transport) {
        let values = self.shared.snapshot();
        let ctx = Context {
            transport: t,
            shared: &self.shared,
            sample_rate: self.sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        self.p.process(&values, &ctx, l, r);
    }

    /// Mono in, mono out, blocks of 256, host playing without a position.
    fn run(&mut self, x: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(x.len());
        for c in x.chunks(256) {
            let mut l = c.to_vec();
            let mut r = c.to_vec();
            self.block(
                &mut l,
                &mut r,
                Transport {
                    playing: true,
                    ..Default::default()
                },
            );
            out.extend_from_slice(&l);
        }
        out
    }

    /// Play the host from `beat` at 120 bpm with input `x`.
    fn play(&mut self, x: &[f32], beat: f64) -> Vec<f32> {
        let mut out = Vec::with_capacity(x.len());
        let bps = 2.0 / self.sr as f64;
        let mut at = 0usize;
        for c in x.chunks(256) {
            let mut l = c.to_vec();
            let mut r = c.to_vec();
            self.block(
                &mut l,
                &mut r,
                Transport {
                    playing: true,
                    tempo: 120.0,
                    beats: Some(beat + at as f64 * bps),
                    offline: false,
                    ..Default::default()
                },
            );
            out.extend_from_slice(&l);
            at += c.len();
        }
        out
    }

    fn idle(&mut self, n: usize) {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        self.block(&mut l, &mut r, Transport::default());
    }
}

// ---------------------------------------------------------------------------
// Detection.

#[test]
fn detection_is_accurate_across_ranges_with_noise() {
    let _s = serial();
    let sr = 48000.0;
    let cases: [(usize, &[f32]); 5] = [
        (0, &[180.0, 330.0, 660.0, 1200.0]),
        (1, &[98.0, 147.0, 294.0, 587.0, 880.0]),
        (2, &[62.0, 87.0, 196.0, 392.0]),
        (3, &[82.4, 196.0, 659.0, 1318.0]),
        (4, &[41.2, 55.0, 110.0, 247.0]),
    ];
    let mut worst = 0.0f32;
    for (range, freqs) in cases {
        let (lo, hi) = range_hz(range);
        for &f in freqs {
            for kind in 0..3 {
                let n = (sr * 0.6) as usize;
                let mut x = match kind {
                    0 => sine(sr, f, 0.5, n),
                    1 => saw(sr, f, 0.5, n),
                    _ => vowel(sr, &|_| f, 0.5, n),
                };
                let nz = noise(n, 0.5 * 0.03, 11);
                for (a, b) in x.iter_mut().zip(&nz) {
                    *a += b;
                }
                let mut det = Detector::new(sr, lo, hi);
                let mut errs = Vec::new();
                let mut frames = 0;
                for (i, s) in x.iter().enumerate() {
                    if det.push(*s) && i > (sr * 0.15) as usize {
                        frames += 1;
                        if det.out.voiced {
                            errs.push(cents(det.out.hz(sr), f).abs());
                        }
                    }
                }
                errs.sort_by(|a, b| a.total_cmp(b));
                let voiced = errs.len() as f32 / frames as f32;
                assert!(
                    voiced > 0.95,
                    "range {range} {f} Hz kind {kind}: voiced {voiced}"
                );
                let med = errs[errs.len() / 2];
                let p95 = errs[errs.len() * 95 / 100];
                worst = worst.max(p95);
                assert!(
                    med < 3.0,
                    "range {range} {f} Hz kind {kind}: median {med} c"
                );
                assert!(p95 < 10.0, "range {range} {f} Hz kind {kind}: p95 {p95} c");
            }
        }
    }
    eprintln!("worst p95 detection error {worst:.2} cents");
}

#[test]
fn unvoiced_material_is_not_pitched() {
    let _s = serial();
    let sr = 48000.0;
    // White noise (breath), a hissed "s" (noise above 4 kHz), silence.
    let n = (sr * 0.8) as usize;
    let white = noise(n, 0.2, 3);
    let mut hiss = noise(n, 0.3, 5);
    let mut hp = niruaudio::dsp::Biquad::default();
    hp.design(niruaudio::dsp::Shape::HighPass, sr, 4500.0, 0.707, 0.0);
    for s in hiss.iter_mut() {
        *s = hp.tick(*s);
    }
    for (name, x) in [("white", white), ("hiss", hiss), ("silence", vec![0.0; n])] {
        let mut det = Detector::new(sr, 80.0, 1000.0);
        let (mut v, mut all) = (0, 0);
        for s in &x {
            if det.push(*s) {
                all += 1;
                v += det.out.voiced as usize;
            }
        }
        assert!(v * 50 < all, "{name}: {v} of {all} frames voiced");
    }
}

#[test]
fn unvoiced_material_passes_untouched() {
    let _s = serial();
    let sr = 48000.0;
    let x = noise((sr * 1.0) as usize, 0.25, 9);
    // Hard style, full amount: noise must come out as the delayed input.
    let mut rig = Rig::new(sr, &with(&[(STYLE, HARD as f32), (AMOUNT, 100.0)]));
    let y = rig.run(&x);
    let lat = rig.p.latency() as usize;
    let mut worst = 0.0f32;
    for i in lat..x.len() {
        worst = worst.max((y[i] - x[i - lat]).abs());
    }
    assert!(worst < 1e-5, "noise changed by {worst}");
}

// ---------------------------------------------------------------------------
// Correction.

/// The output pitch of a held tone through the plugin, measured in
/// windows (seconds from the start).
fn through(values: &[f32], x: &[f32], sr: f32) -> (Vec<f32>, usize) {
    let mut rig = Rig::new(sr, values);
    let y = rig.run(x);
    (y, rig.p.latency() as usize)
}

fn hz_at(y: &[f32], sr: f32, t0: f32, t1: f32, lat: usize) -> f32 {
    let a = (t0 * sr) as usize + lat;
    let b = ((t1 * sr) as usize + lat).min(y.len());
    pitch_of(&y[a..b], sr, 80.0, 1200.0)
}

#[test]
fn a_slightly_off_note_is_pulled_by_amount_within_speed() {
    let _s = serial();
    let sr = 48000.0;
    let f = 446.0; // A4 + 23.4 cents
    let x = vowel(sr, &|_| f, 0.5, (sr * 1.2) as usize);
    let base = [
        (STYLE, NATURAL as f32),
        (HUMANIZE, 0.0),
        (GLIDE, 0.0),
        (TOLERANCE, 0.0),
        (VIBRATO, 100.0),
        (SPEED, 50.0),
    ];
    let off = cents(f, 440.0);
    for amount in [100.0f32, 60.0, 0.0] {
        let mut v = base.to_vec();
        v.push((AMOUNT, amount));
        let (y, lat) = through(&with(&v), &x, sr);
        let end = cents(hz_at(&y, sr, 0.7, 1.1, lat), 440.0);
        let want = off * (1.0 - amount * 0.01);
        assert!(
            (end - want).abs() < 2.0,
            "amount {amount}: {end:.1} c, want {want:.1} c"
        );
        if amount == 100.0 {
            // Within the retune speed: after about four time constants
            // (plus the detector's start) most of the way there.
            let early = cents(hz_at(&y, sr, 0.25, 0.4, lat), 440.0);
            assert!(early.abs() < off * 0.2, "after 250 ms still {early:.1} c");
            let start = cents(hz_at(&y, sr, 0.03, 0.08, lat), 440.0);
            assert!(
                start > off * 0.4,
                "Natural starts near the sung pitch: {start:.1} c"
            );
        }
    }
}

#[test]
fn tolerance_leaves_near_notes_alone() {
    let _s = serial();
    let sr = 48000.0;
    let x = vowel(sr, &|_| 446.0, 0.5, (sr * 1.0) as usize);
    let v = with(&[(TOLERANCE, 30.0), (AMOUNT, 100.0), (HUMANIZE, 0.0)]);
    let (y, lat) = through(&v, &x, sr);
    let mut worst = 0.0f32;
    for i in lat..x.len() {
        worst = worst.max((y[i] - x[i - lat]).abs());
    }
    assert!(
        worst < 1e-4,
        "a note inside the tolerance changed by {worst}"
    );
    // Outside the tolerance it is corrected.
    let v = with(&[(TOLERANCE, 10.0), (AMOUNT, 100.0), (HUMANIZE, 0.0)]);
    let (y, lat) = through(&v, &x, sr);
    let end = cents(hz_at(&y, sr, 0.6, 0.95, lat), 440.0);
    assert!(end.abs() < 3.0, "outside the tolerance: {end:.1} c");
}

#[test]
fn hard_mode_snaps_instantly_and_steps() {
    let _s = serial();
    let sr = 48000.0;
    let n = (sr * 1.0) as usize;
    // 430 Hz (A4 - 40 c) for half a second, then 500 Hz (B4 + 21 c).
    let half = n / 2;
    let x = vowel(sr, &|i| if i < half { 430.0 } else { 500.0 }, 0.5, n);
    let v = with(&[(STYLE, HARD as f32), (AMOUNT, 100.0), (SCALE, 0.0)]);
    let (y, lat) = through(&v, &x, sr);
    let a = cents(hz_at(&y, sr, 0.05, 0.12, lat), 440.0);
    assert!(a.abs() < 3.0, "first note {a:.1} c from A4 at 50 ms");
    let b4 = scales::midi_to_hz(71.0);
    let b = cents(hz_at(&y, sr, 0.53, 0.6, lat), b4);
    assert!(
        b.abs() < 3.0,
        "second note {b:.1} c from B4 30 ms after the step"
    );
    // Natural at the same settings is still on its way at 50 ms.
    let v = with(&[(STYLE, NATURAL as f32), (AMOUNT, 100.0), (SPEED, 120.0)]);
    let (y, lat) = through(&v, &x, sr);
    let a = cents(hz_at(&y, sr, 0.05, 0.12, lat), 440.0);
    assert!(a < -10.0, "Natural at 50 ms is {a:.1} c (not snapped)");
}

#[test]
fn scale_snapping_and_humanize_and_vibrato() {
    let _s = serial();
    let sr = 48000.0;
    // A note between C#4 and D4 in C major snaps to D (C# is not in it).
    let f = scales::midi_to_hz(61.3);
    let x = vowel(sr, &|_| f, 0.5, (sr * 1.0) as usize);
    let v = with(&[
        (SCALE, 1.0),
        (KEY, 0.0),
        (STYLE, TIGHT as f32),
        (AMOUNT, 100.0),
        (HUMANIZE, 0.0),
    ]);
    let (y, lat) = through(&v, &x, sr);
    let got = scales::hz_to_midi(hz_at(&y, sr, 0.6, 0.95, lat));
    assert!((got - 62.0).abs() < 0.04, "C major snapped to {got:.2}");
    // Vibrato: 5.5 Hz, +-40 cents; kept at 100 %, flattened at 0 %.
    let center = 440.0;
    let vib = |i: usize| center * 2f32.powf(0.4 / 12.0 * (TAU * 5.5 * i as f32 / sr).sin());
    let x = vowel(sr, &vib, 0.5, (sr * 1.6) as usize);
    let depth = |vk: f32| {
        let v = with(&[
            (VIBRATO, vk),
            (AMOUNT, 100.0),
            (SPEED, 40.0),
            (HUMANIZE, 0.0),
        ]);
        let (y, lat) = through(&v, &x, sr);
        let mut d = Vec::new();
        let w = (0.03 * sr) as usize;
        let mut t = (0.6 * sr) as usize;
        while t + w + 1200 < x.len() - lat {
            d.push(cents(
                pitch_of(&y[t + lat..t + lat + w + 1200], sr, 200.0, 900.0),
                center,
            ));
            t += w / 2;
        }
        let max = d.iter().fold(f32::MIN, |m, v| m.max(*v));
        let min = d.iter().fold(f32::MAX, |m, v| m.min(*v));
        max - min
    };
    let kept = depth(100.0);
    let flat = depth(0.0);
    assert!(kept > 45.0, "vibrato kept: {kept:.1} c peak to peak");
    assert!(
        flat < kept * 0.4,
        "vibrato flattened: {flat:.1} c vs {kept:.1} c"
    );
}

// ---------------------------------------------------------------------------
// The shifter.

/// LPC spectral envelope peaks (formants) of `x` between 300 and 3500 Hz.
fn formants(x: &[f32], sr: f32) -> Vec<f32> {
    let n = x.len();
    let w: Vec<f64> = (0..n)
        .map(|i| {
            let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos();
            // Pre-emphasis.
            let pre = x[i] as f64 - if i > 0 { 0.9 * x[i - 1] as f64 } else { 0.0 };
            h * pre
        })
        .collect();
    let order = (sr / 1000.0) as usize + 4;
    let mut r = vec![0.0f64; order + 1];
    for k in 0..=order {
        r[k] = (0..n - k).map(|i| w[i] * w[i + k]).sum();
    }
    r[0] *= 1.0 + 1e-9;
    // Levinson-Durbin.
    let mut a = vec![0.0f64; order + 1];
    a[0] = 1.0;
    let mut e = r[0];
    for i in 1..=order {
        let mut acc = r[i];
        for j in 1..i {
            acc += a[j] * r[i - j];
        }
        let k = -acc / e;
        let prev = a.clone();
        for j in 1..i {
            a[j] = prev[j] + k * prev[i - j];
        }
        a[i] = k;
        e *= 1.0 - k * k;
    }
    let env = |f: f64| {
        let wv = std::f64::consts::TAU * f / sr as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (k, c) in a.iter().enumerate() {
            re += c * (wv * k as f64).cos();
            im -= c * (wv * k as f64).sin();
        }
        1.0 / (re * re + im * im)
    };
    let fs: Vec<f64> = (30..360).map(|k| k as f64 * 10.0).collect();
    let vals: Vec<f64> = fs.iter().map(|&f| env(f)).collect();
    let mut peaks = Vec::new();
    for k in 1..vals.len() - 1 {
        if vals[k] > vals[k - 1] && vals[k] >= vals[k + 1] {
            peaks.push(fs[k] as f32);
        }
    }
    peaks
}

fn shift_with_psola(x: &[f32], sr: f32, f0: f32, ratio: f32, formant: f32) -> Vec<f32> {
    let lat = latency_for(1, sr);
    let mut ps = Psola::new(lat, sr / 80.0, sr, false);
    ps.ctl = Ctl {
        voiced: true,
        period: sr / f0,
        ratio,
        formant,
        ..Ctl::default()
    };
    let mut y: Vec<f32> = x.iter().map(|&s| ps.process(s, s).0).collect();
    y.drain(..lat);
    y
}

#[test]
fn formants_stay_put_when_the_pitch_moves() {
    let _s = serial();
    let sr = 48000.0;
    let f0 = 140.0;
    let x = vowel(sr, &|_| f0, 0.5, (sr * 1.0) as usize);
    let seg = |v: &[f32]| v[(0.4 * sr) as usize..(0.4 * sr) as usize + 4096].to_vec();
    let fin = formants(&seg(&x), sr);
    let ratio = 2f32.powf(4.0 / 12.0);
    let y = shift_with_psola(&x, sr, f0, ratio, 1.0);
    let got_pitch = pitch_of(&seg(&y), sr, 80.0, 600.0);
    assert!(
        cents(got_pitch, f0 * ratio).abs() < 5.0,
        "shifted to {got_pitch} Hz"
    );
    let fout = formants(&seg(&y), sr);
    let near = |list: &[f32], f: f32| {
        list.iter().copied().fold(
            f32::MAX,
            |b, v| if (v - f).abs() < (b - f).abs() { v } else { b },
        )
    };
    let f1_in = near(&fin, 700.0);
    let f2_in = near(&fin, 1150.0);
    let f1 = near(&fout, f1_in);
    let f2 = near(&fout, f2_in);
    assert!(
        (f1 / f1_in - 1.0).abs() < 0.08,
        "F1 {f1_in} -> {f1} ({fout:?})"
    );
    assert!(
        (f2 / f2_in - 1.0).abs() < 0.08,
        "F2 {f2_in} -> {f2} ({fout:?})"
    );
    // A resampling shifter would have moved them by the ratio: the
    // measurement can tell (the resampled vowel's F1 sits near 880 Hz).
    let resampled: Vec<f32> = (0..x.len() * 3 / 4)
        .map(|i| x[((i as f32 * ratio) as usize).min(x.len() - 1)])
        .collect();
    let fr = formants(&seg(&resampled), sr);
    let f1r = near(&fr, f1_in * ratio);
    assert!((f1r / f1_in - ratio).abs() < 0.1, "resampled F1 {f1r}");
    // The Formant control moves them on purpose (+4 semitones).
    let z = shift_with_psola(&x, sr, f0, 1.0, ratio);
    let fz = formants(&seg(&z), sr);
    let f1z = near(&fz, f1_in * ratio);
    assert!(
        (f1z / f1_in / ratio - 1.0).abs() < 0.1,
        "formant shift: F1 {f1_in} -> {f1z}"
    );
    let pz = pitch_of(&seg(&z), sr, 80.0, 600.0);
    assert!(
        cents(pz, f0).abs() < 5.0,
        "formant shift kept the pitch: {pz}"
    );
}

#[test]
fn shifted_sustained_notes_are_smooth() {
    let _s = serial();
    // No warble on a long shifted note: the level of the output, measured
    // in 10 ms windows, stays within a dB or so.
    let sr = 48000.0;
    let x = vowel(sr, &|_| 196.0, 0.5, (sr * 1.5) as usize);
    for ratio in [
        2f32.powf(-1.0 / 12.0),
        2f32.powf(0.5 / 12.0),
        2f32.powf(3.0 / 12.0),
    ] {
        let y = shift_with_psola(&x, sr, 196.0, ratio, 1.0);
        let w = (0.02 * sr) as usize;
        let lv: Vec<f32> = y[(0.3 * sr) as usize..(1.3 * sr) as usize]
            .chunks(w)
            .map(rms)
            .collect();
        let hi = lv.iter().fold(0.0f32, |m, v| m.max(*v));
        let lo = lv.iter().fold(f32::MAX, |m, v| m.min(*v));
        let spread = 20.0 * (hi / lo).log10();
        assert!(spread < 1.5, "ratio {ratio}: level spread {spread:.2} dB");
    }
}

#[test]
fn reported_latency_equals_the_measured_delay() {
    let _s = serial();
    for sr in [44100.0, 48000.0, 96000.0] {
        for range in 0..RANGES.len() {
            let v = with(&[(RANGE, range as f32)]);
            let mut rig = Rig::new(sr, &v);
            let lat = rig.p.latency() as usize;
            assert_eq!(lat, latency_for(range, sr));
            let ms = lat as f32 * 1000.0 / sr;
            assert!(ms < 35.0, "range {range}: {ms} ms");
            // An impulse in noise-free silence comes out `lat` samples later.
            let mut x = vec![0.0f32; lat * 3 + 4096];
            x[1000] = 0.8;
            let y = rig.run(&x);
            let peak = (0..y.len()).fold(0, |b, i| if y[i].abs() > y[b].abs() { i } else { b });
            assert_eq!(peak, 1000 + lat, "range {range} at {sr}");
            assert!((y[peak] - 0.8).abs() < 1e-4);
        }
    }
    // And a pitched note at Amount 0 is the delayed input.
    let sr = 48000.0;
    let x = vowel(sr, &|_| 220.0, 0.5, 24000);
    let mut rig = Rig::new(sr, &with(&[(AMOUNT, 0.0)]));
    let y = rig.run(&x);
    let lat = rig.p.latency() as usize;
    for i in lat..x.len() {
        assert!((y[i] - x[i - lat]).abs() < 1e-4, "sample {i}");
    }
}

#[test]
fn changing_the_range_asks_for_a_restart() {
    let _s = serial();
    let rig = Rig::new(48000.0, &defaults());
    let mut v = defaults();
    assert!(!rig.p.needs_restart(&v));
    v[RANGE] = 4.0;
    assert!(rig.p.needs_restart(&v));
}

/// The index of the factory preset called `name`.
fn preset_at(name: &str) -> usize {
    FACTORY
        .iter()
        .position(|t| parse_preset(&PARAMS, t, true).name == name)
        .unwrap_or_else(|| panic!("{name}"))
}

#[test]
fn silence_in_gives_silence_out() {
    let _s = serial();
    for i in [
        preset_at("Natural Vocal"),
        preset_at("Hard Tune"),
        preset_at("Robot Doom"),
    ] {
        let p = parse_preset(&PARAMS, FACTORY[i], true);
        let mut rig = Rig::new(48000.0, &p.values);
        let y = rig.run(&vec![0.0; 48000]);
        assert!(y.iter().all(|v| *v == 0.0), "{}", p.name);
    }
}

#[test]
fn no_nan_or_runaway_at_extremes_and_all_rates() {
    let _s = serial();
    for sr in RATES {
        let n = (sr * 0.5) as usize;
        let mut signals: Vec<Vec<f32>> = vec![
            saw(sr, 110.0, 0.95, n),
            noise(n, 1.0, 4),
            vec![0.9; n],
            (0..n)
                .map(|i| if i % 4000 == 0 { 1.0 } else { 0.0 })
                .collect(),
            vowel(sr, &|i| 60.0 + 1500.0 * (i as f32 / n as f32), 0.9, n),
        ];
        signals.push(sine(sr, 3000.0, 1.0, n));
        let extremes = [
            with(&[
                (STYLE, HARD as f32),
                (FORMANT, 6.0),
                (RANGE, 4.0),
                (SPEED, 0.0),
            ]),
            with(&[
                (STYLE, TIGHT as f32),
                (FORMANT, -6.0),
                (RANGE, 0.0),
                (VIBRATO, 0.0),
            ]),
            with(&[
                (STYLE, NATURAL as f32),
                (HUMANIZE, 100.0),
                (RANGE, 3.0),
                (DETECT, 100.0),
                (OUTPUT, 12.0),
            ]),
            with(&[
                (SCALE, 11.0),
                (KEY, 11.0),
                (AUTO_KEY, 1.0),
                (RANGE, 2.0),
                (DETECT, 0.0),
                (MIX, 50.0),
            ]),
        ];
        for (e, v) in extremes.iter().enumerate() {
            let mut rig = Rig::new(sr, v);
            for (k, x) in signals.iter().enumerate() {
                let y = rig.run(x);
                let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(
                    y.iter().all(|v| v.is_finite()),
                    "NaN at {sr} set {e} signal {k}"
                );
                assert!(peak < 6.0, "runaway {peak} at {sr} set {e} signal {k}");
            }
        }
    }
}

#[test]
fn the_key_is_heard() {
    let _s = serial();
    let sr = 48000.0;
    // A melody in A minor (A C D E G A E C ...), each note 300 ms.
    let melody = [
        57.0f32, 60.0, 62.0, 64.0, 67.0, 69.0, 64.0, 60.0, 59.0, 57.0, 64.0, 57.0,
    ];
    let len = (0.3 * sr) as usize;
    let x = vowel(
        sr,
        &|i| scales::midi_to_hz(melody[(i / len) % melody.len()]),
        0.5,
        len * melody.len() * 2,
    );
    let mut rig = Rig::new(sr, &with(&[(SCALE, 2.0), (AUTO_KEY, 1.0)]));
    rig.run(&x);
    assert_eq!(
        rig.p.engine.key_est, 9,
        "A minor heard as {}",
        rig.p.engine.key_est
    );
    assert!(
        rig.p.engine.key_conf > 0.25,
        "confidence {}",
        rig.p.engine.key_conf
    );
    // The same notes against a major scale: C major.
    let mut rig = Rig::new(sr, &with(&[(SCALE, 1.0), (AUTO_KEY, 1.0)]));
    rig.run(&x);
    assert_eq!(
        rig.p.engine.key_est, 0,
        "C major heard as {}",
        rig.p.engine.key_est
    );
}

#[test]
fn scales_and_names() {
    assert_eq!(scales::nearest(61.4, scales::mask(0, 1)), 62.0);
    assert_eq!(scales::nearest(61.6, scales::mask(0, 0)), 62.0);
    assert_eq!(scales::nearest(66.2, scales::mask(9, 11)), 67.0);
    assert_eq!(scales::note_name(57.0), "A3");
    assert_eq!(scales::note_name(60.0), "C4");
    assert_eq!(scales::NAMES.len(), 13);
    for s in 0..scales::NAMES.len() {
        assert_eq!(scales::mask(0, s) & 1, 1, "scale {s} holds its tonic");
    }
}

// ---------------------------------------------------------------------------
// Edit mode.

const MELODY: [(f32, f32, f32); 4] = [
    // (MIDI, seconds, cents off)
    (57.0, 0.45, 20.0),
    (60.0, 0.45, -25.0),
    (64.0, 0.45, 10.0),
    (62.0, 0.6, 0.0),
];

/// The melody with 100 ms gaps between notes and 0.3 s before and after.
fn melody(sr: f32) -> (Vec<f32>, Vec<(f32, f32)>) {
    let mut x = vec![0.0f32; (0.3 * sr) as usize];
    let mut spans = Vec::new();
    for &(m, d, off) in &MELODY {
        let start = x.len() as f32 / sr;
        let n = (d * sr) as usize;
        let hz = scales::midi_to_hz(m + off * 0.01);
        let v = vowel(sr, &|_| hz, 0.4, n);
        for (i, s) in v.iter().enumerate() {
            let t = i as f32 / sr;
            let env = (t / 0.01).min(1.0) * ((d - t) / 0.01).clamp(0.0, 1.0);
            x.push(s * env);
        }
        spans.push((start, start + d));
        x.extend(std::iter::repeat_n(0.0, (0.1 * sr) as usize));
    }
    x.extend(std::iter::repeat_n(0.0, (0.3 * sr) as usize));
    (x, spans)
}

fn wait(rig: &mut Rig, what: &str, f: &dyn Fn(&Rig) -> bool) {
    let t = Instant::now();
    while !f(rig) {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
        rig.idle(64);
    }
}

#[test]
fn edit_mode_captures_finds_notes_edits_and_plays_in_place() {
    let _s = serial();
    let sr = 48000.0;
    let mut rig = Rig::new(sr, &with(&[(SCALE, 0.0)]));
    rig.shared.data_set(D_MODE, EDIT);
    let (x, spans) = melody(sr);
    // Arm and capture while the host plays from beat 8 (4 s at 120 bpm).
    command(&rig.shared, CMD_ARM);
    rig.idle(64);
    assert_eq!(
        rig.p.session.cap.load(std::sync::atomic::Ordering::Acquire),
        CAP_ARMED
    );
    rig.play(&x, 8.0);
    rig.idle(256); // the host stops: the take ends
    let s = rig.p.session.clone();
    wait(&mut rig, "the take", &|r| {
        r.p.has_render()
            && !r.p.session.view().notes.is_empty()
            && !r.shared.string(session::S_TAKE).is_empty()
    });
    assert_eq!(s.cap.load(std::sync::atomic::Ordering::Acquire), CAP_IDLE);
    // The notes of the melody.
    let found = s.view().notes.clone();
    assert_eq!(found.len(), MELODY.len(), "{found:?}");
    for (k, n) in found.iter().enumerate() {
        let (m, _, off) = MELODY[k];
        assert!(
            (n.avg - (m + off * 0.01)).abs() < 0.15,
            "note {k}: {} vs {}",
            n.avg,
            m + off * 0.01
        );
        assert!(
            (n.start - spans[k].0 as f64).abs() < 0.04,
            "note {k} starts {}",
            n.start
        );
        assert!(
            (n.end - spans[k].1 as f64).abs() < 0.06,
            "note {k} ends {}",
            n.end
        );
        assert_eq!(n.target, m, "note {k} target");
    }
    // Playback from beat 9 (0.5 s into the take) with silence coming in:
    // the output is the take, sample for sample, at the host position.
    let lat = rig.p.latency() as usize;
    let quiet = vec![0.0f32; (1.6 * sr) as usize];
    let y = rig.play(&quiet, 9.0);
    let off0 = (0.5 * sr) as usize; // one beat at 120 bpm
    let mut worst = 0.0f32;
    for i in (0.02 * sr) as usize..y.len() {
        let j = off0 as i64 + i as i64 - lat as i64;
        let want = if j >= 0 && (j as usize) < x.len() {
            x[j as usize]
        } else {
            0.0
        };
        worst = worst.max((y[i] - want).abs());
    }
    assert!(
        worst < 1e-5,
        "playback is off the host position by up to {worst}"
    );
    // Move the second note (C4 -25 c) up to D4 the way the editor does.
    let renders = s.renders.load(std::sync::atomic::Ordering::Acquire);
    let mut edited = found.clone();
    edited[1].target = 62.0;
    edited[1].correct = 1.0;
    session::store_notes(&rig.shared, &s, edited);
    wait(&mut rig, "the render", &|r| {
        r.p.session
            .renders
            .load(std::sync::atomic::Ordering::Acquire)
            > renders
    });
    rig.idle(64);
    let note_pitch = |rig: &mut Rig, k: usize| {
        let (a, b) = spans[k];
        let beat = 8.0 + 2.0 * (a as f64 + 0.1);
        let len = ((b - a - 0.15) * sr) as usize;
        let y = rig.play(&vec![0.0; len + lat], beat);
        scales::hz_to_midi(pitch_of(&y[lat..], sr, 100.0, 600.0))
    };
    let p1 = note_pitch(&mut rig, 1);
    assert!((p1 - 62.0).abs() < 0.12, "the moved note sounds at {p1:.2}");
    let p0 = note_pitch(&mut rig, 0);
    assert!(
        (p0 - 57.2).abs() < 0.08,
        "an untouched note sounds at {p0:.2}"
    );
    // The edit lives in the project.
    let state = save_state::<NiruTune>(&rig.shared);
    drop(rig);
    let shared = new_shared::<NiruTune>();
    assert!(load_state::<NiruTune>(&shared, &state));
    assert_eq!(mode(&shared), EDIT);
    let p = NiruTune::new(sr, 512, shared.clone());
    let mut rig2 = Rig { shared, p, sr };
    wait(&mut rig2, "the reloaded render", &|r| {
        r.p.has_render()
            && r.p
                .session
                .renders
                .load(std::sync::atomic::Ordering::Acquire)
                > 0
    });
    let notes2 = rig2.p.session.view().notes.clone();
    assert_eq!(notes2.len(), MELODY.len());
    assert_eq!(notes2[1].target, 62.0);
    let p1 = note_pitch(&mut rig2, 1);
    assert!(
        (p1 - 62.0).abs() < 0.12,
        "after reload the note sounds at {p1:.2}"
    );
}

#[test]
fn edit_mode_needs_a_host_position() {
    let _s = serial();
    let sr = 48000.0;
    let mut rig = Rig::new(sr, &defaults());
    rig.shared.data_set(D_MODE, EDIT);
    command(&rig.shared, CMD_ARM);
    // Playing, but without a song position.
    rig.run(&vowel(sr, &|_| 220.0, 0.4, 24000));
    assert_eq!(
        rig.p.session.cap.load(std::sync::atomic::Ordering::Acquire),
        CAP_ARMED
    );
    assert_eq!(rig.shared.scope[SC_HOST].get(), 0.5);
    // Cancel.
    command(&rig.shared, CMD_STOP);
    rig.idle(64);
    assert_eq!(
        rig.p.session.cap.load(std::sync::atomic::Ordering::Acquire),
        CAP_IDLE
    );
}

#[test]
fn a_loop_in_the_host_ends_the_take_and_tempo_maps() {
    let _s = serial();
    let sr = 48000.0;
    let mut rig = Rig::new(sr, &defaults());
    rig.shared.data_set(D_MODE, EDIT);
    command(&rig.shared, CMD_ARM);
    rig.idle(64);
    let x = vowel(sr, &|_| 220.0, 0.4, (sr * 0.6) as usize);
    rig.play(&x, 0.0);
    // The host jumps back to the start.
    rig.play(&x[..4096], 0.0);
    wait(&mut rig, "the looped take", &|r| r.p.has_render());
    let v = rig.p.session.view();
    assert!((v.seconds - 0.6).abs() < 0.01, "take of {} s", v.seconds);
    drop(v);
    // Anchors with a tempo change.
    let a = [
        Anchor {
            idx: 0,
            beat: 4.0,
            tempo: 120.0,
        },
        Anchor {
            idx: 48000,
            beat: 6.0,
            tempo: 60.0,
        },
    ];
    assert_eq!(capture::index_at(&a, 5.0, 48000.0), Some(24000.0));
    assert_eq!(capture::index_at(&a, 7.0, 48000.0), Some(96000.0));
    assert_eq!(capture::index_at(&a, 3.0, 48000.0), Some(-24000.0));
}

#[test]
fn takes_and_notes_round_trip() {
    let _s = serial();
    private_library();
    let t = Take {
        sr: 44100.0,
        audio: (0..1000).map(|i| (i as f32 * 0.01).sin()).collect(),
        anchors: vec![Anchor {
            idx: 0,
            beat: 1.5,
            tempo: 97.0,
        }],
    };
    let dir = niruaudio::files::library_dir("tune").unwrap();
    let p = dir.join("roundtrip.ntake");
    t.save(&p).unwrap();
    assert_eq!(Take::load(&p).unwrap(), t);
    std::fs::write(&p, b"garbage").unwrap();
    assert!(Take::load(&p).is_err());
    let r = t.resampled(88200.0);
    assert_eq!(r.audio.len(), 2000);
    let n = vec![notes::Note {
        start: 0.25,
        end: 0.75,
        target: 61.0,
        correct: 0.5,
        straighten: 0.2,
        vibrato: 1.0,
        avg: 60.7,
    }];
    let text = notes::to_text(&n);
    assert_eq!(text, "v1;250:750:6100:50:20:100");
    let back = notes::from_text(&text).unwrap();
    assert_eq!(back[0].target, 61.0);
    assert_eq!(back[0].correct, 0.5);
    assert!(notes::from_text("nonsense").is_none());
    // The capture ring keeps order and refuses to overflow.
    let ring = Ring::default();
    assert!(ring.push(&[1.0, 2.0, 3.0]));
    assert!(ring.event(capture::Event {
        kind: 1,
        at: 1,
        beat: 0.0,
        tempo: 120.0
    }));
    let mut got = Vec::new();
    let e = ring.next_event().unwrap();
    ring.read_until(Some(e.at), Some(&mut got));
    assert_eq!(got, vec![1.0]);
    ring.read_until(None, Some(&mut got));
    assert_eq!(got, vec![1.0, 2.0, 3.0]);
    assert!(!ring.push(&vec![0.0; capture::SAMPLES + 1]));
}

#[test]
fn a_split_and_a_merge_keep_the_notes_whole() {
    let sr = 48000.0;
    let (x, _) = melody(sr);
    let a = notes::analyse(&x, sr, 80.0, 1000.0, 0.5);
    let mut ns = notes::segment(&a, 0xfff);
    assert_eq!(ns.len(), 4);
    let mid = 0.5 * (ns[0].start + ns[0].end);
    assert!(notes::split(&mut ns, 0, mid, &a));
    assert_eq!(ns.len(), 5);
    assert!((ns[0].end - mid).abs() < 1e-9 && (ns[1].start - mid).abs() < 1e-9);
    assert!(notes::merge(&mut ns, 0, &a));
    assert_eq!(ns.len(), 4);
    assert!(
        !notes::merge(&mut ns, 0, &a),
        "notes with a gap do not merge"
    );
}

// ---------------------------------------------------------------------------
// Presets, editor, cost.

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let i = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                let v = v.trim().trim_matches('"');
                assert!(PARAMS[i].parse(v).is_some(), "{}: {k} = {v}", p.name);
            }
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    assert_eq!(FACTORY.len(), 18);
    let hard = parse_preset(&PARAMS, FACTORY[preset_at("Hard Tune")], true);
    assert_eq!(hard.name, "Hard Tune");
    assert_eq!(hard.values[STYLE], HARD as f32);
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = display::editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let bounds = R::new(0.0, 56.0, spec.width, spec.height - 56.0);
    let inside = |r: R| {
        r.x >= bounds.x
            && r.y >= bounds.y
            && r.right() <= bounds.right()
            && r.bottom() <= bounds.bottom()
    };
    let mut boxes: Vec<(String, R)> = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param,
                x,
                y,
                size,
                label,
            } => {
                used[*param] = true;
                let r = R::new(
                    x - size * 0.5 - 8.0,
                    y - size * 0.5 - 20.0,
                    size + 16.0,
                    size + 37.0,
                );
                assert!(inside(r), "knob {label} outside");
                boxes.push((label.to_string(), r));
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                assert!(inside(*rect));
                boxes.push((PARAMS[*param].key.into(), *rect));
            }
            Widget::Display { rect, id } => {
                assert!(inside(*rect));
                boxes.push((format!("display {id}"), *rect));
            }
            Widget::Group { rect, .. } => assert!(inside(*rect)),
            _ => {}
        }
    }
    for (i, u) in used.iter().enumerate() {
        assert!(u, "parameter {} has no control", PARAMS[i].key);
    }
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            assert!(
                !boxes[i].1.intersects(&boxes[j].1),
                "{} overlaps {}",
                boxes[i].0,
                boxes[j].0
            );
        }
    }
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
}

#[test]
fn live_mode_costs_little() {
    let _s = serial();
    let sr = 48000.0;
    let secs = 10.0;
    let x = vowel(
        sr,
        &|i| 220.0 * 2f32.powf(0.3 / 12.0 * (TAU * 5.0 * i as f32 / sr).sin()),
        0.4,
        (sr * secs) as usize,
    );
    let p = parse_preset(&PARAMS, FACTORY[1], true);
    let mut rig = Rig::new(sr, &p.values);
    rig.run(&x[..48000]);
    let t = Instant::now();
    let y = rig.run(&x);
    let used = t.elapsed().as_secs_f32() / secs * 100.0;
    assert!(y.iter().all(|v| v.is_finite()));
    eprintln!("NIRUTUNE Live mode: {used:.2} % of one core at 48 kHz (mono)");
    if !cfg!(debug_assertions) {
        assert!(used < 4.0, "Live mode costs {used:.2} % of a core");
    }
}

#[test]
fn a_partial_render_matches_a_full_one() {
    let sr = 48000.0;
    let (x, _) = melody(sr);
    let a = notes::analyse(&x, sr, 80.0, 1000.0, 0.5);
    let mut first = notes::segment(&a, 0xfff);
    first[0].correct = 1.0;
    first[0].target += 1.0;
    let mut second = first.clone();
    second[2].correct = 1.0;
    second[2].straighten = 0.5;
    second[2].target -= 2.0;
    let lat = latency_for(1, sr);
    let pmax = sr / 80.0;
    let full = session::render(&x, &a, &second, lat, pmax);
    let mut buf = session::render(&x, &a, &first, lat, pmax);
    let (t0, t1) = session::changed_span(&first, &second).unwrap();
    assert!(
        t0 > first[1].end - 0.2 && t1 < first[3].start + 0.2,
        "span {t0}..{t1}"
    );
    let (s0, s1) = ((t0 * sr as f64) as usize, (t1 * sr as f64) as usize);
    let part = session::render_range(&x, &a, &second, lat, pmax, s0, s1);
    buf[s0..s1].copy_from_slice(&part);
    // Outside the edited note the two agree exactly (the splice is clean);
    // inside, the grains may sit on other pitch marks.
    let inside = ((second[2].start - 0.02) * sr as f64) as usize
        ..((second[2].end + 0.12) * sr as f64) as usize;
    let mut worst = 0.0f32;
    for i in 0..x.len() {
        if !inside.contains(&i) {
            worst = worst.max((full[i] - buf[i]).abs());
        }
    }
    assert!(worst < 1e-4, "partial render differs by {worst}");
    // After a shifted note and a gap the render is the take again.
    let gap = ((first[0].end + 0.06) * sr as f64) as usize;
    let lat_gap = ((first[1].start - 0.01) * sr as f64) as usize;
    for i in gap..lat_gap {
        assert!(
            (full[i] - x[i]).abs() < 1e-4,
            "sample {i} after the first note"
        );
    }
    // The moved note really moved.
    let (k0, k1) = (
        a.frame_at(second[2].start + 0.1),
        a.frame_at(second[2].end - 0.1),
    );
    let seg = &full[k0 * a.hop..k1 * a.hop];
    let got = scales::hz_to_midi(pitch_of(seg, sr, 100.0, 800.0));
    assert!(
        (got - (second[2].target)).abs() < 0.15,
        "moved note at {got}"
    );
}

#[test]
fn glides_and_note_steps_do_not_click() {
    let _s = serial();
    let sr = 48000.0;
    let n = (sr * 2.0) as usize;
    // A slow glide over five semitones and back, with vibrato.
    let x = vowel(
        sr,
        &|i| {
            let t = i as f32 / sr;
            let p =
                57.0 + 5.0 * (std::f32::consts::PI * t / 2.0).sin() + 0.3 * (TAU * 5.5 * t).sin();
            scales::midi_to_hz(p)
        },
        0.5,
        n,
    );
    // The roughest moment: the largest second difference in 1 ms windows.
    let rough = |y: &[f32]| {
        let mut worst = 0.0f32;
        for w in y.windows(3) {
            worst = worst.max((w[0] - 2.0 * w[1] + w[2]).abs());
        }
        worst
    };
    let base = rough(&x);
    let hard_at = preset_at("Hard Tune");
    for i in [
        preset_at("Natural Vocal"),
        preset_at("Tight Pop"),
        hard_at,
        preset_at("Robot Doom"),
    ] {
        let p = parse_preset(&PARAMS, FACTORY[i], true);
        let (y, lat) = through(&p.values, &x, sr);
        let r = rough(&y[lat..]);
        eprintln!("{}: roughness {:.2} x input", p.name, r / base);
        assert!(r < base * 2.0, "{}: roughness {r} vs {base}", p.name);
        if i == hard_at {
            // Hard Tune: the glide comes out as steps on the semitones.
            let w = (0.03 * sr) as usize;
            let (mut on, mut all) = (0, 0);
            let mut t = (0.2 * sr) as usize;
            while t + w + 1000 < n - lat {
                let m =
                    scales::hz_to_midi(pitch_of(&y[t + lat..t + lat + w + 1000], sr, 150.0, 600.0));
                on += ((m - m.round()).abs() < 0.12) as usize;
                all += 1;
                t += w;
            }
            assert!(on * 10 >= all * 8, "Hard Tune on semitones {on} of {all}");
        }
    }
}

/// 1.6.3: an offline render that starts right after the plugin is made
/// (a project just opened, an Edit mode take in its state) is the same
/// every time: it waits for the worker's render of the take instead of
/// passing the input through for however long the worker took.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let _s = serial();
    private_library();
    let sr = 48000.0;
    let (x, _) = melody(sr);
    let t = Take {
        sr,
        audio: x,
        anchors: vec![Anchor {
            idx: 0,
            beat: 8.0,
            tempo: 120.0,
        }],
    };
    let path = niruaudio::files::library_dir("tune")
        .unwrap()
        .join("offline.ntake");
    t.save(&path).unwrap();
    let path = path.to_string_lossy().into_owned();
    let take = |pause_ms: u64| {
        let mut rig = Rig::new(sr, &with(&[(SCALE, 0.0)]));
        rig.shared.data_set(D_MODE, EDIT);
        std::thread::sleep(Duration::from_millis(pause_ms));
        rig.shared.set_string(session::S_TAKE, &path);
        rig.shared
            .set_string(session::S_NOTES, "v1;300:700:5800:100:0:100");
        let bps = 2.0 / sr as f64;
        let mut out = Vec::new();
        for k in 0..120usize {
            let mut l = vec![0.0f32; 256];
            let mut r = vec![0.0f32; 256];
            rig.block(
                &mut l,
                &mut r,
                Transport {
                    playing: true,
                    tempo: 120.0,
                    beats: Some(9.0 + (k * 256) as f64 * bps),
                    offline: true,
                    ..Default::default()
                },
            );
            out.extend(l);
            out.extend(r);
        }
        assert!(rig.p.has_render());
        out
    };
    let a = take(0);
    assert!(a.iter().any(|s| s.abs() > 1e-3), "the take plays");
    for pause in [0, 5, 60] {
        let b = take(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
}
