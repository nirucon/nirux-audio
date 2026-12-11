//! NIRUDARK, "DARK MATTER": obscure effects for dark ambient, death
//! industrial and ritual music. Four slots in series, each holding one of
//! ten modules (grain cloud, smear, abyss pitch, metal resonator,
//! catacomb, rust, ritual voice, reverse swell, static, tremor), a
//! Darkness macro over everything, and a Mutate button that rolls new
//! settings within musical bounds.
pub mod display;
pub mod engine;
// The modules and their small DSP pieces live in the kit so other plugins
// (NIRUDAMB) run them too; NIRUDARK uses them unchanged.
pub use niruaudio::engines::dark::modules;
pub mod params;
#[cfg(test)]
mod tests;
pub use niruaudio::engines::dark::util;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-iron-lung-drums.toml"),
    include_str!("../presets/03-sub-ritual.toml"),
    include_str!("../presets/04-war-drums-in-the-fog.toml"),
    include_str!("../presets/05-funeral-march.toml"),
    include_str!("../presets/21-pagan-fire-drums.toml"),
    include_str!("../presets/06-catacomb-chant.toml"),
    include_str!("../presets/07-black-mass-choir.toml"),
    include_str!("../presets/08-abyssal-voice.toml"),
    include_str!("../presets/22-funeral-bell-choir.toml"),
    include_str!("../presets/26-iron-throat.toml"),
    include_str!("../presets/09-shaman-trance.toml"),
    include_str!("../presets/27-bone-rattle-ritual.toml"),
    include_str!("../presets/10-pipe-organ-ruins.toml"),
    include_str!("../presets/11-bell-tower-collapse.toml"),
    include_str!("../presets/12-rusted-machinery.toml"),
    include_str!("../presets/13-fallout-shelter.toml"),
    include_str!("../presets/28-machine-heart.toml"),
    include_str!("../presets/14-cold-iron-synth.toml"),
    include_str!("../presets/15-smoke-and-ash.toml"),
    include_str!("../presets/16-dust-storm.toml"),
    include_str!("../presets/23-black-ice-cathedral.toml"),
    include_str!("../presets/31-spectral-fog.toml"),
    include_str!("../presets/17-frozen-prayer.toml"),
    include_str!("../presets/18-void-drone.toml"),
    include_str!("../presets/29-sinking-choir.toml"),
    include_str!("../presets/30-endless-moment.toml"),
    include_str!("../presets/19-radio-from-the-dead.toml"),
    include_str!("../presets/20-ghost-tape.toml"),
    include_str!("../presets/25-gothic-tape-ghost.toml"),
    include_str!("../presets/24-doom-riff-abyss.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDARK",
    slug: "nirudark",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Obscure dark ambient and death industrial effects for anything: grains, smears, metal, rust, rituals",
    clap_id: "io.github.nirucon.nirudark",
    clap_features: &["audio-effect", "glitch", "granular", "stereo"],
    vst3_cid: [0x2a, 0xc8, 0x5c, 0xbd, 0x1b, 0x2a, 0x4a, 0xcb, 0xb7, 0xe2, 0x94, 0xcc, 0xe5, 0x2c, 0xb9, 0xaf],
    vst3_category: "Fx|Modulation|Reverb",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudark",
    lv2_class: "lv2:SpectralPlugin",
};

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let mut w = vec![
        Widget::Display {
            rect: display::CHAIN_RECT,
            id: display::CHAIN,
        },
        Widget::Display {
            rect: display::SPEC_RECT,
            id: display::SPECTRUM,
        },
        // The global controls.
        Widget::Group {
            rect: R::new(916.0, 62.0, 188.0, 296.0),
            label: "",
        },
        knob(DARKNESS, 1010.0, 122.0, 76.0, "Darkness"),
        knob(INPUT, 966.0, 246.0, 40.0, "Input"),
        knob(OUTPUT, 1054.0, 246.0, 40.0, "Output"),
        knob(WIDTH, 966.0, 320.0, 40.0, "Width"),
        knob(MIX, 1054.0, 320.0, 40.0, "Mix"),
        Widget::Toggle {
            param: SYNC,
            rect: R::new(940.0, 182.0, 140.0, 20.0),
            label: "Tempo sync",
        },
    ];
    for k in 0..SLOTS {
        w.push(Widget::Group {
            rect: R::new(
                display::slot_x(k),
                display::SLOT_Y,
                display::SLOT_W,
                display::SLOT_H,
            ),
            label: "",
        });
        w.push(Widget::Display {
            rect: display::slot_rect(k),
            id: display::SLOT0 + k as u32,
        });
        for j in 0..5 {
            w.push(knob(
                slot_param(k, S_A + j),
                display::knob_x(k, j),
                display::KNOB_Y,
                42.0,
                "",
            ));
        }
    }
    EditorSpec {
        width: 1120.0,
        height: 640.0,
        tagline: "DARK MATTER",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruDark {
    engine: engine::Engine,
    shared: Arc<Shared>,
    sr: f32,
}

impl Plugin for NiruDark {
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
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruDark {
            engine: engine::Engine::new(sr),
            shared,
            sr,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let t = ctx.transport;
        let tempo = (values[SYNC] >= 0.5).then(|| modules::Tempo {
            bps: t.bpm().max(1.0) / 60.0,
            pos: if t.playing { t.beats } else { None },
        });
        self.engine.process(values, Some(&self.shared), tempo, l, r);
    }
    fn scope_len() -> usize {
        engine::SCOPE_LEN
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::draw_background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }
    fn tail_samples(&self) -> u32 {
        let t = self.engine.tail();
        if !t.is_finite() || t * self.sr >= u32::MAX as f32 {
            u32::MAX
        } else {
            (t * self.sr) as u32
        }
    }
    fn self_noise(values: &[f32]) -> bool {
        if values[MIX] <= 0.0 {
            return false;
        }
        (0..SLOTS).any(|k| {
            let v = |j| values[slot_param(k, j)];
            v(S_MODULE).round() as usize == STATIC
                && v(S_MIX) > 0.0
                && modules::statics::Static::noisy(&modules::Ctl {
                    a: v(S_A) * 0.01,
                    b: v(S_A + 1) * 0.01,
                    c: v(S_A + 2) * 0.01,
                    d: v(S_A + 3) * 0.01,
                    ..Default::default()
                })
        })
    }
}

niruaudio::export_plugin!(NiruDark);
