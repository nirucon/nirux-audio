//! 1.19 editx: the panels of the editing workflow: NOTES (the
//! project's, the selected track's and clip's notes, Ctrl+Alt+N),
//! MARKERS (markers, parts, songs and the good moments in time order:
//! jump, rename, colour, delete; Ctrl+Alt+M), Settings > TRACKS (COLOUR
//! RULES) and Settings > KEYS > ACTION CHAINS.
use super::*;
use crate::editx::{self, ColourRule};
use crate::ui::app::ExOut;
use crate::ui::chains::{self, Chain};

/// Settings > TRACKS.
pub(super) const TRACKS_TAB: u8 = 7;
/// Settings > KEYS > ACTION CHAINS (reached from KEYS).
pub(super) const CHAINS_TAB: u8 = 8;

/// A control of the 1.19 panels.
#[derive(Clone, Debug, PartialEq)]
pub enum XHit {
    NotesTab(u8),
    /// A click in the note: the line.
    NotesLine(usize),
    MarkGo(usize),
    MarkRename(usize),
    MarkColour(usize),
    MarkDelete(usize),
    /// The markers list moved.
    MarkScroll(i32),
    RuleField,
    RuleColour,
    RuleAdd,
    RuleDelete(usize),
    RulesNow,
    RulesReset,
    ChainsPage(bool),
    ChainNew,
    ChainSel(usize),
    ChainName,
    ChainDelete(usize),
    ChainCycle(usize),
    ChainKey(usize),
    ChainLearn(usize),
    ChainAddStep(usize),
    ChainStepDel(usize, usize),
    ChainTry(usize),
}

/// A row of MARKERS.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkRow {
    /// 0 a marker, 1 a part, 2 a song.
    pub kind: u8,
    pub id: u32,
    pub name: String,
    pub start: f64,
    pub end: Option<f64>,
    pub color: Option<u8>,
}

/// Markers, parts and songs in time order (a marker before a part at
/// the same beat).
pub fn mark_rows(p: &crate::model::Project) -> Vec<MarkRow> {
    let mut v: Vec<MarkRow> = p
        .markers
        .iter()
        .map(|m| MarkRow {
            kind: 0,
            id: m.id,
            name: m.name.clone(),
            start: m.beat,
            end: None,
            color: m.color.or(m
                .name
                .starts_with("GOOD ")
                .then_some(crate::control::GOOD_COLOR)),
        })
        .chain(p.parts.iter().map(|q| MarkRow {
            kind: 1,
            id: q.id,
            name: q.name.clone(),
            start: q.start,
            end: Some(q.end),
            color: Some(q.color),
        }))
        .chain(p.songs.iter().map(|s| MarkRow {
            kind: 2,
            id: s.id,
            name: s.name.clone(),
            start: s.start,
            end: Some(s.end),
            color: Some(s.color),
        }))
        .collect();
    v.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.kind.cmp(&b.kind)));
    v
}

/// The Op that gives row `r` a new name / colour / removes it.
fn mark_op(p: &crate::model::Project, r: &MarkRow, what: MarkEdit) -> Op {
    match r.kind {
        0 => {
            let mut markers = p.markers.clone();
            match what {
                MarkEdit::Delete => markers.retain(|m| m.id != r.id),
                MarkEdit::Name(n) => {
                    for m in markers.iter_mut().filter(|m| m.id == r.id) {
                        m.name = n.clone();
                    }
                }
                MarkEdit::Colour(c) => {
                    for m in markers.iter_mut().filter(|m| m.id == r.id) {
                        m.color = Some(c);
                    }
                }
            }
            Op::SetMarkers { markers }
        }
        1 => {
            let mut parts = p.parts.clone();
            match what {
                MarkEdit::Delete => parts.retain(|m| m.id != r.id),
                MarkEdit::Name(n) => {
                    for m in parts.iter_mut().filter(|m| m.id == r.id) {
                        m.name = n.clone();
                    }
                }
                MarkEdit::Colour(c) => {
                    for m in parts.iter_mut().filter(|m| m.id == r.id) {
                        m.color = c;
                    }
                }
            }
            Op::SetParts { parts }
        }
        _ => {
            let mut songs = p.songs.clone();
            match what {
                MarkEdit::Delete => songs.retain(|m| m.id != r.id),
                MarkEdit::Name(n) => {
                    for m in songs.iter_mut().filter(|m| m.id == r.id) {
                        m.name = n.clone();
                    }
                }
                MarkEdit::Colour(c) => {
                    for m in songs.iter_mut().filter(|m| m.id == r.id) {
                        m.color = c;
                    }
                }
            }
            Op::SetSongs { songs }
        }
    }
}

enum MarkEdit {
    Delete,
    Name(String),
    Colour(u8),
}

/// The 1.19 panels' state.
pub struct EdxUi {
    /// NOTES: the note's lines being typed, the line with the caret,
    /// whose note it is (tab, id) and the tab shown.
    lines: Vec<TextEdit>,
    row: usize,
    of: Option<(u8, u32)>,
    /// The texts sent that the engine may not have applied yet.
    pending: Vec<String>,
    pub(super) tab: u8,
    /// MARKERS: the row renamed (by kind and id) and its name typed.
    renaming: Option<(u8, u32)>,
    mark_name: TextEdit,
    /// COLOUR RULES: the words typed and the colour of the next rule.
    rule_words: TextEdit,
    rule_color: u8,
    rule_focus: bool,
    /// ACTION CHAINS: the chain picked, its name field, the chain
    /// waiting for a key.
    chain: usize,
    chain_name: TextEdit,
    chain_focus: bool,
    pub(super) chain_cap: Option<usize>,
}

