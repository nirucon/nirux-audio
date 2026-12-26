#![allow(clippy::needless_range_loop)]
//! The cost of NIRURIG and the proof that a speed-up changes nothing.
//! `golden` prints a hash of every factory preset's output at three rates
//! and five host block sizes (and a few edge cases); two builds that print
//! the same lines sound the same, to the bit. `bench` prints the cost per
//! preset; `stages` what each part of the rig costs.
//!
//! `cargo test -p nirurig --release -- --ignored golden --nocapture`
use super::tests::{riff, Rig};
use super::*;
use niruaudio::preset::parse_preset;
use std::time::Instant;

const RATES: [f32; 3] = [44100.0, 48000.0, 96000.0];
const BLOCKS: [usize; 5] = [64, 128, 256, 512, 1024];

fn fnv(h: &mut u64, x: &[f32]) {
    for v in x {
        for b in v.to_bits().to_le_bytes() {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    }
}

fn is_bass(text: &str) -> bool {
    let p = parse_preset(&PARAMS, text, true);
    p.name.to_lowercase().contains("bass")
}

/// The input: the riff (an octave down for bass), `secs` long.
fn input(sr: f32, text: &str, secs: f32) -> Vec<f32> {
    let x = riff(sr, if is_bass(text) { 0.5 } else { 1.0 });
    let n = (sr * secs) as usize;
    x.iter().cycle().take(n).copied().collect()
}

/// The cases: every factory preset and a few variants that reach the
/// other paths (no cab, no amp, dual off, 2x, every effect on).
fn cases() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = FACTORY
        .iter()
        .map(|t| (parse_preset(&PARAMS, t, true).name, t.to_string()))
        .collect();
    let b = |i: usize| FACTORY[i].to_string();
    v.push(("init cab off".into(), format!("{}\ncab = \"Off\"\n", b(0))));
    v.push((
        "init amp off".into(),
        format!("{}\namp = \"NAM Capture\"\n", b(0)),
    ));
    v.push(("init 2x".into(), format!("{}\nquality = \"2x\"\n", b(0))));
    v.push((
        "metal z single".into(),
        format!("{}\ndual = \"Off\"\n", b(3)),
    ));
    v.push((
        "init all fx".into(),
        format!(
            "{}\nmod_on = \"On\"\ndly_on = \"On\"\nrev_on = \"On\"\nroom = 40\ncab_low = 120\ncab_high = 6000\nwidth = 150\n",
            b(0)
        ),
    ));
    v
}

#[test]
#[ignore]
fn golden() {
    let mut all = 0xcbf29ce484222325u64;
    for (name, text) in cases() {
        for sr in RATES {
            let x = input(sr, &text, 1.5);
            for block in BLOCKS {
                let mut rig = Rig::preset(sr, &text);
                let (l, r) = rig.render_blocks(&x, block);
                // Odd block sizes too, as a host may give them.
                let mut rig2 = Rig::preset(sr, &text);
                let mut l2 = Vec::new();
                let mut r2 = Vec::new();
                let mut at = 0;
                for (k, size) in [block, 1, 77, block / 2 + 3, 5].iter().cycle().enumerate() {
                    if at >= x.len() || k > 100_000 {
                        break;
                    }
                    let e = (at + size).min(x.len());
                    let (a, b) = rig2.render_blocks(&x[at..e], e - at);
                    l2.extend(a);
                    r2.extend(b);
                    at = e;
                }
                let mut h = 0xcbf29ce484222325u64;
                fnv(&mut h, &l);
                fnv(&mut h, &r);
                let mut h2 = 0xcbf29ce484222325u64;
                fnv(&mut h2, &l2);
                fnv(&mut h2, &r2);
                println!("GOLDEN {name:24} {sr:6} {block:5} {h:016x} {h2:016x}");
                fnv(
                    &mut all,
                    &[f32::from_bits(h as u32), f32::from_bits(h2 as u32)],
                );
            }
        }
    }
    println!("GOLDEN ALL {all:016x}");
}

/// Microseconds of CPU per host block, the median of `runs`.
fn us_per_block(text: &str, sr: f32, block: usize, secs: f32, runs: usize) -> f64 {
    let x = input(sr, text, secs);
    let mut t: Vec<f64> = (0..runs)
        .map(|_| {
            let mut rig = Rig::preset(sr, text);
            rig.render_blocks(&x[..(sr * 0.1) as usize], block);
            // Wall time: the thread's CPU clock only moves at the
            // scheduler tick (4 ms). Pin the run (taskset) on a quiet core.
            let w = Instant::now();
            std::hint::black_box(rig.render_blocks(&x, block));
            let s = w.elapsed().as_secs_f64();
            s * 1e6 / (x.len() as f64 / block as f64)
        })
        .collect();
    t.sort_by(|a, b| a.total_cmp(b));
    if std::env::var("RIG_MIN").is_ok() {
        return t[0];
    }
    t[runs / 2]
}

