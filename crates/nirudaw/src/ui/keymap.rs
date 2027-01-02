//! Key bindings that can be changed: every keyboard action of NIRUDAW
//! with its default key (REAPER's studio keys for recording), what the
//! owner changed (`keys.toml` in the settings folder), and the layer that
//! turns a changed key into the action's default key before a view sees
//! it (so the views keep matching their defaults).
//!
//! `keys.toml` lists only what differs from the defaults:
//!
//! ```toml
//! # NIRUDAW keys: action = ["Key", ...]; [] takes the key away.
//! record = ["E"]
//! zoom_in = ["Ctrl+Up", "+"]
//! ```
use super::view::ViewId;
use niruaudio::gui::keys::{Key, KeyEvent};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where an action works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    View(ViewId),
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::Global => "EVERYWHERE",
            Scope::View(v) => v.name(),
        }
    }

    fn overlaps(self, o: Scope) -> bool {
        self == o || self == Scope::Global || o == Scope::Global
    }
}

/// One action: its id (in `keys.toml`), where it works, what it does,
/// its default keys and the controller action it is (for MIDI learn;
/// None: learn binds the key itself).
pub struct ActionDef {
    pub id: &'static str,
    pub scope: Scope,
    pub label: &'static str,
    pub default: &'static [&'static str],
    pub engine: Option<&'static str>,
}

const fn a(
    id: &'static str,
    scope: Scope,
    label: &'static str,
    default: &'static [&'static str],
    engine: Option<&'static str>,
) -> ActionDef {
    ActionDef {
        id,
        scope,
        label,
        default,
        engine,
    }
}

const G: Scope = Scope::Global;
const REC: Scope = Scope::View(ViewId::Record);
const ED: Scope = Scope::View(ViewId::Edit);
const LIVE: Scope = Scope::View(ViewId::Live);

