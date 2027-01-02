//! 1.19 own instrument: the SAMPLE MY INSTRUMENT panel (the track menu of
//! an audio track, also TOOLS > SELECTED TRACK). It records through the
//! engine's own recording on that track (armed here when it is not): the
//! player plays what the panel asks, each take is analysed as soon as it
//! lands (NIRUSAMPLE's `ownsample`: onsets, the grid, trims, levels,
//! names) and MAKE PACK writes a NIRU-INST pack and adds a NIRUSAMPLE
//! track that plays it in MULTI.
use super::*;
use nirusample::ownsample::{self as own, keep, process, write, Kind, Plan, Session};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;

/// What the panel's buttons do.
#[derive(Clone, Debug, PartialEq)]
pub enum OHit {
    Kind(usize),
    Lo(i32),
    Hi(i32),
    Step(i32),
    Layers(i32),
    Rrs(i32),
    ZoneAdd,
    ZoneDel,
    Sustains,
    Sort,
    Denoise,
    Record,
    Redo,
    New,
    Make,
    Cell(usize),
}

type Decoded = Result<(Vec<Vec<f32>>, u32), String>;
type Made = Result<(PathBuf, String, Vec<String>), String>;

/// The panel's state (kept while NIRUDAW runs, so a closed panel opens
/// where it was).
pub struct OwnUi {
    pub track: Option<u32>,
    pub plan: Plan,
    pub session: Option<Session>,
    pub name: TextEdit,
    pub zones: TextEdit,
    /// The take files of the track when RECORD was pressed here.
    known: HashSet<String>,
    /// Recording started here: its take is analysed when it lands.
    pub waiting: bool,
    loading: Option<mpsc::Receiver<Decoded>>,
    making: Option<mpsc::Receiver<Made>>,
    pub report: Vec<String>,
}

impl Default for OwnUi {
    fn default() -> Self {
        let plan = Plan::new(Kind::Percussion);
        OwnUi {
            track: None,
            name: TextEdit::new(&plan.name).with_max_len(32),
            zones: TextEdit::new(&plan.zones.join(", ")).with_max_len(120),
            plan,
            session: None,
            known: HashSet::new(),
            waiting: false,
            loading: None,
            making: None,
            report: Vec::new(),
        }
    }
}

/// The take files of `track`'s audio clips.
fn takes_of(st: &EngineState, track: u32) -> Vec<String> {
    let Some(t) = st.project.track(track) else {
        return Vec::new();
    };
    let mut v = Vec::new();
    for c in &t.clips {
        if let crate::model::ClipData::Audio { takes, .. } = &c.data {
            v.extend(takes.iter().map(|k| k.file.clone()));
        }
    }
    v
}

impl OwnUi {
    /// Something runs in the background (the frame polls meanwhile).
    pub fn busy(&self) -> bool {
        self.waiting || self.loading.is_some() || self.making.is_some()
    }

    /// The name and zones as typed.
    fn sync_fields(&mut self) {
        let n = self.name.text().trim().to_string();
        if !n.is_empty() {
            self.plan.name = n.clone();
            if let Some(s) = self.session.as_mut() {
                s.plan.name = n;
            }
        }
        if !self.locked() {
            let z: Vec<String> = self
                .zones
                .text()
                .split(',')
                .map(|z| z.trim().to_uppercase())
                .filter(|z| !z.is_empty())
                .take(24)
                .collect();
            if !z.is_empty() {
                self.plan.zones = z;
            }
        }
    }

