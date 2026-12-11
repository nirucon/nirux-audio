//! NIRUDAMB as a standalone instrument: the same engine, patches and set
//! lists as the plugin, played from MIDI keyboards through JACK (PipeWire)
//! or ALSA, with a live view, tap tempo, MIDI clock in, a panic button,
//! full screen, recording the set to WAV and the last session restored.
//!
//!   nirudamb [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
//!            [--buffer FRAMES] [--midi all|none|"Client: Port"]
//!            [--set FILE] [--record FILE.wav] [--list-devices] [--list-midi]
use niruaudio::plugin::{load_state, new_shared, save_state, Note, Plugin, Transport};
use niruaudio::shared::{Edit, Gesture, Shared};
use nirudamb::params::*;
use nirudamb::ui::{AppAction, AppHooks, AppState, APP};
use nirudamb::NiruDamb;
use niruio::audio::{self, Backend, Device, Options, Output, Source};
use niruio::midi::{MidiIn, MidiReader, Selection};
use niruio::recorder::{RecordTap, Recorder};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BUFFERS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
const MAX_NOTES: usize = 512;

fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nirux-audio").join("nirudamb"))
}

fn music_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let m = home.join("Music");
    if m.is_dir() {
        m.join("NIRUDAMB")
    } else {
        home.join("NIRUDAMB")
    }
}

/// The app's own settings (the sound is in the session file).
#[derive(Clone, Debug)]
struct Settings {
    backend: Backend,
    device: Option<String>,
    buffer: u32,
    midi: String,
    clock_in: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            backend: Backend::Auto,
            device: None,
            buffer: 256,
            midi: "all".into(),
            clock_in: false,
        }
    }
}

impl Settings {
    fn load() -> Settings {
        let mut s = Settings::default();
        let Some(text) =
            config_dir().and_then(|d| std::fs::read_to_string(d.join("app.conf")).ok())
        else {
            return s;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim().to_string();
            match k.trim() {
                "backend" => s.backend = Backend::parse(&v).unwrap_or(Backend::Auto),
                "device" => s.device = (!v.is_empty()).then_some(v),
                "buffer" => s.buffer = v.parse().unwrap_or(256),
                "midi" => s.midi = v,
                "clock_in" => s.clock_in = v == "1",
                _ => {}
            }
        }
        s
    }

    fn save(&self) {
        let Some(d) = config_dir() else {
            return;
        };
        let _ = std::fs::create_dir_all(&d);
        let backend = match self.backend {
            Backend::Auto => "auto",
            Backend::Jack => "jack",
            Backend::Alsa => "alsa",
            Backend::Null => "null",
        };
        let text = format!(
            "# NIRUDAMB standalone settings\nbackend = {backend}\ndevice = {}\nbuffer = {}\nmidi = {}\nclock_in = {}\n",
            self.device.clone().unwrap_or_default(),
            self.buffer,
            self.midi,
            self.clock_in as u8
        );
        let tmp = d.join("app.conf.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, d.join("app.conf"));
        }
    }
}

/// Shared between the audio thread and the app.
struct Live {
    panic: AtomicBool,
    clock_in: AtomicBool,
    /// MIDI clock tempo (BPM × 1000), 0 when no clock runs.
    clock_bpm: AtomicU32,
    blocks: AtomicU64,
}

/// MIDI clock following (audio thread).
struct Clock {
    ticks: u64,
    last_ns: u64,
    period_ns: f64,
    running: bool,
}

impl Clock {
    fn tick(&mut self, t: u64) {
        if self.last_ns > 0 && t > self.last_ns {
            let d = (t - self.last_ns) as f64;
            // 24 ticks a quarter note; smooth over about a beat.
            if d < 2e8 {
                self.period_ns = if self.period_ns <= 0.0 {
                    d
                } else {
                    self.period_ns + (d - self.period_ns) * 0.08
                };
            }
        }
        self.last_ns = t;
        if self.running {
            self.ticks += 1;
        }
    }

