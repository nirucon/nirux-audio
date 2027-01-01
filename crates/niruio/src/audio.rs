//! Audio output (playback) for the NIRUX audio standalone apps on Linux
//! (NIRUMASTERLAB, NIRUDAMB). Moved here from `nirumasterlab-core`, which
//! re-exports it as `output`; the `NIRUMASTERLAB_*` variables keep their
//! names and apply to every app.
//!
//! Nothing here links against a sound library at build time: libjack and
//! libasound are loaded at run time with `dlopen`, so the build needs no
//! `-dev` package and the binary starts on a machine that has neither.
//!
//! # Backend order (`Backend::Auto`)
//!
//! 1. **JACK through PipeWire.** If one of the known private PipeWire libjack
//!    files exists (Debian and Ubuntu: `/usr/lib/<triplet>/pipewire-0.3/jack/`,
//!    Void and others: `/usr/lib/pipewire-0.3/jack/`, Fedora style:
//!    `/usr/lib64/pipewire-0.3/jack/`), it is loaded by absolute path. That is
//!    what `pw-jack` does with `LD_LIBRARY_PATH`, so the app joins the
//!    PipeWire graph as a JACK client without any setup, next to REAPER.
//!    Then the system `libjack.so.0` is tried (on Arch, `pipewire-jack`
//!    provides it; elsewhere it may be JACK2 talking to a real jackd).
//!    The client is always opened with `JackNoStartServer`, so no jackd is
//!    ever started, and the open runs on a helper thread with a timeout so a
//!    server that does not answer cannot hang the app.
//!    JACK comes first because it gives the lowest and most predictable
//!    latency, it is the path the owner's DAW uses, and it reports xruns
//!    and the real output latency.
//! 2. **ALSA** through `libasound.so.2`, device from the environment
//!    variable `NIRUMASTERLAB_ALSA_DEVICE` or `default` (on PipeWire systems
//!    with pipewire-alsa this is PipeWire again). Interleaved stereo in
//!    float, s32 or s16 (first one the device takes) through
//!    `snd_pcm_set_params` with soft resampling and about 50 ms latency, on
//!    a writer thread that asks for SCHED_FIFO and recovers from xruns with
//!    `snd_pcm_recover`.
//! 3. **Null**: a thread that pulls blocks at the real-time pace and throws
//!    them away. Auto always ends here, so the app keeps running (meters,
//!    tests, Xvfb smoke tests) on a machine without sound.
//!
//! `NIRUMASTERLAB_AUDIO=auto|jack|alsa|null` overrides `Options::backend`.
//! `Options::device` picks the ALSA PCM (else `NIRUMASTERLAB_ALSA_DEVICE`,
//! else `default`) or the JACK playback client to connect to (a port name
//! prefix; else the first physical playback ports). `Options::buffer_frames`
//! asks for a buffer size: under PipeWire's JACK it sets `PIPEWIRE_LATENCY`
//! before the first client opens (PipeWire honours the smallest request of
//! the running clients, so the graph quantum may be smaller still). PipeWire's
//! libjack reads it once per process, at its first client: a size chosen
//! later applies when the app starts again (tested). A real JACK2 server
//! keeps its own size (changing it would change it for every client). ALSA
//! gets a buffer of three such periods and takes a new size at every open.
//! The size that was granted is `Output::buffer_frames`; `Output::connections`
//! names the JACK ports it was connected to.
//! `NIRUMASTERLAB_LIBJACK=/path/to/libjack.so.0` puts that library first in
//! the JACK list. `NIRUMASTERLAB_JACK_AUTOCONNECT=0` leaves the JACK ports
//! unconnected (for routing by hand in qpwgraph or Carla).
//!
//! # Capture (audio input)
//!
//! `Options::capture` makes the output duplex: the `Source` gets each
//! block's input in `Source::render_duplex` (sources that only implement
//! `render` ignore it). `CaptureMode` picks stereo, a mono sum, or the
//! left or right channel on both sides. Without `capture` nothing is
//! opened for input and the backends behave exactly as before.
//!
//! * **JACK**: two input ports (`in_l`, `in_r`) in the same client,
//!   connected to the capture ports that start with `Capture::device` (a
//!   prefix from `list_capture_devices`, e.g. "system:"), else to the
//!   first physical capture ports; a mono device feeds both. They are read
//!   in the same process callback: no added latency. Capture is connected
//!   even with `NIRUMASTERLAB_JACK_AUTOCONNECT=0` (the app chose it). A
//!   device that is unplugged leaves the ports unconnected (the input is
//!   silence); `Output::reconnect_capture` connects it again.
//! * **ALSA**: the capture PCM (`Capture::device` when it is an ALSA name,
//!   else `NIRUIO_ALSA_CAPTURE_DEVICE`, else "default") is read on its own
//!   thread into a lock-free ring; the writer thread takes one period from
//!   it per block. It starts once a little is queued (two periods and 10
//!   ms), starts again after an underrun (that block is padded with
//!   silence) and drops back when the capture clock runs ahead. A capture
//!   device that fails or is missing never stops the output: the input is
//!   silence and the thread tries to open it again every second.
//! * **Null**: silence, or with `NIRUIO_TEST_INPUT=sine` a quiet test tone
//!   (220 Hz left, 330 Hz right, -20 dBFS) for trying an app without
//!   devices.
//!   With `NIRUIO_NULL_LOOPBACK=DELAY[,GAIN_DB[,NOISE_DB]][,flip][,left]`
//!   the input is the output played DELAY frames earlier (a software
//!   loopback cable; at least one block): left to left and right to right,
//!   GAIN_DB louder (default 0), with white noise at NOISE_DB (default
//!   none); `flip` inverts the polarity, `left` loops only the left
//!   channel (one cable). Loopback tests use it; it is off by default.
//!
//! `Output::capture_alive`, `capture_name`, `capture_peak` (an input
//! meter) and `capture_activity` (a counter for an activity light) report
//! on it. The input reaching the source is never NaN or infinite.
//!
//! # Real-time contract
//!
//! The `Source` is owned by the real-time side (the JACK process thread, the
//! ALSA writer thread or the null thread). It is never called with more than
//! [`MAX_BLOCK`] frames; larger host buffers are rendered in chunks. When the
//! `Output` is dropped, the real-time side is stopped first and the `Source`
//! is then dropped on the thread that drops the `Output`.
//!
//! Loaded libraries are never `dlclose`d: libjack and libasound may leave
//! threads or atexit handlers behind, and unloading them under those is
//! undefined behaviour. They are shared libraries the process would load
//! again anyway, so keeping them mapped costs nothing.

use std::cell::UnsafeCell;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Multi-channel duplex streams for a DAW (`niruio::multi`); a child of
/// this module to share the JACK and ALSA loading.
#[path = "multi.rs"]
pub mod multi;

/// The largest block a `Source` is ever asked to render.
pub const MAX_BLOCK: usize = 4096;

/// How long opening a JACK client or an ALSA device may take before the
/// backend is given up as not answering.
const OPEN_TIMEOUT: Duration = Duration::from_secs(3);

/// Wanted ALSA latency in microseconds (the task asks for 40 to 60 ms).
const ALSA_LATENCY_US: c_uint = 50_000;

/// Fills one block of stereo output. Runs on the real-time thread:
/// implementations must not allocate, lock (except try_lock) or do I/O.
pub trait Source: Send + 'static {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]);
    /// Like `render`, with the captured input of the same block (already
    /// in the `CaptureMode` of the options: for a mono pick both sides are
    /// the same signal). Every backend calls this; without capture, or
    /// while the capture device is gone, `input` is silence. The default
    /// ignores the input and calls `render`.
    fn render_duplex(&mut self, input: (&[f32], &[f32]), l: &mut [f32], r: &mut [f32]) {
        let _ = input;
        self.render(l, r);
    }
}

/// Which capture channels become the input `Source::render_duplex` sees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureMode {
    /// Left and right as they come.
    #[default]
    Stereo,
    /// Left and right summed (half each), on both sides.
    Mono,
    /// The left (first) channel on both sides: a microphone on input 1.
    Left,
    /// The right (second) channel on both sides.
    Right,
}

impl CaptureMode {
    /// "stereo", "mono", "left" or "right" (any case).
    pub fn parse(s: &str) -> Option<CaptureMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stereo" => Some(CaptureMode::Stereo),
            "mono" => Some(CaptureMode::Mono),
            "left" | "l" => Some(CaptureMode::Left),
            "right" | "r" => Some(CaptureMode::Right),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CaptureMode::Stereo => "stereo",
            CaptureMode::Mono => "mono",
            CaptureMode::Left => "left",
            CaptureMode::Right => "right",
        }
    }
}

/// Audio input for a duplex `Output` (`Options::capture`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    /// JACK: a capture port name prefix ("system:", "Built-in Audio:"),
    /// else the first physical capture ports. ALSA: a capture PCM
    /// ("default", "plughw:1,0"), else `NIRUIO_ALSA_CAPTURE_DEVICE`, else
    /// "default". An id from `list_capture_devices` fits either.
    pub device: Option<String>,
    pub mode: CaptureMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Auto,
    Jack,
    Alsa,
    Null,
}

impl Backend {
    /// Parses `auto`, `jack`, `alsa` or `null` (any case).
    pub fn parse(s: &str) -> Option<Backend> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Backend::Auto),
            "jack" => Some(Backend::Jack),
            "alsa" => Some(Backend::Alsa),
            "null" | "none" => Some(Backend::Null),
            _ => None,
        }
    }

    /// The backend from `NIRUMASTERLAB_AUDIO`, if it is set to a known word.
    pub fn from_env() -> Option<Backend> {
        std::env::var("NIRUMASTERLAB_AUDIO")
            .ok()
            .and_then(|v| Backend::parse(&v))
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub backend: Backend,
    /// Wanted rate for ALSA and Null, 0 = 48000. JACK uses the server rate.
    pub rate: u32,
    /// The JACK client name (empty = "NIRUMASTERLAB").
    pub client_name: String,
    /// Wanted buffer (period) size in frames; `None` keeps the backend's
    /// own choice (the JACK graph's quantum, about 50 ms for ALSA).
    pub buffer_frames: Option<u32>,
    /// The output device: an ALSA PCM name ("default", "plughw:1,0") for
    /// ALSA, or a JACK port name prefix ("system:") for JACK. `None`: the
    /// default device, or the first physical JACK playback ports.
    pub device: Option<String>,
    /// Also capture audio (a duplex stream); `None` opens playback only.
    pub capture: Option<Capture>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            backend: Backend::Auto,
            rate: 0,
            client_name: "NIRUMASTERLAB".to_string(),
            buffer_frames: None,
            device: None,
            capture: None,
        }
    }
}

impl Options {
    /// Safe low-latency defaults for a played instrument: Auto (JACK through
    /// PipeWire first), 48 kHz for ALSA, 256-frame periods (5.3 ms; ALSA
    /// gets three of them).
    pub fn instrument(client_name: &str) -> Options {
        Options {
            backend: Backend::Auto,
            rate: 48_000,
            client_name: client_name.to_string(),
            buffer_frames: Some(256),
            device: None,
            capture: None,
        }
    }
}

/// One output device an app can offer in a picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// `Jack` or `Alsa`.
    pub backend: Backend,
    /// What goes into `Options::device`.
    pub id: String,
    /// A readable name for the picker.
    pub name: String,
}

/// Counters shared between the real-time side and the `Output`.
struct Stats {
    alive: AtomicBool,
    xruns: AtomicU64,
    latency: AtomicU32,
    rate: AtomicU32,
    /// The block (period) size the backend runs with.
    period: AtomicU32,
    /// The source panicked once; it is not called again (output is silent).
    poisoned: AtomicBool,
    /// Capture: the device delivers (ALSA open and reading, JACK inputs
    /// connected, the null test signal).
    cap_alive: AtomicBool,
    /// Capture: the input peak since the app last read it (f32 bits).
    cap_peak: AtomicU32,
    /// Capture: blocks with a signal above -60 dBFS (an activity counter).
    cap_active: AtomicU64,
    /// Capture: ALSA underruns and drift corrections.
    cap_xruns: AtomicU64,
    /// JACK: process callbacks that took longer than their period (our
    /// own overruns; PipeWire's libjack does not report them through the
    /// xrun callback).
    late: AtomicU64,
}

impl Stats {
    fn new(rate: u32, latency: u32) -> Arc<Stats> {
        Arc::new(Stats {
            alive: AtomicBool::new(true),
            xruns: AtomicU64::new(0),
            latency: AtomicU32::new(latency),
            rate: AtomicU32::new(rate),
            period: AtomicU32::new(latency),
            poisoned: AtomicBool::new(false),
            cap_alive: AtomicBool::new(false),
            cap_peak: AtomicU32::new(0),
            cap_active: AtomicU64::new(0),
            cap_xruns: AtomicU64::new(0),
            late: AtomicU64::new(0),
        })
    }
}

/// Silence for sources without capture.
static ZEROS: [f32; MAX_BLOCK] = [0.0; MAX_BLOCK];

/// The capture side of a real-time thread: the mode and two buffers of
/// `MAX_BLOCK` frames, allocated at open.
struct Duplex {
    mode: CaptureMode,
    l: Box<[f32]>,
    r: Box<[f32]>,
}

impl Duplex {
    fn new(mode: CaptureMode) -> Duplex {
        Duplex {
            mode,
            l: vec![0.0; MAX_BLOCK].into_boxed_slice(),
            r: vec![0.0; MAX_BLOCK].into_boxed_slice(),
        }
    }

    /// The raw input `a`, `b` (at most `MAX_BLOCK` frames) in the mode,
    /// metered into `stats`.
    fn prepare(&mut self, a: &[f32], b: &[f32], stats: &Stats) -> (&[f32], &[f32]) {
        let n = a.len().min(b.len()).min(MAX_BLOCK);
        let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
        match self.mode {
            CaptureMode::Stereo => {
                l.copy_from_slice(&a[..n]);
                r.copy_from_slice(&b[..n]);
            }
            CaptureMode::Mono => {
                for i in 0..n {
                    let m = 0.5 * (a[i] + b[i]);
                    l[i] = m;
                    r[i] = m;
                }
            }
            CaptureMode::Left => {
                l.copy_from_slice(&a[..n]);
                r.copy_from_slice(&a[..n]);
            }
            CaptureMode::Right => {
                l.copy_from_slice(&b[..n]);
                r.copy_from_slice(&b[..n]);
            }
        }
        let mut peak = 0.0f32;
        for (x, y) in l.iter_mut().zip(r.iter_mut()) {
            // Never hand on NaN or infinity from a broken driver.
            if !x.is_finite() {
                *x = 0.0;
            }
            if !y.is_finite() {
                *y = 0.0;
            }
            peak = peak.max(x.abs()).max(y.abs());
        }
        // Positive floats order like their bits.
        stats.cap_peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        if peak > 0.001 {
            stats.cap_active.fetch_add(1, Ordering::Relaxed);
        }
        (&self.l[..n], &self.r[..n])
    }
}

