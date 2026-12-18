//! NIRUDAMB as a standalone instrument: the same engine, patches and set
//! lists as the plugin, played from MIDI keyboards through JACK (PipeWire)
//! or ALSA, with a live view, tap tempo, MIDI clock in, a panic button,
//! full screen, recording the set to WAV and the last session restored.
//! Every MIDI device is heard; the SETUP page routes each one to the
//! channels (and the global controls) it plays, remembered by name. An
//! audio input (capture device) feeds the Input source and Resample.
//!
//!   nirudamb [--no-gui] [--backend auto|jack|alsa|null] [--device ID]
//!            [--buffer FRAMES] [--midi all|none|"Client: Port"]
//!            [--input ID|none] [--input-mode stereo|mono|left|right]
//!            [--set FILE] [--record FILE.wav] [--stems] [--list-devices]
//!            [--list-midi] [--list-inputs]
//!
//! RECORD writes the mix to ~/Music/NIRUDAMB; with STEMS on (SETUP, or
//! `--stems`) it writes a session folder there instead: the mix, each
//! channel, PULSE and the FX return, all from the next bar line
//! (`nirudamb::stems`).
//!
//! One NIRUDAMB runs per user: a second start asks the first one's window
//! to come up and exits with 3. Without a window (no X display) it says so
//! on stderr and as a desktop notification and exits with 4; `--no-gui`
//! plays without a window on purpose.
use niruaudio::plugin::{new_shared, save_state, Note, Plugin, Transport};
use niruaudio::shared::{Edit, Gesture, Shared};
use nirudamb::app::{self as appx, Instance};
use nirudamb::clockin::ClockIn;
use nirudamb::params::*;
use nirudamb::routing::{self, route_block, Routes, SlotMasks, SlotNotes};
use nirudamb::stems::{StemBufs, StemFormat, StemRecorder, StemTap};
use nirudamb::ui::{AppAction, AppHooks, AppState, APP};
use nirudamb::NiruDamb;
use niruio::audio::{self, Backend, Capture, CaptureMode, Device, Options, Output, Source};
use niruio::clockout::ClockMode;
use niruio::midi::{MidiIn, MidiPort, MidiReader, Selection};
use niruio::sync::Follower;
use niruio::syncapp::{AppSync, ExtInfo};
use niruio::recorder::{RecordTap, Recorder};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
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
    /// "all", "none" or (before 0.19, or from --midi) one port's name.
    midi: String,
    clock_in: bool,
    /// The capture device's id (None: no audio input).
    input: Option<String>,
    input_mode: CaptureMode,
    /// Each MIDI device's channels, by name.
    routes: Routes,
    /// The time signature PULSE and the bar lines follow (`ui::METERS`).
    meter: (u32, u32),
    /// RECORD writes stems too, as 32-bit float (else 24-bit).
    stems: bool,
    stem_float: bool,
    /// NIRU SYNC on (AUTO, the default), over the LAN, MIDI clock out.
    sync: bool,
    sync_lan: bool,
    clock_out: ClockMode,
}

/// The SETUP page's input modes (`ui::INPUT_MODES`), in order.
const CAPTURE_MODES: [CaptureMode; 4] = [
    CaptureMode::Stereo,
    CaptureMode::Mono,
    CaptureMode::Left,
    CaptureMode::Right,
];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            backend: Backend::Auto,
            device: None,
            buffer: 256,
            midi: "all".into(),
            clock_in: false,
            input: None,
            input_mode: CaptureMode::Stereo,
            routes: Routes::default(),
            meter: (4, 4),
            stems: false,
            stem_float: false,
            sync: true,
            sync_lan: false,
            clock_out: ClockMode::Leader,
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
                "midi" => s.midi = if v.is_empty() { "all".into() } else { v },
                "clock_in" => s.clock_in = v == "1",
                "input" => s.input = (!v.is_empty() && v != "none").then_some(v),
                "input_mode" => s.input_mode = CaptureMode::parse(&v).unwrap_or_default(),
                "route" => s.routes.read_line(&v),
                "meter" => s.meter = nirudamb::ui::parse_meter(&v).unwrap_or((4, 4)),
                "stems" => s.stems = v == "1",
                "stem_format" => s.stem_float = v == "float",
                "sync" => s.sync = v != "off",
                "sync_lan" => s.sync_lan = v == "1",
                "clock_out" => s.clock_out = ClockMode::parse(&v).unwrap_or_default(),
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
        let mut text = format!(
            "# NIRUDAMB standalone settings\nbackend = {backend}\ndevice = {}\nbuffer = {}\nmidi = {}\nclock_in = {}\ninput = {}\ninput_mode = {}\nmeter = {}/{}\nstems = {}\nstem_format = {}\nsync = {}\nsync_lan = {}\nclock_out = {}\n",
            self.device.clone().unwrap_or_default(),
            self.buffer,
            self.midi,
            self.clock_in as u8,
            self.input.clone().unwrap_or_else(|| "none".into()),
            self.input_mode.name(),
            self.meter.0,
            self.meter.1,
            self.stems as u8,
            if self.stem_float { "float" } else { "24" },
            if self.sync { "auto" } else { "off" },
            self.sync_lan as u8,
            self.clock_out.key(),
        );
        text.push_str(
            "# MIDI devices: targets (bits 0-5 channels 1-6, bit 6 PULSE, bit 7 global) and name\n",
        );
        for (k, m) in &self.routes.saved {
            text.push_str(&format!("route = {}\n", Routes::line(k, *m)));
        }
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
    /// The time signature: numerator << 8 | denominator.
    meter: AtomicU32,
    /// MIDI clock tempo (BPM × 1000), 0 when no clock runs.
    clock_bpm: AtomicU32,
    blocks: AtomicU64,
    /// NIRU SYNC: the output latency (ns), the last block's song position
    /// (f64 bits) and whether the group played, a followed MIDI clock's
    /// last block (time, beats, tempo) and whether it runs.
    latency_ns: AtomicI64,
    pos: AtomicU64,
    pos_playing: AtomicBool,
    ext_running: AtomicBool,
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

