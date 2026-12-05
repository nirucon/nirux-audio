//! NIRUMASTERLAB, the plugin: the mastering lab's macro chain on the
//! master bus (CLAP, VST3), with automatic level, deliverable previews
//! (CD 16-bit, vinyl, tape, platform level, codec band), the level
//! matched compare, every meter and live checks. The standalone app
//! (`src/bin/nirumasterlab`) shares the chain, the presets and this
//! editor's pages. See NOTES.md.
// Real-time entry points take the whole context as arguments.
#![allow(clippy::too_many_arguments)]
pub mod analysis_view;
pub mod curve;
pub mod detail;
pub mod engine;
pub mod lab;
pub mod ui;

use engine::Engine;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::{MouseEvent, ALL_PAGES};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use nirumasterlab_core::chain::TrackTone;
use nirumasterlab_core::params::*;
use std::sync::Arc;

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUMASTERLAB",
    slug: "nirumasterlab",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Mastering lab: loudness, weight, warmth, air, glue, width, clarity and tape macros, deliverable previews and checks",
    clap_id: "io.github.nirucon.nirumasterlab",
    clap_features: &["audio-effect", "mastering", "limiter", "stereo"],
    vst3_cid: [
        0x4b, 0x1e, 0xa7, 0x3c, 0x95, 0x02, 0x4f, 0x6d, 0xb8, 0x31, 0x7e, 0xc4, 0x52, 0x9a, 0x0d,
        0xe7,
    ],
    vst3_category: "Fx|Mastering|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirumasterlab",
    lv2_class: "lv2:DynamicsPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;
pub const PAGES: &[&str] = &[
    "Master", "Advanced", "Bands", "Output", "Analysis", "Checks",
];
pub const PAGE_BANDS: u8 = 2;
pub const PAGE_OUTPUT: u8 = 3;
pub const PAGE_ANALYSIS: u8 = 4;
pub const PAGE_CHECKS: u8 = 5;
pub const TABS: R = R::new(16.0, 60.0, 660.0, 24.0);

pub const METERS_RECT: R = R::new(16.0, 96.0, 948.0, 236.0);
pub const CHECKS_RECT: R = R::new(16.0, 96.0, 948.0, 380.0);

/// The macro knobs and the listening switches (the app's master page
/// uses them too, at its own offset).
pub fn macro_widgets(ox: f32, oy: f32, w: f32) -> Vec<Widget> {
    let mut v = vec![Widget::Group {
        rect: R::new(ox, oy, w, 136.0),
        label: "Macros",
    }];
    let names = [
        "Loudness", "Weight", "Warmth", "Air", "Glue", "Width", "Clarity", "Tape",
    ];
    let step = (w - 20.0) / 8.0;
    for (k, (p, name)) in MACROS.iter().zip(names).enumerate() {
        v.push(Widget::Knob {
            param: *p,
            x: ox + 10.0 + step * (k as f32 + 0.5),
            y: oy + 76.0,
            size: 54.0,
            label: name,
        });
    }
    v
}

fn knob(param: usize, x: f32, y: f32, label: &'static str) -> Widget {
    Widget::Knob {
        param,
        x,
        y,
        size: 38.0,
        label,
    }
}

fn switch(param: usize, x: f32, y: f32, w: f32, label: &'static str) -> Widget {
    Widget::Switch {
        param,
        rect: R::new(x, y, w, 24.0),
        label,
    }
}

fn group(x: f32, y: f32, w: f32, h: f32, label: &'static str) -> Widget {
    Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    }
}

