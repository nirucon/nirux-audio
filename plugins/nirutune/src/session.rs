//! Edit mode behind the scenes: the worker thread that keeps a take
//! (from a capture or the project), analyses it, follows the note edits
//! and renders the corrected take for the audio thread; and a small
//! registry so the editor (which only gets `&Shared`) finds the session.
use crate::capture::{self, Anchor, Event, Ring, Take};
use crate::notes::{self, Analysis, Note};
use crate::params::*;
use crate::psola::{Ctl, Psola};
use crate::scales;
use niruaudio::shared::Shared;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// Text slots saved with the project.
pub const STRINGS: &[&str] = &["take", "notes"];
pub const S_TAKE: usize = 0;
pub const S_NOTES: usize = 1;

/// Capture states.
pub const CAP_IDLE: u32 = 0;
pub const CAP_ARMED: u32 = 1;
pub const CAP_REC: u32 = 2;
pub const CAP_SAVING: u32 = 3;

/// The longest take (seconds).
pub const MAX_TAKE_S: f32 = 600.0;

struct Swap<T> {
    new: Option<Option<Box<T>>>,
    old: Option<Box<T>>,
}

/// One-way delivery to the audio thread (from NIRUNAM, via NIRUBEAT's
/// samples.rs).
pub struct Mailbox<T> {
    slot: Mutex<Swap<T>>,
    pending: AtomicBool,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Mailbox {
            slot: Mutex::new(Swap {
                new: None,
                old: None,
            }),
            pending: AtomicBool::new(false),
        }
    }
}

impl<T> Mailbox<T> {
    /// Worker: deliver `v` (None: remove), replacing anything undelivered.
    pub fn post(&self, v: Option<Box<T>>) {
        let (stale, trash) = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            let stale = s.new.replace(v);
            (stale, s.old.take())
        };
        self.pending.store(true, Ordering::Release);
        drop(stale);
        drop(trash);
    }

    /// Worker: drop what the audio thread handed back.
    pub fn collect(&self) {
        let trash = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .old
            .take();
        drop(trash);
    }

    pub fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// `take` that waits (a second at most) while the worker holds the
    /// slot or has not collected the last one: offline renders only, so
    /// a delivery is taken in the block it is first seen.
    pub fn take_wait(&self, cur: &mut Option<Box<T>>) -> bool {
        let mut took = false;
        niruaudio::settle::wait_for(Duration::from_secs(1), || {
            if !self.pending() {
                return true;
            }
            took = self.take(cur);
            took
        });
        took
    }

    /// Audio thread: swap in a delivery, never blocking or freeing.
    pub fn take(&self, cur: &mut Option<Box<T>>) -> bool {
        if !self.pending() {
            return false;
        }
        let Ok(mut s) = self.slot.try_lock() else {
            return false;
        };
        if s.old.is_some() {
            return false;
        }
        match s.new.take() {
            Some(v) => {
                s.old = std::mem::replace(cur, v);
                self.pending.store(false, Ordering::Release);
                true
            }
            None => {
                self.pending.store(false, Ordering::Release);
                false
            }
        }
    }
}

/// The corrected take for playback, at the host rate, already aligned:
/// `data[i]` is what take sample `i` should sound like.
pub struct Render {
    pub data: Vec<f32>,
    pub anchors: Vec<Anchor>,
}

/// What the editor draws in Edit mode.
#[derive(Default)]
pub struct View {
    pub analysis: Option<Arc<Analysis>>,
    pub anchors: Vec<Anchor>,
    pub seconds: f32,
    pub notes: Vec<Note>,
    /// The note text as last written or read.
    pub text: String,
    pub busy: &'static str,
}

pub struct Session {
    pub ring: Ring,
    pub render: Mailbox<Render>,
    pub view: Mutex<View>,
    pub cap: AtomicU32,
    /// Bumped whenever the view changes (the editor redraws).
    pub gen: AtomicU64,
    pub quit: AtomicBool,
    pub sr: f32,
    pub latency: usize,
    pub range: usize,
    /// Renders done (for tests).
    pub renders: AtomicU64,
    /// The strings generation whose take and render are handed over (an
    /// offline render waits for it, 1.6.3).
    pub settled: niruaudio::settle::Settled,
}

