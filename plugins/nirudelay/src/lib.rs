//! NIRUDELAY: vintage tape, multi-head and bucket brigade echoes for the
//! NIRUX desktop, as CLAP, VST3 and LV2 from one library.
pub mod display;
pub use niruaudio::engines::echo::echo;
pub use niruaudio::engines::echo::filter;
pub use niruaudio::engines::echo::params;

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
    include_str!("../presets/02-slapback.toml"),
    include_str!("../presets/03-quarter-note-tape.toml"),
    include_str!("../presets/04-dotted-eighth.toml"),
    include_str!("../presets/23-smoke-room-slap.toml"),
    include_str!("../presets/05-space-echo-swirl.toml"),
    include_str!("../presets/06-haunted-heads.toml"),
    include_str!("../presets/07-runaway-oscillation.toml"),
    include_str!("../presets/08-bbd-murk.toml"),
    include_str!("../presets/09-rusty-chorus-echo.toml"),
    include_str!("../presets/10-doom-riff-echo.toml"),
    include_str!("../presets/11-funeral-bells.toml"),
    include_str!("../presets/12-ambient-wash.toml"),
    include_str!("../presets/13-frozen-loop.toml"),
    include_str!("../presets/14-reverse-ghosts.toml"),
    include_str!("../presets/20-ping-pong-catacomb.toml"),
    include_str!("../presets/24-reverse-prayer.toml"),
    include_str!("../presets/25-tape-loop-decay.toml"),
    include_str!("../presets/15-ritual-drum-echo.toml"),
    include_str!("../presets/16-industrial-feedback.toml"),
    include_str!("../presets/26-machine-room-echo.toml"),
    include_str!("../presets/17-clean-digital.toml"),
    include_str!("../presets/18-tape-echo-chants.toml"),
    include_str!("../presets/22-death-vocal-throw.toml"),
    include_str!("../presets/19-dub-of-the-dead.toml"),
    include_str!("../presets/21-post-punk-ghost.toml"),
];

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

/// `Shared::scope` slots: the delay right now (ms), the tempo, the echo peak.
pub const SCOPE_MS: usize = 0;
pub const SCOPE_BPM: usize = 1;
pub const SCOPE_LEVEL: usize = 2;
pub const SCOPE_LEN: usize = 3;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let (big, small, row_a, row_b) = (84.0, 50.0, 328.0, 428.0);
    EditorSpec {
        width: 820.0,
        height: 480.0,
        tagline: "TAPE ECHO",
        widgets: vec![
            Widget::Display {
                rect: R::new(16.0, 62.0, 788.0, 126.0),
                id: 0,
            },
            Widget::Group {
                rect: R::new(16.0, 196.0, 788.0, 60.0),
                label: "",
            },
            Widget::Switch {
                param: MODE,
                rect: R::new(30.0, 222.0, 330.0, 24.0),
                label: "Mode",
            },
            Widget::Switch {
                param: STEREO,
                rect: R::new(374.0, 222.0, 300.0, 24.0),
                label: "Stereo",
            },
            Widget::Toggle {
                param: FREEZE,
                rect: R::new(690.0, 222.0, 100.0, 24.0),
                label: "Freeze",
            },
            Widget::Group {
                rect: R::new(16.0, 264.0, 788.0, 204.0),
                label: "",
            },
            knob(TIME, 86.0, row_a, big, "Time"),
            knob(FEEDBACK, 206.0, row_a, big, "Feedback"),
            knob(MIX, 326.0, row_a, big, "Mix"),
            knob(DRIVE, 446.0, row_a, small, "Drive"),
            knob(WOW, 536.0, row_a, small, "Wow & Flutter"),
            knob(AGE, 626.0, row_a, small, "Age"),
            knob(DIFFUSION, 716.0, row_a, small, "Diffusion"),
            knob(SYNC, 86.0, row_b, 44.0, "Sync"),
            knob(HEADS, 206.0, row_b, 44.0, "Heads"),
            knob(DUCKING, 326.0, row_b, 44.0, "Ducking"),
            knob(LOW_CUT, 446.0, row_b, 44.0, "Low cut"),
            knob(HIGH_CUT, 536.0, row_b, 44.0, "High cut"),
            knob(OUTPUT, 716.0, row_b, 44.0, "Output"),
        ],
        ..Default::default()
    }
}

pub struct NiruDelay {
    echo: echo::Echo,
}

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
        editor_spec()
    }

    fn new(sample_rate: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        NiruDelay {
            echo: echo::Echo::new(sample_rate),
        }
    }

    fn reset(&mut self) {
        self.echo.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let bpm = ctx.transport.bpm();
        self.echo.process(values, bpm, l, r);
        let s = &ctx.shared.scope;
        if s.len() >= SCOPE_LEN {
            s[SCOPE_MS].set(self.echo.now_ms);
            s[SCOPE_BPM].set(bpm as f32);
            // Held until the editor reads it, falling slowly.
            let old = s[SCOPE_LEVEL].get();
            s[SCOPE_LEVEL].set(self.echo.wet_peak.max(old * 0.9));
        }
    }

    fn scope_len() -> usize {
        SCOPE_LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == 0 {
            display::draw(c, rect, shared, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == 0 {
            display::look(shared)
        } else {
            0
        }
    }

    fn tail_samples(&self) -> u32 {
        self.echo.tail
    }

    fn self_noise(values: &[f32]) -> bool {
        // A frozen loop or a self-oscillating one keeps sounding.
        values[FREEZE] >= 0.5 || values[FEEDBACK] >= 100.0
    }
}

niruaudio::export_plugin!(NiruDelay);

#[cfg(test)]
mod tests;
