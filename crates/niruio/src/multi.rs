//! Multi-channel duplex audio for a DAW (NIRUDAW): one stream with N
//! inputs and four outputs (main left and right, cue left and right).
//!
//! * **JACK** (PipeWire's libjack first, then the system libjack; a server
//!   is never started, the client opens on a helper thread with a
//!   timeout): a client with the input ports `in_1` ... `in_N` (N = the
//!   chosen device's physical capture ports, at most [`MAX_INPUTS`]) and
//!   the outputs `main_l`, `main_r`, `cue_l`, `cue_r`. The inputs are
//!   connected to the device's capture ports in order, main to its first
//!   two playback ports and cue to a chosen pair (or nothing). Up to
//!   [`AUX_PAIRS`] more output pairs (`cue2_l` ... `spk_c_r`: more cue
//!   mixes and other speakers) are registered only once a pair is given
//!   a place ([`MultiOutput::set_aux`]); unused they cost nothing.
//!   Hardware insert sends (`hw_out_1` ... , NIRUDAW 1.9.0) are mono
//!   ports, one per device playback channel, registered the same way
//!   ([`MultiOutput::set_hw`]).
//! * Without JACK: the stereo duplex [`Output`] (ALSA, else the null
//!   device), two inputs, main only (the cue outputs are rendered and
//!   dropped).
//!
//! A device is a JACK client name of physical ports ("system", "Built-in
//! Audio Analog Stereo"), an ALSA PCM ("default", "plughw:1,0") or
//! "null". [`list_devices`] lists them with their channel counts and a
//! Bluetooth guess.
//!
//! This module is a child of `audio` so it shares the crate-private JACK
//! and ALSA loading; it is exported as `niruio::multi`.
use super::*;
use std::ptr::{null, null_mut};
use std::sync::atomic::AtomicPtr;

/// The most device inputs a stream opens.
pub const MAX_INPUTS: usize = 32;

/// More output pairs beside main and cue (JACK only): cue 2, cue 3,
/// cue 4, speakers B and speakers C.
pub const AUX_PAIRS: usize = 5;

/// The JACK port names of the aux pairs (left; the right ends in `_r`).
pub const AUX_NAMES: [&str; AUX_PAIRS] = ["cue2", "cue3", "cue4", "spk_b", "spk_c"];

/// Mono hardware insert sends (JACK only): send `k` plays on device
/// playback channel `k` (NIRUDAW 1.9.0 hardware inserts).
pub const HW_SENDS: usize = 32;

/// The hardware sends one block renders into, by device playback
/// channel: Some for a channel a send is connected to (JACK), None
/// otherwise.
pub type Hw<'a> = [Option<&'a mut [f32]>; HW_SENDS];

/// The aux pairs one block renders into: Some for a pair that is
/// connected to the device (JACK), None otherwise.
pub type Aux<'a> = [Option<(&'a mut [f32], &'a mut [f32])>; AUX_PAIRS];

/// JackCaptureLatency.
const JACK_CAPTURE_LATENCY: c_int = 0;

/// Renders one block: `inputs` are the device's input channels (each as
/// long as the outputs), `outputs` main L, main R, cue L, cue R. Runs on
/// the real-time thread (no allocation, no lock, no I/O); blocks are at
/// most [`MAX_BLOCK`] frames.
pub trait MultiSource: Send + 'static {
    fn render(&mut self, inputs: &[&[f32]], outputs: [&mut [f32]; 4]);

    /// As `render`, with the connected aux pairs (zeroed before the
    /// call). The default renders main and cue only.
    fn render_aux(&mut self, inputs: &[&[f32]], outputs: [&mut [f32]; 4], aux: &mut Aux) {
        let _ = aux;
        self.render(inputs, outputs);
    }

    /// As `render_aux`, with the connected hardware sends (zeroed before
    /// the call). The default renders main, cue and aux only.
    fn render_hw(
        &mut self,
        inputs: &[&[f32]],
        outputs: [&mut [f32]; 4],
        aux: &mut Aux,
        hw: &mut Hw,
    ) {
        let _ = hw;
        self.render_aux(inputs, outputs, aux);
    }
}

/// A device a DAW can open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiDevice {
    pub backend: Backend,
    /// JACK: the client name of the physical ports; ALSA: the PCM; "null".
    pub id: String,
    pub name: String,
    /// JACK: the capture port names; ALSA and null: channel labels.
    pub capture: Vec<String>,
    /// JACK: the playback port names; ALSA and null: channel labels.
    pub playback: Vec<String>,
    /// The name looks like a Bluetooth device (recording will not line up).
    pub bluetooth: bool,
}

/// How to open a stream.
#[derive(Clone, Debug)]
pub struct MultiOptions {
    /// `Auto`: JACK, else ALSA, else null.
    pub backend: Backend,
    /// The JACK client name.
    pub client_name: String,
    /// A `MultiDevice::id` (None: the first JACK device, ALSA "default").
    pub device: Option<String>,
    /// JACK: take the inputs from this device (a `MultiDevice::id` with
    /// capture ports) instead of `device`. None, or a device that is not
    /// there, or one without inputs: the inputs of `device`. ALSA and
    /// null always use the one device.
    pub input_device: Option<String>,
    /// Wanted rate for ALSA and null (0: 48000); JACK runs at the server's.
    pub rate: u32,
    /// Wanted buffer in frames (PipeWire's JACK and ALSA take the hint).
    pub buffer_frames: Option<u32>,
    /// The cue outputs: two playback channels of the device (0-based).
    pub cue: Option<(u32, u32)>,
    /// The aux pairs' playback channels (JACK only; `AUX_NAMES`).
    pub aux: [Option<(u32, u32)>; AUX_PAIRS],
    /// Use only this libjack (tests against a private jackd).
    pub jack_lib: Option<String>,
}

impl Default for MultiOptions {
    fn default() -> Self {
        MultiOptions {
            backend: Backend::Auto,
            client_name: "NIRUDAW".into(),
            device: None,
            input_device: None,
            rate: 48_000,
            buffer_frames: Some(256),
            cue: None,
            aux: [None; AUX_PAIRS],
            jack_lib: None,
        }
    }
}

/// Whether a device name looks like Bluetooth (bluez, Bluetooth, BT,
/// Headset, A2DP, HFP).
pub fn looks_bluetooth(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    if ["bluez", "bluetooth", "a2dp", "headset", "hfp", "hsp"]
        .iter()
        .any(|w| l.contains(w))
    {
        return true;
    }
    l.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "bt")
}

/// The JACK libraries to try.
fn candidates(jack_lib: Option<&str>) -> Vec<(&'static str, bool)> {
    match jack_lib {
        Some(p) => vec![(&*Box::leak(p.to_string().into_boxed_str()), false)],
        None => jack_candidates(),
    }
}

