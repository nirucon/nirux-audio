//! 0.21: the Spectral Freeze FX slot spreads its FFT frames over the
//! blocks of a hop (one stage at a time), so a 64-sample block never
//! carries a whole 2048-point frame of both sides.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::tests::instance;
use crate::tests_fix::patch;
use niruaudio::engines::dark::modules::spectral::Spectral;
use niruaudio::engines::dark::modules::{Ctl, Module};
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;

fn host(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        ..Default::default()
    }
}

fn chord() -> Vec<Note> {
    [48u8, 55, 60, 63, 67]
        .iter()
        .map(|k| Note {
            offset: 0,
            kind: NoteKind::On {
                key: *k,
                velocity: 0.8,
            },
            channel: 0,
        })
        .collect()
}

/// Per-block cost of `secs` of a factory patch holding a chord, in 64
/// sample blocks: (p50, p99, max) in percent of the block's real time.
fn patch_block_cost(name: &str, secs: f64) -> (f64, f64, f64) {
    let mut p = instance(SR);
    let v = patch(&p, name);
    let bpm = v[TEMPO] as f64;
    let n = (secs * SR as f64) as usize;
    let mut l = vec![0.0f32; 64];
    let mut r = vec![0.0f32; 64];
    let mut times = Vec::with_capacity(n / 64 + 1);
    let ev = chord();
    let mut pos = 0;
    while pos < n {
        let e: &[Note] = if pos == 0 { &ev } else { &[] };
        let t = host(bpm, pos as f64 / SR as f64 * bpm / 60.0);
        let t0 = std::time::Instant::now();
        p.damb.process(&v, &t, e, &mut l, &mut r, &mut []);
        times.push(t0.elapsed().as_secs_f64());
        pos += 64;
    }
    // The first seconds (rooms being made, notes starting) aside.
    stats(&times[times.len() / 4..], 64)
}

fn stats(times: &[f64], block: usize) -> (f64, f64, f64) {
    let mut t = times.to_vec();
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let real = block as f64 / SR as f64;
    let pct = |q: f64| t[((t.len() - 1) as f64 * q) as usize] / real * 100.0;
    (pct(0.5), pct(0.99), t[t.len() - 1] / real * 100.0)
}

/// A Spectral Freeze as the channel FX uses it, on a noisy chord.
fn module_block_cost(spread: bool, secs: f64) -> (f64, f64, f64) {
    let mut m = if spread {
        Spectral::new_spread(SR, 7)
    } else {
        Spectral::new(SR, 7)
    };
    m.set(&Ctl {
        a: 0.6,
        b: 0.3,
        c: 0.3,
        d: 0.4,
        ..Default::default()
    });
    let n = (secs * SR as f64) as usize;
    let mut times = Vec::with_capacity(n / 64 + 1);
    let mut l = vec![0.0f32; 64];
    let mut r = vec![0.0f32; 64];
    let mut i = 0usize;
    while i < n {
        for k in 0..64 {
            let t = (i + k) as f32 / SR;
            l[k] = 0.2 * (t * 220.0 * std::f32::consts::TAU).sin();
            r[k] = 0.2 * (t * 330.0 * std::f32::consts::TAU).sin();
        }
        let t0 = std::time::Instant::now();
        m.process(&mut l, &mut r);
        times.push(t0.elapsed().as_secs_f64());
        i += 64;
    }
    stats(&times[times.len() / 4..], 64)
}

/// The numbers for the notes (`cargo test --release -p nirudamb
/// spectral_cost_numbers -- --ignored --nocapture`).
#[test]
#[ignore]
fn spectral_cost_numbers() {
    for round in 0..3 {
        let (a, b, c) = patch_block_cost("Frozen Hymn", 20.0);
        eprintln!("round {round} Frozen Hymn 64: p50 {a:.1} % p99 {b:.1} % max {c:.1} %");
        for spread in [false, true] {
            let (a, b, c) = module_block_cost(spread, 20.0);
            eprintln!(
                "round {round} module spread={spread} 64: p50 {a:.2} % p99 {b:.2} % max {c:.2} %"
            );
        }
    }
}

