//! ASSIST end to end (1.6.0 assist-tools): the engine process with the
//! null audio device in a private folder, a scripted model (the mock
//! provider) driving a FULL mix through the engine's tools, the AI
//! version, undo back to the user's mix bit for bit, STEP cards, and
//! `nirudaw mcp` on standard input and output. ASSIST off refuses
//! everything and starts nothing.
//!
//! `NIRUDAW_ASSIST_E2E_PROJECT=DIR` runs the FULL mix on a copy of that
//! project folder too (`full_mix_on_a_given_project`, ignored otherwise).
use nirudaw::assist::cards::CardState;
use nirudaw::assist::run;
use nirudaw::assist::wire::{AssistCmd, AssistEvent};
use nirudaw::ipc::*;
use nirudaw::model::*;
use nirudaw::ops::{apply, Op};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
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
    /// An engine in a fresh folder; `assist`: settings.json's assist.
    fn start(tag: &str, assist: Option<Value>) -> Engine {
        let root =
            std::env::temp_dir().join(format!("nirudaw-assist-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["run", "home", "config", "data", "xdgconfig"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
        if let Some(a) = assist {
            std::fs::write(
                root.join("config/settings.json"),
                json!({ "assist": a }).to_string(),
            )
            .unwrap();
        }
        let sock = root.join("run").join("engine.sock");
        let envs: Vec<(String, String)> = vec![
            ("XDG_RUNTIME_DIR", root.join("run").display().to_string()),
            ("NIRUDAW_HOME", root.join("home").display().to_string()),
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
            ("NIRUDAW_NIRUVAULT", "none".into()),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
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
            call: 0,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .envs(self.envs.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        c
    }

    /// The engine's thread names (Linux).
    fn threads(&self) -> Vec<String> {
        let d = format!("/proc/{}/task", self.child.id());
        std::fs::read_dir(d)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|t| std::fs::read_to_string(t.path().join("comm")).ok())
                    .map(|s| s.trim().to_string())
                    .collect()
            })
            .unwrap_or_default()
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
    call: u64,
}

impl Conn {
    fn send(&mut self, m: ToEngine) {
        self.s.set_nonblocking(false).unwrap();
        send(&mut self.s, &m).unwrap();
        self.s.set_nonblocking(true).unwrap();
    }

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

    fn open(&mut self, dir: &Path) -> Project {
        self.send(ToEngine::Open {
            dir: dir.to_path_buf(),
            autosave: false,
        });
        self.wait(30.0, |m| match m {
            FromEngine::Project { project, .. } => Some(project.clone()),
            _ => None,
        })
    }

    fn project(&mut self) -> Project {
        self.send(ToEngine::Hello {
            version: "test".into(),
            pid: std::process::id(),
        });
        self.wait(20.0, |m| match m {
            FromEngine::Project { project, .. } => Some(project.clone()),
            _ => None,
        })
    }

    /// A tool call as an agent program makes it: (ok, answer).
    fn tool(&mut self, name: &str, args: &Value, source: &str) -> (bool, Value) {
        self.call += 1;
        let call = self.call;
        self.send(ToEngine::Assist {
            cmd: AssistCmd::Tool {
                call,
                name: name.into(),
                args: args.to_string(),
                source: source.into(),
                model: "Mock".into(),
            },
        });
        self.wait(300.0, |m| match m {
            FromEngine::Assist {
                ev: AssistEvent::Result { call: c, ok, json },
            } if *c == call => Some((*ok, serde_json::from_str(json).unwrap())),
            _ => None,
        })
    }

    fn cards(
        &mut self,
    ) -> (
        Vec<nirudaw::assist::cards::Card>,
        Option<u32>,
        Option<String>,
    ) {
        self.send(ToEngine::Assist {
            cmd: AssistCmd::Cards,
        });
        self.wait(20.0, |m| match m {
            FromEngine::Assist {
                ev:
                    AssistEvent::Cards {
                        list,
                        ai_mix,
                        user_mix,
                    },
            } => Some((list.clone(), *ai_mix, user_mix.clone())),
            _ => None,
        })
    }

    /// Wait until every applied card is measured.
    fn measured(&mut self, secs: f64) -> Vec<nirudaw::assist::cards::Card> {
        let t = Instant::now();
        loop {
            let (list, _, _) = self.cards();
            if list
                .iter()
                .filter(|c| c.state == CardState::Applied)
                .all(|c| c.after.is_some())
            {
                return list;
            }
            assert!(t.elapsed().as_secs_f64() < secs, "cards not measured");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn undo(&mut self) {
        self.send(ToEngine::Undo);
        self.wait(10.0, |m| match m {
            FromEngine::Project { .. } => Some(()),
            _ => None,
        });
    }
}

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

/// A small song: a low tone ("BASS"), a mid tone ("LEAD"), a reverb bus
/// ("ROOM"), 8 beats at 120 BPM, saved in `dir`.
fn song(dir: &Path) -> Project {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let tone = |hz: f32, amp: f32| -> Vec<f32> {
        (0..48000 * 4)
            .map(|i| amp * (i as f32 * hz * std::f32::consts::TAU / 48000.0).sin())
            .collect()
    };
    nirudaw::engine::media::write_wav_f32(&dir.join("media/bass.wav"), 48000, &[&tone(80.0, 0.5)])
        .unwrap();
    nirudaw::engine::media::write_wav_f32(&dir.join("media/lead.wav"), 48000, &[&tone(660.0, 0.3)])
        .unwrap();
    let mut p = Project::new("ASSIST E2E");
    for (kind, name) in [
        (TrackKind::Audio, "BASS"),
        (TrackKind::Audio, "LEAD"),
        (TrackKind::Bus, "ROOM"),
    ] {
        op(
            &mut p,
            Op::AddTrack {
                kind,
                name: name.into(),
                plugin: None,
                index: None,
            },
        );
    }
    let id = |p: &Project, n: &str| p.tracks.iter().find(|t| t.name == n).unwrap().id;
    let room = id(&p, "ROOM");
    op(
        &mut p,
        Op::AddSlot {
            track: room,
            plugin: "niruverb".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    for (name, file) in [("BASS", "media/bass.wav"), ("LEAD", "media/lead.wav")] {
        let t = id(&p, name);
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 0.0,
                    name: name.to_lowercase(),
                    mute: false,
                    take: 0,
                    data: ClipData::Audio {
                        frames: 48000 * 4,
                        takes: vec![AudioTake {
                            file: file.into(),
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
            },
        );
    }
    nirudaw::project::save(dir, &p).unwrap();
    p
}

/// A scripted FULL mix for the project: read, measure, then three
/// proposals (gain staging, space, master), then a summary.
fn full_mix_script(p: &Project) -> String {
    let audio: Vec<u32> = p
        .tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Bus)
        .map(|t| t.id)
        .take(4)
        .collect();
    let bus = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Bus)
        .map(|t| t.id);
    let a = audio[0];
    let b = *audio.get(1).unwrap_or(&a);
    let mut replies = vec![
        json!({"tool_calls":[{"id":"t1","name":"read_project","arguments":{}}]}),
        json!({"tool_calls":[{"id":"t2","name":"measure","arguments":{"tracks": audio}}]}),
        json!({"tool_calls":[{"id":"t3","name":"propose_ops","arguments":{
            "schema_version":1,"reason":"Gain staging: the first track runs hot.",
            "ops":[{"op":"set_gain","track":a,"db":-3.0},{"op":"set_volume","track":b,"db":-2.0}]}}]}),
    ];
    let sends = &p.track(b).unwrap().sends;
    let space = match bus {
        Some(bus) if bus != b => match sends.iter().position(|s| s.to == bus) {
            Some(i) => json!([{"op":"set_send","track":b,"index":i,"db":-12.0}]),
            None => json!([{"op":"add_send","track":b,"to":bus,"db":-12.0}]),
        },
        _ => json!([{"op":"set_pan","track":b,"pan":0.2}]),
    };
    replies.push(
        json!({"tool_calls":[{"id":"t4","name":"propose_ops","arguments":{
        "schema_version":1,"reason":"Space: a little room on the second track.","ops":space}}]}),
    );
    replies.push(
        json!({"tool_calls":[{"id":"t5","name":"propose_ops","arguments":{
        "schema_version":1,"reason":"Master: leave headroom for mastering.",
        "ops":[{"op":"set_master_volume","db":-1.5}]}}]}),
    );
    replies.push(json!({"tool_calls":[{"id":"t6","name":"compare_versions","arguments":{"a":"current","b":"AI mix 1"}}]}));
    replies.push(json!({"text":"Three cards applied in AI mix 1."}));
    json!({"schema_version":1,"model":"mock","replies":replies}).to_string()
}

fn full_mix(dir: &Path, e: &Engine) {
    let mut c = e.connect();
    let original = c.open(dir);
    assert!(e.threads().iter().all(|t| t != "nirudaw-assist"));
    let mock = niruai::MockProvider::new(
        "Mock",
        niruai::Caps {
            text: true,
            tools: true,
            ..Default::default()
        },
        niruai::Fixture::parse(&full_mix_script(&original)).unwrap(),
    );
    let mut ex = niruai::Exchange::new("mix", "full mix").user("Set up the mix.");
    ex.tools = nirudaw::assist::tools::specs();
    let mut tool = |name: &str, args: &Value| -> Result<Value, String> {
        let (ok, v) = c.tool(name, args, "mcp");
        if ok {
            Ok(v)
        } else {
            Err(v.as_str().unwrap_or("error").to_string())
        }
    };
    let t = Instant::now();
    let (reply, steps) = run::drive(&mock, ex, &mut tool, 12).unwrap();
    eprintln!(
        "FULL mix: {} tool calls in {:.1} s",
        steps.len(),
        t.elapsed().as_secs_f64()
    );
    assert_eq!(reply.text, "Three cards applied in AI mix 1.");
    for s in &steps {
        assert!(s.ok, "{} failed: {}", s.name, s.result);
    }
    let proposed: Vec<&run::Step> = steps.iter().filter(|s| s.name == "propose_ops").collect();
    assert_eq!(proposed.len(), 3);
    assert!(
        proposed.iter().all(|s| s.result.contains("\"applied\"")),
        "FULL applies"
    );
    let list = c.measured(300.0);
    let (_, ai_mix, user_mix) = c.cards();
    assert_eq!(ai_mix, Some(1));
    let user_mix = user_mix.expect("the user's mix was kept");
    assert_eq!(list.len(), 3);
    for card in &list {
        assert_eq!(card.state, CardState::Applied);
        assert!(card
            .version
            .as_deref()
            .is_some_and(|v| v.starts_with("ai-mix-1-")));
        let ch = card.change.as_ref().expect("re-measured");
        eprintln!("card {}: {} -> change {}", card.id, card.reason, ch);
    }
    // The master card took the mix down (1.5 dB; less into a master
    // limiter or bus processing).
    let master = &list[2];
    let dl = master.change.as_ref().unwrap()["lufs"].as_f64().unwrap();
    assert!((-1.8..=-0.5).contains(&dl), "{dl}");
    // The AI versions are on disk and listed.
    let files: Vec<String> = std::fs::read_dir(dir.join("versions"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(files.iter().filter(|f| f.starts_with("ai-mix-1-")).count() >= 1);
    assert!(files.contains(&user_mix));
    let kept = nirudaw::project::load_version(dir, &user_mix).unwrap();
    // The kept mix is the user's: as opened, with the plugins' live
    // states written in (the engine does that before every apply).
    assert_eq!(
        stateless(&serde_json::to_value(&kept).unwrap()),
        stateless(&serde_json::to_value(&original).unwrap()),
        "the kept mix is the user's"
    );
    let before = serde_json::to_string(&kept).unwrap();
    let mixed = c.project();
    assert_ne!(serde_json::to_string(&mixed).unwrap(), before);
    // One undo step per card: three undos give the user's mix back.
    for _ in 0..3 {
        c.undo();
    }
    let back = c.project();
    assert_eq!(
        serde_json::to_string(&back).unwrap(),
        before,
        "undo is exact"
    );
}

/// A project's JSON without the plugin state texts.
fn stateless(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, x)| !(k.as_str() == "state" && x.is_string()))
                .map(|(k, x)| (k.clone(), stateless(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(stateless).collect()),
        o => o.clone(),
    }
}

#[test]
fn a_full_mix_from_a_scripted_model_lands_in_an_ai_version_and_undoes_exactly() {
    let e = Engine::start("full", Some(json!({"enabled": true, "level": "full"})));
    let dir = e.root.join("home").join("ASSIST E2E");
    song(&dir);
    full_mix(&dir, &e);
}

#[test]
#[ignore]
fn full_mix_on_a_given_project() {
    let Some(src) = std::env::var_os("NIRUDAW_ASSIST_E2E_PROJECT") else {
        return;
    };
    let e = Engine::start("given", Some(json!({"enabled": true, "level": "full"})));
    let dir = e.root.join("home").join("copy");
    let st = Command::new("cp")
        .arg("-a")
        .arg(&src)
        .arg(&dir)
        .status()
        .unwrap();
    assert!(st.success());
    full_mix(&dir, &e);
}

#[test]
fn step_cards_wait_for_apply_and_can_be_turned_down() {
    let e = Engine::start("step", Some(json!({"enabled": true, "level": "step"})));
    let dir = e.root.join("home").join("ASSIST E2E");
    let p = song(&dir);
    let lead = p.tracks.iter().find(|t| t.name == "LEAD").unwrap().id;
    let mut c = e.connect();
    c.open(&dir);
    let prop = |db: f64| json!({"schema_version":1,"reason":"r","ops":[{"op":"set_volume","track":lead,"db":db}]});
    let (ok, v) = c.tool("propose_ops", &prop(-4.0), "mcp");
    assert!(ok, "{v}");
    assert_eq!(v["state"], "pending");
    let card = v["card"].as_u64().unwrap() as u32;
    let (ok2, v2) = c.tool("propose_ops", &prop(-9.0), "mcp");
    assert!(ok2);
    let card2 = v2["card"].as_u64().unwrap() as u32;
    // Nothing changed yet.
    assert_eq!(c.project().track(lead).unwrap().volume_db, 0.0);
    // An invalid proposal comes back as an error the model can read.
    let (ok3, v3) = c.tool(
        "propose_ops",
        &json!({"schema_version":1,"reason":"r","ops":[{"op":"set_volume","track":lead,"db":99}]}),
        "mcp",
    );
    assert!(!ok3 && v3.as_str().unwrap().contains("outside"), "{v3}");
    c.send(ToEngine::Assist {
        cmd: AssistCmd::Dismiss { card: card2 },
    });
    c.send(ToEngine::Assist {
        cmd: AssistCmd::Apply { card },
    });
    let t = Instant::now();
    while c.cards().0.iter().find(|x| x.id == card).unwrap().state != CardState::Applied {
        assert!(t.elapsed() < Duration::from_secs(20), "not applied");
        std::thread::sleep(Duration::from_millis(50));
    }
    let list = c.measured(120.0);
    assert!(list.iter().find(|x| x.id == card).unwrap().after.is_some());
    let a = list.iter().find(|x| x.id == card).unwrap();
    let b = list.iter().find(|x| x.id == card2).unwrap();
    assert_eq!(a.state, CardState::Applied);
    assert_eq!(b.state, CardState::Dismissed);
    assert_eq!(c.project().track(lead).unwrap().volume_db, -4.0);
    // A manual undo takes the card back to pending, redo applies it again.
    let state = |c: &mut Conn| c.cards().0.iter().find(|x| x.id == card).unwrap().state;
    c.undo();
    assert_eq!(c.project().track(lead).unwrap().volume_db, 0.0);
    assert_eq!(state(&mut c), CardState::Pending);
    c.send(ToEngine::Redo);
    c.wait(10.0, |m| match m {
        FromEngine::Project { .. } => Some(()),
        _ => None,
    });
    assert_eq!(c.project().track(lead).unwrap().volume_db, -4.0);
    assert_eq!(state(&mut c), CardState::Applied);
    // Back to the user's own mix (an undo step).
    c.send(ToEngine::Assist {
        cmd: AssistCmd::UserMix,
    });
    c.wait(20.0, |m| match m {
        FromEngine::Project { .. } => Some(()),
        _ => None,
    });
    assert_eq!(c.project().track(lead).unwrap().volume_db, 0.0);
    // The heavy tools answer from a thread of their own.
    let (ok, m) = c.tool(
        "measure",
        &json!({"tracks":[lead], "target": "CD"}),
        "assist",
    );
    assert!(ok, "{m}");
    assert!(m["mix"]["lufs"].as_f64().unwrap() < 0.0);
    assert_eq!(m["master"]["target"], "CD");
}

/// The panel's own requests (source "assist") wait as cards also on
/// FULL; APPLY ALL applies them in order, UNDO on a card works only for
/// the newest, USER MIX and AI MIX switch with the cards following, and
/// `nirudaw assist cards` lists them.
#[test]
fn panel_proposals_wait_on_full_and_undo_only_the_newest() {
    let e = Engine::start("panel", Some(json!({"enabled": true, "level": "full"})));
    let dir = e.root.join("home").join("ASSIST E2E");
    let p = song(&dir);
    let lead = p.tracks.iter().find(|t| t.name == "LEAD").unwrap().id;
    let mut c = e.connect();
    c.open(&dir);
    let script = format!(
        r#"{{"schema_version": 1, "replies": [
        {{"text": "", "tool_calls": [
          {{"id": "a", "name": "read_project", "arguments": {{}}}},
          {{"id": "b", "name": "propose_ops", "arguments": {{"schema_version": 1, "reason": "Lead down.", "ops": [{{"op": "change_volume", "track": {lead}, "delta_db": -3.0}}]}}}},
          {{"id": "c", "name": "propose_ops", "arguments": {{"schema_version": 1, "reason": "Lead down again.", "ops": [{{"op": "change_volume", "track": {lead}, "delta_db": -1.0}}]}}}}]}},
        {{"text": "Two cards."}}]}}"#
    );
    let mock = niruai::MockProvider::new(
        "Mock",
        niruai::Caps {
            text: true,
            tools: true,
            ..Default::default()
        },
        niruai::Fixture::parse(&script).unwrap(),
    );
    let mut ex = niruai::Exchange::new("mix", "panel").user("Mix it.");
    ex.tools = nirudaw::assist::tools::specs();
    let (reply, steps) = {
        let mut tool = |name: &str, args: &Value| -> Result<Value, String> {
            let (ok, v) = c.tool(name, args, "assist");
            if ok {
                Ok(v)
            } else {
                Err(v.as_str().unwrap_or("error").to_string())
            }
        };
        run::drive(&mock, ex, &mut tool, 8).unwrap()
    };
    assert_eq!(reply.text, "Two cards.");
    assert!(steps.iter().all(|s| s.ok), "{steps:?}");
    let (list, ai_mix, _) = c.cards();
    assert_eq!(list.len(), 2);
    assert!(
        list.iter().all(|x| x.state == CardState::Pending),
        "FULL waits for the panel"
    );
    assert_eq!(ai_mix, None);
    assert_eq!(c.project().track(lead).unwrap().volume_db, 0.0);
    let (a, b) = (list[0].id, list[1].id);
    let state = |c: &mut Conn, id: u32| c.cards().0.iter().find(|x| x.id == id).unwrap().state;
    let until = |c: &mut Conn, id: u32, s: CardState| {
        let t = Instant::now();
        while state(c, id) != s {
            assert!(t.elapsed() < Duration::from_secs(20), "card {id} not {s:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    c.send(ToEngine::Assist {
        cmd: AssistCmd::ApplyAll,
    });
    until(&mut c, b, CardState::Applied);
    until(&mut c, a, CardState::Applied);
    assert!((c.project().track(lead).unwrap().volume_db + 4.0).abs() < 1e-4);
    // The older card is refused: the newer one would go with it.
    c.send(ToEngine::Assist {
        cmd: AssistCmd::Undo { card: a },
    });
    c.wait(10.0, |m| match m {
        FromEngine::Message { text, error: true } if text.contains("not the newest") => Some(()),
        _ => None,
    });
    assert!((c.project().track(lead).unwrap().volume_db + 4.0).abs() < 1e-4);
    c.send(ToEngine::Assist {
        cmd: AssistCmd::Undo { card: b },
    });
    until(&mut c, b, CardState::Pending);
    assert!((c.project().track(lead).unwrap().volume_db + 3.0).abs() < 1e-4);
    // USER MIX: the user's mix plays and the applied card shows pending;
    // AI MIX goes back over it and the card is applied again.
    c.send(ToEngine::Assist {
        cmd: AssistCmd::UserMix,
    });
    until(&mut c, a, CardState::Pending);
    assert_eq!(c.project().track(lead).unwrap().volume_db, 0.0);
    c.send(ToEngine::Assist {
        cmd: AssistCmd::AiMix,
    });
    until(&mut c, a, CardState::Applied);
    assert!((c.project().track(lead).unwrap().volume_db + 3.0).abs() < 1e-4);
    let out = e.command(&["assist", "cards"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains(&format!("card {a} [Applied]")), "{text}");
    assert!(text.contains(&format!("card {b} [Pending]")), "{text}");
    assert!(text.contains("LEAD: volume -1.0 dB"), "{text}");
}

#[test]
fn assist_off_refuses_and_starts_nothing() {
    let e = Engine::start("off", None);
    let dir = e.root.join("home").join("ASSIST E2E");
    song(&dir);
    let mut c = e.connect();
    c.open(&dir);
    for name in ["read_project", "measure", "propose_ops"] {
        let (ok, v) = c.tool(name, &json!({}), "mcp");
        assert!(!ok, "{name}");
        assert!(v.as_str().unwrap().contains("ASSIST is off"));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(e.threads().iter().all(|t| t != "nirudaw-assist"));
    // settings.json was never written for ASSIST.
    let s = std::fs::read_to_string(e.root.join("config/settings.json")).unwrap_or_default();
    assert!(!s.contains("assist"), "{s}");
    // nirudaw mcp says so too, over MCP.
    let out = mcp(
        &e,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"read_project","arguments":{}}}),
        ],
    );
    assert_eq!(out[0]["result"]["isError"], true);
    assert!(out[0]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("ASSIST is off"));
}

/// Run `nirudaw mcp` with these messages: the answers.
fn mcp(e: &Engine, msgs: &[Value]) -> Vec<Value> {
    mcp_with(e, &[], msgs)
}

fn mcp_with(e: &Engine, args: &[&str], msgs: &[Value]) -> Vec<Value> {
    let mut a = vec!["mcp"];
    a.extend_from_slice(args);
    let mut child = e
        .command(&a)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for m in msgs {
        writeln!(stdin, "{m}").unwrap();
    }
    drop(stdin);
    let out = BufReader::new(child.stdout.take().unwrap());
    let v: Vec<Value> = out
        .lines()
        .map_while(Result::ok)
        .map(|l| serde_json::from_str(&l).unwrap())
        .collect();
    let _ = child.wait();
    v
}

#[test]
fn nirudaw_mcp_calls_the_running_engine_and_reads_a_folder_without_one() {
    let e = Engine::start("mcp", Some(json!({"enabled": true, "level": "step"})));
    let dir = e.root.join("home").join("ASSIST E2E");
    let p = song(&dir);
    let lead = p.tracks.iter().find(|t| t.name == "LEAD").unwrap().id;
    let mut c = e.connect();
    c.open(&dir);
    let out = mcp(
        &e,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"read_project","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"propose_ops","arguments":
                {"schema_version":1,"reason":"from an agent","ops":[{"op":"set_pan","track":lead,"pan":-0.3}]}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"no_such","arguments":{}}}),
        ],
    );
    assert_eq!(out.len(), 5, "{out:?}");
    assert_eq!(out[1]["result"]["tools"].as_array().unwrap().len(), 6);
    let rp: Value =
        serde_json::from_str(out[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(rp["tracks"].as_array().unwrap().len(), 3);
    assert!(!out[2].to_string().contains("LEAD"), "numbers only");
    assert_eq!(out[3]["result"]["isError"], false, "{}", out[3]);
    assert_eq!(out[4]["result"]["isError"], true);
    // The agent's proposal is a pending card in the panel (STEP).
    let (list, _, _) = c.cards();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].source, "mcp");
    assert_eq!(list[0].state, CardState::Pending);
    assert_eq!(c.project().track(lead).unwrap().pan, 0.0);
    // No engine: the read-only tools answer from the folder.
    drop(c);
    let mut e = e;
    let _ = e.child.kill();
    let _ = e.child.wait();
    let _ = std::fs::remove_file(&e.sock);
    let d = dir.display().to_string();
    let out = mcp_with(
        &e,
        &["--project", &d],
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"measure","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"propose_ops","arguments":{}}}),
        ],
    );
    assert_eq!(out[0]["result"]["isError"], false, "{}", out[0]);
    assert_eq!(out[1]["result"]["isError"], true);
    let out = mcp(
        &e,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"measure","arguments":{}}}),
        ],
    );
    assert_eq!(out[0]["result"]["isError"], true);
}
