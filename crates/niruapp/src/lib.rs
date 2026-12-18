//! NIRUAPP: the host of the NIRUX audio standalone instrument apps.
//!
//! A plugin that implements [`AppPlugin`] runs as its own app with
//! [`run`]: the same engine, presets and pages as the plugin, played from
//! MIDI keyboards through JACK (PipeWire) or ALSA (`niruio`), with MIDI
//! clock in, its own clock with PLAY and STOP, a MIDI channel filter,
//! recording the master to a 32-bit float WAV in `~/Music/<music_dir>`,
//! the whole state saved every few seconds and on exit to
//! `~/.config/nirux-audio/<slug>/session.txt` (back at the next start),
//! and the app's own settings (output, buffer, MIDI input) beside it in
//! `app.conf`.
//!
//!   <slug> [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
//!          [--buffer FRAMES] [--midi auto|all|none|"Client: Port"]
//!          [--record FILE.wav] [--list-devices] [--list-midi] [--version]
//!
//! One runs per user: a second start asks the first one's window to come
//! up and exits with 3. Without a window (no X display) it says so on
//! stderr and as a desktop notification and exits with 4; `--no-gui`
//! plays without a window on purpose.
//!
//! **NIRU SYNC** (since 0.31, `niruio::sync`): with SYNC on AUTO (the
//! default) the apps on this computer share one tempo, one beat and PLAY;
//! the first one started leads and the others follow, a tempo change in
//! any app moves them all, and the leader sends MIDI clock to the hardware
//! MIDI outputs (`niruio::clockout`). The plugin gets the shared song
//! position in its [`Transport`] (also while stopped, with `playing`
//! false), so whatever follows a host's transport in a DAW follows the
//! group here. `NIRUAPP_SYNC=off` turns it off for a run.
//!
//! The app's pages (a SETUP page that lists outputs and MIDI inputs) read
//! [`AppState`] through [`APP`] and act with [`AppAction`]; the plugin
//! draws them in its own style. Moved here from NIRU 4T DARKNESS in 0.28
//! for NIRUPULSE; both run on it.
use niruaudio::plugin::{new_shared, Note, Plugin, Transport};
use niruaudio::shared::{Edit, Shared};
use niruio::app::{self as appx, Instance};
use niruio::audio::{self, Backend, Device, Options, Output, Source};
use niruio::clockin::ClockIn;
use niruio::clockout::{ClockMode, ClockOut};
use niruio::midi::{MidiIn, MidiReader, Selection};
use niruio::recorder::{RecordTap, Recorder};
use niruio::sync::{self as nsync, Follower, Timeline};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const BUFFERS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
const MAX_NOTES: usize = 512;

/// What makes an app of a plugin: its names and its help text.
#[derive(Clone, Debug)]
pub struct AppSpec {
    /// "NIRU 4T DARKNESS": the window, the JACK client, messages.
    pub name: &'static str,
    /// "niru4tdarkness": the program, its config folder, recordings.
    pub slug: &'static str,
    /// The folder in ~/Music recordings go to ("NIRU4TDARKNESS").
    pub music_dir: &'static str,
    /// `--help`.
    pub usage: &'static str,
    /// An environment variable that, set to 1, makes no MIDI client (the
    /// app's tests); "" none. `NIRUAPP_NO_MIDI=1` always does.
    pub no_midi_env: &'static str,
}

/// A plugin that runs as a standalone app.
pub trait AppPlugin: Plugin + Sized {
    /// Render one block of the instrument (stereo, cleared before).
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    );
    /// The tempo of the app's own clock (its tempo parameter).
    fn app_tempo(values: &[f32]) -> f64;
    /// The tempo parameter's index, when the app has one: NIRU SYNC sets
    /// it to the group's tempo and shares a change made to it. None: the
    /// app follows the group's beat without showing a tempo of its own.
    fn app_tempo_param() -> Option<usize> {
        None
    }
    /// Called once before the shared state and the engine are made (the
    /// plugin shows its app pages from then on).
    fn standalone() {}
    /// The session as text: the whole state.
    fn session_text(shared: &Shared) -> String {
        niruaudio::plugin::save_state::<Self>(shared)
    }
    /// The last session from its text; without one (or not ours) the
    /// first factory preset. True when the session was restored.
    fn restore_session(shared: &Shared, text: Option<&str>) -> bool;
}

static SPEC: OnceLock<AppSpec> = OnceLock::new();

fn spec() -> &'static AppSpec {
    SPEC.get_or_init(|| AppSpec {
        name: "NIRUX AUDIO",
        slug: "niruapp",
        music_dir: "NIRUAPP",
        usage: "",
        no_midi_env: "",
    })
}

// ---------------------------------------------------------------- the pages' view of the app

/// What the app shows on its pages (its own LIVE page, SETUP).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppState {
    /// "JACK  48000 HZ  256 FRAMES  (5.3 MS)", or why there is no audio.
    pub audio: String,
    /// Output devices; entry 0 is the default.
    pub devices: Vec<String>,
    pub device: usize,
    /// Devices left out of `devices` (raw hw: and HDMI) until ADVANCED.
    pub devices_hidden: usize,
    pub advanced: bool,
    pub buffers: Vec<u32>,
    pub buffer: usize,
    /// MIDI inputs: entry 0 is every input, 1 none, then each port by its
    /// name (a remembered one that is not plugged in comes last).
    pub midi_inputs: Vec<String>,
    pub midi_input: usize,
    /// Per entry of `midi_inputs`: plugged in (the first three always).
    pub midi_present: Vec<bool>,
    /// No ALSA sequencer: no MIDI at all.
    pub midi_missing: bool,
    /// Notes heard so far (wraps): the activity light.
    pub midi_activity: u32,
    /// The channel filter: 0 every channel, else 1..=16.
    pub midi_channel: usize,
    pub clock_in: bool,
    /// The MIDI clock's tempo while one is heard (0: none).
    pub clock_bpm: f32,
    /// Follows a running MIDI clock now.
    pub clock_running: bool,
    /// The app's own clock plays (without MIDI clock).
    pub playing: bool,
    pub recording: bool,
    pub record_info: String,
    /// Where RECORD writes.
    pub record_dir: String,
    pub fullscreen: bool,
    pub xruns: u64,
    /// A message from the app (shown for a few seconds).
    pub status: String,
    /// NIRU SYNC: on (AUTO) or off.
    pub sync: bool,
    /// Also apps on other computers in the local network.
    pub sync_lan: bool,
    /// "LEAD 72 BPM", "FOLLOW 72 BPM · BAR 3.2", "SYNC OFF".
    pub sync_line: String,
    /// The group's tempo (0 with sync off).
    pub sync_bpm: f32,
    /// This app leads the group.
    pub sync_lead: bool,
    /// Other apps in the group.
    pub sync_peers: u32,
    /// Bar and beat (1-based, 4/4) while the group plays.
    pub sync_bar: Option<(u32, u32)>,
    /// MIDI clock out: "OFF", "LEADER" or "ALWAYS".
    pub clock_out: String,
    /// This app sends MIDI clock now.
    pub clock_sending: bool,
}

