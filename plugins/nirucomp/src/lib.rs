//! NIRUCOMP: compressor with five characters (Clean VCA, FET, Opto, Tube
//! and Smash), a sidechain input (CLAP, VST3), honest auto makeup and
//! parallel mix, for fat drums, beats, vocals, bass and buses. See
//! NOTES.md for the design.
pub mod display;
pub mod engine;
pub mod filter;
pub mod multiband;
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
    // Drums
    include_str!("../presets/02-fat-kick.toml"),
    include_str!("../presets/03-kick-punch.toml"),
    include_str!("../presets/04-snare-crack.toml"),
    include_str!("../presets/05-fat-snare.toml"),
    include_str!("../presets/06-tom-thunder.toml"),
    include_str!("../presets/07-room-smash.toml"),
    include_str!("../presets/08-drum-bus-glue.toml"),
    include_str!("../presets/09-parallel-drum-crush.toml"),
    include_str!("../presets/10-nirubeat-machine-bus.toml"),
    include_str!("../presets/11-industrial-squash.toml"),
    include_str!("../presets/12-doom-drum-weight.toml"),
    include_str!("../presets/13-overheads-tame.toml"),
    // Beats and buses
    include_str!("../presets/14-beat-glue.toml"),
    include_str!("../presets/15-kick-pump.toml"),
    include_str!("../presets/16-mix-bus-glue.toml"),
    include_str!("../presets/38-multiband-mix-bus.toml"),
    include_str!("../presets/17-master-gentle.toml"),
    // Vocals
    include_str!("../presets/18-clean-vocal-level.toml"),
    include_str!("../presets/19-death-growl-wall.toml"),
    include_str!("../presets/20-doom-chant.toml"),
    include_str!("../presets/21-whisper-upfront.toml"),
    include_str!("../presets/22-backing-vocals.toml"),
    include_str!("../presets/23-goth-baritone.toml"),
    // Bass
    include_str!("../presets/24-bass-even.toml"),
    include_str!("../presets/25-goth-bass-pick.toml"),
    include_str!("../presets/26-sludge-bass.toml"),
    include_str!("../presets/37-bass-under-kick.toml"),
    include_str!("../presets/39-multiband-bass-control.toml"),
    // Guitars
    include_str!("../presets/27-guitar-wall.toml"),
    include_str!("../presets/28-clean-guitar-sustain.toml"),
    include_str!("../presets/29-acoustic-strum.toml"),
    // Synths and pads
    include_str!("../presets/30-pad-breathe.toml"),
    include_str!("../presets/31-drone-glue.toml"),
    include_str!("../presets/32-synth-lead.toml"),
    // Dark and creative
    include_str!("../presets/33-crypt-pump.toml"),
    include_str!("../presets/34-all-buttons-ritual.toml"),
    include_str!("../presets/35-black-tape-crush.toml"),
    include_str!("../presets/36-funeral-swell.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUCOMP",
    slug: "nirucomp",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Compressor with classic characters for drums, beats, vocals, bass and buses",
    clap_id: "io.github.nirucon.nirucomp",
    clap_features: &["audio-effect", "compressor", "stereo"],
    vst3_cid: [
        0x3f, 0x2e, 0x87, 0xe2, 0x31, 0x21, 0x1d, 0x68, 0xef, 0x93, 0x3b, 0xca, 0xe8, 0x04, 0xd1,
        0x9c,
    ],
    vst3_category: "Fx|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirucomp",
    lv2_class: "lv2:CompressorPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 716.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 46.0;
const PITCH: f32 = 66.0;

/// The editor layout (logical pixels): the displays and meters on top,
/// the character and the compressor below, then the key and the output.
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
    let r4 = r3 + gh + 10.0;
    let (k4, s4) = (r4 + 60.0, r4 + 116.0);
    let mut w = vec![
        Widget::Display {
            rect: display::HISTORY_RECT,
            id: display::HISTORY,
        },
        Widget::Display {
            rect: display::CURVE_RECT,
            id: display::CURVE,
        },
        Widget::Vu {
            meter: MeterSource::Input,
            rect: R::new(688.0, 74.0, 134.0, 136.0),
            label: "Input",
        },
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(830.0, 74.0, 134.0, 136.0),
            label: "Output",
        },
        // 1. Character
        group(16.0, r2, 290.0, gh, "Character"),
        switch(CHARACTER, 32.0, s2, 258.0, "Character"),
        toggle(ALL_IN, 110.0, k2 - 11.0, 84.0, "All-in"),
        // 2. Compressor
        group(316.0, r2, 448.0, gh, "Compressor"),
        switch(LOOKAHEAD, 332.0, s2, 236.0, "Look-ahead"),
        toggle(AUTO_RELEASE, 584.0, s2, 120.0, "Auto release"),
        // 3. Shape
        group(774.0, r2, 190.0, gh, "Shape"),
        // 4. Key
        group(16.0, r3, 400.0, gh, "Key"),
        toggle(KEY_LISTEN, 176.0, k3 - 11.0, 90.0, "Listen"),
        switch(KEY_SOURCE, 32.0, s3, 220.0, "Key source"),
        // 5. Output
        group(426.0, r3, 538.0, gh, "Output"),
        switch(AUTO_MAKEUP, 442.0, s3, 170.0, "Auto makeup"),
        Widget::Reduction {
            rect: R::new(746.0, k3 + 6.0, 200.0, 7.0),
        },
        // Multiband (0.16).
        group(16.0, r4, 948.0, gh, "Multiband"),
        switch(BANDS, 32.0, s4, 220.0, "Bands"),
    ];
    w.extend(row(
        330.0,
        k4,
        &[(X_LOW, SMALL, "X low"), (X_HIGH, SMALL, "X high")],
    ));
    w.extend(row(
        560.0,
        k4,
        &[
            (LOW_THR, SMALL, "Low thr"),
            (MID_THR, SMALL, "Mid thr"),
            (HIGH_THR, SMALL, "High thr"),
        ],
    ));
    w.extend(row(60.0, k2, &[(DRIVE, SMALL, "Drive")]));
    w.extend(row(
        360.0,
        k2,
        &[
            (THRESHOLD, BIG, "Threshold"),
            (RATIO, BIG, "Ratio"),
            (KNEE, SMALL, "Knee"),
            (ATTACK, SMALL, "Attack"),
            (RELEASE, SMALL, "Release"),
        ],
    ));
    w.extend(row(
        836.0,
        k2,
        &[(PUNCH, SMALL, "Punch"), (THICK, SMALL, "Thick")],
    ));
    w.extend(row(
        60.0,
        k3,
        &[(KEY_HPF, SMALL, "High-pass"), (LINK, SMALL, "Link")],
    ));
    for (p, x, label) in [
        (MAKEUP, 486.0, "Makeup"),
        (MIX, 582.0, "Mix"),
        (OUTPUT, 678.0, "Output"),
    ] {
        w.push(knob(p, x, k3, BIG, label));
    }
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "COMPRESSOR",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruComp {
    engine: engine::Engine,
    /// Multiband mode (0.16); idle unless Bands is Multiband.
    mb: multiband::Multiband,
    shared: Arc<Shared>,
}

