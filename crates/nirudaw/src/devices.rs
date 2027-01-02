//! Audio devices and their profiles, latency measurement
//! (docs/NIRUDAW-DESIGN.md, 5). (Owner: the engine-server work.)
//!
//! Profiles live in `<config>/devices.json` (`config_dir`): per device id
//! (a JACK client name of physical ports, an ALSA PCM, "null") the rate,
//! buffer, channel names, cue pair and the measured round trip. A profile
//! is remembered when its device is used; no profile chosen yet is the
//! first start. Settings that are not per device (MIDI clock out) are in
//! `<config>/settings.json`.
use crate::ipc::DeviceInfo;
use niruio::audio::Backend;
use niruio::multi::MultiDevice;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `$NIRUDAW_CONFIG`, else `~/.config/nirudaw` (as `controllers`).
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NIRUDAW_CONFIG").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".config").join("nirudaw")
}

/// The backend `NIRUDAW_AUDIO` asks for (null, alsa, jack, auto); Auto
/// without it.
pub fn backend_from_env() -> Backend {
    std::env::var("NIRUDAW_AUDIO")
        .ok()
        .and_then(|v| Backend::parse(&v))
        .unwrap_or(Backend::Auto)
}

/// `NIRUDAW_LIBJACK`: only this libjack (tests against a private jackd).
pub fn jack_lib_from_env() -> Option<String> {
    std::env::var("NIRUDAW_LIBJACK")
        .ok()
        .filter(|s| !s.is_empty())
}

/// Write `text` to `path` atomically: a temporary file, fsync, rename.
pub fn write_atomic(path: &Path, text: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(text)
        .and_then(|_| f.sync_all())
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(d) = path.parent().and_then(|d| std::fs::File::open(d).ok()) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// One device's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// "jack", "alsa" or "null".
    pub backend: String,
    pub rate: u32,
    pub buffer: u32,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub outputs: Vec<String>,
    /// The cue (headphone) pair: device output channels.
    #[serde(default)]
    pub cue: Option<(u32, u32)>,
    /// The measured round trip in frames (None: not measured).
    #[serde(default)]
    pub latency: Option<u32>,
    #[serde(default)]
    pub bluetooth: bool,
    // 1.6.1 outs
    /// CUE 2 to 4 and the speaker sets.
    #[serde(default, skip_serializing_if = "crate::outs::DeviceOuts::is_default")]
    pub outs: crate::outs::DeviceOuts,
    // 1.6.4 devices
    /// The INPUT DEVICE: the inputs come from this device (JACK; None:
    /// this device's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_device: Option<String>,
}

impl Profile {
    /// The aux pairs to open the device with.
    pub fn aux(&self) -> [Option<(u32, u32)>; niruio::multi::AUX_PAIRS] {
        self.outs.aux()
    }
}

/// 1.5.2 perf-ui: a LIGHT machine starts a new device at 512 or more
/// (a buffer the user chose is kept as it is).
fn suggested_buffer(default: u32) -> u32 {
    if cfg!(test) {
        return default;
    }
    match crate::machine::stored() {
        Some(m) if m.profile == crate::machine::Profile::Light => {
            default.max(crate::machine::tuning(m.profile, &m.cpu).buffer)
        }
        _ => default,
    }
}

/// The safe buffer for a device: Bluetooth 1024, a computer's built-in
/// audio 512, an interface 256.
pub fn default_buffer(name: &str, bluetooth: bool) -> u32 {
    if bluetooth {
        return 1024;
    }
    let l = name.to_ascii_lowercase();
    let builtin = [
        "built-in",
        "builtin",
        "analog stereo",
        "hda",
        "pch",
        "sof-",
        "sof ",
        "internal",
        "default",
    ];
    if builtin.iter().any(|w| l.contains(w)) {
        512
    } else {
        256
    }
}

pub fn backend_name(b: Backend) -> &'static str {
    match b {
        Backend::Jack => "jack",
        Backend::Alsa => "alsa",
        Backend::Null => "null",
        Backend::Auto => "auto",
    }
}

