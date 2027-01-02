//! The contract between the UI's frame (windows, top bar, routing) and the
//! views (Record, Edit, Mix, Live). A view draws into a rectangle of a
//! `Canvas` (logical pixels; the canvas scales them for HiDPI) and turns
//! mouse and key events into `Action`s. It never talks to the engine
//! itself: the frame sends Ops and messages, and the project changes come
//! back from the engine (so a view always draws `Ctx::project`).
use crate::ipc::{Status, ToEngine};
use crate::model::Project;
use crate::ops::Op;
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::Palette;
use std::path::Path;

/// The four views, F1 to F4.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ViewId {
    #[default]
    Record,
    Edit,
    Mix,
    Live,
}

impl ViewId {
    pub const ALL: [ViewId; 4] = [ViewId::Record, ViewId::Edit, ViewId::Mix, ViewId::Live];

    pub fn name(self) -> &'static str {
        match self {
            ViewId::Record => "RECORD",
            ViewId::Edit => "EDIT",
            ViewId::Mix => "MIX",
            ViewId::Live => "LIVE",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseEv {
    /// Button 1 left, 2 middle, 3 right.
    Down {
        button: u8,
        double: bool,
    },
    /// Moved with a button held (after a Down the view took).
    Drag,
    Up {
        button: u8,
    },
    /// Moved without a button.
    Move,
    /// Wheel: `dy` > 0 is up, `dx` > 0 is right (Shift+wheel gives dx).
    Wheel {
        dx: f32,
        dy: f32,
    },
    /// 1.11.0 nav: smooth scrolling (a touchpad, ui/smooth.rs): fractions
    /// of a wheel click, the same signs as `Wheel`. A view that does not
    /// take it (returns false) gets whole `Wheel` clicks instead.
    Smooth {
        dx: f32,
        dy: f32,
    },
    /// The pointer left the view.
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouse {
    pub ev: MouseEv,
    /// Logical pixels in the window.
    pub x: f32,
    pub y: f32,
    pub mods: Mods,
}

/// What the UI remembers between views (not saved in the project).
#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    /// The selected track (it gets the MIDI input when nothing is armed).
    pub track: Option<u32>,
    /// 1.6.5 tracks: the tracks picked with Ctrl+click and Shift+click
    /// on their headers (the selected track among them); empty while only
    /// `track` is selected.
    pub tracks: Vec<u32>,
    /// Selected clips.
    pub clips: Vec<u32>,
    /// The clip the Edit view shows.
    pub edit_clip: Option<u32>,
    /// Snap to the grid.
    pub snap: bool,
    /// The grid in beats (0.25 = sixteenths in 4/4).
    pub grid: f64,
    /// 1.6.2 snap: with `snap`, Record snaps to the bar lines (SNAP BAR)
    /// instead of the grid (`ui::snap::SnapMode`).
    pub bar: bool,
    /// 1.6.2 snap: Record's grid follows the zoom (ADAPTIVE); `grid` keeps
    /// the feel and the Edit view's grid.
    pub adaptive: bool,
    /// 1.6.2 snap: drags catch clip edges, markers, the play position and
    /// the loop near the mouse.
    pub magnetic: bool,
    /// The Edit view's scale: (root 0..11, scale name), and whether it
    /// locks notes to it.
    pub scale: Option<(u8, String)>,
    pub scale_lock: bool,
    /// Ghost notes of the other tracks in the piano roll.
    pub ghosts: bool,
    /// Quantize strength 0..1.
    pub strength: f32,
    /// The view that has the keyboard.
    pub view: ViewId,
    /// The keys in use (Settings > Keys).
    pub keys: super::keymap::Keymap,
    /// The suite's wood (the plugins' cheeks setting): subtle cheeks in
    /// Record and Edit, a wooden frame round the CONSOLE. None: off.
    pub wood: Option<niruaudio::gui::cheeks::Wood>,
    /// Splits and trims of audio snap to zero crossings.
    pub zero: bool,
    /// 1.5.1 clock: the TIME row under the bars (minutes and seconds).
    pub time_row: bool,
    /// 1.5.1 clock: Record pages along with the playhead while playing.
    pub follow: bool,
    /// 1.5.1 clock: the last GO TO (a count and the beat), so Record
    /// scrolls to show it.
    pub goto: (u64, f64),
    /// 1.17 session: the SESSION line in the status line.
    pub session_line: bool,
    /// 1.19 mix: the CONSOLE shows the returns only by their plate, in
    /// track order (false: in a RETURNS section right of the master).
    pub returns_plate: bool,
    // 1.19 editx
    /// RIPPLE: OFF, TRACK or ALL (the chip next to SNAP, Alt+P).
    pub ripple: crate::editx::RippleMode,
    /// COLOUR RULES in use (Settings > TRACKS; empty: off).
    pub colour_rules: Vec<crate::editx::ColourRule>,
    /// ACTION CHAINS (Settings > KEYS), the built-in ones first.
    pub chains: Vec<super::chains::Chain>,
}

impl UiState {
    /// 1.6.5 tracks: the picked tracks (Ctrl+click, Shift+click), or the
    /// selected track alone.
    pub fn picked(&self) -> Vec<u32> {
        if self.tracks.is_empty() {
            self.track.into_iter().collect()
        } else {
            self.tracks.clone()
        }
    }

    /// 1.6.5 tracks: a Ctrl+click (`toggle`) or Shift+click (`range`)
    /// on track `id`, with `order` the tracks as shown: Ctrl adds or
    /// drops it, Shift takes every track from the selected one to it
    /// (the selected one stays the anchor; Ctrl+Shift adds the range).
    pub fn pick_click(&self, order: &[u32], id: u32, toggle: bool, range: bool) -> Action {
        let mut set = self.picked();
        if range {
            let anchor = self.track.filter(|a| order.contains(a)).unwrap_or(id);
            let (Some(a), Some(b)) = (
                order.iter().position(|x| *x == anchor),
                order.iter().position(|x| *x == id),
            ) else {
                return Action::SelectTrack(Some(id));
            };
            let (lo, hi) = (a.min(b), a.max(b));
            if !toggle {
                set.clear();
            }
            for x in &order[lo..=hi] {
                if !set.contains(x) {
                    set.push(*x);
                }
            }
            return Action::SelectTracks {
                tracks: set,
                primary: Some(anchor),
            };
        }
        let primary = if let Some(i) = set.iter().position(|x| *x == id) {
            set.remove(i);
            if self.track == Some(id) {
                set.last().copied()
            } else {
                self.track
            }
        } else {
            set.push(id);
            Some(id)
        };
        Action::SelectTracks {
            tracks: set,
            primary,
        }
    }

    /// 1.6.5 tracks: track `id` is selected (the selected track or one of
    /// the picked ones).
    pub fn is_picked(&self, id: u32) -> bool {
        self.track == Some(id) || self.tracks.contains(&id)
    }

    /// 1.6.2 snap: the Record view's snap mode.
    pub fn snap_mode(&self) -> super::snap::SnapMode {
        use super::snap::SnapMode;
        match (self.snap, self.bar) {
            (false, _) => SnapMode::Free,
            (true, false) => SnapMode::Grid,
            (true, true) => SnapMode::Bar,
        }
    }

    /// The snap settings as ui.json keeps them.
    pub fn snap_saved(&self) -> super::snap::Saved {
        super::snap::Saved {
            mode: self.snap_mode(),
            grid: self.grid,
            adaptive: self.adaptive,
            magnetic: self.magnetic,
        }
    }

    /// Take the saved snap settings.
    pub fn set_snap_saved(&mut self, s: &super::snap::Saved) {
        use super::snap::SnapMode;
        self.snap = s.mode != SnapMode::Free;
        self.bar = s.mode == SnapMode::Bar;
        if s.grid.is_finite() && (1.0 / 64.0 - 1e-9..=4.0 * 1.5 + 1e-9).contains(&s.grid) {
            self.grid = s.grid;
        }
        self.adaptive = s.adaptive;
        self.magnetic = s.magnetic;
    }
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            track: None,
            tracks: Vec::new(),
            clips: Vec::new(),
            edit_clip: None,
            snap: true,
            session_line: true,
            returns_plate: false,
            zero: true,
            grid: 0.25,
            bar: false,
            adaptive: true,
            magnetic: true,
            scale: None,
            scale_lock: false,
            ghosts: true,
            strength: 1.0,
            view: ViewId::Record,
            keys: Default::default(),
            wood: None,
            time_row: true,
            follow: true,
            goto: (0, 0.0),
            ripple: Default::default(),
            colour_rules: crate::editx::default_rules(),
            chains: super::chains::builtin(),
        }
    }
}

