//! The panels that slide over the view inside the window (nothing opens a
//! popup): the project panel, the first-start device chooser, Settings,
//! Export, a new track and the plugin picker. Each panel is drawn
//! immediately and records where its controls are for the next click.
use super::app::PanelKind;
use super::conn::EngineState;
use super::keymap::{self, Chord};
use super::record::edit_key;
use super::view::{Action, Ctx, Mouse, MouseEv};
use super::widgets::{self as w, Glyph};
use crate::ipc::*;
use crate::model::{ClickOut, TimeMode, TrackKind};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::{draw_text_field, TextEdit};
use niruaudio::gui::theme::{Palette, Rgb};
use std::time::{Duration, Instant};

// 1.5.0 loop
mod loopback_page;
// 1.9.0 hw
mod hw_page;
// 1.6.1 outs
mod compare_page;
mod outs_page;
mod soundcheck_page; // 1.20 refs
                     // 1.6.1 mod
mod mod_page;
// 1.6.2 folders
mod tracks_page;
// 1.6.0 ui
mod assist_page;
mod export_page; // 1.11.0 export
#[cfg(test)]
mod hw_shots;
mod io_page; // 1.6.5 io
mod ownsample_page; // 1.19 own instrument
mod projtpl_page;
// 1.19 editx
mod editx_page;
pub use editx_page::{mark_rows, MarkRow, XHit};
mod kits_page; // 1.20 kits
mod strips_page; // 1.8.0 strips // 1.11.0 proj
pub use projtpl_page::save_template_next;
#[cfg(test)]
mod kits_shots;
#[cfg(test)]
mod strips_shots; // 1.8.0 strips // 1.9.0 hw // 1.20 kits
pub use assist_page::{assist_outs, AHit};
pub use export_page::{
    open_on, open_on_clips, open_on_info, open_on_songs, open_on_track, open_on_versions,
    smart_default, take_open_request, Rng as ExportRng, Source as ExportSource,
};
pub use kits_page::KHit; // 1.20 kits
pub use strips_page::SHit; // 1.11.0 export