    /// The grid has takes: its shape is set.
    pub fn locked(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.filled() > 0)
    }

    fn grid_plan(&self) -> Plan {
        self.session
            .as_ref()
            .map(|s| s.plan.clone())
            .unwrap_or_else(|| self.plan.clone())
    }

    /// A decoded take into the session: a pass of its own.
    pub fn take_in(&mut self, chans: Vec<Vec<f32>>, rate: u32) -> usize {
        let rate_f = rate as f32;
        if self
            .session
            .as_ref()
            .is_none_or(|s| s.frames() == 0 && s.rate != rate_f)
        {
            let mut s = Session::new(self.plan.clone(), rate_f);
            if let Some(old) = &self.session {
                s.next = old.next;
            }
            self.session = Some(s);
        }
        let Some(s) = self.session.as_mut() else {
            return 0;
        };
        let chans: Vec<Vec<f32>> = if (s.rate - rate_f).abs() > 0.5 {
            chans
                .iter()
                .map(|c| nirusample::resample::offline(c, rate, s.rate.round() as u32))
                .collect()
        } else {
            chans
        };
        let before = s.filled();
        s.start_pass();
        let refs: Vec<&[f32]> = chans.iter().take(2).map(|c| c.as_slice()).collect();
        for k in (0..refs[0].len()).step_by(4096) {
            let part: Vec<&[f32]> = refs
                .iter()
                .map(|c| &c[k..(k + 4096).min(c.len())])
                .collect();
            s.feed(&part);
        }
        s.end_pass();
        s.filled().saturating_sub(before)
    }

    /// The frame's poll: a finished take to analyse, a decoded take, a
    /// made pack. Returns what to do and whether to redraw.
    pub fn poll(&mut self, st: &EngineState) -> (bool, Vec<PanelOut>) {
        let mut out = Vec::new();
        let mut changed = false;
        if self.waiting && !st.status.recording {
            if let Some(track) = self.track {
                let new: Vec<String> = takes_of(st, track)
                    .into_iter()
                    .filter(|f| !self.known.contains(f))
                    .collect();
                if let Some(file) = new.last() {
                    self.waiting = false;
                    changed = true;
                    match crate::taketools::media_path(&st.dir, file) {
                        Some(path) => {
                            let (tx, rx) = mpsc::channel();
                            let _ = std::thread::Builder::new()
                                .name("nirudaw-ownsample".into())
                                .spawn(move || {
                                    let r = niruaudio::audiofile::decode(&path)
                                        .map_err(|e| e.to_string());
                                    let _ = tx.send(r);
                                });
                            self.loading = Some(rx);
                        }
                        None => self.report = vec!["The take's file is not there".into()],
                    }
                }
            }
        }
        if let Some(rx) = &self.loading {
            if let Ok(r) = rx.try_recv() {
                self.loading = None;
                changed = true;
                match r {
                    Ok((chans, rate)) if !chans.is_empty() => {
                        let n = self.take_in(chans, rate);
                        let s = self.session.as_ref();
                        let (f, all) = s.map(|s| (s.filled(), s.hits.len())).unwrap_or_default();
                        self.report = vec![format!(
                            "{n} hits taken from the take: {f} of {all} cells{}",
                            if f == all { ", MAKE PACK" } else { "" }
                        )];
                        out.push(PanelOut::Say(
                            format!("SAMPLE MY INSTRUMENT: {n} hits taken"),
                            false,
                        ));
                    }
                    Ok(_) => self.report = vec!["The take was empty".into()],
                    Err(e) => self.report = vec![format!("The take could not be read: {e}")],
                }
            }
        }
        if let Some(rx) = &self.making {
            if let Ok(r) = rx.try_recv() {
                self.making = None;
                changed = true;
                match r {
                    Ok((dir, name, lines)) => {
                        self.report = lines;
                        out.push(PanelOut::Send(ToEngine::PackTrack { dir, name }));
                    }
                    Err(e) => self.report = vec![format!("Not written: {e}")],
                }
            }
        }
        (changed, out)
    }

    /// MAKE PACK on a thread of its own.
    fn make(&mut self) {
        self.sync_fields();
        let Some(s) = self.session.as_ref() else {
            self.report = vec!["Record something first".into()];
            return;
        };
        if s.filled() == 0 || self.making.is_some() {
            return;
        }
        // The session stays here; the thread works on its own copy.
        let mut sess = Session::new(s.plan.clone(), s.rate);
        sess.audio = s.audio.clone();
        sess.hits = s.hits.clone();
        sess.onsets = s.onsets.clone();
        sess.pass_ends = s.pass_ends.clone();
        sess.plan.name = self.plan.name.clone();
        sess.plan.sort_layers = self.plan.sort_layers;
        sess.plan.denoise = self.plan.denoise;
        sess.plan.sustains = self.plan.sustains;
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("nirudaw-ownpack".into())
            .spawn(move || {
                let _ = tx.send(make_pack(&sess));
            });
        self.making = Some(rx);
        self.report = vec!["Making the pack ...".into()];
    }
}

