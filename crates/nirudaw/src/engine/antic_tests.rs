//! 1.18 antic: anticipative rendering (`engine::ahead`). The tracks
//! rendered ahead must sound exactly as they do live (null tests, at
//! several block sizes, with a loop, with the producer on its own thread
//! and late), edits must be heard soon, and tracks moving between ahead
//! and live must neither click nor play twice.
use super::ahead::Config;
use super::host::{pair, Host};
use super::rt::{Cmd, Rt};
use crate::model::*;
use crate::ops::{Op, TrackField};
use std::sync::atomic::Ordering;

use super::tests::{op, tmp};

/// How the ahead side runs in a test.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Off: the reference.
    Off,
    /// On, the test renders the ring between blocks (deterministic).
    Pump,
    /// On, with the producer thread (timing as it comes).
    Thread,
}

struct Run {
    l: Vec<f32>,
    r: Vec<f32>,
    holds: u64,
    _host: Host,
    rt: Rt,
}

fn cfg(ms: u32) -> Config {
    Config {
        ms,
        edit_ms: 20,
        threads: 2,
        prio: 0,
        // The audio thread here is not real time and runs faster than
        // it: it waits for the chunk the producer is inside, so the
        // sound is the same whoever renders (the inline fallbacks).
        wait: 1000.0,
    }
}

/// Play `p` for `blocks` device blocks of `n` frames; `at(k, host, rt)`
/// runs before block `k` (edits, transport).
fn play(
    p: &Project,
    dir: &std::path::Path,
    n: usize,
    blocks: usize,
    mode: Mode,
    ms: u32,
    at: impl FnMut(usize, &mut Host, &mut Rt),
) -> Run {
    play_from(0, p, dir, n, blocks, mode, ms, at)
}

/// The reference for a run ahead: the engine as before, with `at` at
/// the blocks `b` played (`b` held its first `b.holds` blocks).
fn reference(
    b: &Run,
    p: &Project,
    dir: &std::path::Path,
    n: usize,
    blocks: usize,
    at: impl FnMut(usize, &mut Host, &mut Rt),
) -> Run {
    let h = b.holds as usize;
    let mut at = at;
    play_from(0, p, dir, n, blocks, Mode::Off, 100, move |k, host, rt| {
        at(k + h, host, rt)
    })
}

