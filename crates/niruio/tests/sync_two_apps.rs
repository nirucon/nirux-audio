//! NIRU SYNC between two processes, as two apps on one computer: each
//! runs `niruio::sync` over real UDP in a private folder and a simulated
//! audio thread (blocks of 256 frames at 48 kHz, woken by the clock with
//! the scheduler's real jitter) that places every block with a
//! `Follower`. The test reads both apps' (heard time, beat) samples and
//! checks that they agree on tempo and phase, that PLAY starts both at
//! beat 0, that a tempo change in the follower reaches the leader, and
//! that the follower takes over without a jump when the leader quits.
//!
//! The phase error is printed:
//! `cargo test -p niruio --release --test sync_two_apps -- --nocapture`.
use niruio::sync::{now_ns, Config, Follower, Shared, Sync};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

const N: usize = 256;
const SR: f64 = 48000.0;

fn sleep_until(t: i64) {
    let ts = libc::timespec {
        tv_sec: (t / 1_000_000_000) as libc::time_t,
        tv_nsec: (t % 1_000_000_000) as libc::c_long,
    };
    // SAFETY: a valid timespec.
    unsafe {
        libc::clock_nanosleep(
            libc::CLOCK_MONOTONIC,
            libc::TIMER_ABSTIME,
            &ts,
            std::ptr::null_mut(),
        )
    };
}

/// One app: `role` A (first, leads, presses PLAY at 1.5 s, quits at
/// 4.5 s) or B (joins later, changes the tempo at 3 s, runs to 6 s).
fn child(role: &str) {
    let tempo = if role == "A" { 72.0 } else { 90.0 };
    let shared = Shared::new();
    let sync = Sync::start(&Config::new(&format!("APP {role}"), tempo), shared.clone()).unwrap();
    let start = now_ns();
    let end = start
        + if role == "A" {
            4_500_000_000
        } else {
            5_500_000_000
        };
    let period = (N as f64 / SR * 1e9) as i64;
    let mut f = Follower::new();
    let mut next = start;
    let mut k = 0u64;
    let mut played = false;
    let mut retempo = false;
    while next < end {
        sleep_until(next);
        let now = now_ns();
        if let Some(tl) = shared.timeline() {
            let b = f.block(&tl, now, N, SR, 0);
            if k % 2 == 0 {
                println!(
                    "S {} {} {} {} {}",
                    b.heard_ns as i64,
                    b.beats,
                    b.playing as u8,
                    b.group_tempo,
                    shared.leader() as u8
                );
            }
        }
        let t = now - start;
        if role == "A" && !played && t > 1_500_000_000 {
            played = true;
            sync.set_playing(true);
        }
        if role == "B" && !retempo && t > 2_500_000_000 {
            retempo = true;
            sync.set_tempo(100.0);
        }
        k += 1;
        next += period;
    }
    drop(sync);
}

#[derive(Clone, Copy, Debug)]
struct S {
    t: i64,
    beats: f64,
    playing: bool,
    tempo: f64,
    lead: bool,
}

fn parse(out: &str) -> Vec<S> {
    out.lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            (v.len() == 6 && v[0] == "S").then(|| S {
                t: v[1].parse().unwrap(),
                beats: v[2].parse().unwrap(),
                playing: v[3] == "1",
                tempo: v[4].parse().unwrap(),
                lead: v[5] == "1",
            })
        })
        .collect()
}

/// B's beat at time `t` (between its two nearest samples).
fn beat_at(v: &[S], t: i64) -> Option<(f64, f64)> {
    let i = v.partition_point(|s| s.t <= t);
    if i == 0 || i >= v.len() {
        return None;
    }
    let (a, b) = (v[i - 1], v[i]);
    if (b.tempo - a.tempo).abs() > 1e-9 || b.beats < a.beats {
        return None;
    }
    let x = (t - a.t) as f64 / (b.t - a.t) as f64;
    Some((a.beats + (b.beats - a.beats) * x, a.tempo))
}

