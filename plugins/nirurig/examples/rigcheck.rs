#![allow(clippy::needless_range_loop)]
//! Check NIRURIG presets on a synthetic DI riff (for releases):
//!   cargo run --release -p nirurig --example rigcheck -- [-v] [--width100] [--dry] [--bass] PRESET.toml...
//! Prints, per preset: a hash of the stereo render (to prove that a change
//! leaves a preset bit identical), whether it plays DUAL, its stereo RMS
//! and the loss of a mono sum against stereo (dB, (L+R)/2 against the
//! power average of L and R; 0 when both sides are the same). Packs come
//! from $XDG_DATA_HOME/nirux-audio/packs, as in `rigrender`.
use niruaudio::plugin::{new_shared, Context, Plugin, Transport};
use niruaudio::preset::parse_preset;
use nirurig::params::{DUAL, PARAMS, PRESET_STRINGS, STRINGS};

const SR: f32 = 48000.0;

/// A deterministic plucked string (Karplus-Strong), like a DI guitar.
fn pluck(f: f32, secs: f32, seed: u32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let p = (SR / f).round() as usize;
    let mut s = seed.wrapping_mul(2654435761).max(1);
    let mut buf: Vec<f32> = (0..p)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect();
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    for _ in 0..n {
        let a = buf[i];
        let b = buf[(i + 1) % p];
        buf[i] = 0.4985 * (a + b);
        out.push(a);
        i = (i + 1) % p;
    }
    out
}

/// The tests' riff (low E, a power chord, an open A, a D) twice, then a
/// second of silence for the tails, peaking at -9 dBFS.
fn riff(octave: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let notes: [&[f32]; 4] = [
        &[82.41],
        &[82.41, 123.47, 164.81],
        &[110.0],
        &[146.83, 220.0],
    ];
    for _ in 0..2 {
        for (k, chord) in notes.iter().enumerate() {
            let mut seg = vec![0.0f32; (0.6 * SR) as usize];
            for (j, f) in chord.iter().enumerate() {
                for (s, v) in seg
                    .iter_mut()
                    .zip(pluck(*f * octave, 0.6, (k * 7 + j + 1) as u32))
                {
                    *s += v;
                }
            }
            out.extend(seg);
        }
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let g = 10f32.powf(-9.0 / 20.0) / peak;
    let mut out: Vec<f32> = out.iter().map(|v| v * g).collect();
    out.extend(std::iter::repeat_n(0.0, SR as usize));
    out
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--bass`: the riff an octave down.
    let di = riff(if args.iter().any(|a| a == "--bass") {
        0.5
    } else {
        1.0
    });
    // `--width100`: DUAL presets play at width 100 (the sides as the amps
    // make them, no widening), `-v`: the correlation of the sides.
    let w100 = args.iter().any(|a| a == "--width100" || a == "--dry");
    // `--dry`: the two sides only (width 100, no post effects, room or
    // loop pedals), where a misalignment shows undisguised.
    let dry = args.iter().any(|a| a == "--dry");
    let verbose = args.iter().any(|a| a == "-v");
    args.retain(|a| !matches!(a.as_str(), "--width100" | "--dry" | "--bass" | "-v"));
    for path in args {
        let Ok(text) = std::fs::read_to_string(&path) else {
            eprintln!("{path}: cannot read");
            continue;
        };
        let shared = new_shared::<nirurig::NiruRig>();
        let mut p = nirurig::NiruRig::new_offline(SR, shared.clone());
        let pr = parse_preset(&PARAMS, &text, true);
        shared.apply(&pr.values, &pr.name, false);
        if w100 {
            shared.set(nirurig::params::WIDTH, 100.0);
        }
        if dry {
            use nirurig::params::*;
            for i in [MOD_ON, DLY_ON, REV_ON, ROOM] {
                shared.set(i, 0.0);
            }
            for s in PRE_SLOTS..SLOTS {
                shared.set(slot_base(s) + S_ON, 0.0);
            }
        }
        for &slot in PRESET_STRINGS {
            shared.set_string(slot, pr.string(STRINGS[slot]).unwrap_or(""));
        }
        let mut l = di.clone();
        let mut r = di.clone();
        for (x, y) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            let ctx = Context {
                transport: Transport {
                    offline: true,
                    ..Transport::default()
                },
                shared: &shared,
                sample_rate: SR,
                notes: &[],
                block_offset: 0,
                sidechain: None,
            };
            let values = shared.snapshot();
            p.process(&values, &ctx, x, y);
        }
        // FNV-1a over the bits of both sides.
        let mut h: u64 = 0xcbf29ce484222325;
        for v in l.iter().chain(&r) {
            for b in v.to_bits().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
        let st = ((rms(&l).powi(2) + rms(&r).powi(2)) / 2.0).sqrt();
        let loss = 20.0 * (rms(&mono).max(1e-12) / st.max(1e-12)).log10();
        let dual = pr.values.get(DUAL).is_some_and(|d| *d > 0.5);
        // L against R: the correlation at no lag, and the lag (R later
        // than L, samples) and correlation where it is strongest.
        let corr = |lag: i32| {
            let (mut s, mut a, mut b) = (0f64, 0f64, 0f64);
            for i in 0..l.len() {
                let j = i as i32 + lag;
                if j < 0 || j as usize >= r.len() {
                    continue;
                }
                let (x, y) = (l[i] as f64, r[j as usize] as f64);
                s += x * y;
                a += x * x;
                b += y * y;
            }
            s / (a * b).sqrt().max(1e-20)
        };
        // Each side against the DI (both low-passed): the lag and sign of
        // the strongest match.
        let lp = |x: &[f32]| -> Vec<f32> {
            let k = 1.0 - (-2.0 * std::f32::consts::PI * 800.0 / SR).exp();
            let mut z = [0.0f32; 2];
            x.iter()
                .map(|v| {
                    z[0] += k * (v - z[0]);
                    z[1] += k * (z[0] - z[1]);
                    z[1]
                })
                .collect()
        };
        let probe = if dual && verbose {
            let d = lp(&di);
            let side = |y: &[f32]| {
                let y = lp(y);
                let mut best = (0i32, 0.0f64);
                for lag in -32..=96i32 {
                    let (mut s, mut a, mut b) = (0f64, 0f64, 0f64);
                    for i in 0..d.len() {
                        let j = i as i32 + lag;
                        if j < 0 || j as usize >= y.len() {
                            continue;
                        }
                        let (x, w) = (d[i] as f64, y[j as usize] as f64);
                        s += x * w;
                        a += x * x;
                        b += w * w;
                    }
                    let c = s / (a * b).sqrt().max(1e-20);
                    if c.abs() > best.1.abs() {
                        best = (lag, c);
                    }
                }
                best
            };
            let (a, b) = (side(&l), side(&r));
            format!(
                "\tL vs DI {:+.2} at {:+}\tR vs DI {:+.2} at {:+}",
                a.1, a.0, b.1, b.0
            )
        } else {
            String::new()
        };
        let extra = if dual && verbose {
            let mut best = (0, 0.0f64);
            for lag in -128..=128 {
                let c = corr(lag);
                if c.abs() > best.1.abs() {
                    best = (lag, c);
                }
            }
            format!(
                "\tcorr {:+.3}\tbest {:+.3} at {:+} samples{probe}",
                corr(0),
                best.1,
                best.0
            )
        } else {
            String::new()
        };
        println!(
            "{h:016x}\t{}\trms {:6.1}\tmono {:+5.2} dB{extra}\t{}",
            if dual { "DUAL" } else { "    " },
            20.0 * st.max(1e-12).log10(),
            loss,
            path
        );
    }
}