impl AppState {
    /// The short line for a bottom bar.
    pub fn sync_text(&self) -> String {
        self.sync_line.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppAction {
    /// An entry of `AppState::devices`.
    Device(usize),
    Advanced,
    /// An entry of `AppState::buffers`.
    Buffer(usize),
    /// An entry of `AppState::midi_inputs`.
    MidiInput(usize),
    /// The channel filter one step up (1) or down (-1).
    MidiChannel(i32),
    ClockIn,
    /// The own clock (or the sync group): play or stop.
    Play,
    /// NIRU SYNC on (AUTO) or off.
    Sync,
    /// NIRU SYNC over the local network on or off.
    SyncLan,
    /// MIDI clock out: off, leader, always (steps).
    ClockOut,
    Record,
    Fullscreen,
}

pub trait AppHooks: Send + Sync {
    fn state(&self) -> AppState;
    fn act(&self, a: AppAction);
}

/// The running app's hooks (set before the window opens; empty in the
/// plugin and in pictures, where the pages draw an empty state).
pub static APP: OnceLock<Box<dyn AppHooks>> = OnceLock::new();

/// The app's state now (the default without an app).
pub fn app_state() -> AppState {
    APP.get().map(|a| a.state()).unwrap_or_default()
}

/// Ask the app to act (nothing without an app).
pub fn act(a: AppAction) {
    if let Some(h) = APP.get() {
        h.act(a);
    }
}

// ---------------------------------------------------------------- the host

fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nirux-audio").join(spec().slug))
}

fn music_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Music").join(spec().music_dir)
}

/// The app's own settings (the sound is in the session file).
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    backend: Backend,
    device: Option<String>,
    buffer: u32,
    /// "auto" (every hardware keyboard or controller, the default since
    /// 0.30), "all", "none" or one port's key ("Client: Port").
    midi: String,
    /// 0 every channel, else 1..=16.
    channel: usize,
    clock_in: bool,
    /// NIRU SYNC on (AUTO, the default).
    sync: bool,
    sync_lan: bool,
    clock_out: ClockMode,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            backend: Backend::Auto,
            device: None,
            buffer: 256,
            midi: "auto".into(),
            channel: 0,
            clock_in: false,
            sync: true,
            sync_lan: false,
            clock_out: ClockMode::Leader,
        }
    }
}

impl Settings {
    fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        // Before 0.30 every app saved "midi = all" whether or not anyone
        // chose it: such a file gets the new default (hardware only); a
        // port or "none" someone picked stays.
        let v2 = text
            .lines()
            .any(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == "midi_v"));
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim().to_string();
            match k.trim() {
                "backend" => s.backend = Backend::parse(&v).unwrap_or(Backend::Auto),
                "device" => s.device = (!v.is_empty()).then_some(v),
                "buffer" => s.buffer = v.parse().unwrap_or(256),
                "midi" => {
                    s.midi = if v.is_empty() || (v == "all" && !v2) {
                        "auto".into()
                    } else {
                        v
                    }
                }
                "channel" => s.channel = v.parse::<usize>().unwrap_or(0).min(16),
                "clock_in" => s.clock_in = v == "1",
                "sync" => s.sync = v != "off",
                "sync_lan" => s.sync_lan = v == "1",
                "clock_out" => s.clock_out = ClockMode::parse(&v).unwrap_or_default(),
                _ => {}
            }
        }
        s
    }

    fn text(&self) -> String {
        let backend = match self.backend {
            Backend::Auto => "auto",
            Backend::Jack => "jack",
            Backend::Alsa => "alsa",
            Backend::Null => "null",
        };
        format!(
            "# {} standalone settings\nbackend = {backend}\ndevice = {}\nbuffer = {}\nmidi = {}\nmidi_v = 2\nchannel = {}\nclock_in = {}\nsync = {}\nsync_lan = {}\nclock_out = {}\n",
            spec().name,
            self.device.clone().unwrap_or_default(),
            self.buffer,
            self.midi,
            self.channel,
            self.clock_in as u8,
            if self.sync { "auto" } else { "off" },
            self.sync_lan as u8,
            self.clock_out.key(),
        )
    }

    fn load() -> Settings {
        config_dir()
            .and_then(|d| std::fs::read_to_string(d.join("app.conf")).ok())
            .map(|t| Settings::parse(&t))
            .unwrap_or_default()
    }

    fn save(&self) {
        let Some(d) = config_dir() else {
            return;
        };
        let _ = std::fs::create_dir_all(&d);
        let tmp = d.join("app.conf.tmp");
        if std::fs::write(&tmp, self.text()).is_ok() {
            let _ = std::fs::rename(&tmp, d.join("app.conf"));
        }
    }
}