/// Every action with a key, in the order of the list in Settings > Keys.
pub const ACTIONS: &[ActionDef] = &[
    a(
        "play_stop",
        G,
        "Play or stop",
        &["Space"],
        Some("play_stop"),
    ),
    a(
        "record",
        G,
        "Record; while recording: throw the take away, record again",
        &["E"],
        Some("record"),
    ),
    a(
        "record_keep",
        G,
        "Keep the take and record again on top",
        &["Shift+E"],
        Some("record_keep"),
    ),
    a(
        "stop_keep",
        G,
        "Stop and keep the take",
        &["Alt+E"],
        Some("stop"),
    ),
    a(
        "record_toggle",
        G,
        "Record or stop recording (keep playing)",
        &["Ctrl+R"],
        None,
    ),
    a(
        "capture",
        G,
        "Capture the MIDI just played",
        &["Shift+R"],
        None,
    ),
    a(
        "capture_audio",
        G,
        "Capture the audio just played (retro)",
        &["Alt+R"],
        None,
    ),
    // 1.5.1 clock
    a("go_to", G, "GO TO a bar or a time", &["Ctrl+G"], None),
    // 1.6.2 snap
    a(
        "snap_mode",
        G,
        "Snap: SNAP GRID, SNAP BAR or FREE",
        &["Alt+N"],
        None,
    ),
    a(
        "time_row",
        G,
        "The TIME row (minutes and seconds under the bars) on or off",
        &["Ctrl+Alt+T"],
        None,
    ),
    a(
        "follow",
        G,
        "Follow the playhead while playing, on or off",
        &["Ctrl+Shift+F"],
        None,
    ),
    a(
        "low_latency",
        G,
        "Low-latency recording on or off (bypass delaying plugins on armed tracks)",
        &["Ctrl+Alt+L"],
        None,
    ),
    a(
        "next_clip_mark",
        G,
        "Jump to the next place a recording clipped",
        &["Alt+K"],
        None,
    ),
    // 1.5.0 left
    a(
        "prev_clip_mark",
        G,
        "Jump to the previous place a recording clipped",
        &["Alt+Shift+K"],
        None,
    ),
    a(
        "arm",
        G,
        "Arm the selected track",
        &["R"],
        Some("arm_selected"),
    ),
    a(
        "monitor",
        G,
        "Input monitoring (auto, on, off)",
        &["I"],
        Some("monitor_selected"),
    ),
    a(
        "mute",
        G,
        "Mute the selected track",
        &["M"],
        Some("mute_selected"),
    ),
    a(
        "solo",
        G,
        "Solo the selected track",
        &["Alt+S"],
        Some("solo_selected"),
    ),
    a("click", G, "Click on or off", &["C"], Some("click")),
    a(
        "count_in",
        G,
        "Count-in: 0, 1 or 2 bars",
        &["Shift+C"],
        Some("count_in"),
    ),
    a("pre_roll", G, "Pre-roll on or off", &["Ctrl+Alt+C"], None),
    // 1.5.0 recmode
    a(
        "rec_mode",
        G,
        "Record mode: from the cursor, punch range, punch clip",
        &["Ctrl+Shift+R"],
        Some("rec_mode"),
    ),
    a(
        "rehearse",
        G,
        "Rehearse the punch (plays it, records nothing)",
        &["Ctrl+Shift+E"],
        Some("rehearse"),
    ),
    a(
        "punch_in",
        G,
        "Punch in at the play position",
        &["Ctrl+Alt+I"],
        Some("punch_in"),
    ),
    a(
        "punch_out",
        G,
        "Punch out at the play position",
        &["Ctrl+Alt+P"],
        Some("punch_out"),
    ),
    a(
        "punch_clear",
        G,
        "Remove the punch range",
        &["Ctrl+Alt+Shift+P"],
        Some("punch_clear"),
    ),
    // 1.5.1 di
    a(
        "soundcheck",
        G,
        "SOUNDCHECK: how to set the input gain (armed or selected track)",
        &["Ctrl+Alt+S"],
        None,
    ),
    a("loop", G, "Loop on or off", &["L"], Some("loop")),
    a("to_start", G, "To the start", &["Home", "W"], None),
    a("to_end", G, "To the end", &["End"], None),
    a("bar_back", G, "Back a bar", &[","], Some("rewind")),
    a("bar_on", G, "On a bar", &["."], Some("forward")),
    a("undo", G, "Undo", &["Ctrl+Z"], Some("undo")),
    a("redo", G, "Redo", &["Ctrl+Shift+Z", "Ctrl+Y"], None),
    a("undo_history", G, "Undo history", &["Ctrl+Alt+Z"], None),
    a(
        "versions",
        G,
        "Versions of the project",
        &["Ctrl+Alt+O"],
        None,
    ),
    // 1.6.0 ui
    a(
        "assist",
        G,
        "ASSIST panel (when ASSIST is on in Settings)",
        &["Ctrl+Alt+A"],
        None,
    ),
    // 1.6.1 mod
    a(
        "modulators",
        G,
        "MODULATORS: LFO, drift, follower (for the selected track)",
        &["Ctrl+Alt+W"],
        None,
    ),
    // 1.12.0 bass-follow
    a(
        "bass_follow",
        G,
        "BASS FOLLOW: a bass line from the kick or the guitar (the selected track)",
        &["Ctrl+Alt+B"],
        None,
    ),
    // 1.13.0 trigger
    a(
        "trigger",
        G,
        "TRIGGER: samples or synth layers on the drum hits (the picked audio tracks)",
        &["Ctrl+Alt+Shift+T"],
        None,
    ),
    a("save", G, "Save", &["Ctrl+S"], None),
    // 1.12.1 quit
    a(
        "quit",
        G,
        "Quit (asks first when there are unsaved changes)",
        &["Ctrl+Q"],
        None,
    ),
    a("projects", G, "Projects", &["Ctrl+O"], None),
    a("export", G, "Export", &["Ctrl+E"], None),
    a("new_track", G, "New track", &["N", "Ctrl+T"], None),
    a("new_bus", G, "New bus", &["Ctrl+B"], None),
    // 1.6.2 folders
    a(
        "new_folder",
        G,
        "New folder from the selected track (and its edit group)",
        &["Ctrl+Shift+G"],
        None,
    ),
    a(
        "hide_track",
        G,
        "Hide the selected track in Record and Mix (it still plays)",
        &["Ctrl+H"],
        None,
    ),
    a(
        "show_all",
        G,
        "Show every hidden track",
        &["Ctrl+Shift+H"],
        None,
    ),
    // 1.16 feel
    a(
        "feel",
        G,
        "FEEL: the band's performance feel (F is A/B while it plays)",
        &["Ctrl+Alt+Shift+F"],
        None,
    ),
    a(
        "tracks_panel",
        G,
        "TRACKS: every track in its folders, hide and show",
        &["Ctrl+Alt+H"],
        None,
    ),
    a("view_record", G, "Record view", &["F1"], None),
    a("view_edit", G, "Edit view", &["F2"], None),
    a("view_mix", G, "Mix view", &["F3"], None),
    a("view_live", G, "Live view", &["F4"], None),
    a(
        "detach",
        G,
        "This view in its own window",
        &["Ctrl+Shift+D"],
        None,
    ),
    a(
        "panic",
        G,
        "Panic: all notes off",
        &["Ctrl+Escape"],
        Some("panic"),
    ),
    a("keys", G, "These keys", &["?"], None),
    a(
        "plugin_open",
        G,
        "Open or close the selected track's instrument (audio: its first effect)",
        &["F"],
        None,
    ),
    a(
        "fx_panel",
        G,
        "The selected track's plugins (the FX panel)",
        &["Shift+F"],
        None,
    ),
    a(
        "preset_prev",
        G,
        "Previous preset of the selected track's instrument",
        &["Ctrl+Left"],
        None,
    ),
    a(
        "preset_next",
        G,
        "Next preset of the selected track's instrument",
        &["Ctrl+Right"],
        None,
    ),
    a(
        "vary_preset",
        G,
        "Vary the selected track's preset a little",
        &["Alt+V"],
        None,
    ),
    a(
        "ref_ab",
        G,
        "Mix A/B: hear the reference song (loudness-matched)",
        &["Ctrl+Alt+R"],
        None,
    ),
    // 1.20 refs
    a(
        "ref_next",
        G,
        "Mix A/B: the next reference slot",
        &["Ctrl+Alt+Shift+R"],
        None,
    ),
    a(
        "ref_compare",
        G,
        "Mix A/B: COMPARE the mix with the reference (spectrum, width, dynamics)",
        &["Ctrl+Alt+Shift+C"],
        None,
    ),
    // 1.6.1 outs
    a(
        "monitor_mono",
        G,
        "Monitor: MONO (what you hear only)",
        &["Alt+M"],
        None,
    ),
    a(
        "monitor_dim",
        G,
        "Monitor: DIM the speakers",
        &["Alt+Shift+M"],
        None,
    ),
    a(
        "monitor_mute",
        G,
        "Monitor: mute the speakers",
        &["Ctrl+Alt+0"],
        None,
    ),
    a(
        "monitor_phone",
        G,
        "Monitor: PHONE check (a small speaker in mono)",
        &["Alt+Shift+P"],
        None,
    ),
    // 1.20 listen
    a(
        "listen_next",
        G,
        "Monitor: the next LISTEN mode (SIDE, L/R, bands, EARBUDS, LAPTOP, CAR, CROSSFEED)",
        &["Alt+L"],
        None,
    ),
    a(
        "listen_off",
        G,
        "Monitor: LISTEN off (the mix as it is)",
        &["Alt+Shift+L"],
        None,
    ),
    a(
        "speakers_a",
        G,
        "Monitor: speakers A",
        &["Ctrl+Alt+1"],
        None,
    ),
    a(
        "speakers_b",
        G,
        "Monitor: speakers B",
        &["Ctrl+Alt+2"],
        None,
    ),
    a(
        "speakers_c",
        G,
        "Monitor: speakers C",
        &["Ctrl+Alt+3"],
        None,
    ),
    a(
        "cue_view",
        G,
        "Mix: the next cue (headphone) mix, then the main mix",
        &["Alt+Shift+C"],
        None,
    ),
    a("edit_clip", REC, "Edit the selected clip", &["Enter"], None),
    a(
        "samples",
        REC,
        "The sample panel: hear files, drag them onto tracks",
        &["B"],
        None,
    ),
    a(
        "new_midi_clip",
        REC,
        "New MIDI clip (a bar, or the loop)",
        &["Insert"],
        None,
    ),
    a(
        "split",
        REC,
        "Split at the mouse over a clip (else the playhead)",
        &["S"],
        None,
    ),
    a(
        "nudge_left",
        REC,
        "Nudge the selected clips left by the grid",
        &["Left"],
        None,
    ),
    a(
        "nudge_right",
        REC,
        "Nudge the selected clips right by the grid",
        &["Right"],
        None,
    ),
    a(
        "nudge_fine_left",
        REC,
        "Nudge the selected clips left 10 ms (Alt+Shift: 1 ms)",
        &["Shift+Left"],
        None,
    ),
    a(
        "nudge_fine_right",
        REC,
        "Nudge the selected clips right 10 ms (Alt+Shift: 1 ms)",
        &["Shift+Right"],
        None,
    ),
    a(
        "silence",
        REC,
        "Silence the selected audio range (Ctrl+drag selects one)",
        &["Shift+Delete"],
        None,
    ),
    a(
        "join",
        REC,
        "Join the selected MIDI clips (no render)",
        &["J"],
        None,
    ),
    // 1.6.2 snap
    a(
        "glue",
        REC,
        "Glue the selected clips into one (audio is rendered)",
        &["Ctrl+J"],
        None,
    ),
    a(
        "grid_adaptive",
        REC,
        "Grid ADAPTIVE: follows the zoom (1 to 7 fix 1/1 to 1/64)",
        &["0"],
        None,
    ),
    a(
        "grid_feel",
        REC,
        "Grid feel: straight, triplet, dotted",
        &["Shift+T"],
        None,
    ),
    a("next_take", REC, "Next take", &["T"], None),
    a(
        "duplicate",
        REC,
        "Duplicate the selected clips (or the selected part after itself)",
        &["Ctrl+D"],
        None,
    ),
    a(
        "group_edit",
        G,
        "Group editing off for a while, or on again (edit groups)",
        &["Ctrl+Alt+G"],
        None,
    ),
    a(
        "duplicate_track",
        REC,
        "Duplicate the selected track (sound, clips, automation)",
        &["Ctrl+Alt+D"],
        None,
    ),
    a(
        "copy",
        REC,
        "Copy the selected clips (or the selected part, every track)",
        &["Ctrl+C"],
        None,
    ),
    a(
        "cut",
        REC,
        "Cut (a selected part: moved by the next paste)",
        &["Ctrl+X"],
        None,
    ),
    a(
        "paste",
        REC,
        "Paste (a copied part goes in at the play position's bar)",
        &["Ctrl+V"],
        None,
    ),
    a(
        "paste_over",
        REC,
        "Paste a copied part over what is there",
        &["Ctrl+Shift+V"],
        None,
    ),
    a("select_all", REC, "Select all", &["Ctrl+A"], None),
    a(
        "delete",
        REC,
        "Delete the selected clips (or the selected part and its bars)",
        &["Delete"],
        None,
    ),
    a("zoom_in", REC, "Zoom in", &["+", "="], None),
    a("zoom_out", REC, "Zoom out", &["-"], None),
    a("fit", REC, "Fit the song", &["Z"], None),
    // 1.6.2 sizes
    a(
        "sizes_bigger",
        REC,
        "All tracks one size bigger (COMPACT, MEDIUM, LARGE, XL)",
        &["Ctrl+Alt+Up"],
        None,
    ),
    a(
        "sizes_smaller",
        REC,
        "All tracks one size smaller",
        &["Ctrl+Alt+Down"],
        None,
    ),
    a(
        "size_selected_bigger",
        REC,
        "The selected tracks one size bigger",
        &["Ctrl+Alt+Shift+Up"],
        None,
    ),
    a(
        "size_selected_smaller",
        REC,
        "The selected tracks one size smaller",
        &["Ctrl+Alt+Shift+Down"],
        None,
    ),
    a(
        "fit_tracks",
        REC,
        "FIT: every track in the window",
        &["Ctrl+Alt+F"],
        None,
    ),
    a(
        "focus_tracks",
        REC,
        "FOCUS: the selected tracks LARGE, the rest COMPACT (again: back)",
        &["Alt+F"],
        None,
    ),
    a(
        "view_1",
        REC,
        "VIEW 1 (saved track sizes, scroll, zoom)",
        &["F5"],
        None,
    ),
    a("view_2", REC, "VIEW 2", &["F6"], None),
    a("view_3", REC, "VIEW 3", &["F7"], None),
    a("view_4", REC, "VIEW 4", &["F8"], None),
    a("save_view_1", REC, "Save VIEW 1", &["Shift+F5"], None),
    a("save_view_2", REC, "Save VIEW 2", &["Shift+F6"], None),
    a("save_view_3", REC, "Save VIEW 3", &["Shift+F7"], None),
    a("save_view_4", REC, "Save VIEW 4", &["Shift+F8"], None),
    a(
        "zoom_selection",
        REC,
        "Zoom to the selected clips",
        &["Shift+Z"],
        None,
    ),
    // 1.11.0 tools
    a(
        "tracks_taller",
        REC,
        "Every track a little taller (like Ctrl+Alt+wheel)",
        &["Alt++", "Alt+="],
        None,
    ),
    a(
        "tracks_shorter",
        REC,
        "Every track a little shorter",
        &["Alt+-"],
        None,
    ),
    a(
        "context_menu",
        REC,
        "The menu of the selected clip (or of the selected track)",
        &["Shift+F10"],
        None,
    ),
    a(
        "rename_clip",
        REC,
        "Rename the selected clip",
        &["Shift+N"],
        None,
    ),
    a(
        "clip_fx",
        REC,
        "Clip effects: reverse, half speed, stretch, transpose",
        &["Alt+X"],
        None,
    ),
    a(
        "insert_bars",
        REC,
        "Insert bars across all tracks (the loop's length, or one bar)",
        &["Ctrl+Insert"],
        None,
    ),
    a(
        "delete_bars",
        REC,
        "Delete bars across all tracks (the loop, or the bar)",
        &["Ctrl+Delete"],
        None,
    ),
    a(
        "copy_bars",
        REC,
        "Copy the part (or the loop, or the bar) after itself",
        &["Alt+D"],
        None,
    ),
    a(
        "comp_lanes",
        REC,
        "The selected track's takes as lanes to comp from",
        &["Alt+T"],
        None,
    ),
    // 1.12.0 auto
    a(
        "auto_lanes",
        REC,
        "Show or hide the selected track's automation lanes",
        &["Alt+A"],
        None,
    ),
    a(
        "auto_show_all",
        REC,
        "Show the automation of every track that has some",
        &["Ctrl+Shift+A"],
        None,
    ),
    a(
        "auto_hide_all",
        REC,
        "Hide every automation lane",
        &["Ctrl+Alt+Shift+A"],
        None,
    ),
    // 1.11.0 proj
    a(
        "cycle_comp",
        REC,
        "The next comp of the selected clip plays (named comps)",
        &["Alt+Shift+T"],
        None,
    ),
    a(
        "rate_take_0",
        REC,
        "No stars for the take under the mouse",
        &["Alt+0"],
        None,
    ),
    a(
        "rate_take_1",
        REC,
        "1 star for the take under the mouse",
        &["Alt+1"],
        None,
    ),
    a(
        "rate_take_2",
        REC,
        "2 stars for the take under the mouse",
        &["Alt+2"],
        None,
    ),
    a(
        "rate_take_3",
        REC,
        "3 stars for the take under the mouse",
        &["Alt+3"],
        None,
    ),
    a(
        "rate_take_4",
        REC,
        "4 stars for the take under the mouse",
        &["Alt+4"],
        None,
    ),
    a(
        "rate_take_5",
        REC,
        "5 stars for the take under the mouse",
        &["Alt+5"],
        None,
    ),
    a("draw", ED, "Draw mode", &["D"], None),
    a(
        "drum_hits",
        ED,
        "Drum hits or notes (per track)",
        &["Shift+D"],
        None,
    ),
    // 1.16 drummer
    a(
        "drummer",
        ED,
        "DRUMMER: grooves, fills, phrases, .mid by role (drum hits)",
        &["B"],
        None,
    ),
    a(
        "limb_check",
        ED,
        "DRUMMER: LIMB CHECK on or off (drum hits)",
        &["Shift+B"],
        None,
    ),
    a(
        "next_note",
        ED,
        "The next note (you hear it)",
        &["Tab"],
        None,
    ),
    a("quantize", ED, "Quantize", &["Q"], None),
    a(
        "quantize_strip",
        ED,
        "The quantize strip",
        &["Shift+Q"],
        None,
    ),
    // 1.11.0 quant2
    a(
        "timing_check",
        ED,
        "Timing check (audio: how far each hit is off, a report per song)",
        &["Alt+Q"],
        None,
    ),
    // 1.11.0 tempo-from
    a(
        "tempo_from_track",
        ED,
        "Tempo map from track (audio: the map follows the playing)",
        &["Alt+Shift+Q"],
        None,
    ),
    a("humanize", ED, "Humanize", &["H"], None),
    a("legato", ED, "Legato", &["G"], None),
    a(
        "e_split",
        ED,
        "Split at the mouse (audio) or the playhead",
        &["S"],
        None,
    ),
    a("e_join", ED, "Join", &["J"], None),
    a("triplet", ED, "Triplet grid", &["T"], None),
    a("scale_lock", ED, "Lock notes to the scale", &["K"], None),
    a(
        "e_duplicate",
        ED,
        "Duplicate the selected notes",
        &["Ctrl+D"],
        None,
    ),
    a("e_copy", ED, "Copy", &["Ctrl+C"], None),
    a("e_cut", ED, "Cut", &["Ctrl+X"], None),
    a("e_paste", ED, "Paste", &["Ctrl+V"], None),
    a("e_select_all", ED, "Select all", &["Ctrl+A"], None),
    a("e_invert", ED, "Invert the selection", &["Ctrl+I"], None),
    a(
        "mute_notes",
        ED,
        "Mute or unmute the selected notes",
        &["Shift+M"],
        None,
    ),
    // 1.16 feel
    a(
        "pin_notes",
        ED,
        "PIN (FEEL): the selected notes play as written",
        &["Shift+P"],
        None,
    ),
    a(
        "inspector",
        ED,
        "The note inspector (position, length, key, velocity, channel)",
        &["Shift+I"],
        None,
    ),
    a(
        "scale_view",
        ED,
        "Only the scale's rows",
        &["Shift+K"],
        None,
    ),
    a(
        "vel_colors",
        ED,
        "Notes coloured by velocity",
        &["Shift+V"],
        None,
    ),
    a(
        "e_delete",
        ED,
        "Delete the selected notes",
        &["Delete"],
        None,
    ),
    a("prev_take", ED, "Previous take", &["["], None),
    a("e_next_take", ED, "Next take", &["]"], None),
    a("follow", ED, "Follow the playhead", &["F"], None),
    a("e_fit", ED, "Fit the clip", &["Z"], None),
    a("e_zoom_in", ED, "Zoom in", &["+", "="], None),
    a("e_zoom_out", ED, "Zoom out", &["-"], None),
    a(
        "e_zoom_selection",
        ED,
        "Zoom to the selected notes",
        &["Shift+Z"],
        None,
    ),
    a(
        "audition",
        ED,
        "Hear notes while drawing and moving them (on or off)",
        &["A"],
        None,
    ),
    a(
        "step_input",
        ED,
        "Step input from the MIDI keyboard (on or off)",
        &["Insert"],
        None,
    ),
    a(
        "step_rest",
        ED,
        "Step input: a rest (the cursor moves on a step)",
        &["0"],
        None,
    ),
    a(
        "generate",
        ED,
        "Generate notes (NIRUOMEN) over the range",
        &["Alt+G"],
        None,
    ),
    a(
        "generate_new",
        ED,
        "Generate again with a new seed",
        &["Alt+Shift+G"],
        None,
    ),
    a(
        "generate_strip",
        ED,
        "Show or hide the Generate strip",
        &["Shift+G"],
        None,
    ),
    a(
        "next_part",
        LIVE,
        "Next part",
        &["Right", "PageDown"],
        Some("next_part"),
    ),
    a(
        "prev_part",
        LIVE,
        "Previous part",
        &["Left", "PageUp"],
        Some("prev_part"),
    ),
    a("go_now", LIVE, "Go to the next part now", &["Enter"], None),
    a("hold", LIVE, "Hold the part", &["H"], Some("hold")),
    a(
        "live_record",
        LIVE,
        "Live recording on or off",
        &["R"],
        Some("live_record"),
    ),
    a(
        "next_song",
        LIVE,
        "Next song of the setlist",
        &["Shift+Right", "Shift+PageDown"],
        Some("next_song"),
    ),
    a(
        "prev_song",
        LIVE,
        "Previous song of the setlist",
        &["Shift+Left", "Shift+PageUp"],
        Some("prev_song"),
    ),
    a("setlist", LIVE, "The setlist", &["S"], None),
    a(
        "lyrics_prompter",
        LIVE,
        "The lyrics teleprompter on or off",
        &["T"],
        None,
    ),
    a(
        "stage_big",
        LIVE,
        "The big stage view (song, part, bar, clock)",
        &["V"],
        None,
    ),
    a(
        "live_good",
        LIVE,
        "A good-moment marker",
        &["G"],
        Some("good_marker"),
    ),
    a(
        "good_marker",
        G,
        "A good-moment marker at the play position",
        &["Ctrl+M"],
        Some("good_marker"),
    ),
    a(
        "moments",
        G,
        "MARKERS: the markers, parts, songs and good moments (jump, rename, colour)",
        &["Ctrl+Alt+M"],
        None,
    ),
    // 1.19 editx
    a(
        "notes",
        G,
        "NOTES: the project's, the selected track's and clip's notes",
        &["Ctrl+Alt+N"],
        None,
    ),
    a(
        "add_marker",
        REC,
        "A marker at the play position (type its name)",
        &["Shift+M"],
        None,
    ),
    a(
        "prev_marker",
        REC,
        "To the previous marker",
        &["Alt+Left"],
        None,
    ),
    a(
        "next_marker",
        REC,
        "To the next marker",
        &["Alt+Right"],
        None,
    ),
    a(
        "lock",
        REC,
        "LOCK the selected clips (else the selected track), or unlock",
        &["Ctrl+L"],
        None,
    ),
    a("ripple", REC, "RIPPLE: OFF, TRACK, ALL", &["Alt+P"], None),
    a(
        "show_mode",
        G,
        "Show mode: lock deleting, new tracks, other projects and undo",
        &["Ctrl+Shift+L"],
        None,
    ),
    // 1.19 mix
    a(
        "routing",
        Scope::View(ViewId::Mix),
        "ROUTING: every track's sends on one page",
        &["Ctrl+Alt+X"],
        None,
    ),
    // 1.11.0 tools
    a(
        "palette",
        G,
        "COMMANDS: search every action and run it",
        &["Ctrl+K", "Ctrl+Shift+P"],
        None,
    ),
    a(
        "tools_menu",
        G,
        "The TOOLS menu (every tool by kind)",
        &["F10"],
        None,
    ),
    a(
        "unsolo_all",
        G,
        "Unsolo every track",
        &["Alt+Shift+S"],
        None,
    ),
    a(
        "unmute_all",
        G,
        "Unmute every track",
        &["Alt+Shift+U"],
        None,
    ),
    a(
        "disarm_all",
        G,
        "Disarm every track (nothing records)",
        &["Alt+Shift+A"],
        None,
    ),
];