/// What a view wants done.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A change to the project (sent to the engine).
    Op(Op),
    /// Anything else for the engine (transport, Live, panic, editors).
    Send(ToEngine),
    /// Select a track (also tells the engine). A track outside the
    /// picked tracks drops them.
    SelectTrack(Option<u32>),
    /// 1.6.5 tracks: pick these tracks (Ctrl+click, Shift+click), with
    /// `primary` the selected one; empty `tracks`: `primary` alone.
    SelectTracks {
        tracks: Vec<u32>,
        primary: Option<u32>,
    },
    SelectClips(Vec<u32>),
    /// Show clip `id` in the Edit view (in Record's bottom half, or the
    /// Edit view when that is showing).
    EditClip(Option<u32>),
    /// A clip was just made (on `track` at `start`): edit it in draw mode
    /// once the engine has it.
    EditNewClip {
        track: u32,
        start: f64,
    },
    /// Switch the window to a view.
    Show(ViewId),
    /// Change the shared UI state.
    Ui(UiChange),
    /// A line for the status bar.
    Say(String),
    /// Rename track `id` (in its Record header).
    RenameTrack(u32),
    /// Draw again (a view's own state changed).
    Redraw,
    // 1.16 feel
    /// Open the FEEL chooser (on this track's row).
    Feel(Option<u32>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiChange {
    Snap(bool),
    /// Audio edits snap to zero crossings.
    Zero(bool),
    Grid(f64),
    Scale(Option<(u8, String)>),
    ScaleLock(bool),
    Ghosts(bool),
    Strength(f32),
    /// The Mix view's look (kept per screen setup).
    MixMode(super::mix::MixMode),
    /// 1.5.1 clock: the TIME row on or off, following the playhead.
    TimeRow(bool),
    Follow(bool),
    // 1.6.1 outs
    /// The Mix view shows cue mix k (None: the main mix).
    CueView(Option<u8>),
    // 1.6.2 snap
    /// SNAP GRID, SNAP BAR or FREE (Record; the Edit view snaps to its
    /// grid in both snap modes).
    SnapMode(super::snap::SnapMode),
    /// Record's grid follows the zoom.
    Adaptive(bool),
    /// Magnetic clip edges, markers, play position and loop.
    Magnetic(bool),
    // 1.19 editx
    /// RIPPLE OFF, TRACK or ALL.
    Ripple(crate::editx::RippleMode),
    /// VIEW `slot` (1 to 4) saved (true) or recalled: the layout beyond
    /// Record's own look (the views, Mix look, windows, panels, split).
    Layout(u8, bool),
    /// The NOTES panel on a tab: 0 PROJECT, 1 TRACK, 2 CLIP.
    Notes(u8),
}

/// What a view reads while drawing and handling events.
pub struct Ctx<'a> {
    pub project: &'a Project,
    /// The project folder (media files are under it).
    pub dir: &'a Path,
    pub tm: &'a TempoMap,
    pub status: &'a Status,
    pub pal: &'a Palette,
    pub ui: &'a UiState,
    /// A counter that grows with every engine message (to know when to
    /// draw again).
    pub version: u64,
    /// The recording in progress (the clips that grow while recording).
    pub rec: &'a super::reclive::LiveTakes,
    /// The plugin windows open (slot ids).
    pub editors: &'a [u32],
    /// The setlist (Live).
    pub setlist: &'a crate::ipc::SetlistInfo,
}

