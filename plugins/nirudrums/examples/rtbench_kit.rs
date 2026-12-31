//! A real-time benchmark of a whole drum kit: one NIRUDRUMS instance
//! playing a NIRU-DS kit on its nineteen outputs, against one NIRUSAMPLE
//! instance per drum of the same kit (the way KIT TO TRACKS builds it).
//! A driver loop wakes at absolute times every block (as a device does)
//! and plays a groove; it reports the DSP time per block.
//!
//!   cargo run --release -p nirudrums --example rtbench_kit -- PACK KIT drums [SECS] [FRAMES]
//!   cargo run --release -p nirusample --example rtbench_drumkit -- PACK KIT sample [SECS] [FRAMES]
//! (two programs: one plugin library a program).
//!
//! Run it at real-time priority: `chrt -f 80` in a shell that may
//! (`sudo -n prlimit --rtprio=95 --pid $$`), with nothing else building.
use niruaudio::plugin::{AuxBus, Context, Note, NoteKind, Plugin, Transport};
use niruaudio::shared::Shared;
use nirudrums::pack;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SR: f32 = 48000.0;

fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|k| k.parse::<f64>().ok())
        })
        .unwrap_or(0.0)
        / 1024.0
}

/// Two bars at 120 BPM in 16ths: (16th, key, velocity).
fn groove() -> Vec<(usize, u8, f32)> {
    let mut v = Vec::new();
    for s in 0..32usize {
        v.push((s, 42, if s % 4 == 0 { 0.8 } else { 0.55 }));
        if matches!(s % 16, 0 | 6 | 8) {
            v.push((s, 36, 0.95));
        }
        if s % 8 == 4 {
            v.push((s, 38, 0.9));
        }
    }
    v.push((0, 49, 0.9));
    for (k, key) in [48u8, 47, 45, 43].iter().enumerate() {
        v.push((28 + k, *key, 0.85));
    }
    v
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(a.first().expect("PACK folder"));
    let kit = a.get(1).cloned().unwrap_or_default();
    let which = a.get(2).map(String::as_str).unwrap_or("drums");
    let secs: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let frames: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(128);
    let rss0 = rss_mb();
    let d = niruaudio::drumpack::read(&dir).expect("pack");
    let spec = pack::spec_of(&d, &kit, "").expect("kit");
    let t_load = Instant::now();
    // Who plays which key (NIRUSAMPLE: one instance a drum).
    type Proc = Box<dyn FnMut(&Context, &mut [f32], &mut [f32])>;
    let mut players: Vec<(Vec<u8>, Arc<Shared>, Proc)> = Vec::new();
    let mut _keep: Vec<Box<dyn std::any::Any>> = Vec::new();
    if which == "drums" {
        let shared = niruaudio::plugin::new_shared::<nirudrums::NiruDrums>();
        let mut p = nirudrums::NiruDrums::new(SR, frames, shared.clone());
        shared.set_strings(&[(0, dir.to_string_lossy().as_ref()), (1, kit.as_str())]);
        let mut aux: Vec<Vec<f32>> = (0..nirudrums::NiruDrums::aux_outputs().len() * 2)
            .map(|_| vec![0.0; frames])
            .collect();
        // Wait for the kit (the loader thread).
        let t = Instant::now();
        loop {
            let ctx = Context {
                transport: Transport::default(),
                shared: &shared,
                sample_rate: SR,
                notes: &[],
                block_offset: 0,
                sidechain: None,
            };
            let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
            p.process_aux(&shared.snapshot(), &ctx, &mut l, &mut r, &mut []);
            if p.engine()
                .kit
                .as_ref()
                .is_some_and(|k| k.data.format == pack::FORMAT)
            {
                break;
            }
            assert!(t.elapsed().as_secs() < 300, "not loaded");
            std::thread::sleep(Duration::from_millis(20));
        }
        let keys: Vec<u8> = (0..128).collect();
        let values = shared.snapshot();
        players.push((
            keys,
            shared.clone(),
            Box::new(move |ctx, l, r| {
                let mut it = aux.iter_mut();
                let mut buses: [AuxBus; niruaudio::plugin::MAX_AUX] =
                    std::array::from_fn(|_| (&mut [][..], &mut [][..]));
                let mut n = 0;
                while let (Some(x), Some(y)) = (it.next(), it.next()) {
                    buses[n] = (&mut x[..], &mut y[..]);
                    n += 1;
                }
                p.process_aux(&values, ctx, l, r, &mut buses[..n]);
            }),
        ));
    } else {
        panic!("NIRUSAMPLE: cargo run --release -p nirusample --example rtbench_kit");
    }
    let load_s = t_load.elapsed().as_secs_f64();
    let rss_loaded = rss_mb();
    let g = groove();
    let sixteenth = (SR as f64 * 60.0 / 120.0 / 4.0) as usize;
    let bar2 = sixteenth * 32;
    let block = Duration::from_secs_f64(frames as f64 / SR as f64);
    let total = ((secs + 3.0) * SR as f64 / frames as f64) as usize;
    let warm = (3.0 * SR as f64 / frames as f64) as usize;
    let mut times: Vec<f64> = Vec::with_capacity(total);
    let mut late_max = 0.0f64;
    let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
    let (mut ml, mut mr) = (vec![0.0f32; frames], vec![0.0f32; frames]);
    let mut notes: Vec<Note> = Vec::with_capacity(64);
    let start = Instant::now() + Duration::from_millis(20);
    for b in 0..total {
        let due = start + block * b as u32;
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        }
        let woke = Instant::now();
        if b >= warm {
            late_max = late_max.max(woke.saturating_duration_since(due).as_secs_f64() * 1e6);
        }
        let pos = b * frames;
        let t0 = Instant::now();
        ml.fill(0.0);
        mr.fill(0.0);
        for (keys, shared, proc_) in players.iter_mut() {
            notes.clear();
            for &(s, key, vel) in &g {
                let at = s * sixteenth;
                let at = (at + bar2 - pos % bar2) % bar2;
                if at < frames && keys.contains(&key) {
                    notes.push(Note {
                        offset: at as u32,
                        kind: NoteKind::On { key, velocity: vel },
                        channel: 9,
                    });
                }
            }
            let ctx = Context {
                transport: Transport {
                    playing: true,
                    tempo: 120.0,
                    beats: Some(pos as f64 / SR as f64 * 2.0),
                    ..Default::default()
                },
                shared,
                sample_rate: SR,
                notes: &notes,
                block_offset: 0,
                sidechain: None,
            };
            l.fill(0.0);
            r.fill(0.0);
            proc_(&ctx, &mut l, &mut r);
            for i in 0..frames {
                ml[i] += l[i];
                mr[i] += r[i];
            }
        }
        if b >= warm {
            times.push(t0.elapsed().as_secs_f64() * 1e6);
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    let blk_us = frames as f64 / SR as f64 * 1e6;
    let misses = times.iter().filter(|&&t| t > blk_us).count();
    println!(
        "{which}: {} instance{}, {} drums, block {frames} ({blk_us:.0} us), {secs:.0} s",
        players.len(),
        if players.len() == 1 { "" } else { "s" },
        spec.pieces.len()
    );
    println!(
        "  DSP per block: p50 {:.0} us ({:.1} %), p99 {:.0} us ({:.1} %), p99.9 {:.0} us, max {:.0} us ({:.1} %), over the block {misses}",
        q(0.5),
        q(0.5) / blk_us * 100.0,
        q(0.99),
        q(0.99) / blk_us * 100.0,
        q(0.999),
        q(1.0),
        q(1.0) / blk_us * 100.0
    );
    println!(
        "  late wake max {late_max:.0} us; load {load_s:.1} s; RSS {rss_loaded:.0} MB (+{:.0} for the kit), at the end {:.0} MB",
        rss_loaded - rss0,
        rss_mb()
    );
}
