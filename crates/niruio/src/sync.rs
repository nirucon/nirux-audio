//! NIRU SYNC: one tempo, one beat and one PLAY for the standalone apps.
//!
//! Every app that runs with sync on (AUTO, the default) joins a group:
//! the apps on this computer, and with LAN on also the apps on other
//! computers in the local network that have LAN on. The group shares a
//! *timeline*: a tempo, where beat 0 lies in time (so the bar and the
//! beat), and whether it plays. The timeline runs all the time (like a
//! metronome nobody hears); PLAY in any app starts every app at beat 0 a
//! moment later, STOP stops them all. Changing the tempo in any app
//! changes it for all (the last change wins).
//!
//! * **Lead and follow.** The app that has run the longest leads: it is
//!   the one that sends MIDI clock (see [`crate::midi::ClockOut`]) and the
//!   one the others name. Leading is only a role: every app holds the
//!   whole timeline, so when the leader quits the next oldest takes over
//!   and nothing moves. An app that follows an external MIDI clock (MIDI
//!   CLOCK IN) leads before any other and puts the clock's tempo and start
//!   on the timeline.
//! * **The timeline.** `beat(t) = anchor_beat + (t - anchor_ns) * tempo /
//!   60 s` with `t` on CLOCK_MONOTONIC. Every change makes a new anchor
//!   with a higher version (a Lamport counter, ties broken by the app's
//!   random id); every app keeps the highest version it has seen, so the
//!   group agrees without a server. A tempo change anchors at the moment
//!   it is made, so the beat does not jump.
//! * **Transport.** UDP. On this computer every app binds a port on
//!   127.0.0.1 and writes it to a file in a private folder
//!   (`$XDG_RUNTIME_DIR/nirux-audio-sync`, mode 0700); the apps send to
//!   each other's ports with a random token from that folder, so other
//!   users cannot take part. With LAN on, the messages also go to the
//!   multicast group 239.255.73.77 port 47677 (time to live 1: never past
//!   the local network). Apps on the same computer share CLOCK_MONOTONIC
//!   (the kernel's boot id tells); with another computer the clock offset
//!   is measured by ping and pong (the reply with the shortest round trip
//!   of the last few counts).
//! * **In the audio thread.** [`Follower`] turns the timeline into each
//!   block's song position without a lock or a system call beyond reading
//!   the clock: a delay-locked loop smooths the time the blocks come at,
//!   the position is taken where the block will be heard (the output
//!   latency added), and small differences are closed by nudging the
//!   tempo a little (never more than 3 %) instead of stepping.
//!
//! No Ableton Link and no other library: this is NIRUX's own protocol,
//! simple on purpose. It only carries timing; no sound and no notes.
use std::collections::HashMap;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// The LAN multicast group and port.
pub const LAN_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 73, 77);
pub const LAN_PORT: u16 = 47677;
/// Every app says it is there this often (ns).
const HEARTBEAT_NS: i64 = 100_000_000;
/// An app not heard for this long is gone.
const PEER_TIMEOUT_NS: i64 = 700_000_000;
/// A new app listens this long for a group before it starts its own.
const JOIN_WAIT_NS: i64 = 300_000_000;
/// PLAY and a tempo change take effect this long after they are made:
/// every app has the message by then and switches at the same moment
/// (see [`Piecewise`]).
pub const START_LEAD_NS: i64 = 50_000_000;
/// Other computers are pinged this often for the clock offset.
const PING_NS: i64 = 500_000_000;
const MAGIC: &[u8; 4] = b"NSY1";
const MSG_LEN: usize = 112;

/// CLOCK_MONOTONIC in nanoseconds.
#[allow(clippy::unnecessary_cast)] // time_t and c_long are i64 here, not everywhere
pub fn now_ns() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid out pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as i64 * 1_000_000_000 + ts.tv_nsec as i64
}

// ---------------------------------------------------------------- the timeline

/// Tempo, phase and play state, on this computer's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    /// Beats (quarter notes) per minute.
    pub tempo: f64,
    /// A moment (CLOCK_MONOTONIC ns) and the beat at it.
    pub anchor_ns: i64,
    pub anchor_beat: f64,
    /// The group plays (from beat 0 on).
    pub playing: bool,
}

impl Timeline {
    pub fn new(tempo: f64, now: i64) -> Timeline {
        Timeline {
            tempo: clamp_tempo(tempo),
            anchor_ns: now,
            anchor_beat: 0.0,
            playing: false,
        }
    }

    /// The beat at `t` (ns).
    pub fn beat_at(&self, t: i64) -> f64 {
        self.anchor_beat + (t - self.anchor_ns) as f64 * self.tempo / 60e9
    }

    /// The moment (ns) beat `b` comes.
    pub fn time_at(&self, b: f64) -> i64 {
        self.anchor_ns + ((b - self.anchor_beat) * 60e9 / self.tempo).round() as i64
    }

    /// The same beat now, at a new tempo from now on.
    pub fn retempo(&self, tempo: f64, now: i64) -> Timeline {
        Timeline {
            tempo: clamp_tempo(tempo),
            anchor_ns: now,
            anchor_beat: self.beat_at(now),
            playing: self.playing,
        }
    }

    /// Playing from beat 0 at `at`.
    pub fn started(&self, at: i64) -> Timeline {
        Timeline {
            tempo: self.tempo,
            anchor_ns: at,
            anchor_beat: 0.0,
            playing: true,
        }
    }

    /// Stopped; the beat runs on.
    pub fn stopped(&self) -> Timeline {
        Timeline {
            playing: false,
            ..*self
        }
    }
}

/// Tempi the group takes (BPM).
pub fn clamp_tempo(t: f64) -> f64 {
    if t.is_finite() {
        t.clamp(20.0, 400.0)
    } else {
        120.0
    }
}

/// The timeline with its version: the one with the higher (version,
/// writer) wins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub tl: Timeline,
    pub version: u64,
    pub writer: u64,
}

impl State {
    fn newer_than(&self, o: &State) -> bool {
        (self.version, self.writer) > (o.version, o.writer)
    }
}

// ---------------------------------------------------------------- the shared view (lock-free)

/// What the audio thread and the app read: the timeline behind a seqlock
/// (one writer, the sync thread or a call holding its lock), and the
/// group's status.
#[derive(Debug, Default)]
pub struct Shared {
    seq: AtomicU64,
    tempo: AtomicU64,
    anchor_ns: AtomicI64,
    anchor_beat: AtomicU64,
    playing: AtomicBool,
    /// Sync is running (AUTO).
    active: AtomicBool,
    /// This app leads.
    leader: AtomicBool,
    /// Other apps in the group.
    peers: AtomicU32,
    /// The leading app's name (another one's), for the status line.
    leader_name: Mutex<String>,
    /// A timeline exists (joined or started).
    ready: AtomicBool,
    /// The timeline's version and writer (kept when sync restarts).
    version: AtomicU64,
    writer: AtomicU64,
}

