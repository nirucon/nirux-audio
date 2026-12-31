//! The note menu in Edit (a right click on notes or on empty space in
//! the piano roll): clipboard, selection, timing, pitch, velocity,
//! chords and generation, each one undo step. A child of the Edit view
//! (it works on the view's selection and clipboard).
use super::super::menu::{Menu, Out, Row};
use super::super::view::{Action, Ctx, UiChange};
use super::{add_notes, EditView};
use crate::midiedit;
use crate::model::{ClipData, Note};

/// A chord built on each selected note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    Major,
    Minor,
    Sus2,
    Sus4,
    Seventh,
    Maj7,
    Min7,
    Power,
    Octave,
    /// A triad of the Edit view's scale.
    InScale,
}

impl Chord {
    const ALL: [Chord; 10] = [
        Chord::Major,
        Chord::Minor,
        Chord::Sus2,
        Chord::Sus4,
        Chord::Seventh,
        Chord::Maj7,
        Chord::Min7,
        Chord::Power,
        Chord::Octave,
        Chord::InScale,
    ];

    fn name(self) -> &'static str {
        match self {
            Chord::Major => "MAJOR",
            Chord::Minor => "MINOR",
            Chord::Sus2 => "SUS2",
            Chord::Sus4 => "SUS4",
            Chord::Seventh => "7TH",
            Chord::Maj7 => "MAJ7",
            Chord::Min7 => "MIN7",
            Chord::Power => "POWER (5TH)",
            Chord::Octave => "OCTAVE",
            Chord::InScale => "TRIAD IN THE SCALE",
        }
    }

    pub fn intervals(self) -> &'static [i32] {
        match self {
            Chord::Major => &[4, 7],
            Chord::Minor => &[3, 7],
            Chord::Sus2 => &[2, 7],
            Chord::Sus4 => &[5, 7],
            Chord::Seventh => &[4, 7, 10],
            Chord::Maj7 => &[4, 7, 11],
            Chord::Min7 => &[3, 7, 10],
            Chord::Power => &[7, 12],
            Chord::Octave => &[12],
            Chord::InScale => &[],
        }
    }
}

/// What a row of the note menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteAct {
    Cut,
    Copy,
    Paste,
    /// Paste at this beat (from the clip start).
    PasteHere(f64),
    Duplicate,
    Delete,
    SamePitch(u8),
    /// Select the notes starting in the bar from this beat (clip
    /// relative) for this long.
    InBar(f64, f64),
    SelectAll,
    Quantize(f32),
    Humanize,
    Legato,
    Transpose(i32),
    SnapScale,
    VelSet(u8),
    /// 1.9.0 edit: VELOCITY > SET...: type the velocity.
    VelAsk,
    VelScale(f32),
    VelRamp(bool),
    Split,
    Glue,
    Vary,
    Generate,
    Chord(Chord),
    /// Insert a bar at this beat (clip relative) for this long.
    InsertBar(f64, f64),
    /// The 1.4 tools (`edit_tools.rs`).
    Tool(super::tools::ToolAct),
    /// 1.12.0 bass: an articulation on the selected notes of a NIRUBASS
    /// track (keyswitch notes over them).
    Bass(crate::bass::Artic),
    // 1.16 drummer
    /// A row of the DRUMMER menu (`edit_drummer.rs`).
    Drummer(super::drummer::DrumAct),
}

// 1.12.0 bass
/// ARTICULATION on a NIRUBASS track: how the selected notes are played.
fn bass_rows(strings: usize) -> Vec<Row<NoteAct>> {
    use crate::bass::Artic;
    let mut rows: Vec<Row<NoteAct>> = Artic::MENU
        .iter()
        .map(|a| Row::item(a.name(), NoteAct::Bass(*a)))
        .collect();
    rows.push(Row::chips(
        "STRING",
        (0..strings.min(5) as u8)
            .map(|s| ((s + 1).to_string(), NoteAct::Bass(Artic::String(s))))
            .collect(),
        None,
    ));
    rows.push(Row::Sep);
    rows.push(Row::item("CLEAR", NoteAct::Bass(Artic::Clear)));
    rows
}