    fn bpm(&self) -> f64 {
        if self.period_ns > 0.0 {
            60e9 / (24.0 * self.period_ns)
        } else {
            0.0
        }
    }
}

fn now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid timespec out-pointer.
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// The audio thread's state.
struct Rt {
    plugin: NiruDamb,
    shared: Arc<Shared>,
    values: Vec<f32>,
    gen: u64,
    reader: Option<MidiReader>,
    notes: Vec<Note>,
    tap: Option<RecordTap>,
    clock: Clock,
    live: Arc<Live>,
    sr: f32,
}

impl Rt {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let g = self.shared.generation();
        if g != self.gen {
            self.gen = g;
            for (i, v) in self.values.iter_mut().enumerate() {
                *v = self.shared.get(i);
            }
        }
        // MIDI that arrived during the last block lands at its place in
        // this one (one block of latency, no jitter).
        self.notes.clear();
        let now = now_ns();
        let block_ns = n as f64 * 1e9 / self.sr as f64;
        if let Some(rd) = self.reader.as_mut() {
            while let Some(ev) = rd.pop() {
                let st = ev.data[0];
                match st {
                    0xf8 => {
                        self.clock.tick(ev.time_ns);
                        continue;
                    }
                    0xfa => {
                        self.clock.running = true;
                        self.clock.ticks = 0;
                        continue;
                    }
                    0xfb => {
                        self.clock.running = true;
                        continue;
                    }
                    0xfc => {
                        self.clock.running = false;
                        continue;
                    }
                    _ => {}
                }
                let age = now.saturating_sub(ev.time_ns) as f64;
                let off = (n as f64 - age / block_ns * n as f64).clamp(0.0, (n - 1) as f64) as u32;
                if let Some(note) = Note::from_midi(off, ev.data) {
                    if self.notes.len() < MAX_NOTES {
                        self.notes.push(note);
                    }
                }
            }
        }
        self.notes.sort_by_key(|n| n.offset);
        if self.live.panic.swap(false, Ordering::AcqRel) {
            self.plugin.damb.panic_pending = true;
        }
        // The tempo: MIDI clock when asked and running, else the patch's own.
        let follow = self.live.clock_in.load(Ordering::Relaxed);
        let clock_alive = now.saturating_sub(self.clock.last_ns) < 500_000_000;
        let t = if follow && clock_alive && self.clock.bpm() > 20.0 {
            let bpm = self.clock.bpm();
            self.live
                .clock_bpm
                .store((bpm * 1000.0) as u32, Ordering::Relaxed);
            Transport {
                offline: false,
                playing: self.clock.running,
                tempo: bpm,
                beats: self.clock.running.then_some(self.clock.ticks as f64 / 24.0),
            }
        } else {
            self.live.clock_bpm.store(0, Ordering::Relaxed);
            Transport {
                offline: false,
                playing: true,
                tempo: 0.0,
                beats: None,
            }
        };
        self.plugin.damb.process(
            &self.values,
            &t,
            &self.notes,
            &mut l[..n],
            &mut r[..n],
            &mut [],
        );
        if let Some(tap) = self.tap.as_mut() {
            tap.push(&l[..n], &r[..n]);
        }
        self.live.blocks.fetch_add(1, Ordering::Relaxed);
    }
}

/// The source handed to the output: the engine behind a mutex the audio
/// thread only try-locks (the app locks it only while no output runs or
/// for a moment when the sample rate changes).
struct RtSource(Arc<Mutex<Rt>>);

impl Source for RtSource {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        match self.0.try_lock() {
            Ok(mut rt) => rt.render(l, r),
            Err(_) => {
                l.fill(0.0);
                r.fill(0.0);
            }
        }
    }
}

struct App {
    shared: Arc<Shared>,
    rt: Arc<Mutex<Rt>>,
    live: Arc<Live>,
    output: Mutex<Option<Output>>,
    devices: Mutex<Vec<Device>>,
    settings: Mutex<Settings>,
    midi: Option<MidiIn>,
    recorder: Mutex<Recorder>,
    taps: Mutex<Vec<Instant>>,
    status: Mutex<(String, Instant)>,
    fullscreen: AtomicBool,
}

