//! Keeping the loop in the project: a thread of its own copies the loop
//! out of the engine (a stretch per block, never all at once), writes it
//! as text into the plugin's state (16-bit, deflated, `audiotext`) and
//! brings a loop from a loaded state back into the engine. Nothing here
//! runs on the audio thread except the hand-overs through `Link`, which
//! the engine only ever `try_lock`s.
//!
//! What is kept: the loop as it is now (`loop`) and, when Print or
//! Overdub changed it, the original capture too (`origin`, so Reset still
//! works after a reload). A loop is at most 32 s; as text a full-length
//! stereo loop is about 4 to 8 MB per copy. Loops that change all the
//! time (Print, Overdub) are copied at most every `KEEP_EVERY_S`.
use crate::engine::{Phase, Tape};
use niruaudio::audiotext::{decode, encode, LoopAudio, KEEP_MAX_CHARS};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Columns of the loop pictures.
pub const WAVE: usize = 256;

/// The state's text slots.
pub const STR_LOOP: usize = 0;
pub const STR_ORIGIN: usize = 1;
pub const STRINGS: &[&str] = &["loop", "origin"];

/// Seconds between copies of a loop that keeps changing.
pub const KEEP_EVERY_S: f32 = 20.0;

/// A loop handed to the engine (from a loaded state), or back to the
/// keeper with the engine's old buffers in it.
pub struct Restore {
    pub tape: Option<Box<Tape>>,
    pub len: usize,
    pub rms: f32,
    pub peaks: [f32; WAVE],
    pub printed: bool,
}

/// A copy of the loop on its way out of the engine.
pub struct Snap {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// The original capture instead of the working loop.
    pub original: bool,
    pub pos: usize,
    pub len: usize,
    pub gen: u32,
    pub ok: bool,
    pub printed: bool,
    pub rms: f32,
}

/// Between the engine and the keeper.
#[derive(Default)]
pub struct Link {
    pub quit: AtomicBool,
    pub restore: Mutex<Option<Box<Restore>>>,
    pub trash: Mutex<Option<Box<Restore>>>,
    pub snap: Mutex<Option<Box<Snap>>>,
    pub snap_done: Mutex<Option<Box<Snap>>>,
    /// Bumped whenever the loop's audio changed.
    pub loop_gen: AtomicU32,
    pub phase: AtomicU32,
    /// The strings generation whose kept loop is handed over (an offline
    /// render waits for it, 1.6.3).
    pub settled: niruaudio::settle::Settled,
    /// A keeper serves this link (`spawn`): only then does an offline
    /// render wait for it.
    pub served: AtomicBool,
}

/// Peaks per column and the level of a loop.
pub fn measure(l: &[f32], r: &[f32]) -> ([f32; WAVE], f32) {
    let n = l.len().min(r.len());
    let mut peaks = [0.0f32; WAVE];
    let mut sq = 0.0f64;
    for i in 0..n {
        let (a, b) = (l[i], r[i]);
        let col = i * WAVE / n.max(1);
        peaks[col] = peaks[col].max(a.abs().max(b.abs()));
        sq += 0.5 * (a as f64 * a as f64 + b as f64 * b as f64);
    }
    (peaks, (sq / n.max(1) as f64).sqrt() as f32)
}