impl NiruComp {
    fn wanted_look(values: &[f32]) -> usize {
        (values[LOOKAHEAD].max(0.0) as usize).min(LOOKAHEAD_MS.len() - 1)
    }

    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }
}

impl Plugin for NiruComp {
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
            shared.scope[engine::scope::OUT + i].set(engine::FLOOR_DB);
        }
        shared.scope[engine::scope::LEVEL_NOW].set(engine::FLOOR_DB);
        NiruComp {
            engine: engine::Engine::new(sample_rate, look),
            mb: multiband::Multiband::new(sample_rate, look),
            shared,
        }
    }

    fn reset(&mut self) {
        // Called on the audio thread by some hosts: no allocation here.
        let look = (self.shared.get(LOOKAHEAD).max(0.0) as usize).min(LOOKAHEAD_MS.len() - 1);
        self.engine.set_look(look);
        self.engine.reset();
        self.mb.set_look(look);
        self.mb.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.mb.process(
            &mut self.engine,
            values,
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
        display::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        display::help(id, x, y, rect, shared)
    }

    fn reduction_db(&self) -> f32 {
        self.mb.reduction_db
    }

    fn latency(&self) -> u32 {
        self.engine.latency() as u32
    }

    /// The look-ahead delay and the ring of the colour's DC blocker.
    fn tail_samples(&self) -> u32 {
        self.engine.latency() as u32 + (self.engine.sample_rate() * 0.3) as u32
    }

    fn needs_restart(&self, values: &[f32]) -> bool {
        Self::wanted_look(values) != self.engine.look_choice()
    }
}

niruaudio::export_plugin!(NiruComp);

#[cfg(test)]
mod tests;
