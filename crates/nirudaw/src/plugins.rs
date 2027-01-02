//! Every nirux-audio plugin, hosted in this process through the kit's
//! `Plugin` trait and `Instance` (the same code path the CLAP and VST3
//! wrappers use). A `Slot` is one running plugin behind a trait object so
//! the engine can keep instruments and effects of every type in one list.
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{
    editor_spec, load_state, new_shared, save_state, Instance, Note, Plugin, PluginKind, Transport,
};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// One plugin instance, activated, ready for the audio thread.
pub trait Slot: Send {
    fn entry(&self) -> &'static Entry;
    fn shared(&self) -> &Arc<Shared>;
    /// Process `n` frames in place in `l`, `r` (an instrument writes its
    /// sound there; instruments with an audio input read it first).
    /// `events` are (offset, parameter, plain value) sorted by offset.
    /// Real time: no allocation.
    fn process(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[Note],
        transport: Transport,
        events: &[(usize, usize, f32)],
    );
    /// The notes a note generator sent in the last `process` (offsets in
    /// that block).
    fn out_notes(&self) -> &[Note];
    fn reset(&mut self);
    fn latency(&self) -> u32;
    fn tail(&self) -> u32;
    /// Whether the plugin had sound in its last block.
    fn sounding(&self) -> bool;
    /// For a whole chain that may skip a slice (`rt::chain_sleeps`): true
    /// when the plugin sleeps and would skip a silent slice with no notes
    /// or events now (the skip is counted towards its next wake check).
    fn doze(&mut self, playing: bool) -> bool;
    /// 1.16.0: whether the plugin sleeps (skips silent blocks).
    fn asleep(&self) -> bool {
        false
    }
    /// 1.16.0: run the next block even if it sleeps (`rt::prewake`: its
    /// track's clip or notes start soon, and a sleeping plugin's first
    /// block is cold). Real time: one store.
    fn warm(&self) {}
    // 1.6.1 route
    /// `process` with a sidechain key (1.6.1): `key` is what the plugin
    /// hears on its key input (None: nothing, it keys from its own
    /// input). `delay` lines the key up with the track's sound: above 0
    /// the key is delayed by that many frames, below 0 the track's sound
    /// is (before the plugin; the engine counts that as latency).
    /// Plugins without a key input ignore both.
    #[allow(clippy::too_many_arguments)]
    fn process_keyed(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        key: Option<(&[f32], &[f32])>,
        delay: i32,
        notes: &[Note],
        transport: Transport,
        events: &[(usize, usize, f32)],
    ) {
        let _ = (key, delay);
        self.process(l, r, notes, transport, events);
    }
    // 1.9.0 hw
    /// A hardware insert (`crate::hwinsert`): the audio thread gives it
    /// the device inputs and copies its sends out. None for plugins.
    fn hw(&mut self) -> Option<&mut crate::hwinsert::HwSlot> {
        None
    }
    /// A hardware insert's link to the control thread.
    fn hw_ctl(&self) -> Option<Arc<crate::hwinsert::HwCtl>> {
        None
    }
    // 1.16 drums2
    /// The extra outputs it has (`Plugin::aux_outputs`).
    fn aux_count(&self) -> usize {
        0
    }
    /// The slice the next `process` is (`Slot::aux`).
    fn aux_slice(&mut self, slice: u64) {
        let _ = slice;
    }
    /// Extra output `k` of its last `process`, when that was slice
    /// `slice` (it slept or was not called: None, silence). Real time.
    fn aux(&self, k: usize, slice: u64) -> Option<(&[f32], &[f32])> {
        let _ = (k, slice);
        None
    }
    // 1.19 mix
    /// The insert's MIX dry path (`DryLine`), when it has one.
    fn dry(&mut self) -> Option<&mut DryLine> {
        None
    }
    /// Put in (or take out, None) the MIX dry path; the old one comes
    /// back (a slot without one gives `d` back). Real time: no
    /// allocation or free here (the caller sends the old one home).
    fn set_dry(&mut self, d: Option<Box<DryLine>>) -> Option<Box<DryLine>> {
        d
    }
}

// 1.19 mix
/// The longest plugin latency MIX keeps its dry path aligned with
/// (longer ones are aligned to this much, as PDC is).
pub const DRY_MAX: usize = crate::engine::rt::MAX_DELAY;
/// The dry path's ring: room for the longest latency and a block.
const DRY_LEN: usize = 2 * DRY_MAX;

/// 1.19 mix: an insert's MIX knob below 100 %: the input before the
/// plugin, delayed by the plugin's latency, blended with what the plugin
/// gives back, so the two stay phase aligned. Made on the control
/// thread (`Cmd::Dry`); the audio thread never allocates.
pub struct DryLine {
    l: Vec<f32>,
    r: Vec<f32>,
    /// Where the next input frame goes, and where this block's went.
    w: usize,
    start: usize,
    /// The wet share heard now (it glides to the knob over a block).
    cur: f32,
}

impl DryLine {
    pub fn new() -> Box<DryLine> {
        Box::new(DryLine {
            l: vec![0.0; DRY_LEN],
            r: vec![0.0; DRY_LEN],
            w: 0,
            start: 0,
            cur: 1.0,
        })
    }

    /// Whether the knob at `mix` needs the blend this block (below 100 %,
    /// or still gliding up to it).
    #[inline]
    pub fn active(&self, mix: f32) -> bool {
        mix < 1.0 || self.cur < 1.0
    }

