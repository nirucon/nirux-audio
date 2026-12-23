// Loops over models and channels read clearer by index.
#![allow(clippy::needless_range_loop)]

use super::*;
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::dsp::{db_to_gain, gain_to_db, Noise};
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

const SR: f32 = 48000.0;

fn preset(i: usize) -> Vec<f32> {
    let mut v = parse_preset(&PARAMS, FACTORY[i], true).values;
    v[UNIT] = 7.0;
    v
}

fn preset_name(i: usize) -> String {
    parse_preset(&PARAMS, FACTORY[i], true).name
}

/// Everything off: Drive 0, EQ flat, dynamics out, no tolerance, no noise.
fn clean() -> Vec<f32> {
    let mut v = defaults();
    v[DRIVE] = 0.0;
    v[TOLERANCE] = 0.0;
    v[UNIT] = 1.0;
    v[AUTO_GAIN] = 0.0;
    v
}

/// A model at a drive with nothing else on.
fn colour(model: usize, drive: f32) -> Vec<f32> {
    let mut v = clean();
    v[MODEL] = model as f32;
    v[DRIVE] = drive;
    v
}

fn plugin(sr: f32, v: &[f32]) -> (NiruStrip, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruStrip>();
    shared.sample_rate.set(sr);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    let p = NiruStrip::new(sr, 512, shared.clone());
    (p, shared)
}

fn run_st(
    p: &mut NiruStrip,
    shared: &Shared,
    v: &[f32],
    l: &[f32],
    r: &[f32],
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let _g = niruaudio::dsp::DenormalGuard::new();
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    let rate = shared.sample_rate.get();
    let mut start = 0;
    while start < l.len() {
        let end = (start + block).min(l.len());
        let ctx = Context {
            transport: Default::default(),
            shared,
            sample_rate: rate,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        p.process(v, &ctx, &mut l[start..end], &mut r[start..end]);
        start = end;
    }
    for (a, b) in l.iter().zip(&r) {
        assert!(a.is_finite() && b.is_finite());
    }
    (l, r)
}

fn run_sr(sr: f32, v: &[f32], x: &[f32]) -> Vec<f32> {
    let (mut p, s) = plugin(sr, v);
    run_st(&mut p, &s, v, x, x, 256).0
}

fn run(v: &[f32], x: &[f32]) -> Vec<f32> {
    run_sr(SR, v, x)
}

/// A sine (phase in f64: in f32 a long tone's phase is noisy).
fn sine(freq: f32, amp: f32, secs: f32, sr: f32) -> Vec<f32> {
    let w = std::f64::consts::TAU * freq as f64 / sr as f64;
    (0..(secs * sr) as usize)
        .map(|i| amp * (w * i as f64).sin() as f32)
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

const N: usize = 8192;

/// A tone on an exact bin (`k` cycles in N samples), long enough to settle.
fn bin_tone(k: usize, amp: f32) -> Vec<f32> {
    let f = k as f32 * SR / N as f32;
    sine(f, amp, 1.0, SR)
}

/// The power spectrum of the last N samples (no window: exact bins).
fn spectrum(y: &[f32]) -> Vec<f32> {
    let fft = Fft::new(N);
    let mut buf: Vec<Complex> = y[y.len() - N..]
        .iter()
        .map(|&v| Complex::new(v, 0.0))
        .collect();
    fft.forward(&mut buf);
    buf[..N / 2].iter().map(|c| c.norm_sqr()).collect()
}

/// THD (dB), the even and the odd parts (dB re the fundamental).
fn thd(y: &[f32], k: usize) -> (f32, f32, f32) {
    let s = spectrum(y);
    let f = s[k].max(1e-30);
    let (mut e, mut o) = (0.0f32, 0.0f32);
    for h in 2..=15 {
        let b = k * h;
        if b >= N / 2 {
            break;
        }
        if h % 2 == 0 {
            e += s[b];
        } else {
            o += s[b];
        }
    }
    let db = |x: f32| 10.0 * (x.max(1e-30) / f).log10();
    (db(e + o), db(e), db(o))
}

const KB: usize = 171;

/// Energy in bins that are not harmonics of `k` (aliases), re the
/// fundamental (dB); DC and the first bins are left out.
fn alias_db(y: &[f32], k: usize) -> f32 {
    let s = spectrum(y);
    let mut a = 0.0f64;
    for (b, p) in s.iter().enumerate().skip(4) {
        let near = (1..=40).any(|h| (b as i64 - (k * h) as i64).abs() <= 1);
        if !near {
            a += *p as f64;
        }
    }
    10.0 * (a / s[k].max(1e-30) as f64).log10() as f32
}

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

extern "C" {
    fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
}

/// This thread's CPU time (ns), 0 when unknown.
fn thread_cpu_ns() -> u64 {
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: `ts` is a valid out pointer; clock 3 is the thread CPU clock on Linux.
    if unsafe { clock_gettime(3, &mut ts) } == 0 {
        return ts.sec as u64 * 1_000_000_000 + ts.nsec as u64;
    }
    0
}

/// Music-like material: decaying noise hits (drums), a bass line and a
/// chord, about -18 dBFS RMS with peaks near -3 dBFS.
fn material(secs: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let mut noise = Noise::new(11);
    let mut out = vec![0.0f32; n];
    let beat = (SR * 0.25) as usize;
    let mut env = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        if i % beat == 0 {
            env = if (i / beat) % 2 == 0 { 0.6 } else { 0.4 };
        }
        env *= 0.9994;
        let w = noise.next();
        lp += 0.3 * (w - lp);
        let t = i as f32 / SR;
        let bass_f = [55.0, 55.0, 65.4, 49.0][(i / (beat * 4)) % 4];
        let bass = 0.18 * (TAU * bass_f * t).sin();
        let chord =
            0.05 * ((TAU * 220.0 * t).sin() + (TAU * 261.6 * t).sin() + (TAU * 329.6 * t).sin());
        let kick = env * env * (TAU * 50.0 * t).sin() * 0.8;
        out[i] = env * lp * 0.7 + bass + chord + kick;
    }
    out
}

fn level_db(a: &[f32], b: &[f32]) -> f32 {
    gain_to_db(rms(b) / rms(a).max(1e-12))
}

// ------------------------------------------------------------- basics

#[test]
fn info_and_ids() {
    let i = NiruStrip::info();
    assert_eq!(i.slug, "nirustrip");
    assert!(i.clap_features.contains(&"equalizer"));
    assert_eq!(PARAMS.len(), COUNT);
    let mut keys = std::collections::HashSet::new();
    for p in PARAMS.iter() {
        assert!(keys.insert(p.key), "duplicate key {}", p.key);
        assert!(p.short.len() <= 8, "{}", p.short);
        assert!(
            !p.help.is_empty() && p.help.len() <= 42,
            "{}: {}",
            p.key,
            p.help
        );
    }
    // LV2 too: no sidechain bus, no extra outputs.
    assert!(NiruStrip::lv2());
}

#[test]
fn null_at_minimum_settings() {
    // Drive 0, EQ flat, dynamics out, no tolerance, no noise: a wire, in
    // every model, mode and order.
    let x = material(1.0);
    for m in 0..MODELS.len() {
        for mode in 0..MODES.len() {
            for order in 0..2 {
                let mut v = clean();
                v[MODEL] = m as f32;
                v[MODE] = mode as f32;
                v[ORDER] = order as f32;
                let y = run(&v, &x);
                let err = x
                    .iter()
                    .zip(&y)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(err < 1e-5, "{} {} {order}: {err}", MODELS[m], MODES[mode]);
            }
        }
    }
    // Input and Output cancel with Auto Gain off when set opposite.
    let mut v = clean();
    v[INPUT] = 6.0;
    v[OUTPUT] = -6.0;
    let y = run(&v, &x);
    assert!(level_db(&x, &y).abs() < 0.01);
    // Auto Gain undoes Input by itself.
    v[OUTPUT] = 0.0;
    v[AUTO_GAIN] = 1.0;
    let y = run(&v, &x);
    assert!(level_db(&x, &y).abs() < 0.01);
}

#[test]
fn silence_in_gives_silence_out() {
    let x = vec![0.0f32; (SR * 4.0) as usize];
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let y = run(&v, &x);
        let peak = y.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        // Noise in Follow mode stays shut with no input.
        assert!(peak == 0.0, "{}: {peak}", preset_name(i));
        assert!(!NiruStrip::self_noise(&v) || v[NOISE_MODE] as usize == NM_ALWAYS);
    }
}

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
        for m in 0..MODELS.len() {
            let mut v = defaults();
            v[MODEL] = m as f32;
            v[MODE] = (m % 3) as f32;
            v[INPUT] = 24.0;
            v[DRIVE] = 100.0;
            v[HPF] = 500.0;
            v[LPF] = 3000.0;
            v[LOW_GAIN] = 16.0;
            v[LOW_FREQ] = 25.0;
            v[LM_GAIN] = 16.0;
            v[LM_Q] = 4.0;
            v[HM_GAIN] = -16.0;
            v[HM_Q] = 4.0;
            v[HIGH_GAIN] = 16.0;
            v[HIGH_FREQ] = 20000.0;
            v[EQ_MODE] = (m % 2) as f32;
            v[ATTEN] = 16.0;
            v[COMP_IN] = 1.0;
            v[COMP_TYPE] = (m % COMP_TYPES.len()) as f32;
            v[THRESHOLD] = -40.0;
            v[RATIO] = 20.0;
            v[ATTACK] = 0.1;
            v[RELEASE] = 20.0;
            v[MAKEUP] = 24.0;
            v[SC_HPF] = 500.0;
            v[GATE] = -20.0;
            v[GATE_RANGE] = 60.0;
            v[OUTPUT] = 24.0;
            v[TOLERANCE] = 100.0;
            v[UNIT] = 42.0;
            v[NOISE] = 20.0;
            v[QUALITY] = (m % 2) as f32;
            let x: Vec<f32> = material(0.5).iter().map(|s| s * 4.0).collect();
            let y = run_sr(sr, &v, &x);
            let peak = y.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            // Some 60 dB of gain is on (and the pushed top of Drive);
            // nothing runs away beyond it.
            assert!(peak < 6000.0, "{sr} {}: {peak}", MODELS[m]);
            // Tiny input (denormal range) stays finite.
            let tiny = vec![1e-38f32; 4096];
            run_sr(sr, &v, &tiny);
        }
    }
}