impl Profile {
    /// The profile a device starts with.
    pub fn new(d: &MultiDevice) -> Profile {
        Profile {
            name: d.name.clone(),
            backend: backend_name(d.backend).into(),
            rate: 48_000,
            buffer: suggested_buffer(default_buffer(&d.name, d.bluetooth)),
            inputs: d.capture.iter().map(|p| short_port(p)).collect(),
            outputs: d.playback.iter().map(|p| short_port(p)).collect(),
            cue: None,
            latency: None,
            bluetooth: d.bluetooth,
            outs: Default::default(),
            input_device: None,
        }
    }
}

/// "system:capture_1" -> "capture_1".
fn short_port(p: &str) -> String {
    p.split_once(':')
        .map(|(_, b)| b.to_string())
        .unwrap_or_else(|| p.to_string())
}

/// Every profile and the device last used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profiles {
    #[serde(default)]
    pub last: Option<String>,
    #[serde(default)]
    pub devices: BTreeMap<String, Profile>,
    // 1.6.5 io
    /// Each device's channel names, stereo pairs and hidden channels (by
    /// device id; kept apart from `devices` so an INPUT DEVICE that was
    /// never opened on its own keeps them too).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub io: BTreeMap<String, crate::iomap::DeviceIo>,
    // 1.11.0 proj
    /// The buffer the user chose for each device, by its stable name
    /// (`buffer_key`: the backend and the device's name, which stay when
    /// a USB card gets another ALSA number): applied whenever the device
    /// opens again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub buffers: BTreeMap<String, u32>,
    // 1.16.1 buffer
    /// The RECORD buffer chosen for each device (same key; absent: AUTO,
    /// studio mode's record size, else the play buffer).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rec_buffers: BTreeMap<String, u32>,
}

// 1.11.0 proj
/// The buffer sizes NIRUDAW offers (Settings > BUFFER).
pub const BUFFERS: [u32; 5] = [64, 128, 256, 512, 1024];

/// The next buffer size up from `b` (None at 1024 or more).
pub fn next_buffer(b: u32) -> Option<u32> {
    BUFFERS.iter().copied().find(|x| *x > b)
}

/// A device's stable name for the buffer it keeps: "jack:Generic USB
/// Audio", "alsa:Scarlett 2i2 USB: USB Audio (ALSA)". Not the ALSA id
/// ("plughw:2,0"): a dock or a USB card may get another number at the
/// next start.
pub fn buffer_key(backend: &str, name: &str) -> String {
    format!("{backend}:{}", name.trim())
}

impl Profiles {
    pub fn path() -> PathBuf {
        config_dir().join("devices.json")
    }

