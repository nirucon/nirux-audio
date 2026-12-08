//! NIRUUTIL: the utility for every track and bus. Input trim and output
//! gain, polarity per channel, swap, mono, left, right, mid, side, M/S
//! encode and decode, width, bass mono, balance, a DC filter and a mono
//! check, with loudness (BS.1770: momentary, short-term, integrated), true
//! peak, correlation, a spectrum and a vectorscope. Zero latency. See
//! NOTES.md.
pub mod display;
pub mod engine;
pub mod meter;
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
    include_str!("../presets/02-mono-check.toml"),
    include_str!("../presets/03-fold-to-mono.toml"),
    include_str!("../presets/04-bass-mono-120.toml"),
    include_str!("../presets/05-wider.toml"),
    include_str!("../presets/06-narrower.toml"),
    include_str!("../presets/07-ms-encode.toml"),
    include_str!("../presets/08-ms-decode.toml"),
    include_str!("../presets/09-swap-sides.toml"),
    include_str!("../presets/10-flip-polarity.toml"),
    include_str!("../presets/11-left-only.toml"),
    include_str!("../presets/12-right-only.toml"),
    include_str!("../presets/13-listen-to-side.toml"),
    include_str!("../presets/14-gain-stage.toml"),
    include_str!("../presets/15-clean-dc.toml"),
    include_str!("../presets/16-vinyl-ready.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUUTIL",
    slug: "niruutil",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Gain, polarity, channels, M/S, width, bass mono and loudness, true peak and correlation meters",
    clap_id: "io.github.nirucon.niruutil",
    clap_features: &["audio-effect", "utility", "analyzer", "stereo"],
    vst3_cid: [0x6e, 0x1a, 0x2c, 0x7b, 0x4f, 0x3d, 0x4a, 0x8e, 0x9b, 0x21, 0x0c, 0x5d, 0x7e, 0x3f, 0x9a, 0x14],
    vst3_category: "Fx|Tools",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruutil",
    lv2_class: "lv2:UtilityPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 480.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 46.0;

/// The editor: the spectrum, the vectorscope and the loudness on top; the
/// input, the channels and the output below.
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
    let toggle = |param, x, y, w, label| Widget::Toggle {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let switch = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let (gy, gh) = (296.0, 168.0);
    let k = gy + 62.0;
    let s = gy + 124.0;
    let w = vec![
        Widget::Display {
            rect: R::new(16.0, 62.0, 520.0, 222.0),
            id: display::SPECTRUM,
        },
        Widget::Display {
            rect: R::new(546.0, 62.0, 200.0, 222.0),
            id: display::VECTOR,
        },
        Widget::Display {
            rect: R::new(756.0, 62.0, 208.0, 222.0),
            id: display::LOUDNESS,
        },
        // Input.
        group(16.0, gy, 270.0, gh, "Input"),
        knob(TRIM, 60.0, k, BIG, "Trim"),
        toggle(INVERT_L, 112.0, k - 30.0, 78.0, "Inv L"),
        toggle(INVERT_R, 196.0, k - 30.0, 78.0, "Inv R"),
        toggle(SWAP, 112.0, k + 4.0, 78.0, "Swap"),
        toggle(DC, 196.0, k + 4.0, 78.0, "DC"),
        Widget::Vu {
            meter: MeterSource::Input,
            rect: R::new(112.0, s - 12.0, 162.0, 40.0),
            label: "In",
        },
        // Channels.
        group(296.0, gy, 440.0, gh, "Channels"),
        switch(MODE, 306.0, s, 420.0, "Channels"),
        knob(WIDTH_PCT, 400.0, k, BIG, "Width"),
        knob(BASS_MONO, 516.0, k, SMALL, "Bass mono"),
        knob(BALANCE, 632.0, k, SMALL, "Balance"),
        // Output.
        group(746.0, gy, 218.0, gh, "Output"),
        knob(GAIN, 790.0, k, BIG, "Gain"),
        toggle(MONO_CHECK, 846.0, k - 11.0, 104.0, "Mono check"),
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(762.0, s - 12.0, 186.0, 40.0),
            label: "Out",
        },
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "UTILITY AND METERS",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruUtil {
    engine: engine::Engine,
}

impl NiruUtil {
    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }
}

impl Plugin for NiruUtil {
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

    fn new(sample_rate: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        NiruUtil {
            engine: engine::Engine::new(sample_rate),
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine
            .process(values, ctx.transport.playing, l, r, Some(&ctx.shared.scope));
    }

    fn scope_len() -> usize {
        engine::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }

    fn display_look(_id: u32, shared: &Shared) -> u64 {
        display::look(shared)
    }

    fn latency(&self) -> u32 {
        0
    }

    fn tail_samples(&self) -> u32 {
        // Filters only (DC, bass mono): a few milliseconds.
        0
    }
}

niruaudio::export_plugin!(NiruUtil);

#[cfg(test)]
mod tests;