/// Calls the source in chunks of at most `MAX_BLOCK` frames, with the
/// captured input `input` (same length as the output) when there is a
/// capture side `dup`, else with silence. A panic in the source is caught
/// (unwinding out of an `extern "C"` callback would abort the process);
/// the block is then silenced and the source is not called again.
/// `catch_unwind` allocates nothing unless a panic happens.
fn render_chunked(
    source: &mut dyn Source,
    stats: &Stats,
    input: Option<(&[f32], &[f32])>,
    mut dup: Option<&mut Duplex>,
    l: &mut [f32],
    r: &mut [f32],
) {
    let n = l.len().min(r.len());
    if stats.poisoned.load(Ordering::Relaxed) {
        l.fill(0.0);
        r.fill(0.0);
        return;
    }
    let mut at = 0;
    while at < n {
        let end = (at + MAX_BLOCK).min(n);
        let len = end - at;
        let (bl, br) = (&mut l[at..end], &mut r[at..end]);
        let ok = match (input, dup.as_deref_mut()) {
            (Some((a, b)), Some(d)) if a.len() >= end && b.len() >= end => {
                let inp = d.prepare(&a[at..end], &b[at..end], stats);
                catch_unwind(AssertUnwindSafe(|| source.render_duplex(inp, bl, br))).is_ok()
            }
            _ => catch_unwind(AssertUnwindSafe(|| {
                source.render_duplex((&ZEROS[..len], &ZEROS[..len]), bl, br)
            }))
            .is_ok(),
        };
        if !ok {
            stats.poisoned.store(true, Ordering::Relaxed);
            l.fill(0.0);
            r.fill(0.0);
            return;
        }
        at = end;
    }
}

type BoxedSource = Box<dyn Source>;
/// An error plus the source handed back, so the next backend can use it.
type Failed = (String, BoxedSource);

// ---------------------------------------------------------------------------
// dlopen helpers

/// A library handle from `dlopen`. Never closed (see the module docs).
#[derive(Clone, Copy)]
pub(crate) struct Lib(*mut c_void);

fn dl_error() -> String {
    // SAFETY: dlerror returns a thread-local C string or null.
    unsafe {
        let e = libc::dlerror();
        if e.is_null() {
            "unknown dlopen error".to_string()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

impl Lib {
    pub(crate) fn open(name: &str) -> Result<Lib, String> {
        let c = CString::new(name).map_err(|_| format!("bad library name {name:?}"))?;
        // SAFETY: plain dlopen with a valid C string. RTLD_LOCAL keeps two
        // different libjack builds (PipeWire and JACK2) from clashing.
        let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if h.is_null() {
            Err(dl_error())
        } else {
            Ok(Lib(h))
        }
    }

    /// True if a library with this name is already loaded in the process.
    fn is_loaded(name: &str) -> bool {
        let Ok(c) = CString::new(name) else {
            return false;
        };
        // SAFETY: RTLD_NOLOAD only queries; the extra reference is harmless.
        let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD) };
        !h.is_null()
    }

    /// Looks up a function. `T` must be the matching `extern "C"` fn type.
    pub(crate) unsafe fn sym<T: Copy>(self, name: &CStr) -> Option<T> {
        assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*mut c_void>());
        let p = libc::dlsym(self.0, name.as_ptr());
        if p.is_null() {
            None
        } else {
            Some(std::mem::transmute_copy::<*mut c_void, T>(&p))
        }
    }

    pub(crate) unsafe fn need<T: Copy>(self, name: &CStr, lib: &str) -> Result<T, String> {
        self.sym(name)
            .ok_or_else(|| format!("{lib}: symbol {} missing", name.to_string_lossy()))
    }
}

// ---------------------------------------------------------------------------
// JACK

type JackClient = c_void;
type JackPort = c_void;
type ProcessCb = extern "C" fn(u32, *mut c_void) -> c_int;
type ShutdownCb = extern "C" fn(*mut c_void);
type XrunCb = extern "C" fn(*mut c_void) -> c_int;
type MsgCb = extern "C" fn(*const c_char);

const JACK_NO_START_SERVER: c_int = 0x01;
const JACK_PORT_IS_INPUT: c_ulong = 0x1;
const JACK_PORT_IS_OUTPUT: c_ulong = 0x2;
const JACK_PORT_IS_PHYSICAL: c_ulong = 0x4;
const JACK_PLAYBACK_LATENCY: c_int = 1;
const JACK_SERVER_FAILED: c_int = 0x10;
const JACK_DEFAULT_AUDIO_TYPE: &CStr = c"32 bit float mono audio";

#[repr(C)]
#[derive(Default)]
struct JackLatencyRange {
    min: u32,
    max: u32,
}

/// The libjack functions this module uses.
#[derive(Clone, Copy)]
struct JackApi {
    client_open: unsafe extern "C" fn(*const c_char, c_int, *mut c_int, ...) -> *mut JackClient,
    client_close: unsafe extern "C" fn(*mut JackClient) -> c_int,
    get_sample_rate: unsafe extern "C" fn(*mut JackClient) -> u32,
    get_buffer_size: unsafe extern "C" fn(*mut JackClient) -> u32,
    port_register: unsafe extern "C" fn(
        *mut JackClient,
        *const c_char,
        *const c_char,
        c_ulong,
        c_ulong,
    ) -> *mut JackPort,
    port_get_buffer: unsafe extern "C" fn(*mut JackPort, u32) -> *mut c_void,
    port_name: unsafe extern "C" fn(*mut JackPort) -> *const c_char,
    set_process_callback: unsafe extern "C" fn(*mut JackClient, ProcessCb, *mut c_void) -> c_int,
    on_shutdown: unsafe extern "C" fn(*mut JackClient, ShutdownCb, *mut c_void),
    set_buffer_size_callback:
        unsafe extern "C" fn(*mut JackClient, ProcessCb, *mut c_void) -> c_int,
    set_sample_rate_callback:
        Option<unsafe extern "C" fn(*mut JackClient, ProcessCb, *mut c_void) -> c_int>,
    set_xrun_callback: Option<unsafe extern "C" fn(*mut JackClient, XrunCb, *mut c_void) -> c_int>,
    activate: unsafe extern "C" fn(*mut JackClient) -> c_int,
    deactivate: unsafe extern "C" fn(*mut JackClient) -> c_int,
    get_ports: unsafe extern "C" fn(
        *mut JackClient,
        *const c_char,
        *const c_char,
        c_ulong,
    ) -> *mut *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    connect: unsafe extern "C" fn(*mut JackClient, *const c_char, *const c_char) -> c_int,
    port_get_latency_range:
        Option<unsafe extern "C" fn(*mut JackPort, c_int, *mut JackLatencyRange)>,
    port_connected: Option<unsafe extern "C" fn(*const JackPort) -> c_int>,
    /// 1.16.1: `jack_set_buffer_size` (a live block size change).
    set_buffer_size: Option<unsafe extern "C" fn(*mut JackClient, u32) -> c_int>,
    /// True when this libjack is PipeWire's.
    pipewire: bool,
    path: &'static str,
}

extern "C" fn jack_quiet(_msg: *const c_char) {}

/// 1.16.1: a live block size change for an open JACK client. Under
/// PipeWire's JACK, `jack_set_buffer_size` sets the client's own
/// `node.force-quantum`: the graph runs at it from the next cycle (tested:
/// 512 -> 256 -> 128 at once, no reopen), unless PipeWire's settings force
/// a quantum (`clock.force-quantum`, which studio mode sets: that wins;
/// ask studio mode then). The request ends with the client. A real JACK2
/// server is left alone (it would change every client's buffer): Ok(false).
fn set_jack_buffer(api: &JackApi, client: *mut JackClient, frames: u32) -> Result<bool, String> {
    if !api.pipewire {
        return Ok(false);
    }
    let Some(f) = api.set_buffer_size else {
        return Ok(false);
    };
    if !frames.is_power_of_two() || !(16..=8192).contains(&frames) {
        return Err(format!("not a buffer size: {frames}"));
    }
    // SAFETY: an open client; jack_set_buffer_size may be called from any
    // non-real-time thread.
    let rc = unsafe { f(client, frames) };
    if rc == 0 {
        Ok(true)
    } else {
        Err(format!("PipeWire refused buffer {frames} ({rc})"))
    }
}

impl JackApi {
    fn load(path: &'static str, known_pipewire: bool) -> Result<JackApi, String> {
        let lib = Lib::open(path)?;
        let n = path;
        // SAFETY: each symbol is looked up with the type of its prototype in
        // <jack/jack.h> (JACK 1, JACK2 and PipeWire share the ABI).
        unsafe {
            // Keep libjack quiet: without a server JACK2 prints several lines
            // per failed open. Errors are reported through our Err values.
            if let Some(f) = lib.sym::<unsafe extern "C" fn(MsgCb)>(c"jack_set_error_function") {
                f(jack_quiet);
            }
            if let Some(f) = lib.sym::<unsafe extern "C" fn(MsgCb)>(c"jack_set_info_function") {
                f(jack_quiet);
            }
            Ok(JackApi {
                client_open: lib.need(c"jack_client_open", n)?,
                client_close: lib.need(c"jack_client_close", n)?,
                get_sample_rate: lib.need(c"jack_get_sample_rate", n)?,
                get_buffer_size: lib.need(c"jack_get_buffer_size", n)?,
                port_register: lib.need(c"jack_port_register", n)?,
                port_get_buffer: lib.need(c"jack_port_get_buffer", n)?,
                port_name: lib.need(c"jack_port_name", n)?,
                set_process_callback: lib.need(c"jack_set_process_callback", n)?,
                on_shutdown: lib.need(c"jack_on_shutdown", n)?,
                set_buffer_size_callback: lib.need(c"jack_set_buffer_size_callback", n)?,
                set_sample_rate_callback: lib.sym(c"jack_set_sample_rate_callback"),
                set_xrun_callback: lib.sym(c"jack_set_xrun_callback"),
                activate: lib.need(c"jack_activate", n)?,
                deactivate: lib.need(c"jack_deactivate", n)?,
                get_ports: lib.need(c"jack_get_ports", n)?,
                free: lib.need(c"jack_free", n)?,
                connect: lib.need(c"jack_connect", n)?,
                port_get_latency_range: lib.sym(c"jack_port_get_latency_range"),
                port_connected: lib.sym(c"jack_port_connected"),
                set_buffer_size: lib.sym(c"jack_set_buffer_size"),
                // PipeWire's libjack links libpipewire-0.3, JACK2's does not.
                pipewire: known_pipewire || Lib::is_loaded("libpipewire-0.3.so.0"),
                path,
            })
        }
    }
}

/// Private PipeWire libjack locations, most specific first.
fn pipewire_jack_paths() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    if cfg!(target_arch = "x86_64") {
        v.push("/usr/lib/x86_64-linux-gnu/pipewire-0.3/jack/libjack.so.0");
    }
    if cfg!(target_arch = "aarch64") {
        v.push("/usr/lib/aarch64-linux-gnu/pipewire-0.3/jack/libjack.so.0");
    }
    if cfg!(target_arch = "x86") {
        v.push("/usr/lib/i386-linux-gnu/pipewire-0.3/jack/libjack.so.0");
    }
    if cfg!(target_arch = "arm") {
        v.push("/usr/lib/arm-linux-gnueabihf/pipewire-0.3/jack/libjack.so.0");
    }
    if cfg!(target_arch = "riscv64") {
        v.push("/usr/lib/riscv64-linux-gnu/pipewire-0.3/jack/libjack.so.0");
    }
    v.push("/usr/lib/pipewire-0.3/jack/libjack.so.0");
    if cfg!(target_pointer_width = "64") {
        v.push("/usr/lib64/pipewire-0.3/jack/libjack.so.0");
    }
    v.push("/usr/local/lib/pipewire-0.3/jack/libjack.so.0");
    v
}

/// The JACK libraries to try, in order: (path or soname, known PipeWire).
fn jack_candidates() -> Vec<(&'static str, bool)> {
    let mut v = Vec::new();
    // Read once and kept for the life of the process, like the library.
    static ENV_LIBJACK: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    let env = ENV_LIBJACK.get_or_init(|| {
        std::env::var("NIRUMASTERLAB_LIBJACK")
            .ok()
            .filter(|p| !p.is_empty())
            .map(|p| &*Box::leak(p.into_boxed_str()))
    });
    if let Some(p) = env {
        v.push((*p, false));
    }
    for p in pipewire_jack_paths() {
        if std::path::Path::new(p).exists() {
            v.push((p, true));
        }
    }
    v.push(("libjack.so.0", false));
    v
}

/// State the JACK callbacks see through their `arg` pointer.
struct JackShared {
    source: UnsafeCell<Box<dyn Source>>,
    stats: Arc<Stats>,
    port_l: *mut JackPort,
    port_r: *mut JackPort,
    port_get_buffer: unsafe extern "C" fn(*mut JackPort, u32) -> *mut c_void,
    buffer: AtomicU32,
    /// The playback ports connected at open (not touched by callbacks).
    connected: std::sync::Mutex<Vec<String>>,
    /// Capture: the input ports (null without capture) and the capture
    /// side the process thread uses.
    in_l: *mut JackPort,
    in_r: *mut JackPort,
    dup: UnsafeCell<Option<Duplex>>,
    /// The capture ports connected to in_l and in_r (not touched by
    /// callbacks).
    connected_in: std::sync::Mutex<Vec<String>>,
}

extern "C" fn jack_process(nframes: u32, arg: *mut c_void) -> c_int {
    // SAFETY: arg is the JackShared that outlives the active client; only
    // this (single) process thread touches `source` while active.
    unsafe {
        let sh = &*(arg as *const JackShared);
        let n = nframes as usize;
        let pl = (sh.port_get_buffer)(sh.port_l, nframes) as *mut f32;
        let pr = (sh.port_get_buffer)(sh.port_r, nframes) as *mut f32;
        if pl.is_null() || pr.is_null() || n == 0 {
            return 0;
        }
        let l = std::slice::from_raw_parts_mut(pl, n);
        let r = std::slice::from_raw_parts_mut(pr, n);
        let t0 = mono_ns();
        let src: &mut Box<dyn Source> = &mut *sh.source.get();
        let dup: &mut Option<Duplex> = &mut *sh.dup.get();
        // Our input ports read other clients' (or the mixdown) buffers,
        // never our own output ports': the slices do not overlap.
        let input = if sh.in_l.is_null() || sh.in_r.is_null() {
            None
        } else {
            let il = (sh.port_get_buffer)(sh.in_l, nframes) as *const f32;
            let ir = (sh.port_get_buffer)(sh.in_r, nframes) as *const f32;
            if il.is_null() || ir.is_null() {
                None
            } else {
                Some((
                    std::slice::from_raw_parts(il, n),
                    std::slice::from_raw_parts(ir, n),
                ))
            }
        };
        match input {
            Some(inp) => render_chunked(&mut **src, &sh.stats, Some(inp), dup.as_mut(), l, r),
            None => render_chunked(&mut **src, &sh.stats, None, None, l, r),
        }
        // Longer than the period: the graph waited for us (an xrun the
        // server counts against this client).
        let rate = sh.stats.rate.load(Ordering::Relaxed).max(1) as u64;
        if mono_ns().saturating_sub(t0) > nframes as u64 * 1_000_000_000 / rate {
            sh.stats.late.fetch_add(1, Ordering::Relaxed);
        }
    }
    0
}

