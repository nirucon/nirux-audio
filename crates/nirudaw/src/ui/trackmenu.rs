//! The track menu (a right click on a track header in Record, or on a
//! channel's name in Mix): what can be done with the track, then its
//! colour as one grid of swatches. Mouse and keys (Up/Down through the
//! rows, Left/Right through the swatches, Return, Escape).
use super::view::Action;
use super::widgets as w;
use crate::ipc::ToEngine;
use crate::model::{Track, TrackKind};
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};

/// A row of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Duplicate,
    DuplicateEmpty,
    Rename,
    Freeze,
    Unfreeze,
    SaveTemplate,
    Delete,
    /// Mix: the channel strip (NIRUSTRIP) copied, pasted, reset, or a
    /// channel preset (the list opens in the menu; BACK returns).
    CopyStrip,
    PasteStrip,
    ResetStrip,
    StripPresets,
    StripPreset(u8),
    Back,
    /// RENDER IN PLACE (with the effects) and without them.
    Render,
    RenderDry,
    /// EXPORT TRACK...: the menu turns into the export choices.
    ExportTrack,
    /// 1.19 export: ANALYSE LOUDNESS of the track (with its effects).
    AnalyseLoud,
    /// Edit groups (`groups`): with the next track, with the armed
    /// tracks, into group n, out, the whole group apart, and group
    /// editing off or on again for a while.
    GroupNext,
    GroupArmed,
    Join(u32),
    Leave,
    Dissolve,
    GroupEditOff,
    GroupEditOn,
    /// How recording over clips works (1.4.1), the mode it has now:
    /// a click switches TAKES and REPLACE.
    RecMode(u8),
    /// Record safe on (false: it is off now) or off (true: it is on).
    RecSafe(bool),
    /// 1.19 editx: LOCK the track (false: it is unlocked now) or unlock.
    Lock(bool),
    // 1.5.0 loop
    /// REAMP...: the reamp panel for this DI track.
    Reamp,
    // 1.5.1 di
    /// SOUNDCHECK: how to set the preamp's gain.
    Soundcheck,
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT...: record zones, layers and takes into a pack.
    OwnSample,
    // 1.6.1 mod
    Modulate,
    /// KEEP DI in Live recordings, on now (true) or off.
    KeepDi(bool),
    /// SWAP AMP...: the presets of the track's amp (the take is the DI).
    SwapAmp,
    // 1.6.1 route
    /// A new VCA fader for this track (and its edit group).
    NewVca,
    /// Follow or leave the k-th VCA fader (k from 0, its track id).
    JoinVca(u8, u32),
    LeaveVca(u8, u32),
    // 1.6.2 folders
    /// A new folder holding this track (and its edit group), an empty
    /// folder under it, and MOVE TO FOLDER (the folders open in the menu:
    /// into the k-th, or out of the one it is in).
    NewFolder,
    NewEmptyFolder,
    MoveToFolder,
    // 1.16 feel
    /// FEEL...: the FEEL chooser on this track; BAKE FEEL for its clips.
    Feel,
    BakeFeel,
    MoveInto(u8, u32),
    OutOfFolder,
    /// A folder: back to a plain bus (its tracks go up a level), and
    /// open (false: it is closed now) or close it.
    Unfolder,
    FolderOpen(bool),
    /// The same for Mix's strips (the menu opened in Mix).
    MixFolderOpen(bool),
    /// HIDE...: hide it in Record (`HIDE_RECORD`), Mix, or both (3).
    HideMenu,
    Hide(u8),
    // 1.6.2 sizes
    /// TRACK SIZE  >: the sizes open in the menu (BACK returns).
    Sizes,
    /// A size (`views::SIZES` index) for the track (and the selection
    /// when the track is in it).
    SizeTo(u8),
    // 1.6.6 tracks
    /// One more track like this one right below it (as a double-click
    /// under the last track makes one at the end).
    InsertBelow,
    /// The plugin picker for a new effect on the track.
    AddEffect,
    /// Mix, scrolled to the track's channel.
    ShowInMixer,
    /// Record arm on (false: it is off now) or off.
    Arm(bool),
    /// RENDER / EXPORT  >: RENDER IN PLACE, DRY and EXPORT TRACK... on
    /// their own page (BACK returns).
    RenderMenu,
    // 1.7.0 timing
    /// TIME OFFSET  +1.5 MS  >: its page of steps (BACK returns); the
    /// wheel on the row changes it (1 ms, Alt: 0.1 ms).
    TimeOffset,
    /// A step on that page, in 0.1 ms (-10: 1 ms earlier).
    OffsetStep(i8),
    /// Back to 0 ms.
    OffsetZero,
    // 1.7.0 kit
    /// MAKE KIT FROM N TRACKS: the picked NIRUSAMPLE tracks become one
    /// NIRUDRUMS track (`drumkit`).
    MakeKit,
    // 1.16 drumlayers
    /// KIT TO TRACKS: a NIRUDRUMS track becomes a NIRUSAMPLE track per
    /// drum piece playing its MIDI (`drumkit::totracks`), or with the
    /// notes split into their own clips.
    KitToTracks,
    KitToTracksSplit,
    // 1.16 drums2
    /// KIT OUTPUTS: an audio track per drum output (`drumkit::outputs`).
    KitOutputs,
    /// BAKE TO AUDIO with the effects / before them, UNBAKE
    /// (`drumkit::bake`; on a folder: every track in it).
    Bake,
    BakeDry,
    Unbake,
    // 1.17 drums
    /// SHOW ALL OUTPUTS: KIT OUTPUTS for the outputs still without a
    /// track (a 1.x kit gets tracks only for the drums its notes play).
    KitOutputsAll,
    // 1.19 mix
    /// SEND PICKED TO  >: its page: a new return (NIRUVERB) or the k-th
    /// return there is (its track id), every picked track sending to it.
    SendPicked,
    SendNewReturn,
    SendTo(u8, u32),
    /// BAKE ALL DRUMS: every drum track of the project baked in one go;
    /// UNBAKE ALL: every baked track back.
    BakeAllDrums,
    UnbakeAll,
    /// Deleting a baked track whose source track is muted and hidden:
    /// RESTORE the source (the default) or KEEP it HIDDEN.
    DeleteRestore,
    DeleteKeepHidden,
    // 1.8.0 strips
    /// STRIP...: the strip presets for the track; SAVE STRIP AS...: the
    /// same panel with the name to keep this channel under.
    Strips,
    SaveStrip,
    // 1.20 kits
    /// STRIP KIT...: matched strips for the picked tracks, this folder's
    /// tracks or every track (the STRIP KITS panel).
    Kits,
    // 1.12.0 bass-follow
    /// BASS FOLLOW...: a bass line from the kick or the guitar, written
    /// on this track (an instrument track; the dialog opens).
    BassFollow,
    // 1.12.1 bass
    /// BASS SOUND...: a NIRUBASS track's sounds open in the menu (BACK
    /// returns); a sound (k from 1, `bass_sounds::all()`) or DI ONLY (0)
    /// becomes the whole channel (`bass_sounds::apply_ops`).
    BassSounds,
    BassSound(u8),
    // 1.13.0 trigger
    /// TRIGGER...: samples or synth layers on this drum track's hits (and
    /// the picked tracks recorded with it; the dialog opens).
    Trigger,
    // 1.12.0 auto
    /// SHOW AUTOMATION (false: the lanes are closed now) or HIDE
    /// AUTOMATION: the track's lanes in Record.
    Automation(bool),
}

// 1.7.0 timing
/// The TIME OFFSET row's label (`v` in 0.1 ms).
pub fn offset_label(v: i16) -> String {
    format!("TIME OFFSET  {:+.1} MS  >", v as f32 / 10.0)
}

/// What a TIME OFFSET of `ms` does, for the status line.
pub fn offset_say(ms: f32) -> String {
    if ms == 0.0 {
        "no time offset".into()
    } else if ms > 0.0 {
        format!("plays {ms:.1} ms later (TIME OFFSET)")
    } else {
        format!("plays {:.1} ms earlier (TIME OFFSET)", -ms)
    }
}

/// The track header's mark for a TIME OFFSET (None at 0): "+1.5 MS".
pub fn offset_mark(t: &Track) -> Option<String> {
    let v = t.x.time_offset_ms;
    (v != 0.0).then(|| format!("{v:+.1} MS"))
}

// 1.6.2 folders
/// MOVE TO FOLDER lists this many folders.
const MAX_FOLDERS: usize = 12;

// 1.6.1 route
const JOIN_VCA: [&str; 8] = [
    "FOLLOW VCA 1",
    "FOLLOW VCA 2",
    "FOLLOW VCA 3",
    "FOLLOW VCA 4",
    "FOLLOW VCA 5",
    "FOLLOW VCA 6",
    "FOLLOW VCA 7",
    "FOLLOW VCA 8",
];
const LEAVE_VCA: [&str; 8] = [
    "LEAVE VCA 1",
    "LEAVE VCA 2",
    "LEAVE VCA 3",
    "LEAVE VCA 4",
    "LEAVE VCA 5",
    "LEAVE VCA 6",
    "LEAVE VCA 7",
    "LEAVE VCA 8",
];

