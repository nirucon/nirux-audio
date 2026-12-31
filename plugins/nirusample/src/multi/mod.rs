//! MULTI: multisampled instrument packs (made elsewhere) played with
//! zones, velocity layers, round robins, articulations, the mod wheel
//! crossfade and loops, streamed from disk when they are big.
//!
//! `pack` reads a pack's folder, `inst` loads it at the host rate,
//! `home` knows where packs live and keeps projects portable. A loader
//! thread per instance watches the `pack` and `pack_abs` text slots,
//! builds the instrument and hands it to the audio thread through a
//! mailbox; a streamer thread fills the stream pool. What the editor
//! shows of it is in a `View` (registered per instance).
pub mod autoloop;
pub mod drumpack;
pub mod home;
pub mod inst;
pub mod pack;
pub mod page;

use crate::params::*;
use crate::sample::Mailbox;
use inst::{Inst, StreamMode, SLOTS};
use niruaudio::shared::{Gesture, Shared};
use niruaudio::stream::Pool;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Text slots (see `STRINGS` in lib.rs).
pub const SLOT_PACK: usize = 8;
pub const SLOT_PACK_ABS: usize = 9;
/// Loops set by hand or turned off (see `Inst::apply_loops`).
pub const SLOT_LOOPS: usize = 10;
/// Drum pieces (`drumpack`): the piece and its key map.
pub const SLOT_PIECE: usize = 11;
pub const SLOT_PIECE_MAP: usize = 12;

/// The streamer of an instance.
pub type Streamer = niruaudio::stream::Streamer<Inst>;
pub const THREAD: &str = "nirusample-stream";

/// An instrument as the audio thread holds it.
pub struct Loaded {
    pub inst: Arc<Inst>,
    pub pool: Arc<Pool>,
}

impl Loaded {
    pub fn new(inst: Arc<Inst>) -> Loaded {
        let pool = if inst.streaming {
            Pool::new(SLOTS, inst.chans.max(1))
        } else {
            Pool::new(0, 0)
        };
        Loaded {
            inst,
            pool: Arc::new(pool),
        }
    }
}

pub const V_NONE: u8 = 0;
pub const V_LOADING: u8 = 1;
pub const V_LOADED: u8 = 2;
pub const V_FAILED: u8 = 3;
pub const V_MISSING: u8 = 4;

/// What the editor shows of the instrument.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub state: u8,
    pub progress: f32,
    /// A sentence for the screen ("Pack not found: ...").
    pub message: String,
    pub name: String,
    pub source: String,
    pub description: String,
    pub format: &'static str,
    pub dir: PathBuf,
    /// The choices of the Articulation parameter.
    pub choices: Vec<String>,
    /// pack.toml names a mod wheel set (choice 0); else the Wheel X-Fade
    /// toggle crossfades `arts` in folder order.
    pub has_modwheel: bool,
    pub arts: Vec<String>,
    /// Keys with a sample of their own, and keys that play something,
    /// in the first articulation.
    pub sampled: Vec<bool>,
    pub covered: Vec<bool>,
    pub layers: usize,
    pub takes: usize,
    pub samples: usize,
    pub zones: usize,
    pub ram_bytes: usize,
    pub full_bytes: usize,
    pub streaming: bool,
    pub stereo: bool,
    pub rate: u32,
    pub warnings: Vec<String>,
    pub gen: u64,
    /// A drum piece (`drumpack`) and its id.
    pub drum: bool,
    pub piece: String,
}

/// An instance's view and the requests the editor makes of the loader.
#[derive(Default)]
pub struct Status {
    pub view: Mutex<View>,
    /// Apply the pack's settings (release, glide, mono) once it loads:
    /// set when the pack is chosen in the browser, not when a project
    /// opens (its own settings stay).
    pub apply: AtomicBool,
    pub gen: AtomicU64,
    /// The instrument playing (the editor's loop view reads and sets its
    /// loops).
    pub inst: Mutex<Option<Arc<Inst>>>,
    /// The PACKS page.
    pub page: Mutex<page::PageState>,
}

