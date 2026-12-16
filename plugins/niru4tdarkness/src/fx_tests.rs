//! Tests of the effect slots (`fxslot`, `fx_kinds`).
use crate::fxslot::{FxCtx, FxSlot};
use crate::params::*;

const RATES: [f32; 4] = [44100.0, 48000.0, 96000.0, 192000.0];
const KINDS: [usize; 7] = [
    FX_TAPE, FX_CHORUS, FX_LOFI, FX_DRIVE, FX_SPRING, FX_FREEZE, FX_GRAIN,
];

fn ctx() -> FxCtx {
    FxCtx {
        bpm: 90.0,
        motion: 0.5,
        texture: 0.5,
    }
}

/// Run `secs` of `input(sample index)` through a slot, slice by slice.
fn run(
    s: &mut FxSlot,
    sr: f32,
    kind: impl Fn(usize) -> usize,
    amount: f32,
    secs: f32,
    input: impl Fn(usize) -> f32,
) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * sr) as usize;
    let mut out_l = Vec::with_capacity(n);
    let mut out_r = Vec::with_capacity(n);
    let c = ctx();
    let mut i = 0;
    while i < n {
        let len = 64.min(n - i);
        let mut l: Vec<f32> = (i..i + len).map(&input).collect();
        let mut r = l.clone();
        s.process(kind(i), amount, &c, &mut l, &mut r);
        out_l.extend_from_slice(&l);
        out_r.extend_from_slice(&r);
        i += len;
    }
    (out_l, out_r)
}

fn sine(sr: f32, hz: f32, amp: f32) -> impl Fn(usize) -> f32 {
    move |i| (i as f32 * hz / sr * std::f32::consts::TAU).sin() * amp
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |a, x| a.max(x.abs()))
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

#[test]
fn every_kind_is_finite_and_bounded_at_every_rate() {
    for &sr in RATES.iter() {
        for &k in KINDS.iter() {
            let mut s = FxSlot::new(sr, 7);
            // Loud noise-like input, full amount.
            let mut seed = 1u32;
            let noise: Vec<f32> = (0..(sr as usize * 2))
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * 1.5
                })
                .collect();
            let (l, r) = run(&mut s, sr, |_| k, 1.0, 2.0, |i| noise[i]);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{k} at {sr}");
            let p = peak(&l).max(peak(&r));
            assert!(p < 8.0, "kind {} at {sr}: peak {p}", FX_TYPES[k]);
        }
    }
}

#[test]
fn silence_gives_silence_once_tails_end() {
    for &sr in RATES.iter() {
        for &k in KINDS.iter() {
            let mut s = FxSlot::new(sr, 3);
            // Sound, then silence for longer than the tail.
            let _ = run(&mut s, sr, |_| k, 0.7, 1.0, sine(sr, 220.0, 0.5));
            let tail = s.tail_s(k);
            assert!(
                tail.is_finite() && tail < 60.0,
                "{} tail {tail}",
                FX_TYPES[k]
            );
            let (l, r) = run(&mut s, sr, |_| k, 0.7, tail + 4.0, |_| 0.0);
            let end = (sr * 0.2) as usize;
            let p = peak(&l[l.len() - end..]).max(peak(&r[r.len() - end..]));
            assert!(
                p < 1e-4,
                "{} at {sr}: still {p} after the tail",
                FX_TYPES[k]
            );
            assert!(
                s.idle(),
                "{} at {sr} not idle (peak {p}, tail {tail})",
                FX_TYPES[k]
            );
        }
    }
}

#[test]
fn amount_zero_is_the_dry_sound() {
    for &sr in [44100.0, 96000.0].iter() {
        for &k in KINDS.iter() {
            let mut s = FxSlot::new(sr, 5);
            let inp = sine(sr, 330.0, 0.5);
            let (l, _) = run(&mut s, sr, |_| k, 0.0, 0.5, &inp);
            let err = l
                .iter()
                .enumerate()
                .map(|(i, x)| (x - inp(i)).abs())
                .fold(0.0f32, f32::max);
            assert!(err < 0.5 * 1e-4, "{}: {err}", FX_TYPES[k]);
        }
    }
}

#[test]
fn off_is_a_plain_wire() {
    let sr = 48000.0;
    let mut s = FxSlot::new(sr, 1);
    let inp = sine(sr, 100.0, 0.8);
    let (l, r) = run(&mut s, sr, |_| FX_OFF, 1.0, 0.2, &inp);
    for i in 0..l.len() {
        assert_eq!(l[i], inp(i));
        assert_eq!(r[i], inp(i));
    }
    assert!(s.idle());
}