impl Shared {
    pub fn new() -> Arc<Shared> {
        Arc::new(Shared::default())
    }

    fn store(&self, tl: &Timeline) {
        self.seq.fetch_add(1, Ordering::AcqRel);
        self.tempo.store(tl.tempo.to_bits(), Ordering::Relaxed);
        self.anchor_ns.store(tl.anchor_ns, Ordering::Relaxed);
        self.anchor_beat
            .store(tl.anchor_beat.to_bits(), Ordering::Relaxed);
        self.playing.store(tl.playing, Ordering::Relaxed);
        self.seq.fetch_add(1, Ordering::Release);
        self.ready.store(true, Ordering::Release);
    }

    /// The timeline now (None before sync has one). Real-time safe: no
    /// lock, no allocation.
    pub fn timeline(&self) -> Option<Timeline> {
        if !self.ready.load(Ordering::Acquire) {
            return None;
        }
        loop {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let tl = Timeline {
                tempo: f64::from_bits(self.tempo.load(Ordering::Relaxed)),
                anchor_ns: self.anchor_ns.load(Ordering::Relaxed),
                anchor_beat: f64::from_bits(self.anchor_beat.load(Ordering::Relaxed)),
                playing: self.playing.load(Ordering::Relaxed),
            };
            std::sync::atomic::fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return Some(tl);
            }
        }
    }

    /// Sync runs (the app follows the timeline).
    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn leader(&self) -> bool {
        self.leader.load(Ordering::Relaxed)
    }

    pub fn peers(&self) -> u32 {
        self.peers.load(Ordering::Relaxed)
    }

    pub fn leader_name(&self) -> String {
        self.leader_name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

// ---------------------------------------------------------------- the wire

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hello = 1,
    Bye = 2,
    Ping = 3,
    Pong = 4,
}

/// One message (112 bytes, little-endian).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Msg {
    kind: Kind,
    /// Bit 0: the sender leads; bit 1: it follows an external MIDI clock.
    flags: u8,
    id: u64,
    boot: u64,
    token: [u8; 16],
    /// Hello: how long the sender has run (ms). Ping/Pong: the ping's
    /// send time on the pinger's clock.
    age_or_t0: i64,
    version: u64,
    writer: u64,
    tempo: f64,
    /// On the sender's clock.
    anchor_ns: i64,
    anchor_beat: f64,
    /// The sender's clock when sent.
    sent_ns: i64,
    playing: bool,
    name: [u8; 15],
}

const F_LEADER: u8 = 1;
const F_EXTERNAL: u8 = 2;

impl Msg {
    fn encode(&self) -> [u8; MSG_LEN] {
        let mut b = [0u8; MSG_LEN];
        b[0..4].copy_from_slice(MAGIC);
        b[4] = self.kind as u8;
        b[5] = self.flags;
        b[6] = self.playing as u8;
        b[8..16].copy_from_slice(&self.id.to_le_bytes());
        b[16..24].copy_from_slice(&self.boot.to_le_bytes());
        b[24..40].copy_from_slice(&self.token);
        b[40..48].copy_from_slice(&self.age_or_t0.to_le_bytes());
        b[48..56].copy_from_slice(&self.version.to_le_bytes());
        b[56..64].copy_from_slice(&self.writer.to_le_bytes());
        b[64..72].copy_from_slice(&self.tempo.to_le_bytes());
        b[72..80].copy_from_slice(&self.anchor_ns.to_le_bytes());
        b[80..88].copy_from_slice(&self.anchor_beat.to_le_bytes());
        b[88..96].copy_from_slice(&self.sent_ns.to_le_bytes());
        b[96] = self.name.iter().position(|c| *c == 0).unwrap_or(15) as u8;
        b[97..112].copy_from_slice(&self.name);
        b
    }

    fn decode(b: &[u8]) -> Option<Msg> {
        if b.len() != MSG_LEN || &b[0..4] != MAGIC {
            return None;
        }
        let u = |r: std::ops::Range<usize>| u64::from_le_bytes(b[r].try_into().unwrap_or([0; 8]));
        let kind = match b[4] {
            1 => Kind::Hello,
            2 => Kind::Bye,
            3 => Kind::Ping,
            4 => Kind::Pong,
            _ => return None,
        };
        let mut token = [0u8; 16];
        token.copy_from_slice(&b[24..40]);
        let mut name = [0u8; 15];
        name.copy_from_slice(&b[97..112]);
        let m = Msg {
            kind,
            flags: b[5],
            playing: b[6] != 0,
            id: u(8..16),
            boot: u(16..24),
            token,
            age_or_t0: u(40..48) as i64,
            version: u(48..56),
            writer: u(56..64),
            tempo: f64::from_bits(u(64..72)),
            anchor_ns: u(72..80) as i64,
            anchor_beat: f64::from_bits(u(80..88)),
            sent_ns: u(88..96) as i64,
            name,
        };
        if kind == Kind::Hello && !(m.tempo.is_finite() && m.anchor_beat.is_finite()) {
            return None;
        }
        Some(m)
    }

    fn name(&self) -> String {
        let end = self.name.iter().position(|c| *c == 0).unwrap_or(15);
        String::from_utf8_lossy(&self.name[..end]).into_owned()
    }
}

fn name_bytes(s: &str) -> [u8; 15] {
    let mut n = [0u8; 15];
    // Whole characters only.
    let mut end = 0;
    for (i, c) in s.char_indices() {
        if i + c.len_utf8() > 15 {
            break;
        }
        end = i + c.len_utf8();
    }
    n[..end].copy_from_slice(&s.as_bytes()[..end]);
    n
}

// ---------------------------------------------------------------- the group logic (no I/O)

/// Where a message came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// This computer (the port file folder).
    Local,
    /// The LAN group.
    Lan(SocketAddr),
}

/// Where a message goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    All,
    Lan(SocketAddr),
}

#[derive(Clone, Debug)]
struct Peer {
    name: String,
    /// When it started, on our clock (for who leads).
    started: i64,
    last_seen: i64,
    /// Its clock minus ours (ns), when known: 0 on this computer.
    offset: Option<i64>,
    /// (round trip, offset) of the last pongs.
    pongs: Vec<(i64, i64)>,
    external: bool,
    lan: Option<SocketAddr>,
}

/// The group as one app sees it (no sockets: the tests drive it).
pub struct Node {
    id: u64,
    boot: u64,
    token: [u8; 16],
    name: [u8; 15],
    started: i64,
    state: State,
    /// No group was found yet (until JOIN_WAIT passes, then our own).
    joined: bool,
    /// A group was heard (on another computer: followed once its clock
    /// offset is known; never overruled by a timeline of our own).
    heard_group: bool,
    max_version: u64,
    peers: HashMap<u64, Peer>,
    last_hello: i64,
    last_ping: i64,
    external: bool,
}

