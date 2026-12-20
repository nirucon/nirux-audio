//! NIRUSVARTSYNTH: the room is the instrument.
//!
//! Eight impossible resonating objects (a salt cistern, a corroded sky
//! plate, a lamp-lost mine shaft, ribs of iron, a bell of ice, a harp
//! strung over a well, bone flutes, a throat of basalt) are struck, bowed,
//! scraped or breathed into, and the bed can morph between two of them.
//! Two parts share them: VEIL, the bed (held, latched and slowly
//! evolving, with a PHANTOM sub that implies a root below it) and WRAITH,
//! the melody (glide, legato, mono), which makes the bed's object sing
//! along where the pitches relate. A SHADOW field of dark noise lies under
//! both with every played note carved out of it, the hall ducks under the
//! melody, and the GHOST remembers phrases and plays them back much later,
//! slower, softer, detuned and half forgotten. Drive (transformer, fuzz,
//! transistor), bit rot, an analog bucket-brigade echo with pitch drag, a
//! crumbling digital echo and a hall from a coffin to an abyss, with
//! freeze and a sinking tail. Everything is tuned to one root and scale.
//! Eight macros (K1 to K8 on the hardware standard), MIDI learn, pads for
//! Hold, Strike, Freeze, Ghost, Omen and the objects. CLAP and VST3, and
//! the standalone app `nirusvartsynth`.
pub mod display;
pub mod dsp;
pub mod engine;
pub mod fx;
pub mod ghost;
pub mod layout;
pub mod objects;
pub mod params;
pub mod shadow;
#[cfg(test)]
extern crate self as nirusvartsynth;
#[cfg(test)]
mod tests;
pub mod ui;
pub mod voice;

use engine::Engine;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::hw::{knob, HwKnob};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Note, NoteKind, Plugin, PluginInfo, PluginKind, Transport};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub use layout::{editor_spec, HEIGHT_PX, SCREEN, WIDTH_PX};
pub use params::PARAMS;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/presets/factory.rs"));

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSVARTSYNTH",
    slug: "nirusvartsynth",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Dark instrument where the room is the instrument: resonating objects, a carved shadow, a ghost",
    clap_id: "io.github.nirucon.nirusvartsynth",
    clap_features: &["instrument", "synthesizer", "ambient", "stereo"],
    vst3_cid: [
        0xa8, 0x3e, 0xaf, 0x54, 0x48, 0x9b, 0x4d, 0x1c, 0x87, 0x56, 0x55, 0xff, 0xf7, 0x4e, 0xdc,
        0xba,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirusvartsynth",
    lv2_class: "lv2:InstrumentPlugin",
};

/// Set by the standalone app before the editor is made: adds SETUP, PLAY,
/// RECORD, the MIDI input and the computer keys.
pub static STANDALONE: AtomicBool = AtomicBool::new(false);

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): the macros.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(VEIL_DEPTH, "Veil depth"),
    knob(SHADOW, "Shadow"),
    knob(ROT, "Rot"),
    knob(SPACE, "Space"),
    knob(WRAITH_BODY, "Wraith"),
    knob(GHOST, "Ghost"),
    knob(DRIVE, "Drive"),
    knob(DARKER, "Darker"),
];

/// Notes a block may carry (host notes plus the editor's).
const NOTE_ROOM: usize = 1024;

/// Whether MIDI learn owns controller `cc` (learned, or waiting).
pub fn learn_owns(shared: &Shared, cc: u8) -> bool {
    if shared
        .scope
        .get(display::S_LEARN_ARM)
        .is_some_and(|s| s.get() >= 1.0)
    {
        return true;
    }
    (0..ui::LEARN_WORDS).any(|k| shared.data_get(k) == cc as u32 + 1)
}

pub struct NiruSvartSynth {
    pub engine: Engine,
    shared: Arc<Shared>,
    ui_seen: [f32; 128],
    notes: Vec<Note>,
    was_playing: bool,
}

fn set(sc: &[niruaudio::shared::AtomicF32], slot: usize, v: f32) {
    if let Some(s) = sc.get(slot) {
        s.set(v);
    }
}

fn get(sc: &[niruaudio::shared::AtomicF32], slot: usize) -> f32 {
    sc.get(slot).map_or(0.0, |s| s.get())
}

impl NiruSvartSynth {
    /// MIDI learn: an armed macro takes the next controller; learned
    /// controllers move their macros.
    fn learn(&mut self, notes: &[Note]) {
        let sc = &self.shared.scope;
        for n in notes {
            let NoteKind::Cc(cc, v) = n.kind else {
                continue;
            };
            let armed = get(sc, display::S_LEARN_ARM) as usize;
            if (1..=8).contains(&armed) {
                let k = armed - 1;
                // One controller, one macro.
                for j in 0..ui::LEARN_WORDS {
                    if j != k && self.shared.data_get(j) == cc as u32 + 1 {
                        self.shared.data_set(j, 0);
                    }
                }
                self.shared.data_set(k, cc as u32 + 1);
                self.shared.mark_dirty_rt();
                set(sc, display::S_LEARN_ARM, 0.0);
                set(sc, display::S_LEARN_LAST, cc as f32);
                continue;
            }
            for k in 0..ui::LEARN_WORDS {
                if self.shared.data_get(k) == cc as u32 + 1 {
                    let p = layout::MACROS[k].0;
                    let plain = PARAMS[p].from_normalized(v);
                    self.engine.set(p, plain, self.engine.vals[p]);
                }
            }
        }
    }

