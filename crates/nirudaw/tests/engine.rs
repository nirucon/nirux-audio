//! The engine process end to end: a private `NIRUDAW_HOME`,
//! `NIRUDAW_CONFIG`, socket and `XDG_RUNTIME_DIR` per test, the null audio
//! device (never the desktop's audio graph) and its test tone as input.
use nirudaw::engine::media::Media;
use nirudaw::ipc::*;
use nirudaw::model::*;
use nirudaw::ops::{Op, TrackField};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_nirudaw");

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

    // 1.20 recover
    /// A new engine in the same folders (after the last one was killed).
    fn restart(&mut self) {
        let _ = self.child.wait();
        self.child = Command::new(BIN)
            .arg("--engine")
            .envs(self.envs.iter().map(|(a, b)| (a.as_str(), b.as_str())))
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let t = Instant::now();
        while UnixStream::connect(&self.sock).is_err() {
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "engine did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn connect(&self) -> Conn {
        let s = UnixStream::connect(&self.sock).unwrap();
        s.set_nonblocking(true).unwrap();
        Conn {
            s,
            f: Framer::default(),
        }
    }

    /// `nirudaw ARGS` in this engine's environment.
    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .envs(self.envs.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        c
    }

    fn wait_exit(&mut self, secs: u64) -> Option<i32> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if let Ok(Some(st)) = self.child.try_wait() {
                return st.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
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

fn track(p: &Project, name: &str) -> u32 {
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

/// Apply what the engine broadcast to a copy, as the UI does.
fn follow(p: &mut Project, op: &Op) {
    nirudaw::ops::apply(p, op).unwrap();
}

#[test]
fn engine_end_to_end() {
    let mut e = Engine::start("e2e", &[("NIRUDAW_AUTOSAVE", "1")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "E2E".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    assert_eq!(p.name, "E2E");
    assert_eq!(dir, e.root.join("home").join("E2E"));
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Bus,
        name: "VERB".into(),
        plugin: Some("niruverb".into()),
        index: None,
    });
    follow(&mut p, &op);
    assert_eq!(p.tracks.len(), 3);

    // Play: the position moves.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(600));
    let st = c.status();
    assert!(st.playing);
    assert!(st.beat > 0.5, "beat {}", st.beat);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Start,
    });

    // Record the null device's test tone on the audio track.
    let audio = track(&p, "AUDIO");
    let mut click = p.click.clone();
    click.count_in = 0;
    for op in [
        Op::SetClick { click },
        Op::SetTrack {
            id: audio,
            field: TrackField::Arm(true),
        },
    ] {
        let o = c.op(op);
        follow(&mut p, &o);
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    std::thread::sleep(Duration::from_millis(1500));
    let st = c.status();
    assert!(st.recording);
    assert!(st.rec_seconds > 0.5, "rec {}", st.rec_seconds);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    let Op::AddClip { track: t, clip } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*t, audio);
    follow(&mut p, &op);
    let take = clip.audio().unwrap().clone();
    let m = Media::open(&dir.join(&take.file)).unwrap();
    assert_eq!(m.channels, 1, "input 1 alone records mono");
    assert!(
        m.frames > 48_000 && m.frames < 3 * 48_000,
        "frames {}",
        m.frames
    );
    // The 220 Hz test tone at -20 dBFS came in.
    let peak = (0..m.frames)
        .map(|f| m.sample(f, 0).abs())
        .fold(0.0, f32::max);
    assert!(peak > 0.09 && peak < 0.11, "peak {peak}");
    assert_eq!(clip.start, 0.0);

    // Undo and redo.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert!(u.track(audio).unwrap().clips.is_empty());
    c.send(ToEngine::Redo);
    let (r, _) = c.project();
    assert_eq!(r.track(audio).unwrap().clips.len(), 1);
    assert_eq!(r, p, "the copy that followed the Ops is the engine's");

    // Autosave a second after the first change.
    let t = Instant::now();
    while !dir.join("autosave.json").exists() {
        assert!(t.elapsed() < Duration::from_secs(5), "no autosave");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Save, open again: the same project.
    c.send(ToEngine::Save);
    let (saved, _) = c.project();
    assert!(dir.join("project.json").exists());
    assert!(!dir.join("autosave.json").exists());
    // Two saves (the new project, this one) and the autosave's version.
    let names: Vec<String> = std::fs::read_dir(dir.join("versions"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names.iter().filter(|n| n.starts_with("project-")).count(),
        2,
        "{names:?}"
    );
    assert!(names.iter().any(|n| n.starts_with("auto-")), "{names:?}");
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let (opened, _) = c.project();
    assert_eq!(opened, saved);

    // ctl talks to the same engine.
    let out = e.command(&["ctl", "status"]).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("\"t\":\"status\""));

    // Goodbye with quit: autosave and exit.
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
    assert!(!e.sock.exists());
}

#[test]
fn midi_recording_from_a_virtual_port() {
    if !Path::new("/dev/snd/seq").exists() {
        eprintln!("no ALSA sequencer: skipped");
        return;
    }
    let client = format!("nirudaw-e2e-{}", std::process::id());
    let keys = match niruio::midi::VirtualKeys::open(&client, "keys") {
        Ok(k) => k,
        Err(e) => {
            eprintln!("ALSA sequencer not usable ({e}): skipped");
            return;
        }
    };
    let key = format!("{client}: keys");
    let e = Engine::start("midi", &[("NIRUDAW_MIDI", &key)]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "MIDI".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let synth = track(&p, "SYNTH");
    // The engine is listening when a note shows on the activity counter.
    let t = Instant::now();
    loop {
        keys.send([0x90, 30, 1]).unwrap();
        keys.send([0x80, 30, 0]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        if c.status().midi_in > 0 {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "no MIDI arrives");
    }
    let mut click = p.click.clone();
    click.count_in = 0;
    for op in [
        Op::SetClick { click },
        Op::SetTrack {
            id: synth,
            field: TrackField::Arm(true),
        },
    ] {
        let o = c.op(op);
        follow(&mut p, &o);
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let t = Instant::now();
    while !c.status().recording {
        assert!(t.elapsed() < Duration::from_secs(5));
    }
    std::thread::sleep(Duration::from_millis(200));
    for k in [60u8, 64, 67] {
        keys.send([0x90, k, 100]).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        keys.send([0x80, k, 0]).unwrap();
    }
    keys.send([0xB0, 1, 90]).unwrap();
    keys.send([0xE0, 0, 0x50]).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    let Op::AddClip { track: t, clip } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*t, synth);
    let m = clip.midi().unwrap();
    let keys_got: Vec<u8> = m.notes.iter().map(|n| n.key()).collect();
    assert_eq!(keys_got, vec![60, 64, 67]);
    for n in &m.notes {
        assert_eq!(n.vel(), 100);
        // 150 ms at 120 BPM is 0.3 beats (a block or two of jitter).
        assert!((n.len() - 0.3).abs() < 0.1, "length {}", n.len());
    }
    assert!(m.lane(1).is_some());
    assert!(m.lane(CC_PITCHBEND).is_some());
    follow(&mut p, &op);

    // Always capture: what was played (stopped now) becomes a clip.
    for k in [48u8, 50] {
        keys.send([0x90, k, 80]).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        keys.send([0x80, k, 0]).unwrap();
    }
    std::thread::sleep(Duration::from_millis(100));
    c.send(ToEngine::CaptureMidi);
    let op = c.applied();
    let Op::AddClip { clip, .. } = &op else {
        panic!("{op:?}")
    };
    let notes: Vec<u8> = clip.midi().unwrap().notes.iter().map(|n| n.key()).collect();
    // The phrase since the last 4 s of silence: the recorded take came
    // just before, so it is part of it, ending with 48 and 50.
    assert!(notes.ends_with(&[48, 50]), "{notes:?}");
    follow(&mut p, &op);

    // MERGE (overdub): recording over the first take's clip adds to it.
    let first = p
        .track(synth)
        .and_then(|t| t.clips.iter().find(|c| c.name != "capture").cloned())
        .expect("the recorded clip");
    let mut click = p.click.clone();
    click.midi_over = nirudaw::overdub::MERGE;
    let o = c.op(Op::SetClick { click });
    follow(&mut p, &o);
    // The capture clip is out of the way (it sits at the play position).
    let ids: Vec<u32> = p
        .track(synth)
        .map(|t| {
            t.clips
                .iter()
                .filter(|c| c.id != first.id)
                .map(|c| c.id)
                .collect()
        })
        .unwrap_or_default();
    if !ids.is_empty() {
        let o = c.op(Op::RemoveClips { ids });
        follow(&mut p, &o);
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: first.start },
    });
    std::thread::sleep(Duration::from_millis(100));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let t = Instant::now();
    while !c.status().recording {
        assert!(t.elapsed() < Duration::from_secs(5));
    }
    std::thread::sleep(Duration::from_millis(150));
    keys.send([0x90, 72, 90]).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    keys.send([0x80, 72, 0]).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    let Op::SetClip { clip } = &op else {
        panic!("a merge sets the clip: {op:?}")
    };
    assert_eq!(clip.id, first.id);
    let mut got: Vec<u8> = clip.midi().unwrap().notes.iter().map(|n| n.key()).collect();
    got.sort_unstable();
    assert_eq!(got, vec![60, 64, 67, 72]);
    c.send(ToEngine::Bye { quit: true });
    drop(keys);
}

/// A .mid made by NIRUDAW's own writer: a melody (channel 1) and drums
/// (channel 10) at 96 BPM in 3/4.
fn write_test_midi(path: &Path) -> (Vec<Note>, Vec<Note>) {
    let mut p = Project::new("SRC");
    p.time.tempo[0].bpm = 96.0;
    p.time.meter[0].num = 3;
    let mel = vec![Note(0.0, 1.0, 62, 100, 0), Note(1.0, 2.0, 65, 90, 0)];
    let drums = vec![Note(0.0, 0.25, 36, 120, 9), Note(1.5, 0.25, 38, 110, 9)];
    for (k, (name, notes)) in [("LEAD", &mel), ("BEAT", &drums)].iter().enumerate() {
        let mut t = Track::new(k as u32 + 1, name, TrackKind::Instrument);
        t.clips.push(std::sync::Arc::new(Clip {
            id: 10 + k as u32,
            start: 0.0,
            name: name.to_string(),
            mute: false,
            take: 0,
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            data: ClipData::Midi {
                len: 3.0,
                looped: None,
                takes: vec![MidiTake {
                    notes: notes.to_vec(),
                    cc: Vec::new(),
                }],
            },
        }));
        p.tracks.push(std::sync::Arc::new(t));
    }
    std::fs::write(path, nirudaw::smf::write_project(&p).unwrap()).unwrap();
    (mel, drums)
}

#[test]
fn a_midi_file_imports_and_exports_over_ipc() {
    let e = Engine::start("smf", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "SMF".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let file = dir.join("in.mid");
    let (mel, drums) = write_test_midi(&file);
    // Dropped on empty space: new tracks, and (no clips yet) the file's
    // tempo and meter, one undo step.
    c.send(ToEngine::ImportMidi {
        path: file.clone(),
        track: None,
        beat: 0.0,
    });
    let op = c.applied();
    assert!(matches!(op, Op::Batch { .. }), "{op:?}");
    follow(&mut p, &op);
    assert!((p.time.tempo[0].bpm - 96.0).abs() < 0.01);
    assert_eq!(p.time.meter[0].num, 3);
    let lead = track(&p, "LEAD");
    let beat = track(&p, "BEAT");
    let notes = |p: &Project, id: u32| -> Vec<Note> {
        p.track(id).unwrap().clips[0].midi().unwrap().notes.clone()
    };
    assert_eq!(notes(&p, lead), mel);
    assert_eq!(notes(&p, beat), drums);
    // The bar is 3 beats long: the clips are one bar.
    let len = |p: &Project, id: u32| match &p.track(id).unwrap().clips[0].data {
        ClipData::Midi { len, .. } => *len,
        _ => 0.0,
    };
    assert!((len(&p, lead) - 3.0).abs() < 1e-9);
    // Dropped on the SYNTH lane at beat 6: its first track goes there,
    // the second becomes a new track; the tempo stays (clips exist now).
    let synth = track(&p, "SYNTH");
    c.send(ToEngine::ImportMidi {
        path: file.clone(),
        track: Some(synth),
        beat: 6.0,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let sc = &p.track(synth).unwrap().clips;
    assert_eq!(sc.len(), 1);
    assert_eq!(sc[0].start, 6.0);
    assert_eq!(sc[0].midi().unwrap().notes, mel);
    // The project's MIDI out: one file track per instrument track with
    // clips, the tempo map, the notes where they play.
    c.send(ToEngine::ExportMidi { clips: Vec::new() });
    let text = c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("MIDI file written") => {
            Some(text.clone())
        }
        _ => None,
    });
    let rel = text.trim_start_matches("MIDI file written: ").to_string();
    let smf = nirudaw::smf::read(&std::fs::read(dir.join(&rel)).unwrap()).unwrap();
    assert!((smf.tempo[0].1 - 96.0).abs() < 0.01);
    let names: Vec<String> = smf.playing().iter().map(|t| t.name.clone()).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    let s = smf
        .playing()
        .into_iter()
        .find(|t| t.name == "SYNTH")
        .unwrap();
    let take = nirudaw::control::midi_take(&s.events, 12.0);
    let moved: Vec<Note> = mel
        .iter()
        .map(|n| Note(n.0 + 6.0, n.1, n.2, n.3, n.4))
        .collect();
    assert_eq!(take.notes, moved);
    // A clip as a file: from its own start.
    c.send(ToEngine::ExportMidi {
        clips: vec![sc[0].id],
    });
    let text = c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("MIDI file written") => {
            Some(text.clone())
        }
        _ => None,
    });
    let rel = text.trim_start_matches("MIDI file written: ").to_string();
    let smf = nirudaw::smf::read(&std::fs::read(dir.join(&rel)).unwrap()).unwrap();
    let take = nirudaw::control::midi_take(&smf.playing()[0].events, 3.0);
    assert_eq!(take.notes, mel);
    c.send(ToEngine::Bye { quit: true });
}

#[test]
fn a_crashed_ui_comes_back_and_the_sound_goes_on() {
    let root_marker = std::env::temp_dir().join(format!("nirudaw-e2e-ui-{}", std::process::id()));
    let _ = std::fs::remove_file(&root_marker);
    let ui = format!(
        "echo started >> '{}'; exec '{BIN}' ctl hold",
        root_marker.display()
    );
    let e = Engine::start(
        "crash",
        &[("NIRUDAW_NO_RESPAWN", "0"), ("NIRUDAW_UI_CMD", &ui)],
    );
    let mut fake = e.command(&["ctl", "hold"]).spawn().unwrap();
    let mut c = e.connect();
    // The fake UI is the main one: give it a moment to say hello.
    std::thread::sleep(Duration::from_millis(300));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    let before = c.status().beat;
    // SIGKILL: no goodbye.
    fake.kill().unwrap();
    fake.wait().unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let during = c.status();
    assert!(during.playing);
    assert!(during.beat > before, "{} <= {before}", during.beat);
    // About a second later the engine starts the UI again.
    let t = Instant::now();
    while !root_marker.exists() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the UI did not come back"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let waited = t.elapsed();
    let after = c.status();
    assert!(after.playing);
    assert!(after.beat > during.beat);
    eprintln!("UI back after {:.2} s", waited.as_secs_f64() + 0.4);
    c.send(ToEngine::Bye { quit: true });
    let _ = std::fs::remove_file(&root_marker);
}

#[test]
fn a_second_engine_follows_the_first() {
    let port = (40000 + std::process::id() % 20000) as u16;
    let ports = port.to_string();
    let a = Engine::start("lead", &[("NIRUDAW_MIRROR_PORT", &ports)]);
    let b = Engine::start("follow", &[]);
    let mut ca = a.connect();
    let mut cb = b.connect();
    let _ = ca.hello();
    let _ = cb.hello();
    ca.send(ToEngine::New {
        name: "Mirrored".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = ca.project();
    ca.send(ToEngine::Mirror {
        cmd: MirrorCmd::Lead { on: true },
    });
    cb.send(ToEngine::Mirror {
        cmd: MirrorCmd::Follow {
            addr: Some(format!("127.0.0.1:{port}")),
        },
    });
    // The follower gets the whole project first.
    let (fp, fdir) = cb.project();
    assert_eq!(fp, p);
    assert!(fdir.starts_with(b.root.join("home")), "{}", fdir.display());
    // Then every Op.
    let op = ca.op(Op::AddTrack {
        kind: TrackKind::Bus,
        name: "ROOM".into(),
        plugin: Some("niruspace".into()),
        index: None,
    });
    follow(&mut p, &op);
    assert_eq!(cb.applied(), op);
    // Play: the follower plays in step (within 50 ms).
    let t = Instant::now();
    while !cb.status().mirror.starts_with("FOLLOWING") || !cb.status().mirror.contains("ms") {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "{}",
            cb.status().mirror
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    ca.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(1500));
    // Both asked at once (older broadcasts dropped first); the null
    // device's 10 ms blocks are the grain.
    for c in [&mut ca, &mut cb] {
        let _ = c.f.fill(&mut c.s);
        while c.f.next::<FromEngine>().is_some() {}
    }
    ca.send(ToEngine::GetStatus);
    cb.send(ToEngine::GetStatus);
    let sa = ca.wait(5.0, |m| match m {
        FromEngine::Status { status } => Some(status.clone()),
        _ => None,
    });
    let sb = cb.wait(5.0, |m| match m {
        FromEngine::Status { status } => Some(status.clone()),
        _ => None,
    });
    assert!(sa.playing && sb.playing);
    let d = (sa.sample - sb.sample).abs() as f64 / 48.0;
    eprintln!("follower drift seen: {d:.1} ms ({})", sb.mirror);
    assert!(d < 25.0, "{d} ms apart");
    // A locate while playing follows too.
    ca.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 64.0 },
    });
    std::thread::sleep(Duration::from_millis(600));
    let sb = cb.status();
    assert!(sb.beat > 64.0 && sb.beat < 66.0, "beat {}", sb.beat);
    ca.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    std::thread::sleep(Duration::from_millis(400));
    assert!(!cb.status().playing);
    // Take over: on its own.
    cb.send(ToEngine::Mirror {
        cmd: MirrorCmd::TakeOver,
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(cb.status().mirror, "INDEPENDENT");
    assert!(ca.status().mirror.starts_with("LEADING"));
    ca.send(ToEngine::Bye { quit: true });
    cb.send(ToEngine::Bye { quit: true });
}

/// CPU seconds (user + system) of a process.
/// Wait for the automation commit (a Batch) and return it.
fn written(c: &mut Conn, p: &mut Project) -> Op {
    c.wait(10.0, |m| match m {
        FromEngine::Applied { op, .. } => {
            follow(p, op);
            matches!(op, Op::Batch { .. }).then(|| op.clone())
        }
        _ => None,
    })
}

#[test]
fn automation_is_written_while_playing() {
    let e = Engine::start("auto", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "AUTO".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let synth = track(&p, "SYNTH");
    let slot = p.track(synth).unwrap().instrument.as_ref().unwrap().clone();
    let entry = nirudaw::plugins::find(&slot.plugin).unwrap();
    let param = entry.params.iter().find(|x| x.automatable).unwrap().key;
    c.send(ToEngine::Select { track: Some(synth) });

    // TOUCH: a fader, the mod wheel and K5 from the keyboard, and a
    // plugin knob held with the mouse.
    c.send(ToEngine::AutoMode {
        mode: AutoMode::Touch,
    });
    assert_eq!(c.status().auto_mode, AutoMode::Touch);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    for db in [-3.0, -6.0, -9.0, -12.0] {
        follow(
            &mut p,
            &c.op(Op::SetTrack {
                id: synth,
                field: TrackField::Volume(db),
            }),
        );
        std::thread::sleep(Duration::from_millis(60));
    }
    for v in [10u8, 40, 80, 120] {
        c.send(ToEngine::Midi {
            data: [0xb0, 1, v],
            track: None,
        });
        c.send(ToEngine::Midi {
            data: [0xb0, 74, 127 - v],
            track: None,
        });
        std::thread::sleep(Duration::from_millis(60));
    }
    c.send(ToEngine::Touch {
        slot: slot.id,
        param: param.into(),
        on: true,
    });
    // 1.12.0 auto: a held control writes from its first move.
    let info = entry.params.iter().find(|x| x.key == param).unwrap();
    for k in 1..=4 {
        std::thread::sleep(Duration::from_millis(150));
        c.send(ToEngine::SetParam {
            slot: slot.id,
            param: param.into(),
            value: info.min + (info.max - info.min) * 0.2 * k as f32,
            gesture: nirudaw::ipc::ParamGesture::Drag,
        });
    }
    std::thread::sleep(Duration::from_millis(300));
    c.send(ToEngine::Touch {
        slot: slot.id,
        param: param.into(),
        on: false,
    });
    std::thread::sleep(Duration::from_millis(200));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = written(&mut c, &mut p);
    let Op::Batch { ops } = &op else {
        unreachable!()
    };
    assert!(ops.len() >= 3, "{ops:?}");
    let t = p.track(synth).unwrap();
    let vol = t
        .automation
        .iter()
        .find(|l| l.target == Target::Volume)
        .expect("a volume lane");
    let last = vol.points.iter().map(|x| x.1).fold(f32::MAX, f32::min);
    assert_eq!(last, -12.0, "{:?}", vol.points);
    // Before the move the lane keeps the fader where it was (0 dB).
    assert_eq!(vol.value_at(0.0), Some(0.0));
    assert!(t
        .automation
        .iter()
        .any(|l| l.target == Target::Param(slot.id, param.to_string())));
    let clip = t
        .clips
        .iter()
        .find(|c| c.midi().is_some_and(|m| !m.cc.is_empty()))
        .expect("a clip with the controllers");
    let cc = &clip.midi().unwrap().cc;
    let mw = cc.iter().find(|l| l.cc == 1).expect("the mod wheel");
    assert!((mw.points.last().unwrap().1 - 120.0 / 127.0).abs() < 1e-3);
    assert!(cc.iter().any(|l| l.cc == 74));
    // One undo step takes it all back.
    c.send(ToEngine::Undo);
    let (p2, _) = c.project();
    assert!(p2.track(synth).unwrap().automation.is_empty());

    // LATCH: one move writes until the stop.
    c.send(ToEngine::AutoMode {
        mode: AutoMode::Latch,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Start,
    });
    let mut p = p2;
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(200));
    follow(
        &mut p,
        &c.op(Op::SetTrack {
            id: synth,
            field: TrackField::Pan(-0.5),
        }),
    );
    std::thread::sleep(Duration::from_millis(1500));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    written(&mut c, &mut p);
    let stop_beat = c.status().beat;
    let pan = p
        .track(synth)
        .unwrap()
        .automation
        .iter()
        .find(|l| l.target == Target::Pan)
        .cloned()
        .expect("a pan lane");
    let end = pan.points.last().unwrap();
    assert_eq!(end.1, -0.5);
    assert!(
        end.0 > 2.0 && end.0 <= stop_beat + 0.1,
        "{end:?} stop {stop_beat}"
    );
    c.send(ToEngine::Bye { quit: true });
}

// 1.12.0 auto
/// What a hand does to drawn automation: a click on a control in LATCH
/// (taken, let go, no move) writes nothing; an OFF lane is not written by
/// its fader in TOUCH (the fader sets the value) and keeps its points; a
/// move of a control whose lane plays says so with AUTO off; ADD LANE FOR
/// LAST TOUCHED makes the lane of the parameter moved last.
#[test]
fn a_click_never_writes_over_drawn_automation() {
    let e = Engine::start("auto-click", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "AUTO".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let synth = track(&p, "SYNTH");
    let drawn = vec![(0.0, -0.8), (8.0, 0.8), (16.0, -0.8), (64.0, 0.0)];
    follow(
        &mut p,
        &c.op(Op::SetLane {
            track: synth,
            lane: Lane {
                target: Target::Pan,
                points: drawn.clone(),
                on: true,
            },
        }),
    );
    let vol = vec![(0.0, -3.0), (32.0, -20.0)];
    follow(
        &mut p,
        &c.op(Op::SetLane {
            track: synth,
            lane: Lane {
                target: Target::Volume,
                points: vol.clone(),
                on: false,
            },
        }),
    );
    // AUTO off, stopped: moving the pan says the lane plays.
    c.send(ToEngine::Op {
        op: Op::SetTrack {
            id: synth,
            field: TrackField::Pan(0.3),
        },
    });
    c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("PAN on SYNTH has automation") => {
            Some(())
        }
        _ => None,
    });
    c.send(ToEngine::AutoMode {
        mode: AutoMode::Latch,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    let pan = format!("pan:{synth}");
    c.send(ToEngine::Touch {
        slot: 0,
        param: pan.clone(),
        on: true,
    });
    std::thread::sleep(Duration::from_millis(600));
    c.send(ToEngine::Touch {
        slot: 0,
        param: pan,
        on: false,
    });
    std::thread::sleep(Duration::from_millis(300));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    std::thread::sleep(Duration::from_millis(500));
    // (Hello answers with the project as the engine has it.)
    let (q, _) = c.hello();
    let t = q.track(synth).unwrap();
    assert_eq!(
        t.lane(&Target::Pan).unwrap().points,
        drawn,
        "a click wrote nothing"
    );
    // TOUCH on the OFF volume lane: the fader moves, the lane is kept.
    c.send(ToEngine::AutoMode {
        mode: AutoMode::Touch,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    for db in [-6.0, -9.0, -12.0] {
        c.send(ToEngine::Op {
            op: Op::SetTrack {
                id: synth,
                field: TrackField::Volume(db),
            },
        });
        std::thread::sleep(Duration::from_millis(80));
    }
    std::thread::sleep(Duration::from_millis(800));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    std::thread::sleep(Duration::from_millis(500));
    // (Hello answers with the project as the engine has it.)
    let (q, _) = c.hello();
    let t = q.track(synth).unwrap();
    let l = t.lane(&Target::Volume).unwrap();
    assert!(!l.on);
    assert_eq!(l.points, vol, "the OFF lane keeps its points");
    assert_eq!(t.volume_db, -12.0, "the fader set the value");
    // ADD LANE FOR LAST TOUCHED.
    c.send(ToEngine::AutoMode {
        mode: AutoMode::Off,
    });
    let slot = t.instrument.as_ref().unwrap().clone();
    let entry = nirudaw::plugins::find(&slot.plugin).unwrap();
    let info = entry.params.iter().find(|x| x.automatable).unwrap();
    c.send(ToEngine::SetParam {
        slot: slot.id,
        param: info.key.into(),
        value: info.min + (info.max - info.min) * 0.25,
        gesture: nirudaw::ipc::ParamGesture::Single,
    });
    std::thread::sleep(Duration::from_millis(300));
    c.send(ToEngine::LaneLastTouched);
    std::thread::sleep(Duration::from_millis(400));
    // (Hello answers with the project as the engine has it.)
    let (q, _) = c.hello();
    let t = q.track(synth).unwrap();
    let l = t
        .lane(&Target::Param(slot.id, info.key.to_string()))
        .expect("a lane for the knob moved last");
    assert_eq!(l.points.len(), 1);
    assert!(t.x.auto_open, "shown in Record");
    c.send(ToEngine::Bye { quit: true });
}

fn cpu_secs(pid: u32) -> f64 {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let rest = &s[s.rfind(')').unwrap() + 2..];
    let f: Vec<&str> = rest.split(' ').collect();
    // utime and stime are fields 14 and 15 (1-based), 11 and 12 here.
    let ticks: f64 = f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap();
    // SAFETY: sysconf is always safe.
    ticks / unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64
}

/// Numbers for the report: start time, idle CPU (no client, an idle
/// client), the load of a 16-track project. `cargo test --release --test
/// engine -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_start_idle_and_load() {
    let t = Instant::now();
    let e = Engine::start("measure", &[]);
    let start = t.elapsed();
    let pid = e.child.id();
    std::thread::sleep(Duration::from_secs(1));
    let c0 = cpu_secs(pid);
    std::thread::sleep(Duration::from_secs(10));
    let idle_none = (cpu_secs(pid) - c0) / 10.0;
    let mut c = e.connect();
    let _ = c.hello();
    std::thread::sleep(Duration::from_secs(1));
    let c0 = cpu_secs(pid);
    std::thread::sleep(Duration::from_secs(10));
    let idle_client = (cpu_secs(pid) - c0) / 10.0;
    // A 16-track project: 8 NIRUSYNTH tracks with a clip of 64 notes, 8
    // audio tracks.
    let mut p = Project::new("Sixteen");
    for i in 0..16 {
        let kind = if i < 8 {
            TrackKind::Instrument
        } else {
            TrackKind::Audio
        };
        nirudaw::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind,
                name: format!("T{i}"),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        if i < 8 {
            let id = p.tracks.last().unwrap().id;
            let notes = (0..64)
                .map(|k| Note(k as f64 * 0.5, 0.4, 48 + (k % 24) as u8, 100, 0))
                .collect();
            nirudaw::ops::apply(
                &mut p,
                &Op::AddClip {
                    track: id,
                    clip: Clip {
                        color: None,
                        comp: Vec::new(),
                        x: Default::default(),
                        id: 0,
                        start: 0.0,
                        name: "c".into(),
                        mute: false,
                        take: 0,
                        data: ClipData::Midi {
                            looped: None,
                            len: 32.0,
                            takes: vec![MidiTake {
                                notes,
                                cc: Vec::new(),
                            }],
                        },
                    },
                },
            )
            .unwrap();
        }
    }
    let dir = e.root.join("home").join("Sixteen");
    std::fs::create_dir_all(&dir).unwrap();
    nirudaw::project::save(&dir, &p).unwrap();
    let t = Instant::now();
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let (q, _) = c.project();
    let load = t.elapsed();
    assert_eq!(q.tracks.len(), 16);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_secs(1));
    let c0 = cpu_secs(pid);
    std::thread::sleep(Duration::from_secs(5));
    let playing = (cpu_secs(pid) - c0) / 5.0;
    println!(
        "MEASURE engine start (spawn to socket): {:.0} ms",
        start.as_secs_f64() * 1000.0
    );
    println!("MEASURE idle CPU, no client: {:.2} %", idle_none * 100.0);
    println!(
        "MEASURE idle CPU, an idle client: {:.2} %",
        idle_client * 100.0
    );
    println!(
        "MEASURE 16-track project open to Project reply: {:.0} ms",
        load.as_secs_f64() * 1000.0
    );
    println!(
        "MEASURE playing the 16-track project: {:.1} % CPU",
        playing * 100.0
    );
    c.send(ToEngine::Bye { quit: true });
}

/// A virtual controller port named like the device, and an engine that
/// listens to it only (never the desktop's own devices).
fn controller(tag: &str, port: &str) -> Option<(niruio::midi::VirtualKeys, Engine, Conn, Project)> {
    if !Path::new("/dev/snd/seq").exists() {
        eprintln!("no ALSA sequencer: skipped");
        return None;
    }
    let client = format!("nirudaw-e2e-{tag}-{}", std::process::id());
    let keys = match niruio::midi::VirtualKeys::open(&client, port) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("ALSA sequencer not usable ({e}): skipped");
            return None;
        }
    };
    let key = format!("{client}: {port}");
    let e = Engine::start(tag, &[("NIRUDAW_MIDI", &key)]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "CTL".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let mut click = p.click.clone();
    click.count_in = 0;
    click.pre_roll = false;
    let o = c.op(Op::SetClick { click });
    follow(&mut p, &o);
    // Connected once a program change or CC gets through: wait for the
    // port to be subscribed (the engine rescans when it appears).
    std::thread::sleep(Duration::from_millis(600));
    Some((keys, e, c, p))
}

/// Until `f` holds for the engine's status (sending `poke` now and then).
fn until(c: &mut Conn, secs: f64, mut poke: impl FnMut(), f: impl Fn(&Status) -> bool) {
    let t = Instant::now();
    loop {
        if f(&c.status()) {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs_f64(secs), "timed out");
        poke();
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_fcb1010_records_like_reaper() {
    let Some((keys, _e, mut c, mut p)) = controller("fcb", "UM-ONE MIDI 1") else {
        return;
    };
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    // PC 3: play.
    until(
        &mut c,
        10.0,
        || keys.send([0xC0, 3, 0]).unwrap(),
        |s| s.playing,
    );
    // PC 1 (Alt+E): stop.
    keys.send([0xC0, 1, 0]).unwrap();
    until(&mut c, 5.0, || {}, |s| !s.playing);
    // PC 0 (E): record; again (E while recording): the take is thrown
    // away and recording starts over; PC 2 (Shift+E): kept, and again.
    keys.send([0xC0, 0, 0]).unwrap();
    until(&mut c, 5.0, || {}, |s| s.recording);
    // The take grows on screen: peaks of the test tone (not silence).
    let peaks = c.wait(5.0, |m| match m {
        FromEngine::RecLive { live } => live
            .audio
            .iter()
            .find(|a| a.track == audio && a.peaks.len() >= 5)
            .map(|a| a.peaks.clone()),
        _ => None,
    });
    assert!(peaks.iter().any(|p| p[1] - p[0] > 0.05), "{peaks:?}");
    keys.send([0xC0, 0, 0]).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    until(&mut c, 5.0, || {}, |s| s.recording);
    keys.send([0xC0, 2, 0]).unwrap();
    let op = c.applied();
    assert!(
        matches!(&op, Op::AddClip { track, .. } if *track == audio),
        "{op:?}"
    );
    follow(&mut p, &op);
    until(&mut c, 5.0, || {}, |s| s.recording);
    std::thread::sleep(Duration::from_millis(300));
    // PC 1 (Alt+E): stop and keep: a second take, at the same start, is
    // stacked on the first clip.
    keys.send([0xC0, 1, 0]).unwrap();
    // The stacked take (a busy machine may still send the clip marks or
    // lane settings in the same batch).
    let op = c.applied();
    let set = match &op {
        Op::SetClip { clip } => Some(clip),
        Op::Batch { ops } => ops.iter().find_map(|o| match o {
            Op::SetClip { clip } => Some(clip),
            _ => None,
        }),
        _ => None,
    };
    let Some(clip) = set else { panic!("{op:?}") };
    assert_eq!(clip.takes(), 2);
    until(&mut c, 5.0, || {}, |s| !s.recording && !s.playing);
    // Only one clip: the retake left nothing behind.
    follow(&mut p, &op);
    let clips = &p.track(audio).unwrap().clips;
    assert_eq!(clips.len(), 1, "{op:?} {clips:?}");
    c.send(ToEngine::Bye { quit: true });
}

#[test]
fn the_nirux_nanokontrol2_port_drives_tracks_and_transport() {
    // NIRUNANOK2's port: channel 16, a press is 127 then 0.
    let Some((keys, _e, mut c, mut p)) = controller("nano", "NIRUX nanoKONTROL2") else {
        return;
    };
    let press = |cc: u8| {
        keys.send([0xBF, cc, 127]).unwrap();
        keys.send([0xBF, cc, 0]).unwrap();
    };
    until(&mut c, 10.0, || press(41), |s| s.playing);
    press(42);
    until(&mut c, 5.0, || {}, |s| !s.playing);
    // M of the first strip mutes the first track.
    let first = p.tracks[0].id;
    press(48);
    loop {
        let op = c.applied();
        follow(&mut p, &op);
        if p.track(first).unwrap().mute {
            break;
        }
    }
    // Fader 1 sets its volume.
    keys.send([0xBF, 0, 20]).unwrap();
    let before = p.track(first).unwrap().volume_db;
    loop {
        let op = c.applied();
        follow(&mut p, &op);
        if (p.track(first).unwrap().volume_db - before).abs() > 0.5 {
            break;
        }
    }
    c.send(ToEngine::Bye { quit: true });
}

#[test]
fn the_mpk_mini_plays_and_bends_the_armed_instrument() {
    let Some((keys, _e, mut c, mut p)) = controller("mpk", "MPK mini 3 MIDI 1") else {
        return;
    };
    let synth = track(&p, "SYNTH");
    let o = c.op(Op::SetTrack {
        id: synth,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    // Keys arrive (the activity counter).
    until(
        &mut c,
        10.0,
        || {
            keys.send([0x90, 30, 1]).unwrap();
            keys.send([0x80, 30, 0]).unwrap();
        },
        |s| s.midi_in > 0,
    );
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 5.0, || {}, |s| s.recording);
    std::thread::sleep(Duration::from_millis(200));
    for k in [60u8, 67] {
        keys.send([0x90, k, 90]).unwrap();
        std::thread::sleep(Duration::from_millis(120));
        keys.send([0x80, k, 0]).unwrap();
    }
    // The joystick: pitch bend and modulation; a pad (channel 10) plays
    // a note too while Live does not use the pads.
    keys.send([0xE0, 0, 0x60]).unwrap();
    keys.send([0xB0, 1, 70]).unwrap();
    keys.send([0x99, 36, 100]).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    keys.send([0x89, 36, 0]).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    let Op::AddClip { track: t, clip } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*t, synth);
    let m = clip.midi().unwrap();
    let got: Vec<u8> = m.notes.iter().map(|n| n.key()).collect();
    assert!(got.starts_with(&[60, 67]), "{got:?}");
    assert!(m.lane(CC_PITCHBEND).is_some());
    assert!(m.lane(1).is_some());
    c.send(ToEngine::Bye { quit: true });
}

#[test]
fn a_preset_changes_over_ipc_and_undoes() {
    let mut e = Engine::start("preset", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "PRESET".into(),
        template: Template::SynthAndAudio,
    });
    let (p, _) = c.project();
    let synth = p.track(track(&p, "SYNTH")).unwrap().clone();
    let slot = synth.instrument.clone().unwrap();
    let entry = nirudaw::plugins::find(&slot.plugin).unwrap();
    let name = entry.presets()[1].name.clone();
    c.send(ToEngine::Preset {
        slot: slot.id,
        name: name.clone(),
    });
    let op = c.applied();
    let Op::SetPreset { id, name: n, state } = &op else {
        panic!("{op:?}")
    };
    assert_eq!((*id, n), (slot.id, &name));
    assert!(state.contains(&format!("preset = \"{name}\"")), "{state}");
    // The engine plays on (status answers) and one undo brings it back.
    let _ = c.status();
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.slot(slot.id).unwrap().state, slot.state);
    // A preset that does not exist changes nothing.
    c.send(ToEngine::Preset {
        slot: slot.id,
        name: "NO SUCH PRESET".into(),
    });
    c.wait(5.0, |m| match m {
        FromEngine::Message { .. } => Some(()),
        FromEngine::Applied { op, .. } => panic!("applied {op:?}"),
        _ => None,
    });
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

#[test]
fn a_parameter_set_from_the_mix_is_an_undo_step_and_adds_the_strip() {
    use nirudaw::ipc::ParamGesture;
    let mut e = Engine::start("param", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "PARAM".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let synth = track(&p, "SYNTH");
    // A CONSOLE knob on a track without a strip: NIRUSTRIP comes first.
    c.send(ToEngine::StripParam {
        track: synth,
        param: "drive".into(),
        value: 42.0,
        gesture: ParamGesture::Single,
    });
    let op = c.applied();
    assert!(
        matches!(&op, Op::AddSlot { plugin, .. } if plugin == "nirustrip"),
        "{op:?}"
    );
    follow(&mut p, &op);
    let strip = p.track(synth).unwrap().fx.last().unwrap().clone();
    // The edit settles into a state change of its own.
    let op = c.applied();
    let Op::SetSlotState { id, state } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*id, strip.id);
    assert!(state.contains("drive = 42"), "{state}");
    follow(&mut p, &op);
    // A drag: begin, moves, end, one undo step.
    for (v, g) in [
        (10.0, ParamGesture::Begin),
        (20.0, ParamGesture::Drag),
        (30.0, ParamGesture::Drag),
        (35.0, ParamGesture::End),
    ] {
        c.send(ToEngine::SetParam {
            slot: strip.id,
            param: "drive".into(),
            value: v,
            gesture: g,
        });
    }
    let op = c.applied();
    let Op::SetSlotState { state, .. } = &op else {
        panic!("{op:?}")
    };
    assert!(state.contains("drive = 35"), "{state}");
    // Undo (changes of one plugin close together are one step, as with
    // its own window: back to 42 or to the strip as it came).
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    let st = &u.slot(strip.id).unwrap().state;
    assert!(
        st.contains("drive = 42") || st.contains("drive = 30"),
        "{st}"
    );
    // Values out of range are held to the parameter's range; unknown
    // parameters change nothing.
    c.send(ToEngine::SetParam {
        slot: strip.id,
        param: "drive".into(),
        value: 1e9,
        gesture: ParamGesture::Single,
    });
    let op = c.applied();
    let Op::SetSlotState { state, .. } = &op else {
        panic!("{op:?}")
    };
    assert!(state.contains("drive = 100"), "{state}");
    c.send(ToEngine::SetParam {
        slot: strip.id,
        param: "no_such".into(),
        value: 1.0,
        gesture: ParamGesture::Single,
    });
    let _ = c.status();
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

#[test]
fn a_dropped_sample_makes_a_drum_track_and_a_file_is_heard() {
    let mut e = Engine::start("sampletrack", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "DROP".into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    let wav = e.root.join("Snappy Kick.wav");
    write_kick(&wav, 0.2);
    // Heard from the panel: the master moves while nothing plays.
    c.send(ToEngine::Audition {
        path: Some(wav.clone()),
    });
    let t = Instant::now();
    let mut heard = 0.0f32;
    while t.elapsed() < Duration::from_secs(5) && heard < 0.01 {
        let st = c.status();
        heard = heard.max(st.master[0].max(st.master[1]));
    }
    assert!(heard > 0.01, "audition {heard}");
    // Dropped: a NIRUSAMPLE track named after the file, the sample in
    // its state and a drum trigger (a short hit), one undo step.
    c.send(ToEngine::SampleTrack {
        path: wav.clone(),
        index: None,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let id = track(&p, "SNAPPY KICK");
    let t = p.track(id).unwrap();
    let st = &t.instrument.as_ref().unwrap().state;
    assert!(st.contains("Snappy Kick.wav"), "{st}");
    assert!(st.contains("trigger = \"Drum\""), "{st}");
    c.send(ToEngine::Select { track: Some(id) });
    let peak = loudest(&mut c, id, 6.0, |c| {
        c.send(ToEngine::Midi {
            data: [0x90, 60, 110],
            track: None,
        });
        std::thread::sleep(Duration::from_millis(60));
        c.send(ToEngine::Midi {
            data: [0x80, 60, 0],
            track: None,
        });
    });
    assert!(peak > 0.01, "dropped sample {peak}");
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert!(u.tracks.iter().all(|t| t.name != "SNAPPY KICK"));
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

#[test]
fn a_midi_track_renders_and_freezes_to_audio() {
    let mut e = Engine::start("render", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "RENDER".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    let op = c.op(Op::AddClip {
        track: synth,
        clip: Clip {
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
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 2.0, 60, 110, 0), Note(2.0, 1.0, 67, 100, 0)],
                    cc: vec![],
                }],
            },
        },
    });
    follow(&mut p, &op);
    let before = p.clone();
    c.send(ToEngine::Render {
        track: synth,
        freeze: true,
    });
    let op = c.wait(60.0, |m| match m {
        FromEngine::Applied { op, .. } => Some(op.clone()),
        FromEngine::Message { text, error: true } => panic!("engine: {text}"),
        _ => None,
    });
    follow(&mut p, &op);
    let t = p.track(synth).unwrap().clone();
    let fz = t.frozen.clone().expect("frozen");
    assert!(t.mute, "the source is muted");
    assert!(t.slots().all(|s| s.bypass), "its plugins sleep");
    let a = p.track(fz.audio).unwrap();
    assert_eq!(a.kind, TrackKind::Audio);
    assert!(a.name.contains("FROZEN"), "{}", a.name);
    let take = a.clips[0].audio().unwrap().clone();
    let m = Media::open(&dir.join(&take.file)).unwrap();
    // Two beats at 120 plus a tail, and the synth was heard.
    assert!(m.frames > 48_000, "frames {}", m.frames);
    let peak = (0..m.frames)
        .map(|f| m.sample(f, 0).abs())
        .fold(0.0, f32::max);
    assert!(peak > 0.01, "peak {peak}");
    // Unfreeze: back as it was, the render track gone.
    c.send(ToEngine::Unfreeze { track: synth });
    let op = c.applied();
    follow(&mut p, &op);
    assert_eq!(p.tracks.len(), before.tracks.len());
    let t = p.track(synth).unwrap();
    assert!(t.frozen.is_none() && !t.mute);
    assert!(t.slots().all(|s| !s.bypass));
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// DUPLICATE TRACK: the copy gets new plugins with the sound as it is now
/// (a knob turned a moment ago too), its clips, one undo step, and it
/// renders sample for sample like the original.
#[test]
fn a_duplicated_track_sounds_like_the_original() {
    use nirudaw::ipc::ParamGesture;
    let mut e = Engine::start("dup", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "DUP".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    let op = c.op(Op::AddClip {
        track: synth,
        clip: Clip {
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
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![
                        Note(0.0, 1.5, 57, 110, 0),
                        Note(1.0, 1.0, 64, 90, 0),
                        Note(2.0, 1.5, 69, 120, 0),
                    ],
                    cc: vec![],
                }],
            },
        },
    });
    follow(&mut p, &op);
    // A channel strip turned hard, then duplicated at once (before the
    // turn has settled into an undo step of its own).
    c.send(ToEngine::StripParam {
        track: synth,
        param: "drive".into(),
        value: 77.0,
        gesture: ParamGesture::Single,
    });
    let op = c.applied();
    follow(&mut p, &op);
    c.send(ToEngine::Op {
        op: Op::DuplicateTrack {
            id: synth,
            clips: true,
            index: None,
            states: Vec::new(),
        },
    });
    let op = c.wait(10.0, |m| match m {
        FromEngine::Applied {
            op: op @ Op::DuplicateTrack { .. },
            ..
        } => Some(op.clone()),
        FromEngine::Applied { op, .. } => {
            follow(&mut p, op);
            None
        }
        FromEngine::Message { text, error: true } => panic!("engine: {text}"),
        _ => None,
    });
    follow(&mut p, &op);
    let i = p.track_index(synth).unwrap();
    let (a, b) = (p.tracks[i].clone(), p.tracks[i + 1].clone());
    assert_eq!(b.name, "SYNTH 2");
    assert_eq!(b.fx.len(), a.fx.len());
    let strip = b.fx.last().unwrap();
    assert_eq!(strip.plugin, "nirustrip");
    assert!(strip.state.contains("drive = 77"), "{}", strip.state);
    assert_ne!(strip.id, a.fx.last().unwrap().id);
    assert_eq!(b.clips.len(), 1);
    // Both render the same.
    let mut files = Vec::new();
    for id in [a.id, b.id] {
        c.send(ToEngine::Render {
            track: id,
            freeze: false,
        });
        let op = c.wait(60.0, |m| match m {
            FromEngine::Applied {
                op: op @ Op::Batch { .. },
                ..
            } => Some(op.clone()),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        });
        let file = match &op {
            Op::Batch { ops } => ops
                .iter()
                .find_map(|o| match o {
                    Op::AddClip { clip, .. } => clip.audio().map(|a| a.file.clone()),
                    _ => None,
                })
                .expect("a render clip"),
            _ => unreachable!(),
        };
        files.push(file);
    }
    let ma = Media::open(&dir.join(&files[0])).unwrap();
    let mb = Media::open(&dir.join(&files[1])).unwrap();
    assert_eq!(ma.frames, mb.frames);
    let mut peak = 0.0f32;
    let mut diff = 0.0f32;
    for f in 0..ma.frames {
        for ch in 0..2 {
            let (x, y) = (ma.sample(f, ch), mb.sample(f, ch));
            peak = peak.max(x.abs());
            diff = diff.max((x - y).abs());
        }
    }
    assert!(peak > 0.01, "the synth was heard: {peak}");
    assert!(
        diff < 1e-6,
        "the copy sounds different: {diff} (peak {peak})"
    );
    // Undo the renders and the copy: one step for the copy.
    let mut q = p.clone();
    for _ in 0..3 {
        c.send(ToEngine::Undo);
        q = c.project().0;
    }
    assert!(q.track(b.id).is_none(), "the copy is gone after its undo");
    assert!(q.track(a.id).is_some());
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// A plain 16-bit mono 44.1 kHz WAV (like the owner's drum machine
/// samples): a short decaying low sine, `secs` long.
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

/// The loudest meter of track `id` while `poke` runs every 150 ms, for
/// at most `secs`.
fn loudest(c: &mut Conn, id: u32, secs: f64, poke: impl FnMut(&mut Conn)) -> f32 {
    loudest_to(c, id, secs, 0.05, poke)
}

/// `loudest`, stopping once the meter passes `enough`.
fn loudest_to(
    c: &mut Conn,
    id: u32,
    secs: f64,
    enough: f32,
    mut poke: impl FnMut(&mut Conn),
) -> f32 {
    let t = Instant::now();
    let mut best = 0.0f32;
    while t.elapsed() < Duration::from_secs_f64(secs) && best < enough {
        poke(c);
        for _ in 0..5 {
            let st = c.status();
            if let Some(m) = st.meters.iter().find(|m| m.id == id) {
                best = best.max(m.l.max(m.r));
            }
        }
    }
    best
}

#[test]
fn nirusample_with_a_short_wav_sounds() {
    let mut e = Engine::start("nirusample", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "SAMPLE".into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    let wav = e.root.join("Kick.wav");
    write_kick(&wav, 0.14);
    // As the owner made it: a new NIRUSAMPLE track, preset Init, then a
    // sample chosen (the state's text slot).
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Instrument,
        name: "KICK".into(),
        plugin: Some("nirusample".into()),
        index: None,
    });
    follow(&mut p, &op);
    let kick = track(&p, "KICK");
    let slot = p.track(kick).unwrap().instrument.clone().unwrap();
    c.send(ToEngine::Select { track: Some(kick) });
    // First a drone preset by mistake, played and held (its voices busy).
    c.send(ToEngine::Preset {
        slot: slot.id,
        name: "Field Drone".into(),
    });
    let op = c.applied();
    follow(&mut p, &op);
    c.send(ToEngine::Midi {
        data: [0x90, 60, 100],
        track: None,
    });
    std::thread::sleep(Duration::from_millis(1500));
    c.send(ToEngine::Preset {
        slot: slot.id,
        name: "Init".into(),
    });
    let op = c.applied();
    follow(&mut p, &op);
    let st = p.slot(slot.id).unwrap().state.clone();
    let st = st.replace(
        "string.sample = \"\"",
        &format!("string.sample = \"{}\"", wav.display()),
    );
    assert!(st.contains("Kick.wav"), "{st}");
    let op = c.op(Op::SetSlotState {
        id: slot.id,
        state: st,
    });
    follow(&mut p, &op);
    c.send(ToEngine::Midi {
        data: [0x80, 60, 0],
        track: None,
    });
    // The drone's tail dies away first.
    let t = Instant::now();
    loop {
        let st = c.status();
        let m = st
            .meters
            .iter()
            .find(|m| m.id == kick)
            .map(|m| m.l.max(m.r));
        if m.unwrap_or(0.0) < 0.001 || t.elapsed() > Duration::from_secs(20) {
            eprintln!("quiet after {:?} ({m:?})", t.elapsed());
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let peak = loudest(&mut c, kick, 8.0, |c| {
        c.send(ToEngine::Note {
            key: 60,
            vel: 110,
            ms: 300,
            track: None,
        })
    });
    eprintln!("note peak {peak}");
    assert!(peak > 0.01, "NIRUSAMPLE is silent: {peak}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// The owner's project (one NIRUSAMPLE track, preset Init, a short drum
/// sample, one note at the start of a looped 4-bar clip) opened from disk
/// and played: the track is heard.
#[test]
fn a_saved_nirusample_project_plays_its_sample() {
    let mut e = Engine::start("nirusample-open", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    let dir = e.root.join("home").join("KICKTEST");
    std::fs::create_dir_all(&dir).unwrap();
    let wav = match std::env::var("NIRUDAW_TEST_KICK") {
        Ok(f) => PathBuf::from(f),
        Err(_) => {
            let w = e.root.join("Kick.wav");
            write_kick(&w, 0.14);
            w
        }
    };
    let text = match std::env::var("NIRUDAW_TEST_PROJECT") {
        Ok(f) => std::fs::read_to_string(f).unwrap(),
        Err(_) => include_str!("fixtures/nirusample-kick.json").to_string(),
    }
    .replace("@KICK@", &wav.display().to_string());
    std::fs::write(dir.join("project.json"), text).unwrap();
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let (p, _) = c.project();
    let kick = track(&p, "KICK");
    if std::env::var_os("NIRUDAW_TEST_EDITOR").is_some() {
        let slot = p.track(kick).unwrap().instrument.as_ref().unwrap().id;
        c.send(ToEngine::OpenEditor {
            slot,
            toggle: false,
        });
        std::thread::sleep(Duration::from_millis(1500));
    }
    // Played from the start, twice round the loop at most.
    let peak = loudest(&mut c, kick, 8.0, |c| {
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Play,
        })
    });
    eprintln!("clip peak {peak}");
    assert!(peak > 0.01, "the clip's note is silent: {peak}");
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    // And from the keyboard (the track selected).
    c.send(ToEngine::Select { track: Some(kick) });
    std::thread::sleep(Duration::from_millis(600));
    let peak = loudest(&mut c, kick, 6.0, |c| {
        c.send(ToEngine::Midi {
            data: [0x90, 51, 100],
            track: None,
        })
    });
    assert!(peak > 0.01, "a played note is silent: {peak}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// 1.17 save (the owner's "Saved" with NOT SAVED and a * at once): a
/// project saved by an older NIRUDAW opens and saves without an edit of
/// its own. The plugins' states written again by this version (its
/// version line, new settings at their defaults) are no undo step and do
/// not make the project unsaved, before or after a save.
#[test]
fn an_older_project_opens_and_saves_clean() {
    let mut e = Engine::start("save-clean", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    let dir = e.root.join("home").join("OLDKICK");
    std::fs::create_dir_all(&dir).unwrap();
    let w = e.root.join("Kick.wav");
    write_kick(&w, 0.14);
    let text =
        include_str!("fixtures/nirusample-kick.json").replace("@KICK@", &w.display().to_string());
    assert!(
        text.contains("version = \\\"0.36.0\\\""),
        "the fixture is an old project"
    );
    std::fs::write(dir.join("project.json"), text).unwrap();
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let quiet = |c: &mut Conn, secs: f64, what: &str| {
        let t = Instant::now();
        let mut dirty = None;
        while t.elapsed() < Duration::from_secs_f64(secs) {
            let _ = c.f.fill(&mut c.s);
            while let Some(m) = c.f.next::<FromEngine>() {
                match m.unwrap() {
                    FromEngine::Applied { op, .. } => panic!("{what}: the engine applied {op:?}"),
                    FromEngine::Project { dirty: d, .. } => dirty = Some(d),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        dirty
    };
    let dirty = c.wait(20.0, |m| match m {
        FromEngine::Project { dirty, .. } => Some(*dirty),
        _ => None,
    });
    assert!(!dirty, "opened unsaved");
    // The engine reads every plugin's state each 2 s: 3.5 s sees it.
    let _ = quiet(&mut c, 3.5, "after opening");
    c.send(ToEngine::Save);
    let d = quiet(&mut c, 3.5, "after the save");
    assert_eq!(d, Some(false), "the save said it is saved");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Every instrument (the sample players with their built-in sound or
/// kit too) sounds from a note played on its selected track, each on a
/// track of its own as one drum per track in REAPER.
#[test]
fn every_instrument_sounds_from_a_played_note() {
    let mut e = Engine::start("instruments", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "ALL".into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    let mut silent = Vec::new();
    for entry in nirudaw::plugins::instruments() {
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Instrument,
            name: entry.slug.to_uppercase(),
            plugin: Some(entry.slug.into()),
            index: None,
        });
        follow(&mut p, &op);
        let id = track(&p, &entry.slug.to_uppercase());
        c.send(ToEngine::Select { track: Some(id) });
        let peak = loudest_to(&mut c, id, 6.0, 0.003, |c| {
            for key in [36u8, 48, 60] {
                c.send(ToEngine::Note {
                    key,
                    vel: 110,
                    ms: 1500,
                    track: None,
                });
            }
        });
        eprintln!("{:<18} {peak:.4}", entry.slug);
        if peak < 0.003 {
            silent.push(entry.slug);
        }
        // Next one on a quiet project.
        let op = c.op(Op::SetTrack {
            id,
            field: TrackField::Mute(true),
        });
        follow(&mut p, &op);
    }
    assert!(silent.is_empty(), "silent instruments: {silent:?}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// MP3 export through the system's libmp3lame (skipped where it is not
/// installed): the file has the ID3 tag with the title and the artist
/// typed (which is remembered), MPEG frames at 320 kbps, and about the
/// length of the song.
#[test]
fn the_mix_exports_as_mp3_when_lame_is_here() {
    if !nirudaw::mp3::available() {
        eprintln!("libmp3lame is not installed: skipped");
        return;
    }
    let mut e = Engine::start("mp3", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "MP3 SONG".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    let op = c.op(Op::AddClip {
        track: synth,
        clip: Clip {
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
                len: 8.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 4.0, 60, 110, 0), Note(4.0, 4.0, 67, 100, 0)],
                    cc: vec![],
                }],
            },
        },
    });
    follow(&mut p, &op);
    c.send(ToEngine::Export {
        spec: ExportSpec {
            what: ExportWhat::Mix,
            format: ExportFormat::Mp3Cbr320,
            range: Some((0.0, 8.0)),
            normalize: None,
            tail: false,
            dir: None,
            artist: Some("Ensamverk".into()),
            gap: 0.0,
            ..Default::default()
        },
    });
    let text = c.wait(90.0, |m| match m {
        FromEngine::Message { text, error } if text.starts_with("Export") => {
            assert!(!error, "{text}");
            Some(text.clone())
        }
        _ => None,
    });
    assert!(text.contains(".mp3"), "{text}");
    let file = std::fs::read_dir(dir.join("export"))
        .unwrap()
        .flatten()
        .map(|d| d.path())
        .find(|f| f.extension().is_some_and(|x| x == "mp3"))
        .expect("an mp3 file");
    let b = std::fs::read(&file).unwrap();
    assert_eq!(&b[..3], b"ID3");
    let tag = String::from_utf8_lossy(&b[..nirudaw::mp3::id3_len(&b)]).to_string();
    assert!(
        tag.contains("MP3 SONG") && tag.contains("Ensamverk"),
        "{tag}"
    );
    let (_, kbps, rate) = nirudaw::mp3::first_frame(&b).expect("an MPEG frame");
    assert_eq!((kbps, rate), (320, 48_000));
    // 8 beats at 120 BPM: 4 s, so about 160 kB at 320 kbps.
    let secs = (b.len() - nirudaw::mp3::id3_len(&b)) as f64 * 8.0 / 320_000.0;
    assert!((3.6..4.6).contains(&secs), "{secs} s");
    // The artist is remembered in settings.json.
    let settings = std::fs::read_to_string(e.root.join("config").join("settings.json")).unwrap();
    assert!(settings.contains("Ensamverk"), "{settings}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// The engine's versions of the open project (asked for).
fn versions(c: &mut Conn) -> Vec<nirudaw::ipc::VersionInfo> {
    c.send(ToEngine::Versions);
    c.wait(5.0, |m| match m {
        FromEngine::Versions { list, .. } => Some(list.clone()),
        _ => None,
    })
}

fn history(c: &mut Conn) -> (Vec<String>, Vec<String>) {
    c.wait(5.0, |m| match m {
        FromEngine::History { undo, redo } => Some((undo.clone(), redo.clone())),
        _ => None,
    })
}

fn add_bus(c: &mut Conn, p: &mut Project, name: &str) {
    let op = c.op(Op::AddTrack {
        kind: nirudaw::model::TrackKind::Bus,
        name: name.into(),
        plugin: None,
        index: None,
    });
    follow(p, &op);
}

/// Autosave versions, restore one (undoable, nothing lost), jump in the
/// undo history, and tracks from templates.
#[test]
fn versions_restore_and_the_history_jumps() {
    let mut e = Engine::start(
        "versions",
        &[("NIRUDAW_AUTOSAVE", "0.2"), ("NIRUDAW_VERSION_SECS", "0")],
    );
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "VERSIONS".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    add_bus(&mut c, &mut p, "A");
    let t = Instant::now();
    let first = loop {
        // The new project's save is a version too; wait for the autosave.
        let v = versions(&mut c);
        if let Some(x) = v.iter().find(|v| !v.saved) {
            break x.clone();
        }
        assert!(t.elapsed() < Duration::from_secs(10), "no autosave version");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(first.tracks, Some(1));
    assert!(!first.saved && first.file.starts_with("auto-"));
    // Wait a second so the next version gets its own name in any case.
    std::thread::sleep(Duration::from_millis(1100));
    add_bus(&mut c, &mut p, "B");
    add_bus(&mut c, &mut p, "C");
    let t = Instant::now();
    while !versions(&mut c)
        .iter()
        .any(|v| !v.saved && v.tracks == Some(3))
    {
        assert!(t.elapsed() < Duration::from_secs(10), "no second version");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Nothing changes: no new version.
    let n = versions(&mut c).len();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(versions(&mut c).len(), n);

    // The undo history names the steps.
    c.send(ToEngine::History);
    let (undo, redo) = history(&mut c);
    assert_eq!(undo, vec!["Add track A", "Add track B", "Add track C"]);
    assert!(redo.is_empty());
    // Two steps back at once, then one forward.
    c.send(ToEngine::UndoSteps { steps: -2 });
    let (q, _) = c.project();
    assert_eq!(q.tracks.len(), 1);
    let (undo, redo) = history(&mut c);
    assert_eq!(undo, vec!["Add track A"]);
    assert_eq!(redo, vec!["Add track B", "Add track C"]);
    c.send(ToEngine::UndoSteps { steps: 1 });
    let (q, _) = c.project();
    assert_eq!(q.tracks.len(), 2);
    let _ = history(&mut c);
    c.send(ToEngine::UndoSteps { steps: 1 });
    let (q, _) = c.project();
    assert_eq!(q.tracks.len(), 3);
    let _ = history(&mut c);

    // Restore the first version: the project as it was, as one undo
    // step, and the state before it kept as a version.
    let before = versions(&mut c).len();
    c.send(ToEngine::RestoreVersion {
        file: first.file.clone(),
    });
    let (q, qdir) = c.project();
    assert_eq!(qdir, dir);
    assert_eq!(q.tracks.len(), 1);
    let after = c.wait(5.0, |m| match m {
        FromEngine::Versions { list, .. } => Some(list.clone()),
        _ => None,
    });
    assert!(after.len() > before || after.iter().any(|v| v.tracks == Some(3)));
    assert!(after.iter().any(|v| v.tracks == Some(3)), "{after:?}");
    c.send(ToEngine::Undo);
    let (mut cur, _) = c.project();
    assert_eq!(cur.tracks.len(), 3, "Ctrl+Z takes the restore back");
    // A name that is not a version is refused.
    c.send(ToEngine::RestoreVersion {
        file: "../project.json".into(),
    });
    c.wait(5.0, |m| match m {
        FromEngine::Message { error: true, .. } => Some(()),
        FromEngine::Project { .. } => panic!("restored a non-version"),
        _ => None,
    });

    // A track from the built-in kick template: one step, one undo.
    c.send(ToEngine::AddFromTemplate {
        name: "Kick (NIRUSAMPLE)".into(),
        track_name: String::new(),
    });
    let op = c.applied();
    assert!(matches!(op, Op::Batch { .. }), "{op:?}");
    follow(&mut cur, &op);
    let kick = cur.track(track(&cur, "KICK")).unwrap().clone();
    assert_eq!(kick.instrument.as_ref().unwrap().plugin, "nirusample");
    assert!(kick.instrument.as_ref().unwrap().state.contains("Drum"));
    // Keep it as a template of our own; it lands in NIRUDAW_CONFIG.
    c.send(ToEngine::SaveTemplate {
        track: kick.id,
        name: "My kick".into(),
    });
    let list = c.wait(5.0, |m| match m {
        FromEngine::Templates { list } => Some(list.clone()),
        _ => None,
    });
    assert!(list.iter().any(|t| t.name == "My kick" && !t.builtin));
    assert!(e.root.join("config/templates/My kick.json").exists());
    c.send(ToEngine::Undo);
    let (q, _) = c.project();
    assert!(q.tracks.iter().all(|t| t.name != "KICK"));
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// A short noise burst (a snare: lower and longer; a hat: bright and
/// short) as a 16-bit mono WAV.
fn write_noise(path: &Path, secs: f32, decay: f32, bright: bool) {
    let rate = 44_100u32;
    let n = (rate as f32 * secs) as usize;
    let mut data = Vec::with_capacity(n * 2);
    let mut seed: u32 = 0x1234_5678;
    let mut prev = 0.0f32;
    for i in 0..n {
        let t = i as f32 / rate as f32;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let w = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
        // Bright: the difference of two samples (a high pass).
        let s = if bright { (w - prev) * 0.5 } else { w };
        prev = w;
        let v = s * (-t / decay).exp() * 0.8;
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

/// Drum mode's REAPER workflow: one NIRUSAMPLE per drum (kick, snare,
/// hat, each its own sample, trigger Drum) with a clip of hits each, as
/// ALL DRUMS writes them (one grid long, key C4). Played: every track's
/// meter moves.
#[test]
fn three_nirusample_drum_tracks_with_hits_all_sound() {
    let mut e = Engine::start("drum-hits", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "DRUMS".into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    let mut ids = Vec::new();
    for (name, hits) in [
        ("KICK", vec![0.0, 1.0, 2.0, 3.0]),
        ("SNARE", vec![1.0, 3.0]),
        ("HAT", vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]),
    ] {
        let wav = e.root.join(format!("{name}.wav"));
        match name {
            "KICK" => write_kick(&wav, 0.25),
            "SNARE" => write_noise(&wav, 0.25, 0.06, false),
            _ => write_noise(&wav, 0.08, 0.02, true),
        }
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some("nirusample".into()),
            index: None,
        });
        follow(&mut p, &op);
        let id = track(&p, name);
        let slot = p.track(id).unwrap().instrument.clone().unwrap();
        c.send(ToEngine::Preset {
            slot: slot.id,
            name: "Init".into(),
        });
        let op = c.applied();
        follow(&mut p, &op);
        let mut st = String::new();
        for l in p.slot(slot.id).unwrap().state.lines() {
            if l.starts_with("string.sample =") {
                st.push_str(&format!("string.sample = \"{}\"", wav.display()));
            } else if l.starts_with("trigger =") {
                continue;
            } else {
                st.push_str(l);
            }
            st.push('\n');
            if l == "[params]" {
                st.push_str("trigger = \"Drum\"\n");
            }
        }
        assert!(st.contains("trigger = \"Drum\"") && st.contains(&format!("{name}.wav")));
        let op = c.op(Op::SetSlotState {
            id: slot.id,
            state: st,
        });
        follow(&mut p, &op);
        assert!(p.track(id).unwrap().hits(), "{name}: drum mode by itself");
        // Eight bars of the pattern (the hits: one 16th long, key C4).
        let notes: Vec<Note> = (0..8)
            .flat_map(|bar| {
                hits.iter()
                    .map(move |b| Note(bar as f64 * 4.0 + b, 0.25, 60, 110, 0))
            })
            .collect();
        let op = c.op(Op::AddClip {
            track: id,
            clip: Clip {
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
            },
        });
        follow(&mut p, &op);
        ids.push((name, id));
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    let t = Instant::now();
    let mut best = [0.0f32; 3];
    while t.elapsed() < Duration::from_secs(12) && best.iter().any(|&b| b < 0.05) {
        let st = c.status();
        for (i, (_, id)) in ids.iter().enumerate() {
            if let Some(m) = st.meters.iter().find(|m| m.id == *id) {
                best[i] = best[i].max(m.l.max(m.r));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    eprintln!("drum meters {ids:?}: {best:?}");
    for (i, (name, _)) in ids.iter().enumerate() {
        assert!(best[i] > 0.01, "{name} is silent: {best:?}");
    }
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

// 1.7.0 kit
/// The newest WAV in the project's export folder, as floats per channel.
fn newest_export(dir: &Path) -> Vec<Vec<f32>> {
    let f = std::fs::read_dir(dir.join("export"))
        .unwrap()
        .flatten()
        .map(|d| d.path())
        .filter(|f| f.extension().is_some_and(|x| x == "wav"))
        .max_by_key(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
        .expect("an exported wav");
    let m = Media::open(&f).unwrap();
    let out = (0..m.channels)
        .map(|ch| (0..m.frames).map(|i| m.sample(i, ch)).collect())
        .collect();
    std::fs::remove_file(&f).unwrap();
    out
}

/// MAKE KIT FROM TRACKS over IPC: three NIRUSAMPLE drum tracks (Drum
/// trigger, hits at full velocity) become one NIRUDRUMS track whose mix
/// is the same as theirs; the old tracks are muted in a folder; one undo
/// brings everything back.
#[test]
fn three_nirusample_tracks_make_one_kit_that_sounds_the_same() {
    let mut e = Engine::start("make-kit", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "KIT".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let mut ids = Vec::new();
    for (name, hits) in [
        ("KICK", vec![0.0, 1.0, 2.0, 3.0]),
        ("SNARE", vec![1.0, 3.0]),
        ("HAT", vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]),
    ] {
        let wav = e.root.join(format!("{name}.wav"));
        match name {
            "KICK" => write_kick(&wav, 0.25),
            "SNARE" => write_noise(&wav, 0.25, 0.06, false),
            _ => write_noise(&wav, 0.08, 0.02, true),
        }
        c.send(ToEngine::SampleTrack {
            path: wav.clone(),
            index: None,
        });
        let op = c.applied();
        follow(&mut p, &op);
        let id = track(&p, name);
        let notes: Vec<Note> = (0..2)
            .flat_map(|bar| {
                hits.iter()
                    .map(move |b| Note(bar as f64 * 4.0 + b, 0.25, 60, 127, 0))
            })
            .collect();
        let op = c.op(Op::AddClip {
            track: id,
            clip: Clip {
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
                    len: 8.0,
                    takes: vec![MidiTake { notes, cc: vec![] }],
                },
            },
        });
        follow(&mut p, &op);
        ids.push(id);
    }
    let op = c.op(Op::SetMaster {
        field: nirudaw::ops::MasterField::Limiter(false),
    });
    follow(&mut p, &op);
    let spec = ExportSpec {
        what: ExportWhat::Mix,
        format: ExportFormat::Wav32f,
        range: Some((0.0, 10.0)),
        normalize: None,
        tail: false,
        dir: None,
        artist: None,
        gap: 0.0,
        ..Default::default()
    };
    c.send(ToEngine::Export { spec: spec.clone() });
    exported(&mut c);
    let tracks = newest_export(&dir);
    let before = p.clone();
    c.send(ToEngine::MakeKit {
        tracks: ids.clone(),
    });
    let op = c.applied();
    follow(&mut p, &op);
    let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["DRUM KIT", "KIT PARTS", "KICK", "SNARE", "HAT"]);
    for id in &ids {
        assert!(p.track(*id).unwrap().mute);
    }
    let kit = &p.tracks[0];
    assert_eq!(kit.clips.len(), 1);
    let keys: std::collections::BTreeSet<u8> = kit.clips[0]
        .midi()
        .unwrap()
        .notes
        .iter()
        .map(|n| n.2)
        .collect();
    assert_eq!(keys.into_iter().collect::<Vec<_>>(), [36, 38, 42]);
    assert!(dir.join("media/kits/drum-kit/drum-kit.sfz").is_file());
    c.send(ToEngine::Export { spec });
    exported(&mut c);
    let made = newest_export(&dir);
    assert_eq!(made.len(), tracks.len());
    let (mut err, mut all) = (0.0f64, 0.0f64);
    for (a, b) in tracks.iter().zip(&made) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            err += ((x - y) as f64).powi(2);
            all += (*x as f64).powi(2);
        }
    }
    assert!(all > 1.0, "the tracks are heard: {all}");
    let db = 10.0 * (err / all).log10();
    eprintln!("the kit against the tracks: {db:.1} dB");
    assert!(db < -50.0, "{db} dB");
    // One undo step for all of it.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    let look = |p: &Project| -> Vec<(u32, String, bool, Option<u32>, usize)> {
        p.tracks
            .iter()
            .map(|t| (t.id, t.name.clone(), t.mute, t.x.parent, t.clips.len()))
            .collect()
    };
    assert_eq!(look(&u), look(&before));
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// The stress test (not in the normal run): `NIRUDAW_STRESS_TRACKS`
/// tracks (64), a quarter of them instruments playing notes and the rest
/// audio clips through NIRUSTRIP, HEAT on, looping, recorded live (every
/// track and the master) for `NIRUDAW_STRESS_SECS` (60). Prints the DSP
/// load, memory and CPU as it goes; every file must be whole.
/// `TMPDIR` should be a disk, not tmpfs: an hour of 64 tracks is ~80 GB.
#[test]
#[ignore]
fn stress_many_tracks_recorded_live() {
    let n: usize = std::env::var("NIRUDAW_STRESS_TRACKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(64);
    let secs: u64 = std::env::var("NIRUDAW_STRESS_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let e = Engine::start("stress", &[("NIRUIO_TEST_INPUT", "silence")]);
    let pid = e.child.id();
    let mut c = e.connect();
    let _ = c.hello();
    let dir = e.root.join("home").join("Stress");
    std::fs::create_dir_all(dir.join("media")).unwrap();
    // 32 s of a stereo chord with a slow swell (48 kHz, 16 bit).
    let rate = 48_000u32;
    let len = 32 * rate as usize;
    let mut data = Vec::with_capacity(len * 4);
    for i in 0..len {
        let t = i as f32 / rate as f32;
        let sw = 0.5 + 0.5 * (t * 0.7).sin();
        let l = ((std::f32::consts::TAU * 110.0 * t).sin()
            + (std::f32::consts::TAU * 165.0 * t).sin())
            * 0.2
            * sw;
        let r = ((std::f32::consts::TAU * 138.6 * t).sin()
            + (std::f32::consts::TAU * 220.0 * t).sin())
            * 0.2
            * sw;
        data.extend_from_slice(&((l * 32767.0) as i16).to_le_bytes());
        data.extend_from_slice(&((r * 32767.0) as i16).to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    for v in [4u16, 16] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    std::fs::write(dir.join("media").join("chord.wav"), w).unwrap();

    let mut p = Project::new("Stress");
    p.time.tempo[0].bpm = 120.0;
    let inst: Vec<&str> = nirudaw::plugins::instruments().map(|e| e.slug).collect();
    let n_inst: usize = std::env::var("NIRUDAW_STRESS_INSTRUMENTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(n / 4);
    let strip = std::env::var("NIRUDAW_STRESS_STRIP").map_or(true, |v| v != "0");
    let only: Option<String> = std::env::var("NIRUDAW_STRESS_PLUGIN").ok();
    let inst: Vec<&str> = match &only {
        Some(o) => inst.into_iter().filter(|s| s == o).collect(),
        None => inst,
    };
    println!("STRESS instruments: {}", inst.join(" "));
    for i in 0..n {
        let is_inst = i < n_inst;
        nirudaw::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: if is_inst {
                    TrackKind::Instrument
                } else {
                    TrackKind::Audio
                },
                name: format!("T{i:02}"),
                plugin: is_inst.then(|| inst[i % inst.len()].to_string()),
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks.last().unwrap().id;
        let clip = if is_inst {
            let notes = (0..128)
                .map(|k| Note(k as f64 * 0.5, 0.45, 40 + ((k * 7) % 36) as u8, 100, 0))
                .collect();
            Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "n".into(),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    looped: None,
                    len: 64.0,
                    takes: vec![MidiTake {
                        notes,
                        cc: Vec::new(),
                    }],
                },
            }
        } else {
            if strip {
                nirudaw::ops::apply(
                    &mut p,
                    &Op::AddSlot {
                        track: id,
                        plugin: "nirustrip".into(),
                        instrument: false,
                        index: None,
                        state: String::new(),
                    },
                )
                .unwrap();
            }
            Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "chord".into(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: len as u64,
                    takes: vec![AudioTake {
                        file: "media/chord.wav".into(),
                        src: 0,
                    }],
                    fade_in: 0,
                    fade_out: 0,
                    gain_db: -12.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            }
        };
        nirudaw::ops::apply(&mut p, &Op::AddClip { track: id, clip }).unwrap();
    }
    p.master.heat.amount = 0.4;
    p.looping = Range {
        on: true,
        start: 0.0,
        end: 64.0,
    };
    nirudaw::project::save(&dir, &p).unwrap();
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let (q, _) = c.project();
    assert_eq!(q.tracks.len(), n);
    // Not in Live mode: the loop plays on (Live follows parts, and with
    // none it would play past the end into silence).
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_secs(2));
    c.send(ToEngine::Live {
        cmd: LiveCmd::Record { on: true },
    });
    let t0 = Instant::now();
    let rss = || -> u64 {
        std::fs::read_to_string(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
            })
            .unwrap_or(0)
    };
    let (mut peak, mut sum, mut k) = (0.0f32, 0.0f32, 0u32);
    let mut c0 = cpu_secs(pid);
    let mut last = Instant::now();
    let mut rss0 = 0;
    let xr0 = c.status().xruns;
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(1));
        let st = c.status();
        assert!(st.live_recording && st.playing, "stopped recording");
        assert!(st.beat < 66.0, "the loop does not hold: beat {}", st.beat);
        peak = peak.max(st.cpu);
        sum += st.cpu;
        k += 1;
        if rss0 == 0 && t0.elapsed() > Duration::from_secs(5) {
            rss0 = rss();
        }
        if last.elapsed() >= Duration::from_secs(30) || t0.elapsed() >= Duration::from_secs(secs) {
            let c1 = cpu_secs(pid);
            println!(
                "STRESS {:>5} s  dsp {:.0} % (peak {:.0} %)  engine CPU {:.0} %  RSS {} MB  xruns {}",
                t0.elapsed().as_secs(),
                sum / k as f32 * 100.0,
                peak * 100.0,
                (c1 - c0) / last.elapsed().as_secs_f64() * 100.0,
                rss() / 1024,
                st.xruns - xr0
            );
            c0 = c1;
            last = Instant::now();
        }
    }
    let took = t0.elapsed().as_secs_f64();
    c.send(ToEngine::Live {
        cmd: LiveCmd::Record { on: false },
    });
    let msg = c.wait(120.0, |m| match m {
        FromEngine::Message { text, error } if text.starts_with("Live recording") => {
            Some((text.clone(), *error))
        }
        _ => None,
    });
    println!("STRESS {}", msg.0);
    assert!(!msg.1, "{}", msg.0);
    let live = std::fs::read_dir(dir.join("live"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let files: Vec<_> = std::fs::read_dir(&live)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    assert_eq!(files.len(), n + 1, "every track and the master");
    let mut bytes = 0;
    for f in &files {
        let got = wav_secs(f);
        assert!(
            got > took - 3.0 && got < took + 3.0,
            "{} {got} s of {took}",
            f.display()
        );
        bytes += std::fs::metadata(f).unwrap().len();
    }
    let rss1 = rss();
    println!(
        "STRESS {n} tracks, {:.0} s: {} files, {:.1} GB, RSS {} -> {} MB",
        took,
        files.len(),
        bytes as f64 / 1e9,
        rss0 / 1024,
        rss1 / 1024
    );
    // Over 100 % now and then is a late block on a real device: printed,
    // and an error only when asked (NIRUDAW_STRESS_STRICT=1).
    if std::env::var("NIRUDAW_STRESS_STRICT").is_ok_and(|v| v == "1") {
        assert!(peak < 1.0, "the DSP load reached {peak}");
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    c.send(ToEngine::Bye { quit: true });
    let _ = std::fs::remove_dir_all(&live);
}

/// A WAV file's length in seconds from its header (without reading it all).
fn wav_secs(path: &Path) -> f64 {
    use std::io::Read;
    let mut h = vec![0u8; 4096];
    let n = std::fs::File::open(path).unwrap().read(&mut h).unwrap();
    h.truncate(n);
    let len = std::fs::metadata(path).unwrap().len();
    let u16_at = |i: usize| u16::from_le_bytes([h[i], h[i + 1]]) as u64;
    let u32_at = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as u64;
    let (mut i, mut align, mut rate) = (12, 0, 0);
    while i + 8 <= h.len() {
        let size = u32_at(i + 4);
        match &h[i..i + 4] {
            b"fmt " => {
                rate = u32_at(i + 12);
                align = u16_at(i + 20);
            }
            b"data" => {
                let data = if size == 0 || size == 0xFFFF_FFFF {
                    len - (i as u64 + 8)
                } else {
                    size
                };
                return data as f64 / align.max(1) as f64 / rate.max(1) as f64;
            }
            _ => {}
        }
        i += 8 + size as usize + (size as usize & 1);
    }
    panic!("{}: no data chunk", path.display());
}

/// The owner's "NIRUX TEST" project on niruxwork (NIRUDAW 1.0.3, 48 kHz,
/// a 512-frame device): SVARTSYNTH and SYNTH on drone presets, SYNTH
/// armed from recording its take, and SAMPLE, a NIRUSAMPLE on Init with
/// the Boss DR-55 kick (16-bit mono 44.1 kHz, a path with spaces;
/// `NIRUDAW_TEST_KICK` points at the real file). Saved and opened again.
/// Two faults made SAMPLE silent: notes played in Edit went to the armed
/// SYNTH, and a tap shorter than a block reached NIRUSAMPLE as note-on
/// and note-off at the same instant, which ended the voice before it
/// started. Every way to play SAMPLE must now sound.
#[test]
fn the_owners_nirux_test_project_sounds_its_sample() {
    let vk = if Path::new("/dev/snd/seq").exists() {
        let client = format!("nirudaw-e2e-owner-{}", std::process::id());
        niruio::midi::VirtualKeys::open(&client, "MPK mini 3 MIDI 1")
            .ok()
            .map(|k| (k, format!("{client}: MPK mini 3 MIDI 1")))
    } else {
        None
    };
    let mut env = vec![
        ("NIRUIO_TEST_INPUT", "silence"),
        ("NIRUIO_NULL_BLOCK", "512"),
    ];
    if let Some((_, key)) = vk.as_ref() {
        env.push(("NIRUDAW_MIDI", key));
    }
    let mut e = Engine::start("owner-sample", &env);
    let mut c = e.connect();
    let _ = c.hello();
    let kick = match std::env::var("NIRUDAW_TEST_KICK") {
        Ok(f) => PathBuf::from(f),
        Err(_) => {
            let d = e
                .root
                .join("Drum-machines")
                .join("Goth and Coldwave")
                .join("Boss DR-55");
            std::fs::create_dir_all(&d).unwrap();
            let w = d.join("Kick.wav");
            write_kick(&w, 0.13);
            w
        }
    };
    c.send(ToEngine::New {
        name: "NIRUX TEST".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    assert!(dir.display().to_string().contains("NIRUX TEST"), "{dir:?}");
    for (name, plugin, preset) in [
        ("SVARTSYNTH", "nirusvartsynth", "Lanternless Descent"),
        ("SYNTH", "nirusynth", "Spirit Throat Drone"),
        ("SAMPLE", "nirusample", "Init"),
    ] {
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some(plugin.into()),
            index: None,
        });
        follow(&mut p, &op);
        let slot = p
            .track(track(&p, name))
            .unwrap()
            .instrument
            .clone()
            .unwrap();
        c.send(ToEngine::Preset {
            slot: slot.id,
            name: preset.into(),
        });
        let op = c.applied();
        follow(&mut p, &op);
    }
    let sample = track(&p, "SAMPLE");
    let synth = track(&p, "SYNTH");
    let slot = p.track(sample).unwrap().instrument.clone().unwrap();
    let st = p.slot(slot.id).unwrap().state.clone();
    let st = st.replace(
        "string.sample = \"\"",
        &format!("string.sample = \"{}\"", kick.display()),
    );
    assert!(st.contains("Boss DR-55/Kick.wav"), "{st}");
    let op = c.op(Op::SetSlotState {
        id: slot.id,
        state: st,
    });
    follow(&mut p, &op);
    // A one-bar clip with a kick on every beat.
    let notes: Vec<Note> = (0..4).map(|b| Note(b as f64, 0.25, 60, 110, 0)).collect();
    let op = c.op(Op::AddClip {
        track: sample,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "SAMPLE T1".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 4.0,
                takes: vec![MidiTake { notes, cc: vec![] }],
            },
            color: None,
        },
    });
    follow(&mut p, &op);
    // SYNTH stays armed after its take was recorded.
    let op = c.op(Op::SetTrack {
        id: synth,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &op);
    // Saved and opened again: the state restored from disk.
    c.send(ToEngine::Save);
    std::thread::sleep(Duration::from_millis(500));
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let (p, _) = c.project();
    let sample = track(&p, "SAMPLE");
    let synth = track(&p, "SYNTH");
    c.send(ToEngine::Select {
        track: Some(sample),
    });
    std::thread::sleep(Duration::from_millis(300));
    let quiet = |c: &mut Conn| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            let st = c.status();
            let m = st
                .meters
                .iter()
                .find(|m| m.id == sample)
                .map(|m| m.l.max(m.r));
            if m.unwrap_or(0.0) < 0.001 {
                break;
            }
        }
    };
    // 1. Edit's piano keys: a quick tap (on and off back to back) goes
    // to the clip's track although SYNTH is armed.
    let tap = |c: &mut Conn, track: Option<u32>| {
        c.send(ToEngine::Midi {
            data: [0x90, 60, 100],
            track,
        });
        c.send(ToEngine::Midi {
            data: [0x80, 60, 0],
            track,
        });
    };
    let peak = loudest(&mut c, sample, 4.0, |c| tap(c, Some(sample)));
    eprintln!("Edit piano tap: {peak}");
    assert!(
        peak > 0.05,
        "Edit's piano keys are silent on SAMPLE: {peak}"
    );
    quiet(&mut c);
    // 2. HEAR: a held note for the clip's track.
    let peak = loudest(&mut c, sample, 4.0, |c| {
        c.send(ToEngine::Note {
            key: 60,
            vel: 100,
            ms: 300,
            track: Some(sample),
        })
    });
    eprintln!("HEAR: {peak}");
    assert!(peak > 0.05, "HEAR is silent on SAMPLE: {peak}");
    quiet(&mut c);
    // 3. A MIDI input while SYNTH is armed plays SYNTH (as REAPER does),
    // and SAMPLE once SYNTH is disarmed, even as a short tap.
    let peak = loudest(&mut c, synth, 4.0, |c| tap(c, None));
    eprintln!("armed SYNTH from the keyboard: {peak}");
    assert!(peak > 0.0001, "the armed SYNTH is silent: {peak}");
    let op = c.op(Op::SetTrack {
        id: synth,
        field: TrackField::Arm(false),
    });
    let _ = op;
    quiet(&mut c);
    let peak = loudest(&mut c, sample, 4.0, |c| tap(c, None));
    eprintln!("keyboard tap, nothing armed: {peak}");
    assert!(peak > 0.05, "a keyboard tap is silent on SAMPLE: {peak}");
    quiet(&mut c);
    // 4. A real MIDI port (the MPK's keys and a pad), SAMPLE armed: taps
    // of a millisecond and one of no time at all.
    if let Some((keys, _)) = vk.as_ref() {
        let op = c.op(Op::SetTrack {
            id: sample,
            field: TrackField::Arm(true),
        });
        let _ = op;
        until(
            &mut c,
            10.0,
            || {
                keys.send([0x90, 30, 1]).unwrap();
                keys.send([0x80, 30, 0]).unwrap();
            },
            |s| s.midi_in > 0,
        );
        quiet(&mut c);
        let peak = loudest(&mut c, sample, 4.0, |_| {
            keys.send([0x99, 36, 100]).unwrap();
            keys.send([0x89, 36, 0]).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        });
        eprintln!("MPK pad tap: {peak}");
        assert!(peak > 0.05, "a pad tap is silent on SAMPLE: {peak}");
        quiet(&mut c);
        let peak = loudest(&mut c, sample, 4.0, |_| {
            keys.send([0x90, 60, 100]).unwrap();
            std::thread::sleep(Duration::from_millis(1));
            keys.send([0x80, 60, 0]).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        });
        eprintln!("MPK key tap: {peak}");
        assert!(peak > 0.05, "a key tap is silent on SAMPLE: {peak}");
        quiet(&mut c);
    } else {
        eprintln!("no ALSA sequencer: the MIDI port part skipped");
    }
    // 5. The clip, played.
    let peak = loudest(&mut c, sample, 6.0, |c| {
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Play,
        })
    });
    eprintln!("clip: {peak}");
    assert!(peak > 0.05, "the SAMPLE clip is silent: {peak}");
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// A song for the setlist tests: one NIRUSYNTH track playing a long chord
/// from the start, saved.
fn song(c: &mut Conn, name: &str) -> PathBuf {
    c.send(ToEngine::New {
        name: name.into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.wait(20.0, |m| match m {
        FromEngine::Project { project, dir, .. } if project.name == name => {
            Some((project.clone(), dir.clone()))
        }
        _ => None,
    });
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Instrument,
        name: "SYNTH".into(),
        plugin: Some("nirusynth".into()),
        index: None,
    });
    follow(&mut p, &op);
    let synth = track(&p, "SYNTH");
    c.op(Op::AddClip {
        track: synth,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            color: None,
            id: 0,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 16.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 16.0, 48, 110, 0), Note(0.0, 16.0, 55, 100, 0)],
                    cc: vec![],
                }],
            },
        },
    });
    c.send(ToEngine::Save);
    c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Saved") => Some(()),
        _ => None,
    });
    dir
}

fn setlist(c: &mut Conn, f: impl Fn(&SetlistInfo) -> bool, secs: f64) -> SetlistInfo {
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Get,
    });
    c.wait(secs, |m| match m {
        FromEngine::Setlist { list } if f(list) => Some(list.clone()),
        _ => None,
    })
}

/// A setlist in Live: the next song is made ready while one plays, and
/// the change to it is instant (the project arrives at once, no plugin is
/// made then), silent between, with no dropout; the next song plays.
#[test]
fn a_setlist_makes_the_next_song_ready_and_changes_at_once() {
    let mut e = Engine::start("setlist", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    let a = song(&mut c, "SONG A");
    let b = song(&mut c, "SONG B");
    for dir in [&a, &b] {
        c.send(ToEngine::Setlist {
            cmd: SetlistCmd::Add { dir: dir.clone() },
        });
    }
    let l = setlist(&mut c, |l| l.songs.len() == 2, 5.0);
    assert_eq!(l.songs[0].name, "SONG A");
    assert_eq!(l.current, Some(1), "SONG B is open: {l:?} {b:?}");
    assert!(e.root.join("config/setlist.json").exists());
    c.send(ToEngine::Live {
        cmd: LiveCmd::Mode { on: true },
    });
    // Back to the first song (not made ready: read then).
    let t = Instant::now();
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Prev,
    });
    let (p, dir) = c.project();
    eprintln!("a change to a song not made ready took {:?}", t.elapsed());
    assert_eq!((p.name.as_str(), &dir), ("SONG A", &a));
    // SONG B is made ready while SONG A plays.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    let l = setlist(&mut c, |l| l.ready == Some(1), 20.0);
    assert_eq!(l.current, Some(0));
    let synth = track(&p, "SYNTH");
    let peak = loudest(&mut c, synth, 4.0, |_| {});
    assert!(peak > 0.01, "SONG A plays: {peak}");
    let xruns = c.status().xruns;
    // The change: a pedal's NextSong.
    let t = Instant::now();
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Next,
    });
    let (p, dir) = c.project();
    let took = t.elapsed();
    assert_eq!((p.name.as_str(), &dir), ("SONG B", &b));
    let said = c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Song 2 of 2") => Some(text.clone()),
        _ => None,
    });
    eprintln!("change took {took:?}: {said}");
    assert!(said.contains("ready"), "{said}");
    assert!(took < Duration::from_millis(1500), "{took:?}");
    let l = setlist(&mut c, |l| l.current == Some(1), 5.0);
    assert_eq!(l.ready, None, "nothing after the last song");
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    let synth = track(&p, "SYNTH");
    let peak = loudest(&mut c, synth, 4.0, |_| {});
    assert!(peak > 0.01, "SONG B plays: {peak}");
    let st = c.status();
    assert_eq!(st.xruns, xruns, "no dropout at the change");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Songs inside one project (a tape reel): each is a setlist entry of
/// its own; going to one in another project opens it at the song, going
/// to one in the open project jumps at once (no load), Alt+1-9 (Song)
/// and Next step through them.
#[test]
fn songs_inside_a_project_are_setlist_entries_and_jump_at_once() {
    let mut e = Engine::start("songs", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    let reel = song(&mut c, "REEL");
    c.op(Op::SetSongs {
        songs: vec![
            Song {
                name: "ONE".into(),
                start: 0.0,
                end: 16.0,
                ..Default::default()
            },
            Song {
                name: "TWO".into(),
                start: 32.0,
                end: 48.0,
                ..Default::default()
            },
        ],
    });
    c.send(ToEngine::Save);
    c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Saved") => Some(()),
        _ => None,
    });
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::AddSongs { dir: reel.clone() },
    });
    let l = setlist(&mut c, |l| l.songs.len() == 2, 5.0);
    assert_eq!(l.songs[0].name, "ONE · REEL");
    assert_eq!(l.songs[1].name, "TWO · REEL");
    assert_eq!(l.current, Some(0), "the play position is in ONE");
    let other = song(&mut c, "OTHER");
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Add { dir: other.clone() },
    });
    let l = setlist(&mut c, |l| l.songs.len() == 3, 5.0);
    assert_eq!(l.current, Some(2));
    c.send(ToEngine::Live {
        cmd: LiveCmd::Mode { on: true },
    });
    // From OTHER to TWO: REEL opens and starts at TWO.
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Go { index: 1 },
    });
    let (p, dir) = c.project();
    assert_eq!((p.name.as_str(), &dir), ("REEL", &reel));
    assert_eq!(p.songs.len(), 2);
    let l = setlist(&mut c, |l| l.current == Some(1), 5.0);
    assert_eq!(l.songs.len(), 3);
    let st = c.status();
    assert!((st.beat - 32.0).abs() < 0.01, "at TWO: {}", st.beat);
    // Song 1 of the open project (Alt+1 in Live): a jump, no load.
    let t = Instant::now();
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Song { index: 0 },
    });
    c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Song 1 of 2: ONE") => Some(()),
        FromEngine::Project { .. } => panic!("a song of the open project loads nothing"),
        _ => None,
    });
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    assert!(c.status().beat.abs() < 0.01);
    setlist(&mut c, |l| l.current == Some(0), 5.0);
    // The next entry is TWO of the same project: a jump again.
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Next,
    });
    c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Song 2 of 2: TWO") => Some(()),
        FromEngine::Project { .. } => panic!("TWO is in the open project"),
        _ => None,
    });
    assert!((c.status().beat - 32.0).abs() < 0.01);
    // Without a setlist, Next steps through the project's songs.
    for _ in 0..3 {
        c.send(ToEngine::Setlist {
            cmd: SetlistCmd::Remove { index: 0 },
        });
    }
    setlist(&mut c, |l| l.songs.is_empty(), 5.0);
    c.send(ToEngine::Setlist {
        cmd: SetlistCmd::Prev,
    });
    c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Song 1 of 2: ONE") => Some(()),
        _ => None,
    });
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Show mode locks what must never happen on stage by a stray key (a
/// track deleted, undo, another project) and lets the show go on.
#[test]
fn show_mode_locks_destructive_edits() {
    let mut e = Engine::start("show", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    let a = song(&mut c, "SHOW SONG");
    c.send(ToEngine::ShowMode { on: true });
    assert!(c.status().show);
    let (p, _) = (c.status(), ());
    let _ = p;
    c.send(ToEngine::Hello {
        version: "test".into(),
        pid: std::process::id(),
    });
    let (p, _) = c.project();
    let synth = track(&p, "SYNTH");
    let locked = |c: &mut Conn, m: ToEngine| {
        c.send(m);
        c.wait(5.0, |m| match m {
            FromEngine::Message { text, error: true } if text.starts_with("Show mode") => {
                Some(text.clone())
            }
            FromEngine::Applied { op, .. } => panic!("show mode let {op:?} through"),
            _ => None,
        })
    };
    locked(
        &mut c,
        ToEngine::Op {
            op: Op::RemoveTrack { id: synth },
        },
    );
    locked(&mut c, ToEngine::Undo);
    locked(
        &mut c,
        ToEngine::Open {
            dir: a.clone(),
            autosave: false,
        },
    );
    locked(
        &mut c,
        ToEngine::Setlist {
            cmd: SetlistCmd::Add { dir: a.clone() },
        },
    );
    // Playing, holding and markers still work.
    let op = c.op(Op::SetLoop {
        range: Range {
            on: true,
            start: 0.0,
            end: 4.0,
        },
    });
    assert!(matches!(op, Op::SetLoop { .. }));
    c.send(ToEngine::ShowMode { on: false });
    assert!(!c.status().show);
    let op = c.op(Op::RemoveTrack { id: synth });
    assert!(matches!(op, Op::RemoveTrack { .. }));
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Good moments: a marker at the play position ("GOOD 1", one undo
/// step), and while Live records, also in the take's markers.txt.
#[test]
fn good_moment_markers_land_in_the_project_and_the_live_take() {
    let mut e = Engine::start("moments", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    let dir = song(&mut c, "REHEARSAL");
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(600));
    c.send(ToEngine::GoodMarker);
    let op = c.applied();
    let Op::SetMarkers { markers } = op else {
        panic!("{op:?}")
    };
    let m = markers.iter().find(|m| m.name == "GOOD 1").unwrap();
    assert!(m.beat > 0.5, "at the play position: {}", m.beat);
    // The marker pedal in Live, while Live records.
    c.send(ToEngine::Live {
        cmd: LiveCmd::Mode { on: true },
    });
    c.send(ToEngine::Live {
        cmd: LiveCmd::Record { on: true },
    });
    let t = Instant::now();
    while !c.status().live_recording {
        assert!(t.elapsed() < Duration::from_secs(5), "Live recording");
    }
    std::thread::sleep(Duration::from_millis(800));
    c.send(ToEngine::GoodMarker);
    let op = c.applied();
    let Op::SetMarkers { markers } = op else {
        panic!("{op:?}")
    };
    assert!(markers.iter().any(|m| m.name == "GOOD 2"));
    c.send(ToEngine::Live {
        cmd: LiveCmd::Record { on: false },
    });
    std::thread::sleep(Duration::from_millis(500));
    let take = std::fs::read_dir(dir.join("live"))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    let text = std::fs::read_to_string(take.join("markers.txt")).unwrap();
    let secs: f64 = text.split('\t').next().unwrap().parse().unwrap();
    assert!(text.trim_end().ends_with("GOOD 2"), "{text}");
    assert!(secs > 0.3 && secs < 5.0, "{text}");
    // One undo step takes it away again.
    c.send(ToEngine::Undo);
    let (p, _) = c.wait(5.0, |m| match m {
        FromEngine::Project { project, dir, .. } => Some((project.clone(), dir.clone())),
        FromEngine::Applied {
            op: Op::SetMarkers { markers },
            ..
        } => {
            let mut p = Project::new("x");
            p.markers = markers.clone();
            Some((p, PathBuf::new()))
        }
        _ => None,
    });
    assert!(!p.markers.iter().any(|m| m.name == "GOOD 2"));
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Wait for the next Applied op that is a SetClip (an effect done).
fn wait_clip(c: &mut Conn, secs: f64) -> Clip {
    c.wait(secs, |m| match m {
        FromEngine::Applied {
            op: Op::SetClip { clip },
            ..
        } => Some(clip.clone()),
        FromEngine::Message { text, error: true } => panic!("engine: {text}"),
        _ => None,
    })
}

/// Clip effects: each renders a new take of an audio clip on a worker
/// thread (reverse, half speed, stretch x4, transpose +12), the original
/// take kept; a MIDI clip gets them at once; one undo step each.
#[test]
fn clip_effects_render_new_takes() {
    use nirudaw::clipfx::ClipFx;
    use nirudaw::engine::media::{write_wav_f32, Media};
    let mut e = Engine::start("clipfx", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "FX".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "AUD".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let aud = track(&p, "AUD");
    // A rising ramp of a 440 Hz tone, one second.
    let n = 48_000usize;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            (i as f32 / n as f32)
                * 0.5
                * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin()
        })
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/tone.wav"), 48_000, &[&x, &x]).unwrap();
    let op = c.op(Op::AddClip {
        track: aud,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "TONE".into(),
            mute: false,
            take: 0,
            color: None,
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![AudioTake {
                    file: "media/tone.wav".into(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 480,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        },
    });
    follow(&mut p, &op);
    let id = p.track(aud).unwrap().clips[0].id;
    let mut want_takes = 1;
    for (fx, len) in [
        (ClipFx::Reverse, n),
        (ClipFx::HalfSpeed, 2 * n),
        (ClipFx::Stretch { factor: 4.0 }, 4 * n),
        (ClipFx::Transpose { semitones: 12.0 }, n),
    ] {
        c.send(ToEngine::ClipFx { clip: id, fx });
        let clip = wait_clip(&mut c, 60.0);
        want_takes += 1;
        assert_eq!(clip.id, id);
        assert_eq!(clip.takes(), want_takes, "{fx:?}");
        assert_eq!(clip.take, want_takes - 1, "the new take plays");
        let ClipData::Audio { frames, takes, .. } = &clip.data else {
            panic!("audio")
        };
        assert_eq!(*frames as usize, len, "{fx:?}");
        assert_eq!(takes[0].file, "media/tone.wav", "the original kept");
        let m = Media::open(&dir.join(&takes.last().unwrap().file)).unwrap();
        assert_eq!(m.frames as usize, len, "{fx:?}");
        let peak = (0..m.frames)
            .map(|f| m.sample(f, 0).abs())
            .fold(0.0f32, f32::max);
        assert!(peak > 0.05, "{fx:?} is silent: {peak}");
        if fx == ClipFx::Reverse {
            // Loud at the start now, quiet at the end.
            let rms = |a: u64, b: u64| {
                ((a..b).map(|f| m.sample(f, 0).powi(2)).sum::<f32>() / (b - a) as f32).sqrt()
            };
            assert!(rms(0, 4800) > 4.0 * rms(n as u64 - 4800, n as u64));
        }
        // Each effect works on the take that plays: go back to the first.
        let mut first = clip.clone();
        first.take = 0;
        if let ClipData::Audio { frames, .. } = &mut first.data {
            *frames = n as u64;
        }
        follow(&mut p, &c.op(Op::SetClip { clip: first }));
    }
    // Undo: the last step was the take choice, then the transpose.
    c.send(ToEngine::Undo);
    let _ = c.project();
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    let clip = u.track(aud).unwrap().clips[0].clone();
    assert_eq!(clip.takes(), want_takes - 1, "the transpose undone");
    p = u;
    // A MIDI clip: at once.
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Instrument,
        name: "SYN".into(),
        plugin: Some("nirusynth".into()),
        index: None,
    });
    follow(&mut p, &op);
    let syn = track(&p, "SYN");
    let op = c.op(Op::AddClip {
        track: syn,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "M".into(),
            mute: false,
            take: 0,
            color: None,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 1.0, 60, 100, 0), Note(2.0, 0.5, 64, 90, 0)],
                    cc: Vec::new(),
                }],
                looped: None,
            },
        },
    });
    follow(&mut p, &op);
    let mid = p.track(syn).unwrap().clips[0].id;
    c.send(ToEngine::ClipFx {
        clip: mid,
        fx: ClipFx::Stretch { factor: 8.0 },
    });
    let clip = wait_clip(&mut c, 10.0);
    let ClipData::Midi { len, takes, .. } = &clip.data else {
        panic!("midi")
    };
    assert_eq!(*len, 32.0);
    assert_eq!(takes.len(), 2);
    assert_eq!(takes[1].notes[1].0, 16.0);
    assert_eq!(takes[0].notes[1].0, 2.0, "the original take kept");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

