//! NIRUVOC: a vocal chain for the NIRUX desktop (CLAP, VST3, LV2): gate,
//! dynamic resonance suppressor, de-esser with a consonant tamer,
//! leveler, compressor, tone and warmth, with presets for heavy vocals.
// DSP loops index several arrays in step; ranges read clearer there.
#![allow(clippy::needless_range_loop)]
pub mod chain;
pub mod deess;
pub mod display;
pub mod fft;
pub mod filter;
pub mod params;
pub mod suppressor;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-death-growl.toml"),
    include_str!("../presets/03-guttural-low.toml"),
    include_str!("../presets/04-black-metal-shriek.toml"),
    include_str!("../presets/05-hardcore-shout.toml"),
    include_str!("../presets/21-growl-wall-double.toml"),
    include_str!("../presets/25-industrial-scream.toml"),
    include_str!("../presets/06-doom-clean.toml"),
    include_str!("../presets/07-doom-chant.toml"),
    include_str!("../presets/08-goth-baritone.toml"),
    include_str!("../presets/19-doom-clean-choir.toml"),
    include_str!("../presets/23-goth-croon-1985.toml"),
    include_str!("../presets/09-dark-ambient-whisper.toml"),
    include_str!("../presets/10-ritual-chant.toml"),
    include_str!("../presets/11-choir-pad-vocal.toml"),
    include_str!("../presets/20-whisper-ritual.toml"),
    include_str!("../presets/22-throat-singing.toml"),
    include_str!("../presets/12-harsh-s-and-t-control.toml"),
    include_str!("../presets/13-even-takes.toml"),
    include_str!("../presets/14-spoken-word.toml"),
    include_str!("../presets/15-podcast-voice.toml"),
    include_str!("../presets/26-incantation-speech.toml"),
    include_str!("../presets/16-backing-vocals.toml"),
    include_str!("../presets/17-radio-lead.toml"),
    include_str!("../presets/18-gentle-polish.toml"),
    include_str!("../presets/24-lofi-noir-croon.toml"),
];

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