    /// Before the plugin: keep its input.
    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        let n = l.len().min(r.len()).min(DRY_LEN);
        self.start = self.w;
        let first = n.min(DRY_LEN - self.w);
        self.l[self.w..self.w + first].copy_from_slice(&l[..first]);
        self.r[self.w..self.w + first].copy_from_slice(&r[..first]);
        if first < n {
            self.l[..n - first].copy_from_slice(&l[first..n]);
            self.r[..n - first].copy_from_slice(&r[first..n]);
        }
        self.w = (self.w + n) % DRY_LEN;
    }

    /// After the plugin: `l`, `r` (what it gave back) become `mix` of it
    /// and the rest of its input `lat` frames ago (equal gain, the way a
    /// plugin's own mix knob blends).
    pub fn blend(&mut self, l: &mut [f32], r: &mut [f32], lat: usize, mix: f32) {
        let n = l.len().min(r.len()).min(DRY_LEN);
        if n == 0 {
            return;
        }
        let lat = lat.min(DRY_MAX);
        let target = mix.clamp(0.0, 1.0);
        let step = (target - self.cur) / n as f32;
        let mut g = self.cur;
        let mut rd = (self.start + DRY_LEN - lat) % DRY_LEN;
        for k in 0..n {
            g += step;
            let (dl, dr) = (self.l[rd], self.r[rd]);
            l[k] = dl + g * (l[k] - dl);
            r[k] = dr + g * (r[k] - dr);
            rd += 1;
            if rd == DRY_LEN {
                rd = 0;
            }
        }
        self.cur = target;
    }
}

/// 1.16 drums2: the most extra outputs NIRUDAW takes from a plugin.
pub const MAX_AUX: usize = 32;

// 1.6.1 route
/// The most a key or a keyed track's sound is delayed to line them up.
pub const KEY_DELAY: usize = 8192;

/// A keyed plugin's delay lines (`Slot::process_keyed`), made with the
/// slot so the audio thread never allocates.
struct KeyRing {
    /// The key's delay line and the track sound's.
    kl: Vec<f32>,
    kr: Vec<f32>,
    il: Vec<f32>,
    ir: Vec<f32>,
    pos: usize,
    /// The key as the plugin gets it (one block).
    al: Vec<f32>,
    ar: Vec<f32>,
}

impl KeyRing {
    fn new(max_block: usize) -> Box<KeyRing> {
        Box::new(KeyRing {
            kl: vec![0.0; KEY_DELAY],
            kr: vec![0.0; KEY_DELAY],
            il: vec![0.0; KEY_DELAY],
            ir: vec![0.0; KEY_DELAY],
            pos: 0,
            al: vec![0.0; max_block.max(1)],
            ar: vec![0.0; max_block.max(1)],
        })
    }
}

/// A sleeping plugin is still called every this many blocks, so that an
/// edit in its editor that makes sound (a noise level, a frozen reverb) is
/// heard within about a quarter of a second.
const SLEEP_CHECK: u32 = 24;
/// Stopped, with no parameter or text change since it fell asleep, a
/// sleeping plugin is only checked this often (about 2.5 s at 512
/// frames): an edit in its editor moves its generation and brings the
/// check back to `SLEEP_CHECK`.
const SLEEP_DEEP: u32 = 240;
/// 1.15.1 perf: each plugin's wake checks come at its own offset
/// (`SlotImpl::phase`): plugins that fall asleep in the same block (the
/// transport stops, a song part where the guitars rest) were all checked
/// in the same later block, every `SLEEP_CHECK` blocks, and three
/// sleeping NIRURIGs turned a 35 % block into a 65 % one. Consecutive
/// slots are this many blocks apart.
const SLEEP_STAGGER: u32 = 7;
static SLOT_PHASE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct SlotImpl<P: Plugin> {
    inst: Instance<P>,
    entry: &'static Entry,
    sounding: bool,
    /// The plugin said it is silent (input and output for two seconds, no
    /// sound of its own): it is not called while nothing reaches it, like
    /// a CLAP plugin a host lets sleep. Never in an offline render.
    asleep: bool,
    slept: u32,
    /// 1.15.1: where its wake checks fall (`SLEEP_STAGGER`).
    phase: u32,
    /// 1.15.1: the transport played when it was last checked asleep.
    slept_playing: bool,
    /// The parameters' and texts' generation when it fell asleep.
    slept_gen: u64,
    /// Set by the plugin's `Shared::wake` (a preview starts).
    wake: Arc<AtomicBool>,
    // 1.6.1 route
    /// Plugins with a key input: the delay lines that line a key up.
    ring: Option<Box<KeyRing>>,
    // 1.16 drums2
    /// Its extra outputs (left, right of each, `max_block` frames), and
    /// the slice they hold (`Slot::aux`): the next one and the written.
    auxb: Vec<[Vec<f32>; 2]>,
    aux_next: u64,
    aux_done: u64,
    // 1.19 mix
    /// The MIX knob's dry path (None: at 100 %, nothing to do).
    dry: Option<Box<DryLine>>,
}

impl<P: Plugin> SlotImpl<P> {
    fn edit_gen(&self) -> u64 {
        let sh = &self.inst.shared;
        sh.generation()
            .wrapping_add(sh.strings_gen.load(Ordering::Relaxed) << 32)
    }