    /// The saved profiles (none when the file is missing or broken).
    pub fn load() -> Profiles {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&Self::path(), &text)
    }

    /// No device was ever chosen.
    pub fn first_start(&self) -> bool {
        self.last.is_none()
    }

    /// The profile of `d` (saved, else a new one; the channel names follow
    /// the device as it is now).
    pub fn profile(&self, d: &MultiDevice) -> Profile {
        // 1.11.0 proj: a device found by its name when its id changed
        // (an ALSA card number), and the buffer chosen for it.
        let backend = backend_name(d.backend);
        let saved = self.devices.get(&d.id).or_else(|| {
            self.devices
                .values()
                .find(|p| p.name == d.name && p.backend == backend)
        });
        let mut p = self.profile_of(saved, d);
        if let Some(b) = self.buffers.get(&buffer_key(backend, &d.name)) {
            p.buffer = *b;
        }
        p
    }

    // 1.11.0 proj
    /// The buffer the user chose for device `d` (None: never chosen).
    pub fn chosen_buffer(&self, backend: &str, name: &str) -> Option<u32> {
        self.buffers.get(&buffer_key(backend, name)).copied()
    }

    // 1.16.1 buffer
    /// The RECORD buffer chosen for device (`backend`, `name`).
    pub fn chosen_rec_buffer(&self, backend: &str, name: &str) -> Option<u32> {
        self.rec_buffers.get(&buffer_key(backend, name)).copied()
    }

    /// Keep `buffer` as the device's RECORD buffer (0: AUTO).
    pub fn choose_rec_buffer(&mut self, backend: &str, name: &str, buffer: u32) {
        let key = buffer_key(backend, name);
        if buffer == 0 {
            self.rec_buffers.remove(&key);
        } else {
            self.rec_buffers.insert(key, buffer);
        }
    }

    /// Keep `buffer` as the one device (`backend`, `name`) opens with.
    pub fn choose_buffer(&mut self, backend: &str, name: &str, buffer: u32) {
        self.buffers.insert(buffer_key(backend, name), buffer);
    }

    fn profile_of(&self, saved: Option<&Profile>, d: &MultiDevice) -> Profile {
        match saved {
            Some(p) => {
                let mut p = p.clone();
                let fresh = Profile::new(d);
                if p.inputs.len() != fresh.inputs.len() {
                    p.inputs = fresh.inputs;
                }
                if p.outputs.len() != fresh.outputs.len() {
                    p.outputs = fresh.outputs;
                }
                p
            }
            None => Profile::new(d),
        }
    }

    // 1.6.5 io
    /// Device `id`'s channels (all default when never set).
    pub fn io(&self, id: &str) -> crate::iomap::DeviceIo {
        self.io.get(id).cloned().unwrap_or_default()
    }

    /// Apply `c` to device `id`'s channels (a side of `count`); a device
    /// back to all default is forgotten. Returns whether it changed.
    pub fn change_io(&mut self, id: &str, c: &crate::iomap::IoChange, count: usize) -> bool {
        let mut io = self.io(id);
        if !io.apply(c, count) {
            return false;
        }
        if io.is_default() {
            self.io.remove(id);
        } else {
            self.io.insert(id.to_string(), io);
        }
        true
    }

    /// Remember `p` as the profile of `id`, the device in use.
    pub fn remember(&mut self, id: &str, p: Profile) {
        self.devices.insert(id.to_string(), p);
        self.last = Some(id.to_string());
    }
}

/// Settings that are not per device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// MIDI clock out (to an MPC One): "off", "leader" or "always"
    /// (niruio::clockout::ClockMode). Off until chosen.
    #[serde(default = "off")]
    pub clock: String,
    /// Where MIDI clock goes: hardware outputs whose name contains this
    /// ("MPC" for an AKAI MPC One); empty: every hardware output.
    #[serde(default)]
    pub clock_port: String,
    /// MIDI input ports: "all", "auto" (hardware only), "none" or a port
    /// key (niruio::midi::Selection).
    #[serde(default = "all")]
    pub midi_in: String,
    /// The AKAI MPK mini's pads in the Live view choose the parts (pad 1
    /// to 8 = part 1 to 8) instead of playing.
    #[serde(default)]
    pub pads_live: bool,
    /// Where plugin windows were, per screen setup: setup key -> plugin
    /// slug -> (x, y) on the root.
    #[serde(default)]
    pub editors: std::collections::BTreeMap<String, std::collections::BTreeMap<String, (i32, i32)>>,
    /// The artist in the tags of MP3 exports (the last one typed).
    #[serde(default)]
    pub artist: String,
    /// MIDI clock in: "off" or "follow" (the transport and the tempo
    /// follow a drum machine or sampler, an AKAI MPC One).
    #[serde(default = "off")]
    pub clock_in: String,
    /// Where the followed clock comes from: MIDI inputs whose name
    /// contains this ("MPC"); empty: any hardware input.
    #[serde(default)]
    pub clock_in_port: String,
    /// Audio retro capture: the seconds of the armed and monitored inputs
    /// always kept (0: off).
    #[serde(default = "retro_secs")]
    pub retro_secs: u32,
    /// Worker threads that process tracks in parallel: 0 = off (one
    /// thread), absent = automatic (one less than the cores, at most 7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsp_threads: Option<u32>,
    // 1.15 perf
    /// While playing, recording or listening to an input: the CPUs wake
    /// within this many microseconds (`/dev/cpu_dma_latency`, where the
    /// system allows it); absent: 50; 0: off (`cpuwake`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_wake_us: Option<u32>,
    // 1.18 antic
    /// Anticipative rendering: tracks nothing live reaches are rendered
    /// ahead of the playhead on a thread of their own (`engine::ahead`).
    /// Off by default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub anticipative: bool,
    /// How far ahead (ms; absent: 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_ahead_ms: Option<u32>,
    /// Threads that render ahead (absent: 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead_threads: Option<u32>,
    // 1.6.0 assist
    /// ASSIST, the optional AI module: off until turned on.
    #[serde(
        default,
        skip_serializing_if = "crate::assist::AssistSettings::is_default"
    )]
    pub assist: crate::assist::AssistSettings,
    // 1.20 recover
    /// A second copy of every recording goes to this folder (another
    /// disk), under the project's folder name; absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_copy: Option<String>,
    /// 1.5.2 perf-ui: what this machine measured at the first start (the
    /// profile and its suggestions, `crate::machine`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::machine::Machine>,
}

