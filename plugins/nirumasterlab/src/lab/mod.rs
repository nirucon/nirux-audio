//! NIRUMASTERLAB, the standalone app: album work, playback through
//! PipeWire (JACK or ALSA), the master with the plugin's macros, the
//! deliverables, the DDP reader and the reports, in the kit's window.
//!
//! The window is the kit's editor in a top-level window. `LabUi` gives
//! it the app's pages; it is a `Plugin` only to describe the editor (it
//! never processes audio: the player does).
pub mod ai_view;
pub mod app;
pub mod assist;
pub mod batch;
pub mod between;
pub mod burn_view;
#[cfg(test)]
mod codec_tests;
pub mod codec_view;
pub mod collect;
pub mod easy_ops;
#[cfg(test)]
mod easy_tests;
pub mod fields;
pub mod flow_ops;
#[cfg(test)]
mod flow_tests;
pub mod help;
pub mod inserts_view;
pub mod keymap;
pub mod listen;
pub mod listen_package;
#[cfg(test)]
mod listen_tests;
pub mod listen_view;
pub mod loudness_view;
pub mod monitor;
pub mod monitor_view;
pub mod player;
pub mod playhead;
pub mod prefs;
pub mod refs;
#[cfg(test)]
mod songs_tests;
pub mod sound;
pub mod sound_undo;
pub mod spots_view;
pub mod start;
pub mod summary;
pub mod tabs;
pub mod timeline_view;
pub mod tonal_view;
pub mod views;
pub mod widgets;

use crate::ui;
use app::{App, Job};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::Project;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The natural size (logical pixels) and the smallest the layout takes.
pub const WIDTH: f32 = 1200.0;
pub const HEIGHT: f32 = 780.0;
pub const MIN_WIDTH: f32 = 1080.0;
/// 0.14 added the summary bar (26 px): every page keeps its 0.13 height
/// at the smallest size.
pub const MIN_HEIGHT: f32 = 726.0;
/// The pages in their 0.13 order (indexes are kept: shortcuts, pictures),
/// then the quick start and the Ready page. The app draws its own tabs
/// (`tabs`): the everyday pages, the rest under More or in Pro mode.
pub const PAGES: &[&str] = &[
    "Album", "Timeline", "Master", "Advanced", "Tonal", "Inserts", "Deliver", "Disc", "Report",
    "Help", "Start", "Ready", "Bands", "Output", "AI",
];
pub const PAGE_ALBUM: usize = 0;
pub const PAGE_TIMELINE: usize = 1;
pub const PAGE_MASTER: usize = 2;
pub const PAGE_ADVANCED: usize = 3;
pub const PAGE_TONAL: usize = 4;
pub const PAGE_INSERTS: usize = 5;
pub const PAGE_DELIVER: usize = 6;
pub const PAGE_DISC: usize = 7;
pub const PAGE_REPORT: usize = 8;
pub const PAGE_HELP: usize = 9;
pub const PAGE_START: usize = 10;
pub const PAGE_READY: usize = 11;
/// Advanced's sub-pages (0.15, the detail layer: `crate::detail`).
pub const PAGE_BANDS: usize = 12;
pub const PAGE_OUTPUT: usize = 13;
/// 0.60: AI ASSIST (optional AI help: briefs, feedback, explanations,
/// replies), in the MORE menu and on Ctrl+Alt+A.
pub const PAGE_AI: usize = 14;

pub struct LabUi;

/// Where things go for a logical window size.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub tabs: R,
    pub transport: R,
    pub summary: R,
    pub page: R,
    pub monitor: R,
}

pub fn frame(w: f32, h: f32) -> Frame {
    let w = w.max(MIN_WIDTH);
    let h = h.max(MIN_HEIGHT);
    let tabs_w = ((w - 32.0) * 0.56).round();
    Frame {
        w,
        h,
        tabs: R::new(16.0, 58.0, tabs_w, 28.0),
        transport: R::new(16.0 + tabs_w + 16.0, 58.0, w - 48.0 - tabs_w, 28.0),
        summary: R::new(16.0, 92.0, w - 32.0, 24.0),
        page: R::new(16.0, 122.0, w - 32.0, h - 122.0 - 46.0),
        monitor: R::new(16.0, h - 40.0, w - 32.0, 30.0),
    }
}

/// The page rect a display sits in (for code that needs it outside a draw).
pub fn page_rect() -> R {
    let s = SIZE.lock().map(|g| *g).unwrap_or((WIDTH, HEIGHT));
    frame(s.0, s.1).page
}

static SIZE: std::sync::Mutex<(f32, f32)> = std::sync::Mutex::new((WIDTH, HEIGHT));

/// The widgets for a logical size (the same count at every size).
pub fn widgets_for(w: f32, h: f32) -> (Vec<Widget>, Vec<u8>, R) {
    let f = frame(w, h);
    let mut wd: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    let mut add = |items: Vec<Widget>, page: u8, wd: &mut Vec<Widget>| {
        for it in items {
            wd.push(it);
            pages.push(page);
        }
    };
    let disp = |id: u32, rect: R| Widget::Display { rect, id };
    let p = f.page;
    add(vec![disp(views::ID_ALBUM, p)], PAGE_ALBUM as u8, &mut wd);
    add(
        vec![disp(timeline_view::ID_TIMELINE, p)],
        PAGE_TIMELINE as u8,
        &mut wd,
    );
    // Master: the meters, the sound panel (presets, snapshots,
    // templates), the macros, Listen and the track chain.
    let track_h = 124.0;
    let listen_h = 50.0;
    let macros_h = 136.0;
    // 0.15: the Variants strip under the meters.
    let strip_h = 30.0;
    let meters_h = (p.h - track_h - listen_h - macros_h - strip_h - 36.0).max(200.0);
    let meters_w = ((p.w - 10.0) * 0.64).round();
    let my = p.y + meters_h + strip_h + 16.0;
    let ly = my + macros_h + 10.0;
    add(
        vec![
            disp(ui::ID_METERS, R::new(p.x, p.y, meters_w, meters_h)),
            disp(
                sound::ID_SOUND,
                R::new(p.x + meters_w + 10.0, p.y, p.w - meters_w - 10.0, meters_h),
            ),
            disp(
                listen_view::ID_VARIANTS,
                R::new(p.x, p.y + meters_h + 6.0, p.w, strip_h),
            ),
        ],
        PAGE_MASTER as u8,
        &mut wd,
    );
    add(
        crate::macro_widgets(p.x, my, p.w),
        PAGE_MASTER as u8,
        &mut wd,
    );
    let sw = (p.w - 48.0) / 3.3;
    add(
        vec![
            Widget::Group {
                rect: R::new(p.x, ly, p.w, listen_h),
                label: "",
            },
            Widget::Switch {
                param: PREVIEW,
                rect: R::new(p.x + 12.0, ly + 20.0, sw * 1.4, 24.0),
                label: "Preview (hear a deliverable)",
            },
            Widget::Switch {
                param: COMPARE,
                rect: R::new(p.x + 24.0 + sw * 1.4, ly + 20.0, sw * 0.7, 24.0),
                label: "Before / after (equal loudness, B)",
            },
            disp(
                codec_view::ID_STREAM,
                R::new(p.x + 36.0 + sw * 2.1, ly + 4.0, p.w - 48.0 - sw * 2.1, 42.0),
            ),
            disp(
                views::ID_TRACK,
                R::new(
                    p.x,
                    ly + listen_h + 10.0,
                    p.w,
                    p.bottom() - ly - listen_h - 10.0,
                ),
            ),
        ],
        PAGE_MASTER as u8,
        &mut wd,
    );
    // Advanced: the plugin's page and the live checks, and its sub-pages
    // Bands and Output (0.15), each under the row that picks them.
    let sub = 30.0;
    for pg in [3, PAGE_BANDS, PAGE_OUTPUT] {
        add(
            vec![disp(
                crate::detail::ID_SUBTABS,
                R::new(p.x, p.y, 948.0, 22.0),
            )],
            pg as u8,
            &mut wd,
        );
    }
    add(crate::advanced_widgets(p.x, p.y + sub), 3, &mut wd);
    add(
        vec![disp(
            ui::ID_CHECKS,
            R::new(
                p.x,
                p.y + sub + 456.0,
                p.w,
                (p.bottom() - p.y - sub - 456.0).max(110.0),
            ),
        )],
        3,
        &mut wd,
    );
    add(
        crate::detail::bands_widgets(p.x, p.y + sub),
        PAGE_BANDS as u8,
        &mut wd,
    );
    // The live analysis in the room right of Advanced and its sub-pages.
    for pg in [3, PAGE_BANDS, PAGE_OUTPUT] {
        let x = p.x + 958.0;
        add(
            vec![disp(
                crate::detail::ID_ANALYSIS_SIDE,
                R::new(x, p.y, (p.right() - x).max(1.0), 474.0),
            )],
            pg as u8,
            &mut wd,
        );
    }
    add(
        crate::detail::output_widgets(p.x, p.y + sub),
        PAGE_OUTPUT as u8,
        &mut wd,
    );
    add(
        vec![disp(tonal_view::ID_TONAL, p)],
        PAGE_TONAL as u8,
        &mut wd,
    );
    add(
        vec![disp(views::ID_INSERTS, p)],
        PAGE_INSERTS as u8,
        &mut wd,
    );
    add(
        vec![disp(views::ID_DELIVER, p)],
        PAGE_DELIVER as u8,
        &mut wd,
    );
    add(vec![disp(views::ID_DDP, p)], PAGE_DISC as u8, &mut wd);
    add(vec![disp(views::ID_REPORT, p)], PAGE_REPORT as u8, &mut wd);
    add(vec![disp(help::ID_HELP, p)], PAGE_HELP as u8, &mut wd);
    add(vec![disp(start::ID_START, p)], PAGE_START as u8, &mut wd);
    add(vec![disp(summary::ID_READY, p)], PAGE_READY as u8, &mut wd);
    add(vec![disp(ai_view::ID_AI, p)], PAGE_AI as u8, &mut wd);
    add(
        vec![
            disp(views::ID_TRANSPORT, f.transport),
            disp(monitor_view::ID_MONITOR, f.monitor),
            disp(tabs::ID_TABS, f.tabs),
            disp(summary::ID_SUMMARY, f.summary),
        ],
        niruaudio::gui::editor::ALL_PAGES,
        &mut wd,
    );
    // The kit's own tab row is not drawn: `tabs` draws the app's.
    (wd, pages, R::new(0.0, 0.0, 0.0, 0.0))
}