// 1.5.0 loop
thread_local! {
    static REAMP: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// REAMP... was chosen for this track (taken by the frame, which opens
/// the reamp panel).
pub fn take_reamp() -> Option<u32> {
    REAMP.with(|c| c.take())
}

// 1.5.1 di
thread_local! {
    static OPEN: std::cell::RefCell<Option<super::app::PanelKind>> =
        const { std::cell::RefCell::new(None) };
}

/// A panel chosen in the menu (SOUNDCHECK, SWAP AMP...), taken by the
/// frame, which opens it.
pub fn take_open() -> Option<super::app::PanelKind> {
    OPEN.with(|c| c.borrow_mut().take())
}

/// 1.6.3: ask the frame for a panel (the clip menu's SETTINGS row).
pub fn open_panel(kind: super::app::PanelKind) {
    OPEN.with(|c| *c.borrow_mut() = Some(kind));
}

/// JOIN GROUP rows (the first groups only).
const JOIN: [&str; 8] = [
    "JOIN GROUP G1",
    "JOIN GROUP G2",
    "JOIN GROUP G3",
    "JOIN GROUP G4",
    "JOIN GROUP G5",
    "JOIN GROUP G6",
    "JOIN GROUP G7",
    "JOIN GROUP G8",
];

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Duplicate => "DUPLICATE TRACK",
            Item::DuplicateEmpty => "DUPLICATE WITHOUT CLIPS",
            Item::Rename => "RENAME",
            Item::Freeze => "FREEZE",
            Item::SendPicked => "SEND PICKED TO  >",
            Item::SendNewReturn => "NEW RETURN (NIRUVERB)",
            Item::SendTo(..) => "TO A RETURN",
            Item::Unfreeze => "UNFREEZE",
            Item::SaveTemplate => "SAVE AS TEMPLATE",
            Item::Delete => "DELETE TRACK",
            Item::CopyStrip => "COPY STRIP",
            Item::PasteStrip => "PASTE STRIP",
            Item::ResetStrip => "RESET STRIP",
            Item::StripPresets => "CHANNEL PRESET  >",
            Item::StripPreset(k) => crate::strip::PRESETS
                .get(k as usize)
                .map(|p| p.name)
                .unwrap_or("?"),
            Item::Back => "<  BACK",
            Item::Render => "RENDER IN PLACE",
            Item::RenderDry => "RENDER IN PLACE, DRY",
            Item::ExportTrack => "EXPORT TRACK...",
            Item::AnalyseLoud => "ANALYSE LOUDNESS",
            Item::GroupNext => "GROUP WITH THE NEXT TRACK",
            Item::GroupArmed => "GROUP WITH THE ARMED TRACKS",
            Item::Join(g) => JOIN.get(g as usize - 1).copied().unwrap_or("JOIN GROUP"),
            Item::Leave => "LEAVE ITS EDIT GROUP",
            Item::Dissolve => "UNGROUP THE WHOLE GROUP",
            Item::GroupEditOff => "GROUP EDITING OFF FOR NOW",
            Item::GroupEditOn => "GROUP EDITING BACK ON",
            Item::RecMode(0) => "RECORD: NEW TAKES",
            Item::RecMode(_) => "RECORD: REPLACE (TAPE)",
            Item::RecSafe(false) => "RECORD SAFE (NO ARMING)",
            Item::RecSafe(true) => "RECORD SAFE OFF (ARMING OK)",
            Item::Lock(false) => "LOCK (CLIPS STAY AS THEY ARE)",
            Item::Lock(true) => "UNLOCK",
            Item::Reamp => "REAMP...",
            Item::Soundcheck => "SOUNDCHECK (SET THE GAIN)",
            Item::OwnSample => "SAMPLE MY INSTRUMENT...",
            Item::Modulate => "MODULATE...",
            Item::KeepDi(true) => "KEEP DI IN LIVE RECORDINGS: ON",
            Item::KeepDi(false) => "KEEP DI IN LIVE RECORDINGS: OFF",
            Item::SwapAmp => "SWAP AMP (THE TAKE IS THE DI)...",
            Item::NewVca => "NEW VCA FROM SELECTED",
            Item::JoinVca(k, _) => JOIN_VCA.get(k as usize).copied().unwrap_or("FOLLOW VCA"),
            Item::LeaveVca(k, _) => LEAVE_VCA.get(k as usize).copied().unwrap_or("LEAVE VCA"),
            Item::NewFolder => "NEW FOLDER FROM SELECTED",
            Item::NewEmptyFolder => "NEW EMPTY FOLDER BELOW",
            Item::MoveToFolder => "MOVE TO FOLDER  >",
            // The folder's name is in the menu's own labels.
            Item::MoveInto(..) => "INTO FOLDER",
            Item::OutOfFolder => "OUT OF ITS FOLDER",
            Item::Unfolder => "UNFOLDER (KEEP AS A BUS)",
            Item::FolderOpen(true) => "CLOSE FOLDER",
            Item::FolderOpen(false) => "OPEN FOLDER",
            Item::MixFolderOpen(true) => "HIDE THE FOLDER'S STRIPS",
            Item::MixFolderOpen(false) => "SHOW THE FOLDER'S STRIPS",
            Item::HideMenu => "HIDE  >",
            Item::Hide(1) => "HIDE IN RECORD",
            Item::Hide(2) => "HIDE IN MIX",
            Item::Hide(_) => "HIDE IN RECORD AND MIX",
            Item::Sizes => "TRACK SIZE  >",
            Item::SizeTo(0) => "COMPACT",
            Item::SizeTo(1) => "MEDIUM",
            Item::SizeTo(2) => "LARGE",
            Item::SizeTo(_) => "XL",
            Item::InsertBelow => "INSERT TRACK BELOW",
            Item::AddEffect => "ADD EFFECT...",
            Item::ShowInMixer => "SHOW IN MIXER",
            Item::Arm(false) => "ARM FOR RECORDING",
            Item::Arm(true) => "DISARM",
            Item::RenderMenu => "RENDER / EXPORT  >",
            // The value is in the menu's own label.
            Item::TimeOffset => "TIME OFFSET  >",
            Item::OffsetStep(-10) => "1 MS EARLIER",
            Item::OffsetStep(-1) => "0.1 MS EARLIER",
            Item::OffsetStep(1) => "0.1 MS LATER",
            Item::OffsetStep(10) => "1 MS LATER",
            Item::OffsetStep(_) => "STEP",
            Item::OffsetZero => "NO OFFSET (0 MS)",
            Item::MakeKit => "MAKE KIT FROM TRACKS",
            Item::KitToTracks => "KIT TO TRACKS (ONE MIDI TRACK)",
            Item::KitToTracksSplit => "KIT TO TRACKS (SPLIT CLIPS)",
            Item::KitOutputs => "KIT OUTPUTS (A TRACK PER DRUM)",
            Item::Bake => "BAKE TO AUDIO (WITH EFFECTS)",
            Item::BakeDry => "BAKE TO AUDIO (BEFORE EFFECTS)",
            Item::Unbake => "UNBAKE (PLAY THE INSTRUMENT AGAIN)",
            Item::KitOutputsAll => "SHOW ALL OUTPUTS",
            Item::BakeAllDrums => "BAKE ALL DRUMS",
            Item::UnbakeAll => "UNBAKE ALL",
            // The source's name is in the menu's own labels.
            Item::DeleteRestore => "RESTORE THE SOURCE TRACK",
            Item::DeleteKeepHidden => "KEEP THE SOURCE HIDDEN",
            Item::Strips => "STRIP...",
            Item::SaveStrip => "SAVE STRIP AS...",
            Item::Kits => "STRIP KIT...",
            Item::BassFollow => "BASS FOLLOW...", // 1.12.0 bass-follow
            Item::BassSounds => "BASS SOUND...",  // 1.12.1 bass
            // The sound's name is in the menu's own labels.
            Item::BassSound(0) => "DI ONLY",
            Item::BassSound(_) => "BASS SOUND",
            Item::Trigger => "TRIGGER...", // 1.13.0 trigger
            Item::Feel => "FEEL...",       // 1.16 feel
            Item::BakeFeel => "BAKE FEEL INTO CLIPS",
            Item::Automation(false) => "SHOW AUTOMATION",
            Item::Automation(true) => "HIDE AUTOMATION",
        }
    }

    /// The key that does it without the menu.
    fn key(self) -> &'static str {
        match self {
            Item::Duplicate => "Ctrl+Alt+D",
            Item::GroupEditOff | Item::GroupEditOn => "Ctrl+Alt+G",
            Item::Soundcheck => "Ctrl+Alt+S",
            Item::Modulate => "Ctrl+Alt+W",
            Item::BassFollow => "Ctrl+Alt+B",
            Item::Trigger => "Ctrl+Alt+Shift+T",
            Item::NewFolder => "Ctrl+Shift+G",
            Item::Hide(3) => "Ctrl+H",
            Item::Sizes => "Ctrl+Alt+Shift+Up",
            Item::AddEffect => "Shift+F",
            Item::ShowInMixer => "F3",
            Item::Automation(_) => super::autolanes::KEY_TOGGLE,
            Item::Lock(_) => "Ctrl+L",
            _ => "",
        }
    }
}

/// What was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Item(Item),
    Color(u8),
    /// EXPORT TRACK... chosen and confirmed (`trackexport::take_ready`).
    Export,
    // 1.7.0 timing
    /// TIME OFFSET set to this many 0.1 ms (the menu stays open).
    Offset(i16),
}

/// What an event did to the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// Still open (a hover, a key moved, delete waits for its second click).
    Keep,
    /// Closed without a choice.
    Close,
    /// Closed with a choice.
    Pick(Pick),
    // 1.7.0 timing
    /// A choice made with the menu still open (a TIME OFFSET step).
    Apply(Pick),
}

/// Where the highlight is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos {
    Item(usize),
    Swatch(usize),
}

const ROW: f32 = 22.0;
const PAD: f32 = 4.0;
const SW: f32 = 20.0;
const GAP: f32 = 4.0;
const PER_ROW: usize = 8;
pub const WIDTH: f32 = PAD * 2.0 + PER_ROW as f32 * (SW + GAP) - GAP + 12.0;

pub struct TrackMenu {
    pub track: u32,
    pub at: R,
    pub items: Vec<Item>,
    pub hover: Option<Pos>,
    /// The track's colour (marked among the swatches).
    pub color: u8,
    /// DELETE TRACK was clicked once (a track with clips asks again).
    pub confirm: bool,
    has_clips: bool,
    /// EXPORT TRACK...: the export choices shown instead of the rows.
    pub export: Option<super::menu::Menu<super::trackexport::ExpAct>>,
    name: String,
    /// Where it must stay (the strip items resize it), and the rows
    /// before the channel presets opened.
    bounds: R,
    main: Vec<Item>,
    /// The first edit group row (a line above it).
    first_group: Option<Item>,
    // 1.6.2 folders
    /// Labels made for this menu (MOVE TO FOLDER's folder names).
    labels: Vec<(Item, String)>,
    /// The folders MOVE TO FOLDER lists, and whether the track is in one.
    folders: Vec<(u32, String)>,
    in_folder: bool,
    /// 1.6.5 tracks: the picked tracks the menu works on (empty: the
    /// track alone).
    pub picked: Vec<u32>,
    // 1.6.6 tracks
    /// The first row after the quick rows (a line above it).
    after_quick: Option<Item>,
    // 1.7.0 timing
    /// The track's TIME OFFSET in 0.1 ms, as this menu set it last.
    offset: i16,
    // 1.17 drums
    /// A baked track's source kept muted and hidden (its name): DELETE
    /// asks whether to restore it.
    restore: Option<String>,
    // 1.19 mix
    /// The returns SEND PICKED TO lists.
    returns: Vec<(u32, String)>,
}

fn swatches() -> usize {
    super::edit::PALETTE.len()
}

fn swatch_rows() -> usize {
    swatches().div_ceil(PER_ROW)
}

impl TrackMenu {
    /// The menu for `t` at (x, y), kept inside `bounds`.
    pub fn open(t: &Track, x: f32, y: f32, bounds: R) -> TrackMenu {
        // 1.6.5 ui: the window's room around the view, as other menus.
        let bounds = super::menu::room(bounds);
        // 1.6.1 route: a VCA fader has no sound to copy, render or record.
        if t.kind == TrackKind::Vca {
            let items = vec![Item::Rename, Item::Delete];
            let h = Self::height(items.len(), true);
            let (x, y) = super::menu::place(x, y, WIDTH, h, bounds, true);
            return TrackMenu {
                track: t.id,
                at: R::new(x, y, WIDTH, h),
                items,
                hover: None,
                color: t.color,
                confirm: false,
                has_clips: false,
                export: None,
                name: super::widgets::track_name(t),
                bounds,
                main: Vec::new(),
                first_group: None,
                labels: Vec::new(),
                folders: Vec::new(),
                in_folder: false,
                picked: Vec::new(),
                after_quick: None,
                offset: 0,
                restore: None,
                returns: Vec::new(),
            };
        }
        let mut items = vec![Item::Duplicate];
        // 1.17 tracks: without clips it would be DUPLICATE again.
        if !t.clips.is_empty() {
            items.push(Item::DuplicateEmpty);
        }
        items.push(Item::Rename);
        if t.kind != TrackKind::Bus {
            if t.frozen.is_some() {
                items.push(Item::Unfreeze);
            } else if !t.clips.is_empty() {
                items.push(Item::Freeze);
            }
        }
        if t.kind == TrackKind::Audio {
            items.push(Item::RecMode(t.x.rec_mode.min(1)));
        }
        if t.kind != TrackKind::Bus {
            items.push(Item::RecSafe(t.x.rec_safe));
            // 1.19 editx
            items.push(Item::Lock(t.x.lock));
        }
        if t.kind == TrackKind::Audio && t.x.reamp.is_none() && !t.clips.is_empty() {
            items.push(Item::Reamp);
        }
        // 1.5.1 di
        if t.kind == TrackKind::Audio && t.frozen.is_none() {
            items.push(Item::Soundcheck);
            // 1.19 own instrument
            items.push(Item::OwnSample);
        }
        if crate::keepdi::through_effects(t) {
            if crate::keepdi::amp_slot(t).is_some() {
                items.push(Item::SwapAmp);
            }
            items.push(Item::KeepDi(!t.x.no_di));
        }
        // 1.6.6 tracks: on their own page, so the menu keeps its room.
        // 1.17 tracks: only with something to render.
        if t.kind != TrackKind::Bus
            && t.frozen.is_none()
            && (!t.clips.is_empty() || t.x.midi_from.is_some() || t.x.aux_from.is_some())
        {
            items.push(Item::RenderMenu);
        }
        // 1.7.0 timing
        let offset = (t.x.time_offset_ms * 10.0).round() as i16;
        let mut labels = Vec::new();
        if matches!(t.kind, TrackKind::Audio | TrackKind::Instrument) {
            items.push(Item::TimeOffset);
            labels.push((Item::TimeOffset, offset_label(offset)));
        }
        // 1.12.0 bass-follow: on an instrument track that is no drum kit.
        if t.kind == TrackKind::Instrument && t.frozen.is_none() && !t.hits() {
            items.push(Item::BassFollow);
        }
        // 1.16 drumlayers: a NIRUDRUMS track's pieces on tracks.
        let drums = t
            .instrument
            .as_ref()
            .is_some_and(|s| s.plugin == "nirudrums");
        if t.kind == TrackKind::Instrument && drums && t.frozen.is_none() {
            items.push(Item::KitToTracks);
            // 1.17 tracks: SPLIT CLIPS needs clips to split.
            if t.clips.iter().any(|c| c.is_midi()) {
                items.push(Item::KitToTracksSplit);
            }
        }
        // 1.16 drums2: outputs per drum, bake and unbake.
        if crate::drumkit::outputs::can(t) {
            items.push(Item::KitOutputs);
            items.push(Item::KitOutputsAll);
            // 1.21: NIRUDDS has a part per output, not a drum.
            if t.instrument.as_ref().is_some_and(|s| s.plugin == "nirudds") {
                labels.push((
                    Item::KitOutputs,
                    "PART OUTPUTS (A TRACK PER PART)".to_string(),
                ));
            }
        }
        if crate::drumkit::bake::may_bake(t) {
            items.push(Item::Bake);
            items.push(Item::BakeDry);
        }
        if crate::drumkit::bake::baked(t) || t.x.folder {
            items.push(Item::Unbake);
        }
        // 1.12.1 bass: a NIRUBASS track's sounds, the one on it marked.
        if crate::bass::is_bass(t) && t.frozen.is_none() {
            items.push(Item::BassSounds);
            let on = t.x.bass_sound.as_ref().map(|m| m.name.as_str());
            let mark = |n: &str, here: bool| {
                if here {
                    format!("{n}  ·  ON")
                } else {
                    n.to_string()
                }
            };
            labels.push((Item::BassSound(0), mark("DI ONLY", on.is_none())));
            for (k, b) in crate::bass_sounds::all().iter().enumerate() {
                labels.push((
                    Item::BassSound(k as u8 + 1),
                    mark(&b.name, on == Some(b.name.as_str())),
                ));
            }
        }
        // 1.13.0 trigger: on an audio track with audio.
        if t.kind == TrackKind::Audio
            && t.frozen.is_none()
            && t.clips.iter().any(|c| c.audio().is_some())
        {
            items.push(Item::Trigger);
        }
        // 1.16 feel: MIDI tracks.
        if t.kind == TrackKind::Instrument {
            items.push(Item::Feel);
            if t.x.feel.is_some() {
                items.push(Item::BakeFeel);
            }
        }
        items.push(Item::Modulate);
        // 1.8.0 strips
        items.push(Item::Strips);
        items.push(Item::SaveStrip);
        items.push(Item::Kits);
        items.push(Item::SaveTemplate);
        items.push(Item::Delete);
        let h = Self::height(items.len(), true);
        let (x, y) = super::menu::place(x, y, WIDTH, h, bounds, true);
        TrackMenu {
            track: t.id,
            at: R::new(x, y, WIDTH, h),
            items,
            hover: None,
            color: t.color,
            confirm: false,
            has_clips: !t.clips.is_empty(),
            export: None,
            name: super::widgets::track_name(t),
            bounds,
            main: Vec::new(),
            first_group: None,
            labels,
            folders: Vec::new(),
            in_folder: false,
            picked: Vec::new(),
            after_quick: None,
            offset,
            restore: None,
            returns: Vec::new(),
        }
    }