/// Actions of older versions: a `keys.toml` line for one is skipped.
const RETIRED: &[&str] = &["live_panic"];

pub fn find(id: &str) -> Option<&'static ActionDef> {
    ACTIONS.iter().find(|d| d.id == id)
}

/// A key with its modifiers. For a key that types a symbol (`?`, `+`)
/// Shift is part of the symbol and not kept.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// "E", "7", "?", "Space", "Enter", "F3", "PageDown" ...
    pub key: String,
}

const NAMED: &[(&str, u32)] = &[
    ("Space", 0x20),
    ("Enter", 0xff0d),
    ("Tab", 0xff09),
    ("Escape", 0xff1b),
    ("Backspace", 0xff08),
    ("Delete", 0xffff),
    ("Insert", 0xff63),
    ("Home", 0xff50),
    ("End", 0xff57),
    ("PageUp", 0xff55),
    ("PageDown", 0xff56),
    ("Left", 0xff51),
    ("Up", 0xff52),
    ("Right", 0xff53),
    ("Down", 0xff54),
];

/// F1 is this keysym, F12 eleven more.
const F1: u32 = 0xffbe;

fn key_name(k: Key) -> &'static str {
    match k {
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Enter => "Enter",
        Key::Escape => "Escape",
        Key::Tab => "Tab",
    }
}

