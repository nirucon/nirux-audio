//! 1.11.0 quant2: QUANTIZE AUDIO's new rows and the timing check in its
//! dialog (`crate::quantize` does the work).
//!
//! - PRESET (one click: FIX THE WORST, TIGHTEN, HAND PERCUSSION, HUMAN,
//!   ON THE GRID and the user's own; CUSTOM once a value is changed by
//!   hand), REFERENCE (GRID, LOCAL GROOVE, TRACK) with FOLLOW (the track
//!   TRACK follows), ONLY OFF BY, GROOVE OVER and FLAM GUARD join the
//!   1.10 rows; the rows sit in two columns.
//! - Each hit's line in the preview is coloured by how far it is from its
//!   target with the current REFERENCE (green under 10 ms, yellow under
//!   20, amber under 30, red from 30), with the summary of the clip at
//!   the preview's top. REPORT (or `R`) shows the report per song (or
//!   part) instead of the wave; TIMING CHECK... in the clip menu opens the
//!   dialog with it.
//! - SAVE PRESET... asks for a name and keeps the settings as a preset of
//!   the user's (`quantize::save_preset`).
use super::*;
use crate::quantize::{self as qz, Reference};
use niruaudio::gui::textfield::{caret_on, draw_text_field, FieldState, TextEdit};

pub(super) const PRESET: &str = "PRESET";
pub(super) const SOURCE: &str = "SOURCE";
pub(super) const REFERENCE: &str = "REFERENCE";
pub(super) const FOLLOW: &str = "FOLLOW";
pub(super) const GRID: &str = "GRID";
pub(super) const STRENGTH: &str = "STRENGTH";
pub(super) const DEAD: &str = "ONLY OFF BY";
pub(super) const WINDOW: &str = "WINDOW";
pub(super) const SWING: &str = "SWING";
pub(super) const BARS: &str = "GROOVE OVER";
pub(super) const FLAM: &str = "FLAM GUARD";
pub(super) const SENS: &str = "SENSITIVITY";
pub(super) const XF: &str = "CROSSFADE";
pub(super) const GUIDE: &str = "GUIDE";

/// TRACK's reference hits on their way from the worker.
pub(super) type RefRx = mpsc::Receiver<Result<Vec<f64>, String>>;

/// The dialog's QUANTIZE AUDIO state.
#[derive(Default)]
pub(super) struct State {
    /// PRESET's presets (its names after CUSTOM).
    pub presets: Vec<qz::Preset>,
    /// The PRESET value the dialog set last (another one was picked).
    pub seen: usize,
    /// FOLLOW's tracks (as its names).
    pub tracks: Vec<u32>,
    /// Each hit's distance from its target (ms; `quantize::errors`).
    pub errors: Vec<Option<f64>>,
    /// TRACK's reference hits (samples), for the track read.
    pub refs: Option<(u32, Vec<f64>)>,
    pub ref_rx: Option<(u32, RefRx)>,
    pub ref_err: Option<String>,
    /// SAVE PRESET...'s name being typed.
    pub save: Option<TextEdit>,
    /// The report per song instead of the wave.
    pub report: bool,
    /// What APPLY sends (`quantize::apply_found`'s job).
    pub job: Option<qz::Job>,
    /// 1.12.1: a TIMING CHECK read quantized takes as they play (APPLY
    /// then says to use QUANTIZE AUDIO..., which reads the recordings).
    pub played: bool,
}

/// 1.12.1: APPLY in a TIMING CHECK of quantized takes.
pub(super) const PLAYED_APPLY: &str =
    "Timing check: this measured the quantized takes as they play; QUANTIZE AUDIO... quantizes again from the recordings";

/// The audio tracks FOLLOW offers.
fn follow_tracks(ctx: &Ctx) -> Vec<(u32, String)> {
    ctx.project
        .tracks
        .iter()
        .filter(|t| t.kind == crate::model::TrackKind::Audio)
        .map(|t| (t.id, t.name.clone()))
        .collect()
}

fn preset_names(list: &[qz::Preset]) -> Vec<String> {
    let mut v = vec!["CUSTOM".to_string()];
    v.extend(list.iter().map(|p| p.name.clone()));
    v
}

