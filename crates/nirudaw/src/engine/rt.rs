//! The audio thread's side of the engine. `Rt::process` renders one
//! device block from the current `Program`, the slots and the input. It
//! never allocates, locks or does I/O: everything arrives through
//! `queue`s and leaves through them (see docs/NIRUDAW-DESIGN.md, 4).
use super::dsp::{pan_mono, pan_stereo, Click, Limiter, Loudness, TruePeak};
use super::media::StreamTap;
use super::program::{MTarget, PTarget, PTrack, Program, AUTO_STEP, BLOCK, MAX_MORPH};
use super::queue::{Rx, Tx};
use crate::model::{db_to_gain, Change, ClickOut, TrackKind};
use crate::plugins::Slot;
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};
use std::sync::Arc;

pub const MAX_TRACKS: usize = 256;
pub const MAX_SLOTS: usize = 2048;
pub const MAX_INPUTS: usize = 32;
/// Worker threads (`super::pool`) take part while one thread would need
/// more than `PAR_ON` of real time for the tracks, and stop again under
/// `PAR_OFF`. Both compare the single-thread time (measured while one
/// thread works, and by a single-thread probe slice now and then while the
/// workers do: their summed time runs long from contention and wake-ups).
pub const PAR_ON: f32 = 0.65;
pub const PAR_OFF: f32 = 0.4;
/// While the workers work: a single-thread probe slice about this often
/// (seconds), and only when the workers' summed time is under
/// [`probe_max`] (the probe itself must not run late).
const PROBE_SECS: f32 = 1.0;

/// 1.17 perf (studio's dropouts at 128): a single-thread probe slice is
/// risked only while the workers' summed time (which runs long, so it is
/// an upper bound on one thread's time) is under the share at which the
/// workers come on, `par_on(len)`: a probe is never heavier than a slice
/// one thread carries before the workers are called in anyway. Up to
/// 1.17 the limit was a fixed 85 % of the block. On studio (i5-8500, 40
/// tracks at 128 frames) one thread needs about 76 % of the block, the
/// workers' summed time about 60 %, so one probe a second ran: a block
/// at 72 to 81 % where PipeWire leaves about 75 %, and 12 dropouts in
/// 20 s with no other load (p99.9 76 %); without probes p99.9 is 22 %
/// and no block drops. Between `par_off` and `par_on` the workers then
/// stay on a little longer: that costs CPU time, never a dropout.
pub fn probe_max(len: usize) -> f32 {
    par_on(len)
}
/// The single-thread estimate's time constant (seconds).
const WORK_TAU: f32 = 0.5;

// 1.16.1 perf: small blocks have less room than their length. Under
// PipeWire a USB interface's driver writes the graph's block when the
// graph is done, and the hardware holds only about one block plus a USB
// frame then: at 128 frames the tracks must be done in about 75 % of the
// block, at 64 in about 60 %, or the driver underruns (the Scarlett's
// ERR on othala with NIRUDAW's own node in time). The mean load (40 %)
// stayed under `PAR_ON`, so one thread carried every track and its
// tails (p99.9 70 %, peaks 100 %) became dropouts. At small blocks the
// workers come on earlier, and a single heavy slice turns them on too.

/// The share of the block at which the workers come on, for blocks of
/// `len` frames (`PAR_ON` from 512 frames up).
pub fn par_on(len: usize) -> f32 {
    match len {
        0..=64 => 0.22,
        65..=128 => 0.28,
        129..=256 => 0.45,
        _ => PAR_ON,
    }
}

/// The share under which they stop again (`PAR_OFF` from 512 up).
pub fn par_off(len: usize) -> f32 {
    if len > 256 {
        PAR_OFF
    } else {
        par_on(len) * 0.6
    }
}

/// A single slice over this share (one thread) turns the workers on at
/// blocks up to 256 frames, and keeps them on for `PEAK_HOLD` seconds.
pub const PAR_PEAK: f32 = 0.6;
const PEAK_HOLD: f32 = 10.0;

/// `NIRUDAW_DSP_PARALLEL`: `always` (the workers on every block),
/// `never`, or anything else for the automatic switch.
pub fn parallel_from_env() -> Option<bool> {
    match std::env::var("NIRUDAW_DSP_PARALLEL").ok()?.trim() {
        "always" | "on" | "1" => Some(true),
        "never" | "off" | "0" => Some(false),
        _ => None,
    }
}
/// `Status::follow`: not following an external clock.
pub const FOLLOW_OFF: u32 = 0;
/// Following, but no clock has come for half a second.
pub const FOLLOW_NONE: u32 = 1;
/// Clock ticks come, the leader is stopped.
pub const FOLLOW_READY: u32 = 2;
/// The leader plays: the transport follows it.
pub const FOLLOW_RUNNING: u32 = 3;
/// 1.16.0 perf: a sleeping plugin on a track whose clip or notes start
/// within this many blocks, or `PREWAKE_SECS` if that is longer, runs on
/// the silence before them (`Rt::prewake`), so its first block with
/// sound is not its cold one.
pub const PREWAKE_BLOCKS: i64 = 16;
pub const PREWAKE_SECS: f32 = 0.15;
/// At most this many tracks start warming in one block, and the next
/// starts `PREWAKE_GAP_SECS` later: a cold plugin's extra cost lasts
/// about 20 ms (its caches, and mostly the core's clock, which rises
/// over that time when the load jumps), so the next one waits for it.
pub const PREWAKE_NEW: usize = 1;
pub const PREWAKE_GAP_SECS: f32 = 0.01;
/// A clock silent this long counts as gone (ns).
const CLOCK_GONE_NS: u64 = 500_000_000;
/// 1.15.1: how often the audio thread's class is read while it is not
/// real time (two system calls each).
const RT_RECHECK_NS: u64 = 100_000_000;
/// ... and once it is.
const RT_KEEP_NS: u64 = 2_000_000_000;

/// The leader's tempo from its last ticks: a straight line through their
/// times (least squares), which a jitter of a millisecond on each tick
/// barely moves (a smoothed tick period would wobble by half a BPM).
/// Seconds of a silent, stopped master before its limiter and loudness
/// meters rest (longer than the 3 s short-term window).
pub(crate) const QUIET_MASTER: f32 = 4.0;

pub struct TickFit {
    t: [u64; TickFit::N],
    n: usize,
    w: usize,
}

impl TickFit {
    const N: usize = 96;

    #[allow(clippy::new_without_default)]
    pub fn new() -> TickFit {
        TickFit {
            t: [0; Self::N],
            n: 0,
            w: 0,
        }
    }

    pub fn tick(&mut self, t_ns: u64) {
        let last = self.t[(self.w + Self::N - 1) % Self::N];
        // A pause (under 12.5 BPM) starts afresh.
        if self.n > 0 && (t_ns < last || t_ns - last > 200_000_000) {
            self.n = 0;
        }
        self.t[self.w] = t_ns;
        self.w = (self.w + 1) % Self::N;
        self.n = (self.n + 1).min(Self::N);
    }

    /// BPM (24 ticks a beat), 0 before 12 ticks came.
    pub fn bpm(&self) -> f64 {
        let n = self.n;
        if n < 12 {
            return 0.0;
        }
        let first = (self.w + Self::N - n) % Self::N;
        let t0 = self.t[first];
        let (mut sx, mut sy, mut sxx, mut sxy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for i in 0..n {
            let x = i as f64;
            let y = (self.t[(first + i) % Self::N] - t0) as f64;
            sx += x;
            sy += y;
            sxx += x * x;
            sxy += x * y;
        }
        let nf = n as f64;
        let den = nf * sxx - sx * sx;
        if den <= 0.0 {
            return 0.0;
        }
        let period = (nf * sxy - sx * sy) / den;
        if period > 0.0 {
            60e9 / (24.0 * period)
        } else {
            0.0
        }
    }
}
/// Plugin latency compensated at most (frames).
pub const MAX_DELAY: usize = 8192;

// 1.9.0 hw
/// A track's delay compensation that changes while it plays (a hardware
/// insert pinged, a capture swapped) crossfades from the old delay to the
/// new one over this many frames, at a block boundary, every track in the
/// same block: no click, and the tracks stay lined up. Offline renders
/// jump (they start again with the latency known).
pub const PDC_XF: usize = 512;

/// A float in an atomic.
#[derive(Default)]
pub struct AF(AtomicU32);

impl AF {
    pub fn new(v: f32) -> AF {
        AF(AtomicU32::new(v.to_bits()))
    }
    #[inline]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    #[inline]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
    /// Raise to `v` (a peak held until read).
    #[inline]
    pub fn raise(&self, v: f32) {
        let mut cur = self.0.load(Ordering::Relaxed);
        while f32::from_bits(cur) < v {
            match self.0.compare_exchange_weak(
                cur,
                v.to_bits(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(c) => cur = c,
            }
        }
    }
    /// Read and clear.
    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }
}

/// What the audio thread publishes (read by the control thread).
pub struct Status {
    pub pos: AtomicI64,
    pub playing: AtomicBool,
    pub recording: AtomicBool,
    pub counting_in: AtomicBool,
    /// REHEARSE plays a punch pass (1.5.0).
    pub rehearsing: AtomicBool,
    pub live_part: AtomicI64,
    pub live_next: AtomicI64,
    /// Sample the pending part change happens at (-1: none).
    pub live_at: AtomicI64,
    pub live_recording: AtomicBool,
    pub program: AtomicU64,
    /// DSP load of the last blocks (0..1).
    pub load: AF,
    pub blocks: AtomicU64,
    /// Per track (meter index): post fader peak L, R, and input peak.
    pub peaks: Vec<[AF; 3]>,
    pub master_peak: [AF; 2],
    pub true_peak: AF,
    pub momentary: AF,
    pub short: AF,
    pub reduction: AF,
    /// MIDI input seen (a counter for the activity light).
    pub midi_in: AtomicU64,
    /// Frames recording dropped (the disk was too slow).
    pub rec_dropped: AtomicU64,
    /// The heaviest single block's DSP load since it was last read: the
    /// stage's early warning (the average lags behind).
    pub load_peak: AF,
    /// Per track (meter index): nanoseconds spent on it since the engine
    /// last read it (the CPU popover's heaviest track, an xrun's cause).
    pub track_ns: Vec<AtomicU64>,
    /// 1.6.5 ui: per plugin (slot index): nanoseconds spent in it since
    /// the engine last read it (the CPU popover's heaviest plugins).
    pub slot_ns: Vec<AtomicU64>,
    // 1.19 cpu
    /// Plugins are timed (`slot_ns`) only while this is on: the Mix view
    /// or the CPU popover shows (`ToEngine::PerfDetail`). Off, the audio
    /// thread reads no clock per plugin.
    pub fx_time: AtomicBool,
    /// While `fx_time`: the tracks (state index, `PTrack::rt`) rendered
    /// ahead now, a bit each (1.18 antic).
    pub ahead_bits: [AtomicU64; super::ahead::WORDS],
    /// The device outputs are faded fully down (`Cmd::OutGain` 0).
    pub out_silent: AtomicBool,
    /// MIDI clock in: [`FOLLOW_OFF`], [`FOLLOW_NONE`] (no clock),
    /// [`FOLLOW_READY`] (ticks, stopped) or [`FOLLOW_RUNNING`].
    pub follow: AtomicU32,
    /// The followed clock's tempo (BPM, smoothed; 0: not known yet).
    pub follow_bpm: AF,
    /// The last block's start: its play position at its CLOCK_MONOTONIC
    /// time (a mirror leader's transport). Read with [`Status::clock`].
    clock_seq: AtomicU64,
    clock_pos: AtomicI64,
    clock_ns: AtomicI64,
    /// Worker threads that processed the last slice (0: this thread
    /// alone).
    pub dsp_workers: AtomicU32,
    /// 1.16.2 quit fix: the engine is stopping (or wants one thread):
    /// no slice goes to the workers any more. The engine sets it and
    /// waits for a block before it closes the device.
    pub workers_off: AtomicBool,
    /// Waits of the audio thread that had to nap for a held-up worker
    /// (`pool::Pool::stalls`), a counter.
    pub dsp_stalls: AtomicU64,
    /// 1.17: single-thread probe slices of the worker switch, a counter
    /// (`ParSwitch`; rtbench reports them).
    pub dsp_probes: AtomicU64,
    /// 1.17 diagnosis: slices one thread carried at more than `par_on`
    /// of real time although a pool was there, by the reason the workers
    /// were not used: 0 the switch was off, 1 cooling after a stall, 2
    /// the engine held them off (`workers_off`), 3 not real time, 4 not
    /// enough heavy tracks, 5 a probe (counters; rtbench reports them).
    pub dsp_solo: [AtomicU64; 6],
    /// The tracks' single-thread time as a share of real time (smoothed):
    /// what the worker-thread switch compares.
    pub track_work: AF,
    /// Track slices skipped whole because the chain slept
    /// (`chain_sleeps`), a counter.
    pub chain_skips: AtomicU64,
    /// 1.16.0: tracks whose sleeping plugins started warming ahead of
    /// their clip or notes (`Rt::prewake`), a counter.
    pub prewakes: AtomicU64,
    // 1.6.1 outs
    /// The master's stereo correlation (-1..1; `NO_CORRELATION` while
    /// it is too quiet to tell).
    pub correlation: AF,
    /// 1.20 refs: where in the heard reference it plays (frames; -1 not
    /// heard).
    pub ref_at: std::sync::atomic::AtomicI64,
    // 1.6.1 mod
    /// Each modulator's value at the start of the last slice (by its
    /// place in the program), for the screen.
    pub mod_now: Vec<AF>,
    /// Their ids, and how many there are.
    pub mod_id: Vec<AtomicU32>,
    pub mod_count: AtomicU32,
    // 1.15 perf
    /// The audio thread's real-time priority (SCHED_FIFO/RR; 0: the
    /// normal class; -1: no block yet).
    pub audio_prio: AtomicI32,
    /// The lowest priority of the worker threads (0: normal class or no
    /// workers).
    pub worker_prio: AtomicI32,
    /// Every device block's DSP time as a share of the block's real
    /// time ([`CbHist`]): the p99 and the late blocks.
    pub cb: CbHist,
    // 1.18 antic (`engine::ahead`), counters unless said otherwise
    /// Tracks rendered ahead now.
    pub ahead_tracks: AtomicU32,
    /// The ring's depth at the last block (frames), and the shallowest
    /// while playing from it since it was last taken (`u64::MAX`: none).
    pub ahead_depth: AtomicU64,
    pub ahead_low: AtomicU64,
    /// Slices whose ring chunk the audio thread rendered itself (the
    /// producer was late).
    pub ahead_inline: AtomicU64,
    /// Slices the tracks ahead were silent for (the producer was inside
    /// the chunk too long): a dropout of those tracks.
    pub ahead_underruns: AtomicU64,
    /// The ring did not hold the transport's position (a loop or the
    /// position changed under it): primed again or given back.
    pub ahead_resyncs: AtomicU64,
    /// Primings, blocks the transport waited for one, and primings that
    /// timed out.
    pub ahead_primes: AtomicU64,
    pub ahead_holds: AtomicU64,
    pub ahead_timeouts: AtomicU64,
    /// Chunks rendered, and the time the producer spent in them (ns).
    pub ahead_chunks: AtomicU64,
    pub ahead_work_ns: AtomicU64,
    /// Plugin parameter edits seen on tracks ahead (the ring ran shallow).
    pub ahead_edits: AtomicU64,
    /// The producer thread's real-time priority (0: normal class or none).
    pub ahead_prio: AtomicI32,
}

/// 1.15 perf: a histogram of the device blocks' DSP load (time spent in
/// `process_io` over the block's real time), in steps of
/// `1 / CB_STEPS`, the last bin for everything from `CB_BINS /
/// CB_STEPS` up. Counters only grow; a reader keeps a copy and takes the
/// difference. Updated with three relaxed atomic adds a block.
pub struct CbHist {
    pub bins: Vec<AtomicU32>,
    /// Blocks whose DSP took longer than the block lasts (a late block:
    /// an xrun unless the device has more buffering).
    pub late: AtomicU64,
    /// The longest block (ns) since the last [`CbHist::take_max`].
    pub max_ns: AtomicU64,
}

/// [`CbHist`] bins per 100 % load (0.5 % steps).
pub const CB_STEPS: usize = 200;
/// [`CbHist`] bins (up to 256 % load, the last bin is the overflow).
pub const CB_BINS: usize = 512;

impl Default for CbHist {
    fn default() -> CbHist {
        CbHist {
            bins: (0..CB_BINS).map(|_| AtomicU32::new(0)).collect(),
            late: AtomicU64::new(0),
            max_ns: AtomicU64::new(0),
        }
    }
}

impl CbHist {
    /// Count one block that took `spent` of `avail` ns.
    #[inline]
    pub fn add(&self, spent: u64, avail: u64) {
        let share = spent as f64 / avail.max(1) as f64;
        let k = ((share * CB_STEPS as f64) as usize).min(CB_BINS - 1);
        self.bins[k].fetch_add(1, Ordering::Relaxed);
        if spent > avail {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
        self.max_ns.fetch_max(spent, Ordering::Relaxed);
    }

    /// The counts now (for a later [`CbHist::since`]).
    pub fn snapshot(&self) -> Vec<u32> {
        self.bins
            .iter()
            .map(|b| b.load(Ordering::Relaxed))
            .collect()
    }

    /// The counts added since `before` (a snapshot).
    pub fn since(&self, before: &[u32]) -> Vec<u32> {
        self.bins
            .iter()
            .zip(before.iter().chain(std::iter::repeat(&0)))
            .map(|(b, a)| b.load(Ordering::Relaxed).wrapping_sub(*a))
            .collect()
    }

    /// The longest block since the last call (ns).
    pub fn take_max(&self) -> u64 {
        self.max_ns.swap(0, Ordering::Relaxed)
    }
}

/// The load (share of the block's time, the bin's upper edge) at
/// quantile `q` (0..1) of counts `h` from [`CbHist::since`].
pub fn cb_quantile(h: &[u32], q: f64) -> f64 {
    let n: u64 = h.iter().map(|&c| c as u64).sum();
    if n == 0 {
        return 0.0;
    }
    let want = ((n as f64 * q).ceil() as u64).clamp(1, n);
    let mut acc = 0u64;
    for (k, &c) in h.iter().enumerate() {
        acc += c as u64;
        if acc >= want {
            return (k + 1) as f64 / CB_STEPS as f64;
        }
    }
    CB_BINS as f64 / CB_STEPS as f64
}

/// `Status::correlation` while the master is too quiet to tell.
pub const NO_CORRELATION: f32 = 2.0;

impl Status {
    pub fn new() -> Arc<Status> {
        Arc::new(Status {
            pos: AtomicI64::new(0),
            playing: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            counting_in: AtomicBool::new(false),
            rehearsing: AtomicBool::new(false),
            live_part: AtomicI64::new(-1),
            live_next: AtomicI64::new(-1),
            live_at: AtomicI64::new(-1),
            live_recording: AtomicBool::new(false),
            program: AtomicU64::new(0),
            load: AF::default(),
            blocks: AtomicU64::new(0),
            peaks: (0..MAX_TRACKS).map(|_| Default::default()).collect(),
            master_peak: Default::default(),
            true_peak: AF::default(),
            momentary: AF::default(),
            short: AF::default(),
            reduction: AF::default(),
            midi_in: AtomicU64::new(0),
            rec_dropped: AtomicU64::new(0),
            load_peak: AF::default(),
            track_ns: (0..MAX_TRACKS).map(|_| AtomicU64::new(0)).collect(),
            slot_ns: (0..MAX_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            fx_time: AtomicBool::new(false),
            ahead_bits: Default::default(),
            out_silent: AtomicBool::new(false),
            follow: AtomicU32::new(FOLLOW_OFF),
            follow_bpm: AF::default(),
            clock_seq: AtomicU64::new(0),
            clock_pos: AtomicI64::new(0),
            clock_ns: AtomicI64::new(0),
            dsp_workers: AtomicU32::new(0),
            workers_off: AtomicBool::new(false),
            dsp_stalls: AtomicU64::new(0),
            dsp_probes: AtomicU64::new(0),
            dsp_solo: std::array::from_fn(|_| AtomicU64::new(0)),
            track_work: AF::default(),
            chain_skips: AtomicU64::new(0),
            prewakes: AtomicU64::new(0),
            correlation: AF::new(NO_CORRELATION),
            ref_at: std::sync::atomic::AtomicI64::new(-1),
            mod_now: (0..crate::modulate::MAX_MODS)
                .map(|_| AF::default())
                .collect(),
            mod_id: (0..crate::modulate::MAX_MODS)
                .map(|_| AtomicU32::new(0))
                .collect(),
            mod_count: AtomicU32::new(0),
            audio_prio: AtomicI32::new(-1),
            worker_prio: AtomicI32::new(0),
            cb: CbHist::default(),
            ahead_tracks: AtomicU32::new(0),
            ahead_depth: AtomicU64::new(0),
            ahead_low: AtomicU64::new(u64::MAX),
            ahead_inline: AtomicU64::new(0),
            ahead_underruns: AtomicU64::new(0),
            ahead_resyncs: AtomicU64::new(0),
            ahead_primes: AtomicU64::new(0),
            ahead_holds: AtomicU64::new(0),
            ahead_timeouts: AtomicU64::new(0),
            ahead_chunks: AtomicU64::new(0),
            ahead_work_ns: AtomicU64::new(0),
            ahead_edits: AtomicU64::new(0),
            ahead_prio: AtomicI32::new(0),
        })
    }

    /// (position, CLOCK_MONOTONIC ns) at the start of the last block.
    pub fn clock(&self) -> (i64, i64) {
        loop {
            let a = self.clock_seq.load(Ordering::Acquire);
            let pos = self.clock_pos.load(Ordering::Relaxed);
            let ns = self.clock_ns.load(Ordering::Relaxed);
            std::sync::atomic::fence(Ordering::Acquire);
            if a & 1 == 0 && self.clock_seq.load(Ordering::Relaxed) == a {
                return (pos, ns);
            }
            std::hint::spin_loop();
        }
    }

    fn set_clock(&self, pos: i64, ns: i64) {
        let a = self.clock_seq.load(Ordering::Relaxed);
        self.clock_seq.store(a + 1, Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        self.clock_pos.store(pos, Ordering::Relaxed);
        self.clock_ns.store(ns, Ordering::Relaxed);
        self.clock_seq.store(a + 2, Ordering::Release);
    }
}

/// A track's state that lives on between programs.
pub struct TrackRt {
    l: Vec<f32>,
    r: Vec<f32>,
    /// Plugin delay compensation.
    dl: Vec<f32>,
    dr: Vec<f32>,
    dpos: usize,
    // 1.9.0 hw
    /// The delay now, the one a change crossfades from and frames left
    /// of that crossfade (`PDC_XF`); `dset`: a program set it already.
    dcur: usize,
    dfrom: usize,
    dleft: usize,
    dset: bool,
    /// Fader and pan gains reached (for ramps).
    gl: f32,
    gr: f32,
    /// End sounding notes at the next block.
    flush: bool,
    /// At the next rolling block, start the notes the clips hold at that
    /// point (begun before it) and set their controllers: playing from the
    /// middle of a long drone sounds at once.
    chase: bool,
    /// Keys the clips have on (per channel), for clean stops.
    held: [u128; 16],
    /// HEAT's stage at the track's input (made here, off the audio thread).
    heat: super::heat::HeatStage,
    /// Scratch for the instrument's notes and a slot's parameter events
    /// (per track: tracks may run on different threads).
    notes: Vec<Note>,
    events: Vec<(usize, usize, f32)>,
    /// The signal before the fader, for pre-fader sends.
    pl: Vec<f32>,
    pr: Vec<f32>,
    /// Frames in a row the chain gave exact silence (before the delay
    /// compensation): past `MAX_DELAY` the delay line holds only zeros.
    quiet: usize,
    // 1.6.1 route
    /// The sound after the effects, before the delay line and the fader:
    /// the key of another track's effect (`PTrack::key_tap`).
    kl: Vec<f32>,
    kr: Vec<f32>,
    // 1.6.1 outs
    /// The gains into each cue mix last slice (ramped; -1: none yet).
    cue_g: [(f32, f32); crate::cues::MAX_CUES],
    /// 1.16.0: its sleeping plugins run every block until its clip or
    /// notes start (`Rt::prewake`).
    warming: bool,
}

impl TrackRt {
    /// A track's state at `rate`; `unit` (1..99) is its desk channel for
    /// HEAT's part tolerances.
    pub fn new(rate: f32, unit: u32) -> Box<TrackRt> {
        Box::new(TrackRt {
            heat: super::heat::HeatStage::new(rate, unit, false),
            l: vec![0.0; BLOCK],
            r: vec![0.0; BLOCK],
            dl: vec![0.0; MAX_DELAY],
            dr: vec![0.0; MAX_DELAY],
            dpos: 0,
            dcur: 0,
            dfrom: 0,
            dleft: 0,
            dset: false,
            gl: -1.0,
            gr: -1.0,
            flush: false,
            chase: true,
            held: [0; 16],
            notes: Vec::with_capacity(2048),
            events: Vec::with_capacity(BLOCK / AUTO_STEP * 64 + 64),
            pl: vec![0.0; BLOCK],
            pr: vec![0.0; BLOCK],
            quiet: 0,
            kl: vec![0.0; BLOCK],
            kr: vec![0.0; BLOCK],
            cue_g: [(-1.0, -1.0); crate::cues::MAX_CUES],
            warming: false,
        })
    }
}

/// Audio retro capture: the last seconds of the inputs that armed or
/// monitored audio tracks use, always kept in rings made (and touched)
/// on the control thread. The audio thread only writes; to read them the
/// control thread swaps in a fresh set and gets this one back.
pub struct Retro {
    /// Frames each ring holds.
    pub frames: usize,
    pub ins: Vec<RetroIn>,
    /// Frames written so far (the ring position is this modulo `frames`).
    pub written: u64,
    /// Where the transport was: a mark at every frame where the play
    /// position stopped running on (a start, stop, loop or jump), in a
    /// ring of `marks.len()`.
    pub marks: Vec<RetroMark>,
    pub mark_w: usize,
    pub mark_n: usize,
}

/// One input (a device channel, or a pair) kept by `Retro`.
pub struct RetroIn {
    pub a: usize,
    pub b: usize,
    pub stereo: bool,
    pub l: Vec<f32>,
    /// Empty for a mono input.
    pub r: Vec<f32>,
}

/// From frame `at` of the retro rings the transport was at `pos`,
/// playing or not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RetroMark {
    pub at: u64,
    pub pos: i64,
    pub playing: bool,
}

/// Marks kept (one per start, stop, loop turn or jump).
pub const RETRO_MARKS: usize = 4096;

impl Retro {
    /// Rings of `frames` for the inputs `ins` ((left, right, stereo)),
    /// every page touched here so the audio thread never faults one in.
    pub fn new(frames: usize, ins: &[(usize, usize, bool)]) -> Box<Retro> {
        let ring = |n: usize| -> Vec<f32> {
            let mut v = vec![0.0f32; n];
            for k in (0..n).step_by(1024) {
                // SAFETY: in bounds; a write so the page is really there.
                unsafe { std::ptr::write_volatile(v.as_mut_ptr().add(k), 0.0) };
            }
            v
        };
        Box::new(Retro {
            frames: frames.max(1),
            ins: ins
                .iter()
                .map(|&(a, b, stereo)| RetroIn {
                    a,
                    b,
                    stereo,
                    l: ring(frames.max(1)),
                    r: if stereo {
                        ring(frames.max(1))
                    } else {
                        Vec::new()
                    },
                })
                .collect(),
            written: 0,
            marks: vec![RetroMark::default(); RETRO_MARKS],
            mark_w: 0,
            mark_n: 0,
        })
    }