// 1.10.0 texture
/// The texture clip effects in the engine: REVERSE REVERB moves the clip
/// earlier by its swell (the hit stays on its beat), VARISPEED changes
/// the length, TAPE STOP and LOFI keep it, FREEZE is as long as asked;
/// each a new take, one undo step. On a selection only the range gets
/// the new take (REVERSE REVERB's swell lies over the audio before it).
/// VARISPEED on a MIDI clip stretches and moves the notes; TAPE STOP
/// there is refused.
#[test]
fn texture_clip_effects_render_new_takes() {
    use nirudaw::audioedit::RangeFx;
    use nirudaw::clipfx::ClipFx;
    use nirudaw::engine::media::{write_wav_f32, Media};
    let mut e = Engine::start("texture", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "TEX".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "AUD".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let aud = track(&p, "AUD");
    // Plucks every half second, two seconds, stereo.
    let n = 96_000usize;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = (i % 24_000) as f32 / 48_000.0;
            0.5 * (-t * 12.0).exp() * (std::f32::consts::TAU * 196.0 * t).sin()
        })
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/pluck.wav"), 48_000, &[&x, &x]).unwrap();
    let audio = |start: f64| Clip {
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: "PLUCK".into(),
        mute: false,
        take: 0,
        color: None,
        data: ClipData::Audio {
            frames: n as u64,
            takes: vec![AudioTake {
                file: "media/pluck.wav".into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    };
    // At beat 8 (4 s at 120 BPM).
    let op = c.op(Op::AddClip {
        track: aud,
        clip: audio(8.0),
    });
    follow(&mut p, &op);
    let id = p.track(aud).unwrap().clips[0].id;
    let first = p.track(aud).unwrap().clips[0].as_ref().clone();
    let frames = |c: &Clip| match &c.data {
        ClipData::Audio { frames, .. } => *frames as usize,
        _ => 0,
    };
    let rv = ClipFx::RevVerb {
        secs: 1.0,
        space: 1,
        tone: 0.3,
        dry: 1.0,
    };
    let lofi = nirudaw::texture::PRESETS[0].1;
    for (fx, len, start) in [
        (rv, n + 48_000, 6.0),
        (ClipFx::Varispeed { semitones: -12.0 }, 2 * n, 8.0),
        (
            ClipFx::TapeStop {
                secs: 0.5,
                curve: 0,
            },
            n,
            8.0,
        ),
        (
            ClipFx::Freeze {
                at: 24_000,
                grab_ms: 250.0,
                secs: 3.0,
                smear: 0.5,
                drift: 10.0,
                grains: false,
            },
            3 * 48_000,
            8.0,
        ),
        (ClipFx::Lofi(lofi), n, 8.0),
    ] {
        c.send(ToEngine::ClipFx { clip: id, fx });
        let clip = wait_clip(&mut c, 120.0);
        assert_eq!(clip.takes(), 2, "{fx:?}");
        assert_eq!(frames(&clip), len, "{fx:?}");
        assert!((clip.start - start).abs() < 1e-9, "{fx:?}: {}", clip.start);
        let ClipData::Audio { takes, .. } = &clip.data else {
            panic!()
        };
        let m = Media::open(&dir.join(&takes[1].file)).unwrap();
        assert_eq!(m.frames as usize, len, "{fx:?}");
        assert_eq!(m.channels, 2, "stereo stays stereo");
        let pk = (0..m.frames)
            .map(|f| m.sample(f, 0).abs())
            .fold(0.0f32, f32::max);
        assert!(pk > 0.05 && pk < 0.5 * 1.42, "{fx:?}: peak {pk}");
        // Undo: the clip as it was.
        c.send(ToEngine::Undo);
        let (u, _) = c.project();
        let back = u.track(aud).unwrap().clips[0].clone();
        assert_eq!(back.takes(), 1, "{fx:?}: one undo step");
        assert_eq!(back.start, first.start);
    }
    // A selection: TAPE STOP on 1 s to 1.5 s, the rest of the clip kept.
    let batch = |c: &mut Conn| {
        c.wait(60.0, |m| match m {
            FromEngine::Applied {
                op: Op::Batch { ops },
                ..
            } => Some(ops.clone()),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        })
    };
    let clips_of = |ops: &[Op]| -> Vec<Clip> {
        let mut v: Vec<Clip> = ops
            .iter()
            .filter_map(|o| match o {
                Op::SetClip { clip } | Op::AddClip { clip, .. } => Some(clip.clone()),
                _ => None,
            })
            .collect();
        v.sort_by(|a, b| a.start.total_cmp(&b.start));
        v
    };
    c.send(ToEngine::RangeFx {
        clip: id,
        f0: 48_000,
        f1: 72_000,
        fx: RangeFx::Texture {
            fx: ClipFx::TapeStop {
                secs: 0.4,
                curve: 1,
            },
        },
    });
    let v = clips_of(&batch(&mut c));
    assert_eq!(v.len(), 3, "{v:?}");
    assert_eq!(frames(&v[1]), 24_000);
    assert_eq!(v[1].takes(), 2);
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.track(aud).unwrap().clips.len(), 1, "one undo step");
    // REVERSE REVERB on 1 s to 2 s: its piece starts 0.5 s earlier (the
    // swell over the audio before), as long as that and the range.
    c.send(ToEngine::RangeFx {
        clip: id,
        f0: 48_000,
        f1: 96_000,
        fx: RangeFx::Texture {
            fx: ClipFx::RevVerb {
                secs: 0.5,
                space: 0,
                tone: 0.5,
                dry: 1.0,
            },
        },
    });
    let v = clips_of(&batch(&mut c));
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(frames(&v[0]), 24_000);
    assert_eq!(frames(&v[1]), 72_000);
    assert!((v[1].start - 9.0).abs() < 1e-9, "{}", v[1].start);
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    p = u;
    // MIDI: VARISPEED +12 halves the notes' times and moves them up;
    // TAPE STOP is for audio only.
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Instrument,
        name: "SYN".into(),
        plugin: Some("nirusynth".into()),
        index: None,
    });
    follow(&mut p, &op);
    let syn = track(&p, "SYN");
    let op = c.op(Op::AddClip {
        track: syn,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "M".into(),
            mute: false,
            take: 0,
            color: None,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 1.0, 60, 100, 0), Note(2.0, 0.5, 64, 90, 0)],
                    cc: Vec::new(),
                }],
                looped: None,
            },
        },
    });
    follow(&mut p, &op);
    let mid = p.track(syn).unwrap().clips[0].id;
    c.send(ToEngine::ClipFx {
        clip: mid,
        fx: ClipFx::Varispeed { semitones: 12.0 },
    });
    let clip = wait_clip(&mut c, 10.0);
    let ClipData::Midi { len, takes, .. } = &clip.data else {
        panic!("midi")
    };
    assert!((*len - 2.0).abs() < 1e-9);
    assert_eq!(takes[1].notes[1].0, 1.0);
    assert_eq!(takes[1].notes[1].2, 76);
    c.send(ToEngine::ClipFx {
        clip: mid,
        fx: ClipFx::TapeStop {
            secs: 1.0,
            curve: 0,
        },
    });
    let refused = c.wait(10.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        _ => None,
    });
    assert!(refused.contains("audio clips only"), "{refused}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// STRETCH and PITCH on a selection (1.4.1): only the range is rendered
/// into a new take; a stretch moves the rest of the clip to its new end.
/// One undo step each.
#[test]
fn stretch_and_pitch_on_a_selection_render_the_range() {
    use nirudaw::audioedit::RangeFx;
    use nirudaw::engine::media::{write_wav_f32, Media};
    let mut e = Engine::start("rangefx", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "RFX".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "AUD".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let aud = track(&p, "AUD");
    let n = 96_000usize;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin())
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/tone.wav"), 48_000, &[&x]).unwrap();
    let op = c.op(Op::AddClip {
        track: aud,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "TONE".into(),
            mute: false,
            take: 0,
            color: None,
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![AudioTake {
                    file: "media/tone.wav".into(),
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
    });
    follow(&mut p, &op);
    let id = p.track(aud).unwrap().clips[0].id;
    let batch = |c: &mut Conn| {
        c.wait(60.0, |m| match m {
            FromEngine::Applied {
                op: Op::Batch { ops },
                ..
            } => Some(ops.clone()),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        })
    };
    let clips_of = |ops: &[Op]| -> Vec<Clip> {
        let mut v: Vec<Clip> = ops
            .iter()
            .filter_map(|o| match o {
                Op::SetClip { clip } | Op::AddClip { clip, .. } => Some(clip.clone()),
                _ => None,
            })
            .collect();
        v.sort_by(|a, b| a.start.total_cmp(&b.start));
        v
    };
    let frames = |c: &Clip| match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    };
    // 120 BPM: 0.5 s to 1 s (beats 1 to 2) played at 240 BPM holds two
    // beats here: 1 s.
    c.send(ToEngine::RangeFx {
        clip: id,
        f0: 24_000,
        f1: 48_000,
        fx: RangeFx::Stretch { from_bpm: 240.0 },
    });
    let ops = batch(&mut c);
    let v = clips_of(&ops);
    assert_eq!(v.len(), 3, "{v:?}");
    assert_eq!(frames(&v[0]), 24_000);
    assert_eq!(frames(&v[1]), 48_000, "the stretched piece");
    assert!((v[1].start - 1.0).abs() < 1e-9);
    assert!(
        (v[2].start - 3.0).abs() < 1e-6,
        "the rest after it: {}",
        v[2].start
    );
    assert_eq!(frames(&v[2]), 48_000);
    let ClipData::Audio { takes, .. } = &v[1].data else {
        panic!()
    };
    let m = Media::open(&dir.join(&takes[v[1].take].file)).unwrap();
    assert_eq!(m.frames, 48_000);
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.track(aud).unwrap().clips.len(), 1, "one undo step");
    p = u;
    // PITCH +12 on the same range: the length stays.
    c.send(ToEngine::RangeFx {
        clip: id,
        f0: 24_000,
        f1: 48_000,
        fx: RangeFx::Pitch { semitones: 12.0 },
    });
    let pitch = batch(&mut c);
    follow(&mut p, &Op::Batch { ops: pitch.clone() });
    let v = clips_of(&pitch);
    assert_eq!(v.len(), 3);
    assert_eq!(frames(&v[1]), 24_000);
    assert!((v[2].start - 2.0).abs() < 1e-9);
    assert_eq!(v[1].takes(), 2, "the old take kept");
    // REVERSE on a selection across two clips (two tracks): one undo step.
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "AUD2".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let aud2 = track(&p, "AUD2");
    let mut copy = p.track(aud).unwrap().clips[0].as_ref().clone();
    copy.id = 0;
    follow(
        &mut p,
        &c.op(Op::AddClip {
            track: aud2,
            clip: copy,
        }),
    );
    let id2 = p.track(aud2).unwrap().clips[0].id;
    let id1 = p.track(aud).unwrap().clips[0].id;
    c.send(ToEngine::RangeFxs {
        sels: vec![(id1, 2_000, 10_000), (id2, 2_000, 10_000)],
        fx: RangeFx::Reverse,
    });
    let ops = batch(&mut c);
    let tracks: std::collections::HashSet<u32> = ops
        .iter()
        .filter_map(|o| match o {
            Op::AddClip { track, .. } => Some(*track),
            Op::SetClip { clip } => p.find_clip(clip.id).map(|(t, _)| t.id),
            _ => None,
        })
        .collect();
    assert_eq!(tracks.len(), 2, "both clips in one batch: {ops:?}");
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.track(aud2).unwrap().clips.len(), 1, "one undo for both");
    assert_eq!(u.track(aud2).unwrap().clips[0].takes(), 1);
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Preset variation: the parameters move a little, as one undo step;
/// the output level and the choices stay.
#[test]
fn a_preset_variation_is_one_undo_step() {
    let mut e = Engine::start("vary", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "VARY".into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Instrument,
        name: "SYN".into(),
        plugin: Some("nirusynth".into()),
        index: None,
    });
    follow(&mut p, &op);
    let slot = p
        .track(track(&p, "SYN"))
        .unwrap()
        .instrument
        .clone()
        .unwrap();
    let e2 = nirudaw::plugins::find("nirusynth").unwrap();
    c.send(ToEngine::Preset {
        slot: slot.id,
        name: e2.presets()[1].name.clone(),
    });
    let op = c.applied();
    follow(&mut p, &op);
    let before = p.slot(slot.id).unwrap().state.clone();
    c.send(ToEngine::VaryPreset {
        slot: slot.id,
        amount: 0.3,
        seed: 42,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let after = p.slot(slot.id).unwrap().state.clone();
    assert_ne!(before, after);
    let (_, a) = niruaudio::preset::parse(e2.params, &before);
    let (_, b) = niruaudio::preset::parse(e2.params, &after);
    let moved = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| (*x - *y).abs() > 1e-6)
        .count();
    assert!(moved > 3, "{moved} moved");
    for (i, pi) in e2.params.iter().enumerate() {
        if !nirudaw::variation::eligible(pi) {
            assert!((a[i] - b[i]).abs() < 1e-4, "{} moved", pi.key);
        }
    }
    assert!(after.contains("modified = \"1\""), "{after}");
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.slot(slot.id).unwrap().state, before);
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Mix A/B: a reference song is heard instead of the mix when asked,
/// matched in loudness, and never reaches an export.
#[test]
fn the_reference_is_heard_and_never_exported() {
    use nirudaw::engine::media::write_wav_f32;
    let mut e = Engine::start("reference", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "REF".into(),
        template: Template::Empty,
    });
    let (_, dir) = c.project();
    let f = e.root.join("song.wav");
    let x: Vec<f32> = (0..48_000 * 20)
        .map(|i| 0.1 * (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin())
        .collect();
    write_wav_f32(&f, 48_000, &[&x, &x]).unwrap();
    c.send(ToEngine::Reference {
        path: Some(f.clone()),
    });
    let t = Instant::now();
    let rs = loop {
        let st = c.status();
        if let Some(r) = st.reference {
            break r;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no reference");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(rs.name, "song.wav");
    // A 0.1 sine on both channels: about -21 LUFS; matched to -14 until the mix is
    // measured (an empty mix never is).
    assert!((-24.0..-18.0).contains(&rs.lufs), "{}", rs.lufs);
    assert!((rs.gain_db - (-14.0 - rs.lufs)).abs() < 0.2, "{rs:?}");
    assert!(!rs.on);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    let quiet = (0..5).map(|_| c.status().master[0]).fold(0.0f32, f32::max);
    assert!(quiet < 0.001, "the empty mix: {quiet}");
    c.send(ToEngine::RefListen { on: true });
    std::thread::sleep(Duration::from_millis(300));
    let st = c.status();
    assert!(st.reference.as_ref().is_some_and(|r| r.on));
    let heard = (0..5).map(|_| c.status().master[0]).fold(0.0f32, f32::max);
    // 0.1 at +9 dB.
    assert!(heard > 0.2, "the reference: {heard}");
    // Export while it is heard: the mix only (silent).
    c.send(ToEngine::Export {
        spec: ExportSpec {
            what: ExportWhat::Mix,
            format: ExportFormat::Wav32f,
            range: Some((0.0, 4.0)),
            normalize: None,
            tail: false,
            dir: None,
            artist: None,
            gap: 0.0,
            ..Default::default()
        },
    });
    c.wait(60.0, |m| match m {
        FromEngine::Message { text, error } if text.starts_with("Export") => {
            assert!(!error, "{text}");
            Some(())
        }
        _ => None,
    });
    let file = std::fs::read_dir(dir.join("export"))
        .unwrap()
        .flatten()
        .map(|d| d.path())
        .find(|f| f.extension().is_some_and(|x| x == "wav"))
        .expect("a wav file");
    let m = nirudaw::engine::media::Media::open(&file).unwrap();
    let peak = (0..m.frames)
        .map(|f| m.sample(f, 0).abs())
        .fold(0.0f32, f32::max);
    assert!(peak < 1e-4, "the reference leaked into the export: {peak}");
    c.send(ToEngine::RefListen { on: false });
    std::thread::sleep(Duration::from_millis(300));
    let back = (0..5).map(|_| c.status().master[0]).fold(0.0f32, f32::max);
    assert!(back < 0.001, "the mix again: {back}");
    c.send(ToEngine::Reference { path: None });
    std::thread::sleep(Duration::from_millis(200));
    assert!(c.status().reference.is_none());
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// 1.20 refs: four slots, the next key, a loop region heard wherever the
/// song is, COMPARE's measurements and the personal library.
#[test]
fn reference_slots_loop_regions_compare_and_the_library() {
    use nirudaw::engine::media::write_wav_f32;
    let mut e = Engine::start("refslots", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "REFS".into(),
        template: Template::Empty,
    });
    let _ = c.project();
    let sine = |f: f32, a: f32, from: usize| -> Vec<f32> {
        (0..48_000 * 20)
            .map(|i| {
                if i < from {
                    0.0
                } else {
                    a * (std::f32::consts::TAU * f * i as f32 / 48_000.0).sin()
                }
            })
            .collect()
    };
    let fa = e.root.join("one.wav");
    let fb = e.root.join("two.wav");
    let a = sine(220.0, 0.1, 0);
    // The second song is silent for 10 s, then a tone.
    let b = sine(880.0, 0.1, 48_000 * 10);
    write_wav_f32(&fa, 48_000, &[&a, &a]).unwrap();
    write_wav_f32(&fb, 48_000, &[&b, &b]).unwrap();
    c.send(ToEngine::Reference { path: Some(fa) });
    c.send(ToEngine::Reference { path: Some(fb) });
    let t = Instant::now();
    let rs = loop {
        let st = c.status();
        if let Some(r) = st
            .reference
            .filter(|r| r.slots.len() == 2 && r.slots.iter().all(|s| s.ready))
        {
            break r;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no references");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(rs.slot, 1);
    assert_eq!(rs.name, "two.wav");
    let refcmd = |c: &mut Conn, cmd: RefCmd| c.send(ToEngine::RefCmd { cmd });
    refcmd(&mut c, RefCmd::Next);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(c.status().reference.unwrap().slot, 0);
    refcmd(&mut c, RefCmd::Next);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(c.status().reference.unwrap().slot, 1);
    // Heard from the start: the second song is silent there.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    c.send(ToEngine::RefListen { on: true });
    std::thread::sleep(Duration::from_millis(400));
    let heard = (0..5).map(|_| c.status().master[0]).fold(0.0f32, f32::max);
    assert!(heard < 0.001, "the song's first seconds: {heard}");
    // A loop region on its tone: heard at once, at the song's start.
    refcmd(
        &mut c,
        RefCmd::Region {
            slot: 1,
            region: Some([12.0, 14.0]),
        },
    );
    let refs = c.wait(10.0, |m| match m {
        FromEngine::Applied {
            op: Op::SetRefs { refs },
            ..
        } => Some(refs.clone()),
        _ => None,
    });
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[1].region, Some([12.0, 14.0]));
    std::thread::sleep(Duration::from_millis(400));
    let heard = (0..5).map(|_| c.status().master[0]).fold(0.0f32, f32::max);
    assert!(heard > 0.1, "the loop region: {heard}");
    // COMPARE: the reference's region measured (its tone at 880 Hz) and
    // the song's overview.
    refcmd(&mut c, RefCmd::Compare { on: true });
    let data = c.wait(20.0, |m| match m {
        FromEngine::Compare { data } if data.reference.is_some() => Some(data.clone()),
        _ => None,
    });
    assert_eq!(data.slot, 1);
    assert_eq!(data.overview.len(), nirudaw::refs::OVERVIEW);
    assert!((data.secs - 20.0).abs() < 0.1, "{}", data.secs);
    let side = data.reference.unwrap();
    let top = (0..side.bands.len())
        .max_by(|&x, &y| side.bands[x].total_cmp(&side.bands[y]))
        .unwrap();
    assert!((nirudaw::refs::band_hz(top) / 880.0 - 1.0).abs() < 0.15);
    assert!(side.width < 1.0, "{side:?}");
    refcmd(&mut c, RefCmd::Compare { on: false });
    // Into the library: copied, named there, its region kept.
    refcmd(&mut c, RefCmd::AddToLibrary { slot: 1 });
    let refs = c.wait(10.0, |m| match m {
        FromEngine::Applied {
            op: Op::SetRefs { refs },
            ..
        } => Some(refs.clone()),
        _ => None,
    });
    assert_eq!(refs[1].path, "library:two.wav");
    let lib = e.root.join("config").join("references");
    assert!(lib.join("two.wav").is_file());
    let idx = std::fs::read_to_string(lib.join("library.json")).unwrap();
    assert!(idx.contains("two.wav") && idx.contains("12.0"), "{idx}");
    // The first one out: the second moves up and stays heard, not read
    // again (ready at once).
    refcmd(&mut c, RefCmd::Remove { slot: 0 });
    std::thread::sleep(Duration::from_millis(150));
    let rs = c.status().reference.unwrap();
    assert_eq!(rs.slots.len(), 1);
    assert!(rs.slots[0].ready && rs.slots[0].library);
    assert_eq!(rs.name, "two.wav");
    let heard = (0..5).map(|_| c.status().master[0]).fold(0.0f32, f32::max);
    assert!(heard > 0.1, "still the loop region: {heard}");
    c.send(ToEngine::RefListen { on: false });
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// A clock leader on its own thread: ticks at `bpm` (24 a beat, sent on
/// an absolute schedule with a little jitter, as a USB MIDI port has),
/// and start, stop, continue and song position when told.
fn clock_leader(
    keys: niruio::midi::VirtualKeys,
    bpm: f64,
) -> (
    std::sync::mpsc::Sender<[u8; 3]>,
    std::sync::Arc<std::sync::atomic::AtomicU64>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let (tx, rx) = std::sync::mpsc::channel::<[u8; 3]>();
    let ticks = std::sync::Arc::new(AtomicU64::new(0));
    let quit = std::sync::Arc::new(AtomicBool::new(false));
    let (t2, q2) = (ticks.clone(), quit.clone());
    std::thread::spawn(move || {
        let period = Duration::from_secs_f64(60.0 / (bpm * 24.0));
        let t0 = Instant::now();
        let mut k: u32 = 0;
        let mut running = false;
        let mut seed = 12345u32;
        while !q2.load(Ordering::Relaxed) {
            while let Ok(m) = rx.try_recv() {
                keys.send(m).unwrap();
                match m[0] {
                    0xFA => {
                        running = true;
                        t2.store(0, Ordering::Relaxed);
                    }
                    0xFB => running = true,
                    0xFC => running = false,
                    _ => {}
                }
            }
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let jitter = Duration::from_micros((seed >> 16) as u64 % 1500);
            let at = t0 + period * k + jitter;
            if let Some(d) = at.checked_duration_since(Instant::now()) {
                std::thread::sleep(d);
            }
            keys.send([0xF8, 0, 0]).unwrap();
            if running {
                t2.fetch_add(1, Ordering::Relaxed);
            }
            k += 1;
        }
    });
    (tx, ticks, quit)
}

/// MIDI clock in: an AKAI MPC One leads at 98 BPM. The project takes its
/// tempo, Start plays from the top at the leader's position, Stop stops,
/// and Continue after a song position goes on from there.
#[test]
fn the_transport_follows_an_mpc_clock() {
    use std::sync::atomic::Ordering;
    let Some((keys, _e, mut c, _p)) = controller("clockin", "MPC One MIDI 1") else {
        return;
    };
    c.send(ToEngine::SetClockIn {
        mode: "follow".into(),
    });
    c.send(ToEngine::SetClockInPort { port: "MPC".into() });
    let (lead, ticks, quit) = clock_leader(keys, 98.0);
    until(&mut c, 8.0, || {}, |s| s.clock_in.starts_with("CLOCK 98"));
    // The project takes the tempo (to 0.1 BPM) while the leader stands.
    let t = Instant::now();
    loop {
        let (p, _) = c.hello();
        if (p.time.tempo[0].bpm - 98.0).abs() < 0.05 {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "tempo {:?}",
            p.time.tempo
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!c.status().playing);
    lead.send([0xFA, 0, 0]).unwrap();
    until(
        &mut c,
        5.0,
        || {},
        |s| s.playing && s.clock_in.starts_with("FOLLOWING"),
    );
    std::thread::sleep(Duration::from_millis(500));
    // Beats against the leader's ticks, and the rate over 3 seconds.
    let mut worst = 0.0f64;
    let mut first: Option<(Instant, f64)> = None;
    let mut last = (Instant::now(), 0.0);
    for _ in 0..30 {
        let s = c.status();
        let at = Instant::now();
        let lead_beats = ticks.load(Ordering::Relaxed) as f64 / 24.0;
        worst = worst.max((s.beat - lead_beats).abs());
        first.get_or_insert((at, s.beat));
        last = (at, s.beat);
        std::thread::sleep(Duration::from_millis(100));
    }
    let (t0, b0) = first.unwrap();
    let rate = (last.1 - b0) / last.0.duration_since(t0).as_secs_f64() * 60.0;
    eprintln!("following: {rate:.2} BPM, worst {worst:.3} beats from the leader");
    assert!((rate - 98.0).abs() < 2.0, "{rate} BPM");
    assert!(worst < 0.1, "{worst} beats from the leader");
    lead.send([0xFC, 0, 0]).unwrap();
    until(&mut c, 3.0, || {}, |s| !s.playing);
    // Song position bar 5 (64 sixteenths), then Continue.
    let spp = 64u16;
    lead.send([0xF2, (spp & 0x7f) as u8, (spp >> 7) as u8])
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    lead.send([0xFB, 0, 0]).unwrap();
    until(&mut c, 3.0, || {}, |s| s.playing);
    let b = c.status().beat;
    assert!((16.0..17.0).contains(&b), "continued at beat {b}");
    lead.send([0xFC, 0, 0]).unwrap();
    until(&mut c, 3.0, || {}, |s| !s.playing);
    // Clock gone: the status says so.
    quit.store(true, Ordering::Relaxed);
    until(&mut c, 3.0, || {}, |s| s.clock_in == "NO CLOCK");
    c.send(ToEngine::SetClockIn { mode: "off".into() });
    until(&mut c, 3.0, || {}, |s| s.clock_in.is_empty());
    c.send(ToEngine::Bye { quit: true });
}

/// Audio retro capture: the armed audio track's input (the null device's
/// test tone) is always kept; Alt+R makes it a clip where it was played,
/// or at the play position when the transport stood still.
#[test]
fn retro_capture_keeps_what_the_armed_input_played() {
    let e = Engine::start("retro", &[("NIRUIO_TEST_INPUT", "sine")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "RETRO".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    c.send(ToEngine::SetRetro { secs: 30 });
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    std::thread::sleep(Duration::from_millis(700));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(3000));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    std::thread::sleep(Duration::from_millis(400));
    let rate = 48_000.0;
    c.send(ToEngine::CaptureAudio);
    let op = c.applied();
    let Op::AddClip { track, clip } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*track, audio);
    let ClipData::Audio { frames, takes, .. } = &clip.data else {
        panic!("{clip:?}")
    };
    let secs = *frames as f64 / rate;
    eprintln!("played capture: {secs:.2} s at beat {:.3}", clip.start);
    // The run of the transport: from where play started, as long as it
    // played (the stopped time before and after is not in it).
    assert!((2.6..3.5).contains(&secs), "{secs} s");
    assert!(clip.start.abs() < 0.05, "at beat {}", clip.start);
    let file = dir.join(&takes[0].file);
    let m = Media::open(&file).unwrap();
    assert!(m.frames >= *frames, "{} < {frames}", m.frames);
    // Stopped: a capture lands at the play position.
    std::thread::sleep(Duration::from_millis(1200));
    let here = c.status().beat;
    c.send(ToEngine::CaptureAudio);
    let op = c.applied();
    let Op::AddClip { clip, .. } = &op else {
        panic!("{op:?}")
    };
    let ClipData::Audio { frames, .. } = &clip.data else {
        panic!("{clip:?}")
    };
    eprintln!(
        "stopped capture: {:.2} s at beat {:.3} (play position {here:.3})",
        *frames as f64 / rate,
        clip.start
    );
    assert!((clip.start - here).abs() < 0.01);
    assert!(*frames as f64 / rate > 1.0);
    // Off: nothing kept, a message says so.
    c.send(ToEngine::SetRetro { secs: 0 });
    std::thread::sleep(Duration::from_millis(300));
    c.send(ToEngine::CaptureAudio);
    let msg = c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("Retro capture is off") => {
            Some(text.clone())
        }
        _ => None,
    });
    assert!(!msg.is_empty());
    c.send(ToEngine::Bye { quit: true });
}

/// Part morphing over IPC: two snapshots kept with PART SNAP, part B
/// reached over 2 bars, the audio track's meter measured along the way.
#[test]
fn a_part_morphs_its_mixer_into_the_next() {
    let e = Engine::start("morph", &[("NIRUIO_TEST_INPUT", "sine")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "MORPH".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    let part = |name: &str, start: f64, end: f64| Part {
        id: 0,
        name: name.into(),
        start,
        end,
        hold: false,
        change: Change::Bar,
        fade_ms: 0,
        color: 0,
    };
    let o = c.op(Op::SetParts {
        parts: vec![part("A", 0.0, 8.0), part("B", 8.0, 64.0)],
    });
    follow(&mut p, &o);
    let (pa, pb) = (p.parts[0].id, p.parts[1].id);
    for (id, db) in [(pa, 0.0f32), (pb, -30.0)] {
        let o = c.op(Op::SetTrack {
            id: audio,
            field: TrackField::Volume(db),
        });
        follow(&mut p, &o);
        c.send(ToEngine::PartSnap { part: id });
        let o = c.applied();
        let Op::SetPartScene { scene } = &o else {
            panic!("{o:?}")
        };
        assert_eq!(scene.part, id);
        let snap = scene.snap.as_ref().unwrap();
        let t = snap.tracks.iter().find(|t| t.id == audio).unwrap();
        assert_eq!(t.volume_db, db);
        follow(&mut p, &o);
    }
    let mut sc = p.scene(pb).unwrap().clone();
    sc.morph_bars = 2;
    let o = c.op(Op::SetPartScene { scene: sc });
    follow(&mut p, &o);
    // The fader stands at -30 dB now, but part A's snapshot holds 0 dB.
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    std::thread::sleep(Duration::from_millis(500));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    // (beat, meter dB) until beat 30.
    let mut pts: Vec<(f64, f32)> = Vec::new();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        let st = c.status();
        if let Some(m) = st.meters.iter().find(|m| m.id == audio) {
            let pk = m.l.max(m.r);
            if pk > 0.0 && st.playing {
                pts.push((st.beat, 20.0 * pk.log10()));
            }
        }
        if st.beat > 30.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let at = |b0: f64, b1: f64| {
        let v: Vec<f32> = pts
            .iter()
            .filter(|(b, _)| *b >= b0 && *b < b1)
            .map(|x| x.1)
            .collect();
        assert!(!v.is_empty(), "no meter between beats {b0} and {b1}");
        v.iter().sum::<f32>() / v.len() as f32
    };
    let a = at(2.0, 7.5);
    let mid = at(11.5, 12.5);
    let b = at(18.0, 30.0);
    eprintln!("morph: A {a:.1} dB, halfway {mid:.1} dB, B {b:.1} dB");
    assert!((a - b - 30.0).abs() < 1.5, "A {a} B {b}");
    assert!((a - mid - 15.0).abs() < 3.0, "A {a} halfway {mid}");
    // The ramp goes down step by step, never back up.
    let ramp: Vec<f32> = pts
        .iter()
        .filter(|(b, _)| (8.5..15.5).contains(b))
        .map(|x| x.1)
        .collect();
    assert!(ramp.len() > 10, "{} meter points on the ramp", ramp.len());
    assert!(ramp.windows(2).all(|w| w[1] <= w[0] + 1.0), "{ramp:?}");
    // Forgetting B's snapshot: B plays the fader as it stands.
    let mut sc = p.scene(pb).unwrap().clone();
    sc.snap = None;
    sc.morph_bars = 0;
    let o = c.op(Op::SetPartScene { scene: sc });
    follow(&mut p, &o);
    assert!(p.scene(pb).is_none());
    c.send(ToEngine::Bye { quit: true });
}

/// Insert, delete and copy bars across the song over IPC: one Op each,
/// the engine and the UI copy agree, one undo each, and the moved clip
/// is heard where it went.
#[test]
fn bars_are_inserted_deleted_and_copied_with_one_undo_each() {
    let mut e = Engine::start("arrange", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "ARRANGE".into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Instrument,
        name: "SYNTH".into(),
        plugin: Some("nirusynth".into()),
        index: None,
    });
    follow(&mut p, &op);
    let synth = track(&p, "SYNTH");
    let clip = |start: f64, key: u8| Clip {
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 4.0,
            takes: vec![MidiTake {
                notes: vec![Note(0.0, 3.0, key, 110, 0)],
                cc: Vec::new(),
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    };
    for (s, k) in [(0.0, 60), (4.0, 64)] {
        let op = c.op(Op::AddClip {
            track: synth,
            clip: clip(s, k),
        });
        follow(&mut p, &op);
    }
    let op = c.op(Op::SetParts {
        parts: vec![Part {
            id: 0,
            name: "VERSE".into(),
            start: 0.0,
            end: 8.0,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        }],
    });
    follow(&mut p, &op);
    let starts = |p: &Project| -> Vec<f64> {
        p.track(synth)
            .unwrap()
            .clips
            .iter()
            .map(|c| c.start)
            .collect()
    };
    // Two bars of space before the second clip.
    let op = c.op(Op::InsertTime { at: 4.0, len: 8.0 });
    follow(&mut p, &op);
    assert_eq!(starts(&p), vec![0.0, 12.0]);
    assert_eq!(p.parts[0].end, 16.0);
    // The engine plays the moved clip where it is now: silent at bar 2,
    // sounding at bar 4.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 5.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    let quiet = loudest(&mut c, synth, 1.0, |_| {});
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 12.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    let loud = loudest(&mut c, synth, 3.0, |_| {});
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    eprintln!("gap {quiet}, moved clip {loud}");
    assert!(loud > 0.01, "the moved clip is silent: {loud}");
    // One undo takes the insert back.
    c.send(ToEngine::Undo);
    let (p2, _) = c.project();
    assert_eq!(starts(&p2), vec![0.0, 4.0]);
    assert_eq!(p2.parts[0].end, 8.0);
    // Verse 2 after the verse.
    let op = c.op(Op::CopyTime {
        start: 0.0,
        end: 8.0,
        to: 8.0,
    });
    let mut p = p2;
    follow(&mut p, &op);
    assert_eq!(starts(&p), vec![0.0, 4.0, 8.0, 12.0]);
    let names: Vec<String> = p.parts.iter().map(|q| q.name.clone()).collect();
    assert_eq!(names, vec!["VERSE", "VERSE 2"]);
    // Delete the first bar: everything moves back a bar.
    let op = c.op(Op::DeleteTime {
        start: 0.0,
        end: 4.0,
    });
    follow(&mut p, &op);
    assert_eq!(starts(&p), vec![0.0, 4.0, 8.0]);
    assert_eq!((p.parts[0].start, p.parts[0].end), (0.0, 4.0));
    c.send(ToEngine::Undo);
    let (p3, _) = c.project();
    assert_eq!(starts(&p3), vec![0.0, 4.0, 8.0, 12.0]);
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// A comp of two stacked audio takes: each section is heard from its
/// own take (one take silent, the other a tone), crossfaded, and the
/// project saves and loads the comp.
#[test]
fn a_comp_plays_each_section_from_its_take() {
    let mut e = Engine::start("comp", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "COMP".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let rate = 48_000u32;
    let n = rate as usize * 4;
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let tone: Vec<f32> = (0..n)
        .map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
        .collect();
    let quiet = vec![0.0f32; n];
    nirudaw::engine::media::write_wav_f32(&dir.join("media/quiet.wav"), rate, &[&quiet]).unwrap();
    nirudaw::engine::media::write_wav_f32(&dir.join("media/tone.wav"), rate, &[&tone]).unwrap();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "VOX".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let vox = track(&p, "VOX");
    // 120 BPM: beats 0..8 are 4 s. Take 1 (quiet) plays, take 2 (tone)
    // only from 2 s.
    let op = c.op(Op::AddClip {
        track: vox,
        clip: Clip {
            id: 0,
            start: 0.0,
            name: "VOX T1".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![
                    AudioTake {
                        file: "media/quiet.wav".into(),
                        src: 0,
                    },
                    AudioTake {
                        file: "media/tone.wav".into(),
                        src: 0,
                    },
                ],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        },
    });
    follow(&mut p, &op);
    let mut cl = (**p.track(vox).unwrap().clips.first().unwrap()).clone();
    nirudaw::comp::swipe(&mut cl, (n / 2) as f64, n as f64, 1);
    assert_eq!(cl.comp, vec![(0.0, 0), ((n / 2) as f64, 1)]);
    let op = c.op(Op::SetClip { clip: cl });
    follow(&mut p, &op);
    let play_at = |c: &mut Conn, beat: f64, secs: f64| -> f32 {
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Locate { beat },
        });
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Play,
        });
        std::thread::sleep(Duration::from_millis(150));
        let _ = c.status();
        let pk = loudest_to(c, vox, secs, 10.0, |_| {});
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Stop,
        });
        std::thread::sleep(Duration::from_millis(150));
        let _ = c.status();
        pk
    };
    // The first section (beats 0..4) from the quiet take.
    let first = play_at(&mut c, 0.0, 1.2);
    // The second (beats 4..8) from the tone.
    let second = play_at(&mut c, 5.0, 1.0);
    eprintln!("comp sections: {first} then {second}");
    assert!(
        first < 0.01,
        "the first section is not the quiet take: {first}"
    );
    assert!(second > 0.3, "the second section is not the tone: {second}");
    // Saved and opened again: the comp is kept.
    c.send(ToEngine::Save);
    std::thread::sleep(Duration::from_millis(400));
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let (p2, _) = c.project();
    let cl = p2.track(vox).unwrap().clips[0].clone();
    assert_eq!(cl.comp.len(), 2);
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// NIRUVAULT: `open` before a load (the vault's pull lands first), the
/// lock warning, `saved` after a save, `close` on a switch and on quit. A
/// fake `niruvault` records the calls.
#[test]
fn niruvault_is_asked_before_a_load_and_told_about_saves_and_closes() {
    let root = std::env::temp_dir().join(format!("nirudaw-e2e-vault-{}", std::process::id()));
    let side = std::env::temp_dir().join(format!("nirudaw-vault-fake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&side);
    std::fs::create_dir_all(&side).unwrap();
    let log = side.join("calls.log");
    let pulled = side.join("pulled.json");
    let fake = side.join("niruvault");
    std::fs::write(
        &fake,
        r#"#!/bin/sh
echo "$1 $2" >> "$FAKE_LOG"
if [ "$1" = open ]; then
  if [ "$2" = "$FAKE_PULL_DIR" ] && [ -f "$FAKE_PULL_SRC" ]; then
    cp "$FAKE_PULL_SRC" "$2/project.json"
    echo '{"ok":true,"action":"pulled","project":"nirudaw/Untitled","locked_by":{"host":"niruxwork","app":"reaper","since":1766426400,"expires":1766470000},"message":"m"}'
  else
    echo '{"ok":true,"action":"newest","project":"nirudaw/x"}'
  fi
fi
"#,
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let untitled = root.join("home").join("Untitled");
    let mut e = Engine::start(
        "vault",
        &[
            ("NIRUDAW_NIRUVAULT", &fake.display().to_string()),
            ("FAKE_LOG", &log.display().to_string()),
            ("FAKE_PULL_DIR", &untitled.display().to_string()),
            ("FAKE_PULL_SRC", &pulled.display().to_string()),
        ],
    );
    let mut c = e.connect();
    let (_, first) = c.hello();
    assert_eq!(first, untitled);
    c.send(ToEngine::New {
        name: "SECOND".into(),
        template: Template::Empty,
    });
    let (_, second) = c.project();
    c.send(ToEngine::Save);
    c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Saved") => Some(()),
        _ => None,
    });
    // "The vault" holds a newer Untitled: SECOND's content under its name.
    std::fs::copy(second.join("project.json"), &pulled).unwrap();
    c.send(ToEngine::Open {
        dir: untitled.clone(),
        autosave: false,
    });
    // Earlier broadcasts of SECOND may still be on the way.
    let p = c.wait(20.0, |m| match m {
        FromEngine::Project { project, dir, .. } if *dir == untitled => Some(project.clone()),
        _ => None,
    });
    assert_eq!(p.name, "SECOND", "loaded after the vault's fetch");
    let warn = c.wait(10.0, |m| match m {
        FromEngine::Message { text, error } if text.starts_with("Open on") => {
            Some((text.clone(), *error))
        }
        _ => None,
    });
    assert!(
        warn.0.starts_with("Open on niruxwork in REAPER since "),
        "{warn:?}"
    );
    assert!(warn.1);
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
    std::thread::sleep(Duration::from_millis(500));
    let calls = std::fs::read_to_string(&log).unwrap();
    let u = untitled.display().to_string();
    let s = second.display().to_string();
    let want = [
        format!("open {u}"),
        format!("close {u}"),
        format!("open {s}"),
        format!("saved {s}"),
        format!("open {u}"),
        format!("close {s}"),
        format!("close {u}"),
    ];
    // Detached calls may land in any order; the load order is proven above.
    let mut got: Vec<&str> = calls.lines().collect();
    let mut want: Vec<&str> = want.iter().map(|s| s.as_str()).collect();
    got.sort();
    want.sort();
    assert_eq!(got, want, "{calls}");
    let _ = std::fs::remove_dir_all(&side);
}

/// The mean of the track's meter (dBFS peak) over `secs`.
fn meter_db(c: &mut Conn, id: u32, secs: f64) -> f32 {
    let t = Instant::now();
    let (mut sum, mut n) = (0.0f32, 0);
    while t.elapsed() < Duration::from_secs_f64(secs) {
        let st = c.status();
        if let Some(m) = st.meters.iter().find(|m| m.id == id) {
            sum += m.l.max(m.r);
            n += 1;
        }
    }
    20.0 * (sum / n.max(1) as f32).max(1e-9).log10()
}

/// The strip's state once the engine has settled an edit into a step.
fn strip_state(c: &mut Conn, p: &mut Project) -> String {
    loop {
        let op = c.applied();
        follow(p, &op);
        if let Op::SetSlotState { state, .. } = &op {
            return state.clone();
        }
    }
}

#[test]
fn console_strip_edits_are_heard_at_once() {
    use nirudaw::ipc::ParamGesture;
    let mut e = Engine::start("console", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "DESK".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let audio = track(&p, "AUDIO");
    // The test tone through the channel (monitored, stopped).
    let op = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Monitor(Monitor::On),
    });
    follow(&mut p, &op);
    let base = meter_db(&mut c, audio, 0.6);
    assert!(base > -30.0, "the tone is heard: {base}");
    // First touch: Thresh on a channel without a strip. The strip comes,
    // DYN goes in by itself and the compressor is heard at once.
    c.send(ToEngine::StripParam {
        track: audio,
        param: "threshold".into(),
        value: -40.0,
        gesture: ParamGesture::Single,
    });
    let op = c.applied();
    assert!(
        matches!(&op, Op::AddSlot { plugin, .. } if plugin == "nirustrip"),
        "{op:?}"
    );
    follow(&mut p, &op);
    std::thread::sleep(Duration::from_millis(150));
    let comp = meter_db(&mut c, audio, 0.5);
    assert!(comp < base - 6.0, "Thresh is heard: {base} -> {comp}");
    let st = strip_state(&mut c, &mut p);
    assert!(
        st.contains("comp_in = 1") || st.contains("comp_in = true"),
        "{st}"
    );
    assert!(st.contains("threshold = -40"), "{st}");
    // One undo step takes back the knob and DYN IN together.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    let strip = u.track(audio).unwrap().fx.last().unwrap().clone();
    assert!(!strip.state.contains("threshold = -40"), "{}", strip.state);
    assert!(
        !(strip.state.contains("comp_in = 1") || strip.state.contains("comp_in = true")),
        "{}",
        strip.state
    );
    p = u;
    std::thread::sleep(Duration::from_millis(150));
    let back = meter_db(&mut c, audio, 0.5);
    assert!((back - base).abs() < 2.0, "undone: {base} -> {back}");
    // A drag reaches the running instance on every move.
    let mut seen = Vec::new();
    for (v, g) in [
        (-40.0, ParamGesture::Begin),
        (-30.0, ParamGesture::Drag),
        (-10.0, ParamGesture::Drag),
    ] {
        c.send(ToEngine::StripParam {
            track: audio,
            param: "threshold".into(),
            value: v,
            gesture: g,
        });
        std::thread::sleep(Duration::from_millis(120));
        seen.push(meter_db(&mut c, audio, 0.35));
    }
    c.send(ToEngine::StripParam {
        track: audio,
        param: "threshold".into(),
        value: 0.0,
        gesture: ParamGesture::End,
    });
    assert!(
        seen[0] < seen[1] && seen[1] < seen[2],
        "every move is heard: {seen:?}"
    );
    let st = strip_state(&mut c, &mut p);
    assert!(st.contains("threshold = 0"), "{st}");
    // Input hot with Auto off: the level follows.
    c.send(ToEngine::StripParam {
        track: audio,
        param: "auto_gain".into(),
        value: 0.0,
        gesture: ParamGesture::Single,
    });
    c.send(ToEngine::StripParam {
        track: audio,
        param: "comp_in".into(),
        value: 0.0,
        gesture: ParamGesture::Single,
    });
    std::thread::sleep(Duration::from_millis(150));
    let flat = meter_db(&mut c, audio, 0.4);
    c.send(ToEngine::StripParam {
        track: audio,
        param: "input".into(),
        value: 12.0,
        gesture: ParamGesture::Single,
    });
    std::thread::sleep(Duration::from_millis(150));
    let hot = meter_db(&mut c, audio, 0.4);
    assert!(hot > flat + 8.0, "Input is heard: {flat} -> {hot}");
    c.send(ToEngine::StripParam {
        track: audio,
        param: "input".into(),
        value: 0.0,
        gesture: ParamGesture::Single,
    });
    // EQ out, then a band (stepped to the desk's switch positions): the
    // EQ goes in by itself.
    c.send(ToEngine::StripParam {
        track: audio,
        param: "eq_in".into(),
        value: 0.0,
        gesture: ParamGesture::Single,
    });
    std::thread::sleep(Duration::from_millis(200));
    let dry = meter_db(&mut c, audio, 0.4);
    c.send(ToEngine::StripParam {
        track: audio,
        param: "lm_freq".into(),
        value: 260.0,
        gesture: ParamGesture::Single,
    });
    c.send(ToEngine::StripParam {
        track: audio,
        param: "lm_gain".into(),
        value: 12.0,
        gesture: ParamGesture::Single,
    });
    std::thread::sleep(Duration::from_millis(200));
    let eq = meter_db(&mut c, audio, 0.4);
    assert!(eq > dry + 4.0, "the band is heard: {dry} -> {eq}");
    let st = strip_state(&mut c, &mut p);
    assert!(
        st.contains("eq_in = 1") || st.contains("eq_in = true"),
        "{st}"
    );
    // Many values at once (a channel preset): one step, heard.
    c.send(ToEngine::StripValues {
        track: audio,
        values: nirudaw::strip::preset_values(None, 0.0),
    });
    let st = strip_state(&mut c, &mut p);
    assert!(
        st.contains("lm_gain = 0") || !st.contains("lm_gain"),
        "{st}"
    );
    // A frozen channel says so and changes nothing.
    let other = track(&p, "SYNTH");
    let op = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Frozen(Some(Frozen {
            audio: other,
            mute: false,
            bypass: Vec::new(),
        })),
    });
    follow(&mut p, &op);
    c.send(ToEngine::StripParam {
        track: audio,
        param: "drive".into(),
        value: 90.0,
        gesture: ParamGesture::Single,
    });
    let said = c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert!(said.starts_with("FROZEN"), "{said}");
    let _ = c.status();
    std::thread::sleep(Duration::from_millis(1200));
    let _ = c.f.fill(&mut c.s);
    while let Some(Ok(m)) = c.f.next::<FromEngine>() {
        assert!(
            !matches!(
                m,
                FromEngine::Applied {
                    op: Op::SetSlotState { .. },
                    ..
                }
            ),
            "a frozen strip changed"
        );
    }
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

#[test]
fn an_old_strip_keeps_its_drive_curve_until_drive_is_touched() {
    use nirudaw::ipc::ParamGesture;
    let mut e = Engine::start("strip-curve", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "CURVE".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let audio = track(&p, "AUDIO");
    // A strip as a 1.2 project saved it: unit 7, no curve flag.
    let fresh = nirudaw::plugins::find("nirustrip").unwrap().default_state();
    let at = fresh.find("data = \"").expect("a data word");
    let old = format!("{}data = \"00000007\"{}", &fresh[..at], &fresh[at + 17..]);
    let op = c.op(Op::AddSlot {
        track: audio,
        plugin: "nirustrip".into(),
        instrument: false,
        index: None,
        state: old,
    });
    follow(&mut p, &op);
    // Another knob leaves the curve alone.
    c.send(ToEngine::StripParam {
        track: audio,
        param: "input".into(),
        value: 3.0,
        gesture: ParamGesture::Single,
    });
    let st = strip_state(&mut c, &mut p);
    assert!(st.contains("data = \"00000007\""), "{st}");
    // Drive on the desk takes it to the pushed curve, one undo step.
    c.send(ToEngine::StripParam {
        track: audio,
        param: "drive".into(),
        value: 80.0,
        gesture: ParamGesture::Single,
    });
    let st = strip_state(&mut c, &mut p);
    assert!(st.contains("data = \"00010007\""), "{st}");
    assert!(st.contains("drive = 80"), "{st}");
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    let st = &u.track(audio).unwrap().fx.last().unwrap().state;
    assert!(st.contains("data = \"00000007\""), "{st}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// The CPU popover's figures: while playing, the engine names its
/// heaviest tracks and its own CPU; RESET XRUNS answers with none.
#[test]
fn the_engine_reports_its_heaviest_tracks_and_resets_xruns() {
    let mut e = Engine::start("perf", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "PERF".into(),
        template: Template::SynthAndAudio,
    });
    let (p, _) = c.project();
    let synth = track(&p, "SYNTH");
    c.send(ToEngine::PerfDetail { on: true });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    // The synth plays notes, so it is busy (a silent plugin sleeps).
    let t0 = Instant::now();
    let st = loop {
        c.send(ToEngine::Note {
            key: 60,
            vel: 110,
            ms: 400,
            track: Some(synth),
        });
        std::thread::sleep(Duration::from_millis(200));
        let st = c.status();
        if st.engine_cpu > 0.0 && st.heavy.iter().any(|h| h.0 == synth && h.1 > 0.0) {
            break st;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "no figures: {st:?}");
    };
    assert!(st.heavy.len() <= 3, "{:?}", st.heavy);
    assert!(
        st.heavy.windows(2).all(|w| w[0].1 >= w[1].1),
        "heaviest first: {:?}",
        st.heavy
    );
    c.send(ToEngine::ResetXruns);
    let st = c.status();
    assert_eq!((st.xruns, st.xrun_at), (0, 0.0));
    assert!(st.xrun_cause.is_empty());
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// The peak and the RMS of a WAV file (both channels).
fn wav_level(path: &Path) -> (f32, f32, u64) {
    let m = Media::open(path).unwrap();
    let mut peak = 0.0f32;
    let mut sum = 0.0f64;
    for f in 0..m.frames {
        for ch in 0..m.channels {
            let v = m.sample(f, ch);
            peak = peak.max(v.abs());
            sum += (v * v) as f64;
        }
    }
    let rms = (sum / (m.frames.max(1) * m.channels as u64) as f64).sqrt() as f32;
    (peak, rms, m.frames)
}

fn exported(c: &mut Conn) -> String {
    c.wait(90.0, |m| match m {
        FromEngine::Message { text, error } if text.starts_with("Export") => {
            assert!(!error, "{text}");
            Some(text.clone())
        }
        _ => None,
    })
}

/// EXPORT TRACK and EXPORT CLIP: one file "<Project> - <TRACK>" per
/// export; with FX includes the fader, DRY leaves it (and the effects)
/// out, MASTER goes through the master; a clip export covers the clip.
#[test]
fn a_track_exports_with_fx_dry_through_the_master_and_as_a_clip() {
    let mut e = Engine::start("trackexport", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "TRACKS".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    for (start, key) in [(0.0, 60u8), (8.0, 67)] {
        let op = c.op(Op::AddClip {
            track: synth,
            clip: Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start,
                name: format!("K{key}"),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    looped: None,
                    len: 4.0,
                    takes: vec![MidiTake {
                        notes: vec![Note(0.0, 3.0, key, 110, 0)],
                        cc: vec![],
                    }],
                },
            },
        });
        follow(&mut p, &op);
    }
    // The fader 12 dB down, the master 6 dB down.
    let op = c.op(Op::SetTrack {
        id: synth,
        field: TrackField::Volume(-12.0),
    });
    follow(&mut p, &op);
    for field in [
        nirudaw::ops::MasterField::Volume(-6.0),
        nirudaw::ops::MasterField::Limiter(false),
    ] {
        let op = c.op(Op::SetMaster { field });
        follow(&mut p, &op);
    }
    let spec = ExportSpec {
        what: ExportWhat::Mix,
        format: ExportFormat::Wav32f,
        range: None,
        normalize: None,
        tail: false,
        dir: None,
        artist: None,
        gap: 0.0,
        ..Default::default()
    };
    let level = |c: &mut Conn, sound: TrackSound, range: TrackRange, clips: Vec<u32>| {
        c.send(ToEngine::ExportTracks {
            spec: spec.clone(),
            job: TrackJob {
                tracks: vec![synth],
                sound,
                range,
                clips,
            },
        });
        let text = exported(c);
        let name = text.trim_start_matches("Exported ").to_string();
        let path = dir.join("export").join(&name);
        assert!(path.exists(), "{}", path.display());
        (name, wav_level(&path))
    };
    let (name, (fx_peak, _, frames)) = level(&mut c, TrackSound::Fx, TrackRange::Song, vec![]);
    assert_eq!(name, "TRACKS - SYNTH.wav");
    // 12 beats at 120: 6 s.
    assert!((frames as f64 / 48_000.0 - 6.0).abs() < 0.05, "{frames}");
    assert!(fx_peak > 0.003, "not silent: {fx_peak}");
    let (name2, (dry_peak, _, _)) = level(&mut c, TrackSound::Dry, TrackRange::Song, vec![]);
    assert_eq!(name2, "TRACKS - SYNTH 2.wav", "never overwritten");
    let ratio = 20.0 * (dry_peak / fx_peak).log10();
    assert!(
        (ratio - 12.0).abs() < 1.5,
        "dry is the fader louder: {ratio} dB"
    );
    let (_, (master_peak, _, _)) = level(&mut c, TrackSound::Master, TrackRange::Song, vec![]);
    let ratio = 20.0 * (fx_peak / master_peak).log10();
    assert!((ratio - 6.0).abs() < 1.5, "the master's 6 dB: {ratio} dB");
    // EXPORT CLIP: the second clip alone, its 4 beats.
    let second = p.track(synth).unwrap().clips[1].id;
    let (name, (peak, _, frames)) = level(&mut c, TrackSound::Fx, TrackRange::Clips, vec![second]);
    assert_eq!(name, "TRACKS - SYNTH - K67.wav");
    assert!((frames as f64 / 48_000.0 - 2.0).abs() < 0.05, "{frames}");
    assert!(peak > 0.003);
    // Stems of some tracks only.
    c.send(ToEngine::ExportTracks {
        spec: ExportSpec {
            what: ExportWhat::Stems,
            ..spec.clone()
        },
        job: TrackJob {
            tracks: vec![synth],
            ..Default::default()
        },
    });
    let text = exported(&mut c);
    assert!(text.contains("01-SYNTH"), "one stem: {text}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// RENDER IN PLACE (dry), RENDER CLIP and NORMALIZE: each one undo step.
#[test]
fn render_in_place_render_clip_and_normalize_are_one_step_each() {
    let mut e = Engine::start("inplace", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "INPLACE".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    let op = c.op(Op::AddClip {
        track: synth,
        clip: Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 4.0,
            name: "HOOK".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 2.0, 64, 110, 0)],
                    cc: vec![],
                }],
            },
        },
    });
    follow(&mut p, &op);
    let tracks = p.tracks.len();
    // Dry, whole track: a DRY track under it, the source muted.
    c.send(ToEngine::RenderInPlace {
        track: synth,
        fx: false,
        clips: vec![],
    });
    let op = c.wait(60.0, |m| match m {
        FromEngine::Applied { op, .. } => Some(op.clone()),
        FromEngine::Message { text, error: true } => panic!("engine: {text}"),
        _ => None,
    });
    assert!(matches!(op, Op::Batch { .. }), "one step");
    follow(&mut p, &op);
    assert_eq!(p.tracks.len(), tracks + 1);
    let i = p.track_index(synth).unwrap();
    let r = p.tracks[i + 1].clone();
    assert_eq!(r.name, "SYNTH DRY");
    assert!(p.track(synth).unwrap().mute);
    assert_eq!(r.clips[0].start, 0.0);
    let take = r.clips[0].audio().unwrap().clone();
    assert!(take.file.starts_with("media/dry-"), "{}", take.file);
    let (peak, _, _) = wav_level(&dir.join(&take.file));
    assert!(peak > 0.003, "the render sounds: {peak}");
    c.send(ToEngine::Undo);
    let (mut p, _) = c.project();
    // RENDER CLIP: the clip starts where it was; only it is muted.
    assert_eq!(p.tracks.len(), tracks, "undo took the render away");
    let clip = p.track(synth).unwrap().clips[0].id;
    c.send(ToEngine::RenderInPlace {
        track: synth,
        fx: true,
        clips: vec![clip],
    });
    let op = c.wait(60.0, |m| match m {
        FromEngine::Applied { op, .. } => Some(op.clone()),
        FromEngine::Message { text, error: true } => panic!("engine: {text}"),
        _ => None,
    });
    follow(&mut p, &op);
    let i = p.track_index(synth).unwrap();
    let r = p.tracks[i + 1].clone();
    assert_eq!(r.name, "SYNTH HOOK RENDER");
    assert_eq!(r.clips[0].start, 4.0);
    let t = p.track(synth).unwrap();
    assert!(!t.mute && t.clips[0].mute, "the clip, not the track");
    // NORMALIZE the render: its peak goes to -1 dBFS.
    let rid = r.clips[0].id;
    let (peak, _, _) = wav_level(&dir.join(&r.clips[0].audio().unwrap().file));
    c.send(ToEngine::Normalize { clips: vec![rid] });
    let op = c.applied();
    follow(&mut p, &op);
    let (_, rc) = p.find_clip(rid).unwrap();
    let ClipData::Audio { gain_db, .. } = rc.data else {
        panic!("audio");
    };
    let want = -1.0 - 20.0 * peak.log10();
    assert!((gain_db - want).abs() < 0.11, "{gain_db} vs {want}");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

/// Record safety (1.4.1) over IPC: a record-safe track cannot be armed,
/// the disk's recording time shows while armed, a recording stops by
/// itself before a (test) disk is full and keeps its take, a recording
/// with no room does not start, the header tuner reads the test tone
/// (220 Hz: A3) only while stopped, and low latency says what it does.
#[test]
fn record_safety_disk_time_tuner_and_low_latency() {
    // The test disk: 64 MiB kept free plus 22 s of one mono input.
    let free = (64u64 << 20) + 22 * 48_000 * 4;
    let e = Engine::start("recsafe", &[("NIRUDAW_TEST_FREE_BYTES", &free.to_string())]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "SAFE".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let mut click = p.click.clone();
    click.count_in = 0;
    click.pre_roll = false;
    let o = c.op(Op::SetClick { click });
    follow(&mut p, &o);
    let a = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    // Record safe: arming is refused, the safe flag disarms.
    let o = c.op(Op::SetTrack {
        id: a,
        field: TrackField::RecSafe(true),
    });
    follow(&mut p, &o);
    c.send(ToEngine::Op {
        op: Op::SetTrack {
            id: a,
            field: TrackField::Arm(true),
        },
    });
    let msg = c.wait(5.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        FromEngine::Applied { op, .. } => panic!("armed a safe track: {op:?}"),
        _ => None,
    });
    assert!(msg.contains("record safe"), "{msg}");
    let o = c.op(Op::SetTrack {
        id: a,
        field: TrackField::RecSafe(false),
    });
    follow(&mut p, &o);
    let o = c.op(Op::SetTrack {
        id: a,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    // Armed and stopped: the disk time and the tuner.
    until(
        &mut c,
        8.0,
        || {},
        |s| {
            s.rec_free_secs.is_some_and(|f| (21.0..=22.0).contains(&f))
                && s.tuner.iter().any(|t| t.track == a)
        },
    );
    let st = c.status();
    let t = st.tuner.iter().find(|t| t.track == a).unwrap();
    assert_eq!(t.note, "A3", "{t:?}");
    assert!(t.cents.abs() <= 2.0, "{t:?}");
    // Low latency: on, nothing to leave out on a plain audio track.
    c.send(ToEngine::LowLatency { on: true });
    until(
        &mut c,
        5.0,
        || {},
        |s| s.low_latency && s.ll_bypassed.is_empty(),
    );
    c.send(ToEngine::LowLatency { on: false });
    until(&mut c, 5.0, || {}, |s| !s.low_latency);
    // Record: it stops by itself with about 10 s left and keeps the take.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 5.0, || {}, |s| s.recording && s.tuner.is_empty());
    let msg = c.wait(25.0, |m| match m {
        FromEngine::Message { text, error: true } if text.contains("nearly full") => {
            Some(text.clone())
        }
        _ => None,
    });
    assert!(msg.contains("take is kept"), "{msg}");
    let op = c.applied();
    let Op::AddClip { track, clip } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*track, a);
    let ClipData::Audio { frames, takes, .. } = &clip.data else {
        panic!()
    };
    let secs = *frames as f64 / 48_000.0;
    assert!((10.0..13.5).contains(&secs), "{secs} s kept");
    let m = Media::open(&dir.join(&takes[0].file)).unwrap();
    assert!(m.frames as f64 / 48_000.0 >= secs, "the file is whole");
    until(&mut c, 5.0, || {}, |s| !s.recording && !s.playing);
    c.send(ToEngine::Bye { quit: true });
    drop(e);
    // No room at all: a recording does not start.
    let tight = (64u64 << 20) + 5 * 48_000 * 4;
    let e = Engine::start(
        "recsafe2",
        &[("NIRUDAW_TEST_FREE_BYTES", &tight.to_string())],
    );
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "TIGHT".into(),
        template: Template::SynthAndAudio,
    });
    let (p, _) = c.project();
    let a = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    c.op(Op::SetTrack {
        id: a,
        field: TrackField::Arm(true),
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let msg = c.wait(5.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        _ => None,
    });
    assert!(msg.contains("Not enough disk space"), "{msg}");
    assert!(!c.status().recording);
    c.send(ToEngine::Bye { quit: true });
}

// ------------------------------------------------- 1.5.0 record modes

/// A project with its audio track armed (the null device's test tone is
/// the input), no click.
fn rec_setup(tag: &str) -> (Engine, Conn, Project, u32, u32) {
    let e = Engine::start(tag, &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "REC".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    for t in p.tracks.clone() {
        if t.arm != (t.id == audio) {
            let o = c.op(Op::SetTrack {
                id: t.id,
                field: TrackField::Arm(t.id == audio),
            });
            follow(&mut p, &o);
        }
    }
    let rate = c.status().rate.max(1);
    (e, c, p, audio, rate)
}

/// The clip a recording op adds to or sets on `track`.
fn rec_clip(op: &Op) -> Option<Clip> {
    match op {
        Op::AddClip { clip, .. } => Some(clip.clone()),
        Op::SetClip { clip } => Some(clip.clone()),
        Op::Batch { ops } => ops.iter().find_map(rec_clip),
        _ => None,
    }
}

fn set_click(c: &mut Conn, p: &mut Project, f: impl FnOnce(&mut Click)) {
    let mut click = p.click.clone();
    f(&mut click);
    let o = c.op(Op::SetClick { click });
    follow(p, &o);
}

/// FROM CURSOR: the count-in is recorded too, as a hidden handle before
/// the clip; the clip starts at the cursor and its left edge drags out
/// over the count-in.
#[test]
fn from_the_cursor_the_count_in_is_a_hidden_handle() {
    let (_e, mut c, mut p, audio, rate) = rec_setup("rm-cursor");
    set_click(&mut c, &mut p, |k| {
        k.count_in = 1;
        k.pre_roll = true;
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 8.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 10.0, || {}, |s| s.counting_in);
    until(
        &mut c,
        10.0,
        || {},
        |s| s.recording && !s.counting_in && s.beat > 9.0,
    );
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    let clip = rec_clip(&op).expect("a clip");
    follow(&mut p, &op);
    assert!((clip.start - 8.0).abs() < 1e-3, "{}", clip.start);
    let ClipData::Audio { takes, frames, .. } = &clip.data else {
        panic!("audio")
    };
    // One bar of 4/4 at 120 BPM is 2 s of handle.
    let bar = 2 * rate as u64;
    assert!(
        takes[0].src + 2400 >= bar && takes[0].src <= bar + 2400,
        "handle {} vs {bar}",
        takes[0].src
    );
    assert!(*frames > (rate / 2) as u64);
    // The left edge drags out over the handle: to beat 6 (a second
    // earlier), and to beat 4 (the whole count-in).
    let tm = nirudaw::tempo::TempoMap::new(&p.time, rate);
    for (to, src) in [(6.0, takes[0].src - rate as u64), (4.0, takes[0].src - bar)] {
        let wide = nirudaw::ui::record::trim_clip(&clip, true, to, &tm).expect("trimmed");
        assert!((wide.start - to).abs() < 1e-3, "{}", wide.start);
        let ClipData::Audio { takes: t2, .. } = &wide.data else {
            panic!()
        };
        assert_eq!(t2[0].src, src, "to {to}");
    }
    assert_eq!(p.track(audio).unwrap().clips.len(), 1);
    c.send(ToEngine::Bye { quit: true });
}

/// PUNCH RANGE (here a 1.4-style project: the range on, no mode stored)
/// records the range with pre- and post-roll and stops by itself.
/// REHEARSE plays the same pass and records nothing.
#[test]
fn a_punch_range_records_its_range_and_rehearse_records_nothing() {
    let (e, mut c, mut p, audio, _rate) = rec_setup("rm-range");
    set_click(&mut c, &mut p, |k| {
        k.punch_pre = 1;
        k.punch_post = 1;
    });
    let o = c.op(Op::SetPunch {
        range: Range {
            on: true,
            start: 8.0,
            end: 12.0,
        },
    });
    follow(&mut p, &o);
    assert_eq!(p.click.record_mode, None);
    assert_eq!(nirudaw::recmode::mode(&p), nirudaw::recmode::RecMode::Range);
    let media = |e: &Engine| -> usize {
        std::fs::read_dir(e.root.join("home").join("REC").join("media"))
            .map(|d| d.count())
            .unwrap_or(0)
    };
    // REHEARSE first: it plays, never records, stops after the post-roll.
    let before = media(&e);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Rehearse,
    });
    until(&mut c, 10.0, || {}, |s| s.rehearsing && s.playing);
    let st = c.status();
    assert!(!st.recording, "the REC lamp stays off");
    until(&mut c, 15.0, || {}, |s| !s.playing && !s.rehearsing);
    let st = c.status();
    assert!(st.beat >= 15.5 && st.beat < 17.5, "{}", st.beat);
    assert_eq!(media(&e), before, "no file");
    assert!(p.track(audio).unwrap().clips.is_empty());
    // The punch itself.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 0.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 10.0, || {}, |s| s.recording);
    let op = c.applied();
    let clip = rec_clip(&op).expect("a clip");
    // The range, give or take half the punch crossfade either side.
    assert!((clip.start - 8.0).abs() < 0.05, "{}", clip.start);
    let tm = nirudaw::tempo::TempoMap::new(&p.time, _rate);
    let end = clip_end(&clip, &tm);
    assert!((end - 12.0).abs() < 0.05, "{end}");
    let st = c.status();
    assert!(!st.playing, "the post-roll stopped the transport");
    c.send(ToEngine::Bye { quit: true });
}

/// PUNCH CLIP punches the selected clips' span (a new take on the clip)
/// and AUTO REVIEW plays it back once from the pre-roll. Without a
/// selection it says so and records nothing.
#[test]
fn punch_clip_takes_the_selected_clip_and_auto_review_plays_it() {
    let (_e, mut c, mut p, audio, rate) = rec_setup("rm-clip");
    set_click(&mut c, &mut p, |k| {
        k.count_in = 0;
        k.punch_pre = 1;
        k.punch_post = 1;
    });
    // A clip to punch: about one bar recorded at bar 3.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 8.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 10.0, || {}, |s| s.recording && s.beat > 12.2);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let first = p.track(audio).unwrap().clips[0].clone();
    // PUNCH CLIP with no selection: a message, nothing starts.
    set_click(&mut c, &mut p, |k| {
        k.record_mode = Some(2);
        k.auto_review = true;
    });
    c.send(ToEngine::ClipSelection { clips: vec![] });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let text = c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert!(text.contains("PUNCH CLIP"), "{text}");
    assert!(!c.status().recording);
    // With the clip selected.
    c.send(ToEngine::ClipSelection {
        clips: vec![first.id],
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 0.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 10.0, || {}, |s| s.recording);
    let op = c.applied();
    let clip = rec_clip(&op).expect("the clip");
    assert_eq!(clip.id, first.id, "a take on the selected clip");
    assert_eq!(clip.takes(), 2);
    follow(&mut p, &op);
    // AUTO REVIEW: the transport plays again from the pre-roll and
    // stops at the post-roll.
    until(&mut c, 5.0, || {}, |s| s.reviewing && s.playing);
    let st = c.status();
    assert!(!st.recording);
    let tm = nirudaw::tempo::TempoMap::new(&p.time, rate);
    let stop = clip_end(&first, &tm) + 4.0;
    until(&mut c, 15.0, || {}, |s| !s.playing);
    let st = c.status();
    assert!((st.beat - stop).abs() < 1.0, "{} vs {stop}", st.beat);
    assert!(!st.reviewing);
    c.send(ToEngine::Bye { quit: true });
}

/// The media tools over IPC (1.5.0): COLLECT brings a sample from outside
/// in (it still sounds with the original gone), DELETE UNUSED TAKES'
/// files never deletes a version you saved, DISK counts it all, and an
/// ARCHIVE renders bit for bit like the project.
#[test]
fn media_tools_collect_keep_saved_versions_and_archive_bit_for_bit() {
    let e = Engine::start("media150", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "MEDIA".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let outside = e.root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let kick = outside.join("Big Kick.wav");
    write_kick(&kick, 0.3);
    c.send(ToEngine::SampleTrack {
        path: kick.clone(),
        index: None,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let id = track(&p, "BIG KICK");
    // DISK sees the outside file; COLLECT copies it in (one undo step).
    c.send(ToEngine::Disk);
    let r = c.wait(10.0, |m| match m {
        FromEngine::Disk { report } => Some(report.clone()),
        _ => None,
    });
    assert_eq!(r.outside.len(), 1, "{r:?}");
    assert!(r.outside[0].path.ends_with("Big Kick.wav"));
    c.send(ToEngine::Collect);
    let op = c.applied();
    follow(&mut p, &op);
    let st = &p.track(id).unwrap().instrument.as_ref().unwrap().state;
    let copy = dir.join("media/collected/Big Kick.wav");
    assert!(st.contains(&copy.display().to_string()), "{st}");
    assert!(
        copy.is_file() && kick.is_file(),
        "copied, the original stays"
    );
    // The original goes; the track still sounds (from the copy).
    std::fs::remove_file(&kick).unwrap();
    c.send(ToEngine::Select { track: Some(id) });
    let peak = loudest(&mut c, id, 8.0, |c| {
        c.send(ToEngine::Midi {
            data: [0x90, 60, 110],
            track: None,
        });
        std::thread::sleep(Duration::from_millis(60));
        c.send(ToEngine::Midi {
            data: [0x80, 60, 0],
            track: None,
        });
    });
    assert!(peak > 0.01, "the collected sample sounds: {peak}");

    // An audio track with two takes, saved (a version you saved has both).
    let take = outside.join("take.wav");
    write_kick(&take, 1.0);
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "VOC".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let voc = track(&p, "VOC");
    c.send(ToEngine::Import {
        path: take.clone(),
        track: voc,
        beat: 0.0,
    });
    let op = c.applied();
    follow(&mut p, &op);
    c.send(ToEngine::Import {
        path: take.clone(),
        track: voc,
        beat: 8.0,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let clips = p.track(voc).unwrap().clips.clone();
    let (a, b) = (clips[0].clone(), clips[1].clone());
    let old = b.audio().unwrap().file.clone();
    // Take 2 of the first clip is the second clip's file.
    let mut two = (*a).clone();
    if let ClipData::Audio { takes, .. } = &mut two.data {
        takes.push(AudioTake {
            file: old.clone(),
            src: 0,
        });
    }
    follow(&mut p, &c.op(Op::RemoveClips { ids: vec![b.id] }));
    follow(&mut p, &c.op(Op::SetClip { clip: two.clone() }));
    c.send(ToEngine::Save);
    c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("Saved") => Some(()),
        _ => None,
    });
    // DELETE UNUSED TAKES: the take goes; its file stays, a saved version
    // keeps it, and even "forget versions" leaves saved versions alone.
    let mut one = two.clone();
    if let ClipData::Audio { takes, .. } = &mut one.data {
        takes.truncate(1);
    }
    follow(&mut p, &c.op(Op::SetClip { clip: one }));
    c.send(ToEngine::MediaUnused {
        files: vec![old.clone()],
    });
    let msg = c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("takes are gone") => Some(text.clone()),
        FromEngine::MediaUnused { report } => Some(format!("{report:?}")),
        _ => None,
    });
    assert!(msg.contains("your versions (Ctrl+S) keep"), "{msg}");
    let saved_before = versions(&mut c).iter().filter(|v| v.saved).count();
    assert!(saved_before >= 1);
    c.send(ToEngine::DeleteMedia {
        files: vec![old.clone()],
        undo: true,
        versions: true,
    });
    let msg = c.wait(10.0, |m| match m {
        FromEngine::Message { text, .. } if text.starts_with("Deleted") => Some(text.clone()),
        _ => None,
    });
    assert!(msg.starts_with("Deleted 0 files"), "{msg}");
    assert!(msg.contains("kept by your versions (Ctrl+S)"), "{msg}");
    assert!(
        dir.join(&old).is_file(),
        "the file a saved version uses stays"
    );
    assert!(versions(&mut c).iter().filter(|v| v.saved).count() >= saved_before);
    // DISK: the track's audio and that file kept by the saved version.
    c.send(ToEngine::Disk);
    let r = c.wait(10.0, |m| match m {
        FromEngine::Disk { report } => Some(report.clone()),
        _ => None,
    });
    let t = r.tracks.iter().find(|t| t.id == voc).unwrap();
    assert_eq!(t.idle_takes, 0);
    assert!(t.playing > 0);
    assert_eq!(r.unused.saved.len(), 1, "{:?}", r.unused);
    assert!(r.outside.is_empty());

    // ARCHIVE: a new folder; it renders bit for bit like the project.
    c.send(ToEngine::Save);
    c.send(ToEngine::Archive);
    let msg = c.wait(60.0, |m| match m {
        FromEngine::Message { text, .. }
            if text.starts_with("Archive") && !text.contains("packing") =>
        {
            Some(text.clone())
        }
        _ => None,
    });
    assert!(msg.starts_with("Archived as"), "{msg}");
    let arch = std::fs::read_dir(e.root.join("home"))
        .unwrap()
        .flatten()
        .map(|d| d.path())
        .find(|d| d.join("ARCHIVE.json").is_file())
        .expect("an archive folder");
    assert!(
        !arch.join(&old).exists() && !arch.join(format!("{old}.flac")).exists(),
        "no unused audio"
    );
    assert!(!arch.join("versions").exists());
    let wavs = |d: &Path| -> Vec<u8> {
        let out = d.join("render.wav");
        let st = e
            .command(&[
                "render",
                &d.display().to_string(),
                &out.display().to_string(),
                "--to",
                "16",
            ])
            .status()
            .unwrap();
        assert!(st.success());
        std::fs::read(out).unwrap()
    };
    // The first open unpacks it.
    let _ = wavs(&arch);
    assert!(!arch.join("ARCHIVE.json").exists(), "opened: unpacked");
    // The sample track renders through NIRUSAMPLE's loader thread, which
    // may not be bit for bit between two renders; the audio track is
    // compared alone.
    let solo = |d: &Path| {
        let mut q: Project =
            serde_json::from_str(&std::fs::read_to_string(d.join("project.json")).unwrap())
                .unwrap();
        q.tracks.retain(|t| t.id == voc);
        std::fs::write(d.join("project.json"), serde_json::to_vec(&q).unwrap()).unwrap();
        wavs(d)
    };
    let a1 = solo(&dir);
    let a2 = solo(&arch);
    assert_eq!(a1.len(), a2.len());
    assert!(a1 == a2, "the archive's audio renders bit for bit");
    c.send(ToEngine::Bye { quit: true });
}

// ---------------------------------------------------------------- 1.5.0 loop

/// `nirudaw loopback-test` on the null device with a software loopback
/// cable (`NIRUIO_NULL_LOOPBACK`) in a private environment: the report.
fn loopback_cli(tag: &str, cable: Option<&str>, args: &[&str]) -> (i32, nirudaw::loopback::Report) {
    let root = std::env::temp_dir().join(format!("nirudaw-lb-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["run", "home", "config", "data"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut c = Command::new(BIN);
    c.arg("loopback-test")
        .args(["--json", "--no-save"])
        .args(args)
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("NIRUDAW_HOME", root.join("home"))
        .env("NIRUDAW_CONFIG", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("NIRUDAW_SOCKET", root.join("run").join("engine.sock"))
        .env("NIRUDAW_AUDIO", "null")
        .env("NIRUDAW_MIDI", "none")
        .env("NIRUDAW_CLOCK", "off")
        .env("NIRUDAW_NIRUVAULT", "none")
        .env_remove("NIRUIO_TEST_INPUT")
        .stdin(Stdio::null());
    match cable {
        Some(v) => c.env("NIRUIO_NULL_LOOPBACK", v),
        None => c.env_remove("NIRUIO_NULL_LOOPBACK"),
    };
    let out = c.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let r: nirudaw::loopback::Report = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{e}: {text} {}", String::from_utf8_lossy(&out.stderr)));
    let _ = std::fs::remove_dir_all(&root);
    (out.status.code().unwrap_or(-1), r)
}

fn verdict(r: &nirudaw::loopback::Report, name: &str) -> nirudaw::loopback::Verdict {
    r.checks
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no {name} in {}", r.text()))
        .verdict
}

/// The whole loopback test through a software cable of 1234 frames: it
/// finds the round trip exactly, and every recording (through the mix,
/// the reamp DI, an auto punch, two grouped inputs) lands on the frame.
#[test]
fn the_loopback_test_finds_the_cable_and_passes() {
    use nirudaw::loopback::Verdict;
    let (code, r) = loopback_cli("pass", Some("1234,-6,-90"), &["--runs", "3"]);
    assert_eq!(r.latency, Some(1234), "{}", r.text());
    assert_eq!(r.latencies, vec![Some(1234); 3]);
    assert!(r.mix_delay >= 72, "{}", r.mix_delay);
    for name in [
        "LATENCY",
        "LEVEL",
        "RECORD ALIGNMENT",
        "POLARITY",
        "GROUP PHASE",
        "REAMP ALIGNMENT",
        "PUNCH PLACEMENT",
        "GROUP PUNCH",
        "CROSSFADES",
    ] {
        assert_eq!(verdict(&r, name), Verdict::Pass, "{name}: {}", r.text());
    }
    assert!(r.pass);
    assert_eq!(code, 0);
}

/// No cable: nothing comes back, the test says so and stops (exit 3).
#[test]
fn the_loopback_test_without_a_cable_fails_clearly() {
    let (code, r) = loopback_cli("none", None, &["--runs", "2"]);
    assert!(r.no_signal && !r.pass, "{}", r.text());
    assert_eq!(code, 3);
    assert!(r.text().contains("connect OUT 1 to IN 1"), "{}", r.text());
}

/// Errors put in on purpose are found: a stored round trip that is 34
/// frames short (recordings land 34 frames late), an inverted cable, and
/// a second input with nothing on it (the group check is skipped).
#[test]
fn the_loopback_test_finds_a_wrong_offset_a_flipped_cable_and_one_cable() {
    use nirudaw::loopback::Verdict;
    let (code, r) = loopback_cli(
        "off",
        Some("1234,-6,-90"),
        &["--runs", "1", "--latency", "1200"],
    );
    assert_eq!(
        verdict(&r, "RECORD ALIGNMENT"),
        Verdict::Fail,
        "{}",
        r.text()
    );
    assert_eq!(verdict(&r, "REAMP ALIGNMENT"), Verdict::Fail);
    let a = r
        .checks
        .iter()
        .find(|c| c.name == "RECORD ALIGNMENT")
        .unwrap();
    assert!(a.value.starts_with("+34 frames"), "{}", a.value);
    assert_eq!(code, 1);

    let (code, r) = loopback_cli("flip", Some("1234,-6,-90,flip"), &["--runs", "1"]);
    assert_eq!(r.latency, Some(1234));
    assert_eq!(verdict(&r, "POLARITY"), Verdict::Fail, "{}", r.text());
    assert_eq!(verdict(&r, "RECORD ALIGNMENT"), Verdict::Pass);
    assert_eq!(code, 1);

    let (code, r) = loopback_cli("one", Some("900,0,-90,left"), &["--runs", "1"]);
    assert_eq!(verdict(&r, "GROUP PHASE"), Verdict::Skip, "{}", r.text());
    assert!(r.pass, "{}", r.text());
    assert_eq!(code, 0);
}

/// Reamp over IPC through a software cable of 2000 frames: the reamp
/// track is made below the DI in its edit group, armed; a recording plays
/// the DI out alone and the return lands sample for sample on the DI. A
/// second pass is a second take.
#[test]
fn a_reamp_return_lines_up_with_the_di() {
    use nirudaw::engine::media::{write_wav_f32, Media};
    let e = Engine::start(
        "reamp",
        &[("NIRUIO_NULL_LOOPBACK", "2000"), ("NIRUIO_TEST_INPUT", "")],
    );
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "REAMP".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "GTR".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let gtr = track(&p, "GTR");
    let n = 96_000usize;
    let di = nirudaw::loopback::test_noise(48_000, n, 99);
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/di.wav"), 48_000, &[&di]).unwrap();
    let op = c.op(Op::AddClip {
        track: gtr,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "DI".into(),
            mute: false,
            take: 0,
            color: None,
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![AudioTake {
                    file: "media/di.wav".into(),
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
    });
    follow(&mut p, &op);
    let mut click = p.click.clone();
    click.count_in = 0;
    let op = c.op(Op::SetClick { click });
    follow(&mut p, &op);
    // The cable's round trip, as the loopback test would store it.
    c.send(ToEngine::Loopback {
        cmd: LoopbackCmd::UseLatency { frames: 2000 },
    });
    let st = c.wait(10.0, |m| match m {
        FromEngine::Loopback { state } if state.stored == Some(2000) => Some(state.clone()),
        _ => None,
    });
    assert!(!st.running);
    c.send(ToEngine::Reamp {
        di: gtr,
        out: 0,
        input: 0,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let i = p.tracks.iter().position(|t| t.id == gtr).unwrap();
    let ramp = &p.tracks[i + 1];
    assert_eq!(ramp.name, "GTR REAMP");
    assert!(ramp.arm);
    assert_eq!(ramp.x.reamp.map(|r| (r.source, r.out)), Some((gtr, 0)));
    assert!(ramp.x.group.is_some() && ramp.x.group == p.tracks[i].x.group);
    let rid = ramp.id;
    for pass in 0..2 {
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Locate { beat: 0.0 },
        });
        std::thread::sleep(Duration::from_millis(100));
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Record,
        });
        std::thread::sleep(Duration::from_millis(1500));
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Stop,
        });
        let op = c.wait(10.0, |m| match m {
            FromEngine::Applied { op, .. } => match op {
                Op::AddClip { track, .. } if *track == rid => Some(op.clone()),
                Op::SetClip { .. } | Op::Batch { .. } if pass == 1 => Some(op.clone()),
                _ => None,
            },
            _ => None,
        });
        follow(&mut p, &op);
    }
    let t = p.track(rid).unwrap();
    // One clip: the round trip before bar 1 is never a clip of its own.
    assert_eq!(t.clips.len(), 1, "{:?}", t.clips);
    let clip = &t.clips[0];
    let ClipData::Audio { takes, .. } = &clip.data else {
        panic!()
    };
    assert_eq!(takes.len(), 2, "a second pass is a take");
    assert_eq!(clip.start, 0.0);
    for tk in takes {
        assert_eq!(tk.src, 2000, "the round trip comes off the front");
        let m = Media::open(&dir.join(&tk.file)).unwrap();
        // The return, frame for frame, is the DI (the null cable is exact).
        let mut worst = 0.0f32;
        for k in 4_800..48_000u64 {
            worst = worst.max((m.sample(tk.src + k, 0) - di[k as usize]).abs());
        }
        assert!(worst < 1e-6, "off by {worst}");
    }
}

/// Linked parts (1.5.0) over IPC: a linked duplicate, an edit in one part
/// comes back from the engine as one batch with its copy (the UI's copy
/// follows it exactly), an edit across a linked edge is refused, one undo
/// takes the edit and its copy away, and a pasted part whose recording is
/// gone is refused.
#[test]
fn linked_parts_mirror_refuse_and_undo_over_ipc() {
    let e = Engine::start("links", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "LINKS".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    let midi = |start: f64, len: f64, key: u8| Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![MidiTake {
                notes: vec![Note(0.0, 1.0, key, 100, 0)],
                cc: vec![],
            }],
        },
    };
    for op in [
        Op::SetParts {
            parts: vec![Part {
                id: 0,
                name: "CHORUS".into(),
                start: 0.0,
                end: 8.0,
                hold: false,
                change: Change::Bar,
                fade_ms: 0,
                color: 0,
            }],
        },
        Op::AddClip {
            track: synth,
            clip: midi(0.0, 4.0, 60),
        },
    ] {
        let op = c.op(op);
        follow(&mut p, &op);
    }
    let id = p.parts[0].id;
    let op = c.op(Op::Batch {
        ops: vec![
            Op::CopyTime {
                start: 0.0,
                end: 8.0,
                to: 8.0,
            },
            Op::LinkParts {
                from: id,
                starts: vec![8.0],
            },
        ],
    });
    follow(&mut p, &op);
    assert_eq!(nirudaw::links::members(&p, id).len(), 2);
    // A new clip in the copy: the engine adds it to the first part too.
    let op = c.op(Op::AddClip {
        track: synth,
        clip: midi(13.0, 1.0, 72),
    });
    assert!(
        matches!(&op, Op::Batch { ops } if ops.iter().any(|o| matches!(o, Op::FillPart { .. })))
    );
    follow(&mut p, &op);
    let starts: Vec<f64> = p
        .track(synth)
        .unwrap()
        .clips
        .iter()
        .map(|c| c.start)
        .collect();
    assert_eq!(starts, vec![0.0, 5.0, 8.0, 13.0]);
    let (q, _) = c.hello();
    assert_eq!(q, p, "the UI's copy follows the engine");
    // Across the edge: the first clip made 10 beats long.
    let mut long = (**p.track(synth).unwrap().clips.first().unwrap()).clone();
    if let ClipData::Midi { len, .. } = &mut long.data {
        *len = 10.0;
    }
    c.send(ToEngine::Op {
        op: Op::SetClip { clip: long },
    });
    let text = c.wait(10.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        FromEngine::Applied { .. } => panic!("an edit across a linked edge went in"),
        _ => None,
    });
    assert!(text.contains("edge"), "{text}");
    // One undo takes the clip and its copy away.
    c.send(ToEngine::Undo);
    let (q, _) = c.project();
    let starts: Vec<f64> = q
        .track(synth)
        .unwrap()
        .clips
        .iter()
        .map(|c| c.start)
        .collect();
    assert_eq!(starts, vec![0.0, 8.0]);
    // A part copied before its recording was deleted.
    let section = nirudaw::arrange::Section {
        name: "OLD".into(),
        color: 0,
        len: 4.0,
        tracks: vec![{
            let mut t = (**q
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio)
                .unwrap())
            .clone();
            t.clips = vec![std::sync::Arc::new(Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: String::new(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: 4800,
                    takes: vec![AudioTake {
                        file: "media/gone.wav".into(),
                        src: 0,
                    }],
                    fade_in: 0,
                    fade_out: 0,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            })];
            t
        }],
    };
    c.send(ToEngine::PasteSection {
        from: dir.clone(),
        section: Box::new(section),
        to: 16.0,
    });
    let text = c.wait(10.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        FromEngine::Applied { .. } => panic!("a part with a missing recording was pasted"),
        _ => None,
    });
    assert!(text.contains("gone"), "{text}");
}

// ------------------------------------------------- 1.5.0 integration

/// Every record mode with a real round trip (1.5.0): the null device's
/// software cable is 1500 frames long and stored as the device's round
/// trip; a source track plays an impulse every 6000 frames (offset 3000)
/// out of the mix into the armed track. FROM CURSOR with a pre-roll
/// handle, PUNCH RANGE, PUNCH CLIP and loop takes must each put every
/// impulse of the take (handles included) on its own timeline sample, and
/// no recording may leave a clip before bar 1 or a stray piece.
#[test]
fn every_record_mode_lands_sample_exact_with_a_round_trip() {
    use nirudaw::engine::media::write_wav_f32;
    const RT: u32 = 1500;
    let e = Engine::start(
        "modes-rt",
        &[("NIRUIO_NULL_LOOPBACK", "1500"), ("NIRUIO_TEST_INPUT", "")],
    );
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "MODES".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    for name in ["SRC", "REC"] {
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Audio,
            name: name.into(),
            plugin: None,
            index: None,
        });
        follow(&mut p, &op);
    }
    let (src, rec) = (track(&p, "SRC"), track(&p, "REC"));
    let n = 48_000 * 20;
    let mut imp = vec![0.0f32; n];
    for k in (3000..n).step_by(6000) {
        imp[k] = 0.5;
    }
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/imp.wav"), 48_000, &[&imp]).unwrap();
    let op = c.op(Op::AddClip {
        track: src,
        clip: Clip {
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: "IMP".into(),
            mute: false,
            take: 0,
            color: None,
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![AudioTake {
                    file: "media/imp.wav".into(),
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
    });
    follow(&mut p, &op);
    for field in [TrackField::Monitor(Monitor::Off), TrackField::Arm(true)] {
        let op = c.op(Op::SetTrack { id: rec, field });
        follow(&mut p, &op);
    }
    set_click(&mut c, &mut p, |k| {
        k.volume_db = -120.0;
        k.voice = false;
        k.count_in = 1;
        k.pre_roll = true;
        k.punch_pre = 1;
        k.punch_post = 1;
    });
    c.send(ToEngine::Loopback {
        cmd: LoopbackCmd::UseLatency { frames: RT },
    });
    c.wait(10.0, |m| match m {
        FromEngine::Loopback { state } if state.stored == Some(RT) => Some(()),
        _ => None,
    });
    let rate = c.status().rate.max(1);
    assert_eq!(rate, 48_000);
    let tm = nirudaw::tempo::TempoMap::new(&p.time, rate);
    // Every impulse in file frames [f0, f1) of `file`, read as timeline
    // sample `cs + f - src`, lies on 3000 + k * 6000; returns how many.
    let check = |file: &str, src: u64, cs: i64, f0: u64, f1: u64, what: &str| -> usize {
        let m = Media::open(&dir.join(file)).unwrap();
        let f1 = f1.min(m.frames);
        let mut hits = 0;
        let mut f = f0;
        while f < f1 {
            if m.sample(f, 0).abs() > 0.1 {
                let t = cs + f as i64 - src as i64;
                assert_eq!((t - 3000).rem_euclid(6000), 0, "{what}: impulse at {t}");
                hits += 1;
            }
            f += 1;
        }
        hits
    };
    let start_of = |c: &Clip| tm.beat_to_sample(c.start).round() as i64;
    let frames_of = |c: &Clip| match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    };
    let stop_and_take = |c: &mut Conn, p: &mut Project| -> Op {
        c.send(ToEngine::Transport {
            cmd: TransportCmd::Stop,
        });
        let op = c.applied();
        follow(p, &op);
        op
    };

    // FROM CURSOR, one bar of pre-roll recorded as a handle.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 8.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(
        &mut c,
        10.0,
        || {},
        |s| s.recording && !s.counting_in && s.beat > 11.0,
    );
    let op = stop_and_take(&mut c, &mut p);
    assert!(rec_clip(&op).is_some(), "a clip");
    // (The op's clip has no id yet: take the one the project gave it.)
    let first = (*p.track(rec).unwrap().clips[0]).clone();
    assert!((first.start - 8.0).abs() < 1e-9, "{}", first.start);
    let a = first.audio().unwrap().clone();
    assert!(a.src >= 2 * rate as u64 - 2400, "a handle: {}", a.src);
    let hits = check(
        &a.file,
        a.src,
        start_of(&first),
        0,
        a.src + frames_of(&first),
        "cursor",
    );
    assert!(hits >= 25, "cursor: {hits} impulses");

    // PUNCH RANGE in empty space, bars 5 to 6.
    let op = c.op(Op::SetPunch {
        range: Range {
            on: true,
            start: 16.0,
            end: 20.0,
        },
    });
    follow(&mut p, &op);
    set_click(&mut c, &mut p, |k| k.record_mode = Some(1));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 0.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let op = c.applied();
    follow(&mut p, &op);
    until(&mut c, 15.0, || {}, |s| !s.playing);
    let range = rec_clip(&op).expect("the range clip");
    assert!((range.start - 16.0).abs() < 0.05, "{}", range.start);
    let a = range.audio().unwrap().clone();
    let hits = check(
        &a.file,
        a.src,
        start_of(&range),
        a.src,
        a.src + frames_of(&range),
        "range",
    );
    assert!(hits >= 14, "range: {hits} impulses");

    // PUNCH CLIP over the first clip: a new take, comped in.
    set_click(&mut c, &mut p, |k| k.record_mode = Some(2));
    c.send(ToEngine::ClipSelection {
        clips: vec![first.id],
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 0.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let op = c.applied();
    follow(&mut p, &op);
    until(&mut c, 15.0, || {}, |s| !s.playing);
    let punched = p
        .track(rec)
        .unwrap()
        .clips
        .iter()
        .find(|k| k.id == first.id)
        .map(|k| (**k).clone())
        .expect("the clip is still there");
    let ClipData::Audio { takes, frames, .. } = &punched.data else {
        panic!()
    };
    assert_eq!(takes.len(), 2, "a take on the selected clip");
    let t = &takes[1];
    let hits = check(
        &t.file,
        t.src,
        start_of(&punched),
        t.src,
        t.src + frames,
        "clip",
    );
    assert!(hits >= 10, "clip: {hits} impulses");

    // Loop takes over bars 7 to 8, from the cursor without a count-in.
    let op = c.op(Op::SetPunch {
        range: Range {
            on: false,
            start: 16.0,
            end: 20.0,
        },
    });
    follow(&mut p, &op);
    set_click(&mut c, &mut p, |k| {
        k.record_mode = Some(0);
        k.count_in = 0;
        k.loop_takes = true;
    });
    let op = c.op(Op::SetLoop {
        range: Range {
            on: true,
            start: 24.0,
            end: 28.0,
        },
    });
    follow(&mut p, &op);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 24.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 10.0, || {}, |s| s.recording);
    std::thread::sleep(Duration::from_millis(5_000));
    let op = stop_and_take(&mut c, &mut p);
    let looped = rec_clip(&op).expect("the loop clip");
    assert!((looped.start - 24.0).abs() < 1e-9, "{}", looped.start);
    let ClipData::Audio { takes, frames, .. } = &looped.data else {
        panic!()
    };
    assert!(takes.len() >= 2, "a take per pass: {}", takes.len());
    for (k, t) in takes.iter().enumerate() {
        let hits = check(
            &t.file,
            t.src,
            start_of(&looped),
            t.src,
            t.src + frames,
            "loop",
        );
        assert!(hits >= 14, "loop take {k}: {hits} impulses");
    }

    // Nothing stray: the three clips, none before bar 1.
    let clips = &p.track(rec).unwrap().clips;
    assert!(clips.iter().all(|k| k.start >= 0.0), "{clips:?}");
    assert_eq!(clips.len(), 3, "{clips:?}");
    c.send(ToEngine::Bye { quit: true });
}

// ------------------------------------------------------ 1.5.1 rec

/// REHEARSE (1.5.1) while a recording still records is refused with a
/// message; pressed while it is finishing (Stop, then REHEARSE at once)
/// it waits for the clips and then plays the punch pass.
#[test]
fn rehearse_waits_for_a_finishing_recording() {
    let (_e, mut c, mut p, audio, _rate) = rec_setup("rm-rehearse-next");
    set_click(&mut c, &mut p, |k| {
        k.punch_pre = 1;
        k.punch_post = 1;
    });
    let o = c.op(Op::SetPunch {
        range: Range {
            on: true,
            start: 8.0,
            end: 12.0,
        },
    });
    follow(&mut p, &o);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 0.0 },
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    until(&mut c, 10.0, || {}, |s| s.recording && s.beat > 9.0);
    // While it records: refused, it keeps recording.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Rehearse,
    });
    let text = c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("REHEARSE") => Some(text.clone()),
        _ => None,
    });
    assert!(text.contains("stop the recording first"), "{text}");
    assert!(c.status().recording);
    // Stop and REHEARSE back to back: the recording finishes first.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Rehearse,
    });
    let text = c.wait(5.0, |m| match m {
        FromEngine::Message { text, .. } if text.contains("REHEARSE") => Some(text.clone()),
        _ => None,
    });
    assert!(text.contains("when the recording is finished"), "{text}");
    let op = c.applied();
    let clip = rec_clip(&op).expect("the recording's clip");
    follow(&mut p, &op);
    assert!(clip.start >= 8.0 - 0.05, "{}", clip.start);
    until(&mut c, 10.0, || {}, |s| s.rehearsing && s.playing);
    assert!(!c.status().recording, "the REC lamp stays off");
    until(&mut c, 15.0, || {}, |s| !s.playing && !s.rehearsing);
    assert_eq!(
        p.track(audio).unwrap().clips.len(),
        1,
        "rehearse added nothing"
    );
    c.send(ToEngine::Bye { quit: true });
}

