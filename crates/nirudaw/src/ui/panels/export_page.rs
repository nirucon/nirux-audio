//! 1.11.0 export: the EXPORT panel (Ctrl+E): RANGE (project, selection,
//! loop, songs, parts) and TAIL, MIX or STEMS, the formats (16-bit with
//! dither, sample rate), loudness with LEVEL SONGS and the ceiling, the
//! QUICK MASTER bundles, EXPORT and CHECK, and the RELEASE CHECK of the
//! files (docs/NIRUDAW.md, Export).
//!
//! 1.19 export: one panel for every export. RANGE (keys 1 to 7):
//! PROJECT, SELECTION, LOOP, SONGS, PARTS, MARKERS, SIDES; SOURCE: MIX,
//! PICKED TRACKS, STEMS, BUS STEMS, EACH CLIP; the genre levels and the
//! deliverables (BANDCAMP, STREAMING, MP3 320, CD, VINYL, TAPE, ALL); one
//! sentence that says what EXPORT writes; the export QUEUE and the
//! RELEASE INFO (album, songs, ISRC, cover) on tabs of their own. EXPORT
//! TRACK... and EXPORT CLIP... open it set for the track or the clips, and
//! Ctrl+E opens it on what is selected (`smart_default`).
use super::*;
use crate::ipc::Medium;
use crate::release::{self, Recipe, GENRES};
use std::collections::BTreeSet;

/// RANGE: what the export covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rng {
    /// From the start to the end of the last clip (and the tail).
    #[default]
    Project,
    /// The time selection (Ctrl+drag over audio) or the selected clips.
    Selection,
    /// The loop range.
    Loop,
    /// Songs of the SONGS row, one file each.
    Songs,
    /// Parts of the parts lane, one file each.
    Parts,
    // 1.19 export
    /// The spans between markers, one file each.
    Markers,
    /// The songs on the sides of a record or tape, one file per side.
    Sides,
}

impl Rng {
    /// In key order (1 to 7).
    pub const ALL: [Rng; 7] = [
        Rng::Project,
        Rng::Selection,
        Rng::Loop,
        Rng::Songs,
        Rng::Parts,
        Rng::Markers,
        Rng::Sides,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Rng::Project => "PROJECT",
            Rng::Selection => "SELECTION",
            Rng::Loop => "LOOP",
            Rng::Songs => "SONGS",
            Rng::Parts => "PARTS",
            Rng::Markers => "MARKERS",
            Rng::Sides => "SIDES",
        }
    }
}

// 1.19 export
/// SOURCE: what is heard in the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The mix through the master.
    #[default]
    Mix,
    /// The picked tracks as one submix (through the master by default).
    Picked,
    /// Every track and bus, one file each.
    Stems,
    /// Only the busses and returns, one file each.
    BusStems,
    /// Each selected clip as its own file.
    EachClip,
}

impl Source {
    pub const ALL: [Source; 5] = [
        Source::Mix,
        Source::Picked,
        Source::Stems,
        Source::BusStems,
        Source::EachClip,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Source::Mix => "MIX",
            Source::Picked => "PICKED TRACKS",
            Source::Stems => "STEMS",
            Source::BusStems => "BUS STEMS",
            Source::EachClip => "EACH CLIP",
        }
    }

    fn stems(self) -> bool {
        matches!(self, Source::Stems | Source::BusStems)
    }
}

/// The tabs of the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Export,
    /// RELEASE INFO: album and songs.
    Info,
    /// The export QUEUE.
    Queue,
}

/// TAIL: AUTO, OFF or a fixed time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TailUi {
    Auto,
    Off,
    Secs(f32),
}

/// The fixed tails FIXED steps through (seconds).
const FIXED_TAILS: [f32; 4] = [2.0, 5.0, 10.0, 20.0];
/// The ceilings CEILING steps through (dBTP).
const CEILINGS: [f32; 3] = [-1.0, -0.3, -2.0];
/// The levels OTHER steps through (LUFS): broadcast, Apple Music, loud.
const OTHER_LEVELS: [f32; 3] = [-23.0, -16.0, -9.0];
/// PREGAP steps (seconds; None: the export's GAP).
const PREGAPS: [Option<f32>; 6] = [None, Some(0.0), Some(1.0), Some(2.0), Some(3.0), Some(5.0)];
/// RELEASE INFO: the album's fields, then two per song (title, ISRC).
const INFO_FIELDS: [&str; 7] = [
    "ARTIST", "ALBUM", "YEAR", "GENRE", "UPC/EAN", "COVER", "COMMENT",
];

/// The export panel's own choices (the rest are `Panels` fields since
/// 1.0: what, format, norm, gap, the stems left out, the artist).
#[derive(Clone, Debug)]
pub struct ExportUi {
    pub rng: Rng,
    /// SONGS / PARTS picked (indices); empty: all of them.
    pub songs: BTreeSet<usize>,
    pub parts: BTreeSet<usize>,
    pub tail: TailUi,
    /// The files' rate (None: the project's).
    pub rate: Option<u32>,
    pub shaped: bool,
    pub level: bool,
    pub ceiling: f32,
    /// The Record view's time selection when the panel opened (beats).
    pub sel: Option<(f64, f64)>,
    /// A QUICK MASTER bundle chosen from TOOLS or COMMANDS: lit in the
    /// panel, waiting for its button (nothing renders before that).
    pub armed: Option<Bundle>,
    // 1.17 mix
    /// ALL MIX VERSIONS: one file per stored mix version (A, B, C).
    pub versions: bool,
    // 1.19 export
    pub tab: Tab,
    pub source: Source,
    /// PICKED TRACKS: the tracks (the picked ones when the panel opened).
    pub picked: Vec<u32>,
    /// EACH CLIP: the clips (the selected ones when the panel opened).
    pub clips: Vec<u32>,
    /// How PICKED TRACKS and EACH CLIP sound (None: their default).
    pub sound: Option<TrackSound>,
    /// STEMS through the master chain.
    pub stems_master: bool,
    /// SIDES: the record or tape.
    pub medium: Medium,
    /// SONGS: the album as one file with a CUE sheet too.
    pub album_file: bool,
    /// Ctrl+E: choose RANGE and SOURCE from what is selected at the next
    /// draw (`smart_default`).
    pub smart: bool,
    /// RELEASE INFO: the fields being typed (`INFO_FIELDS`, then title and
    /// ISRC per song).
    pub rel: Vec<TextEdit>,
    /// The QUEUE row picked.
    pub queue_sel: usize,
}

impl Default for ExportUi {
    fn default() -> Self {
        ExportUi {
            rng: Rng::Project,
            songs: BTreeSet::new(),
            parts: BTreeSet::new(),
            tail: TailUi::Auto,
            rate: None,
            shaped: false,
            level: false,
            ceiling: -1.0,
            sel: None,
            armed: None,
            versions: false,
            tab: Tab::Export,
            source: Source::Mix,
            picked: Vec::new(),
            clips: Vec::new(),
            sound: None,
            stems_master: false,
            medium: Medium::Lp12,
            album_file: false,
            smart: false,
            rel: Vec::new(),
            queue_sel: 0,
        }
    }
}

/// A control of the export panel.
#[derive(Clone, Debug, PartialEq)]
pub enum EHit {
    Rng(Rng),
    /// A song or part picked or left out; ALL takes them all.
    Song(usize),
    Part(usize),
    All,
    /// TAIL: 0 AUTO, 1 OFF, 2 FIXED (again: the next time).
    Tail(u8),
    Rate,
    Shaped,
    Level,
    Ceiling,
    Bundle(Bundle),
    Check,
    MasterLab,
    /// 1.17 mix: THIS MIX or ALL MIX VERSIONS.
    Versions(bool),
    // 1.19 export
    Tab(Tab),
    Source(Source),
    Sound(TrackSound),
    StemsMaster,
    Medium(Medium),
    AlbumFile,
    /// A genre level (LUFS; None: AS MIXED).
    Genre(Option<f32>),
    /// OTHER: the next of `OTHER_LEVELS`.
    OtherLevel,
    AddToQueue,
    /// QUEUE: run one recipe, all, remove one, add ALL DELIVERABLES.
    Run(usize),
    RunAll,
    Remove(usize),
    AddAll,
    /// RELEASE INFO: a song's PREGAP steps on.
    Pregap(usize),
    /// ANALYSE LOUDNESS of the mix over the RANGE.
    Analyse,
}

/// What the next Export opens on (the track or clip menus, TOOLS).
#[derive(Clone, Debug, PartialEq)]
enum Preset {
    Rng(Rng),
    /// EXPORT TRACK...: the track as PICKED TRACKS, with its effects.
    Track(u32),
    /// EXPORT CLIP...: the clips, EACH CLIP.
    Clips(Vec<u32>),
    /// RELEASE INFO... (the song menu).
    Info,
}

