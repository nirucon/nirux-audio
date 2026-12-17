//! Measure every model dry (one hit, velocity 0.8, knobs at noon): its
//! loudest 3 s (LUFS), peak, how long it rings and its treble and sub
//! shares. `--trim` prints the TRIM table that brings them to one level.
//!   cargo run --release -p nirupulse --example models [-- --trim]
use niruaudio::engines::beat::inst::Inst;
use nirupulse::models::*;

const SR: f32 = 48000.0;
const TARGET: f32 = -16.0;
/// No trim lifts a peak past this.
const PEAK_MAX: f32 = 1.25;

fn main() {
    let trim = std::env::args().any(|a| a == "--trim");
    let mut out = Vec::new();
    for (m, name) in MODEL_NAMES.iter().enumerate() {
        let mut i = Inst::new(SR, 1);
        strike(
            &mut i,
            m,
            &Strike {
                tune: 1.0,
                decay: 1.0,
                tone: 0.5,
                hard: 0.8,
                gain: 0.8f32.powf(1.6),
                seed: 7,
            },
            SR,
        );
        let mut x = vec![0.0f32; (SR * 12.0) as usize];
        i.render(&mut x, &[]);
        let mut meter = nirumasterlab_core::loudness::Meter::new(SR, 2);
        meter.set_true_peak(false);
        meter.process(&x, &x);
        let st = meter.max_momentary();
        let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        let pk_at = x.iter().position(|v| v.abs() >= peak * 0.999).unwrap_or(0);
        let end = x.iter().rposition(|v| v.abs() > peak * 0.001).unwrap_or(0);
        let (hi, lo) = bands_of(&x);
        println!(
            "{:2} {:14} mom {:6.1} LUFS  peak {:6.1} dB at {:4.0} ms  rings {:5.2} s  >6k {:5.1} %  <40 {:5.1} %",
            m, name, st, 20.0 * peak.log10(), pk_at as f32 / SR * 1000.0, end as f32 / SR, hi * 100.0, lo * 100.0
        );
        out.push((st, peak));
    }
    if trim {
        println!("TRIM (relative to the current table) to {TARGET} LUFS:");
        let t: Vec<String> = out
            .iter()
            .map(|(st, pk)| format!("{:.3}", 10f32.powf((TARGET - st) / 20.0).min(PEAK_MAX / pk)))
            .collect();
        println!("[{}]", t.join(", "));
    }
}

fn bands_of(x: &[f32]) -> (f32, f32) {
    let c_hi = 1.0 - (-std::f32::consts::TAU * 6000.0 / SR).exp();
    let c_lo = 1.0 - (-std::f32::consts::TAU * 40.0 / SR).exp();
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let (mut eh, mut el, mut et) = (0.0f64, 0.0f64, 0.0f64);
    for &s in x {
        a += (s - a) * c_hi;
        b += (s - b) * c_lo;
        let h = s - a;
        eh += (h * h) as f64;
        el += (b * b) as f64;
        et += (s * s) as f64;
    }
    ((eh / et.max(1e-20)) as f32, (el / et.max(1e-20)) as f32)
}