/// Process, write and keep a session (off the UI thread).
pub fn make_pack(s: &Session) -> Made {
    let home = nirusample::multi::home::home();
    make_pack_in(s, &home, keep::dir_for(&s.plan.name))
}

/// `make_pack` into the instrument home `home`, the session kept in
/// `keep_dir` (None: not kept).
pub fn make_pack_in(s: &Session, home: &std::path::Path, keep_dir: Option<PathBuf>) -> Made {
    let job = nirusample::audio::Job::new();
    let (smp, rep) = process::process(s, &job);
    let dir = write::target_dir(&s.plan, home);
    let w = write::write_pack(
        &s.plan,
        &smp,
        &dir,
        "Own recording (NIRUDAW, SAMPLE MY INSTRUMENT)",
    )?;
    if let Some(k) = keep_dir {
        let _ = keep::save(s, &k);
    }
    let mut lines = vec![
        format!(
            "{} samples, {}, noise floor {:.0} dB, gain {:+.1} dB{}",
            w.files.len(),
            if w.stereo { "stereo" } else { "mono" },
            rep.noise_floor_db,
            rep.gain_db,
            if rep.denoised { ", denoised" } else { "" }
        ),
        format!(
            "Written: {}",
            niruaudio::preset::portable_path(&w.dir.to_string_lossy())
        ),
    ];
    lines.extend(rep.notes);
    lines.extend(
        write::check_pack(&w.dir)
            .into_iter()
            .map(|b| format!("Check: {b}")),
    );
    Ok((w.dir, s.plan.name.clone(), lines))
}

fn step_u8(v: u8, d: i32, lo: u8, hi: u8) -> u8 {
    (v as i32 + d).clamp(lo as i32, hi as i32) as u8
}

