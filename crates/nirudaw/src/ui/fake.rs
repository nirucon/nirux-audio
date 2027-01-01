//! A small stand-in for the engine, for the UI's tests and pictures: it
//! answers `Hello` with a project, applies Ops with an undo history and
//! tells every client, and sends a moving `Status` while "playing".
//! Run it with `cargo run --example fake_engine` (see that file).
use crate::ipc::*;
use crate::model::*;
use crate::ops::{History, Op};
use crate::tempo::TempoMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Client {
    s: UnixStream,
    framer: Framer,
}

/// The fake engine's state.
pub struct Fake {
    pub project: Project,
    pub dir: PathBuf,
    hist: History,
    version: u64,
    pub status: Status,
    clients: Vec<Client>,
    first_start: bool,
    started: Instant,
    started_beat: f64,
    export: Option<f32>,
    pub quit: bool,
    /// 1.12.1 quit: unsaved changes (an Op, `NIRUDAW_FAKE_STATE=dirty`).
    dirty: bool,
    /// `ToEngine::Quit`'s `save`, once the window sent it.
    pub quit_with: Option<bool>,
    /// 1.17 load: LOADING messages to send (ms after the first window
    /// connected, the message), as a project's open would.
    pub load_script: Vec<(u64, crate::loading::Progress)>,
    load_t0: Option<Instant>,
    /// 1.6.4 devices: `NIRUDAW_FAKE_DEVICES=split` shows a card whose
    /// input and output are two devices (a Scarlett on split PipeWire
    /// profiles); the device in use and its INPUT DEVICE.
    split: Option<(String, Option<String>)>,
    // 1.6.5 io
    /// `NIRUDAW_FAKE_DEVICES=studio`: a studio's devices and what
    /// Settings, I/O set (kept while the fake runs).
    studio: Option<Studio>,
}

// 1.6.5 io
/// The studio: the device in use, its INPUT DEVICE, each device's
/// channels.
struct Studio {
    current: String,
    input: Option<String>,
    io: std::collections::BTreeMap<String, crate::iomap::DeviceIo>,
}

/// The studio's devices with their ports (capture, playback).
fn studio_devices() -> Vec<(DeviceInfo, Vec<String>, Vec<String>)> {
    let d = |id: &str, backend: &str, ins: Vec<String>, outs: Vec<String>| {
        (
            DeviceInfo {
                id: id.into(),
                name: id.into(),
                backend: backend.into(),
                inputs: ins.len() as u32,
                outputs: outs.len() as u32,
                bluetooth: false,
                input_device: None,
            },
            ins,
            outs,
        )
    };
    let aux =
        |pre: &str, n: usize| -> Vec<String> { (0..n).map(|k| format!("{pre}_AUX{k}")).collect() };
    let lr = |pre: &str| vec![format!("{pre}_FL"), format!("{pre}_FR")];
    vec![
        d(
            "Scarlett 18i20 USB Pro",
            "jack",
            aux("capture", 18),
            aux("playback", 20),
        ),
        d(
            "UMC1820 Pro",
            "jack",
            aux("capture", 18),
            aux("playback", 20),
        ),
        d(
            "Ryzen HD Audio Controller Analog Stereo",
            "jack",
            lr("capture"),
            lr("playback"),
        ),
        d(
            "HD-Audio Generic: HDMI 0 (ALSA)",
            "alsa",
            Vec::new(),
            vec!["L".into(), "R".into()],
        ),
        d(
            "System default (ALSA)",
            "alsa",
            vec!["L".into(), "R".into()],
            vec!["L".into(), "R".into()],
        ),
    ]
}

/// A studio as it looks after naming: the 18i20's inputs and outputs.
fn studio_io() -> std::collections::BTreeMap<String, crate::iomap::DeviceIo> {
    use crate::iomap::{DeviceIo, IoChange};
    let mut io = DeviceIo::default();
    let name = |input: bool, ch: u16, n: &str| IoChange::Name {
        input,
        ch,
        name: n.into(),
    };
    let pair = |input: bool, ch: u16| IoChange::Stereo {
        input,
        ch,
        on: true,
    };
    for c in [
        name(true, 0, "VOCAL MIC"),
        name(true, 1, "GUITAR DI"),
        pair(true, 2),
        name(true, 2, "SYNTH"),
        name(true, 4, "KICK"),
        name(true, 5, "SNARE"),
        pair(true, 6),
        name(true, 6, "OVERHEADS"),
        IoChange::Hidden {
            input: true,
            ch: 16,
            hidden: true,
        },
        IoChange::Hidden {
            input: true,
            ch: 17,
            hidden: true,
        },
        pair(false, 0),
        name(false, 0, "MONITORS"),
        pair(false, 2),
        name(false, 2, "PHONES"),
        pair(false, 4),
        name(false, 4, "PHONES 2"),
    ] {
        let n = if c.input() { 18 } else { 20 };
        io.apply(&c, n);
    }
    [("Scarlett 18i20 USB Pro".to_string(), io)].into()
}