    // 1.7.0 timing
    /// TIME OFFSET to `v` (0.1 ms, kept in range): the label follows,
    /// the menu stays open.
    fn set_offset(&mut self, v: i16) -> Out {
        let max = (crate::model::TIME_OFFSET_MAX_MS * 10.0) as i16;
        let v = v.clamp(-max, max);
        self.offset = v;
        self.labels.retain(|(i, _)| *i != Item::TimeOffset);
        self.labels.push((Item::TimeOffset, offset_label(v)));
        Out::Apply(Pick::Offset(v))
    }

    /// The wheel over the menu (`fine`: Alt, 0.1 ms steps): over the TIME
    /// OFFSET row or its page it steps the offset.
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32, fine: bool) -> Out {
        let on = match self.pos_at(x, y) {
            Some(Pos::Item(i)) => matches!(
                self.items[i],
                Item::TimeOffset | Item::OffsetStep(_) | Item::OffsetZero
            ),
            _ => false,
        };
        if !on || dy == 0.0 {
            return Out::Keep;
        }
        let step = if fine { 1 } else { 10 };
        let v = self.offset + if dy > 0.0 { step } else { -step };
        self.set_offset(v)
    }

    /// EXPORT CLIP...: the export choices for `clips` of `t` alone.
    pub fn export_clips(t: &Track, clips: &[u32], x: f32, y: f32, bounds: R) -> TrackMenu {
        let mut m = TrackMenu::open(t, x, y, bounds);
        let e = super::trackexport::open(&m.name, clips, x, y, bounds);
        m.at = e.at;
        m.export = Some(e);
        m
    }

    /// The export menu's answer to a click or key.
    fn export_out(&mut self, o: super::menu::Out<super::trackexport::ExpAct>) -> Out {
        let Some(e) = self.export.as_mut() else {
            return Out::Close;
        };
        match super::trackexport::out(e, o, self.track) {
            None => {
                self.at = e.at;
                Out::Keep
            }
            Some(Err(())) => Out::Close,
            Some(Ok(m)) => {
                super::trackexport::set_ready(m);
                Out::Pick(Pick::Export)
            }
        }
    }

    /// Mix's menu: the channel strip's rows before DELETE TRACK (PASTE
    /// only with a copied strip).
    pub fn with_strip(mut self, paste: bool) -> TrackMenu {
        let at = self
            .items
            .iter()
            .position(|i| *i == Item::Delete)
            .unwrap_or(self.items.len());
        let mut rows = vec![Item::CopyStrip];
        if paste {
            rows.push(Item::PasteStrip);
        }
        rows.push(Item::ResetStrip);
        rows.push(Item::StripPresets);
        self.items.splice(at..at, rows);
        self.fit();
        self
    }

    /// The edit group rows (before SAVE AS TEMPLATE): `p` is the
    /// project, `off` whether group editing is off for now.
    pub fn with_groups(mut self, p: &crate::model::Project, off: bool) -> TrackMenu {
        let Some(t) = p.track(self.track) else {
            return self;
        };
        if matches!(t.kind, TrackKind::Bus | TrackKind::Vca) {
            return self;
        }
        let mut rows = Vec::new();
        match t.x.group {
            Some(_) => {
                rows.push(Item::Leave);
                rows.push(Item::Dissolve);
            }
            None => {
                let i = p.tracks.iter().position(|x| x.id == t.id).unwrap_or(0);
                if p.tracks[i + 1..].iter().any(|x| x.kind != TrackKind::Bus) {
                    rows.push(Item::GroupNext);
                }
                if p.tracks
                    .iter()
                    .any(|x| x.arm && x.id != t.id && x.kind != TrackKind::Bus)
                {
                    rows.push(Item::GroupArmed);
                }
                rows.extend(
                    crate::groups::groups(p)
                        .into_iter()
                        .filter(|g| (1..=JOIN.len() as u32).contains(g))
                        .map(Item::Join),
                );
            }
        }
        if !crate::groups::groups(p).is_empty() {
            rows.push(if off {
                Item::GroupEditOn
            } else {
                Item::GroupEditOff
            });
        }
        let at = self
            .items
            .iter()
            .position(|i| *i == Item::SaveTemplate)
            .unwrap_or(self.items.len());
        self.first_group = rows.first().copied();
        self.items.splice(at..at, rows);
        self.fit();
        self
    }

    // 1.6.1 route
    /// The VCA rows (before SAVE AS TEMPLATE): a new VCA fader for this
    /// track (with its edit group), and follow or leave the VCAs there are.
    // 1.16 drums2
    /// KIT OUTPUTS, BAKE and UNBAKE only where they do something (all
    /// outputs on tracks already, a kit whose sound is on its output or
    /// piece tracks, a folder with nothing baked).
    ///
    /// 1.17: also SHOW ALL OUTPUTS (outputs without a track), BAKE ALL
    /// DRUMS and UNBAKE ALL (on drum tracks, when there is a drum track to
    /// bake or something baked), and DELETE's question on a baked track
    /// whose source is hidden.
    pub fn with_drums(mut self, p: &crate::model::Project) -> TrackMenu {
        use crate::drumkit::{bake, outputs};
        let id = self.track;
        let keep_outs = outputs::ops(p, id).is_ok();
        let keep_all = outputs::more(p, id)
            && outputs::ops_for(p, id, None, true).is_ok()
            && (!keep_outs || !outputs::existing(p, id).is_empty());
        let keep_bake = !bake::targets(p, id).is_empty();
        let keep_unbake = !bake::unbake_targets(p, id).is_empty();
        let drums = p.track(id).is_some_and(|t| {
            bake::is_drums(p, t)
                || (t.x.folder
                    && p.tracks
                        .iter()
                        .any(|x| x.x.parent == Some(id) && bake::is_drums(p, x)))
        });
        let targets = bake::drum_targets(p);
        // Only when it bakes more than this track's own BAKE would.
        let keep_bake_all = drums && (targets.len() > 1 || (!keep_bake && !targets.is_empty()));
        let baked = bake::all_baked(p);
        let keep_unbake_all = drums && (baked.len() > 1 || (!keep_unbake && !baked.is_empty()));
        self.restore = p
            .track(id)
            .and_then(|t| bake::hidden_source(p, t))
            .and_then(|s| p.track(s))
            .map(|s| super::widgets::track_name(s));
        let n = self.items.len();
        self.items.retain(|i| match i {
            Item::KitOutputs => keep_outs,
            Item::KitOutputsAll => keep_all,
            Item::Bake | Item::BakeDry => keep_bake,
            Item::Unbake => keep_unbake,
            _ => true,
        });
        // The whole project's drums, after this track's own drum rows.
        let extra: Vec<Item> = [
            (Item::BakeAllDrums, keep_bake_all),
            (Item::UnbakeAll, keep_unbake_all),
        ]
        .into_iter()
        .filter(|(_, k)| *k)
        .map(|(i, _)| i)
        .collect();
        if !extra.is_empty() {
            let at = self
                .items
                .iter()
                .rposition(|i| {
                    matches!(
                        i,
                        Item::KitOutputs
                            | Item::KitOutputsAll
                            | Item::Bake
                            | Item::BakeDry
                            | Item::Unbake
                    )
                })
                .map(|k| k + 1)
                .or_else(|| {
                    self.items
                        .iter()
                        .position(|i| matches!(i, Item::Feel | Item::Strips | Item::Delete))
                })
                .unwrap_or(self.items.len());
            for (k, i) in extra.into_iter().enumerate() {
                self.items.insert(at + k, i);
            }
        }
        if self.items.len() != n {
            self.fit();
        }
        self
    }

    pub fn with_vcas(mut self, p: &crate::model::Project) -> TrackMenu {
        let Some(t) = p.track(self.track) else {
            return self;
        };
        if t.kind == TrackKind::Vca {
            return self;
        }
        let mut rows = vec![Item::NewVca];
        for (k, v) in p
            .tracks
            .iter()
            .filter(|v| v.kind == TrackKind::Vca)
            .take(JOIN_VCA.len())
            .enumerate()
        {
            rows.push(if t.x.vcas.contains(&v.id) {
                Item::LeaveVca(k as u8, v.id)
            } else {
                Item::JoinVca(k as u8, v.id)
            });
        }
        let at = self
            .items
            .iter()
            .position(|i| *i == Item::SaveTemplate)
            .unwrap_or(self.items.len());
        self.items.splice(at..at, rows);
        self.fit();
        self
    }

    // 1.6.2 folders
    /// The folder and hide rows (before SAVE AS TEMPLATE): a new folder,
    /// MOVE TO FOLDER, a folder's open/close and UNFOLDER, and HIDE.
    pub fn with_folders(mut self, p: &crate::model::Project, mix: bool) -> TrackMenu {
        let Some(t) = p.track(self.track) else {
            return self;
        };
        let mut rows = vec![Item::NewFolder, Item::NewEmptyFolder];
        // Folders it can go into: not itself, not one inside it.
        self.folders = p
            .tracks
            .iter()
            .filter(|f| {
                f.x.folder
                    && f.id != t.id
                    && Some(f.id) != t.x.parent
                    && !p.ancestors(f.id).contains(&t.id)
            })
            .take(MAX_FOLDERS)
            .map(|f| (f.id, super::widgets::track_name(f)))
            .collect();
        self.in_folder = t.x.parent.is_some();
        if !self.folders.is_empty() || self.in_folder {
            rows.push(Item::MoveToFolder);
        }
        if t.x.folder {
            rows.push(if mix {
                Item::MixFolderOpen(!t.x.mix_closed)
            } else {
                Item::FolderOpen(!t.x.collapsed)
            });
            rows.push(Item::Unfolder);
        }
        rows.push(Item::HideMenu);
        let at = self
            .items
            .iter()
            .position(|i| *i == Item::SaveTemplate)
            .unwrap_or(self.items.len());
        self.items.splice(at..at, rows);
        self.fit();
        self
    }

    /// 1.6.5 tracks: the menu of a track among picked tracks works on
    /// all of them (colour, delete, folders); `ids` in any order.
    pub fn with_picked(mut self, p: &crate::model::Project, ids: &[u32]) -> TrackMenu {
        if ids.len() < 2 || !ids.contains(&self.track) {
            return self;
        }
        let picked: Vec<u32> = p
            .tracks
            .iter()
            .map(|t| t.id)
            .filter(|id| ids.contains(id))
            .collect();
        let n = picked.len();
        let moved = super::sizes::with_subtrees(p, &picked);
        self.folders.retain(|(f, _)| !moved.contains(f));
        self.in_folder = picked
            .iter()
            .any(|id| p.track(*id).is_some_and(|t| t.x.parent.is_some()));
        self.has_clips = moved
            .iter()
            .any(|id| p.track(*id).is_some_and(|t| !t.clips.is_empty()));
        self.labels
            .push((Item::Delete, format!("DELETE {n} TRACKS")));
        self.labels
            .push((Item::NewFolder, format!("NEW FOLDER FROM {n} TRACKS")));
        self.labels
            .push((Item::MoveToFolder, format!("MOVE {n} TRACKS TO FOLDER  >")));
        // 1.19 mix: SEND PICKED TO, before the folder rows.
        if !self.items.contains(&Item::SendPicked) {
            let at = self
                .items
                .iter()
                .position(|i| *i == Item::NewFolder)
                .unwrap_or(self.items.len());
            self.items.insert(at, Item::SendPicked);
            self.labels
                .push((Item::SendPicked, format!("SEND {n} TRACKS TO  >")));
            self.returns = super::gang::returns(p);
        }
        // 1.7.0 kit: NIRUSAMPLE tracks among them make one drum kit.
        let pieces = picked
            .iter()
            .filter(|id| {
                p.track(**id)
                    .is_some_and(|t| crate::drumkit::piece_sample(t).is_some())
            })
            .count();
        if pieces >= 2 && !self.items.contains(&Item::MakeKit) {
            let at = self
                .items
                .iter()
                .position(|i| *i == Item::NewFolder)
                .unwrap_or(self.items.len());
            self.items.insert(at, Item::MakeKit);
            self.labels
                .push((Item::MakeKit, format!("MAKE KIT FROM {pieces} TRACKS")));
        }
        let can_move = !self.folders.is_empty() || self.in_folder;
        let has = self.items.contains(&Item::MoveToFolder);
        if can_move && !has {
            if let Some(at) = self.items.iter().position(|i| *i == Item::NewEmptyFolder) {
                self.items.insert(at + 1, Item::MoveToFolder);
            }
        } else if !can_move && has {
            self.items.retain(|i| *i != Item::MoveToFolder);
        }
        self.picked = picked;
        self.fit();
        self
    }

    // 1.6.6 tracks
    /// The quick rows at the top: INSERT TRACK BELOW, ADD EFFECT...,
    /// SHOW IN MIXER (not in Mix itself) and ARM (tracks that record and
    /// are not record safe). A VCA fader keeps its short menu.
    pub fn with_quick(mut self, t: &Track, mix: bool) -> TrackMenu {
        if t.kind == TrackKind::Vca || self.items.first() != Some(&Item::Duplicate) {
            return self;
        }
        let mut rows = Vec::new();
        if !t.x.folder {
            rows.push(Item::InsertBelow);
        }
        rows.push(Item::AddEffect);
        if !mix {
            rows.push(Item::ShowInMixer);
        }
        // 1.12.0 auto
        rows.push(Item::Automation(t.x.auto_open));
        if matches!(t.kind, TrackKind::Audio | TrackKind::Instrument) && !t.x.rec_safe {
            rows.push(Item::Arm(t.arm));
        }
        self.after_quick = self.items.first().copied();
        self.items.splice(0..0, rows);
        self.fit();
        self
    }

    /// 1.6.5 tracks: the colours show on the menu's own page only (not
    /// under MOVE TO FOLDER, TRACK SIZE, HIDE or the channel presets).
    pub fn colors(&self) -> bool {
        self.main.is_empty()
    }

    /// 1.6.2 sizes: TRACK SIZE  > (Record) before MODULATE....
    pub fn with_sizes(mut self) -> TrackMenu {
        // Before MODULATE..., or before DELETE (a VCA's short menu).
        let at = self
            .items
            .iter()
            .position(|i| *i == Item::Modulate)
            .or_else(|| self.items.iter().position(|i| *i == Item::Delete))
            .unwrap_or(self.items.len());
        self.items.insert(at, Item::Sizes);
        self.fit();
        self
    }

    /// The label row `it` shows (its own, or one made for this menu).
    fn label_of(&self, it: Item) -> &str {
        self.labels
            .iter()
            .find(|(i, _)| *i == it)
            .map(|(_, l)| l.as_str())
            .unwrap_or_else(|| it.label())
    }

    /// Height and place for the rows it has now.
    fn fit(&mut self) {
        let h = Self::height(self.items.len(), self.colors());
        let b = self.bounds;
        self.at.h = h;
        self.at.x = self.at.x.min(b.right() - WIDTH - 2.0).max(b.x + 2.0);
        self.at.y = self.at.y.min(b.bottom() - h - 2.0).max(b.y + 2.0);
    }

    fn height(items: usize, colors: bool) -> f32 {
        if colors {
            PAD * 2.0 + items as f32 * ROW + 10.0 + swatch_rows() as f32 * (SW + GAP) - GAP + 4.0
        } else {
            PAD * 2.0 + items as f32 * ROW
        }
    }

    pub fn item_rect(&self, i: usize) -> R {
        R::new(
            self.at.x + PAD,
            self.at.y + PAD + i as f32 * ROW,
            self.at.w - PAD * 2.0,
            ROW,
        )
    }

    pub fn swatch_rect(&self, k: usize) -> R {
        let top = self.at.y + PAD + self.items.len() as f32 * ROW + 10.0;
        let (row, col) = (k / PER_ROW, k % PER_ROW);
        R::new(
            self.at.x + PAD + 6.0 + col as f32 * (SW + GAP),
            top + row as f32 * (SW + GAP),
            SW,
            SW,
        )
    }

    pub fn pos_at(&self, x: f32, y: f32) -> Option<Pos> {
        if !self.at.contains(x, y) {
            return None;
        }
        if let Some(i) = (0..self.items.len()).find(|i| self.item_rect(*i).contains(x, y)) {
            return Some(Pos::Item(i));
        }
        if !self.colors() {
            return None;
        }
        (0..swatches())
            .find(|k| self.swatch_rect(*k).grow(GAP * 0.5).contains(x, y))
            .map(Pos::Swatch)
    }

    /// The mouse moved: true when the highlight changed.
    pub fn hover_at(&mut self, x: f32, y: f32) -> bool {
        if let Some(e) = self.export.as_mut() {
            return e.hover_at(x, y);
        }
        let p = self.pos_at(x, y);
        if p != self.hover {
            self.hover = p;
            return true;
        }
        false
    }

    fn choose(&mut self, p: Pos) -> Out {
        match p {
            Pos::Swatch(k) => Out::Pick(Pick::Color(k as u8)),
            // 1.19 export: the Export panel opens set for this track.
            Pos::Item(i) if self.items[i] == Item::ExportTrack => {
                super::panels::open_on_track(self.track);
                Out::Pick(Pick::Export)
            }
            Pos::Item(i) => match self.items[i] {
                // 1.17 drums: "Restore the source track NAME?" first.
                Item::Delete if self.restore.is_some() && self.picked.is_empty() => {
                    let name = self.restore.clone().unwrap_or_default().to_uppercase();
                    self.main = std::mem::take(&mut self.items);
                    self.items = vec![Item::DeleteRestore, Item::DeleteKeepHidden, Item::Back];
                    self.labels.retain(|(i, _)| {
                        !matches!(i, Item::DeleteRestore | Item::DeleteKeepHidden)
                    });
                    self.labels
                        .push((Item::DeleteRestore, format!("DELETE, RESTORE {name}")));
                    self.labels.push((
                        Item::DeleteKeepHidden,
                        format!("DELETE, KEEP {name} HIDDEN"),
                    ));
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                Item::Delete if self.has_clips && !self.confirm => {
                    self.confirm = true;
                    Out::Keep
                }
                Item::StripPresets => {
                    self.main = std::mem::take(&mut self.items);
                    self.items = (0..crate::strip::PRESETS.len())
                        .map(|k| Item::StripPreset(k as u8))
                        .collect();
                    self.items.push(Item::Back);
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                // 1.19 mix
                Item::SendPicked => {
                    self.main = std::mem::take(&mut self.items);
                    self.labels.retain(|(i, _)| !matches!(i, Item::SendTo(..)));
                    self.items.push(Item::SendNewReturn);
                    for (k, (id, name)) in self.returns.iter().enumerate().take(MAX_FOLDERS) {
                        let it = Item::SendTo(k as u8, *id);
                        self.items.push(it);
                        self.labels.push((it, format!("TO {name}")));
                    }
                    self.items.push(Item::Back);
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                // 1.6.2 folders
                Item::MoveToFolder => {
                    self.main = std::mem::take(&mut self.items);
                    self.labels
                        .retain(|(i, _)| !matches!(i, Item::MoveInto(..)));
                    for (k, (id, name)) in self.folders.iter().enumerate() {
                        let it = Item::MoveInto(k as u8, *id);
                        self.items.push(it);
                        self.labels.push((it, format!("INTO {name}")));
                    }
                    if self.in_folder {
                        self.items.push(Item::OutOfFolder);
                    }
                    self.items.push(Item::Back);
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                // 1.12.1 bass
                Item::BassSounds => {
                    self.main = std::mem::take(&mut self.items);
                    self.items = (0..=crate::bass_sounds::all().len())
                        .map(|k| Item::BassSound(k as u8))
                        .collect();
                    self.items.push(Item::Back);
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                Item::Sizes => {
                    self.main = std::mem::take(&mut self.items);
                    self.items = (0..crate::views::SIZES.len())
                        .map(|k| Item::SizeTo(k as u8))
                        .collect();
                    self.items.push(Item::Back);
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                // 1.7.0 timing
                Item::TimeOffset if self.main.is_empty() => {
                    self.main = std::mem::take(&mut self.items);
                    self.items = vec![
                        Item::TimeOffset,
                        Item::OffsetStep(-10),
                        Item::OffsetStep(-1),
                        Item::OffsetStep(1),
                        Item::OffsetStep(10),
                        Item::OffsetZero,
                        Item::Back,
                    ];
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                Item::TimeOffset => Out::Keep,
                Item::OffsetStep(k) => self.set_offset(self.offset + k as i16),
                Item::OffsetZero => self.set_offset(0),
                // 1.6.6 tracks
                Item::RenderMenu => {
                    self.main = std::mem::take(&mut self.items);
                    self.items = vec![
                        Item::Render,
                        Item::RenderDry,
                        Item::ExportTrack,
                        Item::AnalyseLoud,
                        Item::Back,
                    ];
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                Item::HideMenu => {
                    self.main = std::mem::take(&mut self.items);
                    self.items = vec![Item::Hide(1), Item::Hide(2), Item::Hide(3), Item::Back];
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                Item::Back => {
                    self.items = std::mem::take(&mut self.main);
                    self.hover = Some(Pos::Item(0));
                    self.fit();
                    Out::Keep
                }
                it => Out::Pick(Pick::Item(it)),
            },
        }
    }

    // 1.11.0 tools
    /// Item `it` chosen as if clicked (TOOLS and COMMANDS): a page item
    /// opens its page and the menu stays; an item the menu does not have
    /// leaves it open as it is.
    pub fn choose_item(&mut self, it: Item) -> Out {
        match self.items.iter().position(|i| *i == it) {
            Some(i) => {
                self.hover = Some(Pos::Item(i));
                self.choose(Pos::Item(i))
            }
            None => Out::Keep,
        }
    }

    /// A press at (x, y): outside closes it.
    pub fn click(&mut self, x: f32, y: f32) -> Out {
        if let Some(e) = self.export.as_mut() {
            let o = e.click(x, y);
            return self.export_out(o);
        }
        if !self.at.contains(x, y) {
            return Out::Close;
        }
        match self.pos_at(x, y) {
            Some(p) => self.choose(p),
            None => Out::Keep,
        }
    }

    pub fn key(&mut self, k: &KeyEvent) -> Out {
        if let Some(e) = self.export.as_mut() {
            let o = e.key(k);
            return self.export_out(o);
        }
        let n = self.items.len();
        let s = swatches();
        // 1.6.5 tracks: a page without colours steps through its rows.
        if !self.colors() {
            // 1.7.0 timing: Left/Right step the offset on its page.
            if self.items.first() == Some(&Item::TimeOffset) {
                let step = if k.alt { 1 } else { 10 };
                match k.key {
                    Some(Key::Left) => return self.set_offset(self.offset - step),
                    Some(Key::Right) => return self.set_offset(self.offset + step),
                    _ => {}
                }
            }
            let next = match (k.key, self.hover) {
                (Some(Key::Escape), _) => return Out::Close,
                (Some(Key::Enter), Some(p)) => return self.choose(p),
                (Some(Key::Down), Some(Pos::Item(i))) => Pos::Item((i + 1) % n),
                (Some(Key::Up), Some(Pos::Item(i))) => Pos::Item((i + n - 1) % n),
                (Some(Key::Down), _) => Pos::Item(0),
                (Some(Key::Up), _) => Pos::Item(n - 1),
                _ => return Out::Keep,
            };
            self.hover = Some(next);
            return Out::Keep;
        }
        let next = match (k.key, self.hover) {
            (Some(Key::Escape), _) => return Out::Close,
            (Some(Key::Enter), Some(p)) => return self.choose(p),
            (Some(Key::Enter), None) => return Out::Keep,
            (Some(Key::Down), None) => Pos::Item(0),
            (Some(Key::Up), None) => Pos::Swatch(self.color.min(s as u8 - 1) as usize),
            (Some(Key::Down), Some(Pos::Item(i))) if i + 1 < n => Pos::Item(i + 1),
            (Some(Key::Down), Some(Pos::Item(_))) => Pos::Swatch((self.color as usize).min(s - 1)),
            (Some(Key::Down), Some(Pos::Swatch(k))) if k + PER_ROW < s => Pos::Swatch(k + PER_ROW),
            (Some(Key::Down), Some(Pos::Swatch(_))) => Pos::Item(0),
            (Some(Key::Up), Some(Pos::Item(0))) => Pos::Swatch((s - 1).min(swatches() - 1)),
            (Some(Key::Up), Some(Pos::Item(i))) => Pos::Item(i - 1),
            (Some(Key::Up), Some(Pos::Swatch(k))) if k >= PER_ROW => Pos::Swatch(k - PER_ROW),
            (Some(Key::Up), Some(Pos::Swatch(_))) => Pos::Item(n - 1),
            (Some(Key::Left), Some(Pos::Swatch(k))) => Pos::Swatch((k + s - 1) % s),
            (Some(Key::Right), Some(Pos::Swatch(k))) => Pos::Swatch((k + 1) % s),
            (Some(Key::Left) | Some(Key::Right), _) => {
                Pos::Swatch((self.color as usize).min(s - 1))
            }
            // Every other key is the menu's while it is open.
            _ => return Out::Keep,
        };
        if !matches!(next, Pos::Item(i) if self.items[i] == Item::Delete) {
            self.confirm = false;
        }
        self.hover = Some(next);
        Out::Keep
    }

    pub fn draw(&self, c: &mut Canvas, pal: &Palette) {
        if let Some(e) = &self.export {
            return e.draw(c, pal);
        }
        let r = self.at;
        // Moving parts (playhead, meters) never paint over the menu.
        super::widgets::on_top(r.grow(3.0));
        c.rrect(r.grow(2.0), 5.0, Rgb::BLACK, 0.45);
        c.rrect(r, 4.0, pal.chassis_hi, 1.0);
        c.rrect_stroke(r, 4.0, pal.edge, 1.0, 1.0);
        for (i, it) in self.items.iter().enumerate() {
            let ir = self.item_rect(i);
            let hot = self.hover == Some(Pos::Item(i));
            let asking = *it == Item::Delete && self.confirm;
            if asking {
                c.rrect(ir, 3.0, pal.warn, 0.35);
            } else if hot {
                c.rrect(ir, 3.0, pal.accent, 0.25);
            }
            if (matches!(it, Item::Delete | Item::RenderMenu) || Some(*it) == self.first_group)
                || (i > 0 && Some(*it) == self.after_quick)
            {
                // Apart from the rest.
                c.rect(
                    R::new(ir.x + 4.0, ir.y - 0.5, ir.w - 8.0, 1.0),
                    Rgb::BLACK,
                    0.3,
                );
            }
            let label = if asking {
                "DELETE WITH ITS CLIPS? CLICK AGAIN"
            } else {
                self.label_of(*it)
            };
            let col = if *it == Item::Delete {
                pal.warn.mix(pal.text, 0.35)
            } else {
                pal.text
            };
            w::text_in(
                c,
                R::new(ir.x + 8.0, ir.y, ir.w - 16.0, ir.h),
                Face::Sans,
                10.0,
                Align::Left,
                col,
                1.0,
                label,
            );
            let key = it.key();
            if !key.is_empty() && !asking {
                c.text(
                    Face::Sans,
                    8.5,
                    ir.right() - 8.0,
                    ir.y + 6.0,
                    Align::Right,
                    pal.label,
                    1.0,
                    key,
                );
            }
        }
        // The colours (the menu's own page only).
        if !self.colors() {
            return;
        }
        let top = self.at.y + PAD + self.items.len() as f32 * ROW + 4.0;
        c.rect(R::new(r.x + 8.0, top, r.w - 16.0, 1.0), Rgb::BLACK, 0.3);
        for (k, (_, _)) in super::edit::PALETTE.iter().enumerate() {
            let sr = self.swatch_rect(k);
            let col = w::track_color(k as u8, pal);
            if self.hover == Some(Pos::Swatch(k)) {
                c.rrect(sr.grow(3.0), 4.0, pal.text, 0.9);
            }
            c.rrect(sr, 3.0, col, 1.0);
            if k as u8 == self.color {
                // The track's colour: a dark ring and a dot.
                c.rrect_stroke(sr.shrink(1.5), 2.0, Rgb::BLACK, 0.7, 1.5);
                c.rrect(
                    R::new(sr.cx() - 2.5, sr.cy() - 2.5, 5.0, 5.0),
                    2.5,
                    Rgb::BLACK,
                    0.7,
                );
            }
        }
    }

    /// The highlighted swatch's name (for the status line).
    pub fn hover_name(&self) -> Option<&'static str> {
        match self.hover {
            Some(Pos::Swatch(k)) => super::edit::PALETTE.get(k).map(|(n, _)| *n),
            _ => None,
        }
    }
}

/// Do what was picked for track `track` of `proj` (RENAME is the view's
/// own: true).
pub fn act(
    track: &Track,
    proj: &crate::model::Project,
    picked: &[u32],
    p: Pick,
    out: &mut Vec<Action>,
) -> bool {
    let id = track.id;
    // 1.13.0 trigger: the picked tracks go in together (one dialog).
    if let Pick::Item(Item::Trigger) = p {
        let tracks = if picked.contains(&id) {
            picked.to_vec()
        } else {
            vec![id]
        };
        super::cliptools::trigger::request(tracks, None);
        out.push(Action::Redraw);
        return false;
    }
    // 1.6.5 tracks: picked tracks do it together, as one undo step.
    if picked.len() > 1 && picked.contains(&id) && many_act(proj, picked, p, out) {
        out.push(Action::Redraw);
        return false;
    }
    if let Pick::Item(it) = p {
        if folder_act(track, proj, it, out) {
            out.push(Action::Redraw);
            return false;
        }
    }
    match p {
        Pick::Color(ci) => out.push(Action::Op(Op::SetTrack {
            id,
            field: TrackField::Color(ci),
        })),
        Pick::Item(Item::Duplicate) | Pick::Item(Item::DuplicateEmpty) => {
            out.push(Action::Op(Op::DuplicateTrack {
                id,
                clips: p == Pick::Item(Item::Duplicate),
                index: None,
                states: Vec::new(),
            }))
        }
        Pick::Item(Item::Rename) => return true,
        // The channel strip's rows are the Mix view's own.
        Pick::Item(
            Item::CopyStrip
            | Item::PasteStrip
            | Item::ResetStrip
            | Item::StripPresets
            | Item::StripPreset(_)
            | Item::Back,
        ) => {}
        // 1.6.2 folders: done above.
        Pick::Item(
            Item::NewFolder
            | Item::NewEmptyFolder
            | Item::MoveToFolder
            | Item::MoveInto(..)
            | Item::OutOfFolder
            | Item::Unfolder
            | Item::FolderOpen(_)
            | Item::MixFolderOpen(_)
            | Item::HideMenu
            | Item::Hide(_),
        ) => {}
        // 1.6.2 sizes: the Record view's own (it knows the selection).
        Pick::Item(Item::Sizes | Item::SizeTo(_)) => {}
        // 1.7.0 kit: only with picked tracks (above).
        Pick::Item(Item::MakeKit) => {}
        // 1.19 mix: only with picked tracks (above).
        Pick::Item(Item::SendPicked | Item::SendNewReturn | Item::SendTo(..)) => {}
        Pick::Item(Item::Freeze) => out.push(Action::Send(ToEngine::Render {
            track: id,
            freeze: true,
        })),
        Pick::Item(Item::Unfreeze) => out.push(Action::Send(ToEngine::Unfreeze { track: id })),
        Pick::Item(Item::SaveTemplate) => out.push(Action::Send(ToEngine::SaveTemplate {
            track: id,
            name: track.name.clone(),
        })),
        Pick::Item(Item::Render) | Pick::Item(Item::RenderDry) => {
            out.push(Action::Send(ToEngine::RenderInPlace {
                track: id,
                fx: p == Pick::Item(Item::Render),
                clips: Vec::new(),
            }))
        }
        // The track menu turns into the export choices itself.
        Pick::Item(Item::ExportTrack) | Pick::Item(Item::RenderMenu) => {}
        // 1.19 export
        Pick::Item(Item::AnalyseLoud) => out.push(Action::Send(ToEngine::AnalyseLoudness {
            what: crate::release::LoudWhat::Track(id),
        })),
        // 1.6.6 tracks
        Pick::Item(Item::InsertBelow) => {
            let inputs = super::record::INPUTS.with(|c| c.get());
            let at = super::newtrack::below_index(proj, id);
            let m = super::newtrack::like(proj, Some(id), at, inputs);
            out.push(Action::Op(m.op));
            out.push(Action::SelectTrack(Some(m.id)));
            out.push(Action::Say(m.say));
            super::record::reveal_later(m.id);
        }
        Pick::Item(Item::AddEffect) => OPEN.with(|c| {
            *c.borrow_mut() = Some(super::app::PanelKind::Picker {
                track: id,
                instrument: false,
                index: None,
            })
        }),
        Pick::Item(Item::ShowInMixer) => {
            out.push(Action::SelectTrack(Some(id)));
            out.push(Action::Show(super::view::ViewId::Mix));
            super::mix::reveal_later(id);
        }
        // 1.12.0 auto: showing them brings Record in sight (from Mix).
        Pick::Item(Item::Automation(open)) => {
            super::autolanes::toggle(track, proj, out);
            if !open {
                out.push(Action::Show(super::view::ViewId::Record));
                super::record::reveal_lanes_later(id);
            }
        }
        Pick::Item(Item::Arm(on)) => out.push(Action::Op(Op::SetTrack {
            id,
            field: TrackField::Arm(!on),
        })),
        Pick::Item(
            it
            @ (Item::GroupNext | Item::GroupArmed | Item::Join(_) | Item::Leave | Item::Dissolve),
        ) => {
            use crate::groups::GroupCmd;
            let cmd = match it {
                Item::GroupNext => GroupCmd::WithNext,
                Item::GroupArmed => GroupCmd::WithArmed,
                Item::Join(g) => GroupCmd::Join(g),
                Item::Leave => GroupCmd::Leave,
                _ => GroupCmd::Dissolve,
            };
            out.push(Action::Send(ToEngine::Group { track: id, cmd }));
        }
        Pick::Item(Item::GroupEditOff) => out.push(Action::Send(ToEngine::GroupEdit { on: false })),
        Pick::Item(Item::GroupEditOn) => out.push(Action::Send(ToEngine::GroupEdit { on: true })),
        Pick::Item(Item::RecMode(m)) => {
            let to = if m == 0 { 1 } else { 0 };
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::RecMode(to),
            }));
            out.push(Action::Say(if to == 1 {
                format!(
                    "{}: a recording replaces what it covers (the old stays a hidden take)",
                    track.name
                )
            } else {
                format!(
                    "{}: recordings become new takes (the newest plays)",
                    track.name
                )
            }));
        }
        Pick::Item(Item::RecSafe(on)) => {
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::RecSafe(!on),
            }));
            out.push(Action::Say(if on {
                format!("{}: record safe off, it can be armed", track.name)
            } else {
                format!("{}: record safe, it cannot be armed", track.name)
            }));
        }
        // 1.19 editx
        Pick::Item(Item::Lock(on)) => {
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::Lock(!on),
            }));
            out.push(Action::Say(if on {
                format!("{}: unlocked, its clips can be edited again", track.name)
            } else {
                format!(
                    "{}: locked, its clips stay as they are (Ctrl+L)",
                    track.name
                )
            }));
        }
        Pick::Item(Item::Reamp) => REAMP.with(|c| c.set(Some(id))),
        // 1.6.1 route
        Pick::Item(Item::NewVca) => {
            out.push(Action::Op(Op::NewVca {
                name: String::new(),
                members: vec![id],
            }));
            out.push(Action::Say(format!(
                "{}: a new VCA fader moves it (and its edit group) without touching its own fader",
                track.name
            )));
        }
        Pick::Item(Item::JoinVca(_, v)) => {
            let mut vcas = track.x.vcas.clone();
            if !vcas.contains(&v) {
                vcas.push(v);
            }
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::Vcas(vcas),
            }));
        }
        Pick::Item(Item::LeaveVca(_, v)) => {
            let vcas = track.x.vcas.iter().copied().filter(|x| *x != v).collect();
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::Vcas(vcas),
            }));
        }
        // 1.8.0 strips
        Pick::Item(Item::Strips | Item::SaveStrip) => OPEN.with(|c| {
            *c.borrow_mut() = Some(super::app::PanelKind::Strips {
                track: Some(id),
                save: p == Pick::Item(Item::SaveStrip),
            })
        }),
        // 1.20 kits
        Pick::Item(Item::Kits) => {
            OPEN.with(|c| *c.borrow_mut() = Some(super::app::PanelKind::Kits { track: Some(id) }))
        }
        // 1.5.1 di
        // 1.12.0 bass-follow
        Pick::Item(Item::BassFollow) => super::cliptools::bassfollow::request(Some(id), None),
        // 1.16 drumlayers
        Pick::Item(Item::KitToTracks | Item::KitToTracksSplit) => {
            let split = p == Pick::Item(Item::KitToTracksSplit);
            out.push(Action::Send(ToEngine::KitToTracks {
                track: id,
                split,
                map: None,
            }));
            out.push(Action::Say("Putting the kit's pieces on tracks ...".into()));
        }
        // 1.16 drums2
        Pick::Item(Item::KitOutputs) => {
            out.push(Action::Send(ToEngine::KitOutputs {
                track: id,
                all: false,
            }));
            out.push(Action::Say("Making a track per drum output ...".into()));
        }
        Pick::Item(Item::Bake | Item::BakeDry) => {
            out.push(Action::Send(ToEngine::Bake {
                tracks: vec![id],
                fx: p == Pick::Item(Item::Bake),
            }));
            out.push(Action::Say("Baking to audio ...".into()));
        }
        Pick::Item(Item::Unbake) => {
            out.push(Action::Send(ToEngine::Unbake { tracks: vec![id] }));
        }
        // 1.17 drums
        Pick::Item(Item::KitOutputsAll) => {
            out.push(Action::Send(ToEngine::KitOutputs {
                track: id,
                all: true,
            }));
            out.push(Action::Say(
                "Making a track for every other output ...".into(),
            ));
        }
        Pick::Item(Item::BakeAllDrums) => {
            out.push(Action::Send(ToEngine::BakeDrums { fx: true }));
            out.push(Action::Say("Baking all drums to audio ...".into()));
        }
        Pick::Item(Item::UnbakeAll) => {
            out.push(Action::Send(ToEngine::UnbakeAll));
        }
        Pick::Item(Item::DeleteRestore) => match crate::drumkit::bake::unbake_ops(proj, &[id]) {
            Ok(op) => {
                out.push(Action::Op(op));
                out.push(Action::Say(format!(
                    "{} deleted, its source track plays and shows again (Ctrl+Z undoes)",
                    super::widgets::track_name(track)
                )));
            }
            Err(e) => out.push(Action::Say(format!("Delete: {e}"))),
        },
        Pick::Item(Item::DeleteKeepHidden) => {
            out.push(Action::Op(Op::RemoveTrack { id }));
            out.push(Action::Say(format!(
                "{} deleted; its source track stays muted and hidden (TRACKS shows it)",
                super::widgets::track_name(track)
            )));
        }
        // 1.12.1 bass: the whole channel, one undo step; the clips stay.
        Pick::Item(Item::BassSound(k)) => {
            let sound = (k as usize)
                .checked_sub(1)
                .and_then(|i| crate::bass_sounds::all().get(i).cloned());
            if k > 0 && sound.is_none() {
                return false;
            }
            match crate::bass_sounds::apply_ops(proj, id, sound.as_ref()) {
                Ok((op, _, say)) => {
                    out.push(Action::Op(op));
                    out.push(Action::Say(say));
                }
                Err(e) => out.push(Action::Say(format!("Bass sound: {e}"))),
            }
        }
        Pick::Item(Item::BassSounds) => {}
        Pick::Item(Item::Trigger) => super::cliptools::trigger::request(vec![id], None),
        // 1.16 feel
        Pick::Item(Item::Feel) => out.push(Action::Feel(Some(id))),
        Pick::Item(Item::BakeFeel) => {
            let ids: Vec<u32> = proj
                .tracks
                .iter()
                .filter(|t| t.id == id || picked.contains(&t.id))
                .flat_map(|t| t.clips.iter())
                .filter(|c| c.is_midi() && !c.x.feel_off)
                .map(|c| c.id)
                .collect();
            if proj.feel.as_ref().is_some_and(|f| f.on) && !ids.is_empty() {
                out.push(Action::Op(Op::BakeFeel { clips: ids }));
                out.push(Action::Say(
                    "FEEL baked into the clips (Ctrl+Z undoes it)".into(),
                ));
            } else {
                out.push(Action::Say(
                    "start FEEL first: BAKE writes what FEEL plays".into(),
                ));
            }
        }
        Pick::Item(Item::Modulate) => {
            OPEN.with(|c| *c.borrow_mut() = Some(super::app::PanelKind::Mods { track: Some(id) }))
        }
        Pick::Item(Item::Soundcheck) => OPEN.with(|c| {
            *c.borrow_mut() = Some(super::app::PanelKind::Soundcheck { track: Some(id) })
        }),
        // 1.19 own instrument
        Pick::Item(Item::OwnSample) => {
            OPEN.with(|c| *c.borrow_mut() = Some(super::app::PanelKind::OwnSample { track: id }))
        }
        Pick::Item(Item::SwapAmp) => {
            if let Some(s) = crate::keepdi::amp_slot(track) {
                let kind = super::app::PanelKind::Presets {
                    slot: s.id,
                    plugin: s.plugin.clone(),
                };
                OPEN.with(|c| *c.borrow_mut() = Some(kind));
                out.push(Action::Say(format!(
                    "{}: the takes are the dry DI, so a new amp sound plays on all of them",
                    track.name
                )));
            }
        }
        Pick::Item(Item::KeepDi(on)) => {
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::KeepDi(!on),
            }));
            out.push(Action::Say(if on {
                format!(
                    "{}: Live recordings keep only its output (with the amp)",
                    track.name
                )
            } else {
                format!(
                    "{}: Live recordings also keep its dry input (DI)",
                    track.name
                )
            }));
        }
        // 1.7.0 timing
        Pick::Offset(v) => {
            out.push(Action::Op(Op::SetTrack {
                id,
                field: TrackField::TimeOffset(v as f32 / 10.0),
            }));
            out.push(Action::Say(format!(
                "{}: {}",
                super::widgets::track_name(track),
                offset_say(v as f32 / 10.0)
            )));
        }
        Pick::Item(Item::TimeOffset | Item::OffsetStep(_) | Item::OffsetZero) => {}
        Pick::Export => {
            if let Some(m) = super::trackexport::take_ready() {
                out.push(Action::Send(m));
                out.push(Action::Say(format!(
                    "Exporting {} to the export folder ...",
                    super::widgets::track_name(track)
                )));
            } else {
                // 1.19 export: the panel opens (`panels::open_on_track`).
                out.push(Action::Redraw);
            }
        }
        Pick::Item(Item::Delete) => {
            out.push(Action::Op(Op::RemoveTrack { id }));
            out.push(Action::Say(format!(
                "{} deleted (Ctrl+Z brings it back)",
                if track.name.is_empty() {
                    "the track"
                } else {
                    &track.name
                }
            )));
        }
    }
    out.push(Action::Redraw);
    false
}

