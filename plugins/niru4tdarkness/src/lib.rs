//! NIRU 4T DARKNESS: a four-track composing and sound-design instrument
//! for dark ambient, noir and slow death industrial.
//!
//! Four tracks, each a deep source (Abyss, Choir, Bowed Metal, Felt Piano,
//! Vibraphone, Strings, Muted Brass, Upright Bass, Wavetable, Tape Loop,
//! Atmosphere) with four macros (Darkness, Motion, Length, Texture), a
//! filter, long envelopes, two effect slots and the strip of a small
//! cassette console (trim, three-band EQ, two sends, pan, fader, mute,
//! solo, arm). A master bus with a huge reverb, a tape delay, a tape
//! machine, glue and a soft limiter. Eight snapshots that morph slowly,
//! Mutate, and Bounce like a real four-track. CLAP and VST3 instrument
//! with one stereo output per track, and the standalone app
//! `niru4tdarkness`. The engines are the suite's own (`niruaudio::engines`).
pub mod audiofile;
pub mod bounce;
pub mod engine;
pub mod fx_kinds;
#[cfg(test)]
mod fx_tests;
pub mod fxslot;
pub mod layout;
pub mod loader;
pub mod master;
pub mod params;
pub mod snap;
pub mod sources;
#[cfg(test)]
mod tests;
pub mod track;
pub mod ui;
pub mod ui_app;
pub mod ui_deck;
pub mod ui_pages;

use engine::Four;
use loader::Hand;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{AuxBus, Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[include_str!("../presets/01-init.toml")];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRU4TDARKNESS",
    slug: "niru4tdarkness",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Four-track dark composing instrument: deep sources, a cassette console, snapshots and bounce",
    clap_id: "io.github.nirucon.niru4tdarkness",
    clap_features: &["instrument", "synthesizer", "ambient", "stereo"],
    vst3_cid: [
        0x34, 0x54, 0xd4, 0x8b, 0x1f, 0x6e, 0x4a, 0x93, 0xa2, 0x5c, 0x0e, 0x71, 0xc9, 0x3d, 0x86,
        0xb7,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niru4tdarkness",
    lv2_class: "lv2:InstrumentPlugin",
};

/// Set by the standalone app before the editor is made: adds the LIVE and
/// SETUP pages.
pub static STANDALONE: AtomicBool = AtomicBool::new(false);

pub struct Niru4T {
    pub four: Four,
    pub shared: Arc<Shared>,
    hand: Arc<Hand>,
    loader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Niru4T {
    fn drop(&mut self) {
        self.hand.stop.store(true, Ordering::Release);
        if let Some(t) = self.loader.take() {
            let _ = t.join();
        }
    }
}

impl Niru4T {
    /// The loader's hand-off (for tests and the app).
    pub fn hand(&self) -> &Arc<Hand> {
        &self.hand
    }
}

impl Plugin for Niru4T {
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
    fn aux_outputs() -> &'static [&'static str] {
        &["Track 1", "Track 2", "Track 3", "Track 4"]
    }
    fn data_len() -> usize {
        params::DATA_LEN
    }
    fn strings() -> &'static [&'static str] {
        &params::STRING_KEYS
    }
    fn preset_strings() -> &'static [usize] {
        // A preset brings its samples and its bounces along.
        &[0, 1, 2, 3, 4, 5, 6, 7]
    }
    fn scope_len() -> usize {
        engine::scope::END
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let hand = Arc::new(Hand::new());
        let four = Four::new(sr, shared.clone(), hand.clone());
        let loader = {
            let (s, h) = (shared.clone(), hand.clone());
            std::thread::Builder::new()
                .name("niru4t-loader".into())
                .spawn(move || loader::run(s, h))
                .ok()
        };
        Niru4T {
            four,
            shared,
            hand,
            loader,
        }
    }
    fn reset(&mut self) {
        self.four.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.four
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
        self.four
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
        (self.four.tail_s() * self.four.sample_rate()).min(u32::MAX as f32 / 2.0) as u32
    }
    fn busy(&self) -> bool {
        !self.four.idle()
    }
}

niruaudio::export_plugin!(Niru4T);
