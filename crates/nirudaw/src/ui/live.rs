//! The Live view (F4): the stage. Large, high-contrast type readable in
//! stage light: the part playing, the next one, bar and beat, the
//! progress through the part, time, tempo, CPU and xruns, hold and the
//! pending change, the parts as big tiles, a red record button (off until
//! pressed) and panic (docs/NIRUDAW-DESIGN.md, 8 and 11). Live only
//! plays: parts are edited in Record.
use super::edit::track_color;
use super::edit_draw::fit_text;
use super::view::{Action, Ctx, Mouse, MouseEv, View};
use crate::ipc::{LiveCmd, ToEngine, TransportCmd};
use crate::model::{Change, Part, PartScene};
use crate::tempo::format_secs;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};

const RED: Rgb = Rgb(222, 44, 36);

/// A control of the Live view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveHit {
    Part(usize),
    Play,
    Prev,
    Next,
    Hold,
    Record,
    Panic,
}

/// Where everything is.
#[derive(Clone, Debug, Default)]
pub struct LiveGeo {
    pub now: R,
    pub side: R,
    pub progress: R,
    pub bar: R,
    pub tiles: Vec<R>,
    pub buttons: Vec<(LiveHit, R)>,
}

#[derive(Default)]
pub struct LiveView {
    hover: Option<LiveHit>,
    pressed: Option<LiveHit>,
}

impl LiveView {
    pub fn new() -> LiveView {
        LiveView::default()
    }

    /// The layout of `r` with `parts` tiles.
    pub fn layout(r: R, parts: usize) -> LiveGeo {
        let pad = (r.w * 0.015).clamp(10.0, 28.0);
        let inner = r.shrink(pad);
        let side_w = (inner.w * 0.34).clamp(260.0, 620.0);
        let bar_h = (inner.h * 0.11).clamp(56.0, 120.0);
        let rows = parts.div_ceil(6).clamp(1, 3);
        let tile_h = (inner.h * 0.11).clamp(54.0, 120.0);
        let tiles_h = rows as f32 * tile_h + (rows as f32 - 1.0) * 8.0;
        let top_h = inner.h - bar_h - tiles_h - 22.0 - 2.0 * pad;
        let now = R::new(inner.x, inner.y, inner.w - side_w - pad, top_h);
        let side = R::new(now.right() + pad, inner.y, side_w, top_h);
        let progress = R::new(inner.x, now.bottom() + pad * 0.6, inner.w, 22.0);
        let bar = R::new(inner.x, progress.bottom() + pad * 0.8, inner.w, bar_h);
        let ty = bar.bottom() + pad;
        let cols = parts.clamp(1, 6);
        let tw = (inner.w - (cols as f32 - 1.0) * 8.0) / cols as f32;
        let tiles = (0..parts.min(18))
            .map(|i| {
                let (row, col) = (i / 6, i % 6);
                R::new(
                    inner.x + col as f32 * (tw + 8.0),
                    ty + row as f32 * (tile_h + 8.0),
                    tw,
                    tile_h,
                )
            })
            .collect();
        // The button bar: transport at the left, panic and record right.
        let bh = bar.h;
        let bw = (bh * 1.5).clamp(90.0, 170.0);
        let mut buttons = Vec::new();
        let mut x = bar.x;
        for hit in [LiveHit::Play, LiveHit::Prev, LiveHit::Next, LiveHit::Hold] {
            buttons.push((hit, R::new(x, bar.y, bw, bh)));
            x += bw + 8.0;
        }
        let rec_w = (bh * 2.6).clamp(160.0, 320.0);
        let rec = R::new(bar.right() - rec_w, bar.y, rec_w, bh);
        buttons.push((LiveHit::Record, rec));
        buttons.push((LiveHit::Panic, R::new(rec.x - 8.0 - bw, bar.y, bw, bh)));
        LiveGeo {
            now,
            side,
            progress,
            bar,
            tiles,
            buttons,
        }
    }