/// 1.6.5 tracks: what the picked tracks do together (true: done).
fn many_act(p: &crate::model::Project, ids: &[u32], pick: Pick, out: &mut Vec<Action>) -> bool {
    use super::folders_ui as fu;
    let n = fu::roots(p, ids).len();
    // 1.7.0 kit
    if pick == Pick::Item(Item::MakeKit) {
        out.push(Action::Send(ToEngine::MakeKit {
            tracks: ids.to_vec(),
        }));
        out.push(Action::Say("Making a drum kit from the tracks ...".into()));
        return true;
    }
    // 1.19 mix: SEND PICKED TO a new return or one there is.
    match pick {
        Pick::Item(Item::SendNewReturn) => {
            if let Some((op, name)) = super::gang::send_to_new_return(p, ids) {
                out.push(Action::Op(op));
                out.push(Action::Say(format!(
                    "{name}: a new reverb return, {n} tracks send to it at -12 dB (Ctrl+Z takes it back)"
                )));
            }
            return true;
        }
        Pick::Item(Item::SendTo(_, bus)) => {
            let name = p
                .track(bus)
                .map(|x| super::widgets::track_name(x))
                .unwrap_or_default();
            match super::gang::send_to(p, ids, bus) {
                Some(op) => {
                    out.push(Action::Op(op));
                    out.push(Action::Say(format!(
                        "The picked tracks send to {name} at -12 dB"
                    )));
                }
                None => out.push(Action::Say(format!(
                    "Every picked track sends to {name} already"
                ))),
            }
            return true;
        }
        _ => {}
    }
    let (op, say) = match pick {
        Pick::Color(ci) => (fu::color_many(p, ids, ci), None),
        Pick::Item(Item::Delete) => (
            fu::delete_many(p, ids),
            Some(format!("{n} tracks deleted (Ctrl+Z brings them back)")),
        ),
        Pick::Item(Item::MoveInto(_, f)) => {
            let fname = p
                .track(f)
                .map(|x| super::widgets::track_name(x))
                .unwrap_or_default();
            (
                fu::into_many(p, ids, f),
                Some(format!(
                    "{n} tracks are in {fname} now (they play through it)"
                )),
            )
        }
        Pick::Item(Item::OutOfFolder) => (fu::out_many(p, ids), None),
        Pick::Item(Item::NewFolder) => (
            Some(Op::NewFolder {
                ids: fu::roots(p, ids),
                name: "FOLDER".into(),
                index: None,
            }),
            Some(format!("A new folder holds the {n} tracks")),
        ),
        _ => return false,
    };
    if let Some(op) = op {
        out.push(Action::Op(op));
        if let Some(s) = say {
            out.push(Action::Say(s));
        }
    }
    true
}