/// Shared between the audio thread and the app.
struct Live {
    clock_in: AtomicBool,
    /// The own clock plays.
    playing: AtomicBool,
    /// The channel filter (0 all).
    channel: AtomicU32,
    /// MIDI clock tempo (BPM × 1000), 0 when no clock is heard.
    clock_bpm: AtomicU32,
    clock_running: AtomicBool,
    blocks: AtomicU64,
    /// Output latency (ns), for where a block is heard.
    latency_ns: AtomicI64,
    /// The last block's song position (f64 bits) and whether it played,
    /// for the bar shown.
    pos: AtomicU64,
    pos_playing: AtomicBool,
    /// A followed MIDI clock: (time, beats, tempo) of the last block, for
    /// putting it on the sync timeline.
    ext_ns: AtomicI64,
    ext_beats: AtomicU64,
    ext_bpm: AtomicU64,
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

/// Whether a channel message passes the filter (others always do).
fn channel_passes(data: [u8; 3], channel: u32) -> bool {
    channel == 0 || !(0x80..0xf0).contains(&data[0]) || u32::from(data[0] & 0x0f) + 1 == channel
}

/// The audio thread's state.
struct Rt<P: AppPlugin> {
    plugin: P,
    shared: Arc<Shared>,
    values: Vec<f32>,
    gen: u64,
    reader: Option<MidiReader>,
    notes: Vec<Note>,
    tap: Option<RecordTap>,
    clock: ClockIn,
    live: Arc<Live>,
    sr: f32,
    /// The hardware knobs (CC 70 to 77, `niruaudio::hw`).
    knobs: niruaudio::hw::BlockKnobs,
    /// NIRU SYNC's timeline and the block placer.
    sync: Arc<nsync::Shared>,
    follower: Follower,
}

impl<P: AppPlugin> Rt<P> {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        l.fill(0.0);
        r.fill(0.0);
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
        let channel = self.live.channel.load(Ordering::Relaxed);
        let mut last_off = 0;
        if let Some(rd) = self.reader.as_mut() {
            while let Some(ev) = rd.pop() {
                if self.clock.message(ev.data, ev.time_ns) {
                    continue;
                }
                if !channel_passes(ev.data, channel) {
                    continue;
                }
                let age = now.saturating_sub(ev.time_ns) as f64;
                let off = (n as f64 - age / block_ns * n as f64).clamp(0.0, (n - 1) as f64) as u32;
                // In order: never before the note ahead of it.
                let off = off.max(last_off);
                if let Some(note) = Note::from_midi(off, ev.data) {
                    if self.notes.len() < MAX_NOTES {
                        last_off = off;
                        self.notes.push(note);
                    }
                }
            }
        }
        // MIDI clock when asked and heard, else the NIRU SYNC timeline,
        // else the own clock at the tempo.
        let follow = self.live.clock_in.load(Ordering::Relaxed);
        let clock_alive = now.saturating_sub(self.clock.last_ns()) < 500_000_000;
        let t = if follow && clock_alive && (self.clock.bpm() > 20.0 || self.clock.running()) {
            self.follower.reset();
            let bpm = match self.clock.bpm() {
                b if b > 20.0 => b,
                _ => P::app_tempo(&self.values).clamp(20.0, 300.0),
            };
            self.live
                .clock_bpm
                .store((bpm * 1000.0) as u32, Ordering::Relaxed);
            let t0 = now.saturating_sub(block_ns as u64);
            match self.clock.block(t0, n, self.sr, bpm) {
                Some((beats, tempo)) => {
                    self.live.clock_running.store(true, Ordering::Relaxed);
                    self.live.ext_ns.store(t0 as i64, Ordering::Relaxed);
                    self.live.ext_beats.store(beats.to_bits(), Ordering::Relaxed);
                    self.live.ext_bpm.store(bpm.to_bits(), Ordering::Relaxed);
                    self.live.pos.store(beats.to_bits(), Ordering::Relaxed);
                    self.live.pos_playing.store(true, Ordering::Relaxed);
                    Transport {
                        playing: true,
                        tempo,
                        beats: Some(beats),
                        ..Default::default()
                    }
                }
                None => {
                    self.live.clock_running.store(false, Ordering::Relaxed);
                    self.live.pos_playing.store(false, Ordering::Relaxed);
                    Transport {
                        playing: false,
                        tempo: bpm,
                        ..Default::default()
                    }
                }
            }
        } else if let Some(tl) = self.sync.timeline().filter(|_| self.sync.active()) {
            self.live.clock_bpm.store(0, Ordering::Relaxed);
            self.live.clock_running.store(false, Ordering::Relaxed);
            let lat = self.live.latency_ns.load(Ordering::Relaxed);
            let b = self
                .follower
                .block(&tl, now as i64, n, self.sr as f64, lat);
            self.live.pos.store(b.beats.to_bits(), Ordering::Relaxed);
            self.live.pos_playing.store(b.playing, Ordering::Relaxed);
            // The song position runs also while stopped (a beat grid for
            // whatever wants one); `playing` says whether the group plays.
            Transport {
                playing: b.playing,
                tempo: b.group_tempo,
                beats: Some(b.beats),
                ..Default::default()
            }
        } else {
            self.follower.reset();
            self.live.clock_bpm.store(0, Ordering::Relaxed);
            self.live.clock_running.store(false, Ordering::Relaxed);
            self.live.pos_playing.store(false, Ordering::Relaxed);
            Transport {
                playing: self.live.playing.load(Ordering::Relaxed),
                tempo: 0.0,
                beats: None,
                ..Default::default()
            }
        };
        // The hardware knobs move their parameters (soft takeover).
        self.knobs
            .apply::<P>(&self.shared, &mut self.notes, &mut self.values, n, self.sr);
        self.plugin
            .app_render(&self.values, &t, &self.notes, &mut l[..n], &mut r[..n]);
        if let Some(tap) = self.tap.as_mut() {
            tap.push(&l[..n], &r[..n]);
        }
        self.live.blocks.fetch_add(1, Ordering::Relaxed);
    }
}

/// The source handed to the output: the engine behind a mutex the audio
/// thread only try-locks (the app locks it only while no output runs or
/// for a moment when the sample rate changes).
struct RtSource<P: AppPlugin>(Arc<Mutex<Rt<P>>>);

impl<P: AppPlugin> Source for RtSource<P> {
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

struct App<P: AppPlugin> {
    shared: Arc<Shared>,
    rt: Arc<Mutex<Rt<P>>>,
    live: Arc<Live>,
    output: Mutex<Option<Output>>,
    devices: Mutex<Vec<Device>>,
    settings: Mutex<Settings>,
    midi: Option<MidiIn>,
    recorder: Mutex<Recorder>,
    status: Mutex<(String, Instant)>,
    fullscreen: AtomicBool,
    advanced: AtomicBool,
    /// NIRU SYNC: the timeline (shared with the audio thread), the running
    /// sync (None: off) and the MIDI clock out (None: no MIDI).
    sync_shared: Arc<nsync::Shared>,
    sync: Mutex<Option<nsync::Sync>>,
    clock_out: Option<ClockOut>,
}

impl<P: AppPlugin> App<P> {
    fn settings(&self) -> Settings {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn change(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut s);
        s.save();
    }

