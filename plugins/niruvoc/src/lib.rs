//! NIRUVOC: Vocal chain: resonance suppressor, de-esser, leveller and presets for heavy vocals.
//! (A skeleton: a pass-through with an output level, to be replaced.)
use niruaudio::dsp::db_to_gain;
use niruaudio::gui::canvas::R;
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
    name: "NIRUVOC",
    slug: "niruvoc",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description:
        "Vocal chain: resonance suppressor, de-esser, leveller and presets for heavy vocals",
    clap_id: "io.github.nirucon.niruvoc",
    clap_features: &["audio-effect", "compressor", "equalizer", "stereo"],
    vst3_cid: [
        0x1b, 0xfa, 0xbf, 0x07, 0x27, 0xd4, 0x4b, 0x41, 0x81, 0x75, 0x0a, 0xed, 0x68, 0x66, 0xed,
        0xe6,
    ],
    vst3_category: "Fx|Dynamics|EQ",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruvoc",
    lv2_class: "lv2:DynamicsPlugin",
};

pub struct NiruVoc;

impl Plugin for NiruVoc {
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
            tagline: "VOCAL CHAIN",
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
    fn new(_sr: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        NiruVoc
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

niruaudio::export_plugin!(NiruVoc);

#[allow(dead_code)]
fn _unused(_: R) {}