/// The VELOCITY rows (the note menu's submenu, and the menu a right
/// click in the velocity lane opens).
fn vel_rows() -> Vec<Row<NoteAct>> {
    vec![
        Row::chips(
            "SET",
            [32u8, 64, 96, 127]
                .iter()
                .map(|v| (v.to_string(), NoteAct::VelSet(*v)))
                .collect(),
            None,
        ),
        Row::item("SET...", NoteAct::VelAsk),
        Row::chips(
            "SCALE",
            [0.5f32, 0.8, 1.2, 1.5]
                .iter()
                .map(|v| (format!("{:.0}%", v * 100.0), NoteAct::VelScale(*v)))
                .collect(),
            None,
        ),
        Row::chips(
            "SPREAD",
            [
                ("COMPRESS", 0.5f32),
                ("LESS", 0.75),
                ("MORE", 1.25),
                ("EXPAND", 1.5),
            ]
            .iter()
            .map(|(n, f)| {
                (
                    n.to_string(),
                    NoteAct::Tool(super::tools::ToolAct::VelSpread(*f)),
                )
            })
            .collect(),
            None,
        ),
        Row::item("RAMP UP", NoteAct::VelRamp(true)),
        Row::item("RAMP DOWN", NoteAct::VelRamp(false)),
    ]
}

fn key(ctx: &Ctx, id: &str) -> String {
    let l = ctx.ui.keys.label(id);
    if l == "no key" {
        String::new()
    } else {
        l
    }
}

impl EditView {
    /// The note menu for a right click at (x, y) in the roll.
    pub(in crate::ui) fn open_note_menu(
        &mut self,
        x: f32,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(clip) = self.clip(ctx).cloned() else {
            return;
        };
        let on = self.hit_note(ctx, x, y).map(|(i, _)| i);
        if let Some(i) = on {
            if !self.sel.contains(&i) {
                self.sel = vec![i];
            }
        }
        let rel = self.snap(ctx, self.beat_at(x), true) - clip.start;
        let bar0 = ctx.tm.bar_start(ctx.tm.bar_of(clip.start + rel.max(0.0)).0);
        let bar_len = ctx.tm.bar_len(bar0);
        let rows = if on.is_some() && !self.sel.is_empty() {
            self.note_rows(on, bar0 - clip.start, bar_len, ctx)
        } else {
            vec![
                Row::when(
                    "PASTE HERE",
                    !self.clipboard.is_empty(),
                    NoteAct::PasteHere(rel.max(0.0)),
                ),
                Row::item("SELECT ALL", NoteAct::SelectAll).key("Ctrl+A"),
                Row::item(
                    "SELECT FROM HERE ON",
                    NoteAct::Tool(super::tools::ToolAct::SelAfter(Some(rel.max(0.0)))),
                ),
                Row::item("INSERT BAR", NoteAct::InsertBar(bar0 - clip.start, bar_len)),
                Row::Sep,
                Row::item("GENERATE", NoteAct::Generate).key(key(ctx, "generate")),
                Row::sub("VIEW", self.view_rows(ctx)),
            ]
        };
        self.note_menu = Some(Menu::open(rows, x + 2.0, y + 2.0, self.geo.r));
        out.push(Action::Redraw);
    }