/// Physical ports grouped by client: (client, capture ports, playback
/// ports), in the order clients first appear. Sink monitor ports
/// (PipeWire) are left out.
pub fn group_ports(
    capture: &[String],
    playback: &[String],
) -> Vec<(String, Vec<String>, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    let client = |p: &str| p.split_once(':').map(|(c, _)| c.to_string());
    for (list, cap) in [(playback, false), (capture, true)] {
        for p in list {
            if p.contains(":monitor_") {
                continue;
            }
            let Some(c) = client(p) else { continue };
            let i = match out.iter().position(|e| e.0 == c) {
                Some(i) => i,
                None => {
                    out.push((c, Vec::new(), Vec::new()));
                    out.len() - 1
                }
            };
            if cap {
                out[i].1.push(p.clone());
            } else {
                out[i].2.push(p.clone());
            }
        }
    }
    merge_card_halves(&mut out);
    out
}

/// The card part of a PipeWire node name: "Scarlett 4i4 USB Analog
/// Surround 2.1" -> "Scarlett 4i4 USB". None when the name carries no
/// profile description.
fn card_key(client: &str) -> Option<&str> {
    for sep in [" Analog ", " Digital ", " Multichannel", " Pro"] {
        if let Some(i) = client.find(sep) {
            let key = client[..i].trim_end();
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    for end in [" Mono", " Stereo"] {
        if let Some(k) = client.strip_suffix(end) {
            return Some(k.trim_end()).filter(|k| !k.is_empty());
        }
    }
    None
}

/// PipeWire names a card's input and output after their profiles, which
/// may differ (a Scarlett 4i4 on "Analog Surround 4.0" out and "Analog
/// Surround 2.1" in): two clients, one with only inputs and one with only
/// outputs. Join such a pair into the output's entry, so the device has
/// both. Only when the pair is unambiguous: one input-only and one
/// output-only client of the same card.
fn merge_card_halves(out: &mut Vec<(String, Vec<String>, Vec<String>)>) {
    let mut i = 0;
    while i < out.len() {
        let is_cap_only = !out[i].1.is_empty() && out[i].2.is_empty();
        let key = card_key(&out[i].0).map(str::to_string);
        if let (true, Some(key)) = (is_cap_only, key) {
            let same =
                |e: &(String, Vec<String>, Vec<String>)| card_key(&e.0) == Some(key.as_str());
            let caps = out
                .iter()
                .filter(|e| same(e) && !e.1.is_empty() && e.2.is_empty())
                .count();
            let plays: Vec<usize> = (0..out.len())
                .filter(|&k| same(&out[k]) && out[k].1.is_empty() && !out[k].2.is_empty())
                .collect();
            if caps == 1 && plays.len() == 1 {
                let (_, cap, _) = out.remove(i);
                let t = if plays[0] > i { plays[0] - 1 } else { plays[0] };
                out[t].1 = cap;
                continue;
            }
        }
        i += 1;
    }
}

/// The ports a stream connects, from `group_ports`' groups: (capture,
/// playback, whether the capture comes from `input_device`). The output
/// is `device`, else the first group with playback ports, else the first;
/// the inputs are `input_device`'s when it is there and has capture
/// ports, else the output's.
pub fn pick_ports(
    groups: &[(String, Vec<String>, Vec<String>)],
    device: Option<&str>,
    input_device: Option<&str>,
) -> (Vec<String>, Vec<String>, bool) {
    let chosen = device
        .and_then(|d| groups.iter().find(|g| g.0 == d))
        .or_else(|| groups.iter().find(|g| !g.2.is_empty()))
        .or(groups.first());
    let from = input_device
        .filter(|d| Some(*d) != chosen.map(|g| g.0.as_str()))
        .and_then(|d| groups.iter().find(|g| g.0 == d && !g.1.is_empty()));
    let playback = chosen.map(|g| g.2.clone()).unwrap_or_default();
    let capture = from
        .or(chosen)
        .map(|g| g.1.iter().take(MAX_INPUTS).cloned().collect())
        .unwrap_or_default();
    (capture, playback, from.is_some())
}

/// The physical JACK ports (capture, playback) through a probe client, or
/// None when no server answers.
fn jack_physical(jack_lib: Option<&str>) -> Option<(Vec<String>, Vec<String>)> {
    for (path, pw) in candidates(jack_lib) {
        let Ok(api) = JackApi::load(path, pw) else {
            continue;
        };
        let Ok(client) = jack_open_client(api, &jack_client_name("nirudaw-probe")) else {
            continue;
        };
        // SAFETY: a freshly opened client, closed once below.
        unsafe {
            let cap = jack_port_list(&api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_OUTPUT);
            let play = jack_port_list(&api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_INPUT);
            (api.client_close)(client);
            return Some((cap, play));
        }
    }
    None
}

/// The devices for `backend` (`Auto`: all): JACK clients with physical
/// ports (when a server answers), ALSA "default" and every playback PCM,
/// and "null". Takes up to a few seconds when a JACK server does not
/// answer: not on a GUI thread.
pub fn list_devices(backend: Backend, jack_lib: Option<&str>) -> Vec<MultiDevice> {
    let mut v = Vec::new();
    if matches!(backend, Backend::Auto | Backend::Jack) {
        if let Some((cap, play)) = jack_physical(jack_lib) {
            for (c, capture, playback) in group_ports(&cap, &play) {
                let capture: Vec<String> = capture.into_iter().take(MAX_INPUTS).collect();
                v.push(MultiDevice {
                    backend: Backend::Jack,
                    bluetooth: looks_bluetooth(&c)
                        || playback
                            .iter()
                            .chain(capture.iter())
                            .any(|p| looks_bluetooth(p)),
                    name: c.clone(),
                    id: c,
                    capture,
                    playback,
                });
            }
        }
    }
    let lr = || vec!["L".to_string(), "R".to_string()];
    if matches!(backend, Backend::Auto | Backend::Alsa) {
        v.push(MultiDevice {
            backend: Backend::Alsa,
            id: "default".into(),
            name: "System default (ALSA)".into(),
            capture: lr(),
            playback: lr(),
            bluetooth: false,
        });
        let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
        let pcm = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
        v.extend(alsa_devices(&cards, &pcm));
    }
    v.push(MultiDevice {
        backend: Backend::Null,
        id: "null".into(),
        name: "No sound (null)".into(),
        capture: lr(),
        playback: lr(),
        bluetooth: false,
    });
    v
}

/// The ALSA PCMs that play, as devices: inputs only where the same PCM
/// also records (an HDMI output has none).
fn alsa_devices(cards: &str, pcm: &str) -> Vec<MultiDevice> {
    let lr = || vec!["L".to_string(), "R".to_string()];
    let records: Vec<String> = alsa_pcms(cards, pcm, "capture")
        .into_iter()
        .map(|d| d.id)
        .collect();
    alsa_pcms(cards, pcm, "playback")
        .into_iter()
        .map(|d| MultiDevice {
            backend: Backend::Alsa,
            bluetooth: looks_bluetooth(&d.name),
            capture: if records.contains(&d.id) {
                lr()
            } else {
                Vec::new()
            },
            id: d.id,
            name: d.name,
            playback: lr(),
        })
        .collect()
}

// ---------------------------------------------------------------- JACK

type DisconnectFn = unsafe extern "C" fn(*mut JackClient, *mut JackPort) -> c_int;

/// What the process callback sees.
struct MShared {
    source: UnsafeCell<Box<dyn MultiSource>>,
    stats: Arc<Stats>,
    ins: Vec<*mut JackPort>,
    outs: [*mut JackPort; 4],
    /// The aux ports (left, right per pair), registered on first use
    /// (null until then) and read by the process thread.
    aux: [AtomicPtr<JackPort>; 2 * AUX_PAIRS],
    /// Bit k: aux pair k is connected (rendered).
    aux_on: AtomicU32,
    /// The hardware send ports by playback channel (null until used).
    hw: [AtomicPtr<JackPort>; HW_SENDS],
    /// Bit k: hardware send k is connected (rendered).
    hw_on: AtomicU32,
    get: unsafe extern "C" fn(*mut JackPort, u32) -> *mut c_void,
}

extern "C" fn multi_process(nframes: u32, arg: *mut c_void) -> c_int {
    // SAFETY: arg is the MShared that outlives the active client; only
    // this (single) process thread touches `source` while active. Port
    // buffers are valid for this cycle; inputs never alias outputs.
    unsafe {
        let sh = &*(arg as *const MShared);
        let n = nframes as usize;
        if n == 0 {
            return 0;
        }
        let mut outs: [*mut f32; 4] = [null_mut(); 4];
        for (k, o) in outs.iter_mut().enumerate() {
            let p = (sh.get)(sh.outs[k], nframes) as *mut f32;
            if p.is_null() {
                return 0;
            }
            *o = p;
        }
        // The connected aux pairs (zeroed: the source may leave them).
        let on = sh.aux_on.load(Ordering::Acquire);
        let mut aux: [*mut f32; 2 * AUX_PAIRS] = [null_mut(); 2 * AUX_PAIRS];
        if on != 0 {
            for (k, a) in aux.iter_mut().enumerate() {
                let port = sh.aux[k].load(Ordering::Acquire);
                if on & (1 << (k / 2)) != 0 && !port.is_null() {
                    let p = (sh.get)(port, nframes) as *mut f32;
                    if !p.is_null() {
                        std::slice::from_raw_parts_mut(p, n).fill(0.0);
                        *a = p;
                    }
                }
            }
        }
        let hon = sh.hw_on.load(Ordering::Acquire);
        let mut hw: [*mut f32; HW_SENDS] = [null_mut(); HW_SENDS];
        if hon != 0 {
            for (k, h) in hw.iter_mut().enumerate() {
                let port = sh.hw[k].load(Ordering::Acquire);
                if hon & (1 << k) != 0 && !port.is_null() {
                    let p = (sh.get)(port, nframes) as *mut f32;
                    if !p.is_null() {
                        std::slice::from_raw_parts_mut(p, n).fill(0.0);
                        *h = p;
                    }
                }
            }
        }
        if sh.stats.poisoned.load(Ordering::Relaxed) {
            for o in outs {
                std::slice::from_raw_parts_mut(o, n).fill(0.0);
            }
            return 0;
        }
        let nin = sh.ins.len().min(MAX_INPUTS);
        let mut ins: [*const f32; MAX_INPUTS] = [null(); MAX_INPUTS];
        for (k, i) in ins.iter_mut().enumerate().take(nin) {
            *i = (sh.get)(sh.ins[k], nframes) as *const f32;
        }
        let t0 = mono_ns();
        let src: &mut Box<dyn MultiSource> = &mut *sh.source.get();
        let mut at = 0;
        while at < n {
            let end = (at + MAX_BLOCK).min(n);
            let len = end - at;
            let slices: [&[f32]; MAX_INPUTS] = std::array::from_fn(|k| {
                if k < nin && !ins[k].is_null() {
                    std::slice::from_raw_parts(ins[k].add(at), len)
                } else {
                    &ZEROS[..len]
                }
            });
            let o: [&mut [f32]; 4] =
                std::array::from_fn(|k| std::slice::from_raw_parts_mut(outs[k].add(at), len));
            let ok = if hon != 0 {
                let mut a: Aux = std::array::from_fn(|k| {
                    let (l, r) = (aux[2 * k], aux[2 * k + 1]);
                    (!l.is_null() && !r.is_null()).then(|| {
                        (
                            std::slice::from_raw_parts_mut(l.add(at), len),
                            std::slice::from_raw_parts_mut(r.add(at), len),
                        )
                    })
                });
                let mut h: Hw = std::array::from_fn(|k| {
                    (!hw[k].is_null()).then(|| std::slice::from_raw_parts_mut(hw[k].add(at), len))
                });
                catch_unwind(AssertUnwindSafe(|| {
                    src.render_hw(&slices[..nin], o, &mut a, &mut h)
                }))
                .is_ok()
            } else if on == 0 {
                catch_unwind(AssertUnwindSafe(|| src.render(&slices[..nin], o))).is_ok()
            } else {
                let mut a: Aux = std::array::from_fn(|k| {
                    let (l, r) = (aux[2 * k], aux[2 * k + 1]);
                    (!l.is_null() && !r.is_null()).then(|| {
                        (
                            std::slice::from_raw_parts_mut(l.add(at), len),
                            std::slice::from_raw_parts_mut(r.add(at), len),
                        )
                    })
                });
                catch_unwind(AssertUnwindSafe(|| {
                    src.render_aux(&slices[..nin], o, &mut a)
                }))
                .is_ok()
            };
            if !ok {
                sh.stats.poisoned.store(true, Ordering::Relaxed);
                for o in outs {
                    std::slice::from_raw_parts_mut(o, n).fill(0.0);
                }
                return 0;
            }
            at = end;
        }
        let rate = sh.stats.rate.load(Ordering::Relaxed).max(1) as u64;
        if mono_ns().saturating_sub(t0) > nframes as u64 * 1_000_000_000 / rate {
            sh.stats.late.fetch_add(1, Ordering::Relaxed);
        }
    }
    0
}

extern "C" fn multi_shutdown(arg: *mut c_void) {
    // SAFETY: see multi_process.
    let sh = unsafe { &*(arg as *const MShared) };
    sh.stats.alive.store(false, Ordering::Release);
}

extern "C" fn multi_buffer(nframes: u32, arg: *mut c_void) -> c_int {
    // SAFETY: see multi_process.
    let sh = unsafe { &*(arg as *const MShared) };
    sh.stats.latency.store(nframes, Ordering::Relaxed);
    sh.stats.period.store(nframes, Ordering::Relaxed);
    0
}

extern "C" fn multi_rate(rate: u32, arg: *mut c_void) -> c_int {
    // SAFETY: see multi_process.
    let sh = unsafe { &*(arg as *const MShared) };
    sh.stats.rate.store(rate, Ordering::Relaxed);
    0
}

extern "C" fn multi_xrun(arg: *mut c_void) -> c_int {
    // SAFETY: see multi_process.
    let sh = unsafe { &*(arg as *const MShared) };
    sh.stats.xruns.fetch_add(1, Ordering::Relaxed);
    0
}

struct MultiJack {
    api: JackApi,
    client: *mut JackClient,
    shared: *mut MShared,
    disconnect: Option<DisconnectFn>,
    capture: Vec<String>,
    playback: Vec<String>,
}

// SAFETY: the JACK client API may be used from any non-real-time thread;
// `shared` is freed only in Drop after the client is closed.
unsafe impl Send for MultiJack {}

impl Drop for MultiJack {
    fn drop(&mut self) {
        // SAFETY: deactivate returns after the callback stopped for good;
        // close frees the client; then the shared state is dropped.
        unsafe {
            let sh = &*self.shared;
            if sh.stats.alive.load(Ordering::Acquire) {
                (self.api.deactivate)(self.client);
            }
            (self.api.client_close)(self.client);
            drop(Box::from_raw(self.shared));
        }
    }
}

impl MultiJack {
    fn connect(&self, from: &str, to: &str) -> bool {
        let (Ok(a), Ok(b)) = (CString::new(from), CString::new(to)) else {
            return false;
        };
        // SAFETY: an open client and valid names.
        let rc = unsafe { (self.api.connect)(self.client, a.as_ptr(), b.as_ptr()) };
        rc == 0 || rc == libc::EEXIST
    }

    fn port_name(&self, p: *mut JackPort) -> String {
        // SAFETY: our own registered port.
        unsafe { CStr::from_ptr((self.api.port_name)(p)) }
            .to_string_lossy()
            .into_owned()
    }

    fn set_cue(&self, cue: Option<(u32, u32)>) -> bool {
        // SAFETY: shared lives until Drop.
        let sh = unsafe { &*self.shared };
        if let Some(f) = self.disconnect {
            for p in &sh.outs[2..] {
                // SAFETY: an open client and our own port.
                unsafe { f(self.client, *p) };
            }
        }
        let Some((a, b)) = cue else { return true };
        let (Some(pa), Some(pb)) = (self.playback.get(a as usize), self.playback.get(b as usize))
        else {
            return false;
        };
        let (cl, cr) = (self.port_name(sh.outs[2]), self.port_name(sh.outs[3]));
        self.connect(&cl, pa) & self.connect(&cr, pb)
    }

    /// Aux pair `k` to device playback channels (None: unconnected, and
    /// no longer rendered). Its ports are registered the first time.
    fn set_aux(&self, k: usize, to: Option<(u32, u32)>) -> bool {
        if k >= AUX_PAIRS {
            return false;
        }
        // SAFETY: shared lives until Drop.
        let sh = unsafe { &*self.shared };
        let ports = [&sh.aux[2 * k], &sh.aux[2 * k + 1]];
        if let Some(f) = self.disconnect {
            for p in ports {
                let p = p.load(Ordering::Acquire);
                if !p.is_null() {
                    // SAFETY: an open client and our own port.
                    unsafe { f(self.client, p) };
                }
            }
        }
        sh.aux_on.fetch_and(!(1 << k), Ordering::AcqRel);
        let Some((a, b)) = to else { return true };
        let (Some(pa), Some(pb)) = (self.playback.get(a as usize), self.playback.get(b as usize))
        else {
            return false;
        };
        for (side, p) in ports.iter().enumerate() {
            if p.load(Ordering::Acquire).is_null() {
                let name = CString::new(format!(
                    "{}_{}",
                    AUX_NAMES[k],
                    if side == 0 { "l" } else { "r" }
                ))
                .unwrap_or_default();
                // SAFETY: an open client; registering a port while
                // active is allowed (not on the process thread).
                let port = unsafe {
                    (self.api.port_register)(
                        self.client,
                        name.as_ptr(),
                        JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                        JACK_PORT_IS_OUTPUT,
                        0,
                    )
                };
                if port.is_null() {
                    return false;
                }
                p.store(port, Ordering::Release);
            }
        }
        let (l, r) = (
            self.port_name(ports[0].load(Ordering::Acquire)),
            self.port_name(ports[1].load(Ordering::Acquire)),
        );
        let ok = self.connect(&l, pa) & self.connect(&r, pb);
        if ok {
            sh.aux_on.fetch_or(1 << k, Ordering::AcqRel);
        }
        ok
    }

    /// Hardware send `ch` to device playback channel `ch` (on) or
    /// unconnected and no longer rendered (off). Its port is registered
    /// the first time.
    fn set_hw(&self, ch: usize, on: bool) -> bool {
        if ch >= HW_SENDS {
            return false;
        }
        // SAFETY: shared lives until Drop.
        let sh = unsafe { &*self.shared };
        let port = &sh.hw[ch];
        if let Some(f) = self.disconnect {
            let p = port.load(Ordering::Acquire);
            if !p.is_null() {
                // SAFETY: an open client and our own port.
                unsafe { f(self.client, p) };
            }
        }
        sh.hw_on.fetch_and(!(1 << ch), Ordering::AcqRel);
        if !on {
            return true;
        }
        let Some(dst) = self.playback.get(ch) else {
            return false;
        };
        if port.load(Ordering::Acquire).is_null() {
            let name = CString::new(format!("hw_out_{}", ch + 1)).unwrap_or_default();
            // SAFETY: an open client; registering a port while active is
            // allowed (not on the process thread).
            let p = unsafe {
                (self.api.port_register)(
                    self.client,
                    name.as_ptr(),
                    JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                    JACK_PORT_IS_OUTPUT,
                    0,
                )
            };
            if p.is_null() {
                return false;
            }
            port.store(p, Ordering::Release);
        }
        let ok = self.connect(&self.port_name(port.load(Ordering::Acquire)), dst);
        if ok {
            sh.hw_on.fetch_or(1 << ch, Ordering::AcqRel);
        }
        ok
    }

    /// Connect our own hardware send `ch` to our own input `input` as
    /// well (a software cable through the JACK graph: tests).
    fn hw_loop(&self, ch: usize, input: usize) -> bool {
        // SAFETY: shared lives until Drop.
        let sh = unsafe { &*self.shared };
        let (Some(port), Some(inp)) = (sh.hw.get(ch), sh.ins.get(input)) else {
            return false;
        };
        let p = port.load(Ordering::Acquire);
        if p.is_null() {
            return false;
        }
        self.connect(&self.port_name(p), &self.port_name(*inp))
    }

    fn latency(&self, input: bool) -> u32 {
        // SAFETY: shared lives until Drop; ports are ours.
        unsafe {
            let sh = &*self.shared;
            let buf = sh.stats.period.load(Ordering::Relaxed);
            let (port, mode) = if input {
                match sh.ins.first() {
                    Some(p) => (*p, JACK_CAPTURE_LATENCY),
                    None => return 0,
                }
            } else {
                (sh.outs[0], JACK_PLAYBACK_LATENCY)
            };
            if let Some(f) = self.api.port_get_latency_range {
                if sh.stats.alive.load(Ordering::Acquire) {
                    let mut r = JackLatencyRange::default();
                    f(port, mode, &mut r);
                    if r.max > 0 {
                        return r.max;
                    }
                }
            }
            buf
        }
    }
}

type Back = Box<dyn MultiSource>;

fn open_jack_multi(
    api: JackApi,
    opts: &MultiOptions,
    source: Back,
) -> Result<(MultiJack, Arc<Stats>), (String, Back)> {
    if api.pipewire {
        request_pipewire_latency(&Options {
            rate: opts.rate,
            buffer_frames: opts.buffer_frames,
            ..Options::default()
        });
    }
    let client = match jack_open_client(api, &jack_client_name(&opts.client_name)) {
        Ok(c) => c,
        Err(e) => return Err((e, source)),
    };
    // SAFETY: client is open; the JACK order is followed: register ports,
    // set callbacks, activate, connect. On failure it is closed once.
    unsafe {
        let fail = |msg: &str, source: Back| {
            (api.client_close)(client);
            Err((format!("JACK ({}): {msg}", api.path), source))
        };
        let cap = jack_port_list(&api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_OUTPUT);
        let play = jack_port_list(&api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_INPUT);
        let groups = group_ports(&cap, &play);
        let (capture, playback, _) = pick_ports(
            &groups,
            opts.device.as_deref(),
            opts.input_device.as_deref(),
        );
        let mut ins = Vec::with_capacity(capture.len());
        for k in 0..capture.len() {
            let name = CString::new(format!("in_{}", k + 1)).unwrap_or_default();
            let p = (api.port_register)(
                client,
                name.as_ptr(),
                JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                JACK_PORT_IS_INPUT,
                0,
            );
            if p.is_null() {
                return fail("cannot register input ports", source);
            }
            ins.push(p);
        }
        let mut outs = [null_mut(); 4];
        for (k, n) in [c"main_l", c"main_r", c"cue_l", c"cue_r"]
            .iter()
            .enumerate()
        {
            let p = (api.port_register)(
                client,
                n.as_ptr(),
                JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                JACK_PORT_IS_OUTPUT,
                0,
            );
            if p.is_null() {
                return fail("cannot register output ports", source);
            }
            outs[k] = p;
        }
        let rate = (api.get_sample_rate)(client);
        let buffer = (api.get_buffer_size)(client);
        let stats = Stats::new(rate, buffer);
        let shared = Box::into_raw(Box::new(MShared {
            source: UnsafeCell::new(source),
            stats: stats.clone(),
            ins,
            outs,
            aux: std::array::from_fn(|_| AtomicPtr::new(null_mut())),
            aux_on: AtomicU32::new(0),
            hw: std::array::from_fn(|_| AtomicPtr::new(null_mut())),
            hw_on: AtomicU32::new(0),
            get: api.port_get_buffer,
        }));
        let arg = shared as *mut c_void;
        let take_back = |s: *mut MShared| Box::from_raw(s).source.into_inner();
        if (api.set_process_callback)(client, multi_process, arg) != 0 {
            return fail("cannot set the process callback", take_back(shared));
        }
        (api.on_shutdown)(client, multi_shutdown, arg);
        (api.set_buffer_size_callback)(client, multi_buffer, arg);
        if let Some(f) = api.set_sample_rate_callback {
            f(client, multi_rate, arg);
        }
        if let Some(f) = api.set_xrun_callback {
            f(client, multi_xrun, arg);
        }
        if (api.activate)(client) != 0 {
            return fail("cannot activate the client", take_back(shared));
        }
        let disconnect = Lib::open(api.path)
            .ok()
            .and_then(|l| l.sym::<DisconnectFn>(c"jack_port_disconnect"));
        let j = MultiJack {
            api,
            client,
            shared,
            disconnect,
            capture,
            playback,
        };
        let sh = &*shared;
        for (k, src) in j.capture.iter().enumerate() {
            let dst = j.port_name(sh.ins[k]);
            j.connect(src, &dst);
        }
        if let Some(first) = j.playback.first() {
            let second = j.playback.get(1).unwrap_or(first);
            j.connect(&j.port_name(sh.outs[0]), first);
            j.connect(&j.port_name(sh.outs[1]), second);
        }
        j.set_cue(opts.cue);
        for (k, a) in opts.aux.iter().enumerate() {
            if a.is_some() {
                j.set_aux(k, *a);
            }
        }
        Ok((j, stats))
    }
}

// ---------------------------------------------------------------- stereo fallback

/// A `MultiSource` as a stereo duplex `Source` (two inputs, the cue
/// outputs rendered into scratch and dropped).
struct StereoAdapter {
    src: Back,
    cl: Box<[f32]>,
    cr: Box<[f32]>,
}

impl Source for StereoAdapter {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(MAX_BLOCK);
        self.render_duplex((&ZEROS[..n], &ZEROS[..n]), l, r);
    }
    fn render_duplex(&mut self, input: (&[f32], &[f32]), l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len()).min(MAX_BLOCK);
        let (cl, cr) = (&mut self.cl[..n], &mut self.cr[..n]);
        self.src
            .render(&[input.0, input.1], [&mut l[..n], &mut r[..n], cl, cr]);
    }
}