impl Default for EdxUi {
    fn default() -> Self {
        EdxUi {
            lines: vec![TextEdit::new("")],
            row: 0,
            of: None,
            pending: Vec::new(),
            tab: 0,
            renaming: None,
            mark_name: TextEdit::new("").with_max_len(40),
            rule_words: TextEdit::new("").with_max_len(60),
            rule_color: 0,
            rule_focus: false,
            chain: 0,
            chain_name: TextEdit::new("").with_max_len(40),
            chain_focus: false,
            chain_cap: None,
        }
    }
}

impl EdxUi {
    fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn load(&mut self, text: &str) {
        // What the engine has: the base the typing goes on from.
        self.pending = vec![text.to_string()];
        self.lines = text.split('\n').map(line_edit).collect();
        if self.lines.is_empty() {
            self.lines.push(line_edit(""));
        }
        self.row = self.lines.len() - 1;
        if let Some(l) = self.lines.last_mut() {
            l.end(false);
        }
    }
}

fn line_edit(s: &str) -> TextEdit {
    TextEdit::new(s).with_max_len(400)
}

/// Whose note tab `tab` shows now: (tab, id); None: nothing selected.
fn note_owner(tab: u8, ctx: &Ctx) -> Option<(u8, u32)> {
    match tab {
        0 => Some((0, 0)),
        1 => ctx.ui.track.map(|t| (1, t)),
        _ => ctx.ui.clips.first().map(|c| (2, *c)),
    }
}

fn note_of(p: &crate::model::Project, of: (u8, u32)) -> String {
    match of {
        (0, _) => p.notes.clone(),
        (1, id) => p.track(id).map(|t| t.x.notes.clone()).unwrap_or_default(),
        (_, id) => p
            .find_clip(id)
            .map(|(_, c)| c.x.notes.clone())
            .unwrap_or_default(),
    }
}

fn note_op(of: (u8, u32), notes: String) -> Op {
    match of {
        (0, _) => Op::SetNotes { notes },
        (1, id) => Op::SetTrack {
            id,
            field: crate::ops::TrackField::Notes(notes),
        },
        (_, clip) => Op::SetClipNotes { clip, notes },
    }
}

impl Panels {
    // ------------------------------------------------------------ NOTES

