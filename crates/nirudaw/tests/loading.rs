//! 1.17 load: a project's open end to end with the engine process (the
//! null audio device, a private home and socket): a synthetic project
//! with many plugins and generated samples, one of them missing. The
//! engine tells the plugins n of N, then the samples, then READY with
//! the missing file listed; a play asked for while it loads starts when
//! it is ready.
use nirudaw::ipc::*;
use nirudaw::model::*;
use nirudaw::ops::Op;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_nirudaw");

#[allow(dead_code)]
struct Engine {
    root: PathBuf,
    child: Child,
    sock: PathBuf,
    envs: Vec<(String, String)>,
}

impl Engine {
    /// An engine in a fresh folder, with extra environment.
    fn start(tag: &str, extra: &[(&str, &str)]) -> Engine {
        let root = std::env::temp_dir().join(format!("nirudaw-e2e-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["run", "home", "config", "data", "xdgconfig"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let sock = root.join("run").join("engine.sock");
        let mut envs: Vec<(String, String)> = vec![
            ("XDG_RUNTIME_DIR", root.join("run").display().to_string()),
            ("NIRUDAW_HOME", root.join("home").display().to_string()),
            // Preset favorites and recent ones: never the desktop's.
            ("XDG_DATA_HOME", root.join("data").display().to_string()),
            (
                "XDG_CONFIG_HOME",
                root.join("xdgconfig").display().to_string(),
            ),
            ("NIRUDAW_CONFIG", root.join("config").display().to_string()),
            ("NIRUDAW_SOCKET", sock.display().to_string()),
            ("NIRUDAW_AUDIO", "null".into()),
            ("NIRUDAW_MIDI", "none".into()),
            ("NIRUDAW_CLOCK", "off".into()),
            ("NIRUDAW_NO_RESPAWN", "1".into()),
            ("NIRUIO_TEST_INPUT", "sine".into()),
            // Never the desktop's NIRUVAULT (the vault test sets its own).
            ("NIRUDAW_NIRUVAULT", "none".into()),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
        // A private jackd (`NIRUDAW_TEST_AUDIO=jack` with JACK_DEFAULT_SERVER
        // and NIRUDAW_LIBJACK set by the caller), never the desktop's.
        if let Ok(a) = std::env::var("NIRUDAW_TEST_AUDIO") {
            envs.retain(|e| e.0 != "NIRUDAW_AUDIO");
            envs.push(("NIRUDAW_AUDIO".into(), a));
        }
        for (k, v) in extra {
            envs.retain(|e| e.0 != *k);
            envs.push((k.to_string(), v.to_string()));
        }
        let child = Command::new(BIN)
            .arg("--engine")
            .envs(envs.iter().map(|(a, b)| (a.as_str(), b.as_str())))
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let e = Engine {
            root,
            child,
            sock,
            envs,
        };
        let t = Instant::now();
        while UnixStream::connect(&e.sock).is_err() {
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "engine did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        e
    }

    fn connect(&self) -> Conn {
        let s = UnixStream::connect(&self.sock).unwrap();
        s.set_nonblocking(true).unwrap();
        Conn {
            s,
            f: Framer::default(),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Conn {
    s: UnixStream,
    f: Framer,
}

impl Conn {
    fn send(&mut self, m: ToEngine) {
        self.s.set_nonblocking(false).unwrap();
        send(&mut self.s, &m).unwrap();
        self.s.set_nonblocking(true).unwrap();
    }

    /// The first message that `f` accepts within `secs`.
    fn wait<T>(&mut self, secs: f64, mut f: impl FnMut(&FromEngine) -> Option<T>) -> T {
        let t = Instant::now();
        loop {
            while let Some(m) = self.f.next::<FromEngine>() {
                let m = m.unwrap();
                if let Some(x) = f(&m) {
                    return x;
                }
            }
            assert!(
                t.elapsed() < Duration::from_secs_f64(secs),
                "timed out waiting"
            );
            let _ = self.f.fill(&mut self.s);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn project(&mut self) -> (Project, PathBuf) {
        self.wait(20.0, |m| match m {
            FromEngine::Project { project, dir, .. } => Some((project.clone(), dir.clone())),
            _ => None,
        })
    }

    fn applied(&mut self) -> Op {
        self.wait(10.0, |m| match m {
            FromEngine::Applied { op, .. } => Some(op.clone()),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        })
    }

    /// The engine's status now (broadcasts already on the way are
    /// skipped: the newest Status after the request counts).
    fn status(&mut self) -> Status {
        let _ = self.f.fill(&mut self.s);
        while self.f.next::<FromEngine>().is_some() {}
        self.send(ToEngine::GetStatus);
        let mut st = self.wait(5.0, |m| match m {
            FromEngine::Status { status } => Some(status.clone()),
            _ => None,
        });
        std::thread::sleep(Duration::from_millis(30));
        let _ = self.f.fill(&mut self.s);
        while let Some(Ok(m)) = self.f.next::<FromEngine>() {
            if let FromEngine::Status { status } = m {
                st = status;
            }
        }
        st
    }

    fn op(&mut self, op: Op) -> Op {
        self.send(ToEngine::Op { op });
        self.applied()
    }

    fn hello(&mut self) -> (Project, PathBuf) {
        self.send(ToEngine::Hello {
            version: "test".into(),
            pid: std::process::id(),
        });
        self.project()
    }
}

fn visit(d: &Path, name: &str, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            visit(&p, name, out);
        } else if p.file_name().is_some_and(|f| f == name) {
            out.push(p);
        }
    }
}

#[test]
fn a_big_project_tells_its_load_and_plays_when_ready() {
    let e = Engine::start("loading", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "LOAD TEST".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    // Twelve sample tracks (generated hits, 2 s each), four effects on
    // each: 60 plugins.
    let samples = e.root.join("samples");
    std::fs::create_dir_all(&samples).unwrap();
    for k in 0..12 {
        let name = if k == 5 {
            "snare".to_string()
        } else {
            format!("hit{k}")
        };
        let wav = samples.join(format!("{name}.wav"));
        write_kick(&wav, 2.0);
        c.send(ToEngine::SampleTrack {
            path: wav,
            index: None,
        });
        let op = c.applied();
        nirudaw::ops::apply(&mut p, &op).unwrap();
    }
    let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
    for id in &ids {
        for plugin in ["nirucomp", "niruverb", "nirucomp", "niruverb"] {
            let op = c.op(Op::AddSlot {
                track: *id,
                plugin: plugin.into(),
                instrument: false,
                index: None,
                state: String::new(),
            });
            nirudaw::ops::apply(&mut p, &op).unwrap();
        }
    }
    let slots: usize =
        p.tracks.iter().map(|t| t.slots().count()).sum::<usize>() + p.master.fx.len();
    assert!(slots >= 60, "{slots}");
    c.send(ToEngine::Save);
    let _ = c.project();
    // Another project first, so every plugin is made again on the open.
    c.send(ToEngine::New {
        name: "OTHER".into(),
        template: Template::Empty,
    });
    let _ = c.project();
    // One sample goes missing before the project opens again.
    let mut gone = Vec::new();
    visit(&e.root, "snare.wav", &mut gone);
    assert!(!gone.is_empty());
    for g in &gone {
        std::fs::remove_file(g).unwrap();
    }
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    // Play at once: it waits for READY.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    let mut seen: Vec<nirudaw::loading::Progress> = Vec::new();
    let ready = c.wait(60.0, |m| match m {
        FromEngine::Loading { p } if p.project == "LOAD TEST" => {
            seen.push(p.clone());
            p.ready.then(|| p.clone())
        }
        _ => None,
    });
    for p in &seen {
        eprintln!(
            "{} {}/{} {:.2} {}",
            p.phase, p.done, p.total, p.frac, p.what
        );
    }
    let first = seen.iter().find(|p| p.project == "LOAD TEST").unwrap();
    assert_eq!(first.project, "LOAD TEST");
    assert_eq!(first.phase, "PLUGINS");
    assert_eq!(first.total as usize, slots, "n of N plugins");
    assert!(first.what.starts_with("Starting "), "{}", first.what);
    // Progress goes out about 20 times a second at most.
    assert!(seen.len() < 400, "{} messages", seen.len());
    assert!(
        ready
            .failed
            .iter()
            .any(|f| f.contains("NIRUSAMPLE") && f.contains("SNARE")),
        "the missing sample is listed: {:?}",
        ready.failed
    );
    assert_eq!(ready.failed.len(), 1, "{:?}", ready.failed);
    // The play asked for while loading starts now.
    let t = Instant::now();
    loop {
        if c.status().playing {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "the play waited");
        std::thread::sleep(Duration::from_millis(50));
    }
    c.send(ToEngine::Bye { quit: true });
}

fn write_kick(path: &Path, secs: f32) {
    let rate = 44_100u32;
    let n = (rate as f32 * secs) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f32 / rate as f32;
        let v = (std::f32::consts::TAU * 60.0 * t).sin() * (-t / 0.08).exp() * 0.9;
        data.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    std::fs::write(path, w).unwrap();
}
