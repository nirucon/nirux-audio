//! The control thread's side of an engine: it keeps the audio thread's
//! slots and tracks in step with a project, compiles programs and drops
//! what comes back. `pair` makes the two halves; the `Rt` goes to the
//! audio thread (or stays here for offline rendering).
use super::media::Media;
use super::program::{compile, Resolve, BLOCK};
use super::queue::{queue, Rx, Tx};
use super::rt::{Back, Cmd, Event, Rt, Status, TrackRt, MAX_SLOTS, MAX_TRACKS};
use crate::model::Project;
use crate::plugins::Entry;
use niruaudio::shared::Shared;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct SlotInfo {
    pub idx: usize,
    pub entry: &'static Entry,
    pub shared: Arc<Shared>,
    pub latency: u32,
    /// The state text last loaded or read (to see real changes).
    pub state: String,
    /// The track (id, 0 for the master).
    pub track: u32,
    // 1.9.0 hw
    /// A hardware insert's link to the audio thread.
    pub hw: Option<Arc<crate::hwinsert::HwCtl>>,
    // 1.19 mix
    /// The slot has its MIX dry path (`Cmd::Dry`).
    pub dry: bool,
}

pub struct Host {
    pub rate: f32,
    tx: Tx<Cmd>,
    back: Rx<Back>,
    pub events: Rx<Event>,
    pub status: Arc<Status>,
    pub tracks: HashMap<u32, usize>,
    pub slots: HashMap<u32, SlotInfo>,
    pub media: HashMap<String, Arc<Media>>,
    pub dir: PathBuf,
    free_tracks: Vec<usize>,
    free_slots: Vec<usize>,
    serial: u64,
    /// Commands that did not fit (sent again by `flush`).
    pending: Vec<Cmd>,
    /// Stem renders: only this track (id) plays into the master
    /// (`Program::only`); applies from the next `sync`.
    pub only: Option<u32>,
    // 1.16 feel
    /// A/B: FEEL bypassed (B) in what plays now (never in renders).
    pub feel_b: bool,
    // 1.5.0 loop
    /// The last program's `Program::mix_delay`.
    pub mix_delay: usize,
    /// Automation being written by hand (`autowrite`): the old automation
    /// of these (track id, 0 = the master; target) does not play; applies
    /// from the next `sync`.
    pub held: Vec<(u32, crate::model::Target)>,
    /// MIDI controllers being written by hand: (track id, controller as
    /// in `CcLane::cc`); the clips' old values do not play.
    pub held_cc: Vec<(u32, u8)>,
    /// Plugins made ready for the project the next `sync` brings in (a
    /// setlist's next song, [`Host::stage`]): by slot id.
    staged: HashMap<u32, crate::setlist::Staged>,
    /// Retro capture rings the audio thread gave back (read, then
    /// dropped, by the control thread).
    pub retro_back: Vec<Box<super::rt::Retro>>,
    /// Low-latency recording (1.4.1): the armed tracks' effects that
    /// delay the sound (look-ahead, a reported latency) are left out of
    /// the program while this is on; the project keeps them, so saving,
    /// rendering and exporting never see the bypass. Applies from the
    /// next `sync`.
    pub low_latency: bool,
    /// What the last `sync` left out for it: (track id, slot id).
    pub ll_bypassed: Vec<(u32, u32)>,
    // 1.7.0 timing
    /// A plugin's latency changed after it was made (`Back::Latency`):
    /// the next `sync` compensates it. The control thread syncs at a
    /// safe point (stopped), offline renders start again with it.
    pub latency_moved: bool,
    /// Latencies to count for slots (by id) from the start instead of
    /// what a new instance reports before its first block (an offline
    /// render that started again once they were known).
    pub known_latency: HashMap<u32, u32>,
    // 1.9.0 hw
    /// What the control thread found for each hardware insert (by slot
    /// id) on the device: on or off, the latency it reports. Applied at
    /// the next `sync`; an insert not here is off.
    pub hw_env: HashMap<u32, crate::hwinsert::HwRun>,
    /// A real-time render's buffers the audio thread gave back.
    pub captured: Option<Box<super::rt::Capture>>,
    // 1.10.1
    /// Reads the clips' files ahead of the playhead (`prefetch`).
    pub prefetch: Arc<super::prefetch::Prefetch>,
}