fn retro_secs() -> u32 {
    120
}

fn off() -> String {
    "off".into()
}

fn all() -> String {
    "all".into()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            clock: off(),
            clock_port: String::new(),
            midi_in: all(),
            pads_live: false,
            editors: Default::default(),
            artist: String::new(),
            clock_in: off(),
            clock_in_port: String::new(),
            retro_secs: retro_secs(),
            dsp_threads: None,
            cpu_wake_us: None,
            anticipative: false,
            render_ahead_ms: None,
            ahead_threads: None,
            assist: Default::default(),
            second_copy: None,
            machine: None,
        }
    }
}

impl Settings {
    /// Worker threads for the tracks: `NIRUDAW_DSP_THREADS` (a number or
    /// `auto`), else `dsp_threads`, else automatic (one less than the
    /// cores, at most 7). They only take part while one thread would be
    /// short of time (`rt::ParSwitch`), so a project one core handles
    /// never wakes them.
    pub fn dsp_workers(&self) -> usize {
        let env = std::env::var("NIRUDAW_DSP_THREADS").ok();
        let n = match env.as_deref().map(str::trim) {
            Some("auto") => Some(crate::engine::pool::auto_workers()),
            Some(v) => v.parse::<usize>().ok(),
            None => None,
        };
        n.or(self.dsp_threads.map(|n| n as usize))
            .unwrap_or_else(crate::engine::pool::auto_workers)
            .min(crate::engine::pool::MAX_WORKERS)
    }

    /// 1.15 perf: the CPU wake limit while sound runs (us; None: off):
    /// `NIRUDAW_CPU_WAKE_US`, else `cpu_wake_us`, else 50.
    pub fn cpu_wake_limit(&self) -> Option<u32> {
        let env = std::env::var("NIRUDAW_CPU_WAKE_US")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok());
        Some(
            env.or(self.cpu_wake_us)
                .unwrap_or(crate::cpuwake::DEFAULT_US),
        )
        .filter(|us| *us > 0)
    }

    // 1.18 antic
    /// Anticipative rendering as set (`NIRUDAW_ANTICIPATIVE` and the
    /// `NIRUDAW_AHEAD_*` variables win): None when off.
    pub fn ahead(&self) -> Option<crate::engine::ahead::Config> {
        crate::engine::ahead::Config::from(
            self.anticipative,
            self.render_ahead_ms,
            self.ahead_threads,
        )
    }

    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        // 1.5.2 perf-ui: a copy loaded before the machine was measured
        // (the engine's) keeps the measurement on disk.
        let mut me = self.clone();
        if me.machine.is_none() {
            me.machine = Settings::load().machine;
        }
        let text = serde_json::to_vec_pretty(&me).map_err(|e| e.to_string())?;
        write_atomic(&Self::path(), &text)
    }
}

/// The devices there are now (`NIRUDAW_AUDIO` limits the backends). May
/// take a few seconds when a JACK server hangs.
pub fn list() -> Vec<MultiDevice> {
    niruio::multi::list_devices(backend_from_env(), jack_lib_from_env().as_deref())
}