    fn note_rows(&self, on: Option<usize>, bar: f64, bar_len: f64, ctx: &Ctx) -> Vec<Row<NoteAct>> {
        let pitch = on
            .and_then(|i| self.take(ctx).and_then(|t| t.notes.get(i)).map(|n| n.2))
            .unwrap_or(60);
        let scale = self.scale(ctx).is_some();
        let s = ctx.ui.strength;
        let q = [0.25f32, 0.5, 0.75, 1.0];
        let mut chords: Vec<Row<NoteAct>> = Chord::ALL
            .iter()
            .filter(|c| **c != Chord::InScale)
            .map(|c| Row::item(c.name(), NoteAct::Chord(*c)))
            .collect();
        chords.push(Row::Sep);
        chords.push(Row::when(
            Chord::InScale.name(),
            scale,
            NoteAct::Chord(Chord::InScale),
        ));
        let (tools, view) = self.tool_rows(pitch, ctx);
        let muted = self
            .take(ctx)
            .map(|t| {
                !self.sel.is_empty()
                    && self
                        .sel
                        .iter()
                        .all(|&i| t.notes.get(i).is_some_and(|n| n.muted()))
            })
            .unwrap_or(false);
        let pinned = self
            .take(ctx)
            .map(|t| {
                !self.sel.is_empty()
                    && self
                        .sel
                        .iter()
                        .all(|&i| t.notes.get(i).is_some_and(|n| n.pinned()))
            })
            .unwrap_or(false);
        let mut select = vec![Row::item("ALL IN THE BAR", NoteAct::InBar(bar, bar_len))];
        let mut rows = vec![
            Row::item("CUT", NoteAct::Cut).key("Ctrl+X"),
            Row::item("COPY", NoteAct::Copy).key("Ctrl+C"),
            Row::when("PASTE", !self.clipboard.is_empty(), NoteAct::Paste).key("Ctrl+V"),
            Row::item("DUPLICATE", NoteAct::Duplicate).key(key(ctx, "e_duplicate")),
            Row::item("DELETE", NoteAct::Delete).key(key(ctx, "e_delete")),
            Row::item(
                if muted { "UNMUTE" } else { "MUTE" },
                NoteAct::Tool(super::tools::ToolAct::Mute),
            )
            .key(key(ctx, "mute_notes")),
            // 1.16 feel
            Row::item(
                if pinned { "UNPIN (FEEL)" } else { "PIN (FEEL)" },
                NoteAct::Tool(super::tools::ToolAct::Pin),
            )
            .key(key(ctx, "pin_notes")),
            Row::Sep,
        ];
        // SELECT, LENGTH, TRANSFORM from the tools; "all in the bar"
        // joins SELECT.
        let mut tools = tools.into_iter();
        if let Some(Row::Sub { label, rows: sr }) = tools.next() {
            select.extend(sr);
            rows.push(Row::sub(label, select));
        }
        rows.push(Row::chips(
            "QUANTIZE  Q",
            q.iter()
                .map(|v| (format!("{:.0}%", v * 100.0), NoteAct::Quantize(*v)))
                .collect(),
            q.iter().position(|v| (v - s).abs() < 0.01),
        ));
        rows.push(Row::item("HUMANIZE", NoteAct::Humanize).key("H"));
        rows.push(Row::chips(
            "TRANSPOSE",
            [-12, -1, 1, 12]
                .iter()
                .map(|d| (format!("{d:+}"), NoteAct::Transpose(*d)))
                .collect(),
            None,
        ));
        rows.push(Row::when("SNAP TO SCALE", scale, NoteAct::SnapScale));
        rows.push(Row::sub("VELOCITY", vel_rows()));
        if let Some((cfg, _)) = self.track(ctx).and_then(|t| crate::bass::track_setup(t)) {
            rows.push(Row::sub("ARTICULATION", bass_rows(cfg.layout.strings)));
        }
        rows.extend(tools.filter(|r| !matches!(r, Row::Sep)));
        rows.push(Row::Sep);
        rows.push(Row::item("VARY", NoteAct::Vary));
        rows.push(Row::item("GENERATE", NoteAct::Generate).key(key(ctx, "generate")));
        rows.push(Row::sub("CHORD FROM NOTE", chords));
        rows.push(Row::sub("VIEW", view));
        rows
    }

