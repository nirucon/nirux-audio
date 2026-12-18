//! NIRUDRONE: a generative drone instrument that evolves and never repeats.
//!
//! Hold one key or a chord and each note grows layers that live on their
//! own: sixteen breathing, drifting overtones, a sub tone under the lowest
//! note, air tuned to the notes (with a free wind across them) and bowed
//! metal resonances; since 2.0 also a cloud of grains, a decaying choir, an
//! abyss tone, strings in feedback and weather. A slow tide, wandering
//! walks over minutes and optional rare events keep it moving; the Arc
//! turns it into a piece over minutes (Descent, Ritual Rising, Storm and
//! Void, Ebb, Long Night). Five macros (Darkness, Texture, Motion,
//! Distance, Decay) are the main controls. Everything random follows the
//! Seed, so a project plays the same way every time. CLAP and VST3, and
//! the standalone app `nirudrone`.
pub mod display;
pub mod layout;
pub use niruaudio::engines::drone::arc;
pub use niruaudio::engines::drone::dsp;
pub use niruaudio::engines::drone::engine;
pub use niruaudio::engines::drone::fx;
pub use niruaudio::engines::drone::params;
pub use niruaudio::engines::drone::scale;
#[cfg(test)]
mod tests;
pub mod ui;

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
    name: "NIRUDRONE",
    slug: "nirudrone",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Generative drone instrument: living, evolving drones from one key or a chord",
    clap_id: "io.github.nirucon.nirudrone",
    clap_features: &["instrument", "synthesizer", "ambient", "stereo"],
    vst3_cid: [
        0xd7, 0xc6, 0x7e, 0x67, 0xc0, 0xf2, 0x7e, 0xe1, 0xcc, 0xdf, 0x61, 0xe5, 0x8e, 0x16, 0x4e,
        0x05,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudrone",
    lv2_class: "lv2:InstrumentPlugin",
};

/// Set by the standalone app before the editor is made: adds SETUP, PLAY,
/// RECORD, the MIDI input and the computer keys.
pub static STANDALONE: AtomicBool = AtomicBool::new(false);

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): the five
/// macros, the Arc's depth, the space and the output.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(DARKNESS, "Darkness"),
    knob(TEXTURE, "Texture"),
    knob(MOTION, "Motion"),
    knob(DISTANCE, "Distance"),
    knob(WEAR, "Decay"),
    knob(ARC_DEPTH, "Arc depth"),
    knob(SPACE, "Space"),
    knob(OUTPUT, "Output"),
];

/// Notes a block may carry (host notes plus the editor's).
const NOTE_ROOM: usize = 1024;

pub struct NiruDrone {
    pub engine: Engine,
    shared: Arc<Shared>,
    /// The editor's held keys as last seen.
    ui_seen: [f32; 128],
    notes: Vec<Note>,
    /// The app's PLAY: the note it holds (None: not playing a piece).
    piece: Option<u8>,
    was_playing: bool,
}

impl NiruDrone {
    /// The note PLAY holds: the key's root in the second octave (F#1 to
    /// F2, so every root sits low).
    fn piece_key(&self, values: &[f32]) -> u8 {
        let root = if values[KEY] >= 0.5 {
            (values[KEY].round() as u8 - 1).min(11)
        } else {
            self.engine.life.key_root
        };
        if root >= 6 {
            24 + root
        } else {
            36 + root
        }
    }

    /// One block: the host's (or the app's) notes plus the editor's held
    /// keys and the app's PLAY.
    fn render(
        &mut self,
        values: &[f32],
        t: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let sc = &self.shared.scope;
        let mut extra: [Option<NoteKind>; 4] = [None; 4];
        let mut ne = 0;
        // PLAY in the app: the piece from the key's root.
        if STANDALONE.load(Ordering::Relaxed) {
            if t.playing && !self.was_playing {
                self.engine.arc_restart();
                let key = self.piece_key(values);
                self.piece = Some(key);
                extra[ne] = Some(NoteKind::On { key, velocity: 0.8 });
                ne += 1;
                set(sc, display::S_PIECE, 1.0);
            } else if !t.playing && self.was_playing {
                if let Some(key) = self.piece.take() {
                    extra[ne] = Some(NoteKind::Off { key, velocity: 0.0 });
                    ne += 1;
                }
                set(sc, display::S_PIECE, 0.0);
            } else if t.playing && self.piece.is_some() && self.engine.life.arc_done {
                // The piece is over: let it ring out and stop.
                if let Some(key) = self.piece.take() {
                    extra[ne] = Some(NoteKind::Off { key, velocity: 0.0 });
                    ne += 1;
                }
                set(sc, display::S_PIECE, 2.0);
            }
            self.was_playing = t.playing;
        }
        let ui_changed = sc.len() >= display::SLOTS
            && (0..128).any(|k| sc[display::S_UI_KEYS + k].get() != self.ui_seen[k]);
        if ne == 0 && !ui_changed {
            self.engine.process(values, t, notes, l, r);
            return;
        }
        if notes.len() + 128 + ne > self.notes.capacity() {
            // Never allocate here: a flood of notes skips the editor's.
            self.engine.process(values, t, notes, l, r);
            return;
        }
        self.notes.clear();
        for k in extra.iter().take(ne).flatten() {
            self.notes.push(Note {
                offset: 0,
                kind: *k,
                channel: 0,
            });
        }
        if ui_changed {
            for k in 0..128 {
                let v = sc[display::S_UI_KEYS + k].get();
                let was = self.ui_seen[k];
                if v == was {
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
        }
        self.notes.extend_from_slice(notes);
        let list = std::mem::take(&mut self.notes);
        self.engine.process(values, t, &list, l, r);
        self.notes = list;
    }
}

fn set(sc: &[niruaudio::shared::AtomicF32], slot: usize, v: f32) {
    if let Some(s) = sc.get(slot) {
        s.set(v);
    }
}

impl Plugin for NiruDrone {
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
    fn scope_len() -> usize {
        display::SLOTS
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruDrone {
            engine: Engine::new(sr.max(8000.0)),
            shared,
            ui_seen: [0.0; 128],
            notes: Vec::with_capacity(NOTE_ROOM),
            piece: None,
            was_playing: false,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.render(values, &ctx.transport, ctx.notes, l, r);
        display::publish(&self.engine, &self.shared);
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
impl niruapp::AppPlugin for NiruDrone {
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.render(values, transport, notes, l, r);
        display::publish(&self.engine, &self.shared);
    }
    fn app_tempo(_values: &[f32]) -> f64 {
        // Bars of the Arc and the tide's bars count at 120 BPM without a
        // MIDI clock.
        120.0
    }
    fn standalone() {
        STANDALONE.store(true, Ordering::Release);
    }
    fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
        if let Some(t) = text {
            if niruaudio::plugin::load_session::<NiruDrone>(shared, t) {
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
pub const APP_FIRST_PRESET: &str = "Ashen Procession";

niruaudio::export_plugin!(NiruDrone);