    /// Blocks a sleeping plugin skips before it is checked again.
    ///
    /// 1.15.1 perf: an effect (no instrument, no notes out) that fell
    /// asleep while playing is checked as seldom as a stopped one while
    /// it keeps playing and nothing was edited: it only makes sound from
    /// its input, an edit or an automation event, and all three wake it
    /// anyway. Each check of a cold NIRURIG cost a quarter of a 128-frame
    /// block, every 24 blocks per sleeping rig.
    fn sleep_limit(&self, playing: bool) -> u32 {
        let calm = self.edit_gen() == self.slept_gen;
        let effect = !self.entry.instrument() && !self.entry.note_output;
        if calm && (!playing || (effect && self.slept_playing)) {
            SLEEP_DEEP
        } else {
            SLEEP_CHECK
        }
    }
}

impl<P: Plugin> SlotImpl<P> {
    /// `Slot::process` with key pointers `sc` (empty: none) of `l.len()`
    /// frames; `may_sleep`: a sleeping plugin may skip a silent block.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        sc: &[*const f32],
        may_sleep: bool,
        notes: &[Note],
        transport: Transport,
        events: &[(usize, usize, f32)],
    ) {
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        if may_sleep
            && self.asleep
            && !transport.offline
            && notes.is_empty()
            && events.is_empty()
            && !self.wake.load(Ordering::Relaxed)
            && self.slept < self.sleep_limit(transport.playing)
            && l[..n].iter().chain(r[..n].iter()).all(|x| *x == 0.0)
        {
            self.slept += 1;
            return;
        }
        self.slept = 0;
        self.wake.store(false, Ordering::Relaxed);
        let (pl, pr) = (l.as_mut_ptr(), r.as_mut_ptr());
        let mut ev = events.iter().copied();
        // 1.16 drums2: the extra outputs into `auxb` (no allocation).
        let mut aux_p = [[std::ptr::null_mut::<f32>(); 2]; MAX_AUX];
        let na = self.auxb.len().min(MAX_AUX);
        let aux_ok = self.auxb.iter().all(|b| b[0].len() >= n);
        if aux_ok {
            for (k, b) in self.auxb.iter_mut().enumerate().take(na) {
                let [a, c] = b;
                aux_p[k] = [a.as_mut_ptr(), c.as_mut_ptr()];
            }
        }
        let aux_out: &[[*mut f32; 2]] = if aux_ok { &aux_p[..na] } else { &[] };
        // SAFETY: input and output alias the same two buffers of `n`
        // frames, which `process_full` allows (it copies the input first);
        // each extra output is its own buffer of at least `n` frames.
        let status = unsafe {
            self.inst.process_full(
                &[pl as *const f32, pr as *const f32],
                &[pl, pr],
                notes,
                aux_out,
                sc,
                n,
                transport,
                &mut ev,
            )
        };
        self.sounding = status == niruaudio::plugin::Status::Sound;
        if aux_ok && na > 0 {
            self.aux_done = self.aux_next;
        }
        let was = self.asleep;
        self.asleep = !self.sounding;
        if self.asleep {
            self.slept_gen = self.edit_gen();
            self.slept_playing = transport.playing;
            if !was {
                // Its own offset: the first check comes a little early,
                // and every check after keeps the same distance to the
                // other plugins' checks.
                self.slept = self.phase % SLEEP_CHECK;
            }
        }
    }
}