/// `play` with the transport started before block `pre`.
#[allow(clippy::too_many_arguments)]
fn play_from(
    pre: usize,
    p: &Project,
    dir: &std::path::Path,
    n: usize,
    blocks: usize,
    mode: Mode,
    ms: u32,
    mut at: impl FnMut(usize, &mut Host, &mut Rt),
) -> Run {
    let (mut host, mut rt) = pair(48000.0, None);
    if mode != Mode::Off {
        rt.set_ahead(Some(cfg(ms)), mode == Mode::Thread);
    }
    host.sync(p, dir);
    let input = vec![0.0f32; n];
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let (mut ol, mut or) = (Vec::new(), Vec::new());
    for k in 0..blocks {
        if k == pre {
            host.send(Cmd::Play);
        }
        at(k, &mut host, &mut rt);
        rt.process(&[&input, &input], [&mut l, &mut r, &mut c, &mut e]);
        if mode == Mode::Pump {
            rt.ahead().unwrap().pump();
        }
        if mode == Mode::Thread && k % 4 == 0 {
            // Faster than real time, but the producer gets some time.
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
        host.collect();
        ol.extend_from_slice(&l);
        or.extend_from_slice(&r);
    }
    let holds = if mode == Mode::Off {
        0
    } else {
        rt.status.ahead_holds.load(Ordering::Relaxed)
    };
    Run {
        l: ol,
        r: or,
        holds,
        _host: host,
        rt,
    }
}

/// `a` (with `ha` held blocks at its start) against `b` (with `hb`),
/// sample for sample over what both played. Returns the first frame
/// that differs (None: they null).
fn first_diff(a: &Run, b: &Run, n: usize) -> Option<usize> {
    let st = &b.rt.status;
    eprintln!(
        "ahead: tracks {} chunks {} inline {} underruns {} resyncs {} primes {} holds {} timeouts {} edits {}",
        st.ahead_tracks.load(Ordering::Relaxed),
        st.ahead_chunks.load(Ordering::Relaxed),
        st.ahead_inline.load(Ordering::Relaxed),
        st.ahead_underruns.load(Ordering::Relaxed),
        st.ahead_resyncs.load(Ordering::Relaxed),
        st.ahead_primes.load(Ordering::Relaxed),
        st.ahead_holds.load(Ordering::Relaxed),
        st.ahead_timeouts.load(Ordering::Relaxed),
        st.ahead_edits.load(Ordering::Relaxed),
    );
    let (sa, sb) = (a.holds as usize * n, b.holds as usize * n);
    let m = (a.l.len() - sa).min(b.l.len() - sb);
    let f = (0..m).find(|&i| a.l[sa + i] != b.l[sb + i] || a.r[sa + i] != b.r[sb + i]);
    if let Some(i) = f {
        let maxd = (i..m)
            .map(|k| (a.l[sa + k] - b.l[sb + k]).abs())
            .fold(0.0f32, f32::max);
        eprintln!(
            "first diff at {i}: {} vs {} (max diff after {maxd})",
            a.l[sa + i],
            b.l[sb + i]
        );
    }
    f
}

fn loudness(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32
}

/// A project with most kinds of tracks that may be rendered ahead and
/// some that may not: instruments with effects, audio tracks through
/// NIRUSTRIP and NIRUCOMP, a kit output, a bus with sends (live), an
/// armed monitored track (live), fader and pan automation.
fn project(dir: &std::path::Path) -> Project {
    let mut p = super::ahead_tests::big(dir);
    // The bus (live) through an EQ instead of the tape delay: the
    // transport holds a block or two at the start while the ring primes,
    // and a live plugin with free-running state (the delay's wow, flutter
    // and noise) runs those blocks there and not in the reference. What
    // is compared here is the tracks ahead, and the bus hears them.
    for t in p.tracks.iter_mut() {
        if t.kind == TrackKind::Bus {
            for f in &mut std::sync::Arc::make_mut(t).fx {
                f.plugin = "nirueq".into();
            }
        }
    }
    // Fader and pan automation on two tracks ahead (run at play time).
    let ids: Vec<u32> = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !t.arm)
        .map(|t| t.id)
        .take(2)
        .collect();
    op(
        &mut p,
        Op::SetLane {
            track: ids[0],
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, -12.0), (4.0, 0.0), (8.0, -6.0)],
                on: true,
            },
        },
    );
    op(
        &mut p,
        Op::SetLane {
            track: ids[1],
            lane: Lane {
                target: Target::Pan,
                points: vec![(0.0, -1.0), (8.0, 1.0)],
                on: true,
            },
        },
    );
    p
}

fn ahead_count(rt: &Rt) -> u32 {
    rt.status.ahead_tracks.load(Ordering::Relaxed)
}