thread_local! {
    /// What the next Export opens with (EXPORT ALBUM in the song menu:
    /// SONGS).
    static NEXT: std::cell::RefCell<Option<Preset>> = const { std::cell::RefCell::new(None) };
    /// 1.17 mix: the next Export opens with ALL MIX VERSIONS lit (EXPORT
    /// ALL VERSIONS... in a mix version's menu).
    static NEXT_VERSIONS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// 1.19 export: a menu asked for the Export panel (the app opens it).
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 1.17 mix: the next Export opens on ALL MIX VERSIONS.
pub fn open_on_versions() {
    NEXT_VERSIONS.with(|c| c.set(true));
}

/// The next Export opens on SONGS (EXPORT ALBUM... in Record's song menu).
pub fn open_on_songs() {
    open_on(Rng::Songs);
}

/// The next Export opens on RANGE `r` (TOOLS and COMMANDS: EXPORT
/// SELECTION..., EXPORT SONGS..., EXPORT PARTS...).
pub fn open_on(r: Rng) {
    NEXT.with(|c| *c.borrow_mut() = Some(Preset::Rng(r)));
}

// 1.19 export
/// EXPORT TRACK... in a track's menu: the Export panel opens for track
/// `id` (PICKED TRACKS, WITH FX, the whole project).
pub fn open_on_track(id: u32) {
    NEXT.with(|c| *c.borrow_mut() = Some(Preset::Track(id)));
    OPEN.with(|c| c.set(true));
}

/// EXPORT CLIP... in a clip's menu: the Export panel opens for `clips`
/// (EACH CLIP, WITH FX).
pub fn open_on_clips(clips: Vec<u32>) {
    NEXT.with(|c| *c.borrow_mut() = Some(Preset::Clips(clips)));
    OPEN.with(|c| c.set(true));
}

/// RELEASE INFO... in the song menu: the next Export opens on that tab
/// (the song menu opens the panel).
pub fn open_on_info() {
    NEXT.with(|c| *c.borrow_mut() = Some(Preset::Info));
}

/// A menu asked for the Export panel since the last call (once).
pub fn take_open_request() -> bool {
    OPEN.with(|c| c.replace(false))
}

/// "1:23.4" for a length in seconds.
fn short_secs(s: f64) -> String {
    let t = crate::tempo::format_secs(s);
    // m:ss.mmm to m:ss.m
    t[..t.len().saturating_sub(2)].to_string()
}

/// Ctrl+E's choice: a time selection exports it; selected clips export
/// their time (two or more clips on one track: each clip on its own);
/// a project with songs exports its songs; else the whole project with
/// its tail. `clips` are (track, clip) pairs.
pub fn smart_default(time_sel: bool, clips: &[(u32, u32)], songs: bool) -> (Rng, Source) {
    if time_sel {
        return (Rng::Selection, Source::Mix);
    }
    if clips.len() >= 2 && clips.iter().all(|(t, _)| *t == clips[0].0) {
        return (Rng::Selection, Source::EachClip);
    }
    if !clips.is_empty() {
        return (Rng::Selection, Source::Mix);
    }
    if songs {
        return (Rng::Songs, Source::Mix);
    }
    (Rng::Project, Source::Mix)
}

/// A short name for a recipe ("SONGS · MIX · BANDCAMP").
fn recipe_name(s: &ExportSpec) -> String {
    let range = if !s.each_clip.is_empty() {
        "CLIPS"
    } else if s.sides.is_some() {
        "SIDES"
    } else if s.what == ExportWhat::Album || !s.songs.is_empty() {
        "SONGS"
    } else if s.markers {
        "MARKERS"
    } else if !s.parts.is_empty() {
        "PARTS"
    } else if s.range.is_some() || s.what == ExportWhat::Region {
        "RANGE"
    } else {
        "PROJECT"
    };
    let source = if !s.each_clip.is_empty() {
        "EACH CLIP"
    } else if !s.picked.is_empty() {
        "PICKED"
    } else if s.bus_stems {
        "BUS STEMS"
    } else if s.what == ExportWhat::Stems {
        "STEMS"
    } else {
        "MIX"
    };
    let what = match s.bundle {
        Some(b) => b.name().to_string(),
        None => release::format_name(s.format).to_string(),
    };
    format!("{range} · {source} · {what}")
}

impl Panels {
    /// The Export panel opens: the RANGE asked for, and the Record view's
    /// time selection (None: the selected clips count).
    pub fn set_export_selection(&mut self, sel: Option<(f64, f64)>) {
        self.ex.sel = sel.filter(|(a, b)| b > a);
    }

    /// A QUICK MASTER bundle from TOOLS or COMMANDS: the open Export
    /// panel lights its button and says what it will do; nothing is
    /// rendered until the button is pressed, so the RANGE can be checked.
    pub fn export_bundle(&mut self, b: Bundle, out: &mut Vec<PanelOut>) {
        if b.needs_mp3() && !crate::mp3::available() {
            return out.push(PanelOut::Say(crate::mp3::MISSING_HINT.into(), true));
        }
        self.ex.armed = Some(b);
        self.ex.tab = Tab::Export;
        out.push(PanelOut::Say(
            format!(
                "QUICK MASTER {}: check RANGE, then press the lit {} button",
                b.name(),
                b.name()
            ),
            false,
        ));
    }

    pub(super) fn export_opened(&mut self) {
        self.ex.tab = Tab::Export;
        self.ex.smart = true;
        match NEXT.with(|c| c.borrow_mut().take()) {
            Some(Preset::Rng(r)) => {
                self.ex.smart = false;
                self.ex.rng = r;
                self.ex.songs.clear();
            }
            Some(Preset::Track(id)) => {
                self.ex.smart = false;
                self.ex.rng = Rng::Project;
                self.ex.source = Source::Picked;
                self.ex.picked = vec![id];
                self.ex.sound = Some(TrackSound::Fx);
                self.what = ExportWhat::Mix;
            }
            Some(Preset::Clips(c)) => {
                self.ex.smart = false;
                self.ex.rng = Rng::Selection;
                self.ex.source = Source::EachClip;
                self.ex.clips = c;
                self.ex.sound = Some(TrackSound::Fx);
                self.what = ExportWhat::Mix;
            }
            Some(Preset::Info) => {
                self.ex.tab = Tab::Info;
            }
            None => {}
        }
        if NEXT_VERSIONS.with(|c| c.take()) {
            self.ex.smart = false;
            self.ex.versions = true;
            self.what = ExportWhat::Mix;
            self.ex.source = Source::Mix;
        }
    }

    /// Ctrl+E: RANGE and SOURCE from what is selected, the picked tracks
    /// and clips kept for PICKED TRACKS and EACH CLIP, and the genre's
    /// level when the master has a genre preset and no level is chosen.
    pub(super) fn export_smart(&mut self, ctx: &Ctx) {
        if !self.ex.smart {
            return;
        }
        self.ex.smart = false;
        let p = ctx.project;
        let clips: Vec<(u32, u32)> = ctx
            .ui
            .clips
            .iter()
            .filter_map(|id| p.find_clip(*id).map(|(t, c)| (t.id, c.id)))
            .collect();
        let (r, s) = smart_default(self.ex.sel.is_some(), &clips, !p.songs.is_empty());
        self.ex.rng = r;
        self.ex.source = s;
        self.ex.clips = clips.iter().map(|(_, c)| *c).collect();
        self.ex.picked = ctx.ui.picked();
        self.ex.sound = None;
        self.what = ExportWhat::Mix;
        if r == Rng::Project {
            self.ex.tail = TailUi::Auto;
        }
        if self.norm.is_none() {
            if let Some(g) = p
                .master
                .look
                .target
                .as_ref()
                .and_then(|t| release::genre_of_target(&t.name))
            {
                self.norm = Some(g.lufs);
                self.ex.level = true;
            }
        }
    }

    /// SELECTION's beats: the time selection, else the selected clips.
    fn export_sel(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        if self.ex.sel.is_some() {
            return self.ex.sel;
        }
        let mut s = f64::MAX;
        let mut e = f64::MIN;
        for t in &ctx.project.tracks {
            for c in t.clips.iter().filter(|c| ctx.ui.clips.contains(&c.id)) {
                s = s.min(c.start);
                e = e.max(crate::model::clip_end(c, ctx.tm));
            }
        }
        (e > s).then_some((s, e))
    }

    /// The spec the panel's choices make (an error says what is missing).
    pub(super) fn export_spec(&self, ctx: &Ctx) -> Result<ExportSpec, String> {
        let p = ctx.project;
        let e = &self.ex;
        let stems = e.source.stems() || (e.source == Source::Mix && self.what == ExportWhat::Stems);
        let mut s = ExportSpec {
            what: if stems {
                ExportWhat::Stems
            } else {
                ExportWhat::Mix
            },
            format: self.format,
            normalize: self.norm,
            tail: e.tail != TailUi::Off,
            tail_secs: match e.tail {
                TailUi::Secs(x) => Some(x),
                _ => None,
            },
            rate: e.rate.filter(|r| *r != p.sample_rate),
            shaped: e.shaped && self.format.is_16(),
            level: e.level,
            ceiling: (e.ceiling != -1.0).then_some(e.ceiling),
            artist: self
                .format
                .is_mp3()
                .then(|| self.artist.text().trim().to_string()),
            ..Default::default()
        };
        // 1.19 export: the sources.
        match e.source {
            Source::Picked => {
                let ids: Vec<u32> = e
                    .picked
                    .iter()
                    .copied()
                    .filter(|id| p.track(*id).is_some())
                    .collect();
                if ids.is_empty() {
                    return Err(
                        "No picked tracks: Ctrl+click track names, or EXPORT TRACK... in a track's menu"
                            .into(),
                    );
                }
                s.picked = ids;
                s.sound = e.sound;
            }
            Source::EachClip => {
                let ids: Vec<u32> = e
                    .clips
                    .iter()
                    .copied()
                    .filter(|id| p.find_clip(*id).is_some())
                    .collect();
                if ids.is_empty() {
                    return Err("No clips selected: click clips in Record first".into());
                }
                s.each_clip = ids;
                s.sound = e.sound;
                return Ok(s);
            }
            Source::BusStems => s.bus_stems = true,
            Source::Stems | Source::Mix => {}
        }
        if stems {
            s.stems_master = e.stems_master;
            if !self.stems_off.is_empty() {
                s.only = p
                    .tracks
                    .iter()
                    .filter(|t| !t.mute && !self.stems_off.contains(&t.id))
                    .map(|t| t.id)
                    .collect();
            }
        }
        let mix = s.what == ExportWhat::Mix;
        match e.rng {
            Rng::Project => {}
            Rng::Selection => {
                let span = self
                    .export_sel(ctx)
                    .ok_or("No selection: Ctrl+drag over audio in Record, or select clips")?;
                s.range = Some(span);
                if mix {
                    s.what = ExportWhat::Region;
                }
            }
            Rng::Loop => {
                if p.looping.end - p.looping.start < 1e-6 {
                    return Err("No loop range: drag one in the ruler".into());
                }
                s.range = Some((p.looping.start, p.looping.end));
                if mix {
                    s.what = ExportWhat::Region;
                }
            }
            Rng::Songs | Rng::Sides => {
                if p.songs.is_empty() {
                    return Err("No songs yet: double-click the SONGS row in Record".into());
                }
                s.songs = e
                    .songs
                    .iter()
                    .copied()
                    .filter(|i| *i < p.songs.len())
                    .collect();
                if mix {
                    // Every song: as EXPORT ALBUM always was.
                    if s.songs.len() == p.songs.len() {
                        s.songs.clear();
                    }
                    s.what = ExportWhat::Album;
                } else if s.songs.is_empty() {
                    s.songs = (0..p.songs.len()).collect();
                }
                s.gap = self.gap;
                if e.rng == Rng::Sides {
                    s.sides = Some(e.medium);
                } else {
                    s.album_file = e.album_file && mix;
                }
            }
            Rng::Parts => {
                if p.parts.is_empty() {
                    return Err("No parts yet: double-click the parts lane in Record".into());
                }
                s.parts = e
                    .parts
                    .iter()
                    .copied()
                    .filter(|i| *i < p.parts.len())
                    .collect();
                if s.parts.is_empty() {
                    s.parts = (0..p.parts.len()).collect();
                }
            }
            Rng::Markers => {
                if p.markers.is_empty() {
                    return Err("No markers: Shift+M adds one at the play position".into());
                }
                s.markers = true;
            }
        }
        // 1.17 mix: every stored mix version, one file each (the mix
        // only; stems and regions are of the mix as it is).
        if e.versions && !stems && e.source == Source::Mix {
            let all = crate::mixversions::pick(p, "all")?;
            if s.what == ExportWhat::Album {
                return Err(
                    "ALL MIX VERSIONS renders the whole mix: choose PROJECT or a range".into(),
                );
            }
            s.versions = all;
        }
        Ok(s)
    }

    /// The spec with a deliverable (None: the format chosen).
    fn export_spec_with(&self, bundle: Option<Bundle>, ctx: &Ctx) -> Result<ExportSpec, String> {
        let mut spec = self.export_spec(ctx)?;
        if let Some(b) = bundle {
            if spec.what == ExportWhat::Stems || !spec.each_clip.is_empty() {
                return Err("Deliverables are for the mix, songs and parts: choose MIX".into());
            }
            spec.bundle = Some(b);
            // A bundle names its own formats (and an MP3 its artist).
            spec.artist = Some(self.artist.text().trim().to_string()).filter(|a| !a.is_empty());
            if b == Bundle::Cd && spec.what == ExportWhat::Album {
                spec.gap = if self.gap > 0.0 { self.gap } else { 2.0 };
            }
        }
        Ok(spec)
    }

    /// EXPORT (or a bundle): the spec to the engine.
    pub(super) fn export_go(&mut self, bundle: Option<Bundle>, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        self.export_smart(ctx);
        match self.export_spec_with(bundle, ctx) {
            Ok(spec) => out.push(PanelOut::Send(ToEngine::Export { spec })),
            Err(e) => out.push(PanelOut::Say(e, true)),
        }
    }

    /// The release info with the queue changed by `f`, as an Op.
    fn queue_op(ctx: &Ctx, f: impl FnOnce(&mut Vec<Recipe>)) -> PanelOut {
        let mut r = release::of(ctx.project);
        f(&mut r.queue);
        PanelOut::Op(Op::SetRelease { release: Some(r) })
    }

    /// 1.19 export: the keys of the panel: 1 to 7 choose the RANGE (on
    /// the EXPORT tab); in RELEASE INFO Enter and Tab go to the next
    /// field (Shift+Tab back).
    pub(super) fn export_key(
        &mut self,
        k: &KeyEvent,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        self.export_smart(ctx);
        if let Some(Field::Rel(i)) = self.focus {
            let n = self.rel_fields(ctx.project);
            match k.key {
                Some(Key::Enter) | Some(Key::Tab) => {
                    let back = k.shift && k.key == Some(Key::Tab);
                    let next = if back {
                        (i as usize + n - 1) % n
                    } else {
                        i as usize + 1
                    };
                    self.focus = (next < n).then_some(Field::Rel(next as u16));
                    return true;
                }
                _ => return false,
            }
        }
        if self.focus.is_some() || k.ctrl || k.alt || self.ex.tab != Tab::Export {
            return false;
        }
        if let Some(d) = k.ch().and_then(|c| c.to_digit(10)) {
            if (1..=7).contains(&d) {
                self.export_hit(EHit::Rng(Rng::ALL[d as usize - 1]), st, ctx, out);
                return true;
            }
        }
        false
    }

    pub(super) fn export_hit(
        &mut self,
        h: EHit,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        self.export_smart(ctx);
        let p = ctx.project;
        match h {
            EHit::Rng(r) => self.ex.rng = r,
            EHit::Song(i) => {
                // From "all" the first click picks that one alone; then
                // a click adds or leaves out.
                if !self.ex.songs.remove(&i) {
                    self.ex.songs.insert(i);
                }
                if self.ex.songs.len() >= p.songs.len() {
                    self.ex.songs.clear();
                }
            }
            EHit::Part(i) => {
                if !self.ex.parts.remove(&i) {
                    self.ex.parts.insert(i);
                }
                if self.ex.parts.len() >= p.parts.len() {
                    self.ex.parts.clear();
                }
            }
            EHit::All => {
                self.ex.songs.clear();
                self.ex.parts.clear();
            }
            EHit::Versions(on) => self.ex.versions = on,
            EHit::Tail(k) => {
                self.ex.tail = match (k, self.ex.tail) {
                    (0, _) => TailUi::Auto,
                    (1, _) => TailUi::Off,
                    (_, TailUi::Secs(x)) => {
                        let i = FIXED_TAILS.iter().position(|v| *v == x).unwrap_or(0);
                        TailUi::Secs(FIXED_TAILS[(i + 1) % FIXED_TAILS.len()])
                    }
                    _ => TailUi::Secs(FIXED_TAILS[1]),
                }
            }
            EHit::Rate => {
                self.ex.rate = match self.ex.rate {
                    None => Some(44100),
                    Some(44100) => Some(48000),
                    _ => None,
                }
            }
            EHit::Shaped => self.ex.shaped = !self.ex.shaped,
            EHit::Level => self.ex.level = !self.ex.level,
            EHit::Ceiling => {
                let i = CEILINGS
                    .iter()
                    .position(|v| *v == self.ex.ceiling)
                    .unwrap_or(0);
                self.ex.ceiling = CEILINGS[(i + 1) % CEILINGS.len()];
            }
            EHit::Bundle(b) => {
                if b.needs_mp3() && !crate::mp3::available() {
                    return out.push(PanelOut::Say(crate::mp3::MISSING_HINT.into(), true));
                }
                self.ex.armed = None;
                self.export_go(Some(b), ctx, out);
            }
            EHit::Check => match self.export_spec_with(self.ex.armed, ctx) {
                Ok(s) if s.what == ExportWhat::Stems => out.push(PanelOut::Say(
                    "RELEASE CHECK is for the mix, songs and parts: choose MIX".into(),
                    true,
                )),
                Ok(spec) => out.push(PanelOut::Send(ToEngine::ExportCheck { spec })),
                Err(e) => out.push(PanelOut::Say(e, true)),
            },
            EHit::MasterLab => {
                let files = masterlab_files(st);
                if files.is_empty() {
                    return out.push(PanelOut::Say("Export first".into(), true));
                }
                let n = files.len();
                match std::process::Command::new(MASTERLAB)
                    .args(&files)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    Ok(_) => out.push(PanelOut::Say(
                        format!(
                            "NIRUMASTERLAB opens with {n} file{}",
                            if n == 1 { "" } else { "s" }
                        ),
                        false,
                    )),
                    Err(e) => out.push(PanelOut::Say(format!("NIRUMASTERLAB: {e}"), true)),
                }
            }
            // 1.19 export
            EHit::Tab(t) => {
                self.ex.tab = t;
                if matches!(self.focus, Some(Field::Rel(_))) {
                    self.focus = None;
                }
            }
            EHit::Source(s) => {
                self.ex.source = s;
                self.what = if s.stems() {
                    ExportWhat::Stems
                } else {
                    ExportWhat::Mix
                };
                if s == Source::Picked && self.ex.picked.is_empty() {
                    self.ex.picked = ctx.ui.picked();
                }
                if s == Source::EachClip && self.ex.clips.is_empty() {
                    self.ex.clips = ctx.ui.clips.clone();
                }
                self.ex.sound = None;
            }
            EHit::Sound(s) => self.ex.sound = Some(s),
            EHit::StemsMaster => self.ex.stems_master = !self.ex.stems_master,
            EHit::Medium(m) => {
                self.ex.medium = m;
                self.ex.rng = Rng::Sides;
            }
            EHit::AlbumFile => self.ex.album_file = !self.ex.album_file,
            EHit::Genre(g) => {
                self.norm = g;
                self.ex.level = g.is_some();
            }
            EHit::OtherLevel => {
                let i = OTHER_LEVELS
                    .iter()
                    .position(|v| Some(*v) == self.norm)
                    .map_or(0, |i| (i + 1) % OTHER_LEVELS.len());
                self.norm = Some(OTHER_LEVELS[i]);
            }
            EHit::AddToQueue => match self.export_spec_with(self.ex.armed, ctx) {
                Ok(spec) => {
                    let base = recipe_name(&spec);
                    let q = release::of(p).queue;
                    let mut name = base.clone();
                    let mut k = 2;
                    while q.iter().any(|r| r.name == name) {
                        name = format!("{base} ({k})");
                        k += 1;
                    }
                    out.push(Self::queue_op(ctx, |q| {
                        q.push(Recipe {
                            name: name.clone(),
                            spec,
                        })
                    }));
                    out.push(PanelOut::Say(
                        format!("Queued {name} ({} in the queue)", q.len() + 1),
                        false,
                    ));
                }
                Err(e) => out.push(PanelOut::Say(e, true)),
            },
            EHit::Run(i) => out.push(PanelOut::Send(ToEngine::ExportQueue { only: Some(i) })),
            EHit::RunAll => {
                if release::of(p).queue.is_empty() {
                    return out.push(PanelOut::Say(
                        "The queue is empty: ADD TO QUEUE on the EXPORT tab".into(),
                        true,
                    ));
                }
                out.push(PanelOut::Send(ToEngine::ExportQueue { only: None }));
            }
            EHit::Remove(i) => {
                out.push(Self::queue_op(ctx, |q| {
                    if i < q.len() {
                        q.remove(i);
                    }
                }));
                self.ex.queue_sel = self.ex.queue_sel.min(i.saturating_sub(1));
            }
            EHit::AddAll => {
                // The built-in recipe: every deliverable of the songs (or
                // the project), at the genre level chosen.
                let spec = ExportSpec {
                    what: if p.songs.is_empty() {
                        ExportWhat::Mix
                    } else {
                        ExportWhat::Album
                    },
                    bundle: Some(Bundle::All),
                    normalize: self.norm,
                    level: self.norm.is_some(),
                    gap: self.gap,
                    ..Default::default()
                };
                out.push(Self::queue_op(ctx, |q| {
                    q.push(Recipe {
                        name: "ALL DELIVERABLES".into(),
                        spec,
                    })
                }));
            }
            EHit::Analyse => {
                let span = match self.ex.rng {
                    Rng::Project => Some((0.0, p.end_beat(ctx.tm))),
                    Rng::Selection => self.export_sel(ctx),
                    Rng::Loop => Some((p.looping.start, p.looping.end)),
                    _ => None,
                };
                match span.filter(|(a, z)| z - a > 1e-6) {
                    Some((a, z)) => out.push(PanelOut::Send(ToEngine::AnalyseLoudness {
                        what: release::LoudWhat::Range(a, z),
                    })),
                    None => out.push(PanelOut::Say(
                        "ANALYSE LOUDNESS: choose PROJECT, SELECTION or LOOP (CHECK measures songs and parts)"
                            .into(),
                        true,
                    )),
                }
            }
            EHit::Pregap(k) => {
                let Some(song) = p.songs.get(k) else { return };
                let mut r = release::of(p);
                let now = r.song(song.id).pregap;
                let i = PREGAPS.iter().position(|v| *v == now).unwrap_or(0);
                r.song_mut(song.id).pregap = PREGAPS[(i + 1) % PREGAPS.len()];
                r.prune(p);
                out.push(PanelOut::Op(Op::SetRelease { release: Some(r) }));
            }
        }
    }

    // ------------------------------------------------ release info

    /// The number of RELEASE INFO fields for `p` (and the edits made).
    fn rel_fields(&mut self, p: &crate::model::Project) -> usize {
        let n = INFO_FIELDS.len() + 2 * p.songs.len();
        while self.ex.rel.len() < n {
            self.ex.rel.push(TextEdit::new("").with_max_len(200));
        }
        n
    }

    /// The text field `i` of RELEASE INFO.
    pub(super) fn rel_edit(&mut self, i: u16) -> &mut TextEdit {
        let i = i as usize;
        while self.ex.rel.len() <= i {
            self.ex.rel.push(TextEdit::new("").with_max_len(200));
        }
        &mut self.ex.rel[i]
    }

    /// The fields show the project's release info (unless one is being
    /// typed in).
    fn rel_seed(&mut self, p: &crate::model::Project) {
        if matches!(self.focus, Some(Field::Rel(_))) {
            return;
        }
        let n = self.rel_fields(p);
        let r = release::of(p);
        let mut v: Vec<String> = vec![
            r.artist.clone(),
            r.album.clone(),
            r.year.clone(),
            r.genre.clone(),
            r.upc.clone(),
            r.cover.clone(),
            r.comment.clone(),
        ];
        for s in &p.songs {
            let m = r.song(s.id);
            v.push(m.title.clone());
            v.push(m.isrc.clone());
        }
        for (k, t) in v.into_iter().enumerate().take(n) {
            if self.ex.rel[k].text() != t {
                self.ex.rel[k].set_text(&t);
            }
        }
    }

    /// A RELEASE INFO field was typed in: the release info as an Op.
    pub(super) fn rel_typed(&mut self, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let p = ctx.project;
        self.rel_fields(p);
        let t = |k: usize, s: &Self| s.ex.rel[k].text().trim().to_string();
        let mut r = release::of(p);
        r.artist = t(0, self);
        r.album = t(1, self);
        r.year = t(2, self);
        r.genre = t(3, self);
        r.upc = t(4, self);
        r.cover = t(5, self);
        r.comment = t(6, self);
        for (k, s) in p.songs.iter().enumerate() {
            let title = t(INFO_FIELDS.len() + 2 * k, self);
            let isrc = t(INFO_FIELDS.len() + 2 * k + 1, self);
            let m = r.song_mut(s.id);
            m.title = title;
            m.isrc = isrc;
        }
        r.prune(p);
        if r != release::of(p) {
            out.push(PanelOut::Op(Op::SetRelease { release: Some(r) }));
        }
    }

    // ------------------------------------------------ drawing

    pub(super) fn draw_export(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        self.export_smart(ctx);
        let pal = ctx.pal;
        let p = ctx.project;
        // The tabs.
        let q = release::of(p).queue.len();
        let tabs = [
            ("EXPORT".to_string(), Tab::Export),
            ("RELEASE INFO".to_string(), Tab::Info),
            (
                if q == 0 {
                    "QUEUE".to_string()
                } else {
                    format!("QUEUE ({q})")
                },
                Tab::Queue,
            ),
        ];
        let tw = ((b.w - 12.0) / 3.0).min(140.0);
        for (k, (l, t)) in tabs.into_iter().enumerate() {
            self.btn(
                c,
                R::new(b.x + k as f32 * (tw + 6.0), b.y, tw, 20.0),
                pal,
                &l,
                self.ex.tab == t,
                Hit::Ex(EHit::Tab(t)),
            );
        }
        let body = R::new(b.x, b.y + 26.0, b.w, (b.h - 26.0).max(0.0));
        match self.ex.tab {
            Tab::Export => self.draw_export_main(c, body, st, ctx),
            Tab::Info => self.draw_release_info(c, body, ctx),
            Tab::Queue => self.draw_queue(c, body, st, ctx),
        }
    }

    fn draw_export_main(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let p = ctx.project;
        let mut y = b.y;
        const H: f32 = 24.0;
        const STEP: f32 = 28.0;
        let row = |s: &mut Self, c: &mut Canvas, y: f32, items: Vec<(String, bool, Hit)>| {
            let n = items.len().max(1) as f32;
            let bw = ((b.w - 6.0 * (n - 1.0)) / n).min(130.0);
            for (k, (l, lit, h)) in items.into_iter().enumerate() {
                s.btn(
                    c,
                    R::new(b.x + k as f32 * (bw + 6.0), y, bw, H),
                    pal,
                    &l,
                    lit,
                    h,
                );
            }
        };
        let note = |c: &mut Canvas, y: f32, col: Rgb, t: &str| {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                col,
                1.0,
                t,
            );
        };
        // RANGE (keys 1 to 7).
        Self::section(c, b.x, y, pal, "Range (keys 1 to 7)");
        y += 14.0;
        let sel = self.export_sel(ctx);
        row(
            self,
            c,
            y,
            Rng::ALL
                .iter()
                .map(|r| {
                    (
                        r.name().to_string(),
                        self.ex.rng == *r,
                        Hit::Ex(EHit::Rng(*r)),
                    )
                })
                .collect(),
        );
        y += STEP;
        if self.ex.rng == Rng::Sides {
            row(
                self,
                c,
                y,
                Medium::ALL
                    .iter()
                    .map(|m| {
                        (
                            m.name().to_string(),
                            self.ex.medium == *m,
                            Hit::Ex(EHit::Medium(*m)),
                        )
                    })
                    .collect(),
            );
            y += STEP;
        }
        // The songs or parts to pick (all lit: every one).
        let picks: Vec<(String, bool, Hit)> = match self.ex.rng {
            Rng::Songs | Rng::Sides => p
                .songs
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    (
                        format!("{} {}", i + 1, s.name),
                        self.ex.songs.is_empty() || self.ex.songs.contains(&i),
                        Hit::Ex(EHit::Song(i)),
                    )
                })
                .collect(),
            Rng::Parts => p
                .parts
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    (
                        format!("{} {}", i + 1, s.name),
                        self.ex.parts.is_empty() || self.ex.parts.contains(&i),
                        Hit::Ex(EHit::Part(i)),
                    )
                })
                .collect(),
            _ => Vec::new(),
        };
        let all_on = match self.ex.rng {
            Rng::Songs | Rng::Sides => self.ex.songs.is_empty(),
            _ => self.ex.parts.is_empty(),
        };
        if !picks.is_empty() {
            let per = 6usize;
            let rows = if b.h > 800.0 { 3 } else { 1 };
            let room = per * rows - 1;
            let bw = (b.w - 6.0 * (per as f32 - 1.0)) / per as f32;
            let shown = picks.len().min(room);
            let total = picks.len();
            for (k, (l, lit, h)) in picks.into_iter().take(shown).enumerate() {
                let r = R::new(
                    b.x + (k % per) as f32 * (bw + 6.0),
                    y + (k / per) as f32 * 24.0,
                    bw,
                    20.0,
                );
                self.btn(c, r, pal, &l, lit, h);
            }
            let k = shown;
            let r = R::new(
                b.x + (k % per) as f32 * (bw + 6.0),
                y + (k / per) as f32 * 24.0,
                bw,
                20.0,
            );
            let all = if total > shown {
                format!("ALL {total}")
            } else {
                "ALL".to_string()
            };
            self.btn(c, r, pal, &all, all_on, Hit::Ex(EHit::All));
            y += (k / per + 1) as f32 * 24.0 + 2.0;
        }
        // What the range is, in time.
        let tm = ctx.tm;
        let secs = |a: f64, z: f64| tm.beat_to_secs(z) - tm.beat_to_secs(a);
        let what = match self.ex.rng {
            Rng::Project => {
                let end = p.end_beat(tm);
                format!(
                    "the whole project: {}, to the end of the last clip",
                    short_secs(secs(0.0, end))
                )
            }
            Rng::Selection => match sel {
                Some((a, z)) => format!(
                    "{} to {} ({})",
                    short_secs(tm.beat_to_secs(a)),
                    short_secs(tm.beat_to_secs(z)),
                    short_secs(secs(a, z))
                ),
                None => "no selection: Ctrl+drag over audio in Record, or select clips".into(),
            },
            Rng::Loop => {
                let (a, z) = (p.looping.start, p.looping.end);
                if z - a < 1e-6 {
                    "no loop range yet".to_string()
                } else {
                    format!(
                        "the loop, {} to {} ({})",
                        short_secs(tm.beat_to_secs(a)),
                        short_secs(tm.beat_to_secs(z)),
                        short_secs(secs(a, z))
                    )
                }
            }
            Rng::Songs => match p.songs.len() {
                0 => "no songs yet (double-click the SONGS row in Record)".to_string(),
                n => {
                    let k = if self.ex.songs.is_empty() {
                        n
                    } else {
                        self.ex.songs.len()
                    };
                    format!("{k} of {n} songs, one numbered file each, each with its own tail")
                }
            },
            Rng::Parts => match p.parts.len() {
                0 => "no parts yet (double-click the parts lane in Record)".to_string(),
                n => {
                    let k = if self.ex.parts.is_empty() {
                        n
                    } else {
                        self.ex.parts.len()
                    };
                    format!("{k} of {n} parts, one file each (\"01 Verse.wav\")")
                }
            },
            Rng::Markers => match release::marker_spans(p, tm).len() {
                0 => "no markers yet (Shift+M adds one at the play position)".to_string(),
                n => format!(
                    "{n} spans from a marker to the next, one file each, named after the marker"
                ),
            },
            Rng::Sides => {
                if p.songs.is_empty() {
                    "no songs to put on sides (double-click the SONGS row in Record)".to_string()
                } else {
                    let chosen: Vec<usize> = (0..p.songs.len())
                        .filter(|i| self.ex.songs.is_empty() || self.ex.songs.contains(i))
                        .collect();
                    let lens: Vec<f64> = chosen
                        .iter()
                        .map(|i| secs(p.songs[*i].start, p.songs[*i].end))
                        .collect();
                    let sides = release::plan_sides(&lens, self.ex.medium);
                    let parts: Vec<String> = sides
                        .iter()
                        .map(|s| format!("{} {}", s.name, release::mmss(s.seconds)))
                        .collect();
                    let warn = release::side_warnings(&sides, self.ex.medium);
                    match warn.first() {
                        Some(w) => format!("sides {}; {w}", parts.join(", ")),
                        None => format!(
                            "sides {} on {} (one file per side)",
                            parts.join(", "),
                            self.ex.medium.name()
                        ),
                    }
                }
            }
        };
        note(c, y, pal.label, &what);
        y += 16.0;
        // TAIL (and the GAP between songs, the ALBUM FILE).
        c.text(
            Face::Sans,
            9.0,
            b.x,
            y + 7.0,
            Align::Left,
            pal.label,
            1.0,
            "TAIL",
        );
        let tx = b.x + 34.0;
        let songs = matches!(self.ex.rng, Rng::Songs | Rng::Sides);
        let album = self.ex.rng == Rng::Songs;
        let extra = if album {
            196.0
        } else if songs {
            96.0
        } else {
            0.0
        };
        let tw = ((b.w - 34.0 - extra) - 12.0) / 3.0;
        let fixed = match self.ex.tail {
            TailUi::Secs(x) => format!("FIXED {x:.0} S"),
            _ => "FIXED".to_string(),
        };
        for (k, (l, lit)) in [
            ("AUTO".to_string(), self.ex.tail == TailUi::Auto),
            ("OFF".to_string(), self.ex.tail == TailUi::Off),
            (fixed, matches!(self.ex.tail, TailUi::Secs(_))),
        ]
        .into_iter()
        .enumerate()
        {
            self.btn(
                c,
                R::new(tx + k as f32 * (tw + 6.0), y, tw, H),
                pal,
                &l,
                lit,
                Hit::Ex(EHit::Tail(k as u8)),
            );
        }
        if songs {
            let gap = if self.gap > 0.0 {
                format!("GAP {:.0} S", self.gap)
            } else {
                "GAP: NONE".to_string()
            };
            self.btn(
                c,
                R::new(b.right() - 90.0, y, 90.0, H),
                pal,
                &gap,
                self.gap > 0.0,
                Hit::Gap,
            );
        }
        if album {
            self.btn(
                c,
                R::new(b.right() - 190.0, y, 94.0, H),
                pal,
                "ONE FILE + CUE",
                self.ex.album_file,
                Hit::Ex(EHit::AlbumFile),
            );
        }
        y += STEP + 2.0;
        // SOURCE.
        Self::section(c, b.x, y, pal, "Source");
        y += 14.0;
        row(
            self,
            c,
            y,
            Source::ALL
                .iter()
                .map(|s| {
                    (
                        s.name().to_string(),
                        self.ex.source == *s,
                        Hit::Ex(EHit::Source(*s)),
                    )
                })
                .collect(),
        );
        y += STEP;
        let names = |ids: &[u32]| -> String {
            let v: Vec<String> = ids
                .iter()
                .filter_map(|id| p.track(*id).map(|t| w::track_name(t)))
                .collect();
            if v.is_empty() {
                "none".into()
            } else {
                v.join(", ")
            }
        };
        let snote = match self.ex.source {
            Source::Mix => "the mix through the master".to_string(),
            Source::Picked => format!("{}: one submix", names(&self.ex.picked)),
            Source::Stems => "every track and bus, one file each".to_string(),
            Source::BusStems => "only the busses and returns, one file each".to_string(),
            Source::EachClip => match self.ex.clips.len() {
                0 => "no clips selected".to_string(),
                n => format!("{n} clip{}, a file each", if n == 1 { "" } else { "s" }),
            },
        };
        // PICKED and EACH CLIP: how they sound; STEMS: through the master.
        let sounds = matches!(self.ex.source, Source::Picked | Source::EachClip);
        let used = if sounds {
            let def = if self.ex.source == Source::Picked {
                TrackSound::Master
            } else {
                TrackSound::Fx
            };
            let now = self.ex.sound.unwrap_or(def);
            let sw = ((b.w * 0.6 - 12.0) / 3.0).min(110.0);
            for (k, (l, s)) in [
                ("WITH FX", TrackSound::Fx),
                ("DRY", TrackSound::Dry),
                ("THROUGH MASTER", TrackSound::Master),
            ]
            .into_iter()
            .enumerate()
            {
                self.btn(
                    c,
                    R::new(b.x + k as f32 * (sw + 6.0), y, sw, H),
                    pal,
                    l,
                    now == s,
                    Hit::Ex(EHit::Sound(s)),
                );
            }
            3.0 * (sw + 6.0)
        } else if self.ex.source.stems() {
            let sw = 130.0f32.min(b.w * 0.3);
            self.btn(
                c,
                R::new(b.x, y, sw, H),
                pal,
                "THROUGH MASTER",
                self.ex.stems_master,
                Hit::Ex(EHit::StemsMaster),
            );
            sw + 6.0
        } else {
            0.0
        };
        w::text_in(
            c,
            R::new(b.x + used + 6.0, y + 7.0, (b.w - used - 6.0).max(0.0), 12.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            &snote,
        );
        y += STEP;
        // 1.17 mix: the stored mix versions, one file each.
        let vers = crate::mixversions::of(p);
        if self.ex.source == Source::Mix && !vers.versions.is_empty() {
            let names: Vec<String> = vers
                .sorted()
                .iter()
                .map(|v| crate::mixversions::letter(v.slot).to_string())
                .collect();
            row(
                self,
                c,
                y,
                vec![
                    (
                        "THIS MIX".into(),
                        !self.ex.versions,
                        Hit::Ex(EHit::Versions(false)),
                    ),
                    (
                        format!("ALL MIX VERSIONS ({})", names.join(", ")),
                        self.ex.versions,
                        Hit::Ex(EHit::Versions(true)),
                    ),
                ],
            );
            y += STEP;
        }
        if self.ex.source == Source::Stems {
            // Which tracks: every one lit at first; a click leaves one out.
            let tracks: Vec<(u32, String)> = p
                .tracks
                .iter()
                .filter(|t| !t.mute)
                .map(|t| (t.id, w::track_name(t)))
                .collect();
            let per = 6usize;
            let bw = (b.w - 6.0 * (per as f32 - 1.0)) / per as f32;
            let rows = if b.h > 800.0 { 3 } else { 1 };
            let shown = tracks.len().min(per * rows - 1);
            for (k, (id, name)) in tracks.iter().take(shown).enumerate() {
                let r = R::new(
                    b.x + (k % per) as f32 * (bw + 6.0),
                    y + (k / per) as f32 * 24.0,
                    bw,
                    20.0,
                );
                let on = !self.stems_off.contains(id);
                self.btn(c, r, pal, name, on, Hit::Stem(*id));
            }
            let k = shown;
            let r = R::new(
                b.x + (k % per) as f32 * (bw + 6.0),
                y + (k / per) as f32 * 24.0,
                bw,
                20.0,
            );
            let all = if self.stems_off.is_empty() {
                format!("ALL {}", tracks.len())
            } else {
                format!(
                    "{} OF {}: ALL",
                    tracks.len() - self.stems_off.len(),
                    tracks.len()
                )
            };
            self.btn(c, r, pal, &all, self.stems_off.is_empty(), Hit::StemsAll);
            y += (k / per + 1) as f32 * 24.0 + 4.0;
        }
        // FORMAT, RATE, DITHER.
        Self::section(c, b.x, y, pal, "Format");
        y += 14.0;
        let mp3 = crate::mp3::available();
        let fmts = [
            ("WAV 16", ExportFormat::Wav16),
            ("WAV 24", ExportFormat::Wav24),
            ("WAV 32F", ExportFormat::Wav32f),
            ("FLAC 16", ExportFormat::Flac16),
            ("FLAC 24", ExportFormat::Flac24),
            ("MP3 320", ExportFormat::Mp3Cbr320),
            ("MP3 V0", ExportFormat::Mp3V0),
        ];
        let fw = (b.w - 6.0 * (fmts.len() as f32 - 1.0)) / fmts.len() as f32;
        for (k, (label, f)) in fmts.into_iter().enumerate() {
            let r = R::new(b.x + k as f32 * (fw + 6.0), y, fw, H);
            if f.is_mp3() && !mp3 {
                w::button(c, r, pal, label, false, false);
                c.rrect(r, 3.0, pal.panel, 0.6);
                self.hit(r, Hit::NoMp3);
            } else {
                self.btn(c, r, pal, label, self.format == f, Hit::Format(f));
            }
        }
        y += STEP;
        let bw = ((b.w - 18.0) / 4.0).min(130.0);
        let rate = match self.ex.rate.filter(|r| *r != p.sample_rate) {
            None => format!("RATE {:.1} K", p.sample_rate as f32 / 1000.0).replace(".0 K", " K"),
            Some(r) => format!("TO {:.1} K", r as f32 / 1000.0).replace(".0 K", " K"),
        };
        self.btn(
            c,
            R::new(b.x, y, bw, H),
            pal,
            &rate,
            self.ex.rate.is_some_and(|r| r != p.sample_rate),
            Hit::Ex(EHit::Rate),
        );
        let d16 = self.format.is_16();
        let dr = R::new(b.x + bw + 6.0, y, bw, H);
        self.btn(
            c,
            dr,
            pal,
            if self.ex.shaped {
                "DITHER SHAPED"
            } else {
                "DITHER TPDF"
            },
            d16 && self.ex.shaped,
            Hit::Ex(EHit::Shaped),
        );
        if !d16 {
            c.rrect(dr, 3.0, pal.panel, 0.55);
        }
        // LEVEL SONGS and the CEILING on the same row.
        self.btn(
            c,
            R::new(b.x + 2.0 * (bw + 6.0), y, bw, H),
            pal,
            if self.ex.level {
                "LEVEL SONGS: ON"
            } else {
                "LEVEL SONGS: OFF"
            },
            self.ex.level,
            Hit::Ex(EHit::Level),
        );
        self.btn(
            c,
            R::new(b.x + 3.0 * (bw + 6.0), y, bw, H),
            pal,
            &format!("CEILING {:.1} DBTP", self.ex.ceiling),
            self.ex.ceiling != -1.0,
            Hit::Ex(EHit::Ceiling),
        );
        y += STEP;
        if !mp3 {
            note(c, y, pal.label, crate::mp3::MISSING_HINT);
            y += 16.0;
        } else if self.format.is_mp3() {
            if !self.artist_seeded {
                self.artist_seeded = true;
                if self.artist.is_empty() {
                    self.artist.set_text(&st.artist);
                }
            }
            c.text(
                Face::Sans,
                9.0,
                b.x,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "ARTIST",
            );
            self.field(
                c,
                R::new(b.x + 56.0, y, b.w - 56.0, 22.0),
                pal,
                Field::Artist,
            );
            y += 26.0;
        }
        // LOUDNESS: the genre levels (the digital release, -1 dBTP).
        y += 2.0;
        Self::section(c, b.x, y, pal, "Level (LUFS, digital release at -1 dBTP)");
        y += 14.0;
        let mut lv: Vec<(String, bool, Hit)> = vec![(
            "AS MIXED".into(),
            self.norm.is_none(),
            Hit::Ex(EHit::Genre(None)),
        )];
        for g in GENRES {
            lv.push((
                format!("{} {}", g.short, g.lufs),
                self.norm == Some(g.lufs),
                Hit::Ex(EHit::Genre(Some(g.lufs))),
            ));
        }
        let other = self.norm.filter(|n| release::genre_of_lufs(*n).is_none());
        lv.push((
            match other {
                Some(v) => format!("OTHER {v:.0}"),
                None => "OTHER".into(),
            },
            other.is_some(),
            Hit::Ex(EHit::OtherLevel),
        ));
        row(self, c, y, lv);
        y += STEP;
        // DELIVERABLES: one click, a folder.
        Self::section(c, b.x, y, pal, "Deliverables: one click, a folder");
        y += 14.0;
        let bn = Bundle::ALL.len() as f32;
        let bbw = (b.w - 6.0 * (bn - 1.0)) / bn;
        for (k, bd) in Bundle::ALL.into_iter().enumerate() {
            let r = R::new(b.x + k as f32 * (bbw + 6.0), y, bbw, H);
            if bd.needs_mp3() && !mp3 {
                w::button(c, r, pal, bd.name(), false, false);
                c.rrect(r, 3.0, pal.panel, 0.6);
                self.hit(r, Hit::NoMp3);
            } else {
                let lit = self.ex.armed == Some(bd);
                self.btn(c, r, pal, bd.name(), lit, Hit::Ex(EHit::Bundle(bd)));
            }
        }
        y += STEP;
        let lvl = self.norm;
        let dnote = match self.ex.armed {
            Some(b) => deliverable_note(b, lvl),
            None => format!(
                "each at the level above: VINYL {} quieter, TAPE {} quieter, CD to -0.3 dBTP; ALL makes every one",
                release::VINYL_UNDER_LU,
                release::TAPE_UNDER_LU
            ),
        };
        note(c, y, pal.label, &dnote);
        y += 16.0;
        // 1.9.0 hw: a hardware insert that plays makes it real time.
        let gear: Vec<String> = st
            .hw
            .inserts
            .iter()
            .filter(|i| i.on && p.slot(i.slot).is_some_and(|s| !s.bypass))
            .filter_map(|i| p.slot(i.slot).map(crate::plugins::slot_name))
            .collect();
        if !gear.is_empty() {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 14.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.accent,
                1.0,
                &format!(
                    "REAL TIME: {} on, so it plays through the hardware as long as the song \
                     (Escape cancels). Bypass it for a fast export.",
                    gear.join(", ")
                ),
            );
            y += 16.0;
        }
        // The summary sentence, then EXPORT, ADD TO QUEUE and CHECK.
        let summary = match self.export_spec_with(self.ex.armed, ctx) {
            Ok(s) => release::summary(p, &s),
            Err(e) => e,
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 13.0),
            Face::Sans,
            9.5,
            Align::Left,
            pal.text,
            1.0,
            &summary,
        );
        y += 16.0;
        let busy = st.progress.as_ref().is_some_and(|p| p.1 < 1.0);
        let cw = 110.0f32.min(b.w * 0.22);
        let go = match self.ex.armed {
            Some(bd) => format!("EXPORT {}", bd.name()),
            None => "EXPORT".to_string(),
        };
        let go_hit = match self.ex.armed {
            Some(bd) => Hit::Ex(EHit::Bundle(bd)),
            None => Hit::Go,
        };
        self.btn(
            c,
            R::new(b.x, y, b.w - 2.0 * (cw + 6.0), 32.0),
            pal,
            if busy { "EXPORTING ..." } else { &go },
            true,
            go_hit,
        );
        self.btn(
            c,
            R::new(b.right() - 2.0 * cw - 6.0, y, cw, 32.0),
            pal,
            "ADD TO QUEUE",
            false,
            Hit::Ex(EHit::AddToQueue),
        );
        self.btn(
            c,
            R::new(b.right() - cw, y, cw, 32.0),
            pal,
            "CHECK",
            false,
            Hit::Ex(EHit::Check),
        );
        y += 38.0;
        if let Some((what, done)) = &st.progress {
            let pr = R::new(b.x, y, b.w, 8.0);
            c.rrect(pr, 3.0, Rgb::BLACK, 0.5);
            c.rrect(
                R::new(pr.x, pr.y, pr.w * done.clamp(0.0, 1.0), pr.h),
                3.0,
                pal.accent,
                1.0,
            );
            c.text(
                Face::Sans,
                9.0,
                b.x,
                y + 11.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("{what}: {:.0} %", done * 100.0),
            );
            y += 26.0;
        }
        // The bottom row: other programs (and NIRUMASTERLAB with the files).
        let bottom = b.bottom() - H;
        self.draw_release_check(c, R::new(b.x, y, b.w, (bottom - 6.0 - y).max(0.0)), st, ctx);
        let lab = !masterlab_files(st).is_empty() && crate::ui::clipmenu::on_path(MASTERLAB);
        let n = if lab { 4.0 } else { 3.0 };
        let ow = ((b.w - 6.0 * (n - 1.0)) / n).floor();
        self.btn(
            c,
            R::new(b.x, bottom, ow, H),
            pal,
            "REAPER PROJECT (.RPP)",
            false,
            Hit::Rpp,
        );
        self.btn(
            c,
            R::new(b.x + ow + 6.0, bottom, ow, H),
            pal,
            "MIDI FILE (.MID)",
            false,
            Hit::MidiFile,
        );
        self.btn(
            c,
            R::new(b.x + 2.0 * (ow + 6.0), bottom, ow, H),
            pal,
            "ANALYSE LOUDNESS",
            false,
            Hit::Ex(EHit::Analyse),
        );
        if lab {
            self.btn(
                c,
                R::new(b.x + 3.0 * (ow + 6.0), bottom, ow, H),
                pal,
                "NEED MORE? NIRUMASTERLAB",
                false,
                Hit::Ex(EHit::MasterLab),
            );
        }
    }

    /// RELEASE INFO: the album's fields, then a row per song (title,
    /// ISRC, pregap), and what is wrong with them.
    fn draw_release_info(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let p = ctx.project;
        self.rel_seed(p);
        let mut y = b.y;
        Self::section(
            c,
            b.x,
            y,
            pal,
            "Album: written into every file, the CUE sheet and the CD-Text",
        );
        y += 14.0;
        let half = (b.w - 12.0) / 2.0;
        let lw = 62.0;
        for (k, label) in INFO_FIELDS.iter().enumerate() {
            let x = b.x + (k % 2) as f32 * (half + 12.0);
            let ry = y + (k / 2) as f32 * 26.0;
            c.text(
                Face::Sans,
                9.0,
                x,
                ry + 6.0,
                Align::Left,
                pal.label,
                1.0,
                label,
            );
            self.field(
                c,
                R::new(x + lw, ry, half - lw, 22.0),
                pal,
                Field::Rel(k as u16),
            );
        }
        y += INFO_FIELDS.len().div_ceil(2) as f32 * 26.0 + 2.0;
        let rel = release::of(p);
        let cover = release::cover_bytes(&rel, ctx.dir);
        let cnote = match (&cover, rel.cover.trim().is_empty()) {
            (Some(_), true) => {
                "COVER: cover.jpg (or .png) of the project folder is used".to_string()
            }
            (Some(_), false) => "COVER: found, it goes into the MP3 and FLAC files".to_string(),
            (None, true) => {
                "COVER: a JPEG or PNG path (or put cover.jpg in the project folder)".to_string()
            }
            (None, false) => "COVER: cannot be read as JPEG or PNG".to_string(),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 12.0),
            Face::Sans,
            9.0,
            Align::Left,
            if cover.is_none() && !rel.cover.trim().is_empty() {
                pal.accent
            } else {
                pal.label
            },
            1.0,
            &cnote,
        );
        y += 18.0;
        Self::section(
            c,
            b.x,
            y,
            pal,
            "Songs: title, ISRC and the pregap before it",
        );
        y += 14.0;
        if p.songs.is_empty() {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                "No songs yet: double-click the SONGS row in Record",
            );
            return;
        }
        let problems = rel.problems(p);
        let room = ((b.bottom() - y - 14.0 * problems.len().min(3) as f32) / 26.0).floor();
        let shown = (room.max(0.0) as usize).min(p.songs.len());
        let nw = 28.0;
        let gw = 86.0;
        let tw = (b.w - nw - gw - 18.0) * 0.62;
        let iw = b.w - nw - gw - 18.0 - tw;
        for (k, s) in p.songs.iter().enumerate().take(shown) {
            c.text(
                Face::Sans,
                9.0,
                b.x,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("{}", k + 1),
            );
            let fi = INFO_FIELDS.len() + 2 * k;
            self.field(c, R::new(b.x + nw, y, tw, 22.0), pal, Field::Rel(fi as u16));
            self.field(
                c,
                R::new(b.x + nw + tw + 6.0, y, iw, 22.0),
                pal,
                Field::Rel(fi as u16 + 1),
            );
            let pg = rel.song(s.id).pregap;
            let label = match pg {
                None => "PREGAP: GAP".to_string(),
                Some(v) => format!("PREGAP {v:.0} S"),
            };
            self.btn(
                c,
                R::new(b.right() - gw, y, gw, 22.0),
                pal,
                &label,
                pg.is_some(),
                Hit::Ex(EHit::Pregap(k)),
            );
            y += 26.0;
        }
        if shown < p.songs.len() {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                &format!(
                    "+{} more songs (a larger window shows them)",
                    p.songs.len() - shown
                ),
            );
            y += 14.0;
        }
        for pr in problems.iter().take(3) {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.accent,
                1.0,
                &format!("! {pr}"),
            );
            y += 14.0;
        }
    }

    /// The export QUEUE: the recipes kept with the project, RUN one or
    /// RUN ALL, remove one, add the built-in ALL DELIVERABLES.
    fn draw_queue(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let p = ctx.project;
        let q = release::of(p).queue;
        let mut y = b.y;
        Self::section(
            c,
            b.x,
            y,
            pal,
            "Export queue: kept with the project, run in order (nirudaw export DIR --queue)",
        );
        y += 16.0;
        if q.is_empty() {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                "Empty: set an export up on the EXPORT tab and press ADD TO QUEUE",
            );
            y += 18.0;
        }
        let bottom = b.bottom() - 32.0 - 6.0;
        let rw = 64.0;
        for (k, r) in q.iter().enumerate() {
            if y + 24.0 > bottom {
                w::text_in(
                    c,
                    R::new(b.x, y, b.w, 12.0),
                    Face::Sans,
                    9.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!("+{} more", q.len() - k),
                );
                break;
            }
            let tx = b.w - 2.0 * (rw + 6.0);
            w::text_in(
                c,
                R::new(b.x, y, tx * 0.36, 12.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.text,
                1.0,
                &format!("{} {}", k + 1, r.name),
            );
            w::text_in(
                c,
                R::new(b.x + tx * 0.36 + 6.0, y, tx * 0.64 - 12.0, 12.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &release::summary(p, &r.spec),
            );
            self.btn(
                c,
                R::new(b.right() - 2.0 * rw - 6.0, y - 4.0, rw, 20.0),
                pal,
                "RUN",
                false,
                Hit::Ex(EHit::Run(k)),
            );
            self.btn(
                c,
                R::new(b.right() - rw, y - 4.0, rw, 20.0),
                pal,
                "REMOVE",
                false,
                Hit::Ex(EHit::Remove(k)),
            );
            y += 24.0;
        }
        if let Some((what, done)) = &st.progress {
            if y + 20.0 <= bottom {
                c.text(
                    Face::Sans,
                    9.0,
                    b.x,
                    y + 6.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!("{what}: {:.0} %", done * 100.0),
                );
            }
        }
        let half = (b.w - 6.0) / 2.0;
        self.btn(
            c,
            R::new(b.x, b.bottom() - 32.0, half, 32.0),
            pal,
            "RUN ALL",
            !q.is_empty(),
            Hit::Ex(EHit::RunAll),
        );
        self.btn(
            c,
            R::new(b.x + half + 6.0, b.bottom() - 32.0, half, 32.0),
            pal,
            "ADD ALL DELIVERABLES",
            false,
            Hit::Ex(EHit::AddAll),
        );
    }

    /// RELEASE CHECK: a line per file (loudness, true peak, range, PLR)
    /// and the warnings, in `b` (what does not fit is counted).
    fn draw_release_check(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        if b.h < 30.0 {
            return;
        }
        let mut y = b.y;
        let Some(ch) = &st.export_check else {
            Self::section(c, b.x, y, pal, "Release check");
            y += 14.0;
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                "CHECK measures loudness, true peak and range before export; EXPORT measures the files.",
            );
            return;
        };
        Self::section(
            c,
            b.x,
            y,
            pal,
            if ch.written {
                "Release check: the files"
            } else {
                "Release check: before export"
            },
        );
        y += 14.0;
        // Columns: name, LUFS, dBTP, LRA, PLR.
        let cols = [b.w * 0.48, b.w * 0.62, b.w * 0.76, b.w * 0.88, b.w];
        let head = ["", "LUFS", "DBTP", "LRA", "PLR"];
        for (k, h) in head.iter().enumerate().skip(1) {
            c.text(
                Face::Sans,
                8.0,
                b.x + cols[k] - 4.0,
                y,
                Align::Right,
                pal.label,
                0.8,
                h,
            );
        }
        y += 12.0;
        let line = 13.0;
        let room = |y: f32| y + line <= b.bottom();
        // 1.19 export: the dynamics left and how streaming plays it.
        let mut lines: Vec<String> = Vec::new();
        if !ch.dynamics.is_empty() {
            lines.push(ch.dynamics.clone());
        }
        if !ch.platforms.is_empty() {
            lines.push(ch.platforms.join(" "));
        }
        for l in &lines {
            if !room(y) {
                break;
            }
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                l,
            );
            y += line;
        }
        for g in &ch.warnings {
            if !room(y) {
                break;
            }
            w::text_in(
                c,
                R::new(b.x, y, b.w, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.accent,
                1.0,
                &format!("! {g}"),
            );
            y += line;
        }
        for (i, f) in ch.files.iter().enumerate() {
            if !room(y) {
                let left = ch.files.len() - i;
                c.text(
                    Face::Sans,
                    9.0,
                    b.x,
                    y.min(b.bottom() - 10.0),
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!("+{left} more (nirudaw export DIR --check lists them all)"),
                );
                break;
            }
            let bad = !f.warnings.is_empty();
            w::text_in(
                c,
                R::new(b.x, y, cols[0] - 6.0, 12.0),
                Face::Sans,
                9.0,
                Align::Left,
                if bad { pal.accent } else { pal.text },
                1.0,
                &f.name,
            );
            let vals = [
                format!("{:.1}", f.lufs),
                format!("{:.1}", f.true_peak),
                format!("{:.1}", f.lra),
                format!("{:.1}", f.plr),
            ];
            for (k, v) in vals.iter().enumerate() {
                c.text(
                    Face::Mono,
                    9.0,
                    b.x + cols[k + 1] - 4.0,
                    y,
                    Align::Right,
                    pal.text,
                    1.0,
                    v,
                );
            }
            y += line;
            for wn in &f.warnings {
                if !room(y) {
                    break;
                }
                w::text_in(
                    c,
                    R::new(b.x + 10.0, y, b.w - 10.0, 12.0),
                    Face::Sans,
                    8.5,
                    Align::Left,
                    pal.accent,
                    0.9,
                    wn,
                );
                y += line - 1.0;
            }
        }
    }
}

