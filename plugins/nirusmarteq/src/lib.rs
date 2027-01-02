//! NIRUSMARTEQ: an EQ that listens. Pick what the channel is (ROLE) and
//! the genre it is for (STYLE), play 15 seconds and press LEARN: it
//! compares the track's long-term spectrum with the role's target curve
//! for the style and proposes a few bands (at most six: cuts, shelves,
//! bells, a low or high cut), each with a short reason ("mud at 250 Hz").
//! AMOUNT scales the proposal, every band can be switched off, A/B
//! compares with the input at the same loudness, and KEEP makes it a
//! plain static EQ (the cost of NIRUEQ's sections) to edit, save as a
//! preset, or send to NIRUEQ. SAVE STYLE keeps a channel's sound as an
//! own style (OWN) for the role.
//!
//! CLAP and VST3 (LEARN needs the editor and the sound in one place, so
//! no LV2). The analysis runs on the instance's learn thread: the audio
//! thread only copies the input into a lock-free ring while LEARN
//! listens. See NOTES.md for the targets and the design.
//!
//! Step 2 (linked groups) and step 3 (dynamic bands) are not here; the
//! data words keep a group id for step 2 (`learn::data::GROUP`).
#![allow(clippy::needless_range_loop)]
pub mod analysis;
pub mod api;
pub mod eq;
pub mod export;
pub mod learn;
pub mod params;
pub mod propose;
pub mod styles;
pub mod targets;
pub mod testkit;
pub mod ui;

use analysis::NB;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-black-metal-guitar.toml"),
    include_str!("../presets/03-doom-guitar-wall.toml"),
    include_str!("../presets/04-post-black-tremolo.toml"),
    include_str!("../presets/05-growl-vocal.toml"),
    include_str!("../presets/06-black-metal-shriek.toml"),
    include_str!("../presets/07-ritual-chant.toml"),
    include_str!("../presets/08-shaman-drum.toml"),
    include_str!("../presets/09-black-metal-kick.toml"),
    include_str!("../presets/10-post-black-overheads.toml"),
    include_str!("../presets/11-doom-bass.toml"),
    include_str!("../presets/12-dark-ambient-drone.toml"),
    include_str!("../presets/13-death-industrial-texture.toml"),
    include_str!("../presets/14-ambient-pad.toml"),
    include_str!("../presets/15-dark-mix-bus.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSMARTEQ",
    slug: "nirusmarteq",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description:
        "An EQ that listens: proposes a few bands for the channel's role and genre, with reasons",
    clap_id: "io.github.nirucon.nirusmarteq",
    clap_features: &["audio-effect", "equalizer", "analyzer", "stereo"],
    vst3_cid: [
        0x4e, 0x53, 0x4d, 0x45, 0x51, 0x7a, 0x41, 0x2d, 0x9b, 0x13, 0x55, 0xc8, 0x02, 0x6e, 0xa4,
        0x71,
    ],
    vst3_category: "Fx|EQ|Analyzer",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirusmarteq",
    lv2_class: "lv2:EQPlugin",
};

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let mut w = vec![
        Widget::Display {
            rect: R::new(16.0, 60.0, 948.0, 214.0),
            id: ui::CURVE,
        },
        Widget::Display {
            rect: R::new(16.0, 282.0, 552.0, 196.0),
            id: ui::LIST,
        },
        Widget::Display {
            rect: R::new(576.0, 282.0, 188.0, 196.0),
            id: ui::ACTIONS,
        },
        Widget::Group {
            rect: R::new(772.0, 282.0, 192.0, 196.0),
            label: "",
        },
        knob(AMOUNT, 820.0, 334.0, 48.0, "Amount"),
        knob(OUTPUT, 916.0, 338.0, 40.0, "Output"),
        Widget::Toggle {
            param: BYPASS,
            rect: R::new(786.0, 400.0, 164.0, 22.0),
            label: "A/B",
        },
        Widget::Toggle {
            param: MATCH,
            rect: R::new(786.0, 446.0, 164.0, 22.0),
            label: "Level match",
        },
        Widget::Display {
            rect: R::new(16.0, 486.0, 948.0, 98.0),
            id: ui::PICK,
        },
    ];
    let gw = (948.0 - 5.0 * 7.2) / 6.0;
    for b in 0..BANDS {
        let x = 16.0 + b as f32 * (gw + 7.2);
        w.push(Widget::Group {
            rect: R::new(x, 592.0, gw, 100.0),
            label: BAND_LABELS[b],
        });
        let step = gw / 3.0;
        w.push(knob(band(b, B_FREQ), x + step * 0.5, 648.0, 36.0, "Freq"));
        w.push(knob(band(b, B_GAIN), x + step * 1.5, 648.0, 36.0, "Gain"));
        w.push(knob(band(b, B_Q), x + step * 2.5, 648.0, 36.0, "Q"));
    }
    EditorSpec {
        width: 980.0,
        height: 704.0,
        tagline: "THE EQ THAT LISTENS",
        logo: Some("NIRU SMART EQ"),
        widgets: w,
        ..Default::default()
    }
}

const BAND_LABELS: [&str; BANDS] = ["Band 1", "Band 2", "Band 3", "Band 4", "Band 5", "Band 6"];

pub struct NiruSmartEq {
    eq: eq::Eq,
    ring: Arc<learn::Ring>,
    spectrum: [f32; NB],
    has_spectrum: bool,
    data_gen: u64,
    listening: bool,
    _worker: learn::Worker,
}

impl NiruSmartEq {
    /// The ring LEARN reads (tests).
    pub fn ring(&self) -> &learn::Ring {
        &self.ring
    }
}

impl Plugin for NiruSmartEq {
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
    fn lv2() -> bool {
        false
    }
    fn data_len() -> usize {
        learn::data::WORDS
    }
    fn presets_load_data() -> bool {
        // What LEARN heard belongs to the track, not to a preset.
        false
    }
    fn strings() -> &'static [&'static str] {
        &STRING_KEYS
    }
    fn preset_strings() -> &'static [usize] {
        &PRESET_STRINGS
    }
    fn preview() -> bool {
        false
    }
    fn scope_len() -> usize {
        learn::scope::LEN
    }
    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        // Half a second: the learn thread reads every 40 ms.
        let ring = Arc::new(learn::Ring::new((sr * 0.5) as usize));
        let worker = learn::spawn(shared.clone(), ring.clone());
        NiruSmartEq {
            eq: eq::Eq::new(sr),
            ring,
            spectrum: [analysis::FLOOR; NB],
            has_spectrum: false,
            data_gen: u64::MAX,
            listening: false,
            _worker: worker,
        }
    }
    fn reset(&mut self) {
        self.eq.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let s = ctx.shared;
        self.listening = learn::listening(s);
        if self.listening {
            self.ring.push(l, r);
        }
        let g = s.data_gen.load(Ordering::Acquire);
        if g != self.data_gen {
            self.data_gen = g;
            self.has_spectrum = learn::spectrum_into(s, &mut self.spectrum);
            self.eq.touch();
        }
        let spec = self.has_spectrum.then_some(&self.spectrum);
        self.eq.process(values, spec, l, r);
        if let Some(a) = s.scope.get(learn::scope::MATCH_DB) {
            a.set(niruaudio::dsp::gain_to_db(self.eq.match_now()));
        }
    }
    fn busy(&self) -> bool {
        self.listening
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
}

niruaudio::export_plugin!(NiruSmartEq);

#[cfg(test)]
mod tests;
