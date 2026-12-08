//! NIRUREPAIR: audio repair for the NIRUX desktop. Spectral denoise with a
//! learned noise profile, mains hum removal (50 or 60 Hz, found by
//! itself), de-click, de-crackle, de-plosive and de-clip, with a switch to
//! hear only what is removed. The latency is fixed and reported. See
//! NOTES.md.
pub mod denoise;
pub mod display;
pub mod engine;
pub mod hum;
pub mod params;
pub mod restore;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-learn-and-clean.toml"),
    include_str!("../presets/03-gentle-hiss.toml"),
    include_str!("../presets/04-deep-clean.toml"),
    include_str!("../presets/05-hum-auto.toml"),
    include_str!("../presets/06-hum-50.toml"),
    include_str!("../presets/07-hum-60.toml"),
    include_str!("../presets/08-vinyl.toml"),
    include_str!("../presets/09-pops-only.toml"),
    include_str!("../presets/10-crackle.toml"),
    include_str!("../presets/11-vocal-plosives.toml"),
    include_str!("../presets/12-podcast.toml"),
    include_str!("../presets/13-declip.toml"),
    include_str!("../presets/14-declip-hot.toml"),
    include_str!("../presets/15-field-recording.toml"),
    include_str!("../presets/16-what-is-removed.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUREPAIR",
    slug: "nirurepair",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description:
        "Spectral denoise with learn, hum removal, de-click, de-crackle, de-plosive and de-clip",
    clap_id: "io.github.nirucon.nirurepair",
    clap_features: &["audio-effect", "restoration", "stereo"],
    vst3_cid: [
        0x9c, 0x3e, 0x5a, 0x71, 0x2b, 0x8d, 0x4f, 0x06, 0xa4, 0xc1, 0x7d, 0x2e, 0x8b, 0x5f, 0x3a,
        0x60,
    ],
    vst3_category: "Fx|Restoration",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirurepair",
    lv2_class: "lv2:UtilityPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 480.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 46.0;

pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    let toggle = |param, x, y, w, label| Widget::Toggle {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let (gy, gh) = (296.0, 168.0);
    let k = gy + 62.0;
    let s = gy + 124.0;
    let w = vec![
        Widget::Display {
            rect: R::new(16.0, 62.0, 720.0, 222.0),
            id: display::SPECTRUM,
        },
        Widget::Display {
            rect: R::new(746.0, 62.0, 218.0, 222.0),
            id: display::STATUS,
        },
        group(16.0, gy, 290.0, gh, "Denoise"),
        knob(DENOISE, 62.0, k, BIG, "Reduction"),
        knob(THRESHOLD, 160.0, k, SMALL, "Threshold"),
        knob(SMOOTHING, 250.0, k, SMALL, "Smoothing"),
        toggle(LEARN, 30.0, s, 262.0, "Learn noise"),
        group(316.0, gy, 180.0, gh, "Hum"),
        knob(HARMONICS, 406.0, k, SMALL, "Harmonics"),
        Widget::Switch {
            param: HUM,
            rect: R::new(326.0, s, 160.0, 22.0),
            label: "Hum",
        },
        group(506.0, gy, 330.0, gh, "Restore"),
        knob(DECLICK, 548.0, k, SMALL, "De-click"),
        knob(DECRACKLE, 626.0, k, SMALL, "De-crackle"),
        knob(DEPLOSIVE, 704.0, k, SMALL, "De-plosive"),
        knob(CLIP_LEVEL, 786.0, k, SMALL, "Clip level"),
        toggle(DECLIP, 746.0, s, 80.0, "De-clip"),
        Widget::Vu {
            meter: MeterSource::Input,
            rect: R::new(520.0, s - 12.0, 214.0, 40.0),
            label: "In",
        },
        group(846.0, gy, 118.0, gh, "Output"),
        knob(OUTPUT, 905.0, k, SMALL, "Output"),
        toggle(DELTA, 856.0, s, 98.0, "Delta"),
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "AUDIO REPAIR",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruRepair {
    engine: engine::Engine,
}

impl Plugin for NiruRepair {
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

    fn new(sample_rate: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        NiruRepair {
            engine: engine::Engine::new(sample_rate),
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, Some(ctx.shared), l, r);
    }

    /// The learned noise profile is saved with the project.
    fn data_len() -> usize {
        engine::DATA_LEN
    }

    /// The profile is learned on the audio thread and kept in the saved
    /// data, which LV2 does not carry: CLAP and VST3 only.
    fn lv2() -> bool {
        false
    }

    fn scope_len() -> usize {
        engine::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }

    fn display_look(_id: u32, shared: &Shared) -> u64 {
        display::look(shared)
    }

    fn latency(&self) -> u32 {
        engine::LATENCY as u32
    }

    fn tail_samples(&self) -> u32 {
        engine::LATENCY as u32
    }
}

niruaudio::export_plugin!(NiruRepair);

#[cfg(test)]
mod tests;
