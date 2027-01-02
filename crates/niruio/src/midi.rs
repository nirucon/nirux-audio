//! MIDI input through the ALSA sequencer, with hot-plug.
//!
//! The ALSA sequencer is the one MIDI layer that is there on Arch, Debian
//! and Void alike: USB keyboards appear as sequencer clients through the
//! kernel, and PipeWire bridges its own MIDI to it. `libasound.so.2` is
//! loaded at run time (as for audio), so nothing is needed at build time.
//!
//! [`MidiIn::open`] makes a sequencer client with one input port. A reader
//! thread owns the sequencer handle: it polls its file descriptors, turns
//! sequencer events into plain MIDI bytes and pushes them, with the time
//! they arrived, into a lock-free ring that the audio thread drains with
//! [`MidiReader::pop`] (no allocation, lock or system call there).
//!
//! * **Ports.** [`MidiIn::ports`] lists the readable ports of other clients
//!   by their real names ("KeyStep 37 MIDI 1" of the client "Arturia
//!   KeyStep 37"), leaving out the System client, Midi Through, PipeWire's
//!   own bridge clients and this client.
//! * **Choice.** [`MidiIn::select`] takes [`Selection::Auto`] (every
//!   hardware keyboard or controller, joining when plugged in, never
//!   another program's or a virtual port), [`Selection::All`] (every
//!   port, new ones join by themselves) or [`Selection::Port`] with a port's
//!   [`MidiPort::key`] (or its bare name). The choice is kept by name, so
//!   it survives unplugging: the reader subscribes to System:Announce and
//!   rescans when a client or port comes or goes, and connects the chosen
//!   port again when it is back. [`MidiIn::generation`] changes whenever the
//!   list or the connections change, so a GUI knows when to redraw.
//! * **Activity.** Every note-on bumps a counter of its port (indexed by
//!   [`MidiPort::slot`], which stays the same for a port name while the
//!   `MidiIn` lives), so a GUI can blink a light per keyboard.
//! * **Events.** Note on/off, poly and channel aftertouch, control change,
//!   program change, pitch bend (and 14-bit controllers as their MSB CC),
//!   and the realtime clock bytes 0xF8, 0xFA, 0xFB and 0xFC. The channel is
//!   kept in the status byte: filtering by channel is the app's choice.

use crate::audio::Lib;
use crate::ring::{ring, Consumer, Producer};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_short, c_uint, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Ports that get their own activity counter (and slot). When every slot
/// has been given out, a new port takes the slot of the port that has been
/// gone the longest; only with more ports present at once do they share
/// the last one.
pub const MAX_SLOTS: usize = 64;
/// Events the ring holds before new ones are dropped (and counted).
const RING: usize = 4096;
/// The reader rescans this often even without announcements (ms).
const RESCAN_MS: c_int = 2000;

/// One MIDI message as it arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiEvent {
    /// Status byte and up to two data bytes.
    pub data: [u8; 3],
    /// Bytes used in `data` (1 to 3).
    pub len: u8,
    /// When it reached the sequencer: CLOCK_MONOTONIC in nanoseconds
    /// (the kernel's time stamp where the port has one, else when the
    /// reader received it).
    pub time_ns: u64,
    /// The source port's slot (`MidiPort::slot`), `u16::MAX` if unknown.
    pub port_index: u16,
}

/// A port that sends MIDI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiPort {
    pub client: i32,
    pub port: i32,
    /// The port's name, e.g. "KeyStep 37 MIDI 1".
    pub name: String,
    /// The client's name, e.g. "Arturia KeyStep 37".
    pub client_name: String,
    /// Index of its activity counter and `MidiEvent::port_index`.
    pub slot: u16,
    /// This client is subscribed to it now.
    pub connected: bool,
    /// A hardware device (a USB keyboard, a pad controller, an interface's
    /// MIDI port: a kernel client's hardware port), not another program's
    /// or a virtual port. True when the ALSA library cannot tell.
    pub hardware: bool,
}

impl MidiPort {
    /// The stable name to remember a choice by: "client: port".
    pub fn key(&self) -> String {
        format!("{}: {}", self.client_name, self.name)
    }

    /// A name for a picker: the port name, with the client's name in front
    /// when the port name does not already start with it.
    pub fn label(&self) -> String {
        if self.name.starts_with(&self.client_name) || self.client_name.is_empty() {
            self.name.clone()
        } else {
            self.key()
        }
    }

    fn matches(&self, want: &str) -> bool {
        self.key() == want || self.name == want
    }
}

/// Which ports to listen to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Every hardware port (keyboards and controllers, joining when they
    /// are plugged in), never another program's or a virtual port (since
    /// 0.30, the apps' default).
    Auto,
    /// Every port (new keyboards join by themselves).
    All,
    /// The port with this `MidiPort::key` (or bare name). It is connected
    /// whenever it exists.
    Port(String),
    /// No port.
    None,
}

impl Selection {
    /// "all", "none" or a port key: the text form an app can save.
    pub fn to_text(&self) -> String {
        match self {
            Selection::Auto => "auto".into(),
            Selection::All => "all".into(),
            Selection::None => "none".into(),
            Selection::Port(p) => p.clone(),
        }
    }