#[test]
fn latency_is_zero_and_group_delay_small() {
    let v = colour(0, 50.0);
    let (p, _) = plugin(SR, &v);
    assert_eq!(p.latency(), 0);
    // The oversampling filters are minimum phase: an impulse comes out
    // with its peak within a few samples.
    for q in [0.0, 1.0] {
        let mut v = colour(1, 1.0);
        v[QUALITY] = q;
        let mut x = vec![0.0f32; 2048];
        x[100] = 0.1;
        let y = run(&v, &x);
        let (at, _) =
            y.iter().enumerate().fold(
                (0, 0.0f32),
                |b, (i, s)| if s.abs() > b.1 { (i, s.abs()) } else { b },
            );
        let d = at as i64 - 100;
        eprintln!(
            "NIRUSTRIP group delay {}x: {d} samples",
            if q == 0.0 { 2 } else { 4 }
        );
        assert!((0..=4).contains(&d), "peak {d} samples late");
    }
}

// ------------------------------------------------------------- colour

#[test]
fn harmonics_per_model() {
    // Drive 30 %, a 1 kHz tone at -18, -6 and 0 dBFS: the harmonics grow
    // with the level, in each model's own balance.
    for m in 0..MODELS.len() {
        let mut last = -200.0;
        let mut res = Vec::new();
        for lvl in [-18.0, -6.0, 0.0] {
            let x = bin_tone(KB, db_to_gain(lvl));
            let y = run(&colour(m, 30.0), &x);
            let (t, e, o) = thd(&y, KB);
            assert!(t > last + 3.0, "{}: THD must rise with level", MODELS[m]);
            last = t;
            res.push((t, e, o));
        }
        eprintln!(
            "NIRUSTRIP {:7} drive 30: THD {:6.1} / {:6.1} / {:6.1} dB at -18/-6/0 dBFS, even-odd at -6: {:+.1}",
            MODELS[m],
            res[0].0,
            res[1].0,
            res[2].0,
            res[1].1 - res[1].2
        );
        // At the desk's nominal level it stays a colour, not a distortion.
        assert!(
            (-75.0..-35.0).contains(&res[0].0),
            "{} {:?}",
            MODELS[m],
            res[0]
        );
        assert!(
            (-45.0..-20.0).contains(&res[2].0),
            "{} {:?}",
            MODELS[m],
            res[2]
        );
        let (_, e, o) = res[1];
        match m {
            // Valve and transformer desks: even harmonics lead.
            0 | 3 | 4 | 6 => assert!(e > o + 6.0, "{} even {e} odd {o}", MODELS[m]),
            // The op-amp desks: odd lead when pushed.
            1 | 5 => assert!(o > e, "{} even {e} odd {o}", MODELS[m]),
            _ => {}
        }
    }
    // The cleanest and the dirtiest desk are far apart.
    let x = bin_tone(KB, db_to_gain(-18.0));
    let garage = thd(&run(&colour(5, 30.0), &x), KB).0;
    let valve = thd(&run(&colour(3, 30.0), &x), KB).0;
    assert!(garage < valve - 15.0, "{garage} {valve}");
}

