//! 1.11.0 tools: every action NIRUDAW has, in one place, for the TOOLS
//! menu in the top bar (kinds that open as submenus) and the COMMANDS
//! palette (Ctrl+K: type to find any action and run it).
//!
//! Nothing here does the work: a command is a keymap action (run as its
//! default key, the same code the key runs), a panel, one of the frame's
//! few keyless things, or a row of the selected clip's or track's menu
//! (run by the Record view as if picked there). What does not apply now
//! is greyed with the reason (`why_not`).
use super::app::PanelKind;
use super::clipmenu::ClipAct;
use super::keymap::{self, Keymap, Scope};
use super::menu::Row;
use super::trackmenu::Item;
use super::view::{Ctx, ViewId};
use crate::model::TrackKind;

/// What a command runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// A keymap action: its default key is pressed for it (in its view).
    Key(&'static str),
    /// A panel.
    Open(PanelKind),
    /// One of the frame's things without a key.
    App(AppCmd),
    /// A row of the selected clip's menu (Record).
    Clip(ClipAct),
    /// A row of the selected track's menu (Record).
    Track(Item),
}

/// The frame's things that have no key of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCmd {
    /// The CLICK menu (level, sound, subdivision), as a right click on
    /// the click button.
    ClickMenu,
    /// Type the tempo, or the meter, at the play position (the LCD's
    /// fields).
    Tempo,
    Meter,
    /// Settings on its I/O page.
    IoSettings,
    // 1.11.0 merge: the other 1.11.0 features in TOOLS and COMMANDS.
    /// SAVE PROJECT AS TEMPLATE...: the PROJECT panel with the template's
    /// name field in focus.
    SaveTemplate,
    /// RAISE BUFFER: the CPU popover's advice for this device.
    RaiseBuffer,
    /// 1.17 rate: FIX RATE, the sound card to the project's sample rate.
    FixRate,
    /// The CPU popover pinned (load, xruns, the buffer advice).
    CpuBuffer,
    /// The Export panel on a RANGE, or a QUICK MASTER bundle run.
    Export(ExportAt),
    // 1.12.0 auto
    /// ADD LANE FOR LAST TOUCHED: a lane for the plugin parameter moved
    /// last.
    LaneLastTouched,
    // 1.17 drums
    /// BAKE ALL DRUMS and UNBAKE ALL: every drum track of the project.
    BakeAllDrums,
    UnbakeAll,
    // 1.17 mix
    /// GAIN STAGE: each channel's trim for about -18 dBFS on average.
    GainStage,
    /// EXPORT ALL MIX VERSIONS...: the Export panel on ALL MIX VERSIONS.
    ExportVersions,
    // 1.19 editx
    /// An action chain (by its place in the list).
    Chain(u16),
    /// A note: NOTES on its tab (0 project, 1 track, 2 clip) with the
    /// track or clip selected.
    Note(u8, u32),
    // 1.20 free time
    /// FREE TIME RECORDING on or off (the selected track guides).
    FreeTime,
}

/// What an export row of TOOLS opens the Export panel on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportAt {
    /// RANGE: SELECTION (the time selection or the selected clips).
    Selection,
    /// RANGE: SONGS (a file per song).
    Songs,
    /// RANGE: PARTS (a file per part).
    Parts,
    /// A QUICK MASTER bundle, run on the panel's RANGE.
    Bundle(crate::ipc::Bundle),
}

/// A stable name for a command (the recently used list keeps these).
pub fn run_id(r: &Run) -> String {
    match r {
        Run::Key(id) => format!("key:{id}"),
        Run::Open(k) => format!("open:{k:?}"),
        Run::App(a) => format!("app:{a:?}"),
        Run::Clip(a) => format!("clip:{a:?}"),
        Run::Track(i) => format!("track:{i:?}"),
    }
}

/// What the frame knows besides the view context: whether undo and redo
/// have something.
pub struct Here<'a> {
    pub ctx: &'a Ctx<'a>,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// A row of the TOOLS layout.