/// The audio thread's state.
struct Rt {
    plugin: NiruDamb,
    shared: Arc<Shared>,
    values: Vec<f32>,
    gen: u64,
    reader: Option<MidiReader>,
    notes: Vec<Note>,
    /// This block's notes with their port slots, before sorting.
    pending: Vec<(Note, u16)>,
    masks: Arc<SlotMasks>,
    /// What each port holds down (let go when it is unplugged).
    held: SlotNotes,
    tap: Option<RecordTap>,
    /// The stem recorder's audio half (the engine fills its stem buffers
    /// while it is armed).
    stem_tap: Option<StemTap>,
    clock: ClockIn,
    live: Arc<Live>,
    sr: f32,
    /// The hardware knobs K1 to K8 (CC 70 to 77, `niruaudio::hw`).
    knobs: niruaudio::hw::BlockKnobs,
    /// NIRU SYNC's timeline and the block placer.
    sync: Arc<niruio::sync::Shared>,
    follower: Follower,
}

impl Rt {
    /// One block. `input` is the audio input (silence without one): the
    /// engine reads it from `l`, `r` before it writes its output there.
    fn render(&mut self, input: (&[f32], &[f32]), l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        for (o, i) in [(&mut *l, input.0), (&mut *r, input.1)] {
            let k = i.len().min(o.len());
            o[..k].copy_from_slice(&i[..k]);
            o[k..].fill(0.0);
        }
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
        self.pending.clear();
        let now = now_ns();
        let block_ns = n as f64 * 1e9 / self.sr as f64;
        if let Some(rd) = self.reader.as_mut() {
            while let Some(ev) = rd.pop() {
                if self.clock.message(ev.data, ev.time_ns) {
                    continue;
                }
                self.held.message(ev.port_index, ev.data);
                let age = now.saturating_sub(ev.time_ns) as f64;
                let off = (n as f64 - age / block_ns * n as f64).clamp(0.0, (n - 1) as f64) as u32;
                if let Some(note) = Note::from_midi(off, ev.data) {
                    if self.pending.len() < MAX_NOTES {
                        self.pending.push((note, ev.port_index));
                    }
                }
            }
        }
        // A device unplugged with keys or its pedal down: let them go.
        let pending = &mut self.pending;
        self.held.release_gone(self.masks.present(), |note, slot| {
            if pending.len() < MAX_NOTES {
                pending.push((note, slot));
            }
        });
        route_block(
            &mut self.pending,
            &self.masks,
            &mut self.notes,
            &mut self.plugin.damb,
        );
        self.knobs
            .apply::<NiruDamb>(&self.shared, &mut self.notes, &mut self.values, n, self.sr);
        if self.live.panic.swap(false, Ordering::AcqRel) {
            self.plugin.damb.panic_pending = true;
        }
        // The tempo: MIDI clock when asked and running, else the NIRU SYNC
        // group's (PULSE and the bar lines on its beat), else the patch's
        // own. The app always plays.
        let follow = self.live.clock_in.load(Ordering::Relaxed);
        let clock_alive = now.saturating_sub(self.clock.last_ns()) < 500_000_000;
        let t = if follow && clock_alive && (self.clock.bpm() > 20.0 || self.clock.running()) {
            self.follower.reset();
            let bpm = match self.clock.bpm() {
                b if b > 20.0 => b,
                _ => self.values[TEMPO].clamp(30.0, 300.0) as f64,
            };
            self.live
                .clock_bpm
                .store((bpm * 1000.0) as u32, Ordering::Relaxed);
            // The block plays what came in during the last one: it starts
            // a block's time ago on the clock.
            let t0 = now.saturating_sub(block_ns as u64);
            match self.clock.block(t0, n, self.sr, bpm) {
                Some((beats, tempo)) => {
                    let l = &self.live;
                    l.ext_running.store(true, Ordering::Relaxed);
                    l.ext_ns.store(t0 as i64, Ordering::Relaxed);
                    l.ext_beats.store(beats.to_bits(), Ordering::Relaxed);
                    l.ext_bpm.store(bpm.to_bits(), Ordering::Relaxed);
                    l.pos.store(beats.to_bits(), Ordering::Relaxed);
                    l.pos_playing.store(true, Ordering::Relaxed);
                    Transport {
                        offline: false,
                        playing: true,
                        tempo,
                        beats: Some(beats),
                        ..Default::default()
                    }
                }
                None => {
                    self.live.ext_running.store(false, Ordering::Relaxed);
                    self.live.pos_playing.store(false, Ordering::Relaxed);
                    Transport {
                        offline: false,
                        playing: false,
                        tempo: bpm,
                        beats: None,
                        ..Default::default()
                    }
                }
            }
        } else if let Some(tl) = self.sync.timeline().filter(|_| self.sync.active()) {
            self.live.clock_bpm.store(0, Ordering::Relaxed);
            self.live.ext_running.store(false, Ordering::Relaxed);
            let lat = self.live.latency_ns.load(Ordering::Relaxed);
            let b = self
                .follower
                .block(&tl, now as i64, n, self.sr as f64, lat);
            self.live.pos.store(b.beats.to_bits(), Ordering::Relaxed);
            self.live.pos_playing.store(b.playing, Ordering::Relaxed);
            Transport {
                offline: false,
                playing: true,
                tempo: b.group_tempo,
                beats: Some(b.beats.max(0.0)),
                ..Default::default()
            }
        } else {
            self.follower.reset();
            self.live.clock_bpm.store(0, Ordering::Relaxed);
            self.live.ext_running.store(false, Ordering::Relaxed);
            self.live.pos_playing.store(false, Ordering::Relaxed);
            Transport {
                offline: false,
                playing: true,
                tempo: 0.0,
                beats: None,
                ..Default::default()
            }
        };
        let m = self.live.meter.load(Ordering::Relaxed);
        let t = Transport {
            tsig: Some((m >> 8, m & 0xff)),
            ..t
        };
        let stems_on = self.stem_tap.as_ref().is_some_and(|s| s.armed());
        if let Some(s) = self.plugin.damb.stems.as_mut() {
            s.on = stems_on;
        }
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
        if let (Some(tap), Some(s)) = (self.stem_tap.as_mut(), self.plugin.damb.stems.as_ref()) {
            let bpm = self.shared.scope[nirudamb::damb::scope::BPM].get();
            tap.push(&l[..n], &r[..n], s, self.plugin.damb.bar_in_block, bpm);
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
        self.render_duplex((&[], &[]), l, r);
    }

    fn render_duplex(&mut self, input: (&[f32], &[f32]), l: &mut [f32], r: &mut [f32]) {
        match self.0.try_lock() {
            Ok(mut rt) => rt.render(input, l, r),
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
    /// Capture devices (listed on a worker thread).
    inputs: Mutex<Vec<Device>>,
    /// The input's peak, held and falling for the meter (f32 bits).
    in_level: AtomicU32,
    settings: Mutex<Settings>,
    midi: Option<MidiIn>,
    masks: Arc<SlotMasks>,
    /// A single port chosen before 0.19 (or with --midi): turned into
    /// routing (that device everything, the others nothing) once the ports
    /// are known.
    migrate: Mutex<Option<String>>,
    recorder: Mutex<Recorder>,
    stems: Mutex<StemRecorder>,
    taps: Mutex<Vec<Instant>>,
    status: Mutex<(String, Instant)>,
    fullscreen: AtomicBool,
    /// SETUP lists every output device (raw hw:, HDMI) too.
    advanced: AtomicBool,
    /// NIRU SYNC and the MIDI clock out.
    sync: AppSync,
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
        o.capture = s.input.as_ref().map(|id| Capture {
            device: Some(id.clone()),
            mode: s.input_mode,
        });
        o
    }

    /// The routing table's rows as the page shows them.
    fn route_rows(&self) -> Vec<routing::RouteRow> {
        let ports: Vec<(String, String, u32, bool)> = match &self.midi {
            Some(m) => m
                .ports()
                .iter()
                .map(|p| (p.key(), p.label(), m.activity(p.slot), true))
                .collect(),
            None => Vec::new(),
        };
        let s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = routing::rows(&s.routes, &ports);
        // Not every device heard (--midi none, or one device): the others
        // show off, as they are.
        let sel = Selection::from_text(&s.midi);
        if sel != Selection::All {
            let heard: Vec<String> = match &self.midi {
                Some(m) => m
                    .ports()
                    .iter()
                    .filter(|p| is_heard(&sel, p))
                    .map(|p| p.key())
                    .collect(),
                None => Vec::new(),
            };
            appx::mute_unheard(&mut rows, |r| heard.contains(&r.key));
        }
        rows
    }

    /// Hand the saved routing to the audio thread (port slots change as
    /// devices come and go). Also turns a single-port choice into routing
    /// once that port is known.
    fn refresh_masks(&self) {
        let Some(m) = &self.midi else {
            return;
        };
        let ports = m.ports();
        let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let mut mig = self.migrate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(want) = mig.as_ref() {
            if ports.iter().any(|p| &p.key() == want || &p.name == want) {
                for p in &ports {
                    let on = &p.key() == want || &p.name == want;
                    s.routes
                        .set(&p.key(), if on { routing::ROUTE_DEFAULT } else { 0 });
                }
                *mig = None;
                s.midi = "all".into();
                s.save();
                m.select(Selection::All);
            }
        }
        let keys: Vec<(u16, String)> = ports.iter().map(|p| (p.slot, p.key())).collect();
        self.masks
            .refresh(&s.routes, keys.iter().map(|(sl, k)| (*sl, k.as_str())));
        self.masks.set_present(keys.iter().map(|(sl, _)| *sl));
    }

    fn input_names(&self) -> (Vec<String>, usize) {
        let s = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let d = self.inputs.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = vec!["No input".to_string()];
        let mut sel = 0;
        for x in d.iter() {
            if s.input.as_ref() == Some(&x.id) {
                sel = v.len();
            }
            v.push(x.name.clone());
        }
        if let (Some(id), 0) = (&s.input, sel) {
            v.push(format!("{id} (not found)"));
            sel = v.len() - 1;
        }
        (v, sel)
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
                    // The app keeps its loops as WAV files, not in its state.
                    rt.plugin
                        .handoff()
                        .keep_loops
                        .store(false, std::sync::atomic::Ordering::Release);
                    rt.sr = rate;
                    self.shared.sample_rate.set(rate);
                    rt.plugin.damb.stems = Some(Box::new(StemBufs::new()));
                    let mut rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
                    if !rec.recording() {
                        let (r2, tap) = Recorder::new(rate as u32);
                        *rec = r2;
                        rt.tap = Some(tap);
                    }
                    let mut st = self.stems.lock().unwrap_or_else(|e| e.into_inner());
                    if st.recording() {
                        let _ = st.stop();
                    }
                    let (s2, tap) = StemRecorder::new(rate as u32);
                    *st = s2;
                    rt.stem_tap = Some(tap);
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
                        "THE AUDIO SERVER RUNS {got} FRAMES; {wanted} APPLIES AFTER A RESTART OF NIRUDAMB"
                    ));
                }
                *out = Some(o);
            }
            Err(e) => self.say(&format!("NO AUDIO: {e}")),
        }
    }

    /// Start or stop NIRU SYNC as the settings say.
    fn apply_sync(&self) {
        let (on, lan) = self
            .settings
            .lock()
            .map(|s| (s.sync, s.sync_lan))
            .unwrap_or((true, false));
        let tempo = self.shared.get(TEMPO) as f64;
        if let Err(e) = self.sync.apply(on, lan, tempo) {
            self.say(&format!("NO SYNC: {e}"));
        }
    }

    fn ext(&self) -> ExtInfo {
        let l = &self.live;
        ExtInfo {
            running: l.ext_running.load(Ordering::Relaxed),
            t_ns: l.ext_ns.load(Ordering::Relaxed),
            beats: f64::from_bits(l.ext_beats.load(Ordering::Relaxed)),
            bpm: f64::from_bits(l.ext_bpm.load(Ordering::Relaxed)),
        }
    }

    fn pos(&self) -> (f64, bool) {
        (
            f64::from_bits(self.live.pos.load(Ordering::Relaxed)),
            self.live.pos_playing.load(Ordering::Relaxed),
        )
    }

    /// The chosen device's index in `devices` (None: the default).
    fn chosen_device(&self) -> Option<usize> {
        let (backend, device) = {
            let s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
            (s.backend, s.device.clone())
        };
        if backend == Backend::Auto && device.is_none() {
            return None;
        }
        let d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        d.iter()
            .position(|x| x.backend == backend && Some(&x.id) == device.as_ref())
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
                None => "Default (JACK or PipeWire, else ALSA)".to_string(),
            })
            .collect();
        (v, sel, hidden)
    }

    /// Starts a stem take: a session folder named after the time and the
    /// patch, the take from the next bar line.
    fn start_stems(&self, st: &mut StemRecorder) {
        let sh = &self.shared;
        let (meter, float) = {
            let s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
            (s.meter, s.stem_float)
        };
        let v = sh.snapshot();
        let sources: [&str; CHANNELS] =
            std::array::from_fn(|c| SOURCES[(v[ch(c, C_SOURCE)] as usize).min(SOURCES.len() - 1)]);
        let patch = sh.preset_name();
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let stamp = local_stamp(secs);
        let dir = music_dir().join(format!("{stamp} {}", nirudamb::stems::clean_name(&patch)));
        let key = if v[K_ON] as usize != 0 {
            format!(
                "{} {}",
                ROOTS[(v[K_ROOT] as usize).min(11)],
                MODES[(v[K_MODE] as usize).min(MODES.len() - 1)]
            )
        } else {
            "free".to_string()
        };
        let set = sh.string(STR_SET);
        let set = std::path::Path::new(&set)
            .file_stem()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let info = nirudamb::stems::SessionInfo {
            patch,
            set,
            tempo: sh.scope[nirudamb::damb::scope::BPM].get(),
            meter,
            key,
            rate: st.rate(),
            started: stamp,
        };
        let names = nirudamb::stems::file_names(&sources);
        let format = if float {
            StemFormat::Float32
        } else {
            StemFormat::Pcm24
        };
        match st.start(&dir, &names, format, info) {
            Ok(()) => self.say("STEMS: RECORDING FROM THE NEXT BAR"),
            Err(e) => self.say(&format!("CANNOT RECORD STEMS: {e}")),
        }
    }

    fn stop_stems(&self, st: &mut StemRecorder) {
        match st.stop() {
            Ok(t) => match &t.error {
                Some(e) => self.say(&format!("STEMS STOPPED: {}", e.to_uppercase())),
                None => self.say(&format!("SAVED STEMS IN {}", t.dir.display())),
            },
            Err(e) => self.say(&format!("STEM RECORDING FAILED: {e}")),
        }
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
        let view = self.sync.view(self.pos(), self.ext());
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
        let midi_routes = self.route_rows();
        let (devices, device, devices_hidden) = self.device_names();
        let (inputs, input) = self.input_names();
        let (input_alive, input_name) = match self
            .output
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            Some(o) if o.has_capture() => (o.capture_alive(), o.capture_name()),
            _ => (false, String::new()),
        };
        let rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
        let stems = self.stems.lock().unwrap_or_else(|e| e.into_inner());
        let record_info = if stems.recording() {
            if stems.waiting() {
                "REC STEMS: WAITING FOR THE BAR".to_string()
            } else {
                let secs = stems.frames() / stems.rate().max(1) as u64;
                let lost = stems.dropped();
                format!(
                    "REC STEMS {:02}:{:02}  {} FILES{}",
                    secs / 60,
                    secs % 60,
                    stems.file_count(),
                    if lost > 0 {
                        format!("  {lost} FRAMES LOST")
                    } else {
                        String::new()
                    }
                )
            }
        } else if rec.recording() {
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
            devices,
            device,
            devices_hidden,
            advanced: self.advanced.load(Ordering::Relaxed),
            buffers: BUFFERS.to_vec(),
            buffer: BUFFERS.iter().position(|b| *b == s.buffer).unwrap_or(2),
            midi_routes,
            midi_missing: self.midi.is_none(),
            midi_off: Selection::from_text(&s.midi) == Selection::None,
            inputs,
            input,
            input_mode: CAPTURE_MODES
                .iter()
                .position(|m| *m == s.input_mode)
                .unwrap_or(0),
            input_level: f32::from_bits(self.in_level.load(Ordering::Relaxed)),
            input_alive,
            input_name,
            midi_channel: MIDI_CHANNELS.get(ch).copied().unwrap_or("Omni").to_string(),
            recording: rec.recording() || stems.recording(),
            record_info,
            clock_in: s.clock_in,
            meter: format!("{}/{}", s.meter.0, s.meter.1),
            fullscreen: self.fullscreen.load(Ordering::Relaxed),
            xruns,
            status,
            stems: s.stems,
            stem_float: s.stem_float,
            sync: s.sync && !niruio::syncapp::env_off(),
            sync_lan: s.sync_lan,
            sync_line: view.line,
            sync_lead: view.lead,
            clock_out: s.clock_out.key().to_uppercase(),
            clock_sending: self.sync.clock_sending(),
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
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    match row.and_then(|k| d.get(k)) {
                        Some(x) => {
                            s.backend = x.backend;
                            s.device = Some(x.id.clone());
                        }
                        None => {
                            s.backend = Backend::Auto;
                            s.device = None;
                        }
                    }
                    s.save();
                }
                self.open_output();
            }
            AppAction::Advanced => {
                self.advanced.fetch_xor(true, Ordering::Relaxed);
            }
            AppAction::Buffer(i) => {
                {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    s.buffer = BUFFERS[i.min(BUFFERS.len() - 1)];
                    s.save();
                }
                self.open_output();
            }
            AppAction::Route { device, bit } => {
                let rows = self.route_rows();
                let Some(row) = rows.get(device) else {
                    return;
                };
                {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    // Not every device heard (--midi): the table showed the
                    // others off; they stay off when every device is heard
                    // from now on, as the table says.
                    let sel = Selection::from_text(&s.midi);
                    if sel != Selection::All {
                        if let Some(m) = &self.midi {
                            for p in m.ports().iter().filter(|p| !is_heard(&sel, p)) {
                                s.routes.set(&p.key(), 0);
                            }
                        }
                        if row.mask == 0 {
                            s.routes.set(&row.key, 0);
                        }
                    }
                    s.routes.toggle(&row.key, bit);
                    s.save();
                }
                if let Some(m) = &self.midi {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    if s.midi != "all" {
                        s.midi = "all".into();
                        s.save();
                        m.select(Selection::All);
                    }
                }
                *self.migrate.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.refresh_masks();
            }
            AppAction::Input(i) => {
                {
                    let d = self.inputs.lock().unwrap_or_else(|e| e.into_inner());
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    let want = if i == 0 {
                        None
                    } else {
                        match d.get(i - 1) {
                            Some(x) => Some(x.id.clone()),
                            // The remembered one that is missing: keep it.
                            None => s.input.clone(),
                        }
                    };
                    if want == s.input {
                        return;
                    }
                    s.input = want;
                    s.save();
                }
                self.open_output();
            }
            AppAction::InputMode(i) => {
                let reopen = {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    let m = CAPTURE_MODES[i.min(CAPTURE_MODES.len() - 1)];
                    if m == s.input_mode {
                        return;
                    }
                    s.input_mode = m;
                    s.save();
                    s.input.is_some()
                };
                if reopen {
                    self.open_output();
                }
            }
            AppAction::MidiChannel => {
                let c = (self.shared.get(MIDI_CH) as usize + 1) % MIDI_CHANNELS.len();
                self.shared.edit(MIDI_CH, c as f32, Gesture::Single);
            }
            AppAction::Record => {
                let stems_on = self.settings.lock().map(|s| s.stems).unwrap_or(false);
                let mut st = self.stems.lock().unwrap_or_else(|e| e.into_inner());
                let mut rec = self.recorder.lock().unwrap_or_else(|e| e.into_inner());
                if st.recording() {
                    drop(rec);
                    self.stop_stems(&mut st);
                } else if stems_on && !rec.recording() {
                    drop(rec);
                    self.start_stems(&mut st);
                } else if rec.recording() {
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
            AppAction::Meter => {
                let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                s.meter = nirudamb::ui::next_meter(s.meter);
                self.live
                    .meter
                    .store(s.meter.0 << 8 | s.meter.1, Ordering::Release);
                s.save();
            }
            AppAction::ClockIn => {
                let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                s.clock_in = !s.clock_in;
                self.live.clock_in.store(s.clock_in, Ordering::Release);
                s.save();
            }
            AppAction::Stems => {
                let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                s.stems = !s.stems;
                s.save();
            }
            AppAction::Sync => {
                {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    s.sync = !s.sync;
                    s.save();
                }
                self.apply_sync();
                if niruio::syncapp::env_off() {
                    self.say("NIRUAPP_SYNC=off IS SET: SYNC STAYS OFF");
                }
            }
            AppAction::SyncLan => {
                {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    s.sync_lan = !s.sync_lan;
                    s.save();
                }
                self.apply_sync();
            }
            AppAction::ClockOut => {
                let m = {
                    let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                    s.clock_out = s.clock_out.next();
                    s.save();
                    s.clock_out
                };
                if !self.sync.set_clock_mode(m) {
                    self.say("NO MIDI: NO CLOCK OUT");
                }
            }
            AppAction::StemFormat => {
                let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
                s.stem_float = !s.stem_float;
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
/// A second start asked this one's window to come up (SIGUSR1).
static RAISE: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Release);
}

extern "C" fn on_raise(_: libc::c_int) {
    RAISE.store(true, Ordering::Release);
}

/// Whether the MIDI input hears port `p` with selection `sel`.
fn is_heard(sel: &Selection, p: &MidiPort) -> bool {
    match sel {
        Selection::Auto => p.hardware,
        Selection::All => true,
        Selection::None => false,
        Selection::Port(w) => &p.key() == w || &p.name == w,
    }
}

/// No window: said on stderr and as a desktop notification.
fn no_window(err: &str) {
    let text = appx::no_window_text(err);
    eprintln!("{text}");
    appx::notify("NIRUDAMB cannot open its window", &text);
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

/// The loopers' loops of the last session (0.22): `loop-N.wav`.
fn loops_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("loops"))
}