#[test]
fn drive_raises_the_harmonics() {
    let x = bin_tone(KB, db_to_gain(-12.0));
    for m in 0..MODELS.len() {
        let mut last = -300.0;
        for d in [10.0, 40.0, 70.0, 100.0] {
            let t = thd(&run(&colour(m, d), &x), KB).0;
            assert!(t > last, "{} drive {d}: {t}", MODELS[m]);
            last = t;
        }
    }
}

#[test]
fn transformers_saturate_bass_first() {
    // 40 Hz against 1 kHz at the same level: the iron desks add more to
    // the bass; the home-studio desk has no input transformer.
    for (m, more) in [(0usize, 3.0f32), (7, 4.0), (3, 2.0), (5, -1.0)] {
        let lo = thd(&run(&colour(m, 40.0), &bin_tone(7, db_to_gain(-6.0))), 7).0;
        let hi = thd(&run(&colour(m, 40.0), &bin_tone(KB, db_to_gain(-6.0))), KB).0;
        eprintln!(
            "NIRUSTRIP {:7} 41 Hz {lo:6.1} dB, 1 kHz {hi:6.1} dB",
            MODELS[m]
        );
        if more > 0.0 {
            assert!(lo > hi + more, "{}: {lo} {hi}", MODELS[m]);
        } else {
            assert!((lo - hi).abs() < 2.0, "{}: {lo} {hi}", MODELS[m]);
        }
    }
}

#[test]
fn aliasing_is_low() {
    // A sweep of tones at the top of the band, at Drive 100 and full
    // scale (far past where a desk would be run) and at Drive 60, -6 dBFS.
    for m in 0..MODELS.len() {
        let mut worst = [[-200.0f32; 2]; 2];
        for k in [683usize, 1024, 1195, 1536, 1877] {
            for (qi, q) in [0.0, 1.0].iter().enumerate() {
                for (ci, (drive, lvl)) in [(100.0, 0.0), (60.0, -6.0)].iter().enumerate() {
                    let mut v = colour(m, *drive);
                    v[QUALITY] = *q;
                    let y = run(&v, &bin_tone(k, db_to_gain(*lvl)));
                    worst[qi][ci] = worst[qi][ci].max(alias_db(&y, k));
                }
            }
        }
        eprintln!(
            "NIRUSTRIP {:7} aliases: 2x {:6.1} / {:6.1} dB, 4x {:6.1} / {:6.1} dB (drive 100 at 0 dBFS / 60 at -6 dBFS)",
            MODELS[m], worst[0][0], worst[0][1], worst[1][0], worst[1][1]
        );
        // Drive 100 at full scale is the pushed top of the knob (1.3.0:
        // 10 dB more into the curve than before), far past a desk.
        assert!(
            worst[0][0] < -11.0 && worst[1][0] < -22.0,
            "{} {worst:?}",
            MODELS[m]
        );
        // Drive 60 pushes a little since 1.3.0: still some 60 dB down.
        assert!(
            worst[0][1] < -60.0 && worst[1][1] < -60.0,
            "{} {worst:?}",
            MODELS[m]
        );
    }
}

// ------------------------------------------------------------- EQ

/// The gain (dB) of the strip at `freq` for settings `v`, measured.
fn measured_gain(v: &[f32], freq: f32) -> f32 {
    let x = sine(freq, 0.05, 0.5, SR);
    let y = run(v, &x);
    let from = 12000;
    level_db(&x[from..], &y[from..])
}

fn eq_only(model: usize) -> Vec<f32> {
    let mut v = clean();
    v[MODEL] = model as f32;
    v
}

fn designed_db(v: &[f32], f: f32) -> f32 {
    let m = models::model(v[MODEL] as usize);
    let s = eq::Settings::from_values(v).effective(m);
    let c = eq::design(m, &s, SR, &eq::Tol::default());
    eq::response_db(&c, SR, f)
}

#[test]
fn eq_follows_its_design() {
    // Every band of every model: the measured response is the designed
    // one (the declared shapes are checked below).
    for m in 0..MODELS.len() {
        let mut v = eq_only(m);
        v[HPF] = 60.0;
        v[LOW_GAIN] = 6.0;
        v[LOW_FREQ] = 100.0;
        v[LM_GAIN] = -5.0;
        v[LM_FREQ] = 500.0;
        v[HM_GAIN] = 4.0;
        v[HM_FREQ] = 3000.0;
        v[HIGH_GAIN] = -4.0;
        v[HIGH_FREQ] = 10000.0;
        v[LPF] = 15000.0;
        for f in [40.0, 100.0, 300.0, 700.0, 2000.0, 4000.0, 9000.0, 14000.0] {
            let a = measured_gain(&v, f);
            let b = designed_db(&v, f);
            assert!((a - b).abs() < 0.25, "{} {f} Hz: {a} vs {b}", MODELS[m]);
        }
    }
}