/// The protocol's view of a device.
pub fn info(d: &MultiDevice) -> DeviceInfo {
    DeviceInfo {
        id: d.id.clone(),
        name: d.name.clone(),
        backend: backend_name(d.backend).into(),
        inputs: d.capture.len() as u32,
        outputs: d.playback.len() as u32,
        bluetooth: d.bluetooth,
        input_device: None,
    }
}

/// 1.6.4 devices: the devices whose inputs a device may take: those with
/// capture ports, on JACK (any client), other than the device itself.
/// ALSA and null devices only use their own.
pub fn input_choices<'a>(list: &'a [DeviceInfo], current: &DeviceInfo) -> Vec<&'a DeviceInfo> {
    if current.backend != "jack" {
        return Vec::new();
    }
    list.iter()
        .filter(|d| d.backend == "jack" && d.id != current.id && d.inputs > 0)
        .collect()
}

/// 1.6.4 devices: the hint for a device without inputs.
pub const NO_INPUTS_HINT: &str =
    "This device has no inputs. Choose an INPUT DEVICE, or set the card to Pro Audio in NIRUIO (Cards).";

// 1.6.5 io
/// A screen's sound (HDMI, DisplayPort): it plays, it never records.
pub fn is_screen(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("hdmi") || n.contains("displayport") || n.contains("(dp)")
}

/// The computer's own sound (the laptop alone): its built-in analog
/// chip, never a screen's output or a USB interface (whose PipeWire
/// halves are also called "Analog Stereo").
pub fn is_built_in(name: &str, bluetooth: bool) -> bool {
    let n = name.to_lowercase();
    if bluetooth || is_screen(name) || n.contains("usb") {
        return false;
    }
    let interfaces = [
        "scarlett",
        "focusrite",
        "umc",
        "behringer",
        "motu",
        "audient",
        "presonus",
        "steinberg",
        "zoom",
        "rme",
        "babyface",
        "apollo",
        "volt",
        "ssl ",
        "id4",
        "id14",
        "clarett",
        "solo",
        "komplete",
    ];
    if interfaces.iter().any(|w| n.contains(w)) {
        return false;
    }
    [
        "hda", "pch", "built-in", "builtin", "analog", "sof-", "alc", "hd audio", "hd-audio",
    ]
    .iter()
    .any(|k| n.contains(k))
}

/// A device's name made short for one line: "Scarlett 4i4 USB Analog
/// Surround 4.0" is "Scarlett 4i4", "Ryzen HD Audio Controller Analog
/// Stereo" is "Ryzen HD Audio Controller", an ALSA "HD-Audio Generic:
/// HDMI 0 (ALSA)" is "HDMI 0".
pub fn short_name(name: &str) -> String {
    let mut n = name.trim();
    if let Some(i) = n.find(" (ALSA)") {
        n = &n[..i];
    }
    if let Some((_, pcm)) = n.split_once(": ") {
        n = pcm;
    }
    for sep in [
        " USB",
        " Analog",
        " Digital",
        " Multichannel",
        " Pro Audio",
        " Pro",
        " Mono",
        " Stereo",
    ] {
        if let Some(i) = n.find(sep) {
            if i > 0 {
                n = &n[..i];
            }
        }
    }
    n.trim().to_string()
}

/// The line that says where sound comes in and goes out: "IN+OUT:
/// Scarlett 4i4", "IN: Scarlett 4i4 · OUT: Ryzen HD Audio Controller",
/// "IN: none · OUT: HDMI 0".
pub fn io_line(input: Option<&str>, output: &str) -> String {
    let out = short_name(output);
    match input.map(short_name) {
        Some(i) if i == out => format!("IN+OUT: {out}"),
        Some(i) => format!("IN: {i}  ·  OUT: {out}"),
        None => format!("IN: none  ·  OUT: {out}"),
    }
}

// ---------------------------------------------------------------- latency

/// Clicks in the train.
const CLICKS: usize = 8;
/// Frames of one click.
pub(crate) const CLICK_LEN: usize = 16;
/// The longest round trip looked for (seconds).
pub(crate) const MAX_ROUND_TRIP: f64 = 0.5;

