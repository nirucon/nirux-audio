//! 1.20 refs in the engine: the project's reference slots decoded on
//! threads of their own and handed to the audio thread, each matched to
//! the mix's loudness, their loop regions, the personal library, and
//! COMPARE (the mix measured from a tap of the master, the reference's
//! region measured on a thread).
//!
//! The project (`Project::references`) says what the slots hold; `tick`
//! makes the engine follow it, so opening a project, a mirror or an op
//! from any client all load the same way. A song already decoded moves
//! between slots without being read again.
use super::*;
use crate::engine::rt::RefClip;
use crate::ipc::{CompareData, RefCmd, RefSlotStatus, RefStatus};
use crate::refs::{self, RefSlot, Side, SLOTS};
use std::sync::Arc;

/// The loudness a reference is matched to before the mix was measured.
const REF_DEFAULT_LUFS: f32 = -14.0;
/// The longest reference kept (minutes).
const REF_MAX_MIN: f64 = 20.0;
/// How often COMPARE's measurements go to the screen.
const COMPARE_EVERY: Duration = Duration::from_millis(250);

/// A reference song decoded at the engine's rate, with its loudness.
pub(super) struct Decoded {
    l: Arc<Vec<f32>>,
    r: Arc<Vec<f32>>,
    lufs: f32,
    overview: Vec<u8>,
}

/// One slot as the engine has it.
struct Slot {
    /// `RefSlot::path` of the song.
    spec: String,
    name: String,
    song: Option<Arc<Decoded>>,
    rx: Option<mpsc::Receiver<Result<Decoded, String>>>,
    error: Option<String>,
    /// The gain sent (dB) and the region sent (frames).
    gain_db: Option<f32>,
    region: Option<Option<(usize, usize)>>,
}

impl Slot {
    fn new(spec: &str) -> Slot {
        Slot {
            spec: spec.to_string(),
            name: refs::name_of(spec),
            song: None,
            rx: None,
            error: None,
            gain_db: None,
            region: None,
        }
    }
}

/// What a reference measurement is for: the slot's song and region.
type MeasureKey = (String, Option<[f64; 2]>);

/// COMPARE while it is open.
struct Compare {
    mix: refs::MixMeasure,
    /// The reference's region measured: (slot's spec, region) it is for.
    side: Option<(MeasureKey, Side)>,
    rx: Option<(MeasureKey, mpsc::Receiver<Side>)>,
    sent: Option<Instant>,
}

/// The reference slots of Mix A/B.
#[derive(Default)]
pub(super) struct Refs {
    slots: [Option<Slot>; SLOTS],
    /// The slot heard (or heard next).
    active: u8,
    sent_active: Option<u8>,
    on: bool,
    /// The mix's integrated loudness the references are matched to.
    mix: Option<f32>,
    compare: Option<Compare>,
    /// The song the audio thread holds in each slot (by its spec).
    engine: [Option<String>; SLOTS],
}

impl Refs {
    fn slot(&self, k: usize) -> Option<&Slot> {
        self.slots.get(k).and_then(|s| s.as_ref())
    }
}

impl Engine {
    /// The REF status (None while no slot holds a song).
    pub(super) fn ref_status(&self) -> Option<RefStatus> {
        let r = &self.refs;
        let list = &self.project.references;
        // (Nothing shown while the first song is still being read, as
        // before 1.20.)
        let shown = (0..list.len()).any(|k| {
            r.slot(k)
                .is_some_and(|s| s.song.is_some() || s.error.is_some())
        });
        if list.is_empty() || !shown {
            return None;
        }

        let k = (r.active as usize).min(list.len() - 1);
        let a = r.slot(k);
        let lufs = a
            .and_then(|s| s.song.as_ref())
            .map(|s| s.lufs)
            .unwrap_or(0.0);
        let slots = list
            .iter()
            .enumerate()
            .map(|(i, rs)| {
                let s = r.slot(i);
                RefSlotStatus {
                    name: rs.name(),
                    ready: s.is_some_and(|s| s.song.is_some() && s.spec == rs.path),
                    error: s.and_then(|s| s.error.clone()),
                    library: rs.in_library(),
                    region: rs.region,
                }
            })
            .collect();
        Some(RefStatus {
            name: list[k].name(),
            on: r.on,
            lufs: (lufs * 10.0).round() / 10.0,
            gain_db: (a.and_then(|s| s.gain_db).unwrap_or(0.0) * 10.0).round() / 10.0,
            matched: r.mix.is_some(),
            slot: k as u8,
            slots,
        })
    }