/// 1.6.4 devices: the split card's devices (JACK).
fn split_devices() -> Vec<DeviceInfo> {
    let d = |id: &str, inputs, outputs| DeviceInfo {
        id: id.into(),
        name: id.into(),
        backend: "jack".into(),
        inputs,
        outputs,
        bluetooth: false,
        input_device: None,
    };
    vec![
        d("Scarlett 4i4 USB Analog Surround 4.0", 0, 4),
        d("Scarlett 4i4 USB Pro", 4, 0),
        d("Scarlett 4i4 USB Analog Stereo", 2, 0),
        d("Built-in Audio Analog Stereo", 2, 2),
    ]
}

/// A 32-bit float WAV with a decaying chord, for waveforms.
pub fn write_test_wav(path: &Path, seconds: f32, rate: u32, freq: f32) -> std::io::Result<()> {
    let frames = (seconds * rate as f32) as usize;
    let mut data = Vec::with_capacity(frames * 8);
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        let beat = (t * 2.0).fract();
        let env = (-beat * 4.0).exp() * 0.6 + 0.08;
        let v = env
            * ((t * freq * std::f32::consts::TAU).sin() * 0.6
                + (t * freq * 1.5 * std::f32::consts::TAU).sin() * 0.3);
        for ch in 0..2 {
            let x = if ch == 0 { v } else { v * 0.8 };
            data.extend_from_slice(&x.to_le_bytes());
        }
    }
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 8).to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, b)
}

fn midi_clip(id: u32, start: f64, len: f64, name: &str, notes: Vec<Note>) -> Arc<Clip> {
    Arc::new(Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id,
        start,
        name: name.into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![MidiTake {
                notes,
                cc: Vec::new(),
            }],
        },
    })
}

/// A project from a template (the fake engine's own, close to the real
/// templates), with a few clips so the views have something to show.
pub fn template(t: Template, name: &str, dir: &Path, demo: bool) -> Project {
    let mut p = Project::new(name);
    let mut h = History::default();
    let mut add = |p: &mut Project, op: Op| {
        let _ = h.apply(p, &op);
    };
    let inst = |name: &str, plugin: &str| Op::AddTrack {
        kind: TrackKind::Instrument,
        name: name.into(),
        plugin: Some(plugin.into()),
        index: None,
    };
    let bus = |name: &str, plugin: &str| Op::AddTrack {
        kind: TrackKind::Bus,
        name: name.into(),
        plugin: Some(plugin.into()),
        index: None,
    };
    match t {
        Template::Empty => {}
        Template::SynthAndAudio => {
            add(&mut p, inst("SYNTH", "nirusynth"));
            add(
                &mut p,
                Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: "AUDIO".into(),
                    plugin: None,
                    index: None,
                },
            );
        }
        Template::Ensamverk => {
            p.time.tempo[0].bpm = 72.0;
            for (n, pl) in [
                ("DRONE", "nirudrone"),
                ("MELODY", "nirusvartsynth"),
                ("PULSE", "nirupulse"),
                ("TEXTURE", "nirusoundscapes"),
            ] {
                add(&mut p, inst(n, pl));
            }
            for (n, pl) in [
                ("ROOM", "niruspace"),
                ("TAPE", "nirudelay"),
                ("GRID", "nirudelay"),
                ("DIRT", "nirudist"),
            ] {
                add(&mut p, bus(n, pl));
            }
            let room = p.tracks.iter().find(|t| t.name == "ROOM").map(|t| t.id);
            let ids: Vec<u32> = p
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Instrument)
                .map(|t| t.id)
                .collect();
            if let Some(room) = room {
                for id in ids {
                    add(
                        &mut p,
                        Op::AddSend {
                            track: id,
                            to: room,
                            level_db: -12.0,
                            pre: false,
                        },
                    );
                }
            }
            let mut parts = Vec::new();
            for (i, n) in ["INTRO", "BUILD", "CORE", "DECAY"].iter().enumerate() {
                parts.push(Part {
                    id: p.new_id(),
                    name: (*n).into(),
                    start: i as f64 * 32.0,
                    end: (i + 1) as f64 * 32.0,
                    hold: true,
                    change: Change::Bar,
                    fade_ms: 0,
                    color: i as u8,
                });
            }
            // Part morphing: BUILD glides into its mix over four bars,
            // CORE over two.
            let snap = |p: &Project, db: f32| Snapshot {
                tracks: p
                    .tracks
                    .iter()
                    .map(|t| SnapTrack {
                        id: t.id,
                        volume_db: t.volume_db + db,
                        pan: t.pan,
                        sends: t.sends.iter().map(|s| s.level_db + db).collect(),
                    })
                    .collect(),
                params: Vec::new(),
            };
            p.scenes = vec![
                PartScene {
                    part: parts[1].id,
                    morph_bars: 4,
                    snap: Some(snap(&p, -3.0)),
                },
                PartScene {
                    part: parts[2].id,
                    morph_bars: 2,
                    snap: Some(snap(&p, 0.0)),
                },
            ];
            p.parts = parts;
        }
    }
    if demo {
        add_demo_clips(&mut p, dir);
    }
    p
}