/// Where the clicks start (frames from the start of the train): uneven
/// gaps so no two lags line up more than one click.
pub(crate) fn click_positions(rate: u32) -> Vec<usize> {
    let r = rate as f64;
    let gaps = [0.05, 0.13, 0.11, 0.17, 0.09, 0.15, 0.12, 0.19];
    let mut at = 0.0;
    gaps.iter()
        .take(CLICKS)
        .map(|g| {
            at += g;
            (at * r) as usize
        })
        .collect()
}

/// The shape of one click: a short Hann-windowed alternating pulse
/// (broad band, one sharp correlation peak).
pub(crate) fn click_shape() -> [f32; CLICK_LEN] {
    std::array::from_fn(|i| {
        let w = 0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / CLICK_LEN as f32).cos();
        let s = if i % 2 == 0 { 1.0 } else { -1.0 };
        0.5 * w * s
    })
}

/// The round trip of `got` (what came back) to the click train
/// `positions` sent: the lag of the best cross-correlation, when it stands
/// clearly above every other lag (else None: no cable, too much noise).
pub fn find_delay(positions: &[usize], got: &[f32], max_lag: usize) -> Option<u32> {
    let shape = click_shape();
    let score = |lag: usize| -> f32 {
        let mut s = 0.0f32;
        for &p in positions {
            for (i, c) in shape.iter().enumerate() {
                s += c * got.get(p + lag + i).copied().unwrap_or(0.0);
            }
        }
        s.abs()
    };
    let scores: Vec<f32> = (0..=max_lag).map(score).collect();
    let (best, peak) = scores
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if peak <= 1e-6 {
        return None;
    }
    // The best lag away from the peak's own neighbourhood.
    let second = scores
        .iter()
        .enumerate()
        .filter(|(l, _)| l.abs_diff(best) > CLICK_LEN)
        .map(|(_, s)| *s)
        .fold(0.0f32, f32::max);
    (peak > 2.0 * second).then_some(best as u32)
}

/// The audio thread's half of a latency measurement: plays the click
/// train on one output and records one input; no allocation in `process`.
pub struct Measurer {
    train: Vec<f32>,
    got: Vec<f32>,
    pos: usize,
    positions: Vec<usize>,
    max_lag: usize,
}

impl Measurer {
    pub fn new(rate: u32) -> Measurer {
        let positions = click_positions(rate);
        let max_lag = (rate as f64 * MAX_ROUND_TRIP) as usize;
        let last = positions.last().copied().unwrap_or(0) + CLICK_LEN;
        let mut train = vec![0.0f32; last];
        let shape = click_shape();
        for &p in &positions {
            train[p..p + CLICK_LEN].copy_from_slice(&shape);
        }
        Measurer {
            got: vec![0.0; last + max_lag + CLICK_LEN],
            train,
            pos: 0,
            positions,
            max_lag,
        }
    }

    /// One block: `input` is the input channel, `out` gets the train.
    /// True when the measurement has heard enough.
    pub fn process(&mut self, input: &[f32], out: &mut [f32]) -> bool {
        for (k, o) in out.iter_mut().enumerate() {
            *o = self.train.get(self.pos).copied().unwrap_or(0.0);
            if let Some(g) = self.got.get_mut(self.pos) {
                *g = input.get(k).copied().unwrap_or(0.0);
            }
            self.pos += 1;
        }
        self.done()
    }

    pub fn done(&self) -> bool {
        self.pos >= self.got.len()
    }

    /// The round trip in frames (None: nothing clear came back).
    pub fn result(&self) -> Option<u32> {
        find_delay(&self.positions, &self.got, self.max_lag)
    }

    /// How long a measurement takes (frames).
    pub fn frames(&self) -> usize {
        self.got.len()
    }