enum T {
    /// A keymap action with its menu label.
    K(&'static str, &'static str),
    Sep,
    /// A panel.
    P(&'static str, PanelKind),
    /// A keyless frame thing.
    A(&'static str, AppCmd),
    /// A submenu of these rows.
    Sub(&'static str, Vec<T>),
    /// SELECTED CLIP: the selected clip's own menu.
    ClipMenu,
    /// PROCESS SELECTED CLIP: the PROCESS tools of the selected clip.
    Process,
    /// SELECTED TRACK: the selected track's own menu.
    TrackMenu,
    /// 1.11.0 merge: COMPS: the named comps of the selected clip.
    Comps,
}

use T::*;

/// The TOOLS menu: its kinds, in order, and what each holds.
fn layout() -> Vec<(&'static str, Vec<T>)> {
    vec![
        (
            "EDIT",
            vec![
                K("undo", "UNDO"),
                K("redo", "REDO"),
                K("undo_history", "UNDO HISTORY..."),
                Sep,
                K("cut", "CUT"),
                K("copy", "COPY"),
                K("paste", "PASTE"),
                K("paste_over", "PASTE OVER"),
                K("duplicate", "DUPLICATE"),
                K("delete", "DELETE"),
                K("select_all", "SELECT ALL CLIPS"),
                Sep,
                K("split", "SPLIT"),
                K("join", "JOIN MIDI CLIPS"),
                K("glue", "GLUE CLIPS"),
                K("silence", "SILENCE THE RANGE"),
                K("rename_clip", "RENAME CLIP"),
                Sub(
                    "NUDGE",
                    vec![
                        K("nudge_left", "LEFT BY THE GRID"),
                        K("nudge_right", "RIGHT BY THE GRID"),
                        K("nudge_fine_left", "LEFT 10 MS"),
                        K("nudge_fine_right", "RIGHT 10 MS"),
                    ],
                ),
                K("group_edit", "GROUP EDITING"),
                Sep,
                K("context_menu", "MENU OF THE SELECTION"),
                ClipMenu,
            ],
        ),
        (
            "RECORD",
            vec![
                K("record", "RECORD"),
                K("record_toggle", "RECORD / STOP RECORDING"),
                K("record_keep", "KEEP, RECORD AGAIN ON TOP"),
                K("stop_keep", "STOP, KEEP THE TAKE"),
                Sep,
                K("rec_mode", "RECORD MODE"),
                // 1.20 free time
                A(
                    "FREE TIME RECORDING (NO CLICK, TEMPO FROM THE TAKE)",
                    AppCmd::FreeTime,
                ),
                Sub(
                    "PUNCH",
                    vec![
                        K("punch_in", "PUNCH IN HERE"),
                        K("punch_out", "PUNCH OUT HERE"),
                        K("punch_clear", "REMOVE THE PUNCH RANGE"),
                        K("rehearse", "REHEARSE THE PUNCH"),
                    ],
                ),
                Sep,
                K("arm", "ARM THE SELECTED TRACK"),
                K("disarm_all", "DISARM EVERY TRACK"),
                K("monitor", "INPUT MONITORING"),
                K("low_latency", "LOW LATENCY"),
                A("RAISE BUFFER FOR THIS DEVICE", AppCmd::RaiseBuffer),
                A(
                    "FIX RATE (SOUND CARD TO THE PROJECT'S RATE)",
                    AppCmd::FixRate,
                ),
                A("CPU, DROPOUTS AND BUFFER...", AppCmd::CpuBuffer),
                K("soundcheck", "SOUNDCHECK..."),
                Sep,
                K("click", "CLICK"),
                A("CLICK SETTINGS...", AppCmd::ClickMenu),
                K("count_in", "COUNT-IN"),
                K("pre_roll", "PRE-ROLL"),
                Sep,
                K("capture", "CAPTURE THE MIDI JUST PLAYED"),
                K("capture_audio", "CAPTURE THE AUDIO JUST PLAYED"),
                Sep,
                K("next_take", "NEXT TAKE"),
                K("comp_lanes", "COMP LANES"),
                K("cycle_comp", "NEXT COMP"),
                Comps,
                K("next_clip_mark", "NEXT CLIP MARK"),
                K("prev_clip_mark", "PREVIOUS CLIP MARK"),
                K("good_marker", "GOOD MOMENT HERE"),
                K("moments", "GOOD MOMENTS..."),
            ],
        ),
        (
            "TIME AND TEMPO",
            vec![
                K("go_to", "GO TO..."),
                K("to_start", "TO THE START"),
                K("to_end", "TO THE END"),
                K("bar_back", "BACK A BAR"),
                K("bar_on", "ON A BAR"),
                Sep,
                K("loop", "LOOP"),
                A("TEMPO...", AppCmd::Tempo),
                A("METER...", AppCmd::Meter),
                Sep,
                K("snap_mode", "SNAP: GRID, BAR, FREE"),
                K("grid_adaptive", "GRID: ADAPTIVE"),
                K("grid_feel", "GRID: STRAIGHT, TRIPLET, DOTTED"),
                Sep,
                K("insert_bars", "INSERT BARS"),
                K("delete_bars", "DELETE BARS"),
                K("copy_bars", "COPY THE PART AFTER ITSELF"),
            ],
        ),
        (
            "AUDIO",
            vec![
                Process,
                K("clip_fx", "CLIP EFFECTS..."),
                // 1.13.0 trigger
                K("trigger", "TRIGGER..."),
                Sep,
                K("samples", "SAMPLES..."),
                K("ref_ab", "REFERENCE A/B"),
                K("ref_next", "NEXT REFERENCE"),
                K("ref_compare", "COMPARE WITH THE REFERENCE..."),
                Sep,
                P("DISK AND MEDIA...", PanelKind::Disk),
            ],
        ),
        (
            "MIDI",
            vec![
                K("new_midi_clip", "NEW MIDI CLIP"),
                K("join", "JOIN MIDI CLIPS"),
                K("capture", "CAPTURE THE MIDI JUST PLAYED"),
                Sep,
                Sub(
                    "NOTES (EDIT)",
                    vec![
                        K("quantize", "QUANTIZE"),
                        K("quantize_strip", "QUANTIZE STRIP"),
                        K("humanize", "HUMANIZE"),
                        K("legato", "LEGATO"),
                        K("mute_notes", "MUTE OR UNMUTE NOTES"),
                        K("e_invert", "INVERT THE SELECTION"),
                        K("inspector", "NOTE INSPECTOR"),
                        Sep,
                        K("triplet", "TRIPLET GRID"),
                        K("scale_lock", "LOCK TO THE SCALE"),
                        K("scale_view", "ONLY THE SCALE'S ROWS"),
                        K("vel_colors", "VELOCITY COLOURS"),
                    ],
                ),
                Sub(
                    "INPUT (EDIT)",
                    vec![
                        K("draw", "DRAW MODE"),
                        K("drum_hits", "DRUM HITS OR NOTES"),
                        K("drummer", "DRUMMER (GROOVES, FILLS, PHRASES)"),
                        K("limb_check", "DRUMMER: LIMB CHECK ON OR OFF"),
                        K("audition", "HEAR NOTES"),
                        K("step_input", "STEP INPUT"),
                        K("step_rest", "STEP INPUT: A REST"),
                    ],
                ),
                Sub(
                    "GENERATE (EDIT)",
                    vec![
                        K("generate", "GENERATE"),
                        K("generate_new", "GENERATE WITH A NEW SEED"),
                        K("generate_strip", "GENERATE STRIP"),
                    ],
                ),
                // 1.12.0 bass-follow
                K("bass_follow", "BASS FOLLOW..."),
                Sep,
                K("plugin_open", "INSTRUMENT WINDOW"),
                K("preset_prev", "PREVIOUS PRESET"),
                K("preset_next", "NEXT PRESET"),
                K("vary_preset", "VARY THE PRESET"),
                Sep,
                K("panic", "PANIC: ALL NOTES OFF"),
            ],
        ),
        (
            "TRACKS",
            vec![
                K("new_track", "NEW TRACK..."),
                K("new_bus", "NEW BUS"),
                K("new_folder", "NEW FOLDER"),
                K("duplicate_track", "DUPLICATE TRACK"),
                P(
                    "NEW TRACK FROM A STRIP...",
                    PanelKind::Strips {
                        track: None,
                        save: false,
                    },
                ),
                Sep,
                TrackMenu,
                // 1.17 drums
                A("BAKE ALL DRUMS", AppCmd::BakeAllDrums),
                A("UNBAKE ALL", AppCmd::UnbakeAll),
                K("fx_panel", "FX PANEL"),
                K("modulators", "MODULATORS..."),
                Sep,
                K("hide_track", "HIDE THE SELECTED TRACK"),
                K("show_all", "SHOW EVERY TRACK"),
                K("tracks_panel", "TRACKS..."),
                K("feel", "FEEL..."),
                Sep,
                K("mute", "MUTE"),
                K("solo", "SOLO"),
                K("unmute_all", "UNMUTE EVERY TRACK"),
                K("unsolo_all", "UNSOLO EVERY TRACK"),
            ],
        ),
        (
            "MIX",
            vec![
                K("view_mix", "MIX VIEW"),
                K("cue_view", "NEXT CUE MIX"),
                Sub(
                    "MONITOR",
                    vec![
                        K("monitor_mono", "MONO"),
                        K("monitor_dim", "DIM"),
                        K("monitor_mute", "SPEAKERS OFF"),
                        K("monitor_phone", "PHONE CHECK"),
                        K("listen_next", "LISTEN: NEXT MODE"),
                        K("listen_off", "LISTEN OFF"),
                        K("speakers_a", "SPEAKERS A"),
                        K("speakers_b", "SPEAKERS B"),
                        K("speakers_c", "SPEAKERS C"),
                    ],
                ),
                K("ref_ab", "REFERENCE A/B"),
                P("MASTER PRESETS...", PanelKind::MasterPresets),
                // 1.17 mix
                A("GAIN STAGE (TRIMS FOR -18 DBFS)", AppCmd::GainStage),
                A("EXPORT ALL MIX VERSIONS...", AppCmd::ExportVersions),
                Sep,
                // 1.12.0 auto
                Sub(
                    "AUTOMATION",
                    vec![
                        K("auto_lanes", "SHOW / HIDE AUTOMATION"),
                        K("auto_show_all", "SHOW ALL AUTOMATION"),
                        K("auto_hide_all", "HIDE ALL AUTOMATION"),
                        A("ADD LANE FOR LAST TOUCHED", AppCmd::LaneLastTouched),
                    ],
                ),
                Sep,
                K("unsolo_all", "UNSOLO EVERY TRACK"),
                K("unmute_all", "UNMUTE EVERY TRACK"),
                Sep,
                K("export", "EXPORT..."),
                Sub("QUICK MASTER", quick_master()),
            ],
        ),
        (
            "PROJECT",
            vec![
                K("save", "SAVE"),
                K("projects", "PROJECTS..."),
                K("versions", "VERSIONS..."),
                A("SAVE PROJECT AS TEMPLATE...", AppCmd::SaveTemplate),
                Sep,
                Sub(
                    "EXPORT",
                    vec![
                        K("export", "EXPORT..."),
                        A("EXPORT SELECTION...", AppCmd::Export(ExportAt::Selection)),
                        A("EXPORT SONGS...", AppCmd::Export(ExportAt::Songs)),
                        A("EXPORT PARTS...", AppCmd::Export(ExportAt::Parts)),
                        Sep,
                        Sub("QUICK MASTER", quick_master()),
                    ],
                ),
                P("DISK AND MEDIA...", PanelKind::Disk),
                Sep,
                A("AUDIO DEVICE AND I/O...", AppCmd::IoSettings),
                A("RAISE BUFFER FOR THIS DEVICE", AppCmd::RaiseBuffer),
                A(
                    "FIX RATE (SOUND CARD TO THE PROJECT'S RATE)",
                    AppCmd::FixRate,
                ),
                P("SETTINGS...", PanelKind::Settings),
                Sep,
                K("show_mode", "SHOW MODE"),
                K("assist", "ASSIST..."),
                Sep,
                // 1.12.1 quit
                K("quit", "QUIT"),
            ],
        ),
        (
            "VIEW",
            vec![
                K("view_record", "RECORD"),
                K("view_edit", "EDIT"),
                K("view_mix", "MIX"),
                K("view_live", "LIVE"),
                K("detach", "THIS VIEW IN ITS OWN WINDOW"),
                Sep,
                K("zoom_in", "ZOOM IN"),
                K("zoom_out", "ZOOM OUT"),
                K("fit", "FIT THE SONG"),
                K("zoom_selection", "ZOOM TO THE SELECTION"),
                Sep,
                K("tracks_taller", "TRACKS TALLER"),
                K("tracks_shorter", "TRACKS SHORTER"),
                K("fit_tracks", "FIT EVERY TRACK"),
                K("focus_tracks", "FOCUS THE SELECTED TRACKS"),
                Sub(
                    "TRACK SIZES",
                    vec![
                        K("sizes_bigger", "ALL ONE SIZE BIGGER"),
                        K("sizes_smaller", "ALL ONE SIZE SMALLER"),
                        K("size_selected_bigger", "SELECTED ONE SIZE BIGGER"),
                        K("size_selected_smaller", "SELECTED ONE SIZE SMALLER"),
                    ],
                ),
                Sub(
                    "SAVED VIEWS",
                    vec![
                        K("view_1", "VIEW 1"),
                        K("view_2", "VIEW 2"),
                        K("view_3", "VIEW 3"),
                        K("view_4", "VIEW 4"),
                        Sep,
                        K("save_view_1", "SAVE VIEW 1"),
                        K("save_view_2", "SAVE VIEW 2"),
                        K("save_view_3", "SAVE VIEW 3"),
                        K("save_view_4", "SAVE VIEW 4"),
                    ],
                ),
                Sep,
                K("time_row", "TIME ROW"),
                K("follow", "FOLLOW THE PLAYHEAD"),
                Sep,
                // 1.12.0 auto
                K("auto_lanes", "SHOW / HIDE AUTOMATION"),
                K("auto_show_all", "SHOW ALL AUTOMATION"),
                K("auto_hide_all", "HIDE ALL AUTOMATION"),
                Sep,
                K("palette", "COMMANDS..."),
                K("keys", "EVERY KEY"),
            ],
        ),
        (
            "LIVE",
            vec![
                K("view_live", "LIVE VIEW"),
                K("setlist", "SETLIST"),
                K("next_song", "NEXT SONG"),
                K("prev_song", "PREVIOUS SONG"),
                K("next_part", "NEXT PART"),
                K("prev_part", "PREVIOUS PART"),
                K("go_now", "TO THE NEXT PART NOW"),
                K("hold", "HOLD THE PART"),
                Sep,
                K("live_record", "LIVE RECORDING"),
                K("lyrics_prompter", "LYRICS PROMPTER"),
                K("stage_big", "BIG STAGE VIEW"),
                K("live_good", "GOOD MOMENT"),
                Sep,
                K("show_mode", "SHOW MODE"),
            ],
        ),
    ]
}

/// The QUICK MASTER bundles (one click, a folder of files; 1.19 export:
/// the deliverables, MP3 320, VINYL, TAPE and ALL).
fn quick_master() -> Vec<T> {
    use crate::ipc::Bundle as B;
    [
        ("QUICK MASTER: BANDCAMP", B::Bandcamp),
        ("QUICK MASTER: STREAMING", B::Streaming),
        ("QUICK MASTER: MP3 320", B::Demo),
        ("QUICK MASTER: CD", B::Cd),
        ("QUICK MASTER: VINYL", B::Vinyl),
        ("QUICK MASTER: TAPE", B::Tape),
        ("QUICK MASTER: ALL DELIVERABLES", B::All),
    ]
    .into_iter()
    .map(|(n, b)| A(n, AppCmd::Export(ExportAt::Bundle(b))))
    .collect()
}

/// The kinds of the TOOLS menu, in order.
pub fn kinds() -> Vec<&'static str> {
    layout().into_iter().map(|(k, _)| k).collect()
}

/// The key shown beside a keymap action ("" without one).
fn key_of(keys: &Keymap, id: &str) -> String {
    let l = keys.label(id);
    if l == "no key" {
        String::new()
    } else {
        l
    }
}

/// Whether a keymap action's state is on now (a tick in the menu).
pub fn ticked(id: &str, ctx: &Ctx) -> bool {
    match id {
        "low_latency" => ctx.status.low_latency,
        "click" => ctx.project.click.on,
        "pre_roll" => ctx.project.click.pre_roll,
        "loop" => ctx.project.looping.on,
        "time_row" => ctx.ui.time_row,
        "follow" => ctx.ui.follow,
        "show_mode" => ctx.status.show,
        "group_edit" => {
            ctx.project.tracks.iter().any(|t| t.x.group.is_some()) && !ctx.status.groups_off
        }
        _ => false,
    }
}

/// The selected clip of Record (the first one).
fn sel_clip<'a>(ctx: &'a Ctx) -> Option<&'a crate::model::Clip> {
    ctx.ui
        .clips
        .iter()
        .find_map(|id| ctx.project.find_clip(*id))
        .map(|(_, c)| &**c)
}

