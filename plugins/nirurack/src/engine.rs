//! The rack's slots and the loader that feeds them.
//!
//! One loader thread serves every NIRURACK in the process: it watches each
//! instance's text slots (unit and setting per slot) and the catalog,
//! builds what a slot needs (the shared capture from `models`, its own
//! `AmpEngine` per side with the resamplers and their state, settled on
//! silence) and posts it in the slot's mailbox. The audio thread takes it
//! with a `try_lock`, never allocating or freeing: the old one goes back
//! through the same mailbox and the loader drops it.
use crate::catalog::{self, Catalog};
use crate::models::{self, ModelData};
use crate::params::*;
use niruaudio::dsp::db_to_gain;
use niruaudio::engines::nam::delay::Delay;
use niruaudio::engines::nam::engine::{AmpEngine, Mailbox, NOMINAL_RATE};
use niruaudio::engines::nam::resample;
use niruaudio::settle::Settled;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// The longest run the slots process at once (blocks are cut to it).
pub const CH: usize = 256;
/// The longest delay a slot or the rack keeps (samples).
pub const MAX_DELAY: usize = 4096;

// ---- Scope slots (what the editor shows) ---------------------------------------------

/// Moves when the displays must be drawn again.
pub const SC_GEN: usize = 0;
/// The unit browser: 0 closed, 1 to 4 open for that slot.
pub const SC_BROWSE: usize = 1;
/// The rack's latency (samples) and its CPU (percent of the block's time).
pub const SC_LATENCY: usize = 2;
pub const SC_CPU: usize = 3;
/// The level match of Compare (dB added to the dry signal).
pub const SC_MATCH: usize = 4;
/// Per slot, from `SC_SLOT0 + s * SC_PER`:
pub const SC_SLOT0: usize = 8;
pub const SC_PER: usize = 8;
/// status: 0 empty, 1 playing, 2 failed, 3 not installed, 4 loading
pub const SL_STATUS: usize = 0;
pub const SL_CPU: usize = 1;
pub const SL_LATENCY: usize = 2;
pub const SL_CALIB: usize = 3;
/// 1 when the setting plays a stereo pair.
pub const SL_STEREO: usize = 4;
/// The capture's rate (Hz).
pub const SL_RATE: usize = 5;
/// The stated analog level at 0 dBFS (NaN when the file does not say).
pub const SL_DBU: usize = 6;
/// The setting playing (its index + 1, 0 none).
pub const SL_SETTING: usize = 7;
pub const SCOPE_LEN: usize = SC_SLOT0 + SLOTS * SC_PER;

pub const ST_EMPTY: f32 = 0.0;
pub const ST_PLAYING: f32 = 1.0;
pub const ST_FAILED: f32 = 2.0;
pub const ST_MISSING: f32 = 3.0;
pub const ST_LOADING: f32 = 4.0;

pub fn sc(s: usize, k: usize) -> usize {
    SC_SLOT0 + s * SC_PER + k
}

pub fn bump(shared: &Shared) {
    let g = &shared.scope[SC_GEN];
    g.set(g.get() + 1.0);
}

/// A DC blocker (a one-pole high-pass at 4 Hz), for what a capture adds.
#[derive(Clone, Copy, Debug)]
pub struct DcBlock {
    a: f32,
    x1: f32,
    y1: f32,
}

impl DcBlock {
    pub fn new(sr: f32) -> DcBlock {
        DcBlock {
            a: (-std::f32::consts::TAU * 4.0 / sr).exp(),
            x1: 0.0,
            y1: 0.0,
        }
    }
    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.a * self.y1;
        self.x1 = x;
        self.y1 = if y.abs() < 1e-20 { 0.0 } else { y };
        y
    }
    pub fn run(&mut self, x: &mut [f32]) {
        for v in x {
            *v = self.tick(*v);
        }
    }
}

/// The latency a slot with a unit reports at `host` Hz: a capture at the
/// nominal 48 kHz through the resamplers (0 at 48 kHz). Known before the
/// capture loads, so the host compensates it from the start.
pub fn slot_latency(host: f32) -> usize {
    resample::pair_latency(host.round() as u32, NOMINAL_RATE)
}