impl App {
    fn options(&self) -> Options {
        let s = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut o = Options::instrument("NIRUDAMB");
        o.backend = s.backend;
        o.device = s.device.clone();
        o.buffer_frames = Some(s.buffer);
        o
    }

    fn say(&self, text: &str) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = (text.to_string(), Instant::now());
        self.shared.wake();
    }

    /// (Re)open the output with the current settings.
    fn open_output(&self) {
        let mut out = self.output.lock().unwrap_or_else(|e| e.into_inner());
        // Stop the old stream first: its thread lets go of the engine.
        *out = None;
        let opts = self.options();
        match Output::open(&opts, Box::new(RtSource(self.rt.clone()))) {
            Ok(o) => {
                let rate = o.rate() as f32;
                let mut rt = self.rt.lock().unwrap_or_else(|e| e.into_inner());
                if (rate - rt.sr).abs() > 0.5 && rate > 0.0 {
                    // A new rate: a new engine (the loader thread restarts).
                    rt.plugin = NiruDamb::new(rate, 4096, self.shared.clone());
                    rt.sr = rate;
                    self.shared.sample_rate.set(rate);
                    let mut rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
                    if !rec.recording() {
                        let (r2, tap) = Recorder::new(rate as u32);
                        *rec = r2;
                        rt.tap = Some(tap);
                    }
                }
                drop(rt);
                let wanted = opts.buffer_frames.unwrap_or(0);
                let got = o.buffer_frames();
                if o.backend() == Backend::Jack && wanted > 0 && got != wanted {
                    self.say(&format!(
                        "THE AUDIO SERVER RUNS {got} FRAMES; {wanted} APPLIES AFTER A RESTART OF NIRUDAMB"
                    ));
                }
                *out = Some(o);
            }
            Err(e) => self.say(&format!("NO AUDIO: {e}")),
        }
    }

    fn device_names(&self) -> Vec<String> {
        let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = vec!["Default (JACK or PipeWire, else ALSA)".to_string()];
        for x in d.iter() {
            let tag = match x.backend {
                Backend::Jack => "JACK",
                Backend::Alsa => "ALSA",
                _ => "",
            };
            v.push(format!("{tag}  {}", x.name));
        }
        v
    }

    fn selected_device(&self) -> usize {
        let s = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if s.backend == Backend::Auto && s.device.is_none() {
            return 0;
        }
        let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        d.iter()
            .position(|x| x.backend == s.backend && Some(&x.id) == s.device.as_ref())
            .map(|i| i + 1)
            .unwrap_or(0)
    }

    fn tap(&self) {
        let mut taps = self.taps.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if taps
            .last()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(2))
        {
            taps.clear();
        }
        taps.push(now);
        if taps.len() > 5 {
            taps.remove(0);
        }
        if taps.len() >= 2 {
            let span = now.duration_since(taps[0]).as_secs_f64() / (taps.len() - 1) as f64;
            let bpm = (60.0 / span).clamp(30.0, 240.0);
            self.shared.edit(TEMPO, bpm as f32, Gesture::Single);
        }
    }
}