fn sel_track<'a>(ctx: &'a Ctx) -> Option<&'a crate::model::Track> {
    ctx.ui
        .track
        .and_then(|id| ctx.project.track(id))
        .map(|t| &**t)
}

/// The Edit view's actions that need notes (a MIDI clip there).
const NOTES_ONLY: &[&str] = &[
    "drum_hits",
    "drummer",
    "limb_check",
    "next_note",
    "quantize",
    "quantize_strip",
    "humanize",
    "legato",
    "triplet",
    "scale_lock",
    "mute_notes",
    "inspector",
    "scale_view",
    "vel_colors",
    "audition",
    "step_input",
    "step_rest",
    "generate",
    "generate_new",
    "generate_strip",
    "e_invert",
];

/// Why a command cannot run now (None: it can).
pub fn why_not(r: &Run, h: &Here) -> Option<String> {
    let ctx = h.ctx;
    match r {
        Run::Key(id) => key_why_not(id, h),
        Run::Open(_) => None,
        Run::App(a) => app_why_not(*a, h),
        Run::Clip(ClipAct::Comp(_)) => sel_clip(ctx)
            .is_none_or(|c| c.takes() < 2)
            .then(|| COMPS_FIRST.to_string()),
        Run::Clip(_) => sel_clip(ctx)
            .is_none()
            .then(|| "Select a clip in Record first".to_string()),
        Run::Track(_) => sel_track(ctx)
            .is_none()
            .then(|| "Select a track first".to_string()),
    }
}