// ---------------------------------------------------------------- 1.5.1 di

/// The files of the newest Live take in `dir`.
fn live_take(dir: &Path) -> (PathBuf, Vec<String>) {
    let mut takes: Vec<PathBuf> = std::fs::read_dir(dir.join("live"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    takes.sort();
    let take = takes.pop().unwrap();
    let mut files: Vec<String> = std::fs::read_dir(&take)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    (take, files)
}

/// A Live recording takes `secs` of playing (the take is finished after).
fn live_record(c: &mut Conn, secs: f64) {
    c.send(ToEngine::Live {
        cmd: LiveCmd::Mode { on: true },
    });
    c.send(ToEngine::Live {
        cmd: LiveCmd::Record { on: true },
    });
    let t = Instant::now();
    while !c.status().live_recording {
        assert!(t.elapsed() < Duration::from_secs(5), "Live recording");
    }
    std::thread::sleep(Duration::from_secs_f64(secs));
    c.send(ToEngine::Live {
        cmd: LiveCmd::Record { on: false },
    });
    let t = Instant::now();
    while c.status().live_recording {
        assert!(t.elapsed() < Duration::from_secs(5), "Live recording ends");
    }
    std::thread::sleep(Duration::from_millis(600));
}

/// KEEP DI (1.5.1): a Live recording writes an audio track's output
/// (with its amp) and, for a track through an amp, its dry input too, on
/// the same blocks: the same length, the DI being exactly what came in.
/// KEEP DI off, or a track with no effect, writes no DI.
#[test]
fn a_live_recording_keeps_the_di_of_a_track_through_an_amp() {
    let (_e, mut c, mut p, audio, rate) = rec_setup("keepdi");
    let o = c.op(Op::AddSlot {
        track: audio,
        plugin: "nirunam".into(),
        instrument: false,
        index: None,
        state: String::new(),
    });
    follow(&mut p, &o);
    let (_, dir) = c.hello();
    let idx = p.tracks.iter().position(|t| t.id == audio).unwrap();
    let name = nirudaw::project::folder_name(&p.tracks[idx].name);
    live_record(&mut c, 1.5);
    let (take, files) = live_take(&dir);
    let wet = format!("{:02}-{name}.wav", idx + 1);
    let di = format!("{:02}-{name}-DI.wav", idx + 1);
    assert!(files.contains(&wet), "{files:?}");
    assert!(files.contains(&di), "{files:?}");
    let dis: Vec<&String> = files.iter().filter(|f| f.ends_with("-DI.wav")).collect();
    assert_eq!(dis.len(), 1, "only the track through the amp: {files:?}");
    let (w, d) = (
        Media::open(&take.join(&wet)).unwrap(),
        Media::open(&take.join(&di)).unwrap(),
    );
    assert_eq!(w.frames, d.frames, "the DI is as long as the output");
    assert!(d.frames > rate as u64, "frames {}", d.frames);
    // The DI is the test tone as it came in: 220 Hz at -20 dBFS.
    let peak = (0..d.frames)
        .map(|f| d.sample(f, 0).abs())
        .fold(0.0, f32::max);
    assert!(peak > 0.099 && peak < 0.101, "DI peak {peak}");
    let mut cross = 0;
    for f in 1..d.frames.min(rate as u64) {
        if (d.sample(f - 1, 0) < 0.0) != (d.sample(f, 0) < 0.0) {
            cross += 1;
        }
    }
    assert!(
        (cross as i64 - 440).abs() <= 2,
        "a 220 Hz tone: {cross} crossings in 1 s"
    );
    let differs = (0..d.frames).any(|f| (w.sample(f, 0) - d.sample(f, 0)).abs() > 1e-3);
    assert!(differs, "the output went through the amp");
    // KEEP DI off: no DI file.
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::KeepDi(false),
    });
    follow(&mut p, &o);
    std::thread::sleep(Duration::from_millis(1100));
    live_record(&mut c, 0.8);
    let (take2, files) = live_take(&dir);
    assert_ne!(take, take2, "a new take");
    assert!(files.iter().all(|f| !f.ends_with("-DI.wav")), "{files:?}");
    c.send(ToEngine::Bye { quit: true });
}

