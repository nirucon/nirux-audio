//! The engine process: the control thread, the socket server, the audio
//! device, recording, autosave (docs/NIRUDAW-DESIGN.md, 2). (Owner: the
//! engine-server work.)
//!
//! One engine per user (a lock next to the socket). The control thread
//! polls the listening socket, the clients and a timer (33 ms while
//! something moves, 200 ms idle): it owns the project, the undo history
//! and the `Host`; the audio thread is the device callback running the
//! `Rt` (through `niruio::multi`). Every applied Op is broadcast to every
//! client and handed to the observers (`Notice`, the hook for mirroring).
//!
//! Environment: `NIRUDAW_AUDIO` (null, alsa, jack, auto), `NIRUDAW_LIBJACK`,
//! `NIRUDAW_MIDI` (all, auto, none or a port: overrides settings.json),
//! `NIRUDAW_CLOCK` (off overrides settings.json), `NIRUDAW_UI_CMD` (the
//! UI started again after a crash, through `sh -c`; else this program
//! without arguments), `NIRUDAW_NO_RESPAWN=1`, `NIRUDAW_IDLE_EXIT`
//! (seconds without a UI and not playing before the engine saves and
//! exits; 600), `NIRUDAW_AUTOSAVE` (seconds after the first unsaved
//! change; 60), plus `NIRUDAW_SOCKET`, `NIRUDAW_HOME`, `NIRUDAW_CONFIG`.
use crate::autowrite::{self, Key, Writer};
use crate::controllers::{fader_db, knob_pan, Action, Controllers, Hit};
use crate::devices::{self, Measurer, Profile, Profiles, Settings};
use crate::engine::dsp::integrated;
use crate::engine::host::{pair, Host};
use crate::engine::media::{Media, StreamWriter};
use crate::engine::queue::{queue, Rx, Tx};
use crate::engine::rt::{Cmd, Event, RecordSet, Rt};
use crate::ipc::*;
use crate::mirror::{self, Follower, Leader, Msg, ParamDiff};
use crate::model::*;
use crate::ops::{History, Op, TrackField};
use crate::plugins::EditorHandle;
use crate::project;
use crate::tempo::{format_secs, TempoMap};
use niruio::multi::{MultiDevice, MultiOptions, MultiOutput, MultiSource};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

// 1.5.0 loop
pub mod loopback;
// 1.6.0 assist-tools
mod assist_engine;
mod buffer_engine; // 1.16.1 buffer
use buffer_engine::release_studio_now;
pub use buffer_engine::REC_BUFFERS;
mod hw_engine;
mod import_engine; // 1.11.0 proj
mod outs_engine; // 1.6.1 outs // 1.9.0 hw
mod proj_engine; // 1.11.0 proj
mod rate_engine; // 1.17 rate
mod trigger_engine; // 1.13.0 trigger
mod warp_engine; // 1.10.0 quant
pub use warp_engine::{render_offline, WarpJob}; // 1.11.0 quant2

/// What the engine tells its observers (the hook for mirroring, see
/// `observers`).
pub enum Notice<'a> {
    /// An Op was applied (version after it).
    Applied(&'a Op, u64),
    /// The whole project changed (open, new, undo, redo).
    Project(&'a Project, u64),
    /// A transport command, with the play position (samples) after it.
    Transport(TransportCmd, i64),
    /// A Live command.
    Live(LiveCmd),
}

/// Something that follows the engine (a mirror leader).
pub type Observer = Box<dyn FnMut(&Notice)>;

/// The observers the engine starts with. The mirror (docs 11) plugs in
/// here: `vec![crate::mirror::observer()]` or the like.
fn observers() -> Vec<Observer> {
    Vec::new()
}

/// Mirroring (docs 11): this engine leads, follows, or neither.
struct MirrorState {
    leader: Option<Leader>,
    follower: Option<Follower>,
    diff: ParamDiff,
    params_at: Instant,
    /// The last transport sent: position, its time, playing, when.
    sent: Option<(i64, i64, bool, Instant)>,
    /// The last live state sent: part, next, change sample.
    live: (i64, i64, i64),
    /// Follower: Play from this sample at this CLOCK_MONOTONIC time.
    start_at: Option<(i64, i64)>,
}

impl Default for MirrorState {
    fn default() -> MirrorState {
        MirrorState {
            leader: None,
            follower: None,
            diff: ParamDiff::new(),
            params_at: Instant::now(),
            sent: None,
            live: (-1, -1, -1),
            start_at: None,
        }
    }
}

impl MirrorState {
    fn active(&self) -> bool {
        self.leader.is_some() || self.follower.is_some()
    }

    fn status(&self) -> String {
        if let Some(l) = &self.leader {
            l.status()
        } else if let Some(f) = &self.follower {
            f.status()
        } else {
            String::new()
        }
    }
}

/// The follower port when leading: `NIRUDAW_MIRROR_PORT` (tests), else
/// the standard one.
fn mirror_port() -> u16 {
    std::env::var("NIRUDAW_MIRROR_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(mirror::MIRROR_PORT)
}

/// The name this engine shows other laptops: the host name.
fn mirror_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NIRUDAW".into())
}

fn env_secs(name: &str, default: u64) -> Duration {
    Duration::from_secs_f64(
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(default as f64),
    )
}

// ---------------------------------------------------------------- the audio side

/// A latency measurement on its way to the audio thread and back.
pub struct Measure {
    m: Measurer,
    /// 0 main L, 1 main R, 2 cue L.
    out: usize,
    input: usize,
}

/// The hardware test page's link to the audio thread (atomics only).
pub struct Tester {
    /// The input meters run.
    pub on: std::sync::atomic::AtomicBool,
    /// 0: no tone; 1 + the output (0 main L, 1 main R, 2 cue L).
    pub tone: std::sync::atomic::AtomicU32,
    /// The tone's gain (f32 bits).
    pub gain: std::sync::atomic::AtomicU32,
    /// The peak of every input since the engine last read it (f32 bits of
    /// a value >= 0, so a larger value has larger bits).
    pub peaks: [std::sync::atomic::AtomicU32; 64],
}

impl Tester {
    fn new() -> std::sync::Arc<Tester> {
        std::sync::Arc::new(Tester {
            on: Default::default(),
            tone: Default::default(),
            gain: Default::default(),
            peaks: std::array::from_fn(|_| Default::default()),
        })
    }

    /// Read and clear the input peaks.
    fn take_peaks(&self, n: usize) -> Vec<f32> {
        self.peaks
            .iter()
            .take(n.min(64))
            .map(|p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
            .collect()
    }
}

/// The test tone's pitch.
const TEST_TONE_HZ: f32 = 440.0;

/// The device callback: the engine's `Rt`, and a latency measurement when
/// one runs (it then owns the outputs).
struct EngineSource {
    rt: Rt,
    meas: Rx<Box<Measure>>,
    back: Tx<Box<Measure>>,
    cur: Option<Box<Measure>>,
    test: std::sync::Arc<Tester>,
    phase: f32,
    rate: f32,
}

impl MultiSource for EngineSource {
    fn render(&mut self, inputs: &[&[f32]], outputs: [&mut [f32]; 4]) {
        let mut aux: niruio::multi::Aux = Default::default();
        self.render_aux(inputs, outputs, &mut aux);
    }

    fn render_aux(
        &mut self,
        inputs: &[&[f32]],
        outputs: [&mut [f32]; 4],
        aux: &mut niruio::multi::Aux,
    ) {
        let mut hw: niruio::multi::Hw = Default::default();
        self.render_hw(inputs, outputs, aux, &mut hw);
    }

    // 1.9.0 hw: the hardware inserts' sends.
    fn render_hw(
        &mut self,
        inputs: &[&[f32]],
        outputs: [&mut [f32]; 4],
        aux: &mut niruio::multi::Aux,
        hw: &mut niruio::multi::Hw,
    ) {
        let [a, b, c, d] = outputs;
        self.rt
            .process_io(inputs, [&mut *a, &mut *b, &mut *c, &mut *d], aux, hw);
        if self.test.on.load(Ordering::Relaxed) {
            for (i, x) in inputs.iter().enumerate().take(64) {
                let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                if peak.is_finite() {
                    self.test.peaks[i].fetch_max(peak.to_bits(), Ordering::Relaxed);
                }
            }
        }
        let tone = self.test.tone.load(Ordering::Relaxed);
        if tone > 0 {
            // The test tone owns the outputs: one sine, nothing else.
            let g = f32::from_bits(self.test.gain.load(Ordering::Relaxed));
            for o in [&mut *a, &mut *b, &mut *c, &mut *d] {
                o.fill(0.0);
            }
            let out: &mut [f32] = match tone {
                1 => &mut *a,
                2 => &mut *b,
                _ => &mut *c,
            };
            let step = TEST_TONE_HZ / self.rate.max(1.0);
            for v in out.iter_mut() {
                *v = g * (self.phase * std::f32::consts::TAU).sin();
                self.phase += step;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                }
            }
        }
        if self.cur.is_none() {
            self.cur = self.meas.pop();
        }
        let Some(m) = self.cur.as_mut() else { return };
        let input: &[f32] = inputs.get(m.input).copied().unwrap_or(&[]);
        for o in [&mut *a, &mut *b, &mut *c, &mut *d] {
            o.fill(0.0);
        }
        let out: &mut [f32] = match m.out {
            0 => a,
            1 => b,
            _ => c,
        };
        if m.m.process(input, out) {
            if let Some(m) = self.cur.take() {
                if let Err(m) = self.back.push(m) {
                    std::mem::forget(m);
                }
            }
        }
    }
}

struct Audio {
    out: Option<MultiOutput>,
    meas_tx: Tx<Box<Measure>>,
    meas_back: Rx<Box<Measure>>,
    /// "UMC1820 48 kHz 256", or why there is no sound.
    line: String,
    /// 1.16.1 buffer: the buffer `line` was made with (the status says
    /// the running one).
    line_buf: u32,
    device: Option<MultiDevice>,
    profile: Option<Profile>,
    /// A measurement runs: (device output, the cue pair to restore).
    measuring: Option<(u32, Option<(u32, u32)>)>,
    // 1.6.4 devices
    /// The device the inputs come from when it is not `device` (the
    /// INPUT DEVICE), and how many inputs are open.
    input_from: Option<String>,
    input_count: u32,
}

impl Audio {
    fn none(line: String) -> (Audio, Tx<Box<Measure>>, Rx<Box<Measure>>) {
        let (meas_tx, meas_rx) = queue::<Box<Measure>>(2);
        let (back_tx, meas_back) = queue::<Box<Measure>>(2);
        (
            Audio {
                out: None,
                meas_tx,
                meas_back,
                line,
                line_buf: 0,
                device: None,
                profile: None,
                measuring: None,
                input_from: None,
                input_count: 0,
            },
            back_tx,
            meas_rx,
        )
    }

    fn rate(&self) -> u32 {
        self.out.as_ref().map(|o| o.rate()).unwrap_or(48_000)
    }

    /// The round trip recorded audio is moved earlier by: the measured
    /// one, else what the device reports (nothing for the null device).
    fn round_trip(&self) -> i64 {
        if let Some(l) = self.profile.as_ref().and_then(|p| p.latency) {
            return l as i64;
        }
        match &self.out {
            Some(o) if o.backend() != niruio::audio::Backend::Null => {
                (o.input_latency() + o.output_latency()) as i64
            }
            _ => 0,
        }
    }

    fn out_latency(&self) -> i64 {
        match &self.out {
            Some(o) if o.backend() != niruio::audio::Backend::Null => o.output_latency() as i64,
            _ => 0,
        }
    }
}

// ---------------------------------------------------------------- recording

struct Recording {
    /// (track id, writer, relative file name).
    writers: Vec<(u32, StreamWriter, String)>,
    /// Armed instrument tracks.
    midi_tracks: Vec<u32>,
    /// (timeline sample, message, loop pass).
    events: Vec<(i64, [u8; 3], usize)>,
    start: i64,
    started: bool,
    looped: Vec<u64>,
    loop_range: Option<(i64, i64)>,
    punch: Option<(f64, f64)>,
    stopping: bool,
    retake: bool,
    /// Record again from `from` once this take is done (Shift+E keeps
    /// this take, E throws it away: `retake`).
    again: bool,
    /// Where the recording was started (the play position asked for).
    from: i64,
    begun: Instant,
    /// The growing clips on screen: this recording's number, the peaks
    /// sent per writer, the MIDI events sent.
    serial: u64,
    sent_peaks: Vec<usize>,
    sent_events: usize,
    sent_pass: usize,
    /// Auto punch with a post-roll: the transport stops here (timeline).
    auto_stop: Option<i64>,
    /// Punch on the fly (REC while playing): each REC punches out or in.
    fly: bool,
    /// The punches on the fly: (timeline sample, in, loop pass).
    punches: Vec<(i64, bool, usize)>,
    // 1.5.0 recmode
    /// FROM CURSOR with handles: the timeline sample the take starts at
    /// (the count-in before it is in the file, hidden).
    cue: Option<i64>,
    /// REHEARSE: nothing records.
    rehearse: bool,
    // 1.20 recover
    /// The recording's entry in the record journal.
    journal: Option<String>,
    /// A failing second copy was said.
    second_warned: bool,
}

struct LiveRec {
    dir: PathBuf,
    writers: Vec<StreamWriter>,
}

// ---------------------------------------------------------------- clients

struct Client {
    s: UnixStream,
    f: Framer,
    out: Vec<u8>,
    id: u64,
    hello: bool,
    bye: bool,
    dead: bool,
}

impl Client {
    fn push(&mut self, frame: &[u8]) {
        if self.out.len() > (512 << 20) {
            // A client that reads nothing any more.
            self.dead = true;
            return;
        }
        self.out.extend_from_slice(frame);
        self.flush();
    }

    fn flush(&mut self) {
        while !self.out.is_empty() {
            match self.s.write(&self.out) {
                Ok(0) => {
                    self.dead = true;
                    return;
                }
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.dead = true;
                    return;
                }
            }
        }
    }
}

fn frame<T: serde::Serialize>(msg: &T) -> Vec<u8> {
    let mut v = Vec::new();
    let _ = send(&mut v, msg);
    v
}

// ---------------------------------------------------------------- MIDI capture

/// One MIDI message kept for "always capture".
#[derive(Clone, Copy)]
struct Played {
    t_ns: u64,
    sample: i64,
    playing: bool,
    data: [u8; 3],
}

const CAPTURE_KEEP_NS: u64 = 600_000_000_000;
const PHRASE_GAP_NS: u64 = 4_000_000_000;

fn mono_ns() -> u64 {
    niruio::sync::now_ns().max(0) as u64
}

/// Notes and controller lanes from timed messages: (beat from the clip
/// start, message); notes still held end at `len`.
pub fn midi_take(events: &[(f64, [u8; 3])], len: f64) -> MidiTake {
    let mut take = MidiTake::default();
    let mut on: HashMap<(u8, u8), (f64, u8)> = HashMap::new();
    for &(b, d) in events {
        let b = b.clamp(0.0, len);
        let (st, ch) = (d[0] & 0xF0, d[0] & 0x0F);
        match st {
            0x90 if d[2] > 0 => {
                if let Some((s, v)) = on.remove(&(ch, d[1])) {
                    take.notes
                        .push(Note(s, (b - s).max(1e-3), d[1], v, ch.into()));
                }
                on.insert((ch, d[1]), (b, d[2]));
            }
            0x80 | 0x90 => {
                if let Some((s, v)) = on.remove(&(ch, d[1])) {
                    take.notes
                        .push(Note(s, (b - s).max(1e-3), d[1], v, ch.into()));
                }
            }
            0xB0 => take.lane_mut(d[1]).points.push((b, d[2] as f32 / 127.0)),
            0xE0 => {
                let v = ((d[2] as i32) << 7 | d[1] as i32) - 8192;
                take.lane_mut(CC_PITCHBEND)
                    .points
                    .push((b, v as f32 / 8192.0));
            }
            0xA0 => take
                .poly_lane_mut(d[1])
                .points
                .push((b, d[2] as f32 / 127.0)),
            0xD0 => take
                .lane_mut(CC_PRESSURE)
                .points
                .push((b, d[1] as f32 / 127.0)),
            0xC0 => take
                .lane_mut(crate::model::CC_PROGRAM)
                .points
                .push((b, d[1] as f32 / 127.0)),
            _ => {}
        }
    }
    for ((ch, key), (s, v)) in on {
        take.notes
            .push(Note(s, (len - s).max(1e-3), key, v, ch.into()));
    }
    take.sort();
    take
}

// ---------------------------------------------------------------- show mode

/// The colour of good-moment markers (MOSS in the palette).
pub const GOOD_COLOR: u8 = 3;

/// Whether show mode stops `op`: it changes what plays in a way a stray
/// key on stage must never do.
pub fn show_locked(op: &Op) -> bool {
    match op {
        Op::AddTrack { .. }
        | Op::RemoveTrack { .. }
        | Op::DuplicateTrack { .. }
        | Op::TakesToTracks { .. }
        | Op::MoveTrack { .. }
        | Op::AddSlot { .. }
        | Op::RemoveSlot { .. }
        | Op::MoveSlot { .. }
        | Op::RemoveSend { .. }
        | Op::RemoveClips { .. }
        | Op::MoveClips { .. }
        | Op::SplitClips { .. }
        | Op::JoinClips { .. }
        | Op::DuplicateClips { .. }
        | Op::RemoveLane { .. }
        | Op::SetTime { .. }
        | Op::Retime { .. }
        | Op::InsertTime { .. }
        | Op::DeleteTime { .. }
        | Op::CopyTime { .. }
        | Op::PasteSection { .. }
        | Op::MoveTime { .. }
        | Op::LinkParts { .. }
        // 1.19 editx
        | Op::Ripple { .. }
        | Op::Razor { .. } => true,
        Op::Batch { ops } => ops.iter().any(show_locked),
        _ => false,
    }
}

/// What show mode refuses of a client's message (None: allowed).
pub fn show_blocks(m: &ToEngine) -> Option<&'static str> {
    Some(match m {
        ToEngine::Op { op } if show_locked(op) => "this edit",
        ToEngine::Undo | ToEngine::Redo | ToEngine::UndoSteps { .. } => "undo",
        ToEngine::RestoreVersion { .. } => "restoring a version",
        ToEngine::Assist {
            cmd:
                crate::assist::wire::AssistCmd::Apply { .. }
                | crate::assist::wire::AssistCmd::ApplyAll
                | crate::assist::wire::AssistCmd::UserMix
                | crate::assist::wire::AssistCmd::Undo { .. }
                | crate::assist::wire::AssistCmd::AiMix,
        } => "ASSIST changes",
        ToEngine::DeleteMedia { .. } => "deleting files",
        ToEngine::Collect => "collecting files",
        ToEngine::Archive => "archiving",
        ToEngine::Open { .. } | ToEngine::New { .. } | ToEngine::NewFromTemplate { .. } => {
            "opening another project"
        }
        ToEngine::SaveAs { .. } => "save as",
        ToEngine::Import { .. } | ToEngine::ImportFiles { .. } | ToEngine::PasteSection { .. } => {
            "importing"
        }
        ToEngine::AddFromTemplate { .. }
        | ToEngine::SampleTrack { .. }
        | ToEngine::MakeKit { .. }
        | ToEngine::KitFromFolder { .. }
        | ToEngine::KitToTracks { .. }
        | ToEngine::KitOutputs { .. }
        | ToEngine::MakeInstrument { .. }
        | ToEngine::PackTrack { .. } => "a new track",
        ToEngine::Bake { .. }
        | ToEngine::Unbake { .. }
        | ToEngine::BakeDrums { .. }
        | ToEngine::UnbakeAll => "baking",
        ToEngine::Render { .. } | ToEngine::Unfreeze { .. } | ToEngine::RenderInPlace { .. } => {
            "rendering"
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------- the engine

struct Clock {
    sync: niruio::sync::Sync,
    out: niruio::clockout::ClockOut,
    /// The tempo last put on the timeline (the map may change it while
    /// playing: `clock_map_tick`).
    bpm: f64,
}

/// The engine: everything the control thread owns.
pub struct Engine {
    pub project: Project,
    pub dir: PathBuf,
    history: History,
    version: u64,
    dirty: bool,
    changed_at: Option<Instant>,
    autosaved: u64,
    /// When the last autosave version was written (versions/auto-*).
    versioned: Option<Instant>,
    // 1.20 recover
    /// Takes of the record journal the open project does not have
    /// (`recjournal`), offered until answered.
    recover: Vec<crate::recjournal::Offer>,
    host: Host,
    audio: Audio,
    profiles: Profiles,
    settings: Settings,
    midi_in: Option<niruio::midi::MidiIn>,
    port_names: Vec<String>,
    port_gen: u64,
    /// MIDI clock in: a leader's tempo waiting to be adopted (rounded BPM,
    /// first seen).
    follow_cand: Option<(f64, Instant)>,
    /// Audio retro capture: the inputs kept now ((left, right, stereo)),
    /// a capture waiting for its rings, and its files being written.
    retro_key: Vec<(usize, usize, bool)>,
    retro_secs: u32,
    retro_capture: Option<RetroReq>,
    retro_rx: Option<std::sync::mpsc::Receiver<RetroDone>>,
    controllers: Controllers,
    clients: Vec<Client>,
    /// 1.17 load: a project's load being watched (the LOADING overlay).
    load: Option<crate::loading::Watch>,
    next_client: u64,
    main_ui: Option<u64>,
    selected: Option<u32>,
    /// The last "keys play another track" hint (selected, armed).
    hinted_keys: Option<(u32, u32)>,
    rec: Option<Recording>,
    live_rec: Option<LiveRec>,
    capture: VecDeque<Played>,
    hops: Vec<f64>,
    lufs_i: f32,
    hops_seen: usize,
    last_status: Status,
    last_status_at: Instant,
    /// The number of the last recording (the growing clips on screen).
    rec_serial: u64,
    // 1.5.0 recmode
    /// The clips selected in the window (PUNCH CLIP punches their span).
    sel_clips: Vec<u32>,
    /// AUTO REVIEW: the transport plays a punch once and stops here.
    review_stop: Option<i64>,
    // 1.5.1 rec
    /// REHEARSE was asked for while a recording was still finishing: it
    /// starts as soon as that recording's clips are made.
    rehearse_next: bool,
    last_cpu_at: Instant,
    /// Xruns and the CPU details (the top bar's popover).
    perf: Perf,
    /// 1.15 perf: the CPU wake limit while sound runs.
    cpu_wake: crate::cpuwake::CpuWake,
    // 1.16.1 buffer
    buf: buffer_engine::BufCtl,
    // 1.17 rate
    rate: rate_engine::RateCtl,
    pending_states: HashMap<u32, (String, Instant)>,
    last_state_poll: Instant,
    last_full_poll: Instant,
    generations: HashMap<u32, u64>,
    editors: HashMap<u32, EditorHandle>,
    clock: Option<Clock>,
    respawns: VecDeque<Instant>,
    respawn_at: Option<Instant>,
    children: Vec<std::process::Child>,
    idle_since: Instant,
    need_sync: bool,
    // 1.6.1 mod
    /// The modulator waiting to LEARN a target.
    mod_learn: Option<u32>,
    // 1.12.0 auto
    /// The last automation hint said, and when (said once a while).
    auto_said: Option<(String, Instant)>,
    /// The plugin parameter a hand moved last: (track, slot, key).
    last_touched: Option<(u32, u32, String)>,
    /// Clip effects rendering on worker threads.
    clipfx_rx: Vec<mpsc::Receiver<ClipFxDone>>,
    // 1.5.1 align
    /// New takes of VOCAL ALIGN, TIGHTEN DOUBLES, ALIGN PHASE rendering.
    align_rx: Vec<mpsc::Receiver<AlignDone>>,
    // 1.10.0 quant
    warp_rx: Vec<mpsc::Receiver<warp_engine::WarpDone>>,
    /// 1.6.2 snap: audio glues being rendered (the ops wait for them).
    glue_rx: Vec<mpsc::Receiver<GlueDone>>,
    // 1.5.1 vocal
    vocal_rx: Vec<mpsc::Receiver<VocalDone>>,
    // 1.13.0 trigger
    trigger_rx: Vec<mpsc::Receiver<trigger_engine::TriggerDone>>,
    /// Range edits across clips waiting for their renders (1.4.1): by
    /// group, the count still out and the ops so far.
    fx_groups: HashMap<u32, (usize, Vec<Op>)>,
    fx_group: u32,
    /// MAKE AN INSTRUMENT renders on worker threads.
    inst_rx: Vec<mpsc::Receiver<Result<InstDone, String>>>,
    /// The reference song for Mix A/B: being decoded, and loaded.
    ref_rx: Option<mpsc::Receiver<Result<RefLoaded, String>>>,
    reference: Option<RefState>,
    /// Files decoded for hearing (the sample panel).
    audition_rx: Option<std::sync::mpsc::Receiver<Option<niruaudio::preview::Clip>>>,
    // 1.19 browse
    /// How the media explorer's preview plays (sent with each preview).
    preview_opts: crate::engine::rt::PreviewOpts,
    /// A synced loop is waiting for its bar: (the loop's length in
    /// beats) so the wait is worked out when it arrives.
    preview_sync: Option<f64>,
    /// ASSIST (1.6.0): None until the first ASSIST command.
    assist: Option<Box<assist_engine::AssistState>>,
    workers: Vec<mpsc::Receiver<FromEngine>>,
    /// Worker threads processing tracks in parallel (0: off).
    dsp_workers: usize,
    observers: Vec<Observer>,
    trims: (f32, f32),
    /// 1.8.0 strips: the A/B level match on the master (gain).
    ab_gain: f32,
    mirror: MirrorState,
    /// Automation writing (touch, latch).
    auto: Writer,
    /// The editors' parameter gestures (read every tick).
    edits: Vec<niruaudio::shared::Edit>,
    /// When the engine started (the writer's clock).
    epoch: Instant,
    /// The setlist (Live), its songs as shown, the next song being made
    /// ready or ready, a song change waiting for the outputs to fade out
    /// (song, since), and whether Live recording goes on in it.
    setlist: crate::setlist::Setlist,
    songs: Vec<SongInfo>,
    preload: Option<crate::setlist::Loading>,
    ready: Option<crate::setlist::Preloaded>,
    switching: Option<(usize, Instant)>,
    /// A jump to a song of this project waiting for the outputs to fade
    /// out (song index, since).
    jumping: Option<(usize, Instant)>,
    relive: bool,
    setlist_sent: Option<SetlistInfo>,
    /// Show mode: destructive edits are locked.
    show: bool,
    /// Group editing turned off for a while (`groups`).
    groups_off: bool,
    // 1.5.0 parts
    /// The Op being applied is a recording or written automation (linked
    /// parts are not mirrored, the part recorded into is unlinked).
    link_live: bool,
    /// The Op comes from a mirroring leader (mirrored there already).
    link_skip: bool,
    /// The header tuners while armed audio tracks stand still (1.4.1).
    tuners: Option<crate::engine::tuner::Tuners>,
    // 1.5.1 di
    /// A SOUNDCHECK listening to the inputs.
    soundcheck: Option<crate::soundcheck::Check>,
    /// The project disk's free space, looked at now and then while an
    /// audio track is armed: (when, free bytes), and whether this
    /// recording was warned about it.
    disk: (Option<Instant>, Option<u64>),
    disk_warned: bool,
    /// The UI's main window and screen setup (plugin windows).
    ui_xid: Option<u32>,
    ui_setup: String,
    /// Where each open plugin window will say it was: slot -> (slug, its
    /// last position).
    editor_pos: HashMap<u32, (String, crate::plugins::LastPos)>,
    /// The open plugin windows the clients were told about.
    editors_sent: Vec<u32>,
    /// Step input: notes played go to the UI.
    step_input: bool,
    notes_out: Vec<(u8, u8)>,
    /// Short notes to end (`ToEngine::Note`): when, the key.
    note_offs: Vec<(Instant, u8, Instant, Option<u32>)>,
    /// The hardware test page.
    tester: std::sync::Arc<Tester>,
    test_sent: Instant,
    /// The test tone's device output and the cue pair to restore.
    tone: Option<(u32, Option<(u32, u32)>)>,
    // 1.6.1 outs
    /// The monitor controls (the session's; the speaker set is the
    /// device's).
    monitor: crate::outs::MonitorState,
    /// MIDI messages seen per input port slot.
    port_counts: Vec<u64>,
    /// Renders running (`ToEngine::Render`).
    renders: Vec<mpsc::Receiver<Rendered>>,
    /// 1.16 drums2: BAKE renders on worker threads.
    #[allow(clippy::type_complexity)]
    bakes: Vec<mpsc::Receiver<Result<(Vec<crate::drumkit::bake::Render>, bool), String>>>,
    // 1.11.0 proj
    /// Dropped files being decoded (`ToEngine::ImportFiles`).
    imports: Vec<import_engine::Importing>,
    quit: bool,
    /// 1.12.1 quit: save the project on the way out (SAVE AND QUIT, the
    /// session ending), not only the autosave.
    save_on_quit: bool,
    /// NIRUVAULT (crate::vault): a project waiting for the vault before
    /// its load, the answer for the project just loaded, and the folder
    /// the vault was told is open here.
    vault_open: Option<crate::vault::Pending>,
    vault_after: Option<(PathBuf, mpsc::Receiver<crate::vault::Answer>)>,
    vault_dir: Option<PathBuf>,
    // 1.5.0 loop
    /// A reamp pass sends DI out now (`Cmd::Routes`), and the cue pair to
    /// put back after it.
    reamping: bool,
    reamp_cue: Option<Option<(u32, u32)>>,
    /// The loopback test running in its own process (`loopback`).
    loopback: loopback::Side,
    // 1.9.0 hw
    /// Hardware inserts, real-time renders, CAPTURE.
    hw: hw_engine::HwSide,
}

/// A track rendered to a file (`ToEngine::Render`).
// 1.5.1 vocal
/// A vocal tool rendered: frames f0..f1 of the clip into a new file.
struct VocalDone {
    clip: u32,
    range: (u64, u64),
    name: &'static str,
    result: Result<(String, u64), String>,
}

/// A clip effect rendered (audio): the new file and its frames.
struct ClipFxDone {
    clip: u32,
    fx: crate::clipfx::ClipFx,
    result: Result<(String, u64), String>,
    /// Only frames f0..f1 of the clip (a selection).
    range: Option<(u64, u64)>,
    /// One of a selection across clips (1.4.1): the group and how many
    /// it has; the group is applied as one undo step when all are in.
    group: Option<(u32, usize)>,
    // 1.10.0 texture
    /// A whole clip's result starts this many frames before the clip
    /// (REVERSE REVERB's swell): the clip moves that much earlier.
    lead: u64,
}

// 1.5.1 align
/// The new takes of an align tool rendered: per clip, the take.
struct AlignDone {
    what: String,
    results: Vec<(u32, Result<crate::model::AudioTake, String>)>,
}

/// A reference song decoded at the engine's rate, with its loudness.
struct RefLoaded {
    clip: Box<crate::engine::rt::RefClip>,
    lufs: f32,
    name: String,
}

/// The reference song for Mix A/B.
struct RefState {
    name: String,
    lufs: f32,
    on: bool,
    /// The gain sent to the audio thread (dB), and the mix's integrated
    /// loudness it matches (the last measured while playing).
    gain_db: f32,
    mix: Option<f32>,
    sent: bool,
}

/// The loudness a reference is matched to before the mix was measured.
const REF_DEFAULT_LUFS: f32 = -14.0;
/// The longest reference kept (minutes).
const REF_MAX_MIN: f64 = 20.0;

struct Rendered {
    track: u32,
    freeze: bool,
    /// A render in place (`ToEngine::RenderInPlace`): with the effects,
    /// the clips rendered (empty: all), the beat the file starts at.
    place: Option<(bool, Vec<u32>, f64)>,
    /// The file (relative to the project) and its frames, or why not.
    result: Result<(String, u64), String>,
}

impl Engine {
    /// An engine for `project` in `dir`, with its audio device (the last
    /// one used, else the first that opens; nothing remembered yet is the
    /// first start).
    pub fn new(project: Project, dir: PathBuf) -> Engine {
        let (audio, _, _) = Audio::none("starting".into());
        let (host, _rt) = pair(48_000.0, None);
        let settings = Settings::load();
        let pads_live = settings.pads_live;
        let mut e = Engine {
            project,
            dir,
            history: History::default(),
            version: 1,
            dirty: false,
            changed_at: None,
            autosaved: 0,
            versioned: None,
            recover: Vec::new(),
            host,
            audio,
            profiles: Profiles::load(),
            settings,
            midi_in: None,
            port_names: Vec::new(),
            port_gen: u64::MAX,
            follow_cand: None,
            retro_key: Vec::new(),
            retro_secs: 0,
            retro_capture: None,
            retro_rx: None,
            controllers: {
                let mut c = Controllers::load();
                c.pads_live = pads_live;
                c
            },
            clients: Vec::new(),
            load: None,
            next_client: 1,
            main_ui: None,
            selected: None,
            hinted_keys: None,
            rec: None,
            live_rec: None,
            capture: VecDeque::new(),
            hops: Vec::new(),
            lufs_i: -144.0,
            hops_seen: 0,
            last_status: Status::default(),
            last_status_at: Instant::now(),
            rec_serial: 0,
            sel_clips: Vec::new(),
            review_stop: None,
            rehearse_next: false,
            last_cpu_at: Instant::now(),
            perf: Perf::new(),
            cpu_wake: Default::default(),
            buf: Default::default(),
            rate: Default::default(),
            pending_states: HashMap::new(),
            last_state_poll: Instant::now(),
            last_full_poll: Instant::now(),
            generations: HashMap::new(),
            editors: HashMap::new(),
            clock: None,
            respawns: VecDeque::new(),
            respawn_at: None,
            children: Vec::new(),
            idle_since: Instant::now(),
            need_sync: false,
            mod_learn: None,
            auto_said: None,
            last_touched: None,
            audition_rx: None,
            preview_opts: Default::default(),
            preview_sync: None,
            assist: None,
            clipfx_rx: Vec::new(),
            align_rx: Vec::new(),
            warp_rx: Vec::new(),
            glue_rx: Vec::new(),
            vocal_rx: Vec::new(),
            trigger_rx: Vec::new(), // 1.13.0 trigger
            fx_groups: HashMap::new(),
            fx_group: 0,
            inst_rx: Vec::new(),
            ref_rx: None,
            reference: None,
            workers: Vec::new(),
            dsp_workers: 0,
            observers: observers(),
            trims: (1.0, 1.0),
            ab_gain: 1.0,
            mirror: MirrorState::default(),
            auto: Writer::default(),
            edits: Vec::new(),
            epoch: Instant::now(),
            setlist: crate::setlist::Setlist::load(),
            songs: Vec::new(),
            preload: None,
            ready: None,
            switching: None,
            jumping: None,
            relive: false,
            setlist_sent: None,
            show: false,
            groups_off: false,
            link_live: false,
            link_skip: false,
            tuners: None,
            soundcheck: None,
            disk: (None, None),
            disk_warned: false,
            ui_xid: None,
            ui_setup: String::new(),
            editor_pos: HashMap::new(),
            editors_sent: Vec::new(),
            step_input: false,
            notes_out: Vec::new(),
            note_offs: Vec::new(),
            tester: Tester::new(),
            test_sent: Instant::now(),
            tone: None,
            port_counts: vec![0; niruio::midi::MAX_SLOTS],
            renders: Vec::new(),
            bakes: Vec::new(),
            imports: Vec::new(),
            quit: false,
            save_on_quit: false,
            vault_open: None,
            vault_after: None,
            vault_dir: None,
            reamping: false,
            reamp_cue: None,
            monitor: Default::default(),
            loopback: Default::default(),
            hw: Default::default(),
        };
        let last = e.profiles.last.clone();
        e.open_audio(last.map(|id| DeviceChoice {
            id,
            rate: None,
            buffer: None,
            input: None,
        }));
        e.start_clock();
        e.refresh_songs();
        // The first project is loaded already: the vault's answer may
        // still bring a newer version (reloaded when nothing changed).
        e.vault_dir = Some(e.dir.clone());
        e.vault_after = crate::vault::open_async(&e.dir).map(|rx| (e.dir.clone(), rx));
        // 1.20 recover: takes a crash kept from it (the window hears at
        // its hello).
        e.recover = crate::recjournal::offers(&e.dir, &e.project);
        e
    }

    /// Add an observer (a mirror).
    pub fn observe(&mut self, o: Observer) {
        self.observers.push(o);
    }

    fn notify(&mut self, n: Notice) {
        for o in self.observers.iter_mut() {
            o(&n);
        }
    }

    fn tempo(&self) -> TempoMap {
        TempoMap::new(&self.project.time, self.host.rate as u32)
    }

    fn pos(&self) -> i64 {
        self.host.status.pos.load(Ordering::Relaxed)
    }

    fn playing(&self) -> bool {
        self.host.status.playing.load(Ordering::Relaxed)
    }

    // ------------------------------------------------------------ audio

    /// Open a device (None: the default), with a new audio thread. The
    /// plugins keep their states; MIDI input opens again.
    fn open_audio(&mut self, choice: Option<DeviceChoice>) {
        self.flush_states();
        if let Some(r) = self.rec.as_mut() {
            r.stopping = true;
        }
        self.audio.out = None;
        self.host.collect();
        self.finish_records(true);
        self.midi_in = None;
        let list = devices::list();
        let want = choice.as_ref().map(|c| c.id.clone());
        let dev = want
            .as_deref()
            .and_then(|id| list.iter().find(|d| d.id == id))
            .or_else(|| list.first())
            .cloned();
        let mut profile = dev.as_ref().map(|d| self.profiles.profile(d));
        if let (Some(p), Some(c)) = (profile.as_mut(), choice.as_ref()) {
            if let Some(r) = c.rate {
                p.rate = r;
            }
            if let Some(b) = c.buffer {
                p.buffer = b;
            }
            // 1.6.4 devices: "" is the device's own inputs.
            if let Some(i) = c.input.as_ref() {
                p.input_device = Some(i.clone()).filter(|i| !i.is_empty());
            }
        }
        let mut why = String::new();
        if want.is_some() && dev.as_ref().map(|d| &d.id) != want.as_ref() {
            why = format!("{} is not there; ", want.unwrap_or_default());
        }
        // 1.6.4 devices: the INPUT DEVICE (JACK only), when it is there
        // with inputs; else the device's own.
        let is_jack = dev
            .as_ref()
            .is_some_and(|d| d.backend == niruio::audio::Backend::Jack);
        let input_device = profile
            .as_ref()
            .and_then(|p| p.input_device.clone())
            .filter(|_| is_jack);
        let input_dev = input_device.as_ref().and_then(|id| {
            list.iter()
                .find(|d| {
                    &d.id == id
                        && !d.capture.is_empty()
                        && d.backend == niruio::audio::Backend::Jack
                })
                .cloned()
        });
        if let (Some(id), None) = (input_device.as_ref(), input_dev.as_ref()) {
            why.push_str(&format!("input device {id} is not there; "));
        }
        let mut opts = MultiOptions {
            backend: dev
                .as_ref()
                .map(|d| d.backend)
                .unwrap_or(niruio::audio::Backend::Null),
            client_name: "NIRUDAW".into(),
            device: dev.as_ref().map(|d| d.id.clone()),
            input_device: input_dev.as_ref().map(|d| d.id.clone()),
            rate: profile.as_ref().map(|p| p.rate).unwrap_or(48_000),
            buffer_frames: profile.as_ref().map(|p| p.buffer),
            cue: profile.as_ref().and_then(|p| p.cue),
            aux: profile.as_ref().map(|p| p.aux()).unwrap_or_default(),
            jack_lib: devices::jack_lib_from_env(),
        };
        // 1.17 rate: under JACK, ask for the project's rate.
        opts.rate = self.rate_for_open(opts.backend, opts.rate);
        let mut rate = opts.rate;
        let mut opened = None;
        for attempt in 0..3 {
            let (out, host) = self.open_with(&opts, rate);
            match out {
                Ok(o) if o.rate() != rate && attempt == 0 => {
                    // JACK runs at the server's rate: start over at it.
                    rate = o.rate();
                    drop(o);
                    continue;
                }
                Ok(o) => {
                    opened = Some((o, host));
                    break;
                }
                Err(e) => {
                    why.push_str(&e);
                    if opts.backend == niruio::audio::Backend::Null {
                        break;
                    }
                    opts.backend = niruio::audio::Backend::Null;
                    opts.device = None;
                    opts.input_device = None;
                    rate = 48_000;
                    why.push_str("; ");
                }
            }
        }
        let (meas_tx, meas_back);
        match opened {
            Some((out, (host, tx, back))) => {
                self.host = host;
                meas_tx = tx;
                meas_back = back;
                let line = format!(
                    "{} {} kHz {}{}",
                    dev.as_ref()
                        .filter(|d| out.backend() != niruio::audio::Backend::Null
                            || d.backend == niruio::audio::Backend::Null)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| out.backend_name().to_string()),
                    out.rate() as f32 / 1000.0,
                    out.buffer_frames(),
                    if why.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", why.trim_end_matches("; "))
                    }
                );
                self.audio.line = line;
                self.audio.line_buf = out.buffer_frames();
                // 1.6.4 devices: the inputs in use, from the INPUT DEVICE
                // when it gave them.
                let from = out
                    .inputs()
                    .first()
                    .and_then(|p| p.split_once(':'))
                    .map(|(c, _)| c.to_string());
                self.audio.input_from = from.filter(|c| dev.as_ref().is_some_and(|d| &d.id != c));
                self.audio.input_count = out.inputs().len() as u32;
                // 1.6.5 io: an ALSA output that records nothing (HDMI).
                if dev.as_ref().is_some_and(|d| {
                    d.backend == niruio::audio::Backend::Alsa && d.capture.is_empty()
                }) && out.backend() == niruio::audio::Backend::Alsa
                {
                    self.audio.input_count = 0;
                }
                if let Some(c) = self.audio.input_from.as_ref() {
                    self.audio.line.push_str(&format!(", inputs from {c}"));
                }
                if let (Some(p), Some(_)) = (profile.as_mut(), self.audio.input_from.as_ref()) {
                    p.inputs = out
                        .inputs()
                        .iter()
                        .map(|x| x.split_once(':').map(|(_, b)| b).unwrap_or(x).to_string())
                        .collect();
                }
                self.audio.out = Some(out);
            }
            None => {
                let (host, _rt) = pair(48_000.0, None);
                self.host = host;
                let (a, _, _) = Audio::none(format!("no sound: {why}"));
                meas_tx = a.meas_tx;
                meas_back = a.meas_back;
                self.audio.line = format!("no sound: {why}");
                self.audio.out = None;
                self.audio.input_from = None;
                self.audio.input_count = 0;
            }
        }
        self.audio.meas_tx = meas_tx;
        self.audio.meas_back = meas_back;
        self.audio.device = dev;
        self.audio.profile = profile;
        self.audio.measuring = None;
        self.reamping = false;
        self.reamp_cue = None;
        self.generations.clear();
        // 1.9.0 hw: the inserts on this device before the first program.
        self.hw_opened();
        self.host.sync(&self.project, &self.dir);
        self.need_sync = false;
        self.port_gen = u64::MAX;
        self.send_input_track();
        self.send_follow();
        self.monitor_opened();
        // A new audio thread: its retro rings are made again.
        self.retro_key.clear();
        self.retro_secs = 0;
        self.send_trims();
        // 1.6.5 io: named inputs find their channels on this device.
        self.follow_input_names();
        // 1.16.1 buffer: the chosen size is applied again.
        self.buffer_reset();
        // 1.17 rate: the device against the project's rate.
        self.rate_opened();
    }

    // 1.6.5 io
    /// The ids of the devices the inputs come from and the outputs go to
    /// (the INPUT DEVICE's for the inputs when it gave them).
    fn io_ids(&self) -> Option<(String, String)> {
        let d = self.audio.device.as_ref()?;
        let input = self
            .audio
            .input_from
            .clone()
            .unwrap_or_else(|| d.id.clone());
        Some((input, d.id.clone()))
    }

    /// The device in use as Settings, I/O and the IN menu show it.
    fn io_view(&self) -> Option<crate::iomap::IoView> {
        let d = self.audio.device.as_ref()?;
        let (in_id, out_id) = self.io_ids()?;
        let short = |p: &String| p.split_once(':').map(|(_, b)| b).unwrap_or(p).to_string();
        let (ins, outs): (Vec<String>, Vec<String>) = match self.audio.out.as_ref() {
            Some(o) => (
                o.inputs()
                    .iter()
                    .take(self.audio.input_count as usize)
                    .map(short)
                    .collect(),
                o.outputs().iter().map(short).collect(),
            ),
            None => (
                d.capture.iter().map(short).collect(),
                d.playback.iter().map(short).collect(),
            ),
        };
        let in_name = if ins.is_empty() {
            String::new()
        } else if self.audio.input_from.is_some() {
            in_id.clone()
        } else {
            d.name.clone()
        };
        Some(crate::iomap::IoView::new(
            &in_name,
            &ins,
            &self.profiles.io(&in_id),
            &d.name,
            &outs,
            &self.profiles.io(&out_id),
        ))
    }

    fn io_msg(&self) -> FromEngine {
        FromEngine::Io {
            view: self.io_view(),
        }
    }

    /// Name, link or hide a channel of the device in use.
    fn set_io(&mut self, change: crate::iomap::IoChange) {
        let (Some(view), Some((in_id, out_id))) = (self.io_view(), self.io_ids()) else {
            self.message("No device in use", true);
            return;
        };
        let input = change.input();
        let (id, count) = if input {
            (in_id, view.in_ports.len())
        } else {
            (out_id, view.out_ports.len())
        };
        if self.profiles.change_io(&id, &change, count) {
            if let Err(e) = self.profiles.save() {
                self.message(&format!("devices.json: {e}"), true);
            }
            let m = self.io_msg();
            self.broadcast(&m);
        }
    }

    /// Audio tracks set to a named input move to the channels with that
    /// name on the device in use (one undo step), when they are not on
    /// them already: "GUITAR DI" is input 1 on one interface and 5 on
    /// another.
    fn follow_input_names(&mut self) {
        let Some(view) = self.io_view().filter(|v| !v.in_ports.is_empty()) else {
            return;
        };
        let mut moved = Vec::new();
        let ops: Vec<Op> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .filter_map(|t| {
                let to = crate::iomap::follow(&view, &t.input)?;
                moved.push(format!("{} to {}", t.name, view.label(true, &to)));
                Some(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Input(Input {
                        audio: to,
                        name: t.input.name.clone(),
                    }),
                })
            })
            .collect();
        if ops.is_empty() {
            return;
        }
        let op = if ops.len() == 1 {
            ops.into_iter()
                .next()
                .unwrap_or(Op::Batch { ops: Vec::new() })
        } else {
            Op::Batch { ops }
        };
        if self.apply(op, None) {
            self.message(
                &format!("Inputs by name on this device: {}", moved.join(", ")),
                false,
            );
        }
    }

    #[allow(clippy::type_complexity)]
    fn open_with(
        &mut self,
        opts: &MultiOptions,
        rate: u32,
    ) -> (
        Result<MultiOutput, String>,
        (Host, Tx<Box<Measure>>, Rx<Box<Measure>>),
    ) {
        self.midi_in = None;
        let mut reader = None;
        let midi_sel =
            std::env::var("NIRUDAW_MIDI").unwrap_or_else(|_| self.settings.midi_in.clone());
        if midi_sel != "none" {
            if let Ok(mut m) = niruio::midi::MidiIn::open("NIRUDAW") {
                m.select(niruio::midi::Selection::from_text(&midi_sel));
                reader = m.take_reader();
                self.midi_in = Some(m);
            }
        }
        let (host, mut rt) = pair(rate as f32, reader);
        // Worker threads for the tracks, made here (never on the audio
        // thread), real time when allowed; from the first block they
        // follow the audio thread's priority, one under it (1.15 perf,
        // engine/pool.rs).
        rt.set_pool(
            crate::engine::pool::Pool::new(self.settings.dsp_workers(), 9),
            false,
        );
        self.dsp_workers = rt.workers();
        // 1.18 antic: off unless turned on (settings.json `anticipative`
        // or NIRUDAW_ANTICIPATIVE=1).
        let ahead = self.settings.ahead();
        if let Some(c) = ahead.as_ref() {
            eprintln!(
                "nirudaw engine: anticipative rendering on: {} ms ahead, {} thread{}, priority {}",
                c.ms,
                c.threads,
                if c.threads == 1 { "" } else { "s" },
                c.prio
            );
        }
        rt.set_ahead(ahead, true);
        self.perf.prio_logged = false;
        // 1.5.2 perf-dsp: the layout, once per device.
        eprintln!(
            "nirudaw engine: cpu: {}; {} dsp workers{}; simd {} (this build {})",
            crate::engine::topo::machine().plan(None).summary(),
            self.dsp_workers,
            if crate::engine::topo::pinning() {
                ", pinned"
            } else {
                ", not pinned (NIRUDAW_PIN=0)"
            },
            niruaudio::simd::level().name(),
            niruaudio::simd::compiled().name(),
        );
        let (meas_tx, meas_rx) = queue::<Box<Measure>>(2);
        let (back_tx, meas_back) = queue::<Box<Measure>>(2);
        let src = EngineSource {
            rt,
            meas: meas_rx,
            back: back_tx,
            cur: None,
            test: self.tester.clone(),
            phase: 0.0,
            rate: rate as f32,
        };
        let o = MultiOptions {
            rate,
            ..opts.clone()
        };
        (
            MultiOutput::open(&o, Box::new(src)),
            (host, meas_tx, meas_back),
        )
    }

    // 1.6.5 io
    /// What the status line says when a device opens: "IN+OUT: Scarlett
    /// 4i4  ·  48 kHz 256" (or "IN: ...  ·  OUT: ..."), or why there is no
    /// sound.
    fn device_message(&self) -> String {
        let (Some(o), Some(v)) = (self.audio.out.as_ref(), self.io_view()) else {
            return self.audio.line.clone();
        };
        if o.backend() == niruio::audio::Backend::Null {
            return self.audio.line.clone();
        }
        let input = (!v.in_device.is_empty()).then_some(v.in_device.as_str());
        let mut line = format!(
            "{}  ·  {} kHz {}",
            devices::io_line(input, &v.out_device),
            o.rate() as f32 / 1000.0,
            o.buffer_frames()
        );
        // What went wrong (a device not there) stays in the line: the
        // "(...)" after the buffer.
        let full = &self.audio.line;
        if let Some(k) = full.find(" kHz ") {
            if let Some(i) = full[k..].find(" (") {
                let tail = &full[k + i..];
                if let Some(e) = tail.rfind(')') {
                    line.push_str(&tail[..=e]);
                }
            }
        }
        line
    }

    fn device_list_msg(&self, list: Vec<MultiDevice>) -> FromEngine {
        FromEngine::Devices {
            list: list.iter().map(devices::info).collect(),
            current: self.current_device(),
            first_start: self.first_start(),
        }
    }

    /// 1.6.4 devices: the device in use as the UI sees it: its inputs are
    /// the ones opened (the INPUT DEVICE's when chosen).
    fn current_device(&self) -> Option<crate::ipc::DeviceInfo> {
        let d = self.audio.device.as_ref()?;
        let mut i = devices::info(d);
        if self.audio.out.is_some() {
            i.inputs = self.audio.input_count;
        }
        i.input_device = self
            .audio
            .profile
            .as_ref()
            .and_then(|p| p.input_device.clone());
        Some(i)
    }

    /// No device was ever chosen and none is forced by the environment
    /// (`NIRUDAW_AUDIO`, tests and scripts): the UI shows the first-start
    /// steps.
    /// No devices.json yet: the UI guides the device pick. Never with
    /// NIRUDAW_AUDIO set (tests, scripts), unless NIRUDAW_FIRST_START=1
    /// asks for it (to try the guide).
    fn first_start(&self) -> bool {
        let forced = std::env::var("NIRUDAW_FIRST_START").is_ok_and(|v| v == "1");
        self.profiles.first_start() && (forced || std::env::var_os("NIRUDAW_AUDIO").is_none())
    }

    // 1.5.0 loop
    /// Track `id`'s reamp, when it is a reamp track whose DI is there.
    fn reamp_of(&self, id: u32) -> Option<crate::model::Reamp> {
        let t = self.project.track(id)?;
        let r = t.x.reamp?;
        self.project
            .track(r.source)
            .filter(|s| s.kind == TrackKind::Audio && s.id != id)?;
        Some(r)
    }

    /// A recording starts: the DI of every armed reamp track goes out on
    /// its output (at most two; a cue channel takes the cue pair).
    fn reamp_start(&mut self) {
        let armed: Vec<crate::model::Reamp> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.arm && t.kind == TrackKind::Audio)
            .filter_map(|t| self.reamp_of(t.id))
            .take(2)
            .collect();
        if armed.is_empty() {
            return;
        }
        let Some(outs) = self.audio.out.as_ref().map(|o| o.outputs().len() as u16) else {
            return;
        };
        let mut routes = [None; 2];
        let mut cue: Vec<u32> = Vec::new();
        for (k, r) in armed.iter().enumerate() {
            if r.out >= outs.max(1) {
                self.message(
                    &format!("Reamp: the device has no output {}", r.out + 1),
                    true,
                );
                continue;
            }
            let to = if r.out < 2 {
                r.out as u8
            } else {
                cue.push(r.out as u32);
                1 + cue.len() as u8
            };
            routes[k] = Some(crate::engine::rt::Route {
                src: Some(r.source),
                out: to,
            });
        }
        if let Some(&a) = cue.first() {
            let b = cue.get(1).copied().unwrap_or(a);
            let old = self.audio.profile.as_ref().and_then(|p| p.cue);
            let ok = self
                .audio
                .out
                .as_ref()
                .is_some_and(|o| o.set_cue(Some((a, b))));
            if !ok {
                self.message("Reamp: that output cannot be used here", true);
                routes.iter_mut().for_each(|r| {
                    if r.is_some_and(|r| r.out >= 2) {
                        *r = None;
                    }
                });
            } else {
                self.reamp_cue = Some(old);
            }
        }
        if routes.iter().any(Option::is_some) {
            self.host.send(Cmd::Routes(routes));
            self.reamping = true;
        }
    }

    /// The recording is over: the outputs are the mix's again.
    fn reamp_end(&mut self) {
        if !self.reamping {
            return;
        }
        self.reamping = false;
        self.host.send(Cmd::Routes([None; 2]));
        if let (Some(old), Some(o)) = (self.reamp_cue.take(), self.audio.out.as_ref()) {
            o.set_cue(old);
        }
    }

    fn remember_profile(&mut self) {
        if let (Some(d), Some(p)) = (self.audio.device.as_ref(), self.audio.profile.as_ref()) {
            self.profiles.remember(&d.id, p.clone());
            if let Err(e) = self.profiles.save() {
                self.message(&format!("devices.json: {e}"), true);
            }
        }
    }

    // ------------------------------------------------------------ messages

    fn broadcast(&mut self, msg: &FromEngine) {
        let f = frame(msg);
        for c in self.clients.iter_mut() {
            c.push(&f);
        }
    }

    fn reply(&mut self, client: u64, msg: &FromEngine) {
        let f = frame(msg);
        if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
            c.push(&f);
        }
    }

    fn message(&mut self, text: &str, error: bool) {
        if error {
            eprintln!("nirudaw engine: {text}");
        }
        self.broadcast(&FromEngine::Message {
            text: text.to_string(),
            error,
        });
    }

    fn project_msg(&self) -> FromEngine {
        FromEngine::Project {
            project: self.project.clone(),
            dir: self.dir.clone(),
            version: self.version,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            dirty: self.dirty,
        }
    }

    fn send_project(&mut self) {
        let m = self.project_msg();
        self.broadcast(&m);
        self.mirror.diff.forget(None);
        if let Some(l) = &self.mirror.leader {
            l.project(&self.project, &self.dir, self.version);
        }
        let (p, v) = (self.project.clone(), self.version);
        self.notify(Notice::Project(&p, v));
    }

    fn touch(&mut self) {
        self.version += 1;
        if !self.dirty {
            self.dirty = true;
            self.changed_at = Some(Instant::now());
        }
    }

    // ------------------------------------------------------------ ops

    /// Apply an Op from a client or a controller with the same edit on
    /// the other tracks of a grouped track's edit group (`groups`): one
    /// undo step. Group editing off: the op alone.
    pub fn apply_grouped(&mut self, op: Op, from: Option<u64>) -> bool {
        let ops = if self.groups_off {
            vec![op]
        } else {
            crate::groups::expand(&self.project, op)
        };
        let mut ok = true;
        for o in ops {
            ok &= self.apply(o, from);
        }
        ok
    }

    /// `apply` for a recording or written automation: never mirrored
    /// into linked parts (the part recorded into is unlinked).
    fn apply_live(&mut self, op: Op) -> bool {
        self.link_live = true;
        let ok = self.apply(op, None);
        self.link_live = false;
        ok
    }

    /// Linked parts (1.5.0, `links::hook`): the edit with its copies in
    /// the other parts of a link set, or None (refused, said to `from`).
    fn link_hook(&mut self, op: Op, from: Option<u64>) -> Option<Op> {
        if self.link_skip || (self.project.links.is_empty() && !matches!(op, Op::LinkParts { .. }))
        {
            return Some(op);
        }
        let mut post = self.project.clone();
        if crate::ops::apply(&mut post, &op).is_err() {
            // The error comes from the real apply.
            return Some(op);
        }
        match crate::links::hook(&self.project, &post, &op, self.link_live) {
            crate::links::Hook::Keep => Some(op),
            crate::links::Hook::Also(more, text) => {
                if !text.is_empty() {
                    self.message(&text, false);
                }
                let mut ops = match op {
                    Op::Batch { ops } => vec![Op::Batch { ops }],
                    o => vec![o],
                };
                ops.extend(more);
                Some(Op::Batch { ops })
            }
            crate::links::Hook::Refuse(text) => {
                let m = FromEngine::Message { text, error: true };
                match from {
                    Some(c) => self.reply(c, &m),
                    None => self.broadcast(&m),
                }
                None
            }
        }
    }

    /// Apply an Op (undo step, broadcast, the engine follows). Errors go
    /// back to `from` (or everyone).
    pub fn apply(&mut self, op: Op, from: Option<u64>) -> bool {
        // 1.17 drums: a kit change that leaves notes without a sound
        // asks FIT TO KIT? (nothing moves by itself; 1.16 fitted at once).
        let kit_notice = if self.link_skip {
            None
        } else {
            crate::drummer::autofit::notice(&self.project, &op, &self.dir)
        };
        let Some(op) = self.link_hook(op, from) else {
            return false;
        };
        let written = self.auto_target(&op);
        if written.is_none() {
            self.auto_hint(&op);
        }
        match self.history.apply(&mut self.project, &op) {
            Ok(()) => {
                if let Some((key, value, before)) = written {
                    let beat = self.beat_now();
                    let now = self.secs();
                    if self.auto.moved(key, beat, value, Some(before), now) {
                        self.update_holds();
                    }
                }
                self.touch();
                let msg = FromEngine::Applied {
                    op: op.clone(),
                    version: self.version,
                    can_undo: self.history.can_undo(),
                    can_redo: self.history.can_redo(),
                };
                self.broadcast(&msg);
                let v = self.version;
                if let Some(l) = &self.mirror.leader {
                    l.send(&Msg::Op {
                        op: op.clone(),
                        version: v,
                    });
                }
                self.notify(Notice::Applied(&op, v));
                // (1.6.2 sizes: how the tracks look does not touch the
                // program.)
                if !matches!(
                    op,
                    Op::SetSlotState { .. }
                        | Op::SetHeights { .. }
                        | Op::SetViews { .. }
                        | Op::SetTrack {
                            field: TrackField::Height(_)
                                | TrackField::AutoOpen(_)
                                | TrackField::AutoH(_)
                                | TrackField::BassSound(_),
                            ..
                        }
                ) {
                    self.need_sync = true;
                }
                // (An edit with linked parts' copies is a batch.)
                let head = match &op {
                    Op::Batch { ops } if ops.len() > 1 => &ops[0],
                    o => o,
                };
                if matches!(head, Op::SetTime { .. } | Op::Retime { .. }) {
                    self.clock_update();
                }
                // 1.6.1 mod: LEARN takes the control just moved.
                if self.mod_learn.is_some() {
                    let learned = match head {
                        Op::SetTrack {
                            id,
                            field: TrackField::Volume(_),
                        } => Some((*id, Target::Volume)),
                        Op::SetTrack {
                            id,
                            field: TrackField::Pan(_),
                        } => Some((*id, Target::Pan)),
                        Op::SetSend { track, index, .. } => Some((*track, Target::Send(*index))),
                        _ => None,
                    };
                    if let Some((t, target)) = learned {
                        self.mod_learned(t, target);
                    }
                }
                if matches!(
                    head,
                    Op::SetTrack {
                        field: TrackField::Arm(_) | TrackField::RecSafe(_),
                        ..
                    } | Op::RemoveTrack { .. }
                        | Op::AddTrack { .. }
                        | Op::DuplicateTrack { .. }
                        | Op::TakesToTracks { .. }
                ) {
                    self.send_input_track();
                }
                if let Some(n) = kit_notice {
                    self.message(&n.text(), false);
                    self.broadcast(&FromEngine::KitNotice {
                        track: n.track,
                        silent: n.silent,
                        from: n.from,
                    });
                }
                true
            }
            Err(e) => {
                let m = FromEngine::Message {
                    text: e.clone(),
                    error: true,
                };
                match from {
                    Some(c) => self.reply(c, &m),
                    None => self.broadcast(&m),
                }
                false
            }
        }
    }

    /// Undo (negative) or redo (positive) several steps: one project
    /// message, one line.
    fn undo_steps(&mut self, client: u64, steps: i32) {
        let mut done = 0;
        let mut last = String::new();
        for _ in 0..steps.unsigned_abs().min(500) {
            let w = if steps > 0 {
                self.history.redo(&mut self.project)
            } else {
                self.history.undo(&mut self.project)
            };
            match w {
                Some(w) => {
                    done += 1;
                    last = w;
                }
                None => break,
            }
        }
        if done > 0 {
            self.touch();
            self.host.sync(&self.project, &self.dir);
            self.need_sync = false;
            self.send_input_track();
            self.send_project();
            self.assist_follow_history();
            let verb = if steps > 0 { "Redid" } else { "Undid" };
            let at = self
                .history
                .names(1)
                .0
                .pop()
                .unwrap_or_else(|| "as opened".into());
            self.message(
                &if done == 1 {
                    format!("{verb}: {last}")
                } else {
                    format!("{verb} {done} steps, now after: {at}")
                },
                false,
            );
        }
        let (undo, redo) = self.history.names(50);
        self.reply(client, &FromEngine::History { undo, redo });
    }

    /// Bring back a version of this project as one undo step; the project
    /// as it is now is written as a version first, so nothing is lost.
    fn restore_version(&mut self, client: u64, file: &str) {
        let p = match project::load_version(&self.dir, file) {
            Ok(p) => p,
            Err(e) => {
                self.message(&format!("Restore: {e}"), true);
                return;
            }
        };
        self.flush_states();
        if let Ok(text) = serde_json::to_vec(&self.project) {
            if let Err(e) = project::write_version(&self.dir, &text, project::now_secs()) {
                self.message(
                    &format!("Restore: could not keep the project first: {e}"),
                    true,
                );
                return;
            }
        }
        if self.rec.is_some() {
            self.stop();
        }
        let when = project::versions(&self.dir)
            .into_iter()
            .find(|v| v.file == file)
            .map(|v| project::ago(project::now_secs().saturating_sub(v.modified)))
            .unwrap_or_default();
        self.history.replace(
            &mut self.project,
            p,
            &format!("Restore the version from {when}"),
        );
        self.touch();
        self.host.sync(&self.project, &self.dir);
        self.need_sync = false;
        self.send_input_track();
        self.send_project();
        self.message(
            &format!("Restored the version from {when} (Ctrl+Z goes back)"),
            false,
        );
        let m = FromEngine::Versions {
            list: project::versions(&self.dir),
            now: project::now_secs(),
        };
        self.reply(client, &m);
    }

    fn undo(&mut self, redo: bool) {
        if self.show {
            return self.message("Show mode: undo is locked (Ctrl+Shift+L unlocks)", true);
        }
        let what = if redo {
            self.history.redo(&mut self.project)
        } else {
            self.history.undo(&mut self.project)
        };
        match what {
            Some(w) => {
                self.touch();
                self.host.sync(&self.project, &self.dir);
                self.need_sync = false;
                self.send_input_track();
                self.send_project();
                self.assist_follow_history();
                self.message(
                    &format!("{} {}", if redo { "Redo:" } else { "Undo:" }, w),
                    false,
                );
            }
            None => self.message(
                if redo {
                    "Nothing to redo"
                } else {
                    "Nothing to undo"
                },
                false,
            ),
        }
    }

    /// The track that gets MIDI input: armed instruments (the Rt's own
    /// rule), else the selected one, else the first instrument.
    fn input_track(&self) -> Option<u32> {
        let p = &self.project;
        p.tracks
            .iter()
            .find(|t| t.arm && t.kind == TrackKind::Instrument)
            .or_else(|| {
                self.selected
                    .and_then(|id| p.track(id))
                    .filter(|t| t.kind == TrackKind::Instrument)
            })
            .or_else(|| p.tracks.iter().find(|t| t.kind == TrackKind::Instrument))
            .map(|t| t.id)
    }

    fn send_input_track(&mut self) {
        let id = self
            .selected
            .and_then(|id| self.project.track(id))
            .filter(|t| t.kind == TrackKind::Instrument)
            .map(|t| t.id)
            .or_else(|| self.input_track())
            .unwrap_or(0);
        self.host.send(Cmd::InputTrack(id));
    }

    // ------------------------------------------------------------ plugin states

    /// Read changed plugin states into the project at once (no undo
    /// step): before the audio thread is replaced.
    /// The master and click trims to the audio thread (1.8.0: the master
    /// one with the A/B level match).
    fn send_trims(&mut self) {
        self.host
            .send(Cmd::Trims(self.trims.0 * self.ab_gain, self.trims.1));
    }

    fn flush_states(&mut self) {
        for (id, st) in self.host.changed_states() {
            // 1.16 drums2, 1.17: a kit change that leaves notes without a
            // sound is an undo step of its own (FIT TO KIT is asked for).
            let op = Op::SetSlotState {
                id,
                state: st.clone(),
            };
            if !self.link_skip
                && crate::drummer::autofit::notice(&self.project, &op, &self.dir).is_some()
            {
                self.apply(op, None);
                continue;
            }
            if let Some(s) = self.project.slot_mut(id) {
                s.state = st;
            }
        }
        // 1.17 save: a plugin edit still waiting to become an undo step
        // is saved too (it was lost before, or came after the save).
        for (id, (st, _)) in std::mem::take(&mut self.pending_states) {
            if let Some(s) = self.project.slot_mut(id) {
                s.state = st;
            }
        }
    }

    // 1.17 save
    /// Whether a plugin's new state text `now` says only what the
    /// project's `saved` text says: the same after loading (a newer
    /// plugin version writes its version and new settings at their
    /// defaults), or apart from what the plugin works out by itself (the
    /// outputs a NIRUDRUMS kit plays). Such a change is no edit: no undo
    /// step and the project stays saved.
    fn same_settings(&self, id: u32, now: &str) -> bool {
        let Some(slot) = self.project.slot(id) else {
            return false;
        };
        if slot.state.is_empty() {
            return false;
        }
        let Some(e) = crate::plugins::find(&slot.plugin) else {
            return false;
        };
        same_state_text(&e.with_values(&slot.state, |v| v.to_vec()), now)
    }

    /// Plugin edits become undo steps when they have been still 700 ms.
    fn poll_states(&mut self) {
        let now = Instant::now();
        if now.duration_since(self.last_state_poll) < Duration::from_millis(300) {
            return;
        }
        self.last_state_poll = now;
        // Cheap check first: a parameter generation moved, or every 2 s
        // (strings and data words have no generation).
        let mut moved = false;
        for (id, s) in self.host.slots.iter() {
            let g = s.shared.generation();
            if self.generations.insert(*id, g) != Some(g) {
                moved = true;
            }
        }
        if moved || now.duration_since(self.last_full_poll) > Duration::from_secs(2) {
            self.last_full_poll = now;
            for (id, st) in self.host.changed_states() {
                if let Some(l) = &self.mirror.leader {
                    if self.editors.contains_key(&id) {
                        l.send(&Msg::SlotState {
                            slot: id,
                            state: st.clone(),
                        });
                    }
                }
                self.pending_states.insert(id, (st, now));
            }
        }
        let ready: Vec<u32> = self
            .pending_states
            .iter()
            .filter(|(_, (_, t))| now.duration_since(*t) >= Duration::from_millis(700))
            .map(|(id, _)| *id)
            .collect();
        for id in ready {
            if let Some((state, _)) = self.pending_states.remove(&id) {
                if self.project.slot(id).is_some_and(|s| s.state != state) {
                    if self.same_settings(id, &state) {
                        // 1.17 save: kept quietly (saved with the project).
                        if let Some(s) = self.project.slot_mut(id) {
                            s.state = state;
                        }
                    } else {
                        self.apply(Op::SetSlotState { id, state }, None);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ transport

    // ------------------------------------------------------------ automation writing

    /// Seconds since the engine started (the writer's clock).
    fn secs(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    fn beat_now(&self) -> f64 {
        self.tempo().sample_to_beat(self.pos().max(0) as f64)
    }

    /// Off, touch or latch. Turning it off writes what was written.
    fn set_auto_mode(&mut self, mode: AutoMode) {
        if mode == self.auto.mode {
            return;
        }
        if self.auto.busy() {
            let beat = self.beat_now();
            self.auto.finish(beat);
            self.auto_commit();
        }
        self.auto.mode = mode;
        let text = match mode {
            AutoMode::Off => "Automation: playing back",
            AutoMode::Touch => "Automation: TOUCH writes what you hold while it plays",
            AutoMode::Latch => "Automation: LATCH writes from the first move until stop",
        };
        self.message(text, false);
        self.send_status(None);
    }

    /// The engine stops playing the old automation of what is being
    /// written (from the next sync).
    fn update_holds(&mut self) {
        let mut held = Vec::new();
        let mut held_cc = Vec::new();
        for k in self.auto.holding() {
            match k {
                Key::Lane(t, target) => held.push((t, target)),
                Key::Cc(t, cc) => held_cc.push((t, cc)),
            }
        }
        if held != self.host.held || held_cc != self.host.held_cc {
            self.host.held = held;
            self.host.held_cc = held_cc;
            self.need_sync = true;
        }
    }

    /// What an Op moves that automation can write: (key, new value,
    /// value before).
    fn auto_target(&self, op: &Op) -> Option<(Key, f32, f32)> {
        if !self.auto.on() || !self.playing() {
            return None;
        }
        // 1.12.0 auto: a lane that is off keeps its points; the control
        // sets the value as if there were no lane.
        let (track, target) = control_target(op)?;
        if self.lane_of(track, &target).is_some_and(|l| !l.on) {
            return None;
        }
        match op {
            Op::SetTrack { id, field } => {
                let t = self.project.track(*id)?;
                match field {
                    TrackField::Volume(v) => {
                        Some((Key::Lane(*id, Target::Volume), *v, t.volume_db))
                    }
                    TrackField::Pan(v) => Some((Key::Lane(*id, Target::Pan), *v, t.pan)),
                    _ => None,
                }
            }
            Op::SetSend {
                track,
                index,
                level_db,
                ..
            } => {
                let t = self.project.track(*track)?;
                let before = t.sends.get(*index)?.level_db;
                Some((Key::Lane(*track, Target::Send(*index)), *level_db, before))
            }
            Op::SetMaster {
                field: crate::ops::MasterField::Volume(v),
            } => Some((
                Key::Lane(0, Target::Volume),
                *v,
                self.project.master.volume_db,
            )),
            _ => None,
        }
    }

    // 1.12.0 auto
    /// Track `track`'s lane for `target` (0: the master's).
    fn lane_of(&self, track: u32, target: &Target) -> Option<&crate::model::Lane> {
        let list = if track == 0 {
            &self.project.master.automation
        } else {
            &self.project.track(track)?.automation
        };
        list.iter().find(|l| &l.target == target)
    }

    /// A control moved that automation does not write now: when its lane
    /// plays (and so the move is not heard) or is off, say so, once a
    /// while.
    fn auto_hint(&mut self, op: &Op) {
        let Some((track, target)) = control_target(op) else {
            return;
        };
        self.auto_hint_for(track, &target);
    }

    fn auto_hint_for(&mut self, track: u32, target: &Target) {
        let Some(lane) = self.lane_of(track, target).filter(|l| !l.points.is_empty()) else {
            return;
        };
        let name = self.lane_name(track, target);
        let writing = self.auto.on() && self.playing();
        let text = if !lane.on {
            if !writing {
                return;
            }
            format!("{name} lane is OFF: the control sets it, the lane keeps its points (its lamp turns it on)")
        } else if writing {
            return;
        } else {
            format!("{name} has automation, the lane sets it: AUTO TOUCH or LATCH writes while it plays, or draw in the lane (Alt+A shows it)")
        };
        let now = Instant::now();
        if self
            .auto_said
            .as_ref()
            .is_some_and(|(t, at)| *t == text && now.duration_since(*at).as_secs_f32() < 6.0)
        {
            return;
        }
        self.auto_said = Some((text.clone(), now));
        self.message(&text, false);
    }

    /// "PAN" (the track's own), "PAN on BASS" for the master and other
    /// tracks' names in messages, a parameter by its name.
    fn lane_name(&self, track: u32, target: &Target) -> String {
        let what = match target {
            Target::Volume => "VOLUME".to_string(),
            Target::Pan => "PAN".to_string(),
            Target::Send(i) => format!("SEND {}", i + 1),
            Target::Param(slot, key) => self
                .host
                .slots
                .get(slot)
                .and_then(|s| s.entry.params.iter().find(|p| p.key == key.as_str()))
                .map(|p| p.name.to_uppercase())
                .unwrap_or_else(|| key.to_uppercase()),
        };
        let on = if track == 0 {
            "MASTER".to_string()
        } else {
            self.project
                .track(track)
                .map(|t| t.name.clone())
                .unwrap_or_default()
        };
        format!("{what} on {on}")
    }

    /// ADD LANE FOR LAST TOUCHED: a lane (at the parameter's value now)
    /// for the parameter moved last, and the track's lanes shown.
    fn lane_last_touched(&mut self) {
        let Some((track, slot, key)) = self.last_touched.clone() else {
            return self.message(
                "Move a plugin parameter first (in its window), then ADD LANE FOR LAST TOUCHED",
                false,
            );
        };
        let target = Target::Param(slot, key);
        let name = self.lane_name(track, &target);
        let mut ops = Vec::new();
        if self.lane_of(track, &target).is_none() {
            let Some(v) = self.lane_value(track, &target) else {
                return self.message("That plugin is gone", true);
            };
            let beat = self.beat_now().max(0.0);
            ops.push(Op::SetLane {
                track,
                lane: crate::model::Lane {
                    target,
                    points: vec![(beat, v)],
                    on: true,
                },
            });
        }
        let had = ops.is_empty();
        if track != 0 {
            self.apply(
                Op::SetTrack {
                    id: track,
                    field: TrackField::AutoOpen(true),
                },
                None,
            );
        }
        for op in ops {
            self.apply(op, None);
        }
        let text = if had {
            format!("{name} has a lane already: it is shown in Record")
        } else if track == 0 {
            format!("{name}: a new automation lane (on the master)")
        } else {
            format!("{name}: a new automation lane, shown in Record (Ctrl+Z takes it away)")
        };
        self.message(&text, false);
    }

    /// The value of a lane target now (for a touch without a move).
    fn lane_value(&self, track: u32, target: &Target) -> Option<f32> {
        match target {
            Target::Volume if track == 0 => Some(self.project.master.volume_db),
            Target::Volume => self.project.track(track).map(|t| t.volume_db),
            Target::Pan => self.project.track(track).map(|t| t.pan),
            Target::Send(i) => self
                .project
                .track(track)
                .and_then(|t| t.sends.get(*i))
                .map(|s| s.level_db),
            Target::Param(slot, key) => {
                let s = self.host.slots.get(slot)?;
                Some(s.shared.get(s.entry.param(key)?))
            }
        }
    }

    /// A hand holds (or lets go of) an on-screen control: a plugin
    /// parameter, or with slot 0 "volume:ID", "pan:ID", "send:ID:I" (ID 0
    /// is the master).
    fn touch_control(&mut self, slot: u32, param: &str, on: bool) {
        if !self.auto.on() || !self.playing() {
            return;
        }
        let key = if slot == 0 {
            let mut it = param.split(':');
            let what = it.next().unwrap_or("");
            let id: u32 = match it.next().and_then(|x| x.parse().ok()) {
                Some(id) => id,
                None => return,
            };
            let target = match what {
                "volume" => Target::Volume,
                "pan" => Target::Pan,
                "send" => match it.next().and_then(|x| x.parse().ok()) {
                    Some(i) => Target::Send(i),
                    None => return,
                },
                _ => return,
            };
            Key::Lane(id, target)
        } else {
            let Some(s) = self.host.slots.get(&slot) else {
                return;
            };
            Key::Lane(s.track, Target::Param(slot, param.to_string()))
        };
        let Key::Lane(track, target) = &key else {
            return;
        };
        // 1.12.0 auto: a lane that is off is not written.
        if self.lane_of(*track, target).is_some_and(|l| !l.on) {
            return;
        }
        let Some(value) = self.lane_value(*track, target) else {
            return;
        };
        let beat = self.beat_now();
        let now = self.secs();
        if self.auto.hold(key, on, beat, value, now) {
            self.update_holds();
        }
    }

    /// A controller from a keyboard (not a control surface) while
    /// playing: K1 to K8, the mod wheel and the other continuous
    /// controllers become controller lanes of the input track's clips.
    fn auto_cc(&mut self, cc: u8, value: u8, sample: i64) {
        // Bank select, pedals and the channel mode messages are not
        // automation; a recording writes its own controllers.
        if !self.auto.on() || self.rec.is_some() || matches!(cc, 0 | 32 | 64..=69 | 96..=127) {
            return;
        }
        let Some(track) = self
            .selected
            .and_then(|id| self.project.track(id))
            .filter(|t| t.kind == TrackKind::Instrument)
            .map(|t| t.id)
            .or_else(|| self.input_track())
        else {
            return;
        };
        let beat = self.tempo().sample_to_beat(sample.max(0) as f64);
        let now = self.secs();
        if self
            .auto
            .moved(Key::Cc(track, cc), beat, value as f32 / 127.0, None, now)
        {
            self.update_holds();
        }
    }

    /// Every control tick: the editors' gestures, the writer's clock, and
    /// what was written goes into the project when the transport stops.
    fn auto_tick(&mut self) {
        let rolling = self.playing();
        let beat = self.beat_now();
        let now = self.secs();
        // Read the editors' gestures (always: the queue would grow).
        let mut moves: Vec<(Key, bool, Option<bool>, f32)> = Vec::new();
        let mut learned = None;
        let mut touched = None;
        for (id, s) in self.host.slots.iter() {
            self.edits.clear();
            s.shared.take_edits(&mut self.edits, false);
            // 1.6.1 mod: LEARN takes the first knob touched in a window.
            if self.mod_learn.is_some() && learned.is_none() && s.track != 0 {
                use niruaudio::shared::Edit;
                if let Some(i) = self.edits.iter().find_map(|e| match *e {
                    Edit::Begin(i) | Edit::Set(i, _) => Some(i),
                    Edit::End(_) => None,
                }) {
                    if let Some(info) = s.entry.params.get(i as usize).filter(|p| {
                        p.automatable && matches!(p.kind, niruaudio::param::Kind::Float { .. })
                    }) {
                        learned = Some((s.track, Target::Param(*id, info.key.to_string())));
                    }
                }
            }
            // 1.12.0 auto: the parameter moved last (ADD LANE FOR LAST
            // TOUCHED), and a hint when its lane plays over the move.
            let moved = self.edits.iter().rev().find_map(|e| match *e {
                niruaudio::shared::Edit::Begin(i) | niruaudio::shared::Edit::Set(i, _) => Some(i),
                niruaudio::shared::Edit::End(_) => None,
            });
            if let Some(info) = moved
                .and_then(|i| s.entry.params.get(i as usize))
                .filter(|p| p.automatable)
            {
                touched = Some((s.track, *id, info.key.to_string()));
            }
            if !(rolling && self.auto.on()) {
                continue;
            }
            for e in self.edits.iter() {
                use niruaudio::shared::Edit;
                let (i, hold, value) = match *e {
                    Edit::Begin(i) => (i, Some(true), s.shared.get(i as usize)),
                    Edit::End(i) => (i, Some(false), s.shared.get(i as usize)),
                    Edit::Set(i, v) => (i, None, v),
                };
                let Some(info) = s.entry.params.get(i as usize) else {
                    continue;
                };
                if !info.automatable {
                    continue;
                }
                let key = Key::Lane(s.track, Target::Param(*id, info.key.to_string()));
                moves.push((key, hold.is_none(), hold, value));
            }
        }
        if let Some((t, target)) = learned {
            self.mod_learned(t, target);
        }
        if let Some((track, slot, key)) = touched {
            let target = Target::Param(slot, key.clone());
            self.last_touched = Some((track, slot, key));
            self.auto_hint_for(track, &target);
        }
        let mut changed = false;
        for (key, is_move, hold, value) in moves {
            // 1.12.0 auto: a lane that is off is not written.
            if let Key::Lane(t, target) = &key {
                if self.lane_of(*t, target).is_some_and(|l| !l.on) {
                    continue;
                }
            }
            changed |= match hold {
                Some(on) => self.auto.hold(key, on, beat, value, now),
                None if is_move => self.auto.moved(key, beat, value, None, now),
                None => false,
            };
        }
        if rolling {
            changed |= self.auto.tick(beat, now);
        } else if self.auto.busy() {
            self.auto.finish(beat);
            changed = true;
        }
        if changed {
            self.update_holds();
        }
        if !rolling {
            self.auto_commit();
        }
    }

    /// 1.6.1 mod: LEARN found `target` of `track`: it joins the waiting
    /// modulator (once), and learning stops.
    fn mod_learned(&mut self, track: u32, target: Target) {
        let Some(id) = self.mod_learn.take() else {
            return;
        };
        let Some(mut m) = self.project.mods.iter().find(|m| m.id == id).cloned() else {
            return;
        };
        if let crate::modulate::ModKind::Follower { source, .. } = m.kind {
            if source == track {
                return self.message(&format!("{}: a track cannot follow itself", m.name), true);
            }
        }
        let tname = self
            .project
            .track(track)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        if m.targets
            .iter()
            .any(|t| t.track == track && t.target == target)
        {
            self.message(&format!("{} already moves that on {tname}", m.name), false);
        } else {
            let depth = crate::modulate::default_depth(&target);
            m.targets.push(crate::modulate::ModTarget {
                track,
                target,
                depth,
            });
            let name = m.name.clone();
            if self.apply(Op::SetMod { m }, None) {
                self.message(&format!("{name} moves {tname} now"), false);
            }
        }
        self.send_status(None);
    }

    /// Write the finished passes (one undo step).
    fn auto_commit(&mut self) {
        let passes = self.auto.take_done();
        if passes.is_empty() {
            return;
        }
        let tm = self.tempo();
        if let Some(op) = autowrite::commit(&self.project, &tm, passes) {
            // 1.12.0 auto: what was written, by name.
            let mut names: Vec<String> = Vec::new();
            let ops: Vec<&Op> = match &op {
                Op::Batch { ops } => ops.iter().collect(),
                o => vec![o],
            };
            for o in ops {
                if let Op::SetLane { track, lane } = o {
                    let n = self.lane_name(*track, &lane.target);
                    if !names.contains(&n) {
                        names.push(n);
                    }
                }
            }
            let n = names.len();
            if self.apply_live(op) {
                let text = if n == 0 {
                    "Automation written (Ctrl+Z undoes it)".to_string()
                } else {
                    format!(
                        "Automation written: {} (Ctrl+Z undoes it)",
                        names.join(", ")
                    )
                };
                self.message(&text, false);
            }
        }
        self.update_holds();
    }

    fn transport(&mut self, cmd: TransportCmd) {
        // 1.9.0 hw: a real-time render owns the transport.
        if self.live_busy() {
            if matches!(cmd, TransportCmd::Stop | TransportCmd::Toggle) {
                return self.live_cancel();
            }
            return self.message(
                "A real-time render runs through the hardware: Stop or Escape cancels it",
                true,
            );
        }
        // 1.17 load: play waits until the project has loaded.
        if let Some(w) = self.load.as_mut() {
            match cmd {
                TransportCmd::Stop => w.after = None,
                TransportCmd::Play
                | TransportCmd::Toggle
                | TransportCmd::Record
                | TransportCmd::RecordOrRetake => {
                    w.after = if w.after.is_some() && cmd == TransportCmd::Toggle {
                        None
                    } else {
                        Some(cmd)
                    };
                    let text = if w.after.is_some() {
                        "Plays when the project has loaded"
                    } else {
                        "Will not play after loading"
                    };
                    return self.message(text, false);
                }
                _ => {}
            }
        }
        let tm = self.tempo();
        // Any transport key ends an AUTO REVIEW pass (it plays on).
        self.review_stop = None;
        match cmd {
            TransportCmd::Rehearse => self.rehearse(),
            TransportCmd::Play => self.play(),
            TransportCmd::Stop => self.stop(),
            TransportCmd::Toggle => {
                if self.playing() {
                    self.stop()
                } else {
                    self.play()
                }
            }
            TransportCmd::Record => self.record(),
            TransportCmd::StopRecord => self.stop_record(false),
            TransportCmd::Retake => self.record_again(false),
            TransportCmd::KeepAndRecord => self.record_again(true),
            TransportCmd::RecordOrRetake => self.record_again(false),
            TransportCmd::Locate { beat } => self.locate(tm.beat_to_sample(beat.max(0.0))),
            TransportCmd::Start => self.locate(0.0),
            TransportCmd::End => {
                let e = self.project.end_beat(&tm);
                self.locate(tm.beat_to_sample(e));
            }
            TransportCmd::Nudge { by } => {
                let beat = tm.sample_to_beat(self.pos().max(0) as f64);
                let step = if tm.free { by } else { by * tm.bar_len(beat) };
                self.locate(tm.beat_to_sample((beat + step).max(0.0)));
            }
        }
        let pos = self.pos();
        self.notify(Notice::Transport(cmd, pos));
    }

    fn locate(&mut self, s: f64) {
        let s = s.round() as i64;
        self.host.send(Cmd::Locate(s));
        self.host.status.pos.store(s, Ordering::Relaxed);
        self.clock_update();
    }

    fn play(&mut self) {
        // 1.17 rate: never out of time.
        if !self.playing() && self.rate_refuses(false) {
            return;
        }
        if !self.playing() {
            self.hops.clear();
            self.hops_seen = 0;
            self.lufs_i = -144.0;
        }
        self.host.send(Cmd::Play);
        self.host.status.playing.store(true, Ordering::Relaxed);
        self.clock_update();
    }

    fn stop(&mut self) {
        if let Some(r) = self.rec.as_mut() {
            r.stopping = true;
        }
        self.host.send(Cmd::Stop);
        self.host.status.playing.store(false, Ordering::Relaxed);
        self.clock_update();
    }

    fn record(&mut self) {
        self.record_as(false);
    }

    /// REHEARSE (1.5.0): the punch pass of PUNCH RANGE or PUNCH CLIP,
    /// pre-roll to post-roll, with the tape monitoring switching at the
    /// punch in and out, and nothing recorded.
    fn rehearse(&mut self) {
        if let Some(r) = self.rec.as_ref() {
            // A recording that is still finishing (its files closing):
            // REHEARSE starts as soon as its clips are made. One that
            // still records has to be stopped first.
            if r.stopping {
                self.rehearse_next = true;
                self.message("REHEARSE starts when the recording is finished", false);
            } else {
                self.message("REHEARSE: stop the recording first", true);
            }
            return;
        }
        self.rehearse_next = false;
        let tm = self.tempo();
        match crate::recmode::punch_span(&self.project, &self.sel_clips, &tm) {
            Ok(Some(_)) => {
                if self.playing() {
                    self.stop();
                }
                self.record_as(true);
            }
            Ok(None) => self.message(
                "REHEARSE plays a punch: set REC MODE to PUNCH RANGE or PUNCH CLIP",
                false,
            ),
            Err(e) => self.message(e, true),
        }
    }

    fn record_as(&mut self, rehearse: bool) {
        if self.rec.is_some() {
            return;
        }
        self.review_stop = None;
        let mode = crate::recmode::mode(&self.project);
        let span = match crate::recmode::punch_span(&self.project, &self.sel_clips, &self.tempo()) {
            Ok(s) => s,
            Err(e) => {
                self.message(e, true);
                return;
            }
        };
        if self.audio.out.is_none() {
            self.message("No audio device: nothing can record", true);
            return;
        }
        // 1.17 rate: a take at another rate would not fit the project.
        if self.rate_refuses(true) {
            return;
        }
        // 1.16.1 buffer: the take runs at the record buffer from its
        // first block.
        if !self.playing() {
            self.buffer_settle();
        }
        let rate = self.audio.rate();
        let tm = self.tempo();
        let p = self.project.clone();
        let mut set = Box::new(RecordSet {
            inputs: Vec::new(),
            outputs: Vec::new(),
            master: None,
            start: self.pos().max(0),
            frames: 0,
            punch: None,
            punch_h: 0,
            fly: false,
            count: true,
            x: crate::engine::rt::RecordX {
                handles: false,
                rehearse,
            },
        });
        let mut writers = Vec::new();
        let stamp = project::stamp();
        let mut errors = Vec::new();
        for t in p
            .tracks
            .iter()
            .filter(|t| t.arm && t.kind == TrackKind::Audio && !rehearse)
        {
            let chans = if t.stereo() { 2 } else { 1 };
            let base = project::folder_name(&t.name).replace(' ', "-");
            let mut rel = format!("media/{base}-{stamp}.wav");
            let mut k = 2;
            while self.dir.join(&rel).exists() {
                rel = format!("media/{base}-{stamp}-{k}.wav");
                k += 1;
            }
            // 1.20 recover: a second copy on another disk, when set.
            let second = self.second_copy_path(&rel);
            match StreamWriter::create_with_copy(
                &self.dir.join(&rel),
                chans,
                rate,
                10.0,
                second.as_deref(),
            ) {
                Ok((w, tap)) => {
                    set.inputs.push((t.id, tap));
                    writers.push((t.id, w, rel));
                }
                Err(e) => errors.push(e),
            }
        }
        let midi_tracks: Vec<u32> = p
            .tracks
            .iter()
            .filter(|t| t.arm && t.kind == TrackKind::Instrument && !rehearse)
            .map(|t| t.id)
            .collect();
        for e in errors {
            self.message(&format!("cannot record: {e}"), true);
        }
        if writers.is_empty() && midi_tracks.is_empty() && !rehearse {
            self.message("Arm a track to record", true);
            return;
        }
        // No room on the disk: nothing starts (the files go again).
        self.disk = (
            Some(Instant::now()),
            crate::recsafety::free_bytes(&self.dir),
        );
        self.disk_warned = false;
        if !writers.is_empty() {
            let bps = crate::recsafety::armed_bytes_per_sec(&p, rate);
            let left = self
                .disk
                .1
                .and_then(|f| crate::recsafety::free_secs(f, bps));
            if left.is_some_and(|s| s < crate::recsafety::DISK_STOP_SECS * 2.0) {
                for (_, w, rel) in writers {
                    drop(w);
                    let _ = std::fs::remove_file(self.dir.join(&rel));
                }
                self.message(
                    "Not enough disk space to record: free some space first",
                    true,
                );
                return;
            }
        }
        let loop_range = p.looping.on.then(|| {
            (
                tm.beat_to_sample(p.looping.start).round() as i64,
                tm.beat_to_sample(p.looping.end).round() as i64,
            )
        });
        // The record mode's punch range (1.5.0): the ruler's range in
        // PUNCH RANGE, the selected clips' span in PUNCH CLIP, none from
        // the cursor (a range that is set but not used stays quiet).
        let punch = span;
        // 1.4.1 tape-style punch: with auto punch and the transport
        // stopped, recording starts the pre-roll before the range and the
        // transport stops the post-roll after it. REC while playing
        // without a punch range punches in on the fly.
        let playing = self.playing();
        let looping = loop_range.is_some();
        let xf_ms = p
            .click
            .punch_xf
            .clamp(crate::comp::XF_MIN_MS, crate::comp::XF_MAX_MS) as f64;
        set.punch_h = ((xf_ms / 1000.0) * rate as f64 / 2.0).round() as i64;
        set.punch = punch.map(|(a, b)| {
            (
                tm.beat_to_sample(a).round() as i64,
                tm.beat_to_sample(b).round() as i64,
            )
        });
        set.fly = playing && punch.is_none() && !rehearse;
        // 1.20 free time: no count-in either (nothing gives a tempo).
        set.count = !playing && !p.click.free_time;
        // FROM CURSOR: the count-in is recorded as hidden handles.
        set.x.handles = mode == crate::recmode::RecMode::Cursor && !playing && !rehearse;
        let cue = set.x.handles.then_some(set.start);
        let mut auto_stop = None;
        if let (Some((a, b)), false, false) = (punch, playing, looping) {
            let pre = p.click.punch_pre as f64;
            let post = p.click.punch_post as f64;
            if pre > 0.0 {
                let from = if tm.free {
                    a - pre * 4.0
                } else {
                    a - pre * tm.bar_len(a)
                };
                set.start = tm.beat_to_sample(from.max(0.0)).round() as i64;
                // The pre-roll is the count-in.
                set.count = false;
            }
            if pre > 0.0 || post > 0.0 {
                let to = if tm.free {
                    b + post * 4.0
                } else {
                    b + post * tm.bar_len(b)
                };
                auto_stop = Some(tm.beat_to_sample(to).round() as i64);
            }
        }
        let fly = set.fly;
        let start = set.start;
        self.rec = Some(Recording {
            writers,
            midi_tracks,
            events: Vec::new(),
            start,
            started: false,
            looped: Vec::new(),
            loop_range,
            punch,
            stopping: false,
            retake: false,
            again: false,
            from: start,
            begun: Instant::now(),
            serial: {
                self.rec_serial += 1;
                self.rec_serial
            },
            sent_peaks: Vec::new(),
            sent_events: 0,
            sent_pass: 0,
            auto_stop,
            fly,
            punches: Vec::new(),
            cue,
            rehearse,
            journal: None,
            second_warned: false,
        });
        // 1.20 recover: the journal knows where this records, before a
        // sample is written.
        self.journal_begin();
        self.second_copy_warn();
        if rehearse {
            self.message("REHEARSE: the punch plays, nothing records", false);
        }
        if fly {
            self.message("Punched in: REC punches out and in again, Stop ends", false);
        }
        if !self.playing() {
            self.hops.clear();
        }
        self.reamp_start();
        // 1.6.6: a change just made (a track armed a moment ago) reaches
        // the audio thread before the record command, never a block
        // after it: otherwise the first block of an armed track can be
        // missing and the take lands one buffer early.
        if self.need_sync {
            self.need_sync = false;
            self.host.sync(&self.project, &self.dir);
        }
        self.host.send(Cmd::Record(set, loop_range.is_some()));
        self.host.status.playing.store(true, Ordering::Relaxed);
        self.clock_update();
    }

    fn stop_record(&mut self, retake: bool) {
        // Punch on the fly: REC punches out, and in again.
        if let Some(r) = self
            .rec
            .as_ref()
            .filter(|r| r.fly && !r.stopping && !retake)
        {
            let out = r.punches.last().is_some_and(|p| p.1);
            self.host.send(Cmd::FlyPunch);
            self.message(
                if out {
                    "Punched out (REC punches in again)"
                } else {
                    "Punched in"
                },
                false,
            );
            return;
        }
        if let Some(r) = self.rec.as_mut() {
            r.stopping = true;
            r.retake = retake;
            self.host.send(Cmd::StopRecord);
        } else if retake {
            self.record();
        }
    }

    /// REAPER's E (`keep` false: throw the take away) and Shift+E (`keep`:
    /// keep it as a take): stop, then record again from where this
    /// recording started, with the count-in and pre-roll as set. When
    /// nothing records, start recording.
    fn record_again(&mut self, keep: bool) {
        let Some(r) = self.rec.as_mut() else {
            self.record();
            return;
        };
        r.retake = !keep;
        r.again = true;
        self.stop();
    }

    /// Recordings that came back from the audio thread become clips.
    fn finish_records(&mut self, force: bool) {
        let mut live_back = false;
        let mut rec_back = false;
        for set in self.host.collect() {
            if set.master.is_some() {
                live_back = true;
            } else {
                rec_back = true;
            }
            drop(set);
        }
        if live_back || (force && self.live_rec.is_some()) {
            if let Some(l) = self.live_rec.take() {
                let n = l.writers.len();
                // Frames the disk could not take in time, and files that
                // failed: said in red, never kept quiet.
                let mut lost = 0u64;
                let mut failed = None;
                for w in l.writers {
                    lost = lost.max(w.dropped());
                    if let Err(e) = w.finish() {
                        failed.get_or_insert(e);
                    }
                }
                let d = l
                    .dir
                    .strip_prefix(&self.dir)
                    .unwrap_or(&l.dir)
                    .to_path_buf();
                let rate = self.audio.rate().max(1) as u64;
                match failed {
                    Some(e) => self.message(
                        &format!("Live recording in {}: {e}", d.display()),
                        true,
                    ),
                    None if lost > 0 => self.message(
                        &format!(
                            "Live recording: {n} files in {}, but {} ms were lost (the disk was too slow)",
                            d.display(),
                            lost * 1000 / rate
                        ),
                        true,
                    ),
                    None => self.message(
                        &format!("Live recording: {n} files in {}", d.display()),
                        false,
                    ),
                }
            }
        }
        let timed_out = self
            .rec
            .as_ref()
            .is_some_and(|r| r.stopping && r.begun.elapsed() > Duration::from_secs(3600 * 24))
            || force;
        if (rec_back || timed_out) && self.rec.as_ref().is_some_and(|r| r.stopping || force) {
            if let Some(r) = self.rec.take() {
                let again = r.retake || r.again;
                let from = r.from;
                // AUTO REVIEW (1.5.0): a punch that recorded plays once
                // from its pre-roll to its post-roll.
                let review = (self.project.click.auto_review
                    && !again
                    && !r.rehearse
                    && !r.fly
                    && r.started
                    && r.punch.is_some()
                    && (!r.writers.is_empty() || !r.midi_tracks.is_empty()))
                .then_some(r.auto_stop)
                .flatten();
                self.make_clips(r);
                if let Some(stop) = review {
                    self.locate(from as f64);
                    self.play();
                    self.review_stop = Some(stop);
                    self.message("AUTO REVIEW: the punch plays once", false);
                }
                if again {
                    // From the same place, with the count-in and pre-roll.
                    self.rehearse_next = false;
                    if self.playing() {
                        self.stop();
                    }
                    self.locate(from as f64);
                    self.record();
                } else if std::mem::take(&mut self.rehearse_next) {
                    // REHEARSE asked for while this recording finished.
                    self.review_stop = None;
                    if self.playing() {
                        self.stop();
                    }
                    self.rehearse();
                }
            }
        }
    }

    /// Auto punch's post-roll: the transport stops when it is over.
    fn punch_tick(&mut self) {
        // 1.20 recover: a second copy that fails while it records is said
        // once; the take goes on.
        if self.rec.as_ref().is_some_and(|r| !r.second_warned) {
            let e = self
                .rec
                .as_ref()
                .and_then(|r| r.writers.iter().find_map(|w| w.1.second_error()));
            if let Some(e) = e {
                if let Some(r) = self.rec.as_mut() {
                    r.second_warned = true;
                }
                self.message(
                    &format!("The second copy stopped (the take records on): {e}"),
                    true,
                );
            }
        }
        let stop = self.rec.as_ref().is_some_and(|r| {
            !r.stopping && r.started && r.auto_stop.is_some_and(|s| self.pos() >= s)
        });
        if stop {
            self.stop();
        }
        // AUTO REVIEW's pass ends at the post-roll (or when stopped).
        if let Some(s) = self.review_stop {
            if !self.playing() {
                self.review_stop = None;
            } else if self.rec.is_none() && self.pos() >= s {
                self.review_stop = None;
                self.stop();
            }
        }
    }

    /// The samples a track plays at timeline sample `s` now (mono, the
    /// clip on top), for smart punch placement.
    fn old_sample(&self, t: &Track, tm: &TempoMap, s: i64, media: &mut MediaCache) -> f32 {
        let Some(c) = t
            .clips
            .iter()
            .rev()
            .filter(|c| !c.mute && matches!(&c.data, ClipData::Audio { looped: None, .. }))
            .find(|c| {
                let (a, b) = crate::punch::extent(c, tm);
                a <= s && s < b
            })
        else {
            return 0.0;
        };
        let (cs, _) = crate::punch::extent(c, tm);
        let k = crate::comp::take_at(c, (s - cs) as f64);
        let ClipData::Audio { takes, .. } = &c.data else {
            return 0.0;
        };
        let Some(tk) = takes.get(k) else { return 0.0 };
        media.mono(&self.dir, &tk.file, tk.src as i64 + (s - cs))
    }

    /// Smart punch placement: every range edge moved like `punch::place`
    /// says, the same for all tracks of an edit group (their audio summed).
    fn smart_ranges(&self, plans: &mut [PunchPlan], tm: &TempoMap, h: i64) {
        if plans.is_empty() {
            return;
        }
        let rate = tm.rate as u32;
        let half = crate::punch::window_half(rate);
        let mut media = MediaCache::default();
        let key = |t: u32| -> i64 {
            self.project
                .track(t)
                .and_then(|t| t.x.group)
                .map(|g| g as i64)
                .unwrap_or(-(t as i64) - 1)
        };
        let keys: Vec<i64> = plans.iter().map(|p| key(p.track)).collect();
        let mut ranges: Vec<Vec<(i64, i64)>> = plans.iter().map(|p| p.ranges.clone()).collect();
        crate::punch::place_ranges(&keys, &mut ranges, h, rate, |i, at| {
            let pl = &plans[i];
            let Some(t) = self.project.track(pl.track) else {
                return (vec![0.0; 2 * half + 1], vec![0.0; 2 * half + 1]);
            };
            let fs = pl.passes.last().map(|p| p.fs).unwrap_or(0);
            let o = crate::punch::window(at, half, |s| self.old_sample(t, tm, s, &mut media));
            let n = crate::punch::window(at, half, |s| media.mono(&self.dir, &pl.rel, s - fs));
            (o, n)
        });
        for (p, r) in plans.iter_mut().zip(ranges) {
            p.ranges = r;
        }
    }

    fn make_clips(&mut self, mut r: Recording) {
        self.reamp_end();
        let serial = r.serial;
        if r.rehearse {
            self.broadcast(&FromEngine::RecLive {
                live: crate::ipc::RecLive {
                    serial,
                    done: true,
                    ..Default::default()
                },
            });
            return;
        }
        let tm = self.tempo();
        // 1.5.0 loop: what was played along to came out of the mix, which
        // is late by its own delay (plugin latency, the limiter's
        // look-ahead) as well as by the device; a reamp return only by the
        // device (the DI goes out before the mix).
        let d_rt = self.audio.round_trip();
        let mix = self.host.mix_delay as i64;
        let d = d_rt + mix;
        let md = self.audio.out_latency() + mix;
        let take_each = self.project.click.loop_takes;
        let mut ops = Vec::new();
        let mut files = Vec::new();
        let xf_ms = self
            .project
            .click
            .punch_xf
            .clamp(crate::comp::XF_MIN_MS, crate::comp::XF_MAX_MS);
        let h = ((xf_ms as f64 / 1000.0) * tm.rate / 2.0).round() as i64;
        let mut plans: Vec<PunchPlan> = Vec::new();
        let mut marks: Vec<(String, Vec<u64>)> = Vec::new();
        let mut clipped: Vec<(String, usize)> = Vec::new();
        // 1.20 recover: a second copy that stopped is said once more.
        let second_failed: Vec<String> = r
            .writers
            .iter()
            .filter_map(|w| w.1.second_error())
            .collect();
        let mut kept_any = false;
        let mut kept: Vec<(u32, String)> = Vec::new();
        for (track, w, rel) in std::mem::take(&mut r.writers) {
            let cl = w.clips();
            let n = w.finish().unwrap_or(0);
            if !(r.retake || n == 0 || !r.started) {
                kept_any = true;
                kept.push((track, rel.clone()));
            }
            if !cl.is_empty() && !r.retake && n > 0 && r.started {
                let name = self
                    .project
                    .track(track)
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                clipped.push((name, cl.len()));
                marks.push((rel.clone(), cl));
            }
            if r.retake || n == 0 || !r.started {
                let _ = std::fs::remove_file(self.dir.join(&rel));
                continue;
            }
            files.push(rel.clone());
            let d = if self.reamp_of(track).is_some() {
                d_rt
            } else {
                d
            };
            // Tape-style punch (and REPLACE recordings): takes on clips.
            if let Some(pl) = self
                .project
                .track(track)
                .and_then(|t| punch_plan(t, &r, &tm, &rel, n, d, take_each, h))
            {
                plans.push(pl);
                continue;
            }
            if let Some(c) = audio_clip(&tm, &rel, n, &r, d, take_each) {
                ops.push(Op::AddClip { track, clip: c });
            }
        }
        if self.project.click.smart {
            let before: Vec<Vec<(i64, i64)>> = plans.iter().map(|p| p.ranges.clone()).collect();
            self.smart_ranges(&mut plans, &tm, h);
            // A smart boundary never leaves the music for empty space (a
            // punch from a clip's edge would grow a sliver of a clip of
            // its own there): it stays where it was asked to be.
            for (pl, was) in plans.iter_mut().zip(before) {
                let Some(t) = self.project.track(pl.track) else {
                    continue;
                };
                let spans: Vec<(i64, i64)> = t
                    .clips
                    .iter()
                    .filter(|c| !c.mute && matches!(&c.data, ClipData::Audio { .. }))
                    .map(|c| crate::punch::extent(c, &tm))
                    .collect();
                let on = |x: i64, open_end: bool| {
                    spans.iter().any(|&(a, b)| {
                        if open_end {
                            a < x && x <= b
                        } else {
                            a <= x && x < b
                        }
                    })
                };
                if pl.ranges.len() != was.len() {
                    continue;
                }
                for (g, w) in pl.ranges.iter_mut().zip(was) {
                    if !on(g.0, false) && on(w.0, false) {
                        g.0 = w.0;
                    }
                    if !on(g.1, true) && on(w.1, true) {
                        g.1 = w.1;
                    }
                }
            }
        }
        // A punch never reaches before bar 1, and a plain recording's take
        // never starts before recording started (a smart boundary may
        // look for a quiet place earlier; the round trip before the start
        // stays in the file as a handle, never a clip of its own).
        let floor = match (r.punch, r.fly) {
            (None, false) => r.cue.unwrap_or(r.start).max(0),
            _ => 0,
        };
        for pl in &mut plans {
            for g in &mut pl.ranges {
                g.0 = g.0.max(floor);
            }
            pl.ranges.retain(|g| g.1 > g.0);
        }
        let mut punched = Vec::new();
        for pl in &plans {
            if let Some(t) = self.project.track(pl.track) {
                punched.extend(crate::punch::punch_ops(
                    t, &tm, &pl.rel, &pl.passes, &pl.ranges, xf_ms,
                ));
            }
        }
        // MIDI on the fly: the span punched in.
        if r.fly && r.punch.is_none() {
            let ins: Vec<i64> = r.punches.iter().filter(|p| p.1).map(|p| p.0).collect();
            let outs: Vec<i64> = r.punches.iter().filter(|p| !p.1).map(|p| p.0).collect();
            if let Some(a) = ins.first() {
                let b = outs.last().copied().filter(|b| b > a);
                if let Some(b) = b {
                    r.punch = Some((tm.sample_to_beat(*a as f64), tm.sample_to_beat(b as f64)));
                }
            }
        }
        if !r.retake && r.started {
            let rq = self.project.click.rec_quantize;
            let over = self.project.click.midi_over;
            // MERGE records loop passes into one take (a loop builds up).
            let take_each = take_each && over != crate::overdub::MERGE;
            let range = midi_range(&tm, &r, md);
            for track in &r.midi_tracks {
                if let Some(mut c) = midi_clip(&tm, &r, md, take_each) {
                    if rq > 0.0 {
                        crate::notetools::record_quantize(&mut c, rq);
                    }
                    let merged = self
                        .project
                        .track(*track)
                        .and_then(|t| crate::overdub::over(t, &c, over, range, &tm));
                    // A punch inside a MIDI clip: a new take on it, comped in.
                    let take = (merged.is_none() && r.punch.is_some() && over == 0)
                        .then(|| {
                            self.project
                                .track(*track)
                                .and_then(|t| midi_punch_take(t, &c))
                        })
                        .flatten();
                    match (merged, take) {
                        (Some(set), _) => ops.extend(set),
                        (None, Some(n)) => punched.push(Op::SetClip { clip: n }),
                        (None, None) => ops.push(Op::AddClip {
                            track: *track,
                            clip: c,
                        }),
                    }
                }
            }
        }
        for f in files {
            let _ = crate::engine::media::Peaks::for_file(&self.dir.join(&f));
            if let Some(l) = &self.mirror.leader {
                l.media(&f);
            }
            self.broadcast(&FromEngine::Media { file: f });
        }
        // A take recorded where a clip of the same kind starts joins it
        // as a new take (Shift+E: takes stacked in one clip).
        let ops: Vec<Op> = ops
            .into_iter()
            .map(|op| match op {
                Op::AddClip { track, clip } => match self
                    .project
                    .track(track)
                    .and_then(|t| t.clips.iter().find(|c| (c.start - clip.start).abs() < 1e-6))
                    .and_then(|old| stack_take(old, &clip))
                {
                    Some(c) => Op::SetClip { clip: c },
                    None => {
                        // Named after the track and the take: "SYNTH T2".
                        let mut clip = clip;
                        if let Some(t) = self.project.track(track) {
                            clip.name = next_take_name(t);
                        }
                        Op::AddClip { track, clip }
                    }
                },
                other => other,
            })
            .collect();
        let mut ops = ops;
        // Punches are their own clips and takes: never stacked again.
        ops.extend(punched);
        if crate::recsafety::mark_takes(&mut ops, &marks) > 0 {
            let words: Vec<String> = clipped
                .iter()
                .map(|(n, k)| format!("{n} {k} time{}", if *k == 1 { "" } else { "s" }))
                .collect();
            self.message(
                &format!(
                    "The input clipped: {} (marked on the take; Alt+K jumps to the marks)",
                    words.join(", ")
                ),
                true,
            );
        }
        match ops.len() {
            0 => {}
            1 => {
                let op = ops.pop().unwrap_or(Op::Batch { ops: Vec::new() });
                self.apply_live(op);
            }
            _ => {
                self.apply_live(Op::Batch { ops });
            }
        }
        // 1.20 recover: the journal's entry ends (the clips are in the
        // project; a save takes it away), or goes with a take thrown away.
        if let Some(id) = r.journal.take() {
            if kept_any {
                let g = journal_geom(&r);
                crate::recjournal::update_later(&self.dir, &id, move |e| {
                    e.geom = g;
                    e.started = true;
                    e.ended = true;
                });
            } else {
                crate::recjournal::forget_later(&self.dir, vec![id]);
            }
        }
        if let Some(e) = second_failed.first() {
            self.message(
                &format!("The second copy stopped (the take itself is fine): {e}"),
                true,
            );
        }
        // 1.20 free time: the guide's take sets the tempo map, if kept.
        if self.project.click.free_time && !r.again {
            self.free_time_offer(&kept);
        }
        // After the clips: the screen swaps the growing clip for the
        // real one without a gap.
        self.broadcast(&FromEngine::RecLive {
            live: crate::ipc::RecLive {
                serial,
                done: true,
                ..Default::default()
            },
        });
    }

    // 1.20 free time
    /// After a FREE TIME take: the clip on the guide track (the one set,
    /// else the first audio track recorded) is offered to TEMPO FROM
    /// PLAYING with a preview, KEEP and DISCARD (the window opens it).
    fn free_time_offer(&mut self, kept: &[(u32, String)]) {
        let guide = match self.project.click.free_guide {
            Some(g) => kept.iter().any(|k| k.0 == g).then_some(g),
            None => kept.first().map(|k| k.0),
        };
        let Some(g) = guide else {
            if !kept.is_empty() || self.project.click.free_guide.is_some() {
                self.message(
                    "FREE TIME: the guide track did not record, so there is no tempo to find",
                    false,
                );
            }
            return;
        };
        let Some(rel) = kept.iter().find(|k| k.0 == g).map(|k| k.1.clone()) else {
            return;
        };
        let clip = self.project.track(g).and_then(|t| {
            t.clips
                .iter()
                .rev()
                .find(|c| match &c.data {
                    ClipData::Audio { takes, .. } => takes.iter().any(|tk| tk.file == rel),
                    _ => false,
                })
                .map(|c| c.id)
        });
        if let Some(clip) = clip {
            self.broadcast(&FromEngine::FreeTimeTake { clip });
        }
    }

    // 1.20 recover
    /// The record journal's entry for the recording that starts now.
    fn journal_begin(&mut self) {
        let Some(r) = self.rec.as_ref() else { return };
        if r.rehearse || r.writers.is_empty() {
            return;
        }
        let d_rt = self.audio.round_trip();
        let d = d_rt + self.host.mix_delay as i64;
        let tracks = r
            .writers
            .iter()
            .map(|(track, _, rel)| crate::recjournal::JTrack {
                track: *track,
                name: self
                    .project
                    .track(*track)
                    .map(|t| t.name.clone())
                    .unwrap_or_default(),
                file: rel.clone(),
                channels: self
                    .project
                    .track(*track)
                    .map(|t| if t.stereo() { 2 } else { 1 })
                    .unwrap_or(1),
                d: if self.reamp_of(*track).is_some() {
                    d_rt
                } else {
                    d
                },
            })
            .collect();
        let id = format!("{}-{}", crate::recjournal::session(), r.serial);
        let e = crate::recjournal::Entry {
            id: id.clone(),
            session: crate::recjournal::session().to_string(),
            when: project::now_secs(),
            rate: self.audio.rate(),
            geom: journal_geom(r),
            take_each: self.project.click.loop_takes,
            started: false,
            ended: false,
            tracks,
        };
        // On the journal's thread: the recording starts at once.
        crate::recjournal::begin_later(&self.dir, e);
        if let Some(r) = self.rec.as_mut() {
            r.journal = Some(id);
        }
    }

    /// Where the recording began and its loop passes, into its entry.
    fn journal_geom(&mut self) {
        let Some(r) = self.rec.as_ref() else { return };
        let Some(id) = r.journal.clone() else { return };
        let (g, started) = (journal_geom(r), r.started);
        crate::recjournal::update_later(&self.dir, &id, move |e| {
            e.geom = g;
            e.started = started;
        });
    }

    /// The second copy of a recording's file `rel` (settings.json
    /// `second_copy`): the folder, the project's folder name, `rel`.
    fn second_copy_path(&self, rel: &str) -> Option<PathBuf> {
        let base = self.settings.second_copy.as_deref()?.trim();
        if base.is_empty() {
            return None;
        }
        let name = self.dir.file_name()?;
        Some(PathBuf::from(base).join(name).join(rel))
    }

    /// A second copy that could not start is said at once (the
    /// recording goes on without it).
    fn second_copy_warn(&mut self) {
        let e = self
            .rec
            .as_ref()
            .and_then(|r| r.writers.iter().find_map(|w| w.1.second_error()));
        if let Some(e) = e {
            if let Some(r) = self.rec.as_mut() {
                r.second_warned = true;
            }
            self.message(
                &format!("No second copy (the take records as always): {e}"),
                true,
            );
        }
    }

    /// The takes the journal has that the open project does not: offered.
    fn recover_check(&mut self) {
        self.recover = crate::recjournal::offers(&self.dir, &self.project);
        let m = FromEngine::Recover {
            offers: self.recover.clone(),
        };
        self.broadcast(&m);
    }

    /// RECOVER: the takes `picks` placed where they were recorded (one
    /// undo step); `forget`: the other offered takes are discarded (their
    /// files stay until CLEAN UP UNUSED AUDIO). Neither: LATER.
    fn recover_takes(&mut self, picks: Vec<(String, String)>, forget: bool) {
        let mut done: Vec<String> = Vec::new();
        if !picks.is_empty() {
            let r = crate::recjournal::recover_ops(&self.dir, &self.project, &picks);
            let n = r.placed;
            if !r.ops.is_empty() {
                for f in picks.iter().map(|p| p.1.clone()) {
                    let _ = crate::engine::media::Peaks::for_file(&self.dir.join(&f));
                    self.broadcast(&FromEngine::Media { file: f });
                }
                self.apply_live(Op::Batch { ops: r.ops });
            }
            let mut text = match n {
                0 => "No take was recovered".to_string(),
                1 => "Recovered 1 take where it was recorded (Ctrl+Z undoes)".to_string(),
                n => format!("Recovered {n} takes where they were recorded (Ctrl+Z undoes)"),
            };
            if let Some(p) = r.problems.first() {
                text.push_str(&format!("; {p}"));
            }
            self.message(&text, !r.problems.is_empty());
            done.extend(picks.iter().map(|p| p.0.clone()));
        }
        if forget {
            done.extend(self.recover.iter().map(|o| o.entry.clone()));
            if picks.is_empty() {
                self.message(
                    "The takes were not recovered (CLEAN UP UNUSED AUDIO removes their files)",
                    false,
                );
            }
        }
        // Entries whose takes are all in the project now, or discarded,
        // go; the rest stay for the next open.
        if forget {
            done.sort();
            done.dedup();
            crate::recjournal::forget_later(&self.dir, done);
        }
        self.recover.clear();
        if !forget {
            // LATER, or some recovered: what is still missing is offered
            // at the next open (entries fully used go then).
            let _ = crate::recjournal::offers(&self.dir, &self.project);
        }
        self.broadcast(&FromEngine::Recover { offers: Vec::new() });
    }

    // ------------------------------------------------------------ live

    fn live(&mut self, cmd: LiveCmd) {
        match cmd {
            LiveCmd::Mode { on } => {
                self.controllers.live = on;
                self.host.send(Cmd::LiveMode(on));
            }
            LiveCmd::Go { index } => self.host.send(Cmd::LiveGo(index as i64)),
            LiveCmd::Next => self.host.send(Cmd::LiveGo(-1)),
            LiveCmd::Prev => self.host.send(Cmd::LiveGo(-2)),
            LiveCmd::Hold => {
                let mut i = self.host.status.live_part.load(Ordering::Relaxed);
                if i < 0 {
                    let beat = self.tempo().sample_to_beat(self.pos().max(0) as f64);
                    i = self
                        .project
                        .parts
                        .iter()
                        .position(|q| beat >= q.start && beat < q.end)
                        .map(|i| i as i64)
                        .unwrap_or(-1);
                }
                if i >= 0 {
                    let mut parts = self.project.parts.clone();
                    if let Some(q) = parts.get_mut(i as usize) {
                        q.hold = !q.hold;
                        self.apply(Op::SetParts { parts }, None);
                    }
                }
            }
            LiveCmd::Record { on } => {
                if on {
                    self.live_record_start();
                } else {
                    self.host.send(Cmd::LiveRecordStop);
                }
            }
        }
        self.notify(Notice::Live(cmd));
    }

    // ------------------------------------------------------------ setlist

    /// The songs as the views show them (names read from the folders).
    fn refresh_songs(&mut self) {
        self.songs = self
            .setlist
            .songs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let project = crate::setlist::song_name(d);
                SongInfo {
                    // A song inside a project: "SONG · PROJECT".
                    name: match self.setlist.pick(i) {
                        Some(song) => format!("{song} · {project}"),
                        None => project,
                    },
                    dir: d.clone(),
                    missing: !d.join("project.json").exists() && !d.join("autosave.json").exists(),
                }
            })
            .collect();
        self.setlist_sent = None;
    }

    fn setlist_info(&self) -> SetlistInfo {
        let at = |d: &Path| self.setlist.index_of(d);
        SetlistInfo {
            songs: self.songs.clone(),
            current: self.setlist_current(),
            ready: self.ready.as_ref().and_then(|p| at(&p.dir)),
            loading: self.preload.as_ref().and_then(|l| at(&l.dir)),
        }
    }

    fn setlist_changed(&mut self) {
        if let Err(e) = self.setlist.save() {
            self.message(&format!("setlist.json: {e}"), true);
        }
        self.refresh_songs();
    }

    fn setlist_cmd(&mut self, client: u64, cmd: SetlistCmd) {
        let edit = matches!(
            cmd,
            SetlistCmd::Add { .. }
                | SetlistCmd::AddSongs { .. }
                | SetlistCmd::Remove { .. }
                | SetlistCmd::Move { .. }
        );
        if edit && self.show {
            return self.message(
                "Show mode: the setlist is locked (Ctrl+Shift+L unlocks)",
                true,
            );
        }
        match cmd {
            SetlistCmd::Get => {
                let m = FromEngine::Setlist {
                    list: self.setlist_info(),
                };
                return self.reply(client, &m);
            }
            SetlistCmd::Add { dir } => {
                if !dir.join("project.json").exists() && !dir.join("autosave.json").exists() {
                    return self.message(&format!("{}: no project there", dir.display()), true);
                }
                self.setlist.add(dir, None);
            }
            SetlistCmd::AddSongs { dir } => {
                let songs: Vec<String> = if dir == self.dir {
                    self.project.songs.iter().map(|s| s.name.clone()).collect()
                } else {
                    match crate::setlist::load_newest(&dir) {
                        Ok(p) => p.songs.iter().map(|s| s.name.clone()).collect(),
                        Err(e) => return self.message(&format!("{}: {e}", dir.display()), true),
                    }
                };
                if songs.is_empty() {
                    return self.message(
                        "That project has no songs (the SONGS row in Record); ADD THIS PROJECT adds it whole",
                        false,
                    );
                }
                for name in songs {
                    self.setlist.add(dir.clone(), Some(name));
                }
            }
            SetlistCmd::Remove { index } => self.setlist.remove(index),
            SetlistCmd::Song { index } => return self.jump_song(index),
            SetlistCmd::Move { from, to } => self.setlist.move_song(from, to),
            SetlistCmd::Go { index } => return self.go_song(index),
            SetlistCmd::Next => return self.setlist_step(1),
            SetlistCmd::Prev => return self.setlist_step(-1),
        }
        self.setlist_changed();
    }

    /// The next (+1) or previous (-1) song; from a project not in the
    /// list, the first.
    fn setlist_step(&mut self, d: i64) {
        let n = self.setlist.songs.len() as i64;
        if n == 0 && !self.project.songs.is_empty() {
            // No setlist: the songs of this project.
            let cur = self.project.song_at(self.beat_now() + 1e-6);
            let to = match cur {
                Some(i) => i as i64 + d,
                None if d > 0 => {
                    let b = self.beat_now();
                    self.project
                        .songs
                        .iter()
                        .position(|s| s.start > b)
                        .map(|i| i as i64)
                        .unwrap_or(self.project.songs.len() as i64)
                }
                None => self.project.songs.len() as i64 - 1,
            };
            if to < 0 || to >= self.project.songs.len() as i64 {
                return self.message(
                    if to < 0 {
                        "The first song of the project"
                    } else {
                        "The last song of the project"
                    },
                    false,
                );
            }
            return self.jump_song(to as usize);
        }
        if n == 0 {
            return self.message("The setlist is empty (S in Live adds songs)", false);
        }
        let to = match self.setlist_current() {
            Some(i) => i as i64 + d,
            None => 0,
        };
        if to < 0 || to >= n {
            return self.message(
                if to < 0 {
                    "The first song of the setlist"
                } else {
                    "The last song of the setlist"
                },
                false,
            );
        }
        self.go_song(to as usize);
    }

    /// Change to song `index`: the outputs fade out (30 ms), then the
    /// project is swapped (`switch_tick`).
    fn go_song(&mut self, index: usize) {
        if index >= self.setlist.songs.len() {
            return;
        }
        // A song of the project that is open: a jump, no load.
        if self.setlist.songs[index] == self.dir && self.switching.is_none() {
            if let Some(name) = self.setlist.pick(index).map(str::to_string) {
                match self.song_index(&name) {
                    Some(i) => return self.jump_song(i),
                    None => {
                        return self.message(&format!("Setlist: no song \"{name}\" here"), true)
                    }
                }
            }
        }
        if self.switching.is_none() {
            let frames = (self.host.rate * 0.03) as u32;
            self.host.send(Cmd::OutGain { gain: 0.0, frames });
            if self.live_rec.is_some() {
                // The take ends with the song and goes on in the next one.
                self.host.send(Cmd::LiveRecordStop);
                self.relive = true;
            }
        }
        self.switching = Some((index, Instant::now()));
    }

    fn setlist_tick(&mut self) {
        // A song jump once the outputs are silent: there, then back up.
        if let Some((i, since)) = self.jumping {
            let silent = self
                .host
                .status
                .out_silent
                .load(std::sync::atomic::Ordering::Relaxed);
            if silent || since.elapsed() > Duration::from_millis(150) {
                self.jumping = None;
                self.jump_now(i);
                let frames = (self.host.rate * 0.01) as u32;
                self.host.send(Cmd::OutGain { gain: 1.0, frames });
            }
        }
        // A song change once the outputs are silent (and a Live take has
        // come back).
        if let Some((index, since)) = self.switching {
            let silent = self
                .host
                .status
                .out_silent
                .load(std::sync::atomic::Ordering::Relaxed);
            let waited = since.elapsed();
            let take_back = self.live_rec.is_none() || waited > Duration::from_secs(2);
            if (silent || waited > Duration::from_millis(300)) && take_back {
                self.switching = None;
                if self.live_rec.is_some() {
                    self.finish_records(true);
                }
                self.switch_song(index);
            }
        }
        // The song being made ready.
        if let Some(l) = self.preload.as_ref() {
            if let Some(r) = l.poll() {
                let l = self.preload.take();
                match r {
                    Ok(p) => self.ready = Some(p),
                    Err(e) => {
                        let d = l.map(|l| l.dir.display().to_string()).unwrap_or_default();
                        self.message(&format!("Setlist: {d}: {e}"), true);
                    }
                }
            }
        }
        // Make the next song ready while Live is on.
        if self.controllers.live && self.preload.is_none() && self.switching.is_none() {
            let want = match self.setlist_current() {
                Some(i) => self.setlist.songs.get(i + 1).cloned(),
                None => self.setlist.songs.first().cloned(),
            };
            let have = self.ready.as_ref().map(|p| p.dir.clone());
            if want.is_some() && want != have && want.as_deref() != Some(self.dir.as_path()) {
                self.ready = None;
                if let Some(dir) = want {
                    let i = self.setlist.index_of(&dir).unwrap_or(0);
                    self.preload = Some(crate::setlist::Loading::start(i, dir, self.host.rate));
                }
            }
        }
        let info = self.setlist_info();
        if self.setlist_sent.as_ref() != Some(&info) {
            self.broadcast(&FromEngine::Setlist { list: info.clone() });
            self.setlist_sent = Some(info);
        }
    }

    /// Open song `index` now: the ready one is handed over as it is,
    /// any other is read here.
    fn switch_song(&mut self, index: usize) {
        let Some(dir) = self.setlist.songs.get(index).cloned() else {
            self.host.send(Cmd::OutGain {
                gain: 1.0,
                frames: 1,
            });
            return;
        };
        let t = Instant::now();
        let rate = self.host.rate;
        let ready = self
            .ready
            .take()
            .filter(|p| p.dir == dir && p.rate == rate && p.fresh());
        let quick = ready.is_some();
        let project = match ready {
            Some(p) => {
                let project = p.project.clone();
                self.host.stage(p);
                Ok(project)
            }
            None => crate::setlist::load_newest(&dir),
        };
        match project {
            Ok(p) => self.set_project(p, dir),
            Err(e) => self.message(&format!("Setlist: {e}"), true),
        }
        // A song inside the project: start where it starts.
        if let Some(name) = self.setlist.pick(index).map(str::to_string) {
            if let Some(i) = self.song_index(&name) {
                let b = self.project.songs[i].start;
                let s = self.tempo().beat_to_sample(b);
                self.locate(s);
            }
        }
        // Back up over 10 ms once the new song's program is in.
        let frames = (rate * 0.01) as u32;
        self.host.send(Cmd::OutGain { gain: 1.0, frames });
        if std::mem::take(&mut self.relive) {
            self.live_record_start();
        }
        let n = self.setlist.songs.len();
        let name = self
            .songs
            .get(index)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        self.message(
            &format!(
                "Song {} of {n}: {name}{}",
                index + 1,
                if quick {
                    format!(" (ready, {} ms)", t.elapsed().as_millis())
                } else {
                    String::new()
                }
            ),
            false,
        );
    }

    // ------------------------------------------------------------ songs

    /// The setlist entry playing now: the open project's entry for the
    /// song under the play position (`Setlist::entry_of`).
    fn setlist_current(&self) -> Option<usize> {
        let song = self
            .project
            .song_at(self.beat_now() + 1e-6)
            .map(|i| self.project.songs[i].name.as_str());
        self.setlist.entry_of(&self.dir, song)
    }

    /// The project's song called `name` (case aside).
    fn song_index(&self, name: &str) -> Option<usize> {
        self.project
            .songs
            .iter()
            .position(|s| s.name.trim().eq_ignore_ascii_case(name.trim()))
    }

    /// Jump to the project's song `i`: the same project goes on playing
    /// from the song's start. While playing the outputs fade out over
    /// 30 ms first and back in over 10 ms there (`setlist_tick`), like a
    /// change of project, so the jump does not click.
    fn jump_song(&mut self, i: usize) {
        if i >= self.project.songs.len() {
            return;
        }
        if self.playing() && self.jumping.is_none() && self.switching.is_none() {
            let frames = (self.host.rate * 0.03) as u32;
            self.host.send(Cmd::OutGain { gain: 0.0, frames });
            self.jumping = Some((i, Instant::now()));
            return;
        }
        if self.jumping.is_none() {
            self.jump_now(i);
        }
    }

    fn jump_now(&mut self, i: usize) {
        let Some(s) = self.project.songs.get(i) else {
            return;
        };
        let (start, name) = (s.start, s.name.clone());
        let n = self.project.songs.len();
        let at = self.tempo().beat_to_sample(start);
        self.locate(at);
        let pos = self.pos();
        self.notify(Notice::Transport(TransportCmd::Locate { beat: start }, pos));
        self.message(&format!("Song {} of {n}: {name}", i + 1), false);
    }

    // ------------------------------------------------------------ moments

    /// A good-moment marker at the play position ("GOOD 3", moss green),
    /// one undo step; while a Live recording runs it is also written to
    /// the take's `markers.txt` (Audacity/REAPER labels: seconds into the
    /// files) because Live jumps between parts.
    fn good_marker(&mut self) {
        let beat = self.beat_now();
        let n = self
            .project
            .markers
            .iter()
            .filter(|m| m.name.starts_with("GOOD "))
            .count()
            + 1;
        let name = format!("GOOD {n}");
        let mut markers = self.project.markers.clone();
        markers.push(Marker {
            id: 0,
            name: name.clone(),
            beat,
            color: Some(GOOD_COLOR),
        });
        self.apply(Op::SetMarkers { markers }, None);
        let (bar, _, _) = self.tempo().bar_of(beat);
        let mut said = format!("{name} at bar {}", bar + 1);
        if let Some(l) = self.live_rec.as_ref() {
            let rate = self.audio.rate().max(1) as f64;
            let secs = l.writers.first().map(|w| w.frames()).unwrap_or(0) as f64 / rate;
            let line = format!("{secs:.3}\t{secs:.3}\t{name}\n");
            let path = l.dir.join("markers.txt");
            let r = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut f| f.write_all(line.as_bytes()));
            match r {
                Ok(()) => said.push_str(&format!(", {} into the Live take", format_secs(secs))),
                Err(e) => self.message(&format!("{}: {e}", path.display()), true),
            }
        }
        self.message(&said, false);
    }

    fn live_record_start(&mut self) {
        if self.live_rec.is_some() || self.audio.out.is_none() {
            return;
        }
        let rate = self.audio.rate();
        let dir = self.dir.join("live").join(project::stamp());
        let mut set = Box::new(RecordSet {
            inputs: Vec::new(),
            outputs: Vec::new(),
            master: None,
            start: 0,
            frames: 0,
            punch: None,
            punch_h: 0,
            fly: false,
            count: true,
            x: Default::default(),
        });
        let mut writers = Vec::new();
        for (i, t) in self.project.tracks.iter().enumerate() {
            let name = format!("{:02}-{}.wav", i + 1, project::folder_name(&t.name));
            match StreamWriter::create(&dir.join(name), 2, rate, 10.0) {
                Ok((w, tap)) => {
                    set.outputs.push((t.id, tap));
                    writers.push(w.without_peaks());
                }
                Err(e) => {
                    self.message(&format!("Live recording: {e}"), true);
                    return;
                }
            }
        }
        match StreamWriter::create(&dir.join("00-MASTER.wav"), 2, rate, 10.0) {
            Ok((w, tap)) => {
                set.master = Some(tap);
                writers.push(w.without_peaks());
            }
            Err(e) => {
                self.message(&format!("Live recording: {e}"), true);
                return;
            }
        }
        // 1.5.1 di: KEEP DI, the dry input of each track through an amp.
        for (i, t) in self.project.tracks.iter().enumerate() {
            if !crate::keepdi::keeps_di(t) {
                continue;
            }
            let chans = if t.stereo() { 2 } else { 1 };
            let name = crate::keepdi::di_name(i, &project::folder_name(&t.name));
            match StreamWriter::create(&dir.join(name), chans, rate, 10.0) {
                Ok((w, tap)) => {
                    set.inputs.push((t.id, tap));
                    writers.push(w.without_peaks());
                }
                Err(e) => {
                    self.message(&format!("Live recording: {e}"), true);
                    return;
                }
            }
        }
        self.live_rec = Some(LiveRec { dir, writers });
        self.host.send(Cmd::LiveRecord(set));
    }

    // ------------------------------------------------------------ MIDI

    fn update_ports(&mut self) {
        let Some(m) = self.midi_in.as_ref() else {
            return;
        };
        let g = m.generation();
        if g == self.port_gen {
            return;
        }
        self.port_gen = g;
        let mut names = vec![String::new(); niruio::midi::MAX_SLOTS];
        let mut roles = Box::new([0u8; 64]);
        self.controllers.nano_service = m
            .ports()
            .iter()
            .any(|p| crate::controllers::is_nirux_nano(&p.key()));
        for p in m.ports() {
            let s = p.slot as usize;
            if s < names.len() {
                let key = p.key();
                roles[s.min(63)] = self.controllers.port_role(&key);
                names[s] = key;
            }
        }
        self.port_names = names;
        self.host.send(Cmd::PortRoles(roles));
        self.send_follow();
    }

    // ------------------------------------------------------------ clock in

    /// The MIDI inputs a clock may come from: hardware and other programs,
    /// never the loopback port or this engine's own.
    fn clock_inputs(&self) -> Vec<(u16, String)> {
        let Some(m) = self.midi_in.as_ref() else {
            return Vec::new();
        };
        m.ports()
            .iter()
            .filter(|p| {
                let k = p.key();
                !k.starts_with("Midi Through") && !k.starts_with("NIRUDAW")
            })
            .map(|p| (p.slot, p.key()))
            .collect()
    }

    /// Tell the audio thread whether and from which ports to follow MIDI
    /// clock (settings.json `clock_in`, `clock_in_port`).
    fn send_follow(&mut self) {
        let on = self.settings.clock_in == "follow";
        let want = self.settings.clock_in_port.to_lowercase();
        let mut ports = 0u64;
        for (slot, key) in self.clock_inputs() {
            if (slot as usize) < 64 && (want.is_empty() || key.to_lowercase().contains(&want)) {
                ports |= 1 << slot;
            }
        }
        let rate = self.audio.rate().max(1) as i64;
        let latency_ns = (self.audio.out_latency().max(0) * 1_000_000_000 / rate) as u64;
        self.host.send(Cmd::Follow {
            on,
            ports,
            latency_ns,
        });
        if !on {
            self.follow_cand = None;
        }
    }

    /// Following: the project takes the leader's tempo (to 0.1 BPM, once
    /// it has held for 300 ms), not as an undo step. A tempo map keeps its
    /// shape: every point is scaled.
    fn clock_in_tick(&mut self) {
        if self.settings.clock_in != "follow" {
            return;
        }
        let st = self.host.status.clone();
        let state = st.follow.load(Ordering::Relaxed);
        let bpm = st.follow_bpm.get() as f64;
        if state < crate::engine::rt::FOLLOW_READY || !(20.0..=400.0).contains(&bpm) {
            self.follow_cand = None;
            return;
        }
        if self.project.time.mode == crate::model::TimeMode::Free {
            return;
        }
        let want = (bpm * 10.0).round() / 10.0;
        let tm = self.tempo();
        let cur = tm.bpm_at(self.beat_now());
        if (want - cur).abs() < 0.05 {
            self.follow_cand = None;
            return;
        }
        match self.follow_cand {
            Some((b, t)) if (b - want).abs() < 0.05 => {
                if t.elapsed() < Duration::from_millis(300) {
                    return;
                }
            }
            _ => {
                self.follow_cand = Some((want, Instant::now()));
                return;
            }
        }
        self.follow_cand = None;
        let k = want / cur.max(1.0);
        let tempo: Vec<crate::model::TempoPoint> = self
            .project
            .time
            .tempo
            .iter()
            .map(|p| crate::model::TempoPoint {
                beat: p.beat,
                bpm: if self.project.time.tempo.len() == 1 {
                    want
                } else {
                    ((p.bpm * k) * 100.0).round() / 100.0
                },
                ramp: p.ramp,
            })
            .collect();
        self.apply(Op::FollowTempo { tempo }, None);
    }

    /// Played keys go to the armed instruments (as in REAPER): say so
    /// once when the selected instrument is not one of them, so a silent
    /// selected track is not a mystery.
    fn keys_elsewhere_hint(&mut self) {
        let p = &self.project;
        let Some(sel) = self
            .selected
            .and_then(|id| p.track(id))
            .filter(|t| t.kind == TrackKind::Instrument && !t.arm)
        else {
            return;
        };
        let Some(armed) = p
            .tracks
            .iter()
            .find(|t| t.arm && t.kind == TrackKind::Instrument)
        else {
            return;
        };
        if self.hinted_keys == Some((sel.id, armed.id)) {
            return;
        }
        self.hinted_keys = Some((sel.id, armed.id));
        let text = format!(
            "The keys play {} (armed). Arm {} to play it.",
            armed.name, sel.name
        );
        self.message(&text, false);
    }

    fn midi_event(&mut self, data: [u8; 3], sample: i64, playing: bool, port: u16, t_ns: u64) {
        if let Some(n) = self.port_counts.get_mut(port as usize) {
            *n += 1;
        }
        if self.step_input && port != u16::MAX {
            match data[0] & 0xf0 {
                0x90 if data[2] > 0 => self.notes_out.push((data[1] & 127, data[2])),
                0x80 | 0x90 => self.notes_out.push((data[1] & 127, 0)),
                _ => {}
            }
        }
        if port != u16::MAX {
            let name = self
                .port_names
                .get(port as usize)
                .cloned()
                .unwrap_or_default();
            let was_learning = self.controllers.learning().is_some();
            if let Some(hit) = self.controllers.handle(&name, data) {
                self.action(hit);
                return;
            }
            if was_learning && self.controllers.learning().is_none() {
                let what = self
                    .controllers
                    .take_learned()
                    .map(|b| {
                        format!(
                            "Learned {}: {}",
                            b.action.name(),
                            crate::controllers::source_label(&b)
                        )
                    })
                    .unwrap_or_else(|| "Learned".into());
                self.message(&what, false);
                let m = self.bindings_msg();
                self.broadcast(&m);
                return;
            }
            if self.controllers.port_role(&name) == 1 {
                return;
            }
            if data[0] & 0xf0 == 0x90 && data[2] > 0 {
                self.keys_elsewhere_hint();
            }
        }
        if playing && data[0] & 0xf0 == 0xb0 {
            self.auto_cc(data[1], data[2], sample);
        }
        let t_ns = if t_ns == 0 { mono_ns() } else { t_ns };
        self.capture.push_back(Played {
            t_ns,
            sample,
            playing,
            data,
        });
        while self
            .capture
            .front()
            .is_some_and(|f| t_ns.saturating_sub(f.t_ns) > CAPTURE_KEEP_NS)
        {
            self.capture.pop_front();
        }
        if let Some(r) = self.rec.as_mut() {
            if r.started && playing && !r.stopping && sample >= r.start - 4800 {
                let pass = r.looped.len();
                r.events.push((sample, data, pass));
            }
        }
    }

    /// A controller action.
    fn action(&mut self, h: Hit) {
        // Eight strips at a time: the bank of eight that holds the
        // selected track (select track 9 and the faders are 9 to 16).
        let bank = self
            .selected
            .and_then(|id| self.project.tracks.iter().position(|t| t.id == id))
            .map(|i| i / 8 * 8)
            .unwrap_or(0);
        let track_at =
            move |p: &Project, i: usize| p.tracks.get(bank + i).map(|t| (t.id, t.clone()));
        if !h.press && !h.action.continuous() {
            return;
        }
        match h.action {
            Action::Play => self.transport(TransportCmd::Play),
            Action::Stop => self.transport(TransportCmd::Stop),
            Action::PlayStop => self.transport(TransportCmd::Toggle),
            // REAPER's E: record, or throw the take away and record again.
            Action::Record => self.record_again(false),
            Action::RecordKeep => self.record_again(true),
            Action::MonitorSelected | Action::MuteSelected | Action::SoloSelected => {
                let Some(t) = self.selected.and_then(|id| self.project.track(id)).cloned() else {
                    self.message("Select a track first", false);
                    return;
                };
                use crate::model::Monitor;
                let field = match h.action {
                    Action::MonitorSelected => TrackField::Monitor(match t.monitor {
                        Monitor::Auto => Monitor::On,
                        Monitor::On => Monitor::Off,
                        Monitor::Off => Monitor::Auto,
                    }),
                    Action::MuteSelected => TrackField::Mute(!t.mute),
                    _ => TrackField::Solo(!t.solo),
                };
                self.apply(Op::SetTrack { id: t.id, field }, None);
            }
            Action::PrevTake | Action::NextTake => {
                let tm = self.tempo();
                let beat = tm.sample_to_beat(self.pos().max(0) as f64);
                let clip = self
                    .selected
                    .and_then(|id| self.project.track(id))
                    .and_then(|t| {
                        t.clips
                            .iter()
                            .find(|c| c.start <= beat && crate::model::clip_end(c, &tm) > beat)
                    })
                    .filter(|c| c.takes() > 1)
                    .map(|c| (**c).clone());
                if let Some(mut c) = clip {
                    let n = c.takes();
                    c.take = if matches!(h.action, Action::NextTake) {
                        (c.take + 1) % n
                    } else {
                        (c.take + n - 1) % n
                    };
                    let what = format!("Take {} of {n}", c.take + 1);
                    self.apply(Op::SetClip { clip: c }, None);
                    self.message(&what, false);
                }
            }
            Action::GoPart(i) => self.live(LiveCmd::Go { index: i }),
            Action::Key(id) => self.broadcast(&FromEngine::Key { id }),
            Action::RecMode => {
                let m = crate::recmode::mode(&self.project).cycled(false);
                if let Some(op) = crate::recmode::set_mode_op(&self.project, m) {
                    self.apply(op, None);
                }
                self.message(&format!("REC MODE {}", m.name()), false);
            }
            Action::Rehearse => self.rehearse(),
            Action::PunchIn | Action::PunchOut => {
                let tm = self.tempo();
                let beat = tm.sample_to_beat(self.pos().max(0) as f64);
                let inn = matches!(h.action, Action::PunchIn);
                if let Some(op) = crate::recmode::punch_edge_op(&self.project, beat, inn, &tm) {
                    self.apply(op, None);
                    let what = if inn { "Punch in" } else { "Punch out" };
                    self.message(&format!("{what} set: REC MODE PUNCH RANGE"), false);
                }
            }
            Action::PunchClear => {
                if let Some(op) = crate::recmode::clear_range_op(&self.project) {
                    self.apply(op, None);
                    self.message("Punch range removed", false);
                }
            }
            Action::Rewind => self.transport(TransportCmd::Nudge { by: -1.0 }),
            Action::Forward => self.transport(TransportCmd::Nudge { by: 1.0 }),
            Action::Loop => {
                let mut range = self.project.looping;
                range.on = !range.on;
                self.apply(Op::SetLoop { range }, None);
            }
            Action::Click => {
                let mut click = self.project.click.clone();
                click.on = !click.on;
                self.apply(Op::SetClick { click }, None);
            }
            Action::CountIn => {
                let mut click = self.project.click.clone();
                click.count_in = (click.count_in + 1) % 3;
                self.apply(Op::SetClick { click }, None);
            }
            Action::Panic => self.host.send(Cmd::Panic),
            Action::PrevPart => self.live(LiveCmd::Prev),
            Action::NextPart => self.live(LiveCmd::Next),
            Action::Hold => self.live(LiveCmd::Hold),
            Action::LiveRecord => {
                let on = self.live_rec.is_none();
                self.live(LiveCmd::Record { on });
            }
            Action::Undo => self.undo(false),
            Action::GoodMarker => self.good_marker(),
            Action::NextSong => self.setlist_step(1),
            Action::PrevSong => self.setlist_step(-1),
            // In Live the marker pedal drops good moments while rehearsing.
            Action::Marker if self.controllers.live => self.good_marker(),
            Action::Marker => {
                let beat = self.tempo().sample_to_beat(self.pos().max(0) as f64);
                let mut markers = self.project.markers.clone();
                let n = markers.len() + 1;
                markers.push(Marker {
                    color: None,
                    id: 0,
                    // Id 0: the Op gives it one.
                    name: format!("M{n}"),
                    beat,
                });
                self.apply(Op::SetMarkers { markers }, None);
            }
            Action::PrevTrack | Action::NextTrack => {
                let ids: Vec<u32> = self.project.tracks.iter().map(|t| t.id).collect();
                if ids.is_empty() {
                    return;
                }
                let cur = self
                    .selected
                    .and_then(|s| ids.iter().position(|i| *i == s))
                    .unwrap_or(0) as i64;
                let d = if matches!(h.action, Action::NextTrack) {
                    1
                } else {
                    -1
                };
                let i = (cur + d).clamp(0, ids.len() as i64 - 1) as usize;
                self.selected = Some(ids[i]);
                self.send_input_track();
            }
            Action::ArmSelected => {
                let id = self
                    .selected
                    .filter(|id| self.project.track(*id).is_some())
                    .or_else(|| self.input_track());
                if let Some(t) = id.and_then(|id| self.project.track(id)) {
                    let (id, arm) = (t.id, !t.arm);
                    self.apply_grouped(
                        Op::SetTrack {
                            id,
                            field: TrackField::Arm(arm),
                        },
                        None,
                    );
                    let name = self
                        .project
                        .track(id)
                        .map(|t| t.name.clone())
                        .unwrap_or_default();
                    let what = if arm { "armed" } else { "not armed" };
                    self.message(&format!("{name} {what}"), false);
                }
            }
            Action::TrackVolume(i) => {
                if let Some((id, _)) = track_at(&self.project, i) {
                    self.apply(
                        Op::SetTrack {
                            id,
                            field: TrackField::Volume(fader_db(h.value)),
                        },
                        None,
                    );
                }
            }
            Action::TrackPan(i) => {
                if let Some((id, _)) = track_at(&self.project, i) {
                    self.apply(
                        Op::SetTrack {
                            id,
                            field: TrackField::Pan(knob_pan(h.value)),
                        },
                        None,
                    );
                }
            }
            Action::TrackMute(i) | Action::TrackSolo(i) | Action::TrackArm(i) => {
                if let Some((id, t)) = track_at(&self.project, i) {
                    let field = match h.action {
                        Action::TrackMute(_) => TrackField::Mute(!t.mute),
                        Action::TrackSolo(_) => TrackField::Solo(!t.solo),
                        _ => TrackField::Arm(!t.arm),
                    };
                    self.apply_grouped(Op::SetTrack { id, field }, None);
                }
            }
            Action::MasterVolume => {
                self.trims.0 = db_to_gain(fader_db(h.value));
                self.send_trims();
            }
            Action::ClickVolume => {
                self.trims.1 = db_to_gain(fader_db(h.value));
                self.send_trims();
            }
            Action::Param { slot, param } => {
                if let Some(s) = self.host.slots.get(&slot) {
                    if let Some(i) = s.entry.param(&param) {
                        s.shared.set_normalized(i, h.value);
                    }
                }
            }
        }
    }

    /// "Always capture": a clip of the last phrase played into the input
    /// track (everything since the last 4 s of silence), where it was
    /// played when the transport ran, else at the play position.
    fn capture_midi(&mut self) {
        let Some(track) = self.input_track() else {
            self.message("No instrument track to capture into", true);
            return;
        };
        let ev: Vec<Played> = self.capture.iter().copied().collect();
        if ev.is_empty() {
            self.message("Nothing played yet", false);
            return;
        }
        let mut first = ev.len() - 1;
        while first > 0 && ev[first].t_ns.saturating_sub(ev[first - 1].t_ns) < PHRASE_GAP_NS {
            first -= 1;
        }
        let phrase = &ev[first..];
        let tm = self.tempo();
        let md = self.audio.out_latency();
        let placed = phrase.iter().all(|e| e.playing);
        let beats: Vec<(f64, [u8; 3])> = if placed {
            phrase
                .iter()
                .map(|e| (tm.sample_to_beat((e.sample - md).max(0) as f64), e.data))
                .collect()
        } else {
            let at = tm.sample_to_beat(self.pos().max(0) as f64);
            let bpm = tm.bpm_at(at);
            let t0 = phrase[0].t_ns;
            phrase
                .iter()
                .map(|e| (at + (e.t_ns - t0) as f64 / 1e9 * bpm / 60.0, e.data))
                .collect()
        };
        let start = if tm.free {
            beats[0].0.floor()
        } else {
            let b = beats[0].0;
            let (bar, _, _) = tm.bar_of(b);
            let bs = tm.bar_start(bar);
            if placed {
                bs
            } else {
                b
            }
        };
        let last = beats.iter().map(|b| b.0).fold(start, f64::max);
        let len = if tm.free {
            (last - start + 1.0).ceil()
        } else {
            let end = tm.next_bar_line(last + 1e-6);
            (end - start).max(1.0)
        };
        let rel: Vec<(f64, [u8; 3])> = beats.iter().map(|(b, d)| (b - start, *d)).collect();
        let take = midi_take(&rel, len);
        if take.notes.is_empty() {
            self.message("No notes in the last phrase", false);
            return;
        }
        let clip = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: "capture".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len,
                takes: vec![take],
            },
        };
        if self.apply_live(Op::AddClip { track, clip }) {
            self.message("Captured the last phrase", false);
        }
    }

    // ------------------------------------------------------------ part morphing

    /// Part `part`'s snapshot: every track's fader, pan and sends, and the
    /// continuous parameters of its plugins (automatable, not settings
    /// that belong to the project) as they are now.
    fn part_snap(&mut self, part: u32) {
        self.flush_states();
        let Some(name) = self
            .project
            .parts
            .iter()
            .find(|p| p.id == part)
            .map(|p| p.name.clone())
        else {
            return self.message("No such part", true);
        };
        let mut snap = Snapshot::default();
        for t in self.project.tracks.iter() {
            snap.tracks.push(SnapTrack {
                id: t.id,
                volume_db: t.volume_db,
                pan: t.pan,
                sends: t.sends.iter().map(|s| s.level_db).collect(),
            });
            for s in t.instrument.iter().chain(t.fx.iter()) {
                let Some(info) = self.host.slots.get(&s.id) else {
                    continue;
                };
                for (i, pi) in info.entry.params.iter().enumerate() {
                    if matches!(pi.kind, niruaudio::param::Kind::Float { .. })
                        && pi.automatable
                        && !pi.keep
                    {
                        snap.params
                            .push((s.id, pi.key.to_string(), info.shared.get(i)));
                    }
                }
            }
        }
        let morph_bars = self.project.scene(part).map(|s| s.morph_bars).unwrap_or(0);
        let n = snap.params.len();
        if self.apply(
            Op::SetPartScene {
                scene: PartScene {
                    part,
                    morph_bars,
                    snap: Some(snap),
                },
            },
            None,
        ) {
            self.message(
                &format!("{name}: the mixer and {n} plugin values kept for this part"),
                false,
            );
        }
    }

    // ------------------------------------------------------------ retro capture

    /// The inputs the armed and monitored audio tracks use, and which of
    /// them each such track takes.
    #[allow(clippy::type_complexity)]
    fn retro_wanted(&self) -> (Vec<(usize, usize, bool)>, Vec<(u32, usize)>) {
        let mut key: Vec<(usize, usize, bool)> = Vec::new();
        let mut tracks = Vec::new();
        for t in self
            .project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
        {
            let on = match t.monitor {
                Monitor::On => true,
                Monitor::Off => t.arm,
                Monitor::Auto => t.arm,
            };
            if !on {
                continue;
            }
            let a = t.input.audio.first().copied().unwrap_or(0) as usize;
            let stereo = t.stereo();
            let b = if stereo {
                t.input.audio.get(1).copied().unwrap_or(a as u16) as usize
            } else {
                a
            };
            let k = (a, b, stereo);
            let i = match key.iter().position(|x| *x == k) {
                Some(i) => i,
                None => {
                    key.push(k);
                    key.len() - 1
                }
            };
            tracks.push((t.id, i));
        }
        (key, tracks)
    }

    /// Frames each retro ring holds: settings.json `retro_secs`, less when
    /// many inputs would pass the memory budget (two sets of rings live at
    /// once while a capture is written).
    fn retro_frames(&self, key: &[(usize, usize, bool)]) -> usize {
        let rate = self.audio.rate().max(1) as usize;
        let chans: usize = key.iter().map(|k| if k.2 { 2 } else { 1 }).sum();
        let want = self.settings.retro_secs as usize * rate;
        let budget = RETRO_BUDGET / 4 / chans.max(1);
        want.min(budget)
    }

    /// Keep the retro rings in step with the armed and monitored inputs,
    /// collect rings that came back (a capture writes them), and add the
    /// captured clips when their files are written.
    fn retro_tick(&mut self) {
        for r in std::mem::take(&mut self.host.retro_back) {
            match self.retro_capture.take() {
                Some(req) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.retro_rx = Some(rx);
                    let _ = std::thread::Builder::new()
                        .name("nirudaw-retro".into())
                        .spawn(move || {
                            let _ = tx.send(write_retro(&r, &req));
                        });
                }
                None => drop(r),
            }
        }
        if let Some(rx) = &self.retro_rx {
            match rx.try_recv() {
                Ok(done) => {
                    self.retro_rx = None;
                    self.retro_done(done);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.retro_rx = None,
                Err(_) => {}
            }
        }
        if self.audio.out.is_none() {
            return;
        }
        let (key, _) = self.retro_wanted();
        if key == self.retro_key && self.settings.retro_secs == self.retro_secs {
            return;
        }
        self.retro_key = key.clone();
        self.retro_secs = self.settings.retro_secs;
        let set = (!key.is_empty() && self.retro_secs > 0)
            .then(|| crate::engine::rt::Retro::new(self.retro_frames(&key), &key));
        self.host.send(Cmd::Retro(set));
    }

    /// Alt+R: the last seconds of the armed and monitored inputs become
    /// audio clips on their tracks, where they were played (or at the
    /// play position, when the transport stood still).
    fn capture_audio(&mut self) {
        if self.retro_capture.is_some() || self.retro_rx.is_some() {
            self.message("Still writing the last capture", false);
            return;
        }
        let (key, tracks) = self.retro_wanted();
        if key.is_empty() || self.settings.retro_secs == 0 {
            self.message(
                if self.settings.retro_secs == 0 {
                    "Retro capture is off (Settings, AUDIO)"
                } else {
                    "Nothing to capture: arm or monitor an audio track first"
                },
                false,
            );
            return;
        }
        if key != self.retro_key || self.audio.out.is_none() {
            self.message("The inputs just changed: nothing kept yet", false);
            return;
        }
        let names = tracks
            .iter()
            .map(|(id, k)| {
                let name = self
                    .project
                    .track(*id)
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                (*id, *k, name)
            })
            .collect();
        self.retro_capture = Some(RetroReq {
            tracks: names,
            tm: self.tempo(),
            d: self.audio.round_trip(),
            playhead: self.pos().max(0),
            dir: self.dir.clone(),
            rate: self.audio.rate(),
            stamp: project::stamp(),
        });
        // Fresh rings go in; the full ones come back to be written.
        let fresh = crate::engine::rt::Retro::new(self.retro_frames(&key), &key);
        self.host.send(Cmd::Retro(Some(fresh)));
    }

    fn retro_done(&mut self, done: RetroDone) {
        let list = match done {
            Ok(l) => l,
            Err(e) => return self.message(&e, true),
        };
        if list.is_empty() {
            let secs = self.settings.retro_secs;
            return self.message(
                &format!("Nothing played into the armed inputs in the last {secs} s"),
                false,
            );
        }
        let mut ops = Vec::new();
        let mut longest = 0.0f64;
        for (track, clip, rel) in list {
            if let ClipData::Audio { frames, .. } = &clip.data {
                longest = longest.max(*frames as f64 / self.audio.rate().max(1) as f64);
            }
            let mut clip = clip;
            if let Some(t) = self.project.track(track) {
                clip.name = next_take_name(t);
            }
            if let Some(l) = &self.mirror.leader {
                l.media(&rel);
            }
            self.broadcast(&FromEngine::Media { file: rel });
            ops.push(Op::AddClip { track, clip });
        }
        let n = ops.len();
        let op = if n == 1 {
            ops.pop().unwrap()
        } else {
            Op::Batch { ops }
        };
        if self.apply_live(op) {
            self.message(
                &format!(
                    "Captured {} of audio on {n} track{}",
                    crate::tempo::format_secs(longest),
                    if n == 1 { "" } else { "s" }
                ),
                false,
            );
        }
    }

    // ------------------------------------------------------------ clock out

    fn start_clock(&mut self) {
        self.clock = None;
        let off = std::env::var("NIRUDAW_CLOCK").as_deref() == Ok("off");
        let Some(mode) = niruio::clockout::ClockMode::parse(&self.settings.clock) else {
            return;
        };
        if off || mode == niruio::clockout::ClockMode::Off {
            return;
        }
        let shared = niruio::sync::Shared::new();
        let bpm = self.tempo().bpm_at(0.0);
        let cfg = niruio::sync::Config::new("NIRUDAW", bpm);
        let sync = match niruio::sync::Sync::start(&cfg, shared.clone()) {
            Ok(s) => s,
            Err(e) => {
                self.message(&format!("MIDI clock: {e}"), true);
                return;
            }
        };
        match niruio::clockout::ClockOut::open_to(
            "NIRUDAW clock",
            shared,
            mode,
            &self.settings.clock_port,
        ) {
            Ok(out) => {
                self.clock = Some(Clock {
                    sync,
                    out,
                    bpm: 0.0,
                });
                self.clock_update();
            }
            Err(e) => self.message(&format!("MIDI clock: {e}"), true),
        }
    }

    /// Put the play position and tempo on the clock's timeline.
    fn clock_update(&mut self) {
        let Some(c) = self.clock.as_ref() else { return };
        let tm = self.tempo();
        let rate = self.host.rate.max(1.0) as f64;
        let lat = self.audio.out_latency();
        c.out.set_lead_ns((lat as f64 / rate * 1e9) as i64);
        let beat = tm.sample_to_beat(self.pos().max(0) as f64);
        let playing = self.host.status.playing.load(Ordering::Relaxed);
        let now = niruio::sync::now_ns();
        let bpm = tm.bpm_at(beat);
        c.sync.set_timeline(niruio::sync::Timeline {
            tempo: niruio::sync::clamp_tempo(bpm),
            anchor_ns: now + 20_000_000,
            anchor_beat: beat,
            playing,
        });
        if let Some(c) = self.clock.as_mut() {
            c.bpm = bpm;
        }
    }

    /// MIDI clock out follows the tempo map while playing: a tempo change
    /// (a step, or a ramp as it glides) goes on the clock's timeline.
    fn clock_map_tick(&mut self) {
        let Some(c) = self.clock.as_ref() else { return };
        if !self.playing() {
            return;
        }
        let bpm = self.tempo().bpm_at(self.beat_now());
        if (bpm - c.bpm).abs() > 0.05 {
            self.clock_update();
        }
    }

    // ------------------------------------------------------------ mirror

    fn mirror_cmd(&mut self, cmd: MirrorCmd) {
        match cmd {
            MirrorCmd::Lead { on: true } => {
                self.mirror.follower = None;
                if self.mirror.leader.is_some() {
                    return;
                }
                let port = mirror_port();
                match Leader::start(&mirror_name(), port) {
                    Ok(l) => {
                        l.project(&self.project, &self.dir, self.version);
                        self.mirror.leader = Some(l);
                        self.mirror.sent = None;
                        self.mirror.diff.forget(None);
                        self.message(&format!("Mirror: leading on port {port}"), false);
                    }
                    Err(e) => self.message(&format!("Mirror: cannot lead: {e}"), true),
                }
            }
            MirrorCmd::Lead { on: false } => {
                if self.mirror.leader.take().is_some() {
                    self.message("Mirror: not leading any more", false);
                }
            }
            MirrorCmd::Follow { addr: Some(a) } => {
                self.mirror.leader = None;
                self.mirror.start_at = None;
                self.mirror.follower =
                    Some(Follower::connect(&a, &mirror_name(), &project::music_dir()));
                self.message(&format!("Mirror: following {a}"), false);
            }
            MirrorCmd::Follow { addr: None } => {
                if self.mirror.follower.take().is_some() {
                    self.message("Mirror: not following any more", false);
                }
            }
            MirrorCmd::TakeOver => match &self.mirror.follower {
                Some(f) => {
                    f.take_over();
                    self.mirror.start_at = None;
                    self.message("Mirror: this engine is on its own now", false);
                }
                None => self.message("Mirror: not following anything", true),
            },
            MirrorCmd::Discover => {
                let (tx, rx) = mpsc::channel();
                self.workers.push(rx);
                let _ = std::thread::Builder::new()
                    .name("nirudaw-discover".into())
                    .spawn(move || {
                        let list = mirror::discover(Duration::from_millis(1500))
                            .into_iter()
                            .map(|p| MirrorPeer {
                                name: p.name,
                                host: p.host,
                                addr: p.addr.to_string(),
                                version: p.version,
                            })
                            .collect();
                        let _ = tx.send(FromEngine::Peers { list });
                    });
            }
        }
    }

    /// Every control tick: the leader sends, the follower applies.
    fn mirror_tick(&mut self) {
        if self.mirror.leader.is_some() {
            self.lead_tick();
        }
        if self.mirror.follower.is_some() {
            self.follow_tick();
        }
    }

    fn lead_tick(&mut self) {
        let Some(l) = self.mirror.leader.as_ref() else {
            return;
        };
        let st = &self.host.status;
        let rate = self.audio.rate();
        let playing = st.playing.load(Ordering::Relaxed);
        let (pos, ns) = st.clock();
        // The transport: on a change (play, stop, a jump) at once, else
        // every 250 ms while playing.
        let now = Instant::now();
        let send = match self.mirror.sent {
            None => true,
            Some((p0, n0, was, at)) => {
                let expect = if was {
                    p0 + ((ns - n0) as f64 * rate as f64 / 1e9).round() as i64
                } else {
                    p0
                };
                was != playing
                    || (pos - expect).abs() > (rate / 100) as i64
                    || (playing && now.duration_since(at) >= Duration::from_millis(250))
            }
        };
        if send {
            l.send(&Msg::Transport {
                playing,
                sample: pos,
                leader_ns: ns,
                rate,
            });
            self.mirror.sent = Some((pos, ns, playing, now));
        }
        let live = (
            st.live_part.load(Ordering::Relaxed),
            st.live_next.load(Ordering::Relaxed),
            st.live_at.load(Ordering::Relaxed),
        );
        if live != self.mirror.live {
            self.mirror.live = live;
            let tm = self.tempo();
            l.send(&Msg::Live {
                part: live.0,
                next: live.1,
                change_at: (live.2 >= 0).then(|| tm.sample_to_beat(live.2 as f64)),
            });
        }
        if now.duration_since(self.mirror.params_at) >= Duration::from_millis(50) {
            self.mirror.params_at = now;
            for (id, s) in self.host.slots.iter() {
                if let Some(m) = self.mirror.diff.changed(*id, &s.shared.snapshot()) {
                    l.send(&m);
                }
            }
        }
    }

    fn follow_tick(&mut self) {
        let Some(f) = self.mirror.follower.as_ref() else {
            return;
        };
        let msgs = f.poll();
        let clock = f.clock();
        let dir = f.dir();
        let rate = self.audio.rate();
        // A start planned for a moment ahead.
        if let Some((sample, at)) = self.mirror.start_at {
            if mirror::now_ns() >= at {
                self.mirror.start_at = None;
                self.locate(sample as f64);
                self.play();
            }
        }
        for m in msgs {
            match m {
                Msg::Project { project, .. } => {
                    if let Some(d) = dir.clone() {
                        self.set_project(*project, d);
                    }
                }
                Msg::Op { op, .. } => {
                    self.link_skip = true;
                    self.apply(op, None);
                    self.link_skip = false;
                }
                Msg::Transport {
                    playing,
                    sample,
                    leader_ns,
                    rate: lr,
                } => {
                    // The leader's samples in this engine's rate.
                    let sample = if lr == rate || lr == 0 {
                        sample
                    } else {
                        (sample as f64 * rate as f64 / lr as f64).round() as i64
                    };
                    let own = self.playing();
                    match (clock, playing, own) {
                        (_, false, true) => {
                            self.mirror.start_at = None;
                            self.stop();
                            self.locate(sample as f64);
                        }
                        (_, false, false) => {
                            self.mirror.start_at = None;
                            if self.pos() != sample {
                                self.locate(sample as f64);
                            }
                        }
                        (None, true, false) => {
                            self.locate(sample as f64);
                            self.play();
                        }
                        (Some(c), true, false) => {
                            if self.mirror.start_at.is_none() {
                                let plan = mirror::start_plan(
                                    sample,
                                    leader_ns,
                                    mirror::now_ns(),
                                    c.offset_ns,
                                    rate,
                                );
                                if plan.at_ns <= mirror::now_ns() + 5_000_000 {
                                    self.locate(plan.sample as f64);
                                    self.play();
                                } else {
                                    self.mirror.start_at = Some((plan.sample, plan.at_ns));
                                }
                            }
                        }
                        (Some(c), true, true) => {
                            let (own_pos, own_ns) = self.host.status.clock();
                            let n = mirror::nudge_frames(
                                sample,
                                leader_ns,
                                own_pos,
                                own_ns,
                                c.offset_ns,
                                rate,
                            );
                            if n != 0 {
                                self.host.send(Cmd::Nudge(n));
                            }
                        }
                        (None, true, true) => {}
                    }
                }
                Msg::Live { part, next, .. } => {
                    let st = &self.host.status;
                    let (own_part, own_next) = (
                        st.live_part.load(Ordering::Relaxed),
                        st.live_next.load(Ordering::Relaxed),
                    );
                    if next >= 0 && next != own_next {
                        self.host.send(Cmd::LiveGo(next));
                    } else if next < 0 && part >= 0 && part != own_part {
                        self.host.send(Cmd::LiveGo(part));
                    }
                }
                Msg::Params { slot, values } => {
                    if let Some(s) = self.host.slots.get(&slot) {
                        for (i, v) in values {
                            s.shared.set(i as usize, v);
                        }
                    }
                }
                Msg::SlotState { slot, state } => {
                    if let Some(s) = self.host.slots.get(&slot) {
                        s.entry.load(&s.shared, &state);
                    }
                }
                Msg::Have { file, .. } => {
                    self.host.media.remove(&file);
                    self.need_sync = true;
                    self.broadcast(&FromEngine::Media { file });
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ status

    fn status(&mut self) -> Status {
        let s = self.host.status.clone();
        let tm = self.tempo();
        let pos = s.pos.load(Ordering::Relaxed);
        let rate = self.audio.rate();
        let live_at = s.live_at.load(Ordering::Relaxed);
        let mut meters = Vec::with_capacity(self.project.tracks.len());
        for (i, t) in self.project.tracks.iter().enumerate() {
            if let Some(p) = s.peaks.get(i) {
                let strip =
                    t.fx.iter()
                        .find(|s| s.plugin == "nirustrip" && !s.bypass)
                        .and_then(|s| self.host.slots.get(&s.id));
                let gr = strip
                    .map(|i| i.shared.meters.reduction.get())
                    .filter(|g| g.is_finite())
                    .unwrap_or(0.0);
                let harm = strip
                    .and_then(|i| i.shared.scope.get(nirustrip::engine::scope::HARM))
                    .map(|h| h.get())
                    .filter(|h| h.is_finite())
                    .unwrap_or(-120.0);
                meters.push(TrackMeter {
                    id: t.id,
                    l: floor(p[0].take()),
                    r: p[1].take().max(0.0),
                    input: floor(p[2].take()),
                    gr,
                    harm,
                });
                if let Some(m) = meters.last_mut() {
                    m.r = floor(m.r);
                }
            }
        }
        if self.hops.len() != self.hops_seen {
            self.hops_seen = self.hops.len();
            self.lufs_i = integrated(&self.hops);
        }
        let (cpu, raw_xruns, buffer) = match &self.audio.out {
            Some(o) => (s.load.get(), o.xruns(), o.buffer_frames()),
            None => (0.0, 0, 0),
        };
        let load_peak = s.load_peak.take();
        self.perf_window(&s);
        self.fx_window(&s);
        let bluetooth = self.audio.profile.as_ref().is_some_and(|p| p.bluetooth);
        if self.perf.xruns_seen(raw_xruns) {
            self.perf.xrun_cause = self.xrun_cause(load_peak, buffer, bluetooth);
            // 1.11.0 proj
            self.perf.xrun_kind = Some(proj_engine::xrun_kind(load_peak, buffer, bluetooth));
        }
        let xruns = raw_xruns.saturating_sub(self.perf.base);
        Status {
            reference: self.reference.as_ref().map(|r| crate::ipc::RefStatus {
                name: r.name.clone(),
                on: r.on,
                lufs: (r.lufs * 10.0).round() / 10.0,
                gain_db: (r.gain_db * 10.0).round() / 10.0,
                matched: r.mix.is_some(),
            }),
            beat: tm.sample_to_beat(pos as f64),
            sample: pos,
            playing: s.playing.load(Ordering::Relaxed),
            recording: s.recording.load(Ordering::Relaxed),
            counting_in: s.counting_in.load(Ordering::Relaxed),
            part: s.live_part.load(Ordering::Relaxed),
            next_part: s.live_next.load(Ordering::Relaxed),
            change_at: (live_at >= 0).then(|| tm.sample_to_beat(live_at as f64)),
            live: false,
            live_recording: s.live_recording.load(Ordering::Relaxed),
            auto_write: self.auto.on(),
            auto_mode: self.auto.mode,
            cpu: (cpu * 100.0).round() / 100.0,
            xruns,
            meters,
            master: [
                floor(s.master_peak[0].take()),
                floor(s.master_peak[1].take()),
            ],
            true_peak: floor(s.true_peak.take()),
            lufs_m: (s.momentary.get() * 10.0).round() / 10.0,
            lufs_s: (s.short.get() * 10.0).round() / 10.0,
            lufs_i: self.lufs_i,
            reduction: s.reduction.get(),
            midi_in: s.midi_in.load(Ordering::Relaxed),
            device: if self.audio.line_buf > 0 && buffer > 0 && buffer != self.audio.line_buf {
                self.audio.line.replacen(
                    &format!(" kHz {}", self.audio.line_buf),
                    &format!(" kHz {buffer}"),
                    1,
                )
            } else {
                self.audio.line.clone()
            },
            rate,
            buffer,
            buffer_line: self.buffer_line(buffer, rate),
            buffer_note: self.buf.note.clone(),
            play_buffer: self.play_buffer(),
            rec_buffer: self.rec_buffer(),
            bluetooth: self.audio.profile.as_ref().is_some_and(|p| p.bluetooth),
            mirror: self.mirror.status(),
            learning: self
                .controllers
                .learning()
                .map(|a| a.name())
                .unwrap_or_default(),
            rec_seconds: self
                .rec
                .as_ref()
                .filter(|r| r.started)
                .and_then(|r| r.writers.first().map(|w| w.1.frames()))
                .map(|f| f as f32 / rate.max(1) as f32)
                .unwrap_or(0.0),
            cpu_peak: (load_peak.min(9.99) * 100.0).round() / 100.0,
            show: self.show,
            groups_off: self.groups_off,
            clock_in: match s.follow.load(Ordering::Relaxed) {
                crate::engine::rt::FOLLOW_NONE => "NO CLOCK".into(),
                crate::engine::rt::FOLLOW_READY => {
                    format!("CLOCK {:.1}", s.follow_bpm.get())
                }
                crate::engine::rt::FOLLOW_RUNNING => {
                    format!("FOLLOWING {:.1}", s.follow_bpm.get())
                }
                _ => String::new(),
            },
            dsp_workers: s.dsp_workers.load(Ordering::Relaxed),
            tracks_load: (s.track_work.get() * 1000.0).round() / 1000.0,
            engine_cpu: self.perf.engine_cpu,
            heavy: self.perf.heavy.clone(),
            heavy_fx: self.perf.heavy_fx.clone(),
            fx_load: self.perf.fx_load.clone(),
            ahead_on: self.perf.ahead_on,
            ahead_ids: self.perf.ahead_ids.clone(),
            dsp_ready: self.dsp_workers as u32,
            audio_prio: Some(s.audio_prio.load(Ordering::Relaxed)).filter(|p| *p >= 0),
            worker_prio: s.worker_prio.load(Ordering::Relaxed),
            cpu_p99: self.perf.cb_p99,
            cpu_wake: match self.cpu_wake.state {
                crate::cpuwake::Wake::Held(us) => us as i32,
                crate::cpuwake::Wake::Denied => -1,
                crate::cpuwake::Wake::Off => 0,
            },
            xrun_at: self.perf.xrun_at,
            xrun_cause: self.perf.xrun_cause.clone(),
            // 1.11.0 proj
            rate_off: self.rate_gap(), // 1.17 rate
            raise_buffer: self
                .perf
                .xrun_kind
                .filter(|_| xruns > 0)
                .and_then(|k| proj_engine::buffer_advice(k, buffer))
                .unwrap_or(0),
            low_latency: self.host.low_latency,
            ll_bypassed: self.host.ll_bypassed.clone(),
            rec_free_secs: self.rec_free_secs(),
            rec_clips: self
                .rec
                .as_ref()
                .map(|r| {
                    r.writers
                        .iter()
                        .map(|(id, w, _)| (*id, w.clip_count() as u32))
                        .filter(|x| x.1 > 0)
                        .collect()
                })
                .unwrap_or_default(),
            tuner: self.tuners.as_ref().map(|t| t.reads()).unwrap_or_default(),
            rehearsing: s.rehearsing.load(Ordering::Relaxed),
            monitor: self.monitor,
            correlation: Some(s.correlation.get())
                .filter(|c| *c <= 1.0)
                .map(|c| (c * 100.0).round() / 100.0),
            // 1.6.1 mod
            mod_learn: self.mod_learn,
            mods: if self.project.mods.is_empty() {
                Vec::new()
            } else {
                let n = s.mod_count.load(Ordering::Relaxed) as usize;
                (0..n.min(s.mod_id.len()))
                    .map(|j| {
                        let v = s.mod_now[j].get();
                        // A tenth of a percent is enough for the screen
                        // (fewer status messages for the same picture).
                        (
                            s.mod_id[j].load(Ordering::Relaxed),
                            (v * 500.0).round() / 500.0,
                        )
                    })
                    .collect()
            },
            reviewing: self.review_stop.is_some(),
        }
    }

    // ------------------------------------------------------- record safety

    /// The recording time left on the project's disk for the armed audio
    /// tracks (None: none armed, or the disk not known yet).
    fn rec_free_secs(&self) -> Option<f32> {
        let bps = crate::recsafety::armed_bytes_per_sec(&self.project, self.audio.rate());
        let mut free = self.disk.1?;
        // A test disk shrinks by what this recording wrote.
        if std::env::var_os("NIRUDAW_TEST_FREE_BYTES").is_some() {
            if let Some(r) = &self.rec {
                let written: u64 = r
                    .writers
                    .iter()
                    .map(|(id, w, _)| {
                        let ch = self
                            .project
                            .track(*id)
                            .map(|t| if t.stereo() { 2 } else { 1 })
                            .unwrap_or(1);
                        w.frames() * 4 * ch
                    })
                    .sum();
                free = free.saturating_sub(written);
            }
        }
        crate::recsafety::free_secs(free, bps).map(f32::floor)
    }

    /// Look at the disk (every second while recording, every 3 s while an
    /// audio track is armed, never otherwise); warn when the time runs
    /// low and stop a recording (and the transport) cleanly before the
    /// disk is full, or when a file could not be written.
    fn disk_tick(&mut self) {
        let armed = self
            .project
            .tracks
            .iter()
            .any(|t| t.arm && t.kind == TrackKind::Audio);
        if !armed && self.rec.is_none() {
            self.disk = (None, None);
            return;
        }
        let every = if self.rec.is_some() { 1 } else { 3 };
        if self
            .disk
            .0
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(every))
        {
            self.disk = (
                Some(Instant::now()),
                crate::recsafety::free_bytes(&self.dir),
            );
        }
        let Some(r) = self.rec.as_ref() else {
            self.disk_warned = false;
            return;
        };
        if r.stopping || !r.started {
            return;
        }
        if let Some(e) = r.writers.iter().find_map(|(_, w, _)| w.error()) {
            self.message(
                &format!("Recording stopped: {e}. The take is kept up to there."),
                true,
            );
            self.stop();
            return;
        }
        let Some(left) = self.rec_free_secs() else {
            return;
        };
        if left < crate::recsafety::DISK_STOP_SECS {
            self.message(
                "Recording stopped: the disk is nearly full. The take is kept; free some space to record more.",
                true,
            );
            self.stop();
        } else if left < crate::recsafety::DISK_WARN_SECS && !self.disk_warned {
            self.disk_warned = true;
            self.message(
                &format!(
                    "The disk has {} of recording left",
                    crate::recsafety::format_free(left).to_lowercase()
                ),
                true,
            );
        }
    }

    // 1.5.1 di
    /// SOUNDCHECK `tracks` (none: the armed audio tracks; a track with no
    /// input is left out). A check that runs is started again; asked with
    /// no track to check, it stops.
    fn soundcheck_start(&mut self, tracks: Option<Vec<u32>>) {
        let Some(tracks) = tracks else {
            if self.soundcheck.take().is_some() {
                self.host.send(Cmd::Soundcheck(None));
                self.broadcast(&FromEngine::Soundcheck {
                    state: crate::soundcheck::State::default(),
                });
            }
            return;
        };
        let pick: Vec<(u32, Vec<u16>)> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio && t.frozen.is_none())
            .filter(|t| t.arm || tracks.contains(&t.id))
            .map(|t| (t.id, crate::keepdi::inputs(t)))
            .collect();
        if pick.is_empty() {
            self.message(
                "SOUNDCHECK: arm an audio track (or pick SOUNDCHECK in its menu)",
                true,
            );
            return;
        }
        if self.audio.out.is_none() {
            self.message("SOUNDCHECK: no audio device", true);
            return;
        }
        let secs = std::env::var("NIRUDAW_SOUNDCHECK_SECS")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(crate::soundcheck::CHECK_SECS);
        let c = crate::soundcheck::Check::new(pick, self.host.rate, secs);
        self.host.send(Cmd::Soundcheck(Some(c.tap.clone())));
        self.broadcast(&FromEngine::Soundcheck {
            state: c.state(true),
        });
        self.soundcheck = Some(c);
        self.message(
            &format!("SOUNDCHECK: play as loud as you will in the song for {secs:.0} seconds"),
            false,
        );
    }

    /// The running SOUNDCHECK: read the rings, tell the panel, finish.
    fn soundcheck_tick(&mut self) {
        let Some(c) = self.soundcheck.as_mut() else {
            return;
        };
        c.tick();
        if c.done() {
            let state = c.state(false);
            self.soundcheck = None;
            self.host.send(Cmd::Soundcheck(None));
            let words: Vec<String> = state
                .rows
                .iter()
                .map(|r| {
                    let name = self
                        .project
                        .track(r.track)
                        .map(|t| t.name.clone())
                        .unwrap_or_default();
                    format!("{name}: {}", r.words)
                })
                .collect();
            let warn = state.rows.iter().any(|r| {
                matches!(
                    r.verdict,
                    crate::soundcheck::Verdict::Clipped | crate::soundcheck::Verdict::NoSignal
                )
            });
            self.broadcast(&FromEngine::Soundcheck { state });
            self.message(&format!("SOUNDCHECK {}", words.join("; ")), warn);
        } else if c.due() {
            let state = c.state(true);
            self.broadcast(&FromEngine::Soundcheck { state });
        }
    }

    /// The header tuners: on while the transport stands still and audio
    /// tracks with an input are armed, off otherwise.
    fn tuner_tick(&mut self) {
        let want: Vec<(u32, usize)> = if self.playing() || self.rec.is_some() {
            Vec::new()
        } else {
            self.project
                .tracks
                .iter()
                .filter(|t| t.arm && t.kind == TrackKind::Audio && t.frozen.is_none())
                .filter_map(|t| t.input.audio.first().map(|&c| (t.id, c as usize)))
                .take(crate::engine::tuner::MAX_TUNERS)
                .collect()
        };
        let have = self.tuners.as_ref().map(|t| t.tap.inputs.clone());
        if have.as_deref().unwrap_or(&[]) != want.as_slice() {
            if want.is_empty() {
                self.tuners = None;
                self.host.send(Cmd::Tuner(None));
            } else {
                let tap = std::sync::Arc::new(crate::engine::tuner::TunerTap::new(want));
                self.host.send(Cmd::Tuner(Some(tap.clone())));
                self.tuners = Some(crate::engine::tuner::Tuners::new(tap, self.host.rate));
            }
        }
        if let Some(t) = self.tuners.as_mut() {
            t.tick();
        }
    }

    /// Low-latency recording on or off (the program is made again now,
    /// so the message can say what was bypassed).
    fn set_low_latency(&mut self, on: bool) {
        self.host.low_latency = on;
        self.host.sync(&self.project, &self.dir);
        self.need_sync = false;
        let names: Vec<String> = self
            .host
            .ll_bypassed
            .iter()
            .filter_map(|(t, s)| {
                let t = self.project.track(*t)?;
                let slot = t.fx.iter().find(|x| x.id == *s)?;
                let p = crate::plugins::find(&slot.plugin)
                    .map(|e| e.name.to_string())
                    .unwrap_or_else(|| slot.plugin.to_uppercase());
                Some(format!("{p} on {}", t.name))
            })
            .collect();
        let text = match (on, names.is_empty()) {
            (false, _) => "Low latency off: every plugin plays again".to_string(),
            (true, true) => "Low latency ON: nothing to bypass on the armed tracks now".to_string(),
            (true, false) => format!("Low latency ON, bypassed: {}", names.join(", ")),
        };
        self.message(&text, false);
        self.last_status_at = Instant::now() - Duration::from_secs(1);
    }

    // 1.19 cpu
    /// Four times a second while plugins are timed (the Mix view or the
    /// CPU popover shows): every plugin's share of the block time, its
    /// latency, the five heaviest, and the tracks rendered ahead.
    fn fx_window(&mut self, s: &crate::engine::rt::Status) {
        if !self.perf.detail {
            return;
        }
        let el = self.perf.fx_at.elapsed();
        if el < Duration::from_millis(240) {
            return;
        }
        self.perf.fx_at = Instant::now();
        let ns = el.as_nanos().max(1) as f64;
        let mut load: Vec<(u32, f32, u32)> = Vec::with_capacity(self.host.slots.len());
        for (id, info) in &self.host.slots {
            let Some(a) = s.slot_ns.get(info.idx) else {
                continue;
            };
            let now = (a.swap(0, Ordering::Relaxed) as f64 / ns * 100.0) as f32;
            // Smoothed a little, so a bar does not flicker.
            let old = self.perf.fx.get(id).copied().unwrap_or(now);
            let v = old + 0.5 * (now - old);
            self.perf.fx.insert(*id, v);
            load.push((*id, (v * 10.0).round() / 10.0, info.latency));
        }
        self.perf
            .fx
            .retain(|id, _| self.host.slots.contains_key(id));
        load.sort_by_key(|x| x.0);
        let mut f: Vec<(u32, f32)> = load
            .iter()
            .filter(|x| x.1 >= 0.05)
            .map(|x| (x.0, x.1))
            .collect();
        f.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        f.truncate(crate::ipc::HEAVY_FX);
        self.perf.heavy_fx = f;
        self.perf.fx_load = load;
        // 1.18 antic: which tracks render ahead now.
        self.perf.ahead_on = self.settings.ahead().is_some();
        self.perf.ahead_ids = if self.perf.ahead_on {
            let bits: Vec<u64> = s
                .ahead_bits
                .iter()
                .map(|b| b.load(Ordering::Relaxed))
                .collect();
            let mut v: Vec<u32> = self
                .host
                .tracks
                .iter()
                .filter(|(_, &r)| bits.get(r / 64).is_some_and(|w| w >> (r % 64) & 1 == 1))
                .map(|(id, _)| *id)
                .collect();
            v.sort_unstable();
            v
        } else {
            Vec::new()
        };
    }

    /// Every second: the engine's process CPU and the heaviest tracks.
    fn perf_window(&mut self, s: &crate::engine::rt::Status) {
        let el = self.perf.at.elapsed();
        if el < Duration::from_millis(900) {
            return;
        }
        self.perf.at = Instant::now();
        let ns = el.as_nanos().max(1) as f64;
        let cpu = process_cpu_ns();
        self.perf.engine_cpu =
            ((cpu.saturating_sub(self.perf.cpu_ns) as f64 / ns * 1000.0).round() / 10.0) as f32;
        self.perf.cpu_ns = cpu;
        let mut v: Vec<(u32, f32)> = Vec::new();
        for (i, t) in self.project.tracks.iter().enumerate() {
            let Some(a) = s.track_ns.get(i) else {
                break;
            };
            let pct = (a.swap(0, Ordering::Relaxed) as f64 / ns * 100.0) as f32;
            if pct >= 0.05 {
                v.push((t.id, (pct * 10.0).round() / 10.0));
            }
        }
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(3);
        self.perf.heavy = v;
        // 1.6.5 ui: the heaviest plugins: 1.19 cpu `fx_window`.
        // 1.15 perf: the slowest blocks of the last second (p99), and
        // the threads' classes, logged once per device.
        let h = s.cb.since(&self.perf.cb_seen);
        self.perf.cb_seen = s.cb.snapshot();
        self.perf.cb_p99 =
            (crate::engine::rt::cb_quantile(&h, 0.99) * 1000.0).round() as f32 / 1000.0;
        // The CPUs wake in time while sound runs: playing, recording, or
        // an armed or monitored track listening to its input.
        let listening = self
            .project
            .tracks
            .iter()
            .any(|t| t.arm || t.monitor == crate::model::Monitor::On);
        let want = (self.audio.out.is_some() && (self.moving() || listening))
            .then(|| self.settings.cpu_wake_limit())
            .flatten();
        let was = self.cpu_wake.state;
        self.cpu_wake.set(want);
        if self.cpu_wake.state != was {
            match self.cpu_wake.state {
                crate::cpuwake::Wake::Held(us) => {
                    eprintln!("nirudaw engine: CPUs kept within {us} us of waking while sound runs")
                }
                crate::cpuwake::Wake::Denied => eprintln!(
                    "nirudaw engine: /dev/cpu_dma_latency is not writable: the CPUs may wake late at small buffers (nirux audio check)"
                ),
                crate::cpuwake::Wake::Off => {}
            }
        }
        let ap = s.audio_prio.load(Ordering::Relaxed);
        if ap >= 0 && !self.perf.prio_logged {
            self.perf.prio_logged = true;
            eprintln!(
                "nirudaw engine: {}",
                prio_words(ap, s.worker_prio.load(Ordering::Relaxed), self.dsp_workers)
            );
        }
        // 1.16.2 quit fix: the audio thread had to nap for a worker.
        let stalls = s.dsp_stalls.load(Ordering::Relaxed);
        if stalls < self.perf.stalls_seen {
            // A new device (a new counter).
            self.perf.stalls_seen = stalls;
        } else if stalls > self.perf.stalls_seen {
            self.perf.stalls_seen = stalls;
            eprintln!(
                "nirudaw engine: a DSP worker was held up while the audio thread waited ({stalls} so far){}",
                if s.audio_prio.load(Ordering::Relaxed) > 0 {
                    format!(
                        "; one thread does the tracks for {} s",
                        crate::engine::rt::STALL_COOL_SECS
                    )
                } else {
                    String::new()
                }
            );
        }
    }

    /// Why the last xrun likely happened, in words.
    fn xrun_cause(&self, peak: f32, buffer: u32, bluetooth: bool) -> String {
        let heavy = self
            .perf
            .heavy
            .first()
            .and_then(|&(id, pct)| self.project.track(id).map(|t| (t.name.clone(), pct)));
        xrun_words(peak, buffer, bluetooth, heavy)
    }

    fn bindings_msg(&self) -> FromEngine {
        FromEngine::Bindings {
            list: self
                .controllers
                .bindings()
                .iter()
                .map(|b| (b.action.name(), crate::controllers::source_label(b)))
                .collect(),
            pads_live: self.settings.pads_live,
            artist: self.settings.artist.clone(),
            retro_secs: self.settings.retro_secs,
            second_copy: self.settings.second_copy.clone(),
        }
    }

    fn moving(&self) -> bool {
        self.playing() || self.rec.is_some() || self.audio.measuring.is_some()
    }

    fn send_status(&mut self, force_to: Option<u64>) {
        let now = Instant::now();
        let gap = if self.moving() {
            33
        } else if self.tuners.is_some() || self.soundcheck.is_some() {
            50
        } else {
            190
        };
        if force_to.is_none()
            && now.duration_since(self.last_status_at) < Duration::from_millis(gap)
        {
            return;
        }
        self.last_status_at = now;
        let mut st = self.status();
        st.live = self.last_status.live;
        if let Some(c) = force_to {
            self.reply(c, &FromEngine::Status { status: st.clone() });
            self.last_status = st;
            return;
        }
        let quiet = |s: &Status| {
            let mut s = s.clone();
            s.cpu = 0.0;
            s.engine_cpu = 0.0;
            s.heavy.clear();
            s
        };
        // CPU wobble alone is sent at most every two seconds (twice a
        // second while the CPU popover shows).
        let cpu_due = if self.perf.detail {
            (st.cpu != self.last_status.cpu
                || st.engine_cpu != self.last_status.engine_cpu
                || st.heavy != self.last_status.heavy)
                && now.duration_since(self.last_cpu_at) > Duration::from_millis(500)
        } else {
            (st.cpu - self.last_status.cpu).abs() > 0.02
                && now.duration_since(self.last_cpu_at) > Duration::from_secs(2)
        };
        if quiet(&st) != quiet(&self.last_status) || cpu_due {
            self.last_cpu_at = now;
            self.broadcast(&FromEngine::Status { status: st.clone() });
            self.last_status = st;
        }
        self.send_rec_live();
    }

    /// What the recording added since the last time (the growing clips).
    fn send_rec_live(&mut self) {
        let d = self.audio.round_trip();
        let md = self.audio.out_latency();
        let Some(r) = self.rec.as_mut() else {
            return;
        };
        if !r.started {
            return;
        }
        r.sent_peaks.resize(r.writers.len(), 0);
        let mut live = crate::ipc::RecLive {
            serial: r.serial,
            midi_tracks: r.midi_tracks.clone(),
            pass: r.looped.len(),
            loop_start: r.loop_range.map(|l| l.0),
            pass_frame: r.looped.last().copied().unwrap_or(0),
            clip_from: Some(r.cue.unwrap_or(r.start)),
            ..Default::default()
        };
        for (i, (track, w, _)) in r.writers.iter().enumerate() {
            let from = r.sent_peaks[i];
            let peaks = w.peaks_from(from);
            r.sent_peaks[i] = from + peaks.len();
            if peaks.is_empty() && from > 0 {
                continue;
            }
            live.audio.push(crate::ipc::LiveAudio {
                track: *track,
                start: r.start - d,
                step: w.peak_step,
                from,
                peaks,
            });
        }
        live.events = r.events[r.sent_events.min(r.events.len())..]
            .iter()
            .map(|e| (e.0 - md, e.1, e.2))
            .collect();
        r.sent_events = r.events.len();
        if live.audio.is_empty() && live.events.is_empty() && r.sent_events > 0 {
            // Nothing new: a loop pass change still goes out.
            if r.looped.len() == r.sent_pass {
                return;
            }
        }
        r.sent_pass = r.looped.len();
        self.broadcast(&FromEngine::RecLive { live });
    }

    // ------------------------------------------------------------ requests

    fn handle(&mut self, client: u64, msg: ToEngine) {
        if self.show {
            if let Some(what) = show_blocks(&msg) {
                self.message(
                    &format!("Show mode: {what} is locked (Ctrl+Shift+L unlocks)"),
                    true,
                );
                // The window's copy stays as the engine's.
                if matches!(msg, ToEngine::Op { .. }) {
                    let m = self.project_msg();
                    self.reply(client, &m);
                }
                return;
            }
        }
        if self.loopback_blocks(&msg) {
            self.message("The loopback test has the device: wait for it", true);
            return;
        }
        match msg {
            ToEngine::Hello { .. } => {
                if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                    c.hello = true;
                }
                if self.main_ui.is_none() {
                    self.main_ui = Some(client);
                }
                let m = self.project_msg();
                self.reply(client, &m);
                let m = self.device_list_msg(self.audio.device.iter().cloned().collect());
                self.reply(client, &m);
                let m = self.bindings_msg();
                self.reply(client, &m);
                let m = FromEngine::Setlist {
                    list: self.setlist_info(),
                };
                self.reply(client, &m);
                // 1.6.1 outs
                let info = self.outputs_info();
                self.reply(client, &FromEngine::Outputs { info });
                // 1.6.5 io
                let m = self.io_msg();
                self.reply(client, &m);
                // 1.20 recover
                if !self.recover.is_empty() {
                    let m = FromEngine::Recover {
                        offers: self.recover.clone(),
                    };
                    self.reply(client, &m);
                }
                self.send_status(Some(client));
            }
            ToEngine::Setlist { cmd } => self.setlist_cmd(client, cmd),
            ToEngine::ShowMode { on } => {
                self.show = on;
                self.message(
                    if on {
                        "Show mode ON: deleting, new tracks, other projects and undo are locked"
                    } else {
                        "Show mode off"
                    },
                    false,
                );
                self.last_status_at = Instant::now() - Duration::from_secs(1);
            }
            ToEngine::LowLatency { on } => self.set_low_latency(on),
            ToEngine::GoodMarker => self.good_marker(),
            ToEngine::Forget { action } => {
                if let Some(a) = Action::parse(&action) {
                    let n = self.controllers.forget(&a);
                    self.message(&format!("Forgot {n} control(s) for {}", a.name()), false);
                }
                let m = self.bindings_msg();
                self.broadcast(&m);
            }
            ToEngine::SetPadsLive { on } => {
                self.settings.pads_live = on;
                self.controllers.pads_live = on;
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                let m = self.bindings_msg();
                self.broadcast(&m);
            }
            ToEngine::Op { mut op } => {
                // A copy of a track takes its plugins' sound as it is now
                // (also what was turned in their windows since the last
                // undo step), inside the Op so every copy of the project
                // (the UI, mirrors) makes the same track.
                let whole = matches!(&op, Op::DuplicateTrack { .. });
                let copy_of = match &op {
                    Op::DuplicateTrack { id, .. } => Some(*id),
                    Op::TakesToTracks { clip, .. } => self.project.find_clip(*clip).map(|x| x.0.id),
                    _ => None,
                };
                if let (
                    Some(id),
                    Op::DuplicateTrack { states, .. } | Op::TakesToTracks { states, .. },
                ) = (copy_of, &mut op)
                {
                    self.flush_states();
                    // 1.6.2 folders: a folder's copy takes its tracks'
                    // sound too.
                    let mut ids = vec![id];
                    if whole {
                        ids.extend(self.project.descendants(id));
                    }
                    *states = ids
                        .iter()
                        .filter_map(|i| self.project.track(*i))
                        .flat_map(|t| {
                            t.slots()
                                .filter(|s| !s.state.is_empty())
                                .map(|s| (s.id, s.state.clone()))
                                .collect::<Vec<_>>()
                        })
                        .collect();
                }
                // 1.6.1 route: a key chosen turns the plugin's own Key
                // Source to it (and back to its own input with no key).
                let key = match &op {
                    Op::SetKey { slot, from } => Some((*slot, from.is_some())),
                    _ => None,
                };
                self.apply_grouped(op, Some(client));
                if let Some((slot, on)) = key {
                    let has = self
                        .host
                        .slots
                        .get(&slot)
                        .is_some_and(|i| i.entry.param("key_source").is_some());
                    let now = self.project.key_of(slot).is_some();
                    if has && now == on {
                        let v = if on { 1.0 } else { 0.0 };
                        self.set_param(slot, "key_source", v, crate::ipc::ParamGesture::Single);
                    }
                }
            }
            ToEngine::Group { track, cmd } => {
                for op in crate::groups::group_ops(&self.project, track, cmd) {
                    self.apply(op, Some(client));
                }
            }
            ToEngine::GroupEdit { on } => {
                self.groups_off = !on;
                self.message(
                    if on {
                        "Group editing on: edits on a grouped track touch the whole group"
                    } else {
                        "Group editing off: edits touch one track (Ctrl+Alt+G turns it on)"
                    },
                    false,
                );
                self.last_status_at = Instant::now() - Duration::from_secs(1);
            }
            ToEngine::Undo => self.undo(false),
            ToEngine::Redo => self.undo(true),
            ToEngine::Transport { cmd } => self.transport(cmd),
            ToEngine::Live { cmd } => {
                if let LiveCmd::Mode { on } = cmd {
                    // The FCB1010's show map, the MPK pads and the next
                    // song made ready follow the Live view.
                    self.controllers.live = on;
                    self.last_status.live = !on;
                    self.host.send(Cmd::LiveMode(on));
                    self.last_status_at = Instant::now() - Duration::from_secs(1);
                    let mut st = self.status();
                    st.live = on;
                    self.broadcast(&FromEngine::Status { status: st.clone() });
                    self.last_status = st;
                    self.notify(Notice::Live(cmd));
                } else {
                    self.live(cmd);
                }
            }
            ToEngine::Select { track } => {
                self.selected = track;
                self.send_input_track();
            }
            ToEngine::ClipSelection { clips } => self.sel_clips = clips,
            ToEngine::Panic => self.host.send(Cmd::Panic),
            ToEngine::OpenEditor { slot, toggle } => {
                if toggle && self.editors.get(&slot).is_some_and(|e| !e.closed()) {
                    self.close_editor(slot);
                } else {
                    self.open_editor(slot);
                }
            }
            ToEngine::UiWindow { xid, setup } => {
                self.ui_xid = (xid != 0).then_some(xid);
                self.ui_setup = setup;
            }
            ToEngine::Preset { slot, name } => self.set_preset(slot, &name),
            ToEngine::SetParam {
                slot,
                param,
                value,
                gesture,
            } => self.set_param(slot, &param, value, gesture),
            ToEngine::StripParam {
                track,
                param,
                value,
                gesture,
            } => {
                let slot = match self.strip_frozen(track) {
                    true => None,
                    false => self.strip_slot(track),
                };
                if let Some(slot) = slot {
                    // A dynamics or EQ control turns its section in.
                    if gesture != crate::ipc::ParamGesture::End {
                        if let Some(sw) = crate::strip::auto_in(&param) {
                            self.section_in(slot, sw);
                        }
                        // Drive on the desk takes an older strip to the
                        // pushed curve (in the same undo step).
                        if param == "drive" {
                            self.strip_curve_up(slot);
                        }
                    }
                    self.set_param(slot, &param, value, gesture);
                }
            }
            ToEngine::StripValues { track, values } => {
                let slot = match self.strip_frozen(track) {
                    true => None,
                    false => self.strip_slot(track),
                };
                if let Some(slot) = slot {
                    // A paste, reset or channel preset is a new start.
                    self.strip_curve_up(slot);
                    for (k, v) in &values {
                        if !crate::strip::keeps(k) {
                            self.set_param(slot, k, *v, crate::ipc::ParamGesture::Single);
                        }
                    }
                }
            }
            ToEngine::HeatCompare { on } => self.host.send(Cmd::HeatCompare(on)),
            ToEngine::ResetXruns => {
                let raw = self.audio.out.as_ref().map(|o| o.xruns()).unwrap_or(0);
                self.perf.reset(raw);
                self.last_status_at = Instant::now() - Duration::from_secs(1);
            }
            ToEngine::PerfDetail { on } => {
                // 1.19 cpu: the audio thread times its plugins only now.
                self.perf.detail = on;
                self.host.status.fx_time.store(on, Ordering::Relaxed);
                if !on {
                    self.perf.fx.clear();
                    self.perf.fx_load.clear();
                    self.perf.heavy_fx.clear();
                    self.perf.ahead_ids.clear();
                }
                self.perf.fx_at = Instant::now();
                for a in self.host.status.slot_ns.iter() {
                    a.store(0, Ordering::Relaxed);
                }
            }
            ToEngine::ClickPreview { sound, accent } => {
                self.host.send(Cmd::ClickPreview(sound, accent))
            }
            // 1.16 feel
            ToEngine::FeelAb { b } => {
                if self.host.feel_b != b {
                    self.host.feel_b = b;
                    self.host.sync(&self.project, &self.dir);
                }
                self.message(
                    if b {
                        "FEEL B: as written"
                    } else {
                        "FEEL A: with feel"
                    },
                    false,
                );
            }
            ToEngine::Audition { path } => {
                self.preview_opts = crate::engine::rt::PreviewOpts::default();
                self.host.send(Cmd::PreviewOpts(self.preview_opts));
                self.audition(path)
            }
            // 1.19 browse
            ToEngine::AuditionWith {
                path,
                gain,
                track,
                bpm,
            } => self.audition_with(path, gain, track, bpm),
            ToEngine::PreviewLevel { gain } => {
                self.preview_opts.gain = gain.clamp(0.0, 2.0);
                self.host.send(Cmd::PreviewOpts(self.preview_opts));
            }
            ToEngine::SampleTrack { path, index } => self.sample_track(&path, index),
            ToEngine::MakeKit { tracks } => self.make_kit(&tracks),
            ToEngine::KitFromFolder { path, index } => self.kit_from_folder(&path, index),
            ToEngine::KitToTracks { track, split, map } => {
                self.kit_to_tracks(track, split, map.as_deref())
            }
            ToEngine::KitOutputs { track, all } => self.kit_outputs(track, all),
            ToEngine::Bake { tracks, fx } => self.bake(tracks, fx),
            ToEngine::Unbake { tracks } => self.unbake(&tracks),
            // 1.17 drums
            ToEngine::BakeDrums { fx } => {
                let all = crate::drumkit::bake::drum_targets(&self.project);
                if all.is_empty() {
                    self.message(
                        "Bake all drums: no drum track to bake (kit outputs and piece tracks bake; KIT OUTPUTS first)",
                        true,
                    );
                } else {
                    self.bake(all, fx);
                }
            }
            ToEngine::UnbakeAll => {
                let all = crate::drumkit::bake::all_baked(&self.project);
                if all.is_empty() {
                    self.message("Unbake all: nothing is baked", true);
                } else {
                    self.unbake(&all);
                }
            }
            ToEngine::FitToKit { track, from } => self.fit_to_kit(track, &from),
            // 1.17 mix
            ToEngine::StoreMix { slot, name, note } => self.store_mix(slot, name, note),
            ToEngine::RecallMix { slot } => {
                match crate::mixversions::recall_op(&self.project, slot) {
                    Ok(op) => {
                        let title = crate::mixversions::of(&self.project)
                            .version(slot)
                            .map(|v| v.title())
                            .unwrap_or_default();
                        if self.apply(op, None) {
                            self.message(
                                &format!(
                                    "MIX {}: {title} (Ctrl+Z goes back)",
                                    crate::mixversions::letter(slot)
                                ),
                                false,
                            );
                        }
                    }
                    Err(e) => self.message(&e, true),
                }
            }
            ToEngine::Note {
                key,
                vel,
                ms,
                track,
            } => {
                let key = key & 127;
                self.host
                    .send(midi_cmd(track, [0x90, key, vel.clamp(1, 127)]));
                let ms = ms.clamp(20, 4000) as u64;
                let now = Instant::now();
                self.note_offs
                    .push((now + Duration::from_millis(ms), key, now, track));
            }
            ToEngine::NoteRelease { key, min_ms } => {
                let now = Instant::now();
                for (off, k, started, _) in self.note_offs.iter_mut() {
                    if *k == key & 127 {
                        let at = (*started + Duration::from_millis(min_ms as u64)).max(now);
                        *off = (*off).min(at);
                    }
                }
            }
            ToEngine::StepInput { on } => {
                self.step_input = on;
                self.notes_out.clear();
            }
            ToEngine::Render { track, freeze } => self.render_track(track, freeze),
            ToEngine::RenderInPlace { track, fx, clips } => self.render_in_place(track, fx, clips),
            ToEngine::Normalize { clips } => self.normalize_clips(&clips),
            // 1.19 export
            ToEngine::NormalizeLoud { clips, lufs } => self.normalize_loud(&clips, lufs),
            ToEngine::AnalyseLoudness { what } => self.analyse_loudness(what),
            ToEngine::ExportQueue { only } => self.export_queue(only),
            ToEngine::MediaUnused { files } => {
                let report = self.media_report(&files);
                if report.is_empty() && !report.saved.is_empty() {
                    self.message(
                        &format!(
                            "The takes are gone; their files stay: your versions (Ctrl+S) keep {}",
                            crate::taketools::size_text(crate::taketools::bytes(&report.saved))
                        ),
                        false,
                    );
                } else if report.is_empty() {
                    self.message("The takes are gone; their files are still used", false);
                } else {
                    self.reply(client, &FromEngine::MediaUnused { report });
                }
            }
            ToEngine::DeleteMedia {
                files,
                undo,
                versions,
            } => {
                self.delete_media(&files, undo, versions);
                self.send_disk(None);
            }
            // 1.5.0 left
            ToEngine::Disk => self.send_disk(Some(client)),
            ToEngine::Collect => self.collect_media(),
            ToEngine::Archive => self.archive_project(),
            ToEngine::RangeFx { clip, f0, f1, fx } => self.range_fx(clip, f0, f1, fx, None),
            ToEngine::RangeFxs { sels, fx } => self.range_fxs(&sels, fx),
            ToEngine::PasteSection { from, section, to } => self.paste_section(&from, *section, to),
            ToEngine::ClipFx { clip, fx } => self.clip_fx(clip, fx),
            ToEngine::AlignTakes { what, items } => self.align_takes(what, items),
            // 1.10.0 quant
            ToEngine::Warp {
                what,
                clips,
                guide,
                marks,
                span,
                how,
                xf,
                replace,
            } => self.warp_takes(warp_engine::WarpJob {
                what,
                clips,
                guide,
                marks,
                span,
                how,
                xf,
                replace,
            }),
            // 1.6.2 snap
            ToEngine::Glue { ids, range } => self.glue(ids, range),
            ToEngine::Extend { clip, b0, b1 } => self.extend_clip(clip, b0, b1),
            // 1.5.1 vocal
            ToEngine::VocalFx { clip, f0, f1, fx } => self.vocal_fx(clip, f0, f1, *fx),
            // 1.13.0 trigger
            ToEngine::Trigger { job } => self.trigger(*job),
            ToEngine::MakeInstrument { clip, from, to } => self.make_instrument(clip, from, to),
            // 1.19 own instrument
            ToEngine::PackTrack { dir, name } => {
                if !self.pack_track(&dir, &name) {
                    self.message("NIRUSAMPLE is not there: no track made", true);
                }
            }
            ToEngine::VaryPreset { slot, amount, seed } => self.vary_preset(slot, amount, seed),
            ToEngine::Reference { path } => self.load_reference(path),
            ToEngine::RefListen { on } => self.ref_listen(on),
            ToEngine::Unfreeze { track } => self.unfreeze(track),
            ToEngine::Test { on } => {
                self.tester.on.store(on, Ordering::Relaxed);
                if !on {
                    self.test_tone(None, -18.0);
                }
                self.test_sent = Instant::now() - Duration::from_secs(1);
            }
            ToEngine::TestTone { out, level_db } => self.test_tone(out, level_db),
            ToEngine::CaptureMidi => self.capture_midi(),
            ToEngine::Midi { data, track } => self.host.send(midi_cmd(track, data)),
            ToEngine::CaptureAudio => self.capture_audio(),
            ToEngine::PartSnap { part } => self.part_snap(part),
            // 1.20 recover
            ToEngine::RecoverTakes { picks, forget } => self.recover_takes(picks, forget),
            ToEngine::SetSecondCopy { dir } => {
                let dir = dir.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
                let text = match &dir {
                    Some(d) => format!("While recording, a second copy goes to {d}"),
                    None => "Second copy: off".to_string(),
                };
                self.settings.second_copy = dir;
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                self.message(&text, false);
                let m = self.bindings_msg();
                self.broadcast(&m);
            }
            ToEngine::SetRetro { secs } => {
                self.settings.retro_secs = secs.min(600);
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                let s = self.settings.retro_secs;
                self.message(
                    &if s == 0 {
                        "Retro capture: off".to_string()
                    } else {
                        format!("Retro capture keeps the last {s} s of the armed inputs")
                    },
                    false,
                );
                let m = self.bindings_msg();
                self.broadcast(&m);
            }
            ToEngine::Touch { slot, param, on } => {
                if let Some(s) = self.host.slots.get(&slot) {
                    if let Some(p) = s.entry.param(&param) {
                        let idx = s.idx;
                        self.host.send(Cmd::Touch(idx, p, on));
                    }
                }
                self.touch_control(slot, &param, on);
            }
            ToEngine::AutoWrite { on } => {
                self.set_auto_mode(if on { AutoMode::Latch } else { AutoMode::Off })
            }
            ToEngine::AutoMode { mode } => self.set_auto_mode(mode),
            ToEngine::LaneLastTouched => self.lane_last_touched(),
            ToEngine::Save => self.save(),
            ToEngine::Versions => {
                let m = FromEngine::Versions {
                    list: project::versions(&self.dir),
                    now: project::now_secs(),
                };
                self.reply(client, &m);
            }
            ToEngine::RestoreVersion { file } => self.restore_version(client, &file),
            ToEngine::Assist { cmd } => self.assist(client, cmd),
            ToEngine::History => {
                let (undo, redo) = self.history.names(50);
                self.reply(client, &FromEngine::History { undo, redo });
            }
            ToEngine::UndoSteps { steps } => self.undo_steps(client, steps),
            ToEngine::Templates => {
                let m = FromEngine::Templates {
                    list: crate::templates::list(),
                };
                self.reply(client, &m);
            }
            // 1.8.0 strips
            ToEngine::SaveStrip { track, name, color } => {
                self.flush_states();
                let r = match self.project.track(track) {
                    Some(t) => crate::strips::save(&crate::strips::StripPreset::of(
                        &self.project,
                        t,
                        &name,
                        color,
                    )),
                    None => Err("no such track".into()),
                };
                match r {
                    Ok(_) => self.message(
                        &format!(
                            "Strip {} kept (STRIP... > USER)",
                            crate::strips::clean_name(&name)
                        ),
                        false,
                    ),
                    Err(e) => self.message(&format!("Strip: {e}"), true),
                }
            }
            ToEngine::AbTrim { db } => {
                self.ab_gain = db_to_gain(db.clamp(-12.0, 12.0));
                self.send_trims();
            }
            ToEngine::SaveTemplate { track, name } => {
                self.flush_states();
                let r = match self.project.track(track) {
                    Some(t) => crate::templates::save(&crate::templates::TrackTemplate::of_in(
                        &self.project,
                        t,
                        &name,
                    )),
                    None => Err("no such track".into()),
                };
                match r {
                    Ok(_) => self.message(
                        &format!("Template {} kept (New track > TEMPLATE)", name.trim()),
                        false,
                    ),
                    Err(e) => self.message(&format!("Template: {e}"), true),
                }
                let m = FromEngine::Templates {
                    list: crate::templates::list(),
                };
                self.reply(client, &m);
            }
            ToEngine::AddFromTemplate { name, track_name } => {
                let op = crate::templates::find(&name)
                    .ok_or_else(|| format!("no template {name}"))
                    .and_then(|t| {
                        t.ops(&self.project, &track_name)
                            .ok_or_else(|| format!("template {name}: a plugin is missing"))
                    });
                match op {
                    Ok(op) => {
                        if self.apply(op, Some(client)) {
                            self.message(&format!("Track from template {name}"), false);
                        }
                    }
                    Err(e) => self.message(&e, true),
                }
            }
            ToEngine::DeleteTemplate { name } => {
                match crate::templates::delete(&name) {
                    Ok(()) => self.message(&format!("Template {name} deleted"), false),
                    Err(e) => self.message(&e, true),
                }
                let m = FromEngine::Templates {
                    list: crate::templates::list(),
                };
                self.reply(client, &m);
            }
            // 1.11.0 proj
            ToEngine::SaveProjectTemplate { name, parts } => {
                self.save_project_template(&name, parts)
            }
            ToEngine::NewFromTemplate { name, template } => {
                self.new_from_template(&name, &template)
            }
            ToEngine::RaiseBuffer { buffer } => self.raise_buffer(buffer),
            ToEngine::FixRate => self.fix_rate(), // 1.17 rate
            ToEngine::ImportFiles {
                paths,
                track,
                beat,
                mode,
            } => self.import_files(paths, track, beat, mode),
            ToEngine::SaveAs { name } => {
                self.flush_states();
                match project::save_as(&self.dir, &self.project, &name) {
                    Ok((dir, p)) => {
                        if let Some(old) = self.vault_dir.take() {
                            crate::vault::notify("close", &old);
                        }
                        crate::vault::notify("saved", &dir);
                        self.vault_dir = Some(dir.clone());
                        self.vault_after =
                            crate::vault::open_async(&dir).map(|rx| (dir.clone(), rx));
                        self.dir = dir;
                        self.project = p;
                        self.dirty = false;
                        self.changed_at = None;
                        self.version += 1;
                        self.host.sync(&self.project, &self.dir);
                        self.send_project();
                        self.message(&format!("Saved as {name}"), false);
                    }
                    Err(e) => self.message(&format!("Save as: {e}"), true),
                }
            }
            ToEngine::Open { dir, autosave } => {
                // With NIRUVAULT the vault fetches a newer version first;
                // the load follows its answer (housekeeping).
                let ask = if dir != self.dir {
                    crate::vault::open_async(&dir)
                } else {
                    None
                };
                match ask {
                    Some(rx) => {
                        self.vault_open = Some(crate::vault::Pending {
                            dir,
                            autosave,
                            since: Instant::now(),
                            rx,
                        });
                        self.message("Asking NIRUVAULT for the newest version", false);
                    }
                    None => match project::load(&dir, autosave) {
                        Ok(p) => self.set_project(p, dir),
                        Err(e) => self.message(&e, true),
                    },
                }
            }
            ToEngine::New { name, template } => match project::create(&name, template) {
                Ok((dir, p)) => self.set_project(p, dir),
                Err(e) => self.message(&e, true),
            },
            ToEngine::ListProjects => {
                self.reply(
                    client,
                    &FromEngine::Projects {
                        list: project::list(),
                    },
                );
            }
            ToEngine::Import { path, track, beat } => {
                if crate::smf::is_midi_file(&path) {
                    self.import_midi(&path, Some(track), beat)
                } else {
                    self.import(&path, track, beat)
                }
            }
            ToEngine::ImportMidi { path, track, beat } => self.import_midi(&path, track, beat),
            ToEngine::ExportMidi { clips } => self.export_midi(&clips),
            ToEngine::Export { spec } => self.export(Some(spec), None),
            ToEngine::ExportTracks { spec, job } => self.export(Some(spec), Some(job)),
            ToEngine::ExportRpp => self.export(None, None),
            // 1.11.0 export
            ToEngine::ExportCheck { spec } => self.export_check(spec),
            ToEngine::Devices => {
                let (tx, rx) = mpsc::channel();
                let current = self.current_device();
                let first = self.first_start();
                std::thread::spawn(move || {
                    let list = devices::list();
                    let _ = tx.send(FromEngine::Devices {
                        list: list.iter().map(devices::info).collect(),
                        current,
                        first_start: first,
                    });
                });
                self.workers.push(rx);
            }
            ToEngine::SetRecBuffer { buffer } => self.set_rec_buffer(buffer),
            ToEngine::OpenDevice { choice } if self.live_buffer_choice(&choice) => {
                // 1.16.1 buffer: the play buffer changes while it runs.
                if let Some(b) = choice.buffer {
                    self.set_play_buffer(b);
                }
            }
            ToEngine::OpenDevice { choice } => {
                let chosen = choice.buffer;
                self.open_audio(Some(choice));
                self.remember_profile();
                // 1.11.0 proj: a buffer chosen is kept for the device.
                if let Some(b) = chosen {
                    self.keep_buffer(b);
                }
                let m = self.device_list_msg(self.audio.device.iter().cloned().collect());
                self.broadcast(&m);
                // 1.6.5 io
                let m = self.io_msg();
                self.broadcast(&m);
                let line = self.device_message();
                self.message(&line, self.audio.out.is_none());
            }
            ToEngine::SetIo { change } => self.set_io(change),
            ToEngine::MeasureLatency { out, input } => self.measure(out, input),
            ToEngine::Hw { cmd } => self.hw_cmd(cmd),
            ToEngine::Loopback { cmd } => self.loopback_cmd(cmd),
            ToEngine::Reamp { di, out, input } => self.make_reamp(di, out, input),
            // 1.5.1 di
            ToEngine::Soundcheck { tracks } => self.soundcheck_start(tracks),
            ToEngine::SetMonitor { state } => self.set_monitor(state),
            ToEngine::SetOutputs { change } => self.set_outputs(change),
            ToEngine::Outputs => {
                let info = self.outputs_info();
                self.reply(client, &FromEngine::Outputs { info });
            }
            // 1.6.1 mod
            ToEngine::ModLearn { id } => {
                self.mod_learn = id.filter(|id| self.project.mods.iter().any(|m| m.id == *id));
                if self.mod_learn.is_some() {
                    self.message("LEARN: touch a fader, pan, send or plugin knob", false);
                }
                self.send_status(Some(client));
            }
            ToEngine::SetCue { channels } => {
                let ok = self.audio.out.as_ref().is_some_and(|o| o.set_cue(channels));
                if ok {
                    if let Some(p) = self.audio.profile.as_mut() {
                        p.cue = channels;
                    }
                    self.remember_profile();
                } else {
                    self.message("This device has no such cue outputs", true);
                }
            }
            ToEngine::Learn { action } => {
                let a = action.as_deref().and_then(Action::parse);
                if action.is_some() && a.is_none() {
                    self.message("Unknown action to learn", true);
                }
                self.controllers.learn(a);
                self.send_status(Some(client));
            }
            ToEngine::Mirror { cmd } => self.mirror_cmd(cmd),
            ToEngine::SetClock { mode } => {
                if niruio::clockout::ClockMode::parse(&mode).is_none() {
                    self.message("Clock: off, leader or always", true);
                    return;
                }
                self.settings.clock = mode.clone();
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                self.start_clock();
                self.message(&format!("MIDI clock out: {mode}"), false);
            }
            ToEngine::GetStatus => self.send_status(Some(client)),
            ToEngine::SetClockPort { port } => {
                self.settings.clock_port = port.trim().to_string();
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                self.start_clock();
                let to = if self.settings.clock_port.is_empty() {
                    "every hardware MIDI output".to_string()
                } else {
                    format!("outputs named {:?}", self.settings.clock_port)
                };
                self.message(&format!("MIDI clock goes to {to}"), false);
            }
            ToEngine::ClockPorts => {
                let msg = FromEngine::ClockPorts {
                    list: niruio::clockout::outputs(),
                    current: self.settings.clock_port.clone(),
                    mode: self.settings.clock.clone(),
                    inputs: self.clock_inputs().into_iter().map(|p| p.1).collect(),
                    in_current: self.settings.clock_in_port.clone(),
                    in_mode: self.settings.clock_in.clone(),
                };
                self.reply(client, &msg);
            }
            ToEngine::SetClockIn { mode } => {
                if mode != "off" && mode != "follow" {
                    self.message("Clock in: off or follow", true);
                    return;
                }
                self.settings.clock_in = mode.clone();
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                self.send_follow();
                self.message(
                    if mode == "follow" {
                        "MIDI clock in: following (start, stop and tempo come from the clock)"
                    } else {
                        "MIDI clock in: off"
                    },
                    false,
                );
            }
            ToEngine::SetClockInPort { port } => {
                self.settings.clock_in_port = port.trim().to_string();
                if let Err(e) = self.settings.save() {
                    self.message(&format!("settings.json: {e}"), true);
                }
                self.send_follow();
                let from = if self.settings.clock_in_port.is_empty() {
                    "any MIDI input".to_string()
                } else {
                    format!("inputs named {:?}", self.settings.clock_in_port)
                };
                self.message(&format!("MIDI clock in from {from}"), false);
            }
            ToEngine::Bye { quit } => {
                if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                    c.bye = true;
                }
                if quit {
                    self.quit = true;
                }
            }
            // 1.12.1 quit: the window's QUIT (after its dialog) or the
            // session ending.
            ToEngine::Quit { save } => {
                if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                    c.bye = true;
                }
                eprintln!(
                    "nirudaw engine: quit from the window{}",
                    if save { ", saving first" } else { "" }
                );
                self.quit = true;
                self.save_on_quit |= save;
            }
        }
    }

    /// What keeps each of these media files (`taketools::classify`).
    fn media_report(&self, files: &[String]) -> crate::taketools::MediaReport {
        let h = &self.history;
        crate::taketools::classify(&self.dir, &self.project, |f| h.count(f), files)
    }

    // 1.5.0 left: the media tools.
    /// The DISK report to `client` (None: to every client).
    fn send_disk(&mut self, client: Option<u64>) {
        self.flush_states();
        let h = &self.history;
        let report = crate::mediatools::disk_report(&self.dir, &self.project, |f| h.count(f));
        let m = FromEngine::Disk { report };
        match client {
            Some(c) => self.reply(c, &m),
            None => self.broadcast(&m),
        }
    }

    /// COLLECT (`ToEngine::Collect`): copies in, plugins pointed at them,
    /// one undo step.
    fn collect_media(&mut self) {
        use crate::taketools::size_text;
        if self.rec.is_some() {
            return self.message("Files are not collected while recording", true);
        }
        self.flush_states();
        let c = match crate::mediatools::collect(&self.dir, &self.project) {
            Ok(c) => c,
            Err(e) => return self.message(&format!("Collect: {e}"), true),
        };
        if c.ops.is_empty() {
            return self.message(
                "Nothing to collect: the plugins use no files from outside the project folder",
                false,
            );
        }
        let n = c.ops.len();
        let op = if n == 1 {
            c.ops.into_iter().next().unwrap()
        } else {
            Op::Batch { ops: c.ops }
        };
        self.apply(op, None);
        self.need_sync = true;
        let mut text = format!(
            "Collected {} {} ({}) into media/collected",
            c.copied,
            if c.copied == 1 { "file" } else { "files" },
            size_text(c.bytes)
        );
        if c.relinked > 0 {
            text.push_str(&format!(
                "; {} {} pointed at their copies again",
                c.relinked,
                if c.relinked == 1 { "name" } else { "names" }
            ));
        }
        text.push_str(" (Ctrl+Z undoes; the originals stay)");
        self.message(&text, false);
        self.send_disk(None);
    }

    /// ARCHIVE (`ToEngine::Archive`) on a worker thread: a new folder beside
    /// the projects; the open project is not changed.
    fn archive_project(&mut self) {
        use crate::taketools::size_text;
        if self.rec.is_some() {
            return self.message("The project is not archived while recording", true);
        }
        self.flush_states();
        let (p, dir) = (self.project.clone(), self.dir.clone());
        let to = crate::mediatools::archive_dir(&p);
        let (ptx, prx) = mpsc::channel();
        let name = to
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ok = std::thread::Builder::new()
            .name("nirudaw-archive".into())
            .spawn(move || {
                let mut last = Instant::now();
                let mut progress = |f: f32| {
                    if last.elapsed() > Duration::from_millis(100) {
                        last = Instant::now();
                        let _ = ptx.send(FromEngine::Progress {
                            what: "Archive".into(),
                            done: f.min(0.999),
                        });
                    }
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::mediatools::archive(&dir, &p, &to, &mut progress)
                }))
                .unwrap_or_else(|_| Err("the archive failed".into()));
                let _ = ptx.send(FromEngine::Progress {
                    what: "Archive".into(),
                    done: 1.0,
                });
                let m = match r {
                    Ok(i) => {
                        let flac = i.files.iter().filter(|f| f.bits > 0).count();
                        let wav = i.files.len() - flac;
                        FromEngine::Message {
                            text: format!(
                                "Archived as \"{name}\": {} of audio in {} ({flac} FLAC, {wav} kept as WAV); no versions or undo history",
                                size_text(i.wav_bytes),
                                size_text(i.stored_bytes)
                            ),
                            error: false,
                        }
                    }
                    Err(e) => FromEngine::Message {
                        text: format!("Archive: {e}"),
                        error: true,
                    },
                };
                let _ = ptx.send(m);
            })
            .is_ok();
        if ok {
            self.workers.push(prx);
            self.message("Archive: packing the project ...", false);
        }
    }

    /// DELETE UNUSED TAKES' files (`ToEngine::DeleteMedia`): checked
    /// again, then deleted; never while recording.
    fn delete_media(&mut self, files: &[String], undo: bool, versions: bool) {
        use crate::taketools as tt;
        if self.rec.is_some() {
            return self.message("Files are not deleted while recording", true);
        }
        let r = self.media_report(files);
        let mut go: Vec<String> = r.free.iter().map(|x| x.0.clone()).collect();
        let mut later: Vec<String> = Vec::new();
        if undo || versions {
            later.extend(r.undo.iter().map(|x| x.0.clone()));
        }
        let mut autos = 0;
        if versions {
            later.extend(r.versions.iter().map(|x| x.0.clone()));
            // Only autosave versions (auto-*): saved ones never go.
            autos = tt::forget_versions(&self.dir, &later);
        }
        let mut steps = 0;
        if !later.is_empty() {
            let uses = |p: &Project| later.iter().any(|f| tt::project_uses(p, f));
            steps = self.history.forget(&uses);
            // The project file and the autosave must not name them.
            self.save();
            if self.dir.join("autosave.json").exists() {
                let _ = project::autosave(&self.dir, &self.project);
            }
            // Only what nothing keeps now.
            let again = self.media_report(&later);
            go.extend(again.free.into_iter().map(|x| x.0));
        }
        let (n, b) = tt::delete_files(&self.dir, &go);
        if !later.is_empty() {
            let (undo, redo) = self.history.names(50);
            self.broadcast(&FromEngine::History { undo, redo });
            let m = self.project_msg();
            self.broadcast(&m);
        }
        let mut text = format!(
            "Deleted {n} {} of unused takes: {} freed",
            if n == 1 { "file" } else { "files" },
            tt::size_text(b)
        );
        let plural =
            |k: u32, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
        let mut forgot = Vec::new();
        if steps > 0 {
            forgot.push(plural(steps, "undo step", "undo steps"));
        }
        if autos > 0 {
            forgot.push(plural(autos, "autosave version", "autosave versions"));
        }
        if !forgot.is_empty() {
            text.push_str(&format!(", forgot {}", forgot.join(" and ")));
        }
        if !r.saved.is_empty() {
            text.push_str(&format!(
                "; {} kept by your versions (Ctrl+S)",
                tt::size_text(tt::bytes(&r.saved))
            ));
        }
        self.message(&text, false);
    }

    fn save(&mut self) {
        self.flush_states();
        match project::save(&self.dir, &self.project) {
            Ok(()) => {
                self.dirty = false;
                self.changed_at = None;
                self.history.seal();
                // 1.20 recover: the saved project has this engine's takes.
                crate::recjournal::saved_later(&self.dir);
                crate::vault::notify("saved", &self.dir);
                self.broadcast(&FromEngine::Message {
                    text: format!("Saved {}", self.project.name),
                    error: false,
                });
                // The UI's dirty flag follows the project message.
                let m = self.project_msg();
                self.broadcast(&m);
            }
            Err(e) => self.message(&format!("Save: {e}"), true),
        }
    }

    fn set_project(&mut self, p: Project, dir: PathBuf) {
        if self.vault_dir.as_deref() != Some(dir.as_path()) {
            if let Some(old) = self.vault_dir.take() {
                crate::vault::notify("close", &old);
            }
            self.vault_dir = Some(dir.clone());
            self.vault_after = crate::vault::open_async(&dir).map(|rx| (dir.clone(), rx));
        }
        if self.rec.is_some() {
            self.stop();
        }
        if self.dirty {
            let _ = project::autosave(&self.dir, &self.project);
        }
        self.editors.clear();
        self.project = p;
        self.dir = dir;
        self.history.clear();
        self.dirty = false;
        self.changed_at = None;
        self.version += 1;
        self.selected = None;
        self.host.send(Cmd::Stop);
        self.host.send(Cmd::Locate(0));
        // 1.17 load: the plugins and audio files as they are made, then
        // the plugins' own loads (samples, models) until it can play.
        let mut watch = crate::loading::Watch::new(&self.project.name);
        {
            let clients = &mut self.clients;
            let w = &mut watch;
            self.host.sync_with(&self.project, &self.dir, &mut |step| {
                if let Some(m) = w.step(step) {
                    let f = frame(&m);
                    for c in clients.iter_mut() {
                        c.push(&f);
                    }
                }
            });
        }
        self.load = Some(watch);
        self.need_sync = false;
        self.send_input_track();
        self.send_project();
        // 1.20 recover: takes a crash kept from the project are offered.
        self.recover_check();
        // 1.6.5 io
        self.follow_input_names();
    }

    // 1.17 load
    /// The plugins' own loads after a project opened: progress about 20
    /// times a second, and READY (with what failed) when every one is
    /// done; a play asked for meanwhile starts then.
    fn load_tick(&mut self) {
        let Some(w) = self.load.as_mut() else {
            return;
        };
        let slots: Vec<(String, niruaudio::shared::LoadState)> = self
            .host
            .slots
            .iter()
            .map(|(id, info)| {
                let track = self
                    .project
                    .slot_track(*id)
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| "MASTER".into());
                (
                    format!("{} ({track})", info.entry.name),
                    info.shared.loading(),
                )
            })
            .collect();
        let (msg, done) = w.poll(&slots);
        if let Some(m) = msg {
            self.broadcast(&m);
        }
        if done {
            let after = self.load.take().and_then(|w| w.after);
            if let Some(cmd) = after {
                self.transport(cmd);
            }
        }
    }

    fn open_editor(&mut self, slot: u32) {
        if self.editors.get(&slot).is_some_and(|e| !e.closed()) {
            return;
        }
        let Some(info) = self.host.slots.get(&slot) else {
            self.message("No such plugin", true);
            return;
        };
        let track = self
            .project
            .slot_track(slot)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "MASTER".into());
        let title = format!("{track}: {}", info.entry.name);
        let slug = info.entry.slug.to_string();
        let last = std::sync::Arc::new(std::sync::Mutex::new(None));
        let place = crate::plugins::Place {
            transient_for: self.ui_xid,
            pos: self
                .settings
                .editors
                .get(&self.ui_setup)
                .and_then(|m| m.get(&slug))
                .copied(),
            last: Some(last.clone()),
        };
        let h = EditorHandle::open(info.entry, info.shared.clone(), title, place);
        self.editors.insert(slot, h);
        self.editor_pos.insert(slot, (slug, last));
    }

    fn close_editor(&mut self, slot: u32) {
        // Dropping the handle closes the window (and waits for it).
        self.editors.remove(&slot);
        self.editors_tick();
    }

    /// Plugin windows that closed: remember where they were (per screen
    /// setup), and tell the clients which are open.
    fn editors_tick(&mut self) {
        self.editors.retain(|_, e| !e.closed());
        let gone: Vec<u32> = self
            .editor_pos
            .keys()
            .filter(|s| !self.editors.contains_key(s))
            .copied()
            .collect();
        let mut save = false;
        for s in gone {
            if let Some((slug, last)) = self.editor_pos.remove(&s) {
                if let Some(p) = last.lock().ok().and_then(|l| *l) {
                    self.settings
                        .editors
                        .entry(self.ui_setup.clone())
                        .or_default()
                        .insert(slug, p);
                    save = true;
                }
            }
        }
        if save {
            if let Err(e) = self.settings.save() {
                self.message(&format!("settings.json: {e}"), true);
            }
        }
        let mut open: Vec<u32> = self.editors.keys().copied().collect();
        open.sort_unstable();
        if open != self.editors_sent {
            self.editors_sent = open.clone();
            self.broadcast(&FromEngine::Editors { open });
        }
    }

    /// Choose preset `name` for `slot`: the plugin's state after it, as
    /// one undo step; the running plugin follows at once.
    fn set_preset(&mut self, slot: u32, name: &str) {
        // The plugin's own edits so far count first.
        self.flush_states();
        let Some(s) = self.project.slot(slot).cloned() else {
            return self.message("No such plugin", true);
        };
        let Some(e) = crate::plugins::find(&s.plugin) else {
            return self.message("Unknown plugin", true);
        };
        let Some(state) = e.preset_state(&s.state, name) else {
            return self.message(&format!("{}: no preset {name}", e.name), true);
        };
        let _ = niruaudio::browser::NameList::load(Some(niruaudio::browser::recent_path(e.slug)))
            .push_front(name, niruaudio::browser::RECENT);
        if self.apply(
            Op::SetPreset {
                id: slot,
                name: name.to_string(),
                state,
            },
            None,
        ) {
            self.need_sync = true;
        }
    }

    /// Hear a file (decoded on a thread of its own, the first 10 s).
    fn audition(&mut self, path: Option<PathBuf>) {
        self.host.send(Cmd::Preview(None));
        self.audition_rx = None;
        let Some(path) = path else {
            return;
        };
        let rate = self.audio.rate() as f32;
        let (tx, rx) = std::sync::mpsc::channel();
        self.audition_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("nirudaw-audition".into())
            .spawn(move || {
                fn dec(p: &std::path::Path) -> Option<(Vec<Vec<f32>>, u32)> {
                    niruaudio::audiofile::decode(p).ok()
                }
                let _ = tx.send(niruaudio::preview::render(dec, &path, rate.max(8000.0)));
            });
    }

    // 1.19 browse
    /// Frames from the play position to the next bar (0 while stopped or
    /// on a bar line).
    fn next_bar_wait(&self) -> u64 {
        if !self.playing() {
            return 0;
        }
        let tm = self.tempo();
        let pos = self.pos().max(0) as f64;
        let beat = tm.sample_to_beat(pos);
        let (bar, _, _) = tm.bar_of(beat);
        let mut next = tm.beat_to_sample(tm.bar_start(bar));
        if next < pos - 0.5 {
            next = tm.beat_to_sample(tm.bar_start(bar + 1));
        }
        (next - pos).max(0.0) as u64
    }

    /// The media explorer's preview of `path` (see `ToEngine::AuditionWith`).
    fn audition_with(&mut self, path: PathBuf, gain: f32, track: Option<u32>, bpm: Option<f32>) {
        let track = track.filter(|id| {
            self.project
                .track(*id)
                .is_some_and(|t| t.kind != crate::model::TrackKind::Bus)
        });
        let tm = self.tempo();
        let proj_bpm = tm.bpm_at(tm.sample_to_beat(self.pos().max(0) as f64));
        let sync = bpm.filter(|b| *b >= 40.0 && *b <= 240.0 && proj_bpm > 1.0);
        self.preview_opts = crate::engine::rt::PreviewOpts {
            gain: gain.clamp(0.0, 2.0),
            looped: sync.is_some(),
            wait: 0,
            track,
        };
        self.host.send(Cmd::Preview(None));
        self.host.send(Cmd::PreviewOpts(self.preview_opts));
        self.preview_sync = None;
        let Some(b) = sync else {
            return self.audition(Some(path));
        };
        self.audition_rx = None;
        let rate = self.audio.rate().max(8000);
        let (tx, rx) = std::sync::mpsc::channel();
        self.audition_rx = Some(rx);
        self.preview_sync = Some(b as f64);
        let _ = std::thread::Builder::new()
            .name("nirudaw-audition".into())
            .spawn(move || {
                let _ = tx.send(synced_loop(&path, rate, b as f64, proj_bpm));
            });
    }

    /// A NIRUSAMPLE track playing `path` (Init, the sample loaded; a hit
    /// shorter than two seconds plays as a drum).
    fn sample_track(&mut self, path: &std::path::Path, index: Option<usize>) {
        self.sample_track_with(path, index, None, &[]);
    }

    /// A NIRUSAMPLE track playing `path` (named `name`, else after the
    /// file), its parameters `set` by key (plain values) on top of Init.
    fn sample_track_with(
        &mut self,
        path: &std::path::Path,
        index: Option<usize>,
        name: Option<String>,
        set: &[(&str, f32)],
    ) -> bool {
        let Some(e) = crate::plugins::find("nirusample") else {
            return false;
        };
        let base = e.default_state();
        let mut state = e.preset_state(&base, "Init").unwrap_or(base);
        let p = path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        state = if state.contains("string.sample = ") {
            state
                .lines()
                .map(|l| {
                    if l.starts_with("string.sample = ") {
                        format!("string.sample = \"{p}\"")
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            format!("{state}\nstring.sample = \"{p}\"\n")
        };
        let secs = niruaudio::audiofile::decode(path)
            .ok()
            .and_then(|(c, r)| c.first().map(|x| x.len() as f32 / r.max(1) as f32))
            .unwrap_or(0.0);
        if secs > 0.0 && secs < 2.0 {
            state = state
                .lines()
                .map(|l| {
                    if l.starts_with("trigger = ") {
                        "trigger = \"Drum\"".to_string()
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        if !set.is_empty() {
            state = e.with_values(&state, |v| {
                let mut v = v.to_vec();
                for (k, x) in set {
                    if let Some(i) = e.param(k) {
                        if let Some(slot) = v.get_mut(i) {
                            *slot = *x;
                        }
                    }
                }
                v
            });
        }
        let name: String = name
            .unwrap_or_else(|| {
                path.file_stem()
                    .map(|s| s.to_string_lossy().to_uppercase())
                    .unwrap_or_else(|| "SAMPLE".into())
            })
            .chars()
            .take(24)
            .collect();
        // The new track's and its instrument's ids, as AddTrack takes them.
        let sid = self.project.next_id + 2;
        let ops = vec![
            Op::AddTrack {
                kind: crate::model::TrackKind::Instrument,
                name,
                plugin: Some("nirusample".into()),
                index,
            },
            Op::SetSlotState { id: sid, state },
        ];
        if self.apply(Op::Batch { ops }, None) {
            self.need_sync = true;
            return true;
        }
        false
    }

    // 1.19 own instrument
    /// A NIRUSAMPLE track playing the instrument pack in `dir` (MULTI).
    fn pack_track(&mut self, dir: &std::path::Path, name: &str) -> bool {
        use nirusample::params as sp;
        let Some(e) = crate::plugins::find("nirusample") else {
            return false;
        };
        let base = e.default_state();
        let st = e.preset_state(&base, "Init").unwrap_or(base);
        let (rel, abs) = nirusample::multi::home::slots_for(dir, &nirusample::multi::home::home());
        let st = crate::drumkit::set_string(&st, "pack", &rel);
        let st = crate::drumkit::set_string(&st, "pack_abs", &abs);
        let state = e.with_values(&st, |v| {
            let mut v = v.to_vec();
            if let Some(m) = v.get_mut(sp::MODE) {
                *m = sp::M_MULTI as f32;
            }
            v
        });
        let name: String = name.trim().to_uppercase().chars().take(24).collect();
        let sid = self.project.next_id + 2;
        let ops = vec![
            Op::AddTrack {
                kind: crate::model::TrackKind::Instrument,
                name: if name.is_empty() {
                    "MY INSTRUMENT".into()
                } else {
                    name
                },
                plugin: Some("nirusample".into()),
                index: None,
            },
            Op::SetSlotState { id: sid, state },
        ];
        if self.apply(Op::Batch { ops }, None) {
            self.need_sync = true;
            return true;
        }
        false
    }

    // 1.7.0 kit
    /// MAKE KIT FROM TRACKS (`drumkit`): the NIRUSAMPLE tracks among
    /// `ids` played once each into a kit folder, then one Batch.
    fn make_kit(&mut self, ids: &[u32]) {
        use crate::drumkit;
        self.flush_states();
        let picked: Vec<&std::sync::Arc<Track>> = self
            .project
            .tracks
            .iter()
            .filter(|t| ids.contains(&t.id))
            .collect();
        let sources: Vec<drumkit::Source> = picked
            .iter()
            .filter_map(|t| drumkit::Source::of(t))
            .collect();
        if sources.is_empty() {
            return self.message(
                "Make kit: pick NIRUSAMPLE tracks (Classic mode, one sample each)",
                true,
            );
        }
        let left_out: Vec<String> = picked
            .iter()
            .filter(|t| !sources.iter().any(|s| s.track == t.id))
            .map(|t| t.name.clone())
            .collect();
        let with_fx: Vec<String> = sources
            .iter()
            .filter_map(|s| self.project.track(s.track))
            .filter(|t| !t.fx.is_empty() || !t.automation.is_empty() || !t.sends.is_empty())
            .map(|t| t.name.clone())
            .collect();
        let w = match drumkit::write_kit(&self.dir, &sources, self.host.rate) {
            Ok(w) => w,
            Err(e) => return self.message(&format!("Make kit: {e}"), true),
        };
        let op = match drumkit::kit_ops(&self.project, &w) {
            Ok(op) => op,
            Err(e) => return self.message(&format!("Make kit: {e}"), true),
        };
        if !self.apply(op, None) {
            return self.message("Make kit: the tracks changed, nothing was made", true);
        }
        self.need_sync = true;
        let keys: Vec<String> = w
            .pieces
            .iter()
            .map(|p| format!("{} {}", p.label, p.key))
            .collect();
        let mut text = format!(
            "A NIRUDRUMS kit ({}): {}. The {} old tracks are muted in {} (Ctrl+Z undoes it all)",
            w.rel,
            keys.join(", "),
            w.parts.len(),
            drumkit::PARTS_FOLDER
        );
        if !with_fx.is_empty() {
            text.push_str(&format!(
                ". Their effects, sends and automation stay on the old tracks: {}",
                with_fx.join(", ")
            ));
        }
        let skipped: Vec<String> = left_out
            .into_iter()
            .chain(w.failed.iter().map(|(n, e)| format!("{n} ({e})")))
            .collect();
        if !skipped.is_empty() {
            text.push_str(&format!(". Not in the kit: {}", skipped.join(", ")));
        }
        self.message(&text, false);
    }

    /// NEW KIT FROM FOLDER (`drumkit`): a NIRUDRUMS track with `path` as
    /// its kit (a small folder copied into the project first).
    fn kit_from_folder(&mut self, path: &std::path::Path, index: Option<usize>) {
        use crate::drumkit;
        let (kit, copied) = match drumkit::folder_kit(&self.dir, path) {
            Ok(k) => k,
            Err(e) => return self.message(&format!("New kit: {e}"), true),
        };
        let op = match drumkit::folder_ops(&self.project, &kit, path, index) {
            Ok(op) => op,
            Err(e) => return self.message(&format!("New kit: {e}"), true),
        };
        if !self.apply(op, None) {
            return self.message("New kit: nothing was made", true);
        }
        self.need_sync = true;
        let rows = drumkit::folder_rows(&kit).len();
        let shown = kit
            .strip_prefix(&self.dir)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| kit.display().to_string());
        self.message(
            &format!(
                "A NIRUDRUMS kit from {shown}{}{}",
                if copied {
                    " (copied into the project)"
                } else {
                    ""
                },
                if rows > 0 {
                    format!(": {rows} pieces")
                } else {
                    String::new()
                }
            ),
            false,
        );
    }

    // 1.16 drumlayers
    /// KIT TO TRACKS (`drumkit::totracks`): one undo step.
    fn kit_to_tracks(&mut self, id: u32, split: bool, map: Option<&std::path::Path>) {
        use crate::drumkit::totracks;
        self.flush_states();
        let Some(t) = self.project.track(id).cloned() else {
            return self.message("Kit to tracks: no such track", true);
        };
        let plan = match totracks::plan(&t, &self.dir, map) {
            Ok(p) => p,
            Err(e) => return self.message(&format!("Kit to tracks: {e}"), true),
        };
        let op = match totracks::ops(&self.project, id, &plan, split) {
            Ok(op) => op,
            Err(e) => return self.message(&format!("Kit to tracks: {e}"), true),
        };
        if !self.apply(op, None) {
            return self.message("Kit to tracks: the track changed, nothing was made", true);
        }
        self.need_sync = true;
        let names: Vec<&str> = plan.pieces.iter().map(|p| p.label.as_str()).collect();
        let mut text = format!(
            "{} piece tracks in {}: {}. {} (Ctrl+Z undoes it all)",
            names.len(),
            plan.kit,
            names.join(", "),
            if split {
                "Each has its own clips; the kit track is muted"
            } else {
                "They play the MIDI track's notes, each its own keys"
            }
        );
        for n in &plan.notes {
            text.push_str(". ");
            text.push_str(n);
        }
        self.message(&text, false);
    }

    // 1.16 drums2
    /// KIT OUTPUTS (`drumkit::outputs`): one undo step.
    // 1.17 drums
    /// FIT TO KIT on a track's whole part (the notice's click): one undo
    /// step.
    fn fit_to_kit(&mut self, id: u32, from: &std::collections::BTreeMap<u8, String>) {
        self.flush_states();
        match crate::drummer::autofit::fit_track(&self.project, id, from, &self.dir) {
            Some(f) => {
                let text = f.text();
                if self.apply(f.op, None) {
                    self.message(&format!("FIT TO KIT: {text}"), false);
                }
            }
            None => self.message("FIT TO KIT: every hit is on its drum already", false),
        }
        self.broadcast(&FromEngine::KitNotice {
            track: id,
            silent: 0,
            from: Default::default(),
        });
    }

    // 1.17 mix
    /// STORE the mix as version `slot` (the plugins' states flushed
    /// first, so the version has them as they sound).
    fn store_mix(&mut self, slot: u8, name: Option<String>, note: Option<String>) {
        if slot >= crate::mixversions::SLOTS {
            return self.message("No such mix version (A, B or C)", true);
        }
        self.flush_states();
        let op =
            crate::mixversions::store_op(&self.project, slot, name.as_deref(), note.as_deref());
        if self.apply(op, None) {
            let title = crate::mixversions::of(&self.project)
                .version(slot)
                .map(|v| v.title())
                .unwrap_or_default();
            self.message(
                &format!(
                    "MIX {} stored: {title} (click A, B or C to hear a version; EXPORT can render them all)",
                    crate::mixversions::letter(slot)
                ),
                false,
            );
        }
    }

    fn kit_outputs(&mut self, id: u32, all: bool) {
        use crate::drumkit::outputs;
        self.flush_states();
        let Some(t) = self.project.track(id).cloned() else {
            return self.message("Kit outputs: no such track", true);
        };
        let op = match outputs::ops_for(&self.project, id, Some(&self.dir), all) {
            Ok(op) => op,
            Err(e) => return self.message(&format!("Kit outputs: {e}"), true),
        };
        let before = self.project.tracks.len();
        if !self.apply(op, None) {
            return self.message("Kit outputs: the track changed, nothing was made", true);
        }
        self.need_sync = true;
        let made = outputs::existing(&self.project, id);
        let names: Vec<String> = made
            .iter()
            .filter_map(|(_, tid)| self.project.track(*tid).map(|x| x.name.clone()))
            .collect();
        let _ = before;
        self.message(
            &format!(
                "{} outputs of {} on their own tracks: {}. Each plays its drum lined up with the kit;                  the kit no longer plays them itself (Ctrl+Z undoes it all)",
                names.len(),
                t.name,
                names.join(", ")
            ),
            false,
        );
    }

    /// BAKE TO AUDIO: the tracks rendered on a worker thread, one after
    /// the other; then one undo step (`baked`).
    fn bake(&mut self, ids: Vec<u32>, fx: bool) {
        use crate::drumkit::bake;
        let mut all: Vec<u32> = Vec::new();
        for id in &ids {
            for t in bake::targets(&self.project, *id) {
                if !all.contains(&t) {
                    all.push(t);
                }
            }
        }
        if all.is_empty() {
            return self.message(
                "Bake: nothing to bake here (a kit output track or a piece track bakes; select the kit folder to bake all)",
                true,
            );
        }
        self.flush_states();
        let (mut p, dir) = (self.project.clone(), self.dir.clone());
        p.sample_rate = self.audio.rate();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let n = all.len();
        let list = all.clone();
        std::thread::Builder::new()
            .name("nirudaw-bake".into())
            .spawn(move || {
                let mut out = Vec::new();
                let mut err = None;
                for (k, id) in list.iter().enumerate() {
                    let mut last = Instant::now();
                    let mut progress = |f: f32| {
                        if last.elapsed() > Duration::from_millis(100) {
                            last = Instant::now();
                            let _ = ptx.send(FromEngine::Progress {
                                what: "Bake".into(),
                                done: ((k as f32 + f) / n as f32).min(0.999),
                            });
                        }
                    };
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        crate::export::render_bake(&p, &dir, *id, fx, &mut progress)
                    }))
                    .unwrap_or_else(|e| Err(render_failed(&*e)));
                    match r {
                        Ok((file, frames, start)) => out.push(bake::Render {
                            track: *id,
                            file,
                            frames,
                            start,
                        }),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    }
                }
                let _ = ptx.send(FromEngine::Progress {
                    what: "Bake".into(),
                    done: 1.0,
                });
                let _ = tx.send(match err {
                    Some(e) => Err(e),
                    None => Ok((out, fx)),
                });
            })
            .ok();
        self.workers.push(prx);
        self.bakes.push(rx);
        self.message(&format!("Bake: {n} tracks ..."), false);
    }

    /// The bakes that are done: one undo step each.
    fn collect_bakes(&mut self) {
        let mut done = Vec::new();
        self.bakes.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            match r {
                Ok((rs, fx)) => {
                    for x in &rs {
                        if let Some(l) = &self.mirror.leader {
                            l.media(&x.file);
                        }
                        self.broadcast(&FromEngine::Media {
                            file: x.file.clone(),
                        });
                    }
                    match crate::drumkit::bake::ops(&self.project, &rs, fx) {
                        Ok(op) => {
                            if !self.apply(op, None) {
                                self.message("Bake: the tracks changed, nothing was baked", true);
                                continue;
                            }
                            self.need_sync = true;
                            self.message(
                                &format!(
                                    "Baked {} tracks to audio ({}). The MIDI and the instruments are kept:                                      UNBAKE or Ctrl+Z brings them back",
                                    rs.len(),
                                    if fx { "with their effects" } else { "before their effects" }
                                ),
                                false,
                            );
                        }
                        Err(e) => self.message(&format!("Bake: {e}"), true),
                    }
                }
                Err(e) => self.message(&format!("Bake: {e}"), true),
            }
        }
    }

    /// UNBAKE: one undo step.
    fn unbake(&mut self, ids: &[u32]) {
        use crate::drumkit::bake;
        let mut all: Vec<u32> = Vec::new();
        for id in ids {
            for t in bake::unbake_targets(&self.project, *id) {
                if !all.contains(&t) {
                    all.push(t);
                }
            }
        }
        match bake::unbake_ops(&self.project, &all) {
            Ok(op) => {
                if !self.apply(op, None) {
                    return self.message("Unbake: the tracks changed", true);
                }
                self.need_sync = true;
                self.message(
                    &format!(
                        "Unbaked {} tracks: the instruments play again (Ctrl+Z bakes them again)",
                        all.len()
                    ),
                    false,
                );
            }
            Err(e) => self.message(&format!("Unbake: {e}"), true),
        }
    }

    /// MAKE AN INSTRUMENT from frames `from..to` of clip `id` (worker).
    fn make_instrument(&mut self, id: u32, from: u64, to: u64) {
        let Some((t, c)) = self
            .project
            .tracks
            .iter()
            .find_map(|t| t.clip(id).map(|c| (t.name.clone(), (**c).clone())))
        else {
            return self.message("No such clip", true);
        };
        let (Some(take), ClipData::Audio { frames, .. }) = (c.audio().cloned(), &c.data) else {
            return self.message("Make an instrument: an audio clip", true);
        };
        let to = if to == 0 { *frames } else { to.min(*frames) };
        if to <= from + 64 {
            return self.message("Make an instrument: the selection is too short", true);
        }
        let name = if c.name.trim().is_empty() {
            t
        } else {
            c.name.clone()
        };
        let dir = self.dir.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("nirudaw-inst".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    render_instrument(&dir, &take, from, to, &name)
                }))
                .unwrap_or_else(|_| Err("the analysis failed".into()));
                let _ = tx.send(r);
            })
            .ok();
        self.inst_rx.push(rx);
        self.message("Making an instrument ...", false);
    }

    fn inst_tick(&mut self) {
        let mut done = Vec::new();
        self.inst_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            match r {
                Err(e) => self.message(&format!("Make an instrument: {e}"), true),
                Ok(d) => {
                    let path = self.dir.join(&d.file);
                    let mut set: Vec<(&str, f32)> = vec![("root", d.root as f32)];
                    if let Some((a, b)) = d.looped {
                        set.extend([
                            ("loop", 1.0),
                            ("loop_start", a),
                            ("loop_end", b),
                            ("xfade", 0.0),
                        ]);
                    }
                    if self.sample_track_with(&path, None, Some(format!("{} INST", d.name)), &set) {
                        let root = crate::ui::edit::key_name(d.root);
                        self.message(
                            &format!(
                                "A NIRUSAMPLE track: root {root}{}",
                                if d.looped.is_some() {
                                    ", a click-free loop"
                                } else {
                                    ", no loop (too short or no steady part)"
                                }
                            ),
                            false,
                        );
                    }
                }
            }
        }
    }

    /// A plugin parameter set from the UI (a macro knob, a CONSOLE
    /// control): the same as a hand on the plugin's own control, so the
    /// edit settles into an undo step and automation writing sees it.
    fn set_param(&mut self, slot: u32, param: &str, value: f32, g: crate::ipc::ParamGesture) {
        let Some(info) = self.host.slots.get(&slot) else {
            return;
        };
        let Some(i) = info.entry.param(param) else {
            return;
        };
        let p = &info.entry.params[i];
        let v = if value.is_finite() {
            value.clamp(p.min.min(p.max), p.max.max(p.min))
        } else {
            p.default
        };
        info.shared.edit(i, v, g.kit());
    }

    /// A frozen track's strip does not change (its plugins sleep): say
    /// so instead of a knob that does nothing.
    fn strip_frozen(&mut self, track: u32) -> bool {
        let frozen = self
            .project
            .track(track)
            .is_some_and(|t| t.frozen.is_some());
        if frozen {
            self.message(crate::strip::FROZEN, true);
        }
        frozen
    }

    /// Switch section `sw` (`comp_in`, `eq_in`) of a strip in when it is
    /// out (the same edit as the control's: one undo step).
    fn section_in(&mut self, slot: u32, sw: &str) {
        let Some(info) = self.host.slots.get(&slot) else {
            return;
        };
        if let Some(i) = info.entry.param(sw) {
            if info.shared.get(i) < 0.5 {
                info.shared.edit(i, 1.0, niruaudio::shared::Gesture::Single);
            }
        }
    }

    /// A strip saved before nirux-audio 0.41.0 keeps the old Drive curve
    /// (so old mixes sound the same); this gives it the pushed one. The
    /// saved data changes with the edit that asked for it: one undo step.
    fn strip_curve_up(&mut self, slot: u32) {
        if let Some(info) = self.host.slots.get(&slot) {
            let w = info.shared.data_get(0);
            if w != 0 && w & nirustrip::CURVE_PUSHED == 0 {
                info.shared.data_set(0, w | nirustrip::CURVE_PUSHED);
            }
        }
    }

    /// Track `track`'s NIRUSTRIP channel strip, added at the end of its
    /// effects (in the desk's model) when it has none.
    fn strip_slot(&mut self, track: u32) -> Option<u32> {
        let t = self.project.track(track)?;
        if let Some(s) = t.fx.iter().find(|s| s.plugin == "nirustrip") {
            return Some(s.id);
        }
        let id = self.project.next_id;
        let e = crate::plugins::find("nirustrip")?;
        let mut state = e.default_state();
        let desk = self.project.master.desk as usize;
        if desk > 0 {
            if let Some(m) = nirustrip::params::MODELS.get(desk) {
                state = state.replace("model = \"Albion\"", &format!("model = \"{m}\""));
            }
        }
        if !self.apply(
            Op::AddSlot {
                track,
                plugin: "nirustrip".into(),
                instrument: false,
                index: None,
                state,
            },
            None,
        ) {
            return None;
        }
        // At once, so the first touch moves it.
        self.need_sync = false;
        self.host.sync(&self.project, &self.dir);
        self.project
            .track(track)?
            .fx
            .iter()
            .find(|s| s.plugin == "nirustrip")
            .map(|s| s.id)
            .or(Some(id))
    }

    /// The test tone on device output `out` (None: off).
    fn test_tone(&mut self, out: Option<u32>, level_db: f32) {
        let Some(o) = self.audio.out.as_ref() else {
            self.tester.tone.store(0, Ordering::Relaxed);
            return;
        };
        // Back to the cue outputs the profile has.
        if let Some((prev, cue)) = self.tone.take() {
            if prev > 1 {
                o.set_cue(cue);
            }
        }
        let Some(n) = out else {
            self.tester.tone.store(0, Ordering::Relaxed);
            return;
        };
        let to = match n {
            0 | 1 => n + 1,
            n => {
                if !o.set_cue(Some((n, n))) {
                    self.tester.tone.store(0, Ordering::Relaxed);
                    return self.message("No such output", true);
                }
                3
            }
        };
        let old_cue = self.audio.profile.as_ref().and_then(|p| p.cue);
        self.tone = Some((n, old_cue));
        let g = 10f32.powf(level_db.clamp(-60.0, -6.0) / 20.0);
        self.tester.gain.store(g.to_bits(), Ordering::Relaxed);
        self.stop();
        self.tester.tone.store(to, Ordering::Relaxed);
    }

    fn test_tick(&mut self) {
        if !self.tester.on.load(Ordering::Relaxed)
            || self.test_sent.elapsed() < Duration::from_millis(66)
        {
            return;
        }
        self.test_sent = Instant::now();
        let (ins, outs) = self
            .audio
            .out
            .as_ref()
            .map(|o| (o.inputs().len(), o.outputs().len() as u32))
            .unwrap_or((0, 0));
        let midi = self
            .port_names
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.is_empty())
            .map(|(i, n)| (n.clone(), self.port_counts.get(i).copied().unwrap_or(0)))
            .collect();
        let test = TestInfo {
            inputs: self.tester.take_peaks(ins),
            outputs: outs,
            tone: self.tone.map(|t| t.0),
            midi,
        };
        self.broadcast(&FromEngine::Test { test });
    }

    /// Render track `track` to a new audio track on a worker thread (the
    /// live sound plays on); `freeze` puts the source to sleep.
    fn render_track(&mut self, track: u32, freeze: bool) {
        let Some(t) = self.project.track(track).cloned() else {
            return self.message("No such track", true);
        };
        if t.kind == TrackKind::Bus {
            return self.message("A bus is not rendered (render the tracks)", true);
        }
        if t.frozen.is_some() {
            return self.message(&format!("{} is frozen already", t.name), true);
        }
        if !t.clips.iter().any(|c| !c.mute) {
            return self.message(&format!("{} has nothing to render", t.name), true);
        }
        self.flush_states();
        let (mut p, dir) = (self.project.clone(), self.dir.clone());
        p.sample_rate = self.audio.rate();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let what = if freeze { "Freeze" } else { "Render" };
        let live = self.live_renderer(what);
        std::thread::Builder::new()
            .name("nirudaw-render".into())
            .spawn(move || {
                if let Some(l) = live {
                    crate::export::set_live(Some(Box::new(l)));
                }
                let mut last = Instant::now();
                let mut progress = |f: f32| {
                    if last.elapsed() > Duration::from_millis(100) {
                        last = Instant::now();
                        let _ = ptx.send(FromEngine::Progress {
                            what: what.into(),
                            done: f.min(0.999),
                        });
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::export::render_track(&p, &dir, track, &mut progress)
                }))
                .unwrap_or_else(|e| Err(render_failed(&*e)));
                let _ = ptx.send(FromEngine::Progress {
                    what: what.into(),
                    done: 1.0,
                });
                let _ = tx.send(Rendered {
                    track,
                    freeze,
                    place: None,
                    result,
                });
            })
            .ok();
        self.workers.push(prx);
        self.renders.push(rx);
        self.message(&format!("{what}: {} ...", t.name), false);
    }

    /// RENDER IN PLACE / RENDER CLIP: track `track` (only `clips` when
    /// given), with its effects or dry, to a new audio track under it on
    /// a worker thread.
    fn render_in_place(&mut self, track: u32, fx: bool, clips: Vec<u32>) {
        let Some(t) = self.project.track(track).cloned() else {
            return self.message("No such track", true);
        };
        if t.kind == TrackKind::Bus {
            return self.message("A bus is not rendered (render the tracks)", true);
        }
        if t.frozen.is_some() {
            return self.message(&format!("{} is frozen (unfreeze it first)", t.name), true);
        }
        let any = t.clips.iter().any(|c| {
            if clips.is_empty() {
                !c.mute
            } else {
                clips.contains(&c.id)
            }
        });
        if !any {
            return self.message(&format!("{} has nothing to render", t.name), true);
        }
        self.flush_states();
        let (mut p, dir) = (self.project.clone(), self.dir.clone());
        p.sample_rate = self.audio.rate();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let live = self.live_renderer(if self.hw.print.is_some() {
            "Print"
        } else {
            "Render"
        });
        std::thread::Builder::new()
            .name("nirudaw-render".into())
            .spawn(move || {
                if let Some(l) = live {
                    crate::export::set_live(Some(Box::new(l)));
                }
                let mut last = Instant::now();
                let mut progress = |f: f32| {
                    if last.elapsed() > Duration::from_millis(100) {
                        last = Instant::now();
                        let _ = ptx.send(FromEngine::Progress {
                            what: "Render".into(),
                            done: f.min(0.999),
                        });
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::export::render_track_with(&p, &dir, track, fx, &clips, &mut progress)
                }))
                .unwrap_or_else(|e| Err(render_failed(&*e)));
                let _ = ptx.send(FromEngine::Progress {
                    what: "Render".into(),
                    done: 1.0,
                });
                let (result, start) = match result {
                    Ok((f, n, s)) => (Ok((f, n)), s),
                    Err(e) => (Err(e), 0.0),
                };
                let _ = tx.send(Rendered {
                    track,
                    freeze: false,
                    place: Some((fx, clips, start)),
                    result,
                });
            })
            .ok();
        self.workers.push(prx);
        self.renders.push(rx);
        self.message(&format!("Render: {} ...", t.name), false);
    }

    /// A render in place is there: one undo step.
    fn rendered_in_place(
        &mut self,
        track: u32,
        fx: bool,
        clips: Vec<u32>,
        start: f64,
        file: String,
        frames: u64,
    ) {
        let Some(t) = self.project.track(track).cloned() else {
            return;
        };
        if let Some(l) = &self.mirror.leader {
            l.media(&file);
        }
        self.broadcast(&FromEngine::Media { file: file.clone() });
        let mut ops = render_place_ops(&self.project, &t, fx, &clips, start, file, frames);
        // 1.9.0 hw: PRINT bypasses its insert in the same step.
        let printed = self.print_ops(track, &mut ops);
        let name = t.name.clone();
        if printed && self.apply(Op::Batch { ops: ops.clone() }, None) {
            return self.message(
                &format!(
                    "{name} printed through the hardware to a new audio track; the insert is \
                     bypassed and free (Ctrl+Z undoes it)"
                ),
                false,
            );
        }
        if !printed && self.apply(Op::Batch { ops }, None) {
            let what = if clips.is_empty() {
                "the source is muted"
            } else {
                "the clips are muted"
            };
            self.message(
                &format!("{name} rendered to a new audio track ({what}; Ctrl+Z undoes it)"),
                false,
            );
        }
    }

    /// NORMALIZE: each audio clip's gain so its peak (in the take that
    /// plays) is at -1 dBFS. One undo step.
    fn normalize_clips(&mut self, ids: &[u32]) {
        let mut ops = Vec::new();
        for id in ids {
            let Some((_, c)) = self.project.find_clip(*id) else {
                continue;
            };
            let ClipData::Audio { frames, .. } = &c.data else {
                continue;
            };
            let Some(take) = c.audio() else { continue };
            let Ok(m) = crate::engine::media::Media::open(&self.dir.join(&take.file)) else {
                continue;
            };
            let peak = crate::audioedit::peak(&m, c, 0, *frames);
            if peak <= 1e-6 {
                continue;
            }
            let g = (crate::export::NORMALIZE_PEAK_DB - 20.0 * peak.log10()).clamp(-60.0, 40.0);
            let mut n = (**c).clone();
            if let ClipData::Audio { gain_db, .. } = &mut n.data {
                *gain_db = (g * 10.0).round() / 10.0;
            }
            ops.push(Op::SetClip { clip: n });
        }
        match ops.len() {
            0 => self.message("Nothing to normalize (silent or no audio)", true),
            1 => {
                self.apply(ops.remove(0), None);
            }
            _ => {
                self.apply(Op::Batch { ops }, None);
            }
        }
    }

    // 1.19 export
    /// NORMALIZE to a loudness: each audio clip's gain so it plays at
    /// `lufs` (integrated, BS.1770), or (None) so every clip plays as loud
    /// as the first one does now (MATCH SELECTED). One undo step.
    fn normalize_loud(&mut self, ids: &[u32], lufs: Option<f32>) {
        // (clip, loudness and true peak before its gain).
        let mut measured: Vec<(std::sync::Arc<Clip>, f32, f32)> = Vec::new();
        for id in ids {
            let Some((_, c)) = self.project.find_clip(*id) else {
                continue;
            };
            let ClipData::Audio { frames, .. } = &c.data else {
                continue;
            };
            let Some(take) = c.audio() else { continue };
            let Ok(m) = crate::engine::media::Media::open(&self.dir.join(&take.file)) else {
                continue;
            };
            let (l, r) = crate::audioedit::samples(&m, c, 0, *frames);
            let raw = crate::export::loudness(&l, &r, m.rate.max(1));
            if raw > -70.0 {
                measured.push((c.clone(), raw, crate::export::true_peak_db(&l, &r)));
            }
        }
        if measured.is_empty() {
            return self.message("Nothing to normalize (silent or no audio)", true);
        }
        let gain_of = |c: &Clip| match &c.data {
            ClipData::Audio { gain_db, .. } => *gain_db,
            _ => 0.0,
        };
        let (target, what) = match lufs {
            Some(t) => (t, format!("{t:.0} LUFS")),
            None => {
                let (c, raw, _) = &measured[0];
                let t = raw + gain_of(c);
                (t, format!("{t:.1} LUFS (the first clip)"))
            }
        };
        let mut over = 0;
        let ops: Vec<Op> = measured
            .iter()
            .map(|(c, raw, tp)| {
                let g = (target - raw).clamp(-60.0, 40.0);
                if tp + g > 0.0 {
                    over += 1;
                }
                let mut n = (**c).clone();
                if let ClipData::Audio { gain_db, .. } = &mut n.data {
                    *gain_db = (g * 10.0).round() / 10.0;
                }
                Op::SetClip { clip: n }
            })
            .collect();
        let n = ops.len();
        if self.apply(Op::Batch { ops }, None) {
            self.message(
                &format!(
                    "{n} clip{} to {what} (Ctrl+Z undoes it){}",
                    if n == 1 { "" } else { "s" },
                    if over > 0 {
                        format!(
                            "; {over} now peak over 0 dBFS: a lower target, or the master limiter"
                        )
                    } else {
                        String::new()
                    }
                ),
                false,
            );
        }
    }

    /// ANALYSE LOUDNESS on a worker thread: the answer is a status line.
    fn analyse_loudness(&mut self, what: crate::release::LoudWhat) {
        use crate::release::LoudWhat;
        self.flush_states();
        let (p, dir) = (self.project.clone(), self.dir.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("nirudaw-loudness".into())
            .spawn(move || {
                let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
                let line = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match what {
                    LoudWhat::Clips(ids) => {
                        let mut lines = Vec::new();
                        for id in ids {
                            let Some((_, c)) = p.find_clip(id) else {
                                continue;
                            };
                            let (
                                ClipData::Audio {
                                    frames, gain_db, ..
                                },
                                Some(take),
                            ) = (&c.data, c.audio())
                            else {
                                continue;
                            };
                            let Ok(m) = crate::engine::media::Media::open(&dir.join(&take.file))
                            else {
                                continue;
                            };
                            let (mut l, mut r) = crate::audioedit::samples(&m, c, 0, *frames);
                            let g = 10f32.powf(*gain_db / 20.0);
                            for x in l.iter_mut().chain(r.iter_mut()) {
                                *x *= g;
                            }
                            let name = if c.name.trim().is_empty() {
                                "CLIP".to_string()
                            } else {
                                c.name.clone()
                            };
                            lines.push(crate::release::measure(&l, &r, m.rate).line(&name));
                        }
                        if lines.is_empty() {
                            "LOUDNESS: no audio clip".to_string()
                        } else {
                            format!("LOUDNESS {}", lines.join(" | "))
                        }
                    }
                    LoudWhat::Track(id) => {
                        let name = p.track(id).map(|t| t.name.clone()).unwrap_or_default();
                        let end = p.end_beat(&tm);
                        let (l, r) = crate::export::render_range(&p, &dir, Some(id), 0.0, end);
                        format!(
                            "LOUDNESS {}",
                            crate::release::measure(&l, &r, p.sample_rate).line(&name)
                        )
                    }
                    LoudWhat::Range(a, b) => {
                        let (l, r) = crate::export::render_range(&p, &dir, None, a, b);
                        format!(
                            "LOUDNESS {}",
                            crate::release::measure(&l, &r, p.sample_rate).line("the range")
                        )
                    }
                }));
                let (text, error) = match line {
                    Ok(t) => (t, false),
                    Err(_) => ("ANALYSE LOUDNESS failed".to_string(), true),
                };
                let _ = tx.send(FromEngine::Message { text, error });
            })
            .ok();
        self.workers.push(rx);
    }

    /// RUN ALL of the export queue (or one recipe) on a worker thread.
    fn export_queue(&mut self, only: Option<usize>) {
        self.flush_states();
        let (p, dir) = (self.project.clone(), self.dir.clone());
        let (tx, rx) = mpsc::channel();
        let what = "Export queue";
        let live = self.live_renderer("Export queue");
        std::thread::Builder::new()
            .name("nirudaw-queue".into())
            .spawn(move || {
                if let Some(l) = live {
                    crate::export::set_live(Some(Box::new(l)));
                }
                let tx2 = tx.clone();
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut last = Instant::now();
                    let mut progress = |f: f32| {
                        if last.elapsed() > Duration::from_millis(100) {
                            last = Instant::now();
                            let _ = tx2.send(FromEngine::Progress {
                                what: what.into(),
                                done: f.min(0.999),
                            });
                        }
                    };
                    crate::export::run_queue(&p, &dir, only, &mut progress).map(|r| {
                        if let Some(check) = r.check.clone() {
                            let _ = tx2.send(FromEngine::ExportCheck { check });
                        }
                        r.message()
                    })
                }));
                let text = match run {
                    Ok(Ok(line)) => (line, false),
                    Ok(Err(e)) => (format!("{what}: {e}"), true),
                    Err(e) if crate::export::was_cancelled(&*e) => {
                        (format!("{what} cancelled"), false)
                    }
                    Err(_) => (format!("{what} failed"), true),
                };
                let _ = tx.send(FromEngine::Progress {
                    what: what.into(),
                    done: 1.0,
                });
                let _ = tx.send(FromEngine::Message {
                    text: text.0,
                    error: text.1,
                });
            })
            .ok();
        self.workers.push(rx);
    }

    /// A selection inside an audio clip normalized (now) or reversed (on
    /// a worker thread, into a new take of the selection's piece).
    /// A range edit on a selection across clips: NORMALIZE at once (each
    /// clip's piece to the target), the rendered ones on worker threads;
    /// one undo step for all.
    fn range_fxs(&mut self, sels: &[(u32, u64, u64)], fx: crate::audioedit::RangeFx) {
        use crate::audioedit::RangeFx;
        // 1.10.0 denoise: one noise is learned, from the clip clicked.
        if sels.len() == 1 || (fx == RangeFx::LearnNoise && !sels.is_empty()) {
            let (c, a, b) = sels[0];
            return self.range_fx(c, a, b, fx, None);
        }
        if fx == RangeFx::Normalize {
            let mut all = Vec::new();
            for &(id, f0, f1) in sels {
                all.extend(self.normalize_ops(id, f0, f1));
            }
            if !all.is_empty() && self.apply(Op::Batch { ops: all }, None) {
                self.message(&format!("{} clips normalized", sels.len()), false);
            }
            return;
        }
        self.fx_group = self.fx_group.wrapping_add(1).max(1);
        let g = (self.fx_group, sels.len());
        self.fx_groups.insert(g.0, (g.1, Vec::new()));
        for &(id, f0, f1) in sels {
            let n = self.clipfx_rx.len();
            self.range_fx(id, f0, f1, fx, Some(g));
            if self.clipfx_rx.len() == n {
                // Nothing to render for this one: the group waits for one less.
                self.range_fx_in(Some(g), Vec::new(), crate::clipfx::ClipFx::Reverse);
            }
        }
    }

    /// The ops that normalize frames f0..f1 of clip `id` (empty: nothing
    /// to do).
    fn normalize_ops(&mut self, id: u32, f0: u64, f1: u64) -> Vec<Op> {
        use crate::audioedit::{self as ae, RangeEdit};
        let Some((track, c)) = self
            .project
            .find_clip(id)
            .map(|(t, c)| (t.id, (**c).clone()))
        else {
            return Vec::new();
        };
        let (
            ClipData::Audio {
                frames, gain_db, ..
            },
            Some(take),
        ) = (&c.data, c.audio().cloned())
        else {
            return Vec::new();
        };
        let (f0, f1) = (f0.min(*frames), f1.min(*frames));
        let Ok(m) = crate::engine::media::Media::open(&self.dir.join(&take.file)) else {
            return Vec::new();
        };
        let peak = ae::peak(&m, &c, f0, f1);
        if f1 <= f0 || peak <= 1e-6 {
            return Vec::new();
        }
        let g = (crate::export::NORMALIZE_PEAK_DB - 20.0 * peak.log10()).clamp(-60.0, 40.0);
        let d = ((g - *gain_db) * 10.0).round() / 10.0;
        ae::range_ops(track, &c, f0, f1, RangeEdit::Gain(d), &self.tempo())
    }

    fn range_fx(
        &mut self,
        id: u32,
        f0: u64,
        f1: u64,
        fx: crate::audioedit::RangeFx,
        group: Option<(u32, usize)>,
    ) {
        use crate::audioedit::{self as ae, RangeEdit, RangeFx};
        let Some((track, c)) = self
            .project
            .find_clip(id)
            .map(|(t, c)| (t.id, (**c).clone()))
        else {
            return self.message("No such clip", true);
        };
        let (
            ClipData::Audio {
                frames, gain_db, ..
            },
            Some(take),
        ) = (&c.data, c.audio().cloned())
        else {
            return;
        };
        let (f0, f1) = (f0.min(*frames), f1.min(*frames));
        if f1 <= f0 {
            return self.message("Select some audio first", true);
        }
        match fx {
            // 1.10.0 denoise
            RangeFx::LearnNoise => {
                let piece = crate::model::AudioTake {
                    file: take.file.clone(),
                    src: take.src + ae::src_off(&c, f0),
                };
                let name = if c.name.is_empty() {
                    "a clip"
                } else {
                    c.name.as_str()
                };
                let p = match learn_noise(&self.dir, &piece, f1 - f0, name) {
                    Ok(p) => p,
                    Err(e) => return self.message(&format!("Learn noise: {e}"), true),
                };
                let (secs, db) = (p.secs, p.level_db());
                if self.apply(
                    Op::SetNoise {
                        profile: Some(Box::new(p)),
                    },
                    None,
                ) {
                    self.message(
                        &format!(
                            "Noise learned from {secs:.1} s ({db:.0} dBFS): DENOISE uses it on any clip (NOISE FROM: LEARNED)"
                        ),
                        false,
                    );
                }
            }
            RangeFx::Normalize => {
                let Ok(m) = crate::engine::media::Media::open(&self.dir.join(&take.file)) else {
                    return self.message("The clip's file is missing", true);
                };
                let peak = ae::peak(&m, &c, f0, f1);
                if peak <= 1e-6 {
                    return self.message("Nothing to normalize (silent)", true);
                }
                let g = (crate::export::NORMALIZE_PEAK_DB - 20.0 * peak.log10()).clamp(-60.0, 40.0);
                let d = ((g - *gain_db) * 10.0).round() / 10.0;
                let ops = ae::range_ops(track, &c, f0, f1, RangeEdit::Gain(d), &self.tempo());
                if !ops.is_empty() && self.apply(Op::Batch { ops }, None) {
                    self.message(&format!("Selection {d:+.1} dB"), false);
                }
            }
            RangeFx::Reverse
            | RangeFx::Pitch { .. }
            | RangeFx::Stretch { .. }
            | RangeFx::Texture { .. } => {
                // 1.10.0 texture: REVERSE REVERB's swell reaches back into
                // the clip before the selection (as far as the clip goes);
                // that part is rendered with it, the swell laid on it.
                let mut lead = Lead::default();
                let mut f0 = f0;
                if let RangeFx::Texture {
                    fx: crate::clipfx::ClipFx::RevVerb { secs, .. },
                } = fx
                {
                    let l = (secs.max(0.0) as f64 * self.project.sample_rate.max(1) as f64) as u64;
                    let back = l.min(f0).min(ae::src_off(&c, f0));
                    f0 -= back;
                    lead = Lead {
                        frames: back,
                        audio: true,
                    };
                }
                let off = ae::src_off(&c, f0);
                if let Some((l, _)) = ae::audio_loop(&c) {
                    if off + (f1 - f0) > l {
                        return self.message(
                            &format!("{}: select inside one repeat of the loop", fx.name()),
                            true,
                        );
                    }
                }
                let piece = crate::model::AudioTake {
                    file: take.file.clone(),
                    src: take.src + off,
                };
                let n = f1 - f0;
                let mut map: Option<TempoFit> = None;
                let cfx = match fx {
                    RangeFx::Pitch { semitones } => {
                        if semitones.abs() < 0.005 {
                            return self.message("Pitch: no change", false);
                        }
                        crate::clipfx::ClipFx::Transpose { semitones }
                    }
                    RangeFx::Stretch { from_bpm } => {
                        if !(20.0..=400.0).contains(&from_bpm) {
                            return self
                                .message("Stretch to tempo: a tempo from 20 to 400 BPM", true);
                        }
                        // As STRETCH TO TEMPO on a clip, from the range's
                        // start on the tempo map.
                        let tm = self.tempo();
                        let start = ae::beat_at(&c, f0, &tm);
                        let s0 = tm.beat_to_sample(start);
                        let per_beat = 60.0 / from_bpm as f64 * tm.rate;
                        let beats = n as f64 / per_beat;
                        let out_len =
                            (tm.beat_to_sample(start + beats) - s0).round().max(1.0) as usize;
                        map = Some(TempoFit {
                            out_len,
                            map: Box::new(move |o: f64| {
                                (tm.sample_to_beat(s0 + o) - start) * per_beat
                            }),
                        });
                        crate::clipfx::ClipFx::Tempo {
                            from_bpm,
                            ratio: (out_len as f64 / n.max(1) as f64) as f32,
                        }
                    }
                    // 1.10.0 texture
                    RangeFx::Texture { fx } => {
                        if !fx.is_texture() {
                            return self.message("Not a texture effect", true);
                        }
                        fx
                    }
                    _ => crate::clipfx::ClipFx::Reverse,
                };
                let dir = self.dir.clone();
                let (tx, rx) = mpsc::channel();
                let (ptx, prx) = mpsc::channel();
                let what = fx.name().to_string();
                let w2 = what.clone();
                std::thread::Builder::new()
                    .name("nirudaw-rangefx".into())
                    .spawn(move || {
                        let mut last = Instant::now();
                        let mut progress = |f: f32| {
                            if last.elapsed() > Duration::from_millis(100) {
                                last = Instant::now();
                                let _ = ptx.send(FromEngine::Progress {
                                    what: w2.clone(),
                                    done: f.min(0.999),
                                });
                            }
                        };
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            render_clip_fx(&dir, &piece, n, cfx, map, lead, false, &mut progress)
                        }))
                        .unwrap_or_else(|_| Err("the effect failed".into()));
                        let _ = ptx.send(FromEngine::Progress {
                            what: w2,
                            done: 1.0,
                        });
                        let _ = tx.send(ClipFxDone {
                            clip: id,
                            fx: cfx,
                            result,
                            range: Some((f0, f1)),
                            group,
                            lead: 0,
                        });
                    })
                    .ok();
                self.workers.push(prx);
                self.clipfx_rx.push(rx);
                self.message(&format!("{what} ..."), false);
            }
        }
    }

    /// The rendered selection in: the clip cut round it, the piece plays
    /// the new file (its old takes kept). One undo step.
    fn range_fx_ops(
        &mut self,
        c: &Clip,
        (f0, f1): (u64, u64),
        file: String,
        nf: u64,
        fx: crate::clipfx::ClipFx,
    ) -> Vec<Op> {
        use crate::audioedit as ae;
        let Some(track) = self.project.find_clip(c.id).map(|(t, _)| t.id) else {
            return Vec::new();
        };
        let tm = self.tempo();
        let [a, mid, b] = ae::pieces(c, f0, f1, &tm);
        let Some(mut m) = mid else {
            return Vec::new();
        };
        let mut b = b;
        if let ClipData::Audio {
            takes,
            looped,
            frames,
            ext,
            fade_in,
            fade_out,
            ..
        } = &mut m.data
        {
            // The gain envelope follows the audio backwards.
            if fx == crate::clipfx::ClipFx::Reverse {
                crate::model::mirror_env(&mut ext.env, *frames);
            }
            // A stretch: the piece is as long as its render, its fades
            // and envelope scaled, and the rest of the clip after it
            // (1.10.0 texture: VARISPEED, FREEZE, a delayed TAPE START).
            if (matches!(fx, crate::clipfx::ClipFx::Tempo { .. }) || fx.is_texture())
                && nf > 0
                && nf != *frames
            {
                let f = nf as f64 / (*frames).max(1) as f64;
                *fade_in = ((*fade_in as f64 * f) as u64).min(nf / 2);
                *fade_out = ((*fade_out as f64 * f) as u64).min(nf / 2);
                for p in ext.env.iter_mut() {
                    p.0 = (p.0 as f64 * f) as u64;
                }
                *frames = nf;
                if let Some(r) = b.as_mut() {
                    r.start = tm.sample_to_beat(tm.beat_to_sample(m.start) + nf as f64);
                }
            }
            if let Some((_, ph)) = looped.take() {
                // The piece plays straight through its old takes too.
                for t in takes.iter_mut() {
                    t.src += ph;
                }
            }
            takes.push(crate::model::AudioTake { file, src: 0 });
            m.take = takes.len() - 1;
        }
        m.comp.clear();
        let mut ops = Vec::new();
        for p in [a, Some(m), b].into_iter().flatten() {
            if p.id == 0 {
                ops.push(Op::AddClip { track, clip: p });
            } else {
                ops.push(Op::SetClip { clip: p });
            }
        }
        ops
    }

    // ------------------------------------------------------------ clip effects

    /// A clip effect into a new take of clip `id` (MIDI now, audio on a
    /// worker thread): one undo step when it is there.
    fn clip_fx(&mut self, id: u32, fx: crate::clipfx::ClipFx) {
        let Some(c) = self
            .project
            .tracks
            .iter()
            .find_map(|t| t.clip(id).map(|c| (**c).clone()))
        else {
            return self.message("No such clip", true);
        };
        match &c.data {
            ClipData::Midi { len, looped, .. } => {
                let Some(take) = c.midi().cloned() else {
                    return;
                };
                if matches!(fx, crate::clipfx::ClipFx::Tempo { .. }) {
                    return self.message("A MIDI clip follows the tempo already", false);
                }
                // 1.10.0 texture
                if !fx.for_midi() {
                    return self.message(&format!("{}: audio clips only", fx.name()), true);
                }
                let f = fx.length_factor();
                // A looped clip: the effect works on its source.
                let src = looped.unwrap_or(*len);
                let (nt, nsrc) = crate::clipfx::midi(fx, &take, src);
                let mut n = c.clone();
                if let ClipData::Midi { len, takes, looped } = &mut n.data {
                    *len *= f;
                    if looped.is_some() {
                        *looped = Some(nsrc);
                    }
                    takes.push(nt);
                    n.take = takes.len() - 1;
                }
                if self.apply(Op::SetClip { clip: n }, None) {
                    self.message(&format!("{}: a new take", fx.name()), false);
                }
            }
            ClipData::Audio { frames, takes, .. } => {
                let Some(take) = takes.get(c.take).or(takes.first()).cloned() else {
                    return;
                };
                let (frames, dir) = (*frames, self.dir.clone());
                // 1.10.0 texture: REVERSE REVERB's swell starts before the
                // clip, the clip moves that much earlier (not before the
                // project's start: there the swell is cut short).
                let mut lead = Lead::default();
                if let crate::clipfx::ClipFx::RevVerb { secs, .. } = fx {
                    let tm = self.tempo();
                    let l = (secs.max(0.0) as f64 * tm.rate) as u64;
                    let before = tm.beat_to_sample(c.start).max(0.0).floor() as u64;
                    lead = Lead {
                        frames: l.min(before),
                        audio: false,
                    };
                }
                let lead_frames = lead.frames;
                // STRETCH TO TEMPO follows the tempo map from the clip's
                // start: output sample o plays the input at the beat o is.
                let mut fx = fx;
                let mut map: Option<TempoFit> = None;
                if let crate::clipfx::ClipFx::Tempo { from_bpm, .. } = fx {
                    if !(20.0..=400.0).contains(&from_bpm) {
                        return self.message("Stretch to tempo: a tempo from 20 to 400 BPM", true);
                    }
                    let tm = self.tempo();
                    let rate = tm.rate;
                    let s0 = tm.beat_to_sample(c.start);
                    let per_beat = 60.0 / from_bpm as f64 * rate;
                    let beats = frames as f64 / per_beat;
                    let out_len =
                        (tm.beat_to_sample(c.start + beats) - s0).round().max(1.0) as usize;
                    let start = c.start;
                    fx = crate::clipfx::ClipFx::Tempo {
                        from_bpm,
                        ratio: (out_len as f64 / frames.max(1) as f64) as f32,
                    };
                    map = Some(TempoFit {
                        out_len,
                        map: Box::new(move |o: f64| (tm.sample_to_beat(s0 + o) - start) * per_beat),
                    });
                }
                let (tx, rx) = mpsc::channel();
                let (ptx, prx) = mpsc::channel();
                let what = fx.name();
                let w2 = what.clone();
                std::thread::Builder::new()
                    .name("nirudaw-clipfx".into())
                    .spawn(move || {
                        let mut last = Instant::now();
                        let mut progress = |f: f32| {
                            if last.elapsed() > Duration::from_millis(100) {
                                last = Instant::now();
                                let _ = ptx.send(FromEngine::Progress {
                                    what: w2.clone(),
                                    done: f.min(0.999),
                                });
                            }
                        };
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            render_clip_fx(&dir, &take, frames, fx, map, lead, true, &mut progress)
                        }))
                        .unwrap_or_else(|_| Err("the effect failed".into()));
                        let _ = ptx.send(FromEngine::Progress {
                            what: w2,
                            done: 1.0,
                        });
                        let _ = tx.send(ClipFxDone {
                            clip: id,
                            fx,
                            result,
                            range: None,
                            group: None,
                            lead: lead_frames,
                        });
                    })
                    .ok();
                self.workers.push(prx);
                self.clipfx_rx.push(rx);
                self.message(&format!("{what} ..."), false);
            }
        }
    }

    /// A rendered selection's ops in: applied (one undo step), or kept
    /// until the rest of its group is in.
    fn range_fx_in(
        &mut self,
        group: Option<(u32, usize)>,
        ops: Vec<Op>,
        fx: crate::clipfx::ClipFx,
    ) {
        let ops = match group {
            None => ops,
            Some((g, _)) => {
                let Some(e) = self.fx_groups.get_mut(&g) else {
                    return;
                };
                e.0 = e.0.saturating_sub(1);
                e.1.extend(ops);
                if e.0 > 0 {
                    return;
                }
                self.fx_groups.remove(&g).map(|e| e.1).unwrap_or_default()
            }
        };
        if !ops.is_empty() && self.apply(Op::Batch { ops }, None) {
            self.message(
                &format!("{}: the selection has a new take", fx.name()),
                false,
            );
        }
    }

    // 1.5.1 vocal
    /// A vocal tool (TAME ESSES, TAME PLOSIVES, REMOVE CLICKS, CLEAN
    /// VOCAL) on frames f0..f1 of audio clip `id`, rendered on a worker
    /// thread into a new take of that piece (the original file is never
    /// written); one undo step when it is in.
    fn vocal_fx(&mut self, id: u32, f0: u64, f1: u64, fx: crate::vocal::VocalFx) {
        let Some(c) = self.project.find_clip(id).map(|(_, c)| (**c).clone()) else {
            return self.message("No such clip", true);
        };
        let name = fx.name();
        let (ClipData::Audio { frames, .. }, Some(take)) = (&c.data, c.audio().cloned()) else {
            return self.message(&format!("{name}: an audio clip"), true);
        };
        if !c.comp.is_empty() || crate::audioedit::audio_loop(&c).is_some() {
            return self.message(
                &format!("{name}: flatten the comp or unloop the clip first (RENDER CLIP)"),
                true,
            );
        }
        if fx.is_empty() {
            return self.message(&format!("{name}: nothing to do"), false);
        }
        let (f0, f1) = (f0.min(*frames), f1.min(*frames));
        if f1 <= f0 {
            return self.message("Select some audio first", true);
        }
        let piece = crate::model::AudioTake {
            file: take.file.clone(),
            src: take.src + f0,
        };
        let n = f1 - f0;
        let dir = self.dir.clone();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        std::thread::Builder::new()
            .name("nirudaw-vocal".into())
            .spawn(move || {
                let mut last = Instant::now();
                let mut progress = |f: f32| {
                    if last.elapsed() > Duration::from_millis(100) {
                        last = Instant::now();
                        let _ = ptx.send(FromEngine::Progress {
                            what: name.to_string(),
                            done: f.min(0.999),
                        });
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    render_vocal(&dir, &piece, n, &fx, &mut progress)
                }))
                .unwrap_or_else(|_| Err("the tool failed".into()));
                let _ = ptx.send(FromEngine::Progress {
                    what: name.to_string(),
                    done: 1.0,
                });
                let _ = tx.send(VocalDone {
                    clip: id,
                    range: (f0, f1),
                    name,
                    result,
                });
            })
            .ok();
        self.workers.push(prx);
        self.vocal_rx.push(rx);
        self.message(&format!("{name} ..."), false);
    }

    /// Rendered vocal tools in: the clip's piece plays the new take.
    fn vocal_tick(&mut self) {
        let mut done = Vec::new();
        self.vocal_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            let (file, nf) = match r.result {
                Ok(x) => x,
                Err(e) => {
                    self.message(&format!("{}: {e}", r.name), true);
                    continue;
                }
            };
            let Some(c) = self.project.find_clip(r.clip).map(|(_, c)| (**c).clone()) else {
                continue;
            };
            if let Some(l) = &self.mirror.leader {
                l.media(&file);
            }
            self.broadcast(&FromEngine::Media { file: file.clone() });
            // The same length: neither mirrored nor stretched.
            let ops = self.range_fx_ops(
                &c,
                r.range,
                file,
                nf,
                crate::clipfx::ClipFx::Transpose { semitones: 0.0 },
            );
            if !ops.is_empty() && self.apply(Op::Batch { ops }, None) {
                self.message(&format!("{}: a new take", r.name), false);
            }
        }
    }

    fn clipfx_tick(&mut self) {
        let mut done = Vec::new();
        self.clipfx_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            let (file, nf) = match r.result {
                Ok(x) => x,
                Err(e) => {
                    self.message(&format!("{}: {e}", r.fx.name()), true);
                    self.range_fx_in(r.group, Vec::new(), r.fx);
                    continue;
                }
            };
            // The clip as it is now (it may have moved meanwhile).
            let Some(c) = self
                .project
                .tracks
                .iter()
                .find_map(|t| t.clip(r.clip).map(|c| (**c).clone()))
            else {
                continue;
            };
            if let Some(l) = &self.mirror.leader {
                l.media(&file);
            }
            self.broadcast(&FromEngine::Media { file: file.clone() });
            if let Some(range) = r.range {
                let ops = self.range_fx_ops(&c, range, file, nf, r.fx);
                self.range_fx_in(r.group, ops, r.fx);
                continue;
            }
            // 1.10.0 texture: the length the render says (FREEZE, a delayed
            // TAPE START), and REVERSE REVERB's swell before the clip.
            let lead = r.lead.min(nf);
            let f = if r.fx.is_texture() {
                let old = match &c.data {
                    ClipData::Audio { frames, .. } => *frames,
                    _ => 0,
                };
                (nf - lead) as f64 / old.max(1) as f64
            } else {
                r.fx.length_factor()
            };
            let mut n = c;
            if lead > 0 {
                let tm = self.tempo();
                let s0 = tm.beat_to_sample(n.start) - lead as f64;
                n.start = tm.sample_to_beat(s0.max(0.0)).max(0.0);
            }
            if let ClipData::Audio {
                frames,
                takes,
                fade_in,
                fade_out,
                ext,
                ..
            } = &mut n.data
            {
                *frames = nf;
                *fade_in = ((*fade_in as f64 * f) as u64).min(nf / 2);
                *fade_out = ((*fade_out as f64 * f) as u64).min(nf / 2);
                for p in ext.env.iter_mut() {
                    p.0 = (p.0 as f64 * f) as u64 + lead;
                }
                if r.fx == crate::clipfx::ClipFx::Reverse {
                    crate::model::mirror_env(&mut ext.env, nf);
                }
                takes.push(crate::model::AudioTake { file, src: 0 });
                n.take = takes.len() - 1;
            }
            if self.apply(Op::SetClip { clip: n }, None) {
                self.message(&format!("{}: a new take", r.fx.name()), false);
            }
        }
    }

    // ------------------------------------------------------------ align (1.5.1)

    /// Render the plans of an align tool into new takes on a worker
    /// thread (`align_tick` applies them, one undo step).
    // 1.6.2 snap
    /// GLUE or GLUE TO RANGE: MIDI at once, audio rendered on a worker
    /// thread; all tracks' changes in one undo step.
    fn glue(&mut self, ids: Vec<u32>, range: Option<(f64, f64, Vec<u32>)>) {
        let plans = match &range {
            None => crate::glue::plans_selected(&self.project, &ids),
            Some((b0, b1, tracks)) => crate::glue::plans_range(&self.project, tracks, *b0, *b1),
        };
        if plans.is_empty() {
            return self.message(
                if range.is_some() {
                    "Glue to range: no clips in the range"
                } else {
                    "Glue: select two or more clips on a track"
                },
                false,
            );
        }
        self.glue_plans(plans, "Glue");
    }

    /// EXTEND TO RANGE: the clip grows to b0..b1 (MIDI and audio growing
    /// to the right with no fade out: no render; else rendered).
    fn extend_clip(&mut self, id: u32, b0: f64, b1: f64) {
        let Some((track, c)) = self
            .project
            .find_clip(id)
            .map(|(t, c)| (t.id, (**c).clone()))
        else {
            return self.message("No such clip", true);
        };
        let tm = crate::tempo::TempoMap::new(&self.project.time, self.project.sample_rate);
        if let Some(n) = crate::glue::extend_plain(&c, b0, b1, &tm) {
            if n != c && self.apply(Op::SetClip { clip: n }, None) {
                self.message("Extended to the range", false);
            }
            return;
        }
        let end = clip_end(&c, &tm);
        let plan = crate::glue::Plan {
            track,
            remove: vec![id],
            keep: Vec::new(),
            start: b0.min(c.start),
            end: Some(b1.max(end)),
            midi: false,
            parts: vec![c],
        };
        self.glue_plans(vec![plan], "Extend to range");
    }

    fn glue_plans(&mut self, plans: Vec<crate::glue::Plan>, what: &str) {
        let tm = crate::tempo::TempoMap::new(&self.project.time, self.project.sample_rate);
        let (midi, audio): (Vec<_>, Vec<_>) = plans.into_iter().partition(|p| p.midi);
        let mut ops = Vec::new();
        for p in &midi {
            ops.extend(crate::glue::ops(p, crate::glue::midi_clip(p, &tm)));
        }
        if audio.is_empty() {
            if self.apply(Op::Batch { ops }, None) {
                self.message(&format!("{what}: {} clip(s) made", midi.len()), false);
            }
            return;
        }
        let dir = self.dir.clone();
        let project = self.project.clone();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let w = what.to_string();
        let w2 = w.clone();
        std::thread::Builder::new()
            .name("nirudaw-glue".into())
            .spawn(move || {
                let n = audio.len().max(1) as f32;
                let mut last = Instant::now();
                let mut media: HashMap<String, std::sync::Arc<crate::engine::media::Media>> =
                    HashMap::new();
                let mut results = Vec::new();
                for (k, plan) in audio.into_iter().enumerate() {
                    let mut progress = |f: f32| {
                        if last.elapsed() > Duration::from_millis(100) {
                            last = Instant::now();
                            let _ = ptx.send(FromEngine::Progress {
                                what: w2.clone(),
                                done: ((k as f32 + f) / n).min(0.999),
                            });
                        }
                    };
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mut media_of = |f: &str| {
                            if let Some(m) = media.get(f) {
                                return Some(m.clone());
                            }
                            let m = std::sync::Arc::new(
                                crate::engine::media::Media::open(&dir.join(f)).ok()?,
                            );
                            media.insert(f.to_string(), m.clone());
                            Some(m)
                        };
                        let (s0, ch) = crate::glue::render_audio(
                            &project,
                            &plan,
                            &mut media_of,
                            &mut progress,
                        )?;
                        let from = plan
                            .parts
                            .iter()
                            .find_map(|c| c.audio().map(|t| t.file.clone()))
                            .unwrap_or_else(|| "media/glue.wav".into());
                        let (file, len) =
                            write_take(&dir, &from, "glue", project.sample_rate, &ch)?;
                        Ok((s0, file, len))
                    }))
                    .unwrap_or_else(|_| Err("the render failed".into()));
                    results.push((plan, r));
                }
                let _ = ptx.send(FromEngine::Progress {
                    what: w2,
                    done: 1.0,
                });
                let _ = tx.send(GlueDone {
                    what: w,
                    ops,
                    midi: midi.len(),
                    results,
                });
            })
            .ok();
        self.workers.push(prx);
        self.glue_rx.push(rx);
        self.message(&format!("{what} ..."), false);
    }

    fn glue_tick(&mut self) {
        let mut done = Vec::new();
        self.glue_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        let tm = crate::tempo::TempoMap::new(&self.project.time, self.project.sample_rate);
        for d in done {
            let mut ops = d.ops;
            let mut made = d.midi;
            let mut err = None;
            for (plan, r) in d.results {
                match r {
                    Ok((s0, file, len)) => {
                        // Still there as planned (not edited meanwhile).
                        if plan
                            .remove
                            .iter()
                            .all(|id| self.project.find_clip(*id).is_some())
                        {
                            let start = tm.sample_to_beat(s0 as f64);
                            ops.extend(crate::glue::ops(
                                &plan,
                                crate::glue::audio_clip(&plan, file, len, start),
                            ));
                            made += 1;
                        }
                    }
                    Err(e) => err = Some(e),
                }
            }
            if let Some(e) = err {
                self.message(&format!("{}: {e}", d.what), true);
            }
            if !ops.is_empty() && self.apply(Op::Batch { ops }, None) {
                self.message(&format!("{}: {made} clip(s) made", d.what), false);
            }
        }
    }

    fn align_takes(&mut self, what: String, items: Vec<(u32, crate::align::Plan)>) {
        let mut jobs = Vec::new();
        for (id, plan) in items {
            let Some(c) = self
                .project
                .tracks
                .iter()
                .find_map(|t| t.clip(id).map(|c| (**c).clone()))
            else {
                continue;
            };
            let ClipData::Audio { frames, looped, .. } = &c.data else {
                continue;
            };
            if !c.comp.is_empty() || looped.is_some() {
                return self.message(
                    &format!("{what}: flatten the comp or unloop the clip first"),
                    true,
                );
            }
            let Some(take) = c.audio().cloned() else {
                continue;
            };
            jobs.push((id, take, *frames, plan));
        }
        if jobs.is_empty() {
            return self.message(&format!("{what}: nothing to move"), false);
        }
        let dir = self.dir.clone();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let w2 = what.clone();
        let w3 = what.clone();
        std::thread::Builder::new()
            .name("nirudaw-align".into())
            .spawn(move || {
                let n = jobs.len().max(1) as f32;
                let mut results = Vec::new();
                let mut last = Instant::now();
                for (k, (id, take, frames, plan)) in jobs.into_iter().enumerate() {
                    let mut progress = |f: f32| {
                        if last.elapsed() > Duration::from_millis(100) {
                            last = Instant::now();
                            let _ = ptx.send(FromEngine::Progress {
                                what: w2.clone(),
                                done: ((k as f32 + f) / n).min(0.999),
                            });
                        }
                    };
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render_align(&dir, &take, frames, &plan, &mut progress)
                    }))
                    .unwrap_or_else(|_| Err("the render failed".into()));
                    results.push((id, r));
                }
                let _ = ptx.send(FromEngine::Progress {
                    what: w2,
                    done: 1.0,
                });
                let _ = tx.send(AlignDone { what: w3, results });
            })
            .ok();
        self.workers.push(prx);
        self.align_rx.push(rx);
        self.message(&format!("{what} ..."), false);
    }

    fn align_tick(&mut self) {
        let mut done = Vec::new();
        self.align_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            let mut ops = Vec::new();
            let mut failed = None;
            for (id, res) in r.results {
                let take = match res {
                    Ok(t) => t,
                    Err(e) => {
                        failed = Some(e);
                        continue;
                    }
                };
                let Some(c) = self
                    .project
                    .tracks
                    .iter()
                    .find_map(|t| t.clip(id).map(|c| (**c).clone()))
                else {
                    continue;
                };
                if !c.comp.is_empty() {
                    continue;
                }
                if let Some(l) = &self.mirror.leader {
                    l.media(&take.file);
                }
                self.broadcast(&FromEngine::Media {
                    file: take.file.clone(),
                });
                let mut n = c;
                if let ClipData::Audio { takes, .. } = &mut n.data {
                    takes.push(take);
                    n.take = takes.len() - 1;
                    ops.push(Op::SetClip { clip: n });
                }
            }
            if let Some(e) = failed {
                self.message(&format!("{}: {e}", r.what), true);
                continue;
            }
            let k = ops.len();
            if k > 0 && self.apply(Op::Batch { ops }, None) {
                self.message(
                    &format!(
                        "{}: {} (the old take stays a take; Ctrl+Z undoes)",
                        r.what,
                        if k == 1 {
                            "a new take".to_string()
                        } else {
                            format!("new takes on {k} clips")
                        }
                    ),
                    false,
                );
            }
        }
    }

    // ------------------------------------------------------------ preset variation

    /// Nudge the sound parameters of slot `slot` (one undo step).
    fn vary_preset(&mut self, slot: u32, amount: f32, seed: u32) {
        self.flush_states();
        let Some(s) = self.project.slot(slot).cloned() else {
            return self.message("No such plugin", true);
        };
        let Some(e) = crate::plugins::find(&s.plugin) else {
            return self.message("Unknown plugin", true);
        };
        if !e.params.iter().any(crate::variation::eligible) {
            return self.message(&format!("{}: nothing to vary", e.name), true);
        }
        let amount = amount.clamp(0.01, 1.0);
        let state = e.with_values(&s.state, |v| {
            crate::variation::vary(e.params, v, amount, seed)
        });
        let (name, _) = crate::ui::presets::state_preset(&state);
        if self.apply(
            Op::SetPreset {
                id: slot,
                name: name.clone(),
                state,
            },
            None,
        ) {
            self.need_sync = true;
            self.message(
                &format!("{}: {name} varied {:.0}%", e.name, amount * 100.0),
                false,
            );
        }
    }

    // ------------------------------------------------------------ reference (Mix A/B)

    /// Load (decode on a thread of its own) or unload the reference.
    fn load_reference(&mut self, path: Option<PathBuf>) {
        self.ref_rx = None;
        let Some(path) = path else {
            self.host.send(Cmd::RefListen(false));
            self.host.send(Cmd::Reference(None));
            if self.reference.take().is_some() {
                self.message("Reference unloaded", false);
            }
            return;
        };
        let rate = self.audio.rate().max(8000);
        let (tx, rx) = mpsc::channel();
        self.ref_rx = Some(rx);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.message(&format!("Reference: reading {name} ..."), false);
        let _ = std::thread::Builder::new()
            .name("nirudaw-reference".into())
            .spawn(move || {
                let _ = tx.send(decode_reference(&path, rate, name));
            });
    }

    fn ref_listen(&mut self, on: bool) {
        let Some(r) = self.reference.as_mut() else {
            if on {
                self.message("No reference: drop a song file on Mix first", true);
            }
            return;
        };
        r.on = on;
        let m = if on {
            format!("REF: {} (loudness-matched)", r.name)
        } else {
            "MIX".to_string()
        };
        self.host.send(Cmd::RefListen(on));
        self.message(&m, false);
    }

    fn ref_tick(&mut self) {
        let got = match self.ref_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(r)) => Some(r),
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.ref_rx = None;
                None
            }
            _ => None,
        };
        if let Some(r) = got {
            self.ref_rx = None;
            match r {
                Ok(l) => {
                    let on = self.reference.as_ref().is_some_and(|r| r.on);
                    let mix = self.reference.as_ref().and_then(|r| r.mix);
                    self.host.send(Cmd::Reference(Some(l.clip)));
                    self.message(
                        &format!(
                            "Reference {} ({:.1} LUFS): REF in Mix or Ctrl+Alt+R for A/B",
                            l.name, l.lufs
                        ),
                        false,
                    );
                    self.reference = Some(RefState {
                        name: l.name,
                        lufs: l.lufs,
                        on,
                        gain_db: 0.0,
                        mix,
                        sent: false,
                    });
                }
                Err(e) => self.message(&format!("Reference: {e}"), true),
            }
        }
        let lufs_i = self.lufs_i;
        let Some(r) = self.reference.as_mut() else {
            return;
        };
        if lufs_i > -70.0 && lufs_i.is_finite() {
            r.mix = Some(lufs_i);
        }
        let target = r.mix.unwrap_or(REF_DEFAULT_LUFS);
        let g = (target - r.lufs).clamp(-40.0, 24.0);
        if !r.sent || (g - r.gain_db).abs() > 0.1 {
            r.gain_db = g;
            r.sent = true;
            self.host.send(Cmd::RefGain(10f32.powf(g / 20.0)));
        }
    }

    fn renders_tick(&mut self) {
        self.collect_bakes();
        let mut done = Vec::new();
        self.renders.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            match r.result {
                Ok((file, frames)) => match r.place {
                    Some((fx, clips, start)) => {
                        self.rendered_in_place(r.track, fx, clips, start, file, frames)
                    }
                    None => self.rendered(r.track, r.freeze, file, frames),
                },
                Err(e) => {
                    // 1.9.0 hw: a PRINT that did not make it leaves the
                    // insert as it was.
                    if self.hw.print.is_some_and(|(t, _)| t == r.track) {
                        self.hw.print = None;
                    }
                    self.message(&format!("Render: {e}"), true)
                }
            }
        }
    }

    /// A render is there: the new audio track (one undo step with what
    /// happens to the source).
    fn rendered(&mut self, track: u32, freeze: bool, file: String, frames: u64) {
        let Some(t) = self.project.track(track).cloned() else {
            return;
        };
        if let Some(l) = &self.mirror.leader {
            l.media(&file);
        }
        self.broadcast(&FromEngine::Media { file: file.clone() });
        let ops = render_ops(&self.project, &t, freeze, file, frames);
        let name = t.name.clone();
        if self.apply(Op::Batch { ops }, None) {
            self.message(
                &if freeze {
                    format!("{name} frozen: its render plays, its plugins sleep")
                } else {
                    format!("{name} rendered to a new audio track (the source is muted)")
                },
                false,
            );
        }
    }

    fn unfreeze(&mut self, track: u32) {
        let Some(t) = self.project.track(track).cloned() else {
            return;
        };
        let Some(fz) = t.frozen.clone() else {
            return self.message(&format!("{} is not frozen", t.name), true);
        };
        let ops = unfreeze_ops(&self.project, &t, &fz);
        if self.apply(Op::Batch { ops }, None) {
            self.message(&format!("{} thawed", t.name), false);
        }
    }

    fn import(&mut self, path: &Path, track: u32, beat: f64) {
        let rate = self.audio.rate();
        let rel = match crate::engine::media::import(&self.dir, path, rate) {
            Ok(r) => r,
            Err(e) => return self.message(&format!("Import: {e}"), true),
        };
        let frames = match Media::open(&self.dir.join(&rel)) {
            Ok(m) => m.frames,
            Err(e) => return self.message(&format!("Import: {e}"), true),
        };
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let clip = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: beat.max(0.0),
            name,
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: vec![AudioTake {
                    file: rel.clone(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        };
        if let Some(l) = &self.mirror.leader {
            l.media(&rel);
        }
        self.broadcast(&FromEngine::Media { file: rel });
        self.apply(Op::AddClip { track, clip }, None);
    }

    /// A standard MIDI file in: one undo step (new tracks, clips and,
    /// on a project with no clips yet, the file's tempo and meters).
    /// A part from another project (1.4.1): its audio files are copied
    /// into this project's media folder (a new name where one is taken by
    /// another file), then it goes in as one undo step.
    fn paste_section(&mut self, from: &std::path::Path, mut s: crate::arrange::Section, to: f64) {
        match copy_section_media(from, &self.dir, &mut s) {
            Ok(()) => {
                let name = s.name.clone();
                if self.apply(
                    Op::PasteSection {
                        section: Box::new(s),
                        to,
                    },
                    None,
                ) {
                    self.message(&format!("{name} pasted from the other project"), false);
                }
            }
            Err(e) => self.message(&format!("Paste {}: {e}", s.name), true),
        }
    }

    fn import_midi(&mut self, path: &Path, track: Option<u32>, beat: f64) {
        let smf = match std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| crate::smf::read(&b))
        {
            Ok(s) => s,
            Err(e) => return self.message(&format!("{}: {e}", path.display()), true),
        };
        let parts = smf.playing();
        if parts.is_empty() {
            return self.message(&format!("{}: no notes in it", path.display()), true);
        }
        let file_name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "MIDI".into());
        let empty = self.project.tracks.iter().all(|t| t.clips.is_empty());
        let mut ops = Vec::new();
        let mut took_time = false;
        if empty {
            if let Some(time) = smf.time().filter(|t| *t != self.project.time) {
                if self.project.time.mode == crate::model::TimeMode::Bars {
                    ops.push(Op::SetTime { time: time.clone() });
                    took_time = true;
                }
            }
        }
        let time = match ops.first() {
            Some(Op::SetTime { time }) => time.clone(),
            _ => self.project.time.clone(),
        };
        let tm = TempoMap::new(&time, self.host.rate as u32);
        let beat = beat.max(0.0);
        let target = track.and_then(|id| self.project.track(id)).cloned();
        let onto = target
            .as_ref()
            .filter(|t| t.kind == TrackKind::Instrument && t.frozen.is_none())
            .map(|t| t.id);
        // New tracks go after the target (or before the busses).
        let mut index = target
            .as_ref()
            .and_then(|t| self.project.track_index(t.id))
            .map(|i| i + 1);
        // New tracks are made on a copy first, to know their ids.
        let mut sim = self.project.clone();
        for op in &ops {
            let _ = crate::ops::apply(&mut sim, op);
        }
        let many = parts.len() > 1;
        for (k, part) in parts.iter().enumerate() {
            let end = part
                .events
                .iter()
                .map(|e| e.0)
                .fold(part.end, f64::max)
                .max(1e-3);
            let len = if tm.free {
                end.ceil().max(1.0)
            } else {
                (tm.next_bar_line(beat + end - 1e-6) - beat).max(1.0)
            };
            let take = midi_take(&part.events, len);
            if take.notes.is_empty() {
                continue;
            }
            let name: String = if !part.name.is_empty() {
                part.name.clone()
            } else if many {
                format!("{file_name} {}", k + 1)
            } else {
                file_name.clone()
            };
            let clip = Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: beat,
                name: name.clone(),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    len,
                    takes: vec![take],
                    looped: None,
                },
            };
            let id = match onto {
                Some(id) if k == 0 => id,
                _ => {
                    let drums = part.channels() == [9]
                        && crate::plugins::find("nirudrums").is_some_and(|e| e.instrument());
                    let tname: String = name.to_uppercase().chars().take(24).collect();
                    let add = Op::AddTrack {
                        kind: TrackKind::Instrument,
                        name: tname,
                        plugin: Some(if drums { "nirudrums" } else { "nirusynth" }.into()),
                        index,
                    };
                    let before: Vec<u32> = sim.tracks.iter().map(|t| t.id).collect();
                    if crate::ops::apply(&mut sim, &add).is_err() {
                        continue;
                    }
                    let Some(id) = sim
                        .tracks
                        .iter()
                        .map(|t| t.id)
                        .find(|id| !before.contains(id))
                    else {
                        continue;
                    };
                    ops.push(add);
                    index = index.map(|i| i + 1);
                    id
                }
            };
            let add = Op::AddClip { track: id, clip };
            if crate::ops::apply(&mut sim, &add).is_ok() {
                ops.push(add);
            }
        }
        let n = ops
            .iter()
            .filter(|o| matches!(o, Op::AddClip { .. }))
            .count();
        if n == 0 {
            return self.message(&format!("{}: no notes in it", path.display()), true);
        }
        if self.apply(Op::Batch { ops }, None) {
            self.need_sync = true;
            let mut text = format!(
                "{}: {n} {} imported",
                file_name,
                if n == 1 { "clip" } else { "clips" }
            );
            if took_time {
                text.push_str(", with its tempo and meter");
            }
            self.message(&text, false);
        }
    }

    /// EXPORT AS MIDI FILE (clips) or the project's MIDI (`clips` empty):
    /// a .mid in the project's export folder.
    fn export_midi(&mut self, clips: &[u32]) {
        let bytes = if clips.is_empty() {
            crate::smf::write_project(&self.project)
        } else {
            crate::smf::write_clips(&self.project, clips)
        };
        let Some(bytes) = bytes else {
            return self.message("No MIDI clips to export", true);
        };
        let dir = self.dir.join("export");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.message(&format!("{}: {e}", dir.display()), true);
        }
        let base = if clips.is_empty() {
            self.project.name.clone()
        } else {
            let first = clips
                .iter()
                .find_map(|id| self.project.find_clip(*id))
                .map(|(t, c)| {
                    if c.name.is_empty() {
                        t.name.clone()
                    } else {
                        c.name.clone()
                    }
                })
                .unwrap_or_default();
            format!("{} - {first}", self.project.name)
        };
        let path = crate::smf::free_name(&dir, &base);
        match std::fs::write(&path, bytes) {
            Ok(()) => {
                let shown = path
                    .strip_prefix(&self.dir)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                self.message(&format!("MIDI file written: {shown}"), false);
            }
            Err(e) => self.message(&format!("{}: {e}", path.display()), true),
        }
    }

    /// Export (Some) or the REAPER project (None) on a worker thread; the
    /// live sound plays on.
    fn export(&mut self, spec: Option<ExportSpec>, job: Option<crate::ipc::TrackJob>) {
        self.flush_states();
        // The artist typed is remembered; none given: the remembered one.
        let spec = spec.map(|mut s| {
            match s.artist.as_ref().map(|a| a.trim().to_string()) {
                Some(a) if a != self.settings.artist => {
                    self.settings.artist = a;
                    if let Err(e) = self.settings.save() {
                        eprintln!("nirudaw engine: settings: {e}");
                    }
                    let m = self.bindings_msg();
                    self.broadcast(&m);
                }
                Some(_) => {}
                None => s.artist = Some(self.settings.artist.clone()),
            }
            s
        });
        let (p, dir) = (self.project.clone(), self.dir.clone());
        let at = self.beat_now();
        let (tx, rx) = mpsc::channel();
        let what = if spec.is_some() {
            "Export"
        } else {
            "REAPER project"
        };
        // 1.9.0 hw: through the hardware in real time when an insert plays.
        let live = spec.as_ref().and_then(|_| self.live_renderer("Export"));
        let what = if live.is_some() {
            "Export (real time)"
        } else {
            what
        };
        std::thread::Builder::new()
            .name("nirudaw-export".into())
            .spawn(move || {
                if let Some(l) = live {
                    crate::export::set_live(Some(Box::new(l)));
                }
                let tx2 = tx.clone();
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &spec {
                    Some(s) => {
                        let mut last = Instant::now();
                        let mut progress = |f: f32| {
                            if last.elapsed() > Duration::from_millis(100) {
                                last = Instant::now();
                                let _ = tx2.send(FromEngine::Progress {
                                    what: what.into(),
                                    done: f.min(0.999),
                                });
                            }
                        };
                        match &job {
                            Some(j) => {
                                crate::export::export_tracks(&p, &dir, s, j, at, &mut progress)
                            }
                            None => crate::export::export_report(&p, &dir, s, &mut progress),
                        }
                        .map(|r| {
                            // 1.11.0 export: the RELEASE CHECK of the files.
                            if let Some(check) = r.check.clone() {
                                let _ = tx2.send(FromEngine::ExportCheck { check });
                            }
                            r.message()
                        })
                    }
                    None => crate::rpp::write(&p, &dir).map(|f| {
                        format!("{what}: {}", f.strip_prefix(&dir).unwrap_or(&f).display())
                    }),
                }));
                let text = match run {
                    Ok(Ok(line)) => (line, false),
                    Ok(Err(e)) => (format!("{what}: {e}"), true),
                    Err(e) if crate::export::was_cancelled(&*e) => {
                        (format!("{what} cancelled"), false)
                    }
                    Err(_) => (format!("{what} failed"), true),
                };
                let _ = tx.send(FromEngine::Progress {
                    what: what.into(),
                    done: 1.0,
                });
                let _ = tx.send(FromEngine::Message {
                    text: text.0,
                    error: text.1,
                });
            })
            .ok();
        self.workers.push(rx);
    }

    // 1.11.0 export
    /// RELEASE CHECK before export on a worker thread: render what `spec`
    /// would write and measure it (nothing is written).
    fn export_check(&mut self, spec: ExportSpec) {
        self.flush_states();
        let (p, dir) = (self.project.clone(), self.dir.clone());
        let (tx, rx) = mpsc::channel();
        let what = "Release check";
        let live = self.live_renderer("Release check");
        std::thread::Builder::new()
            .name("nirudaw-check".into())
            .spawn(move || {
                if let Some(l) = live {
                    crate::export::set_live(Some(Box::new(l)));
                }
                let tx2 = tx.clone();
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut last = Instant::now();
                    let mut progress = |f: f32| {
                        if last.elapsed() > Duration::from_millis(100) {
                            last = Instant::now();
                            let _ = tx2.send(FromEngine::Progress {
                                what: what.into(),
                                done: f.min(0.999),
                            });
                        }
                    };
                    crate::export::check_only(&p, &dir, &spec, &mut progress)
                }));
                let text = match run {
                    Ok(Ok(check)) => {
                        let n = check.warnings.len()
                            + check.files.iter().map(|f| f.warnings.len()).sum::<usize>();
                        let _ = tx.send(FromEngine::ExportCheck { check });
                        match n {
                            0 => ("Release check: no warnings".to_string(), false),
                            1 => ("Release check: 1 warning".to_string(), false),
                            n => (format!("Release check: {n} warnings"), false),
                        }
                    }
                    Ok(Err(e)) => (format!("{what}: {e}"), true),
                    Err(e) if crate::export::was_cancelled(&*e) => {
                        (format!("{what} cancelled"), false)
                    }
                    Err(_) => (format!("{what} failed"), true),
                };
                let _ = tx.send(FromEngine::Progress {
                    what: what.into(),
                    done: 1.0,
                });
                let _ = tx.send(FromEngine::Message {
                    text: text.0,
                    error: text.1,
                });
            })
            .ok();
        self.workers.push(rx);
    }

    fn measure(&mut self, out: u32, input: u32) {
        let Some(o) = self.audio.out.as_ref() else {
            return self.message("No audio device to measure", true);
        };
        if self.audio.measuring.is_some() {
            return;
        }
        if input as usize >= o.inputs().len() {
            return self.message("No such input", true);
        }
        let old_cue = self.audio.profile.as_ref().and_then(|p| p.cue);
        let to = match out {
            0 | 1 => out as usize,
            n => {
                if !o.set_cue(Some((n, n))) {
                    return self.message("No such output", true);
                }
                2
            }
        };
        let m = Box::new(Measure {
            m: Measurer::new(o.rate()),
            out: to,
            input: input as usize,
        });
        self.stop();
        if self.audio.meas_tx.push(m).is_err() {
            return self.message("A measurement runs already", true);
        }
        self.audio.measuring = Some((out, old_cue));
        self.message("Measuring the round trip...", false);
    }

    fn measure_done(&mut self) {
        let Some(m) = self.audio.meas_back.pop() else {
            return;
        };
        let (out, cue) = self.audio.measuring.take().unwrap_or((0, None));
        if out > 1 {
            if let Some(o) = self.audio.out.as_ref() {
                o.set_cue(cue);
            }
        }
        match m.m.result() {
            Some(f) => {
                if let Some(p) = self.audio.profile.as_mut() {
                    p.latency = Some(f);
                }
                self.remember_profile();
                let ms = f as f64 * 1000.0 / self.audio.rate().max(1) as f64;
                self.message(&format!("Round trip {f} frames ({ms:.1} ms)"), false);
            }
            None => self.message(
                "No clear click came back: connect the output to the input with a cable",
                true,
            ),
        }
    }

    // ------------------------------------------------------------ the loop

    fn accept(&mut self, l: &UnixListener) {
        while let Ok((s, _)) = l.accept() {
            if s.set_nonblocking(true).is_err() {
                continue;
            }
            let id = self.next_client;
            self.next_client += 1;
            self.clients.push(Client {
                s,
                f: Framer::default(),
                out: Vec::new(),
                id,
                hello: false,
                bye: false,
                dead: false,
            });
        }
    }

    fn read_clients(&mut self) {
        let mut msgs: Vec<(u64, ToEngine)> = Vec::new();
        for c in self.clients.iter_mut() {
            if c.f.fill(&mut c.s).is_err() {
                c.dead = true;
            }
            while let Some(m) = c.f.next::<ToEngine>() {
                match m {
                    Ok(m) => msgs.push((c.id, m)),
                    Err(_) => {
                        c.dead = true;
                        break;
                    }
                }
            }
        }
        for (id, m) in msgs {
            self.handle(id, m);
        }
        // Clients that went away.
        let mut gone = Vec::new();
        self.clients.retain(|c| {
            if c.dead {
                gone.push((c.id, c.bye));
                false
            } else {
                true
            }
        });
        for (id, bye) in gone {
            if self.main_ui == Some(id) {
                self.main_ui = self.clients.iter().find(|c| c.hello).map(|c| c.id);
                if !bye && self.main_ui.is_none() && !self.quit {
                    self.respawn_at = Some(Instant::now() + Duration::from_secs(1));
                }
            }
        }
    }

    fn respawn(&mut self) {
        let Some(at) = self.respawn_at else { return };
        if Instant::now() < at || self.main_ui.is_some() {
            if self.main_ui.is_some() {
                self.respawn_at = None;
            }
            return;
        }
        self.respawn_at = None;
        if std::env::var("NIRUDAW_NO_RESPAWN").as_deref() == Ok("1") {
            return;
        }
        let now = Instant::now();
        while self
            .respawns
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            self.respawns.pop_front();
        }
        if self.respawns.len() >= 5 {
            eprintln!(
                "nirudaw engine: the UI crashed five times in a minute; not starting it again"
            );
            return;
        }
        self.respawns.push_back(now);
        use std::os::unix::process::CommandExt;
        let mut cmd = match std::env::var("NIRUDAW_UI_CMD") {
            Ok(c) if !c.is_empty() => {
                let mut x = std::process::Command::new("sh");
                x.arg("-c").arg(c);
                x
            }
            _ => match std::env::current_exe() {
                Ok(p) => std::process::Command::new(p),
                Err(_) => return,
            },
        };
        cmd.stdin(std::process::Stdio::null()).process_group(0);
        match cmd.spawn() {
            Ok(c) => {
                eprintln!("nirudaw engine: the UI went away; started it again");
                self.children.push(c);
            }
            Err(e) => eprintln!("nirudaw engine: cannot start the UI: {e}"),
        }
    }

    fn drain_events(&mut self) {
        while let Some(e) = self.host.events.pop() {
            match e {
                Event::Midi {
                    data,
                    sample,
                    playing,
                    port,
                    time_ns,
                } => self.midi_event(data, sample, playing, port, time_ns),
                Event::RecordStarted { sample } => {
                    if let Some(r) = self.rec.as_mut() {
                        r.started = true;
                        r.start = sample;
                    }
                    self.journal_geom();
                }
                Event::Looped { frames } => {
                    if let Some(r) = self.rec.as_mut() {
                        r.looped.push(frames);
                    }
                    self.journal_geom();
                }
                Event::Punch { sample, on } => {
                    if let Some(r) = self.rec.as_mut() {
                        let pass = r.looped.len();
                        r.punches.push((sample, on, pass));
                    }
                }
                Event::Part { .. } => {}
                Event::Stopped { .. } => {
                    if let Some(r) = self.rec.as_mut() {
                        r.stopping = true;
                    }
                    self.clock_update();
                }
                Event::Hop(h) => {
                    if self.hops.len() < 36_000 {
                        self.hops.push(h);
                    }
                }
                Event::None => {}
            }
        }
    }

    /// NIRUVAULT's answers: a project that waited for the vault is loaded
    /// now; a newer version fetched for the project already loaded is
    /// loaded again when nothing was changed or played meanwhile.
    fn vault_tick(&mut self) {
        if let Some(a) = self.vault_open.as_ref().and_then(|p| p.poll()) {
            if let Some(p) = self.vault_open.take() {
                match project::load(&p.dir, p.autosave) {
                    Ok(proj) => {
                        if let Some(old) = self.vault_dir.take() {
                            crate::vault::notify("close", &old);
                        }
                        self.vault_dir = Some(p.dir.clone());
                        self.vault_after = None;
                        self.set_project(proj, p.dir);
                    }
                    Err(e) => {
                        crate::vault::notify("close", &p.dir);
                        self.message(&e, true);
                    }
                }
                if let Some((t, warn)) = a.text() {
                    self.message(&t, warn);
                }
            }
        }
        let after = match self.vault_after.as_ref().map(|(_, rx)| rx.try_recv()) {
            Some(Ok(a)) => Some(a),
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.vault_after = None;
                None
            }
            _ => None,
        };
        if let Some(a) = after {
            let (dir, _) = self.vault_after.take().expect("answer");
            if a.action == "pulled"
                && dir == self.dir
                && !self.dirty
                && self.rec.is_none()
                && self.live_rec.is_none()
                && !self.playing()
            {
                match project::load(&dir, false) {
                    Ok(p) => self.set_project(p, dir),
                    Err(e) => self.message(&format!("NIRUVAULT: {e}"), true),
                }
            } else if a.action == "pulled" {
                self.message(
                    "NIRUVAULT fetched a newer version: open the project again to load it",
                    true,
                );
                return;
            }
            if let Some((t, warn)) = a.text() {
                self.message(&t, warn);
            }
        }
    }

    fn housekeeping(&mut self) {
        self.vault_tick();
        self.buffer_tick(); // 1.16.1 buffer
        self.rate_tick(); // 1.17 rate
        self.update_ports();
        self.clock_in_tick();
        self.clock_map_tick();
        self.retro_tick();
        self.tuner_tick();
        self.soundcheck_tick();
        self.disk_tick();
        self.drain_events();
        self.punch_tick();
        self.finish_records(false);
        self.measure_done();
        self.assist_tick();
        if let Some(rx) = &self.audition_rx {
            match rx.try_recv() {
                Ok(c) => {
                    self.audition_rx = None;
                    if let Some(c) = c {
                        // 1.19 browse: a synced loop waits for the next bar.
                        if self.preview_sync.take().is_some() {
                            self.preview_opts.wait = self.next_bar_wait();
                            self.host.send(Cmd::PreviewOpts(self.preview_opts));
                        }
                        self.host.send(Cmd::Preview(Some(Box::new(c))));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.audition_rx = None,
                Err(_) => {}
            }
        }
        self.poll_states();
        self.auto_tick();
        self.mirror_tick();
        // 1.7.0 timing: a plugin's latency changed after it was made (a
        // NIRURIG capture loaded): compensated at a safe point, while the
        // transport is stopped (a jump in the delays while playing would
        // click).
        // 1.9.0 hw: and while playing (the delays crossfade at a block
        // boundary, `rt::PDC_XF`); never while recording (the takes are
        // placed by the delay they started with).
        self.hw_tick();
        if self.host.latency_moved && self.rec.is_none() && !self.live_busy() {
            self.host.latency_moved = false;
            self.need_sync = true;
        }
        if self.need_sync && !self.live_busy() {
            self.need_sync = false;
            self.host.sync(&self.project, &self.dir);
        }
        self.host.flush();
        // Worker results.
        let mut out = Vec::new();
        self.workers.retain(|rx| loop {
            match rx.try_recv() {
                Ok(m) => out.push(m),
                Err(mpsc::TryRecvError::Empty) => break true,
                Err(mpsc::TryRecvError::Disconnected) => break false,
            }
        });
        for m in out {
            self.broadcast(&m);
        }
        self.setlist_tick();
        self.editors_tick();
        self.load_tick(); // 1.17 load
        self.renders_tick();
        self.imports_tick(); // 1.11.0 proj
        self.clipfx_tick();
        self.align_tick();
        self.warp_tick(); // 1.10.0 quant
        self.glue_tick();
        self.vocal_tick();
        self.trigger_tick(); // 1.13.0 trigger
        self.inst_tick();
        self.ref_tick();
        self.test_tick();
        self.loopback_tick();
        // Short notes that are over.
        if !self.note_offs.is_empty() {
            let now = Instant::now();
            let mut offs = Vec::new();
            self.note_offs.retain(|(t, k, _, track)| {
                if *t <= now {
                    offs.push((*k, *track));
                    false
                } else {
                    true
                }
            });
            for (k, track) in offs {
                self.host.send(midi_cmd(track, [0x80, k, 0]));
            }
        }
        if !self.notes_out.is_empty() {
            let notes = std::mem::take(&mut self.notes_out);
            self.broadcast(&FromEngine::NotesIn { notes });
        }
        self.children
            .retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_))));
        // Autosave a while after the first unsaved change.
        if let Some(t) = self.changed_at {
            if self.dirty
                && self.autosaved != self.version
                && t.elapsed() >= env_secs("NIRUDAW_AUTOSAVE", 60)
            {
                self.flush_states();
                match project::autosave(&self.dir, &self.project) {
                    Ok(()) => {
                        self.autosaved = self.version;
                        self.changed_at = Some(Instant::now());
                        // A browsable version, at most one per two minutes.
                        let every = env_secs("NIRUDAW_VERSION_SECS", project::VERSION_EVERY_S);
                        if self.versioned.is_none_or(|t| t.elapsed() >= every) {
                            if let Ok(text) = serde_json::to_vec(&self.project) {
                                match project::write_version(&self.dir, &text, project::now_secs())
                                {
                                    Ok(_) => self.versioned = Some(Instant::now()),
                                    Err(e) => self.message(&format!("Version: {e}"), true),
                                }
                            }
                        }
                    }
                    Err(e) => self.message(&format!("Autosave: {e}"), true),
                }
            }
        }
        self.respawn();
        if self.main_ui.is_some() || self.playing() {
            self.idle_since = Instant::now();
        }
        if self.idle_since.elapsed() >= env_secs("NIRUDAW_IDLE_EXIT", 600) {
            eprintln!(
                "nirudaw engine: no UI and nothing playing; saving the autosave and stopping"
            );
            self.quit = true;
        }
        if let Some(o) = self.audio.out.as_ref() {
            if !o.alive() && !self.audio.line.starts_with("lost") {
                self.audio.line = format!("lost {}: the device went away", self.audio.line);
            }
        }
        self.send_status(None);
    }

    /// Autosave (when there are unsaved changes) and stop the sound.
    /// 1.16.2 quit fix: no slice goes to the worker threads any more;
    /// waits (briefly) for the audio thread to run a block on its own.
    fn workers_off(&mut self) {
        let st = self.host.status.clone();
        st.workers_off.store(true, Ordering::SeqCst);
        if self.audio.out.is_none() {
            return;
        }
        let b0 = st.blocks.load(Ordering::Relaxed);
        let t = Instant::now();
        while st.blocks.load(Ordering::Relaxed) < b0 + 2 && t.elapsed() < Duration::from_millis(300)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn shutdown(&mut self) {
        if self.rec.is_some() {
            self.stop();
            std::thread::sleep(Duration::from_millis(100));
            self.drain_events();
            self.finish_records(true);
        }
        if self.live_rec.is_some() {
            self.host.send(Cmd::LiveRecordStop);
            std::thread::sleep(Duration::from_millis(100));
            self.finish_records(true);
        }
        self.flush_states();
        // 1.12.1 quit: SAVE AND QUIT and the session ending save the
        // project (NIRUVAULT hears it as a save); else, or when the save
        // fails, the autosave keeps the changes.
        let mut saved = false;
        if self.save_on_quit && self.dirty {
            match project::save(&self.dir, &self.project) {
                Ok(()) => {
                    saved = true;
                    self.dirty = false;
                    crate::recjournal::saved_later(&self.dir);
                    crate::vault::notify("saved", &self.dir);
                    eprintln!(
                        "nirudaw engine: saved {} ({}) before stopping",
                        self.project.name,
                        self.dir.display()
                    );
                }
                Err(e) => eprintln!("nirudaw engine: save on quit: {e}; writing the autosave"),
            }
        }
        if self.dirty && !saved {
            if let Err(e) = project::autosave(&self.dir, &self.project) {
                eprintln!("nirudaw engine: autosave: {e}");
            }
        }
        // 1.20 recover: the record journal is on the disk before exit.
        crate::recjournal::flush();
        self.editors.clear();
        self.clock = None;
        // 1.16.2 quit fix: the workers leave the audio thread first (one
        // thread does the last blocks), then the device closes, with a
        // watchdog: an engine that cannot close it still exits. Studio
        // mode gets its size back after the close (1.16.1 asked for it
        // first, and the graph changed size under a running callback).
        self.workers_off();
        let studio = self.buf.via_studio;
        let dog = crate::quitsig::Watchdog::arm(
            quit_limit(QUIT_CLOSE_SECS),
            "closing the audio device",
            move || {
                if studio {
                    release_studio_now();
                }
                rate_engine::let_go_now();
            },
        );
        if std::env::var_os("NIRUDAW_TEST_QUIT_HANG").is_some() {
            // Tests: a device that never closes.
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        self.audio.out = None;
        drop(dog);
        // 1.16.1 buffer: studio mode gets its own size back.
        self.buffer_release();
        // 1.17 rate: and PipeWire its rate, when FIX RATE forced it.
        rate_engine::let_go_now();
        // The project is no longer open here (the vault lifts the lock).
        if let Some(d) = self.vault_dir.take() {
            crate::vault::notify("close", &d);
        }
    }
}

/// Meter values under -80 dBFS show as nothing (no status for noise).
fn floor(v: f32) -> f32 {
    if v < 1e-4 {
        0.0
    } else {
        v
    }
}

/// The clip of one audio recording (latency compensated by `d`; loop
/// passes as takes; trimmed to the punch range).
/// The memory all retro rings may use at once (bytes; two sets live
/// while a capture is written).
const RETRO_BUDGET: usize = 1 << 30;

/// A retro capture waiting for its rings.
struct RetroReq {
    /// (track id, input index in the rings, name).
    tracks: Vec<(u32, usize, String)>,
    tm: TempoMap,
    /// The round trip: input frames heard at timeline sample `pos - d`.
    d: i64,
    playhead: i64,
    dir: PathBuf,
    rate: u32,
    stamp: String,
}

/// (track, clip, file) per track that had sound, or why nothing was
/// written.
type RetroDone = Result<Vec<(u32, Clip, String)>, String>;

/// Where frame `f` of the rings was played: the mark before it.
fn retro_mark(
    marks: &[crate::engine::rt::RetroMark],
    f: u64,
) -> Option<crate::engine::rt::RetroMark> {
    marks.iter().rev().find(|m| m.at <= f).copied()
}

/// On a worker thread: the sound in the rings of each track (from the
/// first to the last frame over -54 dBFS, a little air either side) as a
/// file, and the clip that places it where it was played: the last run
/// of the transport that holds sound, or the play position when the
/// transport stood still.
fn write_retro(r: &crate::engine::rt::Retro, q: &RetroReq) -> RetroDone {
    const FLOOR: f32 = 0.002;
    let marks = r.marks();
    let rate = q.rate.max(1) as u64;
    let mut out = Vec::new();
    let mut done: Vec<(usize, u64, u64, String)> = Vec::new();
    for (track, k, name) in &q.tracks {
        let (l, rr) = r.read(*k, r.oldest(), r.written);
        let base = r.oldest();
        let loud = |i: usize| l[i].abs() > FLOOR || rr.get(i).is_some_and(|x| x.abs() > FLOOR);
        let Some(first) = (0..l.len()).find(|&i| loud(i)) else {
            continue;
        };
        let last = (0..l.len()).rev().find(|&i| loud(i)).unwrap_or(first);
        let mut s0 = base + (first as u64).saturating_sub(rate / 4);
        let mut s1 = (base + last as u64 + rate / 2).min(r.written);
        // Where it was played: the run of the transport that holds the
        // end of the sound, if it played.
        let at_end = retro_mark(&marks, s1.saturating_sub(1));
        let run = marks
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, m)| m.playing && m.at < s1)
            .find(|(i, m)| {
                let end = marks.get(i + 1).map(|n| n.at).unwrap_or(r.written);
                end > s0 && m.at < end
            })
            .map(|(i, m)| (*m, marks.get(i + 1).map(|n| n.at).unwrap_or(r.written)));
        let start = match (at_end, run) {
            (_, Some((m, end))) => {
                s0 = s0.max(m.at);
                s1 = s1.min(end);
                m.pos + (s0 - m.at) as i64 - q.d
            }
            _ => q.playhead,
        };
        if s1 <= s0 {
            continue;
        }
        // Before the project's start: that part is cut.
        if start < 0 {
            s0 += (-start) as u64;
            if s1 <= s0 {
                continue;
            }
        }
        let start = start.max(0);
        // One file per input and range (two tracks on one input share it).
        let rel = match done.iter().find(|d| d.0 == *k && d.1 == s0 && d.2 == s1) {
            Some(d) => d.3.clone(),
            None => {
                let base = crate::project::folder_name(name).replace(' ', "-");
                let mut rel = format!("media/{base}-RETRO-{}.wav", q.stamp);
                let mut n = 2;
                while q.dir.join(&rel).exists() {
                    rel = format!("media/{base}-RETRO-{}-{n}.wav", q.stamp);
                    n += 1;
                }
                let (a, b) = r.read(*k, s0, s1);
                let path = q.dir.join(&rel);
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let chans: Vec<&[f32]> = if b.is_empty() { vec![&a] } else { vec![&a, &b] };
                crate::engine::media::write_wav_f32(&path, q.rate, &chans)?;
                let _ = crate::engine::media::Peaks::for_file(&path);
                done.push((*k, s0, s1, rel.clone()));
                rel
            }
        };
        let fade = (rate / 200).min((s1 - s0) / 4);
        out.push((
            *track,
            Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: q.tm.sample_to_beat(start as f64),
                name: "retro".into(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames: s1 - s0,
                    takes: vec![AudioTake {
                        file: rel.clone(),
                        src: 0,
                    }],
                    fade_in: fade,
                    fade_out: fade,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            },
            rel,
        ));
    }
    Ok(out)
}

fn audio_clip(
    tm: &TempoMap,
    rel: &str,
    n: u64,
    r: &Recording,
    d: i64,
    take_each: bool,
) -> Option<Clip> {
    // 1.20 recover: the same clip a recovered take gets.
    crate::recjournal::clip_of(tm, rel, n, &journal_geom(r), d, take_each)
}

// 1.20 recover
/// What the record journal keeps of where `r` records.
fn journal_geom(r: &Recording) -> crate::recjournal::Geom {
    crate::recjournal::Geom {
        start: r.start,
        cue: r.cue,
        punch: r.punch,
        loop_range: r.loop_range,
        looped: r.looped.clone(),
    }
}

/// `old` with the takes of `new` added on top (the new one chosen), when
/// both are audio or both MIDI; None otherwise.
/// The Ops that put a render of track `t` on a new audio track under it
/// (the track's fader, pan, sends, output and their automation move
/// along; the render is taken before them) and mute the source; a freeze
/// also bypasses every plugin of the source and remembers how it was.
pub fn render_ops(p: &Project, t: &Track, freeze: bool, file: String, frames: u64) -> Vec<Op> {
    let new_id = p.next_id + 1;
    let index = p.track_index(t.id).map(|i| i + 1);
    let label = if freeze { "FROZEN" } else { "RENDER" };
    let name = format!("{} {label}", t.name);
    let mut ops = vec![
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: name.clone(),
            plugin: None,
            index,
        },
        Op::SetTrack {
            id: new_id,
            field: TrackField::Input(Input::of(vec![0, 1])),
        },
        Op::SetTrack {
            id: new_id,
            field: TrackField::Color(t.color),
        },
        Op::SetTrack {
            id: new_id,
            field: TrackField::Volume(t.volume_db),
        },
        Op::SetTrack {
            id: new_id,
            field: TrackField::Pan(t.pan),
        },
    ];
    if t.output.is_some() {
        ops.push(Op::SetTrack {
            id: new_id,
            field: TrackField::Output(t.output),
        });
    }
    for s in &t.sends {
        ops.push(Op::AddSend {
            track: new_id,
            to: s.to,
            level_db: s.level_db,
            pre: s.pre,
        });
    }
    for l in t
        .automation
        .iter()
        .filter(|l| matches!(l.target, Target::Volume | Target::Pan | Target::Send(_)))
    {
        ops.push(Op::SetLane {
            track: new_id,
            lane: l.clone(),
        });
    }
    ops.push(Op::AddClip {
        track: new_id,
        clip: Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name,
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: vec![AudioTake { file, src: 0 }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        },
    });
    ops.push(Op::SetTrack {
        id: t.id,
        field: TrackField::Mute(true),
    });
    if freeze {
        let bypass: Vec<(u32, bool)> = t.slots().map(|s| (s.id, s.bypass)).collect();
        for (id, _) in &bypass {
            ops.push(Op::BypassSlot { id: *id, on: true });
        }
        ops.push(Op::SetTrack {
            id: t.id,
            field: TrackField::Frozen(Some(Frozen {
                audio: new_id,
                mute: t.mute,
                bypass,
            })),
        });
    }
    ops
}

/// The Ops of a render in place: `render_ops`' new audio track (named
/// RENDER or DRY), the render starting at `start`; with `clips` only
/// those clips are muted, not the source track.
pub fn render_place_ops(
    p: &Project,
    t: &Track,
    fx: bool,
    clips: &[u32],
    start: f64,
    file: String,
    frames: u64,
) -> Vec<Op> {
    let mut ops = render_ops(p, t, false, file, frames);
    let label = if fx { "RENDER" } else { "DRY" };
    let name = if clips.is_empty() {
        format!("{} {label}", t.name)
    } else {
        let c = t
            .clips
            .iter()
            .find(|c| clips.contains(&c.id))
            .map(|c| c.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "CLIP".into());
        format!("{} {c} {label}", t.name)
    };
    for op in ops.iter_mut() {
        match op {
            Op::AddTrack { name: n, .. } => *n = name.clone(),
            Op::AddClip { clip, .. } => {
                clip.start = start;
                clip.name = name.clone();
            }
            _ => {}
        }
    }
    if !clips.is_empty() {
        ops.retain(
            |o| !matches!(o, Op::SetTrack { id, field: TrackField::Mute(true) } if *id == t.id),
        );
        for c in t.clips.iter().filter(|c| clips.contains(&c.id) && !c.mute) {
            let mut n = (**c).clone();
            n.mute = true;
            ops.push(Op::SetClip { clip: n });
        }
    }
    ops
}

/// The Ops that thaw a frozen track: its render track goes, its mute
/// and its plugins' bypass come back as they were.
pub fn unfreeze_ops(p: &Project, t: &Track, fz: &Frozen) -> Vec<Op> {
    let mut ops = Vec::new();
    if p.track(fz.audio).is_some() {
        ops.push(Op::RemoveTrack { id: fz.audio });
    }
    ops.push(Op::SetTrack {
        id: t.id,
        field: TrackField::Mute(fz.mute),
    });
    for (id, on) in &fz.bypass {
        if p.slot(*id).is_some() {
            ops.push(Op::BypassSlot { id: *id, on: *on });
        }
    }
    ops.push(Op::SetTrack {
        id: t.id,
        field: TrackField::Frozen(None),
    });
    ops
}

/// A track's punch recording (`punch::punch_ops`): its file, passes and
/// ranges (timeline samples).
struct PunchPlan {
    track: u32,
    rel: String,
    passes: Vec<crate::punch::Pass>,
    ranges: Vec<(i64, i64)>,
}

/// Media files opened once for smart placement.
#[derive(Default)]
struct MediaCache {
    open: HashMap<String, Option<Media>>,
}

impl MediaCache {
    /// File `rel`'s frame `f` as mono (silence outside it).
    fn mono(&mut self, dir: &Path, rel: &str, f: i64) -> f32 {
        if f < 0 {
            return 0.0;
        }
        let m = self
            .open
            .entry(rel.to_string())
            .or_insert_with(|| Media::open(&dir.join(rel)).ok());
        match m {
            Some(m) if m.channels > 1 => (m.sample(f as u64, 0) + m.sample(f as u64, 1)) * 0.5,
            Some(m) => m.sample(f as u64, 0),
            None => 0.0,
        }
    }
}

/// How a recording of track `t` (file `rel`, `n` frames) punches in:
/// the punch range, the punches on the fly, or for a plain recording all
/// it recorded when that lies over audio clips (a new take on them, in
/// TAKES and REPLACE alike). None: a plain recording over no clip (a
/// clip of its own, as before).
#[allow(clippy::too_many_arguments)]
fn punch_plan(
    t: &Track,
    r: &Recording,
    tm: &TempoMap,
    rel: &str,
    n: u64,
    d: i64,
    take_each: bool,
    h: i64,
) -> Option<PunchPlan> {
    use crate::punch::Pass;
    let auto = r.punch.map(|(a, b)| {
        (
            tm.beat_to_sample(a).round() as i64,
            tm.beat_to_sample(b).round() as i64,
        )
    });
    // FROM CURSOR with handles: the take is from the cue on.
    let take_from = r.cue.map(|c| c.max(r.start - d));
    if auto.is_none() && !r.fly {
        // A plain recording: takes only where it lies over audio clips.
        let (fs, fe) = (take_from.unwrap_or(r.start), r.start - d + n as i64);
        let (fs, fe) = match r.loop_range.filter(|_| !r.looped.is_empty()) {
            Some(l) => l,
            None => (fs, fe),
        };
        let over = t.clips.iter().any(|c| {
            let (a, b) = crate::punch::extent(c, tm);
            !c.mute && matches!(&c.data, ClipData::Audio { looped: None, .. }) && a < fe && b > fs
        });
        if !over {
            return None;
        }
    }
    let looping = r.loop_range.filter(|_| !r.looped.is_empty());
    // (pass number, pass).
    let mut passes: Vec<(usize, Pass)> = vec![(0, Pass { fs: r.start - d, n })];
    if let Some((ls, _)) = looping {
        for (j, f) in r.looped.iter().enumerate() {
            passes.push((
                j + 1,
                Pass {
                    fs: ls - (*f as i64 + d),
                    n,
                },
            ));
        }
    }
    let end = r.start - d + n as i64;
    let mut ranges: Vec<(i64, i64)> = Vec::new();
    let mut from_pass = 0;
    if let Some((a, b)) = auto {
        ranges.push(match looping {
            Some((ls, le)) => (a.max(ls), b.min(le)),
            None => (a, b),
        });
    } else if r.fly {
        let mut open: Option<(i64, usize)> = None;
        for &(s, on, pass) in &r.punches {
            match (on, open) {
                (true, None) => open = Some((s, pass)),
                (false, Some((a, p))) => {
                    ranges.push((a, s));
                    if ranges.len() == 1 {
                        from_pass = p;
                    }
                    open = None;
                }
                _ => {}
            }
        }
        if let Some((a, p)) = open {
            let e = looping.map(|l| l.1).unwrap_or(end);
            ranges.push((a, e));
            if ranges.len() == 1 {
                from_pass = p;
            }
        }
        if looping.is_some() {
            // In a loop the first punch is the range of every pass after.
            ranges.truncate(1);
        }
    } else {
        ranges.push(match looping {
            Some((ls, le)) => (ls, le),
            // With handles there is sound before the cue: the
            // crossfade can sit on it. Without them the take starts where
            // recording started (never earlier, never before 0: what the
            // round trip brought in before it stays in the file), or a
            // crossfade later when the round trip is shorter than it.
            None => (
                take_from.unwrap_or((r.start - d + h).max(r.start).max(0)),
                end - h,
            ),
        });
    }
    ranges.retain(|(a, b)| b > a);
    if ranges.is_empty() {
        return None;
    }
    let (ra, rb) = (ranges[0].0, ranges.iter().map(|x| x.1).max().unwrap_or(0));
    let mut ps: Vec<Pass> = passes
        .into_iter()
        .filter(|(j, _)| *j >= from_pass)
        .map(|(_, p)| p)
        .filter(|p| looping.is_none() || (p.fs + h <= ra && p.fs + p.n as i64 >= rb + h))
        .collect();
    if !take_each && ps.len() > 1 {
        ps = ps.split_off(ps.len() - 1);
    }
    if ps.is_empty() {
        return None;
    }
    Some(PunchPlan {
        track: t.id,
        rel: rel.to_string(),
        passes: ps,
        ranges,
    })
}

/// A MIDI punch (`c`, recorded over the punch range) inside one MIDI
/// clip of `t`: that clip with the punch's takes added (lined up) and
/// the newest comped in over the range. None when no clip holds it.
fn midi_punch_take(t: &Track, c: &Clip) -> Option<Clip> {
    let ClipData::Midi { len, takes, .. } = &c.data else {
        return None;
    };
    let (a, b) = (c.start, c.start + len);
    let host = t
        .clips
        .iter()
        .rev()
        .filter(|x| !x.mute && x.loop_len().is_none())
        .find(|x| match &x.data {
            ClipData::Midi { len: hl, .. } => x.start <= a + 1e-9 && x.start + hl >= b - 1e-9,
            _ => false,
        })?;
    let mut n = (**host).clone();
    let off = a - host.start;
    let ClipData::Midi { takes: ht, .. } = &mut n.data else {
        return None;
    };
    if ht.is_empty() {
        return None;
    }
    for tk in takes {
        let mut tk = tk.clone();
        for q in tk.notes.iter_mut() {
            q.0 += off;
        }
        for l in tk.cc.iter_mut() {
            for p in l.points.iter_mut() {
                p.0 += off;
            }
        }
        ht.push(tk);
    }
    let k = n.takes() - 1;
    crate::comp::swipe(&mut n, off, off + len, k);
    Some(n)
}

fn stack_take(old: &Clip, new: &Clip) -> Option<Clip> {
    crate::recjournal::stack_take(old, new)
}

/// The clip of the MIDI recorded (moved earlier by the output latency
/// `md`; loop passes as takes; trimmed to the punch range).
fn midi_clip(tm: &TempoMap, r: &Recording, md: i64, take_each: bool) -> Option<Clip> {
    if r.events.is_empty() {
        return None;
    }
    let beat = |s: i64| tm.sample_to_beat((s - md).max(0) as f64);
    let clip = |start: f64, len: f64, takes: Vec<MidiTake>| Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: "rec".into(),
        mute: false,
        take: takes.len().saturating_sub(1),
        data: ClipData::Midi {
            len,
            takes,
            looped: None,
        },
    };
    if let (Some((ls, le)), false) = (r.loop_range, r.looped.is_empty()) {
        let (lb, eb) = (tm.sample_to_beat(ls as f64), tm.sample_to_beat(le as f64));
        let len = eb - lb;
        let passes = r.looped.len() + 1;
        let mut takes = Vec::new();
        for k in 0..passes {
            let ev: Vec<(f64, [u8; 3])> = r
                .events
                .iter()
                .filter(|e| e.2 == k)
                .map(|e| (beat(e.0) - lb, e.1))
                .collect();
            let t = midi_take(&ev, len);
            if !t.notes.is_empty() {
                takes.push(t);
            }
        }
        if !take_each && takes.len() > 1 {
            takes = takes.split_off(takes.len() - 1);
        }
        return (!takes.is_empty()).then(|| clip(lb, len, takes));
    }
    // FROM CURSOR with handles: notes in the count-in count only when
    // they come in at most a beat early (the player came in early).
    let early = r
        .cue
        .map(|c| tm.sample_to_beat((c - md).max(0) as f64) - 1.0);
    let kept: Vec<&(i64, [u8; 3], usize)> = r
        .events
        .iter()
        .filter(|e| early.is_none_or(|b| beat(e.0) >= b))
        .collect();
    let first_ev = kept.first()?;
    let first = beat(r.cue.unwrap_or(r.start).min(first_ev.0));
    let (start, end) = match r.punch {
        Some((a, b)) => (a, b),
        None => {
            let last = kept.iter().map(|e| beat(e.0)).fold(first, f64::max);
            let s = if tm.free {
                first.floor()
            } else {
                tm.bar_start(tm.bar_of(first).0)
            };
            let e = if tm.free {
                (last + 1.0).ceil()
            } else {
                tm.next_bar_line(last + 1e-6)
            };
            (s, e)
        }
    };
    let ev: Vec<(f64, [u8; 3])> = kept
        .iter()
        .map(|e| (beat(e.0) - start, e.1))
        .filter(|e| e.0 >= 0.0 && e.0 < end - start)
        .collect();
    let t = midi_take(&ev, end - start);
    (!t.notes.is_empty()).then(|| clip(start, end - start, vec![t]))
}

/// The time a MIDI recording played over (beats): the punch range, the
/// loop when it looped, else from where it started to its last message.
fn midi_range(tm: &TempoMap, r: &Recording, md: i64) -> (f64, f64) {
    let beat = |s: i64| tm.sample_to_beat((s - md).max(0) as f64);
    if let Some(p) = r.punch {
        return p;
    }
    if let (Some((ls, le)), false) = (r.loop_range, r.looped.is_empty()) {
        return (tm.sample_to_beat(ls as f64), tm.sample_to_beat(le as f64));
    }
    let a = beat(r.cue.unwrap_or(r.start));
    let b = r.events.iter().map(|e| beat(e.0)).fold(a, f64::max);
    (a, b + 1e-6)
}

/// The lock that keeps one engine per socket.
fn lock_path(sock: &Path) -> PathBuf {
    let mut p = sock.as_os_str().to_owned();
    p.push(".lock");
    PathBuf::from(p)
}

/// The project the engine starts with: `--engine DIR`, else the newest
/// project, else a new one.
fn first_project(args: &[String]) -> Result<(Project, PathBuf), String> {
    if let Some(d) = args.iter().find(|a| !a.starts_with('-')) {
        let dir = PathBuf::from(d);
        return project::load(&dir, false).map(|p| (p, dir));
    }
    if let Some(i) = project::list().into_iter().next() {
        if let Ok(p) = project::load(&i.dir, false).or_else(|_| project::load(&i.dir, true)) {
            return Ok((p, i.dir));
        }
    }
    project::create("Untitled", Template::Empty).map(|(d, p)| (p, d))
}

/// The engine process (`nirudaw --engine [DIR]`): returns the exit code.
pub fn run_engine(args: &[String]) -> i32 {
    let t0 = Instant::now();
    let sock = socket_path();
    let mut told = false;
    let _lock = loop {
        match niruio::app::claim(&lock_path(&sock)) {
            Ok(niruio::app::Instance::First(f)) => break f,
            Ok(niruio::app::Instance::Running(pid)) => {
                let who = pid.map(|p| format!(" (process {p})")).unwrap_or_default();
                // 1.16.2 quit fix: an engine that is stopping has closed
                // its socket already; wait for it to go rather than
                // leave the window without an engine.
                if UnixStream::connect(&sock).is_err() && t0.elapsed() < LOCK_WAIT {
                    if !told {
                        eprintln!("nirudaw engine: waiting for the last engine{who} to stop");
                        told = true;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                if UnixStream::connect(&sock).is_err() {
                    eprintln!(
                        "nirudaw engine: the last engine{who} did not stop within {} s",
                        LOCK_WAIT.as_secs()
                    );
                } else {
                    eprintln!("nirudaw engine: one runs already{who}");
                }
                return niruio::app::EXIT_RUNNING;
            }
            Err(e) => {
                eprintln!("nirudaw engine: {e}");
                return 1;
            }
        }
    };
    let _ = std::fs::remove_file(&sock);
    let listener = match UnixListener::bind(&sock) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nirudaw engine: {}: {e}", sock.display());
            return 1;
        }
    };
    let _ = listener.set_nonblocking(true);
    let (p, dir) = match first_project(args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("nirudaw engine: {e}");
            return 1;
        }
    };
    let mut e = Engine::new(p, dir);
    // 1.12.1 quit: logout, shutdown and `kill` save and stop cleanly.
    crate::quitsig::install();
    eprintln!(
        "nirudaw engine: ready in {} ms ({}, {} DSP worker threads)",
        t0.elapsed().as_millis(),
        e.audio.line,
        e.dsp_workers
    );
    while !e.quit {
        let mut fds = vec![libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        for c in &e.clients {
            fds.push(libc::pollfd {
                fd: c.s.as_raw_fd(),
                events: libc::POLLIN | if c.out.is_empty() { 0 } else { libc::POLLOUT },
                revents: 0,
            });
        }
        let wait = if e.jumping.is_some() {
            5
        } else if e.moving() || e.audio.measuring.is_some() || e.mirror.active() {
            33
        } else if e.tuners.is_some() || e.soundcheck.is_some() {
            50
        } else {
            200
        };
        // SAFETY: a valid array of pollfd.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };
        if fds[0].revents & libc::POLLIN != 0 {
            e.accept(&listener);
        }
        for c in e.clients.iter_mut() {
            c.flush();
        }
        e.read_clients();
        e.housekeeping();
        if let Some(sig) = crate::quitsig::caught() {
            eprintln!(
                "nirudaw engine: {}: the session ends; saving and stopping",
                crate::quitsig::name(sig)
            );
            e.quit = true;
            e.save_on_quit = true;
        }
    }
    // 1.16.2 quit fix: a stopping engine takes no new window: the socket
    // goes first (a window started now starts a fresh engine, which waits
    // for this one to exit), and a watchdog makes sure it does.
    drop(listener);
    let _ = std::fs::remove_file(&sock);
    let studio = e.buf.via_studio;
    let _dog = crate::quitsig::Watchdog::arm(
        quit_limit(QUIT_ALL_SECS),
        "saving and stopping",
        move || {
            if studio {
                release_studio_now();
            }
            rate_engine::let_go_now();
        },
    );
    e.shutdown();
    for c in e.clients.iter_mut() {
        c.flush();
    }
    0
}

/// 1.16.2 quit fix: the longest a quit may take in all (saving
/// included), and the device's close alone (seconds; tests may shorten
/// both with `NIRUDAW_QUIT_LIMIT`).
const QUIT_ALL_SECS: u64 = 60;
const QUIT_CLOSE_SECS: u64 = 6;
/// How long a new engine waits for a stopping one to exit (longer than
/// `QUIT_CLOSE_SECS`).
const LOCK_WAIT: Duration = Duration::from_secs(15);

fn quit_limit(secs: u64) -> Duration {
    let s = std::env::var("NIRUDAW_QUIT_LIMIT")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(secs, |l| l.clamp(1, secs));
    Duration::from_secs(s)
}

/// Connect to the running engine; with `start`, start one first when none
/// answers (`<this program> --engine`, in its own session) and wait up
/// to five seconds for it. The UI's way in.
pub fn connect(start: bool) -> std::io::Result<UnixStream> {
    connect_with(start, None)
}

/// As [`connect`]; an engine started here opens the project in `dir`
/// (`nirudaw open DIR`).
pub fn connect_with(start: bool, dir: Option<&Path>) -> std::io::Result<UnixStream> {
    let sock = socket_path();
    if let Ok(s) = UnixStream::connect(&sock) {
        return Ok(s);
    }
    if !start {
        return UnixStream::connect(&sock);
    }
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--engine")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    if let Some(d) = dir {
        cmd.arg(d);
    }
    // SAFETY: setsid is async-signal-safe; the engine outlives this
    // process and its terminal.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let t = Instant::now();
    loop {
        if let Ok(s) = UnixStream::connect(&sock) {
            // Reap it later on a thread (it is a daemon now).
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(s);
        }
        if let Ok(Some(st)) = child.try_wait() {
            // Another engine won the race, or it failed.
            if let Ok(s) = UnixStream::connect(&sock) {
                return Ok(s);
            }
            return Err(std::io::Error::other(format!("the engine stopped ({st})")));
        }
        // 1.16.2: a new engine may first wait up to `LOCK_WAIT` for a
        // stopping one to exit.
        if t.elapsed() > LOCK_WAIT + Duration::from_secs(5) {
            return Err(std::io::Error::other("the engine did not start"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `nirudaw ctl hold`: a stand-in UI for tests. It says hello and stays
/// connected (reading and dropping what comes) until the engine goes
/// away.
fn ctl_hold() -> i32 {
    let mut s = match connect(false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nirudaw ctl: no engine: {e}");
            return 1;
        }
    };
    let hello = ToEngine::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
        pid: std::process::id(),
    };
    if send(&mut s, &hello).is_err() {
        return 1;
    }
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match std::io::Read::read(&mut s, &mut buf) {
            Ok(0) => return 0,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return 0,
        }
    }
}

/// `nirudaw ctl CMD...`: send one message to the running engine and print
/// what comes back (JSON lines) for a moment.
pub fn ctl(args: &[String]) -> i32 {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    if a.as_slice() == ["hold"] {
        return ctl_hold();
    }
    let tr = |cmd| Some(ToEngine::Transport { cmd });
    let (msg, wait_for): (Option<ToEngine>, &str) = match a.as_slice() {
        ["play"] => (tr(TransportCmd::Play), ""),
        ["stop"] => (tr(TransportCmd::Stop), ""),
        ["toggle"] => (tr(TransportCmd::Toggle), ""),
        ["record"] => (tr(TransportCmd::Record), ""),
        ["stoprecord"] => (tr(TransportCmd::StopRecord), ""),
        ["retake"] => (tr(TransportCmd::Retake), ""),
        ["again"] => (tr(TransportCmd::KeepAndRecord), ""),
        ["locate", b] => match b.parse() {
            Ok(beat) => (tr(TransportCmd::Locate { beat }), ""),
            Err(_) => (None, ""),
        },
        ["undo"] => (Some(ToEngine::Undo), "message"),
        ["redo"] => (Some(ToEngine::Redo), "message"),
        ["save"] => (Some(ToEngine::Save), "message"),
        ["status"] => (Some(ToEngine::GetStatus), "status"),
        ["project"] => (
            Some(ToEngine::Hello {
                version: env!("CARGO_PKG_VERSION").into(),
                pid: std::process::id(),
            }),
            "project",
        ),
        ["projects"] => (Some(ToEngine::ListProjects), "projects"),
        ["devices"] => (Some(ToEngine::Devices), "devices"),
        ["fix-rate"] => (Some(ToEngine::FixRate), "message"), // 1.17 rate
        ["capture"] => (Some(ToEngine::CaptureMidi), "message"),
        ["import-midi", path] => (
            Some(ToEngine::ImportMidi {
                path: PathBuf::from(path),
                track: None,
                beat: 0.0,
            }),
            "message",
        ),
        ["import-midi", path, b] => (
            b.parse().ok().map(|beat| ToEngine::ImportMidi {
                path: PathBuf::from(path),
                track: None,
                beat,
            }),
            "message",
        ),
        ["export-midi"] => (Some(ToEngine::ExportMidi { clips: Vec::new() }), "message"),
        ["panic"] => (Some(ToEngine::Panic), ""),
        // 1.17 drums and mix
        ["bake-drums"] => (Some(ToEngine::BakeDrums { fx: true }), "message"),
        ["bake-drums", "dry"] => (Some(ToEngine::BakeDrums { fx: false }), "message"),
        ["unbake-all"] => (Some(ToEngine::UnbakeAll), "message"),
        ["store-mix", v] => (
            crate::mixversions::parse_slot(v).map(|slot| ToEngine::StoreMix {
                slot,
                name: None,
                note: None,
            }),
            "message",
        ),
        ["store-mix", v, name] => (
            crate::mixversions::parse_slot(v).map(|slot| ToEngine::StoreMix {
                slot,
                name: Some(name.to_string()),
                note: None,
            }),
            "message",
        ),
        ["store-mix", v, name, note] => (
            crate::mixversions::parse_slot(v).map(|slot| ToEngine::StoreMix {
                slot,
                name: Some(name.to_string()),
                note: Some(note.to_string()),
            }),
            "message",
        ),
        ["recall-mix", v] => (
            crate::mixversions::parse_slot(v).map(|slot| ToEngine::RecallMix { slot }),
            "message",
        ),
        ["new", name] => (
            Some(ToEngine::New {
                name: name.to_string(),
                template: Template::Empty,
            }),
            "project",
        ),
        ["new", name, t] => (
            serde_json::from_value::<Template>(serde_json::Value::String(match *t {
                "synth" => "synth_and_audio".into(),
                o => o.to_string(),
            }))
            .ok()
            .map(|template| ToEngine::New {
                name: name.to_string(),
                template,
            })
            // 1.11.0 proj: else one of the user's project templates.
            .or_else(|| {
                Some(ToEngine::NewFromTemplate {
                    name: name.to_string(),
                    template: t.to_string(),
                })
            }),
            "project",
        ),
        ["open", dir] => (
            Some(ToEngine::Open {
                dir: PathBuf::from(dir),
                autosave: false,
            }),
            "project",
        ),
        ["clock", m] => (
            Some(ToEngine::SetClock {
                mode: m.to_string(),
            }),
            "message",
        ),
        ["clockport", port] => (
            Some(ToEngine::SetClockPort {
                port: port.to_string(),
            }),
            "message",
        ),
        ["clockports"] => (Some(ToEngine::ClockPorts), "clock_ports"),
        ["retro"] => (Some(ToEngine::CaptureAudio), "message"),
        ["retro", secs] => (
            secs.parse().ok().map(|secs| ToEngine::SetRetro { secs }),
            "message",
        ),
        ["clockin", m] => (
            Some(ToEngine::SetClockIn {
                mode: m.to_string(),
            }),
            "message",
        ),
        ["clockinport", port] => (
            Some(ToEngine::SetClockInPort {
                port: port.to_string(),
            }),
            "message",
        ),
        ["op", json] => (
            serde_json::from_str::<Op>(json)
                .ok()
                .map(|op| ToEngine::Op { op }),
            "",
        ),
        ["send", json] => (serde_json::from_str::<ToEngine>(json).ok(), ""),
        ["quit"] => (Some(ToEngine::Bye { quit: true }), ""),
        _ => (None, ""),
    };
    let Some(msg) = msg else {
        eprintln!("nirudaw ctl: unknown or malformed command (see nirudaw --help)");
        return 2;
    };
    let mut s = match connect(false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nirudaw ctl: no engine at {}: {e}", socket_path().display());
            return 1;
        }
    };
    let hello = matches!(msg, ToEngine::Hello { .. });
    if send(&mut s, &msg).is_err() {
        eprintln!("nirudaw ctl: the engine went away");
        return 1;
    }
    let _ = s.set_nonblocking(true);
    let t = Instant::now();
    let limit = Duration::from_millis(if wait_for.is_empty() { 300 } else { 5000 });
    let mut f = Framer::default();
    let mut code = 0;
    'outer: while t.elapsed() < limit {
        let left = limit.saturating_sub(t.elapsed()).as_millis().max(1) as i32;
        let mut pfd = libc::pollfd {
            fd: s.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        unsafe { libc::poll(&mut pfd, 1, left) };
        let gone = f.fill(&mut s).is_err();
        while let Some(m) = f.next::<serde_json::Value>() {
            let Ok(m) = m else { break 'outer };
            println!("{m}");
            let kind = m.get("t").and_then(|v| v.as_str()).unwrap_or("");
            if kind == "message" && m.get("error").and_then(|v| v.as_bool()) == Some(true) {
                code = 1;
            }
            if !wait_for.is_empty() && kind == wait_for {
                break 'outer;
            }
        }
        if gone {
            break;
        }
    }
    if hello {
        let _ = send(&mut s, &ToEngine::Bye { quit: false });
    }
    code
}

/// A UI note for one track's instrument, or for the MIDI input track.
fn midi_cmd(track: Option<u32>, data: [u8; 3]) -> Cmd {
    match track {
        Some(t) if t > 0 => Cmd::MidiTo(t, data),
        _ => Cmd::Midi(data),
    }
}

/// Render clip effect `fx` over an audio take (`frames` from its `src`)
/// into a new file in the project's media folder: its name and frames.
/// MAKE AN INSTRUMENT's result.
struct InstDone {
    /// The sample (project relative).
    file: String,
    root: u8,
    /// Loop start and end in percent of the sample.
    looped: Option<(f32, f32)>,
    name: String,
}

/// Write frames `from..to` of a take as the instrument's sample, find its
/// root key and a loop in its steady part (baked seamless).
fn render_instrument(
    dir: &Path,
    take: &crate::model::AudioTake,
    from: u64,
    to: u64,
    name: &str,
) -> Result<InstDone, String> {
    use crate::engine::media::{write_wav_f32, Media};
    use nirusample::analyze;
    let m = Media::open(&dir.join(&take.file))?;
    let end = (take.src + to).min(m.frames);
    let start = take.src + from;
    if end <= start + 64 {
        return Err("the take has no audio here".into());
    }
    let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
        .map(|ch| (start..end).map(|f| m.sample(f, ch)).collect())
        .collect();
    let mut a = nirusample::audio::Audio::new(m.rate as f32, chans);
    let root = analyze::detect_pitch(&a)
        .map(|p| p.midi.min(127))
        .unwrap_or(60);
    let n = a.len();
    let rate = m.rate as usize;
    // A loop in the steady part: after the attack (35 %), before the
    // very end, at least 80 ms; only when the sample is longer than 0.4 s.
    let mut looped = None;
    if n > rate * 2 / 5 {
        let (s, e) = (n * 35 / 100, n - n / 33);
        if let Some((ls, le, score)) = analyze::find_loop(&a, s, e, rate * 8 / 100) {
            if score > 0.5 {
                let xf = ((le - ls) / 4).min(rate / 20);
                a = analyze::crossfade_loop(&a, ls, le, xf);
                looped = Some((ls as f32 * 100.0 / n as f32, le as f32 * 100.0 / n as f32));
            }
        }
    }
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", media.display()))?;
    let stem: String = Path::new(&take.file)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "take".into());
    let mut file = format!("{stem}-inst.wav");
    let mut k = 2;
    while media.join(&file).exists() {
        file = format!("{stem}-inst-{k}.wav");
        k += 1;
    }
    let refs: Vec<&[f32]> = a.ch.iter().map(|c| c.as_slice()).collect();
    write_wav_f32(&media.join(&file), m.rate, &refs)?;
    Ok(InstDone {
        file: format!("media/{file}"),
        root,
        looped,
        name: name.trim().to_uppercase(),
    })
}

/// 1.6.2 snap: a rendered glue file (start sample, file, frames).
type GlueResult = Result<(i64, String, u64), String>;

/// 1.6.2 snap: a finished glue render: the MIDI ops made at once and
/// each audio plan with its file (start sample, file, frames).
struct GlueDone {
    what: String,
    ops: Vec<Op>,
    midi: usize,
    results: Vec<(crate::glue::Plan, GlueResult)>,
}

/// STRETCH TO TEMPO's time map (output sample -> input sample) and
/// length.
struct TempoFit {
    out_len: usize,
    map: Box<dyn Fn(f64) -> f64 + std::marker::Send>,
}

// 1.10.0 texture
/// What lies before a render (REVERSE REVERB's swell): `frames` of
/// silence before a clip, or (`audio`) the first `frames` of the piece
/// read are the clip's own audio before the selection.
#[derive(Clone, Copy, Debug, Default)]
struct Lead {
    frames: u64,
    audio: bool,
}

#[allow(clippy::too_many_arguments)]
fn render_clip_fx(
    dir: &Path,
    take: &crate::model::AudioTake,
    frames: u64,
    fx: crate::clipfx::ClipFx,
    fit: Option<TempoFit>,
    lead: Lead,
    whole: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<(String, u64), String> {
    use crate::engine::media::Media;
    let m = Media::open(&dir.join(&take.file))?;
    let n = frames.min(m.frames.saturating_sub(take.src));
    if n == 0 {
        return Err("the take has no audio here".into());
    }
    // 1.10.0 texture: FREEZE reads only its moment; REVERSE REVERB gets
    // what lies before.
    if fx.is_texture() {
        let read = |a: u64, len: u64| -> Vec<Vec<f32>> {
            (0..m.channels.clamp(1, 2))
                .map(|ch| (a..a + len).map(|f| m.sample(f, ch)).collect())
                .collect()
        };
        let k = m.channels.clamp(1, 2);
        let (pre, main) = match fx {
            crate::clipfx::ClipFx::Freeze { at, grab_ms, .. } => {
                let at = at.min(n.saturating_sub(64));
                let g = ((grab_ms.max(1.0) as f64 / 1000.0 * m.rate as f64) as u64)
                    .clamp(64, 120 * m.rate as u64)
                    .min(n - at);
                (Vec::new(), read(take.src + at, g))
            }
            _ if lead.frames > 0 && lead.audio => {
                let l = lead.frames.min(n);
                (read(take.src, l), read(take.src + l, n - l))
            }
            _ if lead.frames > 0 => (
                vec![vec![0.0f32; lead.frames as usize]; k],
                read(take.src, n),
            ),
            _ => (Vec::new(), read(take.src, n)),
        };
        if main.first().is_none_or(|c| c.is_empty()) {
            return Err("the take has no audio here".into());
        }
        let out = crate::texture::render(fx, &main, &pre, m.rate, whole, progress)?;
        return write_take(dir, &take.file, &fx.tag(), m.rate, &out);
    }
    let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
        .map(|ch| (0..n).map(|f| m.sample(take.src + f, ch)).collect())
        .collect();
    let out = match fit {
        Some(f) => {
            if f.out_len as f64 > crate::clipfx::MAX_MINUTES * 60.0 * m.rate as f64 {
                return Err("the result would be too long".into());
            }
            let mut o = crate::clipfx::stretch_map(&chans, f.out_len, &*f.map, progress);
            for c in o.iter_mut() {
                let n = (m.rate as usize / 500).max(1).min(c.len() / 2);
                let len = c.len();
                for k in 0..n {
                    let g = k as f32 / n as f32;
                    c[k] *= g;
                    c[len - 1 - k] *= g;
                }
            }
            o
        }
        None => crate::clipfx::process(fx, &chans, m.rate, progress)?,
    };
    write_take(dir, &take.file, &fx.tag(), m.rate, &out)
}

/// Write rendered channels as a new file next to `from`'s, named after
/// it and `tag` ("rec-001-x8.wav"): the project-relative path and frames.
pub(crate) fn write_take(
    dir: &Path,
    from: &str,
    tag: &str,
    rate: u32,
    out: &[Vec<f32>],
) -> Result<(String, u64), String> {
    use crate::engine::media::{write_wav_f32, Peaks};
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", media.display()))?;
    let stem = Path::new(from)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "take".into());
    let tag: String = tag
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '+' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = format!("{stem}-{tag}");
    // The name is taken with create_new, so two renders of the same file
    // running at once (a range effect on several clips) never share it.
    let mut name = format!("{base}.wav");
    let mut k = 2;
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(media.join(&name))
        {
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && k < 10_000 => {
                name = format!("{base}-{k}.wav");
                k += 1;
            }
            Err(e) => return Err(format!("{}: {e}", media.join(&name).display())),
        }
    }
    let refs: Vec<&[f32]> = out.iter().map(|c| c.as_slice()).collect();
    if let Err(e) = write_wav_f32(&media.join(&name), rate, &refs) {
        let _ = std::fs::remove_file(media.join(&name));
        return Err(e);
    }
    let len = out.first().map(|c| c.len()).unwrap_or(0) as u64;
    // The waveform overview, ready before the clip shows it.
    let _ = Peaks::for_file(&media.join(&name));
    Ok((format!("media/{name}"), len))
}

// 1.5.1 align
/// The handles a new align take keeps on each side (seconds).
const ALIGN_HANDLE_S: f64 = 1.0;

/// Render `plan` for `take` (`frames` of a clip) into a new take: the
/// clip with up to a second of handle on each side. A move by whole
/// samples (no flip) needs no new file: the same file from another frame.
fn render_align(
    dir: &Path,
    take: &crate::model::AudioTake,
    frames: u64,
    plan: &crate::align::Plan,
    progress: &mut dyn FnMut(f32),
) -> Result<crate::model::AudioTake, String> {
    use crate::align::Plan;
    use crate::engine::media::Media;
    let m = Media::open(&dir.join(&take.file))?;
    if let Plan::Shift { delay, flip: false } = plan {
        let k = delay.round();
        if (delay - k).abs() < 1e-6 && (k as i64) <= take.src as i64 {
            return Ok(crate::model::AudioTake {
                file: take.file.clone(),
                src: (take.src as i64 - k as i64) as u64,
            });
        }
    }
    let hand = (ALIGN_HANDLE_S * m.rate as f64) as u64;
    let h0 = take.src.min(hand);
    let a = take.src - h0;
    let b = (take.src + frames + hand).min(m.frames.max(take.src + frames));
    if b <= a {
        return Err("the take has no audio here".into());
    }
    let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
        .map(|ch| {
            (a..b)
                .map(|f| if f < m.frames { m.sample(f, ch) } else { 0.0 })
                .collect()
        })
        .collect();
    let (out, tag) = match plan {
        Plan::Warp { pts } => (
            crate::align::render_warp(&chans, h0 as usize, pts, m.rate, progress),
            "align",
        ),
        Plan::Shift { delay, flip } => (crate::align::render_shift(&chans, *delay, *flip), "phase"),
    };
    let (file, _) = write_take(dir, &take.file, tag, m.rate, &out)?;
    Ok(crate::model::AudioTake { file, src: h0 })
}

// 1.10.0 denoise
/// LEARN NOISE FROM SELECTION: the noise of `frames` of `take` (at most
/// `denoise::LEARN_MAX_S`) as a profile for DENOISE.
fn learn_noise(
    dir: &Path,
    take: &crate::model::AudioTake,
    frames: u64,
    name: &str,
) -> Result<crate::denoise::Profile, String> {
    use crate::engine::media::Media;
    let m = Media::open(&dir.join(&take.file)).map_err(|_| "the clip's file is missing")?;
    let n = frames
        .min((crate::denoise::LEARN_MAX_S * m.rate as f64) as u64)
        .min(m.frames.saturating_sub(take.src));
    let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
        .map(|ch| (0..n).map(|f| m.sample(take.src + f, ch)).collect())
        .collect();
    if n == 0 || chans.iter().all(|c| c.iter().all(|v| v.abs() < 1e-7)) {
        return Err("the selection is silent (select a part with only the noise)".into());
    }
    crate::denoise::profile(&chans, m.rate, 0, n, name).ok_or_else(|| "nothing to learn".into())
}

// 1.5.1 vocal
/// A vocal tool over `frames` of `take` into a new file.
fn render_vocal(
    dir: &Path,
    take: &crate::model::AudioTake,
    frames: u64,
    fx: &crate::vocal::VocalFx,
    progress: &mut dyn FnMut(f32),
) -> Result<(String, u64), String> {
    use crate::engine::media::Media;
    let m = Media::open(&dir.join(&take.file))?;
    let n = frames.min(m.frames.saturating_sub(take.src));
    if n == 0 {
        return Err("the take has no audio here".into());
    }
    let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
        .map(|ch| (0..n).map(|f| m.sample(take.src + f, ch)).collect())
        .collect();
    let done = crate::vocal::run(&chans, m.rate, fx, progress);
    write_take(dir, &take.file, fx.tag(), m.rate, &done.chans)
}

/// Decode a reference song at `rate` (the first 20 minutes) and measure
/// its integrated loudness.
// 1.9.0 hw
/// Why a render thread's render did not finish (a real-time render
/// cancelled, or a panic).
fn render_failed(e: &(dyn std::any::Any + std::marker::Send)) -> String {
    if crate::export::was_cancelled(e) {
        "cancelled".into()
    } else {
        "the render failed".into()
    }
}

fn decode_reference(path: &Path, rate: u32, name: String) -> Result<RefLoaded, String> {
    let (ch, src) = niruaudio::audiofile::decode(path)?;
    let first = ch.first().ok_or("no audio")?;
    if first.is_empty() || src == 0 {
        return Err("no audio".into());
    }
    let max = (REF_MAX_MIN * 60.0 * src as f64) as usize;
    let l: Vec<f32> = first[..first.len().min(max)].to_vec();
    let r: Vec<f32> = ch
        .get(1)
        .map(|c| c[..c.len().min(max)].to_vec())
        .unwrap_or_else(|| l.clone());
    let (l, r) = if src != rate {
        (
            crate::engine::media::resample(&l, src, rate),
            crate::engine::media::resample(&r, src, rate),
        )
    } else {
        (l, r)
    };
    let mut meter = nirumasterlab_core::loudness::Meter::new(rate as f32, 2);
    meter.process(&l, &r);
    let lufs = meter.integrated();
    if !lufs.is_finite() || lufs < -70.0 {
        return Err(format!("{name} is silent"));
    }
    Ok(RefLoaded {
        clip: Box::new(crate::engine::rt::RefClip { l, r }),
        lufs,
        name,
    })
}

// 1.12.0 auto
/// The lane an on-screen or hardware control move belongs to: (track, 0
/// for the master; target).
fn control_target(op: &Op) -> Option<(u32, Target)> {
    match op {
        Op::SetTrack { id, field } => match field {
            TrackField::Volume(_) => Some((*id, Target::Volume)),
            TrackField::Pan(_) => Some((*id, Target::Pan)),
            _ => None,
        },
        Op::SetSend { track, index, .. } => Some((*track, Target::Send(*index))),
        Op::SetMaster {
            field: crate::ops::MasterField::Volume(_),
        } => Some((0, Target::Volume)),
        _ => None,
    }
}

// 1.17 save
/// Two plugin state texts say the same, apart from what a plugin works
/// out by itself and writes along (NIRUDRUMS' `outputs_used`).
pub fn same_state_text(a: &str, b: &str) -> bool {
    const DERIVED: [&str; 2] = ["version = ", "string.outputs_used = "];
    let keep = |l: &&str| !DERIVED.iter().any(|d| l.starts_with(d));
    a.lines().filter(keep).eq(b.lines().filter(keep))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1.17 save: a newer plugin's version line and a kit's outputs are
    /// no edit; a setting is.
    #[test]
    fn derived_state_lines_are_no_edit() {
        let a = "format = \"nirux-audio-state 1\"\nversion = \"0.66.1\"\nstring.kit = \"K\"\nstring.outputs_used = \"0,2\"\n\n[params]\ngain = 0\n";
        let b = a
            .replace("0.66.1", "0.67.0")
            .replace("\"0,2\"", "\"0,2,4\"");
        assert!(same_state_text(a, &b));
        assert!(!same_state_text(a, &b.replace("gain = 0", "gain = 1")));
        assert!(!same_state_text(a, &b.replace("\"K\"", "\"L\"")));
        // Every plugin: its default state, loaded and saved again, is the
        // same settings (the quiet path is taken for an upgrade only).
        for e in crate::plugins::all() {
            let d = e.default_state();
            assert!(
                same_state_text(&d, &e.with_values(&d, |v| v.to_vec())),
                "{}",
                e.slug
            );
        }
    }

    fn rec(start: i64) -> Recording {
        Recording {
            writers: Vec::new(),
            midi_tracks: vec![1],
            events: Vec::new(),
            start,
            started: true,
            looped: Vec::new(),
            loop_range: None,
            punch: None,
            stopping: true,
            retake: false,
            again: false,
            from: start,
            begun: Instant::now(),
            serial: 1,
            sent_peaks: Vec::new(),
            sent_events: 0,
            sent_pass: 0,
            auto_stop: None,
            fly: false,
            punches: Vec::new(),
            cue: None,
            rehearse: false,
            journal: None,
            second_warned: false,
        }
    }

    fn tm() -> TempoMap {
        // 120 BPM at 48 kHz: 24000 frames a beat.
        TempoMap::new(&Time::default(), 48_000)
    }

    #[test]
    fn a_take_at_the_same_start_is_stacked() {
        let r = rec(48_000);
        let a = audio_clip(&tm(), "media/a.wav", 96_000, &r, 480, true).unwrap();
        let b = audio_clip(&tm(), "media/b.wav", 120_000, &r, 480, true).unwrap();
        let c = stack_take(&a, &b).unwrap();
        assert_eq!(c.takes(), 2);
        assert_eq!(c.take, 1);
        assert_eq!(c.audio().map(|t| t.file.as_str()), Some("media/b.wav"));
        let m = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: a.start,
            name: "m".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 4.0,
                takes: Vec::new(),
            },
        };
        assert!(stack_take(&a, &m).is_none());
    }

    #[test]
    fn audio_clips_are_compensated_and_punched() {
        let r = rec(48_000);
        let c = audio_clip(&tm(), "media/a.wav", 96_000, &r, 480, true).unwrap();
        // 1.5.1: the clip starts where recording started (beat 2); what
        // the round trip brought in before it is a hidden handle.
        assert!((c.start - 2.0).abs() < 1e-9, "{}", c.start);
        assert_eq!(c.audio().unwrap().src, 480);
        let ClipData::Audio { frames, .. } = c.data else {
            panic!()
        };
        assert_eq!(frames, 96_000 - 480);
        // Recorded from 0: the round trip comes off the front.
        let c = audio_clip(&tm(), "media/a.wav", 96_000, &rec(0), 480, true).unwrap();
        assert_eq!(c.start, 0.0);
        assert_eq!(c.audio().unwrap().src, 480);
        let ClipData::Audio { frames, .. } = c.data else {
            panic!()
        };
        assert_eq!(frames, 96_000 - 480);
        // Punch from beat 3 to 4.
        let mut r = rec(0);
        r.punch = Some((3.0, 4.0));
        let c = audio_clip(&tm(), "media/a.wav", 200_000, &r, 0, true).unwrap();
        assert_eq!(c.start, 3.0);
        assert_eq!(c.audio().unwrap().src, 72_000);
        let ClipData::Audio { frames, .. } = c.data else {
            panic!()
        };
        assert_eq!(frames, 24_000);
    }

    #[test]
    fn loop_recording_makes_a_take_per_pass() {
        // Loop beats 0..4 (96000 frames), recorded from the loop start.
        let mut r = rec(0);
        r.loop_range = Some((0, 96_000));
        r.looped = vec![96_000, 192_000];
        let c = audio_clip(&tm(), "media/a.wav", 288_000, &r, 0, true).unwrap();
        assert_eq!(c.takes(), 3);
        assert_eq!(c.take, 2);
        assert_eq!(c.audio().unwrap().src, 192_000);
        let c = audio_clip(&tm(), "media/a.wav", 288_000, &r, 0, false).unwrap();
        assert_eq!(c.takes(), 1);
        // MIDI: a note in each of two passes.
        let mut r = rec(0);
        r.loop_range = Some((0, 96_000));
        r.looped = vec![96_000];
        r.events = vec![
            (24_000, [0x90, 60, 100], 0),
            (48_000, [0x80, 60, 0], 0),
            (24_000, [0x90, 62, 90], 1),
            (72_000, [0x80, 62, 0], 1),
        ];
        let c = midi_clip(&tm(), &r, 0, true).unwrap();
        assert_eq!(c.takes(), 2);
        let n = c.midi().unwrap().notes[0];
        assert_eq!((n.key(), n.start(), n.len()), (62, 1.0, 2.0));
    }

    #[test]
    fn midi_messages_make_notes_and_lanes() {
        let ev = vec![
            (0.0, [0x90, 60, 100]),
            (0.5, [0xB0, 1, 64]),
            (1.0, [0x80, 60, 0]),
            (1.0, [0xE0, 0, 0x40]),
            (1.5, [0x91, 64, 80]),
            (2.0, [0xD1, 100, 0]),
        ];
        let t = midi_take(&ev, 4.0);
        assert_eq!(t.notes.len(), 2);
        assert_eq!(t.notes[0], Note(0.0, 1.0, 60, 100, 0));
        // Held at the end: it ends at the clip's end.
        assert_eq!(t.notes[1], Note(1.5, 2.5, 64, 80, 1));
        assert_eq!(t.lane(1).unwrap().points, vec![(0.5, 64.0 / 127.0)]);
        assert_eq!(t.lane(CC_PITCHBEND).unwrap().points, vec![(1.0, 0.0)]);
        assert!(t.lane(CC_PRESSURE).is_some());
    }

    #[test]
    fn midi_recording_starts_on_the_bar() {
        let mut r = rec(30_000);
        r.events = vec![(30_000, [0x90, 60, 100]), (54_000, [0x80, 60, 0])]
            .into_iter()
            .map(|(s, d)| (s, d, 0))
            .collect();
        let c = midi_clip(&tm(), &r, 0, true).unwrap();
        assert_eq!(c.start, 0.0);
        let ClipData::Midi { len, .. } = &c.data else {
            panic!()
        };
        assert_eq!(*len, 4.0);
        assert_eq!(c.midi().unwrap().notes[0], Note(1.25, 1.0, 60, 100, 0));
    }
}

/// Xruns counted from a reset, the last one's time and likely cause, and
/// the CPU details of the top bar's popover.
struct Perf {
    /// The device's xrun count at the last reset.
    base: u64,
    /// The device's xrun count last seen.
    seen: u64,
    xrun_at: f64,
    xrun_cause: String,
    // 1.11.0 proj
    xrun_kind: Option<proj_engine::XrunKind>,
    at: Instant,
    cpu_ns: u64,
    engine_cpu: f32,
    heavy: Vec<(u32, f32)>,
    /// 1.6.5 ui: the heaviest plugins (slot id, % of one core).
    heavy_fx: Vec<(u32, f32)>,
    detail: bool,
    // 1.19 cpu
    /// `fx_window`: when it last ran, each plugin's smoothed share, and
    /// what it found.
    fx_at: Instant,
    fx: HashMap<u32, f32>,
    fx_load: Vec<(u32, f32, u32)>,
    ahead_on: bool,
    ahead_ids: Vec<u32>,
    // 1.15 perf
    /// `Status::cb` at the last window.
    cb_seen: Vec<u32>,
    /// The p99 block load of the last window (0..1+).
    cb_p99: f32,
    /// The threads' classes were logged for this device.
    prio_logged: bool,
    /// 1.16.2: the worker stalls last logged.
    stalls_seen: u64,
}

/// 1.15 perf: the audio thread's and the workers' scheduling, in words
/// (the engine log and the CPU popover).
pub fn prio_words(audio: i32, workers: i32, n: usize) -> String {
    let a = if audio > 0 {
        format!("audio thread real time (priority {audio})")
    } else {
        "audio thread NOT real time (normal class)".to_string()
    };
    if n == 0 {
        return format!("{a}, no dsp workers");
    }
    let w = if workers > 0 {
        format!("{n} dsp workers real time (priority {workers})")
    } else {
        format!("{n} dsp workers NOT real time")
    };
    format!("{a}, {w}")
}

impl Perf {
    fn new() -> Perf {
        Perf {
            base: 0,
            seen: 0,
            xrun_at: 0.0,
            xrun_cause: String::new(),
            xrun_kind: None,
            at: Instant::now(),
            cpu_ns: process_cpu_ns(),
            engine_cpu: 0.0,
            heavy: Vec::new(),
            heavy_fx: Vec::new(),
            detail: false,
            fx_at: Instant::now(),
            fx: HashMap::new(),
            fx_load: Vec::new(),
            ahead_on: false,
            ahead_ids: Vec::new(),
            cb_seen: Vec::new(),
            cb_p99: 0.0,
            prio_logged: false,
            stalls_seen: 0,
        }
    }

    /// The device counted `raw` xruns: true when there are new ones.
    fn xruns_seen(&mut self, raw: u64) -> bool {
        if raw < self.seen {
            // A new device counts from zero.
            self.base = 0;
            self.seen = raw;
            return false;
        }
        if raw == self.seen {
            return false;
        }
        self.seen = raw;
        self.xrun_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        true
    }

    fn reset(&mut self, raw: u64) {
        self.base = raw;
        self.seen = raw;
        self.xrun_at = 0.0;
        self.xrun_cause.clear();
        self.xrun_kind = None;
    }
}

/// An xrun's likely cause from the heaviest block's load (0..1), the
/// block size, the output and the heaviest track (name, % of a core).
fn xrun_words(peak: f32, buffer: u32, bluetooth: bool, heavy: Option<(String, f32)>) -> String {
    let heaviest = match &heavy {
        Some((n, p)) if !n.is_empty() => format!(" Heaviest track: {n} ({p:.0}%)."),
        _ => String::new(),
    };
    let pk = (peak * 100.0).round();
    if bluetooth {
        format!("Bluetooth output: it drops out by itself (block at {pk}%).")
    } else if peak >= 0.9 {
        format!("DSP overload: a block took {pk}% of its time.{heaviest} Freeze it or raise the block size.")
    } else if buffer > 0 && buffer <= 128 {
        format!("Short blocks ({buffer} frames), DSP at {pk}%: try 256 or more in Settings.")
    } else {
        format!("Not the DSP (block at {pk}%): the system or device was late (another program, power saving, USB).")
    }
}

/// The CPU time this process has used (user + system, nanoseconds).
fn process_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid out-pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

#[cfg(test)]
mod perf_tests {
    use super::{xrun_words, Perf};

    #[test]
    fn an_xrun_names_its_likely_cause() {
        let w = xrun_words(1.2, 512, false, Some(("DRONE".into(), 61.0)));
        assert!(
            w.starts_with("DSP overload") && w.contains("DRONE (61%)"),
            "{w}"
        );
        assert!(xrun_words(0.5, 64, false, None).starts_with("Short blocks (64"));
        assert!(xrun_words(0.3, 512, false, None).starts_with("Not the DSP"));
        assert!(xrun_words(0.3, 512, true, None).starts_with("Bluetooth"));
    }

    #[test]
    fn xruns_count_from_a_reset_and_a_new_device_starts_over() {
        let mut p = Perf::new();
        assert!(!p.xruns_seen(0));
        assert!(p.xruns_seen(3));
        assert!(p.xrun_at > 0.0);
        assert!(!p.xruns_seen(3), "no new ones");
        p.reset(3);
        assert_eq!((p.base, p.xrun_at), (3, 0.0));
        assert_eq!(5u64.saturating_sub(p.base), 2);
        // A device opened again counts from zero.
        assert!(!p.xruns_seen(1));
        assert_eq!(p.base, 0);
        assert!(p.xruns_seen(2));
    }
}

#[cfg(test)]
mod tool_tests {
    use super::*;
    use crate::engine::media::{write_wav_f32, Media};

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-tools-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("media")).unwrap();
        d
    }

    #[test]
    fn an_instrument_gets_its_root_and_a_seamless_loop() {
        let d = dir("inst");
        // A2 (110 Hz) with a short attack and a long steady tail.
        let n = 48000 * 2;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / 48000.0;
                let a = (t / 0.02).min(1.0);
                0.5 * a * (std::f32::consts::TAU * 110.0 * t).sin()
            })
            .collect();
        write_wav_f32(&d.join("media/a2.wav"), 48000, &[&x]).unwrap();
        let take = crate::model::AudioTake {
            file: "media/a2.wav".into(),
            src: 0,
        };
        let r = render_instrument(&d, &take, 0, n as u64, "voc").unwrap();
        assert_eq!(r.root, 45, "A2");
        let (a, b) = r.looped.expect("a loop");
        assert!(a >= 35.0 && b > a && b <= 100.0, "{a} {b}");
        assert_eq!(r.name, "VOC");
        let m = Media::open(&d.join(&r.file)).unwrap();
        assert_eq!(m.frames, n as u64);
        // The seam: the frame before the loop end runs into the loop start
        // smoothly (the step there is like any step of the tone).
        let ls = (a / 100.0 * n as f32) as u64;
        let le = (b / 100.0 * n as f32) as u64;
        let jump = (m.sample(le - 1, 0) - m.sample(ls, 0)).abs();
        assert!(jump < 0.03, "{jump}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stretch_to_tempo_follows_the_map() {
        let d = dir("tempo");
        // Two seconds at 120 BPM = 4 beats; the project plays at 60 BPM
        // for two beats, then 120: 2 s + 1 s.
        let n = 96000usize;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.3 * (std::f32::consts::TAU * 330.0 * i as f32 / 48000.0).sin())
            .collect();
        write_wav_f32(&d.join("media/t.wav"), 48000, &[&x]).unwrap();
        let time = crate::model::Time {
            mode: crate::model::TimeMode::Bars,
            tempo: vec![
                crate::model::TempoPoint {
                    beat: 0.0,
                    bpm: 60.0,
                    ramp: false,
                },
                crate::model::TempoPoint {
                    beat: 2.0,
                    bpm: 120.0,
                    ramp: false,
                },
            ],
            meter: vec![],
        };
        let tm = TempoMap::new(&time, 48000);
        let per_beat = 60.0 / 120.0 * 48000.0;
        let beats = n as f64 / per_beat;
        let out_len = (tm.beat_to_sample(beats) - tm.beat_to_sample(0.0)).round() as usize;
        assert_eq!(out_len, 144000);
        let fit = TempoFit {
            out_len,
            map: Box::new(move |o: f64| (tm.sample_to_beat(o) - 0.0) * per_beat),
        };
        let take = crate::model::AudioTake {
            file: "media/t.wav".into(),
            src: 0,
        };
        let fx = crate::clipfx::ClipFx::Tempo {
            from_bpm: 120.0,
            ratio: 1.5,
        };
        let (file, len) = render_clip_fx(
            &d,
            &take,
            n as u64,
            fx,
            Some(fit),
            Lead::default(),
            true,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(len, 144000);
        let m = Media::open(&d.join(file)).unwrap();
        // Still a 330 Hz tone (zero crossings per second) in both halves.
        let zc = |a: u64, b: u64| {
            let mut z = 0;
            for f in a + 1..b {
                if (m.sample(f - 1, 0) < 0.0) != (m.sample(f, 0) < 0.0) {
                    z += 1;
                }
            }
            z as f32 / ((b - a) as f32 / 48000.0) / 2.0
        };
        assert!(
            (zc(10000, 80000) - 330.0).abs() < 4.0,
            "{}",
            zc(10000, 80000)
        );
        assert!((zc(100000, 140000) - 330.0).abs() < 4.0);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.10.0 denoise
    #[test]
    fn learned_noise_cleans_another_take_through_the_engine_render() {
        let d = dir("denoise");
        let rate = 48_000u32;
        let n = 4 * rate as usize;
        let mut s = 3u32;
        let mut hiss = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            0.01 * ((s as f32 / u32::MAX as f32) * 2.0 - 1.0)
        };
        // The amp's noise alone (a count-in), and a take with a tone on it.
        let count_in: Vec<f32> = (0..rate as usize).map(|_| hiss()).collect();
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                hiss() + 0.3 * (std::f32::consts::TAU * 220.0 * t).sin() * (t > 2.0) as u8 as f32
            })
            .collect();
        write_wav_f32(&d.join("media/count.wav"), rate, &[&count_in]).unwrap();
        write_wav_f32(&d.join("media/take.wav"), rate, &[&x]).unwrap();
        let piece = |f: &str| crate::model::AudioTake {
            file: f.into(),
            src: 0,
        };
        let p = learn_noise(&d, &piece("media/count.wav"), rate as u64, "GTR").unwrap();
        assert_eq!((p.rate, p.from.as_str()), (rate, "GTR"));
        assert!((p.secs - 1.0).abs() < 1e-3);
        let fx = crate::vocal::VocalFx {
            denoise: Some(crate::denoise::Settings {
                profile: Some(p),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (file, nf) =
            render_vocal(&d, &piece("media/take.wav"), n as u64, &fx, &mut |_| {}).unwrap();
        assert_eq!(nf, n as u64);
        let m = Media::open(&d.join(&file)).unwrap();
        assert_eq!(m.frames, n as u64);
        let e = |a: usize, b: usize, f: &dyn Fn(usize) -> f32| -> f64 {
            (a..b).map(|i| (f(i) as f64).powi(2)).sum()
        };
        let r = rate as usize;
        let before = e(r / 2, 3 * r / 2, &|i| x[i]);
        let after = e(r / 2, 3 * r / 2, &|i| m.sample(i as u64, 0));
        let down = 10.0 * (before / after).log10();
        assert!(down > 10.5, "{down}");
        // The tone keeps its level.
        let t0 = e(5 * r / 2, 7 * r / 2, &|i| x[i]);
        let t1 = e(5 * r / 2, 7 * r / 2, &|i| m.sample(i as u64, 0));
        assert!((10.0 * (t0 / t1).log10()).abs() < 0.1);
        // A silent selection learns nothing.
        write_wav_f32(&d.join("media/zero.wav"), rate, &[&vec![0.0; 4800]]).unwrap();
        assert!(learn_noise(&d, &piece("media/zero.wav"), 4800, "Z").is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The audio files section `s` plays, copied from project folder `from`
/// into `dir`'s media folder; the takes are pointed at the copies. A file
/// already there with the same bytes is used as it is.
pub fn copy_section_media(
    from: &std::path::Path,
    dir: &std::path::Path,
    s: &mut crate::arrange::Section,
) -> Result<(), String> {
    // A part copied before its takes were deleted (1.5.0: the clipboard
    // outlives the app): refused, nothing half pasted.
    for t in &s.tracks {
        for c in &t.clips {
            if let ClipData::Audio { takes, .. } = &c.data {
                for tk in takes {
                    if !from.join(&tk.file).is_file() {
                        return Err(format!(
                            "its recording {} is gone from {}; copy the part again",
                            tk.file,
                            from.display()
                        ));
                    }
                }
            }
        }
    }
    if from == dir {
        return Ok(());
    }
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", media.display()))?;
    let mut done: HashMap<String, String> = HashMap::new();
    for t in s.tracks.iter_mut() {
        for c in t.clips.iter_mut() {
            let c = std::sync::Arc::make_mut(c);
            let ClipData::Audio { takes, .. } = &mut c.data else {
                continue;
            };
            for tk in takes.iter_mut() {
                if let Some(n) = done.get(&tk.file) {
                    tk.file = n.clone();
                    continue;
                }
                let src = from.join(&tk.file);
                let base = std::path::Path::new(&tk.file)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "paste.wav".into());
                let (stem, ext) = match base.rsplit_once('.') {
                    Some((a, b)) => (a.to_string(), format!(".{b}")),
                    None => (base.clone(), String::new()),
                };
                let bytes = std::fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
                let mut name = base.clone();
                let mut i = 2;
                loop {
                    let dst = media.join(&name);
                    match std::fs::read(&dst) {
                        Ok(b) if b == bytes => break,
                        Ok(_) => {
                            name = format!("{stem}-{i}{ext}");
                            i += 1;
                        }
                        Err(_) => {
                            std::fs::write(&dst, &bytes)
                                .map_err(|e| format!("{}: {e}", dst.display()))?;
                            break;
                        }
                    }
                }
                let rel = format!("media/{name}");
                done.insert(tk.file.clone(), rel.clone());
                tk.file = rel;
            }
        }
    }
    Ok(())
}

// 1.19 browse
/// The longest loop the media explorer stretches (seconds).
const SYNC_MAX_S: f64 = 30.0;

/// A loop of `bpm` at `rate`, stretched to `to_bpm` (its pitch kept) and
/// cut to whole beats, so it loops in time with the project.
pub(crate) fn synced_loop(
    path: &std::path::Path,
    rate: u32,
    bpm: f64,
    to_bpm: f64,
) -> Option<niruaudio::preview::Clip> {
    let (ch, src) = niruaudio::audiofile::decode(path).ok()?;
    if ch.is_empty() || ch[0].is_empty() || src == 0 {
        return None;
    }
    let keep = ((SYNC_MAX_S * src as f64) as usize).min(ch[0].len());
    let chans: Vec<Vec<f32>> = ch
        .iter()
        .take(2)
        .map(|c| {
            let c = &c[..keep.min(c.len())];
            if src == rate {
                c.to_vec()
            } else {
                nirusample::resample::offline(c, src, rate)
            }
        })
        .collect();
    let n = chans[0].len();
    let secs = n as f64 / rate as f64;
    let beats = (secs * bpm / 60.0).round().max(1.0);
    // The loop's own length in whole beats, then at the project's tempo.
    let src_len = (beats * 60.0 / bpm * rate as f64).round() as usize;
    let out_len = (beats * 60.0 / to_bpm * rate as f64).round() as usize;
    let src_len = src_len.min(n).max(1);
    let cut: Vec<Vec<f32>> = chans
        .iter()
        .map(|c| c[..src_len.min(c.len())].to_vec())
        .collect();
    let out = if (to_bpm - bpm).abs() < 0.05 {
        cut
    } else {
        let f = src_len as f64 / out_len.max(1) as f64;
        crate::clipfx::stretch_map(&cut, out_len, &|o| o * f, &mut |_| {})
    };
    let g = niruaudio::preview::GAIN;
    let l: Vec<f32> = out[0].iter().take(out_len).map(|x| x * g).collect();
    let r: Vec<f32> = out
        .get(1)
        .unwrap_or(&out[0])
        .iter()
        .take(out_len)
        .map(|x| x * g)
        .collect();
    Some(niruaudio::preview::Clip { l, r })
}
