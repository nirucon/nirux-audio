//! NIRUSHAPE: drawn, tempo-synced shapes for volume, filter cutoff and pan,
//! a trance gate, stutter repeats, an envelope follower and shapes
//! restarted by hits on the input or a sidechain (CLAP, VST3). For
//! industrial, death industrial and ritual music as much as for ordinary
//! pumping, gating and auto-pan. See NOTES.md for the design.
pub mod display;
pub mod engine;
pub mod params;
pub mod pattern;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::{MouseEvent, ALL_PAGES};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-pump-1-4.toml"),
    include_str!("../presets/03-pump-1-8-light.toml"),
    include_str!("../presets/04-kick-retrigger-duck.toml"),
    include_str!("../presets/05-drone-breath-2-bars.toml"),
    include_str!("../presets/06-trance-gate-1-16.toml"),
    include_str!("../presets/07-offbeat-chop.toml"),
    include_str!("../presets/08-accented-32-gate.toml"),
    include_str!("../presets/09-triplet-tremolo.toml"),
    include_str!("../presets/10-slow-autopan.toml"),
    include_str!("../presets/11-ping-pong-1-8.toml"),
    include_str!("../presets/12-ritual-circle.toml"),
    include_str!("../presets/13-filter-sweep-2-bars.toml"),
    include_str!("../presets/14-step-wah-1-16.toml"),
    include_str!("../presets/15-breathing-filter.toml"),
    include_str!("../presets/16-machine-press.toml"),
    include_str!("../presets/17-factory-conveyor.toml"),
    include_str!("../presets/18-piston-stutter.toml"),
    include_str!("../presets/19-corroded-signal.toml"),
    include_str!("../presets/20-dying-machine.toml"),
    include_str!("../presets/21-bunker-pulse.toml"),
    include_str!("../presets/22-procession-swell.toml"),
    include_str!("../presets/23-trance-state-1-8t.toml"),
    include_str!("../presets/24-drum-circle-breath.toml"),
    include_str!("../presets/25-glitch-repeats.toml"),
    include_str!("../presets/26-bar-end-repeat.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSHAPE",
    slug: "nirushape",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Drawn volume, filter and pan shapes, trance gate and stutter, tempo synced",
    clap_id: "io.github.nirucon.nirushape",
    clap_features: &["audio-effect", "tremolo", "filter", "glitch", "stereo"],
    vst3_cid: [
        0x2b, 0x62, 0x77, 0xa8, 0x08, 0xe4, 0x5c, 0xc8, 0x96, 0x8a, 0xed, 0xbc, 0x39, 0x3f, 0xfe,
        0xeb,
    ],
    vst3_category: "Fx|Modulation",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirushape",
    lv2_class: "lv2:ModulatorPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 46.0;
const PITCH: f32 = 66.0;
/// The page tabs and the shape display.
pub const TABS: R = R::new(16.0, 60.0, 520.0, 24.0);
pub const DISPLAY: R = R::new(16.0, 90.0, 948.0, 200.0);
/// The two rows of controls under the display.
const ROW1: f32 = 298.0;
const ROW2: f32 = 422.0;
const GH: f32 = 116.0;

pub const PAGES: &[&str] = &["VOLUME", "FILTER", "PAN", "GATE", "STUTTER"];
pub const PAGE_VOL: usize = 0;
pub const PAGE_FLT: usize = 1;
pub const PAGE_PAN: usize = 2;
pub const PAGE_GATE: usize = 3;
pub const PAGE_STUT: usize = 4;

/// The editor layout (logical pixels): the page tabs, the display where
/// shapes are drawn, the controls of the page's lane, then the trigger,
/// the envelope follower and the output, on every page.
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
    let (k1, s1, t1) = (ROW1 + 58.0, ROW1 + 56.0, ROW1 + 56.0);
    let knobs = |x0: f32, y: f32, items: &[(usize, f32, &'static str)]| {
        items
            .iter()
            .enumerate()
            .map(|(i, &(p, size, label))| knob(p, x0 + PITCH * i as f32, y, size, label))
            .collect::<Vec<_>>()
    };
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    let add = |w2: Vec<Widget>, page: u8, w: &mut Vec<Widget>, pages: &mut Vec<u8>| {
        pages.extend(std::iter::repeat_n(page, w2.len()));
        w.extend(w2);
    };
    add(
        vec![Widget::Display {
            rect: DISPLAY,
            id: display::SHAPES,
        }],
        ALL_PAGES,
        &mut w,
        &mut pages,
    );
    // Row 1: the lane of the page.
    let lane = |name: &'static str, on: usize, pattern: usize, rest: Vec<Widget>| -> Vec<Widget> {
        let mut v = vec![
            group(16.0, ROW1, 948.0, GH, name),
            toggle(on, 32.0, t1, 64.0, "On"),
            switch(pattern, 112.0, s1, 160.0, "Pattern"),
        ];
        v.extend(rest);
        v
    };
    add(
        lane(
            "Volume",
            VOL_ON,
            VOL_PATTERN,
            knobs(
                330.0,
                k1,
                &[(VOL_RATE, SMALL, "Rate"), (VOL_DEPTH, BIG, "Depth")],
            ),
        ),
        PAGE_VOL as u8,
        &mut w,
        &mut pages,
    );
    let mut f = vec![switch(FLT_TYPE, 290.0, s1, 130.0, "Type")];
    f.extend(knobs(
        470.0,
        k1,
        &[
            (FLT_RATE, SMALL, "Rate"),
            (FLT_DEPTH, BIG, "Depth"),
            (FLT_MIN, SMALL, "Min"),
            (FLT_MAX, SMALL, "Max"),
            (FLT_RESO, SMALL, "Resonance"),
        ],
    ));
    add(
        lane("Filter", FLT_ON, FLT_PATTERN, f),
        PAGE_FLT as u8,
        &mut w,
        &mut pages,
    );
    add(
        lane(
            "Pan",
            PAN_ON,
            PAN_PATTERN,
            knobs(
                330.0,
                k1,
                &[(PAN_RATE, SMALL, "Rate"), (PAN_DEPTH, BIG, "Depth")],
            ),
        ),
        PAGE_PAN as u8,
        &mut w,
        &mut pages,
    );
    let mut g = vec![switch(GATE_STEPS, 290.0, s1, 120.0, "Steps")];
    g.extend(knobs(
        460.0,
        k1,
        &[
            (GATE_RATE, SMALL, "Step"),
            (GATE_DEPTH, BIG, "Depth"),
            (GATE_LENGTH, SMALL, "Length"),
            (GATE_ATTACK, SMALL, "Attack"),
            (GATE_RELEASE, SMALL, "Release"),
            (GATE_ACCENT, SMALL, "Accent"),
        ],
    ));
    add(
        lane("Trance gate", GATE_ON, GATE_PATTERN, g),
        PAGE_GATE as u8,
        &mut w,
        &mut pages,
    );
    let mut s = vec![
        group(16.0, ROW1, 948.0, GH, "Stutter"),
        switch(STUT_MODE, 32.0, s1, 200.0, "Mode"),
        switch(STUT_PATTERN, 250.0, s1, 160.0, "Pattern"),
    ];
    s.extend(knobs(
        470.0,
        k1,
        &[
            (STUT_GRID, SMALL, "Grid"),
            (STUT_REPEAT, SMALL, "Repeat"),
            (STUT_CHANCE, SMALL, "Chance"),
            (STUT_EDGE, SMALL, "Edge"),
        ],
    ));
    add(s, PAGE_STUT as u8, &mut w, &mut pages);
    // Row 2 on every page.
    let (a2, b2) = (ROW2 + 40.0, ROW2 + 84.0);
    let k2 = ROW2 + 58.0;
    let mut all = vec![
        group(16.0, ROW2, 300.0, GH, "Trigger"),
        switch(TRIG_SOURCE, 32.0, a2, 180.0, "Restart by"),
        switch(TRIG_MODE, 32.0, b2, 180.0, "After a hit"),
        knob(TRIG_THRESHOLD, 262.0, k2, SMALL, "Threshold"),
        group(326.0, ROW2, 434.0, GH, "Envelope follower"),
        switch(ENV_SOURCE, 342.0, a2, 150.0, "Follow"),
        switch(ENV_TARGET, 342.0, b2, 220.0, "Target"),
        group(770.0, ROW2, 194.0, GH, "Output"),
    ];
    all.extend(knobs(
        602.0,
        k2,
        &[
            (ENV_AMOUNT, SMALL, "Amount"),
            (ENV_ATTACK, SMALL, "Attack"),
            (ENV_RELEASE, SMALL, "Release"),
        ],
    ));
    all.extend(knobs(
        800.0,
        k2,
        &[
            (SMOOTH, SMALL, "Smooth"),
            (MIX, SMALL, "Mix"),
            (OUTPUT, SMALL, "Output"),
        ],
    ));
    add(all, ALL_PAGES, &mut w, &mut pages);
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "SHAPES, GATE AND STUTTER",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: engine::scope::PAGE,
        widget_page: pages,
        ..Default::default()
    }
}