/// Knob pitch inside the groups.
const PITCH: f32 = 66.0;
const SMALL: f32 = 42.0;
const BIG: f32 = 48.0;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    // Knobs in a row, centred in a group starting at `gx` of width `gw`.
    let row = |gx: f32, gw: f32, y: f32, items: &[(usize, f32, &'static str)]| {
        let first = gx + (gw - PITCH * items.len() as f32) * 0.5 + PITCH * 0.5;
        items
            .iter()
            .enumerate()
            .map(|(i, &(p, size, label))| knob(p, first + PITCH * i as f32, y, size, label))
            .collect::<Vec<_>>()
    };
    let (r2, r3) = (256.0, 400.0);
    let (k2, k3) = (r2 + 60.0, r3 + 60.0);
    let mut w = vec![
        Widget::Display {
            rect: R::new(16.0, 62.0, 624.0, 182.0),
            id: display::SPECTRUM,
        },
        Widget::Vu {
            meter: MeterSource::Input,
            rect: R::new(652.0, 62.0, 150.0, 104.0),
            label: "Input",
        },
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(814.0, 62.0, 150.0, 104.0),
            label: "Output",
        },
        Widget::Display {
            rect: R::new(652.0, 176.0, 312.0, 68.0),
            id: display::LEVEL,
        },
        group(16.0, r2, 214.0, 134.0, "Gate"),
        group(240.0, r2, 412.0, 134.0, "Resonance"),
        group(662.0, r2, 302.0, 134.0, "De-ess"),
        group(16.0, r3, 214.0, 136.0, "Level"),
        group(240.0, r3, 290.0, 136.0, "Comp"),
        group(540.0, r3, 346.0, 136.0, "Tone"),
        group(896.0, r3, 68.0, 136.0, "Output"),
    ];
    w.extend(row(
        16.0,
        214.0,
        k2,
        &[
            (GATE_THRESHOLD, SMALL, "Threshold"),
            (GATE_RANGE, SMALL, "Range"),
            (GATE_HOLD, SMALL, "Hold"),
        ],
    ));
    w.extend(row(
        240.0,
        412.0,
        k2,
        &[
            (RES_DEPTH, BIG, "Depth"),
            (RES_SHARPNESS, SMALL, "Sharp"),
            (RES_SELECTIVITY, SMALL, "Select"),
            (RES_SPEED, SMALL, "Speed"),
            (RES_LOW, SMALL, "Low"),
            (RES_HIGH, SMALL, "High"),
        ],
    ));
    w.push(Widget::Toggle {
        param: RES_LOW_LATENCY,
        rect: R::new(256.0, 360.0, 124.0, 22.0),
        label: "Low latency",
    });
    w.extend(row(
        662.0,
        302.0,
        k2,
        &[
            (DEESS_FREQ, SMALL, "Freq"),
            (DEESS_THRESHOLD, SMALL, "Threshold"),
            (DEESS_RANGE, BIG, "Range"),
            (CONSONANT, SMALL, "Consonant"),
        ],
    ));
    w.push(Widget::Toggle {
        param: DEESS_LISTEN,
        rect: R::new(680.0, 360.0, 96.0, 22.0),
        label: "Listen",
    });
    w.extend(row(
        16.0,
        214.0,
        k3,
        &[
            (LEVEL_TARGET, SMALL, "Target"),
            (LEVEL_RANGE, BIG, "Range"),
            (LEVEL_SPEED, SMALL, "Speed"),
        ],
    ));
    w.extend(row(
        240.0,
        290.0,
        k3,
        &[
            (COMP_THRESHOLD, BIG, "Threshold"),
            (COMP_RATIO, SMALL, "Ratio"),
            (COMP_ATTACK, SMALL, "Attack"),
            (COMP_RELEASE, SMALL, "Release"),
        ],
    ));
    w.push(Widget::Reduction {
        rect: R::new(337.0, 512.0, 96.0, 7.0),
    });
    w.extend(row(
        540.0,
        346.0,
        k3,
        &[
            (LOW_CUT, SMALL, "Low cut"),
            (BODY, SMALL, "Body"),
            (PRESENCE, SMALL, "Presence"),
            (AIR, SMALL, "Air"),
            (WARMTH, SMALL, "Warmth"),
        ],
    ));
    w.push(knob(OUTPUT, 930.0, k3, SMALL, "Gain"));
    EditorSpec {
        width: 980.0,
        height: 560.0,
        tagline: "VOCAL CHAIN",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruVoc {
    chain: chain::Chain,
    shared: Arc<Shared>,
}

impl NiruVoc {
    fn low_latency(&self) -> bool {
        self.shared.get(RES_LOW_LATENCY) >= 0.5
    }
}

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
        editor_spec()
    }

    /// The STFT size (Low latency) is chosen here and in `reset`, never
    /// in `process`, so the latency the host compensates stays true.
    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let low = shared.get(RES_LOW_LATENCY) >= 0.5;
        NiruVoc {
            chain: chain::Chain::new(sample_rate, low),
            shared,
        }
    }

    fn reset(&mut self) {
        let low = self.low_latency();
        self.chain.set_low_latency(low);
        self.chain.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.chain.process(values, l, r, Some(&ctx.shared.scope));
    }

    fn scope_len() -> usize {
        chain::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }

    fn reduction_db(&self) -> f32 {
        self.chain.reduction_db
    }

    fn latency(&self) -> u32 {
        self.chain.latency() as u32
    }

    fn needs_restart(&self, values: &[f32]) -> bool {
        (values[RES_LOW_LATENCY] >= 0.5) != self.chain.is_low_latency()
    }
}

niruaudio::export_plugin!(NiruVoc);

#[cfg(test)]
mod tests;