#[test]
fn eq_shapes_are_the_declared_ones() {
    // Resonant shelves dip before they boost (class-A desk), the plain
    // VCA desk's shelf does not.
    let mut v = eq_only(0);
    v[LOW_GAIN] = 10.0;
    v[LOW_FREQ] = 110.0;
    let lo = designed_db(&v, 30.0);
    let dip = (150..600)
        .map(|f| designed_db(&v, f as f32))
        .fold(9.0f32, f32::min);
    assert!(lo > 9.0 && dip < -0.5, "albion shelf {lo} dip {dip}");
    v[MODEL] = 1.0;
    let dip = (150..600)
        .map(|f| designed_db(&v, f as f32))
        .fold(9.0f32, f32::min);
    assert!(dip > -0.05, "regent shelf dip {dip}");
    // Proportional Q (American desk): narrower at +12 than at +3.
    let width = |model: usize, gain: f32| {
        let mut v = eq_only(model);
        v[LM_GAIN] = gain;
        v[LM_FREQ] = 800.0;
        v[STEPPED] = 0.0;
        let half = designed_db(&v, 800.0).abs() * 0.5;
        let mut lo = 800.0f32;
        while designed_db(&v, lo).abs() > half {
            lo *= 0.99;
        }
        (800.0 / lo).log2()
    };
    let prop = width(2, 12.0) / width(2, 3.0);
    let constant = width(0, 12.0) / width(0, 3.0);
    assert!(
        prop < constant * 0.75,
        "proportional {prop} constant {constant}"
    );
    // Inductor bells cut wider than they boost.
    assert!(width(0, -9.0) > width(0, 9.0) * 1.2);
    // The high-pass slopes: third order (18 dB/oct) and second (12).
    for (m, slope) in [(0usize, 18.0f32), (2, 12.0)] {
        let mut v = eq_only(m);
        v[HPF] = 200.0;
        let s = designed_db(&v, 50.0) - designed_db(&v, 25.0);
        assert!((s - slope).abs() < 1.5, "{} slope {s}", MODELS[m]);
    }
    // Program mode: the bump below and the dip above.
    let mut v = eq_only(3);
    v[EQ_MODE] = EQ_PROGRAM as f32;
    v[LOW_GAIN] = 8.0;
    v[LOW_FREQ] = 60.0;
    v[ATTEN] = 8.0;
    let bump = designed_db(&v, 30.0);
    let dip = designed_db(&v, 100.0);
    assert!(bump > 2.5 && dip < -2.0, "program bump {bump} dip {dip}");
    // EQ In off: flat (filters stay).
    let mut v = eq_only(0);
    v[LOW_GAIN] = 10.0;
    v[EQ_IN] = 0.0;
    assert!(designed_db(&v, 40.0).abs() < 1e-3);
}

#[test]
fn stepped_frequencies_and_gains() {
    let m = models::model(0);
    let mut v = eq_only(0);
    v[LOW_FREQ] = 90.0;
    v[LM_FREQ] = 1000.0;
    let s = eq::Settings::from_values(&v).effective(m);
    assert_eq!(s.low_f, 110.0);
    assert_eq!(s.lm_f, 700.0);
    v[STEPPED] = 0.0;
    let s = eq::Settings::from_values(&v).effective(m);
    assert_eq!(s.low_f, 90.0);
    // The American desk's gains are stepped too.
    let mut v = eq_only(2);
    v[LM_GAIN] = 7.0;
    v[HM_GAIN] = -10.0;
    let s = eq::Settings::from_values(&v).effective(models::model(2));
    assert_eq!(s.lm_g, 6.0);
    assert_eq!(s.hm_g, -9.0);
}

// ------------------------------------------------------------- dynamics

fn comp(kind: usize, thr: f32, ratio: f32, att: f32, rel: f32) -> Vec<f32> {
    let mut v = clean();
    v[MODEL] = 1.0;
    v[COMP_IN] = 1.0;
    v[COMP_TYPE] = kind as f32;
    v[THRESHOLD] = thr;
    v[RATIO] = ratio;
    v[ATTACK] = att;
    v[RELEASE] = rel;
    v
}

fn peak_db(y: &[f32]) -> f32 {
    gain_to_db(y.iter().fold(0.0f32, |m, s| m.max(s.abs())))
}

#[test]
fn compressor_ratio_and_threshold() {
    // A steady tone 12 dB over the threshold: the hard-knee types land on
    // the ratio; below the threshold nothing happens.
    for (kind, tol) in [(CT_VCA, 0.6f32), (CT_FET, 0.6)] {
        for ratio in [2.0f32, 4.0, 10.0] {
            let v = comp(kind, -24.0, ratio, 1.0, 50.0);
            let x = sine(1000.0, db_to_gain(-12.0), 1.0, SR);
            let y = run(&v, &x);
            let out = peak_db(&y[24000..]);
            let want = -24.0 + 12.0 / ratio;
            assert!(
                (out - want).abs() < tol,
                "{} {ratio}: {out} want {want}",
                COMP_TYPES[kind]
            );
        }
        let v = comp(kind, -24.0, 4.0, 1.0, 50.0);
        let x = sine(1000.0, db_to_gain(-26.0), 0.5, SR);
        assert!((peak_db(&run(&v, &x)[12000..]) + 26.0).abs() < 0.02);
    }
    // The soft types already lean on a signal under the threshold (the
    // VCA does not) and dig in deep above it.
    for kind in [CT_DIODE, CT_OPTO, CT_VARIMU] {
        let v = comp(kind, -24.0, 4.0, 5.0, 100.0);
        let under = peak_db(&run(&v, &sine(1000.0, db_to_gain(-26.0), 1.0, SR))[30000..]);
        let deep = peak_db(&run(&v, &sine(1000.0, db_to_gain(-6.0), 1.0, SR))[30000..]);
        assert!(
            under < -26.08 && under > -28.0,
            "{} under {under}",
            COMP_TYPES[kind]
        );
        assert!(deep < -12.0, "{} deep {deep}", COMP_TYPES[kind]);
    }
}