fn named_key(n: &str) -> Option<Key> {
    Some(match n {
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Insert" => Key::Insert,
        "Enter" => Key::Enter,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        _ => return None,
    })
}

impl Chord {
    /// "Ctrl+Shift+E", "?", "F3", "Alt+Left" (case of the words does not
    /// matter; "Esc", "Return", "PgDn" and "Del" are understood).
    pub fn parse(s: &str) -> Option<Chord> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        // "+" alone, or "Ctrl++".
        let (mods, key) = if s == "+" {
            ("", "+")
        } else if let Some(m) = s.strip_suffix("++") {
            (m, "+")
        } else {
            match s.rfind('+') {
                Some(i) => (&s[..i], &s[i + 1..]),
                None => ("", s),
            }
        };
        let mut c = Chord {
            ctrl: false,
            alt: false,
            shift: false,
            key: String::new(),
        };
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                _ => return None,
            }
        }
        let low = key.to_ascii_lowercase();
        let alias = match low.as_str() {
            "esc" => "Escape",
            "return" => "Enter",
            "pgdn" | "pagedown" => "PageDown",
            "pgup" | "pageup" => "PageUp",
            "del" => "Delete",
            "ins" => "Insert",
            _ => "",
        };
        if !alias.is_empty() {
            c.key = alias.into();
        } else if let Some((n, _)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(key)) {
            c.key = (*n).into();
        } else if low.len() >= 2
            && low.starts_with('f')
            && low[1..].parse::<u32>().is_ok_and(|n| (1..=12).contains(&n))
        {
            c.key = format!("F{}", &low[1..]);
        } else {
            let mut it = key.chars();
            let ch = it.next()?;
            if it.next().is_some() {
                return None;
            }
            if ch.is_alphabetic() {
                c.key = ch.to_uppercase().to_string();
            } else {
                c.key = ch.to_string();
                c.shift = false;
            }
        }
        Some(c)
    }

    /// The chord of a key press (None for a lone modifier or a paste).
    pub fn of(k: &KeyEvent) -> Option<Chord> {
        let mut c = Chord {
            ctrl: k.ctrl,
            alt: k.alt,
            shift: k.shift,
            key: String::new(),
        };
        if (F1..F1 + 12).contains(&k.sym) {
            c.key = format!("F{}", k.sym - F1 + 1);
        } else if let Some(key) = k.key {
            c.key = key_name(key).into();
        } else {
            let ch = k
                .ch()
                .or_else(|| char::from_u32(k.base).filter(|c| !c.is_control()))?;
            if ch == ' ' {
                c.key = "Space".into();
            } else if ch.is_alphabetic() {
                c.key = ch.to_uppercase().to_string();
            } else {
                c.key = ch.to_string();
                c.shift = false;
            }
        }
        Some(c)
    }

    /// The key press this chord is (what a view gets).
    pub fn event(&self) -> KeyEvent {
        let mut k = KeyEvent {
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            ..Default::default()
        };
        if let Some(n) = self
            .key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|_| self.key.len() > 1)
        {
            k.sym = F1 + n - 1;
        } else if let Some(key) = named_key(&self.key) {
            k.key = Some(key);
            k.sym = NAMED
                .iter()
                .find(|(n, _)| *n == self.key)
                .map(|x| x.1)
                .unwrap_or(0);
        } else if self.key == "Space" {
            k.sym = 0x20;
            k.text = Some(" ".into());
        } else {
            let ch = self.key.chars().next().unwrap_or(' ');
            let typed = if self.shift {
                ch.to_uppercase().next().unwrap_or(ch)
            } else {
                ch.to_lowercase().next().unwrap_or(ch)
            };
            k.sym = typed as u32;
            k.text = Some(typed.to_string());
        }
        k.base = k.sym;
        k
    }

    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(&self.key);
        s
    }
}

impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label())
    }
}

/// What the layer does with a key press.
#[derive(Clone, Debug, PartialEq)]
pub enum Remap {
    /// Not changed: as it came.
    Pass,
    /// A key whose action moved elsewhere: nothing.
    Drop,
    /// A changed key: the action's default key.
    As(KeyEvent),
}

/// The keys in use: the defaults and what was changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    /// Action id -> its keys, for the actions changed.
    changed: BTreeMap<String, Vec<Chord>>,
    path: PathBuf,
    pub error: Option<String>,
}

fn defaults(d: &ActionDef) -> Vec<Chord> {
    d.default.iter().filter_map(|s| Chord::parse(s)).collect()
}

impl Keymap {
    /// `<settings folder>/keys.toml`.
    pub fn load() -> Keymap {
        Keymap::with_path(&crate::controllers::config_dir().join("keys.toml"))
    }

    pub fn with_path(path: &Path) -> Keymap {
        let mut k = Keymap {
            path: path.to_path_buf(),
            ..Default::default()
        };
        if let Ok(text) = std::fs::read_to_string(path) {
            match parse_file(&text) {
                Ok(m) => k.changed = m,
                Err(e) => k.error = Some(format!("{}: {e}", path.display())),
            }
        }
        k
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The keys of an action now.
    pub fn keys(&self, id: &str) -> Vec<Chord> {
        if let Some(v) = self.changed.get(id) {
            return v.clone();
        }
        find(id).map(defaults).unwrap_or_default()
    }

    pub fn is_changed(&self, id: &str) -> bool {
        self.changed.contains_key(id)
    }

    /// The keys of an action as text ("E", "Ctrl+D / Ctrl+Shift+D",
    /// "no key").
    pub fn label(&self, id: &str) -> String {
        let k = self.keys(id);
        if k.is_empty() {
            "no key".into()
        } else {
            k.iter().map(|c| c.label()).collect::<Vec<_>>().join(" / ")
        }
    }

    /// The actions (other than `id`) that `chord` would collide with
    /// where `id` works.
    pub fn conflicts(&self, id: &str, chord: &Chord) -> Vec<&'static ActionDef> {
        let Some(me) = find(id) else {
            return Vec::new();
        };
        ACTIONS
            .iter()
            .filter(|d| d.id != id && d.scope.overlaps(me.scope))
            .filter(|d| self.keys(d.id).contains(chord))
            .collect()
    }