/// What the COMPS rows say with no clip with takes selected.
const COMPS_FIRST: &str = "Select a clip with takes in Record first";

fn app_why_not(a: AppCmd, h: &Here) -> Option<String> {
    let ctx = h.ctx;
    let say = |s: &str| Some(s.to_string());
    match a {
        AppCmd::RaiseBuffer if ctx.status.raise_buffer == 0 => {
            say("No buffer advice now: it comes after dropouts from the device")
        }
        AppCmd::FixRate if ctx.status.rate_off == 0 => {
            say("The sound card runs at the project's rate")
        }
        AppCmd::Export(ExportAt::Songs) if ctx.project.songs.is_empty() => {
            say("No songs: mark them in Record's SONG row first")
        }
        AppCmd::Export(ExportAt::Parts) if ctx.project.parts.is_empty() => {
            say("No parts: double-click Record's parts lane first")
        }
        AppCmd::Export(ExportAt::Bundle(b)) if b.needs_mp3() && !crate::mp3::available() => {
            say(crate::mp3::MISSING_HINT)
        }
        // 1.17 drums
        AppCmd::BakeAllDrums if crate::drumkit::bake::drum_targets(ctx.project).is_empty() => {
            say("No drum track to bake: a NIRUDRUMS track with notes")
        }
        AppCmd::UnbakeAll if crate::drumkit::bake::all_baked(ctx.project).is_empty() => {
            say("Nothing is baked")
        }
        // 1.17 mix
        AppCmd::ExportVersions if crate::mixversions::of(ctx.project).versions.is_empty() => {
            say("No mix versions yet: store one with A, B or C in the Mix header")
        }
        _ => None,
    }
}

fn key_why_not(id: &str, h: &Here) -> Option<String> {
    let ctx = h.ctx;
    let d = keymap::find(id)?;
    // Show mode refuses what deletes, adds tracks, opens or undoes.
    if ctx.status.show {
        if let Some(k) = Keymap::press(id) {
            if let Some(what) = super::app::show_locked_key(&k) {
                return Some(format!("Show mode locks {what} (Ctrl+Shift+L unlocks)"));
            }
        }
    }
    let track = sel_track(ctx);
    let clips = ctx
        .ui
        .clips
        .iter()
        .filter(|id| ctx.project.find_clip(**id).is_some())
        .count();
    let say = |s: &str| Some(s.to_string());
    match id {
        "undo" if !h.can_undo => return say("Nothing to undo"),
        "redo" if !h.can_redo => return say("Nothing to redo"),
        "arm" | "monitor"
            if track.is_none_or(|t| matches!(t.kind, TrackKind::Bus | TrackKind::Vca)) =>
        {
            return say("Select an audio or instrument track first")
        }
        "mute" | "solo" | "fx_panel" | "duplicate_track" | "hide_track" | "comp_lanes"
        | "auto_lanes"
            if track.is_none() =>
        {
            return say("Select a track first")
        }
        "plugin_open" | "vary_preset"
            if track.is_none_or(|t| t.instrument.is_none() && t.fx.is_empty()) =>
        {
            return say("Select a track with a plugin first")
        }
        // 1.12.0 bass-follow
        "bass_follow"
            if crate::bassfollow::source::target_of(ctx.project, ctx.ui.track).is_none() =>
        {
            return say("Make an instrument track (NIRUBASS) for the bass first")
        }
        // 1.13.0 trigger
        "trigger"
            if crate::trigger::tracks_of(ctx.project, &ctx.ui.picked(), &ctx.ui.clips)
                .is_empty() =>
        {
            return say("Select an audio track with drums or percussion first")
        }
        "preset_prev" | "preset_next" | "new_midi_clip"
            if track.is_none_or(|t| t.kind != TrackKind::Instrument) =>
        {
            return say("Select an instrument track first")
        }
        "cycle_comp" if sel_clip(ctx).is_none_or(|c| crate::comps::count(c) < 2) => {
            return say("Select a clip with two comps or more first")
        }
        "edit_clip" | "rename_clip" | "clip_fx" | "nudge_left" | "nudge_right"
        | "nudge_fine_left" | "nudge_fine_right"
            if clips == 0 =>
        {
            return say("Select a clip in Record first")
        }
        "glue" | "join" if clips < 2 => return say("Select two clips or more first"),
        "context_menu" if clips == 0 && track.is_none() => {
            return say("Select a clip or a track first")
        }
        "ref_ab" | "ref_next" | "ref_compare" if ctx.status.reference.is_none() => {
            return say("No reference: drop a song file on Mix first")
        }
        "show_all" if ctx.project.hidden_count() == 0 => return say("No track is hidden"),
        "group_edit" if !ctx.project.tracks.iter().any(|t| t.x.group.is_some()) => {
            return say("No edit groups (right-click a track header to group tracks)")
        }
        // 1.12.0 auto
        "auto_show_all"
            if !ctx
                .project
                .tracks
                .iter()
                .any(|t| super::autolanes::has_automation(t)) =>
        {
            return say("No track has automation yet (a track's lanes button, + LANE)")
        }
        "auto_hide_all" if !ctx.project.tracks.iter().any(|t| t.x.auto_open) => {
            return say("No automation lanes are open")
        }
        "unsolo_all" if !ctx.project.tracks.iter().any(|t| t.solo) => {
            return say("No track is soloed")
        }
        "unmute_all" if !ctx.project.tracks.iter().any(|t| t.mute) => {
            return say("No track is muted")
        }
        "disarm_all" if !ctx.project.tracks.iter().any(|t| t.arm) => {
            return say("No track is armed")
        }
        _ => {}
    }
    if d.scope == Scope::View(ViewId::Edit) {
        let Some((_, c)) = ctx.ui.edit_clip.and_then(|id| ctx.project.find_clip(id)) else {
            return say("Open a clip in Edit first (Enter on a clip)");
        };
        if !c.is_midi() && NOTES_ONLY.contains(&id) {
            return say("The clip in Edit is audio: this is for notes");
        }
    }
    None
}