    pub fn from_text(s: &str) -> Selection {
        match s.trim() {
            "" | "auto" => Selection::Auto,
            "all" => Selection::All,
            "none" => Selection::None,
            p => Selection::Port(p.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// libasound sequencer API

type Seq = c_void;
type ClientInfo = c_void;
type PortInfo = c_void;

const SND_SEQ_OPEN_DUPLEX: c_int = 3;
const SND_SEQ_NONBLOCK: c_int = 1;
pub(crate) const CAP_READ: c_uint = 1 << 0;
pub(crate) const CAP_WRITE: c_uint = 1 << 1;
pub(crate) const CAP_SUBS_READ: c_uint = 1 << 5;
pub(crate) const CAP_SUBS_WRITE: c_uint = 1 << 6;
pub(crate) const CAP_NO_EXPORT: c_uint = 1 << 7;
pub(crate) const TYPE_MIDI_GENERIC: c_uint = 1 << 1;
pub(crate) const TYPE_APPLICATION: c_uint = 1 << 20;
/// `snd_seq_event_t.flags`: the time stamp is real time (seconds and
/// nanoseconds), not ticks.
const TIME_STAMP_REAL: u8 = 1;

const EV_NOTEON: u8 = 6;
const EV_NOTEOFF: u8 = 7;
const EV_KEYPRESS: u8 = 8;
const EV_CONTROLLER: u8 = 10;
const EV_PGMCHANGE: u8 = 11;
const EV_CHANPRESS: u8 = 12;
const EV_PITCHBEND: u8 = 13;
const EV_CONTROL14: u8 = 14;
const EV_SONGPOS: u8 = 20;
pub(crate) const EV_START: u8 = 30;
pub(crate) const EV_CONTINUE: u8 = 31;
pub(crate) const EV_STOP: u8 = 32;
pub(crate) const EV_CLOCK: u8 = 36;
const EV_CLIENT_START: u8 = 60;
const EV_PORT_CHANGE: u8 = 65;

/// `snd_seq_event_t` (28 bytes on every architecture).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct SeqEvent {
    pub type_: u8,
    pub flags: u8,
    pub tag: u8,
    pub queue: u8,
    pub time: [u32; 2],
    pub source: [u8; 2],
    pub dest: [u8; 2],
    /// The event's data union, read by type.
    pub data: [u8; 12],
}

#[derive(Clone, Copy)]
pub(crate) struct SeqApi {
    pub open: unsafe extern "C" fn(*mut *mut Seq, *const c_char, c_int, c_int) -> c_int,
    pub close: unsafe extern "C" fn(*mut Seq) -> c_int,
    pub set_client_name: unsafe extern "C" fn(*mut Seq, *const c_char) -> c_int,
    pub client_id: unsafe extern "C" fn(*mut Seq) -> c_int,
    pub create_simple_port: unsafe extern "C" fn(*mut Seq, *const c_char, c_uint, c_uint) -> c_int,
    pub connect_from: unsafe extern "C" fn(*mut Seq, c_int, c_int, c_int) -> c_int,
    pub disconnect_from: unsafe extern "C" fn(*mut Seq, c_int, c_int, c_int) -> c_int,
    /// Subscribe one of our ports to another client's port (MIDI clock
    /// out; optional).
    pub connect_to: Option<unsafe extern "C" fn(*mut Seq, c_int, c_int, c_int) -> c_int>,
    pub poll_count: unsafe extern "C" fn(*mut Seq, c_short) -> c_int,
    pub poll_descriptors:
        unsafe extern "C" fn(*mut Seq, *mut libc::pollfd, c_uint, c_short) -> c_int,
    pub event_input: unsafe extern "C" fn(*mut Seq, *mut *mut SeqEvent) -> c_int,
    /// What time stamps incoming events (all optional: without them the
    /// reader's own receive time is used).
    ts: Option<TsApi>,
    pub output_direct: Option<unsafe extern "C" fn(*mut Seq, *mut SeqEvent) -> c_int>,
    cinfo_malloc: unsafe extern "C" fn(*mut *mut ClientInfo) -> c_int,
    cinfo_free: unsafe extern "C" fn(*mut ClientInfo),
    cinfo_set_client: unsafe extern "C" fn(*mut ClientInfo, c_int),
    cinfo_get_client: unsafe extern "C" fn(*const ClientInfo) -> c_int,
    cinfo_get_name: unsafe extern "C" fn(*const ClientInfo) -> *const c_char,
    /// The client's type (kernel or user) and a port's type bits, to tell
    /// hardware from programs (optional).
    cinfo_get_type: Option<unsafe extern "C" fn(*const ClientInfo) -> c_int>,
    pinfo_get_type: Option<unsafe extern "C" fn(*const PortInfo) -> c_uint>,
    query_next_client: unsafe extern "C" fn(*mut Seq, *mut ClientInfo) -> c_int,
    pinfo_malloc: unsafe extern "C" fn(*mut *mut PortInfo) -> c_int,
    pinfo_free: unsafe extern "C" fn(*mut PortInfo),
    pinfo_set_client: unsafe extern "C" fn(*mut PortInfo, c_int),
    pinfo_set_port: unsafe extern "C" fn(*mut PortInfo, c_int),
    pinfo_get_port: unsafe extern "C" fn(*const PortInfo) -> c_int,
    pinfo_get_name: unsafe extern "C" fn(*const PortInfo) -> *const c_char,
    pinfo_get_capability: unsafe extern "C" fn(*const PortInfo) -> c_uint,
    query_next_port: unsafe extern "C" fn(*mut Seq, *mut PortInfo) -> c_int,
}

/// The calls that make a port whose incoming events the kernel time
/// stamps on a queue of ours (real time).
#[derive(Clone, Copy)]
pub(crate) struct TsApi {
    alloc_named_queue: unsafe extern "C" fn(*mut Seq, *const c_char) -> c_int,
    control_queue: unsafe extern "C" fn(*mut Seq, c_int, c_int, c_int, *mut SeqEvent) -> c_int,
    drain_output: unsafe extern "C" fn(*mut Seq) -> c_int,
    create_port: unsafe extern "C" fn(*mut Seq, *mut PortInfo) -> c_int,
    set_name: unsafe extern "C" fn(*mut PortInfo, *const c_char),
    set_capability: unsafe extern "C" fn(*mut PortInfo, c_uint),
    set_type: unsafe extern "C" fn(*mut PortInfo, c_uint),
    set_timestamping: unsafe extern "C" fn(*mut PortInfo, c_int),
    set_timestamp_real: unsafe extern "C" fn(*mut PortInfo, c_int),
    set_timestamp_queue: unsafe extern "C" fn(*mut PortInfo, c_int),
}

impl SeqApi {
    pub(crate) fn load() -> Result<SeqApi, String> {
        let lib = Lib::open("libasound.so.2")?;
        let n = "libasound.so.2";
        // SAFETY: every type matches its prototype in <alsa/seq.h>.
        unsafe {
            Ok(SeqApi {
                open: lib.need(c"snd_seq_open", n)?,
                close: lib.need(c"snd_seq_close", n)?,
                set_client_name: lib.need(c"snd_seq_set_client_name", n)?,
                client_id: lib.need(c"snd_seq_client_id", n)?,
                create_simple_port: lib.need(c"snd_seq_create_simple_port", n)?,
                connect_from: lib.need(c"snd_seq_connect_from", n)?,
                disconnect_from: lib.need(c"snd_seq_disconnect_from", n)?,
                connect_to: lib.sym(c"snd_seq_connect_to"),
                poll_count: lib.need(c"snd_seq_poll_descriptors_count", n)?,
                poll_descriptors: lib.need(c"snd_seq_poll_descriptors", n)?,
                event_input: lib.need(c"snd_seq_event_input", n)?,
                ts: (|| {
                    Some(TsApi {
                        alloc_named_queue: lib.sym(c"snd_seq_alloc_named_queue")?,
                        control_queue: lib.sym(c"snd_seq_control_queue")?,
                        drain_output: lib.sym(c"snd_seq_drain_output")?,
                        create_port: lib.sym(c"snd_seq_create_port")?,
                        set_name: lib.sym(c"snd_seq_port_info_set_name")?,
                        set_capability: lib.sym(c"snd_seq_port_info_set_capability")?,
                        set_type: lib.sym(c"snd_seq_port_info_set_type")?,
                        set_timestamping: lib.sym(c"snd_seq_port_info_set_timestamping")?,
                        set_timestamp_real: lib.sym(c"snd_seq_port_info_set_timestamp_real")?,
                        set_timestamp_queue: lib.sym(c"snd_seq_port_info_set_timestamp_queue")?,
                    })
                })(),
                output_direct: lib.sym(c"snd_seq_event_output_direct"),
                cinfo_malloc: lib.need(c"snd_seq_client_info_malloc", n)?,
                cinfo_free: lib.need(c"snd_seq_client_info_free", n)?,
                cinfo_set_client: lib.need(c"snd_seq_client_info_set_client", n)?,
                cinfo_get_client: lib.need(c"snd_seq_client_info_get_client", n)?,
                cinfo_get_name: lib.need(c"snd_seq_client_info_get_name", n)?,
                cinfo_get_type: lib.sym(c"snd_seq_client_info_get_type"),
                pinfo_get_type: lib.sym(c"snd_seq_port_info_get_type"),
                query_next_client: lib.need(c"snd_seq_query_next_client", n)?,
                pinfo_malloc: lib.need(c"snd_seq_port_info_malloc", n)?,
                pinfo_free: lib.need(c"snd_seq_port_info_free", n)?,
                pinfo_set_client: lib.need(c"snd_seq_port_info_set_client", n)?,
                pinfo_set_port: lib.need(c"snd_seq_port_info_set_port", n)?,
                pinfo_get_port: lib.need(c"snd_seq_port_info_get_port", n)?,
                pinfo_get_name: lib.need(c"snd_seq_port_info_get_name", n)?,
                pinfo_get_capability: lib.need(c"snd_seq_port_info_get_capability", n)?,
                query_next_port: lib.need(c"snd_seq_query_next_port", n)?,
            })
        }
    }

    /// Opens a non-blocking duplex client with this name.
    pub(crate) fn open_client(&self, name: &str) -> Result<*mut Seq, String> {
        let mut seq: *mut Seq = std::ptr::null_mut();
        // SAFETY: valid out pointer and C strings.
        let rc = unsafe {
            (self.open)(
                &mut seq,
                c"default".as_ptr(),
                SND_SEQ_OPEN_DUPLEX,
                SND_SEQ_NONBLOCK,
            )
        };
        if rc < 0 || seq.is_null() {
            return Err(format!(
                "ALSA sequencer: cannot open (error {rc}; is /dev/snd/seq there?)"
            ));
        }
        let cname = CString::new(name.replace('\0', "")).unwrap_or_else(|_| c"niruio".into());
        // SAFETY: seq is open.
        unsafe { (self.set_client_name)(seq, cname.as_ptr()) };
        Ok(seq)
    }

    /// The readable ports of every client: (client, port, client name,
    /// port name, capabilities).
    pub(crate) fn scan(&self, seq: *mut Seq) -> Vec<(i32, i32, String, String, u32, bool)> {
        let mut out = Vec::new();
        // SAFETY: info objects are allocated and freed here; the getters
        // return strings owned by them, copied before the next query.
        unsafe {
            let mut ci: *mut ClientInfo = std::ptr::null_mut();
            let mut pi: *mut PortInfo = std::ptr::null_mut();
            if (self.cinfo_malloc)(&mut ci) < 0 || (self.pinfo_malloc)(&mut pi) < 0 {
                return out;
            }
            (self.cinfo_set_client)(ci, -1);
            while (self.query_next_client)(seq, ci) >= 0 {
                let client = (self.cinfo_get_client)(ci);
                let cname = cstr((self.cinfo_get_name)(ci));
                let kernel = self.cinfo_get_type.map(|f| f(ci) == SND_SEQ_KERNEL_CLIENT);
                (self.pinfo_set_client)(pi, client);
                (self.pinfo_set_port)(pi, -1);
                while (self.query_next_port)(seq, pi) >= 0 {
                    let ptype = self.pinfo_get_type.map(|f| f(pi));
                    out.push((
                        client,
                        (self.pinfo_get_port)(pi),
                        cname.clone(),
                        cstr((self.pinfo_get_name)(pi)),
                        (self.pinfo_get_capability)(pi),
                        is_hardware(kernel, ptype, &cname),
                    ));
                }
            }
            (self.cinfo_free)(ci);
            (self.pinfo_free)(pi);
        }
        out
    }
}

unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// The MIDI bytes of a sequencer event, or None for events that carry no
/// MIDI message (announcements, queue control, ...).
pub(crate) fn decode(ev: &SeqEvent) -> Option<([u8; 3], u8)> {
    let d = &ev.data;
    let ch = d[0] & 0x0F;
    let param = u32::from_ne_bytes([d[4], d[5], d[6], d[7]]);
    let value = i32::from_ne_bytes([d[8], d[9], d[10], d[11]]);
    let b7 = |v: i32| v.clamp(0, 127) as u8;
    Some(match ev.type_ {
        EV_NOTEON => ([0x90 | ch, d[1] & 0x7F, d[2] & 0x7F], 3),
        EV_NOTEOFF => ([0x80 | ch, d[1] & 0x7F, d[2] & 0x7F], 3),
        EV_KEYPRESS => ([0xA0 | ch, d[1] & 0x7F, d[2] & 0x7F], 3),
        EV_CONTROLLER => ([0xB0 | ch, (param & 0x7F) as u8, b7(value)], 3),
        EV_CONTROL14 => ([0xB0 | ch, (param & 0x7F) as u8, b7(value >> 7)], 3),
        EV_PGMCHANGE => ([0xC0 | ch, b7(value), 0], 2),
        EV_CHANPRESS => ([0xD0 | ch, b7(value), 0], 2),
        EV_PITCHBEND => {
            let v = (value + 8192).clamp(0, 16383) as u16;
            ([0xE0 | ch, (v & 0x7F) as u8, (v >> 7) as u8], 3)
        }
        EV_SONGPOS => {
            let v = value.clamp(0, 16383) as u16;
            ([0xF2, (v & 0x7F) as u8, (v >> 7) as u8], 3)
        }
        EV_CLOCK => ([0xF8, 0, 0], 1),
        EV_START => ([0xFA, 0, 0], 1),
        EV_CONTINUE => ([0xFB, 0, 0], 1),
        EV_STOP => ([0xFC, 0, 0], 1),
        _ => return None,
    })
}

fn now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid out pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

// ---------------------------------------------------------------------------
// MidiIn

struct State {
    ports: Mutex<Vec<MidiPort>>,
    generation: AtomicU64,
    selection: Mutex<Selection>,
    activity: Box<[AtomicU32]>,
    total: AtomicU32,
    dropped: AtomicU64,
    stop: AtomicBool,
    /// An eventfd that wakes the reader (selection changed, stop).
    wake: c_int,
}

impl State {
    fn poke(&self) {
        let one: u64 = 1;
        // SAFETY: eventfd write of 8 bytes.
        unsafe { libc::write(self.wake, &one as *const u64 as *const c_void, 8) };
    }
}

impl Drop for State {
    fn drop(&mut self) {
        // SAFETY: our own eventfd, closed once.
        unsafe { libc::close(self.wake) };
    }
}

/// The audio thread's end: drain it at the start of every block.
pub struct MidiReader {
    cons: Consumer<MidiEvent>,
    state: Arc<State>,
}

impl MidiReader {
    /// The oldest waiting event. Real-time safe.
    #[inline]
    pub fn pop(&mut self) -> Option<MidiEvent> {
        self.cons.pop()
    }

    /// Events lost because the ring was full.
    pub fn dropped(&self) -> u64 {
        self.state.dropped.load(Ordering::Relaxed)
    }
}

/// A virtual MIDI keyboard: a sequencer client of its own with one output
/// port that other programs (an app's `MidiIn` with `Selection::All` or
/// this port's key) can listen to. For tests of apps (NIRUDAW's engine
/// test) and tools; it plays no sound itself.
pub struct VirtualKeys {
    api: SeqApi,
    seq: *mut Seq,
    port: i32,
}

// SAFETY: the sequencer handle is used by one thread at a time (&mut or
// the owner).
unsafe impl Send for VirtualKeys {}

impl VirtualKeys {
    /// A client `client` with the output port `port` (its key is
    /// "client: port").
    pub fn open(client: &str, port: &str) -> Result<VirtualKeys, String> {
        let api = SeqApi::load().map_err(|e| format!("ALSA sequencer: {e}"))?;
        let seq = api.open_client(client)?;
        let name = CString::new(port).map_err(|_| "bad port name".to_string())?;
        // SAFETY: seq is open; closed once on failure or in Drop.
        let p = unsafe {
            (api.create_simple_port)(
                seq,
                name.as_ptr(),
                CAP_READ | CAP_SUBS_READ,
                TYPE_MIDI_GENERIC | TYPE_APPLICATION,
            )
        };
        if p < 0 {
            // SAFETY: open above.
            unsafe { (api.close)(seq) };
            return Err(format!("ALSA sequencer: cannot create a port ({p})"));
        }
        Ok(VirtualKeys { api, seq, port: p })
    }

    /// Send one channel message (note on and off, controller, program
    /// change, channel pressure, pitch bend, key pressure) or a clock
    /// message (0xF8 tick, 0xFA start, 0xFB continue, 0xFC stop, 0xF2 song
    /// position) to the subscribers at once.
    pub fn send(&self, msg: [u8; 3]) -> Result<(), String> {
        let ch = msg[0] & 0x0F;
        let (type_, d, param, value): (u8, [u8; 3], u32, i32) = match msg[0] & 0xF0 {
            0x90 => (EV_NOTEON, [ch, msg[1], msg[2]], 0, 0),
            0x80 => (EV_NOTEOFF, [ch, msg[1], msg[2]], 0, 0),
            0xA0 => (EV_KEYPRESS, [ch, msg[1], msg[2]], 0, 0),
            0xB0 => (EV_CONTROLLER, [ch, 0, 0], msg[1] as u32, msg[2] as i32),
            0xC0 => (EV_PGMCHANGE, [ch, 0, 0], 0, msg[1] as i32),
            0xD0 => (EV_CHANPRESS, [ch, 0, 0], 0, msg[1] as i32),
            0xE0 => (
                EV_PITCHBEND,
                [ch, 0, 0],
                0,
                ((msg[2] as i32) << 7 | msg[1] as i32) - 8192,
            ),
            0xF0 => match msg[0] {
                0xF2 => (
                    EV_SONGPOS,
                    [0, 0, 0],
                    0,
                    (msg[2] as i32 & 0x7F) << 7 | msg[1] as i32 & 0x7F,
                ),
                0xF8 => (EV_CLOCK, [0, 0, 0], 0, 0),
                0xFA => (EV_START, [0, 0, 0], 0, 0),
                0xFB => (EV_CONTINUE, [0, 0, 0], 0, 0),
                0xFC => (EV_STOP, [0, 0, 0], 0, 0),
                _ => return Err("not a channel or clock message".into()),
            },
            _ => return Err("not a channel message".into()),
        };
        let mut e = SeqEvent {
            type_,
            queue: 253, // SND_SEQ_QUEUE_DIRECT
            ..Default::default()
        };
        e.source = [0, self.port as u8];
        e.dest = [254, 253]; // the subscribers
        e.data[..3].copy_from_slice(&d);
        if matches!(
            type_,
            EV_CONTROLLER | EV_PITCHBEND | EV_CHANPRESS | EV_PGMCHANGE | EV_SONGPOS
        ) {
            e.data[4..8].copy_from_slice(&param.to_ne_bytes());
            e.data[8..12].copy_from_slice(&value.to_ne_bytes());
        }
        let f = self
            .api
            .output_direct
            .ok_or("snd_seq_event_output_direct is missing")?;
        // SAFETY: a complete event; seq is open.
        let rc = unsafe { f(self.seq, &mut e) };
        if rc < 0 {
            return Err(format!("send failed ({rc})"));
        }
        Ok(())
    }
}

impl VirtualKeys {
    // 1.19 own instrument
    /// Connect this port to the MIDI output `name` (a "client: port" name
    /// as [`crate::clockout::outputs`] lists them, or a part of one, case
    /// not minded): hardware is then played through it (NIRUSAMPLE's MIDI
    /// autosampler). Returns the full name connected to.
    pub fn connect_to(&self, name: &str) -> Result<String, String> {
        let want = name.trim().to_lowercase();
        if want.is_empty() {
            return Err("no MIDI output chosen".into());
        }
        let connect = self
            .api
            .connect_to
            .ok_or("snd_seq_connect_to is missing")?;
        let ports = self.api.scan(self.seq);
        let pick = ports
            .iter()
            .filter(|(client, _, cname, _, caps, _)| {
                *client != 0
                    && caps & (CAP_WRITE | CAP_SUBS_WRITE) == (CAP_WRITE | CAP_SUBS_WRITE)
                    && cname != "Midi Through"
            })
            .map(|(c, p, cname, pname, ..)| (*c, *p, format!("{cname}: {pname}")))
            .find(|(_, _, full)| {
                let f = full.to_lowercase();
                f == want || f.contains(&want)
            })
            .ok_or_else(|| format!("MIDI output {name} not found"))?;
        // SAFETY: seq is open; our port exists.
        let rc = unsafe { connect(self.seq, self.port, pick.0, pick.1) };
        if rc < 0 && rc != -libc::EBUSY {
            return Err(format!("cannot connect to {} ({rc})", pick.2));
        }
        Ok(pick.2)
    }
}

impl Drop for VirtualKeys {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { (self.api.close)(self.seq) };
    }
}

/// A MIDI input: one sequencer client with one input port.
pub struct MidiIn {
    state: Arc<State>,
    reader: Option<MidiReader>,
    thread: Option<JoinHandle<()>>,
    client: i32,
    timestamped: bool,
}

impl MidiIn {
    /// Opens the sequencer as `client_name` (what other apps and
    /// `aconnect -l` show) and starts the reader. Nothing is connected
    /// until `select` (an app usually restores the saved choice at once).
    pub fn open(client_name: &str) -> Result<MidiIn, String> {
        let api = SeqApi::load().map_err(|e| format!("ALSA sequencer: {e}"))?;
        let seq = api.open_client(client_name)?;
        // SAFETY: seq is open; on any failure below it is closed once.
        let (client, port, queue) = unsafe {
            let client = (api.client_id)(seq);
            let (port, queue) = match api.ts.and_then(|ts| timestamped_port(&api, ts, seq)) {
                Some((p, q)) => (p, q),
                None => {
                    let pname = CString::new("MIDI in").unwrap_or_default();
                    let p = (api.create_simple_port)(
                        seq,
                        pname.as_ptr(),
                        CAP_WRITE | CAP_SUBS_WRITE,
                        TYPE_MIDI_GENERIC | TYPE_APPLICATION,
                    );
                    (p, None)
                }
            };
            if port < 0 {
                (api.close)(seq);
                return Err(format!("ALSA sequencer: cannot create a port ({port})"));
            }
            // Client and port announcements (hot-plug).
            (api.connect_from)(seq, port, 0, 1);
            (client, port, queue)
        };
        // SAFETY: plain eventfd.
        let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if wake < 0 {
            // SAFETY: seq is open.
            unsafe { (api.close)(seq) };
            return Err("cannot create an eventfd".into());
        }
        let state = Arc::new(State {
            ports: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            selection: Mutex::new(Selection::None),
            activity: (0..MAX_SLOTS).map(|_| AtomicU32::new(0)).collect(),
            total: AtomicU32::new(0),
            dropped: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            wake,
        });
        let (prod, cons) = ring::<MidiEvent>(RING);
        let mut reader = Reader {
            api,
            seq,
            client,
            port,
            state: state.clone(),
            prod,
            slots: SlotTable::default(),
            addr_slot: HashMap::new(),
            connected: Vec::new(),
            queue,
            ts_off: None,
        };
        // The first list before open returns, so `ports` is useful at once.
        reader.rescan();
        let thread = std::thread::Builder::new()
            .name("niruio-midi".into())
            .spawn(move || reader.run())
            .map_err(|e| format!("cannot start the MIDI thread: {e}"))?;
        Ok(MidiIn {
            reader: Some(MidiReader {
                cons,
                state: state.clone(),
            }),
            state,
            thread: Some(thread),
            client,
            timestamped: queue.is_some(),
        })
    }

    /// Events carry the kernel's time stamps (else the reader's receive
    /// time).
    pub fn timestamped(&self) -> bool {
        self.timestamped
    }

    /// The consumer end for the audio thread (once; later calls get None).
    pub fn take_reader(&mut self) -> Option<MidiReader> {
        self.reader.take()
    }

    /// The sequencer client number of this input.
    pub fn client_id(&self) -> i32 {
        self.client
    }

    /// The ports that can send MIDI now, sorted by client and port.
    pub fn ports(&self) -> Vec<MidiPort> {
        self.state
            .ports
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Changes whenever the port list or the connections change.
    pub fn generation(&self) -> u64 {
        self.state.generation.load(Ordering::Relaxed)
    }

    /// Listen to these ports. Applied by the reader thread within
    /// milliseconds; also whenever ports come and go.
    pub fn select(&self, sel: Selection) {
        *self
            .state
            .selection
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = sel;
        self.state.poke();
    }

    pub fn selection(&self) -> Selection {
        self.state
            .selection
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Note-ons received from the port in this slot (wraps).
    pub fn activity(&self, slot: u16) -> u32 {
        self.state
            .activity
            .get(slot as usize)
            .map(|a| a.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// Note-ons received from any port (wraps).
    pub fn activity_total(&self) -> u32 {
        self.state.total.load(Ordering::Relaxed)
    }
}

impl Drop for MidiIn {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release);
        self.state.poke();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Port names to slots. A name keeps its slot while the input lives; when
/// all `MAX_SLOTS` are given out, a new name takes the slot of the name
/// not present for the longest time (never a present port's slot).
#[derive(Default)]
struct SlotTable {
    /// Name to (slot, the scan it was last present in).
    map: HashMap<String, (u16, u64)>,
    scan: u64,
}

impl SlotTable {
    /// The slots of the ports present now (`keys`, one scan), in order.
    fn assign(&mut self, keys: &[String]) -> Vec<u16> {
        self.scan += 1;
        let now = self.scan;
        // The known ones first: present now, so their slots are kept.
        for k in keys {
            if let Some(e) = self.map.get_mut(k) {
                e.1 = now;
            }
        }
        keys.iter()
            .map(|k| {
                if let Some(e) = self.map.get(k) {
                    return e.0;
                }
                let slot = if self.map.len() < MAX_SLOTS {
                    self.map.len() as u16
                } else {
                    // The slot of the name gone the longest (not present).
                    let old = self
                        .map
                        .iter()
                        .filter(|(_, e)| e.1 < now)
                        .min_by_key(|(_, e)| (e.1, e.0))
                        .map(|(n, e)| (n.clone(), e.0));
                    match old {
                        Some((n, s)) => {
                            self.map.remove(&n);
                            s
                        }
                        // Every slot is a present port's: share the last.
                        None => return (MAX_SLOTS - 1) as u16,
                    }
                };
                self.map.insert(k.clone(), (slot, now));
                slot
            })
            .collect()
    }
}

struct Reader {
    api: SeqApi,
    seq: *mut Seq,
    client: i32,
    port: i32,
    state: Arc<State>,
    prod: Producer<MidiEvent>,
    /// Port key to slot, kept while the input lives (recycled when full).
    slots: SlotTable,
    addr_slot: HashMap<(u8, u8), u16>,
    /// Ports subscribed now.
    connected: Vec<(i32, i32)>,
    /// Our time stamping queue, when the port has one.
    queue: Option<i32>,
    /// CLOCK_MONOTONIC minus the queue's time (ns), the smallest seen
    /// (the least delayed event), creeping up slowly for drift.
    ts_off: Option<i64>,
}

// SAFETY: the sequencer handle is used by one thread at a time: by `open`
// until the reader is moved to its thread, then only by that thread.
unsafe impl Send for Reader {}

/// Our input port with kernel time stamps (real time, on a queue of our
/// own, started here). None when any step fails (the caller then makes a
/// plain port).
///
/// # Safety
/// `seq` must be open.
unsafe fn timestamped_port(
    api: &SeqApi,
    ts: TsApi,
    seq: *mut Seq,
) -> Option<(c_int, Option<c_int>)> {
    let q = (ts.alloc_named_queue)(seq, c"niruio".as_ptr());
    if q < 0 {
        return None;
    }
    let mut pi: *mut PortInfo = std::ptr::null_mut();
    if (api.pinfo_malloc)(&mut pi) < 0 || pi.is_null() {
        return None;
    }
    (ts.set_name)(pi, c"MIDI in".as_ptr());
    (ts.set_capability)(pi, CAP_WRITE | CAP_SUBS_WRITE);
    (ts.set_type)(pi, TYPE_MIDI_GENERIC | TYPE_APPLICATION);
    (ts.set_timestamping)(pi, 1);
    (ts.set_timestamp_real)(pi, 1);
    (ts.set_timestamp_queue)(pi, q);
    let rc = (ts.create_port)(seq, pi);
    let port = if rc >= 0 {
        (api.pinfo_get_port)(pi)
    } else {
        -1
    };
    (api.pinfo_free)(pi);
    if port < 0 {
        return None;
    }
    // SND_SEQ_EVENT_START on the queue, sent at once (if it cannot
    // start, the port stays and the reader's receive time is used).
    if (ts.control_queue)(seq, q, EV_START as c_int, 0, std::ptr::null_mut()) < 0 {
        return Some((port, None));
    }
    (ts.drain_output)(seq);
    Some((port, Some(q)))
}

/// `snd_seq_client_type_t`: a kernel client (hardware, Midi Through).
const SND_SEQ_KERNEL_CLIENT: c_int = 2;
/// `SND_SEQ_PORT_TYPE_HARDWARE` and `_SOFTWARE`.
const PORT_TYPE_HARDWARE: c_uint = 1 << 16;
const PORT_TYPE_SOFTWARE: c_uint = 1 << 17;

/// Whether a port is a hardware device: a kernel client's port (USB MIDI,
/// an interface's MIDI port), not a program's (user clients: PipeWire's
/// bridge, a DAW, a virtual keyboard) and not the kernel's virtual raw
/// MIDI. Unknown (an old ALSA library): yes, as before.
pub(crate) fn is_hardware(kernel: Option<bool>, ptype: Option<c_uint>, cname: &str) -> bool {
    if kernel == Some(false) || cname.starts_with("Virtual Raw MIDI") {
        return false;
    }
    match ptype {
        Some(t) => t & PORT_TYPE_SOFTWARE == 0 || t & PORT_TYPE_HARDWARE != 0,
        None => true,
    }
}

/// Whether the selection listens to port `p`.
fn wants(sel: &Selection, p: &MidiPort) -> bool {
    match sel {
        Selection::Auto => p.hardware,
        Selection::All => true,
        Selection::None => false,
        Selection::Port(k) => p.matches(k),
    }
}

/// Whether a scanned port is a MIDI source a user would pick.
fn is_source(own: i32, client: i32, cname: &str, caps: u32) -> bool {
    client != own
        && client != 0
        && caps & (CAP_READ | CAP_SUBS_READ) == (CAP_READ | CAP_SUBS_READ)
        && caps & CAP_NO_EXPORT == 0
        && cname != "Midi Through"
        && !cname.starts_with("PipeWire-")
}

impl Reader {
    fn run(&mut self) {
        let api = self.api;
        // SAFETY: seq is open and owned by this thread.
        let n = unsafe { (api.poll_count)(self.seq, libc::POLLIN) }.max(0) as usize;
        let mut fds = vec![
            libc::pollfd {
                fd: -1,
                events: 0,
                revents: 0
            };
            n + 1
        ];
        // SAFETY: room for n descriptors.
        let got = unsafe {
            (api.poll_descriptors)(self.seq, fds.as_mut_ptr(), n as c_uint, libc::POLLIN)
        }
        .max(0) as usize;
        fds.truncate(got);
        fds.push(libc::pollfd {
            fd: self.state.wake,
            events: libc::POLLIN,
            revents: 0,
        });
        let mut last_scan = std::time::Instant::now();
        while !self.state.stop.load(Ordering::Acquire) {
            for f in fds.iter_mut() {
                f.revents = 0;
            }
            // SAFETY: valid pollfd array.
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, RESCAN_MS) };
            let mut rescan = false;
            if fds.last().is_some_and(|f| f.revents != 0) {
                let mut v: u64 = 0;
                // SAFETY: draining our eventfd.
                unsafe { libc::read(self.state.wake, &mut v as *mut u64 as *mut c_void, 8) };
                rescan = true;
            }
            if self.state.stop.load(Ordering::Acquire) {
                break;
            }
            rescan |= self.drain();
            if rescan || last_scan.elapsed().as_millis() as c_int >= RESCAN_MS {
                self.rescan();
                last_scan = std::time::Instant::now();
            }
        }
        // SAFETY: closed once, by its owner.
        unsafe { (api.close)(self.seq) };
    }

    /// Reads every waiting event. True when a client or port came, went or
    /// changed.
    fn drain(&mut self) -> bool {
        let mut announce = false;
        loop {
            let mut ev: *mut SeqEvent = std::ptr::null_mut();
            // SAFETY: non-blocking read; the event lives in alsa-lib's
            // buffer until the next call, copied at once.
            let rc = unsafe { (self.api.event_input)(self.seq, &mut ev) };
            if rc == -libc::ENOSPC {
                // The kernel queue overflowed: events were lost.
                self.state.dropped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if rc < 0 || ev.is_null() {
                break;
            }
            // SAFETY: a valid event from alsa-lib.
            let e = unsafe { *ev };
            if (EV_CLIENT_START..=EV_PORT_CHANGE).contains(&e.type_) {
                announce = true;
                continue;
            }
            let Some((data, len)) = decode(&e) else {
                continue;
            };
            let slot = self
                .addr_slot
                .get(&(e.source[0], e.source[1]))
                .copied()
                .unwrap_or(u16::MAX);
            if data[0] & 0xF0 == 0x90 && data[2] > 0 {
                if let Some(a) = self.state.activity.get(slot as usize) {
                    a.fetch_add(1, Ordering::Relaxed);
                }
                self.state.total.fetch_add(1, Ordering::Relaxed);
            }
            let m = MidiEvent {
                data,
                len,
                time_ns: self.event_time(&e),
                port_index: slot,
            };
            if !self.prod.push(m) {
                self.state.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        announce
    }

    /// When an event came in: the kernel's time stamp on our queue (taken
    /// as the event reached the sequencer, so the reader thread's wake-up
    /// adds no jitter) on the CLOCK_MONOTONIC scale, else now.
    fn event_time(&mut self, e: &SeqEvent) -> u64 {
        let now = now_ns();
        let Some(q) = self.queue else {
            return now;
        };
        if e.flags & TIME_STAMP_REAL == 0 || e.queue as i32 != q {
            return now;
        }
        let qt = e.time[0] as i64 * 1_000_000_000 + e.time[1] as i64;
        let off = now as i64 - qt;
        let o = match self.ts_off {
            Some(o) if off >= o => o + ((off - o) / 1000).min(1000),
            _ => off,
        };
        self.ts_off = Some(o);
        ((qt + o).max(0) as u64).min(now)
    }

    /// Lists the ports, connects what the selection wants and disconnects
    /// the rest; bumps the generation when anything changed.
    fn rescan(&mut self) {
        let sel = self
            .state
            .selection
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut ports = Vec::new();
        for (client, port, cname, pname, caps, hardware) in self.api.scan(self.seq) {
            if !is_source(self.client, client, &cname, caps) {
                continue;
            }
            ports.push(MidiPort {
                client,
                port,
                name: pname,
                client_name: cname,
                slot: 0,
                connected: false,
                hardware,
            });
        }
        let keys: Vec<String> = ports.iter().map(|p| p.key()).collect();
        for (p, s) in ports.iter_mut().zip(self.slots.assign(&keys)) {
            p.slot = s;
        }
        self.addr_slot = ports
            .iter()
            .map(|p| ((p.client as u8, p.port as u8), p.slot))
            .collect();
        let want: Vec<(i32, i32)> = ports
            .iter()
            .filter(|p| wants(&sel, p))
            .map(|p| (p.client, p.port))
            .collect();
        // Ports that are gone took their subscription with them.
        self.connected
            .retain(|a| ports.iter().any(|p| (p.client, p.port) == *a));
        for a in self.connected.clone() {
            if !want.contains(&a) {
                // SAFETY: seq is open.
                unsafe { (self.api.disconnect_from)(self.seq, self.port, a.0, a.1) };
                self.connected.retain(|x| *x != a);
            }
        }
        for a in want {
            if !self.connected.contains(&a) {
                // SAFETY: seq is open.
                let rc = unsafe { (self.api.connect_from)(self.seq, self.port, a.0, a.1) };
                // EBUSY: already subscribed (a race with an older connect).
                if rc >= 0 || rc == -libc::EBUSY {
                    self.connected.push(a);
                }
            }
        }
        for p in ports.iter_mut() {
            p.connected = self.connected.contains(&(p.client, p.port));
        }
        let mut cur = self.state.ports.lock().unwrap_or_else(|e| e.into_inner());
        if *cur != ports {
            *cur = ports;
            self.state.generation.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn slots_are_recycled_from_ports_gone_longest() {
        let mut t = SlotTable::default();
        let name = |i: usize| format!("Dev {i}: Port");
        // 64 devices, each plugged in and out in turn.
        let mut seen = std::collections::HashSet::new();
        for i in 0..MAX_SLOTS {
            let s = t.assign(&[name(i)])[0];
            assert!(seen.insert(s), "slot {s} given twice");
        }
        // A keyboard stays plugged in (device 5) while new ones come.
        let mut held = t.assign(&[name(5)]);
        for i in MAX_SLOTS..MAX_SLOTS + 200 {
            let got = t.assign(&[name(5), name(i)]);
            assert_eq!(got[0], held[0], "a present port keeps its slot");
            assert_ne!(
                got[1], got[0],
                "a new port never takes a present one's slot"
            );
            assert_ne!(got[1] as usize, usize::MAX);
            held = got;
        }
        // Two new devices at once get two different slots (not one shared).
        let got = t.assign(&[name(5), name(1000), name(1001)]);
        assert_ne!(got[1], got[2]);
        assert!(got.iter().all(|s| (*s as usize) < MAX_SLOTS));
        // The oldest gone name loses its slot first: after 64 present
        // ports every one of them has its own slot.
        let all: Vec<String> = (2000..2000 + MAX_SLOTS).map(name).collect();
        let got = t.assign(&all);
        let distinct: std::collections::HashSet<u16> = got.iter().copied().collect();
        assert_eq!(distinct.len(), MAX_SLOTS);
        // One more present at once than there are slots: it shares the last.
        let mut more = all.clone();
        more.push(name(5000));
        let got = t.assign(&more);
        assert_eq!(got[..MAX_SLOTS], t.assign(&all)[..]);
        assert_eq!(got[MAX_SLOTS] as usize, MAX_SLOTS - 1);
    }

    #[test]
    fn decodes_events() {
        let mut e = SeqEvent {
            type_: EV_NOTEON,
            ..Default::default()
        };
        e.data[0] = 3;
        e.data[1] = 60;
        e.data[2] = 100;
        assert_eq!(decode(&e), Some(([0x93, 60, 100], 3)));
        e.type_ = EV_NOTEOFF;
        assert_eq!(decode(&e), Some(([0x83, 60, 100], 3)));
        let ctrl = |t: u8, ch: u8, param: u32, value: i32| {
            let mut e = SeqEvent {
                type_: t,
                ..Default::default()
            };
            e.data[0] = ch;
            e.data[4..8].copy_from_slice(&param.to_ne_bytes());
            e.data[8..12].copy_from_slice(&value.to_ne_bytes());
            decode(&e)
        };
        assert_eq!(ctrl(EV_CONTROLLER, 0, 1, 64), Some(([0xB0, 1, 64], 3)));
        assert_eq!(ctrl(EV_PITCHBEND, 1, 0, 0), Some(([0xE1, 0, 64], 3)));
        assert_eq!(ctrl(EV_PITCHBEND, 1, 0, -8192), Some(([0xE1, 0, 0], 3)));
        assert_eq!(ctrl(EV_PITCHBEND, 1, 0, 8191), Some(([0xE1, 127, 127], 3)));
        assert_eq!(ctrl(EV_CHANPRESS, 2, 0, 90), Some(([0xD2, 90, 0], 2)));
        assert_eq!(ctrl(EV_PGMCHANGE, 15, 0, 7), Some(([0xCF, 7, 0], 2)));
        assert_eq!(ctrl(EV_CLOCK, 0, 0, 0), Some(([0xF8, 0, 0], 1)));
        assert_eq!(ctrl(EV_START, 0, 0, 0), Some(([0xFA, 0, 0], 1)));
        // Song position pointer: 14 bits, low seven first.
        assert_eq!(ctrl(EV_SONGPOS, 0, 0, 200), Some(([0xF2, 72, 1], 3)));
        assert_eq!(ctrl(EV_CLIENT_START, 0, 0, 0), None);
        assert_eq!(std::mem::size_of::<SeqEvent>(), 28);
        assert_eq!(Selection::from_text("all"), Selection::All);
        assert_eq!(Selection::from_text("auto"), Selection::Auto);
        assert_eq!(Selection::from_text(""), Selection::Auto);
        assert_eq!(Selection::Auto.to_text(), "auto");
        assert_eq!(
            Selection::from_text(&Selection::Port("A: b".into()).to_text()),
            Selection::Port("A: b".into())
        );
    }

    #[test]
    fn auto_hears_hardware_only() {
        let port = |hardware: bool| MidiPort {
            client: 24,
            port: 0,
            name: "MPK mini 3 MIDI 1".into(),
            client_name: "MPK mini 3".into(),
            slot: 0,
            connected: false,
            hardware,
        };
        assert!(wants(&Selection::Auto, &port(true)));
        assert!(!wants(&Selection::Auto, &port(false)));
        assert!(wants(&Selection::All, &port(false)));
        assert!(!wants(&Selection::None, &port(true)));
        assert!(wants(
            &Selection::Port("MPK mini 3 MIDI 1".into()),
            &port(false)
        ));
        // A kernel client's hardware port (USB MIDI) is hardware; a
        // program (a user client), the kernel's virtual raw MIDI and a
        // software port are not.
        let hw = PORT_TYPE_HARDWARE | 2; // | MIDI_GENERIC
        assert!(is_hardware(Some(true), Some(hw), "MPK mini 3"));
        assert!(!is_hardware(Some(false), Some(hw), "VMPK Output"));
        assert!(!is_hardware(Some(true), Some(hw), "Virtual Raw MIDI 2-0"));
        assert!(!is_hardware(
            Some(true),
            Some(PORT_TYPE_SOFTWARE | 2),
            "Some Synth"
        ));
        // An ALSA library that cannot tell: as before 0.30.
        assert!(is_hardware(None, None, "Old"));
    }

    /// The sequencer tests listen to every port: one at a time.
    static SEQ_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A virtual keyboard: our own sequencer client with an output port.
    struct Keys {
        api: SeqApi,
        seq: *mut Seq,
        port: i32,
    }

    impl Keys {
        fn new() -> Keys {
            let api = SeqApi::load().unwrap();
            let seq = api.open_client("niruio-test").unwrap();
            let name = CString::new("niruio-test-keys").unwrap();
            // SAFETY: seq is open.
            let port = unsafe {
                (api.create_simple_port)(
                    seq,
                    name.as_ptr(),
                    CAP_READ | CAP_SUBS_READ,
                    TYPE_MIDI_GENERIC | TYPE_APPLICATION,
                )
            };
            assert!(port >= 0);
            Keys { api, seq, port }
        }

        fn send(&self, type_: u8, d: [u8; 3], param: u32, value: i32) {
            let mut e = SeqEvent {
                type_,
                queue: 253, // SND_SEQ_QUEUE_DIRECT
                ..Default::default()
            };
            e.source = [0, self.port as u8];
            e.dest = [254, 253]; // subscribers
            e.data[0] = d[0];
            e.data[1] = d[1];
            e.data[2] = d[2];
            if matches!(
                type_,
                EV_CONTROLLER | EV_PITCHBEND | EV_CHANPRESS | EV_PGMCHANGE | EV_SONGPOS
            ) {
                e.data[4..8].copy_from_slice(&param.to_ne_bytes());
                e.data[8..12].copy_from_slice(&value.to_ne_bytes());
            }
            let f = self.api.output_direct.expect("snd_seq_event_output_direct");
            // SAFETY: a complete event, seq open.
            let rc = unsafe { f(self.seq, &mut e) };
            assert!(rc >= 0, "send failed: {rc}");
        }
    }

    impl Drop for Keys {
        fn drop(&mut self) {
            // SAFETY: closed once.
            unsafe { (self.api.close)(self.seq) };
        }
    }

    fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(5), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn virtual_keys_reach_an_input() {
        let _g = SEQ_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        if !std::path::Path::new("/dev/snd/seq").exists() {
            eprintln!("no ALSA sequencer here: skipped");
            return;
        }
        let (Ok(mut input), Ok(keys)) = (
            MidiIn::open("niruio-vk-in"),
            VirtualKeys::open("niruio-vk", "keys"),
        ) else {
            eprintln!("ALSA sequencer not usable: skipped");
            return;
        };
        let mut reader = input.take_reader().unwrap();
        input.select(Selection::Port("niruio-vk: keys".into()));
        wait_for("connected", || {
            input
                .ports()
                .iter()
                .any(|p| p.key() == "niruio-vk: keys" && p.connected)
        });
        keys.send([0x92, 64, 99]).unwrap();
        keys.send([0xB2, 74, 12]).unwrap();
        keys.send([0xE2, 0, 0x40]).unwrap();
        keys.send([0x82, 64, 0]).unwrap();
        let ev = collect(&mut reader, 4);
        let bytes: Vec<&[u8]> = ev.iter().map(|e| &e.data[..e.len as usize]).collect();
        assert_eq!(bytes[0], &[0x92, 64, 99][..]);
        assert_eq!(bytes[1], &[0xB2, 74, 12][..]);
        assert_eq!(bytes[2], &[0xE2, 0, 0x40][..]);
        assert_eq!(bytes[3][0] & 0xF0, 0x80);
        // Clock: a drum machine or sampler leading (NIRUDAW's clock in).
        for m in [
            [0xFA, 0, 0],
            [0xF8, 0, 0],
            [0xFC, 0, 0],
            [0xF2, 8, 1],
            [0xFB, 0, 0],
        ] {
            keys.send(m).unwrap();
        }
        let ev = collect(&mut reader, 5);
        let got: Vec<[u8; 3]> = ev.iter().map(|e| e.data).collect();
        assert_eq!(
            got,
            vec![
                [0xFA, 0, 0],
                [0xF8, 0, 0],
                [0xFC, 0, 0],
                [0xF2, 8, 1],
                [0xFB, 0, 0]
            ]
        );
        assert!(keys.send([0xF0, 0, 0]).is_err());
    }

    fn collect(r: &mut MidiReader, n: usize) -> Vec<MidiEvent> {
        let mut v = Vec::new();
        wait_for("events", || {
            while let Some(e) = r.pop() {
                v.push(e);
            }
            v.len() >= n
        });
        v
    }

    #[test]
    fn virtual_keyboard_hot_plug() {
        let _g = SEQ_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        if !std::path::Path::new("/dev/snd/seq").exists() || SeqApi::load().is_err() {
            eprintln!("no ALSA sequencer here: skipped");
            return;
        }
        let mut input = match MidiIn::open("niruio-test-in") {
            Ok(i) => i,
            Err(e) => {
                eprintln!("ALSA sequencer not usable ({e}): skipped");
                return;
            }
        };
        let mut reader = input.take_reader().unwrap();
        assert!(input.take_reader().is_none());
        let key = "niruio-test: niruio-test-keys".to_string();
        input.select(Selection::Port(key.clone()));
        let find = |i: &MidiIn| i.ports().into_iter().find(|p| p.key() == key);
        assert!(find(&input).is_none());

        // Plugged in after the input opened: it appears and is connected.
        let keys = Keys::new();
        wait_for("port listed and connected", || {
            find(&input).is_some_and(|p| p.connected)
        });
        let port = find(&input).unwrap();
        // Another program's port: not hardware, so Auto leaves it alone.
        assert!(!port.hardware);
        assert_eq!(port.name, "niruio-test-keys");
        assert_eq!(port.client_name, "niruio-test");
        assert!(!input
            .ports()
            .iter()
            .any(|p| p.client_name == "Midi Through"));
        let act = input.activity(port.slot);
        keys.send(EV_NOTEON, [0, 60, 100], 0, 0);
        keys.send(EV_NOTEOFF, [0, 60, 0], 0, 0);
        keys.send(EV_CONTROLLER, [1, 0, 0], 74, 33);
        keys.send(EV_PITCHBEND, [2, 0, 0], 0, 4096);
        keys.send(EV_CHANPRESS, [3, 0, 0], 0, 77);
        keys.send(EV_KEYPRESS, [4, 61, 55], 0, 0);
        let ev = collect(&mut reader, 6);
        let bytes: Vec<&[u8]> = ev.iter().map(|e| &e.data[..e.len as usize]).collect();
        assert_eq!(
            bytes,
            vec![
                &[0x90, 60, 100][..],
                &[0x80, 60, 0][..],
                &[0xB1, 74, 33][..],
                &[0xE2, 0, 96][..],
                &[0xD3, 77][..],
                &[0xA4, 61, 55][..],
            ]
        );
        assert!(ev.iter().all(|e| e.port_index == port.slot));
        assert!(ev.windows(2).all(|w| w[0].time_ns <= w[1].time_ns));
        assert_eq!(input.activity(port.slot), act + 1);

        // Time stamps: when the events were sent (the kernel's stamp
        // when the port has one), whenever the reader drains them.
        let mut sent = Vec::new();
        for i in 0..5u8 {
            sent.push(now_ns());
            keys.send(EV_CLOCK, [0, 0, 0], 0, 0);
            if i == 2 {
                keys.send(EV_SONGPOS, [0, 0, 0], 0, 32);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(input.timestamped(), "the input port has no time stamps");
        let ev = collect(&mut reader, 6);
        let now = now_ns();
        let clocks: Vec<u64> = ev
            .iter()
            .filter(|e| e.data[0] == 0xF8)
            .map(|e| e.time_ns)
            .collect();
        assert_eq!(clocks.len(), 5);
        assert!(ev.iter().any(|e| e.data == [0xF2, 32, 0]));
        for (t, s) in clocks.iter().zip(&sent) {
            assert!(*t <= now);
            let late = *t as i64 - *s as i64;
            assert!(
                (-1_000_000..5_000_000).contains(&late),
                "stamp {late} ns after sending"
            );
        }

        // Unplugged: it leaves the list.
        let gen = input.generation();
        drop(keys);
        wait_for("port gone", || find(&input).is_none());
        assert!(input.generation() > gen);

        // Plugged in again: connected again by name, same slot.
        let keys = Keys::new();
        wait_for("reconnected", || find(&input).is_some_and(|p| p.connected));
        assert_eq!(find(&input).unwrap().slot, port.slot);
        keys.send(EV_NOTEON, [5, 64, 90], 0, 0);
        let ev = collect(&mut reader, 1);
        assert_eq!(&ev[0].data, &[0x95, 64, 90]);

        // None: nothing arrives; All: it arrives again.
        input.select(Selection::None);
        wait_for("disconnected", || {
            find(&input).is_some_and(|p| !p.connected)
        });
        keys.send(EV_NOTEON, [0, 1, 1], 0, 0);
        std::thread::sleep(Duration::from_millis(100));
        assert!(reader.pop().is_none());
        input.select(Selection::All);
        wait_for("all", || find(&input).is_some_and(|p| p.connected));
        keys.send(EV_NOTEON, [0, 2, 2], 0, 0);
        // All connects every port of the machine: another program's MIDI
        // clock (0xF8) or other real-time bytes may arrive too; the note
        // must.
        let mut ev = Vec::new();
        wait_for("the note", || {
            while let Some(e) = reader.pop() {
                if e.data[0] < 0xF8 {
                    ev.push(e);
                }
            }
            !ev.is_empty()
        });
        assert_eq!(&ev[0].data, &[0x90, 2, 2]);
        assert_eq!(reader.dropped(), 0);
        drop(input);
    }

    #[test]
    fn reader_pop_does_not_allocate() {
        let (mut p, c) = ring::<MidiEvent>(64);
        let state = Arc::new(State {
            ports: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            selection: Mutex::new(Selection::All),
            activity: (0..4).map(|_| AtomicU32::new(0)).collect(),
            total: AtomicU32::new(0),
            dropped: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            // SAFETY: plain eventfd, closed by State's Drop.
            wake: unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) },
        });
        let mut r = MidiReader { cons: c, state };
        for k in 0..10u8 {
            p.push(MidiEvent {
                data: [0x90, k, 1],
                len: 3,
                ..Default::default()
            });
        }
        let before = crate::alloc_count::this_thread();
        let mut n = 0;
        while r.pop().is_some() {
            n += 1;
        }
        assert_eq!(n, 10);
        assert_eq!(crate::alloc_count::this_thread(), before);
    }
}