pub fn pair(rate: f32, midi: Option<niruio::midi::MidiReader>) -> (Host, Rt) {
    let (tx, cmds) = queue::<Cmd>(4096);
    let (back_tx, back) = queue::<Back>(4096);
    let (ev_tx, events) = queue::<Event>(16384);
    let status = Status::new();
    let rt = Rt::new(rate, cmds, back_tx, ev_tx, status.clone(), midi);
    let prefetch = super::prefetch::Prefetch::start(rate, status.clone());
    (
        Host {
            rate,
            tx,
            back,
            events,
            status,
            tracks: HashMap::new(),
            slots: HashMap::new(),
            media: HashMap::new(),
            dir: PathBuf::new(),
            free_tracks: (0..MAX_TRACKS).rev().collect(),
            free_slots: (0..MAX_SLOTS).rev().collect(),
            serial: 0,
            pending: Vec::new(),
            only: None,
            feel_b: false,
            mix_delay: 0,
            held: Vec::new(),
            held_cc: Vec::new(),
            staged: HashMap::new(),
            retro_back: Vec::new(),
            low_latency: false,
            ll_bypassed: Vec::new(),
            latency_moved: false,
            known_latency: HashMap::new(),
            hw_env: HashMap::new(),
            captured: None,
            prefetch,
        },
        rt,
    )
}

struct Resolver<'a> {
    host: &'a mut Host,
    /// 1.17 load: told of each audio file opened.
    on: &'a mut dyn FnMut(LoadStep),
    opened: usize,
}

/// 1.17 load: a step of a project's load, for the LOADING overlay.
#[derive(Clone, Copy, Debug)]
pub enum LoadStep<'a> {
    /// Plugin `done` of `total` is being made or given its state.
    Plugin {
        done: usize,
        total: usize,
        name: &'a str,
    },
    /// `done` audio files opened (the total comes with the last).
    Audio { done: usize, total: usize },
}

impl Resolve for Resolver<'_> {
    fn track_rt(&mut self, id: u32) -> Option<usize> {
        self.host.tracks.get(&id).copied()
    }
    fn slot_rt(&mut self, id: u32) -> Option<usize> {
        self.host.slots.get(&id).map(|s| s.idx)
    }
    fn param(&mut self, slot: u32, key: &str) -> Option<usize> {
        self.host.slots.get(&slot).and_then(|s| s.entry.param(key))
    }
    fn latency(&mut self, slot: u32) -> u32 {
        self.host.slots.get(&slot).map(|s| s.latency).unwrap_or(0)
    }
    fn only(&self) -> Option<u32> {
        self.host.only
    }
    fn feel_b(&self) -> bool {
        self.host.feel_b
    }
    fn media(&mut self, file: &str) -> Option<Arc<Media>> {
        if let Some(m) = self.host.media.get(file) {
            return Some(m.clone());
        }
        self.opened += 1;
        (self.on)(LoadStep::Audio {
            done: self.opened,
            total: 0,
        });
        let m = Arc::new(Media::open(&self.host.dir.join(file)).ok()?);
        self.host.media.insert(file.to_string(), m.clone());
        Some(m)
    }
}

impl Host {
    pub fn send(&mut self, c: Cmd) {
        self.flush();
        if let Err(c) = self.tx.push(c) {
            self.pending.push(c);
        }
    }

    /// Send what did not fit before.
    pub fn flush(&mut self) {
        while !self.pending.is_empty() {
            let c = self.pending.remove(0);
            if let Err(c) = self.tx.push(c) {
                self.pending.insert(0, c);
                break;
            }
        }
    }

    /// Drop what the audio thread gave back; recordings come back to the
    /// caller.
    pub fn collect(&mut self) -> Vec<Box<super::rt::RecordSet>> {
        let mut recs = Vec::new();
        while let Some(b) = self.back.pop() {
            match b {
                Back::Record(r) => recs.push(r),
                Back::Retro(r) => self.retro_back.push(r),
                // 1.7.0 timing
                Back::Latency(idx, l, who) => {
                    if let Some(info) = self
                        .slots
                        .values_mut()
                        .find(|s| s.idx == idx && Arc::as_ptr(&s.shared) as usize == who)
                    {
                        if info.latency != l {
                            info.latency = l;
                            self.latency_moved = true;
                        }
                    }
                }
                // 1.9.0 hw
                Back::Capture(c) => self.captured = Some(c),
                other => drop(other),
            }
        }
        recs
    }

