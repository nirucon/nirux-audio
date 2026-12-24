//! 1.5.2 perf-dsp: per-plugin DSP fingerprints and times, to compare a
//! baseline (SSE2) build with an x86-64-v3 one, sample for sample.
//!
//! `cargo test --release --lib simd_tests -- --ignored --nocapture`
//! prints `FP slug hash us_per_s` for every plugin that loads on the
//! audio thread's terms (not `LOADS_IN_BACKGROUND`, whose timing would
//! make the renders differ run to run). Build once plain and once with
//! `RUSTFLAGS="-C target-cpu=x86-64-v3"` and compare the hashes.
use super::host::render;
use super::tests::{midi_clip, op, plain_project, tmp};
use crate::model::*;
use crate::ops::Op;

/// FNV-1a over the bits of both channels.
fn hash(l: &[f32], r: &[f32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for x in l.iter().chain(r) {
        for b in x.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

fn project_for(e: &crate::plugins::Entry, d: &std::path::Path) -> Project {
    let mut p = plain_project(d);
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    if e.instrument() {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "I".into(),
                plugin: Some(e.slug.into()),
                index: None,
            },
        );
        let t = p.tracks.iter().find(|t| t.name == "I").unwrap().id;
        let notes = (0..8)
            .map(|k| Note(k as f64 * 0.25, 0.5, 48 + (k * 5) as u8, 100, 0))
            .collect();
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: midi_clip(0.0, 4.0, notes),
            },
        );
    } else {
        op(
            &mut p,
            Op::AddSlot {
                track: audio,
                plugin: e.slug.into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
    }
    p
}

#[test]
#[ignore]
fn plugin_fingerprints_and_times() {
    let mut lines = Vec::new();
    for e in crate::plugins::all() {
        if crate::plugins::loads_in_background(e.slug) {
            continue;
        }
        let d = tmp(&format!("fp-{}", e.slug));
        let p = project_for(e, &d);
        let frames = 96_000;
        let (l, r) = render(&p, &d, 48000.0, 0, frames, 256);
        let (l2, r2) = render(&p, &d, 48000.0, 0, frames, 256);
        let h = hash(&l, &r);
        let det = h == hash(&l2, &r2);
        // Time: best of three renders of the two seconds.
        let mut best = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let _ = render(&p, &d, 48000.0, 0, frames, 256);
            best = best.min(t.elapsed().as_secs_f64());
        }
        let us_per_s = best * 1e6 / (frames as f64 / 48000.0);
        lines.push(format!(
            "FP {:<16} {h:016x} {:>8.0} us/s{}",
            e.slug,
            us_per_s,
            if det { "" } else { " (not deterministic)" }
        ));
        let _ = std::fs::remove_dir_all(d);
    }
    for l in &lines {
        println!("{l}");
    }
    println!(
        "FP simd level {} compiled {}",
        niruaudio::simd::level().name(),
        niruaudio::simd::compiled().name()
    );
}