/// What a slot plays: a capture (or a stereo pair) at the host rate.
pub struct SlotModel {
    left: AmpEngine,
    right: Option<AmpEngine>,
    /// Kept so the capture stays shared while it plays.
    pub data: [Option<Arc<ModelData>>; 2],
    pub unit: String,
    pub setting: String,
    /// Each side's calibration (linear).
    pub calib: [f32; 2],
    pub stated_dbu: Option<f32>,
    pub latency: usize,
}

impl SlotModel {
    pub fn build(
        left: Arc<ModelData>,
        right: Option<Arc<ModelData>>,
        unit: &str,
        setting: &str,
        host: f32,
    ) -> Result<SlotModel, String> {
        let a = AmpEngine::new(&left.file, host)?;
        let b = match &right {
            Some(r) => Some(AmpEngine::new(&r.file, host)?),
            None => None,
        };
        let cl = db_to_gain(left.calib_db);
        let cr = right.as_ref().map(|r| db_to_gain(r.calib_db)).unwrap_or(cl);
        Ok(SlotModel {
            latency: a.latency.max(b.as_ref().map(|b| b.latency).unwrap_or(0)),
            left: a,
            right: b,
            stated_dbu: left.stated_dbu,
            data: [Some(left), right],
            unit: unit.to_string(),
            setting: setting.to_string(),
            calib: [cl, cr],
        })
    }

    pub fn stereo(&self) -> bool {
        self.right.is_some()
    }

    /// Side `c` through its model, in place (n <= the engine's block).
    #[inline]
    pub fn process(&mut self, c: usize, x: &mut [f32]) {
        match (&mut self.right, c) {
            (Some(r), 1) => r.process(1, x),
            _ => self.left.process(c, x),
        }
    }
}

/// A gain that follows its target per sample (10 ms).
#[derive(Clone, Copy, Debug)]
struct Sm {
    v: f32,
    t: f32,
}

impl Sm {
    fn new(v: f32) -> Sm {
        Sm { v, t: v }
    }
    #[inline]
    fn next(&mut self, k: f32) -> f32 {
        self.v += k * (self.t - self.v);
        if (self.v - self.t).abs() < 1e-7 {
            self.v = self.t;
        }
        self.v
    }
    fn moving(&self) -> bool {
        self.v != self.t
    }
}

/// The values a slot reads once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotValues {
    pub on: bool,
    pub input_db: f32,
    pub drive_db: f32,
    pub output_db: f32,
    pub mix: f32,
    pub auto_gain: bool,
    pub dbu_ref: bool,
}

impl SlotValues {
    pub fn of(values: &[f32], s: usize) -> SlotValues {
        let g = |o| {
            values
                .get(sp(s, o))
                .copied()
                .unwrap_or(PARAMS[sp(s, o)].default)
        };
        SlotValues {
            on: g(S_ON) >= 0.5,
            input_db: g(S_INPUT),
            drive_db: g(S_DRIVE),
            output_db: g(S_OUTPUT),
            mix: (g(S_MIX) * 0.01).clamp(0.0, 1.0),
            auto_gain: values.get(AUTO_GAIN).copied().unwrap_or(1.0) >= 0.5,
            dbu_ref: values.get(REFERENCE).copied().unwrap_or(0.0).round() as usize == REF_DBU,
        }
    }
}

/// The input trim (dB) for a stated calibration: -18 dBFS in is +4 dBu
/// at the unit (so 0 dBFS is +22 dBu), at most 12 dB either way.
pub fn dbu_trim(stated: Option<f32>, on: bool) -> f32 {
    match stated {
        Some(d) if on && d.is_finite() => (22.0 - d).clamp(-12.0, 12.0),
        _ => 0.0,
    }
}

/// One slot of the rack on the audio thread (nothing allocates after
/// `new`).
pub struct Slot {
    pub model: Option<Box<SlotModel>>,
    /// Whether the slot names a unit (it then reports its latency and
    /// delays the dry signal by it, played or not).
    pub has_unit: bool,
    pub latency: usize,
    /// The model's share: fading out before a swap, in after one.
    fade: f32,
    fade_step: f32,
    swapping: bool,
    started: bool,
    k: f32,
    on: Sm,
    input: Sm,
    drive: Sm,
    output: Sm,
    mix: Sm,
    comp: [Sm; 2],
    dry: [Delay; 2],
    byp: [Delay; 2],
    dc: [DcBlock; 2],
    sr: f32,
}