    // 1.9.0 edit
    /// A right click in the velocity lane (the piano roll, HITS and ALL
    /// DRUMS): the VELOCITY rows for the selected notes.
    pub(super) fn open_vel_menu(&mut self, x: f32, y: f32, out: &mut Vec<Action>) {
        if self.sel.is_empty() {
            out.push(Action::Say(
                "Select notes first (Ctrl+drag in the velocity lane selects by time)".into(),
            ));
            return;
        }
        self.note_menu = Some(Menu::titled(
            "VELOCITY",
            vel_rows(),
            x + 2.0,
            y + 2.0,
            self.geo.r,
        ));
        out.push(Action::Redraw);
    }

    /// The note menu's rectangles while it is open.
    pub fn note_menu_rects(&self) -> Vec<niruaudio::gui::canvas::R> {
        self.note_menu
            .as_ref()
            .map(|m| m.rects())
            .unwrap_or_default()
    }

    /// What a click or key on the note menu did.
    pub(in crate::ui) fn note_menu_out(
        &mut self,
        o: Out<NoteAct>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        out.push(Action::Redraw);
        match o {
            Out::Keep => {}
            Out::Close => self.note_menu = None,
            Out::Pick(a) => {
                let at = self.note_menu.take().map(|m| m.rects()[0]);
                if a == NoteAct::VelAsk {
                    self.open_vel_entry(at, ctx, out);
                    return;
                }
                self.note_act(a, ctx, out);
            }
        }
    }

