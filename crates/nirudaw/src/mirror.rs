//! Backup-laptop mirroring over the network (docs/NIRUDAW-DESIGN.md, 11).
//!
//! A second NIRUDAW on another laptop follows the main one over a LAN or a
//! direct cable, so it can take over at once if the main laptop fails.
//!
//! * The **leader** ([`Leader`]) announces itself once a second (UDP
//!   multicast `239.255.73.78:47690`, TTL 1, plus the broadcast address of
//!   every IPv4 interface, which is what reaches a link-local direct cable
//!   where multicast may not route) and accepts followers over TCP.
//!   [`Leader::send`] never waits for the network: every follower has a
//!   writer thread and a bounded queue, and a follower that falls behind
//!   is dropped (it reconnects and gets a fresh snapshot).
//! * A **follower** ([`Follower`]) finds leaders with [`discover`],
//!   connects, gets the project and the media it lacks first, then every
//!   message in order. Its own thread measures the clock offset (ping and
//!   pong, the lowest round trip of the last eight), fetches media, and
//!   reconnects when the cable comes back. [`Follower::poll`] never
//!   blocks.
//! * [`nudge_frames`] and [`start_plan`] turn the leader's transport
//!   (sample at a CLOCK_MONOTONIC time of the leader) into the follower's
//!   corrections (`engine::rt::Cmd::Nudge`) and start position.
//!
//! **Firewall.** A host firewall (ufw on NIRUX) must let in UDP
//! [`ANNOUNCE_PORT`] on the follower (discovery) and TCP [`MIRROR_PORT`]
//! on the leader. Without the first, the leader's address can still be
//! typed in (`MirrorCmd::Follow`); without the second nothing follows.
//! A direct cable needs an IPv4 address on both ends (NetworkManager
//! "Link-Local Only" or "Shared", or fixed addresses).
//!
//! Frames on the wire are the same as in `ipc.rs`: a 4-byte little-endian
//! length and a JSON object ([`Msg`]).
//!
//! ## Integration (the engine's control thread)
//!
//! Leader side (Settings > Mirror > Lead, `MirrorCmd::Lead { on: true }`):
//! * `Leader::start(name, MIRROR_PORT)`, keep it in the control state;
//!   drop it (or `stop()`) to stop leading.
//! * After load, new, undo, redo, and once at start: `leader.project(&p, &dir, version)`.
//! * After every applied Op: `leader.send(&Msg::Op { op, version })`.
//! * Transport: on every play, stop, locate and loop jump, and every
//!   250 ms while playing: `leader.send(&Msg::Transport { playing, sample,
//!   leader_ns, rate })`, where `sample` is the play position of the block
//!   that started at `leader_ns` (CLOCK_MONOTONIC, [`now_ns`]).
//! * Live: when the part, the next part or the change beat changes:
//!   `Msg::Live { part, next, change_at }` (the same fields as `Status`).
//! * Knobs: 20 times a second, a [`ParamDiff`] per slot gives a
//!   `Msg::Params` with only the changed values; send it when `Some`.
//! * A patch loaded in a plugin's own editor (not through an Op):
//!   `Msg::SlotState { slot, state }`.
//! * A media file written (recording finished, import): `leader.media(file)`.
//! * `Status.mirror = leader.status()`.
//!
//! Follower side (`MirrorCmd::Follow { addr: Some(a) }`):
//! * `Follower::connect(a, name, music_dir())`; every control tick
//!   (10 to 50 ms) `for m in follower.poll()`:
//!   * `Project { project, version, .. }`: replace the project with it,
//!     the folder is `follower.dir()` (all media is already there);
//!     rebuild the program as after an open.
//!   * `Op { op, .. }`: `ops::apply`, compile, send `Applied` to the UI.
//!   * `Transport`: while `follower.clock()` is None (just connected,
//!     or right after a media transfer) apply only `playing` changes
//!     without nudging. If `playing` differs, use [`start_plan`] to Locate and
//!     Play (or Stop); while both play, [`nudge_frames`] with the own
//!     position and `follower.clock()`; non-zero: `Cmd::Nudge(n)`.
//!   * `Live`: send the part change to the engine as a `LiveGo`.
//!   * `Params`: set the slot's parameters (by index), as a knob would.
//!   * `SlotState`: load the state into the slot.
//!   * `Have { file, .. }`: the media file is new or changed in
//!     `follower.dir()`; reload it (`FromEngine::Media`).
//! * `Status.mirror = follower.status()` (append the drift if wanted).
//! * Take over (`MirrorCmd::TakeOver`): `follower.take_over()`; keep
//!   the project, transport and everything else as they are.
use crate::model::{ClipData, Project};
use crate::ops::Op;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::{
    Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

/// The announce group.
pub const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 78);
/// The announce (UDP) port.
pub const ANNOUNCE_PORT: u16 = 47690;
/// The default follower (TCP) port of a leader.
pub const MIRROR_PORT: u16 = 47691;
/// The protocol; a leader and a follower must agree.
pub const PROTO: u32 = 1;
/// Drift below this is left alone (milliseconds).
pub const DRIFT_MS: f64 = 10.0;
/// A media file larger than this is not sent.
pub const MAX_MEDIA_FILE: u64 = 4 << 30;
/// Media travels in chunks of this size.
pub const CHUNK: usize = 256 << 10;

const ANNOUNCE_NS: i64 = 1_000_000_000;
const PING_NS: i64 = 250_000_000;
const FAST_PING_NS: i64 = 30_000_000;
/// No frame from the leader for this long: the leader is lost.
const LOST_NS: i64 = 1_500_000_000;
/// No frame from a follower for this long: it is dropped.
const FOLLOWER_TIMEOUT_NS: i64 = 5_000_000_000;
const RECONNECT_NS: i64 = 1_000_000_000;
/// The clock is given out after this many ping and pong round trips.
const MIN_SAMPLES: usize = 4;
/// The control queue of a follower: past this it is dropped.
const QUEUE_FRAMES: usize = 16384;
const QUEUE_BYTES: usize = 128 << 20;
/// Media chunks waiting to be written per follower.
const MEDIA_QUEUE: usize = 4;
/// Ops kept since the last project for followers that join later.
const OP_LOG: usize = 100_000;
/// Messages held while the media is fetched.
const HELD_MAX: usize = 200_000;

/// CLOCK_MONOTONIC in nanoseconds (the clock of `leader_ns`).
pub fn now_ns() -> i64 {
    niruio::sync::now_ns()
}

/// A media file of the project: its path relative to the project folder,
/// its size and a cheap hash ([`media_hash`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfo {
    pub file: String,
    pub size: u64,
    pub hash: String,
}