    /// Make the engine play `p` (folder `dir`): new slots and tracks are
    /// created, removed ones dropped, changed plugin states loaded, and a
    /// new program sent. Returns the program's serial.
    /// Leave out the automation being written by hand (`held`, `held_cc`).
    fn hold(&self, prog: &mut super::program::Program) {
        use super::program::PTarget;
        use crate::model::{Target, CC_PITCHBEND, CC_PRESSURE};
        if self.held.is_empty() && self.held_cc.is_empty() {
            return;
        }
        let ptarget = |t: &Target| -> Option<PTarget> {
            Some(match t {
                Target::Volume => PTarget::Volume,
                Target::Pan => PTarget::Pan,
                Target::Send(k) => PTarget::Send(*k),
                Target::Param(slot, key) => {
                    let s = self.slots.get(slot)?;
                    PTarget::Param(s.idx, s.entry.param(key)?)
                }
            })
        };
        let drop_for = |id: u32| -> Vec<PTarget> {
            self.held
                .iter()
                .filter(|(t, _)| *t == id)
                .filter_map(|(_, x)| ptarget(x))
                .collect()
        };
        let master = drop_for(0);
        prog.master_lanes.retain(|l| !master.contains(&l.target));
        for t in prog.tracks.iter_mut() {
            let gone = drop_for(t.id);
            if !gone.is_empty() {
                t.lanes.retain(|l| !gone.contains(&l.target));
            }
            let ccs: Vec<u8> = self
                .held_cc
                .iter()
                .filter(|(id, _)| *id == t.id)
                .map(|x| x.1)
                .collect();
            if !ccs.is_empty() {
                t.midi.retain(|(_, m)| {
                    let cc = match m[0] & 0xf0 {
                        0xb0 => m[1],
                        0xe0 => CC_PITCHBEND,
                        0xd0 => CC_PRESSURE,
                        _ => return true,
                    };
                    !ccs.contains(&cc)
                });
            }
        }
    }

    /// The next `sync` (of `pre.project` in `pre.dir`) takes these ready
    /// plugins and mapped files instead of making them: the song change
    /// costs the control thread nothing.
    pub fn stage(&mut self, pre: crate::setlist::Preloaded) {
        self.dir = pre.dir;
        self.media = pre.media;
        self.staged = pre.slots;
    }

    /// Low-latency recording: `p` with the armed tracks' delaying
    /// effects bypassed (None: nothing to leave out). Fills `ll_bypassed`.
    fn low_latency_view(&mut self, p: &Project) -> Option<Project> {
        self.ll_bypassed.clear();
        if !self.low_latency {
            return None;
        }
        let mut q: Option<Project> = None;
        for (i, t) in p.tracks.iter().enumerate() {
            if !t.arm || t.frozen.is_some() || t.kind == crate::model::TrackKind::Bus {
                continue;
            }
            let ids: Vec<u32> =
                t.fx.iter()
                    .filter(|s| !s.bypass)
                    .filter(|s| !crate::plugins::find(&s.plugin).is_some_and(|e| e.note_output))
                    .filter(|s| self.slots.get(&s.id).is_some_and(|i| i.latency > 0))
                    .map(|s| s.id)
                    .collect();
            if ids.is_empty() {
                continue;
            }
            let q = q.get_or_insert_with(|| p.clone());
            let tr = Arc::make_mut(&mut q.tracks[i]);
            for s in tr.fx.iter_mut().filter(|s| ids.contains(&s.id)) {
                s.bypass = true;
            }
            self.ll_bypassed.extend(ids.iter().map(|&s| (t.id, s)));
        }
        q
    }

    pub fn sync(&mut self, p: &Project, dir: &Path) -> u64 {
        self.sync_with(p, dir, &mut |_| {})
    }

