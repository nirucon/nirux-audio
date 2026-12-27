//! 1.9.0 hw: hardware inserts. A track's (a bus's, the master's) sound
//! goes out of the audio interface into real hardware (outboard, pedals)
//! and comes back in, inside the effects chain like any plugin.
//!
//! * The insert is a slot with the plugin slug [`SLUG`]; its settings
//!   ([`HwInsert`]: the output and input channels, SEND, RETURN, MIX,
//!   PHASE, the last PING) are the slot's state text (JSON), so undo,
//!   copy, strips and the project file treat it as any other insert.
//! * The audio thread's half is [`HwSlot`]: it writes the send into its
//!   own buffers (the engine copies them to the device's hardware send
//!   ports, `niruio::multi::HW_SENDS`), reads the return from the
//!   device inputs, delays the dry sound by the round trip so MIX lines
//!   up, and watches the return for feedback ([`Guard`]).
//! * The control thread talks to it through [`HwCtl`] (atomics only): the
//!   settings, whether the device has the channels (`enabled`), the
//!   latency it reports to the plugin delay compensation, PING requests
//!   and results, and why the safety muted it.
//! * PING plays the latency click train (`devices::click_positions`) out
//!   and records the return; [`analyze_ping`] finds the round trip of the
//!   whole train and checks that every click agrees with it.
use crate::devices::{click_positions, click_shape, find_delay, CLICK_LEN, MAX_ROUND_TRIP};
use crate::plugins::{Entry, Slot};
use niruaudio::plugin::{Note, Transport};
use niruaudio::shared::Shared;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// The slot's plugin slug.
pub const SLUG: &str = "hwinsert";
/// Its name on the chips.
pub const NAME: &str = "HARDWARE INSERT";

/// The longest dry delay (frames): a round trip of 0.5 s at 96 kHz fits.
pub const DRY_MAX: usize = 1 << 16;
/// The safety: a return above this (after RETURN, dBFS) for
/// [`OVER_WINDOWS`] windows in a row mutes the insert.
pub const OVER_DB: f32 = 6.0;
/// Windows of [`WINDOW_SECS`] the return may stay over [`OVER_DB`] or
/// clip at the input.
pub const OVER_WINDOWS: u32 = 5;
/// The safety's window (seconds).
pub const WINDOW_SECS: f32 = 0.01;
/// A runaway: the return rises by at least this much per window ...
pub const RISE_DB: f32 = 3.0;
/// ... for this many windows in a row, while the send rises by less than
/// [`SEND_RISE_DB`] per window and the return is above [`RISE_FLOOR_DB`].
pub const RISE_WINDOWS: u32 = 8;
pub const SEND_RISE_DB: f32 = 1.0;
pub const RISE_FLOOR_DB: f32 = -40.0;
/// An input sample this close to full scale counts as clipping.
pub const CLIP: f32 = 0.995;

/// A channel number that is not used (a mono insert's right side).
const NONE: u32 = u32::MAX;

/// The last PING of an insert: the round trip and what it was measured
/// with (a change of device, rate or buffer makes it stale).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ping {
    /// The round trip in frames (out of the send, back in at the return).
    pub frames: u32,
    /// The device id it was measured on.
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub rate: u32,
    #[serde(default)]
    pub buffer: u32,
}

/// A hardware insert's settings (the slot's state text, as JSON).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HwInsert {
    /// The device output channel (0-based; a stereo insert also uses the
    /// next one).
    pub out: u32,
    /// The device input channel the return comes in on (0-based; stereo:
    /// and the next one).
    pub input: u32,
    pub stereo: bool,
    /// The level sent out (dB).
    pub send_db: f32,
    /// The level the return gets (dB).
    pub return_db: f32,
    /// The hardware's share (0 dry, 1 only the hardware).
    pub mix: f32,
    /// The return's polarity is flipped.
    pub flip: bool,
    /// What is connected ("1176", "PEDALS"): shown on the chip.
    pub name: String,
    pub ping: Option<Ping>,
}

