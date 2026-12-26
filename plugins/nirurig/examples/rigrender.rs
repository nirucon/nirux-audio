#![allow(clippy::needless_range_loop)]
//! Render NIRURIG preset files on a DI (for building and checking packs):
//!   cargo run --release -p nirurig --example rigrender -- PRESET.toml IN.wav OUT.wav [TARGET_DBFS]
//! Packs come from $XDG_DATA_HOME/nirux-audio/packs. Prints RMS, the share
//! of energy above 8 kHz and below 60 Hz, and the spectral centroid of the
//! output; with TARGET_DBFS the output is scaled to that RMS and the gain
//! needed is printed (as an `output` change in dB).
use niruaudio::plugin::{new_shared, Context, Plugin, Transport};
use niruaudio::preset::parse_preset;
use nirurig::params::{PARAMS, STR_PACK_AMP, STR_PACK_CAB};
use std::path::Path;

fn stats(sr: f32, x: &[f32]) -> (f32, f32, f32, f32) {
    let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt();
    // Band energies with a plain DFT over 8192-sample frames (Goertzel-free, via FFT).
    let n = 8192;
    let mut hi = 0f64;
    let mut lo = 0f64;
    let mut tot = 0f64;
    let mut cen = 0f64;
    let fft = niruaudio::dsp::fft::Fft::new(n);
    let mut buf = vec![niruaudio::dsp::fft::Complex::new(0.0, 0.0); n];
    let mut i = 0;
    while i + n <= x.len() {
        for k in 0..n {
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * k as f32 / n as f32).cos();
            buf[k] = niruaudio::dsp::fft::Complex::new(x[i + k] * w, 0.0);
        }
        fft.forward(&mut buf);
        for k in 1..n / 2 {
            let f = k as f32 * sr / n as f32;
            let e = (buf[k].re * buf[k].re + buf[k].im * buf[k].im) as f64;
            tot += e;
            cen += e * f as f64;
            if f > 8000.0 {
                hi += e;
            }
            if f < 60.0 {
                lo += e;
            }
        }
        i += n;
    }
    let db = |v: f64| 10.0 * (v.max(1e-20)).log10() as f32;
    (
        20.0 * (rms.max(1e-12)).log10() as f32,
        db(hi / tot.max(1e-20)),
        db(lo / tot.max(1e-20)),
        (cen / tot.max(1e-20)) as f32,
    )
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&a[0]).unwrap();
    let (sr, l_in, _) = niruaudio::rack::read_wav(Path::new(&a[1]));
    let shared = new_shared::<nirurig::NiruRig>();
    let mut p = nirurig::NiruRig::new_offline(sr, shared.clone());
    let pr = parse_preset(&PARAMS, &text, true);
    shared.apply(&pr.values, &pr.name, false);
    for (slot, key) in [(STR_PACK_AMP, "pack_amp"), (STR_PACK_CAB, "pack_cab")] {
        shared.set_string(slot, pr.string(key).unwrap_or(""));
    }
    let mut l = l_in.clone();
    let mut r = l_in.clone();
    let ctx = Context {
        transport: Transport {
            offline: true,
            ..Transport::default()
        },
        shared: &shared,
        sample_rate: sr,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    for (x, y) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        let values = shared.snapshot();
        p.process(&values, &ctx, x, y);
    }
    let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
    let (rms, hi, lo, cen) = stats(sr, &mono);
    let peak = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
    println!(
        "{}\trms {:6.1} dBFS\tpeak {:6.1}\t>8k {:6.1} dB\t<60 {:6.1} dB\tcentroid {:5.0} Hz",
        pr.name,
        rms,
        20.0 * peak.max(1e-9).log10(),
        hi,
        lo,
        cen
    );
    if let Some(t) = a.get(3) {
        let t: f32 = t.parse().unwrap();
        let g = 10f32.powf((t - rms) / 20.0);
        println!("\tgain to {t} dBFS: {:+.1} dB", t - rms);
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= g;
        }
    }
    niruaudio::rack::write_wav(Path::new(&a[2]), sr, l, r);
}
