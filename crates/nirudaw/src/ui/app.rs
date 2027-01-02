//! The frame: the windows, the top bar (tabs, transport, the position
//! LCD, tempo and meter, CPU and device, the project), the status line,
//! the global keys, the panels and detached views. It sends Ops and
//! messages to the engine and draws again only when something changed.
use super::config::{Placement, UiConfig};
use super::conn::Conn;
use super::keymap::Remap;
use super::mix::MixView;
use super::panels::{PanelOut, Panels};
use super::peaks::PeakCache;
use super::record::RecordView;
use super::view::*;
use super::widgets::{self as w, Glyph};
use super::win::{self, Display, WinEv};
use crate::ipc::{ToEngine, TransportCmd};
use crate::model::TrackKind;
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, Fonts, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::TextEdit;
use niruaudio::gui::theme::{Palette, Rgb};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The top bar's and the status line's heights (logical pixels).
pub const TOP: f32 = 50.0;
pub const STATUS: f32 = 22.0;
/// The header strip of a detached view's window.
pub const DOCK: f32 = 26.0;
// 1.19 editx: lock, ripple, colour rules, action chains, layouts.
#[path = "app_editx.rs"]
mod editx;
pub use editx::ExOut;

/// The slim wooden cheeks beside Record and Edit (the suite's wood on).
pub const SIDE_CHEEK: f32 = 7.0;
/// The strip between Record and the Edit split.
const DIVIDER: f32 = 18.0;

/// The panels that slide over the view.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelKind {
    Project,
    Devices,
    Settings,
    Export,
    NewTrack,
    /// A plugin for track `track` (0: the master): the instrument or an
    /// effect at `index` (None: the end).
    Picker {
        track: u32,
        instrument: bool,
        index: Option<usize>,
    },
    /// The presets of plugin slot `slot` (`plugin` is its slug); slot 0:
    /// the instrument of a new track, added with the preset picked.
    Presets {
        slot: u32,
        plugin: String,
    },
    /// The plugins of a track (the FX panel, at the left).
    Chain {
        track: u32,
    },
    /// The project's autosave and saved versions (restore one).
    Versions,
    /// The undo history: jump to a step.
    History,
    /// The setlist (Live): songs in order, add, move, go.
    Setlist,
    /// The good moments (GOOD markers): jump to one.
    Moments,
    // 1.5.0 left
    /// DISK AND MEDIA: what takes the project's space, COLLECT, ARCHIVE.
    Disk,
    // 1.5.0 loop
    /// A reamp track for DI track `track`.
    Reamp {
        track: u32,
    },
    // 1.5.1 di
    /// SOUNDCHECK of `track` (and the armed audio tracks).
    Soundcheck {
        track: Option<u32>,
    },
    // 1.20 refs
    /// COMPARE: the mix against the reference heard (spectrum, width,
    /// dynamics) and the reference's loop region.
    Compare,
    // 1.6.0 ui
    /// The ASSIST panel (help chat, recipes, action cards).
    Assist,
    // 1.6.1 mod
    /// MODULATORS (from a track's menu: for that track).
    Mods {
        track: Option<u32>,
    },
    // 1.6.2 folders
    /// TRACKS: every track in its folders, hide and show them.
    Tracks,
    // 1.8.0 strips
    /// STRIPS: a strip preset for `track` (None: a new track from one);
    /// `save`: opened by SAVE STRIP AS... (the name field first).
    Strips {
        track: Option<u32>,
        save: bool,
    },
    /// MASTER PRESETS: a target and characters on the master.
    MasterPresets,
    // 1.20 kits
    /// STRIP KITS: a kit for the picked tracks, `track`'s folder or every
    /// track (`track`: the one whose menu opened it).
    Kits {
        track: Option<u32>,
    },
    // 1.9.0 hw
    /// A HARDWARE INSERT's settings, PING, PRINT and CAPTURE.
    Hw {
        slot: u32,
    },
    // 1.19 editx
    /// NOTES: the project's (tab 0), the selected track's (1) or clip's
    /// (2).
    Notes {
        tab: u8,
    },
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT on audio track `track` (NIRUSAMPLE's wizard
    /// through the engine's recording).
    OwnSample {
        track: u32,
    },
}

/// What a view of this package asks the frame for (beyond `Action`).
#[derive(Clone, Debug, PartialEq)]
pub enum Req {
    Open(PanelKind),
    Detach(ViewId),
}

pub type Reqs = Rc<RefCell<Vec<Req>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Main,
    View(ViewId),
}

struct Slot {
    id: u32,
    kind: Kind,
    full: bool,
    ov_rects: Vec<R>,
    ov_look: u64,
    ov_frame_rects: Vec<R>,
    ov_frame_look: u64,
    // 1.5.2 perf-ui: the status corner is its own group (its chips change
    // seldom; the LCD next to it changes with every frame while playing).
    ov_status_rects: Vec<R>,
    ov_status_look: u64,
    /// What the last full draw put on top (menus, tooltips, fields, a
    /// sliding panel): the moving parts never paint over it.
    covers: Vec<R>,
    /// 1.6.5 ui: what each view put on top in the last full draw (a
    /// menu of the Edit panel may reach over Record above it): the mouse
    /// there goes to that view.
    view_tops: Vec<(ViewId, R, Vec<R>)>,
}

pub struct Views {
    pub record: RecordView,
    pub edit: Box<dyn View>,
    pub mix: MixView,
    pub live: Box<dyn View>,
}

impl Views {
    fn get(&mut self, v: ViewId) -> &mut dyn View {
        match v {
            ViewId::Record => &mut self.record,
            ViewId::Edit => self.edit.as_mut(),
            ViewId::Mix => &mut self.mix,
            ViewId::Live => self.live.as_mut(),
        }
    }
}

/// Where a press went (the drag and the release go there too).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Top(TopHit),
    View(ViewId, R),
    Panel,
    Divider(f32),
    Dock,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TopHit {
    Tab(usize),
    Arrow(usize),
    Back,
    Play,
    Stop,
    Rec,
    Loop,
    Click,
    /// 1.11.0 tools: the TOOLS menu (low latency moved into it).
    Tools,
    /// 1.5.0 recmode: the REC MODE chip next to REC.
    RecMode,
    /// 1.16 feel: the FEEL chip after CLICK.
    Feel,
    Lcd,
    /// 1.5.1 clock: the counter's second line (the other unit): a click
    /// swaps which one is large.
    LcdAlt,
    Tempo,
    Meter,
    Count,
    Pre,
    Project,
    // 1.6.5 io
    /// The device line under the project's name: Settings, I/O.
    Device,
    Gear,
    Undo,
    Redo,
    /// The CPU and xrun lamp (hover: the popover; click: pin it).
    Cpu,
    /// Inside the CPU popover.
    Pop,
    /// 1.6.4 click: inside the CLICK menu.
    ClickPop,
}

/// The top bar's places for a width.
struct TopL {
    logo: R,
    tabs: [R; 4],
    arrows: [R; 4],
    back: R,
    play: R,
    stop: R,
    rec: R,
    recmode: R,
    loop_: R,
    click: R,
    // 1.16 feel
    feel: R,
    /// 1.11.0 tools: the TOOLS menu, after the view tabs.
    tools: R,
    lcd: R,
    /// 1.5.1 clock: the counter's second line.
    lcd_alt: R,
    tempo: R,
    meter: R,
    count: R,
    pre: R,
    undo: R,
    redo: R,
    cpu: R,
    project: R,
    gear: R,
}

/// How much the top bar gives up to fit a width (1.6.5 ui): 0 is the
/// full bar, 1 the compact one (under 1500 pixels), and each step after
/// that drops or narrows the least needed parts so nothing ever overlaps:
/// 2 the count-in and pre-roll cells, 3 the REC MODE chip to its mode's
/// letter, 4 the meter cell and narrower tabs, 5 undo and redo (the keys
/// stay) and the CPU number (the lamp stays), 6 the tempo cell with
/// narrower buttons and TOOLS as its icon alone, 7 narrower tabs and
/// transport buttons still. (1.11.0 tools: the low-latency button is in
/// TOOLS > RECORD, Ctrl+Alt+L and the status line's LOW LATENCY chip.) The project and device
/// label takes what is left and is cut to fit.
pub(crate) const TOP_LEVELS: u8 = 8;

fn top_layout(wd: f32) -> TopL {
    let first = if wd < 1500.0 { 1 } else { 0 };
    let mut l = top_layout_at(wd, first);
    for level in first + 1..TOP_LEVELS {
        // Each step is taken while the project label would be squeezed
        // below a useful width (or something would overlap).
        let want = if level <= 2 { 120.0 } else { 60.0 };
        if l.project.w >= want {
            break;
        }
        l = top_layout_at(wd, level);
    }
    l
}

fn top_layout_at(wd: f32, level: u8) -> TopL {
    let compact = level >= 1;
    let y = 9.0;
    let h = 32.0;
    let logo = R::new(12.0, y, if compact { 0.0 } else { 104.0 }, h);
    let mut x = logo.right() + if compact { 0.0 } else { 10.0 };
    let tw = match level {
        0 => 80.0,
        1..=3 => 66.0,
        4 => 56.0,
        5 | 6 => 48.0,
        _ => 44.0,
    };
    let mut tabs = [R::default(); 4];
    let mut arrows = [R::default(); 4];
    for i in 0..4 {
        tabs[i] = R::new(x, y, tw, h);
        arrows[i] = R::new(x + tw - 15.0, y + 2.0, 13.0, 12.0);
        x += tw + 3.0;
    }
    // 1.11.0 tools: TOOLS beside the views (its icon alone when narrow).
    x += match level {
        0 => 8.0,
        1..=4 => 4.0,
        _ => 2.0,
    };
    let tools_w = match level {
        0 => 66.0,
        1..=3 => 60.0,
        4 => 52.0,
        5 => 48.0,
        6 => 30.0,
        _ => 26.0,
    };
    let tools = R::new(x, y, tools_w, h);
    x = tools.right();
    x += match level {
        0 => 22.0,
        1..=4 => 10.0,
        _ => 6.0,
    };
    let bw = match level {
        0..=5 => 32.0,
        6 => 28.0,
        _ => 24.0,
    };
    let b = |x: &mut f32| {
        let r = R::new(*x, y, bw, h);
        *x += bw + 3.0;
        r
    };
    let back = b(&mut x);
    let play = b(&mut x);
    let stop = b(&mut x);
    let rec = b(&mut x);
    // The REC MODE chip sits against REC: together they read "REC
    // PUNCH" (1.5.0). Narrow, it shows the mode's letter (1.6.5 ui).
    let rw = match level {
        0 => 52.0,
        1 | 2 => 46.0,
        _ => 26.0,
    };
    let recmode = R::new(x - 3.0, y, rw, h);
    x = recmode.right() + 3.0;
    let loop_ = b(&mut x);
    let click = b(&mut x);
    // 1.16 feel: FEEL after CLICK ("FEEL" over the style's short word).
    let fw = match level {
        0 => 52.0,
        1 | 2 => 46.0,
        3 | 4 => 30.0,
        _ => 24.0,
    };
    let feel = R::new(x, y, fw, h);
    x = feel.right() + 3.0;
    x += if level >= 5 { 1.0 } else { 5.0 };
    // The LCD: the position, then the cells that are kept.
    let pos_w = match level {
        0 => 170.0,
        // 1.16 feel: a little narrower at 5 for the FEEL chip.
        5 => 130.0,
        6.. => 122.0,
        _ => 144.0,
    };
    let (tw_, mw, cw, pw) = match level {
        0 => (54.0, 44.0, 44.0, 44.0),
        1 => (54.0, 44.0, 44.0, 44.0),
        2 | 3 => (54.0, 44.0, 0.0, 0.0),
        4 | 5 => (54.0, 0.0, 0.0, 0.0),
        _ => (0.0, 0.0, 0.0, 0.0),
    };
    let lcd = R::new(x, y - 1.0, pos_w + tw_ + mw + cw + pw, h + 2.0);
    // Inside the LCD: position, then tempo, meter, count-in and pre-roll.
    let tempo = R::new(lcd.x + pos_w, lcd.y, tw_, lcd.h);
    let meter = R::new(tempo.right(), lcd.y, mw, lcd.h);
    let count = R::new(meter.right(), lcd.y, cw, lcd.h);
    let pre = R::new(count.right(), lcd.y, pw, lcd.h);
    // 1.5.1 clock: the position's second line (the other unit) along the
    // bottom of the position cell.
    let lcd_alt = R::new(
        lcd.x + 4.0,
        lcd.bottom() - 14.0,
        tempo.x - lcd.x - 8.0,
        12.0,
    );
    x = lcd.right() + if level >= 5 { 6.0 } else { 10.0 };
    let (undo, redo) = if level >= 5 {
        (
            R::new(x, y + 4.0, 0.0, h - 8.0),
            R::new(x, y + 4.0, 0.0, h - 8.0),
        )
    } else {
        let u = R::new(x, y + 4.0, 26.0, h - 8.0);
        let r = R::new(x + 29.0, y + 4.0, 26.0, h - 8.0);
        x += 64.0;
        (u, r)
    };
    let gear = R::new(wd - 42.0, y, 32.0, h);
    let cw = if level >= 5 { 18.0 } else { 86.0 };
    let cpu = R::new(gear.x - cw - 6.0, y, cw, h);
    let project = R::new(x, y, (cpu.x - 8.0 - x).max(0.0), h);
    TopL {
        logo,
        tabs,
        arrows,
        back,
        play,
        stop,
        rec,
        recmode,
        loop_,
        click,
        feel,
        tools,
        lcd,
        lcd_alt,
        tempo,
        meter,
        count,
        pre,
        undo,
        redo,
        cpu,
        project,
        gear,
    }
}

fn top_hit(l: &TopL, x: f32, y: f32) -> Option<TopHit> {
    for i in 0..4 {
        if l.arrows[i].contains(x, y) {
            return Some(TopHit::Arrow(i));
        }
        if l.tabs[i].contains(x, y) {
            return Some(TopHit::Tab(i));
        }
    }
    // 1.6.5 io: the device line under the project's name.
    if l.project.contains(x, y) && y >= l.project.y + 17.0 {
        return Some(TopHit::Device);
    }
    let list = [
        (l.back, TopHit::Back),
        (l.play, TopHit::Play),
        (l.stop, TopHit::Stop),
        (l.rec, TopHit::Rec),
        (l.recmode, TopHit::RecMode),
        (l.loop_, TopHit::Loop),
        (l.click, TopHit::Click),
        (l.feel, TopHit::Feel),
        (l.tools, TopHit::Tools),
        (l.tempo, TopHit::Tempo),
        (l.meter, TopHit::Meter),
        (l.count, TopHit::Count),
        (l.pre, TopHit::Pre),
        (l.lcd_alt, TopHit::LcdAlt),
        (l.lcd, TopHit::Lcd),
        (l.undo, TopHit::Undo),
        (l.redo, TopHit::Redo),
        (l.project, TopHit::Project),
        (l.gear, TopHit::Gear),
        (l.cpu, TopHit::Cpu),
    ];
    list.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
}

/// A field of the top bar being typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TopField {
    Tempo,
    Meter,
    /// 1.5.1 clock: GO TO a bar or a time.
    GoTo,
}

/// The keysyms of F1..F4.
const F1: u32 = 0xffbe;

pub struct App {
    d: Display,
    conn: Conn,
    fonts: Fonts,
    pal: Palette,
    ui: UiState,
    views: Views,
    slots: Vec<Slot>,
    main_view: Option<ViewId>,
    panels: Panels,
    reqs: Reqs,
    peaks: Rc<RefCell<PeakCache>>,
    cfg: UiConfig,
    capture: Option<(u32, Target)>,
    /// The clip selection the engine was told (1.5.0 recmode).
    sent_clips: Vec<u32>,
    hover: Option<TopHit>,
    /// The CPU and xrun popover, and the button under the mouse there.
    perf: super::perfpop::PerfPop,
    pop_hover: Option<super::perfpop::PopHit>,
    /// 1.6.4 click: the CLICK menu (right-click the click button) and the
    /// control under the mouse there.
    click_pop: super::clickset::ClickPop,
    click_hover: Option<super::clickset::ClickHit>,
    /// 1.11.0 nav: smooth scrolling turned into whole wheel clicks where
    /// a view does not take it (ui/smooth.rs).
    smooth_clicks: super::smooth::Clicks,
    /// A clip tool's dialog (PROCESS in the clip menu).
    tools: Option<super::cliptools::Dialog>,
    // 1.11.0 tools
    /// The TOOLS menu (the top bar's button, F10) and COMMANDS (Ctrl+K).
    tools_menu: Option<super::menu::Menu<super::cmds::Run>>,
    cmdpal: Option<super::cmdpal::CmdPalette>,
    /// 1.12.1 quit: the dialog a close request opened (`quitask`).
    quit_ask: Option<super::quitask::QuitAsk>,
    // 1.20 recover
    /// RECOVER n TAKES (`recover`): takes a crash kept from the project.
    recover_ask: Option<super::recover::RecoverAsk>,
    // 1.16 feel
    /// The FEEL chooser (open) and the project version it last followed.
    feel_ui: Option<(super::feelui::FeelPanel, u64)>,
    /// A/B: B (FEEL bypassed) is heard.
    feel_b: bool,
    /// 1.19 mix: Alt was held at the last press or key (a picked
    /// track's fader moved alone).
    alt_held: bool,
    top_edit: Option<(TopField, TextEdit)>,
    split: bool,
    prof: Option<Prof>,
    scale: f32,
    setup: String,
    /// The last message shown and when it came.
    msg_at: Option<Instant>,
    msg_seen: u64,
    /// The keys card (?) is shown.
    help: bool,
    // 1.6.2 folders
    /// Where the status chips are (from their last draw): a click on
    /// HIDDEN opens the TRACKS panel.
    chip_hits: Vec<(R, String)>,
    /// A key from a controller: its default key, not remapped.
    raw_key: bool,
    /// A clip asked for (track, start): edit it in draw mode when it comes.
    new_clip: Option<(u32, f64)>,
    pending: Vec<WinEv>,
    quit: bool,
    devices_shown: bool,
    started: Instant,
    first_frame: bool,
    /// 1.5.2 perf-ui: the frame rate (see `Pace`), when the moving parts
    /// were last drawn and when input last came.
    pace: Pace,
    last_frame: Instant,
    input_at: Instant,
    // 1.19 editx
    ex: editx::ExState,
}

/// A view's context from the App's fields (separate borrows).
macro_rules! ctx {
    ($s:expr) => {
        Ctx {
            project: &$s.conn.st.project,
            dir: &$s.conn.st.dir,
            tm: &$s.conn.st.tm,
            status: &$s.conn.st.status,
            pal: &$s.pal,
            ui: &$s.ui,
            version: $s.conn.st.counter,
            rec: &$s.conn.st.rec,
            editors: &$s.conn.st.editors,
            setlist: &$s.conn.st.setlist,
        }
    };
}

pub(crate) fn palette() -> Palette {
    use niruaudio::gui::theme;
    if let Some(b) = std::env::var("NIRUDAW_THEME")
        .ok()
        .and_then(|n| theme::builtin(&n))
    {
        return Palette::from_theme(&b.theme());
    }
    let s = niruaudio::gui::settings::Settings::load();
    Palette::from_theme(&theme::resolve(&s.theme).colors)
}