/// The kit calls this when the window gets a new logical size.
fn layout(spec: &mut EditorSpec, w: f32, h: f32) {
    let (wd, pages, tabs) = widgets_for(w, h);
    if wd.len() == spec.widgets.len() {
        spec.widgets = wd;
        spec.widget_page = pages;
        spec.page_tabs = tabs;
    }
    if let Ok(mut s) = SIZE.lock() {
        *s = (w, h);
    }
    if let Some(a) = app::app() {
        a.changed();
    }
}

pub fn spec() -> EditorSpec {
    let (widgets, widget_page, page_tabs) = widgets_for(WIDTH, HEIGHT);
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        min_width: MIN_WIDTH,
        min_height: MIN_HEIGHT,
        layout: Some(layout),
        tagline: "MASTERING LAB",
        widgets,
        pages: PAGES,
        page_tabs,
        page_slot: ui::scope::PAGE,
        widget_page,
        key_up: Some(listen::key_up),
        ..Default::default()
    }
}

pub fn ui_slot(shared: &Shared, i: usize) -> f32 {
    ui::slot(shared, i)
}

/// The page on screen.
pub fn page(shared: &Shared) -> usize {
    ui::slot(shared, ui::scope::PAGE).max(0.0) as usize
}

pub fn set_page(shared: &Shared, k: usize) {
    if let Some(s) = shared.scope.get(ui::scope::PAGE) {
        s.set(k as f32);
    }
}

/// The page shown before the help, for F1 to go back.
static BEFORE_HELP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The page Ctrl+Alt+A came from (it goes back there).
static BEFORE_AI: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(PAGE_MASTER);

