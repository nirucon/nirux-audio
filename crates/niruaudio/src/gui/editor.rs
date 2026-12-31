//! The NIRUX deck editor, shared by every NIRUX audio plugin.
//!
//! A plugin describes its controls (`EditorSpec`); the kit draws the
//! faceplate, the header with the retro LCD preset display, A/B and SAVE,
//! the menus and every control, in the colours of the desktop theme.
//!
//! Drawing is retained: the static faceplate is drawn once per theme and
//! size, and a frame only redraws the controls whose look changed (a knob
//! that moved, a needle, the reels). An idle editor draws nothing.
use super::canvas::{copy_rect, crop, paste, Align, Canvas, Face, Fonts, R};
use super::filebrowser::{BHit, Browser, Cmd, Files, Out, Target};
use super::keys::{Key, KeyEvent};
use super::settings::Settings;
pub use super::theme::Palette as ThemePalette;
use super::theme::{self, Palette, Resolved, Rgb};
use crate::browser::{self, NameList, Walk};
use crate::param::{Kind, ParamInfo};
use crate::plugin::PluginInfo;
use crate::preset::{self, Preset};
use crate::shared::{Gesture, Meters, Shared};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

pub const HEADER: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MeterSource {
    Input,
    Output,
}

#[derive(Clone, Debug)]
pub enum Widget {
    /// An engraved frame with a title.
    Group { rect: R, label: &'static str },
    /// A knob centred at (x, y) with diameter `size`.
    Knob {
        param: usize,
        x: f32,
        y: f32,
        size: f32,
        label: &'static str,
    },
    /// A row of buttons, one per choice.
    Switch {
        param: usize,
        rect: R,
        label: &'static str,
    },
    /// An on/off button with a lamp.
    Toggle {
        param: usize,
        rect: R,
        label: &'static str,
    },
    /// An analogue VU meter.
    Vu {
        meter: MeterSource,
        rect: R,
        label: &'static str,
    },
    /// A gain reduction lamp row.
    Reduction { rect: R },
    /// Two tape reels behind smoked glass; `speed_param` turns them faster.
    Reels { rect: R, speed_param: Option<usize> },
    /// A display the plugin draws itself (`Plugin::draw_display`).
    Display { rect: R, id: u32 },
    /// A file chosen from a library (`Plugin::strings` slot `slot`): click
    /// for the library, import single files or zip archives into it.
    File {
        slot: usize,
        rect: R,
        label: &'static str,
        /// File extensions without the dot ("nam", "wav").
        exts: &'static [&'static str],
        /// The library folder under ~/.local/share/nirux-audio/.
        library: &'static str,
        /// A web page to get files from: (menu label, URL).
        link: Option<(&'static str, &'static str)>,
    },
}

pub type DrawFn = fn(u32, &mut Canvas, R, &Shared, &Palette);
/// A row a standalone app adds to the top of the gear menu
/// (`EditorSpec::app_menu`): a title, or a choice the app gets back by
/// its `id` (`EditorSpec::app_pick`).
#[derive(Clone, Debug, PartialEq)]
pub struct AppMenuRow {
    pub label: String,
    pub header: bool,
    pub checked: bool,
    pub id: u32,
}
/// `EditorSpec::app_menu`: the app's rows now (asked each time the menu
/// opens).
pub type AppMenuFn = fn() -> Vec<AppMenuRow>;
/// `EditorSpec::app_pick`: a row of `app_menu` was chosen.
pub type AppPickFn = fn(u32);
/// `EditorSpec::param_menu`: the plugin's own rows for a right click on
/// the control of a parameter (MIDI LEARN), asked each time; empty: the
/// kit's own right click (a knob's value entry).
pub type ParamMenuFn = fn(&Shared, usize) -> Vec<AppMenuRow>;
/// `EditorSpec::param_pick`: a row of `param_menu` was chosen for a
/// parameter.
pub type ParamPickFn = fn(&Shared, usize, u32);
pub type LookFn = fn(u32, &Shared) -> u64;
/// Draws a display's overlay (a playhead) over its cached content and
/// returns the rectangles it covered (`Plugin::draw_display_overlay`).
pub type OverlayFn = fn(u32, &mut Canvas, R, &Shared, &Palette) -> Vec<R>;
pub type BackgroundFn = fn(u32, &mut Canvas, R, &Palette);
pub type MouseFn = fn(u32, MouseEvent, f32, f32, R, &Shared) -> bool;
/// Help for the spot under the mouse in a display: (id, x, y, rect, shared).
pub type HelpFn = fn(u32, f32, f32, R, &Shared) -> Option<String>;
/// The LCD's note under the preset name (`Plugin::lcd_note`).
pub type NoteFn = fn(&Shared) -> String;
/// A key for the plugin's displays (`Plugin::display_key`): true when taken.
pub type KeyFn = fn(&KeyEvent, &Shared) -> bool;
/// A key let go (`EditorSpec::key_up`): its unshifted keysym. Auto-repeat
/// is filtered out: this comes once, when the key is really released.
/// `KEYS_ALL_UP` when the window lost the keyboard focus: every key counts
/// as let go (their releases go to another window).
pub type KeyUpFn = fn(u32, &Shared);
/// `KeyUpFn`'s keysym when the window lost the keyboard focus.
pub const KEYS_ALL_UP: u32 = u32::MAX;
/// Lays the editor out for a new logical size (`EditorSpec::layout`):
/// `spec.width` and `spec.height` are already set to it, the function
/// moves the widget rects and the page tabs (never adds or removes
/// widgets).
pub type LayoutFn = fn(&mut EditorSpec, f32, f32);

/// The sizes the editor is drawn at (the gear menu offers the first six).
pub const SCALE_STEPS: [f32; 9] = [0.75, 0.9, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// The smallest scale a top-level window shrinks the editor to when not
/// even the smallest step fits (a small tile of a tiling window manager).
pub const MIN_FIT_SCALE: f32 = 0.5;

/// The scale step for a top-level window of `device` pixels: the largest
/// step at which the natural size fits, else the largest at which the
/// minimum size fits, else the scale (in 0.05 steps, down to
/// `MIN_FIT_SCALE`) at which the minimum size fits; never above `cap` (a
/// scale the user chose in config.toml).
pub fn choose_scale(
    natural: (f32, f32),
    min: (f32, f32),
    device: (u32, u32),
    cap: Option<f32>,
) -> f32 {
    let (w, h) = (device.0 as f32 + 0.01, device.1 as f32 + 0.01);
    let steps = || {
        SCALE_STEPS
            .iter()
            .copied()
            .filter(move |s| cap.is_none_or(|c| *s <= c + 1e-3))
    };
    let fits = |size: (f32, f32), s: f32| (size.0 * s).round() <= w && (size.1 * s).round() <= h;
    steps()
        .rfind(|&s| fits(natural, s))
        .or_else(|| steps().rfind(|&s| fits(min, s)))
        .unwrap_or_else(|| {
            // A tile smaller than the editor at its smallest step: shrink
            // it to fit rather than cut it off.
            let f = (w / min.0).min(h / min.1);
            ((f * 20.0).floor() / 20.0).clamp(MIN_FIT_SCALE, SCALE_STEPS[0])
        })
}

/// The logical size for `device` pixels at scale `s` (whole pixels, at
/// least `min`).
pub fn logical_size(device: (u32, u32), s: f32, min: (f32, f32)) -> (f32, f32) {
    (
        (device.0 as f32 / s + 1e-3).floor().max(min.0),
        (device.1 as f32 / s + 1e-3).floor().max(min.1),
    )
}

/// The mouse in a plugin display (`Plugin::display_mouse`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseEvent {
    /// Button 1 left, 2 middle, 3 right; `shift` held.
    Down {
        button: u8,
        shift: bool,
        double: bool,
    },
    /// Moved with a button held after a handled Down.
    Drag,
    Up,
    /// Scrolled: > 0 is up.
    Wheel {
        dy: f32,
        shift: bool,
    },
    /// Moved without a button (hover).
    Move,
}

#[derive(Clone, Debug, Default)]
pub struct EditorSpec {
    pub width: f32,
    pub height: f32,
    /// A short line under the logo ("VINTAGE TAPE MACHINE").
    pub tagline: &'static str,
    /// The name the header logo shows instead of the plugin's name
    /// (a name with spaces where the plugin name has none); None: the name.
    pub logo: Option<&'static str>,
    pub widgets: Vec<Widget>,
    /// Draws `Widget::Display` (filled in from the plugin by the wrappers).
    pub draw: Option<DrawFn>,
    pub look: Option<LookFn>,
    /// Draws the still parts of `Widget::Display` into the faceplate.
    pub draw_background: Option<BackgroundFn>,
    /// Mouse handling for `Widget::Display`.
    pub mouse: Option<MouseFn>,
    /// Hover help for a spot in `Widget::Display`.
    pub help: Option<HelpFn>,
    /// Choosing a preset leaves the data words (a drum machine's patterns)
    /// as they are; the plugin offers its own way to load them.
    pub presets_keep_data: bool,
    /// Text slots presets carry: (slot, key) (`Plugin::preset_strings`).
    pub preset_strings: Vec<(usize, &'static str)>,
    /// The LCD's note under the preset name.
    pub note: Option<NoteFn>,
    /// Pages: the names of the tabs (empty: one page, no tabs). The tabs
    /// are drawn as a row of buttons in `page_tabs`.
    pub pages: &'static [&'static str],
    pub page_tabs: R,
    /// A standalone app's own rows at the top of the gear menu (the audio
    /// input of an effect app); None: none. Chosen rows go to `app_pick`.
    pub app_menu: Option<AppMenuFn>,
    pub app_pick: Option<AppPickFn>,
    /// The `Shared::scope` slot that holds the current page, so the plugin
    /// can read it and switch pages itself.
    pub page_slot: usize,
    /// The page of each widget, by index (missing or `ALL_PAGES`: shown on
    /// every page).
    pub widget_page: Vec<u8>,
    /// More pages than tabs (0: one page per tab): pages past the tabs
    /// belong to a tab (`page_tab`), such as one page per pad that all
    /// light a PAD tab.
    pub page_count: usize,
    /// The tab page `p` lights (None: tab `p`).
    pub page_tab: Option<PageTabFn>,
    /// The page a click on tab `t` shows (None: page `t`).
    pub tab_page: Option<TabPageFn>,
    /// Files may be dropped on the editor also when it is embedded in a
    /// host's window (XDND; a top-level window always takes them).
    pub accept_drops: bool,
    /// The smallest logical size a top-level window may get (0: the
    /// natural size `width` x `height` is also the minimum).
    pub min_width: f32,
    pub min_height: f32,
    /// For a top-level window that fills any size: lays the editor out
    /// for a new logical size. Without it the editor keeps its size,
    /// scaled by the best step and centred.
    pub layout: Option<LayoutFn>,
    /// Keys for the plugin's displays (`Plugin::display_key`).
    pub key: Option<KeyFn>,
    /// Keys let go (for "hold to listen" keys); None: not wanted.
    pub key_up: Option<KeyUpFn>,
    /// A display's overlay: when only `overlay_look` changes, the kit
    /// restores the overlay's old rectangles from the display's cached
    /// content and draws the overlay again, uploading only those strips
    /// (a moving playhead over a waveform redraws nothing else).
    pub overlay: Option<OverlayFn>,
    pub overlay_look: Option<LookFn>,
    /// Frames a second wanted now (`Plugin::frame_rate`; 0: the kit's pace).
    pub frame_rate: Option<FrameRateFn>,
    /// A modal display (a help sheet over the editor): while this returns
    /// a display id, only that display is drawn and hit (the header still
    /// works). Displays on `MODAL_PAGE` are shown only then.
    pub modal: Option<ModalFn>,
    /// A standalone app's window title ends in " *" while the sound
    /// differs from its saved preset (`Shared::modified`).
    pub title_modified: bool,
    /// The hardware knobs (`Plugin::hw_knobs`, filled in by the kit): a
    /// knob control of a K parameter shows its small "K1" tag.
    pub hw_knobs: &'static [crate::hw::HwKnob],
    /// Where the kit draws a compact strip of the eight knobs ("K1
    /// DARKNESS ..."), for plugins whose K controls are drawn in their
    /// own displays or spread over pages (zero width: no strip).
    pub hw_strip: R,
    /// A right click on a knob, switch or toggle opens a menu of the
    /// plugin's rows for its parameter (a knob's first row types a
    /// value); None or no rows: as before.
    pub param_menu: Option<ParamMenuFn>,
    pub param_pick: Option<ParamPickFn>,
}

/// `EditorSpec::modal`.
pub type ModalFn = fn(&Shared) -> Option<u32>;

/// `EditorSpec::page_tab`: the tab a page lights.
pub type PageTabFn = fn(usize) -> usize;
/// `EditorSpec::tab_page`: the page a tab shows when clicked.
pub type TabPageFn = fn(usize, &Shared) -> usize;

/// `EditorSpec::widget_page`: shown only as the modal display.
pub const MODAL_PAGE: u8 = 254;

/// `Plugin::frame_rate`.
pub type FrameRateFn = fn(&Shared) -> u32;

/// `EditorSpec::widget_page`: the widget is on every page.
pub const ALL_PAGES: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Widget(usize),
    /// A page tab.
    Page(usize),
    Display(usize),
    Segment(usize, usize),
    Prev,
    Next,
    Lcd,
    SlotA,
    SlotB,
    Save,
    Gear,
    /// The favorite star in the LCD.
    Star,
    Menu(usize),
}

/// Where a preset was picked in the browser: what the arrows step through
/// afterwards.
#[derive(Clone, Debug, PartialEq)]
enum Src {
    All,
    Category,
    Favorites,
    Recent,
    Tag(String),
    Search(String),
}

/// A page of the preset browser.
#[derive(Clone, Debug, PartialEq)]
enum View {
    Top,
    All,
    Category(String),
    Tags,
    Tag(String),
    Favorites,
    Recent,
}

/// Keys that move in menus and between presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Preset(usize, Src),
    Scale(f32),
    /// A standalone app's window: "fill" or "float".
    AppWindow(&'static str),
    /// A row of the app's own (`EditorSpec::app_menu`).
    App(u32),
    Theme(String),
    Animate,
    OpenFolder,
    Delete(usize),
    /// A command of the file browser's menus.
    File(Cmd),
    /// Type a new name for place `i` in the LCD.
    RenamePlace(usize),
    /// A page of the preset browser.
    View(View),
    /// Type in the LCD to find presets.
    Search,
    /// Add the current preset to the favorites or remove it.
    Favorite,
    /// Type a value for a parameter (a knob's right-click menu).
    Value(usize),
    /// A row of `EditorSpec::param_menu` for a parameter.
    Param(usize, u32),
    None,
}

/// A menu row. A tab in the label puts the rest at the right, dimmed
/// (a category, a count).
#[derive(Clone, Debug)]
struct Item {
    label: String,
    header: bool,
    checked: bool,
    act: Act,
}

fn head(label: impl Into<String>) -> Item {
    Item {
        label: label.into(),
        header: true,
        checked: false,
        act: Act::None,
    }
}

fn row(label: impl Into<String>, act: Act) -> Item {
    Item {
        label: label.into(),
        header: false,
        checked: false,
        act,
    }
}

/// The category a preset is listed under (user presets: "User").
/// The category a preset is listed under: its own (user presets get
/// "User" or their subfolder from `preset::list_user`).
fn cat_of(p: &Preset) -> String {
    if p.factory || !p.category.trim().is_empty() {
        p.category.clone()
    } else {
        "User".into()
    }
}

#[derive(Clone, Debug)]
struct Menu {
    items: Vec<Item>,
    rect: R,
    scroll: usize,
    rows: usize,
    hover: Option<usize>,
}

const ROW: f32 = 19.0;
/// The width of the favorite star in the LCD.
const STAR: f32 = 18.0;

#[derive(Clone, Debug)]
enum Entry {
    Value {
        param: usize,
        text: String,
    },
    SaveAs {
        text: String,
    },
    /// Text for a plugin's text slot (`Shared::request_text`).
    Text {
        prompt: String,
        slot: usize,
        text: String,
    },
    /// Finding presets; the menu shows the hits as you type.
    Search {
        text: String,
    },
    /// A new name for a place of the file browser.
    PlaceName {
        index: usize,
        text: String,
    },
}

struct Drag {
    widget: usize,
    param: usize,
    start_y: f32,
    start_n: f32,
    fine: bool,
}

/// What a control looked like when last drawn, to skip unchanged ones.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    None,
    /// A control's value, hover, drag and its hardware knob's state.
    Value(u32, bool, bool, u8),
    Needle(i32, bool),
    Lamps(u32),
    Reels(i32),
    Header(String),
    Display(u64),
    /// The page tabs: the page and what the mouse is over.
    Tabs(usize, Option<Hit>),
}

pub struct Editor {
    spec: EditorSpec,
    info: &'static PluginInfo,
    params: &'static [ParamInfo],
    shared: Arc<Shared>,
    factory: Vec<Preset>,
    user: Vec<Preset>,
    /// Per preset (factory then user): its category and the text a search
    /// looks in.
    cats: Vec<String>,
    hay: Vec<String>,
    /// More presets than a flat menu holds: the menu opens on categories
    /// and the arrows step within a category.
    large: bool,
    favorites: NameList,
    recent: NameList,
    /// What the arrows step through (None: the category or everything).
    walk: Option<Walk>,
    /// The open menu is the preset browser (typing starts a search).
    menu_presets: bool,
    pub settings: Settings,
    theme: Resolved,
    pal: Palette,
    theme_stamp: Vec<Option<std::time::SystemTime>>,
    theme_checked: Instant,
    fonts: Fonts,
    base: Pixmap,
    frame: Pixmap,
    /// What the window shows (the frame as last uploaded): `tick` sends
    /// only the pixels that differ from it.
    shown: Pixmap,
    looks: Vec<Look>,
    /// Per display with an overlay: its content as last drawn (device
    /// pixels at x, y), the overlay's rectangles and look.
    content: Vec<Option<(Pixmap, i32, i32)>>,
    over_rects: Vec<Vec<R>>,
    over_looks: Vec<u64>,
    header_look: Look,
    tabs_look: Look,
    /// The page the faceplate was drawn for.
    page: usize,
    full: bool,
    /// The modal display shown at the last draw.
    modal_was: Option<u32>,
    /// The hardware knobs' strip as last drawn (`EditorSpec::hw_strip`).
    hw_strip_look: Option<u32>,
    // Interaction.
    mouse: (f32, f32),
    hover: Option<Hit>,
    drag: Option<Drag>,
    /// A plugin display that took a mouse press (gets Drag and Up).
    display_drag: Option<usize>,
    last_click: Option<(Hit, Instant)>,
    menu: Option<Menu>,
    entry: Option<Entry>,
    message: Option<(String, Instant)>,
    slots: [Option<Vec<f32>>; 2],
    slot: usize,
    // Animation.
    reel_angle: f32,
    activity: u32,
    active_until: Instant,
    last_tick: Instant,
    needles: [f32; 2],
    peak_hold: [Instant; 2],
    born: Instant,
    region: Option<(Pixmap, i32, i32)>,
    sprites: Vec<Pixmap>,
    reel_clock: f32,
    status_seen: u64,
    /// When the mouse came to rest on the hovered control (for help).
    hover_since: Instant,
    help_shown: bool,
    pub resize_to: Option<(u32, u32)>,
    pub want_focus: bool,
    pub want_open: Option<std::path::PathBuf>,
    /// The file browser, when open, and what it keeps between opens.
    browser: Option<Browser>,
    files: Option<Files>,
    /// When the places file was last checked for changes.
    places_checked: Instant,
    /// The browser control whose help the LCD showed last.
    browser_help: Option<BHit>,
    /// Ctrl and Alt held with the key being handled.
    mods: (bool, bool),
    /// The spec's own size (before a layout changed it).
    natural: (f32, f32),
    /// A top-level window: its size in device pixels (the editor fills
    /// it), the scale step chosen for it and where the editor sits in it.
    device: Option<(u32, u32)>,
    fit_scale: Option<f32>,
    off: (i32, i32),
    /// A standalone app's main window (the gear menu offers the window mode).
    toplevel: bool,
}

fn pixmap(w: u32, h: u32) -> Pixmap {
    Pixmap::new(w.max(1), h.max(1)).expect("pixmap")
}