/// MIDI clips on instrument tracks and an audio clip on the first audio
/// track (with a WAV in `dir/media`).
fn add_demo_clips(p: &mut Project, dir: &Path) {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let n = p.tracks.len();
    for i in 0..n {
        let kind = p.tracks[i].kind;
        let id = p.new_id();
        let clip = match kind {
            TrackKind::Instrument => {
                let base = [38u8, 62, 50, 74][i % 4];
                let notes: Vec<Note> = (0..16)
                    .map(|k| {
                        let key = base + [0u8, 3, 7, 10, 12, 7, 5, 3][k % 8];
                        Note(k as f64, 0.75, key, 70 + (k as u8 * 3) % 50, 0)
                    })
                    .collect();
                midi_clip(id, (i % 2) as f64 * 8.0, 16.0, "phrase", notes)
            }
            TrackKind::Audio => {
                let file = "media/fake-take-1.wav".to_string();
                let secs = 12.0;
                let _ = write_test_wav(&dir.join(&file), secs, p.sample_rate, 110.0);
                let file2 = "media/fake-take-2.wav".to_string();
                let _ = write_test_wav(&dir.join(&file2), secs, p.sample_rate, 165.0);
                let frames = (secs * p.sample_rate as f32) as u64;
                let start = 4.0;
                let _ = tm.beat_to_sample(start);
                Arc::new(Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id,
                    start,
                    name: "take".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Audio {
                        frames,
                        takes: vec![
                            AudioTake { file, src: 0 },
                            AudioTake {
                                file: file2,
                                src: 0,
                            },
                        ],
                        fade_in: 4800,
                        fade_out: 24000,
                        gain_db: 0.0,
                        fade_curve: 0,
                        looped: None,
                        ext: Default::default(),
                    },
                })
            }
            TrackKind::Bus | TrackKind::Vca => continue,
        };
        Arc::make_mut(&mut p.tracks[i]).clips.push(clip);
    }
    // A volume automation lane on the first track.
    if let Some(t) = p.tracks.first_mut() {
        Arc::make_mut(t).automation.push(Lane {
            target: Target::Volume,
            points: vec![(0.0, -12.0), (8.0, 0.0), (24.0, -6.0)],
            on: true,
        });
    }
    let id = p.new_id();
    p.markers.push(Marker {
        color: None,
        id,
        name: "VERSE".into(),
        beat: 16.0,
    });
}

impl Fake {
    pub fn new(dir: &Path, template_: Template, first_start: bool) -> Fake {
        let project = template(template_, "Fake 01", dir, true);
        // 1.12.1 quit: `NIRUDAW_FAKE_STATE=dirty,recording,live` (any of
        // them) starts with unsaved changes, recording, playing in Live.
        let state = std::env::var("NIRUDAW_FAKE_STATE").unwrap_or_default();
        let mut f = Fake {
            project,
            dir: dir.to_path_buf(),
            hist: History::default(),
            version: 1,
            status: Status {
                device: "FAKE 48 kHz 256".into(),
                rate: 48000,
                buffer: 256,
                ..Status::default()
            },
            clients: Vec::new(),
            dirty: false,
            quit_with: None,
            load_script: Vec::new(),
            load_t0: None,
            first_start,
            started: Instant::now(),
            started_beat: 0.0,
            export: None,
            quit: false,
            split: (std::env::var("NIRUDAW_FAKE_DEVICES").as_deref() == Ok("split"))
                .then(|| ("Scarlett 4i4 USB Analog Surround 4.0".to_string(), None)),
            studio: (std::env::var("NIRUDAW_FAKE_DEVICES").as_deref() == Ok("studio")).then(|| {
                Studio {
                    current: "Scarlett 18i20 USB Pro".into(),
                    input: None,
                    io: studio_io(),
                }
            }),
        };
        f.set_state(&state);
        f
    }