impl Status {
    pub fn inst(&self) -> Option<Arc<Inst>> {
        self.inst.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn set_inst(&self, i: Option<Arc<Inst>>) {
        *self.inst.lock().unwrap_or_else(|e| e.into_inner()) = i;
    }
    pub fn view(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn set(&self, f: impl FnOnce(&mut View)) {
        let mut v = self.view.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut v);
        v.gen = self.gen.fetch_add(1, Ordering::AcqRel) + 1;
    }
}

type Registry = Mutex<Vec<(usize, Weak<Status>)>>;
static REGISTRY: Registry = Mutex::new(Vec::new());

fn key(shared: &Shared) -> usize {
    shared as *const Shared as usize
}

pub fn register(shared: &Shared, s: &Arc<Status>) {
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(_, w)| w.strong_count() > 0);
    let k = key(shared);
    r.retain(|(kk, _)| *kk != k);
    r.push((k, Arc::downgrade(s)));
}

/// The status of the instance that owns `shared` (editor side).
pub fn find(shared: &Shared) -> Option<Arc<Status>> {
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let k = key(shared);
    r.iter()
        .find(|(kk, _)| *kk == k)
        .and_then(|(_, w)| w.upgrade())
}

fn view_of(inst: &Inst) -> View {
    let mut v = View {
        state: V_LOADED,
        progress: 1.0,
        name: inst.name.clone(),
        source: inst.source.clone(),
        description: inst.description.clone(),
        format: inst.format,
        dir: inst.dir.clone(),
        choices: inst.choices.iter().map(|c| c.name.clone()).collect(),
        has_modwheel: inst.has_modwheel,
        arts: inst.arts.iter().map(|a| a.name.clone()).collect(),
        samples: inst.samples.len(),
        zones: inst.zones.len(),
        ram_bytes: inst.ram_bytes,
        full_bytes: inst.full_bytes,
        streaming: inst.streaming,
        stereo: inst.chans > 1,
        rate: inst.rate as u32,
        warnings: inst.warnings.clone(),
        drum: inst.drum.is_some(),
        piece: inst
            .drum
            .as_ref()
            .map(|d| d.desc.id.clone())
            .unwrap_or_default(),
        ..Default::default()
    };
    if let Some(a) = inst.arts.first() {
        v.sampled = a.sampled.to_vec();
        v.covered = a.keys.iter().map(|k| k.1 > 0).collect();
    }
    v.layers = inst.arts.iter().map(|a| a.layers).max().unwrap_or(0);
    v.takes = inst.arts.iter().map(|a| a.takes).max().unwrap_or(0);
    v
}

