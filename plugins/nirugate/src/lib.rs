//! NIRUGATE: gate and expander, transient shaper and ducker with a
//! sidechain input (CLAP, VST3), for tight industrial drums and pumping
//! ambient. See NOTES.md for the design.
pub mod display;
pub mod engine;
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
    include_str!("../presets/02-tight-industrial-kick.toml"),
    include_str!("../presets/03-snare-gate.toml"),
    include_str!("../presets/15-industrial-gated-snare.toml"),
    include_str!("../presets/04-tom-cleaner.toml"),
    include_str!("../presets/05-gated-reverb-tail.toml"),
    include_str!("../presets/06-doom-guitar-gate.toml"),
    include_str!("../presets/16-death-metal-chug-gate.toml"),
    include_str!("../presets/07-noise-gate-vocal.toml"),
    include_str!("../presets/17-growl-vocal-gate.toml"),
    include_str!("../presets/08-punch-up.toml"),
    include_str!("../presets/09-soften-drums.toml"),
    include_str!("../presets/10-sustain-swell.toml"),
    include_str!("../presets/18-metal-hit-choke.toml"),
    include_str!("../presets/11-sidechain-duck.toml"),
    include_str!("../presets/19-kick-breathes-drone.toml"),
    include_str!("../presets/12-pad-pump-quarter.toml"),
    include_str!("../presets/20-drone-breath-half.toml"),
    include_str!("../presets/13-pump-eighth-triplet.toml"),
    include_str!("../presets/14-choppy-gate.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUGATE",
    slug: "nirugate",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Gate, transient shaper and ducker with a sidechain input",
    clap_id: "io.github.nirucon.nirugate",
    clap_features: &["audio-effect", "gate", "transient-shaper", "stereo"],
    vst3_cid: [
        0xde, 0x1a, 0x70, 0x58, 0x28, 0x46, 0x4e, 0xe7, 0xbb, 0x4c, 0x1b, 0x05, 0x9e, 0xc4, 0x66,
        0xa9,
    ],
    vst3_category: "Fx|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirugate",
    lv2_class: "lv2:GatePlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 46.0;
const PITCH: f32 = 66.0;

/// The editor layout (logical pixels): the display and meters on top, the
/// gate and its key below, then the shaper, the ducker and the output.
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
    let power =
        |param, gx: f32, gy: f32, gw: f32| toggle(param, gx + gw - 58.0, gy + 4.0, 50.0, "On");
    let row = |x0: f32, y: f32, items: &[(usize, f32, &'static str)]| {
        items
            .iter()
            .enumerate()
            .map(|(i, &(p, size, label))| knob(p, x0 + PITCH * i as f32, y, size, label))
            .collect::<Vec<_>>()
    };
    let (r2, r3, gh) = (230.0, 382.0, 144.0);
    let (k2, k3) = (r2 + 60.0, r3 + 60.0);
    let (s2, s3) = (r2 + 116.0, r3 + 116.0);
    let mut w = vec![
        Widget::Display {
            rect: R::new(16.0, 62.0, 624.0, 160.0),
            id: display::HISTORY,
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
        // 1. Gate
        group(16.0, r2, 600.0, gh, "Gate"),
        power(GATE_ON, 16.0, r2, 600.0),
        switch(GATE_MODE, 32.0, s2, 216.0, "Mode"),
        switch(LOOKAHEAD, 266.0, s2, 334.0, "Look-ahead"),
        // 2. Key
        group(626.0, r2, 338.0, gh, "Key"),
        toggle(KEY_LISTEN, 830.0, k2 - 11.0, 118.0, "Listen"),
        switch(KEY_SOURCE, 642.0, s2, 306.0, "Key source"),
        // 3. Transient shaper
        group(16.0, r3, 220.0, gh, "Transients"),
        toggle(SHAPE_ON, 32.0, s3, 70.0, "On"),
        toggle(CLIP_GUARD, 110.0, s3, 110.0, "Clip guard"),
        // 4. Ducker and pump
        group(246.0, r3, 510.0, gh, "Duck and pump"),
        switch(DUCK_MODE, 262.0, s3, 208.0, "Duck mode"),
        switch(PUMP_RATE, 482.0, s3, 258.0, "Pump rate"),
        // 5. Output
        group(766.0, r3, 198.0, gh, "Output"),
        Widget::Reduction {
            rect: R::new(822.0, s3 + 8.0, 112.0, 7.0),
        },
    ];
    w.extend(row(
        60.0,
        k2,
        &[
            (THRESHOLD, BIG, "Threshold"),
            (RANGE, SMALL, "Range"),
            (ATTACK, SMALL, "Attack"),
            (HOLD, SMALL, "Hold"),
            (RELEASE, SMALL, "Release"),
            (HYSTERESIS, SMALL, "Hysteresis"),
        ],
    ));
    w.extend(row(
        676.0,
        k2,
        &[(KEY_HPF, SMALL, "High-pass"), (KEY_LPF, SMALL, "Low-pass")],
    ));
    w.extend(row(
        60.0,
        k3,
        &[
            (TR_ATTACK, BIG, "Attack"),
            (TR_SUSTAIN, BIG, "Sustain"),
            (TR_SPEED, SMALL, "Speed"),
        ],
    ));
    w.extend(row(
        300.0,
        k3,
        &[
            (DUCK_DEPTH, BIG, "Depth"),
            (DUCK_THRESHOLD, SMALL, "Threshold"),
            (DUCK_ATTACK, SMALL, "Attack"),
            (DUCK_HOLD, SMALL, "Hold"),
            (DUCK_RELEASE, SMALL, "Release"),
            (PUMP_SHAPE, SMALL, "Shape"),
        ],
    ));
    w.extend(row(
        832.0,
        k3,
        &[(MIX, SMALL, "Mix"), (OUTPUT, BIG, "Output")],
    ));
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "GATE AND TRANSIENTS",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruGate {
    engine: engine::Engine,
    shared: Arc<Shared>,
}

impl NiruGate {
    fn wanted_look(values: &[f32]) -> usize {
        (values[LOOKAHEAD] as usize).min(LOOKAHEAD_MS.len() - 1)
    }

    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }

    #[cfg(test)]
    pub(crate) fn engine_mut(&mut self) -> &mut engine::Engine {
        &mut self.engine
    }
}

impl Plugin for NiruGate {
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

    fn sidechain() -> bool {
        true
    }

    /// The look-ahead is chosen here and in `reset`, never in `process`,
    /// so the latency the host compensates stays true.
    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let look = Self::wanted_look(&shared.snapshot());
        // Empty history columns show nothing (not 0 dBFS).
        for i in 0..engine::scope::HIST_LEN {
            shared.scope[engine::scope::IN + i].set(engine::FLOOR_DB);
            shared.scope[engine::scope::KEY + i].set(engine::FLOOR_DB);
        }
        NiruGate {
            engine: engine::Engine::new(sample_rate, look),
            shared,
        }
    }

    fn reset(&mut self) {
        // Called on the audio thread by some hosts: no allocation here.
        let look = (self.shared.get(LOOKAHEAD) as usize).min(LOOKAHEAD_MS.len() - 1);
        self.engine.set_look(look);
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(
            values,
            &ctx.transport,
            ctx.block_offset,
            ctx.sidechain,
            l,
            r,
            Some(&ctx.shared.scope),
        );
    }

    fn scope_len() -> usize {
        engine::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == display::HISTORY {
            display::draw(c, rect, shared, pal);
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::HISTORY {
            display::background(c, rect, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::HISTORY {
            display::look(shared)
        } else {
            0
        }
    }

    fn reduction_db(&self) -> f32 {
        self.engine.reduction_db
    }

    fn latency(&self) -> u32 {
        self.engine.latency() as u32
    }

    fn tail_samples(&self) -> u32 {
        // Only the look-ahead delay: every stage is a gain.
        self.engine.latency() as u32
    }

    fn needs_restart(&self, values: &[f32]) -> bool {
        Self::wanted_look(values) != self.engine.look_choice()
    }
}

niruaudio::export_plugin!(NiruGate);

#[cfg(test)]
mod tests;