impl<P: Plugin> Slot for SlotImpl<P> {
    fn entry(&self) -> &'static Entry {
        self.entry
    }
    fn shared(&self) -> &Arc<Shared> {
        &self.inst.shared
    }
    fn process(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[Note],
        transport: Transport,
        events: &[(usize, usize, f32)],
    ) {
        self.run(l, r, &[], true, notes, transport, events);
    }
    fn process_keyed(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        key: Option<(&[f32], &[f32])>,
        delay: i32,
        notes: &[Note],
        transport: Transport,
        events: &[(usize, usize, f32)],
    ) {
        let n = l.len().min(r.len());
        if n == 0 || self.ring.is_none() || (key.is_none() && delay == 0) {
            self.process(l, r, notes, transport, events);
            return;
        }
        let Some(ring) = self.ring.as_deref_mut() else {
            return;
        };
        let n = n.min(ring.al.len());
        let d = (delay.unsigned_abs() as usize).min(KEY_DELAY - 1);
        let mut keyed = false;
        if let Some((a, b)) = key.filter(|(a, b)| a.len() >= n && b.len() >= n) {
            if delay > 0 {
                let mut w = ring.pos;
                for k in 0..n {
                    let rd = (w + KEY_DELAY - d) % KEY_DELAY;
                    ring.kl[w] = a[k];
                    ring.kr[w] = b[k];
                    ring.al[k] = ring.kl[rd];
                    ring.ar[k] = ring.kr[rd];
                    w = (w + 1) % KEY_DELAY;
                }
            } else {
                ring.al[..n].copy_from_slice(&a[..n]);
                ring.ar[..n].copy_from_slice(&b[..n]);
            }
            keyed = true;
        }
        if delay < 0 {
            let mut w = ring.pos;
            for k in 0..n {
                let rd = (w + KEY_DELAY - d) % KEY_DELAY;
                ring.il[w] = l[k];
                ring.ir[w] = r[k];
                l[k] = ring.il[rd];
                r[k] = ring.ir[rd];
                w = (w + 1) % KEY_DELAY;
            }
        }
        if delay != 0 {
            ring.pos = (ring.pos + n) % KEY_DELAY;
        }
        let kp: [*const f32; 2] = [ring.al.as_ptr(), ring.ar.as_ptr()];
        let sc: &[*const f32] = if keyed { &kp } else { &[] };
        // A delay line may still hold sound: such a plugin always runs.
        // The key buffers live in `self.ring`, which `run` does not touch.
        self.run(
            &mut l[..n],
            &mut r[..n],
            sc,
            delay == 0,
            notes,
            transport,
            events,
        );
    }
    fn out_notes(&self) -> &[Note] {
        &self.inst.out_notes
    }
    fn aux_count(&self) -> usize {
        self.auxb.len()
    }
    fn aux_slice(&mut self, slice: u64) {
        self.aux_next = slice;
    }
    fn aux(&self, k: usize, slice: u64) -> Option<(&[f32], &[f32])> {
        let b = self.auxb.get(k)?;
        (slice != 0 && self.aux_done == slice).then(|| (b[0].as_slice(), b[1].as_slice()))
    }
    fn reset(&mut self) {
        self.asleep = false;
        self.inst.reset();
    }
    fn latency(&self) -> u32 {
        self.inst.plugin.as_ref().map(|p| p.latency()).unwrap_or(0)
    }
    fn tail(&self) -> u32 {
        self.inst
            .plugin
            .as_ref()
            .map(|p| p.tail_samples())
            .unwrap_or(0)
    }
    fn doze(&mut self, playing: bool) -> bool {
        if self.asleep
            && !self.wake.load(Ordering::Relaxed)
            && self.slept < self.sleep_limit(playing)
        {
            self.slept += 1;
            true
        } else {
            false
        }
    }
    fn sounding(&self) -> bool {
        self.sounding
    }
    fn asleep(&self) -> bool {
        self.asleep
    }
    fn warm(&self) {
        // The same flag a preview sets: the next block runs, and the
        // plugin goes on sleeping if it stays silent.
        self.wake.store(true, Ordering::Relaxed);
    }
    fn dry(&mut self) -> Option<&mut DryLine> {
        self.dry.as_deref_mut()
    }
    fn set_dry(&mut self, d: Option<Box<DryLine>>) -> Option<Box<DryLine>> {
        std::mem::replace(&mut self.dry, d)
    }
}

/// A plugin NIRUDAW knows.
pub struct Entry {
    pub slug: &'static str,
    /// The name as the suite writes it ("NIRU 4T DARKNESS").
    pub name: &'static str,
    pub kind: PluginKind,
    /// A note generator (NIRUOMEN): its notes feed the track's instrument.
    pub note_output: bool,
    /// Takes notes and controllers (instruments, generators, effects with
    /// hardware knobs).
    pub note_input: bool,
    /// An effect played live with a MIDI controller (NIRURIG): it hears
    /// the live MIDI of an armed or monitored audio track it is on.
    pub live_midi: bool,
    // 1.6.1 route
    /// Has a key input (a sidechain: NIRUCOMP, NIRUGATE, NIRUSHAPE).
    pub sidechain: bool,
    pub params: &'static [ParamInfo],
    pub description: &'static str,
    /// The plugin's CLAP id (the same plugin in a CLAP host, REAPER).
    pub clap_id: &'static str,
    /// Names of MIDI keys (a drum machine's voices), for the piano roll.
    pub note_names: &'static [(u8, &'static str)],
    /// 1.16 drums2: its extra stereo outputs (NIRUDRUMS: a drum or room
    /// each), for KIT OUTPUTS.
    pub aux_outputs: &'static [&'static str],
    /// The hardware knobs K1 to K8 (CC 70 to 77) and what they move.
    pub hw_knobs: &'static [niruaudio::hw::HwKnob],
    /// The factory presets (preset texts).
    pub factory: &'static [&'static str],
    /// Presets set these text slots (index, key) and load data words.
    preset_strings: fn() -> Vec<(usize, &'static str)>,
    presets_load_data: bool,
    new_shared: fn() -> Arc<Shared>,
    make: fn(&'static Entry, Arc<Shared>, f32, usize) -> Box<dyn Slot>,
    save: fn(&Shared) -> String,
    load: fn(&Shared, &str) -> bool,
    editor: EditorFn,
}

/// Where a plugin window was when it closed (root pixels).
pub type LastPos = Arc<std::sync::Mutex<Option<(i32, i32)>>>;

/// Run a plugin's window: its shared state, title, a close flag, where.
type EditorFn = fn(Arc<Shared>, String, Arc<AtomicBool>, Place) -> Result<(), String>;

/// Where a plugin window opens: above which window, where (root pixels),
/// and where its last position goes when it closes.
#[derive(Clone, Default)]
pub struct Place {
    pub transient_for: Option<u32>,
    pub pos: Option<(i32, i32)>,
    pub last: Option<LastPos>,
}

/// A preset of a plugin as the lists show it.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetItem {
    pub name: String,
    pub category: String,
    pub factory: bool,
}