fn scale() -> f32 {
    if let Some(s) = std::env::var("NIRUDAW_SCALE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
    {
        return s.clamp(0.75, 3.0);
    }
    let s = niruaudio::gui::settings::Settings::load();
    if s.scale_set {
        s.scale
    } else {
        niruaudio::gui::window::auto_scale()
    }
}

fn pixel(c: Rgb) -> u32 {
    ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32
}

impl App {
    pub fn new(spawn: bool) -> Result<App, String> {
        let started = Instant::now();
        let d = Display::open()?;
        let mut conn = Conn::new(spawn);
        conn.connect();
        if conn.connected() {
            // The project arrives right after the hello.
            conn.wait(1500);
        }
        let reqs: Reqs = Rc::new(RefCell::new(Vec::new()));
        let peaks = Rc::new(RefCell::new(PeakCache::new()));
        let views = Views {
            record: RecordView::new(reqs.clone(), peaks.clone()),
            edit: Box::new(super::edit::EditView::new().with_peaks(peaks.clone())), // 1.6.3 edmix
            mix: MixView::new(reqs.clone()),
            live: Box::new(super::live::LiveView::with_reqs(reqs.clone())),
        };
        let pal = palette();
        let scale = scale();
        let mut app = App {
            d,
            conn,
            fonts: Fonts::new(),
            pal,
            ui: UiState {
                keys: super::keymap::Keymap::load(),
                wood: niruaudio::gui::cheeks::Wood::parse(
                    &niruaudio::gui::settings::Settings::load().cheeks,
                ),
                ..UiState::default()
            },
            views,
            slots: Vec::new(),
            main_view: Some(ViewId::Record),
            panels: Panels::new(),
            reqs,
            peaks,
            cfg: UiConfig::load(),
            capture: None,
            sent_clips: Vec::new(),
            hover: None,
            perf: Default::default(),
            pop_hover: None,
            click_pop: Default::default(),
            click_hover: None,
            smooth_clicks: Default::default(),
            tools: None,
            top_edit: None,
            split: false,
            prof: std::env::var_os("NIRUDAW_PROF").map(|_| Prof::new()),
            scale,
            setup: String::new(),
            msg_at: None,
            msg_seen: 0,
            help: false,
            chip_hits: Vec::new(),
            raw_key: false,
            tools_menu: None,
            cmdpal: None,
            quit_ask: None,
            recover_ask: None,
            feel_ui: None,
            feel_b: false,
            alt_held: false,
            new_clip: None,
            pending: Vec::new(),
            quit: false,
            devices_shown: false,
            started,
            first_frame: true,
            pace: Pace::new(),
            last_frame: Instant::now(),
            input_at: Instant::now(),
            ex: Default::default(),
        };
        // 1.5.2 perf-ui: the machine's profile, measured at the first start.
        match crate::machine::stored() {
            Some(m) => app.set_machine(m, false),
            None => app.pace.measure(Duration::from_secs(3)),
        }
        // 1.6.0 ui: ASSIST's settings (off: nothing else is read).
        app.panels.assist.load();
        app.open_main()?;
        // 1.5.1 clock: the TIME row and following, and one hint per start
        // for what is new in 1.5 (each shown once).
        app.ui.time_row = !app.cfg.hide_time_row;
        app.ui.follow = !app.cfg.no_follow;
        // 1.6.3 rec: zero crossings (Settings > TIME).
        app.ui.zero = !app.cfg.no_zero;
        // 1.17 session
        app.ui.session_line = !app.cfg.no_session_line;
        // 1.19 mix
        app.ui.returns_plate = app.cfg.returns_plate;
        // 1.19 editx: RIPPLE, COLOUR RULES, ACTION CHAINS.
        app.ex_init();
        // 1.6.2 snap: the snap mode, grid, ADAPTIVE and magnetic.
        if let Some(s) = app.cfg.snap {
            app.ui.set_snap_saved(&s);
        }
        if let Some((id, text)) = super::clock::next_hint(&app.cfg.hints_seen) {
            app.cfg.hints_seen.push(id.to_string());
            let _ = app.cfg.save();
            app.say(text, false);
        }
        app.setup = win::setup_key(&app.d.monitors());
        app.views.mix.mode = app
            .cfg
            .mix_modes
            .get(&app.setup)
            .copied()
            .unwrap_or_default();
        app.send_ui_window();
        app.restore_setup();
        let mut out = Vec::new();
        if let Some(v) = app.main_view {
            app.views.get(v).shown(true, &ctx!(app), &mut out);
        }
        app.act(out);
        // What arrived while connecting (the project, the devices and the
        // first-start flag) has not been looked at yet.
        app.engine_changed(super::conn::Changed {
            project: true,
            status: true,
            other: true,
            link: false,
        });
        Ok(app)
    }

    fn open_main(&mut self) -> Result<(), String> {
        let mons = self.d.monitors();
        let geo = std::env::var("NIRUDAW_GEOMETRY").ok().and_then(|g| {
            let (size, pos) = g
                .split_once('+')
                .map(|(a, b)| (a, Some(b)))
                .unwrap_or((g.as_str(), None));
            let (w, h) = size.split_once('x')?;
            let pos = pos.and_then(|p| {
                let (x, y) = p.split_once('+')?;
                Some((x.parse().ok()?, y.parse().ok()?))
            });
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?, pos))
        });
        let (w, h, pos) = match geo {
            Some(g) => g,
            None => {
                let m = mons.first().cloned().unwrap_or(win::Monitor {
                    name: String::new(),
                    x: 0,
                    y: 0,
                    w: 1366,
                    h: 768,
                });
                let w = ((1366.0 * self.scale) as u32).min(m.w);
                let h = ((768.0 * self.scale) as u32).min(m.h);
                (w, h, None)
            }
        };
        let id = self.d.create(
            &self.title(),
            pos,
            w,
            h,
            self.scale,
            pixel(self.pal.chassis),
        )?;
        self.slots.push(Slot {
            id,
            kind: Kind::Main,
            full: true,
            ov_rects: Vec::new(),
            ov_look: 0,
            ov_frame_rects: Vec::new(),
            ov_frame_look: 0,
            ov_status_rects: Vec::new(),
            ov_status_look: 0,
            covers: Vec::new(),
            view_tops: Vec::new(),
        });
        Ok(())
    }

    fn title(&self) -> String {
        let p = &self.conn.st.project.name;
        let dirty = if self.conn.st.dirty { " *" } else { "" };
        if p.is_empty() {
            "NIRUDAW".into()
        } else {
            format!("{p}{dirty} - NIRUDAW")
        }
    }

    fn main_id(&self) -> u32 {
        self.slots[0].id
    }

    fn detached(&self, v: ViewId) -> Option<u32> {
        self.slots
            .iter()
            .find(|s| s.kind == Kind::View(v))
            .map(|s| s.id)
    }

    fn all_full(&mut self) {
        for s in &mut self.slots {
            s.full = true;
        }
    }

    // ------------------------------------------------------------ layout

    /// The views a window shows and where.
    fn regions(&self, slot: &Slot, size: (f32, f32)) -> Vec<(ViewId, R)> {
        let mut v = self.regions_bare(slot, size);
        // The suite's wood: slim cheeks beside Record and Edit.
        if self.ui.wood.is_some() {
            for (id, r) in v.iter_mut() {
                if matches!(id, ViewId::Record | ViewId::Edit) && r.w > 400.0 {
                    *r = R::new(r.x + SIDE_CHEEK, r.y, r.w - 2.0 * SIDE_CHEEK, r.h);
                }
            }
        }
        v
    }

    fn regions_bare(&self, slot: &Slot, size: (f32, f32)) -> Vec<(ViewId, R)> {
        let (wd, ht) = size;
        match slot.kind {
            Kind::View(v) => vec![(v, R::new(0.0, DOCK, wd, (ht - DOCK).max(0.0)))],
            Kind::Main => {
                let full = R::new(0.0, TOP, wd, (ht - TOP - STATUS).max(0.0));
                // The FX panel docks at the left: the views beside it.
                let push = self.panels.docked_left(full);
                let area = R::new(push, full.y, (wd - push).max(0.0), full.h);
                let Some(v) = self.main_view else {
                    return Vec::new();
                };
                if self.split_on() {
                    let share = self.cfg.split.unwrap_or(0.45).clamp(0.2, 0.8);
                    let eh = (area.h * share).round();
                    let rh = area.h - eh - DIVIDER;
                    vec![
                        (ViewId::Record, R::new(area.x, area.y, area.w, rh)),
                        (
                            ViewId::Edit,
                            R::new(area.x, area.y + rh + DIVIDER, area.w, eh),
                        ),
                    ]
                } else {
                    vec![(v, area)]
                }
            }
        }
    }

    fn split_on(&self) -> bool {
        self.split
            && self.main_view == Some(ViewId::Record)
            && self.ui.edit_clip.is_some()
            && self.detached(ViewId::Edit).is_none()
    }

    fn divider_rect(&self, size: (f32, f32)) -> Option<R> {
        if !self.split_on() {
            return None;
        }
        let regs = self.regions(&self.slots[0], size);
        regs.first()
            .map(|(_, r)| R::new(r.x, r.bottom(), r.w, DIVIDER))
    }

    fn panel_rect(&self, size: (f32, f32)) -> R {
        let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
        self.panels.rect(area)
    }

    // ------------------------------------------------------------ running

    /// Run until the main window closes or the engine says goodbye.
    pub fn run(&mut self) -> i32 {
        // 1.12.1 quit: logout, shutdown and `kill` reach the window as
        // SIGTERM (`quitsig`).
        crate::quitsig::install();
        loop {
            self.render();
            if self.quit {
                break;
            }
            let timeout = self.timeout();
            let mut fds = vec![libc::pollfd {
                fd: self.d.fd(),
                events: libc::POLLIN,
                revents: 0,
            }];
            fds.push(libc::pollfd {
                fd: self.peaks.borrow().fd,
                events: libc::POLLIN,
                revents: 0,
            });
            // 1.19 browse: the media explorer's index.
            fds.push(libc::pollfd {
                fd: self.views.record.samples.index.fd,
                events: libc::POLLIN,
                revents: 0,
            });
            // 1.19 spectrum: Edit's spectrograms (once SPECTRUM was shown).
            if let Some(fd) = super::spectro::fd() {
                fds.push(libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
            if let Some(fd) = self.conn.fd() {
                fds.push(libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
            let t = if self.pending.is_empty() { timeout } else { 0 };
            // SAFETY: poll over our own descriptors.
            unsafe {
                libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, t);
            }
            // 1.12.1 quit: the session ends (logout, shutdown, kill): no
            // dialog; the engine saves the project and stops.
            if let Some(sig) = crate::quitsig::caught() {
                eprintln!(
                    "nirudaw: {}: the session ends; asking the engine to save and stop",
                    crate::quitsig::name(sig)
                );
                self.conn.send(&ToEngine::Quit { save: true });
                return 0;
            }
            // 1.5.2 perf-ui: the time awake (everything but the poll).
            let t_wake = Instant::now();
            // The engine.
            if !self.conn.connected() && self.conn.retry_in().is_some_and(|d| d.is_zero()) {
                if self.conn.connect() {
                    // A new engine knows no selection yet.
                    self.sent_clips.clear();
                    self.send_ui_window();
                    self.conn.wait(500);
                    self.all_full();
                } else {
                    self.all_full();
                }
            }
            let t_in = Instant::now();
            let ch = self.conn.read();
            if ch.any() {
                self.engine_changed(ch);
            }
            if let Some(p) = &mut self.prof {
                p.engine += t_in.elapsed();
            }
            // Waveforms.
            if fds[1].revents != 0 && self.peaks.borrow_mut().collect() {
                self.all_full();
            }
            if fds[2].revents != 0
                && self.views.record.samples.index.collect()
                && self.views.record.samples.open
            {
                self.all_full();
            }
            if super::spectro::collect() {
                self.all_full();
            }
            // The windows.
            let mut evs = std::mem::take(&mut self.pending);
            match self.d.events() {
                Ok(v) => evs.extend(v),
                Err(e) => {
                    eprintln!("nirudaw: X11 connection lost: {e}");
                    self.conn.send(&ToEngine::Bye { quit: false });
                    return 1;
                }
            }
            let t_ev = Instant::now();
            if !evs.is_empty() {
                self.input_at = t_ev;
            }
            for ev in evs {
                self.event(ev);
            }
            if let Some(p) = &mut self.prof {
                p.events += t_ev.elapsed();
            }
            let t_other = Instant::now();
            self.requests();
            self.sync_clip_selection();
            if self.tools.is_some() {
                let ctx = ctx!(self);
                let ch = self.tools.as_mut().is_some_and(|d| d.poll(&ctx));
                if ch {
                    self.slots[0].full = true;
                }
                // 1.5.1 vocal: what a dialog wants heard after a poll.
                let sends = self
                    .tools
                    .as_mut()
                    .map(|d| d.take_sends())
                    .unwrap_or_default();
                if !sends.is_empty() {
                    self.act(sends);
                }
            }
            if let Some(p) = &mut self.prof {
                p.other += t_other.elapsed();
                p.awake += t_wake.elapsed();
                p.wakes += 1;
            }
        }
        0
    }

    /// Milliseconds poll may wait (-1: until something happens).
    fn timeout(&self) -> i32 {
        let mut t: i64 = -1;
        let mut at_most = |ms: i64| {
            if t < 0 || ms < t {
                t = ms.max(0);
            }
        };
        let st = &self.conn.st.status;
        if st.playing || self.views.record.animating() || self.views.mix.animating() {
            // 1.5.2 perf-ui: the profile's rate, lower on battery or when
            // frames are slow, never below what the meters need: the next
            // frame is due one interval after the last.
            let iv = self.pace.interval_ms() as i64;
            at_most(iv - (self.last_frame.elapsed().as_millis() as i64).min(iv));
        }
        if self.pace.measuring() {
            at_most(250);
        }
        if self.panels.sliding() {
            at_most(16);
        }
        if super::loadui::active(&self.conn.st.loading, Instant::now()) {
            at_most(super::loadui::FRAME_MS);
        }
        if self.tools.as_ref().is_some_and(|d| d.busy()) {
            at_most(60);
        }
        // 1.6.0 ui: waiting for ASSIST (never while it is off).
        if self.panels.assist.busy() {
            at_most(100);
        }
        // 1.19 own instrument: a take or a pack on its way.
        if self.panels.own.busy() {
            at_most(80);
        }
        if self.perf_shown() {
            at_most(700);
        }
        if let Some(d) = self.conn.retry_in() {
            at_most(d.as_millis() as i64 + 1);
        }
        if let Some(at) = self.msg_at {
            let err = self.conn.st.message.as_ref().is_some_and(|m| m.1);
            let left = msg_life(err).saturating_sub(at.elapsed());
            if !left.is_zero() {
                at_most(left.as_millis() as i64 + 5);
            }
        }
        t.min(i32::MAX as i64) as i32
    }

    fn engine_changed(&mut self, ch: super::conn::Changed) {
        if ch.project || ch.other || ch.link {
            self.all_full();
        }
        let st = &mut self.conn.st;
        if st.new_project {
            st.new_project = false;
            self.peaks.borrow_mut().clear();
            // Drop selections of things that are gone.
            let p = &st.project;
            self.ui.clips.retain(|c| p.find_clip(*c).is_some());
            if self.ui.edit_clip.is_some_and(|c| p.find_clip(c).is_none()) {
                self.ui.edit_clip = None;
            }
            if self.ui.track.is_some_and(|t| p.track(t).is_none()) {
                self.ui.track = None;
            }
            let title = self.title();
            self.d.set_title(self.main_id(), &title);
        } else if ch.project {
            let p = &st.project;
            self.ui.clips.retain(|c| p.find_clip(*c).is_some());
            if self.ui.track.is_some_and(|t| p.track(t).is_none()) {
                self.ui.track = None;
            }
            let title = self.title();
            self.d.set_title(self.main_id(), &title);
        }
        for f in std::mem::take(&mut self.conn.st.media) {
            self.peaks.borrow_mut().invalidate(&f);
        }
        // Notes played for step input.
        let notes = std::mem::take(&mut self.conn.st.notes_in);
        if !notes.is_empty() {
            let mut out = Vec::new();
            {
                let ctx = ctx!(self);
                self.views.edit.notes_in(&notes, &ctx, &mut out);
            }
            self.act(out);
        }
        if ch.project {
            // 1.19 editx: COLOUR RULES on new and renamed tracks.
            self.auto_colour();
            self.open_new_clip();
            // An open undo history follows the project.
            if matches!(self.panels.kind(), Some(PanelKind::History)) {
                self.conn.send(&ToEngine::History);
            }
        }
        // 1.20 free time: the guide's take: TEMPO FROM PLAYING on it.
        if let Some(clip) = self.conn.st.free_take.take() {
            if self.conn.st.project.find_clip(clip).is_some() {
                super::cliptools::open_free_time(clip);
                self.all_full();
            }
        }
        // 1.20 recover: the engine offers takes (or says they are answered).
        if let Some(offers) = self.conn.st.recover.take() {
            self.recover_ask =
                (!offers.is_empty()).then(|| super::recover::RecoverAsk::new(offers));
            self.all_full();
        }
        // Keys a controller pressed (MIDI learned for a key).
        for id in std::mem::take(&mut self.conn.st.keys_in) {
            // 1.19 editx: a MIDI-learned action chain.
            if self.chain_learned(&id) {
                continue;
            }
            if let Some(k) = super::keymap::Keymap::press(&id) {
                self.raw_key = true;
                let m = self.main_id();
                self.key(m, k);
                self.raw_key = false;
            }
        }
        // 1.6.5 io
        super::record::set_io(&self.conn.st.io);
        if let Some((_, current, first)) = &self.conn.st.devices {
            if let Some(c) = current {
                super::record::INPUTS.with(|i| i.set(c.inputs.min(64) as u16));
            }
            if *first && !self.devices_shown {
                self.devices_shown = true;
                self.panels.show(PanelKind::Devices, true);
            }
        }
        if self.conn.st.counter != self.msg_seen && self.conn.st.message.is_some() && ch.other {
            self.msg_seen = self.conn.st.counter;
            self.msg_at = Some(Instant::now());
        }
        if ch.link {
            self.msg_at = Some(Instant::now());
        }
    }

    // 1.5.0 recmode
    /// The REC MODE chip and its key: the next mode (`back`: the one
    /// before).
    fn rec_mode_cycle(&mut self, back: bool) {
        let p = &self.conn.st.project;
        let m = crate::recmode::mode(p).cycled(back);
        let ready = match m {
            crate::recmode::RecMode::Cursor => String::new(),
            crate::recmode::RecMode::Range
                if !crate::recmode::range_on(p) && p.punch.end <= p.punch.start =>
            {
                ": Alt+drag on the ruler sets the range".into()
            }
            crate::recmode::RecMode::Clip if self.ui.clips.is_empty() => {
                ": select the clips to punch".into()
            }
            _ => String::new(),
        };
        if let Some(op) = crate::recmode::set_mode_op(p, m) {
            self.op(op);
        }
        self.say(&format!("REC MODE {}{ready}", m.name()), false);
    }

    /// PUNCH IN / PUNCH OUT at the play position (`inn`: the in).
    fn punch_edge(&mut self, inn: bool) {
        let p = &self.conn.st.project;
        let tm = &self.conn.st.tm;
        let beat = self.conn.st.status.beat;
        if let Some(op) = crate::recmode::punch_edge_op(p, beat, inn, tm) {
            self.op(op);
            self.say(if inn { "punch in set" } else { "punch out set" }, false);
        }
    }

    fn punch_clear(&mut self) {
        match crate::recmode::clear_range_op(&self.conn.st.project) {
            Some(op) => {
                self.op(op);
                self.say("punch range removed", false);
            }
            None => self.say("no punch range", false),
        }
    }

    /// The engine learns the clip selection (PUNCH CLIP punches it, also
    /// when a controller starts the recording).
    fn sync_clip_selection(&mut self) {
        if self.sent_clips != self.ui.clips {
            self.sent_clips = self.ui.clips.clone();
            self.conn.send(&ToEngine::ClipSelection {
                clips: self.sent_clips.clone(),
            });
        }
    }

    fn toggle_pre_roll(&mut self) {
        let mut c = self.conn.st.project.click.clone();
        c.pre_roll = !c.pre_roll;
        let on = c.pre_roll;
        self.op(Op::SetClick { click: c });
        self.say(if on { "pre-roll on" } else { "pre-roll off" }, false);
    }

    /// What the top bar shows that is not drawn each frame.
    fn frame_look(&self) -> u64 {
        let st = &self.conn.st.status;
        let p = &self.conn.st.project;
        let mut h: u64 = 1469598103934665603;
        let mut mix = |v: u64| h = (h ^ v).wrapping_mul(1099511628211);
        mix(st.playing as u64);
        mix(st.recording as u64);
        mix(st.counting_in as u64);
        mix(st.auto_write as u64);
        mix(st.auto_mode as u64);
        mix(p.looping.on as u64);
        mix(p.click.on as u64);
        // 1.16 feel: the FEEL chip.
        mix(p
            .feel
            .as_ref()
            .map(|f| f.on as u64 | (f.style as u64) << 1)
            .unwrap_or(99));
        mix(self.feel_b as u64);
        mix(p.click.count_in as u64);
        mix(p.click.pre_roll as u64);
        // 1.5.0 recmode: the mode chip and its pre/post-roll cells.
        mix(crate::recmode::mode(p).index() as u64);
        mix((p.click.punch_pre as u64) << 8 | p.click.punch_post as u64);
        mix(st.rehearsing as u64 | (st.reviewing as u64) << 1);
        mix((st.xruns > 0) as u64);
        mix(st.live as u64);
        mix((st.part + 7) as u64);
        mix(self.conn.st.dirty as u64);
        mix(self.ui.track.unwrap_or(0) as u64);
        mix(p.looping.start.to_bits());
        mix(p.looping.end.to_bits());
        for t in &p.tracks {
            mix(t.arm as u64 ^ (t.id as u64) << 1);
        }
        if st.recording {
            mix(st.rec_seconds as u64);
        }
        // Low latency, the disk's recording time and clip warnings
        // (1.4.1): the chips and the headers' FX buttons.
        mix(st.low_latency as u64);
        for (t, sl) in &st.ll_bypassed {
            mix((*t as u64) << 32 | *sl as u64);
        }
        if let Some(f) = st.rec_free_secs {
            mix(1 + if f < 120.0 {
                f as u64
            } else {
                1000 + f as u64 / 60
            });
        }
        for (t, n) in &st.rec_clips {
            mix((*t as u64) << 32 | *n as u64);
        }
        for b in st
            .device
            .bytes()
            .chain(st.mirror.bytes())
            .chain(st.learning.bytes())
            .chain(st.clock_in.bytes())
        {
            mix(b as u64);
        }
        mix(st.groups_off as u64);
        h
    }

    /// The CPU popover shows (hovered or pinned).
    fn perf_shown(&self) -> bool {
        self.perf.pin || matches!(self.hover, Some(TopHit::Cpu | TopHit::Pop))
    }

    // 1.19 cpu
    /// The Mix view shows (in the main window or its own).
    fn mix_shown(&self) -> bool {
        self.main_view == Some(ViewId::Mix) || self.detached(ViewId::Mix).is_some()
    }

    fn perf_rect(&self, size: (f32, f32)) -> R {
        self.perf.rect(top_layout(size.0).cpu, size.0)
    }

    /// 1.6.4 click: where the CLICK menu shows.
    fn click_rect(&self, size: (f32, f32)) -> R {
        self.click_pop.rect(top_layout(size.0).click, size.0)
    }

    /// 1.6.4 click: the mouse in the CLICK menu.
    fn click_pop_mouse(&mut self, m: &Mouse) {
        use super::clickset::{Drag, Out};
        let size = self
            .d
            .win(self.main_id())
            .map(|w| w.size())
            .unwrap_or_default();
        let r = self.click_rect(size);
        let click = self.conn.st.project.click.clone();
        let outs: Vec<Out> = match m.ev {
            MouseEv::Down { double, .. } => {
                let (hits, _) = self.click_pop.hits(r);
                match hits.into_iter().find(|(hr, _)| hr.contains(m.x, m.y)) {
                    Some((hr, h)) => self.click_pop.drag.press(h, hr, m.x, double, &click),
                    None => Vec::new(),
                }
            }
            MouseEv::Drag => self.click_pop.drag.drag(m.x, &click).into_iter().collect(),
            MouseEv::Up { .. } => {
                self.click_pop.drag.release();
                Vec::new()
            }
            MouseEv::Wheel { dy, .. } => self
                .click_pop
                .hit(r, m.x, m.y)
                .and_then(|h| Drag::wheel(h, dy, m.mods.shift, &click))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        for o in outs {
            match o {
                Out::Op(op) => self.op(op),
                Out::Send(msg) => self.conn.send(&msg),
            }
        }
        self.slots[0].full = true;
    }

    /// The popover's figures (and the engine's detail) follow its showing.
    fn perf_tick(&mut self) {
        let shown = self.perf_shown();
        // 1.19 cpu: the Mix view's insert bars want the plugins timed
        // too; nothing shows them: the engine times none.
        let want = shown || self.mix_shown();
        if want != self.perf.asked {
            self.perf.asked = want;
            self.conn.send(&ToEngine::PerfDetail { on: want });
        }
        if !shown {
            self.perf.hide();
            return;
        }
        let connected = self.conn.connected();
        if self
            .perf
            .tick(&self.conn.st.status, &self.conn.st.project, connected)
        {
            if let Some(s) = self.slots.first_mut() {
                s.full = true;
            }
        }
    }

    // ------------------------------------------------------------ drawing

    fn render(&mut self) {
        let t_pre = Instant::now();
        let c_pre = self.prof.as_ref().map(|_| thread_cpu());
        let c_render = thread_cpu();
        self.perf_tick();
        let look = self.frame_look();
        if look != self.last_frame_look() {
            self.set_frame_look(look);
            self.all_full();
        }
        // Views that ask for a full draw (paging, following).
        let mut want = Vec::new();
        for (i, s) in self.slots.iter().enumerate() {
            let size = self.d.win(s.id).map(|w| w.size()).unwrap_or_default();
            for (v, _) in self.regions(s, size) {
                let needs = match v {
                    ViewId::Record => self.views.record.needs_draw(),
                    ViewId::Mix => self.views.mix.needs_draw(),
                    ViewId::Edit => self.views.edit.needs_draw(),
                    ViewId::Live => self.views.live.needs_draw(),
                };
                if needs {
                    want.push(i);
                }
            }
        }
        for i in want {
            self.slots[i].full = true;
        }
        if self.panels.sliding() {
            self.slots[0].full = true;
        }
        // 1.17 load: the LOADING card glides and fades.
        if super::loadui::active(&self.conn.st.loading, Instant::now()) {
            self.slots[0].full = true;
        } else if self
            .conn
            .st
            .loading
            .as_ref()
            .is_some_and(|l| l.ready_at.is_some())
        {
            self.conn.st.loading = None;
            self.slots[0].full = true;
        }
        // 1.6.1 mod: the MODULATORS panel shows the values moving.
        if self.panels.mods_moving(&self.conn.st.status) {
            self.slots[0].full = true;
        }
        // 1.5.2 perf-ui: while playing, the moving parts are drawn at the
        // pace's rate (the engine's status comes more often than a weak
        // machine should draw); a full draw or input goes at once.
        if !self.slots.iter().any(|s| s.full)
            && self.conn.st.status.playing
            && self.input_at.elapsed() > Duration::from_millis(150)
            && self.last_frame.elapsed() < Duration::from_millis(self.pace.interval_ms() as u64)
        {
            return;
        }
        self.last_frame = Instant::now();
        let t0 = Instant::now();
        if let Some(p) = &mut self.prof {
            p.pre += t0 - t_pre;
        }
        let mut fulls = 0;
        for i in 0..self.slots.len() {
            if self.slots[i].full {
                self.slots[i].full = false;
                self.draw_full(i);
                fulls += 1;
            } else {
                self.draw_overlay(i, false);
            }
        }
        let t1 = Instant::now();
        self.d.flush();
        let spent = thread_cpu().saturating_sub(c_render);
        self.pace.frame(spent, self.conn.st.status.playing);
        if let Some(m) = self.pace.measured() {
            self.set_machine(m, true);
        }
        if let Some(p) = &mut self.prof {
            if c_pre.is_some() {
                p.cpu_render += spent;
            }
            p.renders += 1;
            p.fulls += fulls;
            p.draw += t1 - t0;
            p.flush += t1.elapsed();
            if p.since.elapsed() >= Duration::from_secs(5) {
                eprintln!(
                    "nirudaw prof 5 s: {} renders, {} full, look {} ms, draw {} ms, flush {} ms, engine {} ms, events {} ms, other {} ms, awake {} ms, {} wakes; cpu render {} ms (views {} frame {}); {} fps",
                    p.renders,
                    p.fulls,
                    p.pre.as_millis(),
                    p.draw.as_millis(),
                    p.flush.as_millis(),
                    p.engine.as_millis(),
                    p.events.as_millis(),
                    p.other.as_millis(),
                    p.awake.as_millis(),
                    p.wakes,
                    p.cpu_render.as_millis(),
                    p.cpu_views.as_millis(),
                    p.cpu_frame.as_millis(),
                    1000 / self.pace.interval_ms().max(1)
                );
                *p = Prof::new();
            }
        }
        // Events that arrived while drawing.
        if let Ok(v) = self.d.events() {
            self.pending.extend(v);
        }
        if self.first_frame {
            self.first_frame = false;
            if std::env::var_os("NIRUDAW_TIMING").is_some() {
                eprintln!(
                    "nirudaw: first frame after {} ms",
                    self.started.elapsed().as_millis()
                );
            }
        }
    }

    fn last_frame_look(&self) -> u64 {
        FRAME_LOOK.with(|c| c.get())
    }

    fn set_frame_look(&self, v: u64) {
        FRAME_LOOK.with(|c| c.set(v));
    }

    fn draw_full(&mut self, i: usize) {
        self.follow_feel();
        let id = self.slots[i].id;
        let kind = self.slots[i].kind;
        let Some(size) = self.d.win(id).map(|w| w.size()) else {
            return;
        };
        let regions = self.regions(&self.slots[i], size);
        let divider = if kind == Kind::Main {
            self.divider_rect(size)
        } else {
            None
        };
        let panel_r = self.panel_rect(size);
        let hint = self.hint_text(&regions);
        let Some(win) = self.d.win_mut(id) else {
            return;
        };
        let mut c = Canvas::new(&mut win.pm, win.scale, &mut self.fonts);
        let pal = self.pal;
        // What this draw puts on top is collected from here on.
        let _ = w::take_on_top();
        c.rect(R::new(0.0, 0.0, size.0, size.1), pal.chassis_lo, 1.0);
        let detached: Vec<ViewId> = self
            .slots
            .iter()
            .filter_map(|s| match s.kind {
                Kind::View(v) => Some(v),
                _ => None,
            })
            .collect();
        // The divider first: a menu of the Edit panel may reach over it.
        if let Some(dr) = divider {
            draw_divider(&mut c, dr, &self.conn, &pal, &self.ui);
        }
        super::menu::set_room(Some(menu_room(kind, size)));
        let mut view_tops: Vec<(ViewId, R, Vec<R>)> = Vec::new();
        for (v, r) in &regions {
            let ctx = ctx!(self);
            self.views.get(*v).draw(&mut c, *r, &ctx);
            view_tops.push((*v, *r, w::take_on_top()));
            if let Some(wood) = self.ui.wood {
                if matches!(v, ViewId::Record | ViewId::Edit) && r.x >= SIDE_CHEEK {
                    let slug = if *v == ViewId::Record {
                        "nirudaw-record"
                    } else {
                        "nirudaw-edit"
                    };
                    let l = R::new(r.x - SIDE_CHEEK, r.y, SIDE_CHEEK, r.h);
                    let rr = R::new(r.right(), r.y, SIDE_CHEEK, r.h);
                    niruaudio::gui::cheeks::paint(&mut c, l, wood, slug, false);
                    niruaudio::gui::cheeks::paint(&mut c, rr, wood, slug, true);
                }
            }
        }
        // 1.6.5 ui: a view's menu that reaches over a view drawn after it
        // (the Edit panel's menu over Record is drawn last anyway; a
        // Record menu reaching down over the Edit panel) is drawn again on
        // top, with its view.
        for k in 0..view_tops.len() {
            let (v, r, ref tops) = view_tops[k];
            let over = tops
                .iter()
                .any(|t| view_tops[k + 1..].iter().any(|(_, r2, _)| t.intersects(r2)));
            if over {
                let ctx = ctx!(self);
                self.views.get(v).draw(&mut c, r, &ctx);
                view_tops[k].2 = w::take_on_top();
            }
        }
        for (_, _, tops) in &view_tops {
            for t in tops {
                w::on_top(*t);
            }
        }
        self.slots[i].view_tops = view_tops;
        match kind {
            Kind::Main => {
                let l = top_layout(size.0);
                draw_top(
                    &mut c,
                    &l,
                    size.0,
                    &self.conn,
                    &pal,
                    self.main_view,
                    &detached,
                    self.hover,
                    &self.top_edit,
                    &self.cfg,
                    self.tools_menu.is_some(),
                    self.feel_b,
                );
                if regions.is_empty() {
                    let area = R::new(0.0, TOP, size.0, size.1 - TOP - STATUS);
                    c.text(
                        Face::Sans,
                        13.0,
                        area.cx(),
                        area.cy(),
                        Align::Center,
                        pal.label,
                        1.0,
                        "Every view is in its own window. Close one to bring it back.",
                    );
                }
                draw_status(
                    &mut c,
                    R::new(0.0, size.1 - STATUS, size.0, STATUS),
                    &self.conn,
                    &pal,
                    &hint,
                    self.msg_at,
                );
                if self.panels.is_open() {
                    let ctx = ctx!(self);
                    self.panels.draw(&mut c, panel_r, &self.conn.st, &ctx);
                } else if self.panels.leaving() {
                    let ctx = ctx!(self);
                    let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                    self.panels.draw_leaving(&mut c, area, &self.conn.st, &ctx);
                }
                if let Some(d) = &self.tools {
                    let ctx = ctx!(self);
                    let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                    d.draw(&mut c, area, &ctx);
                }
                // 1.11.0 tools
                if let Some(m) = &self.tools_menu {
                    m.draw(&mut c, &pal);
                }
                if let Some(p) = &mut self.cmdpal {
                    let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                    p.draw(&mut c, area, &pal);
                }
                if self.help {
                    let v = regions.last().map(|(v, _)| *v).or(self.main_view);
                    let keys = match v {
                        Some(v) => {
                            let ctx = ctx!(self);
                            self.views.get(v).keys(&ctx)
                        }
                        None => Vec::new(),
                    };
                    draw_keys_card(
                        &mut c,
                        R::new(0.0, TOP, size.0, size.1 - TOP - STATUS),
                        &pal,
                        v,
                        &keys,
                        &self.ui.keys,
                    );
                }
                if self.perf.pin || matches!(self.hover, Some(TopHit::Cpu | TopHit::Pop)) {
                    let l = top_layout(size.0);
                    let r = self.perf.rect(l.cpu, size.0);
                    self.perf.draw(&mut c, r, &pal, self.pop_hover);
                }
                if self.click_pop.open {
                    let r = self.click_pop.rect(top_layout(size.0).click, size.0);
                    let click = &self.conn.st.project.click;
                    self.click_pop
                        .draw(&mut c, r, &pal, click, self.click_hover);
                }
                // 1.6.3 rec: the whole device name when it was cut.
                // 1.6.5 io: on the device line, the whole engine line
                // (rate, buffer, what went wrong) and where a click goes.
                if self.hover == Some(TopHit::Device) {
                    let l = top_layout(size.0);
                    let st = &self.conn.st.status;
                    let line = if st.device.is_empty() {
                        "Click: Settings, I/O".to_string()
                    } else {
                        format!("{}  ·  click: Settings, I/O", st.device)
                    };
                    w::tooltip(
                        &mut c,
                        l.project,
                        R::new(0.0, 0.0, size.0, size.1),
                        &pal,
                        &line,
                    );
                } else if self.hover == Some(TopHit::Project) {
                    let l = top_layout(size.0);
                    let line = device_line(&self.conn);
                    if c.text_width(Face::Sans, 9.0, &line, 0.0) > l.project.w {
                        w::tooltip(
                            &mut c,
                            l.project,
                            R::new(0.0, 0.0, size.0, size.1),
                            &pal,
                            &line,
                        );
                    }
                }
            }
            Kind::View(v) => draw_dock(&mut c, R::new(0.0, 0.0, size.0, DOCK), v, &pal),
        }
        // 1.16 feel: the FEEL chooser over the views.
        if kind == Kind::Main {
            if let Some((f, _)) = &self.feel_ui {
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                f.draw(&mut c, area, &pal);
            }
        }
        // 1.17 load: LOADING in the middle until the project can play.
        if kind == Kind::Main {
            if let Some(l) = &self.conn.st.loading {
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                super::loadui::draw(&mut c, area, &pal, l, Instant::now());
            }
        }
        // 1.12.1 quit: the dialog over everything.
        if kind == Kind::Main {
            if let Some(q) = &self.quit_ask {
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                q.draw(&mut c, area, &pal);
            } else if let Some(q) = &self.recover_ask {
                // 1.20 recover
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                q.draw(&mut c, area, &pal);
            }
        }
        let _ = c;
        self.slots[i].covers = w::take_on_top();
        win.keep_base();
        win.dirty_all();
        self.slots[i].ov_rects.clear();
        self.slots[i].ov_frame_rects.clear();
        self.slots[i].ov_status_rects.clear();
        self.draw_overlay(i, true);
    }

    /// Draw the moving parts again when they changed (or `force`).
    fn draw_overlay(&mut self, i: usize, force: bool) {
        let id = self.slots[i].id;
        let kind = self.slots[i].kind;
        let Some(size) = self.d.win(id).map(|w| w.size()) else {
            return;
        };
        let regions = self.regions(&self.slots[i], size);
        // Two groups that change on their own: the views' moving parts,
        // and the frame's (the LCD and the status corner, which move with
        // every frame while playing). Only a group whose look changed is
        // drawn again, so a running clock does not redraw the Live stage.
        let mut look: u64 = 0;
        for (v, r) in &regions {
            let ctx = ctx!(self);
            look = look
                .wrapping_mul(1_000_003)
                .wrapping_add(self.views.get(*v).overlay_look(*r, &ctx));
        }
        let flook = if kind == Kind::Main {
            lcd_look(&self.conn, &self.cfg)
                .wrapping_mul(31)
                .wrapping_add(self.panels.modal() as u64)
        } else {
            0
        };
        // Under the first-start chooser's shade nothing moves.
        let modal = kind == Kind::Main
            && (self.panels.modal()
                || self.help
                || self.quit_ask.is_some()
                || self.recover_ask.is_some()
                || self.feel_ui.is_some());
        let views = !modal && (force || look != self.slots[i].ov_look);
        let frame = kind == Kind::Main && (force || flook != self.slots[i].ov_frame_look);
        let chips = if kind == Kind::Main && !self.panels.modal() {
            status_chips(&self.conn, &self.pal, &self.ui)
        } else {
            Vec::new()
        };
        // 1.17 session: what is left, left of the chips.
        let steps = if kind == Kind::Main && !self.panels.modal() && self.ui.session_line {
            crate::session::left(&self.conn.st.project)
        } else {
            Vec::new()
        };
        let slook = chips_look(&chips, self.conn.st.dirty)
            ^ steps.iter().fold(3u64, |h, (s, n)| {
                h.wrapping_mul(31).wrapping_add(*s as u64 * 7 + *n as u64)
            });
        let status = kind == Kind::Main
            && !self.panels.modal()
            && (force || slook != self.slots[i].ov_status_look);
        if !views && !frame && !status {
            return;
        }
        self.slots[i].ov_look = look;
        self.slots[i].ov_frame_look = flook;
        self.slots[i].ov_status_look = slook;
        // A panel, menus, tooltips and fields stay on top of the moving
        // parts: the base is put back wherever these drew into them.
        let mut tops = self.slots[i].covers.clone();
        if kind == Kind::Main && self.panels.is_open() {
            tops.push(self.panel_rect(size));
        }
        let Some(win) = self.d.win_mut(id) else {
            return;
        };
        if views {
            for r in std::mem::take(&mut self.slots[i].ov_rects) {
                win.restore(r);
            }
        }
        if frame {
            for r in std::mem::take(&mut self.slots[i].ov_frame_rects) {
                win.restore(r);
            }
        }
        if status {
            for r in std::mem::take(&mut self.slots[i].ov_status_rects) {
                win.restore(r);
            }
        }
        let mut rects = Vec::new();
        let mut frects = Vec::new();
        let mut srects = Vec::new();
        {
            let scale = win.scale;
            let mut c = Canvas::new(&mut win.pm, scale, &mut self.fonts);
            let c0 = self.prof.as_ref().map(|_| thread_cpu());
            if views {
                for (v, r) in &regions {
                    let ctx = ctx!(self);
                    rects.extend(self.views.get(*v).overlay(&mut c, *r, &ctx));
                }
            }
            let c1 = self.prof.as_ref().map(|_| thread_cpu());
            if frame {
                let l = top_layout(size.0);
                frects.extend(draw_lcd(
                    &mut c,
                    &l,
                    &self.conn,
                    &self.pal,
                    &self.cfg,
                    &self.top_edit,
                ));
            }
            // Under the first-start chooser's shade nothing moves.
            if status {
                let sw = (size.0 * 0.5).clamp(330.0, 760.0);
                let sr = R::new(size.0 - sw, size.1 - STATUS, sw, STATUS);
                self.chip_hits = draw_status_right(&mut c, sr, &chips, &self.pal);
                // 1.17 session
                let left = self
                    .chip_hits
                    .iter()
                    .map(|(r, _)| r.x)
                    .fold(sr.right() - 8.0, f32::min);
                let hits = super::sessionline::draw(&mut c, sr, left, &steps, &self.pal);
                self.chip_hits.extend(hits);
                srects.push(sr);
            }
            if let (Some(p), Some(c0), Some(c1)) = (&mut self.prof, c0, c1) {
                p.cpu_views += c1.saturating_sub(c0);
                p.cpu_frame += thread_cpu().saturating_sub(c1);
            }
        }
        for pr in &tops {
            for r in rects.iter().chain(frects.iter()).chain(srects.iter()) {
                if r.intersects(pr) {
                    let x0 = r.x.max(pr.x);
                    let y0 = r.y.max(pr.y);
                    let x1 = r.right().min(pr.right());
                    let y1 = r.bottom().min(pr.bottom());
                    win.restore(R::new(x0, y0, x1 - x0, y1 - y0));
                }
            }
        }
        for r in rects.iter().chain(frects.iter()).chain(srects.iter()) {
            win.dirty_rect(*r);
        }
        if views {
            self.slots[i].ov_rects = rects;
        }
        if frame {
            self.slots[i].ov_frame_rects = frects;
        }
        if status {
            self.slots[i].ov_status_rects = srects;
        }
    }

    fn hint_text(&mut self, regions: &[(ViewId, R)]) -> String {
        // 1.5.1 clock: what the counter's two parts do.
        match self.hover {
            Some(TopHit::Lcd) => {
                return "Click: GO TO a bar or a time (Ctrl+G)  ·  click the small line: swap bars and time".into()
            }
            Some(TopHit::LcdAlt) => {
                return "Click: swap which one is large, bars or time  ·  GO TO: Ctrl+G".into()
            }
            _ => {}
        }
        let v = regions
            .iter()
            .map(|(v, _)| *v)
            .find(|v| *v == self.ui.view)
            .or(regions.first().map(|(v, _)| *v));
        match v {
            Some(v) => {
                let ctx = ctx!(self);
                self.views.get(v).hint(&ctx)
            }
            None => String::new(),
        }
    }

    // ------------------------------------------------------------ events

    fn event(&mut self, ev: WinEv) {
        match ev {
            WinEv::Key(win, k) => self.key(win, k),
            WinEv::Mouse(win, m) => self.mouse(win, m),
            WinEv::Resize(win, wd, ht) => {
                if self.d.resize(win, wd, ht) {
                    if let Some(s) = self.slots.iter_mut().find(|s| s.id == win) {
                        s.full = true;
                    }
                }
                self.remember_placements();
            }
            WinEv::Expose(win) => {
                if let Some(w) = self.d.win_mut(win) {
                    w.dirty_all();
                }
            }
            WinEv::Close(win) => {
                // 1.12.1 quit: Super+Q (WM_DELETE_WINDOW) asks first when
                // work would be lost.
                if win == self.main_id() {
                    self.request_quit();
                } else if let Some(s) = self.slots.iter().find(|s| s.id == win) {
                    if let Kind::View(v) = s.kind {
                        self.dock(v);
                    }
                }
            }
            WinEv::Drop(win, paths, x, y) => self.dropped(win, paths, x, y),
            WinEv::Screens => self.screens_changed(),
            WinEv::FocusOut(_) => {}
        }
    }

    fn dropped(&mut self, win: u32, paths: Vec<std::path::PathBuf>, x: f32, y: f32) {
        let slot = self.slots.iter().find(|s| s.id == win);
        let shows_record = match slot.map(|s| s.kind) {
            Some(Kind::Main) => self.main_view == Some(ViewId::Record),
            Some(Kind::View(v)) => v == ViewId::Record,
            None => false,
        };
        let shows_mix = match slot.map(|s| s.kind) {
            Some(Kind::Main) => self.main_view == Some(ViewId::Mix),
            Some(Kind::View(v)) => v == ViewId::Mix,
            None => false,
        };
        // MIDI files: onto the instrument lane under the mouse in Record,
        // else new instrument tracks at the play position.
        let (midi, paths): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|p| crate::smf::is_midi_file(p));
        if !midi.is_empty() {
            let at = if shows_record {
                let ctx = ctx!(self);
                self.views.record.drop_at(x, y, &ctx)
            } else {
                None
            };
            let (track, beat) = match at {
                Some((t, b)) => (Some(t), b),
                None => (None, self.conn.st.status.beat),
            };
            for path in midi {
                self.conn.send(&ToEngine::ImportMidi { path, track, beat });
            }
            if paths.is_empty() {
                return;
            }
        }
        if paths.is_empty() {
            return;
        }
        let now = self.conn.st.status.beat;
        // On Mix: one file is the reference song for A/B; 1.11.0 proj:
        // several make new tracks.
        if shows_mix {
            if paths.len() == 1 {
                if let Some(path) = paths.into_iter().next() {
                    self.conn.send(&ToEngine::Reference { path: Some(path) });
                }
            } else {
                self.conn.send(&ToEngine::ImportFiles {
                    paths,
                    track: None,
                    beat: now,
                    mode: crate::dropimport::ImportMode::Tracks,
                });
            }
            return;
        }
        let (target, below) = if shows_record {
            let ctx = ctx!(self);
            (
                self.views.record.drop_at(x, y, &ctx),
                self.views.record.drop_beat(x, y, &ctx),
            )
        } else {
            (None, None)
        };
        // 1.11.0 proj: several files: new tracks (Record asks: new
        // tracks or one after another).
        if paths.len() > 1 {
            let (track, beat) = match target {
                Some((t, b)) => (Some(t), b),
                None => (None, below.unwrap_or(now)),
            };
            let msg = |mode| ToEngine::ImportFiles {
                paths: paths.clone(),
                track,
                beat,
                mode,
            };
            if shows_record {
                use crate::dropimport::ImportMode;
                let n = paths.len();
                let items = vec![
                    (format!("{n} FILES ON NEW TRACKS"), msg(ImportMode::Tracks)),
                    (
                        "ONE AFTER ANOTHER ON ONE TRACK".to_string(),
                        msg(ImportMode::Sequence),
                    ),
                ];
                self.views.record.ask_drop(x, y, items);
                self.say(
                    &format!("{n} files: new tracks (Enter), or one after another"),
                    false,
                );
                self.all_full();
            } else {
                self.conn.send(&msg(crate::dropimport::ImportMode::Tracks));
            }
            return;
        }
        let target = target.or_else(|| {
            // Elsewhere: onto the selected audio track at the play position.
            let p = &self.conn.st.project;
            self.ui
                .track
                .and_then(|t| p.track(t))
                .filter(|t| t.kind == TrackKind::Audio)
                .filter(|_| below.is_none())
                .map(|t| (t.id, now))
        });
        match target {
            Some((track, beat)) => {
                for path in paths {
                    self.conn.send(&ToEngine::Import { path, track, beat });
                }
            }
            // 1.11.0 proj: one file below the tracks: a new track.
            None => self.conn.send(&ToEngine::ImportFiles {
                paths,
                track: None,
                beat: below.unwrap_or(now),
                mode: crate::dropimport::ImportMode::Tracks,
            }),
        }
    }

    // 1.6.1 outs
    /// Show cue mix `k` in the Mix view (None: the main mix).
    fn set_cue_view(&mut self, k: Option<u8>) {
        self.views.mix.cue = k;
        if k.is_some()
            && self.detached(ViewId::Mix).is_none()
            && self.main_view != Some(ViewId::Mix)
        {
            self.show(ViewId::Mix);
        }
        let text = match k {
            None => "Mix: the main mix".to_string(),
            Some(k) => format!(
                "Mix: CUE {} (the faders and pans set this headphone mix; COPY MAIN MIX starts it)",
                k + 1
            ),
        };
        self.say(&text, false);
        self.all_full();
    }

    /// A monitor button from a key (or a learned controller).
    fn monitor_key(&mut self, h: super::outs_ui::HdrHit) {
        let st = super::outs_ui::toggled(self.conn.st.status.monitor, h);
        self.conn.st.status.monitor = st;
        self.conn.send(&ToEngine::SetMonitor { state: st });
        let names = super::outs_ui::speaker_names(&self.conn.st);
        let text = super::outs_ui::say(&st, &names);
        self.say(&text, false);
        self.all_full();
    }

    fn say(&mut self, text: &str, error: bool) {
        self.conn.st.message = Some((text.to_string(), error));
        self.msg_at = Some(Instant::now());
        self.slots[0].full = true;
    }

    fn key(&mut self, win: u32, k: KeyEvent) {
        self.alt_held = k.alt;
        let is_main = win == self.main_id();
        // 1.12.1 quit: the dialog takes every key, in every window.
        if let Some(mut q) = self.quit_ask.take() {
            let o = q.key(&k);
            self.quit_out(q, o);
            return;
        }
        // 1.20 recover: RECOVER n TAKES takes every key while it is open.
        if let Some(mut q) = self.recover_ask.take() {
            let o = q.key(&k);
            self.recover_out(q, o);
            return;
        }
        // 1.16 feel: the FEEL chooser takes the main window's keys.
        if is_main && self.feel_ui.is_some() {
            if let Some((mut f, v)) = self.feel_ui.take() {
                let (out, close) = f.key(&k, &self.conn.st.project);
                self.feel_b = f.b;
                if !close {
                    self.feel_ui = Some((f, v));
                }
                self.act(out);
                self.all_full();
            }
            return;
        }
        // 1.16 feel: F is A/B while FEEL plays (else its own key).
        if is_main
            && !k.ctrl
            && !k.alt
            && !k.shift
            && matches!(k.ch(), Some('f') | Some('F'))
            && self.conn.st.status.playing
            && self.conn.st.project.feel.as_ref().is_some_and(|f| f.on)
            && self.top_edit.is_none()
        {
            self.feel_b = !self.feel_b;
            self.conn.send(&ToEngine::FeelAb { b: self.feel_b });
            self.slots[0].full = true;
            return;
        }
        if let Some(slot) = self.slots.iter().position(|s| s.id == win) {
            if let Some(size) = self.d.win(win).map(|w| w.size()) {
                super::menu::set_room(Some(menu_room(self.slots[slot].kind, size)));
            }
        }
        // A top bar field.
        if is_main && self.top_edit.is_some() {
            self.top_key(&k);
            self.slots[0].full = true;
            return;
        }
        // 1.11.0 tools: COMMANDS and the TOOLS menu take every key.
        if is_main && self.cmdpal.is_some() {
            self.cmdpal_key(&k);
            return;
        }
        if is_main && self.tools_menu.is_some() {
            self.tools_menu_key(&k);
            return;
        }
        // A clip tool's dialog takes every key.
        if is_main && self.tools.is_some() {
            let done = {
                let ctx = ctx!(self);
                self.tools.as_mut().and_then(|d| d.key(&k, &ctx))
            };
            // 1.5.1 time: the dialog's preview sounds while it is open.
            let sends = match (&done, self.tools.as_mut()) {
                (Some(_), Some(d)) => d.stop(),
                (None, Some(d)) => d.take_sends(),
                _ => Vec::new(),
            };
            if !sends.is_empty() {
                self.act(sends);
            }
            if let Some(out) = done {
                self.tools = None;
                self.act(out);
            }
            self.all_full();
            return;
        }
        // Escape closes the CLICK menu.
        if is_main && self.click_pop.open && k.key == Some(Key::Escape) {
            self.click_pop.open = false;
            self.slots[0].full = true;
            return;
        }
        // Escape closes the pinned CPU popover.
        if is_main && self.perf.pin && k.key == Some(Key::Escape) {
            self.perf.pin = false;
            self.slots[0].full = true;
            return;
        }
        // Any key closes the keys card; Escape and ? only close it.
        if is_main && self.help {
            self.help = false;
            self.all_full();
            if k.key == Some(Key::Escape) || k.ch() == Some('?') {
                return;
            }
        }
        // 1.9.0 hw: Escape cancels a real-time render (PRINT, an export
        // through the hardware) or a CAPTURE, wherever the focus is.
        if is_main
            && k.key == Some(Key::Escape)
            && !k.ctrl
            && (self.conn.st.hw.live.is_some() || self.conn.st.hw.capture.is_some())
        {
            self.conn.send(&ToEngine::Hw {
                cmd: crate::ipc::HwCmd::Cancel,
            });
            self.say("Cancelling the real-time render ...", false);
            self.all_full();
            return;
        }
        let fkey = (F1..F1 + 4).contains(&k.sym);
        // A panel takes the keys first (except the views' F keys and panic).
        if is_main && self.panels.is_open() && !fkey && !(k.ctrl && k.key == Some(Key::Escape)) {
            let mut out = Vec::new();
            let taken = {
                let ctx = ctx!(self);
                self.panels.key(&k, &self.conn.st, &ctx, &mut out)
            };
            self.panel_out(out);
            self.slots[0].full = true;
            if taken {
                return;
            }
        }
        // The view with the keyboard.
        let v = match self.slots.iter().find(|s| s.id == win).map(|s| s.kind) {
            Some(Kind::View(v)) => Some(v),
            Some(Kind::Main) => {
                if self.split_on()
                    && (self.ui.view == ViewId::Edit || self.ui.view == ViewId::Record)
                {
                    Some(self.ui.view)
                } else {
                    self.main_view
                }
            }
            None => None,
        };
        // Changed keys (Settings > Keys) become the actions' default keys,
        // unless a view is taking text.
        let typing = v.is_some_and(|v| self.views.get(v).typing());
        // 1.19 editx: a key given to an action chain runs it.
        if !typing && !self.raw_key && self.chain_key(&k) {
            return;
        }
        let k = if typing || self.raw_key {
            k
        } else {
            match self.ui.keys.remap(&k, v) {
                Remap::Pass => k,
                Remap::Drop => return,
                Remap::As(e) => e,
            }
        };
        let fkey = (F1..F1 + 4).contains(&k.sym);
        // Show mode: keys that delete, add tracks, open projects or undo
        // say so and do nothing (the engine refuses them too).
        if self.conn.st.status.show && !typing {
            if let Some(what) = show_locked_key(&k) {
                self.say(
                    &format!("Show mode: {what} is locked (Ctrl+Shift+L unlocks)"),
                    true,
                );
                self.slots[0].full = true;
                return;
            }
        }
        if let Some(v) = v {
            if !fkey {
                let mut out = Vec::new();
                let taken = {
                    let ctx = ctx!(self);
                    self.views.get(v).key(&k, &ctx, &mut out)
                };
                // 1.19 editx: RIPPLE on Record's edits.
                if v == ViewId::Record {
                    out = self.with_ripple(out);
                }
                self.act(out);
                if taken {
                    return;
                }
            }
        }
        self.global_key(&k, v);
    }

    fn transport(&mut self, cmd: TransportCmd) {
        // PUNCH CLIP punches the selection as it is now.
        self.sync_clip_selection();
        self.conn.send(&ToEngine::Transport { cmd });
    }

    /// Alt+K: the play position to the next place a recording clipped
    /// (the marks on the takes that play), round to the first; with
    /// Shift (1.5.0) the previous one, round to the last.
    fn next_clip_mark(&mut self, forward: bool) {
        let p = &self.conn.st.project;
        let tm = &self.conn.st.tm;
        let beat = self.conn.st.status.beat;
        let all = crate::recsafety::timeline_marks(p, tm);
        let found = if forward {
            crate::recsafety::next_mark(p, tm, beat)
        } else {
            crate::recsafety::prev_mark(p, tm, beat)
        };
        match found {
            Some((b, track, _)) => {
                let k = all.iter().position(|m| m.0 == b).unwrap_or(0) + 1;
                let name = p
                    .track(track)
                    .map(|t| super::widgets::track_name(t))
                    .unwrap_or_default();
                self.transport(TransportCmd::Locate { beat: b });
                self.say(&format!("Clip mark {k} of {}: {name}", all.len()), false);
            }
            None => self.say(
                "No clip marks: no take clipped while it was recorded",
                false,
            ),
        }
    }

    fn selected_track(&self) -> Option<std::sync::Arc<crate::model::Track>> {
        self.ui
            .track
            .and_then(|t| self.conn.st.project.track(t))
            .cloned()
    }

    fn global_key(&mut self, k: &KeyEvent, v: Option<ViewId>) {
        // 1.19 editx: NOTES (Ctrl+Alt+N).
        if self.ex_global_key(k) {
            return;
        }
        let st = self.conn.st.status.clone();
        let p = self.conn.st.project.clone();
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        let plain = !k.ctrl && !k.alt;
        if (F1..F1 + 4).contains(&k.sym) {
            let i = (k.sym - F1) as usize;
            if k.ctrl && k.shift {
                self.detach(ViewId::ALL[i]);
            } else {
                self.show(ViewId::ALL[i]);
            }
            return;
        }
        // 1.11.0 tools: TOOLS (F10), COMMANDS (Ctrl+K, Ctrl+Shift+P).
        if k.sym == F1 + 9 && !k.ctrl && !k.alt && !k.shift {
            self.toggle_tools_menu(true);
            return;
        }
        match (k.key, ch) {
            (_, Some('k')) if k.ctrl && !k.alt && !k.shift => self.open_palette(),
            (_, Some('p')) if k.ctrl && k.shift && !k.alt => self.open_palette(),
            (_, Some('s')) if k.alt && k.shift && !k.ctrl => {
                self.all_tracks_off(|t| t.solo, TrackField::Solo(false), "soloed", "unsoloed")
            }
            (_, Some('u')) if k.alt && k.shift && !k.ctrl => {
                self.all_tracks_off(|t| t.mute, TrackField::Mute(false), "muted", "unmuted")
            }
            (_, Some('a')) if k.alt && k.shift && !k.ctrl => {
                self.all_tracks_off(|t| t.arm, TrackField::Arm(false), "armed", "disarmed")
            }
            (Some(Key::Escape), _) if k.ctrl => {
                self.conn.send(&ToEngine::Panic);
                self.say("Panic: all notes off", false);
            }
            (Some(Key::Escape), _) => {
                if self.panels.is_open() {
                    self.panels.close();
                } else if let Some(esc) = split_escape(self.split_on(), self.ui.view) {
                    // 1.17 split focus: Escape gives the keys back to the
                    // arrange; a second Escape closes the editor.
                    if esc == SplitEsc::KeysToArrange {
                        self.ui.view = ViewId::Record;
                        self.say(
                            "Keys: arrange (click the editor for its keys, Escape closes it)",
                            false,
                        );
                    } else {
                        self.split = false;
                    }
                } else if !self.ui.clips.is_empty() {
                    self.ui.clips.clear();
                }
                self.all_full();
            }
            (_, Some('?')) if !k.ctrl && !k.alt => {
                self.help = true;
                self.all_full();
            }
            (Some(Key::Home), _) => self.transport(TransportCmd::Start),
            (Some(Key::End), _) => self.transport(TransportCmd::End),
            (_, Some(' ')) if plain => self.transport(TransportCmd::Toggle),
            // 1.5.1 clock: GO TO, the TIME row, following the playhead.
            (_, Some('g')) if k.ctrl && !k.alt && !k.shift => self.open_goto(),
            (_, Some('t')) if k.ctrl && k.alt && !k.shift => self.set_time_row(!self.ui.time_row),
            // 1.13.0 trigger
            (_, Some('t')) if k.ctrl && k.alt && k.shift => {
                super::cliptools::trigger::request(Vec::new(), None);
                self.act(vec![Action::Redraw]);
            }
            // 1.6.2 snap: SNAP GRID, SNAP BAR, FREE.
            (_, Some('n')) if k.alt && !k.ctrl && !k.shift => {
                let m = self.ui.snap_mode().step(false);
                self.act(vec![
                    Action::Ui(UiChange::SnapMode(m)),
                    Action::Say(super::record::snap_say(m).into()),
                    Action::Redraw,
                ]);
            }
            // 1.16 feel: the FEEL chooser.
            (_, Some('f')) if k.ctrl && k.shift && k.alt => self.open_feel(None),
            (_, Some('f')) if k.ctrl && k.shift && !k.alt => self.set_follow(!self.ui.follow),
            // Ctrl+Alt+G: group editing off for a while, and on again.
            (_, Some('g')) if k.ctrl && k.alt && !k.shift => {
                if p.tracks.iter().any(|t| t.x.group.is_some()) {
                    self.conn.send(&ToEngine::GroupEdit { on: st.groups_off });
                } else {
                    self.say(
                        "no edit groups: right-click a track header to group tracks",
                        false,
                    );
                }
            }
            (_, Some('r')) if k.ctrl && k.alt && !k.shift => match st.reference.as_ref() {
                Some(r) => self.conn.send(&ToEngine::RefListen { on: !r.on }),
                None => self.say("no reference: drop a song file on Mix first", true),
            },
            // 1.20 refs: the next reference slot, and COMPARE.
            (_, Some('r')) if k.ctrl && k.alt && k.shift => self.conn.send(&ToEngine::RefCmd {
                cmd: crate::ipc::RefCmd::Next,
            }),
            (_, Some('c')) if k.ctrl && k.alt && k.shift => {
                if st.reference.is_some() {
                    self.open_panel(PanelKind::Compare);
                } else {
                    self.say("no reference: drop a song file on Mix first", true);
                }
            }
            (_, Some('v')) if k.alt && !k.ctrl && !k.shift => {
                let slot = self
                    .selected_track()
                    .and_then(|t| t.instrument.as_ref().or(t.fx.first()).map(|s| s.id));
                match slot {
                    Some(s) => self.conn.send(&super::presets::vary_msg(s)),
                    None => self.say("select a track with a plugin to vary", false),
                }
            }
            // 1.5.0 recmode: the record mode, REHEARSE, punch in/out.
            (_, Some('r')) if k.ctrl && k.shift && !k.alt => self.rec_mode_cycle(false),
            (_, Some('e')) if k.ctrl && k.shift && !k.alt => self.transport(TransportCmd::Rehearse),
            (_, Some('i')) if k.ctrl && k.alt && !k.shift => self.punch_edge(true),
            (_, Some('p')) if k.ctrl && k.alt && !k.shift => self.punch_edge(false),
            (_, Some('p')) if k.ctrl && k.alt && k.shift => self.punch_clear(),
            // REAPER's studio keys: E records, or throws the take away and
            // records again from the same place; Alt+E stops and keeps;
            // Shift+E keeps the take and records again on top of it.
            (_, Some('e')) if !k.ctrl && k.alt => self.transport(TransportCmd::Stop),
            (_, Some('e')) if !k.ctrl && k.shift => self.transport(TransportCmd::KeepAndRecord),
            (_, Some('e')) if plain => self.transport(TransportCmd::RecordOrRetake),
            (_, Some('r')) if k.ctrl => self.transport(if st.recording {
                TransportCmd::StopRecord
            } else {
                TransportCmd::Record
            }),
            (_, Some('r')) if !k.ctrl && !k.alt && k.shift => {
                self.conn.send(&ToEngine::CaptureMidi)
            }
            (_, Some('r')) if !k.ctrl && k.alt && !k.shift => {
                self.conn.send(&ToEngine::CaptureAudio)
            }
            (_, Some('r')) if plain => {
                if v == Some(ViewId::Live) {
                    self.conn.send(&ToEngine::Live {
                        cmd: crate::ipc::LiveCmd::Record {
                            on: !st.live_recording,
                        },
                    });
                } else if let Some(t) = self.selected_track() {
                    if t.kind != TrackKind::Bus {
                        self.op(Op::SetTrack {
                            id: t.id,
                            field: TrackField::Arm(!t.arm),
                        });
                    }
                } else {
                    self.say("select a track to arm", false);
                }
            }
            (_, Some('i')) if plain => {
                if let Some(t) = self.selected_track() {
                    use crate::model::Monitor;
                    let n = match t.monitor {
                        Monitor::Auto => Monitor::On,
                        Monitor::On => Monitor::Off,
                        Monitor::Off => Monitor::Auto,
                    };
                    self.op(Op::SetTrack {
                        id: t.id,
                        field: TrackField::Monitor(n),
                    });
                    self.say(&format!("input monitoring: {n:?}").to_lowercase(), false);
                }
            }
            // REAPER's pre-roll key: the count-in plays the song too.
            (_, Some('c')) if k.ctrl && k.alt => self.toggle_pre_roll(),
            (_, Some('c')) if !k.ctrl && !k.alt => {
                let mut c = p.click.clone();
                if k.shift {
                    c.count_in = (c.count_in + 1) % 3;
                    self.say(&format!("count-in: {} bar(s)", c.count_in), false);
                } else {
                    c.on = !c.on;
                }
                self.op(Op::SetClick { click: c });
            }
            (_, Some('l')) if k.ctrl && k.alt && !k.shift => {
                self.conn.send(&ToEngine::LowLatency {
                    on: !st.low_latency,
                });
            }
            // 1.6.1 outs: the monitor section and the cue view.
            (_, Some('m')) if k.alt && !k.ctrl && !k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::Mono)
            }
            (_, Some('m')) if k.alt && !k.ctrl && k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::Dim)
            }
            (_, Some('p')) if k.alt && !k.ctrl && k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::Phone)
            }
            (_, Some('0')) if k.ctrl && k.alt && !k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::Mute)
            }
            // 1.20 listen: the next LISTEN mode, and LISTEN off.
            (_, Some('l')) if k.alt && !k.ctrl && !k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::Listen)
            }
            (_, Some('l')) if k.alt && !k.ctrl && k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::ListenSet(crate::outs::Listen::Off))
            }
            (_, Some(d @ '1'..='3')) if k.ctrl && k.alt && !k.shift => {
                self.monitor_key(super::outs_ui::HdrHit::Speaker(d as u8 - b'1'))
            }
            (_, Some('c')) if k.alt && k.shift && !k.ctrl => {
                let next = match self.views.mix.cue {
                    None => Some(0),
                    Some(k) if (k as usize) + 1 < crate::cues::MAX_CUES => Some(k + 1),
                    Some(_) => None,
                };
                self.set_cue_view(next);
            }
            (_, Some('k')) if k.alt && !k.ctrl && !k.shift => self.next_clip_mark(true),
            (_, Some('k')) if k.alt && !k.ctrl && k.shift => self.next_clip_mark(false),
            (_, Some('l')) if k.ctrl && k.shift && !k.alt => {
                self.conn.send(&ToEngine::ShowMode { on: !st.show });
            }
            (_, Some('m')) if k.ctrl && !k.shift && !k.alt => {
                self.conn.send(&ToEngine::GoodMarker);
            }
            (_, Some('m')) if k.ctrl && k.alt => self.open_panel(PanelKind::Moments),
            (_, Some('l')) if plain => {
                let mut r = p.looping;
                r.on = !r.on;
                self.op(Op::SetLoop { range: r });
            }
            (_, Some('z')) if k.ctrl && k.alt => self.open_panel(PanelKind::History),
            // 1.6.0 ui
            (_, Some('a')) if k.ctrl && k.alt && !k.shift => self.open_assist(),
            // 1.6.1 mod
            (_, Some('w')) if k.ctrl && k.alt && !k.shift => {
                let track = self.selected_track().map(|t| t.id);
                self.open_panel(PanelKind::Mods { track });
            }
            (_, Some('o')) if k.ctrl && k.alt => self.open_panel(PanelKind::Versions),
            (_, Some('z')) if k.ctrl && k.shift => self.conn.send(&ToEngine::Redo),
            (_, Some('z')) if k.ctrl => self.conn.send(&ToEngine::Undo),
            (_, Some('y')) if k.ctrl => self.conn.send(&ToEngine::Redo),
            // 1.5.1 di
            (_, Some('s')) if k.ctrl && k.alt && !k.shift => {
                let track = self
                    .selected_track()
                    .filter(|t| t.kind == TrackKind::Audio)
                    .map(|t| t.id);
                self.open_panel(PanelKind::Soundcheck { track });
            }
            (_, Some('s')) if k.ctrl && k.shift => self.open_panel(PanelKind::Project),
            (_, Some('s')) if k.ctrl => self.conn.send(&ToEngine::Save),
            // 1.12.1 quit
            (_, Some('q')) if k.ctrl && !k.alt && !k.shift => self.request_quit(),
            (_, Some('s')) if k.alt => {
                if let Some(t) = self.selected_track() {
                    self.op(Op::SetTrack {
                        id: t.id,
                        field: TrackField::Solo(!t.solo),
                    });
                }
            }
            (_, Some('m')) if plain => {
                if let Some(t) = self.selected_track() {
                    self.op(Op::SetTrack {
                        id: t.id,
                        field: TrackField::Mute(!t.mute),
                    });
                }
            }
            (_, Some('e')) if k.ctrl => self.open_panel(PanelKind::Export),
            (_, Some('o')) if k.ctrl => self.open_panel(PanelKind::Project),
            (_, Some('n')) if plain => self.open_panel(PanelKind::NewTrack),
            (_, Some('t')) if k.ctrl => self.open_panel(PanelKind::NewTrack),
            // 1.6.2 folders: a new folder, hide, show all, TRACKS.
            // 1.6.5 tracks: the picked tracks go in together.
            (_, Some('g')) if k.ctrl && k.shift && !k.alt && self.ui.tracks.len() > 1 => {
                let ids = super::folders_ui::roots(&p, &self.ui.tracks);
                let n = ids.len();
                self.op(Op::NewFolder {
                    ids,
                    name: "FOLDER".into(),
                    index: None,
                });
                self.say(&format!("A new folder holds the {n} tracks"), false);
            }
            (_, Some('g')) if k.ctrl && k.shift && !k.alt => {
                match self.ui.track.and_then(|id| p.track(id)) {
                    Some(t) => {
                        let ids = super::trackmenu::folder_members(&p, t);
                        let name = super::widgets::track_name(t);
                        self.op(Op::NewFolder {
                            ids,
                            name: "FOLDER".into(),
                            index: None,
                        });
                        self.say(&format!("{name} is in a new folder"), false);
                    }
                    None => {
                        self.op(Op::NewFolder {
                            ids: Vec::new(),
                            name: "FOLDER".into(),
                            index: None,
                        });
                        self.say("A new empty folder: drag tracks onto it", false);
                    }
                }
            }
            (_, Some('h')) if k.ctrl && !k.alt && !k.shift => {
                match self.ui.track.and_then(|id| p.track(id)) {
                    Some(t) => {
                        let name = super::widgets::track_name(t);
                        let op = super::folders_ui::hide(
                            t,
                            crate::model::HIDE_RECORD | crate::model::HIDE_MIX,
                            true,
                        );
                        // The selection moves on to a track still shown.
                        let next = super::folders_ui::next_shown(&p, t.id);
                        self.op(op);
                        if self.ui.track != next {
                            self.ui.track = next;
                            self.conn.send(&ToEngine::Select { track: next });
                        }
                        self.say(
                            &format!("{name} hidden (it still plays): Ctrl+Shift+H shows it again"),
                            false,
                        );
                    }
                    None => self.say("Select a track to hide it", false),
                }
            }
            (_, Some('h')) if k.ctrl && k.shift && !k.alt => {
                match super::folders_ui::show_all(&p) {
                    Some(op) => {
                        let n = p.hidden_count();
                        self.op(op);
                        self.say(&format!("{n} hidden tracks shown again"), false);
                    }
                    None => self.say("No track is hidden", false),
                }
            }
            (_, Some('h')) if k.ctrl && k.alt && !k.shift => self.open_panel(PanelKind::Tracks),
            // 1.12.0 bass-follow
            (_, Some('b')) if k.ctrl && k.alt && !k.shift => {
                super::cliptools::bassfollow::request(self.ui.track, None);
                self.act(vec![Action::Redraw]);
            }
            (_, Some('b')) if k.ctrl => {
                let n = p.tracks.iter().filter(|t| t.kind == TrackKind::Bus).count() + 1;
                self.op(Op::AddTrack {
                    kind: TrackKind::Bus,
                    name: format!("BUS {n}"),
                    plugin: None,
                    index: None,
                });
            }
            (_, Some('d')) if k.ctrl && k.shift => {
                if let Some(v) = v.or(self.main_view) {
                    self.detach(v);
                }
            }
            // REAPER's W: to the start (like Home).
            (_, Some('w')) if plain && !k.shift => self.transport(TransportCmd::Start),
            (_, Some('f')) if plain && !k.shift => self.plugin_window(),
            (_, Some('f')) if plain && k.shift => {
                if let Some(t) = self.selected_track() {
                    self.open_panel(PanelKind::Chain { track: t.id });
                } else {
                    self.say("select a track first", false);
                }
            }
            (Some(Key::Left), _) | (Some(Key::Right), _) if k.ctrl && !k.alt && !k.shift => {
                self.step_preset(if k.key == Some(Key::Left) { -1 } else { 1 })
            }
            (_, Some(',')) if !k.ctrl => self.transport(TransportCmd::Nudge { by: -1.0 }),
            (_, Some('.')) if !k.ctrl => self.transport(TransportCmd::Nudge { by: 1.0 }),
            _ => return,
        }
        self.slots[0].full = true;
    }

    // 1.16 feel
    /// Open the FEEL chooser (on `track`'s row), or close it.
    fn open_feel(&mut self, track: Option<u32>) {
        if self.feel_ui.is_some() && track.is_none() {
            self.feel_ui = None;
        } else {
            let p = &self.conn.st.project;
            self.feel_ui = Some((
                super::feelui::FeelPanel::open(p, track, self.feel_b),
                self.conn.st.version,
            ));
        }
        self.all_full();
    }

    /// The FEEL chooser follows the project while FEEL runs (undo, an
    /// edit elsewhere).
    fn follow_feel(&mut self) {
        let v = self.conn.st.version;
        if let Some((f, at)) = self.feel_ui.as_mut() {
            if *at != v {
                *at = v;
                if f.running || self.conn.st.project.feel.as_ref().is_some_and(|x| x.on) {
                    f.refresh(&self.conn.st.project);
                }
            }
        }
    }

    fn op(&mut self, op: Op) {
        // 1.19 editx: LOCK refuses edits of locked clips and tracks; a
        // saved view takes the layout along.
        if self.lock_refused(&op) {
            return;
        }
        let op = self.with_layout(op);
        self.no_inputs_hint(&op);
        self.conn.send(&ToEngine::Op { op });
    }

    /// 1.6.4 devices: arming an audio track or picking its IN on a device
    /// without inputs says what to do.
    fn no_inputs_hint(&mut self, op: &Op) {
        fn wants_input(op: &Op) -> Option<u32> {
            match op {
                Op::SetTrack {
                    id,
                    field: TrackField::Arm(true),
                } => Some(*id),
                Op::SetTrack {
                    id,
                    field: TrackField::Input(i),
                } if !i.audio.is_empty() => Some(*id),
                Op::Batch { ops } => ops.iter().find_map(wants_input),
                _ => None,
            }
        }
        let Some(id) = wants_input(op) else {
            return;
        };
        let audio = self
            .conn
            .st
            .project
            .track(id)
            .is_some_and(|t| t.kind == TrackKind::Audio);
        let none = matches!(&self.conn.st.devices, Some((_, Some(c), _)) if c.inputs == 0);
        if audio && none {
            self.say(crate::devices::NO_INPUTS_HINT, true);
        }
    }

    /// F: open or close the selected track's instrument (its first effect
    /// on an audio track or a bus).
    fn plugin_window(&mut self) {
        let Some(t) = self.selected_track() else {
            return self.say("select a track first", false);
        };
        match super::presets::track_slot(&t) {
            Some(s) => self.send_engine(ToEngine::OpenEditor {
                slot: s.id,
                toggle: true,
            }),
            None => self.say(
                &format!("{} has no plugins (Shift+F adds one)", t.name),
                false,
            ),
        }
    }

    /// Ctrl+Left/Right: the previous or next preset of the selected
    /// track's instrument.
    fn step_preset(&mut self, d: i32) {
        let Some(t) = self.selected_track() else {
            return self.say("select a track first", false);
        };
        let Some(slot) = super::presets::track_slot(&t).cloned() else {
            return self.say(&format!("{} has no plugins", t.name), false);
        };
        match super::presets::step_msg(&slot, d) {
            Some((m, name)) => {
                self.conn.send(&m);
                self.say(&format!("{}: {name}", t.name), false);
            }
            None => self.say("this plugin has no presets", false),
        }
    }

    /// 1.6.0 ui: Ctrl+Alt+A: the ASSIST panel, or Settings > ASSIST while
    /// it is off.
    fn open_assist(&mut self) {
        if self.panels.assist.enabled() {
            let dir = self.conn.st.dir.clone();
            self.panels.assist.load_lists(Some(&dir));
            if self.panels.assist.settings.active() {
                // The engine's cards of this project.
                self.conn.send(&ToEngine::Assist {
                    cmd: crate::assist::wire::AssistCmd::Cards,
                });
            }
            self.open_panel(PanelKind::Assist);
        } else {
            self.open_panel(PanelKind::Settings);
            self.panels.show_assist_tab();
            self.say("ASSIST is off: turn it on here", false);
        }
    }

    // ------------------------------------------------------------ 1.11.0 tools

    /// The commands there are now (COMMANDS) or the TOOLS menu's rows.
    fn all_cmds(&self) -> Vec<super::cmds::Cmd> {
        let ctx = ctx!(self);
        let h = super::cmds::Here {
            ctx: &ctx,
            can_undo: self.conn.st.can_undo,
            can_redo: self.conn.st.can_redo,
        };
        super::cmds::all(&h)
    }

    /// TOOLS opened (or closed): under its button; `keys`: the first kind
    /// highlighted (F10), so the arrows go on from there.
    fn toggle_tools_menu(&mut self, keys: bool) {
        self.slots[0].full = true;
        if self.tools_menu.take().is_some() {
            return;
        }
        let size = self
            .d
            .win(self.main_id())
            .map(|w| w.size())
            .unwrap_or_default();
        let rows = {
            let ctx = ctx!(self);
            let h = super::cmds::Here {
                ctx: &ctx,
                can_undo: self.conn.st.can_undo,
                can_redo: self.conn.st.can_redo,
            };
            super::cmds::tools_rows(&h)
        };
        let l = top_layout(size.0);
        let room = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
        super::menu::set_room(Some(room));
        let mut m = super::menu::Menu::open(rows, l.tools.x, TOP - 1.0, room);
        if keys {
            let _ = m.key(&KeyEvent {
                key: Some(Key::Down),
                ..Default::default()
            });
        }
        self.perf.pin = false;
        self.click_pop.open = false;
        self.help = false;
        self.tools_menu = Some(m);
    }

    fn tools_menu_key(&mut self, k: &KeyEvent) {
        use super::menu::Out;
        self.slots[0].full = true;
        let Some(mut m) = self.tools_menu.take() else {
            return;
        };
        // F10 again closes it.
        if k.sym == F1 + 9 && !k.ctrl && !k.alt && !k.shift {
            return;
        }
        match m.key(k) {
            Out::Keep => self.tools_menu = Some(m),
            Out::Close => {}
            Out::Pick(r) => self.run_cmd(r),
        }
    }

    /// The mouse while TOOLS is open: true when the menu took it (a press
    /// outside closes it and goes no further).
    fn tools_menu_mouse(&mut self, m: &Mouse, size: (f32, f32)) -> bool {
        use super::menu::Out;
        let Some(mut menu) = self.tools_menu.take() else {
            return false;
        };
        match m.ev {
            MouseEv::Down { .. } => {
                self.slots[0].full = true;
                let on_button =
                    m.y < TOP && top_hit(&top_layout(size.0), m.x, m.y) == Some(TopHit::Tools);
                if on_button || !menu.contains(m.x, m.y) {
                    return true;
                }
                match menu.click(m.x, m.y) {
                    Out::Keep => self.tools_menu = Some(menu),
                    Out::Close => {}
                    Out::Pick(r) => self.run_cmd(r),
                }
                true
            }
            MouseEv::Move => {
                if menu.hover_at(m.x, m.y) {
                    self.slots[0].full = true;
                }
                let over = menu.contains(m.x, m.y);
                self.tools_menu = Some(menu);
                over
            }
            MouseEv::Wheel { dy, .. } => {
                if menu.wheel(m.x, m.y, dy) {
                    self.slots[0].full = true;
                }
                let over = menu.contains(m.x, m.y);
                self.tools_menu = Some(menu);
                over
            }
            _ => {
                self.tools_menu = Some(menu);
                true
            }
        }
    }

    /// COMMANDS: the search field over every action.
    // 1.12.1 quit
    /// A close request (Super+Q, the close button, Ctrl+Q, PROJECT >
    /// QUIT): quits at once when nothing would be lost, else opens the
    /// dialog; while it is open another request does nothing.
    fn request_quit(&mut self) {
        use super::quitask::{request, Request};
        if !self.conn.connected() {
            self.quit = true;
            return;
        }
        let st = &self.conn.st;
        match request(
            self.quit_ask.is_some(),
            st.dirty,
            &st.status,
            &st.project.name,
        ) {
            Request::QuitNow => {
                self.conn.send(&ToEngine::Quit { save: false });
                self.quit = true;
            }
            Request::Opened(q) => {
                self.cmdpal = None;
                self.tools_menu = None;
                self.help = false;
                self.click_pop.open = false;
                self.perf.pin = false;
                self.quit_ask = Some(q);
                self.all_full();
            }
            Request::AlreadyOpen => {
                self.say("Quit: choose in the dialog (Esc cancels)", false);
            }
        }
    }

    // 1.20 free time
    /// FREE TIME RECORDING on (the selected track guides) or off.
    fn free_time_toggle(&mut self) {
        let (op, say) = crate::recmode::free_time_op(&self.conn.st.project, self.ui.track);
        self.op(op);
        self.say(&say, false);
    }

    // 1.20 recover
    /// What a key or a click in RECOVER n TAKES did.
    fn recover_out(&mut self, q: super::recover::RecoverAsk, o: super::recover::Out) {
        match o {
            super::recover::Out::Keep => self.recover_ask = Some(q),
            super::recover::Out::Done(m) => self.conn.send(&m),
        }
        self.all_full();
    }

    /// What a key or a click in the quit dialog did.
    fn quit_out(&mut self, q: super::quitask::QuitAsk, o: super::quitask::Out) {
        use super::quitask::{Choice, Out};
        match o {
            Out::Keep => self.quit_ask = Some(q),
            Out::Pick(Choice::Cancel) => self.say("Quit cancelled", false),
            Out::Pick(c) => {
                if let Some(m) = c.message() {
                    eprintln!("nirudaw: quit: {}", c.label());
                    self.conn.send(&m);
                    self.quit = true;
                }
            }
        }
        self.all_full();
    }

    fn open_palette(&mut self) {
        let cmds = self.all_cmds();
        self.tools_menu = None;
        self.perf.pin = false;
        self.click_pop.open = false;
        self.help = false;
        self.cmdpal = Some(super::cmdpal::CmdPalette::new(cmds, &self.cfg.recent_cmds));
        self.slots[0].full = true;
    }

    fn cmdpal_out(&mut self, p: super::cmdpal::CmdPalette, o: super::cmdpal::Out) {
        use super::cmdpal::Out;
        match o {
            Out::Keep => self.cmdpal = Some(p),
            // 1.19 editx: a step for an action chain.
            Out::Run(c) if self.ex.pick.is_some() => self.picked_step(c.id, &c.label),
            Out::Close if self.ex.pick.is_some() => {
                self.ex.pick = None;
                self.open_panel(PanelKind::Settings);
            }
            Out::Close => {}
            Out::Run(c) => self.run_cmd(c.run),
            Out::Why(w) => {
                self.say(&w, true);
                self.cmdpal = Some(p);
            }
        }
        self.slots[0].full = true;
    }

    fn cmdpal_key(&mut self, k: &KeyEvent) {
        if let Some(mut p) = self.cmdpal.take() {
            let o = p.key(k);
            self.cmdpal_out(p, o);
        }
    }

    fn cmdpal_mouse(&mut self, m: &Mouse) {
        if let Some(mut p) = self.cmdpal.take() {
            let before = p.hover();
            let o = p.mouse(m);
            let moved = matches!(m.ev, MouseEv::Move) && p.hover() == before;
            self.cmdpal_out(p, o);
            if moved {
                // Nothing changed under a plain move.
                self.slots[0].full = false;
            }
        }
    }

    /// Run a command of TOOLS or COMMANDS (and keep it among the recently
    /// used).
    fn run_cmd(&mut self, r: super::cmds::Run) {
        use super::cmds::{AppCmd, Run};
        super::cmds::remember(&mut self.cfg.recent_cmds, &super::cmds::run_id(&r), 12);
        let _ = self.cfg.save();
        match r {
            Run::Key(id) => self.run_key_action(id),
            Run::Open(kind) => self.open_panel(kind),
            Run::App(AppCmd::ClickMenu) => {
                self.click_pop.open = true;
                self.perf.pin = false;
            }
            Run::App(AppCmd::Tempo) => self.top_mouse(
                TopHit::Tempo,
                &Mouse {
                    ev: MouseEv::Down {
                        button: 1,
                        double: false,
                    },
                    x: 0.0,
                    y: 0.0,
                    mods: Default::default(),
                },
            ),
            Run::App(AppCmd::Meter) => self.top_mouse(
                TopHit::Meter,
                &Mouse {
                    ev: MouseEv::Down {
                        button: 1,
                        double: false,
                    },
                    x: 0.0,
                    y: 0.0,
                    mods: Default::default(),
                },
            ),
            Run::App(AppCmd::IoSettings) => {
                super::panels::settings_tab(super::panels::IO_TAB);
                self.open_panel(PanelKind::Settings);
            }
            // 1.11.0 merge: the other 1.11.0 features, through their own
            // hooks (the same code as their buttons).
            Run::App(AppCmd::SaveTemplate) => {
                super::panels::save_template_next();
                self.open_panel(PanelKind::Project);
            }
            // 1.17 rate
            Run::App(AppCmd::FixRate) => {
                self.conn.send(&ToEngine::FixRate);
                self.say("FIX RATE: the sound card to the project's rate ...", false);
            }
            Run::App(AppCmd::RaiseBuffer) => match self.conn.st.status.raise_buffer {
                0 => self.say(
                    "No buffer advice now: it comes after dropouts from the device",
                    false,
                ),
                buffer => {
                    self.conn.send(&ToEngine::RaiseBuffer { buffer });
                    self.perf.hide();
                    self.say(&format!("Buffer {buffer} for this device ..."), false);
                }
            },
            // 1.17 drums and mix
            Run::App(AppCmd::BakeAllDrums) => {
                self.conn.send(&ToEngine::BakeDrums { fx: true });
                self.say("Baking all drums to audio ...", false);
            }
            Run::App(AppCmd::UnbakeAll) => self.conn.send(&ToEngine::UnbakeAll),
            Run::App(AppCmd::GainStage) => {
                let mut out = Vec::new();
                super::mix::gain_stage(&self.conn.st.project, &mut out);
                self.act(out);
            }
            Run::App(AppCmd::ExportVersions) => {
                super::panels::open_on_versions();
                self.open_panel(PanelKind::Export);
            }
            // 1.19 editx
            Run::App(AppCmd::Chain(i)) => self.run_chain(i as usize),
            Run::App(AppCmd::Note(tab, id)) => {
                let mut out = Vec::new();
                match tab {
                    1 => out.push(Action::SelectTrack(Some(id))),
                    2 => out.push(Action::SelectClips(vec![id])),
                    _ => {}
                }
                self.act(out);
                self.open_panel(PanelKind::Notes { tab });
            }
            // 1.12.0 auto
            Run::App(AppCmd::LaneLastTouched) => {
                self.conn.send(&ToEngine::LaneLastTouched);
                self.record_shown();
            }
            Run::App(AppCmd::CpuBuffer) => {
                self.perf.pin = true;
                self.perf.hide();
            }
            // 1.20 free time
            Run::App(AppCmd::FreeTime) => self.free_time_toggle(),
            Run::App(AppCmd::Export(at)) => {
                use super::cmds::ExportAt;
                use super::panels::ExportRng;
                match at {
                    ExportAt::Selection => super::panels::open_on(ExportRng::Selection),
                    ExportAt::Songs => super::panels::open_on(ExportRng::Songs),
                    ExportAt::Parts => super::panels::open_on(ExportRng::Parts),
                    ExportAt::Bundle(_) => {}
                }
                self.open_panel(PanelKind::Export);
                if let ExportAt::Bundle(b) = at {
                    let mut out = Vec::new();
                    self.panels.export_bundle(b, &mut out);
                    self.panel_out(out);
                }
            }
            Run::Clip(a) => {
                self.record_shown();
                let mut out = Vec::new();
                {
                    let ctx = ctx!(self);
                    self.views.record.pick_clip_act(a, &ctx, &mut out);
                }
                let out = self.with_ripple(out);
                self.act(out);
            }
            Run::Track(it) => {
                self.record_shown();
                let mut out = Vec::new();
                {
                    let ctx = ctx!(self);
                    self.views.record.pick_track_item(it, &ctx, &mut out);
                }
                self.act(out);
            }
        }
        self.all_full();
    }

    /// Record in sight (the main window or its own) for a clip or track
    /// menu row.
    fn record_shown(&mut self) {
        let split = self.split_on() && self.main_view == Some(ViewId::Record);
        if self.detached(ViewId::Record).is_none()
            && self.main_view != Some(ViewId::Record)
            && !split
        {
            self.show(ViewId::Record);
        }
        self.ui.view = ViewId::Record;
    }

    /// A keymap action run by its default key, in the view it works in
    /// (shown first when it is not in sight), as a learned controller
    /// does it.
    fn run_key_action(&mut self, id: &'static str) {
        use super::keymap::Scope;
        let Some(d) = super::keymap::find(id) else {
            return;
        };
        let Some(k) = super::keymap::Keymap::press(id) else {
            return;
        };
        let mut win = self.main_id();
        if let Scope::View(v) = d.scope {
            if let Some(w) = self.detached(v) {
                win = w;
            } else {
                let in_split = self.split_on()
                    && matches!(v, ViewId::Record | ViewId::Edit)
                    && matches!(self.main_view, Some(ViewId::Record | ViewId::Edit));
                if self.main_view != Some(v) && !in_split {
                    self.show(v);
                }
                self.ui.view = v;
            }
        }
        self.raw_key = true;
        self.key(win, k);
        self.raw_key = false;
    }

    /// Every track that `on` holds for gets `field` (one undo step), and
    /// the status line says how many.
    fn all_tracks_off(
        &mut self,
        on: impl Fn(&crate::model::Track) -> bool,
        field: TrackField,
        was: &str,
        now: &str,
    ) {
        let ops: Vec<Op> = self
            .conn
            .st
            .project
            .tracks
            .iter()
            .filter(|t| on(t))
            .map(|t| Op::SetTrack {
                id: t.id,
                field: field.clone(),
            })
            .collect();
        let n = ops.len();
        if n == 0 {
            self.say(&format!("No track is {was}"), false);
            return;
        }
        self.op(Op::Batch { ops });
        self.say(&format!("{n} track(s) {now}"), false);
    }

    fn open_panel(&mut self, kind: PanelKind) {
        // 1.11.0 export: SELECTION is Record's time selection.
        if matches!(kind, PanelKind::Export) {
            let st = &self.conn.st;
            let sel = self.views.record.time_selection(&st.project, &st.tm);
            self.panels.set_export_selection(sel);
        }
        for m in self.panels.show(kind, false) {
            self.conn.send(&m);
        }
        self.slots[0].full = true;
    }

    /// Show a view in the main window (or raise its own window).
    fn show(&mut self, v: ViewId) {
        if let Some(id) = self.detached(v) {
            self.d.raise(id);
            return;
        }
        if v == ViewId::Edit && self.split_on() {
            // F2 in the split makes the editor the whole window.
            self.split = false;
        }
        let old = self.main_view;
        if old == Some(v) {
            return;
        }
        if v == ViewId::Edit && self.ui.edit_clip.is_none() {
            let st = &self.conn.st;
            self.ui.edit_clip = pick_clip(&st.project, &st.tm, &self.ui, st.status.beat);
        }
        let mut out = Vec::new();
        {
            let ctx = ctx!(self);
            if let Some(o) = old {
                self.views.get(o).shown(false, &ctx, &mut out);
            }
            self.views.get(v).shown(true, &ctx, &mut out);
        }
        self.main_view = Some(v);
        self.ui.view = v;
        // A note about the last view does not follow to the next one (an
        // error stays its time); what the new view says shows.
        if !self.conn.st.message.as_ref().is_some_and(|m| m.1) {
            self.msg_at = None;
        }
        self.act(out);
        self.all_full();
    }

    fn mouse(&mut self, win: u32, m: Mouse) {
        // 1.19 mix: Alt on a picked track's control moves it alone.
        if matches!(
            m.ev,
            MouseEv::Down { .. } | MouseEv::Wheel { .. } | MouseEv::Smooth { .. }
        ) {
            self.alt_held = m.mods.alt;
        }
        // 1.11.0 nav: smooth scrolling (a touchpad): a view that scrolls
        // smoothly takes it as it is; everything else (panels, the top
        // bar, knobs, menus) gets whole wheel clicks.
        if let MouseEv::Smooth { dx, dy } = m.ev {
            if self.smooth_to_view(win, &m) {
                self.smooth_clicks.clear();
                return;
            }
            for (dx, dy) in self.smooth_clicks.feed(dx, dy) {
                self.mouse(
                    win,
                    Mouse {
                        ev: MouseEv::Wheel { dx, dy },
                        ..m
                    },
                );
            }
            return;
        }
        let Some(slot) = self.slots.iter().position(|s| s.id == win) else {
            return;
        };
        let Some(size) = self.d.win(win).map(|w| w.size()) else {
            return;
        };
        let kind = self.slots[slot].kind;
        super::menu::set_room(Some(menu_room(kind, size)));
        // 1.16 feel: the FEEL chooser takes the main window's mouse.
        if kind == Kind::Main && self.quit_ask.is_none() && self.feel_ui.is_some() {
            if let Some((mut f, v)) = self.feel_ui.take() {
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                let in_top = m.y < TOP;
                if !in_top {
                    let (out, close) = f.mouse(&m, area, &self.conn.st.project);
                    self.feel_b = f.b;
                    let redraw = !out.is_empty();
                    if !close {
                        self.feel_ui = Some((f, v));
                    }
                    self.act(out);
                    if redraw || close {
                        self.slots[0].full = true;
                    }
                    return;
                }
                // The top bar stays usable (play, stop) under it.
                self.feel_ui = Some((f, v));
            }
        }
        // 1.20 recover: RECOVER n TAKES takes the main window's mouse.
        if kind == Kind::Main && self.quit_ask.is_none() && self.recover_ask.is_some() {
            if let Some(mut q) = self.recover_ask.take() {
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                let before = q.hover;
                let o = q.mouse(&m, area);
                let moved = matches!(m.ev, MouseEv::Move) && q.hover == before;
                self.recover_out(q, o);
                if moved {
                    self.slots[0].full = false;
                }
            }
            return;
        }
        // 1.12.1 quit: the dialog takes the main window's mouse.
        if kind == Kind::Main && self.quit_ask.is_some() {
            if let Some(mut q) = self.quit_ask.take() {
                let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
                let before = q.hover;
                let o = q.mouse(&m, area);
                let moved = matches!(m.ev, MouseEv::Move) && q.hover == before;
                self.quit_out(q, o);
                if moved {
                    self.slots[0].full = false;
                }
            }
            return;
        }
        if kind == Kind::Main && self.tools.is_some() {
            let area = R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0));
            let done = {
                let ctx = ctx!(self);
                self.tools.as_mut().and_then(|d| d.mouse(&m, area, &ctx))
            };
            let sends = match (&done, self.tools.as_mut()) {
                (Some(_), Some(d)) => d.stop(),
                (None, Some(d)) => d.take_sends(),
                _ => Vec::new(),
            };
            if !sends.is_empty() {
                self.act(sends);
            }
            if let Some(out) = done {
                self.tools = None;
                self.act(out);
            }
            if !matches!(m.ev, MouseEv::Move) || self.tools.is_some() {
                self.slots[slot].full = true;
            }
            return;
        }
        if self.help && matches!(m.ev, MouseEv::Down { .. }) {
            self.help = false;
            self.all_full();
            return;
        }
        // 1.11.0 tools: COMMANDS and the TOOLS menu over the views.
        if kind == Kind::Main && self.cmdpal.is_some() {
            self.cmdpal_mouse(&m);
            return;
        }
        if kind == Kind::Main && self.tools_menu.is_some() && self.tools_menu_mouse(&m, size) {
            return;
        }
        match m.ev {
            // 1.6.2 folders: the HIDDEN chip opens the TRACKS panel.
            MouseEv::Down { .. }
                if kind == Kind::Main
                    && !self.panels.modal()
                    && m.y >= size.1 - STATUS
                    && self
                        .chip_hits
                        .iter()
                        .any(|(r, t)| t.starts_with("HIDDEN") && r.contains(m.x, m.y)) =>
            {
                self.open_panel(PanelKind::Tracks);
            }
            // 1.17 session and drums: a step of the SESSION line (right
            // click: done by hand), FIT TO KIT? (right click: not now).
            MouseEv::Down { button, .. }
                if kind == Kind::Main
                    && !self.panels.modal()
                    && m.y >= size.1 - STATUS
                    && self.chip_hits.iter().any(|(r, t)| {
                        (t.starts_with(super::sessionline::PREFIX) || t.starts_with(KIT_CHIP))
                            && r.contains(m.x, m.y)
                    }) =>
            {
                let hit = self
                    .chip_hits
                    .iter()
                    .find(|(r, t)| {
                        (t.starts_with(super::sessionline::PREFIX) || t.starts_with(KIT_CHIP))
                            && r.contains(m.x, m.y)
                    })
                    .map(|(_, t)| t.clone())
                    .unwrap_or_default();
                if hit.starts_with(KIT_CHIP) {
                    match (button, self.conn.st.kit_notice.take()) {
                        (1, Some((track, _, from))) => {
                            self.conn.send(&ToEngine::FitToKit { track, from });
                        }
                        (_, Some(_)) => {
                            self.say("FIT TO KIT: not now (the notes stay as they are)", false)
                        }
                        _ => {}
                    }
                } else if let Some(step) = hit
                    .strip_prefix(super::sessionline::PREFIX)
                    .and_then(crate::session::Step::from_key)
                {
                    let p = &self.conn.st.project;
                    let n = crate::session::left(p)
                        .iter()
                        .find(|(s, _)| *s == step)
                        .map_or(0, |(_, n)| *n);
                    if button == 3 {
                        let op = crate::session::mark_op(p, step, true);
                        self.act(vec![
                            Action::Op(op),
                            Action::Say(format!(
                                "SESSION: {} marked done for this project (Ctrl+Z undoes)",
                                step.word()
                            )),
                        ]);
                    } else {
                        let v = if step.in_mix() {
                            ViewId::Mix
                        } else {
                            ViewId::Record
                        };
                        self.show(v);
                        self.say(&step.say(n), false);
                    }
                }
                self.slots[0].full = true;
            }
            // 1.11.0 tools: the LOW LATENCY chip turns it off (its button
            // moved into TOOLS > RECORD).
            MouseEv::Down { .. }
                if kind == Kind::Main
                    && !self.panels.modal()
                    && m.y >= size.1 - STATUS
                    && self
                        .chip_hits
                        .iter()
                        .any(|(r, t)| t.starts_with("LOW LATENCY") && r.contains(m.x, m.y)) =>
            {
                self.conn.send(&ToEngine::LowLatency { on: false });
                self.say("Low latency off (Ctrl+Alt+L, TOOLS > RECORD)", false);
            }
            // 1.20 free time: the FREE TIME chip turns it off.
            MouseEv::Down { .. }
                if kind == Kind::Main
                    && !self.panels.modal()
                    && m.y >= size.1 - STATUS
                    && self.conn.st.project.click.free_time
                    && self
                        .chip_hits
                        .iter()
                        .any(|(r, t)| t.starts_with("FREE TIME REC") && r.contains(m.x, m.y)) =>
            {
                self.free_time_toggle();
            }
            MouseEv::Down { .. } => {
                let t = self.target_at(slot, size, m.x, m.y);
                if self.perf.pin && !matches!(t, Target::Top(TopHit::Cpu | TopHit::Pop)) {
                    self.perf.pin = false;
                    self.slots[0].full = true;
                }
                if self.click_pop.open
                    && !matches!(t, Target::Top(TopHit::Click | TopHit::ClickPop))
                {
                    self.click_pop.open = false;
                    self.slots[0].full = true;
                }
                self.capture = Some((win, t));
                self.send_mouse(win, t, &m, size);
            }
            MouseEv::Drag | MouseEv::Up { .. } => {
                let t = match self.capture {
                    Some((cw, t)) if cw == win => t,
                    _ => self.target_at(slot, size, m.x, m.y),
                };
                if matches!(m.ev, MouseEv::Up { .. }) {
                    self.capture = None;
                }
                self.send_mouse(win, t, &m, size);
            }
            MouseEv::Wheel { .. } | MouseEv::Move => {
                let t = self.target_at(slot, size, m.x, m.y);
                if kind == Kind::Main {
                    let h = match t {
                        Target::Top(h) => Some(h),
                        _ => None,
                    };
                    if h != self.hover {
                        self.hover = h;
                        self.slots[slot].full = true;
                    }
                    let ph = if h == Some(TopHit::Pop) {
                        self.perf.hit(self.perf_rect(size), m.x, m.y)
                    } else {
                        None
                    };
                    if ph != self.pop_hover {
                        self.pop_hover = ph;
                        self.slots[slot].full = true;
                    }
                    let ch = if h == Some(TopHit::ClickPop) {
                        self.click_pop.hit(self.click_rect(size), m.x, m.y)
                    } else {
                        None
                    };
                    if ch != self.click_hover {
                        self.click_hover = ch;
                        self.slots[slot].full = true;
                    }
                }
                self.send_mouse(win, t, &m, size);
            }
            // 1.11.0 nav: taken at the top (whole clicks come instead).
            MouseEv::Smooth { .. } => {}
            MouseEv::Leave => {
                if self.hover.take().is_some() {
                    self.slots[slot].full = true;
                }
                for (v, r) in self.regions(&self.slots[slot], size) {
                    let mut out = Vec::new();
                    {
                        let ctx = ctx!(self);
                        self.views.get(v).mouse(&m, r, &ctx, &mut out);
                    }
                    self.act(out);
                }
            }
        }
    }

    /// 1.11.0 nav: smooth scrolling over a view (no tool window, help
    /// card or panel over it): true when the view took it.
    fn smooth_to_view(&mut self, win: u32, m: &Mouse) -> bool {
        let Some(slot) = self.slots.iter().position(|s| s.id == win) else {
            return false;
        };
        let Some(size) = self.d.win(win).map(|w| w.size()) else {
            return false;
        };
        if self.help || (self.slots[slot].kind == Kind::Main && self.tools.is_some()) {
            return false;
        }
        let Target::View(v, r) = self.target_at(slot, size, m.x, m.y) else {
            return false;
        };
        let mut out = Vec::new();
        let taken = {
            let ctx = ctx!(self);
            self.views.get(v).mouse(m, r, &ctx, &mut out)
        };
        if taken || !out.is_empty() {
            self.slots[slot].full = true;
        }
        self.act(out);
        taken
    }

    fn target_at(&self, slot: usize, size: (f32, f32), x: f32, y: f32) -> Target {
        let s = &self.slots[slot];
        match s.kind {
            Kind::Main => {
                if self.panels.is_open() && self.panel_rect(size).contains(x, y) {
                    return Target::Panel;
                }
                if self.click_pop.open && self.click_rect(size).contains(x, y) {
                    return Target::Top(TopHit::ClickPop);
                }
                if self.perf_shown() && self.perf_rect(size).contains(x, y) {
                    return Target::Top(TopHit::Pop);
                }
                if y < TOP {
                    return top_hit(&top_layout(size.0), x, y)
                        .map(Target::Top)
                        .unwrap_or(Target::Nothing);
                }
                if let Some(d) = self.divider_rect(size) {
                    if d.contains(x, y) {
                        return Target::Divider(y);
                    }
                }
            }
            Kind::View(_) => {
                if y < DOCK {
                    return Target::Dock;
                }
            }
        }
        // 1.6.5 ui: a view's menu reaching over another view takes the
        // mouse there (the last drawn first).
        for (v, r, tops) in s.view_tops.iter().rev() {
            if tops.iter().any(|t| t.contains(x, y))
                && !r.contains(x, y)
                && self
                    .regions(s, size)
                    .iter()
                    .any(|(v2, r2)| v2 == v && r2 == r)
            {
                return Target::View(*v, *r);
            }
        }
        for (v, r) in self.regions(s, size) {
            if r.contains(x, y) {
                return Target::View(v, r);
            }
        }
        Target::Nothing
    }

    fn send_mouse(&mut self, win: u32, t: Target, m: &Mouse, size: (f32, f32)) {
        match t {
            Target::View(v, r) => {
                if let MouseEv::Down { .. } = m.ev {
                    if self.ui.view != v {
                        self.ui.view = v;
                        if let Some(s) = self.slots.iter_mut().find(|s| s.id == win) {
                            s.full = true;
                        }
                    }
                    // A click on the view closes a panel that is open.
                    if win == self.main_id() && self.panels.is_open() && !self.panels.modal() {
                        self.panels.close();
                        self.slots[0].full = true;
                    }
                }
                let mut out = Vec::new();
                {
                    let ctx = ctx!(self);
                    self.views.get(v).mouse(m, r, &ctx, &mut out);
                }
                if !out.is_empty() {
                    if let Some(s) = self.slots.iter_mut().find(|s| s.id == win) {
                        s.full = true;
                    }
                }
                // 1.19 editx: RIPPLE on Record's edits.
                if v == ViewId::Record {
                    out = self.with_ripple(out);
                }
                self.act(out);
            }
            Target::Panel => {
                let pr = self.panel_rect(size);
                let mut out = Vec::new();
                let taken = {
                    let ctx = ctx!(self);
                    self.panels.mouse(m, pr, &self.conn.st, &ctx, &mut out)
                };
                if taken || !out.is_empty() {
                    self.slots[0].full = true;
                }
                self.panel_out(out);
            }
            Target::Top(h) => self.top_mouse(h, m),
            Target::Divider(y0) => {
                if let MouseEv::Down { .. } = m.ev {
                    // The close mark at the right.
                    if m.x > size.0 - 30.0 {
                        self.split = false;
                        self.all_full();
                    } else if m.x > size.0 - 110.0 {
                        self.show(ViewId::Edit);
                    }
                } else if let MouseEv::Drag = m.ev {
                    let area_h = size.1 - TOP - STATUS;
                    let share = ((size.1 - STATUS - m.y) / area_h).clamp(0.2, 0.8);
                    let _ = y0;
                    self.cfg.split = Some(share);
                    self.all_full();
                } else if let MouseEv::Up { .. } = m.ev {
                    let _ = self.cfg.save();
                }
            }
            Target::Dock => {
                if let MouseEv::Down { .. } = m.ev {
                    if m.x > size.0 - 96.0 {
                        if let Some(Kind::View(v)) =
                            self.slots.iter().find(|s| s.id == win).map(|s| s.kind)
                        {
                            self.dock(v);
                        }
                    }
                }
            }
            Target::Nothing => {}
        }
    }

    fn top_mouse(&mut self, h: TopHit, m: &Mouse) {
        if h == TopHit::ClickPop {
            self.click_pop_mouse(m);
            return;
        }
        let p = self.conn.st.project.clone();
        let st = self.conn.st.status.clone();
        if let MouseEv::Wheel { dy, .. } = m.ev {
            if h == TopHit::Tempo && !p.free_time() {
                let mut t = p.time.clone();
                let i = t.tempo.iter().rposition(|x| x.beat <= st.beat).unwrap_or(0);
                if let Some(tp) = t.tempo.get_mut(i) {
                    let step = if m.mods.shift { 0.1 } else { 1.0 };
                    tp.bpm = ((tp.bpm + dy as f64 * step) * 10.0).round() / 10.0;
                    tp.bpm = tp.bpm.clamp(20.0, 300.0);
                }
                self.op(Op::Retime {
                    time: t,
                    step: true,
                });
            }
            return;
        }
        let MouseEv::Down { button, double } = m.ev else {
            return;
        };
        let _ = double;
        match h {
            TopHit::Tab(i) => self.show(ViewId::ALL[i]),
            TopHit::Arrow(i) => {
                let v = ViewId::ALL[i];
                if self.detached(v).is_some() {
                    self.dock(v);
                } else {
                    self.detach(v);
                }
            }
            TopHit::Back => self.transport(TransportCmd::Start),
            TopHit::Play => self.transport(if st.playing {
                TransportCmd::Stop
            } else {
                TransportCmd::Play
            }),
            TopHit::Stop => self.transport(if st.playing {
                TransportCmd::Stop
            } else {
                TransportCmd::Start
            }),
            TopHit::Rec => self.transport(if st.recording {
                TransportCmd::StopRecord
            } else {
                TransportCmd::Record
            }),
            TopHit::Loop => {
                let mut r = p.looping;
                r.on = !r.on;
                self.op(Op::SetLoop { range: r });
            }
            // 1.6.4 click: a right click opens the CLICK menu.
            TopHit::Click if button == 3 => {
                self.click_pop.open = !self.click_pop.open;
                self.perf.pin = false;
            }
            TopHit::Click => {
                let mut c = p.click.clone();
                c.on = !c.on;
                self.op(Op::SetClick { click: c });
            }
            TopHit::Tools => self.toggle_tools_menu(false),
            TopHit::RecMode => self.rec_mode_cycle(button == 3),
            // 1.16 feel: the chooser; a right click is A/B while it runs.
            TopHit::Feel if button == 3 && p.feel.as_ref().is_some_and(|f| f.on) => {
                self.feel_b = !self.feel_b;
                if let Some((f, _)) = self.feel_ui.as_mut() {
                    f.b = self.feel_b;
                }
                self.conn.send(&ToEngine::FeelAb { b: self.feel_b });
            }
            TopHit::Feel => self.open_feel(None),
            // In the punch modes the two cells are the punch's pre-roll
            // and post-roll; from the cursor the count-in and PRE (the
            // song plays in the count-in).
            TopHit::Count | TopHit::Pre if crate::recmode::mode(&p).punches() => {
                let mut c = p.click.clone();
                let back = button == 3;
                if h == TopHit::Count {
                    c.punch_pre = crate::recmode::step_pre(c.punch_pre, back);
                } else {
                    c.punch_post = crate::recmode::step_post(c.punch_post, back);
                }
                self.op(Op::SetClick { click: c });
            }
            TopHit::Pre => self.toggle_pre_roll(),
            TopHit::Count => {
                let mut c = p.click.clone();
                c.count_in = if button == 3 {
                    (c.count_in + 2) % 3
                } else {
                    (c.count_in + 1) % 3
                };
                self.op(Op::SetClick { click: c });
            }
            // 1.5.1 clock: the position opens GO TO; its second line swaps
            // which unit is large.
            TopHit::Lcd => self.open_goto(),
            TopHit::LcdAlt if p.free_time() => {
                self.say("free time: the counter shows minutes and seconds", false)
            }
            TopHit::LcdAlt => {
                self.cfg.lcd_time = !self.cfg.lcd_time;
                let _ = self.cfg.save();
            }
            TopHit::Tempo if !p.free_time() => {
                let bpm = self.conn.st.tm.bpm_at(st.beat);
                let mut e =
                    TextEdit::new(&format!("{}", (bpm * 100.0).round() / 100.0)).with_max_len(7);
                e.select_all();
                self.top_edit = Some((TopField::Tempo, e));
            }
            TopHit::Meter if !p.free_time() => {
                let (n, d) = self.conn.st.tm.meter_at(st.beat);
                let mut e = TextEdit::new(&format!("{n}/{d}")).with_max_len(5);
                e.select_all();
                self.top_edit = Some((TopField::Meter, e));
            }
            TopHit::Tempo | TopHit::Meter => self.say(
                "free time: no tempo or meter (Settings > Time to change)",
                false,
            ),
            TopHit::Project => self.open_panel(PanelKind::Project),
            // 1.6.5 io
            TopHit::Device => {
                super::panels::settings_tab(super::panels::IO_TAB);
                self.open_panel(PanelKind::Settings);
            }
            TopHit::Gear => self.open_panel(PanelKind::Settings),
            TopHit::Cpu => {
                self.perf.pin = !self.perf.pin;
                self.perf.hide();
            }
            TopHit::Pop => {
                let size = self
                    .d
                    .win(self.main_id())
                    .map(|w| w.size())
                    .unwrap_or_default();
                match self.perf.hit(self.perf_rect(size), m.x, m.y) {
                    Some(super::perfpop::PopHit::Reset) => {
                        self.conn.send(&ToEngine::ResetXruns);
                        self.perf.hide();
                        self.say("Xruns counted from zero again", false);
                    }
                    Some(super::perfpop::PopHit::Settings) => {
                        self.perf.pin = false;
                        self.open_panel(PanelKind::Settings);
                    }
                    // 1.11.0 proj
                    Some(super::perfpop::PopHit::Raise(buffer)) => {
                        self.conn.send(&ToEngine::RaiseBuffer { buffer });
                        self.perf.hide();
                        self.say(&format!("Buffer {buffer} for this device ..."), false);
                    }
                    _ => {}
                }
            }
            // Right click: the undo history.
            TopHit::Undo | TopHit::Redo if button == 3 => self.open_panel(PanelKind::History),
            TopHit::ClickPop => {}
            TopHit::Undo => self.conn.send(&ToEngine::Undo),
            TopHit::Redo => self.conn.send(&ToEngine::Redo),
        }
        self.slots[0].full = true;
    }

    fn top_key(&mut self, k: &KeyEvent) {
        let Some((f, mut e)) = self.top_edit.take() else {
            return;
        };
        match k.key {
            Some(Key::Escape) => return,
            // 1.5.1 clock: GO TO; a wrong entry says why and stays open.
            Some(Key::Enter) | Some(Key::Tab) if f == TopField::GoTo => {
                match super::clock::parse_goto(e.text(), &self.conn.st.tm) {
                    Ok(beat) => {
                        self.transport(TransportCmd::Locate { beat });
                        self.ui.goto = (self.ui.goto.0 + 1, beat);
                        self.all_full();
                        let tm = &self.conn.st.tm;
                        let at = if tm.free {
                            super::clock::time(tm, beat)
                        } else {
                            format!(
                                "bar {}  ·  {}",
                                super::clock::bbt(tm, beat),
                                super::clock::time(tm, beat)
                            )
                        };
                        self.say(&format!("went to {at}"), false);
                        return;
                    }
                    Err(m) => self.say(&m, true),
                }
            }
            Some(Key::Enter) | Some(Key::Tab) => {
                let p = &self.conn.st.project;
                let beat = self.conn.st.status.beat;
                let mut t = p.time.clone();
                match f {
                    TopField::Tempo => match e.text().trim().replace(',', ".").parse::<f64>() {
                        Ok(bpm) if (20.0..=300.0).contains(&bpm) => {
                            type_tempo(&mut t, p.sample_rate, beat, bpm);
                            self.op(Op::Retime {
                                time: t,
                                step: false,
                            });
                        }
                        _ => self.say("tempo: a number from 20 to 300", true),
                    },
                    TopField::Meter => {
                        let parsed = e.text().split_once('/').and_then(|(a, b)| {
                            Some((a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?))
                        });
                        match parsed {
                            Some((n, d))
                                if (1..=32).contains(&n) && [1, 2, 4, 8, 16].contains(&d) =>
                            {
                                let i = t.meter.iter().rposition(|x| x.beat <= beat).unwrap_or(0);
                                if let Some(mp) = t.meter.get_mut(i) {
                                    mp.num = n;
                                    mp.den = d;
                                }
                                self.op(Op::Retime {
                                    time: t,
                                    step: false,
                                });
                            }
                            _ => self.say("meter: like 4/4, 3/4, 6/8 or 7/8", true),
                        }
                    }
                    TopField::GoTo => {}
                }
                return;
            }
            _ => {
                super::record::edit_key(&mut e, k);
            }
        }
        self.top_edit = Some((f, e));
    }

    // 1.5.1 clock: GO TO, the TIME row and following the playhead.

    /// GO TO: a field over the position, filled with where it is now.
    fn open_goto(&mut self) {
        let st = &self.conn.st;
        let (tm, b) = (&st.tm, st.status.beat);
        let text = if self.cfg.lcd_time || st.project.free_time() {
            super::clock::time(tm, b)
        } else {
            super::clock::bbt(tm, b)
        };
        let mut e = TextEdit::new(&text).with_max_len(16);
        e.select_all();
        self.top_edit = Some((TopField::GoTo, e));
        self.say(
            "GO TO: a bar (17, 17.3, 17.3.240) or a time (2:35, 1:02.500, 95s), Return goes there",
            false,
        );
    }

    /// 1.6.2 snap: keep the snap settings in ui.json.
    fn save_snap(&mut self) {
        let s = self.ui.snap_saved();
        if self.cfg.snap != Some(s) {
            self.cfg.snap = Some(s);
            let _ = self.cfg.save();
        }
    }

    fn set_time_row(&mut self, on: bool) {
        self.ui.time_row = on;
        self.cfg.hide_time_row = !on;
        let _ = self.cfg.save();
        self.say(
            if on {
                "TIME row on: minutes and seconds under the bars (Ctrl+Alt+T)"
            } else {
                "TIME row off (Ctrl+Alt+T shows it)"
            },
            false,
        );
        self.all_full();
    }

    fn set_follow(&mut self, on: bool) {
        self.ui.follow = on;
        self.cfg.no_follow = !on;
        let _ = self.cfg.save();
        self.say(
            if on {
                "follow the playhead: on (Ctrl+Shift+F)"
            } else {
                "follow the playhead: off, the view stays where it is (Ctrl+Shift+F)"
            },
            false,
        );
        self.all_full();
    }

    // ------------------------------------------------------------ actions

    // 1.9.0 hw
    /// Send `m` to the engine; OPEN on a hardware insert opens its panel
    /// here (it has no plugin window).
    fn send_engine(&mut self, m: ToEngine) {
        if let ToEngine::OpenEditor { slot, toggle } = &m {
            if self
                .conn
                .st
                .project
                .slot(*slot)
                .is_some_and(|s| s.plugin == crate::hwinsert::SLUG)
            {
                let kind = PanelKind::Hw { slot: *slot };
                if *toggle && self.panels.kind() == Some(&kind) {
                    self.panels.close();
                } else {
                    self.open_panel(kind);
                    self.conn.send(&ToEngine::Hw {
                        cmd: crate::ipc::HwCmd::Get,
                    });
                }
                return;
            }
        }
        self.conn.send(&m);
    }

    fn act(&mut self, out: Vec<Action>) {
        for a in out {
            match a {
                Action::Op(op) => {
                    // 1.19 mix: picked tracks act together.
                    let op = super::gang::expand(
                        &self.conn.st.project,
                        &self.ui.tracks,
                        op,
                        self.alt_held,
                    );
                    self.op(op)
                }
                Action::Send(m) => self.send_engine(m),
                Action::SelectTrack(t) => {
                    // 1.6.5 tracks: a track outside the picked ones drops
                    // them; one of them (a right click) keeps them.
                    if !t.is_some_and(|id| self.ui.tracks.contains(&id)) {
                        self.ui.tracks.clear();
                    }
                    if self.ui.track != t {
                        self.ui.track = t;
                        self.conn.send(&ToEngine::Select { track: t });
                    }
                    self.all_full();
                }
                Action::SelectTracks { tracks, primary } => {
                    let mut v: Vec<u32> = Vec::new();
                    for id in tracks {
                        if !v.contains(&id) {
                            v.push(id);
                        }
                    }
                    if let Some(p) = primary {
                        if !v.is_empty() && !v.contains(&p) {
                            v.push(p);
                        }
                    }
                    self.ui.tracks = if v.len() > 1 { v } else { Vec::new() };
                    if self.ui.track != primary {
                        self.ui.track = primary;
                        self.conn.send(&ToEngine::Select { track: primary });
                    }
                    self.all_full();
                }
                Action::SelectClips(v) => {
                    self.ui.clips = v;
                    self.all_full();
                }
                Action::EditNewClip { track, start } => {
                    self.new_clip = Some((track, start));
                    self.open_new_clip();
                }
                Action::EditClip(c) => {
                    self.ui.edit_clip = c;
                    if c.is_some()
                        && self.main_view == Some(ViewId::Record)
                        && self.detached(ViewId::Edit).is_none()
                    {
                        if !self.split {
                            self.split = true;
                            let mut o = Vec::new();
                            {
                                let ctx = ctx!(self);
                                self.views.edit.shown(true, &ctx, &mut o);
                            }
                            self.act(o);
                        }
                        self.ui.view = ViewId::Edit;
                    }
                    self.all_full();
                }
                Action::Show(v) => self.show(v),
                Action::Ui(u) if self.ex_ui(&u) => {}
                Action::Ui(u) => {
                    match u {
                        // 1.19 editx: taken by `ex_ui` above.
                        UiChange::Ripple(_) | UiChange::Layout(..) | UiChange::Notes(_) => {}
                        UiChange::Snap(b) => {
                            self.ui.snap = b;
                            self.save_snap();
                        }
                        UiChange::Zero(b) => {
                            // 1.6.3 rec: kept between starts.
                            self.ui.zero = b;
                            if self.cfg.no_zero == b {
                                self.cfg.no_zero = !b;
                                let _ = self.cfg.save();
                            }
                        }
                        UiChange::Grid(g) => {
                            self.ui.grid = g;
                            self.save_snap();
                        }
                        // 1.6.2 snap
                        UiChange::SnapMode(m) => {
                            use super::snap::SnapMode;
                            self.ui.snap = m != SnapMode::Free;
                            self.ui.bar = m == SnapMode::Bar;
                            self.save_snap();
                        }
                        UiChange::Adaptive(on) => {
                            self.ui.adaptive = on;
                            self.save_snap();
                        }
                        UiChange::Magnetic(on) => {
                            self.ui.magnetic = on;
                            self.save_snap();
                        }
                        UiChange::Scale(s) => self.ui.scale = s,
                        UiChange::ScaleLock(b) => self.ui.scale_lock = b,
                        UiChange::Ghosts(b) => self.ui.ghosts = b,
                        UiChange::Strength(s) => self.ui.strength = s,
                        // 1.5.1 clock
                        UiChange::TimeRow(on) => self.set_time_row(on),
                        UiChange::Follow(on) => self.set_follow(on),
                        // 1.6.1 outs
                        UiChange::CueView(k) => self.set_cue_view(k),
                        UiChange::MixMode(m) => {
                            self.views.mix.mode = m;
                            if m == Default::default() {
                                self.cfg.mix_modes.remove(&self.setup);
                            } else {
                                self.cfg.mix_modes.insert(self.setup.clone(), m);
                            }
                            let _ = self.cfg.save();
                        }
                    }
                    self.all_full();
                }
                Action::Say(s) => self.say(&s, false),
                // 1.16 feel
                Action::Feel(track) => self.open_feel(track),
                Action::RenameTrack(id) => {
                    // 1.6.5 tracks: Mix types the name on the channel.
                    if self.ui.view == ViewId::Mix {
                        let ctx = ctx!(self);
                        self.views.mix.start_rename(id, &ctx);
                        self.all_full();
                        continue;
                    }
                    if self.detached(ViewId::Record).is_none()
                        && self.main_view != Some(ViewId::Record)
                    {
                        self.show(ViewId::Record);
                    }
                    let ctx = ctx!(self);
                    self.views.record.start_rename(id, &ctx);
                    self.ui.view = ViewId::Record;
                    self.all_full();
                }
                Action::Redraw => self.all_full(),
            }
        }
        // A clip tool asked for by a view or a menu.
        if let Some(r) = super::cliptools::take_request() {
            let mut out = Vec::new();
            // 1.12.0 bass-follow: the Record view's time selection.
            if r.tool == super::cliptools::Tool::BassFollow {
                let sel = self
                    .views
                    .record
                    .time_selection(&self.conn.st.project, &self.conn.st.tm);
                super::cliptools::bassfollow::set_selection(sel);
            }
            // 1.13.0 trigger: the Record view's time selection.
            if r.tool == super::cliptools::Tool::Trigger {
                let sel = self
                    .views
                    .record
                    .time_selection(&self.conn.st.project, &self.conn.st.tm);
                super::cliptools::trigger::set_selection(sel);
            }
            let d = {
                let ctx = ctx!(self);
                super::cliptools::Dialog::new(r, &ctx, &mut out)
            };
            if d.is_some() {
                self.tools = d;
            }
            self.all_full();
            if !out.is_empty() {
                self.act(out);
            }
        }
        // 1.19 export: EXPORT TRACK..., EXPORT CLIP... and RELEASE INFO...
        // open the Export panel set for them.
        if super::panels::take_open_request() {
            self.open_panel(PanelKind::Export);
        }
    }

    fn panel_out(&mut self, out: Vec<PanelOut>) {
        for o in out {
            match o {
                PanelOut::Send(m) => self.send_engine(m),
                PanelOut::Op(op) => self.op(op),
                // 1.19 editx
                PanelOut::Ex(o) => self.ex_out(o),
                PanelOut::Say(s, e) => self.say(&s, e),
                PanelOut::Select(t) => self.act(vec![Action::SelectTrack(Some(t))]),
                PanelOut::BindKey(id, chord, swap) => {
                    let what = format!("{id}: {chord}");
                    self.ui.keys.bind(id, chord, swap);
                    self.save_keys(&what);
                }
                // 1.6.0 ui
                PanelOut::OpenAssist => self.open_assist(),
                // 1.6.2 snap
                PanelOut::Magnetic(on) => self.act(vec![
                    Action::Ui(UiChange::Magnetic(on)),
                    Action::Say(
                        if on {
                            "Magnetic snap on: clips and clicks also catch clip edges, markers, the play position and the loop"
                        } else {
                            "Magnetic snap off: only the grid"
                        }
                        .into(),
                    ),
                    Action::Redraw,
                ]),
                // 1.6.3 rec
                PanelOut::Zero(on) => self.act(vec![
                    Action::Ui(UiChange::Zero(on)),
                    Action::Say(
                        if on {
                            "Zero crossings on: splits and trims of audio snap to a quiet point"
                        } else {
                            "Zero crossings off: splits and trims land exactly where you put them"
                        }
                        .into(),
                    ),
                    Action::Redraw,
                ]),
                // 1.17 session
                PanelOut::SessionLine(on) => {
                    self.ui.session_line = on;
                    if self.cfg.no_session_line == on {
                        self.cfg.no_session_line = !on;
                        let _ = self.cfg.save();
                    }
                    self.say(
                        if on {
                            "SESSION line on: what is left shows in the status line"
                        } else {
                            "SESSION line off"
                        },
                        false,
                    );
                    self.slots[0].full = true;
                }
                // 1.19 mix
                PanelOut::ReturnsPlate(on) => {
                    self.ui.returns_plate = on;
                    if self.cfg.returns_plate != on {
                        self.cfg.returns_plate = on;
                        let _ = self.cfg.save();
                    }
                    self.say(
                        if on {
                            "Returns keep their place among the tracks (their RETURN plate shows them)"
                        } else {
                            "Returns sit right of the master in the CONSOLE (RETURNS)"
                        },
                        false,
                    );
                    self.all_full();
                }
                PanelOut::Remeasure => {
                    self.panels.machine_line.clear();
                    self.pace.measure(Duration::ZERO);
                    self.say("measuring this machine...", false);
                }
                PanelOut::ResetKeys(id) => {
                    self.ui.keys.reset(id);
                    self.save_keys(if id.is_some() {
                        "key reset"
                    } else {
                        "every key reset"
                    });
                }
            }
        }
        self.slots[0].full = true;
    }

    /// A clip just made: once the engine has it, select it and edit it
    /// with draw mode on.
    fn open_new_clip(&mut self) {
        let Some((track, start)) = self.new_clip else {
            return;
        };
        let id = self
            .conn
            .st
            .project
            .track(track)
            .and_then(|t| {
                t.clips
                    .iter()
                    .find(|c| (c.start - start).abs() < 1e-9 && c.is_midi())
            })
            .map(|c| c.id);
        if let Some(id) = id {
            self.new_clip = None;
            self.views.edit.set_draw_mode(true);
            self.act(vec![
                Action::SelectTrack(Some(track)),
                Action::SelectClips(vec![id]),
                Action::EditClip(Some(id)),
            ]);
            self.say("New MIDI clip: draw notes (D: draw mode off)", false);
        }
    }

    fn save_keys(&mut self, what: &str) {
        match self.ui.keys.save() {
            Ok(()) => self.say(&format!("Keys saved ({what})"), false),
            Err(e) => self.say(&format!("keys.toml: {e}"), true),
        }
        self.all_full();
    }

    fn requests(&mut self) {
        for m in self.panels.take_sends() {
            self.conn.send(&m);
        }
        // 1.6.0 ui: an ASSIST answer, an A/B side measured.
        if self.panels.assist.busy() {
            let (changed, outs) = {
                let st = &self.conn.st;
                self.panels.assist.poll(&st.project, &st.status, &st.assist)
            };
            if !outs.is_empty() {
                let mut v = Vec::new();
                super::panels::assist_outs(outs, &mut v);
                self.panel_out(v);
            }
            if changed {
                self.slots[0].full = true;
            }
        }
        // 1.8.0 strips: a strip or master preset A/B measured or over.
        if self.panels.strips.ab.is_some() {
            let (changed, outs) = {
                let st = &self.conn.st;
                self.panels.strips.poll(&st.status, st.version)
            };
            if !outs.is_empty() {
                self.panel_out(outs);
            }
            if changed {
                self.slots[0].full = true;
            }
        }
        // 1.20 kits: BALANCE listening.
        if self.panels.kits.listen.is_some() {
            let (changed, outs) = {
                let st = &self.conn.st;
                self.panels.kits_poll(&st.status, &st.project)
            };
            if !outs.is_empty() {
                self.panel_out(outs);
            }
            if changed {
                self.slots[0].full = true;
            }
        }
        // 1.19 own instrument: a take to analyse, a pack made.
        if self.panels.own.busy() {
            let (changed, outs) = self.panels.own.poll(&self.conn.st);
            if !outs.is_empty() {
                self.panel_out(outs);
            }
            if changed {
                self.slots[0].full = true;
            }
        }
        if let Some(track) = super::trackmenu::take_reamp() {
            self.open_panel(PanelKind::Reamp { track });
        }
        // 1.5.1 di
        if let Some(kind) = super::trackmenu::take_open() {
            self.open_panel(kind);
        }
        let reqs: Vec<Req> = std::mem::take(&mut *self.reqs.borrow_mut());
        for r in reqs {
            match r {
                Req::Open(k) => self.open_panel(k),
                Req::Detach(v) => self.detach(v),
            }
        }
    }

    // ------------------------------------------------------------ windows

    /// Put a view in its own window.
    fn detach(&mut self, v: ViewId) {
        if let Some(id) = self.detached(v) {
            self.d.raise(id);
            return;
        }
        let placement = self
            .cfg
            .setups
            .get(&self.setup)
            .and_then(|l| l.iter().find(|p| p.view == v))
            .cloned();
        let mons = self.d.monitors();
        let (pos, wd, ht) = match placement.and_then(|p| {
            mons.iter()
                .find(|m| m.name == p.monitor)
                .map(|m| (p.clone(), m.clone()))
        }) {
            Some((p, m)) => (Some((m.x + p.x, m.y + p.y)), p.w.min(m.w), p.h.min(m.h)),
            None => (
                None,
                (1200.0 * self.scale) as u32,
                (720.0 * self.scale) as u32,
            ),
        };
        let title = format!("{} - NIRUDAW", v.name());
        let id = match self
            .d
            .create(&title, pos, wd, ht, self.scale, pixel(self.pal.chassis))
        {
            Ok(id) => id,
            Err(e) => {
                self.say(&format!("cannot open a window: {e}"), true);
                return;
            }
        };
        self.slots.push(Slot {
            id,
            kind: Kind::View(v),
            full: true,
            ov_rects: Vec::new(),
            ov_look: 0,
            ov_frame_rects: Vec::new(),
            ov_frame_look: 0,
            ov_status_rects: Vec::new(),
            ov_status_look: 0,
            covers: Vec::new(),
            view_tops: Vec::new(),
        });
        let was_main = self.main_view == Some(v);
        if was_main {
            self.main_view = ViewId::ALL
                .into_iter()
                .find(|x| self.detached(*x).is_none());
            let mut out = Vec::new();
            if let Some(n) = self.main_view {
                let ctx = ctx!(self);
                self.views.get(n).shown(true, &ctx, &mut out);
            }
            self.act(out);
        } else {
            let mut out = Vec::new();
            {
                let ctx = ctx!(self);
                self.views.get(v).shown(true, &ctx, &mut out);
            }
            self.act(out);
        }
        self.remember_placements();
        self.all_full();
    }

    /// Bring a detached view back into the main window.
    fn dock(&mut self, v: ViewId) {
        let Some(id) = self.detached(v) else { return };
        self.d.destroy(id);
        self.slots.retain(|s| s.id != id);
        if self.capture.is_some_and(|(w, _)| w == id) {
            self.capture = None;
        }
        if let Some(l) = self.cfg.setups.get_mut(&self.setup) {
            l.retain(|p| p.view != v);
        }
        let _ = self.cfg.save();
        let old = self.main_view;
        let mut out = Vec::new();
        {
            let ctx = ctx!(self);
            if let Some(o) = old {
                if o != v {
                    self.views.get(o).shown(false, &ctx, &mut out);
                }
            }
        }
        self.main_view = Some(v);
        self.ui.view = v;
        self.act(out);
        self.all_full();
    }

    /// Note where the detached windows are (for this screen setup).
    fn remember_placements(&mut self) {
        let mons = self.d.monitors();
        let mut list = Vec::new();
        for s in &self.slots {
            let Kind::View(v) = s.kind else { continue };
            let Some((x, y, wd, ht)) = self.d.geometry(s.id) else {
                continue;
            };
            let (cx, cy) = (x + wd as i32 / 2, y + ht as i32 / 2);
            let m = mons
                .iter()
                .find(|m| cx >= m.x && cy >= m.y && cx < m.x + m.w as i32 && cy < m.y + m.h as i32)
                .or(mons.first());
            if let Some(m) = m {
                list.push(Placement {
                    view: v,
                    monitor: m.name.clone(),
                    x: x - m.x,
                    y: y - m.y,
                    w: wd,
                    h: ht,
                });
            }
        }
        let changed = self.cfg.setups.get(&self.setup) != Some(&list);
        if changed {
            if list.is_empty() {
                self.cfg.setups.remove(&self.setup);
            } else {
                self.cfg.setups.insert(self.setup.clone(), list);
            }
            let _ = self.cfg.save();
        }
    }

    /// Tell the engine the main window (plugin windows stay above it) and
    /// the screen setup (they open where they were in it).
    fn send_ui_window(&mut self) {
        let xid = self.main_id();
        let setup = self.setup.clone();
        self.conn.send(&ToEngine::UiWindow { xid, setup });
    }

    /// Open the detached windows the screen setup had.
    fn restore_setup(&mut self) {
        let list = self
            .cfg
            .setups
            .get(&self.setup)
            .cloned()
            .unwrap_or_default();
        for p in list {
            if self.detached(p.view).is_none() {
                self.detach(p.view);
            }
        }
    }

    /// The monitors changed: windows on a monitor that went away come
    /// back; a known setup gets its windows.
    fn screens_changed(&mut self) {
        let mons = self.d.monitors();
        let key = win::setup_key(&mons);
        if key == self.setup {
            return;
        }
        let gone: Vec<ViewId> = self
            .slots
            .iter()
            .filter_map(|s| {
                let Kind::View(v) = s.kind else { return None };
                let (x, y, wd, ht) = self.d.geometry(s.id)?;
                let (cx, cy) = (x + wd as i32 / 2, y + ht as i32 / 2);
                let on = mons.iter().any(|m| {
                    cx >= m.x && cy >= m.y && cx < m.x + m.w as i32 && cy < m.y + m.h as i32
                });
                (!on).then_some(v)
            })
            .collect();
        // Keep the old setup's placements as they were.
        let old = self.setup.clone();
        let saved = self.cfg.setups.get(&old).cloned();
        for v in gone {
            self.dock(v);
        }
        if let Some(s) = saved {
            self.cfg.setups.insert(old, s);
        }
        self.setup = key;
        self.views.mix.mode = self
            .cfg
            .mix_modes
            .get(&self.setup)
            .copied()
            .unwrap_or_default();
        self.send_ui_window();
        self.restore_setup();
        let _ = self.cfg.save();
        self.say(&format!("screens: {}", mons.len()), false);
        self.all_full();
    }
}