/// One message between a leader and a follower.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // 1.10.0 quant: a clip's warps made Op larger; a message is short-lived
pub enum Msg {
    /// The first message both ways.
    Hello {
        name: String,
        host: String,
        version: String,
        #[serde(default)]
        proto: u32,
    },
    /// The whole project (on connect, after load, new, undo and redo) and
    /// the media it uses. A follower delivers it once the media is there.
    Project {
        project: Box<Project>,
        version: u64,
        media: Vec<MediaInfo>,
    },
    /// Follower to leader: send these media files.
    Want { files: Vec<String> },
    /// A piece of a media file (`data` in base64). `gone`: the leader
    /// cannot read it.
    Media {
        file: String,
        offset: u64,
        total: u64,
        data: String,
        #[serde(default)]
        gone: bool,
    },
    /// Leader: this media file was written or changed. Follower (from
    /// `poll`): this file is now in place in `Follower::dir`.
    Have {
        file: String,
        size: u64,
        hash: String,
    },
    /// An Op the leader applied, in order.
    Op { op: Op, version: u64 },
    /// The leader's transport: `sample` is the play position at the
    /// leader's CLOCK_MONOTONIC time `leader_ns`.
    Transport {
        playing: bool,
        sample: i64,
        leader_ns: i64,
        rate: u32,
    },
    /// Live: the part playing (-1 none), the next one, the change beat.
    Live {
        part: i64,
        next: i64,
        change_at: Option<f64>,
    },
    /// Changed parameters of a slot: (index, value), at most 20 a second.
    Params { slot: u32, values: Vec<(u32, f32)> },
    /// A slot's whole state (a patch loaded in its own editor).
    SlotState { slot: u32, state: String },
    /// Follower to leader, `t0` its clock; `rtt` its best round trip so
    /// far (for the leader's status), nanoseconds.
    Ping {
        t0: i64,
        #[serde(default)]
        rtt: i64,
    },
    /// Leader to follower: `t1` the leader's clock when the ping came.
    Pong { t0: i64, t1: i64 },
    /// Goodbye (either side).
    Bye,
}

// ------------------------------------------------------------ small helpers

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn frame(m: &Msg) -> Option<Arc<[u8]>> {
    let body = serde_json::to_vec(m).ok()?;
    let mut f = Vec::with_capacity(body.len() + 4);
    f.extend_from_slice(&(body.len() as u32).to_le_bytes());
    f.extend_from_slice(&body);
    Some(f.into())
}

/// Whole frames from a blocking socket with a read timeout: one read per
/// call (a timeout is not an error), so a frame is handled as soon as it
/// arrives.
#[derive(Default)]
struct Reader {
    buf: Vec<u8>,
}