/// An input that moves (two tones and a little noise) and controls that
/// change every block, as the FX slot's smoothing does.
fn drive(m: &mut Spectral, block: usize, n: usize, seed: u32) -> (Vec<f32>, Vec<f32>, u32) {
    let mut ol = Vec::with_capacity(n);
    let mut or = Vec::with_capacity(n);
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut x = seed | 1;
    let mut most = 0;
    let mut i = 0usize;
    while i < n {
        let k = i / block;
        m.set(&Ctl {
            a: 0.2 + 0.7 * ((k as f32 * 0.01).sin() * 0.5 + 0.5),
            b: 0.3 + 0.2 * (k as f32 * 0.013).cos(),
            c: 0.25,
            d: 0.3 + 0.4 * ((k / 40) % 2) as f32,
            ..Default::default()
        });
        for j in 0..block {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let t = (i + j) as f32 / SR;
            let nz = (x as f32 / u32::MAX as f32 - 0.5) * 0.02;
            l[j] = 0.2 * (t * 220.0 * std::f32::consts::TAU).sin() + nz;
            r[j] = 0.2 * (t * 331.0 * std::f32::consts::TAU).sin() - nz;
        }
        m.process(&mut l, &mut r);
        most = most.max(m.last_ffts());
        ol.extend_from_slice(&l);
        or.extend_from_slice(&r);
        i += block;
    }
    (ol, or, most)
}

#[test]
fn spread_spectral_is_the_plain_one_a_hop_late_bit_for_bit() {
    use niruaudio::engines::dark::modules::spectral::SPREAD_DELAY;
    for block in [64usize, 37, 512] {
        let n = 48000 * 3;
        let (pl, pr, _) = drive(&mut Spectral::new(SR, 7), block, n, 99);
        let (sl, sr, _) = drive(&mut Spectral::new_spread(SR, 7), block, n, 99);
        assert!(sl[..SPREAD_DELAY].iter().all(|x| *x == 0.0));
        for i in 0..n - SPREAD_DELAY {
            assert_eq!(
                (
                    sl[i + SPREAD_DELAY].to_bits(),
                    sr[i + SPREAD_DELAY].to_bits()
                ),
                (pl[i].to_bits(), pr[i].to_bits()),
                "block {block} sample {i}"
            );
        }
        assert!(pl.iter().any(|x| x.abs() > 0.01), "it sounds");
    }
}

#[test]
fn spread_spectral_does_at_most_one_fft_a_small_block() {
    for block in [16usize, 32, 64] {
        let (_, _, plain) = drive(&mut Spectral::new(SR, 3), block, 48000, 5);
        let (_, _, spread) = drive(&mut Spectral::new_spread(SR, 3), block, 48000, 5);
        // The plain module does both sides' forward and inverse FFTs in
        // the block that ends a hop; spread, one FFT at most.
        assert_eq!(plain, 4, "block {block}");
        assert_eq!(spread, 1, "block {block}");
    }
}

#[test]
fn spread_spectral_reset_and_clear_start_afresh() {
    let mut a = Spectral::new_spread(SR, 11);
    let (x, _, _) = drive(&mut a, 64, 24000, 1);
    a.reset();
    let mut pos = 0;
    assert!(a.clear(&mut pos, usize::MAX));
    let (y, _, _) = drive(&mut a, 64, 24000, 1);
    let mut b = Spectral::new_spread(SR, 11);
    let (z, _, _) = drive(&mut b, 64, 24000, 1);
    // The phases and held magnitudes keep their state across a reset (as
    // in the plain module), the rings start empty: the start is silent
    // until the first frame (a hop in) plus the spread delay.
    assert!(y[..512 + 512].iter().all(|v| *v == 0.0));
    assert!(z[..512 + 512].iter().all(|v| *v == 0.0));
    assert!(x.iter().all(|v| v.is_finite()) && y.iter().all(|v| v.is_finite()));
}
