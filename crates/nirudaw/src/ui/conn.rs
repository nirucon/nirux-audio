//! The UI's connection to the engine: connect (starting the engine when
//! none answers), say hello, keep a copy of the project and the last
//! status, and reconnect when the engine goes away.
use crate::ipc::{
    self, DeviceInfo, FromEngine, MirrorPeer, ProjectInfo, SetlistInfo, Status, TemplateInfo,
    TestInfo, ToEngine, VersionInfo,
};
use crate::model::Project;
use crate::ops;
use crate::tempo::TempoMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What the UI knows of the engine's state.
pub struct EngineState {
    pub project: Project,
    pub dir: PathBuf,
    pub tm: TempoMap,
    pub version: u64,
    pub can_undo: bool,
    pub can_redo: bool,
    pub dirty: bool,
    pub status: Status,
    /// The device list (list, current, first start).
    pub devices: Option<(Vec<DeviceInfo>, Option<DeviceInfo>, bool)>,
    // 1.6.5 io
    /// The device in use's channels (Settings, I/O; the IN menu).
    pub io: Option<crate::iomap::IoView>,
    pub projects: Vec<ProjectInfo>,
    /// Export progress: (what, 0..1).
    pub progress: Option<(String, f32)>,
    /// 1.11.0 export: the last RELEASE CHECK (before or after export).
    pub export_check: Option<crate::ipc::ReleaseCheck>,
    /// The last line for the status bar (text, error).
    pub message: Option<(String, bool)>,
    /// Media files whose overview changed since the UI last looked.
    pub media: Vec<String>,
    /// Mirror leaders found by the last search (None: not searched).
    pub peers: Option<Vec<MirrorPeer>>,
    /// The hardware MIDI outputs for clock, the one chosen ("" = all)
    /// and the clock mode (None: not asked).
    pub clock_ports: Option<(Vec<String>, String, String)>,
    /// MIDI clock in: (the MIDI inputs, the port filter, "off"/"follow").
    pub clock_in: Option<(Vec<String>, String, String)>,
    /// A project arrived (whole) since the UI last looked.
    pub new_project: bool,
    /// A counter that grows with every message.
    pub counter: u64,
    /// The recording in progress (the clips that grow on screen).
    pub rec: super::reclive::LiveTakes,
    /// The controls learned: (action name, what it listens to).
    pub bindings: Vec<(String, String)>,
    pub pads_live: bool,
    /// Seconds audio retro capture keeps (0: off).
    pub retro_secs: u32,
    /// The artist of MP3 exports (settings.json).
    pub artist: String,
    // 1.20 recover
    /// The second copy's folder (settings.json `second_copy`).
    pub second_copy: Option<String>,
    /// RECOVER n TAKES: the takes offered (a new list opens the dialog).
    pub recover: Option<Vec<crate::recjournal::Offer>>,
    // 1.20 free time
    /// A FREE TIME take on the guide: TEMPO FROM PLAYING opens on it.
    pub free_take: Option<u32>,
    /// 1.6.0 assist-tools: ASSIST's cards and tool answers.
    pub assist: crate::assist::wire::Inbox,
    /// Keys a controller pressed (`FromEngine::Key`), for the window.
    pub keys_in: Vec<String>,
    /// The plugin windows open (slot ids).
    pub editors: Vec<u32>,
    /// Notes played on MIDI inputs for step input (key, velocity; 0 off).
    pub notes_in: Vec<(u8, u8)>,
    /// The hardware test page's values.
    pub test: Option<TestInfo>,
    /// The project's versions and the engine's clock (None: not asked).
    pub versions: Option<(Vec<VersionInfo>, u64)>,
    /// The undo steps (oldest first) and redo steps (next first).
    pub history: Option<(Vec<String>, Vec<String>)>,
    pub templates: Option<Vec<TemplateInfo>>,
    /// The setlist (Live).
    pub setlist: SetlistInfo,
    // 1.5.0 left
    /// The DISK report (None: not asked).
    pub disk: Option<crate::mediatools::DiskReport>,
    // 1.5.0 loop
    /// The loopback test (None: not asked yet).
    pub loopback: Option<crate::loopback::LoopbackState>,
    // 1.9.0 hw
    /// The hardware inserts on the device, and a real-time render.
    pub hw: crate::ipc::HwState,
    // 1.5.1 di
    /// SOUNDCHECK's last state (None: none asked).
    pub soundcheck: Option<crate::soundcheck::State>,
    // 1.20 refs
    /// COMPARE's last measurements (None: not open since the start).
    pub compare: Option<crate::ipc::CompareData>,
    // 1.6.1 outs
    /// The device's places for the cue mixes and speakers.
    pub outputs: Option<crate::outs::OutputsInfo>,
    // 1.17 drums
    /// A kit change left notes silent: (track, how many, the kit it had),
    /// offered as FIT TO KIT? in the status line.
    pub kit_notice: Option<(u32, usize, std::collections::BTreeMap<u8, String>)>,
    // 1.17 load
    /// The project's load as the engine told it, and when READY came (the
    /// overlay fades out after it).
    pub loading: Option<crate::ui::loadui::Load>,
}

