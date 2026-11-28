//! NIRUTUNER: Tuner for guitar and bass with a strobe and alternate tunings.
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
    name: "NIRUTUNER",
    slug: "nirutuner",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Tuner for guitar and bass with a strobe and alternate tunings",
    clap_id: "io.github.nirucon.nirutuner",
    clap_features: &["audio-effect", "analyzer", "utility", "mono"],
    vst3_cid: [
        0x54, 0xbe, 0x83, 0xee, 0x91, 0x01, 0x47, 0x13, 0x9a, 0x9b, 0x97, 0x34, 0x5f, 0xd5, 0x93,
        0x25,
    ],
    vst3_category: "Fx|Analyzer",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirutuner",
    lv2_class: "lv2:AnalyserPlugin",
};

pub struct NiruTuner;

impl Plugin for NiruTuner {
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
            tagline: "TUNER",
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
        NiruTuner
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

niruaudio::export_plugin!(NiruTuner);
