//! NIRULOFI: Lo-fi degradation: radio, phone, vinyl, sampler and broken media.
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
    name: "NIRULOFI",
    slug: "nirulofi",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Lo-fi degradation: radio, phone, vinyl, sampler and broken media",
    clap_id: "io.github.nirucon.nirulofi",
    clap_features: &["audio-effect", "distortion", "filter", "stereo"],
    vst3_cid: [
        0x8a, 0x48, 0x65, 0x23, 0x14, 0x7f, 0xb7, 0x25, 0x08, 0x5c, 0x0c, 0xae, 0x83, 0x10, 0x50,
        0x2b,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirulofi",
    lv2_class: "lv2:DistortionPlugin",
};

pub struct NiruLofi;

impl Plugin for NiruLofi {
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
            tagline: "LO-FI MEDIA",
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
        NiruLofi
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

niruaudio::export_plugin!(NiruLofi);
