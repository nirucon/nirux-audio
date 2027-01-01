//! 1.5.2 perf-ahead: a measurement probe for anticipative processing
//! (docs/NIRUDAW-DESIGN.md, "Anticipative processing (design for 1.6)").
//! It is not the feature: it plays a project block by block at a device
//! block size and splits each block's DSP time into what a 1.6
//! anticipative engine could render ahead on the workers (tracks that are
//! not live and not busses) and what must stay on the audio thread
//! (live tracks, busses, the master, mixing). `#[ignore]`: run it by hand,
//! e.g. under `taskset` to model a 2-core machine:
//!
//! ```text
//! NIRUDAW_AHEAD_BLOCK=64 NIRUDAW_AHEAD_SECS=20 [NIRUDAW_AHEAD_PROJECT=DIR] \
//!   [NIRUDAW_AHEAD_WORKERS=N] cargo test --release --lib ahead_probe -- --ignored --nocapture
//! ```
use super::host::pair;
use super::rt::Cmd;
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use std::sync::atomic::Ordering;

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

fn env(k: &str, d: usize) -> usize {
    std::env::var(k)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

/// 32 tracks: 8 instruments with an effect each, 23 audio tracks playing
/// noise through NIRUSTRIP, one armed audio track monitoring its input,
/// and a bus every track sends to.
pub(super) fn big(dir: &std::path::Path) -> Project {
    let mut seed = 7u32;
    let x: Vec<f32> = (0..48_000 * 4)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.3
        })
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    super::media::write_wav_f32(&dir.join("media/n.wav"), 48000, &[&x]).unwrap();
    let mut p = Project::new("ahead");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Bus,
            name: "VERB".into(),
            plugin: None,
            index: None,
        },
    );
    let bus = p.tracks.iter().map(|t| t.id).max().unwrap();
    op(
        &mut p,
        Op::AddSlot {
            track: bus,
            plugin: "nirudelay".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    let synths = [
        "nirusynth",
        "nirudrone",
        "nirusvartsynth",
        "nirusoundscapes",
        "nirusynth",
        "nirudrone",
        "nirusvartsynth",
        "nirusynth",
    ];
    for (k, slug) in synths.iter().enumerate() {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: format!("I{k}"),
                plugin: Some((*slug).into()),
                index: None,
            },
        );
        let t = p.tracks.iter().map(|t| t.id).max().unwrap();
        let notes = (0..32)
            .map(|b| Note(b as f64, 0.9, 40 + ((b * 7 + k * 5) % 36) as u8, 90, 0))
            .collect();
        let c = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 32.0,
                takes: vec![MidiTake { notes, cc: vec![] }],
            },
        };
        op(&mut p, Op::AddClip { track: t, clip: c });
        op(
            &mut p,
            Op::AddSlot {
                track: t,
                plugin: if k % 2 == 0 { "nirutape" } else { "nirucomp" }.into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        op(
            &mut p,
            Op::AddSend {
                track: t,
                to: bus,
                level_db: -12.0,
                pre: false,
            },
        );
    }
    for k in 0..24 {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: format!("A{k}"),
                plugin: None,
                index: None,
            },
        );
        let t = p.tracks.iter().map(|t| t.id).max().unwrap();
        op(
            &mut p,
            Op::AddSlot {
                track: t,
                plugin: "nirucomp".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        if k == 0 {
            op(
                &mut p,
                Op::SetTrack {
                    id: t,
                    field: TrackField::Arm(true),
                },
            );
            op(
                &mut p,
                Op::SetTrack {
                    id: t,
                    field: TrackField::Monitor(Monitor::On),
                },
            );
            continue;
        }
        for r in 0..8 {
            let c = Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: r as f64 * 4.0,
                name: String::new(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: 48_000 * 2,
                    takes: vec![AudioTake {
                        file: "media/n.wav".into(),
                        src: 0,
                    }],
                    fade_in: 480,
                    fade_out: 480,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            };
            op(&mut p, Op::AddClip { track: t, clip: c });
        }
        op(
            &mut p,
            Op::AddSend {
                track: t,
                to: bus,
                level_db: -18.0,
                pre: false,
            },
        );
    }
    p
}

fn pct(v: &mut [u64], q: f64) -> u64 {
    v.sort_unstable();
    v[((v.len() - 1) as f64 * q).round() as usize]
}