impl Node {
    pub fn new(id: u64, boot: u64, token: [u8; 16], name: &str, tempo: f64, now: i64) -> Node {
        Node {
            id,
            boot,
            token,
            name: name_bytes(name),
            started: now,
            state: State {
                tl: Timeline::new(tempo, now),
                version: 0,
                writer: id,
            },
            joined: false,
            heard_group: false,
            max_version: 0,
            peers: HashMap::new(),
            last_hello: i64::MIN / 2,
            last_ping: i64::MIN / 2,
            external: false,
        }
    }

    /// Start from a timeline this app already had (sync restarted, LAN
    /// switched): nothing moves.
    pub fn resume(&mut self, s: State) {
        self.state = s;
        self.max_version = s.version;
        self.joined = s.version > 0;
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn timeline(&self) -> Timeline {
        self.state.tl
    }

    /// Apps heard now (not counting this one).
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// The leading app's id: one following an external clock first, then
    /// the one that has run longest, then the lowest id.
    pub fn leader(&self) -> u64 {
        let mut best = (
            self.external,
            std::cmp::Reverse(self.started),
            std::cmp::Reverse(self.id),
        );
        let mut id = self.id;
        for (pid, p) in self.peers.iter() {
            let k = (
                p.external,
                std::cmp::Reverse(p.started),
                std::cmp::Reverse(*pid),
            );
            if k > best {
                best = k;
                id = *pid;
            }
        }
        id
    }

    pub fn is_leader(&self) -> bool {
        self.leader() == self.id
    }

    /// The leading app's name ("" when it is this one).
    pub fn leader_name(&self) -> String {
        let l = self.leader();
        self.peers
            .get(&l)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    /// This app follows an external MIDI clock (it leads then).
    pub fn set_external(&mut self, on: bool) {
        self.external = on;
    }

    /// A new tempo from this app.
    pub fn set_tempo(&mut self, tempo: f64, now: i64) -> Vec<(To, Msg)> {
        let tempo = clamp_tempo(tempo);
        if (tempo - self.state.tl.tempo).abs() < 1e-6 {
            return Vec::new();
        }
        let tl = self.state.tl.retempo(tempo, now + START_LEAD_NS);
        self.write_at(tl, now)
    }

    /// PLAY (from beat 0, a moment from now) or STOP.
    pub fn set_playing(&mut self, on: bool, now: i64) -> Vec<(To, Msg)> {
        if on == self.state.tl.playing {
            return Vec::new();
        }
        let tl = if on {
            self.state.tl.started(now + START_LEAD_NS)
        } else {
            self.state.tl.stopped()
        };
        self.write_at(tl, now)
    }

    /// A whole new timeline (an external clock places it).
    pub fn set_timeline(&mut self, tl: Timeline, now: i64) -> Vec<(To, Msg)> {
        self.write_at(tl, now)
    }

    fn write_at(&mut self, tl: Timeline, now: i64) -> Vec<(To, Msg)> {
        self.max_version += 1;
        self.state = State {
            tl,
            version: self.max_version,
            writer: self.id,
        };
        self.joined = true;
        self.last_hello = now;
        vec![(To::All, self.hello(now))]
    }

    fn hello(&self, now: i64) -> Msg {
        Msg {
            kind: Kind::Hello,
            flags: if self.is_leader() { F_LEADER } else { 0 }
                | if self.external { F_EXTERNAL } else { 0 },
            id: self.id,
            boot: self.boot,
            token: self.token,
            age_or_t0: ((now - self.started) / 1_000_000).max(0),
            version: self.state.version,
            writer: self.state.writer,
            tempo: self.state.tl.tempo,
            anchor_ns: self.state.tl.anchor_ns,
            anchor_beat: self.state.tl.anchor_beat,
            sent_ns: now,
            playing: self.state.tl.playing,
            name: self.name,
        }
    }

    /// The goodbye a quitting app sends.
    fn bye(&self, now: i64) -> Msg {
        Msg {
            kind: Kind::Bye,
            ..self.hello(now)
        }
    }

    /// Time passes: hellos, pings, apps that went quiet, our own group
    /// when none was found.
    pub fn tick(&mut self, now: i64) -> Vec<(To, Msg)> {
        let mut out = Vec::new();
        self.peers
            .retain(|_, p| now - p.last_seen < PEER_TIMEOUT_NS);
        if !self.joined && !self.heard_group && now - self.started >= JOIN_WAIT_NS {
            // Nobody there: our own timeline becomes the group's.
            let tl = self.state.tl;
            out.extend(self.write_at(tl, now));
        }
        if now - self.last_hello >= HEARTBEAT_NS {
            self.last_hello = now;
            out.push((To::All, self.hello(now)));
        }
        if now - self.last_ping >= PING_NS {
            self.last_ping = now;
            for p in self.peers.values() {
                if let Some(a) = p.lan.filter(|_| p.offset != Some(0)) {
                    out.push((
                        To::Lan(a),
                        Msg {
                            kind: Kind::Ping,
                            age_or_t0: now,
                            ..self.hello(now)
                        },
                    ));
                }
            }
        }
        out
    }

    /// A message arrived at `now`.
    pub fn receive(&mut self, raw: &[u8], from: From, now: i64) -> Vec<(To, Msg)> {
        let Some(m) = Msg::decode(raw) else {
            return Vec::new();
        };
        if m.id == self.id {
            return Vec::new();
        }
        let same_boot = m.boot == self.boot;
        // On this computer only with the folder's token (other users
        // cannot read it).
        if (matches!(from, From::Local) || same_boot) && m.token != self.token {
            return Vec::new();
        }
        match m.kind {
            Kind::Bye => {
                self.peers.remove(&m.id);
                Vec::new()
            }
            Kind::Ping => match from {
                From::Lan(a) => vec![(
                    To::Lan(a),
                    Msg {
                        kind: Kind::Pong,
                        age_or_t0: m.age_or_t0,
                        ..self.hello(now)
                    },
                )],
                From::Local => Vec::new(),
            },
            Kind::Pong => {
                if let Some(p) = self.peers.get_mut(&m.id) {
                    let rtt = now - m.age_or_t0;
                    if (0..1_000_000_000).contains(&rtt) {
                        let off = m.sent_ns - (m.age_or_t0 + rtt / 2);
                        p.pongs.push((rtt, off));
                        if p.pongs.len() > 8 {
                            p.pongs.remove(0);
                        }
                        p.offset = p.pongs.iter().min_by_key(|x| x.0).map(|x| x.1);
                    }
                }
                Vec::new()
            }
            Kind::Hello => {
                let lan = match from {
                    From::Lan(a) => Some(a),
                    From::Local => None,
                };
                let started = now - m.age_or_t0 * 1_000_000;
                let p = self.peers.entry(m.id).or_insert_with(|| Peer {
                    name: m.name(),
                    started,
                    last_seen: now,
                    offset: same_boot.then_some(0),
                    pongs: Vec::new(),
                    external: false,
                    lan,
                });
                p.last_seen = now;
                p.external = m.flags & F_EXTERNAL != 0;
                if p.lan.is_none() {
                    p.lan = lan;
                }
                // The start time is only an estimate across computers:
                // moved only when far off, so the leader does not flap.
                if (p.started - started).abs() > 1_000_000_000 {
                    p.started = started;
                }
                let offset = p.offset;
                self.max_version = self.max_version.max(m.version);
                if m.version > 0 {
                    self.heard_group = true;
                }
                let theirs = State {
                    tl: Timeline {
                        tempo: clamp_tempo(m.tempo),
                        anchor_ns: m.anchor_ns,
                        anchor_beat: m.anchor_beat,
                        playing: m.playing,
                    },
                    version: m.version,
                    writer: m.writer,
                };
                if m.version > 0 && theirs.newer_than(&self.state) {
                    if let Some(off) = offset {
                        let mut s = theirs;
                        s.tl.anchor_ns -= off;
                        self.state = s;
                        self.joined = true;
                    }
                }
                Vec::new()
            }
        }
    }
}

// ---------------------------------------------------------------- the running sync

/// How an app takes part.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The app's name as others show it ("NIRUPULSE").
    pub name: String,
    /// Also the local network (multicast).
    pub lan: bool,
    /// The tempo the app brings (used when it is the first).
    pub tempo: f64,
    /// The folder of port files (None: `default_dir()`).
    pub dir: Option<PathBuf>,
    /// The LAN port (tests use their own).
    pub lan_port: u16,
}

impl Config {
    pub fn new(name: &str, tempo: f64) -> Config {
        Config {
            name: name.to_string(),
            lan: false,
            tempo,
            dir: None,
            lan_port: LAN_PORT,
        }
    }
}

/// `$NIRUAPP_SYNC_DIR`, else `$XDG_RUNTIME_DIR/nirux-audio-sync`, else a
/// folder in /tmp with the user id in its name.
pub fn default_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NIRUAPP_SYNC_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return d;
    }
    match std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
    {
        Some(d) => d.join("nirux-audio-sync"),
        // SAFETY: getuid cannot fail.
        None => {
            std::env::temp_dir().join(format!("nirux-audio-sync-{}", unsafe { libc::getuid() }))
        }
    }
}

fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok()
    {
        return u64::from_le_bytes(b);
    }
    // SAFETY: getpid cannot fail.
    (now_ns() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ unsafe { libc::getpid() } as u64
}

fn fnv(s: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// This boot of this computer (apps with the same share their clock).
fn boot_id() -> u64 {
    match std::fs::read("/proc/sys/kernel/random/boot_id") {
        Ok(b) => fnv(&b),
        Err(_) => fnv(b"no boot id"),
    }
}

/// The private folder and its token (made when missing).
fn prepare_dir(dir: &Path) -> std::io::Result<[u8; 16]> {
    std::fs::create_dir_all(dir)?;
    let meta = std::fs::metadata(dir)?;
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    if std::os::unix::fs::MetadataExt::uid(&meta) != uid {
        return Err(std::io::Error::other(
            "the sync folder belongs to another user",
        ));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let path = dir.join("token");
    let mut token = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open(&path) {
        if f.read_exact(&mut token).is_ok() {
            return Ok(token);
        }
    }
    token[..8].copy_from_slice(&random_u64().to_le_bytes());
    token[8..].copy_from_slice(&random_u64().to_le_bytes());
    let tmp = dir.join(format!("token.{}", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&token)?;
    }
    // Two first apps at once: the first rename wins, both read it back.
    if std::fs::hard_link(&tmp, &path).is_err() {
        // Already there.
    }
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::File::open(&path)?;
    f.read_exact(&mut token)?;
    Ok(token)
}

fn pid_alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks.
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH))
}

/// The other apps' ports (stale files of dead apps are removed).
fn scan_ports(dir: &Path, own: u16) -> Vec<u16> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return v;
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(port) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".peer"))
            .and_then(|p| p.parse::<u16>().ok())
        else {
            continue;
        };
        if port == own {
            continue;
        }
        let pid = std::fs::read_to_string(e.path())
            .ok()
            .and_then(|t| {
                t.split_whitespace()
                    .next()
                    .and_then(|p| p.parse::<i32>().ok())
            })
            .unwrap_or(0);
        if pid_alive(pid) {
            v.push(port);
        } else {
            let _ = std::fs::remove_file(e.path());
        }
    }
    v.sort_unstable();
    v
}

/// The LAN socket: the multicast port shared by every app on this
/// computer (SO_REUSEADDR and SO_REUSEPORT), the group joined, time to
/// live 1.
fn lan_socket(port: u16) -> std::io::Result<UdpSocket> {
    // SAFETY: plain socket calls with valid arguments; the descriptor is
    // owned by the UdpSocket made from it (or closed on failure).
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let sock = UdpSocket::from_raw_fd(fd);
        let one: libc::c_int = 1;
        for opt in [libc::SO_REUSEADDR, libc::SO_REUSEPORT] {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                opt,
                &one as *const _ as *const libc::c_void,
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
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
        sock.join_multicast_v4(&LAN_GROUP, &Ipv4Addr::UNSPECIFIED)?;
        sock.set_multicast_ttl_v4(1)?;
        sock.set_multicast_loop_v4(true)?;
        sock.set_nonblocking(true)?;
        Ok(sock)
    }
}

struct Io {
    node: Node,
    local: UdpSocket,
    lan: Option<UdpSocket>,
    lan_port: u16,
    ports: Vec<u16>,
}

impl Io {
    fn send(&self, out: Vec<(To, Msg)>) {
        for (to, m) in out {
            let b = m.encode();
            match to {
                To::All => {
                    for p in &self.ports {
                        let _ = self
                            .local
                            .send_to(&b, SocketAddrV4::new(Ipv4Addr::LOCALHOST, *p));
                    }
                    if let Some(s) = &self.lan {
                        let _ = s.send_to(&b, SocketAddrV4::new(LAN_GROUP, self.lan_port));
                    }
                }
                To::Lan(a) => {
                    if let Some(s) = &self.lan {
                        let _ = s.send_to(&b, a);
                    }
                }
            }
        }
    }

    fn publish(&self, shared: &Shared) {
        shared.store(&self.node.timeline());
        shared
            .leader
            .store(self.node.is_leader(), Ordering::Relaxed);
        shared
            .peers
            .store(self.node.peer_count() as u32, Ordering::Relaxed);
        let name = self.node.leader_name();
        let mut n = shared.leader_name.lock().unwrap_or_else(|e| e.into_inner());
        if *n != name {
            *n = name;
        }
    }
}

/// A running sync: a thread with the sockets. Dropping it says goodbye.
pub struct Sync {
    io: Arc<Mutex<Io>>,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    file: PathBuf,
}