impl Default for HwInsert {
    fn default() -> Self {
        HwInsert {
            out: 2,
            input: 2,
            stereo: false,
            send_db: 0.0,
            return_db: 0.0,
            mix: 1.0,
            flip: false,
            name: String::new(),
            ping: None,
        }
    }
}

/// The send level's range (dB).
pub const SEND_RANGE: (f32, f32) = (-60.0, 12.0);
/// The return level's range (dB).
pub const RETURN_RANGE: (f32, f32) = (-60.0, 24.0);

impl HwInsert {
    /// The settings of a state text (empty or unreadable: the defaults).
    pub fn parse(state: &str) -> HwInsert {
        serde_json::from_str::<HwInsert>(state)
            .map(|h| h.clamped())
            .unwrap_or_default()
    }

    /// The state text.
    pub fn to_state(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Every value inside its range.
    pub fn clamped(mut self) -> HwInsert {
        self.send_db = self.send_db.clamp(SEND_RANGE.0, SEND_RANGE.1);
        self.return_db = self.return_db.clamp(RETURN_RANGE.0, RETURN_RANGE.1);
        self.mix = if self.mix.is_finite() {
            self.mix.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.out = self.out.min(niruio::multi::HW_SENDS as u32 - 1);
        self.input = self.input.min(niruio::multi::MAX_INPUTS as u32 - 1);
        self.name = self.name.chars().take(24).collect();
        self
    }

    /// The output channels (0-based).
    pub fn outs(&self) -> Vec<u32> {
        if self.stereo {
            vec![self.out, self.out + 1]
        } else {
            vec![self.out]
        }
    }

    /// The input channels (0-based).
    pub fn ins(&self) -> Vec<u32> {
        if self.stereo {
            vec![self.input, self.input + 1]
        } else {
            vec![self.input]
        }
    }

    /// "OUT 3/4 > IN 3/4", "OUT 5 > IN 2" (channel numbers from 1).
    pub fn route_label(&self) -> String {
        let ch = |a: u32| {
            if self.stereo {
                format!("{}/{}", a + 1, a + 2)
            } else {
                format!("{}", a + 1)
            }
        };
        format!("OUT {} > IN {}", ch(self.out), ch(self.input))
    }

    /// The chip's short name: what is connected, else "HW 3/4".
    pub fn chip(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_uppercase();
        }
        if self.stereo {
            format!("HW {}/{}", self.out + 1, self.out + 2)
        } else {
            format!("HW {}", self.out + 1)
        }
    }

    /// Whether the ping was taken with this device, rate and buffer.
    pub fn ping_fresh(&self, device: &str, rate: u32, buffer: u32) -> bool {
        self.ping
            .as_ref()
            .is_some_and(|p| p.device == device && p.rate == rate && p.buffer == buffer)
    }
}

/// What the device offers a hardware insert.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceIo {
    /// The device id ("UMC1820", a JACK client name; "null").
    pub device: String,
    pub rate: u32,
    pub buffer: u32,
    /// Its output and input channels.
    pub outputs: usize,
    pub inputs: usize,
    /// It has hardware send ports (JACK).
    pub sends: bool,
    /// Output channels used by something else: (channel, by what).
    pub taken: Vec<(u32, String)>,
    /// The round trip to use for an insert that was not pinged here
    /// (the measured one, else what the device reports).
    pub estimate: u32,
}

/// An insert as the engine runs it (`Host::hw_env`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HwRun {
    pub enabled: bool,
    pub latency: u32,
}

/// Whether insert `h` can run on `dev` (Err: why not, in a few words).
pub fn check(h: &HwInsert, dev: &DeviceIo) -> Result<(), String> {
    if !dev.sends {
        return Err("needs a JACK (PipeWire) device".into());
    }
    for o in h.outs() {
        if o as usize >= dev.outputs {
            return Err(format!("this device has no OUT {}", o + 1));
        }
        if o < 2 {
            return Err("OUT 1/2 are the main outputs".into());
        }
        if let Some((_, by)) = dev.taken.iter().find(|(c, _)| *c == o) {
            return Err(format!("OUT {} is used by {by}", o + 1));
        }
    }
    for i in h.ins() {
        if i as usize >= dev.inputs {
            return Err(format!("this device has no IN {}", i + 1));
        }
    }
    Ok(())
}