impl Entry {
    /// A new instance with `state` (the kit's state text; empty for the
    /// defaults), activated for `rate` and blocks of at most `max_block`.
    pub fn instantiate(&'static self, state: &str, rate: f32, max_block: usize) -> Box<dyn Slot> {
        let shared = (self.new_shared)();
        if !state.is_empty() {
            (self.load)(&shared, state);
        }
        (self.make)(self, shared, rate, max_block)
    }

    pub fn save(&self, shared: &Shared) -> String {
        (self.save)(shared)
    }

    pub fn load(&self, shared: &Shared, state: &str) -> bool {
        (self.load)(shared, state)
    }

    /// Every preset of the plugin: the factory ones, then the user's
    /// (read from disk now).
    pub fn presets(&self) -> Vec<niruaudio::preset::Preset> {
        let mut v: Vec<niruaudio::preset::Preset> = self
            .factory
            .iter()
            .map(|t| niruaudio::preset::parse_preset(self.params, t, true))
            .collect();
        if let Some(d) = niruaudio::preset::user_dir(self.slug) {
            v.extend(niruaudio::preset::list_user(self.params, &d));
        }
        v
    }

    /// The names and categories of `presets`.
    pub fn preset_items(&self) -> Vec<PresetItem> {
        self.presets()
            .into_iter()
            .map(|p| PresetItem {
                category: if p.factory || !p.category.trim().is_empty() {
                    p.category
                } else {
                    "User".into()
                },
                name: p.name,
                factory: p.factory,
            })
            .collect()
    }

    /// The state text after choosing preset `name` on a plugin whose state
    /// is `state`, as the plugin's own window does it: the preset's values
    /// (the project's own settings stay), its text slots and data words.
    /// None when there is no such preset.
    pub fn preset_state(&self, state: &str, name: &str) -> Option<String> {
        let p = self.presets().into_iter().find(|p| p.name == name)?;
        let shared = (self.new_shared)();
        if !state.is_empty() {
            (self.load)(&shared, state);
        }
        shared.apply(&p.values, &p.name, true);
        // The edits queued for a host are not wanted here.
        let mut drop = Vec::new();
        shared.take_edits(&mut drop, true);
        for (slot, key) in (self.preset_strings)() {
            shared.set_string(slot, &p.string_path(key));
        }
        if let Some(d) = p.data.as_ref().filter(|_| self.presets_load_data) {
            shared.set_data_hex(d);
        }
        shared.mark_preset(&p.name);
        Some((self.save)(&shared))
    }

    /// `state` with its parameter values changed by `f` (the preset name
    /// kept: the state reads as that preset, modified).
    pub fn with_values(&self, state: &str, f: impl FnOnce(&[f32]) -> Vec<f32>) -> String {
        let shared = (self.new_shared)();
        if !state.is_empty() {
            (self.load)(&shared, state);
        }
        let new = f(&shared.snapshot());
        for (i, v) in new.iter().enumerate().take(self.params.len()) {
            shared.set(i, *v);
        }
        (self.save)(&shared)
    }

    /// The default state text.
    pub fn default_state(&self) -> String {
        (self.save)(&(self.new_shared)())
    }

    pub fn instrument(&self) -> bool {
        self.kind == PluginKind::Instrument
    }

    /// Run the plugin's own editor window on this thread until it is
    /// closed or `stop` is set.
    pub fn run_editor(
        &self,
        shared: Arc<Shared>,
        title: String,
        stop: Arc<AtomicBool>,
        place: Place,
    ) -> Result<(), String> {
        (self.editor)(shared, title, stop, place)
    }

    /// The index of parameter `key`.
    pub fn param(&self, key: &str) -> Option<usize> {
        self.params.iter().position(|p| p.key == key)
    }

    /// The text slots presets set (NIRURACK's units and settings), as
    /// `state` has them: (key, value).
    pub fn strings_of(&self, state: &str) -> Vec<(&'static str, String)> {
        let shared = (self.new_shared)();
        if !state.is_empty() {
            (self.load)(&shared, state);
        }
        (self.preset_strings)()
            .into_iter()
            .map(|(slot, key)| (key, shared.string(slot)))
            .collect()
    }

    /// `state` with text slots `set` (by key) changed. A key presets do
    /// not set is left out.
    pub fn with_strings(&self, state: &str, set: &[(&str, &str)]) -> String {
        let shared = (self.new_shared)();
        if !state.is_empty() {
            (self.load)(&shared, state);
        }
        let keys = (self.preset_strings)();
        for (k, v) in set {
            if let Some((slot, _)) = keys.iter().find(|(_, key)| key == k) {
                shared.set_string(*slot, v);
            }
        }
        (self.save)(&shared)
    }
}

fn make<P: Plugin>(
    entry: &'static Entry,
    shared: Arc<Shared>,
    rate: f32,
    max_block: usize,
) -> Box<dyn Slot> {
    let wake = Arc::new(AtomicBool::new(false));
    if let Ok(mut f) = shared.on_wake.lock() {
        let w = wake.clone();
        *f = Some(Box::new(move || w.store(true, Ordering::Relaxed)));
    }
    let mut inst = Instance::<P>::new(shared);
    inst.activate(rate, max_block);
    Box::new(SlotImpl {
        inst,
        entry,
        sounding: false,
        asleep: false,
        slept_gen: 0,
        slept: 0,
        phase: SLOT_PHASE
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(SLEEP_STAGGER),
        slept_playing: false,
        wake,
        ring: P::sidechain().then(|| KeyRing::new(max_block)),
        auxb: (0..P::aux_outputs().len().min(MAX_AUX))
            .map(|_| [vec![0.0; max_block.max(1)], vec![0.0; max_block.max(1)]])
            .collect(),
        aux_next: 0,
        aux_done: 0,
        dry: None,
    })
}

