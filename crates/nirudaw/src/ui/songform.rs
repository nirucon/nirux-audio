//! Song parts as the way to build a song (Record): the FORM row under
//! the song overview shows the parts in order as tiles (drag one to
//! reorder the song, Alt+drag copies it, right-click for the part
//! menu), and a selected part answers the keys (Ctrl+C copies it with
//! every track's music, Ctrl+V puts it in at the play position,
//! Ctrl+Shift+V over what is there, Ctrl+D duplicates it, Delete takes
//! it out and closes the gap). The music moves with arrange.rs
//! (`Op::MoveTime`, `Op::CopyTime`, `Op::DeleteTime`): one undo step each.
use super::*;

thread_local! {
    /// The last part copied (1.4.1): its project folder and its music, so
    /// it can go into another project opened in the same window.
    static SECTION: std::cell::RefCell<Option<(std::path::PathBuf, crate::arrange::Section)>> =
        const { std::cell::RefCell::new(None) };
}

/// The part selection, the copied part and the FORM row switch.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PartsUi {
    /// The part clicked last in PARTS or FORM (cleared by a click
    /// elsewhere): the part keys work on it.
    pub sel: Option<u32>,
    /// The part copied (Ctrl+C): Ctrl+V puts its section in again.
    pub clip: Option<u32>,
    /// The copied part was cut (Ctrl+X, 1.4): Ctrl+V moves its section to
    /// the play position instead of copying it (nothing goes until then).
    pub cut: bool,
    /// The FORM row hidden (right-click the song overview).
    pub form_off: bool,
}

/// The widest a tile gets.
const TILE_MAX: f32 = 150.0;
/// A press that moves less than this is a click.
const CLICK_PX: f32 = 4.0;

/// The tiles of the FORM row: one per part (in song order), the same
/// width, at most `TILE_MAX`.
#[cfg(test)]
pub(super) fn tiles(r: R, n: usize) -> Vec<R> {
    layout(r, &vec![false; n])
}

/// The width of a gap's mark in the FORM row.
const GAP_W: f32 = 24.0;

/// Tiles in a row for `items` (true: a gap, a narrow mark; false: a
/// part, all parts the same width, at most `TILE_MAX`).
fn layout(r: R, items: &[bool]) -> Vec<R> {
    let n = items.iter().filter(|g| !**g).count();
    if items.is_empty() {
        return Vec::new();
    }
    let gap = 3.0;
    let ng = items.len() - n;
    let avail = r.w - 8.0 - ng as f32 * (GAP_W + gap);
    let w = if n == 0 {
        0.0
    } else {
        ((avail + gap) / n as f32 - gap)
            .min(TILE_MAX)
            .floor()
            .max(2.0)
    };
    let mut x = r.x + 4.0;
    items
        .iter()
        .map(|&g| {
            let tw = if g { GAP_W } else { w };
            let t = R::new(x, r.y + 2.0, tw, r.h - 4.0);
            x += tw + gap;
            t
        })
        .collect()
}

/// The stretches of the song no part covers, in order: (before the
/// part at this place in `order`, from, to). A gap after the last part
/// is not shown (the song just ends there).
fn gaps(order: &[usize], ctx: &Ctx) -> Vec<(usize, f64, f64)> {
    let parts = &ctx.project.parts;
    let mut v = Vec::new();
    let mut end = 0.0f64;
    for (k, &i) in order.iter().enumerate() {
        let p = &parts[i];
        // Under a bar's sixteenth is no gap (rounding from edits).
        if p.start - end > 0.25 {
            v.push((k, end, p.start));
        }
        end = end.max(p.end);
    }
    v
}

/// The FORM row's tiles: the parts' (in song order) and the gaps' (with
/// their spans in beats).
pub(super) fn form_tiles(r: R, ctx: &Ctx, order: &[usize]) -> (Vec<R>, Vec<(R, f64, f64)>) {
    let gs = gaps(order, ctx);
    let mut items = Vec::with_capacity(order.len() + gs.len());
    let mut gi = 0;
    for k in 0..order.len() {
        while gi < gs.len() && gs[gi].0 == k {
            items.push(true);
            gi += 1;
        }
        items.push(false);
    }
    let all = layout(r, &items);
    let (mut parts, mut gr) = (Vec::new(), Vec::new());
    let mut gi = 0;
    for (t, g) in all.into_iter().zip(items) {
        if g {
            gr.push((t, gs[gi].1, gs[gi].2));
            gi += 1;
        } else {
            parts.push(t);
        }
    }
    (parts, gr)
}

