//! NIRUDDS: a multitimbral dungeon synth ROMpler.
//!
//! Sixteen parts on MIDI channels 1 to 16 play a ROM of 153 voices:
//! organs, choirs, strings, brass, winds, harpsichords and lutes, keys,
//! bells, war drums, dark pads, atmospheres and a bank of heavy ones. The
//! ROM is the suite's own: every voice is rendered once, offline and
//! deterministic, from the suite's engines (NIRUSYNTH, NIRUSOUNDSCAPES,
//! NIRUKEYS) into short looped 16-bit multisamples, cached on disk, and
//! played back the way a 90s module played its ROM: TVF, TVA, LFO,
//! portamento, a layer per part. The ERA engine puts a machine between
//! the ROM and the output (a 1985 home keyboard, a 1991 ROMpler, a 1995
//! GM module, or clean), and the master has dark 90s reverbs, a BBD or
//! digital chorus, a tape delay, a cassette, glue and a limiter. Every
//! part can play its own SFZ, SoundFont, WAV or FLAC instead. CLAP and
//! VST3 instrument with an output per part.
pub mod atmos;
pub mod bank;
pub mod engine;
pub mod era;
pub mod fx;
pub mod layout;
pub mod loader;
pub mod params;
pub mod part;
pub mod presets;
pub mod rom;
pub mod sf2;
#[cfg(test)]
mod tests;
pub mod ui;
pub mod user;
pub mod voice;
pub mod voices;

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
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub use params::PARAMS;

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDDS",
    slug: "nirudds",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Dungeon synth ROMpler: sixteen parts, a 153 voice ROM of its own, 90s eras, dark reverbs and a cassette",
    clap_id: "io.github.nirucon.nirudds",
    clap_features: &["instrument", "synthesizer", "sampler", "stereo"],
    vst3_cid: [
        0x6e, 0x44, 0x53, 0x1d, 0x9a, 0x27, 0x4c, 0x85, 0xb1, 0x3f, 0x5d, 0xe0, 0x72, 0xa8, 0x19,
        0xc4,
    ],
    vst3_category: "Instrument|Synth|Sampler",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudds",
    lv2_class: "lv2:InstrumentPlugin",
};

pub struct NiruDds {
    pub engine: Engine,
    pub shared: Arc<Shared>,
    hand: Arc<Hand>,
    loader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for NiruDds {
    fn drop(&mut self) {
        self.hand.stop.store(true, Ordering::Release);
        if let Some(t) = self.loader.take() {
            let _ = t.join();
        }
    }
}

impl NiruDds {
    /// The loader's hand-off (tests).
    pub fn hand(&self) -> &Arc<Hand> {
        &self.hand
    }
}

/// The eight hardware knobs (CC 70 to 77): the four macros, the three
/// returns and the master.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(params::DARKNESS, "Darkness"),
    knob(params::AGE, "Age"),
    knob(params::SPACE, "Space"),
    knob(params::MOTION, "Motion"),
    knob(params::REV_RETURN, "Reverb"),
    knob(params::CHO_RETURN, "Chorus"),
    knob(params::DLY_RETURN, "Delay"),
    knob(params::MASTER, "Master"),
];

impl Plugin for NiruDds {
    fn hw_knobs() -> &'static [HwKnob] {
        &HW_KNOBS
    }
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }
    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }
    fn factory_presets() -> &'static [&'static str] {
        presets::FACTORY
    }
    fn editor() -> EditorSpec {
        layout::editor_spec()
    }
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn aux_outputs() -> &'static [&'static str] {
        &params::OUTPUT_NAMES
    }
    fn strings() -> &'static [&'static str] {
        &params::STRING_KEYS
    }
    fn preset_strings() -> &'static [usize] {
        // A performance brings its parts' own samples along.
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
    }
    fn scope_len() -> usize {
        engine::scope::END
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let hand = Arc::new(Hand::new());
        let mut engine = Engine::new(sr, shared.clone(), hand.clone());
        // Voices already made (in memory or in the disk cache) are there
        // from the first block; the loader makes the rest.
        let want = loader::wanted(&shared.snapshot());
        for v in 0..voices::COUNT {
            if loader::has(&want, v) && rom::cached(v) {
                if let Some(r) = rom::factory(v) {
                    engine.roms[v] = Some(r);
                    hand.handed.set(v);
                }
            }
        }
        let loader = loader::spawn(shared.clone(), hand.clone());
        NiruDds {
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
    fn lcd_note(shared: &Shared) -> String {
        ui::lcd_note(shared)
    }
    fn reduction_db(&self) -> f32 {
        self.engine.master.reduction_db
    }
    fn tail_samples(&self) -> u32 {
        if self.shared.get(params::REV_FREEZE) >= 0.5 {
            return u32::MAX;
        }
        (self.engine.tail_s() * self.engine.sample_rate()).min(u32::MAX as f32 / 2.0) as u32
    }
    fn self_noise(values: &[f32]) -> bool {
        values.get(params::ATMOS_KIND).is_some_and(|k| *k >= 0.5)
            || values.get(params::REV_FREEZE).is_some_and(|f| *f >= 0.5)
    }
    fn busy(&self) -> bool {
        !self.engine.idle()
    }
}

niruaudio::export_plugin!(NiruDds);