    // 1.5.0 loop
    /// The loudest sample that came back, and the loudest played.
    pub fn peaks(&self) -> (f32, f32) {
        let m = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        (m(&self.got), m(&self.train))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_device_keeps_its_own_channel_names() {
        use crate::iomap::IoChange;
        let mut p = Profiles::default();
        let name = |n: &str| IoChange::Name {
            input: true,
            ch: 0,
            name: n.into(),
        };
        assert!(p.change_io("Scarlett 4i4 USB Pro", &name("GUITAR DI"), 4));
        assert!(p.change_io("UMC1820", &name("KICK"), 18));
        assert_eq!(p.io("Scarlett 4i4 USB Pro").inputs[0].name, "GUITAR DI");
        assert_eq!(p.io("UMC1820").inputs[0].name, "KICK");
        let text = serde_json::to_string(&p).unwrap();
        let back: Profiles = serde_json::from_str(&text).unwrap();
        assert_eq!(back, p);
        // Back to nothing: forgotten.
        assert!(p.change_io("UMC1820", &name(""), 18));
        assert!(!p.io.contains_key("UMC1820"));
        // A devices.json from 1.6.4 (no "io") loads, and one without
        // names writes no "io".
        let old: Profiles = serde_json::from_str(r#"{"last":"x","devices":{}}"#).unwrap();
        assert!(old.io.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("\"io\""));
    }

    #[test]
    fn the_laptop_tag_is_only_the_computers_own_sound() {
        assert!(is_built_in(
            "Ryzen HD Audio Controller Analog Stereo",
            false
        ));
        assert!(is_built_in("HD-Audio Generic: ALC222 Analog (ALSA)", false));
        assert!(is_built_in("Built-in Audio Analog Stereo", false));
        assert!(!is_built_in("HD-Audio Generic: HDMI 0 (ALSA)", false));
        assert!(!is_built_in("Scarlett 4i4 USB Analog Stereo", false));
        assert!(!is_built_in("UMC1820 Multichannel", false));
        assert!(!is_built_in(
            "Ryzen HD Audio Controller Analog Stereo",
            true
        ));
        assert!(is_screen(
            "Rembrandt Radeon High Definition Audio Controller Digital Stereo (HDMI)"
        ));
        assert!(!is_screen("Scarlett 4i4 USB Pro"));
    }

    #[test]
    fn names_are_short_and_the_io_line_says_in_and_out() {
        assert_eq!(
            short_name("Scarlett 4i4 USB Analog Surround 4.0"),
            "Scarlett 4i4"
        );
        assert_eq!(
            short_name("Ryzen HD Audio Controller Analog Stereo"),
            "Ryzen HD Audio Controller"
        );
        assert_eq!(short_name("HD-Audio Generic: HDMI 0 (ALSA)"), "HDMI 0");
        assert_eq!(short_name("UMC1820"), "UMC1820");
        assert_eq!(
            io_line(
                Some("Scarlett 4i4 USB Pro"),
                "Scarlett 4i4 USB Analog Surround 4.0"
            ),
            "IN+OUT: Scarlett 4i4"
        );
        assert_eq!(
            io_line(Some("Scarlett 4i4 USB Pro"), "Built-in Audio Analog Stereo"),
            "IN: Scarlett 4i4  ·  OUT: Built-in Audio"
        );
        assert_eq!(
            io_line(None, "HD-Audio Generic: HDMI 0 (ALSA)"),
            "IN: none  ·  OUT: HDMI 0"
        );
    }

    // 1.6.4 devices
    #[test]
    fn input_device_choices_and_old_profiles() {
        let d = |id: &str, backend: &str, inputs| DeviceInfo {
            id: id.into(),
            name: id.into(),
            backend: backend.into(),
            inputs,
            outputs: 2,
            bluetooth: false,
            input_device: None,
        };
        let list = vec![
            d("Card Analog Surround 4.0", "jack", 0),
            d("Card Pro", "jack", 4),
            d("Mic", "jack", 1),
            d("Speakers", "jack", 0),
            d("default", "alsa", 2),
        ];
        let ids = |v: Vec<&DeviceInfo>| v.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
        // JACK: the other devices with inputs (never itself, never ALSA).
        assert_eq!(ids(input_choices(&list, &list[0])), ["Card Pro", "Mic"]);
        assert_eq!(ids(input_choices(&list, &list[1])), ["Mic"]);
        // ALSA: its own inputs only.
        assert!(input_choices(&list, &list[4]).is_empty());
        // A profile from before 1.6.4 has none, and none is not written.
        let old = r#"{"name":"UMC","backend":"jack","rate":48000,"buffer":256}"#;
        let p: Profile = serde_json::from_str(old).unwrap();
        assert_eq!(p.input_device, None);
        assert!(!serde_json::to_string(&p).unwrap().contains("input_device"));
        let mut q = p.clone();
        q.input_device = Some("Card Pro".into());
        let back: Profile = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert_eq!(back.input_device.as_deref(), Some("Card Pro"));
        // The protocol: an old UI's choice keeps the profile's.
        let c: crate::ipc::DeviceChoice = serde_json::from_str(r#"{"id":"UMC"}"#).unwrap();
        assert_eq!(c.input, None);
    }

    /// A test device: what goes out comes back `delay` frames later,
    /// quieter and with noise, in blocks, on its own thread.
    fn loopback(delay: usize, gain: f32, noise: f32, block: usize) -> Option<u32> {
        std::thread::spawn(move || {
            let mut m = Measurer::new(48_000);
            let mut line = vec![0.0f32; delay + block];
            let mut seed = 0x1234_5678u32;
            let mut rnd = move || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
            };
            let mut input = vec![0.0f32; block];
            let mut out = vec![0.0f32; block];
            let mut written = 0usize;
            loop {
                // The input of this block: what was played `delay` ago.
                for (k, x) in input.iter_mut().enumerate() {
                    let t = written + k;
                    let played = if t >= delay {
                        line[(t - delay) % line.len()]
                    } else {
                        0.0
                    };
                    *x = played * gain + noise * rnd();
                }
                let done = m.process(&input, &mut out);
                for (k, o) in out.iter().enumerate() {
                    let n = line.len();
                    line[(written + k) % n] = *o;
                }
                written += block;
                if done {
                    break;
                }
            }
            m.result()
        })
        .join()
        .unwrap()
    }

    #[test]
    fn latency_is_found_exactly_through_a_loopback() {
        assert_eq!(loopback(1234, 0.3, 0.02, 256), Some(1234));
        // (A device's round trip is at least one block.)
        assert_eq!(loopback(97, 1.0, 0.0, 64), Some(97));
        assert_eq!(loopback(6000, 0.1, 0.03, 1024), Some(6000));
        // Inverted polarity still counts.
        assert_eq!(loopback(512, -0.5, 0.01, 128), Some(512));
    }

    #[test]
    fn no_cable_means_no_result() {
        assert_eq!(loopback(1000, 0.0, 0.05, 256), None);
        assert_eq!(loopback(1000, 0.0, 0.0, 256), None);
    }

    #[test]
    fn buffers_by_device_kind() {
        assert_eq!(default_buffer("Built-in Audio Analog Stereo", false), 512);
        assert_eq!(default_buffer("bluez_output.x", true), 1024);
        assert_eq!(default_buffer("UMC1820", false), 256);
    }

    #[test]
    fn profiles_round_trip_and_first_start() {
        let dir = std::env::temp_dir().join(format!("nirudaw-dev-{}", std::process::id()));
        let path = dir.join("devices.json");
        let mut p = Profiles::default();
        assert!(p.first_start());
        let d = MultiDevice {
            backend: Backend::Jack,
            id: "UMC1820".into(),
            name: "UMC1820".into(),
            capture: vec!["UMC1820:capture_1".into(), "UMC1820:capture_2".into()],
            playback: vec!["UMC1820:playback_1".into(), "UMC1820:playback_2".into()],
            bluetooth: false,
        };
        let mut prof = p.profile(&d);
        assert_eq!(prof.buffer, 256);
        assert_eq!(prof.inputs, vec!["capture_1", "capture_2"]);
        prof.latency = Some(321);
        prof.cue = Some((0, 1));
        p.remember("UMC1820", prof.clone());
        assert!(!p.first_start());
        write_atomic(&path, &serde_json::to_vec_pretty(&p).unwrap()).unwrap();
        let back: Profiles =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.profile(&d), prof);
        let _ = std::fs::remove_dir_all(dir);
    }
}