    fn note_act(&mut self, a: NoteAct, ctx: &Ctx, out: &mut Vec<Action>) {
        let n_sel = self.sel.len();
        match a {
            NoteAct::Cut | NoteAct::Copy => {
                if let Some(t) = self.take(ctx).cloned() {
                    let first = self
                        .sel
                        .iter()
                        .filter_map(|&i| t.notes.get(i).map(|n| n.0))
                        .fold(f64::MAX, f64::min);
                    self.clipboard = self
                        .sel
                        .iter()
                        .filter_map(|&i| t.notes.get(i).copied())
                        .map(|mut n| {
                            n.0 -= first;
                            n
                        })
                        .collect();
                    out.push(Action::Say(format!(
                        "{} notes copied",
                        self.clipboard.len()
                    )));
                }
                if a == NoteAct::Cut {
                    self.delete_selected(ctx, out);
                }
            }
            NoteAct::Paste => {
                let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                let at = self.snap(ctx, ctx.status.beat, false) - start;
                self.paste_at(at.max(0.0), ctx, out);
            }
            NoteAct::PasteHere(at) => self.paste_at(at, ctx, out),
            NoteAct::Duplicate => {
                self.duplicate(ctx, out);
            }
            NoteAct::Delete => self.delete_selected(ctx, out),
            NoteAct::SamePitch(k) => {
                if let Some(t) = self.take(ctx) {
                    self.sel = (0..t.notes.len()).filter(|&i| t.notes[i].2 == k).collect();
                }
                out.push(Action::Say(format!(
                    "{} notes on {}",
                    self.sel.len(),
                    super::key_name(k)
                )));
            }
            NoteAct::InBar(s, len) => {
                if let Some(t) = self.take(ctx) {
                    self.sel = (0..t.notes.len())
                        .filter(|&i| t.notes[i].0 >= s - 1e-9 && t.notes[i].0 < s + len - 1e-9)
                        .collect();
                }
            }
            NoteAct::SelectAll => {
                self.sel = (0..self.take(ctx).map(|t| t.notes.len()).unwrap_or(0)).collect();
            }
            NoteAct::Quantize(s) => {
                out.push(Action::Ui(UiChange::Strength(s)));
                self.quantize_at(s, ctx, out);
            }
            NoteAct::Humanize => {
                self.humanize(ctx, out);
            }
            NoteAct::Legato => {
                self.edit_take(ctx, out, |t, s| Some(midiedit::legato(t, s)), true);
            }
            NoteAct::Transpose(d) => {
                let sc = if ctx.ui.scale_lock && d.abs() < 12 {
                    self.scale(ctx)
                } else {
                    None
                };
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(midiedit::transpose(t, s, d, sc)),
                    false,
                );
            }
            NoteAct::SnapScale => {
                let sc = self.scale(ctx);
                if sc.is_none() {
                    out.push(Action::Say("Choose a scale first".into()));
                } else {
                    self.edit_take(
                        ctx,
                        out,
                        |t, s| Some(midiedit::transpose(t, s, 0, sc)),
                        true,
                    );
                }
            }
            NoteAct::VelSet(v) => {
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(midiedit::velocity_set(t, s, v)),
                    false,
                );
            }
            // Opened by `note_menu_out` (it needs the menu's place).
            NoteAct::VelAsk => {}
            NoteAct::VelScale(f) => {
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(midiedit::velocity_scale(t, s, f)),
                    false,
                );
            }
            NoteAct::VelRamp(up) => {
                let (a, b) = if up { (40, 120) } else { (120, 40) };
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(midiedit::velocity_ramp(t, s, a, b)),
                    false,
                );
            }
            NoteAct::Split => {
                let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                let at = ctx.status.beat - start;
                self.edit_take(ctx, out, |t, s| Some(midiedit::split_notes(t, s, at)), true);
            }
            NoteAct::Glue => {
                self.edit_take(ctx, out, |t, s| Some(midiedit::join_notes(t, s)), false);
            }
            NoteAct::Vary => {
                self.seed = self
                    .seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let (seed, sc) = (self.seed, self.scale(ctx));
                out.push(Action::Say(
                    "Vary: a few notes moved, velocities changed".into(),
                ));
                self.edit_take(ctx, out, |t, s| Some(midiedit::vary(t, s, seed, sc)), true);
            }
            NoteAct::Generate => {
                self.generate(ctx, out, false);
            }
            NoteAct::Chord(c) => {
                let sc = self.scale(ctx);
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(midiedit::chord_from(t, s, c.intervals(), sc)),
                    false,
                );
            }
            NoteAct::Tool(t) => self.tool_act(t, ctx, out),
            NoteAct::Drummer(d) => self.drummer_act(d, ctx, out),
            NoteAct::Bass(a) => {
                let mut done = None;
                self.edit_take(
                    ctx,
                    out,
                    |t, s| {
                        let r = crate::bass::articulate(t, s, a);
                        let sel = r.sel.clone();
                        done = Some(r);
                        Some(sel)
                    },
                    false,
                );
                if let Some(r) = done {
                    out.push(Action::Say(crate::bass::said(a, &r)));
                }
            }
            NoteAct::InsertBar(at, len) => {
                let Some(mut c) = self.clip(ctx).cloned() else {
                    return;
                };
                let sel = self.sel.clone();
                if let ClipData::Midi {
                    len: cl, looped, ..
                } = &mut c.data
                {
                    match looped {
                        Some(src) if at < *src => *src += len,
                        _ => {}
                    }
                    if at < *cl {
                        *cl += len;
                    }
                }
                if let Some(t) = c.midi_mut() {
                    self.sel = midiedit::insert_time(t, &sel, at, len);
                }
                self.commit(c, ctx, out);
                out.push(Action::Say("A bar inserted in the clip".into()));
            }
        }
        let _ = n_sel;
    }

    fn delete_selected(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let s = self.sel.clone();
        self.edit_take(
            ctx,
            out,
            |t, _| {
                let mut i = 0;
                t.notes.retain(|_| {
                    i += 1;
                    !s.contains(&(i - 1))
                });
                Some(Vec::new())
            },
            false,
        );
    }

    fn paste_at(&mut self, at: f64, ctx: &Ctx, out: &mut Vec<Action>) {
        if self.clipboard.is_empty() {
            return;
        }
        let notes: Vec<Note> = self
            .clipboard
            .iter()
            .map(|n| Note(n.0 + at, n.1, n.2, n.3, n.4))
            .collect();
        self.edit_take(ctx, out, |t, _| Some(add_notes(t, &notes)), false);
    }
}