impl Session {
    pub fn new(sr: f32, latency: usize, range: usize) -> Self {
        Session {
            ring: Ring::default(),
            render: Mailbox::default(),
            view: Mutex::new(View::default()),
            cap: AtomicU32::new(CAP_IDLE),
            gen: AtomicU64::new(0),
            quit: AtomicBool::new(false),
            sr,
            latency,
            range,
            renders: AtomicU64::new(0),
            settled: niruaudio::settle::Settled::new(),
        }
    }

    pub fn view(&self) -> std::sync::MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn bump(&self) {
        self.gen.fetch_add(1, Ordering::Release);
    }
}

type Registry = Mutex<Vec<(usize, Weak<Session>)>>;
static REGISTRY: Registry = Mutex::new(Vec::new());

fn key(shared: &Shared) -> usize {
    shared as *const Shared as usize
}

pub fn register(shared: &Shared, s: &Arc<Session>) {
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(_, w)| w.strong_count() > 0);
    let k = key(shared);
    r.retain(|(kk, _)| *kk != k);
    r.push((k, Arc::downgrade(s)));
}

/// The running session of the instance that owns `shared` (editor side).
pub fn find(shared: &Shared) -> Option<Arc<Session>> {
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let k = key(shared);
    r.iter()
        .find(|(kk, _)| *kk == k)
        .and_then(|(_, w)| w.upgrade())
}

/// The scale mask the editor and the worker snap to.
pub fn current_mask(shared: &Shared) -> u16 {
    let scale = shared.get(SCALE) as usize;
    let mut key = shared.get(KEY) as usize;
    if shared.get(AUTO_KEY) >= 0.5 {
        let conf = shared
            .scope
            .get(crate::SC_KEY_CONF)
            .map_or(0.0, |s| s.get());
        if conf > 0.25 {
            key = shared.scope[crate::SC_KEY_EST].get() as usize % 12;
        } else {
            // Still listening: every semitone, rather than a wrong key.
            return 0xfff;
        }
    }
    scales::mask(key, scale)
}

/// Write edited notes for the project (and the worker, which re-renders).
pub fn store_notes(shared: &Shared, s: &Session, notes: Vec<Note>) {
    let text = notes::to_text(&notes);
    {
        let mut v = s.view();
        v.notes = notes;
    }
    s.bump();
    shared.set_string(S_NOTES, &text);
}

/// Render the take with the edits: the same shifter as Live mode, fed
/// with the analysed periods and the shift the notes ask for.
pub fn render(audio: &[f32], a: &Analysis, notes: &[Note], latency: usize, pmax: f32) -> Vec<f32> {
    if notes.iter().all(|n| !n.edited()) {
        return audio.to_vec();
    }
    render_range(audio, a, notes, latency, pmax, 0, audio.len())
}