// ------------------------------------------------------------ 1.5.2 perf-ui

impl App {
    /// The machine measured (or read from settings.json): its profile
    /// sets the frame rate; Settings shows the line.
    fn set_machine(&mut self, m: crate::machine::Machine, fresh: bool) {
        let t = crate::machine::tuning(m.profile, &m.cpu);
        self.pace.set_fps(t.ui_fps);
        self.panels.machine_line = crate::machine::line(&m);
        if fresh {
            if let Err(e) = crate::machine::store(&m) {
                eprintln!("nirudaw: settings.json: {e}");
            }
            self.say(&self.panels.machine_line.clone(), false);
            self.slots[0].full = true;
        }
    }
}

/// The UI's frame rate while playing: the profile's (30 by default), or
/// `NIRUDAW_FPS`; 20 on battery; lower while frames cost more than half
/// their time (a weak machine under load), back up when they are cheap
/// again. Never below `machine::MIN_FPS`.
struct Pace {
    fps: u32,
    /// The user's rate (`NIRUDAW_FPS`): nothing changes it.
    fixed: Option<u32>,
    /// The rate now (adapted).
    now: u32,
    /// The drawing cost of a frame, smoothed (ms of CPU).
    cost: f64,
    /// Frames left before the rate may change again.
    settle: u32,
    battery: bool,
    battery_at: Instant,
    /// A measurement running: (when it starts, its result).
    job: Option<(
        Instant,
        Option<std::sync::mpsc::Receiver<crate::machine::Machine>>,
    )>,
}

