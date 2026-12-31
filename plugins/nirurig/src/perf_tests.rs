#![allow(clippy::needless_range_loop)]
//! The cost of NIRURIG and the proof that a speed-up changes nothing.
//! `golden` prints a hash of every factory preset's output at three rates
//! and five host block sizes (and a few edge cases); two builds that print
//! the same lines sound the same, to the bit. `bench` prints the cost per
//! preset; `stages` what each part of the rig costs.
//!
//! `cargo test -p nirurig --release -- --ignored golden --nocapture`
use super::tests::{riff, Rig, SR};
use super::*;
use niruaudio::plugin::{Context, Transport};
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

/// 1.15.1 perf: the spread of NIRURIG's cost from block to block at a
/// 128-frame device block, with a real-time instance (loader thread and
/// all) and the owner-style chains: a NAM pedal into a NAM amp into a
/// user IR with a boost in the loop and the room reverb (guitar), and a
/// fuzz into a NAM amp on a bass cab (bass). Generated models and IRs
/// only: `NIRURIG_SPREAD_DIR` holds std-amp.nam, std-pedal.nam,
/// std-bass.nam and cab-200ms.wav (crates/nirudaw/tools/rtfixtures.py).
/// Prints p50, p99, p99.9 and max of the block time against the
/// block's 2.67 ms, and when the slowest blocks came (block index).
///
/// `NIRURIG_SPREAD_DIR=/tmp/fx cargo test -p nirurig --release -- --ignored block_spread --nocapture`
#[test]
#[ignore]
fn block_spread() {
    use niruaudio::plugin::Plugin;
    let Ok(dir) = std::env::var("NIRURIG_SPREAD_DIR") else {
        println!("set NIRURIG_SPREAD_DIR (generated fixtures)");
        return;
    };
    let f = |n: &str| format!("{dir}/{n}");
    let guitar = format!(
        "{}\np1_type = \"Relic (NAM pedal)\"\np1_on = 1\np1_a = 55\np1_b = 64\np1_c = 50\np1_d = 100\n\
         l1_type = \"Torch (boost)\"\nl1_on = 1\nl1_a = 0\nl1_b = 38\nl1_c = 56\nl1_d = 46\n\
         amp = \"NAM Capture\"\nquality = \"4x\"\ncab = \"User IR\"\ncab_low = 110\n\
         rev_on = 1\nrev_space = \"Room\"\nrev_decay = 900\nrev_mix = 8\nroom = 10\n",
        FACTORY[0]
    );
    let bass = format!(
        "{}\np1_type = \"Grave Fuzz (fuzz)\"\np1_on = 1\namp = \"NAM Capture\"\nquality = \"4x\"\n\
         cab = \"Bass 1x15\"\ncab_low = 25\nrev_on = 0\nroom = 8\nwidth = 0\n",
        FACTORY[0]
    );
    let only = std::env::var("NIRURIG_SPREAD_ONLY").unwrap_or_default();
    type Case<'a> = (&'a str, String, Vec<(usize, String)>);
    let cases: Vec<Case> = vec![
        (
            "guitar: NAM pedal, NAM amp, user IR, boost, room",
            guitar.clone(),
            vec![
                (STR_NAM, f("std-amp.nam")),
                (slot_nam(0), f("std-pedal.nam")),
                (STR_IR, f("cab-200ms.wav")),
            ],
        ),
        (
            "bass: fuzz, NAM amp, Bass 1x15",
            bass,
            vec![(STR_NAM, f("std-bass.nam"))],
        ),
        (
            "guitar, built-in amp (Thames) and cab",
            FACTORY[0].to_string(),
            vec![],
        ),
    ];
    // Variants of the guitar chain, one part left out each (what moves).
    let mut cases = cases;
    if std::env::var("NIRURIG_SPREAD_PARTS").is_ok() {
        let g = |extra: &str| format!("{guitar}{extra}\n");
        let gs = |pedal: bool, ir: bool| {
            let mut v = vec![(STR_NAM, f("std-amp.nam"))];
            if pedal {
                v.push((slot_nam(0), f("std-pedal.nam")));
            }
            if ir {
                v.push((STR_IR, f("cab-200ms.wav")));
            }
            v
        };
        cases.push((
            "part: no room, no reverb",
            g("rev_on = 0\nroom = 0"),
            gs(true, true),
        ));
        cases.push((
            "part: no NAM pedal",
            g("p1_type = \"Empty\""),
            gs(false, true),
        ));
        cases.push((
            "part: built-in cab",
            g("cab = \"British 4x12\""),
            gs(true, false),
        ));
        cases.push(("part: no boost", g("l1_type = \"Empty\""), gs(true, true)));
        cases.push(("part: quality 2x", g("quality = \"2x\""), gs(true, true)));
        cases.push((
            "part: NAM amp only",
            g("p1_type = \"Empty\"\nl1_type = \"Empty\"\nrev_on = 0\nroom = 0\ncab = \"Off\""),
            gs(false, false),
        ));
    }
    const B: usize = 128;
    let budget = B as f64 / SR as f64 * 1e9;
    let x: Vec<f32> = riff(SR, 1.0)
        .iter()
        .cycle()
        .take((SR * 12.0) as usize)
        .copied()
        .collect();
    for (name, text, strings) in cases {
        if !only.is_empty() && !name.contains(only.as_str()) {
            continue;
        }
        let shared = niruaudio::plugin::new_shared::<NiruRig>();
        let mut p = <NiruRig as Plugin>::new(SR, B, shared.clone());
        let pr = parse_preset(&PARAMS, &text, true);
        shared.apply(&pr.values, &pr.name, false);
        for &s in PRESET_STRINGS {
            shared.set_string(s, pr.string(STRINGS[s]).unwrap_or(""));
        }
        for (s, v) in &strings {
            shared.set_string(*s, v);
        }
        let ctx = Context {
            transport: Transport {
                playing: true,
                ..Transport::default()
            },
            shared: &shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let (mut l, mut r) = (vec![0.0f32; B], vec![0.0f32; B]);
        // Let the loader thread deliver (paced like a device).
        let mut next = Instant::now();
        for _ in 0..(3.0 * SR as f64 / B as f64) as usize {
            l.fill(0.0);
            r.fill(0.0);
            let v = shared.snapshot();
            p.process(&v, &ctx, &mut l, &mut r);
            next += std::time::Duration::from_nanos(budget as u64);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let mut t = Vec::new();
        let mut next = Instant::now();
        for c in x.chunks_exact(B) {
            l.copy_from_slice(c);
            r.copy_from_slice(c);
            let v = shared.snapshot();
            let t0 = Instant::now();
            p.process(&v, &ctx, &mut l, &mut r);
            t.push(t0.elapsed().as_nanos() as f64 / budget * 100.0);
            next += std::time::Duration::from_nanos(budget as u64);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let mut s = t.clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |f: f64| s[((s.len() - 1) as f64 * f) as usize];
        println!(
            "SPREAD {name}: p50 {:.1} % p99 {:.1} % p99.9 {:.1} % max {:.1} % of the block (nam {} ir {})",
            q(0.5),
            q(0.99),
            q(0.999),
            q(1.0),
            shared.scope[engine::SC_NAM].get(),
            shared.scope[engine::SC_IR].get()
        );
        let mut idx: Vec<usize> = (0..t.len()).collect();
        idx.sort_by(|a, b| t[*b].partial_cmp(&t[*a]).unwrap());
        let top: Vec<String> = idx
            .iter()
            .take(16)
            .map(|i| format!("{i}:{:.0}", t[*i]))
            .collect();
        println!("SPREAD   slowest blocks (index:%): {}", top.join(" "));
        // A cost that repeats every k blocks shows as a spread of the
        // means by index mod k.
        let mut per = Vec::new();
        for k in [2usize, 3, 4, 6, 8, 12, 16, 24, 32, 64] {
            let mut m = vec![(0.0f64, 0usize); k];
            for (i, v) in t.iter().enumerate().skip(400) {
                m[i % k].0 += v.min(100.0);
                m[i % k].1 += 1;
            }
            let means: Vec<f64> = m.iter().map(|(s, n)| s / *n as f64).collect();
            let hi = means.iter().cloned().fold(0.0, f64::max);
            let lo = means.iter().cloned().fold(f64::MAX, f64::min);
            per.push(format!("{k}:{:.1}/{:.1}", lo, hi));
        }
        println!(
            "SPREAD   mean by block mod k (k:low/high %): {}",
            per.join(" ")
        );
        let early: Vec<String> = t.iter().take(100).map(|v| format!("{v:.0}")).collect();
        println!("SPREAD   first 100 blocks: {}", early.join(" "));
    }
}
