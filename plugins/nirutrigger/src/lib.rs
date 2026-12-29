//! NIRUTRIGGER: a drum and percussion trigger. It listens to a drum or
//! percussion track, finds every hit and plays a sample or a synthetic
//! layer at exactly that moment, with matching dynamics: to beef up a
//! kick and a snare, to lift ghost notes, to replace a sound, or to split
//! several sounds on one mic (conga open, slap and mute) into slots of
//! their own.
//!
//! Eight slots, each LAYER, REPLACE or FILL, playing a sample, a folder of
//! round robins and velocity layers, an SFZ or a NIRUDRUMS kit piece, or
//! one of five SYNTH layers that need no samples. CLAP, VST3 and LV2
//! effect with a sidechain key (CLAP and VST3), eight stereo slot outputs
//! (CLAP and VST3), a reported look-ahead, and the shared API (`api`) that
//! NIRUDAW's TRIGGER dialog renders with. See NOTES.md for the design.
pub mod api;
pub mod classify;
pub mod detect;
pub mod engine;
pub mod features;
pub mod layout;
pub mod loader;
pub mod midi;
pub mod params;
pub mod render;
pub mod samples;
pub mod slot;
pub mod synth;
pub mod testkit;
pub mod ui;
pub mod view;
pub mod voice;

use engine::Engine;
use loader::Hand;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{AuxBus, Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-doom-kick-sub.toml"),
    include_str!("../presets/03-snare-body.toml"),
    include_str!("../presets/04-tom-tone-boost.toml"),
    include_str!("../presets/05-hand-perc-room.toml"),
    include_str!("../presets/06-cinematic-boom-layer.toml"),
    include_str!("../presets/07-kick-replace.toml"),
    include_str!("../presets/08-conga-split-3.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUTRIGGER",
    slug: "nirutrigger",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Drum and percussion trigger: layer, fill or replace every hit with samples or synthetic layers",
    clap_id: "io.github.nirucon.nirutrigger",
    clap_features: &["audio-effect", "drum", "sampler", "stereo"],
    vst3_cid: [
        0x4e, 0x54, 0x52, 0x47, 0x9c, 0x31, 0x4f, 0x0a, 0xa8, 0x5d, 0x61, 0x2e, 0x0b, 0x77, 0xd3,
        0x19,
    ],
    vst3_category: "Fx|Drum",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirutrigger",
    lv2_class: "lv2:UtilityPlugin",
};

pub struct NiruTrigger {
    engine: Engine,
    shared: Arc<Shared>,
    hand: Arc<Hand>,
    loader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for NiruTrigger {
    fn drop(&mut self) {
        self.hand.stop.store(true, Ordering::Release);
        if let Some(t) = self.loader.take() {
            let _ = t.join();
        }
    }
}

impl NiruTrigger {
    fn wanted_look(values: &[f32]) -> usize {
        (values[params::LOOKAHEAD].max(0.0) as usize).min(params::LOOKAHEADS.len() - 1)
    }

    /// The engine (tests).
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
}

impl Plugin for NiruTrigger {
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
        layout::editor_spec()
    }
    fn sidechain() -> bool {
        true
    }
    fn aux_outputs() -> &'static [&'static str] {
        &[
            "Slot 1", "Slot 2", "Slot 3", "Slot 4", "Slot 5", "Slot 6", "Slot 7", "Slot 8",
        ]
    }
    /// LV2 too: the main output, every parameter and the SYNTH layers.
    /// Samples, the sidechain key and the slot outputs need CLAP or VST3
    /// (LV2 keeps the editor and the sound apart; a host with instance
    /// access shares the editor's samples and learned classes).
    fn lv2() -> bool {
        true
    }
    fn data_len() -> usize {
        classify::WORDS
    }
    fn presets_load_data() -> bool {
        // What LEARN found belongs to the track, not to a preset.
        false
    }
    fn strings() -> &'static [&'static str] {
        &params::STRING_KEYS
    }
    fn preset_strings() -> &'static [usize] {
        &params::PRESET_STRINGS
    }
    fn scope_len() -> usize {
        engine::scope::END
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let hand = Arc::new(Hand::new());
        let look = Self::wanted_look(&shared.snapshot());
        let engine = Engine::new(sr, look, hand.clone(), Some(shared.clone()));
        let loader = loader::spawn(shared.clone(), hand.clone(), sr);
        NiruTrigger {
            engine,
            shared,
            hand,
            loader,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(
            values,
            Some(ctx.shared),
            ctx.sidechain,
            ctx.transport.offline,
            l,
            r,
            &mut [],
        );
    }
    fn process_aux(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        self.engine.process(
            values,
            Some(ctx.shared),
            ctx.sidechain,
            ctx.transport.offline,
            l,
            r,
            aux,
        );
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        ui::draw_background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        ui::look(id, shared)
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        ui::help(id, x, y, rect, shared)
    }
    fn lcd_note(shared: &Shared) -> String {
        ui::lcd_note(shared)
    }
    fn latency(&self) -> u32 {
        self.engine.latency() as u32
    }
    fn tail_samples(&self) -> u32 {
        // The longest layer (BOOM, a long sample) and the room.
        (self.engine.latency() as f32 + 8.0 * self.shared.sample_rate.get().max(8000.0)) as u32
    }
    fn busy(&self) -> bool {
        self.engine.busy()
    }
    fn needs_restart(&self, values: &[f32]) -> bool {
        Self::wanted_look(values) != self.engine.look_choice()
    }
}

niruaudio::export_plugin!(NiruTrigger);

#[cfg(test)]
mod tests;