    fn options(&self) -> Options {
        let s = self.settings();
        let mut o = Options::instrument(spec().name);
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
        match Output::open(&opts, Box::new(RtSource::<P>(self.rt.clone()))) {
            Ok(o) => {
                let rate = o.rate() as f32;
                let mut rt = self.rt.lock().unwrap_or_else(|e| e.into_inner());
                if (rate - rt.sr).abs() > 0.5 && rate > 0.0 {
                    // A new rate: a new engine (its loader starts again and
                    // loads the samples and bounces at this rate).
                    rt.plugin = P::new(rate, 4096, self.shared.clone());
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
                self.live.latency_ns.store(
                    o.latency_frames() as i64 * 1_000_000_000 / o.rate().max(1) as i64,
                    Ordering::Relaxed,
                );
                let wanted = opts.buffer_frames.unwrap_or(0);
                let got = o.buffer_frames();
                if o.backend() == Backend::Jack && wanted > 0 && got != wanted {
                    self.say(&format!(
                        "THE AUDIO SERVER RUNS {got} FRAMES; {wanted} APPLIES AFTER A RESTART"
                    ));
                }
                *out = Some(o);
            }
            Err(e) => self.say(&format!("NO AUDIO: {e}")),
        }
    }

    /// The chosen device's index in `devices` (None: the default).
    fn chosen_device(&self) -> Option<usize> {
        let s = self.settings();
        if s.backend == Backend::Auto && s.device.is_none() {
            return None;
        }
        let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        d.iter()
            .position(|x| x.backend == s.backend && Some(&x.id) == s.device.as_ref())
    }

    /// The SETUP list's rows: None for the default, else an index into
    /// `devices`. Raw hw: and HDMI devices only with ADVANCED (the chosen
    /// one always). Also how many are hidden.
    fn shown_devices(&self) -> (Vec<Option<usize>>, usize) {
        let all = self.advanced.load(Ordering::Relaxed);
        let chosen = self.chosen_device();
        let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = vec![None];
        let mut hidden = 0;
        for (i, x) in d.iter().enumerate() {
            if all || chosen == Some(i) || !appx::advanced_device(&x.id, &x.name) {
                v.push(Some(i));
            } else {
                hidden += 1;
            }
        }
        (v, hidden)
    }

    fn device_names(&self) -> (Vec<String>, usize, usize) {
        let (rows, hidden) = self.shown_devices();
        let chosen = self.chosen_device();
        let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let mut sel = 0;
        let v = rows
            .iter()
            .enumerate()
            .map(|(k, r)| match r.and_then(|i| d.get(i).map(|x| (i, x))) {
                Some((i, x)) => {
                    if chosen == Some(i) {
                        sel = k;
                    }
                    let tag = match x.backend {
                        Backend::Jack => "JACK",
                        Backend::Alsa => "ALSA",
                        _ => "",
                    };
                    format!("{tag}  {}", x.name)
                }
                None => "DEFAULT (JACK OR PIPEWIRE, ELSE ALSA)".to_string(),
            })
            .collect();
        (v, sel, hidden)
    }

    /// The MIDI list: automatic (hardware), every input, none, then the
    /// ports (the remembered one last when it is not plugged in): names,
    /// which is chosen, which are there, and each row's key ("auto",
    /// "all", "none" or the port's).
    fn midi_rows(&self) -> (Vec<String>, usize, Vec<bool>, Vec<String>) {
        let s = self.settings();
        let mut names = vec![
            "AUTO (HARDWARE)".to_string(),
            "ALL INPUTS".to_string(),
            "NO MIDI".to_string(),
        ];
        let mut keys = vec!["auto".to_string(), "all".to_string(), "none".to_string()];
        let mut present = vec![true, true, true];
        if let Some(m) = &self.midi {
            for p in m.ports() {
                names.push(p.label());
                keys.push(p.key());
                present.push(true);
            }
        }
        let want = Selection::from_text(&s.midi);
        let sel = match &want {
            Selection::Auto => 0,
            Selection::All => 1,
            Selection::None => 2,
            Selection::Port(k) => match keys.iter().skip(3).position(|x| x == k) {
                Some(i) => i + 3,
                None => {
                    names.push(k.clone());
                    keys.push(k.clone());
                    present.push(false);
                    names.len() - 1
                }
            },
        };
        (names, sel, present, keys)
    }

    /// Start or stop NIRU SYNC as the settings say (LAN switched: started
    /// again; the timeline carries on).
    fn apply_sync(&self) {
        let s = self.settings();
        let mut cur = self.sync.lock().unwrap_or_else(|e| e.into_inner());
        *cur = None;
        if !s.sync || sync_env_off() {
            return;
        }
        let mut cfg = nsync::Config::new(spec().name, P::app_tempo(&self.shared.snapshot()));
        cfg.lan = s.sync_lan;
        match nsync::Sync::start(&cfg, self.sync_shared.clone()) {
            Ok(x) => *cur = Some(x),
            Err(e) => {
                drop(cur);
                self.say(&format!("NO SYNC: {e}"));
            }
        }
    }

    fn with_sync(&self, f: impl FnOnce(&nsync::Sync)) -> bool {
        match self.sync.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(x) => {
                f(x);
                true
            }
            None => false,
        }
    }

    /// The sync line and its parts.
    fn sync_view(&self) -> (String, f32, bool, u32, Option<(u32, u32)>) {
        let sh = &self.sync_shared;
        let Some(tl) = sh.timeline().filter(|_| sh.active()) else {
            return ("SYNC OFF".into(), 0.0, false, 0, None);
        };
        let lead = sh.leader();
        let peers = sh.peers();
        let bar = self.live.pos_playing.load(Ordering::Relaxed).then(|| {
            let b = f64::from_bits(self.live.pos.load(Ordering::Relaxed)).max(0.0);
            ((b / 4.0).floor() as u32 + 1, (b % 4.0).floor() as u32 + 1)
        });
        let bpm = if self.live.clock_running.load(Ordering::Relaxed) {
            self.live.clock_bpm.load(Ordering::Relaxed) as f64 / 1000.0
        } else {
            tl.tempo
        };
        let mut line = if self.live.clock_running.load(Ordering::Relaxed) {
            format!("CLOCK {}", fmt_bpm(bpm))
        } else if lead {
            format!("LEAD {}", fmt_bpm(bpm))
        } else {
            format!("FOLLOW {}", fmt_bpm(bpm))
        };
        if let Some((b, q)) = bar {
            line.push_str(&format!(" · BAR {b}.{q}"));
        }
        (line, bpm as f32, lead, peers, bar)
    }

