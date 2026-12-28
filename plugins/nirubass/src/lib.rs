//! NIRUBASS: a physically modelled electric bass. Seven basses (P-Bass
//! with fingers, a pick or flatwounds, Rickenbacker with fingers or a
//! pick, Jazz Bass, fretless) in E, B and F# standard with four or five
//! strings, each strung for its tuning, played from MIDI through a
//! performer that picks the strings and frets. The output is a clean DI
//! for NIRURIG, with LOW END so F#0 reads on any speaker. CLAP and VST3,
//! and built into NIRUDAW. See NOTES.md for the design and the
//! measurements against CC0 DI recordings.
#![allow(clippy::needless_range_loop)]
pub mod analysis;
pub mod display;
pub mod engine;
pub mod gauges;
pub mod lowend;
pub mod params;
pub mod perform;
pub mod play;
pub mod string;
pub mod transients;
pub mod voices;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-p-bass-finger.toml"),
    include_str!("../presets/03-p-bass-pick.toml"),
    include_str!("../presets/04-rickenbacker-finger.toml"),
    include_str!("../presets/05-rickenbacker-pick.toml"),
    include_str!("../presets/06-jazz-bass.toml"),
    include_str!("../presets/07-p-bass-flatwound.toml"),
    include_str!("../presets/08-fretless.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUBASS",
    slug: "nirubass",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A modelled electric bass: P-Bass, Rickenbacker, Jazz, flatwound and fretless in E, B and F# standard",
    clap_id: "io.github.nirucon.nirubass",
    clap_features: &["instrument", "stereo"],
    vst3_cid: [
        0x6e, 0x1b, 0xa5, 0x53, 0x2f, 0x84, 0x4c, 0x0d, 0x9a, 0x71, 0x3e, 0xc8, 0x05, 0xbd, 0x62,
        0xf9,
    ],
    vst3_category: "Instrument",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirubass",
    lv2_class: "lv2:InstrumentPlugin",
};