impl Slot {
    pub fn new(sr: f32) -> Slot {
        Slot {
            model: None,
            has_unit: false,
            latency: 0,
            fade: 1.0,
            fade_step: 1.0 / (0.008 * sr),
            swapping: false,
            started: false,
            k: 1.0 - (-1.0 / (0.01 * sr)).exp(),
            on: Sm::new(1.0),
            input: Sm::new(1.0),
            drive: Sm::new(1.0),
            output: Sm::new(1.0),
            mix: Sm::new(1.0),
            comp: [Sm::new(1.0); 2],
            dry: [Delay::new(MAX_DELAY), Delay::new(MAX_DELAY)],
            byp: [Delay::new(MAX_DELAY), Delay::new(MAX_DELAY)],
            dc: [DcBlock::new(sr), DcBlock::new(sr)],
            sr,
        }
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            self.dry[c].reset();
            self.byp[c].reset();
            self.dc[c].reset();
        }
    }

    /// Put a model in at once (construction, offline renders).
    pub fn set_now(&mut self, m: Option<Box<SlotModel>>) -> Option<Box<SlotModel>> {
        self.swapping = false;
        self.fade = 1.0;
        std::mem::replace(&mut self.model, m)
    }

    /// Read the slot's values (once per block).
    fn prepare(&mut self, v: &SlotValues) {
        let comp_for = |calib: f32, drive_db: f32, trim_db: f32| {
            if v.auto_gain {
                calib * db_to_gain(-drive_db - trim_db)
            } else {
                1.0
            }
        };
        let trim = dbu_trim(self.model.as_ref().and_then(|m| m.stated_dbu), v.dbu_ref);
        let calib = self.model.as_ref().map(|m| m.calib).unwrap_or([1.0; 2]);
        self.on.t = if v.on { 1.0 } else { 0.0 };
        self.input.t = db_to_gain(v.input_db);
        self.drive.t = db_to_gain(v.drive_db + trim);
        self.output.t = db_to_gain(v.output_db);
        self.mix.t = v.mix;
        for c in 0..2 {
            self.comp[c].t = comp_for(calib[c], v.drive_db, trim);
        }
        if !self.started {
            self.started = true;
            for s in [
                &mut self.on,
                &mut self.input,
                &mut self.drive,
                &mut self.output,
                &mut self.mix,
            ] {
                s.v = s.t;
            }
            for c in &mut self.comp {
                c.v = c.t;
            }
        }
    }

    /// Whether the slot would leave the signal as it is (no unit: a wire).
    pub fn idle(&self) -> bool {
        !self.has_unit && self.model.is_none() && !self.swapping
    }

    /// Both sides through the slot, in place (n <= CH). `mail` hands
    /// models over; `wait` (offline) takes a delivery in the block it is
    /// seen.
    pub fn process(
        &mut self,
        v: &SlotValues,
        l: &mut [f32],
        r: &mut [f32],
        mail: &Mailbox<SlotModel>,
        wait: bool,
    ) {
        let n = l.len().min(r.len()).min(CH);
        // A new model: fade the old one out (or come in at once when none
        // plays), swap, fade in.
        if mail.pending() && !self.swapping {
            self.swapping = true;
        }
        if self.swapping && (self.model.is_none() || self.fade <= 0.0) {
            let took = if wait {
                mail.take_wait(&mut self.model)
            } else {
                mail.take(&mut self.model)
            };
            if took || !mail.pending() {
                self.swapping = false;
                if self.model.is_some() && took {
                    self.fade = 0.0;
                    for d in &mut self.dc {
                        d.reset();
                    }
                }
            }
        }
        self.prepare(v);
        self.latency = match &self.model {
            Some(m) => m.latency,
            None if self.has_unit => slot_latency(self.sr),
            None => 0,
        };
        if self.idle() {
            return;
        }
        let lat = self.latency;
        let k = self.k;
        // Per-sample gains, shared by both sides.
        let mut g_in = [0.0f32; CH];
        let mut g_drive = [0.0f32; CH];
        let mut g_out = [0.0f32; CH];
        let mut g_mix = [0.0f32; CH];
        let mut g_on = [0.0f32; CH];
        let mut g_fade = [0.0f32; CH];
        let mut g_comp = [[0.0f32; CH]; 2];
        let step = if self.swapping {
            -self.fade_step
        } else {
            self.fade_step
        };
        for i in 0..n {
            g_in[i] = self.input.next(k);
            g_drive[i] = self.drive.next(k);
            g_out[i] = self.output.next(k);
            g_mix[i] = self.mix.next(k);
            g_on[i] = self.on.next(k);
            g_comp[0][i] = self.comp[0].next(k);
            g_comp[1][i] = self.comp[1].next(k);
            self.fade = (self.fade + step).clamp(0.0, 1.0);
            g_fade[i] = self.fade;
        }
        let bypassed = !self.on.moving() && self.on.v == 0.0;
        for (c, x) in [&mut *l, &mut *r].into_iter().enumerate() {
            let x = &mut x[..n];
            // The bypass path: the input as it came, delayed like the unit.
            let mut byp = [0.0f32; CH];
            byp[..n].copy_from_slice(x);
            self.byp[c].run(lat, &mut byp[..n]);
            let mut dry = [0.0f32; CH];
            for i in 0..n {
                dry[i] = x[i] * g_in[i];
            }
            let mut wet = [0.0f32; CH];
            let playing = self.model.is_some() && !bypassed;
            if playing {
                for i in 0..n {
                    wet[i] = dry[i] * g_drive[i];
                }
            }
            self.dry[c].run(lat, &mut dry[..n]);
            match self.model.as_mut() {
                Some(m) if playing => {
                    m.process(c, &mut wet[..n]);
                    let dc = &mut self.dc[c];
                    for i in 0..n {
                        let w = dc.tick(wet[i]) * g_comp[c][i];
                        let w = dry[i] + g_fade[i] * (w - dry[i]);
                        let y = (dry[i] + g_mix[i] * (w - dry[i])) * g_out[i];
                        x[i] = byp[i] + g_on[i] * (y - byp[i]);
                    }
                }
                _ => {
                    // No model (not installed yet, or bypassed): the
                    // input, delayed by the slot's latency.
                    x.copy_from_slice(&byp[..n]);
                }
            }
        }
    }
}