    /// The audio thread: `len` frames of the device inputs, played at
    /// `pos` (running on when `playing`).
    #[inline]
    pub fn push(&mut self, ins: &[&[f32]], len: usize, pos: i64, playing: bool) {
        let fresh = match self.last_mark() {
            None => true,
            Some(m) => {
                m.playing != playing || playing && m.pos + (self.written - m.at) as i64 != pos
            }
        };
        if fresh {
            self.marks[self.mark_w] = RetroMark {
                at: self.written,
                pos,
                playing,
            };
            self.mark_w = (self.mark_w + 1) % self.marks.len();
            self.mark_n = (self.mark_n + 1).min(self.marks.len());
        }
        let n = self.frames;
        let w = (self.written % n as u64) as usize;
        for i in self.ins.iter_mut() {
            let (sa, sb) = (
                ins.get(i.a).copied().unwrap_or(&[]),
                ins.get(i.b).copied().unwrap_or(&[]),
            );
            for k in 0..len.min(n) {
                let at = (w + k) % n;
                i.l[at] = sa.get(k).copied().unwrap_or(0.0);
                if i.stereo {
                    i.r[at] = sb.get(k).copied().unwrap_or(0.0);
                }
            }
        }
        self.written += len as u64;
    }

    fn last_mark(&self) -> Option<RetroMark> {
        (self.mark_n > 0)
            .then(|| self.marks[(self.mark_w + self.marks.len() - 1) % self.marks.len()])
    }

    /// The first frame still held.
    pub fn oldest(&self) -> u64 {
        self.written.saturating_sub(self.frames as u64)
    }

    /// The marks, oldest first.
    pub fn marks(&self) -> Vec<RetroMark> {
        let n = self.marks.len();
        (0..self.mark_n)
            .map(|k| self.marks[(self.mark_w + n - self.mark_n + k) % n])
            .collect()
    }

    /// Frames `from..to` (absolute, within what is held) of input `k`:
    /// left and right (right empty for a mono input).
    pub fn read(&self, k: usize, from: u64, to: u64) -> (Vec<f32>, Vec<f32>) {
        let i = &self.ins[k];
        let (from, to) = (from.max(self.oldest()), to.min(self.written));
        let n = self.frames as u64;
        let get = |v: &Vec<f32>| -> Vec<f32> {
            if v.is_empty() {
                return Vec::new();
            }
            (from..to).map(|f| v[(f % n) as usize]).collect()
        };
        (get(&i.l), get(&i.r))
    }
}

/// Recording taps handed to the audio thread.
pub struct RecordSet {
    /// (track id, tap): the track's input (audio tracks).
    pub inputs: Vec<(u32, StreamTap)>,
    /// (track id, tap): a track's output after the fader (Live).
    pub outputs: Vec<(u32, StreamTap)>,
    pub master: Option<StreamTap>,
    /// The first sample to record (after the count-in).
    pub start: i64,
    /// Frames pushed so far.
    pub frames: u64,
    /// Auto punch (1.4.1): the range (timeline samples) where an armed
    /// track that monitors on AUTO hears its input; before and after it
    /// plays its clips, switching over `punch_h` either side.
    pub punch: Option<(i64, i64)>,
    pub punch_h: i64,
    /// Punch on the fly: recording starts where the transport is (no
    /// count-in, no jump) and punches in at once; `Cmd::FlyPunch` punches
    /// out and in again.
    pub fly: bool,
    /// Jump back for the count-in (off while the transport plays).
    pub count: bool,
    /// 1.5.0 recmode extras (`RecordX`).
    pub x: RecordX,
}

/// What a recording does besides 1.4.1's (1.5.0 record modes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordX {
    /// FROM CURSOR: the count-in is recorded too (hidden handles before
    /// the clip); `RecordSet::start` is where the count-in ends.
    pub handles: bool,
    /// REHEARSE: the punch pass plays and monitors like a recording,
    /// but nothing is written and the REC lamp stays off.
    pub rehearse: bool,
}

/// Where armed tracks on AUTO monitoring hear their input while a punch
/// records (tape style): up to 8 ranges of timeline samples, switched
/// with equal-power ramps of `h` either side of each edge.
#[derive(Clone, Copy, Debug)]
pub struct PunchMon {
    pub n: usize,
    pub r: [(i64, i64); 8],
    pub h: i64,
}

impl PunchMon {
    pub const NONE: PunchMon = PunchMon {
        n: 0,
        r: [(0, 0); 8],
        h: 0,
    };

    /// The input's share at timeline sample `s` (0 the clips, 1 the input).
    #[inline]
    pub fn input(&self, s: i64) -> f32 {
        let ramp = |a: i64| -> f32 {
            if self.h <= 0 {
                if s >= a {
                    1.0
                } else {
                    0.0
                }
            } else {
                ((s - (a - self.h)) as f32 / (2 * self.h) as f32).clamp(0.0, 1.0)
            }
        };
        let mut w = 0.0f32;
        for &(a, b) in &self.r[..self.n.min(8)] {
            let up = ramp(a);
            let down = if b == i64::MAX { 1.0 } else { 1.0 - ramp(b) };
            w = w.max(up.min(down));
        }
        w
    }
}

// 1.19 browse
/// How the sample panel's preview plays (`Cmd::PreviewOpts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewOpts {
    /// Its level (1: as rendered).
    pub gain: f32,
    /// Round and round until stopped.
    pub looped: bool,
    /// Frames of silence before it starts (to the next bar).
    pub wait: u64,
    /// Through this track's effects (None: after the master).
    pub track: Option<u32>,
}

impl Default for PreviewOpts {
    fn default() -> Self {
        PreviewOpts {
            gain: 1.0,
            looped: false,
            wait: 0,
            track: None,
        }
    }
}

pub enum Cmd {
    Program(Box<Program>),
    Slot(usize, Box<dyn Slot>),
    DropSlot(usize),
    Track(usize, Box<TrackRt>),
    DropTrack(usize),
    Play,
    Stop,
    Locate(i64),
    /// Start recording at `RecordSet::start` (the transport rolls from
    /// there, after the count-in).
    Record(Box<RecordSet>, bool),
    StopRecord,
    /// Punch on the fly: out when in, in again when out.
    FlyPunch,
    // 1.5.0 loop
    /// Signals sent straight to device outputs, alone there (a reamp DI,
    /// the loopback test's mix).
    Routes([Option<Route>; 2]),
    // 1.6.1 outs
    /// The monitor section (what only the listener hears).
    Monitor(super::monitor::MonitorCmd),
    LiveMode(bool),
    /// Go to part `i` (or the next one for -1) by the part's change rule.
    LiveGo(i64),
    LiveRecord(Box<RecordSet>),
    LiveRecordStop,
    /// The track (id) that gets MIDI input when no instrument is armed.
    InputTrack(u32),
    /// A MIDI message (the UI's keyboard, tests).
    Midi([u8; 3]),
    /// A MIDI message for one track's instrument only (the Edit view's
    /// piano keys and HEAR: the clip's own track, armed or not).
    MidiTo(u32, [u8; 3]),
    /// What each MIDI input port slot is for: 0 play, 1 controller only.
    PortRoles(Box<[u8; 64]>),
    /// Follow MIDI clock (on) from the input port slots in `ports` (a bit
    /// per slot), placing the transport `latency_ns` ahead (what the
    /// output delays, so the sound lines up with the leader's).
    Follow {
        on: bool,
        ports: u64,
        latency_ns: u64,
    },
    /// Latch automation: the parameter of slot (engine index) is held by
    /// a hand and its lane is not read while set.
    Touch(usize, usize, bool),
    Panic,
    /// Extra gains from pedals: master, click.
    Trims(f32, f32),
    /// 1.6.4 click: play one count of the click now (while stopped), in
    /// a sound, accented or not.
    ClickPreview(crate::model::ClickSound, bool),
    /// Follow another engine: skip (+) or repeat (-) frames.
    Nudge(i64),
    /// HEAT compare (A/B): the stages are heard clean at their loudness.
    HeatCompare(bool),
    /// A file heard from the sample panel (None: stop), mixed into the
    /// outputs after the master (never recorded or exported).
    Preview(Option<Box<niruaudio::preview::Clip>>),
    // 1.19 browse
    /// How the preview plays: its level, a loop, a wait before it starts
    /// (the next bar) and the track it plays through (its effects).
    PreviewOpts(PreviewOpts),
    /// Audio retro capture: the rings to fill from now on (None: off);
    /// the old ones come back (`Back::Retro`).
    Retro(Option<Box<Retro>>),
    /// Fade the device outputs to `gain` (0 or 1) over `frames`: a song
    /// change in a setlist goes silent before the project is swapped and
    /// comes back after, so nothing clicks.
    OutGain {
        gain: f32,
        frames: u32,
    },
    /// The reference in slot n for Mix A/B (None: unload it).
    Reference(u8, Option<Box<RefClip>>),
    /// Hear the reference instead of the mix (crossfaded in 20 ms).
    RefListen(bool),
    /// Slot n's gain (linear), matching its loudness to the mix.
    RefGain(u8, f32),
    // 1.20 refs
    /// The reference heard (a switch while heard fades out and in).
    RefSlot(u8),
    /// Slot n's loop region (frames into the song; None: the whole song
    /// at the song position).
    RefRegion(u8, Option<(usize, usize)>),
    /// COMPARE's tap of the master before the reference (None: off; the
    /// old one comes back, `Back::CompareTap`).
    CompareTap(Option<Arc<crate::refs::CompareTap>>),
    /// The header tuners' input rings (None: off); the old ones come
    /// back (`Back::Tuner`).
    Tuner(Option<std::sync::Arc<super::tuner::TunerTap>>),
    // 1.5.1 di
    /// SOUNDCHECK's input rings (None: off); the old ones come back as
    /// `Back::Tuner`.
    Soundcheck(Option<std::sync::Arc<super::tuner::TunerTap>>),
    // 1.9.0 hw
    /// A real-time render: the master (as an export hears it) into these
    /// buffers while the transport rolls (None: stop it); it comes back
    /// full, or the old one at once (`Back::Capture`).
    Capture(Option<Box<Capture>>),
    // 1.19 mix
    /// Slot `idx`'s MIX dry path (None: take it out); the old one comes
    /// back (`Back::Dry`).
    Dry(usize, Option<Box<crate::plugins::DryLine>>),
}

// 1.9.0 hw
/// A real-time render's buffers (`Cmd::Capture`): what the master plays,
/// from the first rolling frame, `main` frames and then (with `tail`) on
/// until a second below `floor` or the buffers are full.
pub struct Capture {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub at: usize,
    pub main: usize,
    pub tail: bool,
    pub floor: f32,
    pub quiet: usize,
    pub quiet_max: usize,
    /// Frames written (read by the control thread for the progress).
    pub progress: Arc<std::sync::atomic::AtomicUsize>,
    /// Filled (else given back early: cancelled).
    pub full: bool,
}

impl Capture {
    /// Buffers for `main` frames and a tail of at most `tail_max` (made
    /// off the audio thread).
    pub fn new(main: usize, tail: bool, tail_max: usize, rate: f32, floor: f32) -> Box<Capture> {
        let n = main + if tail { tail_max } else { 0 };
        Box::new(Capture {
            l: vec![0.0; n],
            r: vec![0.0; n],
            at: 0,
            main,
            tail,
            floor,
            quiet: 0,
            quiet_max: rate as usize,
            progress: Default::default(),
            full: false,
        })
    }

    /// One slice of the master; true when it is done.
    pub fn push(&mut self, l: &[f32], r: &[f32]) -> bool {
        let n = l.len().min(r.len()).min(self.l.len() - self.at);
        for k in 0..n {
            let (a, b) = (l[k], r[k]);
            let i = self.at + k;
            self.l[i] = a;
            self.r[i] = b;
            if i >= self.main {
                if a.abs() < self.floor && b.abs() < self.floor {
                    self.quiet += 1;
                } else {
                    self.quiet = 0;
                }
            }
        }
        self.at += n;
        self.progress.store(self.at, Ordering::Relaxed);
        let done = self.at >= self.l.len()
            || (self.at >= self.main && (!self.tail || self.quiet >= self.quiet_max));
        if done {
            self.full = true;
        }
        done
    }
}

/// A reference song at the engine's rate, played at the song position
/// instead of the mix while it is heard (never recorded or exported).
/// 1.20 refs: the samples are shared with the control thread, which
/// measures the loop region for COMPARE (the audio thread gives the clip
/// back, so it never frees them).
pub struct RefClip {
    pub l: Arc<Vec<f32>>,
    pub r: Arc<Vec<f32>>,
}

pub enum Back {
    Program(Box<Program>),
    Slot(Box<dyn Slot>),
    Track(Box<TrackRt>),
    Record(Box<RecordSet>),
    Preview(Box<niruaudio::preview::Clip>),
    Reference(Box<RefClip>),
    // 1.20 refs
    CompareTap(Arc<crate::refs::CompareTap>),
    Retro(Box<Retro>),
    Tuner(std::sync::Arc<super::tuner::TunerTap>),
    // 1.7.0 timing
    /// The plugin in slot `idx` reports another latency than before
    /// (a capture loaded): the host compensates it at the next `sync`.
    /// The last value is the plugin's `Shared` (its address), so a report
    /// from a slot replaced meanwhile is not taken for the new one.
    Latency(usize, u32, usize),
    // 1.9.0 hw
    /// A real-time render's buffers, full or cancelled.
    Capture(Box<Capture>),
    // 1.19 mix
    Dry(Box<crate::plugins::DryLine>),
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Event {
    #[default]
    None,
    /// MIDI that came in: the message, where the transport was, whether
    /// it played, the port slot.
    Midi {
        data: [u8; 3],
        sample: i64,
        playing: bool,
        port: u16,
        time_ns: u64,
    },
    /// Recording reached its first sample.
    RecordStarted { sample: i64 },
    /// The loop went round while recording: file frames so far.
    Looped { frames: u64 },
    /// Live moved to part `index`.
    Part { index: i64 },
    /// The transport stopped at `sample`.
    Stopped { sample: i64 },
    /// Punch on the fly: punched in (`on`) or out at timeline `sample`.
    Punch { sample: i64, on: bool },
    /// A 100 ms loudness block of the master (mean square).
    Hop(f64),
}

// 1.5.0 loop
/// A signal sent straight to one device output channel, with nothing else
/// there (`Cmd::Routes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    /// A track's clips as they play, before its effects and fader (a
    /// reamp DI); None: the mix as main L hears it.
    pub src: Option<u32>,
    /// 0 main L, 1 main R, 2 cue L, 3 cue R. Any route to a cue channel
    /// takes both cue channels (nothing else is heard there).
    pub out: u8,
}

pub struct Rt {
    pub rate: f32,
    /// Rendering offline (told to the plugins).
    pub offline: bool,
    prog: Option<Box<Program>>,
    slots: Vec<Option<Box<dyn Slot>>>,
    // 1.7.0 timing
    /// The latency each slot reported last (`Back::Latency`).
    slot_lat: Vec<u32>,
    tracks: Vec<Option<Box<TrackRt>>>,
    /// 1.16.0: frames since a track last started warming (`prewake`).
    prewake_since: i64,
    cmds: Rx<Cmd>,
    back: Tx<Back>,
    events: Tx<Event>,
    pub status: Arc<Status>,
    midi: Option<niruio::midi::MidiReader>,
    port_roles: [u8; 64],
    /// Live MIDI of this block for the input track (offsets 0).
    live: Vec<Note>,
    /// Live MIDI of this block for one track each (track id, note).
    live_to: Vec<(u32, Note)>,
    /// Note-offs held back to the next block because their note-on came
    /// in this one (track id, 0 = the input track): a tap shorter than a
    /// block still sounds, as it does with sample-accurate timing.
    live_defer: Vec<(u32, Note)>,
    input_track: u32,
    pos: i64,
    playing: bool,
    rec: Option<Box<RecordSet>>,
    rec_looping: bool,
    rec_started: bool,
    /// Where the count-in ends (the cue: the take's first beat) and
    /// whether the transport got there; with handles recording starts
    /// before it.
    cue: i64,
    cued: bool,
    /// Turns of the loop since play started (0 in every export): the
    /// pass a note's chance is decided for.
    pass: u32,
    /// 1.16 drums2: slices processed (KIT OUTPUTS read an instrument's
    /// extra outputs only when it ran in this one).
    slice: u64,
    live_rec: Option<Box<RecordSet>>,
    live_mode: bool,
    live_next: i64,
    live_at: i64,
    /// A crossfade after a Live jump: the old position, frames left, all.
    xfade: Option<(i64, usize, usize)>,
    /// Tape-style monitoring of the punch that records (`PunchMon`).
    punch_mon: PunchMon,
    touched: Vec<(usize, usize)>,
    limiter: Limiter,
    tp: TruePeak,
    loud: Loudness,
    /// Frames the stopped master has been all zero: past `QUIET_MASTER`
    /// seconds the limiter and the meters rest (their states have settled).
    pub(crate) master_quiet: usize,
    click: Click,
    click_buf: Vec<f32>,
    // 1.7.0 timing
    /// The click's delay line: the click (and the voice cues on it) comes
    /// out `Program::mix_delay` late, as the mix does, so the two agree
    /// at the outputs and a take lined up with the mix is lined up with
    /// the click too.
    click_ring: Vec<f32>,
    click_w: usize,
    /// Voice cues (they ride on the click).
    voice: super::voice::Player,
    master_trim: f32,
    click_trim: f32,
    /// 1.6.4 click: a count to play now while stopped (the CLICK menu's
    /// preview): the sound and whether it is the accent.
    click_preview: Option<(crate::model::ClickSound, bool)>,
    mgl: f32,
    panic: bool,
    nudge: i64,
    /// HEAT on the summing bus, and COMPARE.
    heat_bus: super::heat::HeatStage,
    heat_compare: bool,
    preview: Option<Box<niruaudio::preview::Clip>>,
    preview_at: usize,
    // 1.19 browse
    preview_opts: PreviewOpts,
    /// Frames left before the preview starts.
    preview_wait: usize,
    /// This slice of the preview (BLOCK long).
    pv_l: Box<[f32]>,
    pv_r: Box<[f32]>,
    // 1.5.0 loop
    routes: [Option<Route>; 2],
    route_m: Box<[f32]>,
    route_l: Box<[f32]>,
    route_r: Box<[f32]>,
    /// The device outputs' gain, where it goes and by how much a frame.
    out_gain: f32,
    out_to: f32,
    out_step: f32,
    /// Mix A/B: the references (1.20 refs: four slots), whether one is
    /// heard, each one's gain, the gain heard (smoothed) and the
    /// crossfade between the mix (0) and it (1).
    refs: [Option<Box<RefClip>>; crate::refs::SLOTS],
    ref_on: bool,
    ref_gains: [f32; crate::refs::SLOTS],
    ref_g: f32,
    ref_x: f32,
    /// 1.20 refs: the slot heard and the one asked for (a switch fades
    /// out, then in), each slot's loop region, and where the song
    /// position started rolling last (a region plays from its start
    /// there) with the position the next slice continues at.
    ref_slot: u8,
    ref_want: u8,
    ref_regions: [Option<(usize, usize)>; crate::refs::SLOTS],
    ref_anchor: i64,
    ref_next: i64,
    ref_rolled: bool,
    cmp_tap: Option<Arc<crate::refs::CompareTap>>,
    /// MIDI clock in: the leader's position and tempo, which ports it may
    /// come from, the output delay, and whether the leader started the
    /// transport (its Stop stops it then).
    clock_in: niruio::clockin::ClockIn,
    tick_fit: TickFit,
    follow: bool,
    follow_ports: u64,
    follow_lat: u64,
    follow_rolling: bool,
    retro: Option<Box<Retro>>,
    tuner: Option<std::sync::Arc<super::tuner::TunerTap>>,
    // 1.5.1 di
    soundcheck: Option<std::sync::Arc<super::tuner::TunerTap>>,
    /// Part morphing: the values now, where the glide started from, the
    /// part reached (or gliding to), the targets' signature, frames left
    /// of the glide and its length, and whether values moved this slice.
    mcur: Vec<f32>,
    mfrom: Vec<f32>,
    mpart: i64,
    msig: u64,
    mleft: i64,
    mtotal: i64,
    mdirty: bool,
    /// Worker threads for the tracks (None: this thread does all).
    pool: Option<super::pool::Pool>,
    /// 1.5.2 perf-dsp: the CPUs for the audio thread, applied (once) at
    /// the next block of a live device (engine/topo.rs).
    pin: Option<super::topo::Mask>,
    /// 1.17: the audio thread keeps to the pool's CPUs (the mask applied).
    pinned: bool,
    /// Whether this (the calling) thread is real time: 0 not known yet,
    /// 1 no, 2 yes.
    caller_rt: u8,
    /// 1.15.1: when the audio thread's class is read again (`mono_ns`):
    /// soon while it is not real time (rtkit or PipeWire raise it after
    /// the first blocks), rarely once it is.
    rt_check_ns: u64,
    /// The audio thread priority the workers were last told (-1: none).
    rt_followed: i32,
    /// Whether the workers take a slice.
    switch: ParSwitch,
    /// The pool's stall count at the last slice.
    stalls_seen: u64,
    // 1.6.1 outs
    /// Cue mixes and the monitor section.
    studio: Box<super::monitor::Studio>,
    // 1.6.1 mod
    /// The modulators' values in this slice.
    mrows: Box<super::modrt::ModRows>,
    // 1.9.0 hw
    /// A real-time render taking the master.
    capture: Option<Box<Capture>>,
    // 1.18 antic
    /// Anticipative rendering (None: off).
    ahead: Option<Box<super::ahead::Ahead>>,
    /// A command that waits for the producer's lock (the next block).
    cmd_pending: Option<Cmd>,
    /// The audio thread holds the producer's lock (until the block ends),
    /// and wanted it this block without getting it.
    ahead_locked: bool,
    ahead_need: bool,
}

impl Drop for Rt {
    fn drop(&mut self) {
        // The producer thread reads the slots and track states: it stops
        // before they go.
        self.ahead = None;
    }
}

/// The worker-thread switch: on while one thread would need more than
/// `PAR_ON` of real time for the tracks, off again under `PAR_OFF`.
/// Its estimate is one thread's time: measured while one thread works,
/// and by a single-thread probe slice about every `PROBE_SECS` while the
/// workers work (their summed time runs long from contention and
/// wake-ups, so it is only trusted to say "low": under `PAR_OFF` it
/// switches off at once; over `probe_max` no probe is risked).
#[derive(Clone, Debug, Default)]
pub struct ParSwitch {
    /// The workers are in use.
    pub par: bool,
    /// Always use the workers (tests, `NIRUDAW_DSP_PARALLEL=always`).
    pub always: bool,
    /// 1.16.1 perf: never use them (`NIRUDAW_DSP_PARALLEL=never`).
    pub never: bool,
    /// Frames the workers stay on after a heavy single slice.
    pub hold: i64,
    /// One thread's time for the tracks, share of real time (smoothed).
    pub work: f32,
    /// The workers' summed time, share of real time (smoothed).
    pub work_par: f32,
    /// Frames to the next probe slice while on workers.
    pub probe_in: i64,
    /// 1.16.2: frames the workers stay off after a stall (the audio
    /// thread had to nap for a held-up worker).
    pub cool: i64,
}

/// Seconds the workers stay off after a stall.
pub const STALL_COOL_SECS: f32 = 10.0;

impl ParSwitch {
    /// Before a slice of `len` frames (with a pool and work worth
    /// sharing): (use the workers, this slice is a single-thread probe).
    pub fn plan(&mut self, len: usize, rate: f32) -> (bool, bool) {
        if self.cool > 0 {
            self.cool -= len as i64;
            return (false, false);
        }
        if self.always {
            return (true, false);
        }
        if self.never {
            return (false, false);
        }
        if !self.par {
            return (false, false);
        }
        self.probe_in -= len as i64;
        if self.probe_in <= 0 && self.work_par < probe_max(len) {
            self.probe_in = (PROBE_SECS * rate) as i64;
            return (false, true);
        }
        (true, false)
    }