// ---------------------------------------------------------------- the stream

enum MInner {
    Jack(MultiJack),
    Stereo(Output),
}

/// A running multi-channel stream. Dropping it stops the sound and drops
/// the source.
pub struct MultiOutput {
    inner: MInner,
    stats: Option<Arc<Stats>>,
    backend: Backend,
    name: String,
    device: String,
    inputs: Vec<String>,
    outputs: Vec<String>,
}

impl MultiOutput {
    /// Open `opts.backend` (`Auto`: JACK, else ALSA, else null).
    pub fn open(opts: &MultiOptions, source: Box<dyn MultiSource>) -> Result<MultiOutput, String> {
        let mut source = source;
        let mut errors = Vec::new();
        if matches!(opts.backend, Backend::Auto | Backend::Jack) {
            for (path, pw) in candidates(opts.jack_lib.as_deref()) {
                let api = match JackApi::load(path, pw) {
                    Ok(a) => a,
                    Err(e) => {
                        errors.push(e);
                        continue;
                    }
                };
                match open_jack_multi(api, opts, source) {
                    Ok((j, stats)) => {
                        let name = if api.pipewire {
                            "JACK (PipeWire)"
                        } else {
                            "JACK"
                        };
                        let device = j
                            .playback
                            .first()
                            .or(j.capture.first())
                            .and_then(|p| p.split_once(':'))
                            .map(|(c, _)| c.to_string())
                            .unwrap_or_default();
                        return Ok(MultiOutput {
                            inputs: j.capture.clone(),
                            outputs: j.playback.clone(),
                            inner: MInner::Jack(j),
                            stats: Some(stats),
                            backend: Backend::Jack,
                            name: name.into(),
                            device,
                        });
                    }
                    Err((e, s)) => {
                        errors.push(e);
                        source = s;
                    }
                }
            }
            if opts.backend == Backend::Jack {
                return Err(errors.join("; "));
            }
        }
        let adapter: Box<dyn Source> = Box::new(StereoAdapter {
            src: source,
            cl: vec![0.0; MAX_BLOCK].into_boxed_slice(),
            cr: vec![0.0; MAX_BLOCK].into_boxed_slice(),
        });
        let o = Options {
            backend: opts.backend,
            rate: opts.rate,
            client_name: opts.client_name.clone(),
            buffer_frames: opts.buffer_frames,
            device: None,
            capture: Some(Capture {
                device: None,
                mode: CaptureMode::Stereo,
            }),
        };
        let lr = || vec!["L".to_string(), "R".to_string()];
        let mut adapter = adapter;
        if matches!(opts.backend, Backend::Auto | Backend::Alsa) {
            // A device id is an ALSA PCM only when ALSA was asked for (in
            // Auto it is a JACK client name that is not there).
            let dev = opts
                .device
                .clone()
                .filter(|d| opts.backend == Backend::Alsa && looks_like_alsa(d) && d != "null")
                .unwrap_or_else(|| "default".into());
            let mut o = o.clone();
            o.capture = Some(Capture {
                device: Some(dev.clone()),
                mode: CaptureMode::Stereo,
            });
            match open_alsa_with(
                &dev,
                want_rate(&o),
                o.buffer_frames,
                o.capture.as_ref(),
                adapter,
            ) {
                Ok(parts) => {
                    let out = Output::from_alsa(parts, &dev, &o);
                    return Ok(MultiOutput {
                        name: out.backend_name().to_string(),
                        inner: MInner::Stereo(out),
                        stats: None,
                        backend: Backend::Alsa,
                        device: dev,
                        inputs: lr(),
                        outputs: lr(),
                    });
                }
                Err((e, back)) => {
                    errors.push(e);
                    match back {
                        Some(s) if opts.backend == Backend::Auto => adapter = s,
                        _ => return Err(errors.join("; ")),
                    }
                }
            }
        }
        let out = Output::open_null(&o, adapter).map_err(|e| {
            errors.push(e);
            errors.join("; ")
        })?;
        Ok(MultiOutput {
            name: "Null".into(),
            inner: MInner::Stereo(out),
            stats: None,
            backend: Backend::Null,
            device: "null".into(),
            inputs: lr(),
            outputs: lr(),
        })
    }

    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// "JACK (PipeWire)", "JACK", "ALSA default", "Null".
    pub fn backend_name(&self) -> &str {
        &self.name
    }