// ---- The loader --------------------------------------------------------------------

/// What a slot asked for and what it got.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Posted {
    pub unit: String,
    pub setting: String,
    pub status: f32,
}

/// An instance's side of the loader.
pub struct Link {
    pub shared: Arc<Shared>,
    pub sr: f32,
    pub mail: [Mailbox<SlotModel>; SLOTS],
    /// The strings generation whose models are all handed over.
    pub settled: Settled,
    seen_gen: AtomicU64,
    seen_cat: AtomicU64,
    posted: Mutex<[Posted; SLOTS]>,
}

impl Link {
    pub fn new(shared: Arc<Shared>, sr: f32) -> Arc<Link> {
        Arc::new(Link {
            shared,
            sr,
            mail: Default::default(),
            settled: Settled::new(),
            seen_gen: AtomicU64::new(u64::MAX),
            seen_cat: AtomicU64::new(0),
            posted: Mutex::new(Default::default()),
        })
    }

    /// Whether every model for the current text slots is handed over.
    pub fn is_settled(&self) -> bool {
        self.settled
            .is(self.shared.strings_gen.load(Ordering::Acquire))
    }
}

/// What slot `s` of `shared` asks for: (unit id, setting id).
pub fn wanted(shared: &Shared, s: usize) -> (String, String) {
    (
        catalog::ref_of(&shared.string(str_unit(s))),
        catalog::ref_of(&shared.string(str_set(s))),
    )
}