/// A TOOLS row for a command: greyed (its key still shown) when it
/// cannot run now.
fn row(label: &str, key: String, run: Run, tick: bool, h: &Here) -> Row<Run> {
    let on = why_not(&run, h).is_none();
    Row::when(label.to_string(), on, run).key(key).ticked(tick)
}

/// `rows` with every act made a command by `f`.
pub fn map_rows<A, B>(rows: Vec<Row<A>>, f: &impl Fn(A) -> B) -> Vec<Row<B>> {
    rows.into_iter()
        .map(|r| match r {
            Row::Item {
                label,
                key,
                act,
                tick,
            } => Row::Item {
                label,
                key,
                act: act.map(f),
                tick,
            },
            Row::Sep => Row::Sep,
            Row::Sub { label, rows } => Row::Sub {
                label,
                rows: map_rows(rows, f),
            },
            Row::Chips { label, chips, on } => Row::Chips {
                label,
                chips: chips.into_iter().map(|(n, a)| (n, f(a))).collect(),
                on,
            },
            Row::Swatches { acts, on } => Row::Swatches {
                acts: acts.into_iter().map(f).collect(),
                on,
            },
        })
        .collect()
}

/// The selected track's menu rows (as the right click on its header in
/// Record shows them, without the colours).
pub fn track_items(t: &crate::model::Track, ctx: &Ctx) -> Vec<Item> {
    let bounds = niruaudio::gui::canvas::R::new(0.0, 0.0, 800.0, 2000.0);
    super::trackmenu::TrackMenu::open(t, 0.0, 0.0, bounds)
        .with_quick(t, false)
        .with_groups(ctx.project, ctx.status.groups_off)
        .with_vcas(ctx.project)
        .with_drums(ctx.project)
        .with_folders(ctx.project, false)
        .with_sizes()
        .with_picked(ctx.project, &ctx.ui.picked())
        .items
        .into_iter()
        .filter(|i| *i != Item::Back)
        .collect()
}

fn dynamic(t: &T, h: &Here) -> Option<Row<Run>> {
    let ctx = h.ctx;
    Some(match t {
        ClipMenu => match sel_clip(ctx) {
            Some(c) => Row::sub(
                "SELECTED CLIP",
                map_rows(super::clipmenu::rows(c, ctx), &Run::Clip),
            ),
            None => Row::off("SELECTED CLIP (SELECT ONE IN RECORD)"),
        },
        Process => {
            let rows = sel_clip(ctx)
                .map(|c| super::cliptools::rows(c, ctx, ClipAct::Tool))
                .unwrap_or_default();
            if rows.is_empty() {
                Row::off("PROCESS SELECTED CLIP (SELECT AN AUDIO CLIP)")
            } else {
                Row::sub("PROCESS SELECTED CLIP", map_rows(rows, &Run::Clip))
            }
        }
        TrackMenu => match sel_track(ctx) {
            Some(tr) => Row::sub(
                "SELECTED TRACK",
                track_items(tr, ctx)
                    .into_iter()
                    .map(|i| Row::item(i.label(), Run::Track(i)))
                    .collect(),
            ),
            None => Row::off("SELECTED TRACK (SELECT ONE FIRST)"),
        },
        Comps => match sel_clip(ctx).filter(|c| c.takes() > 1) {
            Some(c) => {
                let key = key_of(&ctx.ui.keys, "cycle_comp");
                let rows = super::comps_ui::rows(c, None, &key);
                Row::sub("COMPS", map_rows(rows, &Run::Clip))
            }
            None => Row::off("COMPS (SELECT A CLIP WITH TAKES)"),
        },
        _ => return None,
    })
}

fn rows_of(list: &[T], h: &Here) -> Vec<Row<Run>> {
    let keys = &h.ctx.ui.keys;
    list.iter()
        .map(|t| match t {
            K(id, label) => row(label, key_of(keys, id), Run::Key(id), ticked(id, h.ctx), h),
            Sep => Row::Sep,
            P(label, k) => row(label, String::new(), Run::Open(k.clone()), false, h),
            A(label, a) => row(label, String::new(), Run::App(*a), false, h),
            Sub(label, rows) => Row::sub(*label, rows_of(rows, h)),
            other => dynamic(other, h).unwrap_or(Row::Sep),
        })
        .collect()
}

/// The TOOLS menu's rows: a submenu per kind.
pub fn tools_rows(h: &Here) -> Vec<Row<Run>> {
    layout()
        .iter()
        .map(|(kind, list)| Row::sub(*kind, rows_of(list, h)))
        .collect()
}

/// One command of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Cmd {
    /// `run_id` of `run`.
    pub id: String,
    /// The kind it is under ("EDIT", "RECORD" ...) and its path below
    /// that ("SELECTED CLIP > PROCESS").
    pub kind: String,
    pub label: String,
    /// More words it is found by (the keymap's sentence).
    pub words: String,
    pub key: String,
    pub run: Run,
    /// Why it cannot run now.
    pub off: Option<String>,
}

/// The rows of a menu flattened into commands, the submenus' names as
/// the path.
fn flatten(rows: &[Row<Run>], kind: &str, path: &str, h: &Here, out: &mut Vec<Cmd>) {
    for r in rows {
        match r {
            Row::Item {
                label,
                key,
                act: Some(run),
                ..
            } => push(out, kind, path, label, key, run.clone(), h),
            Row::Sub { label, rows } => {
                let p = if path.is_empty() {
                    label.clone()
                } else {
                    format!("{path} > {label}")
                };
                flatten(rows, kind, &p, h, out);
            }
            Row::Chips { label, chips, .. } => {
                for (n, run) in chips {
                    push(out, kind, path, &format!("{label} {n}"), "", run.clone(), h);
                }
            }
            _ => {}
        }
    }
}

fn push(out: &mut Vec<Cmd>, kind: &str, path: &str, label: &str, key: &str, run: Run, h: &Here) {
    let id = run_id(&run);
    if out.iter().any(|c| c.id == id) {
        return;
    }
    let words = match &run {
        Run::Key(k) => keymap::find(k)
            .map(|d| d.label.to_string())
            .unwrap_or_default(),
        _ => String::new(),
    };
    let off = why_not(&run, h);
    out.push(Cmd {
        id,
        kind: if path.is_empty() {
            kind.to_string()
        } else {
            format!("{kind} > {path}")
        },
        label: label.to_string(),
        words,
        key: key.to_string(),
        run,
        off,
    });
}

/// Every command there is now: the TOOLS menu's (greyed ones too, with
/// the reason), the selected clip's and track's menus, and every keymap
/// action that TOOLS does not hold (under its view's name).
pub fn all(h: &Here) -> Vec<Cmd> {
    let mut out = Vec::new();
    let keys = &h.ctx.ui.keys;
    for (kind, list) in layout() {
        let rows = rows_of(&list, h);
        flatten(&rows, kind, "", h, &mut out);
        // Greyed rows are commands too (they say why).
        greyed(&list, kind, "", h, &mut out);
    }
    templates(h, &mut out);
    for d in keymap::ACTIONS {
        let label = d.label.to_uppercase();
        push(
            &mut out,
            d.scope.name(),
            "",
            &label,
            &key_of(keys, d.id),
            Run::Key(d.id),
            h,
        );
    }
    editx_cmds(h, &mut out);
    out
}

