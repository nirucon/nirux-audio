//! NIRUDELAY: Vintage tape, multi-head and bucket brigade echoes.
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
    name: "NIRUDELAY",
    slug: "nirudelay",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Vintage tape, multi-head and bucket brigade echoes",
    clap_id: "io.github.nirucon.nirudelay",
    clap_features: &["audio-effect", "delay", "stereo"],
    vst3_cid: [
        0x28, 0x33, 0x7d, 0xd6, 0x29, 0x08, 0x4b, 0xce, 0x9c, 0xb1, 0x19, 0x2e, 0x56, 0x0b, 0xf1,
        0xd0,
    ],
    vst3_category: "Fx|Delay",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudelay",
    lv2_class: "lv2:DelayPlugin",
};

pub struct NiruDelay;

impl Plugin for NiruDelay {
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
            tagline: "TAPE ECHO",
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
        NiruDelay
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

niruaudio::export_plugin!(NiruDelay);

#[allow(dead_code)]
fn _unused(_: R) {}