/// QUANTIZE AUDIO's rows (GUIDE is added when more tracks move).
pub(super) fn params(ctx: &Ctx) -> Vec<Param> {
    let g = crate::groove::GRIDS
        .iter()
        .position(|(_, b)| (b - ctx.ui.grid).abs() < 1e-6)
        .unwrap_or(2);
    let names: Vec<String> = follow_tracks(ctx).into_iter().map(|t| t.1).collect();
    let names = if names.is_empty() {
        vec!["NO AUDIO TRACK".to_string()]
    } else {
        names
    };
    vec![
        Param::named(PRESET, preset_names(&qz::all_presets())),
        // 1.10.0 quant: what is played (how it is found and moved).
        Param::choice(SOURCE, &crate::warp::SOURCES, 0),
        Param::choice(REFERENCE, &qz::REFERENCES, 0),
        Param::named(FOLLOW, names),
        Param::choice(GRID, &GRID_NAMES, g),
        Param::new(
            STRENGTH,
            "%",
            0.0,
            100.0,
            (ctx.ui.strength * 100.0).round().clamp(0.0, 100.0),
        ),
        Param::new(DEAD, "ms", 0.0, 60.0, 0.0).steps(1.0, 0.5, 0),
        Param::new(WINDOW, "%", 5.0, 100.0, 100.0),
        Param::new(SWING, "%", 0.0, 100.0, 0.0),
        Param::new(BARS, "bars", 1.0, 32.0, qz::GROOVE_BARS as f32).steps(1.0, 1.0, 0),
        Param::new(FLAM, "ms", 0.0, 120.0, qz::FLAM_MS as f32).steps(5.0, 1.0, 0),
        Param::new(SENS, "%", 0.0, 100.0, 50.0),
        Param::new(XF, "ms", 1.0, 20.0, 4.0).steps(1.0, 0.5, 1),
    ]
}

/// The colour of a hit `ms` off its target (None: no target).
pub(in crate::ui) fn grade_col(ms: Option<f64>, pal: &niruaudio::gui::theme::Palette) -> Rgb {
    match ms.map(qz::grade) {
        None => pal.label,
        Some(0) => Rgb(80, 200, 110),
        Some(1) => Rgb(215, 205, 70),
        Some(2) => Rgb(240, 160, 40),
        Some(_) => Rgb(235, 70, 60),
    }
}

impl Dialog {
    /// The row labelled `label`.
    pub(super) fn qi(&self, label: &str) -> Option<usize> {
        self.params.iter().position(|p| p.label == label)
    }

    pub(super) fn qv(&self, label: &str) -> f32 {
        self.qi(label).map(|i| self.params[i].value).unwrap_or(0.0)
    }

    pub(super) fn qset(&mut self, label: &str, v: f32) {
        if let Some(i) = self.qi(label) {
            self.params[i].set(v);
        }
    }

    /// QUANTIZE AUDIO's grid, strength, swing, window and crossfade.
    pub(super) fn quant(&self, ctx: &Ctx) -> crate::groove::Quant {
        qz::quant_from(
            self.qv(GRID),
            self.qv(STRENGTH),
            self.qv(SWING),
            self.qv(WINDOW),
            self.qv(XF),
            ctx.project.sample_rate,
        )
    }

    /// QUANTIZE AUDIO's SOURCE.
    pub(super) fn source(&self) -> crate::warp::Source {
        crate::warp::Source::of(self.qv(SOURCE).round().max(0.0) as usize)
    }

    pub(super) fn qopts(&self) -> qz::Opts {
        qz::Opts {
            reference: Reference::of(self.qv(REFERENCE).round().max(0.0) as usize),
            dead_ms: self.qv(DEAD) as f64,
            bars: self.qv(BARS) as f64,
            flam_ms: self.qv(FLAM) as f64,
        }
    }

    /// FOLLOW's track.
    fn follow(&self) -> Option<u32> {
        let i = self.qv(FOLLOW).round().max(0.0) as usize;
        self.q2.tracks.get(i).copied()
    }

    pub(super) fn qsettings(&self, ctx: &Ctx) -> qz::Settings {
        qz::Settings {
            source: self.source(),
            q: self.quant(ctx),
            opts: self.qopts(),
            sens: self.qv(SENS) / 100.0,
            ref_track: self.follow(),
        }
    }

    /// The settings as a preset (named `name`).
    fn as_preset(&self, name: &str) -> qz::Preset {
        let o = self.qopts();
        qz::Preset {
            name: name.into(),
            reference: o.reference,
            dead_ms: o.dead_ms,
            strength: self.qv(STRENGTH) as f64,
            window: self.qv(WINDOW) as f64,
            swing: self.qv(SWING) as f64,
            flam_ms: o.flam_ms,
            bars: o.bars,
        }
    }

