//! NIRUPULSE: big ambient percussion played from MIDI. One key gives one
//! huge hit, and every hit is a small soundscape: up to twelve players
//! striking together, near or far across a valley, with a swell that lands
//! on the beat, its own drive and filter sweep, and the kit's sends to a
//! tape delay and an abyss reverb.
//!
//! Eight pads, each a synthesized model (skins, metal, wood and bone,
//! earth and weather, industrial, body, noir) or the player's own sample
//! with up to four layers. Three pages (KIT, PAD, FX), four macros
//! (Distance, Size, Darkness, Decay), hold to repeat in time, a master
//! chain of six modules, and eight stereo pad outputs. CLAP and VST3
//! instrument, and the standalone app `nirupulse`.
pub mod engine;
pub mod kit;
pub mod layout;
pub mod loader;
pub mod master;
pub mod models;
pub mod params;
#[cfg(test)]
mod preset_tests;
#[cfg(test)]
mod tests;
pub mod ui;

use engine::Engine;
use loader::Hand;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::hw::{knob, HwKnob};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{AuxBus, Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub use params::PARAMS;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/presets/factory.rs"));

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUPULSE",
    slug: "nirupulse",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description:
        "Big ambient percussion: each hit a small soundscape, synthesized or from your own samples",
    clap_id: "io.github.nirucon.nirupulse",
    clap_features: &["instrument", "drum-machine", "drum", "ambient", "stereo"],
    vst3_cid: [
        0xa7, 0x64, 0x7e, 0xf7, 0xd0, 0x78, 0xff, 0x7d, 0x9b, 0x30, 0xad, 0xcb, 0x9e, 0x9e, 0x67,
        0x46,
    ],
    vst3_category: "Instrument|Drum",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirupulse",
    lv2_class: "lv2:InstrumentPlugin",
};

/// Set by the standalone app before the editor is made: adds SETUP and
/// the computer keys.
pub static STANDALONE: AtomicBool = AtomicBool::new(false);

pub struct NiruPulse {
    pub engine: Engine,
    pub shared: Arc<Shared>,
    hand: Arc<Hand>,
    loader: Option<std::thread::JoinHandle<()>>,
    sr: f32,
}

impl Drop for NiruPulse {
    fn drop(&mut self) {
        self.hand.stop.store(true, Ordering::Release);
        if let Some(t) = self.loader.take() {
            let _ = t.join();
        }
    }
}

impl NiruPulse {
    /// The loader's hand-off (for tests).
    pub fn hand(&self) -> &Arc<Hand> {
        &self.hand
    }
}

/// The default map's keys, named for the host's MIDI editor.
static NOTE_NAMES: [(u8, &str); 2 * PADS] = [
    (36, "Pad 1"),
    (37, "Pad 2"),
    (38, "Pad 3"),
    (39, "Pad 4"),
    (40, "Pad 5"),
    (41, "Pad 6"),
    (42, "Pad 7"),
    (43, "Pad 8"),
    // Bank B of a pad controller: the pads' ghosts.
    (44, "Pad 1 ghost"),
    (45, "Pad 2 ghost"),
    (46, "Pad 3 ghost"),
    (47, "Pad 4 ghost"),
    (48, "Pad 5 ghost"),
    (49, "Pad 6 ghost"),
    (50, "Pad 7 ghost"),
    (51, "Pad 8 ghost"),
];

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): the four
/// macros, the master reverb's size, the tape delay's feedback, the
/// sweep's depth and the master level.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(params::MACRO_DISTANCE, "Distance"),
    knob(params::MACRO_SIZE, "Size"),
    knob(params::MACRO_DARKNESS, "Darkness"),
    knob(params::MACRO_DECAY, "Decay"),
    knob(params::REV_SIZE, "Reverb"),
    knob(params::DLY_FEEDBACK, "Delay"),
    knob(params::SWP_DEPTH, "Sweep"),
    knob(params::MASTER, "Master"),
];
use params::PADS;

impl Plugin for NiruPulse {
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
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn hw_knobs() -> &'static [HwKnob] {
        &HW_KNOBS
    }
    fn aux_outputs() -> &'static [&'static str] {
        &[
            "Pad 1", "Pad 2", "Pad 3", "Pad 4", "Pad 5", "Pad 6", "Pad 7", "Pad 8",
        ]
    }
    fn note_names() -> &'static [(u8, &'static str)] {
        &NOTE_NAMES
    }
    fn data_len() -> usize {
        params::DATA_LEN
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
        let engine = Engine::new(sr, shared.clone(), hand.clone());
        let loader = {
            let (s, h) = (shared.clone(), hand.clone());
            std::thread::Builder::new()
                .name("nirupulse-loader".into())
                .spawn(move || loader::run(s, h))
                .ok()
        };
        NiruPulse {
            engine,
            shared,
            hand,
            loader,
            sr,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine
            .process(values, &ctx.transport, ctx.notes, l, r, &mut []);
    }
    fn process_aux(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        self.engine
            .process(values, &ctx.transport, ctx.notes, l, r, aux);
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
    fn display_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
        ui::key(ev, shared)
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        ui::help(id, x, y, rect, shared)
    }
    fn frame_rate(shared: &Shared) -> u32 {
        ui::frame_rate(shared)
    }
    fn tail_samples(&self) -> u32 {
        (self.engine.tail_s() * self.sr).min(u32::MAX as f32 / 2.0) as u32
    }
    fn busy(&self) -> bool {
        !self.engine.idle()
    }
}

/// The standalone app (`niruapp`): the engine played directly.
impl niruapp::AppPlugin for NiruPulse {
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &niruaudio::plugin::Transport,
        notes: &[niruaudio::plugin::Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.engine.process(values, transport, notes, l, r, &mut []);
    }
    fn app_tempo(values: &[f32]) -> f64 {
        values[params::TEMPO] as f64
    }
    fn app_tempo_param() -> Option<usize> {
        Some(params::TEMPO)
    }
    fn standalone() {
        STANDALONE.store(true, Ordering::Release);
    }
    fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
        if let Some(t) = text {
            if niruaudio::plugin::load_state::<NiruPulse>(shared, t) {
                return true;
            }
        }
        if let Some(t) = FACTORY.first() {
            kit::apply(
                shared,
                &niruaudio::preset::parse_preset(&PARAMS, t, true),
                false,
            );
        }
        false
    }
}

niruaudio::export_plugin!(NiruPulse);