    /// `sync`, telling `on` what it is loading (1.17: a project's open).
    pub fn sync_with(&mut self, p: &Project, dir: &Path, on: &mut dyn FnMut(LoadStep)) -> u64 {
        if self.dir != dir {
            self.dir = dir.to_path_buf();
            self.media.clear();
        }
        // Tracks.
        let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
        for id in &ids {
            if !self.tracks.contains_key(id) {
                if let Some(i) = self.free_tracks.pop() {
                    self.tracks.insert(*id, i);
                    let unit = (i % 99) as u32 + 1;
                    self.send(Cmd::Track(i, TrackRt::new(self.rate, unit)));
                }
            }
        }
        let gone: Vec<u32> = self
            .tracks
            .keys()
            .copied()
            .filter(|id| !ids.contains(id))
            .collect();
        // Slots.
        let mut want: Vec<(u32, u32, &crate::model::Slot)> = Vec::new();
        for t in &p.tracks {
            for s in t.slots() {
                want.push((t.id, s.id, s));
            }
        }
        for s in &p.master.fx {
            want.push((0, s.id, s));
        }
        let total = want.len();
        for (k, (track, id, s)) in want.iter().enumerate() {
            on(LoadStep::Plugin {
                done: k,
                total,
                name: crate::plugins::find(&s.plugin).map_or(s.plugin.as_str(), |e| e.name),
            });
            // A plugin made ready on the preload thread replaces whatever
            // ran under this id (a fresh instance, its samples read).
            if let Some(st) = self
                .staged
                .remove(id)
                .filter(|st| st.plugin == s.plugin && st.state == s.state)
            {
                if let (Some(entry), Some(idx)) = (
                    crate::plugins::find(&s.plugin),
                    self.slots
                        .remove(id)
                        .map(|old| old.idx)
                        .or_else(|| self.free_slots.pop()),
                ) {
                    let shared = st.slot.shared().clone();
                    let hw = st.slot.hw_ctl();
                    let latency = self
                        .known_latency
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| st.slot.latency());
                    let state = if s.state.is_empty() {
                        entry.save(&shared)
                    } else {
                        s.state.clone()
                    };
                    self.send(Cmd::Slot(idx, st.slot));
                    self.slots.insert(
                        *id,
                        SlotInfo {
                            idx,
                            entry,
                            shared,
                            latency,
                            state,
                            track: *track,
                            hw,
                            dry: false,
                        },
                    );
                    continue;
                }
            }
            match self.slots.get_mut(id) {
                Some(info) if info.entry.slug == s.plugin => {
                    if !s.state.is_empty() && s.state != info.state {
                        info.entry.load(&info.shared, &s.state);
                        info.state = s.state.clone();
                    }
                    info.track = *track;
                }
                _ => {
                    let Some(entry) = crate::plugins::find(&s.plugin) else {
                        continue;
                    };
                    let Some(idx) = self
                        .slots
                        .remove(id)
                        .map(|old| old.idx)
                        .or_else(|| self.free_slots.pop())
                    else {
                        continue;
                    };
                    let slot = entry.instantiate(&s.state, self.rate, BLOCK);
                    let shared = slot.shared().clone();
                    let hw = slot.hw_ctl();
                    let latency = self
                        .known_latency
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| slot.latency());
                    let state = if s.state.is_empty() {
                        entry.save(&shared)
                    } else {
                        s.state.clone()
                    };
                    self.send(Cmd::Slot(idx, slot));
                    self.slots.insert(
                        *id,
                        SlotInfo {
                            idx,
                            entry,
                            shared,
                            latency,
                            state,
                            track: *track,
                            hw,
                            dry: false,
                        },
                    );
                }
            }
        }
        // 1.9.0 hw: the hardware inserts' settings, on or off and their
        // latency (before the compile, which counts it).
        for (_, id, s) in &want {
            if s.plugin != crate::hwinsert::SLUG {
                continue;
            }
            let run = self.hw_env.get(id).copied().unwrap_or_default();
            if let Some(info) = self.slots.get_mut(id) {
                if let Some(ctl) = info.hw.as_ref() {
                    let h = crate::hwinsert::HwInsert::parse(&s.state);
                    ctl.apply(&h, run.enabled, run.latency);
                    info.latency = if run.enabled { run.latency } else { 0 };
                }
            }
        }
        // 1.19 mix: a dry path for each insert whose MIX is below 100 %
        // (made here, never on the audio thread), none for the others.
        let dry: Vec<(usize, bool)> = want
            .iter()
            .filter_map(|(_, id, _)| {
                let on = p.fx_mix_of(*id) < 1.0;
                let info = self.slots.get_mut(id)?;
                (info.dry != on && info.hw.is_none()).then(|| {
                    info.dry = on;
                    (info.idx, on)
                })
            })
            .collect();
        for (idx, on) in dry {
            self.send(Cmd::Dry(idx, on.then(crate::plugins::DryLine::new)));
        }
        let gone_slots: Vec<u32> = self
            .slots
            .keys()
            .copied()
            .filter(|id| !want.iter().any(|w| w.1 == *id))
            .collect();
        // Ready plugins this project did not want after all.
        self.staged.clear();
        self.serial += 1;
        let serial = self.serial;
        let lowlat = self.low_latency_view(p);
        let mut prog = compile(
            lowlat.as_ref().unwrap_or(p),
            self.rate,
            serial,
            &mut Resolver {
                host: self,
                on: &mut *on,
                opened: 0,
            },
        );
        prog.only = self.only;
        self.mix_delay = prog.mix_delay;
        self.hold(&mut prog);
        let spans = prog
            .tracks
            .iter()
            .flat_map(|t| t.audio.iter())
            .map(|c| super::prefetch::Span {
                start: c.start,
                frames: c.frames,
                src: c.src,
                media: c.media.clone(),
            })
            .collect();
        self.prefetch.set(spans, prog.looping);
        self.send(Cmd::Program(Box::new(prog)));
        for id in gone {
            if let Some(i) = self.tracks.remove(&id) {
                self.send(Cmd::DropTrack(i));
                self.free_tracks.push(i);
            }
        }
        for id in gone_slots {
            if let Some(s) = self.slots.remove(&id) {
                self.send(Cmd::DropSlot(s.idx));
                self.free_slots.push(s.idx);
            }
        }
        // Media nothing refers to any more is unmapped.
        let used: Vec<String> = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter_map(|c| c.audio().map(|a| a.file.clone()))
            .collect();
        self.media.retain(|k, _| used.contains(k));
        serial
    }

    /// The plugin states that changed since they were last read: (slot id,
    /// new state). Cheap for plugins that did not change.
    pub fn changed_states(&mut self) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        for (id, s) in self.slots.iter_mut() {
            let now = s.entry.save(&s.shared);
            if now != s.state {
                s.state = now.clone();
                out.push((*id, now));
            }
        }
        out
    }

    // 1.7.0 timing
    /// Every slot's latency as last known (by slot id).
    pub fn latencies(&self) -> HashMap<u32, u32> {
        self.slots.iter().map(|(id, s)| (*id, s.latency)).collect()
    }

    /// Whether the audio thread runs program `serial` (or a newer one).
    pub fn running(&self, serial: u64) -> bool {
        self.status
            .program
            .load(std::sync::atomic::Ordering::Acquire)
            >= serial
    }
}

