//! NIRUOMEN: a slow composer. It writes melodies, chords, a bass line and
//! a pedal tone in a key, on four MIDI channels, for instruments after
//! it; the audio passes through untouched. CLAP note effect and VST3
//! MIDI effect.
pub mod display;
pub mod engine;
pub mod gen;
pub mod params;
#[cfg(test)]
mod tests;

use engine::Engine;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Note, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-vigil-in-aeolian.toml"),
    include_str!("../presets/03-procession-of-the-hooded.toml"),
    include_str!("../presets/04-locrian-catacomb.toml"),
    include_str!("../presets/05-hungarian-requiem.toml"),
    include_str!("../presets/06-whole-tone-fog.toml"),
    include_str!("../presets/07-rain-on-the-detective.toml"),
    include_str!("../presets/08-smoke-and-minor-sixths.toml"),
    include_str!("../presets/09-foundry-bells.toml"),
    include_str!("../presets/10-rite-of-the-iron-choir.toml"),
    include_str!("../presets/11-sermon-in-a-dead-tongue.toml"),
    include_str!("../presets/12-pedal-and-ash.toml"),
    include_str!("../presets/13-the-same-dream-again.toml"),
    include_str!("../presets/14-follow-my-hand.toml"),
    include_str!("../presets/15-free-time-ritual.toml"),
    include_str!("../presets/16-bass-and-bones.toml"),
    include_str!("../presets/17-torchlit-procession.toml"),
    include_str!("../presets/18-frozen-keep.toml"),
    include_str!("../presets/19-crypt-bordun.toml"),
    include_str!("../presets/20-banners-at-dusk.toml"),
    include_str!("../presets/21-war-drums-below.toml"),
    include_str!("../presets/22-hearth-and-candle.toml"),
    include_str!("../presets/23-before-the-storm.toml"),
    include_str!("../presets/24-abyss-throne.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUOMEN",
    slug: "niruomen",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A slow generative composer: dark melodies, chords, bass and pedal tones in a key, as MIDI on four channels",
    clap_id: "io.github.nirucon.niruomen",
    clap_features: &["note-effect", "audio-effect", "utility", "stereo"],
    vst3_cid: [
        0x2f, 0x84, 0x7a, 0x11, 0xc6, 0x5e, 0x49, 0x0b, 0x93, 0xd2, 0x1e, 0x6a, 0x08, 0xbf, 0x5c,
        0x37,
    ],
    vst3_category: "Fx|Generator",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruomen",
    lv2_class: "lv2:GeneratorPlugin",
};

pub const WIDTH: f32 = 860.0;
pub const HEIGHT: f32 = 898.0;