impl Default for EngineState {
    fn default() -> Self {
        let project = Project::new("");
        let tm = TempoMap::new(&project.time, project.sample_rate);
        EngineState {
            project,
            dir: PathBuf::new(),
            tm,
            version: 0,
            can_undo: false,
            can_redo: false,
            dirty: false,
            status: Status::default(),
            devices: None,
            io: None,
            projects: Vec::new(),
            progress: None,
            export_check: None,
            message: None,
            media: Vec::new(),
            peers: None,
            clock_ports: None,
            clock_in: None,
            new_project: false,
            counter: 0,
            rec: Default::default(),
            bindings: Vec::new(),
            pads_live: false,
            retro_secs: 120,
            artist: String::new(),
            second_copy: None,
            recover: None,
            free_take: None,
            assist: Default::default(),
            keys_in: Vec::new(),
            editors: Vec::new(),
            notes_in: Vec::new(),
            test: None,
            versions: None,
            history: None,
            templates: None,
            setlist: SetlistInfo::default(),
            disk: None,
            loopback: None,
            hw: Default::default(),
            soundcheck: None,
            compare: None,
            outputs: None,
            kit_notice: None,
            loading: None,
        }
    }
}

/// What a batch of messages changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// The project (whole or an Op).
    pub project: bool,
    pub status: bool,
    /// Devices, project list, progress, messages, media.
    pub other: bool,
    /// The connection came or went.
    pub link: bool,
}

impl Changed {
    pub fn any(&self) -> bool {
        self.project || self.status || self.other || self.link
    }
}