    /// The opening: FOLLOW's tracks, the presets, PRESET on the one the
    /// settings match.
    pub(super) fn q2_open(&mut self, ctx: &Ctx, report: bool) {
        self.q2.tracks = follow_tracks(ctx).into_iter().map(|t| t.0).collect();
        self.q2.presets = qz::all_presets();
        self.q2.report = report;
        self.q2_match();
    }

    /// PRESET shows the preset the settings match, or CUSTOM.
    fn q2_match(&mut self) {
        let m = qz::matching(&self.q2.presets, &self.as_preset(""))
            .map(|i| i + 1)
            .unwrap_or(0);
        self.qset(PRESET, m as f32);
        self.q2.seen = m;
    }

    /// Before the preview: a PRESET picked sets its values; then PRESET
    /// shows what the settings match.
    pub(super) fn q2_presets(&mut self) {
        let i = self.qv(PRESET).round().max(0.0) as usize;
        if i != self.q2.seen && i > 0 {
            if let Some(p) = self.q2.presets.get(i - 1).cloned() {
                self.qset(REFERENCE, p.reference.index() as f32);
                self.qset(DEAD, p.dead_ms as f32);
                self.qset(STRENGTH, p.strength as f32);
                self.qset(WINDOW, p.window as f32);
                self.qset(SWING, p.swing as f32);
                self.qset(FLAM, p.flam_ms as f32);
                self.qset(BARS, p.bars as f32);
            }
        }
        self.q2_match();
    }