/// A DUNGEON lane's group: x, width, label, its On and its knobs.
type DungeonGroup = (
    f32,
    f32,
    &'static str,
    usize,
    &'static [(usize, &'static str)],
);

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
    let (r1, r2, r3, r4) = (292.0, 452.0, 658.0, 754.0);
    let mut w = vec![
        Widget::Display {
            rect: display::RECT,
            id: display::SCREEN,
        },
        // The clock.
        group(16.0, r1, 200.0, 150.0, "Clock"),
        toggle(RUN, 28.0, r1 + 22.0, 84.0, "Run"),
        toggle(HOLD, 120.0, r1 + 22.0, 84.0, "Hold"),
        switch(CLOCK, 28.0, r1 + 66.0, 176.0, "Clock"),
        knob(TEMPO, 62.0, r1 + 120.0, 30.0, "Tempo"),
        toggle(THRU, 112.0, r1 + 112.0, 92.0, "Thru"),
        // The key and the seed.
        group(224.0, r1, 300.0, 150.0, "Key"),
        knob(ROOT, 266.0, r1 + 54.0, 36.0, "Root"),
        knob(SCALE, 336.0, r1 + 54.0, 36.0, "Scale"),
        knob(SEED, 406.0, r1 + 54.0, 36.0, "Seed"),
        knob(CYCLE, 476.0, r1 + 54.0, 36.0, "Cycle"),
        toggle(LOCK, 236.0, r1 + 120.0, 70.0, "Lock"),
        switch(FOLLOW, 316.0, r1 + 119.0, 196.0, "Follow"),
        // The shape of it.
        group(532.0, r1, 312.0, 150.0, "Shape"),
        knob(LEAP, 572.0, r1 + 52.0, 30.0, "Leap"),
        knob(RANGE, 644.0, r1 + 52.0, 30.0, "Range"),
        knob(MEMORY, 716.0, r1 + 52.0, 30.0, "Memory"),
        knob(VARY, 788.0, r1 + 52.0, 30.0, "Vary"),
        knob(TIE, 608.0, r1 + 116.0, 30.0, "Tie"),
        knob(HUMANIZE, 680.0, r1 + 116.0, 30.0, "Humanize"),
        knob(SILENCE, 752.0, r1 + 116.0, 30.0, "Silence"),
    ];
    // The lanes.
    let extras: [&[(usize, &'static str)]; LANES] = [
        &[],
        &[(SIZE, "Size"), (CHANGE, "Change")],
        &[(WALK, "Walk")],
        &[(DRONE, "Notes")],
    ];
    for l in 0..LANES {
        let gx = 16.0 + l as f32 * 209.0;
        w.push(group(gx, r2, 203.0, 196.0, LANE_NAMES[l]));
        w.push(toggle(lane(l, L_ON), gx + 12.0, r2 + 22.0, 70.0, "On"));
        let mut cells: Vec<(usize, &'static str)> = vec![
            (lane(l, L_CHANNEL), "Channel"),
            (lane(l, L_RATE), "Rate"),
            (lane(l, L_LENGTH), "Length"),
            (lane(l, L_REST), "Rest"),
            (lane(l, L_VELOCITY), "Velocity"),
            (lane(l, L_OCTAVE), "Octave"),
        ];
        cells.extend_from_slice(extras[l]);
        for (k, (p, label)) in cells.into_iter().enumerate() {
            let x = gx + 30.0 + (k % 4) as f32 * 48.0;
            let y = r2 + 86.0 + (k / 4) as f32 * 66.0;
            w.push(knob(p, x, y, 28.0, label));
        }
    }
    // The melody's degrees.
    w.push(group(16.0, r3, 828.0, 88.0, "Melody degrees"));
    #[allow(clippy::needless_range_loop)]
    for d in 0..DEGREES {
        const LABELS: [&str; DEGREES] = ["1", "2", "3", "4", "5", "6", "7"];
        w.push(knob(
            WEIGHT + d,
            150.0 + d as f32 * 96.0,
            r3 + 44.0,
            30.0,
            LABELS[d],
        ));
    }
    // 1.21 DUNGEON: the mode, the voicing and the three lanes it adds.
    w.push(group(16.0, r4, 136.0, 130.0, "Mode"));
    w.push(switch(MODE, 28.0, r4 + 40.0, 112.0, "Mode"));
    w.push(knob(VOICING, 84.0, r4 + 100.0, 28.0, "Voicing"));
    let dungeon_lanes: [DungeonGroup; 3] = [
        (
            158.0,
            298.0,
            "Fanfare",
            FAN_ON,
            &[
                (FAN_CH, "Channel"),
                (FAN_RATE, "Rate"),
                (FAN_FIG, "Figure"),
                (FAN_REST, "Rest"),
                (FAN_VEL, "Velocity"),
                (FAN_OCT, "Octave"),
            ],
        ),
        (
            462.0,
            166.0,
            "Double",
            DBL_ON,
            &[
                (DBL_CH, "Channel"),
                (DBL_INT, "Interval"),
                (DBL_VEL, "Velocity"),
            ],
        ),
        (
            634.0,
            210.0,
            "Drums",
            DRM_ON,
            &[
                (DRM_CH, "Channel"),
                (DRM_FIG, "Figure"),
                (DRM_VEL, "Velocity"),
                (DRM_FILL, "Fill"),
            ],
        ),
    ];
    for (gx, gw, label, on, cells) in dungeon_lanes {
        w.push(group(gx, r4, gw, 130.0, label));
        w.push(toggle(on, gx + 12.0, r4 + 22.0, 70.0, "On"));
        for (k, (p, l)) in cells.iter().enumerate() {
            w.push(knob(*p, gx + 30.0 + k as f32 * 48.0, r4 + 86.0, 28.0, l));
        }
    }
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "SLOW DARK COMPOSER",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruOmen {
    pub engine: Engine,
}

impl Plugin for NiruOmen {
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
    fn note_output() -> bool {
        true
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruOmen {
            engine: Engine::new(sr, shared),
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], _r: &mut [f32]) {
        // The audio passes as it came.
        self.engine
            .process(values, &ctx.transport, ctx.notes, l.len());
    }
    fn take_notes(&mut self, out: &mut dyn FnMut(Note)) {
        for n in self.engine.out.drain(..) {
            out(n);
        }
    }
    fn busy(&self) -> bool {
        self.engine.running() || self.engine.sounding()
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
    fn display_mouse(
        _id: u32,
        ev: niruaudio::gui::editor::MouseEvent,
        x: f32,
        y: f32,
        rect: R,
        shared: &Shared,
    ) -> bool {
        display::mouse(ev, x, y, rect, shared)
    }
    fn display_help(_id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        display::help(x, y, rect)
    }
}

niruaudio::export_plugin!(NiruOmen);
