//! Every change to a project is an `Op`. The engine applies it, keeps the
//! project from before for undo and tells every client; clients apply the
//! same Op to their copy. Applying is deterministic (new ids come from the
//! project's counter), so every copy stays the same.
use crate::model::*;
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackField {
    Name(String),
    Color(u8),
    Gain(f32),
    Volume(f32),
    Pan(f32),
    Mute(bool),
    Solo(bool),
    Phase(bool),
    Arm(bool),
    Monitor(Monitor),
    Input(Input),
    Output(Option<u32>),
    Height(u16),
    /// Frozen (rendered to an audio track) or thawed.
    Frozen(Option<crate::model::Frozen>),
    /// The Edit view's drum grid settings (NOTES/HITS, row names).
    Drum(crate::model::DrumView),
    /// The edit group it is in (`groups`), or none.
    Group(Option<u32>),
    /// `model::REC_MODES`: TAKES or REPLACE.
    RecMode(u8),
    /// Record safe (1.4.1): the track cannot be armed; turning it on
    /// disarms it.
    RecSafe(bool),
    // 1.5.0 loop
    /// A reamp track's DI and output (`TrackX::reamp`), or none.
    Reamp(Option<crate::model::Reamp>),
    // 1.5.1 di
    /// KEEP DI (`TrackX::no_di` is its opposite): true keeps the dry
    /// input in Live recordings.
    KeepDi(bool),
    // 1.6.1 route
    /// The VCA faders the track follows (`TrackX::vcas`).
    Vcas(Vec<u32>),
    // 1.6.2 folders
    /// A folder shown closed (its tracks out of sight; not an undo step).
    Collapsed(bool),
    /// The same in Mix (the folder strip's toggle).
    MixCollapsed(bool),
    /// Hidden in Record and/or Mix (`HIDE_RECORD`, `HIDE_MIX`).
    Hide(u8),
    // 1.7.0 timing
    /// TIME OFFSET in ms (`TrackX::time_offset_ms`; kept within
    /// +-100 ms on 0.1 ms steps).
    TimeOffset(f32),
    // 1.7.0 edit
    /// The Edit view's lane height (`TrackX::lanes_h`; not an undo step).
    LanesH(u16),
    // 1.9.0 edit
    /// One Edit lane's own height (`TrackX::lane_hs`; 0 takes it back to
    /// the shared height; not an undo step).
    LaneH(u8, u16),
    // 1.12.0 auto
    /// Record shows the track's automation lanes (`TrackX::auto_open`;
    /// not an undo step).
    AutoOpen(bool),
    /// Record's automation lane height (`TrackX::auto_h`; not an undo
    /// step).
    AutoH(u16),
    // 1.12.1 bass
    /// The bass sound on the track and what it placed (`TrackX::bass_sound`).
    BassSound(Option<crate::model::BassMark>),
    // 1.16 feel
    /// In the FEEL band (role, amount, on) or not.
    Feel(Option<crate::feel::TrackFeel>),
    // 1.16 drumlayers
    /// Play the MIDI clips of another track too (`TrackX::midi_from`).
    MidiFrom(Option<u32>),
    // 1.16 drums2
    /// KIT OUTPUTS: play an output of another track's instrument
    /// (`TrackX::aux_from`).
    AuxFrom(Option<crate::model::AuxFrom>),
    /// BAKE's record (`TrackX::baked`).
    Baked(Option<crate::model::Baked>),
    // 1.19 editx
    /// The track's notes (`TrackX::notes`).
    Notes(String),
    /// LOCK (`TrackX::lock`).
    Lock(bool),
    /// A colour from COLOUR RULES: like `Color`, but not a colour chosen
    /// by hand (`TrackX::color_set` stays).
    AutoColor(u8),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasterField {
    Volume(f32),
    Limiter(bool),
    Ceiling(f32),
    /// The CONSOLE's desk model for new strips.
    Desk(u8),
    Heat(crate::model::Heat),
    // 1.8.0 master
    /// The master presets on now (a target preset and characters put on
    /// or off: in the same Batch as their plugins).
    Look(crate::masters::MasterLook),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// A new track at `index` (None: the end; busses go after the other
    /// tracks), with an instrument for instrument tracks.
    AddTrack {
        kind: TrackKind,
        name: String,
        #[serde(default)]
        plugin: Option<String>,
        #[serde(default)]
        index: Option<usize>,
    },
    RemoveTrack {
        id: u32,
    },
    /// A copy of track `id` with the same sound (instrument and effects
    /// with their state, levels, sends, input, colour, automation) and,
    /// with `clips`, its clips (audio clips share their files). It goes
    /// at `index` (None: right below the original), named "NAME 2".
    /// `states`: the source slots' current plugin state (slot id, state)
    /// that the engine fills in, so every copy of the project makes the
    /// same track.
    DuplicateTrack {
        id: u32,
        #[serde(default)]
        clips: bool,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        states: Vec<(u32, String)>,
    },
    /// Every take of clip `clip` as a plain clip on a copy of its track
    /// (without the track's other clips), right below it, time-aligned
    /// (`taketools::take_clip`). `states` as for DuplicateTrack.
    TakesToTracks {
        clip: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        states: Vec<(u32, String)>,
    },
    MoveTrack {
        id: u32,
        index: usize,
    },
    SetTrack {
        id: u32,
        field: TrackField,
    },
    /// A plugin into track `track` (0: the master) at `index` of the
    /// effects (None: the end), or as the instrument.
    AddSlot {
        track: u32,
        plugin: String,
        #[serde(default)]
        instrument: bool,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        state: String,
    },
    RemoveSlot {
        id: u32,
    },
    MoveSlot {
        id: u32,
        index: usize,
    },
    SetSlotState {
        id: u32,
        state: String,
    },
    /// A preset chosen for a plugin (its whole new state, made by the
    /// engine from the preset): an undo step of its own, never merged.
    SetPreset {
        id: u32,
        name: String,
        state: String,
    },
    BypassSlot {
        id: u32,
        on: bool,
    },
    // 1.19 mix
    /// An insert's MIX: its wet share 0..1 (1: 100 %, the plugin alone).
    SetFxMix {
        id: u32,
        mix: f32,
    },
    AddSend {
        track: u32,
        to: u32,
        level_db: f32,
        #[serde(default)]
        pre: bool,
    },
    SetSend {
        track: u32,
        index: usize,
        level_db: f32,
        pre: bool,
    },
    RemoveSend {
        track: u32,
        index: usize,
    },
    /// A new clip (its id is given out here).
    AddClip {
        track: u32,
        clip: Clip,
    },
    RemoveClips {
        ids: Vec<u32>,
    },
    /// Move clips by `beats` and by `tracks` places in the track list
    /// (to a track of the same kind).
    MoveClips {
        ids: Vec<u32>,
        beats: f64,
        #[serde(default)]
        tracks: i32,
    },
    /// Replace a clip (same id) with new contents.
    SetClip {
        clip: Clip,
    },
    SplitClips {
        ids: Vec<u32>,
        at: f64,
    },
    JoinClips {
        ids: Vec<u32>,
    },
    /// Copies right after the selection (by its length).
    DuplicateClips {
        ids: Vec<u32>,
    },
    /// Add or replace the lane with this target on track `track` (0: the
    /// master).
    SetLane {
        track: u32,
        lane: Lane,
    },
    RemoveLane {
        track: u32,
        target: Target,
    },
    SetTime {
        time: Time,
    },
    // 1.5.0 tempo
    /// A new tempo and meter map with every audio clip (and the automation
    /// of audio tracks) kept at the same place in time (`retime.rs`); MIDI
    /// and everything else keep their beats. Every tempo or meter edit in
    /// the UI is one of these. `step`: a small step (the mouse wheel);
    /// steps in a row make one undo step.
    Retime {
        time: Time,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        step: bool,
    },
    /// The tempo map set by an external MIDI clock being followed (not an
    /// undo step: the leader keeps setting it).
    FollowTempo {
        tempo: Vec<TempoPoint>,
    },
    SetParts {
        parts: Vec<Part>,
    },
    /// A part's morphing (snapshot and glide), replacing what it had;
    /// nothing in it removes it.
    SetPartScene {
        scene: PartScene,
    },
    SetMarkers {
        markers: Vec<Marker>,
    },
    /// The songs of a tape-reel session (ids 0 get new ones), in time
    /// order.
    SetSongs {
        songs: Vec<Song>,
    },
    /// The LYRICS & CHORDS lane, replacing what it had.
    SetLyrics {
        lyrics: Vec<LyricItem>,
    },
    SetLoop {
        range: Range,
    },
    /// Automatic crossfades of overlapping audio clips on or off.
    SetXFades {
        on: bool,
    },
    /// A clip wholly inside another plays on top of it (1.4.1) or both
    /// play together (as before).
    SetOnTop {
        on: bool,
    },
    // 1.10.0 denoise
    /// The project's learned noise (LEARN NOISE FROM SELECTION; None
    /// forgets it).
    SetNoise {
        profile: Option<Box<crate::denoise::Profile>>,
    },
    SetPunch {
        range: Range,
    },
    SetClick {
        click: Click,
    },
    // 1.6.4 click
    /// The click's level and accent (dB): a slider drag is one undo step.
    SetClickLevel {
        volume_db: f32,
        accent_db: f32,
    },
    // 1.6.1 outs
    /// A cue (headphone) mix's setting (`cue` 0 is CUE 1).
    SetCueMix {
        cue: u8,
        field: crate::cues::CueField,
    },
    SetMaster {
        field: MasterField,
    },
    SetName {
        name: String,
    },
    SetNotes {
        notes: String,
    },
    /// `len` beats of empty time at `at` across the whole song: clips
    /// across it are cut, later clips, automation, markers, parts, the
    /// loop and punch, tempo and meter changes move on (`arrange`).
    InsertTime {
        at: f64,
        len: f64,
    },
    /// `start..end` taken out of the whole song; later things move back.
    DeleteTime {
        start: f64,
        end: f64,
    },
    /// `start..end` copied into new time inserted at `to` (verse to
    /// verse 2: clips, automation, markers, the parts inside, tempo).
    CopyTime {
        start: f64,
        end: f64,
        to: f64,
    },
    /// A part from another project put in at `to` (1.4.1,
    /// `arrange::paste_section`).
    PasteSection {
        section: Box<crate::arrange::Section>,
        to: f64,
    },
    /// `start..end` moved to `to` (a bar line outside it) across the whole
    /// song: copied there, taken out where it was (`arrange::move_time`).
    MoveTime {
        start: f64,
        end: f64,
        to: f64,
    },
    // 1.5.0 parts
    /// The parts starting at `starts` join part `from`'s link set (their
    /// music replaced by `from`'s where it differs, `links::apply_link`);
    /// `from` 0: they leave their sets (their music stays).
    LinkParts {
        from: u32,
        starts: Vec<f64>,
    },
    /// A linked part's music made the same as another's (the engine adds
    /// it to an edit in a linked part, `links::hook`): the clips `remove`
    /// go, `add` come in (ids given), the lanes' points in
    /// `start..end` are replaced.
    FillPart {
        start: f64,
        end: f64,
        remove: Vec<u32>,
        add: Vec<(u32, Clip)>,
        lanes: Vec<crate::links::LanePiece>,
    },
    // 1.5.2 toms
    /// One audio clip's gain envelope set (CLEAN TOMS): unlike `SetClip`
    /// it is never copied to the edit group, because every close mic gets
    /// its own envelope from its own hits.
    SetGainEnv {
        clip: u32,
        env: Vec<(u64, f32)>,
    },
    // 1.6.1 route
    /// Effect `slot` keyed from track or bus `from` (its sidechain), or
    /// from nothing (None: it listens to its own input again).
    SetKey {
        slot: u32,
        #[serde(default)]
        from: Option<u32>,
    },
    /// A new VCA fader named `name` at the end of the tracks, followed by
    /// `members` (tracks and busses).
    NewVca {
        name: String,
        #[serde(default)]
        members: Vec<u32>,
    },
    // 1.6.2 folders
    /// A new folder `name` holding `ids` (and what is inside them), where
    /// the first of them was (or at `index`; at the end with none).
    NewFolder {
        #[serde(default)]
        ids: Vec<u32>,
        name: String,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Track `id` (a folder with its tracks) into folder `parent` (None:
    /// out of folders), at `index` of the track list (None: at the end of
    /// the folder, or right below the folder it came out of).
    SetParent {
        id: u32,
        #[serde(default)]
        parent: Option<u32>,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Folder `id` becomes a plain bus; its tracks go up a level.
    Unfolder {
        id: u32,
    },
    // 1.6.1 mod
    /// A new modulator (`modulate::ModKind::new_of` words: lfo, drift,
    /// follower, steps), named "LFO 1" ..., with these targets.
    AddMod {
        kind: crate::modulate::ModKind,
        #[serde(default)]
        targets: Vec<crate::modulate::ModTarget>,
    },
    /// Modulator `m.id` becomes `m`.
    SetMod {
        m: crate::modulate::Modulator,
    },
    RemoveMod {
        id: u32,
    },
    // 1.6.2 sizes
    /// Track header heights (track id, height), one message for many
    /// tracks (a size step, FIT, FOCUS, a view). Not an undo step.
    SetHeights {
        heights: Vec<(u32, u16)>,
    },
    /// The saved views (`views::SavedView`). Not an undo step.
    SetViews {
        views: Vec<crate::views::SavedView>,
    },
    // 1.20 refs
    /// The reference songs (`refs::RefSlot`). Not an undo step: they
    /// are only heard.
    SetRefs {
        refs: Vec<crate::refs::RefSlot>,
    },
    // 1.8.0 master
    /// AMOUNT of master character `index` (0..1) with the states of the
    /// plugins it moves (`macros::states`); a drag merges into one step.
    SetAmount {
        index: usize,
        amount: f32,
        #[serde(default)]
        states: Vec<(u32, String)>,
    },
    // 1.16 feel
    /// The project's FEEL (style, Amount, Energy, More, seed, lock); a
    /// knob's drag merges into one step.
    SetFeel {
        feel: Option<crate::feel::Feel>,
    },
    /// BAKE FEEL: the feel written into these clips as real notes.
    BakeFeel {
        clips: Vec<u32>,
    },
    /// RESTORE PRE-FEEL: the clips as they were before BAKE.
    RestoreFeel {
        clips: Vec<u32>,
    },
    /// DISCARD PRE-FEEL: forget the notes kept for RESTORE.
    DiscardPreFeel {
        clips: Vec<u32>,
    },
    // 1.17 mix
    /// The project's mix versions and mix hints (`mixversions`).
    SetMixing {
        #[serde(default)]
        mixing: Option<crate::mixversions::Mixing>,
    },
    // 1.19 export
    /// The release info and the export queue (`release`).
    SetRelease {
        #[serde(default)]
        release: Option<crate::release::Release>,
    },
    /// FEEL off (or on again) for these clips without baking.
    ClipFeel {
        clips: Vec<u32>,
        off: bool,
    },
    // 1.19 editx
    /// NOTES: a clip's note (typing merges into one undo step).
    SetClipNotes {
        clip: u32,
        notes: String,
    },
    /// RIPPLE: what starts at or after `from` moves by `by` beats (earlier
    /// when negative): the clips of `tracks` (none: every track) but not
    /// `keep`, their automation; with every track also the master's
    /// automation, markers, lyrics, parts, songs, the loop and punch, and
    /// tempo and meter changes (`editx::shift_later`).
    Ripple {
        from: f64,
        by: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tracks: Vec<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keep: Vec<u32>,
    },
    /// RAZOR: the time ranges' contents (clips of any kind and the open
    /// automation lanes of their tracks) taken out (`by` 0, no `copy`),
    /// moved by `by` beats, or copied there (`editx::razor`).
    Razor {
        ranges: Vec<crate::editx::Span>,
        #[serde(default)]
        by: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        copy: bool,
    },
    /// Several Ops as one undo step.
    Batch {
        ops: Vec<Op>,
    },
}

impl Op {
    /// Whether the Op goes on the undo stack (arming, monitoring and
    /// track heights do not).
    pub fn undoable(&self) -> bool {
        // 1.19 mix: picked tracks armed together are no undo step either.
        if let Op::Batch { ops } = self {
            if !ops.is_empty() && ops.iter().all(|o| !o.undoable()) {
                return false;
            }
        }
        !matches!(
            self,
            Op::SetTrack {
                field: TrackField::Arm(_)
                    | TrackField::Monitor(_)
                    | TrackField::Height(_)
                    | TrackField::Collapsed(_)
                    | TrackField::MixCollapsed(_)
                    | TrackField::LanesH(_)
                    | TrackField::LaneH(..)
                    | TrackField::AutoOpen(_)
                    | TrackField::AutoH(_),
                ..
            } | Op::SetTrack {
                field: TrackField::AutoColor(_),
                ..
            } | Op::FollowTempo { .. }
                | Op::SetHeights { .. }
                | Op::SetViews { .. }
                | Op::SetRefs { .. }
        )
    }

    /// Ops with the same key in a row (a fader drag) make one undo step.
    pub fn merge_key(&self) -> Option<String> {
        match self {
            Op::SetTrack { id, field } => Some(format!(
                "track:{id}:{}",
                match field {
                    TrackField::Volume(_) => "vol",
                    TrackField::Pan(_) => "pan",
                    TrackField::Gain(_) => "gain",
                    // 1.7.0 timing: a wheel's steps make one undo step.
                    TrackField::TimeOffset(_) => "offset",
                    // 1.16 feel: the chip's amount drag.
                    TrackField::Feel(Some(_)) => "feel",
                    // 1.19 editx: notes typed are one step.
                    TrackField::Notes(_) => "notes",
                    _ => return None,
                }
            )),
            Op::SetSend { track, index, .. } => Some(format!("send:{track}:{index}")),
            Op::SetCueMix { cue, field } => field.merge_key(*cue),
            Op::SetSlotState { id, .. } => Some(format!("slot:{id}")),
            Op::SetFxMix { id, .. } => Some(format!("fxmix:{id}")),
            Op::SetMaster {
                field: MasterField::Volume(_),
            } => Some("master:vol".into()),
            Op::SetMaster {
                field: MasterField::Heat(_),
            } => Some("master:heat".into()),
            Op::SetLane { track, lane } => Some(format!("lane:{track}:{:?}", lane.target)),
            Op::SetMod { m } => Some(format!("mod:{}", m.id)),
            Op::SetAmount { index, .. } => Some(format!("amount:{index}")),
            // 1.16 feel: a knob's drag is one step.
            Op::SetFeel { .. } => Some("feel".into()),
            // 1.19 export: typing the release info is one step.
            Op::SetRelease { .. } => Some("release".into()),
            Op::SetClickLevel { .. } => Some("click:level".into()),
            // 1.19 editx
            Op::SetNotes { .. } => Some("notes:project".into()),
            Op::SetClipNotes { clip, .. } => Some(format!("clipnotes:{clip}")),
            Op::Retime { step: true, .. } => Some("time:step".into()),
            // An edit with its linked parts' copies merges like the edit.
            Op::Batch { ops }
                if ops.len() > 1
                    && ops[1..]
                        .iter()
                        .all(|o| matches!(o, Op::FillPart { .. } | Op::LinkParts { .. })) =>
            {
                ops[0].merge_key()
            }
            // 1.19 mix: picked tracks moved together (a fader, a pan)
            // merge like one track's move.
            Op::Batch { ops }
                if ops.len() > 1 && ops.iter().all(|o| matches!(o, Op::SetTrack { .. })) =>
            {
                let k: Option<Vec<String>> = ops.iter().map(|o| o.merge_key()).collect();
                k.map(|k| format!("gang:{}", k.join("+")))
            }
            _ => None,
        }
    }

    /// A few words for the status line and the undo history.
    pub fn describe(&self) -> String {
        match self {
            Op::AddTrack { kind, .. } => format!("Add {kind:?} track").to_lowercase(),
            Op::RemoveTrack { .. } => "Delete track".into(),
            Op::DuplicateTrack { .. } => "Duplicate track".into(),
            Op::TakesToTracks { .. } => "Takes to tracks".into(),
            Op::MoveTrack { .. } => "Move track".into(),
            Op::SetTrack { field, .. } => match field {
                TrackField::Name(_) => "Rename track".into(),
                TrackField::Volume(_) => "Volume".into(),
                TrackField::Pan(_) => "Pan".into(),
                TrackField::Mute(_) => "Mute".into(),
                TrackField::Solo(_) => "Solo".into(),
                TrackField::Frozen(Some(_)) => "Freeze".into(),
                TrackField::Frozen(None) => "Unfreeze".into(),
                TrackField::Drum(_) => "Drum grid".into(),
                TrackField::Group(Some(g)) => format!("Edit group {}", crate::groups::tag(*g)),
                TrackField::Group(None) => "Leave edit group".into(),
                TrackField::RecMode(m) => format!(
                    "Record mode {}",
                    crate::model::REC_MODES[(*m as usize).min(1)]
                ),
                TrackField::RecSafe(true) => "Record safe".into(),
                TrackField::RecSafe(false) => "Record safe off".into(),
                TrackField::Reamp(_) => "Reamp".into(),
                TrackField::KeepDi(true) => "Keep DI".into(),
                TrackField::KeepDi(false) => "Keep DI off".into(),
                TrackField::Vcas(v) if v.is_empty() => "Leave VCA".into(),
                TrackField::Vcas(_) => "VCA".into(),
                TrackField::Collapsed(true) => "Close folder".into(),
                TrackField::Collapsed(false) => "Open folder".into(),
                TrackField::MixCollapsed(true) => "Close folder in Mix".into(),
                TrackField::MixCollapsed(false) => "Open folder in Mix".into(),
                TrackField::Hide(0) => "Show track".into(),
                TrackField::Hide(_) => "Hide track".into(),
                TrackField::TimeOffset(v) => format!("Time offset {v:+.1} ms"),
                TrackField::BassSound(Some(m)) => format!("Bass sound {}", m.name),
                TrackField::BassSound(None) => "Bass sound off".into(),
                TrackField::Feel(Some(_)) => "Track feel".into(),
                TrackField::Feel(None) => "Leave feel".into(),
                TrackField::MidiFrom(Some(_)) => "Play MIDI of a track".into(),
                TrackField::MidiFrom(None) => "Own MIDI only".into(),
                TrackField::AuxFrom(Some(_)) => "Kit output".into(),
                TrackField::AuxFrom(None) => "Own input".into(),
                TrackField::Baked(Some(_)) => "Bake".into(),
                TrackField::Baked(None) => "Unbake".into(),
                // 1.19 editx
                TrackField::Notes(_) => "Track notes".into(),
                TrackField::Lock(true) => "Lock track".into(),
                TrackField::Lock(false) => "Unlock track".into(),
                TrackField::AutoColor(_) => "Colour rule".into(),
                _ => "Track setting".into(),
            },
            Op::AddSlot { plugin, .. } => format!("Add {}", plugin.to_uppercase()),
            Op::RemoveSlot { .. } => "Remove plugin".into(),
            Op::MoveSlot { .. } => "Move plugin".into(),
            Op::SetSlotState { .. } => "Plugin settings".into(),
            Op::SetPreset { name, .. } => format!("Preset {name}"),
            Op::BypassSlot { .. } => "Bypass".into(),
            Op::SetFxMix { .. } => "Insert mix".into(),
            Op::SetKey { from: Some(_), .. } => "Sidechain key".into(),
            Op::SetKey { from: None, .. } => "No sidechain key".into(),
            Op::NewVca { .. } => "New VCA".into(),
            Op::NewFolder { .. } => "New folder".into(),
            Op::SetParent {
                parent: Some(_), ..
            } => "Move into folder".into(),
            Op::SetParent { parent: None, .. } => "Move out of folder".into(),
            Op::Unfolder { .. } => "Unfolder".into(),
            Op::AddSend { .. } | Op::SetSend { .. } | Op::RemoveSend { .. } => "Send".into(),
            Op::AddClip { .. } => "Add clip".into(),
            Op::RemoveClips { .. } => "Delete clips".into(),
            Op::MoveClips { .. } => "Move clips".into(),
            Op::SetClip { .. } => "Edit clip".into(),
            Op::SetGainEnv { .. } => "Gain envelope".into(),
            Op::SplitClips { .. } => "Split".into(),
            Op::JoinClips { .. } => "Join".into(),
            Op::DuplicateClips { .. } => "Duplicate".into(),
            Op::SetLane { .. } | Op::RemoveLane { .. } => "Automation".into(),
            Op::SetTime { .. } | Op::Retime { .. } => "Tempo and meter".into(),
            Op::FollowTempo { .. } => "Tempo from MIDI clock".into(),
            Op::SetParts { .. } => "Parts".into(),
            Op::SetPartScene { .. } => "Part morph".into(),
            Op::SetMarkers { .. } => "Markers".into(),
            Op::SetSongs { .. } => "Songs".into(),
            Op::SetLyrics { .. } => "Lyrics and chords".into(),
            Op::SetLoop { .. } => "Loop".into(),
            Op::SetXFades { .. } => "Crossfades".into(),
            Op::SetOnTop { .. } => "Clip on top".into(),
            Op::SetNoise { .. } => "Learn noise".into(),
            Op::SetPunch { .. } => "Punch".into(),
            Op::SetClick { .. } => "Click".into(),
            Op::SetClickLevel { .. } => "Click level".into(),
            Op::SetCueMix { cue, field } => field.describe(*cue),
            Op::SetMaster {
                field: MasterField::Heat(_),
            } => "HEAT".into(),
            Op::SetMaster {
                field: MasterField::Desk(_),
            } => "Desk model".into(),
            Op::SetMaster {
                field: MasterField::Look(_),
            } => "Master preset".into(),
            Op::SetMaster { .. } => "Master".into(),
            Op::SetAmount { .. } => "AMOUNT".into(),
            Op::SetFeel { feel } => match feel {
                Some(f) if f.on => "FEEL".into(),
                _ => "FEEL off".into(),
            },
            Op::BakeFeel { .. } => "Bake feel".into(),
            Op::SetMixing { .. } => "Mix versions".into(),
            Op::SetRelease { .. } => "Release info".into(),
            Op::RestoreFeel { .. } => "Restore pre-feel".into(),
            Op::DiscardPreFeel { .. } => "Discard pre-feel".into(),
            Op::ClipFeel { off: true, .. } => "Feel off for clip".into(),
            Op::ClipFeel { .. } => "Feel on for clip".into(),
            Op::SetName { .. } => "Rename project".into(),
            Op::SetNotes { .. } => "Project notes".into(),
            Op::InsertTime { .. } => "Insert bars".into(),
            Op::DeleteTime { .. } => "Delete bars".into(),
            Op::CopyTime { .. } => "Copy bars".into(),
            Op::PasteSection { section, .. } => format!("Paste {}", section.name),
            Op::MoveTime { .. } => "Move bars".into(),
            Op::LinkParts { from: 0, .. } => "Unlink part".into(),
            Op::LinkParts { .. } => "Link parts".into(),
            Op::FillPart { .. } => "Linked part".into(),
            Op::AddMod { kind, .. } => format!("Add {}", kind.word()),
            Op::SetMod { m } => format!("Modulator {}", m.name),
            Op::RemoveMod { .. } => "Delete modulator".into(),
            Op::SetHeights { .. } => "Track sizes".into(),
            Op::SetViews { .. } => "Views".into(),
            Op::SetRefs { .. } => "References".into(),
            // 1.19 editx
            Op::Ripple { .. } => "Ripple".into(),
            Op::SetClipNotes { .. } => "Clip notes".into(),
            Op::Razor { by, copy, .. } => if *copy {
                "Copy range"
            } else if *by != 0.0 {
                "Move range"
            } else {
                "Delete range"
            }
            .into(),
            Op::Batch { ops } => ops.first().map(|o| o.describe()).unwrap_or_default(),
        }
    }
}

impl Op {
    /// `describe` with the names from the project the Op applies to: the
    /// track, the plugin, how many notes or clips ("Volume SYNTH", "Edit
    /// 3 notes in SYNTH T2", "Move 2 clips").
    pub fn describe_in(&self, p: &Project) -> String {
        let tname = |id: u32| p.track(id).map(|t| t.name.clone()).unwrap_or_default();
        let slot = |id: u32| {
            let pl = p
                .slot(id)
                .and_then(|s| crate::plugins::find(&s.plugin))
                .map(|e| e.name.to_string())
                .unwrap_or_default();
            let t = p.slot_track(id).map(|t| t.name.clone()).unwrap_or_default();
            if t.is_empty() {
                pl
            } else {
                format!("{pl} on {t}")
            }
        };
        let join = |a: String, b: String| {
            if b.is_empty() {
                a
            } else {
                format!("{a} {b}")
            }
        };
        let n = |k: usize, one: &str, many: &str| {
            if k == 1 {
                format!("1 {one}")
            } else {
                format!("{k} {many}")
            }
        };
        match self {
            Op::AddTrack { name, .. } => join("Add track".into(), name.clone()),
            Op::RemoveTrack { id } => join("Delete track".into(), tname(*id)),
            Op::DuplicateTrack { id, .. } => join("Duplicate track".into(), tname(*id)),
            Op::MoveTrack { id, .. } => join("Move track".into(), tname(*id)),
            Op::NewFolder { name, .. } => join("New folder".into(), name.clone()),
            Op::SetParent { id, .. } => join(self.describe(), tname(*id)),
            Op::Unfolder { id } => join("Unfolder".into(), tname(*id)),
            Op::SetTrack { id, field } => match field {
                TrackField::Name(n) => format!("Rename {} to {n}", tname(*id)),
                _ => join(self.describe(), tname(*id)),
            },
            Op::AddSlot { track, plugin, .. } => {
                let pl = crate::plugins::find(plugin)
                    .map(|e| e.name.to_string())
                    .unwrap_or_else(|| plugin.to_uppercase());
                let t = if *track == 0 {
                    "MASTER".to_string()
                } else {
                    tname(*track)
                };
                format!("Add {pl} to {t}")
            }
            Op::RemoveSlot { id } => join("Remove".into(), slot(*id)),
            Op::MoveSlot { id, .. } => join("Move".into(), slot(*id)),
            Op::SetSlotState { id, .. } => join("Settings of".into(), slot(*id)),
            Op::SetPreset { id, name, .. } => format!("Preset {name} ({})", slot(*id)),
            Op::BypassSlot { id, on } => {
                join(if *on { "Bypass" } else { "Wake" }.into(), slot(*id))
            }
            Op::SetFxMix { id, mix } => join(
                format!("Mix {:.0} % of", mix.clamp(0.0, 1.0) * 100.0),
                slot(*id),
            ),
            Op::AddSend { track, .. }
            | Op::SetSend { track, .. }
            | Op::RemoveSend { track, .. } => join("Send".into(), tname(*track)),
            Op::AddClip { track, .. } => join("New clip on".into(), tname(*track)),
            Op::RemoveClips { ids } => format!("Delete {}", n(ids.len(), "clip", "clips")),
            Op::MoveClips { ids, .. } => format!("Move {}", n(ids.len(), "clip", "clips")),
            Op::SplitClips { ids, .. } => format!("Split {}", n(ids.len(), "clip", "clips")),
            Op::JoinClips { ids } => format!("Join {}", n(ids.len(), "clip", "clips")),
            Op::DuplicateClips { ids } => {
                format!("Duplicate {}", n(ids.len(), "clip", "clips"))
            }
            Op::SetClip { clip } => {
                let old = p.find_clip(clip.id).map(|(_, c)| c.as_ref().clone());
                let name = if clip.name.is_empty() {
                    old.as_ref().map(|c| c.name.clone()).unwrap_or_default()
                } else {
                    clip.name.clone()
                };
                match (clip.midi(), old.as_ref().and_then(|c| c.midi())) {
                    (Some(new), Some(was)) => {
                        let changed = new
                            .notes
                            .iter()
                            .filter(|x| !was.notes.contains(x))
                            .count()
                            .max(was.notes.iter().filter(|x| !new.notes.contains(x)).count());
                        if changed > 0 {
                            format!("Edit {} in {name}", n(changed, "note", "notes"))
                        } else {
                            join("Edit clip".into(), name)
                        }
                    }
                    _ => join("Edit clip".into(), name),
                }
            }
            Op::SetLane { track, .. } | Op::RemoveLane { track, .. } => {
                join("Automation".into(), tname(*track))
            }
            Op::InsertTime { at, len } => {
                let tm = TempoMap::new(&p.time, p.sample_rate);
                format!(
                    "Insert {} at bar {}",
                    bars(&tm, *at, *len),
                    tm.bar_of(*at).0 + 1
                )
            }
            Op::DeleteTime { start, end } => {
                let tm = TempoMap::new(&p.time, p.sample_rate);
                format!(
                    "Delete {} from bar {}",
                    bars(&tm, *start, end - start),
                    tm.bar_of(*start).0 + 1
                )
            }
            Op::CopyTime { start, end, to } => {
                let tm = TempoMap::new(&p.time, p.sample_rate);
                format!(
                    "Copy {} from bar {} to bar {}",
                    bars(&tm, *start, end - start),
                    tm.bar_of(*start).0 + 1,
                    tm.bar_of(*to).0 + 1
                )
            }
            Op::MoveTime { start, end, to } => {
                let tm = TempoMap::new(&p.time, p.sample_rate);
                let what = p
                    .parts
                    .iter()
                    .find(|q| (q.start - start).abs() < 1e-6 && (q.end - end).abs() < 1e-6)
                    .map(|q| q.name.clone())
                    .unwrap_or_else(|| bars(&tm, *start, end - start));
                format!(
                    "Move {what} from bar {} to bar {}",
                    tm.bar_of(*start).0 + 1,
                    tm.bar_of(*to).0 + 1
                )
            }
            Op::Batch { ops } => match ops.first() {
                Some(o) if ops.len() == 1 => o.describe_in(p),
                Some(o) => {
                    let d = o.describe_in(p);
                    if ops
                        .iter()
                        .all(|x| std::mem::discriminant(x) == std::mem::discriminant(o))
                    {
                        format!("{d} (+{})", ops.len() - 1)
                    } else {
                        d
                    }
                }
                None => String::new(),
            },
            _ => self.describe(),
        }
    }
}

/// "4 bars" (or beats when the span is not whole bars).
fn bars(tm: &TempoMap, start: f64, len: f64) -> String {
    if tm.free {
        return format!("{len:.0} s");
    }
    let (a, b) = (tm.bar_of(start).0, tm.bar_of(start + len - 1e-6).0);
    let n = b - a + 1;
    if (tm.bar_start(a + n) - (start + len)).abs() < 1e-6 {
        format!("{n} bar{}", if n == 1 { "" } else { "s" })
    } else {
        format!("{len:.2} beats")
    }
}

fn track_mut(p: &mut Project, id: u32) -> Result<&mut Track, String> {
    p.track_mut(id).ok_or_else(|| format!("no track {id}"))
}

/// Apply `op` to `p`. On an error `p` may be partly changed: callers keep
/// the project from before (the engine applies to a copy).
/// The name a copy of a track gets: "SNARE" and "SNARE 2" both give the
/// first free "SNARE N" (N from 2; "TR 808" keeps its number); an unnamed
/// track is named after its instrument.
pub fn copy_name(p: &Project, t: &Track) -> String {
    let mut base = t.name.trim().to_string();
    if base.is_empty() {
        base = t
            .instrument
            .as_ref()
            .and_then(|s| crate::plugins::find(&s.plugin))
            .map(|e| e.name.to_string())
            .unwrap_or_else(|| "TRACK".into());
    }
    if let Some((head, tail)) = base.rsplit_once(' ') {
        // A copy's number ("SNARE 2"), not a model ("TR 808").
        if !head.trim().is_empty()
            && (1..=2).contains(&tail.len())
            && tail.chars().all(|c| c.is_ascii_digit())
        {
            base = head.trim_end().to_string();
        }
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !p.tracks.iter().any(|t| t.name == *n))
        .unwrap_or(base)
}

/// The copy of track `i` (new ids for it, its plugins and its clips).
fn duplicate_track(p: &mut Project, i: usize, clips: bool, states: &[(u32, String)]) -> Track {
    let src = p.tracks[i].clone();
    let mut t: Track = (*src).clone();
    t.name = copy_name(p, &src);
    t.id = p.new_id();
    t.arm = false;
    // A copy is a track of its own, not another mic of the group.
    t.x.group = None;
    let mut map: Vec<(u32, u32)> = Vec::new();
    for s in t.slots_mut() {
        let new = p.new_id();
        if let Some((_, st)) = states.iter().find(|(k, _)| *k == s.id) {
            s.state = st.clone();
        }
        map.push((s.id, new));
        s.id = new;
    }
    let new_of = |old: u32| map.iter().find(|(o, _)| *o == old).map(|(_, n)| *n);
    // A frozen track's copy plays live: its plugins wake as they were
    // before the freeze (the render belongs to the original).
    if let Some(f) = t.frozen.take() {
        t.mute = f.mute;
        for (old, bypass) in f.bypass {
            if let Some(n) = new_of(old) {
                if let Some(s) = t.slots_mut().find(|s| s.id == n) {
                    s.bypass = bypass;
                }
            }
        }
    }
    for l in t.automation.iter_mut() {
        if let Target::Param(slot, _) = &mut l.target {
            if let Some(n) = new_of(*slot) {
                *slot = n;
            }
        }
    }
    // 1.6.1 route: the copy's effects keep their keys.
    for k in t.x.keys.iter_mut() {
        if let Some(n) = new_of(k.slot) {
            k.slot = n;
        }
    }
    if clips {
        for c in t.clips.iter_mut() {
            let mut n = (**c).clone();
            n.id = p.new_id();
            *c = Arc::new(n);
        }
    } else {
        t.clips.clear();
    }
    t
}

pub fn apply(p: &mut Project, op: &Op) -> Result<(), String> {
    // 1.16 feel: LOCK FEEL keeps the band as it is.
    if let Op::SetTrack {
        field: TrackField::Feel(_),
        ..
    } = op
    {
        if p.feel.as_ref().is_some_and(|f| f.locked) {
            return Err("FEEL is locked (unlock it first)".into());
        }
    }
    apply_op(p, op)?;
    // 1.6.2 folders: every folder's tracks follow it.
    crate::folders::normalize(p);
    // 1.6.1 mod: no circle through the followers (a send or an output
    // can make one too).
    if !p.mods.is_empty() && !matches!(op, Op::Batch { .. }) {
        crate::modulate::check(p)?;
    }
    Ok(())
}

fn apply_op(p: &mut Project, op: &Op) -> Result<(), String> {
    match op {
        Op::AddTrack {
            kind,
            name,
            plugin,
            index,
        } => {
            let id = p.new_id();
            let mut t = Track::new(id, name, *kind);
            if *kind == TrackKind::Instrument {
                let plugin = plugin.clone().unwrap_or_else(|| "nirusynth".into());
                t.instrument = Some(Slot {
                    id: p.new_id(),
                    plugin,
                    state: String::new(),
                    bypass: false,
                });
            } else if let Some(fx) = plugin {
                t.fx.push(Slot {
                    id: p.new_id(),
                    plugin: fx.clone(),
                    state: String::new(),
                    bypass: false,
                });
            }
            let at = match index {
                Some(i) => (*i).min(p.tracks.len()),
                None if *kind == TrackKind::Bus => p.tracks.len(),
                None => p
                    .tracks
                    .iter()
                    .position(|t| t.kind == TrackKind::Bus)
                    .unwrap_or(p.tracks.len()),
            };
            p.tracks.insert(at, Arc::new(t));
            // 1.6.2 folders: added among a folder's tracks, it is one.
            if index.is_some() && p.has_folders() {
                if let Some(f) = crate::folders::parent_at(p, at) {
                    crate::folders::set_parent(Arc::make_mut(&mut p.tracks[at]), None, Some(f));
                }
            }
        }
        Op::RemoveTrack { id } => {
            // 1.6.2 folders: a folder goes with everything in it (the
            // innermost first).
            for c in p.descendants(*id).into_iter().rev() {
                apply_op(p, &Op::RemoveTrack { id: c })?;
            }
            let i = p.track_index(*id).ok_or("no such track")?;
            p.tracks.remove(i);
            // Tracks that were in it (never after the loop above, but a
            // parent must not point at nothing).
            for t in p.tracks.iter_mut() {
                if t.x.parent == Some(*id) {
                    Arc::make_mut(t).x.parent = None;
                }
            }
            // 1.16 drumlayers: nobody plays its MIDI any more.
            for t in p.tracks.iter_mut() {
                if t.x.midi_from == Some(*id) {
                    Arc::make_mut(t).x.midi_from = None;
                }
                // 1.16 drums2: nor its outputs.
                if t.x.aux_from.is_some_and(|a| a.track == *id) {
                    Arc::make_mut(t).x.aux_from = None;
                }
            }
            // 1.6.1 route: no key from it, no member following it.
            for t in p.tracks.iter_mut() {
                if t.x.keys.iter().any(|k| k.from == *id) || t.x.vcas.contains(id) {
                    let t = Arc::make_mut(t);
                    t.x.keys.retain(|k| k.from != *id);
                    t.x.vcas.retain(|v| v != id);
                }
            }
            crate::cues::tidy(p);
            // 1.6.1 mod: what moved it goes, and followers of it.
            p.mods.retain(|m| {
                !matches!(m.kind, crate::modulate::ModKind::Follower { source, .. } if source == *id)
            });
            for m in p.mods.iter_mut() {
                m.targets.retain(|t| t.track != *id);
            }
            // Nothing may send or play into a bus that is gone.
            for t in p.tracks.iter_mut() {
                if t.sends.iter().any(|s| s.to == *id) || t.output == Some(*id) {
                    let t = Arc::make_mut(t);
                    t.sends.retain(|s| s.to != *id);
                    if t.output == Some(*id) {
                        t.output = None;
                    }
                }
            }
        }
        Op::DuplicateTrack {
            id,
            clips,
            index,
            states,
        } => {
            let i = p.track_index(*id).ok_or("no such track")?;
            if p.tracks[i].x.folder && !p.children(*id).is_empty() {
                // 1.6.2 folders: the folder with its tracks, wired inside
                // as the original is.
                let end = p.subtree_end(i);
                let mut map: Vec<(u32, u32)> = Vec::new();
                let mut copies: Vec<Track> = Vec::new();
                for j in i..end {
                    let t = duplicate_track(p, j, *clips, states);
                    map.push((p.tracks[j].id, t.id));
                    copies.push(t);
                }
                let new_of = |o: u32| map.iter().find(|(a, _)| *a == o).map(|(_, b)| *b);
                for t in copies.iter_mut() {
                    if let Some(n) = t.x.parent.and_then(new_of) {
                        t.x.parent = Some(n);
                    }
                    if let Some(n) = t.output.and_then(new_of) {
                        t.output = Some(n);
                    }
                    for s in t.sends.iter_mut() {
                        if let Some(n) = new_of(s.to) {
                            s.to = n;
                        }
                    }
                    for k in t.x.keys.iter_mut() {
                        if let Some(n) = new_of(k.from) {
                            k.from = n;
                        }
                    }
                }
                let at = index.unwrap_or(end).min(p.tracks.len());
                for (k, t) in copies.into_iter().enumerate() {
                    p.tracks.insert(at + k, Arc::new(t));
                }
            } else {
                let t = duplicate_track(p, i, *clips, states);
                let at = index.unwrap_or(i + 1).min(p.tracks.len());
                p.tracks.insert(at, Arc::new(t));
            }
        }
        Op::TakesToTracks { clip, states } => {
            let (t, c) = p.find_clip(*clip).ok_or("no such clip")?;
            let (tid, c) = (t.id, (**c).clone());
            if c.takes() < 2 {
                return Err("the clip has one take".into());
            }
            let i = p.track_index(tid).ok_or("no such track")?;
            let base = t.name.trim().to_string();
            for k in 0..c.takes() {
                let mut nt = duplicate_track(p, i, false, states);
                if !base.is_empty() {
                    let name = format!("{base} T{}", k + 1);
                    if !p.tracks.iter().any(|x| x.name == name) {
                        nt.name = name;
                    }
                }
                nt.x.group = None;
                let id = p.new_id();
                if let Some(n) = crate::taketools::take_clip(&c, k, id) {
                    nt.clips.push(Arc::new(n));
                }
                p.tracks
                    .insert((i + 1 + k).min(p.tracks.len()), Arc::new(nt));
            }
        }
        Op::MoveTrack { id, index } => {
            // 1.6.2 folders: a folder moves with its tracks (a block); a
            // track stays in its folder (`SetParent` moves it out).
            let r = crate::folders::block(p, *id).ok_or("no such track")?;
            let moved: Vec<Arc<Track>> = p.tracks.drain(r).collect();
            let at = (*index).min(p.tracks.len());
            for (k, t) in moved.into_iter().enumerate() {
                p.tracks.insert(at + k, t);
            }
        }
        Op::NewFolder { ids, name, index } => {
            crate::folders::new_folder(p, ids, name, *index)?;
        }
        Op::SetParent { id, parent, index } => {
            crate::folders::move_into(p, *id, *parent, *index)?;
        }
        Op::Unfolder { id } => {
            crate::folders::unfolder(p, *id)?;
        }
        Op::SetTrack { id, field } => {
            let bus_ok = |p: &Project, to: u32| {
                p.track(to).is_some_and(|b| b.kind == TrackKind::Bus) && to != *id
            };
            if let TrackField::Output(Some(to)) = field {
                if !bus_ok(p, *to) {
                    return Err("the output must be another bus".into());
                }
            }
            // 1.6.1 route
            let vca = p.track(*id).is_some_and(|t| t.kind == TrackKind::Vca);
            if vca && matches!(field, TrackField::Output(Some(_)) | TrackField::Vcas(_)) {
                return Err("a VCA has no sound of its own to route".into());
            }
            if let TrackField::Vcas(v) = field {
                if v.iter()
                    .any(|x| !p.track(*x).is_some_and(|t| t.kind == TrackKind::Vca))
                {
                    return Err("a track follows VCA faders only".into());
                }
            }
            if let TrackField::Arm(true) = field {
                if p.track(*id).is_some_and(|t| t.x.rec_safe) {
                    return Err("the track is record safe (its track menu unlocks it)".into());
                }
            }
            // 1.16 drumlayers: another track that has clips of its own.
            if let TrackField::MidiFrom(Some(from)) = field {
                let ok = *from != *id
                    && p.track(*from).is_some_and(|f| {
                        matches!(f.kind, TrackKind::Instrument) && f.x.midi_from.is_none()
                    });
                if !ok {
                    return Err("MIDI comes from another instrument track".into());
                }
            }
            // 1.16 drums2: an audio track plays an instrument track's output.
            if let TrackField::AuxFrom(Some(a)) = field {
                let ok = a.track != *id
                    && p.track(*id).is_some_and(|t| t.kind == TrackKind::Audio)
                    && p.track(a.track)
                        .is_some_and(|f| f.kind == TrackKind::Instrument && f.instrument.is_some());
                if !ok {
                    return Err("a kit output is an audio track playing an instrument track".into());
                }
            }
            let t = track_mut(p, *id)?;
            match field.clone() {
                TrackField::Name(v) => {
                    // 1.6.5 tracks: clips still named after the track
                    // ("AUDIO 1 T1") take the new name; typed ones stay.
                    for c in t.clips.iter_mut() {
                        if let Some(n) = crate::model::follow_name(&c.name, &t.name, &v) {
                            Arc::make_mut(c).name = n;
                        }
                    }
                    t.name = v
                }
                TrackField::Color(v) => {
                    t.color = v;
                    t.x.color_set = true;
                }
                TrackField::Gain(v) => t.gain_db = v.clamp(-24.0, 24.0),
                TrackField::Volume(v) => t.volume_db = v.clamp(-144.0, 12.0),
                TrackField::Pan(v) => t.pan = v.clamp(-1.0, 1.0),
                TrackField::Mute(v) => t.mute = v,
                TrackField::Solo(v) => t.solo = v,
                TrackField::Phase(v) => t.phase = v,
                TrackField::Arm(v) => {
                    t.arm = v && t.kind != TrackKind::Bus && t.kind != TrackKind::Vca
                }
                TrackField::Monitor(v) => t.monitor = v,
                TrackField::Input(v) => t.input = v,
                TrackField::Output(v) => t.output = v,
                TrackField::Height(v) => t.height = crate::views::clamp(v),
                TrackField::Frozen(v) => t.frozen = v,
                TrackField::Drum(v) => t.drum = v,
                TrackField::Group(v) => t.x.group = v,
                TrackField::RecMode(m) => t.x.rec_mode = m.min(1),
                TrackField::RecSafe(v) => {
                    t.x.rec_safe = v;
                    if v {
                        t.arm = false;
                    }
                }
                TrackField::Reamp(r) => t.x.reamp = r,
                TrackField::KeepDi(v) => t.x.no_di = !v,
                TrackField::Vcas(mut v) => {
                    v.dedup();
                    t.x.vcas = v;
                }
                TrackField::Collapsed(v) => t.x.collapsed = v && t.x.folder,
                TrackField::MixCollapsed(v) => t.x.mix_closed = v && t.x.folder,
                TrackField::Hide(v) => t.x.hide = v & (HIDE_RECORD | HIDE_MIX),
                TrackField::TimeOffset(v) => t.x.time_offset_ms = clamp_time_offset(v),
                TrackField::LanesH(v) => t.x.lanes_h = v.min(2000),
                TrackField::LaneH(cc, v) => t.x.set_lane_h(cc, v),
                TrackField::AutoOpen(v) => t.x.auto_open = v,
                TrackField::AutoH(v) => t.x.auto_h = v.min(400),
                TrackField::BassSound(m) => t.x.bass_sound = m,
                TrackField::Feel(f) => {
                    t.x.feel = f.map(|mut f| {
                        f.amount = f.amount.clamp(0.0, 1.5);
                        f
                    })
                }
                TrackField::MidiFrom(v) => t.x.midi_from = v,
                TrackField::AuxFrom(v) => t.x.aux_from = v,
                TrackField::Baked(v) => t.x.baked = v,
                // 1.19 editx
                TrackField::Notes(v) => t.x.notes = v,
                TrackField::Lock(v) => t.x.lock = v,
                TrackField::AutoColor(v) => t.color = v,
            }
            if matches!(field, TrackField::Output(_)) && has_cycle(p) {
                return Err("that would make a loop of busses".into());
            }
        }
        Op::AddSlot {
            track,
            plugin,
            instrument,
            index,
            state,
        } => {
            if crate::plugins::find(plugin).is_none() {
                return Err(format!("no plugin {plugin}"));
            }
            let id = p.new_id();
            let slot = Slot {
                id,
                plugin: plugin.clone(),
                state: state.clone(),
                bypass: false,
            };
            if *track == 0 {
                let at = index.unwrap_or(p.master.fx.len()).min(p.master.fx.len());
                p.master.fx.insert(at, slot);
            } else {
                let t = track_mut(p, *track)?;
                if t.kind == TrackKind::Vca {
                    return Err("a VCA fader has no sound for plugins".into());
                }
                if *instrument {
                    if t.kind != TrackKind::Instrument {
                        return Err("only instrument tracks have an instrument".into());
                    }
                    t.instrument = Some(slot);
                } else {
                    let at = index.unwrap_or(t.fx.len()).min(t.fx.len());
                    t.fx.insert(at, slot);
                }
            }
        }
        Op::RemoveSlot { id } => {
            // 1.19 mix
            p.fx_mix.remove(id);
            if let Some(i) = p.master.fx.iter().position(|s| s.id == *id) {
                p.master.fx.remove(i);
            } else {
                let tid = p.slot_track(*id).ok_or("no such plugin")?.id;
                let t = track_mut(p, tid)?;
                if t.instrument.as_ref().is_some_and(|s| s.id == *id) {
                    t.instrument = None;
                }
                t.fx.retain(|s| s.id != *id);
                t.x.keys.retain(|k| k.slot != *id);
                t.automation
                    .retain(|l| !matches!(&l.target, Target::Param(s, _) if s == id));
            }
            p.master
                .automation
                .retain(|l| !matches!(&l.target, Target::Param(s, _) if s == id));
            // 1.8.0 master: a preset's plugin removed by hand is off.
            if !p.master.look.is_empty() {
                let ids: Vec<u32> = p.master.fx.iter().map(|s| s.id).collect();
                p.master.look.prune(|s| ids.contains(&s));
            }
        }
        Op::MoveSlot { id, index } => {
            let list: &mut Vec<Slot> = if p.master.fx.iter().any(|s| s.id == *id) {
                &mut p.master.fx
            } else {
                let tid = p.slot_track(*id).ok_or("no such plugin")?.id;
                &mut track_mut(p, tid)?.fx
            };
            let i = list
                .iter()
                .position(|s| s.id == *id)
                .ok_or("an instrument does not move")?;
            let s = list.remove(i);
            let at = (*index).min(list.len());
            list.insert(at, s);
        }
        Op::SetSlotState { id, state } | Op::SetPreset { id, state, .. } => {
            p.slot_mut(*id).ok_or("no such plugin")?.state = state.clone();
        }
        Op::BypassSlot { id, on } => {
            p.slot_mut(*id).ok_or("no such plugin")?.bypass = *on;
        }
        // 1.19 mix
        Op::SetFxMix { id, mix } => {
            if p.slot(*id).is_none() {
                return Err("no such plugin".into());
            }
            let m = if mix.is_finite() {
                mix.clamp(0.0, 1.0)
            } else {
                1.0
            };
            if m >= 0.995 {
                p.fx_mix.remove(id);
            } else {
                p.fx_mix.insert(*id, (m * 1000.0).round() / 1000.0);
            }
        }
        Op::AddSend {
            track,
            to,
            level_db,
            pre,
        } => {
            if !p
                .track(*to)
                .is_some_and(|b| b.kind == TrackKind::Bus && b.id != *track)
            {
                return Err("a send goes to another bus".into());
            }
            if p.track(*track).is_some_and(|t| t.kind == TrackKind::Vca) {
                return Err("a VCA has no sound of its own to send".into());
            }
            let t = track_mut(p, *track)?;
            if t.sends.iter().any(|s| s.to == *to) {
                return Err("that send is there already".into());
            }
            t.sends.push(Send {
                to: *to,
                level_db: *level_db,
                pre: *pre,
            });
            if has_cycle(p) {
                return Err("that would make a loop of busses".into());
            }
        }
        Op::SetSend {
            track,
            index,
            level_db,
            pre,
        } => {
            let t = track_mut(p, *track)?;
            let s = t.sends.get_mut(*index).ok_or("no such send")?;
            s.level_db = level_db.clamp(-144.0, 6.0);
            s.pre = *pre;
        }
        Op::RemoveSend { track, index } => {
            let t = track_mut(p, *track)?;
            if *index >= t.sends.len() {
                return Err("no such send".into());
            }
            t.sends.remove(*index);
            t.automation.retain(|l| l.target != Target::Send(*index));
            for l in t.automation.iter_mut() {
                if let Target::Send(i) = &mut l.target {
                    if *i > *index {
                        *i -= 1;
                    }
                }
            }
        }
        Op::AddClip { track, clip } => {
            let id = p.new_id();
            // 1.17 names: a clip another track named takes this one's name.
            let adopted = p.track(*track).and_then(|to| {
                crate::model::adopt_name(
                    &clip.name,
                    p.tracks.iter().map(|o| o.name.as_str()),
                    &to.name,
                )
            });
            let t = track_mut(p, *track)?;
            if t.kind == TrackKind::Bus {
                return Err("busses have no clips".into());
            }
            if t.kind == TrackKind::Vca {
                return Err("VCA faders have no clips".into());
            }
            let mut c = clip.clone();
            c.id = id;
            if let Some(n) = adopted {
                c.name = n;
            }
            if c.name.is_empty() && c.is_midi() {
                // "SYNTH T2": named after the track and the take.
                c.name = crate::model::next_take_name(t);
            }
            insert_sorted(t, c);
        }
        Op::RemoveClips { ids } => {
            for t in p.tracks.iter_mut() {
                if t.clips.iter().any(|c| ids.contains(&c.id)) {
                    Arc::make_mut(t).clips.retain(|c| !ids.contains(&c.id));
                }
            }
        }
        Op::MoveClips { ids, beats, tracks } => {
            let mut moved: Vec<(usize, Clip)> = Vec::new();
            for (ti, t) in p.tracks.iter_mut().enumerate() {
                if t.clips.iter().any(|c| ids.contains(&c.id)) {
                    let t = Arc::make_mut(t);
                    let mut keep = Vec::with_capacity(t.clips.len());
                    for c in t.clips.drain(..) {
                        if ids.contains(&c.id) {
                            moved.push((ti, (*c).clone()));
                        } else {
                            keep.push(c);
                        }
                    }
                    t.clips = keep;
                }
            }
            for (ti, mut c) in moved {
                c.start = (c.start + beats).max(0.0);
                let from_kind = p.tracks[ti].kind;
                let want = ti as i64 + *tracks as i64;
                // The nearest track of a fitting kind in that direction.
                let to = if want >= 0 && (want as usize) < p.tracks.len() {
                    let w = want as usize;
                    let fits = |k: TrackKind| {
                        k != TrackKind::Bus
                            && (k == from_kind || (c.is_midi() == (k == TrackKind::Instrument)))
                    };
                    if fits(p.tracks[w].kind) {
                        w
                    } else {
                        ti
                    }
                } else {
                    ti
                };
                if to != ti {
                    // 1.17 names: "SAMPLE T1" moved to SNARE is "SNARE T1".
                    if let Some(n) =
                        crate::model::follow_name(&c.name, &p.tracks[ti].name, &p.tracks[to].name)
                    {
                        c.name = n;
                    }
                }
                insert_sorted(Arc::make_mut(&mut p.tracks[to]), c);
            }
        }
        Op::SetGainEnv { clip, env } => {
            let tid = p.find_clip(*clip).ok_or("no such clip")?.0.id;
            let t = track_mut(p, tid)?;
            let c = t
                .clips
                .iter_mut()
                .find(|c| c.id == *clip)
                .ok_or("no such clip")?;
            match &mut Arc::make_mut(c).data {
                ClipData::Audio { ext, .. } => {
                    let mut e = env.clone();
                    e.sort_by_key(|q| q.0);
                    e.dedup_by(|a, b| a.0 == b.0);
                    ext.env = e;
                }
                _ => return Err("not an audio clip".into()),
            }
        }
        Op::SetClip { clip } => {
            let tid = p.find_clip(clip.id).ok_or("no such clip")?.0.id;
            let t = track_mut(p, tid)?;
            t.clips.retain(|c| c.id != clip.id);
            let mut c = clip.clone();
            c.start = c.start.max(0.0);
            if let Some(m) = c.midi_mut() {
                m.sort();
            }
            insert_sorted(t, c);
        }
        Op::SplitClips { ids, at } => {
            let tm = TempoMap::new(&p.time, p.sample_rate);
            let mut new_ids: Vec<u32> = Vec::new();
            for t in 0..p.tracks.len() {
                let hits: Vec<Arc<Clip>> = p.tracks[t]
                    .clips
                    .iter()
                    .filter(|c| ids.contains(&c.id) && c.start < *at && clip_end(c, &tm) > *at)
                    .cloned()
                    .collect();
                for c in hits {
                    let rid = p.new_id();
                    new_ids.push(rid);
                    let (l, r) = split_clip(&c, *at, rid, &tm);
                    let tr = Arc::make_mut(&mut p.tracks[t]);
                    tr.clips.retain(|x| x.id != c.id);
                    insert_sorted(tr, l);
                    insert_sorted(tr, r);
                }
            }
        }
        Op::JoinClips { ids } => {
            for t in p.tracks.iter_mut() {
                let mut sel: Vec<Arc<Clip>> = t
                    .clips
                    .iter()
                    .filter(|c| ids.contains(&c.id) && c.is_midi())
                    .cloned()
                    .collect();
                if sel.len() < 2 {
                    continue;
                }
                sel.sort_by(|a, b| a.start.total_cmp(&b.start));
                let start = sel[0].start;
                let mut end = start;
                let mut take = MidiTake::default();
                for c in &sel {
                    if let ClipData::Midi { len, .. } = &c.data {
                        end = end.max(c.start + len);
                    }
                    if let Some(m) = c.played_midi() {
                        let off = c.start - start;
                        take.notes
                            .extend(m.notes.iter().map(|n| Note(n.0 + off, n.1, n.2, n.3, n.4)));
                        for l in &m.cc {
                            let dst = take.lane_like_mut(l);
                            dst.points
                                .extend(l.points.iter().map(|&(b, v)| (b + off, v)));
                        }
                    }
                }
                take.sort();
                let joined = Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: sel[0].id,
                    start,
                    name: sel[0].name.clone(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        looped: None,
                        len: end - start,
                        takes: vec![take],
                    },
                };
                let t = Arc::make_mut(t);
                t.clips.retain(|c| !sel.iter().any(|s| s.id == c.id));
                insert_sorted(t, joined);
            }
        }
        Op::DuplicateClips { ids } => {
            let tm = TempoMap::new(&p.time, p.sample_rate);
            let all: Vec<(u32, Arc<Clip>)> = p
                .tracks
                .iter()
                .flat_map(|t| {
                    t.clips
                        .iter()
                        .filter(|c| ids.contains(&c.id))
                        .map(move |c| (t.id, c.clone()))
                })
                .collect();
            if all.is_empty() {
                return Ok(());
            }
            let start = all.iter().map(|(_, c)| c.start).fold(f64::MAX, f64::min);
            let end = all
                .iter()
                .map(|(_, c)| clip_end(c, &tm))
                .fold(f64::MIN, f64::max);
            // Whole bars in bar mode, so copies stay on the grid.
            let mut len = end - start;
            if !tm.free {
                let bl = tm.bar_len(start);
                len = (len / bl).ceil().max(1.0) * bl;
            }
            for (tid, c) in all {
                let mut d = (*c).clone();
                d.id = p.new_id();
                d.start += len;
                insert_sorted(track_mut(p, tid)?, d);
            }
        }
        Op::SetLane { track, lane } => {
            let mut lane = lane.clone();
            lane.points.sort_by(|a, b| a.0.total_cmp(&b.0));
            let list = if *track == 0 {
                &mut p.master.automation
            } else {
                &mut track_mut(p, *track)?.automation
            };
            match list.iter_mut().find(|l| l.target == lane.target) {
                Some(l) => *l = lane,
                None => list.push(lane),
            }
        }
        Op::RemoveLane { track, target } => {
            let list = if *track == 0 {
                &mut p.master.automation
            } else {
                &mut track_mut(p, *track)?.automation
            };
            list.retain(|l| &l.target != target);
        }
        Op::SetTime { time } => {
            if time.tempo.is_empty() {
                return Err("a tempo is needed".into());
            }
            p.time = time.clone();
        }
        Op::Retime { time, .. } => {
            if time.tempo.is_empty() {
                return Err("a tempo is needed".into());
            }
            crate::retime::retime(p, time);
        }
        Op::SetPartScene { scene } => {
            if !p.parts.iter().any(|q| q.id == scene.part) {
                return Err("no such part".into());
            }
            p.scenes.retain(|s| s.part != scene.part);
            if scene.morph_bars > 0 || scene.snap.is_some() {
                p.scenes.push(scene.clone());
            }
        }
        Op::FollowTempo { tempo } => {
            if tempo.is_empty() {
                return Err("a tempo is needed".into());
            }
            p.time.tempo = tempo.clone();
        }
        Op::SetParts { parts } => {
            let mut parts = parts.clone();
            for part in parts.iter_mut() {
                if part.id == 0 {
                    part.id = p.new_id();
                }
                if part.end < part.start {
                    std::mem::swap(&mut part.start, &mut part.end);
                }
            }
            parts.sort_by(|a, b| a.start.total_cmp(&b.start));
            p.parts = parts;
            crate::links::tidy(p);
        }
        Op::SetSongs { songs } => {
            let mut songs = songs.clone();
            for song in songs.iter_mut() {
                if song.id == 0 {
                    song.id = p.new_id();
                }
                if song.end < song.start {
                    std::mem::swap(&mut song.start, &mut song.end);
                }
                song.start = song.start.max(0.0);
            }
            songs.retain(|s| s.end - s.start > 1e-9);
            songs.sort_by(|a, b| a.start.total_cmp(&b.start));
            p.songs = songs;
        }
        Op::SetMarkers { markers } => {
            let mut markers = markers.clone();
            for m in markers.iter_mut() {
                if m.id == 0 {
                    m.id = p.new_id();
                }
            }
            markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            p.markers = markers;
        }
        Op::SetLyrics { lyrics } => {
            let mut lyrics = lyrics.clone();
            for l in lyrics.iter_mut() {
                if l.id == 0 {
                    l.id = p.new_id();
                }
                l.beat = l.beat.max(0.0);
                l.text = l.text.trim().to_string();
            }
            lyrics.retain(|l| !l.text.is_empty());
            lyrics.sort_by(|a, b| {
                a.beat
                    .total_cmp(&b.beat)
                    .then(a.kind.cmp_key().cmp(&b.kind.cmp_key()))
            });
            p.lyrics = lyrics;
        }
        Op::SetLoop { range } => p.looping = *range,
        Op::SetXFades { on } => p.xfades = *on,
        Op::SetOnTop { on } => p.on_top = *on,
        Op::SetNoise { profile } => p.noise = profile.clone(),
        Op::SetPunch { range } => p.punch = *range,
        Op::SetClick { click } => p.click = click.clone(),
        Op::SetClickLevel {
            volume_db,
            accent_db,
        } => {
            if !volume_db.is_finite() || !accent_db.is_finite() {
                return Err("click level is not a number".into());
            }
            p.click.volume_db =
                volume_db.clamp(crate::model::CLICK_DB_MIN, crate::model::CLICK_DB_MAX);
            p.click.accent_db = if *accent_db == crate::model::CLICK_ACCENT_DB {
                *accent_db
            } else {
                accent_db.clamp(0.0, crate::model::CLICK_ACCENT_MAX)
            };
        }
        Op::SetCueMix { cue, field } => crate::cues::apply(p, *cue, field)?,
        Op::SetMaster { field } => match field {
            MasterField::Volume(v) => p.master.volume_db = v.clamp(-144.0, 12.0),
            MasterField::Limiter(v) => p.master.limiter = *v,
            MasterField::Ceiling(v) => p.master.ceiling_db = v.clamp(-12.0, 0.0),
            MasterField::Desk(v) => {
                p.master.desk = (*v).min(nirustrip::params::MODELS.len() as u8 - 1)
            }
            MasterField::Heat(h) => {
                let mut h = *h;
                h.amount = h.amount.clamp(0.0, 1.0);
                h.tone = h.tone.clamp(-1.0, 1.0);
                h.drift = h.drift.clamp(0.0, 1.0);
                p.master.heat = h;
            }
            MasterField::Look(l) => {
                let mut l = l.clone();
                let ids: Vec<u32> = p.master.fx.iter().map(|s| s.id).collect();
                l.prune(|id| ids.contains(&id));
                for c in l.characters.iter_mut() {
                    c.amount = c.amount.clamp(0.0, 1.0);
                }
                p.master.look = l;
            }
        },
        Op::SetAmount {
            index,
            amount,
            states,
        } => {
            let c = p
                .master
                .look
                .characters
                .get_mut(*index)
                .ok_or("no such master character")?;
            c.amount = amount.clamp(0.0, 1.0);
            for (id, st) in states {
                p.slot_mut(*id).ok_or("no such plugin")?.state = st.clone();
            }
        }
        // 1.19 export
        Op::SetRelease { release } => {
            p.release = release.clone().filter(|r| !r.is_empty()).map(Box::new);
        }
        // 1.17 mix
        Op::SetMixing { mixing } => {
            p.mixing = mixing.clone().filter(|m| !m.is_empty()).map(Box::new);
        }
        // 1.16 feel
        Op::SetFeel { feel } => {
            if let (Some(old), Some(new)) = (p.feel.as_ref(), feel.as_ref()) {
                if old.locked && new.locked && !old.same_sound(new) {
                    return Err("FEEL is locked (unlock it first)".into());
                }
            }
            p.feel = feel.clone().map(|mut f| {
                f.amount = f.amount.clamp(0.0, 1.0);
                f.energy = f.energy.clamp(0.0, 1.0);
                Box::new(f)
            });
        }
        Op::BakeFeel { clips } => {
            crate::feel::bake(p, clips)?;
        }
        Op::RestoreFeel { clips } => {
            crate::feel::restore(p, clips)?;
        }
        Op::DiscardPreFeel { clips } => {
            crate::feel::discard(p, clips);
        }
        Op::ClipFeel { clips, off } => {
            for t in p.tracks.iter_mut() {
                if !t.clips.iter().any(|c| clips.contains(&c.id) && c.is_midi()) {
                    continue;
                }
                for c in std::sync::Arc::make_mut(t).clips.iter_mut() {
                    if clips.contains(&c.id) && c.is_midi() {
                        Arc::make_mut(c).x.feel_off = *off;
                    }
                }
            }
        }
        Op::SetName { name } => p.name = name.clone(),
        Op::SetNotes { notes } => p.notes = notes.clone(),
        // 1.19 editx
        Op::SetClipNotes { clip, notes } => {
            let tid = p.find_clip(*clip).ok_or("no such clip")?.0.id;
            let t = track_mut(p, tid)?;
            for c in t.clips.iter_mut().filter(|c| c.id == *clip) {
                Arc::make_mut(c).x.notes = notes.clone();
            }
        }
        Op::Ripple {
            from,
            by,
            tracks,
            keep,
        } => crate::editx::shift_later(p, *from, *by, tracks, keep),
        Op::Razor { ranges, by, copy } => crate::editx::razor(p, ranges, *by, *copy),
        Op::InsertTime { at, len } => crate::arrange::insert_time(p, *at, *len),
        Op::DeleteTime { start, end } => {
            crate::arrange::delete_time(p, *start, *end);
            crate::links::tidy(p);
        }
        Op::CopyTime { start, end, to } => {
            crate::arrange::copy_time(p, *start, *end, *to);
            crate::links::tidy(p);
        }
        Op::PasteSection { section, to } => crate::arrange::paste_section(p, section, *to),
        Op::MoveTime { start, end, to } => {
            crate::arrange::move_time(p, *start, *end, *to);
            crate::links::tidy(p);
        }
        Op::LinkParts { from, starts } => crate::links::apply_link(p, *from, starts)?,
        Op::FillPart {
            start,
            end,
            remove,
            add,
            lanes,
        } => crate::links::apply_fill(p, *start, *end, remove, add, lanes)?,
        // 1.6.1 route
        Op::SetKey { slot, from } => {
            let t = p.slot_track(*slot).ok_or("no such plugin")?;
            let tid = t.id;
            if !t.fx.iter().any(|s| s.id == *slot) {
                return Err("only an effect has a key input".into());
            }
            let plugin = p.slot(*slot).map(|s| s.plugin.clone()).unwrap_or_default();
            if !crate::plugins::find(&plugin).is_some_and(|e| e.sidechain) {
                return Err("that plugin has no key input".into());
            }
            if let Some(f) = from {
                let ok = p
                    .track(*f)
                    .is_some_and(|k| k.kind != TrackKind::Vca && k.id != tid);
                if !ok {
                    return Err("the key comes from another track or bus".into());
                }
            }
            let t = track_mut(p, tid)?;
            t.x.keys.retain(|k| k.slot != *slot);
            if let Some(f) = from {
                t.x.keys.push(KeyIn {
                    slot: *slot,
                    from: *f,
                });
            }
            if has_cycle(p) {
                return Err("that would make a loop: the key track would hear this track".into());
            }
        }
        Op::NewVca { name, members } => {
            let id = p.new_id();
            let n = p.tracks.iter().filter(|t| t.kind == TrackKind::Vca).count() + 1;
            let name = if name.trim().is_empty() {
                format!("VCA {n}")
            } else {
                name.clone()
            };
            let mut t = Track::new(id, &name, TrackKind::Vca);
            t.height = 40;
            p.tracks.push(Arc::new(t));
            // The members' edit groups come along.
            let mut members = members.clone();
            for m in members.clone() {
                if let Some(g) = p.track(m).and_then(|t| t.x.group) {
                    for t in p.tracks.iter().filter(|t| t.x.group == Some(g)) {
                        if !members.contains(&t.id) {
                            members.push(t.id);
                        }
                    }
                }
            }
            for m in &members {
                let ok = p.track(*m).is_some_and(|t| t.kind != TrackKind::Vca);
                if ok {
                    let t = track_mut(p, *m)?;
                    if !t.x.vcas.contains(&id) {
                        t.x.vcas.push(id);
                    }
                }
            }
        }
        Op::AddMod { kind, targets } => {
            let id = p.new_id();
            let name = crate::modulate::new_name(p, kind);
            p.mods.push(crate::modulate::Modulator {
                id,
                name,
                on: true,
                kind: kind.clone(),
                targets: targets.clone(),
            });
        }
        Op::SetMod { m } => {
            let k = p
                .mods
                .iter()
                .position(|x| x.id == m.id)
                .ok_or("no such modulator")?;
            p.mods[k] = m.clone();
        }
        Op::RemoveMod { id } => {
            let k = p
                .mods
                .iter()
                .position(|x| x.id == *id)
                .ok_or("no such modulator")?;
            p.mods.remove(k);
        }
        Op::SetHeights { heights } => {
            for (id, h) in heights {
                if let Some(t) = p.track_mut(*id) {
                    t.height = crate::views::clamp(*h);
                }
            }
        }
        Op::SetRefs { refs } => p.references = crate::refs::clean(refs),
        Op::SetViews { views } => {
            let mut v = views.clone();
            v.retain(|x| (1..=crate::views::SLOTS).contains(&x.slot));
            v.sort_by_key(|x| x.slot);
            v.dedup_by_key(|x| x.slot);
            p.views = v;
        }
        Op::Batch { ops } => {
            for o in ops {
                apply(p, o)?;
            }
            if !p.mods.is_empty() {
                crate::modulate::check(p)?;
            }
        }
    }
    Ok(())
}

fn insert_sorted(t: &mut Track, c: Clip) {
    let at = t.clips.partition_point(|x| x.start <= c.start);
    t.clips.insert(at, Arc::new(c));
}

/// A clip cut in two at `at` (absolute beats); the right half gets `rid`.
pub fn split_clip(c: &Clip, at: f64, rid: u32, tm: &TempoMap) -> (Clip, Clip) {
    let mut l = c.clone();
    // A looped clip is split as the notes it plays.
    crate::model::unloop(&mut l);
    let mut r = l.clone();
    r.id = rid;
    r.start = at;
    let off = at - c.start;
    if !l.comp.is_empty() {
        let units = match &l.data {
            ClipData::Midi { .. } => off,
            ClipData::Audio { .. } => (tm.beat_to_sample(at) - tm.beat_to_sample(c.start))
                .round()
                .max(0.0),
        };
        let (a, b) = crate::comp::split(&l, units);
        let (xa, xb) = crate::comp::split_xf(&l, units);
        l.comp = a;
        r.comp = b;
        l.x.xf = xa;
        r.x.xf = xb;
        crate::comp::tidy(&mut l);
        crate::comp::tidy(&mut r);
    }
    // 1.11.0 proj: the comps that wait are cut too.
    if c.x.comps.len() > 1 {
        let units = match &c.data {
            ClipData::Midi { .. } => off,
            ClipData::Audio { .. } => (tm.beat_to_sample(at) - tm.beat_to_sample(c.start))
                .round()
                .max(0.0),
        };
        crate::comps::split_others(c, units, &mut l, &mut r);
    }
    match (&mut l.data, &mut r.data) {
        (
            ClipData::Midi {
                len: ll, takes: lt, ..
            },
            ClipData::Midi {
                len: rl, takes: rt, ..
            },
        ) => {
            *rl = (*ll - off).max(0.0);
            *ll = off;
            for t in lt.iter_mut() {
                t.notes.retain(|n| n.0 < off);
                for n in t.notes.iter_mut() {
                    n.1 = n.1.min(off - n.0);
                }
                for lane in t.cc.iter_mut() {
                    lane.points.retain(|p| p.0 < off);
                }
            }
            for t in rt.iter_mut() {
                // The value a controller had at the cut carries on.
                for lane in t.cc.iter_mut() {
                    let before = lane.points.iter().rev().find(|p| p.0 < off).map(|p| p.1);
                    lane.points.retain(|p| p.0 >= off);
                    for p in lane.points.iter_mut() {
                        p.0 -= off;
                    }
                    if let Some(v) = before {
                        if lane.points.first().is_none_or(|p| p.0 > 0.0) {
                            lane.points.insert(0, (0.0, v));
                        }
                    }
                }
                t.notes.retain(|n| n.0 >= off);
                for n in t.notes.iter_mut() {
                    n.0 -= off;
                }
            }
        }
        (
            ClipData::Audio {
                frames: lf,
                takes: lt,
                fade_out: lfo,
                ext: lx,
                ..
            },
            ClipData::Audio {
                frames: rf,
                takes: rt,
                fade_in: rfi,
                looped: rlp,
                ext: rx,
                ..
            },
        ) => {
            let cut = (tm.beat_to_sample(at) - tm.beat_to_sample(c.start))
                .round()
                .max(0.0) as u64;
            let cut = cut.min(*lf);
            *rf = *lf - cut;
            *lf = cut;
            *lfo = 0;
            *rfi = 0;
            let (le, re) = crate::model::split_env(&lx.env, cut);
            lx.env = le;
            rx.env = re;
            let _ = lt;
            match rlp {
                // A looped clip: the right half loops on, in phase.
                Some((l, p)) if *l >= crate::audioedit::MIN_LOOP => *p = (*p + cut) % *l,
                _ => {
                    for t in rt.iter_mut() {
                        t.src += cut;
                    }
                }
            }
        }
        _ => {}
    }
    (l, r)
}

/// Whether busses play into each other in a circle.
pub fn has_cycle(p: &Project) -> bool {
    let n = p.tracks.len();
    let idx = |id: u32| p.tracks.iter().position(|t| t.id == id);
    let edges: Vec<Vec<usize>> = p
        .tracks
        .iter()
        .map(|t| {
            t.sends
                .iter()
                .filter_map(|s| idx(s.to))
                .chain(t.output.and_then(idx))
                // 1.6.1 route: a key's source is heard before its track.
                .chain(
                    p.tracks
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.x.keys.iter().any(|k| k.from == t.id))
                        .map(|(j, _)| j),
                )
                .collect()
        })
        .collect();
    // 0 new, 1 on the path, 2 done.
    let mut state = vec![0u8; n];
    fn visit(i: usize, e: &[Vec<usize>], s: &mut [u8]) -> bool {
        if s[i] == 1 {
            return true;
        }
        if s[i] == 2 {
            return false;
        }
        s[i] = 1;
        for &j in &e[i] {
            if visit(j, e, s) {
                return true;
            }
        }
        s[i] = 2;
        false
    }
    (0..n).any(|i| visit(i, &edges, &mut state))
}

// 1.12.0 auto
/// Undo and redo keep which automation lanes Record shows (and their
/// height) as they are now: they are how the tracks look, not an edit.
/// A track that gets a lane back (a removed lane undone) shows its lanes,
/// so what came back is in sight.
fn keep_auto_view(now: &Project, to: &mut Project) {
    // 1.20 refs: the references are only heard, no undo step: an undo
    // or redo keeps them as they are.
    if to.references != now.references {
        to.references = now.references.clone();
    }
    for t in to.tracks.iter_mut() {
        let Some(n) = now.track(t.id) else {
            continue;
        };
        let back = t
            .automation
            .iter()
            .any(|l| !n.automation.iter().any(|x| x.target == l.target));
        let open = n.x.auto_open || (back && !t.automation.is_empty());
        if t.x.auto_open != open || t.x.auto_h != n.x.auto_h {
            let x = &mut std::sync::Arc::make_mut(t).x;
            x.auto_open = open;
            x.auto_h = n.x.auto_h;
        }
    }
}

/// The undo history: whole projects (cheap, see `model`).
pub struct History {
    undo: Vec<(Project, String, Option<String>, std::time::Instant)>,
    redo: Vec<(Project, String)>,
    pub limit: usize,
}

impl Default for History {
    fn default() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: 500,
        }
    }
}