    /// Give `id` the keys `keys` (the defaults again: not changed).
    pub fn set(&mut self, id: &str, keys: Vec<Chord>) {
        let Some(d) = find(id) else {
            return;
        };
        if keys == defaults(d) {
            self.changed.remove(id);
        } else {
            self.changed.insert(id.to_string(), keys);
        }
    }

    /// `id` takes `chord` (as its only key); with `swap`, the actions
    /// that had it get `id`'s old keys, else they lose it.
    pub fn bind(&mut self, id: &str, chord: Chord, swap: bool) {
        let old = self.keys(id);
        for d in self.conflicts(id, &chord) {
            let mut k: Vec<Chord> = self
                .keys(d.id)
                .into_iter()
                .filter(|c| *c != chord)
                .collect();
            if swap {
                for o in &old {
                    if !k.contains(o) {
                        k.push(o.clone());
                    }
                }
            }
            self.set(d.id, k);
        }
        self.set(id, vec![chord]);
    }

    pub fn reset(&mut self, id: Option<&str>) {
        match id {
            Some(id) => {
                self.changed.remove(id);
            }
            None => self.changed.clear(),
        }
    }

    /// Write `keys.toml` (what differs from the defaults).
    pub fn save(&mut self) -> Result<(), String> {
        let text = file_text(&self.changed);
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// The press `k` in view `v` after the changed keys: a changed key
    /// becomes its action's default key, an action's old default key does
    /// nothing, the rest goes as it came.
    pub fn remap(&self, k: &KeyEvent, v: Option<ViewId>) -> Remap {
        if self.changed.is_empty() {
            return Remap::Pass;
        }
        let Some(c) = Chord::of(k) else {
            return Remap::Pass;
        };
        let here = |d: &ActionDef| match d.scope {
            Scope::Global => true,
            Scope::View(x) => Some(x) == v,
        };
        // A key given to an action: its default.
        for d in ACTIONS.iter().filter(|d| here(d)) {
            if self.changed.get(d.id).is_some_and(|ks| ks.contains(&c)) {
                return match defaults(d).first() {
                    Some(def) if *def == c => Remap::Pass,
                    Some(def) => Remap::As(def.event()),
                    None => Remap::Drop,
                };
            }
        }
        // An action's default key, the action now elsewhere.
        for d in ACTIONS.iter().filter(|d| here(d)) {
            if self.changed.contains_key(d.id) && defaults(d).contains(&c) {
                return Remap::Drop;
            }
        }
        Remap::Pass
    }

    /// The default key press of an action (a MIDI-learned key action).
    pub fn press(id: &str) -> Option<KeyEvent> {
        find(id).and_then(|d| defaults(d).first().map(|c| c.event()))
    }
}

/// `keys.toml`'s text for these changes.
pub fn file_text(changed: &BTreeMap<String, Vec<Chord>>) -> String {
    let mut s = String::from(
        "# NIRUDAW keys: only what differs from the defaults.\n\
         # action = [\"Key\", ...]; [] takes the key away. Keys are\n\
         # Ctrl, Alt, Shift plus a letter, a digit, a symbol, Space, Enter,\n\
         # Tab, Escape, Delete, Insert, Home, End, PageUp, PageDown, the\n\
         # arrows (Left, Right, Up, Down) or F1 to F12.\n\
         # Settings > Keys changes this file; every action and its default\n\
         # is in docs/NIRUDAW.md.\n",
    );
    for (id, keys) in changed {
        let ks: Vec<String> = keys
            .iter()
            .map(|c| {
                format!(
                    "\"{}\"",
                    c.label().replace('\\', "\\\\").replace('"', "\\\"")
                )
            })
            .collect();
        s.push_str(&format!("{id} = [{}]\n", ks.join(", ")));
    }
    s
}

/// Read `keys.toml` (the lines `id = ["Key", ...]`; comments and a
/// `[keys]` header are fine).
pub fn parse_file(text: &str) -> Result<BTreeMap<String, Vec<Chord>>, String> {
    let mut m = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((id, rest)) = line.split_once('=') else {
            return Err(format!("line {}: no '='", n + 1));
        };
        let id = id.trim().trim_matches('"');
        if RETIRED.contains(&id) {
            continue;
        }
        if find(id).is_none() {
            return Err(format!("line {}: no action {id:?}", n + 1));
        }
        let rest = rest.trim();
        let inner = rest
            .strip_prefix('[')
            .and_then(|r| r.split('#').next().map(str::trim))
            .and_then(|r| r.strip_suffix(']'))
            .ok_or_else(|| format!("line {}: expected [\"Key\", ...]", n + 1))?;
        let mut keys = Vec::new();
        let mut cur = String::new();
        let mut in_str = false;
        let mut esc = false;
        for ch in inner.chars() {
            if in_str {
                if esc {
                    cur.push(ch);
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '"' {
                    in_str = false;
                    let c = Chord::parse(&cur)
                        .ok_or_else(|| format!("line {}: unknown key {cur:?}", n + 1))?;
                    keys.push(c);
                    cur.clear();
                } else {
                    cur.push(ch);
                }
            } else if ch == '"' {
                in_str = true;
            }
        }
        m.insert(id.to_string(), keys);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(s: &str) -> KeyEvent {
        Chord::parse(s).unwrap().event()
    }

    #[test]
    fn chords_read_and_write_back() {
        for s in [
            "E",
            "Shift+E",
            "Alt+E",
            "Ctrl+Alt+C",
            "?",
            "+",
            "Ctrl++",
            "F3",
            "Ctrl+Escape",
            "PageDown",
            "Space",
            "Enter",
            ",",
            "[",
        ] {
            let c = Chord::parse(s).unwrap();
            assert_eq!(Chord::parse(&c.label()), Some(c.clone()), "{s}");
            assert_eq!(Chord::of(&c.event()), Some(c), "{s}");
        }
        assert_eq!(Chord::parse("ctrl+esc").unwrap().label(), "Ctrl+Escape");
        assert_eq!(Chord::parse("Shift+?").unwrap().label(), "?");
        assert!(Chord::parse("Hyper+E").is_none());
    }

    #[test]
    fn every_default_key_reads_and_no_two_actions_share_one() {
        for d in ACTIONS {
            for s in d.default {
                assert!(Chord::parse(s).is_some(), "{} {s}", d.id);
            }
        }
        // A view's own key may shadow a global one (R arms, in Live it
        // records the show); within one scope no key is used twice.
        let k = Keymap::default();
        for d in ACTIONS {
            for c in k.keys(d.id) {
                let others: Vec<&str> = k
                    .conflicts(d.id, &c)
                    .iter()
                    .filter(|x| x.scope == d.scope)
                    .map(|x| x.id)
                    .collect();
                assert!(others.is_empty(), "{} {c}: {others:?}", d.id);
            }
        }
    }

    #[test]
    fn the_103_defaults() {
        let k = Keymap::default();
        // W goes to the start like Home (REAPER), and nothing else has W.
        assert_eq!(k.label("to_start"), "Home / W");
        let w = Chord::parse("W").unwrap();
        assert!(k.conflicts("to_start", &w).is_empty());
        // F3 is the Mix view in Live too; panic is Ctrl+Escape.
        assert_eq!(k.label("view_mix"), "F3");
        assert_eq!(k.label("panic"), "Ctrl+Escape");
        assert!(find("live_panic").is_none());
        assert!(ACTIONS
            .iter()
            .all(|d| !(d.scope == LIVE && d.default.contains(&"F3"))));
        assert_eq!(k.label("plugin_open"), "F");
        assert_eq!(k.label("fx_panel"), "Shift+F");
        assert_eq!(k.label("preset_prev"), "Ctrl+Left");
        assert_eq!(k.label("preset_next"), "Ctrl+Right");
        // An old keys.toml with the retired Live panic still reads.
        let m = parse_file("live_panic = [\"F3\"]\nzoom_in = [\"Ctrl+Up\"]").unwrap();
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn a_changed_key_becomes_the_default_and_the_old_one_goes_quiet() {
        let mut k = Keymap::default();
        assert_eq!(k.remap(&press("E"), Some(ViewId::Record)), Remap::Pass);
        k.bind("record", Chord::parse("F9").unwrap(), false);
        assert_eq!(
            k.remap(&press("F9"), Some(ViewId::Record)),
            Remap::As(press("E"))
        );
        assert_eq!(k.remap(&press("E"), Some(ViewId::Record)), Remap::Drop);
        assert_eq!(k.remap(&press("Shift+E"), None), Remap::Pass);
    }

    #[test]
    fn binding_a_used_key_swaps_or_takes_it() {
        let mut k = Keymap::default();
        let r = Chord::parse("R").unwrap();
        assert_eq!(k.conflicts("record", &r)[0].id, "arm");
        k.bind("record", r.clone(), true);
        assert_eq!(k.keys("record"), vec![r.clone()]);
        assert_eq!(k.label("arm"), "E");
        let mut k = Keymap::default();
        k.bind("record", r, false);
        assert_eq!(k.label("arm"), "no key");
        // In another view the same key is free.
        let mut k = Keymap::default();
        assert!(k
            .conflicts("draw", &Chord::parse("Enter").unwrap())
            .is_empty());
        k.reset(None);
    }

    #[test]
    fn the_file_keeps_only_what_changed() {
        let dir = std::env::temp_dir().join(format!("nirudaw-keys-{}", std::process::id()));
        let path = dir.join("keys.toml");
        let mut k = Keymap::with_path(&path);
        k.bind("zoom_in", Chord::parse("Ctrl+Up").unwrap(), false);
        k.set("arm", Vec::new());
        k.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("zoom_in = [\"Ctrl+Up\"]"), "{text}");
        assert!(text.contains("arm = []"), "{text}");
        let back = Keymap::with_path(&path);
        assert!(back.error.is_none());
        assert_eq!(back.label("zoom_in"), "Ctrl+Up");
        assert_eq!(back.label("arm"), "no key");
        assert_eq!(back.label("record"), "E");
        let bad = parse_file("nothing = [\"E\"]");
        assert!(bad.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
