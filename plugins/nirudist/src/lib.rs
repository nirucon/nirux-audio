//! NIRUDIST: distortion, overdrive and fuzz with eleven circuits, from a
//! soft overdrive to a Swedish chainsaw, starved and octave fuzzes, bass
//! drive with a clean low band, warmth, industrial folding and a crusher.
//! Oversampled 2x, 4x or 8x without latency, with a gate before the drive
//! and Auto Level against the louder-is-better trap. See NOTES.md.
pub mod circuits;
pub mod display;
pub mod engine;
pub mod os;
pub mod params;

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
    include_str!("../presets/02-swedish-chainsaw.toml"),
    include_str!("../presets/03-old-school-death-buzz.toml"),
    include_str!("../presets/04-funeral-doom-fuzz.toml"),
    include_str!("../presets/05-thrash-rhythm-clip.toml"),
    include_str!("../presets/06-tight-amp-boost.toml"),
    include_str!("../presets/07-cold-goth-edge.toml"),
    include_str!("../presets/08-dying-battery-velcro.toml"),
    include_str!("../presets/09-octave-doom-lead.toml"),
    include_str!("../presets/10-pagan-bonfire-fuzz.toml"),
    include_str!("../presets/11-sludge-bass.toml"),
    include_str!("../presets/12-goth-bass-grit.toml"),
    include_str!("../presets/13-doom-bass-fuzz.toml"),
    include_str!("../presets/14-industrial-bass-rip.toml"),
    include_str!("../presets/15-analog-synth-burn.toml"),
    include_str!("../presets/16-death-industrial-drone.toml"),
    include_str!("../presets/17-rectified-drone.toml"),
    include_str!("../presets/18-broken-console.toml"),
    include_str!("../presets/19-industrial-snare-crush.toml"),
    include_str!("../presets/20-ritual-drum-heat.toml"),
    include_str!("../presets/21-drum-bus-destroy.toml"),
    include_str!("../presets/22-metal-junk-percussion.toml"),
    include_str!("../presets/23-radio-vocal-burn.toml"),
    include_str!("../presets/24-demon-vocal-fuzz.toml"),
    include_str!("../presets/25-whisper-grit.toml"),
    include_str!("../presets/26-tape-bus-warmth.toml"),
    include_str!("../presets/27-parallel-bus-crunch.toml"),
    include_str!("../presets/28-mix-tape-glue.toml"),
    include_str!("../presets/29-mix-tube-vocal.toml"),
    include_str!("../presets/30-mix-console-drums.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDIST",
    slug: "nirudist",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Distortion, overdrive and fuzz with many characters",
    clap_id: "io.github.nirucon.nirudist",
    clap_features: &["audio-effect", "distortion", "stereo"],
    vst3_cid: [
        0x13, 0xbc, 0x71, 0x1a, 0x69, 0x06, 0xea, 0x31, 0x34, 0x69, 0xa0, 0x10, 0x0b, 0x7a, 0xc3,
        0x8a,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudist",
    lv2_class: "lv2:DistortionPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 64.0;

/// The editor layout (logical pixels): the display and meters on top, the
/// mode switch across, then input, drive, post EQ and output.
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
    let (gy, gh) = (300.0, 240.0);
    let (r1, r2) = (362.0, 470.0);
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "DISTORTION AND FUZZ",
        widgets: vec![
            Widget::Display {
                rect: display::RECT,
                id: display::SCREEN,
            },
            Widget::Vu {
                meter: MeterSource::Input,
                rect: R::new(652.0, 90.0, 150.0, 104.0),
                label: "Input",
            },
            Widget::Vu {
                meter: MeterSource::Output,
                rect: R::new(814.0, 90.0, 150.0, 104.0),
                label: "Output",
            },
            Widget::Switch {
                param: MODE,
                rect: R::new(16.0, 262.0, 948.0, 24.0),
                label: "Circuit",
            },
            group(16.0, gy, 232.0, gh, "Input"),
            knob(TIGHT, 82.0, r1, SMALL, "Tight"),
            knob(GATE, 182.0, r1, SMALL, "Gate"),
            knob(PRE_MID, 82.0, r2, SMALL, "Pre mid"),
            knob(PRE_FREQ, 182.0, r2, SMALL, "Focus"),
            group(258.0, gy, 330.0, gh, "Drive"),
            knob(DRIVE, 318.0, 400.0, BIG, "Drive"),
            knob(CHARACTER, 423.0, 400.0, BIG, "Character"),
            knob(TONE, 528.0, 400.0, BIG, "Tone"),
            Widget::Switch {
                param: QUALITY,
                rect: R::new(338.0, 498.0, 170.0, 22.0),
                label: "Oversampling",
            },
            group(598.0, gy, 180.0, gh, "Post"),
            knob(POST_LOW, 643.0, r1, SMALL, "Low"),
            knob(HIGH_CUT, 733.0, r1, SMALL, "High cut"),
            knob(LOW_KEEP, 643.0, r2, SMALL, "Low keep"),
            knob(LOW_LEVEL, 733.0, r2, SMALL, "Low level"),
            group(788.0, gy, 176.0, gh, "Output"),
            knob(MIX, 832.0, r1, SMALL, "Mix"),
            knob(OUTPUT, 920.0, r1, 46.0, "Output"),
            Widget::Toggle {
                param: AUTO_LEVEL,
                rect: R::new(812.0, r2 - 11.0, 128.0, 22.0),
                label: "Auto level",
            },
        ],
        ..Default::default()
    }
}

pub struct NiruDist {
    engine: engine::Engine,
    shared: Arc<Shared>,
    sr: f32,
}

impl NiruDist {
    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }
}

impl Plugin for NiruDist {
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
        let values = shared.snapshot();
        NiruDist {
            engine: engine::Engine::new(sample_rate, &values),
            shared,
            sr: sample_rate,
        }
    }

    fn reset(&mut self) {
        // Called on the audio thread by some hosts: no allocation here.
        let mut v = [0.0f32; COUNT];
        for (i, x) in v.iter_mut().enumerate() {
            *x = self.shared.get(i);
        }
        self.engine.reset(&v);
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, l, r, Some(&ctx.shared.scope));
    }

    fn scope_len() -> usize {
        engine::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == display::SCREEN {
            display::draw(c, rect, shared, pal);
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::SCREEN {
            display::background(c, rect, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::SCREEN {
            display::look(shared)
        } else {
            0
        }
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        if id == display::SCREEN {
            display::help(x, y, rect, shared)
        } else {
            None
        }
    }

    /// The group delay of the minimum-phase oversampling filters (4 to 6
    /// samples by quality; the dry path runs through the same filters).
    fn latency(&self) -> u32 {
        self.engine.latency()
    }

    /// Quality is chosen in `new`, never in `process`, so the latency the
    /// host compensates stays true; a change asks for a restart.
    fn needs_restart(&self, values: &[f32]) -> bool {
        let f = Q_FACTOR[(values[QUALITY] as usize).min(2)];
        engine::latency_for(f) != self.engine.latency()
    }

    /// The post filters and the gate release ring out briefly.
    fn tail_samples(&self) -> u32 {
        (self.sr * 0.05) as u32 + self.engine.latency()
    }
}

niruaudio::export_plugin!(NiruDist);

#[cfg(test)]
mod tests;
