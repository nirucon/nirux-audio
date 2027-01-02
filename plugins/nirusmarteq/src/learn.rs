//! LEARN: the audio thread copies the input into a lock-free ring (one
//! atomic store per sample, only while listening, nothing allocated); the
//! instance's learn thread reads it, averages the spectrum, and after
//! `TARGET_S` seconds of signal (or STOP, after `MIN_S`) writes the
//! proposal into the band parameters and the reasons into the text
//! slots. The learned spectrum stays in the data words, saved with the
//! project: the curve view shows it, the level match weighs with it, and
//! a new ROLE or STYLE proposes again from it at once (until the bands
//! are edited by hand or kept).
//!
//! The learn thread sleeps (parked) unless it listens; the editor wakes
//! it (`wake`) when LEARN is pressed or a role is picked.
use crate::analysis::{Analyzer, NB};
use crate::params::*;
use crate::propose::{propose, Proposal};
use crate::styles;
use niruaudio::shared::{AtomicF32, Gesture, Shared};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Seconds of signal LEARN listens to.
pub const TARGET_S: f32 = 15.0;
/// STOP before this proposes nothing.
pub const MIN_S: f32 = 3.0;

/// The editor's view of the learn thread (`Shared::scope`).
pub mod scope {
    /// A command from the editor (`CMD_*`), taken by the learn thread.
    pub const CMD: usize = 0;
    /// 1 while listening (the audio thread copies the input).
    pub const LISTEN: usize = 1;
    /// Seconds of signal so far, and heard in all.
    pub const SECS: usize = 2;
    pub const HEARD: usize = 3;
    /// The last note (`NOTE_*`).
    pub const NOTE: usize = 4;
    /// The level match now (dB), from the audio thread.
    pub const MATCH_DB: usize = 5;
    /// The spectrum so far while listening: every 4th analysis band.
    pub const LIVE: usize = 8;
    pub const LIVE_N: usize = crate::analysis::NB.div_ceil(4);
    pub const LEN: usize = LIVE + LIVE_N;
}

pub const CMD_NONE: f32 = 0.0;
pub const CMD_START: f32 = 1.0;
pub const CMD_FINISH: f32 = 2.0;
pub const CMD_CANCEL: f32 = 3.0;

pub const NOTE_NONE: f32 = 0.0;
pub const NOTE_SHORT: f32 = 1.0;
pub const NOTE_DONE: f32 = 2.0;
pub const NOTE_NOTHING: f32 = 3.0;

fn sget(s: &Shared, i: usize) -> f32 {
    s.scope.get(i).map(AtomicF32::get).unwrap_or(0.0)
}

fn sset(s: &Shared, i: usize, v: f32) {
    if let Some(a) = s.scope.get(i) {
        a.set(v);
    }
}

pub fn listening(s: &Shared) -> bool {
    sget(s, scope::LISTEN) >= 0.5
}

/// Ask the learn thread to do something and wake it.
pub fn command(s: &Shared, cmd: f32) {
    sset(s, scope::CMD, cmd);
    wake(s);
}

// ------------------------------------------------------------ data words

/// What the data words hold (saved with the project).
pub mod data {
    pub const MAGIC: usize = 0;
    pub const STATE: usize = 1;
    pub const ROLE: usize = 2;
    pub const STYLE: usize = 3;
    pub const SECS: usize = 4;
    /// Reserved for step 2 (linked groups): the group this channel
    /// belongs to, 0 for none. Written as 0 and kept; nothing reads it.
    pub const GROUP: usize = 5;
    /// The hash of the band values the last proposal wrote.
    pub const HASH: usize = 6;
    /// The own style's name hash at the proposal (OWN only).
    pub const OWN: usize = 7;
    pub const SPECTRUM: usize = 8;
    pub const WORDS: usize = SPECTRUM + crate::analysis::NB;
}

pub const MAGIC: u32 = 0x5145_4d53; // "SMEQ"

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing learned.
    Empty,
    /// A proposal is on the bands (AMOUNT, role and style move it).
    Proposed,
    /// KEEP: a plain static EQ.
    Kept,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    pub state: State,
    pub role: usize,
    pub style: usize,
    pub secs: f32,
    pub group: u32,
    pub hash: u32,
    pub own: u32,
    pub spectrum: [f32; NB],
}