#[test]
fn ahead_nulls_with_live_at_block_sizes() {
    let d = tmp("antic-null");
    let p = project(&d);
    for n in [64usize, 128, 480] {
        let blocks = 48_000 * 3 / n;
        let b = play(&p, &d, n, blocks, Mode::Pump, 100, |_, _, _| {});
        let a = reference(&b, &p, &d, n, blocks, |_, _, _| {});
        assert!(
            ahead_count(&b.rt) > 20,
            "tracks ahead: {}",
            ahead_count(&b.rt)
        );
        assert!(b.holds >= 1 && b.holds <= 2, "holds {}", b.holds);
        assert!(loudness(&a.l) > 1e-6);
        assert_eq!(first_diff(&a, &b, n), None, "block {n}");
        let st = &b.rt.status;
        assert_eq!(st.ahead_underruns.load(Ordering::Relaxed), 0);
        assert_eq!(st.ahead_resyncs.load(Ordering::Relaxed), 0);
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn ahead_nulls_across_the_loop() {
    let d = tmp("antic-loop");
    let mut p = project(&d);
    // 1.5 bars: the loop end falls inside a device block.
    p.looping = Range {
        on: true,
        start: 1.0,
        end: 7.0,
    };
    let n = 128;
    let blocks = 48_000 * 8 / n;
    let b = play(&p, &d, n, blocks, Mode::Pump, 100, |_, _, _| {});
    let a = reference(&b, &p, &d, n, blocks, |_, _, _| {});
    assert_eq!(first_diff(&a, &b, n), None);
    assert_eq!(b.rt.status.ahead_resyncs.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(d);
}

/// The producer on its own thread, the audio thread faster than real
/// time: the ring runs short and the audio thread renders chunks itself.
/// Whoever renders, the sound is the same.
#[test]
fn ahead_nulls_with_its_thread_and_inline_fallbacks() {
    let d = tmp("antic-thread");
    let p = project(&d);
    let n = 128;
    let blocks = 48_000 * 3 / n;
    let b = play(&p, &d, n, blocks, Mode::Thread, 100, |_, _, _| {});
    let a = reference(&b, &p, &d, n, blocks, |_, _, _| {});
    let st = &b.rt.status;
    assert_eq!(st.ahead_underruns.load(Ordering::Relaxed), 0);
    assert_eq!(st.ahead_resyncs.load(Ordering::Relaxed), 0);
    assert!(st.ahead_chunks.load(Ordering::Relaxed) > 0);
    assert_eq!(first_diff(&a, &b, n), None);
    let _ = std::fs::remove_dir_all(d);
}

/// A fader, a mute and a send level act at once (they run at play time),
/// exactly as live.
#[test]
fn ahead_mix_edits_act_at_once() {
    let d = tmp("antic-mix");
    let p = project(&d);
    let id = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !t.arm)
        .nth(3)
        .unwrap()
        .id;
    let mut p2 = p.clone();
    op(
        &mut p2,
        Op::SetTrack {
            id,
            field: TrackField::Volume(-20.0),
        },
    );
    let mut p3 = p2.clone();
    op(
        &mut p3,
        Op::SetTrack {
            id,
            field: TrackField::Mute(true),
        },
    );
    let n = 128;
    let blocks = 48_000 * 3 / n;
    let script = |holds: usize| {
        let (p2, p3, d) = (p2.clone(), p3.clone(), d.clone());
        move |k: usize, h: &mut Host, _: &mut Rt| {
            if k == 100 + holds {
                h.sync(&p2, &d);
            }
            if k == 200 + holds {
                h.sync(&p3, &d);
            }
        }
    };
    let b = play(&p, &d, n, blocks, Mode::Pump, 100, script(1));
    assert_eq!(b.holds, 1);
    let a = reference(&b, &p, &d, n, blocks, script(1));
    assert_eq!(first_diff(&a, &b, n), None);
    let _ = std::fs::remove_dir_all(d);
}

/// A plugin parameter edit on a track ahead is heard within the ring's
/// depth; while edits go on, within the edit depth.
#[test]
fn ahead_plugin_edits_are_heard_soon() {
    let d = tmp("antic-edit");
    let p = project(&d);
    let t = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio && !t.arm && !t.fx.is_empty())
        .unwrap();
    let slot = t.fx[0].id;
    let n = 128;
    let blocks = 48_000 * 3 / n;
    let ms = 100;
    let (k1, k2) = (60usize, 200usize);
    let edit = |on: bool| {
        move |k: usize, h: &mut Host, _: &mut Rt| {
            if !on {
                return;
            }
            let s = &h.slots[&slot].shared;
            if k == k1 {
                s.set(19, s.get(19) - 6.0); // NIRUCOMP OUTPUT (dB)
            }
            if k == k2 {
                s.set(19, s.get(19) - 12.0);
            }
        }
    };
    let base = play(&p, &d, n, blocks, Mode::Pump, ms, edit(false));
    let b = play(&p, &d, n, blocks, Mode::Pump, ms, edit(true));
    let first = (0..base.l.len())
        .find(|&i| base.l[i] != b.l[i] || base.r[i] != b.r[i])
        .expect("the edit is heard");
    let late = first as i64 - (k1 * n) as i64;
    assert!(
        late >= 0 && late <= (ms as i64 * 48) + 2 * n as i64,
        "first edit {late} frames late"
    );
    assert!(b.rt.status.ahead_edits.load(Ordering::Relaxed) >= 1);
    // The second edit: compared with a run that has only the first.
    let one = |k: usize, h: &mut Host, _: &mut Rt| {
        let s = &h.slots[&slot].shared;
        if k == k1 {
            s.set(19, s.get(19) - 6.0); // NIRUCOMP OUTPUT (dB)
        }
    };
    let c = play(&p, &d, n, blocks, Mode::Pump, ms, one);
    let second = (k2 * n..c.l.len())
        .find(|&i| c.l[i] != b.l[i] || c.r[i] != b.r[i])
        .expect("the second edit is heard");
    let late2 = second - k2 * n;
    assert!(late2 <= 20 * 48 + 2 * n, "second edit {late2} frames late");
    let _ = std::fs::remove_dir_all(d);
}

/// Arming a track ahead while playing: it goes live at a chunk (within
/// the depth) and plays on from exactly where it was: with a silent input
/// (arming changes nothing else) the sound nulls with the track armed
/// live at the same time. Disarming keeps it live until the next start.
#[test]
fn ahead_arm_moves_a_track_live_without_a_seam() {
    let d = tmp("antic-arm");
    let p = project(&d);
    let id = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !t.arm)
        .nth(5)
        .unwrap()
        .id;
    let mut armed = p.clone();
    op(
        &mut armed,
        Op::SetTrack {
            id,
            field: TrackField::Arm(true),
        },
    );
    let n = 128;
    let blocks = 48_000 * 3 / n;
    let script = |holds: usize| {
        let (armed, p, d) = (armed.clone(), p.clone(), d.clone());
        move |k: usize, h: &mut Host, _: &mut Rt| {
            if k == 100 + holds {
                h.sync(&armed, &d);
            }
            if k == 250 + holds {
                h.sync(&p, &d);
            }
        }
    };
    let before = std::cell::Cell::new(0u32);
    let b = play(&p, &d, n, blocks, Mode::Pump, 100, {
        let s = script(1);
        let before = &before;
        move |k, h, rt: &mut Rt| {
            if k == 100 {
                before.set(ahead_count(rt));
            }
            s(k, h, rt)
        }
    });
    assert_eq!(b.holds, 1);
    let a = reference(&b, &p, &d, n, blocks, script(1));
    assert_eq!(first_diff(&a, &b, n), None);
    // It left, and (disarmed again) stays live until the next start.
    assert_eq!(ahead_count(&b.rt) + 1, before.get());
    let _ = std::fs::remove_dir_all(d);
}

