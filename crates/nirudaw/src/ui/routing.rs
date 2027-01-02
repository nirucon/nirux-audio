//! 1.19 mix: the ROUTING page of the Mix view (Ctrl+Alt+X): every
//! track's sends on one page, as REAPER's routing matrix.
//!
//! Rows are the tracks (not VCA faders), columns the busses (returns
//! first, then groups and the other busses) and the cue mixes. A cell:
//!
//! - click: a send at -12 dB (a cue: the track in the cue at 0 dB);
//! - drag up or down: its level (Shift: fine);
//! - right click: the send pre or post fader;
//! - double-click: the send removed (the track out of the cue);
//! - Alt+click on a bus: the track's output goes there (again: back to
//!   the master).
//!
//! It uses the project's sends and cue levels as they are (`Op::AddSend`,
//! `Op::SetSend`, `Op::RemoveSend`, `Op::SetCueMix`): the engine builds
//! its program again as after any routing change.
use super::mixlook::{self, Role};
use super::view::*;
use super::widgets as w;
use crate::cues::{CueField, CUE_OFF_DB, MAX_CUES};
use crate::model::{Project, Track, TrackKind};
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Rgb;

const NAME_W: f32 = 150.0;
const HEAD_H: f32 = 44.0;
const ROW_H: f32 = 22.0;
const COL_W: f32 = 58.0;
/// A new send's level.
pub const NEW_SEND_DB: f32 = -12.0;

/// A column: a bus (its id) or a cue mix (0..MAX_CUES).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Bus(u32),
    Cue(u8),
}

/// What a cell holds for a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cell {
    /// No send (or not in the cue); `ok`: one can be made.
    Empty { ok: bool },
    /// A send: its index in the track's sends, level, pre fader.
    Send { index: usize, db: f32, pre: bool },
    /// In the cue at this level.
    Cue { db: f32 },
}

#[derive(Default)]
pub struct Routing {
    /// The first row shown.
    pub top: usize,
    /// The first column shown.
    pub left: usize,
    hover: Option<(u32, Col)>,
    drag: Option<Drag>,
}

struct Drag {
    track: u32,
    col: Col,
    y0: f32,
    db0: f32,
}

/// The rows: every track but the VCA faders, in track order.
pub fn rows(p: &Project) -> Vec<&Track> {
    p.tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Vca)
        .map(|t| &**t)
        .collect()
}

/// The columns: the returns, then the other busses, then the cue mixes.
pub fn cols(p: &Project) -> Vec<Col> {
    let busses: Vec<&Track> = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Bus)
        .map(|t| &**t)
        .collect();
    let mut v: Vec<Col> = busses
        .iter()
        .filter(|t| mixlook::role(p, t) == Some(Role::Return))
        .map(|t| Col::Bus(t.id))
        .collect();
    v.extend(
        busses
            .iter()
            .filter(|t| mixlook::role(p, t) != Some(Role::Return))
            .map(|t| Col::Bus(t.id)),
    );
    v.extend((0..MAX_CUES as u8).map(Col::Cue));
    v
}

/// Track `t`'s cell in column `col`.
pub fn cell(p: &Project, t: &Track, col: Col) -> Cell {
    match col {
        Col::Bus(b) => match t.sends.iter().position(|s| s.to == b) {
            Some(i) => Cell::Send {
                index: i,
                db: t.sends[i].level_db,
                pre: t.sends[i].pre,
            },
            None => Cell::Empty {
                ok: b != t.id && !p.ancestors(t.id).contains(&b) && !feeds(p, b, t.id),
            },
        },
        Col::Cue(k) => match p.cues.get(k as usize).and_then(|c| c.level(t.id)) {
            Some((db, _)) => Cell::Cue { db },
            None => Cell::Empty { ok: true },
        },
    }
}

/// Bus `from` reaches track `to` already (a send back would be a loop).
fn feeds(p: &Project, from: u32, to: u32) -> bool {
    let mut stack = vec![from];
    let mut seen = Vec::new();
    while let Some(id) = stack.pop() {
        if id == to {
            return true;
        }
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        if let Some(t) = p.track(id) {
            stack.extend(t.sends.iter().map(|s| s.to));
            stack.extend(t.output);
        }
    }
    false
}