#[test]
fn compressor_timing() {
    // A step from -40 to -10 dBFS: the attack catches in about its time
    // and the release lets go in about its time.
    let n = (SR * 2.5) as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let a = if (24000..48000).contains(&i) {
                -10.0
            } else {
                -40.0
            };
            db_to_gain(a) * (TAU * 1000.0 * i as f32 / SR).sin()
        })
        .collect();
    let env = |y: &[f32], at: usize| peak_db(&y[at..at + 96]) - peak_db(&x[at..at + 96]);
    for (kind, att) in [(CT_VCA, 10.0f32), (CT_FET, 10.0)] {
        let v = comp(kind, -30.0, 10.0, att, 100.0);
        let y = run(&v, &x);
        let full = env(&y, 46000);
        let eff = if kind == CT_FET { att * 0.08 } else { att };
        let early = env(&y, 24000 + (eff * 0.2 * SR / 1000.0) as usize);
        let later = env(&y, 24000 + (eff * 5.0 * SR / 1000.0) as usize);
        assert!(full < -15.0, "{full}");
        assert!(
            early > full * 0.5,
            "{} early {early} full {full}",
            COMP_TYPES[kind]
        );
        assert!(
            later < full * 0.85,
            "{} later {later} full {full}",
            COMP_TYPES[kind]
        );
        // Release: 100 ms; after 50 ms still holding, after 600 ms free.
        let r1 = env(&y, 48000 + 2400);
        let r2 = env(&y, 48000 + 28800);
        assert!(
            r1 < -3.0 && r2 > -1.0,
            "{} release {r1} {r2}",
            COMP_TYPES[kind]
        );
    }
    // Opto: the release is slower after long compression than after a
    // short burst (program dependent).
    let burst = |len: usize| {
        let x: Vec<f32> = (0..(SR * 3.0) as usize)
            .map(|i| {
                let a = if (4800..4800 + len).contains(&i) {
                    -6.0
                } else {
                    -40.0
                };
                db_to_gain(a) * (TAU * 1000.0 * i as f32 / SR).sin()
            })
            .collect();
        let v = comp(CT_OPTO, -30.0, 6.0, 5.0, 200.0);
        let y = run(&v, &x);
        let at = 4800 + len + 9600;
        peak_db(&y[at..at + 96]) - peak_db(&x[at..at + 96])
    };
    let short = burst(4800);
    let long = burst(96000);
    assert!(long < short - 1.0, "opto long {long} short {short}");
}

#[test]
fn compressor_mix_makeup_and_modes() {
    let x = sine(1000.0, db_to_gain(-6.0), 1.0, SR);
    let mut v = comp(CT_VCA, -30.0, 10.0, 1.0, 100.0);
    let full = peak_db(&run(&v, &x)[24000..]);
    v[COMP_MIX] = 50.0;
    let half = peak_db(&run(&v, &x)[24000..]);
    assert!(half > full + 3.0 && half < -6.0, "{full} {half}");
    v[COMP_MIX] = 100.0;
    v[MAKEUP] = 6.0;
    let mk = peak_db(&run(&v, &x)[24000..]);
    assert!((mk - full - 6.0).abs() < 0.1);
    // Bus mode widens the knee: more reduction just under the threshold.
    let near = sine(1000.0, db_to_gain(-31.0), 1.0, SR);
    let mut v = comp(CT_VCA, -30.0, 4.0, 1.0, 100.0);
    let ch = peak_db(&run(&v, &near)[24000..]);
    v[MODE] = MODE_BUS as f32;
    let bus = peak_db(&run(&v, &near)[24000..]);
    assert!(bus < ch - 0.3, "channel {ch} bus {bus}");
    // Desk type follows the model and the mode.
    let m = models::model(3);
    assert_eq!(engine::comp_kind(m, CT_DESK, MODE_CHANNEL), CT_OPTO);
    assert_eq!(engine::comp_kind(m, CT_DESK, MODE_BUS), CT_VARIMU);
    assert_eq!(engine::comp_kind(m, CT_FET, MODE_BUS), CT_FET);
}

#[test]
fn sidechain_high_pass_spares_the_bass() {
    let x = sine(50.0, db_to_gain(-6.0), 1.0, SR);
    let mut v = comp(CT_VCA, -30.0, 10.0, 1.0, 100.0);
    let plain = peak_db(&run(&v, &x)[24000..]);
    v[SC_HPF] = 300.0;
    let keyed = peak_db(&run(&v, &x)[24000..]);
    assert!(keyed > plain + 6.0, "{plain} {keyed}");
}

#[test]
fn gate_closes_below_and_opens_above() {
    let mut v = clean();
    v[GATE] = -40.0;
    v[GATE_RANGE] = 30.0;
    let quiet = sine(1000.0, db_to_gain(-55.0), 1.0, SR);
    let y = run(&v, &quiet);
    let g = peak_db(&y[24000..]) + 55.0;
    assert!((g + 30.0).abs() < 1.0, "closed {g}");
    let loud = sine(1000.0, db_to_gain(-20.0), 1.0, SR);
    let y = run(&v, &loud);
    assert!((peak_db(&y[24000..]) + 20.0).abs() < 0.05);
    // A small range is a gentle expander.
    v[GATE_RANGE] = 6.0;
    let y = run(&v, &quiet);
    assert!((peak_db(&y[24000..]) + 55.0 + 6.0).abs() < 1.0);
}

// ------------------------------------------------------------- noise

#[test]
fn noise_follows_the_input_and_lets_the_host_sleep() {
    let mut v = clean();
    v[MODEL] = 6.0;
    v[NOISE] = 0.0;
    // Half a second of signal, then silence.
    let mut x = sine(440.0, 0.2, 0.5, SR);
    x.extend(vec![0.0; (SR * 5.0) as usize]);
    let y = run(&v, &x);
    let at = |t: f32| (t * SR) as usize;
    // While the hold lasts the hiss is there (at the model's level).
    let hiss = rms(&y[at(0.6)..at(1.4)]);
    let want = db_to_gain(models::model(6).hiss_db);
    assert!(
        gain_to_db(hiss / want).abs() < 3.0,
        "hiss {}",
        gain_to_db(hiss)
    );
    // After hold and fade: exact silence.
    assert!(y[at(4.0)..].iter().all(|s| *s == 0.0));
    assert!(!NiruStrip::self_noise(&v));
    // Always: the hiss stays, and the plugin says so.
    v[NOISE_MODE] = NM_ALWAYS as f32;
    let y = run(&v, &x);
    assert!(rms(&y[at(4.0)..]) > want * 0.5);
    assert!(NiruStrip::self_noise(&v));
    // The broadcast desk hums at 50 Hz.
    let mut v = clean();
    v[MODEL] = 7.0;
    v[NOISE] = 10.0;
    v[NOISE_MODE] = NM_ALWAYS as f32;
    let y = run(&v, &vec![0.0; N * 3]);
    let s = spectrum(&y);
    let bin = (50.0 * N as f32 / SR).round() as usize;
    let hum = (bin - 1..=bin + 1).map(|b| s[b]).sum::<f32>();
    let around = (bin + 8..bin + 40).map(|b| s[b]).sum::<f32>() / 32.0 * 3.0;
    assert!(hum > around * 30.0, "hum {hum} around {around}");
}

