#![allow(clippy::needless_range_loop)]
//! Check every installed NIRURACK capture (for releases):
//!   cargo run --release -p nirurack --example rackcheck -- --list
//!   cargo run --release -p nirurack --example rackcheck -- [--unit ID] [--secs S]
//! Units come from $XDG_DATA_HOME/nirux-audio/packs (and the user folder),
//! calibrations go to $XDG_CACHE_HOME, as in the plugin.
//!
//! `--list` prints the units and their setting ids (for presets). The
//! default plays a deterministic programme (pink noise with a slow level
//! envelope and a low tone, -18 dBFS RMS, the same on both sides) through
//! slot 1 at 48 kHz with the default knobs, every setting of every unit
//! in turn, and prints one line per setting: the calibration gain, the
//! output's RMS and peak (dBFS), flags (SILENT, CLIP, NAN, LOAD), the
//! speed (times real time, the whole rack in the render) and a hash of
//! the output, so two runs can be compared; then a summary per unit.
use niruaudio::plugin::{new_shared, Context, Plugin, Transport};
use nirurack::catalog;
use nirurack::engine::{sc, SL_CALIB, SL_STATUS, ST_FAILED, ST_MISSING, ST_PLAYING};
use nirurack::params::{str_set, str_unit};
use nirurack::NiruRack;

const SR: f32 = 48000.0;

fn programme(secs: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let mut noise = niruaudio::dsp::Noise::new(0x5eed);
    // Kellet's pink filter.
    let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) =
        (0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let w = noise.next();
            b0 = 0.99886 * b0 + w * 0.0555179;
            b1 = 0.99332 * b1 + w * 0.0750759;
            b2 = 0.96900 * b2 + w * 0.153852;
            b3 = 0.86650 * b3 + w * 0.3104856;
            b4 = 0.55000 * b4 + w * 0.5329522;
            b5 = -0.7616 * b5 - w * 0.0168980;
            let p = b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362;
            b6 = w * 0.115926;
            let t = i as f32 / SR;
            // A slow swell (12 dB) and a low tone, like a mix's bass.
            let env = 0.5 + 0.5 * (std::f32::consts::TAU * 0.5 * t).sin();
            let env = 10f32.powf((env * 12.0 - 6.0) / 20.0);
            p * env + 0.6 * (std::f32::consts::TAU * 55.0 * t).sin()
        })
        .collect();
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
    let g = 10f32.powf(-18.0 / 20.0) / rms;
    for v in &mut x {
        *v *= g;
    }
    x
}

