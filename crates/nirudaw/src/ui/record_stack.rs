//! Record's rows above the tracks beyond the ruler: the song overview
//! (SONG), the tempo map (TEMPO) and the parts as song sections (PARTS:
//! drag moves the music, Alt+drag copies it). The layout is
//! ui/lanes.rs; this is the drawing and the mouse for those rows.
use super::*;
use crate::ui::lanes::Tl;

/// Quick names for a part (right click, NAME).
pub(super) const PART_NAMES: [&str; 11] = [
    "INTRO",
    "VERSE",
    "PRE-CHORUS",
    "CHORUS",
    "POST-CHORUS",
    "BRIDGE",
    "SOLO",
    "BREAK",
    "DROP",
    "OUTRO",
    "END",
];

/// A quick name made unique among the song's parts: VERSE 1, VERSE 2,
/// CHORUS, CHORUS 2 (`skip`: the part being named).
pub(super) fn quick_name(parts: &[Part], base: &str, skip: Option<u32>) -> String {
    let same = |q: &&Part| {
        Some(q.id) != skip && {
            let n = q.name.trim().to_uppercase();
            n == base
                || n.strip_prefix(base)
                    .is_some_and(|r| r.trim().parse::<u32>().is_ok())
        }
    };
    let n = parts.iter().filter(same).count();
    if base == "VERSE" {
        format!("VERSE {}", n + 1)
    } else if n == 0 {
        base.to_string()
    } else {
        format!("{base} {}", n + 1)
    }
}

/// 1.11.0 nav: what a press on the SONG row's window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MiniMode {
    /// The window moves along (the view scrolls).
    Move,
    /// Its left edge: the start moves, the end stays (zoom).
    Start,
    /// Its right edge: the end moves, the start stays (zoom).
    End,
}

/// 1.11.0 nav: how near an edge of the SONG row's window (px) a press
/// takes that edge.
const MINI_EDGE: f32 = 4.0;

/// The text after a tab in a menu row is its key, drawn at the right.
pub(super) fn split_hint(name: &str) -> (&str, &str) {
    name.split_once('\t').unwrap_or((name, ""))
}

impl RecordView {
    pub(super) fn tl(&self, g: &Geo) -> Tl {
        Tl {
            x0: g.ruler.x,
            scroll: self.scroll_x,
            ppb: self.ppb,
        }
    }

    /// A part's block in the PARTS row (clipped to the row).
    pub(super) fn part_rect(&self, g: &Geo, p: &Part) -> R {
        let r = g.parts;
        let (x0, x1) = (self.x_of(g, p.start), self.x_of(g, p.end));
        let (px0, px1) = (x0.max(r.x).round(), x1.min(r.right()).round());
        R::new(px0, r.y + 2.0, px1 - px0 - 1.0, r.h - 4.0)
    }

    /// The loop button at the right of a wide enough part block.
    pub(super) fn part_loop_rect(&self, pr: R, p: &Part) -> Option<R> {
        let hold_w = if p.hold { 16.0 } else { 0.0 };
        (pr.w >= 64.0).then(|| R::new(pr.right() - hold_w - 18.0, pr.y + 2.0, 15.0, pr.h - 4.0))
    }

    /// Whether the loop is on exactly this part.
    pub(super) fn part_looped(ctx: &Ctx, p: &Part) -> bool {
        let l = &ctx.project.looping;
        l.on && (l.start - p.start).abs() < 1e-6 && (l.end - p.end).abs() < 1e-6
    }

    pub(super) fn draw_stack(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        for (row, _) in g.stack.rows.clone() {
            match row {
                TopRow::Mini => self.draw_mini(c, g, ctx),
                TopRow::Form => self.draw_form(c, g, ctx),
                TopRow::Ruler => self.draw_ruler(c, g, ctx),
                TopRow::Time => self.draw_time_row(c, g, ctx),
                TopRow::Tempo => self.draw_tempo(c, g, ctx),
                TopRow::Songs => self.draw_songs(c, g, ctx),
                TopRow::Parts => self.draw_parts(c, g, ctx),
                // Drawn after the tool column (its label sits there).
                TopRow::Lyrics => {}
            }
        }
        self.draw_section_drag(c, g, ctx);
    }