fn col_name(p: &Project, col: Col) -> String {
    match col {
        Col::Bus(b) => p
            .track(b)
            .map(|t| super::inserts::short_bus(&w::track_name(t)))
            .unwrap_or_default(),
        Col::Cue(k) => format!("CUE {}", k + 1),
    }
}

impl Routing {
    fn grid(r: R) -> (R, usize, usize) {
        let g = R::new(
            r.x + NAME_W,
            r.y + HEAD_H,
            r.w - NAME_W,
            r.h - HEAD_H - 20.0,
        );
        let nr = (g.h / ROW_H).floor().max(1.0) as usize;
        let nc = (g.w / COL_W).floor().max(1.0) as usize;
        (g, nr, nc)
    }

    /// The cell at (x, y): (track, column, its rectangle).
    pub fn at(&self, r: R, p: &Project, x: f32, y: f32) -> Option<(u32, Col, R)> {
        let (g, nr, nc) = Self::grid(r);
        if !g.contains(x, y) {
            return None;
        }
        let rk = ((y - g.y) / ROW_H).floor() as usize;
        let ck = ((x - g.x) / COL_W).floor() as usize;
        if rk >= nr || ck >= nc {
            return None;
        }
        let t = rows(p).get(self.top + rk).map(|t| t.id)?;
        let col = *cols(p).get(self.left + ck)?;
        Some((
            t,
            col,
            R::new(
                g.x + ck as f32 * COL_W,
                g.y + rk as f32 * ROW_H,
                COL_W,
                ROW_H,
            ),
        ))
    }

    pub fn draw(&self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let p = ctx.project;
        c.rect(r, pal.chassis, 1.0);
        c.text_spaced(
            Face::Sans,
            9.0,
            r.x + 10.0,
            r.y + 8.0,
            Align::Left,
            pal.label,
            1.0,
            "ROUTING",
            1.2,
        );
        let (g, nr, nc) = Self::grid(r);
        let rows = rows(p);
        let cols = cols(p);
        // Column heads: the bus's name on its plate colour, the cues.
        for (k, col) in cols.iter().skip(self.left).take(nc).enumerate() {
            let x = g.x + k as f32 * COL_W;
            let head = R::new(x + 2.0, r.y + 22.0, COL_W - 4.0, HEAD_H - 26.0);
            let tint = match col {
                Col::Bus(b) => p
                    .track(*b)
                    .and_then(|t| {
                        mixlook::role(p, t).map(|rl| rl.color(w::track_color(t.color, pal)))
                    })
                    .unwrap_or(pal.label),
                Col::Cue(_) => Rgb(120, 190, 120),
            };
            c.rrect(head, 2.5, tint, 0.25);
            let hot = self.hover.is_some_and(|h| h.1 == *col);
            w::text_in(
                c,
                head,
                Face::Sans,
                8.0,
                Align::Center,
                if hot { pal.accent } else { pal.text },
                1.0,
                &col_name(p, *col),
            );
        }
        for (k, t) in rows.iter().skip(self.top).take(nr).enumerate() {
            let y = g.y + k as f32 * ROW_H;
            if k % 2 == 1 {
                c.rect(R::new(r.x, y, r.w, ROW_H), pal.inset, 0.35);
            }
            let hot = self.hover.is_some_and(|h| h.0 == t.id);
            c.rrect(
                R::new(r.x + 8.0, y + 5.0, 4.0, ROW_H - 10.0),
                1.5,
                w::track_color(t.color, pal),
                1.0,
            );
            w::text_in(
                c,
                R::new(r.x + 16.0, y, NAME_W - 22.0, ROW_H),
                Face::Sans,
                9.0,
                Align::Left,
                if hot { pal.accent } else { pal.text },
                1.0,
                &w::track_name(t),
            );
            for (j, col) in cols.iter().skip(self.left).take(nc).enumerate() {
                let cr = R::new(g.x + j as f32 * COL_W, y, COL_W, ROW_H).shrink(2.0);
                let out_here = matches!(col, Col::Bus(b) if t.output == Some(*b));
                match cell(p, t, *col) {
                    Cell::Empty { ok } => {
                        c.rrect_stroke(cr, 2.5, pal.label, if ok { 0.35 } else { 0.1 }, 1.0);
                        if out_here {
                            c.text(
                                Face::Sans,
                                7.0,
                                cr.cx(),
                                cr.y + 4.0,
                                Align::Center,
                                pal.accent,
                                1.0,
                                "OUT",
                            );
                        }
                    }
                    full => {
                        let (db, pre) = match full {
                            Cell::Send { db, pre, .. } => (db, pre),
                            Cell::Cue { db } => (db, true),
                            Cell::Empty { .. } => (0.0, false),
                        };
                        let fill = w::fader_pos(db).clamp(0.0, 1.0);
                        c.rrect(cr, 2.5, pal.inset, 1.0);
                        c.rrect(
                            R::new(cr.x, cr.y, (cr.w * fill).max(2.0), cr.h),
                            2.5,
                            if pre { Rgb(120, 190, 120) } else { pal.accent },
                            0.55,
                        );
                        let label = if pre && matches!(col, Col::Bus(_)) {
                            format!("{} PRE", w::db_text(db))
                        } else {
                            w::db_text(db)
                        };
                        w::text_in(c, cr, Face::Mono, 7.5, Align::Center, pal.text, 1.0, &label);
                        if out_here {
                            c.rrect_stroke(cr, 2.5, pal.accent, 0.9, 1.0);
                        }
                    }
                }
            }
        }
        // What is out of sight, and how to use it.
        let more = rows.len() > self.top + nr || cols.len() > self.left + nc;
        let say = format!(
            "Click: a send at {NEW_SEND_DB:.0} dB  ·  drag: level  ·  right-click: pre/post  ·  double-click: remove  ·  Alt+click: output there{}  ·  Esc or Ctrl+Alt+X: back",
            if more { "  ·  wheel (Shift: sideways) for the rest" } else { "" }
        );
        w::text_in(
            c,
            R::new(r.x + 10.0, r.bottom() - 18.0, r.w - 20.0, 16.0),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            1.0,
            &say,
        );
    }

