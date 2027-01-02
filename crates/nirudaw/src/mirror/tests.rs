//! Mirror tests on 127.0.0.1 (two ends in one process; the two-process
//! test is tests/mirror_two_apps.rs). Real two-laptop and direct-cable
//! tests need two computers and are not run here.
use super::*;
use crate::model::{AudioTake, Clip, TrackKind};
use std::sync::atomic::AtomicU16;
use std::time::Instant;

/// Announce ports for tests, away from the real one and from each other.
static NEXT_PORT: AtomicU16 = AtomicU16::new(0);

fn test_port() -> u16 {
    let base = 47800 + (std::process::id() % 400) as u16 * 8;
    base + NEXT_PORT.fetch_add(1, Ordering::Relaxed) % 8
}

fn tmpdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirudaw-mirror-{tag}-{}-{}",
        std::process::id(),
        random_u64()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A project with one audio clip on `file`.
pub(crate) fn project_with(file: &str) -> Project {
    let mut p = Project::new("Mirror test");
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Gtr".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let track = p.tracks[0].id;
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track,
            clip: Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "a".into(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: 1000,
                    takes: vec![AudioTake {
                        file: file.into(),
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

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn cfg(name: &str) -> LeaderConfig {
    LeaderConfig {
        name: name.into(),
        port: 0,
        announce_port: test_port(),
        multicast: false,
        broadcast: false,
        loopback: true,
        clock_skew_ns: 0,
    }
}

/// Poll until `f` gives Some or `ms` pass.
fn wait<T>(ms: u64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if Instant::now() > end {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn addr(l: &Leader) -> String {
    format!("127.0.0.1:{}", l.port())
}

#[test]
fn base64_round_trips() {
    for n in 0..70 {
        let d = noise(n, n as u64 + 3);
        assert_eq!(b64_decode(&b64_encode(&d)).unwrap(), d, "{n}");
    }
    assert_eq!(b64_encode(b"Man"), "TWFu");
    assert_eq!(b64_encode(b"Ma"), "TWE=");
    assert!(b64_decode("TW=u").is_none() || b64_decode("TW=u") != Some(b"Man".to_vec()));
    assert!(b64_decode("abc").is_none());
    assert!(b64_decode("a*cd").is_none());
}

#[test]
fn media_paths_stay_in_the_folder() {
    assert_eq!(safe_rel("media/a.wav"), Some(PathBuf::from("media/a.wav")));
    assert_eq!(
        safe_rel("./media/a.wav"),
        Some(PathBuf::from("media/a.wav"))
    );
    for bad in ["", "/etc/passwd", "../x", "media/../../x", "a\0b", "."] {
        assert_eq!(safe_rel(bad), None, "{bad:?}");
    }
    assert_eq!(folder_name("Song"), "Song (mirror)");
    assert_eq!(folder_name("../a/b"), "_a_b (mirror)");
    assert_eq!(folder_name(""), "project (mirror)");
}

#[test]
fn media_hash_sees_changes_at_both_ends() {
    let d = tmpdir("hash");
    let f = d.join("a.bin");
    let mut data = noise(300_000, 1);
    std::fs::write(&f, &data).unwrap();
    let (s0, h0) = media_hash(&f).unwrap();
    assert_eq!(s0, 300_000);
    data[10] ^= 1;
    std::fs::write(&f, &data).unwrap();
    let (_, h1) = media_hash(&f).unwrap();
    data[10] ^= 1;
    data[299_990] ^= 1;
    std::fs::write(&f, &data).unwrap();
    let (_, h2) = media_hash(&f).unwrap();
    assert!(h0 != h1 && h0 != h2 && h1 != h2);
    std::fs::write(&f, b"").unwrap();
    assert_eq!(media_hash(&f).unwrap().0, 0);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn drift_nudges_only_above_ten_ms() {
    let rate = 48000;
    // Leader at sample 48000 at its time 10 s; offset +2 s (leader ahead).
    let (s, t, off) = (48_000i64, 10_000_000_000i64, 2_000_000_000i64);
    // Local time 8.5 s = leader 10.5 s: expected 48000 + 24000.
    assert_eq!(expected_sample(s, t, 8_500_000_000, off, rate), 72_000);
    // 9 ms behind: left alone; 11 ms behind: skip 528 frames.
    assert_eq!(
        nudge_frames(s, t, 72_000 - 432, 8_500_000_000, off, rate),
        0
    );
    assert_eq!(
        nudge_frames(s, t, 72_000 - 528, 8_500_000_000, off, rate),
        528
    );
    // 20 ms ahead: repeat 960 frames.
    assert_eq!(nudge_frames(s, t, 72_960, 8_500_000_000, off, rate), -960);
    assert!((drift_ms(s, t, 72_960, 8_500_000_000, off, rate) + 20.0).abs() < 1e-9);
    // A start announced 50 ms ahead: play at the same instant.
    let st = start_plan(0, 10_050_000_000, 8_000_000_000, off, rate);
    assert_eq!(
        st,
        Start {
            at_ns: 8_050_000_000,
            sample: 0
        }
    );
    // A start already 100 ms past: play now, 4800 frames in.
    let st = start_plan(0, 10_000_000_000, 8_100_000_000, off, rate);
    assert_eq!(
        st,
        Start {
            at_ns: 8_100_000_000,
            sample: 4800
        }
    );
}

#[test]
fn param_diff_sends_only_changes() {
    let mut d = ParamDiff::new();
    assert_eq!(
        d.changed(3, &[0.5, 0.25]),
        Some(Msg::Params {
            slot: 3,
            values: vec![(0, 0.5), (1, 0.25)]
        })
    );
    assert_eq!(d.changed(3, &[0.5, 0.25]), None);
    assert_eq!(
        d.changed(3, &[0.5, 0.3, 1.0]),
        Some(Msg::Params {
            slot: 3,
            values: vec![(1, 0.3), (2, 1.0)]
        })
    );
    d.forget(Some(3));
    assert!(d.changed(3, &[0.5]).is_some());
}

#[test]
fn messages_round_trip_as_json() {
    let ms = vec![
        Msg::Hello {
            name: "a".into(),
            host: "h".into(),
            version: "1".into(),
            proto: PROTO,
        },
        Msg::Transport {
            playing: true,
            sample: -5,
            leader_ns: 7,
            rate: 48000,
        },
        Msg::Live {
            part: 1,
            next: 2,
            change_at: Some(16.0),
        },
        Msg::Params {
            slot: 1,
            values: vec![(2, 0.5)],
        },
        Msg::Op {
            op: Op::SetName { name: "x".into() },
            version: 4,
        },
        Msg::Bye,
    ];
    for m in ms {
        let f = frame(&m).unwrap();
        let back: Msg = crate::ipc::recv(&mut std::io::Cursor::new(f.to_vec())).unwrap();
        assert_eq!(back, m);
    }
}

#[test]
fn discovery_over_loopback_unicast() {
    let c = cfg("loop");
    let port = c.announce_port;
    let l = Leader::start_with(c).unwrap();
    let peers = discover_on(port, Duration::from_millis(2500));
    let p = peers.iter().find(|p| p.name == "loop").expect("found");
    assert_eq!(p.addr.port(), l.port());
    assert_eq!(p.version, env!("CARGO_PKG_VERSION"));
}

/// Multicast with IP_MULTICAST_LOOP over this computer's interfaces (no
/// unicast to 127.0.0.1). Skipped (with a note) when no interface but
/// lo is up.
#[test]
fn discovery_over_multicast() {
    if !interfaces().iter().any(|i| !i.loopback) {
        eprintln!("discovery_over_multicast: no network interface, skipped");
        return;
    }
    let mut c = cfg("mcast");
    c.loopback = false;
    c.multicast = true;
    let port = c.announce_port;
    let _l = Leader::start_with(c).unwrap();
    let peers = discover_on(port, Duration::from_millis(2500));
    eprintln!("multicast peers: {peers:?}");
    assert!(peers.iter().any(|p| p.name == "mcast"), "{peers:?}");
}

/// Broadcast to every interface's broadcast address (what reaches a
/// link-local direct cable).
#[test]
fn discovery_over_broadcast() {
    if !interfaces()
        .iter()
        .any(|i| i.broadcast.is_some() && !i.loopback)
    {
        eprintln!("discovery_over_broadcast: no broadcast interface, skipped");
        return;
    }
    let mut c = cfg("bcast");
    c.loopback = false;
    c.broadcast = true;
    let port = c.announce_port;
    let _l = Leader::start_with(c).unwrap();
    let peers = discover_on(port, Duration::from_millis(2500));
    eprintln!("broadcast peers: {peers:?}");
    if peers.is_empty() && !broadcast_reaches_this_computer() {
        eprintln!(
            "discovery_over_broadcast: this computer does not deliver its own \
             broadcasts (firewall); only the sending was exercised"
        );
        return;
    }
    assert!(peers.iter().any(|p| p.name == "bcast"), "{peers:?}");
}

/// Whether a datagram to an interface's broadcast address comes back to
/// a socket on this computer (a firewall may drop it).
fn broadcast_reaches_this_computer() -> bool {
    let Some(b) = interfaces()
        .iter()
        .filter(|i| !i.loopback)
        .find_map(|i| i.broadcast)
    else {
        return false;
    };
    let port = test_port();
    let Ok(r) = shared_udp(port) else {
        return false;
    };
    let s = UdpSocket::bind("0.0.0.0:0").unwrap();
    s.set_broadcast(true).unwrap();
    let _ = s.send_to(b"x", SocketAddrV4::new(b, port));
    r.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    r.recv_from(&mut [0u8; 8]).is_ok()
}

#[test]
fn project_media_and_ops_arrive_in_order() {
    let ldir = tmpdir("lead");
    let froot = tmpdir("follow");
    std::fs::create_dir_all(ldir.join("media")).unwrap();
    let data = noise(3 * CHUNK + 1234, 9);
    std::fs::write(ldir.join("media/a.wav"), &data).unwrap();
    let p = project_with("media/a.wav");
    let l = Leader::start_with(cfg("ops")).unwrap();
    l.project(&p, &ldir, 1);
    l.send(&Msg::Params {
        slot: 7,
        values: vec![(1, 0.5)],
    });
    l.send(&Msg::Params {
        slot: 7,
        values: vec![(1, 0.75), (2, 0.1)],
    });
    // Ops before the follower joins come with the snapshot.
    for i in 0..10 {
        l.send(&Msg::Op {
            op: Op::SetNotes {
                notes: format!("n{i}"),
            },
            version: 2 + i,
        });
    }
    let f = Follower::connect(&addr(&l), "backup", &froot);
    let mut got = Vec::new();
    let t0 = Instant::now();
    wait(5000, || {
        got.extend(f.poll());
        got.iter()
            .any(|m| matches!(m, Msg::Op { version: 11, .. }))
            .then_some(())
    })
    .expect("snapshot");
    eprintln!("project + 3.8 MB media + 10 ops: {:?}", t0.elapsed());
    match &got[0] {
        Msg::Project {
            project,
            version: 1,
            media,
        } => {
            assert_eq!(**project, p);
            assert_eq!(media.len(), 1);
        }
        m => panic!("first {m:?}"),
    }
    let dir = f.dir().unwrap();
    assert_eq!(dir, froot.join("Mirror test (mirror)"));
    assert_eq!(std::fs::read(dir.join("media/a.wav")).unwrap(), data);
    assert!(f.status().starts_with("FOLLOWING "), "{}", f.status());
    // Then live ops, in order, while the follower keeps up.
    for i in 0..2000u64 {
        l.send(&Msg::Op {
            op: Op::SetNotes {
                notes: format!("m{i}"),
            },
            version: 100 + i,
        });
    }
    wait(5000, || {
        got.extend(f.poll());
        got.iter()
            .any(|m| matches!(m, Msg::Op { version: 2099, .. }))
            .then_some(())
    })
    .expect("ops");
    let versions: Vec<u64> = got
        .iter()
        .filter_map(|m| match m {
            Msg::Op { version, .. } => Some(*version),
            _ => None,
        })
        .collect();
    let want: Vec<u64> = (2..12).chain(100..2100).collect();
    assert_eq!(versions, want);
    // The parameter values merged into one message for the late joiner.
    assert!(got.contains(&Msg::Params {
        slot: 7,
        values: vec![(1, 0.75), (2, 0.1)]
    }));
    // A second project with the same media: nothing is fetched again.
    let mut p2 = p.clone();
    p2.notes = "two".into();
    l.project(&p2, &ldir, 3000);
    let m = wait(3000, || {
        f.poll()
            .into_iter()
            .find(|m| matches!(m, Msg::Project { .. }))
    });
    assert!(matches!(m, Some(Msg::Project { version: 3000, .. })));
    // A new recording: Have, fetched, then delivered as Have.
    let rec = noise(1000, 4);
    std::fs::write(ldir.join("media/rec.wav"), &rec).unwrap();
    l.media("media/rec.wav");
    let m = wait(3000, || {
        f.poll().into_iter().find(|m| matches!(m, Msg::Have { .. }))
    });
    assert!(matches!(&m, Some(Msg::Have { file, size: 1000, .. }) if file == "media/rec.wav"));
    assert_eq!(std::fs::read(dir.join("media/rec.wav")).unwrap(), rec);
    let infos = l.followers();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].name, "backup");
    assert!(l.status().contains("LEADING ops: "), "{}", l.status());
    drop(f);
    let _ = std::fs::remove_dir_all(&ldir);
    let _ = std::fs::remove_dir_all(&froot);
}

#[test]
fn the_clock_offset_is_measured() {
    let mut c = cfg("clock");
    c.clock_skew_ns = 123_456_789;
    let l = Leader::start_with(c).unwrap();
    let root = tmpdir("clock");
    let f = Follower::connect(&addr(&l), "b", &root);
    let c = wait(3000, || f.clock().filter(|_| f.frames() > 8)).expect("clock");
    let err = (c.offset_ns - 123_456_789).abs();
    eprintln!("offset error {err} ns, rtt {} ns", c.rtt_ns);
    assert!(err < 1_000_000, "{c:?}");
    // The leader's transport turned into the follower's position.
    let ln = l.now_ns();
    l.send(&Msg::Transport {
        playing: true,
        sample: 0,
        leader_ns: ln,
        rate: 48000,
    });
    let m = wait(2000, || {
        f.poll()
            .into_iter()
            .find(|m| matches!(m, Msg::Transport { .. }))
    })
    .unwrap();
    if let Msg::Transport {
        sample,
        leader_ns,
        rate,
        ..
    } = m
    {
        let now = now_ns();
        let e = expected_sample(sample, leader_ns, now, c.offset_ns, rate);
        let truth = ((now + 123_456_789 - ln) as f64 * 48e-6) as i64;
        assert!((e - truth).abs() < 48, "{e} {truth}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_lost_leader_is_seen_and_a_new_one_followed() {
    let root = tmpdir("lost");
    let l = Leader::start_with(cfg("lost")).unwrap();
    let port = l.port();
    let f = Follower::connect(&addr(&l), "b", &root);
    wait(3000, || f.following().then_some(())).expect("following");
    // Stopped leader (goodbye).
    let t = Instant::now();
    drop(l);
    wait(3000, || {
        (f.status() == "LEADER LOST: playing on").then_some(())
    })
    .expect("lost");
    eprintln!("leader gone -> LEADER LOST in {:?}", t.elapsed());
    // The leader comes back on the same port: followed again.
    let mut c = cfg("lost");
    c.port = port;
    let l2 = Leader::start_with(c).unwrap();
    l2.send(&Msg::Live {
        part: 2,
        next: 3,
        change_at: None,
    });
    let t = Instant::now();
    let m = wait(5000, || {
        f.poll().into_iter().find(|m| matches!(m, Msg::Live { .. }))
    });
    assert_eq!(
        m,
        Some(Msg::Live {
            part: 2,
            next: 3,
            change_at: None
        })
    );
    eprintln!("reconnected in {:?}", t.elapsed());
    assert!(f.following());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_silent_leader_is_lost() {
    // A "leader" that accepts and then says nothing (a cable pulled
    // looks like this: no FIN, no data).
    let lis = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = lis.local_addr().unwrap().to_string();
    let root = tmpdir("silent");
    let hold = thread::spawn(move || {
        let (mut s, _) = lis.accept().unwrap();
        let h = frame(&Msg::Hello {
            name: "mute".into(),
            host: String::new(),
            version: "x".into(),
            proto: PROTO,
        })
        .unwrap();
        s.write_all(&h).unwrap();
        thread::sleep(Duration::from_millis(3500));
    });
    let f = Follower::connect(&a, "b", &root);
    wait(2000, || f.following().then_some(())).expect("following");
    let t = Instant::now();
    wait(4000, || f.status().starts_with("LEADER LOST").then_some(())).expect("lost");
    let e = t.elapsed();
    eprintln!("silent leader -> LEADER LOST in {e:?}");
    assert!(e < Duration::from_millis(2500));
    hold.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn take_over_stops_following_at_once() {
    let root = tmpdir("take");
    let l = Leader::start_with(cfg("take")).unwrap();
    let f = Follower::connect(&addr(&l), "b", &root);
    wait(3000, || (l.followers().len() == 1).then_some(())).expect("joined");
    let t = Instant::now();
    f.take_over();
    assert!(t.elapsed() < Duration::from_millis(5));
    assert_eq!(f.status(), "INDEPENDENT");
    l.send(&Msg::Live {
        part: 1,
        next: 1,
        change_at: None,
    });
    thread::sleep(Duration::from_millis(200));
    assert!(f.poll().is_empty());
    wait(3000, || l.followers().is_empty().then_some(())).expect("leader dropped it");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_slow_follower_is_dropped_and_send_never_waits() {
    let l = Leader::start_with(cfg("slow")).unwrap();
    // Connects and never reads.
    let s = TcpStream::connect(addr(&l)).unwrap();
    wait(2000, || (l.followers().len() == 1).then_some(())).expect("joined");
    let big = Msg::SlotState {
        slot: 1,
        state: "x".repeat(1 << 20),
    };
    let mut took: Vec<Duration> = (0..300)
        .map(|_| {
            let t = Instant::now();
            l.send(&big);
            t.elapsed()
        })
        .collect();
    took.sort();
    let (p90, worst) = (took[took.len() * 9 / 10], took[took.len() - 1]);
    eprintln!("send of 1 MB to a stuck follower: p90 {p90:?}, worst {worst:?}");
    // A send that waited for the follower would take seconds; a busy test
    // host can still stretch a single copy, so the worst gets more room.
    assert!(p90 < Duration::from_millis(50), "p90 {p90:?}");
    assert!(worst < Duration::from_millis(500), "worst {worst:?}");
    assert!(l.followers().is_empty());
    drop(s);
}

#[test]
fn the_leader_serves_only_the_project_media() {
    let dir = tmpdir("serve");
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/a.wav"), b"abc").unwrap();
    std::fs::write(dir.join("secret.txt"), b"no").unwrap();
    let l = Leader::start_with(cfg("serve")).unwrap();
    l.project(&project_with("media/a.wav"), &dir, 1);
    let mut s = TcpStream::connect(addr(&l)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(
        &frame(&Msg::Want {
            files: vec![
                "secret.txt".into(),
                "../serve/secret.txt".into(),
                "media/a.wav".into(),
            ],
        })
        .unwrap(),
    )
    .unwrap();
    let mut media = Vec::new();
    while media.len() < 3 {
        if let Msg::Media {
            file, gone, data, ..
        } = crate::ipc::recv::<Msg>(&mut s).unwrap()
        {
            media.push((file, gone, data));
        }
    }
    assert_eq!(media[0], ("secret.txt".into(), true, String::new()));
    assert_eq!(
        media[1],
        ("../serve/secret.txt".into(), true, String::new())
    );
    assert_eq!(media[2], ("media/a.wav".into(), false, b64_encode(b"abc")));
    let _ = std::fs::remove_dir_all(&dir);
}
