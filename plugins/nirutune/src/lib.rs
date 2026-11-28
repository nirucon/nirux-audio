//! NIRUTUNE: Natural pitch correction for vocals and instruments, live or edited note by note.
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
    name: "NIRUTUNE",
    slug: "nirutune",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Natural pitch correction for vocals and instruments, live or edited note by note",
    clap_id: "io.github.nirucon.nirutune",
    clap_features: &["audio-effect", "pitch-correction", "mono", "stereo"],
    vst3_cid: [
        0x78, 0x07, 0x60, 0x38, 0x9f, 0x5e, 0x4d, 0x1c, 0x8e, 0x6a, 0xea, 0xd3, 0x01, 0x8a, 0x82,
        0x24,
    ],
    vst3_category: "Fx|Pitch Shift",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirutune",
    lv2_class: "lv2:PitchPlugin",
};

pub struct NiruTune;

impl Plugin for NiruTune {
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
            tagline: "PITCH CORRECTION",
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
        NiruTune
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

niruaudio::export_plugin!(NiruTune);