    /// What is at (x, y).
    pub fn hit(r: R, parts: usize, x: f32, y: f32) -> Option<LiveHit> {
        let g = Self::layout(r, parts);
        if let Some(i) = g.tiles.iter().position(|t| t.contains(x, y)) {
            return Some(LiveHit::Part(i));
        }
        g.buttons
            .iter()
            .find(|(_, b)| b.contains(x, y))
            .map(|(h, _)| *h)
    }

    fn act(&self, hit: LiveHit, ctx: &Ctx, out: &mut Vec<Action>) {
        let live = |cmd| Action::Send(ToEngine::Live { cmd });
        match hit {
            LiveHit::Part(i) => out.push(live(LiveCmd::Go { index: i })),
            LiveHit::Play => out.push(Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Toggle,
            })),
            LiveHit::Prev => out.push(live(LiveCmd::Prev)),
            LiveHit::Next => out.push(live(LiveCmd::Next)),
            LiveHit::Hold => out.push(live(LiveCmd::Hold)),
            LiveHit::Record => {
                let on = !ctx.status.live_recording;
                out.push(live(LiveCmd::Record { on }));
                out.push(Action::Say(
                    if on {
                        "Live recording ON: every track and the master record"
                    } else {
                        "Live recording off"
                    }
                    .into(),
                ));
            }
            LiveHit::Panic => {
                out.push(Action::Send(ToEngine::Panic));
                out.push(Action::Say("Panic: all notes off".into()));
            }
        }
    }

    /// The part playing (Status.part), or the one under the playhead.
    fn current(ctx: &Ctx) -> Option<usize> {
        let parts = &ctx.project.parts;
        if ctx.status.part >= 0 && (ctx.status.part as usize) < parts.len() {
            return Some(ctx.status.part as usize);
        }
        let b = ctx.status.beat;
        parts.iter().position(|p| b >= p.start && b < p.end)
    }

    fn next(ctx: &Ctx, cur: Option<usize>) -> Option<usize> {
        let n = ctx.project.parts.len();
        if ctx.status.next_part >= 0 && (ctx.status.next_part as usize) < n {
            return Some(ctx.status.next_part as usize);
        }
        cur.map(|c| c + 1).filter(|&i| i < n)
    }

    /// Whether the current part holds (loops until told to go on).
    fn holding(ctx: &Ctx, cur: Option<usize>) -> bool {
        cur.and_then(|i| ctx.project.parts.get(i))
            .is_some_and(|p| p.hold)
    }

    /// The pending change as the stage reads it.
    pub fn pending_text(ctx: &Ctx) -> Option<String> {
        let at = ctx.status.change_at?;
        let cur = Self::current(ctx);
        let nxt = Self::next(ctx, cur).and_then(|i| ctx.project.parts.get(i));
        let fade = cur
            .and_then(|i| ctx.project.parts.get(i))
            .filter(|p| p.change == Change::Now && p.fade_ms > 0)
            .map(|p| p.fade_ms);
        let what = nxt
            .map(|p| p.name.to_uppercase())
            .unwrap_or_else(|| "END".into());
        Some(match fade {
            Some(ms) => format!("{what}: CROSSFADE {ms} MS"),
            None => {
                let (bar, _, _) = ctx.tm.bar_of(at + 1e-9);
                format!("{what} AT BAR {}", bar + 1)
            }
        })
    }

    fn draw_all(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let st = ctx.status;
        let parts = &ctx.project.parts;
        let g = Self::layout(r, parts.len());
        // Stage colours: near black on dark themes, paper on light ones;
        // text at full contrast.
        let (bg, fg, dim) = stage_colors(pal);
        super::edit_draw::fast_rect(c, r, bg, 1.0);
        let cur = Self::current(ctx);
        let nxt = Self::next(ctx, cur);
        let part: Option<&Part> = cur.and_then(|i| parts.get(i));
        // The part playing, huge.
        let now = g.now;
        label(c, now.x, now.y, "NOW", dim);
        let name = part.map(|p| p.name.to_uppercase()).unwrap_or_else(|| {
            if parts.is_empty() {
                "NO PARTS".into()
            } else {
                "-".into()
            }
        });
        let big = (now.h * 0.42).clamp(40.0, 220.0);
        let (s, t) = fit_text(c, Face::Sans, big, 28.0, now.w, &name);
        bold(c, s, now.x, now.y + 16.0, Align::Left, fg, &t);
        let mut y = now.y + 16.0 + s * 1.12;
        // Next part.
        let ns = (now.h * 0.13).clamp(18.0, 64.0);
        let ntext = nxt
            .and_then(|i| parts.get(i))
            .map(|p| p.name.to_uppercase())
            .unwrap_or_else(|| "END".into());
        let lw = c.text_spaced(
            Face::Sans,
            ns * 0.5,
            now.x,
            y + ns * 0.3,
            Align::Left,
            dim,
            1.0,
            "NEXT",
            2.0,
        );
        let (s2, t2) = fit_text(c, Face::Sans, ns, 14.0, now.w - lw - 16.0, &ntext);
        bold(
            c,
            s2,
            now.x + lw + 16.0,
            y,
            Align::Left,
            fg.mix(bg, 0.15),
            &t2,
        );
        y += ns * 1.25;
        // The pending change or hold.
        let ps = (now.h * 0.10).clamp(16.0, 48.0);
        if let Some(p) = Self::pending_text(ctx) {
            let (s3, t3) = fit_text(c, Face::Sans, ps, 12.0, now.w, &format!("CHANGE: {p}"));
            bold(c, s3, now.x, y, Align::Left, pal.accent, &t3);
        } else if Self::holding(ctx, cur) && st.playing {
            bold(
                c,
                ps,
                now.x,
                y,
                Align::Left,
                pal.accent,
                "HOLDING: NEXT WHEN YOU SAY",
            );
        }
        // The side: bar.beat, bar in part, time, tempo, CPU, xruns.
        self.draw_side(c, g.side, ctx, part, fg, dim);
        // Progress through the part.
        let pr = g.progress;
        c.rrect(pr, 4.0, fg, 0.12);
        if let Some(p) = part {
            let len = (p.end - p.start).max(1e-9);
            let f = ((st.beat - p.start) / len).clamp(0.0, 1.0) as f32;
            c.rrect(
                R::new(pr.x, pr.y, pr.w * f, pr.h),
                4.0,
                part_color(p, pal),
                1.0,
            );
            // Bar ticks.
            let mut b = p.start;
            let mut guard = 0;
            while b < p.end && guard < 512 {
                let x = pr.x + ((b - p.start) / len) as f32 * pr.w;
                c.rect(R::new(x.round(), pr.y, 1.0, pr.h), bg, 0.6);
                b += ctx.tm.bar_len(b).max(0.25);
                guard += 1;
            }
        }
        // Buttons.
        for &(hit, b) in &g.buttons {
            self.draw_button(c, b, hit, ctx, fg, bg, dim);
        }
        // Part tiles.
        for (i, t) in g.tiles.iter().enumerate() {
            let p = &parts[i];
            let pc = part_color(p, pal);
            let is_cur = cur == Some(i);
            let is_next = nxt == Some(i) && !is_cur;
            let hover = self.hover == Some(LiveHit::Part(i));
            c.rrect(
                *t,
                6.0,
                if is_cur { pc } else { fg },
                if is_cur {
                    1.0
                } else if hover {
                    0.16
                } else {
                    0.08
                },
            );
            c.rrect(R::new(t.x, t.y, 6.0, t.h), 3.0, pc, 1.0);
            if is_next {
                c.rrect_stroke(t.shrink(1.5), 6.0, pal.accent, 1.0, 3.0);
            }
            let tc = if is_cur { on_color(pc) } else { fg };
            let num = if i < 9 {
                format!("{}", i + 1)
            } else {
                String::new()
            };
            let ns = (t.h * 0.22).clamp(11.0, 20.0);
            c.text(
                Face::Sans,
                ns,
                t.x + 14.0,
                t.y + 6.0,
                Align::Left,
                tc,
                0.7,
                &num,
            );
            if p.hold {
                c.text_spaced(
                    Face::Sans,
                    ns * 0.75,
                    t.right() - 10.0,
                    t.y + 8.0,
                    Align::Right,
                    tc,
                    0.7,
                    "HOLD",
                    1.0,
                );
            }
            // Part morphing: the glide in, and a dot for a snapshot.
            if let Some(sc) = ctx.project.scene(p.id) {
                let tag = match sc.morph_bars {
                    0 => String::new(),
                    1 => "MORPH 1 BAR".to_string(),
                    b => format!("MORPH {b} BARS"),
                };
                let y = t.y + 8.0 + ns;
                if !tag.is_empty() {
                    c.text_spaced(
                        Face::Sans,
                        ns * 0.6,
                        t.right() - 10.0,
                        y,
                        Align::Right,
                        tc,
                        0.6,
                        &tag,
                        1.0,
                    );
                }
                if sc.snap.is_some() {
                    c.circle(t.x + 14.0 + ns * 1.4, t.y + 6.0 + ns * 0.55, 3.0, tc, 0.7);
                }
            }
            let s = (t.h * 0.34).clamp(14.0, 40.0);
            let (s, name) = fit_text(c, Face::Sans, s, 11.0, t.w - 28.0, &p.name.to_uppercase());
            bold(
                c,
                s,
                t.x + 14.0,
                t.bottom() - s * 1.25 - 6.0,
                Align::Left,
                tc,
                &name,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_side(
        &self,
        c: &mut Canvas,
        side: R,
        ctx: &Ctx,
        part: Option<&Part>,
        fg: Rgb,
        dim: Rgb,
    ) {
        let st = ctx.status;
        let tm = ctx.tm;
        c.rrect(side, 8.0, fg, 0.05);
        let x = side.x + 18.0;
        let w = side.w - 36.0;
        label(c, x, side.y + 10.0, "BAR . BEAT", dim);
        let (bar, count, _) = tm.bar_of(st.beat.max(0.0));
        let pos = if tm.free {
            format_secs(tm.beat_to_secs(st.beat.max(0.0)))
        } else {
            format!("{}.{}", bar + 1, count + 1)
        };
        // The big clock in the stage's own light face: figures about a
        // third of the side tall, narrower when the side is.
        let want = side.h * 0.34 / 0.72;
        let at1 = c.text_width(Face::Sans, 100.0, &pos, 0.0) / 100.0;
        let size = want.min(w / at1.max(0.1)).clamp(20.0, 220.0);
        c.text(
            Face::Sans,
            size,
            x - size * 0.04,
            side.y + 24.0,
            Align::Left,
            fg,
            1.0,
            &pos,
        );
        let mut y = side.y + 24.0 + size * 1.02 + 8.0;
        let row = |c: &mut Canvas, y: f32, k: &str, v: &str, s: f32| {
            c.text_spaced(
                Face::Sans,
                (s * 0.55).min(24.0),
                x,
                y + s * 0.5,
                Align::Left,
                dim,
                1.0,
                k,
                1.5,
            );
            let (vs, vt) = fit_text(c, Face::Sans, s, 12.0, w * 0.64, v);
            bold(c, vs, x + w, y + (s - vs) * 0.6, Align::Right, fg, &vt);
        };
        // Four rows fill what is left (the mirror line at the bottom).
        let s = ((side.bottom() - y - 34.0) / 4.0 / 1.2).clamp(14.0, 84.0);
        if let Some(p) = part {
            let bars = |b: f64| tm.bar_of(b + 1e-9).0;
            let total = (bars(p.end - 1e-6) - bars(p.start) + 1).max(1);
            let at = (bars(st.beat) - bars(p.start) + 1).clamp(1, total);
            row(c, y, "IN PART", &format!("{at} / {total}"), s);
        } else {
            row(c, y, "IN PART", "-", s);
        }
        y += s * 1.2;
        row(
            c,
            y,
            "TIME",
            &stage_secs(tm.beat_to_secs(st.beat.max(0.0))),
            s,
        );
        y += s * 1.2;
        let (n, d) = tm.meter_at(st.beat.max(0.0));
        let tempo = if tm.free {
            "FREE".to_string()
        } else {
            format!("{:.0} BPM  {n}/{d}", tm.bpm_at(st.beat.max(0.0)))
        };
        row(c, y, "TEMPO", &tempo, s);
        y += s * 1.2;
        let ss = (s * 0.75).min(34.0);
        let cpu = format!("CPU {:.0}%", st.cpu * 100.0);
        let xr = format!("XRUN {}", st.xruns);
        let cpu_col = if st.cpu > 0.8 { RED } else { fg };
        c.text_spaced(Face::Sans, ss, x, y, Align::Left, cpu_col, 1.0, &cpu, 1.0);
        let xcol = if st.xruns > 0 { RED } else { fg };
        c.text_spaced(Face::Sans, ss, x + w, y, Align::Right, xcol, 1.0, &xr, 1.0);
        // Mirroring: FOLLOWING ..., LEADER LOST.
        if !st.mirror.is_empty() {
            let lost = st.mirror.contains("LOST");
            let col = if lost { RED } else { dim };
            let (ms, mt) = fit_text(c, Face::Sans, 15.0, 10.0, w, &st.mirror.to_uppercase());
            if lost {
                bold(
                    c,
                    ms,
                    x,
                    side.bottom() - ms * 1.2 - 10.0,
                    Align::Left,
                    col,
                    &mt,
                );
            } else {
                c.text_spaced(
                    Face::Sans,
                    ms,
                    x,
                    side.bottom() - ms * 1.2 - 10.0,
                    Align::Left,
                    col,
                    1.0,
                    &mt,
                    1.0,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &self,
        c: &mut Canvas,
        b: R,
        hit: LiveHit,
        ctx: &Ctx,
        fg: Rgb,
        bg: Rgb,
        dim: Rgb,
    ) {
        let st = ctx.status;
        let pal = ctx.pal;
        let hover = self.hover == Some(hit);
        let down = self.pressed == Some(hit);
        let cur = Self::current(ctx);
        let s = (b.h * 0.26).clamp(13.0, 30.0);
        match hit {
            LiveHit::Record => {
                let on = st.live_recording;
                if on {
                    c.rrect(b, 10.0, RED, 1.0);
                } else {
                    c.rrect(b, 10.0, RED, if hover { 0.22 } else { 0.12 });
                    c.rrect_stroke(b.shrink(1.5), 10.0, RED, 1.0, 3.0);
                }
                let dot_r = b.h * 0.22;
                let cx = b.x + b.h * 0.5;
                c.circle(cx, b.cy(), dot_r, if on { Rgb::WHITE } else { RED }, 1.0);
                let tc = if on { Rgb::WHITE } else { fg };
                let tx = cx + dot_r + 14.0;
                if on {
                    bold(c, s, tx, b.cy() - s * 1.15, Align::Left, tc, "RECORDING");
                    let t = format_secs(st.rec_seconds as f64);
                    let t = t.split('.').next().unwrap_or("").to_string();
                    bold(c, s, tx, b.cy() + 2.0, Align::Left, tc, &t);
                } else {
                    bold(c, s, tx, b.cy() - s * 1.15, Align::Left, tc, "REC OFF");
                    c.text_spaced(
                        Face::Sans,
                        s * 0.55,
                        tx,
                        b.cy() + 6.0,
                        Align::Left,
                        dim,
                        1.0,
                        "PRESS R",
                        1.5,
                    );
                }
            }
            _ => {
                let lit = match hit {
                    LiveHit::Play => st.playing,
                    LiveHit::Hold => Self::holding(ctx, cur),
                    _ => false,
                };
                let a = if down {
                    0.30
                } else if hover {
                    0.18
                } else {
                    0.10
                };
                c.rrect(
                    b,
                    10.0,
                    if lit { pal.accent } else { fg },
                    if lit { 1.0 } else { a },
                );
                let tc = if lit { on_color(pal.accent) } else { fg };
                let (t, k) = match hit {
                    LiveHit::Play => (if st.playing { "STOP" } else { "PLAY" }, "SPACE"),
                    LiveHit::Prev => ("PREV", "LEFT"),
                    LiveHit::Next => ("NEXT", "RIGHT"),
                    LiveHit::Hold => ("HOLD", "H"),
                    LiveHit::Panic => ("PANIC", "CTRL+ESC"),
                    _ => ("", ""),
                };
                let tc = if hit == LiveHit::Panic {
                    fg.mix(RED, 0.35)
                } else {
                    tc
                };
                bold(c, s, b.cx(), b.cy() - s * 0.95, Align::Center, tc, t);
                c.text_spaced(
                    Face::Sans,
                    s * 0.48,
                    b.cx(),
                    b.cy() + s * 0.35,
                    Align::Center,
                    if lit { tc } else { dim },
                    0.9,
                    k,
                    1.5,
                );
                let _ = bg;
            }
        }
    }
}

/// Background, text and dim text for the stage.
fn stage_colors(pal: &Palette) -> (Rgb, Rgb, Rgb) {
    if pal.light {
        let bg = Rgb(246, 243, 236);
        (bg, Rgb(10, 10, 10), Rgb(84, 80, 74))
    } else {
        let bg = Rgb(6, 6, 7);
        (bg, Rgb(250, 250, 248), Rgb(150, 150, 146))
    }
}

/// Text that reads on a filled colour.
fn on_color(c: Rgb) -> Rgb {
    if c.luma() > 0.45 {
        Rgb(12, 12, 12)
    } else {
        Rgb(255, 255, 255)
    }
}

fn part_color(p: &Part, pal: &Palette) -> Rgb {
    let c = track_color(p.color, pal);
    if pal.light {
        c
    } else {
        c.mix(Rgb::WHITE, 0.1)
    }
}

/// Heavier type from the light face: the text twice, a little apart.
fn bold(c: &mut Canvas, size: f32, x: f32, y: f32, align: Align, col: Rgb, text: &str) {
    let d = (size * 0.035).clamp(0.4, 2.2);
    c.text(Face::Sans, size, x, y, align, col, 1.0, text);
    c.text(Face::Sans, size, x + d, y, align, col, 1.0, text);
}

/// Minutes and seconds for the stage (the LCD at the top has the
/// milliseconds): whole seconds read at a glance and draw once a second.
fn stage_secs(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn label(c: &mut Canvas, x: f32, y: f32, t: &str, col: Rgb) {
    c.text_spaced(Face::Sans, 12.0, x, y, Align::Left, col, 1.0, t, 2.0);
}

impl View for LiveView {
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.draw_all(c, r, ctx);
    }

    /// Everything on the stage moves with the music, and the whole view
    /// takes about a millisecond: the overlay draws it all again.
    fn overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        self.draw_all(c, r, ctx);
        vec![r]
    }

    fn overlay_look(&self, _r: R, ctx: &Ctx) -> u64 {
        let st = ctx.status;
        let (bar, count, _) = ctx.tm.bar_of(st.beat.max(0.0));
        let prog = Self::current(ctx)
            .and_then(|i| ctx.project.parts.get(i))
            .map(|p| {
                // In steps of one percent: not the whole stage drawn again
                // for every pixel of the bar.
                (((st.beat - p.start) / (p.end - p.start).max(1e-9)).clamp(0.0, 1.0) * 100.0) as u64
            })
            .unwrap_or(0);
        let mut h: u64 = 1469598103934665603;
        for v in [
            bar as u64,
            count as u64,
            prog,
            st.part as u64,
            st.next_part as u64,
            st.change_at.map(|b| b.to_bits()).unwrap_or(1),
            st.live_recording as u64,
            st.rec_seconds as u64,
            // Not the CPU figure, which changes with every status: it is
            // read again on each beat below.
            st.xruns,
            st.playing as u64,
            st.beat.max(0.0) as u64,
            ctx.tm.beat_to_secs(st.beat.max(0.0)) as u64,
            st.mirror.len() as u64,
        ] {
            h = (h ^ v).wrapping_mul(1099511628211);
        }
        h
    }

    fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let n = ctx.project.parts.len();
        match m.ev {
            MouseEv::Down { button: 1, .. } => {
                let Some(hit) = Self::hit(r, n, m.x, m.y) else {
                    return false;
                };
                self.pressed = Some(hit);
                self.act(hit, ctx, out);
                out.push(Action::Redraw);
                true
            }
            MouseEv::Down { button: 3, .. } => {
                // A right click on a part: its glide in, 0, 1, 2, 4, 8, 16
                // bars round.
                let Some(LiveHit::Part(i)) = Self::hit(r, n, m.x, m.y) else {
                    return false;
                };
                let Some(p) = ctx.project.parts.get(i) else {
                    return false;
                };
                let mut sc = ctx.project.scene(p.id).cloned().unwrap_or(PartScene {
                    part: p.id,
                    ..Default::default()
                });
                const STEPS: [u32; 6] = [0, 1, 2, 4, 8, 16];
                let k = STEPS.iter().position(|b| *b == sc.morph_bars).unwrap_or(0);
                sc.morph_bars = STEPS[(k + 1) % STEPS.len()];
                out.push(Action::Say(match sc.morph_bars {
                    0 => format!("{}: morph in at once", p.name),
                    1 => format!("{}: morph in over 1 bar", p.name),
                    b => format!("{}: morph in over {b} bars", p.name),
                }));
                out.push(Action::Op(crate::ops::Op::SetPartScene { scene: sc }));
                out.push(Action::Redraw);
                true
            }
            MouseEv::Up { .. } => {
                self.pressed = None;
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let h = Self::hit(r, n, m.x, m.y);
                if h != self.hover {
                    self.hover = h;
                    out.push(Action::Redraw);
                }
                true
            }
            MouseEv::Leave => {
                self.hover = None;
                out.push(Action::Redraw);
                true
            }
            _ => false,
        }
    }

    fn key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        // F3 is the Mix view here too (it used to be panic, which cut a
        // show's notes when F3 was pressed to see the mixer).
        let hit = if k.ctrl && k.key == Some(Key::Escape) {
            Some(LiveHit::Panic)
        } else if k.ctrl || k.alt {
            None
        } else {
            match k.key {
                Some(Key::Right) | Some(Key::PageDown) => Some(LiveHit::Next),
                Some(Key::Left) | Some(Key::PageUp) => Some(LiveHit::Prev),
                Some(Key::Enter) => {
                    let cur = Self::current(ctx);
                    Self::next(ctx, cur).map(LiveHit::Part)
                }
                Some(_) => None,
                None => {
                    let base = char::from_u32(k.base).filter(|c| c.is_ascii_digit());
                    match base.or(k.ch()).map(|c| c.to_ascii_lowercase()) {
                        Some(' ') => Some(LiveHit::Play),
                        Some('h') => Some(LiveHit::Hold),
                        Some('r') if !k.shift => Some(LiveHit::Record),
                        Some(d @ '1'..='9') => {
                            let i = d as usize - '1' as usize;
                            (i < ctx.project.parts.len()).then_some(LiveHit::Part(i))
                        }
                        _ => None,
                    }
                }
            }
        };
        match hit {
            Some(h) => {
                self.act(h, ctx, out);
                out.push(Action::Redraw);
                true
            }
            None => false,
        }
    }

    fn hint(&self, _ctx: &Ctx) -> String {
        "Space play  ·  Right next  ·  Left previous  ·  1-9 part  ·  H hold  ·  R record  ·  right click a part: morph  ·  Ctrl+Esc panic  ·  ? all keys".into()
    }

    fn keys(&self, _ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        vec![
            ("1 to 9", "That part"),
            ("Click a tile", "That part"),
            ("Ctrl+Escape", "Panic: all notes off"),
            ("FCB1010 pedal 9", "Panic (19 outside Live)"),
            ("F3", "The Mix view"),
        ]
    }

    fn shown(&mut self, on: bool, _ctx: &Ctx, out: &mut Vec<Action>) {
        out.push(Action::Send(ToEngine::Live {
            cmd: LiveCmd::Mode { on },
        }));
        self.hover = None;
        self.pressed = None;
    }
}