    /// TRACK: the reference's hits, read on a worker for the track
    /// FOLLOW names (the preview waits for them).
    fn q2_refs(&mut self, ctx: &Ctx) {
        if self.qopts().reference != Reference::Track {
            return;
        }
        let Some(id) = self.follow() else { return };
        if self.q2.refs.as_ref().is_some_and(|r| r.0 == id)
            || self.q2.ref_rx.as_ref().is_some_and(|r| r.0 == id)
        {
            return;
        }
        let Some((_, c)) = ctx.project.find_clip(self.clip) else {
            return;
        };
        let s0 = ctx.tm.beat_to_sample(c.start);
        let span = qz::ref_span(s0, self.range, ctx.project.sample_rate);
        let (dir, p) = (ctx.dir.to_path_buf(), ctx.project.clone());
        let (tx, rx) = mpsc::channel();
        self.q2.ref_err = None;
        if std::thread::Builder::new()
            .name("nirudaw-quant-ref".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    qz::ref_hits(&dir, &p, id, span)
                }))
                .unwrap_or_else(|_| Err("the reference could not be read".into()));
                let _ = tx.send(r);
            })
            .is_ok()
        {
            self.q2.ref_rx = Some((id, rx));
        }
    }

    /// Whether the reference is still being read.
    pub(super) fn q2_busy(&self) -> bool {
        self.q2.ref_rx.is_some()
    }

    /// The reference's hits, when they are in: true when they came.
    pub(super) fn q2_poll(&mut self, ctx: &Ctx) -> bool {
        let Some((id, rx)) = &self.q2.ref_rx else {
            return false;
        };
        let id = *id;
        match rx.try_recv() {
            Ok(r) => {
                self.q2.ref_rx = None;
                match r {
                    Ok(v) => self.q2.refs = Some((id, v)),
                    Err(e) => self.q2.ref_err = Some(e),
                }
                self.update(ctx);
                true
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.q2.ref_rx = None;
                true
            }
        }
    }

    /// The preview: the hits found as the SOURCE plays (`warp`, kept for
    /// a SOURCE and SENSITIVITY), their moves and timing as APPLY and the
    /// command make them (`quantize::apply_found`).
    pub(super) fn q2_preview(&mut self, ctx: &Ctx) -> Preview {
        self.q2_presets();
        self.q2_refs(ctx);
        let src = (self.qv(SOURCE).round().max(0.0) as usize).min(crate::warp::SOURCES.len() - 1);
        let sens = self.qv(SENS);
        let key = (src, (sens * 10.0).round().max(0.0) as u32);
        let Some(d) = self.data.as_ref() else {
            return Preview::None;
        };
        let rate = d.feats.first().map(|f| f.rate).unwrap_or(48_000);
        let hits = match &self.qhits {
            Some((k, h)) if *k == key => h.clone(),
            _ => {
                let h =
                    crate::warp::detect(&d.mono, rate, crate::warp::Source::of(src), sens / 100.0);
                self.qhits = Some((key, h.clone()));
                h
            }
        };
        let Some((_, c)) = ctx.project.find_clip(self.clip) else {
            return Preview::None;
        };
        let s0 = ctx.tm.beat_to_sample(c.start);
        let s = self.qsettings(ctx);
        let refs: Vec<f64> = match (&self.q2.refs, s.ref_track) {
            (Some((id, v)), Some(t)) if *id == t => v.clone(),
            _ => Vec::new(),
        };
        let clips: Vec<(u32, (String, u64), String)> = self
            .qclips
            .iter()
            .zip(&self.qfiles)
            .map(|(id, f)| (*id, f.clone(), String::new()))
            .collect();
        let d = self.data.as_ref().unwrap();
        let run = qz::apply_found(
            c, &clips, self.guide, self.range, &d.mono, &hits, rate, s0, ctx.tm, &s, &refs,
        );
        self.q2.errors = run.errors;
        self.q2.job = Some(run.job);
        Preview::Quant {
            attacks: run.attacks,
            moves: run.moves,
        }
    }

    /// APPLY can go: Err why not (TRACK still reading its reference).
    pub(super) fn q2_ready(&self) -> Result<(), String> {
        if self.qopts().reference != Reference::Track {
            return Ok(());
        }
        match (self.follow(), &self.q2.refs) {
            (None, _) => Err("Quantize audio: FOLLOW which track?".into()),
            (Some(t), Some((id, _))) if *id == t => Ok(()),
            _ => Err(self
                .q2
                .ref_err
                .clone()
                .unwrap_or("Quantize audio: still reading the track to follow".into())),
        }
    }

    /// The timing check's summary of the hits in the range.
    pub(super) fn q2_stats(&self) -> qz::Stats {
        qz::Stats::of(self.q2.errors.iter().flatten().copied().collect::<Vec<_>>())
    }

    /// The report's rows: the songs (or parts) of the range.
    pub(super) fn q2_rows(&self, ctx: &Ctx) -> Vec<(String, qz::Stats)> {
        let (Some((_, c)), Preview::Quant { attacks, .. }) =
            (ctx.project.find_clip(self.clip), &self.preview)
        else {
            return Vec::new();
        };
        let s0 = ctx.tm.beat_to_sample(c.start);
        let beat = |f: u64| ctx.tm.sample_to_beat(s0 + f as f64);
        let (a, b) = (beat(self.range.0), beat(self.range.1));
        qz::sections(ctx.project, a, b)
            .into_iter()
            .map(|s| {
                let e: Vec<f64> = attacks
                    .iter()
                    .zip(&self.q2.errors)
                    .filter_map(|(f, e)| {
                        let x = beat(*f);
                        (x >= s.start && x < s.end).then_some(*e).flatten()
                    })
                    .collect();
                (s.name, qz::Stats::of(e))
            })
            .collect()
    }

    /// The report in the preview's place.
    pub(super) fn q2_draw_report(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        // Over the wave (the table is what counts here).
        c.rrect(pr, 3.0, pal.inset, 0.95);
        let rows = self.q2_rows(ctx);
        let cols = [0.0f32, 0.40, 0.52, 0.64, 0.76, 0.88];
        let heads = ["SONG", "HITS", "P50", "P90", "> 20 MS", "> 30 MS"];
        let x0 = pr.x + 10.0;
        let w = pr.w - 20.0;
        let mut y = pr.y + 8.0;
        for (h, f) in heads.iter().zip(cols) {
            w::text_in(
                c,
                R::new(x0 + f * w, y, w * 0.12, 14.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                h,
            );
        }
        y += 18.0;
        let lines = (((pr.bottom() - y - 4.0) / 16.0).floor().max(1.0)) as usize;
        for (k, (name, s)) in rows.iter().enumerate() {
            if k >= lines {
                w::text_in(
                    c,
                    R::new(x0, y, w, 14.0),
                    Face::Sans,
                    8.5,
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!(
                        "AND {} MORE (nirudaw timing prints them all)",
                        rows.len() - k
                    ),
                );
                break;
            }
            let cells = [
                name.clone(),
                s.hits.to_string(),
                format!("{:.1} MS", s.p50),
                format!("{:.1} MS", s.p90),
                format!("{:.0} %", s.over20 * 100.0),
                format!("{:.0} %", s.over30 * 100.0),
            ];
            for (i, (t, f)) in cells.iter().zip(cols).enumerate() {
                // p50 and p90 with a dot in the timing check's colour.
                let dot = match i {
                    2 => Some(s.p50),
                    3 => Some(s.p90),
                    _ => None,
                };
                let mut tx = x0 + f * w;
                if let Some(ms) = dot {
                    c.circle(tx + 4.0, y + 7.0, 4.0, grade_col(Some(ms), pal), 1.0);
                    tx += 12.0;
                }
                let cw = if i == 0 { w * 0.38 } else { w * 0.12 };
                w::text_in(
                    c,
                    R::new(tx, y, cw, 14.0),
                    Face::Sans,
                    9.5,
                    Align::Left,
                    pal.text,
                    1.0,
                    t,
                );
            }
            y += 16.0;
        }
    }

    /// The timing summary at the preview's top.
    pub(super) fn q2_draw_stats(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let o = self.qopts();
        let what = match o.reference {
            Reference::Track if self.q2_busy() => {
                "TIMING AGAINST THE TRACK: READING IT ...".to_string()
            }
            r => format!(
                "TIMING ({}): {}",
                qz::REFERENCES[r.index()],
                self.q2_stats().line()
            ),
        };
        let r = R::new(pr.x + 6.0, pr.y + 3.0, pr.w - 12.0, 12.0);
        c.rrect(
            R::new(
                r.x - 2.0,
                r.y - 1.0,
                (what.len() as f32 * 5.2 + 8.0).min(r.w),
                14.0,
            ),
            2.0,
            pal.inset,
            0.8,
        );
        w::text_in(c, r, Face::Sans, 8.0, Align::Left, pal.text, 0.95, &what);
    }

    /// SAVE PRESET...: the name field is open.
    pub(super) fn q2_saving(&self) -> bool {
        self.q2.save.is_some()
    }

    pub(super) fn q2_save_start(&mut self) {
        self.q2.save = Some(TextEdit::new("").with_max_len(24));
    }

    /// A key while the name is typed (all keys go to it).
    pub(super) fn q2_save_key(&mut self, k: &KeyEvent) {
        let Some(e) = &mut self.q2.save else { return };
        match k.key {
            Some(Key::Escape) => self.q2.save = None,
            Some(Key::Enter) => {
                let name = qz::clean_name(e.text());
                let p = self.as_preset(&name);
                match qz::save_preset(&p) {
                    Ok(()) => {
                        self.q2.save = None;
                        self.q2.presets = qz::all_presets();
                        if let Some(i) = self.qi(PRESET) {
                            let v = self.params[i].value;
                            self.params[i] = Param::named(PRESET, preset_names(&self.q2.presets));
                            self.params[i].set(v);
                        }
                        self.q2_match();
                        self.sends.push(Action::Say(format!(
                            "Quantize audio: the preset {name} is kept (PRESET has it from now on)"
                        )));
                    }
                    Err(err) => self
                        .sends
                        .push(Action::Say(format!("Quantize audio: {err}"))),
                }
            }
            Some(Key::Backspace) => {
                e.backspace(k.ctrl);
            }
            Some(Key::Delete) => {
                e.delete(k.ctrl);
            }
            Some(Key::Left) => e.left(k.ctrl, k.shift),
            Some(Key::Right) => e.right(k.ctrl, k.shift),
            Some(Key::Home) => e.home(k.shift),
            Some(Key::End) => e.end(k.shift),
            _ => {
                if let Some(t) = k.paste.as_deref().or(k.text.as_deref()) {
                    if !k.ctrl && !t.chars().any(char::is_control) {
                        e.insert(t);
                    }
                }
            }
        }
    }

    /// The name field over the summary line.
    pub(super) fn q2_draw_save(&self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let Some(e) = &self.q2.save else { return };
        let pal = ctx.pal;
        c.rrect(r.grow(2.0), 3.0, pal.chassis_hi, 1.0);
        let lw = 140.0;
        w::text_in(
            c,
            R::new(r.x, r.y, lw, r.h),
            Face::Sans,
            9.5,
            Align::Left,
            pal.text,
            1.0,
            "NAME OF THE PRESET:",
        );
        let f = R::new(r.x + lw, r.y, (r.w - lw - 200.0).max(120.0), r.h);
        draw_text_field(c, f, Some(e), "", true, caret_on(), FieldState::Normal, pal);
        w::text_in(
            c,
            R::new(f.right() + 8.0, r.y, 192.0, r.h),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            1.0,
            "RETURN KEEPS IT · ESC DOES NOT",
        );
    }
}