    /// The device id in use (a JACK client name, an ALSA PCM, "null").
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The device's input channels (JACK: the capture ports connected to
    /// in_1, in_2, ...).
    pub fn inputs(&self) -> &[String] {
        &self.inputs
    }

    /// The device's output channels (JACK: its playback ports).
    pub fn outputs(&self) -> &[String] {
        &self.outputs
    }

    pub fn rate(&self) -> u32 {
        match (&self.inner, &self.stats) {
            (MInner::Jack(_), Some(s)) => s.rate.load(Ordering::Relaxed),
            (MInner::Stereo(o), _) => o.rate(),
            _ => 0,
        }
    }

    /// 1.16.1: ask for a block of `frames` now, while it plays (under
    /// PipeWire's JACK: this client's own quantum, which PipeWire's
    /// `clock.force-quantum` overrides). Ok(false): this backend cannot
    /// (ALSA, null, a JACK2 server): open it again with the new size.
    pub fn set_buffer_frames(&self, frames: u32) -> Result<bool, String> {
        match &self.inner {
            MInner::Jack(j) => set_jack_buffer(&j.api, j.client, frames),
            MInner::Stereo(o) => o.set_buffer_frames(frames),
        }
    }

    /// True for JACK under PipeWire (the block can change while it plays).
    pub fn live_buffer(&self) -> bool {
        match &self.inner {
            MInner::Jack(j) => j.api.pipewire && j.api.set_buffer_size.is_some(),
            MInner::Stereo(o) => {
                matches!(&o.inner, Inner::Jack(j) if j.api.pipewire && j.api.set_buffer_size.is_some())
            }
        }
    }