pub trait View {
    /// Draw everything that does not move by itself.
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx);
    /// Draw what moves while playing (the playhead, meters) on top of the
    /// last `draw`; returns the rectangles it drew in (the frame restores
    /// them from the last `draw` before the next overlay).
    fn overlay(&mut self, _c: &mut Canvas, _r: R, _ctx: &Ctx) -> Vec<R> {
        Vec::new()
    }
    /// The view takes text now (a rename field): keys go to it as they
    /// are, not through the changed key bindings.
    fn typing(&self) -> bool {
        false
    }
    /// The piano roll's draw mode (a new clip opens with it on).
    fn set_draw_mode(&mut self, _on: bool) {}
    /// A value that changes when the overlay must be drawn again.
    fn overlay_look(&self, _r: R, _ctx: &Ctx) -> u64 {
        0
    }
    /// A mouse event inside `r` (or a drag/up after a Down it took).
    /// True when taken (the frame redraws when Actions were pushed or
    /// `Action::Redraw` was asked for).
    fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool;
    /// A key while the view has the keyboard. True when taken; keys the
    /// view leaves go to the frame (F1..F4, Space, Ctrl+Z, ...).
    fn key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool;
    /// A short line of key hints for the status bar.
    fn hint(&self, _ctx: &Ctx) -> String {
        String::new()
    }
    /// Every key of the view, for the keys card (?).
    fn keys(&self, _ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }
    /// The view became visible (`true`: its tab was chosen or its window
    /// opened) or hidden. Live turns the engine's Live mode on and off
    /// here.
    fn shown(&mut self, _on: bool, _ctx: &Ctx, _out: &mut Vec<Action>) {}
    /// True when the view wants a full `draw` (asked on every overlay
    /// tick: the Edit view turns the page to follow the playhead).
    fn needs_draw(&self) -> bool {
        false
    }
    /// Notes played on a MIDI input while step input is on (key,
    /// velocity; 0 is a release).
    fn notes_in(&mut self, _notes: &[(u8, u8)], _ctx: &Ctx, _out: &mut Vec<Action>) {}
}