pub const WIDTH_PX: f32 = 940.0;
pub const HEIGHT_PX: f32 = 492.0;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let group = |w: &mut Vec<Widget>, x: f32, y: f32, width: f32, h: f32, label| {
        w.push(Widget::Group {
            rect: R::new(x, y, width, h),
            label,
        })
    };
    let knobs =
        |w: &mut Vec<Widget>, x0: f32, y: f32, pitch: f32, items: &[(usize, &'static str)]| {
            for (i, &(param, label)) in items.iter().enumerate() {
                w.push(Widget::Knob {
                    param,
                    x: x0 + pitch * (i as f32 + 0.5),
                    y,
                    size: 36.0,
                    label,
                });
            }
        };
    // The neck.
    w.push(Widget::Display {
        rect: R::new(16.0, 58.0, 908.0, 128.0),
        id: display::MAIN,
    });
    // The bass and its strings.
    w.push(Widget::Switch {
        param: VOICE,
        rect: R::new(16.0, 196.0, 908.0, 26.0),
        label: "Voice",
    });
    w.push(Widget::Switch {
        param: TUNING,
        rect: R::new(16.0, 230.0, 270.0, 26.0),
        label: "Tuning",
    });
    w.push(Widget::Switch {
        param: STRINGS,
        rect: R::new(296.0, 230.0, 180.0, 26.0),
        label: "Strings",
    });
    w.push(Widget::Switch {
        param: WOUND,
        rect: R::new(486.0, 230.0, 438.0, 26.0),
        label: "Wound",
    });
    // Knobs: two rows of groups.
    let p = 76.0;
    let (y1, h) = (268.0, 104.0);
    let k1 = y1 + 54.0;
    group(&mut w, 16.0, y1, 4.0 * p + 16.0, h, "TONE");
    knobs(
        &mut w,
        24.0,
        k1,
        p,
        &[
            (TONE, "Tone"),
            (PICKUP, "Pickup"),
            (POSITION, "Pluck"),
            (AGE, "Age"),
        ],
    );
    let x = 16.0 + 4.0 * p + 16.0 + 12.0;
    group(&mut w, x, y1, 4.0 * p + 16.0, h, "HANDS");
    knobs(
        &mut w,
        x + 8.0,
        k1,
        p,
        &[
            (MUTE, "Mute"),
            (NOISE, "Noise"),
            (HUMANIZE, "Humanize"),
            (DYNAMICS, "Dynamics"),
        ],
    );
    let x = x + 4.0 * p + 16.0 + 12.0;
    group(&mut w, x, y1, 924.0 - x, h, "PLAY");
    knobs(
        &mut w,
        x + 8.0,
        k1,
        (924.0 - x - 16.0) / 3.0,
        &[(BEND, "Bend"), (DEAD_BELOW, "Dead Below"), (A4, "A4")],
    );
    let (y2, k2) = (y1 + h + 10.0, y1 + h + 10.0 + 54.0);
    let lw = 3.0 * p + 16.0;
    group(&mut w, 16.0, y2, lw, h, "LOW END");
    knobs(
        &mut w,
        24.0,
        k2,
        p,
        &[(LOW_END, "Low End"), (LOW_CUT, "Low Cut")],
    );
    // How the bassist reads overlapping and low notes.
    let x = 16.0 + lw + 12.0;
    let nw = 260.0;
    group(&mut w, x, y2, nw, h, "NOTES");
    w.push(Widget::Switch {
        param: LEGATO,
        rect: R::new(x + 8.0, y2 + 26.0, nw - 16.0, 26.0),
        label: "Legato",
    });
    w.push(Widget::Switch {
        param: LOW_NOTES,
        rect: R::new(x + 8.0, y2 + 62.0, nw - 16.0, 26.0),
        label: "Low Notes",
    });
    let x = x + nw + 12.0;
    group(&mut w, x, y2, 924.0 - x, h, "OUTPUT");
    knobs(&mut w, x + 8.0, k2, p, &[(OUTPUT, "Output")]);
    w.push(Widget::Vu {
        meter: niruaudio::gui::editor::MeterSource::Output,
        rect: R::new(
            x + 8.0 + p + 12.0,
            y2 + 22.0,
            924.0 - x - p - 36.0,
            h - 32.0,
        ),
        label: "DI",
    });
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "MODELLED ELECTRIC BASS",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruBass {
    engine: engine::Engine,
    shared: Arc<Shared>,
}

impl NiruBass {
    pub fn engine(&mut self) -> &mut engine::Engine {
        &mut self.engine
    }
}

impl Plugin for NiruBass {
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
    fn note_names() -> &'static [(u8, &'static str)] {
        play::KEYSWITCH_NAMES
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruBass {
            engine: engine::Engine::new(sr, Box::new(play::Bassist::new(sr))),
            shared,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let _dn = niruaudio::dsp::DenormalGuard::new();
        self.engine.process(values, ctx.notes, l, r);
        display::publish(&self.engine, &self.shared);
    }
    fn lcd_note(shared: &Shared) -> String {
        let v: Vec<f32> = (0..COUNT).map(|i| shared.get(i)).collect();
        let s = engine::Settings::from_values(&v);
        format!(
            "{} STANDARD, {} STRINGS",
            s.layout.tuning.name(),
            s.layout.strings
        )
    }
    fn scope_len() -> usize {
        display::SLOTS
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_help(_id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        display::help(x, y, rect, shared)
    }
    fn busy(&self) -> bool {
        self.engine.busy()
    }
    fn tail_samples(&self) -> u32 {
        // A released note is damped within a few tenths of a second; an
        // open low string left ringing takes longer (`busy` covers it).
        (self.shared.sample_rate.get() * 1.0) as u32
    }
}

niruaudio::export_plugin!(NiruBass);

#[cfg(test)]
mod tests;
