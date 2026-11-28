//! NIRUMIX: Mixing assistant: every track's balance, frequencies and masking in one view, with fixes and optional AI advice.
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
    name: "NIRUMIX",
    slug: "nirumix",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Mixing assistant: every track's balance, frequencies and masking in one view, with fixes and optional AI advice",
    clap_id: "io.github.nirucon.nirumix",
    clap_features: &["audio-effect", "analyzer", "equalizer", "stereo"],
    vst3_cid: [0xdf, 0x96, 0xab, 0xce, 0x07, 0x3b, 0x43, 0xfb, 0x99, 0x79, 0xe7, 0xd9, 0xca, 0x8c, 0x61, 0x75],
    vst3_category: "Fx|Analyzer|EQ",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirumix",
    lv2_class: "lv2:AnalyserPlugin",
};

pub struct NiruMix;

impl Plugin for NiruMix {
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
            tagline: "MIX ASSISTANT",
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
    fn lv2() -> bool {
        false
    }
    fn new(_sr: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        NiruMix
    }
    fn reset(&mut self) {}
    fn process(&mut self, values: &[f32], _ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let g = db_to_gain(values[0]);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            *a *= g;
            *b *= g;
        }
    }
}

niruaudio::export_plugin!(NiruMix);