/// The latency insert `h` reports on `dev`: its ping when it was taken
/// there, else the device's estimate.
pub fn latency_on(h: &HwInsert, dev: &DeviceIo) -> u32 {
    match &h.ping {
        Some(p) if h.ping_fresh(&dev.device, dev.rate, dev.buffer) => p.frames,
        _ => dev.estimate,
    }
}

/// Why the safety muted an insert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Muted {
    /// The return stayed above +6 dBFS.
    Level,
    /// The return kept rising on its own (feedback).
    Runaway,
    /// The return clipped at the input.
    Clip,
}

impl Muted {
    fn code(self) -> u8 {
        match self {
            Muted::Level => 1,
            Muted::Runaway => 2,
            Muted::Clip => 3,
        }
    }

    fn of(code: u8) -> Option<Muted> {
        match code {
            1 => Some(Muted::Level),
            2 => Some(Muted::Runaway),
            3 => Some(Muted::Clip),
            _ => None,
        }
    }

    /// Why, for the chip's tooltip and the status line.
    pub fn why(self) -> &'static str {
        match self {
            Muted::Level => "the return stayed above +6 dBFS (feedback?)",
            Muted::Runaway => "the return kept rising on its own (feedback)",
            Muted::Clip => "the return clipped at the input",
        }
    }
}

/// A PING's state (`HwCtl::ping`).
pub const PING_IDLE: u8 = 0;
pub const PING_ASKED: u8 = 1;
pub const PING_RUNNING: u8 = 2;
pub const PING_DONE: u8 = 3;

/// What PING records: the click train out, what came back.
pub struct PingBuf {
    pub train: Vec<f32>,
    pub got: Vec<f32>,
    pub pos: usize,
    pub positions: Vec<usize>,
    pub max_lag: usize,
}

impl PingBuf {
    /// A ping at `rate` (made on the control thread).
    pub fn new(rate: u32) -> PingBuf {
        let positions = click_positions(rate);
        let max_lag = (rate as f64 * MAX_ROUND_TRIP) as usize;
        let last = positions.last().copied().unwrap_or(0) + CLICK_LEN;
        let mut train = vec![0.0f32; last];
        let shape = click_shape();
        for &p in &positions {
            train[p..p + CLICK_LEN].copy_from_slice(&shape);
        }
        PingBuf {
            got: vec![0.0; last + max_lag + CLICK_LEN],
            train,
            pos: 0,
            positions,
            max_lag,
        }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.got.len()
    }
}

/// Why a PING found no round trip.
#[derive(Clone, Debug, PartialEq)]
pub enum PingFail {
    /// Nothing came back (no cable, the hardware off, the return silent).
    Silent,
    /// No clear lag (too much noise, or the hardware smears the clicks).
    Unclear,
    /// The clicks disagree (a dropout, a delay pedal's repeats).
    Disagree(Vec<u32>),
    /// The return clipped.
    Clipped,
}