impl AppHooks for App {
    fn state(&self) -> AppState {
        let s = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let (audio, xruns) = match self
            .output
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            Some(o) => (
                format!(
                    "{}  {} HZ  {} FRAMES  ({:.1} MS)",
                    o.backend_name().to_uppercase(),
                    o.rate(),
                    o.buffer_frames(),
                    o.buffer_frames() as f64 * 1000.0 / o.rate().max(1) as f64
                ),
                o.xruns(),
            ),
            None => ("NO AUDIO OUTPUT".into(), 0),
        };
        let mut midi = vec![(
            "All inputs".to_string(),
            self.midi.as_ref().map(|m| m.activity_total()).unwrap_or(0),
            true,
        )];
        let mut midi_sel = 0;
        if let Some(m) = &self.midi {
            for p in m.ports() {
                if s.midi == p.key() {
                    midi_sel = midi.len();
                }
                midi.push((p.label(), m.activity(p.slot), p.connected));
            }
            if s.midi != "all" && midi_sel == 0 {
                midi.push((format!("{} (not connected)", s.midi), 0, false));
                midi_sel = midi.len() - 1;
            }
        } else {
            midi[0].0 = "No MIDI (the ALSA sequencer is missing)".into();
        }
        let rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
        let record_info = if rec.recording() {
            let secs = rec.frames() / rec.rate().max(1) as u64;
            format!(
                "REC {:02}:{:02}  {}",
                secs / 60,
                secs % 60,
                rec.path()
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default()
            )
        } else {
            String::new()
        };
        let ch = self.shared.get(MIDI_CH) as usize;
        let status = {
            let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if st.1.elapsed() < Duration::from_secs(8) {
                st.0.clone()
            } else {
                String::new()
            }
        };
        let clock = self.live.clock_bpm.load(Ordering::Relaxed);
        AppState {
            audio: if s.clock_in && clock > 0 {
                format!("{audio}  MIDI CLOCK {:.1} BPM", clock as f32 / 1000.0)
            } else {
                audio
            },
            devices: self.device_names(),
            device: self.selected_device(),
            buffers: BUFFERS.to_vec(),
            buffer: BUFFERS.iter().position(|b| *b == s.buffer).unwrap_or(2),
            midi,
            midi_sel,
            midi_channel: MIDI_CHANNELS.get(ch).copied().unwrap_or("Omni").to_string(),
            recording: rec.recording(),
            record_info,
            clock_in: s.clock_in,
            fullscreen: self.fullscreen.load(Ordering::Relaxed),
            xruns,
            status,
        }
    }

    fn act(&self, a: AppAction) {
        match a {
            AppAction::Device(i) => {
                {
                    let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    if i == 0 {
                        s.backend = Backend::Auto;
                        s.device = None;
                    } else if let Some(x) = d.get(i - 1) {
                        s.backend = x.backend;
                        s.device = Some(x.id.clone());
                    }
                    s.save();
                }
                self.open_output();
            }
            AppAction::Buffer(i) => {
                {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    s.buffer = BUFFERS[i.min(BUFFERS.len() - 1)];
                    s.save();
                }
                self.open_output();
            }
            AppAction::Midi(i) => {
                let Some(m) = &self.midi else {
                    return;
                };
                let sel = if i == 0 {
                    Selection::All
                } else {
                    match m.ports().get(i - 1) {
                        Some(p) => Selection::Port(p.key()),
                        None => return,
                    }
                };
                let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                s.midi = sel.to_text();
                s.save();
                m.select(sel);
            }
            AppAction::MidiChannel => {
                let c = (self.shared.get(MIDI_CH) as usize + 1) % MIDI_CHANNELS.len();
                self.shared.edit(MIDI_CH, c as f32, Gesture::Single);
            }
            AppAction::Record => {
                let mut rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
                if rec.recording() {
                    match rec.stop() {
                        Ok(r) => self.say(&format!("SAVED {}", r.path.display())),
                        Err(e) => self.say(&format!("RECORDING FAILED: {e}")),
                    }
                } else {
                    let dir = music_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let path = dir.join(format!("nirudamb-set-{}.wav", local_stamp(stamp)));
                    if let Err(e) = rec.start(&path) {
                        self.say(&format!("CANNOT RECORD: {e}"));
                    }
                }
            }
            AppAction::Panic => {
                self.live.panic.store(true, Ordering::Release);
                self.say("PANIC: ALL NOTES OFF");
            }
            AppAction::Tap => self.tap(),
            AppAction::ClockIn => {
                let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                s.clock_in = !s.clock_in;
                self.live.clock_in.store(s.clock_in, Ordering::Release);
                s.save();
            }
            AppAction::Fullscreen => {
                let on = !self.fullscreen.load(Ordering::Relaxed);
                self.fullscreen.store(on, Ordering::Relaxed);
                self.shared
                    .fullscreen_request
                    .store(if on { 2 } else { 1 }, Ordering::Release);
                self.shared.wake();
            }
        }
        self.shared.wake();
    }
}