// 1.6.2 folders
/// The tracks NEW FOLDER FROM SELECTED takes for `t`: it and its edit
/// group (in project order).
pub fn folder_members(p: &crate::model::Project, t: &Track) -> Vec<u32> {
    match t.x.group {
        Some(g) => p
            .tracks
            .iter()
            .filter(|x| x.x.group == Some(g))
            .map(|x| x.id)
            .collect(),
        None => vec![t.id],
    }
}

/// The folder and hide rows' work (true when `it` was one of them).
fn folder_act(t: &Track, p: &crate::model::Project, it: Item, out: &mut Vec<Action>) -> bool {
    let id = t.id;
    let name = super::widgets::track_name(t);
    match it {
        Item::NewFolder => {
            let ids = folder_members(p, t);
            let n = ids.len();
            out.push(Action::Op(Op::NewFolder {
                ids,
                name: "FOLDER".into(),
                index: None,
            }));
            out.push(Action::Say(if n > 1 {
                format!("A new folder holds {name} and its edit group ({n} tracks)")
            } else {
                format!("A new folder holds {name}; drag tracks onto it to add more")
            }));
        }
        Item::NewEmptyFolder => {
            let at = p.track_index(id).map(|i| {
                if t.x.folder && !t.x.collapsed {
                    i + 1
                } else {
                    p.subtree_end(i)
                }
            });
            out.push(Action::Op(Op::NewFolder {
                ids: Vec::new(),
                name: "FOLDER".into(),
                index: at,
            }));
        }
        Item::MoveInto(_, f) => {
            out.push(Action::Op(Op::SetParent {
                id,
                parent: Some(f),
                index: None,
            }));
            let fname = p
                .track(f)
                .map(|x| super::widgets::track_name(x))
                .unwrap_or_default();
            out.push(Action::Say(format!(
                "{name} is in {fname} now (it plays through it)"
            )));
        }
        Item::OutOfFolder => {
            out.push(Action::Op(Op::SetParent {
                id,
                parent: t.x.parent.and_then(|f| p.folder_of(f)),
                index: None,
            }));
        }
        Item::Unfolder => {
            out.push(Action::Op(Op::Unfolder { id }));
            out.push(Action::Say(format!(
                "{name} is a plain bus now; its tracks went up a level"
            )));
        }
        Item::FolderOpen(open) => out.push(Action::Op(Op::SetTrack {
            id,
            field: TrackField::Collapsed(open),
        })),
        Item::MixFolderOpen(open) => out.push(Action::Op(Op::SetTrack {
            id,
            field: TrackField::MixCollapsed(open),
        })),
        Item::Hide(what) => {
            out.push(Action::Op(super::folders_ui::hide(t, what, true)));
            out.push(Action::Say(format!(
                "{name} hidden (it still plays): the HIDDEN row or Ctrl+Shift+H shows it again"
            )));
        }
        Item::MoveToFolder | Item::HideMenu => {}
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, ClipData, Track};
    use std::sync::Arc;

    fn key(k: Key) -> KeyEvent {
        KeyEvent {
            key: Some(k),
            ..Default::default()
        }
    }

    fn track(clips: bool) -> Track {
        let mut t = Track::new(7, "SNARE", TrackKind::Instrument);
        t.color = 3;
        if clips {
            t.clips.push(Arc::new(Clip {
                id: 9,
                start: 0.0,
                name: String::new(),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    len: 4.0,
                    takes: vec![Default::default()],
                    looped: None,
                },
                color: None,
                comp: Vec::new(),
                x: Default::default(),
            }));
        }
        t
    }

    #[test]
    fn the_track_menu_has_its_rows_and_one_grid_of_colours_inside_the_window() {
        let bounds = R::new(0.0, 0.0, 1280.0, 720.0);
        let m = TrackMenu::open(&track(true), 1270.0, 700.0, bounds);
        assert_eq!(
            m.items,
            vec![
                Item::Duplicate,
                Item::DuplicateEmpty,
                Item::Rename,
                Item::Freeze,
                Item::RecSafe(false),
                Item::Lock(false),
                Item::RenderMenu,
                Item::TimeOffset,
                Item::BassFollow,
                Item::Feel,
                Item::Modulate,
                Item::Strips,
                Item::SaveStrip,
                Item::Kits,
                Item::SaveTemplate,
                Item::Delete
            ]
        );
        assert!(m.at.right() <= 1280.0 && m.at.bottom() <= 720.0);
        // 1.12.0 bass-follow: one row more (BASS FOLLOW...).
        // 1.19 editx: and LOCK.
        // 1.20 kits: and STRIP KIT... (still inside a 720 high window).
        assert!(m.at.h < 425.0, "short: {}", m.at.h);
        // Every swatch inside, below the rows, none overlapping.
        let last = m.item_rect(m.items.len() - 1);
        for k in 0..16 {
            let s = m.swatch_rect(k);
            assert!(m.at.contains(s.x, s.y) && m.at.contains(s.right(), s.bottom()));
            assert!(s.y > last.bottom());
            assert_eq!(m.pos_at(s.cx(), s.cy()), Some(Pos::Swatch(k)));
        }
        // No clips: no FREEZE.
        let m = TrackMenu::open(&track(false), 10.0, 10.0, bounds);
        assert!(!m.items.contains(&Item::Freeze));
    }

    // 1.6.6 tracks
    #[test]
    fn the_quick_rows_come_first_and_the_menu_still_fits_a_laptop() {
        let bounds = R::new(0.0, 41.0, 1366.0, 703.0);
        let t = track(true);
        let m = TrackMenu::open(&t, 600.0, 400.0, bounds)
            .with_quick(&t, false)
            .with_sizes();
        assert_eq!(
            &m.items[..6],
            &[
                Item::InsertBelow,
                Item::AddEffect,
                Item::ShowInMixer,
                Item::Automation(false),
                Item::Arm(false),
                Item::Duplicate
            ]
        );
        assert!(m.at.y >= bounds.y && m.at.bottom() <= bounds.bottom());
        // Mix: no SHOW IN MIXER; a record safe track: no ARM.
        let mut safe = track(false);
        safe.x.rec_safe = true;
        let m = TrackMenu::open(&safe, 10.0, 10.0, bounds).with_quick(&safe, true);
        assert_eq!(
            &m.items[..4],
            &[
                Item::InsertBelow,
                Item::AddEffect,
                Item::Automation(false),
                Item::Duplicate
            ]
        );
        // A VCA keeps its short menu.
        let vca = Track::new(8, "VCA", TrackKind::Vca);
        let m = TrackMenu::open(&vca, 10.0, 10.0, bounds).with_quick(&vca, false);
        assert!(!m.items.contains(&Item::AddEffect));
        // RENDER / EXPORT opens its own page.
        let mut m = TrackMenu::open(&t, 100.0, 100.0, bounds);
        let i = m
            .items
            .iter()
            .position(|i| *i == Item::RenderMenu)
            .expect("row");
        let rr = m.item_rect(i);
        assert_eq!(m.click(rr.cx(), rr.cy()), Out::Keep);
        assert_eq!(
            m.items,
            vec![
                Item::Render,
                Item::RenderDry,
                Item::ExportTrack,
                Item::AnalyseLoud,
                Item::Back
            ]
        );
    }

    #[test]
    fn deleting_a_track_with_clips_asks_once_more() {
        let bounds = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut m = TrackMenu::open(&track(true), 100.0, 100.0, bounds);
        let d = m.item_rect(m.items.len() - 1);
        assert_eq!(m.click(d.cx(), d.cy()), Out::Keep);
        assert!(m.confirm);
        assert_eq!(m.click(d.cx(), d.cy()), Out::Pick(Pick::Item(Item::Delete)));
        let mut m = TrackMenu::open(&track(false), 100.0, 100.0, bounds);
        let d = m.item_rect(m.items.len() - 1);
        assert_eq!(m.click(d.cx(), d.cy()), Out::Pick(Pick::Item(Item::Delete)));
        assert_eq!(m.click(5.0, 5.0), Out::Close);
    }

    #[test]
    fn the_track_menu_works_from_the_keys() {
        let bounds = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut m = TrackMenu::open(&track(true), 100.0, 100.0, bounds);
        assert_eq!(m.key(&key(Key::Down)), Out::Keep);
        assert_eq!(m.hover, Some(Pos::Item(0)));
        assert_eq!(
            m.key(&key(Key::Enter)),
            Out::Pick(Pick::Item(Item::Duplicate))
        );
        // Right: into the colours at the track's own, then along them.
        let mut m = TrackMenu::open(&track(true), 100.0, 100.0, bounds);
        m.key(&key(Key::Right));
        assert_eq!(m.hover, Some(Pos::Swatch(3)));
        m.key(&key(Key::Right));
        m.key(&key(Key::Down));
        assert_eq!(m.hover, Some(Pos::Swatch(12)));
        assert_eq!(m.key(&key(Key::Enter)), Out::Pick(Pick::Color(12)));
        // Up from the first row wraps to the colours; Escape closes.
        let mut m = TrackMenu::open(&track(true), 100.0, 100.0, bounds);
        m.key(&key(Key::Down));
        m.key(&key(Key::Up));
        assert!(matches!(m.hover, Some(Pos::Swatch(_))));
        assert_eq!(m.key(&key(Key::Escape)), Out::Close);
    }

    #[test]
    fn mix_has_the_strip_rows_and_the_channel_presets_open_inside() {
        let bounds = R::new(0.0, 0.0, 1280.0, 720.0);
        let m = TrackMenu::open(&track(true), 1270.0, 700.0, bounds).with_strip(false);
        let d = m.items.iter().position(|i| *i == Item::Delete).unwrap();
        assert_eq!(
            &m.items[d - 3..d],
            &[Item::CopyStrip, Item::ResetStrip, Item::StripPresets]
        );
        assert!(m.at.bottom() <= 720.0 && m.at.right() <= 1280.0);
        let mut m = TrackMenu::open(&track(true), 100.0, 600.0, bounds).with_strip(true);
        assert!(m.items.contains(&Item::PasteStrip));
        let k = m
            .items
            .iter()
            .position(|i| *i == Item::StripPresets)
            .unwrap();
        let r = m.item_rect(k);
        assert_eq!(m.click(r.cx(), r.cy()), Out::Keep);
        assert_eq!(m.items.len(), crate::strip::PRESETS.len() + 1);
        assert!(m.at.bottom() <= 720.0);
        assert_eq!(
            m.key(&key(Key::Enter)),
            Out::Pick(Pick::Item(Item::StripPreset(0)))
        );
        let b = m.item_rect(m.items.len() - 1);
        assert_eq!(m.click(b.cx(), b.cy()), Out::Keep);
        assert!(m.items.contains(&Item::CopyStrip));
    }

    #[test]
    fn the_group_rows_follow_the_track_and_send_the_engine_a_group_command() {
        use crate::groups::GroupCmd;
        let bounds = R::new(0.0, 0.0, 1280.0, 720.0);
        let mut p = crate::model::Project::new("g");
        for (k, n) in ["DI", "MIC"].iter().enumerate() {
            let mut t = Track::new(10 + k as u32, n, TrackKind::Audio);
            t.arm = k == 1;
            p.tracks.push(Arc::new(t));
        }
        let t = p.tracks[0].clone();
        let m = TrackMenu::open(&t, 10.0, 10.0, bounds).with_groups(&p, false);
        let s = m
            .items
            .iter()
            .position(|i| *i == Item::SaveTemplate)
            .unwrap();
        assert_eq!(&m.items[s - 2..s], &[Item::GroupNext, Item::GroupArmed]);
        assert!(m.at.bottom() <= 720.0);
        let mut out = Vec::new();
        act(
            &t,
            &crate::model::Project::new("T"),
            &[],
            Pick::Item(Item::GroupNext),
            &mut out,
        );
        assert!(matches!(
            &out[0],
            Action::Send(ToEngine::Group {
                track: 10,
                cmd: GroupCmd::WithNext
            })
        ));
        // Grouped: LEAVE, UNGROUP and the group editing switch.
        for t in p.tracks.iter_mut() {
            Arc::make_mut(t).x.group = Some(1);
        }
        let t = p.tracks[1].clone();
        let m = TrackMenu::open(&t, 10.0, 10.0, bounds).with_groups(&p, true);
        let s = m
            .items
            .iter()
            .position(|i| *i == Item::SaveTemplate)
            .unwrap();
        assert_eq!(
            &m.items[s - 3..s],
            &[Item::Leave, Item::Dissolve, Item::GroupEditOn]
        );
        let mut out = Vec::new();
        act(
            &t,
            &crate::model::Project::new("T"),
            &[],
            Pick::Item(Item::GroupEditOn),
            &mut out,
        );
        assert!(matches!(
            &out[0],
            Action::Send(ToEngine::GroupEdit { on: true })
        ));
        // A third track can join G1.
        p.tracks
            .push(Arc::new(Track::new(12, "ROOM", TrackKind::Audio)));
        let t = p.tracks[2].clone();
        let m = TrackMenu::open(&t, 10.0, 10.0, bounds).with_groups(&p, false);
        assert!(m.items.contains(&Item::Join(1)));
        assert_eq!(Item::Join(1).label(), "JOIN GROUP G1");
    }

    #[test]
    fn picks_make_one_op_each() {
        let t = track(true);
        let mut out = Vec::new();
        assert!(!act(
            &t,
            &crate::model::Project::new("T"),
            &[],
            Pick::Item(Item::DuplicateEmpty),
            &mut out
        ));
        assert!(matches!(
            &out[0],
            Action::Op(Op::DuplicateTrack {
                id: 7,
                clips: false,
                index: None,
                ..
            })
        ));
        out.clear();
        act(
            &t,
            &crate::model::Project::new("T"),
            &[],
            Pick::Color(5),
            &mut out,
        );
        assert!(matches!(
            &out[0],
            Action::Op(Op::SetTrack {
                id: 7,
                field: TrackField::Color(5)
            })
        ));
        out.clear();
        assert!(act(
            &t,
            &crate::model::Project::new("T"),
            &[],
            Pick::Item(Item::Rename),
            &mut out
        ));
        assert!(out.is_empty());
    }

    // 1.6.2 folders
    /// 1.6.5 tracks: MOVE TO FOLDER (and the other pages) shows its rows
    /// without the colours; BACK brings them back.
    #[test]
    fn the_colours_show_on_the_menus_own_page_only() {
        use crate::ops::apply;
        let bounds = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut p = crate::model::Project::new("F");
        for n in ["A", "B"] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let a = p.tracks[0].id;
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![a],
                name: "GIT".into(),
                index: None,
            },
        )
        .unwrap();
        let tb = p.tracks.last().unwrap().clone();
        let mut m = TrackMenu::open(&tb, 100.0, 100.0, bounds).with_folders(&p, false);
        assert!(m.colors());
        let main_h = m.at.h;
        let k = m
            .items
            .iter()
            .position(|i| *i == Item::MoveToFolder)
            .unwrap();
        let r = m.item_rect(k);
        assert_eq!(m.click(r.cx(), r.cy()), Out::Keep);
        assert!(!m.colors());
        assert!(m.at.h < main_h);
        assert_eq!(m.at.h, PAD * 2.0 + m.items.len() as f32 * ROW);
        // Nothing below the rows answers as a colour.
        let below = m.at.y + PAD + m.items.len() as f32 * ROW + 12.0;
        assert_eq!(m.pos_at(m.at.x + 20.0, below), None);
        // The keys step through the rows only.
        assert_eq!(m.key(&key(Key::Up)), Out::Keep);
        assert_eq!(m.hover, Some(Pos::Item(m.items.len() - 1)));
        assert_eq!(m.key(&key(Key::Down)), Out::Keep);
        assert_eq!(m.hover, Some(Pos::Item(0)));
        // BACK: the colours again.
        let b = m.item_rect(m.items.len() - 1);
        assert_eq!(m.click(b.cx(), b.cy()), Out::Keep);
        assert!(m.colors());
        assert_eq!(m.at.h, main_h);
    }

    /// 1.6.5 tracks: the menu of a picked track works on all of them.
    #[test]
    fn a_picked_tracks_menu_moves_colours_and_deletes_them_all() {
        use crate::ops::apply;
        let bounds = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut p = crate::model::Project::new("F");
        for n in ["A", "B", "C", "D"] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![],
                name: "GIT".into(),
                index: None,
            },
        )
        .unwrap();
        let f = p.tracks.last().unwrap().id;
        let picked = vec![ids[3], ids[1], ids[2]];
        let t = p.track(ids[1]).unwrap().clone();
        let m = TrackMenu::open(&t, 100.0, 100.0, bounds)
            .with_folders(&p, false)
            .with_picked(&p, &picked);
        assert_eq!(m.picked, vec![ids[1], ids[2], ids[3]]);
        assert_eq!(m.label_of(Item::Delete), "DELETE 3 TRACKS");
        assert!(m.items.contains(&Item::MoveToFolder));
        // INTO GIT: one step, in their order.
        let mut out = Vec::new();
        act(&t, &p, &picked, Pick::Item(Item::MoveInto(0, f)), &mut out);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1);
        assert!(ops[0].undoable());
        apply(&mut p, ops[0]).unwrap();
        let inside: Vec<u32> = p
            .tracks
            .iter()
            .filter(|t| t.x.parent == Some(f))
            .map(|t| t.id)
            .collect();
        assert_eq!(inside, vec![ids[1], ids[2], ids[3]]);
        // A colour for all three.
        let mut out = Vec::new();
        act(&t, &p, &picked, Pick::Color(4), &mut out);
        for o in &out {
            if let Action::Op(op) = o {
                apply(&mut p, op).unwrap();
            }
        }
        assert!(picked.iter().all(|id| p.track(*id).unwrap().color == 4));
        assert_ne!(p.track(ids[0]).unwrap().color, 4);
        // A track outside the picked ones: its own menu.
        let ta = p.track(ids[0]).unwrap().clone();
        let m = TrackMenu::open(&ta, 100.0, 100.0, bounds).with_picked(&p, &picked);
        assert!(m.picked.is_empty());
        // Delete all three.
        let mut out = Vec::new();
        act(&t, &p, &picked, Pick::Item(Item::Delete), &mut out);
        for o in &out {
            if let Action::Op(op) = o {
                apply(&mut p, op).unwrap();
            }
        }
        assert!(picked.iter().all(|id| p.track(*id).is_none()));
        assert!(p.track(ids[0]).is_some());
    }

    // 1.7.0 kit
    #[test]
    fn picked_nirusample_tracks_offer_make_kit() {
        use crate::ops::apply;
        let bounds = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut p = crate::model::Project::new("K");
        for (n, plugin) in [
            ("KICK", "nirusample"),
            ("SNARE", "nirusample"),
            ("PAD", "nirusynth"),
        ] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: n.into(),
                    plugin: Some(plugin.into()),
                    index: None,
                },
            )
            .unwrap();
        }
        for t in p.tracks.iter_mut().take(2) {
            let t = std::sync::Arc::make_mut(t);
            let s = t.instrument.as_mut().unwrap();
            s.state = format!("string.sample = \"/s/{}.wav\"\n[params]\n", t.name);
        }
        let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
        let t = p.track(ids[0]).unwrap().clone();
        let menu = |picked: &[u32]| {
            TrackMenu::open(&t, 100.0, 100.0, bounds)
                .with_folders(&p, false)
                .with_picked(&p, picked)
        };
        let m = menu(&ids);
        let at = m.items.iter().position(|i| *i == Item::MakeKit).unwrap();
        assert_eq!(m.items[at + 1], Item::NewFolder);
        assert_eq!(m.label_of(Item::MakeKit), "MAKE KIT FROM 2 TRACKS");
        if let Some(out) = std::env::var_os("NIRUDAW_SHOTS") {
            use niruaudio::gui::theme::builtin;
            let out = std::path::PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            let pal = Palette::from_theme(&builtin("niru-noir").expect("noir").theme());
            let mut pm = tiny_skia::Pixmap::new(600, 900).unwrap();
            let mut fonts = niruaudio::gui::canvas::Fonts::new();
            {
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, 600.0, 900.0), pal.chassis, 1.0);
                m.draw(&mut c, &pal);
            }
            pm.save_png(out.join("kit-track-menu.png")).unwrap();
        }
        // One NIRUSAMPLE track among the picked: no kit.
        assert!(!menu(&[ids[0], ids[2]]).items.contains(&Item::MakeKit));
        // Alone: no kit either.
        assert!(!TrackMenu::open(&t, 100.0, 100.0, bounds)
            .with_folders(&p, false)
            .items
            .contains(&Item::MakeKit));
        let mut out = Vec::new();
        act(&t, &p, &ids, Pick::Item(Item::MakeKit), &mut out);
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Send(ToEngine::MakeKit { tracks }) if *tracks == ids
        )));
    }

    #[test]
    fn the_folder_rows_move_tracks_between_folders_and_hide_them() {
        use crate::ops::apply;
        let bounds = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut p = crate::model::Project::new("F");
        for n in ["A", "B"] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let (a, b) = (p.tracks[0].id, p.tracks[1].id);
        // NEW FOLDER FROM SELECTED: A in a new folder.
        let t = p.tracks[0].clone();
        let m = TrackMenu::open(&t, 100.0, 100.0, bounds).with_folders(&p, false);
        assert!(m.items.contains(&Item::NewFolder) && m.items.contains(&Item::HideMenu));
        assert!(!m.items.contains(&Item::MoveToFolder), "no folder yet");
        let mut out = Vec::new();
        act(&t, &p, &[], Pick::Item(Item::NewFolder), &mut out);
        for o in &out {
            if let Action::Op(op) = o {
                apply(&mut p, op).unwrap();
            }
        }
        let f = p.tracks[0].id;
        assert!(p.tracks[0].x.folder);
        assert_eq!(p.folder_of(a), Some(f));
        // B's menu: MOVE TO FOLDER > INTO FOLDER.
        let tb = p.track(b).unwrap().clone();
        let mut m = TrackMenu::open(&tb, 100.0, 100.0, bounds).with_folders(&p, false);
        let k = m
            .items
            .iter()
            .position(|i| *i == Item::MoveToFolder)
            .unwrap();
        let r = m.item_rect(k);
        assert_eq!(m.click(r.cx(), r.cy()), Out::Keep);
        assert_eq!(m.items[0], Item::MoveInto(0, f));
        assert_eq!(m.label_of(m.items[0]), "INTO FOLDER");
        assert_eq!(*m.items.last().unwrap(), Item::Back);
        let r = m.item_rect(0);
        let Out::Pick(pick) = m.click(r.cx(), r.cy()) else {
            panic!("a pick")
        };
        let mut out = Vec::new();
        act(&tb, &p, &[], pick, &mut out);
        for o in &out {
            if let Action::Op(op) = o {
                apply(&mut p, op).unwrap();
            }
        }
        assert_eq!(p.folder_of(b), Some(f));
        // The folder's own rows; in Mix the strips' toggle.
        let tf = p.track(f).unwrap().clone();
        let m = TrackMenu::open(&tf, 100.0, 100.0, bounds).with_folders(&p, false);
        assert!(m.items.contains(&Item::FolderOpen(true)) && m.items.contains(&Item::Unfolder));
        let m = TrackMenu::open(&tf, 100.0, 100.0, bounds).with_folders(&p, true);
        assert!(m.items.contains(&Item::MixFolderOpen(true)));
        // HIDE > HIDE IN MIX.
        let tb = p.track(b).unwrap().clone();
        let mut m = TrackMenu::open(&tb, 100.0, 100.0, bounds).with_folders(&p, false);
        let k = m.items.iter().position(|i| *i == Item::HideMenu).unwrap();
        let r = m.item_rect(k);
        m.click(r.cx(), r.cy());
        assert_eq!(
            m.items,
            vec![Item::Hide(1), Item::Hide(2), Item::Hide(3), Item::Back]
        );
        let mut out = Vec::new();
        act(&tb, &p, &[], Pick::Item(Item::Hide(2)), &mut out);
        assert!(out.contains(&Action::Op(Op::SetTrack {
            id: b,
            field: TrackField::Hide(2)
        })));
        // UNFOLDER: back to a bus, A and B out of folders.
        let mut out = Vec::new();
        act(&tf, &p, &[], Pick::Item(Item::Unfolder), &mut out);
        for o in &out {
            if let Action::Op(op) = o {
                apply(&mut p, op).unwrap();
            }
        }
        assert!(!p.has_folders());
        assert_eq!(p.folder_of(a), None);
    }

    // 1.7.0 timing
    #[test]
    fn time_offset_steps_on_its_page_and_with_the_wheel() {
        let bounds = R::new(0.0, 0.0, 1280.0, 720.0);
        let mut t = track(true);
        t.x.time_offset_ms = 1.5;
        let p = crate::model::Project::new("x");
        let mut m = TrackMenu::open(&t, 100.0, 100.0, bounds);
        let k = m.items.iter().position(|i| *i == Item::TimeOffset).unwrap();
        assert_eq!(m.label_of(Item::TimeOffset), "TIME OFFSET  +1.5 MS  >");
        // The wheel on the row: 1 ms, Alt 0.1 ms; the menu stays.
        let r = m.item_rect(k);
        assert_eq!(
            m.wheel(r.cx(), r.cy(), 1.0, false),
            Out::Apply(Pick::Offset(25))
        );
        assert_eq!(
            m.wheel(r.cx(), r.cy(), -1.0, true),
            Out::Apply(Pick::Offset(24))
        );
        assert_eq!(m.label_of(Item::TimeOffset), "TIME OFFSET  +2.4 MS  >");
        // Elsewhere the wheel does nothing.
        let r0 = m.item_rect(0);
        assert_eq!(m.wheel(r0.cx(), r0.cy(), 1.0, false), Out::Keep);
        // Its page: the steps, NO OFFSET and BACK.
        m.click(r.cx(), r.cy());
        assert_eq!(
            m.items,
            vec![
                Item::TimeOffset,
                Item::OffsetStep(-10),
                Item::OffsetStep(-1),
                Item::OffsetStep(1),
                Item::OffsetStep(10),
                Item::OffsetZero,
                Item::Back
            ]
        );
        assert!(!m.colors());
        let at =
            |m: &TrackMenu, it: Item| m.item_rect(m.items.iter().position(|i| *i == it).unwrap());
        let r = at(&m, Item::OffsetStep(-10));
        assert_eq!(m.click(r.cx(), r.cy()), Out::Apply(Pick::Offset(14)));
        let r = at(&m, Item::OffsetZero);
        assert_eq!(m.click(r.cx(), r.cy()), Out::Apply(Pick::Offset(0)));
        assert_eq!(m.key(&key(Key::Right)), Out::Apply(Pick::Offset(10)));
        let mut alt = key(Key::Left);
        alt.alt = true;
        assert_eq!(m.key(&alt), Out::Apply(Pick::Offset(9)));
        // Kept in range.
        for _ in 0..200 {
            m.key(&key(Key::Right));
        }
        assert_eq!(m.offset, 1000);
        // What it does: one op, said on the status line.
        let mut out = Vec::new();
        act(&t, &p, &[], Pick::Offset(-12), &mut out);
        assert!(out.contains(&Action::Op(Op::SetTrack {
            id: 7,
            field: TrackField::TimeOffset(-1.2)
        })));
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Say(s) if s.contains("1.2 ms earlier"))));
        // The header's mark.
        assert_eq!(offset_mark(&t).as_deref(), Some("+1.5 MS"));
        t.x.time_offset_ms = 0.0;
        assert_eq!(offset_mark(&t), None);
        // A bus has no TIME OFFSET row.
        let bus = Track::new(8, "BUS", TrackKind::Bus);
        assert!(!TrackMenu::open(&bus, 10.0, 10.0, bounds)
            .items
            .contains(&Item::TimeOffset));
    }

    // 1.12.1 bass
    /// A NIRUBASS track's menu has BASS SOUND...: DI ONLY and the 20
    /// sounds on its own page (the one on the track marked); a sound
    /// becomes the whole channel in one undo step and the clips stay.
    #[test]
    fn a_bass_track_picks_its_whole_channel_sound_in_the_menu() {
        let mut p = crate::model::Project::new("t");
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "BASS".into(),
                plugin: Some(crate::bass::SLUG.into()),
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks[0].id;
        let mut c = (*track(true).clips[0]).clone();
        c.id = 0;
        crate::ops::apply(&mut p, &Op::AddClip { track: id, clip: c }).unwrap();
        let t = p.track(id).unwrap().clone();
        let bounds = R::new(0.0, 0.0, 1280.0, 720.0);
        let mut m = TrackMenu::open(&t, 10.0, 10.0, bounds);
        let i = m
            .items
            .iter()
            .position(|x| *x == Item::BassSounds)
            .expect("BASS SOUND...");
        assert_eq!(m.label_of(Item::BassSounds), "BASS SOUND...");
        assert_eq!(m.choose(Pos::Item(i)), Out::Keep);
        assert_eq!(m.items.len(), 22, "DI ONLY, 20 sounds, BACK");
        assert_eq!(m.label_of(Item::BassSound(0)), "DI ONLY  ·  ON");
        assert_eq!(m.label_of(Item::BassSound(1)), "FUNERAL WALL");
        assert!(m.at.bottom() <= bounds.bottom() && m.at.y >= bounds.y);
        assert_eq!(
            m.choose(Pos::Item(1)),
            Out::Pick(Pick::Item(Item::BassSound(1)))
        );
        let mut out = Vec::new();
        assert!(!act(&t, &p, &[], Pick::Item(Item::BassSound(1)), &mut out));
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step");
        crate::ops::apply(&mut p, ops[0]).unwrap();
        let t = p.track(id).unwrap().clone();
        assert_eq!(t.clips.len(), 1, "the MIDI clip stays");
        assert_eq!(t.x.bass_sound.as_ref().unwrap().name, "FUNERAL WALL");
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Say(s) if s.contains("FUNERAL WALL"))));
        let m = TrackMenu::open(&t, 10.0, 10.0, bounds);
        assert_eq!(m.label_of(Item::BassSound(1)), "FUNERAL WALL  ·  ON");
        // No BASS SOUND... on other instruments.
        assert!(!TrackMenu::open(&track(true), 10.0, 10.0, bounds)
            .items
            .contains(&Item::BassSounds));
    }

    // 1.17 tracks and drums
    #[test]
    fn rows_that_do_nothing_are_left_out_and_a_baked_track_asks_about_its_source() {
        use crate::drumkit::bake;
        let bounds = R::new(0.0, 0.0, 1280.0, 720.0);
        // Without clips: no DUPLICATE WITHOUT CLIPS, no RENDER / EXPORT.
        let m = TrackMenu::open(&track(false), 10.0, 10.0, bounds);
        assert!(!m.items.contains(&Item::DuplicateEmpty));
        assert!(!m.items.contains(&Item::RenderMenu));
        assert!(m.items.contains(&Item::Duplicate) && m.items.contains(&Item::Delete));
        let m = TrackMenu::open(&track(true), 10.0, 10.0, bounds);
        assert!(m.items.contains(&Item::DuplicateEmpty) && m.items.contains(&Item::RenderMenu));
        // A kit with notes: BAKE is its own; BAKE ALL DRUMS would do the
        // same and is left out.
        let (mut p, id) = crate::drumkit::outputs::tests::kit_project();
        let t = p.track(id).unwrap().clone();
        let m = TrackMenu::open(&t, 10.0, 10.0, bounds).with_drums(&p);
        assert!(m.items.contains(&Item::Bake));
        assert!(!m.items.contains(&Item::BakeAllDrums));
        // A second drum track: BAKE ALL DRUMS shows on both.
        crate::ops::apply(
            &mut p,
            &Op::DuplicateTrack {
                id,
                clips: true,
                index: None,
                states: Vec::new(),
            },
        )
        .unwrap();
        let t = p.track(id).unwrap().clone();
        let m = TrackMenu::open(&t, 10.0, 10.0, bounds).with_drums(&p);
        assert!(m.items.contains(&Item::BakeAllDrums), "{:?}", m.items);
        let mut out = Vec::new();
        act(&t, &p, &[], Pick::Item(Item::BakeAllDrums), &mut out);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Send(ToEngine::BakeDrums { fx: true }))));
        // Baked: DELETE on the audio track asks first.
        let rs = [bake::Render {
            track: id,
            file: "media/drums-baked.wav".into(),
            frames: 48000,
            start: 0.0,
        }];
        let op = bake::ops(&p, &rs, false).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        let aid = *bake::all_baked(&p).first().unwrap();
        let a = p.track(aid).unwrap().clone();
        let mut m = TrackMenu::open(&a, 10.0, 10.0, bounds).with_drums(&p);
        let d = m.items.iter().position(|i| *i == Item::Delete).unwrap();
        assert_eq!(m.choose(Pos::Item(d)), Out::Keep);
        assert_eq!(
            m.items,
            vec![Item::DeleteRestore, Item::DeleteKeepHidden, Item::Back]
        );
        assert!(m
            .label_of(Item::DeleteRestore)
            .starts_with("DELETE, RESTORE"));
        assert_eq!(m.hover, Some(Pos::Item(0)), "RESTORE is the default");
        assert_eq!(
            m.choose(Pos::Item(0)),
            Out::Pick(Pick::Item(Item::DeleteRestore))
        );
        let mut out = Vec::new();
        act(&a, &p, &[], Pick::Item(Item::DeleteRestore), &mut out);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|x| match x {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step");
        let mut q = p.clone();
        crate::ops::apply(&mut q, ops[0]).unwrap();
        assert!(q.track(aid).is_none());
        let src = q.track(id).unwrap();
        assert!(!src.mute && src.x.hide == 0, "the source plays and shows");
        // KEEP HIDDEN: only the baked track goes.
        let mut out = Vec::new();
        act(&a, &p, &[], Pick::Item(Item::DeleteKeepHidden), &mut out);
        assert!(out
            .iter()
            .any(|x| matches!(x, Action::Op(Op::RemoveTrack { id }) if *id == aid)));
        // UNBAKE ALL on a drum track when something is baked elsewhere.
        let other = p
            .tracks
            .iter()
            .find(|t| t.id != id && t.id != aid && bake::is_drums(&p, t))
            .unwrap()
            .clone();
        let m = TrackMenu::open(&other, 10.0, 10.0, bounds).with_drums(&p);
        assert!(m.items.contains(&Item::UnbakeAll), "{:?}", m.items);
    }
}