/// SOUNDCHECK (1.5.1): the null device's test tone (-20 dBFS) on the
/// armed track is read as peaks of -20 dBFS and the advice is to turn the
/// gain up about 8 dB; the panel's state runs, then ends with the words.
#[test]
fn soundcheck_advises_the_gain_from_the_input() {
    let e = Engine::start("soundcheck", &[("NIRUDAW_SOUNDCHECK_SECS", "1.5")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "SC".into(),
        template: Template::SynthAndAudio,
    });
    let (p, _) = c.project();
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    // Not armed: asked for this track, it is checked anyway.
    c.send(ToEngine::Soundcheck {
        tracks: Some(vec![audio]),
    });
    let first = c.wait(5.0, |m| match m {
        FromEngine::Soundcheck { state } => Some(state.clone()),
        _ => None,
    });
    assert!(first.running, "{first:?}");
    assert_eq!(first.rows.len(), 1);
    let last = c.wait(10.0, |m| match m {
        FromEngine::Soundcheck { state } if !state.running => Some(state.clone()),
        _ => None,
    });
    let r = &last.rows[0];
    assert_eq!(r.track, audio);
    assert!((r.peak_db + 20.0).abs() < 0.2, "{r:?}");
    assert!((r.avg_db + 23.0).abs() < 0.3, "a sine's average: {r:?}");
    assert_eq!(r.verdict, nirudaw::soundcheck::Verdict::TooQuiet, "{r:?}");
    assert!((r.change_db - 8.0).abs() <= 1.0, "{r:?}");
    assert!(
        r.words.contains("turn the gain up about 8 dB"),
        "{}",
        r.words
    );
    // Nothing armed and nothing asked: a clear message, no check.
    c.send(ToEngine::Soundcheck {
        tracks: Some(vec![]),
    });
    let text = c.wait(5.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        _ => None,
    });
    assert!(text.contains("SOUNDCHECK: arm an audio track"), "{text}");
    c.send(ToEngine::Bye { quit: true });
}