fn editor<P: Plugin>(
    shared: Arc<Shared>,
    title: String,
    stop: Arc<AtomicBool>,
    place: Place,
) -> Result<(), String> {
    niruaudio::gui::window::run_app_placed(
        editor_spec::<P>(),
        P::info(),
        P::params(),
        P::factory_presets(),
        shared,
        &title,
        None,
        &stop,
        niruaudio::gui::window::Placement {
            transient_for: place.transient_for,
            pos: place.pos,
            last: place.last,
        },
    )
}

fn entry<P: Plugin>() -> Entry {
    let spec_logo = P::editor().logo;
    Entry {
        slug: P::info().slug,
        name: spec_logo.unwrap_or(P::info().name),
        kind: P::kind(),
        note_output: P::note_output(),
        note_input: niruaudio::plugin::note_input::<P>(),
        live_midi: P::live_midi(),
        sidechain: P::sidechain(),
        params: P::params(),
        description: P::info().description,
        clap_id: P::info().clap_id,
        note_names: P::note_names(),
        aux_outputs: P::aux_outputs(),
        hw_knobs: P::hw_knobs(),
        factory: P::factory_presets(),
        preset_strings: || {
            P::preset_strings()
                .iter()
                .filter_map(|&i| P::strings().get(i).map(|k| (i, *k)))
                .collect()
        },
        presets_load_data: P::presets_load_data(),
        new_shared: new_shared::<P>,
        make: make::<P>,
        save: |s| save_state::<P>(s),
        load: |s, t| load_state::<P>(s, t),
        editor: editor::<P>,
    }
}

macro_rules! registry {
    ($($krate:ident :: $ty:ident),* $(,)?) => {
        fn build() -> Vec<Entry> {
            vec![$(entry::<$krate::$ty>()),*]
        }
    };
}

registry!(
    nirudrone::NiruDrone,
    nirusvartsynth::NiruSvartSynth,
    nirubass::NiruBass,
    nirupulse::NiruPulse,
    nirusoundscapes::NiruSoundscapes,
    nirusynth::NiruSynth,
    nirudds::NiruDds,
    niru4tdarkness::Niru4T,
    nirudamb::NiruDamb,
    nirukeys::NiruKeys,
    nirumood::NiruMood,
    nirubeat::NiruBeat,
    nirudrums::NiruDrums,
    nirusample::NiruSample,
    niruspace::NiruSpace,
    niruverb::NiruVerb,
    nirudelay::NiruDelay,
    nirutape::NiruTape,
    nirudist::NiruDist,
    nirudark::NiruDark,
    nirudecay::NiruDecay,
    nirufx::NiruFx,
    nirulofi::NiruLofi,
    nirushape::NiruShape,
    nirueq::NiruEq,
    nirusmarteq::NiruSmartEq,
    nirucomp::NiruComp,
    nirugate::NiruGate,
    nirutrigger::NiruTrigger,
    nirustrip::NiruStrip,
    nirumix::NiruMix,
    niruvoc::NiruVoc,
    nirunam::NiruNam,
    nirurig::NiruRig,
    nirurack::NiruRack,
    nirutune::NiruTune,
    nirutuner::NiruTuner,
    nirurepair::NiruRepair,
    niruutil::NiruUtil,
    niruref::NiruRef,
    nirumaster::NiruMaster,
    nirumasterlab::NiruMasterLab,
    niruomen::NiruOmen,
);

// 1.5.0 parts
/// Plugins whose sound depends on when a thread of their own gets done
/// (samples, responses, models or loops loaded or built off the audio
/// thread), or on other instances (NIRUMIX Unmask reads the others'
/// bands). A render with one of them is not the same bit for bit on
/// worker threads, so exports with them run on one thread. Every plugin
/// that starts such a thread belongs here
/// (`background_list_matches_the_catalog`).
pub const LOADS_IN_BACKGROUND: &[&str] = &[
    "niru4tdarkness",
    "nirubeat",
    "nirudamb",
    "nirudds",
    "nirudecay",
    "nirudrums",
    "nirukeys",
    "nirumix",
    "nirunam",
    "nirupulse",
    "nirurack",
    "niruref",
    "nirurig",
    "nirusample",
    "niruspace",
    "nirutrigger",
    "nirutune",
];

/// Whether `slug` is in `LOADS_IN_BACKGROUND`.
pub fn loads_in_background(slug: &str) -> bool {
    LOADS_IN_BACKGROUND.contains(&slug)
}

/// Every plugin, instruments first (in the order of the list above).
pub fn all() -> &'static [Entry] {
    static ALL: OnceLock<Vec<Entry>> = OnceLock::new();
    ALL.get_or_init(build)
}

pub fn find(slug: &str) -> Option<&'static Entry> {
    all()
        .iter()
        .find(|e| e.slug == slug)
        .or_else(|| (slug == crate::hwinsert::SLUG).then(hw_entry))
}

