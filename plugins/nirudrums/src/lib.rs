//! NIRUDRUMS: sampled acoustic drums for the NIRUX desktop. Plays
//! DrumGizmo kits (multi-mic with recorded bleed), SFZ drum kits,
//! Hydrogen kits and plain WAV folders, or its own synthesised starter
//! kit; streams big kits from disk; a drummer model humanizes MIDI drawn
//! in the host (with a fixed look-ahead latency so hits can come early as
//! well as late); fifteen mixer channels on separate stereo outputs.
//! CLAP and VST3 (an instrument that loads files).
pub mod builtin;
pub mod engine;
pub mod formats;
pub mod help;
pub mod humanize;
pub mod kit;
pub mod loader;
pub mod mapping;
pub mod pack;
pub mod params;
pub mod stream;
pub mod ui;
pub mod xml;
/// WAV and FLAC reading and the rate converter, shared in `niruaudio::stream`.
pub use niruaudio::stream::{flac, resample, wav};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ds;

use engine::Engine;
use loader::{KitInfo, Loaded, Loader, Mailbox};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{AuxBus, Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use stream::Streamer;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-live-doom.toml"),
    include_str!("../presets/03-laid-back-goth.toml"),
    include_str!("../presets/04-driving-rock.toml"),
    include_str!("../presets/05-sloppy-punk.toml"),
    include_str!("../presets/06-ritual.toml"),
    include_str!("../presets/07-tight-studio.toml"),
    include_str!("../presets/08-quantized.toml"),
    include_str!("../presets/09-doom-tight-kick.toml"),
    include_str!("../presets/10-stems.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDRUMS",
    slug: "nirudrums",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Sampled acoustic drums: DrumGizmo, SFZ, Hydrogen and WAV kits, multi-mic outputs, a human drummer",
    clap_id: "io.github.nirucon.nirudrums",
    clap_features: &["instrument", "drum", "sampler", "stereo"],
    vst3_cid: [
        0xa5, 0x83, 0x8e, 0x06, 0x47, 0xbc, 0x33, 0x97, 0xc0, 0x72, 0x91, 0x74, 0x92, 0xf8, 0x0e,
        0x19,
    ],
    vst3_category: "Instrument|Drum",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudrums",
    lv2_class: "lv2:InstrumentPlugin",
};

/// The NIRUDRUMS product version (the plugin binary carries the suite's).
pub const DRUMS_VERSION: &str = "2.0.1";

/// Text slots: the kit (a file or a folder; 2.0: a NIRU-DS pack relative
/// to the sample root), the pack's kit map ("BLACK-DOOM", "AUTO KIT"), its
/// character, the aux outputs the kit plays into ("0,2,12", written by the
/// plugin) and the kit's drums (`pack::KitSpec` TOML: mixed packs, swaps,
/// per drum level, tune, pan and curve); 2.0.1: the kit view's choices
/// kept with the project (`kitprefs`, words: `match=off`). Append only.
pub static STRINGS: &[&str] = &[
    "kit",
    "kitmap",
    "character",
    "outputs_used",
    "kitspec",
    "kitprefs",
];

pub struct NiruDrums {
    engine: Engine,
    shared: Arc<Shared>,
    streamer: Arc<Streamer>,
    _loader: Loader,
    sr: f32,
}

impl NiruDrums {
    /// The engine (tests).
    pub fn engine(&self) -> &Engine {
        &self.engine
    }
}

impl Drop for NiruDrums {
    fn drop(&mut self) {
        self.streamer.quit.store(true, Ordering::Release);
        loader::unregister(&self.shared);
    }
}

impl Plugin for NiruDrums {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }
    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }
    fn factory_presets() -> &'static [&'static str] {
        FACTORY
    }
    fn editor() -> EditorSpec {
        ui::editor_spec()
    }
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn aux_outputs() -> &'static [&'static str] {
        &AUX
    }
    fn note_names() -> &'static [(u8, &'static str)] {
        &mapping::NOTE_NAMES
    }
    fn strings() -> &'static [&'static str] {
        STRINGS
    }
    fn scope_len() -> usize {
        engine::SCOPE_LEN
    }
    fn lv2() -> bool {
        false
    }
    fn new(sr: f32, max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let mail: Arc<Mailbox<Loaded>> = Arc::new(Mailbox::default());
        let streamer = Streamer::spawn(stream::THREAD);
        let lookahead = shared.get(LOOKAHEAD) >= 0.5;
        let engine = Engine::new(sr, max_block, mail.clone(), streamer.clone(), lookahead);
        let info = Arc::new(Mutex::new(KitInfo::of(
            &builtin::kit_at(sr),
            engine.kit.as_ref().map(|k| k.ram()).unwrap_or(0),
        )));
        if shared.string(loader::S_OUTPUTS).is_empty() {
            let outs = info
                .lock()
                .map(|i| loader::outputs_text(&i.outputs))
                .unwrap_or_default();
            shared.set_string(loader::S_OUTPUTS, &outs);
        }
        loader::register(&shared, info.clone());
        shared.scope[engine::SC_STATE].set(2.0);
        shared.scope[engine::SC_PROGRESS].set(1.0);
        let l = loader::spawn(
            shared.clone(),
            mail,
            streamer.clone(),
            info,
            loader::Slots {
                state: engine::SC_STATE,
                progress: engine::SC_PROGRESS,
                gen: engine::SC_GEN,
                rate: sr,
            },
        );
        NiruDrums {
            engine,
            shared,
            streamer,
            _loader: l,
            sr,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, ctx, l, r, &mut []);
    }
    fn process_aux(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        self.engine.process(values, ctx, l, r, aux);
    }
    fn latency(&self) -> u32 {
        self.engine.latency
    }
    fn needs_restart(&self, values: &[f32]) -> bool {
        (values[LOOKAHEAD] >= 0.5) != self.engine.lookahead
    }
    fn tail_samples(&self) -> u32 {
        (self.sr * 6.0) as u32
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        ui::look(id, shared)
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal)
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        ui::background(id, c, rect, pal)
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }
    fn display_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
        ui::ds::key(ev, shared)
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        help::display_help(id, x, y, rect, shared)
    }
}

niruaudio::export_plugin!(NiruDrums);