impl PingFail {
    pub fn why(&self) -> String {
        match self {
            PingFail::Silent => {
                "nothing came back: check the cables and that the hardware is on".into()
            }
            PingFail::Unclear => "no clear click came back (noise, or the hardware smears it: \
                 lower its mix or bypass it on the unit and PING again)"
                .into(),
            PingFail::Disagree(v) => format!(
                "the clicks came back at different times ({}): a dropout or repeats; PING again",
                v.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            PingFail::Clipped => "the return clipped: lower SEND or the unit's output".into(),
        }
    }
}

/// The round trip of a PING: the train's best lag, checked against each
/// click on its own (every click within one frame of it).
pub fn analyze_ping(b: &PingBuf) -> Result<u32, PingFail> {
    let peak = b.got.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak < 1e-4 {
        return Err(PingFail::Silent);
    }
    if peak >= CLIP {
        return Err(PingFail::Clipped);
    }
    let lag = find_delay(&b.positions, &b.got, b.max_lag).ok_or(PingFail::Unclear)?;
    // Each click alone, near the train's lag.
    let shape = click_shape();
    let near = 3 * CLICK_LEN;
    let mut each = Vec::with_capacity(b.positions.len());
    for &p in &b.positions {
        let lo = (lag as usize).saturating_sub(near);
        let hi = (lag as usize + near).min(b.max_lag);
        let mut best = (lo, -1.0f32);
        for l in lo..=hi {
            let mut s = 0.0f32;
            for (i, c) in shape.iter().enumerate() {
                s += c * b.got.get(p + l + i).copied().unwrap_or(0.0);
            }
            if s.abs() > best.1 {
                best = (l, s.abs());
            }
        }
        each.push(best.0 as u32);
    }
    if each.iter().any(|&l| l.abs_diff(lag) > 1) {
        return Err(PingFail::Disagree(each));
    }
    Ok(lag)
}

/// The control thread's link to one insert on the audio thread.
pub struct HwCtl {
    /// The device has the channels and the insert plays (else it passes
    /// the dry sound through, undelayed).
    pub enabled: AtomicBool,
    /// Output and input channels (`NONE` for a mono insert's right).
    pub out_l: AtomicU32,
    pub out_r: AtomicU32,
    pub in_l: AtomicU32,
    pub in_r: AtomicU32,
    /// Gains (f32 bits): send, return (with the polarity), mix.
    pub send: AtomicU32,
    pub ret: AtomicU32,
    pub mix: AtomicU32,
    /// The latency it reports (and delays the dry sound by).
    pub latency: AtomicU32,
    /// Why the safety muted it (0: it did not).
    pub muted: AtomicU8,
    /// Set by the control thread: the safety may play again.
    pub rearm: AtomicBool,
    /// PING_IDLE, PING_ASKED, PING_RUNNING, PING_DONE.
    pub ping: AtomicU8,
    pub ping_buf: Mutex<Option<Box<PingBuf>>>,
    /// Peaks since the control thread last read them (f32 bits): the
    /// send and the return.
    pub peak_send: AtomicU32,
    pub peak_ret: AtomicU32,
    /// The running PING buffer is a CAPTURE (`crate::capture`), and how
    /// far it played (frames).
    pub capturing: AtomicBool,
    pub ping_pos: std::sync::atomic::AtomicUsize,
}

impl Default for HwCtl {
    fn default() -> Self {
        HwCtl {
            enabled: AtomicBool::new(false),
            out_l: AtomicU32::new(NONE),
            out_r: AtomicU32::new(NONE),
            in_l: AtomicU32::new(NONE),
            in_r: AtomicU32::new(NONE),
            send: AtomicU32::new(1.0f32.to_bits()),
            ret: AtomicU32::new(1.0f32.to_bits()),
            mix: AtomicU32::new(1.0f32.to_bits()),
            latency: AtomicU32::new(0),
            muted: AtomicU8::new(0),
            rearm: AtomicBool::new(false),
            ping: AtomicU8::new(PING_IDLE),
            ping_buf: Mutex::new(None),
            peak_send: AtomicU32::new(0),
            peak_ret: AtomicU32::new(0),
            capturing: AtomicBool::new(false),
            ping_pos: Default::default(),
        }
    }
}

fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

impl HwCtl {
    /// Take `h`'s settings, on or off, reporting `latency`.
    pub fn apply(&self, h: &HwInsert, enabled: bool, latency: u32) {
        let r = Ordering::Relaxed;
        self.out_l.store(h.out, r);
        self.out_r.store(if h.stereo { h.out + 1 } else { NONE }, r);
        self.in_l.store(h.input, r);
        self.in_r
            .store(if h.stereo { h.input + 1 } else { NONE }, r);
        self.send.store(db(h.send_db).to_bits(), r);
        let s = if h.flip { -1.0 } else { 1.0 };
        self.ret.store((s * db(h.return_db)).to_bits(), r);
        self.mix.store(h.mix.clamp(0.0, 1.0).to_bits(), r);
        self.latency.store(
            if enabled {
                latency.min(DRY_MAX as u32 - 1)
            } else {
                0
            },
            r,
        );
        self.enabled.store(enabled, Ordering::Release);
    }