/// Build what a slot asks for: Ok(None) for an empty slot, Err(status)
/// when it cannot play (not installed, or the file does not load).
pub fn resolve(
    cat: &Catalog,
    unit: &str,
    setting: &str,
    host: f32,
) -> Result<Option<SlotModel>, (f32, String)> {
    if unit.is_empty() {
        return Ok(None);
    }
    let Some(u) = cat.unit(unit) else {
        let pack = catalog::known_pack(unit)
            .map(|p| format!(" (pack {p})"))
            .unwrap_or_default();
        let name = catalog::UNIT_NAMES
            .iter()
            .find(|(u, _)| *u == unit)
            .map(|(_, n)| n.to_string())
            .unwrap_or_else(|| unit.to_string());
        return Err((ST_MISSING, format!("{name} is not installed{pack}")));
    };
    let s = u
        .setting(setting)
        .map(|(_, s)| s)
        .or(u.settings.first())
        .ok_or((ST_MISSING, format!("{} has no settings here", u.name)))?;
    let left = models::load(&s.left).map_err(|e| (ST_FAILED, e))?;
    let right = match &s.right {
        Some(p) => Some(models::load(p).map_err(|e| (ST_FAILED, e))?),
        None => None,
    };
    SlotModel::build(left, right, &u.id, &s.id, host)
        .map(Some)
        .map_err(|e| (ST_FAILED, e))
}

/// Resolve slot `s` for `link` and note it in the scope. Returns the
/// model to hand over (None: the slot plays nothing).
fn load_slot(
    link: &Link,
    cat: &Catalog,
    s: usize,
    unit: &str,
    setting: &str,
) -> (Option<Box<SlotModel>>, f32) {
    let sh = &link.shared;
    let st = match resolve(cat, unit, setting, link.sr) {
        Ok(Some(m)) => {
            sh.scope[sc(s, SL_CALIB)].set(20.0 * m.calib[0].max(1e-9).log10());
            sh.scope[sc(s, SL_STEREO)].set(if m.stereo() { 1.0 } else { 0.0 });
            sh.scope[sc(s, SL_RATE)].set(
                m.data[0]
                    .as_ref()
                    .map(|d| d.file.sample_rate as f32)
                    .unwrap_or(0.0),
            );
            sh.scope[sc(s, SL_DBU)].set(m.stated_dbu.unwrap_or(f32::NAN));
            let idx = cat
                .unit(&m.unit)
                .and_then(|u| u.setting(&m.setting))
                .map(|(i, _)| i as f32 + 1.0)
                .unwrap_or(0.0);
            sh.scope[sc(s, SL_SETTING)].set(idx);
            return (Some(Box::new(m)), ST_PLAYING);
        }
        Ok(None) => ST_EMPTY,
        Err((st, e)) => {
            sh.set_status(&format!("Slot {}: {e}", s + 1));
            st
        }
    };
    sh.scope[sc(s, SL_STEREO)].set(0.0);
    sh.scope[sc(s, SL_SETTING)].set(0.0);
    (None, st)
}

/// Build every slot now (on the calling thread, at construction): the
/// first block already plays them, so renders start the same every time.
pub fn build_now(link: &Link) -> [Option<Box<SlotModel>>; SLOTS] {
    let (cat, cat_gen) = catalog::catalog();
    let g = link.shared.strings_gen.load(Ordering::Acquire);
    let mut out: [Option<Box<SlotModel>>; SLOTS] = Default::default();
    let mut posted = link.posted.lock().unwrap_or_else(|e| e.into_inner());
    for (s, slot) in out.iter_mut().enumerate() {
        let (unit, setting) = wanted(&link.shared, s);
        let (m, st) = load_slot(link, &cat, s, &unit, &setting);
        link.shared.scope[sc(s, SL_STATUS)].set(st);
        posted[s] = Posted {
            unit,
            setting,
            status: st,
        };
        *slot = m;
    }
    link.seen_gen.store(g, Ordering::Release);
    link.seen_cat.store(cat_gen, Ordering::Release);
    link.settled.mark(g);
    bump(&link.shared);
    out
}

