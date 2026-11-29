//! NIRUSTRIP: Vintage console channel strip: preamp, transformer, EQ and dynamics.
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
    name: "NIRUSTRIP",
    slug: "nirustrip",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Vintage console channel strip: preamp, transformer, EQ and dynamics",
    clap_id: "io.github.nirucon.nirustrip",
    clap_features: &["audio-effect", "gate", "transient-shaper", "stereo"],
    vst3_cid: [
        0x6e, 0xec, 0x2d, 0xc6, 0x9d, 0xa9, 0xde, 0x3b, 0x10, 0xa9, 0x5f, 0xa8, 0x1b, 0xea, 0xd2,
        0xcd,
    ],
    vst3_category: "Fx|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirustrip",
    lv2_class: "lv2:GatePlugin",
};

pub struct NiruStrip;

impl Plugin for NiruStrip {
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
            tagline: "CONSOLE",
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
    fn sidechain() -> bool {
        true
    }
    fn new(sr: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        let _ = sr;
        NiruStrip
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

niruaudio::export_plugin!(NiruStrip);