impl Sync {
    /// Join (or start) the group. `shared` is what the audio thread reads;
    /// a timeline it already holds is carried on.
    pub fn start(cfg: &Config, shared: Arc<Shared>) -> Result<Sync, String> {
        let dir = cfg.dir.clone().unwrap_or_else(default_dir);
        let token = prepare_dir(&dir).map_err(|e| format!("sync folder {}: {e}", dir.display()))?;
        let local = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .map_err(|e| format!("sync socket: {e}"))?;
        local
            .set_nonblocking(true)
            .map_err(|e| format!("sync socket: {e}"))?;
        let port = local.local_addr().map(|a| a.port()).unwrap_or(0);
        let lan = if cfg.lan {
            match lan_socket(cfg.lan_port) {
                Ok(s) => Some(s),
                Err(e) => return Err(format!("LAN sync: {e}")),
            }
        } else {
            None
        };
        let now = now_ns();
        let mut node = Node::new(random_u64(), boot_id(), token, &cfg.name, cfg.tempo, now);
        if let Some(tl) = shared.timeline().filter(|_| shared.version() > 0) {
            node.resume(State {
                tl,
                version: shared.version(),
                writer: shared.writer(),
            });
        }
        let file = dir.join(format!("{port}.peer"));
        std::fs::write(&file, format!("{} {:x}\n", std::process::id(), node.id))
            .map_err(|e| format!("sync folder: {e}"))?;
        let ports = scan_ports(&dir, port);
        let io = Arc::new(Mutex::new(Io {
            node,
            local,
            lan,
            lan_port: cfg.lan_port,
            ports,
        }));
        shared.active.store(true, Ordering::Release);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let io = io.clone();
            let shared = shared.clone();
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("niru-sync".into())
                .spawn(move || run(io, shared, stop, dir, port))
                .map_err(|e| format!("sync thread: {e}"))?
        };
        Ok(Sync {
            io,
            shared,
            stop,
            thread: Some(thread),
            file,
        })
    }

    fn with(&self, f: impl FnOnce(&mut Node, i64) -> Vec<(To, Msg)>) {
        let mut io = self.io.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ns();
        let out = f(&mut io.node, now);
        let s = io.node.state();
        self.shared.remember(&s);
        io.publish(&self.shared);
        io.send(out);
    }

    /// A new tempo for the whole group.
    pub fn set_tempo(&self, bpm: f64) {
        self.with(|n, now| n.set_tempo(bpm, now));
    }

    /// PLAY or STOP for the whole group.
    pub fn set_playing(&self, on: bool) {
        self.with(|n, now| n.set_playing(on, now));
    }

    /// Place the timeline (an external MIDI clock).
    pub fn set_timeline(&self, tl: Timeline) {
        self.with(|n, now| n.set_timeline(tl, now));
    }

    /// This app follows an external MIDI clock (it leads).
    pub fn set_external(&self, on: bool) {
        self.with(|n, _| {
            n.set_external(on);
            Vec::new()
        });
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}

impl Drop for Sync {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(&self.file);
        self.shared.active.store(false, Ordering::Release);
        self.shared.leader.store(false, Ordering::Relaxed);
        self.shared.peers.store(0, Ordering::Relaxed);
    }
}

impl Shared {
    /// Tests: a timeline and a role without a running sync.
    #[cfg(test)]
    pub(crate) fn test_set(&self, tl: &Timeline, active: bool, leader: bool) {
        self.store(tl);
        self.active.store(active, Ordering::Release);
        self.leader.store(leader, Ordering::Relaxed);
    }

    fn remember(&self, s: &State) {
        self.version.store(s.version, Ordering::Relaxed);
        self.writer.store(s.writer, Ordering::Relaxed);
    }
    fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }
    fn writer(&self) -> u64 {
        self.writer.load(Ordering::Relaxed)
    }
}

fn run(io: Arc<Mutex<Io>>, shared: Arc<Shared>, stop: Arc<AtomicBool>, dir: PathBuf, own: u16) {
    let (lfd, nfd) = {
        let g = io.lock().unwrap_or_else(|e| e.into_inner());
        (
            g.local.as_raw_fd(),
            g.lan.as_ref().map(|s| s.as_raw_fd()).unwrap_or(-1),
        )
    };
    let mut buf = [0u8; 256];
    let mut last_scan = now_ns();
    while !stop.load(Ordering::Acquire) {
        let mut fds = [
            libc::pollfd {
                fd: lfd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: nfd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: two valid pollfd entries (a negative fd is ignored).
        unsafe { libc::poll(fds.as_mut_ptr(), 2, 20) };
        let now = now_ns();
        let mut g = io.lock().unwrap_or_else(|e| e.into_inner());
        let mut got: Vec<(usize, From)> = Vec::new();
        let mut bufs: Vec<[u8; 256]> = Vec::new();
        if fds[0].revents & libc::POLLIN != 0 {
            while let Ok((n, a)) = g.local.recv_from(&mut buf) {
                // A new app is heard before its file is scanned: answer
                // it at once (it waits only a moment for a group).
                if n == MSG_LEN && a.ip().is_loopback() && !g.ports.contains(&a.port()) {
                    g.ports.push(a.port());
                }
                bufs.push(buf);
                got.push((n, From::Local));
            }
        }
        if fds[1].revents & libc::POLLIN != 0 {
            if let Some(s) = g.lan.as_ref() {
                while let Ok((n, a)) = s.recv_from(&mut buf) {
                    bufs.push(buf);
                    got.push((n, From::Lan(a)));
                }
            }
        }
        for (b, (n, from)) in bufs.iter().zip(got) {
            let out = g.node.receive(&b[..n.min(b.len())], from, now);
            g.send(out);
        }
        if now - last_scan > 1_000_000_000 {
            last_scan = now;
            g.ports = scan_ports(&dir, own);
        }
        let out = g.node.tick(now);
        g.send(out);
        let s = g.node.state();
        shared.remember(&s);
        g.publish(&shared);
    }
    let g = io.lock().unwrap_or_else(|e| e.into_inner());
    let bye = g.node.bye(now_ns());
    g.send(vec![(To::All, bye)]);
}

// ---------------------------------------------------------------- the audio thread's side

/// A delay-locked loop on the blocks' arrival times (F. Adriaensen,
/// "Using a DLL to filter time", 2005): the time a block starts, without
/// the scheduler's jitter, following the sound card's own clock.
#[derive(Clone, Debug, Default)]
pub struct Dll {
    t0: f64,
    t1: f64,
    e2: f64,
    b: f64,
    c: f64,
    n: usize,
    sr: f64,
    on: bool,
}

/// The loop's bandwidth (Hz).
const DLL_BW: f64 = 0.5;

impl Dll {
    /// A block of `n` frames at `sr` arrived at `now` (ns): when it
    /// started, filtered.
    pub fn update(&mut self, now: i64, n: usize, sr: f64) -> f64 {
        let now = now as f64;
        let period = n as f64 / sr * 1e9;
        if !self.on || n != self.n || (sr - self.sr).abs() > 0.5 {
            self.reset(now, n, sr, period);
            return self.t0;
        }
        let e = now - self.t1;
        if e.abs() > 4.0 * period.max(2e6) {
            // A stall or an xrun: start again.
            self.reset(now, n, sr, period);
            return self.t0;
        }
        self.t0 = self.t1;
        self.t1 += self.b * e + self.e2;
        self.e2 += self.c * e;
        self.t0
    }

    fn reset(&mut self, now: f64, n: usize, sr: f64, period: f64) {
        let w = 2.0 * std::f64::consts::PI * DLL_BW * period / 1e9;
        self.b = std::f64::consts::SQRT_2 * w;
        self.c = w * w;
        self.e2 = period;
        self.t0 = now;
        self.t1 = now + period;
        self.n = n;
        self.sr = sr;
        self.on = true;
    }
}

/// One block's place on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// The song position at the block's first frame (quarter notes).
    pub beats: f64,
    /// The tempo for this block (nudged by at most 3 % to close a gap).
    pub tempo: f64,
    /// The group plays at this block (beat 0 has come).
    pub playing: bool,
    /// The timeline's own tempo.
    pub group_tempo: f64,
    /// When the block's first frame is heard (CLOCK_MONOTONIC ns,
    /// filtered).
    pub heard_ns: f64,
}

/// Further than this from the timeline (seconds) the position jumps.
const JUMP_S: f64 = 0.08;
/// A gap is closed over about this long (seconds).
const CHASE_S: f64 = 0.5;
const MAX_NUDGE: f64 = 0.03;

/// The timeline as it changes: a change announced for a moment ahead
/// (PLAY, a new tempo) leaves the old one in effect until then, so every
/// app switches at the same moment, whenever the message reached it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Piecewise {
    cur: Option<Timeline>,
    prev: Option<Timeline>,
}