    fn set_refs(&mut self, list: Vec<RefSlot>) {
        self.apply(Op::SetRefs { refs: list }, None);
    }

    /// A song dropped on Mix (None: REF's right click, unload the one
    /// heard). It goes into the first free slot, or takes the place of
    /// the one heard when all four are full.
    pub(super) fn load_reference(&mut self, path: Option<PathBuf>) {
        let mut list = self.project.references.clone();
        let Some(path) = path else {
            let k = self.refs.active as usize;
            if k < list.len() {
                let name = list.remove(k).name();
                self.set_refs(list);
                self.message(&format!("Reference {name} unloaded"), false);
            }
            return;
        };
        // A song of the library is named there (found on every computer).
        let dir = refs::library_dir();
        let inside = path
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .zip(dir.canonicalize().ok())
            .is_some_and(|(a, b)| a == b);
        let slot = if inside {
            let name = refs::name_of(&path.to_string_lossy());
            RefSlot {
                region: refs::library_region(&dir, &name),
                path: format!("{}{name}", refs::LIB),
            }
        } else {
            RefSlot {
                path: path.to_string_lossy().to_string(),
                region: None,
            }
        };
        let k = if list.len() < SLOTS {
            list.push(slot);
            list.len() - 1
        } else {
            let k = (self.refs.active as usize).min(SLOTS - 1);
            list[k] = slot;
            k
        };
        self.refs.active = k as u8;
        self.set_refs(list);
        self.message(
            &format!(
                "Reference {}: reading {} ...",
                k + 1,
                refs::name_of(&self.project.references[k].path)
            ),
            false,
        );
    }

    pub(super) fn ref_listen(&mut self, on: bool) {
        if self.project.references.is_empty() {
            if on {
                self.message("No reference: drop a song file on Mix first", true);
            }
            return;
        }
        self.refs.on = on;
        let k = self.refs.active as usize;
        let m = if on {
            format!(
                "REF {}: {} (loudness-matched)",
                k + 1,
                self.project
                    .references
                    .get(k)
                    .map(|r| r.name())
                    .unwrap_or_default()
            )
        } else {
            "MIX".to_string()
        };
        self.host.send(Cmd::RefListen(on));
        self.message(&m, false);
    }