impl Reader {
    /// Read what is there (waits at most the socket's read timeout); Err
    /// when the peer is gone.
    fn fill(&mut self, r: &mut impl Read) -> std::io::Result<()> {
        let mut tmp = [0u8; 65536];
        match r.read(&mut tmp) {
            Ok(0) => Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                self.buf.extend_from_slice(&tmp[..n]);
                Ok(())
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// The next whole message, if one has arrived.
    fn next(&mut self) -> Option<std::io::Result<Msg>> {
        if self.buf.len() < 4 {
            return None;
        }
        let n = u32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
        if n > crate::ipc::MAX_MESSAGE {
            return Some(Err(std::io::Error::other("message too large")));
        }
        if self.buf.len() < 4 + n {
            return None;
        }
        let m = serde_json::from_slice(&self.buf[4..4 + n]).map_err(std::io::Error::other);
        self.buf.drain(..4 + n);
        Some(m)
    }
}

fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok()
    {
        return u64::from_le_bytes(b);
    }
    (now_ns() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ std::process::id() as u64
}

fn sleep_ns(ns: i64) {
    thread::sleep(Duration::from_nanos(ns.max(0) as u64));
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 (standard, padded).
pub fn b64_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

/// Base64 back to bytes (None when it is not base64).
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let b = s.as_bytes();
    if b.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for q in b.chunks(4) {
        let pad = q.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n = 0u32;
        for &c in &q[..4 - pad] {
            n = n << 6 | val(c)?;
        }
        n <<= 6 * pad as u32;
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// A media path relative to a project folder, or None when it could
/// leave the folder (absolute, `..`, empty).
pub fn safe_rel(file: &str) -> Option<PathBuf> {
    if file.is_empty() || file.contains('\0') {
        return None;
    }
    let p = Path::new(file);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// A cheap hash of a file: FNV-1a 64 over its size, its first and its
/// last 64 KiB (hex). Enough to see that a recording changed.
pub fn media_hash(path: &Path) -> std::io::Result<(u64, String)> {
    use std::io::{Seek, SeekFrom};
    const PART: u64 = 64 << 10;
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |b: &[u8]| {
        for x in b {
            h ^= *x as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    };
    feed(&size.to_le_bytes());
    let mut buf = vec![0u8; PART.min(size) as usize];
    f.read_exact(&mut buf)?;
    feed(&buf);
    if size > PART {
        let tail = PART.min(size - PART);
        f.seek(SeekFrom::Start(size - tail))?;
        let mut buf = vec![0u8; tail as usize];
        f.read_exact(&mut buf)?;
        feed(&buf);
    }
    Ok((size, format!("{h:016x}")))
}

/// Every media file the project uses (every take of every audio clip),
/// sorted, without duplicates.
pub fn media_files(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .flat_map(|c| match &c.data {
            ClipData::Audio { takes, .. } => takes.iter().map(|t| t.file.clone()).collect(),
            ClipData::Midi { .. } => Vec::new(),
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

// ------------------------------------------------------------------ drift

/// The position the follower should be at, at its own time `local_ns`,
/// given the leader's (`sample`, `leader_ns`) and the clock offset
/// (leader clock = local clock + `offset_ns`).
pub fn expected_sample(
    sample: i64,
    leader_ns: i64,
    local_ns: i64,
    offset_ns: i64,
    rate: u32,
) -> i64 {
    let dt = (local_ns + offset_ns - leader_ns) as f64;
    sample + (dt * rate as f64 / 1e9).round() as i64
}

/// Frames to nudge the follower by (`Cmd::Nudge`: positive skips ahead,
/// negative repeats), or 0 while the drift is within [`DRIFT_MS`].
/// `own_sample` is the follower's position at its time `local_ns`.
pub fn nudge_frames(
    sample: i64,
    leader_ns: i64,
    own_sample: i64,
    local_ns: i64,
    offset_ns: i64,
    rate: u32,
) -> i64 {
    let d = expected_sample(sample, leader_ns, local_ns, offset_ns, rate) - own_sample;
    if (d.abs() as f64) * 1000.0 > DRIFT_MS * rate as f64 {
        d
    } else {
        0
    }
}

/// The drift in milliseconds (positive: the follower is behind), for the
/// status line.
pub fn drift_ms(
    sample: i64,
    leader_ns: i64,
    own_sample: i64,
    local_ns: i64,
    offset_ns: i64,
    rate: u32,
) -> f64 {
    let d = expected_sample(sample, leader_ns, local_ns, offset_ns, rate) - own_sample;
    d as f64 * 1000.0 / rate as f64
}

/// When and where the follower starts playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    /// Local CLOCK_MONOTONIC time to press Play at (now or later).
    pub at_ns: i64,
    /// The position to Locate to before.
    pub sample: i64,
}

/// The leader started (or plays) at `sample` at its time `leader_ns`.
/// If that moment is still ahead (the leader announced a start in the
/// future), Play at the same instant from `sample`; if it has passed, Play
/// now (`local_ns`) from where the leader is now.
pub fn start_plan(sample: i64, leader_ns: i64, local_ns: i64, offset_ns: i64, rate: u32) -> Start {
    let at = leader_ns - offset_ns;
    if at >= local_ns {
        Start { at_ns: at, sample }
    } else {
        Start {
            at_ns: local_ns,
            sample: expected_sample(sample, leader_ns, local_ns, offset_ns, rate),
        }
    }
}

// --------------------------------------------------------------- params

/// The last parameter values sent, per slot: turns the current values
/// into a [`Msg::Params`] with only what changed.
#[derive(Default)]
pub struct ParamDiff {
    last: HashMap<u32, Vec<f32>>,
}

impl ParamDiff {
    pub fn new() -> ParamDiff {
        ParamDiff::default()
    }

    /// The changed values of `slot` since the last call (None: nothing).
    pub fn changed(&mut self, slot: u32, values: &[f32]) -> Option<Msg> {
        let last = self.last.entry(slot).or_default();
        let mut out = Vec::new();
        for (i, v) in values.iter().enumerate() {
            if last
                .get(i)
                .map(|l| l.to_bits() != v.to_bits())
                .unwrap_or(true)
            {
                out.push((i as u32, *v));
            }
        }
        last.clear();
        last.extend_from_slice(values);
        if out.is_empty() {
            None
        } else {
            Some(Msg::Params { slot, values: out })
        }
    }

    /// Forget a slot (removed), or every slot (None: a new project).
    pub fn forget(&mut self, slot: Option<u32>) {
        match slot {
            Some(s) => {
                self.last.remove(&s);
            }
            None => self.last.clear(),
        }
    }
}

// ------------------------------------------------------------ discovery

/// A leader found on the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub name: String,
    pub host: String,
    /// Its follower port at the address the announce came from.
    pub addr: SocketAddr,
    pub version: String,
    /// The leader's random id (the same leader can be found over two
    /// networks, a LAN and a cable).
    pub id: u64,
}

#[derive(Serialize, Deserialize)]
struct Announce {
    nirudaw_mirror: u32,
    id: u64,
    name: String,
    host: String,
    port: u16,
    version: String,
}

/// An IPv4 interface: its address and broadcast address.
#[derive(Clone, Copy, Debug)]
struct Iface {
    addr: Ipv4Addr,
    broadcast: Option<Ipv4Addr>,
    loopback: bool,
}

fn interfaces() -> Vec<Iface> {
    let mut v = Vec::new();
    // SAFETY: getifaddrs fills a list we read and free; every pointer is
    // checked before use.
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return v;
        }
        let mut p = head;
        while !p.is_null() {
            let ifa = &*p;
            p = ifa.ifa_next;
            if ifa.ifa_addr.is_null() || (*ifa.ifa_addr).sa_family as i32 != libc::AF_INET {
                continue;
            }
            let flags = ifa.ifa_flags;
            if flags & libc::IFF_UP as u32 == 0 {
                continue;
            }
            let a = &*(ifa.ifa_addr as *const libc::sockaddr_in);
            let addr = Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr));
            let broadcast = if flags & libc::IFF_BROADCAST as u32 != 0
                && !ifa.ifa_ifu.is_null()
                && (*ifa.ifa_ifu).sa_family as i32 == libc::AF_INET
            {
                let b = &*(ifa.ifa_ifu as *const libc::sockaddr_in);
                Some(Ipv4Addr::from(u32::from_be(b.sin_addr.s_addr)))
            } else {
                None
            };
            v.push(Iface {
                addr,
                broadcast,
                loopback: flags & libc::IFF_LOOPBACK as u32 != 0,
            });
        }
        libc::freeifaddrs(head);
    }
    v
}

fn setopt(fd: i32, level: i32, opt: i32, val: &[u8]) {
    // SAFETY: a valid descriptor and a buffer of the given length.
    unsafe {
        libc::setsockopt(
            fd,
            level,
            opt,
            val.as_ptr() as *const libc::c_void,
            val.len() as libc::socklen_t,
        );
    }
}

/// A UDP socket bound to `port` on every address, shared with other
/// listeners (SO_REUSEADDR and SO_REUSEPORT).
fn shared_udp(port: u16) -> std::io::Result<UdpSocket> {
    use std::os::fd::FromRawFd;
    // SAFETY: plain socket calls; the descriptor is owned by the
    // UdpSocket made from it.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let sock = UdpSocket::from_raw_fd(fd);
        let one = 1i32.to_ne_bytes();
        setopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, &one);
        setopt(fd, libc::SOL_SOCKET, libc::SO_REUSEPORT, &one);
        let addr = libc::sockaddr_in {
            sin_family: libc::AF_INET as libc::sa_family_t,
            sin_port: port.to_be(),
            sin_addr: libc::in_addr { s_addr: 0 },
            sin_zero: [0; 8],
        };
        if libc::bind(
            fd,
            &addr as *const _ as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        ) < 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(sock)
    }
}

/// Listen `timeout` for leaders on the default announce port.
pub fn discover(timeout: Duration) -> Vec<Peer> {
    discover_on(ANNOUNCE_PORT, timeout)
}

/// Listen `timeout` for leaders announcing on `port` (tests use their
/// own). Leaders reached over a link-local network (a direct cable) come
/// first; the same leader over two networks is listed twice.
pub fn discover_on(port: u16, timeout: Duration) -> Vec<Peer> {
    let Ok(sock) = shared_udp(port) else {
        return Vec::new();
    };
    let _ = sock.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED);
    for i in interfaces() {
        let _ = sock.join_multicast_v4(&GROUP, &i.addr);
    }
    let end = now_ns() + timeout.as_nanos() as i64;
    let mut out: Vec<Peer> = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        let left = end - now_ns();
        if left <= 0 {
            break;
        }
        let _ = sock.set_read_timeout(Some(Duration::from_nanos(left.max(1_000_000) as u64)));
        let Ok((n, from)) = sock.recv_from(&mut buf) else {
            continue;
        };
        let Ok(a) = serde_json::from_slice::<Announce>(&buf[..n]) else {
            continue;
        };
        if a.nirudaw_mirror != PROTO {
            continue;
        }
        let addr = SocketAddr::new(from.ip(), a.port);
        if out.iter().any(|p| p.addr == addr && p.id == a.id) {
            continue;
        }
        out.push(Peer {
            name: a.name,
            host: a.host,
            addr,
            version: a.version,
            id: a.id,
        });
    }
    let cable = |p: &Peer| match p.addr.ip() {
        std::net::IpAddr::V4(v) => !v.is_link_local(),
        _ => true,
    };
    out.sort_by_key(|p| (cable(p), p.name.clone()));
    out
}

// ---------------------------------------------------------------- leader