/// What a deliverable writes, in a line (at the level `lvl`).
fn deliverable_note(b: Bundle, lvl: Option<f32>) -> String {
    let at = |under: f32| match lvl {
        Some(l) => format!("{:.1} LUFS", l - under),
        None => "as mixed".to_string(),
    };
    match b {
        Bundle::Bandcamp => format!("BANDCAMP: WAV 24 (or FLAC 24) and MP3 320 with tags and cover, {}", at(0.0)),
        Bundle::Streaming => format!(
            "STREAMING: WAV 16/44.1, {}, -1 dBTP; the check says how loud each service plays it",
            match lvl {
                Some(l) => format!("{l:.1} LUFS"),
                None => "-14 LUFS".to_string(),
            }
        ),
        Bundle::Demo => format!("MP3 320: 320 kbps CBR with tags and cover, {}, -1 dBTP", at(0.0)),
        Bundle::Cd => format!(
            "CD: WAV 16/44.1 dithered, {}, at most -0.3 dBTP; the album as one WAV with a CUE sheet and a DDP",
            at(0.0)
        ),
        Bundle::Vinyl => format!(
            "VINYL: WAV 24, {}, bass mono below 150 Hz, sibilance tamed, one file per side",
            at(release::VINYL_UNDER_LU)
        ),
        Bundle::Tape => format!(
            "TAPE: WAV 24, {}, a gentle top, sides A and B, a mono check",
            at(release::TAPE_UNDER_LU)
        ),
        Bundle::All => "ALL: every deliverable, a folder each, in one go".to_string(),
    }
}

/// The NIRUMASTERLAB command (`nirumasterlab MIX FILES...` opens them).
const MASTERLAB: &str = "nirumasterlab";

/// The files of the last export NIRUMASTERLAB gets: the lossless ones
/// (the MP3s when there are only MP3s).
fn masterlab_files(st: &EngineState) -> Vec<std::path::PathBuf> {
    let Some(ch) = st.export_check.as_ref().filter(|c| c.written) else {
        return Vec::new();
    };
    let lossless: Vec<_> = ch
        .paths
        .iter()
        .filter(|p| !p.extension().is_some_and(|e| e == "mp3" || e == "cue") && p.is_file())
        .cloned()
        .collect();
    if lossless.is_empty() {
        ch.paths.clone()
    } else {
        lossless
    }
}

#[cfg(test)]
#[path = "export_page_tests.rs"]
mod tests;