impl Plugin for LabUi {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = crate::INFO;
        &I
    }
    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }
    fn factory_presets() -> &'static [&'static str] {
        nirumasterlab_core::presets::FACTORY
    }
    fn editor() -> EditorSpec {
        spec()
    }
    fn new(_sample_rate: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        LabUi
    }
    fn reset(&mut self) {}
    fn process(&mut self, _values: &[f32], _ctx: &Context, _l: &mut [f32], _r: &mut [f32]) {}
    fn strings() -> &'static [&'static str] {
        &["file", "text"]
    }
    fn preview() -> bool {
        false
    }
    fn scope_len() -> usize {
        ui::scope::LEN
    }
    fn data_len() -> usize {
        crate::engine::DATA_LEN
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        match id {
            ui::ID_METERS => ui::meters_draw(c, rect, shared, pal, false),
            ui::ID_CHECKS => ui::checks_draw(c, rect, shared, pal),
            timeline_view::ID_TIMELINE => timeline_view::draw(c, rect, shared, pal),
            sound::ID_SOUND => assist::draw_panel(c, rect, shared, pal),
            tabs::ID_TABS => tabs::draw(c, rect, shared, pal),
            summary::ID_SUMMARY if tabs::menu_open() => tabs::draw_menu(c, rect, shared, pal),
            summary::ID_SUMMARY => summary::draw_bar(c, rect, shared, pal),
            summary::ID_READY => summary::draw_ready(c, rect, shared, pal),
            start::ID_START => start::draw(c, rect, shared, pal),
            ai_view::ID_AI => ai_view::draw(c, rect, shared, pal),
            listen_view::ID_VARIANTS => listen_view::draw_strip(c, rect, shared, pal),
            tonal_view::ID_TONAL => tonal_view::draw(c, rect, shared, pal),
            codec_view::ID_STREAM => codec_view::draw_stream(c, rect, shared, pal),
            monitor_view::ID_MONITOR => monitor_view::draw(c, rect, shared, pal),
            help::ID_HELP => help::draw(c, rect, pal),
            _ if crate::detail::owns(id) => crate::detail::draw(id, c, rect, shared, pal),
            _ => views::draw(id, c, rect, shared, pal),
        }
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        match id {
            ui::ID_METERS => ui::meters_background(c, rect, pal),
            ui::ID_CHECKS => ui::checks_background(c, rect, pal),
            // The tabs sit on the faceplate, like the kit's.
            tabs::ID_TABS | codec_view::ID_STREAM => {}
            _ if crate::detail::owns(id) => crate::detail::background(id, c, rect, pal),
            _ => views::background(id, c, rect, pal),
        }
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        let base = match id {
            ui::ID_METERS => ui::meters_look(shared),
            ui::ID_CHECKS => ui::checks_look(shared),
            timeline_view::ID_TIMELINE => timeline_view::look(shared),
            monitor_view::ID_MONITOR => monitor_view::look(shared),
            tabs::ID_TABS => tabs::look(shared),
            summary::ID_SUMMARY => summary::look(id, shared) ^ tabs::look(shared).rotate_left(7),
            summary::ID_READY | start::ID_START => summary::look(id, shared),
            help::ID_HELP => help::look(),
            ai_view::ID_AI => ai_view::look(shared),
            codec_view::ID_STREAM => codec_view::look_stream(shared),
            listen_view::ID_VARIANTS => listen_view::look(shared),
            views::ID_DDP => views::look(id, shared) ^ burn_view::look(),
            _ if crate::detail::owns(id) => crate::detail::look(id, shared),
            _ => views::look(id, shared),
        };
        base ^ fields::look().rotate_left(id)
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        let (ax, ay) = (x + rect.x, y + rect.y);
        if let Ok(mut h) = HOVER.lock() {
            *h = Some((id, ax, ay));
        }
        // A press outside the field being edited commits it.
        if let MouseEvent::Down { .. } = ev {
            if let Some(f) = fields::editing() {
                let inside =
                    widgets::find(id, ax, ay).is_some_and(|h| h.1 == widgets::Act::Field(f));
                if !inside {
                    fields::commit(shared);
                }
            }
        }
        // The MORE menu takes the click on it; one elsewhere closes it.
        if let MouseEvent::Down { .. } = ev {
            if tabs::menu_open() {
                if id == summary::ID_SUMMARY {
                    return tabs::menu_mouse(ev, ax, ay, shared);
                }
                if id != tabs::ID_TABS {
                    tabs::close_menu();
                }
            }
        }
        // Text fields first, on every page.
        if let Some((r, widgets::Act::Field(f), _)) = widgets::find(id, ax, ay) {
            match ev {
                MouseEvent::Down {
                    button: 1,
                    shift,
                    double,
                } => {
                    let _ = r;
                    fields::press(f, ax, shift, double, shared);
                    return true;
                }
                MouseEvent::Down { button: 2, .. } => {
                    fields::press(f, ax, false, false, shared);
                    shared.request_paste(true);
                    return true;
                }
                _ => {}
            }
        }
        if fields::editing().is_some() {
            match ev {
                MouseEvent::Drag => {
                    fields::drag(ax);
                    return true;
                }
                MouseEvent::Up => {
                    fields::release(shared);
                }
                _ => {}
            }
        }
        match id {
            ui::ID_METERS => ui::meters_mouse(ev, x, y, rect, shared, false),
            ui::ID_CHECKS => false,
            timeline_view::ID_TIMELINE => timeline_view::mouse(ev, ax, ay, rect, shared),
            sound::ID_SOUND => assist::mouse_panel(ev, ax, ay, rect, shared),
            tabs::ID_TABS => tabs::mouse(ev, ax, ay, rect, shared),
            summary::ID_SUMMARY | summary::ID_READY => summary::mouse(id, ev, ax, ay, rect, shared),
            start::ID_START => start::mouse(ev, ax, ay, rect, shared),
            ai_view::ID_AI => ai_view::mouse(ev, ax, ay, rect, shared),
            listen_view::ID_VARIANTS => listen_view::strip_mouse(ev, ax, ay, rect, shared),
            tonal_view::ID_TONAL => tonal_view::mouse(ev, ax, ay, rect, shared),
            codec_view::ID_STREAM => codec_view::mouse_stream(ev, ax, ay, shared),
            monitor_view::ID_MONITOR => monitor_view::mouse(ev, ax, ay, rect, shared),
            help::ID_HELP => help::mouse(ev, ax, ay, rect, shared),
            _ if crate::detail::owns(id) => crate::detail::mouse(id, ev, x, y, rect, shared),
            views::ID_INSERTS => inserts_view::mouse(ev, ax, ay, rect, shared),
            views::ID_DDP if burn_view::mouse(ev, ax, ay, rect, shared) => true,
            _ => views::mouse(id, ev, x, y, rect, shared),
        }
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        match id {
            ui::ID_METERS => ui::meters_help(x, y, rect, false),
            ui::ID_CHECKS => None,
            _ => widgets::find(id, x + rect.x, y + rect.y)
                .map(|(_, _, h)| h.to_string())
                .filter(|h| !h.is_empty()),
        }
    }
    fn draw_display_overlay(
        id: u32,
        c: &mut Canvas,
        rect: R,
        shared: &Shared,
        pal: &Palette,
    ) -> Vec<R> {
        match id {
            timeline_view::ID_TIMELINE => timeline_view::draw_overlay(c, rect, shared, pal),
            _ => Vec::new(),
        }
    }
    fn display_overlay_look(id: u32, shared: &Shared) -> u64 {
        match id {
            timeline_view::ID_TIMELINE => timeline_view::overlay_look(shared),
            _ => 0,
        }
    }
    fn frame_rate(shared: &Shared) -> u32 {
        // The timeline's playhead glides while it plays: as many frames
        // as it needs to move a quarter pixel each (the window caps this
        // at the refresh rate).
        let playing = app::app().is_some_and(|a| a.ctl.playing.load(Ordering::Relaxed));
        if playing && page(shared) == PAGE_TIMELINE {
            timeline_view::wanted_fps()
        } else {
            0
        }
    }
    fn display_key(ev: &KeyEvent, shared: &Shared) -> bool {
        if fields::key(ev, shared) {
            return true;
        }
        if page(shared) == PAGE_AI && ai_view::key(ev, shared) {
            return true;
        }
        shortcut(ev, shared)
    }
    fn lcd_note(shared: &Shared) -> String {
        let _ = shared;
        if let Some(n) = app::app().and_then(|a| a.listen_note()) {
            return n;
        }
        app::app()
            .map(|a| {
                let st = a.state();
                let name = st
                    .project
                    .path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy().to_uppercase())
                    .unwrap_or_else(|| "NEW PROJECT".into());
                format!("{name}{}", if st.dirty { " *" } else { "" })
            })
            .unwrap_or_default()
    }
}

/// The display and point the mouse was last over (for F1 on a control).
static HOVER: std::sync::Mutex<Option<(u32, f32, f32)>> = std::sync::Mutex::new(None);

/// The glossary entry of the control under the mouse: a knob or switch
/// (the kit tells which), else the help line of the app's own control.
fn hovered_entry(shared: &Shared) -> Option<usize> {
    let p = shared.hover_param.load(Ordering::Relaxed);
    if p != usize::MAX {
        return help::entry_for_param(p);
    }
    let (id, x, y) = HOVER.lock().ok().and_then(|h| *h)?;
    let (_, _, text) = widgets::find(id, x, y)?;
    help::entry_for_text(text)
}

/// The keyboard shortcuts (the Help page lists them).
pub fn shortcut(ev: &KeyEvent, shared: &Shared) -> bool {
    let Some(a) = app::app() else { return false };
    let pg = page(shared);
    let ch = ev.ch().map(|c| c.to_ascii_lowercase());
    // F1 (0xffbe) or '?' toggles the help page; over a control whose word
    // the glossary explains, it opens that entry.
    if ev.sym == 0xffbe || (ch == Some('?') && !ev.ctrl) {
        if pg != PAGE_HELP {
            if let Some(e) = hovered_entry(shared) {
                BEFORE_HELP.store(pg, Ordering::Relaxed);
                help::show(shared, help::GLOSSARY, Some(e));
                return true;
            }
        }
        if pg == PAGE_HELP {
            set_page(shared, BEFORE_HELP.load(Ordering::Relaxed));
        } else {
            BEFORE_HELP.store(pg, Ordering::Relaxed);
            set_page(shared, PAGE_HELP);
        }
        return true;
    }
    // Alt+1 to Alt+4: the variants.
    if ev.alt && !ev.ctrl {
        if let Some(d @ '1'..='4') = ev.ch().or_else(|| digit_of(ev.sym)) {
            a.recall_variant(d as usize - '1' as usize);
            return true;
        }
    }
    // Ctrl+Alt+A: AI ASSIST (its page shows SETTINGS while it is off).
    if ev.ctrl && ev.alt && ch == Some('a') {
        tabs::close_menu();
        if pg == PAGE_AI {
            set_page(shared, BEFORE_AI.load(Ordering::Relaxed));
        } else {
            BEFORE_AI.store(pg, Ordering::Relaxed);
            set_page(shared, PAGE_AI);
        }
        a.changed();
        return true;
    }
    if ev.ctrl {
        match ch {
            Some('z') if ev.shift => a.redo(),
            Some('z') => a.undo(),
            Some('y') => a.redo(),
            Some('s') => a.save(),
            Some('o') => views::command(a, views::Cmd::Open, shared),
            Some('n') => views::command(a, views::Cmd::New, shared),
            Some('r') => views::command(a, views::Cmd::Render, shared),
            Some('c') if pg == PAGE_ALBUM || pg == PAGE_TIMELINE => a.copy_settings(),
            Some('v') if pg == PAGE_ALBUM || pg == PAGE_TIMELINE => {
                let sel = a.state().selected;
                a.paste_settings(Some(sel));
            }
            Some(d @ '1'..='9') => {
                // The n-th page on screen (the tabs, then the MORE menu).
                if let Some(k) = tabs::page_for_ctrl(d as usize - '0' as usize) {
                    tabs::close_menu();
                    set_page(shared, k);
                }
            }
            _ => return false,
        }
        a.changed();
        return true;
    }
    if ev.key == Some(Key::Escape) && tabs::close_menu() {
        return true;
    }
    if ev.key == Some(Key::Escape) && pg == PAGE_HELP {
        set_page(shared, BEFORE_HELP.load(Ordering::Relaxed));
        return true;
    }
    // Listening through a codec: C, Shift+C, X, Shift+X on the Deliver
    // page, where its panel is (`keymap`); elsewhere C compares the
    // starred candidates.
    if pg == PAGE_DELIVER && codec_view::key(ev) {
        return true;
    }
    match ch {
        Some(' ') => {
            views::command(a, views::Cmd::Play, shared);
            return true;
        }
        // References: Shift+R the next, Alt+R the one before.
        Some('r') if ev.shift => {
            refs::step(a, 1);
            return true;
        }
        Some('r') if ev.alt => {
            refs::step(a, -1);
            return true;
        }
        Some('r') if !ev.alt => {
            views::command(a, views::Cmd::Ref, shared);
            return true;
        }
        Some('b') if ev.shift => {
            shared.edit(COMPARE, 0.0, niruaudio::shared::Gesture::Single);
            a.status("Before/after off: the master at its own level");
            return true;
        }
        Some('b') => {
            views::command(a, views::Cmd::Ab, shared);
            return true;
        }
        _ => {}
    }
    // Listening (0.15).
    if !ev.alt {
        let start = pg == PAGE_START;
        match ch {
            Some('[') => a.step_style(-1),
            Some(']') => a.step_style(1),
            Some(d @ '1'..='3') => {
                let t = nirumasterlab_core::easy::Target::ALL[d as usize - '1' as usize];
                a.audition_target(t, start);
            }
            Some('l') if ev.shift || pg != PAGE_TIMELINE => a.toggle_loop(),
            Some('p') => a.toggle_cycle(),
            Some('f') => a.star_current(),
            Some('c') => a.compare_starred(),
            Some('d') => a.hold(crate::engine::LISTEN_DELTA, true),
            Some('o') => a.hold(crate::engine::LISTEN_ORIGINAL, true),
            _ => return shortcut_page(ev, shared, pg),
        }
        a.changed();
        return true;
    }
    shortcut_page(ev, shared, pg)
}