pub fn read(s: &Shared) -> Option<Learned> {
    if s.data_get(data::MAGIC) != MAGIC {
        return None;
    }
    let state = match s.data_get(data::STATE) {
        1 => State::Proposed,
        2 => State::Kept,
        _ => State::Empty,
    };
    let mut spectrum = [crate::analysis::FLOOR; NB];
    for (k, v) in spectrum.iter_mut().enumerate() {
        *v = f32::from_bits(s.data_get(data::SPECTRUM + k));
    }
    Some(Learned {
        state,
        role: s.data_get(data::ROLE) as usize,
        style: s.data_get(data::STYLE) as usize,
        secs: f32::from_bits(s.data_get(data::SECS)),
        group: s.data_get(data::GROUP),
        hash: s.data_get(data::HASH),
        own: s.data_get(data::OWN),
        spectrum,
    })
}

/// The learned spectrum, when there is one (the audio thread reads it
/// for the level match: atomics only, no allocation).
pub fn spectrum_into(s: &Shared, out: &mut [f32; NB]) -> bool {
    if s.data_get(data::MAGIC) != MAGIC || s.data_get(data::STATE) == 0 {
        return false;
    }
    for (k, v) in out.iter_mut().enumerate() {
        *v = f32::from_bits(s.data_get(data::SPECTRUM + k));
    }
    true
}

/// Store what was learned as one undo step.
pub fn write(s: &Shared, l: &Learned) {
    let words = [
        (data::MAGIC, MAGIC),
        (
            data::STATE,
            match l.state {
                State::Empty => 0,
                State::Proposed => 1,
                State::Kept => 2,
            },
        ),
        (data::ROLE, l.role as u32),
        (data::STYLE, l.style as u32),
        (data::SECS, l.secs.to_bits()),
        (data::GROUP, l.group),
        (data::HASH, l.hash),
        (data::OWN, l.own),
    ];
    s.data_gesture(true);
    for (i, v) in words {
        s.data_edit(i, v);
    }
    for (k, v) in l.spectrum.iter().enumerate() {
        s.data_edit(data::SPECTRUM + k, v.to_bits());
    }
    s.data_gesture(false);
}

/// Set only the state word (KEEP).
pub fn set_state(s: &Shared, st: State) {
    if s.data_get(data::MAGIC) == MAGIC {
        s.data_edit(
            data::STATE,
            match st {
                State::Empty => 0,
                State::Proposed => 1,
                State::Kept => 2,
            },
        );
    }
}

/// A hash of the band values (to see whether they were edited).
pub fn bands_hash(values: &[f32]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for v in &values[BAND0..BAND0 + BANDS * BAND_PARAMS] {
        for b in v.to_bits().to_le_bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
    }
    h
}

