//! Watch NIRU SYNC from the side: joins the group (as the youngest, so it
//! follows) and prints the leader, the peers, the tempo, play and the beat
//! every half second.
//!   cargo run -p niruio --example sync_probe -- [SECONDS] [play|stop]
//! `play` or `stop` is sent once after a second (as PLAY in an app would).
use niruio::sync::{Config, Shared, Sync};
use std::time::{Duration, Instant};

fn now_ns() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid timespec to fill.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec * 1_000_000_000 + ts.tv_nsec
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let secs: u64 = a.first().and_then(|s| s.parse().ok()).unwrap_or(5);
    let action = a.get(1).cloned();
    let shared = Shared::new();
    let sync = match Sync::start(&Config::new("PROBE", 120.0), shared.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sync_probe: {e}");
            std::process::exit(1);
        }
    };
    let t0 = Instant::now();
    let mut sent = false;
    let mut last: Option<(i64, f64)> = None;
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(500));
        if !sent && t0.elapsed() >= Duration::from_secs(1) {
            match action.as_deref() {
                Some("play") => sync.set_playing(true),
                Some("stop") => sync.set_playing(false),
                _ => {}
            }
            sent = true;
        }
        let t = now_ns();
        let Some(tl) = shared.timeline() else {
            println!("{:5.1} s  no timeline yet", t0.elapsed().as_secs_f64());
            continue;
        };
        let beat = tl.beat_at(t);
        // The beat should move by tempo/60 per second, whoever leads.
        let step = last.map(|(lt, lb)| {
            let want = (t - lt) as f64 * tl.tempo / 60e9;
            (beat - lb) - want
        });
        last = Some((t, beat));
        println!(
            "{:5.1} s  leader {:<12} peers {}  {:6.1} BPM  {}  beat {:8.3}{}",
            t0.elapsed().as_secs_f64(),
            shared.leader_name(),
            shared.peers(),
            tl.tempo,
            if tl.playing { "PLAY" } else { "STOP" },
            beat,
            step.map(|d| format!("  step error {d:+.4} beats"))
                .unwrap_or_default()
        );
    }
}