/// The digit of a keypad or number-row keysym (Alt can hide the text).
fn digit_of(sym: u32) -> Option<char> {
    match sym {
        0x31..=0x39 => char::from_u32(sym),
        0xffb1..=0xffb9 => char::from_u32(sym - 0xffb0 + 0x30),
        _ => None,
    }
}

/// The page's own keys.
fn shortcut_page(ev: &KeyEvent, shared: &Shared, pg: usize) -> bool {
    let Some(a) = app::app() else { return false };
    if ev.key == Some(Key::Home) && pg != PAGE_TIMELINE {
        a.seek_time(0.0);
        return true;
    }
    if pg == PAGE_TIMELINE {
        return timeline_view::key(ev, shared);
    }
    if pg == PAGE_ALBUM {
        return views::album_key(ev, shared);
    }
    if pg == PAGE_START {
        return start::key(ev, shared);
    }
    false
}

/// The app's shared state, as for a plugin instance.
pub fn new_shared() -> Arc<Shared> {
    let s = niruaudio::plugin::new_shared::<LabUi>();
    ui::init_scope(&s);
    s
}

/// A 64x64 icon for the window (`_NET_WM_ICON`): a dark disc with an
/// amber ring and a meter needle.
pub fn icon() -> Vec<u32> {
    let n = 64usize;
    let mut v = vec![n as u32, n as u32];
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 - 31.5;
            let dy = y as f32 - 31.5;
            let d = (dx * dx + dy * dy).sqrt();
            let px = if d > 31.0 {
                0x0000_0000
            } else if d > 27.0 {
                0xffd8_9a3c
            } else if d > 25.0 {
                0xff1a_1714
            } else {
                // A needle from the bottom centre up and to the right.
                let t = (dx * 0.8 + dy * 0.6).abs();
                if t < 1.6 && dy < 10.0 && dx > -14.0 && dy > -22.0 {
                    0xffe8_e0d0
                } else {
                    0xff24_201b
                }
            };
            v.push(px);
        }
    }
    v
}

fn usage() {
    println!(
        "NIRUMASTERLAB {}: mastering lab for albums and deliverables

  nirumasterlab [PROJECT.nmlab | MIX FILES...]   open the app
  nirumasterlab --render PROJECT.nmlab [--fix-spots]
                                                 render every deliverable, no window
                                                 (--fix-spots: fix the problem spots
                                                 first, only where they are)
  nirumasterlab --batch DIR --style NAME --target Dynamic|Balanced|Loud --bundle NAME[,NAME] [--out DIR] [--album [TITLE]] [--fix-spots]
                                                 master every audio file in DIR on its
                                                 own, or with --album as one album, no
                                                 window (--batch --help: more)
  nirumasterlab --send LIST                      make or update a project from a send
                                                 list (REAPER: NIRUX - Send to MASTERLAB)
                                                 and open it
  nirumasterlab mcp [--project FILE]             an MCP server on stdin/stdout for Claude
                                                 Code or OpenCode: a whole job, no window
  nirumasterlab --demo DIR [TRACKS]              write a generated demo album project
  nirumasterlab --smoke-test DIR                 open the window, render a generated
                                                 album to every deliverable, quit
  nirumasterlab --version

Audio: NIRUMASTERLAB_AUDIO=auto|jack|alsa|null, NIRUMASTERLAB_ALSA_DEVICE=name.",
        env!("CARGO_PKG_VERSION")
    );
}

/// Generated mixes for the smoke test and the pictures (never recordings).
pub fn demo_project(dir: &Path, tracks: usize, secs: f32) -> Project {
    let _ = std::fs::create_dir_all(dir.join("Mixes"));
    let names = [
        "Procession",
        "Ash Field",
        "Iron Choir",
        "Last Light",
        "Grave Earth",
        "The Moor",
    ];
    let mut p = Project::default();
    p.album.title = "Demo Album".into();
    p.album.artist = "Generated".into();
    p.album.genre = "Doom".into();
    p.album.year = "2026".into();
    p.album.upc = "0123456789012".into();
    for i in 0..tracks {
        let (mut l, mut r) = nirumasterlab_core::presets::test_mix(48000.0, secs + 3.0 * i as f32);
        let g = [0.8f32, 1.0, 0.6, 0.9, 0.7, 1.0][i % 6];
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= g;
        }
        let f = dir.join(format!("Mixes/{:02} {}.wav", i + 1, names[i % names.len()]));
        let _ = nirumasterlab_core::wav::write_file(
            &f,
            48000,
            &[&l, &r],
            nirumasterlab_core::wav::SampleFormat::Int24,
            &Default::default(),
        );
        p.tracks.push(nirumasterlab_core::project::Track {
            file: f.to_string_lossy().to_string(),
            title: names[i % names.len()].into(),
            isrc: format!("SEABC26{:05}", i + 1),
            gap: if i == 0 { 0.0 } else { 2.0 },
            fade_out: 1.0,
            ..Default::default()
        });
    }
    p.deliver.vinyl = true;
    p.deliver.tape = true;
    if let Some(pr) = nirumasterlab_core::presets::factory()
        .into_iter()
        .find(|p| p.name == "Doom Weight")
    {
        p.master = pr.values;
        p.preset = pr.name;
    }
    p.path = Some(dir.join("Demo Album.nmlab"));
    p
}

