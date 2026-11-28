//! NIRUSPACE: Convolution reverb with your own impulse responses and a tool to record them.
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
    name: "NIRUSPACE",
    slug: "niruspace",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Convolution reverb with your own impulse responses and a tool to record them",
    clap_id: "io.github.nirucon.niruspace",
    clap_features: &["audio-effect", "reverb", "stereo"],
    vst3_cid: [
        0xba, 0x80, 0xfb, 0xfb, 0xdd, 0x39, 0x4c, 0x5e, 0x93, 0x03, 0x53, 0xcc, 0x39, 0xaa, 0x7f,
        0x80,
    ],
    vst3_category: "Fx|Reverb",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruspace",
    lv2_class: "lv2:ReverbPlugin",
};

pub struct NiruSpace;

impl Plugin for NiruSpace {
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
            tagline: "CONVOLUTION SPACE",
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
        NiruSpace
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

niruaudio::export_plugin!(NiruSpace);