/// How a leader announces itself and listens.
#[derive(Clone, Debug)]
pub struct LeaderConfig {
    /// The name shown to followers ("othala" or the project's name).
    pub name: String,
    /// The TCP port for followers (0: any free port).
    pub port: u16,
    /// Where to announce ([`ANNOUNCE_PORT`]; tests use their own).
    pub announce_port: u16,
    /// Announce by multicast on every interface.
    pub multicast: bool,
    /// Announce to the broadcast address of every interface.
    pub broadcast: bool,
    /// Announce to 127.0.0.1 too (a follower on this computer, tests).
    pub loopback: bool,
    /// Added to the leader's clock (tests of the offset measurement).
    pub clock_skew_ns: i64,
}

impl LeaderConfig {
    pub fn new(name: &str, port: u16) -> LeaderConfig {
        LeaderConfig {
            name: name.to_string(),
            port,
            announce_port: ANNOUNCE_PORT,
            multicast: true,
            broadcast: true,
            loopback: true,
            clock_skew_ns: 0,
        }
    }
}

/// A follower as the leader sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct FollowerInfo {
    pub name: String,
    pub host: String,
    pub addr: SocketAddr,
    /// Its best round trip, milliseconds (0 until measured).
    pub rtt_ms: f64,
}

/// The frames waiting for one follower: control frames first (bounded,
/// never waited for), then media chunks (the media thread waits).
struct Outbox {
    q: Mutex<OutQ>,
    cv: Condvar,
}

#[derive(Default)]
struct OutQ {
    ctrl: VecDeque<Arc<[u8]>>,
    bytes: usize,
    media: VecDeque<Arc<[u8]>>,
    closed: bool,
    /// Write what is queued, then end (goodbye).
    ending: bool,
}

impl Outbox {
    fn new() -> Outbox {
        Outbox {
            q: Mutex::new(OutQ::default()),
            cv: Condvar::new(),
        }
    }

    /// Queue a control frame; false (and closed) when the follower is too
    /// far behind. `force` ignores the limits (the snapshot, pongs).
    fn push(&self, f: Arc<[u8]>, force: bool) -> bool {
        let mut q = lock(&self.q);
        if q.closed {
            return false;
        }
        if !force && (q.ctrl.len() >= QUEUE_FRAMES || q.bytes + f.len() > QUEUE_BYTES) {
            q.closed = true;
            self.cv.notify_all();
            return false;
        }
        q.bytes += f.len();
        q.ctrl.push_back(f);
        self.cv.notify_all();
        true
    }

