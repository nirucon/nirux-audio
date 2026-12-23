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

struct SlotImpl<P: Plugin> {
    inst: Instance<P>,
    entry: &'static Entry,
    sounding: bool,
    /// The plugin said it is silent (input and output for two seconds, no
    /// sound of its own): it is not called while nothing reaches it, like
    /// a CLAP plugin a host lets sleep. Never in an offline render.
    asleep: bool,
    slept: u32,
    /// The parameters' and texts' generation when it fell asleep.
    slept_gen: u64,
    /// Set by the plugin's `Shared::wake` (a preview starts).
    wake: Arc<AtomicBool>,
}

impl<P: Plugin> SlotImpl<P> {
    fn edit_gen(&self) -> u64 {
        let sh = &self.inst.shared;
        sh.generation()
            .wrapping_add(sh.strings_gen.load(Ordering::Relaxed) << 32)
    }

    /// Blocks a sleeping plugin skips before it is checked again.
    fn sleep_limit(&self, playing: bool) -> u32 {
        if !playing && self.edit_gen() == self.slept_gen {
            SLEEP_DEEP
        } else {
            SLEEP_CHECK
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
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        if self.asleep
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
        // SAFETY: input and output alias the same two buffers of `n`
        // frames, which `process_full` allows (it copies the input first).
        let status = unsafe {
            self.inst.process_full(
                &[pl as *const f32, pr as *const f32],
                &[pl, pr],
                notes,
                &[],
                &[],
                n,
                transport,
                &mut ev,
            )
        };
        self.sounding = status == niruaudio::plugin::Status::Sound;
        self.asleep = !self.sounding;
        if self.asleep {
            self.slept_gen = self.edit_gen();
        }
    }
    fn out_notes(&self) -> &[Note] {
        &self.inst.out_notes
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
    pub params: &'static [ParamInfo],
    pub description: &'static str,
    /// The plugin's CLAP id (the same plugin in a CLAP host, REAPER).
    pub clap_id: &'static str,
    /// Names of MIDI keys (a drum machine's voices), for the piano roll.
    pub note_names: &'static [(u8, &'static str)],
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
        wake,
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
        params: P::params(),
        description: P::info().description,
        clap_id: P::info().clap_id,
        note_names: P::note_names(),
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
    nirupulse::NiruPulse,
    nirusoundscapes::NiruSoundscapes,
    nirusynth::NiruSynth,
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
    nirucomp::NiruComp,
    nirugate::NiruGate,
    nirustrip::NiruStrip,
    nirumix::NiruMix,
    niruvoc::NiruVoc,
    nirunam::NiruNam,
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
    "nirudecay",
    "nirudrums",
    "nirukeys",
    "nirumix",
    "nirunam",
    "nirupulse",
    "niruref",
    "nirusample",
    "niruspace",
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
    all().iter().find(|e| e.slug == slug)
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
    fn every_plugin_is_there_once() {
        let all = all();
        assert_eq!(all.len(), 37);
        let mut slugs: Vec<&str> = all.iter().map(|e| e.slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), 37);
        assert!(instruments().count() >= 12);
        assert!(find("niruomen").unwrap().note_output);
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
}