    /// Why the safety muted it.
    pub fn muted(&self) -> Option<Muted> {
        Muted::of(self.muted.load(Ordering::Relaxed))
    }

    /// Start a PING at `rate` (false: one runs already, or it is off).
    pub fn ask_ping(&self, rate: u32) -> bool {
        self.ask(Box::new(PingBuf::new(rate)), false)
    }

    /// Play `buf` out and record the return (a PING, or a CAPTURE).
    pub fn ask(&self, buf: Box<PingBuf>, capture: bool) -> bool {
        if !self.enabled.load(Ordering::Acquire) || self.ping.load(Ordering::Acquire) != PING_IDLE {
            return false;
        }
        match self.ping_buf.lock() {
            Ok(mut g) => *g = Some(buf),
            Err(_) => return false,
        }
        self.capturing.store(capture, Ordering::Release);
        self.ping_pos.store(0, Ordering::Relaxed);
        self.ping.store(PING_ASKED, Ordering::Release);
        true
    }

    /// A finished CAPTURE's buffer (None: none finished).
    pub fn take_capture(&self) -> Option<Box<PingBuf>> {
        if !self.capturing.load(Ordering::Acquire) || self.ping.load(Ordering::Acquire) != PING_DONE
        {
            return None;
        }
        let buf = self.ping_buf.lock().ok()?.take();
        self.capturing.store(false, Ordering::Release);
        self.ping.store(PING_IDLE, Ordering::Release);
        buf
    }

    /// A finished PING's result (None: none finished).
    pub fn take_ping(&self) -> Option<Result<u32, PingFail>> {
        if self.ping.load(Ordering::Acquire) != PING_DONE || self.capturing.load(Ordering::Acquire)
        {
            return None;
        }
        let buf = self.ping_buf.lock().ok()?.take();
        self.ping.store(PING_IDLE, Ordering::Release);
        Some(match buf {
            Some(b) => analyze_ping(&b),
            None => Err(PingFail::Silent),
        })
    }

    /// The peaks since the last call (send, return; linear).
    pub fn take_peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_send.swap(0, Ordering::Relaxed)),
            f32::from_bits(self.peak_ret.swap(0, Ordering::Relaxed)),
        )
    }
}

/// The feedback safety: windows of the return and the send.
#[derive(Clone, Debug)]
pub struct Guard {
    win: usize,
    n: usize,
    peak: f32,
    clips: usize,
    ms_ret: f64,
    ms_send: f64,
    last_ret: f32,
    last_send: f32,
    over: u32,
    clipped: u32,
    rise: u32,
}

impl Guard {
    pub fn new(rate: f32) -> Guard {
        Guard {
            win: ((rate * WINDOW_SECS) as usize).max(16),
            n: 0,
            peak: 0.0,
            clips: 0,
            ms_ret: 0.0,
            ms_send: 0.0,
            last_ret: -200.0,
            last_send: -200.0,
            over: 0,
            clipped: 0,
            rise: 0,
        }
    }

    pub fn reset(&mut self) {
        let win = self.win;
        *self = Guard::new(1.0);
        self.win = win;
    }