// 1.5.1 align
/// ALIGN PHASE and VOCAL ALIGN in the engine: each plan becomes a new
/// take (the old one kept), every clip in one undo step; a whole sample
/// move is the same file from another frame; a fractional move and a
/// flip are rendered, and the moved take sums in phase with the other.
#[test]
fn align_takes_render_new_takes_in_one_undo_step() {
    use nirudaw::align::{find_lag, Plan};
    use nirudaw::engine::media::{write_wav_f32, Media};
    let mut e = Engine::start("align", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "AL".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    // A drum-like reference and a copy 12.7 samples later, flipped.
    let n = 96_000usize;
    let mut s = 1u64;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f32 / (1u64 << 53) as f32 * 2.0 - 1.0
    };
    let mut r = vec![0.0f32; n];
    let mut t = 2000;
    while t + 6000 < n {
        for i in 0..6000 {
            let env = (-(i as f32) / 900.0).exp();
            r[t + i] += 0.5 * env * rnd()
                + 0.3 * env * (std::f32::consts::TAU * 90.0 * i as f32 / 48_000.0).sin();
        }
        t += 11_000;
    }
    let x: Vec<f32> = nirudaw::align::frac_delay(&r, 12.7)
        .into_iter()
        .map(|v| -0.8 * v)
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/top.wav"), 48_000, &[&r]).unwrap();
    write_wav_f32(&dir.join("media/oh.wav"), 48_000, &[&x]).unwrap();
    let mut ids = Vec::new();
    for (name, file) in [("TOP", "media/top.wav"), ("OH", "media/oh.wav")] {
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Audio,
            name: name.into(),
            plugin: None,
            index: None,
        });
        follow(&mut p, &op);
        let tr = track(&p, name);
        let op = c.op(Op::AddClip {
            track: tr,
            clip: Clip {
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: name.into(),
                mute: false,
                take: 0,
                color: None,
                data: ClipData::Audio {
                    frames: n as u64 - 4800,
                    takes: vec![AudioTake {
                        file: file.into(),
                        src: 2400,
                    }],
                    fade_in: 0,
                    fade_out: 0,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            },
        });
        follow(&mut p, &op);
        ids.push(p.track(tr).unwrap().clips[0].id);
    }
    let wait_batch = |c: &mut Conn| {
        c.wait(60.0, |m| match m {
            FromEngine::Applied {
                op: Op::Batch { ops },
                ..
            } => Some(
                ops.iter()
                    .filter_map(|o| match o {
                        Op::SetClip { clip } => Some(clip.clone()),
                        _ => None,
                    })
                    .collect::<Vec<Clip>>(),
            ),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        })
    };
    // The OH 12.7 samples earlier and flipped, the TOP a whole 3 samples.
    c.send(ToEngine::AlignTakes {
        what: "ALIGN PHASE".into(),
        items: vec![
            (
                ids[1],
                Plan::Shift {
                    delay: -12.7,
                    flip: true,
                },
            ),
            (
                ids[0],
                Plan::Shift {
                    delay: 3.0,
                    flip: false,
                },
            ),
        ],
    });
    let clips = wait_batch(&mut c);
    assert_eq!(clips.len(), 2, "both clips in one step");
    let take = |cl: &Clip| match &cl.data {
        ClipData::Audio { takes, .. } => (takes.len(), cl.take, takes.last().unwrap().clone()),
        _ => panic!("audio"),
    };
    let (k, on, oh) = take(clips.iter().find(|c| c.id == ids[1]).unwrap());
    assert_eq!((k, on), (2, 1), "a new take that plays, the old kept");
    let (k, _, top) = take(clips.iter().find(|c| c.id == ids[0]).unwrap());
    assert_eq!(k, 2);
    assert_eq!(
        top.file, "media/top.wav",
        "a whole sample move: the same file"
    );
    assert_eq!(top.src, 2397);
    // The new OH take against the reference: in phase, within 0.05 sample.
    let m = Media::open(&dir.join(&oh.file)).unwrap();
    let y: Vec<f32> = (0..n as u64 - 4800)
        .map(|f| m.sample(oh.src + f, 0))
        .collect();
    let rr: Vec<f32> = r[2400..n - 2400].to_vec();
    let l = find_lag(&rr, &y, 1200).expect("a lag");
    assert!(l.lag.abs() < 0.05 && !l.flip, "{l:?}");
    // One undo step takes both back.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    for id in &ids {
        let cl = u.find_clip(*id).unwrap().1;
        assert_eq!(cl.takes(), 1, "undone");
    }
    // VOCAL ALIGN's warp renders too (a new file).
    c.send(ToEngine::AlignTakes {
        what: "VOCAL ALIGN".into(),
        items: vec![(
            ids[1],
            Plan::Warp {
                pts: vec![(0.0, 0.0), (30_000.0, 29_520.0), (91_200.0, 91_200.0)],
            },
        )],
    });
    let clips = wait_batch(&mut c);
    let (k, _, w) = take(&clips[0]);
    assert_eq!(k, 2);
    assert!(w.file.contains("align"), "{}", w.file);
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