#[test]
fn two_apps_share_tempo_phase_play_and_hand_over() {
    if let Ok(role) = std::env::var("NIRUSYNC_TEST_CHILD") {
        child(&role);
        return;
    }
    let dir = std::env::temp_dir().join(format!("nirusync-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let exe = std::env::current_exe().unwrap();
    let spawn = |role: &str| {
        Command::new(&exe)
            .args([
                "--exact",
                "two_apps_share_tempo_phase_play_and_hand_over",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env("NIRUSYNC_TEST_CHILD", role)
            .env("NIRUAPP_SYNC_DIR", &dir)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let a = spawn("A");
    std::thread::sleep(Duration::from_millis(500));
    let b = spawn("B");
    let read = |c: std::process::Child| {
        let mut s = String::new();
        let out = c.wait_with_output().unwrap();
        assert!(out.status.success());
        for l in BufReader::new(&out.stdout[..]).lines() {
            s.push_str(&l.unwrap());
            s.push('\n');
        }
        parse(&s)
    };
    let va = read(a);
    let vb = read(b);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        va.len() > 300 && vb.len() > 300,
        "{} {}",
        va.len(),
        vb.len()
    );
    let a_end = va.last().unwrap().t;
    let b0 = vb[0].t;

    // B joined A's group: A's tempo (72), A leads, B follows.
    let early: Vec<&S> = vb
        .iter()
        .filter(|s| s.t > b0 + 500_000_000 && s.t < b0 + 2_000_000_000)
        .collect();
    assert!(
        early.iter().all(|s| s.tempo == 72.0 && !s.lead),
        "B did not follow A"
    );
    assert!(va.iter().filter(|s| s.t > b0 + 500_000_000).all(|s| s.lead));

    // The tempo B set (100) reached A.
    assert!(
        va.iter().rev().take(20).all(|s| s.tempo == 100.0),
        "A did not take B's tempo"
    );

    // PLAY in A started both at beat 0 at the same moment.
    let pa = va.iter().find(|s| s.playing).expect("A plays");
    let pb = vb.iter().find(|s| s.playing).expect("B plays");
    assert!(
        pa.beats < 0.05 && pb.beats < 0.05,
        "{} {}",
        pa.beats,
        pb.beats
    );

    // Phase: B's beat at A's sample times, away from the moments the
    // timeline was placed anew (start and tempo change: both jump).
    let events: Vec<i64> = vb
        .windows(2)
        .filter(|w| (w[1].tempo - w[0].tempo).abs() > 1e-9 || w[1].playing != w[0].playing)
        .map(|w| w[1].t)
        .collect();
    let mut errs = Vec::new();
    for s in va.iter().filter(|s| s.t > b0 + 1_000_000_000) {
        if events.iter().any(|e| (s.t - e).abs() < 300_000_000) {
            continue;
        }
        if let Some((bb, tempo)) = beat_at(&vb, s.t) {
            if tempo != s.tempo {
                continue;
            }
            let e = ((s.beats - bb) * 60e6 / tempo).abs(); // microseconds
            if std::env::var_os("NIRUSYNC_TEST_DEBUG").is_some() && e > 150.0 {
                eprintln!("t {:.3} s: {e:.0} us", (s.t - va[0].t) as f64 / 1e9);
            }
            errs.push(e);
        }
    }
    assert!(errs.len() > 100, "{} comparisons", errs.len());
    errs.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let p50 = errs[errs.len() / 2];
    let p99 = errs[errs.len() * 99 / 100];
    let max = *errs.last().unwrap();
    eprintln!(
        "NIRU SYNC two processes: phase difference p50 {p50:.1} us, p99 {p99:.1} us, max {max:.1} us ({} samples; one 48 kHz sample = 20.8 us)",
        errs.len()
    );
    assert!(max < 1000.0, "phase off by {max} us");

    // A quit: B leads and its beat goes on without a jump.
    let after: Vec<&S> = vb.iter().filter(|s| s.t > a_end + 1_000_000_000).collect();
    assert!(
        !after.is_empty() && after.iter().all(|s| s.lead),
        "B did not take over"
    );
    for w in vb.windows(2).filter(|w| w[0].t > a_end - 200_000_000) {
        let expect = (w[1].t - w[0].t) as f64 * w[0].tempo / 60e9;
        let got = w[1].beats - w[0].beats;
        assert!(
            (got - expect).abs() < 0.003,
            "jump at handover: {got} vs {expect}"
        );
    }
}
