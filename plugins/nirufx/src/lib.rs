//! NIRUFX: Chorus, flanger, phaser, vibrato, tremolo and more, vintage and modern.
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
    name: "NIRUFX",
    slug: "nirufx",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Chorus, flanger, phaser, vibrato, tremolo and more, vintage and modern",
    clap_id: "io.github.nirucon.nirufx",
    clap_features: &["audio-effect", "chorus", "flanger", "phaser", "stereo"],
    vst3_cid: [
        0x8b, 0xa4, 0xf7, 0xbc, 0xd5, 0x46, 0x40, 0xf7, 0xbd, 0x08, 0x16, 0x23, 0x79, 0x4e, 0xa0,
        0x7f,
    ],
    vst3_category: "Fx|Modulation",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirufx",
    lv2_class: "lv2:ModulatorPlugin",
};

pub struct NiruFx;

impl Plugin for NiruFx {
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
            tagline: "MODULATION",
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
        NiruFx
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

niruaudio::export_plugin!(NiruFx);

#[allow(dead_code)]
fn _unused(_: R) {}