    /// The block size the backend runs with.
    pub fn buffer_frames(&self) -> u32 {
        match (&self.inner, &self.stats) {
            (MInner::Jack(_), Some(s)) => s.period.load(Ordering::Relaxed),
            (MInner::Stereo(o), _) => o.buffer_frames(),
            _ => 0,
        }
    }

    pub fn xruns(&self) -> u64 {
        match (&self.inner, &self.stats) {
            (MInner::Jack(_), Some(s)) => s
                .xruns
                .load(Ordering::Relaxed)
                .max(s.late.load(Ordering::Relaxed)),
            (MInner::Stereo(o), _) => o.xruns(),
            _ => 0,
        }
    }

    /// False after the JACK server went away or ALSA failed for good.
    pub fn alive(&self) -> bool {
        match (&self.inner, &self.stats) {
            (MInner::Jack(_), Some(s)) => {
                s.alive.load(Ordering::Acquire) && !s.poisoned.load(Ordering::Relaxed)
            }
            (MInner::Stereo(o), _) => o.alive() && !o.source_failed(),
            _ => false,
        }
    }

    /// Capture latency in frames (JACK: the capture port's latency range;
    /// else one buffer).
    pub fn input_latency(&self) -> u32 {
        match &self.inner {
            MInner::Jack(j) => j.latency(true),
            MInner::Stereo(o) => o.buffer_frames(),
        }
    }