    /// One frame: the raw input (largest of the return channels), the
    /// return after its gain, the send. Some at the end of a window that
    /// makes it mute.
    #[inline]
    pub fn push(&mut self, raw: f32, ret: f32, send: f32) -> Option<Muted> {
        self.peak = self.peak.max(ret.abs());
        if raw.abs() >= CLIP {
            self.clips += 1;
        }
        self.ms_ret += (ret as f64) * (ret as f64);
        self.ms_send += (send as f64) * (send as f64);
        self.n += 1;
        if self.n < self.win {
            return None;
        }
        let n = self.n as f64;
        let to_db = |ms: f64| (10.0 * (ms / n).max(1e-20).log10()) as f32;
        let (r, s) = (to_db(self.ms_ret), to_db(self.ms_send));
        let over = self.peak > db(OVER_DB);
        let clipping = self.clips * 2 >= self.n;
        let rising =
            r - self.last_ret >= RISE_DB && s - self.last_send < SEND_RISE_DB && r > RISE_FLOOR_DB;
        self.over = if over { self.over + 1 } else { 0 };
        self.clipped = if clipping { self.clipped + 1 } else { 0 };
        self.rise = if rising { self.rise + 1 } else { 0 };
        self.last_ret = r;
        self.last_send = s;
        self.n = 0;
        self.peak = 0.0;
        self.clips = 0;
        self.ms_ret = 0.0;
        self.ms_send = 0.0;
        if self.over >= OVER_WINDOWS {
            Some(Muted::Level)
        } else if self.rise >= RISE_WINDOWS {
            Some(Muted::Runaway)
        } else if self.clipped >= OVER_WINDOWS {
            Some(Muted::Clip)
        } else {
            None
        }
    }
}

/// The audio thread's hardware insert.
pub struct HwSlot {
    entry: &'static Entry,
    shared: Arc<Shared>,
    pub ctl: Arc<HwCtl>,
    rate: f32,
    /// This slice's send (left, right) and its length (0: it did not run).
    send_l: Vec<f32>,
    send_r: Vec<f32>,
    sent: usize,
    /// The dry sound's delay line, the delay now and a crossfade from
    /// the old one (frames left, from; as long as the tracks' delay
    /// compensation crossfades, `rt::PDC_XF`).
    dl: Vec<f32>,
    dr: Vec<f32>,
    dpos: usize,
    dcur: usize,
    xf_from: usize,
    xf_left: usize,
    xf_len: usize,
    /// Smoothed gains.
    g_send: f32,
    g_ret: f32,
    g_mix: f32,
    guard: Guard,
    ping: Option<Box<PingBuf>>,
    sounding: bool,
}

impl HwSlot {
    pub fn new(entry: &'static Entry, shared: Arc<Shared>, rate: f32, max_block: usize) -> HwSlot {
        let n = max_block.max(crate::engine::program::BLOCK);
        HwSlot {
            entry,
            shared,
            ctl: Arc::new(HwCtl::default()),
            rate,
            send_l: vec![0.0; n],
            send_r: vec![0.0; n],
            sent: 0,
            dl: vec![0.0; DRY_MAX],
            dr: vec![0.0; DRY_MAX],
            dpos: 0,
            dcur: 0,
            xf_from: 0,
            xf_left: 0,
            xf_len: crate::engine::rt::PDC_XF,
            g_send: -1.0,
            g_ret: -1.0,
            g_mix: -1.0,
            guard: Guard::new(rate),
            ping: None,
            sounding: false,
        }
    }