/// `BENCH name sr block us-per-block %-of-real-time`.
#[test]
#[ignore]
fn bench() {
    let runs: usize = std::env::var("RIG_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let only = std::env::var("RIG_ONLY").ok();
    let mut sum48 = 0.0;
    let mut cnt = 0;
    for (name, text) in cases() {
        if only
            .as_deref()
            .is_some_and(|o| !name.to_lowercase().contains(o))
        {
            continue;
        }
        let rate: Option<f32> = std::env::var("RIG_RATE").ok().and_then(|v| v.parse().ok());
        let blk: Option<usize> = std::env::var("RIG_BLOCK").ok().and_then(|v| v.parse().ok());
        for sr in RATES {
            if rate.is_some_and(|r| r != sr) {
                continue;
            }
            for block in [64, 256, 512, 1024] {
                if blk.is_some_and(|b| b != block) {
                    continue;
                }
                let us = us_per_block(&text, sr, block, 1.0, runs);
                let pct = us / (block as f64 / sr as f64 * 1e6) * 100.0;
                println!("BENCH {name:24} {sr:6} {block:5} {us:9.1} {pct:6.2}");
                if sr == 48000.0 && block == 512 && cnt < FACTORY.len() {
                    sum48 += pct;
                    cnt += 1;
                }
            }
        }
    }
    if cnt > 0 {
        println!(
            "BENCH mean of the factory presets at 48 kHz / 512: {:.2} %",
            sum48 / cnt as f64
        );
    }
}

/// What each part costs: a preset as it is, and with one part taken
/// out (the difference is that part), at 48 kHz in blocks of 512.
#[test]
#[ignore]
fn stages() {
    let runs: usize = std::env::var("RIG_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let cuts: [(&str, &str); 6] = [
        ("cab", "cab = \"Off\"\ncab_b = \"Off\"\n"),
        ("amp", "amp = \"NAM Capture\"\namp_b = \"NAM Capture\"\n"),
        (
            "pedals",
            "p1_on = \"Off\"\np2_on = \"Off\"\np3_on = \"Off\"\np4_on = \"Off\"\n",
        ),
        ("loop", "l1_on = \"Off\"\nl2_on = \"Off\"\n"),
        (
            "post",
            "mod_on = \"Off\"\ndly_on = \"Off\"\nrev_on = \"Off\"\nroom = 0\n",
        ),
        ("4x->2x", "quality = \"2x\"\n"),
    ];
    for (name, text) in cases().into_iter().take(FACTORY.len()) {
        let all = us_per_block(&text, 48000.0, 512, 1.0, runs);
        let mut line = format!("STAGES {name:24} all {all:7.1}");
        for (cut, extra) in cuts {
            let t = us_per_block(&format!("{text}\n{extra}"), 48000.0, 512, 1.0, runs);
            line += &format!(" {cut} {:6.1}", all - t);
        }
        println!("{line}");
    }
}

/// The power amp a block at a time is the amp a sample at a time, to the
/// bit, also after the tubes go from BOTH (two different halves) to one
/// kind and back.
#[test]
fn the_power_amp_twins_change_nothing() {
    use crate::amp::{AmpDsp, Knobs};
    use crate::voicing::{builtin_amps, Tubes};
    let os_sr = 48000.0 * 4.0;
    let x: Vec<f32> = riff(os_sr, 1.0)
        .iter()
        .take(48000)
        .map(|v| v * 2.0)
        .collect();
    let v = &builtin_amps()[1];
    let mut a = AmpDsp::new(os_sr, 48000.0);
    let mut b = AmpDsp::new(os_sr, 48000.0);
    for (i, part) in x.chunks(4096).enumerate() {
        let tubes = [
            Tubes::T6L6,
            Tubes::Both,
            Tubes::El34,
            Tubes::Both,
            Tubes::T6L6,
        ][i % 5];
        let k = Knobs {
            gain: 7.0,
            tubes,
            ..Knobs::default()
        };
        a.configure(v, 1, &k, 0.0);
        b.configure(v, 1, &k, 0.0);
        let mut blk = part.to_vec();
        for c in blk.chunks_mut(300) {
            a.process_block(c);
        }
        for (s, want) in part.iter().zip(&blk) {
            assert_eq!(b.tick(*s).to_bits(), want.to_bits(), "part {i}");
        }
    }
}