/// "2026-12-11-2130" in local time.
fn local_stamp(secs: u64) -> String {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointers to a time_t and a tm.
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Release);
}

fn session_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("session.state"))
}

fn save_session(shared: &Shared, last: &mut String) {
    let text = save_state::<NiruDamb>(shared);
    if text == *last {
        return;
    }
    let Some(p) = session_path() else {
        return;
    };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, &p).is_ok() {
        *last = text;
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: nirudamb [--no-gui] [--backend auto|jack|alsa|null] [--device ID] [--buffer FRAMES]\n                [--midi all|none|\"Client: Port\"] [--set FILE] [--record FILE.wav] [--list-devices] [--list-midi]"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut settings = Settings::load();
    let mut gui = true;
    let mut set_file: Option<String> = None;
    let mut record: Option<String> = None;
    let mut it = args.iter();
    let mut list_devices = false;
    let mut list_midi = false;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--no-gui" => gui = false,
            "--backend" => {
                settings.backend = it
                    .next()
                    .and_then(|v| Backend::parse(v))
                    .unwrap_or_else(|| usage())
            }
            "--device" => settings.device = Some(it.next().cloned().unwrap_or_else(|| usage())),
            "--buffer" => {
                settings.buffer = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage())
            }
            "--midi" => settings.midi = it.next().cloned().unwrap_or_else(|| usage()),
            "--set" => set_file = Some(it.next().cloned().unwrap_or_else(|| usage())),
            "--record" => record = Some(it.next().cloned().unwrap_or_else(|| usage())),
            "--list-devices" => list_devices = true,
            "--list-midi" => list_midi = true,
            "-h" | "--help" => usage(),
            "--version" => {
                println!("nirudamb {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => usage(),
        }
    }
    if list_devices {
        let mut o = Options::instrument("NIRUDAMB");
        o.backend = settings.backend;
        for d in audio::list_devices(&o) {
            println!("{:?}\t{}\t{}", d.backend, d.id, d.name);
        }
        return;
    }
    if list_midi {
        match MidiIn::open("NIRUDAMB") {
            Ok(m) => {
                std::thread::sleep(Duration::from_millis(200));
                for p in m.ports() {
                    println!("{}", p.key());
                }
            }
            Err(e) => eprintln!("no MIDI: {e}"),
        }
        return;
    }
    // SAFETY: plain signal handlers that only store an atomic.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
    }
    nirudamb::STANDALONE.store(true, Ordering::Release);
    let shared = new_shared::<NiruDamb>();
    // The last session, unless a set list was asked for.
    let mut last_saved = String::new();
    if let Some(text) = session_path().and_then(|p| std::fs::read_to_string(p).ok()) {
        if load_state::<NiruDamb>(&shared, &text) {
            last_saved = text;
        }
    } else if let Some(t) = NiruDamb::factory_presets().get(1) {
        let p = niruaudio::preset::parse_preset(&PARAMS, t, true);
        shared.apply(&p.values, &p.name, false);
        if let Some(d) = &p.data {
            shared.set_data_hex(d);
        }
    }
    if let Some(f) = set_file {
        let abs = std::fs::canonicalize(&f).unwrap_or_else(|_| PathBuf::from(&f));
        shared.set_string(STR_SET, &abs.to_string_lossy());
        shared.set(PATCH, 0.0);
    }
    let sr = 48000.0;
    shared.sample_rate.set(sr);
    let plugin = NiruDamb::new(sr, 4096, shared.clone());
    let mut midi = match MidiIn::open("NIRUDAMB") {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("nirudamb: no MIDI input: {e}");
            None
        }
    };
    let reader = midi.as_mut().and_then(|m| m.take_reader());
    if let Some(m) = &midi {
        m.select(Selection::from_text(&settings.midi));
    }
    let (recorder, tap) = Recorder::new(sr as u32);
    let live = Arc::new(Live {
        panic: AtomicBool::new(false),
        clock_in: AtomicBool::new(settings.clock_in),
        clock_bpm: AtomicU32::new(0),
        blocks: AtomicU64::new(0),
    });
    let rt = Rt {
        plugin,
        shared: shared.clone(),
        values: shared.snapshot(),
        gen: 0,
        reader,
        notes: Vec::with_capacity(MAX_NOTES),
        tap: Some(tap),
        clock: Clock {
            ticks: 0,
            last_ns: 0,
            period_ns: 0.0,
            running: false,
        },
        live: live.clone(),
        sr,
    };
    let app = Arc::new(App {
        shared: shared.clone(),
        rt: Arc::new(Mutex::new(rt)),
        live: live.clone(),
        output: Mutex::new(None),
        devices: Mutex::new(Vec::new()),
        settings: Mutex::new(settings.clone()),
        midi,
        recorder: Mutex::new(recorder),
        taps: Mutex::new(Vec::new()),
        status: Mutex::new((String::new(), Instant::now())),
        fullscreen: AtomicBool::new(false),
    });
    // Open the output before listing devices: PipeWire's libjack takes the
    // buffer request from the first client.
    app.open_output();
    {
        let app = app.clone();
        std::thread::spawn(move || {
            let opts = app.options();
            let list = audio::list_devices(&opts);
            *app.devices.lock().unwrap_or_else(|e| e.into_inner()) = list;
            app.shared.wake();
        });
    }
    struct Hooks(Arc<App>);
    impl AppHooks for Hooks {
        fn state(&self) -> AppState {
            self.0.state()
        }
        fn act(&self, a: AppAction) {
            self.0.act(a)
        }
    }
    let _ = APP.set(Box::new(Hooks(app.clone())));
    if let Some(path) = record {
        let mut rec = app.recorder.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = rec.start(std::path::Path::new(&path)) {
            eprintln!("nirudamb: cannot record to {path}: {e}");
        }
    }
    // Housekeeping: drain the editor's host queue, save the session now
    // and then, notice a dead output and reopen it.
    let house = {
        let app = app.clone();
        std::thread::spawn(move || {
            let mut edits: Vec<Edit> = Vec::new();
            let mut last_save = Instant::now();
            let mut last_blocks = 0;
            let mut stalled = 0;
            while !STOP.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(50));
                edits.clear();
                app.shared.take_edits(&mut edits, true);
                app.shared.take_performed(|_, _| {});
                if last_save.elapsed() > Duration::from_secs(5) {
                    last_save = Instant::now();
                    save_session(&app.shared, &mut last_saved);
                    // The output died (a device unplugged): try again.
                    let blocks = app.live.blocks.load(Ordering::Relaxed);
                    let alive = app
                        .output
                        .lock()
                        .map(|o| o.as_ref().map(|o| o.alive()).unwrap_or(false))
                        .unwrap_or(false);
                    if blocks == last_blocks || !alive {
                        stalled += 1;
                        if stalled >= 2 {
                            stalled = 0;
                            app.say("AUDIO STOPPED: OPENING THE OUTPUT AGAIN");
                            app.open_output();
                        }
                    } else {
                        stalled = 0;
                    }
                    last_blocks = blocks;
                }
            }
            save_session(&app.shared, &mut last_saved);
        })
    };
    if gui {
        let spec = niruaudio::plugin::editor_spec::<NiruDamb>();
        let icon = None;
        if let Err(e) = niruaudio::gui::window::run_app(
            spec,
            NiruDamb::info(),
            &PARAMS,
            NiruDamb::factory_presets(),
            shared.clone(),
            "NIRUDAMB",
            icon,
            &STOP,
        ) {
            eprintln!("nirudamb: no window ({e}); playing without one, Ctrl+C stops");
            while !STOP.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        STOP.store(true, Ordering::Release);
    } else {
        eprintln!("nirudamb: playing without a window, Ctrl+C stops");
        while !STOP.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = house.join();
    if let Ok(mut rec) = app.recorder.lock() {
        if rec.recording() {
            let _ = rec.stop();
        }
    }
    *app.output.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