impl Panels {
    /// The SAMPLE MY INSTRUMENT panel for audio track `track`.
    pub(super) fn draw_own(
        &mut self,
        c: &mut Canvas,
        b: R,
        track: u32,
        st: &EngineState,
        ctx: &Ctx,
    ) {
        let pal = ctx.pal;
        if self.own.track != Some(track) {
            self.own.track = Some(track);
        }
        self.own.sync_fields();
        let mut y = b.y;
        let tname = ctx
            .project
            .track(track)
            .map(|t| w::track_name(t))
            .unwrap_or_else(|| "?".into());
        Self::section(
            c,
            b.x,
            y,
            pal,
            &format!("Sample your instrument on {tname}"),
        );
        y += 18.0;
        c.text(
            Face::Sans,
            9.5,
            b.x,
            y + 5.0,
            Align::Left,
            pal.label,
            1.0,
            "NAME",
        );
        self.field(
            c,
            R::new(b.x + 60.0, y, b.w - 60.0, 22.0),
            pal,
            Field::OwnName,
        );
        y += 30.0;
        let cur = Kind::ALL
            .iter()
            .position(|k| *k == self.own.plan.kind)
            .unwrap_or(0);
        let kw = (b.w - 8.0) / 3.0;
        for (k, kind) in Kind::ALL.iter().enumerate() {
            self.btn(
                c,
                R::new(b.x + k as f32 * (kw + 4.0), y, kw, 22.0),
                pal,
                kind.label(),
                cur == k,
                Hit::Own(OHit::Kind(k)),
            );
        }
        y += 30.0;
        let locked = self.own.locked();
        let row = |p: &mut Panels,
                   c: &mut Canvas,
                   y: f32,
                   label: &str,
                   val: String,
                   a: fn(i32) -> OHit| {
            c.text(
                Face::Sans,
                9.5,
                b.x,
                y + 5.0,
                Align::Left,
                pal.label,
                1.0,
                label,
            );
            c.text(
                Face::Sans,
                10.0,
                b.x + 190.0,
                y + 5.0,
                Align::Right,
                pal.text,
                1.0,
                &val,
            );
            p.btn(
                c,
                R::new(b.x + 200.0, y, 40.0, 20.0),
                pal,
                "-",
                false,
                Hit::Own(a(-1)),
            );
            p.btn(
                c,
                R::new(b.x + 246.0, y, 40.0, 20.0),
                pal,
                "+",
                false,
                Hit::Own(a(1)),
            );
        };
        let plan = self.own.plan.clone();
        if plan.kind == Kind::Percussion {
            c.text(
                Face::Sans,
                9.5,
                b.x,
                y + 5.0,
                Align::Left,
                pal.label,
                1.0,
                "ZONES",
            );
            self.field(
                c,
                R::new(b.x + 60.0, y, b.w - 60.0, 22.0),
                pal,
                Field::OwnZones,
            );
            y += 26.0;
            self.btn(
                c,
                R::new(b.x, y, 110.0, 20.0),
                pal,
                "ADD ZONE",
                false,
                Hit::Own(OHit::ZoneAdd),
            );
            self.btn(
                c,
                R::new(b.x + 116.0, y, 110.0, 20.0),
                pal,
                "REMOVE LAST",
                false,
                Hit::Own(OHit::ZoneDel),
            );
            y += 26.0;
        } else {
            row(self, c, y, "LOWEST NOTE", own::note_name(plan.lo), OHit::Lo);
            row(
                self,
                c,
                y + 24.0,
                "HIGHEST NOTE",
                own::note_name(plan.hi),
                OHit::Hi,
            );
            row(
                self,
                c,
                y + 48.0,
                "EVERY (SEMITONES)",
                format!("{}", plan.step),
                OHit::Step,
            );
            y += 74.0;
        }
        row(
            self,
            c,
            y,
            "VELOCITY LAYERS",
            format!("{}", plan.layers()),
            OHit::Layers,
        );
        row(
            self,
            c,
            y + 24.0,
            "ROUND ROBINS",
            format!("{}", plan.rrs()),
            OHit::Rrs,
        );
        y += 52.0;
        let tw = (b.w - 8.0) / 3.0;
        if plan.kind == Kind::Pitched {
            self.btn(
                c,
                R::new(b.x, y, tw, 20.0),
                pal,
                "SUSTAINS",
                plan.sustains,
                Hit::Own(OHit::Sustains),
            );
        }
        self.btn(
            c,
            R::new(b.x + tw + 4.0, y, tw, 20.0),
            pal,
            "SORT BY LEVEL",
            plan.sort_layers,
            Hit::Own(OHit::Sort),
        );
        self.btn(
            c,
            R::new(b.x + 2.0 * (tw + 4.0), y, tw, 20.0),
            pal,
            "DENOISE",
            plan.denoise,
            Hit::Own(OHit::Denoise),
        );
        y += 30.0;
        if locked {
            c.text(
                Face::Sans,
                8.5,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "The grid is set while it has takes (NEW starts over).",
            );
            y += 14.0;
        }
        // What to play next.
        Self::section(c, b.x, y, pal, "Record");
        y += 18.0;
        let gp = self.own.grid_plan();
        let cells = gp.cells();
        let recording = st.status.recording;
        let prompt = match &self.own.session {
            _ if recording && self.own.waiting => {
                let from = self.own.session.as_ref().and_then(|s| s.next).unwrap_or(0);
                let next: Vec<String> = cells
                    .iter()
                    .skip(from)
                    .take(3)
                    .map(|c| gp.ask(*c))
                    .collect();
                format!("RECORDING: {} ...", next.join(", then "))
            }
            Some(s) if s.done() => {
                "Every cell is recorded: MAKE PACK (or pick a cell and REDO)".into()
            }
            Some(s) => s
                .next
                .and_then(|i| cells.get(i))
                .map(|c| format!("NEXT: {}", gp.ask(*c)))
                .unwrap_or_default(),
            None => cells
                .first()
                .map(|c| format!("NEXT: {}", gp.ask(*c)))
                .unwrap_or_default(),
        };
        c.text(
            Face::Sans,
            11.0,
            b.x,
            y + 4.0,
            Align::Left,
            pal.text,
            1.0,
            &prompt.to_uppercase(),
        );
        y += 22.0;
        let rec_label = if recording && self.own.waiting {
            "STOP"
        } else {
            "RECORD"
        };
        self.btn(
            c,
            R::new(b.x, y, 120.0, 30.0),
            pal,
            rec_label,
            recording && self.own.waiting,
            Hit::Own(OHit::Record),
        );
        self.btn(
            c,
            R::new(b.x + 126.0, y, 70.0, 30.0),
            pal,
            "REDO",
            false,
            Hit::Own(OHit::Redo),
        );
        self.btn(
            c,
            R::new(b.x + 202.0, y, 70.0, 30.0),
            pal,
            "NEW",
            false,
            Hit::Own(OHit::New),
        );
        let (f, all) = self
            .own
            .session
            .as_ref()
            .map(|s| (s.filled(), s.hits.len()))
            .unwrap_or((0, cells.len()));
        c.text(
            Face::Sans,
            10.0,
            b.right(),
            y + 9.0,
            Align::Right,
            pal.label,
            1.0,
            &format!("{f} OF {all}"),
        );
        y += 38.0;
        // The grid.
        let rows = gp.rows();
        let per = (gp.layers() as usize * gp.rrs() as usize).max(1);
        let label_w = 70.0;
        let cw = ((b.w - label_w) / per as f32).clamp(5.0, 22.0);
        let room = (b.bottom() - 110.0 - y).max(40.0);
        let rh = (room / rows.len().max(1) as f32).clamp(8.0, 16.0);
        let fit = ((room / rh).floor() as usize).max(1);
        let hits: Vec<bool> = self
            .own
            .session
            .as_ref()
            .map(|s| s.hits.iter().map(Option::is_some).collect())
            .unwrap_or_else(|| vec![false; cells.len()]);
        let next = self.own.session.as_ref().and_then(|s| s.next).or(Some(0));
        for (k, r) in rows.iter().enumerate().take(fit) {
            let ry = y + k as f32 * rh;
            c.text(
                Face::Sans,
                8.5,
                b.x,
                ry + rh * 0.5 - 5.0,
                Align::Left,
                pal.label,
                1.0,
                &r.label,
            );
            for j in 0..per {
                let i = k * per + j;
                let gap = (j / gp.rrs() as usize) as f32 * 3.0;
                let cr = R::new(b.x + label_w + j as f32 * cw + gap, ry, cw - 2.0, rh - 2.0);
                let on = hits.get(i).copied().unwrap_or(false);
                c.rect(cr, pal.accent, if on { 0.85 } else { 0.15 });
                if next == Some(i) {
                    c.rrect_stroke(cr, 1.0, pal.text, 1.0, 1.5);
                }
                self.hit(cr, Hit::Own(OHit::Cell(i)));
            }
        }
        if rows.len() > fit {
            c.text(
                Face::Sans,
                8.0,
                b.x,
                y + fit as f32 * rh + 2.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("+ {} more rows", rows.len() - fit),
            );
        }
        // The pack.
        let py = b.bottom() - 100.0;
        Self::section(c, b.x, py, pal, "Pack");
        let busy = self.own.making.is_some();
        self.btn(
            c,
            R::new(b.x, py + 18.0, 140.0, 28.0),
            pal,
            if busy { "MAKING..." } else { "MAKE PACK" },
            false,
            Hit::Own(OHit::Make),
        );
        let mut ly = py + 52.0;
        let lines: Vec<String> = if self.own.report.is_empty() {
            vec![
                "A NIRU-INST pack in the instrument home, and a NIRUSAMPLE track that plays it."
                    .into(),
                "The raw recording stays on this machine.".into(),
            ]
        } else {
            self.own.report.clone()
        };
        for l in lines.iter().take(3) {
            c.text(Face::Sans, 9.0, b.x, ly, Align::Left, pal.text, 0.9, l);
            ly += 13.0;
        }
    }

