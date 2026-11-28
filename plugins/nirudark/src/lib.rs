//! NIRUDARK: Obscure dark ambient and death industrial effects for anything: grains, smears, metal, rust, rituals.
//! (A skeleton, to be replaced.)
use niruaudio::dsp::db_to_gain;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::{ParamInfo, Unit};
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use std::sync::Arc;

pub static PARAMS: [ParamInfo; 1] = [ParamInfo::float(
    "output",
    "Output",
    "Output",
    -18.0,
    18.0,
    0.0,
    Unit::Db,
)];

pub static FACTORY: &[&str] = &[include_str!("../presets/01-init.toml")];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDARK",
    slug: "nirudark",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Obscure dark ambient and death industrial effects for anything: grains, smears, metal, rust, rituals",
    clap_id: "io.github.nirucon.nirudark",
    clap_features: &["audio-effect", "glitch", "granular", "stereo"],
    vst3_cid: [0x2a, 0xc8, 0x5c, 0xbd, 0x1b, 0x2a, 0x4a, 0xcb, 0xb7, 0xe2, 0x94, 0xcc, 0xe5, 0x2c, 0xb9, 0xaf],
    vst3_category: "Fx|Modulation|Reverb",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudark",
    lv2_class: "lv2:SpectralPlugin",
};

pub struct NiruDark;

impl Plugin for NiruDark {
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
        EditorSpec {
            width: 820.0,
            height: 480.0,
            tagline: "DARK MATTER",
            widgets: vec![Widget::Knob {
                param: 0,
                x: 410.0,
                y: 260.0,
                size: 80.0,
                label: "Output",
            }],
            ..Default::default()
        }
    }
    fn new(sr: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        let _ = sr;
        NiruDark
    }
    fn reset(&mut self) {}
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let _ = ctx;
        let g = db_to_gain(values[0]);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            *a *= g;
            *b *= g;
        }
    }
}

niruaudio::export_plugin!(NiruDark);