/// Samples `s0..s1` of the render (the shifter starts a little earlier so
/// it is settled at `s0`; where nothing is edited it is the take itself).
pub fn render_range(
    audio: &[f32],
    a: &Analysis,
    notes: &[Note],
    latency: usize,
    pmax: f32,
    s0: usize,
    s1: usize,
) -> Vec<f32> {
    let n = audio.len();
    let s1 = s1.min(n);
    let mut out = audio[s0.min(s1)..s1].to_vec();
    if a.frames.is_empty() || s0 >= s1 {
        return out;
    }
    let shift = notes::shift_curve(a, notes);
    let mut ps = Psola::new(latency, pmax, a.sr, false);
    let hop = a.hop as f64;
    let at = |t: i64| -> (f32, f32) {
        // (pitch, shift) at sample t, interpolated between frames.
        let pos = (t.max(0) as f64 / hop).min((a.frames.len() - 1) as f64);
        let k = pos.floor() as usize;
        let k2 = (k + 1).min(a.frames.len() - 1);
        let fr = (pos - k as f64) as f32;
        let p = if a.frames[k].pitch > 0.0 && a.frames[k2].pitch > 0.0 {
            a.frames[k].pitch + fr * (a.frames[k2].pitch - a.frames[k].pitch)
        } else if fr < 0.5 {
            a.frames[k].pitch
        } else {
            a.frames[k2].pitch
        };
        (p, shift[k] + fr * (shift[k2] - shift[k]))
    };
    let pre = latency + (4.0 * pmax) as usize;
    let start = s0.saturating_sub(pre) as i64;
    for t in start..(s1 + latency) as i64 {
        if (t - start) % 32 == 0 {
            let (p, _) = at(t);
            let period = if p > 0.0 {
                (a.sr / scales::midi_to_hz(p)).min(pmax)
            } else {
                0.0
            };
            // The grains made now reach back to about one period ago
            // minus the latency: take their shift from there.
            let look = t + period.max(1.0) as i64 - latency as i64;
            let (_, s) = at(look);
            ps.ctl = Ctl {
                voiced: p > 0.0,
                period,
                ratio: 2f32.powf(s / 12.0),
                ..Ctl::default()
            };
        }
        let x = audio.get(t as usize).copied().unwrap_or(0.0);
        let (y, _) = ps.process(x, x);
        let i = t - latency as i64;
        if i >= s0 as i64 && (i as usize) < s1 {
            out[i as usize - s0] = y;
        }
    }
    out
}