impl Piecewise {
    /// The timeline now `tl`, seen at `now`.
    pub fn update(&mut self, tl: Timeline, now: i64) {
        if self.cur == Some(tl) {
            return;
        }
        self.prev = match self.cur {
            Some(_) if tl.anchor_ns > now => Some(self.at(now)),
            _ => None,
        };
        self.cur = Some(tl);
    }

    /// The timeline in effect at `t` (None before the first).
    pub fn get(&self, t: i64) -> Option<Timeline> {
        let cur = self.cur?;
        Some(match self.prev {
            Some(p) if t < cur.anchor_ns => p,
            _ => cur,
        })
    }

    fn at(&self, t: i64) -> Timeline {
        self.get(t).unwrap_or(Timeline::new(120.0, 0))
    }

    /// The moment the next change takes effect after `t`, if one waits.
    pub fn switch_after(&self, t: i64) -> Option<i64> {
        let cur = self.cur?;
        (self.prev.is_some() && cur.anchor_ns > t).then_some(cur.anchor_ns)
    }

    pub fn beat_at(&self, t: i64) -> f64 {
        self.at(t).beat_at(t)
    }
}

/// Turns the timeline into each block's position in the audio thread.
#[derive(Clone, Debug, Default)]
pub struct Follower {
    dll: Dll,
    next: Option<f64>,
    pw: Piecewise,
}

impl Follower {
    pub fn new() -> Follower {
        Follower::default()
    }

    /// A block of `n` frames at `sr` that arrived at `now` and is heard
    /// `latency_ns` after it starts. Real-time safe.
    pub fn block(&mut self, tl: &Timeline, now: i64, n: usize, sr: f64, latency_ns: i64) -> Block {
        let t0 = self.dll.update(now, n, sr);
        self.place(tl, t0 + latency_ns as f64, n, sr)
    }

    /// The same with the time the block is heard given (filtered already).
    pub fn place(&mut self, tl: &Timeline, t_heard: f64, n: usize, sr: f64) -> Block {
        let th = t_heard as i64;
        self.pw.update(*tl, th);
        let seg = self.pw.at(th);
        let dur = n as f64 / sr * 1e9;
        let te = (t_heard + dur) as i64;
        let target = seg.anchor_beat + (t_heard - seg.anchor_ns as f64) * seg.tempo / 60e9;
        // Where the timeline is at the block's end (a change inside the
        // block counted from its moment on).
        let crosses = self.pw.switch_after(th).is_some_and(|s| s <= te);
        let end = if crosses {
            self.pw.beat_at(te)
        } else {
            target + dur * seg.tempo / 60e9
        };
        let bps = seg.tempo / 60.0;
        let (beats, step) = match self.next {
            Some(p) if (target - p).abs() < JUMP_S * bps => {
                let nudge = ((target - p) / (bps * CHASE_S)).clamp(-MAX_NUDGE, MAX_NUDGE);
                (
                    p,
                    if crosses {
                        end - p
                    } else {
                        (end - target) * (1.0 + nudge)
                    },
                )
            }
            _ => (target, end - target),
        };
        self.next = Some(beats + step);
        Block {
            beats,
            tempo: if crosses {
                seg.tempo
            } else {
                step / dur * 60e9
            },
            playing: seg.playing && beats >= 0.0,
            group_tempo: seg.tempo,
            heard_ns: t_heard,
        }
    }