/// Keep the loops (the audio stopped): one float WAV per looper with a
/// loop; the others' files go.
fn save_loops(plugin: &NiruDamb, rate: f32) {
    let Some(dir) = loops_dir() else {
        return;
    };
    for (c, lp) in plugin.damb.mem.loops.iter().enumerate() {
        let path = dir.join(format!("loop-{}.wav", c + 1));
        match lp.held() {
            Some((l, r)) => {
                let _ = std::fs::create_dir_all(&dir);
                let bytes = niruaudio::wav::write(rate as u32, 32, true, &[l.to_vec(), r.to_vec()]);
                let tmp = path.with_extension("tmp");
                if std::fs::write(&tmp, bytes).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            }
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// The last session's loops, stopped (press PLAY): only at the rate they
/// were made at.
fn load_loops(plugin: &mut NiruDamb, shared: &Shared, rate: f32) {
    let Some(dir) = loops_dir() else {
        return;
    };
    for c in 0..nirudamb::params::CHANNELS {
        let path = dir.join(format!("loop-{}.wav", c + 1));
        let Ok(d) = std::fs::read(&path) else {
            continue;
        };
        let Ok(w) = niruaudio::wav::parse(&d) else {
            continue;
        };
        if (w.sample_rate as f32 - rate).abs() > 0.5 || w.channels.is_empty() {
            continue;
        }
        let l = &w.channels[0];
        let r = w.channels.get(1).unwrap_or(l);
        if plugin.damb.mem.loops[c].restore(l, r) {
            let id = nirudamb::params::lp(c, nirudamb::params::LP_STATE);
            shared.set(id, nirudamb::looper::L_STOP as f32);
            plugin.damb.vals[id] = nirudamb::looper::L_STOP as f32;
            plugin.damb.mem.seen[c] = nirudamb::looper::L_STOP;
        }
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: nirudamb [--no-gui] [--backend auto|jack|alsa|null] [--device ID] [--buffer FRAMES]\n                [--midi all|none|\"Client: Port\"] [--input ID|none] [--input-mode stereo|mono|left|right]\n                [--set FILE] [--record FILE.wav] [--stems] [--list-devices] [--list-midi] [--list-inputs]"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut settings = Settings::load();
    let mut gui = true;
    let mut set_file: Option<String> = None;
    let mut record: Option<String> = None;
    let mut record_stems = false;
    let mut it = args.iter();
    let mut list_devices = false;
    let mut list_midi = false;
    let mut list_inputs = false;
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
            "--stems" => record_stems = true,
            "--list-devices" => list_devices = true,
            "--list-midi" => list_midi = true,
            "--list-inputs" => list_inputs = true,
            "--input" => {
                let v = it.next().cloned().unwrap_or_else(|| usage());
                settings.input = (v != "none").then_some(v);
            }
            "--input-mode" => {
                settings.input_mode = it
                    .next()
                    .and_then(|v| CaptureMode::parse(v))
                    .unwrap_or_else(|| usage())
            }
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
    if list_inputs {
        let mut o = Options::instrument("NIRUDAMB");
        o.backend = settings.backend;
        for d in audio::list_capture_devices(&o) {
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
    // SAFETY: plain signal handlers that only store an atomic. SIGUSR1
    // (a second start) is caught before the lock is taken: its default
    // would end the app.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR1, on_raise as *const () as libc::sighandler_t);
    }
    // One NIRUDAMB per user (two would fight over MIDI and the session).
    let lock = appx::lock_path();
    let _instance = match appx::claim(&lock) {
        Ok(Instance::First(f)) => Some(f),
        Ok(Instance::Running(pid)) => {
            // SAFETY: kill with a process id the running app wrote.
            let raised = pid.is_some_and(|p| p > 0 && unsafe { libc::kill(p, libc::SIGUSR1) } == 0);
            let who = pid.map(|p| format!(" (process {p})")).unwrap_or_default();
            if raised && gui {
                eprintln!("nirudamb: already running{who}: its window was brought up");
            } else {
                eprintln!("nirudamb: already running{who}");
                if gui {
                    appx::notify(
                        "NIRUDAMB is already running",
                        "Only one NIRUDAMB plays at a time: use its window.",
                    );
                }
            }
            std::process::exit(appx::EXIT_RUNNING);
        }
        Err(e) => {
            eprintln!("nirudamb: cannot take {}: {e}; going on", lock.display());
            None
        }
    };
    // No display at all: say so now, before the audio opens.
    if gui && std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        no_window("DISPLAY is not set");
        std::process::exit(appx::EXIT_NO_WINDOW);
    }
    nirudamb::STANDALONE.store(true, Ordering::Release);
    let shared = new_shared::<NiruDamb>();
    // The last session, unless a set list was asked for: then its first
    // patch.
    let mut last_saved = String::new();
    let session = session_path().and_then(|p| std::fs::read_to_string(p).ok());
    let set = set_file.and_then(|f| match std::fs::canonicalize(&f) {
        Ok(abs) if abs.is_file() => Some(abs.to_string_lossy().into_owned()),
        _ => {
            eprintln!("nirudamb: set list {f} not found; opening the last session");
            None
        }
    });
    let load_first = nirudamb::app_start(&shared, session.as_deref(), set.as_deref());
    if set.is_none() {
        if let Some(text) = session {
            last_saved = text;
        }
    }
    let sr = 48000.0;
    shared.sample_rate.set(sr);
    let mut plugin = NiruDamb::new(sr, 4096, shared.clone());
    // The app keeps its loops as WAV files, not in its state.
    plugin
        .handoff()
        .keep_loops
        .store(false, std::sync::atomic::Ordering::Release);
    load_loops(&mut plugin, &shared, sr);
    plugin.damb.stems = Some(Box::new(StemBufs::new()));
    if load_first {
        plugin.damb.load_on_bank = Some(0);
    }
    let mut midi = match MidiIn::open("NIRUDAMB") {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("nirudamb: no MIDI input: {e}");
            None
        }
    };
    let reader = midi.as_mut().and_then(|m| m.take_reader());
    // Every device is heard; the routing table decides what each plays.
    // "none" (from --midi) hears nothing. A single port chosen before 0.19
    // (or with --midi) is heard alone until it is turned into routing.
    let migrate = match Selection::from_text(&settings.midi) {
        Selection::Port(p) if settings.routes.saved.is_empty() => Some(p),
        _ => None,
    };
    if let Some(m) = &midi {
        m.select(Selection::from_text(&settings.midi));
    }
    let masks = Arc::new(SlotMasks::new());
    let (recorder, tap) = Recorder::new(sr as u32);
    let (stem_rec, stem_tap) = StemRecorder::new(sr as u32);
    let live = Arc::new(Live {
        panic: AtomicBool::new(false),
        clock_in: AtomicBool::new(settings.clock_in),
        meter: AtomicU32::new(settings.meter.0 << 8 | settings.meter.1),
        clock_bpm: AtomicU32::new(0),
        blocks: AtomicU64::new(0),
        latency_ns: AtomicI64::new(0),
        pos: AtomicU64::new(0),
        pos_playing: AtomicBool::new(false),
        ext_running: AtomicBool::new(false),
        ext_ns: AtomicI64::new(0),
        ext_beats: AtomicU64::new(0),
        ext_bpm: AtomicU64::new(0),
    });
    // NIRU SYNC and the MIDI clock out on its timeline.
    let sync = AppSync::new("NIRUDAMB", midi.is_some(), settings.clock_out);
    let rt = Rt {
        plugin,
        shared: shared.clone(),
        values: shared.snapshot(),
        gen: 0,
        reader,
        notes: Vec::with_capacity(MAX_NOTES),
        pending: Vec::with_capacity(MAX_NOTES),
        masks: masks.clone(),
        held: SlotNotes::default(),
        tap: Some(tap),
        stem_tap: Some(stem_tap),
        clock: ClockIn::new(),
        live: live.clone(),
        sr,
        knobs: Default::default(),
        sync: sync.shared(),
        follower: Follower::new(),
    };
    let app = Arc::new(App {
        shared: shared.clone(),
        rt: Arc::new(Mutex::new(rt)),
        live: live.clone(),
        output: Mutex::new(None),
        devices: Mutex::new(Vec::new()),
        inputs: Mutex::new(Vec::new()),
        in_level: AtomicU32::new(0),
        settings: Mutex::new(settings.clone()),
        midi,
        masks,
        migrate: Mutex::new(migrate),
        recorder: Mutex::new(recorder),
        stems: Mutex::new(stem_rec),
        taps: Mutex::new(Vec::new()),
        status: Mutex::new((String::new(), Instant::now())),
        fullscreen: AtomicBool::new(false),
        advanced: AtomicBool::new(false),
        sync,
    });
    app.apply_sync();
    // Open the output before listing devices: PipeWire's libjack takes the
    // buffer request from the first client.
    app.open_output();
    app.refresh_masks();
    {
        let app = app.clone();
        std::thread::spawn(move || {
            let opts = app.options();
            let list = audio::list_devices(&opts);
            *app.devices.lock().unwrap_or_else(|e| e.into_inner()) = list;
            app.shared.wake();
            // Capture devices come and go: list them now and every few
            // seconds (this probes JACK, so never on the window's thread).
            while !STOP.load(Ordering::Acquire) {
                let list = audio::list_capture_devices(&app.options());
                let changed = {
                    let mut d = app.inputs.lock().unwrap_or_else(|e| e.into_inner());
                    let ch = d.len() != list.len()
                        || d.iter()
                            .zip(&list)
                            .any(|(a, b)| a.id != b.id || a.name != b.name);
                    *d = list;
                    ch
                };
                if changed {
                    app.shared.wake();
                }
                for _ in 0..40 {
                    if STOP.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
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
    if record_stems {
        // After the set's first patch (or the session) has arrived, so
        // the folder and session.txt name the patch that plays.
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let mut st = app.stems.lock().unwrap_or_else(|e| e.into_inner());
            if !st.recording() {
                app.start_stems(&mut st);
            }
        });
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
            let mut midi_gen = u64::MAX;
            let mut last_capture = Instant::now();
            while !STOP.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(50));
                if RAISE.swap(false, Ordering::AcqRel) {
                    app.shared.fullscreen_request.store(3, Ordering::Release);
                    app.shared.wake();
                }
                // NIRU SYNC: the patch's tempo and the group's, a followed
                // MIDI clock onto the timeline, the clock out's lead.
                {
                    let set = |b: f64| {
                        app.shared.set(TEMPO, b as f32);
                        app.shared.wake();
                        app.shared.get(TEMPO)
                    };
                    let block = app.settings.lock().map(|s| s.buffer).unwrap_or(256) as i64
                        * 1_000_000_000
                        / 48_000;
                    let lead = app.live.latency_ns.load(Ordering::Relaxed) + block;
                    if app.sync.house(
                        Some((app.shared.get(TEMPO), &set)),
                        app.ext(),
                        lead,
                        app.pos(),
                    ) {
                        app.shared.wake();
                    }
                }
                edits.clear();
                app.shared.take_edits(&mut edits, true);
                app.shared.take_performed(|_, _| {});
                // Devices came or went: their slots get their routing.
                if let Some(m) = &app.midi {
                    let g = m.generation();
                    if g != midi_gen {
                        midi_gen = g;
                        app.refresh_masks();
                        app.shared.wake();
                    }
                }
                // The input meter (held, falling about 20 dB a second), and
                // a capture device that went away is asked back.
                {
                    let out = app.output.lock().unwrap_or_else(|e| e.into_inner());
                    let mut lvl = f32::from_bits(app.in_level.load(Ordering::Relaxed)) * 0.9;
                    if let Some(o) = out.as_ref().filter(|o| o.has_capture()) {
                        lvl = lvl.max(o.capture_peak());
                        if last_capture.elapsed() > Duration::from_millis(1500) {
                            last_capture = Instant::now();
                            if !o.capture_alive() {
                                let id =
                                    app.settings.lock().map(|s| s.input.clone()).unwrap_or(None);
                                o.reconnect_capture(id.as_deref());
                            }
                        }
                    } else {
                        lvl = 0.0;
                    }
                    let old = f32::from_bits(app.in_level.swap(lvl.to_bits(), Ordering::Relaxed));
                    if (old > 1e-4) != (lvl > 1e-4) || (old - lvl).abs() > 0.01 {
                        app.shared.wake();
                    }
                }
                // A stem take that stopped by itself (a full disk): close it.
                {
                    let mut st = app.stems.lock().unwrap_or_else(|e| e.into_inner());
                    if st.recording() && st.failed() {
                        app.stop_stems(&mut st);
                    }
                }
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
    let mut code = 0;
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
            // Not a silent player without a window: say so and stop
            // (--no-gui plays without one on purpose).
            no_window(&e);
            code = appx::EXIT_NO_WINDOW;
        }
        STOP.store(true, Ordering::Release);
    } else {
        eprintln!("nirudamb: playing without a window, Ctrl+C stops");
        while !STOP.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = house.join();
    // Say goodbye to the group (the next oldest app leads).
    app.sync.stop();
    if let Ok(mut rec) = app.recorder.lock() {
        if rec.recording() {
            let _ = rec.stop();
        }
    }
    if let Ok(mut st) = app.stems.lock() {
        if st.recording() {
            if let Ok(t) = st.stop() {
                let xruns = app
                    .output
                    .lock()
                    .map(|o| o.as_ref().map_or(0, |o| o.xruns()))
                    .unwrap_or(0);
                eprintln!(
                    "nirudamb: stems saved in {} ({} frames, {} lost, {xruns} xruns)",
                    t.dir.display(),
                    t.frames,
                    t.dropped
                );
            }
        }
    }
    *app.output.lock().unwrap_or_else(|e| e.into_inner()) = None;
    // The audio stopped: the loops to the session.
    if let Ok(rt) = app.rt.lock() {
        save_loops(&rt.plugin, rt.sr);
    }
    if code != 0 {
        std::process::exit(code);
    }
}