    /// 1.12.1 quit: `dirty`, `recording`, `live` (any of them, comma
    /// separated): unsaved changes, recording, playing in Live.
    pub fn set_state(&mut self, state: &str) {
        let has = |w: &str| state.split(',').any(|x| x.trim() == w);
        self.dirty |= has("dirty");
        self.status.recording |= has("recording");
        self.status.live |= has("live");
        self.status.playing |= has("recording") || has("live");
    }

    // 1.6.5 io
    /// The studio's list and the device in use.
    fn studio_msg(&self) -> Option<FromEngine> {
        let st = self.studio.as_ref()?;
        let list: Vec<DeviceInfo> = studio_devices().into_iter().map(|d| d.0).collect();
        let mut cur = list.iter().find(|d| d.id == st.current)?.clone();
        if let Some(i) = st
            .input
            .as_ref()
            .and_then(|i| list.iter().find(|d| &d.id == i))
        {
            cur.inputs = i.inputs;
            cur.input_device = Some(i.id.clone());
        }
        Some(FromEngine::Devices {
            list,
            current: Some(cur),
            first_start: false,
        })
    }

    /// The studio's device in use as Settings, I/O shows it.
    fn studio_io_msg(&self) -> Option<FromEngine> {
        let st = self.studio.as_ref()?;
        let all = studio_devices();
        let out = all.iter().find(|d| d.0.id == st.current)?;
        let inp = st
            .input
            .as_ref()
            .and_then(|i| all.iter().find(|d| &d.0.id == i))
            .unwrap_or(out);
        let io = |id: &str| st.io.get(id).cloned().unwrap_or_default();
        let in_name = if inp.1.is_empty() {
            ""
        } else {
            inp.0.name.as_str()
        };
        Some(FromEngine::Io {
            view: Some(crate::iomap::IoView::new(
                in_name,
                &inp.1,
                &io(&inp.0.id),
                &out.0.name,
                &out.2,
                &io(&out.0.id),
            )),
        })
    }

    /// 1.6.4 devices: the split card's list and the device in use, as
    /// the engine tells them (the inputs counted from the INPUT DEVICE).
    fn split_msg(&self) -> Option<FromEngine> {
        let (id, input) = self.split.as_ref()?;
        let list = split_devices();
        let mut cur = list.iter().find(|d| &d.id == id)?.clone();
        if let Some(i) = input
            .as_ref()
            .and_then(|i| list.iter().find(|d| &d.id == i))
        {
            cur.inputs = i.inputs;
            cur.input_device = Some(i.id.clone());
        }
        Some(FromEngine::Devices {
            list,
            current: Some(cur),
            first_start: false,
        })
    }

    fn broadcast(&mut self, m: &FromEngine) {
        self.clients.retain_mut(|c| send(&mut c.s, m).is_ok());
    }

    fn project_msg(&self) -> FromEngine {
        FromEngine::Project {
            project: self.project.clone(),
            dir: self.dir.clone(),
            version: self.version,
            can_undo: self.hist.can_undo(),
            can_redo: self.hist.can_redo(),
            dirty: self.dirty,
        }
    }

    fn tm(&self) -> TempoMap {
        TempoMap::new(&self.project.time, self.project.sample_rate)
    }

    fn beat_now(&self) -> f64 {
        if !self.status.playing {
            return self.status.beat;
        }
        let tm = self.tm();
        let s0 = tm.beat_to_secs(self.started_beat);
        let mut b = tm.secs_to_beat(s0 + self.started.elapsed().as_secs_f64());
        let lp = self.project.looping;
        if lp.on && lp.end > lp.start && b >= lp.end {
            b = lp.start + (b - lp.start) % (lp.end - lp.start);
        }
        b
    }

    fn locate(&mut self, beat: f64) {
        self.status.beat = beat.max(0.0);
        self.started = Instant::now();
        self.started_beat = self.status.beat;
    }