/// What a panel wants done.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelOut {
    Send(ToEngine),
    Op(Op),
    Say(String, bool),
    Select(u32),
    /// Settings > Keys: give an action a key (swap: the actions that had
    /// it get the old keys), or reset one or every action.
    BindKey(&'static str, Chord, bool),
    ResetKeys(Option<&'static str>),
    /// 1.5.2 perf-ui: Settings > Device: RE-MEASURE this machine.
    Remeasure,
    /// 1.6.0 ui: OPEN ASSIST in Settings > ASSIST.
    OpenAssist,
    /// 1.6.2 snap: Settings > TIME: MAGNETIC on or off.
    Magnetic(bool),
    /// 1.6.3 rec: Settings > TIME: audio edits snap to zero crossings.
    Zero(bool),
    /// 1.17 session: Settings > TIME: the SESSION line shown or not.
    SessionLine(bool),
    /// 1.19 mix: Settings > TIME: the CONSOLE's returns right of the
    /// master (false) or only their plate, in track order (true).
    ReturnsPlate(bool),
    // 1.19 editx
    /// COLOUR RULES, ACTION CHAINS: for the frame.
    Ex(super::app::ExOut),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    SaveAs,
    NewName,
    Filter,
    Addr,
    TrackName,
    Artist,
    // 1.20 recover
    /// Settings > Device: the second copy's folder.
    SecondCopy,
    /// 1.6.0 ui: the ASSIST question (or a recipe's goal).
    Ask,
    // 1.6.5 io
    /// Settings > I/O: a channel's name.
    IoName,
    // 1.8.0 strips
    /// STRIPS: the name SAVE AS keeps the channel under.
    StripName,
    // 1.20 kits
    /// STRIP KITS: the name SAVE KIT keeps the tracks under.
    KitName,
    // 1.9.0 hw
    /// HARDWARE INSERT: its name.
    HwName,
    // 1.11.0 proj
    /// SAVE AS TEMPLATE: the project template's name; a template's new
    /// name.
    TplName,
    TplRename,
    // 1.19 export
    /// Export > RELEASE INFO: field `n` (the album's, then per song).
    Rel(u16),
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT: the instrument's name and its zones.
    OwnName,
    OwnZones,
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    /// 1.6.4 click: the click's level, accent, sound and subdivision.
    Click(super::clickset::ClickHit),
    /// 1.6.4 devices: the INPUT DEVICE (None: same as output, else the
    /// device id).
    InputDevice(Option<String>),
    // 1.6.5 io
    /// Settings > I/O: show the outputs (else the inputs).
    IoSide(bool),
    /// Settings > I/O: scroll the channel rows.
    IoScroll(i32),
    /// Settings > I/O: name a channel (inputs, channel).
    IoName(bool, u16),
    /// Settings > I/O: link a channel into a stereo pair, or unlink.
    IoStereo(bool, u16, bool),
    /// Settings > I/O: hide a channel from the menus, or show it.
    IoHide(bool, u16, bool),
    Close,
    /// 1.11.0 nav: a list's scroll bar: the rows in the list and in view.
    ListBar(usize, usize),
    /// The greyed MP3 option (no libmp3lame).
    NoMp3,
    Tab(u8),
    // 1.6.0 ui
    Assist(AHit),
    // 1.6.1 mod
    Mod(mod_page::MHit),
    // 1.8.0 strips
    Strip(SHit),
    // 1.20 kits
    Kit(KHit),
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT's buttons.
    Own(ownsample_page::OHit),
    // 1.20 refs
    Cmp(compare_page::CHit),
    // 1.9.0 hw
    HwI(hw_page::HHit),
    // 1.11.0 proj
    Ptpl(projtpl_page::PHit),
    // 1.19 editx
    Edx(editx_page::XHit),
    Field(Field),
    Save,
    SaveAs,
    Template(Template),
    Open(usize, bool),
    Device(usize),
    Rate(u32),
    Buffer(u32),
    /// 1.16.1 buffer: the RECORD buffer (0: AUTO).
    RecBuffer(u32),
    Cue(Option<(u32, u32)>),
    // 1.6.1 outs
    OutsPage,
    Outs(crate::outs::OutputsChange),
    Latency,
    LatOut,
    // 1.5.0 loop
    LbSecond,
    LbRun,
    LbUse(u32),
    ReampOut,
    ReampIn,
    ReampMake(u32),
    ReampTest,
    // 1.5.1 di
    ScAgain(Option<u32>),
    ScStop,
    LatIn,
    Measure,
    Back,
    Learn(String),
    LearnCancel,
    Lead(bool),
    Follow,
    StopFollow,
    TakeOver,
    Find,
    Peer(usize),
    ClockMode(&'static str),
    ClockPort,
    ClockInMode(&'static str),
    Retro(u32),
    // 1.20 recover: Settings > Device: the second copy's folder on or off.
    SecondCopy(bool),
    // 1.5.2 perf-ui
    Remeasure,
    ClockInPort,
    TimeMode(TimeMode),
    /// 1.6.2 snap
    Magnetic,
    // 1.6.3 rec: the audio editing switches (were in the clip menu).
    Zero,
    /// 1.17 session
    SessionLine,
    /// 1.19 mix
    ReturnsPlate,
    XFades,
    OnTop,
    ClickOut(ClickOut),
    /// Voice cues on or off, and their level.
    Voice,
    VoiceLevel,
    LoopTakes,
    /// Punch (1.4.1): pre-roll, post-roll, crossfade, smart boundaries.
    PunchPre,
    PunchPost,
    PunchXf,
    PunchSmart,
    // 1.5.0 recmode
    RecMode(u8),
    AutoReview,
    // 1.20 free time: Settings > TIME > Record mode: FREE TIME on or off.
    FreeTime,
    Format(ExportFormat),
    /// EXPORT ALBUM: the gap after each song (steps 0, 2, 4 s).
    Gap,
    // 1.11.0 export
    /// The export panel's RANGE, TAIL, RATE, LEVEL, bundles, CHECK.
    Ex(export_page::EHit),
    /// Export stems: a track in or out, or every track in again.
    Stem(u32),
    StemsAll,
    Go,
    Rpp,
    MidiFile,
    MidiOver,
    /// Settings > TIME: record quantize off, 1/16, 1/8 (1.4).
    RecQuantize,
    Kind(u8),
    Pick(usize),
    Stereo(bool),
    /// 1.12.0 bass: the new BASS track's tuning and strings.
    BassTuning(u8),
    BassFive(bool),
    /// 1.12.0 bass sounds: the new BASS track's SOUND (0 DI ONLY, then
    /// `bass_sounds::all()` from 1).
    BassSound(usize),
    Add,
    KeyCapture(&'static str),
    KeyReset(&'static str),
    KeyResetAll,
    KeyLearn(&'static str),
    KeyForget(&'static str),
    KeySwap,
    KeyTake,
    KeyCancel,
    PadsLive(bool),
    /// Presets: star or unstar row k.
    Star(usize),
    /// The new track without a preset (its defaults).
    NoPreset,
    /// Settings > Device: the test page.
    TestPage,
    /// The hardware checklist; a check ("kit:index") ticked or not; every
    /// device's list or only those found.
    CheckPage,
    Check(String),
    ChecksAll,
    /// The lists from this one on.
    ChecksMore(usize),
    /// The test tone on an output (None: off), its level.
    Tone(Option<u32>),
    ToneLevel(f32),
    /// First start: test the device, or go.
    FirstTest,
    FirstGo,
    /// The FX panel: a row (slot index in the chain, the instrument 0 on
    /// instrument tracks), its bypass, its window, its removal.
    Row(usize),
    Bypass(usize),
    OpenSlot(usize),
    Remove(usize),
    SwapInstrument,
    AddFx,
    // 1.6.1 route
    /// The FX panel: row k's KEY chip (its sidechain), and a key picked
    /// for it (None: no key).
    Key(usize),
    KeyPick(Option<u32>),
    Render(bool),
    Unfreeze,
    /// Versions: restore row k.
    Restore(usize),
    /// History: undo (negative) or redo this many steps.
    Steps(i32),
    /// New track > TEMPLATE: delete the user's template k.
    DeleteTemplate(usize),
    /// Project panel: open the versions.
    ShowVersions,
    // 1.5.0 left
    /// Project panel: open DISK AND MEDIA; its buttons.
    ShowDisk,
    DiskRefresh,
    DiskCollect,
    DiskArchive,
    DiskTakes,
    DiskUnused,
    /// Setlist: song k (select), go to it, move it up or down, remove it;
    /// add project k of the list, or the open project.
    Song(usize),
    SongGo(usize),
    SongMove(usize, bool),
    SongRemove(usize),
    SongAdd(usize),
    SongAddThis,
    /// The open project's songs, one entry each.
    SongAddSongs,
    /// Moments: jump to GOOD marker k (in the panel's order), remove it.
    Moment(usize),
    MomentRemove(usize),
    // 1.6.2 folders
    /// TRACKS: select a track, its eye (`HIDE_RECORD` or `HIDE_MIX`),
    /// open or close a folder, SHOW ALL.
    TrackRow(u32),
    TrackEye(u32, u8),
    TrackFold(u32),
    TracksShowAll,
}

pub struct Panels {
    /// 1.5.2 perf-ui: "This machine: 2 cores (4 threads), AVX2, LIGHT
    /// profile" (empty while it is measured).
    pub machine_line: String,
    /// 1.6.0 ui: ASSIST (off by default).
    pub assist: super::assist_ui::AssistUi,
    // 1.6.1 mod
    mods_ui: mod_page::ModUi,
    // 1.8.0 strips
    /// The STRIPS picker and MASTER presets (and their A/B).
    pub strips: super::stripsui::StripsUi,
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT (kept while NIRUDAW runs).
    pub own: ownsample_page::OwnUi,
    strip_name: TextEdit,
    // 1.20 kits
    /// STRIP KITS (its A/B is `strips`'), the SAVE KIT name, and a new
    /// opening (the picked tracks are read at the first draw).
    pub kits: super::kitsui::KitsUi,
    kit_name: TextEdit,
    kits_fresh: bool,
    // 1.9.0 hw
    /// HARDWARE INSERT: the name typed, and to take the insert's when
    /// the panel opens.
    hw_name: TextEdit,
    hw_prefill: bool,
    ask: TextEdit,
    open: Option<PanelKind>,
    /// A panel just closed, sliding out (drawn only, never hit).
    leaving: Option<(PanelKind, Instant)>,
    first_start: bool,
    opened: Instant,
    /// The panel was drawn where it stops (the slide is over).
    settled: bool,
    /// Height the first-start chooser needs (from its last draw).
    modal_h: std::cell::Cell<f32>,
    hits: Vec<(R, Hit)>,
    focus: Option<Field>,
    save_as: TextEdit,
    new_name: TextEdit,
    // 1.11.0 proj
    ptpl: projtpl_page::PtplUi,
    // 1.19 editx
    edx: editx_page::EdxUi,
    filter: TextEdit,
    addr: TextEdit,
    track_name: TextEdit,
    // 1.6.5 io
    /// Settings > I/O: the channel name typed, the side shown, the scroll.
    io_name: TextEdit,
    io: io_page::IoUi,
    /// The artist of an MP3 export (seeded from settings.json).
    artist: TextEdit,
    artist_seeded: bool,
    // 1.20 recover
    /// Settings > Device: the second copy's folder.
    second_copy: TextEdit,
    sel: usize,
    /// New-track preset step: the NO PRESET row is chosen (the default,
    /// so Enter never picks a preset by accident).
    none_sel: bool,
    scroll: usize,
    tab: u8,
    latency_page: bool,
    lat_out: u32,
    lat_in: u32,
    // 1.5.0 loop
    /// The loopback test also tries the next output and input (a second
    /// cable for the group check).
    lb_second: Option<()>,
    /// The reamp panel's output and input.
    reamp_out: u32,
    reamp_in: u32,
    what: ExportWhat,
    format: ExportFormat,
    norm: Option<f32>,
    // 1.11.0 export
    /// The export panel's RANGE, TAIL, rate, dither, LEVEL SONGS.
    ex: export_page::ExportUi,
    /// EXPORT ALBUM: seconds of silence after each song.
    gap: f32,
    /// The setlist page's ADD THIS PROJECT row (for the songs button).
    setlist_add_y: Option<f32>,
    /// Export stems: the tracks left out (none: every track).
    stems_off: std::collections::BTreeSet<u32>,
    kind: u8,
    stereo: bool,
    // 1.12.0 bass
    /// A new BASS track's tuning (0 E, 1 B, 2 F#) and five strings.
    bass_tuning: u8,
    bass_five: bool,
    // 1.12.0 bass sounds
    /// The new BASS track's SOUND (0 DI ONLY, k: sound k - 1) and the
    /// first row its list shows.
    bass_sound: usize,
    bass_sound_scroll: usize,
    /// Settings > Keys: the action waiting for its new key, and a key
    /// that is taken (the action, the key) waiting for swap or cancel.
    capture: Option<&'static str>,
    conflict: Option<(&'static str, Chord)>,
    /// The preset list's favorites and recent presets (of the plugin the
    /// list is for).
    fav: niruaudio::browser::NameList,
    recent: niruaudio::browser::NameList,
    /// Settings > Device: the test page, the tone's level, and when each
    /// MIDI port was last heard (name, messages, when it changed).
    test_page: bool,
    // 1.6.1 outs
    /// Settings > Device > OUTPUTS.
    outs_page: bool,
    /// The hardware checklist (from the test page), what is ticked, and
    /// whether every device's list shows.
    check_page: bool,
    checks: std::collections::BTreeSet<String>,
    checks_all: bool,
    /// The first list shown (MORE steps on when they do not all fit).
    checks_from: usize,
    tone_db: f32,
    midi_seen: Vec<(String, u64, Instant)>,
    /// First start: 0 the device, 1 test or go.
    first_step: u8,
    /// The FX panel: a slot row dragged (from, to).
    chain_drag: Option<(usize, usize)>,
    /// 1.20 refs: COMPARE's loop region being dragged (the overview,
    /// where it began, where it is).
    cmp_drag: Option<(R, f32, f32)>,
    /// 1.11.0 nav: a list's scroll bar thumb held: the bar's trough, the
    /// rows in the list and in view, and the grab point.
    list_drag: Option<(R, usize, usize, f32)>,
    /// 1.6.4 click: Settings, TIME, Click: the slider held.
    click_drag: super::clickset::Drag,
    // 1.6.1 route
    /// The FX panel: the row whose key list is open.
    key_pick: Option<usize>,
    /// Messages for the engine that come from no event (the test page
    /// stops when the panel closes).
    sends: Vec<ToEngine>,
}

/// 1.10.0 console: the track the FX panel shows: a track, or for id 0
/// the master (as a bus named MASTER holding the master's effects), so
/// "+N MORE" on the master opens it like a channel's.
pub fn chain_track(
    p: &crate::model::Project,
    id: u32,
) -> Option<std::borrow::Cow<'_, crate::model::Track>> {
    if id == 0 {
        let mut t = crate::model::Track::new(0, "MASTER", TrackKind::Bus);
        t.fx = p.master.fx.clone();
        return Some(std::borrow::Cow::Owned(t));
    }
    p.track(id).map(|t| std::borrow::Cow::Borrowed(&**t))
}

/// The rows of the FX panel: the instrument first, then the effects.
fn chain_slots(t: &crate::model::Track) -> Vec<&crate::model::Slot> {
    t.slots().collect()
}

/// Where effect `from` goes when it is dropped on row `to` of the FX
/// panel (rows count the instrument first): the index among the effects
/// for `Op::MoveSlot`, None when nothing moves.
pub fn chain_drop(has_instrument: bool, n_fx: usize, from: usize, to: usize) -> Option<usize> {
    let off = usize::from(has_instrument);
    if from < off || n_fx == 0 {
        return None;
    }
    let f = from - off;
    let t = to.saturating_sub(off).min(n_fx - 1);
    (f != t && f < n_fx).then_some(t)
}

/// A known controller by its port name: what it is and what NIRUDAW does
/// with it.
pub fn midi_device_label(port: &str) -> (&'static str, &'static str) {
    let l = port.to_lowercase();
    if l.contains("nirux nanokontrol2") {
        (
            "NIRUX nanoKONTROL2",
            "the NIRUX service port: mixer and transport",
        )
    } else if l.contains("nanokontrol2") {
        ("KORG nanoKONTROL2", "faders, knobs and transport")
    } else if l.contains("mpk mini") || l.contains("mpkmini") {
        ("AKAI MPK mini 3", "keys, pads, knobs K1 to K8, joystick")
    } else if l.contains("fcb") {
        (
            "Behringer FCB1010",
            "pedals: REAPER's layout (record, play, stop)",
        )
    } else if l.contains("umc") {
        (
            "Behringer UMC MIDI in",
            "an FCB1010 or a keyboard through the UMC",
        )
    } else if l.contains("scarlett") || l.contains("focusrite") {
        ("Focusrite MIDI in", "notes and controllers")
    } else if l.contains("mbox") {
        ("Avid Mbox MIDI in", "notes and controllers")
    } else if l.contains("mpc") {
        ("AKAI MPC", "notes and controllers")
    } else {
        ("MIDI input", "notes and controllers")
    }
}

// 1.12.1 bass
/// The section of the whole-channel bass sounds in a NIRUBASS track's
/// preset list.
pub const BASS_SOUNDS: &str = "SOUNDS (WHOLE CHANNEL)";

/// The bass sounds as preset rows (`bass_sounds::all()`, filtered by
/// `query` over the name, category, amp and description).
pub fn bass_sound_rows(query: &str) -> Vec<(String, String, bool)> {
    let words = niruaudio::browser::query_words(query);
    crate::bass_sounds::all()
        .iter()
        .filter(|s| {
            words.is_empty()
                || niruaudio::browser::matches(
                    &words,
                    &format!("{} {} {} {}", s.name, s.category, s.amp, s.description)
                        .to_lowercase(),
                )
        })
        .map(|s| (s.name.clone(), BASS_SOUNDS.to_string(), false))
        .collect()
}

/// A five-pointed star (filled: a favorite; else its outline).
#[allow(clippy::too_many_arguments)]
fn star_mark(c: &mut Canvas, cx: f32, cy: f32, r: f32, col: Rgb, a: f32, filled: bool) {
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|k| {
            let ang = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let rr = if k % 2 == 0 { r } else { r * 0.45 };
            (cx + rr * ang.cos(), cy + rr * ang.sin())
        })
        .collect();
    if filled {
        c.polygon(&pts, col, a);
    } else {
        let mut closed = pts.clone();
        closed.push(pts[0]);
        c.polyline(&closed, col, a, 1.0);
    }
}

/// A device that is the computer's own sound (the laptop alone).
pub fn built_in(d: &DeviceInfo) -> bool {
    crate::devices::is_built_in(&d.name, d.bluetooth)
}

const SLIDE_MS: f32 = 140.0;

// 1.6.5 io
/// SETTINGS > I/O (the device's channels by name).
pub const IO_TAB: u8 = io_page::IO_TAB;

/// The settings tab with the keys.
const KEYS_TAB: u8 = 4;
// 1.6.3 rec
/// SETTINGS > TIME (zero crossings, ON TOP, crossfades).
pub const TIME_TAB: u8 = 3;

thread_local! {
    static NEXT_TAB: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

/// The tab SETTINGS opens on next (a menu's SETTINGS... row).
pub fn settings_tab(t: u8) {
    NEXT_TAB.with(|c| c.set(Some(t)));
}

// 1.6.6 tracks
thread_local! {
    static NEXT_NEW_KIND: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

// 1.12.0 bass
/// NEW TRACK's kinds: INSTRUMENT, AUDIO, BUS, TEMPLATE, BASS.
const NEW_KINDS: usize = 5;

// 1.12.1 bass
/// The tabs' names, in `kind` order.
const NEW_KIND_NAMES: [&str; NEW_KINDS] = ["INSTRUMENT", "AUDIO", "BUS", "TEMPLATE", "BASS"];

/// The line under the tabs.
pub const NEW_KIND_HINT: &str =
    "BASS: NIRUBASS with ready bass sounds (FUNERAL WALL, SLUDGE PICK ...)  ·  Tab: the next kind";

/// What each NIRUBASS voice is for (the list beside its name).
const BASS_VOICES_DOES: [&str; 7] = [
    "Round and heavy: doom, sludge, rock",
    "Click and drive: sludge, post-metal",
    "Growly treble: 70s, prog",
    "Rasp and bite: drive, stoner",
    "Bridge pickup growl: post-rock",
    "Dark, thuddy, short: classic doom, 70s",
    "Mwah and glides: ambient, drone",
];

/// The kind NEW TRACK opens on next (0 INSTRUMENT, 1 AUDIO, 2 BUS, 3
/// TEMPLATE, 4 BASS): FROM TEMPLATE... and NEW BASS TRACK... in Record's
/// empty room.
pub fn new_track_tab(k: u8) {
    NEXT_NEW_KIND.with(|c| c.set(Some(k)));
}

/// What MIDI learn binds for a key action: the engine's own action when
/// there is one ("record"), else the key ("key:zoom_in").
fn learn_name(id: &str) -> String {
    match keymap::find(id).and_then(|d| d.engine) {
        Some(e) => e.to_string(),
        None => format!("key:{id}"),
    }
}

/// The actions MIDI learn offers (the engine's names, `controllers::Action::name`).
fn learn_actions() -> Vec<(String, String)> {
    use crate::controllers::Action as A;
    let mut v = vec![
        A::PlayStop,
        A::Play,
        A::Stop,
        A::Record,
        A::Rewind,
        A::Forward,
        A::Loop,
        A::Click,
        A::CountIn,
        A::RecMode,
        A::Rehearse,
        A::PunchIn,
        A::PunchOut,
        A::PunchClear,
        A::Panic,
        A::PrevPart,
        A::NextPart,
        A::Hold,
        A::LiveRecord,
        A::Undo,
        A::ArmSelected,
        A::Marker,
        A::PrevTrack,
        A::NextTrack,
        A::MasterVolume,
        A::ClickVolume,
    ];
    for i in 0..8 {
        v.push(A::TrackVolume(i));
    }
    v.push(A::Key("preset_prev".into()));
    v.push(A::Key("preset_next".into()));
    v.into_iter()
        .map(|a| {
            if let A::Key(id) = &a {
                let label = if id == "preset_prev" {
                    "PREVIOUS PRESET"
                } else {
                    "NEXT PRESET"
                };
                return (a.name(), label.to_string());
            }
            if let A::TrackVolume(i) = a {
                return (a.name(), format!("TRACK {} VOLUME", i + 1));
            }
            let n = a.name();
            let label = n.replace(['_', ':'], " ").to_uppercase();
            (n, label)
        })
        .collect()
}

impl Default for Panels {
    fn default() -> Self {
        Self::new()
    }
}

impl Panels {
    pub fn new() -> Panels {
        Panels {
            machine_line: String::new(),
            assist: super::assist_ui::AssistUi::new(),
            mods_ui: Default::default(),
            strips: Default::default(),
            own: Default::default(),
            strip_name: TextEdit::new("").with_max_len(40),
            kits: Default::default(),
            kit_name: TextEdit::new("").with_max_len(40),
            kits_fresh: false,
            hw_name: TextEdit::new("").with_max_len(24),
            hw_prefill: false,
            ask: TextEdit::new("").with_max_len(400),
            open: None,
            leaving: None,
            first_start: false,
            opened: Instant::now(),
            settled: true,
            modal_h: std::cell::Cell::new(220.0),
            hits: Vec::new(),
            focus: None,
            save_as: TextEdit::new("").with_max_len(60),
            new_name: TextEdit::new("").with_max_len(60),
            ptpl: Default::default(),
            edx: Default::default(),
            filter: TextEdit::new("").with_max_len(30),
            addr: TextEdit::new("").with_max_len(80),
            track_name: TextEdit::new("").with_max_len(32),
            io_name: TextEdit::new("").with_max_len(crate::iomap::NAME_MAX),
            io: Default::default(),
            artist: TextEdit::new("").with_max_len(60),
            second_copy: TextEdit::new("").with_max_len(400),
            artist_seeded: false,
            sel: 0,
            none_sel: false,
            scroll: 0,
            tab: 0,
            latency_page: false,
            lat_out: 0,
            lat_in: 0,
            lb_second: Some(()),
            reamp_out: 2,
            reamp_in: 0,
            what: ExportWhat::Mix,
            format: ExportFormat::Wav24,
            norm: None,
            ex: Default::default(),
            gap: 0.0,
            setlist_add_y: None,
            stems_off: Default::default(),
            kind: 0,
            stereo: false,
            bass_tuning: 0,
            bass_five: false,
            bass_sound: 0,
            bass_sound_scroll: 0,
            capture: None,
            conflict: None,
            fav: Default::default(),
            recent: Default::default(),
            test_page: false,
            outs_page: false,
            check_page: false,
            checks: super::checklist::load(),
            checks_all: false,
            checks_from: 0,
            tone_db: -24.0,
            midi_seen: Vec::new(),
            first_step: 0,
            chain_drag: None,
            cmp_drag: None,
            list_drag: None,
            click_drag: Default::default(),
            key_pick: None,
            sends: Vec::new(),
        }
    }

    /// Messages for the engine waiting (taken by the frame each turn).
    pub fn take_sends(&mut self) -> Vec<ToEngine> {
        std::mem::take(&mut self.sends)
    }

    fn end_test(&mut self) {
        self.check_page = false;
        if self.test_page {
            self.test_page = false;
            self.sends.push(ToEngine::TestTone {
                out: None,
                level_db: self.tone_db,
            });
            self.sends.push(ToEngine::Test { on: false });
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Clicks outside do not close it (the first-start chooser).
    pub fn modal(&self) -> bool {
        self.first_start && self.open == Some(PanelKind::Devices)
    }

    pub fn sliding(&self) -> bool {
        (self.open.is_some() && !self.settled) || self.leaving.is_some()
    }

    /// 1.6.1 mod: the MODULATORS panel is open and its values moved.
    pub fn mods_moving(&mut self, st: &crate::ipc::Status) -> bool {
        matches!(self.open, Some(PanelKind::Mods { .. })) && self.mods_ui.wants_draw(st)
    }

    /// A closed panel is still sliding out (`draw_leaving` draws it).
    pub fn leaving(&self) -> bool {
        self.leaving.is_some()
    }

    pub fn close(&mut self) {
        if !self.modal() {
            self.end_test();
            // 1.6.5 io: a channel name being typed is kept.
            if let Some((input, ch)) = self.io.editing.take() {
                self.sends.push(ToEngine::SetIo {
                    change: crate::iomap::IoChange::Name {
                        input,
                        ch,
                        name: crate::iomap::clean_name(self.io_name.text()),
                    },
                });
                if self.focus == Some(Field::IoName) {
                    self.focus = None;
                }
            }
            // 1.6.0 ui: a card heard as B goes back to A.
            if matches!(self.open, Some(PanelKind::Assist)) {
                for o in self.assist.end_compare() {
                    if let super::assist_ui::Out::Send(m) = o {
                        self.sends.push(m);
                    }
                }
            }
            // 1.5.1 di: a SOUNDCHECK stops with its panel.
            if matches!(self.open, Some(PanelKind::Soundcheck { .. })) {
                self.sends.push(ToEngine::Soundcheck { tracks: None });
            }
            // 1.20 refs: and COMPARE's tap of the mix.
            if matches!(self.open, Some(PanelKind::Compare)) {
                self.sends.push(compare_page::compare_close());
                self.cmp_drag = None;
            }
            // 1.6.1 mod: and a modulator's LEARN.
            if matches!(self.open, Some(PanelKind::Mods { .. })) {
                self.sends.push(ToEngine::ModLearn { id: None });
                self.mods_ui.pick = None;
            }
            // 1.8.0 strips: an A/B ends with its panel (what was loaded
            // stays).
            if matches!(
                self.open,
                Some(PanelKind::Strips { .. } | PanelKind::MasterPresets | PanelKind::Kits { .. })
            ) {
                self.kits.listen = None;
                for o in self.strips.end_ab() {
                    if let PanelOut::Send(m) = o {
                        self.sends.push(m);
                    }
                }
            }
            // 1.6.6 mix: a REPLACE... closed without a pick is forgotten.
            if matches!(self.open, Some(PanelKind::Picker { .. })) {
                let _ = super::inserts::take_replace(0, None);
            }
            if let Some(k) = self.open.take() {
                // Slides out from where it is (half way in: from there).
                let shown = (self.opened.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS).min(1.0);
                let back = Duration::from_secs_f32((1.0 - shown) * SLIDE_MS / 1000.0);
                let t = Instant::now()
                    .checked_sub(back)
                    .unwrap_or_else(Instant::now);
                self.leaving = Some((k, t));
            }
            self.focus = None;
            self.chain_drag = None;
        }
    }

    /// The panel shows (for the frame: the FX panel of a track).
    pub fn kind(&self) -> Option<&PanelKind> {
        self.open.as_ref()
    }

    /// Open a panel; returns what to ask the engine for.
    pub fn show(&mut self, kind: PanelKind, first_start: bool) -> Vec<ToEngine> {
        if self.open.as_ref() != Some(&kind) {
            self.opened = Instant::now();
            self.settled = false;
        }
        self.leaving = None;
        self.first_start = first_start;
        if first_start {
            self.first_step = 0;
        }
        self.sel = 0;
        self.none_sel = matches!(kind, PanelKind::Presets { slot: 0, .. });
        self.scroll = 0;
        self.latency_page = false;
        self.chain_drag = None;
        if !matches!(kind, PanelKind::Settings) {
            self.end_test();
        } else if let Some(t) = NEXT_TAB.with(|c| c.take()) {
            self.tab = t;
            self.focus = None;
        }
        // 1.11.0 export: EXPORT ALBUM opens on SONGS.
        if matches!(kind, PanelKind::Export) {
            self.export_opened();
        }
        if matches!(kind, PanelKind::NewTrack) {
            if let Some(k) = NEXT_NEW_KIND.with(|c| c.take()) {
                self.kind = k.min(NEW_KINDS as u8 - 1);
            }
        }
        // 1.5.1 di: another panel in its place stops a SOUNDCHECK.
        if matches!(self.open, Some(PanelKind::Soundcheck { .. }))
            && !matches!(kind, PanelKind::Soundcheck { .. })
        {
            self.sends.push(ToEngine::Soundcheck { tracks: None });
        }
        // 1.20 refs: and COMPARE's tap.
        if matches!(self.open, Some(PanelKind::Compare)) && kind != PanelKind::Compare {
            self.sends.push(compare_page::compare_close());
            self.cmp_drag = None;
        }
        self.focus = match kind {
            PanelKind::Picker { .. } | PanelKind::Presets { .. } | PanelKind::Tracks => {
                self.filter.set_text("");
                Some(Field::Filter)
            }
            // 1.8.0 strips: SAVE STRIP AS... opens with the name typed.
            PanelKind::Strips { save, track } => {
                self.filter.set_text("");
                self.strips.opened();
                match (save, track) {
                    (true, Some(_)) => {
                        self.strips.source = super::stripsui::Source::User;
                        self.strips.prefill = true;
                        Some(Field::StripName)
                    }
                    _ => Some(Field::Filter),
                }
            }
            PanelKind::MasterPresets => None,
            // 1.20 kits
            PanelKind::Kits { .. } => {
                self.kits_fresh = true;
                None
            }
            PanelKind::Hw { .. } => {
                self.hw_prefill = true;
                None
            }
            // 1.19 editx
            PanelKind::Notes { tab } => {
                self.notes_opened(tab);
                None
            }
            _ => None,
        };
        if let PanelKind::Presets { plugin, .. } = &kind {
            self.fav = super::presets::favorites(plugin);
            self.recent = super::presets::recent(plugin);
            if let Some(e) = crate::plugins::find(plugin) {
                super::presets::refresh(e);
            }
        }
        let ask = match kind {
            PanelKind::Project => vec![ToEngine::ListProjects],
            PanelKind::Versions => vec![ToEngine::Versions],
            PanelKind::Disk => vec![ToEngine::Disk],
            PanelKind::History => vec![ToEngine::History],
            PanelKind::Setlist => vec![
                ToEngine::Setlist {
                    cmd: crate::ipc::SetlistCmd::Get,
                },
                ToEngine::ListProjects,
            ],
            PanelKind::NewTrack => vec![ToEngine::Templates],
            PanelKind::Devices => vec![ToEngine::Devices],
            PanelKind::Settings => vec![ToEngine::Devices, ToEngine::ClockPorts, ToEngine::Outputs],
            PanelKind::Reamp { .. } => Self::reamp_asks(),
            PanelKind::Soundcheck { track } => soundcheck_page::soundcheck_asks(track),
            PanelKind::Compare => compare_page::compare_asks(),
            _ => Vec::new(),
        };
        self.open = Some(kind);
        ask
    }

    /// Where the panel is: from the right of the view area, sliding in.
    pub fn rect(&self, area: R) -> R {
        let t = (self.opened.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS).min(1.0);
        self.rect_at(area, 1.0 - (1.0 - t) * (1.0 - t))
    }

    /// Draw the panel that is sliding out (nothing once it is gone; the
    /// frame draws in full until then).
    pub fn draw_leaving(&mut self, c: &mut Canvas, area: R, st: &EngineState, ctx: &Ctx) {
        let Some((kind, t0)) = self.leaving.clone() else {
            return;
        };
        let t = t0.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS;
        if t >= 1.0 || self.open.is_some() {
            self.leaving = None;
            return;
        }
        // Ease in on the way out (fast at the end).
        let shown = 1.0 - t * t;
        let (open, focus, settled) = (self.open.take(), self.focus.take(), self.settled);
        self.open = Some(kind);
        let r = self.rect_at(area, shown);
        self.draw(c, r, st, ctx);
        w::on_top(r);
        self.hits.clear();
        self.open = open;
        self.focus = focus;
        self.settled = settled;
    }

    /// The width the open FX panel takes at the left of `area`: the views
    /// move over beside it (a toolbar is never hidden under it). Narrow
    /// windows keep the panel on top of the view.
    pub fn docked_left(&self, area: R) -> f32 {
        match self.open {
            Some(PanelKind::Chain { .. }) if area.w >= 900.0 && !self.modal() => {
                (self.rect(area).right() - area.x).max(0.0)
            }
            _ => 0.0,
        }
    }

    /// Where the panel is when `shown` (0..1) of it is in the view.
    fn rect_at(&self, area: R, shown: f32) -> R {
        if self.modal() {
            let wd = area.w.min(620.0);
            let ht = area.h.min(self.modal_h.get());
            return R::new(area.cx() - wd * 0.5, area.cy() - ht * 0.5, wd, ht);
        }
        if let Some(PanelKind::Chain { .. }) = self.open {
            let wd = 300.0f32.min(area.w);
            return R::new(area.x - wd + wd * shown, area.y, wd, area.h);
        }
        let wide = (self.open == Some(PanelKind::Settings)
            && (self.tab == KEYS_TAB
                || self.tab == io_page::IO_TAB
                || self.tab == editx_page::CHAINS_TAB))
            || self.open == Some(PanelKind::Assist);
        let wd = if wide {
            (area.w * 0.6).clamp(560.0, 820.0).min(area.w)
        } else {
            (area.w * 0.42).clamp(400.0, 560.0).min(area.w)
        };
        R::new(area.right() - wd * shown, area.y, wd, area.h)
    }

    fn hit(&mut self, r: R, h: Hit) {
        self.hits.push((r, h));
    }

    fn btn(&mut self, c: &mut Canvas, r: R, pal: &Palette, label: &str, lit: bool, h: Hit) {
        w::button(c, r, pal, label, false, lit);
        self.hit(r, h);
    }

    fn field(&mut self, c: &mut Canvas, r: R, pal: &Palette, f: Field) {
        let focused = self.focus == Some(f);
        if let Field::Rel(i) = f {
            self.rel_edit(i);
        }
        let ed = match f {
            Field::Rel(i) => &self.ex.rel[i as usize],
            Field::SaveAs => &self.save_as,
            Field::NewName => &self.new_name,
            Field::Filter => &self.filter,
            Field::Addr => &self.addr,
            Field::TrackName => &self.track_name,
            Field::Artist => &self.artist,
            Field::SecondCopy => &self.second_copy,
            Field::Ask => &self.ask,
            Field::IoName => &self.io_name,
            Field::StripName => &self.strip_name,
            Field::KitName => &self.kit_name,
            Field::HwName => &self.hw_name,
            Field::TplName => &self.ptpl.name,
            Field::TplRename => &self.ptpl.rename,
            Field::OwnName => &self.own.name,
            Field::OwnZones => &self.own.zones,
        };
        draw_text_field(
            c,
            r,
            Some(ed),
            "",
            focused,
            focused,
            Default::default(),
            pal,
        );
        self.hit(r, Hit::Field(f));
    }

    fn edit_mut(&mut self, f: Field) -> &mut TextEdit {
        match f {
            Field::Rel(i) => self.rel_edit(i),
            Field::SaveAs => &mut self.save_as,
            Field::NewName => &mut self.new_name,
            Field::Filter => &mut self.filter,
            Field::Addr => &mut self.addr,
            Field::TrackName => &mut self.track_name,
            Field::Artist => &mut self.artist,
            Field::SecondCopy => &mut self.second_copy,
            Field::Ask => &mut self.ask,
            Field::IoName => &mut self.io_name,
            Field::StripName => &mut self.strip_name,
            Field::KitName => &mut self.kit_name,
            Field::HwName => &mut self.hw_name,
            Field::TplName => &mut self.ptpl.name,
            Field::TplRename => &mut self.ptpl.rename,
            Field::OwnName => &mut self.own.name,
            Field::OwnZones => &mut self.own.zones,
        }
    }

    // ------------------------------------------------------------ drawing

    pub fn draw(&mut self, c: &mut Canvas, r: R, st: &EngineState, ctx: &Ctx) {
        let Some(kind) = self.open.clone() else {
            return;
        };
        let pal = ctx.pal;
        self.hits.clear();
        if self.opened.elapsed().as_secs_f32() * 1000.0 >= SLIDE_MS || self.modal() {
            self.settled = true;
        }
        if self.modal() {
            // Dim everything behind the chooser.
            c.rect(
                R::new(0.0, r.y - 4000.0, 20000.0, 20000.0),
                Rgb::BLACK,
                0.55,
            );
        }
        // Shadow, chassis, title.
        c.rect(R::new(r.x - 10.0, r.y, 10.0, r.h), Rgb::BLACK, 0.18);
        c.rect(R::new(r.x - 4.0, r.y, 4.0, r.h), Rgb::BLACK, 0.25);
        w::plate(c, r, pal);
        c.rect(R::new(r.x, r.y, 1.0, r.h), pal.edge, 1.0);
        let title = match &kind {
            PanelKind::Project => "PROJECT",
            PanelKind::Devices => "AUDIO DEVICE",
            PanelKind::Settings => "SETTINGS",
            PanelKind::Export => "EXPORT",
            PanelKind::NewTrack => "NEW TRACK",
            PanelKind::Picker {
                instrument: true, ..
            } => "INSTRUMENT",
            PanelKind::Picker { .. } => "EFFECT",
            PanelKind::Presets { .. } => "PRESETS",
            PanelKind::Chain { .. } => "PLUGINS",
            PanelKind::Versions => "VERSIONS",
            PanelKind::History => "UNDO HISTORY",
            PanelKind::Setlist => "SETLIST",
            PanelKind::Moments => "MARKERS",
            PanelKind::Notes { .. } => "NOTES",
            PanelKind::Disk => "DISK AND MEDIA",
            PanelKind::Reamp { .. } => "REAMP",
            PanelKind::Soundcheck { .. } => "SOUNDCHECK",
            PanelKind::Compare => "COMPARE",
            PanelKind::Assist => "ASSIST",
            PanelKind::Mods { .. } => "MODULATORS",
            PanelKind::Tracks => "TRACKS",
            PanelKind::Strips { .. } => "STRIPS",
            PanelKind::MasterPresets => "MASTER PRESETS",
            PanelKind::Kits { .. } => "STRIP KITS",
            PanelKind::Hw { .. } => "HARDWARE INSERT",
            PanelKind::OwnSample { .. } => "SAMPLE MY INSTRUMENT",
        };
        c.retro_dots(r.x + 16.0, r.y + 14.0, 1.6, 1.0, pal.text, None, title);
        if matches!(kind, PanelKind::Settings) {
            c.text(
                Face::Sans,
                9.0,
                r.right() - 46.0,
                r.y + 16.0,
                Align::Right,
                pal.label,
                0.75,
                &format!("NIRUDAW {}", super::app::VERSION),
            );
        }
        for (k, a) in [1.0f32, 0.7, 0.45].iter().enumerate() {
            c.rect(
                R::new(r.x + 17.0 + k as f32 * 9.0, r.y + 31.0, 7.0, 3.0),
                pal.accent,
                *a,
            );
        }
        if !self.modal() {
            let cr = R::new(r.right() - 36.0, r.y + 10.0, 26.0, 24.0);
            w::glyph_button(c, cr, pal, Glyph::Close, false, false, pal.accent);
            self.hit(cr, Hit::Close);
        }
        let body = R::new(r.x + 16.0, r.y + 46.0, r.w - 32.0, r.h - 58.0);
        match kind {
            PanelKind::Project => self.draw_project(c, body, st, pal),
            PanelKind::Devices => self.draw_devices(c, body, st, pal),
            PanelKind::Settings => self.draw_settings(c, body, st, ctx),
            PanelKind::Export => self.draw_export(c, body, st, ctx),
            PanelKind::NewTrack => self.draw_new_track(c, body, st, pal),
            PanelKind::Picker { instrument, .. } => self.draw_picker(c, body, instrument, pal),
            PanelKind::Presets { slot, plugin } => self.draw_presets(c, body, slot, &plugin, ctx),
            PanelKind::Chain { track } => self.draw_chain(c, body, track, ctx),
            PanelKind::Versions => self.draw_versions(c, body, st, pal),
            PanelKind::History => self.draw_history(c, body, st, pal),
            PanelKind::Setlist => {
                self.draw_setlist(c, body, st, pal);
                self.draw_setlist_songs(c, body, ctx);
            }
            PanelKind::Moments => self.draw_markers(c, body, ctx),
            PanelKind::Notes { .. } => self.draw_notes(c, body, ctx),
            PanelKind::Disk => self.draw_disk(c, body, st, ctx),
            PanelKind::Reamp { track } => self.draw_reamp(c, body, track, st, ctx),
            PanelKind::Soundcheck { track } => self.draw_soundcheck(c, body, track, st, ctx),
            PanelKind::Compare => self.draw_compare(c, body, st, ctx),
            PanelKind::Assist => self.draw_assist(c, body, st, ctx),
            PanelKind::Mods { track } => self.draw_mods(c, body, track, st, ctx),
            PanelKind::Tracks => self.draw_tracks(c, body, ctx),
            PanelKind::Strips { track, .. } => self.draw_strips(c, body, track, ctx),
            PanelKind::MasterPresets => self.draw_master_presets(c, body, ctx),
            PanelKind::Kits { track } => self.draw_kits(c, body, track, ctx),
            PanelKind::Hw { slot } => self.draw_hw(c, body, slot, st, ctx),
            PanelKind::OwnSample { track } => self.draw_own(c, body, track, st, ctx),
        }
    }

    /// The versions of the open project, newest first, with RESTORE.
    // 1.5.0 left
    /// DISK AND MEDIA: what takes the folder's space, and the tools that
    /// free it, bring outside files in or pack the project.
    fn draw_disk(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        use super::diskpanel as dp;
        let pal = ctx.pal;
        let line = |c: &mut Canvas, y: f32, text: &str, col| {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 14.0),
                Face::Sans,
                9.5,
                Align::Left,
                col,
                1.0,
                text,
            );
        };
        let mut y = b.y;
        self.btn(
            c,
            R::new(b.right() - 80.0, y - 4.0, 80.0, 20.0),
            pal,
            "REFRESH",
            false,
            Hit::DiskRefresh,
        );
        let Some(r) = st.disk.as_ref() else {
            line(c, y, "Reading the project folder ...", pal.label);
            return;
        };
        line(c, y + 2.0, &dp::head(r), pal.text);
        y += 26.0;
        Self::section(c, b.x, y, pal, "Tracks");
        y += 14.0;
        let rows = dp::track_rows(r);
        // Room for the rest of the panel below the tracks.
        let fit = (((b.bottom() - y - 300.0) / 15.0).floor().max(2.0)) as usize;
        if rows.is_empty() {
            line(c, y, "No audio on any track yet.", pal.label);
            y += 15.0;
        }
        for (name, plays, idle) in rows.iter().take(fit) {
            w::text_in(
                c,
                R::new(b.x, y, b.w * 0.34, 14.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.text,
                1.0,
                name,
            );
            w::text_in(
                c,
                R::new(b.x + b.w * 0.35, y, b.w * 0.27, 14.0),
                Face::Mono,
                8.5,
                Align::Left,
                pal.text,
                1.0,
                plays,
            );
            w::text_in(
                c,
                R::new(b.x + b.w * 0.63, y, b.w * 0.37, 14.0),
                Face::Mono,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                idle,
            );
            y += 15.0;
        }
        if rows.len() > fit {
            line(
                c,
                y,
                &format!("{} more tracks", rows.len() - fit),
                pal.label,
            );
            y += 15.0;
        }
        let idle = dp::idle_takes(r);
        if idle > 0 {
            self.btn(
                c,
                R::new(b.x, y + 2.0, 190.0, 22.0),
                pal,
                &format!("DELETE {idle} UNUSED TAKES..."),
                false,
                Hit::DiskTakes,
            );
            y += 28.0;
        }
        y += 8.0;
        Self::section(c, b.x, y, pal, "Audio the project does not use");
        y += 14.0;
        let mut any = false;
        for (text, can) in dp::unused_rows(r) {
            any |= can;
            line(c, y, &text, if can { pal.text } else { pal.label });
            y += 15.0;
        }
        if any {
            self.btn(
                c,
                R::new(b.x, y + 2.0, 190.0, 22.0),
                pal,
                "CLEAN UP UNUSED AUDIO...",
                false,
                Hit::DiskUnused,
            );
            y += 28.0;
        }
        y += 8.0;
        Self::section(c, b.x, y, pal, "Versions");
        y += 14.0;
        line(c, y, &dp::versions_row(r), pal.text);
        y += 15.0;
        for (what, n) in &r.other {
            line(
                c,
                y,
                &format!("{}: {}", what, crate::taketools::size_text(*n)),
                pal.label,
            );
            y += 15.0;
        }
        y += 8.0;
        Self::section(c, b.x, y, pal, "Files from outside the folder");
        y += 14.0;
        line(c, y, &dp::outside_row(r), pal.text);
        y += 15.0;
        for o in r.outside.iter().take(3) {
            line(
                c,
                y,
                &format!("{}  ({} on {})", o.path, o.plugin, o.track),
                pal.label,
            );
            y += 14.0;
        }
        if !r.outside.is_empty() {
            self.btn(
                c,
                R::new(b.x, y + 2.0, 190.0, 22.0),
                pal,
                "COLLECT INTO THE PROJECT",
                false,
                Hit::DiskCollect,
            );
            y += 28.0;
        }
        y += 8.0;
        Self::section(c, b.x, y, pal, "Archive");
        y += 14.0;
        for t in [
            "A copy beside your projects with only what this project uses,",
            "the audio as FLAC where that is lossless, no versions, no undo.",
            "It opens like any project and sounds exactly the same.",
        ] {
            line(c, y, t, pal.label);
            y += 14.0;
        }
        self.btn(
            c,
            R::new(b.x, y + 4.0, 190.0, 22.0),
            pal,
            "ARCHIVE THE PROJECT",
            false,
            Hit::DiskArchive,
        );
    }

    fn draw_versions(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        for line in [
            "Every save and, while you work, a copy at most every two minutes.",
            "RESTORE brings one back as an undo step; the project as it is now",
            "is kept as a version first. Older ones are thinned out: all of the",
            "last hour, one an hour for a day, one a day for two weeks.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        y += 8.0;
        let list = R::new(b.x, y, b.w, b.bottom() - y);
        w::well(c, list, pal);
        let Some((vs, now)) = st.versions.as_ref() else {
            c.text(
                Face::Sans,
                10.0,
                list.x + 10.0,
                list.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "Reading ...",
            );
            return;
        };
        if vs.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                list.x + 10.0,
                list.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "No versions yet: they come with saving and autosaving.",
            );
            return;
        }
        let rh = 34.0;
        let rows = ((list.h - 8.0) / rh).floor().max(1.0) as usize;
        self.sel = self.sel.min(vs.len() - 1);
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for (k, v) in vs.iter().enumerate().skip(self.scroll).take(rows) {
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * rh,
                list.w - 8.0,
                rh - 2.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.18);
            }
            let tracks = match v.tracks {
                Some(1) => "1 track".to_string(),
                Some(n) => format!("{n} tracks"),
                None => "unreadable".to_string(),
            };
            let when = crate::project::ago(now.saturating_sub(v.modified));
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 112.0, 16.0),
                Face::Sans,
                11.0,
                Align::Left,
                if k == self.sel { pal.accent } else { pal.text },
                1.0,
                &format!("{when}, {tracks}"),
            );
            let kind = if v.saved { "SAVED" } else { "AUTOSAVE" };
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 19.0, rr.w - 112.0, 12.0),
                Face::Mono,
                8.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("{kind}  {}  {} KB", v.file, v.bytes.div_ceil(1024)),
            );
            self.hit(R::new(rr.x, rr.y, rr.w - 100.0, rr.h), Hit::Pick(k));
            let br = R::new(rr.right() - 92.0, rr.y + 5.0, 88.0, 22.0);
            self.btn(c, br, pal, "RESTORE", k == self.sel, Hit::Restore(k));
        }
        // 1.11.0 nav: a scroll bar when the list is longer than the view.
        self.list_bar(c, list, vs.len(), rows, pal);
    }

    /// The undo history: the steps done (oldest at the top), the point
    /// where the project is now, then the steps that can be redone.
    fn draw_history(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        c.text(
            Face::Sans,
            9.5,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            "Click a step to go back (or forward) to just after it.",
        );
        y += 14.0;
        c.text(
            Face::Sans,
            9.5,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            "Up/Down and Enter too; Ctrl+Z and Ctrl+Shift+Z still work.",
        );
        y += 22.0;
        let list = R::new(b.x, y, b.w, b.bottom() - y);
        w::well(c, list, pal);
        let Some((undo, redo)) = st.history.as_ref() else {
            return;
        };
        // Rows: "the start", every undo step, then the redo steps.
        let n = undo.len() + 1 + redo.len();
        let cur = undo.len();
        let rh = 24.0;
        let rows = ((list.h - 8.0) / rh).floor().max(1.0) as usize;
        self.sel = self.sel.min(n - 1);
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for k in (0..n).skip(self.scroll).take(rows) {
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * rh,
                list.w - 8.0,
                rh - 2.0,
            );
            let (label, done) = if k == 0 {
                ("(as opened)".to_string(), true)
            } else if k <= undo.len() {
                (undo[k - 1].clone(), true)
            } else {
                (redo[k - 1 - undo.len()].clone(), false)
            };
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.18);
            }
            if k == cur {
                c.rrect(R::new(rr.x, rr.y, 3.0, rr.h), 1.5, pal.accent, 1.0);
                w::lamp(c, rr.right() - 12.0, rr.cy(), 3.0, pal, true);
            }
            c.text(
                Face::Mono,
                8.0,
                rr.x + 10.0,
                rr.y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("{k:>2}"),
            );
            w::text_in(
                c,
                R::new(rr.x + 34.0, rr.y + 4.0, rr.w - 60.0, 15.0),
                Face::Sans,
                10.5,
                Align::Left,
                if k == cur { pal.accent } else { pal.text },
                if done { 1.0 } else { 0.45 },
                &label,
            );
            self.hit(rr, Hit::Steps(k as i32 - cur as i32));
        }
        // 1.11.0 nav: a scroll bar when the list is longer than the view.
        self.list_bar(c, list, n, rows, pal);
    }

    /// The setlist: songs in order (NOW, READY, LOADING), their buttons,
    /// and the projects to add.
    /// Beside ADD THIS PROJECT: its songs, one entry each (a project
    /// with songs in its SONGS row).
    fn draw_setlist_songs(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let n = ctx.project.songs.len();
        if n == 0 {
            return;
        }
        let Some(y) = self.setlist_add_y else {
            return;
        };
        let label = format!("ADD ITS {n} SONGS");
        let r = R::new(b.x + 160.0, y, 150.0, 24.0);
        self.btn(c, r, ctx.pal, &label, false, Hit::SongAddSongs);
    }

    fn draw_setlist(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let sl = &st.setlist;
        let mut y = b.y;
        for line in [
            "The songs of the show in order. In Live the next one is made ready",
            "while one plays: Shift+Right goes on, Shift+Left back (FCB1010",
            "PC 19 and 18, MPK bank B pads 2 and 1). Enter or a double click opens.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        y += 6.0;
        Self::section(c, b.x, y, pal, "Setlist");
        y += 14.0;
        let rh = 30.0;
        let avail = b.bottom() - y;
        let list_h = (avail * 0.55).max(rh * 2.0 + 8.0);
        let list = R::new(b.x, y, b.w, list_h);
        w::well(c, list, pal);
        let n = sl.songs.len();
        if n == 0 {
            c.text(
                Face::Sans,
                10.5,
                list.x + 12.0,
                list.y + 12.0,
                Align::Left,
                pal.label,
                1.0,
                "Empty: add this project or one from the list below.",
            );
        }
        let rows = ((list.h - 8.0) / rh).floor().max(1.0) as usize;
        if n > 0 {
            self.sel = self.sel.min(n - 1);
        }
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for k in (0..n).skip(self.scroll).take(rows) {
            let song = &sl.songs[k];
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * rh,
                list.w - 8.0,
                rh - 2.0,
            );
            self.hit(rr, Hit::Song(k));
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.18);
            }
            let now = sl.current == Some(k);
            if now {
                c.rrect(R::new(rr.x, rr.y, 3.0, rr.h), 1.5, pal.accent, 1.0);
            }
            c.text(
                Face::Mono,
                9.0,
                rr.x + 10.0,
                rr.y + 8.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("{:>2}", k + 1),
            );
            let tag = if now {
                "NOW"
            } else if sl.ready == Some(k) {
                "READY"
            } else if sl.loading == Some(k) {
                "LOADING"
            } else if song.missing {
                "MISSING"
            } else {
                ""
            };
            let bw = 30.0;
            let bx = rr.right() - 4.0 * (bw + 4.0);
            w::text_in(
                c,
                R::new(rr.x + 36.0, rr.y + 6.0, bx - rr.x - 110.0, 17.0),
                Face::Sans,
                12.0,
                Align::Left,
                if now { pal.accent } else { pal.text },
                if song.missing { 0.45 } else { 1.0 },
                &song.name.to_uppercase(),
            );
            if !tag.is_empty() {
                let col = match tag {
                    "READY" => Rgb(132, 182, 118),
                    "MISSING" => pal.warn,
                    _ => pal.accent,
                };
                c.text_spaced(
                    Face::Sans,
                    8.0,
                    bx - 10.0,
                    rr.y + 10.0,
                    Align::Right,
                    col,
                    1.0,
                    tag,
                    1.0,
                );
            }
            let bh = rr.h - 6.0;
            for (j, (label, h)) in [
                ("UP", Hit::SongMove(k, true)),
                ("DN", Hit::SongMove(k, false)),
                ("X", Hit::SongRemove(k)),
                ("GO", Hit::SongGo(k)),
            ]
            .into_iter()
            .enumerate()
            {
                let br = R::new(bx + j as f32 * (bw + 4.0), rr.y + 3.0, bw, bh);
                self.btn(c, br, pal, label, false, h);
            }
        }
        // 1.11.0 nav: a scroll bar when the list is longer than the view.
        self.list_bar(c, list, n, rows, pal);
        y = list.bottom() + 8.0;
        let ab = R::new(b.x, y, 150.0, 24.0);
        self.btn(c, ab, pal, "ADD THIS PROJECT", false, Hit::SongAddThis);
        self.setlist_add_y = Some(ab.y);
        y += 34.0;
        Self::section(c, b.x, y, pal, "Projects (click to add)");
        y += 14.0;
        let pl = R::new(b.x, y, b.w, (b.bottom() - y).max(24.0));
        w::well(c, pl, pal);
        let prh = 22.0;
        let prows = ((pl.h - 8.0) / prh).floor().max(0.0) as usize;
        for (k, p) in st.projects.iter().enumerate().take(prows) {
            let rr = R::new(
                pl.x + 4.0,
                pl.y + 4.0 + k as f32 * prh,
                pl.w - 8.0,
                prh - 2.0,
            );
            self.hit(rr, Hit::SongAdd(k));
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 3.0, rr.w - 16.0, 15.0),
                Face::Sans,
                10.5,
                Align::Left,
                pal.text,
                1.0,
                &format!("+  {}", p.name),
            );
        }
    }

    fn section(c: &mut Canvas, x: f32, y: f32, pal: &Palette, text: &str) {
        w::caps(c, x, y, Align::Left, pal, text, 8.0);
    }

    fn draw_project(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        Self::section(c, b.x, y, pal, "This project");
        y += 16.0;
        let name = if st.project.name.is_empty() {
            "no project"
        } else {
            st.project.name.as_str()
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w - 110.0, 22.0),
            Face::Sans,
            13.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("{name}{}", if st.dirty { "  (not saved)" } else { "" }),
        );
        self.btn(
            c,
            R::new(b.right() - 100.0, y, 100.0, 24.0),
            pal,
            "SAVE  Ctrl+S",
            false,
            Hit::Save,
        );
        y += 32.0;
        self.field(c, R::new(b.x, y, b.w - 110.0, 24.0), pal, Field::SaveAs);
        if self.save_as.is_empty() && self.focus != Some(Field::SaveAs) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 6.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "a new name ...",
            );
        }
        self.btn(
            c,
            R::new(b.right() - 100.0, y, 100.0, 24.0),
            pal,
            "SAVE AS",
            false,
            Hit::SaveAs,
        );
        y += 30.0;
        // 1.11.0 proj
        y = self.draw_tpl_save(c, b, y, pal);
        y += 10.0;
        Self::section(c, b.x, y, pal, "New project");
        y += 16.0;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::NewName);
        if self.new_name.is_empty() && self.focus != Some(Field::NewName) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 6.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "name (or leave empty for a dated name)",
            );
        }
        y += 30.0;
        let bw = (b.w - 12.0) / 3.0;
        for (i, (t, label)) in [
            (Template::Empty, "EMPTY"),
            (Template::SynthAndAudio, "SYNTH + AUDIO"),
            (Template::Ensamverk, "ENSAMVERK"),
        ]
        .iter()
        .enumerate()
        {
            self.btn(
                c,
                R::new(b.x + i as f32 * (bw + 6.0), y, bw, 28.0),
                pal,
                label,
                false,
                Hit::Template(*t),
            );
        }
        y += 34.0;
        c.text(
            Face::Sans,
            8.5,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            "ENSAMVERK: drone, melody, pulse, texture and four send busses, parts with hold.",
        );
        y += 18.0;
        // 1.11.0 proj
        y = self.draw_tpl_list(c, b, y, pal);
        y += 4.0;
        Self::section(c, b.x, y, pal, "Open");
        self.btn(
            c,
            R::new(b.right() - 170.0, y - 8.0, 170.0, 22.0),
            pal,
            "VERSIONS OF THIS PROJECT",
            false,
            Hit::ShowVersions,
        );
        self.btn(
            c,
            R::new(b.right() - 290.0, y - 8.0, 114.0, 22.0),
            pal,
            "DISK AND MEDIA",
            false,
            Hit::ShowDisk,
        );
        y += 20.0;
        let list = R::new(b.x, y, b.w, b.bottom() - y);
        w::well(c, list, pal);
        let rows = ((list.h - 8.0) / 34.0).floor().max(1.0) as usize;
        if st.projects.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                list.x + 10.0,
                list.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "No saved projects yet.",
            );
        }
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for (k, p) in st.projects.iter().enumerate().skip(self.scroll).take(rows) {
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * 34.0,
                list.w - 8.0,
                32.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.18);
            }
            let open_w = if p.autosave { 110.0 } else { 0.0 };
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 16.0 - open_w, 16.0),
                Face::Sans,
                11.0,
                Align::Left,
                pal.text,
                1.0,
                &p.name,
            );
            c.text(
                Face::Mono,
                8.0,
                rr.x + 8.0,
                rr.y + 19.0,
                Align::Left,
                pal.label,
                1.0,
                &ago(p.modified),
            );
            self.hit(R::new(rr.x, rr.y, rr.w - open_w, rr.h), Hit::Open(k, false));
            if p.autosave {
                let ar = R::new(rr.right() - 106.0, rr.y + 5.0, 102.0, 22.0);
                self.btn(c, ar, pal, "AUTOSAVE NEWER", true, Hit::Open(k, true));
            }
        }
        // 1.11.0 nav: a scroll bar when the list is longer than the view.
        self.list_bar(c, list, st.projects.len(), rows, pal);
    }

    fn draw_devices(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        if self.first_start && self.first_step == 1 {
            let cur = st
                .devices
                .as_ref()
                .and_then(|d| d.1.clone())
                .map(|d| d.name)
                .unwrap_or_else(|| "the device".into());
            c.text(
                Face::Sans,
                12.0,
                b.x,
                y,
                Align::Left,
                pal.text,
                1.0,
                &format!("Sound: {cur}."),
            );
            y += 18.0;
            for line in [
                "Check it before you start: a tone on each output, a meter on",
                "each input, and a lamp for each MIDI device when you play it.",
            ] {
                c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.label, 1.0, line);
                y += 15.0;
            }
            y += 12.0;
            let bw = (b.w - 10.0) / 2.0;
            self.btn(
                c,
                R::new(b.x, y, bw, 32.0),
                pal,
                "TEST SOUND AND MIDI",
                false,
                Hit::FirstTest,
            );
            self.btn(
                c,
                R::new(b.x + bw + 10.0, y, bw, 32.0),
                pal,
                "START  (Enter)",
                true,
                Hit::FirstGo,
            );
            y += 40.0;
            let want = ((y - b.y) + 52.0).max(150.0);
            if (want - self.modal_h.get()).abs() > 1.0 {
                self.modal_h.set(want);
                self.settled = false;
            }
            return;
        }
        if self.first_start {
            c.text(
                Face::Sans,
                12.0,
                b.x,
                y,
                Align::Left,
                pal.text,
                1.0,
                "Choose the sound device to play and record with.",
            );
            y += 18.0;
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "The computer alone works too. You can change it later in Settings.",
            );
            y += 26.0;
        }
        y = self.device_list(c, R::new(b.x, y, b.w, b.bottom() - y), st, pal);
        if self.first_start {
            // The chooser is as tall as what it shows.
            let want = ((y - b.y) + 46.0 + 24.0).max(200.0);
            if (want - self.modal_h.get()).abs() > 1.0 {
                self.modal_h.set(want);
                // Drawn again at the new size.
                self.settled = false;
            }
        }
    }

    /// 1.6.4 devices: the INPUT DEVICE row (SAME AS OUTPUT or another
    /// device with inputs, JACK only) and, when the device in use has no
    /// inputs, the hint. Returns the y below.
    fn input_device_row(
        &mut self,
        c: &mut Canvas,
        b: R,
        y: f32,
        st: &EngineState,
        pal: &Palette,
    ) -> f32 {
        let Some((list, Some(cur), _)) = &st.devices else {
            return y;
        };
        let mut y = y;
        c.text(
            Face::Sans,
            10.0,
            b.x,
            y + 5.0,
            Align::Left,
            pal.label,
            1.0,
            "INPUT",
        );
        let choices = crate::devices::input_choices(list, cur);
        let y0 = y;
        let mut x = b.x + 70.0;
        self.btn(
            c,
            R::new(x, y, 140.0, 22.0),
            pal,
            "SAME AS OUTPUT",
            cur.input_device.is_none(),
            Hit::InputDevice(None),
        );
        x += 146.0;
        if choices.is_empty() {
            // 1.6.5 io: says the same as the list (ALSA devices with
            // inputs record only into themselves).
            let alsa_in = list.iter().any(|d| d.backend == "alsa" && d.inputs > 0);
            let why = if cur.backend != "jack" {
                "ALSA: the device's own inputs only."
            } else if alsa_in {
                "No other JACK device has inputs (an ALSA device records only on its own)."
            } else {
                "No other device has inputs."
            };
            c.text(
                Face::Sans,
                9.0,
                x + 4.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                why,
            );
        }
        for d in choices {
            let label = format!("{} ({} IN)", d.name, d.inputs);
            let bw = (c.text_width(Face::Sans, 9.0, &label.to_uppercase(), 0.6) + 24.0)
                .clamp(90.0, 240.0);
            // Wraps to more rows (at most three in all).
            if x + bw > b.right() {
                if y - y0 >= 56.0 {
                    break;
                }
                x = b.x + 70.0;
                y += 28.0;
            }
            self.btn(
                c,
                R::new(x, y, bw, 22.0),
                pal,
                &label,
                cur.input_device.as_deref() == Some(d.id.as_str()),
                Hit::InputDevice(Some(d.id.clone())),
            );
            x += bw + 6.0;
        }
        y += 28.0;
        if cur.inputs == 0 {
            let wr = R::new(b.x, y, b.w, 26.0);
            c.rrect(wr, 4.0, Rgb(236, 176, 64), 0.15);
            c.rrect_stroke(wr, 4.0, Rgb(236, 176, 64), 0.7, 1.0);
            w::text_in(
                c,
                wr.shrink(6.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.text,
                1.0,
                crate::devices::NO_INPUTS_HINT,
            );
            y += 32.0;
        }
        y
    }

    /// The device list; returns the y below it.
    fn device_list(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) -> f32 {
        let (list, current) = match &st.devices {
            Some((l, cur, _)) => (l.clone(), cur.clone()),
            None => (Vec::new(), None),
        };
        let mut y = b.y;
        if list.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "Looking for devices ...",
            );
            return y + 20.0;
        }
        let rows = list.len().min(((b.h - 40.0) / 42.0).max(1.0) as usize);
        for (k, d) in list.iter().enumerate().take(rows) {
            let rr = R::new(b.x, y, b.w, 38.0);
            let on = current.as_ref().is_some_and(|c| c.id == d.id);
            w::well(c, rr, pal);
            if k == self.sel && self.open == Some(PanelKind::Devices) {
                c.rrect(rr, 4.0, pal.accent, 0.15);
            }
            w::lamp(c, rr.x + 14.0, rr.cy(), 4.0, pal, on);
            w::text_in(
                c,
                R::new(rr.x + 28.0, rr.y + 3.0, rr.w - 40.0, 16.0),
                Face::Sans,
                11.5,
                Align::Left,
                pal.text,
                1.0,
                &d.name,
            );
            let info = format!(
                "{}  ·  {} in, {} out{}",
                d.backend.to_uppercase(),
                d.inputs,
                d.outputs,
                if d.bluetooth {
                    "  ·  BLUETOOTH"
                } else if crate::devices::is_screen(&d.name) {
                    // 1.6.5 io
                    "  ·  HDMI (SCREEN): OUTPUT ONLY"
                } else if d.inputs == 0 {
                    // 1.6.4 devices
                    "  ·  NO INPUTS"
                } else if built_in(d) {
                    "  ·  THE COMPUTER ALONE (LAPTOP)"
                } else {
                    ""
                }
            );
            c.text(
                Face::Sans,
                8.5,
                rr.x + 28.0,
                rr.y + 21.0,
                Align::Left,
                if d.bluetooth {
                    Rgb(236, 176, 64)
                } else {
                    pal.label
                },
                1.0,
                &info,
            );
            self.hit(rr, Hit::Device(k));
            y += 42.0;
        }
        if list.iter().any(|d| d.bluetooth) {
            y += 4.0;
            let wr = R::new(b.x, y, b.w, 34.0);
            c.rrect(wr, 4.0, Rgb(236, 176, 64), 0.15);
            c.rrect_stroke(wr, 4.0, Rgb(236, 176, 64), 0.7, 1.0);
            c.text(
                Face::Sans,
                9.5,
                wr.x + 10.0,
                wr.y + 4.0,
                Align::Left,
                pal.text,
                1.0,
                "Bluetooth: recordings will not line up with the music,",
            );
            c.text(
                Face::Sans,
                9.5,
                wr.x + 10.0,
                wr.y + 18.0,
                Align::Left,
                pal.text,
                1.0,
                "and playing live lags. Fine for listening.",
            );
            y += 40.0;
        }
        y
    }

    /// The tab row: (id, label) in the order drawn, each as wide as its
    /// label needs (1.6.5 io: seven tabs fit a narrow panel).
    fn tabs(&mut self, c: &mut Canvas, b: R, pal: &Palette, names: &[(u8, &str)]) {
        let gap = 4.0;
        let ws: Vec<f32> = names
            .iter()
            .map(|(_, n)| c.text_width(Face::Sans, 9.5, n, 0.6) + 16.0)
            .collect();
        let total: f32 = ws.iter().sum();
        let room = b.w - gap * (names.len() as f32 - 1.0);
        let k = room / total.max(1.0);
        let mut x = b.x;
        for ((id, n), wd) in names.iter().zip(ws) {
            let r = R::new(x, b.y, wd * k, 24.0);
            self.btn(c, r, pal, n, self.tab == *id, Hit::Tab(*id));
            x += wd * k + gap;
        }
    }

    fn draw_settings(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        self.tabs(
            c,
            b,
            pal,
            &[
                (0, "DEVICE"),
                (io_page::IO_TAB, "I/O"),
                (1, "CONTROLLERS"),
                (2, "MIRROR"),
                (3, "TIME"),
                (editx_page::TRACKS_TAB, "TRACKS"),
                (KEYS_TAB, "KEYS"),
                (assist_page::ASSIST_TAB, "ASSIST"),
            ],
        );
        let mut y = b.y + 36.0;
        let s = &st.status;
        match self.tab {
            0 if self.check_page => self.draw_checks(c, b, y, st, pal),
            0 if self.test_page => self.draw_test(c, b, y, st, pal),
            0 if self.outs_page => self.draw_outs(c, b, y, st, pal),
            0 if self.latency_page => self.draw_loopback(c, b, y, st, pal),
            0 => {
                Self::section(c, b.x, y, pal, "Device");
                y += 16.0;
                let ny = self.device_list(
                    c,
                    R::new(b.x, y, b.w, (b.h * 0.42 - 34.0).max(100.0)),
                    st,
                    pal,
                );
                y = ny + 6.0;
                let cur = st.devices.as_ref().and_then(|d| d.1.clone());
                // 1.6.4 devices: where the inputs come from.
                y = self.input_device_row(c, b, y, st, pal);
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "RATE",
                );
                for (k, rate) in [44100u32, 48000, 96000].iter().enumerate() {
                    let r = R::new(b.x + 70.0 + k as f32 * 66.0, y, 62.0, 22.0);
                    self.btn(
                        c,
                        r,
                        pal,
                        &format!("{:.1}k", *rate as f32 / 1000.0).replace(".0k", "k"),
                        s.rate == *rate,
                        Hit::Rate(*rate),
                    );
                }
                y += 28.0;
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "PLAY BUFFER",
                );
                // 1.16.1 buffer: the PLAY size (listening, mixing) and the
                // RECORD size (while a track is armed).
                let play = if s.play_buffer > 0 {
                    s.play_buffer
                } else {
                    s.buffer
                };
                for (k, buf) in [64u32, 128, 256, 512, 1024].iter().enumerate() {
                    let r = R::new(b.x + 70.0 + k as f32 * 54.0, y, 50.0, 22.0);
                    self.btn(
                        c,
                        r,
                        pal,
                        &format!("{buf}"),
                        play == *buf,
                        Hit::Buffer(*buf),
                    );
                }
                y += 28.0;
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "RECORD",
                );
                for (k, buf) in crate::control::REC_BUFFERS.iter().enumerate() {
                    let r = R::new(b.x + 70.0 + k as f32 * 54.0, y, 50.0, 22.0);
                    let label = if *buf == 0 {
                        "AUTO".to_string()
                    } else {
                        format!("{buf}")
                    };
                    self.btn(
                        c,
                        r,
                        pal,
                        &label,
                        s.rec_buffer == *buf,
                        Hit::RecBuffer(*buf),
                    );
                }
                if !s.buffer_line.is_empty() {
                    w::text_in(
                        c,
                        R::new(
                            b.x + 70.0 + 5.0 * 54.0 + 6.0,
                            y,
                            (b.w - 70.0 - 5.0 * 54.0 - 6.0).max(0.0),
                            22.0,
                        ),
                        Face::Sans,
                        9.0,
                        Align::Left,
                        pal.label,
                        1.0,
                        &format!("runs {}", s.buffer),
                    );
                }
                y += 28.0;
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "CUE",
                );
                let outs = cur.as_ref().map(|d| d.outputs).unwrap_or(2);
                let mut x = b.x + 70.0;
                // 1.6.1 outs: the pair in use is lit.
                let cue_now = st.outputs.as_ref().map(|o| o.cue);
                self.btn(
                    c,
                    R::new(x, y, 62.0, 22.0),
                    pal,
                    "OFF",
                    cue_now == Some(None),
                    Hit::Cue(None),
                );
                x += 66.0;
                let mut ch = 2;
                while ch + 1 < outs {
                    // 1.6.5 io: with the pair's name ("3-4 PHONES").
                    let text = io_page::out_pair_text(st.io.as_ref(), ch);
                    let bw = (c.text_width(Face::Sans, 9.0, &text, 0.6) + 16.0).max(62.0);
                    if x + bw > b.right() {
                        break;
                    }
                    self.btn(
                        c,
                        R::new(x, y, bw, 22.0),
                        pal,
                        &text,
                        cue_now == Some(Some((ch, ch + 1))),
                        Hit::Cue(Some((ch, ch + 1))),
                    );
                    x += bw + 4.0;
                    ch += 2;
                }
                y += 36.0;
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 24.0),
                    pal,
                    "TEST >",
                    true,
                    Hit::TestPage,
                );
                self.btn(
                    c,
                    R::new(b.x + 158.0, y, 220.0, 24.0),
                    pal,
                    "LOOPBACK TEST >",
                    false,
                    Hit::Latency,
                );
                // 1.6.1 outs
                y += 30.0;
                self.btn(
                    c,
                    R::new(b.x, y, 378.0, 24.0),
                    pal,
                    "OUTPUTS: CUE MIXES, SPEAKERS, DIM >",
                    false,
                    Hit::OutsPage,
                );
                y += 36.0;
                // Audio retro capture: what the armed inputs played, kept.
                Self::section(
                    c,
                    b.x,
                    y,
                    pal,
                    "Retro capture (Alt+R): the armed inputs kept",
                );
                y += 16.0;
                for (k, secs) in [0u32, 30, 60, 120, 300].iter().enumerate() {
                    let label = if *secs == 0 {
                        "OFF".to_string()
                    } else if *secs < 60 {
                        format!("{secs} S")
                    } else {
                        format!("{} MIN", secs / 60)
                    };
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 66.0, y, 62.0, 22.0),
                        pal,
                        &label,
                        st.retro_secs == *secs,
                        Hit::Retro(*secs),
                    );
                }
                // 1.20 recover: a second copy of every recording.
                y += 34.0;
                Self::section(
                    c,
                    b.x,
                    y,
                    pal,
                    "Second copy while recording (a folder on another disk)",
                );
                y += 16.0;
                if self.focus != Some(Field::SecondCopy) {
                    let now = st.second_copy.clone().unwrap_or_default();
                    if self.second_copy.text() != now {
                        self.second_copy.set_text(&now);
                    }
                }
                self.field(c, R::new(b.x, y, 320.0, 22.0), pal, Field::SecondCopy);
                if self.second_copy.is_empty() && self.focus != Some(Field::SecondCopy) {
                    c.text(
                        Face::Sans,
                        10.0,
                        b.x + 8.0,
                        y + 5.0,
                        Align::Left,
                        pal.label,
                        0.8,
                        "Off: type a folder, e.g. /media/usbdata/rec-copy",
                    );
                }
                self.btn(
                    c,
                    R::new(b.x + 326.0, y, 62.0, 22.0),
                    pal,
                    "USE",
                    st.second_copy.is_some(),
                    Hit::SecondCopy(true),
                );
                self.btn(
                    c,
                    R::new(b.x + 392.0, y, 62.0, 22.0),
                    pal,
                    "OFF",
                    st.second_copy.is_none(),
                    Hit::SecondCopy(false),
                );
                // 1.5.2 perf-ui: what this machine is, and the profile
                // chosen from it.
                y += 34.0;
                Self::section(c, b.x, y, pal, "Performance");
                y += 16.0;
                let line = if self.machine_line.is_empty() {
                    "This machine: measuring...".to_string()
                } else {
                    self.machine_line.clone()
                };
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.text,
                    1.0,
                    &line,
                );
                let bw = 120.0;
                self.btn(
                    c,
                    R::new(b.right() - bw, y, bw, 22.0),
                    pal,
                    "RE-MEASURE",
                    false,
                    Hit::Remeasure,
                );
            }
            1 => {
                // MIDI clock out (to a drum machine or sampler).
                Self::section(c, b.x, y, pal, "MIDI clock out");
                y += 16.0;
                let (mode, port) = match &st.clock_ports {
                    Some((_, cur, mode)) => (mode.as_str(), cur.as_str()),
                    None => ("off", ""),
                };
                for (k, (m, l)) in [
                    ("off", "OFF"),
                    ("leader", "WHEN LEADING"),
                    ("always", "ALWAYS"),
                ]
                .iter()
                .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 112.0, y, 106.0, 24.0),
                        pal,
                        l,
                        mode == *m,
                        Hit::ClockMode(m),
                    );
                }
                y += 30.0;
                let port_label = if port.is_empty() {
                    "TO: ALL HARDWARE OUTPUTS".to_string()
                } else {
                    format!("TO: {}", port.to_uppercase())
                };
                self.btn(
                    c,
                    R::new(b.x, y, b.w.min(330.0), 24.0),
                    pal,
                    &port_label,
                    false,
                    Hit::ClockPort,
                );
                y += 36.0;
                // MIDI clock in: follow a drum machine or sampler.
                Self::section(
                    c,
                    b.x,
                    y,
                    pal,
                    "MIDI clock in: follow an MPC or drum machine",
                );
                y += 16.0;
                let (imode, iport) = match &st.clock_in {
                    Some((_, cur, mode)) => (mode.as_str(), cur.as_str()),
                    None => ("off", ""),
                };
                for (k, (m, l)) in [("off", "OFF"), ("follow", "FOLLOW")].iter().enumerate() {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 82.0, y, 76.0, 24.0),
                        pal,
                        l,
                        imode == *m,
                        Hit::ClockInMode(m),
                    );
                }
                let from = if iport.is_empty() {
                    "FROM: ANY HARDWARE INPUT".to_string()
                } else {
                    format!("FROM: {}", iport.to_uppercase())
                };
                self.btn(
                    c,
                    R::new(b.x + 170.0, y, (b.w - 170.0).clamp(120.0, 300.0), 24.0),
                    pal,
                    &from,
                    false,
                    Hit::ClockInPort,
                );
                y += 36.0;
                Self::section(c, b.x, y, pal, "AKAI MPK mini 3: the pads in the Live view");
                y += 16.0;
                for (k, (on, l)) in [(false, "PLAY NOTES"), (true, "CHOOSE PARTS 1 TO 8")]
                    .iter()
                    .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 176.0, y, 170.0, 24.0),
                        pal,
                        l,
                        st.pads_live == *on,
                        Hit::PadsLive(*on),
                    );
                }
                y += 32.0;
                for line in [
                    "MPK mini 3: the keys play the armed (or selected) instrument, K1 to K8",
                    "its main controls, the joystick bends and modulates. nanoKONTROL2:",
                    "faders, knobs, S, M, R for eight tracks (the eight that hold the",
                    "selected one), the transport, TRACK < > select. Every action and its",
                    "control is in the KEYS tab, with LEARN.",
                ] {
                    c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, line);
                    y += 13.0;
                }
                y += 10.0;
                Self::section(
                    c,
                    b.x,
                    y,
                    pal,
                    "MIDI learn: choose an action, move a control",
                );
                y += 18.0;
                if !s.learning.is_empty() {
                    let lr = R::new(b.x, y, b.w, 26.0);
                    c.rrect(lr, 4.0, pal.accent, 0.2);
                    c.text(
                        Face::Sans,
                        10.0,
                        lr.x + 8.0,
                        lr.y + 7.0,
                        Align::Left,
                        pal.text,
                        1.0,
                        &format!("Waiting for a control: {}", s.learning),
                    );
                    self.btn(
                        c,
                        R::new(lr.right() - 80.0, lr.y + 2.0, 76.0, 22.0),
                        pal,
                        "CANCEL",
                        false,
                        Hit::LearnCancel,
                    );
                    y += 32.0;
                }
                let acts = learn_actions();
                let rows = ((b.bottom() - y) / 24.0).floor().max(1.0) as usize;
                let cols = 2;
                let cw = (b.w - 8.0) / cols as f32;
                for (k, (name, label)) in acts.iter().enumerate() {
                    let col = k / rows;
                    if col >= cols {
                        break;
                    }
                    let row = k % rows;
                    let r = R::new(
                        b.x + col as f32 * (cw + 8.0),
                        y + row as f32 * 24.0,
                        cw,
                        22.0,
                    );
                    w::text_in(
                        c,
                        R::new(r.x + 4.0, r.y, r.w - 64.0, r.h),
                        Face::Sans,
                        9.5,
                        Align::Left,
                        pal.text,
                        1.0,
                        label,
                    );
                    self.btn(
                        c,
                        R::new(r.right() - 58.0, r.y + 1.0, 56.0, 20.0),
                        pal,
                        "LEARN",
                        s.learning == *name,
                        Hit::Learn(name.clone()),
                    );
                }
            }
            2 => {
                Self::section(c, b.x, y, pal, "Mirror: a backup laptop follows this one");
                y += 18.0;
                let mirror = if s.mirror.is_empty() {
                    "INDEPENDENT".to_string()
                } else {
                    s.mirror.clone()
                };
                let lr = R::new(b.x, y, b.w, 34.0);
                w::lcd(c, lr, pal);
                w::lcd_text(
                    c,
                    lr.shrink(6.0),
                    1.6,
                    pal,
                    Align::Left,
                    &mirror
                        .chars()
                        .take(((lr.w - 12.0) / 12.8) as usize)
                        .collect::<String>(),
                );
                y += 44.0;
                let leading = s.mirror.starts_with("LEADING");
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 26.0),
                    pal,
                    if leading { "LEADING: ON" } else { "LEAD: OFF" },
                    leading,
                    Hit::Lead(!leading),
                );
                let following =
                    s.mirror.starts_with("FOLLOW") || s.mirror.starts_with("LEADER LOST");
                self.btn(
                    c,
                    R::new(b.x + 160.0, y, 150.0, 26.0),
                    pal,
                    "TAKE OVER",
                    following,
                    Hit::TakeOver,
                );
                y += 40.0;
                Self::section(c, b.x, y, pal, "Follow a leader");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 26.0),
                    pal,
                    "FIND LEADERS",
                    false,
                    Hit::Find,
                );
                self.btn(
                    c,
                    R::new(b.x + 160.0, y, 150.0, 26.0),
                    pal,
                    "STOP FOLLOWING",
                    false,
                    Hit::StopFollow,
                );
                y += 34.0;
                let list_h = 3.0 * 34.0 + 8.0;
                let lr = R::new(b.x, y, b.w, list_h);
                w::well(c, lr, pal);
                match &st.peers {
                    None => {
                        c.text(
                            Face::Sans,
                            9.5,
                            lr.x + 10.0,
                            lr.y + 10.0,
                            Align::Left,
                            pal.label,
                            1.0,
                            "Press FIND LEADERS to look on the network.",
                        );
                    }
                    Some(l) if l.is_empty() => {
                        c.text(
                            Face::Sans,
                            9.5,
                            lr.x + 10.0,
                            lr.y + 10.0,
                            Align::Left,
                            pal.label,
                            1.0,
                            "No leader found. Is LEAD on there, and the firewall open?",
                        );
                    }
                    Some(l) => {
                        for (k, p) in l.iter().enumerate().take(3) {
                            let rr =
                                R::new(lr.x + 4.0, lr.y + 4.0 + k as f32 * 34.0, lr.w - 8.0, 32.0);
                            w::text_in(
                                c,
                                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 110.0, 16.0),
                                Face::Sans,
                                11.0,
                                Align::Left,
                                pal.text,
                                1.0,
                                &p.name,
                            );
                            c.text(
                                Face::Mono,
                                8.0,
                                rr.x + 8.0,
                                rr.y + 19.0,
                                Align::Left,
                                pal.label,
                                1.0,
                                &format!("{}  {}  {}", p.host, p.addr, p.version),
                            );
                            self.btn(
                                c,
                                R::new(rr.right() - 96.0, rr.y + 5.0, 92.0, 22.0),
                                pal,
                                "FOLLOW",
                                false,
                                Hit::Peer(k),
                            );
                        }
                    }
                }
                y += list_h + 10.0;
                Self::section(c, b.x, y, pal, "Or type the leader's address (ip:port)");
                y += 16.0;
                self.field(c, R::new(b.x, y, b.w - 110.0, 24.0), pal, Field::Addr);
                self.btn(
                    c,
                    R::new(b.right() - 100.0, y, 100.0, 24.0),
                    pal,
                    "FOLLOW",
                    false,
                    Hit::Follow,
                );
                y += 34.0;
                for line in [
                    "Take over makes this laptop independent at once, without stopping.",
                    "Firewall: UDP 47690 open on the follower, TCP 47691 on the leader.",
                ] {
                    c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, line);
                    y += 15.0;
                }
            }
            KEYS_TAB => self.draw_keys(c, b, y, st, ctx),
            // 1.19 editx
            editx_page::TRACKS_TAB => self.draw_tracks_settings(c, b, y, ctx),
            editx_page::CHAINS_TAB => self.draw_chains(c, b, y, ctx),
            io_page::IO_TAB => self.draw_io(c, b, y, st, pal),
            assist_page::ASSIST_TAB => self.draw_assist_settings(c, b, y, ctx),
            _ => {
                let p = ctx.project;
                Self::section(c, b.x, y, pal, "Time");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 26.0),
                    pal,
                    "BARS AND BEATS",
                    p.time.mode == TimeMode::Bars,
                    Hit::TimeMode(TimeMode::Bars),
                );
                self.btn(
                    c,
                    R::new(b.x + 156.0, y, 150.0, 26.0),
                    pal,
                    "FREE TIME",
                    p.time.mode == TimeMode::Free,
                    Hit::TimeMode(TimeMode::Free),
                );
                // 1.6.2 snap
                self.btn(
                    c,
                    R::new(b.x + 312.0, y, 150.0, 26.0),
                    pal,
                    "MAGNETIC SNAP",
                    ctx.ui.magnetic,
                    Hit::Magnetic,
                );
                // 1.17 session: what is left, in the status line.
                self.btn(
                    c,
                    R::new(b.x + 468.0, y, 150.0, 26.0),
                    pal,
                    "SESSION LINE",
                    ctx.ui.session_line,
                    Hit::SessionLine,
                );
                y += 32.0;
                c.text(
                    Face::Sans,
                    9.0,
                    b.x,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "Free time: minutes and seconds, no grid, no click.",
                );
                // 1.19 mix: where the CONSOLE shows its returns.
                self.btn(
                    c,
                    R::new(b.x + 468.0, y - 7.0, 150.0, 22.0),
                    pal,
                    if ctx.ui.returns_plate {
                        "RETURNS: PLATE ONLY"
                    } else {
                        "RETURNS: RIGHT"
                    },
                    !ctx.ui.returns_plate,
                    Hit::ReturnsPlate,
                );
                y += 22.0;
                // 1.6.3 rec: how audio edits and overlaps behave (they
                // were in the clip menu, but they are for every clip).
                Self::section(c, b.x, y, pal, "Audio editing");
                y += 16.0;
                for (k, (label, on, h)) in [
                    ("ZERO CROSSINGS", ctx.ui.zero, Hit::Zero),
                    ("AUTO CROSSFADES", p.xfades, Hit::XFades),
                    ("INSIDE PLAYS ON TOP", p.on_top, Hit::OnTop),
                ]
                .into_iter()
                .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 156.0, y, 150.0, 26.0),
                        pal,
                        label,
                        on,
                        h,
                    );
                }
                y += 32.0;
                w::text_in(
                    c,
                    R::new(b.x, y - 4.0, b.w, 12.0),
                    Face::Sans,
                    9.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "Splits and trims snap to a quiet point; a clip inside another plays over it, crossfaded.",
                );
                y += 22.0;
                Self::section(c, b.x, y, pal, "Click");
                y += 16.0;
                for (k, (o, l)) in [
                    (ClickOut::Main, "MAIN"),
                    (ClickOut::Cue, "CUE"),
                    (ClickOut::Both, "BOTH"),
                ]
                .iter()
                .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 70.0, y, 64.0, 24.0),
                        pal,
                        l,
                        p.click.out == *o,
                        Hit::ClickOut(*o),
                    );
                }
                // Voice cues: the next part a bar before it, the count-in.
                // (1.6.4 click: on the output row, to make room.)
                let vx = b.x + 3.0 * 70.0 + 10.0;
                self.btn(
                    c,
                    R::new(vx, y, 130.0, 24.0),
                    pal,
                    "VOICE CUES",
                    p.click.voice,
                    Hit::Voice,
                );
                self.btn(
                    c,
                    R::new(vx + 136.0, y, 64.0, 24.0),
                    pal,
                    &if p.click.voice_db.abs() < 0.5 {
                        "0 dB".to_string()
                    } else {
                        format!("{:+.0} dB", p.click.voice_db)
                    },
                    false,
                    Hit::VoiceLevel,
                );
                c.text(
                    Face::Sans,
                    9.0,
                    b.x,
                    y + 30.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "The voice says the next part a bar before it and counts in. Right-click the click button for these too.",
                );
                y += 48.0;
                // 1.6.4 click: level, accent, sound, subdivision.
                let (hits, labels, h) = super::clickset::layout(b.x, y, b.w.min(560.0));
                super::clickset::draw(c, pal, &p.click, &hits, &labels, None);
                for (r, h) in hits {
                    self.hit(r, Hit::Click(h));
                }
                y += h + 4.0;
                Self::section(c, b.x, y, pal, "Loop recording");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 220.0, 24.0),
                    pal,
                    if p.click.loop_takes {
                        "A TAKE PER PASS"
                    } else {
                        "LAST PASS REPLACES"
                    },
                    p.click.loop_takes,
                    Hit::LoopTakes,
                );
                let mode = (p.click.midi_over as usize).min(2);
                self.btn(
                    c,
                    R::new(b.x, y + 30.0, 220.0, 24.0),
                    pal,
                    crate::overdub::NAMES[mode],
                    mode != 0,
                    Hit::MidiOver,
                );
                c.text(
                    Face::Sans,
                    9.0,
                    b.x + 230.0,
                    y + 38.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "MIDI recorded over a clip",
                );
                let q = p.click.rec_quantize;
                let qname = match q {
                    q if q <= 0.0 => "RECORD QUANTIZE OFF".to_string(),
                    q if (q - 0.25).abs() < 1e-9 => "RECORD QUANTIZE 1/16".to_string(),
                    q if (q - 0.5).abs() < 1e-9 => "RECORD QUANTIZE 1/8".to_string(),
                    q => format!("RECORD QUANTIZE {q:.3}"),
                };
                self.btn(
                    c,
                    R::new(b.x, y + 60.0, 220.0, 24.0),
                    pal,
                    &qname,
                    q > 0.0,
                    Hit::RecQuantize,
                );
                c.text(
                    Face::Sans,
                    9.0,
                    b.x + 230.0,
                    y + 68.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "Recorded notes land on the grid (also REC Q in Edit)",
                );
                y += 100.0;
                Self::section(c, b.x, y, pal, "Punch");
                y += 16.0;
                let ck = &p.click;
                let bars = |n: u8, what: &str| match n {
                    0 => format!("NO {what}"),
                    1 => format!("{what} 1 BAR"),
                    n => format!("{what} {n} BARS"),
                };
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 24.0),
                    pal,
                    &bars(ck.punch_pre, "PRE-ROLL"),
                    ck.punch_pre > 0,
                    Hit::PunchPre,
                );
                self.btn(
                    c,
                    R::new(b.x + 160.0, y, 150.0, 24.0),
                    pal,
                    &bars(ck.punch_post, "POST-ROLL"),
                    ck.punch_post > 0,
                    Hit::PunchPost,
                );
                self.btn(
                    c,
                    R::new(b.x, y + 30.0, 150.0, 24.0),
                    pal,
                    &format!("CROSSFADE {:.0} MS", ck.punch_xf),
                    true,
                    Hit::PunchXf,
                );
                self.btn(
                    c,
                    R::new(b.x + 160.0, y + 30.0, 150.0, 24.0),
                    pal,
                    "SMART BOUNDARIES",
                    ck.smart,
                    Hit::PunchSmart,
                );
                c.text(
                    Face::Sans,
                    9.0,
                    b.x,
                    y + 62.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "A punch over a clip is a new take on it; boundaries move up to 80 ms to a quiet spot or before an attack.",
                );
                // 1.5.0 recmode: the record mode and AUTO REVIEW.
                let y = y + 80.0;
                Self::section(c, b.x, y, pal, "Record mode");
                let y = y + 16.0;
                let now = crate::recmode::mode(p);
                for (i, m) in crate::recmode::RecMode::ALL.iter().enumerate() {
                    self.btn(
                        c,
                        R::new(b.x + i as f32 * 110.0, y, 104.0, 24.0),
                        pal,
                        m.name(),
                        *m == now,
                        Hit::RecMode(m.index()),
                    );
                }
                self.btn(
                    c,
                    R::new(b.x + 330.0, y, 120.0, 24.0),
                    pal,
                    "AUTO REVIEW",
                    ck.auto_review,
                    Hit::AutoReview,
                );
                // 1.20 free time
                self.btn(
                    c,
                    R::new(b.x + 456.0, y, 120.0, 24.0),
                    pal,
                    "FREE TIME",
                    ck.free_time,
                    Hit::FreeTime,
                );
                let lines = [
                    "FROM CURSOR: recording starts at the play position; the count-in is recorded too, hidden before the clip (drag its left edge out).",
                    "PUNCH RANGE: the range on the ruler (Alt+drag; Alt+click removes it). PUNCH CLIP: the selected clips' span.",
                    "AUTO REVIEW plays a punch once from the pre-roll. REHEARSE (Ctrl+Shift+E) plays the punch without recording.",
                    "FREE TIME: no click or count-in; the selected track guides, and after its take TEMPO FROM PLAYING offers the map (KEEP, DISCARD).",
                ];
                for (k, t) in lines.iter().enumerate() {
                    c.text(
                        Face::Sans,
                        9.0,
                        b.x,
                        y + 32.0 + k as f32 * 13.0,
                        Align::Left,
                        pal.label,
                        1.0,
                        t,
                    );
                }
            }
        }
    }

    /// Settings > Keys: every action, its keys and its controls; click
    /// the keys to give a new one, LEARN for a controller.
    fn draw_keys(&mut self, c: &mut Canvas, b: R, mut y: f32, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let keys = &ctx.ui.keys;
        self.field(
            c,
            R::new(b.x, y, (b.w - 270.0).min(320.0), 24.0),
            pal,
            Field::Filter,
        );
        if self.filter.text().is_empty() && self.focus != Some(Field::Filter) {
            c.text(
                Face::Sans,
                10.0,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                0.8,
                "Search actions and keys",
            );
        }
        self.btn(
            c,
            R::new(b.right() - 120.0, y, 120.0, 24.0),
            pal,
            "RESET ALL",
            false,
            Hit::KeyResetAll,
        );
        // 1.19 editx
        self.btn(
            c,
            R::new(b.right() - 250.0, y, 124.0, 24.0),
            pal,
            "ACTION CHAINS",
            false,
            Hit::Edx(XHit::ChainsPage(true)),
        );
        y += 32.0;
        let note = match &keys.error {
            Some(e) => format!("keys.toml could not be read: {e}"),
            None => format!("Saved in {}", keys.path().display()),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            if keys.error.is_some() {
                pal.warn
            } else {
                pal.label
            },
            1.0,
            &note,
        );
        y += 20.0;
        // A prompt while a key is awaited or taken.
        if let Some(id) = self.capture {
            let label = keymap::find(id).map(|d| d.label).unwrap_or(id);
            let pr = R::new(b.x, y, b.w, 30.0);
            c.rrect(pr, 4.0, pal.accent, 0.22);
            let text = match &self.conflict {
                Some((_, chord)) => {
                    let who: Vec<&str> =
                        keys.conflicts(id, chord).iter().map(|d| d.label).collect();
                    format!("{chord} is used by: {}", who.join(", "))
                }
                None => format!("Press the new key for \"{label}\" (Esc: cancel)"),
            };
            let bw = if self.conflict.is_some() { 230.0 } else { 80.0 };
            w::text_in(
                c,
                R::new(pr.x + 8.0, pr.y, pr.w - bw - 12.0, pr.h),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                &text,
            );
            if self.conflict.is_some() {
                let r1 = R::new(pr.right() - 228.0, pr.y + 4.0, 70.0, 22.0);
                self.btn(c, r1, pal, "SWAP", true, Hit::KeySwap);
                let r2 = R::new(pr.right() - 154.0, pr.y + 4.0, 70.0, 22.0);
                self.btn(c, r2, pal, "TAKE", false, Hit::KeyTake);
            }
            let r3 = R::new(pr.right() - 80.0, pr.y + 4.0, 76.0, 22.0);
            self.btn(c, r3, pal, "CANCEL", false, Hit::KeyCancel);
            y += 36.0;
        }
        if !st.status.learning.is_empty() {
            let lr = R::new(b.x, y, b.w, 26.0);
            c.rrect(lr, 4.0, pal.accent, 0.2);
            c.text(
                Face::Sans,
                10.0,
                lr.x + 8.0,
                lr.y + 7.0,
                Align::Left,
                pal.text,
                1.0,
                "Move a control for it: a pad, a button, a pedal",
            );
            let cr = R::new(lr.right() - 80.0, lr.y + 2.0, 76.0, 22.0);
            self.btn(c, cr, pal, "CANCEL", false, Hit::LearnCancel);
            y += 32.0;
        }
        let q = self.filter.text().trim().to_lowercase();
        let list: Vec<&'static keymap::ActionDef> = keymap::ACTIONS
            .iter()
            .filter(|d| {
                q.is_empty()
                    || d.label.to_lowercase().contains(&q)
                    || d.id.contains(&q)
                    || keys.label(d.id).to_lowercase().contains(&q)
                    || d.scope.name().to_lowercase().contains(&q)
            })
            .collect();
        let row_h = 34.0;
        let rows = (((b.bottom() - y) / row_h).floor() as usize).max(1);
        self.sel = self.sel.min(list.len().saturating_sub(rows));
        let start = self.sel;
        let key_w = 150.0;
        let btn_w = 62.0;
        for (k, d) in list.iter().enumerate().skip(start).take(rows) {
            let ry = y + (k - start) as f32 * row_h;
            let r = R::new(b.x, ry, b.w, row_h - 4.0);
            if (k - start) % 2 == 0 {
                c.rrect(r, 3.0, Rgb::BLACK, 0.12);
            }
            let tx = r.right() - key_w - 2.0 * btn_w - 16.0;
            w::text_in(
                c,
                R::new(r.x + 6.0, r.y + 1.0, tx - r.x - 10.0, 16.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                d.label,
            );
            let name = learn_name(d.id);
            let learned = st
                .bindings
                .iter()
                .find(|b| b.0 == name)
                .map(|b| b.1.clone());
            let def = d
                .engine
                .and_then(crate::controllers::Action::parse)
                .map(|a| crate::controllers::default_label(&a))
                .unwrap_or_default();
            let mut sub = d.scope.name().to_string();
            if let Some(l) = &learned {
                sub.push_str(&format!("  ·  learned: {l}"));
            } else if !def.is_empty() {
                sub.push_str(&format!("  ·  {def}"));
            }
            w::text_in(
                c,
                R::new(r.x + 6.0, r.y + 16.0, tx - r.x - 10.0, 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &sub,
            );
            let lit = self.capture == Some(d.id);
            let label = if lit {
                "PRESS A KEY".to_string()
            } else {
                keys.label(d.id)
            };
            let kr = R::new(tx, r.y + 4.0, key_w, 22.0);
            self.btn(
                c,
                kr,
                pal,
                &label,
                lit || keys.is_changed(d.id),
                Hit::KeyCapture(d.id),
            );
            let learning = st.status.learning == name;
            let lr = R::new(tx + key_w + 6.0, r.y + 4.0, btn_w, 22.0);
            self.btn(c, lr, pal, "LEARN", learning, Hit::KeyLearn(d.id));
            let rr = R::new(tx + key_w + btn_w + 12.0, r.y + 4.0, btn_w, 22.0);
            if keys.is_changed(d.id) {
                self.btn(c, rr, pal, "RESET", false, Hit::KeyReset(d.id));
            } else if learned.is_some() {
                self.btn(c, rr, pal, "FORGET", false, Hit::KeyForget(d.id));
            }
        }
        if list.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y + 8.0,
                Align::Left,
                pal.label,
                1.0,
                "Nothing matches",
            );
        }
    }

    /// The preset rows shown (name, section, favorite).
    fn preset_rows(&self, plugin: &str) -> Vec<(String, String, bool)> {
        let Some(e) = crate::plugins::find(plugin) else {
            return Vec::new();
        };
        let items = super::presets::list(e);
        let mut rows = Vec::new();
        // 1.12.1 bass: a NIRUBASS track's whole-channel sounds first.
        if plugin == crate::bass::SLUG
            && matches!(self.open, Some(PanelKind::Presets { slot, .. }) if slot != 0)
        {
            rows.extend(bass_sound_rows(self.filter.text()));
        }
        rows.extend(super::presets::rows(
            &items,
            &self.fav,
            &self.recent,
            self.filter.text(),
        ));
        rows
    }

    fn draw_presets(&mut self, c: &mut Canvas, b: R, slot: u32, plugin: &str, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        let name = crate::plugins::find(plugin)
            .map(|e| e.name)
            .unwrap_or("PLUGIN");
        let current = ctx
            .project
            .slot(slot)
            .map(|s| super::presets::state_preset(&s.state));
        let head = match &current {
            Some((p, m)) => format!("{name}  ·  {p}{}", if *m { " (changed)" } else { "" }),
            None => format!("{name}  ·  the new track's sound"),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 16.0),
            Face::Sans,
            11.0,
            Align::Left,
            pal.text,
            1.0,
            &head,
        );
        y += 22.0;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::Filter);
        if self.filter.is_empty() {
            c.text(
                Face::Sans,
                9.5,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "type to search ...",
            );
        }
        y += 32.0;
        if slot == 0 {
            self.btn(
                c,
                R::new(b.x, y, b.w, 26.0),
                pal,
                "NO PRESET: THE PLUGIN'S DEFAULT SOUND (INIT)",
                self.none_sel,
                Hit::NoPreset,
            );
            y += 32.0;
        }
        let rows = self.preset_rows(plugin);
        let r = R::new(b.x, y, b.w, b.bottom() - y - 18.0);
        w::well(c, r, pal);
        let rh = 24.0;
        let n = ((r.h - 8.0) / rh).floor().max(1.0) as usize;
        if !rows.is_empty() {
            self.sel = self.sel.min(rows.len() - 1);
        }
        if self.sel >= self.scroll + n {
            self.scroll = self.sel + 1 - n;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        let cur_name = current.as_ref().map(|c| c.0.clone()).unwrap_or_default();
        let bass_on = ctx
            .project
            .slot_track(slot)
            .and_then(|t| t.x.bass_sound.as_ref().map(|m| m.name.clone()));
        for (k, (pn, section, fav)) in rows.iter().enumerate().skip(self.scroll).take(n) {
            let rr = R::new(
                r.x + 4.0,
                r.y + 4.0 + (k - self.scroll) as f32 * rh,
                r.w - 8.0,
                rh - 2.0,
            );
            let chosen = k == self.sel && !(slot == 0 && self.none_sel);
            if chosen {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            let star = R::new(rr.x + 2.0, rr.y, 20.0, rr.h);
            // 1.12.1 bass: a whole-channel sound has no star; the one on
            // the track is lit.
            let sound = section == BASS_SOUNDS;
            if !sound {
                star_mark(
                    c,
                    star.cx(),
                    rr.cy(),
                    5.5,
                    if *fav { pal.accent } else { pal.label },
                    if *fav { 1.0 } else { 0.55 },
                    *fav,
                );
                self.hit(star, Hit::Star(k));
            }
            let on = if sound {
                bass_on.as_deref() == Some(pn.as_str())
            } else {
                *pn == cur_name
            };
            if on {
                w::lamp(c, rr.x + 28.0, rr.cy(), 3.0, pal, true);
            }
            w::text_in(
                c,
                R::new(rr.x + 36.0, rr.y + 3.0, rr.w * 0.62 - 36.0, 16.0),
                Face::Sans,
                10.5,
                Align::Left,
                if on || chosen { pal.accent } else { pal.text },
                1.0,
                pn,
            );
            w::text_in(
                c,
                R::new(rr.x + rr.w * 0.62, rr.y + 5.0, rr.w * 0.38 - 8.0, 13.0),
                Face::Sans,
                8.5,
                Align::Right,
                pal.label,
                1.0,
                &section.to_uppercase(),
            );
            self.hit(R::new(rr.x + 24.0, rr.y, rr.w - 24.0, rr.h), Hit::Pick(k));
        }
        // 1.11.0 nav: a scroll bar when the list is longer than the view.
        self.list_bar(c, r, rows.len(), n, pal);
        if rows.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                r.x + 10.0,
                r.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "Nothing matches.",
            );
        }
        c.text(
            Face::Sans,
            8.5,
            b.x,
            b.bottom() - 12.0,
            Align::Left,
            pal.label,
            1.0,
            "Click: hear it  ·  Enter or double-click: take it and close  ·  star: favorite",
        );
    }

    // 1.6.1 route
    /// The FX panel's key list under a keyed effect's row: NO KEY and every
    /// other track and bus (not the VCA faders); the one in use is lit.
    /// Returns where the next row goes.
    fn draw_key_list(
        &mut self,
        c: &mut Canvas,
        b: R,
        mut y: f32,
        t: &crate::model::Track,
        slot: u32,
        ctx: &Ctx,
    ) -> f32 {
        let pal = ctx.pal;
        let cur = t.x.keys.iter().find(|x| x.slot == slot).map(|x| x.from);
        w::text_in(
            c,
            R::new(b.x + 8.0, y, b.w - 16.0, 13.0),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            1.0,
            "KEY FROM (its sound after its effects, before its fader):",
        );
        y += 15.0;
        let mut items: Vec<(Option<u32>, String)> = vec![(None, "NO KEY (its own input)".into())];
        for x in ctx.project.tracks.iter() {
            if x.id != t.id && x.kind != TrackKind::Vca {
                items.push((Some(x.id), w::track_name(x)));
            }
        }
        let cols = 2usize;
        let bw = (b.w - 16.0 - 4.0) / cols as f32;
        for (i, (id, name)) in items.iter().enumerate() {
            let col = if i == 0 { 0 } else { (i - 1) % cols };
            if i == 1 || (i > 1 && col == 0) {
                y += 22.0;
            }
            let x = b.x + 8.0 + col as f32 * (bw + 4.0);
            let wdt = if i == 0 { b.w - 16.0 } else { bw };
            let r = R::new(x, y, wdt, 20.0);
            w::button(c, r, pal, name, false, *id == cur);
            self.hit(r, Hit::KeyPick(*id));
        }
        y + 28.0
    }

    fn draw_chain(&mut self, c: &mut Canvas, b: R, track: u32, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(t) = chain_track(ctx.project, track).map(|t| t.into_owned()) else {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                b.y,
                Align::Left,
                pal.label,
                1.0,
                "The track is gone.",
            );
            return;
        };
        let mut y = b.y;
        w::text_in(
            c,
            R::new(b.x, y, b.w, 16.0),
            Face::Sans,
            12.0,
            Align::Left,
            w::track_color(t.color, pal),
            1.0,
            &w::track_name(&t),
        );
        y += 22.0;
        if let Some(fz) = &t.frozen {
            let rr = R::new(b.x, y, b.w, 44.0);
            c.rrect(rr, 4.0, Rgb(110, 170, 230), 0.15);
            c.rrect_stroke(rr, 4.0, Rgb(110, 170, 230), 0.7, 1.0);
            let on = ctx
                .project
                .track(fz.audio)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "its render track".into());
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 4.0, rr.w - 16.0, 14.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.text,
                1.0,
                &format!("FROZEN: {on} plays it."),
            );
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 22.0, rr.w - 16.0, 14.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                "Its plugins sleep. Unfreeze to change it.",
            );
            y += 52.0;
        }
        let slots = chain_slots(&t);
        let inst = t.instrument.is_some();
        let rh = 40.0;
        for (k, sl) in slots.iter().enumerate() {
            let rr = R::new(b.x, y, b.w, rh - 4.0);
            // The row first: hits are searched from the last, so the
            // buttons on the row (OPEN, B, remove, swap) win over it.
            self.hit(rr, Hit::Row(k));
            let dragged = self.chain_drag.is_some_and(|(f, _)| f == k);
            w::well(c, rr, pal);
            if k == self.sel {
                c.rrect(rr, 4.0, pal.accent, 0.15);
            }
            if let Some((_, to)) = self.chain_drag {
                if to == k && !dragged {
                    c.rect(R::new(rr.x, rr.y - 3.0, rr.w, 2.0), pal.accent, 0.9);
                }
            }
            let e = crate::plugins::find(&sl.plugin);
            let name = e
                .map(|e| e.name.to_string())
                .unwrap_or_else(|| sl.plugin.to_uppercase());
            // Bypass: lit when the plugin plays.
            let br = R::new(rr.x + 6.0, rr.y + 8.0, 22.0, 20.0);
            w::toggle(
                c,
                br,
                pal,
                if sl.bypass { "B" } else { "" },
                !sl.bypass,
                pal.led,
            );
            self.hit(br, Hit::Bypass(k));
            let (preset, changed) = super::presets::state_preset(&sl.state);
            let is_inst = inst && k == 0;
            w::text_in(
                c,
                R::new(rr.x + 36.0, rr.y + 3.0, rr.w - 120.0, 16.0),
                Face::Sans,
                11.0,
                Align::Left,
                if sl.bypass { pal.label } else { pal.text },
                if dragged { 0.5 } else { 1.0 },
                &name,
            );
            w::text_in(
                c,
                R::new(rr.x + 36.0, rr.y + 19.0, rr.w - 120.0, 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &format!(
                    "{}{preset}{}{}",
                    if is_inst { "INSTRUMENT  ·  " } else { "" },
                    if changed { " (changed)" } else { "" },
                    if sl.bypass {
                        "  ·  BYPASSED"
                    } else if ctx
                        .status
                        .ll_bypassed
                        .iter()
                        .any(|(tr, x)| *tr == track && *x == sl.id)
                    {
                        "  ·  LOW LATENCY: BYPASSED WHILE ARMED"
                    } else {
                        ""
                    }
                ),
            );
            // 1.6.1 route: an effect with a key input shows where its key
            // comes from; a click lists the tracks and busses.
            // 1.10.0 console: the master has no key input.
            let keyable = !is_inst && track != 0 && e.is_some_and(|e| e.sidechain);
            if keyable {
                let from =
                    t.x.keys
                        .iter()
                        .find(|x| x.slot == sl.id)
                        .and_then(|x| ctx.project.track(x.from).map(|f| w::track_name(f)));
                let kr = R::new(rr.right() - 164.0, rr.y + 8.0, 82.0, 20.0);
                let label = match &from {
                    Some(n) => format!("KEY: {n}"),
                    None => "KEY".to_string(),
                };
                w::button(
                    c,
                    kr,
                    pal,
                    &label,
                    false,
                    from.is_some() || self.key_pick == Some(k),
                );
                self.hit(kr, Hit::Key(k));
            }
            let open = ctx.editors.contains(&sl.id);
            let orr = R::new(rr.right() - 78.0, rr.y + 8.0, 44.0, 20.0);
            w::button(c, orr, pal, "OPEN", false, open);
            self.hit(orr, Hit::OpenSlot(k));
            let xr = R::new(rr.right() - 30.0, rr.y + 8.0, 24.0, 20.0);
            if is_inst {
                w::button(c, xr, pal, "", false, false);
                // Swap: two arrows.
                let (cx, cy) = (xr.cx(), xr.cy());
                for (dy, d) in [(-3.0f32, 1.0f32), (3.0, -1.0)] {
                    c.rect(R::new(cx - 5.0, cy + dy - 0.5, 10.0, 1.2), pal.text, 0.9);
                    let tip = cx + 6.0 * d;
                    c.polygon(
                        &[
                            (tip, cy + dy),
                            (tip - 3.5 * d, cy + dy - 2.5),
                            (tip - 3.5 * d, cy + dy + 2.5),
                        ],
                        pal.text,
                        0.9,
                    );
                }
                self.hit(xr, Hit::SwapInstrument);
            } else {
                w::glyph_button(c, xr, pal, Glyph::Close, false, false, pal.accent);
                self.hit(xr, Hit::Remove(k));
            }
            y += rh;
            if self.key_pick == Some(k) && keyable {
                y = self.draw_key_list(c, b, y, &t, sl.id, ctx);
            }
        }
        if slots.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y + 4.0,
                Align::Left,
                pal.label,
                1.0,
                "No plugins yet.",
            );
            y += 24.0;
        }
        y += 4.0;
        self.btn(
            c,
            R::new(b.x, y, b.w, 26.0),
            pal,
            "+ ADD EFFECT",
            false,
            Hit::AddFx,
        );
        y += 34.0;
        if t.kind != TrackKind::Bus {
            Self::section(c, b.x, y, pal, "Render to audio");
            y += 16.0;
            let bw = (b.w - 8.0) / 2.0;
            if t.frozen.is_some() {
                self.btn(
                    c,
                    R::new(b.x, y, b.w, 26.0),
                    pal,
                    "UNFREEZE",
                    true,
                    Hit::Unfreeze,
                );
            } else {
                self.btn(
                    c,
                    R::new(b.x, y, bw, 26.0),
                    pal,
                    "RENDER",
                    false,
                    Hit::Render(false),
                );
                self.btn(
                    c,
                    R::new(b.x + bw + 8.0, y, bw, 26.0),
                    pal,
                    "FREEZE",
                    false,
                    Hit::Render(true),
                );
            }
            y += 32.0;
            for line in [
                "Render: a new audio track plays it, this one is muted.",
                "Freeze: the same, and its plugins sleep (less CPU).",
            ] {
                if y + 12.0 > b.bottom() - 16.0 {
                    break;
                }
                c.text(Face::Sans, 8.5, b.x, y, Align::Left, pal.label, 1.0, line);
                y += 13.0;
            }
        }
        if b.bottom() - 14.0 > y {
            c.text(
                Face::Sans,
                8.5,
                b.x,
                b.bottom() - 12.0,
                Align::Left,
                pal.label,
                1.0,
                "Drag to reorder  ·  double-click: its window  ·  B bypass",
            );
        }
    }

    /// The hardware pass: each found device's checks, ticked by hand.
    fn draw_checks(&mut self, c: &mut Canvas, b: R, mut y: f32, st: &EngineState, pal: &Palette) {
        self.btn(
            c,
            R::new(b.x, y, 80.0, 22.0),
            pal,
            "< BACK",
            false,
            Hit::Back,
        );
        self.btn(
            c,
            R::new(b.x + 88.0, y, 170.0, 22.0),
            pal,
            "EVERY DEVICE",
            self.checks_all,
            Hit::ChecksAll,
        );
        let more_r = R::new(b.x + 266.0, y, 110.0, 22.0);
        y += 32.0;
        let ports: Vec<String> = st
            .test
            .as_ref()
            .map(|t| t.midi.iter().map(|m| m.0.clone()).collect())
            .unwrap_or_default();
        let kits: Vec<&super::checklist::Kit> = if self.checks_all {
            super::checklist::KITS.iter().collect()
        } else {
            super::checklist::present(&st.status.device, &ports)
        };
        if kits.is_empty() {
            c.text(
                Face::Sans,
                10.5,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "No device NIRUDAW has a list for: EVERY DEVICE shows them all.",
            );
            return;
        }
        // Whole lists only; MORE shows the ones that did not fit.
        let from = if self.checks_from < kits.len() {
            self.checks_from
        } else {
            0
        };
        let mut next = None;
        for (ki, k) in kits.iter().enumerate().skip(from) {
            if y + 26.0 + k.checks.len() as f32 * 20.0 > b.bottom() && ki > from {
                next = Some(ki);
                break;
            }
            let done = (0..k.checks.len())
                .filter(|i| self.checks.contains(&format!("{}:{i}", k.key)))
                .count();
            Self::section(
                c,
                b.x,
                y,
                pal,
                &format!("{}  ({done} of {})", k.name, k.checks.len()),
            );
            y += 18.0;
            for (i, line) in k.checks.iter().enumerate() {
                if y + 20.0 > b.bottom() {
                    break;
                }
                let key = format!("{}:{i}", k.key);
                let on = self.checks.contains(&key);
                let r = R::new(b.x, y, b.w, 19.0);
                let bx = R::new(b.x + 2.0, y + 3.0, 13.0, 13.0);
                c.rrect(bx, 2.5, pal.inset, 1.0);
                c.rrect_stroke(bx, 2.5, pal.label, 0.6, 1.0);
                if on {
                    c.polyline(
                        &[
                            (bx.x + 3.0, bx.cy()),
                            (bx.x + 5.5, bx.bottom() - 3.0),
                            (bx.right() - 2.5, bx.y + 2.5),
                        ],
                        pal.accent,
                        1.0,
                        2.0,
                    );
                }
                w::text_in(
                    c,
                    R::new(b.x + 22.0, y, b.w - 24.0, 19.0),
                    Face::Sans,
                    10.0,
                    Align::Left,
                    if on { pal.label } else { pal.text },
                    1.0,
                    line,
                );
                self.hit(r, Hit::Check(key));
                y += 20.0;
            }
            y += 8.0;
        }
        if next.is_some() || from > 0 {
            self.btn(
                c,
                more_r,
                pal,
                if next.is_some() { "MORE >" } else { "< FIRST" },
                false,
                Hit::ChecksMore(next.unwrap_or(0)),
            );
        }
    }

    fn draw_test(&mut self, c: &mut Canvas, b: R, mut y: f32, st: &EngineState, pal: &Palette) {
        self.btn(
            c,
            R::new(b.x, y, 80.0, 22.0),
            pal,
            "< BACK",
            false,
            Hit::Back,
        );
        y += 32.0;
        let test = st.test.clone().unwrap_or_default();
        let dev = st.devices.as_ref().and_then(|d| d.1.clone());
        let outs = if test.outputs > 0 {
            test.outputs
        } else {
            dev.as_ref().map(|d| d.outputs).unwrap_or(2)
        };
        Self::section(c, b.x, y, pal, "Outputs: a tone on one at a time");
        y += 16.0;
        c.text(
            Face::Sans,
            10.0,
            b.x,
            y + 5.0,
            Align::Left,
            pal.label,
            1.0,
            "LEVEL",
        );
        for (k, db) in [-36.0f32, -30.0, -24.0, -18.0, -12.0].iter().enumerate() {
            self.btn(
                c,
                R::new(b.x + 60.0 + k as f32 * 54.0, y, 50.0, 22.0),
                pal,
                &format!("{db:.0}"),
                (self.tone_db - db).abs() < 0.1,
                Hit::ToneLevel(*db),
            );
        }
        y += 28.0;
        let bw = 40.0;
        let per = (((b.w + 4.0) / (bw + 4.0)).floor() as u32).max(1);
        for ch in 0..outs.min(32) {
            let (row, col) = (ch / per, ch % per);
            let r = R::new(
                b.x + col as f32 * (bw + 4.0),
                y + row as f32 * 26.0,
                bw,
                22.0,
            );
            let on = test.tone == Some(ch);
            self.btn(
                c,
                r,
                pal,
                &format!("{}", ch + 1),
                on,
                Hit::Tone(if on { None } else { Some(ch) }),
            );
        }
        y += outs.min(32).div_ceil(per) as f32 * 26.0 + 4.0;
        if test.tone.is_some() {
            self.btn(
                c,
                R::new(b.x, y, 120.0, 22.0),
                pal,
                "STOP THE TONE",
                true,
                Hit::Tone(None),
            );
            y += 28.0;
        }
        y += 6.0;
        Self::section(c, b.x, y, pal, "Inputs");
        y += 16.0;
        let ins = test
            .inputs
            .len()
            .max(dev.as_ref().map(|d| d.inputs as usize).unwrap_or(0));
        if ins == 0 {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "No inputs.",
            );
            y += 18.0;
        } else {
            let mw = 14.0;
            let per = (((b.w + 6.0) / (mw + 6.0)).floor() as usize).max(1);
            let mh = 54.0;
            for i in 0..ins.min(32) {
                let (row, col) = (i / per, i % per);
                let x = b.x + col as f32 * (mw + 6.0);
                let yy = y + row as f32 * (mh + 18.0);
                let v = test.inputs.get(i).copied().unwrap_or(0.0);
                w::meter(c, R::new(x, yy, mw, mh), &[v], &[], pal);
                c.text(
                    Face::Sans,
                    8.0,
                    x + mw / 2.0,
                    yy + mh + 2.0,
                    Align::Center,
                    pal.label,
                    1.0,
                    &format!("{}", i + 1),
                );
            }
            y += ins.min(32).div_ceil(per) as f32 * (mh + 18.0);
        }
        y += 4.0;
        self.btn(
            c,
            R::new(b.x, y, 220.0, 22.0),
            pal,
            "LOOPBACK TEST >",
            false,
            Hit::Latency,
        );
        self.btn(
            c,
            R::new(b.x + 228.0, y, 220.0, 22.0),
            pal,
            "HARDWARE CHECKLIST >",
            false,
            Hit::CheckPage,
        );
        y += 32.0;
        Self::section(c, b.x, y, pal, "MIDI: play something, its lamp blinks");
        y += 16.0;
        let now = Instant::now();
        for (name, n) in &test.midi {
            match self.midi_seen.iter_mut().find(|m| &m.0 == name) {
                Some(m) if m.1 != *n => {
                    m.1 = *n;
                    m.2 = now;
                }
                Some(_) => {}
                None => {
                    self.midi_seen
                        .push((name.clone(), *n, now - std::time::Duration::from_secs(9)))
                }
            }
        }
        if test.midi.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "No MIDI inputs found.",
            );
        }
        for (name, _) in &test.midi {
            if y + 30.0 > b.bottom() {
                break;
            }
            let lit = self
                .midi_seen
                .iter()
                .find(|m| &m.0 == name)
                .is_some_and(|m| now.duration_since(m.2).as_millis() < 160);
            let (what, does) = midi_device_label(name);
            w::lamp(c, b.x + 6.0, y + 12.0, 4.0, pal, lit);
            w::text_in(
                c,
                R::new(b.x + 18.0, y, b.w - 18.0, 14.0),
                Face::Sans,
                10.5,
                Align::Left,
                pal.text,
                1.0,
                &format!("{what}  ·  {name}"),
            );
            w::text_in(
                c,
                R::new(b.x + 18.0, y + 15.0, b.w - 18.0, 12.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                does,
            );
            y += 32.0;
        }
    }

    fn new_track_items() -> Vec<&'static crate::plugins::Entry> {
        crate::plugins::instruments().collect()
    }

    fn draw_new_track(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        // 1.12.1 bass: the kinds as one row of equal tabs in a well, with
        // a line that says what BASS is (it was easy to overlook).
        let bw = (b.w - 8.0 - 6.0 * (NEW_KINDS as f32 - 1.0)) / NEW_KINDS as f32;
        w::well(c, R::new(b.x, y, b.w, 40.0), pal);
        for (k, l) in NEW_KIND_NAMES.iter().enumerate() {
            self.btn(
                c,
                R::new(b.x + 4.0 + k as f32 * (bw + 6.0), y + 4.0, bw, 32.0),
                pal,
                l,
                self.kind == k as u8,
                Hit::Kind(k as u8),
            );
        }
        y += 44.0;
        w::text_in(
            c,
            R::new(b.x + 2.0, y, b.w - 4.0, 14.0),
            Face::Sans,
            9.5,
            Align::Left,
            if self.kind == 4 {
                pal.accent
            } else {
                pal.label
            },
            1.0,
            NEW_KIND_HINT,
        );
        y += 22.0;
        Self::section(c, b.x, y, pal, "Name (optional)");
        y += 16.0;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::TrackName);
        y += 36.0;
        match self.kind {
            4 => self.draw_new_bass(c, b, y, pal),
            0 => {
                Self::section(c, b.x, y, pal, "Instrument  (Up/Down, Enter)");
                y += 16.0;
                let items = Self::new_track_items();
                self.list(
                    c,
                    R::new(b.x, y, b.w, b.bottom() - y),
                    pal,
                    &items
                        .iter()
                        .map(|e| (e.name.to_string(), e.description.to_string()))
                        .collect::<Vec<_>>(),
                );
            }
            3 => {
                Self::section(c, b.x, y, pal, "Template  (Up/Down, Enter)");
                y += 16.0;
                let list: Vec<(String, String)> = st
                    .templates
                    .as_ref()
                    .map(|v| {
                        v.iter()
                            .map(|t| {
                                (
                                    t.name.clone(),
                                    if t.builtin {
                                        t.desc.clone()
                                    } else {
                                        format!("yours: {}", t.desc)
                                    },
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let r = R::new(b.x, y, b.w, b.bottom() - y - 22.0);
                self.list(c, r, pal, &list);
                // A DELETE on the user's template that is chosen.
                if let Some(t) = st.templates.as_ref().and_then(|v| v.get(self.sel)) {
                    if !t.builtin {
                        let rows = ((r.h - 8.0) / 36.0).floor().max(1.0) as usize;
                        if self.sel >= self.scroll && self.sel < self.scroll + rows {
                            let ry = r.y + 4.0 + (self.sel - self.scroll) as f32 * 36.0;
                            let dr = R::new(r.right() - 74.0, ry + 7.0, 66.0, 20.0);
                            self.btn(c, dr, pal, "DELETE", false, Hit::DeleteTemplate(self.sel));
                        }
                    }
                }
                c.text(
                    Face::Sans,
                    8.5,
                    b.x,
                    b.bottom() - 14.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "Save a track as a template from its right-click menu.",
                );
            }
            1 => {
                Self::section(c, b.x, y, pal, "Input");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 140.0, 26.0),
                    pal,
                    "MONO  IN 1",
                    !self.stereo,
                    Hit::Stereo(false),
                );
                self.btn(
                    c,
                    R::new(b.x + 146.0, y, 140.0, 26.0),
                    pal,
                    "STEREO  IN 1/2",
                    self.stereo,
                    Hit::Stereo(true),
                );
                y += 40.0;
                self.btn(
                    c,
                    R::new(b.x, y, b.w, 32.0),
                    pal,
                    "ADD AUDIO TRACK  (Enter)",
                    true,
                    Hit::Add,
                );
            }
            _ => {
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "A bus takes sends from other tracks (reverb, delay).",
                );
                y += 24.0;
                self.btn(
                    c,
                    R::new(b.x, y, b.w, 32.0),
                    pal,
                    "ADD BUS  (Enter)",
                    true,
                    Hit::Add,
                );
            }
        }
    }

    // 1.12.0 bass
    /// NEW TRACK's BASS: NIRUBASS with its voice, tuning and strings
    /// chosen at once.
    fn draw_new_bass(&mut self, c: &mut Canvas, b: R, mut y: f32, pal: &Palette) {
        Self::section(c, b.x, y, pal, "Tuning");
        y += 16.0;
        let tw = (b.w - 12.0) / 3.0;
        for (k, (_, name)) in crate::bass::TUNINGS.iter().enumerate() {
            self.btn(
                c,
                R::new(b.x + k as f32 * (tw + 6.0), y, tw, 26.0),
                pal,
                name,
                self.bass_tuning == k as u8,
                Hit::BassTuning(k as u8),
            );
        }
        y += 32.0;
        let tuning = crate::bass::TUNINGS[self.bass_tuning.min(2) as usize].0;
        for (k, five) in [false, true].iter().enumerate() {
            let n = if *five { 5 } else { 4 };
            let label = format!("{n} STRINGS  {}", crate::bass::strings_text(tuning, n));
            self.btn(
                c,
                R::new(b.x + k as f32 * (b.w / 2.0 + 3.0), y, b.w / 2.0 - 3.0, 26.0),
                pal,
                &label,
                self.bass_five == *five,
                Hit::BassFive(*five),
            );
        }
        y += 38.0;
        // 1.12.0 bass sounds: the voices on the left, the SOUNDS (an amp
        // chain after the bass) on the right, the chosen sound's words
        // under them.
        let vw = ((b.w - 8.0) * 0.42).floor();
        let sx = b.x + vw + 8.0;
        let sw = b.w - vw - 8.0;
        Self::section(c, b.x, y, pal, "Voice  (Up/Down)");
        Self::section(c, sx, y, pal, "Sound  (Page Up/Down)");
        y += 16.0;
        let items: Vec<(String, String)> = nirubass::play::VOICES
            .iter()
            .zip(BASS_VOICES_DOES)
            .map(|(n, d)| (n.to_string(), d.to_string()))
            .collect();
        let lh = (b.bottom() - y - 44.0 - 34.0).max(40.0);
        let lr = R::new(b.x, y, vw, lh);
        self.list(c, lr, pal, &items);
        self.draw_bass_sounds(c, R::new(sx, y, sw, lh), pal);
        // What the sound is, and the pack it needs when it is not here.
        let sounds = crate::bass_sounds::all();
        let (line, warn) = match self.bass_sound.checked_sub(1).and_then(|k| sounds.get(k)) {
            Some(s) => match s.needs_note() {
                Some(n) => (format!("{}. {n}", s.description), true),
                None => (format!("{}. {}", s.description, s.chain()), false),
            },
            None => (
                "DI ONLY: the dry bass. Choose a SOUND for an amp chain after it.".to_string(),
                false,
            ),
        };
        w::text_in(
            c,
            R::new(b.x, lr.bottom() + 6.0, b.w, 28.0),
            Face::Sans,
            9.0,
            Align::Left,
            if warn { pal.warn } else { pal.label },
            1.0,
            &line,
        );
        self.btn(
            c,
            R::new(b.x, lr.bottom() + 42.0, b.w, 32.0),
            pal,
            "ADD BASS TRACK  (Enter)",
            true,
            Hit::Add,
        );
    }

    // 1.12.0 bass sounds
    /// The BASS tab's SOUND list: DI ONLY, then every sound by category,
    /// one row each (name, tuning and amp; NEEDS PACK in the warning
    /// colour when its capture is not here).
    fn draw_bass_sounds(&mut self, c: &mut Canvas, r: R, pal: &Palette) {
        w::well(c, r, pal);
        let sounds = crate::bass_sounds::all();
        let n = sounds.len() + 1;
        let rh = 20.0;
        let rows = ((r.h - 8.0) / rh).floor().max(1.0) as usize;
        self.bass_sound = self.bass_sound.min(n - 1);
        if self.bass_sound >= self.bass_sound_scroll + rows {
            self.bass_sound_scroll = self.bass_sound + 1 - rows;
        } else if self.bass_sound < self.bass_sound_scroll {
            self.bass_sound_scroll = self.bass_sound;
        }
        self.bass_sound_scroll = self.bass_sound_scroll.min(n.saturating_sub(rows));
        for k in self.bass_sound_scroll..(self.bass_sound_scroll + rows).min(n) {
            let rr = R::new(
                r.x + 4.0,
                r.y + 4.0 + (k - self.bass_sound_scroll) as f32 * rh,
                r.w - 8.0,
                rh - 2.0,
            );
            let lit = k == self.bass_sound;
            if lit {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            let (name, what, missing) = match k.checked_sub(1).and_then(|i| sounds.get(i)) {
                Some(s) => (
                    s.name.clone(),
                    format!("{}  {}", s.tuning.name(), s.amp),
                    s.stands_in(),
                ),
                None => ("DI ONLY".to_string(), "no amp".to_string(), false),
            };
            w::text_in(
                c,
                R::new(rr.x + 6.0, rr.y + 2.0, rr.w * 0.45 - 6.0, 14.0),
                Face::Sans,
                10.0,
                Align::Left,
                if lit { pal.accent } else { pal.text },
                1.0,
                &name,
            );
            w::text_in(
                c,
                R::new(rr.x + rr.w * 0.45, rr.y + 3.0, rr.w * 0.55 - 6.0, 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                if missing { pal.warn } else { pal.label },
                1.0,
                &what,
            );
            self.hit(rr, Hit::BassSound(k));
        }
    }

    /// Choose SOUND `k` (0 DI ONLY): the voice, tuning and strings follow
    /// the sound (they can be changed after).
    fn pick_bass_sound(&mut self, k: usize) {
        let sounds = crate::bass_sounds::all();
        self.bass_sound = k.min(sounds.len());
        if let Some(s) = k.checked_sub(1).and_then(|i| sounds.get(i)) {
            self.sel = s.voice;
            self.bass_tuning = s.tuning.index() as u8;
            self.bass_five = s.strings >= 5;
        }
    }

    fn picker_items(&self, instrument: bool) -> Vec<&'static crate::plugins::Entry> {
        let f = self.filter.text().to_lowercase();
        let all: Vec<&'static crate::plugins::Entry> = if instrument {
            crate::plugins::instruments().collect()
        } else {
            // 1.9.0 hw: your own gear as an insert, last.
            crate::plugins::effects()
                .chain(std::iter::once(crate::plugins::hw_entry()))
                .collect()
        };
        all.into_iter()
            .filter(|e| {
                f.is_empty()
                    || e.name.to_lowercase().contains(&f)
                    || e.description.to_lowercase().contains(&f)
                    || e.slug.contains(&f)
            })
            .collect()
    }

    fn draw_picker(&mut self, c: &mut Canvas, b: R, instrument: bool, pal: &Palette) {
        let mut y = b.y;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::Filter);
        if self.filter.is_empty() {
            c.text(
                Face::Sans,
                9.5,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "type to search ...",
            );
        }
        y += 34.0;
        let items: Vec<(String, String)> = self
            .picker_items(instrument)
            .iter()
            .map(|e| (e.name.to_string(), e.description.to_string()))
            .collect();
        self.list(c, R::new(b.x, y, b.w, b.bottom() - y), pal, &items);
    }

    /// 1.11.0 nav: a list's scroll bar at its right (only when it has
    /// more rows than fit).
    fn list_scroll_bar(at: R, n: usize, rows: usize, scroll: usize) -> super::scrollbar::Bar {
        super::scrollbar::Bar::new(at, true, n as f64, rows as f64, scroll as f64)
    }

    /// Draw a list's scroll bar over `list` (`n` rows, `rows` in view)
    /// and make it pressable.
    fn list_bar(&mut self, c: &mut Canvas, list: R, n: usize, rows: usize, pal: &Palette) {
        if n <= rows {
            return;
        }
        let t = super::scrollbar::THICK;
        let at = R::new(
            list.right() - t - 2.0,
            list.y + 4.0,
            t,
            (list.h - 8.0).max(t),
        );
        let bar = Self::list_scroll_bar(at, n, rows, self.scroll);
        bar.draw(c, pal, self.list_drag.is_some());
        self.hits.push((at.grow(1.0), Hit::ListBar(n, rows)));
    }

    /// A press on a list's scroll bar (`hr`: its pressable rectangle).
    fn list_press(&mut self, hr: R, n: usize, rows: usize, y: f32) {
        let at = hr.grow(-1.0);
        let bar = Self::list_scroll_bar(at, n, rows, self.scroll);
        let y = y.clamp(at.y, at.bottom() - 0.01);
        if let Some((hit, pos)) = bar.press(at.cx(), y) {
            self.list_scroll_to(pos, rows);
            if let super::scrollbar::Hit::Thumb { grab } = hit {
                self.list_drag = Some((at, n, rows, grab));
            }
        }
    }

    /// The list scrolled to row `pos`; the selection stays in view (the
    /// lists keep the selected row shown).
    fn list_scroll_to(&mut self, pos: f64, rows: usize) {
        self.scroll = pos.round().max(0.0) as usize;
        let last = self.scroll + rows.max(1) - 1;
        self.sel = self.sel.clamp(self.scroll, last);
    }

    /// A list with a name and a description per row, `sel` lit.
    fn list(&mut self, c: &mut Canvas, r: R, pal: &Palette, items: &[(String, String)]) {
        w::well(c, r, pal);
        let rh = 36.0;
        let rows = ((r.h - 8.0) / rh).floor().max(1.0) as usize;
        if !items.is_empty() {
            self.sel = self.sel.min(items.len() - 1);
        }
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for (k, (name, desc)) in items.iter().enumerate().skip(self.scroll).take(rows) {
            let rr = R::new(
                r.x + 4.0,
                r.y + 4.0 + (k - self.scroll) as f32 * rh,
                r.w - 8.0,
                rh - 2.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 16.0, 16.0),
                Face::Sans,
                11.0,
                Align::Left,
                if k == self.sel { pal.accent } else { pal.text },
                1.0,
                name,
            );
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 18.0, rr.w - 16.0, 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                desc,
            );
            self.hit(rr, Hit::Pick(k));
        }
        // 1.11.0 nav: a scroll bar when the list is longer than the view.
        self.list_bar(c, r, items.len(), rows, pal);
        if items.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                r.x + 10.0,
                r.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "Nothing matches.",
            );
        }
    }

    // ------------------------------------------------------------ input

    pub fn mouse(
        &mut self,
        m: &Mouse,
        r: R,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        match m.ev {
            MouseEv::Down { double, .. } => {
                let found = self
                    .hits
                    .iter()
                    .rev()
                    .find(|(hr, _)| hr.contains(m.x, m.y))
                    .map(|(hr, h)| (*hr, h.clone()));
                // 1.8.0 master: a click on an AMOUNT bar sets it there.
                if let Some((hr, Hit::Strip(SHit::Amount(i)))) = &found {
                    if let Some(o) = self.amount_at(*i, *hr, m.x, ctx) {
                        out.push(o);
                    }
                    return true;
                }
                // 1.20 refs: a drag on COMPARE's overview loops a part.
                if let Some((hr, Hit::Cmp(compare_page::CHit::Song))) = &found {
                    self.compare_press(*hr, m.x);
                    return true;
                }
                if let Some((hr, Hit::Click(h))) = found {
                    let outs = self
                        .click_drag
                        .press(h, hr, m.x, double, &ctx.project.click);
                    click_outs(outs, out);
                    return true;
                }
                // 1.11.0 nav: a list's scroll bar (the thumb drags, the
                // trough pages).
                if let Some((hr, Hit::ListBar(n, rows))) = found {
                    self.list_press(hr, n, rows, m.y);
                    return true;
                }
                let hit = found.map(|(_, h)| h);
                match hit {
                    Some(Hit::Field(f)) => {
                        self.focus = Some(f);
                        let e = self.edit_mut(f);
                        e.press(m.x, m.mods.shift, double);
                    }
                    Some(Hit::Pick(k)) if matches!(self.open, Some(PanelKind::Presets { .. })) => {
                        // A click loads the preset (hear it), a double
                        // click takes it and closes.
                        self.sel = k;
                        self.pick_preset(k, double, ctx, out);
                    }
                    Some(Hit::Row(k)) => {
                        self.sel = k;
                        if double {
                            self.activate(Hit::OpenSlot(k), st, ctx, out);
                        } else {
                            self.chain_drag = Some((k, k));
                        }
                    }
                    Some(h) => {
                        if let Hit::Pick(k) = h {
                            let again = self.sel == k;
                            self.sel = k;
                            if double || again {
                                self.activate(Hit::Pick(k), st, ctx, out);
                            }
                        } else {
                            self.activate(h, st, ctx, out);
                        }
                    }
                    None => self.focus = None,
                }
                true
            }
            MouseEv::Drag if self.cmp_drag.is_some() => self.compare_drag(m.x),
            MouseEv::Up { .. } if self.cmp_drag.is_some() => self.compare_release(st, ctx, out),
            MouseEv::Drag if self.click_drag.held.is_some() => {
                let o = self.click_drag.drag(m.x, &ctx.project.click);
                click_outs(o.into_iter().collect(), out);
                true
            }
            MouseEv::Drag if self.list_drag.is_some() => {
                if let Some((at, n, rows, grab)) = self.list_drag {
                    let bar = Self::list_scroll_bar(at, n, rows, self.scroll);
                    self.list_scroll_to(bar.drag_to(m.y, grab), rows);
                }
                true
            }
            MouseEv::Up { .. } if self.list_drag.take().is_some() => true,
            MouseEv::Drag => {
                if let Some((from, _)) = self.chain_drag {
                    let to = self.hits.iter().find_map(|(hr, h)| match h {
                        Hit::Row(j) if m.y >= hr.y && m.y < hr.y + hr.h + 4.0 => Some(*j),
                        _ => None,
                    });
                    if let Some(to) = to {
                        self.chain_drag = Some((from, to));
                    }
                    return true;
                }
                if let Some(f) = self.focus {
                    self.edit_mut(f).drag(m.x);
                }
                true
            }
            MouseEv::Up { .. } if self.click_drag.release() => true,
            MouseEv::Up { .. } => {
                if let (Some((from, to)), Some(PanelKind::Chain { track })) =
                    (self.chain_drag.take(), self.open.clone())
                {
                    if let Some(t) = chain_track(ctx.project, track) {
                        if let Some(index) =
                            chain_drop(t.instrument.is_some(), t.fx.len(), from, to)
                        {
                            let slots = chain_slots(&t);
                            out.push(PanelOut::Op(Op::MoveSlot {
                                id: slots[from].id,
                                index,
                            }));
                            self.sel = to;
                        }
                    }
                }
                true
            }
            // 1.8.0 master: the wheel on a character's row steps AMOUNT.
            MouseEv::Wheel { dy, .. } if matches!(self.open, Some(PanelKind::MasterPresets)) => {
                let row = self.hits.iter().rev().find_map(|(hr, h)| match h {
                    Hit::Strip(SHit::Amount(i)) if hr.grow(2.0).contains(m.x, m.y) => {
                        Some(super::stripsui::MRow::Character(*i))
                    }
                    _ => None,
                });
                if let Some(r) = row {
                    let d = if dy > 0.0 { 0.05 } else { -0.05 };
                    let d = if m.mods.shift { d * 0.2 } else { d };
                    if let Some(o) = super::stripsui::StripsUi::amount_step(ctx.project, r, d) {
                        out.push(o);
                    }
                } else if dy > 0.0 {
                    self.sel = self.sel.saturating_sub(1);
                } else {
                    self.sel += 1;
                }
                true
            }
            MouseEv::Wheel { dy, .. } if matches!(self.open, Some(PanelKind::Mods { .. })) => {
                self.mods_wheel(m.x, m.y, dy, ctx, out)
            }
            MouseEv::Wheel { dy, .. }
                if self
                    .hits
                    .iter()
                    .any(|(hr, h)| matches!(h, Hit::Click(_)) && hr.contains(m.x, m.y)) =>
            {
                let h = self.hits.iter().rev().find_map(|(hr, h)| match h {
                    Hit::Click(c) if hr.contains(m.x, m.y) => Some(*c),
                    _ => None,
                });
                if let Some(o) = h.and_then(|h| {
                    super::clickset::Drag::wheel(h, dy, m.mods.shift, &ctx.project.click)
                }) {
                    click_outs(vec![o], out);
                }
                true
            }
            // 1.12.0 bass sounds: the wheel over the SOUND list steps it.
            MouseEv::Wheel { dy, .. }
                if self.hits.iter().any(|(hr, h)| {
                    matches!(h, Hit::BassSound(_)) && hr.grow(2.0).contains(m.x, m.y)
                }) =>
            {
                let k = if dy > 0.0 {
                    self.bass_sound.saturating_sub(1)
                } else {
                    self.bass_sound + 1
                };
                self.pick_bass_sound(k);
                true
            }
            // 1.6.5 io: the channel rows scroll.
            MouseEv::Wheel { dy, .. }
                if self.open == Some(PanelKind::Settings) && self.tab == io_page::IO_TAB =>
            {
                self.io_scroll(if dy > 0.0 { -2 } else { 2 });
                true
            }
            MouseEv::Wheel { dy, .. } if self.open == Some(PanelKind::Assist) => {
                // 1.6.0 ui: the preview scrolls.
                if dy > 0.0 {
                    self.assist.preview_scroll = self.assist.preview_scroll.saturating_sub(3);
                } else {
                    self.assist.preview_scroll += 3;
                }
                true
            }
            MouseEv::Wheel { dy, .. } => {
                if dy > 0.0 {
                    self.sel = self.sel.saturating_sub(3);
                } else {
                    self.sel += 3;
                }
                let _ = r;
                true
            }
            _ => true,
        }
    }

    /// Keys while a panel is open: true when taken.
    pub fn key(
        &mut self,
        k: &KeyEvent,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let Some(kind) = self.open.clone() else {
            return false;
        };
        // Settings > Keys waits for a new key.
        if let Some(id) = self.capture {
            if k.key == Some(Key::Escape) && !k.ctrl {
                self.capture = None;
                self.conflict = None;
                return true;
            }
            if self.conflict.is_some() {
                return true;
            }
            if let Some(chord) = Chord::of(k) {
                if ctx.ui.keys.conflicts(id, &chord).is_empty() {
                    out.push(PanelOut::BindKey(id, chord, false));
                    self.capture = None;
                } else {
                    self.conflict = Some((id, chord));
                }
            }
            return true;
        }
        // 1.6.5 io: naming a channel: Enter keeps it, Tab goes on to the
        // next channel (Shift+Tab the one before), Escape forgets it.
        if self.focus == Some(Field::IoName) && self.io.editing.is_some() {
            match k.key {
                Some(Key::Escape) => {
                    self.io.editing = None;
                    self.focus = None;
                    return true;
                }
                Some(Key::Enter) => {
                    if let Some(m) = self.io_commit(st) {
                        out.push(PanelOut::Send(m));
                    }
                    return true;
                }
                Some(Key::Tab) => {
                    let next = self.io_next(st, k.shift);
                    if let Some(m) = self.io_commit(st) {
                        out.push(PanelOut::Send(m));
                    }
                    if let Some((input, ch)) = next {
                        self.io_edit(input, ch, st);
                        self.io_show(st);
                    }
                    return true;
                }
                _ => {}
            }
        }
        // 1.6.0 ui: the ASSIST preview: Ctrl+Enter sends, Escape cancels;
        // Settings > ASSIST: Up and Down pick a model.
        if kind == PanelKind::Assist && self.assist.prepared.is_some() {
            match k.key {
                Some(Key::Enter) if k.ctrl => {
                    self.activate(Hit::Assist(AHit::Send), st, ctx, out);
                    return true;
                }
                Some(Key::Escape) => {
                    self.assist.cancel();
                    return true;
                }
                Some(Key::Down) | Some(Key::PageDown) => {
                    self.assist.preview_scroll += if k.key == Some(Key::Down) { 1 } else { 20 };
                    return true;
                }
                Some(Key::Up) | Some(Key::PageUp) => {
                    let n = if k.key == Some(Key::Up) { 1 } else { 20 };
                    self.assist.preview_scroll = self.assist.preview_scroll.saturating_sub(n);
                    return true;
                }
                _ => {}
            }
        }
        if kind == PanelKind::Settings
            && self.tab == assist_page::ASSIST_TAB
            && self.assist.enabled()
        {
            match k.key {
                Some(Key::Down) => {
                    let n = self.assist.shown_models().len();
                    self.assist.sel_model = (self.assist.sel_model + 1).min(n.saturating_sub(1));
                    return true;
                }
                Some(Key::Up) => {
                    self.assist.sel_model = self.assist.sel_model.saturating_sub(1);
                    return true;
                }
                _ => {}
            }
        }
        // 1.8.0 strips
        if matches!(kind, PanelKind::Strips { .. } | PanelKind::MasterPresets)
            && self.strips_key(k, st, ctx, out)
        {
            return true;
        }
        // 1.20 kits
        if matches!(kind, PanelKind::Kits { .. }) && self.kits_key(k, st, ctx, out) {
            return true;
        }
        // 1.9.0 hw
        if let PanelKind::Hw { slot } = kind {
            if self.hw_key(k, slot, st, ctx, out) {
                return true;
            }
        }
        // 1.19 editx: NOTES, MARKERS, COLOUR RULES, ACTION CHAINS.
        if self.ex_key(k, &kind, ctx, out) {
            return true;
        }
        // 1.19 export: keys 1 to 7 choose the RANGE; RELEASE INFO's
        // fields go on with Enter and Tab.
        if kind == PanelKind::Export && self.export_key(k, st, ctx, out) {
            return true;
        }
        if k.key == Some(Key::Escape) {
            if self.focus.is_some()
                && !matches!(
                    kind,
                    PanelKind::Picker { .. } | PanelKind::Presets { .. } | PanelKind::Strips { .. }
                )
            {
                self.focus = None;
            } else {
                self.close();
            }
            return true;
        }
        let list_len = match &kind {
            PanelKind::Project => st.projects.len(),
            PanelKind::Devices => st.devices.as_ref().map(|d| d.0.len()).unwrap_or(0),
            PanelKind::NewTrack if self.kind == 0 => Self::new_track_items().len(),
            PanelKind::NewTrack if self.kind == 4 => nirubass::play::VOICES.len(),
            PanelKind::NewTrack if self.kind == 3 => {
                st.templates.as_ref().map(|v| v.len()).unwrap_or(0)
            }
            PanelKind::Versions => st.versions.as_ref().map(|v| v.0.len()).unwrap_or(0),
            PanelKind::History => st
                .history
                .as_ref()
                .map(|h| h.0.len() + 1 + h.1.len())
                .unwrap_or(0),
            PanelKind::Picker { instrument, .. } => self.picker_items(*instrument).len(),
            PanelKind::Presets { plugin, .. } => self.preset_rows(plugin).len(),
            PanelKind::Chain { track } => chain_track(ctx.project, *track)
                .map(|t| t.slots().count())
                .unwrap_or(0),
            PanelKind::Setlist => st.setlist.songs.len(),
            PanelKind::Moments => moments(ctx.project).len(),
            PanelKind::Tracks => tracks_page::track_rows(ctx.project, self.filter.text()).len(),
            PanelKind::Strips { .. } => self.strips_rows().len(),
            PanelKind::MasterPresets => super::stripsui::StripsUi::master_rows().len(),
            PanelKind::Kits { .. } => self.kits.shown().len(),
            _ => 0,
        };
        // The setlist: Alt+Up/Down move the song, Delete removes it.
        if kind == PanelKind::Setlist && list_len > 0 {
            match k.key {
                Some(Key::Up) | Some(Key::Down) if k.alt => {
                    let up = k.key == Some(Key::Up);
                    self.activate(Hit::SongMove(self.sel, up), st, ctx, out);
                    return true;
                }
                Some(Key::Delete) => {
                    self.activate(Hit::SongRemove(self.sel), st, ctx, out);
                    return true;
                }
                _ => {}
            }
        }
        if kind == PanelKind::Moments && list_len > 0 && k.key == Some(Key::Delete) {
            self.activate(Hit::MomentRemove(self.sel), st, ctx, out);
            return true;
        }
        let new_track_presets = matches!(kind, PanelKind::Presets { slot: 0, .. });
        // 1.12.0 bass sounds: Page Up and Down step the BASS tab's SOUND.
        if kind == PanelKind::NewTrack && self.kind == 4 {
            match k.key {
                Some(Key::PageDown) => {
                    self.pick_bass_sound(self.bass_sound + 1);
                    return true;
                }
                Some(Key::PageUp) => {
                    self.pick_bass_sound(self.bass_sound.saturating_sub(1));
                    return true;
                }
                _ => {}
            }
        }
        match k.key {
            Some(Key::Up) if new_track_presets && self.sel == 0 => {
                self.none_sel = true;
                return true;
            }
            Some(Key::Down) if new_track_presets && self.none_sel => {
                self.none_sel = list_len == 0;
                self.sel = 0;
                return true;
            }
            Some(Key::Up) if list_len > 0 => {
                self.sel = self.sel.saturating_sub(1);
                return true;
            }
            Some(Key::Down) if list_len > 0 => {
                self.sel = (self.sel + 1).min(list_len - 1);
                return true;
            }
            Some(Key::PageDown) if list_len > 0 => {
                self.sel = (self.sel + 8).min(list_len - 1);
                return true;
            }
            Some(Key::PageUp) => {
                self.sel = self.sel.saturating_sub(8);
                return true;
            }
            Some(Key::Enter) => {
                let h = match (&kind, self.focus) {
                    (_, Some(Field::SaveAs)) => Some(Hit::SaveAs),
                    (_, Some(Field::TplName)) => Some(Hit::Ptpl(projtpl_page::PHit::Save)),
                    (_, Some(Field::TplRename)) => Some(Hit::Ptpl(projtpl_page::PHit::RenameOk)),
                    (_, Some(Field::NewName)) => Some(Hit::Template(Template::Empty)),
                    (_, Some(Field::Addr)) => Some(Hit::Follow),
                    (_, Some(Field::SecondCopy)) => Some(Hit::SecondCopy(true)),
                    (PanelKind::Assist, _) if self.assist.page == super::assist_ui::Page::Ask => {
                        Some(Hit::Assist(AHit::Ask))
                    }
                    (PanelKind::Project, _) if list_len > 0 => Some(Hit::Open(self.sel, false)),
                    (PanelKind::Devices, _) if self.first_start && self.first_step == 1 => {
                        Some(Hit::FirstGo)
                    }
                    (PanelKind::Devices, _) if list_len > 0 => Some(Hit::Device(self.sel)),
                    (PanelKind::NewTrack, _) if self.kind == 0 || self.kind == 3 => {
                        Some(Hit::Pick(self.sel))
                    }
                    (PanelKind::Versions, _) if list_len > 0 => Some(Hit::Restore(self.sel)),
                    (PanelKind::History, _) if list_len > 0 => {
                        let cur = st.history.as_ref().map(|h| h.0.len()).unwrap_or(0);
                        Some(Hit::Steps(self.sel as i32 - cur as i32))
                    }
                    (PanelKind::NewTrack, _) => Some(Hit::Add),
                    (PanelKind::Picker { .. }, _) if list_len > 0 => Some(Hit::Pick(self.sel)),
                    (PanelKind::Presets { slot: 0, .. }, _) if self.none_sel || list_len == 0 => {
                        Some(Hit::NoPreset)
                    }
                    (PanelKind::Presets { .. }, _) if list_len > 0 => {
                        self.pick_preset(self.sel, true, ctx, out);
                        None
                    }
                    (PanelKind::Chain { .. }, _) if list_len > 0 => Some(Hit::OpenSlot(self.sel)),
                    (PanelKind::Setlist, _) if list_len > 0 => Some(Hit::SongGo(self.sel)),
                    (PanelKind::Moments, _) if list_len > 0 => Some(Hit::Moment(self.sel)),
                    (PanelKind::Tracks, _) if list_len > 0 => {
                        tracks_page::track_rows(ctx.project, self.filter.text())
                            .get(self.sel)
                            .map(|i| Hit::TrackRow(ctx.project.tracks[*i].id))
                    }
                    (PanelKind::Export, _) => Some(Hit::Go),
                    _ => None,
                };
                if let Some(h) = h {
                    self.activate(h, st, ctx, out);
                }
                return true;
            }
            Some(Key::Delete) | Some(Key::Backspace)
                if matches!(kind, PanelKind::Chain { .. }) && list_len > 0 =>
            {
                self.activate(Hit::Remove(self.sel), st, ctx, out);
                return true;
            }
            Some(Key::Tab) if matches!(kind, PanelKind::NewTrack) => {
                let n = NEW_KINDS as u8;
                self.kind = (self.kind + if k.shift { n - 1 } else { 1 }) % n;
                self.sel = 0;
                return true;
            }
            _ => {}
        }
        if matches!(kind, PanelKind::Chain { .. })
            && !k.ctrl
            && !k.alt
            && k.ch().is_some_and(|c| c.eq_ignore_ascii_case(&'b'))
        {
            self.activate(Hit::Bypass(self.sel), st, ctx, out);
            return true;
        }
        // Typing goes to the focused field; in the new-track panel typing
        // names the track; in the picker it searches.
        let f = self.focus.or(match kind {
            PanelKind::NewTrack => Some(Field::TrackName),
            PanelKind::Picker { .. } | PanelKind::Presets { .. } => Some(Field::Filter),
            PanelKind::Strips { .. } => Some(Field::Filter),
            PanelKind::Settings if self.tab == KEYS_TAB => Some(Field::Filter),
            // 1.6.0 ui
            PanelKind::Assist
                if self.assist.page != super::assist_ui::Page::Cards
                    && self.assist.prepared.is_none() =>
            {
                Some(Field::Ask)
            }
            _ => None,
        });
        if let Some(f) = f {
            if k.ctrl && !k.ctrl_letter('a') && k.paste.is_none() {
                return false;
            }
            let before = self.edit_mut(f).text().to_string();
            let taken = edit_key(self.edit_mut(f), k);
            if taken {
                self.focus = Some(f);
                // 1.19 export: RELEASE INFO is kept as it is typed.
                if matches!(f, Field::Rel(_)) && self.edit_mut(f).text() != before {
                    self.rel_typed(ctx, out);
                }
                if f == Field::Filter && self.filter.text() != before {
                    self.sel = 0;
                    self.scroll = 0;
                    // Searching means a preset is wanted (an empty search
                    // goes back to NO PRESET in the new-track step).
                    self.none_sel = self.filter.is_empty()
                        && matches!(kind, PanelKind::Presets { slot: 0, .. });
                }
                return true;
            }
        }
        // Everything else waits while a modal chooser is open.
        self.modal()
    }

    fn activate(&mut self, h: Hit, st: &EngineState, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        // 1.6.5 io: a name being typed is kept by any other click.
        if self.io.editing.is_some() && !matches!(h, Hit::Field(Field::IoName)) {
            if let Some(m) = self.io_commit(st) {
                out.push(PanelOut::Send(m));
            }
        }
        if self.io_hit(h.clone(), st, out) {
            return;
        }
        if self.loopback_hit(h.clone(), st, out) {
            return;
        }
        // 1.19 own instrument
        if self.own_hit(&h, st, out) {
            return;
        }
        if self.soundcheck_hit(&h, out) {
            return;
        }
        if self.compare_hit(&h, st, ctx, out) {
            return;
        }
        if self.tracks_hit(&h, ctx, out) {
            return;
        }
        let send = |out: &mut Vec<PanelOut>, m: ToEngine| out.push(PanelOut::Send(m));
        let cur_dev = st.devices.as_ref().and_then(|d| d.1.clone());
        let setlist = |out: &mut Vec<PanelOut>, cmd| {
            out.push(PanelOut::Send(ToEngine::Setlist { cmd }));
        };
        use crate::ipc::SetlistCmd;
        match h {
            Hit::Song(k) => self.sel = k,
            Hit::SongGo(k) => {
                self.sel = k;
                setlist(out, SetlistCmd::Go { index: k });
            }
            Hit::SongMove(k, up) => {
                let to = if up { k.saturating_sub(1) } else { k + 1 };
                if to != k && to < st.setlist.songs.len() {
                    setlist(out, SetlistCmd::Move { from: k, to });
                    self.sel = to;
                }
            }
            Hit::SongRemove(k) => setlist(out, SetlistCmd::Remove { index: k }),
            Hit::SongAdd(k) => {
                if let Some(p) = st.projects.get(k) {
                    setlist(out, SetlistCmd::Add { dir: p.dir.clone() });
                    out.push(PanelOut::Say(
                        format!("{} added to the setlist", p.name),
                        false,
                    ));
                }
            }
            Hit::SongAddSongs => setlist(
                out,
                SetlistCmd::AddSongs {
                    dir: st.dir.clone(),
                },
            ),
            Hit::SongAddThis => {
                if st.dir.as_os_str().is_empty() {
                    out.push(PanelOut::Say("no project is open".into(), true));
                } else {
                    setlist(
                        out,
                        SetlistCmd::Add {
                            dir: st.dir.clone(),
                        },
                    );
                }
            }
            Hit::Moment(k) => {
                self.sel = k;
                if let Some(m) = moments(ctx.project).get(k) {
                    send(
                        out,
                        ToEngine::Transport {
                            cmd: TransportCmd::Locate { beat: m.beat },
                        },
                    );
                }
            }
            // 1.6.2 folders: taken by `tracks_hit` above.
            Hit::TrackRow(_) | Hit::TrackEye(..) | Hit::TrackFold(_) | Hit::TracksShowAll => {}
            Hit::MomentRemove(k) => {
                if let Some(m) = moments(ctx.project).get(k) {
                    let id = m.id;
                    let markers = ctx
                        .project
                        .markers
                        .iter()
                        .filter(|x| x.id != id)
                        .cloned()
                        .collect();
                    out.push(PanelOut::Op(Op::SetMarkers { markers }));
                }
            }
            Hit::Close => self.close(),
            Hit::Tab(t) => {
                if t == 1 {
                    send(out, ToEngine::ClockPorts);
                }
                self.tab = t;
                self.latency_page = false;
                self.focus = None;
            }
            Hit::Field(f) => self.focus = Some(f),
            Hit::Assist(h) => self.assist_hit(h, st, ctx, out),
            Hit::Mod(h) => self.mods_hit(h, ctx, out),
            Hit::Strip(h) => self.strips_hit(h, st, ctx, out),
            Hit::Kit(h) => self.kits_hit(h, st, ctx, out),
            Hit::Ptpl(h) => self.ptpl_hit(h, out),
            // 1.19 editx
            Hit::Edx(h) => self.ex_hit(h, ctx, out),
            Hit::HwI(h) => {
                if let Some(PanelKind::Hw { slot }) = self.open.clone() {
                    self.hw_hit(h, slot, st, ctx, out);
                }
            }
            Hit::Save => send(out, ToEngine::Save),
            Hit::SaveAs => {
                let name = self.save_as.text().trim().to_string();
                if name.is_empty() {
                    self.focus = Some(Field::SaveAs);
                    out.push(PanelOut::Say("type a name to save as".into(), false));
                } else {
                    send(out, ToEngine::SaveAs { name });
                    self.save_as.set_text("");
                    self.close();
                }
            }
            Hit::Template(t) => {
                let mut name = self.new_name.text().trim().to_string();
                if name.is_empty() {
                    name = default_name(t);
                }
                send(out, ToEngine::New { name, template: t });
                self.new_name.set_text("");
                self.close();
            }
            Hit::Open(k, autosave) => {
                if let Some(p) = st.projects.get(k) {
                    send(
                        out,
                        ToEngine::Open {
                            dir: p.dir.clone(),
                            autosave,
                        },
                    );
                    self.close();
                }
            }
            Hit::Device(k) => {
                if let Some((list, _, _)) = &st.devices {
                    if let Some(d) = list.get(k) {
                        send(
                            out,
                            ToEngine::OpenDevice {
                                choice: DeviceChoice {
                                    id: d.id.clone(),
                                    rate: None,
                                    buffer: if d.bluetooth { Some(1024) } else { None },
                                    input: None,
                                },
                            },
                        );
                        if self.first_start {
                            // Then: test it, or go.
                            self.first_step = 1;
                            self.settled = false;
                        }
                    }
                }
            }
            // 1.6.5 io: taken by `io_hit` first.
            Hit::IoSide(_)
            | Hit::IoScroll(_)
            | Hit::IoName(..)
            | Hit::IoStereo(..)
            | Hit::IoHide(..) => {}
            Hit::InputDevice(input) => {
                if let Some(d) = cur_dev {
                    send(
                        out,
                        ToEngine::OpenDevice {
                            choice: DeviceChoice {
                                id: d.id,
                                rate: None,
                                buffer: None,
                                input: Some(input.unwrap_or_default()),
                            },
                        },
                    );
                }
            }
            Hit::Rate(rate) => {
                if let Some(d) = cur_dev {
                    send(
                        out,
                        ToEngine::OpenDevice {
                            choice: DeviceChoice {
                                id: d.id,
                                rate: Some(rate),
                                buffer: None,
                                input: None,
                            },
                        },
                    );
                }
            }
            Hit::RecBuffer(buffer) => send(out, ToEngine::SetRecBuffer { buffer }),
            Hit::Buffer(buffer) => {
                if let Some(d) = cur_dev {
                    send(
                        out,
                        ToEngine::OpenDevice {
                            choice: DeviceChoice {
                                id: d.id,
                                rate: None,
                                buffer: Some(buffer),
                                input: None,
                            },
                        },
                    );
                }
            }
            Hit::Cue(ch) => {
                send(out, ToEngine::SetCue { channels: ch });
                // The engine says nothing back: ask for the outputs again.
                send(out, ToEngine::Outputs);
            }
            Hit::OutsPage => self.outs_page = true,
            Hit::Outs(change) => send(out, ToEngine::SetOutputs { change }),
            Hit::Latency => self.open_loopback(out),
            Hit::Back => {
                if self.outs_page {
                    self.outs_page = false;
                } else if self.check_page {
                    self.check_page = false;
                } else if self.latency_page {
                    self.close_loopback();
                } else if self.test_page {
                    self.end_test();
                }
            }
            Hit::CheckPage => self.check_page = true,
            Hit::ChecksAll => {
                self.checks_all = !self.checks_all;
                self.checks_from = 0;
            }
            Hit::ChecksMore(from) => self.checks_from = from,
            Hit::Check(k) => {
                if !self.checks.remove(&k) {
                    self.checks.insert(k);
                }
                super::checklist::save(&self.checks);
            }
            Hit::LatOut => self.lat_out += 1,
            Hit::LatIn => self.lat_in += 1,
            // 1.5.0 loop: taken by loopback_hit first.
            Hit::LbSecond
            | Hit::LbRun
            | Hit::LbUse(_)
            | Hit::ReampOut
            | Hit::ReampIn
            | Hit::ReampMake(_)
            | Hit::ReampTest => {}
            // 1.5.1 di: taken by soundcheck_hit first.
            Hit::ScAgain(_) | Hit::ScStop => {}
            // 1.20 refs: taken by compare_hit first.
            Hit::Cmp(_) => {}
            // 1.19 own instrument: taken by own_hit first.
            Hit::Own(_) => {}
            Hit::Measure => send(
                out,
                ToEngine::MeasureLatency {
                    out: self.lat_out,
                    input: self.lat_in,
                },
            ),
            Hit::Learn(a) => send(out, ToEngine::Learn { action: Some(a) }),
            Hit::PadsLive(on) => send(out, ToEngine::SetPadsLive { on }),
            Hit::KeyCapture(id) => {
                self.capture = Some(id);
                self.conflict = None;
            }
            Hit::KeyCancel => {
                self.capture = None;
                self.conflict = None;
            }
            Hit::KeySwap | Hit::KeyTake => {
                if let Some((id, chord)) = self.conflict.take() {
                    out.push(PanelOut::BindKey(id, chord, h == Hit::KeySwap));
                }
                self.capture = None;
            }
            Hit::KeyReset(id) => out.push(PanelOut::ResetKeys(Some(id))),
            Hit::KeyResetAll => out.push(PanelOut::ResetKeys(None)),
            Hit::KeyLearn(id) => send(
                out,
                ToEngine::Learn {
                    action: Some(learn_name(id)),
                },
            ),
            Hit::KeyForget(id) => send(
                out,
                ToEngine::Forget {
                    action: learn_name(id),
                },
            ),
            Hit::LearnCancel => send(out, ToEngine::Learn { action: None }),
            Hit::Lead(on) => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::Lead { on },
                },
            ),
            Hit::Follow => {
                let a = self.addr.text().trim().to_string();
                if a.is_empty() {
                    self.focus = Some(Field::Addr);
                } else {
                    send(
                        out,
                        ToEngine::Mirror {
                            cmd: MirrorCmd::Follow { addr: Some(a) },
                        },
                    );
                }
            }
            Hit::StopFollow => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::Follow { addr: None },
                },
            ),
            Hit::ClockMode(m) => {
                send(out, ToEngine::SetClock { mode: m.into() });
                send(out, ToEngine::ClockPorts);
            }
            Hit::Retro(secs) => send(out, ToEngine::SetRetro { secs }),
            // 1.20 recover
            Hit::SecondCopy(on) => {
                let dir = self.second_copy.text().trim().to_string();
                self.focus = None;
                send(
                    out,
                    ToEngine::SetSecondCopy {
                        dir: (on && !dir.is_empty()).then_some(dir),
                    },
                );
            }
            Hit::Remeasure => out.push(PanelOut::Remeasure),
            Hit::ClockInMode(m) => {
                send(out, ToEngine::SetClockIn { mode: m.into() });
                send(out, ToEngine::ClockPorts);
            }
            Hit::ClockInPort => {
                // Any hardware input first, then each input in turn.
                let (list, cur) = match &st.clock_in {
                    Some((l, c, _)) => (l.clone(), c.clone()),
                    None => (Vec::new(), String::new()),
                };
                let mut all = vec![String::new()];
                all.extend(list);
                let i = all.iter().position(|p| *p == cur).unwrap_or(0);
                let next = all[(i + 1) % all.len()].clone();
                send(out, ToEngine::SetClockInPort { port: next });
                send(out, ToEngine::ClockPorts);
            }
            Hit::ClockPort => {
                // All hardware outputs first, then each port in turn.
                let (list, cur) = match &st.clock_ports {
                    Some((l, c, _)) => (l.clone(), c.clone()),
                    None => (Vec::new(), String::new()),
                };
                let mut all = vec![String::new()];
                all.extend(list);
                let i = all.iter().position(|p| *p == cur).unwrap_or(0);
                let next = all[(i + 1) % all.len()].clone();
                send(out, ToEngine::SetClockPort { port: next });
                send(out, ToEngine::ClockPorts);
            }
            Hit::Find => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::Discover,
                },
            ),
            Hit::Peer(k) => {
                if let Some(p) = st.peers.as_ref().and_then(|l| l.get(k)) {
                    send(
                        out,
                        ToEngine::Mirror {
                            cmd: MirrorCmd::Follow {
                                addr: Some(p.addr.clone()),
                            },
                        },
                    );
                }
            }
            Hit::TakeOver => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::TakeOver,
                },
            ),
            Hit::Magnetic => out.push(PanelOut::Magnetic(!ctx.ui.magnetic)),
            // 1.6.3 rec
            Hit::Zero => out.push(PanelOut::Zero(!ctx.ui.zero)),
            Hit::SessionLine => out.push(PanelOut::SessionLine(!ctx.ui.session_line)),
            Hit::ReturnsPlate => out.push(PanelOut::ReturnsPlate(!ctx.ui.returns_plate)),
            Hit::XFades => {
                let on = !ctx.project.xfades;
                out.push(PanelOut::Op(Op::SetXFades { on }));
                out.push(PanelOut::Say(
                    if on {
                        "Overlapping audio clips crossfade"
                    } else {
                        "Overlapping audio clips play together (no crossfades)"
                    }
                    .into(),
                    false,
                ));
            }
            Hit::OnTop => {
                let on = !ctx.project.on_top;
                out.push(PanelOut::Op(Op::SetOnTop { on }));
                out.push(PanelOut::Say(
                    if on {
                        "A clip inside another plays on top of it, crossfaded"
                    } else {
                        "A clip inside another plays together with it"
                    }
                    .into(),
                    false,
                ));
            }
            Hit::TimeMode(mode) => {
                let mut t = ctx.project.time.clone();
                if t.mode != mode {
                    t.mode = mode;
                    out.push(PanelOut::Op(Op::Retime {
                        time: t,
                        step: false,
                    }));
                }
            }
            // Handled in `mouse` (it needs the rect and the press).
            Hit::Click(_) => {}
            Hit::ClickOut(o) => {
                let mut c = ctx.project.click.clone();
                c.out = o;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::Voice => {
                let mut c = ctx.project.click.clone();
                c.voice = !c.voice;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::VoiceLevel => {
                let mut c = ctx.project.click.clone();
                // 0, -6, -12, +6 dB and round again.
                c.voice_db = match c.voice_db.round() as i32 {
                    0 => -6.0,
                    -6 => -12.0,
                    -12 => 6.0,
                    _ => 0.0,
                };
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::MidiOver => {
                let mut c = ctx.project.click.clone();
                c.midi_over = (c.midi_over + 1) % 3;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::RecQuantize => {
                let mut c = ctx.project.click.clone();
                c.rec_quantize = if c.rec_quantize <= 0.0 {
                    0.25
                } else if (c.rec_quantize - 0.25).abs() < 1e-9 {
                    0.5
                } else {
                    0.0
                };
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::PunchPre => {
                let mut c = ctx.project.click.clone();
                c.punch_pre = match c.punch_pre {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => 0,
                };
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::PunchPost => {
                let mut c = ctx.project.click.clone();
                c.punch_post = match c.punch_post {
                    0 => 1,
                    1 => 2,
                    _ => 0,
                };
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::PunchXf => {
                let mut c = ctx.project.click.clone();
                c.punch_xf = match c.punch_xf.round() as i32 {
                    5 => 10.0,
                    10 => 20.0,
                    20 => 40.0,
                    40 => 80.0,
                    _ => 5.0,
                };
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::PunchSmart => {
                let mut c = ctx.project.click.clone();
                c.smart = !c.smart;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::RecMode(i) => {
                let m = crate::recmode::RecMode::from_index(i);
                if let Some(op) = crate::recmode::set_mode_op(ctx.project, m) {
                    out.push(PanelOut::Op(op));
                }
            }
            // 1.20 free time
            Hit::FreeTime => {
                let (op, say) = crate::recmode::free_time_op(ctx.project, ctx.ui.track);
                out.push(PanelOut::Op(op));
                out.push(PanelOut::Say(say, false));
            }
            Hit::AutoReview => {
                let mut c = ctx.project.click.clone();
                c.auto_review = !c.auto_review;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::LoopTakes => {
                let mut c = ctx.project.click.clone();
                c.loop_takes = !c.loop_takes;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::Format(f) => self.format = f,
            Hit::NoMp3 => out.push(PanelOut::Say(crate::mp3::MISSING_HINT.into(), true)),
            // 1.11.0 nav: taken in `mouse` (never activated).
            Hit::ListBar(..) => {}
            Hit::Gap => {
                self.gap = match self.gap as u32 {
                    0 => 2.0,
                    2 => 4.0,
                    _ => 0.0,
                }
            }
            Hit::Ex(h) => self.export_hit(h, st, ctx, out),
            Hit::Stem(id) => {
                if !self.stems_off.remove(&id) {
                    self.stems_off.insert(id);
                }
            }
            Hit::StemsAll => self.stems_off.clear(),
            Hit::Go => self.export_go(None, ctx, out),
            Hit::Rpp => send(out, ToEngine::ExportRpp),
            Hit::MidiFile => send(out, ToEngine::ExportMidi { clips: Vec::new() }),
            Hit::Kind(k) => {
                self.kind = k;
                self.sel = 0;
            }
            Hit::Star(k) => {
                if let Some(PanelKind::Presets { plugin, .. }) = self.open.clone() {
                    if let Some((name, _, _)) = self.preset_rows(&plugin).get(k) {
                        let _ = self.fav.toggle(name);
                    }
                }
            }
            Hit::NoPreset => {
                if let Some(PanelKind::Presets { slot: 0, plugin }) = self.open.clone() {
                    self.add_track(Some(&plugin), None, ctx, out);
                }
            }
            Hit::TestPage => {
                self.test_page = true;
                self.latency_page = false;
                send(out, ToEngine::Test { on: true });
            }
            Hit::Tone(o) => send(
                out,
                ToEngine::TestTone {
                    out: o,
                    level_db: self.tone_db,
                },
            ),
            Hit::ToneLevel(db) => {
                self.tone_db = db;
                if let Some(t) = st.test.as_ref().and_then(|t| t.tone) {
                    send(
                        out,
                        ToEngine::TestTone {
                            out: Some(t),
                            level_db: db,
                        },
                    );
                }
            }
            Hit::FirstTest => {
                self.first_start = false;
                self.first_step = 0;
                self.open = None;
                for m in self.show(PanelKind::Settings, false) {
                    send(out, m);
                }
                self.tab = 0;
                self.test_page = true;
                send(out, ToEngine::Test { on: true });
            }
            Hit::FirstGo => {
                self.first_start = false;
                self.first_step = 0;
                self.open = None;
            }
            Hit::Row(k) => self.sel = k,
            Hit::Bypass(k) | Hit::OpenSlot(k) | Hit::Remove(k) => {
                if let Some(PanelKind::Chain { track }) = self.open.clone() {
                    if let Some(t) = chain_track(ctx.project, track) {
                        if let Some(sl) = chain_slots(&t).get(k) {
                            self.sel = k;
                            match h {
                                Hit::Bypass(_) => out.push(PanelOut::Op(Op::BypassSlot {
                                    id: sl.id,
                                    on: !sl.bypass,
                                })),
                                Hit::OpenSlot(_) => send(
                                    out,
                                    ToEngine::OpenEditor {
                                        slot: sl.id,
                                        toggle: true,
                                    },
                                ),
                                _ => {
                                    if t.instrument.as_ref().is_some_and(|i| i.id == sl.id) {
                                        out.push(PanelOut::Say(
                                            "an instrument is swapped, not removed".into(),
                                            false,
                                        ));
                                    } else {
                                        out.push(PanelOut::Op(Op::RemoveSlot { id: sl.id }));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // 1.6.1 route
            Hit::Key(k) => {
                self.sel = k;
                self.key_pick = if self.key_pick == Some(k) {
                    None
                } else {
                    Some(k)
                };
            }
            Hit::KeyPick(from) => {
                if let (Some(PanelKind::Chain { track }), Some(k)) =
                    (self.open.clone(), self.key_pick)
                {
                    if let Some(sl) = ctx
                        .project
                        .track(track)
                        .and_then(|t| chain_slots(t).get(k).cloned())
                    {
                        out.push(PanelOut::Op(Op::SetKey { slot: sl.id, from }));
                    }
                }
                self.key_pick = None;
            }
            Hit::SwapInstrument | Hit::AddFx => {
                if let Some(PanelKind::Chain { track }) = self.open.clone() {
                    let instrument = h == Hit::SwapInstrument;
                    for m in self.show(
                        PanelKind::Picker {
                            track,
                            instrument,
                            index: None,
                        },
                        false,
                    ) {
                        send(out, m);
                    }
                }
            }
            Hit::Render(freeze) => {
                if let Some(PanelKind::Chain { track }) = self.open.clone() {
                    send(out, ToEngine::Render { track, freeze });
                }
            }
            Hit::Unfreeze => {
                if let Some(PanelKind::Chain { track }) = self.open.clone() {
                    send(out, ToEngine::Unfreeze { track });
                }
            }
            Hit::Stereo(s) => self.stereo = s,
            Hit::BassTuning(t) => self.bass_tuning = t.min(2),
            Hit::BassFive(f) => self.bass_five = f,
            Hit::BassSound(k) => self.pick_bass_sound(k),
            Hit::Add => self.add_track(None, None, ctx, out),
            Hit::Restore(k) => {
                if let Some(v) = st.versions.as_ref().and_then(|v| v.0.get(k)) {
                    send(
                        out,
                        ToEngine::RestoreVersion {
                            file: v.file.clone(),
                        },
                    );
                }
            }
            Hit::Steps(n) => {
                if n != 0 {
                    send(out, ToEngine::UndoSteps { steps: n });
                }
            }
            Hit::ShowVersions => {
                for m in self.show(PanelKind::Versions, false) {
                    send(out, m);
                }
            }
            Hit::ShowDisk | Hit::DiskRefresh => {
                for m in self.show(PanelKind::Disk, false) {
                    send(out, m);
                }
            }
            Hit::DiskCollect => send(out, ToEngine::Collect),
            Hit::DiskArchive => send(out, ToEngine::Archive),
            Hit::DiskTakes | Hit::DiskUnused => {
                // The confirm opens in the view: the panel goes.
                let mut acts = Vec::new();
                if h == Hit::DiskTakes {
                    let ids = super::taketools::all_with_unused(ctx);
                    super::taketools::drop_takes(&ids, ctx, &mut acts);
                } else if let Some(r) = &st.disk {
                    let files = super::diskpanel::unused_files(r);
                    if files.is_empty() {
                        acts.push(Action::Say("no unused media".into()));
                    } else {
                        acts.push(Action::Send(ToEngine::MediaUnused { files }));
                    }
                }
                for a in acts {
                    match a {
                        Action::Op(op) => out.push(PanelOut::Op(op)),
                        Action::Send(m) => send(out, m),
                        Action::Say(s) => out.push(PanelOut::Say(s, false)),
                        _ => {}
                    }
                }
                self.close();
            }
            Hit::DeleteTemplate(k) => {
                if let Some(t) = st.templates.as_ref().and_then(|v| v.get(k)) {
                    send(
                        out,
                        ToEngine::DeleteTemplate {
                            name: t.name.clone(),
                        },
                    );
                }
            }
            Hit::Pick(k) => match self.open.clone() {
                Some(PanelKind::Versions) | Some(PanelKind::History) => self.sel = k,
                Some(PanelKind::NewTrack) if self.kind == 4 => self.sel = k,
                Some(PanelKind::NewTrack) if self.kind == 3 => {
                    if let Some(t) = st.templates.as_ref().and_then(|v| v.get(k)) {
                        let name = self.track_name.text().trim().to_string();
                        send(
                            out,
                            ToEngine::AddFromTemplate {
                                name: t.name.clone(),
                                track_name: name,
                            },
                        );
                        self.close();
                    }
                }
                Some(PanelKind::NewTrack) => {
                    let items = Self::new_track_items();
                    if let Some(e) = items.get(k) {
                        // Then its sound: the preset list (the name typed
                        // waits in its field).
                        let name = self.track_name.text().to_string();
                        self.show(
                            PanelKind::Presets {
                                slot: 0,
                                plugin: e.slug.to_string(),
                            },
                            false,
                        );
                        self.track_name.set_text(&name);
                    }
                }
                Some(PanelKind::Picker {
                    track,
                    instrument,
                    index,
                }) => {
                    let items = self.picker_items(instrument);
                    if let Some(e) = items.get(k) {
                        let add = Op::AddSlot {
                            track,
                            plugin: e.slug.to_string(),
                            instrument,
                            index,
                            state: String::new(),
                        };
                        // 1.6.6 mix: REPLACE... in an insert's menu: the
                        // old one goes and the new one takes its place,
                        // one undo step.
                        let old = (!instrument)
                            .then(|| super::inserts::take_replace(track, index))
                            .flatten()
                            .filter(|id| ctx.project.slot(*id).is_some());
                        match old {
                            Some(id) => {
                                out.push(PanelOut::Op(Op::Batch {
                                    ops: vec![Op::RemoveSlot { id }, add],
                                }));
                                out.push(PanelOut::Say(
                                    format!(
                                        "{} took the insert's place (Ctrl+Z undoes it)",
                                        e.name
                                    ),
                                    false,
                                ));
                            }
                            None => {
                                out.push(PanelOut::Op(add));
                                out.push(PanelOut::Say(format!("{} added", e.name), false));
                            }
                        }
                        if instrument && !e.factory.is_empty() {
                            // A new instrument: choose its sound next.
                            let slot = ctx.project.next_id + 1;
                            self.show(
                                PanelKind::Presets {
                                    slot,
                                    plugin: e.slug.to_string(),
                                },
                                false,
                            );
                        } else {
                            self.close();
                        }
                    }
                }
                _ => {}
            },
        }
    }

    /// Choose preset row `k`: for a slot the engine loads it (an undo
    /// step); for a new track the track is added with it. `close`: the
    /// list closes after.
    fn pick_preset(&mut self, k: usize, close: bool, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let Some(PanelKind::Presets { slot, plugin }) = self.open.clone() else {
            return;
        };
        let Some((name, section, _)) = self.preset_rows(&plugin).get(k).cloned() else {
            return;
        };
        if slot == 0 {
            self.add_track(Some(&plugin), Some(&name), ctx, out);
            return;
        }
        // 1.12.1 bass: a whole-channel sound (a click hears it, as a
        // preset; one undo step each).
        if section == BASS_SOUNDS {
            let track = ctx.project.slot_track(slot).map(|t| t.id);
            let r = track.ok_or_else(|| "no track".to_string()).and_then(|t| {
                crate::bass_sounds::apply_ops(
                    ctx.project,
                    t,
                    crate::bass_sounds::find(&name).as_ref(),
                )
            });
            match r {
                Ok((op, _, say)) => {
                    out.push(PanelOut::Op(op));
                    out.push(PanelOut::Say(say, false));
                }
                Err(e) => out.push(PanelOut::Say(format!("Bass sound: {e}"), true)),
            }
            if close {
                self.close();
            }
            return;
        }
        out.push(PanelOut::Send(ToEngine::Preset {
            slot,
            name: name.clone(),
        }));
        let _ = self.recent.push_front(&name, niruaudio::browser::RECENT);
        out.push(PanelOut::Say(format!("Preset {name}"), false));
        if close {
            self.close();
        }
    }

    fn add_track(
        &mut self,
        plugin: Option<&str>,
        preset: Option<&str>,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        let p = ctx.project;
        let typed = self.track_name.text().trim().to_uppercase();
        // 1.12.0 bass: BASS is NIRUBASS with the chosen voice and tuning.
        // 1.12.0 bass sounds: with a SOUND, its NIRUBASS settings (on the
        // voice and tuning chosen) and its chain after the bass.
        let sound = (self.kind == 4)
            .then(|| self.bass_sound.checked_sub(1))
            .flatten()
            .and_then(|k| crate::bass_sounds::all().get(k).cloned());
        let bass = (self.kind == 4).then(|| {
            let tuning = crate::bass::TUNINGS[self.bass_tuning.min(2) as usize].0;
            let strings = if self.bass_five { 5 } else { 4 };
            let voice = self.sel.min(nirubass::play::VOICES.len() - 1);
            (
                match &sound {
                    Some(s) => s.bass_with(voice, tuning, strings),
                    None => crate::bass::new_state(voice, tuning, strings),
                },
                format!(
                    "{} {}{}",
                    nirubass::play::VOICES[self.sel.min(nirubass::play::VOICES.len() - 1)],
                    tuning.name(),
                    if self.bass_five { " 5" } else { "" }
                ),
            )
        });
        let plugin = if bass.is_some() {
            Some(crate::bass::SLUG)
        } else {
            plugin
        };
        let (kind, default) = match self.kind {
            4 => (TrackKind::Instrument, "BASS".to_string()),
            0 => (
                TrackKind::Instrument,
                plugin
                    .and_then(crate::plugins::find)
                    .map(|e| e.name.replace("NIRU", "").trim().to_string())
                    .unwrap_or_else(|| "SYNTH".into()),
            ),
            1 => (
                TrackKind::Audio,
                format!(
                    "AUDIO {}",
                    p.tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .count()
                        + 1
                ),
            ),
            _ => (
                TrackKind::Bus,
                format!(
                    "BUS {}",
                    p.tracks.iter().filter(|t| t.kind == TrackKind::Bus).count() + 1
                ),
            ),
        };
        let name = if typed.is_empty() {
            if default.is_empty() {
                "TRACK".into()
            } else {
                default
            }
        } else {
            typed
        };
        let name = unique_name(&name, p.tracks.iter().map(|t| t.name.as_str()));
        // After the selected track (busses go to the end).
        let index = if kind == TrackKind::Bus {
            None
        } else {
            ctx.ui
                .track
                .and_then(|t| p.track_index(t))
                .filter(|i| p.tracks[*i].kind != TrackKind::Bus)
                .map(|i| i + 1)
        };
        let mut ops = vec![Op::AddTrack {
            kind,
            name: name.clone(),
            plugin: plugin.map(String::from),
            index,
        }];
        if let (TrackKind::Instrument, Some(name), Some(e)) =
            (kind, preset, plugin.and_then(crate::plugins::find))
        {
            // The instrument's id: right after the track's.
            if let Some(state) = e.preset_state("", name) {
                ops.push(Op::SetPreset {
                    id: p.next_id + 2,
                    name: name.to_string(),
                    state,
                });
                let _ = super::presets::recent(e.slug).push_front(name, niruaudio::browser::RECENT);
            }
        }
        if let Some((state, _)) = &bass {
            ops.push(Op::SetSlotState {
                id: p.next_id + 2,
                state: state.clone(),
            });
        }
        if let Some(s) = &sound {
            // NIRURIG and the rest go on the track the ops above make.
            let mut q = p.clone();
            if ops.iter().all(|o| crate::ops::apply(&mut q, o).is_ok()) {
                if let Ok((more, _)) = crate::bass_sounds::chain_ops(&q, p.next_id + 1, s) {
                    ops.extend(more);
                }
            }
        }
        if kind == TrackKind::Audio && self.stereo {
            // The new track's id is the project's next id.
            let id = p.next_id + 1;
            ops.push(Op::SetTrack {
                id,
                field: crate::ops::TrackField::Input(crate::model::Input::of(vec![0, 1])),
            });
        }
        let op = if ops.len() == 1 {
            ops.remove(0)
        } else {
            Op::Batch { ops }
        };
        out.push(PanelOut::Op(op));
        out.push(PanelOut::Select(p.next_id + 1));
        let what = match (plugin.and_then(crate::plugins::find), preset) {
            _ if bass.is_some() => format!(
                "{name} · NIRUBASS {}{} added",
                bass.as_ref().map(|b| b.1.as_str()).unwrap_or(""),
                sound
                    .as_ref()
                    .map(|s| format!(" · {}", crate::bass_sounds::said(s)))
                    .unwrap_or_default()
            ),
            (Some(e), Some(pr)) if kind == TrackKind::Instrument => {
                format!("{name} · {} · {pr} added", e.name)
            }
            (Some(e), None) if kind == TrackKind::Instrument => {
                format!("{name} · {} added", e.name)
            }
            _ => format!("{name} added"),
        };
        out.push(PanelOut::Say(what, false));
        self.track_name.set_text("");
        self.close();
    }
}

/// `name`, or `name 2`, `name 3` ... when a track has it already.
fn unique_name<'a>(name: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let free = |n: &str| !taken.clone().any(|t| t.eq_ignore_ascii_case(n));
    if free(name) {
        return name.to_string();
    }
    (2..1000)
        .map(|k| format!("{name} {k}"))
        .find(|n| free(n))
        .unwrap_or_else(|| name.to_string())
}

/// A dated name for a new project.
fn default_name(t: Template) -> String {
    let secs = local_secs();
    let days = secs / 86400;
    let (y, m, d) = civil(days as i64);
    let base = match t {
        Template::Ensamverk => "Ensamverk",
        _ => "Song",
    };
    format!(
        "{base} {y:04}-{m:02}-{d:02} {:02}{:02}",
        (secs / 3600) % 24,
        (secs / 60) % 60
    )
}

/// Seconds since 1970 in local time (the UTC offset from libc).
fn local_secs() -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let t = now as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if ok {
        (now as i64 + tm.tm_gmtoff as i64).max(0) as u64
    } else {
        now
    }
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// "2 hours ago", "3 days ago", "2026-12-01".
fn ago(t: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let d = now.saturating_sub(t);
    if d < 120 {
        "just now".into()
    } else if d < 7200 {
        format!("{} minutes ago", d / 60)
    } else if d < 172800 {
        format!("{} hours ago", d / 3600)
    } else if d < 14 * 86400 {
        format!("{} days ago", d / 86400)
    } else {
        let (y, m, dd) = civil((t / 86400) as i64);
        format!("{y:04}-{m:02}-{dd:02}")
    }
}

/// The good-moment markers ("GOOD n") in time order.
pub fn moments(p: &crate::model::Project) -> Vec<crate::model::Marker> {
    let mut v: Vec<crate::model::Marker> = p
        .markers
        .iter()
        .filter(|m| m.name.starts_with("GOOD "))
        .cloned()
        .collect();
    v.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    v
}

/// 1.6.4 click: the click controls' asks as panel outputs.
fn click_outs(outs: Vec<super::clickset::Out>, out: &mut Vec<PanelOut>) {
    for o in outs {
        out.push(match o {
            super::clickset::Out::Op(op) => PanelOut::Op(op),
            super::clickset::Out::Send(m) => PanelOut::Send(m),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fx_panel_docks_beside_the_views_on_wide_windows() {
        let mut p = Panels::new();
        let wide = R::new(0.0, 40.0, 1280.0, 600.0);
        assert_eq!(p.docked_left(wide), 0.0);
        p.show(PanelKind::Chain { track: 1 }, false);
        std::thread::sleep(std::time::Duration::from_millis(SLIDE_MS as u64 + 20));
        assert_eq!(p.docked_left(wide), 300.0);
        assert_eq!(p.docked_left(R::new(0.0, 40.0, 800.0, 600.0)), 0.0);
        p.show(PanelKind::Settings, false);
        std::thread::sleep(std::time::Duration::from_millis(SLIDE_MS as u64 + 20));
        assert_eq!(p.docked_left(wide), 0.0, "right panels stay on top");
    }

    #[test]
    fn known_controllers_are_named() {
        assert_eq!(
            midi_device_label("MPK mini 3:MPK mini 3 MIDI 1").0,
            "AKAI MPK mini 3"
        );
        assert_eq!(
            midi_device_label("nanoKONTROL2:nanoKONTROL2 _ CTRL").0,
            "KORG nanoKONTROL2"
        );
        assert_eq!(
            midi_device_label("NIRUX nanoKONTROL2:out").0,
            "NIRUX nanoKONTROL2"
        );
        assert_eq!(midi_device_label("FCB1010 MIDI 1").0, "Behringer FCB1010");
        assert_eq!(midi_device_label("Midi Through").0, "MIDI input");
    }

    #[test]
    fn the_test_page_stops_when_the_panel_closes() {
        let mut p = Panels::new();
        p.show(PanelKind::Settings, false);
        p.test_page = true;
        p.close();
        let s = p.take_sends();
        assert!(s.iter().any(|m| matches!(m, ToEngine::Test { on: false })));
        assert!(s
            .iter()
            .any(|m| matches!(m, ToEngine::TestTone { out: None, .. })));
    }

    #[test]
    fn a_second_drone_is_drone_2() {
        let names = ["DRONE", "DRONE 2", "PULSE"];
        assert_eq!(unique_name("DRONE", names.iter().copied()), "DRONE 3");
        assert_eq!(unique_name("BASS", names.iter().copied()), "BASS");
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(civil(0), (1970, 1, 1));
        // 2026-12-21
        assert_eq!(civil(20808), (2026, 12, 21));
    }

    #[test]
    fn the_learn_list_uses_the_engine_names() {
        let l = learn_actions();
        assert!(l.iter().any(|(n, _)| n == "play"));
        for (n, _) in &l {
            assert!(crate::controllers::Action::parse(n).is_some(), "{n}");
        }
    }

    #[test]
    fn a_panel_slides_in_from_the_right() {
        let mut p = Panels::new();
        p.show(PanelKind::Export, false);
        let area = R::new(0.0, 50.0, 1366.0, 700.0);
        let r = p.rect(area);
        assert!(r.right() >= area.right() - 0.5);
        assert!(r.w >= 400.0 && r.w <= 560.0);
        // The first-start chooser is modal and centred.
        p.show(PanelKind::Devices, true);
        assert!(p.modal());
        let m = p.rect(area);
        assert!((m.cx() - area.cx()).abs() < 1.0);
        p.close();
        assert!(p.is_open());
    }

    #[test]
    fn a_closed_panel_slides_out_but_takes_nothing() {
        let mut p = Panels::new();
        p.show(PanelKind::Export, false);
        p.close();
        // Closed for every key and click, still drawn while it leaves.
        assert!(!p.is_open() && p.kind().is_none());
        assert!(p.leaving() && p.sliding());
        let area = R::new(0.0, 50.0, 1366.0, 700.0);
        let (k, t0) = p.leaving.clone().unwrap();
        assert!(k == PanelKind::Export);
        // Closed before it was all in: it leaves from where it was.
        assert!(t0.elapsed().as_secs_f32() * 1000.0 > SLIDE_MS * 0.5);
        p.open = Some(PanelKind::Export);
        let full = p.rect_at(area, 1.0);
        let half = p.rect_at(area, 0.5);
        assert!(half.x > full.x && (half.x - full.x - full.w * 0.5).abs() < 1.0);
        p.open = None;
        // Opening again ends the slide out.
        p.show(PanelKind::Project, false);
        assert!(!p.leaving());
    }

    // ----- hit order: a button on a row must win over its row -----

    use crate::model::Slot;
    use niruaudio::gui::canvas::Fonts;

    fn fixture(name: &str) -> (crate::ui::edit_tests::Fx, std::path::PathBuf) {
        let d = crate::ui::edit_tests::tmpdir(name);
        let mut fx = crate::ui::edit_tests::demo(&d);
        let t = std::sync::Arc::make_mut(&mut fx.p.tracks[0]);
        for (i, plug) in ["nirudist", "niruspace"].iter().enumerate() {
            t.fx.push(Slot {
                id: 900 + i as u32,
                plugin: plug.to_string(),
                state: String::new(),
                bypass: false,
            });
        }
        (fx, d)
    }

    fn drawn(p: &mut Panels, fx: &crate::ui::edit_tests::Fx, st: &EngineState) -> R {
        let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let r = p.rect_at(R::new(0.0, 50.0, 1366.0, 690.0), 1.0);
        p.draw(&mut c, r, st, &fx.ctx());
        r
    }

    /// Every hit that a hit registered after it covers (its centre) and
    /// that is a different thing: the later one would swallow its clicks.
    fn swallowed(p: &Panels) -> Vec<String> {
        let mut bad = Vec::new();
        for (i, (a, ha)) in p.hits.iter().enumerate() {
            for (b, hb) in p.hits.iter().skip(i + 1) {
                if ha != hb && b.contains(a.cx(), a.cy()) && b.w * b.h > a.w * a.h {
                    bad.push(format!("{ha:?} under {hb:?}"));
                }
            }
        }
        bad
    }

    // 1.11.0 nav
    #[test]
    fn a_long_list_has_a_scroll_bar_that_pages_and_drags() {
        let (mut fx, d) = fixture("panels-listbar");
        let base = (*fx.p.tracks[0]).clone();
        for k in 0..60u32 {
            let mut t = base.clone();
            t.id = 7000 + k;
            t.name = format!("TRACK {k}");
            t.clips.clear();
            fx.p.tracks.push(std::sync::Arc::new(t));
        }
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::Tracks, false);
        let r = drawn(&mut p, &fx, &st);
        let (hr, n, rows) = p
            .hits
            .iter()
            .find_map(|(hr, h)| match h {
                Hit::ListBar(n, rows) => Some((*hr, *n, *rows)),
                _ => None,
            })
            .expect("a bar on the long list");
        assert_eq!(n, fx.p.tracks.len());
        assert!(rows < n && hr.w <= 10.0);
        let ev = |ev, x, y| Mouse {
            ev,
            x,
            y,
            mods: Default::default(),
        };
        let mut out = Vec::new();
        // The trough below the thumb pages down; the selection comes along.
        let press = MouseEv::Down {
            button: 1,
            double: false,
        };
        p.mouse(
            &ev(press, hr.cx(), hr.bottom() - 2.0),
            r,
            &st,
            &fx.ctx(),
            &mut out,
        );
        p.mouse(
            &ev(MouseEv::Up { button: 1 }, 0.0, 0.0),
            r,
            &st,
            &fx.ctx(),
            &mut out,
        );
        let paged = p.scroll;
        assert!(paged > 0 && paged + rows <= n, "{paged}");
        assert!(p.sel >= paged && p.sel < paged + rows);
        drawn(&mut p, &fx, &st);
        assert_eq!(p.scroll, paged, "the draw keeps it");
        // The thumb drags back to the top.
        let at = hr.grow(-1.0);
        let bar = Panels::list_scroll_bar(at, n, rows, p.scroll);
        let t = bar.thumb();
        p.mouse(&ev(press, t.cx(), t.y + 2.0), r, &st, &fx.ctx(), &mut out);
        p.mouse(
            &ev(MouseEv::Drag, t.cx(), at.y - 50.0),
            r,
            &st,
            &fx.ctx(),
            &mut out,
        );
        p.mouse(
            &ev(MouseEv::Up { button: 1 }, 0.0, 0.0),
            r,
            &st,
            &fx.ctx(),
            &mut out,
        );
        assert_eq!(p.scroll, 0);
        assert!(p.list_drag.is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn no_panel_hides_a_button_under_a_later_hit() {
        let (fx, d) = fixture("panels-order");
        let st = EngineState::default();
        let tid = fx.p.tracks[0].id;
        let mut kinds = vec![
            PanelKind::Project,
            PanelKind::Export,
            PanelKind::NewTrack,
            PanelKind::Picker {
                track: tid,
                instrument: false,
                index: None,
            },
            PanelKind::Picker {
                track: tid,
                instrument: true,
                index: None,
            },
            PanelKind::Chain { track: tid },
            PanelKind::Versions,
            PanelKind::History,
            PanelKind::Setlist,
            PanelKind::Moments,
            PanelKind::Disk,
            PanelKind::Reamp { track: tid },
            PanelKind::Tracks,
        ];
        kinds.push(PanelKind::Presets {
            slot: 900,
            plugin: "nirudist".into(),
        });
        let mut bad = Vec::new();
        for k in kinds {
            let mut p = Panels::new();
            p.show(k.clone(), false);
            drawn(&mut p, &fx, &st);
            bad.extend(swallowed(&p).into_iter().map(|b| format!("{k:?}: {b}")));
        }
        for tab in 0..8u8 {
            let mut p = Panels::new();
            p.show(PanelKind::Settings, false);
            p.tab = tab;
            drawn(&mut p, &fx, &st);
            bad.extend(
                swallowed(&p)
                    .into_iter()
                    .map(|b| format!("Settings {tab}: {b}")),
            );
        }
        assert!(bad.is_empty(), "{bad:#?}");
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.6.1 mod
    #[test]
    fn the_modulators_panel_adds_steps_learns_and_picks() {
        use super::mod_page::MHit;
        use crate::modulate::{ModKind, ModTarget};
        let (mut fx, d) = fixture("panels-mods");
        let st = EngineState::default();
        let tid = fx.p.tracks[0].id;
        let other = fx.p.tracks.get(1).map(|t| t.id).unwrap_or(tid);
        for word in ["lfo", "drift", "follower", "steps"] {
            let kind = ModKind::new_of(word, other, 1).unwrap();
            let targets = vec![ModTarget {
                track: tid,
                target: crate::model::Target::Volume,
                depth: 0.25,
            }];
            let targets = if word == "follower" && other == tid {
                Vec::new()
            } else {
                targets
            };
            crate::ops::apply(&mut fx.p, &Op::AddMod { kind, targets }).unwrap();
        }
        let at = |p: &Panels, want: &Hit| {
            p.hits
                .iter()
                .find(|(_, h)| h == want)
                .map(|(r, _)| (r.cx(), r.cy()))
                .unwrap_or_else(|| panic!("no {want:?}"))
        };
        let mut p = Panels::new();
        p.show(PanelKind::Mods { track: Some(tid) }, false);
        drawn(&mut p, &fx, &st);
        let bad = swallowed(&p);
        assert!(bad.is_empty(), "{bad:#?}");
        // + LFO adds one that moves the panel's track.
        let (x, y) = at(&p, &Hit::Mod(MHit::Add("lfo")));
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::AddMod { targets, .. })
                if targets.len() == 1 && targets[0].track == tid)),
            "{out:?}"
        );
        // A depth step: 5 % more.
        let m = fx.p.mods[0].clone();
        let (x, y) = at(&p, &Hit::Mod(MHit::Depth(m.id, 0, 1)));
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::SetMod { m })
                if (m.targets[0].depth - 0.3).abs() < 1e-6)),
            "{out:?}"
        );
        // LEARN asks the engine.
        let (x, y) = at(&p, &Hit::Mod(MHit::Learn(m.id)));
        let out = click(&mut p, &fx, x, y);
        assert!(out.contains(&PanelOut::Send(ToEngine::ModLearn { id: Some(m.id) })));
        // The picker adds the first track's pan.
        let (x, y) = at(&p, &Hit::Mod(MHit::Pick(m.id)));
        click(&mut p, &fx, x, y);
        drawn(&mut p, &fx, &st);
        assert!(swallowed(&p).is_empty());
        let (x, y) = at(&p, &Hit::Mod(MHit::PickWhat(1)));
        click(&mut p, &fx, x, y);
        drawn(&mut p, &fx, &st);
        let (x, y) = at(&p, &Hit::Mod(MHit::PickAdd));
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::SetMod { m })
                if m.targets.iter().any(|t| t.target == crate::model::Target::Pan))),
            "{out:?}"
        );
        // A STEPS cell sets its step.
        let s = fx.p.mods[3].clone();
        let (x, y) = at(&p, &Hit::Mod(MHit::Step(s.id, 2, 1.0)));
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::SetMod { m })
                if matches!(&m.kind, ModKind::Steps { steps, .. } if steps[2] == 1.0))),
            "{out:?}"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    fn click(p: &mut Panels, fx: &crate::ui::edit_tests::Fx, x: f32, y: f32) -> Vec<PanelOut> {
        let st = EngineState::default();
        let m = Mouse {
            x,
            y,
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            mods: Default::default(),
        };
        let mut out = Vec::new();
        p.mouse(&m, R::new(0.0, 0.0, 1.0, 1.0), &st, &fx.ctx(), &mut out);
        out
    }

    #[test]
    fn every_button_in_the_plugin_chain_answers_one_click() {
        let (fx, d) = fixture("panels-chain");
        let st = EngineState::default();
        let t = fx.p.tracks[0].clone();
        let mut p = Panels::new();
        p.show(PanelKind::Chain { track: t.id }, false);
        drawn(&mut p, &fx, &st);
        let at = |p: &Panels, want: &Hit| {
            p.hits
                .iter()
                .find(|(_, h)| h == want)
                .map(|(r, _)| (r.cx(), r.cy()))
                .unwrap_or_else(|| panic!("no {want:?}"))
        };
        // OPEN on the instrument and on an effect.
        for (k, id) in [(0, t.instrument.as_ref().unwrap().id), (1, 900)] {
            let (x, y) = at(&p, &Hit::OpenSlot(k));
            let out = click(&mut p, &fx, x, y);
            assert!(
                out.iter().any(|o| matches!(o,
                    PanelOut::Send(ToEngine::OpenEditor { slot, .. }) if *slot == id)),
                "OPEN {k}: {out:?}"
            );
            assert!(p.chain_drag.is_none());
        }
        // B bypass.
        let (x, y) = at(&p, &Hit::Bypass(1));
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::BypassSlot { id: 900, on: true }))),
            "{out:?}"
        );
        // Remove an effect.
        let (x, y) = at(&p, &Hit::Remove(2));
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::RemoveSlot { id: 901 }))),
            "{out:?}"
        );
        // Swap the instrument: the instrument picker opens.
        let (x, y) = at(&p, &Hit::SwapInstrument);
        click(&mut p, &fx, x, y);
        assert!(
            matches!(
                p.open,
                Some(PanelKind::Picker {
                    instrument: true,
                    ..
                })
            ),
            "{:?}",
            p.open
        );
        // The row itself still starts a drag.
        let mut p = Panels::new();
        p.show(PanelKind::Chain { track: t.id }, false);
        let r = drawn(&mut p, &fx, &st);
        let row = p
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::Row(1))
            .map(|(r, _)| *r)
            .unwrap();
        assert!(row.x >= r.x);
        click(&mut p, &fx, row.x + 120.0, row.cy());
        assert_eq!(p.chain_drag, Some((1, 1)));
        let _ = std::fs::remove_dir_all(d);
    }

    /// 1.10.0 console: the FX panel shows the master (track 0): its
    /// effects, bypass, remove, add; no KEY, no RENDER.
    #[test]
    fn the_fx_panel_shows_the_master() {
        let (mut fx, d) = fixture("panels-chain-master");
        for (i, plug) in ["nirurack", "nirucomp", "nirumaster"].iter().enumerate() {
            fx.p.master.fx.push(Slot {
                id: 950 + i as u32,
                plugin: plug.to_string(),
                state: String::new(),
                bypass: false,
            });
        }
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::Chain { track: 0 }, false);
        drawn(&mut p, &fx, &st);
        let at = |p: &Panels, want: &Hit| {
            p.hits
                .iter()
                .find(|(_, h)| h == want)
                .map(|(r, _)| (r.cx(), r.cy()))
        };
        for k in 0..3 {
            assert!(at(&p, &Hit::OpenSlot(k)).is_some(), "row {k}");
        }
        assert!(at(&p, &Hit::OpenSlot(3)).is_none());
        // NIRUCOMP has a key input on a track, not on the master.
        assert!(at(&p, &Hit::Key(1)).is_none());
        assert!(at(&p, &Hit::Render(false)).is_none());
        let (x, y) = at(&p, &Hit::Bypass(1)).unwrap();
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::BypassSlot { id: 951, on: true }))),
            "{out:?}"
        );
        let (x, y) = at(&p, &Hit::Remove(2)).unwrap();
        let out = click(&mut p, &fx, x, y);
        assert!(
            out.iter()
                .any(|o| matches!(o, PanelOut::Op(Op::RemoveSlot { id: 952 }))),
            "{out:?}"
        );
        let (x, y) = at(&p, &Hit::AddFx).unwrap();
        click(&mut p, &fx, x, y);
        assert_eq!(
            p.open,
            Some(PanelKind::Picker {
                track: 0,
                instrument: false,
                index: None
            })
        );
        assert_eq!(chain_track(&fx.p, 0).unwrap().fx.len(), 3);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.6.1 route
    #[test]
    fn a_key_is_picked_from_the_fx_panel_and_shows_on_the_row() {
        let (mut fx, d) = fixture("panels-key");
        let st = EngineState::default();
        let t = std::sync::Arc::make_mut(&mut fx.p.tracks[0]);
        t.fx.push(Slot {
            id: 950,
            plugin: "nirucomp".into(),
            state: String::new(),
            bypass: false,
        });
        let tid = t.id;
        let other = fx.p.tracks[1].id;
        let mut p = Panels::new();
        p.show(PanelKind::Chain { track: tid }, false);
        drawn(&mut p, &fx, &st);
        let at = |p: &Panels, want: &Hit| {
            p.hits
                .iter()
                .find(|(_, h)| h == want)
                .map(|(r, _)| (r.cx(), r.cy()))
                .unwrap_or_else(|| panic!("no {want:?}"))
        };
        // Only the effect with a key input has the KEY chip.
        let row = chain_slots(&fx.p.tracks[0])
            .iter()
            .position(|s| s.id == 950)
            .unwrap();
        assert!(!p.hits.iter().any(|(_, h)| *h == Hit::Key(1)));
        let (x, y) = at(&p, &Hit::Key(row));
        assert!(click(&mut p, &fx, x, y).is_empty());
        drawn(&mut p, &fx, &st);
        assert!(swallowed(&p).is_empty(), "{:?}", swallowed(&p));
        // The list: NO KEY and the other tracks, not this one.
        assert!(p.hits.iter().any(|(_, h)| *h == Hit::KeyPick(None)));
        assert!(!p.hits.iter().any(|(_, h)| *h == Hit::KeyPick(Some(tid))));
        let (x, y) = at(&p, &Hit::KeyPick(Some(other)));
        let out = click(&mut p, &fx, x, y);
        let op = out
            .iter()
            .find_map(|o| match o {
                PanelOut::Op(op) => Some(op.clone()),
                _ => None,
            })
            .expect("an op");
        assert_eq!(
            op,
            Op::SetKey {
                slot: 950,
                from: Some(other)
            }
        );
        crate::ops::apply(&mut fx.p, &op).unwrap();
        assert!(p.key_pick.is_none());
        drawn(&mut p, &fx, &st);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.12.0 bass
    #[test]
    fn new_track_bass_makes_nirubass_with_the_voice_and_tuning_in_one_step() {
        let (mut fx, d) = fixture("panels-bass");
        // Above the demo's hand-made ids (a real project's are all taken
        // from `next_id`).
        fx.p.next_id = 1000;
        let st = EngineState::default();
        let mut p = Panels::new();
        new_track_tab(4);
        p.show(PanelKind::NewTrack, false);
        assert_eq!(p.kind, 4, "NEW BASS TRACK... opens on BASS");
        std::thread::sleep(std::time::Duration::from_millis(SLIDE_MS as u64 + 20));
        let r = drawn(&mut p, &fx, &st);
        assert!(swallowed(&p).is_empty(), "{:?}", swallowed(&p));
        let click = |p: &mut Panels, fx: &crate::ui::edit_tests::Fx, h: Hit| {
            let hr = p
                .hits
                .iter()
                .find(|(_, x)| *x == h)
                .map(|(r, _)| *r)
                .unwrap_or_else(|| panic!("{h:?} drawn"));
            let mut out = Vec::new();
            let ev = |ev| Mouse {
                ev,
                x: hr.cx(),
                y: hr.cy(),
                mods: Default::default(),
            };
            let press = MouseEv::Down {
                button: 1,
                double: false,
            };
            p.mouse(&ev(press), r, &st, &fx.ctx(), &mut out);
            p.mouse(&ev(MouseEv::Up { button: 1 }), r, &st, &fx.ctx(), &mut out);
            out
        };
        click(&mut p, &fx, Hit::BassTuning(2));
        click(&mut p, &fx, Hit::BassFive(true));
        drawn(&mut p, &fx, &st);
        if let Some(dir) = std::env::var_os("NIRUDAW_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, 1366.0, 768.0), fx.pal.chassis, 1.0);
            p.draw(&mut c, r, &st, &fx.ctx());
            pm.save_png(dir.join("bass-new-track.png")).unwrap();
        }
        // Down to FRETLESS, Enter: one op, the track, its NIRUBASS set.
        let key = |p: &mut Panels, fx: &crate::ui::edit_tests::Fx, k: Key| {
            let mut out = Vec::new();
            p.key(
                &KeyEvent {
                    key: Some(k),
                    ..Default::default()
                },
                &st,
                &fx.ctx(),
                &mut out,
            );
            out
        };
        for _ in 0..10 {
            key(&mut p, &fx, Key::Down);
        }
        assert_eq!(p.sel, 6);
        let out = key(&mut p, &fx, Key::Enter);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|o| match o {
                PanelOut::Op(op) => Some(op),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step");
        let id = fx.p.next_id + 1;
        crate::ops::apply(&mut fx.p, ops[0]).unwrap();
        let t = fx.p.track(id).expect("the new track").clone();
        assert_eq!(t.name, "BASS");
        assert!(crate::bass::is_bass(&t));
        let (cfg, _) = crate::bass::track_setup(&t).unwrap();
        assert_eq!(
            cfg.layout,
            nirubass::perform::Layout::new(nirubass::perform::Tuning::FSharp, 5)
        );
        assert!(cfg.fretless);
        assert!(out
            .iter()
            .any(|o| matches!(o, PanelOut::Say(s, _) if s.contains("FRETLESS F# 5"))));
        // Tab goes round all five kinds.
        p.show(PanelKind::NewTrack, false);
        p.kind = 3;
        key(&mut p, &fx, Key::Tab);
        assert_eq!(p.kind, 4);
        key(&mut p, &fx, Key::Tab);
        assert_eq!(p.kind, 0);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.12.0 bass sounds
    #[test]
    fn new_track_bass_with_a_sound_adds_its_chain_in_one_step() {
        let (mut fx, d) = fixture("panels-bass-sound");
        fx.p.next_id = 1000;
        let st = EngineState::default();
        let mut p = Panels::new();
        new_track_tab(4);
        p.show(PanelKind::NewTrack, false);
        std::thread::sleep(std::time::Duration::from_millis(SLIDE_MS as u64 + 20));
        let r = drawn(&mut p, &fx, &st);
        assert!(swallowed(&p).is_empty(), "{:?}", swallowed(&p));
        let key = |p: &mut Panels, fx: &crate::ui::edit_tests::Fx, k: Key| {
            let mut out = Vec::new();
            p.key(
                &KeyEvent {
                    key: Some(k),
                    ..Default::default()
                },
                &st,
                &fx.ctx(),
                &mut out,
            );
            out
        };
        // DI ONLY to start; Page Down steps to the first sound, and the
        // voice, tuning and strings follow it.
        assert_eq!(p.bass_sound, 0);
        key(&mut p, &fx, Key::PageDown);
        let sounds = crate::bass_sounds::all();
        let wall = &sounds[0];
        assert_eq!(wall.name, "FUNERAL WALL");
        assert_eq!(p.bass_sound, 1);
        assert_eq!(p.sel, wall.voice);
        assert_eq!(p.bass_tuning, 2);
        assert!(p.bass_five);
        key(&mut p, &fx, Key::PageUp);
        assert_eq!(p.bass_sound, 0);
        // A click on FRETLESS DRONE's row.
        let k = 1 + sounds
            .iter()
            .position(|s| s.name == "FRETLESS DRONE")
            .unwrap();
        drawn(&mut p, &fx, &st);
        let hr = p
            .hits
            .iter()
            .find(|(_, x)| *x == Hit::BassSound(k))
            .map(|(r, _)| *r);
        // The row may be under the fold: the wheel brings it.
        let hr = match hr {
            Some(h) => h,
            None => {
                p.pick_bass_sound(k);
                drawn(&mut p, &fx, &st);
                p.hits
                    .iter()
                    .find(|(_, x)| *x == Hit::BassSound(k))
                    .map(|(r, _)| *r)
                    .expect("the chosen row in view")
            }
        };
        let mut out = Vec::new();
        for ev in [
            MouseEv::Down {
                button: 1,
                double: false,
            },
            MouseEv::Up { button: 1 },
        ] {
            p.mouse(
                &Mouse {
                    ev,
                    x: hr.cx(),
                    y: hr.cy(),
                    mods: Default::default(),
                },
                r,
                &st,
                &fx.ctx(),
                &mut out,
            );
        }
        assert_eq!(p.bass_sound, k);
        assert_eq!(p.sel, 6, "the fretless");
        drawn(&mut p, &fx, &st);
        if let Some(dir) = std::env::var_os("NIRUDAW_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, 1366.0, 768.0), fx.pal.chassis, 1.0);
            p.draw(&mut c, r, &st, &fx.ctx());
            pm.save_png(dir.join("bass-new-track-sound.png")).unwrap();
        }
        let n0 = fx.p.tracks.len();
        let out = key(&mut p, &fx, Key::Enter);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|o| match o {
                PanelOut::Op(op) => Some(op),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step");
        let id = fx.p.next_id + 1;
        crate::ops::apply(&mut fx.p, ops[0]).unwrap();
        let t = fx.p.track(id).expect("the new track").clone();
        assert!(crate::bass::is_bass(&t));
        let fxs: Vec<&str> = t.fx.iter().map(|x| x.plugin.as_str()).collect();
        assert_eq!(fxs[0], "nirurig", "the amp first");
        assert_eq!(fxs.len(), 1 + sounds[k - 1].fx.len());
        // FRETLESS DRONE sends to a hall and an echo: the returns made.
        assert_eq!(t.sends.len(), 2);
        assert_eq!(fx.p.tracks.len(), n0 + 3);
        assert_eq!(
            t.instrument.as_ref().unwrap().state,
            sounds[k - 1].bass,
            "its NIRUBASS settings"
        );
        assert!(out
            .iter()
            .any(|o| matches!(o, PanelOut::Say(s, _) if s.contains("FRETLESS DRONE"))));
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.12.1 bass
    /// A NIRUBASS track's preset list starts with SOUNDS (WHOLE CHANNEL):
    /// a click puts the whole sound on the track (one undo step, the
    /// status line says what changed), the presets follow; a new track's
    /// list has no sounds.
    #[test]
    fn a_bass_tracks_preset_list_has_the_whole_channel_sounds_first() {
        let (mut fx, d) = fixture("panels-bass-presets");
        // Past the fixture's own slot ids.
        fx.p.next_id = 1000;
        crate::ops::apply(
            &mut fx.p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "BASS".into(),
                plugin: Some(crate::bass::SLUG.into()),
                index: None,
            },
        )
        .unwrap();
        let t =
            fx.p.tracks
                .iter()
                .find(|t| t.name == "BASS")
                .unwrap()
                .clone();
        let slot = t.instrument.as_ref().unwrap().id;
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(
            PanelKind::Presets {
                slot,
                plugin: crate::bass::SLUG.into(),
            },
            false,
        );
        std::thread::sleep(std::time::Duration::from_millis(SLIDE_MS as u64 + 20));
        let rows = p.preset_rows(crate::bass::SLUG);
        let n = crate::bass_sounds::all().len();
        assert_eq!(n, 20);
        assert!(rows[..n].iter().all(|r| r.1 == BASS_SOUNDS));
        assert_eq!(rows[0].0, "FUNERAL WALL");
        assert!(
            rows[n..].iter().all(|r| r.1 != BASS_SOUNDS),
            "then the presets"
        );
        assert!(rows.len() > n);
        // The search finds a sound by its amp.
        p.filter.set_text("sunn");
        let found = p.preset_rows(crate::bass::SLUG);
        assert!(found
            .iter()
            .any(|r| r.0 == "FUNERAL WALL" && r.1 == BASS_SOUNDS));
        p.filter.set_text("");
        let r = drawn(&mut p, &fx, &st);
        assert!(swallowed(&p).is_empty(), "{:?}", swallowed(&p));
        let hr = p
            .hits
            .iter()
            .find(|(_, x)| *x == Hit::Pick(0))
            .map(|(r, _)| *r)
            .expect("FUNERAL WALL's row");
        assert!(!p.hits.iter().any(|(_, x)| *x == Hit::Star(0)), "no star");
        if let Some(dir) = std::env::var_os("NIRUDAW_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, 1366.0, 768.0), fx.pal.chassis, 1.0);
            p.draw(&mut c, r, &st, &fx.ctx());
            pm.save_png(dir.join("bass-preset-browser-sounds.png"))
                .unwrap();
        }
        let mut out = Vec::new();
        p.mouse(
            &Mouse {
                ev: MouseEv::Down {
                    button: 1,
                    double: false,
                },
                x: hr.cx(),
                y: hr.cy(),
                mods: Default::default(),
            },
            r,
            &st,
            &fx.ctx(),
            &mut out,
        );
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|o| match o {
                PanelOut::Op(op) => Some(op),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step: {out:?}");
        assert!(p.is_open(), "a click hears it, the list stays");
        crate::ops::apply(&mut fx.p, ops[0]).unwrap();
        let t = fx.p.track(t.id).unwrap().clone();
        assert_eq!(t.fx[0].plugin, "nirurig");
        assert_eq!(t.x.bass_sound.as_ref().unwrap().name, "FUNERAL WALL");
        assert!(out
            .iter()
            .any(|o| matches!(o, PanelOut::Say(s, _) if s.contains("bass sound FUNERAL WALL"))));
        // A new track's list (slot 0) has no sounds.
        p.show(
            PanelKind::Presets {
                slot: 0,
                plugin: crate::bass::SLUG.into(),
            },
            false,
        );
        assert!(p
            .preset_rows(crate::bass::SLUG)
            .iter()
            .all(|r| r.1 != BASS_SOUNDS));
        let _ = std::fs::remove_dir_all(d);
    }

    /// NEW TRACK's kinds are one row of equal tabs with the BASS line
    /// under them.
    #[test]
    fn new_track_shows_what_bass_is() {
        let (fx, d) = fixture("panels-bass-tabs");
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::NewTrack, false);
        std::thread::sleep(std::time::Duration::from_millis(SLIDE_MS as u64 + 20));
        drawn(&mut p, &fx, &st);
        let tabs: Vec<R> = (0..NEW_KINDS as u8)
            .map(|k| {
                p.hits
                    .iter()
                    .find(|(_, x)| *x == Hit::Kind(k))
                    .map(|(r, _)| *r)
                    .expect("a tab")
            })
            .collect();
        assert!(tabs
            .iter()
            .all(|r| (r.w - tabs[0].w).abs() < 0.5 && r.y == tabs[0].y));
        assert!(tabs[0].h >= 32.0);
        assert!(NEW_KIND_HINT.starts_with("BASS: NIRUBASS with ready bass sounds"));
        if let Some(dir) = std::env::var_os("NIRUDAW_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, 1366.0, 768.0), fx.pal.chassis, 1.0);
            let r = p.rect_at(R::new(0.0, 50.0, 1366.0, 690.0), 1.0);
            p.draw(&mut c, r, &st, &fx.ctx());
            pm.save_png(dir.join("bass-new-track-tabs.png")).unwrap();
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