impl EngineState {
    /// Take one message from the engine.
    pub fn take(&mut self, msg: FromEngine, ch: &mut Changed) {
        self.counter += 1;
        match msg {
            FromEngine::Assist { ev } => {
                self.assist.take(ev);
                ch.other = true;
            }
            // 1.17 load
            FromEngine::Loading { p } => {
                crate::ui::loadui::take(&mut self.loading, p);
                ch.other = true;
            }
            // 1.17 drums
            FromEngine::KitNotice {
                track,
                silent,
                from,
            } => {
                self.kit_notice = (silent > 0).then_some((track, silent, from));
                ch.other = true;
            }
            FromEngine::Setlist { list } => {
                self.setlist = list;
                ch.other = true;
            }
            FromEngine::Project {
                project,
                dir,
                version,
                can_undo,
                can_redo,
                dirty,
            } => {
                self.tm = TempoMap::new(&project.time, project.sample_rate);
                self.project = project;
                self.dir = dir;
                self.version = version;
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                self.dirty = dirty;
                self.new_project = true;
                // 1.17 drums: another project, or an undo: no old notice.
                self.kit_notice = None;
                ch.project = true;
            }
            FromEngine::Applied {
                op,
                version,
                can_undo,
                can_redo,
            } => {
                let time_before = (self.project.time.clone(), self.project.sample_rate);
                if let Err(e) = ops::apply(&mut self.project, &op) {
                    self.message = Some((format!("out of step with the engine: {e}"), true));
                }
                if (self.project.time.clone(), self.project.sample_rate) != time_before {
                    self.tm = TempoMap::new(&self.project.time, self.project.sample_rate);
                }
                self.version = version;
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                if op.undoable() {
                    self.dirty = true;
                }
                ch.project = true;
            }
            FromEngine::Status { status } => {
                self.status = status;
                ch.status = true;
            }
            FromEngine::Devices {
                list,
                current,
                first_start,
            } => {
                self.devices = Some((list, current, first_start));
                ch.other = true;
            }
            FromEngine::Io { view } => {
                self.io = view;
                ch.other = true;
            }
            FromEngine::Outputs { info } => {
                super::outs_ui::set_xover(info.outs.xover); // 1.20 listen
                self.outputs = Some(info);
                ch.other = true;
            }
            FromEngine::Projects { list } => {
                self.projects = list;
                ch.other = true;
            }
            FromEngine::MediaUnused { report } => {
                super::taketools::set_pending(report);
                ch.other = true;
            }
            FromEngine::Disk { report } => {
                self.disk = Some(report);
                ch.other = true;
            }
            FromEngine::Versions { list, now } => {
                self.versions = Some((list, now));
                ch.other = true;
            }
            FromEngine::History { undo, redo } => {
                self.history = Some((undo, redo));
                ch.other = true;
            }
            FromEngine::Templates { list } => {
                self.templates = Some(list);
                ch.other = true;
            }
            FromEngine::ExportCheck { check } => {
                self.export_check = Some(check);
                ch.other = true;
            }
            FromEngine::Progress { what, done } => {
                self.progress = Some((what, done));
                ch.other = true;
            }
            FromEngine::Message { text, error } => {
                if text.to_lowercase().contains("saved") {
                    self.dirty = false;
                }
                self.message = Some((text, error));
                ch.other = true;
            }
            FromEngine::Media { file } => {
                self.media.push(file);
                ch.other = true;
            }
            FromEngine::Peers { list } => {
                self.peers = Some(list);
                ch.other = true;
            }
            FromEngine::Key { id } => {
                self.keys_in.push(id);
                ch.other = true;
            }
            FromEngine::Bindings {
                list,
                pads_live,
                artist,
                retro_secs,
                second_copy,
            } => {
                self.second_copy = second_copy;
                self.bindings = list;
                self.pads_live = pads_live;
                self.retro_secs = retro_secs;
                self.artist = artist;
                ch.other = true;
            }
            // 1.20 recover
            FromEngine::Recover { offers } => {
                self.recover = Some(offers);
                ch.other = true;
            }
            // 1.20 free time
            FromEngine::FreeTimeTake { clip } => {
                self.free_take = Some(clip);
                ch.other = true;
            }
            FromEngine::Editors { open } => {
                self.editors = open;
                ch.other = true;
            }
            FromEngine::NotesIn { notes } => {
                self.notes_in.extend(notes);
                ch.other = true;
            }
            FromEngine::Test { test } => {
                self.test = Some(test);
                ch.other = true;
            }
            FromEngine::Loopback { state } => {
                self.loopback = Some(state);
                ch.other = true;
            }
            FromEngine::Hw { state } => {
                super::inserts::set_hw_state(&state);
                self.hw = state;
                ch.other = true;
            }
            FromEngine::Soundcheck { state } => {
                self.soundcheck = Some(state);
                ch.other = true;
            }
            // 1.20 refs
            FromEngine::Compare { data } => {
                self.compare = Some(data);
                ch.other = true;
            }
            FromEngine::RecLive { live } => {
                self.rec.take(live);
                ch.status = true;
            }
            FromEngine::ClockPorts {
                list,
                current,
                mode,
                inputs,
                in_current,
                in_mode,
            } => {
                self.clock_ports = Some((list, current, mode));
                self.clock_in = Some((inputs, in_current, in_mode));
                ch.other = true;
            }
        }
    }
}

/// The link to the engine.
pub struct Conn {
    stream: Option<UnixStream>,
    framer: ipc::Framer,
    pub st: EngineState,
    /// When to try to connect again (while disconnected).
    next_try: Instant,
    /// When the engine was last started by this UI.
    spawned: Option<Instant>,
    /// Start the engine when none answers.
    pub spawn: bool,
    /// Messages to send once connected.
    queue: Vec<ToEngine>,
}

/// How long to wait for a freshly started engine.
const START_WAIT: Duration = Duration::from_millis(2000);

impl Conn {
    pub fn new(spawn: bool) -> Conn {
        Conn {
            stream: None,
            framer: ipc::Framer::default(),
            st: EngineState::default(),
            next_try: Instant::now(),
            spawned: None,
            spawn,
            queue: Vec::new(),
        }
    }