#[test]
#[ignore]
fn ahead_probe() {
    let block = env("NIRUDAW_AHEAD_BLOCK", 64);
    let secs = env("NIRUDAW_AHEAD_SECS", 20);
    let workers = env("NIRUDAW_AHEAD_WORKERS", 0);
    let rate = 48_000.0f32;
    let tmp = super::tests::tmp("ahead");
    let (p, dir) = match std::env::var_os("NIRUDAW_AHEAD_PROJECT") {
        Some(d) => {
            let d = std::path::PathBuf::from(d);
            let mut p = crate::project::load(&d, false).expect("project");
            // One armed, monitoring audio track (the first audio one).
            if let Some(i) = p.tracks.iter().position(|t| t.kind == TrackKind::Audio) {
                let id = p.tracks[i].id;
                op(
                    &mut p,
                    Op::SetTrack {
                        id,
                        field: TrackField::Arm(true),
                    },
                );
                op(
                    &mut p,
                    Op::SetTrack {
                        id,
                        field: TrackField::Monitor(Monitor::On),
                    },
                );
            }
            (p, d)
        }
        None => (big(&tmp), tmp.clone()),
    };
    let (mut host, mut rt) = pair(rate, None);
    rt.set_pool(super::pool::Pool::new(workers, 0), workers > 0);
    host.sync(&p, &dir);
    host.send(Cmd::Play);
    // Which meters (project track indices) a 1.6 engine could render ahead.
    let ahead: Vec<bool> = p
        .tracks
        .iter()
        .map(|t| t.kind != TrackKind::Bus && !t.arm && t.monitor != Monitor::On)
        .collect();
    let input = vec![0.1f32; block];
    let (mut l, mut r, mut c, mut e) = (
        vec![0.0; block],
        vec![0.0; block],
        vec![0.0; block],
        vec![0.0; block],
    );
    // Warm up 2 s (plugin loaders, caches).
    for _ in 0..(2 * rate as usize / block) {
        rt.process(&[&input, &input], [&mut l, &mut r, &mut c, &mut e]);
        host.collect();
    }
    let blocks = secs * rate as usize / block;
    let mut total = Vec::with_capacity(blocks);
    let mut need = Vec::with_capacity(blocks);
    let mut ahead_sum = 0u64;
    let st = rt.status.clone();
    let snap = |v: &mut Vec<u64>| {
        v.clear();
        v.extend(st.track_ns.iter().map(|a| a.load(Ordering::Relaxed)));
    };
    let (mut a, mut b) = (Vec::new(), Vec::new());
    snap(&mut a);
    for _ in 0..blocks {
        let t0 = super::rt::mono_ns();
        rt.process(&[&input, &input], [&mut l, &mut r, &mut c, &mut e]);
        let dt = super::rt::mono_ns() - t0;
        snap(&mut b);
        let nl: u64 = (0..ahead.len())
            .filter(|&i| ahead[i])
            .map(|i| b[i].saturating_sub(a[i]))
            .sum();
        std::mem::swap(&mut a, &mut b);
        total.push(dt);
        need.push(dt.saturating_sub(nl));
        ahead_sum += nl;
        host.collect();
    }
    let budget = (block as f64 / rate as f64 * 1e9) as u64;
    let over = |v: &[u64]| v.iter().filter(|&&x| x > budget).count();
    let mean = |v: &[u64]| v.iter().sum::<u64>() as f64 / v.len() as f64;
    let (ot, on) = (over(&total), over(&need));
    let (mt, mn) = (mean(&total), mean(&need));
    let ma = ahead_sum as f64 / blocks as f64;
    println!(
        "AHEAD-PROBE block {block} workers {workers} tracks {} (ahead-able {}) budget {:.0} us",
        p.tracks.len(),
        ahead.iter().filter(|x| **x).count(),
        budget as f64 / 1e3
    );
    let mut t2 = total.clone();
    let mut n2 = need.clone();
    println!(
        "  now   (all on the audio thread): mean {:.0} us ({:.0} %), p99 {:.0} us, p99.9 {:.0} us, max {:.0} us, over budget {ot}/{blocks}",
        mt / 1e3,
        mt / budget as f64 * 100.0,
        pct(&mut t2, 0.99) as f64 / 1e3,
        pct(&mut t2, 0.999) as f64 / 1e3,
        *t2.last().unwrap() as f64 / 1e3
    );
    println!(
        "  ahead (audio thread keeps live+busses+mix): mean {:.0} us ({:.0} %), p99 {:.0} us, p99.9 {:.0} us, max {:.0} us, over budget {on}/{blocks}",
        mn / 1e3,
        mn / budget as f64 * 100.0,
        pct(&mut n2, 0.99) as f64 / 1e3,
        pct(&mut n2, 0.999) as f64 / 1e3,
        *n2.last().unwrap() as f64 / 1e3
    );
    println!(
        "  renderable ahead: mean {:.0} us per block ({:.0} % of a core)",
        ma / 1e3,
        ma / budget as f64 * 100.0
    );
    let _ = std::fs::remove_dir_all(tmp);
}