/// CLOCK_MONOTONIC in nanoseconds (real-time safe: a vDSO call).
fn mono_ns() -> u64 {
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

extern "C" fn jack_shutdown(arg: *mut c_void) {
    // SAFETY: see jack_process.
    let sh = unsafe { &*(arg as *const JackShared) };
    sh.stats.alive.store(false, Ordering::Release);
}

extern "C" fn jack_buffer_size(nframes: u32, arg: *mut c_void) -> c_int {
    // SAFETY: see jack_process.
    let sh = unsafe { &*(arg as *const JackShared) };
    sh.buffer.store(nframes, Ordering::Relaxed);
    sh.stats.latency.store(nframes, Ordering::Relaxed);
    sh.stats.period.store(nframes, Ordering::Relaxed);
    0
}

extern "C" fn jack_sample_rate(rate: u32, arg: *mut c_void) -> c_int {
    // SAFETY: see jack_process.
    let sh = unsafe { &*(arg as *const JackShared) };
    sh.stats.rate.store(rate, Ordering::Relaxed);
    0
}

extern "C" fn jack_xrun(arg: *mut c_void) -> c_int {
    // SAFETY: see jack_process.
    let sh = unsafe { &*(arg as *const JackShared) };
    sh.stats.xruns.fetch_add(1, Ordering::Relaxed);
    0
}

struct JackOut {
    api: JackApi,
    client: *mut JackClient,
    shared: *mut JackShared,
}

// SAFETY: the JACK client API may be used from any non-real-time thread,
// and `shared` is only freed in Drop after the client is closed.
unsafe impl Send for JackOut {}

impl JackOut {
    fn latency(&self) -> u32 {
        // SAFETY: client and shared live until Drop.
        unsafe {
            let sh = &*self.shared;
            let buf = sh.buffer.load(Ordering::Relaxed);
            if let Some(f) = self.api.port_get_latency_range {
                if sh.stats.alive.load(Ordering::Acquire) {
                    let mut range = JackLatencyRange::default();
                    f(sh.port_l, JACK_PLAYBACK_LATENCY, &mut range);
                    // The downstream latency plus our own buffer.
                    if range.max > 0 {
                        return range.max + buf;
                    }
                }
            }
            buf
        }
    }
}

impl Drop for JackOut {
    fn drop(&mut self) {
        // SAFETY: deactivate returns after the process callback has stopped
        // for good; close then frees the client. Only after that is the
        // shared state (and with it the Source) dropped, here.
        unsafe {
            // After a server shutdown the client is a zombie: only close.
            let sh = &*self.shared;
            if sh.stats.alive.load(Ordering::Acquire) {
                (self.api.deactivate)(self.client);
            }
            (self.api.client_close)(self.client);
            drop(Box::from_raw(self.shared));
        }
    }
}

/// Raw pointer that may cross threads (only used to hand a JACK client
/// back from the opener thread).
struct SendPtr(*mut c_void);
// SAFETY: see above; the pointer is used by one thread at a time.
unsafe impl Send for SendPtr {}

/// Opens a client on a helper thread so a stuck server cannot hang us. If
/// the timeout passes, the helper closes the client when it gets one.
fn jack_open_client(api: JackApi, name: &CString) -> Result<*mut JackClient, String> {
    let (tx, rx) = mpsc::channel::<(SendPtr, c_int)>();
    let name = name.clone();
    std::thread::Builder::new()
        .name("nirumasterlab-jack-open".into())
        .spawn(move || {
            let mut status: c_int = 0;
            // SAFETY: valid name and status pointer; the varargs are unused
            // because no JackServerName/JackSessionID option is passed.
            let c = unsafe { (api.client_open)(name.as_ptr(), JACK_NO_START_SERVER, &mut status) };
            if let Err(mpsc::SendError((p, _))) = tx.send((SendPtr(c), status)) {
                if !p.0.is_null() {
                    // SAFETY: the waiter gave up; nobody else has this client.
                    unsafe { (api.client_close)(p.0) };
                }
            }
        })
        .map_err(|e| format!("JACK: cannot start thread: {e}"))?;
    match rx.recv_timeout(OPEN_TIMEOUT) {
        Ok((p, _)) if !p.0.is_null() => Ok(p.0),
        Ok((_, status)) if status & JACK_SERVER_FAILED != 0 => {
            Err(format!("JACK ({}): no server running", api.path))
        }
        Ok((_, status)) => Err(format!(
            "JACK ({}): client open failed (status 0x{status:x})",
            api.path
        )),
        Err(_) => Err(format!("JACK ({}): server did not answer", api.path)),
    }
}

fn jack_client_name(want: &str) -> CString {
    let mut s: String = want.chars().filter(|&c| c != '\0').collect();
    if s.trim().is_empty() {
        s = "NIRUMASTERLAB".to_string();
    }
    // jack_client_name_size() is 64 bytes with the NUL in JACK and PipeWire.
    while s.len() > 63 {
        s.pop();
    }
    CString::new(s).unwrap_or_else(|_| c"NIRUMASTERLAB".to_owned())
}

fn open_jack_with(
    api: JackApi,
    opts: &Options,
    source: Box<dyn Source>,
) -> Result<(JackOut, Arc<Stats>), Failed> {
    let name = jack_client_name(&opts.client_name);
    if api.pipewire {
        request_pipewire_latency(opts);
    }
    let client = match jack_open_client(api, &name) {
        Ok(c) => c,
        Err(e) => return Err((e, source)),
    };
    // SAFETY: client is a valid open client; everything below follows the
    // JACK API order: register ports, set callbacks, activate, connect.
    unsafe {
        let fail = |msg: String, source: Box<dyn Source>| {
            (api.client_close)(client);
            Err((format!("JACK ({}): {msg}", api.path), source))
        };
        let port_l = (api.port_register)(
            client,
            c"out_l".as_ptr(),
            JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
            JACK_PORT_IS_OUTPUT,
            0,
        );
        let port_r = (api.port_register)(
            client,
            c"out_r".as_ptr(),
            JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
            JACK_PORT_IS_OUTPUT,
            0,
        );
        if port_l.is_null() || port_r.is_null() {
            return fail("cannot register ports".into(), source);
        }
        // Capture: two input ports in the same client (zero added latency).
        let (in_l, in_r) = if opts.capture.is_some() {
            let a = (api.port_register)(
                client,
                c"in_l".as_ptr(),
                JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                JACK_PORT_IS_INPUT,
                0,
            );
            let b = (api.port_register)(
                client,
                c"in_r".as_ptr(),
                JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                JACK_PORT_IS_INPUT,
                0,
            );
            if a.is_null() || b.is_null() {
                return fail("cannot register input ports".into(), source);
            }
            (a, b)
        } else {
            (std::ptr::null_mut(), std::ptr::null_mut())
        };
        let rate = (api.get_sample_rate)(client);
        let buffer = (api.get_buffer_size)(client);
        let stats = Stats::new(rate, buffer);
        let shared = Box::into_raw(Box::new(JackShared {
            source: UnsafeCell::new(source),
            stats: stats.clone(),
            port_l,
            port_r,
            port_get_buffer: api.port_get_buffer,
            buffer: AtomicU32::new(buffer),
            connected: std::sync::Mutex::new(Vec::new()),
            in_l,
            in_r,
            dup: UnsafeCell::new(opts.capture.as_ref().map(|c| Duplex::new(c.mode))),
            connected_in: std::sync::Mutex::new(Vec::new()),
        }));
        let arg = shared as *mut c_void;
        let take_back = |shared: *mut JackShared| Box::from_raw(shared).source.into_inner();
        if (api.set_process_callback)(client, jack_process, arg) != 0 {
            return fail("cannot set process callback".into(), take_back(shared));
        }
        (api.on_shutdown)(client, jack_shutdown, arg);
        (api.set_buffer_size_callback)(client, jack_buffer_size, arg);
        if let Some(f) = api.set_sample_rate_callback {
            f(client, jack_sample_rate, arg);
        }
        if let Some(f) = api.set_xrun_callback {
            f(client, jack_xrun, arg);
        }
        if (api.activate)(client) != 0 {
            return fail("cannot activate client".into(), take_back(shared));
        }
        let out = JackOut {
            api,
            client,
            shared,
        };
        let autoconnect = std::env::var("NIRUMASTERLAB_JACK_AUTOCONNECT")
            .map(|v| v != "0")
            .unwrap_or(true);
        if autoconnect {
            let done = jack_connect_playback(&api, client, port_l, port_r, opts.device.as_deref());
            *(*shared)
                .connected
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = done;
        }
        if let Some(cap) = &opts.capture {
            // Capture is connected even without autoconnect: the app chose
            // its input explicitly.
            let done = jack_connect_capture(&api, client, in_l, in_r, cap.device.as_deref());
            *(*shared)
                .connected_in
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = done;
        }
        Ok((out, stats))
    }
}

/// Asks PipeWire's JACK for `opts.buffer_frames` through
/// `PIPEWIRE_LATENCY` ("frames/rate"), read when the client opens. A value
/// the user set in the environment wins.
fn request_pipewire_latency(opts: &Options) {
    request_pipewire_rate(opts);
    let Some(frames) = opts.buffer_frames else {
        return;
    };
    // Whether the user set it before we ever did (then it wins).
    static USER_SET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *USER_SET.get_or_init(|| std::env::var_os("PIPEWIRE_LATENCY").is_some()) {
        return;
    }
    let frames = frames.clamp(16, 8192);
    // The rate in the fraction only scales the request; PipeWire converts
    // it to the graph rate.
    std::env::set_var("PIPEWIRE_LATENCY", format!("{frames}/{}", want_rate(opts)));
}

/// Asks PipeWire's JACK to run the graph at `opts.rate` (`PIPEWIRE_RATE`,
/// the client's `node.rate` "1/rate"): PipeWire switches the device to it
/// when no other stream holds another rate (an allowed rate in
/// `clock.allowed-rates`). A player that keeps a 44.1 kHz file running
/// keeps the graph at 44.1 kHz: the app then reads the rate it got from
/// the client (`rate()`). A value the user set in the environment wins.
fn request_pipewire_rate(opts: &Options) {
    if opts.rate == 0 {
        return;
    }
    static USER_SET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *USER_SET.get_or_init(|| std::env::var_os("PIPEWIRE_RATE").is_some()) {
        return;
    }
    std::env::set_var("PIPEWIRE_RATE", pipewire_rate_words(want_rate(opts)));
}

/// `PIPEWIRE_RATE`'s value for a rate: "1/48000".
pub fn pipewire_rate_words(rate: u32) -> String {
    format!("1/{rate}")
}

/// The playback port names of a JACK client list (`jack_get_ports`), freed.
unsafe fn jack_port_list(api: &JackApi, client: *mut JackClient, flags: c_ulong) -> Vec<String> {
    let list = (api.get_ports)(
        client,
        std::ptr::null(),
        JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
        flags,
    );
    let mut v = Vec::new();
    if list.is_null() {
        return v;
    }
    let mut i = 0;
    loop {
        let p = *list.add(i);
        if p.is_null() {
            break;
        }
        v.push(CStr::from_ptr(p).to_string_lossy().into_owned());
        i += 1;
    }
    (api.free)(list as *mut c_void);
    v
}

/// The ports to play into: those starting with `device` when it is given
/// and matches any playback port, else the physical playback ports. The
/// same rule picks capture ports (`jack_connect_capture`).
fn pick_playback(all: &[String], physical: &[String], device: Option<&str>) -> Vec<String> {
    if let Some(prefix) = device.filter(|d| !d.is_empty()) {
        let hit: Vec<String> = all
            .iter()
            .filter(|p| p.starts_with(prefix))
            .cloned()
            .collect();
        if !hit.is_empty() {
            return hit;
        }
    }
    physical.to_vec()
}

/// Connects out_l and out_r to the first two playback ports of the chosen
/// device (or the first two physical playback ports; a mono device gets
/// both). Failing to connect is not an error: the user can route by hand.
/// Returns the ports that were connected.
unsafe fn jack_connect_playback(
    api: &JackApi,
    client: *mut JackClient,
    port_l: *mut JackPort,
    port_r: *mut JackPort,
    device: Option<&str>,
) -> Vec<String> {
    let physical = jack_port_list(api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_INPUT);
    let all = if device.is_some() {
        jack_port_list(api, client, JACK_PORT_IS_INPUT)
    } else {
        Vec::new()
    };
    let ports = pick_playback(&all, &physical, device);
    let mut done = Vec::new();
    let Some(first) = ports.first() else {
        return done;
    };
    let second = ports.get(1).unwrap_or(first);
    for (port, dst) in [(port_l, first), (port_r, second)] {
        let Ok(c) = CString::new(dst.as_str()) else {
            continue;
        };
        let rc = (api.connect)(client, (api.port_name)(port), c.as_ptr());
        // EEXIST: already connected.
        if rc == 0 || rc == libc::EEXIST {
            done.push(dst.clone());
        }
    }
    done
}

/// Connects the capture ports of the chosen device (a port name prefix;
/// else the first physical capture ports) to in_l and in_r. A mono device
/// feeds both. A device prefix that matches nothing connects nothing (the
/// chosen device is gone; `Output::reconnect_capture` tries again).
/// Returns the capture ports that are connected.
unsafe fn jack_connect_capture(
    api: &JackApi,
    client: *mut JackClient,
    in_l: *mut JackPort,
    in_r: *mut JackPort,
    device: Option<&str>,
) -> Vec<String> {
    let device = device.filter(|d| !d.trim().is_empty());
    let ports = match device {
        Some(d) => {
            let all = jack_port_list(api, client, JACK_PORT_IS_OUTPUT);
            pick_playback(&all, &[], Some(d))
        }
        None => jack_port_list(api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_OUTPUT),
    };
    let mut done = Vec::new();
    let Some(first) = ports.first() else {
        return done;
    };
    let second = ports.get(1).unwrap_or(first);
    for (port, src) in [(in_l, first), (in_r, second)] {
        let Ok(c) = CString::new(src.as_str()) else {
            continue;
        };
        let rc = (api.connect)(client, c.as_ptr(), (api.port_name)(port));
        if rc == 0 || rc == libc::EEXIST {
            done.push(src.clone());
        }
    }
    done
}

// ---------------------------------------------------------------------------
// ALSA

type Pcm = c_void;

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_STREAM_CAPTURE: c_int = 1;
const SND_PCM_NONBLOCK: c_int = 1;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;
#[cfg(target_endian = "little")]
const SND_PCM_FORMATS: [(c_int, SampleFmt); 3] = [
    (14, SampleFmt::F32),
    (10, SampleFmt::S32),
    (2, SampleFmt::S16),
];
#[cfg(target_endian = "big")]
const SND_PCM_FORMATS: [(c_int, SampleFmt); 3] = [
    (15, SampleFmt::F32),
    (11, SampleFmt::S32),
    (3, SampleFmt::S16),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SampleFmt {
    F32,
    S32,
    S16,
}

#[derive(Clone, Copy)]
struct AlsaApi {
    open: unsafe extern "C" fn(*mut *mut Pcm, *const c_char, c_int, c_int) -> c_int,
    close: unsafe extern "C" fn(*mut Pcm) -> c_int,
    set_params:
        unsafe extern "C" fn(*mut Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    get_params: unsafe extern "C" fn(*mut Pcm, *mut c_ulong, *mut c_ulong) -> c_int,
    writei: unsafe extern "C" fn(*mut Pcm, *const c_void, c_ulong) -> c_long,
    readi: unsafe extern "C" fn(*mut Pcm, *mut c_void, c_ulong) -> c_long,
    start: unsafe extern "C" fn(*mut Pcm) -> c_int,
    recover: unsafe extern "C" fn(*mut Pcm, c_int, c_int) -> c_int,
    wait: unsafe extern "C" fn(*mut Pcm, c_int) -> c_int,
    drop: unsafe extern "C" fn(*mut Pcm) -> c_int,
    strerror: unsafe extern "C" fn(c_int) -> *const c_char,
}

impl AlsaApi {
    fn load() -> Result<AlsaApi, String> {
        let lib = Lib::open("libasound.so.2")?;
        let n = "libasound.so.2";
        // SAFETY: types match the prototypes in <alsa/pcm.h>.
        unsafe {
            Ok(AlsaApi {
                open: lib.need(c"snd_pcm_open", n)?,
                close: lib.need(c"snd_pcm_close", n)?,
                set_params: lib.need(c"snd_pcm_set_params", n)?,
                get_params: lib.need(c"snd_pcm_get_params", n)?,
                writei: lib.need(c"snd_pcm_writei", n)?,
                readi: lib.need(c"snd_pcm_readi", n)?,
                start: lib.need(c"snd_pcm_start", n)?,
                recover: lib.need(c"snd_pcm_recover", n)?,
                wait: lib.need(c"snd_pcm_wait", n)?,
                drop: lib.need(c"snd_pcm_drop", n)?,
                strerror: lib.need(c"snd_strerror", n)?,
            })
        }
    }

    fn err(&self, e: c_int) -> String {
        // SAFETY: snd_strerror returns a static string.
        unsafe {
            let p = (self.strerror)(e);
            if p.is_null() {
                format!("error {e}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

/// Opened and configured PCM, as the writer thread reports it back.
struct AlsaReady {
    rate: u32,
    buffer: u32,
    period: u32,
}

struct AlsaOut {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Box<dyn Source>>>,
    /// The capture thread, stopped after the writer (Drop order).
    #[allow(dead_code)]
    capture: Option<AlsaCapture>,
}

impl Drop for AlsaOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            // The writer returns the Source so it is dropped here, on a
            // normal thread, after the PCM is closed.
            if let Ok(source) = t.join() {
                drop(source);
            }
        }
    }
}

/// Asks for SCHED_FIFO with a modest priority. Failure (no rtkit/limits
/// permission) is ignored: a normal thread with a 50 ms buffer is fine.
fn try_realtime(priority: c_int) {
    // SAFETY: plain pthread call on the current thread.
    unsafe {
        let param = libc::sched_param {
            sched_priority: priority,
        };
        let _ = libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param);
    }
}

/// One captured stereo frame in the ring between the capture thread and
/// the real-time thread.
type Frame = [f32; 2];

/// The ALSA capture thread: reads the capture PCM into a ring, and opens
/// it again (every second) when it fails or is not there, so a device
/// plugged in later or again starts delivering by itself.
struct AlsaCapture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for AlsaCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The capture PCM for these options: the capture device when it is an
/// ALSA name, else `NIRUIO_ALSA_CAPTURE_DEVICE`, else "default".
fn alsa_capture_device(cap: &Capture) -> String {
    if let Some(d) = cap
        .device
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        if looks_like_alsa(d) {
            return d.to_string();
        }
    }
    let env = std::env::var("NIRUIO_ALSA_CAPTURE_DEVICE").unwrap_or_default();
    if env.trim().is_empty() {
        "default".to_string()
    } else {
        env
    }
}

/// Starts the capture thread for `device`; the consumer goes to the
/// real-time thread. Never fails for a missing device (the thread keeps
/// trying), only when ALSA itself cannot be loaded.
fn start_alsa_capture(
    device: &str,
    rate: u32,
    latency_us: c_uint,
    stats: Arc<Stats>,
) -> Result<(AlsaCapture, crate::ring::Consumer<Frame>), String> {
    let api = AlsaApi::load().map_err(|e| format!("ALSA: {e}"))?;
    let dev = CString::new(device).map_err(|_| format!("bad ALSA device name {device:?}"))?;
    // Half a second of room: far more than the capture and output periods.
    let (prod, cons) = crate::ring::ring::<Frame>((rate / 2).max(4096) as usize);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let thread = std::thread::Builder::new()
        .name("niruio-alsa-capture".into())
        .spawn(move || alsa_capture_thread(api, dev, rate, latency_us, prod, stop2, stats))
        .map_err(|e| format!("ALSA: cannot start capture thread: {e}"))?;
    Ok((
        AlsaCapture {
            stop,
            thread: Some(thread),
        },
        cons,
    ))
}

/// Opens and configures a capture PCM: (pcm, format, channels, period).
fn alsa_open_capture(
    api: &AlsaApi,
    dev: &CStr,
    rate: u32,
    latency_us: c_uint,
) -> Result<(*mut Pcm, SampleFmt, usize, usize), String> {
    let name = dev.to_string_lossy();
    let mut pcm: *mut Pcm = std::ptr::null_mut();
    // SAFETY: valid pointers; NONBLOCK as for playback.
    let rc = unsafe {
        (api.open)(
            &mut pcm,
            dev.as_ptr(),
            SND_PCM_STREAM_CAPTURE,
            SND_PCM_NONBLOCK,
        )
    };
    if rc < 0 || pcm.is_null() {
        return Err(format!("ALSA capture {name}: cannot open: {}", api.err(rc)));
    }
    let mut last = 0;
    // Two channels first; a mono-only hw device takes one.
    for channels in [2u32, 1] {
        for (code, fmt) in SND_PCM_FORMATS {
            // SAFETY: pcm is open.
            let rc = unsafe {
                (api.set_params)(
                    pcm,
                    code,
                    SND_PCM_ACCESS_RW_INTERLEAVED,
                    channels,
                    rate,
                    1,
                    latency_us,
                )
            };
            if rc == 0 {
                let (mut buffer, mut period): (c_ulong, c_ulong) = (0, 0);
                // SAFETY: pcm is configured.
                unsafe {
                    (api.get_params)(pcm, &mut buffer, &mut period);
                    // Capture may need an explicit start; an error here
                    // (already running) is harmless.
                    (api.start)(pcm);
                }
                let period = (period as usize).clamp(32, MAX_BLOCK);
                return Ok((pcm, fmt, channels as usize, period));
            }
            last = rc;
        }
    }
    // SAFETY: pcm is open and closed once.
    unsafe { (api.close)(pcm) };
    Err(format!(
        "ALSA capture {name}: no usable format: {}",
        api.err(last)
    ))
}

fn alsa_capture_thread(
    api: AlsaApi,
    dev: CString,
    rate: u32,
    latency_us: c_uint,
    mut prod: crate::ring::Producer<Frame>,
    stop: Arc<AtomicBool>,
    stats: Arc<Stats>,
) {
    try_realtime(9);
    while !stop.load(Ordering::Acquire) {
        if let Ok((pcm, fmt, channels, period)) = alsa_open_capture(&api, &dev, rate, latency_us) {
            stats.cap_alive.store(true, Ordering::Release);
            // Buffers for this open (this is not the real-time thread).
            let mut f32buf = vec![0.0f32; period * channels];
            let mut s32buf = vec![0i32; period * channels];
            let mut s16buf = vec![0i16; period * channels];
            'read: while !stop.load(Ordering::Acquire) {
                let ptr: *mut c_void = match fmt {
                    SampleFmt::F32 => f32buf.as_mut_ptr() as *mut c_void,
                    SampleFmt::S32 => s32buf.as_mut_ptr() as *mut c_void,
                    SampleFmt::S16 => s16buf.as_mut_ptr() as *mut c_void,
                };
                // SAFETY: ptr has room for `period` frames of `channels`.
                let n = unsafe { (api.readi)(pcm, ptr, period as c_ulong) };
                if n > 0 {
                    let n = n as usize;
                    let at = |i: usize, c: usize| -> f32 {
                        let k = i * channels + c.min(channels - 1);
                        match fmt {
                            SampleFmt::F32 => f32buf[k],
                            SampleFmt::S32 => (s32buf[k] as f64 / 2_147_483_648.0) as f32,
                            SampleFmt::S16 => s16buf[k] as f32 / 32768.0,
                        }
                    };
                    if !prod.push_with(n, |i| [at(i, 0), at(i, 1)]) {
                        // The real-time side is not taking frames (it
                        // stalled or the output stopped): drop them.
                        stats.cap_xruns.fetch_add(1, Ordering::Relaxed);
                    }
                    continue;
                }
                let err = if n == 0 { -libc::EAGAIN } else { n as c_int };
                if err == -libc::EAGAIN {
                    // SAFETY: pcm is open.
                    let w = unsafe { (api.wait)(pcm, 100) };
                    if w < 0 && !alsa_capture_recover(&api, pcm, w, &stats) {
                        break 'read;
                    }
                    continue;
                }
                if !alsa_capture_recover(&api, pcm, err, &stats) {
                    break 'read;
                }
            }
            stats.cap_alive.store(false, Ordering::Release);
            // SAFETY: pcm is open; closed once.
            unsafe {
                (api.drop)(pcm);
                (api.close)(pcm);
            }
        } else {
            stats.cap_alive.store(false, Ordering::Release);
        }
        // The device is missing or failed: look again in a second.
        for _ in 0..20 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// An overrun or suspend on the capture PCM; false when it failed for
/// good (unplugged).
fn alsa_capture_recover(api: &AlsaApi, pcm: *mut Pcm, err: c_int, stats: &Stats) -> bool {
    if err == -libc::EPIPE || err == -libc::ESTRPIPE {
        stats.cap_xruns.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: pcm is open. silent = 1.
    let rc = unsafe { (api.recover)(pcm, err, 1) };
    if rc < 0 {
        return false;
    }
    // A recovered capture stream must be started again.
    // SAFETY: pcm is open.
    unsafe { (api.start)(pcm) };
    true
}

/// The real-time end of an ALSA capture: pops the ring into the block's
/// input, waiting until a little is queued before it starts (and again
/// after an underrun), and drops frames when the capture runs ahead (the
/// two clocks drift).
struct CaptureIn {
    cons: crate::ring::Consumer<Frame>,
    a: Box<[f32]>,
    b: Box<[f32]>,
    dup: Duplex,
    /// Frames queued before reading starts.
    target: usize,
    primed: bool,
}

impl CaptureIn {
    fn new(
        cons: crate::ring::Consumer<Frame>,
        mode: CaptureMode,
        period: usize,
        rate: u32,
    ) -> Self {
        CaptureIn {
            cons,
            a: vec![0.0; period.max(1)].into_boxed_slice(),
            b: vec![0.0; period.max(1)].into_boxed_slice(),
            dup: Duplex::new(mode),
            target: 2 * period + (rate / 100) as usize,
            primed: false,
        }
    }

    /// Fills `a` and `b` with the next `n` frames (at most the period).
    fn fill(&mut self, n: usize, stats: &Stats) {
        let n = n.min(self.a.len());
        let avail = self.cons.len();
        if !self.primed {
            if avail >= self.target {
                self.primed = true;
            } else {
                self.a[..n].fill(0.0);
                self.b[..n].fill(0.0);
                return;
            }
        }
        // Too far ahead (the capture clock is faster): drop back.
        if avail > 3 * self.target + n {
            for _ in 0..avail - self.target {
                self.cons.pop();
            }
            stats.cap_xruns.fetch_add(1, Ordering::Relaxed);
        }
        for i in 0..n {
            match self.cons.pop() {
                Some(f) => {
                    self.a[i] = f[0];
                    self.b[i] = f[1];
                }
                None => {
                    self.a[i..n].fill(0.0);
                    self.b[i..n].fill(0.0);
                    self.primed = false;
                    if stats.cap_alive.load(Ordering::Relaxed) {
                        stats.cap_xruns.fetch_add(1, Ordering::Relaxed);
                    }
                    break;
                }
            }
        }
    }

    /// Render one period of `source` with this input.
    fn render(&mut self, source: &mut dyn Source, stats: &Stats, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len()).min(self.a.len());
        self.fill(n, stats);
        let CaptureIn { a, b, dup, .. } = self;
        render_chunked(
            source,
            stats,
            Some((&a[..n], &b[..n])),
            Some(dup),
            &mut l[..n],
            &mut r[..n],
        );
    }
}

/// The null backend's capture: silence, or with `NIRUIO_TEST_INPUT=sine`
/// a quiet test tone (220 Hz left, 330 Hz right, -20 dBFS) so an app can
/// be tried without any device.
struct NullCapture {
    sine: bool,
    /// `NIRUIO_NULL_LOOPBACK`: what was played comes back.
    lb: Option<NullLoop>,
    phase: [f64; 2],
    rate: f64,
    a: Box<[f32]>,
    b: Box<[f32]>,
    dup: Duplex,
}

impl NullCapture {
    fn new(mode: CaptureMode, block: usize, rate: u32) -> Self {
        let sine = std::env::var("NIRUIO_TEST_INPUT").as_deref() == Ok("sine");
        let lb = std::env::var("NIRUIO_NULL_LOOPBACK")
            .ok()
            .and_then(|v| NullLoop::parse(&v, block.max(1)));
        NullCapture {
            sine: sine && lb.is_none(),
            lb,
            phase: [0.0; 2],
            rate: rate.max(1) as f64,
            a: vec![0.0; block.max(1)].into_boxed_slice(),
            b: vec![0.0; block.max(1)].into_boxed_slice(),
            dup: Duplex::new(mode),
        }
    }

    fn render(&mut self, source: &mut dyn Source, stats: &Stats, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len()).min(self.a.len());
        if let Some(lb) = self.lb.as_mut() {
            lb.read(&mut self.a[..n], &mut self.b[..n]);
            let NullCapture { a, b, dup, .. } = self;
            render_chunked(
                source,
                stats,
                Some((&a[..n], &b[..n])),
                Some(dup),
                &mut l[..n],
                &mut r[..n],
            );
            if let Some(lb) = self.lb.as_mut() {
                lb.write(&l[..n], &r[..n]);
            }
            return;
        }
        if self.sine {
            for (c, (buf, hz)) in [(&mut self.a, 220.0), (&mut self.b, 330.0)]
                .into_iter()
                .enumerate()
            {
                for x in buf[..n].iter_mut() {
                    *x = 0.1 * (std::f64::consts::TAU * self.phase[c]).sin() as f32;
                    self.phase[c] = (self.phase[c] + hz / self.rate).fract();
                }
            }
        } else {
            self.a[..n].fill(0.0);
            self.b[..n].fill(0.0);
        }
        let NullCapture { a, b, dup, .. } = self;
        render_chunked(
            source,
            stats,
            Some((&a[..n], &b[..n])),
            Some(dup),
            &mut l[..n],
            &mut r[..n],
        );
    }
}

/// The null backend's software loopback cable (`NIRUIO_NULL_LOOPBACK`):
/// every output frame comes back on the input `delay` frames later.
struct NullLoop {
    delay: usize,
    gain: f32,
    noise: f32,
    left_only: bool,
    /// The outputs played, a ring per channel.
    l: Box<[f32]>,
    r: Box<[f32]>,
    /// Frames played so far.
    t: u64,
    seed: u32,
}

impl NullLoop {
    /// "DELAY[,GAIN_DB[,NOISE_DB]][,flip][,left]"; the delay is at least
    /// one block (the input of a block cannot hold what it plays).
    fn parse(v: &str, block: usize) -> Option<NullLoop> {
        let mut it = v.split(',').map(str::trim).filter(|x| !x.is_empty());
        let delay: usize = it.next()?.parse().ok()?;
        let mut nums = Vec::new();
        let (mut flip, mut left_only) = (false, false);
        for x in it {
            match x {
                "flip" => flip = true,
                "left" => left_only = true,
                n => nums.push(n.parse::<f32>().ok()?),
            }
        }
        let gain_db = nums.first().copied().unwrap_or(0.0);
        let noise_db = nums.get(1).copied();
        let delay = delay.max(block);
        let ring = delay + block + 1;
        let gain = 10f32.powf(gain_db / 20.0) * if flip { -1.0 } else { 1.0 };
        Some(NullLoop {
            delay,
            gain,
            noise: noise_db.map(|d| 10f32.powf(d / 20.0)).unwrap_or(0.0),
            left_only,
            l: vec![0.0; ring].into_boxed_slice(),
            r: vec![0.0; ring].into_boxed_slice(),
            t: 0,
            seed: 0x2545_f491,
        })
    }

    fn rnd(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// The input of the next block: what was played `delay` frames ago.
    fn read(&mut self, a: &mut [f32], b: &mut [f32]) {
        let n = self.l.len() as u64;
        for k in 0..a.len().min(b.len()) {
            let t = self.t + k as u64;
            let (x, y) = if t >= self.delay as u64 {
                let i = ((t - self.delay as u64) % n) as usize;
                (self.l[i], self.r[i])
            } else {
                (0.0, 0.0)
            };
            let na = self.noise * self.rnd();
            let nb = self.noise * self.rnd();
            a[k] = x * self.gain + na;
            b[k] = if self.left_only {
                nb
            } else {
                y * self.gain + nb
            };
        }
    }

    /// Keep what this block played.
    fn write(&mut self, l: &[f32], r: &[f32]) {
        let n = self.l.len() as u64;
        for (k, x) in l.iter().enumerate() {
            let i = ((self.t + k as u64) % n) as usize;
            self.l[i] = *x;
            self.r[i] = r.get(k).copied().unwrap_or(0.0);
        }
        self.t += l.len() as u64;
    }
}

fn open_alsa_with(
    device: &str,
    rate: u32,
    buffer_frames: Option<u32>,
    capture: Option<&Capture>,
    source: Box<dyn Source>,
) -> Result<(AlsaOut, Arc<Stats>), (String, Option<BoxedSource>)> {
    let api = match AlsaApi::load() {
        Ok(a) => a,
        Err(e) => return Err((format!("ALSA: {e}"), Some(source))),
    };
    let Ok(dev) = CString::new(device) else {
        return Err((format!("bad ALSA device name {device:?}"), Some(source)));
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stats = Stats::new(rate, 0);
    // Three periods of the wanted size, else about 50 ms.
    let latency_us = match buffer_frames {
        Some(f) => {
            ((f.clamp(16, 8192) as u64 * 3 * 1_000_000) / rate.max(1) as u64).max(1000) as c_uint
        }
        None => ALSA_LATENCY_US,
    };
    // Capture runs on its own thread; a capture device that is missing
    // never stops the output (the input is silence until it appears).
    let (cap_thread, cap_in) = match capture {
        Some(c) => {
            match start_alsa_capture(&alsa_capture_device(c), rate, latency_us, stats.clone()) {
                Ok((t, cons)) => (Some(t), Some((cons, c.mode))),
                Err(_) => (None, None),
            }
        }
        None => (None, None),
    };
    let (tx, rx) = mpsc::channel::<Result<AlsaReady, String>>();
    let (stop2, stats2) = (stop.clone(), stats.clone());
    let thread = match std::thread::Builder::new()
        .name("nirumasterlab-alsa".into())
        .spawn(move || {
            alsa_thread(
                api, dev, rate, latency_us, source, cap_in, stop2, stats2, tx,
            )
        }) {
        Ok(t) => t,
        // The closure (and the source in it) is dropped by a failed spawn.
        Err(e) => return Err((format!("ALSA: cannot start thread: {e}"), None)),
    };
    let out = AlsaOut {
        stop,
        thread: Some(thread),
        capture: cap_thread,
    };
    match rx.recv_timeout(OPEN_TIMEOUT) {
        Ok(Ok(ready)) => {
            stats.rate.store(ready.rate, Ordering::Relaxed);
            stats.latency.store(ready.buffer, Ordering::Relaxed);
            stats.period.store(ready.period, Ordering::Relaxed);
            Ok((out, stats))
        }
        Ok(Err(e)) => {
            // The thread has ended after sending the error: take the
            // source back so Auto can hand it to the next backend.
            let mut out = out;
            let source = out.thread.take().and_then(|t| t.join().ok());
            Err((e, source))
        }
        Err(_) => {
            // Leave the stuck thread behind: it sees `stop` when (if) the
            // open returns, and closes the PCM itself.
            let mut out = out;
            out.stop.store(true, Ordering::Release);
            drop(out.thread.take());
            Err((format!("ALSA {device}: device did not answer"), None))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn alsa_thread(
    api: AlsaApi,
    dev: CString,
    rate: u32,
    latency_us: c_uint,
    mut source: Box<dyn Source>,
    cap_in: Option<(crate::ring::Consumer<Frame>, CaptureMode)>,
    stop: Arc<AtomicBool>,
    stats: Arc<Stats>,
    tx: mpsc::Sender<Result<AlsaReady, String>>,
) -> Box<dyn Source> {
    let name = dev.to_string_lossy().into_owned();
    let mut pcm: *mut Pcm = std::ptr::null_mut();
    // SAFETY: snd_pcm_open with valid pointers. NONBLOCK so a busy hw device
    // fails at once instead of waiting in the kernel; writes then use
    // snd_pcm_wait with a timeout so `stop` is always seen.
    let rc = unsafe {
        (api.open)(
            &mut pcm,
            dev.as_ptr(),
            SND_PCM_STREAM_PLAYBACK,
            SND_PCM_NONBLOCK,
        )
    };
    if rc < 0 || pcm.is_null() {
        let _ = tx.send(Err(format!("ALSA {name}: cannot open: {}", api.err(rc))));
        return source;
    }
    let mut chosen = None;
    let mut last = 0;
    for (code, fmt) in SND_PCM_FORMATS {
        // SAFETY: pcm is open.
        let rc = unsafe {
            (api.set_params)(
                pcm,
                code,
                SND_PCM_ACCESS_RW_INTERLEAVED,
                2,
                rate,
                1,
                latency_us,
            )
        };
        if rc == 0 {
            chosen = Some(fmt);
            break;
        }
        last = rc;
    }
    let Some(fmt) = chosen else {
        // SAFETY: pcm is open and closed once.
        unsafe { (api.close)(pcm) };
        let _ = tx.send(Err(format!(
            "ALSA {name}: no usable format: {}",
            api.err(last)
        )));
        return source;
    };
    let (mut buffer, mut period): (c_ulong, c_ulong) = (0, 0);
    // SAFETY: pcm is configured.
    unsafe { (api.get_params)(pcm, &mut buffer, &mut period) };
    let buffer = (buffer as u32).max(1);
    let period = (period as usize).clamp(32, MAX_BLOCK);
    if stop.load(Ordering::Acquire) {
        // SAFETY: pcm is open and closed once.
        unsafe { (api.close)(pcm) };
        return source;
    }
    let _ = tx.send(Ok(AlsaReady {
        rate,
        buffer,
        period: period as u32,
    }));
    try_realtime(10);

    // All buffers are allocated here, once.
    let mut l = vec![0.0f32; period];
    let mut r = vec![0.0f32; period];
    let mut f32buf = vec![0.0f32; if fmt == SampleFmt::F32 { period * 2 } else { 0 }];
    let mut s32buf = vec![0i32; if fmt == SampleFmt::S32 { period * 2 } else { 0 }];
    let mut s16buf = vec![0i16; if fmt == SampleFmt::S16 { period * 2 } else { 0 }];
    let mut cap_in = cap_in.map(|(cons, mode)| CaptureIn::new(cons, mode, period, rate));

    // A guard against devices that take data without pacing (alsa-lib's
    // "null" PCM, broken plugins): if far more than real time has been
    // written in the current 10 s window, sleep. Windows restart so clock
    // drift between the device and the system never adds up.
    let mut win_start = Instant::now();
    let mut win_frames: u64 = 0;
    let slack = buffer as u64 + rate as u64 / 4;

    'outer: while !stop.load(Ordering::Acquire) {
        match cap_in.as_mut() {
            Some(c) => c.render(&mut *source, &stats, &mut l, &mut r),
            None => render_chunked(&mut *source, &stats, None, None, &mut l, &mut r),
        }
        let ptr: *const c_void = match fmt {
            SampleFmt::F32 => {
                for i in 0..period {
                    f32buf[2 * i] = l[i];
                    f32buf[2 * i + 1] = r[i];
                }
                f32buf.as_ptr() as *const c_void
            }
            SampleFmt::S32 => {
                for i in 0..period {
                    s32buf[2 * i] = (l[i].clamp(-1.0, 1.0) as f64 * 2_147_483_647.0) as i32;
                    s32buf[2 * i + 1] = (r[i].clamp(-1.0, 1.0) as f64 * 2_147_483_647.0) as i32;
                }
                s32buf.as_ptr() as *const c_void
            }
            SampleFmt::S16 => {
                for i in 0..period {
                    s16buf[2 * i] = (l[i].clamp(-1.0, 1.0) * 32767.0) as i16;
                    s16buf[2 * i + 1] = (r[i].clamp(-1.0, 1.0) * 32767.0) as i16;
                }
                s16buf.as_ptr() as *const c_void
            }
        };
        let frame_bytes = match fmt {
            SampleFmt::F32 | SampleFmt::S32 => 8,
            SampleFmt::S16 => 4,
        };
        let mut done = 0usize;
        let mut idle_ready = 0u32;
        while done < period {
            if stop.load(Ordering::Acquire) {
                break 'outer;
            }
            // SAFETY: ptr points at `period` interleaved stereo frames.
            let n = unsafe {
                (api.writei)(
                    pcm,
                    (ptr as *const u8).add(done * frame_bytes) as *const c_void,
                    (period - done) as c_ulong,
                )
            };
            if n > 0 {
                done += n as usize;
                idle_ready = 0;
                continue;
            }
            let err = if n == 0 { -libc::EAGAIN } else { n as c_int };
            if err == -libc::EAGAIN {
                // SAFETY: pcm is open.
                let w = unsafe { (api.wait)(pcm, 100) };
                match w.cmp(&0) {
                    std::cmp::Ordering::Greater => {
                        // Ready but the write still said "again": avoid a
                        // busy loop on odd plugins.
                        idle_ready += 1;
                        if idle_ready > 2 {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    // Timeout: look at `stop` and try again.
                    std::cmp::Ordering::Equal => {}
                    std::cmp::Ordering::Less => {
                        if !alsa_recover(&api, pcm, w, &stats) {
                            break 'outer;
                        }
                    }
                }
                continue;
            }
            if !alsa_recover(&api, pcm, err, &stats) {
                break 'outer;
            }
        }
        win_frames += period as u64;
        let elapsed = win_start.elapsed();
        let due = (elapsed.as_secs_f64() * rate as f64) as u64;
        if win_frames > due + slack {
            let ahead = (win_frames - due - slack) as f64 / rate as f64;
            std::thread::sleep(Duration::from_secs_f64(ahead.min(0.5)));
        }
        if elapsed > Duration::from_secs(10) {
            win_start = Instant::now();
            win_frames = 0;
        }
    }
    // SAFETY: pcm is open; drop discards what is queued, close frees it.
    unsafe {
        (api.drop)(pcm);
        (api.close)(pcm);
    }
    source
}

/// Recovers from an xrun or suspend. Returns false when the device failed
/// for good (it was unplugged, the server went away).
fn alsa_recover(api: &AlsaApi, pcm: *mut Pcm, err: c_int, stats: &Stats) -> bool {
    if err == -libc::EPIPE || err == -libc::ESTRPIPE {
        stats.xruns.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: pcm is open. silent = 1: no message on stderr.
    let rc = unsafe { (api.recover)(pcm, err, 1) };
    if rc < 0 {
        stats.alive.store(false, Ordering::Release);
        false
    } else {
        true
    }
}

// ---------------------------------------------------------------------------
// Null

struct NullOut {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Box<dyn Source>>>,
}

impl Drop for NullOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            if let Ok(source) = t.join() {
                drop(source);
            }
        }
    }
}

/// Block size of the null backend: about 10 ms, or `NIRUIO_NULL_BLOCK`
/// frames (tests that run like a PipeWire or JACK period of 512).
fn null_block(rate: u32) -> usize {
    let n = std::env::var("NIRUIO_NULL_BLOCK")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or((rate / 100) as usize);
    n.clamp(32, MAX_BLOCK)
}

fn open_null(
    rate: u32,
    capture: Option<&Capture>,
    mut source: Box<dyn Source>,
) -> Result<(NullOut, Arc<Stats>), String> {
    let block = null_block(rate);
    let stats = Stats::new(rate, block as u32);
    let mut cap = capture.map(|c| NullCapture::new(c.mode, block, rate));
    if cap.as_ref().is_some_and(|c| c.sine || c.lb.is_some()) {
        stats.cap_alive.store(true, Ordering::Release);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (stop2, stats2) = (stop.clone(), stats.clone());
    let thread = std::thread::Builder::new()
        .name("nirumasterlab-null".into())
        .spawn(move || {
            let mut l = vec![0.0f32; block];
            let mut r = vec![0.0f32; block];
            let period = Duration::from_secs_f64(block as f64 / rate as f64);
            let mut next = Instant::now();
            while !stop2.load(Ordering::Acquire) {
                match cap.as_mut() {
                    Some(c) => c.render(&mut *source, &stats2, &mut l, &mut r),
                    None => render_chunked(&mut *source, &stats2, None, None, &mut l, &mut r),
                }
                next += period;
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else if now - next > Duration::from_millis(500) {
                    // Far behind (the machine was suspended): start over
                    // instead of rendering a burst to catch up.
                    stats2.xruns.fetch_add(1, Ordering::Relaxed);
                    next = now;
                }
            }
            source
        })
        .map_err(|e| format!("Null: cannot start thread: {e}"))?;
    Ok((
        NullOut {
            stop,
            thread: Some(thread),
        },
        stats,
    ))
}

// ---------------------------------------------------------------------------
// Output

enum Inner {
    Jack(JackOut),
    Alsa(#[allow(dead_code)] AlsaOut),
    Null(#[allow(dead_code)] NullOut),
}

/// A running audio output. Dropping it stops playback, closes the device
/// and drops the `Source`.
pub struct Output {
    inner: Inner,
    stats: Arc<Stats>,
    name: String,
    backend: Backend,
    /// The capture's name (`None`: opened without capture). JACK names
    /// its connected ports instead (`capture_name`).
    capture: Option<String>,
}

impl Output {
    /// Opens the output. `NIRUMASTERLAB_AUDIO` overrides `opts.backend`.
    pub fn open(opts: &Options, source: Box<dyn Source>) -> Result<Output, String> {
        let backend = Backend::from_env().unwrap_or(opts.backend);
        Output::open_backend(backend, opts, source)
    }

    /// Opens exactly this backend (`Auto` runs the fallback chain), without
    /// looking at `NIRUMASTERLAB_AUDIO`.
    pub fn open_backend(
        backend: Backend,
        opts: &Options,
        source: Box<dyn Source>,
    ) -> Result<Output, String> {
        let device = alsa_device(opts);
        match backend {
            Backend::Jack => Output::open_jack(opts, source).map_err(|(e, _)| e),
            Backend::Alsa => Output::open_alsa_device(opts, &device, source),
            Backend::Null => Output::open_null(opts, source),
            Backend::Auto => {
                let source = match Output::open_jack(opts, source) {
                    Ok(o) => return Ok(o),
                    Err((_, s)) => s,
                };
                match open_alsa_with(
                    &device,
                    want_rate(opts),
                    opts.buffer_frames,
                    opts.capture.as_ref(),
                    source,
                ) {
                    Ok(parts) => Ok(Output::from_alsa(parts, &device, opts)),
                    Err((_, source)) => {
                        // A device that hung keeps its source; play silence.
                        let source = source.unwrap_or_else(|| Box::new(Silence));
                        Output::open_null(opts, source)
                    }
                }
            }
        }
    }

    fn from_alsa(parts: (AlsaOut, Arc<Stats>), device: &str, opts: &Options) -> Output {
        Output {
            inner: Inner::Alsa(parts.0),
            stats: parts.1,
            name: format!("ALSA {device}"),
            backend: Backend::Alsa,
            capture: opts
                .capture
                .as_ref()
                .map(|c| format!("ALSA {}", alsa_capture_device(c))),
        }
    }

    /// Opens ALSA on this device (for example "default", "null", "hw:1").
    pub fn open_alsa_device(
        opts: &Options,
        device: &str,
        source: Box<dyn Source>,
    ) -> Result<Output, String> {
        open_alsa_with(
            device,
            want_rate(opts),
            opts.buffer_frames,
            opts.capture.as_ref(),
            source,
        )
        .map(|parts| Output::from_alsa(parts, device, opts))
        .map_err(|(e, _)| e)
    }

    fn open_jack(
        opts: &Options,
        mut source: Box<dyn Source>,
    ) -> Result<Output, (String, Box<dyn Source>)> {
        let mut errors = Vec::new();
        for (path, pw) in jack_candidates() {
            let api = match JackApi::load(path, pw) {
                Ok(a) => a,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            match open_jack_with(api, opts, source) {
                Ok((out, stats)) => {
                    let name = if api.pipewire {
                        "JACK (PipeWire)"
                    } else {
                        "JACK"
                    };
                    let o = Output {
                        inner: Inner::Jack(out),
                        stats,
                        name: name.to_string(),
                        backend: Backend::Jack,
                        capture: opts.capture.as_ref().map(|_| String::new()),
                    };
                    o.update_jack_capture();
                    return Ok(o);
                }
                Err((e, s)) => {
                    errors.push(e);
                    source = s;
                }
            }
        }
        Err((errors.join("; "), source))
    }

    fn open_null(opts: &Options, source: Box<dyn Source>) -> Result<Output, String> {
        let (out, stats) = open_null(want_rate(opts), opts.capture.as_ref(), source)?;
        let sine = stats.cap_alive.load(Ordering::Acquire);
        Ok(Output {
            inner: Inner::Null(out),
            stats,
            name: "Null".to_string(),
            backend: Backend::Null,
            capture: opts.capture.as_ref().map(|_| {
                if sine {
                    "Test tone".to_string()
                } else {
                    "None (null device)".to_string()
                }
            }),
        })
    }

    pub fn rate(&self) -> u32 {
        self.stats.rate.load(Ordering::Relaxed)
    }

    /// "JACK (PipeWire)", "JACK", "ALSA default" (or the device), "Null".
    pub fn backend_name(&self) -> &str {
        &self.name
    }

    /// The backend that is running (never `Auto`).
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// Output latency in frames: the JACK buffer plus the downstream port
    /// latency, the ALSA buffer, or the null block.
    pub fn latency_frames(&self) -> u32 {
        match &self.inner {
            Inner::Jack(j) => j.latency(),
            _ => self.stats.latency.load(Ordering::Relaxed),
        }
    }

    /// 1.16.1: ask for a block of `frames` now, while it plays (see
    /// [`set_jack_buffer`]). Ok(false): this backend cannot (ALSA, null:
    /// open it again with the new size).
    pub fn set_buffer_frames(&self, frames: u32) -> Result<bool, String> {
        match &self.inner {
            Inner::Jack(j) => set_jack_buffer(&j.api, j.client, frames),
            _ => Ok(false),
        }
    }

    /// The block size the backend runs with: the JACK buffer (it follows
    /// changes of the graph quantum), the ALSA period or the null block.
    pub fn buffer_frames(&self) -> u32 {
        self.stats.period.load(Ordering::Relaxed)
    }

    /// JACK: the playback ports this output was connected to when it
    /// opened (empty: nothing found to connect to, route by hand). ALSA and
    /// Null: the device name.
    pub fn connections(&self) -> Vec<String> {
        match &self.inner {
            // SAFETY: shared lives until the JackOut is dropped.
            Inner::Jack(j) => unsafe {
                (*j.shared)
                    .connected
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            },
            _ => vec![self.name.clone()],
        }
    }

    /// Xruns: the backend's own count (ALSA recoveries, JACK's xrun
    /// callback) or, with JACK, the process callbacks that overran their
    /// period, whichever is larger (PipeWire's libjack does not call the
    /// xrun callback for a client that is late; both may see one event).
    pub fn xruns(&self) -> u64 {
        self.stats
            .xruns
            .load(Ordering::Relaxed)
            .max(self.stats.late.load(Ordering::Relaxed))
    }

    /// False after the JACK server shut down or ALSA failed for good. The
    /// app may then drop this Output and open a new one.
    pub fn alive(&self) -> bool {
        self.stats.alive.load(Ordering::Acquire)
    }

    /// True if the source panicked; output has been silent since then.
    pub fn source_failed(&self) -> bool {
        self.stats.poisoned.load(Ordering::Relaxed)
    }

    /// Opened with capture (`Options::capture`).
    pub fn has_capture(&self) -> bool {
        self.capture.is_some()
    }

    /// Whether the capture delivers now: ALSA has the device open and
    /// reading, JACK has a capture port connected to an input, the null
    /// device plays its test tone. False without capture.
    pub fn capture_alive(&self) -> bool {
        if self.capture.is_none() {
            return false;
        }
        if let Inner::Jack(_) = &self.inner {
            self.update_jack_capture();
        }
        self.stats.cap_alive.load(Ordering::Acquire)
    }

    /// What the input comes from: "ALSA plughw:1,0", the JACK capture
    /// ports ("system:capture_1, system:capture_2", or "JACK: not
    /// connected"), "Test tone"; empty without capture.
    pub fn capture_name(&self) -> String {
        match (&self.inner, &self.capture) {
            (_, None) => String::new(),
            (Inner::Jack(_), Some(_)) => {
                let c = self.capture_connections();
                if c.is_empty() {
                    "JACK: not connected".to_string()
                } else {
                    format!("JACK {}", c.join(", "))
                }
            }
            (_, Some(n)) => n.clone(),
        }
    }

    /// JACK: the capture ports connected to the inputs when they were
    /// last connected. Others: empty.
    pub fn capture_connections(&self) -> Vec<String> {
        match &self.inner {
            // SAFETY: shared lives until the JackOut is dropped.
            Inner::Jack(j) => unsafe {
                (*j.shared)
                    .connected_in
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            },
            _ => Vec::new(),
        }
    }

    /// The input's peak (0..1, after the capture mode) since the last
    /// call: an input meter or activity light.
    pub fn capture_peak(&self) -> f32 {
        f32::from_bits(self.stats.cap_peak.swap(0, Ordering::Relaxed))
    }

    /// Blocks so far whose input was above -60 dBFS (an activity counter
    /// like the MIDI ports': a light is on while it moves).
    pub fn capture_activity(&self) -> u64 {
        self.stats.cap_active.load(Ordering::Relaxed)
    }

    /// ALSA capture overruns, underruns and drift corrections so far.
    pub fn capture_xruns(&self) -> u64 {
        self.stats.cap_xruns.load(Ordering::Relaxed)
    }

    /// Try the capture device again when it is not delivering. JACK:
    /// connects the chosen capture ports (a device plugged in again, or
    /// one that appeared after the open); cheap, call it every second or
    /// two while `capture_alive` is false. ALSA reopens by itself (its
    /// capture thread retries every second). Returns `capture_alive`.
    pub fn reconnect_capture(&self, device: Option<&str>) -> bool {
        if self.capture.is_none() {
            return false;
        }
        if let Inner::Jack(j) = &self.inner {
            // SAFETY: client and shared live until Drop; connecting is
            // allowed from any non-real-time thread.
            unsafe {
                let sh = &*j.shared;
                if sh.stats.alive.load(Ordering::Acquire) && !sh.in_l.is_null() {
                    let done = jack_connect_capture(&j.api, j.client, sh.in_l, sh.in_r, device);
                    if !done.is_empty() {
                        *sh.connected_in.lock().unwrap_or_else(|e| e.into_inner()) = done;
                    }
                }
            }
        }
        self.capture_alive()
    }

    /// JACK: capture is alive while an input port has a connection.
    fn update_jack_capture(&self) {
        let Inner::Jack(j) = &self.inner else {
            return;
        };
        // SAFETY: shared and the ports live until the JackOut is dropped.
        unsafe {
            let sh = &*j.shared;
            if sh.in_l.is_null() {
                return;
            }
            let alive = match j.api.port_connected {
                Some(f) => {
                    sh.stats.alive.load(Ordering::Acquire) && (f(sh.in_l) > 0 || f(sh.in_r) > 0)
                }
                None => !sh
                    .connected_in
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty(),
            };
            sh.stats.cap_alive.store(alive, Ordering::Release);
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // The inner backend's Drop does the work: JACK deactivates and
        // closes, ALSA and Null stop and join their thread. The Source is
        // dropped on this thread after that.
    }
}

/// The ALSA PCM for these options: `device`, else `NIRUMASTERLAB_ALSA_DEVICE`,
/// else "default". A JACK port prefix (it has a ':' but no PCM form such as
/// "hw:1") is not an ALSA name and falls back to the default.
fn alsa_device(opts: &Options) -> String {
    if let Some(d) = opts
        .device
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        if looks_like_alsa(d) {
            return d.to_string();
        }
    }
    let env = std::env::var("NIRUMASTERLAB_ALSA_DEVICE").unwrap_or_default();
    if env.trim().is_empty() {
        "default".to_string()
    } else {
        env
    }
}

/// True for ALSA PCM names: no ':' ("default", "pipewire") or a known PCM
/// plugin before it ("hw:", "plughw:", "sysdefault:", "front:", ...).
fn looks_like_alsa(d: &str) -> bool {
    match d.split_once(':') {
        None => true,
        Some((head, _)) => matches!(
            head,
            "hw" | "plughw"
                | "sysdefault"
                | "front"
                | "surround40"
                | "surround51"
                | "iec958"
                | "dmix"
                | "dsnoop"
                | "default"
                | "pulse"
                | "pipewire"
                | "null"
        ),
    }
}

/// Output devices for a picker: the JACK playback clients (one entry per
/// client with physical playback ports, when a JACK server answers), then
/// ALSA "default" and every playback PCM of every card (as `plughw`, so any
/// rate and format works). Takes up to a few seconds when a JACK server
/// does not answer; call it off the GUI thread or once. Pass the options
/// the output will open with (see `Options::buffer_frames`).
pub fn list_devices(opts: &Options) -> Vec<Device> {
    // The probe client is this process's first JACK client when the app
    // lists devices before it opens its output: PipeWire's libjack takes
    // the buffer request from the first client, so make it now.
    if opts.backend != Backend::Alsa && opts.backend != Backend::Null {
        request_pipewire_latency(opts);
    }
    let mut v = Vec::new();
    for (path, pw) in jack_candidates() {
        let Ok(api) = JackApi::load(path, pw) else {
            continue;
        };
        let Ok(client) = jack_open_client(api, &jack_client_name("niruio-probe")) else {
            continue;
        };
        // SAFETY: a freshly opened client, closed once below.
        let ports =
            unsafe { jack_port_list(&api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_INPUT) };
        unsafe { (api.client_close)(client) };
        for prefix in jack_clients(&ports) {
            v.push(Device {
                backend: Backend::Jack,
                name: format!("{} (JACK)", prefix.trim_end_matches(':')),
                id: prefix,
            });
        }
        break;
    }
    v.push(Device {
        backend: Backend::Alsa,
        id: "default".into(),
        name: "System default (ALSA)".into(),
    });
    let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
    let pcm = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
    v.extend(alsa_devices(&cards, &pcm));
    v
}

/// Capture devices for a picker, like `list_devices`: the JACK clients
/// with physical capture ports (when a JACK server answers; ids are port
/// prefixes such as "system:"), then ALSA "default" and every capture PCM
/// of every card (as `plughw`). The id goes into `Capture::device`. Takes
/// up to a few seconds when a JACK server does not answer: call it off the
/// GUI thread. Call it again to see devices plugged in since.
pub fn list_capture_devices(opts: &Options) -> Vec<Device> {
    if opts.backend != Backend::Alsa && opts.backend != Backend::Null {
        request_pipewire_latency(opts);
    }
    let mut v = Vec::new();
    if opts.backend != Backend::Alsa && opts.backend != Backend::Null {
        for (path, pw) in jack_candidates() {
            let Ok(api) = JackApi::load(path, pw) else {
                continue;
            };
            let Ok(client) = jack_open_client(api, &jack_client_name("niruio-probe")) else {
                continue;
            };
            // SAFETY: a freshly opened client, closed once below.
            let ports = unsafe {
                jack_port_list(&api, client, JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_OUTPUT)
            };
            unsafe { (api.client_close)(client) };
            for prefix in jack_clients(&ports) {
                let n = ports.iter().filter(|p| p.starts_with(&prefix)).count();
                v.push(Device {
                    backend: Backend::Jack,
                    name: format!(
                        "{} ({n} {}, JACK)",
                        prefix.trim_end_matches(':'),
                        if n == 1 { "input" } else { "inputs" }
                    ),
                    id: prefix,
                });
            }
            break;
        }
    }
    if opts.backend != Backend::Jack && opts.backend != Backend::Null {
        v.push(Device {
            backend: Backend::Alsa,
            id: "default".into(),
            name: "System default input (ALSA)".into(),
        });
        let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
        let pcm = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
        v.extend(alsa_pcms(&cards, &pcm, "capture"));
    }
    v
}

/// The client parts ("name:") of JACK port names, in order, once each.
fn jack_clients(ports: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in ports {
        if let Some(i) = p.find(':') {
            let prefix = p[..=i].to_string();
            if !out.contains(&prefix) {
                out.push(prefix);
            }
        }
    }
    out
}

/// ALSA playback PCMs from the text of /proc/asound/cards and
/// /proc/asound/pcm.
fn alsa_devices(cards: &str, pcm: &str) -> Vec<Device> {
    alsa_pcms(cards, pcm, "playback")
}

/// ALSA PCMs of one direction ("playback" or "capture").
fn alsa_pcms(cards: &str, pcm: &str, kind: &str) -> Vec<Device> {
    // Card lines: " 0 [PCH            ]: HDA-Intel - HDA Intel PCH".
    let mut names: Vec<(u32, String)> = Vec::new();
    for line in cards.lines() {
        let t = line.trim_start();
        let Some((num, rest)) = t.split_once(' ') else {
            continue;
        };
        let Ok(num) = num.parse::<u32>() else {
            continue;
        };
        let long = rest
            .split_once(" - ")
            .map(|(_, l)| l.trim().to_string())
            .unwrap_or_else(|| rest.trim().to_string());
        names.push((num, long));
    }
    let mut v = Vec::new();
    // PCM lines: "00-03: HDMI 0 : HDMI 0 : playback 1".
    for line in pcm.lines() {
        if !line.contains(kind) {
            continue;
        }
        let Some((ids, rest)) = line.split_once(':') else {
            continue;
        };
        let Some((c, d)) = ids.trim().split_once('-') else {
            continue;
        };
        let (Ok(c), Ok(d)) = (c.parse::<u32>(), d.parse::<u32>()) else {
            continue;
        };
        let pcm_name = rest.split(" : ").next().unwrap_or("").trim();
        let card = names
            .iter()
            .find(|(n, _)| *n == c)
            .map(|(_, s)| s.as_str())
            .unwrap_or("Card");
        v.push(Device {
            backend: Backend::Alsa,
            id: format!("plughw:{c},{d}"),
            name: format!("{card}: {pcm_name} (ALSA)"),
        });
    }
    v
}

fn want_rate(opts: &Options) -> u32 {
    if opts.rate == 0 {
        48_000
    } else {
        opts.rate.clamp(8_000, 768_000)
    }
}

struct Silence;
impl Source for Silence {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
    }
}

/// Which backends could be used here, one line each, for a doctor report.
/// Loads the libraries and asks a JACK server (with JackNoStartServer) if
/// one answers; it does not open an ALSA device.
pub fn describe_available() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(b) = Backend::from_env() {
        out.push(format!("NIRUMASTERLAB_AUDIO forces {b:?}"));
    }
    let mut any_jack = false;
    for (path, pw) in jack_candidates() {
        match JackApi::load(path, pw) {
            Ok(api) => {
                any_jack = true;
                let kind = if api.pipewire {
                    "JACK (PipeWire)"
                } else {
                    "JACK"
                };
                let server = match jack_open_client(api, &jack_client_name("nirumasterlab-probe")) {
                    Ok(c) => {
                        // SAFETY: freshly opened, never activated.
                        unsafe { (api.client_close)(c) };
                        "server answering".to_string()
                    }
                    Err(e) => e,
                };
                out.push(format!("{kind}: {path} loaded, {server}"));
            }
            Err(e) if pw => out.push(format!(
                "JACK (PipeWire): {path} present but not loadable: {e}"
            )),
            Err(_) => {}
        }
    }
    if !any_jack {
        out.push(
            "JACK: no libjack found (install pipewire-jack, or libjack-pipewire on Void)".into(),
        );
    }
    match AlsaApi::load() {
        Ok(_) => {
            let dev = std::env::var("NIRUMASTERLAB_ALSA_DEVICE")
                .ok()
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| "default".into());
            out.push(format!("ALSA: libasound.so.2 loaded, device {dev}"));
        }
        Err(e) => out.push(format!("ALSA: libasound.so.2 not loadable: {e}")),
    }
    out.push("Null: always available".into());
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_null_loopback_brings_the_output_back_late() {
        let mut lb = NullLoop::parse("700,-6", 256).unwrap();
        assert_eq!(lb.delay, 700);
        let mut a = vec![0.0f32; 256];
        let mut b = vec![0.0f32; 256];
        let mut got = Vec::new();
        let mut t = 0usize;
        for _ in 0..8 {
            lb.read(&mut a, &mut b);
            got.extend_from_slice(&a);
            // A click at frame 100.
            let out: Vec<f32> = (0..256)
                .map(|k| if t + k == 100 { 1.0 } else { 0.0 })
                .collect();
            lb.write(&out, &out);
            t += 256;
        }
        let at = got.iter().position(|x| x.abs() > 0.1).unwrap();
        assert_eq!(at, 800);
        assert!((got[800] - 0.501).abs() < 0.01);
        // At least one block, polarity and one cable.
        assert_eq!(NullLoop::parse("10", 256).unwrap().delay, 256);
        let lb = NullLoop::parse("512,0,-90,flip,left", 128).unwrap();
        assert!(lb.gain < 0.0 && lb.left_only && lb.noise > 0.0);
        assert!(NullLoop::parse("x", 128).is_none());
    }

    use super::*;

    #[test]
    fn the_rate_request_reads_as_node_rate() {
        // 1.17 rate (NIRUDAW): PipeWire's JACK reads "1/RATE".
        assert_eq!(pipewire_rate_words(48_000), "1/48000");
        assert_eq!(pipewire_rate_words(44_100), "1/44100");
    }
    use std::sync::atomic::AtomicUsize;

    struct Counter {
        frames: Arc<AtomicU64>,
        calls: Arc<AtomicU64>,
        max_block: Arc<AtomicUsize>,
        min_block: Arc<AtomicUsize>,
        dropped: Arc<AtomicBool>,
    }

    struct Probe {
        frames: Arc<AtomicU64>,
        calls: Arc<AtomicU64>,
        max_block: Arc<AtomicUsize>,
        min_block: Arc<AtomicUsize>,
        dropped: Arc<AtomicBool>,
    }

    fn counter() -> (Counter, Probe) {
        let c = Counter {
            frames: Arc::new(AtomicU64::new(0)),
            calls: Arc::new(AtomicU64::new(0)),
            max_block: Arc::new(AtomicUsize::new(0)),
            min_block: Arc::new(AtomicUsize::new(usize::MAX)),
            dropped: Arc::new(AtomicBool::new(false)),
        };
        let p = Probe {
            frames: c.frames.clone(),
            calls: c.calls.clone(),
            max_block: c.max_block.clone(),
            min_block: c.min_block.clone(),
            dropped: c.dropped.clone(),
        };
        (c, p)
    }

    impl Source for Counter {
        fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
            assert_eq!(l.len(), r.len());
            l.fill(0.0);
            r.fill(0.0);
            self.frames.fetch_add(l.len() as u64, Ordering::Relaxed);
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.max_block.fetch_max(l.len(), Ordering::Relaxed);
            self.min_block.fetch_min(l.len(), Ordering::Relaxed);
        }
    }

    impl Drop for Counter {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Relaxed);
        }
    }

    fn opts(rate: u32) -> Options {
        Options {
            backend: Backend::Auto,
            rate,
            client_name: "nirumasterlab-test".into(),
            ..Default::default()
        }
    }

    #[test]
    fn null_runs_at_real_time_pace() {
        let (c, p) = counter();
        let out = Output::open_backend(Backend::Null, &opts(48_000), Box::new(c)).unwrap();
        assert_eq!(out.backend_name(), "Null");
        assert_eq!(out.rate(), 48_000);
        assert_eq!(out.latency_frames(), 480);
        assert!(out.alive());
        let t = Instant::now();
        std::thread::sleep(Duration::from_millis(500));
        let frames = p.frames.load(Ordering::Relaxed);
        let secs = t.elapsed().as_secs_f64();
        drop(out);
        assert!(
            p.dropped.load(Ordering::Relaxed),
            "source dropped with the output"
        );
        let expected = secs * 48_000.0;
        // Generous bounds for loaded CI machines, but a free-running loop
        // would be orders of magnitude above and a stall far below.
        assert!(
            (frames as f64) > expected * 0.6 && (frames as f64) < expected * 1.3,
            "frames {frames}, expected about {expected}"
        );
        assert_eq!(p.max_block.load(Ordering::Relaxed), 480);
        assert_eq!(p.min_block.load(Ordering::Relaxed), 480);
    }

    #[test]
    fn null_default_rate_and_small_rate() {
        let (c, _p) = counter();
        let out = Output::open_backend(Backend::Null, &opts(0), Box::new(c)).unwrap();
        assert_eq!(out.rate(), 48_000);
        drop(out);
        let (c, _p) = counter();
        let out = Output::open_backend(Backend::Null, &opts(8_000), Box::new(c)).unwrap();
        assert_eq!(out.latency_frames(), 80);
    }

    #[test]
    fn chunking_caps_block_size() {
        let (mut c, p) = counter();
        let stats = Stats::new(48_000, 0);
        let mut l = vec![1.0f32; MAX_BLOCK * 2 + 100];
        let mut r = l.clone();
        render_chunked(&mut c, &stats, None, None, &mut l, &mut r);
        assert_eq!(p.calls.load(Ordering::Relaxed), 3);
        assert_eq!(p.max_block.load(Ordering::Relaxed), MAX_BLOCK);
        assert_eq!(p.min_block.load(Ordering::Relaxed), 100);
        assert_eq!(
            p.frames.load(Ordering::Relaxed),
            (MAX_BLOCK * 2 + 100) as u64
        );
    }

    #[test]
    fn panicking_source_is_silenced() {
        struct Boom;
        impl Source for Boom {
            fn render(&mut self, l: &mut [f32], _r: &mut [f32]) {
                l[0] = 1.0;
                panic!("boom");
            }
        }
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let stats = Stats::new(48_000, 0);
        let mut l = vec![0.5f32; 64];
        let mut r = vec![0.5f32; 64];
        render_chunked(&mut Boom, &stats, None, None, &mut l, &mut r);
        std::panic::set_hook(prev);
        assert!(stats.poisoned.load(Ordering::Relaxed));
        assert!(l.iter().chain(r.iter()).all(|&x| x == 0.0));
    }

    #[test]
    fn jack_without_server_fails_fast() {
        // If a server does run here (a developer machine), opening may
        // succeed; then it must also close cleanly.
        // A JACK server here may be someone's live desktop: only against
        // the private one (see the crate docs).
        if std::env::var("NIRUIO_TEST_JACK").as_deref() != Ok("1") {
            eprintln!("NIRUIO_TEST_JACK not set: skipped");
            return;
        }
        let (c, p) = counter();
        let t = Instant::now();
        let res = Output::open_backend(Backend::Jack, &opts(0), Box::new(c));
        let took = t.elapsed();
        match res {
            Ok(out) => {
                assert!(out.backend_name().starts_with("JACK"));
                assert!(out.rate() > 0);
                std::thread::sleep(Duration::from_millis(200));
                drop(out);
                assert!(p.dropped.load(Ordering::Relaxed));
            }
            Err(e) => {
                eprintln!("JACK: {e}");
                assert!(!e.is_empty());
                assert!(
                    p.dropped.load(Ordering::Relaxed),
                    "source dropped on failure"
                );
            }
        }
        assert!(took < OPEN_TIMEOUT * 3, "JACK open took {took:?}");
    }

    #[test]
    fn alsa_null_device() {
        if AlsaApi::load().is_err() {
            eprintln!("libasound.so.2 not present: skipped");
            return;
        }
        let (c, p) = counter();
        let t = Instant::now();
        let out = match Output::open_alsa_device(&opts(44_100), "null", Box::new(c)) {
            Ok(o) => o,
            Err(e) => {
                // Some minimal alsa-lib builds lack the null plugin.
                eprintln!("ALSA null device not usable: {e}: skipped");
                return;
            }
        };
        assert!(t.elapsed() < OPEN_TIMEOUT);
        assert_eq!(out.backend_name(), "ALSA null");
        assert_eq!(out.rate(), 44_100);
        assert!(out.latency_frames() > 0);
        std::thread::sleep(Duration::from_millis(300));
        assert!(out.alive());
        let frames = p.frames.load(Ordering::Relaxed);
        let t = Instant::now();
        drop(out);
        assert!(t.elapsed() < Duration::from_secs(2), "close was slow");
        assert!(frames > 0, "rendered nothing");
        // The pacing guard keeps a non-blocking device near real time.
        assert!(frames < 44_100 * 2, "ran far ahead of real time: {frames}");
        assert!(p.max_block.load(Ordering::Relaxed) <= MAX_BLOCK);
        assert!(p.dropped.load(Ordering::Relaxed));
    }

    #[test]
    fn alsa_missing_device_errors() {
        if AlsaApi::load().is_err() {
            return;
        }
        let (c, _p) = counter();
        let e = Output::open_alsa_device(&opts(0), "nirumasterlab_no_such_pcm", Box::new(c));
        assert!(e.is_err());
    }

    #[test]
    fn auto_always_opens_something() {
        // A JACK server here may be someone's live desktop: only against
        // the private one (see the crate docs).
        if std::env::var("NIRUIO_TEST_JACK").as_deref() != Ok("1") {
            eprintln!("NIRUIO_TEST_JACK not set: skipped");
            return;
        }
        let (c, p) = counter();
        let out = Output::open_backend(Backend::Auto, &opts(0), Box::new(c)).unwrap();
        eprintln!("auto chose {}", out.backend_name());
        assert_ne!(out.backend(), Backend::Auto);
        std::thread::sleep(Duration::from_millis(150));
        drop(out);
        assert!(p.dropped.load(Ordering::Relaxed));
    }

    #[test]
    fn describe_lists_backends() {
        let lines = describe_available();
        for l in &lines {
            eprintln!("{l}");
        }
        assert!(lines.iter().any(|l| l.starts_with("Null")));
        assert!(lines.iter().any(|l| l.starts_with("ALSA")));
        assert!(lines.iter().any(|l| l.starts_with("JACK")));
    }

    #[test]
    fn device_lists_parse() {
        let cards = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n                      HDA Intel PCH at 0xf7f10000 irq 31\n 1 [U192k          ]: USB-Audio - UMC1820\n                      BEHRINGER UMC1820 at usb-0000:00:14.0-2\n";
        let pcm = "00-00: ALC892 Analog : ALC892 Analog : playback 1 : capture 1\n00-02: ALC892 Alt Analog : ALC892 Alt Analog : capture 1\n01-00: USB Audio : USB Audio : playback 1 : capture 1\n";
        let d = alsa_devices(cards, pcm);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].id, "plughw:0,0");
        assert_eq!(d[0].name, "HDA Intel PCH: ALC892 Analog (ALSA)");
        assert_eq!(d[1].id, "plughw:1,0");
        assert_eq!(d[1].name, "UMC1820: USB Audio (ALSA)");
        let ports: Vec<String> = [
            "system:playback_1",
            "system:playback_2",
            "Built-in Audio:playback_FL",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(jack_clients(&ports), vec!["system:", "Built-in Audio:"]);
        let phys = ports[..2].to_vec();
        assert_eq!(
            pick_playback(&ports, &phys, Some("Built-in Audio:")),
            vec!["Built-in Audio:playback_FL"]
        );
        assert_eq!(pick_playback(&ports, &phys, Some("gone:")), phys);
        assert_eq!(pick_playback(&ports, &phys, None), phys);
        assert!(looks_like_alsa("default"));
        assert!(looks_like_alsa("plughw:1,0"));
        assert!(!looks_like_alsa("system:"));
        let o = Options {
            device: Some("system:".into()),
            ..Options::instrument("x")
        };
        let env = std::env::var("NIRUMASTERLAB_ALSA_DEVICE").unwrap_or_default();
        if env.trim().is_empty() {
            assert_eq!(alsa_device(&o), "default");
        }
        let o = Options {
            device: Some("plughw:2,0".into()),
            ..Options::instrument("x")
        };
        assert_eq!(alsa_device(&o), "plughw:2,0");
        assert_eq!(Options::instrument("x").buffer_frames, Some(256));
        assert_eq!(Options::default().buffer_frames, None);
    }

    #[test]
    fn null_reports_buffer() {
        let (c, _p) = counter();
        let out = Output::open_backend(Backend::Null, &opts(48_000), Box::new(c)).unwrap();
        assert_eq!(out.buffer_frames(), 480);
    }

    #[test]
    fn alsa_null_device_small_buffer() {
        if AlsaApi::load().is_err() {
            return;
        }
        let (c, p) = counter();
        let o = Options {
            buffer_frames: Some(256),
            ..opts(48_000)
        };
        let Ok(out) = Output::open_alsa_device(&o, "null", Box::new(c)) else {
            return;
        };
        eprintln!(
            "ALSA null: period {} buffer {}",
            out.buffer_frames(),
            out.latency_frames()
        );
        assert!(out.buffer_frames() >= 32 && out.buffer_frames() <= 1024);
        std::thread::sleep(Duration::from_millis(100));
        drop(out);
        assert!(p.max_block.load(Ordering::Relaxed) <= 1024);
    }

    /// Only against a private PipeWire (see the crate docs): set
    /// NIRUIO_TEST_JACK=1 with XDG_RUNTIME_DIR pointing at it. Asks for 256
    /// frames and the "niruio-null:" client.
    #[test]
    fn jack_private_buffer_and_device() {
        if std::env::var("NIRUIO_TEST_JACK").as_deref() != Ok("1") {
            eprintln!("NIRUIO_TEST_JACK not set: skipped");
            return;
        }
        let devices = list_devices(&Options::instrument("niruio-test"));
        for d in &devices {
            eprintln!("device {:?} {} = {}", d.backend, d.id, d.name);
        }
        // PipeWire's libjack reads PIPEWIRE_LATENCY per process, at its
        // first client: request it before the stand-in sink opens.
        request_pipewire_latency(&Options::instrument("niruio-test"));
        // A stand-in playback device: a JACK client with two inputs.
        let (path, pw) = jack_candidates()[0];
        let api = JackApi::load(path, pw).unwrap();
        let sink = jack_open_client(api, &jack_client_name("niruio-sink")).unwrap();
        // SAFETY: a fresh client; closed at the end of the test.
        unsafe {
            for name in [c"in_1", c"in_2"] {
                let port = (api.port_register)(
                    sink,
                    name.as_ptr(),
                    JACK_DEFAULT_AUDIO_TYPE.as_ptr(),
                    JACK_PORT_IS_INPUT,
                    0,
                );
                assert!(!port.is_null());
            }
            assert_eq!((api.activate)(sink), 0);
        }
        let (c, p) = counter();
        let o = Options {
            backend: Backend::Jack,
            device: Some("niruio-sink:".into()),
            ..Options::instrument("niruio-test")
        };
        let out = Output::open(&o, Box::new(c)).unwrap();
        assert_eq!(out.backend_name(), "JACK (PipeWire)");
        std::thread::sleep(Duration::from_millis(
            std::env::var("NIRUIO_TEST_HOLD_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(400),
        ));
        eprintln!(
            "JACK: rate {} buffer {} latency {}",
            out.rate(),
            out.buffer_frames(),
            out.latency_frames()
        );
        eprintln!("connected to {:?}", out.connections());
        assert_eq!(out.buffer_frames(), 256, "PIPEWIRE_LATENCY honoured");
        assert!(
            out.connections() == vec!["niruio-sink:in_1", "niruio-sink:in_2"],
            "connected to the chosen device"
        );
        assert!(p.frames.load(Ordering::Relaxed) > 0, "the graph runs us");
        drop(out);
        // A second output in the same process asking for another size.
        let (c2, _p2) = counter();
        let o2 = Options {
            buffer_frames: Some(128),
            ..o.clone()
        };
        let out2 = Output::open(&o2, Box::new(c2)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        eprintln!("reopened asking 128: buffer {}", out2.buffer_frames());
        // 1.16.1: the block changes while it plays, without a reopen.
        for want in [128u32, 512, 256] {
            assert_eq!(out2.set_buffer_frames(want), Ok(true));
            let t = std::time::Instant::now();
            while out2.buffer_frames() != want && t.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(out2.buffer_frames(), want, "live buffer {want}");
        }
        assert!(out2.set_buffer_frames(300).is_err(), "not a power of two");
        drop(out2);
        // SAFETY: the sink client opened above, closed once.
        unsafe {
            (api.deactivate)(sink);
            (api.client_close)(sink);
        }
    }

    /// A source that overruns its period now and then (a heavy patch).
    struct Late {
        calls: u64,
        every: u64,
        sleep: Duration,
        late: Arc<AtomicU64>,
    }

    impl Source for Late {
        fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
            l.fill(0.0);
            r.fill(0.0);
            self.calls += 1;
            if self.calls > 20 && self.calls % self.every == 0 {
                self.late.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(self.sleep);
            }
        }
    }

    /// Only against a private PipeWire (see the crate docs). PipeWire's
    /// libjack did not report our own overruns through the xrun callback:
    /// the app showed 0 xruns while pw-top counted 54 errors. A callback
    /// that takes longer than its period counts now.
    #[test]
    fn jack_private_counts_our_own_overruns() {
        if std::env::var("NIRUIO_TEST_JACK").as_deref() != Ok("1") {
            eprintln!("NIRUIO_TEST_JACK not set: skipped");
            return;
        }
        let late = Arc::new(AtomicU64::new(0));
        let src = Late {
            calls: 0,
            every: 25,
            sleep: Duration::from_millis(30),
            late: late.clone(),
        };
        let o = Options {
            backend: Backend::Jack,
            buffer_frames: Some(256),
            ..Options::instrument("niruio-xrun")
        };
        let out = Output::open(&o, Box::new(src)).unwrap();
        std::thread::sleep(Duration::from_millis(2500));
        let (n, x) = (late.load(Ordering::Relaxed), out.xruns());
        eprintln!(
            "{} at {} frames: {n} late callbacks, {x} xruns counted",
            out.backend_name(),
            out.buffer_frames()
        );
        assert!(n >= 5, "{n} late callbacks");
        assert!(x >= n / 2 && x <= 3 * n, "{x} xruns for {n} late callbacks");
        drop(out);
    }

    /// Keeps the largest input value seen on each side and the frames.
    struct InputProbe {
        peak: [Arc<AtomicU32>; 2],
        frames: Arc<AtomicU64>,
        out: [f32; 2],
    }

    impl Source for InputProbe {
        fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
            l.fill(self.out[0]);
            r.fill(self.out[1]);
        }
        fn render_duplex(&mut self, input: (&[f32], &[f32]), l: &mut [f32], r: &mut [f32]) {
            assert_eq!(input.0.len(), l.len());
            assert_eq!(input.1.len(), r.len());
            for (k, side) in [input.0, input.1].into_iter().enumerate() {
                let p = side.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                self.peak[k].fetch_max(p.to_bits(), Ordering::Relaxed);
            }
            self.frames.fetch_add(l.len() as u64, Ordering::Relaxed);
            self.render(l, r);
        }
    }

    fn input_probe(out: [f32; 2]) -> (InputProbe, [Arc<AtomicU32>; 2], Arc<AtomicU64>) {
        let peak = [Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0))];
        let frames = Arc::new(AtomicU64::new(0));
        (
            InputProbe {
                peak: peak.clone(),
                frames: frames.clone(),
                out,
            },
            peak,
            frames,
        )
    }

    fn peak_of(p: &Arc<AtomicU32>) -> f32 {
        f32::from_bits(p.load(Ordering::Relaxed))
    }

    #[test]
    fn capture_modes_and_meter() {
        let a: Vec<f32> = vec![0.5; 300];
        let b: Vec<f32> = vec![-0.25; 300];
        for (mode, want) in [
            (CaptureMode::Stereo, [0.5, 0.25]),
            (CaptureMode::Mono, [0.125, 0.125]),
            (CaptureMode::Left, [0.5, 0.5]),
            (CaptureMode::Right, [0.25, 0.25]),
        ] {
            let stats = Stats::new(48_000, 0);
            let mut d = Duplex::new(mode);
            let (mut src, peak, frames) = input_probe([0.0; 2]);
            let mut l = vec![0.0f32; 300];
            let mut r = vec![0.0f32; 300];
            render_chunked(
                &mut src,
                &stats,
                Some((&a, &b)),
                Some(&mut d),
                &mut l,
                &mut r,
            );
            assert_eq!(frames.load(Ordering::Relaxed), 300);
            assert_eq!([peak_of(&peak[0]), peak_of(&peak[1])], want, "{mode:?}");
            let meter = f32::from_bits(stats.cap_peak.load(Ordering::Relaxed));
            assert_eq!(meter, want[0].max(want[1]));
            assert_eq!(stats.cap_active.load(Ordering::Relaxed), 1);
        }
        // Without capture the input is silence of the right length.
        let stats = Stats::new(48_000, 0);
        let (mut src, peak, frames) = input_probe([0.0; 2]);
        let mut l = vec![0.0f32; MAX_BLOCK + 10];
        let mut r = l.clone();
        render_chunked(&mut src, &stats, None, None, &mut l, &mut r);
        assert_eq!(frames.load(Ordering::Relaxed), (MAX_BLOCK + 10) as u64);
        assert_eq!(peak_of(&peak[0]), 0.0);
        assert_eq!(CaptureMode::parse(" Mono"), Some(CaptureMode::Mono));
        assert_eq!(CaptureMode::parse("r"), Some(CaptureMode::Right));
        assert_eq!(CaptureMode::Left.name(), "left");
        assert_eq!(CaptureMode::parse("x"), None);
    }

    #[test]
    fn capture_ring_primes_drops_and_recovers() {
        let stats = Stats::new(48_000, 0);
        stats.cap_alive.store(true, Ordering::Relaxed);
        let (mut prod, cons) = crate::ring::ring::<Frame>(1 << 15);
        let mut c = CaptureIn::new(cons, CaptureMode::Stereo, 256, 48_000);
        let target = c.target;
        assert_eq!(target, 2 * 256 + 480);
        let (mut src, peak, _) = input_probe([0.0; 2]);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        // Not enough queued: silence, nothing taken.
        assert!(prod.push_with(100, |_| [0.3, 0.3]));
        let before = crate::alloc_count::this_thread();
        c.render(&mut src, &stats, &mut l, &mut r);
        assert_eq!(crate::alloc_count::this_thread(), before, "no allocation");
        assert_eq!(peak_of(&peak[0]), 0.0);
        assert_eq!(c.cons.len(), 100);
        // Enough: it starts and reads in order.
        assert!(prod.push_with(target, |i| [i as f32 * 1e-4, 0.2]));
        c.render(&mut src, &stats, &mut l, &mut r);
        assert!(c.primed);
        // The 100 frames queued first come first.
        assert_eq!(peak_of(&peak[1]), 0.3);
        assert_eq!(c.cons.len(), 100 + target - 256);
        // Far ahead (a faster capture clock): drops back to the target.
        assert!(prod.push_with(4 * target, |_| [0.1, 0.1]));
        let xr = stats.cap_xruns.load(Ordering::Relaxed);
        c.render(&mut src, &stats, &mut l, &mut r);
        assert_eq!(stats.cap_xruns.load(Ordering::Relaxed), xr + 1);
        assert_eq!(c.cons.len(), target - 256);
        // Running dry: the rest is silence and it primes again.
        while !c.cons.is_empty() {
            c.render(&mut src, &stats, &mut l, &mut r);
        }
        assert!(!c.primed);
    }

    #[test]
    fn null_capture_test_tone() {
        std::env::set_var("NIRUIO_TEST_INPUT", "sine");
        let (src, peak, frames) = input_probe([0.0; 2]);
        let o = Options {
            capture: Some(Capture {
                device: None,
                mode: CaptureMode::Right,
            }),
            ..opts(48_000)
        };
        let out = Output::open_backend(Backend::Null, &o, Box::new(src)).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(out.has_capture());
        assert!(out.capture_alive());
        assert_eq!(out.capture_name(), "Test tone");
        let p = out.capture_peak();
        assert!(p > 0.09 && p <= 0.1001, "meter {p}");
        assert!(out.capture_activity() > 0);
        drop(out);
        assert!(frames.load(Ordering::Relaxed) > 0);
        assert!(peak_of(&peak[0]) > 0.09, "the tone arrives");
        // Without capture nothing changes.
        let (c, _p) = counter();
        let out = Output::open_backend(Backend::Null, &opts(48_000), Box::new(c)).unwrap();
        assert!(!out.has_capture());
        assert!(!out.capture_alive());
        assert_eq!(out.capture_name(), "");
    }

    #[test]
    fn alsa_null_capture() {
        if AlsaApi::load().is_err() {
            return;
        }
        let (src, _peak, frames) = input_probe([0.0; 2]);
        let o = Options {
            capture: Some(Capture {
                device: Some("null".into()),
                mode: CaptureMode::Stereo,
            }),
            ..opts(48_000)
        };
        let Ok(out) = Output::open_alsa_device(&o, "null", Box::new(src)) else {
            eprintln!("ALSA null device not usable: skipped");
            return;
        };
        let t = Instant::now();
        while !out.capture_alive() && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        eprintln!(
            "ALSA null capture: alive {} name {}",
            out.capture_alive(),
            out.capture_name()
        );
        assert_eq!(out.capture_name(), "ALSA null");
        std::thread::sleep(Duration::from_millis(200));
        let t = Instant::now();
        drop(out);
        assert!(t.elapsed() < Duration::from_secs(2), "close was slow");
        assert!(frames.load(Ordering::Relaxed) > 0);
        // A capture device that is not there never stops the output.
        let (src, _p, frames) = input_probe([0.0; 2]);
        let o = Options {
            capture: Some(Capture {
                device: Some("niruio_no_such_capture".into()),
                mode: CaptureMode::Stereo,
            }),
            ..opts(48_000)
        };
        let out = Output::open_alsa_device(&o, "null", Box::new(src)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!out.capture_alive());
        assert!(out.alive());
        drop(out);
        assert!(frames.load(Ordering::Relaxed) > 0, "output kept running");
    }

    #[test]
    fn capture_device_lists_parse() {
        let cards = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n 1 [U192k          ]: USB-Audio - UMC1820\n";
        let pcm = "00-00: ALC892 Analog : ALC892 Analog : playback 1 : capture 1\n00-02: ALC892 Alt Analog : ALC892 Alt Analog : capture 1\n00-03: HDMI 0 : HDMI 0 : playback 1\n01-00: USB Audio : USB Audio : playback 1 : capture 1\n";
        let d = alsa_pcms(cards, pcm, "capture");
        let ids: Vec<&str> = d.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, vec!["plughw:0,0", "plughw:0,2", "plughw:1,0"]);
        assert_eq!(d[1].name, "HDA Intel PCH: ALC892 Alt Analog (ALSA)");
        assert_eq!(alsa_devices(cards, pcm).len(), 3);
        let c = Capture {
            device: Some("system:".into()),
            mode: CaptureMode::Stereo,
        };
        let env = std::env::var("NIRUIO_ALSA_CAPTURE_DEVICE").unwrap_or_default();
        if env.trim().is_empty() {
            assert_eq!(alsa_capture_device(&c), "default");
            assert_eq!(alsa_capture_device(&Capture::default()), "default");
        }
        let c = Capture {
            device: Some("plughw:1,0".into()),
            mode: CaptureMode::Left,
        };
        assert_eq!(alsa_capture_device(&c), "plughw:1,0");
        // Null lists no capture device.
        let o = Options {
            backend: Backend::Null,
            ..Options::default()
        };
        assert!(list_capture_devices(&o).is_empty());
    }

    /// Only against a private PipeWire (see the crate docs). A feeder
    /// client plays a known signal; a duplex output captures it from the
    /// feeder's ports, loses it when the feeder goes, and gets it back
    /// with `reconnect_capture` when the feeder returns.
    #[test]
    fn jack_private_duplex() {
        if std::env::var("NIRUIO_TEST_JACK").as_deref() != Ok("1") {
            eprintln!("NIRUIO_TEST_JACK not set: skipped");
            return;
        }
        let feeder_opts = Options {
            backend: Backend::Jack,
            ..Options::instrument("niruio-feeder")
        };
        let (feed, _, _) = input_probe([0.25, 0.5]);
        let feeder = Output::open(&feeder_opts, Box::new(feed)).unwrap();
        let devices = list_capture_devices(&Options::instrument("niruio-test"));
        for d in &devices {
            eprintln!("capture device {:?} {} = {}", d.backend, d.id, d.name);
        }
        let (src, peak, frames) = input_probe([0.0; 2]);
        let o = Options {
            backend: Backend::Jack,
            capture: Some(Capture {
                device: Some("niruio-feeder:".into()),
                mode: CaptureMode::Stereo,
            }),
            ..Options::instrument("niruio-duplex")
        };
        let out = Output::open(&o, Box::new(src)).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        eprintln!("duplex capture: {}", out.capture_name());
        assert_eq!(
            out.capture_connections(),
            vec!["niruio-feeder:out_l", "niruio-feeder:out_r"]
        );
        assert!(out.capture_alive());
        assert!(frames.load(Ordering::Relaxed) > 0);
        assert_eq!(peak_of(&peak[0]), 0.25, "left arrives");
        assert_eq!(peak_of(&peak[1]), 0.5, "right arrives");
        assert!((out.capture_peak() - 0.5).abs() < 1e-6);
        // The feeder goes away: the input is silence, the output runs on.
        drop(feeder);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!out.capture_alive(), "no connection left");
        assert!(out.alive());
        peak[0].store(0, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(peak_of(&peak[0]), 0.0);
        // It comes back: reconnect.
        let (feed, _, _) = input_probe([0.125, 0.5]);
        let feeder = Output::open(&feeder_opts, Box::new(feed)).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(out.reconnect_capture(Some("niruio-feeder:")));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(peak_of(&peak[0]), 0.125, "the input is back");
        drop(out);
        drop(feeder);
    }

    #[test]
    fn parse_backend_and_names() {
        assert_eq!(Backend::parse("JACK"), Some(Backend::Jack));
        assert_eq!(Backend::parse(" alsa "), Some(Backend::Alsa));
        assert_eq!(Backend::parse("null"), Some(Backend::Null));
        assert_eq!(Backend::parse("auto"), Some(Backend::Auto));
        assert_eq!(Backend::parse("pulse"), None);
        assert_eq!(jack_client_name("").to_str().unwrap(), "NIRUMASTERLAB");
        assert_eq!(jack_client_name(&"x".repeat(100)).as_bytes().len(), 63);
        assert!(jack_candidates().last().unwrap().0 == "libjack.so.0");
    }
}