/// The Advanced page's widgets, placed from (ox, oy).
pub fn advanced_widgets(ox: f32, oy: f32) -> Vec<Widget> {
    let x = |v: f32| ox + v;
    let y = |v: f32| oy + v;
    let k = 58.0;
    let mut w = vec![group(x(0.0), y(0.0), 330.0, 150.0, "Level")];
    for (i, (p, n)) in [
        (INPUT, "Input"),
        (DRIVE, "Push"),
        (CEILING, "Ceiling"),
        (LIM_RELEASE, "Release"),
        (CLIP, "Soft clip"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(knob(p, x(46.0 + k * i as f32), y(64.0), n));
    }
    w.push(switch(LEVEL_MODE, x(14.0), y(116.0), 140.0, "Level"));
    w.push(switch(
        LEVEL_MATCH,
        x(168.0),
        y(116.0),
        150.0,
        "Between songs",
    ));
    w.push(group(x(338.0), y(0.0), 610.0, 150.0, "EQ"));
    for (i, (p, n)) in [
        (LOWCUT, "Low cut"),
        (LOW_FREQ, "Low Hz"),
        (LOW_GAIN, "Low"),
        (MID_FREQ, "Mid Hz"),
        (MID_GAIN, "Mid"),
        (MID_Q, "Mid Q"),
        (HIGH_FREQ, "High Hz"),
        (HIGH_GAIN, "High"),
        (TILT, "Tilt"),
        (SIDE_AIR, "Side air"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(knob(p, x(376.0 + k * i as f32), y(64.0), n));
    }
    w.push(switch(EQ_PHASE, x(352.0), y(116.0), 180.0, "Phase"));
    w.push(group(x(0.0), y(158.0), 610.0, 150.0, "Dynamics"));
    for (i, (p, n)) in [
        (MUD_FREQ, "Mud Hz"),
        (RES_FREQ, "Harsh Hz"),
        (DEESS, "De-ess"),
        (DEESS_FREQ, "De-ess Hz"),
        (MB_AMOUNT, "Multiband"),
        (MB_XLOW, "X low"),
        (MB_XHIGH, "X high"),
        (GLUE_ATTACK, "Attack"),
        (GLUE_MIX, "Glue mix"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(knob(p, x(40.0 + 66.0 * i as f32), y(158.0 + 64.0), n));
    }
    w.push(switch(
        GLUE_RATIO,
        x(14.0),
        y(158.0 + 116.0),
        200.0,
        "Glue ratio",
    ));
    w.push(switch(
        GLUE_RELEASE,
        x(230.0),
        y(158.0 + 116.0),
        236.0,
        "Glue release s",
    ));
    w.push(switch(
        DEESS_MODE,
        x(476.0),
        y(158.0 + 116.0),
        126.0,
        "De-ess on",
    ));
    w.push(group(x(618.0), y(158.0), 330.0, 150.0, "Stereo and output"));
    w.push(knob(MONO_BELOW, x(660.0), y(158.0 + 64.0), "Mono below"));
    w.push(Widget::Toggle {
        param: DC_BLOCK,
        rect: R::new(x(712.0), y(158.0 + 54.0), 90.0, 20.0),
        label: "DC block",
    });
    w.push(switch(DITHER, x(632.0), y(158.0 + 116.0), 230.0, "Dither"));
    w.push(group(x(0.0), y(316.0), 948.0, 128.0, "Colour"));
    w.push(switch(
        WARMTH_KIND,
        x(14.0),
        y(316.0 + 42.0),
        260.0,
        "Warmth type",
    ));
    w.push(switch(
        TAPE_SPEED,
        x(290.0),
        y(316.0 + 42.0),
        300.0,
        "Tape speed",
    ));
    w.push(switch(
        TAPE_FORMULA,
        x(14.0),
        y(316.0 + 92.0),
        480.0,
        "Tape formulation",
    ));
    w.push(knob(TAPE_WOW, x(660.0), y(316.0 + 70.0), "Wow"));
    w.push(knob(TAPE_HISS, x(730.0), y(316.0 + 70.0), "Hiss"));
    w.extend(detail::advanced_switches(ox, oy));
    w
}

pub fn editor_spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    let mut add = |items: Vec<Widget>, page: u8, w: &mut Vec<Widget>| {
        for it in items {
            w.push(it);
            pages.push(page);
        }
    };
    // Master.
    add(
        vec![Widget::Display {
            rect: METERS_RECT,
            id: ui::ID_METERS,
        }],
        0,
        &mut w,
    );
    add(macro_widgets(16.0, 342.0, 948.0), 0, &mut w);
    add(
        vec![
            group(16.0, 486.0, 948.0, 66.0, "Listen"),
            switch(PREVIEW, 28.0, 520.0, 500.0, "Preview"),
            switch(COMPARE, 548.0, 520.0, 250.0, "Compare (level matched)"),
            switch(LEVEL_MODE, 818.0, 520.0, 134.0, "Level"),
        ],
        0,
        &mut w,
    );
    // Advanced.
    add(advanced_widgets(16.0, 96.0), 1, &mut w);
    // The detail pages (0.15).
    add(detail::bands_widgets(16.0, 96.0), PAGE_BANDS, &mut w);
    add(detail::output_widgets(16.0, 96.0), PAGE_OUTPUT, &mut w);
    add(
        vec![Widget::Display {
            rect: R::new(16.0, 96.0, 948.0, 444.0),
            id: detail::ID_ANALYSIS,
        }],
        PAGE_ANALYSIS,
        &mut w,
    );
    // Checks.
    add(
        vec![
            Widget::Display {
                rect: CHECKS_RECT,
                id: ui::ID_CHECKS,
            },
            group(16.0, 486.0, 948.0, 66.0, "Deliverable"),
            switch(PREVIEW, 28.0, 520.0, 372.0, "Preview"),
            switch(
                PLATFORM,
                412.0,
                520.0,
                540.0,
                "Platform (streaming preview)",
            ),
        ],
        PAGE_CHECKS,
        &mut w,
    );
    let _ = ALL_PAGES;
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "MASTERING LAB",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: ui::scope::PAGE,
        widget_page: pages,
        ..Default::default()
    }
}

pub struct NiruMasterLab {
    engine: Engine,
    shared: Arc<Shared>,
    playing: bool,
}

impl Plugin for NiruMasterLab {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }

    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }

    fn factory_presets() -> &'static [&'static str] {
        nirumasterlab_core::presets::FACTORY
    }

    fn editor() -> EditorSpec {
        editor_spec()
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let mut engine = Engine::new(sample_rate);
        engine.restore(&shared);
        ui::init_scope(&shared);
        let values = shared.snapshot();
        let s = nirumasterlab_core::chain::Settings::new(
            &values,
            nirumasterlab_core::chain::Profile::Master,
            &TrackTone::default(),
            engine.auto_in,
            engine.drive_now(values[LOUDNESS]),
        );
        engine.chain.prepare(&s);
        NiruMasterLab {
            engine,
            shared,
            playing: false,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let playing = ctx.transport.playing;
        if playing && !self.playing {
            self.engine.reset_meters();
        }
        self.playing = playing;
        self.engine.process(
            values,
            &TrackTone::default(),
            l,
            r,
            ctx.shared,
            playing,
            !ctx.transport.offline,
        );
    }

    fn data_len() -> usize {
        engine::DATA_LEN
    }

    fn presets_load_data() -> bool {
        // The learned level belongs to the project, not to a preset.
        false
    }

    fn scope_len() -> usize {
        ui::scope::LEN
    }

    fn lv2() -> bool {
        // The learned level lives in data words, which LV2 here does not carry.
        false
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        match id {
            ui::ID_METERS => ui::meters_draw(c, rect, shared, pal, true),
            ui::ID_CHECKS => ui::checks_draw(c, rect, shared, pal),
            _ if detail::owns(id) => detail::draw(id, c, rect, shared, pal),
            _ => {}
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        match id {
            ui::ID_METERS => ui::meters_background(c, rect, pal),
            ui::ID_CHECKS => ui::checks_background(c, rect, pal),
            _ if detail::owns(id) => detail::background(id, c, rect, pal),
            _ => {}
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        match id {
            ui::ID_METERS => ui::meters_look(shared),
            ui::ID_CHECKS => ui::checks_look(shared),
            _ if detail::owns(id) => detail::look(id, shared),
            _ => 0,
        }
    }

    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        if detail::owns(id) {
            return detail::mouse(id, ev, x, y, rect, shared);
        }
        id == ui::ID_METERS && ui::meters_mouse(ev, x, y, rect, shared, true)
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        if detail::owns(id) {
            detail::help(id, x, y, rect)
        } else if id == ui::ID_METERS {
            ui::meters_help(x, y, rect, true)
        } else {
            None
        }
    }

    fn latency(&self) -> u32 {
        self.engine.latency() as u32
    }

    fn tail_samples(&self) -> u32 {
        // The delay plus the slowest release and the tape line.
        self.engine.latency() as u32 + (self.shared.sample_rate.get() * 1.5) as u32
    }

    fn reduction_db(&self) -> f32 {
        0.0
    }
}

niruaudio::export_plugin!(NiruMasterLab);

#[cfg(test)]
mod detail_tests;
#[cfg(test)]
mod tests;