    fn record(&self) {
        let mut rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
        if rec.recording() {
            match rec.stop() {
                Ok(r) => self.say(&format!("SAVED {}", r.path.display())),
                Err(e) => self.say(&format!("RECORDING FAILED: {e}")),
            }
            return;
        }
        let dir = music_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.say(&format!("CANNOT MAKE {}: {e}", dir.display()));
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = dir.join(format!("{}-{}.wav", spec().slug, local_stamp(secs)));
        if let Err(e) = rec.start(&path) {
            self.say(&format!("CANNOT RECORD: {e}"));
        }
    }
}

impl<P: AppPlugin> AppHooks for App<P> {
    fn state(&self) -> AppState {
        let s = self.settings();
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
        let (devices, device, devices_hidden) = self.device_names();
        let (midi_inputs, midi_input, midi_present, _) = self.midi_rows();
        let rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
        let record_info = if rec.recording() {
            let secs = rec.frames() / rec.rate().max(1) as u64;
            let lost = rec.dropped();
            format!(
                "REC {:02}:{:02}  {}{}",
                secs / 60,
                secs % 60,
                rec.path()
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default(),
                if lost > 0 {
                    format!("  {lost} FRAMES LOST")
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        };
        let status = {
            let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if st.1.elapsed() < Duration::from_secs(8) {
                st.0.clone()
            } else {
                String::new()
            }
        };
        let home = std::env::var("HOME").unwrap_or_default();
        let dir = music_dir().to_string_lossy().into_owned();
        let (sync_line, sync_bpm, sync_lead, sync_peers, sync_bar) = self.sync_view();
        let group_playing = self
            .sync_shared
            .timeline()
            .filter(|_| self.sync_shared.active())
            .map(|t| t.playing);
        AppState {
            audio,
            devices,
            device,
            devices_hidden,
            advanced: self.advanced.load(Ordering::Relaxed),
            buffers: BUFFERS.to_vec(),
            buffer: BUFFERS.iter().position(|b| *b == s.buffer).unwrap_or(2),
            midi_inputs,
            midi_input,
            midi_present,
            midi_missing: self.midi.is_none(),
            midi_activity: self.midi.as_ref().map_or(0, |m| m.activity_total()),
            midi_channel: s.channel,
            clock_in: s.clock_in,
            clock_bpm: self.live.clock_bpm.load(Ordering::Relaxed) as f32 / 1000.0,
            clock_running: self.live.clock_running.load(Ordering::Relaxed),
            playing: group_playing.unwrap_or_else(|| self.live.playing.load(Ordering::Relaxed)),
            recording: rec.recording(),
            record_info,
            record_dir: match dir.strip_prefix(&home) {
                Some(rest) if !home.is_empty() => format!("~{rest}"),
                _ => dir.clone(),
            },
            fullscreen: self.fullscreen.load(Ordering::Relaxed),
            xruns,
            status,
            sync: s.sync && !sync_env_off(),
            sync_lan: s.sync_lan,
            sync_line,
            sync_bpm,
            sync_lead,
            sync_peers,
            sync_bar,
            clock_out: s.clock_out.key().to_uppercase(),
            clock_sending: self.clock_out.as_ref().is_some_and(|c| c.sending()),
        }
    }

    fn act(&self, a: AppAction) {
        match a {
            AppAction::Device(i) => {
                {
                    let (rows, _) = self.shown_devices();
                    let Some(row) = rows.get(i).copied() else {
                        return;
                    };
                    let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
                    let x = row.and_then(|k| d.get(k)).cloned();
                    drop(d);
                    self.change(|s| match x {
                        Some(x) => {
                            s.backend = x.backend;
                            s.device = Some(x.id);
                        }
                        None => {
                            s.backend = Backend::Auto;
                            s.device = None;
                        }
                    });
                }
                self.open_output();
            }
            AppAction::Advanced => {
                self.advanced.fetch_xor(true, Ordering::Relaxed);
            }
            AppAction::Buffer(i) => {
                self.change(|s| s.buffer = BUFFERS[i.min(BUFFERS.len() - 1)]);
                self.open_output();
            }
            AppAction::MidiInput(i) => {
                let (_, _, _, keys) = self.midi_rows();
                let Some(k) = keys.get(i).cloned() else {
                    return;
                };
                if let Some(m) = &self.midi {
                    m.select(Selection::from_text(&k));
                }
                self.change(|s| s.midi = k);
            }
            AppAction::MidiChannel(d) => {
                let mut ch = 0;
                self.change(|s| {
                    s.channel = (s.channel as i32 + d).rem_euclid(17) as usize;
                    ch = s.channel;
                });
                self.live.channel.store(ch as u32, Ordering::Relaxed);
            }
            AppAction::ClockIn => {
                let mut on = false;
                self.change(|s| {
                    s.clock_in = !s.clock_in;
                    on = s.clock_in;
                });
                self.live.clock_in.store(on, Ordering::Release);
            }
            AppAction::Play => {
                if self.live.clock_running.load(Ordering::Relaxed) {
                    self.say("FOLLOWING MIDI CLOCK: THE CLOCK STARTS AND STOPS");
                } else {
                    let on = !self.state().playing;
                    if !self.with_sync(|x| x.set_playing(on)) {
                        self.live.playing.store(on, Ordering::Release);
                    }
                }
            }
            AppAction::Sync => {
                // Off keeps the group's play state as the own clock's.
                let playing = self.state().playing;
                self.change(|s| s.sync = !s.sync);
                self.live.playing.store(playing, Ordering::Release);
                self.apply_sync();
                if sync_env_off() {
                    self.say("NIRUAPP_SYNC=off IS SET: SYNC STAYS OFF");
                }
            }
            AppAction::SyncLan => {
                self.change(|s| s.sync_lan = !s.sync_lan);
                self.apply_sync();
            }
            AppAction::ClockOut => {
                let mut m = ClockMode::Leader;
                self.change(|s| {
                    s.clock_out = s.clock_out.next();
                    m = s.clock_out;
                });
                if let Some(c) = &self.clock_out {
                    c.set_mode(m);
                } else {
                    self.say("NO MIDI: NO CLOCK OUT");
                }
            }
            AppAction::Record => self.record(),
            AppAction::Fullscreen => {
                let on = !self.fullscreen.load(Ordering::Relaxed);
                self.fullscreen.store(on, Ordering::Relaxed);
                self.shared
                    .fullscreen_request
                    .store(if on { 2 } else { 1 }, Ordering::Release);
            }
        }
        self.shared.wake();
    }
}

/// `NIRUAPP_SYNC=off` turns NIRU SYNC off for this run.
fn sync_env_off() -> bool {
    std::env::var("NIRUAPP_SYNC").is_ok_and(|v| v.trim().eq_ignore_ascii_case("off"))
}

/// "72 BPM", "72.5 BPM".
fn fmt_bpm(b: f64) -> String {
    if (b - b.round()).abs() < 0.05 {
        format!("{} BPM", b.round() as i64)
    } else {
        format!("{b:.1} BPM")
    }
}

/// "2026-12-16-213005" in local time.
fn local_stamp(secs: u64) -> String {
    let t = secs as libc::time_t;
    // SAFETY: zeroed is a valid tm (plain integers and a null pointer).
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
/// A second start asked this one's window to come up (SIGUSR1).
static RAISE: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Release);
}

extern "C" fn on_raise(_: libc::c_int) {
    RAISE.store(true, Ordering::Release);
}

/// No window: said on stderr and as a desktop notification.
fn no_window(err: &str) {
    let name = spec().name;
    let text = appx::no_window_text_for(name, err);
    eprintln!("{text}");
    appx::notify_as(name, &format!("{name} cannot open its window"), &text);
}

fn session_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("session.txt"))
}