    /// Playback latency in frames (JACK: the playback latency range).
    pub fn output_latency(&self) -> u32 {
        match &self.inner {
            MInner::Jack(j) => j.latency(false),
            MInner::Stereo(o) => o.latency_frames(),
        }
    }

    /// Connect the cue outputs to device playback channels `a`, `b`
    /// (None: unconnected). False when the device has no such channels or
    /// the backend has no cue outputs (ALSA, null).
    pub fn set_cue(&self, cue: Option<(u32, u32)>) -> bool {
        match &self.inner {
            MInner::Jack(j) => j.set_cue(cue),
            MInner::Stereo(_) => cue.is_none(),
        }
    }

    /// Connect aux pair `k` (`AUX_NAMES`) to device playback channels
    /// (None: unconnected). False when the device has no such channels or
    /// the backend has no aux outputs (ALSA, null).
    pub fn set_aux(&self, k: usize, to: Option<(u32, u32)>) -> bool {
        match &self.inner {
            MInner::Jack(j) => j.set_aux(k, to),
            MInner::Stereo(_) => to.is_none(),
        }
    }

    /// Whether this backend has aux outputs (JACK).
    pub fn has_aux(&self) -> bool {
        matches!(self.inner, MInner::Jack(_))
    }

    /// Connect hardware send `ch` (`HW_SENDS`) to device playback channel
    /// `ch` (on) or disconnect it (off). False when the device has no such
    /// channel or the backend has no hardware sends (ALSA, null).
    pub fn set_hw(&self, ch: usize, on: bool) -> bool {
        match &self.inner {
            MInner::Jack(j) => j.set_hw(ch, on),
            MInner::Stereo(_) => !on,
        }
    }