impl Pace {
    fn new() -> Pace {
        let fixed = std::env::var("NIRUDAW_FPS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|f| f.clamp(crate::machine::MIN_FPS, 120));
        let fps = fixed.unwrap_or(30);
        Pace {
            fps,
            fixed,
            now: fps,
            cost: 0.0,
            settle: 0,
            battery: crate::machine::on_battery(),
            battery_at: Instant::now(),
            job: None,
        }
    }

    fn set_fps(&mut self, fps: u32) {
        if self.fixed.is_none() {
            self.fps = fps.max(crate::machine::MIN_FPS);
            self.now = self.fps;
        }
    }

    /// The time between frames while playing.
    fn interval_ms(&self) -> u32 {
        let mut f = self.now;
        if self.battery && self.fixed.is_none() {
            f = f.min(crate::machine::MIN_FPS);
        }
        1000 / f.max(crate::machine::MIN_FPS)
    }

    /// A frame was drawn at `spent` CPU time.
    fn frame(&mut self, spent: Duration, playing: bool) {
        if self.battery_at.elapsed() > Duration::from_secs(30) {
            self.battery_at = Instant::now();
            self.battery = crate::machine::on_battery();
        }
        if !playing || self.fixed.is_some() {
            return;
        }
        let ms = spent.as_secs_f64() * 1000.0;
        self.cost = self.cost * 0.9 + ms * 0.1;
        // A second or so between changes, so the rate does not hunt.
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        let budget = 1000.0 / self.now as f64;
        if self.cost > budget * 0.5 && self.now > crate::machine::MIN_FPS {
            self.now = (self.now * 4 / 5).max(crate::machine::MIN_FPS);
            self.settle = 30;
        } else if self.cost < budget * 0.2 && self.now < self.fps {
            self.now = (self.now + 2).min(self.fps);
            self.settle = 30;
        }
    }

    /// Measure the machine after `delay` (on its own thread: the first
    /// frames are not held up).
    fn measure(&mut self, delay: Duration) {
        self.job = Some((Instant::now() + delay, None));
    }

    fn measuring(&self) -> bool {
        self.job.is_some()
    }

    /// The measurement, once it is done.
    fn measured(&mut self) -> Option<crate::machine::Machine> {
        let (at, rx) = self.job.as_mut()?;
        if rx.is_none() {
            if Instant::now() < *at {
                return None;
            }
            let (tx, r) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("nirudaw-measure".into())
                .spawn(move || {
                    let ui = super::bench::reference_frame_ms();
                    let _ = tx.send(crate::machine::measure(ui));
                });
            *rx = Some(r);
            return None;
        }
        match rx.as_ref()?.try_recv() {
            Ok(m) => {
                self.job = None;
                Some(m)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => {
                self.job = None;
                None
            }
        }
    }
}

/// Drawing time, printed every 5 s with `NIRUDAW_PROF=1`.
struct Prof {
    since: Instant,
    renders: u32,
    fulls: u32,
    draw: Duration,
    flush: Duration,
    pre: Duration,
    engine: Duration,
    events: Duration,
    // 1.5.2 perf-ui
    other: Duration,
    awake: Duration,
    wakes: u32,
    /// Thread CPU time of the overlay's two groups and of whole renders.
    cpu_views: Duration,
    cpu_frame: Duration,
    cpu_render: Duration,
}

/// 1.5.2 perf-ui: this thread's CPU time (not wall time, so a busy
/// machine does not make drawing look slower than it is).
pub(crate) fn thread_cpu() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime fills our timespec.
    unsafe {
        libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts);
    }
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

impl Prof {
    fn new() -> Prof {
        Prof {
            since: Instant::now(),
            renders: 0,
            fulls: 0,
            draw: Duration::ZERO,
            flush: Duration::ZERO,
            pre: Duration::ZERO,
            engine: Duration::ZERO,
            events: Duration::ZERO,
            other: Duration::ZERO,
            awake: Duration::ZERO,
            wakes: 0,
            cpu_views: Duration::ZERO,
            cpu_frame: Duration::ZERO,
            cpu_render: Duration::ZERO,
        }
    }
}

thread_local! {
    static FRAME_LOOK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A value that changes when the LCD or the CPU read-out must be drawn again.
fn lcd_look(conn: &Conn, cfg: &UiConfig) -> u64 {
    let st = &conn.st.status;
    let pos = if cfg.lcd_time || conn.st.project.free_time() {
        (conn.st.tm.beat_to_secs(st.beat) * 1000.0) as u64
    } else {
        (st.beat * 960.0) as u64
    };
    pos.wrapping_mul(31)
        .wrapping_add((st.cpu * 100.0) as u64)
        .wrapping_mul(31)
        .wrapping_add(st.xruns)
        .wrapping_mul(31)
        .wrapping_add(st.rec_seconds as u64)
        .wrapping_add(conn.connected() as u64 * 7)
        .wrapping_mul(31)
        .wrapping_add(tempo_look(conn))
}

/// The tempo and meter at the playhead, when the song changes them (the
/// LCD draws them again as the playhead passes a change or a ramp).
fn tempo_look(conn: &Conn) -> u64 {
    let t = &conn.st.project.time;
    if t.tempo.len() <= 1 && t.meter.len() <= 1 {
        return 0;
    }
    let tm = &conn.st.tm;
    let b = conn.st.status.beat;
    let (n, d) = tm.meter_at(b);
    ((tm.bpm_at(b) * 10.0).round() as u64) << 16 | (n as u64) << 8 | d as u64
}

// ------------------------------------------------------------ frame drawing

#[allow(clippy::too_many_arguments)]
fn draw_top(
    c: &mut Canvas,
    l: &TopL,
    wd: f32,
    conn: &Conn,
    pal: &Palette,
    main: Option<ViewId>,
    detached: &[ViewId],
    hover: Option<TopHit>,
    edit: &Option<(TopField, TextEdit)>,
    _cfg: &UiConfig,
    tools_open: bool,
    feel_b: bool,
) {
    let st = &conn.st.status;
    let p = &conn.st.project;
    let bar = R::new(0.0, 0.0, wd, TOP);
    c.gradient(
        bar,
        0.0,
        pal.panel.mix(Rgb::WHITE, 0.05),
        pal.panel.mix(Rgb::BLACK, 0.12),
    );
    // Fine brushed lines, as on the plugins' faceplates.
    let mut y = 1.0;
    let mut seed = 0x9e37_79b9u32;
    while y < TOP - 1.0 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let a = 0.012 + (seed % 100) as f32 / 100.0 * 0.025;
        c.rect(
            R::new(0.0, y, wd, 1.0),
            if seed & 256 == 0 {
                Rgb::WHITE
            } else {
                Rgb::BLACK
            },
            a,
        );
        y += 2.0;
    }
    c.rect(R::new(0.0, TOP - 1.0, wd, 1.0), Rgb::BLACK, 0.55);
    if l.logo.w > 0.0 {
        c.retro_dots(
            l.logo.x + 1.0,
            l.logo.y + 6.0,
            1.6,
            1.0,
            Rgb::BLACK,
            None,
            "NIRUDAW",
        );
        c.retro_dots(
            l.logo.x,
            l.logo.y + 5.0,
            1.6,
            1.0,
            pal.text,
            None,
            "NIRUDAW",
        );
        for (k, a) in [1.0f32, 0.7, 0.45].iter().enumerate() {
            c.rect(
                R::new(l.logo.x + 1.0 + k as f32 * 9.0, l.logo.y + 22.0, 7.0, 3.0),
                pal.accent,
                *a,
            );
        }
    }
    for (i, v) in ViewId::ALL.iter().enumerate() {
        let r = l.tabs[i];
        let on = main == Some(*v);
        let away = detached.contains(v);
        super::widgets::button(c, r, pal, "", hover == Some(TopHit::Tab(i)), on);
        c.text(
            Face::Mono,
            7.5,
            r.x + 6.0,
            r.y + 4.0,
            Align::Left,
            if on { pal.accent } else { pal.label },
            1.0,
            &format!("F{}", i + 1),
        );
        let col = if on {
            pal.accent
        } else if away {
            pal.label
        } else {
            pal.text
        };
        // Narrow tabs (1.6.5 ui) set the name a little smaller.
        let (size, gap) = if r.w < 60.0 { (8.0, 0.3) } else { (9.5, 0.8) };
        c.text_spaced(
            Face::Sans,
            size,
            r.x + 6.0,
            r.y + 15.0,
            Align::Left,
            col,
            1.0,
            v.name(),
            gap,
        );
        w::glyph(
            c,
            if away { Glyph::Back } else { Glyph::Detach },
            l.arrows[i].cx(),
            l.arrows[i].cy(),
            9.0,
            if hover == Some(TopHit::Arrow(i)) {
                pal.accent
            } else {
                pal.label
            },
        );
    }
    let red = Rgb(236, 64, 48);
    w::glyph_button(
        c,
        l.back,
        pal,
        Glyph::Back,
        hover == Some(TopHit::Back),
        false,
        pal.accent,
    );
    w::glyph_button(
        c,
        l.play,
        pal,
        Glyph::Play,
        hover == Some(TopHit::Play),
        st.playing,
        Rgb(110, 200, 110),
    );
    w::glyph_button(
        c,
        l.stop,
        pal,
        Glyph::Stop,
        hover == Some(TopHit::Stop),
        false,
        pal.accent,
    );
    w::glyph_button(
        c,
        l.rec,
        pal,
        Glyph::Record,
        hover == Some(TopHit::Rec),
        st.recording || st.counting_in,
        red,
    );
    if !(st.recording || st.counting_in) {
        w::glyph(
            c,
            Glyph::Record,
            l.rec.cx(),
            l.rec.cy(),
            l.rec.h * 0.42,
            red.mix(pal.chassis, 0.35),
        );
    }
    // 1.5.0 recmode: the REC MODE chip against REC ("REC" over the
    // mode's word, so the pair reads REC PUNCH); lit in the punch modes.
    {
        let m = crate::recmode::mode(p);
        let r = l.recmode;
        let lit = m.punches() || st.rehearsing;
        w::button(c, r, pal, "", hover == Some(TopHit::RecMode), lit);
        // Narrow (1.6.5 ui): "REC" over a short tag of the mode.
        let narrow = r.w < 40.0;
        let top = if narrow {
            "REC"
        } else if st.rehearsing {
            "REHEARSE"
        } else if st.reviewing {
            "REVIEW"
        } else {
            "REC MODE"
        };
        let word = if narrow {
            match m {
                crate::recmode::RecMode::Cursor => "CUR",
                crate::recmode::RecMode::Range => "PCH",
                crate::recmode::RecMode::Clip => "CLP",
            }
        } else {
            m.short()
        };
        c.text_spaced(
            Face::Sans,
            7.0,
            r.cx(),
            r.y + 5.0,
            Align::Center,
            if st.recording || st.rehearsing {
                red
            } else {
                pal.label
            },
            1.0,
            top,
            0.5,
        );
        c.text_spaced(
            Face::Sans,
            9.5,
            r.cx(),
            r.y + 16.0,
            Align::Center,
            if lit { pal.warn } else { pal.text },
            1.0,
            word,
            if narrow { 0.2 } else { 0.6 },
        );
    }
    w::glyph_button(
        c,
        l.loop_,
        pal,
        Glyph::Loop,
        hover == Some(TopHit::Loop),
        p.looping.on,
        pal.accent,
    );
    w::glyph_button(
        c,
        l.click,
        pal,
        Glyph::Click,
        hover == Some(TopHit::Click),
        p.click.on,
        pal.accent,
    );
    // 1.16 feel: FEEL, lit while it plays ("B" while A/B is on B).
    {
        let r = l.feel;
        let f = p.feel.as_ref().filter(|f| f.on);
        w::button(c, r, pal, "", hover == Some(TopHit::Feel), f.is_some());
        let word = match f {
            None => "OFF".to_string(),
            Some(_) if feel_b => "B".to_string(),
            Some(f) => {
                let n = f.style.name();
                let short: String = n
                    .split([' ', '/'])
                    .next()
                    .unwrap_or(n)
                    .chars()
                    .take(if r.w < 40.0 { 3 } else { 6 })
                    .collect();
                short
            }
        };
        c.text_spaced(
            Face::Sans,
            7.0,
            r.cx(),
            r.y + 5.0,
            Align::Center,
            pal.label,
            1.0,
            "FEEL",
            0.5,
        );
        c.text_spaced(
            Face::Sans,
            9.0,
            r.cx(),
            r.y + 16.0,
            Align::Center,
            if f.is_some() { pal.accent } else { pal.text },
            1.0,
            &word,
            0.3,
        );
    }
    draw_tools_button(c, l.tools, pal, hover == Some(TopHit::Tools), tools_open);
    // The LCD's glass; the numbers are drawn each frame (draw_lcd).
    w::lcd(c, l.lcd, pal);
    for r in [l.tempo, l.meter, l.count, l.pre] {
        if r.w <= 0.0 {
            continue;
        }
        let x = r.x;
        c.rect(
            R::new(x, l.lcd.y + 5.0, 1.0, l.lcd.h - 10.0),
            pal.lcd_on,
            0.18,
        );
    }
    let free = p.free_time();
    let small = |c: &mut Canvas, r: R, top: &str, val: &str| {
        if r.w <= 0.0 {
            return;
        }
        c.text_spaced(
            Face::Sans,
            8.0,
            r.cx(),
            r.y + 3.5,
            Align::Center,
            pal.lcd_on,
            0.72,
            top,
            0.7,
        );
        w::lcd_text(
            c,
            R::new(r.x + 2.0, r.y + 16.0, r.w - 4.0, 13.0),
            13.0 / 7.0,
            pal,
            Align::Center,
            val,
        );
    };
    let tm = &conn.st.tm;
    let bpm = tm.bpm_at(st.beat);
    let (mn, md) = tm.meter_at(st.beat);
    match edit {
        Some((TopField::Tempo, e)) => {
            niruaudio::gui::textfield::draw_text_field(
                c,
                l.tempo.shrink(4.0),
                Some(e),
                "",
                true,
                true,
                Default::default(),
                pal,
            );
        }
        _ => {
            let t = if free {
                "FREE".to_string()
            } else if (bpm - bpm.round()).abs() < 0.005 {
                format!("{bpm:.0}")
            } else {
                format!("{bpm:.1}")
            };
            // In a ramp the tempo shown glides; the label says so.
            let label = if !free && tm.ramping_at(st.beat.max(0.0)) {
                "RAMP"
            } else {
                "BPM"
            };
            small(c, l.tempo, label, &t);
        }
    }
    match edit {
        Some((TopField::Meter, e)) => {
            niruaudio::gui::textfield::draw_text_field(
                c,
                l.meter.shrink(3.0),
                Some(e),
                "",
                true,
                true,
                Default::default(),
                pal,
            );
        }
        _ => small(
            c,
            l.meter,
            "METER",
            &if free {
                "-".into()
            } else {
                format!("{mn}/{md}")
            },
        ),
    }
    // 1.5.0 recmode: the pre-roll of the mode in use. From the cursor:
    // COUNT bars (recorded as handles) and PRE (the song plays in them);
    // in the punch modes: PRE-ROLL and POST-ROLL bars.
    if crate::recmode::mode(p).punches() {
        small(c, l.count, "PRE", &format!("{}", p.click.punch_pre));
        small(c, l.pre, "POST", &format!("{}", p.click.punch_post));
    } else {
        small(c, l.count, "COUNT", &format!("{}", p.click.count_in));
        small(c, l.pre, "PRE", if p.click.pre_roll { "ON" } else { "OFF" });
    }
    // Undo and redo (not drawn when the bar is very narrow).
    if l.undo.w > 0.0 {
        w::button(c, l.undo, pal, "", hover == Some(TopHit::Undo), false);
        w::button(c, l.redo, pal, "", hover == Some(TopHit::Redo), false);
        let ua = if conn.st.can_undo { 1.0 } else { 0.35 };
        let ra = if conn.st.can_redo { 1.0 } else { 0.35 };
        c.arc(
            l.undo.cx() + 1.0,
            l.undo.cy() + 1.0,
            5.0,
            -1.6,
            1.6,
            pal.text,
            ua,
            1.6,
        );
        c.polygon(
            &[
                (l.undo.cx() - 5.0, l.undo.cy() - 4.0),
                (l.undo.cx() + 1.0, l.undo.cy() - 8.0),
                (l.undo.cx() + 1.0, l.undo.cy()),
            ],
            pal.text,
            ua,
        );
        c.arc(
            l.redo.cx() - 1.0,
            l.redo.cy() + 1.0,
            5.0,
            -1.6,
            1.6,
            pal.text,
            ra,
            1.6,
        );
        c.polygon(
            &[
                (l.redo.cx() + 5.0, l.redo.cy() - 4.0),
                (l.redo.cx() - 1.0, l.redo.cy() - 8.0),
                (l.redo.cx() - 1.0, l.redo.cy()),
            ],
            pal.text,
            ra,
        );
    }
    // Project and device.
    let pr = l.project;
    if pr.w > 40.0 {
        let name = if p.name.is_empty() {
            "no project".to_string()
        } else {
            p.name.clone()
        };
        let dirty = if conn.st.dirty { "  *" } else { "" };
        let hov = hover == Some(TopHit::Project);
        w::text_in(
            c,
            R::new(pr.x, pr.y + 1.0, pr.w, 16.0),
            Face::Sans,
            12.0,
            Align::Right,
            if hov { pal.accent } else { pal.text },
            1.0,
            &format!("{name}{dirty}"),
        );
        let line = device_line(conn);
        w::text_in(
            c,
            R::new(pr.x, pr.y + 18.0, pr.w, 13.0),
            Face::Sans,
            9.0,
            Align::Right,
            if !conn.connected() {
                pal.warn
            } else if hover == Some(TopHit::Device) {
                pal.accent
            } else {
                pal.label
            },
            1.0,
            &line,
        );
    }
    w::glyph_button(
        c,
        l.gear,
        pal,
        Glyph::Gear,
        hover == Some(TopHit::Gear),
        false,
        pal.accent,
    );
}

/// 1.6.5 ui: where menus may go in a window: between the top bar (or a
/// detached view's dock strip) and the status line.
// 1.11.0 tools
/// The TOOLS button: three lines (a menu) and TOOLS with its arrow when
/// there is room; lit while the menu is open.
fn draw_tools_button(c: &mut Canvas, r: R, pal: &Palette, hover: bool, open: bool) {
    if r.w <= 0.0 {
        return;
    }
    w::button(c, r, pal, "", hover, open);
    let col = if open { pal.accent } else { pal.text };
    let wide = r.w >= 48.0;
    let tw = c.text_width(Face::Sans, 9.0, "TOOLS", 0.6);
    // The arrow only where it clears the name.
    let arrow = r.w >= 6.0 + 12.0 + 5.0 + tw + 12.0;
    let ix = if !wide {
        r.cx() - 6.0
    } else if arrow {
        r.x + 6.0
    } else {
        r.x + (r.w - (12.0 + 5.0 + tw)) / 2.0
    };
    for k in 0..3 {
        c.rect(
            R::new(ix, r.cy() - 5.0 + k as f32 * 4.0, 12.0, 2.0),
            col,
            0.95,
        );
    }
    if wide {
        c.text_spaced(
            Face::Sans,
            9.0,
            ix + 17.0,
            r.cy() - 6.0,
            Align::Left,
            col,
            1.0,
            "TOOLS",
            0.6,
        );
    }
    if wide && arrow {
        let (ax, ay) = (r.right() - 8.0, r.cy() + 1.0);
        c.polygon(
            &[(ax - 3.0, ay - 2.0), (ax + 3.0, ay - 2.0), (ax, ay + 2.0)],
            pal.label,
            0.9,
        );
    }
}

fn menu_room(kind: Kind, size: (f32, f32)) -> R {
    match kind {
        Kind::Main => R::new(0.0, TOP, size.0, (size.1 - TOP - STATUS).max(0.0)),
        Kind::View(_) => R::new(0.0, DOCK, size.0, (size.1 - DOCK).max(0.0)),
    }
}

// 1.6.3 rec
/// The device line under the project's name (cut to fit there; the whole
/// of it is the tooltip).
fn device_line(conn: &Conn) -> String {
    let st = &conn.st.status;
    let dev = if !conn.connected() {
        "NO ENGINE".to_string()
    } else if st.device.is_empty() {
        "no audio device".to_string()
    } else if let Some(v) = conn.st.io.as_ref() {
        // 1.6.5 io: where sound comes in and goes out.
        let input = (!v.in_device.is_empty()).then_some(v.in_device.as_str());
        crate::devices::io_line(input, &v.out_device)
    } else {
        st.device.clone()
    };
    let mut line = dev;
    if !st.mirror.is_empty() {
        line = format!("{}  ·  {line}", st.mirror);
    }
    if st.bluetooth {
        line = format!("BLUETOOTH  ·  {line}");
    }
    line
}

/// The position, recording time and the CPU lamp (drawn every frame).
fn draw_lcd(
    c: &mut Canvas,
    l: &TopL,
    conn: &Conn,
    pal: &Palette,
    cfg: &UiConfig,
    _edit: &Option<(TopField, TextEdit)>,
) -> Vec<R> {
    let st = &conn.st.status;
    let tm = &conn.st.tm;
    // A song with tempo or meter changes: BPM and METER follow the
    // playhead (not while one of them is being typed).
    let mut moving: Vec<R> = Vec::new();
    if tempo_look(conn) != 0 && _edit.is_none() && !conn.st.project.free_time() {
        let bpm = tm.bpm_at(st.beat);
        let (n, d) = tm.meter_at(st.beat);
        // Inside a ramp the label says so while the number glides.
        let label = if tm.ramping_at(st.beat.max(0.0)) {
            "RAMP"
        } else {
            "BPM"
        };
        for (r, top, val) in [
            (l.tempo, label, super::tempo_lane::bpm_text(bpm)),
            (l.meter, "METER", format!("{n}/{d}")),
        ] {
            if r.w <= 0.0 {
                continue;
            }
            let fr = R::new(r.x + 2.0, l.lcd.y + 3.0, r.w - 3.0, l.lcd.h - 6.0);
            c.rect(fr, pal.lcd_bg, 1.0);
            c.text_spaced(
                Face::Sans,
                8.0,
                r.cx(),
                r.y + 3.5,
                Align::Center,
                pal.lcd_on,
                0.72,
                top,
                0.7,
            );
            w::lcd_text(
                c,
                R::new(r.x + 2.0, r.y + 16.0, r.w - 4.0, 13.0),
                13.0 / 7.0,
                pal,
                Align::Center,
                &val,
            );
            moving.push(fr);
        }
    }
    let pos_r = R::new(
        l.lcd.x + 4.0,
        l.lcd.y + 2.0,
        l.tempo.x - l.lcd.x - 8.0,
        l.lcd.h - 4.0,
    );
    c.rect(pos_r, pal.lcd_bg, 1.0);
    let free = conn.st.project.free_time();
    let time = cfg.lcd_time || free;
    // 1.5.1 clock: the position in both units, the chosen one large and
    // the other on a small line under it; GO TO types in its place.
    let goto = matches!(_edit, Some((TopField::GoTo, _)));
    if let Some((TopField::GoTo, e)) = _edit {
        niruaudio::gui::textfield::draw_text_field(
            c,
            R::new(pos_r.x + 4.0, pos_r.y + 4.0, pos_r.w - 40.0, pos_r.h - 8.0),
            Some(e),
            "",
            true,
            true,
            Default::default(),
            pal,
        );
    } else {
        let (big, small) = if time {
            (
                super::clock::time(tm, st.beat),
                (!free).then(|| super::clock::bbt(tm, st.beat)),
            )
        } else {
            (
                super::clock::bbt(tm, st.beat),
                Some(super::clock::time(tm, st.beat)),
            )
        };
        let room = if small.is_some() { 14.0 } else { 11.0 };
        let h = (pos_r.h - room)
            .min((pos_r.w - 40.0) / (super::seg::width("88.8.888", 1.0) + 0.5))
            .clamp(10.0, 22.0);
        let top = if small.is_some() {
            pos_r.y + 2.0
        } else {
            pos_r.cy() - h * 0.5 + 1.0
        };
        super::seg::text(
            c,
            pos_r.x + 8.0,
            top,
            h,
            pal.lcd_on,
            Some((pal.lcd_on, 0.09)),
            &big,
        );
        if let Some(small) = small {
            c.text(
                Face::Mono,
                8.5,
                pos_r.x + 8.0,
                l.lcd_alt.y + 0.5,
                Align::Left,
                pal.lcd_on,
                0.7,
                &small,
            );
        }
    }
    let tag = if st.counting_in {
        "COUNT IN"
    } else if st.recording {
        "REC"
    } else if st.rehearsing {
        "REHEARSE"
    } else if st.reviewing {
        "REVIEW"
    } else if goto {
        "GO TO"
    } else if time {
        "TIME"
    } else {
        "BAR"
    };
    c.text_spaced(
        Face::Sans,
        8.0,
        pos_r.right() - 3.0,
        pos_r.y + 1.5,
        Align::Right,
        if st.recording || st.counting_in {
            pal.warn
        } else {
            pal.lcd_on
        },
        0.72,
        tag,
        0.7,
    );
    // CPU lamp and number.
    let cr = l.cpu;
    c.rect(cr, pal.panel, 0.0);
    let bad = st.xruns > 0 || st.cpu > 0.8 || !conn.connected();
    let lit = conn.connected();
    if bad {
        w::red_lamp(c, cr.x + 8.0, cr.cy(), 4.0, true);
    } else {
        w::lamp(c, cr.x + 8.0, cr.cy(), 4.0, pal, lit);
    }
    // A very narrow bar (1.6.5 ui) keeps the lamp; the popover has the
    // numbers.
    if cr.w < 40.0 {
        moving.extend([pos_r, cr]);
        return moving;
    }
    let top_text = format!("CPU {:>3.0}%", st.cpu * 100.0);
    let bottom = format!("XRUN {}", st.xruns);
    // The area below was drawn by draw_top's gradient: repaint it.
    let back = R::new(cr.x + 16.0, cr.y + 2.0, cr.w - 16.0, cr.h - 4.0);
    c.gradient(
        back,
        0.0,
        pal.panel.mix(Rgb::WHITE, 0.03),
        pal.panel.mix(Rgb::BLACK, 0.08),
    );
    c.text(
        Face::Mono,
        8.5,
        back.x + 2.0,
        back.y + 2.0,
        Align::Left,
        pal.text,
        1.0,
        &top_text,
    );
    c.text(
        Face::Mono,
        8.5,
        back.x + 2.0,
        back.y + 15.0,
        Align::Left,
        if st.xruns > 0 { pal.warn } else { pal.label },
        1.0,
        &bottom,
    );
    moving.extend([pos_r, cr]);
    moving
}

/// The clip F2 opens when none was chosen: a selected clip, else the
/// selected track's clip under the playhead (or its first), else the
/// first clip of the song under or after the playhead.
fn pick_clip(
    p: &crate::model::Project,
    tm: &crate::tempo::TempoMap,
    ui: &UiState,
    beat: f64,
) -> Option<u32> {
    if let Some(&c) = ui.clips.first() {
        return Some(c);
    }
    let under = |c: &crate::model::Clip| c.start <= beat && crate::model::clip_end(c, tm) > beat;
    if let Some(t) = ui.track.and_then(|id| p.track(id)) {
        if let Some(c) = t.clips.iter().find(|c| under(c)).or(t.clips.first()) {
            return Some(c.id);
        }
    }
    let all = || p.tracks.iter().flat_map(|t| t.clips.iter());
    all()
        .find(|c| under(c))
        .or_else(|| {
            all()
                .filter(|c| c.start >= beat)
                .min_by(|a, b| a.start.total_cmp(&b.start))
        })
        .or_else(|| all().next())
        .map(|c| c.id)
}

/// The keys card: the view's keys (its actions with the keys in use, then
/// what the mouse does), then the keys that work everywhere, flowing over
/// as many columns as the window needs.
fn draw_keys_card(
    c: &mut Canvas,
    area: R,
    pal: &Palette,
    view: Option<ViewId>,
    gestures: &[(&str, &str)],
    keys: &super::keymap::Keymap,
) {
    use super::keymap::{Scope, ACTIONS};
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    if let Some(v) = view {
        let mut l: Vec<(String, String)> = ACTIONS
            .iter()
            .filter(|d| d.scope == Scope::View(v))
            .map(|d| (keys.label(d.id), d.label.to_string()))
            .collect();
        l.extend(gestures.iter().map(|(k, w)| (k.to_string(), w.to_string())));
        sections.push((v.name().to_string(), l));
    }
    sections.push((
        "EVERYWHERE".into(),
        ACTIONS
            .iter()
            .filter(|d| d.scope == Scope::Global)
            .map(|d| (keys.label(d.id), d.label.to_string()))
            .collect(),
    ));
    c.rect(area, Rgb::BLACK, 0.45);
    let row_h = 19.0;
    let r = area.shrink(24.0);
    let r = R::new(r.x.round(), r.y.round(), r.w.round(), r.h.round());
    c.rrect(r.grow(2.0), 10.0, Rgb::BLACK, 0.35);
    c.gradient(r, 8.0, pal.chassis_hi, pal.chassis);
    c.rrect_stroke(r, 8.0, pal.edge, 1.0, 1.0);
    let rows = (((r.h - 64.0) / row_h).floor() as usize).max(4);
    // Lines: a title takes one, with a gap before the next section.
    let mut lines: Vec<Option<(String, String, bool)>> = Vec::new();
    for (i, (title, list)) in sections.iter().enumerate() {
        if i > 0 {
            // A new section starts on a fresh column when little is left.
            let used = lines.len() % rows;
            if used > 0 && rows - used < 4 {
                lines.resize(lines.len() + rows - used, None);
            } else if used > 0 {
                lines.push(None);
            }
        }
        lines.push(Some((title.clone(), String::new(), true)));
        for (k, w) in list {
            lines.push(Some((k.clone(), w.clone(), false)));
        }
    }
    let cols = lines.len().div_ceil(rows).max(1);
    let col_w = ((r.w - 32.0) / cols as f32).min(460.0);
    let size = 10.0;
    for (i, l) in lines.iter().enumerate() {
        let Some((key, what, title)) = l else {
            continue;
        };
        let x = r.x + 16.0 + (i / rows) as f32 * col_w;
        let y = r.y + 18.0 + (i % rows) as f32 * row_h;
        if *title {
            w::caps(c, x, y + 3.0, Align::Left, pal, key, 9.0);
            continue;
        }
        let key_w = (col_w * 0.36).clamp(70.0, 150.0);
        let kw = (c.text_width(Face::Sans, size, key, 0.0) + 12.0).min(key_w - 6.0);
        let kr = R::new(x, y, kw, row_h - 4.0);
        c.rrect(kr, 3.0, pal.inset, 1.0);
        c.rrect_stroke(kr, 3.0, pal.edge, 0.8, 1.0);
        w::text_in(
            c,
            R::new(kr.x + 6.0, kr.y, kr.w - 8.0, kr.h),
            Face::Sans,
            size,
            Align::Left,
            pal.accent,
            1.0,
            key,
        );
        w::text_in(
            c,
            R::new(x + key_w, y, col_w - key_w - 12.0, row_h - 4.0),
            Face::Sans,
            size,
            Align::Left,
            pal.text,
            1.0,
            what,
        );
    }
    c.text(
        Face::Sans,
        9.0,
        r.right() - 16.0,
        r.bottom() - 18.0,
        Align::Right,
        pal.label,
        1.0,
        "Settings > Keys changes them  ·  any key or click closes this",
    );
    c.text(
        Face::Sans,
        9.0,
        r.x + 16.0,
        r.bottom() - 18.0,
        Align::Left,
        pal.label,
        0.7,
        &format!("NIRUDAW {VERSION}"),
    );
}

// 1.17 split focus
/// What Escape does in the Record and Edit split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitEsc {
    /// The editor had the keys: they go back to the arrange.
    KeysToArrange,
    /// The arrange had them: the editor closes.
    Close,
}