impl Editor {
    pub fn new(
        spec: EditorSpec,
        info: &'static PluginInfo,
        params: &'static [ParamInfo],
        factory_texts: &'static [&'static str],
        shared: Arc<Shared>,
        auto_scale: f32,
    ) -> Self {
        let mut settings = Settings::load();
        if !settings.scale_set {
            settings.scale = auto_scale;
        }
        let theme = theme::resolve(&settings.theme);
        let pal = Palette::from_theme(&theme.colors);
        let factory = factory_texts
            .iter()
            .map(|t| preset::parse_preset(params, t, true))
            .collect();
        let n = spec.widgets.len();
        let natural = (spec.width, spec.height);
        let mut e = Editor {
            spec,
            info,
            params,
            shared,
            factory,
            user: Vec::new(),
            cats: Vec::new(),
            hay: Vec::new(),
            large: false,
            favorites: NameList::load(Some(browser::favorites_path(info.slug))),
            recent: NameList::load(Some(browser::recent_path(info.slug))),
            walk: None,
            menu_presets: false,
            settings,
            theme,
            pal,
            theme_stamp: theme::stamp(),
            theme_checked: Instant::now(),
            fonts: Fonts::new(),
            base: pixmap(1, 1),
            frame: pixmap(1, 1),
            shown: pixmap(1, 1),
            looks: vec![Look::None; n],
            content: vec![None; n],
            over_rects: vec![Vec::new(); n],
            over_looks: vec![0; n],
            header_look: Look::None,
            tabs_look: Look::None,
            page: 0,
            full: true,
            modal_was: None,
            hw_strip_look: None,
            mouse: (-1.0, -1.0),
            hover: None,
            drag: None,
            display_drag: None,
            last_click: None,
            menu: None,
            entry: None,
            message: None,
            slots: [None, None],
            slot: 0,
            reel_angle: 0.0,
            activity: 0,
            active_until: Instant::now(),
            last_tick: Instant::now(),
            needles: [0.0; 2],
            peak_hold: [Instant::now(); 2],
            born: Instant::now(),
            region: None,
            sprites: Vec::new(),
            reel_clock: 0.0,
            status_seen: 0,
            hover_since: Instant::now(),
            help_shown: false,
            resize_to: None,
            want_focus: false,
            want_open: None,
            browser: None,
            files: None,
            places_checked: Instant::now(),
            browser_help: None,
            mods: (false, false),
            natural,
            device: None,
            fit_scale: None,
            off: (0, 0),
            toplevel: false,
        };
        e.reload_user();
        e.rebuild();
        e
    }

    pub fn scale(&self) -> f32 {
        self.fit_scale.unwrap_or(self.settings.scale)
    }

    /// The size of the drawn editor in device pixels.
    fn content_size(&self) -> (u32, u32) {
        let s = self.scale();
        (
            (self.spec.width * s).round() as u32,
            (self.spec.height * s).round() as u32,
        )
    }

    /// The window size in device pixels (a top-level window: its own
    /// size, unless that is below the editor's minimum).
    pub fn size(&self) -> (u32, u32) {
        let (cw, ch) = self.content_size();
        match self.device {
            Some((w, h)) => (w.max(cw), h.max(ch)),
            None => (cw, ch),
        }
    }

    /// The spec's natural logical size.
    pub fn natural_size(&self) -> (f32, f32) {
        self.natural
    }

    /// The smallest logical size (`EditorSpec::min_width/min_height`, or
    /// the natural size; without a layout always the natural size).
    pub fn min_size(&self) -> (f32, f32) {
        if self.spec.layout.is_none() {
            return self.natural;
        }
        let m = |v: f32, n: f32| if v > 0.0 { v.min(n) } else { n };
        (
            m(self.spec.min_width, self.natural.0),
            m(self.spec.min_height, self.natural.1),
        )
    }

    /// The current logical size of the editor.
    pub fn logical_size(&self) -> (f32, f32) {
        (self.spec.width, self.spec.height)
    }

    /// The spec as laid out now.
    pub fn spec(&self) -> &EditorSpec {
        &self.spec
    }

    /// Make this a standalone app's main window: it fills whatever size
    /// the window gets (`fit`) and the gear menu offers the window mode.
    pub fn set_toplevel(&mut self) {
        self.toplevel = true;
    }

    pub fn is_toplevel(&self) -> bool {
        self.toplevel
    }

    /// The colour around the editor in a larger window (and the window's
    /// background).
    pub fn background(&self) -> Rgb {
        self.pal.chassis_lo
    }

    /// The plugin's short name ("nirutape").
    pub fn slug(&self) -> &'static str {
        self.info.slug
    }

    /// What the editor shares with the plugin.
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// A display edits a text field (`Shared::text_focus`).
    /// For a window title: `Some(modified)` when the spec asks for the
    /// unsaved mark (`EditorSpec::title_modified`).
    pub fn title_mark(&self) -> Option<bool> {
        self.spec.title_modified.then(|| self.shared.modified())
    }

    pub fn shared_text_focus(&self) -> bool {
        self.shared.text_focused()
    }

    /// The window's size in device pixels, when the editor fills it.
    pub fn device_size(&self) -> Option<(u32, u32)> {
        self.device
    }

    /// Fill a top-level window of `w` x `h` device pixels: choose the
    /// scale step, lay the editor out for the new logical size (with
    /// `EditorSpec::layout`) or centre it, and draw everything again.
    pub fn fit(&mut self, w: u32, h: u32) {
        let dev = (w.max(1), h.max(1));
        self.device = Some(dev);
        let cap = self.settings.scale_set.then_some(self.settings.scale);
        let min = self.min_size();
        let s = choose_scale(self.natural, min, dev, cap);
        self.fit_scale = Some(s);
        if self.spec.layout.is_some() {
            let (lw, lh) = logical_size(dev, s, min);
            if (lw, lh) != (self.spec.width, self.spec.height) {
                self.spec.width = lw;
                self.spec.height = lh;
                if let Some(f) = self.spec.layout {
                    f(&mut self.spec, lw, lh);
                }
            }
        }
        // Whatever was open belongs to the old layout.
        if self.menu.take().is_some() {
            self.menu_presets = false;
        }
        let rect = self.browser_rect();
        if let Some(b) = self.browser.as_mut() {
            b.rect = rect;
            b.dirty = true;
        }
        self.drag = None;
        self.hover = None;
        self.rebuild();
        // The window lost what it showed: upload everything again.
        self.shown = pixmap(1, 1);
    }

    /// Fit the current window again (the scale setting changed).
    fn refit(&mut self) {
        if let Some((w, h)) = self.device {
            self.fit(w, h);
        }
    }

    pub fn pixmap(&self) -> &Pixmap {
        &self.frame
    }

    pub fn palette(&self) -> &Palette {
        &self.pal
    }

    fn reload_user(&mut self) {
        self.user = preset::user_dir(self.info.slug)
            .map(|d| preset::list_user(self.params, &d))
            .unwrap_or_default();
        let (cats, hay): (Vec<String>, Vec<String>) = self
            .factory
            .iter()
            .chain(self.user.iter())
            .map(|p| {
                let c = cat_of(p);
                let h = browser::haystack(&p.name, &c, &p.tags, &p.comment);
                (c, h)
            })
            .unzip();
        let mut distinct: Vec<&str> = Vec::new();
        for c in &cats {
            if !distinct.contains(&c.as_str()) {
                distinct.push(c);
            }
        }
        self.large = cats.len() > 48 && distinct.len() > 3;
        self.cats = cats;
        self.hay = hay;
    }

    fn preset_count(&self) -> usize {
        self.factory.len() + self.user.len()
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.presets().position(|p| p.name == name)
    }

    /// The names the arrows step through and their label.
    fn step_names(&self, current: &str) -> (String, Vec<&str>) {
        let bank: Vec<(&str, &str)> = self
            .presets()
            .zip(self.cats.iter())
            .map(|(p, c)| (p.name.as_str(), c.as_str()))
            .collect();
        browser::step_list(&bank, current, self.walk.as_ref(), self.large)
    }

    /// The hits of a search, as preset indices.
    fn search_hits(&self, query: &str) -> Vec<usize> {
        let items: Vec<(&str, &str)> = self
            .presets()
            .zip(self.hay.iter())
            .map(|(p, h)| (p.name.as_str(), h.as_str()))
            .collect();
        browser::search(&items, query)
    }

    /// Indices of the presets in a name list (names not found are skipped).
    fn indices_of(&self, names: &[String]) -> Vec<usize> {
        names.iter().filter_map(|n| self.index_of(n)).collect()
    }

    fn is_favorite(&self) -> bool {
        self.favorites.contains(&self.shared.preset_name())
    }

    /// Tags in use with their counts, by group then label.
    fn tag_counts(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for p in self.presets() {
            for t in &p.tags {
                match out.iter_mut().find(|e| &e.0 == t) {
                    Some(e) => e.1 += 1,
                    None => out.push((t.clone(), 1)),
                }
            }
        }
        out.sort_by_key(|(t, _)| (browser::tag_group(t), browser::tag_label(t).to_lowercase()));
        out
    }

    /// The line under the preset name: its category, the list the arrows
    /// step through when it is another, and the position in it.
    fn lcd_subline(&self) -> (String, String) {
        let (cat, line) = self.lcd_subline_plain();
        let note = self.spec.note.map(|f| f(&self.shared)).unwrap_or_default();
        if note.is_empty() {
            return (cat, line);
        }
        let join = |a: &str| {
            if a.is_empty() {
                note.to_uppercase()
            } else {
                format!("{a} . {}", note.to_uppercase())
            }
        };
        (join(&cat), join(&line))
    }

    fn lcd_subline_plain(&self) -> (String, String) {
        let name = self.shared.preset_name();
        let Some(i) = self.index_of(&name) else {
            return (String::new(), String::new());
        };
        let cat = self
            .cats
            .get(i)
            .map(|c| c.to_uppercase())
            .unwrap_or_default();
        let (label, list) = self.step_names(&name);
        let pos = list
            .iter()
            .position(|n| *n == name)
            .filter(|_| list.len() > 1 && !label.is_empty())
            .map(|k| format!("  {}/{}", k + 1, list.len()))
            .unwrap_or_default();
        if label.is_empty() || label == cat {
            (cat.clone(), format!("{cat}{pos}"))
        } else {
            (cat, format!("{label}{pos}"))
        }
    }

    fn presets(&self) -> impl Iterator<Item = &Preset> {
        self.factory.iter().chain(self.user.iter())
    }

    fn preset_at(&self, i: usize) -> Option<Preset> {
        self.presets().nth(i).cloned()
    }

    /// Redraw the static faceplate (theme or size changed).
    fn rebuild(&mut self) {
        let (w, h) = self.size();
        let (cw, ch) = self.content_size();
        self.off = if self.device.is_some() {
            (((w - cw.min(w)) / 2) as i32, ((h - ch.min(h)) / 2) as i32)
        } else {
            (0, 0)
        };
        self.base = pixmap(w, h);
        self.frame = pixmap(w, h);
        let scale = self.scale();
        if self.device.is_some() {
            let b = self.background();
            self.base
                .fill(tiny_skia::Color::from_rgba8(b.0, b.1, b.2, 255));
        }
        let spec = self.spec.clone();
        let pal = self.pal;
        let info = self.info;
        let params = self.params;
        let origin = self.origin();
        {
            let mut c = Canvas::new(&mut self.base, scale, &mut self.fonts);
            c.origin = origin;
            draw_faceplate(&mut c, &spec, &pal, info);
            for (i, wdg) in spec.widgets.iter().enumerate() {
                if !on_page(&spec, i, self.page) {
                    continue;
                }
                draw_static(&mut c, wdg, &pal, params);
                if let (Widget::Display { rect, id }, Some(bg)) = (wdg, spec.draw_background) {
                    bg(*id, &mut c, *rect, &pal);
                }
            }
        }
        self.sprites = spec
            .widgets
            .iter()
            .find_map(|w| match w {
                Widget::Reels { rect, .. } => Some(reel_centres(*rect).2),
                _ => None,
            })
            .map(|r| reel_sprites(r, scale, &pal, &mut self.fonts))
            .unwrap_or_default();
        self.full = true;
        for l in self.looks.iter_mut() {
            *l = Look::None;
        }
        self.header_look = Look::None;
        self.tabs_look = Look::None;
    }

    /// The page the plugin asks for (its scope slot).
    fn wanted_page(&self) -> usize {
        if self.spec.pages.is_empty() {
            return 0;
        }
        let v = self
            .shared
            .scope
            .get(self.spec.page_slot)
            .map_or(0.0, |s| s.get());
        (v.max(0.0) as usize).min(self.spec.page_count.max(self.spec.pages.len()) - 1)
    }

    /// The tab page `p` lights.
    fn tab_of(&self, p: usize) -> usize {
        self.spec.page_tab.map_or(p, |f| f(p))
    }

    /// The tab of page `k`.
    fn tab_rect(&self, k: usize) -> R {
        let r = self.spec.page_tabs;
        let n = self.spec.pages.len().max(1) as f32;
        let w = r.w / n;
        R::new(r.x + k as f32 * w + 1.0, r.y, w - 2.0, r.h)
    }

    // ------------------------------------------------------------ input

    /// A point in the window's pixels in the editor's logical pixels.
    pub fn logical_point(&self, x: f32, y: f32) -> (f32, f32) {
        self.to_logical(x, y)
    }

    /// Draw frames for a moment (something arrived from outside).
    pub fn wake(&mut self) {
        self.active_until = Instant::now() + Duration::from_millis(600);
    }

    fn to_logical(&self, x: f32, y: f32) -> (f32, f32) {
        let (ox, oy) = (self.off.0 as f32, self.off.1 as f32);
        ((x - ox) / self.scale(), (y - oy) / self.scale())
    }

    /// The logical point at the frame's top left (the editor is centred
    /// in a larger top-level window).
    fn origin(&self) -> (f32, f32) {
        let s = self.scale();
        (-(self.off.0 as f32) / s, -(self.off.1 as f32) / s)
    }

    /// A logical rect in the frame's device pixels.
    fn dev(&self, r: R) -> (i32, i32, i32, i32) {
        let (x, y, w, h) = to_device(r, self.scale());
        (x + self.off.0, y + self.off.1, w, h)
    }

    fn header_rects(&self) -> [(Hit, R); 8] {
        let w = self.spec.width;
        let lcd = lcd_rect(w);
        let bx = lcd.right() + 12.0;
        [
            (Hit::Prev, R::new(lcd.x, lcd.y, 22.0, lcd.h)),
            (Hit::Next, R::new(lcd.right() - 22.0, lcd.y, 22.0, lcd.h)),
            (
                Hit::Lcd,
                R::new(lcd.x + 22.0, lcd.y, lcd.w - 44.0 - STAR, lcd.h),
            ),
            (Hit::SlotA, R::new(bx, 14.0, 26.0, 24.0)),
            (Hit::SlotB, R::new(bx + 28.0, 14.0, 26.0, 24.0)),
            (Hit::Save, R::new(bx + 62.0, 14.0, 46.0, 24.0)),
            (Hit::Gear, R::new(w - 38.0, 14.0, 24.0, 24.0)),
            (
                Hit::Star,
                R::new(lcd.right() - 22.0 - STAR, lcd.y, STAR, lcd.h),
            ),
        ]
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if let Some(m) = &self.menu {
            if m.rect.contains(x, y) {
                let row = ((y - m.rect.y - 4.0) / ROW).floor();
                if row >= 0.0 {
                    let i = m.scroll + row as usize;
                    if i < m.items.len() && (row as usize) < m.rows {
                        return Some(Hit::Menu(i));
                    }
                }
                return None;
            }
            return None;
        }
        if self.browser.is_some() && y >= HEADER {
            return None;
        }
        for (h, r) in self.header_rects() {
            if r.contains(x, y) {
                return Some(h);
            }
        }
        for k in 0..self.spec.pages.len() {
            if self.spec.page_tabs.w > 0.0 && self.tab_rect(k).contains(x, y) {
                return Some(Hit::Page(k));
            }
        }
        let modal = self.spec.modal.and_then(|f| f(&self.shared));
        for (i, w) in self.spec.widgets.iter().enumerate() {
            if !shown(&self.spec, w, i, self.page, modal) {
                continue;
            }
            if let (Some(_), Widget::Display { .. }) = (modal, w) {
                if self.spec.mouse.is_some() {
                    return Some(Hit::Display(i));
                }
            }
            match w {
                Widget::Knob {
                    x: cx, y: cy, size, ..
                } => {
                    let r = size * 0.5 + 6.0;
                    if (x - cx).powi(2) + (y - cy).powi(2) <= r * r {
                        return Some(Hit::Widget(i));
                    }
                }
                Widget::Switch { param, rect, .. } => {
                    if rect.contains(x, y) {
                        let n = self.params[*param].steps() as usize + 1;
                        let seg = (((x - rect.x) / rect.w) * n as f32).floor() as usize;
                        return Some(Hit::Segment(i, seg.min(n - 1)));
                    }
                }
                Widget::File { rect, .. } if rect.contains(x, y) => {
                    return Some(Hit::Widget(i));
                }
                Widget::Display { rect, .. }
                    if rect.contains(x, y) && self.spec.mouse.is_some() =>
                {
                    return Some(Hit::Display(i));
                }
                Widget::Toggle { rect, .. } if rect.contains(x, y) => {
                    return Some(Hit::Widget(i));
                }
                _ => {}
            }
        }
        None
    }

    /// Send a mouse event to plugin display widget `i`.
    fn display_event(&mut self, i: usize, ev: MouseEvent, x: f32, y: f32) -> bool {
        let (Some(f), Some(Widget::Display { rect, id })) =
            (self.spec.mouse, self.spec.widgets.get(i))
        else {
            return false;
        };
        let handled = f(*id, ev, x - rect.x, y - rect.y, *rect, &self.shared);
        if handled {
            self.looks[i] = Look::None;
        }
        handled
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        let (x, y) = self.to_logical(x, y);
        self.mouse = (x, y);
        if let Some(b) = self.browser.as_mut() {
            if self.menu.is_none() {
                b.mouse_move(x, y);
            }
        }
        if let Some(i) = self.display_drag {
            self.display_event(i, MouseEvent::Drag, x, y);
            return;
        }
        if let Some(Hit::Display(i)) = self.hit(x, y) {
            self.display_event(i, MouseEvent::Move, x, y);
            // Moving inside a display restarts the help timer (each spot in
            // it can have its own help).
            if self.hover == Some(Hit::Display(i)) {
                self.hover_since = Instant::now();
                self.help_shown = false;
            }
        }
        if let Some(d) = &self.drag {
            let p = &self.params[d.param];
            let range = if d.fine { 900.0 } else { 220.0 };
            let n = (d.start_n + (d.start_y - y) / range).clamp(0.0, 1.0);
            let v = p.from_normalized(n);
            let param = d.param;
            self.shared.edit(param, v, Gesture::Drag);
            self.show_value(param);
            return;
        }
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            let param = match h {
                Some(Hit::Widget(i)) | Some(Hit::Segment(i, _)) => match self.spec.widgets.get(i) {
                    Some(Widget::Knob { param, .. })
                    | Some(Widget::Switch { param, .. })
                    | Some(Widget::Toggle { param, .. }) => *param,
                    _ => usize::MAX,
                },
                _ => usize::MAX,
            };
            self.shared
                .hover_param
                .store(param, std::sync::atomic::Ordering::Relaxed);
            self.hover_since = Instant::now();
            self.help_shown = false;
            if let (Some(m), Some(Hit::Menu(i))) = (self.menu.as_mut(), h) {
                m.hover = Some(i);
                self.full = true;
            } else if let Some(m) = self.menu.as_mut() {
                if m.hover.is_some() {
                    m.hover = None;
                    self.full = true;
                }
            }
        }
    }

    pub fn leave(&mut self) {
        if let Some(b) = self.browser.as_mut() {
            b.leave();
        }
        if self.drag.is_none() {
            self.hover = None;
            self.shared
                .hover_param
                .store(usize::MAX, std::sync::atomic::Ordering::Relaxed);
            if let Some(m) = self.menu.as_mut() {
                m.hover = None;
                self.full = true;
            }
        }
    }

    fn show_value(&mut self, param: usize) {
        let p = &self.params[param];
        let text = format!(
            "{} {}",
            p.short.to_uppercase(),
            p.format(self.shared.get(param)).to_uppercase()
        );
        self.message = Some((text, Instant::now() + Duration::from_millis(1400)));
    }

    /// Button 1 left, 2 middle, 3 right; `shift` for fine control.
    pub fn mouse_down(&mut self, button: u8, x: f32, y: f32, shift: bool) {
        let (x, y) = self.to_logical(x, y);
        self.mouse = (x, y);
        let hit = self.hit(x, y);
        let searching = matches!(self.entry, Some(Entry::Search { .. }));
        // A click in the hits of a search keeps the search going until a
        // preset is picked.
        let keep = searching && matches!(hit, Some(Hit::Menu(_)));
        if self.entry.is_some() && hit != Some(Hit::Lcd) && !keep {
            self.entry = None;
        }
        if self.menu.is_some() {
            match hit {
                Some(Hit::Menu(i)) => {
                    self.menu_click(i, button);
                    if self.menu.is_none() && searching {
                        if let Some(Entry::Search { .. }) = self.entry {
                            self.entry = None;
                        }
                    }
                }
                _ => {
                    self.menu = None;
                    self.full = true;
                }
            }
            return;
        }
        if self.browser.is_some() && y >= HEADER {
            let out = match (self.browser.as_mut(), self.files.as_mut()) {
                (Some(b), Some(f)) => b.mouse_down(x, y, button, f),
                _ => Out::None,
            };
            self.browser_out(out);
            return;
        }
        let double = matches!(self.last_click, Some((h, t)) if Some(h) == hit && t.elapsed() < Duration::from_millis(350));
        self.last_click = hit.map(|h| (h, Instant::now()));
        let Some(hit) = hit else {
            return;
        };
        match hit {
            Hit::Widget(i) => match self.spec.widgets[i].clone() {
                Widget::Knob { param, .. } => {
                    if button == 3 {
                        if !self.param_menu(i, param, true) {
                            self.entry = Some(Entry::Value {
                                param,
                                text: String::new(),
                            });
                            self.want_focus = true;
                        }
                    } else if button == 1 && double {
                        self.drag = None;
                        self.shared
                            .edit(param, self.params[param].default, Gesture::Single);
                        self.show_value(param);
                    } else if button == 1 {
                        self.shared
                            .edit(param, self.shared.get(param), Gesture::Begin);
                        self.drag = Some(Drag {
                            widget: i,
                            param,
                            start_y: y,
                            start_n: self.shared.normalized(param),
                            fine: shift,
                        });
                        self.show_value(param);
                    }
                }
                Widget::Toggle { param, .. } if button == 3 => {
                    self.param_menu(i, param, false);
                }
                Widget::Toggle { param, .. } => {
                    let v = if self.shared.get(param) >= 0.5 {
                        0.0
                    } else {
                        1.0
                    };
                    self.shared.edit(param, v, Gesture::Single);
                    self.show_value(param);
                }
                Widget::File { .. } => self.open_browser(i),
                _ => {}
            },
            Hit::Segment(i, seg) => {
                if let Widget::Switch { param, .. } = self.spec.widgets[i] {
                    if button == 3 && self.param_menu(i, param, false) {
                        return;
                    }
                    self.shared.edit(param, seg as f32, Gesture::Single);
                    self.show_value(param);
                }
            }
            Hit::Page(t) => {
                let k = self.spec.tab_page.map_or(t, |f| f(t, &self.shared));
                if let Some(s) = self.shared.scope.get(self.spec.page_slot) {
                    s.set(k as f32);
                }
                self.set_page(k);
            }
            Hit::Prev => self.step_preset(-1, shift),
            Hit::Next => self.step_preset(1, shift),
            Hit::Star => self.toggle_favorite(),
            Hit::Lcd => {
                if self.entry.is_none() {
                    self.open_preset_menu();
                }
            }
            Hit::SlotA => self.switch_slot(0),
            Hit::SlotB => self.switch_slot(1),
            Hit::Save => {
                let name = self.shared.preset_name();
                // A user preset's name, or a name no factory preset has
                // (a kit a plugin made, such as NIRUBEAT's kit from a
                // folder), is offered to save under.
                let text = if self.user.iter().any(|p| p.name == name)
                    || (!self.factory.iter().any(|p| p.name == name) && name != "Init")
                {
                    name
                } else {
                    String::new()
                };
                self.entry = Some(Entry::SaveAs { text });
                self.want_focus = true;
            }
            Hit::Gear => self.open_settings_menu(),
            Hit::Display(i) => {
                let ev = MouseEvent::Down {
                    button,
                    shift,
                    double,
                };
                if self.display_event(i, ev, x, y) {
                    self.display_drag = Some(i);
                }
            }
            Hit::Menu(_) => {}
        }
    }

    /// Show page `k` now and keep it (the plugin's page slot follows), as
    /// a click on its tab does. For tools and tests (`gui::probe`).
    pub fn show_page(&mut self, k: usize) {
        if let Some(s) = self.shared.scope.get(self.spec.page_slot) {
            s.set(k as f32);
        }
        self.set_page(k);
    }

    /// Take the next press as a single click, whatever came just before
    /// (for tools and tests that click faster than a person).
    pub fn forget_click(&mut self) {
        self.last_click = None;
    }

    /// Show page `k` (the faceplate is drawn again for its controls).
    fn set_page(&mut self, k: usize) {
        if k == self.page {
            return;
        }
        if let Some(i) = self.display_drag.take() {
            let (x, y) = self.mouse;
            self.display_event(i, MouseEvent::Up, x, y);
        }
        self.drag = None;
        self.page = k;
        self.hover = None;
        self.rebuild();
    }

    pub fn mouse_up(&mut self, button: u8) {
        if let Some(b) = self.browser.as_mut() {
            b.mouse_up();
        }
        if let Some(i) = self.display_drag.take() {
            let (x, y) = self.mouse;
            self.display_event(i, MouseEvent::Up, x, y);
        }
        if button == 1 {
            if let Some(d) = self.drag.take() {
                self.shared
                    .edit(d.param, self.shared.get(d.param), Gesture::End);
                self.looks[d.widget] = Look::None;
            }
        }
    }

    /// Wheel: `dy` > 0 is up.
    pub fn wheel(&mut self, dy: f32, shift: bool) {
        if let Some(m) = self.menu.as_mut() {
            let max = m.items.len().saturating_sub(m.rows);
            m.scroll = if dy > 0.0 {
                m.scroll.saturating_sub(3)
            } else {
                (m.scroll + 3).min(max)
            };
            self.full = true;
            return;
        }
        if let Some(b) = self.browser.as_mut() {
            let (x, y) = self.mouse;
            if y >= HEADER {
                b.wheel(dy, x, y);
                return;
            }
        }
        match self.hover {
            Some(Hit::Display(i)) => {
                let (x, y) = self.mouse;
                self.display_event(i, MouseEvent::Wheel { dy, shift }, x, y);
            }
            Some(Hit::Widget(i)) => {
                if let Widget::Knob { param, .. } = self.spec.widgets[i] {
                    let p = &self.params[param];
                    let step = if shift { 0.002 } else { 0.02 };
                    let n = (self.shared.normalized(param) + dy.signum() * step).clamp(0.0, 1.0);
                    self.shared
                        .edit(param, p.from_normalized(n), Gesture::Single);
                    self.show_value(param);
                }
            }
            Some(Hit::Segment(i, _)) => {
                if let Widget::Switch { param, .. } = self.spec.widgets[i] {
                    let v = self.shared.get(param) + if dy > 0.0 { -1.0 } else { 1.0 };
                    self.shared.edit(param, v, Gesture::Single);
                    self.show_value(param);
                }
            }
            Some(Hit::Lcd) | Some(Hit::Prev) | Some(Hit::Next) => {
                self.step_preset(if dy > 0.0 { -1 } else { 1 }, shift)
            }
            _ => {}
        }
    }

    /// A key while the LCD takes text. `ch` is the typed character.
    pub fn key(&mut self, ch: Option<char>, enter: bool, escape: bool, backspace: bool) -> bool {
        if let Some(Entry::Search { text }) = self.entry.as_mut() {
            let mut changed = false;
            if escape {
                self.entry = None;
                self.menu = None;
                self.full = true;
            } else if backspace {
                changed = text.pop().is_some();
            } else if enter {
                self.entry = None;
                match self.menu_choice() {
                    Some(i) => self.menu_pick(i, 1),
                    None => {
                        self.menu = None;
                        self.full = true;
                    }
                }
            } else if let Some(c) = ch {
                if !c.is_control() && text.chars().count() < 60 {
                    text.push(c);
                    changed = true;
                }
            }
            if changed {
                self.refresh_search();
            }
            return true;
        }
        let Some(entry) = self.entry.as_mut() else {
            if self.menu.is_some() {
                if escape {
                    self.menu = None;
                    self.full = true;
                    self.shared.stop_preview();
                    return true;
                }
                if enter {
                    if let Some(i) = self.menu.as_ref().and_then(|m| m.hover) {
                        self.menu_pick(i, 1);
                    }
                    return true;
                }
                // Typing in the preset menu starts a search.
                if let Some(c) = ch.filter(|c| !c.is_control() && *c != ' ') {
                    if self.menu_presets {
                        self.start_search(c.to_string());
                        return true;
                    }
                }
                return false;
            }
            if self.browser.is_some() {
                let (ctrl, _) = self.mods;
                let out = match (self.browser.as_mut(), self.files.as_mut()) {
                    (Some(b), Some(f)) => b.key(ch, enter, escape, backspace, ctrl, f),
                    _ => Out::None,
                };
                self.browser_out(out);
                return true;
            }
            if ch == Some('/') {
                self.start_search(String::new());
                return true;
            }
            return false;
        };
        let text = match entry {
            Entry::Value { text, .. }
            | Entry::SaveAs { text }
            | Entry::Text { text, .. }
            | Entry::PlaceName { text, .. }
            | Entry::Search { text } => text,
        };
        if escape {
            self.entry = None;
        } else if backspace {
            text.pop();
        } else if enter {
            let e = self.entry.take();
            match e {
                Some(Entry::Value { param, text }) => {
                    if let Some(v) = self.params[param].parse(&text) {
                        self.shared.edit(param, v, Gesture::Single);
                        self.show_value(param);
                    } else {
                        self.flash("NOT A VALUE");
                    }
                }
                Some(Entry::SaveAs { text }) => self.save_preset(text.trim()),
                Some(Entry::Text { slot, text, .. }) => self.shared.set_string(slot, text.trim()),
                Some(Entry::PlaceName { index, text }) => {
                    if let (Some(b), Some(f)) = (self.browser.as_mut(), self.files.as_mut()) {
                        match f.places.rename(index, &text) {
                            Ok(()) => b.places_changed(&f.places),
                            Err(e) => {
                                self.flash(&format!("COULD NOT SAVE PLACES: {e}").to_uppercase())
                            }
                        }
                    }
                }
                Some(Entry::Search { .. }) | None => {}
            }
        } else if let Some(c) = ch {
            if !c.is_control() && text.chars().count() < 200 {
                text.push(c);
            }
        }
        true
    }

    /// A key press from the window (`keys::KeyDecoder`). With no LCD
    /// entry, menu or file browser open the plugin's displays get it
    /// first (`EditorSpec::key`); otherwise, or when they leave it, the
    /// LCD entries, menus, the file browser and preset stepping take it
    /// as `key` and `nav` always did. A paste goes to the displays, or
    /// into an open LCD entry.
    /// A key let go (`EditorSpec::key_up`), by its unshifted keysym.
    pub fn key_up(&mut self, sym: u32) {
        if let Some(f) = self.spec.key_up {
            f(sym, &self.shared);
            self.redraw_displays();
        }
    }

    /// The window lost the keyboard focus: every key held counts as let
    /// go (`KEYS_ALL_UP`), so nothing they hold sticks.
    pub fn focus_lost(&mut self) {
        self.set_mods(false, false);
        self.key_up(KEYS_ALL_UP);
    }

    pub fn key_event(&mut self, ev: &KeyEvent) -> bool {
        self.set_mods(ev.ctrl, ev.alt);
        let open = self.entry.is_some() || self.menu.is_some() || self.browser.is_some();
        if !open {
            if let Some(f) = self.spec.key {
                if f(ev, &self.shared) {
                    self.redraw_displays();
                    return true;
                }
            }
        }
        if let Some(p) = &ev.paste {
            if self.entry.is_none() {
                return false;
            }
            for c in p.chars() {
                let c = if c == '\n' || c == '\t' { ' ' } else { c };
                self.key(Some(c), false, false, false);
            }
            return true;
        }
        let nav = match ev.key {
            Some(Key::Left) => Some(Nav::Left),
            Some(Key::Right) => Some(Nav::Right),
            Some(Key::Up) => Some(Nav::Up),
            Some(Key::Down) => Some(Nav::Down),
            Some(Key::PageUp) => Some(Nav::PageUp),
            Some(Key::PageDown) => Some(Nav::PageDown),
            Some(Key::Home) => Some(Nav::Home),
            Some(Key::End) => Some(Nav::End),
            _ => None,
        };
        if let Some(k) = nav {
            return self.nav(k);
        }
        match ev.key {
            Some(Key::Enter) => self.key(None, true, false, false),
            Some(Key::Escape) => self.key(None, false, true, false),
            Some(Key::Backspace) => self.key(None, false, false, true),
            Some(_) => self.key(None, false, false, false),
            None => match ev.text.as_deref() {
                Some(t) if !t.is_empty() => {
                    let mut taken = false;
                    for c in t.chars() {
                        taken |= self.key(Some(c), false, false, false);
                    }
                    taken
                }
                _ => self.key(None, false, false, false),
            },
        }
    }

    /// Draw the plugin's displays again (a key changed them).
    fn redraw_displays(&mut self) {
        for (i, w) in self.spec.widgets.iter().enumerate() {
            if matches!(w, Widget::Display { .. }) {
                self.looks[i] = Look::None;
            }
        }
    }

    pub fn has_entry(&self) -> bool {
        self.entry.is_some()
    }

    /// Arrow keys, Page Up/Down, Home and End: move in an open menu (Right
    /// opens a submenu, Left goes back), otherwise step through presets.
    pub fn nav(&mut self, k: Nav) -> bool {
        if let Some(m) = self.menu.as_mut() {
            let rows: Vec<usize> = m
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| !it.header)
                .map(|(i, _)| i)
                .collect();
            if rows.is_empty() {
                return true;
            }
            let n = rows.len();
            let cur = m.hover.and_then(|h| rows.iter().position(|&r| r == h));
            let page = m.rows.saturating_sub(1).max(1);
            let to = match k {
                Nav::Down => cur.map(|c| (c + 1).min(n - 1)).unwrap_or(0),
                Nav::Up => cur.map(|c| c.saturating_sub(1)).unwrap_or(n - 1),
                Nav::PageDown => (cur.unwrap_or(0) + page).min(n - 1),
                Nav::PageUp => cur.unwrap_or(0).saturating_sub(page),
                Nav::Home => 0,
                Nav::End => n - 1,
                Nav::Right => {
                    let sel = m.hover;
                    if let Some(i) = sel.filter(|&i| matches!(m.items[i].act, Act::View(_))) {
                        self.menu_pick(i, 1);
                    }
                    return true;
                }
                Nav::Left => {
                    let back = m
                        .items
                        .iter()
                        .position(|it| it.label.starts_with('<') && matches!(it.act, Act::View(_)));
                    if let Some(i) = back {
                        self.menu_pick(i, 1);
                    }
                    return true;
                }
            };
            let idx = rows[to];
            m.hover = Some(idx);
            if to == 0 {
                m.scroll = 0;
            } else if idx < m.scroll {
                m.scroll = idx;
            } else if idx >= m.scroll + m.rows {
                m.scroll = idx + 1 - m.rows;
            }
            self.full = true;
            return true;
        }
        if self.entry.is_some() {
            return false;
        }
        if self.browser.is_some() {
            let (_, alt) = self.mods;
            let out = match (self.browser.as_mut(), self.files.as_mut()) {
                (Some(b), Some(f)) => b.nav(k, alt, f),
                _ => Out::None,
            };
            self.browser_out(out);
            return true;
        }
        match k {
            Nav::Left | Nav::Up => self.step_preset(-1, false),
            Nav::Right | Nav::Down => self.step_preset(1, false),
            _ => return false,
        }
        true
    }

    /// The menu row Enter picks: the selected preset, else the first one.
    fn menu_choice(&self) -> Option<usize> {
        let m = self.menu.as_ref()?;
        m.hover
            .filter(|&h| matches!(m.items.get(h).map(|i| &i.act), Some(Act::Preset(..))))
            .or_else(|| {
                m.items
                    .iter()
                    .position(|i| matches!(i.act, Act::Preset(..)))
            })
    }

    fn flash(&mut self, text: &str) {
        self.message = Some((
            text.to_string(),
            Instant::now() + Duration::from_millis(1600),
        ));
    }

    // ---------------------------------------------------------- presets

    fn load_preset(&mut self, p: &Preset) {
        self.shared.apply(&p.values, &p.name, true);
        // Text slots the preset carries (a sample per drum voice): a
        // preset without them clears them, so every preset is complete.
        for &(slot, key) in &self.spec.preset_strings {
            self.shared.set_string(slot, &p.string_path(key));
        }
        if let Some(d) = p.data.as_ref().filter(|_| !self.spec.presets_keep_data) {
            self.shared.set_data_hex(d);
        }
        self.message = None;
    }

    /// The arrows: step within the current list (a category in a large
    /// bank, the favorites or the hits of a search when a preset was picked
    /// there), wrapping around; `all` steps through every preset.
    fn step_preset(&mut self, d: i32, all: bool) {
        let name = self.shared.preset_name();
        let next = if all {
            let l: Vec<&str> = self.presets().map(|p| p.name.as_str()).collect();
            browser::step(&l, &name, d).map(str::to_string)
        } else {
            let (_, l) = self.step_names(&name);
            browser::step(&l, &name, d).map(str::to_string)
        };
        if let Some(p) = next.and_then(|n| self.presets().find(|p| p.name == n).cloned()) {
            self.load_preset(&p);
        }
    }

    /// Load a preset picked in the browser: remember it as recent and step
    /// through the list it came from.
    fn pick_preset(&mut self, i: usize, src: Src) {
        let Some(p) = self.preset_at(i) else {
            return;
        };
        self.load_preset(&p);
        let _ = self.recent.push_front(&p.name, browser::RECENT);
        let names = |ix: Vec<usize>| -> Vec<String> {
            ix.into_iter()
                .filter_map(|i| self.presets().nth(i).map(|p| p.name.clone()))
                .collect()
        };
        self.walk = match src {
            Src::All if self.large => Some(Walk {
                label: "ALL".into(),
                names: self.presets().map(|p| p.name.clone()).collect(),
            }),
            Src::All | Src::Category | Src::Recent => None,
            Src::Favorites => Some(Walk {
                label: "FAVORITES".into(),
                names: names(self.indices_of(&self.favorites.names)),
            }),
            Src::Tag(t) => Some(Walk {
                label: format!("TAG {}", browser::tag_label(&t).to_uppercase()),
                names: self
                    .presets()
                    .filter(|p| p.tags.contains(&t))
                    .map(|p| p.name.clone())
                    .collect(),
            }),
            Src::Search(q) => Some(Walk {
                label: format!("FOUND {}", q.trim().to_uppercase()),
                names: names(self.search_hits(&q)),
            }),
        };
    }

    fn toggle_favorite(&mut self) {
        let name = self.shared.preset_name();
        if self.index_of(&name).is_none() {
            self.flash("SAVE THE PRESET FIRST");
            return;
        }
        match self.favorites.toggle(&name) {
            Ok(true) => self.flash("ADDED TO FAVORITES"),
            Ok(false) => self.flash("REMOVED FROM FAVORITES"),
            Err(_) => self.flash("COULD NOT SAVE FAVORITES"),
        }
    }

    /// Open the LCD for a search; the menu shows the hits as you type.
    fn start_search(&mut self, text: String) {
        self.reload_user();
        self.entry = Some(Entry::Search { text });
        self.want_focus = true;
        self.refresh_search();
    }

    fn refresh_search(&mut self) {
        let Some(Entry::Search { text }) = &self.entry else {
            return;
        };
        let q = text.clone();
        let hits = self.search_hits(&q);
        let name = self.shared.preset_name();
        let title = if q.trim().is_empty() {
            "TYPE TO FIND . ENTER LOADS . ESC CLOSES".to_string()
        } else if hits.is_empty() {
            "NOTHING FOUND".to_string()
        } else {
            format!("{} FOUND", hits.len())
        };
        let mut items = vec![head(title)];
        for i in hits {
            if let Some(p) = self.presets().nth(i) {
                items.push(Item {
                    label: format!("{}\t{}", p.name, self.cats[i]),
                    header: false,
                    checked: p.name == name,
                    act: Act::Preset(i, Src::Search(q.clone())),
                });
            }
        }
        self.open_menu(items, lcd_rect(self.spec.width));
        self.menu_presets = true;
        if let Some(m) = self.menu.as_mut() {
            m.scroll = 0;
            m.hover = m.items.iter().position(|it| !it.header);
        }
    }

    fn save_preset(&mut self, name: &str) {
        if name.is_empty() {
            self.flash("NO NAME");
            return;
        }
        if self
            .factory
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(name))
        {
            self.flash("NAME TAKEN BY A FACTORY PRESET");
            return;
        }
        let Some(dir) = preset::user_dir(self.info.slug) else {
            self.flash("NO HOME FOLDER");
            return;
        };
        // The new preset keeps the tags of the one it was made from.
        let from = self.shared.preset_name();
        let tags = self
            .presets()
            .find(|p| p.name == from)
            .map(|p| p.tags.clone())
            .unwrap_or_default();
        // Saving under the name of a user preset replaces that file where
        // it is (a kit in its own subfolder) and keeps its category.
        let existing = self
            .user
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .map(|p| (p.path.clone(), p.category.clone()));
        let (path, category) = existing.unwrap_or((None, String::new()));
        let strings: Vec<(&str, String)> = self
            .spec
            .preset_strings
            .iter()
            .map(|&(slot, key)| (key, preset::portable_path(&self.shared.string(slot))))
            .collect();
        let data = (!self.shared.data.is_empty()).then(|| self.shared.data_hex());
        let values = self.shared.snapshot();
        match preset::save_user_full(
            self.params,
            &preset::UserSave {
                dir: &dir,
                name,
                values: &values,
                data: data.as_deref(),
                tags: &tags,
                strings: &strings,
                category: &category,
                path: path.as_deref(),
            },
        ) {
            Ok(_) => {
                self.reload_user();
                self.shared.mark_preset(name);
                self.flash("SAVED");
            }
            Err(_) => self.flash("COULD NOT SAVE"),
        }
    }

    fn switch_slot(&mut self, to: usize) {
        if to == self.slot {
            return;
        }
        self.slots[self.slot] = Some(self.shared.snapshot());
        match self.slots[to].clone() {
            Some(v) => {
                for (i, x) in v.iter().enumerate() {
                    if (self.shared.get(i) - x).abs() > 1e-6 {
                        self.shared.edit(i, *x, Gesture::Single);
                    }
                }
            }
            None => self.slots[to] = Some(self.shared.snapshot()),
        }
        self.slot = to;
        self.flash(if to == 0 { "SLOT A" } else { "SLOT B" });
    }

    /// The plugin's right-click menu for `param` on widget `i` (with a
    /// row to type a value for a knob): false when it has no rows.
    fn param_menu(&mut self, i: usize, param: usize, value_row: bool) -> bool {
        let Some(f) = self.spec.param_menu else {
            return false;
        };
        let rows = f(&self.shared, param);
        if rows.is_empty() {
            return false;
        }
        let mut items = Vec::new();
        if value_row {
            items.push(row("Type a value", Act::Value(param)));
        }
        items.extend(rows.into_iter().map(|r| Item {
            label: r.label,
            header: r.header,
            checked: r.checked,
            act: if r.header {
                Act::None
            } else {
                Act::Param(param, r.id)
            },
        }));
        let anchor = dyn_rect(&self.spec.widgets[i]);
        self.open_menu(items, anchor);
        true
    }

    fn open_menu(&mut self, items: Vec<Item>, anchor: R) {
        self.menu_presets = false;
        let w = items
            .iter()
            .map(|i| match i.label.split_once('\t') {
                Some((a, b)) => (a.chars().count() + b.chars().count()) as f32 * 6.6 + 64.0,
                None => i.label.chars().count() as f32 * 6.6 + 40.0,
            })
            .fold(180.0f32, f32::max)
            .min(self.spec.width - 16.0);
        // Below the anchor when it fits, otherwise wherever there is more
        // room (a field at the bottom of the window opens upward).
        let below = self.spec.height - anchor.bottom() - 12.0 - 8.0;
        let above = anchor.y - HEADER - 8.0 - 8.0;
        let fits_below = below >= (items.len() as f32 * ROW).min(8.0 * ROW);
        let up = !fits_below && above > below;
        let space = if up { above } else { below };
        let max_rows = (space / ROW).floor().max(3.0) as usize;
        let rows = items.len().min(max_rows);
        let x = (anchor.cx() - w * 0.5).clamp(8.0, self.spec.width - w - 8.0);
        let h = rows as f32 * ROW + 8.0;
        let y = if up {
            (anchor.y - 4.0 - h).max(HEADER + 4.0)
        } else {
            (anchor.bottom() + 4.0).min(self.spec.height - h - 4.0)
        };
        let rect = R::new(x, y, w, h);
        let name = self.shared.preset_name();
        let scroll = items
            .iter()
            .position(|i| i.checked && i.label.split('\t').next() == Some(name.as_str()))
            .map(|p| p.saturating_sub(rows / 2))
            .unwrap_or(0)
            .min(items.len().saturating_sub(rows));
        self.menu = Some(Menu {
            items,
            rect,
            scroll,
            rows,
            hover: None,
        });
        self.full = true;
    }

    fn open_preset_menu(&mut self) {
        self.open_view(View::Top);
    }

    /// The preset browser. A large bank opens on search, favorites, recent,
    /// tags and categories; a small one on its presets, with search and
    /// favorites added only where they help.
    fn open_view(&mut self, view: View) {
        self.reload_user();
        self.favorites.reload();
        self.recent.reload();
        let items = self.view_items(&view);
        self.open_menu(items, lcd_rect(self.spec.width));
        self.menu_presets = true;
    }

    /// A preset row; `detail` shows its category at the right.
    fn preset_row(&self, i: usize, src: Src, detail: bool, current: &str) -> Option<Item> {
        let p = self.presets().nth(i)?;
        Some(Item {
            label: if detail {
                format!("{}\t{}", p.name, self.cats[i])
            } else {
                p.name.clone()
            },
            header: false,
            checked: p.name == current,
            act: Act::Preset(i, src),
        })
    }

    /// Presets under category headers, in bank order.
    fn push_grouped(&self, items: &mut Vec<Item>, only: Option<&str>, src: Src, current: &str) {
        let mut cat = "";
        for (i, c) in self.cats.iter().enumerate() {
            if only.is_some_and(|o| o != c) {
                continue;
            }
            if c != cat {
                items.push(head(c.to_uppercase()));
                cat = c;
            }
            items.extend(self.preset_row(i, src.clone(), false, current));
        }
    }

    /// The favorites: inline when there are a few, else a submenu.
    fn push_favorites(&self, items: &mut Vec<Item>, inline: usize, current: &str) {
        let favs = self.indices_of(&self.favorites.names);
        if favs.is_empty() {
            return;
        }
        if favs.len() <= inline {
            items.push(head("FAVORITES"));
            for i in favs {
                items.extend(self.preset_row(i, Src::Favorites, true, current));
            }
        } else {
            items.push(row(
                format!("Favorites\t{}  >", favs.len()),
                Act::View(View::Favorites),
            ));
        }
    }

    fn favorite_row(&self, current: &str) -> Option<Item> {
        self.index_of(current)?;
        Some(row(
            if self.favorites.contains(current) {
                format!("Remove from favorites\t{current}")
            } else {
                format!("Add to favorites\t{current}")
            },
            Act::Favorite,
        ))
    }

    fn view_items(&self, view: &View) -> Vec<Item> {
        let name = self.shared.preset_name();
        let n = self.preset_count();
        let back = |label: &str, to: View| row(format!("<  {label}"), Act::View(to));
        let mut items = Vec::new();
        match view {
            View::Top if self.large => {
                items.push(head(format!("{n} PRESETS")));
                items.push(row("Search\ttype /", Act::Search));
                items.extend(self.favorite_row(&name));
                self.push_favorites(&mut items, 5, &name);
                let recent = self.indices_of(&self.recent.names).len();
                if recent > 0 {
                    items.push(row(format!("Recent\t{recent}  >"), Act::View(View::Recent)));
                }
                let tags = self.tag_counts().len();
                if tags > 0 {
                    items.push(row(format!("Tags\t{tags}  >"), Act::View(View::Tags)));
                }
                items.push(row(format!("All presets\t{n}  >"), Act::View(View::All)));
                items.push(head("CATEGORIES"));
                let current = self.index_of(&name).map(|i| self.cats[i].clone());
                let mut cats: Vec<(&str, usize)> = Vec::new();
                for c in &self.cats {
                    match cats.iter_mut().find(|e| e.0 == c) {
                        Some(e) => e.1 += 1,
                        None => cats.push((c, 1)),
                    }
                }
                for (c, k) in cats {
                    items.push(Item {
                        label: format!("{c}\t{k}  >"),
                        header: false,
                        checked: current.as_deref() == Some(c),
                        act: Act::View(View::Category(c.to_string())),
                    });
                }
            }
            View::Top => {
                // A small bank: its presets, with the browser's extras only
                // when there are enough presets to need them.
                let medium = n > 16;
                if medium {
                    items.push(row("Search\ttype /", Act::Search));
                    items.extend(self.favorite_row(&name));
                }
                self.push_favorites(&mut items, if medium { 5 } else { 8 }, &name);
                if medium {
                    let recent = self.indices_of(&self.recent.names).len();
                    if recent > 0 {
                        items.push(row(format!("Recent\t{recent}  >"), Act::View(View::Recent)));
                    }
                    let tags = self.tag_counts().len();
                    if n > 24 && tags > 2 {
                        items.push(row(format!("Tags\t{tags}  >"), Act::View(View::Tags)));
                    }
                }
                self.push_grouped(&mut items, None, Src::All, &name);
                if !medium {
                    items.extend(self.favorite_row(&name));
                }
                if !self.user.is_empty() {
                    items.push(head("Right-click a user preset to delete it"));
                }
            }
            View::All => {
                items.push(back("Back", View::Top));
                self.push_grouped(&mut items, None, Src::All, &name);
                if !self.user.is_empty() {
                    items.push(head("Right-click a user preset to delete it"));
                }
            }
            View::Category(c) => {
                items.push(back("All categories", View::Top));
                self.push_grouped(&mut items, Some(c), Src::Category, &name);
                if c == "User" {
                    items.push(head("Right-click a user preset to delete it"));
                }
            }
            View::Tags => {
                items.push(back("Back", View::Top));
                let have: Vec<String> = self
                    .index_of(&name)
                    .and_then(|i| self.presets().nth(i))
                    .map(|p| p.tags.clone())
                    .unwrap_or_default();
                let mut group = None;
                for (t, k) in self.tag_counts() {
                    let g = browser::tag_group(&t);
                    if group != Some(g) {
                        items.push(head(match g {
                            browser::TagGroup::Sound => "SOUND",
                            browser::TagGroup::Style => "STYLE",
                            browser::TagGroup::Other => "MORE TAGS",
                        }));
                        group = Some(g);
                    }
                    items.push(Item {
                        label: format!("{}\t{k}  >", browser::tag_label(&t)),
                        header: false,
                        checked: have.contains(&t),
                        act: Act::View(View::Tag(t)),
                    });
                }
            }
            View::Tag(t) => {
                items.push(back("Tags", View::Tags));
                let hits: Vec<usize> = self
                    .presets()
                    .enumerate()
                    .filter(|(_, p)| p.tags.contains(t))
                    .map(|(i, _)| i)
                    .collect();
                items.push(head(format!(
                    "{}  ({})",
                    browser::tag_label(t).to_uppercase(),
                    hits.len()
                )));
                for i in hits {
                    items.extend(self.preset_row(i, Src::Tag(t.clone()), true, &name));
                }
            }
            View::Favorites => {
                items.push(back("Back", View::Top));
                items.push(head("FAVORITES"));
                for i in self.indices_of(&self.favorites.names) {
                    items.extend(self.preset_row(i, Src::Favorites, true, &name));
                }
                items.extend(self.favorite_row(&name));
            }
            View::Recent => {
                items.push(back("Back", View::Top));
                items.push(head("RECENT"));
                for i in self.indices_of(&self.recent.names) {
                    items.extend(self.preset_row(i, Src::Recent, true, &name));
                }
            }
        }
        items.push(row("Open the preset folder", Act::OpenFolder));
        items
    }

    fn open_settings_menu(&mut self) {
        // The app's own rows first (an effect app's audio input).
        let mut items: Vec<Item> = self
            .spec
            .app_menu
            .map(|f| f())
            .unwrap_or_default()
            .into_iter()
            .map(|r| Item {
                label: r.label,
                header: r.header,
                checked: r.checked,
                act: if r.header { Act::None } else { Act::App(r.id) },
            })
            .collect();
        items.push(head("SIZE"));
        for s in [0.75, 0.9, 1.0, 1.25, 1.5, 2.0] {
            items.push(Item {
                label: format!("{:.0} %", s * 100.0),
                header: false,
                checked: (self.settings.scale - s).abs() < 0.01,
                act: Act::Scale(s),
            });
        }
        items.push(Item {
            label: "COLOURS".into(),
            header: true,
            checked: false,
            act: Act::None,
        });
        let auto_label = if self.settings.theme == "auto" {
            format!("Follow the desktop ({})", self.theme.label)
        } else {
            "Follow the desktop".into()
        };
        items.push(Item {
            label: auto_label,
            header: false,
            checked: self.settings.theme == "auto",
            act: Act::Theme("auto".into()),
        });
        for b in theme::BUILTINS {
            items.push(Item {
                label: b.label.into(),
                header: false,
                checked: self.settings.theme == b.name,
                act: Act::Theme(b.name.into()),
            });
        }
        items.push(Item {
            label: "MOTION".into(),
            header: true,
            checked: false,
            act: Act::None,
        });
        items.push(Item {
            label: "Animate the reels".into(),
            header: false,
            checked: self.settings.animate,
            act: Act::Animate,
        });
        if self.toplevel {
            items.push(head("WINDOW"));
            let floats = self.settings.app_floats();
            items.push(Item {
                checked: !floats,
                ..row("Window: fill the tile", Act::AppWindow("fill"))
            });
            items.push(Item {
                checked: floats,
                ..row("Window: float at its own size", Act::AppWindow("float"))
            });
        }
        items.push(Item {
            label: format!("{} {} . NIRUX AUDIO", self.info.name, self.info.version),
            header: true,
            checked: false,
            act: Act::None,
        });
        let anchor = self.header_rects()[6].1;
        self.open_menu(items, anchor);
    }

    /// A click in a menu.
    fn menu_click(&mut self, i: usize, button: u8) {
        self.menu_pick(i, button);
    }

    fn menu_pick(&mut self, i: usize, button: u8) {
        let Some(item) = self.menu.as_ref().and_then(|m| m.items.get(i)).cloned() else {
            return;
        };
        if item.header {
            return;
        }
        let act = if button == 3 {
            match item.act {
                Act::Preset(p, _) if p >= self.factory.len() => Act::Delete(p),
                _ => return,
            }
        } else {
            item.act
        };
        self.menu = None;
        self.full = true;
        match act {
            Act::Preset(p, src) => self.pick_preset(p, src),
            Act::View(v) => self.open_view(v),
            Act::Search => self.start_search(String::new()),
            Act::Favorite => self.toggle_favorite(),
            Act::Delete(p) => {
                if let Some(p) = self.preset_at(p) {
                    if let Some(path) = p.path {
                        let _ = std::fs::remove_file(path);
                        if self.favorites.contains(&p.name) {
                            let _ = self.favorites.toggle(&p.name);
                        }
                        self.reload_user();
                        self.flash("PRESET DELETED");
                    }
                }
            }
            Act::Scale(s) => {
                self.settings.scale = s;
                self.settings.save();
                if self.device.is_some() {
                    // A top-level window asks for the natural size at the
                    // new scale (a floating window manager gives it) and
                    // fills what it has meanwhile.
                    self.refit();
                    self.resize_to = Some((
                        (self.natural.0 * s).round() as u32,
                        (self.natural.1 * s).round() as u32,
                    ));
                } else {
                    self.rebuild();
                    self.resize_to = Some(self.size());
                }
            }
            Act::App(id) => {
                if let Some(f) = self.spec.app_pick {
                    f(id);
                }
            }
            Act::Value(param) => {
                self.entry = Some(Entry::Value {
                    param,
                    text: String::new(),
                });
                self.want_focus = true;
            }
            Act::Param(param, id) => {
                if let Some(f) = self.spec.param_pick {
                    f(&self.shared, param, id);
                }
            }
            Act::AppWindow(mode) => {
                if self.settings.app_window != mode {
                    self.settings.app_window = mode.into();
                    self.settings.save();
                }
                self.flash(if mode == "float" {
                    "WINDOW: FLOAT AT NEXT START"
                } else {
                    "WINDOW: FILL AT NEXT START"
                });
            }
            Act::Theme(t) => {
                self.settings.theme = t;
                self.settings.save();
                self.apply_theme();
            }
            Act::Animate => {
                self.settings.animate = !self.settings.animate;
                self.settings.save();
            }
            Act::OpenFolder => {
                if let Some(d) = preset::user_dir(self.info.slug) {
                    let _ = std::fs::create_dir_all(&d);
                    self.want_open = Some(d);
                }
            }
            Act::File(cmd) => {
                if let (Some(b), Some(f)) = (self.browser.as_mut(), self.files.as_mut()) {
                    let out = b.command(cmd, f);
                    self.browser_out(out);
                }
            }
            Act::RenamePlace(i) => {
                let text = self
                    .files
                    .as_ref()
                    .and_then(|f| f.places.list.get(i))
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                self.entry = Some(Entry::PlaceName { index: i, text });
                self.want_focus = true;
            }
            Act::None => {}
        }
    }

    // ----------------------------------------------------- file browser

    /// Ctrl and Alt held with the next key or arrow (the window says).
    pub fn set_mods(&mut self, ctrl: bool, alt: bool) {
        self.mods = (ctrl, alt);
    }

    /// The file browser's area: the editor below the header.
    fn browser_rect(&self) -> R {
        R::new(0.0, HEADER, self.spec.width, self.spec.height - HEADER)
    }

    fn open_target(&mut self, t: Target) {
        let files = self.files.get_or_insert_with(Files::load);
        files.places.reload_if_changed();
        let rect = R::new(0.0, HEADER, self.spec.width, self.spec.height - HEADER);
        let st = &self.settings;
        let b = Browser::new(
            t,
            rect,
            files,
            (
                st.show_hidden,
                st.sort.as_str(),
                st.sort_desc,
                st.auto_preview,
            ),
        );
        self.browser = Some(b);
        self.menu = None;
        self.browser_help = None;
        self.want_focus = true;
    }

    /// The browser for `Widget::File` `w`.
    fn open_browser(&mut self, w: usize) {
        let Some(Widget::File {
            slot,
            label,
            exts,
            library,
            link,
            ..
        }) = self.spec.widgets.get(w).cloned()
        else {
            return;
        };
        let t = Target {
            slot,
            widget: Some(w),
            title: label.into(),
            exts: exts.iter().map(|e| e.to_string()).collect(),
            files: true,
            folders: false,
            library: crate::files::library_dir(library),
            link: link.map(|(a, b)| (a.to_string(), b.to_string())),
            key: format!("{}.{slot}", self.info.slug),
            current: crate::preset::resolve_path(&self.shared.string(slot), None),
            start: None,
            own_last: self
                .shared
                .browse_dir(&format!("{}.{slot}", self.info.slug)),
        };
        self.open_target(t);
    }

    /// Pick a folder for text slot `slot` (`Shared::request_folder`).
    fn open_folder_browser(&mut self, slot: usize, start: &std::path::Path) {
        let t = Target {
            slot,
            widget: None,
            title: "Choose a folder".into(),
            exts: vec!["wav".into()],
            files: false,
            folders: true,
            library: None,
            link: None,
            key: format!("{}.folder", self.info.slug),
            current: String::new(),
            start: Some(start.to_path_buf()),
            own_last: self
                .shared
                .browse_dir(&format!("{}.folder", self.info.slug)),
        };
        self.open_target(t);
    }

    /// A plugin's own request (`Shared::request_browse`).
    fn open_pick_browser(&mut self, req: crate::shared::BrowseRequest) {
        let t = Target {
            slot: req.slot,
            widget: None,
            title: if req.title.is_empty() {
                "Choose".into()
            } else {
                req.title
            },
            files: !req.exts.is_empty(),
            exts: req.exts,
            folders: req.folders,
            library: None,
            link: None,
            key: format!(
                "{}.{}",
                self.info.slug,
                if req.key.is_empty() {
                    "browse"
                } else {
                    &req.key
                }
            ),
            current: crate::preset::resolve_path(&self.shared.string(req.slot), None),
            start: Some(req.start),
            own_last: None,
        };
        let mut t = t;
        t.own_last = self.shared.browse_dir(&t.key);
        self.open_target(t);
    }

    /// Whether the file browser is open.
    pub fn browsing(&self) -> bool {
        self.browser.is_some()
    }

    fn close_browser(&mut self) {
        if let Some(b) = self.browser.take() {
            if let (Some(f), Some(d)) = (self.files.as_mut(), b.dir()) {
                if matches!(b.hist.loc, crate::filebrowse::Loc::Dir(_)) {
                    f.store.set_last_folder(&b.target.key, &d);
                    self.shared.set_browse_dir(&b.target.key, &d);
                }
            }
            self.shared.stop_preview();
            self.menu = None;
            if matches!(self.entry, Some(Entry::PlaceName { .. })) {
                self.entry = None;
            }
            self.full = true;
        }
    }

    /// Do what the browser asks.
    fn browser_out(&mut self, out: Out) {
        let Some(b) = self.browser.as_ref() else {
            return;
        };
        let slot = b.target.slot;
        let widget = b.target.widget;
        match out {
            Out::None => {}
            Out::Load(p) => {
                let zip = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
                if zip {
                    self.import_into_library(widget, &p);
                } else {
                    self.load_file(slot, &p);
                }
            }
            Out::Copy(p) => self.import_into_library(widget, &p),
            Out::UseFolder(d) => {
                self.close_browser();
                self.shared.set_string(slot, &d.to_string_lossy());
                self.flash(&crate::filebrowse::base_name(&d).to_uppercase());
            }
            Out::NoFile => {
                self.close_browser();
                self.shared.set_string(slot, "");
                self.flash("NO FILE");
            }
            Out::Preview(p) => self.shared.request_preview(&p.to_string_lossy()),
            Out::StopPreview => self.shared.stop_preview(),
            Out::Open(t) => self.want_open = Some(t.into()),
            Out::Close => self.close_browser(),
            Out::Flash(t) => self.flash(&t),
            Out::ToggleAuto => {
                self.settings.auto_preview = !self.settings.auto_preview;
                self.settings.save();
                if !self.settings.auto_preview {
                    self.shared.stop_preview();
                }
                let on = self.settings.auto_preview;
                if let Some(b) = self.browser.as_mut() {
                    b.auto = on;
                    b.dirty = true;
                }
                self.flash(if on {
                    "AUTO PREVIEW ON: CLICK PLAYS, AGAIN LOADS"
                } else {
                    "AUTO PREVIEW OFF"
                });
            }
            Out::PlaceMenu(k, anchor) => {
                let Some(f) = self.files.as_ref() else { return };
                let place = b.place_of(k);
                let items = b
                    .place_menu(k, &f.places)
                    .into_iter()
                    .map(|(label, cmd)| match (cmd, place) {
                        (Some(c), _) => row(label, Act::File(c)),
                        (None, Some(i)) => row(label, Act::RenamePlace(i)),
                        (None, None) => head(label.to_uppercase()),
                    })
                    .collect();
                self.open_menu(items, anchor);
            }
            Out::RowMenu(r, anchor) => {
                let Some(f) = self.files.as_ref() else { return };
                let items: Vec<Item> = b
                    .row_menu(r, f)
                    .into_iter()
                    .map(|(label, cmd)| row(label, Act::File(cmd)))
                    .collect();
                if !items.is_empty() {
                    self.open_menu(items, anchor);
                }
            }
        }
    }

    /// Put `p` into text slot `slot` (where it is: the project keeps the
    /// absolute path) and close the browser.
    fn load_file(&mut self, slot: usize, p: &std::path::Path) {
        self.close_browser();
        self.shared.set_string(slot, &p.to_string_lossy());
        let name = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_uppercase())
            .unwrap_or_default();
        self.flash(&name);
    }

    /// Copy a file (or a zip's files) into widget `w`'s library and load
    /// the first.
    fn import_into_library(&mut self, w: Option<usize>, p: &std::path::Path) {
        let Some(Widget::File {
            slot,
            exts,
            library,
            ..
        }) = w.and_then(|w| self.spec.widgets.get(w)).cloned()
        else {
            self.flash("NO LIBRARY HERE");
            return;
        };
        let lib = crate::files::library_dir(library);
        match lib.map(|l| crate::files::import(p, &l, exts)) {
            Some(Ok(files)) => {
                let n = files.len();
                if let Some(first) = files.first() {
                    if let Some(f) = self.files.as_mut() {
                        let _ = f
                            .store
                            .recent
                            .push_front(&first.to_string_lossy(), crate::filebrowse::RECENT_FILES);
                    }
                    self.load_file(slot, first);
                }
                self.flash(&format!(
                    "COPIED {n} FILE{} TO THE LIBRARY",
                    if n == 1 { "" } else { "S" }
                ));
            }
            Some(Err(e)) => self.flash(&e.to_string().to_uppercase()),
            None => self.flash("NO HOME FOLDER"),
        }
    }

    /// Results from the browser's workers, the preview lamp, the places
    /// file, and hover help.
    fn tick_browser(&mut self, now: Instant) {
        let (Some(b), Some(f)) = (self.browser.as_mut(), self.files.as_mut()) else {
            return;
        };
        b.poll(f);
        let playing = self
            .shared
            .preview
            .playing
            .load(std::sync::atomic::Ordering::Relaxed);
        if playing != b.playing {
            b.playing = playing;
            b.dirty = true;
        }
        if now.duration_since(self.places_checked) > Duration::from_secs(1) {
            self.places_checked = now;
            if f.places.reload_if_changed() {
                b.places_changed(&f.places);
            }
        }
        if b.hover != self.browser_help
            && self.menu.is_none()
            && self.entry.is_none()
            && now.duration_since(b.hover_since) > Duration::from_millis(700)
        {
            self.browser_help = b.hover;
            if let Some(t) = b.help() {
                self.message = Some((t, now + Duration::from_millis(2600)));
            }
        }
    }

    /// A frame with the browser open: the header, the browser when it
    /// changed, and a menu over it.
    fn draw_browser(&mut self, full: bool, mut dirty: Vec<R>) -> Vec<(i32, i32, i32, i32)> {
        let s = self.scale();
        let rect = self.browser_rect();
        let origin = self.origin();
        if let (Some(b), Some(f)) = (self.browser.as_mut(), self.files.as_ref()) {
            if full || b.dirty {
                let mut c = Canvas::new(&mut self.frame, s, &mut self.fonts);
                c.origin = origin;
                b.draw(&mut c, &self.pal, f);
                dirty.push(rect);
            }
        }
        if let Some(m) = self.menu.clone() {
            let area = m.rect.grow(4.0);
            if full || dirty.iter().any(|r| r.intersects(&area)) {
                self.draw_menu(&m);
                dirty.push(area);
            }
        }
        if full {
            return vec![(0, 0, self.frame.width() as i32, self.frame.height() as i32)];
        }
        dirty.iter().map(|r| self.dev(*r)).collect()
    }

    /// Open the file browser of the first file field for a picture or a
    /// test: in `start`, with these places, kept in memory (nothing is
    /// written), `select` selected and Recent filled with `recent`.
    pub fn preview_browser(
        &mut self,
        start: &std::path::Path,
        places: Vec<crate::filebrowse::Place>,
        select: Option<&str>,
        recent: &[std::path::PathBuf],
    ) {
        let mut f = Files::memory(places);
        for r in recent.iter().rev() {
            let _ = f.store.recent.push_front(&r.to_string_lossy(), 40);
        }
        self.files = Some(f);
        let Some(w) = self
            .spec
            .widgets
            .iter()
            .position(|w| matches!(w, Widget::File { .. }))
        else {
            return;
        };
        if let Some(f) = self.files.as_mut() {
            let key = match &self.spec.widgets[w] {
                Widget::File { slot, .. } => format!("{}.{slot}", self.info.slug),
                _ => String::new(),
            };
            f.store.set_last_folder(&key, start);
        }
        self.open_browser(w);
        if let (Some(b), Some(f)) = (self.browser.as_mut(), self.files.as_mut()) {
            b.settle(f);
            if let Some(name) = select {
                while b.selected().is_none_or(|e| e.name != name) {
                    if b.nav(Nav::Down, false, f) == Out::None && b.selected().is_none() {
                        break;
                    }
                    if b.sel.is_some_and(|s| s + 1 >= b.names().len()) {
                        break;
                    }
                }
            }
            b.settle(f);
            b.dirty = true;
        }
    }

    /// The folder picker for a picture: in `start`, these places, in
    /// memory.
    pub fn preview_folder_browser(
        &mut self,
        start: &std::path::Path,
        places: Vec<crate::filebrowse::Place>,
    ) {
        self.files = Some(Files::memory(places));
        self.open_folder_browser(0, start);
        if let (Some(b), Some(f)) = (self.browser.as_mut(), self.files.as_mut()) {
            b.settle(f);
        }
    }

    /// The browser, for tests and pictures.
    pub fn file_browser(&mut self) -> Option<(&mut Browser, &mut Files)> {
        match (self.browser.as_mut(), self.files.as_mut()) {
            (Some(b), Some(f)) => Some((b, f)),
            _ => None,
        }
    }

    /// Use these colours without saving them (screenshots, tests).
    pub fn preview_theme(&mut self, choice: &str, scale: f32) {
        self.settings.theme = choice.to_string();
        self.settings.scale = scale;
        self.theme = theme::resolve(choice);
        self.pal = Palette::from_theme(&self.theme.colors);
        self.rebuild();
    }

    /// Open a menu for a screenshot: "presets", "settings", "all",
    /// "tags", "tag:doom", "category:Bass", "search:doom bass",
    /// "favorites" or "recent" (the last two fill the lists in memory
    /// with a few presets, nothing is written).
    pub fn preview_menu(&mut self, which: &str) {
        let (what, arg) = which.split_once(':').unwrap_or((which, ""));
        match what {
            #[cfg(feature = "snap")]
            "browser" => crate::devtools::demo_browser(self, false),
            #[cfg(feature = "snap")]
            "folder" => crate::devtools::demo_browser(self, true),
            "presets" => self.open_preset_menu(),
            "settings" => self.open_settings_menu(),
            "all" => self.open_view(View::All),
            "tags" => self.open_view(View::Tags),
            "tag" => self.open_view(View::Tag(arg.trim().to_lowercase())),
            "category" => self.open_view(View::Category(arg.trim().to_string())),
            "search" => {
                self.reload_user();
                self.entry = Some(Entry::Search { text: arg.into() });
                self.refresh_search();
            }
            "favorites" | "recent" => {
                self.reload_user();
                let current = self.shared.preset_name();
                let mut names: Vec<String> = self
                    .presets()
                    .skip(2)
                    .step_by(7)
                    .take(4)
                    .map(|p| p.name.clone())
                    .collect();
                names.insert(0, current);
                self.favorites = NameList {
                    path: None,
                    names: names.clone(),
                };
                names.reverse();
                self.recent = NameList { path: None, names };
                if what == "recent" {
                    self.open_view(View::Recent);
                } else {
                    self.open_preset_menu();
                }
            }
            _ => {}
        }
    }

    fn apply_theme(&mut self) {
        self.theme = theme::resolve(&self.settings.theme);
        let pal = Palette::from_theme(&self.theme.colors);
        if pal != self.pal {
            self.pal = pal;
            self.rebuild();
        }
    }

    // ------------------------------------------------------------ frames

    /// Whether the editor wants frames soon (moving needles, reels, a drag).
    pub fn busy(&self) -> bool {
        self.frame_rate() > 0
            || self.drag.is_some()
            || self.shared.text_focused()
            || Instant::now() < self.active_until
            || self.message.is_some()
            || self.entry.is_some()
            || self
                .browser
                .as_ref()
                .zip(self.files.as_ref())
                .is_some_and(|(b, f)| b.busy(f))
    }

    /// The frames a second the plugin wants now (0: the kit's own pace).
    pub fn frame_rate(&self) -> u32 {
        self.spec.frame_rate.map_or(0, |f| f(&self.shared))
    }

    /// Advance and draw what changed; returns dirty rectangles in device pixels.
    pub fn tick(&mut self) -> Vec<(i32, i32, i32, i32)> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        // Follow theme changes (a few stat calls, once a second).
        if now.duration_since(self.theme_checked) > Duration::from_secs(1) {
            self.theme_checked = now;
            let st = theme::stamp();
            if st != self.theme_stamp {
                self.theme_stamp = st;
                self.apply_theme();
            }
        }
        if self.settings.reload_if_changed() {
            if self.device.is_some() {
                self.refit();
            } else if self.settings.scale != self.scale_of_base() {
                self.rebuild();
                self.resize_to = Some(self.size());
            }
            self.apply_theme();
        }
        let want = self.wanted_page();
        if want != self.page {
            self.set_page(want);
        }
        let act = self
            .shared
            .meters
            .activity
            .load(std::sync::atomic::Ordering::Relaxed);
        if act != self.activity {
            self.activity = act;
            self.active_until = now + Duration::from_millis(600);
        }
        // Help: the mouse rests on a control for a moment.
        if !self.help_shown
            && self.drag.is_none()
            && self.entry.is_none()
            && self.menu.is_none()
            && now.duration_since(self.hover_since) > Duration::from_millis(700)
        {
            let param = match self.hover {
                Some(Hit::Widget(i)) | Some(Hit::Segment(i, _)) => match self.spec.widgets.get(i) {
                    Some(Widget::Knob { param, .. })
                    | Some(Widget::Switch { param, .. })
                    | Some(Widget::Toggle { param, .. }) => Some(*param),
                    _ => None,
                },
                _ => None,
            };
            if let Some(p) = param.and_then(|p| self.params.get(p)) {
                self.help_shown = true;
                if !p.help.is_empty() {
                    self.message = Some((p.help.to_uppercase(), now + Duration::from_millis(2600)));
                }
            } else if let Some(t) = self.header_help() {
                self.help_shown = true;
                self.message = Some((t, now + Duration::from_millis(2600)));
            } else if let (Some(Hit::Display(i)), Some(f)) = (self.hover, self.spec.help) {
                self.help_shown = true;
                if let Some(Widget::Display { rect, id }) = self.spec.widgets.get(i) {
                    let (x, y) = self.mouse;
                    if let Some(t) = f(*id, x - rect.x, y - rect.y, *rect, &self.shared) {
                        self.message = Some((t.to_uppercase(), now + Duration::from_millis(2600)));
                    }
                }
            }
        }
        // A plugin asked for text (a name, a goal for an AI): open the LCD.
        if let Some((slot, dir)) = self.shared.take_folder_request() {
            self.open_folder_browser(slot, &dir);
        }
        if let Some(req) = self.shared.take_browse_request() {
            self.open_pick_browser(req);
        }
        self.tick_browser(now);
        if let Some((prompt, slot)) = self.shared.take_text_request() {
            let text = self.shared.string(slot);
            self.entry = Some(Entry::Text { prompt, slot, text });
            self.want_focus = true;
        }
        let sg = self
            .shared
            .status_gen
            .load(std::sync::atomic::Ordering::Acquire);
        if sg != self.status_seen {
            self.status_seen = sg;
            let st = self
                .shared
                .status
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default();
            if !st.is_empty() {
                self.message = Some((
                    st.to_uppercase(),
                    Instant::now() + Duration::from_millis(2200),
                ));
            }
        }
        if let Some((_, until)) = &self.message {
            if now > *until {
                self.message = None;
            }
        }
        let active = now < self.active_until;
        // Needles: the shared level is already averaged; ease the needle.
        let m = &self.shared.meters;
        let lv = [
            0.5 * (m.in_rms[0].get() + m.in_rms[1].get()),
            0.5 * (m.out_rms[0].get() + m.out_rms[1].get()),
        ];
        let peaks = [
            Meters::take_peak(&m.in_peak[0]).max(Meters::take_peak(&m.in_peak[1])),
            Meters::take_peak(&m.out_peak[0]).max(Meters::take_peak(&m.out_peak[1])),
        ];
        for k in 0..2 {
            let target = if active { vu_position(lv[k]) } else { 0.0 };
            let a = (dt * 12.0).min(1.0);
            self.needles[k] += (target - self.needles[k]) * a;
            if peaks[k] > crate::dsp::db_to_gain(-1.0) {
                self.peak_hold[k] = now + Duration::from_millis(900);
            }
        }
        if active && self.settings.animate {
            let speed = self
                .spec
                .widgets
                .iter()
                .find_map(|w| match w {
                    Widget::Reels {
                        speed_param: Some(p),
                        ..
                    } => Some(*p),
                    _ => None,
                })
                .map(|p| 1.0 + self.shared.get(p) * 0.5)
                .unwrap_or(1.0);
            // The reels step at 15 frames a second: smooth to the eye, half
            // the drawing of 30.
            self.reel_clock += dt;
            if self.reel_clock >= 1.0 / 15.0 {
                self.reel_angle =
                    (self.reel_angle + self.reel_clock * 2.6 * speed) % std::f32::consts::TAU;
                self.reel_clock = 0.0;
            }
        }
        let rects = self.draw(now);
        self.changed(rects)
    }

    /// The parts of `rects` whose pixels differ from what the window
    /// shows: thin strips for a moving playhead instead of the whole
    /// display. Columns that changed are grouped into runs (gaps under 12
    /// pixels joined), each run with the rows that changed in it.
    fn changed(&mut self, rects: Vec<(i32, i32, i32, i32)>) -> Vec<(i32, i32, i32, i32)> {
        let (w, h) = (self.frame.width() as i32, self.frame.height() as i32);
        if self.shown.width() != self.frame.width() || self.shown.height() != self.frame.height() {
            self.shown = self.frame.clone();
            return rects;
        }
        let stride = w as usize * 4;
        let mut out = Vec::new();
        for (x, y, rw, rh) in rects {
            let (x0, y0) = (x.clamp(0, w), y.clamp(0, h));
            let (x1, y1) = ((x + rw).clamp(0, w), (y + rh).clamp(0, h));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let new = self.frame.data();
            let old = self.shown.data();
            // For each column: the first and last row that changed.
            let mut cols: Vec<Option<(i32, i32)>> = vec![None; (x1 - x0) as usize];
            for yy in y0..y1 {
                let row = yy as usize * stride;
                let a = &new[row + x0 as usize * 4..row + x1 as usize * 4];
                let b = &old[row + x0 as usize * 4..row + x1 as usize * 4];
                if a == b {
                    continue;
                }
                for (k, (pa, pb)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
                    if pa != pb {
                        let c = &mut cols[k];
                        *c = Some(match *c {
                            Some((t, _)) => (t, yy),
                            None => (yy, yy),
                        });
                    }
                }
            }
            let mut run: Option<(i32, i32, i32, i32)> = None;
            let mut gap = 0;
            for (k, c) in cols.iter().enumerate() {
                let cx = x0 + k as i32;
                match (c, run.as_mut()) {
                    (Some((t, b)), Some(r)) => {
                        r.1 = r.1.max(cx);
                        r.2 = r.2.min(*t);
                        r.3 = r.3.max(*b);
                        gap = 0;
                    }
                    (Some((t, b)), None) => {
                        run = Some((cx, cx, *t, *b));
                        gap = 0;
                    }
                    (None, Some(_)) => {
                        gap += 1;
                        if gap >= 12 {
                            out.extend(run.take());
                        }
                    }
                    (None, None) => {}
                }
            }
            out.extend(run);
        }
        let out: Vec<(i32, i32, i32, i32)> = out
            .into_iter()
            .map(|(a, b, t, bt)| (a, t, b - a + 1, bt - t + 1))
            .collect();
        // The window shows these now.
        let new = self.frame.data();
        let shown = self.shown.data_mut();
        for &(x, y, rw, rh) in &out {
            for yy in y..y + rh {
                let i = yy as usize * stride + x as usize * 4;
                let n = rw as usize * 4;
                shown[i..i + n].copy_from_slice(&new[i..i + n]);
            }
        }
        out
    }

    /// Hover help for the arrows and the star.
    fn header_help(&self) -> Option<String> {
        let list = || {
            let name = self.shared.preset_name();
            let (label, _) = self.step_names(&name);
            if label.is_empty() || label == "ALL" {
                "ALL PRESETS".to_string()
            } else {
                label
            }
        };
        match self.hover? {
            Hit::Prev => Some(format!("BACK IN {} (SHIFT: ALL)", list())),
            Hit::Next => Some(format!("NEXT IN {} (SHIFT: ALL)", list())),
            Hit::Page(k) => Some(format!("{} PAGE", self.spec.pages.get(k)?.to_uppercase())),
            Hit::Star if self.is_favorite() => Some("REMOVE FROM FAVORITES".into()),
            Hit::Star => Some("ADD TO FAVORITES".into()),
            _ => None,
        }
    }

    fn scale_of_base(&self) -> f32 {
        self.base.width() as f32 / self.spec.width
    }

    fn cursor_on(&self, now: Instant) -> bool {
        (now.duration_since(self.born).as_millis() / 450) % 2 == 0
    }

    fn header_look(&self, now: Instant) -> Look {
        let text = self.lcd_text(self.cursor_on(now));
        Look::Header(format!(
            "{text}|{}|{:?}|{}|{}|{}",
            self.slot,
            self.hover,
            self.shared.modified(),
            self.is_favorite(),
            self.lcd_subline().1
        ))
    }

    fn lcd_text(&self, cursor: bool) -> String {
        if let Some(e) = &self.entry {
            let c = if cursor { "_" } else { " " };
            // Long text: the LCD shows its end, where you type.
            let tail = |t: &str| -> String {
                let n = t.chars().count();
                if n > 28 {
                    format!("..{}", t.chars().skip(n - 26).collect::<String>())
                } else {
                    t.to_string()
                }
            };
            return match e {
                Entry::Value { param, text } => {
                    format!("{}: {text}{c}", self.params[*param].short.to_uppercase())
                }
                Entry::SaveAs { text } => format!("SAVE AS: {text}{c}"),
                Entry::Text { prompt, text, .. } => {
                    format!("{}: {}{c}", prompt.to_uppercase(), tail(text))
                }
                Entry::Search { text } => format!("FIND: {}{c}", tail(text)),
                Entry::PlaceName { text, .. } => format!("PLACE NAME: {}{c}", tail(text)),
            };
        }
        if let Some((m, _)) = &self.message {
            return m.clone();
        }
        let mut name = self.shared.preset_name().to_uppercase();
        if self.shared.modified() {
            name.push('*');
        }
        name
    }

    fn widget_look(&self, w: &Widget, i: usize, now: Instant) -> Look {
        let hover = matches!(self.hover, Some(Hit::Widget(h)) | Some(Hit::Segment(h, _)) if h == i);
        let dragging = self.drag.as_ref().is_some_and(|d| d.widget == i);
        match w {
            Widget::Knob { param, .. } | Widget::Toggle { param, .. } => Look::Value(
                self.shared.get(*param).to_bits(),
                hover,
                dragging,
                self.hw_state(*param),
            ),
            Widget::Switch { param, .. } => {
                let seg = match self.hover {
                    Some(Hit::Segment(h, s)) if h == i => s as u32 + 1,
                    _ => 0,
                };
                Look::Value(
                    self.shared.get(*param).to_bits() ^ (seg << 24),
                    hover,
                    false,
                    0,
                )
            }
            Widget::Vu { meter, .. } => {
                let k = if *meter == MeterSource::Input { 0 } else { 1 };
                Look::Needle((self.needles[k] * 600.0) as i32, now < self.peak_hold[k])
            }
            Widget::Reduction { .. } => {
                Look::Lamps(reduction_lamps(self.shared.meters.reduction.get()))
            }
            Widget::Reels { .. } => Look::Reels((self.reel_angle * 100.0) as i32),
            Widget::Group { .. } => Look::None,
            Widget::Display { id, .. } => {
                Look::Display(self.spec.look.map(|f| f(*id, &self.shared)).unwrap_or(0))
            }
            Widget::File { slot, .. } => {
                Look::Header(format!("{}|{hover}", self.shared.string(*slot)))
            }
        }
    }

    /// The hardware knob of parameter `param`: its state + 1 (0: none).
    fn hw_state(&self, param: usize) -> u8 {
        match self.spec.hw_knobs.iter().position(|k| k.param == param) {
            Some(k) => self.shared.hw.get(k) + 1,
            None => 0,
        }
    }

    /// The compact strip of the hardware knobs (`EditorSpec::hw_strip`).
    fn draw_hw_strip(&mut self, r: R) {
        let pal = self.pal;
        let knobs = self.spec.hw_knobs;
        let shared = self.shared.clone();
        let mut c = self.canvas(Some(r));
        let rows = if r.h >= 24.0 { 2 } else { 1 };
        let cols = knobs.len().div_ceil(rows).max(1);
        let cw = r.w / cols as f32;
        let rh = r.h / rows as f32;
        for (k, kn) in knobs.iter().enumerate() {
            let (col, row) = (k % cols, k / cols);
            let x = r.x + col as f32 * cw + 2.0;
            let y = r.y + row as f32 * rh + rh * 0.5;
            let state = shared.hw.get(k);
            let w = crate::hw::draw_tag(&mut c, x, y, k, state, &pal);
            let lit = state == crate::hw::STATE_ACTIVE;
            c.text_spaced(
                Face::Sans,
                7.0,
                x + w + 4.0,
                y - 7.0 * 0.63,
                Align::Left,
                if lit { pal.text } else { pal.label },
                if lit { 1.0 } else { 0.8 },
                &kn.label.to_uppercase(),
                0.4,
            );
        }
    }

    fn draw(&mut self, now: Instant) -> Vec<(i32, i32, i32, i32)> {
        let mut dirty: Vec<R> = Vec::new();
        let modal = self.spec.modal.and_then(|f| f(&self.shared));
        if modal != self.modal_was {
            // Opened or closed: everything again.
            self.modal_was = modal;
            self.full = true;
            for l in self.looks.iter_mut() {
                *l = Look::None;
            }
        }
        let full = std::mem::take(&mut self.full);
        if full {
            let (w, h) = (self.frame.width() as i32, self.frame.height() as i32);
            copy_rect(&self.base, &mut self.frame, 0, 0, w, h);
        }
        // Header.
        let hl = self.header_look(now);
        if full || hl != self.header_look {
            let r = R::new(0.0, 0.0, self.spec.width, HEADER);
            self.begin_region(r);
            self.draw_header();
            self.end_region();
            self.header_look = hl;
            dirty.push(r);
        }
        if self.browser.is_some() {
            return self.draw_browser(full, dirty);
        }
        // A zero-width tab row: the plugin draws its own tabs.
        if !self.spec.pages.is_empty() && self.spec.page_tabs.w > 0.0 {
            let tl = Look::Tabs(self.page, self.hover);
            if full || tl != self.tabs_look {
                let r = self.spec.page_tabs.grow(1.0);
                self.begin_region(r);
                self.draw_tabs();
                self.end_region();
                self.tabs_look = tl;
                dirty.push(r);
            }
        }
        // One widget at a time (a small copy, no allocation): the list
        // itself is not cloned every frame.
        for i in 0..self.spec.widgets.len() {
            let wi = self.spec.widgets[i].clone();
            let w = &wi;
            if !shown(&self.spec, w, i, self.page, modal) {
                continue;
            }
            let look = self.widget_look(w, i, now);
            let overlay = match (w, self.spec.overlay_look) {
                (Widget::Display { id, .. }, Some(f)) => f(*id, &self.shared),
                _ => 0,
            };
            if !full && look == self.looks[i] {
                if overlay != 0 && overlay != self.over_looks[i] && self.content[i].is_some() {
                    // Only the overlay moved: restore its old strips from
                    // the cached content and draw it again.
                    for r in std::mem::take(&mut self.over_rects[i]) {
                        let d = self.dev(r);
                        if let Some((pm, x, y)) = &self.content[i] {
                            restore(pm, *x, *y, &mut self.frame, d);
                        }
                        dirty.push(r);
                    }
                    let rects = self.draw_overlay(w);
                    dirty.extend(rects.iter().copied());
                    self.over_rects[i] = rects;
                    self.over_looks[i] = overlay;
                }
                continue;
            }
            let r = dyn_rect(w);
            self.begin_region(r);
            self.draw_dynamic(w, i, r);
            if overlay != 0 {
                self.content[i] = self.region.clone();
            } else {
                self.content[i] = None;
            }
            self.end_region();
            if overlay != 0 {
                self.over_rects[i] = self.draw_overlay(w);
                self.over_looks[i] = overlay;
            } else {
                self.over_rects[i].clear();
            }
            self.looks[i] = look;
            dirty.push(r);
        }
        // The hardware knobs' strip.
        let strip = self.spec.hw_strip;
        if strip.w > 0.0 && !self.spec.hw_knobs.is_empty() && modal.is_none() {
            let look = self.shared.hw.look();
            if full || Some(look) != self.hw_strip_look {
                self.begin_region(strip);
                self.draw_hw_strip(strip);
                self.end_region();
                self.hw_strip_look = Some(look);
                dirty.push(strip);
            }
        }
        // An open menu lies over everything: whatever moved under it (the
        // reels, a needle) was just drawn, so draw the menu again on top.
        if let Some(m) = self.menu.clone() {
            let area = m.rect.grow(4.0);
            if full || dirty.iter().any(|r| r.intersects(&area)) {
                self.draw_menu(&m);
                dirty.push(area);
            }
        }
        if full {
            return vec![(0, 0, self.frame.width() as i32, self.frame.height() as i32)];
        }
        dirty.iter().map(|r| self.dev(*r)).collect()
    }

    /// Draw a display's overlay straight into the frame.
    fn draw_overlay(&mut self, w: &Widget) -> Vec<R> {
        let (Widget::Display { rect, id }, Some(f)) = (w, self.spec.overlay) else {
            return Vec::new();
        };
        let (rect, id) = (*rect, *id);
        let pal = self.pal;
        let shared = self.shared.clone();
        let mut c = self.canvas(None);
        f(id, &mut c, rect, &shared, &pal)
    }

    /// Draw the next control into a small copy of the faceplate under it
    /// (no full-window masks), then `end_region` puts it into the frame.
    fn begin_region(&mut self, r: R) {
        let d = self.dev(r);
        self.region = crop(&self.base, d.0, d.1, d.2, d.3).map(|pm| (pm, d.0, d.1));
    }

    fn end_region(&mut self) {
        if let Some((pm, x, y)) = self.region.take() {
            paste(&mut self.frame, &pm, x, y);
        }
    }

    fn canvas(&mut self, _clip: Option<R>) -> Canvas<'_> {
        let scale = self.scale();
        match self.region.as_mut() {
            Some((pm, x, y)) => {
                let origin = (
                    (*x - self.off.0) as f32 / scale,
                    (*y - self.off.1) as f32 / scale,
                );
                let mut c = Canvas::new(pm, scale, &mut self.fonts);
                c.origin = origin;
                c
            }
            None => {
                let origin = (-(self.off.0 as f32) / scale, -(self.off.1 as f32) / scale);
                let mut c = Canvas::new(&mut self.frame, scale, &mut self.fonts);
                c.origin = origin;
                c
            }
        }
    }

    fn draw_header(&mut self) {
        let pal = self.pal;
        let w = self.spec.width;
        let lcd = lcd_rect(w);
        let text = self.lcd_text(self.cursor_on(Instant::now()));
        let (cat_only, category) = self.lcd_subline();
        let favorite = self.is_favorite();
        let editing = self.entry.is_some() || self.message.is_some();
        let hover = self.hover;
        let slot = self.slot;
        let rects = self.header_rects();
        let mut c = self.canvas(Some(R::new(0.0, 0.0, w, HEADER)));
        // LCD glass.
        c.rrect(lcd, 4.0, pal.lcd_bg, 1.0);
        let inner = lcd.shrink(3.0);
        // Scan lines.
        let mut y = inner.y;
        while y < inner.bottom() {
            c.rect(R::new(inner.x, y, inner.w, 1.0), pal.lcd_on, 0.025);
            y += 3.0;
        }
        // Arrows.
        for (hit, r, glyph) in [(Hit::Prev, rects[0].1, "<"), (Hit::Next, rects[1].1, ">")] {
            let on = hover == Some(hit);
            c.retro(
                r.cx() - 6.0,
                r.cy() - 5.5,
                1.6,
                if on {
                    pal.lcd_on
                } else {
                    pal.lcd_dim.mix(pal.lcd_on, 0.5)
                },
                None,
                glyph,
            );
        }
        // The favorite star.
        {
            let r = rects[7].1;
            let on = hover == Some(Hit::Star);
            let col = if favorite || on {
                pal.lcd_on
            } else {
                pal.lcd_dim.mix(pal.lcd_on, 0.45)
            };
            let pts = star_points(r.cx(), r.cy(), 6.0, 2.5);
            if favorite {
                c.polygon(&pts, col, 1.0);
            } else {
                let mut ring = pts.clone();
                ring.push(pts[0]);
                c.polyline(&ring, col, if on { 0.9 } else { 0.7 }, 1.1);
            }
        }
        // Text: fit the retro font, shrink when long. Text too long for
        // the smallest retro size (a help line) is set in the small font
        // on up to two lines between the arrows and the star.
        let max_w = lcd.w - 56.0 - 2.0 * STAR;
        let n = text.chars().count().max(1) as f32;
        if n * 8.0 > max_w {
            let (size, lines) = lcd_wrap(&mut c, &text, max_w);
            let lh = size * 1.25;
            let top = lcd.cy() - lh * lines.len() as f32 * 0.5;
            for (i, line) in lines.iter().enumerate() {
                c.text_spaced(
                    Face::Mono,
                    size,
                    lcd.cx(),
                    top + i as f32 * lh,
                    Align::Center,
                    pal.lcd_on,
                    1.0,
                    line,
                    1.1,
                );
            }
        }
        let wrapped = n * 8.0 > max_w;
        let px = (max_w / (n * 8.0)).clamp(1.0, 2.0);
        let tw = n * 8.0 * px;
        let ty = if category.is_empty() || editing {
            lcd.cy() - 3.5 * px
        } else {
            lcd.cy() - 3.5 * px - 4.0
        };
        if !wrapped {
            c.retro(
                lcd.cx() - tw * 0.5 + 1.0,
                ty + 1.0,
                px,
                pal.lcd_on.mix(pal.lcd_bg, 0.75),
                None,
                &text,
            );
            c.retro(lcd.cx() - tw * 0.5, ty, px, pal.lcd_on, None, &text);
        }
        if !category.is_empty() && !editing && !wrapped {
            // The category and the list the arrows step through; only the
            // category when that does not fit.
            let room = lcd.w - 56.0 - 2.0 * STAR;
            let line = if c.text_width(Face::Mono, 7.5, &category, 1.2) <= room {
                category
            } else {
                cat_only
            };
            c.text_spaced(
                Face::Mono,
                7.5,
                lcd.cx(),
                lcd.bottom() - 12.0,
                Align::Center,
                pal.lcd_on,
                0.55,
                &line,
                1.2,
            );
        }
        if hover == Some(Hit::Lcd) {
            c.rrect_stroke(lcd.shrink(1.0), 3.0, pal.lcd_on, 0.25, 1.0);
        }
        // Buttons.
        for (hit, r, label) in [
            (Hit::SlotA, rects[3].1, "A"),
            (Hit::SlotB, rects[4].1, "B"),
            (Hit::Save, rects[5].1, "SAVE"),
            (Hit::Gear, rects[6].1, ""),
        ] {
            let lit = (hit == Hit::SlotA && slot == 0) || (hit == Hit::SlotB && slot == 1);
            button(&mut c, r, &pal, hover == Some(hit), lit);
            if hit == Hit::Gear {
                gear(
                    &mut c,
                    r.cx(),
                    r.cy(),
                    7.0,
                    if hover == Some(hit) {
                        pal.text
                    } else {
                        pal.label
                    },
                );
            } else {
                c.text_spaced(
                    Face::Sans,
                    10.0,
                    r.cx(),
                    r.cy() - 6.5,
                    Align::Center,
                    if lit { pal.led } else { pal.text },
                    1.0,
                    label,
                    0.8,
                );
            }
        }
    }

    fn draw_dynamic(&mut self, w: &Widget, i: usize, r: R) {
        let pal = self.pal;
        let hover = matches!(self.hover, Some(Hit::Widget(h)) if h == i);
        let dragging = self.drag.as_ref().is_some_and(|d| d.widget == i);
        let seg_hover = match self.hover {
            Some(Hit::Segment(h, s)) if h == i => Some(s),
            _ => None,
        };
        let shared = self.shared.clone();
        let params = self.params;
        let needles = self.needles;
        let now = Instant::now();
        let peaks = [now < self.peak_hold[0], now < self.peak_hold[1]];
        let reel = self.reel_angle;
        let draw_fn = self.spec.draw;
        let hw_knobs = self.spec.hw_knobs;
        let sprites = std::mem::take(&mut self.sprites);
        let mut c = self.canvas(Some(r));
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                let p = &params[*param];
                let v = shared.get(*param);
                knob_dynamic(&mut c, *x, *y, *size, p, v, &pal, hover || dragging);
                // Its hardware knob's tag in the top left corner.
                if let Some(k) = hw_knobs.iter().position(|k| k.param == *param) {
                    let r = size * 0.5;
                    crate::hw::draw_tag(
                        &mut c,
                        x - r - 7.0,
                        y - r - 3.0,
                        k,
                        shared.hw.get(k),
                        &pal,
                    );
                }
            }
            Widget::Switch { param, rect, .. } => {
                let p = &params[*param];
                let v = shared.get(*param) as usize;
                let Kind::Choice(opts) = p.kind else { return };
                let n = opts.len();
                let sw = rect.w / n as f32;
                for (k, o) in opts.iter().enumerate() {
                    let br = R::new(rect.x + k as f32 * sw + 1.0, rect.y, sw - 2.0, rect.h);
                    let on = k == v;
                    button(&mut c, br, &pal, seg_hover == Some(k), on);
                    lamp(&mut c, br.x + 8.0, br.cy(), 2.6, &pal, on);
                    let label = o.to_uppercase();
                    // The label sits in the room right of the lamp and
                    // shrinks when a narrow button would make them touch.
                    let room = (br.w - 18.0).max(8.0);
                    let mut size = 9.5;
                    let mut sp = 0.6;
                    while size > 7.0 && c.text_width(Face::Sans, size, &label, sp) > room - 2.0 {
                        size -= 0.5;
                        sp = 0.3;
                    }
                    c.text_spaced(
                        Face::Sans,
                        size,
                        br.x + 14.0 + room * 0.5,
                        br.cy() - size * 0.63,
                        Align::Center,
                        if on { pal.text } else { pal.label },
                        1.0,
                        &label,
                        sp,
                    );
                }
            }
            Widget::Toggle { param, rect, label } => {
                let on = shared.get(*param) >= 0.5;
                button(&mut c, *rect, &pal, hover, on);
                lamp(&mut c, rect.x + 10.0, rect.cy(), 3.0, &pal, on);
                c.text_spaced(
                    Face::Sans,
                    9.5,
                    rect.cx() + 6.0,
                    rect.cy() - 6.0,
                    Align::Center,
                    if on { pal.text } else { pal.label },
                    1.0,
                    &label.to_uppercase(),
                    0.6,
                );
            }
            Widget::Vu { meter, rect, .. } => {
                let k = if *meter == MeterSource::Input { 0 } else { 1 };
                vu_needle(&mut c, *rect, needles[k], peaks[k], &pal);
            }
            Widget::Reduction { rect } => {
                let lit = reduction_lamps(shared.meters.reduction.get());
                reduction_dynamic(&mut c, *rect, lit, &pal);
            }
            Widget::Reels { rect, .. } => {
                reels_dynamic(&mut c, *rect, reel, &sprites);
            }
            Widget::Display { rect, id } => {
                if let Some(draw) = draw_fn {
                    draw(*id, &mut c, *rect, &shared, &pal);
                }
            }
            Widget::File { slot, rect, .. } => {
                let path = shared.string(*slot);
                let name = std::path::Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_uppercase())
                    .unwrap_or_else(|| "NONE".into());
                c.rrect(*rect, 4.0, pal.lcd_bg, 1.0);
                if hover {
                    c.rrect_stroke(rect.shrink(1.0), 3.0, pal.lcd_on, 0.3, 1.0);
                }
                let n = name.chars().count().max(1) as f32;
                let px = ((rect.w - 30.0) / (n * 8.0)).clamp(0.9, 1.6);
                c.retro(
                    rect.x + 9.0,
                    rect.cy() - 3.5 * px,
                    px,
                    pal.lcd_on,
                    None,
                    &name,
                );
                c.text(
                    Face::Sans,
                    10.0,
                    rect.right() - 14.0,
                    rect.cy() - 7.0,
                    Align::Center,
                    pal.lcd_on,
                    0.8,
                    "v",
                );
            }
            Widget::Group { .. } => {}
        }
        self.sprites = sprites;
    }

    /// The page tabs: a row of buttons, the current one lit.
    fn draw_tabs(&mut self) {
        let pal = self.pal;
        let page = self.page;
        let hover = match self.hover {
            Some(Hit::Page(k)) => Some(k),
            _ => None,
        };
        let rects: Vec<R> = (0..self.spec.pages.len())
            .map(|k| self.tab_rect(k))
            .collect();
        let pages = self.spec.pages;
        let lit = self.tab_of(page);
        let mut c = self.canvas(None);
        for (k, (name, br)) in pages.iter().zip(rects).enumerate() {
            let on = k == lit;
            button(&mut c, br, &pal, hover == Some(k), on);
            lamp(&mut c, br.x + 10.0, br.cy(), 2.8, &pal, on);
            // A name too wide for its tab (many pages): tighter, then
            // smaller, clear of the lamp. One that fits draws as always.
            let label = name.to_uppercase();
            let room = br.w - 20.0;
            let (mut size, mut sp) = (9.5f32, 0.8f32);
            if c.text_width(Face::Sans, size, &label, sp) > room {
                sp = 0.0;
                while size > 7.0 && c.text_width(Face::Sans, size, &label, sp) > room {
                    size -= 0.5;
                }
            }
            c.text_spaced(
                Face::Sans,
                size,
                br.cx() + 6.0,
                br.cy() - size * 0.63,
                Align::Center,
                if on { pal.text } else { pal.label },
                1.0,
                &label,
                sp,
            );
        }
    }

    fn draw_menu(&mut self, m: &Menu) {
        let pal = self.pal;
        let mut c = self.canvas(None);
        // An opaque frame (a translucent shadow would darken with each redraw).
        c.rrect(m.rect.grow(2.0), 7.0, pal.panel.mix(Rgb::BLACK, 0.7), 1.0);
        c.rrect(m.rect, 5.0, pal.panel.mix(Rgb::BLACK, 0.2), 1.0);
        c.rrect_stroke(m.rect, 5.0, pal.edge, 1.0, 1.0);
        for (row, item) in m.items.iter().enumerate().skip(m.scroll).take(m.rows) {
            let y = m.rect.y + 4.0 + (row - m.scroll) as f32 * ROW;
            let r = R::new(m.rect.x + 4.0, y, m.rect.w - 8.0, ROW);
            if item.header {
                c.text_spaced(
                    Face::Sans,
                    8.5,
                    r.x + 8.0,
                    y + 5.0,
                    Align::Left,
                    pal.accent,
                    0.9,
                    &item.label,
                    1.0,
                );
                continue;
            }
            if m.hover == Some(row) {
                c.rrect(r, 3.0, pal.accent, 0.22);
            }
            if item.checked {
                lamp(&mut c, r.x + 10.0, r.cy(), 2.6, &pal, true);
            }
            let (main, detail) = item
                .label
                .split_once('\t')
                .unwrap_or((item.label.as_str(), ""));
            c.text(
                Face::Sans,
                11.5,
                r.x + 22.0,
                y + 3.0,
                Align::Left,
                pal.text,
                1.0,
                main,
            );
            if !detail.is_empty() {
                c.text(
                    Face::Sans,
                    10.0,
                    r.right() - 10.0,
                    y + 4.0,
                    Align::Right,
                    pal.label,
                    0.9,
                    detail,
                );
            }
        }
        if m.items.len() > m.rows {
            let track = m.rect.shrink(4.0);
            let h = track.h * m.rows as f32 / m.items.len() as f32;
            let y = track.y + (track.h - h) * m.scroll as f32 / (m.items.len() - m.rows) as f32;
            c.rrect(R::new(track.right() - 3.0, y, 3.0, h), 1.5, pal.label, 0.6);
        }
    }
}