/// Run the app (the binary's main).
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help") | Some("-h") => {
            usage();
            return;
        }
        Some("--demo") => {
            // A generated album to try things with (never recordings).
            let dir = PathBuf::from(
                args.get(1)
                    .cloned()
                    .unwrap_or_else(|| "nirumasterlab-demo".into()),
            );
            let n = args
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(5usize)
                .clamp(1, 99);
            let mut p = demo_project(&dir, n, 30.0);
            let file = dir.join("Demo Album.nmlab");
            match p.save(&file) {
                Ok(()) => println!("{}", file.display()),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("--batch") => std::process::exit(batch::cli(&args[1..])),
        // An MCP server for agent programs (Claude Code, OpenCode): a
        // whole job without the window.
        Some("mcp") => std::process::exit(nirumasterlab_core::mcp::run(&args[1..])),
        Some("--render") => {
            let Some(path) = args.get(1) else {
                usage();
                std::process::exit(2);
            };
            let fix = args.iter().skip(2).any(|a| a == "--fix-spots");
            std::process::exit(cli_render(Path::new(path), fix));
        }
        _ => {}
    }
    let smoke = if args.first().map(String::as_str) == Some("--smoke-test") {
        Some(PathBuf::from(
            args.get(1)
                .cloned()
                .unwrap_or_else(|| "nirumasterlab-smoke".into()),
        ))
    } else {
        None
    };
    // The project: a file, mixes, a send list, the autosave, or a new one.
    let mut project = Project::default();
    let mut mixes: Vec<PathBuf> = Vec::new();
    let mut startup_status = String::new();
    let mut sent = false;
    if let Some(dir) = &smoke {
        let mut p = demo_project(dir, 3, 6.0);
        p.deliver.aac = true;
        p.deliver.opus = true;
        p.deliver.album_file = true;
        p.deliver.adm_report = true;
        project = p;
    } else if args.first().map(String::as_str) == Some("--send") {
        match args.get(1).map(|f| easy_ops::send_list(Path::new(f))) {
            Some(Ok((p, what))) => {
                project = p;
                startup_status = what;
                sent = true;
            }
            Some(Err(e)) => {
                eprintln!("{e}");
                startup_status = format!("Send list: {e}");
            }
            None => {
                usage();
                std::process::exit(2);
            }
        }
    } else {
        for a in &args {
            let p = PathBuf::from(a);
            if p.extension().is_some_and(|e| e == "nmlab") {
                match Project::load(&p) {
                    Ok(pr) => project = pr,
                    Err(e) => eprintln!("{e}"),
                }
            } else if app::is_audio(&p) {
                mixes.push(std::fs::canonicalize(&p).unwrap_or(p));
            }
        }
        if args.is_empty() {
            if let Some(auto) = App::autosave_path().filter(|p| p.exists()) {
                if let Ok(mut p) = Project::load(&auto) {
                    p.path = None;
                    project = p;
                }
            }
        }
    }
    // A new project gets the masters folder and the bundle chosen last.
    let fresh = project.path.is_none() && project.tracks.is_empty() && smoke.is_none();
    if fresh {
        project.deliver.folder = nirumasterlab_core::easy::MASTERS_FOLDER.into();
        if let Some(b) = nirumasterlab_core::easy::Bundle::parse(&prefs::get().bundle) {
            b.apply(&mut project.deliver);
        }
    }
    let shared = new_shared();
    // Audio out.
    let ctl_holder: Arc<std::sync::Mutex<Option<Arc<player::Control>>>> =
        Arc::new(std::sync::Mutex::new(None));
    let opts = nirumasterlab_core::output::Options {
        backend: if smoke.is_some() {
            nirumasterlab_core::output::Backend::Null
        } else {
            nirumasterlab_core::output::Backend::Auto
        },
        rate: 48000,
        client_name: "NIRUMASTERLAB".into(),
        ..Default::default()
    };
    // The player needs the control block of the app; make the app first
    // with a provisional rate, then open the output and fix the rate.
    let (app, rx) = App::install(shared.clone(), Project::default(), 48000, String::new());
    let player = player::Player::new(48000.0, shared.clone(), app.ctl.clone());
    let _ = ctl_holder;
    let output = match nirumasterlab_core::output::Output::open(&opts, Box::new(player)) {
        Ok(o) => Some(o),
        Err(e) => {
            eprintln!("no audio output: {e}");
            None
        }
    };
    let (rate, device) = output
        .as_ref()
        .map(|o| {
            (
                o.rate(),
                format!("{} {} kHz", o.backend_name(), o.rate() as f32 / 1000.0),
            )
        })
        .unwrap_or((48000, "NO AUDIO OUTPUT".into()));
    let output = if rate != 48000 {
        // The engine runs at the output's rate: open again with a player at that rate.
        drop(output);
        let player = player::Player::new(rate as f32, shared.clone(), app.ctl.clone());
        nirumasterlab_core::output::Output::open(&opts, Box::new(player)).ok()
    } else {
        output
    };
    {
        let mut st = app.state();
        st.out_rate = rate;
        st.device = device;
    }
    let worker = {
        let a = app.clone();
        std::thread::Builder::new()
            .name("nirumasterlab-worker".into())
            .spawn(move || app::worker(a, rx))
            .ok()
    };
    app.set_project(project);
    // Unsaved work of a session that did not end cleanly.
    if smoke.is_none() {
        if let Some(r) = app::recovery_path().filter(|r| r.exists()) {
            app.state().recovery = Some(r);
        }
    }
    let quick = (fresh || sent) && !prefs::get().skip_quickstart;
    if !mixes.is_empty() {
        app.add_tracks(mixes);
    }
    if let Some(p) = app.state().project.path.clone().filter(|_| sent) {
        app.remember(&p);
    }
    if quick {
        set_page(&shared, PAGE_START);
    }
    if !startup_status.is_empty() {
        app.status(&startup_status);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let mut code = 0;
    let smoke_thread = smoke.as_ref().map(|dir| {
        let a = app.clone();
        let s = stop.clone();
        let dir = dir.clone();
        std::thread::spawn(move || smoke_test(&a, &dir, &s))
    });
    let title = "NIRUMASTERLAB";
    let ic = icon();
    let res = niruaudio::gui::window::run_app(
        crate::lab::spec_with_callbacks(),
        <LabUi as Plugin>::info(),
        &PARAMS,
        nirumasterlab_core::presets::FACTORY,
        shared.clone(),
        title,
        Some(&ic),
        &stop,
    );
    if let Err(e) = res {
        eprintln!("NIRUMASTERLAB needs a display: {e}");
        code = 1;
    }
    stop.store(true, Ordering::Release);
    if let Some(t) = smoke_thread {
        if !t.join().unwrap_or(false) {
            code = 1;
        }
    }
    // Keep the work: save a saved project, else the autosave.
    if smoke.is_none() {
        let path = app.state().project.path.clone();
        let dirty = app.state().dirty;
        match path {
            Some(p) if dirty => app.save_to(&p),
            None => {
                if let Some(auto) = App::autosave_path() {
                    let mut p = app.project_now();
                    if !p.tracks.is_empty() {
                        let _ = std::fs::create_dir_all(auto.parent().unwrap_or(Path::new(".")));
                        let _ = p.save(&auto);
                    }
                }
            }
            _ => {}
        }
    }
    // A clean exit: the recovery copy is not needed.
    if smoke.is_none() && app.state().recovery.is_none() {
        if let Some(r) = app::recovery_path() {
            let _ = std::fs::remove_file(&r);
            let _ = std::fs::remove_file(r.with_extension("from"));
        }
    }
    app.quit.store(true, Ordering::Release);
    app.progress.cancel.store(true, Ordering::Relaxed);
    // Plugin helpers stop with the app.
    app.ctl.set_ports(None);
    app.state().hosts.clear();
    drop(output);
    if let Some(w) = worker {
        let _ = w.join();
    }
    std::process::exit(code);
}

/// The editor spec with the display callbacks of `LabUi`.
pub fn spec_with_callbacks() -> EditorSpec {
    niruaudio::plugin::editor_spec::<LabUi>()
}

/// Run xdotool (the GUI part of the smoke test).
fn xdo(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("xdotool")
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn sleep_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// The GUI part of the smoke test, through the X server like a user:
/// resize the window as a tiling window manager does, type mixed case
/// and Swedish letters into a field, drag a clip on the timeline, split,
/// undo. Returns the failures.
fn gui_steps(a: &Arc<App>) -> Vec<String> {
    let mut fail = Vec::new();
    let Some(wid) = (0..50).find_map(|_| {
        let w = xdo(&["search", "--name", "^NIRUMASTERLAB$"]).filter(|s| !s.is_empty());
        if w.is_none() {
            sleep_ms(100);
        }
        w
    }) else {
        return vec!["no window found".into()];
    };
    let wid = wid.lines().next().unwrap_or("").to_string();
    // 1. A large tile, then the natural size (floating).
    let _ = xdo(&["windowsize", &wid, "1900", "1040"]);
    sleep_ms(800);
    let big = SIZE.lock().map(|g| *g).unwrap_or((0.0, 0.0));
    if big.0 <= WIDTH {
        fail.push(format!("the layout did not grow with the window: {big:?}"));
    }
    let _ = xdo(&["windowsize", &wid, "1200", "780"]);
    sleep_ms(800);
    let small = SIZE.lock().map(|g| *g).unwrap_or((0.0, 0.0));
    if (small.0 - WIDTH).abs() > 1.0 {
        fail.push(format!(
            "the layout did not return to the natural size: {small:?}"
        ));
    }
    let _ = xdo(&["windowactivate", "--sync", &wid]);
    let _ = xdo(&["windowfocus", "--sync", &wid]);
    fail.extend(quick_start_steps(a, &wid));
    let click = |x: f32, y: f32| {
        let _ = xdo(&[
            "mousemove",
            "--window",
            &wid,
            &format!("{}", x as i32),
            &format!("{}", y as i32),
        ]);
        sleep_ms(80);
        let _ = xdo(&["click", "1"]);
        sleep_ms(150);
    };
    // 2. Type into the album title.
    set_page(&a.shared, PAGE_ALBUM);
    sleep_ms(400);
    let p = page_rect();
    click(p.x + 830.0, p.y + 70.0);
    let _ = xdo(&["key", "ctrl+a"]);
    // xdotool types capitals with Shift but binds å, ä, ö to a spare key
    // without a capital, so the capitals here are ASCII.
    let typed = "Svart Kärr över ån";
    let _ = xdo(&["type", "--delay", "40", typed]);
    let _ = xdo(&["key", "Return"]);
    sleep_ms(500);
    let got = a.state().project.album.title.clone();
    if got != typed {
        fail.push(format!("typed {typed:?}, the title is {got:?}"));
    }
    // 3. The timeline: drag track 2 to the right, split, undo.
    set_page(&a.shared, PAGE_TIMELINE);
    sleep_ms(600);
    let gap0 = a
        .state()
        .project
        .tracks
        .get(1)
        .map(|t| t.gap)
        .unwrap_or(0.0);
    if let Some((x, y)) = timeline_view::clip_point(1) {
        let _ = xdo(&[
            "mousemove",
            "--window",
            &wid,
            &format!("{}", x as i32),
            &format!("{}", y as i32),
        ]);
        sleep_ms(100);
        let _ = xdo(&["mousedown", "1"]);
        for k in 1..=10 {
            sleep_ms(30);
            let _ = xdo(&[
                "mousemove",
                "--window",
                &wid,
                &format!("{}", x as i32 + 6 * k),
                &format!("{}", y as i32),
            ]);
        }
        let _ = xdo(&["mouseup", "1"]);
        sleep_ms(400);
        let gap1 = a
            .state()
            .project
            .tracks
            .get(1)
            .map(|t| t.gap)
            .unwrap_or(0.0);
        if gap1 <= gap0 + 0.05 {
            fail.push(format!(
                "dragging the clip did not move it: gap {gap0} -> {gap1}"
            ));
        }
        // Split at a playhead inside track 1.
        let start = a
            .state()
            .layout()
            .tracks
            .first()
            .map(|s| s.start)
            .unwrap_or(0.0);
        a.seek_time(start + 1.5);
        sleep_ms(200);
        let _ = xdo(&["key", "s"]);
        sleep_ms(400);
        let clips = a
            .state()
            .project
            .tracks
            .first()
            .map(|t| t.clips.len())
            .unwrap_or(0);
        if clips != 1 {
            fail.push(format!("S did not split track 1 ({clips} extra clips)"));
        }
        let _ = xdo(&["key", "ctrl+z"]);
        sleep_ms(400);
        let clips = a
            .state()
            .project
            .tracks
            .first()
            .map(|t| t.clips.len())
            .unwrap_or(9);
        if clips != 0 {
            fail.push("Ctrl+Z did not undo the split".into());
        }
    } else {
        fail.push("no clip on the timeline".into());
    }
    set_page(&a.shared, PAGE_ALBUM);
    fail
}

/// The five steps through the window (0.60): a new project, the demo's
/// mixes dropped on it from a drag source (XDND, as a file manager does),
/// NEXT, 12-inch vinyl ticked, NEXT twice (the keyboard's Alt+Right for
/// one), a style and a target clicked in SOUND, a complaint ticked and
/// undone; then a fix on the Ready page clicked and undone with Ctrl+Z.
/// The demo project comes back afterwards for the other steps.
fn quick_start_steps(a: &Arc<App>, wid: &str) -> Vec<String> {
    use nirumasterlab_core::easy::{Bundle, Target, STYLES};
    use widgets::{control_rect, controls, Act};
    let mut fail = Vec::new();
    let demo = a.state().project.clone();
    let Some(mixes) = demo
        .path
        .as_ref()
        .and_then(|p| p.parent())
        .map(|d| d.join("Mixes"))
    else {
        return vec!["no demo folder".into()];
    };
    let click_at = |r: R| {
        let _ = xdo(&[
            "mousemove",
            "--window",
            wid,
            &format!("{}", r.cx() as i32),
            &format!("{}", r.cy() as i32),
        ]);
        sleep_ms(80);
        let _ = xdo(&["click", "1"]);
        sleep_ms(250);
    };
    let find = |id: u32, act: Act| -> Option<R> {
        (0..40).find_map(|_| {
            let r = control_rect(id, act);
            if r.is_none() {
                sleep_ms(50);
            }
            r
        })
    };
    a.new_project();
    set_page(&a.shared, PAGE_START);
    a.changed();
    sleep_ms(500);
    // 1. Drop the mixes folder on the window (the drop zone).
    let win: u32 = wid.parse().unwrap_or(0);
    let p = page_rect();
    match niruaudio::gui::xdnd::send_files(
        win,
        std::slice::from_ref(&mixes),
        (p.x + 200.0) as i16,
        (p.y + 120.0) as i16,
        5000,
    ) {
        Ok(true) => {}
        other => fail.push(format!("the drop was not finished: {other:?}")),
    }
    let t0 = std::time::Instant::now();
    while a.state().project.tracks.len() < demo.tracks.len() && t0.elapsed().as_secs() < 10 {
        sleep_ms(100);
    }
    if a.state().project.tracks.len() != demo.tracks.len() {
        fail.push(format!(
            "dropped {} mixes, the album has {}",
            demo.tracks.len(),
            a.state().project.tracks.len()
        ));
        return fail;
    }
    // Wait for the mixes to be measured (the suggestion needs them).
    let t0 = std::time::Instant::now();
    while !a.measured() && t0.elapsed().as_secs() < 120 {
        sleep_ms(100);
    }
    a.changed();
    sleep_ms(400);
    // 1 FILES -> NEXT; 2 WHAT IS IT: only 12-inch vinyl ticked, NEXT;
    // 3 TRACKS: Alt+Right; 4 SOUND: a style, a target, a complaint.
    use nirumasterlab_core::flow::{Dest, Step};
    let bm = nirumasterlab_core::easy::style_index("Black metal").unwrap_or(0);
    let press = |act: Act, what: &str, fail: &mut Vec<String>| -> bool {
        match find(start::ID_START, act) {
            Some(r) => {
                click_at(r);
                true
            }
            None => {
                fail.push(format!("no {what} button"));
                false
            }
        }
    };
    if !press(Act::Cmd(start::NEXT), "NEXT on FILES", &mut fail) {
        return fail;
    }
    if a.flow_step() != Step::What {
        fail.push(format!("NEXT went to {:?}, not WHAT IS IT", a.flow_step()));
        return fail;
    }
    let ticked = nirumasterlab_core::flow::destinations(&a.state().project);
    for d in ticked {
        let k = Dest::ALL.iter().position(|x| *x == d).unwrap_or(0);
        press(Act::Pick(start::DEST, k), "a destination", &mut fail);
    }
    let lp = Dest::ALL
        .iter()
        .position(|x| *x == Dest::Vinyl12)
        .unwrap_or(0);
    press(Act::Pick(start::DEST, lp), "12-INCH VINYL", &mut fail);
    if Bundle::detect(&a.state().project.deliver) != Some(Bundle::Lp12) {
        fail.push("ticking only 12-inch vinyl did not make the 12-inch LP deliverables".into());
    }
    press(Act::Cmd(start::NEXT), "NEXT on WHAT IS IT", &mut fail);
    let _ = xdo(&["key", "alt+Right"]);
    sleep_ms(500);
    if a.flow_step() != Step::Sound {
        fail.push(format!(
            "Alt+Right did not reach SOUND ({:?})",
            a.flow_step()
        ));
        return fail;
    }
    a.changed();
    sleep_ms(400);
    let steps = [
        (Act::Pick(start::STYLE, bm), "the Black metal style"),
        (Act::Pick(start::TARGET, Target::Loud.index()), "LOUD"),
    ];
    for (act, what) in steps {
        if !press(act, what, &mut fail) {
            return fail;
        }
    }
    sleep_ms(500);
    let lufs = a.shared.get(LOUDNESS);
    if a.shared.preset_name() != STYLES[bm].preset || (lufs - STYLES[bm].lufs[2]).abs() > 0.01 {
        fail.push(format!(
            "SOUND: preset {} at {lufs} LUFS",
            a.shared.preset_name()
        ));
    }
    if !a.ctl.playing.load(Ordering::Relaxed) {
        fail.push("a style in SOUND did not play".into());
    }
    // A complaint moves the master; Ctrl+Z takes it back.
    let before = a.shared.snapshot();
    let thin = nirumasterlab_core::flow::Bother::ALL
        .iter()
        .position(|b| *b == nirumasterlab_core::flow::Bother::Thin)
        .unwrap_or(0);
    press(Act::Pick(start::BOTHER, thin), "TOO THIN", &mut fail);
    sleep_ms(300);
    if a.shared.get(nirumasterlab_core::params::WEIGHT)
        <= before[nirumasterlab_core::params::WEIGHT]
    {
        fail.push("TOO THIN did not add Weight".into());
    }
    let _ = xdo(&["key", "ctrl+z"]);
    sleep_ms(400);
    if (a.shared.get(nirumasterlab_core::params::WEIGHT)
        - before[nirumasterlab_core::params::WEIGHT])
        .abs()
        > 1e-4
    {
        fail.push("Ctrl+Z did not take TOO THIN back".into());
    }
    fail.extend(listen_steps(a));
    a.ctl.playing.store(false, Ordering::Relaxed);
    // A fix: a loud master for MP3 and AAC with a ceiling set too high.
    a.apply_bundle(Bundle::BandcampStreaming);
    a.edit("Ceiling", |p, _| p.deliver.digital_ceiling = -0.5);
    sleep_ms(900);
    let t0 = std::time::Instant::now();
    while !a.measured() && t0.elapsed().as_secs() < 120 {
        sleep_ms(100);
    }
    a.state().ready_kind = 0;
    set_page(&a.shared, PAGE_READY);
    a.changed();
    sleep_ms(600);
    // The masters are measured again with the new level: wait for the
    // fix to show.
    let fixes: Vec<R> = (0..240)
        .find_map(|_| {
            let v: Vec<R> = controls(summary::ID_READY)
                .into_iter()
                .filter(|(_, act)| matches!(act, Act::Pick(summary::FIX, _)))
                .map(|(r, _)| r)
                .collect();
            if v.is_empty() {
                a.changed();
                sleep_ms(500);
                None
            } else {
                Some(v)
            }
        })
        .unwrap_or_default();
    match fixes.first() {
        Some(r) => {
            let before = a.shared.snapshot();
            let d0 = a.state().project.deliver.clone();
            click_at(*r);
            sleep_ms(300);
            let changed = a.shared.snapshot() != before || a.state().project.deliver != d0;
            if !changed {
                fail.push("the FIX button changed nothing".into());
            }
            let _ = xdo(&["key", "ctrl+z"]);
            sleep_ms(400);
            if a.shared.snapshot() != before || a.state().project.deliver != d0 {
                fail.push("Ctrl+Z did not undo the fix".into());
            }
        }
        None => {
            let st = a.readiness();
            let lufs: Vec<f32> = {
                let s = a.state();
                (0..s.project.tracks.len())
                    .filter_map(|i| {
                        s.info(i)
                            .and_then(|x| x.master.as_ref())
                            .map(|m| m.integrated)
                    })
                    .collect()
            };
            fail.push(format!(
                "no FIX button on the Ready page (page {}, {:?}, masters {lufs:?}, style {:?})",
                page(&a.shared),
                st.iter()
                    .map(|s| (s.kind, s.issues.len()))
                    .collect::<Vec<_>>(),
                a.state().project.style
            ))
        }
    }
    // The demo project back for the other steps.
    a.set_project(demo);
    set_page(&a.shared, PAGE_ALBUM);
    let t0 = std::time::Instant::now();
    while !a.measured() && t0.elapsed().as_secs() < 120 {
        sleep_ms(100);
    }
    fail
}

/// Listening through the X server (0.15): `]` steps the style while it
/// plays, D held plays the delta until let go (the kit's key release),
/// L loops, Alt+1 recalls the first variant after MAKE 3 VARIANTS.
fn listen_steps(a: &Arc<App>) -> Vec<String> {
    let mut fail = Vec::new();
    let p0 = a.shared.preset_name();
    let _ = xdo(&["key", "bracketright"]);
    sleep_ms(400);
    if a.shared.preset_name() == p0 {
        fail.push(format!("] did not change the style ({p0})"));
    }
    let _ = xdo(&["keydown", "d"]);
    sleep_ms(300);
    if a.holding() != crate::engine::LISTEN_DELTA {
        fail.push("holding D did not play the delta".into());
    }
    let _ = xdo(&["keyup", "d"]);
    sleep_ms(300);
    if a.holding() != crate::engine::LISTEN_NORMAL {
        fail.push("letting go of D did not end the delta".into());
    }
    let looped = a.looping();
    let _ = xdo(&["key", "l"]);
    sleep_ms(300);
    if a.looping() == looped {
        fail.push("L did not toggle the loop".into());
    }
    a.make_variants();
    for k in [2usize, 1] {
        let _ = xdo(&["key", &format!("alt+{k}")]);
        sleep_ms(400);
        let want = a
            .state()
            .project
            .snapshots
            .get(k - 1)
            .map(|s| s.master.clone());
        let got = a.shared.snapshot();
        let same = want.as_ref().is_some_and(|w| {
            (0..COUNT)
                .filter(|&i| !PARAMS[i].keep)
                .all(|i| (PARAMS[i].sanitize(w[i]) - got[i]).abs() < 1e-4)
        });
        if !same {
            fail.push(format!("Alt+{k} did not recall variant {k}"));
        }
    }
    fail
}

/// The smoke test: wait for the window and the tracks, drive the window
/// (when xdotool is there), render every deliverable through the same
/// command as the RENDER button, check the files, close.
fn smoke_test(a: &Arc<App>, dir: &Path, stop: &AtomicBool) -> bool {
    let t0 = std::time::Instant::now();
    let wait = |secs: u64| t0.elapsed().as_secs() < secs;
    // The tracks are measured.
    while wait(120) {
        let ready = {
            let st = a.state();
            let n = st.project.tracks.len();
            n > 0 && (0..n).all(|i| st.info(i).is_some_and(|x| x.master.is_some()))
        };
        if ready {
            break;
        }
        sleep_ms(100);
    }
    let mut ok = true;
    if std::env::var_os("DISPLAY").is_some()
        && std::process::Command::new("xdotool")
            .arg("version")
            .output()
            .is_ok()
    {
        let f = gui_steps(a);
        for e in &f {
            eprintln!("GUI: {e}");
        }
        println!("GUI steps: {}", if f.is_empty() { "ok" } else { "FAILED" });
        ok &= f.is_empty();
    } else {
        println!("GUI steps skipped (no xdotool)");
    }
    // Play a little through the timeline.
    a.seek_time(0.0);
    a.ctl.playing.store(true, Ordering::Relaxed);
    sleep_ms(800);
    a.ctl.playing.store(false, Ordering::Relaxed);
    a.rendering.store(true, Ordering::Relaxed);
    a.job(Job::Render);
    while wait(900) && a.rendering.load(Ordering::Relaxed) {
        sleep_ms(100);
    }
    let have_ffmpeg = nirumasterlab_core::codec::have_ffmpeg();
    ok &= {
        let st = a.state();
        match &st.outcome {
            Some(o) => {
                let root = &o.folder;
                let mut files = vec![
                    "Digital/01 Procession.wav",
                    "Digital/01 Procession.flac",
                    "Digital/Report.html",
                    "CD/DDP/IMAGE.DAT",
                    "CD/disc.cue",
                    "Vinyl/Side A.wav",
                    "Tape/Side A.wav",
                    "Tape/Reference tones.wav",
                    "Summary.txt",
                ];
                if have_ffmpeg {
                    files.push("Digital/01 Procession.m4a");
                    files.push("Digital/01 Procession.opus");
                }
                let mut missing: Vec<String> = files
                    .iter()
                    .filter(|f| !root.join(f).exists())
                    .map(|f| f.to_string())
                    .collect();
                let cues = std::fs::read_dir(root.join("Digital"))
                    .map(|d| {
                        d.filter_map(|e| e.ok())
                            .filter(|e| e.path().extension().is_some_and(|x| x == "cue"))
                            .count()
                    })
                    .unwrap_or(0);
                if cues == 0 {
                    missing.push("the album file's CUE sheet".into());
                }
                for r in &o.reports {
                    println!("{:<8} {}", r.kind, r.verdict().word());
                }
                println!(
                    "rendered {} s of audio in {:.1} s ({:.1}x realtime) to {}",
                    o.audio_seconds,
                    o.wall_seconds,
                    o.audio_seconds / o.wall_seconds.max(1e-3),
                    root.display()
                );
                if !missing.is_empty() {
                    eprintln!("missing: {missing:?}");
                }
                missing.is_empty() && o.reports.len() == 4
            }
            None => {
                eprintln!("the render did not finish");
                false
            }
        }
    };
    // The project saves and loads again.
    a.save_to(&dir.join("Smoke.nmlab"));
    let reload = Project::load(&dir.join("Smoke.nmlab"))
        .map(|p| p.tracks.len() == 3)
        .unwrap_or(false);
    if !reload {
        eprintln!("the project did not save and load");
    }
    stop.store(true, Ordering::Release);
    ok && reload
}

fn cli_render(path: &Path, fix_spots: bool) -> i32 {
    let mut p = match Project::load(path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    // 0.60: the problem spots fixed first, only where they are (the
    // project file is not changed).
    if fix_spots {
        match nirumasterlab_core::spots::fix_project(&mut p) {
            Ok(v) => {
                for (t, f) in &v {
                    eprintln!("spot fix, track {}: {}", t + 1, f.line());
                }
                eprintln!("{} places fixed", v.len());
            }
            Err(e) => {
                eprintln!("{e}");
                return 2;
            }
        }
    }
    let prog = Arc::new(nirumasterlab_core::render::Progress::default());
    let pr = prog.clone();
    let done = Arc::new(AtomicBool::new(false));
    let d2 = done.clone();
    let t = std::thread::spawn(move || {
        let mut last = String::new();
        while !d2.load(Ordering::Relaxed) {
            let s = pr.stage();
            if s != last {
                eprintln!("{:3.0} %  {s}", pr.fraction() * 100.0);
                last = s;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    let res = nirumasterlab_core::render::render(&p, &prog);
    done.store(true, Ordering::Relaxed);
    let _ = t.join();
    match res {
        Ok(o) => {
            for r in &o.reports {
                println!("{:<8} {}", r.kind, r.verdict().word());
            }
            println!("{}", o.folder.display());
            let fail = o
                .reports
                .iter()
                .any(|r| r.verdict() == nirumasterlab_core::checks::Level::Fail);
            if fail {
                1
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_and_page_is_reachable() {
        let s = spec();
        assert_eq!(s.widget_page.len(), s.widgets.len());
        for (i, p) in PARAMS.iter().enumerate() {
            let used = s.widgets.iter().any(|w| match w {
                Widget::Knob { param, .. }
                | Widget::Switch { param, .. }
                | Widget::Toggle { param, .. } => *param == i,
                // The platform has a display of its own (arrows, track
                // or album, the gain).
                Widget::Display { id, .. } => i == PLATFORM && *id == codec_view::ID_STREAM,
                _ => false,
            });
            assert!(used, "{} is not in the app", p.key);
        }
        for page in 0..PAGES.len() as u8 {
            assert!(s.widget_page.contains(&page), "page {page} is empty");
        }
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(
            app::clean_title("03 - Ash Field_master"),
            "Ash Field master"
        );
        assert_eq!(app::clean_title("01"), "01");
        assert_eq!(app::parse_number("1:30"), Some(90.0));
        assert_eq!(app::parse_number("-3 dB"), Some(-3.0));
    }
}

/// Tests that install an app run one at a time (the window draws the
/// app installed last).
#[cfg(test)]
pub static TEST_APP: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod upload_budget {
    use super::*;
    use std::sync::atomic::Ordering;

    /// Playing on the Timeline page moves only the playhead: the window
    /// gets two thin strips per frame, not the waveforms again. A frame
    /// budget of 1.5 % of the window per playhead step (the whole timeline
    /// is about 60 %), counted in pixels, not time.
    #[test]
    fn playing_timeline_uploads_only_the_playhead() {
        let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("nmlab-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = demo_project(&dir, 4, 8.0);
        let shared = new_shared();
        let (a, rx) = App::install(shared.clone(), Default::default(), 48000, String::new());
        let a2 = a.clone();
        let w = std::thread::spawn(move || app::worker(a2, rx));
        a.set_project(project);
        let t0 = std::time::Instant::now();
        while t0.elapsed().as_secs() < 120 {
            let st = a.state();
            let n = st.project.tracks.len();
            if (0..n).all(|i| st.info(i).is_some_and(|x| x.master.is_some())) {
                break;
            }
            drop(st);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        set_page(&shared, PAGE_TIMELINE);
        let mut ed = niruaudio::gui::Editor::new(
            spec_with_callbacks(),
            <LabUi as Plugin>::info(),
            &PARAMS,
            nirumasterlab_core::presets::FACTORY,
            shared.clone(),
            1.0,
        );
        let area =
            |r: &[(i32, i32, i32, i32)]| r.iter().map(|x| x.2 as i64 * x.3 as i64).sum::<i64>();
        let whole = (WIDTH * HEIGHT) as i64;
        // Settle: the first frames draw everything.
        for _ in 0..6 {
            ed.tick();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // "Play": the playhead moves a few pixels per frame; nothing else
        // changes (the worker is idle, the meters do not run here).
        a.ctl.playing.store(true, Ordering::Relaxed);
        let mut total = 0i64;
        let frames = 60;
        let mut pos = 48000u64;
        for _ in 0..frames {
            pos += 48000 / 30;
            a.ctl.pos.store(pos, Ordering::Relaxed);
            total += area(&ed.tick());
        }
        a.ctl.playing.store(false, Ordering::Relaxed);
        let per_frame = total / frames;
        assert!(
            per_frame < whole * 15 / 1000,
            "playing uploads {per_frame} pixels a frame of {whole}"
        );
        assert!(total > 0, "the playhead moved on screen");
        a.quit.store(true, Ordering::Release);
        let _ = w.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