fn split_escape(split_on: bool, view: ViewId) -> Option<SplitEsc> {
    match (split_on, view) {
        (false, _) => None,
        (true, ViewId::Edit) => Some(SplitEsc::KeysToArrange),
        (true, _) => Some(SplitEsc::Close),
    }
}

#[cfg(test)]
mod split_focus_tests {
    use super::*;

    /// 1.17 split focus: the first Escape gives the keys back to the
    /// arrange, the second closes the editor; no split, no change.
    #[test]
    fn escape_in_the_split_gives_the_keys_back_then_closes() {
        assert_eq!(
            split_escape(true, ViewId::Edit),
            Some(SplitEsc::KeysToArrange)
        );
        assert_eq!(split_escape(true, ViewId::Record), Some(SplitEsc::Close));
        assert_eq!(split_escape(false, ViewId::Edit), None);
    }
}

fn draw_divider(c: &mut Canvas, r: R, conn: &Conn, pal: &Palette, ui: &UiState) {
    c.gradient(r, 0.0, pal.chassis_hi, pal.chassis);
    c.rect(R::new(r.x, r.y, r.w, 1.0), Rgb::BLACK, 0.5);
    c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.5);
    let name = ui
        .edit_clip
        .and_then(|id| conn.st.project.find_clip(id))
        .map(|(t, cl)| {
            format!(
                "EDIT  ·  {}  ·  {}",
                super::widgets::track_name(t),
                if cl.name.is_empty() { "clip" } else { &cl.name }
            )
        })
        .unwrap_or_else(|| "EDIT".into());
    c.text_spaced(
        Face::Sans,
        8.5,
        r.x + 10.0,
        r.y + 3.5,
        Align::Left,
        pal.label,
        1.0,
        &name.to_uppercase(),
        1.0,
    );
    // 1.17 split focus: which pane has the keys, in the accent when it
    // is the editor (a line under the strip marks the pane as well).
    let edit_keys = ui.view == ViewId::Edit;
    let (tag, col) = if edit_keys {
        ("KEYS: EDIT", pal.accent)
    } else {
        ("KEYS: ARRANGE", pal.label)
    };
    c.text_spaced(
        Face::Sans,
        8.5,
        r.right() - 230.0,
        r.y + 3.5,
        Align::Right,
        col,
        1.0,
        tag,
        1.0,
    );
    if edit_keys {
        c.rect(R::new(r.x, r.bottom() - 2.0, r.w, 2.0), pal.accent, 0.9);
    }
    c.text(
        Face::Sans,
        8.5,
        r.right() - 40.0,
        r.y + 3.5,
        Align::Right,
        pal.label,
        1.0,
        "F2 whole window · drag to resize",
    );
    w::glyph(c, Glyph::Close, r.right() - 16.0, r.cy(), 10.0, pal.text);
}

