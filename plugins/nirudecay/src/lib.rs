//! NIRUDECAY: time-based disintegration. A captured loop (or the input
//! written into it) plays on and on and wears a little on every pass,
//! like a tape loop slowly eroding, until only a ghost remains. CLAP and
//! VST3.
pub mod display;
pub mod engine;
pub mod keep;
pub mod params;
#[cfg(test)]
mod tests;
pub mod wear;

use engine::Engine;
use keep::Link;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::hw::{knob, HwKnob};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-the-last-hymn-on-tape.toml"),
    include_str!("../presets/03-rust-on-the-capstan.toml"),
    include_str!("../presets/04-a-choir-forgets.toml"),
    include_str!("../presets/05-sixty-minute-ruin.toml"),
    include_str!("../presets/06-noir-cassette-in-the-glovebox.toml"),
    include_str!("../presets/07-the-tape-in-the-flooded-cellar.toml"),
    include_str!("../presets/08-confession-on-wax.toml"),
    include_str!("../presets/09-lacquer-from-the-asylum.toml"),
    include_str!("../presets/10-wire-from-the-front.toml"),
    include_str!("../presets/11-numbers-on-steel.toml"),
    include_str!("../presets/12-generation-loss.toml"),
    include_str!("../presets/13-machine-hall-memory.toml"),
    include_str!("../presets/14-furnace-loop.toml"),
    include_str!("../presets/15-overdubbed-seance.toml"),
    include_str!("../presets/16-ash-sermon.toml"),
    include_str!("../presets/17-ghost-only.toml"),
    include_str!("../presets/18-scrub-by-hand.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDECAY",
    slug: "nirudecay",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A captured loop that erodes pass by pass, like an old tape loop, until only a ghost remains",
    clap_id: "io.github.nirucon.nirudecay",
    clap_features: &["audio-effect", "delay", "distortion", "stereo"],
    vst3_cid: [
        0x6e, 0x31, 0xd3, 0xca, 0x9b, 0x41, 0x4d, 0x27, 0x8a, 0x0c, 0x55, 0xe1, 0x3f, 0x92, 0xd7,
        0x04,
    ],
    vst3_category: "Fx|Delay|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudecay",
    lv2_class: "lv2:DelayPlugin",
};

pub const WIDTH: f32 = 860.0;
pub const HEIGHT: f32 = 560.0;
const SMALL: f32 = 36.0;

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
        rect: R::new(x, y, w, 20.0),
        label,
    };
    let switch = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let (r1, r2) = (270.0, 418.0);
    let w = vec![
        Widget::Display {
            rect: display::RECT,
            id: display::SCREEN,
        },
        // Capture.
        group(16.0, r1, 292.0, 138.0, "Capture"),
        toggle(CAPTURE, 30.0, r1 + 22.0, 88.0, "Capture"),
        switch(AUTO, 128.0, r1 + 22.0, 166.0, "Auto"),
        switch(LENGTH_MODE, 30.0, r1 + 74.0, 88.0, "Length"),
        knob(BARS, 176.0, r1 + 92.0, SMALL, "Bars"),
        knob(SECONDS, 250.0, r1 + 92.0, SMALL, "Seconds"),
        // Erosion.
        group(316.0, r1, 316.0, 138.0, "Erosion"),
        knob(DECAY, 374.0, r1 + 78.0, 64.0, "Decay"),
        switch(EROSION, 436.0, r1 + 22.0, 182.0, "Erosion"),
        knob(MINUTES, 488.0, r1 + 92.0, SMALL, "Minutes"),
        knob(PASSES, 572.0, r1 + 92.0, SMALL, "Passes"),
        // Hold.
        group(640.0, r1, 204.0, 138.0, "Hold"),
        toggle(FREEZE, 654.0, r1 + 22.0, 84.0, "Freeze"),
        toggle(RESET, 746.0, r1 + 22.0, 84.0, "Reset"),
        toggle(REWIND, 654.0, r1 + 52.0, 84.0, "Rewind"),
        toggle(KEEP, 746.0, r1 + 52.0, 84.0, "Keep loop"),
        switch(PLAY, 654.0, r1 + 96.0, 176.0, "Play"),
        // The medium and its wear.
        group(16.0, r2, 616.0, 130.0, "Medium"),
        switch(CHARACTER, 30.0, r2 + 22.0, 588.0, "Medium"),
        knob(FLAKING, 58.0, r2 + 86.0, SMALL, "Flaking"),
        knob(WOBBLE, 126.0, r2 + 86.0, SMALL, "Wobble"),
        knob(HISS, 194.0, r2 + 86.0, SMALL, "Hiss"),
        knob(FADE, 262.0, r2 + 86.0, SMALL, "Fade"),
        knob(SAG, 330.0, r2 + 86.0, SMALL, "Sag"),
        knob(COLLAPSE, 398.0, r2 + 86.0, SMALL, "Collapse"),
        knob(GRIT, 466.0, r2 + 86.0, SMALL, "Grit"),
        knob(PRINT, 534.0, r2 + 86.0, SMALL, "Print"),
        knob(OVERDUB, 600.0, r2 + 86.0, SMALL, "Overdub"),
        // Out.
        group(640.0, r2, 204.0, 130.0, "Output"),
        knob(DRY, 680.0, r2 + 66.0, 40.0, "Dry"),
        knob(LOOP, 742.0, r2 + 66.0, 40.0, "Loop"),
        knob(OUTPUT, 804.0, r2 + 66.0, 40.0, "Output"),
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "TAPE LOOP EROSION",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruDecay {
    pub engine: Engine,
    link: Arc<Link>,
}

impl Drop for NiruDecay {
    fn drop(&mut self) {
        self.link.quit.store(true, Ordering::Release);
    }
}

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): how fast it
/// decays, five kinds of wear, the loop's level and the output.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(DECAY, "Decay"),
    knob(FLAKING, "Flaking"),
    knob(WOBBLE, "Wobble"),
    knob(HISS, "Hiss"),
    knob(FADE, "Fade"),
    knob(GRIT, "Grit"),
    knob(LOOP, "Loop"),
    knob(OUTPUT, "Output"),
];

impl Plugin for NiruDecay {
    fn hw_knobs() -> &'static [HwKnob] {
        &HW_KNOBS
    }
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
    fn scope_len() -> usize {
        engine::scope::END
    }
    fn data_len() -> usize {
        engine::data::COUNT
    }
    fn strings() -> &'static [&'static str] {
        keep::STRINGS
    }
    fn presets_load_data() -> bool {
        // The loop's wear belongs to the project, not to a preset.
        false
    }
    fn preview() -> bool {
        false
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let link = Arc::new(Link::default());
        keep::spawn(shared.clone(), link.clone());
        NiruDecay {
            engine: Engine::new(sr, shared, link.clone()),
            link,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, &ctx.transport, l, r);
    }
    fn busy(&self) -> bool {
        self.engine.busy()
    }
    fn tail_samples(&self) -> u32 {
        self.engine.tail()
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
    fn display_help(_id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        display::help(x, y, rect)
    }
    fn lv2() -> bool {
        // The loop is kept in the state as text: CLAP and VST3.
        false
    }
}

niruaudio::export_plugin!(NiruDecay);