    /// A button of the panel. True when it was one.
    pub(super) fn own_hit(&mut self, h: &Hit, st: &EngineState, out: &mut Vec<PanelOut>) -> bool {
        let Hit::Own(oh) = h else {
            return false;
        };
        let o = &mut self.own;
        o.sync_fields();
        let locked = o.locked() || o.waiting;
        match oh.clone() {
            OHit::Kind(k) if !locked => {
                let kind = Kind::ALL[k.min(2)];
                if o.plan.kind != kind {
                    let (name, zones) = (o.plan.name.clone(), o.plan.zones.clone());
                    o.plan = Plan::new(kind);
                    o.plan.name = name;
                    o.plan.zones = zones;
                    o.session = None;
                }
            }
            OHit::ZoneAdd if !locked => {
                let next = own::PERC_ZONES
                    .iter()
                    .find(|z| !o.plan.zones.iter().any(|x| x == *z))
                    .map(|z| z.to_string())
                    .unwrap_or_else(|| format!("ZONE {}", o.plan.zones.len() + 1));
                o.plan.zones.push(next);
                let t = o.plan.zones.join(", ");
                o.zones.set_text(&t);
                o.session = None;
            }
            OHit::ZoneDel if !locked => {
                if o.plan.zones.len() > 1 {
                    o.plan.zones.pop();
                }
                let t = o.plan.zones.join(", ");
                o.zones.set_text(&t);
                o.session = None;
            }
            OHit::Lo(d) if !locked => o.plan.lo = step_u8(o.plan.lo, d, 0, o.plan.hi),
            OHit::Hi(d) if !locked => o.plan.hi = step_u8(o.plan.hi, d, o.plan.lo, 127),
            OHit::Step(d) if !locked => o.plan.step = step_u8(o.plan.step, d, 1, 12),
            OHit::Layers(d) if !locked => {
                o.plan.layers = step_u8(o.plan.layers(), d, 1, own::MAX_LAYERS)
            }
            OHit::Rrs(d) if !locked => o.plan.rrs = step_u8(o.plan.rrs(), d, 1, own::MAX_RRS),
            OHit::Sustains => o.plan.sustains = !o.plan.sustains,
            OHit::Sort => o.plan.sort_layers = !o.plan.sort_layers,
            OHit::Denoise => o.plan.denoise = !o.plan.denoise,
            OHit::Record => {
                let Some(track) = o.track else { return true };
                if o.waiting && st.status.recording {
                    out.push(PanelOut::Send(ToEngine::Transport {
                        cmd: TransportCmd::Stop,
                    }));
                } else if !st.status.recording {
                    if o.session.as_ref().is_some_and(|s| s.done()) {
                        o.report =
                            vec!["Every cell is recorded: pick one and REDO, or MAKE PACK".into()];
                        return true;
                    }
                    o.known = takes_of(st, track).into_iter().collect();
                    o.waiting = true;
                    let armed = st.project.track(track).is_some_and(|t| t.arm);
                    if !armed {
                        out.push(PanelOut::Op(crate::ops::Op::SetTrack {
                            id: track,
                            field: crate::ops::TrackField::Arm(true),
                        }));
                    }
                    out.push(PanelOut::Send(ToEngine::Transport {
                        cmd: TransportCmd::Record,
                    }));
                    o.report = vec!["Recording: play the cells in order, then STOP".into()];
                }
            }
            OHit::Redo => {
                if let Some(s) = o.session.as_mut() {
                    if let Some(i) = s.next {
                        s.redo(i);
                    }
                }
            }
            // NEW also drops a recording that never started.
            OHit::New if !st.status.recording => {
                o.session = None;
                o.waiting = false;
                o.report.clear();
            }
            OHit::Make => o.make(),
            OHit::Cell(i) => {
                if let Some(s) = o.session.as_mut() {
                    s.select(i);
                } else {
                    let mut s = Session::new(o.plan.clone(), 48_000.0);
                    s.select(i);
                    o.session = Some(s);
                }
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests;
    use niruaudio::gui::canvas::Fonts;

    /// A decaying noise burst every `gap` seconds, louder with `amps`.
    fn hits(rate: f32, amps: &[f32], gap: f32) -> Vec<f32> {
        let n = ((amps.len() as f32 + 1.0) * gap * rate) as usize;
        let mut v = vec![0.0f32; n];
        let mut seed = 7u32;
        for (k, a) in amps.iter().enumerate() {
            let at = ((k as f32 + 0.5) * gap * rate) as usize;
            for i in 0..(0.3 * rate) as usize {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let r = (seed >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
                let env = (-(i as f32) / (0.05 * rate)).exp();
                if let Some(x) = v.get_mut(at + i) {
                    *x = a * env * (0.6 * r + 0.4 * (i as f32 * 0.03).sin());
                }
            }
        }
        v
    }

    fn small_plan(o: &mut OwnUi) {
        o.plan.zones = vec!["CENTER".into(), "EDGE".into()];
        o.plan.layers = 2;
        o.plan.rrs = 2;
        o.zones.set_text("CENTER, EDGE");
        o.name.set_text("TEST DRUM");
    }

    #[test]
    fn record_arms_the_track_and_a_take_fills_the_grid_and_makes_a_pack() {
        let d = edit_tests::tmpdir("ownsample-panel");
        let fx = edit_tests::demo(&d);
        let track = fx.p.tracks[0].id;
        let st = EngineState {
            project: fx.p.clone(),
            ..Default::default()
        };
        let mut p = Panels::new();
        p.show(PanelKind::OwnSample { track }, false);
        small_plan(&mut p.own);
        p.own.track = Some(track);
        // RECORD: arms (the demo track is not armed) and records.
        let mut out = Vec::new();
        assert!(p.own_hit(&Hit::Own(OHit::Record), &st, &mut out));
        assert!(out.iter().any(|o| matches!(
            o,
            PanelOut::Op(crate::ops::Op::SetTrack {
                field: crate::ops::TrackField::Arm(true),
                ..
            })
        )));
        assert!(out.iter().any(|o| matches!(
            o,
            PanelOut::Send(ToEngine::Transport {
                cmd: TransportCmd::Record
            })
        )));
        assert!(p.own.waiting);
        // The take, as the engine would have written it: 8 hits, the
        // zones' soft and loud layers twice each.
        let rate = 48_000.0;
        let amps = [0.2, 0.2, 0.8, 0.8, 0.2, 0.2, 0.8, 0.8];
        p.own.waiting = false;
        let n = p.own.take_in(vec![hits(rate, &amps, 0.6)], 48_000);
        assert_eq!(n, 8);
        let s = p.own.session.as_ref().unwrap();
        assert!(s.done());
        // The grid is set now.
        assert!(p.own.locked());
        let before = p.own.plan.zones.len();
        p.own_hit(&Hit::Own(OHit::ZoneAdd), &st, &mut Vec::new());
        assert_eq!(p.own.plan.zones.len(), before);
        // REDO on a cell empties it.
        p.own_hit(&Hit::Own(OHit::Cell(3)), &st, &mut Vec::new());
        p.own_hit(&Hit::Own(OHit::Redo), &st, &mut Vec::new());
        assert_eq!(p.own.session.as_ref().unwrap().filled(), 7);
        let n = p.own.take_in(vec![hits(rate, &[0.8], 0.6)], 48_000);
        assert_eq!(n, 1);
        // MAKE PACK (here into a home of the test's own).
        let home = d.join("instruments");
        let (dir, name, lines) =
            make_pack_in(p.own.session.as_ref().unwrap(), &home, None).unwrap();
        assert_eq!(name, "TEST DRUM");
        assert!(dir.starts_with(&home));
        assert!(!lines.iter().any(|l| l.starts_with("Check:")), "{lines:?}");
        let pack = nirusample::multi::pack::read(&dir).unwrap();
        assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
        assert_eq!(pack.arts[0].zones.len(), 8);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_panel_draws_each_kind_and_its_buttons_do_not_overlap() {
        let d = edit_tests::tmpdir("ownsample-draw");
        let fx = edit_tests::demo(&d);
        let track = fx.p.tracks[0].id;
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::OwnSample { track }, false);
        for k in 0..3 {
            p.own_hit(&Hit::Own(OHit::Kind(k)), &st, &mut Vec::new());
            let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let r = p.rect_at(R::new(0.0, 50.0, 1366.0, 690.0), 1.0);
            p.draw(&mut c, r, &st, &fx.ctx());
            drop(c);
            if let Some(out) = std::env::var_os("NIRUDAW_SHOTS") {
                let out = std::path::PathBuf::from(out);
                std::fs::create_dir_all(&out).unwrap();
                pm.save_png(out.join(format!("ownsample-panel-{k}.png")))
                    .unwrap();
            }
            assert!(p.hits.iter().any(|(_, h)| *h == Hit::Own(OHit::Record)));
            assert!(p.hits.iter().any(|(_, h)| *h == Hit::Own(OHit::Make)));
            assert!(p
                .hits
                .iter()
                .any(|(_, h)| matches!(h, Hit::Own(OHit::Cell(_)))));
            for (i, (a, ha)) in p.hits.iter().enumerate() {
                for (b, hb) in p.hits.iter().skip(i + 1) {
                    if ha != hb && b.contains(a.cx(), a.cy()) {
                        panic!("{hb:?} covers {ha:?} (kind {k})");
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