    /// A mouse event in the page `r`: true when taken.
    pub fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let p = ctx.project;
        match m.ev {
            MouseEv::Move => {
                let h = self.at(r, p, m.x, m.y).map(|(t, c, _)| (t, c));
                if h != self.hover {
                    self.hover = h;
                    out.push(Action::Redraw);
                }
                r.contains(m.x, m.y)
            }
            MouseEv::Leave => {
                if self.hover.take().is_some() {
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Wheel { dx, dy } => {
                let (_, nr, nc) = Self::grid(r);
                let (nrows, ncols) = (rows(p).len(), cols(p).len());
                if dx != 0.0 || m.mods.shift {
                    let d = if dx != 0.0 { -dx } else { -dy };
                    self.left = step(self.left, d, ncols.saturating_sub(nc));
                } else {
                    self.top = step(self.top, -dy, nrows.saturating_sub(nr));
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Down { button, double } => {
                let Some((id, col, _)) = self.at(r, p, m.x, m.y) else {
                    return r.contains(m.x, m.y);
                };
                let Some(t) = p.track(id) else {
                    return true;
                };
                out.extend(press(p, t, col, button, double, m.mods.alt));
                if button == 1 && !double && !m.mods.alt {
                    let db = match cell(p, t, col) {
                        Cell::Send { db, .. } | Cell::Cue { db } => db,
                        Cell::Empty { ok: true } => match col {
                            Col::Bus(_) => NEW_SEND_DB,
                            Col::Cue(_) => 0.0,
                        },
                        Cell::Empty { ok: false } => return true,
                    };
                    self.drag = Some(Drag {
                        track: id,
                        col,
                        y0: m.y,
                        db0: db,
                    });
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Drag => {
                let Some(d) = &self.drag else {
                    return false;
                };
                let fine = if m.mods.shift { 0.2 } else { 1.0 };
                let pos = (w::fader_pos(d.db0) + (d.y0 - m.y) * 0.004 * fine).clamp(0.0, 1.0);
                let db = w::fader_db(pos);
                if let Some(t) = p.track(d.track) {
                    if let Some(op) = level_op(t, d.col, db) {
                        out.push(Action::Op(op));
                    }
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Up { .. } => self.drag.take().is_some(),
            _ => false,
        }
    }
}

fn step(at: usize, d: f32, max: usize) -> usize {
    let n = if d > 0.0 {
        at + 1
    } else {
        at.saturating_sub(1)
    };
    n.min(max)
}

/// The op that sets `t`'s level in `col` to `db`.
fn level_op(t: &Track, col: Col, db: f32) -> Option<Op> {
    match col {
        Col::Bus(b) => {
            let i = t.sends.iter().position(|s| s.to == b)?;
            Some(Op::SetSend {
                track: t.id,
                index: i,
                level_db: db,
                pre: t.sends[i].pre,
            })
        }
        Col::Cue(k) => Some(Op::SetCueMix {
            cue: k,
            field: CueField::Track { id: t.id, db },
        }),
    }
}

/// What a press on `t`'s cell in `col` does.
pub fn press(p: &Project, t: &Track, col: Col, button: u8, double: bool, alt: bool) -> Vec<Action> {
    let mut out = Vec::new();
    let tname = w::track_name(t);
    let cname = col_name(p, col);
    // Alt+click on a bus: the track's output there (again: the master).
    if alt && button == 1 {
        if let Col::Bus(b) = col {
            let to = (t.output != Some(b)).then_some(b);
            if to.is_some()
                && !matches!(
                    cell(p, t, col),
                    Cell::Empty { ok: true } | Cell::Send { .. }
                )
            {
                out.push(Action::Say(format!("{tname} cannot play into {cname}")));
                return out;
            }
            out.push(Action::Op(Op::SetTrack {
                id: t.id,
                field: TrackField::Output(to),
            }));
            out.push(Action::Say(match to {
                Some(_) => format!("{tname} plays into {cname} (Alt+click again: the master)"),
                None => format!("{tname} plays into the master again"),
            }));
        }
        return out;
    }
    match (cell(p, t, col), button, double) {
        (Cell::Empty { ok: false }, _, _) => {
            out.push(Action::Say(format!(
                "{tname} cannot send to {cname} (it would feed itself)"
            )));
        }
        (Cell::Empty { ok: true }, 1, _) => match col {
            Col::Bus(b) => {
                out.push(Action::Op(Op::AddSend {
                    track: t.id,
                    to: b,
                    level_db: NEW_SEND_DB,
                    pre: false,
                }));
                out.push(Action::Say(format!(
                    "{tname} sends to {cname} at {NEW_SEND_DB:.0} dB (drag the cell for the level)"
                )));
            }
            Col::Cue(k) => {
                out.push(Action::Op(Op::SetCueMix {
                    cue: k,
                    field: CueField::Track { id: t.id, db: 0.0 },
                }));
                out.push(Action::Say(format!("{tname} in {cname} at 0 dB")));
            }
        },
        (Cell::Send { index, db, pre }, 3, _) => {
            out.push(Action::Op(Op::SetSend {
                track: t.id,
                index,
                level_db: db,
                pre: !pre,
            }));
            out.push(Action::Say(format!(
                "{tname} to {cname}: {} fader",
                if pre { "after the" } else { "before the" }
            )));
        }
        (Cell::Send { index, .. }, 1, true) => {
            out.push(Action::Op(Op::RemoveSend { track: t.id, index }));
            out.push(Action::Say(format!(
                "{tname}'s send to {cname} removed (Ctrl+Z brings it back)"
            )));
        }
        (Cell::Cue { .. }, 1, true) | (Cell::Cue { .. }, 3, _) => {
            out.push(Action::Op(Op::SetCueMix {
                cue: match col {
                    Col::Cue(k) => k,
                    Col::Bus(_) => 0,
                },
                field: CueField::Track {
                    id: t.id,
                    db: CUE_OFF_DB,
                },
            }));
            out.push(Action::Say(format!("{tname} out of {cname}")));
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::apply;

    fn project() -> (Project, u32, u32, u32) {
        let mut p = Project::new("R");
        for (kind, name) in [
            (TrackKind::Audio, "GTR"),
            (TrackKind::Audio, "VOX"),
            (TrackKind::Bus, "DRUM BUS"),
            (TrackKind::Bus, "VERB"),
        ] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind,
                    name: name.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let id = |p: &Project, n: &str| p.tracks.iter().find(|t| t.name == n).unwrap().id;
        let (g, v, verb) = (id(&p, "GTR"), id(&p, "VOX"), id(&p, "VERB"));
        let _ = v;
        let bus = id(&p, "DRUM BUS");
        (p, g, bus, verb)
    }

    fn run(p: &mut Project, a: Vec<Action>) {
        for x in a {
            if let Action::Op(op) = x {
                apply(p, &op).unwrap();
            }
        }
    }

    #[test]
    fn the_matrix_makes_sets_and_removes_sends_and_cues() {
        let (mut p, gtr, bus, verb) = project();
        // Returns first (by name before anything sends), then the busses,
        // then the four cue mixes.
        let c = cols(&p);
        assert_eq!(c[0], Col::Bus(verb));
        assert_eq!(c[1], Col::Bus(bus));
        assert_eq!(c.len(), 2 + MAX_CUES);
        assert_eq!(rows(&p).len(), 4);
        let t = p.track(gtr).unwrap().clone();
        // Click: a send at -12 dB.
        let a = press(&p, &t, Col::Bus(verb), 1, false, false);
        run(&mut p, a);
        let t = p.track(gtr).unwrap().clone();
        assert_eq!(
            cell(&p, &t, Col::Bus(verb)),
            Cell::Send {
                index: 0,
                db: NEW_SEND_DB,
                pre: false
            }
        );
        // Right click: pre fader, again: post.
        let a = press(&p, &t, Col::Bus(verb), 3, false, false);
        run(&mut p, a);
        let t = p.track(gtr).unwrap().clone();
        assert!(matches!(
            cell(&p, &t, Col::Bus(verb)),
            Cell::Send { pre: true, .. }
        ));
        // A level from a drag.
        apply(&mut p, &level_op(&t, Col::Bus(verb), -3.0).unwrap()).unwrap();
        let t = p.track(gtr).unwrap().clone();
        assert!(
            matches!(cell(&p, &t, Col::Bus(verb)), Cell::Send { db, .. } if (db + 3.0).abs() < 1e-6)
        );
        // A bus cannot send to itself, nor back into a track feeding it.
        let vb = p.track(verb).unwrap().clone();
        assert_eq!(cell(&p, &vb, Col::Bus(verb)), Cell::Empty { ok: false });
        // Alt+click: the output there, and back.
        let a = press(&p, &t, Col::Bus(bus), 1, false, true);
        run(&mut p, a);
        assert_eq!(p.track(gtr).unwrap().output, Some(bus));
        let t = p.track(gtr).unwrap().clone();
        let a = press(&p, &t, Col::Bus(bus), 1, false, true);
        run(&mut p, a);
        assert_eq!(p.track(gtr).unwrap().output, None);
        // A cue: in at 0 dB, out with a double-click.
        let t = p.track(gtr).unwrap().clone();
        let a = press(&p, &t, Col::Cue(1), 1, false, false);
        run(&mut p, a);
        let t = p.track(gtr).unwrap().clone();
        assert_eq!(cell(&p, &t, Col::Cue(1)), Cell::Cue { db: 0.0 });
        let a = press(&p, &t, Col::Cue(1), 1, true, false);
        run(&mut p, a);
        let t = p.track(gtr).unwrap().clone();
        assert_eq!(cell(&p, &t, Col::Cue(1)), Cell::Empty { ok: true });
        // Double-click on a send: removed.
        let a = press(&p, &t, Col::Bus(verb), 1, true, false);
        run(&mut p, a);
        assert!(p.track(gtr).unwrap().sends.is_empty());
    }

    #[test]
    fn a_click_finds_its_cell() {
        let (p, gtr, _, verb) = project();
        let page = Routing::default();
        let r = R::new(0.0, 0.0, 900.0, 500.0);
        let (g, _, _) = Routing::grid(r);
        let hit = page.at(r, &p, g.x + COL_W * 0.5, g.y + ROW_H * 0.5);
        assert_eq!(hit.map(|h| (h.0, h.1)), Some((gtr, Col::Bus(verb))));
        assert!(page.at(r, &p, r.x + 5.0, r.y + 5.0).is_none());
    }
}