/// One pass of the loader over one instance.
fn serve(link: &Link, recheck: bool) {
    let sh = &link.shared;
    let g = sh.strings_gen.load(Ordering::Acquire);
    let (cat, cat_gen) = catalog::catalog();
    let strings_moved = g != link.seen_gen.load(Ordering::Acquire);
    let cat_moved = cat_gen != link.seen_cat.load(Ordering::Acquire);
    if !strings_moved && !cat_moved && !recheck {
        return;
    }
    let mut changed = false;
    for s in 0..SLOTS {
        let (unit, setting) = wanted(sh, s);
        let prev = link.posted.lock().unwrap_or_else(|e| e.into_inner())[s].clone();
        let same = prev.unit == unit && prev.setting == setting;
        // A unit that was not here may have arrived (a sync, a fetch); a
        // playing one may have gone.
        let again = !same
            || (cat_moved && prev.status != ST_EMPTY)
            || (recheck && prev.status == ST_MISSING);
        if !again {
            continue;
        }
        if same && cat_moved && prev.status == ST_PLAYING {
            // Still there and the same files: nothing to do.
            let still = cat
                .unit(&unit)
                .is_some_and(|u| u.setting(&setting).is_some() || setting.is_empty());
            if still {
                continue;
            }
        }
        sh.scope[sc(s, SL_STATUS)].set(ST_LOADING);
        bump(sh);
        let (m, st) = load_slot(link, &cat, s, &unit, &setting);
        if st == prev.status && st != ST_PLAYING && same {
            sh.scope[sc(s, SL_STATUS)].set(st);
            continue; // still missing: nothing to hand over
        }
        link.mail[s].post(m);
        sh.scope[sc(s, SL_STATUS)].set(st);
        link.posted.lock().unwrap_or_else(|e| e.into_inner())[s] = Posted {
            unit,
            setting,
            status: st,
        };
        changed = true;
    }
    link.seen_gen.store(g, Ordering::Release);
    link.seen_cat.store(cat_gen, Ordering::Release);
    link.settled.mark(g);
    if changed || strings_moved {
        bump(sh);
    }
}

struct Registry {
    links: Vec<Weak<Link>>,
    thread: Option<(std::thread::JoinHandle<()>, Arc<AtomicBool>)>,
}

static REG: Mutex<Registry> = Mutex::new(Registry {
    links: Vec::new(),
    thread: None,
});

fn run_loader(quit: Arc<AtomicBool>) {
    let mut pass = 0u64;
    while !quit.load(Ordering::Acquire) {
        let links: Vec<Arc<Link>> = {
            let mut r = REG.lock().unwrap_or_else(|e| e.into_inner());
            r.links.retain(|w| w.strong_count() > 0);
            r.links.iter().filter_map(Weak::upgrade).collect()
        };
        pass += 1;
        // A missing unit is looked for again about every two seconds.
        let recheck = pass % 130 == 0;
        for l in &links {
            if quit.load(Ordering::Acquire) {
                break;
            }
            serve(l, recheck);
            for m in &l.mail {
                m.collect();
            }
        }
        drop(links);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Hand an instance to the loader (starting it with the first one).
pub fn register(link: &Arc<Link>) {
    let mut r = REG.lock().unwrap_or_else(|e| e.into_inner());
    r.links.retain(|w| w.strong_count() > 0);
    r.links.push(Arc::downgrade(link));
    if r.thread.is_none() {
        let quit = Arc::new(AtomicBool::new(false));
        let q = quit.clone();
        r.thread = std::thread::Builder::new()
            .name("nirurack-loader".into())
            .spawn(move || run_loader(q))
            .ok()
            .map(|h| (h, quit));
    }
}

/// An instance is gone: with the last one the loader stops and is joined
/// (a host may unload the library right after).
pub fn unregister(link: &Arc<Link>) {
    let stop = {
        let mut r = REG.lock().unwrap_or_else(|e| e.into_inner());
        r.links
            .retain(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(link)));
        if r.links.is_empty() {
            r.thread.take()
        } else {
            None
        }
    };
    if let Some((h, quit)) = stop {
        quit.store(true, Ordering::Release);
        if h.thread().id() != std::thread::current().id() {
            let _ = h.join();
        }
    }
}

/// Whether the loader thread runs (tests).
pub fn loader_running() -> bool {
    REG.lock()
        .unwrap_or_else(|e| e.into_inner())
        .thread
        .is_some()
}
