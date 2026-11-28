//! NIRUMASTER: Mastering chain: EQ, multiband and glue compression, saturation, stereo, true-peak limiter, loudness meters and dither.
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
    name: "NIRUMASTER",
    slug: "nirumaster",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Mastering chain: EQ, multiband and glue compression, saturation, stereo, true-peak limiter, loudness meters and dither",
    clap_id: "io.github.nirucon.nirumaster",
    clap_features: &["audio-effect", "mastering", "limiter", "stereo"],
    vst3_cid: [0x92, 0xd3, 0xd4, 0xec, 0xe3, 0xfd, 0x45, 0x1f, 0x88, 0x7e, 0x79, 0xdf, 0xbc, 0x93, 0xf2, 0x48],
    vst3_category: "Fx|Mastering|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirumaster",
    lv2_class: "lv2:DynamicsPlugin",
};

pub struct NiruMaster;

impl Plugin for NiruMaster {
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
            tagline: "MASTERING",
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
        NiruMaster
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

niruaudio::export_plugin!(NiruMaster);