    /// One block: the host's (or the app's) notes plus the editor's keys
    /// and pads and the app's PLAY.
    fn render(
        &mut self,
        values: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.learn(notes);
        let sc = &self.shared.scope;
        if STANDALONE.load(Ordering::Relaxed) && t.playing != self.was_playing {
            self.engine.play_bed(t.playing);
            set(sc, display::S_PIECE, if t.playing { 1.0 } else { 0.0 });
            self.was_playing = t.playing;
        }
        let pad = get(sc, display::S_UI_PAD);
        if pad >= 1.0 {
            set(sc, display::S_UI_PAD, 0.0);
            self.engine.pad(pad as u8, 0.8);
        }
        let ui_changed = sc.len() >= display::SLOTS
            && (0..128).any(|k| sc[display::S_UI_KEYS + k].get() != self.ui_seen[k]);
        if !ui_changed || notes.len() + 128 > self.notes.capacity() {
            // (A flood of notes skips the editor's: never allocate here.)
            self.engine.process(values, t, notes, l, r);
        } else {
            self.notes.clear();
            for k in 0..128 {
                let v = sc[display::S_UI_KEYS + k].get();
                if v == self.ui_seen[k] {
                    continue;
                }
                self.ui_seen[k] = v;
                let key = k as u8;
                let kind = if v > 0.0 {
                    NoteKind::On {
                        key,
                        velocity: v.min(1.0),
                    }
                } else {
                    NoteKind::Off { key, velocity: 0.0 }
                };
                self.notes.push(Note {
                    offset: 0,
                    kind,
                    channel: 0,
                });
            }
            self.notes.extend_from_slice(notes);
            let list = std::mem::take(&mut self.notes);
            self.engine.process(values, t, &list, l, r);
            self.notes = list;
        }
        let shared = &self.shared;
        self.engine.take_sets(|i, v| shared.set_from_audio(i, v));
        display::publish(&self.engine, &self.shared);
    }
}

impl Plugin for NiruSvartSynth {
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
        editor_spec()
    }
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn hw_knobs() -> &'static [HwKnob] {
        &HW_KNOBS
    }
    fn hw_knob_taken(shared: &Shared, cc: u8) -> bool {
        learn_owns(shared, cc)
    }
    fn data_len() -> usize {
        ui::LEARN_WORDS
    }
    fn presets_load_data() -> bool {
        // A preset is a sound: the learned controllers stay.
        false
    }
    fn scope_len() -> usize {
        display::SLOTS
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruSvartSynth {
            engine: Engine::new(sr.max(8000.0)),
            shared,
            ui_seen: [0.0; 128],
            notes: Vec::with_capacity(NOTE_ROOM),
            was_playing: false,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
        self.was_playing = false;
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.render(values, &ctx.transport, ctx.notes, l, r);
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == display::MAIN {
            display::draw(id, c, rect, shared, pal);
        } else {
            ui::draw(id, c, rect, shared, pal);
        }
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::MAIN {
            display::draw_background(id, c, rect, pal);
        }
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::MAIN {
            display::look(id, shared)
        } else {
            ui::look(id, shared)
        }
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }
    fn display_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
        ui::key(ev, shared)
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        if id == display::MAIN {
            display::help(x, y, rect)
        } else {
            ui::help(id, x, y, rect, shared)
        }
    }
    fn tail_samples(&self) -> u32 {
        (self.engine.tail_s * self.engine.sample_rate()).min(u32::MAX as f32 / 2.0) as u32
    }
}

/// The standalone app (`niruapp`): the engine played directly.
impl niruapp::AppPlugin for NiruSvartSynth {
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.render(values, transport, notes, l, r);
    }
    fn app_tempo(_values: &[f32]) -> f64 {
        // Nothing here counts bars; SYNC and the clock still see a tempo.
        120.0
    }
    fn standalone() {
        STANDALONE.store(true, Ordering::Release);
    }
    fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
        if let Some(t) = text {
            if niruaudio::plugin::load_session::<NiruSvartSynth>(shared, t) {
                return true;
            }
        }
        // A first start: a finished sound, ready for PLAY.
        let first = FACTORY
            .iter()
            .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true))
            .find(|p| p.name == APP_FIRST_PRESET);
        if let Some(p) = first {
            shared.apply(&p.values, &p.name, false);
        }
        false
    }
}

/// The preset a first start of the app opens with.
pub const APP_FIRST_PRESET: &str = "Lanternless Descent";

niruaudio::export_plugin!(NiruSvartSynth);