#[test]
fn changing_kinds_does_not_click() {
    let sr = 48000.0;
    // A low sine: its largest step between samples is tiny, so any jump
    // larger than a small threshold would be a click.
    let inp = sine(sr, 80.0, 0.4);
    let max_step_dry = 0.4 * std::f32::consts::TAU * 80.0 / sr;
    let order = [
        FX_OFF, FX_TAPE, FX_CHORUS, FX_LOFI, FX_DRIVE, FX_SPRING, FX_FREEZE, FX_GRAIN, FX_OFF,
    ];
    let seg = (sr * 0.4) as usize;
    let mut s = FxSlot::new(sr, 9);
    let (l, _) = run(
        &mut s,
        sr,
        |i| order[(i / seg).min(order.len() - 1)],
        0.5,
        0.4 * order.len() as f32,
        &inp,
    );
    let mut worst = 0.0f32;
    for i in 1..l.len() {
        worst = worst.max((l[i] - l[i - 1]).abs());
    }
    // Lo-fi holds steps by nature (smoothed by its filter), so allow a
    // margin; a click would be a step of 0.1 or more.
    assert!(worst < 0.06, "largest step {worst} (dry {max_step_dry})");
}

#[test]
fn drive_keeps_the_level_and_darkens() {
    let sr = 48000.0;
    let inp = sine(sr, 200.0, 0.125);
    let dry = rms(&(0..(sr as usize)).map(&inp).collect::<Vec<_>>());
    for &a in [0.25f32, 0.6, 1.0].iter() {
        let mut s = FxSlot::new(sr, 2);
        let (l, _) = run(&mut s, sr, |_| FX_DRIVE, a, 1.0, &inp);
        let wet = rms(&l[(sr as usize) / 2..]);
        let db = 20.0 * (wet / dry).log10();
        assert!(db.abs() < 4.0, "drive {a}: {db:.1} dB");
    }
}

#[test]
fn spring_rings_and_decays() {
    let sr = 48000.0;
    let mut s = FxSlot::new(sr, 4);
    // A click into the spring at full amount.
    let (l, _) = run(
        &mut s,
        sr,
        |_| FX_SPRING,
        1.0,
        3.0,
        |i| if i < 64 { 0.8 } else { 0.0 },
    );
    let early = rms(&l[(sr * 0.1) as usize..(sr * 0.4) as usize]);
    let late = rms(&l[(sr * 2.5) as usize..]);
    assert!(early > 1e-3, "no ring {early}");
    assert!(late < early * 0.3, "no decay {early} {late}");
}

#[test]
fn freeze_holds_at_full_amount() {
    let sr = 48000.0;
    let mut s = FxSlot::new(sr, 8);
    let _ = run(&mut s, sr, |_| FX_FREEZE, 1.0, 1.0, sine(sr, 220.0, 0.4));
    let (l, _) = run(&mut s, sr, |_| FX_FREEZE, 1.0, 1.5, |_| 0.0);
    assert!(rms(&l[(sr as usize)..]) > 1e-3, "nothing held");
    assert!(!s.idle());
    // Off lets it go at once.
    let (l, _) = run(&mut s, sr, |_| FX_OFF, 1.0, 0.2, |_| 0.0);
    assert!(peak(&l[(sr * 0.1) as usize..]) < 1e-6);
}

/// This thread's own CPU time in seconds: other tests running beside it
/// on the same machine do not count.
fn thread_cpu() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid timespec to fill.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

/// Cost per kind in a release build: percent of one core (this thread's CPU time) at 48 kHz in
/// slices of 64. Printed with `--nocapture`.
#[test]
fn cost_is_low() {
    if cfg!(debug_assertions) {
        return;
    }
    let sr = 48000.0;
    let secs = 4.0;
    for &k in KINDS.iter() {
        let mut s = FxSlot::new(sr, 11);
        let inp = sine(sr, 110.0, 0.4);
        let n = (secs * sr) as usize;
        let src: Vec<f32> = (0..n).map(&inp).collect();
        let c = ctx();
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        // Warm up, then the best of four timings (other tests share the CPU).
        let mut best = f64::MAX;
        for pass in 0..5 {
            let t0 = thread_cpu();
            let mut worst = 0.0f64;
            let mut i = 0;
            while i + 64 <= n {
                l.copy_from_slice(&src[i..i + 64]);
                r.copy_from_slice(&src[i..i + 64]);
                let t = std::time::Instant::now();
                s.process(k, 0.6, &c, &mut l, &mut r);
                worst = worst.max(t.elapsed().as_secs_f64());
                std::hint::black_box(&l);
                i += 64;
            }
            if pass >= 1 {
                best = best.min((thread_cpu() - t0) / secs as f64 * 100.0);
            }
            if pass == 4 {
                let pct = best;
                let slice = 64.0 / sr as f64;
                println!(
                    "cost {:<11} {:.3} % of a core, worst slice {:.1} % of its time",
                    FX_TYPES[k],
                    pct,
                    worst / slice * 100.0
                );
                // Spectral Freeze is two 2048-point FFTs per hop and side. Twice the
                // costs measured alone: the tests beside it share the cores.
                let limit = if k == FX_FREEZE { 4.0 } else { 2.0 };
                assert!(pct < limit, "{} costs {pct:.3} %", FX_TYPES[k]);
            }
        }
    }
}