    pub(super) fn ref_cmd(&mut self, cmd: RefCmd) {
        let mut list = self.project.references.clone();
        let n = list.len();
        match cmd {
            RefCmd::Slot { slot } => {
                if (slot as usize) < n {
                    self.refs.active = slot;
                    let name = list[slot as usize].name();
                    self.message(&format!("REF {}: {name}", slot + 1), false);
                }
            }
            RefCmd::Next => {
                if n == 0 {
                    self.message("No reference: drop a song file on Mix first", true);
                    return;
                }
                let k = (self.refs.active as usize + 1) % n;
                self.refs.active = k as u8;
                let name = list[k].name();
                let heard = if self.refs.on { "hearing " } else { "" };
                self.message(&format!("REF {} of {n}: {heard}{name}", k + 1), false);
            }
            RefCmd::Remove { slot } => {
                if (slot as usize) < n {
                    let name = list.remove(slot as usize).name();
                    if self.refs.active > slot || self.refs.active as usize >= list.len() {
                        self.refs.active = self.refs.active.saturating_sub(1);
                    }
                    self.set_refs(list);
                    self.message(&format!("Reference {name} taken out"), false);
                }
            }
            RefCmd::Region { slot, region } => {
                let k = slot as usize;
                if k < n {
                    let region = refs::clean_region(region);
                    list[k].region = region;
                    if list[k].in_library() {
                        let _ =
                            refs::set_library_region(&refs::library_dir(), &list[k].name(), region);
                    }
                    self.set_refs(list);
                    let m = match region {
                        Some([a, b]) => format!(
                            "REF {} loops {} to {} (from its start where the song starts playing)",
                            k + 1,
                            clock(a),
                            clock(b)
                        ),
                        None => format!("REF {}: the whole song, at the song position", k + 1),
                    };
                    self.message(&m, false);
                }
            }
            RefCmd::AddToLibrary { slot } => {
                let k = slot as usize;
                if k >= n || list[k].in_library() {
                    return;
                }
                let dir = refs::library_dir();
                match refs::add_to_library(&dir, &list[k].file(), list[k].region) {
                    Ok(spec) => {
                        let name = refs::name_of(&spec);
                        // The song is the same: it stays decoded.
                        if let Some(s) = self.refs.slots[k].as_mut() {
                            s.spec = spec.clone();
                            if self.refs.engine[k].is_some() {
                                self.refs.engine[k] = Some(spec.clone());
                            }
                        }
                        list[k].path = spec;
                        self.set_refs(list);
                        self.message(
                            &format!("{name} is in the reference library (it follows you with NIRUVAULT)"),
                            false,
                        );
                    }
                    Err(e) => self.message(&format!("Reference library: {e}"), true),
                }
            }
            RefCmd::FromLibrary { slot, name } => {
                let dir = refs::library_dir();
                let rs = RefSlot {
                    region: refs::library_region(&dir, &name),
                    path: format!("{}{name}", refs::LIB),
                };
                let k = if (slot as usize) < n {
                    list[slot as usize] = rs;
                    slot as usize
                } else if n < SLOTS {
                    list.push(rs);
                    n
                } else {
                    self.message("Four references already: take one out first", true);
                    return;
                };
                self.refs.active = k as u8;
                self.set_refs(list);
            }
            RefCmd::Compare { on } => {
                if on && self.refs.compare.is_none() {
                    let tap = Arc::new(refs::CompareTap::default());
                    self.host.send(Cmd::CompareTap(Some(tap.clone())));
                    self.refs.compare = Some(Compare {
                        mix: refs::MixMeasure::new(tap, self.audio.rate().max(8000)),
                        side: None,
                        rx: None,
                        sent: None,
                    });
                } else if !on && self.refs.compare.take().is_some() {
                    self.host.send(Cmd::CompareTap(None));
                }
            }
            RefCmd::CompareReset => {
                if let Some(c) = self.refs.compare.as_mut() {
                    c.mix.reset();
                    c.sent = None;
                }
            }
        }
    }

    /// Another project: its references are not heard until asked.
    pub(super) fn refs_project_changed(&mut self) {
        if self.refs.on {
            self.refs.on = false;
            self.host.send(Cmd::RefListen(false));
        }
        self.refs.active = 0;
    }

    /// Play started: COMPARE measures the mix from here.
    pub(super) fn refs_played(&mut self) {
        if let Some(c) = self.refs.compare.as_mut() {
            c.mix.reset();
        }
    }