    fn handle(&mut self, who: usize, m: ToEngine) {
        match m {
            ToEngine::Hello { .. } => {
                let p = self.project_msg();
                // 1.6.5 io
                if let Some(io) = self.studio_io_msg() {
                    if let Some(c) = self.clients.get_mut(who) {
                        let _ = send(&mut c.s, &io);
                    }
                }
                let d = match self.split_msg().or_else(|| self.studio_msg()) {
                    Some(m) => m,
                    None => FromEngine::Devices {
                        list: vec![
                            DeviceInfo {
                                id: "system".into(),
                                name: "Built-in audio".into(),
                                backend: "alsa".into(),
                                inputs: 2,
                                outputs: 2,
                                bluetooth: false,
                                input_device: None,
                            },
                            DeviceInfo {
                                id: "UMC1820".into(),
                                name: "UMC1820".into(),
                                backend: "jack".into(),
                                inputs: 8,
                                outputs: 10,
                                bluetooth: false,
                                input_device: None,
                            },
                            DeviceInfo {
                                id: "bluez".into(),
                                name: "WH-1000XM4".into(),
                                backend: "alsa".into(),
                                inputs: 0,
                                outputs: 2,
                                bluetooth: true,
                                input_device: None,
                            },
                        ],
                        current: None,
                        first_start: self.first_start,
                    },
                };
                let st = FromEngine::Status {
                    status: self.status.clone(),
                };
                if let Some(c) = self.clients.get_mut(who) {
                    let _ = send(&mut c.s, &p);
                    let _ = send(&mut c.s, &d);
                    let _ = send(&mut c.s, &st);
                }
            }
            ToEngine::Op { op } => match self.hist.apply(&mut self.project, &op) {
                Ok(()) => {
                    self.version += 1;
                    self.dirty |= op.undoable();
                    let m = FromEngine::Applied {
                        op,
                        version: self.version,
                        can_undo: self.hist.can_undo(),
                        can_redo: self.hist.can_redo(),
                    };
                    self.broadcast(&m);
                }
                Err(e) => self.say(&e, true),
            },
            // 1.16 drumlayers: KIT TO TRACKS as the engine does it (one
            // batch, one undo step).
            ToEngine::KitToTracks { track, split, map } => {
                use crate::drumkit::totracks;
                let made = self
                    .project
                    .track(track)
                    .cloned()
                    .ok_or_else(|| "no such track".to_string())
                    .and_then(|t| totracks::plan(&t, &self.dir, map.as_deref()))
                    .and_then(|plan| totracks::ops(&self.project, track, &plan, split));
                match made {
                    Ok(op) => self.handle(who, ToEngine::Op { op }),
                    Err(e) => self.say(&format!("Kit to tracks: {e}"), true),
                }
            }
            // 1.16 drums2: KIT OUTPUTS and UNBAKE as the engine does them;
            // BAKE needs the engine's renderer.
            ToEngine::KitOutputs { track, all } => {
                match crate::drumkit::outputs::ops_for(&self.project, track, None, all) {
                    Ok(op) => self.handle(who, ToEngine::Op { op }),
                    Err(e) => self.say(&format!("Kit outputs: {e}"), true),
                }
            }
            ToEngine::Unbake { tracks } => {
                let all: Vec<u32> = tracks
                    .iter()
                    .flat_map(|id| crate::drumkit::bake::unbake_targets(&self.project, *id))
                    .collect();
                match crate::drumkit::bake::unbake_ops(&self.project, &all) {
                    Ok(op) => self.handle(who, ToEngine::Op { op }),
                    Err(e) => self.say(&format!("Unbake: {e}"), true),
                }
            }
            ToEngine::Bake { .. } | ToEngine::BakeDrums { .. } => {
                self.say("Bake renders in the engine", true)
            }
            // 1.17: as the engine does them (no plugin states to flush).
            ToEngine::UnbakeAll => {
                let all = crate::drumkit::bake::all_baked(&self.project);
                match crate::drumkit::bake::unbake_ops(&self.project, &all) {
                    Ok(op) => self.handle(who, ToEngine::Op { op }),
                    Err(e) => self.say(&format!("Unbake: {e}"), true),
                }
            }
            ToEngine::StoreMix { slot, name, note } => {
                let op = crate::mixversions::store_op(
                    &self.project,
                    slot,
                    name.as_deref(),
                    note.as_deref(),
                );
                self.handle(who, ToEngine::Op { op })
            }
            ToEngine::RecallMix { slot } => {
                match crate::mixversions::recall_op(&self.project, slot) {
                    Ok(op) => self.handle(who, ToEngine::Op { op }),
                    Err(e) => self.say(&e, true),
                }
            }
            ToEngine::Undo | ToEngine::Redo => {
                let what = if m == ToEngine::Undo {
                    self.hist.undo(&mut self.project)
                } else {
                    self.hist.redo(&mut self.project)
                };
                if let Some(w) = what {
                    self.version += 1;
                    let p = self.project_msg();
                    self.broadcast(&p);
                    self.say(
                        &format!("{}: {w}", if m == ToEngine::Undo { "Undo" } else { "Redo" }),
                        false,
                    );
                }
            }
            ToEngine::Transport { cmd } => {
                let now = self.beat_now();
                match cmd {
                    TransportCmd::Play => {
                        self.locate(now);
                        self.status.playing = true;
                    }
                    TransportCmd::Stop => {
                        self.status.beat = now;
                        self.status.playing = false;
                        self.status.recording = false;
                    }
                    TransportCmd::Toggle => {
                        self.locate(now);
                        self.status.playing = !self.status.playing;
                        if !self.status.playing {
                            self.status.recording = false;
                        }
                    }
                    TransportCmd::Record
                    | TransportCmd::RecordOrRetake
                    | TransportCmd::KeepAndRecord => {
                        self.locate(now);
                        self.status.playing = true;
                        self.status.recording = true;
                    }
                    TransportCmd::StopRecord | TransportCmd::Retake => {
                        self.status.recording = false;
                    }
                    TransportCmd::Rehearse => {
                        self.locate(now);
                        self.status.playing = true;
                        self.status.rehearsing = true;
                    }
                    TransportCmd::Locate { beat } => self.locate(beat),
                    TransportCmd::Start => self.locate(0.0),
                    TransportCmd::End => {
                        let tm = self.tm();
                        let e = self.project.end_beat(&tm);
                        self.locate(e);
                    }
                    TransportCmd::Nudge { by } => {
                        let tm = self.tm();
                        self.locate(now + by * tm.bar_len(now));
                    }
                }
                self.send_status();
            }
            ToEngine::AutoWrite { on } => {
                self.status.auto_write = on;
                self.send_status();
            }
            ToEngine::AutoMode { mode } => {
                self.status.auto_mode = mode;
                self.status.auto_write = mode != AutoMode::Off;
                self.send_status();
            }
            ToEngine::ListProjects => {
                let list = vec![
                    ProjectInfo {
                        name: self.project.name.clone(),
                        dir: self.dir.clone(),
                        modified: 1_766_300_000,
                        autosave: false,
                    },
                    ProjectInfo {
                        name: "Ensamverk 01".into(),
                        dir: self.dir.join("../Ensamverk 01"),
                        modified: 1_766_200_000,
                        autosave: true,
                    },
                    ProjectInfo {
                        name: "Night drive".into(),
                        dir: self.dir.join("../Night drive"),
                        modified: 1_765_000_000,
                        autosave: false,
                    },
                ];
                self.broadcast(&FromEngine::Projects { list });
            }
            ToEngine::New { name, template: t } => {
                self.project = template(t, &name, &self.dir, false);
                self.hist.clear();
                self.version += 1;
                let p = self.project_msg();
                self.broadcast(&p);
                self.say(&format!("New project {name}"), false);
            }
            ToEngine::Open { dir, autosave } => {
                self.say(
                    &format!(
                        "fake engine: would open {}{}",
                        dir.display(),
                        if autosave { " (autosave)" } else { "" }
                    ),
                    false,
                );
            }
            ToEngine::Save => {
                self.dirty = false;
                println!("fake engine: saved");
                self.say("Saved", false);
            }
            // 1.6.5 io: the studio's outputs (for Settings, OUTPUTS).
            ToEngine::Outputs if self.studio.is_some() => {
                let n = self
                    .studio_msg()
                    .and_then(|m| match m {
                        FromEngine::Devices {
                            current: Some(c), ..
                        } => Some(c.outputs),
                        _ => None,
                    })
                    .unwrap_or(2);
                let info = crate::outs::OutputsInfo {
                    outputs: n,
                    aux: true,
                    cue: (n >= 4).then_some((2, 3)),
                    outs: Default::default(),
                };
                self.broadcast(&FromEngine::Outputs { info });
            }
            // 1.6.5 io
            ToEngine::SetIo { change } => {
                let count = self.studio_io_msg().and_then(|m| match m {
                    FromEngine::Io { view: Some(v) } => Some(v),
                    _ => None,
                });
                if let (Some(st), Some(v)) = (self.studio.as_mut(), count) {
                    let id = if change.input() {
                        st.input.clone().unwrap_or_else(|| st.current.clone())
                    } else {
                        st.current.clone()
                    };
                    let n = v.count(change.input());
                    st.io.entry(id).or_default().apply(&change, n);
                    if let Some(io) = self.studio_io_msg() {
                        self.broadcast(&io);
                    }
                }
            }
            ToEngine::Devices => {
                self.first_start = false;
                self.handle_devices();
            }
            ToEngine::OpenDevice { choice } => {
                self.first_start = false;
                if let Some((id, input)) = self.split.as_mut() {
                    *id = choice.id.clone();
                    if let Some(i) = choice.input.as_ref() {
                        *input = Some(i.clone()).filter(|i| !i.is_empty());
                    }
                }
                // 1.6.5 io
                if let Some(st) = self.studio.as_mut() {
                    if st.current != choice.id {
                        st.input = None;
                    }
                    st.current = choice.id.clone();
                    if let Some(i) = choice.input.as_ref() {
                        st.input = Some(i.clone()).filter(|i| !i.is_empty());
                    }
                }
                self.status.device =
                    format!("{} 48 kHz {}", choice.id, choice.buffer.unwrap_or(256));
                self.handle_devices();
                self.send_status();
            }
            ToEngine::Export { .. } => {
                self.export = Some(0.0);
            }
            ToEngine::Panic => self.say("Panic: all notes off", false),
            ToEngine::Bye { quit } => {
                if quit {
                    self.quit = true;
                }
            }
            // 1.12.1 quit: what a test of the window reads on stdout.
            ToEngine::Quit { save } => {
                println!(
                    "fake engine: quit, {}",
                    match (save, self.dirty) {
                        (true, true) => "saved",
                        (_, true) => "autosaved",
                        _ => "nothing to save",
                    }
                );
                self.quit_with = Some(save);
                self.quit = true;
            }
            ToEngine::Import { path, track, beat } => {
                self.say(
                    &format!(
                        "fake engine: import {} to track {track} at {beat:.2}",
                        path.display()
                    ),
                    false,
                );
            }
            ToEngine::Mirror {
                cmd: MirrorCmd::Discover,
            } => {
                let list = vec![MirrorPeer {
                    name: "Ensamverk 01".into(),
                    host: "stage-laptop".into(),
                    addr: "192.168.1.20:47691".into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                }];
                self.broadcast(&FromEngine::Peers { list });
            }
            other => {
                let t = serde_json::to_value(&other)
                    .ok()
                    .and_then(|v| v.get("t").and_then(|t| t.as_str()).map(String::from))
                    .unwrap_or_default();
                self.say(&format!("fake engine: {t}"), false);
            }
        }
    }

