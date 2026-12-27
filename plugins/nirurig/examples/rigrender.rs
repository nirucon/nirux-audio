#![allow(clippy::needless_range_loop)]
//! Render NIRURIG preset files on a DI (for building and checking packs):
//!   cargo run --release -p nirurig --example rigrender -- [--bpm N] PRESET.toml IN.wav OUT.wav [TARGET_DBFS]
//! Packs come from $XDG_DATA_HOME/nirux-audio/packs (a pack needs its
//! pack.toml there, or its captures and IRs do not load). Every text slot a
//! preset carries is set (pack amps and cabs, NAM captures, RELIC captures,
//! GROTTO and IR space IRs). With `--bpm N` the host plays at N beats per
//! minute from the song's start (tempo synced pedals and the post delay
//! follow it); without it there is no host tempo (synced times play at
//! 120 bpm, as in a host that gives none). Prints RMS, the share
//! of energy above 8 kHz and below 60 Hz, and the spectral centroid of the
//! output; with TARGET_DBFS the output is scaled to that RMS and the gain
//! needed is printed (as an `output` change in dB).
use niruaudio::plugin::{new_shared, Context, Plugin, Transport};
use niruaudio::preset::parse_preset;
use nirurig::params::{PARAMS, PRESET_STRINGS, STRINGS};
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
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut bpm: Option<f64> = None;
    if let Some(i) = a.iter().position(|x| x == "--bpm") {
        let v = a.get(i + 1).and_then(|v| v.parse::<f64>().ok());
        match v {
            Some(v) if v > 0.0 => bpm = Some(v),
            _ => {
                eprintln!("--bpm needs a tempo, for example --bpm 120");
                std::process::exit(2);
            }
        }
        a.drain(i..i + 2);
    }
    if a.len() < 3 {
        eprintln!("usage: rigrender [--bpm N] PRESET.toml IN.wav OUT.wav [TARGET_DBFS]");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&a[0]).unwrap();
    let (sr, l_in, _) = niruaudio::rack::read_wav(Path::new(&a[1]));
    let shared = new_shared::<nirurig::NiruRig>();
    let mut p = nirurig::NiruRig::new_offline(sr, shared.clone());
    let pr = parse_preset(&PARAMS, &text, true);
    shared.apply(&pr.values, &pr.name, false);
    for &slot in PRESET_STRINGS {
        shared.set_string(slot, pr.string(STRINGS[slot]).unwrap_or(""));
    }
    let mut l = l_in.clone();
    let mut r = l_in.clone();
    let mut pos = 0usize;
    for (x, y) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        let transport = match bpm {
            Some(bpm) => Transport {
                offline: true,
                playing: true,
                tempo: bpm,
                beats: Some(pos as f64 / sr as f64 * bpm / 60.0),
                ..Transport::default()
            },
            None => Transport {
                offline: true,
                ..Transport::default()
            },
        };
        let ctx = Context {
            transport,
            shared: &shared,
            sample_rate: sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let values = shared.snapshot();
        p.process(&values, &ctx, x, y);
        pos += x.len();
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