/// A gap's length as text ("2 BARS", "1 BAR", seconds in free time).
fn gap_text(a: f64, b: f64, ctx: &Ctx) -> String {
    let tm = ctx.tm;
    if tm.free || ctx.project.free_time() {
        return format!("{:.0} S", b - a);
    }
    let n = ((b - a) / tm.bar_len(a).max(1e-6)).round().max(1.0);
    if n == 1.0 {
        "1 BAR".into()
    } else {
        format!("{n:.0} BARS")
    }
}

/// Whole bars of a span ("8 BARS"), or seconds in free time.
fn bars_text(p: &Part, ctx: &Ctx) -> String {
    let tm = ctx.tm;
    if tm.free || ctx.project.free_time() {
        return format!("{:.0} S", p.end - p.start);
    }
    let a = tm.bar_of(p.start).0;
    let b = tm.bar_of(p.end - 1e-6).0;
    let n = b - a + 1;
    if n == 1 {
        "1 BAR".into()
    } else {
        format!("{n} BARS")
    }
}

impl RecordView {
    /// Whether the FORM row shows: the song has parts and it is on.
    pub(super) fn form_shown(&self, ctx: &Ctx) -> bool {
        !self.parts_ui.form_off && !ctx.project.parts.is_empty()
    }

    /// The parts in song order (indexes into `project.parts`).
    fn form_order(ctx: &Ctx) -> Vec<usize> {
        let mut v: Vec<usize> = (0..ctx.project.parts.len()).collect();
        v.sort_by(|&a, &b| {
            ctx.project.parts[a]
                .start
                .total_cmp(&ctx.project.parts[b].start)
        });
        v
    }