fn draw_dock(c: &mut Canvas, r: R, v: ViewId, pal: &Palette) {
    c.gradient(
        r,
        0.0,
        pal.panel.mix(Rgb::WHITE, 0.05),
        pal.panel.mix(Rgb::BLACK, 0.12),
    );
    c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.55);
    c.retro_dots(r.x + 10.0, r.y + 6.0, 1.4, 1.0, pal.text, None, v.name());
    let br = R::new(r.right() - 92.0, r.y + 3.0, 86.0, r.h - 6.0);
    w::button(c, br, pal, "BACK IN", false, false);
}

/// How long the status line shows a message (errors stay longer).
fn msg_life(error: bool) -> Duration {
    Duration::from_secs(if error { 8 } else { 5 })
}

fn draw_status(
    c: &mut Canvas,
    r: R,
    conn: &Conn,
    pal: &Palette,
    hint: &str,
    msg_at: Option<Instant>,
) {
    c.gradient(
        r,
        0.0,
        pal.panel.mix(Rgb::BLACK, 0.05),
        pal.panel.mix(Rgb::BLACK, 0.2),
    );
    c.rect(R::new(r.x, r.y, r.w, 1.0), Rgb::BLACK, 0.5);
    let err = conn.st.message.as_ref().is_some_and(|m| m.1);
    let fresh = msg_at.is_some_and(|t| t.elapsed() < msg_life(err));
    let (text, col, is_hint) = match (&conn.st.message, fresh || !conn.connected()) {
        (Some((m, err)), true) => (m.clone(), if *err { pal.warn } else { pal.text }, false),
        _ => (hint.to_string(), pal.label, true),
    };
    let right = (r.w * 0.5).clamp(330.0, 760.0);
    let room = r.w - right - 20.0;
    // 1.17 hints: a long key hint keeps whole parts and "? all keys".
    let text = if is_hint {
        w::fit_hint(&text, room, |t| c.text_width(Face::Sans, 10.0, t, 0.0))
    } else {
        text
    };
    w::text_in(
        c,
        R::new(r.x + 10.0, r.y + 1.0, room, r.h - 2.0),
        Face::Sans,
        10.0,
        Align::Left,
        col,
        1.0,
        &text,
    );
}