    /// Process `l`, `r` in place: `ins` are the device inputs of this
    /// slice (empty offline: the dry sound passes).
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], ins: &[&[f32]], transport: Transport) {
        let n = l.len().min(r.len()).min(self.send_l.len());
        let c = &*self.ctl;
        let rl = Ordering::Relaxed;
        let on = c.enabled.load(Ordering::Acquire) && !transport.offline;
        // The dry delay follows the latency (crossfaded).
        let want = (c.latency.load(rl) as usize).min(DRY_MAX - 1);
        if want != self.dcur {
            self.xf_from = self.dcur;
            self.xf_left = self.xf_len;
            self.dcur = want;
        }
        let mut dry_peak = 0.0f32;
        for k in 0..n {
            let w = self.dpos;
            self.dl[w] = l[k];
            self.dr[w] = r[k];
            let at = |d: usize| (w + DRY_MAX - d) & (DRY_MAX - 1);
            let (mut a, mut b) = (self.dl[at(self.dcur)], self.dr[at(self.dcur)]);
            if self.xf_left > 0 {
                let f = self.xf_left as f32 / self.xf_len as f32;
                let (oa, ob) = (self.dl[at(self.xf_from)], self.dr[at(self.xf_from)]);
                a = a * (1.0 - f) + oa * f;
                b = b * (1.0 - f) + ob * f;
                self.xf_left -= 1;
            }
            dry_peak = dry_peak.max(l[k].abs()).max(r[k].abs());
            // Keep the undelayed sound in the send buffers for now.
            self.send_l[k] = l[k];
            self.send_r[k] = r[k];
            l[k] = a;
            r[k] = b;
            self.dpos = (w + 1) & (DRY_MAX - 1);
        }
        if !on {
            // Off: the dry sound, undelayed when nothing is reported
            // (latency 0), and nothing goes out.
            self.sent = 0;
            self.sounding = dry_peak > 0.0;
            return;
        }
        if c.rearm.swap(false, Ordering::AcqRel) {
            c.muted.store(0, rl);
            self.guard.reset();
        }
        let muted = c.muted.load(rl) != 0;
        // PING: the click train out instead of the send, the return kept.
        if self.ping.is_none() && c.ping.load(Ordering::Acquire) == PING_ASKED {
            if let Ok(mut g) = c.ping_buf.try_lock() {
                if let Some(b) = g.take() {
                    self.ping = Some(b);
                    c.ping.store(PING_RUNNING, Ordering::Release);
                }
            }
        }
        let gs = f32::from_bits(c.send.load(rl));
        let gr = f32::from_bits(c.ret.load(rl));
        let gm = f32::from_bits(c.mix.load(rl));
        let stereo = c.out_r.load(rl) != NONE;
        let input = |ch: u32| -> &[f32] {
            if ch == NONE {
                &[]
            } else {
                ins.get(ch as usize).copied().unwrap_or(&[])
            }
        };
        let (il, ir) = (input(c.in_l.load(rl)), input(c.in_r.load(rl)));
        let ir = if stereo { ir } else { il };
        let start = |g: f32, t: f32| if g < 0.0 { t } else { g };
        let (s0, r0, m0) = (
            start(self.g_send, gs),
            start(self.g_ret, gr),
            start(self.g_mix, gm),
        );
        let inv = 1.0 / n.max(1) as f32;
        let (mut pk_s, mut pk_r) = (0.0f32, 0.0f32);
        let mut trip: Option<Muted> = None;
        for k in 0..n {
            let f = (k + 1) as f32 * inv;
            let (g_s, g_r, g_m) = (s0 + (gs - s0) * f, r0 + (gr - r0) * f, m0 + (gm - m0) * f);
            let (x, y) = (self.send_l[k], self.send_r[k]);
            let (mut sl, mut sr) = if stereo {
                (x * g_s, y * g_s)
            } else {
                let m = 0.5 * (x + y) * g_s;
                (m, 0.0)
            };
            let (a, b) = (
                il.get(k).copied().unwrap_or(0.0),
                ir.get(k).copied().unwrap_or(0.0),
            );
            if let Some(p) = self.ping.as_deref_mut() {
                let t = p.train.get(p.pos).copied().unwrap_or(0.0) * g_s;
                sl = t;
                sr = if stereo { t } else { 0.0 };
                if let Some(g) = p.got.get_mut(p.pos) {
                    *g = a;
                }
                p.pos += 1;
            }
            let (wa, wb) = (a * g_r, b * g_r);
            if self.ping.is_none() && trip.is_none() && !muted {
                trip = self.guard.push(
                    a.abs().max(b.abs()),
                    wa.abs().max(wb.abs()),
                    sl.abs().max(sr.abs()),
                );
            }
            let mute = muted || trip.is_some() || self.ping.is_some();
            if mute {
                // The dry sound only (delayed as the mix would be).
                sl = if self.ping.is_some() { sl } else { 0.0 };
                sr = if self.ping.is_some() { sr } else { 0.0 };
            } else {
                l[k] = l[k] * (1.0 - g_m) + wa * g_m;
                r[k] = r[k] * (1.0 - g_m) + wb * g_m;
            }
            pk_s = pk_s.max(sl.abs()).max(sr.abs());
            pk_r = pk_r.max(wa.abs()).max(wb.abs());
            self.send_l[k] = sl;
            self.send_r[k] = sr;
        }
        if let Some(m) = trip {
            c.muted.store(m.code(), rl);
        }
        if let Some(p) = self.ping.as_ref() {
            c.ping_pos.store(p.pos, rl);
        }
        if self.ping.as_ref().is_some_and(|p| p.done()) {
            if let (Some(b), Ok(mut g)) = (self.ping.take(), c.ping_buf.try_lock()) {
                *g = Some(b);
            }
            c.ping.store(PING_DONE, Ordering::Release);
        }
        self.g_send = gs;
        self.g_ret = gr;
        self.g_mix = gm;
        c.peak_send.fetch_max(pk_s.to_bits(), rl);
        c.peak_ret.fetch_max(pk_r.to_bits(), rl);
        self.sent = n;
        self.sounding = true;
    }

    /// Copy this slice's send into the device's hardware sends at `at`
    /// (once: a slice it did not run in sends nothing).
    pub fn write_sends(&mut self, hw: &mut niruio::multi::Hw, at: usize) {
        let n = std::mem::take(&mut self.sent);
        if n == 0 {
            return;
        }
        let c = &*self.ctl;
        let rl = Ordering::Relaxed;
        for (ch, buf) in [
            (c.out_l.load(rl), &self.send_l),
            (c.out_r.load(rl), &self.send_r),
        ] {
            if ch == NONE {
                continue;
            }
            if let Some(Some(o)) = hw.get_mut(ch as usize) {
                let end = (at + n).min(o.len());
                for (d, s) in o[at.min(end)..end].iter_mut().zip(buf.iter()) {
                    *d += *s;
                }
            }
        }
    }

    /// This slice's send (tests): left, right.
    pub fn sends(&self) -> (&[f32], &[f32]) {
        (&self.send_l[..self.sent], &self.send_r[..self.sent])
    }
}