pub fn name_hash(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.trim().to_ascii_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// The proposal for `spectrum` with the plugin's current role and style.
pub fn proposal_for(s: &Shared, spectrum: &[f32; NB]) -> Proposal {
    let role = (s.get(ROLE).round().max(0.0) as usize).min(crate::targets::ROLES.len() - 1);
    let style = s.get(STYLE).round().max(0.0) as usize;
    let own = s.string(S_OWN_STYLE);
    let t = styles::target(role, style, &own).0;
    propose(spectrum, &t, s.sample_rate.get().max(8000.0))
}

/// Put a proposal on the bands (host edits, one per parameter), with
/// AMOUNT at 100 % and A off; returns the bands' hash.
pub fn apply(s: &Shared, p: &Proposal) -> u32 {
    let mut v = s.snapshot();
    p.to_values(&mut v);
    v[AMOUNT] = 100.0;
    v[BYPASS] = 0.0;
    for i in [AMOUNT, BYPASS]
        .into_iter()
        .chain(BAND0..BAND0 + BANDS * BAND_PARAMS)
    {
        if s.get(i) != v[i] {
            s.edit(i, v[i], Gesture::Single);
        }
    }
    let reasons: Vec<(usize, String)> = (0..BANDS)
        .map(|b| {
            (
                S_REASON0 + b,
                p.bands.get(b).map(|x| x.reason.clone()).unwrap_or_default(),
            )
        })
        .collect();
    let refs: Vec<(usize, &str)> = reasons.iter().map(|(i, t)| (*i, t.as_str())).collect();
    s.set_strings(&refs);
    bands_hash(&s.snapshot())
}

/// Learn from a spectrum: propose, apply, store.
pub fn learned(s: &Shared, spectrum: [f32; NB], secs: f32) {
    let p = proposal_for(s, &spectrum);
    let hash = apply(s, &p);
    write(
        s,
        &Learned {
            state: State::Proposed,
            role: s.get(ROLE).round().max(0.0) as usize,
            style: s.get(STYLE).round().max(0.0) as usize,
            secs,
            group: 0,
            hash,
            own: name_hash(&s.string(S_OWN_STYLE)),
            spectrum,
        },
    );
}

/// KEEP: AMOUNT goes into the bands, the EQ is a plain static one.
pub fn keep(s: &Shared) {
    let amount = (s.get(AMOUNT) * 0.01).clamp(0.0, 1.0);
    let v = s.snapshot();
    for b in 0..BANDS {
        if let Some(e) = crate::eq::effective(&v, b, amount) {
            s.edit(
                band(b, B_FREQ),
                e.freq.clamp(20.0, 20000.0),
                Gesture::Single,
            );
            s.edit(band(b, B_GAIN), e.gain, Gesture::Single);
        }
    }
    s.edit(AMOUNT, 100.0, Gesture::Single);
    s.edit(BYPASS, 0.0, Gesture::Single);
    set_state(s, State::Kept);
}

/// When the role or style changed since the proposal and the bands are
/// still the proposal's: propose again from the stored spectrum.
pub fn repropose_if_needed(s: &Shared) -> bool {
    let Some(l) = read(s) else {
        return false;
    };
    if l.state != State::Proposed {
        return false;
    }
    let role = s.get(ROLE).round().max(0.0) as usize;
    let style = s.get(STYLE).round().max(0.0) as usize;
    let own = name_hash(&s.string(S_OWN_STYLE));
    let same_own = style != crate::targets::STYLE_OWN || own == l.own;
    if role == l.role && style == l.style && same_own {
        return false;
    }
    if bands_hash(&s.snapshot()) != l.hash {
        return false;
    }
    let p = proposal_for(s, &l.spectrum);
    let hash = apply(s, &p);
    write(
        s,
        &Learned {
            role,
            style,
            hash,
            own,
            ..l
        },
    );
    true
}

// ------------------------------------------------------------------ ring

/// Mono samples from the audio thread to the learn thread.
pub struct Ring {
    buf: Box<[AtomicU32]>,
    mask: usize,
    write: AtomicU64,
}

impl Ring {
    pub fn new(len: usize) -> Ring {
        let len = len.next_power_of_two();
        Ring {
            buf: (0..len).map(|_| AtomicU32::new(0)).collect(),
            mask: len - 1,
            write: AtomicU64::new(0),
        }
    }

    pub fn len(&self) -> usize {
        self.mask + 1
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Audio thread: push (l + r) / 2. Lock-free, no allocation.
    #[inline]
    pub fn push(&self, l: &[f32], r: &[f32]) {
        let w = self.write.load(Ordering::Relaxed);
        let n = l.len().min(r.len());
        for i in 0..n {
            let v = 0.5 * (l[i] + r[i]);
            self.buf[(w as usize + i) & self.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        self.write.store(w + n as u64, Ordering::Release);
    }

    /// Reader: everything after `*pos` into `out`; a reader that fell
    /// more than the ring behind loses the oldest part. Returns the
    /// samples lost.
    pub fn read(&self, pos: &mut u64, out: &mut Vec<f32>) -> u64 {
        let w = self.write.load(Ordering::Acquire);
        let cap = self.len() as u64;
        let mut lost = 0;
        if w.saturating_sub(*pos) > cap {
            lost = w - cap - *pos;
            *pos = w - cap;
        }
        let start = out.len();
        for i in *pos..w {
            out.push(f32::from_bits(
                self.buf[i as usize & self.mask].load(Ordering::Relaxed),
            ));
        }
        // Whatever the writer overwrote while we read is not trusted.
        let w2 = self.write.load(Ordering::Acquire);
        if w2.saturating_sub(*pos) > cap {
            let bad = (w2 - cap - *pos).min(w - *pos) as usize;
            out.drain(start..start + bad);
            lost += bad as u64;
        }
        *pos = w;
        lost
    }

    pub fn position(&self) -> u64 {
        self.write.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------- thread

static WORKERS: Mutex<Vec<(usize, std::thread::Thread)>> = Mutex::new(Vec::new());

fn key(s: &Shared) -> usize {
    s as *const Shared as usize
}

/// How many learn threads `wake` reaches for this `Shared` (tests).
pub fn wakeable(s: &Shared) -> usize {
    let k = key(s);
    WORKERS
        .lock()
        .map(|w| w.iter().filter(|(kk, _)| *kk == k).count())
        .unwrap_or(0)
}

/// Wake the learn thread of the instance with this `Shared`.
pub fn wake(s: &Shared) {
    let k = key(s);
    if let Ok(w) = WORKERS.lock() {
        for (kk, t) in w.iter() {
            if *kk == k {
                t.unpark();
            }
        }
    }
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    key: usize,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let id = t.thread().id();
            t.thread().unpark();
            let _ = t.join();
            // Only this worker's entry: a host that makes the plugin again
            // over the same `Shared` (a wrapper's activate) has the new
            // worker under the same key, and it must stay wakeable.
            if let Ok(mut w) = WORKERS.lock() {
                w.retain(|(k, t)| !(*k == self.key && t.id() == id));
            }
        }
    }
}

/// Start the learn thread of an instance.
pub fn spawn(shared: Arc<Shared>, ring: Arc<Ring>) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let k = key(&shared);
    let st = stop.clone();
    let thread = std::thread::Builder::new()
        .name("nirusmarteq-learn".into())
        .spawn(move || run(&shared, &ring, &st))
        .ok();
    if let (Some(t), Ok(mut w)) = (&thread, WORKERS.lock()) {
        w.push((k, t.thread().clone()));
    }
    Worker {
        stop,
        thread,
        key: k,
    }
}

fn run(s: &Shared, ring: &Ring, stop: &AtomicBool) {
    let mut an: Option<Analyzer> = None;
    let mut pos = 0u64;
    let mut buf: Vec<f32> = Vec::with_capacity(ring.len());
    let mut on = false;
    while !stop.load(Ordering::Acquire) {
        let cmd = sget(s, scope::CMD);
        if cmd != CMD_NONE {
            sset(s, scope::CMD, CMD_NONE);
        }
        if cmd == CMD_START {
            let sr = s.sample_rate.get().max(8000.0);
            if an.as_ref().map(|a| a.sample_rate()) != Some(sr) {
                an = Some(Analyzer::new(sr));
            }
            if let Some(a) = an.as_mut() {
                a.reset();
            }
            pos = ring.position();
            on = true;
            sset(s, scope::SECS, 0.0);
            sset(s, scope::HEARD, 0.0);
            sset(s, scope::NOTE, NOTE_NONE);
            for i in 0..scope::LIVE_N {
                sset(s, scope::LIVE + i, crate::analysis::FLOOR);
            }
            sset(s, scope::LISTEN, 1.0);
        } else if cmd == CMD_CANCEL {
            on = false;
            sset(s, scope::LISTEN, 0.0);
        }
        if on {
            buf.clear();
            ring.read(&mut pos, &mut buf);
            if let Some(a) = an.as_mut() {
                a.push(&buf);
                sset(s, scope::SECS, a.seconds());
                sset(s, scope::HEARD, a.heard());
                let sp = a.spectrum();
                for i in 0..scope::LIVE_N {
                    sset(s, scope::LIVE + i, sp[(i * 4).min(NB - 1)]);
                }
                let secs = a.seconds();
                if secs >= TARGET_S || cmd == CMD_FINISH {
                    on = false;
                    sset(s, scope::LISTEN, 0.0);
                    if secs < MIN_S {
                        sset(
                            s,
                            scope::NOTE,
                            if secs <= 0.0 {
                                NOTE_NOTHING
                            } else {
                                NOTE_SHORT
                            },
                        );
                    } else {
                        learned(s, sp, secs);
                        sset(s, scope::NOTE, NOTE_DONE);
                    }
                }
            }
        } else {
            repropose_if_needed(s);
            // New own styles typed in SAVE STYLE are stored here, off the
            // editor.
            styles::take_save_request(s);
        }
        std::thread::park_timeout(if on {
            Duration::from_millis(40)
        } else {
            Duration::from_secs(1)
        });
    }
}