// 1.9.0 hw
/// The name a slot shows: the plugin's ("NIRUCOMP"), a hardware insert's
/// own ("1176", "HW 3/4").
pub fn slot_name(s: &crate::model::Slot) -> String {
    if s.plugin == crate::hwinsert::SLUG {
        return crate::hwinsert::HwInsert::parse(&s.state).chip();
    }
    find(&s.plugin)
        .map(|e| e.name.to_string())
        .unwrap_or_else(|| s.plugin.to_uppercase())
}

/// The hardware insert (`crate::hwinsert`): not a plugin of the kit, so
/// it is not in `all()` (renders, the gate and the catalog leave it out);
/// `find` knows it, and the effect picker offers it last.
pub fn hw_entry() -> &'static Entry {
    static HW: OnceLock<Entry> = OnceLock::new();
    HW.get_or_init(|| Entry {
        slug: crate::hwinsert::SLUG,
        name: crate::hwinsert::NAME,
        kind: PluginKind::Effect,
        note_output: false,
        note_input: false,
        live_midi: false,
        sidechain: false,
        params: &[],
        aux_outputs: &[],
        description: "Your own outboard or pedals: out of the interface and back in, \
                      lined up by PING",
        clap_id: "",
        note_names: &[],
        hw_knobs: &[],
        factory: &[],
        preset_strings: Vec::new,
        presets_load_data: false,
        new_shared: || Arc::new(Shared::with_extras(&[], 1, 0)),
        make: |entry, shared, rate, max_block| {
            Box::new(crate::hwinsert::HwSlot::new(entry, shared, rate, max_block))
        },
        save: |s| s.string(0),
        load: |s, t| {
            s.set_string(0, t);
            true
        },
        editor: |_, _, _, _| Err("a hardware insert opens in its own panel".into()),
    })
}

pub fn instruments() -> impl Iterator<Item = &'static Entry> {
    all().iter().filter(|e| e.instrument())
}

pub fn effects() -> impl Iterator<Item = &'static Entry> {
    all().iter().filter(|e| !e.instrument())
}

/// An open plugin editor window (closed when dropped).
pub struct EditorHandle {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl EditorHandle {
    pub fn open(
        entry: &'static Entry,
        shared: Arc<Shared>,
        title: String,
        place: Place,
    ) -> EditorHandle {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name(format!("editor-{}", entry.slug))
            .spawn(move || {
                if let Err(e) = entry.run_editor(shared, title, s2.clone(), place) {
                    eprintln!("nirudaw: {} editor: {e}", entry.slug);
                }
                s2.store(true, Ordering::Release);
            })
            .ok();
        EditorHandle { stop, thread }
    }

    /// The window was closed.
    pub fn closed(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

impl Drop for EditorHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeping_plugins_are_checked_in_different_blocks() {
        // 1.15.1 perf: three plugins that fall asleep in the same block
        // were checked again in the same block every SLEEP_CHECK blocks
        // (three NIRURIGs: a block of 35 % became 65 %).
        let e = find("nirucomp").unwrap();
        let mut slots: Vec<Box<dyn Slot>> =
            (0..3).map(|_| e.instantiate("", 48000.0, 128)).collect();
        let t = Transport {
            playing: true,
            ..Transport::default()
        };
        let silence = |s: &mut Box<dyn Slot>| {
            let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
            s.process(&mut l, &mut r, &[], t, &[]);
        };
        // Silence until every one sleeps (about two seconds).
        for _ in 0..(4 * 48000 / 128) {
            for s in slots.iter_mut() {
                silence(s);
            }
        }
        let mut due_blocks = Vec::new();
        for b in 0..(3 * SLEEP_DEEP) {
            let mut due = 0;
            for s in slots.iter_mut() {
                if !s.doze(true) {
                    due += 1;
                    silence(s);
                }
            }
            if due > 0 {
                due_blocks.push((b, due));
            }
        }
        assert!(due_blocks.len() >= 6, "{due_blocks:?}");
        assert!(
            due_blocks.iter().all(|(_, n)| *n == 1),
            "checks in the same block: {due_blocks:?}"
        );
    }

    #[test]
    fn every_plugin_is_there_once() {
        let all = all();
        assert_eq!(all.len(), 43);
        let mut slugs: Vec<&str> = all.iter().map(|e| e.slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), 43);
        assert!(instruments().count() >= 13);
        assert!(find("niruomen").unwrap().note_output);
        // 1.21: NIRUDDS, an instrument with an output per part.
        assert!(instruments().any(|e| e.slug == "nirudds"));
        assert_eq!(find("nirudds").unwrap().aux_outputs.len(), 16);
        // NIRUBASS is built in, an instrument, with its keyswitch names.
        let bass = find("nirubass").unwrap();
        assert!(instruments().any(|e| e.slug == "nirubass"));
        assert!(bass.params.iter().any(|p| p.key == "low_notes"));
        assert!(bass.note_names.iter().any(|n| n.1 == "PALM MUTE"));
    }

    #[test]
    fn background_list_matches_the_catalog() {
        for slug in LOADS_IN_BACKGROUND {
            assert!(find(slug).is_some(), "{slug} is not a plugin");
        }
        assert!(loads_in_background("niruspace"));
        assert!(!loads_in_background("niruverb"));
        assert!(!loads_in_background("nirusynth"));
    }