impl Slot for HwSlot {
    fn entry(&self) -> &'static Entry {
        self.entry
    }
    fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
    fn process(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        _notes: &[Note],
        transport: Transport,
        _events: &[(usize, usize, f32)],
    ) {
        self.run(l, r, &[], transport);
    }
    fn out_notes(&self) -> &[Note] {
        &[]
    }
    fn reset(&mut self) {
        self.dl.fill(0.0);
        self.dr.fill(0.0);
        self.guard.reset();
    }
    fn latency(&self) -> u32 {
        if self.ctl.enabled.load(Ordering::Acquire) {
            self.ctl.latency.load(Ordering::Relaxed)
        } else {
            0
        }
    }
    fn tail(&self) -> u32 {
        // Hardware may ring (a reverb unit): a second, as a reverb does.
        self.rate as u32
    }
    fn sounding(&self) -> bool {
        self.sounding
    }
    fn doze(&mut self, _playing: bool) -> bool {
        // Hardware is never asleep while it is on (it may ring or hum,
        // and a PING must run while stopped).
        !self.ctl.enabled.load(Ordering::Acquire)
    }
    fn hw(&mut self) -> Option<&mut HwSlot> {
        Some(self)
    }
    fn hw_ctl(&self) -> Option<Arc<HwCtl>> {
        Some(self.ctl.clone())
    }
}

/// The slots of `p` that are hardware inserts: (track id, 0 the master;
/// slot).
pub fn inserts(p: &crate::model::Project) -> Vec<(u32, &crate::model::Slot)> {
    let mut v = Vec::new();
    for t in &p.tracks {
        for s in t.fx.iter().filter(|s| s.plugin == SLUG) {
            v.push((t.id, s));
        }
    }
    for s in p.master.fx.iter().filter(|s| s.plugin == SLUG) {
        v.push((0, s));
    }
    v
}

/// Whether rendering `p` needs the hardware (an insert that is not
/// bypassed and is on, `on` by slot id): such a render runs in real time.
pub fn needs_hardware(p: &crate::model::Project, on: &[u32]) -> bool {
    inserts(p)
        .iter()
        .any(|(_, s)| !s.bypass && on.contains(&s.id))
}