// ------------------------------------------------------------- tolerance

#[test]
fn tolerance_is_deterministic_per_unit() {
    let x = material(1.0);
    let mut v = colour(0, 40.0);
    v[LOW_GAIN] = 4.0;
    v[HM_GAIN] = 3.0;
    v[TOLERANCE] = 100.0;
    v[UNIT] = 37.0;
    let a = run(&v, &x);
    let b = run(&v, &x);
    assert_eq!(a, b, "the same unit sounds the same");
    v[UNIT] = 38.0;
    let c = run(&v, &x);
    let diff = rms(&a.iter().zip(&c).map(|(p, q)| p - q).collect::<Vec<_>>());
    let rel = gain_to_db(diff / rms(&a));
    assert!(
        rel > -70.0 && rel < -20.0,
        "units differ a little: {rel} dB"
    );
    // Small: levels within half a dB, EQ corners within 5 %.
    assert!(level_db(&a, &c).abs() < 0.5);
    for u in 1..100 {
        let t = engine::Tolerance::new(u, 1.0);
        for c in 0..2 {
            assert!(t.gain_db[c].abs() <= 0.2 + 1e-6);
            for f in t.eq[c].f {
                assert!((f - 1.0).abs() < 0.05, "{f}");
            }
        }
    }
    // Off: every unit is the same.
    v[TOLERANCE] = 0.0;
    let d = run(&v, &x);
    v[UNIT] = 37.0;
    let e = run(&v, &x);
    assert_eq!(d, e);
}

#[test]
fn a_new_instance_takes_a_unit_and_keeps_a_saved_one() {
    let shared = niruaudio::plugin::new_shared::<NiruStrip>();
    assert_eq!(shared.get(UNIT), 0.0);
    let _p = NiruStrip::new(SR, 512, shared.clone());
    // The parameter stays on Auto: a plugin never changes its own params.
    assert_eq!(shared.get(UNIT), 0.0);
    let u = shared.data_get(0);
    assert!((1..=99).contains(&(u & UNIT_MASK)), "{u}");
    // A new instance has the pushed Drive curve.
    assert!(u & CURVE_PUSHED != 0, "{u}");
    assert!(!shared.modified());
    // A saved unit stays.
    let shared = niruaudio::plugin::new_shared::<NiruStrip>();
    shared.data_set(0, 37);
    let _p = NiruStrip::new(SR, 512, shared.clone());
    assert_eq!(shared.data_get(0), 37);
    // The Unit knob is per channel too.
    assert!(PARAMS[UNIT].keep);
    // It is saved with the project.
    let state = niruaudio::plugin::save_state::<NiruStrip>(&shared);
    assert!(state.contains("data = \"00000025\""), "{state}");
}

// ------------------------------------------------------------- switching

#[test]
fn switching_models_does_not_click() {
    let x = sine(220.0, 0.3, 2.0, SR);
    let mut v = colour(0, 50.0);
    let (mut p, s) = plugin(SR, &v);
    let mut out = Vec::new();
    for (k, chunk) in x.chunks(512).enumerate() {
        if k % 10 == 9 {
            v[MODEL] = ((v[MODEL] as usize + 1) % MODELS.len()) as f32;
            v[MODE] = ((v[MODE] as usize + 1) % MODES.len()) as f32;
            v[QUALITY] = 1.0 - v[QUALITY];
            v[ORDER] = 1.0 - v[ORDER];
        }
        let (a, _) = run_st(&mut p, &s, &v, chunk, chunk, 512);
        out.extend(a);
    }
    // No jump larger than the sine's own steepest step and a margin.
    let step = TAU * 220.0 / SR * 0.3;
    let worst = out
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < step * 2.0, "{worst} vs {step}");
}

// ------------------------------------------------------------- presets

#[test]
fn factory_presets_are_complete_and_unique() {
    assert!((36..=46).contains(&FACTORY.len()), "{}", FACTORY.len());
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        assert!(!text.contains('\u{2013}') && !text.contains('\u{2014}'));
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
        assert!(p.tags_given, "{} has tags", p.name);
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
                assert_ne!(i, UNIT, "{}: the unit belongs to the channel", p.name);
                let v = v.trim().trim_matches('"');
                let x = PARAMS[i]
                    .parse(v)
                    .unwrap_or_else(|| panic!("{}: {k} = {v}", p.name));
                assert!(
                    x >= PARAMS[i].min
                        && x <= PARAMS[i].max
                        && (x - v.parse::<f32>().unwrap_or(x)).abs() < 1e-4,
                    "{}: {k} = {v} out of range",
                    p.name
                );
            }
        }
    }
}

/// No brand or product names anywhere the owner's users read.
#[test]
fn no_brand_names() {
    const BANNED: &[&str] = &[
        "neve",
        "ssl",
        "solid state logic",
        "api ",
        "helios",
        "emi",
        "trident",
        "harrison",
        "pultec",
        "fairchild",
        "studer",
        "mci",
        "soundcraft",
        "teac",
        "tascam",
        "mackie",
        "la-2a",
        "1176",
        "tg12345",
        "abbey",
    ];
    let mut texts: Vec<String> = FACTORY.iter().map(|s| s.to_lowercase()).collect();
    for m in models::MODELS_TABLE.iter() {
        texts.push(format!("{} {} {}", m.name, m.era, m.desc).to_lowercase());
    }
    for p in PARAMS.iter() {
        texts.push(format!("{} {} {}", p.name, p.short, p.help).to_lowercase());
    }
    texts.push(include_str!("../NOTES.md").to_lowercase());
    for t in &texts {
        for b in BANNED {
            let hit = t.match_indices(b).any(|(i, _)| {
                let before = t[..i].chars().last().map(|c| c.is_alphanumeric());
                let after = t[i + b.len()..].chars().next().map(|c| c.is_alphanumeric());
                before != Some(true) && (b.ends_with(' ') || after != Some(true))
            });
            assert!(!hit, "'{b}' in: {}", &t[..t.len().min(120)]);
        }
        assert!(
            !t.contains('\u{2013}') && !t.contains('\u{2014}'),
            "long dash"
        );
    }
}