    /// Forget the position (the next block is placed anew).
    pub fn reset(&mut self) {
        self.next = None;
        self.dll = Dll::default();
        self.pw = Piecewise::default();
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: [u8; 16] = [7; 16];
    const MS: i64 = 1_000_000;

    fn node(id: u64, tempo: f64, now: i64) -> Node {
        Node::new(id, 1, TOKEN, &format!("APP{id}"), tempo, now)
    }

    /// Deliver every message of `out` from `from` to the others.
    fn deliver(out: Vec<(To, Msg)>, nodes: &mut [&mut Node], now: i64) {
        for (_, m) in out {
            for n in nodes.iter_mut() {
                let _ = n.receive(&m.encode(), From::Local, now);
            }
        }
    }

    #[test]
    fn messages_round_trip() {
        let m = Msg {
            kind: Kind::Hello,
            flags: F_LEADER,
            id: 42,
            boot: 9,
            token: TOKEN,
            age_or_t0: 1234,
            version: 77,
            writer: 3,
            tempo: 72.5,
            anchor_ns: -5_000_000,
            anchor_beat: 17.25,
            sent_ns: 99,
            playing: true,
            name: name_bytes("NIRUPULSE"),
        };
        let b = m.encode();
        assert_eq!(b.len(), MSG_LEN);
        assert_eq!(Msg::decode(&b), Some(m));
        assert_eq!(m.name(), "NIRUPULSE");
        // Not ours, too short, not finite: dropped.
        let mut bad = b;
        bad[0] = b'X';
        assert_eq!(Msg::decode(&bad), None);
        assert_eq!(Msg::decode(&b[..50]), None);
        let mut nan = m;
        nan.tempo = f64::NAN;
        assert_eq!(Msg::decode(&nan.encode()), None);
        // Long names are cut on a character boundary.
        assert_eq!(name_bytes("NIRU 4T DARKNESS ÅÄÖ").len(), 15);
        let n = name_bytes("ÅÅÅÅÅÅÅÅ");
        assert!(std::str::from_utf8(&n[..n.iter().position(|c| *c == 0).unwrap_or(15)]).is_ok());
    }

    #[test]
    fn the_timeline_keeps_the_beat_through_a_tempo_change() {
        let tl = Timeline::new(120.0, 0);
        assert!((tl.beat_at(500_000_000) - 1.0).abs() < 1e-12);
        let t2 = tl.retempo(60.0, 1_000_000_000);
        assert!((t2.beat_at(1_000_000_000) - 2.0).abs() < 1e-12);
        assert!((t2.beat_at(2_000_000_000) - 3.0).abs() < 1e-12);
        assert_eq!(t2.time_at(3.0), 2_000_000_000);
        let s = t2.started(5_000_000_000);
        assert!(s.playing);
        assert_eq!(s.beat_at(5_000_000_000), 0.0);
        assert!(!s.stopped().playing);
        assert_eq!(clamp_tempo(f64::NAN), 120.0);
        assert_eq!(clamp_tempo(1000.0), 400.0);
    }

    #[test]
    fn the_first_app_leads_and_the_second_follows_its_timeline() {
        let mut a = node(1, 72.0, 0);
        // Alone for the join wait: it makes the group's timeline.
        let out = a.tick(JOIN_WAIT_NS);
        assert!(a.state().version >= 1);
        let mut b = node(2, 90.0, JOIN_WAIT_NS + 1);
        deliver(out, &mut [&mut b], JOIN_WAIT_NS + 2);
        assert_eq!(b.timeline(), a.timeline());
        assert_eq!(b.timeline().tempo, 72.0);
        // b's hello reaches a: a leads (older), b follows.
        let out = b.tick(JOIN_WAIT_NS + 2);
        deliver(out, &mut [&mut a], JOIN_WAIT_NS + 3);
        assert!(a.is_leader());
        assert!(!b.is_leader());
        assert_eq!(b.leader(), 1);
        assert_eq!(b.leader_name(), "APP1");
        assert_eq!(a.peer_count(), 1);
        // b does not make its own group after its join wait.
        let v = b.state().version;
        let _ = b.tick(JOIN_WAIT_NS * 3);
        assert_eq!(b.state().version, v);
    }

    #[test]
    fn the_last_tempo_change_wins_everywhere() {
        let t = JOIN_WAIT_NS;
        let mut a = node(1, 72.0, 0);
        let out = a.tick(t);
        let mut b = node(2, 72.0, t);
        let mut c = node(3, 72.0, t);
        deliver(out, &mut [&mut b, &mut c], t + 1);
        // b changes the tempo, then c (later): c's wins at all three.
        let ob = b.set_tempo(80.0, t + 10);
        deliver(ob, &mut [&mut a, &mut c], t + 11);
        let oc = c.set_tempo(95.0, t + 20);
        deliver(oc, &mut [&mut a, &mut b], t + 21);
        for n in [&a, &b, &c] {
            assert_eq!(n.timeline().tempo, 95.0);
        }
        // Two changes at once (same version): the higher id wins at both.
        let oa = a.set_tempo(100.0, t + 30);
        let ob = b.set_tempo(110.0, t + 30);
        deliver(oa.clone(), &mut [&mut b, &mut c], t + 31);
        deliver(ob.clone(), &mut [&mut a, &mut c], t + 31);
        assert_eq!(a.timeline(), b.timeline());
        assert_eq!(b.timeline(), c.timeline());
        assert_eq!(a.timeline().tempo, 110.0);
    }

    #[test]
    fn play_starts_everyone_at_beat_zero_and_stop_stops_them() {
        let t = JOIN_WAIT_NS;
        let mut a = node(1, 60.0, 0);
        let out = a.tick(t);
        let mut b = node(2, 60.0, t);
        deliver(out, &mut [&mut b], t + 1);
        let o = b.set_playing(true, t + 100);
        deliver(o, &mut [&mut a], t + 101);
        let tl = a.timeline();
        assert!(tl.playing);
        assert_eq!(tl.beat_at(t + 100 + START_LEAD_NS), 0.0);
        let o = a.set_playing(false, t + 200);
        deliver(o, &mut [&mut b], t + 201);
        assert!(!b.timeline().playing);
        // The beat runs on while stopped.
        assert!(b.timeline().beat_at(t + 2_000_000_000) > 1.0);
    }

    #[test]
    fn the_next_oldest_takes_over_without_a_jump() {
        let t = JOIN_WAIT_NS;
        let mut a = node(1, 72.0, 0);
        let out = a.tick(t);
        let mut b = node(2, 72.0, t + 50 * MS);
        let mut c = node(3, 72.0, t + 100 * MS);
        deliver(out, &mut [&mut b, &mut c], t + 101 * MS);
        let ob = b.tick(t + 101 * MS);
        let oc = c.tick(t + 101 * MS);
        deliver(ob.clone(), &mut [&mut a, &mut c], t + 102 * MS);
        deliver(oc.clone(), &mut [&mut a, &mut b], t + 102 * MS);
        let oa = a.tick(t + 102 * MS);
        deliver(oa, &mut [&mut b, &mut c], t + 103 * MS);
        assert_eq!(b.leader(), 1);
        assert_eq!(c.leader(), 1);
        let before = b.timeline();
        // a quits: b (older than c) leads, the timeline stays.
        let bye = vec![(To::All, a.bye(t + 200 * MS))];
        deliver(bye, &mut [&mut b, &mut c], t + 201 * MS);
        assert!(b.is_leader());
        assert_eq!(c.leader(), 2);
        assert_eq!(b.timeline(), before);
        // A leader that dies without a goodbye times out the same way.
        let _ = c.tick(t + 201 * MS + PEER_TIMEOUT_NS);
        assert!(c.is_leader());
        assert_eq!(c.timeline(), before);
    }

    #[test]
    fn an_external_clock_leads_and_strangers_are_ignored() {
        let t = JOIN_WAIT_NS;
        let mut a = node(1, 72.0, 0);
        let out = a.tick(t);
        let mut b = node(2, 72.0, t + 5);
        deliver(out, &mut [&mut b], t + 6);
        b.set_external(true);
        let ob = b.tick(t + 7);
        deliver(ob, &mut [&mut a], t + 8);
        assert_eq!(a.leader(), 2);
        // Without the token (another user): nothing.
        let mut stranger = Node::new(9, 1, [0; 16], "X", 200.0, 0);
        let os = stranger.set_tempo(201.0, t + 9);
        for (_, m) in os {
            let _ = a.receive(&m.encode(), From::Local, t + 10);
        }
        assert_eq!(a.timeline().tempo, 72.0);
        assert_eq!(a.peer_count(), 1);
    }

    #[test]
    fn another_computer_is_followed_once_its_clock_offset_is_known() {
        // b's clock runs 5 s ahead of a's; a on another boot.
        let skew = 5_000_000_000i64;
        let addr: SocketAddr = "192.168.1.20:47677".parse().unwrap();
        let mut a = Node::new(1, 100, [1; 16], "A", 72.0, 0);
        let mut b = Node::new(2, 200, [2; 16], "B", 100.0, skew);
        let ob = b.tick(skew + JOIN_WAIT_NS);
        let t = JOIN_WAIT_NS;
        for (_, m) in ob.iter() {
            let _ = a.receive(&m.encode(), From::Lan(addr), t);
        }
        // Not adopted before the offset is known.
        assert_eq!(a.timeline().tempo, 72.0);
        // Ping, pong (1 ms each way).
        let pings = a.tick(t + PING_NS);
        let ping = pings.iter().find(|x| x.1.kind == Kind::Ping).unwrap().1;
        let pong = b.receive(
            &ping.encode(),
            From::Lan(addr),
            t + PING_NS + 1_000_000 + skew,
        );
        assert_eq!(pong.len(), 1);
        let _ = a.receive(
            &pong[0].1.encode(),
            From::Lan(addr),
            t + PING_NS + 2_000_000,
        );
        let ob = b.tick(skew + t + 2 * HEARTBEAT_NS + PING_NS);
        for (_, m) in ob.iter() {
            let _ = a.receive(&m.encode(), From::Lan(addr), t + 2 * HEARTBEAT_NS + PING_NS);
        }
        assert_eq!(a.timeline().tempo, 100.0);
        // The same beat at the same real moment on both.
        let real = t + 3_000_000_000;
        let da = a.timeline().beat_at(real);
        let db = b.timeline().beat_at(real + skew);
        assert!((da - db).abs() < 1e-9, "{da} {db}");
    }

    #[test]
    fn the_dll_smooths_jittered_block_times() {
        let mut d = Dll::default();
        let sr = 48000.0;
        let n = 256;
        let period = n as f64 / sr * 1e9;
        let mut rng = 1u64;
        let mut worst: f64 = 0.0;
        for k in 0..4000 {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let jitter = ((rng >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 400_000.0; // +-200 us
            let ideal = 1e12 + k as f64 * period;
            let t0 = d.update((ideal + jitter) as i64, n, sr);
            if k > 1000 {
                worst = worst.max((t0 - ideal).abs());
            }
        }
        assert!(worst < 80_000.0, "worst {worst} ns");
    }

    #[test]
    fn the_follower_is_continuous_and_on_the_timeline() {
        let tl = Timeline::new(97.0, 0);
        let mut f = Follower::new();
        let sr = 48000.0;
        let n = 128;
        let mut last_end: Option<f64> = None;
        for k in 0..3000 {
            let t = k as f64 * n as f64 / sr * 1e9;
            let b = f.place(&tl, t, n, sr);
            if let Some(e) = last_end {
                assert!((b.beats - e).abs() < 1e-9, "gap at {k}");
            }
            last_end = Some(b.beats + n as f64 / sr * b.tempo / 60.0);
            assert!((b.beats - tl.beat_at(t as i64)).abs() < 1e-6);
        }
        // A small phase difference is closed by nudging, a big one jumps.
        let moved = Timeline {
            anchor_beat: 0.01,
            ..tl
        };
        let t = 3000.0 * n as f64 / sr * 1e9;
        let b = f.place(&moved, t, n, sr);
        assert!(
            b.tempo > tl.tempo && b.tempo <= tl.tempo * 1.03 + 1e-6,
            "{}",
            b.tempo
        );
        let far = Timeline {
            anchor_beat: 2.0,
            ..tl
        };
        let b = f.place(&far, t + 1e7, n, sr);
        assert!((b.beats - far.beat_at((t + 1e7) as i64)).abs() < 1e-6);
        assert!((b.tempo - tl.tempo).abs() < 1e-6);
    }

    #[test]
    fn a_change_announced_ahead_switches_every_app_at_its_moment() {
        // Two followers with different block phases; the change (a new
        // tempo 50 ms ahead) reaches them at different times before it
        // takes effect: afterwards they agree exactly.
        let tl = Timeline::new(72.0, 0);
        let new = tl.retempo(100.0, 1_000_000_000);
        let (mut f1, mut f2) = (Follower::new(), Follower::new());
        let sr = 48000.0;
        let dur = 256.0 / sr * 1e9;
        let mut errs: f64 = 0.0;
        for k in 0..600 {
            let t1 = k as f64 * dur;
            let t2 = t1 + 1_700_000.0; // another phase
            let tl1 = if t1 > 955_000_000.0 { new } else { tl };
            let tl2 = if t2 > 990_000_000.0 { new } else { tl };
            let b1 = f1.place(&tl1, t1, 256, sr);
            let b2 = f2.place(&tl2, t2, 256, sr);
            // Compare at t2 (f1's position carried on at its tempo).
            let b1_at_t2 = b1.beats + (t2 - t1) * b1.tempo / 60e9;
            let truth = |t: f64| {
                if t < 1e9 {
                    tl.beat_at(t as i64)
                } else {
                    new.beat_at(t as i64)
                }
            };
            assert!((b2.beats - truth(t2)).abs() < 1e-7, "f2 off at {k}");
            assert!((b1.beats - truth(t1)).abs() < 1e-7, "f1 off at {k}");
            if t1 > 1.1e9 {
                errs = errs.max((b1_at_t2 - b2.beats).abs());
            }
        }
        // Well under a nanosecond's worth of beat (integer test times).
        assert!(errs < 1e-7, "{errs}");
    }

    #[test]
    fn the_shared_timeline_reads_whole() {
        let s = Shared::new();
        assert_eq!(s.timeline(), None);
        let tl = Timeline::new(88.0, 12345);
        s.store(&tl);
        assert_eq!(s.timeline(), Some(tl));
        // A reader racing a writer never sees half a timeline.
        let s2 = s.clone();
        let w = std::thread::spawn(move || {
            for k in 0..200_000 {
                let t = Timeline {
                    tempo: 60.0 + (k % 2) as f64,
                    anchor_ns: (k % 2) as i64,
                    anchor_beat: (k % 2) as f64,
                    playing: k % 2 == 1,
                };
                s2.store(&t);
            }
        });
        for _ in 0..200_000 {
            let t = s.timeline().unwrap();
            let odd = t.tempo == 61.0;
            assert_eq!(t.anchor_ns == 1, odd);
            assert_eq!(t.anchor_beat == 1.0, odd);
            assert_eq!(t.playing, odd);
        }
        w.join().unwrap();
    }

    #[test]
    fn the_follower_allocates_nothing() {
        let tl = Timeline::new(120.0, 0);
        let s = Shared::new();
        s.store(&tl);
        let mut f = Follower::new();
        let before = crate::alloc_count::this_thread();
        for k in 0..1000 {
            let tl = s.timeline().unwrap();
            let _ = f.block(&tl, now_ns() + k, 256, 48000.0, 1_000_000);
        }
        assert_eq!(crate::alloc_count::this_thread(), before);
    }
}
