//! NIRUNAM: Neural amp models (NAM) and cabinet impulse responses, with a TONE3000 library.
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
    name: "NIRUNAM",
    slug: "nirunam",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Neural amp models (NAM) and cabinet impulse responses, with a TONE3000 library",
    clap_id: "io.github.nirucon.nirunam",
    clap_features: &["audio-effect", "distortion", "mono", "stereo"],
    vst3_cid: [
        0x88, 0x5c, 0x1a, 0x14, 0x30, 0x9b, 0x4b, 0xe3, 0x80, 0xf6, 0x48, 0x68, 0x3e, 0xeb, 0x5e,
        0x4f,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirunam",
    lv2_class: "lv2:AmplifierPlugin",
};

pub struct NiruNam;

impl Plugin for NiruNam {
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
            tagline: "AMP MODELER",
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
        NiruNam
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

niruaudio::export_plugin!(NiruNam);

#[allow(dead_code)]
fn _unused(_: R) {}