    pub(super) fn draw_form(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        let r = g.form;
        c.rect(r, pal.inset, 1.0);
        c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.4);
        let order = Self::form_order(ctx);
        let (tiles, gap_tiles) = form_tiles(r, ctx, &order);
        // Song time no part covers: a dim mark with its length.
        for (gr, a, b) in &gap_tiles {
            c.rrect_stroke(gr.shrink(0.5), 3.0, pal.label, 0.55, 1.0);
            let txt = gap_text(*a, *b, ctx);
            let n: String = txt.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            c.text(
                Face::Sans,
                8.0,
                gr.cx(),
                gr.cy() - 5.0,
                Align::Center,
                pal.label,
                0.8,
                if n.is_empty() { "-" } else { &n },
            );
        }
        let drag = match &self.drag {
            Some(Drag::Form {
                id,
                x0,
                x,
                slot,
                copy,
            }) => Some((*id, *x0, *x, *slot, *copy)),
            _ => None,
        };
        for (k, (&i, tr)) in order.iter().zip(&tiles).enumerate() {
            let p = &ctx.project.parts[i];
            let col = w::track_color(p.color, pal);
            let live = ctx.status.part == i as i64;
            let moving = drag.is_some_and(|d| d.0 == p.id && !d.4 && d.3.is_some());
            c.rrect(
                *tr,
                3.0,
                col,
                if moving {
                    0.3
                } else if live {
                    0.95
                } else {
                    0.78
                },
            );
            if self.parts_ui.sel == Some(p.id) {
                c.rrect_stroke(*tr, 3.0, pal.text, 0.95, 1.5);
            }
            let ink = if col.luma() > 0.5 {
                Rgb(24, 22, 20)
            } else {
                Rgb::WHITE
            };
            // The number in the song, the name, the length when it fits.
            let num = format!("{}", k + 1);
            let nw = c.text_width(Face::Sans, 8.0, &num, 0.0);
            let bars = bars_text(p, ctx);
            let bw = c.text_width(Face::Sans, 8.0, &bars, 0.0);
            let room = tr.w - nw - 14.0;
            let show_bars = room - bw - 8.0 > c.text_width(Face::Sans, 10.0, &p.name, 0.5);
            if tr.w > nw + 10.0 {
                c.text(
                    Face::Sans,
                    8.0,
                    tr.x + 4.0,
                    tr.cy() - 5.0,
                    Align::Left,
                    ink,
                    0.6,
                    &num,
                );
            }
            let name = w::fit(
                c,
                Face::Sans,
                10.0,
                (room - if show_bars { bw + 6.0 } else { 0.0 }).max(0.0),
                &p.name,
            );
            c.text_spaced(
                Face::Sans,
                10.0,
                tr.x + nw + 9.0,
                tr.cy() - 6.0,
                Align::Left,
                ink,
                1.0,
                &name,
                0.5,
            );
            if show_bars {
                c.text(
                    Face::Sans,
                    8.0,
                    tr.right() - 5.0,
                    tr.cy() - 5.0,
                    Align::Right,
                    ink,
                    0.6,
                    &bars,
                );
            }
        }
        // What the row is for, after the tiles when there is room.
        let end = tiles.last().map(|t| t.right()).unwrap_or(r.x);
        if drag.is_none() && r.right() - end > 330.0 {
            c.text(
                Face::Sans,
                9.0,
                end + 12.0,
                r.cy() - 5.5,
                Align::Left,
                pal.label,
                0.8,
                "Drag a part to reorder the song, Alt+drag copies it, right-click for more",
            );
        }
        // A drag: where it goes in and a ghost under the mouse.
        let Some((id, x0, x, slot, copy)) = drag else {
            return;
        };
        let Some(k0) = order.iter().position(|&i| ctx.project.parts[i].id == id) else {
            return;
        };
        let p = &ctx.project.parts[order[k0]];
        if let Some(slot) = slot {
            let lx = if slot < tiles.len() {
                tiles[slot].x - 2.0
            } else {
                tiles.last().map(|t| t.right() + 1.0).unwrap_or(r.x)
            };
            c.rect(
                R::new(lx.floor() - 1.0, r.y + 1.0, 3.0, r.h - 2.0),
                pal.accent,
                0.95,
            );
        }
        let t0 = tiles[k0];
        let gx = (t0.x + (x - x0)).clamp(r.x, (r.right() - t0.w).max(r.x));
        let ghost = R::new(gx.round(), t0.y, t0.w, t0.h);
        c.rrect(ghost, 3.0, pal.inset, 1.0);
        c.rrect(ghost, 3.0, w::track_color(p.color, pal), 0.8);
        c.rrect_stroke(ghost, 3.0, pal.text, 0.9, 1.0);
        let label = if copy {
            format!("COPY {}", p.name)
        } else {
            p.name.clone()
        };
        w::text_in(
            c,
            ghost.shrink(5.0),
            Face::Sans,
            10.0,
            Align::Left,
            pal.text,
            1.0,
            &label,
        );
    }

    /// The tile under x (its place in the song order).
    fn form_hit(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<usize> {
        if !g.form.contains(x, y) {
            return None;
        }
        let order = Self::form_order(ctx);
        form_tiles(g.form, ctx, &order)
            .0
            .iter()
            .position(|t| x >= t.x - 1.5 && x < t.right() + 1.5)
            .map(|k| order[k])
    }

    /// The gap mark under x: (from, to) in beats.
    fn form_gap_hit(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(f64, f64)> {
        if !g.form.contains(x, y) {
            return None;
        }
        let order = Self::form_order(ctx);
        form_tiles(g.form, ctx, &order)
            .1
            .into_iter()
            .rev()
            .find(|t| x >= t.0.x && x < t.0.right())
            .map(|t| (t.1, t.2))
    }

    /// Where a dragged tile goes in: before tile `slot` (the count of
    /// tiles left of the mouse); None where it is now (a move).
    fn form_slot(g: &Geo, ctx: &Ctx, id: u32, x: f32, copy: bool) -> Option<usize> {
        let order = Self::form_order(ctx);
        let (tiles, _) = form_tiles(g.form, ctx, &order);
        let slot = tiles.iter().filter(|t| t.cx() < x).count();
        let k0 = order.iter().position(|&i| ctx.project.parts[i].id == id)?;
        (copy || (slot != k0 && slot != k0 + 1)).then_some(slot)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn form_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        if let (Some((a, _)), 1) = (self.form_gap_hit(g, ctx, x, y), button) {
            // A gap: the playhead goes there.
            out.push(Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat: a },
            }));
            out.push(Action::Redraw);
            return true;
        }
        let Some(i) = self.form_hit(g, ctx, x, y) else {
            if button == 3 {
                self.form_row_menu(x, y, out);
            }
            return true;
        };
        let p = ctx.project.parts[i].clone();
        self.part_pick(p.id, ctx, out);
        if button == 3 && m.mods.ctrl {
            self.open_color_menu(ColorOf::Part(p.id), x, y, out);
        } else if button == 3 {
            let items = self.part_menu(&p, ctx);
            self.open_menu(items, (x, y, 330.0), out);
        } else if double {
            let mut e = TextEdit::new(&p.name).with_max_len(24);
            e.select_all();
            self.rename = Some((Rename::Part(p.id), e, R::default()));
        } else if button == 1 {
            self.drag = Some(Drag::Form {
                id: p.id,
                x0: x,
                x,
                slot: None,
                copy: m.mods.alt,
            });
        }
        out.push(Action::Redraw);
        true
    }

    pub(super) fn form_dragged(&mut self, m: &Mouse, g: &Geo, ctx: &Ctx) {
        let Some(Drag::Form { id, x0, .. }) = self.drag else {
            return;
        };
        let copy = m.mods.alt;
        let slot = if (m.x - x0).abs() > CLICK_PX {
            Self::form_slot(g, ctx, id, m.x, copy)
        } else {
            None
        };
        self.drag = Some(Drag::Form {
            id,
            x0,
            x: m.x,
            slot,
            copy,
        });
    }

    /// A tile let go: the section moved or copied there, or (a click)
    /// the playhead to the part.
    pub(super) fn form_released(
        &mut self,
        id: u32,
        (x0, x): (f32, f32),
        slot: Option<usize>,
        copy: bool,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let order = Self::form_order(ctx);
        let Some(p) = ctx.project.parts.iter().find(|q| q.id == id) else {
            return;
        };
        let (start, end) = (p.start, p.end);
        match slot {
            Some(k) if (x - x0).abs() > CLICK_PX => {
                let to = match order.get(k) {
                    Some(&i) => ctx.project.parts[i].start,
                    None => order
                        .last()
                        .map(|&i| ctx.project.parts[i].end)
                        .unwrap_or(end),
                };
                if copy {
                    out.push(Action::Op(Op::CopyTime { start, end, to }));
                } else if to < start - 1e-6 || to > end + 1e-6 {
                    out.push(Action::Op(Op::MoveTime { start, end, to }));
                }
            }
            _ if (x - x0).abs() <= CLICK_PX => out.push(Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat: start },
            })),
            _ => {}
        }
    }

    /// The overview's and FORM row's menu: the row on or off.
    pub(super) fn form_row_menu(&mut self, x: f32, y: f32, out: &mut Vec<Action>) {
        let items = vec![(
            if self.parts_ui.form_off {
                "SHOW THE SONG FORM (THE PARTS AS TILES)".to_string()
            } else {
                "HIDE THE SONG FORM ROW".to_string()
            },
            MenuAct::Stack(StackAct::FormRow),
        )];
        self.open_menu(items, (x, y, 280.0), out);
    }

    pub(super) fn form_tip(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(String, R)> {
        let at = R::new(x - 4.0, y - 4.0, 8.0, 8.0);
        if let Some((a, b)) = self.form_gap_hit(g, ctx, x, y) {
            return Some((
                format!(
                    "A gap: {} of the song in no part (click to go there)",
                    gap_text(a, b, ctx).to_lowercase()
                ),
                at,
            ));
        }
        let t = match self.form_hit(g, ctx, x, y) {
            Some(_) => "The song's form: drag a part to reorder the song (all tracks come along), Alt+drag copies it; click selects (Ctrl+C, Ctrl+V, Ctrl+D, Delete); double-click renames; right-click: duplicate, repeat, delete",
            None => "FORM: the parts in song order; right-click to hide the row",
        };
        Some((t.to_string(), at))
    }

    /// A part clicked: it is the selected one (a clip selection goes so
    /// the keys reach the part).
    pub(super) fn part_pick(&mut self, id: u32, ctx: &Ctx, out: &mut Vec<Action>) {
        self.parts_ui.sel = Some(id);
        if !ctx.ui.clips.is_empty() {
            out.push(Action::SelectClips(Vec::new()));
        }
    }

    /// Copy a part: its section (every track) goes in again with Ctrl+V,
    /// here or (1.4.1) in another project opened in the same window.
    pub(super) fn part_copy(&mut self, id: u32, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(p) = ctx.project.parts.iter().find(|q| q.id == id) else {
            return;
        };
        self.parts_ui.clip = Some(id);
        self.parts_ui.cut = false;
        crate::ui::clipmenu::set_clipboard(Vec::new());
        let s = crate::arrange::take_section(ctx.project, p.start, p.end, &p.name, p.color);
        SECTION.with(|c| *c.borrow_mut() = Some((ctx.dir.to_path_buf(), s)));
        out.push(Action::Say(format!(
            "{} copied with every track: Ctrl+V puts it in at the play position, Ctrl+Shift+V over what is there",
            p.name
        )));
    }

    /// A part copied in another project, to paste here (1.4.1).
    fn foreign(ctx: &Ctx) -> Option<(std::path::PathBuf, crate::arrange::Section)> {
        SECTION
            .with(|c| c.borrow().clone())
            .filter(|(d, _)| d != ctx.dir)
    }

    /// The message that pastes a part from another project at `to`.
    fn paste_foreign(ctx: &Ctx, to: f64) -> Option<(String, ToEngine)> {
        let (from, s) = Self::foreign(ctx)?;
        Some((
            s.name.clone(),
            ToEngine::PasteSection {
                from,
                section: Box::new(s),
                to,
            },
        ))
    }

    /// The copied part, while it is still in the song.
    fn copied<'a>(&self, ctx: &'a Ctx) -> Option<&'a Part> {
        let id = self.parts_ui.clip?;
        ctx.project.parts.iter().find(|q| q.id == id)
    }

    /// Where Ctrl+V puts a part: the bar line at or before the playhead.
    fn paste_at(ctx: &Ctx) -> f64 {
        crate::arrange::bars_at(ctx.project, ctx.status.beat.max(0.0), 1).0
    }

    /// Paste rows for the empty PARTS row's menu (at bar `bar`).
    pub(super) fn paste_items(&self, bar: f64, ctx: &Ctx, items: &mut Vec<(String, MenuAct)>) {
        let n = ctx.tm.bar_of(bar).0 + 1;
        let Some(c) = self.copied(ctx) else {
            if let Some((name, m)) = Self::paste_foreign(ctx, bar) {
                items.insert(
                    0,
                    (
                        format!("PASTE {name} (FROM THE OTHER PROJECT) AT BAR {n}"),
                        MenuAct::Send(m),
                    ),
                );
            }
            return;
        };
        items.insert(
            0,
            (
                format!("PASTE {} AT BAR {n} (LATER BARS MOVE ON)", c.name),
                MenuAct::Do(Op::Batch {
                    ops: crate::arrange::paste_ops(c.start, c.end, bar, false),
                }),
            ),
        );
    }

    /// Paste rows for a part's menu: the copied part before, after or
    /// over it.
    pub(super) fn paste_at_part(&self, p: &Part, ctx: &Ctx, items: &mut Vec<(String, MenuAct)>) {
        let Some(c) = self.copied(ctx) else {
            for (label, to) in [("BEFORE", p.start), ("AFTER", p.end)] {
                if let Some((name, m)) = Self::paste_foreign(ctx, to) {
                    items.push((
                        format!("PASTE {name} (FROM THE OTHER PROJECT) {label} {}", p.name),
                        MenuAct::Send(m),
                    ));
                }
            }
            return;
        };
        let (cn, pn) = (&c.name, &p.name);
        for (label, to, over) in [
            (format!("PASTE {cn} BEFORE {pn}"), p.start, false),
            (format!("PASTE {cn} AFTER {pn}"), p.end, false),
            (format!("PASTE {cn} OVER {pn}"), p.start, true),
        ] {
            items.push((
                label,
                MenuAct::Do(Op::Batch {
                    ops: crate::arrange::paste_ops(c.start, c.end, to, over),
                }),
            ));
        }
    }

    /// The part keys: Ctrl+V with a copied part; Ctrl+C, Ctrl+D, Delete
    /// and Escape on the selected part (while no clip is selected).
    pub(super) fn part_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        if k.ctrl && !k.alt && ch == Some('v') && crate::ui::clipmenu::clipboard().is_empty() {
            if self.copied(ctx).is_none() {
                let to = Self::paste_at(ctx);
                if let Some((name, m)) = Self::paste_foreign(ctx, to) {
                    let n = ctx.tm.bar_of(to).0 + 1;
                    out.push(Action::Say(format!(
                        "{name} from the other project goes in at bar {n}"
                    )));
                    out.push(Action::Send(m));
                    return true;
                }
            }
            if let Some(c) = self.copied(ctx).cloned() {
                let to = Self::paste_at(ctx);
                let n = ctx.tm.bar_of(to).0 + 1;
                if self.parts_ui.cut {
                    // A cut part moves: its section goes to the bar, the gap
                    // it leaves closes (one undo step).
                    if to > c.start - 1e-6 && to < c.end + 1e-6 {
                        out.push(Action::Say(format!(
                            "Move the play position outside {} to put it there",
                            c.name
                        )));
                        return true;
                    }
                    self.parts_ui.clip = None;
                    self.parts_ui.cut = false;
                    out.push(Action::Say(format!("{} moved to bar {n}", c.name)));
                    out.push(Action::Op(Op::MoveTime {
                        start: c.start,
                        end: c.end,
                        to,
                    }));
                    return true;
                }
                out.push(Action::Say(format!(
                    "{} {} at bar {n}",
                    c.name,
                    if k.shift {
                        "pasted over what was there"
                    } else {
                        "pasted in"
                    }
                )));
                out.push(Action::Op(Op::Batch {
                    ops: crate::arrange::paste_ops(c.start, c.end, to, k.shift),
                }));
                return true;
            }
        }
        let Some(p) = self
            .parts_ui
            .sel
            .and_then(|id| ctx.project.parts.iter().find(|q| q.id == id))
            .cloned()
        else {
            self.parts_ui.sel = None;
            return false;
        };
        if !ctx.ui.clips.is_empty() {
            return false;
        }
        match (k.key, ch) {
            (Some(Key::Escape), _) => {
                self.parts_ui.sel = None;
                if self.parts_ui.cut {
                    self.parts_ui.cut = false;
                    self.parts_ui.clip = None;
                    out.push(Action::Say(format!("{} stays where it is", p.name)));
                }
                out.push(Action::Redraw);
            }
            (Some(Key::Delete), _) | (Some(Key::Backspace), _) if !k.ctrl && !k.alt => {
                self.parts_ui.sel = None;
                out.push(Action::Say(format!("{} and its bars deleted", p.name)));
                out.push(Action::Op(Op::DeleteTime {
                    start: p.start,
                    end: p.end,
                }));
            }
            (_, Some('c')) if k.ctrl && !k.alt && !k.shift => self.part_copy(p.id, ctx, out),
            (_, Some('x')) if k.ctrl && !k.alt && !k.shift => {
                self.part_copy(p.id, ctx, out);
                self.parts_ui.cut = true;
                out.retain(|a| !matches!(a, Action::Say(_)));
                out.push(Action::Say(format!(
                    "{} cut: Ctrl+V moves it to the play position (Escape keeps it where it is)",
                    p.name
                )));
            }
            (_, Some('d')) if k.ctrl && !k.alt && !k.shift => {
                out.push(Action::Op(Op::CopyTime {
                    start: p.start,
                    end: p.end,
                    to: p.end,
                }));
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(out: &[Action]) -> Vec<Op> {
        out.iter()
            .filter_map(|o| match o {
                Action::Op(op) => Some(op.clone()),
                _ => None,
            })
            .collect()
    }

    /// Down, moves and up (Alt held when `alt`): the actions.
    fn gesture(v: &mut RecordView, ctx: &Ctx, pts: &[(f32, f32)], alt: bool) -> Vec<Action> {
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let m = |ev: MouseEv, (x, y): (f32, f32)| Mouse {
            ev,
            x,
            y,
            mods: Mods {
                shift: false,
                ctrl: false,
                alt,
            },
        };
        let mut out = Vec::new();
        let down = MouseEv::Down {
            button: 1,
            double: false,
        };
        v.mouse(&m(down, pts[0]), r, ctx, &mut out);
        for &p in &pts[1..] {
            v.mouse(&m(MouseEv::Drag, p), r, ctx, &mut out);
        }
        v.mouse(
            &m(MouseEv::Up { button: 1 }, *pts.last().unwrap()),
            r,
            ctx,
            &mut out,
        );
        out
    }

    fn key(t: &str, ctrl: bool, shift: bool) -> KeyEvent {
        let mut k = KeyEvent::text(t);
        k.ctrl = ctrl;
        k.shift = shift;
        k
    }

    #[test]
    fn tiles_share_the_row_and_stop_at_a_width() {
        let r = R::new(100.0, 0.0, 1000.0, 24.0);
        let t = tiles(r, 3);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].w, TILE_MAX);
        assert!(t[1].x > t[0].right());
        let many = tiles(r, 40);
        assert!(many.last().unwrap().right() <= r.right());
        assert!(tiles(r, 0).is_empty());
    }

    /// Song time in no part shows as a gap mark between the tiles, and a
    /// click on it goes there.
    #[test]
    fn a_gap_between_parts_shows_in_the_form_row() {
        let dir = crate::ui::edit_tests::tmpdir("form-gap");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        fx.p.parts[1].start = 20.0;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let ctx = fx.ctx();
        let g = v.geo(r, &ctx);
        let order = RecordView::form_order(&ctx);
        let (t, gaps) = form_tiles(g.form, &ctx, &order);
        assert_eq!(t.len(), 4);
        assert_eq!(gaps.len(), 1);
        let (gr, a, b) = gaps[0];
        assert_eq!((a, b), (16.0, 20.0));
        assert!(gr.x > t[0].right() && gr.right() < t[1].x, "{gr:?} {t:?}");
        assert_eq!(gap_text(a, b, &ctx), "1 BAR");
        assert!(t.last().unwrap().right() <= g.form.right());
        // Contiguous parts have none.
        let mut fx2 = crate::ui::edit_tests::demo(&dir);
        fx2.ui.view = ViewId::Record;
        let c2 = fx2.ctx();
        assert!(form_tiles(g.form, &c2, &RecordView::form_order(&c2))
            .1
            .is_empty());
        // A click on the gap locates there.
        let mut out = Vec::new();
        let m = Mouse {
            x: gr.cx(),
            y: gr.cy(),
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            mods: Mods {
                shift: false,
                ctrl: false,
                alt: false,
            },
        };
        v.mouse(&m, r, &ctx, &mut out);
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat }
            }) if *beat == 16.0
        )));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_form_row_reorders_copies_and_the_part_keys_work() {
        let dir = crate::ui::edit_tests::tmpdir("form");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let ctx = fx.ctx();
        let g = v.geo(r, &ctx);
        assert!(g.form.h > 0.0, "the demo has parts: the FORM row shows");
        assert!(g.mini.bottom() <= g.form.y + 0.01 && g.form.bottom() <= g.ruler.y + 0.01);
        let parts = ctx.project.parts.clone();
        assert!(parts.len() >= 3);
        let t = tiles(g.form, parts.len());
        let y = g.form.cy();
        // The first part dragged after the third: moved to its end.
        let out = gesture(
            &mut v,
            &ctx,
            &[(t[0].cx(), y), (t[1].cx(), y), (t[2].right() - 2.0, y)],
            false,
        );
        assert_eq!(
            ops(&out),
            vec![Op::MoveTime {
                start: parts[0].start,
                end: parts[0].end,
                to: parts[2].end
            }]
        );
        // With Alt: a copy in front of the second.
        let out = gesture(
            &mut v,
            &ctx,
            &[(t[2].cx(), y), (t[1].cx(), y), (t[1].x + 2.0, y)],
            true,
        );
        assert_eq!(
            ops(&out),
            vec![Op::CopyTime {
                start: parts[2].start,
                end: parts[2].end,
                to: parts[1].start
            }]
        );
        // A click selects and locates; the keys then work on the part.
        let out = gesture(&mut v, &ctx, &[(t[1].cx(), y)], false);
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat }
            }) if *beat == parts[1].start
        )));
        assert_eq!(v.parts_ui.sel, Some(parts[1].id));
        let mut out = Vec::new();
        assert!(v.key(&key("d", true, false), &ctx, &mut out));
        assert_eq!(
            ops(&out),
            vec![Op::CopyTime {
                start: parts[1].start,
                end: parts[1].end,
                to: parts[1].end
            }]
        );
        let mut out = Vec::new();
        assert!(v.key(&key("c", true, false), &ctx, &mut out));
        assert_eq!(v.parts_ui.clip, Some(parts[1].id));
        // Paste: at the bar of the play position (0 here), in or over.
        let mut out = Vec::new();
        assert!(v.key(&key("v", true, false), &ctx, &mut out));
        assert_eq!(
            ops(&out),
            vec![Op::Batch {
                ops: crate::arrange::paste_ops(parts[1].start, parts[1].end, 0.0, false)
            }]
        );
        let mut out = Vec::new();
        assert!(v.key(&key("V", true, true), &ctx, &mut out));
        assert_eq!(
            ops(&out),
            vec![Op::Batch {
                ops: crate::arrange::paste_ops(parts[1].start, parts[1].end, 0.0, true)
            }]
        );
        let mut out = Vec::new();
        let mut del = KeyEvent::text("");
        del.key = Some(Key::Delete);
        assert!(v.key(&del, &ctx, &mut out));
        assert_eq!(
            ops(&out),
            vec![Op::DeleteTime {
                start: parts[1].start,
                end: parts[1].end
            }]
        );
        assert_eq!(v.parts_ui.sel, None);
        // A click in the tracks drops the selection: Delete is the clips' again.
        v.parts_ui.sel = Some(parts[0].id);
        let row = g.rows[0];
        let _ = gesture(&mut v, &ctx, &[(g.body.right() - 20.0, row.y + 4.0)], false);
        assert_eq!(v.parts_ui.sel, None);
        // Ctrl+X on a part: nothing goes yet; Ctrl+V moves the section to
        // the play position's bar (0 here) in one step.
        v.parts_ui.sel = Some(parts[2].id);
        let mut out = Vec::new();
        assert!(v.key(&key("x", true, false), &ctx, &mut out));
        assert!(ops(&out).is_empty());
        assert!(v.parts_ui.cut);
        let mut out = Vec::new();
        assert!(v.key(&key("v", true, false), &ctx, &mut out));
        assert_eq!(
            ops(&out),
            vec![Op::MoveTime {
                start: parts[2].start,
                end: parts[2].end,
                to: 0.0
            }]
        );
        assert!(!v.parts_ui.cut && v.parts_ui.clip.is_none());
        v.part_copy(parts[1].id, &ctx, &mut Vec::new());
        // The part menu has the new rows, the paste rows with a copied part.
        let items = v.part_menu(&parts[0], &ctx);
        let names: Vec<&str> = items.iter().map(|i| i.0.as_str()).collect();
        for want in ["DUPLICATE", "REPEAT x2", "REPEAT x4", "COPY", "PASTE"] {
            assert!(
                names.iter().any(|n| n.starts_with(want)),
                "{want}: {names:?}"
            );
        }
        // The overview's right-click hides the row.
        v.stack_act(&StackAct::FormRow, (0.0, 0.0), &ctx, &mut Vec::new());
        assert_eq!(v.geo(r, &ctx).form.h, 0.0);
    }

    /// 1.4.1: a part copied in one project pastes into another opened in
    /// the same window (the engine copies its media).
    #[test]
    fn a_copied_part_pastes_into_another_project() {
        let dir = crate::ui::edit_tests::tmpdir("form-a");
        let fx = crate::ui::edit_tests::demo(&dir);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let ctx = fx.ctx();
        let part = ctx.project.parts[1].clone();
        v.part_copy(part.id, &ctx, &mut Vec::new());
        // The other project: no such part in it.
        let dir2 = crate::ui::edit_tests::tmpdir("form-b");
        let mut fx2 = crate::ui::edit_tests::demo(&dir2);
        fx2.p.parts.clear();
        let mut v2 = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        v2.parts_ui.clip = v.parts_ui.clip;
        let ctx2 = fx2.ctx();
        let mut out = Vec::new();
        assert!(v2.key(&key("v", true, false), &ctx2, &mut out));
        let sent = out.iter().find_map(|a| match a {
            Action::Send(ToEngine::PasteSection { from, section, to }) => {
                Some((from.clone(), section.clone(), *to))
            }
            _ => None,
        });
        let (from, section, to) = sent.expect("a paste message");
        assert_eq!(from, dir);
        assert_eq!(section.name, part.name);
        assert!((section.len - (part.end - part.start)).abs() < 1e-9);
        assert!(!section.tracks.is_empty());
        assert_eq!(to, 0.0);
        // In its own project Ctrl+V stays the old paste.
        let mut out = Vec::new();
        assert!(v.key(&key("v", true, false), &ctx, &mut out));
        assert!(!out
            .iter()
            .any(|a| matches!(a, Action::Send(ToEngine::PasteSection { .. }))));
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
    }
}