    /// 1.5.1 clock: the TIME row: minutes and seconds where they fall
    /// under the bars (ramps too), labels never closer than 56 px.
    fn draw_time_row(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        let r = g.time;
        c.gradient(
            r,
            0.0,
            pal.panel.mix(Rgb::BLACK, 0.16),
            pal.panel.mix(Rgb::BLACK, 0.26),
        );
        c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.5);
        let b0 = self.scroll_x.max(0.0);
        let b1 = self.beat_of(g, r.right());
        for t in crate::ui::clock::time_ticks(ctx.tm, b0, b1, r.w as f64, 56.0) {
            let x = self.x_of(g, t.beat).floor();
            if x < r.x - 1.0 || x > r.right() {
                continue;
            }
            match &t.label {
                Some(label) => {
                    c.rect(R::new(x, r.y + 2.0, 1.0, r.h - 3.0), pal.label, 0.55);
                    c.text(
                        Face::Mono,
                        8.0,
                        x + 3.0,
                        r.y + 2.0,
                        Align::Left,
                        pal.label,
                        0.95,
                        label,
                    );
                }
                None => c.rect(R::new(x, r.bottom() - 4.0, 1.0, 3.0), pal.label, 0.3),
            }
        }
    }

    // ------------------------------------------------------------ SONG

    /// The song's length the overview spans: the music, parts, markers
    /// and loop, and the view, with a few bars after.
    pub(super) fn song_len(&self, g: &Geo, ctx: &Ctx) -> f64 {
        let p = ctx.project;
        let mut e = p.end_beat(ctx.tm).max(p.looping.end);
        if let Some(m) = p.markers.last() {
            e = e.max(m.beat);
        }
        e = e.max(self.scroll_x + (g.ruler.w / self.ppb) as f64);
        (e + ctx.tm.bar_len(e) * 2.0).max(32.0)
    }

    fn mini_x(&self, g: &Geo, len: f64, beat: f64) -> f32 {
        let r = g.mini;
        r.x + 2.0 + (beat / len).clamp(0.0, 1.0) as f32 * (r.w - 4.0)
    }

    fn draw_mini(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        let r = g.mini;
        c.rect(r, pal.chassis_lo, 1.0);
        c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.45);
        let len = self.song_len(g, ctx);
        // Where there is music (every track's clips together).
        let mut spans: Vec<(f64, f64)> = ctx
            .project
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| (c.start, clip_end(c, ctx.tm))))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (a, b) in spans {
            match merged.last_mut() {
                Some(l) if a <= l.1 => l.1 = l.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        for (a, b) in merged {
            let (x0, x1) = (self.mini_x(g, len, a), self.mini_x(g, len, b));
            c.rect(
                R::new(x0, r.cy() - 1.5, (x1 - x0).max(1.0), 3.0),
                pal.label,
                0.5,
            );
        }
        // The parts: the song's form.
        for p in &ctx.project.parts {
            let (x0, x1) = (self.mini_x(g, len, p.start), self.mini_x(g, len, p.end));
            let pr = R::new(x0.round(), r.y + 2.0, (x1 - x0).round() - 1.0, r.h - 5.0);
            if pr.w < 1.0 {
                continue;
            }
            let col = w::track_color(p.color, pal);
            c.rrect(pr, 2.0, col, 0.8);
            if self.parts_ui.sel == Some(p.id) {
                c.rrect_stroke(pr.grow(1.0), 2.5, pal.text, 0.95, 1.0);
            }
            let tw = c.text_width(Face::Sans, 7.0, &p.name, 0.0);
            if pr.w > tw + 6.0 {
                let ink = if col.luma() > 0.5 {
                    Rgb(24, 22, 20)
                } else {
                    Rgb::WHITE
                };
                c.text(
                    Face::Sans,
                    7.0,
                    pr.cx(),
                    pr.y + 0.5,
                    Align::Center,
                    ink,
                    0.95,
                    &p.name,
                );
            }
        }
        // Markers and the loop.
        for m in &ctx.project.markers {
            let x = self.mini_x(g, len, m.beat).floor();
            let mc = m
                .color
                .map(|i| w::track_color(i, pal))
                .unwrap_or(pal.lcd_on);
            c.rect(R::new(x, r.bottom() - 5.0, 1.0, 4.0), mc, 0.9);
        }
        let lp = ctx.project.looping;
        if lp.end > lp.start {
            let (x0, x1) = (self.mini_x(g, len, lp.start), self.mini_x(g, len, lp.end));
            c.rect(
                R::new(x0, r.y, (x1 - x0).max(1.0), 2.0),
                pal.accent,
                if lp.on { 0.9 } else { 0.3 },
            );
        }
        // The part of the song the timeline shows (1.11.0 nav: a window
        // to drag, with grips on its edges to zoom).
        let (x0, x1) = self.mini_window(g, len);
        let fr = R::new(x0.floor(), r.y + 1.0, (x1 - x0).max(4.0).round(), r.h - 2.0);
        let dragging = match self.drag {
            Some(Drag::Mini { mode, .. }) => Some(mode),
            _ => None,
        };
        let hot = dragging.or(self.mini_hot);
        c.rect(
            fr,
            pal.text,
            if hot == Some(MiniMode::Move) {
                0.14
            } else {
                0.07
            },
        );
        c.rrect_stroke(fr, 2.0, pal.text, 0.7, 1.0);
        if fr.w >= 10.0 {
            for (mode, gx) in [
                (MiniMode::Start, fr.x + 1.0),
                (MiniMode::End, fr.right() - 3.0),
            ] {
                let lit = hot == Some(mode);
                c.rect(
                    R::new(gx, fr.y + 3.0, 2.0, (fr.h - 6.0).max(1.0)),
                    if lit { pal.accent } else { pal.text },
                    if lit { 1.0 } else { 0.55 },
                );
            }
        }
    }

    /// 1.11.0 nav: the window's edges in the SONG row (x) for a song of
    /// `len` beats.
    pub(super) fn mini_window(&self, g: &Geo, len: f64) -> (f32, f32) {
        let span = (g.ruler.w / self.ppb) as f64;
        (
            self.mini_x(g, len, self.scroll_x),
            self.mini_x(g, len, self.scroll_x + span),
        )
    }

    /// 1.11.0 nav: the beat under x in the SONG row (a song of `len`).
    fn mini_beat(&self, g: &Geo, len: f64, x: f32) -> f64 {
        let r = g.mini;
        (((x - r.x - 2.0) / (r.w - 4.0).max(1.0)) as f64).clamp(0.0, 1.0) * len
    }

    /// 1.11.0 nav: what a press at x on the SONG row takes: an edge of
    /// the window (within 4 px; a narrow window keeps its middle for
    /// moving), the window, or nothing (outside it: a jump).
    pub(super) fn mini_part(&self, g: &Geo, ctx: &Ctx, x: f32) -> Option<MiniMode> {
        let (x0, x1) = self.mini_window(g, self.song_len(g, ctx));
        let inner = if x1 - x0 >= 3.0 * MINI_EDGE {
            MINI_EDGE
        } else {
            0.0
        };
        if x >= x0 - MINI_EDGE && x <= x0 + inner {
            Some(MiniMode::Start)
        } else if x >= x1 - inner && x <= x1 + MINI_EDGE {
            Some(MiniMode::End)
        } else if x > x0 && x < x1 {
            Some(MiniMode::Move)
        } else {
            None
        }
    }

    /// 1.11.0 nav: a drag on the SONG row: the window moves with the
    /// mouse, or an edge moves and the zoom follows (the other edge
    /// stays; the zoom keeps within Record's limits).
    pub(super) fn mini_drag(&mut self, g: &Geo, mode: MiniMode, len: f64, anchor: f64, x: f32) {
        let b = self.mini_beat(g, len, x);
        let w = g.ruler.w.max(1.0);
        self.glide = None;
        match mode {
            MiniMode::Move => self.scroll_x = (b - anchor).max(0.0),
            MiniMode::Start => {
                let end = anchor;
                let ppb = (w / (end - b).max(1e-6) as f32).clamp(MIN_PPB, 480.0);
                self.ppb = ppb;
                self.scroll_x = (end - (w / ppb) as f64).max(0.0);
            }
            MiniMode::End => {
                let start = anchor;
                self.ppb = (w / (b - start).max(1e-6) as f32).clamp(MIN_PPB, 480.0);
                self.scroll_x = start;
            }
        }
    }

    /// The playhead in the overview (overlay).
    pub(super) fn mini_playhead(&self, c: &mut Canvas, g: &Geo, ctx: &Ctx, col: Rgb) -> Option<R> {
        if g.mini.h <= 0.0 {
            return None;
        }
        let x = self
            .mini_x(g, self.song_len(g, ctx), ctx.status.beat.max(0.0))
            .floor();
        let pr = R::new(x, g.mini.y + 1.0, 1.0, g.mini.h - 2.0);
        c.rect(pr, col, 0.95);
        Some(pr.grow(1.0))
    }

    /// The view centred on the beat under x in the overview.
    pub(super) fn mini_scroll(&mut self, g: &Geo, ctx: &Ctx, x: f32) {
        let r = g.mini;
        let len = self.song_len(g, ctx);
        let b = ((x - r.x - 2.0) / (r.w - 4.0).max(1.0)) as f64 * len;
        let span = (g.ruler.w / self.ppb) as f64;
        self.glide = None;
        self.scroll_x = (b - span * 0.5).max(0.0);
    }

    /// A press on the SONG row (1.11.0 nav): on the window it grabs it
    /// (a drag scrolls), on an edge it grabs that edge (a drag zooms),
    /// elsewhere the view jumps there (centred) and a drag goes on
    /// moving it; a double-click shows the whole song.
    pub(super) fn mini_down(
        &mut self,
        double: bool,
        g: &Geo,
        ctx: &Ctx,
        x: f32,
        out: &mut Vec<Action>,
    ) {
        if double {
            self.zoom_fit(g, ctx);
            self.hand_scrolled(ctx, out);
            out.push(Action::Redraw);
            return;
        }
        let len = self.song_len(g, ctx);
        let span = (g.ruler.w / self.ppb) as f64;
        let (mode, anchor) = match self.mini_part(g, ctx, x) {
            Some(MiniMode::Move) => (MiniMode::Move, self.mini_beat(g, len, x) - self.scroll_x),
            Some(MiniMode::Start) => (MiniMode::Start, self.scroll_x + span),
            Some(MiniMode::End) => (MiniMode::End, self.scroll_x),
            None => {
                self.mini_scroll(g, ctx, x);
                self.hand_scrolled(ctx, out);
                (MiniMode::Move, self.mini_beat(g, len, x) - self.scroll_x)
            }
        };
        self.drag = Some(Drag::Mini { mode, len, anchor });
        out.push(Action::Redraw);
    }

    // ------------------------------------------------------------ TEMPO

    fn draw_tempo(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let tl = self.tl(g);
        let pal = ctx.pal;
        match &self.drag {
            Some(Drag::Tempo { time, hit, .. }) => {
                let tm = TempoMap::new(time, ctx.project.sample_rate);
                tempo_lane::draw(c, g.tempo, &tl, time, &tm, pal, *hit);
                // The value being set, beside the point.
                let text = match *hit {
                    THit::Point(i) => time.tempo.get(i).map(|p| {
                        let (bar, cnt, _) = tm.bar_of(p.beat);
                        (
                            p.beat,
                            format!(
                                "{} BPM  BAR {}.{}",
                                tempo_lane::bpm_text(p.bpm),
                                bar + 1,
                                cnt + 1
                            ),
                        )
                    }),
                    THit::Meter(i) => time.meter.get(i).map(|m| {
                        let b = tm.next_bar_line(m.beat.max(0.0));
                        (
                            b,
                            format!("{}/{} FROM BAR {}", m.num, m.den, tm.bar_of(b).0 + 1),
                        )
                    }),
                    THit::Line(i) => time.tempo.get(i).map(|p| {
                        let to = time.tempo.get(i + 1).filter(|_| p.ramp);
                        let t = match to {
                            Some(q) => format!(
                                "{} TO {} BPM",
                                tempo_lane::bpm_text(p.bpm),
                                tempo_lane::bpm_text(q.bpm)
                            ),
                            None => format!("{} BPM", tempo_lane::bpm_text(p.bpm)),
                        };
                        (p.beat, t)
                    }),
                    THit::Empty => None,
                };
                if let Some((b, t)) = text {
                    let tw = c.text_width(Face::Sans, 9.0, &t, 0.0) + 10.0;
                    let x = (tl.x(b) + 10.0).min(g.tempo.right() - tw - 2.0);
                    let tr = R::new(x.round(), g.tempo.y + 3.0, tw.round(), g.tempo.h - 6.0);
                    w::on_top(tr.grow(1.0));
                    c.rrect(tr, 3.0, pal.chassis_hi, 0.97);
                    c.rrect_stroke(tr, 3.0, pal.accent, 1.0, 1.0);
                    w::text_in(
                        c,
                        tr.shrink(5.0),
                        Face::Sans,
                        9.0,
                        Align::Left,
                        pal.text,
                        1.0,
                        &t,
                    );
                }
            }
            _ => tempo_lane::draw(
                c,
                g.tempo,
                &tl,
                &ctx.project.time,
                ctx.tm,
                pal,
                self.tempo_hot,
            ),
        }
    }

    /// The bar line nearest to `beat`.
    fn near_bar(tm: &TempoMap, beat: f64) -> f64 {
        let (bar, _, _) = tm.bar_of(beat.max(0.0));
        let (a, b) = (tm.bar_start(bar), tm.bar_start(bar + 1));
        if beat - a <= b - beat {
            a
        } else {
            b
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tempo_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let tl = self.tl(g);
        let time = &ctx.project.time;
        let tm = ctx.tm;
        let hit = tempo_lane::hit(g.tempo, &tl, time, tm, x, y);
        let beat = tl.beat(x).max(0.0);
        let bar = tm.bar_start(tm.bar_of(beat).0);
        let bar_no = |b: f64| tm.bar_of(b).0 + 1;
        let meter_items = |at: f64, cur: Option<(u32, u32)>| -> Vec<(String, MenuAct)> {
            tempo_lane::METERS
                .iter()
                .map(|&(n, d)| {
                    let mark = if cur == Some((n, d)) { "> " } else { "  " };
                    (
                        format!("{mark}METER {n}/{d} FROM BAR {}", bar_no(at)),
                        MenuAct::Stack(StackAct::MeterSet(at, n, d)),
                    )
                })
                .collect()
        };
        // The line after a point: its menu is the point's; a
        // double-click on it adds a change as anywhere else.
        let hit = match hit {
            THit::Line(_) if double => THit::Empty,
            h => h,
        };
        if button == 3 {
            let point_items = |i: usize| -> Vec<(String, MenuAct)> {
                let p = time.tempo[i];
                let mut v = vec![(
                    format!(
                        "SET TEMPO ({} BPM)...\tdouble-click",
                        tempo_lane::bpm_text(p.bpm)
                    ),
                    MenuAct::Stack(StackAct::TempoType(i)),
                )];
                if i + 1 < time.tempo.len() {
                    v.push((
                        if p.ramp {
                            "RAMP TO THE NEXT TEMPO: ON (CLICK: JUMP)".to_string()
                        } else {
                            "RAMP TO THE NEXT TEMPO".to_string()
                        },
                        MenuAct::Stack(StackAct::TempoRamp(i)),
                    ));
                }
                if i > 0 {
                    v.push((
                        format!(
                            "DELETE THIS TEMPO CHANGE (BAR {})\tAlt+click",
                            bar_no(p.beat)
                        ),
                        MenuAct::Stack(StackAct::TempoDelete(i)),
                    ));
                }
                v
            };
            let items: Vec<(String, MenuAct)> = match hit {
                // On the line of a stretch: add a change here first, then
                // what the stretch's point offers.
                THit::Line(i) => {
                    let mut v = add_items(tm, bar, true);
                    v.extend(point_items(i));
                    v.extend(meter_items(bar, None));
                    v
                }
                THit::Point(i) => point_items(i),
                THit::Meter(i) => {
                    let mp = time.meter[i];
                    let at = tm.next_bar_line(mp.beat.max(0.0));
                    let mut v = meter_items(at, Some((mp.num, mp.den)));
                    v.push((
                        "OTHER SIGNATURE...\tdouble-click".to_string(),
                        MenuAct::Stack(StackAct::MeterNew(at)),
                    ));
                    if i > 0 {
                        v.push((
                            format!(
                                "DELETE THIS SIGNATURE CHANGE (BAR {})\tAlt+click",
                                bar_no(at)
                            ),
                            MenuAct::Stack(StackAct::MeterDelete(i)),
                        ));
                    }
                    v
                }
                THit::Empty => {
                    let mut v = add_items(tm, bar, true);
                    v.extend(meter_items(bar, None));
                    v
                }
            };
            self.open_menu(items, (x, y, 330.0), out);
            return true;
        }
        // Alt+click: the change goes (not the first tempo or meter).
        if m.mods.alt {
            match hit {
                THit::Point(i) if i > 0 => {
                    let mut t = time.clone();
                    t.tempo.remove(i);
                    out.push(Action::Op(Op::Retime {
                        time: t,
                        step: false,
                    }));
                }
                THit::Meter(i) if i > 0 => {
                    let mut t = time.clone();
                    t.meter.remove(i);
                    out.push(Action::Op(Op::Retime {
                        time: t,
                        step: false,
                    }));
                }
                _ => {}
            }
            out.push(Action::Redraw);
            return true;
        }
        match hit {
            THit::Point(i) if double => {
                let mut e = TextEdit::new(&tempo_lane::bpm_text(time.tempo[i].bpm)).with_max_len(7);
                e.select_all();
                self.rename = Some((Rename::Tempo(i), e, R::default()));
            }
            THit::Meter(i) if double => {
                let mp = time.meter[i];
                let mut e = TextEdit::new(&format!("{}/{}", mp.num, mp.den)).with_max_len(5);
                e.select_all();
                self.rename = Some((Rename::Meter(i), e, R::default()));
            }
            THit::Empty if double => {
                // On the nearest bar line (Shift: on the grid).
                let at = if m.mods.shift {
                    snap(beat, ctx, false)
                } else {
                    Self::near_bar(tm, beat)
                };
                self.new_tempo_field(at, false, ctx);
            }
            THit::Point(i) => {
                let p = time.tempo[i];
                self.drag = Some(Drag::Tempo {
                    time: time.clone(),
                    hit,
                    x0: x,
                    y0: y,
                    beat0: p.beat,
                    bpm0: p.bpm,
                    axis: 0,
                });
            }
            THit::Line(i) => {
                // Up or down only: the stretch's tempo.
                let p = time.tempo[i];
                self.drag = Some(Drag::Tempo {
                    time: time.clone(),
                    hit,
                    x0: x,
                    y0: y,
                    beat0: p.beat,
                    bpm0: p.bpm,
                    axis: 1,
                });
            }
            THit::Meter(i) if i > 0 => {
                let mp = time.meter[i];
                self.drag = Some(Drag::Tempo {
                    time: time.clone(),
                    hit,
                    x0: x,
                    y0: y,
                    beat0: tm.next_bar_line(mp.beat.max(0.0)),
                    bpm0: 0.0,
                    axis: 2,
                });
            }
            _ => {}
        }
        out.push(Action::Redraw);
        true
    }

    /// The field for a new tempo change at `beat` (on a bar line), with
    /// the tempo heard there; Return adds it (one undo step), Escape
    /// adds nothing.
    pub(super) fn new_tempo_field(&mut self, beat: f64, ramp: bool, ctx: &Ctx) {
        if let Some(i) = ctx
            .project
            .time
            .tempo
            .iter()
            .position(|p| (p.beat - beat).abs() < 1e-6)
        {
            // A change already there: type its tempo instead.
            let mut e =
                TextEdit::new(&tempo_lane::bpm_text(ctx.project.time.tempo[i].bpm)).with_max_len(7);
            e.select_all();
            self.rename = Some((Rename::Tempo(i), e, R::default()));
            return;
        }
        let bpm = (ctx.tm.bpm_at(beat) * 10.0).round() / 10.0;
        let mut e = TextEdit::new(&tempo_lane::bpm_text(bpm)).with_max_len(7);
        e.select_all();
        self.rename = Some((Rename::NewTempo(beat, ramp), e, R::default()));
    }

    /// The wheel over the TEMPO row: a tempo point or the line after it
    /// steps its tempo (1 BPM, Shift 0.1), a meter tag steps through the
    /// meters. Steps in a row are one undo step. False: not on one.
    pub(super) fn tempo_wheel(
        &mut self,
        m: &Mouse,
        dy: f32,
        g: &Geo,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        if !g.tempo.contains(m.x, m.y) || ctx.project.free_time() {
            return false;
        }
        let time = &ctx.project.time;
        let up = dy > 0.0;
        let t = match tempo_lane::hit(g.tempo, &self.tl(g), time, ctx.tm, m.x, m.y) {
            THit::Point(i) | THit::Line(i) => {
                let step = if m.mods.shift { 0.1 } else { 1.0 };
                let d = if up { step } else { -step };
                let mut t = time.clone();
                if let Some(p) = t.tempo.get_mut(i) {
                    p.bpm = ((p.bpm + d) * 10.0).round() / 10.0;
                    p.bpm = p.bpm.clamp(20.0, 300.0);
                }
                out.push(Action::Say(format!(
                    "Tempo {} BPM",
                    tempo_lane::bpm_text(t.tempo[i].bpm)
                )));
                t
            }
            THit::Meter(i) => {
                let mp = time.meter[i];
                let list = &tempo_lane::METERS;
                let at = list.iter().position(|&x| x == (mp.num, mp.den));
                let k = match (at, up) {
                    (Some(k), true) => (k + 1).min(list.len() - 1),
                    (Some(k), false) => k.saturating_sub(1),
                    (None, _) => 2,
                };
                let mut t = time.clone();
                t.meter[i].num = list[k].0;
                t.meter[i].den = list[k].1;
                out.push(Action::Say(format!(
                    "Signature {}/{}",
                    list[k].0, list[k].1
                )));
                t
            }
            THit::Empty => return false,
        };
        if &t != time {
            out.push(Action::Op(Op::Retime {
                time: t,
                step: true,
            }));
        }
        out.push(Action::Redraw);
        true
    }

    /// A tempo drag moved: the map as it would be.
    pub(super) fn tempo_dragged(&mut self, m: &Mouse, g: &Geo, ctx: &Ctx) {
        let Some(Drag::Tempo {
            hit,
            x0,
            y0,
            beat0,
            bpm0,
            mut axis,
            ..
        }) = self.drag.clone()
        else {
            return;
        };
        let (dx, dy) = (m.x - x0, m.y - y0);
        if axis == 0 && dx.abs().max(dy.abs()) > 3.0 {
            axis = if dy.abs() >= dx.abs() { 1 } else { 2 };
        }
        let tl = self.tl(g);
        let base = &ctx.project.time;
        let tm = ctx.tm;
        let time = match hit {
            THit::Point(i) => {
                let bpm = if axis == 1 {
                    let fine = m.mods.shift;
                    let v = bpm0 - dy as f64 * if fine { 0.1 } else { 0.5 };
                    if fine {
                        (v * 10.0).round() / 10.0
                    } else {
                        v.round()
                    }
                } else {
                    bpm0
                };
                let beat = if axis == 2 && i > 0 {
                    let b = tl.beat(m.x).max(0.0);
                    if m.mods.shift {
                        snap(b, ctx, false)
                    } else {
                        Self::near_bar(tm, b)
                    }
                } else {
                    beat0
                };
                tempo_lane::move_point(base, i, beat, bpm)
            }
            THit::Meter(i) => {
                let mut t = base.clone();
                let b = Self::near_bar(tm, tl.beat(m.x));
                let lo = base
                    .meter
                    .get(i.wrapping_sub(1))
                    .map(|q| q.beat + 1e-3)
                    .unwrap_or(0.0);
                let hi = base
                    .meter
                    .get(i + 1)
                    .map(|q| q.beat - 1e-3)
                    .unwrap_or(f64::MAX);
                if let Some(mp) = t.meter.get_mut(i) {
                    if b > lo && b < hi {
                        mp.beat = b;
                    }
                }
                t
            }
            THit::Line(i) => {
                let fine = m.mods.shift;
                let d = -dy as f64 * if fine { 0.1 } else { 0.5 };
                let d = if fine {
                    (d * 10.0).round() / 10.0
                } else {
                    d.round()
                };
                tempo_lane::shift_line(base, i, d)
            }
            THit::Empty => base.clone(),
        };
        self.drag = Some(Drag::Tempo {
            time,
            hit,
            x0,
            y0,
            beat0,
            bpm0,
            axis,
        });
    }

    // ------------------------------------------------------------ PARTS

    /// The part menu (right click on a part).
    pub(super) fn part_menu(&self, p: &Part, ctx: &Ctx) -> Vec<(String, MenuAct)> {
        let name = p.name.clone();
        let scene = ctx.project.scene(p.id);
        let mut items = vec![
            (
                "NAME: INTRO, VERSE, CHORUS ...".to_string(),
                MenuAct::Stack(StackAct::PartNames(p.id)),
            ),
            (
                "RENAME...\tdouble-click".to_string(),
                MenuAct::Stack(StackAct::PartRename(p.id)),
            ),
            (
                "COLOUR...\tCtrl+right-click".to_string(),
                MenuAct::Stack(StackAct::PartColor(p.id)),
            ),
            (
                if Self::part_looped(ctx, p) {
                    "LOOP OFF".to_string()
                } else {
                    format!("LOOP {name}\tclick the loop sign")
                },
                MenuAct::Stack(StackAct::PartLoop(p.id)),
            ),
            (
                if p.hold {
                    "HOLD IN LIVE: ON (CLICK: OFF)\tShift+click".to_string()
                } else {
                    "HOLD IN LIVE (LOOP UNTIL TOLD)\tShift+click".to_string()
                },
                MenuAct::Stack(StackAct::PartHold(p.id)),
            ),
            (
                format!(
                    "DUPLICATE {name} ({} AFTER IT)\tCtrl+D",
                    crate::arrange::free_name(&ctx.project.parts, &name)
                ),
                MenuAct::Do(Op::CopyTime {
                    start: p.start,
                    end: p.end,
                    to: p.end,
                }),
            ),
            (
                format!("REPEAT x2 ({name} 2 MORE TIMES)"),
                MenuAct::Do(Op::Batch {
                    ops: crate::arrange::repeat_ops(p.start, p.end, 3),
                }),
            ),
            (
                format!("REPEAT x4 ({name} 4 MORE TIMES)"),
                MenuAct::Do(Op::Batch {
                    ops: crate::arrange::repeat_ops(p.start, p.end, 5),
                }),
            ),
            (
                format!("COPY {name} (ALL TRACKS)\tCtrl+C"),
                MenuAct::Stack(StackAct::PartCopy(p.id)),
            ),
            (
                format!("INSERT 1 BAR BEFORE {name}"),
                MenuAct::Do(Op::InsertTime {
                    at: p.start,
                    len: crate::arrange::bars_at(ctx.project, p.start, 1).1,
                }),
            ),
            (
                format!("DELETE {name} AND ITS BARS (CLOSE THE GAP)\tDelete"),
                MenuAct::Do(Op::DeleteTime {
                    start: p.start,
                    end: p.end,
                }),
            ),
            (
                format!("DELETE THE PART {name} (KEEP THE BARS)"),
                MenuAct::Do(Op::SetParts {
                    parts: ctx
                        .project
                        .parts
                        .iter()
                        .filter(|q| q.id != p.id)
                        .cloned()
                        .collect(),
                }),
            ),
            (
                "SNAP: KEEP THE MIXER FOR THIS PART".to_string(),
                MenuAct::PartSnap(p.id),
            ),
        ];
        // Linked parts (1.5.0).
        self.link_items(p, ctx, &mut items);
        // A copied part goes in before, after or over this one.
        self.paste_at_part(p, ctx, &mut items);
        if scene.is_some_and(|s| s.snap.is_some()) {
            items.push(("FORGET THE SNAPSHOT".to_string(), MenuAct::PartClear(p.id)));
        }
        let bars = scene.map(|s| s.morph_bars).unwrap_or(0);
        items.push((
            match bars {
                0 => "MORPH IN: AT ONCE ...".to_string(),
                1 => "MORPH IN: 1 BAR ...".to_string(),
                b => format!("MORPH IN: {b} BARS ..."),
            },
            MenuAct::Stack(StackAct::PartMorphs(p.id)),
        ));
        items
    }

    /// Where a dragged section goes in: the bar line (or part edge, which
    /// pulls within 10 px) nearest the mouse; None inside the section.
    pub(super) fn section_to(
        &self,
        g: &Geo,
        ctx: &Ctx,
        p: &Part,
        x: f32,
        copy: bool,
    ) -> Option<f64> {
        let tl = self.tl(g);
        let free = ctx.project.free_time();
        let b = tl.beat(x).max(0.0);
        let mut to = if free {
            b.round()
        } else {
            Self::near_bar(ctx.tm, b)
        };
        let mut best = 10.0f32;
        for q in &ctx.project.parts {
            for e in [q.start, q.end] {
                let d = (tl.x(e) - x).abs();
                if d < best {
                    best = d;
                    to = e;
                }
            }
        }
        let eps = 1e-6;
        let inside = if copy {
            to > p.start + eps && to < p.end - eps
        } else {
            to > p.start - eps && to < p.end + eps
        };
        (!inside).then_some(to.max(0.0))
    }

    /// The section being dragged: where it goes in, a ghost of it.
    fn draw_section_drag(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let Some(Drag::Section {
            id,
            x0,
            x,
            to,
            copy,
        }) = self.drag.clone()
        else {
            return;
        };
        let Some(p) = ctx.project.parts.iter().find(|q| q.id == id) else {
            return;
        };
        let pal = ctx.pal;
        let tl = self.tl(g);
        let r = g.parts;
        // The ghost follows the mouse.
        let w = ((p.end - p.start) * self.ppb as f64) as f32;
        let gx = tl.x(p.start) + (x - x0);
        let ghost = R::new(gx.round(), r.y + 2.0, w.round().max(8.0), r.h - 4.0);
        let gx0 = ghost.x.max(r.x);
        let gx1 = ghost.right().min(r.right());
        if gx1 > gx0 {
            let gr = R::new(gx0, ghost.y, gx1 - gx0, ghost.h);
            c.rrect(gr, 3.0, w::track_color(p.color, pal), 0.6);
            c.rrect_stroke(gr, 3.0, pal.text, 0.9, 1.0);
            w::text_in(
                c,
                gr.shrink(5.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                0.9,
                &p.name,
            );
        }
        let Some(to) = to else { return };
        let lx = tl.x(to).floor();
        if lx < r.x - 1.0 || lx > r.right() + 1.0 {
            return;
        }
        let bottom = g.body.bottom();
        c.rect(
            R::new(lx - 1.0, g.ruler.y, 3.0, bottom - g.ruler.y),
            pal.accent,
            0.9,
        );
        let t = format!(
            "{} {} HERE",
            if copy { "COPY" } else { "MOVE" },
            p.name.to_uppercase()
        );
        let tw = c.text_width(Face::Sans, 9.0, &t, 0.0) + 12.0;
        let tx = if lx + 4.0 + tw > r.right() {
            lx - 4.0 - tw
        } else {
            lx + 4.0
        };
        let tag = R::new(tx.round(), r.y + 2.0, tw.round(), r.h - 4.0);
        w::on_top(tag.grow(1.0));
        c.rrect(tag, 3.0, pal.accent, 1.0);
        w::text_in(
            c,
            tag.shrink(6.0),
            Face::Sans,
            9.0,
            Align::Left,
            Rgb(20, 18, 16),
            1.0,
            &t,
        );
    }

    /// Run a menu row of the rows above (`at`: where the menu was).
    pub(super) fn stack_act(
        &mut self,
        act: &StackAct,
        at: (f32, f32),
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let p = ctx.project;
        let time = &p.time;
        let set_time = |t: Time, out: &mut Vec<Action>| {
            if &t != time {
                out.push(Action::Op(Op::Retime {
                    time: t,
                    step: false,
                }));
            }
        };
        let set_parts = |f: &dyn Fn(&mut Part), id: u32, out: &mut Vec<Action>| {
            let mut parts = p.parts.clone();
            if let Some(q) = parts.iter_mut().find(|q| q.id == id) {
                f(q);
            }
            out.push(Action::Op(Op::SetParts { parts }));
        };
        match *act {
            StackAct::PartName(id, base) => {
                let name = quick_name(&p.parts, base, Some(id));
                set_parts(&|q: &mut Part| q.name = name.clone(), id, out);
            }
            StackAct::PartNames(id) => {
                let mut items: Vec<(String, MenuAct)> = PART_NAMES
                    .iter()
                    .map(|n| {
                        (
                            quick_name(&p.parts, n, Some(id)),
                            MenuAct::Stack(StackAct::PartName(id, n)),
                        )
                    })
                    .collect();
                items.push((
                    "OTHER NAME...\tdouble-click".into(),
                    MenuAct::Stack(StackAct::PartRename(id)),
                ));
                self.open_menu(items, (at.0, at.1, 200.0), out);
            }
            StackAct::PartRename(id) => {
                if let Some(q) = p.parts.iter().find(|q| q.id == id) {
                    let mut e = TextEdit::new(&q.name).with_max_len(24);
                    e.select_all();
                    self.rename = Some((Rename::Part(id), e, R::default()));
                }
            }
            StackAct::PartColor(id) => self.open_color_menu(ColorOf::Part(id), at.0, at.1, out),
            StackAct::PartLoop(id) => {
                if let Some(q) = p.parts.iter().find(|q| q.id == id) {
                    let range = if Self::part_looped(ctx, q) {
                        Range {
                            on: false,
                            ..p.looping
                        }
                    } else {
                        Range {
                            on: true,
                            start: q.start,
                            end: q.end,
                        }
                    };
                    out.push(Action::Op(Op::SetLoop { range }));
                    out.push(Action::Say(if range.on {
                        format!("Loop: {}", q.name)
                    } else {
                        "Loop off".into()
                    }));
                }
            }
            StackAct::PartHold(id) => set_parts(&|q: &mut Part| q.hold = !q.hold, id, out),
            StackAct::PartMorphs(id) => {
                let bars = p.scene(id).map(|s| s.morph_bars).unwrap_or(0);
                let items: Vec<(String, MenuAct)> = [0u32, 1, 2, 4, 8, 16]
                    .into_iter()
                    .map(|b| {
                        let label = match b {
                            0 => "MORPH IN: AT ONCE".to_string(),
                            1 => "MORPH IN: 1 BAR".to_string(),
                            b => format!("MORPH IN: {b} BARS"),
                        };
                        let mark = if b == bars { "> " } else { "  " };
                        (format!("{mark}{label}"), MenuAct::PartMorph(id, b))
                    })
                    .collect();
                self.open_menu(items, (at.0, at.1, 200.0), out);
            }
            StackAct::NewPart(beat, base) => {
                let free = p.free_time();
                let tm = ctx.tm;
                let start = if free {
                    beat.floor()
                } else {
                    tm.bar_start(tm.bar_of(beat).0)
                };
                let len = if free { 30.0 } else { tm.bar_len(start) * 4.0 };
                let mut parts = p.parts.clone();
                if parts
                    .iter()
                    .any(|q| start >= q.start - 1e-6 && start < q.end - 1e-6)
                {
                    out.push(Action::Say("A part is already there".into()));
                    return;
                }
                let next = parts
                    .iter()
                    .map(|q| q.start)
                    .filter(|s| *s > start)
                    .fold(f64::MAX, f64::min);
                let id = p.next_id + 2000 + parts.len() as u32;
                parts.push(Part {
                    id,
                    name: quick_name(&p.parts, base, None),
                    start,
                    end: (start + len).min(next),
                    hold: false,
                    change: Change::Bar,
                    fade_ms: 0,
                    color: parts.len() as u8,
                });
                parts.sort_by(|a, b| a.start.total_cmp(&b.start));
                out.push(Action::Op(Op::SetParts { parts }));
            }
            StackAct::TempoAdd(beat) => set_time(tempo_lane::add_point(time, ctx.tm, beat).0, out),
            StackAct::TempoDelete(i) => {
                if i > 0 && i < time.tempo.len() {
                    let mut t = time.clone();
                    t.tempo.remove(i);
                    set_time(t, out);
                }
            }
            StackAct::TempoRamp(i) => {
                let mut t = time.clone();
                if let Some(q) = t.tempo.get_mut(i) {
                    q.ramp = !q.ramp;
                }
                set_time(t, out);
            }
            StackAct::TempoType(i) => {
                if let Some(q) = time.tempo.get(i) {
                    let mut e = TextEdit::new(&tempo_lane::bpm_text(q.bpm)).with_max_len(7);
                    e.select_all();
                    self.rename = Some((Rename::Tempo(i), e, R::default()));
                }
            }
            StackAct::MeterSet(beat, n, d) => {
                set_time(tempo_lane::set_meter(time, ctx.tm, beat, n, d), out)
            }
            StackAct::MeterDelete(i) => {
                if i > 0 && i < time.meter.len() {
                    let mut t = time.clone();
                    t.meter.remove(i);
                    set_time(t, out);
                }
            }
            StackAct::TempoNew(beat, ramp) => self.new_tempo_field(beat, ramp, ctx),
            StackAct::MeterNew(beat) => {
                let (n, d) = ctx.tm.meter_at(beat);
                let mut e = TextEdit::new(&format!("{n}/{d}")).with_max_len(5);
                e.select_all();
                self.rename = Some((Rename::NewMeter(beat), e, R::default()));
            }
            StackAct::PartCopy(id) => self.part_copy(id, ctx, out),
            StackAct::FormRow => self.parts_ui.form_off = !self.parts_ui.form_off,
            StackAct::PartLinks(id) => match self.link_menu(id, ctx) {
                Ok(items) => self.open_menu(items, (at.0, at.1, 420.0), out),
                Err(e) => out.push(Action::Say(e)),
            },
        }
        out.push(Action::Redraw);
    }

    /// The tip for the rows above the tracks.
    pub(super) fn stack_tip(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(String, R)> {
        let at = R::new(x - 4.0, y - 4.0, 8.0, 8.0);
        let say = |s: &str| Some((s.to_string(), at));
        // 1.5.1 clock: the position under the mouse as bar and time with
        // the tempo and signature there.
        if g.ruler.contains(x, y) || g.time.contains(x, y) {
            return say(&crate::ui::clock::pos_info(ctx.tm, self.beat_of(g, x)));
        }
        if g.mini.contains(x, y) {
            let end = ctx.project.end_beat(ctx.tm);
            return say(&format!(
                "The song: {}. Drag the window to scroll, its edges to zoom; click outside it to jump there; double-click shows it all; right-click: the FORM row",
                crate::ui::clock::length(ctx.tm, 0.0, end)
            ));
        }
        if g.form.contains(x, y) {
            return self.form_tip(g, ctx, x, y);
        }
        if g.tempo.contains(x, y) {
            return match tempo_lane::hit(g.tempo, &self.tl(g), &ctx.project.time, ctx.tm, x, y) {
                THit::Point(_) => say(
                    "Tempo change: drag up or down or turn the wheel (Shift fine), drag sideways along the bars (Shift: the grid); double-click types; Alt+click deletes; right-click: ramp, delete",
                ),
                THit::Meter(_) => say("Signature change: drag along the bars, the wheel or a double-click changes it, Alt+click deletes, right-click picks or deletes"),
                THit::Line(_) => say("Tempo line: drag up or down or turn the wheel to change this stretch (a ramp moves as a whole, Shift fine)"),
                THit::Empty => say("TEMPO: double-click adds a tempo change at the bar; right-click adds a tempo, ramp or signature change"),
            };
        }
        if g.parts.contains(x, y) {
            let p = ctx.project.parts.iter().find(|p| {
                let pr = self.part_rect(g, p);
                x >= pr.x && x < pr.right() + 1.0
            });
            return match p {
                Some(p) => {
                    let pr = self.part_rect(g, p);
                    if self.part_loop_rect(pr, p).is_some_and(|l| l.contains(x, y)) {
                        say("Loop this part (again: loop off)")
                    } else {
                        say(&format!(
                            "{}: {}. Drag moves the section and its music, Alt+drag copies it, Ctrl+drag moves only the part; edges resize; click selects (Ctrl+C, Ctrl+D, Delete); right-click: duplicate, repeat, names, loop, delete",
                            p.name,
                            crate::ui::clock::length(ctx.tm, p.start, p.end)
                        ))
                    }
                }
                None if ctx.project.parts.is_empty() => say(
                    "PARTS: double-click or right-click to add parts (INTRO, VERSE, CHORUS ...), then drag them to rearrange the song",
                ),
                None => say("Double-click or right-click to add a part here"),
            };
        }
        // 1.6.5 tracks: the empty SONGS and LYRICS rows are thin; their
        // tooltip says what they are for.
        if ctx.project.songs.is_empty() && g.songs.contains(x, y) {
            return say(crate::ui::songs_lane::HINT);
        }
        if ctx.project.lyrics.is_empty() && g.lyrics.contains(x, y) {
            return say(crate::ui::lyrics_lane::HINT);
        }
        None
    }
}

/// A typed tempo or meter: the Op it makes (None: not one).
pub(super) fn time_typed(what: &Rename, text: &str, ctx: &Ctx, out: &mut Vec<Action>) {
    let time = &ctx.project.time;
    match *what {
        Rename::Tempo(i) => match text.trim().replace(',', ".").parse::<f64>() {
            Ok(bpm) if (20.0..=300.0).contains(&bpm) && i < time.tempo.len() => {
                let t = tempo_lane::move_point(time, i, time.tempo[i].beat, bpm);
                out.push(Action::Op(Op::Retime {
                    time: t,
                    step: false,
                }));
            }
            _ => out.push(Action::Say("tempo: a number from 20 to 300".into())),
        },
        Rename::Meter(i) => match tempo_lane::parse_meter(text) {
            Some((n, d)) if i < time.meter.len() => {
                let mut t = time.clone();
                t.meter[i].num = n;
                t.meter[i].den = d;
                out.push(Action::Op(Op::Retime {
                    time: t,
                    step: false,
                }));
            }
            _ => out.push(Action::Say("meter: like 4/4, 3/4, 6/8 or 7/8".into())),
        },
        // 1.5.0 tempo
        Rename::NewTempo(beat, ramp) => match text.trim().replace(',', ".").parse::<f64>() {
            Ok(bpm) if (20.0..=300.0).contains(&bpm) => {
                let t = tempo_lane::new_change(time, ctx.tm, beat, bpm, ramp);
                if &t != time {
                    out.push(Action::Op(Op::Retime {
                        time: t,
                        step: false,
                    }));
                }
            }
            _ => out.push(Action::Say("tempo: a number from 20 to 300".into())),
        },
        Rename::NewMeter(beat) => match tempo_lane::parse_meter(text) {
            Some((n, d)) => {
                let t = tempo_lane::set_meter(time, ctx.tm, beat, n, d);
                if &t != time {
                    out.push(Action::Op(Op::Retime {
                        time: t,
                        step: false,
                    }));
                }
            }
            _ => out.push(Action::Say("meter: like 4/4, 3/4, 6/8 or 7/8".into())),
        },
        _ => {}
    }
}

/// The "add" rows of the tempo menus (the TEMPO row and the ruler) for
/// the bar at `bar` (a beat on a bar line).
/// `hint`: the row's double-click hint (the TEMPO row, not the ruler).
pub(super) fn add_items(tm: &TempoMap, bar: f64, hint: bool) -> Vec<(String, MenuAct)> {
    let n = tm.bar_of(bar).0 + 1;
    let tip = if hint { "\tdouble-click" } else { "" };
    vec![
        (
            format!("ADD TEMPO CHANGE AT BAR {n}...{tip}"),
            MenuAct::Stack(StackAct::TempoNew(bar, false)),
        ),
        (
            format!("ADD TEMPO RAMP TO BAR {n}..."),
            MenuAct::Stack(StackAct::TempoNew(bar, true)),
        ),
        (
            format!("ADD SIGNATURE CHANGE AT BAR {n}..."),
            MenuAct::Stack(StackAct::MeterNew(bar)),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_names_count_up() {
        let part = |id: u32, name: &str| Part {
            id,
            name: name.into(),
            start: 0.0,
            end: 4.0,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        };
        let parts = vec![part(1, "VERSE 1"), part(2, "CHORUS"), part(3, "PART 3")];
        assert_eq!(quick_name(&parts, "VERSE", None), "VERSE 2");
        assert_eq!(quick_name(&parts, "CHORUS", None), "CHORUS 2");
        // Naming the chorus itself again: it is the only one.
        assert_eq!(quick_name(&parts, "CHORUS", Some(2)), "CHORUS");
        assert_eq!(quick_name(&parts, "INTRO", None), "INTRO");
        assert_eq!(quick_name(&[], "VERSE", None), "VERSE 1");
        assert_eq!(split_hint("COPY\tAlt+drag"), ("COPY", "Alt+drag"));
    }
}