/// 1.19 editx: the action chains, and the notes (found by their words).
fn editx_cmds(h: &Here, out: &mut Vec<Cmd>) {
    let ctx = h.ctx;
    for (i, c) in ctx.ui.chains.iter().enumerate() {
        let key = c.keys.first().cloned().unwrap_or_default();
        push(
            out,
            "CHAINS",
            "",
            &c.name,
            &key,
            Run::App(AppCmd::Chain(i as u16)),
            h,
        );
    }
    let p = ctx.project;
    let mut note = |tab: u8, id: u32, what: &str, text: &str| {
        let first = text.lines().map(str::trim).find(|l| !l.is_empty());
        let Some(first) = first else {
            return;
        };
        let run = Run::App(AppCmd::Note(tab, id));
        out.push(Cmd {
            id: run_id(&run),
            kind: "NOTES".into(),
            label: format!("{what}: {}", first.chars().take(60).collect::<String>()),
            words: text.replace('\n', " "),
            key: String::new(),
            run,
            off: None,
        });
    };
    note(0, 0, "PROJECT NOTE", &p.notes);
    for t in &p.tracks {
        note(1, t.id, &format!("NOTE {}", t.name), &t.x.notes);
        for c in &t.clips {
            note(2, c.id, &format!("NOTE {}", c.name), &c.x.notes);
        }
    }
}

/// With no clip or no track selected, their menus' rows are still found,
/// greyed with what to select (read from the project's first audio and
/// MIDI clip and its first track), so "normalize" says how to get it.
fn templates(h: &Here, out: &mut Vec<Cmd>) {
    let ctx = h.ctx;
    let mut more = Vec::new();
    if sel_clip(ctx).is_none() {
        let clips = || ctx.project.tracks.iter().flat_map(|t| t.clips.iter());
        let firsts = [
            clips().find(|c| !c.is_midi()),
            clips().find(|c| c.is_midi()),
        ];
        for c in firsts.into_iter().flatten() {
            let menu = map_rows(super::clipmenu::rows(c, ctx), &Run::Clip);
            flatten(&menu, "EDIT", "SELECTED CLIP", h, &mut more);
            let tools = super::cliptools::rows(c, ctx, ClipAct::Tool);
            let tools = map_rows(tools, &Run::Clip);
            flatten(&tools, "AUDIO", "PROCESS SELECTED CLIP", h, &mut more);
        }
        for c in &mut more {
            c.off = Some(match c.run {
                Run::Clip(ClipAct::Comp(_)) => COMPS_FIRST.into(),
                _ => "Select a clip in Record first".into(),
            });
        }
    }
    if sel_clip(ctx).is_none_or(|c| c.takes() < 2) {
        use super::comps_ui::CompAct;
        let n = more.len();
        for (label, a) in [
            ("NEW COMP FROM A TAKE", CompAct::NewFromTake(0)),
            ("DUPLICATE COMP", CompAct::Duplicate),
            ("RENAME COMP...", CompAct::Rename(0)),
            ("DELETE COMP", CompAct::Delete(0)),
        ] {
            let run = Run::Clip(ClipAct::Comp(a));
            push(&mut more, "RECORD", "COMPS", label, "", run, h);
        }
        for c in &mut more[n..] {
            c.off = Some(COMPS_FIRST.into());
        }
    }
    if sel_track(ctx).is_none() {
        if let Some(t) = ctx.project.tracks.first() {
            let n = more.len();
            for i in track_items(t, ctx) {
                let run = Run::Track(i);
                push(&mut more, "TRACKS", "SELECTED TRACK", i.label(), "", run, h);
            }
            for c in &mut more[n..] {
                c.off = Some("Select a track first".into());
            }
        }
    }
    for c in more {
        if !out.iter().any(|o| o.id == c.id) {
            out.push(c);
        }
    }
}