    /// The audio thread had to nap for a held-up worker: one thread
    /// does the tracks for `STALL_COOL_SECS` (also with `always`).
    pub fn stalled(&mut self, rate: f32) {
        self.cool = (STALL_COOL_SECS * rate) as i64;
        self.par = false;
        self.hold = 0;
    }

    /// After the slice: the tracks took `share` of its real time, on
    /// the workers or not, as a probe or not.
    pub fn learn(&mut self, share: f32, len: usize, rate: f32, on_workers: bool, probe: bool) {
        let a = (len as f32 / (WORK_TAU * rate)).min(1.0);
        if on_workers {
            self.work_par += (share - self.work_par) * a;
            self.work = self.work.min(self.work_par);
        } else if probe {
            self.work += (share - self.work) * 0.5;
        } else {
            self.work += (share - self.work) * a;
            self.work_par = self.work;
        }
        let was = self.par;
        // 1.16.1 perf: one heavy slice on one thread at a small block.
        if !on_workers && len <= 256 && share > PAR_PEAK {
            self.hold = (PEAK_HOLD * rate) as i64;
            // 1.17 perf: and one thread's time is at least that. The
            // estimate falls on the workers (their summed time only says
            // "low") but never rises there: switched on by the hold while
            // the average was still low (the first heavy blocks), it
            // stayed low, and when the hold ran out the switch went off,
            // one thread carried a slice at 76 % of the block on studio,
            // the hold came on again: one dropout every 10 s at 128.
            self.work = self.work.max(share);
        } else {
            self.hold -= len as i64;
        }
        self.par = if was {
            self.work > par_off(len) || self.hold > 0
        } else {
            self.work > par_on(len) || self.hold > 0
        };
        if self.par && !was {
            self.probe_in = (PROBE_SECS * rate) as i64;
            self.work_par = self.work;
        }
    }
}

/// Stereo buffers of `BLOCK` frames for the device side.
pub type Outs<'a> = [&'a mut [f32]; 4];

impl Rt {
    pub fn new(
        rate: f32,
        cmds: Rx<Cmd>,
        back: Tx<Back>,
        events: Tx<Event>,
        status: Arc<Status>,
        midi: Option<niruio::midi::MidiReader>,
    ) -> Rt {
        Rt {
            rate,
            offline: false,
            prog: None,
            slots: (0..MAX_SLOTS).map(|_| None).collect(),
            slot_lat: vec![0; MAX_SLOTS],
            tracks: (0..MAX_TRACKS).map(|_| None).collect(),
            prewake_since: i64::MAX,
            cmds,
            back,
            events,
            status,
            midi,
            port_roles: [0; 64],
            live: Vec::with_capacity(512),
            live_to: Vec::with_capacity(256),
            live_defer: Vec::with_capacity(256),
            input_track: 0,
            slice: 0,
            pos: 0,
            playing: false,
            rec: None,
            rec_looping: false,
            rec_started: false,
            cue: 0,
            cued: false,
            pass: 0,
            live_rec: None,
            live_mode: false,
            live_next: -1,
            live_at: -1,
            xfade: None,
            punch_mon: PunchMon::NONE,
            touched: Vec::with_capacity(256),
            limiter: Limiter::new(rate),
            tp: TruePeak::new(),
            loud: Loudness::new(rate),
            master_quiet: 0,
            click: Click::new(rate),
            click_buf: vec![0.0; BLOCK],
            click_ring: vec![0.0; CLICK_RING],
            click_w: 0,
            voice: Default::default(),
            master_trim: 1.0,
            click_trim: 1.0,
            click_preview: None,
            mgl: -1.0,
            panic: false,
            nudge: 0,
            heat_bus: super::heat::HeatStage::new(rate, 1, true),
            heat_compare: false,
            preview: None,
            preview_at: 0,
            preview_opts: PreviewOpts::default(),
            preview_wait: 0,
            pv_l: vec![0.0; BLOCK].into_boxed_slice(),
            pv_r: vec![0.0; BLOCK].into_boxed_slice(),
            routes: [None; 2],
            route_m: vec![0.0; BLOCK].into_boxed_slice(),
            route_l: vec![0.0; BLOCK].into_boxed_slice(),
            route_r: vec![0.0; BLOCK].into_boxed_slice(),
            out_gain: 1.0,
            out_to: 1.0,
            out_step: 0.0,
            refs: Default::default(),
            ref_on: false,
            ref_gains: [1.0; crate::refs::SLOTS],
            ref_g: 1.0,
            ref_x: 0.0,
            ref_slot: 0,
            ref_want: 0,
            ref_regions: [None; crate::refs::SLOTS],
            ref_anchor: 0,
            ref_next: i64::MIN,
            ref_rolled: false,
            cmp_tap: None,
            clock_in: niruio::clockin::ClockIn::new(),
            tick_fit: TickFit::new(),
            follow: false,
            follow_ports: 0,
            follow_lat: 0,
            follow_rolling: false,
            retro: None,
            tuner: None,
            soundcheck: None,
            mcur: Vec::with_capacity(MAX_MORPH),
            mfrom: Vec::with_capacity(MAX_MORPH),
            mpart: -1,
            msig: 0,
            mleft: 0,
            mtotal: 0,
            mdirty: false,
            pool: None,
            pin: None,
            pinned: false,
            caller_rt: 0,
            rt_check_ns: 0,
            rt_followed: -1,
            switch: ParSwitch::default(),
            stalls_seen: 0,
            studio: super::monitor::Studio::new(rate),
            mrows: super::modrt::ModRows::new(),
            capture: None,
            ahead: None,
            cmd_pending: None,
            ahead_locked: false,
            ahead_need: false,
        }
    }

    /// 1.15.1: read the audio thread's class (two system calls) and let
    /// the workers follow its priority. While it is not real time this
    /// runs every `RT_RECHECK_NS` (rtkit or the sound server may raise
    /// the thread after its first block), once it is every `RT_KEEP_NS`,
    /// so a changed priority is followed too; never every block. 1.15
    /// read it once, through glibc's cached copy and without dropping
    /// `SCHED_RESET_ON_FORK`, and so kept "not real time" on PipeWire's
    /// FIFO data loop for good (`pool::this_thread_priority`).
    fn check_rt(&mut self, now: u64) {
        let prio = super::pool::this_thread_priority();
        self.caller_rt = if prio > 0 { 2 } else { 1 };
        self.rt_check_ns = now + if prio > 0 { RT_KEEP_NS } else { RT_RECHECK_NS };
        self.status.audio_prio.store(prio, Ordering::Relaxed);
        if prio != self.rt_followed {
            self.rt_followed = prio;
            if let Some(p) = self.pool.as_ref() {
                p.follow(prio);
            }
        }
    }

    /// Process tracks with these worker threads from now on (made off
    /// the audio thread; None: this thread alone).
    /// `always`: use them for every slice (tests), else only while one
    /// thread would be short of time (`PAR_ON`, until under `PAR_OFF`).
    pub fn set_pool(&mut self, pool: Option<super::pool::Pool>, always: bool) {
        // 1.16.2 quit fix: the audio thread keeps off the cores the
        // workers are pinned to (see `pool`).
        let own = pool.as_ref().and_then(|p| p.audio_mask());
        self.stalls_seen = pool.as_ref().map(|p| p.stalls()).unwrap_or(0);
        self.pool = pool;
        // The next block reads its thread's class again (the workers
        // follow its priority).
        self.caller_rt = 0;
        self.rt_check_ns = 0;
        self.rt_followed = -1;
        // 1.5.2 perf-dsp: a live device's audio thread keeps to the fast
        // cores (made here, off the audio thread).
        self.pinned = false;
        self.pin = if always {
            None
        } else {
            own.or_else(super::topo::audio_mask)
        };
        let env = parallel_from_env();
        self.switch = ParSwitch {
            always: always || env == Some(true),
            never: env == Some(false),
            ..ParSwitch::default()
        };
    }

    /// The worker threads (0: none).
    pub fn workers(&self) -> usize {
        self.pool.as_ref().map(|p| p.workers()).unwrap_or(0)
    }

    /// Whether the workers took the last slice.
    pub fn on_workers(&self) -> bool {
        self.status.dsp_workers.load(Ordering::Relaxed) > 0
    }

    /// Allocations the worker threads made (tests).
    #[cfg(test)]
    pub fn worker_allocs(&self) -> u64 {
        self.pool.as_ref().map(|p| p.worker_allocs()).unwrap_or(0)
    }

    /// The output's delay (the master limiter's look-ahead).
    pub fn latency(&self) -> usize {
        self.limiter.latency()
    }

    fn give_back(&mut self, b: Back) {
        // The garbage queue is large; if it is ever full the value is
        // leaked rather than freed here.
        if let Err(b) = self.back.push(b) {
            std::mem::forget(b);
        }
    }

    fn event(&mut self, e: Event) {
        let _ = self.events.push(e);
    }

    /// Every instrument ends its notes at its next block (1.18 antic:
    /// the tracks rendered ahead end theirs where the producer jumps).
    fn flush_notes(&mut self) {
        let ahead = self.ahead.as_deref();
        for (r, t) in self.tracks.iter_mut().enumerate() {
            if ahead.is_some_and(|a| a.state[r] == super::ahead::AHEAD) {
                continue;
            }
            if let Some(t) = t.as_deref_mut() {
                t.flush = true;
                t.chase = true;
            }
        }
    }

    fn jump(&mut self, to: i64) {
        if to != self.pos {
            self.pos = to;
            self.flush_notes();
            if let Some(a) = self.ahead.as_deref_mut() {
                a.seg_ok = false;
            }
        }
    }

    // 1.18 antic
    /// Turn anticipative rendering on (`cfg`) or off, with a producer
    /// thread (`thread`; tests without one pump it themselves). Made off
    /// the audio thread, before the device starts.
    pub fn set_ahead(&mut self, cfg: Option<super::ahead::Config>, thread: bool) {
        self.ahead = None;
        self.ahead = cfg.map(|c| {
            super::ahead::Ahead::new(
                c,
                self.rate,
                self.status.clone(),
                self.tracks.as_mut_ptr(),
                self.tracks.len(),
                self.slots.as_mut_ptr(),
                self.slots.len(),
                thread,
            )
        });
    }

    /// The anticipative renderer (tests).
    // 1.19 mix
    /// The program playing now (tests).
    #[cfg(test)]
    pub fn program(&self) -> Option<&Program> {
        self.prog.as_deref()
    }

    pub fn ahead(&self) -> Option<&super::ahead::Ahead> {
        self.ahead.as_deref()
    }

    /// Take the producer's lock for the rest of this block (never waits).
    fn ahead_lock(&mut self) -> bool {
        if self.ahead_locked {
            return true;
        }
        let Some(a) = self.ahead.as_deref() else {
            return false;
        };
        if a.shared.try_lock() {
            a.shared.want_lock(false);
            self.ahead_locked = true;
            true
        } else {
            a.shared.want_lock(true);
            self.ahead_need = true;
            false
        }
    }

    /// Whether command `c` changes what the producer reads (it waits for
    /// the lock while tracks are ahead).
    fn ahead_guards(&self, c: &Cmd) -> bool {
        self.ahead.as_deref().is_some_and(|a| a.nahead > 0)
            && matches!(
                c,
                Cmd::Program(_)
                    | Cmd::Slot(..)
                    | Cmd::DropSlot(_)
                    | Cmd::Track(..)
                    | Cmd::DropTrack(_)
            )
    }

    /// Track (state index) `r` is live again.
    fn ahead_release(&mut self, r: usize) {
        let locked = self.ahead_locked;
        let Some(a) = self.ahead.as_deref_mut() else {
            return;
        };
        if r < a.state.len() && a.state[r] == super::ahead::AHEAD {
            a.state[r] = super::ahead::LIVE;
            a.nahead -= 1;
            if locked {
                // SAFETY: the lock is held.
                unsafe { a.shared.prod().own(r, false) };
            }
        }
    }

    /// Which slots belong to tracks ahead (the audio thread leaves them).
    fn ahead_slots(&mut self) {
        let Some(a) = self.ahead.as_deref_mut() else {
            return;
        };
        a.slot_owned.iter_mut().for_each(|x| *x = false);
        if a.nahead == 0 {
            return;
        }
        if let Some(p) = self.prog.as_deref() {
            for t in &p.tracks {
                if t.rt < a.state.len() && a.state[t.rt] == super::ahead::AHEAD {
                    for &i in t.gens.iter().chain(t.instrument.iter()).chain(t.fx.iter()) {
                        if let Some(x) = a.slot_owned.get_mut(i) {
                            *x = true;
                        }
                    }
                }
            }
        }
    }

    /// Whether the transport rolls at this block (the project plays:
    /// not in a plain count-in).
    fn rolls(&self) -> bool {
        let counting = self.rec.is_some() && !self.cued && self.pos < self.cue;
        let pre_roll = self.prog.as_deref().is_some_and(|p| p.pre_roll);
        self.playing && (!counting || pre_roll)
    }

    /// Before the slices of a device block of `n` frames: publish what
    /// is wanted ahead, give tracks back, prime the ring. True: hold the
    /// transport this block (the ring primes).
    fn ahead_prepare(&mut self, n: usize, now: u64) -> bool {
        use super::ahead::{AHEAD, LIVE, WORDS};
        let Some(a) = self.ahead.take() else {
            return false;
        };
        let sh = a.shared.clone();
        sh.blk.store(n.min(BLOCK), Ordering::Relaxed);
        let global = !self.offline
            && !self.live_mode
            && !self.follow
            && !self.heat_compare
            && self.prog.as_deref().is_some_and(|p| p.only.is_none());
        // What may be ahead now (the live MIDI input decides per block).
        let mut want = [0u64; WORDS];
        if global {
            if let Some(p) = self.prog.as_deref() {
                let by_arm = p.armed_instruments > 0;
                for t in &p.tracks {
                    if !t.ahead_ok || t.rt >= MAX_TRACKS {
                        continue;
                    }
                    let root = p.tracks.get(t.ahead_root).unwrap_or(t);
                    let live = root.kind == TrackKind::Instrument
                        && if by_arm {
                            root.live_armed
                        } else {
                            root.live_from == self.input_track
                        };
                    if !live {
                        want[t.rt / 64] |= 1 << (t.rt % 64);
                    }
                }
            }
        }
        for (w, v) in sh.want.iter().zip(want) {
            w.store(v, Ordering::Relaxed);
        }
        self.ahead = Some(a);
        if self
            .ahead
            .as_deref()
            .is_some_and(|a| a.nahead > 0 && (a.take_back || !global))
            && self.ahead_lock()
        {
            self.ahead_take_back();
        }
        let Some(mut a) = self.ahead.take() else {
            return false;
        };
        if a.nahead == 0 {
            a.take_back = false;
        }
        let recording = self.rec_started && self.rec.is_some();
        let rolls = self.rolls();
        let mut hold = false;
        if global && self.playing && !a.seg_ok && self.prog.is_some() {
            if recording {
                // A take never waits: the tracks go on live.
                if a.nahead > 0 {
                    a.take_back = true;
                }
                a.seg_ok = true;
            } else {
                if a.priming == 0 {
                    self.ahead = Some(a);
                    let locked = self.ahead_lock();
                    a = self.ahead.take().expect("ahead");
                    if locked {
                        // Where the transport rolls from: the cue in a plain
                        // count-in, else here.
                        let pre_roll = self.prog.as_deref().is_some_and(|p| p.pre_roll);
                        let from =
                            if self.rec.is_some() && !self.cued && self.pos < self.cue && !pre_roll
                            {
                                self.cue
                            } else {
                                self.pos
                            };
                        // SAFETY: the lock is held.
                        let pr = unsafe { sh.prod() };
                        sh.clear();
                        a.off = 0;
                        pr.pos = from;
                        pr.pass = self.pass;
                        pr.serial = pr.serial.wrapping_add(1);
                        pr.w = 0;
                        pr.prog = self
                            .prog
                            .as_deref()
                            .map(|p| p as *const Program)
                            .unwrap_or(std::ptr::null());
                        for r in 0..MAX_TRACKS {
                            let wanted = sh.wants(r);
                            let has = self.tracks.get(r).is_some_and(|x| x.is_some());
                            if a.state[r] == LIVE && wanted && has {
                                a.state[r] = AHEAD;
                                a.nahead += 1;
                                pr.own(r, true);
                            }
                            if a.state[r] == AHEAD {
                                if let Some(t) =
                                    self.tracks.get_mut(r).and_then(|x| x.as_deref_mut())
                                {
                                    t.flush = true;
                                    t.chase = true;
                                }
                            }
                        }
                        self.status.ahead_primes.fetch_add(1, Ordering::Relaxed);
                        if a.nahead == 0 {
                            a.seg_ok = true;
                        } else {
                            a.priming = now.max(1);
                        }
                    } else {
                        hold = rolls;
                    }
                }
                if a.priming > 0 {
                    let k = (4 * n).max(1024).min(sh.target) as u64;
                    if sh.depth() >= k {
                        a.seg_ok = true;
                        a.priming = 0;
                    } else if now.saturating_sub(a.priming) > super::ahead::PRIME_TIMEOUT_NS {
                        a.seg_ok = true;
                        a.priming = 0;
                        self.status.ahead_timeouts.fetch_add(1, Ordering::Relaxed);
                    } else {
                        hold = rolls;
                    }
                }
            }
        }
        sh.active
            .store(a.nahead > 0 && self.playing && global, Ordering::Release);
        self.ahead = Some(a);
        self.ahead_slots();
        if hold {
            self.status.ahead_holds.fetch_add(1, Ordering::Relaxed);
        }
        hold
    }

    /// A slice may not reach past the ring's head chunk (so a track leaves
    /// at a chunk's start and the slices line up with the chunks).
    fn ahead_limit(&self, len: usize) -> usize {
        let Some(a) = self.ahead.as_deref() else {
            return len;
        };
        if a.nahead == 0 || !self.rolls() {
            return len;
        }
        let s = &*a.shared;
        let h = s.head.load(Ordering::Relaxed);
        if h == s.tail.load(Ordering::Acquire) {
            return len;
        }
        let d = s.desc(h);
        len.min((d.len as usize).saturating_sub(a.off).max(1))
    }

    /// After the block: the lock back, the counters, wake the producer.
    fn ahead_end(&mut self) {
        let locked = std::mem::take(&mut self.ahead_locked);
        let need = std::mem::take(&mut self.ahead_need);
        let Some(a) = self.ahead.as_deref() else {
            return;
        };
        let s = &*a.shared;
        if locked {
            s.unlock();
        }
        s.want_lock(need && !locked);
        let d = s.depth();
        self.status.ahead_depth.store(d, Ordering::Relaxed);
        if a.nahead > 0 && self.playing && a.seg_ok {
            self.status.ahead_low.fetch_min(d, Ordering::Relaxed);
        }
        self.status
            .ahead_tracks
            .store(a.nahead as u32, Ordering::Relaxed);
        // 1.19 cpu: which tracks are ahead, for the Mix view's marks.
        if self.status.fx_time.load(Ordering::Relaxed) {
            let mut bits = [0u64; super::ahead::WORDS];
            if a.nahead > 0 {
                for (r, st) in a.state.iter().enumerate().take(MAX_TRACKS) {
                    if *st == super::ahead::AHEAD {
                        bits[r / 64] |= 1 << (r % 64);
                    }
                }
            }
            for (w, b) in self.status.ahead_bits.iter().zip(bits) {
                w.store(b, Ordering::Relaxed);
            }
        }
        a.wake();
    }

    /// The slice at `pos` (`len` frames, rolling or not): each track's
    /// mode, the ring's place. Returns (the shared ring, where the slice
    /// is in it, whether it plays from the ring). Tracks whose chunk no
    /// longer holds them are live again from here.
    // 1.19 browse
    /// This slice of the preview into `pv_l`, `pv_r` (its wait, its loop
    /// and its level); false when none plays.
    fn preview_fill(&mut self, len: usize) -> bool {
        let Some(pv) = self.preview.as_deref() else {
            return false;
        };
        let n = pv.l.len().min(pv.r.len());
        let len = len.min(BLOCK);
        let g = self.preview_opts.gain;
        let (pl, pr) = (&mut self.pv_l[..len], &mut self.pv_r[..len]);
        let mut k = 0;
        if self.preview_wait > 0 {
            let w = self.preview_wait.min(len);
            pl[..w].fill(0.0);
            pr[..w].fill(0.0);
            self.preview_wait -= w;
            k = w;
        }
        while k < len {
            if self.preview_at >= n {
                if self.preview_opts.looped && n > 0 {
                    self.preview_at = 0;
                } else {
                    pl[k..].fill(0.0);
                    pr[k..].fill(0.0);
                    break;
                }
            }
            let m = (len - k).min(n - self.preview_at);
            for j in 0..m {
                pl[k + j] = pv.l[self.preview_at + j] * g;
                pr[k + j] = pv.r[self.preview_at + j] * g;
            }
            self.preview_at += m;
            k += m;
        }
        true
    }

