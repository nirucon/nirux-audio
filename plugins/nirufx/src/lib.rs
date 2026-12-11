//! NIRUFX: chorus, flanger, phaser, vibrato, tremolo, rotary, ring
//! modulation and drift in one plugin, vintage and modern, for the NIRUX
//! desktop as CLAP, VST3 and LV2.
pub mod display;
pub use niruaudio::engines::modfx::filter;
pub use niruaudio::engines::modfx::fx;
pub use niruaudio::engines::modfx::params;
pub use niruaudio::engines::modfx::sweep;
#[cfg(test)]
mod tests;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-lush-chorus.toml"),
    include_str!("../presets/03-80s-shimmer.toml"),
    include_str!("../presets/19-goth-bass-chorus.toml"),
    include_str!("../presets/04-dark-ensemble-strings.toml"),
    include_str!("../presets/21-cold-wave-ensemble.toml"),
    include_str!("../presets/05-jet-flanger.toml"),
    include_str!("../presets/06-through-zero-swoosh.toml"),
    include_str!("../presets/07-metallic-doom-flange.toml"),
    include_str!("../presets/24-rusted-jet.toml"),
    include_str!("../presets/08-slow-phase-12.toml"),
    include_str!("../presets/09-funeral-phaser.toml"),
    include_str!("../presets/10-psychedelic-throb.toml"),
    include_str!("../presets/20-ritual-pad-phaser.toml"),
    include_str!("../presets/11-vibrato-ghost.toml"),
    include_str!("../presets/22-undertow-vibrato.toml"),
    include_str!("../presets/12-seasick-drift.toml"),
    include_str!("../presets/23-tape-warble-noir.toml"),
    include_str!("../presets/13-pulse-tremolo.toml"),
    include_str!("../presets/14-ritual-tremolo.toml"),
    include_str!("../presets/25-tribal-pan.toml"),
    include_str!("../presets/15-rotary-slow.toml"),
    include_str!("../presets/16-rotary-fast.toml"),
    include_str!("../presets/17-ring-mod-bells.toml"),
    include_str!("../presets/18-industrial-ring.toml"),
    include_str!("../presets/26-gong-ring.toml"),
    include_str!("../presets/27-synced-pad-sweep.toml"),
    include_str!("../presets/28-drone-gate-16ths.toml"),
    include_str!("../presets/29-dotted-eighth-pulse.toml"),
    include_str!("../presets/30-doom-half-note-swell.toml"),
    include_str!("../presets/31-berlin-step-filter.toml"),
    include_str!("../presets/32-sample-and-hold-drums.toml"),
    include_str!("../presets/33-auto-wah-bass.toml"),
    include_str!("../presets/34-choir-phase-sweep.toml"),
    include_str!("../presets/35-vowel-ghost.toml"),
    include_str!("../presets/36-industrial-chop.toml"),
    include_str!("../presets/37-four-bar-build.toml"),
    include_str!("../presets/38-tresillo-gate.toml"),
    include_str!("../presets/39-noir-smoke-wah.toml"),
    include_str!("../presets/40-pagan-drum-trigger.toml"),
    include_str!("../presets/41-cold-notch-drift.toml"),
    include_str!("../presets/42-synthwave-high-rise.toml"),
    include_str!("../presets/43-death-industrial-grinder.toml"),
    include_str!("../presets/44-dark-ambient-breath.toml"),
];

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