    fn handle_devices(&mut self) {
        if let Some(m) = self.split_msg() {
            self.broadcast(&m);
            return;
        }
        // 1.6.5 io
        if let Some(m) = self.studio_msg() {
            self.broadcast(&m);
            if let Some(io) = self.studio_io_msg() {
                self.broadcast(&io);
            }
            return;
        }
        let m = FromEngine::Devices {
            list: vec![DeviceInfo {
                id: "system".into(),
                name: "Built-in audio".into(),
                backend: "alsa".into(),
                inputs: 2,
                outputs: 2,
                bluetooth: false,
                input_device: None,
            }],
            current: Some(DeviceInfo {
                id: "system".into(),
                name: "Built-in audio".into(),
                backend: "alsa".into(),
                inputs: 2,
                outputs: 2,
                bluetooth: false,
                input_device: None,
            }),
            first_start: self.first_start,
        };
        self.broadcast(&m);
    }

    fn say(&mut self, text: &str, error: bool) {
        self.broadcast(&FromEngine::Message {
            text: text.into(),
            error,
        });
    }

    fn send_status(&mut self) {
        self.status.beat = self.beat_now();
        let t = self.started.elapsed().as_secs_f32();
        let moving = self.status.playing;
        self.status.meters = self
            .project
            .tracks
            .iter()
            .enumerate()
            .map(|(i, tr)| {
                let v = if moving {
                    (0.25 + 0.2 * (t * (1.3 + i as f32 * 0.7)).sin().abs())
                        * (1.0 - i as f32 * 0.06)
                } else {
                    0.0
                };
                TrackMeter {
                    id: tr.id,
                    l: v,
                    r: v * 0.9,
                    input: 0.0,
                    gr: v * 6.0,
                    harm: -40.0 + v * 20.0,
                }
            })
            .collect();
        let m = if moving {
            0.5 + 0.3 * (t * 2.1).sin().abs()
        } else {
            0.0
        };
        self.status.master = [m, m * 0.95];
        self.status.true_peak = m * 1.05;
        self.status.lufs_m = if moving {
            -14.0 + 3.0 * (t * 0.9).sin()
        } else {
            -70.0
        };
        self.status.lufs_s = if moving { -15.0 } else { -70.0 };
        self.status.lufs_i = if moving { -16.2 } else { self.status.lufs_i };
        self.status.cpu = if moving { 0.07 } else { 0.01 };
        // 1.6.5 ui: NIRUDAW_FAKE_PERF=1 fills the CPU popover's details
        // (screenshots only): one core at 30 %, seven workers waiting, the
        // first tracks and effects as the heaviest.
        if std::env::var("NIRUDAW_FAKE_PERF").is_ok() {
            self.status.cpu = 0.31;
            self.status.cpu_peak = 0.38;
            self.status.tracks_load = 0.30;
            self.status.dsp_ready = 7;
            self.status.engine_cpu = 6.4;
            self.status.heavy = self
                .project
                .tracks
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, t)| (t.id, 4.2 - i as f32 * 1.1))
                .collect();
            self.status.heavy_fx = self
                .project
                .tracks
                .iter()
                .flat_map(|t| t.fx.iter().chain(t.instrument.iter()))
                .filter(|s| s.plugin != "nirustrip")
                .take(3)
                .enumerate()
                .map(|(i, s)| (s.id, 3.1 - i as f32 * 0.8))
                .collect();
        }
        if self.status.recording {
            self.status.rec_seconds += 1.0 / 30.0;
        }
        let st = FromEngine::Status {
            status: self.status.clone(),
        };
        self.broadcast(&st);
    }

    /// Run until a client says `Bye{quit:true}`.
    pub fn serve(self, path: &Path) -> std::io::Result<()> {
        self.run(path).map(|_| ())
    }

    /// 1.12.1 quit: as `serve`, giving the fake back at the end (what the
    /// window asked for: `quit_with`).
    pub fn run(mut self, path: &Path) -> std::io::Result<Fake> {
        let _ = std::fs::remove_file(path);
        let l = UnixListener::bind(path)?;
        l.set_nonblocking(true)?;
        let mut last_status = Instant::now();
        let mut was_playing = false;
        while !self.quit {
            while let Ok((s, _)) = l.accept() {
                let _ = s.set_nonblocking(true);
                self.clients.push(Client {
                    s,
                    framer: Framer::default(),
                });
                self.load_t0.get_or_insert_with(Instant::now);
            }
            // 1.17 load
            if let Some(t0) = self.load_t0 {
                let ms = t0.elapsed().as_millis() as u64;
                while self.load_script.first().is_some_and(|(at, _)| *at <= ms) {
                    let (_, p) = self.load_script.remove(0);
                    self.broadcast(&FromEngine::Loading { p });
                }
            }
            let mut msgs = Vec::new();
            let mut gone = Vec::new();
            for (i, c) in self.clients.iter_mut().enumerate() {
                if c.framer.fill(&mut c.s).is_err() {
                    gone.push(i);
                }
                while let Some(Ok(m)) = c.framer.next::<ToEngine>() {
                    msgs.push((i, m));
                }
            }
            for (i, m) in msgs {
                self.handle(i, m);
            }
            for i in gone.into_iter().rev() {
                self.clients.remove(i);
            }
            if let Some(d) = self.export {
                let d = d + 0.04;
                self.export = if d >= 1.0 { None } else { Some(d) };
                self.broadcast(&FromEngine::Progress {
                    what: "Export mix".into(),
                    done: d.min(1.0),
                });
                if d >= 1.0 {
                    self.say("Exported to export/mix.wav", false);
                }
            }
            if (self.status.playing || was_playing)
                && last_status.elapsed() >= Duration::from_millis(33)
            {
                was_playing = self.status.playing;
                last_status = Instant::now();
                self.send_status();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = std::fs::remove_file(path);
        Ok(self)
    }
}