/// A jump while playing primes the ring again at the new place (a short
/// hold), never underruns; stop gives every track back; a new start
/// takes them again.
#[test]
fn ahead_locate_stop_and_start() {
    let d = tmp("antic-locate");
    let p = project(&d);
    let n = 128;
    let blocks = 48_000 * 4 / n;
    let b = play(&p, &d, n, blocks, Mode::Pump, 100, |k, h, _| {
        if k == 120 {
            h.send(Cmd::Locate(48_000 * 2));
        }
        if k == 250 {
            h.send(Cmd::Stop);
        }
        if k == 300 {
            h.send(Cmd::Locate(0));
            h.send(Cmd::Play);
        }
    });
    let st = &b.rt.status;
    assert_eq!(st.ahead_underruns.load(Ordering::Relaxed), 0);
    assert_eq!(st.ahead_primes.load(Ordering::Relaxed), 3);
    assert!(b.holds <= 6, "holds {}", b.holds);
    assert!(ahead_count(&b.rt) > 20);
    // Sound after the jump and after the new start.
    assert!(loudness(&b.l[125 * n..240 * n]) > 1e-6);
    assert!(loudness(&b.l[305 * n..]) > 1e-6);
    // Stopped: every track is live.
    let c = play(&p, &d, n, 200, Mode::Pump, 100, |k, h, _| {
        if k == 100 {
            h.send(Cmd::Stop);
        }
    });
    assert_eq!(ahead_count(&c.rt), 0);
    let _ = std::fs::remove_dir_all(d);
}

/// Off (the default): nothing of it runs.
#[test]
fn ahead_off_means_the_engine_as_before() {
    let d = tmp("antic-off");
    let p = project(&d);
    let n = 128;
    let a = play(&p, &d, n, 200, Mode::Off, 100, |_, _, _| {});
    assert!(a.rt.ahead().is_none());
    assert_eq!(ahead_count(&a.rt), 0);
    assert_eq!(a.rt.status.ahead_chunks.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(d);
}