    /// Follow the project's references, collect decoded songs, keep the
    /// loudness match, and measure for COMPARE.
    pub(super) fn ref_tick(&mut self) {
        let rate = self.audio.rate().max(8000);
        let list = self.project.references.clone();
        // What each slot should hold; a song decoded moves along.
        let same = (0..SLOTS).all(|k| {
            self.refs.slots[k].as_ref().map(|s| s.spec.as_str())
                == list.get(k).map(|r| r.path.as_str())
        });
        if !same {
            let mut old: Vec<Slot> = self
                .refs
                .slots
                .iter_mut()
                .filter_map(|s| s.take())
                .collect();
            for (k, want) in list.iter().enumerate().take(SLOTS) {
                let s = match old.iter().position(|s| s.spec == want.path) {
                    Some(i) => old.remove(i),
                    None => {
                        let mut s = Slot::new(&want.path);
                        s.rx = Some(decode_async(
                            refs::resolve(&want.path),
                            rate,
                            s.name.clone(),
                        ));
                        s
                    }
                };
                self.refs.slots[k] = Some(s);
            }
        }
        // What the audio thread holds where (a song decoded or moved).
        for k in 0..SLOTS {
            let want = self.refs.slots[k]
                .as_ref()
                .filter(|s| s.song.is_some())
                .map(|s| s.spec.clone());
            let had = self.refs.engine[k].clone();
            if want != had {
                let clip = self.refs.slots[k]
                    .as_ref()
                    .and_then(|s| s.song.as_ref())
                    .map(|d| {
                        Box::new(RefClip {
                            l: d.l.clone(),
                            r: d.r.clone(),
                        })
                    });
                self.host.send(Cmd::Reference(k as u8, clip));
                self.refs.engine[k] = want;
                if let Some(s) = self.refs.slots[k].as_mut() {
                    s.gain_db = None;
                    s.region = None;
                }
            }
        }
        // Songs decoded.
        let mut said = Vec::new();
        for (k, slot) in self.refs.slots.iter_mut().enumerate() {
            let Some(s) = slot.as_mut() else {
                continue;
            };
            let got = match s.rx.as_ref().map(|rx| rx.try_recv()) {
                Some(Ok(r)) => Some(r),
                Some(Err(mpsc::TryRecvError::Disconnected)) => {
                    Some(Err("could not read it".into()))
                }
                _ => None,
            };
            let Some(got) = got else { continue };
            s.rx = None;
            match got {
                Ok(d) => {
                    said.push((
                        format!(
                            "Reference {} {} ({:.1} LUFS): REF in Mix or Ctrl+Alt+R for A/B",
                            k + 1,
                            s.name,
                            d.lufs
                        ),
                        false,
                    ));
                    // (The next tick hands it to the audio thread.)
                    s.song = Some(Arc::new(d));
                }
                Err(e) => {
                    said.push((format!("Reference {}: {e}", k + 1), true));
                    s.error = Some(e);
                }
            }
        }
        for (m, e) in said {
            self.message(&m, e);
        }
        // The slot heard.
        let n = list.len();
        if n > 0 && self.refs.active as usize >= n {
            self.refs.active = n as u8 - 1;
        }
        if self.refs.sent_active != Some(self.refs.active) {
            self.refs.sent_active = Some(self.refs.active);
            self.host.send(Cmd::RefSlot(self.refs.active));
        }
        if n == 0 && self.refs.on {
            self.refs.on = false;
            self.host.send(Cmd::RefListen(false));
        }
        // The loudness match and the loop regions.
        let lufs_i = self.lufs_i;
        if lufs_i > -70.0 && lufs_i.is_finite() {
            self.refs.mix = Some(lufs_i);
        }
        let target = self.refs.mix.unwrap_or(REF_DEFAULT_LUFS);
        for k in 0..SLOTS {
            let region = list.get(k).and_then(|r| r.region);
            let Some(s) = self.refs.slots[k].as_mut() else {
                continue;
            };
            let Some(d) = s.song.clone() else { continue };
            let g = (target - d.lufs).clamp(-40.0, 24.0);
            if s.gain_db.is_none_or(|x| (g - x).abs() > 0.1) {
                s.gain_db = Some(g);
                self.host.send(Cmd::RefGain(k as u8, 10f32.powf(g / 20.0)));
            }
            let fr = refs::region_frames(region, rate, d.l.len());
            if s.region != Some(fr) {
                s.region = Some(fr);
                self.host.send(Cmd::RefRegion(k as u8, fr));
            }
        }
        self.compare_tick(rate);
    }