/// The right of the status line: what is going on, as small chips (the
/// recording time, MIDI learn, automation writing, the loop, where MIDI
/// goes, whether the project is saved).
/// A chip of the status corner: (text, colour, lit).
type Chip = (String, Rgb, bool);

/// 1.5.2 perf-ui: a value that changes when the status corner looks
/// different (it is drawn again only then).
fn chips_look(chips: &[Chip], dirty: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (t, c, lit) in chips {
        t.hash(&mut h);
        (c.0, c.1, c.2).hash(&mut h);
        lit.hash(&mut h);
    }
    dirty.hash(&mut h);
    h.finish() | 1
}

/// The status corner's chips, from the left (SAVED or NOT SAVED last).
fn status_chips(conn: &Conn, pal: &Palette, ui: &UiState) -> Vec<Chip> {
    let st = &conn.st.status;
    let p = &conn.st.project;
    let mut chips: Vec<Chip> = Vec::new();
    if st.show {
        chips.push(("SHOW".into(), pal.accent, true));
    }
    // The CPU headroom, early: the heaviest block, not the average.
    let load = st.cpu_peak.max(st.cpu);
    if load >= CPU_WARN {
        chips.push((
            format!("CPU {:.0}%", load * 100.0),
            if load >= CPU_ALARM {
                Rgb(222, 44, 36)
            } else {
                pal.warn
            },
            true,
        ));
    }
    let sl = &conn.st.setlist;
    if let Some(i) = sl.current {
        chips.push((
            format!("SONG {} OF {}", i + 1, sl.songs.len()),
            pal.text,
            false,
        ));
    }
    if st.recording {
        chips.push((
            format!("REC {}", crate::tempo::format_secs(st.rec_seconds as f64)),
            pal.warn,
            true,
        ));
    }
    // The input clipped in this take (marked on it).
    for (id, n) in &st.rec_clips {
        if let Some(t) = p.track(*id) {
            chips.push((
                format!("CLIP {} {n}", super::widgets::track_name(t).to_uppercase()),
                Rgb(222, 44, 36),
                true,
            ));
        }
    }
    // The recording time the disk has left for the armed inputs.
    if let Some(secs) = st.rec_free_secs {
        let col = if secs < 60.0 {
            Rgb(222, 44, 36)
        } else if secs < crate::recsafety::DISK_WARN_SECS {
            pal.warn
        } else {
            pal.text
        };
        chips.push((
            format!("DISK {}", crate::recsafety::format_free(secs)),
            col,
            secs < crate::recsafety::DISK_WARN_SECS,
        ));
    }
    if st.low_latency {
        chips.push((
            match st.ll_bypassed.len() {
                0 => "LOW LATENCY".to_string(),
                n => format!("LOW LATENCY {n} BYPASSED"),
            },
            pal.warn,
            true,
        ));
    }
    // 1.5.0 recmode: the record mode (FROM CURSOR is the quiet default),
    // and a rehearsal or review that plays.
    {
        let m = crate::recmode::mode(p);
        if st.rehearsing {
            chips.push(("REHEARSE".into(), pal.warn, true));
        } else if st.reviewing {
            chips.push(("REVIEW".into(), pal.accent, true));
        }
        if m.punches() {
            chips.push((m.rec_label().into(), Rgb(236, 64, 48), st.recording));
        }
        // 1.20 free time: a click on the chip turns it off.
        if let Some(t) = crate::recmode::free_time_chip(p) {
            chips.push((t, pal.warn, true));
        }
    }
    // 1.6.1 outs: what only the listener hears differs from the mix.
    {
        let m = st.monitor;
        if m.mute {
            chips.push(("SPEAKERS MUTED".into(), Rgb(222, 44, 36), true));
        } else if m.dim {
            chips.push(("DIM".into(), pal.warn, true));
        }
        if m.phone {
            chips.push(("PHONE CHECK".into(), pal.accent, true));
        } else if m.mono {
            chips.push(("MONO".into(), pal.accent, true));
        }
        if m.speaker > 0 {
            let names = super::outs_ui::speaker_names(&conn.st);
            chips.push((
                format!(
                    "SPEAKERS {} {}",
                    ["A", "B", "C"][m.speaker.min(2) as usize],
                    names[m.speaker.min(2) as usize]
                ),
                pal.accent,
                false,
            ));
        }
        let on: Vec<String> = p
            .cues
            .iter()
            .enumerate()
            .filter(|(_, q)| q.on)
            .map(|(k, _)| (k + 1).to_string())
            .collect();
        if !on.is_empty() {
            chips.push((format!("CUE {}", on.join(" ")), pal.text, false));
        }
    }
    if !st.learning.is_empty() {
        chips.push((
            format!("LEARN {}", st.learning.to_uppercase()),
            pal.accent,
            true,
        ));
    }
    if st.groups_off {
        chips.push(("GROUPS OFF".into(), pal.warn, false));
    }
    // 1.17 drums: a kit change left notes silent (a click fits them).
    if let Some((_, n, _)) = &conn.st.kit_notice {
        chips.push((format!("{KIT_CHIP} {n} SILENT"), pal.warn, true));
    }
    // 1.6.2 folders: tracks out of sight (a click opens TRACKS).
    let hidden = p.hidden_count();
    if hidden > 0 {
        chips.push((format!("HIDDEN {hidden}"), pal.text, false));
    }
    match st.auto_mode {
        crate::ipc::AutoMode::Touch => chips.push(("AUTO TOUCH".into(), pal.accent, true)),
        crate::ipc::AutoMode::Latch => chips.push(("AUTO LATCH".into(), pal.accent, true)),
        _ => {}
    }
    if p.looping.on && p.looping.end > p.looping.start {
        let tm = &conn.st.tm;
        let at = |b: f64| {
            if tm.free {
                crate::tempo::format_secs(b)
            } else {
                let (bar, beat, _) = tm.bar_of(b);
                format!("{}.{}", bar + 1, beat + 1)
            }
        };
        chips.push((
            format!(
                "LOOP {} TO {}  ·  {}",
                at(p.looping.start),
                at(p.looping.end),
                super::clock::length(tm, p.looping.start, p.looping.end).to_uppercase()
            ),
            pal.text,
            false,
        ));
    }
    // MIDI clock in: following a drum machine or sampler.
    if !st.clock_in.is_empty() {
        let (col, lit) = if st.clock_in.starts_with("FOLLOWING") {
            (pal.accent, true)
        } else if st.clock_in == "NO CLOCK" {
            (pal.warn, false)
        } else {
            (pal.text, false)
        };
        chips.push((st.clock_in.clone(), col, lit));
    }
    // Where MIDI from a keyboard goes (the engine's rule: an armed
    // instrument, else the selected one).
    let to = p
        .tracks
        .iter()
        .find(|t| t.arm && t.kind == TrackKind::Instrument)
        .or_else(|| {
            ui.track
                .and_then(|id| p.track(id))
                .filter(|t| t.kind == TrackKind::Instrument)
        });
    if let Some(t) = to {
        chips.push((
            format!(
                "MIDI IN TO {}",
                super::widgets::track_name(t).to_uppercase()
            ),
            pal.text,
            false,
        ));
    }
    // 1.5.1 clock: lengths in bars and time (the punch range, the
    // selected clips) and following the playhead off.
    {
        let tm = &conn.st.tm;
        let m = crate::recmode::mode(p);
        let punch = match m {
            crate::recmode::RecMode::Range if p.punch.end > p.punch.start => {
                Some((p.punch.start, p.punch.end))
            }
            crate::recmode::RecMode::Clip => crate::recmode::clips_span(p, &ui.clips, tm),
            _ => None,
        };
        if let Some((a, b)) = punch {
            chips.push((
                format!("PUNCH {}", super::clock::length(tm, a, b).to_uppercase()),
                Rgb(236, 64, 48),
                false,
            ));
        }
        if !ui.clips.is_empty() {
            if let Some((a, b)) = crate::recmode::clips_span(p, &ui.clips, tm) {
                let n = ui.clips.len();
                chips.push((
                    format!(
                        "{}  ·  {}",
                        if n == 1 {
                            "CLIP".to_string()
                        } else {
                            format!("{n} CLIPS")
                        },
                        super::clock::length(tm, a, b).to_uppercase()
                    ),
                    pal.text,
                    false,
                ));
            }
        }
        if !ui.follow {
            chips.push(("FOLLOW OFF".into(), pal.label, false));
        }
    }
    chips.push(if conn.st.dirty {
        ("NOT SAVED".into(), pal.label, false)
    } else {
        ("SAVED".into(), pal.label, false)
    });
    chips
}