/// The span (seconds) the edits changed between two note lists, grown so
/// it does not end inside an edited note; None when nothing changed.
pub fn changed_span(old: &[Note], new: &[Note]) -> Option<(f64, f64)> {
    let mut span: Option<(f64, f64)> = None;
    let mut add = |n: &Note| {
        span = Some(match span {
            Some((a, b)) => (a.min(n.start), b.max(n.end)),
            None => (n.start, n.end),
        });
    };
    for n in new {
        if !old.contains(n) {
            add(n);
        }
    }
    for n in old {
        if !new.contains(n) {
            add(n);
        }
    }
    let (mut a, mut b) = span?;
    a -= 0.15;
    b += 0.15;
    loop {
        let mut grew = false;
        for n in new.iter().chain(old.iter()).filter(|n| n.edited()) {
            if n.start < a && n.end + 0.15 > a {
                a = n.start - 0.15;
                grew = true;
            }
            if n.end > b && n.start - 0.15 < b {
                b = n.end + 0.15;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    Some((a.max(0.0), b))
}

struct Worker {
    shared: Arc<Shared>,
    s: Arc<Session>,
    rec: Option<Take>,
    start_at: u64,
    take: Option<Take>,
    analysis: Option<Arc<Analysis>>,
    loaded_path: String,
    text: String,
    dirty: bool,
    since_edit: u32,
    /// The notes of the last render and the render itself.
    rendered: Option<(Vec<Note>, Vec<f32>)>,
}

impl Worker {
    fn status(&self, s: &str) {
        self.shared.set_status(s);
    }

    fn busy(&self, b: &'static str) {
        self.s.view().busy = b;
        self.s.bump();
    }

    fn mask(&self) -> u16 {
        current_mask(&self.shared)
    }

    fn drain(&mut self) {
        while let Some(e) = self.s.ring.next_event() {
            self.s
                .ring
                .read_until(Some(e.at), self.rec.as_mut().map(|t| &mut t.audio));
            self.event(e);
        }
        self.s
            .ring
            .read_until(None, self.rec.as_mut().map(|t| &mut t.audio));
    }

    fn event(&mut self, e: Event) {
        match e.kind {
            capture::EV_START => {
                self.start_at = e.at;
                self.rec = Some(Take {
                    sr: self.s.sr,
                    audio: Vec::with_capacity((self.s.sr * 30.0) as usize),
                    anchors: vec![Anchor {
                        idx: 0,
                        beat: e.beat,
                        tempo: e.tempo,
                    }],
                });
            }
            capture::EV_TEMPO => {
                if let Some(r) = self.rec.as_mut() {
                    r.anchors.push(Anchor {
                        idx: e.at - self.start_at,
                        beat: e.beat,
                        tempo: e.tempo,
                    });
                }
            }
            capture::EV_END => {
                if let Some(t) = self.rec.take() {
                    self.finish(t);
                }
                self.s.cap.store(CAP_IDLE, Ordering::Release);
                self.s.bump();
            }
            _ => {}
        }
    }

    /// A capture ended: keep, save, analyse, find notes, render.
    fn finish(&mut self, take: Take) {
        if take.audio.len() < (0.2 * take.sr) as usize {
            self.status("capture too short");
            return;
        }
        let path = take_path(&self.shared);
        let saved = match path.as_ref().map(|p| take.save(p)) {
            Some(Ok(())) => path.map(|p| p.to_string_lossy().into_owned()),
            _ => None,
        };
        let secs = take.seconds();
        self.take = Some(take);
        self.rendered = None;
        self.analyse();
        let notes = self
            .analysis
            .as_ref()
            .map_or_else(Vec::new, |a| notes::segment(a, self.mask()));
        self.set_notes(notes, true);
        match saved {
            Some(p) => {
                self.loaded_path = p.clone();
                self.shared.set_string(S_TAKE, &p);
                self.status(&format!("captured {secs:.1} s"));
            }
            None => {
                self.loaded_path.clear();
                self.shared.set_string(S_TAKE, "");
                self.status("captured, but could not save the take");
            }
        }
        self.render_now();
    }

    fn analyse(&mut self) {
        let Some(t) = self.take.as_ref() else {
            self.analysis = None;
            return;
        };
        self.busy("ANALYSING");
        let (lo, hi) = range_hz(self.s.range);
        let sens = self.shared.get(DETECT) * 0.01;
        let a = Arc::new(notes::analyse(&t.audio, t.sr, lo, hi, sens));
        self.analysis = Some(a.clone());
        let mut v = self.s.view();
        v.analysis = Some(a);
        v.anchors = t.anchors.clone();
        v.seconds = t.seconds();
        drop(v);
        self.busy("");
    }

    fn set_notes(&mut self, notes: Vec<Note>, write: bool) {
        let text = notes::to_text(&notes);
        {
            let mut v = self.s.view();
            v.notes = notes;
            v.text = text.clone();
        }
        self.text = text.clone();
        if write {
            self.shared.set_string(S_NOTES, &text);
        }
        self.s.bump();
        self.dirty = true;
    }

    fn load_path(&mut self, path: &str) {
        self.loaded_path = path.to_string();
        self.rendered = None;
        self.text.clear();
        if path.is_empty() {
            self.take = None;
            self.analysis = None;
            {
                let mut v = self.s.view();
                *v = View::default();
            }
            self.s.bump();
            self.s.render.post(None);
            return;
        }
        match Take::load(std::path::Path::new(path)) {
            Ok(t) => {
                let t = t.resampled(self.s.sr);
                self.take = Some(t);
                self.analyse();
                self.status("take loaded");
            }
            Err(_) => {
                self.take = None;
                self.analysis = None;
                *self.s.view() = View::default();
                self.s.bump();
                self.s.render.post(None);
                self.status("the captured take is missing");
            }
        }
    }

    fn follow_strings(&mut self) {
        let path = self.shared.string(S_TAKE);
        if path != self.loaded_path {
            self.load_path(&path);
        }
        let text = self.shared.string(S_NOTES);
        if text != self.text {
            if let Some(a) = self.analysis.clone() {
                let notes = match notes::from_text(&text) {
                    Some(mut n) => {
                        notes::measure(&mut n, &a);
                        n
                    }
                    None => notes::segment(&a, self.mask()),
                };
                let write = notes::from_text(&text).is_none();
                self.set_notes(notes, write);
                if !write {
                    self.text = text;
                    self.s.view().text = self.text.clone();
                }
                self.since_edit = 0;
            }
        }
    }

    fn render_now(&mut self) {
        self.dirty = false;
        let (Some(t), Some(a)) = (self.take.as_ref(), self.analysis.clone()) else {
            return;
        };
        self.busy("RENDERING");
        let notes = self.s.view().notes.clone();
        let (lo, _) = range_hz(self.s.range);
        let pmax = self.s.sr / lo;
        let lat = self.s.latency;
        // Only the span the edit touched is rendered again.
        let data = match self.rendered.take() {
            Some((old, mut buf)) if buf.len() == t.audio.len() => {
                match changed_span(&old, &notes) {
                    Some((a0, a1)) => {
                        // From and to a moment without pitch, where the
                        // shifter is exactly the take (see psola.rs).
                        let quiet = |k: usize| a.frames.get(k).is_none_or(|f| f.pitch <= 0.0);
                        let mut k0 = a.frame_at(a0);
                        while k0 > 0 && !quiet(k0) {
                            k0 -= 1;
                        }
                        let mut k1 = a.frame_at(a1);
                        while k1 < a.frames.len() && !quiet(k1) {
                            k1 += 1;
                        }
                        let s0 = k0 * a.hop;
                        let s1 = ((k1 * a.hop) as f64 + 0.03 * t.sr as f64) as usize;
                        let s1 = (s1 + lat).min(buf.len());
                        if s0 < s1 {
                            let part = render_range(&t.audio, &a, &notes, lat, pmax, s0, s1);
                            buf[s0..s1].copy_from_slice(&part);
                        }
                        buf
                    }
                    None => buf,
                }
            }
            _ => render(&t.audio, &a, &notes, lat, pmax),
        };
        self.s.render.post(Some(Box::new(Render {
            data: data.clone(),
            anchors: t.anchors.clone(),
        })));
        self.rendered = Some((notes, data));
        self.s.renders.fetch_add(1, Ordering::Release);
        self.busy("");
    }

    fn run(mut self) {
        let mut seen = u64::MAX;
        let mut rest = niruaudio::idle::Backoff::new(Duration::from_millis(10));
        while !self.s.quit.load(Ordering::Acquire) {
            let before = seen;
            self.drain();
            let g = self.shared.strings_gen.load(Ordering::Acquire);
            if g != seen {
                seen = g;
                self.follow_strings();
            }
            // Edits settle for a moment before a render.
            if self.dirty {
                self.since_edit += 1;
                if self.since_edit >= 3 {
                    self.render_now();
                }
            }
            // Everything for these strings is handed over (a take being
            // captured is not waited for: it ends with new strings).
            if !self.dirty && self.shared.strings_gen.load(Ordering::Acquire) == g {
                self.s.settled.mark(g);
            }
            self.s.render.collect();
            let busy = self.dirty || self.rec.is_some() || g != before;
            rest.pause(busy);
        }
    }
}

/// A new file for a take: the library's `tune` folder, named after the
/// track and the time.
fn take_path(shared: &Shared) -> Option<PathBuf> {
    let dir = niruaudio::files::library_dir("tune")?;
    let track: String = shared
        .track_name
        .lock()
        .map(|t| t.clone())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let track = if track.trim_matches('_').is_empty() {
        "take".to_string()
    } else {
        track
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    for k in 0..100u32 {
        let p = dir.join(format!("{track}-{}-{k}.ntake", now.as_millis()));
        if !p.exists() {
            return Some(p);
        }
    }
    None
}

/// Start the worker; it stops when `session.quit` is set.
pub fn spawn(shared: Arc<Shared>, s: Arc<Session>) {
    let w = Worker {
        shared,
        s: s.clone(),
        rec: None,
        start_at: 0,
        take: None,
        analysis: None,
        loaded_path: String::new(),
        text: String::new(),
        dirty: false,
        since_edit: 0,
        rendered: None,
    };
    if std::thread::Builder::new()
        .name("nirutune-worker".into())
        .spawn(move || w.run())
        .is_err()
    {
        s.quit.store(true, Ordering::Release);
    }
}