    fn compare_tick(&mut self, rate: u32) {
        let k = self.refs.active as usize;
        let song = self.refs.slot(k).and_then(|s| s.song.clone());
        let key = self
            .project
            .references
            .get(k)
            .map(|r| (r.path.clone(), r.region));
        let at = match self
            .host
            .status
            .ref_at
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            f if f >= 0 && self.refs.on => Some(f as f64 / rate as f64),
            _ => None,
        };
        let Some(c) = self.refs.compare.as_mut() else {
            return;
        };
        c.mix.tick();
        // The reference's region measured on a thread of its own.
        if let Some((kk, rx)) = c.rx.as_ref() {
            if let Ok(side) = rx.try_recv() {
                c.side = Some((kk.clone(), side));
                c.rx = None;
            }
        }
        let have = c.side.as_ref().map(|(kk, _)| kk) == key.as_ref()
            || c.rx.as_ref().map(|(kk, _)| kk) == key.as_ref();
        if let (false, Some(key), Some(d)) = (have, key.clone(), song.clone()) {
            let (tx, rx) = mpsc::channel();
            let (l, r) = (d.l.clone(), d.r.clone());
            let fr = refs::region_frames(key.1, rate, l.len()).unwrap_or((0, l.len()));
            let _ = std::thread::Builder::new()
                .name("nirudaw-ref-measure".into())
                .spawn(move || {
                    let _ = tx.send(refs::measure(&l[fr.0..fr.1], &r[fr.0..fr.1], rate));
                });
            c.rx = Some((key, rx));
        }
        if c.sent.is_some_and(|t| t.elapsed() < COMPARE_EVERY) {
            return;
        }
        c.sent = Some(Instant::now());
        let current = |kk: &(String, Option<[f64; 2]>)| Some(kk) == key.as_ref();
        let data = CompareData {
            slot: k as u8,
            name: key
                .as_ref()
                .map(|k| refs::name_of(&k.0))
                .unwrap_or_default(),
            secs: song
                .as_ref()
                .map(|d| d.l.len() as f64 / rate as f64)
                .unwrap_or(0.0),
            region: key.as_ref().and_then(|k| k.1),
            overview: song
                .as_ref()
                .map(|d| d.overview.clone())
                .unwrap_or_default(),
            at,
            mix: c.mix.m.any().then(|| c.mix.m.side()),
            reference: c
                .side
                .as_ref()
                .filter(|(kk, _)| current(kk))
                .map(|(_, s)| s.clone()),
            measuring: c.rx.is_some(),
        };
        self.broadcast(&FromEngine::Compare { data });
    }
}

/// m:ss.s
fn clock(s: f64) -> String {
    let m = (s / 60.0).floor();
    format!("{}:{:04.1}", m as u64, s - m * 60.0)
}

fn decode_async(path: PathBuf, rate: u32, name: String) -> mpsc::Receiver<Result<Decoded, String>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("nirudaw-reference".into())
        .spawn(move || {
            let _ = tx.send(decode_reference(&path, rate, name));
        });
    rx
}

/// Decode a reference song at `rate` (the first 20 minutes) and measure
/// its integrated loudness.
pub(super) fn decode_reference(path: &Path, rate: u32, name: String) -> Result<Decoded, String> {
    if !path.is_file() {
        return Err(format!(
            "{name} is not there (moved, or not in this computer's library)"
        ));
    }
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
    let overview = refs::overview(&l, &r);
    Ok(Decoded {
        l: Arc::new(l),
        r: Arc::new(r),
        lufs,
        overview,
    })
}