    fn ahead_slice(
        &mut self,
        prog: &Program,
        pos: i64,
        len: usize,
        rolling: bool,
    ) -> (*const super::ahead::Shared, usize, bool) {
        use super::ahead::{AHEAD, LIVE, MODE_LIVE, MODE_RING, MODE_SILENT};
        let nahead = self.ahead.as_deref().map(|a| a.nahead).unwrap_or(0);
        if nahead == 0 {
            return (std::ptr::null(), 0, false);
        }
        let sh = self.ahead.as_deref().expect("ahead").shared.clone();
        let s = &*sh;
        let mut head = None;
        if rolling {
            let block_ns = len as f64 / self.rate as f64 * 1e9;
            let wait = self.ahead.as_deref().map_or(0.0, |a| a.cfg.wait);
            let t0 = mono_ns();
            let mut tried = false;
            loop {
                let h = s.head.load(Ordering::Relaxed);
                if h != s.tail.load(Ordering::Acquire) {
                    head = Some(s.desc(h));
                    break;
                }
                // Empty: render it here (the producer was late), or wait a
                // little for the chunk the producer is inside.
                if !tried && self.ahead_lock() {
                    tried = true;
                    if s.head.load(Ordering::Relaxed) != s.tail.load(Ordering::Acquire) {
                        // The producer published it while the lock was
                        // being taken.
                        continue;
                    }
                    // SAFETY: the lock is held.
                    let pr = unsafe { s.prod() };
                    if pr.pos == pos && pr.pass == self.pass {
                        // SAFETY: as above; nothing else renders now.
                        if unsafe { super::ahead::render_now(s, self.pool.as_ref()) } {
                            self.status.ahead_inline.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    }
                    break;
                }
                if tried || mono_ns().saturating_sub(t0) as f64 > wait * block_ns {
                    break;
                }
                std::hint::spin_loop();
            }
            let off = self.ahead.as_deref().map(|a| a.off).unwrap_or(0);
            match head {
                Some(d) if d.pos + off as i64 == pos && d.pass == self.pass => {}
                Some(_) => {
                    // The ring went another way (a loop or position
                    // changed): prime again, or (in a take) go on live.
                    self.status.ahead_resyncs.fetch_add(1, Ordering::Relaxed);
                    head = None;
                    let recording = self.rec_started && self.rec.is_some();
                    if recording {
                        if self.ahead_lock() {
                            self.ahead_take_back();
                        } else if let Some(a) = self.ahead.as_deref_mut() {
                            a.take_back = true;
                        }
                    } else if let Some(a) = self.ahead.as_deref_mut() {
                        a.seg_ok = false;
                    }
                }
                None => {
                    self.status.ahead_underruns.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        let Some(mut a) = self.ahead.take() else {
            return (std::ptr::null(), 0, false);
        };
        let mut flipped = false;
        for t in &prog.tracks {
            let r = t.rt;
            if r >= a.state.len() {
                continue;
            }
            a.mode[r] = if a.state[r] != AHEAD {
                MODE_LIVE
            } else {
                match head.as_ref() {
                    Some(d) if d.has(r) => MODE_RING,
                    Some(_) => {
                        // The producer let it go at this chunk: live from
                        // here, its plugins where the producer left them.
                        a.state[r] = LIVE;
                        a.nahead -= 1;
                        flipped = true;
                        MODE_LIVE
                    }
                    None => MODE_SILENT,
                }
            };
        }
        let at = head.map(|d| d.at as usize + a.off).unwrap_or(0);
        let plays = head.is_some();
        self.ahead = Some(a);
        if flipped {
            self.ahead_slots();
        }
        (sh.as_ref() as *const super::ahead::Shared, at, plays)
    }

    /// After a slice played from the ring: move on in it.
    fn ahead_played(&mut self, len: usize) {
        let Some(a) = self.ahead.as_deref_mut() else {
            return;
        };
        let s = &*a.shared;
        let h = s.head.load(Ordering::Relaxed);
        if h == s.tail.load(Ordering::Acquire) {
            return;
        }
        let d = s.desc(h);
        a.off += len;
        s.played.fetch_add(len as u64, Ordering::AcqRel);
        if a.off >= d.len as usize {
            a.off = 0;
            s.consumed.fetch_add(d.cost as u64, Ordering::AcqRel);
            s.head.store(h.wrapping_add(1), Ordering::Release);
        }
    }

    /// Give every track ahead back to the audio thread (the lock held):
    /// they go on live from where the producer left them.
    fn ahead_take_back(&mut self) {
        let Some(a) = self.ahead.as_deref_mut() else {
            return;
        };
        // SAFETY: the caller holds the lock.
        let pr = unsafe { a.shared.prod() };
        for r in 0..a.state.len() {
            if a.state[r] == super::ahead::AHEAD {
                a.state[r] = super::ahead::LIVE;
                if let Some(t) = self.tracks.get_mut(r).and_then(|x| x.as_deref_mut()) {
                    t.flush = true;
                    t.chase = true;
                }
            }
            pr.own(r, false);
        }
        a.nahead = 0;
        a.shared.clear();
        a.off = 0;
        a.seg_ok = false;
        a.priming = 0;
        a.take_back = false;
        a.slot_owned.iter_mut().for_each(|x| *x = false);
    }

    fn commands(&mut self) {
        let mut slots_moved = false;
        loop {
            let c = match self.cmd_pending.take() {
                Some(c) => c,
                None => match self.cmds.pop() {
                    Some(c) => c,
                    None => break,
                },
            };
            // 1.18 antic: what the producer reads changes only while it
            // is outside a chunk (else at a later block, in order).
            if self.ahead_guards(&c) {
                if !self.ahead_lock() {
                    self.cmd_pending = Some(c);
                    break;
                }
                slots_moved = true;
            }
            match c {
                Cmd::Program(p) => {
                    self.status.program.store(p.serial, Ordering::Release);
                    if let Some(old) = self.prog.replace(p) {
                        self.give_back(Back::Program(old));
                    }
                    if self.ahead_locked {
                        if let (Some(a), Some(p)) = (self.ahead.as_deref(), self.prog.as_deref()) {
                            // SAFETY: the lock is held.
                            unsafe { a.shared.prod().prog = p as *const Program };
                        }
                    }
                }
                Cmd::Slot(i, s) => {
                    if let Some(l) = self.slot_lat.get_mut(i) {
                        *l = s.latency();
                    }
                    if let Some(old) = self.slots.get_mut(i).and_then(|x| x.replace(s)) {
                        self.give_back(Back::Slot(old));
                    }
                }
                Cmd::DropSlot(i) => {
                    if let Some(old) = self.slots.get_mut(i).and_then(|x| x.take()) {
                        self.give_back(Back::Slot(old));
                    }
                }
                // 1.19 mix
                Cmd::Dry(i, d) => {
                    let old = match self.slots.get_mut(i).and_then(|x| x.as_deref_mut()) {
                        Some(s) => s.set_dry(d),
                        None => d,
                    };
                    if let Some(old) = old {
                        self.give_back(Back::Dry(old));
                    }
                }
                Cmd::Track(i, t) => {
                    self.ahead_release(i);
                    if let Some(old) = self.tracks.get_mut(i).and_then(|x| x.replace(t)) {
                        self.give_back(Back::Track(old));
                    }
                }
                Cmd::DropTrack(i) => {
                    self.ahead_release(i);
                    if let Some(old) = self.tracks.get_mut(i).and_then(|x| x.take()) {
                        self.give_back(Back::Track(old));
                    }
                }
                Cmd::Play => {
                    if !self.playing {
                        self.playing = true;
                        self.pass = 0;
                        self.flush_notes();
                        if let Some(a) = self.ahead.as_deref_mut() {
                            a.seg_ok = false;
                        }
                    }
                }
                Cmd::Stop => self.stop(),
                Cmd::Locate(s) => {
                    self.jump(s);
                    self.live_next = -1;
                    self.live_at = -1;
                }
                Cmd::Record(r, looping) => {
                    if let Some(old) = self.rec.take() {
                        self.give_back(Back::Record(old));
                    }
                    let mut r = r;
                    self.punch_mon = PunchMon::NONE;
                    self.punch_mon.h = r.punch_h.max(0);
                    if let Some((a, b)) = r.punch {
                        self.punch_mon.n = 1;
                        self.punch_mon.r[0] = (a, b);
                    }
                    if r.fly {
                        // From here, punched in at once (after half the
                        // crossfade, so the take has sound on both sides).
                        r.start = self.pos;
                        let at = self.pos + self.punch_mon.h;
                        self.punch_mon.n = 1;
                        self.punch_mon.r[0] = (at, i64::MAX);
                        self.event(Event::Punch {
                            sample: at,
                            on: true,
                        });
                    } else {
                        let count = if r.count {
                            self.count_in_samples(r.start)
                        } else {
                            0
                        };
                        if r.count || !self.playing {
                            self.jump(r.start - count);
                        } else {
                            // Already playing: from where it is now, so
                            // the file's first frame is where it says.
                            r.start = r.start.max(self.pos);
                        }
                        self.cue = r.start;
                        if r.x.handles && count > 0 {
                            // FROM CURSOR: the count-in is recorded too.
                            r.start -= count;
                        }
                        self.status.counting_in.store(count > 0, Ordering::Relaxed);
                    }
                    if r.fly {
                        self.cue = r.start;
                    }
                    self.cued = false;
                    let rehearse = r.x.rehearse;
                    self.rec = Some(r);
                    self.rec_looping = looping;
                    self.rec_started = false;
                    self.pass = 0;
                    self.playing = true;
                    self.status.recording.store(!rehearse, Ordering::Relaxed);
                    self.status.rehearsing.store(rehearse, Ordering::Relaxed);
                }
                Cmd::StopRecord => self.stop_record(),
                Cmd::Routes(r) => self.routes = r,
                // 1.9.0 hw
                Cmd::Capture(c) => {
                    if let Some(old) = std::mem::replace(&mut self.capture, c) {
                        self.give_back(Back::Capture(old));
                    }
                }
                Cmd::Monitor(m) => self.studio.cmd = m,
                Cmd::FlyPunch => {
                    let pm = &mut self.punch_mon;
                    if self.rec.is_some() && pm.n > 0 {
                        let pos = self.pos;
                        let last = pm.n - 1;
                        if pm.r[last].1 == i64::MAX {
                            pm.r[last].1 = pos.max(pm.r[last].0 + 1);
                            let s = pm.r[last].1;
                            self.event(Event::Punch {
                                sample: s,
                                on: false,
                            });
                        } else if pm.n < pm.r.len() {
                            pm.r[pm.n] = (pos, i64::MAX);
                            pm.n += 1;
                            self.event(Event::Punch {
                                sample: pos,
                                on: true,
                            });
                        }
                    }
                }
                Cmd::LiveMode(on) => {
                    self.live_mode = on;
                    self.live_next = -1;
                    self.live_at = -1;
                }
                Cmd::LiveGo(i) => self.live_go(i),
                Cmd::LiveRecord(r) => {
                    if let Some(old) = self.live_rec.replace(r) {
                        self.give_back(Back::Record(old));
                    }
                    self.status.live_recording.store(true, Ordering::Relaxed);
                }
                Cmd::LiveRecordStop => {
                    if let Some(old) = self.live_rec.take() {
                        self.give_back(Back::Record(old));
                    }
                    self.status.live_recording.store(false, Ordering::Relaxed);
                }
                Cmd::InputTrack(id) => self.input_track = id,
                Cmd::Midi(d) => {
                    if let Some(n) = Note::from_midi(0, d) {
                        self.push_live(0, n);
                    }
                    let (sample, playing) = (self.pos, self.playing);
                    self.event(Event::Midi {
                        data: d,
                        sample,
                        playing,
                        port: u16::MAX,
                        time_ns: 0,
                    });
                }
                Cmd::MidiTo(track, d) => {
                    if let Some(n) = Note::from_midi(0, d) {
                        self.push_live(track.max(1), n);
                    }
                    let (sample, playing) = (self.pos, self.playing);
                    self.event(Event::Midi {
                        data: d,
                        sample,
                        playing,
                        port: u16::MAX,
                        time_ns: 0,
                    });
                }
                Cmd::PortRoles(r) => self.port_roles = *r,
                Cmd::Follow {
                    on,
                    ports,
                    latency_ns,
                } => {
                    if on != self.follow {
                        self.clock_in = niruio::clockin::ClockIn::new();
                        self.tick_fit = TickFit::new();
                        self.follow_rolling = false;
                    }
                    self.follow = on;
                    self.follow_ports = ports;
                    self.follow_lat = latency_ns;
                    if !on {
                        self.status.follow.store(FOLLOW_OFF, Ordering::Relaxed);
                        self.status.follow_bpm.set(0.0);
                    }
                }
                Cmd::Touch(s, p, on) => {
                    if let Some(a) = self.ahead.as_deref_mut() {
                        let _ = a.tx.push(super::ahead::Msg::Touch(s, p, on));
                    }
                    if on {
                        if !self.touched.contains(&(s, p))
                            && self.touched.len() < self.touched.capacity()
                        {
                            self.touched.push((s, p));
                        }
                    } else {
                        self.touched.retain(|x| *x != (s, p));
                    }
                }
                Cmd::Panic => {
                    self.panic = true;
                    if let Some(a) = self.ahead.as_deref_mut() {
                        let _ = a.tx.push(super::ahead::Msg::Panic);
                    }
                }
                Cmd::Trims(m, c) => {
                    self.master_trim = m;
                    self.click_trim = c;
                }
                Cmd::ClickPreview(sound, accent) => self.click_preview = Some((sound, accent)),
                Cmd::Nudge(n) => self.nudge += n,
                Cmd::HeatCompare(on) => self.heat_compare = on,
                Cmd::Reference(k, p) => {
                    let k = (k as usize).min(crate::refs::SLOTS - 1);
                    if let Some(old) = std::mem::replace(&mut self.refs[k], p) {
                        self.give_back(Back::Reference(old));
                    }
                    if k == self.ref_slot as usize {
                        self.ref_x = 0.0;
                        self.ref_g = self.ref_gains[k];
                    }
                }
                Cmd::RefListen(on) => self.ref_on = on,
                Cmd::RefGain(k, g) => {
                    self.ref_gains[(k as usize).min(crate::refs::SLOTS - 1)] = g;
                }
                Cmd::RefSlot(k) => {
                    self.ref_want = k.min(crate::refs::SLOTS as u8 - 1);
                    if self.ref_x == 0.0 {
                        self.ref_slot = self.ref_want;
                        self.ref_g = self.ref_gains[self.ref_slot as usize];
                    }
                }
                Cmd::RefRegion(k, r) => {
                    self.ref_regions[(k as usize).min(crate::refs::SLOTS - 1)] = r;
                }
                Cmd::CompareTap(t) => {
                    if let Some(old) = std::mem::replace(&mut self.cmp_tap, t) {
                        self.give_back(Back::CompareTap(old));
                    }
                }
                Cmd::Retro(r) => {
                    if let Some(old) = std::mem::replace(&mut self.retro, r) {
                        self.give_back(Back::Retro(old));
                    }
                }
                Cmd::Tuner(t) => {
                    if let Some(old) = std::mem::replace(&mut self.tuner, t) {
                        self.give_back(Back::Tuner(old));
                    }
                }
                // 1.5.1 di
                Cmd::Soundcheck(t) => {
                    if let Some(old) = std::mem::replace(&mut self.soundcheck, t) {
                        self.give_back(Back::Tuner(old));
                    }
                }
                Cmd::Preview(p) => {
                    if let Some(old) = std::mem::replace(&mut self.preview, p) {
                        self.give_back(Back::Preview(old));
                    }
                    self.preview_at = 0;
                    self.preview_wait = self.preview_opts.wait as usize;
                }
                Cmd::PreviewOpts(o) => self.preview_opts = o,
                Cmd::OutGain { gain, frames } => {
                    self.out_to = gain.clamp(0.0, 1.0);
                    self.out_step = (self.out_to - self.out_gain).abs() / frames.max(1) as f32;
                    if self.out_to > 0.0 {
                        self.status.out_silent.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
        if slots_moved {
            self.ahead_slots();
        }
    }

    fn count_in_samples(&self, start: i64) -> i64 {
        let Some(p) = self.prog.as_ref() else {
            return 0;
        };
        if p.count_in == 0 || p.tempo.free {
            return 0;
        }
        if !p.pre_roll {
            // A plain count-in counts in the tempo and meter where the
            // recording starts (1.5.0), whatever comes before it.
            let (num, step) = count_step(p, start);
            return (p.count_in as f64 * num as f64 * step).round() as i64;
        }
        let beat = p.tempo.sample_to_beat(start.max(0) as f64);
        let bars = p.count_in as f64 * p.tempo.bar_len(beat);
        let from = (beat - bars).max(-bars);
        // Before beat 0 the first tempo continues.
        let spb = p.tempo.samples_per_beat(0.0);
        let s = if from < 0.0 {
            from * spb
        } else {
            p.tempo.beat_to_sample(from)
        };
        start - s.round() as i64
    }

    fn stop(&mut self) {
        if let Some(a) = self.ahead.as_deref_mut() {
            a.seg_ok = false;
            a.priming = 0;
            a.take_back = a.nahead > 0;
        }
        if self.playing {
            self.playing = false;
            self.flush_notes();
            let s = self.pos;
            self.event(Event::Stopped { sample: s });
        }
        self.stop_record();
        self.status.counting_in.store(false, Ordering::Relaxed);
        self.live_next = -1;
        self.live_at = -1;
        self.xfade = None;
    }

    fn stop_record(&mut self) {
        self.punch_mon = PunchMon::NONE;
        if let Some(r) = self.rec.take() {
            self.give_back(Back::Record(r));
        }
        self.status.recording.store(false, Ordering::Relaxed);
        self.status.rehearsing.store(false, Ordering::Relaxed);
    }

    fn part_at(&self, s: i64) -> i64 {
        let Some(p) = self.prog.as_ref() else {
            return -1;
        };
        p.parts
            .iter()
            .position(|q| s >= q.start && s < q.end)
            .map(|i| i as i64)
            .unwrap_or(-1)
    }

    fn live_go(&mut self, target: i64) {
        let Some(p) = self.prog.as_ref() else { return };
        if p.parts.is_empty() {
            return;
        }
        let cur = self.part_at(self.pos);
        let next = if target >= 0 {
            target.min(p.parts.len() as i64 - 1)
        } else if target == -2 {
            (cur - 1).max(0)
        } else {
            (cur + 1).min(p.parts.len() as i64 - 1)
        };
        if !self.playing {
            // Stopped: go there at once.
            let s = p.parts[next as usize].start;
            self.jump(s);
            self.live_next = -1;
            self.live_at = -1;
            return;
        }
        let rule = if cur >= 0 {
            p.parts[cur as usize].change
        } else {
            Change::Now
        };
        let at = match rule {
            Change::Now => self.pos,
            Change::End if cur >= 0 => p.parts[cur as usize].end,
            _ => {
                let b = p.tempo.sample_to_beat(self.pos.max(0) as f64);
                let nb = p.tempo.next_bar_line(b + 1e-6);
                p.tempo.beat_to_sample(nb).round() as i64
            }
        };
        self.live_next = next;
        self.live_at = at;
    }

    /// Render one device block. `inputs` are the device's input channels
    /// (any count, each at least as long as the outputs); `outs` main L,
    /// main R, cue L, cue R.
    pub fn process(&mut self, inputs: &[&[f32]], outs: Outs) {
        let mut aux: niruio::multi::Aux = Default::default();
        self.process_aux(inputs, outs, &mut aux);
    }

    /// `process` with the device's aux pairs (1.6.1 outs: CUE 2 to 4,
    /// speakers B and C; None where not connected).
    pub fn process_aux(&mut self, inputs: &[&[f32]], outs: Outs, aux: &mut niruio::multi::Aux) {
        let mut hw: niruio::multi::Hw = Default::default();
        self.process_io(inputs, outs, aux, &mut hw);
    }

    // 1.9.0 hw
    /// `process_aux` with the device's hardware sends (by playback
    /// channel; None where not connected): the hardware inserts' sends go
    /// out there.
    pub fn process_io(
        &mut self,
        inputs: &[&[f32]],
        mut outs: Outs,
        aux: &mut niruio::multi::Aux,
        hw: &mut niruio::multi::Hw,
    ) {
        let t0 = mono_ns();
        let _guard = niruaudio::dsp::DenormalGuard::new();
        if let Some(m) = self.pin.take() {
            // 1.5.2 perf-dsp: one system call, once.
            self.pinned = m.apply();
        }
        if t0 >= self.rt_check_ns {
            self.check_rt(t0);
        }
        if let Some(p) = self.pool.as_ref() {
            self.status
                .worker_prio
                .store(p.min_priority(), Ordering::Relaxed);
        }
        self.undefer_live();
        self.commands();
        self.status.set_clock(self.pos, t0 as i64);
        let n = outs[0].len();
        for o in outs.iter_mut() {
            o.fill(0.0);
        }
        self.read_midi();
        self.follow_clock(n, t0);
        // 1.18 antic: the ring for this block; while it primes the
        // transport holds (this block plays as stopped, nothing moves).
        let hold = self.ahead_prepare(n, t0);
        let playing = self.playing;
        if hold {
            self.playing = false;
        }
        let [o0, o1, o2, o3] = outs;
        let mut done = 0;
        while done < n {
            let mut len = (n - done).min(BLOCK);
            len = self.limit_len(len);
            len = self.ahead_limit(len);
            let ins: [&[f32]; MAX_INPUTS] = std::array::from_fn(|c| {
                inputs
                    .get(c)
                    .map(|s| &s[done.min(s.len())..(done + len).min(s.len())])
                    .unwrap_or(&[])
            });
            if let Some(t) = self.tuner.as_ref() {
                t.push(&ins[..inputs.len().min(MAX_INPUTS)], len);
            }
            // 1.5.1 di
            if let Some(t) = self.soundcheck.as_ref() {
                t.push(&ins[..inputs.len().min(MAX_INPUTS)], len);
            }
            if let Some(rr) = self.retro.as_mut() {
                rr.push(
                    &ins[..inputs.len().min(MAX_INPUTS)],
                    len,
                    self.pos,
                    self.playing,
                );
            }
            self.studio.at = done;
            self.run(
                &ins[..inputs.len().min(MAX_INPUTS)],
                &mut o0[done..done + len],
                &mut o1[done..done + len],
                &mut o2[done..done + len],
                &mut o3[done..done + len],
            );
            // 1.9.0 hw: the hardware inserts' sends of this slice.
            if let Some(prog) = self.prog.as_deref() {
                for &i in &prog.hw {
                    if let Some(h) = self
                        .slots
                        .get_mut(i)
                        .and_then(|s| s.as_deref_mut())
                        .and_then(|s| s.hw())
                    {
                        h.write_sends(hw, done);
                    }
                }
            }
            self.live.clear();
            self.live_to.clear();
            done += len;
        }
        self.playing = playing;
        self.ahead_end();
        // 1.6.1 outs: CUE 2 to 4 out on their pairs, then the monitor.
        if self.studio.on[1..].iter().any(|x| *x) {
            for (q, pair) in aux.iter_mut().take(crate::cues::MAX_CUES - 1).enumerate() {
                if let (true, Some((l, r))) = (self.studio.on[q + 1], pair.as_mut()) {
                    let m = l.len().min(n);
                    l[..m].copy_from_slice(&self.studio.out[q][0][..m]);
                    r[..m].copy_from_slice(&self.studio.out[q][1][..m]);
                }
            }
        }
        if !self.offline && !self.studio.at_rest() {
            let [_, _, _, b, c] = aux;
            self.studio.monitor(
                o0,
                o1,
                b.as_mut().map(|(x, y)| (&mut **x, &mut **y)),
                c.as_mut().map(|(x, y)| (&mut **x, &mut **y)),
            );
        }
        if self.out_gain != 1.0 || self.out_to != 1.0 {
            let g0 = self.out_gain;
            self.out_ramp(&mut [o0, o1, o2, o3]);
            for (l, r) in aux.iter_mut().flatten() {
                let mut g = g0;
                for k in 0..l.len().min(r.len()) {
                    g = if g < self.out_to {
                        (g + self.out_step).min(self.out_to)
                    } else {
                        (g - self.out_step).max(self.out_to)
                    };
                    l[k] *= g;
                    r[k] *= g;
                }
            }
        }
        self.latency_check();
        if self.nudge != 0 && self.playing {
            self.pos += self.nudge;
            self.nudge = 0;
        }
        self.status.pos.store(self.pos, Ordering::Relaxed);
        self.status.playing.store(self.playing, Ordering::Relaxed);
        self.status.blocks.fetch_add(1, Ordering::Relaxed);
        let spent_ns = mono_ns().saturating_sub(t0);
        let spent = spent_ns as f32;
        let avail = n as f32 / self.rate * 1e9;
        if !self.offline {
            self.status.cb.add(spent_ns, avail as u64);
        }
        let load = self.status.load.get();
        self.status.load.set(load + (spent / avail - load) * 0.1);
        self.status.load_peak.raise(spent / avail);
    }

    // 1.7.0 timing
    /// Tell the host about plugins whose latency changed after they were
    /// made (NIRURIG once its capture is in): plugin delay compensation
    /// follows at its next `sync`.
    fn latency_check(&mut self) {
        for i in 0..self.slots.len() {
            // 1.18 antic: the producer's slots are checked once they are
            // live again.
            if self
                .ahead
                .as_deref()
                .is_some_and(|a| a.nahead > 0 && a.slot_owned.get(i) == Some(&true))
            {
                continue;
            }
            let Some(s) = self.slots[i].as_deref() else {
                continue;
            };
            let l = s.latency();
            let who = Arc::as_ptr(s.shared()) as usize;
            if l != self.slot_lat[i] && self.back.push(Back::Latency(i, l, who)).is_ok() {
                self.slot_lat[i] = l;
            }
        }
    }

    /// The device outputs follow `out_gain` towards `out_to`.
    fn out_ramp(&mut self, outs: &mut [&mut [f32]; 4]) {
        let n = outs[0].len();
        for k in 0..n {
            if self.out_gain < self.out_to {
                self.out_gain = (self.out_gain + self.out_step).min(self.out_to);
            } else if self.out_gain > self.out_to {
                self.out_gain = (self.out_gain - self.out_step).max(self.out_to);
            }
            let g = self.out_gain;
            for o in outs.iter_mut() {
                if let Some(x) = o.get_mut(k) {
                    *x *= g;
                }
            }
        }
        if self.out_gain <= 0.0 && self.out_to <= 0.0 {
            self.status.out_silent.store(true, Ordering::Relaxed);
        }
    }

    /// A MIDI clock message from a followed port, received at `t_ns`.
    pub fn clock_message(&mut self, data: [u8; 3], t_ns: u64) {
        if !self.follow {
            return;
        }
        self.clock_in.message(data, t_ns);
        if data[0] == 0xF8 {
            self.tick_fit.tick(t_ns);
        }
    }

    /// MIDI clock in: start and stop with the leader and keep the play
    /// position on its song position (a block of `n` frames starting at
    /// `t0` ns). Small differences are taken up a few frames a block, a
    /// large one (a jump on the leader) is a jump here too. In Live the
    /// parts move the position, so only start, stop and tempo follow.
    fn follow_clock(&mut self, n: usize, t0: u64) {
        if !self.follow {
            return;
        }
        let last = self.clock_in.last_ns();
        let alive = last > 0 && t0.saturating_sub(last) < CLOCK_GONE_NS;
        let bpm = self.tick_fit.bpm();
        let state = if !alive {
            FOLLOW_NONE
        } else if self.clock_in.running() {
            FOLLOW_RUNNING
        } else {
            FOLLOW_READY
        };
        self.status.follow.store(state, Ordering::Relaxed);
        self.status
            .follow_bpm
            .set(if alive { bpm as f32 } else { 0.0 });
        let Some(p) = self.prog.as_ref() else { return };
        if p.tempo.free {
            return;
        }
        let fallback = p
            .tempo
            .bpm_at(p.tempo.sample_to_beat(self.pos.max(0) as f64));
        let placed = self
            .clock_in
            .block(t0 + self.follow_lat, n, self.rate, fallback);
        match placed {
            Some((beats, _)) => {
                let mut target = p.tempo.beat_to_sample(beats.max(0.0)).round() as i64;
                if let Some((s, e)) = p.looping.filter(|_| !self.live_mode) {
                    if e > s && target >= e {
                        target = s + (target - s) % (e - s);
                    }
                }
                if !self.playing {
                    self.follow_rolling = true;
                    if !self.live_mode {
                        self.jump(target);
                    }
                    self.playing = true;
                    self.flush_notes();
                    return;
                }
                self.follow_rolling = true;
                if self.live_mode || self.rec.is_some() && !self.rec_started {
                    return;
                }
                let d = target - self.pos;
                let tol = (self.rate * 0.002) as i64;
                if d.abs() > (self.rate * 0.05) as i64 {
                    self.jump(target);
                } else if d.abs() > tol {
                    let step = (n as i64 / 64).max(1);
                    self.pos += d.clamp(-step, step);
                }
            }
            None => {
                if !self.clock_in.running() && self.follow_rolling {
                    self.follow_rolling = false;
                    self.stop();
                }
            }
        }
    }

    /// How long the next slice may be: it ends at loop ends, part changes
    /// and the start of recording.
    fn limit_len(&mut self, len: usize) -> usize {
        if !self.playing {
            return len;
        }
        let mut len = len as i64;
        let pos = self.pos;
        if let Some(p) = self.prog.as_ref() {
            if let Some((_, e)) = p.looping.filter(|_| !self.live_mode) {
                if pos < e && pos + len > e {
                    len = e - pos;
                }
            }
            if self.live_mode {
                if self.live_at >= 0 && pos < self.live_at && pos + len > self.live_at {
                    len = self.live_at - pos;
                }
                if let Some(q) = p.parts.iter().find(|q| pos >= q.start && pos < q.end) {
                    if pos + len > q.end {
                        len = q.end - pos;
                    }
                }
            }
        }
        if let Some(r) = self.rec.as_ref() {
            if !self.rec_started && pos < r.start && pos + len > r.start {
                len = r.start - pos;
            }
            let cue = self.cue;
            if !self.cued && pos < cue && pos + len > cue {
                len = cue - pos;
            }
        }
        len.max(1) as usize
    }

    /// Queue a live note for this block (`track` 0: the input track).
    /// A note-off whose note-on is in the same block waits for the next
    /// one: every live note has offset 0, and an instrument that handles
    /// on and off at the same instant (NIRUSAMPLE) would never sound.
    fn push_live(&mut self, track: u32, n: Note) {
        if let NoteKind::Off { key, .. } = n.kind {
            let on_here = |m: &Note| {
                m.channel == n.channel && matches!(m.kind, NoteKind::On { key: k, .. } if k == key)
            };
            let pending = if track == 0 {
                self.live.iter().any(on_here)
            } else {
                self.live_to.iter().any(|(t, m)| *t == track && on_here(m))
            };
            if pending {
                if self.live_defer.len() < self.live_defer.capacity() {
                    self.live_defer.push((track, n));
                }
                return;
            }
        }
        if track == 0 {
            if self.live.len() < self.live.capacity() {
                self.live.push(n);
            }
        } else if self.live_to.len() < self.live_to.capacity() {
            self.live_to.push((track, n));
            self.ahead_note(track, n);
        }
    }

    // 1.18 antic
    /// A note for one track's instrument (`Cmd::MidiTo`) that is rendered
    /// ahead goes to the producer (heard when it renders it).
    fn ahead_note(&mut self, track: u32, n: Note) {
        let Some(a) = self.ahead.as_deref_mut() else {
            return;
        };
        if a.nahead == 0 {
            return;
        }
        let Some(p) = self.prog.as_deref() else {
            return;
        };
        if p.tracks.iter().any(|t| {
            (t.id == track || t.live_from == track)
                && t.rt < a.state.len()
                && a.state[t.rt] == super::ahead::AHEAD
        }) {
            let _ = a.tx.push(super::ahead::Msg::Note(track, n));
        }
    }

    /// The note-offs held back by `push_live`, at the start of a block.
    fn undefer_live(&mut self) {
        for i in 0..self.live_defer.len() {
            let (t, n) = self.live_defer[i];
            if t == 0 {
                if self.live.len() < self.live.capacity() {
                    self.live.push(n);
                }
            } else if self.live_to.len() < self.live_to.capacity() {
                self.live_to.push((t, n));
                self.ahead_note(t, n);
            }
        }
        self.live_defer.clear();
    }

    fn read_midi(&mut self) {
        // Taken out for the loop (push_live borrows the whole engine).
        let Some(mut m) = self.midi.take() else {
            return;
        };
        while let Some(e) = m.pop() {
            let data = [e.data[0], e.data[1], e.data[2]];
            if matches!(data[0], 0xF8 | 0xFA | 0xFB | 0xFC | 0xF2) {
                // MIDI clock: the leader's, when it comes from a port
                // followed; never a note or an event for the control side
                // (24 ticks a beat).
                let slot = e.port_index as u32;
                if slot < 64 && self.follow_ports >> slot & 1 == 1 {
                    self.clock_message(data, e.time_ns);
                }
                continue;
            }
            self.status.midi_in.fetch_add(1, Ordering::Relaxed);
            let role = self
                .port_roles
                .get(e.port_index as usize)
                .copied()
                .unwrap_or(0);
            if role == 0 {
                if let Some(n) = Note::from_midi(0, data) {
                    self.push_live(0, n);
                }
            }
            let ev = Event::Midi {
                data,
                sample: self.pos,
                playing: self.playing,
                port: e.port_index,
                time_ns: e.time_ns,
            };
            let _ = self.events.push(ev);
        }
        self.midi = Some(m);
    }

    /// Part morphing for the slice at `pos`: a part reached while playing
    /// starts a glide from the values now to its own over its glide
    /// length; stopped, or with no glide, its values hold at once. A new
    /// program with the same targets keeps a glide going.
    fn morph_step(&mut self, prog: &Program, pos: i64, len: usize, rolling: bool) {
        self.mdirty = false;
        let Some(m) = prog.morph.as_ref() else {
            self.mcur.clear();
            self.msig = 0;
            return;
        };
        let nt = m.targets.len().min(MAX_MORPH);
        let part = prog
            .parts
            .iter()
            .position(|q| pos >= q.start && pos < q.end)
            .map(|i| i as i64)
            .unwrap_or(-1);
        if self.msig != m.sig || self.mcur.len() != nt {
            // New targets: the values of the part here, at once.
            self.mcur.clear();
            self.mfrom.clear();
            for k in 0..nt {
                let v = if part >= 0 {
                    m.value(part as usize, k)
                } else {
                    f32::NAN
                };
                self.mcur.push(v);
                self.mfrom.push(v);
            }
            self.msig = m.sig;
            self.mpart = part;
            self.mleft = 0;
            self.mdirty = true;
            return;
        }
        if part >= 0 && part != self.mpart {
            self.mpart = part;
            let total = m.glide.get(part as usize).copied().unwrap_or(0);
            for k in 0..nt {
                let mut from = self.mcur[k];
                if !from.is_finite() {
                    // Never moved here yet: where it stands.
                    from = match m.targets[k] {
                        MTarget::Param(s, p) => self
                            .slots
                            .get(s)
                            .and_then(|x| x.as_deref())
                            .map(|x| x.shared().get(p))
                            .unwrap_or(f32::NAN),
                        _ => f32::NAN,
                    };
                }
                self.mfrom[k] = from;
            }
            if rolling && total > 0 {
                self.mleft = total;
                self.mtotal = total;
            } else {
                self.mleft = 0;
                for (k, cur) in self.mcur.iter_mut().enumerate().take(nt) {
                    let to = m.value(part as usize, k);
                    if to.is_finite() {
                        *cur = to;
                    }
                }
                self.mdirty = true;
                return;
            }
        }
        if self.mleft > 0 && self.mpart >= 0 {
            self.mleft = (self.mleft - len as i64).max(0);
            let f = 1.0 - self.mleft as f32 / self.mtotal.max(1) as f32;
            for k in 0..nt {
                let to = m.value(self.mpart as usize, k);
                let from = self.mfrom[k];
                self.mcur[k] = match (from.is_finite(), to.is_finite()) {
                    (true, true) => from + (to - from) * f,
                    (false, true) => to,
                    _ => self.mcur[k],
                };
            }
            self.mdirty = true;
        }
    }

    /// 1.16.0 perf: wake sleeping plugins a little ahead of their sound.
    /// A plugin that sleeps through a rest is cold (its state and weights
    /// left the caches): its first block costs several times a warm one
    /// (a NIRURIG 31 % of a 128 frame block against 8 %), and a guitar
    /// and a bass whose clips start in the same block made one block too
    /// long. Each block, a track that is not live (armed, monitoring, a
    /// bus) with a sleeping plugin and sound from the timeline within
    /// `PREWAKE_BLOCKS` blocks (its clips or notes, across the loop end:
    /// `onset_ahead`) has its sleeping plugins run on the silence before
    /// it, from the block it starts to its sound. At most `PREWAKE_NEW`
    /// tracks start in one block and `PREWAKE_GAP_SECS` apart
    /// (`WakePlan`), so the cold blocks come one at a time and the load
    /// rises in steps; a seek just looks from the new place. Nothing is
    /// allocated: a scan of the track's clips and a binary search in its
    /// notes, only for tracks with a sleeping plugin.
    fn prewake(
        &mut self,
        tracks: &[PTrack],
        pos: i64,
        len: usize,
        on: bool,
        looping: Option<(i64, i64)>,
    ) {
        let horizon = (PREWAKE_BLOCKS * len as i64).max((PREWAKE_SECS * self.rate) as i64);
        let mut plan = WakePlan::new(self.prewake_since >= (PREWAKE_GAP_SECS * self.rate) as i64);
        let slots = &self.slots;
        let ahead = self.ahead.as_deref();
        for t in tracks {
            // 1.18 antic: a track ahead is the producer's (it is never
            // cold there: it renders every chunk).
            if ahead.is_some_and(|a| a.state.get(t.rt) == Some(&super::ahead::AHEAD)) {
                continue;
            }
            let Some(trt) = self.tracks.get_mut(t.rt).and_then(|x| x.as_deref_mut()) else {
                continue;
            };
            let chain = || {
                t.gens
                    .iter()
                    .chain(t.instrument.iter())
                    .chain(t.fx.iter())
                    .filter_map(|&i| slots.get(i).and_then(|s| s.as_deref()))
            };
            let due = on
                && t.bus.is_none()
                && !t.armed
                && !t.monitor
                && chain().any(|s| s.asleep())
                && onset_ahead(pos, len as i64, horizon, looping, |a, b, c| {
                    track_onset(t, a, b, c)
                })
                .is_some();
            let was = trt.warming;
            if plan.hold(&mut trt.warming, due) {
                if !was {
                    self.status.prewakes.fetch_add(1, Ordering::Relaxed);
                }
                for s in chain().filter(|s| s.asleep()) {
                    s.warm();
                }
            }
        }
        self.prewake_since = if plan.started > 0 {
            len as i64
        } else {
            self.prewake_since.saturating_add(len as i64)
        };
    }

    fn run(
        &mut self,
        ins: &[&[f32]],
        ml: &mut [f32],
        mr: &mut [f32],
        cl: &mut [f32],
        cr: &mut [f32],
    ) {
        let len = ml.len();
        let Some(mut prog) = self.prog.take() else {
            if self.playing {
                self.pos += len as i64;
            }
            return;
        };
        let pos = self.pos;
        // The count-in runs up to the cue (with handles the recording
        // already started before it).
        let counting = self.rec.is_some() && !self.cued && pos < self.cue;
        // Pre-roll: the count-in plays the project as well.
        let rolling = self.playing && (!counting || prog.pre_roll);
        if let Some(r) = self.rec.as_ref() {
            if !self.rec_started && pos >= r.start && self.playing {
                self.rec_started = true;
                let s = r.start;
                self.event(Event::RecordStarted { sample: s });
            }
            if !self.cued && pos >= self.cue && self.playing {
                self.cued = true;
                self.status.counting_in.store(false, Ordering::Relaxed);
            }
        }
        let recording = self.rec_started && self.rec.is_some();
        let punch = (self.rec.is_some() && self.punch_mon.n > 0).then_some(self.punch_mon);
        let beat = prog.tempo.sample_to_beat(pos.max(0) as f64);
        let (num, den) = prog.tempo.meter_at(beat);
        let (bar, _, _) = prog.tempo.bar_of(beat);
        let transport = Transport {
            offline: self.offline,
            playing: rolling,
            tempo: prog.tempo.bpm_at(beat),
            beats: Some(beat),
            tsig: Some((num, den)),
            bar_start: Some(prog.tempo.bar_start(bar)),
        };
        let looping = prog.looping.filter(|_| !self.live_mode);
        self.prewake(&prog.tracks, pos, len, rolling && !self.offline, looping);
        self.slice = self.slice.wrapping_add(1);
        // 1.18 antic: the tracks rendered ahead come from the ring.
        let (ahead_sh, ahead_off, ahead_plays) = self.ahead_slice(&prog, pos, len, rolling);
        let amode_p = match self.ahead.as_deref() {
            Some(a) if !ahead_sh.is_null() => a.mode.as_ptr(),
            _ => std::ptr::null(),
        };
        for b in prog.bus_bufs.iter_mut() {
            b[0][..len].fill(0.0);
            b[1][..len].fill(0.0);
        }
        prog.master[0][..len].fill(0.0);
        prog.master[1][..len].fill(0.0);
        // 1.6.1 outs: the cue mixes this slice (never offline).
        let cues_on = !self.offline && prog.cues.iter().any(|c| c.on);
        for (q, c) in prog.cues.iter().enumerate() {
            self.studio.on[q] = cues_on && c.on;
            if self.studio.on[q] {
                self.studio.mix[q][0][..len].fill(0.0);
                self.studio.mix[q][1][..len].fill(0.0);
            }
        }
        let cue_mix: *mut [[Vec<f32>; 2]; crate::cues::MAX_CUES] = &mut *self.studio.mix;
        let panic = std::mem::take(&mut self.panic);
        let input_by_arm = prog.armed_instruments > 0;
        let xf = self.xfade;
        let (master_vol, ceiling, lim_on) = (prog.master_vol, prog.ceiling, prog.limiter);
        let only = prog.only;
        let (heat, desk) = (prog.heat, prog.desk);
        let heat_on = heat.on();
        let compare = self.heat_compare && !self.offline;
        self.morph_step(&prog, pos, len, rolling);
        // 1.19 browse: this slice of the preview.
        let pv_on = self.preview_fill(len);
        let (mcur, mdirty) = (&self.mcur, self.mdirty);
        // 1.6.1 mod: the modulators' values at this slice's points.
        if !prog.mods.is_empty() {
            self.mrows
                .step(&prog.mods, &prog.tempo, self.rate, pos, len, rolling);
        }
        let prog_mods = prog.mods.len().min(crate::modulate::MAX_MODS);
        if self.status.mod_count.load(Ordering::Relaxed) as usize != prog_mods
            || prog.mods.iter().enumerate().any(|(j, m)| {
                j < prog_mods && self.status.mod_id[j].load(Ordering::Relaxed) != m.id
            })
        {
            for (j, m) in prog.mods.iter().enumerate().take(prog_mods) {
                self.status.mod_id[j].store(m.id, Ordering::Relaxed);
            }
            self.status
                .mod_count
                .store(prog_mods as u32, Ordering::Relaxed);
        }
        let Program {
            tracks,
            bus_bufs,
            events,
            master,
            master_fx,
            master_mix,
            master_lanes,
            heavy,
            ..
        } = &mut *prog;
        // The tracks: processed (on worker threads when there are some)
        // and mixed into the busses and the master in track order, so the
        // sums are the same whichever thread processed a track.
        let block_ns = len as f32 / self.rate * 1e9;
        // 1.19 cpu: plugins timed only while someone looks.
        let fx_time = self.status.fx_time.load(Ordering::Relaxed);
        // 1.19 browse: this slice of the preview, and the track it plays
        // through (only one that runs live here; else the master has it).
        let pv_track = match self.preview_opts.track {
            Some(id) if pv_on => tracks
                .iter()
                .find(|t| t.id == id && t.bus.is_none())
                .filter(|t| {
                    amode_p.is_null() || t.rt >= MAX_TRACKS || {
                        // SAFETY: `amode_p` holds MAX_TRACKS modes.
                        unsafe { *amode_p.add(t.rt) == super::ahead::MODE_LIVE }
                    }
                })
                .map(|t| t.id),
            _ => None,
        };
        let ctx = Ctx {
            pv_track: pv_track.unwrap_or(u32::MAX),
            pv_l: &self.pv_l[..if pv_track.is_some() { len } else { 0 }],
            pv_r: &self.pv_r[..if pv_track.is_some() { len } else { 0 }],
            tracks: tracks.as_slice(),
            trts: self.tracks.as_mut_ptr(),
            ntrts: self.tracks.len(),
            slots: self.slots.as_mut_ptr(),
            nslots: self.slots.len(),
            bus_bufs: bus_bufs.as_mut_ptr(),
            nbus: bus_bufs.len(),
            ins,
            live: &self.live,
            live_to: &self.live_to,
            touched: &self.touched,
            status: &self.status,
            input_track: self.input_track,
            slice: self.slice,
            pos,
            pass: self.pass,
            len,
            rolling,
            recording,
            punch,
            panic,
            input_by_arm,
            xf,
            heat: &heat,
            desk,
            heat_on,
            compare,
            transport,
            mcur,
            mdirty,
            cue_mix: if cues_on {
                cue_mix
            } else {
                std::ptr::null_mut()
            },
            mrows: &self.mrows,
            mixed: AtomicUsize::new(0),
            work_ns: AtomicU64::new(0),
            ahead: ahead_sh,
            amode: amode_p,
            aoff: ahead_off,
            fx_time,
        };
        let master_p: *mut [Vec<f32>; 2] = master;
        let mut rec = self.rec.as_deref_mut();
        let mut live_rec = self.live_rec.as_deref_mut();
        let n = ctx.tracks.len();
        let mut probe = false;
        let off = self.status.workers_off.load(Ordering::Relaxed);
        // Why the workers sit this slice out (see `Status::dsp_solo`).
        let mut solo = 4usize;
        let pool = match self.pool.as_ref() {
            Some(p) if *heavy >= 2 && n > 1 && !off => {
                let cooling = self.switch.cool > 0;
                let (on, pr) = self.switch.plan(len, self.rate);
                probe = pr;
                if pr {
                    self.status.dsp_probes.fetch_add(1, Ordering::Relaxed);
                }
                // A real-time audio thread never waits on workers that
                // could not get the real-time class.
                let rt_ok = p.realtime() || self.caller_rt == 1;
                solo = if pr {
                    5
                } else if cooling {
                    1
                } else if !on {
                    0
                } else if !rt_ok {
                    3
                } else {
                    usize::MAX
                };
                (on && rt_ok).then_some(p)
            }
            Some(_) if off => {
                solo = 2;
                None
            }
            _ => None,
        };
        self.status.dsp_workers.store(
            pool.map(|p| p.workers() as u32).unwrap_or(0),
            Ordering::Relaxed,
        );
        // SAFETY (both branches): `Ctx` hands each track's state and slots
        // to exactly one thread (`Pool` runs every task once), a bus is
        // read only after the tracks before it that feed it are mixed
        // (`PTrack::wait`), and only this thread mixes.
        match pool {
            Some(p) => p.run(&ctx, |lane| {
                for i in 0..n {
                    lane.finish(i, true);
                    unsafe {
                        mix_track(
                            &ctx,
                            i,
                            master_p,
                            only,
                            rec.as_deref_mut(),
                            live_rec.as_deref_mut(),
                        )
                    };
                    ctx.mixed.store(i + 1, Ordering::Release);
                }
            }),
            None => {
                for i in 0..n {
                    unsafe {
                        process_track(&ctx, i);
                        mix_track(
                            &ctx,
                            i,
                            master_p,
                            only,
                            rec.as_deref_mut(),
                            live_rec.as_deref_mut(),
                        );
                    }
                }
            }
        }
        // 1.16.2 quit fix: a worker held up while the audio thread waited
        // for it turns the workers off for a while, when the audio thread
        // is real time (there a held-up worker may be waiting for this
        // very core). In the normal class (offline renders, a desktop
        // without real-time rights) a busy machine only slows a worker:
        // the stall is counted, the workers stay.
        if let Some(p) = pool {
            let st = p.stalls();
            if st != self.stalls_seen {
                self.status
                    .dsp_stalls
                    .fetch_add(st.wrapping_sub(self.stalls_seen), Ordering::Relaxed);
                self.stalls_seen = st;
                // 1.17 perf: only while the audio thread may share a core
                // with a worker. Kept apart (the usual case since 1.16.2)
                // no inversion is possible, and on studio a stall seen
                // there (none was an inversion) cost 10 s on one thread:
                // 209 dropouts at 128 frames.
                if self.caller_rt == 2 && !(self.pinned && p.apart()) {
                    self.switch.stalled(self.rate);
                }
            }
        }
        // 1.6.1 mod: the values for the screen (followers are known now).
        for j in 0..prog_mods {
            self.status.mod_now[j].set(self.mrows.get(j, 0));
        }
        // Worth the workers? One thread's time for the tracks against the
        // slice's real time (`ParSwitch`).
        let share = ctx.work_ns.load(Ordering::Relaxed) as f32 / block_ns;
        if pool.is_none() && self.pool.is_some() && share > par_on(len) {
            if let Some(c) = self.status.dsp_solo.get(solo) {
                c.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.switch
            .learn(share, len, self.rate, pool.is_some(), probe);
        self.status.track_work.set(self.switch.work);
        if ahead_plays {
            self.ahead_played(len);
        }
        // The master.
        let [mlb, mrb] = master;
        let (mlb, mrb) = (&mut mlb[..len], &mut mrb[..len]);
        if heat_on {
            self.heat_bus
                .process(&heat, desk, mlb, mrb, compare, heat.crosstalk);
        }
        for (j, &f) in master_fx.iter().enumerate() {
            let mix = master_mix.get(j).copied().unwrap_or(1.0);
            let t1 = if fx_time { mono_ns() } else { 0 };
            if let Some(s) = self.slots[f].as_deref_mut() {
                events.clear();
                for lane in master_lanes.iter() {
                    if let PTarget::Param(sl, pi) = lane.target {
                        if sl == f && rolling && !self.touched.contains(&(sl, pi)) {
                            push_steps(events, pi, pos, len, |s| lane.at(s));
                        }
                    }
                }
                niruaudio::plugin::sort_events(events, |e| e.0);
                // 1.9.0 hw: a hardware insert on the master.
                match s.hw() {
                    Some(h) => h.run(mlb, mrb, ins, transport),
                    None => {
                        // 1.19 mix: as a track's insert.
                        let lat = s.latency() as usize;
                        let dry = s.dry().filter(|d| d.active(mix)).map(|d| {
                            d.push(mlb, mrb);
                            d as *mut crate::plugins::DryLine
                        });
                        s.process(mlb, mrb, &[], transport, events);
                        if let Some(d) = dry {
                            // SAFETY: the slot's own line, used only here.
                            unsafe { (*d).blend(mlb, mrb, lat, mix) };
                        }
                    }
                }
            }
            // 1.19 cpu: the master's plugins are timed too.
            if fx_time {
                if let Some(a) = self.status.slot_ns.get(f) {
                    a.fetch_add(mono_ns().saturating_sub(t1), Ordering::Relaxed);
                }
            }
        }
        let mv = if rolling {
            master_lanes
                .iter()
                .find(|l| l.target == PTarget::Volume)
                .map(|l| l.at(pos))
                .unwrap_or(master_vol)
        } else {
            master_vol
        } * self.master_trim;
        let start = if self.mgl < 0.0 { mv } else { self.mgl };
        let inv = 1.0 / len as f32;
        for k in 0..len {
            let g = start + (mv - start) * (k + 1) as f32 * inv;
            mlb[k] *= g;
            mrb[k] *= g;
        }
        self.mgl = mv;
        // Stopped and silent for a while: the limiter's look-ahead holds
        // only zeros and the loudness windows (3 s) are empty, so their
        // work would change nothing (and their filters would only decay).
        let silent = !rolling && mlb.iter().chain(mrb.iter()).all(|x| *x == 0.0);
        self.master_quiet = if silent {
            self.master_quiet.saturating_add(len)
        } else {
            0
        };
        if (self.master_quiet as f32) < QUIET_MASTER * self.rate {
            self.limiter.process(mlb, mrb, ceiling, lim_on);
            self.tp.process(mlb, mrb);
            self.loud.process(mlb, mrb);
            // 1.6.1 outs: the correlation readout (not offline).
            if !self.offline {
                let c = self.studio.corr.push(mlb, mrb, self.rate);
                self.status.correlation.set(c.unwrap_or(NO_CORRELATION));
            }
        } else if !self.offline {
            self.status.correlation.set(NO_CORRELATION);
        }
        if let Some(h) = self.loud.new_hop.take() {
            if rolling {
                let _ = self.events.push(Event::Hop(h));
            }
        }
        let mut pk = [0.0f32; 2];
        for k in 0..len {
            pk[0] = pk[0].max(mlb[k].abs());
            pk[1] = pk[1].max(mrb[k].abs());
        }
        self.status.master_peak[0].raise(pk[0]);
        self.status.master_peak[1].raise(pk[1]);
        self.status.true_peak.raise(self.tp.peak);
        self.tp.peak = 0.0;
        self.status.momentary.set(self.loud.momentary);
        self.status.short.set(self.loud.short);
        self.status.reduction.set(self.limiter.reduction_db);
        if let Some(lr) = self.live_rec.as_mut() {
            if let Some(tap) = lr.master.as_mut() {
                tap.push(mlb, mrb);
            }
            lr.frames += len as u64;
        }
        ml.copy_from_slice(mlb);
        mr.copy_from_slice(mrb);
        // 1.9.0 hw: a real-time render hears the master as an export does.
        if rolling {
            if let Some(cap) = self.capture.as_mut() {
                if cap.push(mlb, mrb) {
                    if let Some(c) = self.capture.take() {
                        self.give_back(Back::Capture(c));
                    }
                }
            }
        }
        // 1.20 refs: COMPARE's tap (the mix without the reference) and
        // where the song started rolling (a reference's loop region
        // plays from its start there; a loop or a jump starts it again).
        if !self.offline {
            if rolling && (!self.ref_rolled || pos != self.ref_next) {
                self.ref_anchor = pos;
            }
            self.ref_rolled = rolling;
            self.ref_next = pos + len as i64;
            if let Some(t) = self.cmp_tap.as_deref().filter(|_| rolling) {
                t.push(mlb, mrb);
            }
        }
        // Mix A/B: the reference at the song position instead of the mix
        // (after the meters and the Live recording, never offline).
        if !self.offline && (self.ref_on || self.ref_x > 0.0) {
            match self.refs[self.ref_slot as usize].as_deref() {
                Some(rf) => {
                    let step = 1.0 / (0.02 * self.rate);
                    let gs = 1.0 - (-1.0 / (0.05 * self.rate)).exp();
                    let region = self.ref_regions[self.ref_slot as usize];
                    let mut at = -1i64;
                    for k in 0..len {
                        // 1.20 refs: another slot fades out, then in.
                        let target = if self.ref_on && self.ref_want == self.ref_slot {
                            1.0
                        } else {
                            0.0
                        };
                        self.ref_x = if self.ref_x < target {
                            (self.ref_x + step).min(1.0)
                        } else {
                            (self.ref_x - step).max(0.0)
                        };
                        let gain = self.ref_gains[self.ref_slot as usize];
                        self.ref_g += (gain - self.ref_g) * gs;
                        let i = match region {
                            Some((a, b)) if b > a => {
                                a as i64
                                    + (pos + k as i64 - self.ref_anchor).rem_euclid((b - a) as i64)
                            }
                            _ => pos + k as i64,
                        };
                        let (a, b) = if rolling && i >= 0 && (i as usize) < rf.l.len() {
                            at = i;
                            (rf.l[i as usize], rf.r[i as usize])
                        } else {
                            (0.0, 0.0)
                        };
                        let (x, g) = (self.ref_x, self.ref_g);
                        ml[k] = ml[k] * (1.0 - x) + a * g * x;
                        mr[k] = mr[k] * (1.0 - x) + b * g * x;
                        pk[0] = pk[0].max(ml[k].abs());
                        pk[1] = pk[1].max(mr[k].abs());
                    }
                    // The master's meter shows what is heard (the
                    // loudness meters keep measuring the mix to match).
                    self.status.master_peak[0].raise(pk[0]);
                    self.status.master_peak[1].raise(pk[1]);
                    self.status.ref_at.store(at, Ordering::Relaxed);
                }
                None => self.ref_x = 0.0,
            }
            // 1.20 refs: faded out for a switch: the other slot now.
            if self.ref_x == 0.0 && self.ref_want != self.ref_slot {
                self.ref_slot = self.ref_want;
                self.ref_g = self.ref_gains[self.ref_slot as usize];
            }
        } else if !self.offline && self.ref_x == 0.0 {
            self.status.ref_at.store(-1, Ordering::Relaxed);
        }

        // The click.
        let click = &mut self.click_buf[..len];
        click.fill(0.0);
        // A plain count-in clicks in the start's tempo and meter.
        let count_to = match self.rec.as_ref() {
            Some(r) if counting && !prog.pre_roll => Some((r.start, count_step(&prog, r.start))),
            _ => None,
        };
        // 1.6.4 click: never in a render (export, bounce, freeze), even
        // with the click on.
        if self.playing && (prog.click_on || counting) && !prog.tempo.free && !self.offline {
            let g = prog.click_gain * self.click_trim;
            let sound = prog.click_sound;
            for (k, c) in click.iter_mut().enumerate() {
                let s = pos + k as i64;
                let b = match count_to {
                    Some((start, cs)) if s < start => count_beat(cs, start, s).map(Tick::Count),
                    _ => click_tick(&prog, s),
                };
                match b {
                    Some(Tick::Count(accent)) => {
                        let peak = if accent { prog.click_accent } else { 0.6 };
                        self.click.hit(sound, accent, peak);
                    }
                    Some(Tick::Sub) => self.click.hit(sound, false, CLICK_SUB_PEAK),
                    None => {}
                }
                *c = self.click.next() * g;
            }
        } else {
            // A preview (CLICK menu) or the last count ringing out.
            if let Some((sound, accent)) = self.click_preview.take() {
                if !self.offline {
                    let peak = if accent { prog.click_accent } else { 0.6 };
                    self.click.hit(sound, accent, peak);
                }
            }
            for c in click.iter_mut() {
                *c = self.click.next() * prog.click_gain;
            }
        }
        // Voice cues: into the click, so they go where it goes.
        if let Some(v) = prog.voice.as_ref().filter(|_| !self.offline) {
            let b = super::voice::Block {
                tm: &prog.tempo,
                parts: &prog.parts,
                pos,
                on: self.playing && (prog.click_on || counting) && !prog.tempo.free,
                counting,
                count_to,
                live_next: self.live_mode.then_some(self.live_next),
                gain: prog.click_gain * self.click_trim,
            };
            self.voice.run(v, &b, click);
        }
        // 1.7.0 timing: as late as the mix (its plugin latency, the
        // master effects' and the limiter's look-ahead).
        if !self.offline {
            let md = prog.mix_delay.min(CLICK_RING - 1);
            let mask = CLICK_RING - 1;
            let mut w = self.click_w;
            for c in click.iter_mut() {
                self.click_ring[w] = *c;
                *c = self.click_ring[(w + CLICK_RING - md) & mask];
                w = (w + 1) & mask;
            }
            self.click_w = w;
        }
        let (to_main, to_cue) = match prog.click_out {
            ClickOut::Main => (true, false),
            ClickOut::Cue => (false, true),
            ClickOut::Both => (true, true),
        };
        if self.studio.on[0] {
            // 1.6.1 outs: CUE 1 on the cue outputs instead of the mix.
            let g = prog.cues[0].click;
            let [cm0, ..] = &*self.studio.mix;
            for k in 0..len {
                cl[k] = cm0[0][k] + click[k] * g;
                cr[k] = cm0[1][k] + click[k] * g;
                if to_main {
                    ml[k] += click[k];
                    mr[k] += click[k];
                }
            }
        } else {
            for k in 0..len {
                cl[k] = ml[k];
                cr[k] = mr[k];
                if to_main {
                    ml[k] += click[k];
                    mr[k] += click[k];
                }
                if to_cue {
                    cl[k] += click[k];
                    cr[k] += click[k];
                }
            }
        }
        // 1.6.1 outs: CUE 2 to 4 into their device-block buffers.
        let at = self.studio.at;
        for q in 1..crate::cues::MAX_CUES {
            if !self.studio.on[q] {
                continue;
            }
            let g = prog.cues[q].click;
            let st = &mut *self.studio;
            let (mix, out) = (&st.mix[q], &mut st.out[q - 1]);
            let end = (at + len).min(out[0].len());
            let m = end.saturating_sub(at);
            for ch in 0..2 {
                let o = &mut out[ch][at..end];
                for k in 0..m {
                    o[k] = mix[ch][k] + click[k] * g;
                }
            }
        }
        // A file heard from the sample panel: after everything (1.19
        // browse: unless a track played it through its effects).
        if pv_on && pv_track.is_none() {
            let mut pk = [0.0f32; 2];
            for k in 0..len {
                let (a, b) = (self.pv_l[k], self.pv_r[k]);
                ml[k] += a;
                mr[k] += b;
                cl[k] += a;
                cr[k] += b;
                pk[0] = pk[0].max(ml[k].abs());
                pk[1] = pk[1].max(mr[k].abs());
            }
            // The master's meter shows what is heard.
            self.status.master_peak[0].raise(pk[0]);
            self.status.master_peak[1].raise(pk[1]);
        }
        if pv_on {
            let done = self
                .preview
                .as_ref()
                .is_some_and(|pv| !self.preview_opts.looped && self.preview_at >= pv.l.len());
            if done {
                if let Some(old) = self.preview.take() {
                    self.give_back(Back::Preview(old));
                }
            }
        }
        if self.routes.iter().any(Option::is_some) {
            self.route_out(
                &prog,
                pos,
                rolling,
                [&mut *ml, &mut *mr, &mut *cl, &mut *cr],
            );
        }
        if recording {
            if let Some(r) = self.rec.as_mut() {
                r.frames += len as u64;
            }
        }
        // Move on.
        if let Some((from, left, total)) = self.xfade {
            self.xfade = if left > len {
                Some((from + len as i64, left - len, total))
            } else {
                None
            };
        }
        let mut next = if self.playing { pos + len as i64 } else { pos };
        if self.playing {
            if let Some((s, e)) = prog.looping.filter(|_| !self.live_mode) {
                if pos < e && next >= e {
                    next = s;
                    self.pass = self.pass.wrapping_add(1);
                    self.flush_notes();
                    if recording && self.rec_looping {
                        let f = self.rec.as_ref().map(|r| r.frames).unwrap_or(0);
                        self.event(Event::Looped { frames: f });
                    }
                }
            }
            if self.live_mode {
                if self.live_at >= 0 && next >= self.live_at {
                    let to = self.live_next.max(0) as usize;
                    if let Some(q) = prog.parts.get(to) {
                        if q.fade > 0 {
                            self.xfade = Some((next, q.fade, q.fade));
                        }
                        next = q.start;
                        self.flush_notes();
                        self.event(Event::Part { index: to as i64 });
                    }
                    self.live_at = -1;
                    self.live_next = -1;
                } else if let Some(q) = prog.parts.iter().find(|q| pos >= q.start && pos < q.end) {
                    if next >= q.end && q.hold {
                        next = q.start;
                        self.pass = self.pass.wrapping_add(1);
                        self.flush_notes();
                    }
                }
            }
        }
        self.pos = next;
        let part = prog
            .parts
            .iter()
            .position(|q| next >= q.start && next < q.end)
            .map(|i| i as i64)
            .unwrap_or(-1);
        self.status.live_part.store(part, Ordering::Relaxed);
        self.status
            .live_next
            .store(self.live_next, Ordering::Relaxed);
        self.status.live_at.store(self.live_at, Ordering::Relaxed);
        self.prog = Some(prog);
    }
}

/// The meter's numerator at sample `start` and one count of it there in
/// samples (fractional): what a plain count-in counts in.
pub(super) fn count_step(p: &Program, start: i64) -> (u32, f64) {
    let beat = p.tempo.sample_to_beat(start.max(0) as f64);
    let (num, den) = p.tempo.meter_at(beat);
    (
        num.max(1),
        p.tempo.samples_per_beat(beat) * 4.0 / den.max(1) as f64,
    )
}

/// A plain count-in into a recording at `start`: the count that starts at
/// sample `s` before it, counted back from the start (1: the last count
/// before it). `(num, step)` is [`count_step`] at `start`.
pub(super) fn count_back((_, step): (u32, f64), start: i64, s: i64) -> Option<i64> {
    if step < 1.0 || s >= start {
        return None;
    }
    let n = ((start - s) as f64 / step).round();
    if n < 1.0 || start - (n * step).round() as i64 != s {
        return None;
    }
    Some(n as i64)
}

/// [`count_back`] as the click hears it: Some(accent) on a bar's first count.
fn count_beat(cs: (u32, f64), start: i64, s: i64) -> Option<bool> {
    count_back(cs, start, s).map(|n| n % cs.0 as i64 == 0)
}

impl Rt {
    // 1.5.0 loop
    /// The routes (`Cmd::Routes`): each one owns its output channel; a
    /// route to a cue channel silences both cue channels first.
    fn route_out(&mut self, prog: &Program, pos: i64, rolling: bool, outs: [&mut [f32]; 4]) {
        let [ml, mr, cl, cr] = outs;
        let len = ml.len().min(self.route_m.len());
        let routes = self.routes;
        self.route_m[..len].copy_from_slice(&ml[..len]);
        if routes.iter().flatten().any(|r| r.out >= 2) {
            cl.fill(0.0);
            cr.fill(0.0);
        }
        for r in routes.iter().flatten() {
            let (a, b) = (&mut self.route_l[..len], &mut self.route_r[..len]);
            match r.src {
                None => a.copy_from_slice(&self.route_m[..len]),
                Some(id) => {
                    a.fill(0.0);
                    b.fill(0.0);
                    if rolling {
                        if let Some(t) = prog.tracks.iter().find(|t| t.id == id) {
                            read_clips(t, pos, a, b, |_| 1.0);
                        }
                    }
                    for k in 0..len {
                        a[k] = 0.5 * (a[k] + b[k]);
                    }
                }
            }
            let o: &mut [f32] = match r.out {
                0 => &mut *ml,
                1 => &mut *mr,
                2 => &mut *cl,
                _ => &mut *cr,
            };
            o[..len].copy_from_slice(&self.route_l[..len]);
        }
    }
}

// 1.7.0 timing
/// The click's delay line (`Rt::click_ring`): a power of two, longer than
/// any mix delay (2.7 s at 48 kHz).
const CLICK_RING: usize = 1 << 17;

/// The subdivision clicks' peak (the counts are 0.6): 6 dB under them.
const CLICK_SUB_PEAK: f32 = 0.3;

/// What the click plays at a sample (1.6.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tick {
    /// A count of the meter (accent: the first of a bar).
    Count(bool),
    /// A subdivision between counts.
    Sub,
}

/// The click at sample `s`: a count of the meter, or with a subdivision
/// on, an eighth or sixteenth between them (never during a count-in
/// before the start).
fn click_tick(p: &Program, s: i64) -> Option<Tick> {
    // 1.16 feel: tempo breathing moves the click with the band.
    if let Some(w) = p.click_warp.as_ref().filter(|_| s >= 0) {
        return click_warped(p, w, s);
    }
    if let Some(a) = click_beat(p, s) {
        return Some(Tick::Count(a));
    }
    if p.click_sub == 0 || s < 0 {
        return None;
    }
    let step = 4.0 / p.click_sub as f64;
    let b0 = p.tempo.sample_to_beat(s as f64);
    let b1 = p.tempo.sample_to_beat(s as f64 + 1.0);
    let (n0, n1) = ((b0 / step).floor(), (b1 / step).floor());
    if n1 <= n0 {
        return None;
    }
    // Not where a count is (that one is the count's).
    let count = 4.0 / p.tempo.meter_at(b1).1 as f64;
    let at = n1 * step / count;
    if (at - at.round()).abs() < 1e-6 {
        return None;
    }
    Some(Tick::Sub)
}

// 1.16 feel
/// `click_tick` with the click moved by tempo breathing: the count falls
/// where the band's breathing puts its beat (continuous, so a count is
/// never doubled or lost to rounding).
fn click_warped(p: &Program, w: &super::program::PLane, s: i64) -> Option<Tick> {
    let x0 = s as f64 - f64::from(w.at(s));
    let x1 = (s + 1) as f64 - f64::from(w.at(s + 1));
    if x1 <= 0.0 {
        return None;
    }
    if x0 <= 0.0 {
        return Some(Tick::Count(true));
    }
    let b0 = p.tempo.sample_to_beat(x0);
    let b1 = p.tempo.sample_to_beat(x1);
    let (bar0, c0, _) = p.tempo.bar_of(b0);
    let (bar1, c1, f1) = p.tempo.bar_of(b1);
    if (bar1, c1) != (bar0, c0) && f1 < 0.5 {
        return Some(Tick::Count(c1 == 0));
    }
    if p.click_sub == 0 {
        return None;
    }
    let step = 4.0 / p.click_sub as f64;
    let (n0, n1) = ((b0 / step).floor(), (b1 / step).floor());
    if n1 <= n0 {
        return None;
    }
    let count = 4.0 / p.tempo.meter_at(b1).1 as f64;
    let at = n1 * step / count;
    if (at - at.round()).abs() < 1e-6 {
        return None;
    }
    Some(Tick::Sub)
}

/// Whether a count of the meter starts at sample `s` (Some(accent)).
fn click_beat(p: &Program, s: i64) -> Option<bool> {
    let spb0 = p.tempo.samples_per_beat(0.0);
    if s < 0 {
        // Count-in before the start: the first tempo and meter.
        let count = 4.0 / p.tempo.meter_at(0.0).1 as f64;
        let step = (spb0 * count).round() as i64;
        if step > 0 && (-s) % step == 0 {
            let n = (-s) / step;
            let per_bar = p.tempo.meter_at(0.0).0 as i64;
            return Some(n % per_bar == 0);
        }
        return None;
    }
    let b0 = p.tempo.sample_to_beat(s as f64);
    let b1 = p.tempo.sample_to_beat(s as f64 + 1.0);
    let (bar0, c0, _) = p.tempo.bar_of(b0);
    let (bar1, c1, f1) = p.tempo.bar_of(b1);
    if s == 0 {
        return Some(true);
    }
    if (bar1, c1) != (bar0, c0) && f1 < 0.5 {
        Some(c1 == 0)
    } else {
        None
    }
}

/// 1.16.0: frames from `pos` (a block of `len` frames starts there) to
/// the first sound the timeline gives a track after this block and
/// within `horizon` frames, or None. `find(from, to, covering)` is the
/// track's first onset in `from..to` (`track_onset`); past the loop end
/// (`looping`, start and end) the search goes on from the loop start,
/// where a clip that plays through it counts (`covering`), counted from
/// the block the loop wraps in (the engine wraps at a block's end).
pub(crate) fn onset_ahead(
    pos: i64,
    len: i64,
    horizon: i64,
    looping: Option<(i64, i64)>,
    find: impl Fn(i64, i64, bool) -> Option<i64>,
) -> Option<i64> {
    if len <= 0 {
        return None;
    }
    let from = pos + len;
    let mut to = pos + horizon;
    let mut wrap = None;
    if let Some((s, e)) = looping.filter(|(s, e)| e > s && pos < *e) {
        // Frames until the timeline is back at the loop start.
        let at = (e - pos + len - 1) / len * len;
        if at < horizon {
            wrap = Some((s, at));
        }
        to = to.min(pos + at);
    }
    if to > from {
        if let Some(x) = find(from, to, false) {
            return Some(x - pos);
        }
    }
    let (s, at) = wrap?;
    find(s, s + horizon - at, true).map(|x| at + (x - s).max(0))
}

/// 1.16.0: track `t`'s first clip start or note in `from..to`
/// (`covering`: a clip playing at `from` counts as starting there).
fn track_onset(t: &PTrack, from: i64, to: i64, covering: bool) -> Option<i64> {
    let mut best: Option<i64> = None;
    let mut see = |at: i64| {
        if at >= from && at < to && best.is_none_or(|b| at < b) {
            best = Some(at);
        }
    };
    for c in &t.audio {
        if covering && c.start < from && c.end() > from {
            see(from);
        } else {
            see(c.start);
        }
    }
    if let Some(e) = t.midi.get(t.midi.partition_point(|e| e.0 < from)) {
        see(e.0);
    }
    if let Some(e) = t.gated.get(t.gated.partition_point(|e| e.0 < from)) {
        see(e.0);
    }
    best
}

/// 1.16.0: one block's pre-wake decisions (`Rt::prewake`).
pub(crate) struct WakePlan {
    /// A track may start warming in this block (the gap since the last
    /// start has passed).
    may: bool,
    /// Tracks that started warming this block.
    pub(crate) started: usize,
}

impl WakePlan {
    pub(crate) fn new(may: bool) -> WakePlan {
        WakePlan { may, started: 0 }
    }

    /// Whether a track's sleeping plugins run this block. `due`: it has
    /// one and sound comes within the horizon; `warming` (the track's
    /// state): it started already, and goes on without counting again.
    /// A track that is due starts only in a block that may start one and
    /// while fewer than `PREWAKE_NEW` did in it, else it tries again in a
    /// later block (or wakes at its sound, as without this).
    pub(crate) fn hold(&mut self, warming: &mut bool, due: bool) -> bool {
        if !due {
            *warming = false;
            return false;
        }
        if !*warming {
            if !self.may || self.started >= PREWAKE_NEW {
                return false;
            }
            self.started += 1;
            *warming = true;
        }
        true
    }
}

/// Read a track's audio clips at `pos` into `l`, `r` with gain `g(k)`.
fn read_clips(
    t: &super::program::PTrack,
    pos: i64,
    l: &mut [f32],
    r: &mut [f32],
    g: impl Fn(usize) -> f32,
) {
    let len = l.len() as i64;
    for c in &t.audio {
        if c.start >= pos + len || c.end() <= pos {
            continue;
        }
        let a = (c.start - pos).max(0) as usize;
        let b = ((c.end() - pos).min(len)) as usize;
        for k in a..b {
            let f = (pos + k as i64 - c.start) as u64;
            let e = c.env(f) * g(k);
            let (x, y) = c.frame(c.src + f);
            l[k] += x * e;
            r[k] += y * e;
        }
    }
}

/// Part morphing's level for send `k` of `t` (a gain), if it holds it.
#[inline]
fn morph_send(t: &super::program::PTrack, k: usize, mcur: &[f32]) -> Option<f32> {
    t.morph_sends
        .get(k)
        .copied()
        .flatten()
        .and_then(|i| mcur.get(i).copied())
        .filter(|v| v.is_finite())
        .map(db_to_gain)
}

/// Part morphing's parameter values for slot `slot` of `t` at the slice
/// start (a parameter with automation keeps its lane).
fn morph_events(
    t: &super::program::PTrack,
    slot: usize,
    events: &mut Vec<(usize, usize, f32)>,
    mcur: &[f32],
) {
    for &(s, p, k) in &t.morph_params {
        if s != slot || t.lanes.iter().any(|l| l.target == PTarget::Param(s, p)) {
            continue;
        }
        if let Some(v) = mcur.get(k).copied().filter(|v| v.is_finite()) {
            if events.len() < events.capacity() {
                events.push((0, p, v));
            }
        }
    }
    niruaudio::plugin::sort_events(events, |e| e.0);
}

/// 1.6.1 mod: the modulators' events for slot `slot` of `t`, after its
/// automation and morphing (a modulation goes on top of their value).
#[inline]
fn mod_events(c: &Ctx, t: &PTrack, slot: usize, events: &mut Vec<(usize, usize, f32)>) {
    if t.mods.is_empty() {
        return;
    }
    super::modrt::param_events(c.mrows, &t.mods, slot, events);
    niruaudio::plugin::sort_events(events, |e| e.0);
}

/// The notes and controllers the clip events before `pos` leave on, as
/// events at offset 0 into `notes` (controllers first); `held` learns the
/// keys. Allocation-free (state on the stack).
fn chase(
    midi: &[(i64, [u8; 3])],
    gated: &[(i64, [u8; 3], u32)],
    pass: u32,
    pos: i64,
    held: &mut [u128; 16],
    notes: &mut Vec<Note>,
) {
    let upto = midi.partition_point(|e| e.0 < pos);
    let gupto = gated.partition_point(|e| e.0 < pos);
    if upto == 0 && gupto == 0 {
        return;
    }
    let mut on = [0u128; 16];
    let mut vel = [[0u8; 128]; 16];
    let mut cc = [0u128; 16];
    let mut cc_val = [[0u8; 128]; 16];
    let mut bend = [None::<[u8; 2]>; 16];
    // Both lists in time order: notes with a chance count when they play
    // on this pass (the same decision the loop below makes).
    let (mut i, mut j) = (0, 0);
    while i < upto || j < gupto {
        let d = if j >= gupto || (i < upto && midi[i].0 <= gated[j].0) {
            i += 1;
            midi[i - 1].1
        } else {
            j += 1;
            let (_, d, g) = gated[j - 1];
            if !crate::model::chance_plays((g >> 24) as u8, g & 0xff_ffff, pass) {
                continue;
            }
            d
        };
        let ch = (d[0] & 15) as usize;
        let k = (d[1] & 127) as usize;
        match d[0] & 0xf0 {
            0x90 if d[2] > 0 => {
                on[ch] |= 1u128 << k;
                vel[ch][k] = d[2];
            }
            0x80 | 0x90 => on[ch] &= !(1u128 << k),
            0xb0 if k < 120 => {
                cc[ch] |= 1u128 << k;
                cc_val[ch][k] = d[2];
            }
            0xe0 => bend[ch] = Some([d[1], d[2]]),
            _ => {}
        }
    }
    let mut push = |d: [u8; 3]| {
        if let Some(n) = Note::from_midi(0, d) {
            if notes.len() < notes.capacity() {
                notes.push(n);
            }
        }
    };
    for ch in 0..16u8 {
        let c = ch as usize;
        for k in 0..128u8 {
            if cc[c] >> k & 1 == 1 {
                push([0xb0 | ch, k, cc_val[c][k as usize]]);
            }
        }
        if let Some([a, b]) = bend[c] {
            push([0xe0 | ch, a, b]);
        }
        for k in 0..128u8 {
            if on[c] >> k & 1 == 1 {
                push([0x90 | ch, k, vel[c][k as usize]]);
                held[c] |= 1u128 << k;
            }
        }
    }
}

/// The parameter automation of slot `slot` for this slice into `events`.
fn param_events(
    t: &super::program::PTrack,
    slot: usize,
    pos: i64,
    len: usize,
    events: &mut Vec<(usize, usize, f32)>,
    touched: &[(usize, usize)],
    rolling: bool,
) {
    events.clear();
    if !rolling {
        return;
    }
    for lane in &t.lanes {
        if let PTarget::Param(s, p) = lane.target {
            if s != slot || touched.contains(&(s, p)) {
                continue;
            }
            push_steps(events, p, pos, len, |s| lane.at(s));
        }
    }
    niruaudio::plugin::sort_events(events, |e| e.0);
}

/// Parameter values at the slice start and at every multiple of
/// `AUTO_STEP` samples (absolute), so a render does not depend on the
/// block size.
fn push_steps(
    events: &mut Vec<(usize, usize, f32)>,
    param: usize,
    pos: i64,
    len: usize,
    at: impl Fn(i64) -> f32,
) {
    let step = AUTO_STEP as i64;
    let mut k = 0usize;
    while k < len {
        if events.len() < events.capacity() {
            events.push((k, param, at(pos + k as i64)));
        }
        let s = pos + k as i64;
        let next = (s.div_euclid(step) + 1) * step;
        k += (next - s) as usize;
    }
}

/// 1.19 cpu: the clock for a plugin's time, only while plugins are
/// timed (else 0, no clock read).
#[inline]
fn fx_clock(c: &Ctx) -> u64 {
    if c.fx_time {
        mono_ns()
    } else {
        0
    }
}

/// CLOCK_MONOTONIC in nanoseconds.
pub fn mono_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid out-pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// What processing a track reads in one slice: shared by the audio
/// thread and the worker threads (`super::pool`).
struct Ctx<'a> {
    // 1.19 browse
    /// The track the preview plays through (u32::MAX: none), and this
    /// slice of it (empty: none).
    pv_track: u32,
    pv_l: &'a [f32],
    pv_r: &'a [f32],
    tracks: &'a [PTrack],
    trts: *mut Option<Box<TrackRt>>,
    ntrts: usize,
    slots: *mut Option<Box<dyn Slot>>,
    nslots: usize,
    bus_bufs: *mut [Vec<f32>; 2],
    nbus: usize,
    ins: &'a [&'a [f32]],
    /// Live MIDI for the input (or armed) track, and for one track each.
    live: &'a [Note],
    live_to: &'a [(u32, Note)],
    touched: &'a [(usize, usize)],
    status: &'a Status,
    input_track: u32,
    /// 1.16 drums2: this slice's number (`Slot::aux`).
    slice: u64,
    pos: i64,
    /// The loop pass (chance of notes).
    pass: u32,
    len: usize,
    rolling: bool,
    recording: bool,
    /// Tape-style monitoring of a punch (armed tracks on AUTO).
    punch: Option<PunchMon>,
    panic: bool,
    input_by_arm: bool,
    xf: Option<(i64, usize, usize)>,
    heat: &'a crate::model::Heat,
    desk: u8,
    heat_on: bool,
    compare: bool,
    transport: Transport,
    /// Part morphing: the values now, and whether they moved this slice.
    mcur: &'a [f32],
    mdirty: bool,
    // 1.6.1 outs
    /// The cue mixes to sum into (null: no cue mix plays); only the
    /// mixing thread touches them.
    cue_mix: *mut [[Vec<f32>; 2]; crate::cues::MAX_CUES],
    // 1.6.1 mod
    mrows: &'a super::modrt::ModRows,
    /// Tracks mixed so far (in order).
    mixed: AtomicUsize,
    /// Time spent processing tracks (all threads, ns).
    work_ns: AtomicU64,
    // 1.18 antic
    /// The rings of the tracks rendered ahead (null: none), each track's
    /// mode this slice (`ahead::MODE_*` by `PTrack::rt`; null: all live)
    /// and where this slice is in the rings.
    ahead: *const super::ahead::Shared,
    amode: *const u8,
    aoff: usize,
    // 1.19 cpu
    /// Time each plugin (`Status::fx_time`).
    fx_time: bool,
}

// SAFETY: the raw pointers are only dereferenced as `process_track` and
// `mix_track` describe: one thread per track state and slot, busses read
// after their feeders are mixed.
unsafe impl Sync for Ctx<'_> {}

impl super::pool::Job for Ctx<'_> {
    fn tasks(&self) -> usize {
        self.tracks.len()
    }
    fn ready(&self, i: usize) -> bool {
        self.tracks[i].wait <= self.mixed.load(Ordering::Acquire)
    }
    fn run(&self, i: usize) {
        // SAFETY: the pool runs each task once per job.
        unsafe { process_track(self, i) }
    }
}

/// Track `t`'s state as a pointer (1.18 antic: the audio thread and the
/// producer use different fields of a track rendered ahead, so neither
/// takes a reference to the whole).
///
/// # Safety
/// No other thread uses the fields the caller uses.
unsafe fn trt_ptr(c: &Ctx, t: &PTrack) -> Option<*mut TrackRt> {
    if t.rt >= c.ntrts {
        return None;
    }
    (*c.trts.add(t.rt))
        .as_deref_mut()
        .map(|x| x as *mut TrackRt)
}

/// Slot `i`.
///
/// # Safety
/// No other reference to that slot may be alive.
unsafe fn slot_of<'a>(c: &Ctx, i: usize) -> Option<&'a mut (dyn Slot + 'static)> {
    if i >= c.nslots {
        return None;
    }
    (*c.slots.add(i)).as_deref_mut()
}

/// Bus buffer `b` (left, right).
///
/// # Safety
/// Nothing may write the buffer while the slices are alive (or read it
/// while they are, for writing).
unsafe fn bus_of<'a>(c: &Ctx, b: usize) -> (&'a mut [f32], &'a mut [f32]) {
    debug_assert!(b < c.nbus);
    let [l, r] = &mut *c.bus_bufs.add(b);
    (&mut l[..], &mut r[..])
}

// 1.6.1 route
/// The key (`TrackRt::kl`) of track `src`, `len` frames.
///
/// # Safety
/// Track `src` is processed in this slice (`PTrack::wait`) and nothing
/// writes its state while the slices are alive.
unsafe fn key_of<'a>(c: &Ctx, src: usize, len: usize) -> Option<(&'a [f32], &'a [f32])> {
    let t = c.tracks.get(src)?;
    if t.rt >= c.ntrts {
        return None;
    }
    let trt = (*c.trts.add(t.rt)).as_deref()?;
    Some((&trt.kl[..len], &trt.kr[..len]))
}

/// Process track `i` up to its fader: its input (the bus, the clips,
/// the device), notes, plugins, delay, fader and pan, meters. The result
/// stays in its `TrackRt` (and the pre-fader copy for pre-fader sends).
/// This is the per-track timing point: `work_ns` (the worker switch) and
/// `Status::track_ns` (the CPU popover's heaviest tracks) come from here.
///
/// # Safety
/// Called once per track per slice; a bus only after the tracks it waits
/// for are mixed.
unsafe fn process_track(c: &Ctx, i: usize) {
    let t0 = mono_ns();
    process_track_timed(c, i);
    let dt = mono_ns().saturating_sub(t0);
    c.work_ns.fetch_add(dt, Ordering::Relaxed);
    let t = &c.tracks[i];
    if let Some(a) = c.status.track_ns.get(t.meter) {
        a.fetch_add(dt, Ordering::Relaxed);
    }
}

/// 1.6.5 ui: add the time since `t0` to plugin `slot`'s count
/// (`Status::slot_ns`); returns now. 1.19 cpu: only while plugins are
/// timed (`Ctx::fx_time`), else no clock is read.
#[inline]
fn slot_time(c: &Ctx, slot: usize, t0: u64) -> u64 {
    if !c.fx_time {
        return t0;
    }
    let now = mono_ns();
    if let Some(a) = c.status.slot_ns.get(slot) {
        a.fetch_add(now.saturating_sub(t0), Ordering::Relaxed);
    }
    now
}

/// Whether the whole chain of a stopped track may skip this slice:
/// nothing reaches it (no notes, input, automation or morphing; a bus
/// that hears nothing), it has given exact silence long enough for the
/// delay line to be empty, HEAT rests, and every plugin sleeps deeply
/// (`Slot::doze`, which also keeps their wake checks counting).
///
/// # Safety
/// As `process_track` (the slots are this track's).
unsafe fn chain_sleeps(
    c: &Ctx,
    t: &PTrack,
    quiet: (bool, usize, bool),
    l: &[f32],
    r: &[f32],
) -> bool {
    let (flush, frames, heat_rests) = quiet;
    if c.rolling || c.panic || c.mdirty || c.transport.offline || flush || frames < MAX_DELAY {
        return false;
    }
    if t.kind == TrackKind::Audio && t.input.is_some() && (t.armed || t.monitor) {
        return false;
    }
    // 1.19 browse: a preview plays through it.
    if t.id == c.pv_track && !c.pv_l.is_empty() {
        return false;
    }
    // 1.16 drums2: a kit output follows its instrument, which decides.
    if t.aux_src.is_some() {
        return false;
    }
    if t.kind == TrackKind::Instrument {
        let takes_live = if c.input_by_arm {
            t.live_armed
        } else {
            t.live_from == c.input_track
        };
        if (takes_live && !c.live.is_empty())
            || c.live_to
                .iter()
                .any(|(id, _)| *id == t.id || *id == t.live_from)
        {
            return false;
        }
    }
    if c.heat_on && t.bus.is_none() && !heat_rests {
        return false;
    }
    if t.bus.is_some() && !l.iter().chain(r.iter()).all(|x| *x == 0.0) {
        return false;
    }
    let mut all = true;
    for &s in t.gens.iter().chain(t.instrument.iter()).chain(t.fx.iter()) {
        if let Some(s) = slot_of(c, s) {
            all &= s.doze(false);
        }
    }
    all
}

/// `process_track` without the timing. 1.18 antic: a track rendered
/// ahead (`Ctx::amode`) only takes its slice from its ring (or silence
/// while the transport does not roll) and runs the fader from there.
///
/// # Safety
/// As `process_track`.
unsafe fn process_track_timed(c: &Ctx, i: usize) {
    let t = &c.tracks[i];
    let Some(p) = trt_ptr(c, t) else { return };
    let len = c.len;
    let l = &mut (&mut (*p).l)[..len];
    let r = &mut (&mut (*p).r)[..len];
    let mode = if c.amode.is_null() || t.rt >= MAX_TRACKS {
        super::ahead::MODE_LIVE
    } else {
        *c.amode.add(t.rt)
    };
    match mode {
        super::ahead::MODE_RING => {
            let s = &*c.ahead;
            let b = s.buf(t.rt);
            if b.is_null() {
                l.fill(0.0);
                r.fill(0.0);
            } else {
                l.copy_from_slice(std::slice::from_raw_parts(b.add(c.aoff), len));
                r.copy_from_slice(std::slice::from_raw_parts(b.add(s.frames + c.aoff), len));
            }
        }
        super::ahead::MODE_SILENT => {
            l.fill(0.0);
            r.fill(0.0);
        }
        _ => {
            if !pre_fader(c, t, p, l, r) {
                return;
            }
        }
    }
    post_fader(c, t, p, l, r);
}

/// A track up to its fader: its input, notes, plugins and delay
/// compensation into `l`, `r`. False when its chain slept this slice
/// (`chain_sleeps`: silence, nothing after the fader to do). 1.18 antic:
/// the producer renders tracks ahead with this, into their rings. It
/// touches only the state before the fader (the flags, notes, HEAT, the
/// delay line), the audio thread only the state after it.
///
/// # Safety
/// As `process_track`; `p` is `t`'s state.
unsafe fn pre_fader(c: &Ctx, t: &PTrack, p: *mut TrackRt, l: &mut [f32], r: &mut [f32]) -> bool {
    let (len, pos, rolling, transport) = (c.len, c.pos, c.rolling, c.transport);
    let (mcur, mdirty) = (c.mcur, c.mdirty);
    let quiet = ((*p).flush, (*p).quiet, (*p).heat.resting());
    match t.bus {
        Some(b) => {
            let (bl, br) = bus_of(c, b);
            l.copy_from_slice(&bl[..len]);
            r.copy_from_slice(&br[..len]);
        }
        None => {
            l.fill(0.0);
            r.fill(0.0);
        }
    }
    if chain_sleeps(c, t, quiet, l, r) {
        // Stopped, nothing reaches it and every plugin sleeps: silence,
        // without walking the chain (deeper than each plugin's own sleep).
        c.status.chain_skips.fetch_add(1, Ordering::Relaxed);
        l.fill(0.0);
        r.fill(0.0);
        for f in &t.follows {
            c.mrows.follow(f, l, r);
        }
        if t.sends.iter().any(|s| s.2) || t.cue_any {
            (&mut (*p).pl)[..len].fill(0.0);
            (&mut (*p).pr)[..len].fill(0.0);
        }
        if t.key_tap {
            (&mut (*p).kl)[..len].fill(0.0);
            (&mut (*p).kr)[..len].fill(0.0);
        }
        return false;
    }
    let notes = &mut (*p).notes;
    let events = &mut (*p).events;
    // Instruments: notes from the clips and the keyboard.
    if t.kind == TrackKind::Instrument {
        notes.clear();
        if (*p).flush || c.panic {
            let sound = c.panic;
            for ch in 0..16u8 {
                if (*p).held[ch as usize] != 0 || ch == 0 {
                    notes.push(Note {
                        offset: 0,
                        kind: NoteKind::AllOff { sound },
                        channel: ch,
                    });
                }
            }
            (*p).held = [0; 16];
            (*p).flush = false;
        }
        if rolling && (*p).chase {
            (*p).chase = false;
            chase(&t.midi, &t.gated, c.pass, pos, &mut (*p).held, notes);
        }
        if rolling {
            let mut take = |s: i64, d: [u8; 3]| {
                if let Some(n) = Note::from_midi((s - pos) as u32, d) {
                    match n.kind {
                        NoteKind::On { key, .. } => {
                            (*p).held[(d[0] & 15) as usize] |= 1u128 << (key & 127)
                        }
                        NoteKind::Off { key, .. } => {
                            (*p).held[(d[0] & 15) as usize] &= !(1u128 << (key & 127))
                        }
                        _ => {}
                    }
                    if notes.len() < notes.capacity() {
                        notes.push(n);
                    }
                }
            };
            let from = t.midi.partition_point(|e| e.0 < pos);
            for &(s, d) in &t.midi[from..] {
                if s >= pos + len as i64 {
                    break;
                }
                take(s, d);
            }
            // Notes with a chance: decided for this pass of the loop.
            let from = t.gated.partition_point(|e| e.0 < pos);
            for &(s, d, g) in &t.gated[from..] {
                if s >= pos + len as i64 {
                    break;
                }
                if crate::model::chance_plays((g >> 24) as u8, g & 0xff_ffff, c.pass) {
                    take(s, d);
                }
            }
        }
        let takes_live = if c.input_by_arm {
            t.live_armed
        } else {
            t.live_from == c.input_track
        };
        if takes_live {
            for n in c.live {
                if notes.len() < notes.capacity() {
                    notes.push(*n);
                }
            }
        }
        for (id, n) in c.live_to {
            if (*id == t.id || *id == t.live_from) && notes.len() < notes.capacity() {
                notes.push(*n);
            }
        }
        niruaudio::plugin::sort_events(notes, |n| n.offset);
        for &g in &t.gens {
            if let Some(s) = slot_of(c, g) {
                param_events(t, g, pos, len, events, c.touched, rolling);
                if mdirty {
                    morph_events(t, g, events, mcur);
                }
                mod_events(c, t, g, events);
                // A generator passes its audio input through; it runs on
                // the track buffer (silence so far).
                let t1 = fx_clock(c);
                s.process(l, r, notes, transport, events);
                slot_time(c, g, t1);
                let out = s.out_notes();
                for nt in out {
                    if notes.len() < notes.capacity() {
                        notes.push(*nt);
                    }
                }
                niruaudio::plugin::sort_events(notes, |n| n.offset);
            }
        }
        if let Some(i) = t.instrument {
            if let Some(s) = slot_of(c, i) {
                param_events(t, i, pos, len, events, c.touched, rolling);
                if mdirty {
                    morph_events(t, i, events, mcur);
                }
                mod_events(c, t, i, events);
                let t1 = fx_clock(c);
                s.aux_slice(c.slice);
                s.process(l, r, notes, transport, events);
                slot_time(c, i, t1);
            }
        }
    }
    // Audio: the clips, or the input while monitoring (recording takes
    // the input in `mix_track`).
    if t.kind == TrackKind::Audio {
        let monitoring = t.monitor;
        // Tape-style punch monitoring: an armed track on AUTO plays its
        // clips outside the punch and hears its input inside it.
        let tape = c.punch.filter(|_| t.armed && t.auto_mon && rolling);
        if let Some(pm) = tape {
            let pos = c.pos;
            read_clips(t, pos, l, r, |k| {
                let w = pm.input(pos + k as i64);
                (w * std::f32::consts::FRAC_PI_2).cos()
            });
        } else if rolling && !(c.recording && t.armed) {
            match c.xf {
                Some((from, left, total)) => {
                    read_clips(t, pos, l, r, |k| {
                        if k < left {
                            1.0 - (left - k) as f32 / total as f32
                        } else {
                            1.0
                        }
                    });
                    read_clips(t, from, l, r, |k| {
                        if k < left {
                            (left - k) as f32 / total as f32
                        } else {
                            0.0
                        }
                    });
                }
                None => read_clips(t, pos, l, r, |_| 1.0),
            }
        }
        // 1.16 drums2: KIT OUTPUTS, an output of another track's
        // instrument (that track ran before this one: `PTrack::wait`).
        if let Some((si, k)) = t.aux_src {
            if si < c.nslots {
                if let Some((a, b)) = (*c.slots.add(si))
                    .as_deref()
                    .and_then(|s| s.aux(k, c.slice))
                {
                    let n = len.min(a.len()).min(b.len());
                    for i in 0..n {
                        l[i] += a[i];
                        r[i] += b[i];
                    }
                }
            }
        }
        // The input only for armed or monitoring tracks: the others
        // neither hear nor meter it (retro capture keeps its own rings).
        if let Some((a, b)) = t.input.filter(|_| t.armed || t.monitor) {
            let (ia, ib) = (
                c.ins.get(a).copied().unwrap_or(&[]),
                c.ins.get(b).copied().unwrap_or(&[]),
            );
            let mut ipk = 0.0f32;
            for k in 0..len {
                let x = ia.get(k).copied().unwrap_or(0.0);
                let y = ib.get(k).copied().unwrap_or(0.0);
                ipk = ipk.max(x.abs()).max(y.abs());
                if let Some(pm) = tape {
                    let g = (pm.input(c.pos + k as i64) * std::f32::consts::FRAC_PI_2).sin();
                    l[k] += x * g;
                    r[k] += y * g;
                } else if monitoring {
                    l[k] += x;
                    r[k] += y;
                }
            }
            c.status.peaks[t.meter.min(MAX_TRACKS - 1)][2].raise(ipk);
        }
    }
    // 1.19 browse: the preview heard through this track's effects.
    if t.id == c.pv_track && c.pv_l.len() >= len && c.pv_r.len() >= len {
        for k in 0..len {
            l[k] += c.pv_l[k];
            r[k] += c.pv_r[k];
        }
    }
    if t.trim != 1.0 {
        for k in 0..len {
            l[k] *= t.trim;
            r[k] *= t.trim;
        }
    }
    // HEAT: the channel's preamp and transformer, before its effects
    // (busses are summing amps: the master's stage).
    if c.heat_on && t.bus.is_none() {
        (*p).heat.process(c.heat, c.desk, l, r, c.compare, false);
    }
    // 1.6.5 ui: each effect's time (with its automation), one clock
    // read per effect (1.19 cpu: only while they are timed).
    let mut t1 = fx_clock(c);
    // 1.8 live: the live MIDI (a foot controller) reaches the effects that
    // want it (NIRURIG) on an audio track played live (armed or
    // monitored, with an input).
    let live_fx = t.kind == TrackKind::Audio
        && t.input.is_some()
        && (t.armed || t.monitor)
        && !c.live.is_empty();
    for (j, &f) in t.fx.iter().enumerate() {
        if let Some(s) = slot_of(c, f) {
            let fx_notes: &[Note] = if live_fx && s.entry().live_midi {
                c.live
            } else {
                &[]
            };
            param_events(t, f, pos, len, events, c.touched, rolling);
            if mdirty {
                morph_events(t, f, events, mcur);
            }
            mod_events(c, t, f, events);
            // 1.6.1 route: a keyed effect hears its key track.
            // 1.9.0 hw: a hardware insert hears the device inputs.
            if let Some(h) = s.hw() {
                h.run(l, r, c.ins, transport);
                t1 = slot_time(c, f, t1);
                continue;
            }
            // 1.19 mix: the insert's MIX below 100 %: its input, delayed
            // by its latency, blended with what it gives back.
            let mix = t.fx_mix.get(j).copied().unwrap_or(1.0);
            let blend = !t.fx_mix.is_empty();
            let keyed = t.keys.iter().find(|k| k.fx == j);
            // A keyed effect whose sound is delayed to meet its key has
            // that delay before it too.
            let lat = if blend {
                s.latency() as usize + keyed.map_or(0, |k| (-k.delay).max(0) as usize)
            } else {
                0
            };
            let dry = if blend {
                s.dry().filter(|d| d.active(mix)).map(|d| {
                    d.push(l, r);
                    d as *mut crate::plugins::DryLine
                })
            } else {
                None
            };
            match keyed {
                Some(k) => {
                    let key = key_of(c, k.src, len);
                    s.process_keyed(l, r, key, k.delay, fx_notes, transport, events);
                }
                None => s.process(l, r, fx_notes, transport, events),
            }
            if let Some(d) = dry {
                // SAFETY: the slot's own line, no other reference alive
                // (the slot is only used by this thread for this track).
                (*d).blend(l, r, lat, mix);
            }
            t1 = slot_time(c, f, t1);
        }
    }
    // 1.6.1 route: the key other tracks' effects hear.
    if t.key_tap {
        (&mut (*p).kl)[..len].copy_from_slice(l);
        (&mut (*p).kr)[..len].copy_from_slice(r);
    }
    // Exact silence out of the chain while stopped (`chain_sleeps`).
    if !rolling && l.iter().chain(r.iter()).all(|x| *x == 0.0) {
        (*p).quiet = (*p).quiet.saturating_add(len);
    } else {
        (*p).quiet = 0;
    }
    // Plugin delay compensation. 1.9.0 hw: the line is always written, so
    // a delay that changes while playing crossfades from the old one.
    let d = t.delay.min(MAX_DELAY - 1);
    if d != (*p).dcur {
        if (*p).dset && !c.transport.offline {
            (*p).dfrom = (*p).dcur;
            (*p).dleft = PDC_XF;
        } else {
            (*p).dleft = 0;
        }
        (*p).dcur = d;
    }
    (*p).dset = true;
    let mask = MAX_DELAY - 1;
    let dl = &mut (*p).dl;
    let dr = &mut (*p).dr;
    if (*p).dleft > 0 {
        let df = (*p).dfrom;
        for k in 0..len {
            let w = (*p).dpos;
            dl[w] = l[k];
            dr[w] = r[k];
            let (rd, ro) = ((w + MAX_DELAY - d) & mask, (w + MAX_DELAY - df) & mask);
            if (*p).dleft > 0 {
                let f = (*p).dleft as f32 / PDC_XF as f32;
                l[k] = dl[rd] * (1.0 - f) + dl[ro] * f;
                r[k] = dr[rd] * (1.0 - f) + dr[ro] * f;
                (*p).dleft -= 1;
            } else {
                l[k] = dl[rd];
                r[k] = dr[rd];
            }
            (*p).dpos = (w + 1) & mask;
        }
    } else if d > 0 {
        for k in 0..len {
            let w = (*p).dpos;
            let rd = (w + MAX_DELAY - d) & mask;
            dl[w] = l[k];
            dr[w] = r[k];
            l[k] = dl[rd];
            r[k] = dr[rd];
            (*p).dpos = (w + 1) & mask;
        }
    } else {
        // No delay: only the line is kept (for a later change).
        let w = (*p).dpos;
        let first = (MAX_DELAY - w).min(len);
        dl[w..w + first].copy_from_slice(&l[..first]);
        dr[w..w + first].copy_from_slice(&r[..first]);
        if first < len {
            let rest = (len - first).min(MAX_DELAY);
            dl[..rest].copy_from_slice(&l[first..first + rest]);
            dr[..rest].copy_from_slice(&r[first..first + rest]);
        }
        (*p).dpos = (w + len) & mask;
    }
    true
}

/// A track from its fader on: followers, the copy for pre-fader sends,
/// fader and pan (automation, morphing, VCAs, modulation), meters. On
/// the audio thread (or its workers) at play time, for every track.
///
/// # Safety
/// As `process_track`; `p` is `t`'s state.
unsafe fn post_fader(c: &Ctx, t: &PTrack, p: *mut TrackRt, l: &mut [f32], r: &mut [f32]) {
    let (len, pos, rolling) = (c.len, c.pos, c.rolling);
    let mcur = c.mcur;
    // 1.6.1 mod: the followers this track drives hear it here (after its
    // effects, before its fader: a muted track still drives them).
    for f in &t.follows {
        c.mrows.follow(f, l, r);
    }
    // Pre-fader sends are mixed later, from this copy.
    if (t.audible && t.sends.iter().any(|s| s.2)) || (t.cue_any && !c.cue_mix.is_null()) {
        (&mut (*p).pl)[..len].copy_from_slice(l);
        (&mut (*p).pr)[..len].copy_from_slice(r);
    }
    // Part morphing holds the fader and pan like automation does.
    let mv = |k: Option<usize>| {
        k.and_then(|k| mcur.get(k).copied())
            .filter(|v| v.is_finite())
    };
    let mvol = mv(t.morph_vol).map(db_to_gain).unwrap_or(t.vol);
    let mpan = mv(t.morph_pan).unwrap_or(t.pan);
    // Fader and pan (automation, ramped across the slice).
    let auto = rolling;
    let vol = if auto {
        lane_at(t, PTarget::Volume, pos, mvol)
    } else {
        mvol
    };
    let pan = if auto {
        lane_at(t, PTarget::Pan, pos, mpan)
    } else {
        mpan
    };
    let sign = if t.phase { -1.0 } else { 1.0 };
    let audible = if t.audible { 1.0 } else { 0.0 };
    let vlane = t.lanes.iter().find(|x| x.target == PTarget::Volume && auto);
    let plane = t.lanes.iter().find(|x| x.target == PTarget::Pan && auto);
    // 1.6.1 route: the VCA faders it follows (their automation while
    // playing); 1.0 for a track that follows none.
    let vca_auto = auto && !t.vca_lanes.is_empty();
    let vca_at = |s: i64| {
        if vca_auto {
            t.vca_lanes.iter().fold(t.vca_static, |g, x| g * x.at(s))
        } else {
            t.vca
        }
    };
    // 1.6.1 mod: modulated fader (a gain per point) and pan (an offset).
    let rows = c.mrows;
    let n = rows.n;
    let mut gpts = [1.0f32; super::modrt::MAXP];
    let mut ppts = [0.0f32; super::modrt::MAXP];
    let vmod = !t.mods.is_empty()
        && rows.sum(
            &t.mods,
            PTarget::Volume,
            crate::modulate::DB_RANGE,
            &mut gpts,
        );
    if vmod {
        for g in gpts.iter_mut().take(n) {
            *g = db_to_gain(*g);
        }
    }
    let pmod = !t.mods.is_empty() && rows.sum(&t.mods, PTarget::Pan, 1.0, &mut ppts);
    let mut pk = [0.0f32; 2];
    let (tl, tr);
    if vlane.is_some() || plane.is_some() || vca_auto || vmod || pmod {
        // Automation: exact per sample (the same at any block size).
        let (mut a, mut b) = (0.0, 0.0);
        for k in 0..len {
            let s = pos + k as i64;
            let mut v = vlane.map(|x| x.at(s)).unwrap_or(mvol) * vca_at(s);
            let mut p = plane.map(|x| x.at(s)).unwrap_or(mpan);
            if vmod {
                v *= rows.line(&gpts, k);
            }
            if pmod {
                p = (p + rows.line(&ppts, k)).clamp(-1.0, 1.0);
            }
            let (pl, pr) = if t.mono { pan_mono(p) } else { pan_stereo(p) };
            a = v * pl * sign * audible;
            b = v * pr * sign * audible;
            if t.mono {
                let m = l[k];
                l[k] = m * a;
                r[k] = m * b;
            } else {
                l[k] *= a;
                r[k] *= b;
            }
            pk[0] = pk[0].max(l[k].abs());
            pk[1] = pk[1].max(r[k].abs());
        }
        tl = a;
        tr = b;
    } else {
        let (pl, pr) = if t.mono {
            pan_mono(pan)
        } else {
            pan_stereo(pan)
        };
        let vol = vol * t.vca;
        tl = vol * pl * sign * audible;
        tr = vol * pr * sign * audible;
        let (sl, sr) = if (*p).gl < 0.0 {
            (tl, tr)
        } else {
            ((*p).gl, (*p).gr)
        };
        let inv = 1.0 / len as f32;
        for k in 0..len {
            let f = (k + 1) as f32 * inv;
            let a = sl + (tl - sl) * f;
            let b = sr + (tr - sr) * f;
            if t.mono {
                let m = l[k];
                l[k] = m * a;
                r[k] = m * b;
            } else {
                l[k] *= a;
                r[k] *= b;
            }
            pk[0] = pk[0].max(l[k].abs());
            pk[1] = pk[1].max(r[k].abs());
        }
    }
    (*p).gl = tl;
    (*p).gr = tr;
    let m = &c.status.peaks[t.meter.min(MAX_TRACKS - 1)];
    m[0].raise(pk[0]);
    m[1].raise(pk[1]);
}

/// A lane's value at `at` (or `dflt` without one).
fn lane_at(t: &PTrack, target: PTarget, at: i64, dflt: f32) -> f32 {
    t.lanes
        .iter()
        .find(|x| x.target == target)
        .map(|x| x.at(at))
        .unwrap_or(dflt)
}

/// Mix processed track `i`: the recording of its input, its sends (pre
/// fader ones first, as they were taken), its output into a bus or the
/// master, and its Live recording. Only the audio thread, in track order.
///
/// # Safety
/// Track `i` is processed and no thread uses its state or the busses
/// it writes.
unsafe fn mix_track(
    c: &Ctx,
    i: usize,
    master: *mut [Vec<f32>; 2],
    only: Option<u32>,
    rec: Option<&mut RecordSet>,
    mut live_rec: Option<&mut RecordSet>,
) {
    let t = &c.tracks[i];
    let Some(p) = trt_ptr(c, t) else { return };
    let (len, pos) = (c.len, c.pos);
    if t.kind == TrackKind::Audio && c.recording && t.armed {
        if let (Some((a, b)), Some(rec)) = (t.input, rec) {
            let (ia, ib) = (
                c.ins.get(a).copied().unwrap_or(&[]),
                c.ins.get(b).copied().unwrap_or(&[]),
            );
            for (id, tap) in rec.inputs.iter_mut() {
                if *id == t.id {
                    if t.mono {
                        tap.push(&ia[..len.min(ia.len())], &ia[..len.min(ia.len())]);
                    } else {
                        let m = len.min(ia.len()).min(ib.len());
                        tap.push(&ia[..m], &ib[..m]);
                    }
                }
            }
        }
    }
    // 1.5.1 di: KEEP DI, a Live recording's dry input of a track through
    // an amp, pushed on the same blocks as its output below.
    if t.kind == TrackKind::Audio {
        if let (Some((a, b)), Some(lr)) = (t.input, live_rec.as_deref_mut()) {
            let (ia, ib) = (
                c.ins.get(a).copied().unwrap_or(&[]),
                c.ins.get(b).copied().unwrap_or(&[]),
            );
            for (id, tap) in lr.inputs.iter_mut() {
                if *id == t.id {
                    let m = if t.mono {
                        len.min(ia.len())
                    } else {
                        len.min(ia.len()).min(ib.len())
                    };
                    if m == len {
                        if t.mono {
                            tap.push(&ia[..m], &ia[..m]);
                        } else {
                            tap.push(&ia[..m], &ib[..m]);
                        }
                    } else {
                        tap.push_silence(len);
                    }
                }
            }
        }
    }
    let auto = c.rolling;
    let gain = |k: usize, g: f32| {
        let g = morph_send(t, k, c.mcur).unwrap_or(g);
        if auto {
            lane_at(t, PTarget::Send(k), pos, g)
        } else {
            g
        }
    };
    // 1.6.1 mod: a modulated send's gain per point (None: not moved).
    let rows = c.mrows;
    let n = rows.n;
    let smod = |k: usize, out: &mut [f32; super::modrt::MAXP]| {
        if t.mods.is_empty() || !rows.sum(&t.mods, PTarget::Send(k), crate::modulate::DB_RANGE, out)
        {
            return false;
        }
        for g in out.iter_mut().take(n) {
            *g = db_to_gain(*g);
        }
        true
    };
    let mut spts = [1.0f32; super::modrt::MAXP];
    if t.audible {
        for (k, &(b, g, pre)) in t.sends.iter().enumerate() {
            if pre {
                let g = gain(k, g);
                let (bl, br) = bus_of(c, b);
                if smod(k, &mut spts) {
                    for i in 0..len {
                        let g = g * rows.line(&spts, i);
                        bl[i] += (&(*p).pl)[i] * g;
                        br[i] += (&(*p).pr)[i] * g;
                    }
                    continue;
                }
                for i in 0..len {
                    bl[i] += (&(*p).pl)[i] * g;
                    br[i] += (&(*p).pr)[i] * g;
                }
            }
        }
    }
    // 1.6.1 outs: the cue mixes, from the signal before the fader.
    if t.cue_any && !c.cue_mix.is_null() {
        let cm = &mut *c.cue_mix;
        for (q, &(a, b)) in t.cue.iter().enumerate() {
            let (sa, sb) = if (*p).cue_g[q].0 < 0.0 {
                (a, b)
            } else {
                (*p).cue_g[q]
            };
            // Out of this cue and already faded out: nothing to add.
            if a == 0.0 && b == 0.0 && sa == 0.0 && sb == 0.0 {
                (*p).cue_g[q] = (0.0, 0.0);
                continue;
            }
            let inv = 1.0 / len as f32;
            let [ol, or] = &mut cm[q];
            for i in 0..len {
                let f = (i + 1) as f32 * inv;
                let (ga, gb) = (sa + (a - sa) * f, sb + (b - sb) * f);
                let (x, y) = if t.mono {
                    ((&(*p).pl)[i], (&(*p).pl)[i])
                } else {
                    ((&(*p).pl)[i], (&(*p).pr)[i])
                };
                ol[i] += x * ga;
                or[i] += y * gb;
            }
            (*p).cue_g[q] = (a, b);
        }
    } else if t.cue_any {
        // No cue plays: the next one fades in from silence.
        (*p).cue_g = [(0.0, 0.0); crate::cues::MAX_CUES];
    }
    let (l, r) = (&(&(*p).l)[..len], &(&(*p).r)[..len]);
    for (k, &(b, g, pre)) in t.sends.iter().enumerate() {
        if !pre {
            let g = gain(k, g);
            let (bl, br) = bus_of(c, b);
            if smod(k, &mut spts) {
                for i in 0..len {
                    let g = g * rows.line(&spts, i);
                    bl[i] += l[i] * g;
                    br[i] += r[i] * g;
                }
                continue;
            }
            for i in 0..len {
                bl[i] += l[i] * g;
                br[i] += r[i] * g;
            }
        }
    }
    // A stem render (`Program::only`): only that track reaches the
    // master, always directly; the others feed busses only.
    let (dl, dr, to_main) = match t.out {
        Some(b) if Some(b) != t.bus && only != Some(t.id) => {
            let (a, c) = bus_of(c, b);
            (&mut a[..len], &mut c[..len], true)
        }
        _ => {
            let [a, c] = &mut *master;
            (&mut a[..len], &mut c[..len], only.is_none_or(|o| o == t.id))
        }
    };
    if to_main {
        for i in 0..len {
            dl[i] += l[i];
            dr[i] += r[i];
        }
    }
    if let Some(lr) = live_rec {
        for (id, tap) in lr.outputs.iter_mut() {
            if *id == t.id {
                tap.push(l, r);
            }
        }
    }
}

// 1.18 antic
/// One ring chunk's tracks for the pool (`ahead_render`): task `k` is the
/// chunk's `k`-th track; a kit output waits for its instrument track.
struct AheadJob<'a> {
    c: &'a Ctx<'a>,
    tasks: &'a [usize],
    done: &'a [AtomicBool],
    s: &'a super::ahead::Shared,
    at: usize,
}

impl super::pool::Job for AheadJob<'_> {
    fn tasks(&self) -> usize {
        self.tasks.len()
    }
    fn ready(&self, k: usize) -> bool {
        let i = self.tasks[k];
        let root = self.c.tracks[i].ahead_root;
        root == i
            || match self.tasks.iter().position(|&j| j == root) {
                Some(j) => self.done[j].load(Ordering::Acquire),
                None => true,
            }
    }
    fn run(&self, k: usize) {
        // SAFETY: each task once per chunk, its track the producer's.
        unsafe { ahead_task(self.c, self.s, self.tasks[k], self.at) };
        self.done[k].store(true, Ordering::Release);
    }
}

/// Render track `i` of a chunk into its ring at `at`.
///
/// # Safety
/// The lock is held and the track is the producer's.
unsafe fn ahead_task(c: &Ctx, s: &super::ahead::Shared, i: usize, at: usize) {
    let t0 = mono_ns();
    let t = &c.tracks[i];
    let Some(p) = trt_ptr(c, t) else { return };
    let b = s.buf(t.rt);
    if b.is_null() {
        return;
    }
    let len = c.len;
    let l = std::slice::from_raw_parts_mut(b.add(at), len);
    let r = std::slice::from_raw_parts_mut(b.add(s.frames + at), len);
    if !pre_fader(c, t, p, l, r) {
        l.fill(0.0);
        r.fill(0.0);
    }
    let dt = mono_ns().saturating_sub(t0);
    c.work_ns.fetch_add(dt, Ordering::Relaxed);
    if let Some(a) = c.status.track_ns.get(t.meter) {
        a.fetch_add(dt, Ordering::Relaxed);
    }
}

/// The parameter generations of track `t`'s plugins (an edit changes them).
///
/// # Safety
/// The slots are the producer's.
unsafe fn ahead_gens(c: &Ctx, t: &PTrack) -> u64 {
    let mut g = 0u64;
    for &i in t.gens.iter().chain(t.instrument.iter()).chain(t.fx.iter()) {
        if i < c.nslots {
            if let Some(x) = (*c.slots.add(i)).as_deref() {
                g = g.wrapping_add(x.shared().generation()).wrapping_mul(31);
            }
        }
    }
    g
}

/// Render the producer's next chunk: one slice of every track it owns
/// that is still wanted ahead, at its position, the length the audio
/// thread's slices have (the device block, cut at the loop end). A track
/// it owns that is no longer wanted (or gone) it lets go: the chunk is
/// published without it (the audio thread runs it live from there).
/// Whether a chunk was made (false: no room).
///
/// # Safety
/// The caller holds the lock; `p.prog` is the audio thread's program.
pub(super) unsafe fn ahead_render(
    s: &super::ahead::Shared,
    p: &mut super::ahead::Producer,
    pool: Option<&super::pool::Pool>,
) -> bool {
    use super::ahead::{Msg, WORDS};
    let prog = &*p.prog;
    while let Some(m) = p.msgs.pop() {
        match m {
            Msg::Touch(sl, pa, on) => {
                if on {
                    if !p.touched.contains(&(sl, pa)) && p.touched.len() < p.touched.capacity() {
                        p.touched.push((sl, pa));
                    }
                } else {
                    p.touched.retain(|x| *x != (sl, pa));
                }
            }
            Msg::Note(id, n) => {
                if p.notes.len() < p.notes.capacity() {
                    p.notes.push((id, n));
                }
            }
            Msg::Panic => p.panic = true,
        }
    }
    let pos = p.pos;
    let mut len = s.blk.load(Ordering::Relaxed).clamp(1, BLOCK) as i64;
    if let Some((_, e)) = prog.looping {
        if pos < e && pos + len > e {
            len = e - pos;
        }
    }
    let len = len.max(1) as usize;
    let Some((at, skip)) = super::ahead::place(s, p.w, len) else {
        return false;
    };
    // The chunk's tracks (in program order: a kit output after its
    // instrument track).
    p.tasks.clear();
    let mut set = [0u64; WORDS];
    for (i, t) in prog.tracks.iter().enumerate() {
        let r = t.rt;
        if !p.owns(r) {
            continue;
        }
        let ok = t.ahead_ok
            && s.wants(r)
            && r < p.ntrts
            && (*p.trts.add(r)).is_some()
            && super::ahead::buf_for(s, r, p.may_alloc).is_some();
        // A kit output goes only with its instrument track.
        let ok = ok
            && (t.ahead_root == i
                || set[prog.tracks[t.ahead_root].rt / 64] >> (prog.tracks[t.ahead_root].rt % 64)
                    & 1
                    == 1);
        if ok {
            p.tasks.push(i);
            set[r / 64] |= 1 << (r % 64);
        }
    }
    for w in 0..WORDS {
        let gone = p.owned[w] & !set[w];
        for b in 0..64 {
            if gone >> b & 1 == 1 {
                p.own(w * 64 + b, false);
            }
        }
    }
    let heat = prog.heat;
    let beat = prog.tempo.sample_to_beat(pos.max(0) as f64);
    let (num, den) = prog.tempo.meter_at(beat);
    let (bar, _, _) = prog.tempo.bar_of(beat);
    let transport = Transport {
        offline: false,
        playing: true,
        tempo: prog.tempo.bpm_at(beat),
        beats: Some(beat),
        tsig: Some((num, den)),
        bar_start: Some(prog.tempo.bar_start(bar)),
    };
    let ctx = Ctx {
        pv_track: u32::MAX,
        pv_l: &[],
        pv_r: &[],
        tracks: prog.tracks.as_slice(),
        trts: p.trts,
        ntrts: p.ntrts,
        slots: p.slots,
        nslots: p.nslots,
        bus_bufs: std::ptr::null_mut(),
        nbus: 0,
        ins: &[],
        live: &[],
        live_to: &p.notes,
        touched: &p.touched,
        status: &s.status,
        input_track: u32::MAX,
        slice: p.slice,
        pos,
        pass: p.pass,
        len,
        rolling: true,
        recording: false,
        punch: None,
        panic: p.panic,
        input_by_arm: prog.armed_instruments > 0,
        xf: None,
        heat: &heat,
        desk: prog.desk,
        heat_on: heat.on(),
        compare: false,
        transport,
        mcur: &[],
        mdirty: false,
        cue_mix: std::ptr::null_mut(),
        mrows: &p.mrows,
        mixed: AtomicUsize::new(0),
        work_ns: AtomicU64::new(0),
        ahead: std::ptr::null(),
        amode: std::ptr::null(),
        aoff: 0,
        fx_time: s.status.fx_time.load(Ordering::Relaxed),
    };
    // An edit of a plugin parameter since the last chunk: the ring runs
    // shallow for a while, so the next edits are heard soon.
    let mut edited = false;
    for &i in &p.tasks {
        let t = &prog.tracks[i];
        let g = ahead_gens(&ctx, t);
        if p.gens[t.rt] != 0 && p.gens[t.rt] != g {
            edited = true;
        }
    }
    let n = p.tasks.len();
    match pool.filter(|_| n > 1) {
        Some(pl) => {
            let done: [AtomicBool; MAX_TRACKS] = std::array::from_fn(|_| AtomicBool::new(false));
            let job = AheadJob {
                c: &ctx,
                tasks: &p.tasks,
                done: &done[..n],
                s,
                at,
            };
            pl.run(&job, |lane| {
                for k in 0..n {
                    lane.finish(k, true);
                }
            });
        }
        None => {
            for &i in &p.tasks {
                ahead_task(&ctx, s, i, at);
            }
        }
    }
    let work = ctx.work_ns.load(Ordering::Relaxed);
    for &i in &p.tasks {
        let t = &prog.tracks[i];
        p.gens[t.rt] = ahead_gens(&ctx, t);
    }
    if edited {
        p.edit_until = mono_ns() + super::ahead::EDIT_HOLD_NS;
        s.status.ahead_edits.fetch_add(1, Ordering::Relaxed);
    }
    p.notes.clear();
    p.panic = false;
    super::ahead::publish(
        s,
        super::ahead::Desc {
            pos,
            len: len as u32,
            pass: p.pass,
            at: at as u32,
            cost: (skip + len) as u32,
            set,
            serial: p.serial,
        },
        skip,
    );
    p.w = at + len;
    p.slice = p.slice.wrapping_add(1);
    let mut next = pos + len as i64;
    if let Some((ls, e)) = prog.looping {
        if pos < e && next >= e {
            next = ls;
            p.pass = p.pass.wrapping_add(1);
            for w in 0..WORDS {
                for b in 0..64 {
                    if p.owned[w] >> b & 1 == 1 && w * 64 + b < p.ntrts {
                        if let Some(t) = (*p.trts.add(w * 64 + b)).as_deref_mut() {
                            t.flush = true;
                            t.chase = true;
                        }
                    }
                }
            }
        }
    }
    p.pos = next;
    s.status.ahead_chunks.fetch_add(1, Ordering::Relaxed);
    s.status.ahead_work_ns.fetch_add(work, Ordering::Relaxed);
    true
}