fn draw_status_right(c: &mut Canvas, r: R, chips: &[Chip], pal: &Palette) -> Vec<(R, String)> {
    let mut hits = Vec::new();
    c.gradient(
        r,
        0.0,
        pal.panel.mix(Rgb::BLACK, 0.05),
        pal.panel.mix(Rgb::BLACK, 0.2),
    );
    c.rect(R::new(r.x, r.y, r.w, 1.0), Rgb::BLACK, 0.5);
    let size = 8.5;
    // The version, quiet at the far right.
    let ver = format!("NIRUDAW {VERSION}");
    let vw = c.text_width(Face::Sans, 8.0, &ver, 0.0);
    let mut x = r.right() - 8.0;
    if r.w > 400.0 {
        c.text(
            Face::Sans,
            8.0,
            x,
            r.y + (r.h - 8.0 * 1.2) * 0.5,
            Align::Right,
            pal.label,
            0.55,
            &ver,
        );
        x -= vw + 12.0;
    }
    let y = r.y + 4.0;
    for (text, col, lit) in chips.iter().map(|(t, c, l)| (t.as_str(), *c, *l)) {
        let tw = c.text_width(Face::Sans, size, text, 0.0) + 14.0;
        if x - tw < r.x + 6.0 {
            break;
        }
        let cr = R::new((x - tw).round(), y, tw.round(), r.h - 7.0);
        if lit {
            c.rrect(cr, 3.0, col, 0.2);
        } else {
            c.rrect(cr, 3.0, Rgb::BLACK, 0.18);
        }
        c.rrect_stroke(
            cr.shrink(0.5),
            3.0,
            if lit { col } else { pal.edge },
            0.8,
            1.0,
        );
        c.text(
            Face::Sans,
            size,
            cr.cx(),
            cr.y + (cr.h - size * 1.2) * 0.5,
            Align::Center,
            if lit { col } else { pal.label },
            1.0,
            text,
        );
        hits.push((cr, text.to_string()));
        x = cr.x - 6.0;
    }
    hits
}

/// 1.17 drums: the FIT TO KIT? chip's words (and its click's).
const KIT_CHIP: &str = "FIT TO KIT?";

/// NIRUDAW's version (shown dim in the status line, the keys card and
/// Settings).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The DSP load (the heaviest block) where the CPU warning shows, and
/// where it turns red: a real device drops out near 100 %.
pub const CPU_WARN: f32 = 0.70;
pub const CPU_ALARM: f32 = 0.85;

/// What show mode locks of a key (its default form, after the changed
/// keys were mapped back): None when the key is free.
pub fn show_locked_key(k: &KeyEvent) -> Option<&'static str> {
    let ch = k.ch().map(|c| c.to_ascii_lowercase());
    let plain = !k.ctrl && !k.alt;
    match (k.key, ch) {
        (Some(Key::Delete), _) | (Some(Key::Backspace), _) if !k.alt => Some("deleting"),
        (_, Some('z')) if k.ctrl => Some("undo"),
        (_, Some('y')) if k.ctrl => Some("redo"),
        (_, Some('x')) if k.ctrl => Some("cut"),
        (_, Some('o')) if k.ctrl => Some("opening another project"),
        (_, Some('t')) if k.ctrl && k.alt && k.shift => Some("trigger"), // 1.13.0 trigger
        (_, Some('t')) if k.ctrl => Some("a new track"),
        (_, Some('b')) if k.ctrl && k.alt => Some("bass follow"), // 1.12.0 bass-follow
        (_, Some('b')) if k.ctrl => Some("a new bus"),
        (_, Some('g')) if k.ctrl && k.shift && !k.alt => Some("a new folder"),
        (_, Some('d')) if k.ctrl && k.alt => Some("a new track"),
        (_, Some('n')) if plain && !k.shift => Some("a new track"),
        (_, Some('s')) if k.ctrl && k.shift => Some("opening another project"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1.5.2 perf-ui
    fn pace(fps: u32) -> Pace {
        let mut p = Pace::new();
        p.fixed = None;
        p.battery = false;
        p.set_fps(fps);
        p
    }

    /// The frame rate follows the profile, drops to 20 on battery, steps
    /// down while frames are slow and back up when they are cheap, and
    /// never goes under what the meters need.
    #[test]
    fn the_frame_rate_adapts_but_not_below_the_meters() {
        let mut p = pace(30);
        assert_eq!(p.interval_ms(), 33);
        p.battery = true;
        assert_eq!(p.interval_ms(), 50);
        p.battery = false;
        // Slow frames (25 ms of CPU each at 30 fps) while playing.
        for _ in 0..400 {
            p.frame(Duration::from_millis(25), true);
        }
        assert_eq!(p.now, crate::machine::MIN_FPS);
        assert_eq!(p.interval_ms(), 50);
        // Stopped frames do not count.
        p.frame(Duration::from_millis(1), false);
        assert_eq!(p.now, crate::machine::MIN_FPS);
        // Cheap again: back up to the profile's rate, not past it.
        for _ in 0..400 {
            p.frame(Duration::from_micros(500), true);
        }
        assert_eq!(p.now, 30);
        // A profile can not set a rate under the meters' either.
        let p = pace(5);
        assert_eq!(p.fps, crate::machine::MIN_FPS);
        // NIRUDAW_FPS: nothing changes it.
        let mut p = pace(30);
        p.fixed = Some(60);
        p.now = 60;
        p.set_fps(24);
        p.battery = true;
        for _ in 0..100 {
            p.frame(Duration::from_millis(40), true);
        }
        assert_eq!(p.interval_ms(), 16);
    }

    /// The status corner is drawn again only when what it shows changes.
    #[test]
    fn the_status_corner_look_follows_its_chips() {
        let pal = Palette::from_theme(&niruaudio::gui::theme::resolve("").colors);
        let a = vec![("SAVED".to_string(), pal.label, false)];
        let mut b = a.clone();
        assert_eq!(chips_look(&a, false), chips_look(&b, false));
        assert_ne!(chips_look(&a, false), chips_look(&a, true));
        b[0].2 = true;
        assert_ne!(chips_look(&a, false), chips_look(&b, false));
        b = vec![("NOT SAVED".to_string(), pal.label, false)];
        assert_ne!(chips_look(&a, false), chips_look(&b, false));
    }

    #[test]
    fn the_top_bar_fits_a_small_laptop() {
        let l = top_layout(1366.0);
        // Nothing overlaps and the project name keeps some room.
        assert!(l.tabs[3].right() < l.back.x);
        assert!(l.click.right() < l.lcd.x);
        assert!(l.tabs[3].right() < l.tools.x && l.tools.right() < l.back.x);
        assert!(l.redo.right() < l.project.x);
        assert!(l.project.w > 120.0, "project room {}", l.project.w);
        assert!(l.gear.right() <= 1366.0);
        let big = top_layout(1920.0);
        assert!(big.logo.w > 0.0 && big.project.w > l.project.w);
    }

    /// 1.6.5 ui: from a wide screen down to 640 pixels (a Record window
    /// beside a detached Mix), no two parts of the top bar overlap and
    /// all stay inside the window; play, stop, rec, loop, click, the
    /// position, the CPU lamp and the gear are always there.
    #[test]
    fn the_top_bar_never_overlaps_at_any_width() {
        let mut wd = 640.0;
        while wd <= 2600.0 {
            let l = top_layout(wd);
            let mut parts: Vec<(&str, R)> = vec![
                ("logo", l.logo),
                ("back", l.back),
                ("play", l.play),
                ("stop", l.stop),
                ("rec", l.rec),
                ("recmode", l.recmode),
                ("loop", l.loop_),
                ("click", l.click),
                ("tools", l.tools),
                ("lcd", l.lcd),
                ("undo", l.undo),
                ("redo", l.redo),
                ("cpu", l.cpu),
                ("gear", l.gear),
            ];
            for (i, t) in l.tabs.iter().enumerate() {
                parts.push((["tab1", "tab2", "tab3", "tab4"][i], *t));
            }
            if l.project.w > 40.0 {
                parts.push(("project", l.project));
            }
            for (n, r) in &parts {
                if r.w <= 0.0 {
                    continue;
                }
                assert!(r.x >= 0.0 && r.right() <= wd, "{n} outside at {wd}");
            }
            for (i, (a, ra)) in parts.iter().enumerate() {
                for (b, rb) in &parts[i + 1..] {
                    if ra.w <= 0.0 || rb.w <= 0.0 {
                        continue;
                    }
                    // REC MODE sits against REC on purpose (3 px).
                    let pad = if (*a, *b) == ("rec", "recmode") {
                        3.5
                    } else {
                        0.0
                    };
                    let apart = ra.right() - pad <= rb.x
                        || rb.right() <= ra.x
                        || ra.bottom() <= rb.y
                        || rb.bottom() <= ra.y;
                    assert!(apart, "{a} and {b} overlap at {wd}: {ra:?} {rb:?}");
                }
            }
            for (n, r) in [
                ("play", l.play),
                ("stop", l.stop),
                ("rec", l.rec),
                ("loop", l.loop_),
                ("click", l.click),
                ("tools", l.tools),
                ("lcd", l.lcd),
                ("cpu", l.cpu),
                ("gear", l.gear),
            ] {
                assert!(r.w > 0.0, "{n} missing at {wd}");
            }
            // The cells inside the LCD stay inside it.
            for r in [l.tempo, l.meter, l.count, l.pre] {
                assert!(r.w <= 0.0 || (r.x >= l.lcd.x && r.right() <= l.lcd.right() + 0.5));
            }
            wd += 1.0;
        }
        // At 860 pixels (the owner's Record window beside Mix) the tempo
        // and the project label still show.
        let l = top_layout(860.0);
        assert!(l.tempo.w > 0.0 && l.project.w >= 60.0, "{:?}", l.project);
    }

    #[test]
    fn every_top_control_is_found_where_it_is_drawn() {
        let l = top_layout(1366.0);
        assert_eq!(top_hit(&l, l.play.cx(), l.play.cy()), Some(TopHit::Play));
        assert_eq!(top_hit(&l, l.tempo.cx(), l.tempo.cy()), Some(TopHit::Tempo));
        assert_eq!(top_hit(&l, l.lcd.x + 20.0, l.lcd.cy()), Some(TopHit::Lcd));
        // 1.5.0: the REC MODE chip against REC, before LOOP.
        assert_eq!(top_hit(&l, l.rec.cx(), l.rec.cy()), Some(TopHit::Rec));
        assert_eq!(
            top_hit(&l, l.recmode.cx(), l.recmode.cy()),
            Some(TopHit::RecMode)
        );
        assert!(l.rec.right() <= l.recmode.x + 0.5 && l.recmode.right() < l.loop_.x);
        assert_eq!(
            top_hit(&l, l.arrows[2].cx(), l.arrows[2].cy()),
            Some(TopHit::Arrow(2))
        );
        assert_eq!(
            top_hit(&l, l.tabs[1].x + 5.0, l.tabs[1].cy()),
            Some(TopHit::Tab(1))
        );
        // 1.11.0 tools: TOOLS after the tabs at every width, with room
        // for its name from a laptop up.
        assert_eq!(top_hit(&l, l.tools.cx(), l.tools.cy()), Some(TopHit::Tools));
        assert!(l.tools.w >= 48.0);
        for wd in [640.0, 860.0, 1100.0, 1366.0, 1920.0] {
            let l = top_layout(wd);
            assert!(l.tools.w >= 26.0, "{wd}");
            assert_eq!(top_hit(&l, l.tools.cx(), l.tools.cy()), Some(TopHit::Tools));
        }
    }
}

/// The tempo typed in the top bar at play position `beat` (1.5.1): it
/// sets the tempo point that governs the position. Inside a ramp it is
/// the tempo at the bar the position is in: a point there that the ramp
/// glides through (both ramp ends keep their tempo), or the ramp's own
/// start when the position is in its first bar.
pub(crate) fn type_tempo(t: &mut crate::model::Time, rate: u32, beat: f64, bpm: f64) {
    let i = t.tempo.iter().rposition(|x| x.beat <= beat).unwrap_or(0);
    let tm = crate::tempo::TempoMap::new(t, rate);
    let ramp = t.tempo.get(i).is_some_and(|x| x.ramp) && i + 1 < t.tempo.len();
    if ramp && tm.ramping_at(beat) {
        let bar = tm.bar_start(tm.bar_of(beat).0);
        if bar > t.tempo[i].beat + 1e-9 && bar < t.tempo[i + 1].beat - 1e-9 {
            t.tempo.insert(
                i + 1,
                crate::model::TempoPoint {
                    beat: bar,
                    bpm,
                    ramp: true,
                },
            );
            return;
        }
    }
    if let Some(tp) = t.tempo.get_mut(i) {
        tp.bpm = bpm;
    }
}

#[cfg(test)]
mod type_tempo_tests {
    use super::type_tempo;
    use crate::model::{TempoPoint, Time};

    fn tp(beat: f64, bpm: f64, ramp: bool) -> TempoPoint {
        TempoPoint { beat, bpm, ramp }
    }

    /// Outside a ramp the point before the position changes; inside one
    /// the ramp bends through the typed tempo at the position's bar and
    /// keeps both ends.
    #[test]
    fn typing_a_tempo_inside_a_ramp_sets_it_at_that_bar() {
        let mut t = Time {
            tempo: vec![
                tp(0.0, 100.0, false),
                tp(16.0, 80.0, true),
                tp(48.0, 140.0, false),
            ],
            ..Time::default()
        };
        type_tempo(&mut t, 48000, 5.0, 90.0);
        assert_eq!(t.tempo[0].bpm, 90.0);
        type_tempo(&mut t, 48000, 30.5, 120.0);
        assert_eq!(
            t.tempo,
            vec![
                tp(0.0, 90.0, false),
                tp(16.0, 80.0, true),
                tp(28.0, 120.0, true),
                tp(48.0, 140.0, false)
            ]
        );
        let tm = crate::tempo::TempoMap::new(&t, 48000);
        assert!((tm.bpm_at(28.0) - 120.0).abs() < 1e-9);
        // In the ramp's first bar: its start.
        type_tempo(&mut t, 48000, 17.0, 84.0);
        assert_eq!(t.tempo[1], tp(16.0, 84.0, true));
    }
}