pub struct NiruShape {
    engine: engine::Engine,
    shared: Arc<Shared>,
}

impl NiruShape {
    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }
}

impl Plugin for NiruShape {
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

    fn data_len() -> usize {
        pattern::DATA_LEN
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruShape {
            engine: engine::Engine::new(sample_rate),
            shared,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.sync_data(&self.shared);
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
        if id == display::SHAPES {
            display::draw(c, rect, shared, pal);
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::SHAPES {
            display::background(c, rect, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::SHAPES {
            display::look(shared)
        } else {
            0
        }
    }

    fn draw_display_overlay(
        id: u32,
        c: &mut Canvas,
        rect: R,
        shared: &Shared,
        pal: &Palette,
    ) -> Vec<R> {
        if id == display::SHAPES {
            display::draw_overlay(c, rect, shared, pal)
        } else {
            Vec::new()
        }
    }

    fn display_overlay_look(id: u32, shared: &Shared) -> u64 {
        if id == display::SHAPES {
            display::overlay_look(shared)
        } else {
            0
        }
    }

    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        id == display::SHAPES && display::mouse(ev, x, y, rect, shared)
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        if id == display::SHAPES {
            display::help(x, y, rect, shared)
        } else {
            None
        }
    }

    fn tail_samples(&self) -> u32 {
        self.engine.tail_samples()
    }
}

niruaudio::export_plugin!(NiruShape);

#[cfg(test)]
mod tests;