/// The layout's keymap actions, panels and frame things (the greyed
/// ones `flatten` skips; the rest are there already).
fn greyed(list: &[T], kind: &str, path: &str, h: &Here, out: &mut Vec<Cmd>) {
    let keys = &h.ctx.ui.keys;
    for t in list {
        match t {
            K(id, label) => push(out, kind, path, label, &key_of(keys, id), Run::Key(id), h),
            P(label, k) => push(out, kind, path, label, "", Run::Open(k.clone()), h),
            A(label, a) => push(out, kind, path, label, "", Run::App(*a), h),
            Sub(label, rows) => {
                let p = if path.is_empty() {
                    label.to_string()
                } else {
                    format!("{path} > {label}")
                };
                greyed(rows, kind, &p, h, out);
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------ finding

/// How well `query` finds `c` (None: not at all). Every word of the
/// query must be in the command (its label, path, words or key); a word
/// found at the start of a word weighs most, then inside a word, then
/// its letters in order (fuzzy), the label above the rest.
pub fn score(query: &str, c: &Cmd) -> Option<i32> {
    score_and_close(query, c).map(|x| x.0)
}

/// `score`, and whether every word was found whole (at a word start,
/// inside a word or as initials) rather than only letter by letter.
fn score_and_close(query: &str, c: &Cmd) -> Option<(i32, bool)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some((0, true));
    }
    let label = c.label.to_lowercase();
    let rest = format!("{} {} {}", c.kind, c.words, c.key).to_lowercase();
    let mut total = 0;
    let mut close = true;
    for tok in q.split_whitespace() {
        let a = word_score(tok, &label);
        let b = word_score(tok, &rest);
        close &= a.into_iter().chain(b).max()? >= CLOSE;
        total += a.map(|s| s * 2).into_iter().chain(b).max()?;
    }
    // Shorter labels first among equals.
    Some((total * 4 - label.len() as i32 / 8, close))
}

/// `word_score` from here up: the word itself was found.
const CLOSE: i32 = 60;

fn word_starts(text: &str) -> Vec<usize> {
    let b = text.as_bytes();
    (0..b.len())
        .filter(|&i| i == 0 || !b[i - 1].is_ascii_alphanumeric() && b[i].is_ascii_alphanumeric())
        .collect()
}

fn word_score(tok: &str, text: &str) -> Option<i32> {
    let starts = word_starts(text);
    if let Some(i) = starts.iter().position(|&s| text[s..].starts_with(tok)) {
        return Some(100 - i.min(20) as i32);
    }
    if text.contains(tok) {
        return Some(60);
    }
    // The initials: "uh" finds UNDO HISTORY.
    let initials: String = starts
        .iter()
        .filter_map(|&s| text[s..].chars().next())
        .collect();
    if tok.len() >= 2 && initials.contains(tok) {
        return Some(70);
    }
    // The letters in order, more for those at word starts and in a row.
    let tb = text.as_bytes();
    let mut i = 0;
    let mut s = 0;
    let mut last: Option<usize> = None;
    for ch in tok.bytes() {
        let found = (i..tb.len()).find(|&j| tb[j] == ch)?;
        s += if starts.contains(&found) { 6 } else { 2 };
        if last == Some(found.wrapping_sub(1)) {
            s += 3;
        }
        last = Some(found);
        i = found + 1;
    }
    Some(10 + s.min(40))
}

/// The commands for `query`, best first: without a query the recently
/// used first (in their order), then the rest as TOOLS has them; with
/// one, by `score`, the recently used a little higher. Greyed ones go
/// after the ones that can run when they score the same.
pub fn find(cmds: &[Cmd], query: &str, recent: &[String]) -> Vec<usize> {
    let rank = |c: &Cmd| recent.iter().position(|r| *r == c.id);
    // Letters in order only count when no command has the words: "norm"
    // finds NORMALIZE, not "NO STARS FOR THE TAKE UNDER THE MOUSE".
    let scored: Vec<Option<(i32, bool)>> = cmds.iter().map(|c| score_and_close(query, c)).collect();
    let any_close = scored.iter().flatten().any(|x| x.1);
    let mut v: Vec<(i32, usize)> = cmds
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let (s, close) = scored[i]?;
            if any_close && !close {
                return None;
            }
            let bonus = match rank(c) {
                Some(r) if query.trim().is_empty() => 100_000 - r as i32 * 100,
                Some(r) => 60 - (r as i32 * 5).min(55),
                None => 0,
            };
            let off = if c.off.is_some() { 30 } else { 0 };
            Some((s + bonus - off, i))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|x| x.1).collect()
}

/// `recent` with `id` first, at most `max` kept.
pub fn remember(recent: &mut Vec<String>, id: &str, max: usize) {
    recent.retain(|r| r != id);
    recent.insert(0, id.to_string());
    recent.truncate(max);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, AUDIO, MELODY};

    fn here<'a>(ctx: &'a Ctx<'a>) -> Here<'a> {
        Here {
            ctx,
            can_undo: true,
            can_redo: false,
        }
    }

    #[test]
    fn every_keymap_action_is_a_command_and_tools_keys_exist() {
        let d = tmpdir("cmds-all");
        let fx = demo(&d);
        let ctx = fx.ctx();
        let h = here(&ctx);
        let cmds = all(&h);
        for a in keymap::ACTIONS {
            assert!(
                cmds.iter().any(|c| c.run == Run::Key(a.id)),
                "{} is not in the palette",
                a.id
            );
        }
        fn check(list: &[T]) {
            for t in list {
                match t {
                    K(id, _) => assert!(keymap::find(id).is_some(), "{id}"),
                    Sub(_, l) => check(l),
                    _ => {}
                }
            }
        }
        for (_, l) in layout() {
            check(&l);
        }
        // 1.11.0 merge: the other branches' features are reachable from
        // TOOLS and COMMANDS: templates, comps, the buffer, export ranges
        // and bundles, follow.
        use super::super::comps_ui::CompAct;
        use crate::ipc::Bundle;
        let mut wanted = vec![
            Run::App(AppCmd::SaveTemplate),
            Run::App(AppCmd::RaiseBuffer),
            Run::App(AppCmd::FixRate),
            Run::App(AppCmd::CpuBuffer),
            Run::App(AppCmd::Export(ExportAt::Selection)),
            Run::App(AppCmd::Export(ExportAt::Songs)),
            Run::App(AppCmd::Export(ExportAt::Parts)),
            Run::Key("cycle_comp"),
            Run::Key("follow"),
            Run::Clip(ClipAct::Comp(CompAct::NewFromTake(0))),
            Run::Clip(ClipAct::Comp(CompAct::Duplicate)),
            Run::Clip(ClipAct::Comp(CompAct::Rename(0))),
            Run::Clip(ClipAct::Comp(CompAct::Delete(0))),
        ];
        wanted.extend(
            Bundle::ALL
                .into_iter()
                .map(|b| Run::App(AppCmd::Export(ExportAt::Bundle(b)))),
        );
        for w in &wanted {
            assert!(cmds.iter().any(|c| c.run == *w), "{w:?} is not in COMMANDS");
        }
        // ... and in the TOOLS menu (all but the comps, which need a clip
        // with takes: below).
        fn runs(rows: &[Row<Run>], out: &mut Vec<Run>) {
            for r in rows {
                match r {
                    Row::Item { act: Some(a), .. } => out.push(a.clone()),
                    Row::Sub { rows, .. } => runs(rows, out),
                    _ => {}
                }
            }
        }
        let mut in_tools = Vec::new();
        runs(&tools_rows(&h), &mut in_tools);
        // Greyed rows have no act: the layout holds them.
        fn layout_runs(list: &[T], out: &mut Vec<Run>) {
            for t in list {
                match t {
                    K(id, _) => out.push(Run::Key(id)),
                    A(_, a) => out.push(Run::App(*a)),
                    Sub(_, l) => layout_runs(l, out),
                    _ => {}
                }
            }
        }
        for (_, l) in layout() {
            layout_runs(&l, &mut in_tools);
        }
        for w in wanted.iter().filter(|w| !matches!(w, Run::Clip(_))) {
            assert!(in_tools.contains(w), "{w:?} is not in TOOLS");
        }
        // Ids are unique.
        let mut ids: Vec<&str> = cmds.iter().map(|c| c.id.as_str()).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_tools_menu_has_its_kinds_and_keys_and_greys_what_cannot_run() {
        let d = tmpdir("cmds-tools");
        let mut fx = demo(&d);
        fx.ui.clips.clear();
        fx.ui.track = None;
        let ctx = fx.ctx();
        let h = here(&ctx);
        let rows = tools_rows(&h);
        assert_eq!(
            kinds(),
            vec![
                "EDIT",
                "RECORD",
                "TIME AND TEMPO",
                "AUDIO",
                "MIDI",
                "TRACKS",
                "MIX",
                "PROJECT",
                "VIEW",
                "LIVE"
            ]
        );
        assert_eq!(rows.len(), kinds().len());
        let Row::Sub { rows: edit, .. } = &rows[0] else {
            panic!("EDIT is a submenu");
        };
        // Undo can run and shows its key; redo has nothing (greyed).
        let undo = edit.iter().find_map(|r| match r {
            Row::Item {
                label, key, act, ..
            } if label == "UNDO" => Some((key.clone(), act.is_some())),
            _ => None,
        });
        assert_eq!(undo, Some(("Ctrl+Z".to_string(), true)));
        let redo = edit.iter().find_map(|r| match r {
            Row::Item { label, act, .. } if label == "REDO" => Some(act.is_some()),
            _ => None,
        });
        assert_eq!(redo, Some(false));
        // No clip selected: SELECTED CLIP is greyed, not a submenu.
        assert!(edit
            .iter()
            .any(|r| matches!(r, Row::Item { label, act: None, .. } if label.starts_with("SELECTED CLIP"))));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_selected_clip_and_track_menus_are_in_tools_and_the_palette() {
        let d = tmpdir("cmds-sel");
        let mut fx = demo(&d);
        fx.ui.clips = vec![AUDIO];
        let voice = fx.p.find_clip(AUDIO).map(|(t, _)| t.id);
        fx.ui.track = voice;
        let ctx = fx.ctx();
        let h = here(&ctx);
        let rows = tools_rows(&h);
        let Row::Sub { rows: edit, .. } = &rows[0] else {
            panic!()
        };
        let clip = edit.iter().find_map(|r| match r {
            Row::Sub { label, rows } if label == "SELECTED CLIP" => Some(rows),
            _ => None,
        });
        let clip = clip.expect("SELECTED CLIP");
        assert!(clip.iter().any(|r| matches!(
            r,
            Row::Item {
                act: Some(Run::Clip(ClipAct::Normalize)),
                ..
            }
        )));
        // The palette finds PROCESS tools and the track's rows by name.
        let cmds = all(&h);
        let found = find(&cmds, "denoise", &[]);
        let first = &cmds[found[0]];
        assert!(
            matches!(first.run, Run::Clip(ClipAct::Tool(_))),
            "{first:?}"
        );
        let found = find(&cmds, "freeze", &[]);
        assert!(found
            .iter()
            .any(|&i| cmds[i].run == Run::Track(Item::Freeze)));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn comps_are_in_record_and_greyed_without_a_clip_with_takes() {
        use super::super::comps_ui::{self, CompAct};
        let d = tmpdir("cmds-comps");
        let mut fx = demo(&d);
        fx.ui.clips.clear();
        {
            // Nothing selected: COMPS is greyed and its rows say why.
            let ctx = fx.ctx();
            let h = here(&ctx);
            let why = why_not(&Run::Clip(ClipAct::Comp(CompAct::Duplicate)), &h);
            assert_eq!(why.as_deref(), Some(COMPS_FIRST));
            let rows = tools_rows(&h);
            let Row::Sub { rows: rec, .. } = &rows[1] else {
                panic!("RECORD is a submenu")
            };
            assert!(rec.iter().any(
                |r| matches!(r, Row::Item { label, act: None, .. } if label.starts_with("COMPS"))
            ));
            let cmds = all(&h);
            let f = find(&cmds, "duplicate comp", &[]);
            assert_eq!(cmds[f[0]].run, Run::Clip(ClipAct::Comp(CompAct::Duplicate)));
            assert_eq!(cmds[f[0]].off.as_deref(), Some(COMPS_FIRST));
        }
        // A clip with takes: COMPS is a submenu of its comps; one comp
        // only: NEXT COMP is greyed.
        fx.ui.clips = vec![AUDIO];
        {
            let ctx = fx.ctx();
            let h = here(&ctx);
            let rows = tools_rows(&h);
            let Row::Sub { rows: rec, .. } = &rows[1] else {
                panic!()
            };
            let comps = rec.iter().find_map(|r| match r {
                Row::Sub { label, rows } if label == "COMPS" => Some(rows),
                _ => None,
            });
            assert!(comps.expect("COMPS").iter().any(|r| matches!(
                r,
                Row::Item {
                    act: Some(Run::Clip(ClipAct::Comp(CompAct::Duplicate))),
                    ..
                }
            )));
            assert_eq!(
                why_not(&Run::Clip(ClipAct::Comp(CompAct::Duplicate)), &h),
                None
            );
            assert!(why_not(&Run::Key("cycle_comp"), &h).is_some());
        }
        // Two comps: NEXT COMP runs.
        let mut out = Vec::new();
        let _ = comps_ui::act(CompAct::NewFromTake(1), AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        let ctx = fx.ctx();
        assert_eq!(why_not(&Run::Key("cycle_comp"), &here(&ctx)), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn finding_weighs_word_starts_and_puts_the_recent_first() {
        let d = tmpdir("cmds-find");
        let fx = demo(&d);
        let ctx = fx.ctx();
        let h = here(&ctx);
        let cmds = all(&h);
        let top = |q: &str, recent: &[String]| cmds[find(&cmds, q, recent)[0]].run.clone();
        assert_eq!(top("undo hist", &[]), Run::Key("undo_history"));
        assert_eq!(top("uh", &[]), Run::Key("undo_history"));
        assert_eq!(top("zoom in", &[]), Run::Key("zoom_in"));
        assert_eq!(top("low lat", &[]), Run::Key("low_latency"));
        // A word start beats the same letters inside a word.
        assert!(word_score("lo", "loop") > word_score("lo", "follow"));
        // Nothing matches: nothing.
        assert!(find(&cmds, "qqqzzz", &[]).is_empty());
        // Without a query the recently used come first, in order.
        let recent = vec!["key:glue".to_string(), "key:save".to_string()];
        let f = find(&cmds, "", &recent);
        assert_eq!(cmds[f[0]].run, Run::Key("glue"));
        assert_eq!(cmds[f[1]].run, Run::Key("save"));
        // With one they weigh a little.
        let recent = vec!["key:zoom_out".to_string()];
        assert_eq!(top("zoom", &recent), Run::Key("zoom_out"));
        let mut r = vec!["a".to_string(), "b".to_string()];
        remember(&mut r, "b", 2);
        remember(&mut r, "c", 2);
        assert_eq!(r, vec!["c".to_string(), "b".to_string()]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn what_cannot_run_says_why() {
        let d = tmpdir("cmds-why");
        let mut fx = demo(&d);
        fx.ui.clips.clear();
        fx.ui.track = None;
        fx.ui.edit_clip = None;
        {
            let ctx = fx.ctx();
            let h = here(&ctx);
            let why = |id| why_not(&Run::Key(id), &h);
            assert_eq!(why("mute").as_deref(), Some("Select a track first"));
            assert!(why("glue").is_some_and(|w| w.contains("two clips")));
            assert!(why("quantize").is_some_and(|w| w.contains("Edit")));
            assert_eq!(why("redo").as_deref(), Some("Nothing to redo"));
            assert_eq!(why("play_stop"), None);
            assert_eq!(why("zoom_in"), None);
            assert!(why_not(&Run::Clip(ClipAct::Normalize), &h).is_some());
            // Nothing selected: the clip's and track's rows are still
            // found, greyed with what to select; "norm" finds NORMALIZE
            // and not the letters spread over other names.
            let cmds = all(&h);
            let f = find(&cmds, "norm", &[]);
            let first = &cmds[f[0]];
            assert_eq!(first.run, Run::Clip(ClipAct::Normalize));
            assert_eq!(first.off.as_deref(), Some("Select a clip in Record first"));
            assert!(f
                .iter()
                .all(|&i| cmds[i].label.to_lowercase().contains("norm")
                    || cmds[i].words.to_lowercase().contains("norm")));
            let f = find(&cmds, "duplicate track", &[]);
            assert!(f.iter().any(|&i| cmds[i].run
                == Run::Track(super::super::trackmenu::Item::Duplicate)
                || cmds[i].run == Run::Key("duplicate_track")));
            let dup = cmds
                .iter()
                .find(|c| c.run == Run::Track(super::super::trackmenu::Item::Duplicate));
            assert!(dup.is_none_or(|c| c.off.as_deref() == Some("Select a track first")));
        }
        // Notes tools on an audio clip in Edit say so; on MIDI they run.
        fx.ui.edit_clip = Some(AUDIO);
        {
            let ctx = fx.ctx();
            let h = here(&ctx);
            assert!(why_not(&Run::Key("quantize"), &h).is_some_and(|w| w.contains("audio")));
        }
        fx.ui.edit_clip = Some(MELODY);
        {
            let ctx = fx.ctx();
            let h = here(&ctx);
            assert_eq!(why_not(&Run::Key("quantize"), &h), None);
        }
        // Show mode: deleting is locked.
        fx.st.show = true;
        {
            let ctx = fx.ctx();
            let h = here(&ctx);
            assert!(why_not(&Run::Key("delete"), &h).is_some_and(|w| w.contains("Show mode")));
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