    pub(super) fn draw_notes(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let tabs = [(0u8, "PROJECT"), (1, "TRACK"), (2, "CLIP")];
        let tw = (b.w - 8.0) / 3.0;
        for (k, (id, n)) in tabs.iter().enumerate() {
            let r = R::new(b.x + k as f32 * (tw + 4.0), b.y, tw, 24.0);
            self.btn(
                c,
                r,
                pal,
                n,
                self.edx.tab == *id,
                Hit::Edx(XHit::NotesTab(*id)),
            );
        }
        let mut y = b.y + 34.0;
        let owner = note_owner(self.edx.tab, ctx);
        // What the note belongs to (read again when that changed).
        if owner != self.edx.of {
            self.edx.of = owner;
            let text = owner.map(|o| note_of(ctx.project, o)).unwrap_or_default();
            self.edx.load(&text);
        } else if let Some(o) = owner {
            // Undo or another window changed it (not the typing the
            // engine has not applied yet).
            let text = note_of(ctx.project, o);
            if text == self.edx.text() {
                self.edx.pending = vec![text];
            } else if let Some(i) = self.edx.pending.iter().position(|t| *t == text) {
                self.edx.pending.drain(..i);
            } else {
                self.edx.load(&text);
            }
        }
        let p = ctx.project;
        let whose = match owner {
            None if self.edx.tab == 1 => "Select a track: its note shows here".to_string(),
            None => "Select a clip: its note shows here".to_string(),
            Some((0, _)) => format!(
                "{}: lyrics, the gear, what is left to do (in the RPP export too)",
                if p.name.is_empty() {
                    "This project"
                } else {
                    p.name.as_str()
                }
            ),
            Some((1, id)) => format!(
                "Track {}: a note icon on its header shows it",
                p.track(id).map(|t| t.name.as_str()).unwrap_or("?")
            ),
            Some((_, id)) => format!(
                "Clip {}: a note icon in the clip shows it",
                p.find_clip(id).map(|(_, c)| c.name.as_str()).unwrap_or("?")
            ),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 14.0),
            Face::Sans,
            9.5,
            Align::Left,
            pal.label,
            1.0,
            &whose,
        );
        y += 20.0;
        let box_r = R::new(b.x, y, b.w, b.bottom() - y - 22.0);
        w::well(c, box_r, pal);
        if owner.is_none() {
            return;
        }
        let lh = 17.0;
        let rows = ((box_r.h - 12.0) / lh).floor().max(1.0) as usize;
        let first = self.edx.row.saturating_sub(rows - 1);
        let n = self.edx.lines.len();
        for k in first..n.min(first + rows) {
            let lr = R::new(
                box_r.x + 6.0,
                box_r.y + 6.0 + (k - first) as f32 * lh,
                box_r.w - 12.0,
                lh,
            );
            self.hit(lr, Hit::Edx(XHit::NotesLine(k)));
            let cur = k == self.edx.row;
            draw_text_field(
                c,
                lr,
                Some(&self.edx.lines[k]),
                "",
                cur,
                cur,
                Default::default(),
                pal,
            );
        }
        c.text(
            Face::Sans,
            9.0,
            b.x,
            b.bottom() - 14.0,
            Align::Left,
            pal.label,
            0.8,
            "Enter: a new line. Each change is kept (Ctrl+Z takes back the typing). Esc closes.",
        );
    }

    fn notes_changed(&mut self, out: &mut Vec<PanelOut>) {
        if let Some(of) = self.edx.of {
            let text = self.edx.text();
            self.edx.pending.push(text.clone());
            if self.edx.pending.len() > 64 {
                self.edx.pending.remove(0);
            }
            out.push(PanelOut::Op(note_op(of, text)));
        }
    }

    fn notes_key(&mut self, k: &KeyEvent, out: &mut Vec<PanelOut>) -> bool {
        if self.edx.of.is_none() {
            return false;
        }
        if k.ctrl && !k.ctrl_letter('a') && k.paste.is_none() {
            return false;
        }
        let ex = &mut self.edx;
        let row = ex.row.min(ex.lines.len() - 1);
        ex.row = row;
        match k.key {
            Some(Key::Enter) => {
                let caret = ex.lines[row].caret();
                let text: Vec<char> = ex.lines[row].text().chars().collect();
                let a: String = text[..caret].iter().collect();
                let b: String = text[caret..].iter().collect();
                ex.lines[row].set_text(&a);
                let mut nl = line_edit(&b);
                nl.home(false);
                ex.lines.insert(row + 1, nl);
                ex.row = row + 1;
                self.notes_changed(out);
                return true;
            }
            Some(Key::Up) if row > 0 => {
                let col = ex.lines[row].caret();
                ex.row = row - 1;
                let l = &mut ex.lines[row - 1];
                l.set_caret(col.min(l.len()), false);
                return true;
            }
            Some(Key::Down) if row + 1 < ex.lines.len() => {
                let col = ex.lines[row].caret();
                ex.row = row + 1;
                let l = &mut ex.lines[row + 1];
                l.set_caret(col.min(l.len()), false);
                return true;
            }
            Some(Key::Up) | Some(Key::Down) => return true,
            Some(Key::Backspace)
                if row > 0 && ex.lines[row].caret() == 0 && !ex.lines[row].has_selection() =>
            {
                let rest = ex.lines.remove(row).text().to_string();
                let prev = &mut ex.lines[row - 1];
                let at = prev.len();
                let joined = format!("{}{rest}", prev.text());
                prev.set_text(&joined);
                prev.set_caret(at, false);
                ex.row = row - 1;
                self.notes_changed(out);
                return true;
            }
            Some(Key::Delete)
                if row + 1 < ex.lines.len()
                    && ex.lines[row].caret() == ex.lines[row].len()
                    && !ex.lines[row].has_selection() =>
            {
                let next = ex.lines.remove(row + 1).text().to_string();
                let l = &mut ex.lines[row];
                let at = l.len();
                let joined = format!("{}{next}", l.text());
                l.set_text(&joined);
                l.set_caret(at, false);
                self.notes_changed(out);
                return true;
            }
            _ => {}
        }
        // A paste of several lines: split into lines.
        if let Some(pst) = k.paste.as_deref().filter(|p| p.contains('\n')) {
            let caret = ex.lines[row].caret();
            let text: Vec<char> = ex.lines[row].text().chars().collect();
            let a: String = text[..caret].iter().collect();
            let b: String = text[caret..].iter().collect();
            let mut parts: Vec<String> = pst.split('\n').map(|s| s.to_string()).collect();
            parts[0] = format!("{a}{}", parts[0]);
            let last = parts.len() - 1;
            let end_col = parts[last].chars().count();
            parts[last].push_str(&b);
            ex.lines.remove(row);
            for (i, s) in parts.into_iter().enumerate() {
                ex.lines.insert(row + i, line_edit(&s));
            }
            ex.row = row + last;
            ex.lines[row + last].set_caret(end_col, false);
            self.notes_changed(out);
            return true;
        }
        let before = ex.lines[row].text().to_string();
        let taken = edit_key(&mut ex.lines[row], k);
        if taken && ex.lines[row].text() != before {
            self.notes_changed(out);
        }
        taken
    }

    // ------------------------------------------------------------ MARKERS

    pub(super) fn draw_markers(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        for line in [
            "Markers, parts, songs and good moments in time order. A click jumps",
            "there; F2 renames, Delete removes. Shift+M drops a marker in Record,",
            "Alt+Left/Right step through them, Ctrl+M a good moment.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        y += 8.0;
        let list = R::new(b.x, y, b.w, b.bottom() - y);
        w::well(c, list, pal);
        let rows = mark_rows(ctx.project);
        if rows.is_empty() {
            c.text(
                Face::Sans,
                10.5,
                list.x + 12.0,
                list.y + 12.0,
                Align::Left,
                pal.label,
                1.0,
                "None yet (Shift+M in Record, or a double-click on the ruler).",
            );
            return;
        }
        let rh = 28.0;
        let fit = ((list.h - 8.0) / rh).floor().max(1.0) as usize;
        self.sel = self.sel.min(rows.len() - 1);
        if self.sel >= self.scroll + fit {
            self.scroll = self.sel + 1 - fit;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(fit));
        for (k, m) in rows.iter().enumerate().skip(self.scroll).take(fit) {
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * rh,
                list.w - 8.0,
                rh - 2.0,
            );
            self.hit(rr, Hit::Edx(XHit::MarkGo(k)));
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.18);
            }
            let col = m
                .color
                .map(|i| super::super::edit::track_color(i, pal))
                .unwrap_or(pal.label);
            c.rrect(R::new(rr.x, rr.y, 3.0, rr.h), 1.5, col, 1.0);
            let kind = ["MARK", "PART", "SONG"][m.kind.min(2) as usize];
            c.text(
                Face::Mono,
                8.5,
                rr.x + 10.0,
                rr.y + 9.0,
                Align::Left,
                pal.label,
                0.8,
                kind,
            );
            let (bar, beat, _) = ctx.tm.bar_of(m.start + 1e-9);
            let mut at = format!(
                "{}.{}  {}",
                bar + 1,
                beat + 1,
                crate::tempo::format_secs(ctx.tm.beat_to_secs(m.start))
            );
            if let Some(e) = m.end {
                at.push_str(&format!(
                    " - {}",
                    crate::tempo::format_secs(ctx.tm.beat_to_secs(e))
                ));
            }
            let bx = rr.right() - 3.0 * 30.0;
            let name_r = R::new(rr.x + 46.0, rr.y + 3.0, (bx - rr.x - 46.0) * 0.5, 20.0);
            if self.edx.renaming == Some((m.kind, m.id)) {
                draw_text_field(
                    c,
                    name_r,
                    Some(&self.edx.mark_name),
                    "",
                    true,
                    true,
                    Default::default(),
                    pal,
                );
            } else {
                w::text_in(
                    c,
                    R::new(name_r.x, rr.y + 6.0, name_r.w, 16.0),
                    Face::Sans,
                    11.5,
                    Align::Left,
                    pal.text,
                    1.0,
                    &m.name,
                );
            }
            w::text_in(
                c,
                R::new(
                    name_r.right() + 8.0,
                    rr.y + 8.0,
                    bx - name_r.right() - 12.0,
                    14.0,
                ),
                Face::Mono,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                &at,
            );
            let bs = [
                ("NAME", XHit::MarkRename(k)),
                ("COL", XHit::MarkColour(k)),
                ("X", XHit::MarkDelete(k)),
            ];
            for (i, (l, h)) in bs.into_iter().enumerate() {
                let r = R::new(bx + i as f32 * 30.0, rr.y + 3.0, 28.0, 20.0);
                self.btn(c, r, pal, l, false, Hit::Edx(h));
            }
        }
    }

    fn mark_commit(&mut self, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let Some((kind, id)) = self.edx.renaming.take() else {
            return;
        };
        let name = self.edx.mark_name.text().trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(r) = mark_rows(ctx.project)
            .into_iter()
            .find(|r| r.kind == kind && r.id == id)
        {
            out.push(PanelOut::Op(mark_op(ctx.project, &r, MarkEdit::Name(name))));
        }
    }

    fn markers_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<PanelOut>) -> bool {
        if self.edx.renaming.is_some() {
            match k.key {
                Some(Key::Enter) => self.mark_commit(ctx, out),
                Some(Key::Escape) => self.edx.renaming = None,
                _ => return edit_key(&mut self.edx.mark_name, k) || !k.ctrl,
            }
            return true;
        }
        let n = mark_rows(ctx.project).len();
        if n == 0 {
            return false;
        }
        let h = match k.key {
            Some(Key::Up) => {
                self.sel = self.sel.saturating_sub(1);
                return true;
            }
            Some(Key::Down) => {
                self.sel = (self.sel + 1).min(n - 1);
                return true;
            }
            Some(Key::Enter) => XHit::MarkGo(self.sel),
            Some(Key::Delete) => XHit::MarkDelete(self.sel),
            // F2
            _ if k.sym == 0xffbf => XHit::MarkRename(self.sel),
            _ => return false,
        };
        self.ex_hit(h, ctx, out);
        true
    }

    // ------------------------------------------------------------ TRACKS

    pub(super) fn draw_tracks_settings(&mut self, c: &mut Canvas, b: R, mut y: f32, ctx: &Ctx) {
        let pal = ctx.pal;
        let rules = &ctx.ui.colour_rules;
        Self::section(c, b.x, y, pal, "Colour rules");
        y += 16.0;
        for line in [
            "A new or renamed track whose name holds one of the words gets the",
            "colour (the longest word that matches wins). A colour you pick by",
            "hand is never changed. No rules: tracks keep their colours.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        y += 6.0;
        let rh = 24.0;
        for (i, r) in rules.iter().enumerate() {
            if y + rh > b.bottom() - 70.0 {
                break;
            }
            let rr = R::new(b.x, y, b.w, rh - 2.0);
            c.rrect(rr, 3.0, pal.edge, 0.25);
            let col = super::super::edit::track_color(r.color, pal);
            c.rrect(
                R::new(rr.x + 4.0, rr.y + 4.0, 14.0, rr.h - 8.0),
                2.0,
                col,
                1.0,
            );
            c.text(
                Face::Sans,
                9.5,
                rr.x + 24.0,
                rr.y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                super::super::edit::PALETTE[(r.color as usize).min(15)].0,
            );
            w::text_in(
                c,
                R::new(rr.x + 80.0, rr.y + 5.0, rr.w - 120.0, 14.0),
                Face::Sans,
                10.5,
                Align::Left,
                pal.text,
                1.0,
                &r.words.join(", "),
            );
            self.btn(
                c,
                R::new(rr.right() - 30.0, rr.y + 1.0, 28.0, rr.h - 2.0),
                pal,
                "X",
                false,
                Hit::Edx(XHit::RuleDelete(i)),
            );
            y += rh;
        }
        y += 6.0;
        // A new rule: the words, the colour, ADD.
        let col = super::super::edit::PALETTE[(self.edx.rule_color as usize).min(15)];
        let cr = R::new(b.x, y, 80.0, 24.0);
        self.btn(c, cr, pal, col.0, false, Hit::Edx(XHit::RuleColour));
        c.rrect(
            R::new(cr.x + 3.0, cr.y + 3.0, 5.0, cr.h - 6.0),
            1.5,
            col.1,
            1.0,
        );
        let fr = R::new(b.x + 86.0, y, b.w - 86.0 - 66.0, 24.0);
        draw_text_field(
            c,
            fr,
            Some(&self.edx.rule_words),
            "",
            self.edx.rule_focus,
            self.edx.rule_focus,
            Default::default(),
            pal,
        );
        if self.edx.rule_words.is_empty() && !self.edx.rule_focus {
            c.text(
                Face::Sans,
                9.5,
                fr.x + 6.0,
                fr.y + 7.0,
                Align::Left,
                pal.label,
                0.8,
                "Words, with commas (TAMB, CHIME)",
            );
        }
        self.hit(fr, Hit::Edx(XHit::RuleField));
        self.btn(
            c,
            R::new(b.right() - 60.0, y, 60.0, 24.0),
            pal,
            "ADD",
            false,
            Hit::Edx(XHit::RuleAdd),
        );
        y += 32.0;
        let bw = (b.w - 6.0) / 2.0;
        self.btn(
            c,
            R::new(b.x, y, bw, 24.0),
            pal,
            "APPLY TO ALL NOW",
            false,
            Hit::Edx(XHit::RulesNow),
        );
        self.btn(
            c,
            R::new(b.x + bw + 6.0, y, bw, 24.0),
            pal,
            "THE DEFAULT RULES",
            false,
            Hit::Edx(XHit::RulesReset),
        );
    }

    // ------------------------------------------------------------ CHAINS

    pub(super) fn draw_chains(&mut self, c: &mut Canvas, b: R, mut y: f32, ctx: &Ctx) {
        let pal = ctx.pal;
        let list = &ctx.ui.chains;
        self.btn(
            c,
            R::new(b.x, y, 90.0, 24.0),
            pal,
            "< KEYS",
            false,
            Hit::Edx(XHit::ChainsPage(false)),
        );
        self.btn(
            c,
            R::new(b.right() - 170.0, y, 170.0, 24.0),
            pal,
            "NEW ACTION CHAIN",
            false,
            Hit::Edx(XHit::ChainNew),
        );
        y += 32.0;
        for line in [
            "A chain runs its steps (commands from COMMANDS) one after the other",
            "from one key or MIDI control. CYCLE: each press runs the next step.",
            "A step that cannot run now stops the chain and says why.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        y += 6.0;
        if list.is_empty() {
            return;
        }
        self.edx.chain = self.edx.chain.min(list.len() - 1);
        // The chains, left; the one picked, right.
        let lw = (b.w * 0.36).min(200.0);
        for (i, ch) in list.iter().enumerate() {
            let r = R::new(b.x, y + i as f32 * 26.0, lw, 24.0);
            if r.bottom() > b.bottom() {
                break;
            }
            self.btn(
                c,
                r,
                pal,
                &ch.name,
                i == self.edx.chain,
                Hit::Edx(XHit::ChainSel(i)),
            );
        }
        let i = self.edx.chain;
        let ch = &list[i];
        let x = b.x + lw + 10.0;
        let w_ = b.right() - x;
        let nr = R::new(x, y, w_ - 70.0, 24.0);
        if self.edx.chain_focus {
            draw_text_field(
                c,
                nr,
                Some(&self.edx.chain_name),
                "",
                true,
                true,
                Default::default(),
                pal,
            );
        } else {
            draw_text_field(c, nr, None, &ch.name, false, false, Default::default(), pal);
        }
        self.hit(nr, Hit::Edx(XHit::ChainName));
        self.btn(
            c,
            R::new(b.right() - 64.0, y, 64.0, 24.0),
            pal,
            "DELETE",
            false,
            Hit::Edx(XHit::ChainDelete(i)),
        );
        let mut yy = y + 30.0;
        let bw = (w_ - 12.0) / 4.0;
        let keys = if self.edx.chain_cap == Some(i) {
            "PRESS A KEY".to_string()
        } else if ch.keys.is_empty() {
            "KEY".to_string()
        } else {
            ch.keys.join(" ")
        };
        let bs = [
            ("CYCLE".to_string(), ch.cycle, XHit::ChainCycle(i)),
            (keys, self.edx.chain_cap == Some(i), XHit::ChainKey(i)),
            ("LEARN".to_string(), false, XHit::ChainLearn(i)),
            ("TRY".to_string(), false, XHit::ChainTry(i)),
        ];
        for (k, (l, lit, h)) in bs.into_iter().enumerate() {
            let r = R::new(x + k as f32 * (bw + 4.0), yy, bw, 24.0);
            self.btn(c, r, pal, &l, lit, Hit::Edx(h));
        }
        yy += 32.0;
        let cmds_label = |id: &str| -> String {
            crate::ui::keymap::find(id.strip_prefix("key:").unwrap_or(""))
                .map(|d| d.label.to_string())
                .unwrap_or_else(|| id.to_string())
        };
        for (k, s) in ch.steps.iter().enumerate() {
            if yy + 24.0 > b.bottom() - 30.0 {
                break;
            }
            let r = R::new(x, yy, w_, 22.0);
            c.rrect(r, 3.0, pal.edge, 0.25);
            w::text_in(
                c,
                R::new(r.x + 6.0, r.y + 5.0, r.w - 40.0, 14.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                &format!("{}. {}", k + 1, cmds_label(s)),
            );
            self.btn(
                c,
                R::new(r.right() - 28.0, r.y + 1.0, 26.0, 20.0),
                pal,
                "X",
                false,
                Hit::Edx(XHit::ChainStepDel(i, k)),
            );
            yy += 24.0;
        }
        self.btn(
            c,
            R::new(x, yy + 4.0, w_, 24.0),
            pal,
            "ADD STEP (from COMMANDS)",
            false,
            Hit::Edx(XHit::ChainAddStep(i)),
        );
    }

    fn chains_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<PanelOut>) -> bool {
        if let Some(i) = self.edx.chain_cap {
            if k.key == Some(Key::Escape) && !k.ctrl {
                self.edx.chain_cap = None;
                return true;
            }
            if let Some(chord) = Chord::of(k) {
                let taken: Vec<&keymap::ActionDef> = keymap::ACTIONS
                    .iter()
                    .filter(|d| ctx.ui.keys.keys(d.id).contains(&chord))
                    .collect();
                let mut list = ctx.ui.chains.clone();
                let other = list
                    .iter()
                    .enumerate()
                    .any(|(j, c)| j != i && c.chords().contains(&chord));
                if !taken.is_empty() || other {
                    let who: Vec<&str> = taken.iter().map(|d| d.label).collect();
                    out.push(PanelOut::Say(
                        format!(
                            "{chord} is used by: {}",
                            if other {
                                "another chain".to_string()
                            } else {
                                who.join(", ")
                            }
                        ),
                        true,
                    ));
                    return true;
                }
                if let Some(c) = list.get_mut(i) {
                    c.keys = vec![chord.to_string()];
                }
                self.edx.chain_cap = None;
                out.push(PanelOut::Ex(ExOut::Chains(list)));
            }
            return true;
        }
        if self.edx.chain_focus {
            match k.key {
                Some(Key::Enter) => {
                    self.chain_rename(ctx, out);
                }
                Some(Key::Escape) => self.edx.chain_focus = false,
                _ => return edit_key(&mut self.edx.chain_name, k) || !k.ctrl,
            }
            return true;
        }
        false
    }

    fn chain_rename(&mut self, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        self.edx.chain_focus = false;
        let name = self.edx.chain_name.text().trim().to_uppercase();
        let mut list = ctx.ui.chains.clone();
        if name.is_empty() || list.iter().any(|c| c.name == name) {
            return;
        }
        if let Some(c) = list.get_mut(self.edx.chain) {
            c.name = name;
            c.builtin = false;
        }
        out.push(PanelOut::Ex(ExOut::Chains(list)));
    }

    fn rules_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<PanelOut>) -> bool {
        if !self.edx.rule_focus {
            return false;
        }
        match k.key {
            Some(Key::Enter) => self.ex_hit(XHit::RuleAdd, ctx, out),
            Some(Key::Escape) => self.edx.rule_focus = false,
            _ => return edit_key(&mut self.edx.rule_words, k) || !k.ctrl,
        }
        true
    }

    /// The 1.19 panels' keys, before the panel's own (true: taken).
    pub(super) fn ex_key(
        &mut self,
        k: &KeyEvent,
        kind: &PanelKind,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        match kind {
            PanelKind::Notes { .. } => {
                if k.key == Some(Key::Escape) {
                    return false;
                }
                // Typed before the panel was first drawn: its note now.
                if self.edx.of.is_none() {
                    if let Some(o) = note_owner(self.edx.tab, ctx) {
                        self.edx.of = Some(o);
                        let text = note_of(ctx.project, o);
                        self.edx.load(&text);
                    }
                }
                self.notes_key(k, out)
            }
            PanelKind::Moments => self.markers_key(k, ctx, out),
            PanelKind::Settings if self.tab == TRACKS_TAB => self.rules_key(k, ctx, out),
            PanelKind::Settings if self.tab == CHAINS_TAB => self.chains_key(k, ctx, out),
            _ => false,
        }
    }

    /// A 1.19 control.
    pub(super) fn ex_hit(&mut self, h: XHit, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let p = ctx.project;
        // A name being typed is kept by a click elsewhere.
        if self.edx.renaming.is_some() && !matches!(h, XHit::MarkRename(_)) {
            self.mark_commit(ctx, out);
        }
        if self.edx.chain_focus && h != XHit::ChainName {
            self.chain_rename(ctx, out);
        }
        self.edx.rule_focus = matches!(h, XHit::RuleField | XHit::RuleColour);
        match h {
            XHit::NotesTab(t) => {
                self.edx.tab = t;
                self.edx.of = None;
            }
            XHit::NotesLine(k) => {
                self.edx.row = k.min(self.edx.lines.len().saturating_sub(1));
                if let Some(l) = self.edx.lines.get_mut(self.edx.row) {
                    l.end(false);
                }
            }
            XHit::MarkGo(k) => {
                self.sel = k;
                if let Some(r) = mark_rows(p).get(k) {
                    out.push(PanelOut::Send(ToEngine::Transport {
                        cmd: TransportCmd::Locate { beat: r.start },
                    }));
                }
            }
            XHit::MarkRename(k) => {
                self.sel = k;
                if let Some(r) = mark_rows(p).get(k) {
                    self.edx.renaming = Some((r.kind, r.id));
                    self.edx.mark_name.set_text(&r.name);
                    self.edx.mark_name.select_all();
                }
            }
            XHit::MarkColour(k) => {
                self.sel = k;
                if let Some(r) = mark_rows(p).get(k) {
                    let next = r.color.map(|c| (c + 1) % 16).unwrap_or(0);
                    out.push(PanelOut::Op(mark_op(p, r, MarkEdit::Colour(next))));
                }
            }
            XHit::MarkDelete(k) => {
                if let Some(r) = mark_rows(p).get(k) {
                    out.push(PanelOut::Op(mark_op(p, r, MarkEdit::Delete)));
                    out.push(PanelOut::Say(
                        format!("{} removed (Ctrl+Z brings it back)", r.name),
                        false,
                    ));
                }
            }
            XHit::MarkScroll(d) => {
                self.scroll = (self.scroll as i32 + d).max(0) as usize;
            }
            XHit::RuleField => {}
            XHit::RuleColour => self.edx.rule_color = (self.edx.rule_color + 1) % 16,
            XHit::RuleAdd => {
                let words: Vec<String> = self
                    .edx
                    .rule_words
                    .text()
                    .split(',')
                    .map(|w| w.trim().to_uppercase())
                    .filter(|w| !w.is_empty())
                    .collect();
                if words.is_empty() {
                    self.edx.rule_focus = true;
                    return;
                }
                let mut rules = ctx.ui.colour_rules.clone();
                rules.push(ColourRule {
                    words,
                    color: self.edx.rule_color,
                });
                self.edx.rule_words.set_text("");
                self.edx.rule_focus = false;
                out.push(PanelOut::Ex(ExOut::Rules(rules)));
            }
            XHit::RuleDelete(i) => {
                let mut rules = ctx.ui.colour_rules.clone();
                if i < rules.len() {
                    rules.remove(i);
                }
                out.push(PanelOut::Ex(ExOut::Rules(rules)));
            }
            XHit::RulesNow => out.push(PanelOut::Ex(ExOut::RulesNow)),
            XHit::RulesReset => out.push(PanelOut::Ex(ExOut::Rules(editx::default_rules()))),
            XHit::ChainsPage(on) => {
                self.tab = if on { CHAINS_TAB } else { KEYS_TAB };
                self.focus = None;
            }
            XHit::ChainNew => {
                let mut list = ctx.ui.chains.clone();
                let name = chains::new_name(&list);
                list.push(Chain {
                    name: name.clone(),
                    steps: Vec::new(),
                    cycle: false,
                    keys: Vec::new(),
                    builtin: false,
                });
                self.edx.chain = list.len() - 1;
                self.edx.chain_name.set_text(&name);
                self.edx.chain_name.select_all();
                self.edx.chain_focus = true;
                out.push(PanelOut::Ex(ExOut::Chains(list)));
            }
            XHit::ChainSel(i) => self.edx.chain = i,
            XHit::ChainName => {
                if let Some(c) = ctx.ui.chains.get(self.edx.chain) {
                    if !self.edx.chain_focus {
                        self.edx.chain_name.set_text(&c.name);
                        self.edx.chain_name.select_all();
                    }
                    self.edx.chain_focus = true;
                }
            }
            XHit::ChainDelete(i) => {
                let mut list = ctx.ui.chains.clone();
                if i < list.len() {
                    let c = list.remove(i);
                    out.push(PanelOut::Say(format!("{} deleted", c.name), false));
                    out.push(PanelOut::Send(ToEngine::Forget {
                        action: c.learn_name(),
                    }));
                }
                out.push(PanelOut::Ex(ExOut::Chains(list)));
            }
            XHit::ChainCycle(i) => {
                let mut list = ctx.ui.chains.clone();
                if let Some(c) = list.get_mut(i) {
                    c.cycle = !c.cycle;
                }
                out.push(PanelOut::Ex(ExOut::Chains(list)));
            }
            XHit::ChainKey(i) => {
                self.edx.chain_cap = if self.edx.chain_cap == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
            XHit::ChainLearn(i) => {
                if let Some(c) = ctx.ui.chains.get(i) {
                    out.push(PanelOut::Send(ToEngine::Learn {
                        action: Some(c.learn_name()),
                    }));
                }
            }
            XHit::ChainAddStep(i) => out.push(PanelOut::Ex(ExOut::PickStep(i))),
            XHit::ChainStepDel(i, k) => {
                let mut list = ctx.ui.chains.clone();
                if let Some(c) = list.get_mut(i) {
                    if k < c.steps.len() {
                        c.steps.remove(k);
                    }
                }
                out.push(PanelOut::Ex(ExOut::Chains(list)));
            }
            XHit::ChainTry(i) => out.push(PanelOut::Ex(ExOut::RunChain(i))),
        }
    }

    /// NOTES opened on a tab.
    pub(super) fn notes_opened(&mut self, tab: u8) {
        self.edx.tab = tab.min(2);
        self.edx.of = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir};

    fn typed(s: &str) -> KeyEvent {
        KeyEvent {
            text: Some(s.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn notes_are_typed_over_lines_and_kept_as_one_text() {
        let dir = tmpdir("ex-notes");
        let mut fx = demo(&dir);
        let mut p = Panels::new();
        p.show(PanelKind::Notes { tab: 0 }, false);
        p.notes_opened(0);
        let st = EngineState::default();
        let mut pm = tiny_skia::Pixmap::new(600, 700).unwrap();
        let mut fonts = niruaudio::gui::canvas::Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        p.draw(&mut c, R::new(0.0, 0.0, 500.0, 600.0), &st, &fx.ctx());
        let mut out = Vec::new();
        for k in [
            typed("a"),
            typed("b"),
            KeyEvent::key(Key::Enter),
            typed("c"),
        ] {
            p.key(&k, &st, &fx.ctx(), &mut out);
        }
        let last = out
            .iter()
            .rev()
            .find_map(|o| match o {
                PanelOut::Op(Op::SetNotes { notes }) => Some(notes.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(last, "ab\nc");
        // They merge into one undo step.
        assert_eq!(
            Op::SetNotes {
                notes: last.clone()
            }
            .merge_key(),
            Some("notes:project".into())
        );
        fx.p.notes = last;
        // The TRACK tab: the selected track's note.
        let t = fx.p.tracks[0].id;
        fx.ui.track = Some(t);
        p.ex_hit(XHit::NotesTab(1), &fx.ctx(), &mut out);
        p.draw(&mut c, R::new(0.0, 0.0, 500.0, 600.0), &st, &fx.ctx());
        let mut out = Vec::new();
        p.key(&typed("x"), &st, &fx.ctx(), &mut out);
        assert!(out.iter().any(|o| matches!(
            o,
            PanelOut::Op(Op::SetTrack { id, field: crate::ops::TrackField::Notes(n) }) if *id == t && n == "x"
        )));
    }

    #[test]
    fn markers_lists_markers_parts_and_songs_in_time_order() {
        let dir = tmpdir("ex-markers");
        let mut fx = demo(&dir);
        fx.p.markers = vec![
            crate::model::Marker {
                id: 1,
                name: "GOOD 1".into(),
                beat: 8.0,
                color: None,
            },
            crate::model::Marker {
                id: 2,
                name: "RIFF".into(),
                beat: 2.0,
                color: None,
            },
        ];
        fx.p.parts = vec![crate::model::Part {
            id: 5,
            name: "VERSE".into(),
            start: 4.0,
            end: 8.0,
            hold: false,
            change: Default::default(),
            fade_ms: 0,
            color: 0,
        }];
        let rows = mark_rows(&fx.p);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["RIFF", "VERSE", "GOOD 1"]);
        assert_eq!(rows[2].color, Some(crate::control::GOOD_COLOR));
        // Rename the part, delete the marker.
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::Moments, false);
        let mut out = Vec::new();
        p.ex_hit(XHit::MarkRename(1), &fx.ctx(), &mut out);
        p.edx.mark_name.set_text("CHORUS");
        p.key(&KeyEvent::key(Key::Enter), &st, &fx.ctx(), &mut out);
        assert!(out.iter().any(|o| matches!(
            o,
            PanelOut::Op(Op::SetParts { parts }) if parts[0].name == "CHORUS"
        )));
        let mut out = Vec::new();
        p.ex_hit(XHit::MarkDelete(0), &fx.ctx(), &mut out);
        assert!(out.iter().any(|o| matches!(
            o,
            PanelOut::Op(Op::SetMarkers { markers }) if markers.len() == 1
        )));
    }

    #[test]
    fn colour_rules_and_chains_are_edited_in_settings() {
        let dir = tmpdir("ex-rules");
        let fx = demo(&dir);
        let st = EngineState::default();
        let mut p = Panels::new();
        p.show(PanelKind::Settings, false);
        p.tab = TRACKS_TAB;
        let mut out = Vec::new();
        p.ex_hit(XHit::RuleField, &fx.ctx(), &mut out);
        for ch in "tamb, chime".chars() {
            p.key(&typed(&ch.to_string()), &st, &fx.ctx(), &mut out);
        }
        p.key(&KeyEvent::key(Key::Enter), &st, &fx.ctx(), &mut out);
        let rules = out
            .iter()
            .find_map(|o| match o {
                PanelOut::Ex(ExOut::Rules(r)) => Some(r.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(rules.last().unwrap().words, ["TAMB", "CHIME"]);
        // A chain gets a key (Ctrl+L is taken by LOCK: refused).
        p.tab = CHAINS_TAB;
        let mut out = Vec::new();
        p.ex_hit(XHit::ChainKey(0), &fx.ctx(), &mut out);
        let ctrl_l = KeyEvent {
            text: Some("l".into()),
            ctrl: true,
            ..Default::default()
        };
        p.key(&ctrl_l, &st, &fx.ctx(), &mut out);
        assert!(out.iter().any(|o| matches!(o, PanelOut::Say(_, true))));
        let f9 = KeyEvent {
            sym: 0xffbe + 8,
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        p.key(&f9, &st, &fx.ctx(), &mut out);
        assert!(out.iter().any(|o| matches!(
            o,
            PanelOut::Ex(ExOut::Chains(c)) if c[0].keys == ["Ctrl+Alt+F9"]
        )));
    }
}
