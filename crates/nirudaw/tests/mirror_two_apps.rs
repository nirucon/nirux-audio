//! NIRUDAW mirroring between two processes on this computer: the child
//! leads (with its clock skewed by a known amount, as a second laptop's
//! clock would be), the test follows. Discovery goes through the
//! announce sent to 127.0.0.1 (and multicast on the real interfaces);
//! the project and its media arrive first, then the ops in order and the
//! transport, whose clock offset is checked against the skew. Then the
//! leader is killed (SIGKILL, no goodbye: a pulled cable or a crash):
//! LEADER LOST, and take over makes the follower independent.
//!
//! Real two-laptop and direct-cable runs are not part of this test.
//!
//! `cargo test --test mirror_two_apps -- --nocapture` prints the numbers.
use nirudaw::mirror::{
    discover_on, expected_sample, now_ns, nudge_frames, Follower, Leader, LeaderConfig, Msg,
};
use nirudaw::model::{AudioTake, Clip, ClipData, Project, TrackKind};
use nirudaw::ops::{self, Op};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SKEW: i64 = 3_141_592_653;
const RATE: u32 = 48000;

fn project() -> Project {
    let mut p = Project::new("Two apps");
    ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Vox".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let track = p.tracks[0].id;
    ops::apply(
        &mut p,
        &Op::AddClip {
            track,
            clip: Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "v".into(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: 48000,
                    takes: vec![AudioTake {
                        file: "media/vox.wav".into(),
                        src: 0,
                    }],
                    fade_in: 0,
                    fade_out: 0,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            },
        },
    )
    .unwrap();
    p
}

fn media() -> Vec<u8> {
    (0..5_000_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

/// The leader process: lead until killed. Transport every 50 ms, an Op
/// every 10 ms.
fn child(dir: PathBuf, announce: u16) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/vox.wav"), media()).unwrap();
    let mut cfg = LeaderConfig::new("childlead", 0);
    cfg.announce_port = announce;
    cfg.clock_skew_ns = SKEW;
    let l = Leader::start_with(cfg).unwrap();
    l.project(&project(), &dir, 1);
    println!("PORT {}", l.port());
    let start = l.now_ns();
    let mut v = 2u64;
    loop {
        for _ in 0..5 {
            l.send(&Msg::Op {
                op: Op::SetNotes {
                    notes: format!("{v}"),
                },
                version: v,
            });
            v += 1;
            std::thread::sleep(Duration::from_millis(10));
        }
        let ln = l.now_ns();
        l.send(&Msg::Transport {
            playing: true,
            sample: ((ln - start) as i128 * RATE as i128 / 1_000_000_000) as i64,
            leader_ns: ln,
            rate: RATE,
        });
    }
}

#[test]
fn mirror_two_apps() {
    let announce = 48600 + (std::process::id() % 300) as u16;
    if let Ok(dir) = std::env::var("NIRUDAW_MIRROR_CHILD") {
        child(PathBuf::from(dir), announce_from_env());
        return;
    }
    let base = std::env::temp_dir().join(format!("nirudaw-mirror2-{}", std::process::id()));
    let ldir = base.join("lead");
    let root = base.join("follow");
    std::fs::create_dir_all(&root).unwrap();
    let kid = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "mirror_two_apps",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NIRUDAW_MIRROR_CHILD", &ldir)
        .env("NIRUDAW_MIRROR_ANNOUNCE", announce.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut kid = Kid(kid);
    let mut lines = BufReader::new(kid.0.stdout.take().unwrap()).lines();
    let port: u16 = loop {
        let l = lines.next().unwrap().unwrap();
        // The harness may print "test mirror_two_apps ... " first.
        if let Some(i) = l.find("PORT ") {
            break l[i + 5..].trim().parse().unwrap();
        }
    };
    // Discovery from the other process.
    let t = Instant::now();
    let peers = discover_on(announce, Duration::from_millis(1500));
    eprintln!("discovered in {:?}: {peers:?}", t.elapsed());
    let peer = peers
        .iter()
        .find(|p| p.name == "childlead" && p.addr.port() == port)
        .expect("the leader is found");
    let f = Follower::connect(&peer.addr.to_string(), "follower", &root);
    let t = Instant::now();
    let mut got = Vec::new();
    while !got.iter().any(|m| matches!(m, Msg::Project { .. })) {
        assert!(t.elapsed() < Duration::from_secs(10), "{}", f.status());
        got.extend(f.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("project + 5 MB media in {:?}", t.elapsed());
    assert!(matches!(&got[0], Msg::Project { project: p, .. } if **p == project()));
    let dir = f.dir().unwrap();
    assert_eq!(std::fs::read(dir.join("media/vox.wav")).unwrap(), media());

    // Ops in order, transport against the known skew, for 3 seconds.
    let mut versions = Vec::new();
    let mut offset_err = Vec::new();
    let mut pos_err = Vec::new();
    let mut nudges = 0;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        got.extend(f.poll());
        for m in got.drain(..) {
            match m {
                Msg::Op { version, .. } => versions.push(version),
                Msg::Transport {
                    sample,
                    leader_ns,
                    rate,
                    ..
                } => {
                    let Some(c) = f.clock() else { continue };
                    offset_err.push((c.offset_ns - SKEW).abs());
                    // A follower running exactly in time (from the true
                    // skew): its position now, against the computed one.
                    let now = now_ns();
                    let truth = sample
                        + ((now + SKEW - leader_ns) as i128 * rate as i128 / 1_000_000_000) as i64;
                    let e = expected_sample(sample, leader_ns, now, c.offset_ns, rate);
                    pos_err.push((e - truth).abs());
                    if nudge_frames(sample, leader_ns, truth, now, c.offset_ns, rate) != 0 {
                        nudges += 1;
                    }
                    // 20 ms behind: nudged forward by about 960 frames.
                    let n = nudge_frames(sample, leader_ns, truth - 960, now, c.offset_ns, rate);
                    assert!((n - 960).abs() < 48, "{n}");
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(versions.len() > 100);
    assert!(
        versions.windows(2).all(|w| w[1] == w[0] + 1),
        "ops in order"
    );
    offset_err.sort_unstable();
    pos_err.sort_unstable();
    let med = offset_err[offset_err.len() / 2];
    let worst = *offset_err.last().unwrap();
    eprintln!(
        "{} transports: clock offset error median {:.3} ms worst {:.3} ms; position error worst {} frames; rtt {:.3} ms; false nudges {nudges}",
        offset_err.len(),
        med as f64 / 1e6,
        worst as f64 / 1e6,
        pos_err.last().unwrap(),
        f.clock().unwrap().rtt_ns as f64 / 1e6
    );
    assert!(worst < 2_000_000, "offset within 2 ms");
    assert_eq!(nudges, 0);
    assert!(f.status().starts_with("FOLLOWING "), "{}", f.status());

    // The leader dies without a goodbye.
    let t = Instant::now();
    kid.0.kill().unwrap();
    let _ = kid.0.wait();
    while f.status() != "LEADER LOST: playing on" {
        assert!(t.elapsed() < Duration::from_secs(3), "{}", f.status());
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("leader killed -> LEADER LOST in {:?}", t.elapsed());
    f.take_over();
    assert_eq!(f.status(), "INDEPENDENT");
    assert!(f.poll().is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

fn announce_from_env() -> u16 {
    std::env::var("NIRUDAW_MIRROR_ANNOUNCE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap()
}

/// The leader process, killed if the test fails early.
struct Kid(std::process::Child);

impl Drop for Kid {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