    /// Queue a media chunk, waiting while enough are queued.
    fn push_media(&self, f: Arc<[u8]>) -> bool {
        let mut q = lock(&self.q);
        while !q.closed && q.media.len() >= MEDIA_QUEUE {
            q = self
                .cv
                .wait_timeout(q, Duration::from_millis(100))
                .map(|r| r.0)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        if q.closed {
            return false;
        }
        q.media.push_back(f);
        self.cv.notify_all();
        true
    }

    /// The next frame to write (None: closed).
    fn pop(&self) -> Option<Arc<[u8]>> {
        let mut q = lock(&self.q);
        loop {
            if q.closed {
                return None;
            }
            if let Some(f) = q.ctrl.pop_front() {
                q.bytes -= f.len();
                return Some(f);
            }
            if q.ending {
                return None;
            }
            if let Some(f) = q.media.pop_front() {
                self.cv.notify_all();
                return Some(f);
            }
            q = self
                .cv
                .wait_timeout(q, Duration::from_millis(200))
                .map(|r| r.0)
                .unwrap_or_else(|e| e.into_inner().0);
        }
    }

    fn close(&self) {
        lock(&self.q).closed = true;
        self.cv.notify_all();
    }

    /// Queue a last frame; the writer ends after it.
    fn end_with(&self, f: Arc<[u8]>) {
        let mut q = lock(&self.q);
        q.bytes += f.len();
        q.ctrl.push_back(f);
        q.ending = true;
        self.cv.notify_all();
    }

    fn closed(&self) -> bool {
        lock(&self.q).closed
    }
}

/// One connected follower.
struct Conn {
    out: Outbox,
    stream: TcpStream,
    addr: SocketAddr,
    info: Mutex<(String, String, i64)>,
}

impl Conn {
    fn close(&self) {
        self.out.close();
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// What a follower that joins later is sent first.
#[derive(Default)]
struct Snapshot {
    project: Option<Arc<[u8]>>,
    /// Ops and slot states since the project, in order.
    since: Vec<Arc<[u8]>>,
    overflow: bool,
    params: HashMap<u32, HashMap<u32, f32>>,
    transport: Option<Arc<[u8]>>,
    live: Option<Arc<[u8]>>,
}

struct LeaderShared {
    conns: Vec<Arc<Conn>>,
    snap: Snapshot,
    dir: Option<PathBuf>,
    /// The media files followers may ask for.
    media: HashMap<String, MediaInfo>,
    /// Hash cache: file -> (size, mtime, info).
    hashes: HashMap<String, (u64, i64, MediaInfo)>,
}

/// A leading engine: announces itself and sends to every follower.
/// Dropping it says goodbye to the followers.
pub struct Leader {
    shared: Arc<Mutex<LeaderShared>>,
    stop: Arc<AtomicBool>,
    serve: Mutex<Option<thread::JoinHandle<()>>>,
    port: u16,
    name: String,
    skew: i64,
}

impl Leader {
    /// Lead on `port` (0: any free port) with the default announcing.
    pub fn start(name: &str, port: u16) -> std::io::Result<Leader> {
        Leader::start_with(LeaderConfig::new(name, port))
    }

    /// Lead with a full configuration.
    pub fn start_with(cfg: LeaderConfig) -> std::io::Result<Leader> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, cfg.port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let hello = frame(&Msg::Hello {
            name: cfg.name.clone(),
            host: host_name(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            proto: PROTO,
        })
        .ok_or_else(|| std::io::Error::other("hello"))?;
        let shared = Arc::new(Mutex::new(LeaderShared {
            conns: Vec::new(),
            snap: Snapshot::default(),
            dir: None,
            media: HashMap::new(),
            hashes: HashMap::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let announce = serde_json::to_vec(&Announce {
            nirudaw_mirror: PROTO,
            id: random_u64(),
            name: cfg.name.clone(),
            host: host_name(),
            port,
            version: env!("CARGO_PKG_VERSION").to_string(),
        })
        .map_err(std::io::Error::other)?;
        let serve = {
            let shared = shared.clone();
            let stop = stop.clone();
            let cfg = cfg.clone();
            thread::Builder::new()
                .name("mirror-lead".into())
                .spawn(move || serve(listener, cfg, announce, shared, stop, hello))?
        };
        Ok(Leader {
            shared,
            stop,
            serve: Mutex::new(Some(serve)),
            port,
            name: cfg.name,
            skew: cfg.clock_skew_ns,
        })
    }

    /// The TCP port followers connect to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Send to every follower. Never waits for the network: a follower
    /// whose queue is full is dropped. Also kept for followers that join
    /// later (the project, the ops since, the latest transport, Live and
    /// parameter values).
    pub fn send(&self, m: &Msg) {
        let Some(f) = frame(m) else {
            return;
        };
        let mut s = lock(&self.shared);
        match m {
            Msg::Project { media, .. } => {
                s.snap.project = Some(f.clone());
                s.snap.since.clear();
                s.snap.overflow = false;
                s.snap.params.clear();
                s.media = media.iter().map(|i| (i.file.clone(), i.clone())).collect();
            }
            Msg::Op { .. } | Msg::SlotState { .. } => {
                if s.snap.since.len() < OP_LOG {
                    s.snap.since.push(f.clone());
                } else {
                    s.snap.overflow = true;
                }
            }
            Msg::Params { slot, values } => {
                let e = s.snap.params.entry(*slot).or_default();
                for (i, v) in values {
                    e.insert(*i, *v);
                }
            }
            Msg::Transport { .. } => s.snap.transport = Some(f.clone()),
            Msg::Live { .. } => s.snap.live = Some(f.clone()),
            Msg::Have { file, size, hash } => {
                s.media.insert(
                    file.clone(),
                    MediaInfo {
                        file: file.clone(),
                        size: *size,
                        hash: hash.clone(),
                    },
                );
            }
            _ => {}
        }
        s.conns.retain(|c| {
            c.out.push(f.clone(), false) || {
                c.close();
                false
            }
        });
    }

    /// Send the whole project (after load, new, undo, redo): its media
    /// list is made here (sizes and cheap hashes, cached), and `dir` is
    /// where followers' media requests are served from.
    pub fn project(&self, p: &Project, dir: &Path, version: u64) {
        let files = media_files(p);
        let cache = {
            let mut s = lock(&self.shared);
            s.dir = Some(dir.to_path_buf());
            std::mem::take(&mut s.hashes)
        };
        let mut cache = cache;
        let mut media = Vec::new();
        for f in files {
            if let Some(i) = info_cached(dir, &f, &mut cache) {
                media.push(i);
            }
        }
        lock(&self.shared).hashes = cache;
        self.send(&Msg::Project {
            project: Box::new(p.clone()),
            version,
            media,
        });
    }

    /// A media file was written or changed (a recording, an import):
    /// followers fetch it.
    pub fn media(&self, file: &str) {
        let Some(dir) = lock(&self.shared).dir.clone() else {
            return;
        };
        let mut cache = std::mem::take(&mut lock(&self.shared).hashes);
        cache.remove(file);
        let info = info_cached(&dir, file, &mut cache);
        lock(&self.shared).hashes = cache;
        if let Some(i) = info {
            self.send(&Msg::Have {
                file: i.file,
                size: i.size,
                hash: i.hash,
            });
        }
    }

    /// The leader's clock (CLOCK_MONOTONIC, plus the test skew): the time
    /// to put in `Transport::leader_ns`.
    pub fn now_ns(&self) -> i64 {
        now_ns() + self.skew
    }

    /// The followers connected now.
    pub fn followers(&self) -> Vec<FollowerInfo> {
        let s = lock(&self.shared);
        s.conns
            .iter()
            .filter(|c| !c.out.closed())
            .map(|c| {
                let i = lock(&c.info);
                FollowerInfo {
                    name: i.0.clone(),
                    host: i.1.clone(),
                    addr: c.addr,
                    rtt_ms: i.2 as f64 / 1e6,
                }
            })
            .collect()
    }

    /// The new followers need a fresh project (the op log was full).
    pub fn wants_project(&self) -> bool {
        lock(&self.shared).snap.overflow
    }

    /// "LEADING othala: nobody follows yet", "LEADING othala: void3 0.3 ms".
    pub fn status(&self) -> String {
        let f = self.followers();
        if f.is_empty() {
            return format!("LEADING {}: nobody follows yet", self.name);
        }
        let list: Vec<String> = f
            .iter()
            .map(|i| {
                let n = if i.host.is_empty() { &i.name } else { &i.host };
                format!("{n} {:.1} ms", i.rtt_ms)
            })
            .collect();
        format!("LEADING {}: {}", self.name, list.join(", "))
    }

    /// Stop leading: goodbye to every follower, the threads end. Waits
    /// (at most about 20 ms) for the port to be free again.
    pub fn stop(&self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(h) = lock(&self.serve).take() {
            let _ = h.join();
        }
        let bye = frame(&Msg::Bye);
        let conns = std::mem::take(&mut lock(&self.shared).conns);
        for c in conns {
            // The writer sends what is queued and Bye, then closes.
            match &bye {
                Some(b) => c.out.end_with(b.clone()),
                None => c.close(),
            }
        }
    }
}

impl Drop for Leader {
    fn drop(&mut self) {
        self.stop();
    }
}

fn info_cached(
    dir: &Path,
    file: &str,
    cache: &mut HashMap<String, (u64, i64, MediaInfo)>,
) -> Option<MediaInfo> {
    let rel = safe_rel(file)?;
    let path = dir.join(rel);
    let meta = std::fs::metadata(&path).ok()?;
    use std::os::unix::fs::MetadataExt;
    let (size, mtime) = (meta.len(), meta.mtime_nsec() + meta.mtime() * 1_000_000_000);
    if let Some((s, m, i)) = cache.get(file) {
        if *s == size && *m == mtime {
            return Some(i.clone());
        }
    }
    let (size, hash) = media_hash(&path).ok()?;
    let i = MediaInfo {
        file: file.to_string(),
        size,
        hash,
    };
    cache.insert(file.to_string(), (size, mtime, i.clone()));
    Some(i)
}

/// The leader's service thread: announces and accepts.
fn serve(
    listener: TcpListener,
    cfg: LeaderConfig,
    announce: Vec<u8>,
    shared: Arc<Mutex<LeaderShared>>,
    stop: Arc<AtomicBool>,
    hello: Arc<[u8]>,
) {
    let udp = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).ok();
    if let Some(u) = &udp {
        let _ = u.set_broadcast(true);
        let _ = u.set_multicast_ttl_v4(1);
        let _ = u.set_multicast_loop_v4(true);
    }
    let mut next_announce = 0i64;
    while !stop.load(Ordering::SeqCst) {
        let now = now_ns();
        if now >= next_announce {
            next_announce = now + ANNOUNCE_NS;
            if let Some(u) = &udp {
                announce_once(u, &cfg, &announce);
            }
        }
        match listener.accept() {
            Ok((stream, addr)) => {
                let _ = open_conn(stream, addr, &cfg, &shared, &stop, &hello);
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn announce_once(u: &UdpSocket, cfg: &LeaderConfig, msg: &[u8]) {
    use std::os::fd::AsRawFd;
    let fd = u.as_raw_fd();
    let port = cfg.announce_port;
    for i in interfaces() {
        if cfg.multicast && (!i.loopback || cfg.loopback) {
            setopt(
                fd,
                libc::IPPROTO_IP,
                libc::IP_MULTICAST_IF,
                &i.addr.octets(),
            );
            let _ = u.send_to(msg, SocketAddrV4::new(GROUP, port));
        }
        if cfg.broadcast && !i.loopback {
            if let Some(b) = i.broadcast {
                let _ = u.send_to(msg, SocketAddrV4::new(b, port));
            }
        }
    }
    if cfg.loopback {
        let _ = u.send_to(msg, SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    }
}

/// A new follower: its outbox gets Hello and the snapshot, then its
/// writer, reader and media threads start.
fn open_conn(
    stream: TcpStream,
    addr: SocketAddr,
    cfg: &LeaderConfig,
    shared: &Arc<Mutex<LeaderShared>>,
    stop: &Arc<AtomicBool>,
    hello: &Arc<[u8]>,
) -> Option<Arc<Conn>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let conn = Arc::new(Conn {
        out: Outbox::new(),
        stream: stream.try_clone().ok()?,
        addr,
        info: Mutex::new((String::new(), String::new(), 0)),
    });
    conn.out.push(hello.clone(), true);
    {
        // The snapshot and joining the list under one lock: nothing sent
        // in between is missed.
        let mut s = lock(shared);
        let n = &s.snap;
        if let Some(p) = &n.project {
            conn.out.push(p.clone(), true);
            for f in &n.since {
                conn.out.push(f.clone(), true);
            }
            for (slot, vals) in &n.params {
                let mut values: Vec<(u32, f32)> = vals.iter().map(|(a, b)| (*a, *b)).collect();
                values.sort_by_key(|v| v.0);
                if let Some(f) = frame(&Msg::Params {
                    slot: *slot,
                    values,
                }) {
                    conn.out.push(f, true);
                }
            }
        }
        if let Some(f) = &n.live {
            conn.out.push(f.clone(), true);
        }
        if let Some(f) = &n.transport {
            conn.out.push(f.clone(), true);
        }
        s.conns.push(conn.clone());
    }
    let (want_tx, want_rx) = mpsc::channel::<Vec<String>>();
    {
        let c = conn.clone();
        let mut w = stream.try_clone().map_err(|_| conn.close()).ok()?;
        thread::Builder::new()
            .name("mirror-write".into())
            .spawn(move || {
                while let Some(f) = c.out.pop() {
                    if w.write_all(&f).is_err() {
                        break;
                    }
                }
                c.close();
            })
            .map_err(|_| conn.close())
            .ok()?;
    }
    {
        let c = conn.clone();
        let stop = stop.clone();
        let skew = cfg.clock_skew_ns;
        let mut r = stream;
        thread::Builder::new()
            .name("mirror-read".into())
            .spawn(move || lead_read(&c, &mut r, &stop, skew, want_tx))
            .map_err(|_| conn.close())
            .ok()?;
    }
    {
        let c = conn.clone();
        let shared = shared.clone();
        thread::Builder::new()
            .name("mirror-media".into())
            .spawn(move || {
                while let Ok(files) = want_rx.recv() {
                    for f in files {
                        if !send_file(&c, &shared, &f) {
                            return;
                        }
                    }
                }
            })
            .map_err(|_| conn.close())
            .ok()?;
    }
    Some(conn)
}

fn lead_read(
    c: &Conn,
    r: &mut TcpStream,
    stop: &AtomicBool,
    skew: i64,
    want: mpsc::Sender<Vec<String>>,
) {
    let mut fr = Reader::default();
    let mut last = now_ns();
    while !stop.load(Ordering::SeqCst) && !c.out.closed() {
        if fr.fill(r).is_err() {
            break;
        }
        let now = now_ns();
        while let Some(m) = fr.next() {
            last = now;
            match m {
                Ok(Msg::Ping { t0, rtt }) => {
                    lock(&c.info).2 = rtt;
                    if let Some(f) = frame(&Msg::Pong {
                        t0,
                        t1: now_ns() + skew,
                    }) {
                        c.out.push(f, true);
                    }
                }
                Ok(Msg::Hello { name, host, .. }) => {
                    let mut i = lock(&c.info);
                    i.0 = name;
                    i.1 = host;
                }
                Ok(Msg::Want { files }) => {
                    let _ = want.send(files);
                }
                Ok(Msg::Bye) | Err(_) => {
                    c.close();
                    return;
                }
                Ok(_) => {}
            }
        }
        if now - last > FOLLOWER_TIMEOUT_NS {
            break;
        }
    }
    c.close();
}

/// Stream one media file to a follower; false when the follower is gone.
fn send_file(c: &Conn, shared: &Mutex<LeaderShared>, file: &str) -> bool {
    let gone = |c: &Conn| {
        frame(&Msg::Media {
            file: file.to_string(),
            offset: 0,
            total: 0,
            data: String::new(),
            gone: true,
        })
        .map(|f| c.out.push_media(f))
        .unwrap_or(true)
    };
    let path = {
        let s = lock(shared);
        match (&s.dir, s.media.contains_key(file), safe_rel(file)) {
            (Some(d), true, Some(rel)) => d.join(rel),
            _ => return gone(c),
        }
    };
    let Ok(mut f) = std::fs::File::open(&path) else {
        return gone(c);
    };
    let total = f.metadata().map(|m| m.len()).unwrap_or(0);
    if total > MAX_MEDIA_FILE {
        return gone(c);
    }
    let mut offset = 0u64;
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = match f.read(&mut buf) {
            Ok(n) => n,
            Err(_) => return gone(c),
        };
        // A file still growing is sent as far as it was at the start.
        let n = n.min((total - offset) as usize);
        let Some(fr) = frame(&Msg::Media {
            file: file.to_string(),
            offset,
            total,
            data: b64_encode(&buf[..n]),
            gone: false,
        }) else {
            return false;
        };
        if !c.out.push_media(fr) {
            return false;
        }
        offset += n as u64;
        if offset >= total || n == 0 {
            return true;
        }
    }
}

// -------------------------------------------------------------- follower

/// The measured clock: leader clock = local clock + `offset_ns`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub offset_ns: i64,
    pub rtt_ns: i64,
}

#[derive(Clone, Debug, PartialEq)]
enum FState {
    Connecting,
    Media { done: usize, of: usize },
    Following,
    Lost,
    Mismatch(String),
    Independent,
}

struct FShared {
    state: FState,
    leader: String,
    clock: Option<Clock>,
    dir: Option<PathBuf>,
}

/// A follower: its thread connects (and reconnects) to the leader,
/// measures the clock, fetches media and hands every message over to
/// [`Follower::poll`].
pub struct Follower {
    rx: mpsc::Receiver<Msg>,
    shared: Arc<Mutex<FShared>>,
    stop: Arc<AtomicBool>,
    sock: Arc<Mutex<Option<TcpStream>>>,
    /// Frames received from leaders.
    received: Arc<AtomicU64>,
}

impl Follower {
    /// Follow the leader at `addr` ("host:port"). Never fails or waits:
    /// the connection is made (and remade) by the follower's thread; see
    /// [`Follower::status`]. `name` is shown to the leader. Media goes to
    /// `<root>/<project name> (mirror)/`.
    pub fn connect(addr: &str, name: &str, root: &Path) -> Follower {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(FShared {
            state: FState::Connecting,
            leader: addr.to_string(),
            clock: None,
            dir: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let sock = Arc::new(Mutex::new(None));
        let received = Arc::new(AtomicU64::new(0));
        let mut ctx = FCtx {
            addr: addr.to_string(),
            name: name.to_string(),
            root: root.to_path_buf(),
            tx,
            shared: shared.clone(),
            stop: stop.clone(),
            sock: sock.clone(),
            received: received.clone(),
            samples: VecDeque::new(),
            pings: 0,
        };
        let _ = thread::Builder::new()
            .name("mirror-follow".into())
            .spawn(move || ctx.run());
        Follower {
            rx,
            shared,
            stop,
            sock,
            received,
        }
    }

    /// Every message since the last call, in order (never blocks). Empty
    /// after [`Follower::take_over`].
    pub fn poll(&self) -> Vec<Msg> {
        if self.stop.load(Ordering::SeqCst) {
            return Vec::new();
        }
        self.rx.try_iter().collect()
    }

    /// The clock offset and round trip (None until four round trips were
    /// measured; again None for about 0.1 s after a media transfer). Do not
    /// nudge while it is None.
    pub fn clock(&self) -> Option<Clock> {
        lock(&self.shared).clock
    }

    /// The project folder of the mirror (known after the first project).
    pub fn dir(&self) -> Option<PathBuf> {
        lock(&self.shared).dir.clone()
    }

    /// Frames received from leaders so far.
    pub fn frames(&self) -> u64 {
        self.received.load(Ordering::Relaxed)
    }

    /// Following, not lost and not independent.
    pub fn following(&self) -> bool {
        lock(&self.shared).state == FState::Following
    }

    /// "FOLLOWING othala 0.3 ms" (the round trip), "CONNECTING ...",
    /// "RECEIVING MEDIA 2/5 ...", "LEADER LOST: playing on",
    /// "INDEPENDENT".
    pub fn status(&self) -> String {
        let s = lock(&self.shared);
        match &s.state {
            FState::Connecting => format!("CONNECTING {}", s.leader),
            FState::Media { done, of } => format!("RECEIVING MEDIA {done}/{of} from {}", s.leader),
            FState::Following => match s.clock {
                Some(c) => format!("FOLLOWING {} {:.1} ms", s.leader, c.rtt_ns as f64 / 1e6),
                None => format!("FOLLOWING {}", s.leader),
            },
            FState::Lost => "LEADER LOST: playing on".to_string(),
            FState::Mismatch(v) => format!("LEADER {} has NIRUDAW {v}: cannot follow", s.leader),
            FState::Independent => "INDEPENDENT".to_string(),
        }
    }

    /// Become independent at once: stop applying messages, keep
    /// everything as it is. Never waits.
    pub fn take_over(&self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        lock(&self.shared).state = FState::Independent;
        // The leader sees the connection close and drops this follower.
        if let Some(s) = lock(&self.sock).take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        while self.rx.try_recv().is_ok() {}
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.take_over();
    }
}

/// The follower thread's state.
struct FCtx {
    addr: String,
    name: String,
    root: PathBuf,
    tx: mpsc::Sender<Msg>,
    shared: Arc<Mutex<FShared>>,
    stop: Arc<AtomicBool>,
    sock: Arc<Mutex<Option<TcpStream>>>,
    received: Arc<AtomicU64>,
    /// The last eight (rtt, offset) samples.
    samples: VecDeque<(i64, i64)>,
    /// Pings sent since the clock was (re)started: the first eight go
    /// out quickly.
    pings: u32,
}

/// One connection's state on the follower side.
#[derive(Default)]
struct Session {
    /// The project waiting for its media, and what came after it.
    held: Vec<Msg>,
    waiting: HashSet<String>,
    of: usize,
    /// Files fetched after a `Have`, delivered when complete.
    fetching: HashSet<String>,
    /// The file being received: (name, temp path, open file, bytes).
    part: Option<(String, PathBuf, std::fs::File, u64)>,
    /// The leader's media list (to verify what arrived).
    expect: HashMap<String, MediaInfo>,
    dir: Option<PathBuf>,
}

impl FCtx {
    fn set(&self, st: FState) {
        let mut s = lock(&self.shared);
        if s.state != FState::Independent {
            s.state = st;
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn run(&mut self) {
        let mut ever = false;
        while !self.stopped() {
            let start = now_ns();
            let addr = self
                .addr
                .to_socket_addrs()
                .ok()
                .and_then(|mut a| a.find(|a| a.is_ipv4()).or_else(|| a.next()));
            let conn =
                addr.and_then(|a| TcpStream::connect_timeout(&a, Duration::from_secs(1)).ok());
            if let Some(s) = conn {
                if self.stopped() {
                    break;
                }
                *lock(&self.sock) = s.try_clone().ok();
                ever = true;
                self.session(s);
                *lock(&self.sock) = None;
            }
            if self.stopped() {
                break;
            }
            if ever {
                self.set(FState::Lost);
            }
            let wait = RECONNECT_NS - (now_ns() - start);
            if wait > 0 {
                sleep_ns(wait.min(RECONNECT_NS));
            }
        }
    }

    fn send(&self, s: &mut TcpStream, m: &Msg) -> bool {
        frame(m).map(|f| s.write_all(&f).is_ok()).unwrap_or(false)
    }

    fn session(&mut self, mut s: TcpStream) {
        let _ = s.set_nodelay(true);
        let _ = s.set_read_timeout(Some(Duration::from_millis(20)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
        let hello = Msg::Hello {
            name: self.name.clone(),
            host: host_name(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            proto: PROTO,
        };
        if !self.send(&mut s, &hello) {
            return;
        }
        let mut fr = Reader::default();
        let mut ss = Session::default();
        let mut last_rx = now_ns();
        let mut next_ping = 0i64;
        self.restart_clock();
        let mut hello_ok = false;
        while !self.stopped() {
            let now = now_ns();
            if now >= next_ping {
                let rtt = self.best().map(|c| c.rtt_ns).unwrap_or(0);
                if !self.send(&mut s, &Msg::Ping { t0: now, rtt }) {
                    return;
                }
                self.pings += 1;
                next_ping = now
                    + if self.pings < 8 {
                        FAST_PING_NS
                    } else {
                        PING_NS
                    };
            }
            if fr.fill(&mut s).is_err() {
                return;
            }
            if self.pings == 0 {
                next_ping = 0;
            }
            while let Some(m) = fr.next() {
                let Ok(m) = m else {
                    return;
                };
                last_rx = now_ns();
                self.received.fetch_add(1, Ordering::Relaxed);
                if self.stopped() {
                    return;
                }
                match m {
                    Msg::Hello {
                        name,
                        host,
                        version,
                        proto,
                    } => {
                        if proto != PROTO {
                            self.set(FState::Mismatch(version));
                            sleep_ns(RECONNECT_NS);
                            return;
                        }
                        lock(&self.shared).leader = if host.is_empty() { name } else { host };
                        hello_ok = true;
                        self.set(FState::Following);
                    }
                    Msg::Pong { t0, t1 } => self.pong(t0, t1, last_rx),
                    Msg::Bye => return,
                    m => {
                        if !hello_ok {
                            continue;
                        }
                        if !self.handle(&mut s, &mut ss, m) {
                            return;
                        }
                    }
                }
            }
            if now_ns() - last_rx > LOST_NS {
                return;
            }
        }
    }

    fn pong(&mut self, t0: i64, t1: i64, t2: i64) {
        let rtt = t2 - t0;
        if rtt < 0 {
            return;
        }
        let offset = t1 - (t0 + t2) / 2;
        self.samples.push_back((rtt, offset));
        while self.samples.len() > 8 {
            self.samples.pop_front();
        }
        let b = self.best();
        lock(&self.shared).clock = b;
    }

    /// Forget the clock samples and measure again quickly (at a new
    /// connection, and after a media transfer, whose chunks delayed the
    /// pongs).
    fn restart_clock(&mut self) {
        self.samples.clear();
        self.pings = 0;
        lock(&self.shared).clock = None;
    }

    /// The sample of the lowest round trip, once there are enough.
    fn best(&self) -> Option<Clock> {
        if self.samples.len() < MIN_SAMPLES {
            return None;
        }
        self.samples
            .iter()
            .min_by_key(|s| s.0)
            .map(|&(rtt_ns, offset_ns)| Clock { offset_ns, rtt_ns })
    }

    fn deliver(&self, ss: &mut Session, m: Msg) {
        if !ss.waiting.is_empty() {
            if ss.held.len() < HELD_MAX || !matches!(m, Msg::Params { .. } | Msg::Transport { .. })
            {
                ss.held.push(m);
            }
            return;
        }
        let _ = self.tx.send(m);
    }

    /// One message after Hello; false ends the session.
    fn handle(&mut self, s: &mut TcpStream, ss: &mut Session, m: Msg) -> bool {
        match m {
            Msg::Project {
                project,
                version,
                media,
            } => {
                let dir = self.root.join(folder_name(&project.name));
                let _ = std::fs::create_dir_all(&dir);
                lock(&self.shared).dir = Some(dir.clone());
                ss.dir = Some(dir.clone());
                ss.held.clear();
                ss.part = None;
                ss.expect = media.iter().map(|i| (i.file.clone(), i.clone())).collect();
                let need: Vec<String> = media
                    .iter()
                    .filter(|i| !have_file(&dir, i))
                    .map(|i| i.file.clone())
                    .collect();
                ss.waiting = need.iter().cloned().collect();
                ss.of = need.len();
                let msg = Msg::Project {
                    project,
                    version,
                    media,
                };
                if need.is_empty() {
                    self.set(FState::Following);
                    let _ = self.tx.send(msg);
                } else {
                    self.set(FState::Media {
                        done: 0,
                        of: need.len(),
                    });
                    ss.held.push(msg);
                    if !self.send(s, &Msg::Want { files: need }) {
                        return false;
                    }
                }
            }
            Msg::Have { file, size, hash } => {
                let i = MediaInfo {
                    file: file.clone(),
                    size,
                    hash,
                };
                ss.expect.insert(file.clone(), i.clone());
                let Some(dir) = ss.dir.clone() else {
                    return true;
                };
                if !have_file(&dir, &i) && ss.fetching.insert(file.clone()) {
                    return self.send(s, &Msg::Want { files: vec![file] });
                }
            }
            Msg::Media {
                file,
                offset,
                total,
                data,
                gone,
            } => self.media(ss, file, offset, total, &data, gone),
            m => self.deliver(ss, m),
        }
        true
    }

    /// A media chunk: append to the temp file; at the end check and move
    /// it in place.
    fn media(
        &mut self,
        ss: &mut Session,
        file: String,
        offset: u64,
        total: u64,
        data: &str,
        gone: bool,
    ) {
        let Some(dir) = ss.dir.clone() else {
            return;
        };
        let ok = !gone && total <= MAX_MEDIA_FILE && safe_rel(&file).is_some();
        let mut done = false;
        if ok {
            if offset == 0 {
                ss.part = None;
                let rel = safe_rel(&file).unwrap_or_default();
                let target = dir.join(&rel);
                if let Some(p) = target.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let tmp = target.with_extension("mirror-part");
                if let Ok(f) = std::fs::File::create(&tmp) {
                    ss.part = Some((file.clone(), tmp, f, 0));
                }
            }
            let mut fail = false;
            if let Some((name, _, f, n)) = ss.part.as_mut() {
                if *name == file && *n == offset {
                    match b64_decode(data) {
                        Some(b) if *n + b.len() as u64 <= total => {
                            fail = f.write_all(&b).is_err();
                            *n += b.len() as u64;
                            done = *n == total;
                        }
                        _ => fail = true,
                    }
                } else {
                    fail = true;
                }
            }
            if fail {
                if let Some((_, tmp, _, _)) = ss.part.take() {
                    let _ = std::fs::remove_file(tmp);
                }
            }
        }
        let finished = done || !ok || ss.part.is_none();
        if !finished {
            return;
        }
        let mut placed = false;
        if done {
            if let Some((_, tmp, f, _)) = ss.part.take() {
                let _ = f.sync_all();
                drop(f);
                let target = dir.join(safe_rel(&file).unwrap_or_default());
                let good = media_hash(&tmp)
                    .ok()
                    .map(|(sz, h)| {
                        ss.expect
                            .get(&file)
                            .map(|e| e.size == sz && e.hash == h)
                            .unwrap_or(true)
                    })
                    .unwrap_or(false);
                if good && std::fs::rename(&tmp, &target).is_ok() {
                    placed = true;
                } else {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
        // Done with this file (placed or not): release what waited for it.
        if ss.waiting.remove(&file) {
            let left = ss.waiting.len();
            self.set(FState::Media {
                done: ss.of - left,
                of: ss.of,
            });
            if left == 0 {
                self.restart_clock();
                self.set(FState::Following);
                for m in std::mem::take(&mut ss.held) {
                    let _ = self.tx.send(m);
                }
            }
        } else if ss.fetching.remove(&file) && placed {
            if let Some(i) = ss.expect.get(&file).cloned() {
                self.deliver(
                    ss,
                    Msg::Have {
                        file: i.file,
                        size: i.size,
                        hash: i.hash,
                    },
                );
            }
        }
    }
}

/// The follower's folder for a project: `<name> (mirror)`, made safe.
pub fn folder_name(project: &str) -> String {
    let clean: String = project
        .chars()
        .map(|c| if c == '/' || c == '\0' { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_start_matches('.');
    let clean = if clean.is_empty() { "project" } else { clean };
    format!("{clean} (mirror)")
}

fn have_file(dir: &Path, i: &MediaInfo) -> bool {
    let Some(rel) = safe_rel(&i.file) else {
        // Never fetched: counts as present (nothing can be done).
        return true;
    };
    media_hash(&dir.join(rel))
        .map(|(s, h)| s == i.size && h == i.hash)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests;