    #[test]
    fn a_preset_changes_the_sound_and_keeps_its_name() {
        let e = find("nirusynth").unwrap();
        let items = e.preset_items();
        assert!(items.len() > 3, "nirusynth has factory presets");
        let base = e.default_state();
        let st = e.preset_state(&base, &items[2].name).unwrap();
        assert_ne!(st, base);
        assert!(
            st.contains(&format!("preset = \"{}\"", items[2].name)),
            "{st}"
        );
        assert!(st.contains("modified = \"0\""), "{st}");
        // The same preset again gives the same state.
        assert_eq!(e.preset_state(&st, &items[2].name).unwrap(), st);
        assert!(e.preset_state(&base, "no such preset").is_none());
    }

    #[test]
    fn nirurack_loads_and_passes_audio_without_a_pack() {
        let e = find("nirurack").unwrap();
        assert!(!e.instrument());
        assert!(loads_in_background("nirurack"));
        assert!(e.preset_items().len() >= 25);
        let mut s = e.instantiate("", 48000.0, 512);
        // Four empty slots: a wire.
        let x: Vec<f32> = (0..512)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 48000.0).sin() * 0.3)
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        s.process(&mut l, &mut r, &[], Transport::default(), &[]);
        assert!(l.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn nirurig_loads_and_plays_a_guitar() {
        let e = find("nirurig").unwrap();
        assert!(!e.instrument());
        assert!(loads_in_background("nirurig"));
        assert!(e.preset_items().len() >= 25);
        let mut s = e.instantiate("", 48000.0, 512);
        // An open A through the default amp and cab.
        let mut peak = 0.0f32;
        for k in 0..60 {
            let off = (k * 512) as f32 * 2.0 * std::f32::consts::PI * 110.0 / 48000.0;
            let mut l: Vec<f32> = (0..512)
                .map(|i| {
                    (off + i as f32 * 2.0 * std::f32::consts::PI * 110.0 / 48000.0).sin() * 0.2
                })
                .collect();
            let mut r = l.clone();
            s.process(&mut l, &mut r, &[], Transport::default(), &[]);
            assert!(l.iter().chain(&r).all(|v| v.is_finite()));
            peak = peak.max(l.iter().fold(0.0f32, |m, v| m.max(v.abs())));
        }
        assert!(peak > 0.01 && peak < 4.0, "{peak}");
    }

    #[test]
    fn every_plugin_runs_and_keeps_its_state() {
        for e in all() {
            let mut s = e.instantiate("", 48000.0, 512);
            let (mut l, mut r) = (vec![0.0f32; 300], vec![0.0f32; 300]);
            let notes = [Note {
                offset: 3,
                kind: niruaudio::plugin::NoteKind::On {
                    key: 48,
                    velocity: 0.8,
                },
                channel: 0,
            }];
            let tr = Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(0.0),
                tsig: Some((4, 4)),
                ..Transport::default()
            };
            for _ in 0..20 {
                s.process(&mut l, &mut r, &notes, tr, &[]);
            }
            assert!(
                l.iter().chain(r.iter()).all(|v| v.is_finite()),
                "{}",
                e.slug
            );
            let st = e.save(s.shared());
            let t = e.instantiate(&st, 48000.0, 512);
            assert_eq!(e.save(t.shared()), st, "{}", e.slug);
        }
    }

    #[test]
    fn nirusample_multi_loads_a_pack_and_plays() {
        // A generated two-note pack (no real samples).
        let dir = std::env::temp_dir().join(format!("nirudaw-multi-{}", std::process::id()));
        let pack = dir.join("NIRU-INST-TEST");
        std::fs::create_dir_all(&pack).unwrap();
        for (key, name) in [(57u8, "A3"), (69, "A4")] {
            let f = 440.0 * ((key as f32 - 69.0) / 12.0).exp2();
            let x: Vec<f32> = (0..48000)
                .map(|i| 0.3 * (i as f32 * 2.0 * std::f32::consts::PI * f / 48000.0).sin())
                .collect();
            std::fs::write(
                pack.join(format!("TEST_{name}.wav")),
                nirusample::wav::write(48000, 24, false, &[x]),
            )
            .unwrap();
        }
        let e = find("nirusample").unwrap();
        let base = e.default_state();
        let p = pack.display().to_string();
        let state = e.with_values(&base, |v| {
            let mut v = v.to_vec();
            v[nirusample::params::MODE] = nirusample::params::M_MULTI as f32;
            v
        });
        // The pack as a project names it (both text slots).
        let state = state
            .lines()
            .map(|l| {
                if l.starts_with("string.pack = ") {
                    format!("string.pack = \"{p}\"")
                } else if l.starts_with("string.pack_abs = ") {
                    format!("string.pack_abs = \"{p}\"")
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut s = e.instantiate(&state, 48000.0, 512);
        let notes = [Note {
            offset: 0,
            kind: niruaudio::plugin::NoteKind::On {
                key: 64,
                velocity: 0.8,
            },
            channel: 0,
        }];
        let tr = Transport {
            offline: true,
            ..Transport::default()
        };
        let mut energy = 0.0f32;
        for k in 0..40 {
            let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            let n: &[Note] = if k == 0 { &notes } else { &[] };
            s.process(&mut l, &mut r, n, tr, &[]);
            energy += l.iter().map(|v| v * v).sum::<f32>();
        }
        assert!(energy > 1.0, "{energy}");
        let st = e.save(s.shared());
        assert!(st.contains("NIRU-INST-TEST"), "{st}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