fn save_session<P: AppPlugin>(shared: &Shared, last: &mut String) {
    let text = P::session_text(shared);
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

fn usage(code: i32) -> ! {
    if code == 0 {
        println!("{}", spec().usage);
    } else {
        eprintln!("{}", spec().usage);
    }
    std::process::exit(code);
}

/// Run plugin `P` as a standalone app (never returns early: exits the
/// process with the app's code on the errors that end it).
pub fn run<P: AppPlugin>(app_spec: AppSpec) {
    let _ = SPEC.set(app_spec);
    let slug = spec().slug;
    let name = spec().name;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut settings = Settings::load();
    let mut gui = true;
    let mut record: Option<String> = None;
    let mut list_devices = false;
    let mut list_midi = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--no-gui" => gui = false,
            "--backend" => {
                settings.backend = it
                    .next()
                    .and_then(|v| Backend::parse(v))
                    .unwrap_or_else(|| usage(2))
            }
            "--device" => settings.device = Some(it.next().cloned().unwrap_or_else(|| usage(2))),
            "--buffer" => {
                settings.buffer = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage(2))
            }
            "--midi" => settings.midi = it.next().cloned().unwrap_or_else(|| usage(2)),
            "--record" => record = Some(it.next().cloned().unwrap_or_else(|| usage(2))),
            "--list-devices" => list_devices = true,
            "--list-midi" => list_midi = true,
            "-h" | "--help" => usage(0),
            "--version" => {
                println!("{slug} {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => usage(2),
        }
    }
    if list_devices {
        let mut o = Options::instrument(spec().name);
        o.backend = settings.backend;
        for d in audio::list_devices(&o) {
            println!("{:?}\t{}\t{}", d.backend, d.id, d.name);
        }
        return;
    }
    if list_midi {
        match MidiIn::open(name) {
            Ok(m) => {
                std::thread::sleep(Duration::from_millis(200));
                for p in m.ports() {
                    println!("{}", p.key());
                }
            }
            Err(e) => eprintln!("{slug}: no MIDI: {e}"),
        }
        return;
    }
    // SAFETY: plain signal handlers that only store an atomic. SIGUSR1
    // (a second start) is caught before the lock is taken: its default
    // would end the app.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR1, on_raise as *const () as libc::sighandler_t);
    }
    // One per user (two would fight over MIDI and the session).
    let lock = appx::lock_path_for(slug);
    let _instance = match appx::claim(&lock) {
        Ok(Instance::First(f)) => Some(f),
        Ok(Instance::Running(pid)) => {
            // SAFETY: kill with a process id the running app wrote.
            let raised = pid.is_some_and(|p| p > 0 && unsafe { libc::kill(p, libc::SIGUSR1) } == 0);
            let who = pid.map(|p| format!(" (process {p})")).unwrap_or_default();
            if raised && gui {
                eprintln!("{slug}: already running{who}: its window was brought up");
            } else {
                eprintln!("{slug}: already running{who}");
                if gui {
                    appx::notify_as(
                        name,
                        &format!("{name} is already running"),
                        "Only one plays at a time: use its window.",
                    );
                }
            }
            std::process::exit(appx::EXIT_RUNNING);
        }
        Err(e) => {
            eprintln!("{slug}: cannot take {}: {e}; going on", lock.display());
            None
        }
    };
    if gui && std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        no_window("DISPLAY is not set");
        std::process::exit(appx::EXIT_NO_WINDOW);
    }
    P::standalone();
    let shared = new_shared::<P>();
    let session = session_path().and_then(|p| std::fs::read_to_string(p).ok());
    let mut last_saved = String::new();
    if P::restore_session(&shared, session.as_deref()) {
        last_saved = session.unwrap_or_default();
    }
    let sr = 48000.0;
    shared.sample_rate.set(sr);
    let plugin = P::new(sr, 4096, shared.clone());
    // NIRUAPP_NO_MIDI=1 or the app's own variable (the tests): no
    // sequencer client at all.
    let no_midi = |v: &str| !v.is_empty() && std::env::var(v).as_deref() == Ok("1");
    let mut midi = if no_midi("NIRUAPP_NO_MIDI") || no_midi(spec().no_midi_env) {
        None
    } else {
        match MidiIn::open(name) {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("{slug}: no MIDI input: {e}");
                None
            }
        }
    };
    let reader = midi.as_mut().and_then(|m| m.take_reader());
    if let Some(m) = &midi {
        m.select(Selection::from_text(&settings.midi));
    }
    let (recorder, tap) = Recorder::new(sr as u32);
    let live = Arc::new(Live {
        clock_in: AtomicBool::new(settings.clock_in),
        playing: AtomicBool::new(false),
        channel: AtomicU32::new(settings.channel as u32),
        clock_bpm: AtomicU32::new(0),
        clock_running: AtomicBool::new(false),
        blocks: AtomicU64::new(0),
        latency_ns: AtomicI64::new(0),
        pos: AtomicU64::new(0),
        pos_playing: AtomicBool::new(false),
        ext_ns: AtomicI64::new(0),
        ext_beats: AtomicU64::new(0),
        ext_bpm: AtomicU64::new(0),
    });
    let sync_shared = nsync::Shared::new();
    // MIDI clock out on the sync timeline (its own sequencer client).
    let clock_out = if midi.is_some() {
        match ClockOut::open(
            &format!("{name} clock"),
            sync_shared.clone(),
            settings.clock_out,
            true,
        ) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("{slug}: no MIDI clock out: {e}");
                None
            }
        }
    } else {
        None
    };
    let rt = Rt {
        plugin,
        shared: shared.clone(),
        values: shared.snapshot(),
        gen: 0,
        reader,
        notes: Vec::with_capacity(MAX_NOTES),
        tap: Some(tap),
        clock: ClockIn::new(),
        live: live.clone(),
        sr,
        knobs: Default::default(),
        sync: sync_shared.clone(),
        follower: Follower::new(),
    };
    let app = Arc::new(App {
        shared: shared.clone(),
        rt: Arc::new(Mutex::new(rt)),
        live: live.clone(),
        output: Mutex::new(None),
        devices: Mutex::new(Vec::new()),
        settings: Mutex::new(settings),
        midi,
        recorder: Mutex::new(recorder),
        status: Mutex::new((String::new(), Instant::now())),
        fullscreen: AtomicBool::new(false),
        advanced: AtomicBool::new(false),
        sync_shared,
        sync: Mutex::new(None),
        clock_out,
    });
    app.apply_sync();
    // Open the output before listing devices: PipeWire's libjack takes the
    // buffer request from the first client.
    app.open_output();
    {
        let app = app.clone();
        std::thread::spawn(move || {
            let list = audio::list_devices(&app.options());
            *app.devices.lock().unwrap_or_else(|e| e.into_inner()) = list;
            app.shared.wake();
        });
    }
    let _ = APP.set(Box::new(Hooks::<P>(app.clone())));
    if let Some(path) = record {
        let mut rec = app.recorder.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = rec.start(std::path::Path::new(&path)) {
            eprintln!("{slug}: cannot record to {path}: {e}");
        }
    }
    // Housekeeping: drain the editor's host queue, save the session now
    // and then, follow MIDI ports, notice a dead output and reopen it.
    let house = {
        let app = app.clone();
        std::thread::spawn(move || {
            let mut edits: Vec<Edit> = Vec::new();
            let mut last_save = Instant::now();
            let mut last_blocks = 0;
            let mut stalled = 0;
            let mut midi_gen = u64::MAX;
            let mut midi_act = 0;
            let mut tempo_link = TempoLink::default();
            let mut ext = ExtClock::default();
            let mut last_line = String::new();
            while !STOP.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(50));
                if RAISE.swap(false, Ordering::AcqRel) {
                    app.shared.fullscreen_request.store(3, Ordering::Release);
                    app.shared.wake();
                }
                // NIRU SYNC: the tempo parameter and the group's tempo,
                // a followed MIDI clock onto the timeline, the clock
                // out's lead, the line shown.
                if let Some(i) = P::app_tempo_param() {
                    if let Some(tl) = app.sync_shared.timeline().filter(|_| app.sync_shared.active()) {
                        match tempo_link.step(app.shared.get(i), tl.tempo) {
                            Link::Publish(b) => {
                                app.with_sync(|x| x.set_tempo(b));
                            }
                            Link::Adopt(b) => {
                                app.shared.set(i, b as f32);
                                tempo_link.param = app.shared.get(i);
                                app.shared.wake();
                            }
                            Link::None => {}
                        }
                    } else {
                        tempo_link = TempoLink::default();
                    }
                }
                ext.step(&app.live, |e| {
                    app.with_sync(|x| match e {
                        ExtEvent::Lead(on) => x.set_external(on),
                        ExtEvent::Place(tl) => x.set_timeline(tl),
                        ExtEvent::Stop => x.set_playing(false),
                    });
                });
                if let Some(c) = &app.clock_out {
                    let block = app.settings().buffer as i64 * 1_000_000_000 / 48_000;
                    c.set_lead_ns(app.live.latency_ns.load(Ordering::Relaxed) + block);
                }
                let line = app.sync_view().0;
                if line != last_line {
                    last_line = line;
                    app.shared.wake();
                }
                edits.clear();
                app.shared.take_edits(&mut edits, true);
                app.shared.take_performed(|_, _| {});
                if let Some(m) = &app.midi {
                    // Ports came or went (the list and the light).
                    let g = m.generation();
                    let a = m.activity_total();
                    if g != midi_gen || a != midi_act {
                        midi_gen = g;
                        midi_act = a;
                        app.shared.wake();
                    }
                }
                {
                    let mut rec = app.recorder.lock().unwrap_or_else(|e| e.into_inner());
                    if rec.recording() && rec.full() {
                        if let Ok(r) = rec.stop() {
                            drop(rec);
                            app.say(&format!("THE FILE IS FULL: SAVED {}", r.path.display()));
                        }
                    }
                }
                if last_save.elapsed() > Duration::from_secs(5) {
                    last_save = Instant::now();
                    save_session::<P>(&app.shared, &mut last_saved);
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
                // The status goes after a while: show that too.
                if app.status.lock().is_ok_and(|s| {
                    !s.0.is_empty() && (8000..8050).contains(&(s.1.elapsed().as_millis() as u64))
                }) {
                    app.shared.wake();
                }
            }
            save_session::<P>(&app.shared, &mut last_saved);
        })
    };
    let mut code = 0;
    if gui {
        let espec = niruaudio::plugin::editor_spec::<P>();
        if let Err(e) = niruaudio::gui::window::run_app(
            espec,
            P::info(),
            P::params(),
            P::factory_presets(),
            shared.clone(),
            name,
            None,
            &STOP,
        ) {
            no_window(&e);
            code = appx::EXIT_NO_WINDOW;
        }
        STOP.store(true, Ordering::Release);
    } else {
        let audio = app.state().audio;
        eprintln!("{slug}: playing without a window ({audio}), Ctrl+C stops");
        while !STOP.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = house.join();
    // Say goodbye to the group (the next oldest app leads).
    *app.sync.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if app.clock_out.as_ref().is_some_and(|c| c.sending()) {
        // The clock out sees sync gone and sends Stop.
        std::thread::sleep(Duration::from_millis(40));
    }
    if let Ok(mut rec) = app.recorder.lock() {
        if rec.recording() {
            match rec.stop() {
                Ok(r) => eprintln!(
                    "{slug}: recorded {} ({} frames, {} lost)",
                    r.path.display(),
                    r.frames,
                    r.dropped
                ),
                Err(e) => eprintln!("{slug}: recording failed: {e}"),
            }
        }
    }
    *app.output.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if code != 0 {
        std::process::exit(code);
    }
}

