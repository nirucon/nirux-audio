//! NIRUCOMP: Compressor with classic characters for drums, beats, vocals, bass and buses.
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
    name: "NIRUCOMP",
    slug: "nirucomp",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Compressor with classic characters for drums, beats, vocals, bass and buses",
    clap_id: "io.github.nirucon.nirucomp",
    clap_features: &["audio-effect", "compressor", "stereo"],
    vst3_cid: [
        0x3f, 0x2e, 0x87, 0xe2, 0x31, 0x21, 0x1d, 0x68, 0xef, 0x93, 0x3b, 0xca, 0xe8, 0x04, 0xd1,
        0x9c,
    ],
    vst3_category: "Fx|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirucomp",
    lv2_class: "lv2:CompressorPlugin",
};

pub struct NiruComp;

impl Plugin for NiruComp {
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
            tagline: "COMPRESSOR",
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
        NiruComp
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

niruaudio::export_plugin!(NiruComp);
