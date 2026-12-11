//! NIRUDRONE: a generative drone instrument that evolves and never repeats.
//!
//! Hold one key or a chord and each note grows four layers that live on
//! their own: sixteen breathing, drifting overtones, a sub tone under the
//! lowest note, air tuned to the notes (with a free wind across them) and
//! bowed metal resonances. A slow tide, wandering walks over minutes and
//! optional rare events (distant hits, chimes, swells) keep it moving;
//! everything random follows the Seed, so a project plays the same way
//! every time. Then a filter, tape drive and age, width and its own space.
//! CLAP and VST3.
pub mod display;
pub use niruaudio::engines::drone::dsp;
pub use niruaudio::engines::drone::engine;
pub use niruaudio::engines::drone::fx;
pub use niruaudio::engines::drone::params;
#[cfg(test)]
mod tests;

use engine::Engine;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-sunless-deep.toml"),
    include_str!("../presets/03-the-long-dark.toml"),
    include_str!("../presets/04-void-hymn.toml"),
    include_str!("../presets/05-event-horizon.toml"),
    include_str!("../presets/06-dead-star.toml"),
    include_str!("../presets/07-cathedral-of-ash.toml"),
    include_str!("../presets/08-nave-of-bells.toml"),
    include_str!("../presets/09-crypt-organum.toml"),
    include_str!("../presets/10-blood-offering.toml"),
    include_str!("../presets/11-bone-circle.toml"),
    include_str!("../presets/12-runestone.toml"),
    include_str!("../presets/13-birch-and-frost.toml"),
    include_str!("../presets/14-mead-hall-ghosts.toml"),
    include_str!("../presets/15-polar-night.toml"),
    include_str!("../presets/16-glacier-voice.toml"),
    include_str!("../presets/17-iron-lung.toml"),
    include_str!("../presets/18-furnace-hymn.toml"),
    include_str!("../presets/19-rust-choir.toml"),
    include_str!("../presets/20-veil-of-mourning.toml"),
];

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

pub const WIDTH_PX: f32 = 820.0;
pub const HEIGHT_PX: f32 = 480.0;
/// The life screen.
pub const SCREEN: R = R::new(16.0, 62.0, 600.0, 134.0);

type Column = (usize, &'static str, Option<(usize, &'static str)>);

/// A group of small knobs in two rows.
fn small_group(w: &mut Vec<Widget>, x: f32, label: &'static str, cols: &[Column]) -> f32 {
    const Y: f32 = 324.0;
    const PITCH: f32 = 56.0;
    let width = 16.0 + PITCH * cols.len() as f32;
    w.push(Widget::Group {
        rect: R::new(x, Y, width, 148.0),
        label,
    });
    for (c, (p, l, below)) in cols.iter().enumerate() {
        let cx = x + 8.0 + PITCH * (c as f32 + 0.5);
        w.push(Widget::Knob {
            param: *p,
            x: cx,
            y: Y + 52.0,
            size: 30.0,
            label: l,
        });
        if let Some((p2, l2)) = below {
            w.push(Widget::Knob {
                param: *p2,
                x: cx,
                y: Y + 116.0,
                size: 30.0,
                label: l2,
            });
        }
    }
    x + width
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w = vec![
        Widget::Display {
            rect: SCREEN,
            id: display::MAIN,
        },
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(628.0, 62.0, 176.0, 134.0),
            label: "Output",
        },
        Widget::Group {
            rect: R::new(16.0, 206.0, 476.0, 110.0),
            label: "DRONE",
        },
        Widget::Group {
            rect: R::new(500.0, 206.0, 304.0, 110.0),
            label: "ENVELOPE",
        },
    ];
    let row = 270.0;
    for (k, (p, l)) in [
        (EVOLUTION, "Evolution"),
        (DARKNESS, "Darkness"),
        (DENSITY, "Density"),
        (MOTION, "Motion"),
        (WIDTH, "Width"),
        (SEED, "Seed"),
        (SYNC, "Tide"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(Widget::Knob {
            param: p,
            x: 57.0 + 66.0 * k as f32,
            y: row,
            size: 44.0,
            label: l,
        });
    }
    for (k, (p, l)) in [(ATTACK, "Attack"), (RELEASE, "Release"), (OCTAVE, "Octave")]
        .into_iter()
        .enumerate()
    {
        w.push(Widget::Knob {
            param: p,
            x: 544.0 + 70.0 * k as f32,
            y: row,
            size: 44.0,
            label: l,
        });
    }
    w.push(Widget::Toggle {
        param: HOLD,
        rect: R::new(726.0, row - 12.0, 64.0, 24.0),
        label: "Hold",
    });
    let x = small_group(
        &mut w,
        16.0,
        "LAYERS",
        &[
            (HARMONIC, "Harmonic", Some((SPECTRUM, "Spectrum"))),
            (SUB, "Sub", Some((SUB_OCT, "Sub Oct"))),
            (AIR, "Air", Some((AIR_TUNE, "Tuned"))),
            (METAL, "Metal", Some((METAL_KIND, "Kind"))),
            (EVENTS, "Events", Some((EVENT_KIND, "Type"))),
            (EVENT_RATE, "Spacing", None),
        ],
    );
    let x = small_group(
        &mut w,
        x + 8.0,
        "TONE",
        &[
            (CUTOFF, "Cutoff", Some((RESONANCE, "Reso"))),
            (DRIVE, "Drive", Some((AGE, "Age"))),
        ],
    );
    let x = small_group(
        &mut w,
        x + 8.0,
        "SPACE",
        &[
            (SPACE, "Space", Some((SIZE, "Size"))),
            (DECAY, "Decay", None),
        ],
    );
    let ox = x + 8.0;
    let ow = WIDTH_PX - 16.0 - ox;
    w.push(Widget::Group {
        rect: R::new(ox, 324.0, ow, 148.0),
        label: "OUTPUT",
    });
    w.push(Widget::Knob {
        param: OUTPUT,
        x: ox + ow * 0.5,
        y: 404.0,
        size: 56.0,
        label: "Level",
    });
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "GENERATIVE DRONES",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruDrone {
    pub engine: Engine,
    shared: Arc<Shared>,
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
    fn scope_len() -> usize {
        display::SLOTS
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruDrone {
            engine: Engine::new(sr.max(8000.0)),
            shared,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, &ctx.transport, ctx.notes, l, r);
        display::publish(&self.engine, &self.shared);
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::draw_background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_help(_id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        display::help(x, y, rect)
    }
    fn tail_samples(&self) -> u32 {
        (self.engine.tail_s * self.engine.sample_rate()).min(u32::MAX as f32 / 2.0) as u32
    }
}

niruaudio::export_plugin!(NiruDrone);