/// The level of preset `i` on the material, against the material through
/// the preset's own high- and low-pass only (a vocal preset's low cut
/// takes away bass the voice never had: that is not a level change).
fn preset_level(i: usize, x: &[f32]) -> (f32, Vec<f32>) {
    let v = preset(i);
    let y = run(&v, x);
    let mut f = clean();
    f[MODEL] = v[MODEL];
    f[HPF] = v[HPF];
    f[LPF] = v[LPF];
    let r = run(&f, x);
    let from = 48000;
    (level_db(&r[from..], &y[from..]), y)
}

#[test]
fn presets_are_level_matched_and_distinct() {
    let x = material(4.0);
    let from = 48000;
    let mut bad = Vec::new();
    let mut seen: Vec<(String, Vec<f32>)> = Vec::new();
    for i in 0..FACTORY.len() {
        let (lv, y) = preset_level(i, &x);
        if lv.abs() > 1.0 {
            bad.push(format!("{}: {lv:+.2} dB", preset_name(i)));
        }
        // Distinct: the difference to every other preset is audible.
        for (other, o) in &seen {
            let d = rms(&y[from..]
                .iter()
                .zip(&o[from..])
                .map(|(a, b)| a - b)
                .collect::<Vec<_>>());
            let rel = gain_to_db(d / rms(&y[from..]));
            assert!(
                rel > -30.0,
                "{} and {other} are too alike ({rel} dB)",
                preset_name(i)
            );
        }
        // Init is the neutral start: a gentle preset may resemble it.
        if i > 0 {
            seen.push((preset_name(i), y));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Prints the level of every preset on the material (for trimming).
#[test]
#[ignore]
fn preset_levels() {
    let x = material(4.0);
    for i in 0..FACTORY.len() {
        println!("LEVEL {} {:+.2}", preset_name(i), preset_level(i, &x).0);
    }
}

// ------------------------------------------------------------- editor

#[test]
fn every_parameter_is_on_the_editor() {
    let spec = editor_spec();
    let mut used = [false; COUNT];
    for w in &spec.widgets {
        match w {
            niruaudio::gui::Widget::Knob { param, .. }
            | niruaudio::gui::Widget::Switch { param, .. }
            | niruaudio::gui::Widget::Toggle { param, .. } => used[*param] = true,
            _ => {}
        }
    }
    for (i, u) in used.iter().enumerate() {
        assert!(*u, "{} is not on the editor", PARAMS[i].key);
    }
    // Knobs do not overlap each other (label above, value below).
    let rects: Vec<(usize, niruaudio::gui::canvas::R)> = spec
        .widgets
        .iter()
        .filter_map(|w| match w {
            niruaudio::gui::Widget::Knob {
                param, x, y, size, ..
            } => Some((
                *param,
                niruaudio::gui::canvas::R::new(x - 24.0, y - size * 0.5 - 17.0, 48.0, size + 39.0),
            )),
            niruaudio::gui::Widget::Toggle { param, rect, .. }
            | niruaudio::gui::Widget::Switch { param, rect, .. } => Some((*param, *rect)),
            _ => None,
        })
        .collect();
    for (i, (pa, a)) in rects.iter().enumerate() {
        assert!(
            a.right() <= WIDTH && a.bottom() <= HEIGHT,
            "{}",
            PARAMS[*pa].key
        );
        for (pb, b) in rects.iter().skip(i + 1) {
            assert!(
                !a.intersects(b),
                "{} overlaps {}",
                PARAMS[*pa].key,
                PARAMS[*pb].key
            );
        }
    }
}

// ------------------------------------------------------------- cost

#[test]
fn cost_is_low() {
    // A full channel: drive, filters, four EQ bands, compressor, gate,
    // tolerance, noise (Follow), on music-like material.
    let x = material(2.0);
    for q in [0.0, 1.0] {
        for m in [0usize, 3, 7] {
            let mut v = preset(12);
            v[MODEL] = m as f32;
            v[GATE] = -60.0;
            v[NOISE] = 0.0;
            v[QUALITY] = q;
            let (mut p, s) = plugin(SR, &v);
            let mut best = f64::MAX;
            for _ in 0..12 {
                let t0 = thread_cpu_ns();
                run_st(&mut p, &s, &v, &x, &x, 256);
                best = best.min((thread_cpu_ns() - t0) as f64 * 1e-9);
            }
            let share = best / 2.0 * 100.0;
            eprintln!(
                "NIRUSTRIP {} {}x everything on: {share:.2} % of a core at 48 kHz stereo",
                MODELS[m],
                if q == 0.0 { 2 } else { 4 }
            );
            if !cfg!(debug_assertions) && thread_cpu_ns() > 0 {
                assert!(share < 2.0, "{share} % of a core");
            }
        }
    }
}

// ------------------------------------------------------------- console

/// Renders `x` through the plugin with saved data word `word` (None: a
/// new instance's own).
fn run_word(v: &[f32], x: &[f32], word: Option<u32>) -> Vec<f32> {
    let (mut p, sh) = plugin(SR, v);
    if let Some(w) = word {
        sh.data_set(0, w);
    }
    run_st(&mut p, &sh, v, x, x, 512).0
}

/// A state saved before nirux-audio 0.41.0 (no CURVE_PUSHED) renders
/// bit-identical to the old curve: checked once against the 0.40.1
/// build (Drive 80, unit 7, this material: hash 2fa4bc297079dd51 on both).
#[test]
fn a_state_saved_before_the_push_keeps_the_old_curve() {
    let mut v = strip_default();
    v[UNIT] = 0.0;
    v[DRIVE] = 80.0;
    let x: Vec<f32> = material(1.0);
    // The old code path: the engine without the push, same blocks.
    let mut e = engine::Engine::new(SR, 7);
    assert!(!e.push);
    let (mut l, mut r) = (x.clone(), x.clone());
    {
        let _g = niruaudio::dsp::DenormalGuard::new();
        let mut s = 0;
        while s < l.len() {
            let end = (s + 512).min(l.len());
            e.process(&v, &mut l[s..end], &mut r[s..end], None);
            s = end;
        }
    }
    // A state saved before 0.41.0: unit 7, no flag: bit-identical.
    let old = run_word(&v, &x, Some(7));
    assert!(old == l, "an old state must sound exactly as before");
    // A loaded state replaces the word: the flag goes with it.
    let (mut p, sh) = plugin(SR, &v);
    assert!(sh.data_get(0) & CURVE_PUSHED != 0);
    sh.set_data_hex("00000007");
    assert_eq!(run_st(&mut p, &sh, &v, &x, &x, 512).0, l);
    // A new instance (and a state saved from one) has the pushed curve.
    let new = run_word(&v, &x, Some(7 | CURVE_PUSHED));
    assert!(new != l);
    let fresh = run_word(&v, &x, None);
    assert!(fresh != l);
    let t_old = thd(&run_word(&v, &bin_tone(KB, db_to_gain(-18.0)), Some(7)), KB).0;
    let t_new = thd(
        &run_word(&v, &bin_tone(KB, db_to_gain(-18.0)), Some(7 | CURVE_PUSHED)),
        KB,
    )
    .0;
    assert!(t_new > t_old + 4.0, "old {t_old} new {t_new}");
}

/// Full-range material: the mix material plus bright noise and a hat.
fn material_full(secs: f32) -> Vec<f32> {
    let mut x = material(secs);
    let mut noise = Noise::new(23);
    let beat = (SR * 0.125) as usize;
    let mut env = 0.0f32;
    let mut prev = 0.0f32;
    for (i, s) in x.iter_mut().enumerate() {
        if i % beat == 0 {
            env = 0.5;
        }
        env *= 0.9990;
        let w = noise.next();
        let hp = w - prev;
        prev = w;
        let t = i as f32 / SR;
        let air = 0.02 * (TAU * 5200.0 * t).sin() + 0.015 * (TAU * 9100.0 * t).sin();
        *s += 0.08 * w + env * hp * 0.25 + air;
    }
    x
}

fn strip_default() -> Vec<f32> {
    let mut v = defaults();
    v[UNIT] = 7.0;
    v
}

/// The change a setting makes against the strip's defaults: the level
/// and the RMS of the difference, both relative to the reference (dB).
fn change(x: &[f32], set: &dyn Fn(&mut Vec<f32>)) -> (f32, f32) {
    let r = run(&strip_default(), x);
    let mut v = strip_default();
    set(&mut v);
    let y = run(&v, x);
    let from = 24000;
    let d: Vec<f32> = y[from..]
        .iter()
        .zip(&r[from..])
        .map(|(a, b)| a - b)
        .collect();
    (
        level_db(&r[from..], &y[from..]),
        gain_to_db(rms(&d) / rms(&r[from..]).max(1e-12)),
    )
}

/// Prints what each console knob does to real material (the console's
/// measurements, before and after a change).
#[test]
#[ignore]
fn console_measurements() {
    let x = material(3.0);
    let f = material_full(3.0);
    println!(
        "material {:.1} dBFS RMS, full {:.1} dBFS RMS",
        gain_to_db(rms(&x)),
        gain_to_db(rms(&f))
    );
    type Case = (&'static str, Box<dyn Fn(&mut Vec<f32>)>);
    let cases: Vec<Case> = vec![
        (
            "thresh -30 ratio 8, comp out",
            Box::new(|v| {
                v[THRESHOLD] = -30.0;
                v[RATIO] = 8.0;
            }),
        ),
        (
            "thresh -30 ratio 8, comp in",
            Box::new(|v| {
                v[THRESHOLD] = -30.0;
                v[RATIO] = 8.0;
                v[COMP_IN] = 1.0;
            }),
        ),
        ("input +12, auto on", Box::new(|v| v[INPUT] = 12.0)),
        (
            "input +12, auto off",
            Box::new(|v| {
                v[INPUT] = 12.0;
                v[AUTO_GAIN] = 0.0;
            }),
        ),
        ("drive 0", Box::new(|v| v[DRIVE] = 0.0)),
        ("drive 60", Box::new(|v| v[DRIVE] = 60.0)),
        ("drive 80", Box::new(|v| v[DRIVE] = 80.0)),
        ("drive 100", Box::new(|v| v[DRIVE] = 100.0)),
        (
            "drive 100 input +12",
            Box::new(|v| {
                v[DRIVE] = 100.0;
                v[INPUT] = 12.0;
            }),
        ),
        ("hpf 200", Box::new(|v| v[HPF] = 200.0)),
        ("low +6", Box::new(|v| v[LOW_GAIN] = 6.0)),
        ("lomid +6", Box::new(|v| v[LM_GAIN] = 6.0)),
        ("himid +6", Box::new(|v| v[HM_GAIN] = 6.0)),
        ("high +6", Box::new(|v| v[HIGH_GAIN] = 6.0)),
        ("gate -30", Box::new(|v| v[GATE] = -30.0)),
    ];
    for (name, set) in &cases {
        let (l, c) = change(&x, set.as_ref());
        let (lf, cf) = change(&f, set.as_ref());
        println!(
            "CASE {name:30} level {l:+6.2} change {c:+7.1} | full level {lf:+6.2} change {cf:+7.1}"
        );
    }
    for m in 1..MODELS.len() {
        let (l, c) = change(&x, &|v: &mut Vec<f32>| v[MODEL] = m as f32);
        println!("MODEL {:8} level {l:+6.2} change {c:+7.1}", MODELS[m]);
    }
    for lvl in [-18.0f32, -6.0] {
        for d in [0.0f32, 30.0, 50.0, 60.0, 80.0, 100.0] {
            let mut v = strip_default();
            v[DRIVE] = d;
            let t = thd(&run(&v, &bin_tone(KB, db_to_gain(lvl))), KB).0;
            v[INPUT] = 12.0;
            let t12 = thd(&run(&v, &bin_tone(KB, db_to_gain(lvl))), KB).0;
            println!("THD {lvl} dBFS drive {d:5}: {t:7.1} dB, input +12: {t12:7.1} dB");
        }
    }
}
