//! 1.11.0 export: the EXPORT panel (Ctrl+E): RANGE (project, selection,
//! loop, songs, parts) and TAIL, MIX or STEMS, the formats (16-bit with
//! dither, sample rate), loudness with LEVEL SONGS and the ceiling, the
//! QUICK MASTER bundles, EXPORT and CHECK, and the RELEASE CHECK of the
//! files (docs/NIRUDAW.md, Export).
use super::*;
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
}

thread_local! {
    /// The RANGE the next Export opens with (EXPORT ALBUM in the song
    /// menu: SONGS).
    static NEXT_RNG: std::cell::Cell<Option<Rng>> = const { std::cell::Cell::new(None) };
    /// 1.17 mix: the next Export opens with ALL MIX VERSIONS lit (EXPORT
    /// ALL VERSIONS... in a mix version's menu).
    static NEXT_VERSIONS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    NEXT_RNG.with(|c| c.set(Some(r)));
}

/// "1:23.4" for a length in seconds.
fn short_secs(s: f64) -> String {
    let t = crate::tempo::format_secs(s);
    // m:ss.mmm to m:ss.m
    t[..t.len().saturating_sub(2)].to_string()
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
        if matches!(b, Bundle::Bandcamp | Bundle::Demo) && !crate::mp3::available() {
            return out.push(PanelOut::Say(crate::mp3::MISSING_HINT.into(), true));
        }
        self.ex.armed = Some(b);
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
        if let Some(r) = NEXT_RNG.with(|c| c.take()) {
            self.ex.rng = r;
            self.ex.songs.clear();
        }
        if NEXT_VERSIONS.with(|c| c.take()) {
            self.ex.versions = true;
            self.what = ExportWhat::Mix;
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
        let mut s = ExportSpec {
            what: if self.what == ExportWhat::Stems {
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
            Rng::Songs => {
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
        }
        // 1.17 mix: every stored mix version, one file each (the mix
        // only; stems and regions are of the mix as it is).
        if e.versions && self.what != ExportWhat::Stems {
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

    /// EXPORT (or a bundle): the spec to the engine.
    pub(super) fn export_go(&mut self, bundle: Option<Bundle>, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let mut spec = match self.export_spec(ctx) {
            Ok(s) => s,
            Err(e) => return out.push(PanelOut::Say(e, true)),
        };
        if let Some(b) = bundle {
            if spec.what == ExportWhat::Stems {
                return out.push(PanelOut::Say(
                    "Bundles are for the mix, songs and parts: choose MIX".into(),
                    true,
                ));
            }
            spec.bundle = Some(b);
            // A bundle names its own formats (and an MP3 its artist).
            spec.artist = Some(self.artist.text().trim().to_string()).filter(|a| !a.is_empty());
            if b == Bundle::Cd && spec.what == ExportWhat::Album {
                spec.gap = if self.gap > 0.0 { self.gap } else { 2.0 };
            }
        }
        if spec.what == ExportWhat::Stems && !self.stems_off.is_empty() {
            let tracks: Vec<u32> = ctx
                .project
                .tracks
                .iter()
                .filter(|t| !t.mute && !self.stems_off.contains(&t.id))
                .map(|t| t.id)
                .collect();
            out.push(PanelOut::Send(ToEngine::ExportTracks {
                spec,
                job: crate::ipc::TrackJob {
                    tracks,
                    ..Default::default()
                },
            }));
            return;
        }
        out.push(PanelOut::Send(ToEngine::Export { spec }));
    }

    pub(super) fn export_hit(
        &mut self,
        h: EHit,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        let p = ctx.project;
        match h {
            EHit::Rng(r) => self.ex.rng = r,
            EHit::Song(i) => {
                // The first click on a song of "all" picks that one alone.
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
                // From "all" the first click picks that one alone; then
                // a click adds or leaves out.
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
                if matches!(b, Bundle::Bandcamp | Bundle::Demo) && !crate::mp3::available() {
                    return out.push(PanelOut::Say(crate::mp3::MISSING_HINT.into(), true));
                }
                self.ex.armed = None;
                self.export_go(Some(b), ctx, out);
            }
            EHit::Check => match self.export_spec(ctx) {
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
        }
    }

    pub(super) fn draw_export(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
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
        // RANGE and TAIL.
        Self::section(c, b.x, y, pal, "Range");
        y += 14.0;
        let sel = self.export_sel(ctx);
        let rngs = [
            ("PROJECT", Rng::Project),
            ("SELECTION", Rng::Selection),
            ("LOOP", Rng::Loop),
            ("SONGS", Rng::Songs),
            ("PARTS", Rng::Parts),
        ];
        row(
            self,
            c,
            y,
            rngs.iter()
                .map(|(l, r)| (l.to_string(), self.ex.rng == *r, Hit::Ex(EHit::Rng(*r))))
                .collect(),
        );
        y += STEP;
        // The songs or parts to pick (all lit: every one).
        let picks: Vec<(String, bool, Hit)> = match self.ex.rng {
            Rng::Songs => p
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
            Rng::Songs => self.ex.songs.is_empty(),
            _ => self.ex.parts.is_empty(),
        };
        if !picks.is_empty() {
            let per = 5usize;
            let rows = if b.h > 800.0 { 4 } else { 2 };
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
        };
        note(c, y, pal.label, &what);
        y += 16.0;
        // TAIL (and the GAP between songs).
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
        let songs = self.ex.rng == Rng::Songs;
        let tw = ((b.w - 34.0 - if songs { 96.0 } else { 0.0 }) - 12.0) / 3.0;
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
        y += STEP + 4.0;
        // MIX or STEMS.
        Self::section(c, b.x, y, pal, "What");
        y += 14.0;
        row(
            self,
            c,
            y,
            vec![
                (
                    "MIX".into(),
                    self.what != ExportWhat::Stems,
                    Hit::What(ExportWhat::Mix),
                ),
                (
                    "STEMS".into(),
                    self.what == ExportWhat::Stems,
                    Hit::What(ExportWhat::Stems),
                ),
            ],
        );
        let wnote = if self.what == ExportWhat::Stems {
            "tracks and busses, one file each, before the master"
        } else {
            "through the master"
        };
        let half = ((b.w - 6.0) / 2.0).min(130.0) * 2.0 + 12.0;
        w::text_in(
            c,
            R::new(b.x + half, y + 7.0, b.w - half, 12.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            wnote,
        );
        y += STEP;
        // 1.17 mix: the stored mix versions, one file each.
        let vers = crate::mixversions::of(p);
        if self.what != ExportWhat::Stems && !vers.versions.is_empty() {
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
        if self.what == ExportWhat::Stems {
            // Which tracks: every one lit at first; a click leaves one out.
            let tracks: Vec<(u32, String)> = p
                .tracks
                .iter()
                .filter(|t| !t.mute)
                .map(|t| (t.id, w::track_name(t)))
                .collect();
            let per = 5usize;
            let bw = (b.w - 6.0 * (per as f32 - 1.0)) / per as f32;
            let rows = if b.h > 800.0 { 4 } else { 2 };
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
        row(
            self,
            c,
            y,
            [
                ("WAV 16", ExportFormat::Wav16),
                ("WAV 24", ExportFormat::Wav24),
                ("WAV 32F", ExportFormat::Wav32f),
                ("FLAC 16", ExportFormat::Flac16),
                ("FLAC 24", ExportFormat::Flac24),
            ]
            .into_iter()
            .map(|(l, f)| (l.to_string(), self.format == f, Hit::Format(f)))
            .collect(),
        );
        y += STEP;
        // MP3 through the system's libmp3lame: greyed when it is missing.
        let mp3 = crate::mp3::available();
        let bw = ((b.w - 18.0) / 4.0).min(130.0);
        for (k, (label, f)) in [
            ("MP3 320", ExportFormat::Mp3Cbr320),
            ("MP3 V0", ExportFormat::Mp3V0),
        ]
        .into_iter()
        .enumerate()
        {
            let r = R::new(b.x + k as f32 * (bw + 6.0), y, bw, H);
            if mp3 {
                self.btn(c, r, pal, label, self.format == f, Hit::Format(f));
            } else {
                w::button(c, r, pal, label, false, false);
                c.rrect(r, 3.0, pal.panel, 0.6);
                self.hit(r, Hit::NoMp3);
            }
        }
        let rate = match self.ex.rate.filter(|r| *r != p.sample_rate) {
            None => format!("RATE {:.1} K", p.sample_rate as f32 / 1000.0).replace(".0 K", " K"),
            Some(r) => format!("TO {:.1} K", r as f32 / 1000.0).replace(".0 K", " K"),
        };
        self.btn(
            c,
            R::new(b.x + 2.0 * (bw + 6.0), y, bw, H),
            pal,
            &rate,
            self.ex.rate.is_some_and(|r| r != p.sample_rate),
            Hit::Ex(EHit::Rate),
        );
        let d16 = self.format.is_16();
        let dr = R::new(b.x + 3.0 * (bw + 6.0), y, bw, H);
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
        // LOUDNESS: the target, LEVEL SONGS, the ceiling.
        y += 2.0;
        Self::section(c, b.x, y, pal, "Loudness (LUFS)");
        y += 14.0;
        let norms: [(Option<f32>, &str); 5] = [
            (None, "AS MIXED"),
            (Some(-23.0), "-23"),
            (Some(-16.0), "-16"),
            (Some(-14.0), "-14"),
            (Some(-9.0), "-9"),
        ];
        row(
            self,
            c,
            y,
            norms
                .iter()
                .map(|(v, l)| (l.to_string(), self.norm == *v, Hit::Norm(*v)))
                .collect(),
        );
        y += STEP;
        let lw = ((b.w - 6.0) / 2.0).min(200.0);
        self.btn(
            c,
            R::new(b.x, y, lw, H),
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
            R::new(b.x + lw + 6.0, y, lw.min(150.0), H),
            pal,
            &format!("CEILING {:.1} DBTP", self.ex.ceiling),
            self.ex.ceiling != -1.0,
            Hit::Ex(EHit::Ceiling),
        );
        y += STEP;
        let lnote = match (self.ex.level, self.norm) {
            (true, Some(t)) => format!(
                "each file reaches {t:.0} LUFS; a final true-peak limiter holds {:.1} dBTP",
                self.ex.ceiling
            ),
            (true, None) => format!(
                "songs meet at their average loudness; a limiter holds {:.1} dBTP",
                self.ex.ceiling
            ),
            (false, Some(_)) => format!(
                "one gain per file, never over {:.1} dBTP (LEVEL SONGS limits to reach it)",
                self.ex.ceiling
            ),
            (false, None) => "as mixed: nothing changes the level".to_string(),
        };
        note(c, y, pal.label, &lnote);
        y += 18.0;
        // QUICK MASTER bundles: one click, a folder of files.
        Self::section(c, b.x, y, pal, "Quick master: one click, a folder");
        y += 14.0;
        let bn = Bundle::ALL.len() as f32;
        let bbw = (b.w - 6.0 * (bn - 1.0)) / bn;
        for (k, bd) in Bundle::ALL.into_iter().enumerate() {
            let r = R::new(b.x + k as f32 * (bbw + 6.0), y, bbw, H);
            let needs_mp3 = matches!(bd, Bundle::Bandcamp | Bundle::Demo);
            if needs_mp3 && !mp3 {
                w::button(c, r, pal, bd.name(), false, false);
                c.rrect(r, 3.0, pal.panel, 0.6);
                self.hit(r, Hit::NoMp3);
            } else {
                let lit = self.ex.armed == Some(bd);
                self.btn(c, r, pal, bd.name(), lit, Hit::Ex(EHit::Bundle(bd)));
            }
        }
        y += STEP;
        note(
            c,
            y,
            pal.label,
            "BANDCAMP WAV 24 + MP3 320 · STREAMING 16/44.1, -14 LUFS, -1 dBTP · CD 16/44.1 with gaps · DEMO MP3",
        );
        y += 18.0;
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
        // EXPORT and CHECK.
        let busy = st.progress.as_ref().is_some_and(|p| p.1 < 1.0);
        let cw = 110.0f32.min(b.w * 0.3);
        self.btn(
            c,
            R::new(b.x, y, b.w - cw - 6.0, 32.0),
            pal,
            if busy { "EXPORTING ..." } else { "EXPORT" },
            true,
            Hit::Go,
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
        let n = if lab { 3.0 } else { 2.0 };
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
        if lab {
            self.btn(
                c,
                R::new(b.x + 2.0 * (ow + 6.0), bottom, ow, H),
                pal,
                "NEED MORE? NIRUMASTERLAB",
                false,
                Hit::Ex(EHit::MasterLab),
            );
        }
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
        .filter(|p| !p.extension().is_some_and(|e| e == "mp3"))
        .cloned()
        .collect();
    if lossless.is_empty() {
        ch.paths.clone()
    } else {
        lossless
    }
}

#[cfg(test)]
mod tests {
    //! The export panel on screen (`NIRUDAW_SHOTS=<dir> cargo test
    //! export_shots`): laptop and desktop sizes, two themes, the states
    //! of RANGE, STEMS, QUICK MASTER and the RELEASE CHECK; and what its
    //! choices send.
    use super::*;
    use crate::model::{Part, Song};
    use crate::ui::edit_tests::{demo, tmpdir, Fx};
    use niruaudio::gui::canvas::Fonts;

    fn songs_and_parts(fx: &mut Fx) {
        fx.p.songs = ["Kallt Ljus", "Hamnen", "Sista Natten", "Utan Namn"]
            .iter()
            .enumerate()
            .map(|(i, n)| Song {
                id: 100 + i as u32,
                name: n.to_string(),
                start: i as f64 * 8.0,
                end: i as f64 * 8.0 + 8.0,
                ..Default::default()
            })
            .collect();
        fx.p.parts = ["Intro", "Verse", "Chorus"]
            .iter()
            .enumerate()
            .map(|(i, n)| Part {
                id: 200 + i as u32,
                name: n.to_string(),
                start: i as f64 * 4.0,
                end: i as f64 * 4.0 + 4.0,
                hold: false,
                change: Default::default(),
                fade_ms: 0,
                color: 0,
            })
            .collect();
        fx.version += 1;
    }

    fn picture(p: &mut Panels, fx: &Fx, st: &EngineState, w: u32, h: u32, path: &std::path::Path) {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let pal = &fx.pal;
        c.rect(R::new(0.0, 0.0, w as f32, h as f32), pal.chassis, 1.0);
        let area = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
        let r = p.rect_at(area, 1.0);
        p.draw(&mut c, r, st, &fx.ctx());
        // Nothing drawn below the panel, no button under a later one.
        for (a, ha) in &p.hits {
            assert!(a.bottom() <= r.bottom() + 0.5, "{ha:?} below the panel");
            for (b, hb) in &p.hits {
                if ha != hb && a != b {
                    let x = a.x.max(b.x) < a.right().min(b.right()) - 0.5;
                    let y = a.y.max(b.y) < a.bottom().min(b.bottom()) - 0.5;
                    assert!(!(x && y), "{ha:?} overlaps {hb:?} at {w}x{h}");
                }
            }
        }
        pm.save_png(path).expect("png");
    }

    fn check() -> ReleaseCheck {
        let f = |name: &str, lufs: f32, tp: f32, lra: f32, w: Vec<String>| FileCheck {
            name: name.into(),
            seconds: 240.0,
            lufs,
            true_peak: tp,
            lra,
            plr: tp - lufs,
            clipped: 0,
            limited_db: 0.0,
            warnings: w,
        };
        ReleaseCheck {
            files: vec![
                f("01 Kallt Ljus.wav", -14.0, -1.1, 6.2, vec![]),
                f(
                    "02 Hamnen.wav",
                    -9.6,
                    0.3,
                    3.1,
                    vec![
                        "true peak 0.3 dBTP is over -1 dBTP: it can distort as MP3 or on streaming"
                            .into(),
                        "-9.6 LUFS is louder than streaming plays (-14): it is turned down 4.4 dB"
                            .into(),
                    ],
                ),
                f("03 Sista Natten.wav", -16.2, -2.4, 9.8, vec![]),
                f("04 Utan Namn.wav", -15.1, -1.9, 7.7, vec![]),
            ],
            warnings: vec![
                "the files differ by 6.6 LU (02 Hamnen.wav loudest, 03 Sista Natten.wav quietest): LEVEL SONGS evens them".into(),
            ],
            written: true,
            paths: vec!["/tmp/01 Kallt Ljus.wav".into()],
        }
    }

    #[test]
    fn export_shots() {
        let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
        if let Some(o) = &out {
            std::fs::create_dir_all(o).expect("shots dir");
        }
        let dir = tmpdir("export-shots");
        let to = |n: &str| match &out {
            Some(o) => o.join(n),
            None => dir.join(n),
        };
        let mut fx = demo(&dir);
        songs_and_parts(&mut fx);
        for (theme, tag) in [
            (None, "default"),
            (Some("niru-carl-larsson"), "carl-larsson"),
        ] {
            if let Some(t) = theme {
                fx.theme(t);
            }
            for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
                let size = format!("{w}x{h}");
                let st = EngineState {
                    project: fx.p.clone(),
                    ..Default::default()
                };
                let mut p = Panels::new();
                p.show(PanelKind::Export, false);
                picture(
                    &mut p,
                    &fx,
                    &st,
                    w,
                    h,
                    &to(&format!("export-{tag}-{size}-project.png")),
                );
                // SONGS: two picked, WAV 16 at 44.1 shaped, LEVEL -14,
                // and a release check after the export.
                p.ex.rng = Rng::Songs;
                p.ex.songs = [0, 2].into_iter().collect();
                p.format = ExportFormat::Wav16;
                p.ex.rate = Some(44100);
                p.ex.shaped = true;
                p.ex.level = true;
                p.norm = Some(-14.0);
                p.gap = 2.0;
                let mut st2 = EngineState {
                    project: fx.p.clone(),
                    export_check: Some(check()),
                    ..Default::default()
                };
                st2.progress = Some(("Export".into(), 1.0));
                picture(
                    &mut p,
                    &fx,
                    &st2,
                    w,
                    h,
                    &to(&format!("export-{tag}-{size}-songs-check.png")),
                );
                // STEMS of the parts, MP3 with the artist.
                p.ex.rng = Rng::Parts;
                p.what = ExportWhat::Stems;
                p.format = ExportFormat::Mp3Cbr320;
                p.ex.tail = TailUi::Secs(5.0);
                picture(
                    &mut p,
                    &fx,
                    &st,
                    w,
                    h,
                    &to(&format!("export-{tag}-{size}-stems-parts.png")),
                );
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn sent(out: &[PanelOut]) -> Vec<ToEngine> {
        out.iter()
            .filter_map(|o| match o {
                PanelOut::Send(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    /// What the choices send: the default is the export of 1.10 (the
    /// same spec), SONGS with all songs is EXPORT ALBUM, a pick is the
    /// songs picked, a bundle is the spec with it, CHECK asks first.
    #[test]
    fn the_choices_make_the_spec() {
        let dir = tmpdir("export-spec");
        let mut fx = demo(&dir);
        songs_and_parts(&mut fx);
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::Export, false);
        let ctx = fx.ctx();
        let base = p.export_spec(&ctx).unwrap();
        assert_eq!(base, ExportSpec::default());
        let mut out = Vec::new();
        p.export_go(None, &ctx, &mut out);
        assert_eq!(
            sent(&out),
            vec![ToEngine::Export {
                spec: ExportSpec::default()
            }]
        );
        // SONGS: all of them is the album as before.
        p.export_hit(EHit::Rng(Rng::Songs), &st, &ctx, &mut out);
        let s = p.export_spec(&ctx).unwrap();
        assert_eq!((s.what, s.songs.len()), (ExportWhat::Album, 0));
        // A click on a song picks it alone, another adds one.
        p.export_hit(EHit::Song(2), &st, &ctx, &mut out);
        p.export_hit(EHit::Song(0), &st, &ctx, &mut out);
        assert_eq!(p.export_spec(&ctx).unwrap().songs, vec![0, 2]);
        p.export_hit(EHit::All, &st, &ctx, &mut out);
        assert!(p.export_spec(&ctx).unwrap().songs.is_empty());
        // PARTS, STEMS.
        p.export_hit(EHit::Rng(Rng::Parts), &st, &ctx, &mut out);
        p.export_hit(EHit::Part(1), &st, &ctx, &mut out);
        let s = p.export_spec(&ctx).unwrap();
        assert_eq!((s.what, s.parts.clone()), (ExportWhat::Mix, vec![1]));
        p.what = ExportWhat::Stems;
        assert_eq!(p.export_spec(&ctx).unwrap().what, ExportWhat::Stems);
        p.what = ExportWhat::Mix;
        // LOOP and SELECTION.
        p.export_hit(EHit::Rng(Rng::Loop), &st, &ctx, &mut out);
        let s = p.export_spec(&ctx).unwrap();
        assert_eq!(s.what, ExportWhat::Region);
        assert_eq!(s.range, Some((fx.p.looping.start, fx.p.looping.end)));
        p.export_hit(EHit::Rng(Rng::Selection), &st, &ctx, &mut out);
        assert!(p.export_spec(&ctx).is_err(), "nothing selected");
        p.set_export_selection(Some((2.0, 6.0)));
        assert_eq!(p.export_spec(&ctx).unwrap().range, Some((2.0, 6.0)));
        // TAIL, RATE, DITHER, LEVEL, CEILING.
        p.export_hit(EHit::Tail(2), &st, &ctx, &mut out);
        assert_eq!(p.export_spec(&ctx).unwrap().tail_secs, Some(5.0));
        p.export_hit(EHit::Tail(2), &st, &ctx, &mut out);
        assert_eq!(p.export_spec(&ctx).unwrap().tail_secs, Some(10.0));
        p.export_hit(EHit::Tail(1), &st, &ctx, &mut out);
        assert!(!p.export_spec(&ctx).unwrap().tail);
        p.export_hit(EHit::Rate, &st, &ctx, &mut out);
        assert_eq!(p.export_spec(&ctx).unwrap().rate, Some(44100));
        p.export_hit(EHit::Shaped, &st, &ctx, &mut out);
        assert!(!p.export_spec(&ctx).unwrap().shaped, "only for 16 bits");
        p.format = ExportFormat::Flac16;
        assert!(p.export_spec(&ctx).unwrap().shaped);
        p.export_hit(EHit::Level, &st, &ctx, &mut out);
        p.export_hit(EHit::Ceiling, &st, &ctx, &mut out);
        let s = p.export_spec(&ctx).unwrap();
        assert!(s.level);
        assert_eq!(s.ceiling, Some(-0.3));
        // From TOOLS or COMMANDS a bundle only lights its button.
        let mut armed = Vec::new();
        p.export_bundle(Bundle::Cd, &mut armed);
        assert!(armed.iter().all(|o| !matches!(o, PanelOut::Send(_))));
        assert_eq!(p.ex.armed, Some(Bundle::Cd));
        // A bundle and CHECK.
        out.clear();
        p.export_hit(EHit::Bundle(Bundle::Streaming), &st, &ctx, &mut out);
        match sent(&out).as_slice() {
            [ToEngine::Export { spec }] => assert_eq!(spec.bundle, Some(Bundle::Streaming)),
            o => panic!("{o:?}"),
        }
        out.clear();
        p.export_hit(EHit::Check, &st, &ctx, &mut out);
        assert!(matches!(
            sent(&out).as_slice(),
            [ToEngine::ExportCheck { .. }]
        ));
        // EXPORT ALBUM in the song menu opens on SONGS.
        open_on_songs();
        let mut q = Panels::new();
        q.show(PanelKind::Export, false);
        assert_eq!(q.ex.rng, Rng::Songs);
        let _ = std::fs::remove_dir_all(dir);
    }
}