/// Read and build the pack in `dir` (the loader; tests call it directly).
pub fn load_dir(
    dir: &std::path::Path,
    host: f32,
    mode: StreamMode,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Inst, String> {
    load_piece(dir, "", "", host, mode, progress)
}

/// `load_dir` for a drum piece of a layered drum pack (`piece` empty: the
/// folder as an instrument pack).
pub fn load_piece(
    dir: &std::path::Path,
    piece: &str,
    map: &str,
    host: f32,
    mode: StreamMode,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Inst, String> {
    let d = if piece.trim().is_empty() {
        pack::read(dir)?
    } else {
        drumpack::load_piece(dir, piece.trim(), map)?
    };
    inst::build(d, host, mode, progress)
}

pub struct Loader {
    pub quit: Arc<AtomicBool>,
    /// The text-slot generation the loader has finished with.
    pub done: Arc<AtomicU64>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

fn short(p: &str) -> String {
    let n = std::path::Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string());
    pack::pack_name(&n)
}

/// Settings a pack brings, applied when it is chosen in the browser.
fn apply_settings(shared: &Shared, inst: &Inst) {
    shared.edit(MODE, M_MULTI as f32, Gesture::Single);
    shared.edit(ARTICULATION, 0.0, Gesture::Single);
    if let Some(d) = inst.drum.as_ref() {
        // A drum piece: one-shots at their own level, polyphonic, the
        // pack's velocity amount, crossfade and round robin order.
        shared.edit(VELOCITY, d.desc.velocity.unwrap_or(25.0), Gesture::Single);
        shared.edit(LAYER_XF, d.desc.crossfade as f32, Gesture::Single);
        shared.edit(
            RR_MODE,
            if d.desc.cycle { 1.0 } else { 0.0 },
            Gesture::Single,
        );
        shared.edit(SUSTAIN, 100.0, Gesture::Single);
        shared.edit(VOICE_MODE, 0.0, Gesture::Single);
        shared.edit(VOICES, 2.0, Gesture::Single);
        return;
    }
    let fz = inst.sustain == pack::SustainMode::Freeze;
    shared.edit(SUSTAIN_MODE, if fz { 1.0 } else { 0.0 }, Gesture::Single);
    if let Some(r) = inst.release_ms {
        shared.edit(RELEASE, r, Gesture::Single);
    }
    if inst.mono {
        shared.edit(VOICE_MODE, 2.0, Gesture::Single);
        shared.edit(GLIDE, inst.glide_ms, Gesture::Single);
    } else if shared.get(VOICE_MODE) >= 0.5 {
        shared.edit(VOICE_MODE, 0.0, Gesture::Single);
    }
}

/// Start the loader thread for an instance at `host` Hz.
pub fn spawn(
    shared: Arc<Shared>,
    host: f32,
    mail: Arc<Mailbox<Loaded>>,
    streamer: Arc<Streamer>,
    status: Arc<Status>,
) -> Loader {
    register(&shared, &status);
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    let done = Arc::new(AtomicU64::new(u64::MAX));
    let done_w = done.clone();
    let run = move || {
        let mut seen = u64::MAX;
        let mut loaded: Option<(PathBuf, String, String)> = None;
        let mut retry: Option<Instant> = None;
        let mut rest = niruaudio::idle::Backoff::new(Duration::from_millis(20));
        while !q.load(Ordering::Acquire) {
            let g = shared.strings_gen.load(Ordering::Acquire);
            let again = retry.is_some_and(|t| t.elapsed() > Duration::from_secs(2));
            let busy = g != seen || again;
            if busy {
                seen = g;
                retry = None;
                let p = shared.string(SLOT_PACK);
                let a = shared.string(SLOT_PACK_ABS);
                if p.trim().is_empty() && a.trim().is_empty() {
                    if loaded.take().is_some() {
                        mail.post(None);
                        streamer.clear();
                    }
                    status.set_inst(None);
                    status.set(|v| *v = View::default());
                } else {
                    let home = home::home();
                    match home::resolve(&p, &a, &home) {
                        Some(dir) => {
                            // Picked in the file browser (an absolute path
                            // new to the project): the pack brings its
                            // settings, and its folder is listed from now on.
                            let picked = std::path::Path::new(&p).is_absolute() && p != a;
                            let piece = shared.string(SLOT_PIECE);
                            let pmap = shared.string(SLOT_PIECE_MAP);
                            if picked {
                                status.apply.store(true, Ordering::Release);
                                // Drum packs are listed from the drum
                                // folders (`home::drum_roots`).
                                if !dir.starts_with(&home) && piece.trim().is_empty() {
                                    let _ = home::add_folder(&dir);
                                }
                                shared.set_string(SLOT_LOOPS, "");
                            }
                            // A folder picked by path: keep it relative to
                            // the home when it is inside it.
                            let (rp, ra) = home::slots_for(&dir, &home);
                            if p != rp || a != ra {
                                shared.set_string(SLOT_PACK, &rp);
                                shared.set_string(SLOT_PACK_ABS, &ra);
                                seen = shared.strings_gen.load(Ordering::Acquire);
                            }
                            let want = (dir.clone(), piece, pmap);
                            if loaded.as_ref() != Some(&want) {
                                let ok = load(&shared, &want, host, &mail, &streamer, &status, &q);
                                loaded = ok.then_some(want);
                            } else if let Some(i) = status.inst() {
                                // Loops changed (the editor, an undo).
                                i.apply_loops(&shared.string(SLOT_LOOPS));
                            }
                        }
                        None => {
                            if loaded.take().is_some() {
                                mail.post(None);
                            }
                            status.set_inst(None);
                            let shown = if p.trim().is_empty() { &a } else { &p };
                            let msg = format!(
                                "PACK NOT FOUND: {} (looked in {} and {})",
                                short(shown),
                                home.join(&p).display(),
                                if a.is_empty() { "-".into() } else { a.clone() }
                            );
                            shared.set_status(&format!("Pack not found: {}", short(shown)));
                            status.set(|v| {
                                *v = View {
                                    state: V_MISSING,
                                    message: msg,
                                    name: short(shown),
                                    ..Default::default()
                                }
                            });
                            // A drive may come back: look again now and then.
                            retry = Some(Instant::now());
                        }
                    }
                }
                done_w.store(seen, Ordering::Release);
            }
            mail.collect();
            rest.pause(busy);
        }
    };
    if std::thread::Builder::new()
        .name("nirusample-packs".into())
        .spawn(run)
        .is_err()
    {
        quit.store(true, Ordering::Release);
    }
    Loader { quit, done }
}

fn load(
    shared: &Shared,
    want: &(PathBuf, String, String),
    host: f32,
    mail: &Mailbox<Loaded>,
    streamer: &Streamer,
    status: &Status,
    quit: &AtomicBool,
) -> bool {
    let dir: &std::path::Path = &want.0;
    let name = if want.1.trim().is_empty() {
        short(&dir.to_string_lossy())
    } else {
        format!("{} {}", short(&dir.to_string_lossy()), want.1.trim())
    };
    status.set(|v| {
        *v = View {
            state: V_LOADING,
            name: name.clone(),
            dir: dir.to_path_buf(),
            message: format!("LOADING {}...", name.to_uppercase()),
            ..Default::default()
        }
    });
    shared.set_status(&format!("Loading {name}..."));
    let gen0 = shared.strings_gen.load(Ordering::Acquire);
    let mut last = Instant::now();
    let mut progress = |f: f32, phase: &str| {
        if last.elapsed() > Duration::from_millis(100) {
            last = Instant::now();
            status.set(|v| {
                v.progress = f;
                v.message = format!(
                    "{} {}... {:.0} %",
                    phase.to_uppercase(),
                    name.to_uppercase(),
                    f * 100.0
                );
            });
        }
        // Another pack was chosen meanwhile, or the instance closes.
        !quit.load(Ordering::Acquire)
            && (shared.strings_gen.load(Ordering::Acquire) == gen0
                || home::resolve(
                    &shared.string(SLOT_PACK),
                    &shared.string(SLOT_PACK_ABS),
                    &home::home(),
                )
                .as_deref()
                    == Some(dir))
    };
    match load_piece(dir, &want.1, &want.2, host, StreamMode::Auto, &mut progress) {
        Ok(inst) => {
            inst.apply_loops(&shared.string(SLOT_LOOPS));
            let inst = Arc::new(inst);
            status.set_inst(Some(inst.clone()));
            let l = Loaded::new(inst.clone());
            if inst.streaming {
                streamer.register(inst.clone(), l.pool.clone());
            }
            let v = view_of(&inst);
            mail.post(Some(Box::new(l)));
            let mb = |b: usize| b as f64 / (1 << 20) as f64;
            shared.set_status(&if inst.streaming {
                format!(
                    "{}: {} samples, {:.0} MB in RAM, {:.0} MB from disk",
                    inst.name,
                    inst.samples.len(),
                    mb(inst.ram_bytes),
                    mb(inst.full_bytes)
                )
            } else {
                format!(
                    "{}: {} samples, {:.0} MB",
                    inst.name,
                    inst.samples.len(),
                    mb(inst.ram_bytes)
                )
            });
            if status.apply.swap(false, Ordering::AcqRel) {
                apply_settings(shared, &inst);
            }
            status.set(|x| *x = v);
            true
        }
        Err(e) => {
            mail.post(None);
            status.set_inst(None);
            shared.set_status(&format!("{name}: {e}"));
            status.set(|v| {
                v.state = V_FAILED;
                v.message = format!("{}: {}", name.to_uppercase(), e.to_uppercase());
            });
            false
        }
    }
}