/// What to do about the tempo parameter and the group's tempo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    None,
    /// The parameter was moved here: the group takes it.
    Publish(f64),
    /// The group's tempo changed: the parameter takes it.
    Adopt(f64),
}

/// Keeps the app's tempo parameter and the group's tempo together without
/// an echo: a change on one side goes to the other once.
#[derive(Clone, Copy, Debug, Default)]
struct TempoLink {
    /// The parameter and the group's tempo as last seen (NaN: not yet).
    param: f32,
    group: f64,
    started: bool,
}

impl TempoLink {
    fn step(&mut self, param: f32, group: f64) -> Link {
        if !self.started {
            // Joining: the group's tempo wins (the app's own counted when
            // it was the first: then they are the same).
            self.started = true;
            self.param = param;
            self.group = group;
            return if (param as f64 - group).abs() > 1e-3 {
                Link::Adopt(group)
            } else {
                Link::None
            };
        }
        if (param - self.param).abs() > 1e-4 {
            self.param = param;
            self.group = param as f64;
            return Link::Publish(param as f64);
        }
        if (group - self.group).abs() > 1e-6 {
            self.group = group;
            return Link::Adopt(group);
        }
        Link::None
    }
}

enum ExtEvent {
    Lead(bool),
    Place(Timeline),
    Stop,
}