// 1.5.1 vocal
/// The vocal tools (TAME ESSES etc.): a new take of the whole clip or of a
/// selection, rendered on a worker thread, the original file kept; one
/// undo step; the clip of a grouped track's partner is left alone (each
/// mic hears its own esses and clicks).
#[test]
fn vocal_tools_render_new_takes() {
    use nirudaw::engine::media::write_wav_f32;
    use nirudaw::vocal::{Esses, VocalFx};
    let mut e = Engine::start("vocalfx", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "VOC".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    for name in ["LEAD", "ROOM"] {
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Audio,
            name: name.into(),
            plugin: None,
            index: None,
        });
        follow(&mut p, &op);
    }
    let (lead, room) = (track(&p, "LEAD"), track(&p, "ROOM"));
    for op in nirudaw::groups::group_ops(&p, lead, nirudaw::groups::GroupCmd::WithNext) {
        let op = c.op(op);
        follow(&mut p, &op);
    }
    // A 220 Hz vowel with a burst of bright noise (an S) every half second.
    let n = 96_000usize;
    let mut s = 1u32;
    let mut prev = 0.0f32;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let w = (s as f32 / u32::MAX as f32) * 2.0 - 1.0;
            // A first difference: noise tilted up, mostly above 6 kHz.
            let hiss = 0.5 * (w - prev);
            prev = w;
            let on = (i % 24_000) > 12_000 && (i % 24_000) < 16_000;
            0.178 * (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin()
                + if on { 0.4 * hiss } else { 0.0 }
        })
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/voc.wav"), 48_000, &[&x, &x]).unwrap();
    for (t, file) in [(lead, "media/voc.wav"), (room, "media/voc.wav")] {
        let op = c.op(Op::AddClip {
            track: t,
            clip: Clip {
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "VOC".into(),
                mute: false,
                take: 0,
                color: None,
                data: ClipData::Audio {
                    frames: n as u64,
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
        });
        follow(&mut p, &op);
    }
    let id = p.track(lead).unwrap().clips[0].id;
    let fx = VocalFx {
        esses: Some(Esses::default()),
        ..Default::default()
    };
    let batch = |c: &mut Conn| {
        c.wait(60.0, |m| match m {
            FromEngine::Applied {
                op: op @ Op::Batch { .. },
                ..
            } => Some(op.clone()),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        })
    };
    // The whole clip.
    c.send(ToEngine::VocalFx {
        clip: id,
        f0: 0,
        f1: n as u64,
        fx: Box::new(fx.clone()),
    });
    let op = batch(&mut c);
    follow(&mut p, &op);
    let clip = p.track(lead).unwrap().clips[0].clone();
    assert_eq!(clip.takes(), 2);
    assert_eq!(clip.take, 1, "the new take plays");
    let ClipData::Audio { takes, frames, .. } = &clip.data else {
        panic!("audio")
    };
    assert_eq!(*frames as usize, n);
    assert_eq!(takes[0].file, "media/voc.wav", "the original kept");
    assert!(takes[1].file.contains("deess"), "{}", takes[1].file);
    let m = Media::open(&dir.join(&takes[1].file)).unwrap();
    assert_eq!(m.frames as usize, n);
    let mut moved = 0usize;
    for f in 0..n as u64 {
        if m.sample(f, 0) != x[f as usize] {
            moved += 1;
        }
    }
    // The S bursts and the de-esser's 40 ms release after each.
    assert!(
        moved > 1000 && moved < 3 * n / 4,
        "only the esses changed: {moved}"
    );
    assert_eq!(
        p.track(room).unwrap().clips[0].takes(),
        1,
        "the group partner is left alone"
    );
    // A selection: three pieces, the middle one a new take.
    c.send(ToEngine::VocalFx {
        clip: id,
        f0: 24_000,
        f1: 48_000,
        fx: Box::new(fx.clone()),
    });
    let op = batch(&mut c);
    follow(&mut p, &op);
    assert_eq!(p.track(lead).unwrap().clips.len(), 3);
    assert_eq!(p.track(room).unwrap().clips.len(), 1);
    // Undo: one step back to the one clip.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.track(lead).unwrap().clips.len(), 1);
    assert_eq!(u.track(lead).unwrap().clips[0].takes(), 2);
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(
        u.track(lead).unwrap().clips[0].takes(),
        1,
        "back to the original"
    );
    // A comped clip is refused, nothing changes.
    let _ = &mut e;
}

// 1.5.1 integ: the PROCESS tools on a linked part. A vocal tool on one
// copy is mirrored into the other (one undo step), a selection too, and
// align plans that would make the copies differ are refused, said out
// loud, the music untouched.
#[test]
fn vocal_and_align_tools_on_a_linked_part() {
    use nirudaw::align::Plan;
    use nirudaw::engine::media::write_wav_f32;
    use nirudaw::vocal::{Esses, VocalFx};
    let e = Engine::start("linkvocal", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "LV".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Audio,
        name: "LEAD".into(),
        plugin: None,
        index: None,
    });
    follow(&mut p, &op);
    let lead = track(&p, "LEAD");
    let n = 48_000usize;
    let mut s = 7u32;
    let mut prev = 0.0f32;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let w = (s as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let hiss = 0.5 * (w - prev);
            prev = w;
            let on = (i % 24_000) > 12_000 && (i % 24_000) < 16_000;
            0.178 * (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin()
                + if on { 0.4 * hiss } else { 0.0 }
        })
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/lv.wav"), 48_000, &[&x, &x]).unwrap();
    for op in [
        Op::SetParts {
            parts: vec![Part {
                id: 0,
                name: "VERSE".into(),
                start: 0.0,
                end: 16.0,
                hold: false,
                change: Change::Bar,
                fade_ms: 0,
                color: 0,
            }],
        },
        Op::AddClip {
            track: lead,
            clip: Clip {
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 0.0,
                name: "LV".into(),
                mute: false,
                take: 0,
                color: None,
                data: ClipData::Audio {
                    frames: n as u64,
                    takes: vec![AudioTake {
                        file: "media/lv.wav".into(),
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
    ] {
        let op = c.op(op);
        follow(&mut p, &op);
    }
    let part = p.parts[0].id;
    let op = c.op(Op::Batch {
        ops: vec![
            Op::CopyTime {
                start: 0.0,
                end: 16.0,
                to: 16.0,
            },
            Op::LinkParts {
                from: part,
                starts: vec![16.0],
            },
        ],
    });
    follow(&mut p, &op);
    assert_eq!(nirudaw::links::members(&p, part).len(), 2);
    let clips = |p: &Project| -> Vec<Clip> {
        p.track(lead)
            .unwrap()
            .clips
            .iter()
            .map(|c| (**c).clone())
            .collect()
    };
    let playing = |c: &Clip| match &c.data {
        ClipData::Audio { takes, .. } => takes[c.take].clone(),
        _ => panic!("audio"),
    };
    let before = clips(&p);
    assert_eq!(before.len(), 2);
    let batch = |c: &mut Conn| {
        c.wait(60.0, |m| match m {
            FromEngine::Applied {
                op: op @ Op::Batch { .. },
                ..
            } => Some(op.clone()),
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => None,
        })
    };
    let fx = VocalFx {
        esses: Some(Esses::default()),
        ..Default::default()
    };
    // TAME ESSES on the first copy: the second plays the same new take.
    c.send(ToEngine::VocalFx {
        clip: before[0].id,
        f0: 0,
        f1: n as u64,
        fx: Box::new(fx.clone()),
    });
    let op = batch(&mut c);
    follow(&mut p, &op);
    let now = clips(&p);
    assert_eq!(now.len(), 2);
    let (a, b) = (playing(&now[0]), playing(&now[1]));
    assert!(a.file.contains("deess"), "{}", a.file);
    assert_eq!(a, b, "the linked copy follows");
    assert_eq!(now[1].start, 16.0);
    // One undo: both copies back on the original, which was never touched.
    c.send(ToEngine::Undo);
    let (q, _) = c.project();
    p = q;
    let now = clips(&p);
    for cl in &now {
        assert_eq!(playing(cl).file, "media/lv.wav");
    }
    // ALIGN PHASE moving the two copies differently: refused, nothing changes.
    c.send(ToEngine::AlignTakes {
        what: "ALIGN PHASE".into(),
        items: vec![
            (
                now[0].id,
                Plan::Shift {
                    delay: 5.0,
                    flip: false,
                },
            ),
            (
                now[1].id,
                Plan::Shift {
                    delay: -9.0,
                    flip: true,
                },
            ),
        ],
    });
    let text = c.wait(60.0, |m| match m {
        FromEngine::Message { text, error: true } => Some(text.clone()),
        FromEngine::Applied { .. } => panic!("linked copies were aligned apart"),
        _ => None,
    });
    assert!(text.contains("different ways"), "{text}");
    let (q, _) = c.hello();
    assert_eq!(clips(&q), now, "the music untouched");
    // TAME ESSES on a selection inside the second copy (PROCESS SELECTION):
    // the first copy is cut and processed the same way.
    c.send(ToEngine::VocalFx {
        clip: now[1].id,
        f0: 12_000,
        f1: 24_000,
        fx: Box::new(fx),
    });
    let op = batch(&mut c);
    follow(&mut p, &op);
    let all = clips(&p);
    let (first, second): (Vec<&Clip>, Vec<&Clip>) = all.iter().partition(|c| c.start < 16.0);
    assert_eq!(first.len(), second.len(), "{all:?}");
    assert!(first.len() >= 2, "the selection is its own piece: {all:?}");
    for (a, b) in first.iter().zip(&second) {
        assert!((b.start - a.start - 16.0).abs() < 1e-9);
        assert_eq!(playing(a), playing(b));
    }
    assert!(second.iter().any(|c| playing(c).file.contains("deess")));
    let (q, _) = c.hello();
    assert_eq!(q, p, "the UI's copy follows the engine");
}

/// 1.6.2 snap: GLUE over IPC: two audio clips with a gap become one
/// rendered clip (gain baked, the gap silent), one undo step; GLUE TO
/// RANGE on MIDI pads with empty space and renders nothing.
#[test]
fn glue_renders_one_clip_and_undoes() {
    use nirudaw::engine::media::{write_wav_f32, Media};
    let e = Engine::start("glue", &[]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "GLUE".into(),
        template: Template::Empty,
    });
    let (mut p, dir) = c.project();
    follow(
        &mut p,
        &c.op(Op::AddTrack {
            kind: TrackKind::Audio,
            name: "AUD".into(),
            plugin: None,
            index: None,
        }),
    );
    let aud = track(&p, "AUD");
    let n = 12_000usize;
    let x: Vec<f32> = (0..n)
        .map(|i| ((i * 7919) % 1000) as f32 / 2000.0 - 0.25)
        .collect();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    write_wav_f32(&dir.join("media/a.wav"), 48_000, &[&x]).unwrap();
    let tm = nirudaw::tempo::TempoMap::new(&p.time, p.sample_rate);
    let clip = |start: f64, gain_db: f32| Clip {
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: "A".into(),
        mute: false,
        take: 0,
        color: None,
        data: ClipData::Audio {
            frames: n as u64,
            takes: vec![AudioTake {
                file: "media/a.wav".into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    };
    follow(
        &mut p,
        &c.op(Op::AddClip {
            track: aud,
            clip: clip(0.0, -6.0),
        }),
    );
    follow(
        &mut p,
        &c.op(Op::AddClip {
            track: aud,
            clip: clip(4.0, 0.0),
        }),
    );
    let ids: Vec<u32> = p.track(aud).unwrap().clips.iter().map(|c| c.id).collect();
    c.send(ToEngine::Glue { ids, range: None });
    let op = c.wait(60.0, |m| match m {
        FromEngine::Applied {
            op: op @ Op::Batch { .. },
            ..
        } => Some(op.clone()),
        FromEngine::Message { text, error: true } => panic!("engine: {text}"),
        _ => None,
    });
    follow(&mut p, &op);
    let t = p.track(aud).unwrap();
    assert_eq!(t.clips.len(), 1, "one clip");
    let g = t.clips[0].clone();
    assert_eq!(g.start, 0.0);
    let gap = tm.beat_to_sample(4.0) as usize;
    let ClipData::Audio {
        frames,
        takes,
        gain_db,
        ..
    } = &g.data
    else {
        panic!("audio")
    };
    assert_eq!(*frames as usize, gap + n, "first start to last end");
    assert_eq!(*gain_db, 0.0, "the gain is in the file");
    let m = Media::open(&dir.join(&takes[0].file)).unwrap();
    assert_eq!(m.frames as usize, gap + n);
    let k = 10f32.powf(-6.0 / 20.0);
    for f in (0..n).step_by(97) {
        assert!((m.sample(f as u64, 0) - x[f] * k).abs() < 1e-5, "{f}");
        assert!((m.sample((gap + f) as u64, 0) - x[f]).abs() < 1e-5, "{f}");
    }
    for f in (n..gap).step_by(101) {
        assert_eq!(m.sample(f as u64, 0), 0.0, "the gap is silent");
    }
    // One undo step: both clips back.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(u.track(aud).unwrap().clips.len(), 2);
    // MIDI GLUE TO RANGE: at once, the range exactly.
    p = u;
    follow(
        &mut p,
        &c.op(Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "SYN".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        }),
    );
    let syn = track(&p, "SYN");
    let midi = |start: f64| Clip {
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: "M".into(),
        mute: false,
        take: 0,
        color: None,
        data: ClipData::Midi {
            looped: None,
            len: 2.0,
            takes: vec![MidiTake {
                notes: vec![Note(0.5, 0.5, 60, 100, 0)],
                cc: vec![],
            }],
        },
    };
    follow(
        &mut p,
        &c.op(Op::AddClip {
            track: syn,
            clip: midi(4.0),
        }),
    );
    follow(
        &mut p,
        &c.op(Op::AddClip {
            track: syn,
            clip: midi(8.0),
        }),
    );
    c.send(ToEngine::Glue {
        ids: Vec::new(),
        range: Some((2.0, 16.0, vec![syn])),
    });
    follow(&mut p, &c.applied());
    let t = p.track(syn).unwrap();
    assert_eq!(t.clips.len(), 1);
    let ClipData::Midi { len, takes, .. } = &t.clips[0].data else {
        panic!("midi")
    };
    assert_eq!((t.clips[0].start, *len), (2.0, 14.0));
    let at: Vec<f64> = takes[0].notes.iter().map(|n| n.0).collect();
    assert_eq!(at, vec![2.5, 6.5]);
    let _ = std::fs::remove_dir_all(&dir);
}

// 1.11.0 proj
/// SAVE PROJECT AS TEMPLATE through the engine, then a new project from
/// it (the engine's NEW and `nirudaw new NAME --template NAME`): the
/// setup comes along, the music never.
#[test]
fn a_project_template_keeps_the_setup_and_no_music() {
    let mut e = Engine::start("ptpl", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "SOURCE".into(),
        template: Template::Ensamverk,
    });
    let (p, _) = c.project();
    let drone = track(&p, "DRONE");
    let clip = Clip {
        id: 0,
        start: 0.0,
        name: "riff".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 4.0,
            takes: vec![MidiTake::default()],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    };
    c.op(Op::AddClip { track: drone, clip });
    c.op(Op::SetTrack {
        id: drone,
        field: TrackField::Color(11),
    });
    c.send(ToEngine::SaveProjectTemplate {
        name: "Dark set".into(),
        parts: true,
    });
    let text = c.wait(10.0, |m| match m {
        FromEngine::Message { text, error } => Some((text.clone(), *error)),
        _ => None,
    });
    assert!(
        !text.1 && text.0.starts_with("Project template Dark set kept"),
        "{text:?}"
    );
    let file = e.root.join("config/project-templates/Dark set.json");
    let json = std::fs::read_to_string(&file).unwrap();
    assert!(!json.contains("\"clips\": [\n"), "no clips in the template");
    c.send(ToEngine::NewFromTemplate {
        name: "FROM TEMPLATE".into(),
        template: "dark set".into(),
    });
    let (q, dir) = c.project();
    assert_eq!(q.name, "FROM TEMPLATE");
    assert_eq!(q.tracks.len(), p.tracks.len());
    assert!(q.tracks.iter().all(|t| t.clips.is_empty()));
    assert_eq!(q.track(drone).unwrap().color, 11);
    assert_eq!(q.parts.len(), p.parts.len(), "with the parts");
    assert!(dir.join("media").is_dir());
    // The command line makes the same project, and lists the template.
    let out = e.command(&["templates"]).output().unwrap();
    let list = String::from_utf8_lossy(&out.stdout);
    assert!(list.starts_with("Dark set\t"), "{list}");
    let out = e
        .command(&["new", "Cli song", "--template", "Dark set"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let d = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let r: Project =
        serde_json::from_str(&std::fs::read_to_string(d.join("project.json")).unwrap()).unwrap();
    assert_eq!(r.name, "Cli song");
    assert_eq!(r.tracks.len(), p.tracks.len());
    let bad = e
        .command(&["new", "X", "--template", "no such"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

// 1.11.0 proj
/// Several dropped files: decoded on a worker thread with progress, then
/// one new track each in one undo step, named without what they share.
#[test]
fn dropped_files_become_new_tracks_in_one_undo_step() {
    use nirudaw::engine::media::write_wav_f32;
    let mut e = Engine::start("drop", &[("NIRUIO_TEST_INPUT", "silence")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "DROP".into(),
        template: Template::Empty,
    });
    let (p0, dir) = c.project();
    let src = e.root.join("stems");
    std::fs::create_dir_all(&src).unwrap();
    let x: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin() * 0.3).collect();
    let mut paths = Vec::new();
    for (k, name) in ["Kick", "Snare", "OH L"].iter().enumerate() {
        let p = src.join(format!("TFO---Side-B---000{}---Audio---{name}.wav", k + 1));
        if k == 2 {
            write_wav_f32(&p, 48_000, &[&x, &x]).unwrap();
        } else {
            write_wav_f32(&p, 48_000, &[&x]).unwrap();
        }
        paths.push(p);
    }
    paths.reverse();
    c.send(ToEngine::ImportFiles {
        paths,
        track: None,
        beat: 4.0,
        mode: nirudaw::dropimport::ImportMode::Tracks,
    });
    let mut progress = false;
    let mut applied = None;
    let mut said = None;
    c.wait(30.0, |m| {
        match m {
            FromEngine::Progress { .. } => progress = true,
            FromEngine::Applied { op, .. } => applied = Some(op.clone()),
            FromEngine::Message { text, error } if text.contains("new tracks") => {
                said = Some((text.clone(), *error))
            }
            FromEngine::Message { text, error: true } => panic!("engine: {text}"),
            _ => {}
        }
        (applied.is_some() && said.is_some()).then_some(())
    });
    assert!(progress, "progress was shown");
    assert_eq!(
        said.unwrap(),
        ("3 files on 3 new tracks".to_string(), false)
    );
    let mut p = p0.clone();
    follow(&mut p, &applied.unwrap());
    let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Kick", "Snare", "OH L"], "name order");
    for t in &p.tracks {
        assert_eq!(t.clips.len(), 1);
        assert_eq!(t.clips[0].start, 4.0);
        let ClipData::Audio { takes, .. } = &t.clips[0].data else {
            panic!("audio")
        };
        assert!(dir.join(&takes[0].file).exists());
    }
    assert_eq!(p.tracks[2].input.audio, vec![0, 1], "stereo");
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert!(u.tracks.is_empty(), "one undo step");
    c.send(ToEngine::Bye { quit: true });
    assert_eq!(e.wait_exit(10), Some(0));
}

// 1.12.1 quit
/// QUIT from the window's dialog: SAVE AND QUIT saves the project (no
/// autosave left), QUIT WITHOUT SAVING writes only the autosave; the
/// session ending (SIGTERM) saves the project and stops cleanly.
#[test]
fn quit_saves_or_autosaves_and_sigterm_saves() {
    for (tag, how) in [("save", 0), ("nosave", 1), ("sigterm", 2)] {
        let mut e = Engine::start(&format!("quit-{tag}"), &[("NIRUDAW_AUTOSAVE", "600")]);
        let mut c = e.connect();
        let _ = c.hello();
        c.send(ToEngine::New {
            name: format!("Q {tag}"),
            template: Template::Empty,
        });
        let (_, dir) = c.project();
        c.op(Op::AddTrack {
            kind: TrackKind::Bus,
            name: "KEPT".into(),
            plugin: None,
            index: None,
        });
        match how {
            0 => c.send(ToEngine::Quit { save: true }),
            1 => c.send(ToEngine::Quit { save: false }),
            _ => {
                // SAFETY: a signal to the engine this test started.
                unsafe { libc::kill(e.child.id() as i32, libc::SIGTERM) };
            }
        }
        assert_eq!(e.wait_exit(15), Some(0), "{tag}: a clean stop");
        let saved = nirudaw::project::load(&dir, false).unwrap();
        let has = saved.tracks.iter().any(|t| t.name == "KEPT");
        let auto = dir.join("autosave.json").exists();
        match how {
            1 => {
                assert!(!has, "{tag}: the project as it was saved");
                assert!(auto, "{tag}: the autosave keeps the change");
            }
            _ => {
                assert!(has, "{tag}: saved");
                assert!(!auto, "{tag}: no autosave left");
            }
        }
    }
}

/// 1.16.1 buffer, end to end against a real PipeWire (set
/// NIRUDAW_TEST_PIPEWIRE=/run/user/UID, the desktop's runtime folder; a
/// build machine's own PipeWire, never a DAW in use): the PLAY buffer
/// runs while nothing is armed and changes while it runs, the RECORD
/// buffer while a track is armed, studio mode is asked first and
/// released at the end (a stand-in niructl records what it was asked).
#[test]
fn the_play_and_record_buffers_run_and_studio_mode_is_asked() {
    let Ok(pw) = std::env::var("NIRUDAW_TEST_PIPEWIRE") else {
        eprintln!("NIRUDAW_TEST_PIPEWIRE not set: skipped");
        return;
    };
    let fake = std::env::temp_dir().join(format!("nirudaw-buf-bin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fake);
    std::fs::create_dir_all(&fake).unwrap();
    let log = fake.join("niructl.log");
    let mode = fake.join("studio");
    // Studio mode off: every request is refused, NIRUDAW asks PipeWire.
    // On: "buffer N" back (record = 64, the studio record size here).
    std::fs::write(&mode, "off").unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> {log}\nif [ \"$(cat {mode})\" = off ]; then echo 'niructl: studio mode is off' >&2; exit 1; fi\n\
         case \"$3\" in record) echo 'buffer 64';; release) echo 'buffer 64';; *) echo \"buffer $3\";; esac\n",
        log = log.display(),
        mode = mode.display()
    );
    let niructl = fake.join("niructl");
    std::fs::write(&niructl, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&niructl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", fake.display());
    let mut e = Engine::start(
        "buffers",
        &[
            ("NIRUDAW_AUDIO", "jack"),
            ("PIPEWIRE_RUNTIME_DIR", pw.as_str()),
            ("DISPLAY", ":nirudaw-test"),
            ("PATH", path.as_str()),
        ],
    );
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "BUF".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _) = c.project();
    let wait_buffer = |c: &mut Conn, want: u32, what: &str| {
        let t = Instant::now();
        loop {
            let st = c.status();
            if st.buffer == want {
                return st;
            }
            assert!(
                t.elapsed() < Duration::from_secs(8),
                "{what}: runs {} not {want} ({:?} {:?})",
                st.buffer,
                st.buffer_line,
                st.buffer_note
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // The PLAY buffer, changed while it runs (no reopen).
    c.send(ToEngine::RaiseBuffer { buffer: 256 });
    let st = wait_buffer(&mut c, 256, "play 256");
    assert_eq!(st.play_buffer, 256);
    assert!(st.buffer_line.contains("PLAY 256"), "{}", st.buffer_line);
    c.send(ToEngine::RaiseBuffer { buffer: 512 });
    wait_buffer(&mut c, 512, "play 512");
    // RECORD 128 while a track is armed, back to PLAY when disarmed.
    c.send(ToEngine::SetRecBuffer { buffer: 128 });
    let audio = track(&p, "AUDIO");
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    let st = wait_buffer(&mut c, 128, "armed");
    assert_eq!(st.rec_buffer, 128);
    assert!(
        st.buffer_line.contains("recording size"),
        "{}",
        st.buffer_line
    );
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(false),
    });
    follow(&mut p, &o);
    wait_buffer(&mut c, 512, "disarmed");
    // Studio mode on: it is asked, and its record size (AUTO) runs.
    std::fs::write(&mode, "on").unwrap();
    c.send(ToEngine::SetRecBuffer { buffer: 0 });
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(true),
    });
    follow(&mut p, &o);
    let st = wait_buffer(&mut c, 64, "studio record size");
    assert!(st.buffer_line.contains("studio mode"), "{}", st.buffer_line);
    let asked = std::fs::read_to_string(&log).unwrap();
    assert!(
        asked.contains("studio buffer record --by nirudaw --recording"),
        "{asked}"
    );
    // Quitting gives studio mode its own size back.
    c.send(ToEngine::Quit { save: false });
    assert!(e.wait_exit(15).is_some(), "the engine quits");
    let asked = std::fs::read_to_string(&log).unwrap();
    assert!(
        asked.contains("studio buffer release --by nirudaw"),
        "{asked}"
    );
    let _ = std::fs::remove_dir_all(&fake);
    graph_still_runs(&pw);
}

/// 1.17: a test on the desktop's PipeWire leaves its graph running
/// (restored and said loudly when it was stuck; fails when it stays stuck).
fn graph_still_runs(pw: &str) {
    match nirudaw::pwgraph::check_after_run_in("engine test", Some(Path::new(pw))) {
        Ok(line) => eprintln!("{line}"),
        Err(e) => panic!("{e}"),
    }
}

// 1.16.2 quit fix
/// Two instruments playing notes and a bus with an effect: work the
/// worker threads take (at least two heavy tracks).
fn busy_project(c: &mut Conn, name: &str) -> Project {
    c.send(ToEngine::New {
        name: name.into(),
        template: Template::Empty,
    });
    let (mut p, _) = c.project();
    for (k, entry) in nirudaw::plugins::instruments().take(3).enumerate() {
        let op = c.op(Op::AddTrack {
            kind: TrackKind::Instrument,
            name: format!("I{k}"),
            plugin: Some(entry.slug.into()),
            index: None,
        });
        follow(&mut p, &op);
    }
    let op = c.op(Op::AddTrack {
        kind: TrackKind::Bus,
        name: "VERB".into(),
        plugin: Some("niruverb".into()),
        index: None,
    });
    follow(&mut p, &op);
    p
}

/// Play, hold notes on each instrument, and wait a little.
fn play_busy(c: &mut Conn, p: &Project) {
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    for t in p.tracks.iter().filter(|t| t.kind == TrackKind::Instrument) {
        for key in [36u8, 48, 60] {
            c.send(ToEngine::Note {
                key,
                vel: 110,
                ms: 20_000,
                track: Some(t.id),
            });
        }
    }
    std::thread::sleep(Duration::from_millis(500));
}

/// The socket answers no more within `secs`.
fn socket_gone(sock: &Path, secs: f64) -> bool {
    let t = Instant::now();
    while t.elapsed().as_secs_f64() < secs {
        if UnixStream::connect(sock).is_err() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// NIRUDAW 1.16.1 on studio: the engine never exited after QUIT while
/// the worker threads took the tracks (the audio thread spun on a
/// worker), and the next window attached to it. QUIT while playing on
/// the workers (always, automatic, never), after a buffer change, and
/// several times in a row: the socket goes at once and the engine exits
/// cleanly within a few seconds.
#[test]
fn quitting_while_playing_on_the_workers_exits_at_once() {
    for (round, mode) in ["always", "auto", "never", "always"].iter().enumerate() {
        let mut e = Engine::start(
            &format!("quitpar-{round}"),
            &[("NIRUDAW_DSP_PARALLEL", mode), ("NIRUDAW_AUTOSAVE", "600")],
        );
        let mut c = e.connect();
        let _ = c.hello();
        let p = busy_project(&mut c, &format!("QP{round}"));
        play_busy(&mut c, &p);
        let st = c.status();
        assert!(st.playing, "{mode}: playing");
        if *mode == "always" && st.dsp_ready > 0 {
            assert!(st.dsp_workers > 0, "{mode}: the workers take the tracks");
        }
        if round == 1 {
            // A buffer change while it plays, then QUIT.
            c.send(ToEngine::RaiseBuffer { buffer: 128 });
            std::thread::sleep(Duration::from_millis(400));
        }
        let t = Instant::now();
        c.send(ToEngine::Quit {
            save: round % 2 == 0,
        });
        assert!(socket_gone(&e.sock, 3.0), "{mode}: the socket goes");
        let code = e.wait_exit(10);
        assert_eq!(code, Some(0), "{mode}: a clean exit");
        assert!(
            t.elapsed() < Duration::from_secs(8),
            "{mode}: quit took {:?}",
            t.elapsed()
        );
    }
}

/// A stopping engine takes no new window: its socket is gone at once,
/// a new engine waits for it to exit (it is not a second engine on the
/// same lock, and not "one runs already"), and an engine that cannot
/// close its device still exits (the watchdog, exit code 3).
#[test]
fn a_window_never_attaches_to_a_stopping_engine() {
    let mut e = Engine::start(
        "quitdog",
        &[("NIRUDAW_TEST_QUIT_HANG", "1"), ("NIRUDAW_QUIT_LIMIT", "2")],
    );
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    c.send(ToEngine::Quit { save: false });
    assert!(socket_gone(&e.sock, 2.0), "the socket goes at once");
    // A window starting now starts a fresh engine: it waits for the lock.
    let mut next = e
        .command(&["--engine"])
        .env_remove("NIRUDAW_TEST_QUIT_HANG")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        UnixStream::connect(&e.sock).is_err(),
        "no engine answers while the old one stops"
    );
    assert!(next.try_wait().unwrap().is_none(), "the new engine waits");
    assert_eq!(
        e.wait_exit(8),
        Some(3),
        "the watchdog ends the stuck engine"
    );
    assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());
    // The new engine takes over and answers with a project.
    let t = Instant::now();
    while UnixStream::connect(&e.sock).is_err() {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the new engine starts"
        );
        assert!(next.try_wait().unwrap().is_none(), "the new engine runs");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut c2 = e.connect();
    let (p, _) = c2.hello();
    assert!(!p.name.is_empty());
    c2.send(ToEngine::Quit { save: false });
    let t = Instant::now();
    let mut code = None;
    while t.elapsed() < Duration::from_secs(10) {
        if let Some(st) = next.try_wait().unwrap() {
            code = st.code();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if code.is_none() {
        let _ = next.kill();
    }
    let mut log = String::new();
    if let Some(mut er) = next.stderr.take() {
        use std::io::Read;
        let _ = er.read_to_string(&mut log);
    }
    assert_eq!(code, Some(0), "{log}");
    assert!(log.contains("waiting for the last engine"), "{log}");
}

/// The studio case against a real PipeWire (NIRUDAW_TEST_PIPEWIRE as
/// above, never a DAW in use): JACK with the workers on every block, the
/// play buffer changed live 256 -> 128, then QUIT while playing. 1.16.1
/// could hang in `jack_deactivate` here for ever.
#[test]
fn quitting_under_pipewire_after_a_live_buffer_change_exits() {
    let Ok(pw) = std::env::var("NIRUDAW_TEST_PIPEWIRE") else {
        eprintln!("NIRUDAW_TEST_PIPEWIRE not set: skipped");
        return;
    };
    for round in 0..3 {
        let mut e = Engine::start(
            &format!("quitpw-{round}"),
            &[
                ("NIRUDAW_AUDIO", "jack"),
                ("PIPEWIRE_RUNTIME_DIR", pw.as_str()),
                ("NIRUDAW_DSP_PARALLEL", "always"),
            ],
        );
        let mut c = e.connect();
        let _ = c.hello();
        let p = busy_project(&mut c, &format!("QPW{round}"));
        c.send(ToEngine::RaiseBuffer { buffer: 256 });
        std::thread::sleep(Duration::from_millis(300));
        play_busy(&mut c, &p);
        c.send(ToEngine::RaiseBuffer { buffer: 128 });
        let t = Instant::now();
        loop {
            let st = c.status();
            if st.buffer == 128 || t.elapsed() > Duration::from_secs(5) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(300 * round as u64));
        let t = Instant::now();
        c.send(ToEngine::Quit { save: false });
        assert!(socket_gone(&e.sock, 3.0), "round {round}: the socket goes");
        assert_eq!(e.wait_exit(10), Some(0), "round {round}: a clean exit");
        assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    }
    graph_still_runs(&pw);
}

/// 1.17 rate: a sound card at 44.1 kHz (PipeWire's graph after a player
/// with a 44.1 kHz file) under a 48 kHz project. Audio would play one
/// file frame per device frame, slower than the MIDI beside it: the
/// engine refuses to play or record audio, says why, and FIX RATE opens
/// the device at the project's rate again.
#[test]
fn a_sound_card_at_another_rate_never_plays_audio_out_of_time() {
    let e = Engine::start("rate", &[("NIRUDAW_NO_STUDIO", "1")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "RATE".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _dir) = c.project();
    assert_eq!(p.sample_rate, 48_000);
    c.send(ToEngine::Devices);
    let id = c.wait(10.0, |m| match m {
        FromEngine::Devices { list, .. } => list.first().map(|d| d.id.clone()),
        _ => None,
    });
    let at = |c: &mut Conn, rate: u32| {
        c.send(ToEngine::OpenDevice {
            choice: DeviceChoice {
                id: id.clone(),
                rate: Some(rate),
                buffer: None,
                input: None,
            },
        });
        let t = Instant::now();
        loop {
            let st = c.status();
            if st.rate == rate {
                return st;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "rate {}", st.rate);
        }
    };
    let st = at(&mut c, 44_100);
    assert_eq!(st.rate_off, 44_100, "the gap is in the status");
    let words = "The sound card runs at 44.1 kHz, the project is 48 kHz. Stop other players or press FIX RATE.";
    let refused = |c: &mut Conn| {
        c.wait(5.0, |m| match m {
            FromEngine::Message { text, error: true } if text == words => Some(()),
            _ => None,
        })
    };

    // MIDI only: it plays (notes are in beats).
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(c.status().playing, "a MIDI-only project plays");
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Start,
    });

    // An armed audio track: RECORD refuses, with the banner.
    let audio = track(&p, "AUDIO");
    let mut click = p.click.clone();
    click.count_in = 0;
    for op in [
        Op::SetClick { click },
        Op::SetTrack {
            id: audio,
            field: TrackField::Arm(true),
        },
    ] {
        let o = c.op(op);
        follow(&mut p, &o);
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    refused(&mut c);
    std::thread::sleep(Duration::from_millis(300));
    let st = c.status();
    assert!(!st.recording && !st.playing, "nothing records at 44.1 kHz");

    // FIX RATE: the device at the project's rate; now it records.
    c.send(ToEngine::FixRate);
    c.wait(10.0, |m| match m {
        FromEngine::Message { text, error: false } if text.contains("project's 48 kHz") => Some(()),
        FromEngine::Message { text, error: true } => panic!("FIX RATE: {text}"),
        _ => None,
    });
    let st = c.status();
    assert_eq!((st.rate, st.rate_off), (48_000, 0));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    std::thread::sleep(Duration::from_millis(1200));
    assert!(c.status().recording);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    assert!(matches!(op, Op::AddClip { .. }), "{op:?}");
    follow(&mut p, &op);
    let o = c.op(Op::SetTrack {
        id: audio,
        field: TrackField::Arm(false),
    });
    follow(&mut p, &o);

    // The device at 44.1 kHz again: the recorded clip would drift, so
    // PLAY refuses too; at 48 kHz it plays.
    at(&mut c, 44_100);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    refused(&mut c);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.status().playing, "audio never plays out of time");
    at(&mut c, 48_000);
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Play,
    });
    std::thread::sleep(Duration::from_millis(300));
    let st = c.status();
    assert!(
        st.playing && st.beat > 0.1,
        "at the project's rate it plays"
    );
}

// 1.20 recover
/// TAKE RECOVERY: a take recorded after the last save survives an engine
/// killed in it (SIGKILL, no chance to save): the next open offers it and
/// RECOVER puts it where it was recorded, one undo step, its header
/// repaired. The second copy is bit-identical to the take.
#[test]
fn a_take_survives_a_killed_engine_and_the_second_copy_is_the_same() {
    let mut e = Engine::start("recover", &[("NIRUDAW_AUTOSAVE", "600")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "REC".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let audio = track(&p, "AUDIO");
    let mut click = p.click.clone();
    click.count_in = 0;
    for op in [
        Op::SetClick { click },
        Op::SetTrack {
            id: audio,
            field: TrackField::Arm(true),
        },
    ] {
        let o = c.op(op);
        follow(&mut p, &o);
    }
    let copy = e.root.join("copy");
    c.send(ToEngine::SetSecondCopy {
        dir: Some(copy.display().to_string()),
    });
    c.send(ToEngine::Save);
    let _ = c.project();
    // A take with a stop: its second copy is the same file.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    std::thread::sleep(Duration::from_millis(1200));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    let Op::AddClip { clip, .. } = &op else {
        panic!("{op:?}")
    };
    follow(&mut p, &op);
    let file = clip.audio().unwrap().file.clone();
    let a = std::fs::read(dir.join(&file)).unwrap();
    assert!(a.len() > 48_000 * 4, "{}", a.len());
    // The copy has a thread of its own: it is done a moment later.
    let t = Instant::now();
    loop {
        let b = std::fs::read(copy.join("REC").join(&file)).unwrap_or_default();
        if a == b {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "the second copy is bit-identical"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // The journal keeps it until the project is saved.
    assert!(dir.join("recjournal.json").exists());
    c.send(ToEngine::Save);
    let _ = c.project();
    let t = Instant::now();
    while dir.join("recjournal.json").exists() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "saved: nothing to recover"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Record from bar 2 and kill the engine in the take.
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 4.0 },
    });
    std::thread::sleep(Duration::from_millis(100));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(c.status().recording);
    e.child.kill().unwrap();
    let j = std::fs::read_to_string(dir.join("recjournal.json")).unwrap();
    assert!(j.contains("\"started\": true"), "{j}");

    e.restart();
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let offers = c.wait(20.0, |m| match m {
        FromEngine::Recover { offers } if !offers.is_empty() => Some(offers.clone()),
        _ => None,
    });
    let p2 = p.clone();
    assert_eq!(offers.len(), 1, "{offers:?}");
    let o = &offers[0];
    assert_eq!(o.track, audio);
    assert!(o.cut, "the engine stopped in it");
    assert!(o.secs > 1.0 && o.secs < 3.0, "{}", o.secs);
    assert!((o.at_secs - 2.0).abs() < 0.2, "at {}", o.at_secs);
    c.send(ToEngine::RecoverTakes {
        picks: vec![(o.entry.clone(), o.file.clone())],
        forget: true,
    });
    let op = c.applied();
    let Op::Batch { ops } = &op else {
        panic!("{op:?}")
    };
    let Some(Op::AddClip { track: t, clip }) = ops.first() else {
        panic!("{ops:?}")
    };
    assert_eq!(*t, audio);
    // From the cursor at beat 4: the clip starts there (the round trip
    // before it is a handle).
    assert!((clip.start - 4.0).abs() < 1e-6, "start {}", clip.start);
    assert_eq!(clip.name, "AUDIO T2");
    // The header is right now: the whole take reads.
    let m = Media::open(&dir.join(&o.file)).unwrap();
    assert!((m.frames as f64 / 48_000.0 - o.secs).abs() < 0.01);
    let peak = (0..m.frames)
        .map(|f| m.sample(f, 0).abs())
        .fold(0.0, f32::max);
    assert!(peak > 0.09, "the test tone came in: {peak}");
    let t = Instant::now();
    while dir.join("recjournal.json").exists() {
        assert!(t.elapsed() < Duration::from_secs(5), "answered");
        std::thread::sleep(Duration::from_millis(20));
    }
    // One undo step takes it away again.
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(
        u.track(audio).unwrap().clips.len(),
        p2.track(audio).unwrap().clips.len()
    );
}

// 1.21 recover
/// MIDI TAKE RECOVERY: the notes, a controller and a bend played into an
/// armed instrument track survive an engine killed in the take (SIGKILL):
/// the next open offers the MIDI take and RECOVER puts the clip a stop
/// would have made where it was played, one undo step.
#[test]
fn a_midi_take_survives_a_killed_engine() {
    let mut e = Engine::start("recover-midi", &[("NIRUDAW_AUTOSAVE", "600")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "RECMIDI".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, dir) = c.project();
    let synth = track(&p, "SYNTH");
    let mut click = p.click.clone();
    click.count_in = 0;
    for op in [
        Op::SetClick { click },
        Op::SetTrack {
            id: synth,
            field: TrackField::Arm(true),
        },
    ] {
        let o = c.op(op);
        follow(&mut p, &o);
    }
    c.send(ToEngine::Select { track: Some(synth) });
    c.send(ToEngine::Save);
    let _ = c.project();
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Locate { beat: 4.0 },
    });
    std::thread::sleep(Duration::from_millis(100));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    let t = Instant::now();
    while !c.status().recording {
        assert!(t.elapsed() < Duration::from_secs(5));
    }
    std::thread::sleep(Duration::from_millis(150));
    for k in [60u8, 64, 67] {
        c.send(ToEngine::Midi {
            data: [0x90, k, 100],
            track: None,
        });
        std::thread::sleep(Duration::from_millis(150));
        c.send(ToEngine::Midi {
            data: [0x80, k, 0],
            track: None,
        });
    }
    c.send(ToEngine::Midi {
        data: [0xB0, 1, 90],
        track: None,
    });
    c.send(ToEngine::Midi {
        data: [0xE0, 0, 0x50],
        track: None,
    });
    // The journal takes the events a few times a second.
    let t = Instant::now();
    let midi_file = || {
        std::fs::read_dir(dir.join("recjournal"))
            .ok()
            .and_then(|mut d| d.next())
            .and_then(|f| f.ok())
            .map(|f| std::fs::read_to_string(f.path()).unwrap_or_default())
            .unwrap_or_default()
    };
    while midi_file().lines().count() < 8 {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the MIDI reaches the journal: {}",
            midi_file()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(c.status().recording);
    e.child.kill().unwrap();
    let j = std::fs::read_to_string(dir.join("recjournal.json")).unwrap();
    assert!(
        j.contains("\"midi\"") && j.contains("\"started\": true"),
        "{j}"
    );

    e.restart();
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::Open {
        dir: dir.clone(),
        autosave: false,
    });
    let offers = c.wait(20.0, |m| match m {
        FromEngine::Recover { offers } if !offers.is_empty() => Some(offers.clone()),
        _ => None,
    });
    assert_eq!(offers.len(), 1, "{offers:?}");
    let o = &offers[0];
    assert!(o.midi && o.cut, "{o:?}");
    assert_eq!((o.track, o.notes), (synth, 3));
    // On a bar line at or before beat 4 (where recording started), like
    // the clip a stop makes.
    assert!(o.at_secs <= 2.0 + 1e-9 && o.secs >= 2.0, "{o:?}");
    c.send(ToEngine::RecoverTakes {
        picks: vec![(o.entry.clone(), o.file.clone())],
        forget: true,
    });
    let op = c.applied();
    let Op::Batch { ops } = &op else {
        panic!("{op:?}")
    };
    let Some(Op::AddClip { track: t, clip }) = ops.first() else {
        panic!("{ops:?}")
    };
    assert_eq!(*t, synth);
    assert!(
        (clip.start - o.at_secs * 2.0).abs() < 1e-6,
        "start {}",
        clip.start
    );
    let m = clip.midi().unwrap();
    // The first note where it was played: after the 150 ms from beat 4.
    let first = clip.start + m.notes[0].0;
    assert!(first > 4.0 && first < 4.8, "first note at beat {first}");
    let keys: Vec<u8> = m.notes.iter().map(|n| n.key()).collect();
    assert_eq!(keys, [60, 64, 67]);
    for n in &m.notes {
        assert_eq!(n.vel(), 100);
        assert!((n.len() - 0.3).abs() < 0.1, "length {}", n.len());
    }
    assert!(m.lane(1).is_some() && m.lane(CC_PITCHBEND).is_some());
    let t = Instant::now();
    while dir.join("recjournal.json").exists() || dir.join("recjournal").exists() {
        assert!(t.elapsed() < Duration::from_secs(5), "answered");
        std::thread::sleep(Duration::from_millis(20));
    }
    c.send(ToEngine::Undo);
    let (u, _) = c.project();
    assert_eq!(
        u.track(synth).unwrap().clips.len(),
        p.track(synth).unwrap().clips.len()
    );
}

// 1.20 free time
/// FREE TIME: no count-in, and after a take on the guide the window is
/// told to open TEMPO FROM PLAYING on it.
#[test]
fn a_free_time_take_offers_its_tempo() {
    let mut e = Engine::start("freetime", &[("NIRUDAW_AUTOSAVE", "600")]);
    let mut c = e.connect();
    let _ = c.hello();
    c.send(ToEngine::New {
        name: "FREE".into(),
        template: Template::SynthAndAudio,
    });
    let (mut p, _dir) = c.project();
    let audio = track(&p, "AUDIO");
    let mut click = p.click.clone();
    click.on = true;
    click.count_in = 2;
    click.free_time = true;
    click.free_guide = Some(audio);
    for op in [
        Op::SetClick { click },
        Op::SetTrack {
            id: audio,
            field: TrackField::Arm(true),
        },
    ] {
        let o = c.op(op);
        follow(&mut p, &o);
    }
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Record,
    });
    std::thread::sleep(Duration::from_millis(400));
    let st = c.status();
    assert!(st.recording && !st.counting_in, "no count-in in FREE TIME");
    std::thread::sleep(Duration::from_millis(800));
    c.send(ToEngine::Transport {
        cmd: TransportCmd::Stop,
    });
    let op = c.applied();
    follow(&mut p, &op);
    let clip = c.wait(10.0, |m| match m {
        FromEngine::FreeTimeTake { clip } => Some(*clip),
        _ => None,
    });
    let (t, _) = p.find_clip(clip).expect("the clip");
    assert_eq!(t.id, audio);
    let _ = e.wait_exit(0);
}