impl History {
    /// Apply `op` to `p`, keeping the project from before. On an error
    /// `p` is unchanged.
    pub fn apply(&mut self, p: &mut Project, op: &Op) -> Result<(), String> {
        let before = p.clone();
        if let Err(e) = apply(p, op) {
            *p = before;
            return Err(e);
        }
        if !op.undoable() {
            return Ok(());
        }
        let key = op.merge_key();
        let now = std::time::Instant::now();
        let merges = key.is_some()
            && self.undo.last().is_some_and(|(_, _, k, t)| {
                *k == key && now.duration_since(*t) < std::time::Duration::from_millis(1500)
            });
        if merges {
            if let Some(last) = self.undo.last_mut() {
                last.3 = now;
            }
        } else {
            let what = op.describe_in(&before);
            self.undo.push((before, what, key, now));
            if self.undo.len() > self.limit {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        Ok(())
    }

    /// Undo one step; returns what was undone.
    pub fn undo(&mut self, p: &mut Project) -> Option<String> {
        let (mut before, what, _, _) = self.undo.pop()?;
        keep_auto_view(p, &mut before);
        let now = std::mem::replace(p, before);
        self.redo.push((now, what.clone()));
        Some(what)
    }

    pub fn redo(&mut self, p: &mut Project) -> Option<String> {
        let (mut after, what) = self.redo.pop()?;
        keep_auto_view(p, &mut after);
        let now = std::mem::replace(p, after);
        self.undo
            .push((now, what.clone(), None, std::time::Instant::now()));
        Some(what)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The last `n` undo steps (oldest first) and the redo steps (the
    /// next one first).
    pub fn names(&self, n: usize) -> (Vec<String>, Vec<String>) {
        let from = self.undo.len().saturating_sub(n);
        (
            self.undo[from..].iter().map(|u| u.1.clone()).collect(),
            self.redo
                .iter()
                .rev()
                .take(n)
                .map(|r| r.1.clone())
                .collect(),
        )
    }

    /// Replace the whole project as one undo step (a version restored).
    pub fn replace(&mut self, p: &mut Project, new: Project, what: &str) {
        let before = std::mem::replace(p, new);
        self.undo
            .push((before, what.to_string(), None, std::time::Instant::now()));
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// How many projects in the history (undo and redo) `f` holds for.
    pub fn count(&self, f: &dyn Fn(&Project) -> bool) -> u32 {
        self.undo.iter().filter(|u| f(&u.0)).count() as u32
            + self.redo.iter().filter(|r| f(&r.0)).count() as u32
    }

    /// Forget the undo and redo steps whose project `f` holds for (media
    /// files that are deleted); undo then goes to the step before them.
    /// Returns how many went.
    pub fn forget(&mut self, f: &dyn Fn(&Project) -> bool) -> u32 {
        let n = self.count(f);
        self.undo.retain(|u| !f(&u.0));
        self.redo.retain(|r| !f(&r.0));
        n
    }

    /// Name the last undo step `what` and seal it (1.6.0 ASSIST: an
    /// applied card's step is found by its name).
    pub fn rename_last(&mut self, what: &str) {
        if let Some(last) = self.undo.last_mut() {
            last.1 = what.to_string();
            last.2 = None;
        }
    }

    /// Whether a step named `what` is in the undo list.
    pub fn in_undo(&self, what: &str) -> bool {
        self.undo.iter().any(|u| u.1 == what)
    }

    /// Break merging: the next Op is a step of its own.
    pub fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.2 = None;
        }
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1.20 refs: references are no undo step, and an undo of something
    /// else never takes them away.
    #[test]
    fn undo_keeps_the_references() {
        let mut p = Project::new("t");
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::SetMaster {
                field: MasterField::Volume(-3.0),
            },
        )
        .unwrap();
        let refs = vec![crate::refs::RefSlot {
            path: "/songs/a.flac".into(),
            region: Some([10.0, 40.0]),
        }];
        h.apply(&mut p, &Op::SetRefs { refs: refs.clone() })
            .unwrap();
        assert_eq!(p.references, refs);
        assert!(h.undo(&mut p).is_some());
        assert_eq!(p.master.volume_db, 0.0);
        assert_eq!(p.references, refs);
        assert!(h.redo(&mut p).is_some());
        assert_eq!(p.references, refs);
    }

    #[test]
    fn a_duplicated_track_has_the_same_sound_and_its_own_ids_in_one_undo_step() {
        let mut p = Project::new("t");
        let mut h = History::default();
        let ap = |h: &mut History, p: &mut Project, o: Op| h.apply(p, &o).unwrap();
        ap(
            &mut h,
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Bus,
                name: "REVERB".into(),
                plugin: None,
                index: None,
            },
        );
        ap(
            &mut h,
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "SNARE".into(),
                plugin: Some("nirusample".into()),
                index: Some(0),
            },
        );
        ap(
            &mut h,
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: "VOC".into(),
                plugin: None,
                index: Some(1),
            },
        );
        let bus = p.tracks[2].id;
        let sn = p.tracks[0].id;
        ap(
            &mut h,
            &mut p,
            Op::AddSlot {
                track: sn,
                plugin: "nirudist".into(),
                instrument: false,
                index: None,
                state: "dist-state".into(),
            },
        );
        ap(
            &mut h,
            &mut p,
            Op::AddSend {
                track: sn,
                to: bus,
                level_db: -9.0,
                pre: true,
            },
        );
        let fx = p.tracks[0].fx[0].id;
        let inst = p.tracks[0].instrument.as_ref().unwrap().id;
        ap(
            &mut h,
            &mut p,
            Op::SetLane {
                track: sn,
                lane: Lane {
                    target: Target::Param(fx, "drive".into()),
                    points: vec![(0.0, 0.5), (4.0, 1.0)],
                    on: true,
                },
            },
        );
        for f in [
            TrackField::Volume(-4.5),
            TrackField::Pan(0.25),
            TrackField::Gain(3.0),
            TrackField::Color(9),
            TrackField::Arm(true),
            TrackField::Monitor(Monitor::On),
        ] {
            ap(&mut h, &mut p, Op::SetTrack { id: sn, field: f });
        }
        ap(
            &mut h,
            &mut p,
            Op::AddClip {
                track: sn,
                clip: Clip {
                    id: 0,
                    start: 4.0,
                    name: "SNARE T1".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        len: 4.0,
                        takes: vec![MidiTake {
                            notes: vec![Note(0.0, 0.5, 38, 100, 0)],
                            cc: vec![],
                        }],
                        looped: None,
                    },
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                },
            },
        );
        // Frozen: the copy plays live, its plugins as before the freeze.
        ap(
            &mut h,
            &mut p,
            Op::SetTrack {
                id: sn,
                field: TrackField::Frozen(Some(Frozen {
                    audio: 999,
                    mute: false,
                    bypass: vec![(inst, false), (fx, true)],
                })),
            },
        );
        let undo_before = h.can_undo();
        let n = p.tracks.len();
        let before = p.clone();
        // The engine filled in the instrument's state as it is now.
        ap(
            &mut h,
            &mut p,
            Op::DuplicateTrack {
                id: sn,
                clips: true,
                index: None,
                states: vec![(inst, "sample-now".into())],
            },
        );
        assert!(undo_before);
        assert_eq!(p.tracks.len(), n + 1);
        let (a, b) = (p.tracks[0].clone(), p.tracks[1].clone());
        assert_eq!(b.name, "SNARE 2");
        assert_ne!(a.id, b.id);
        assert!(!b.arm, "only one track stays armed");
        assert_eq!(
            (b.volume_db, b.pan, b.gain_db, b.color, b.monitor),
            (a.volume_db, a.pan, a.gain_db, a.color, a.monitor)
        );
        assert_eq!(b.sends, a.sends);
        assert_eq!(b.input, a.input);
        let bi = b.instrument.as_ref().unwrap();
        assert_eq!(bi.plugin, "nirusample");
        assert_eq!(bi.state, "sample-now");
        assert_ne!(bi.id, inst);
        assert_eq!(b.fx[0].state, "dist-state");
        assert_ne!(b.fx[0].id, fx);
        assert!(b.frozen.is_none());
        assert!(
            !bi.bypass && b.fx[0].bypass,
            "bypass from before the freeze"
        );
        assert_eq!(
            b.automation[0].target,
            Target::Param(b.fx[0].id, "drive".into())
        );
        assert_eq!(b.automation[0].points, a.automation[0].points);
        assert_eq!(b.clips.len(), 1);
        assert_ne!(b.clips[0].id, a.clips[0].id);
        assert_eq!(b.clips[0].data, a.clips[0].data);
        // Every id in the project is unique.
        let mut ids: Vec<u32> = p
            .tracks
            .iter()
            .flat_map(|t| {
                std::iter::once(t.id)
                    .chain(t.slots().map(|s| s.id))
                    .chain(t.clips.iter().map(|c| c.id))
            })
            .collect();
        let k = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), k);
        // Without clips, and a copy of the copy, named on.
        ap(
            &mut h,
            &mut p,
            Op::DuplicateTrack {
                id: b.id,
                clips: false,
                index: None,
                states: vec![],
            },
        );
        assert_eq!(p.tracks[2].name, "SNARE 3");
        assert!(p.tracks[2].clips.is_empty());
        // An audio track's copy shares its files; a bus copies too.
        let voc = p.tracks.iter().find(|t| t.name == "VOC").unwrap().id;
        ap(
            &mut h,
            &mut p,
            Op::DuplicateTrack {
                id: voc,
                clips: true,
                index: Some(0),
                states: vec![],
            },
        );
        assert_eq!(p.tracks[0].name, "VOC 2");
        // One undo step each.
        h.undo(&mut p);
        h.undo(&mut p);
        h.undo(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    fn copies_are_named_on_from_the_first_free_number() {
        let mut p = Project::new("t");
        let mk = |p: &mut Project, name: &str| {
            apply(
                p,
                &Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: name.into(),
                    plugin: Some("nirusynth".into()),
                    index: None,
                },
            )
            .unwrap();
            p.tracks.last().unwrap().clone()
        };
        let a = mk(&mut p, "SNARE");
        assert_eq!(copy_name(&p, &a), "SNARE 2");
        let b = mk(&mut p, "SNARE 2");
        assert_eq!(copy_name(&p, &a), "SNARE 3");
        assert_eq!(copy_name(&p, &b), "SNARE 3");
        let c = mk(&mut p, "TR 808");
        assert_eq!(copy_name(&p, &c), "TR 808 2");
        let d = mk(&mut p, "");
        assert_eq!(copy_name(&p, &d), "NIRUSYNTH 2");
        let e = mk(&mut p, "1979");
        assert_eq!(copy_name(&p, &e), "1979 2");
    }

    #[test]
    fn the_chain_reorders_and_bypasses_and_undoes() {
        let mut p = Project::new("t");
        let mut h = History::default();
        let add = Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "SYNTH".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        };
        h.apply(&mut p, &add).unwrap();
        let tid = p.tracks[0].id;
        for fx in ["niruverb", "nirudelay"] {
            h.apply(
                &mut p,
                &Op::AddSlot {
                    track: tid,
                    plugin: fx.into(),
                    instrument: false,
                    index: None,
                    state: String::new(),
                },
            )
            .unwrap();
        }
        let ids: Vec<u32> = p.tracks[0].fx.iter().map(|s| s.id).collect();
        // The FX panel: the delay (row 2) dropped on row 1.
        let to = crate::ui::panels::chain_drop(true, 2, 2, 1).unwrap();
        h.apply(
            &mut p,
            &Op::MoveSlot {
                id: ids[1],
                index: to,
            },
        )
        .unwrap();
        assert_eq!(p.tracks[0].fx[0].id, ids[1]);
        h.apply(
            &mut p,
            &Op::BypassSlot {
                id: ids[0],
                on: true,
            },
        )
        .unwrap();
        assert!(
            p.tracks[0]
                .fx
                .iter()
                .find(|s| s.id == ids[0])
                .unwrap()
                .bypass
        );
        h.undo(&mut p).unwrap();
        assert!(!p.tracks[0].fx.iter().any(|s| s.bypass));
        h.undo(&mut p).unwrap();
        assert_eq!(p.tracks[0].fx[0].id, ids[0]);
        // The instrument row and a drop on itself move nothing.
        assert_eq!(crate::ui::panels::chain_drop(true, 2, 0, 2), None);
        assert_eq!(crate::ui::panels::chain_drop(true, 2, 1, 1), None);
        assert_eq!(crate::ui::panels::chain_drop(false, 2, 0, 1), Some(1));
    }

    #[test]
    fn a_preset_is_one_undo_step_and_never_merges() {
        let mut p = Project::new("t");
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "SYNTH".into(),
                plugin: Some("nirusynth".into()),
                index: None,
            },
        )
        .unwrap();
        let slot = p.tracks[0].instrument.clone().unwrap();
        let e = crate::plugins::find("nirusynth").unwrap();
        let names: Vec<String> = e.presets().into_iter().map(|p| p.name).collect();
        let a = e.preset_state(&slot.state, &names[1]).unwrap();
        let b = e.preset_state(&a, &names[2]).unwrap();
        for (n, st) in [(&names[1], a), (&names[2], b)] {
            h.apply(
                &mut p,
                &Op::SetPreset {
                    id: slot.id,
                    name: n.clone(),
                    state: st,
                },
            )
            .unwrap();
        }
        let now = |p: &Project| crate::ui::presets::state_preset(&p.slot(slot.id).unwrap().state).0;
        assert_eq!(now(&p), names[2]);
        h.undo(&mut p).unwrap();
        assert_eq!(now(&p), names[1]);
        h.undo(&mut p).unwrap();
        assert_eq!(p.slot(slot.id).unwrap().state, slot.state);
    }

    #[test]
    fn new_midi_clips_are_named_after_the_track_and_take() {
        let mut p = Project::new("t");
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "SYNTH".into(),
                plugin: Some("nirusynth".into()),
                index: None,
            },
        )
        .unwrap();
        let tid = p.tracks[0].id;
        for k in 0..2 {
            h.apply(
                &mut p,
                &Op::AddClip {
                    track: tid,
                    clip: midi_clip(k as f64 * 4.0, 4.0, vec![]),
                },
            )
            .unwrap();
        }
        let names: Vec<&str> = p.tracks[0].clips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["SYNTH T1", "SYNTH T2"]);
    }

    fn midi_clip(start: f64, len: f64, notes: Vec<Note>) -> Clip {
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len,
                takes: vec![MidiTake { notes, cc: vec![] }],
            },
        }
    }

    fn project() -> Project {
        let mut p = Project::new("t");
        let mut h = History::default();
        for op in [
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "A".into(),
                plugin: Some("nirusynth".into()),
                index: None,
            },
            Op::AddTrack {
                kind: TrackKind::Bus,
                name: "ROOM".into(),
                plugin: Some("niruverb".into()),
                index: None,
            },
        ] {
            h.apply(&mut p, &op).unwrap();
        }
        p
    }

    /// 1.6.5 tracks: a rename takes the clips the track named along;
    /// one undo brings both back.
    #[test]
    fn renaming_a_track_renames_its_take_clips_and_undoes_as_one() {
        let mut p = project();
        let mut h = History::default();
        let a = p.tracks[0].id;
        let old = p.tracks[0].name.clone();
        let mut c1 = midi_clip(0.0, 4.0, vec![]);
        c1.id = 900;
        c1.name = format!("{old} T1");
        let mut c2 = midi_clip(4.0, 4.0, vec![]);
        c2.id = 901;
        c2.name = "my riff".into();
        Arc::make_mut(&mut p.tracks[0]).clips = vec![Arc::new(c1), Arc::new(c2)];
        let before = p.clone();
        h.apply(
            &mut p,
            &Op::SetTrack {
                id: a,
                field: TrackField::Name("GIT AMBIENT L".into()),
            },
        )
        .unwrap();
        let names: Vec<&str> = p.tracks[0].clips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["GIT AMBIENT L T1", "my riff"]);
        h.undo(&mut p);
        assert_eq!(p, before);
    }

    /// 1.17 names (the owner's "SAMPLE T1" on SNARE): a clip copied or
    /// moved from the track SAMPLE onto SAMPLE 2 is "SAMPLE 2 T1", so a
    /// rename of SAMPLE 2 to SNARE makes it "SNARE T1". Typed names stay.
    #[test]
    fn a_clip_copied_or_moved_to_another_track_takes_its_name() {
        let mut p = Project::new("names");
        for name in ["SAMPLE", "SAMPLE 2", "SAMPLE 3"] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: name.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let (a, b, c) = (p.tracks[0].id, p.tracks[1].id, p.tracks[2].id);
        let k = midi_clip(0.0, 4.0, vec![]);
        apply(&mut p, &Op::AddClip { track: a, clip: k }).unwrap();
        let first = p.tracks[0].clips[0].as_ref().clone();
        assert_eq!(first.name, "SAMPLE T1");
        // A paste (or Alt+drag copy) on SAMPLE 2 keeps the take number.
        apply(
            &mut p,
            &Op::AddClip {
                track: b,
                clip: first.clone(),
            },
        )
        .unwrap();
        assert_eq!(p.tracks[1].clips[0].name, "SAMPLE 2 T1");
        // A typed name stays on a copy.
        let mut typed = first.clone();
        typed.name = "Verse groove".into();
        apply(
            &mut p,
            &Op::AddClip {
                track: c,
                clip: typed,
            },
        )
        .unwrap();
        assert_eq!(p.tracks[2].clips[0].name, "Verse groove");
        // A copy on its own track keeps its name.
        apply(
            &mut p,
            &Op::AddClip {
                track: a,
                clip: first.clone(),
            },
        )
        .unwrap();
        assert!(p.tracks[0].clips.iter().all(|x| x.name == "SAMPLE T1"));
        // Moved down a track: the move takes the new track's name.
        apply(
            &mut p,
            &Op::MoveClips {
                ids: vec![first.id],
                beats: 8.0,
                tracks: 2,
            },
        )
        .unwrap();
        let moved = p.find_clip(first.id).unwrap();
        assert_eq!(moved.0.id, c);
        assert_eq!(moved.1.name, "SAMPLE 3 T1");
        // The rename then follows.
        apply(
            &mut p,
            &Op::SetTrack {
                id: b,
                field: TrackField::Name("SNARE".into()),
            },
        )
        .unwrap();
        assert_eq!(p.tracks[1].clips[0].name, "SNARE T1");
    }

    /// One example of every Op kind, applied, undone and redone.
    #[test]
    fn every_op_undoes_and_redoes() {
        let mut p = project();
        let a = p.tracks[0].id;
        let bus = p.tracks[1].id;
        let ops = vec![
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: "Mic".into(),
                plugin: None,
                index: Some(1),
            },
            Op::SetTrack {
                id: a,
                field: TrackField::Volume(-6.0),
            },
            Op::SetTrack {
                id: a,
                field: TrackField::Name("Lead".into()),
            },
            Op::AddSlot {
                track: a,
                plugin: "nirutape".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
            Op::AddSend {
                track: a,
                to: bus,
                level_db: -10.0,
                pre: false,
            },
            Op::SetSend {
                track: a,
                index: 0,
                level_db: -3.0,
                pre: true,
            },
            Op::AddClip {
                track: a,
                clip: midi_clip(0.0, 8.0, vec![Note(0.0, 6.0, 60, 100, 0)]),
            },
            Op::SetLane {
                track: a,
                lane: Lane {
                    target: Target::Volume,
                    points: vec![(4.0, -3.0), (0.0, 0.0)],
                    on: true,
                },
            },
            Op::SetTime {
                time: Time {
                    mode: TimeMode::Bars,
                    tempo: vec![TempoPoint {
                        beat: 0.0,
                        bpm: 90.0,
                        ramp: false,
                    }],
                    meter: vec![],
                },
            },
            Op::SetParts {
                parts: vec![Part {
                    id: 0,
                    name: "INTRO".into(),
                    start: 0.0,
                    end: 16.0,
                    hold: true,
                    change: Change::Bar,
                    fade_ms: 0,
                    color: 0,
                }],
            },
            Op::SetLoop {
                range: Range {
                    on: true,
                    start: 0.0,
                    end: 8.0,
                },
            },
            Op::SetClick {
                click: Click {
                    on: true,
                    ..Click::default()
                },
            },
            Op::SetLyrics {
                lyrics: vec![LyricItem {
                    id: 0,
                    beat: 4.0,
                    kind: LyricKind::Chord,
                    text: "Am".into(),
                    words: Vec::new(),
                }],
            },
            Op::SetMaster {
                field: MasterField::Ceiling(-2.0),
            },
            Op::SetName { name: "x".into() },
        ];
        let mut h = History::default();
        let mut states = vec![p.clone()];
        for op in &ops {
            h.apply(&mut p, op)
                .unwrap_or_else(|e| panic!("{op:?}: {e}"));
            h.seal();
            states.push(p.clone());
        }
        // Clip ops on the clip just made.
        let clip = p.tracks.iter().find(|t| t.id == a).unwrap().clips[0].id;
        for op in [
            Op::SplitClips {
                ids: vec![clip],
                at: 4.0,
            },
            Op::MoveClips {
                ids: vec![clip],
                beats: 1.0,
                tracks: 0,
            },
            Op::DuplicateClips { ids: vec![clip] },
            Op::RemoveClips { ids: vec![clip] },
        ] {
            h.apply(&mut p, &op).unwrap();
            states.push(p.clone());
        }
        let slot = p.track(a).unwrap().fx[0].id;
        for op in [
            Op::SetSlotState {
                id: slot,
                state: "x".into(),
            },
            Op::BypassSlot { id: slot, on: true },
            Op::RemoveSlot { id: slot },
            Op::RemoveSend { track: a, index: 0 },
            Op::RemoveLane {
                track: a,
                target: Target::Volume,
            },
            Op::MoveTrack { id: a, index: 2 },
            Op::RemoveTrack { id: bus },
        ] {
            h.apply(&mut p, &op).unwrap();
            h.seal();
            states.push(p.clone());
        }
        let n = states.len();
        // 1.12.0 auto: undo keeps how the lanes are shown (and opens a
        // track whose lane came back): the rest is as it was.
        let plain = |p: &Project| {
            let mut p = p.clone();
            for t in p.tracks.iter_mut() {
                std::sync::Arc::make_mut(t).x.auto_open = false;
            }
            p
        };
        for i in (0..n - 1).rev() {
            assert!(h.undo(&mut p).is_some());
            assert_eq!(plain(&p), plain(&states[i]), "undo to step {i}");
        }
        assert!(h.undo(&mut p).is_none());
        for (i, s) in states.iter().enumerate().skip(1) {
            assert!(h.redo(&mut p).is_some());
            assert_eq!(plain(&p), plain(s), "redo to step {i}");
        }
    }

    // 1.12.0 auto
    #[test]
    fn undo_brings_a_removed_lane_back_in_sight_and_keeps_the_open_lanes() {
        let mut p = Project::new("t");
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "BASS".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let a = p.tracks[0].id;
        let lane = Lane {
            target: Target::Pan,
            points: vec![(0.0, -0.5), (4.0, 0.5), (8.0, -0.2)],
            on: true,
        };
        h.apply(
            &mut p,
            &Op::SetLane {
                track: a,
                lane: lane.clone(),
            },
        )
        .unwrap();
        h.seal();
        // Lanes shown: not an undo step.
        h.apply(
            &mut p,
            &Op::SetTrack {
                id: a,
                field: TrackField::AutoOpen(true),
            },
        )
        .unwrap();
        h.apply(
            &mut p,
            &Op::RemoveLane {
                track: a,
                target: Target::Pan,
            },
        )
        .unwrap();
        h.seal();
        assert!(p.track(a).unwrap().automation.is_empty());
        // Closed after the removal: undo brings the lane back, shown.
        h.apply(
            &mut p,
            &Op::SetTrack {
                id: a,
                field: TrackField::AutoOpen(false),
            },
        )
        .unwrap();
        assert!(h.undo(&mut p).is_some());
        let t = p.track(a).unwrap();
        assert_eq!(t.automation, vec![lane]);
        assert!(t.x.auto_open, "the lane that came back is in sight");
        // Undoing the lane itself keeps the lanes open as they are.
        assert!(h.undo(&mut p).is_some());
        let t = p.track(a).unwrap();
        assert!(t.automation.is_empty());
        assert!(t.x.auto_open);
    }

    #[test]
    fn a_fader_drag_is_one_step() {
        let mut p = project();
        let a = p.tracks[0].id;
        let mut h = History::default();
        for v in 0..20 {
            h.apply(
                &mut p,
                &Op::SetTrack {
                    id: a,
                    field: TrackField::Volume(-(v as f32)),
                },
            )
            .unwrap();
        }
        h.undo(&mut p);
        assert_eq!(p.track(a).unwrap().volume_db, 0.0);
        assert!(!h.can_undo());
    }

    #[test]
    fn split_keeps_notes_and_controllers() {
        let tm = TempoMap::new(&Time::default(), 48000);
        let mut c = midi_clip(
            2.0,
            8.0,
            vec![Note(0.0, 3.0, 60, 100, 0), Note(4.0, 1.0, 62, 90, 0)],
        );
        c.midi_mut().unwrap().cc.push(CcLane {
            cc: 1,
            key: None,
            points: vec![(0.0, 0.1), (3.0, 0.5), (6.0, 0.9)],
        });
        let (l, r) = split_clip(&c, 5.0, 99, &tm);
        assert_eq!(l.midi().unwrap().notes, vec![Note(0.0, 3.0, 60, 100, 0)]);
        assert_eq!(r.start, 5.0);
        assert_eq!(r.midi().unwrap().notes, vec![Note(1.0, 1.0, 62, 90, 0)]);
        assert_eq!(r.midi().unwrap().cc[0].points, vec![(0.0, 0.5), (3.0, 0.9)]);
        // An audio clip at 120 BPM: a beat is 24000 frames.
        let a = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 96000,
                takes: vec![AudioTake {
                    file: "media/a.wav".into(),
                    src: 10,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        };
        let (l, r) = split_clip(&a, 1.0, 2, &tm);
        assert!(matches!(l.data, ClipData::Audio { frames: 24000, .. }));
        assert!(matches!(r.data, ClipData::Audio { frames: 72000, .. }));
        assert_eq!(r.audio().unwrap().src, 24010);
    }

    #[test]
    fn history_names_the_steps_and_jumps() {
        let mut p = Project::new("t");
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "SYNTH".into(),
                plugin: Some("nirusynth".into()),
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks[0].id;
        h.apply(
            &mut p,
            &Op::SetTrack {
                id,
                field: TrackField::Volume(-3.0),
            },
        )
        .unwrap();
        h.seal();
        let slot = p.tracks[0].instrument.as_ref().unwrap().id;
        h.apply(
            &mut p,
            &Op::SetPreset {
                id: slot,
                name: "Init".into(),
                state: String::new(),
            },
        )
        .unwrap();
        let (undo, redo) = h.names(50);
        assert_eq!(undo[0], "Add track SYNTH");
        assert_eq!(undo[1], "Volume SYNTH");
        assert!(undo[2].starts_with("Preset Init (NIRUSYNTH"), "{}", undo[2]);
        assert!(redo.is_empty());
        h.undo(&mut p);
        h.undo(&mut p);
        let (undo, redo) = h.names(50);
        assert_eq!(undo, vec!["Add track SYNTH".to_string()]);
        assert_eq!(redo[0], "Volume SYNTH", "the next redo first");
        assert_eq!(h.names(1).1.len(), 1);
    }

    #[test]
    fn busses_never_loop() {
        let mut p = project();
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Bus,
                name: "B2".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let (b1, b2) = (p.tracks[1].id, p.tracks[2].id);
        h.apply(
            &mut p,
            &Op::AddSend {
                track: b1,
                to: b2,
                level_db: 0.0,
                pre: false,
            },
        )
        .unwrap();
        let before = p.clone();
        assert!(h
            .apply(
                &mut p,
                &Op::AddSend {
                    track: b2,
                    to: b1,
                    level_db: 0.0,
                    pre: false
                }
            )
            .is_err());
        assert_eq!(p, before);
    }
}