/// Linear resampling of a loop kept at another rate.
fn resample(x: &[f32], from: f32, to: f32) -> Vec<f32> {
    if x.is_empty() || (from - to).abs() < 0.5 {
        return x.to_vec();
    }
    let n = ((x.len() as f64) * to as f64 / from as f64)
        .round()
        .max(1.0) as usize;
    let step = from as f64 / to as f64;
    (0..n)
        .map(|i| {
            let p = i as f64 * step;
            let k = p.floor() as usize;
            let f = (p - k as f64) as f32;
            let a = x[k.min(x.len() - 1)];
            let b = x[(k + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// A loop from the state's text, ready for the engine at `sr`.
pub fn restore_from(loop_text: &str, origin_text: &str, sr: f32) -> Option<Box<Restore>> {
    if loop_text.trim().is_empty() {
        return Some(Box::new(Restore {
            tape: None,
            len: 0,
            rms: 0.0,
            peaks: [0.0; WAVE],
            printed: false,
        }));
    }
    let a = decode(loop_text)?;
    let mut t = Tape::new(sr);
    let cap = Tape::frames_for(sr) - (crate::engine::SEAM_S * sr) as usize - 16;
    let l = resample(&a.l, a.rate, sr);
    let r = resample(&a.r, a.rate, sr);
    let n = l.len().min(r.len()).min(cap);
    t.l[..n].copy_from_slice(&l[..n]);
    t.r[..n].copy_from_slice(&r[..n]);
    let mut printed = false;
    match decode(origin_text) {
        Some(o) => {
            let ol = resample(&o.l, o.rate, sr);
            let or = resample(&o.r, o.rate, sr);
            let m = ol.len().min(or.len()).min(n);
            t.ol[..m].copy_from_slice(&ol[..m]);
            t.or[..m].copy_from_slice(&or[..m]);
            printed = true;
        }
        None => {
            t.ol[..n].copy_from_slice(&l[..n]);
            t.or[..n].copy_from_slice(&r[..n]);
        }
    }
    let (peaks, rms) = measure(&t.ol[..n], &t.or[..n]);
    Some(Box::new(Restore {
        tape: Some(t),
        len: n,
        rms,
        peaks,
        printed,
    }))
}

/// The keeper's own state.
struct Keeper {
    shared: Arc<Shared>,
    link: Arc<Link>,
    /// The texts this keeper last wrote or restored.
    mine: [String; 2],
    seen_strings: u64,
    /// The loop generation last kept, and when.
    kept_gen: Option<u32>,
    kept_at: Option<std::time::Instant>,
    asked: bool,
    /// The working loop's text, waiting for the original's copy.
    pending_loop: Option<(String, u32)>,
}

impl Keeper {
    fn keep_on(&self) -> bool {
        self.shared.get(crate::params::KEEP) >= 0.5
    }

    fn set(&mut self, slot: usize, text: String) {
        if self.mine[slot] != text {
            self.shared.set_string(slot, &text);
            self.mine[slot] = text;
            self.seen_strings = self.shared.strings_gen.load(Ordering::Acquire);
        }
    }

    fn poll(&mut self) {
        let sr = self.shared.sample_rate.get();
        if sr < 8000.0 {
            return;
        }
        // Old buffers back from the engine: freed here.
        if let Ok(mut t) = self.link.trash.try_lock() {
            t.take();
        }
        // A loop from a state the host loaded.
        let g = self.shared.strings_gen.load(Ordering::Acquire);
        if g != self.seen_strings {
            self.seen_strings = g;
            let lt = self.shared.string(STR_LOOP);
            let ot = self.shared.string(STR_ORIGIN);
            if lt != self.mine[STR_LOOP] || ot != self.mine[STR_ORIGIN] {
                self.mine = [lt.clone(), ot.clone()];
                if let Some(rs) = restore_from(&lt, &ot, sr) {
                    if let Ok(mut slot) = self.link.restore.lock() {
                        *slot = Some(rs);
                    }
                    // What the engine then holds is what the state has.
                    self.kept_gen = None;
                    self.kept_at = Some(std::time::Instant::now());
                    self.pending_loop = None;
                    self.asked = false;
                }
            }
        }
        // Copies back from the engine.
        let done = self.link.snap_done.lock().ok().and_then(|mut d| d.take());
        if let Some(s) = done {
            self.asked = false;
            if !s.ok {
                self.pending_loop = None;
            } else if !s.original {
                let text = self.text_of(&s);
                if s.printed {
                    // The original goes with it: ask for that next.
                    self.pending_loop = Some((text, s.gen));
                    self.ask(true);
                } else {
                    self.set(STR_LOOP, text);
                    self.set(STR_ORIGIN, String::new());
                    self.kept_gen = Some(s.gen);
                }
            } else if let Some((text, gen)) = self.pending_loop.take() {
                let orig = self.text_of(&s);
                self.set(STR_LOOP, text);
                self.set(STR_ORIGIN, orig);
                self.kept_gen = Some(gen);
            }
        }
        if !self.keep_on() {
            self.set(STR_LOOP, String::new());
            self.set(STR_ORIGIN, String::new());
            self.kept_gen = None;
            return;
        }
        let phase = self.link.phase.load(Ordering::Acquire);
        if phase == Phase::Empty as u32 {
            if !self.mine[STR_LOOP].is_empty()
                && self
                    .link
                    .restore
                    .lock()
                    .map(|s| s.is_none())
                    .unwrap_or(false)
            {
                self.set(STR_LOOP, String::new());
                self.set(STR_ORIGIN, String::new());
            }
            self.kept_gen = None;
            return;
        }
        if phase != Phase::Playing as u32 || self.asked || self.pending_loop.is_some() {
            return;
        }
        let gen = self.link.loop_gen.load(Ordering::Acquire);
        if self.kept_gen == Some(gen) {
            return;
        }
        let due = match (self.kept_gen, self.kept_at) {
            (None, _) | (_, None) => true,
            (Some(_), Some(t)) => t.elapsed().as_secs_f32() >= KEEP_EVERY_S,
        };
        if due {
            self.ask(false);
        }
    }

    fn ask(&mut self, original: bool) {
        let sr = self.shared.sample_rate.get();
        let n = Tape::frames_for(sr);
        let s = Box::new(Snap {
            l: vec![0.0; n],
            r: vec![0.0; n],
            original,
            pos: 0,
            len: 0,
            gen: 0,
            ok: false,
            printed: false,
            rms: 0.0,
        });
        if let Ok(mut slot) = self.link.snap.lock() {
            if slot.is_none() {
                *slot = Some(s);
                self.asked = true;
                self.kept_at = Some(std::time::Instant::now());
            }
        }
    }

    fn text_of(&self, s: &Snap) -> String {
        let a = LoopAudio {
            l: s.l[..s.len].to_vec(),
            r: s.r[..s.len].to_vec(),
            rate: self.shared.sample_rate.get(),
        };
        let t = encode(&a);
        if t.len() > KEEP_MAX_CHARS {
            self.shared
                .set_status("THE LOOP IS TOO LONG TO KEEP IN THE PROJECT");
            String::new()
        } else {
            t
        }
    }
}

/// Start the keeper of one instance; it ends when `link.quit` is set.
pub fn spawn(shared: Arc<Shared>, link: Arc<Link>) {
    link.served.store(true, Ordering::Release);
    let mut k = Keeper {
        mine: [shared.string(STR_LOOP), shared.string(STR_ORIGIN)],
        seen_strings: 0,
        shared,
        link,
        kept_gen: None,
        kept_at: None,
        asked: false,
        pending_loop: None,
    };
    let served = k.link.clone();
    let made = std::thread::Builder::new()
        .name("nirudecay-keep".into())
        .spawn(move || {
            // A state loaded before the engine existed: bring it in.
            k.mine = [String::new(), String::new()];
            while !k.link.quit.load(Ordering::Acquire) {
                k.poll();
                // Everything for the strings it has seen is handed over.
                k.link.settled.mark(k.seen_strings);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
    if made.is_err() {
        served.served.store(false, Ordering::Release);
    }
}