    /// Tests: hardware send `ch` also into this stream's own input
    /// `input` (a cable through the JACK graph, one period late).
    pub fn hw_loopback(&self, ch: usize, input: usize) -> bool {
        match &self.inner {
            MInner::Jack(j) => j.hw_loop(ch, input),
            MInner::Stereo(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn an_alsa_output_without_capture_has_no_inputs() {
        let cards = " 0 [Generic        ]: HDA-Intel - HD-Audio Generic\n";
        let pcm = "00-00: ALC222 Analog : ALC222 Analog : playback 1 : capture 1\n\
                   00-02: ALC222 Alt Analog : ALC222 Alt Analog : capture 1\n\
                   00-03: HDMI 0 : HDMI 0 : playback 1\n";
        let v = alsa_devices(cards, pcm);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].capture.len(), 2, "{}", v[0].name);
        assert!(v[1].name.contains("HDMI"));
        assert!(v[1].capture.is_empty());
        assert_eq!(v[1].playback.len(), 2);
    }

    #[test]
    fn bluetooth_names() {
        assert!(looks_bluetooth("bluez_output.00_11.a2dp-sink"));
        assert!(looks_bluetooth("WH-1000XM4 Headset"));
        assert!(looks_bluetooth("JBL BT speaker"));
        assert!(!looks_bluetooth("Built-in Audio Analog Stereo"));
        assert!(!looks_bluetooth("UMC1820"));
        assert!(!looks_bluetooth("Abt Audio"));
    }

    #[test]
    fn a_cards_input_and_output_profiles_join() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let cap = s(&[
            "Scarlett 4i4 USB Analog Surround 2.1:capture_FL",
            "Scarlett 4i4 USB Analog Surround 2.1:capture_FR",
            "RODE NT-USB Analog Stereo:capture_FL",
        ]);
        let play = s(&[
            "Scarlett 4i4 USB Analog Surround 4.0:playback_FL",
            "Scarlett 4i4 USB Analog Surround 4.0:playback_FR",
            "RODE NT-USB Analog Stereo:playback_FL",
            "sof-hda-dsp Speaker:playback_FL",
        ]);
        let g = group_ports(&cap, &play);
        let sc = g.iter().find(|e| e.0.starts_with("Scarlett")).unwrap();
        assert_eq!(sc.0, "Scarlett 4i4 USB Analog Surround 4.0");
        assert_eq!(sc.1.len(), 2);
        assert_eq!(sc.2.len(), 2);
        assert_eq!(g.iter().filter(|e| e.0.starts_with("Scarlett")).count(), 1);
        // A card already holding both keeps its own; others are untouched.
        assert_eq!(g.len(), 3);
        // Two input-only clients of one card stay apart (ambiguous).
        let cap2 = s(&["X Pro:capture_1", "X Analog Stereo:capture_FL"]);
        let play2 = s(&["X Analog Surround 4.0:playback_FL"]);
        assert_eq!(group_ports(&cap2, &play2).len(), 3);
    }