    pub fn connected(&self) -> bool {
        self.stream.is_some()
    }

    /// The socket's file descriptor (for poll), when connected.
    pub fn fd(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        self.stream.as_ref().map(|s| s.as_raw_fd())
    }

    /// How long until the next connection attempt (None when connected).
    pub fn retry_in(&self) -> Option<Duration> {
        if self.stream.is_some() {
            None
        } else {
            Some(self.next_try.saturating_duration_since(Instant::now()))
        }
    }

    /// Connect (starting the engine when allowed and none answers, then
    /// waiting up to two seconds for it). True when connected.
    pub fn connect(&mut self) -> bool {
        if self.stream.is_some() {
            return true;
        }
        if Instant::now() < self.next_try {
            return false;
        }
        let path = ipc::socket_path();
        let mut s = UnixStream::connect(&path).ok();
        let may_spawn = self.spawn
            && self
                .spawned
                .is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        if s.is_none() && may_spawn {
            self.spawned = Some(Instant::now());
            if let Err(e) = start_engine() {
                self.st.message = Some((format!("cannot start the engine: {e}"), true));
            } else {
                let until = Instant::now() + START_WAIT;
                while s.is_none() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(25));
                    s = UnixStream::connect(&path).ok();
                }
            }
        }
        let Some(s) = s else {
            self.next_try = Instant::now() + Duration::from_secs(1);
            return false;
        };
        let _ = s.set_nonblocking(true);
        self.stream = Some(s);
        self.framer = ipc::Framer::default();
        let hello = ToEngine::Hello {
            version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
        };
        self.send(&hello);
        let q = std::mem::take(&mut self.queue);
        for m in q {
            self.send(&m);
        }
        self.st.message = None;
        true
    }

    /// Send a message (queued while disconnected, except transport and
    /// MIDI that would come too late).
    pub fn send(&mut self, msg: &ToEngine) {
        let Some(s) = self.stream.as_mut() else {
            if matches!(msg, ToEngine::Op { .. } | ToEngine::Save) {
                self.queue.push(msg.clone());
            }
            return;
        };
        // The socket is non-blocking: write the whole frame, waiting
        // briefly when the engine's buffer is full.
        let body = match serde_json::to_vec(msg) {
            Ok(b) => b,
            Err(_) => return,
        };
        let mut frame = Vec::with_capacity(body.len() + 4);
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        let mut at = 0;
        let until = Instant::now() + Duration::from_secs(2);
        while at < frame.len() {
            match s.write(&frame[at..]) {
                Ok(0) => break,
                Ok(n) => at += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() > until {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        if at < frame.len() {
            self.lost();
        }
    }

    fn lost(&mut self) {
        self.stream = None;
        self.next_try = Instant::now() + Duration::from_millis(500);
        self.st.status.playing = false;
        self.st.status.recording = false;
        self.st.message = Some(("the engine went away: reconnecting".into(), true));
    }

    /// Read what the engine sent.
    pub fn read(&mut self) -> Changed {
        let mut ch = Changed::default();
        let Some(s) = self.stream.as_mut() else {
            return ch;
        };
        let gone = self.framer.fill(s).is_err();
        while let Some(m) = self.framer.next::<FromEngine>() {
            match m {
                Ok(m) => self.st.take(m, &mut ch),
                Err(_) => break,
            }
        }
        if gone {
            self.lost();
            ch.link = true;
        }
        ch
    }

    /// Wait for a message (tests and start-up): up to `ms`.
    pub fn wait(&mut self, ms: u64) -> Changed {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            let ch = self.read();
            if ch.any() || Instant::now() >= until {
                return ch;
            }
            if let Some(fd) = self.fd() {
                let mut p = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
                unsafe {
                    libc::poll(&mut p, 1, left.max(1));
                }
            } else {
                return ch;
            }
        }
    }
}

/// The folder for the UI's and the engine's logs.
pub fn log_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let d = base.join("nirudaw");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Start `nirudaw --engine` detached (its own session, output to a log).
fn start_engine() -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir().join("engine.log"))
        .map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--engine")
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(err);
    // SAFETY: setsid is async-signal-safe; it only detaches the child
    // from this UI's session so it outlives the UI.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}