/// Puts a followed MIDI clock on the sync timeline: its tempo, its start
/// and stop, and its beat now and then (every two seconds and on a tempo
/// change), so the other apps follow the clock through the group.
#[derive(Default)]
struct ExtClock {
    running: bool,
    last_bpm: f64,
    last_place: i64,
}

impl ExtClock {
    fn step(&mut self, live: &Live, mut f: impl FnMut(ExtEvent)) {
        let running = live.clock_running.load(Ordering::Relaxed);
        let now = nsync::now_ns();
        if running != self.running {
            self.running = running;
            f(ExtEvent::Lead(running));
            if !running {
                f(ExtEvent::Stop);
                return;
            }
            self.last_place = 0;
        }
        if !running {
            return;
        }
        let bpm = f64::from_bits(live.ext_bpm.load(Ordering::Relaxed));
        let t = live.ext_ns.load(Ordering::Relaxed);
        let beats = f64::from_bits(live.ext_beats.load(Ordering::Relaxed));
        if bpm < 20.0 || t == 0 {
            return;
        }
        if (bpm - self.last_bpm).abs() > 0.2 || now - self.last_place > 2_000_000_000 {
            self.last_bpm = bpm;
            self.last_place = now;
            f(ExtEvent::Place(Timeline {
                tempo: bpm,
                anchor_ns: t,
                anchor_beat: beats,
                playing: true,
            }));
        }
    }
}

struct Hooks<P: AppPlugin>(Arc<App<P>>);

impl<P: AppPlugin> AppHooks for Hooks<P> {
    fn state(&self) -> AppState {
        self.0.state()
    }
    fn act(&self, a: AppAction) {
        self.0.act(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = Settings {
            backend: Backend::Alsa,
            device: Some("hw:CARD=X,DEV=0".into()),
            buffer: 512,
            midi: "Some Keys: Some Keys MIDI 1".into(),
            channel: 7,
            clock_in: true,
            sync: false,
            sync_lan: true,
            clock_out: ClockMode::Always,
        };
        assert_eq!(Settings::parse(&s.text()), s);
        // Sync is on (AUTO) for a file from before 0.31.
        assert!(Settings::parse("backend = auto\n").sync);
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("channel = 99\n").channel, 16);
    }

    #[test]
    fn midi_defaults_to_hardware_and_old_files_follow() {
        assert_eq!(Settings::default().midi, "auto");
        // A file from before 0.30 always said "all": it gets the new
        // default; a port or "none" someone chose stays.
        assert_eq!(Settings::parse("midi = all\n").midi, "auto");
        assert_eq!(Settings::parse("midi = none\n").midi, "none");
        assert_eq!(Settings::parse("midi = A: b\n").midi, "A: b");
        // "All inputs" picked since 0.30 stays.
        let s = Settings {
            midi: "all".into(),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.text()).midi, "all");
    }

    #[test]
    fn channel_filter_passes_only_its_channel() {
        assert!(channel_passes([0x90, 60, 100], 0));
        assert!(channel_passes([0x93, 60, 100], 4));
        assert!(!channel_passes([0x93, 60, 100], 5));
        // Clock and other system messages always pass.
        assert!(channel_passes([0xf8, 0, 0], 5));
    }

    #[test]
    fn the_tempo_parameter_and_the_group_follow_each_other_once() {
        let mut l = TempoLink::default();
        // Joining a group at 72 with the parameter at 90: the app takes 72.
        assert_eq!(l.step(90.0, 72.0), Link::Adopt(72.0));
        l.param = 72.0;
        assert_eq!(l.step(72.0, 72.0), Link::None);
        // The knob moves: the group takes it, once.
        assert_eq!(l.step(80.0, 72.0), Link::Publish(80.0));
        assert_eq!(l.step(80.0, 80.0), Link::None);
        // Another app moves the group: the knob follows, once.
        assert_eq!(l.step(80.0, 95.0), Link::Adopt(95.0));
        l.param = 95.0;
        assert_eq!(l.step(95.0, 95.0), Link::None);
        // A tempo the parameter cannot reach (clamped): no echo.
        assert_eq!(l.step(95.0, 250.0), Link::Adopt(250.0));
        l.param = 200.0;
        assert_eq!(l.step(200.0, 250.0), Link::None);
        assert_eq!(fmt_bpm(72.0), "72 BPM");
        assert_eq!(fmt_bpm(72.5), "72.5 BPM");
    }

    #[test]
    fn local_stamp_shape() {
        let s = local_stamp(1_765_000_000);
        assert_eq!(s.len(), "2026-12-16-213005".len());
        assert_eq!(s.as_bytes()[4], b'-');
    }

    /// The recorder writes a valid 32-bit float stereo WAV of what it was
    /// given.
    #[test]
    fn recorder_writes_float_wav() {
        let dir = std::env::temp_dir().join(format!("niruapp-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("take.wav");
        let (mut rec, mut tap) = Recorder::new(48000);
        rec.start(&path).unwrap();
        let l: Vec<f32> = (0..256).map(|i| (i as f32 / 256.0) - 0.5).collect();
        let r: Vec<f32> = l.iter().map(|x| -x).collect();
        for _ in 0..40 {
            tap.push(&l, &r);
        }
        std::thread::sleep(Duration::from_millis(100));
        let done = rec.stop().unwrap();
        assert_eq!(done.frames, 40 * 256);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[20..22], &3u16.to_le_bytes(), "IEEE float");
        assert_eq!(&bytes[34..36], &32u16.to_le_bytes(), "32 bits");
        let w = niruaudio::wav::parse(&bytes).unwrap();
        assert_eq!(w.sample_rate, 48000);
        assert_eq!(w.channels.len(), 2);
        assert_eq!(w.channels[0].len(), 40 * 256);
        assert!((w.channels[0][3] - l[3]).abs() < 1e-6);
        assert!((w.channels[1][3] - r[3]).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