/// The LFO display.
pub const DISPLAY_LFO: u32 = 0;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let small = |k: usize| 65.0 + 98.5 * k as f32;
    EditorSpec {
        width: 820.0,
        height: 586.0,
        tagline: "MODULATION",
        widgets: vec![
            Widget::Group {
                rect: R::new(16.0, 56.0, 788.0, 62.0),
                label: "",
            },
            Widget::Switch {
                param: MODE,
                rect: R::new(28.0, 82.0, 764.0, 26.0),
                label: "Mode",
            },
            Widget::Display {
                rect: R::new(16.0, 128.0, 388.0, 164.0),
                id: DISPLAY_LFO,
            },
            Widget::Group {
                rect: R::new(416.0, 128.0, 388.0, 164.0),
                label: "",
            },
            knob(RATE, 486.0, 214.0, 76.0, "Rate"),
            knob(DEPTH, 610.0, 214.0, 76.0, "Depth"),
            knob(MIX, 734.0, 214.0, 76.0, "Mix"),
            Widget::Group {
                rect: R::new(16.0, 302.0, 788.0, 166.0),
                label: "",
            },
            knob(SYNC, small(0), 356.0, 44.0, "Sync"),
            knob(FEEDBACK, small(1), 356.0, 44.0, "Feedback"),
            knob(CENTER, small(2), 356.0, 44.0, "Center"),
            knob(SPREAD, small(3), 356.0, 44.0, "Spread"),
            knob(TONE, small(4), 356.0, 44.0, "Tone"),
            knob(DRIVE, small(5), 356.0, 44.0, "Drive"),
            knob(LOW_KEEP, small(6), 356.0, 44.0, "Low Keep"),
            knob(OUTPUT, small(7), 356.0, 44.0, "Output"),
            Widget::Switch {
                param: ORDER,
                rect: R::new(32.0, 424.0, 170.0, 26.0),
                label: "Voices / Stages",
            },
            Widget::Switch {
                param: CHARACTER,
                rect: R::new(220.0, 424.0, 150.0, 26.0),
                label: "Character",
            },
            Widget::Switch {
                param: SHAPE,
                rect: R::new(390.0, 424.0, 400.0, 26.0),
                label: "Shape",
            },
            // Sweep mode only: the filter, its own shape, the trigger and
            // the envelope (the other modes ignore them).
            Widget::Group {
                rect: R::new(16.0, 478.0, 788.0, 96.0),
                label: "Sweep mode",
            },
            Widget::Switch {
                param: SWEEP_TYPE,
                rect: R::new(32.0, 526.0, 440.0, 26.0),
                label: "Sweep Type",
            },
            knob(SWEEP_SHAPE, 532.0, 528.0, 44.0, "Sweep Shape"),
            Widget::Switch {
                param: TRIGGER,
                rect: R::new(596.0, 526.0, 120.0, 26.0),
                label: "Trigger",
            },
            knob(ENVELOPE, 760.0, 528.0, 44.0, "Envelope"),
        ],
        ..Default::default()
    }
}

pub struct NiruFx {
    fx: fx::Fx,
    shared: Arc<Shared>,
    /// Through-zero flanging (Flanger, order II) plays everything, dry and
    /// low end included, 3 ms late: reported as latency while it is on.
    tz_latency: bool,
}

/// Whether the values ask for the through-zero flanger.
fn through_zero(values: &[f32]) -> bool {
    values[MODE].round() as usize == FLANGER && values[ORDER].round() as usize == 1
}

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
        editor_spec()
    }
    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let tz_latency = through_zero(&shared.snapshot());
        NiruFx {
            fx: fx::Fx::new(sample_rate),
            shared,
            tz_latency,
        }
    }
    fn reset(&mut self) {
        self.fx.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.fx.process(values, &ctx.transport, l, r);
        display::publish(&self.fx, &self.shared);
    }
    fn scope_len() -> usize {
        display::SLOTS
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == DISPLAY_LFO {
            display::draw(c, rect, shared, pal);
        }
    }
    fn display_look(_id: u32, shared: &Shared) -> u64 {
        display::look(shared)
    }
    fn latency(&self) -> u32 {
        if self.tz_latency {
            self.fx.tz_samples() as u32
        } else {
            0
        }
    }
    fn needs_restart(&self, values: &[f32]) -> bool {
        through_zero(values) != self.tz_latency
    }
    fn tail_samples(&self) -> u32 {
        // Flanger and phaser feedback ring out for up to about a second.
        (self.shared.sample_rate.get() * 1.5) as u32
    }
}

niruaudio::export_plugin!(NiruFx);