    #[test]
    fn inputs_come_from_the_input_device_when_it_has_some() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        // A split profile the heuristic does not join (two input clients).
        let cap = s(&[
            "Card Pro:capture_AUX0",
            "Card Pro:capture_AUX1",
            "Card Analog Stereo:capture_FL",
            "USB Mic Mono:capture_MONO",
        ]);
        let play = s(&[
            "Card Analog Surround 4.0:playback_FL",
            "Card Analog Surround 4.0:playback_FR",
        ]);
        let g = group_ports(&cap, &play);
        let out = Some("Card Analog Surround 4.0");
        // Same as output: the output has no inputs.
        let (c, p, other) = pick_ports(&g, out, None);
        assert!(c.is_empty());
        assert_eq!(p.len(), 2);
        assert!(!other);
        // Another client's capture ports.
        let (c, p, other) = pick_ports(&g, out, Some("Card Pro"));
        assert_eq!(c, s(&["Card Pro:capture_AUX0", "Card Pro:capture_AUX1"]));
        assert_eq!(p.len(), 2);
        assert!(other);
        let (c, _, _) = pick_ports(&g, out, Some("USB Mic Mono"));
        assert_eq!(c, s(&["USB Mic Mono:capture_MONO"]));
        // Gone, or no inputs, or the output itself: the output's inputs.
        for d in ["Gone", "Card Analog Surround 4.0"] {
            let (c, p, other) = pick_ports(&g, out, Some(d));
            assert!(c.is_empty() && p.len() == 2 && !other, "{d}");
        }
        // No device asked for: the first with playback ports.
        let (_, p, _) = pick_ports(&g, None, None);
        assert_eq!(p.len(), 2);
        // At most MAX_INPUTS inputs.
        let many: Vec<String> = (0..MAX_INPUTS + 4)
            .map(|k| format!("Big:capture_{k}"))
            .collect();
        let g = group_ports(&many, &s(&["Out:playback_1"]));
        let (c, _, _) = pick_ports(&g, Some("Out"), Some("Big"));
        assert_eq!(c.len(), MAX_INPUTS);
    }

    #[test]
    fn ports_group_by_client() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let cap = s(&["UMC:capture_1", "UMC:capture_2", "Mic:capture_MONO"]);
        let play = s(&[
            "UMC:playback_1",
            "UMC:playback_2",
            "Built-in:playback_FL",
            "Built-in:monitor_FL",
        ]);
        let g = group_ports(&cap, &play);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].0, "UMC");
        assert_eq!(g[0].1.len(), 2);
        assert_eq!(g[0].2.len(), 2);
        assert_eq!(g[1].0, "Built-in");
        assert_eq!(g[1].2, s(&["Built-in:playback_FL"]));
        assert_eq!(g[2].0, "Mic");
        assert!(g[2].2.is_empty());
    }

    struct Probe {
        calls: Arc<AtomicU64>,
        peak: Arc<AtomicU32>,
        chans: Arc<AtomicU32>,
    }

    impl MultiSource for Probe {
        fn render(&mut self, inputs: &[&[f32]], outputs: [&mut [f32]; 4]) {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.chans.store(inputs.len() as u32, Ordering::Relaxed);
            let mut pk = 0.0f32;
            for i in inputs {
                assert_eq!(i.len(), outputs[0].len());
                for x in i.iter() {
                    pk = pk.max(x.abs());
                }
            }
            self.peak.fetch_max(pk.to_bits(), Ordering::Relaxed);
            for o in outputs {
                assert!(o.len() <= MAX_BLOCK);
                o.fill(0.25);
            }
        }
    }

    fn probe() -> (Probe, Arc<AtomicU64>, Arc<AtomicU32>, Arc<AtomicU32>) {
        let p = Probe {
            calls: Arc::new(AtomicU64::new(0)),
            peak: Arc::new(AtomicU32::new(0)),
            chans: Arc::new(AtomicU32::new(0)),
        };
        let (a, b, c) = (p.calls.clone(), p.peak.clone(), p.chans.clone());
        (p, a, b, c)
    }

    #[test]
    fn null_multi_runs_with_two_inputs() {
        std::env::set_var("NIRUIO_TEST_INPUT", "sine");
        let (p, calls, peak, chans) = probe();
        let opts = MultiOptions {
            backend: Backend::Null,
            ..MultiOptions::default()
        };
        let out = MultiOutput::open(&opts, Box::new(p)).unwrap();
        assert_eq!(out.backend(), Backend::Null);
        assert_eq!(out.rate(), 48_000);
        assert_eq!(out.inputs().len(), 2);
        assert!(!out.set_cue(Some((2, 3))));
        assert!(!out.has_aux());
        assert!(!out.set_aux(0, Some((2, 3))));
        assert!(out.set_aux(0, None));
        let t = Instant::now();
        while calls.load(Ordering::Relaxed) < 10 && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(calls.load(Ordering::Relaxed) >= 10);
        assert_eq!(chans.load(Ordering::Relaxed), 2);
        // The test tone (-20 dBFS) comes in.
        let pk = f32::from_bits(peak.load(Ordering::Relaxed));
        assert!(pk > 0.05 && pk < 0.2, "{pk}");
        assert!(out.alive());
        assert!(out.output_latency() > 0);
    }

    #[test]
    fn device_list_ends_with_null() {
        let v = list_devices(Backend::Null, None);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].id, "null");
    }

    /// A private jackd with the dummy driver (never the desktop's audio
    /// graph): `NIRUDAW_TEST_JACK=1` runs it; `NIRUDAW_TEST_LIBJACK`
    /// names the JACK2 libjack (default the system one).
    #[test]
    fn jack_private_multi() {
        if std::env::var("NIRUDAW_TEST_JACK").as_deref() != Ok("1") {
            eprintln!("NIRUDAW_TEST_JACK is not 1: skipped");
            return;
        }
        let lib = std::env::var("NIRUDAW_TEST_LIBJACK")
            .unwrap_or_else(|_| "/lib/x86_64-linux-gnu/libjack.so.0".into());
        let server = format!("nirudaw-test-{}", std::process::id());
        let mut jackd = std::process::Command::new("jackd")
            .args([
                "-r", "-n", &server, "-d", "dummy", "-r", "48000", "-p", "256",
            ])
            .args(["-C", "6", "-P", "4"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("jackd");
        std::env::set_var("JACK_DEFAULT_SERVER", &server);
        let mut devs = Vec::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            devs = list_devices(Backend::Jack, Some(&lib));
            if !devs.is_empty() {
                break;
            }
        }
        let result = std::panic::catch_unwind(|| {
            let d = devs.iter().find(|d| d.id == "system").expect("system");
            assert_eq!(d.capture.len(), 6);
            assert_eq!(d.playback.len(), 4);
            assert!(!d.bluetooth);
            let (p, calls, _, chans) = probe();
            let opts = MultiOptions {
                backend: Backend::Jack,
                device: Some("system".into()),
                cue: Some((2, 3)),
                jack_lib: Some(lib.clone()),
                ..MultiOptions::default()
            };
            let out = MultiOutput::open(&opts, Box::new(p)).unwrap();
            // Never the desktop's PipeWire.
            assert_eq!(out.backend_name(), "JACK");
            assert_eq!(out.device(), "system");
            assert_eq!(out.inputs().len(), 6);
            assert_eq!(out.rate(), 48_000);
            assert_eq!(out.buffer_frames(), 256);
            let t = Instant::now();
            while calls.load(Ordering::Relaxed) < 20 && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(calls.load(Ordering::Relaxed) >= 20);
            assert_eq!(chans.load(Ordering::Relaxed), 6);
            assert!(out.alive());
            assert!(out.set_cue(Some((0, 1))));
            assert!(out.set_cue(None));
            assert!(!out.set_cue(Some((7, 8))));
            assert!(out.has_aux());
            assert!(out.set_aux(0, Some((2, 3))));
            assert!(out.set_aux(4, Some((0, 1))));
            assert!(out.set_aux(0, None));
            assert!(!out.set_aux(1, Some((7, 8))));
            assert!(!out.set_aux(AUX_PAIRS, Some((0, 1))));
            // 1.9.0 hardware sends: one mono port per playback channel.
            assert!(out.set_hw(2, true));
            assert!(out.set_hw(3, true));
            assert!(out.set_hw(3, false));
            assert!(!out.set_hw(7, true));
            assert!(!out.set_hw(HW_SENDS, true));
            assert!(out.hw_loopback(2, 0));
            let c0 = calls.load(Ordering::Relaxed);
            let t = Instant::now();
            while calls.load(Ordering::Relaxed) < c0 + 20 && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(calls.load(Ordering::Relaxed) >= c0 + 20);
            assert!(out.alive());
            eprintln!(
                "jack multi: in latency {} out latency {}",
                out.input_latency(),
                out.output_latency()
            );
            assert!(out.output_latency() >= 256);
        });
        let _ = jackd.kill();
        let _ = jackd.wait();
        if let Err(e) = result {
            std::panic::resume_unwind(e);
        }
    }
}
