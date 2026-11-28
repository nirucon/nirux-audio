//! NIRUVERB: Dark reverb: rooms and plates to cathedrals, caves and the abyss.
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
    name: "NIRUVERB",
    slug: "niruverb",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Dark reverb: rooms and plates to cathedrals, caves and the abyss",
    clap_id: "io.github.nirucon.niruverb",
    clap_features: &["audio-effect", "reverb", "stereo"],
    vst3_cid: [
        0x5f, 0x2a, 0x3c, 0xdb, 0x5e, 0x7d, 0x4c, 0xcc, 0x98, 0x0a, 0xfc, 0x97, 0x8e, 0x75, 0x37,
        0xd4,
    ],
    vst3_category: "Fx|Reverb",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruverb",
    lv2_class: "lv2:ReverbPlugin",
};

pub struct NiruVerb;

impl Plugin for NiruVerb {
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
            tagline: "DARK SPACES",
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
        NiruVerb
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

niruaudio::export_plugin!(NiruVerb);

#[allow(dead_code)]
fn _unused(_: R) {}