/// Render `p` offline from `from` (samples) for `frames`, in blocks of
/// `block`: (main left, main right). A fresh engine with its own plugin
/// instances; the transport plays from the start.
pub fn render(
    p: &Project,
    dir: &Path,
    rate: f32,
    from: i64,
    frames: usize,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    render_with(p, dir, rate, from, frames, block, |_| {})
}

/// `render` with the host set up by `prep` first (tests).
pub fn render_with(
    p: &Project,
    dir: &Path,
    rate: f32,
    from: i64,
    frames: usize,
    block: usize,
    prep: impl FnMut(&mut Host),
) -> (Vec<f32>, Vec<f32>) {
    render_threads(p, dir, rate, from, frames, block, 0, prep)
}

// 1.7.0 timing
/// How many times an offline render starts again because a plugin's
/// latency changed in its first blocks (`Host::known_latency`).
pub const RENDER_RETRIES: usize = 3;

/// `render_with` with `workers` worker threads processing the tracks
/// (tests: the result is the same as with none).
#[allow(clippy::too_many_arguments)]
pub fn render_threads(
    p: &Project,
    dir: &Path,
    rate: f32,
    from: i64,
    frames: usize,
    block: usize,
    workers: usize,
    mut prep: impl FnMut(&mut Host),
) -> (Vec<f32>, Vec<f32>) {
    let mut known = HashMap::new();
    let mut attempt = 0;
    loop {
        let (mut host, mut rt) = pair(rate, None);
        rt.set_pool(super::pool::Pool::new(workers, 0), true);
        prep(&mut host);
        host.known_latency = std::mem::take(&mut known);
        rt.offline = true;
        host.sync(p, dir);
        host.send(Cmd::Locate(from));
        host.send(Cmd::Play);
        // The output is late by the mix delay (the limiter's look-ahead,
        // 1.7.0: and the plugin latency compensated): render that much
        // more and drop it from the front.
        let lat = host.mix_delay.max(rt.latency());
        let total = frames + lat;
        let mut l = vec![0.0f32; total];
        let mut r = vec![0.0f32; total];
        let mut cl = vec![0.0f32; block];
        let mut cr = vec![0.0f32; block];
        let mut at = 0;
        let mut again = false;
        while at < total {
            let n = block.min(total - at);
            rt.process(
                &[],
                [
                    &mut l[at..at + n],
                    &mut r[at..at + n],
                    &mut cl[..n],
                    &mut cr[..n],
                ],
            );
            host.collect();
            at += n;
            // 1.7.0 timing: a plugin's latency came out other than it
            // said when it was made: start again, compensating it from
            // the first sample (offline renders are exact).
            if host.latency_moved && attempt < RENDER_RETRIES {
                again = true;
                break;
            }
        }
        if again {
            attempt += 1;
            known = host.latencies();
            continue;
        }
        l.drain(..lat);
        r.drain(..lat);
        assert!(
            workers == 0
                || rt
                    .status
                    .dsp_workers
                    .load(std::sync::atomic::Ordering::Relaxed)
                    > 0,
            "the workers were not used"
        );
        return (l, r);
    }
}