/// A five-pointed star around (cx, cy).
fn star_points(cx: f32, cy: f32, outer: f32, inner: f32) -> Vec<(f32, f32)> {
    (0..10)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let r = if k % 2 == 0 { outer } else { inner };
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Logical to device pixels, rounded outwards.
fn to_device(r: R, s: f32) -> (i32, i32, i32, i32) {
    let x0 = (r.x * s).floor() as i32;
    let y0 = (r.y * s).floor() as i32;
    let x1 = (r.right() * s).ceil() as i32;
    let y1 = (r.bottom() * s).ceil() as i32;
    (x0, y0, x1 - x0, y1 - y0)
}

/// Copy device rectangle `d` from `src` (whose top left is at `x`, `y` in
/// the frame) into the frame.
fn restore(src: &Pixmap, x: i32, y: i32, frame: &mut Pixmap, d: (i32, i32, i32, i32)) {
    let (fw, fh) = (frame.width() as i32, frame.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let x0 = d.0.max(x).max(0);
    let y0 = d.1.max(y).max(0);
    let x1 = (d.0 + d.2).min(x + sw).min(fw);
    let y1 = (d.1 + d.3).min(y + sh).min(fh);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let s = src.data();
    let f = frame.data_mut();
    for yy in y0..y1 {
        let a = (((yy - y) * sw + (x0 - x)) * 4) as usize;
        let n = ((x1 - x0) * 4) as usize;
        let b = ((yy * fw + x0) * 4) as usize;
        f[b..b + n].copy_from_slice(&s[a..a + n]);
    }
}

/// A long LCD line (a help text) in the small font: the largest size from
/// 10 down to 7 at which it wraps into two lines of `max_w`, the second
/// cut short with ".." if it still does not fit.
fn lcd_wrap(c: &mut Canvas, text: &str, max_w: f32) -> (f32, Vec<String>) {
    let wrap = |c: &mut Canvas, size: f32| -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in text.split_whitespace() {
            let next = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            if !cur.is_empty() && c.text_width(Face::Mono, size, &next, 1.1) > max_w {
                lines.push(std::mem::replace(&mut cur, word.to_string()));
            } else {
                cur = next;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        lines
    };
    for size in [10.0, 9.0, 8.0, 7.5, 7.0] {
        let lines = wrap(c, size);
        let wide = lines
            .iter()
            .any(|l| c.text_width(Face::Mono, size, l, 1.1) > max_w);
        if lines.len() <= 2 && !wide {
            return (size, lines);
        }
    }
    let size = 7.0;
    let mut lines = wrap(c, size);
    lines.truncate(2);
    for l in lines.iter_mut() {
        while c.text_width(Face::Mono, size, &format!("{l}.."), 1.1) > max_w && l.pop().is_some() {}
    }
    if let Some(l) = lines.last_mut() {
        l.push_str("..");
    }
    (size, lines)
}

pub fn lcd_rect(width: f32) -> R {
    let w = (width * 0.42).clamp(240.0, 380.0);
    R::new(width * 0.5 - w * 0.5 + 10.0, 8.0, w, 36.0)
}

/// The area a widget's moving parts may touch.
fn dyn_rect(w: &Widget) -> R {
    match w {
        Widget::Knob { x, y, size, .. } => R::new(
            x - size * 0.5 - 8.0,
            y - size * 0.5 - 8.0,
            size + 16.0,
            size + 30.0,
        ),
        Widget::Switch { rect, .. } | Widget::Toggle { rect, .. } => rect.grow(1.0),
        Widget::Vu { rect, .. } => rect.shrink(3.0),
        Widget::Reduction { rect } => *rect,
        Widget::Reels { rect, .. } => rect.shrink(4.0),
        Widget::Group { rect, .. } => *rect,
        Widget::Display { rect, .. } => *rect,
        Widget::File { rect, .. } => rect.grow(1.0),
    }
}

/// VU scale position 0..1 for a linear RMS level (0 VU = -18 dBFS).
pub fn vu_position(rms: f32) -> f32 {
    let db = crate::dsp::gain_to_db(rms.max(1e-6)) + 18.0;
    (0.8 + db / 36.0).clamp(0.0, 1.08)
}

fn reduction_lamps(db: f32) -> u32 {
    const STEPS: [f32; 8] = [0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0];
    STEPS.iter().filter(|&&s| db >= s).count() as u32
}

// -------------------------------------------------------------- drawing

fn draw_faceplate(c: &mut Canvas, spec: &EditorSpec, pal: &Palette, info: &PluginInfo) {
    let (w, h) = (spec.width, spec.height);
    // Chassis with a soft vertical light and fine brushed lines.
    c.gradient(R::new(0.0, 0.0, w, h), 0.0, pal.chassis_hi, pal.chassis_lo);
    let mut seed = 0x9e37_79b9u32;
    let mut y = 0.0;
    while y < h {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let a = 0.015 + (seed % 100) as f32 / 100.0 * 0.03;
        let col = if (seed >> 8) % 2 == 0 {
            Rgb::WHITE
        } else {
            Rgb::BLACK
        };
        c.rect(R::new(0.0, y, w, 1.0), col, a);
        y += 2.0;
    }
    // Header strip.
    c.gradient(
        R::new(0.0, 0.0, w, HEADER),
        0.0,
        pal.panel.mix(Rgb::WHITE, 0.04),
        pal.panel.mix(Rgb::BLACK, 0.1),
    );
    c.rect(R::new(0.0, HEADER - 1.0, w, 1.0), Rgb::BLACK, 0.45);
    c.rect(R::new(0.0, HEADER, w, 1.0), Rgb::WHITE, 0.07);
    // Logo in the retro font with an accent bar (the NIRUX stripes).
    // A long name gets smaller dots so it ends before the preset LCD.
    let room = lcd_rect(w).x - 15.0 - 10.0;
    let name = spec.logo.unwrap_or(info.name);
    let chars = name.chars().count().max(1) as f32;
    let px = (room / (8.0 * chars)).clamp(1.6, 2.6);
    let top = 9.0 + (2.6 - px) * 3.5;
    c.retro_dots(16.0, top + 1.0, px, 1.0, Rgb::BLACK, None, name);
    c.retro_dots(15.0, top, px, 1.0, pal.text, None, name);
    for (k, a) in [1.0f32, 0.7, 0.45].iter().enumerate() {
        c.rect(
            R::new(16.0 + k as f32 * 9.0, 32.0, 7.0, 3.0),
            pal.accent,
            *a,
        );
    }
    c.text_spaced(
        Face::Sans,
        8.0,
        46.0,
        30.5,
        Align::Left,
        pal.label,
        1.0,
        spec.tagline,
        1.3,
    );
    // Screws in the corners.
    for (x, y) in [
        (8.0, HEADER + 8.0),
        (w - 8.0, HEADER + 8.0),
        (8.0, h - 8.0),
        (w - 8.0, h - 8.0),
    ] {
        c.circle(x, y, 3.2, pal.chassis_lo.mix(Rgb::BLACK, 0.3), 1.0);
        c.circle(x, y, 2.6, pal.chassis_hi, 1.0);
        c.line(
            x - 1.8,
            y - 1.0,
            x + 1.8,
            y + 1.0,
            pal.chassis_lo.mix(Rgb::BLACK, 0.4),
            1.0,
            0.9,
        );
    }
    // Badge bottom right.
    let badge = "NIRUX AUDIO";
    c.text_spaced(
        Face::Sans,
        7.5,
        w - 18.0,
        h - 15.0,
        Align::Right,
        pal.label,
        0.8,
        badge,
        1.6,
    );
}

fn engraved(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, text: &str, size: f32) {
    let up = text.to_uppercase();
    let (hi, lo) = if pal.light {
        (Rgb::WHITE, pal.label)
    } else {
        (Rgb::BLACK, pal.label)
    };
    c.text_spaced(Face::Sans, size, x, y + 0.8, align, hi, 0.5, &up, 1.2);
    c.text_spaced(Face::Sans, size, x, y, align, lo, 1.0, &up, 1.2);
}

fn draw_static(c: &mut Canvas, w: &Widget, pal: &Palette, params: &[ParamInfo]) {
    match w {
        Widget::File { rect, label, .. } => {
            engraved(c, rect.x + 2.0, rect.y - 14.0, Align::Left, pal, label, 8.0);
        }
        Widget::Display { .. } => {}
        Widget::Group { rect, label } => {
            c.rrect(*rect, 6.0, pal.panel, 0.55);
            c.rrect_stroke(
                *rect,
                6.0,
                Rgb::BLACK,
                if pal.light { 0.12 } else { 0.35 },
                1.0,
            );
            c.rrect_stroke(
                rect.shrink(1.0),
                5.0,
                Rgb::WHITE,
                if pal.light { 0.5 } else { 0.05 },
                1.0,
            );
            if !label.is_empty() {
                engraved(c, rect.x + 10.0, rect.y + 6.0, Align::Left, pal, label, 8.0);
            }
        }
        Widget::Knob {
            param,
            x,
            y,
            size,
            label,
        } => {
            let p = &params[*param];
            let r = size * 0.5;
            engraved(c, *x, y - r - 17.0, Align::Center, pal, label, 8.5);
            // Scale dots around the travel.
            for k in 0..=10 {
                let a = (-135.0 + 27.0 * k as f32).to_radians();
                let rr = r + 4.5;
                let big = k % 5 == 0;
                c.circle(
                    x + rr * a.sin(),
                    y - rr * a.cos(),
                    if big { 1.3 } else { 0.8 },
                    pal.label,
                    0.8,
                );
            }
            let _ = p;
            // Skirt and shadow.
            c.circle(*x + 1.0, *y + 2.0, r - 1.0, Rgb::BLACK, 0.35);
            c.disc(*x, *y, r - 2.0, pal.knob_hi, pal.knob.mix(Rgb::BLACK, 0.4));
        }
        Widget::Switch { rect, label, .. } => {
            engraved(c, rect.cx(), rect.y - 15.0, Align::Center, pal, label, 8.0);
        }
        Widget::Toggle { .. } => {}
        Widget::Vu { rect, label, .. } => vu_face(c, *rect, label, pal),
        Widget::Reduction { rect } => {
            engraved(c, rect.x - 6.0, rect.y - 2.0, Align::Right, pal, "GR", 7.5);
            reduction_dynamic(c, *rect, 0, pal);
            for (k, l) in ["1", "3", "6", "10"].iter().enumerate() {
                let idx = [1, 3, 5, 7][k];
                let lw = rect.w / 8.0;
                c.text(
                    Face::Sans,
                    7.0,
                    rect.x + lw * (idx as f32 + 0.5),
                    rect.bottom() + 2.0,
                    Align::Center,
                    pal.label,
                    0.9,
                    l,
                );
            }
        }
        Widget::Reels { rect, .. } => reels_static(c, *rect, pal),
    }
}

/// Whether widget `i` shows on page `page`.
fn on_page(spec: &EditorSpec, i: usize, page: usize) -> bool {
    match spec.widget_page.get(i) {
        None => true,
        Some(&p) => p == ALL_PAGES || (p != MODAL_PAGE && p as usize == page),
    }
}

/// Whether widget `i` is drawn and hit: with a modal display open only
/// that display, else the widgets of the page.
fn shown(spec: &EditorSpec, w: &Widget, i: usize, page: usize, modal: Option<u32>) -> bool {
    match modal {
        Some(m) => matches!(w, Widget::Display { id, .. } if *id == m),
        None => on_page(spec, i, page),
    }
}

/// A NIRUX push button (plugins that draw their own buttons use it too).
pub fn button(c: &mut Canvas, r: R, pal: &Palette, hover: bool, lit: bool) {
    c.rrect(
        r.grow(0.5),
        4.0,
        Rgb::BLACK,
        if pal.light { 0.25 } else { 0.55 },
    );
    let top = if lit {
        pal.chassis_hi.mix(pal.accent, 0.12)
    } else {
        pal.chassis_hi
            .mix(Rgb::WHITE, if hover { 0.08 } else { 0.0 })
    };
    let bottom = if lit {
        pal.chassis.mix(pal.accent, 0.10)
    } else {
        pal.chassis_lo
            .mix(Rgb::WHITE, if hover { 0.05 } else { 0.0 })
    };
    c.gradient(r, 3.5, top, bottom);
    c.rect(
        R::new(r.x + 3.0, r.y + 1.0, r.w - 6.0, 1.0),
        Rgb::WHITE,
        if pal.light { 0.5 } else { 0.12 },
    );
}

/// A round lamp, lit or off.
pub fn lamp(c: &mut Canvas, x: f32, y: f32, r: f32, pal: &Palette, on: bool) {
    if on {
        c.circle(x, y, r * 2.2, pal.led, 0.16);
        c.circle(x, y, r, pal.led, 1.0);
        c.circle(x - r * 0.3, y - r * 0.3, r * 0.4, Rgb::WHITE, 0.6);
    } else {
        c.circle(x, y, r, pal.led_off, 1.0);
    }
}

fn gear(c: &mut Canvas, x: f32, y: f32, r: f32, col: Rgb) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        c.line(
            x + r * 0.55 * a.sin(),
            y - r * 0.55 * a.cos(),
            x + r * a.sin(),
            y - r * a.cos(),
            col,
            1.0,
            2.2,
        );
    }
    c.ring(x, y, r * 0.55, col, 1.0, 2.0);
}

fn knob_dynamic(
    c: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    p: &ParamInfo,
    v: f32,
    pal: &Palette,
    hot: bool,
) {
    // A bipolar parameter (min < 0 < max) lights from the centre.
    let bipolar = p.min < 0.0 && p.max > 0.0;
    knob_face(
        c,
        x,
        y,
        size,
        p.to_normalized(v),
        bipolar,
        &p.format(v),
        pal,
        hot,
    );
}

/// A whole knob as the editor draws it (label, scale, skirt, cap, value),
/// for plugins that draw their own controls: `n` is the position 0..1,
/// `text` the value read-out.
#[allow(clippy::too_many_arguments)]
pub fn knob(
    c: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    label: &str,
    n: f32,
    bipolar: bool,
    text: &str,
    pal: &Palette,
    hot: bool,
) {
    let r = size * 0.5;
    engraved(c, x, y - r - 17.0, Align::Center, pal, label, 8.5);
    for k in 0..=10 {
        let a = (-135.0 + 27.0 * k as f32).to_radians();
        let rr = r + 4.5;
        let big = k % 5 == 0;
        c.circle(
            x + rr * a.sin(),
            y - rr * a.cos(),
            if big { 1.3 } else { 0.8 },
            pal.label,
            0.8,
        );
    }
    c.circle(x + 1.0, y + 2.0, r - 1.0, Rgb::BLACK, 0.35);
    c.disc(x, y, r - 2.0, pal.knob_hi, pal.knob.mix(Rgb::BLACK, 0.4));
    knob_face(c, x, y, size, n, bipolar, text, pal, hot);
}

/// Engraved text on the faceplate (group titles, labels).
pub fn label(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, text: &str, size: f32) {
    engraved(c, x, y, align, pal, text, size);
}

#[allow(clippy::too_many_arguments)]
fn knob_face(
    c: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    n: f32,
    bipolar: bool,
    text: &str,
    pal: &Palette,
    hot: bool,
) {
    let r = size * 0.5;
    let n = n.clamp(0.0, 1.0);
    let a0 = (-135.0f32).to_radians();
    let a1 = (135.0f32).to_radians();
    let av = a0 + (a1 - a0) * n;
    let from = if bipolar { 0.0 } else { a0 };
    // The value ring sits on the knob's skirt.
    let ring_r = r - 3.5;
    c.arc(x, y, ring_r, a0, a1, Rgb::BLACK, 0.45, 3.0);
    let (lo, hi) = if av < from { (av, from) } else { (from, av) };
    c.arc(
        x,
        y,
        ring_r,
        lo,
        hi,
        pal.accent,
        if hot { 1.0 } else { 0.9 },
        3.0,
    );
    // The cap.
    let cap = r * 0.70;
    c.disc(
        x,
        y,
        cap,
        pal.knob_hi.mix(Rgb::WHITE, if hot { 0.12 } else { 0.0 }),
        pal.knob,
    );
    c.ring(x, y, cap, Rgb::BLACK, 0.5, 1.0);
    // Pointer.
    let (s, co) = (av.sin(), av.cos());
    c.line(
        x + s * cap * 0.25,
        y - co * cap * 0.25,
        x + s * cap * 0.92,
        y - co * cap * 0.92,
        pal.text,
        1.0,
        2.2,
    );
    // Value read-out, smaller when a long one (a genre name) would be cut
    // off at the edges of the knob's area.
    let room = size + 14.0;
    let wide = c.text_width(Face::Mono, 8.5, text, 1.0);
    let pt = if wide > room {
        (8.5 * room / wide).max(6.0)
    } else {
        8.5
    };
    c.text(
        Face::Mono,
        pt,
        x,
        y + r + 6.0,
        Align::Center,
        if hot { pal.accent } else { pal.label },
        1.0,
        text,
    );
}

fn vu_face(c: &mut Canvas, rect: R, label: &str, pal: &Palette) {
    c.rrect(rect, 4.0, Rgb(20, 20, 22), 1.0);
    let face = rect.shrink(3.0);
    c.gradient(face, 2.5, pal.vu_top, pal.vu_bottom);
    let (pivot, arc_r) = vu_geometry(face);
    let at = |v: f32, rr: f32| {
        let a = (-48.0 + 96.0 * v.clamp(0.0, 1.0)).to_radians();
        (pivot.0 + rr * a.sin(), pivot.1 - rr * a.cos())
    };
    let db = |d: f32| 0.8 + d / 36.0;
    let a_lo = (-48.0 + 96.0 * db(-20.0)).to_radians();
    let a_0 = (-48.0 + 96.0 * db(0.0)).to_radians();
    let a_hi = (-48.0 + 96.0 * db(3.0)).to_radians();
    c.arc(pivot.0, pivot.1, arc_r, a_lo, a_0, pal.ink, 1.0, 1.0);
    c.arc(pivot.0, pivot.1, arc_r, a_0, a_hi, pal.needle_red, 1.0, 2.4);
    for (d, t) in [
        (-20.0, Some("20")),
        (-10.0, Some("10")),
        (-7.0, Some("7")),
        (-5.0, Some("5")),
        (-3.0, Some("3")),
        (-2.0, None),
        (-1.0, None),
        (0.0, Some("0")),
        (1.0, None),
        (2.0, None),
        (3.0, Some("+3")),
    ] {
        let v = db(d);
        let col = if d > 0.0 { pal.needle_red } else { pal.ink };
        let long = t.is_some();
        let (x0, y0) = at(v, arc_r);
        let (x1, y1) = at(v, arc_r + if long { 5.0 } else { 3.0 });
        c.line(x0, y0, x1, y1, col, 1.0, 1.0);
        if let Some(t) = t {
            let (tx, ty) = at(v, arc_r + 11.0);
            c.text(Face::Sans, 7.5, tx, ty - 5.0, Align::Center, col, 1.0, t);
        }
    }
    c.text_spaced(
        Face::Sans,
        13.0,
        pivot.0,
        pivot.1 - arc_r * 0.55,
        Align::Center,
        pal.ink,
        0.85,
        "VU",
        1.0,
    );
    c.text_spaced(
        Face::Sans,
        7.5,
        face.x + 8.0,
        face.bottom() - 13.0,
        Align::Left,
        pal.ink,
        0.7,
        &label.to_uppercase(),
        1.2,
    );
    c.text_spaced(
        Face::Sans,
        6.5,
        face.right() - 8.0,
        face.bottom() - 12.0,
        Align::Right,
        pal.ink,
        0.55,
        "PEAK",
        1.0,
    );
}

fn vu_geometry(face: R) -> ((f32, f32), f32) {
    let arc_r = (face.w * 0.5 - 16.0).min(face.h - 24.0).max(10.0);
    let pivot = (face.cx(), face.y + 18.0 + arc_r);
    (pivot, arc_r)
}

fn vu_needle(c: &mut Canvas, rect: R, pos: f32, peak: bool, pal: &Palette) {
    let face = rect.shrink(3.0);
    let (pivot, arc_r) = vu_geometry(face);
    let a = (-48.0 + 96.0 * pos.clamp(-0.05, 1.08)).to_radians();
    let len = arc_r + 4.0;
    let tip = (pivot.0 + len * a.sin(), pivot.1 - len * a.cos());
    c.line(
        pivot.0 + 1.2,
        pivot.1 + 1.0,
        tip.0 + 1.2,
        tip.1 + 1.0,
        Rgb::BLACK,
        0.2,
        1.3,
    );
    c.line(pivot.0, pivot.1, tip.0, tip.1, Rgb(25, 22, 20), 1.0, 1.3);
    c.circle(pivot.0, pivot.1, 4.0, Rgb(34, 32, 30), 1.0);
    c.circle(pivot.0 - 1.0, pivot.1 - 1.0, 1.4, Rgb::WHITE, 0.25);
    // Peak lamp.
    let (lx, ly) = (face.right() - 10.0, face.bottom() - 18.0);
    if peak {
        c.circle(lx, ly, 6.0, pal.needle_red, 0.25);
        c.circle(lx, ly, 3.0, Rgb(255, 70, 50), 1.0);
    } else {
        c.circle(lx, ly, 3.0, Rgb(120, 50, 40), 0.55);
    }
    // Glass reflection.
    c.rrect(
        R::new(face.x, face.y, face.w, face.h * 0.22),
        2.0,
        Rgb::WHITE,
        0.10,
    );
}

fn reduction_dynamic(c: &mut Canvas, rect: R, lit: u32, pal: &Palette) {
    let n = 8;
    let lw = rect.w / n as f32;
    for k in 0..n {
        let r = R::new(rect.x + k as f32 * lw + 1.0, rect.y, lw - 2.0, rect.h);
        let on = (k as u32) < lit;
        let col = if k >= 6 { pal.warn } else { pal.led };
        c.rrect(r, 1.5, Rgb::BLACK, 0.5);
        if on {
            c.rrect(r.shrink(1.0), 1.0, col, 1.0);
        } else {
            c.rrect(r.shrink(1.0), 1.0, pal.led_off, 1.0);
        }
    }
}

fn reel_centres(rect: R) -> ((f32, f32), (f32, f32), f32) {
    let r = (rect.h * 0.40).min(rect.w * 0.2);
    let y = rect.y + rect.h * 0.47;
    ((rect.x + rect.w * 0.25, y), (rect.x + rect.w * 0.75, y), r)
}

fn reels_static(c: &mut Canvas, rect: R, pal: &Palette) {
    // Smoked glass window.
    c.rrect(rect.grow(1.0), 7.0, Rgb::BLACK, 0.5);
    c.gradient(
        rect,
        6.0,
        Rgb(22, 22, 25).mix(pal.chassis, 0.2),
        Rgb(10, 10, 12),
    );
    // The heads and tape path.
    let ((lx, ly), (rx, ry), r) = reel_centres(rect);
    let head_y = rect.bottom() - 14.0;
    c.rrect(
        R::new(rect.cx() - 20.0, head_y - 6.0, 40.0, 12.0),
        3.0,
        Rgb(70, 72, 76),
        1.0,
    );
    c.rrect(
        R::new(rect.cx() - 6.0, head_y - 8.0, 12.0, 6.0),
        1.5,
        Rgb(150, 152, 156),
        1.0,
    );
    c.circle(rect.cx() - 34.0, head_y, 4.0, Rgb(120, 122, 126), 1.0);
    c.circle(rect.cx() + 34.0, head_y, 4.0, Rgb(120, 122, 126), 1.0);
    let tape = Rgb(52, 36, 26);
    let pack_l = r * 0.92;
    let pack_r = r * 0.62;
    c.line(
        lx - pack_l * 0.2,
        ly + pack_l * 0.98,
        rect.cx() - 34.0,
        head_y + 4.0,
        tape,
        1.0,
        1.6,
    );
    c.line(
        rect.cx() - 34.0,
        head_y + 4.0,
        rect.cx() + 34.0,
        head_y + 4.0,
        tape,
        1.0,
        1.6,
    );
    c.line(
        rect.cx() + 34.0,
        head_y + 4.0,
        rx + pack_r * 0.2,
        ry + pack_r * 0.98,
        tape,
        1.0,
        1.6,
    );
    // Tape packs (the reels turn over them).
    c.circle(lx, ly, pack_l, tape, 1.0);
    c.circle(rx, ry, pack_r, tape, 1.0);
    c.ring(lx, ly, pack_l * 0.85, Rgb(70, 50, 38), 0.6, 0.8);
    c.ring(rx, ry, pack_r * 0.8, Rgb(70, 50, 38), 0.6, 0.8);
    // A label strip: the NIRUX accent tape.
    c.text_spaced(
        Face::Sans,
        7.0,
        rect.cx(),
        rect.y + 6.0,
        Align::Center,
        Rgb(150, 152, 156),
        0.8,
        "NIRUX  .  MASTER TAPE  .  1/4 INCH",
        1.4,
    );
}

/// Frames per third of a turn (the reel looks the same every 120 degrees).
const REEL_FRAMES: usize = 20;

/// One reel's flange and hub, centred at (cx, cy).
fn draw_reel(c: &mut Canvas, cx: f32, cy: f32, r: f32, a: f32, pal: &Palette) {
    c.ring(cx, cy, r, Rgb(180, 184, 190), 0.55, 1.4);
    for k in 0..3 {
        let t = a + k as f32 * std::f32::consts::TAU / 3.0;
        let at = |rr: f32, tt: f32| (cx + rr * tt.sin(), cy - rr * tt.cos());
        let pts = [
            at(r * 0.28, t),
            at(r * 0.92, t),
            at(r * 0.92, t + 0.35),
            at(r * 0.32, t + 0.3),
        ];
        c.polygon(&pts, Rgb(205, 208, 214), 0.16);
        // Accent markers on the flange so the turn reads at a glance.
        let (mx, my) = at(r * 0.8, t - 0.25);
        c.circle(mx, my, 1.8, pal.accent, 0.85);
    }
    c.circle(cx, cy, r * 0.24, Rgb(200, 202, 206), 1.0);
    c.circle(cx, cy, r * 0.13, Rgb(20, 20, 22), 1.0);
    for k in 0..3 {
        let t = a + k as f32 * std::f32::consts::TAU / 3.0;
        c.line(
            cx + r * 0.08 * t.sin(),
            cy - r * 0.08 * t.cos(),
            cx + r * 0.16 * t.sin(),
            cy - r * 0.16 * t.cos(),
            Rgb(200, 202, 206),
            1.0,
            2.0,
        );
    }
}

/// Pre-drawn reels for every frame of a third of a turn, so a turning
/// reel costs a copy instead of antialiased shapes.
fn reel_sprites(r: f32, scale: f32, pal: &Palette, fonts: &mut Fonts) -> Vec<Pixmap> {
    let half = r + 3.0;
    let side = ((half * 2.0) * scale).ceil() as u32;
    (0..REEL_FRAMES)
        .filter_map(|k| {
            let mut pm = Pixmap::new(side.max(1), side.max(1))?;
            let a = k as f32 * std::f32::consts::TAU / 3.0 / REEL_FRAMES as f32;
            let mut c = Canvas::new(&mut pm, scale, fonts);
            c.origin = (-half, -half);
            draw_reel(&mut c, 0.0, 0.0, r, a, pal);
            Some(pm)
        })
        .collect()
}

fn reels_dynamic(c: &mut Canvas, rect: R, angle: f32, sprites: &[Pixmap]) {
    let ((lx, ly), (rx, ry), r) = reel_centres(rect);
    let half = r + 3.0;
    let third = std::f32::consts::TAU / 3.0;
    for (cx, cy, a) in [(lx, ly, angle), (rx, ry, angle * 1.35)] {
        let k = ((a.rem_euclid(third) / third) * REEL_FRAMES as f32) as usize % REEL_FRAMES;
        let Some(sprite) = sprites.get(k) else {
            continue;
        };
        let s = c.scale;
        let x = ((cx - half - c.origin.0) * s).round() as i32;
        let y = ((cy - half - c.origin.1) * s).round() as i32;
        c.pm.draw_pixmap(
            x,
            y,
            sprite.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A help line too long for the LCD's retro font (it used to run over
    /// the arrows and the star): wrapped into at most two lines that fit
    /// between them, and cut short with ".." only when it cannot.
    #[test]
    fn long_lcd_text_wraps_inside_the_lcd() {
        let mut pm = tiny_skia::Pixmap::new(8, 8).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        for w in [640.0f32, 980.0, 1600.0] {
            let lcd = lcd_rect(w);
            let max_w = lcd.w - 56.0 - 2.0 * STAR;
            let short = "F1: CHANNELS 1 2 3 4 5 6 (CLICK TO PLAY, LOWER IS LOUDER)";
            let long = "CHANNEL 1 FILTER: OPENS AND CLOSES THE CHANNEL'S LOW-PASS, MOVED BY EVOLVE, THE MOD WHEEL AND AFTERTOUCH; THE LOW CUT SITS BELOW IT AND KEEPS THE BOTTOM CLEAN";
            assert!(short.len() as f32 * 8.0 > max_w);
            for t in [short, long] {
                let (size, lines) = lcd_wrap(&mut c, t, max_w);
                assert!((1..=2).contains(&lines.len()), "{lines:?}");
                assert!(size >= 7.0);
                for l in &lines {
                    let tw = c.text_width(Face::Mono, size, l, 1.1);
                    assert!(tw <= max_w + 0.5, "{w}: {l:?} is {tw} wide, room {max_w}");
                }
                if t == short {
                    assert_eq!(lines.join(" "), t, "nothing cut");
                } else {
                    assert!(lines[1].ends_with(".."));
                }
            }
        }
    }

    #[test]
    fn vu_scale() {
        assert!((vu_position(crate::dsp::db_to_gain(-18.0)) - 0.8).abs() < 1e-4);
        assert_eq!(vu_position(0.0), 0.0);
        assert_eq!(reduction_lamps(0.0), 0);
        assert_eq!(reduction_lamps(3.5), 4);
        assert_eq!(reduction_lamps(20.0), 8);
    }

    use crate::param::Unit;
    static P: [ParamInfo; 1] = [ParamInfo::float(
        "drive",
        "Drive",
        "Drive",
        0.0,
        100.0,
        0.0,
        Unit::None,
    )];
    static INFO: PluginInfo = PluginInfo {
        name: "TEST",
        slug: "niruaudio-browser-test-no-such-plugin",
        vendor: "",
        url: "",
        version: "0",
        description: "",
        clap_id: "",
        clap_features: &[],
        vst3_cid: [0; 16],
        vst3_category: "",
        lv2_uri: "",
        lv2_class: "",
    };

    /// An editor over `n` presets in five categories, with favorites and
    /// recent kept in memory (nothing is written).
    fn editor(n: usize) -> Editor {
        let cats = ["Bass", "Pads", "Doom", "Keys", "Bells"];
        let texts: Vec<&'static str> = (0..n)
            .map(|i| {
                let t = format!(
                    "# Preset {i}.\nname = \"P{i}\"\ncategory = \"{}\"\n[params]\ndrive = {i}\n",
                    cats[i % 5]
                );
                &*Box::leak(t.into_boxed_str())
            })
            .collect();
        let texts: &'static [&'static str] = Box::leak(texts.into_boxed_slice());
        let spec = EditorSpec {
            width: 820.0,
            height: 480.0,
            ..Default::default()
        };
        let mut e = Editor::new(spec, &INFO, &P, texts, Arc::new(Shared::new(&P)), 1.0);
        e.favorites = NameList::default();
        e.recent = NameList::default();
        e
    }

    fn labels(e: &Editor) -> Vec<String> {
        e.menu
            .as_ref()
            .map(|m| m.items.iter().map(|i| i.label.clone()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn search_loads_and_steps_through_the_hits() {
        let mut e = editor(60);
        assert!(e.large);
        // "/" opens the search; typing filters the menu live.
        assert!(e.key(Some('/'), false, false, false));
        for c in "doom p1".chars() {
            e.key(Some(c), false, false, false);
        }
        // Doom is every fifth preset (2, 7, 12, 17, ...).
        assert_eq!(labels(&e), vec!["2 FOUND", "P12\tDoom", "P17\tDoom"]);
        // Down moves the selection, Enter loads it.
        e.nav(Nav::Down);
        e.key(None, true, false, false);
        assert!(e.menu.is_none() && e.entry.is_none());
        assert_eq!(e.shared.preset_name(), "P17");
        assert_eq!(e.recent.names, vec!["P17"]);
        // The arrows now step through the hits, wrapping around.
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P12");
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P17");
        assert_eq!(e.lcd_subline().1, "FOUND DOOM P1  2/2");
        // Shift steps through everything.
        e.step_preset(1, true);
        assert_eq!(e.shared.preset_name(), "P18");
        // Out of the hits, the arrows follow the category.
        assert_eq!(e.lcd_subline().1, "KEYS  4/12");
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P23");
        // Escape cancels a search and leaves the preset alone.
        e.key(Some('/'), false, false, false);
        e.key(Some('x'), false, false, false);
        e.key(None, false, true, false);
        assert!(e.menu.is_none() && e.entry.is_none());
        assert_eq!(e.shared.preset_name(), "P23");
        // Arrow keys without a menu step too.
        e.nav(Nav::Right);
        assert_eq!(e.shared.preset_name(), "P28");
    }

    #[test]
    fn large_bank_menu_categories_tags_and_favorites() {
        let mut e = editor(60);
        e.open_preset_menu();
        let l = labels(&e);
        assert_eq!(l[0], "60 PRESETS");
        assert_eq!(l[1], "Search\ttype /");
        assert!(l.contains(&"Tags\t5  >".to_string()));
        assert!(l.contains(&"Bass\t12  >".to_string()));
        assert!(!l.iter().any(|x| x == "FAVORITES"));
        // Typing in the open preset menu starts a search.
        e.key(Some('k'), false, false, false);
        assert!(matches!(&e.entry, Some(Entry::Search { text }) if text == "k"));
        e.key(None, false, true, false);
        // A category, then the arrows stay in it.
        e.open_view(View::Category("Pads".into()));
        let l = labels(&e);
        assert_eq!(l[0], "<  All categories");
        assert_eq!(l[1], "PADS");
        let pick = e
            .menu
            .as_ref()
            .unwrap()
            .items
            .iter()
            .rposition(|i| matches!(i.act, Act::Preset(..)))
            .unwrap();
        e.menu_pick(pick, 1);
        assert_eq!(e.shared.preset_name(), "P56");
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P1");
        // The star adds a favorite; the menu shows it at the top and
        // picking it there makes the arrows step through the favorites.
        e.toggle_favorite();
        e.step_preset(1, false);
        e.toggle_favorite();
        assert_eq!(e.favorites.names, vec!["P1", "P6"]);
        e.open_preset_menu();
        let l = labels(&e);
        assert_eq!(l[2], "Remove from favorites\tP6");
        assert_eq!(l[3], "FAVORITES");
        assert_eq!(l[4], "P1\tPads");
        e.menu_pick(4, 1);
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P6");
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P1");
        assert_eq!(e.lcd_subline().1, "FAVORITES  1/2");
        // Tags: derived from the categories here.
        e.open_view(View::Tags);
        let l = labels(&e);
        assert_eq!(l[1], "SOUND");
        assert!(l.contains(&"Bass\t12  >".to_string()));
        e.open_view(View::Tag("bell".into()));
        assert_eq!(labels(&e)[1], "BELL  (12)");
        // Right goes into a submenu, Left back out.
        e.open_preset_menu();
        let tags = labels(&e)
            .iter()
            .position(|x| x.starts_with("Tags"))
            .unwrap();
        e.menu.as_mut().unwrap().hover = Some(tags);
        e.nav(Nav::Right);
        assert_eq!(labels(&e)[1], "SOUND");
        e.nav(Nav::Left);
        assert_eq!(labels(&e)[0], "60 PRESETS");
    }

    #[test]
    fn small_bank_menu_stays_plain() {
        let mut e = editor(8);
        assert!(!e.large);
        e.open_preset_menu();
        let l = labels(&e);
        assert_eq!(l[0], "BASS");
        assert_eq!(l[1], "P0");
        assert!(!l
            .iter()
            .any(|x| x.starts_with("Search") || x.starts_with("Tags") || x.starts_with("Recent")));
        // The arrows step through every preset, as before.
        e.menu_pick(1, 1);
        assert_eq!(e.shared.preset_name(), "P0");
        e.step_preset(1, false);
        assert_eq!(e.shared.preset_name(), "P1");
        e.step_preset(-1, false);
        e.step_preset(-1, false);
        assert_eq!(e.shared.preset_name(), "P7");
        assert_eq!(e.lcd_subline().1, "DOOM");
        // Add to favorites sits at the bottom, the favorites at the top.
        e.open_preset_menu();
        let l = labels(&e);
        assert_eq!(l[l.len() - 2], "Add to favorites\tP7");
        e.menu_pick(l.len() - 2, 1);
        e.open_preset_menu();
        let l = labels(&e);
        assert_eq!(&l[..2], ["FAVORITES", "P7\tDoom"]);
        assert_eq!(l[l.len() - 2], "Remove from favorites\tP7");
    }
    fn three_samples(_: &Shared) -> String {
        "3 samples".into()
    }

    #[test]
    fn presets_carry_their_text_slots() {
        static TEXTS: [&str; 2] = [
            "name = \"With\"\ncategory = \"Kits\"\n[strings]\nsample_kick = \"/k/Kick.wav\"\n[params]\ndrive = 1\n",
            "name = \"Without\"\ncategory = \"Kits\"\n[params]\ndrive = 2\n",
        ];
        let spec = EditorSpec {
            width: 820.0,
            height: 480.0,
            preset_strings: vec![(0, "sample_kick")],
            note: Some(three_samples),
            ..Default::default()
        };
        let shared = Arc::new(Shared::with_extras(&P, 2, 0));
        let mut e = Editor::new(spec, &INFO, &P, &TEXTS, shared.clone(), 1.0);
        e.favorites = NameList::default();
        e.recent = NameList::default();
        shared.set_string(1, "project only");
        e.pick_preset(0, Src::All);
        assert_eq!(shared.string(0), "/k/Kick.wav");
        assert_eq!(shared.get(0), 1.0);
        // A preset without the slot clears it; other slots stay.
        e.pick_preset(1, Src::All);
        assert_eq!(shared.string(0), "");
        assert_eq!(shared.string(1), "project only");
        // The LCD's note follows the category.
        assert_eq!(e.lcd_subline().0, "KITS . 3 SAMPLES");
    }

    fn file_editor(shared: Arc<Shared>) -> Editor {
        let spec = EditorSpec {
            width: 980.0,
            height: 594.0,
            widgets: vec![Widget::File {
                slot: 0,
                rect: R::new(10.0, 70.0, 200.0, 28.0),
                label: "Sample",
                exts: &["wav"],
                library: "niruaudio-browser-test-no-such-library",
                link: None,
            }],
            ..Default::default()
        };
        let mut e = Editor::new(spec, &INFO, &P, &[], shared, 1.0);
        e.preview_theme("niru-noir", 1.0);
        e.settings.auto_preview = true;
        e.favorites = NameList::default();
        e.recent = NameList::default();
        e
    }

    fn sound_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("niruaudio-ed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Kit A")).unwrap();
        for f in ["Kick 1.wav", "Kick 2.wav", "Snare.wav"] {
            let w = crate::wav::write(44100, 16, false, &[vec![0.0; 4410]]);
            std::fs::write(d.join(f), &w).unwrap();
            std::fs::write(d.join("Kit A").join(f), &w).unwrap();
        }
        d
    }

    #[test]
    fn a_plugin_can_ask_for_a_folder() {
        let dir = sound_dir("folder");
        let shared = Arc::new(Shared::with_extras(&P, 3, 0));
        let mut e = file_editor(shared.clone());
        e.files = Some(Files::memory(Vec::new()));
        shared.request_folder(2, &dir);
        e.tick();
        assert!(e.browsing());
        let (b, f) = e.file_browser().unwrap();
        b.settle(f);
        assert_eq!(
            b.names(),
            ["Kit A", "Kick 1.wav", "Kick 2.wav", "Snare.wav"]
        );
        // Into the subfolder, then USE THIS FOLDER.
        e.nav(Nav::Down);
        e.key(None, true, false, false);
        let (b, f) = e.file_browser().unwrap();
        b.settle(f);
        let r = b.button_rect(BHit::UseFolder).unwrap();
        assert!(b.button_rect(BHit::Load).is_none());
        e.mouse_down(1, r.cx(), r.cy(), false);
        assert!(!e.browsing());
        assert_eq!(shared.string(2), dir.join("Kit A").to_string_lossy());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_file_browser_previews_loads_in_place_and_remembers() {
        let dir = sound_dir("load");
        let shared = Arc::new(Shared::with_extras(&P, 1, 0));
        let mut e = file_editor(shared.clone());
        let places = vec![crate::filebrowse::Place {
            name: "Sounds".into(),
            path: dir.clone(),
        }];
        e.preview_browser(&dir, places, None, &[]);
        assert!(e.browsing());
        let n0 = shared
            .preview
            .requests
            .load(std::sync::atomic::Ordering::Relaxed);
        // Down: the first file plays (the folder does not).
        e.nav(Nav::Down);
        e.nav(Nav::Down);
        assert_eq!(
            shared
                .preview
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            n0 + 1
        );
        // Enter loads it where it is and closes the browser.
        e.key(None, true, false, false);
        assert!(!e.browsing());
        assert_eq!(shared.string(0), dir.join("Kick 1.wav").to_string_lossy());
        // A click on the field opens it again in the same folder, with the
        // loaded file selected.
        e.mouse_down(1, 50.0, 80.0, false);
        assert!(e.browsing());
        let (b, f) = e.file_browser().unwrap();
        b.settle(f);
        assert_eq!(b.dir(), Some(dir.clone()));
        assert_eq!(b.selected().unwrap().name, "Kick 1.wav");
        assert_eq!(
            f.store.recent.items[0],
            dir.join("Kick 1.wav").to_string_lossy()
        );
        // One click plays, a second loads.
        let r = b.row_rect(3);
        e.mouse_down(1, r.cx(), r.cy(), false);
        assert!(e.browsing());
        e.mouse_down(1, r.cx(), r.cy(), false);
        assert!(!e.browsing());
        assert_eq!(shared.string(0), dir.join("Snare.wav").to_string_lossy());
        // NO FILE clears the field.
        e.mouse_down(1, 50.0, 80.0, false);
        let r = e
            .file_browser()
            .unwrap()
            .0
            .button_rect(BHit::NoFile)
            .unwrap();
        e.mouse_down(1, r.cx(), r.cy(), false);
        assert_eq!(shared.string(0), "");
        // Escape closes; nothing under the browser takes clicks.
        e.mouse_down(1, 50.0, 80.0, false);
        e.key(None, false, true, false);
        assert!(!e.browsing());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn places_are_renamed_from_their_menu() {
        let dir = sound_dir("rename");
        let shared = Arc::new(Shared::with_extras(&P, 1, 0));
        let mut e = file_editor(shared);
        let places = vec![crate::filebrowse::Place {
            name: "Sounds".into(),
            path: dir.clone(),
        }];
        e.preview_browser(&dir, places, None, &[]);
        let b = e.file_browser().unwrap().0;
        // The side list: PLACES, Library, Sounds, ...
        let r = b.side_rect(2);
        e.mouse_down(3, r.cx(), r.cy(), false);
        assert_eq!(labels(&e)[0], "Rename");
        e.menu_pick(0, 1);
        assert!(matches!(e.entry, Some(Entry::PlaceName { .. })));
        for _ in 0..6 {
            e.key(None, false, false, true);
        }
        for c in "Drums".chars() {
            e.key(Some(c), false, false, false);
        }
        e.key(None, true, false, false);
        assert_eq!(e.files.as_ref().unwrap().places.list[0].name, "Drums");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_browser_uploads_only_what_changed() {
        let dir = sound_dir("upload");
        let shared = Arc::new(Shared::with_extras(&P, 1, 0));
        let mut e = file_editor(shared);
        e.preview_browser(&dir, Vec::new(), None, &[]);
        let area =
            |r: &[(i32, i32, i32, i32)]| r.iter().map(|x| x.2 as i64 * x.3 as i64).sum::<i64>();
        let whole = 980i64 * 594;
        assert!(area(&e.tick()) >= whole / 2, "the first frame is drawn");
        // Idle: nothing.
        for _ in 0..3 {
            let r = e.tick();
            assert!(r.is_empty(), "{r:?}");
        }
        // Hovering a row: only that row changes on screen.
        let r = e.file_browser().unwrap().0.row_rect(2);
        e.mouse_move(r.cx(), r.cy());
        let up = area(&e.tick());
        assert!(
            up > 0 && up < whole / 12,
            "hover uploads {up} of {whole} pixels"
        );
        // Closing draws the editor again.
        e.key(None, false, true, false);
        assert!(area(&e.tick()) >= whole / 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scale_choice_for_a_window() {
        let nat = (800.0, 600.0);
        let min = (600.0, 400.0);
        assert_eq!(choose_scale(nat, min, (1900, 1040), None), 1.5);
        assert_eq!(choose_scale(nat, min, (1900, 1040), Some(1.25)), 1.25);
        assert_eq!(choose_scale(nat, min, (2400, 1800), None), 3.0);
        assert_eq!(choose_scale(nat, min, (800, 600), None), 1.0);
        assert_eq!(choose_scale(nat, min, (799, 600), None), 0.9);
        // The natural size does not fit at all: the minimum decides.
        assert_eq!(choose_scale(nat, min, (640, 420), None), 1.0);
        assert_eq!(choose_scale(nat, min, (640, 420), Some(0.9)), 0.9);
        // Not even the minimum fits: shrunk to fit, in 0.05 steps, down
        // to MIN_FIT_SCALE.
        assert_eq!(choose_scale(nat, min, (430, 300), None), 0.7);
        assert_eq!(choose_scale(nat, min, (300, 200), None), 0.5);
        assert_eq!(choose_scale(nat, min, (100, 100), None), MIN_FIT_SCALE);
        // A 700 x 450 tile and a 980 x 560 editor without a layout.
        let s = choose_scale((980.0, 560.0), (980.0, 560.0), (700, 450), None);
        assert_eq!(s, 0.7);
        assert!(980.0 * s <= 700.0 && 560.0 * s <= 450.0);
        assert_eq!(logical_size((1900, 1040), 1.5, min), (1266.0, 693.0));
        assert_eq!(logical_size((640, 420), 1.0, min), (640.0, 420.0));
        assert_eq!(logical_size((300, 200), 0.5, min), (600.0, 400.0));
    }

    static LAYOUTS: std::sync::Mutex<Vec<(f32, f32)>> = std::sync::Mutex::new(Vec::new());

    fn test_layout(spec: &mut EditorSpec, w: f32, h: f32) {
        LAYOUTS.lock().unwrap().push((w, h));
        if let Some(Widget::Display { rect, .. }) = spec.widgets.get_mut(0) {
            *rect = R::new(10.0, HEADER + 10.0, w - 20.0, h - HEADER - 20.0);
        }
    }

    fn fit_editor(layout: bool) -> Editor {
        let spec = EditorSpec {
            width: 700.0,
            height: 420.0,
            min_width: 560.0,
            min_height: 360.0,
            layout: if layout { Some(test_layout) } else { None },
            widgets: vec![Widget::Display {
                rect: R::new(10.0, HEADER + 10.0, 680.0, 348.0),
                id: 0,
            }],
            ..Default::default()
        };
        let mut e = Editor::new(spec, &INFO, &P, &[], Arc::new(Shared::new(&P)), 1.0);
        e.set_toplevel();
        e
    }

    #[test]
    fn a_toplevel_editor_fills_its_window() {
        let mut e = fit_editor(true);
        let cap = e.settings.scale_set.then_some(e.settings.scale);
        for (w, h) in [(1900u32, 1040u32), (640, 420), (700, 420), (1900, 1040)] {
            e.fit(w, h);
            let s = choose_scale((700.0, 420.0), (560.0, 360.0), (w, h), cap);
            assert_eq!(e.scale(), s);
            let l = logical_size((w, h), s, (560.0, 360.0));
            assert_eq!(e.logical_size(), l);
            e.tick();
            assert_eq!((e.pixmap().width(), e.pixmap().height()), (w, h));
            match e.spec().widgets[0] {
                Widget::Display { rect, .. } => assert_eq!(rect.right(), l.0 - 10.0),
                _ => unreachable!(),
            }
            // The mouse maps into the laid out editor.
            assert_eq!(e.to_logical(0.0, 0.0).0, -(e.off.0 as f32) / s);
        }
        let calls = LAYOUTS.lock().unwrap().clone();
        assert!(calls.len() >= 3, "{calls:?}");
        // Without a layout the editor keeps its size, centred on the
        // background colour.
        let mut e = fit_editor(false);
        e.fit(1900, 1040);
        e.tick();
        let s = e.scale();
        assert_eq!(e.logical_size(), (700.0, 420.0));
        assert_eq!((e.pixmap().width(), e.pixmap().height()), (1900, 1040));
        let cw = (700.0 * s).round() as i32;
        assert_eq!(e.off.0, (1900 - cw) / 2);
        let bg = e.background();
        let px = e.pixmap().pixel(0, 0).expect("pixel");
        assert_eq!((px.red(), px.green(), px.blue()), (bg.0, bg.1, bg.2));
    }

    #[test]
    fn only_a_toplevel_offers_the_window_mode() {
        let mut e = fit_editor(false);
        e.open_settings_menu();
        let l = labels(&e);
        assert!(l.iter().any(|x| x == "Window: fill the tile"), "{l:?}");
        assert!(l.iter().any(|x| x == "Window: float at its own size"));
        let mut e = editor(3);
        e.open_settings_menu();
        assert!(!labels(&e).iter().any(|x| x.starts_with("Window:")));
    }

    static KEYS: std::sync::Mutex<Vec<KeyEvent>> = std::sync::Mutex::new(Vec::new());

    /// A display that takes 'x' and pastes, and leaves every other key.
    fn display_key(ev: &KeyEvent, _: &Shared) -> bool {
        KEYS.lock().unwrap().push(ev.clone());
        ev.paste.is_some() || ev.ch() == Some('x')
    }

    #[test]
    fn keys_go_to_the_displays_first() {
        let mut e = editor(12);
        e.spec.key = Some(display_key);
        KEYS.lock().unwrap().clear();
        assert!(e.key_event(&KeyEvent::text("x")));
        assert!(e.key_event(&KeyEvent::paste("Åsa")));
        assert_eq!(KEYS.lock().unwrap().len(), 2);
        // Keys the display leaves work as before: the arrows step
        // presets, '/' searches.
        let before = e.shared.preset_name();
        assert!(e.key_event(&KeyEvent::key(Key::Right)));
        assert_ne!(e.shared.preset_name(), before);
        assert!(e.key_event(&KeyEvent::text("/")));
        assert!(matches!(e.entry, Some(Entry::Search { .. })));
        // With the LCD open the display gets nothing; a paste and
        // Unicode text go into the LCD.
        let n = KEYS.lock().unwrap().len();
        assert!(e.key_event(&KeyEvent::text("ö")));
        assert!(e.key_event(&KeyEvent::paste("p1")));
        assert_eq!(KEYS.lock().unwrap().len(), n);
        assert!(matches!(&e.entry, Some(Entry::Search { text }) if text == "öp1"));
        assert!(e.key_event(&KeyEvent::key(Key::Escape)));
        assert!(e.entry.is_none());
        // The text focus keeps the editor busy (the caret blinks).
        e.shared.set_text_focus(true);
        assert!(e.busy());
        e.shared.set_text_focus(false);
    }

    static PICKED: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

    fn app_rows() -> Vec<AppMenuRow> {
        let r = |label: &str, header: bool, checked: bool, id: u32| AppMenuRow {
            label: label.into(),
            header,
            checked,
            id,
        };
        vec![
            r("AUDIO INPUT", true, false, 0),
            r("Default", false, false, 1),
            r("Fake Interface (2 inputs)", false, true, 2),
        ]
    }

    fn app_pick(id: u32) {
        PICKED.lock().unwrap().push(id);
    }

    /// A standalone app's rows open the gear menu, show which is chosen
    /// and come back to the app by id when picked (a title does nothing).
    #[test]
    fn app_rows_lead_the_gear_menu_and_go_back_to_the_app() {
        let spec = EditorSpec {
            width: 640.0,
            height: 400.0,
            app_menu: Some(app_rows),
            app_pick: Some(app_pick),
            ..Default::default()
        };
        let mut e = Editor::new(spec, &INFO, &P, &[], Arc::new(Shared::new(&P)), 1.0);
        e.open_settings_menu();
        let items = e.menu.as_ref().unwrap().items.clone();
        assert_eq!(items[0].label, "AUDIO INPUT");
        assert!(items[0].header);
        assert!(items[2].checked && !items[1].checked);
        assert_eq!(items[3].label, "SIZE");
        e.menu_pick(0, 1);
        assert!(PICKED.lock().unwrap().is_empty());
        e.open_settings_menu();
        e.menu_pick(2, 1);
        assert_eq!(*PICKED.lock().unwrap(), vec![2]);
        assert!(e.menu.is_none());
        // Without app rows the menu starts with SIZE as before.
        let mut plain = Editor::new(
            EditorSpec {
                width: 640.0,
                height: 400.0,
                ..Default::default()
            },
            &INFO,
            &P,
            &[],
            Arc::new(Shared::new(&P)),
            1.0,
        );
        plain.open_settings_menu();
        assert_eq!(plain.menu.as_ref().unwrap().items[0].label, "SIZE");
    }

    static PARAM_PICKED: std::sync::Mutex<Vec<(usize, u32)>> = std::sync::Mutex::new(Vec::new());

    fn param_rows(_: &Shared, param: usize) -> Vec<AppMenuRow> {
        vec![AppMenuRow {
            label: format!("MIDI LEARN {param}"),
            header: false,
            checked: false,
            id: 7,
        }]
    }

    fn param_pick(_: &Shared, param: usize, id: u32) {
        PARAM_PICKED.lock().unwrap().push((param, id));
    }

    /// A right click on a knob opens the plugin's rows for its parameter
    /// (after a row to type a value) and hands the pick back; without the
    /// hook it types a value as before.
    #[test]
    fn a_right_click_on_a_knob_opens_the_plugins_rows() {
        let knob = Widget::Knob {
            param: 0,
            x: 200.0,
            y: 200.0,
            size: 60.0,
            label: "DRIVE",
        };
        let spec = EditorSpec {
            width: 640.0,
            height: 400.0,
            widgets: vec![knob.clone()],
            param_menu: Some(param_rows),
            param_pick: Some(param_pick),
            ..Default::default()
        };
        let mut e = Editor::new(spec, &INFO, &P, &[], Arc::new(Shared::new(&P)), 1.0);
        e.mouse_down(3, 200.0, 200.0, false);
        let items = e.menu.as_ref().expect("a menu").items.clone();
        assert_eq!(items[0].label, "Type a value");
        assert_eq!(items[1].label, "MIDI LEARN 0");
        e.menu_pick(1, 1);
        assert_eq!(*PARAM_PICKED.lock().unwrap(), vec![(0, 7)]);
        e.mouse_down(3, 200.0, 200.0, false);
        e.menu_pick(0, 1);
        assert!(matches!(e.entry, Some(Entry::Value { param: 0, .. })));
        let mut plain = Editor::new(
            EditorSpec {
                width: 640.0,
                height: 400.0,
                widgets: vec![knob],
                ..Default::default()
            },
            &INFO,
            &P,
            &[],
            Arc::new(Shared::new(&P)),
            1.0,
        );
        plain.mouse_down(3, 200.0, 200.0, false);
        assert!(plain.menu.is_none());
        assert!(matches!(plain.entry, Some(Entry::Value { param: 0, .. })));
    }
}