#[cfg(test)]
mod pick_tests {
    use super::*;

    fn picks(a: &Action) -> (Vec<u32>, Option<u32>) {
        match a {
            Action::SelectTracks { tracks, primary } => (tracks.clone(), *primary),
            Action::SelectTrack(t) => (Vec::new(), *t),
            _ => panic!("{a:?}"),
        }
    }

    /// 1.6.5 tracks: Ctrl+click adds and drops tracks, Shift+click takes
    /// the range from the selected track (which stays the anchor).
    #[test]
    fn ctrl_click_toggles_and_shift_click_takes_a_range() {
        let order = [1, 2, 3, 4, 5, 6];
        let mut ui = UiState {
            track: Some(2),
            ..UiState::default()
        };
        // Ctrl+click 4: 2 and 4, 4 selected.
        let (t, p) = picks(&ui.pick_click(&order, 4, true, false));
        assert_eq!((t.clone(), p), (vec![2, 4], Some(4)));
        ui.tracks = t;
        ui.track = p;
        // Ctrl+click 2 again: dropped.
        let (t, p) = picks(&ui.pick_click(&order, 2, true, false));
        assert_eq!((t, p), (vec![4], Some(4)));
        // Ctrl+click the selected one: the last other picked takes over.
        let (t, p) = picks(&ui.pick_click(&order, 4, true, false));
        assert_eq!((t, p), (vec![2], Some(2)));
        // Shift+click 5 from 2: 2..5, 2 stays the anchor.
        let ui = UiState {
            track: Some(2),
            ..UiState::default()
        };
        let (t, p) = picks(&ui.pick_click(&order, 5, false, true));
        assert_eq!((t, p), (vec![2, 3, 4, 5], Some(2)));
        // Upwards, and Ctrl+Shift adds to what is picked.
        let ui = UiState {
            track: Some(5),
            tracks: vec![5, 1],
            ..UiState::default()
        };
        let (t, p) = picks(&ui.pick_click(&order, 3, false, true));
        assert_eq!((t, p), (vec![3, 4, 5], Some(5)));
        let (t, _) = picks(&ui.pick_click(&order, 3, true, true));
        assert_eq!(t, vec![5, 1, 3, 4]);
        // picked(): the selected track alone, or the picked ones.
        let ui = UiState {
            track: Some(3),
            ..UiState::default()
        };
        assert_eq!(ui.picked(), vec![3]);
        assert!(ui.is_picked(3) && !ui.is_picked(4));
    }
}