fn fnv(x: &[f32]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for v in x {
        for b in v.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

struct Row {
    unit: String,
    setting: String,
    stereo: bool,
    calib: f32,
    rms: f32,
    peak: f32,
    flags: Vec<&'static str>,
    speed: f32,
    hash: u64,
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let list = a.iter().any(|x| x == "--list");
    let only = a
        .iter()
        .position(|x| x == "--unit")
        .and_then(|i| a.get(i + 1).cloned());
    let secs: f32 = a
        .iter()
        .position(|x| x == "--secs")
        .and_then(|i| a.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);
    let (cat, _) = catalog::catalog();
    if list {
        for u in &cat.units {
            println!(
                "{}\t{}\t{}\t{}{}",
                u.id,
                u.name,
                u.cat.key(),
                u.settings.len(),
                if u.colour_only { "\tCOLOUR ONLY" } else { "" }
            );
            for s in &u.settings {
                println!(
                    "    {}\t{}\t{}",
                    s.id,
                    s.name,
                    if s.stereo() { "pair" } else { "mono" }
                );
            }
        }
        return;
    }
    let x = programme(secs);
    let skip = (0.5 * SR) as usize;
    let mut rows: Vec<Row> = Vec::new();
    for u in &cat.units {
        if only.as_ref().is_some_and(|o| *o != u.id) {
            continue;
        }
        for s in &u.settings {
            let sh = new_shared::<NiruRack>();
            sh.set_string(str_unit(0), &u.id);
            sh.set_string(str_set(0), &s.id);
            let mut p = NiruRack::new(SR, 512, sh.clone());
            let st = sh.scope[sc(0, SL_STATUS)].get();
            let mut flags = Vec::new();
            if st == ST_FAILED || st == ST_MISSING {
                flags.push("LOAD");
            }
            let values = sh.snapshot();
            let ctx = Context {
                transport: Transport {
                    offline: true,
                    ..Transport::default()
                },
                shared: &sh,
                sample_rate: SR,
                notes: &[],
                block_offset: 0,
                sidechain: None,
            };
            let (mut l, mut r) = (x.clone(), x.clone());
            let t0 = std::time::Instant::now();
            let mut at = 0;
            while at < l.len() {
                let e = (at + 512).min(l.len());
                p.process(&values, &ctx, &mut l[at..e], &mut r[at..e]);
                at = e;
            }
            let dt = t0.elapsed().as_secs_f32();
            let nan = l.iter().chain(&r).any(|v| !v.is_finite());
            let peak = l[skip..]
                .iter()
                .chain(&r[skip..])
                .fold(0.0f32, |m, v| m.max(v.abs()));
            let ms = l[skip..]
                .iter()
                .chain(&r[skip..])
                .map(|v| v * v)
                .sum::<f32>()
                / (2 * (l.len() - skip)) as f32;
            let rms = db(ms.sqrt());
            if nan {
                flags.push("NAN");
            }
            if st == ST_PLAYING && rms < -70.0 {
                flags.push("SILENT");
            }
            if peak >= 1.0 {
                flags.push("CLIP");
            }
            let mut out = l.clone();
            out.extend_from_slice(&r);
            rows.push(Row {
                unit: u.id.clone(),
                setting: s.id.clone(),
                stereo: s.stereo(),
                calib: sh.scope[sc(0, SL_CALIB)].get(),
                rms,
                peak: db(peak),
                flags,
                speed: secs / dt.max(1e-6),
                hash: fnv(&out),
            });
        }
    }
    println!("unit\tsetting\tside\tcalib_db\trms_dbfs\tpeak_dbfs\tflags\tx_realtime\thash");
    for r in &rows {
        println!(
            "{}\t{}\t{}\t{:+.2}\t{:.2}\t{:.2}\t{}\t{:.1}\t{:016x}",
            r.unit,
            r.setting,
            if r.stereo { "pair" } else { "mono" },
            r.calib,
            r.rms,
            r.peak,
            if r.flags.is_empty() {
                "-".to_string()
            } else {
                r.flags.join(",")
            },
            r.speed,
            r.hash
        );
    }
    println!();
    println!(
        "# per unit: settings, calib min..max, rms min..max, peak max, flags, slowest x realtime"
    );
    let mut ids: Vec<&String> = rows.iter().map(|r| &r.unit).collect();
    ids.dedup();
    for id in ids {
        let rs: Vec<&Row> = rows.iter().filter(|r| &r.unit == id).collect();
        let mn = |f: &dyn Fn(&Row) -> f32| rs.iter().map(|r| f(r)).fold(f32::MAX, f32::min);
        let mx = |f: &dyn Fn(&Row) -> f32| rs.iter().map(|r| f(r)).fold(f32::MIN, f32::max);
        let flagged = rs.iter().filter(|r| !r.flags.is_empty()).count();
        println!(
            "# {}\t{}\t{:+.1}..{:+.1}\t{:.1}..{:.1}\t{:.1}\t{}\t{:.0}",
            id,
            rs.len(),
            mn(&|r| r.calib),
            mx(&|r| r.calib),
            mn(&|r| r.rms),
            mx(&|r| r.rms),
            mx(&|r| r.peak),
            flagged,
            mn(&|r| r.speed)
        );
    }
    let flagged = rows.iter().filter(|r| !r.flags.is_empty()).count();
    let all = fnv(&rows
        .iter()
        .map(|r| f32::from_bits((r.hash ^ (r.hash >> 32)) as u32))
        .collect::<Vec<_>>());
    println!(
        "# {} settings, {} flagged, render hash {:016x}",
        rows.len(),
        flagged,
        all
    );
}
