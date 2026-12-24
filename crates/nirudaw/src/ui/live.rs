//! The Live view (F4): the stage. Large, high-contrast type readable in
//! stage light: the part playing, the next one, bar and beat, the
//! progress through the part, time, tempo, CPU and xruns, hold and the
//! pending change, the parts as big tiles, a red record button (off until
//! pressed) and panic (docs/NIRUDAW-DESIGN.md, 8 and 11). Live only
//! plays: parts are edited in Record.
use super::app::{PanelKind, Req, Reqs, CPU_ALARM, CPU_WARN};
use super::edit::track_color;
use super::edit_draw::fit_text;
use super::view::{Action, Ctx, Mouse, MouseEv, View};
use crate::ipc::{LiveCmd, SetlistCmd, ToEngine, TransportCmd};
use crate::model::{Change, Part, PartScene};
use crate::tempo::format_secs;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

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
    /// The song band: the setlist; its right end: the next song.
    Setlist,
    NextSong,
}

/// Where everything is.
#[derive(Clone, Debug, Default)]
pub struct LiveGeo {
    /// The song band (setlist, show mode, CPU), when there is one.
    pub band: Option<R>,
    pub now: R,
    pub side: R,
    pub progress: R,
    pub bar: R,
    pub tiles: Vec<R>,
    pub buttons: Vec<(LiveHit, R)>,
}

pub struct LiveView {
    hover: Option<LiveHit>,
    pressed: Option<LiveHit>,
    reqs: Reqs,
    /// The big stage view (V): song, part, bar, next, tempo and clock
    /// only, readable from across a room.
    big: bool,
    /// The CPU warning holds its worst load for a few seconds (the load
    /// of single blocks comes and goes).
    cpu_hold: Cell<(f32, Option<Instant>)>,
    /// The lyrics teleprompter (T); it shows when the project has lyrics.
    prompter: bool,
    // 1.5.0 left
    /// The confirm for the files of deleted takes.
    media: super::taketools::MediaConfirm,
}

impl Default for LiveView {
    fn default() -> Self {
        LiveView::with_reqs(Rc::new(RefCell::new(Vec::new())))
    }
}

/// How long the CPU warning holds its worst value.
const CPU_HOLD_S: f32 = 4.0;

impl LiveView {
    pub fn new() -> LiveView {
        LiveView::default()
    }

    pub fn with_reqs(reqs: Reqs) -> LiveView {
        LiveView {
            hover: None,
            pressed: None,
            reqs,
            big: false,
            prompter: true,
            cpu_hold: Cell::new((0.0, None)),
            media: Default::default(),
        }
    }

    /// The CPU load the warning shows: the worst of the last seconds.
    fn cpu_level(&self, ctx: &Ctx) -> f32 {
        let st = ctx.status;
        let now = st.cpu_peak.max(st.cpu);
        let (held, at) = self.cpu_hold.get();
        let fresh = at.is_some_and(|t| t.elapsed().as_secs_f32() < CPU_HOLD_S);
        if now >= held || !fresh {
            self.cpu_hold.set((now, Some(Instant::now())));
            now
        } else {
            held
        }
    }

    /// Whether the stage has a song band (a setlist, show mode, or a CPU
    /// warning to give).
    fn banded(ctx: &Ctx) -> bool {
        !ctx.setlist.songs.is_empty() || ctx.status.show || !ctx.project.songs.is_empty()
    }

    /// The layout of `r` with `parts` tiles.
    pub fn layout(r: R, parts: usize) -> LiveGeo {
        Self::layout_with(r, parts, false)
    }

    /// The layout with the song band at the top (`band`).
    pub fn layout_with(r: R, parts: usize, band: bool) -> LiveGeo {
        let pad = (r.w * 0.015).clamp(10.0, 28.0);
        let mut inner = r.shrink(pad);
        let band = band.then(|| {
            let h = (inner.h * 0.075).clamp(34.0, 72.0);
            let b = R::new(inner.x, inner.y, inner.w, h);
            inner = R::new(
                inner.x,
                inner.y + h + pad * 0.6,
                inner.w,
                inner.h - h - pad * 0.6,
            );
            b
        });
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
            band,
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
        Self::hit_with(r, parts, false, false, x, y)
    }

    fn hit_with(r: R, parts: usize, band: bool, big: bool, x: f32, y: f32) -> Option<LiveHit> {
        let g = Self::layout_with(r, parts, band);
        if let Some(b) = g.band.filter(|b| b.contains(x, y)) {
            return Some(if x > b.x + b.w * 0.62 {
                LiveHit::NextSong
            } else {
                LiveHit::Setlist
            });
        }
        if big {
            return None;
        }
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
            LiveHit::Setlist => self.reqs.borrow_mut().push(Req::Open(PanelKind::Setlist)),
            LiveHit::NextSong => out.push(Action::Send(ToEngine::Setlist {
                cmd: SetlistCmd::Next,
            })),
        }
    }

    /// The parts on the stage (indexes in `project.parts`): with songs
    /// in the project, those of the song playing (or under the
    /// playhead), else all of them. Tile k (key k + 1) is part
    /// `shown[k]`.
    pub fn shown(ctx: &Ctx) -> Vec<usize> {
        let parts = &ctx.project.parts;
        let all = || (0..parts.len()).collect::<Vec<usize>>();
        if ctx.project.songs.is_empty() {
            return all();
        }
        let at = Self::current(ctx)
            .and_then(|i| parts.get(i))
            .map(|p| p.start)
            .unwrap_or(ctx.status.beat.max(0.0));
        let Some(song) = ctx.project.song_at(at).map(|i| &ctx.project.songs[i]) else {
            return all();
        };
        let v: Vec<usize> = (0..parts.len())
            .filter(|&i| parts[i].start >= song.start - 1e-9 && parts[i].start < song.end - 1e-9)
            .collect();
        if v.is_empty() {
            all()
        } else {
            v
        }
    }

    /// A stage hit with its tile turned into the part it shows.
    fn to_part(hit: Option<LiveHit>, shown: &[usize]) -> Option<LiveHit> {
        match hit {
            Some(LiveHit::Part(k)) => shown.get(k).map(|&i| LiveHit::Part(i)),
            h => h,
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

    /// Bars until the next part comes, this one counted (None: stopped,
    /// holding, or no part playing).
    pub fn bars_to_next(ctx: &Ctx) -> Option<u32> {
        let st = ctx.status;
        if !st.playing {
            return None;
        }
        let p = ctx.project.parts.get(Self::current(ctx)?)?;
        let end = match st.change_at {
            Some(b) => b,
            None if p.hold => return None,
            None => p.end,
        };
        let tm = ctx.tm;
        let (now, _, _) = tm.bar_of(st.beat.max(0.0));
        let (last, _, _) = tm.bar_of((end - 1e-6).max(0.0));
        Some((last - now + 1).max(0) as u32)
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

    /// Without parts the stage shows the song and how to make parts.
    pub fn empty_stage(ctx: &Ctx) -> Option<(String, &'static str)> {
        ctx.project
            .parts
            .is_empty()
            .then(|| (song_title(ctx), NO_PARTS_HINT))
    }

    fn draw_all(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let st = ctx.status;
        let parts = &ctx.project.parts;
        let shown = Self::shown(ctx);
        let g = Self::layout_with(r, shown.len(), Self::banded(ctx));
        // Stage colours: near black on dark themes, paper on light ones;
        // text at full contrast.
        let (bg, fg, dim) = stage_colors(pal);
        super::edit_draw::fast_rect(c, r, bg, 1.0);
        if let Some(b) = g.band {
            self.draw_band(c, b, ctx, fg, dim);
        }
        if self.big {
            let body = R::new(
                g.now.x,
                g.now.y,
                r.right() - g.now.x - (g.now.x - r.x),
                r.bottom() - g.now.y - (g.now.x - r.x),
            );
            self.draw_big(c, body, ctx, fg, dim);
            self.draw_cpu(c, body, ctx);
            return;
        }
        let cur = Self::current(ctx);
        let nxt = Self::next(ctx, cur);
        let part: Option<&Part> = cur.and_then(|i| parts.get(i));
        // The part playing, huge (with lyrics: above the teleprompter).
        let (now, prompt) = self.prompter_split(g.now, ctx);
        if let Some(pr) = prompt {
            super::lyrics_lane::draw_prompter(c, pr, ctx.project, st.beat, fg, dim, pal.accent);
        }
        if let Some((song, hint)) = Self::empty_stage(ctx) {
            // No parts yet: the song, and how to make parts.
            label(c, now.x, now.y, "SONG", dim);
            let big = (now.h * 0.30).clamp(36.0, 160.0);
            let (s, t) = fit_text(c, Face::Sans, big, 24.0, now.w, &song);
            bold(c, s, now.x, now.y + 16.0, Align::Left, fg, &t);
            let hs = (now.h * 0.05).clamp(13.0, 22.0);
            let y = now.y + 16.0 + s * 1.2;
            c.text(
                Face::Sans,
                hs,
                now.x,
                y,
                Align::Left,
                fg.mix(bg, 0.25),
                1.0,
                hint,
            );
            c.text(
                Face::Sans,
                hs * 0.8,
                now.x,
                y + hs * 1.6,
                Align::Left,
                dim,
                1.0,
                "Parts are the sections you play live: verse, chorus, the long drone.",
            );
            self.draw_side(c, g.side, ctx, None, fg, dim);
            self.draw_cpu(c, g.now, ctx);
            c.rrect(g.progress, 4.0, fg, 0.12);
            for &(hit, b) in &g.buttons {
                self.draw_button(c, b, hit, ctx, fg, bg, dim);
            }
            return;
        }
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
        // How many bars until it comes (counting this one), at the right.
        let count = Self::bars_to_next(ctx).map(|n| match n {
            0 | 1 => "LAST BAR".to_string(),
            n => format!("IN {n} BARS"),
        });
        let cw = count
            .as_deref()
            .map(|t| c.text_width(Face::Sans, ns * 0.5, t, 2.0) + 24.0)
            .unwrap_or(0.0);
        let (s2, t2) = fit_text(c, Face::Sans, ns, 14.0, now.w - lw - 16.0 - cw, &ntext);
        let nw = c.text_width(Face::Sans, s2, &t2, 0.0);
        bold(
            c,
            s2,
            now.x + lw + 16.0,
            y,
            Align::Left,
            fg.mix(bg, 0.15),
            &t2,
        );
        if let Some(t) = count {
            let last = Self::bars_to_next(ctx).is_some_and(|n| n <= 1);
            c.text_spaced(
                Face::Sans,
                ns * 0.5,
                now.x + lw + 16.0 + nw + 24.0,
                y + ns * 0.3,
                Align::Left,
                if last { pal.accent } else { dim },
                1.0,
                &t,
                2.0,
            );
        }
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
        self.draw_cpu(c, g.now, ctx);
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
        for (k, t) in g.tiles.iter().enumerate() {
            let i = shown[k];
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
            let num = if k < 9 {
                format!("{}", k + 1)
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

    /// The song band: the song of the setlist and its number, the next
    /// song (READY when it is made ready), SHOW in show mode.
    fn draw_band(&self, c: &mut Canvas, b: R, ctx: &Ctx, fg: Rgb, dim: Rgb) {
        let pal = ctx.pal;
        let sl = ctx.setlist;
        if sl.songs.is_empty() && !ctx.project.songs.is_empty() {
            return self.draw_song_band(c, b, ctx, fg, dim);
        }
        c.rrect(
            b,
            8.0,
            fg,
            if self.hover == Some(LiveHit::Setlist) {
                0.10
            } else {
                0.05
            },
        );
        let s = (b.h * 0.52).clamp(16.0, 40.0);
        let x = b.x + 16.0;
        let ty = b.cy() - s * 0.62;
        let n = sl.songs.len();
        let mut lx = x;
        if ctx.status.show {
            let sw = c.text_width(Face::Sans, s * 0.5, "SHOW", 2.0) + 22.0;
            let sr = R::new(x, b.cy() - s * 0.45, sw, s * 0.9);
            c.rrect(sr, 5.0, pal.accent, 1.0);
            c.text_spaced(
                Face::Sans,
                s * 0.5,
                sr.cx(),
                sr.cy() - s * 0.32,
                Align::Center,
                on_color(pal.accent),
                1.0,
                "SHOW",
                2.0,
            );
            lx = sr.right() + 14.0;
        }
        let (label, name) = match sl.current {
            Some(i) => (
                format!("SONG {} OF {n}", i + 1),
                sl.songs[i].name.to_uppercase(),
            ),
            None if n > 0 => ("SETLIST".into(), format!("{n} SONGS: S OPENS IT")),
            None => (String::new(), String::new()),
        };
        let lw = c.text_spaced(
            Face::Sans,
            s * 0.42,
            lx,
            b.cy() - s * 0.25,
            Align::Left,
            dim,
            1.0,
            &label,
            1.5,
        );
        let right = b.x + b.w * 0.62;
        let (ns, nt) = fit_text(c, Face::Sans, s, 12.0, right - lx - lw - 30.0, &name);
        bold(
            c,
            ns,
            lx + lw + 16.0,
            ty + (s - ns) * 0.5,
            Align::Left,
            fg,
            &nt,
        );
        // The next song at the right.
        let next = match sl.current {
            Some(i) => i + 1,
            None => 0,
        };
        if n > 0 {
            let (tag, col) = if sl.ready == Some(next) {
                ("READY", Rgb(132, 182, 118))
            } else if sl.loading == Some(next) {
                ("LOADING", dim)
            } else {
                ("", dim)
            };
            let nname = sl
                .songs
                .get(next)
                .map(|s| s.name.to_uppercase())
                .unwrap_or_else(|| "END OF THE SET".into());
            let rx = b.right() - 16.0;
            let tw = if tag.is_empty() {
                0.0
            } else {
                c.text_spaced(
                    Face::Sans,
                    s * 0.42,
                    rx,
                    b.cy() - s * 0.25,
                    Align::Right,
                    col,
                    1.0,
                    tag,
                    1.5,
                ) + 14.0
            };
            let nl = c.text_width(Face::Sans, s * 0.42, "NEXT SONG", 1.5);
            let room = rx - tw - right - nl - 24.0;
            let (ns2, nt2) = fit_text(c, Face::Sans, s * 0.8, 11.0, room.max(40.0), &nname);
            bold(
                c,
                ns2,
                rx - tw,
                b.cy() - ns2 * 0.62,
                Align::Right,
                fg.mix(Rgb(0, 0, 0), 0.1),
                &nt2,
            );
            let nw = c.text_width(Face::Sans, ns2, &nt2, 0.0);
            c.text_spaced(
                Face::Sans,
                s * 0.42,
                rx - tw - nw - 14.0,
                b.cy() - s * 0.25,
                Align::Right,
                dim,
                1.0,
                "NEXT SONG",
                1.5,
            );
        }
    }

    // ---------------------------------------------------- songs (1.3)

    /// Alt+1-9: song 1-9 of the open project (instant).
    fn song_key(k: &KeyEvent, ctx: &Ctx) -> Option<Action> {
        if !k.alt || k.ctrl || k.shift || ctx.project.songs.is_empty() {
            return None;
        }
        let d = char::from_u32(k.base).filter(|c| matches!(c, '1'..='9'))?;
        let index = d as usize - '1' as usize;
        (index < ctx.project.songs.len()).then_some(Action::Send(ToEngine::Setlist {
            cmd: SetlistCmd::Song { index },
        }))
    }

    /// The song band of a tape-reel project without a setlist: the song
    /// under the play position and its number, the next song at the
    /// right (Shift+Right goes there, Alt+1-9 jumps).
    fn draw_song_band(&self, c: &mut Canvas, b: R, ctx: &Ctx, fg: Rgb, dim: Rgb) {
        let pal = ctx.pal;
        let songs = &ctx.project.songs;
        let n = songs.len();
        c.rrect(
            b,
            8.0,
            fg,
            if self.hover == Some(LiveHit::Setlist) {
                0.10
            } else {
                0.05
            },
        );
        let s = (b.h * 0.52).clamp(16.0, 40.0);
        let mut lx = b.x + 16.0;
        if ctx.status.show {
            let sw = c.text_width(Face::Sans, s * 0.5, "SHOW", 2.0) + 22.0;
            let sr = R::new(lx, b.cy() - s * 0.45, sw, s * 0.9);
            c.rrect(sr, 5.0, pal.accent, 1.0);
            c.text_spaced(
                Face::Sans,
                s * 0.5,
                sr.cx(),
                sr.cy() - s * 0.32,
                Align::Center,
                on_color(pal.accent),
                1.0,
                "SHOW",
                2.0,
            );
            lx = sr.right() + 14.0;
        }
        let beat = ctx.status.beat + 1e-6;
        let cur = ctx.project.song_at(beat);
        // Between songs: the next one is the one ahead.
        let next = match cur {
            Some(i) => i + 1,
            None => songs.iter().position(|q| q.start > beat).unwrap_or(n),
        };
        let (label, name) = match cur {
            Some(i) => (
                format!("SONG {} OF {n}", i + 1),
                songs[i].name.to_uppercase(),
            ),
            None => (format!("{n} SONGS"), "BETWEEN SONGS".to_string()),
        };
        let lw = c.text_spaced(
            Face::Sans,
            s * 0.42,
            lx,
            b.cy() - s * 0.25,
            Align::Left,
            dim,
            1.0,
            &label,
            1.5,
        );
        let right = b.x + b.w * 0.62;
        let ty = b.cy() - s * 0.62;
        let (ns, nt) = fit_text(c, Face::Sans, s, 12.0, right - lx - lw - 30.0, &name);
        bold(
            c,
            ns,
            lx + lw + 16.0,
            ty + (s - ns) * 0.5,
            Align::Left,
            fg,
            &nt,
        );
        let rx = b.right() - 16.0;
        let nname = songs
            .get(next)
            .map(|q| q.name.to_uppercase())
            .unwrap_or_else(|| "END OF THE REEL".into());
        let nl = c.text_width(Face::Sans, s * 0.42, "NEXT SONG", 1.5);
        let room = rx - right - nl - 24.0;
        let (ns2, nt2) = fit_text(c, Face::Sans, s * 0.8, 11.0, room.max(40.0), &nname);
        bold(
            c,
            ns2,
            rx,
            b.cy() - ns2 * 0.62,
            Align::Right,
            fg.mix(Rgb(0, 0, 0), 0.1),
            &nt2,
        );
        let nw = c.text_width(Face::Sans, ns2, &nt2, 0.0);
        c.text_spaced(
            Face::Sans,
            s * 0.42,
            rx - nw - 14.0,
            b.cy() - s * 0.25,
            Align::Right,
            dim,
            1.0,
            "NEXT SONG",
            1.5,
        );
    }

    /// The CPU headroom warning, big, over the bottom of `r`: amber from
    /// 70 % (the heaviest block of the last seconds), red from 85 %.
    fn draw_cpu(&self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let load = self.cpu_level(ctx);
        if load < CPU_WARN {
            return;
        }
        let red = load >= CPU_ALARM;
        let col = if red { RED } else { Rgb(232, 168, 72) };
        let h = (r.h * 0.2).clamp(44.0, 120.0);
        let b = R::new(r.x, r.bottom() - h, r.w, h);
        c.rrect(b, 10.0, col, 1.0);
        let text = format!(
            "CPU {:.0}%: {}",
            load * 100.0,
            if red {
                "DROPOUTS NEAR"
            } else {
                "LITTLE HEADROOM"
            }
        );
        let (s, t) = fit_text(c, Face::Sans, h * 0.5, 14.0, b.w - 40.0, &text);
        bold(
            c,
            s,
            b.cx(),
            b.cy() - s * 0.62,
            Align::Center,
            on_color(col),
            &t,
        );
    }

    /// The big stage view: the part huge, bar.beat, next part, tempo and
    /// the clock, nothing to press.
    fn draw_big(&self, c: &mut Canvas, r: R, ctx: &Ctx, fg: Rgb, dim: Rgb) {
        let st = ctx.status;
        let tm = ctx.tm;
        let parts = &ctx.project.parts;
        let cur = Self::current(ctx);
        let nxt = Self::next(ctx, cur);
        let name = cur
            .and_then(|i| parts.get(i))
            .map(|p| p.name.to_uppercase())
            .unwrap_or_else(|| ctx.project.name.to_uppercase());
        let top_h = r.h * 0.42;
        let (s, t) = fit_text(c, Face::Sans, top_h * 0.8, 30.0, r.w, &name);
        bold(
            c,
            s,
            r.cx(),
            r.y + (top_h - s * 1.1) * 0.5,
            Align::Center,
            fg,
            &t,
        );
        let (bar, count, _) = tm.bar_of(st.beat.max(0.0));
        let pos = if tm.free {
            format_secs(tm.beat_to_secs(st.beat.max(0.0)))
        } else {
            format!("{}.{}", bar + 1, count + 1)
        };
        let mid = R::new(r.x, r.y + top_h, r.w, r.h * 0.34);
        let half = mid.w * 0.5;
        let (ps, pt) = fit_text(c, Face::Sans, mid.h * 0.86, 30.0, half - 20.0, &pos);
        c.text(
            Face::Sans,
            ps,
            mid.x + half * 0.5,
            mid.y + (mid.h - ps * 1.1) * 0.5,
            Align::Center,
            fg,
            1.0,
            &pt,
        );
        let rx = mid.x + half + 20.0;
        let rw = half - 20.0;
        let row_h = mid.h / 3.0;
        let tempo = if tm.free {
            "FREE".to_string()
        } else {
            // 1.5.1 time: RAMP inside a ramp, like the transport.
            let b = st.beat.max(0.0);
            let unit = if tm.ramping_at(b) { "RAMP" } else { "BPM" };
            format!("{:.0} {unit}", tm.bpm_at(b))
        };
        let ntext = nxt
            .and_then(|i| parts.get(i))
            .map(|p| p.name.to_uppercase())
            .unwrap_or_else(|| if parts.is_empty() { "-" } else { "END" }.into());
        for (k, (label, value)) in [("NEXT", ntext), ("TEMPO", tempo), ("CLOCK", wall_clock())]
            .into_iter()
            .enumerate()
        {
            let y = mid.y + k as f32 * row_h;
            let ls = (row_h * 0.3).clamp(11.0, 26.0);
            let lw = c.text_spaced(
                Face::Sans,
                ls,
                rx,
                y + row_h * 0.5 - ls * 0.6,
                Align::Left,
                dim,
                1.0,
                label,
                2.0,
            );
            let (vs, vt) = fit_text(c, Face::Sans, row_h * 0.78, 12.0, rw - lw - 20.0, &value);
            bold(
                c,
                vs,
                rx + rw,
                y + (row_h - vs * 1.1) * 0.5,
                Align::Right,
                fg,
                &vt,
            );
        }
        // Recording, holding and the pending change under it all.
        let foot = R::new(
            r.x,
            mid.bottom() + 8.0,
            r.w,
            r.bottom() - mid.bottom() - 8.0,
        );
        let fs = (foot.h * 0.32).clamp(16.0, 60.0);
        let line = if st.live_recording {
            Some(format!(
                "RECORDING {}",
                format_secs(st.rec_seconds as f64)
                    .split('.')
                    .next()
                    .unwrap_or("")
            ))
        } else if let Some(p) = Self::pending_text(ctx) {
            Some(format!("CHANGE: {p}"))
        } else if Self::holding(ctx, cur) && st.playing {
            Some("HOLDING".to_string())
        } else {
            None
        };
        if let Some(l) = line {
            let col = if st.live_recording {
                RED
            } else {
                ctx.pal.accent
            };
            let (s2, t2) = fit_text(c, Face::Sans, fs, 12.0, foot.w, &l);
            bold(c, s2, foot.cx(), foot.y, Align::Center, col, &t2);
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
        // Five rows fill what is left (the mirror line at the bottom).
        let s = ((side.bottom() - y - 34.0) / 5.0 / 1.2).clamp(14.0, 84.0);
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
            let b = st.beat.max(0.0);
            let unit = if tm.ramping_at(b) { "RAMP" } else { "BPM" };
            format!("{:.0} {unit}  {n}/{d}", tm.bpm_at(b))
        };
        row(c, y, "TEMPO", &tempo, s);
        y += s * 1.2;
        row(c, y, "CLOCK", &wall_clock(), s);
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

/// Minutes since the epoch (the clock draws again when it changes).
fn wall_minutes() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 60)
        .unwrap_or(0)
}

/// The wall clock, hours and minutes (local time).
fn wall_clock() -> String {
    // SAFETY: localtime_r writes into the tm given; time(NULL) is safe.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return "--:--".into();
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

/// What Live says when the song has no parts yet.
pub const NO_PARTS_HINT: &str =
    "Mark parts in Record to use Live: double-click the PARTS lane (F1).";

/// The song's name as the stage shows it.
fn song_title(ctx: &Ctx) -> String {
    let n = ctx.project.name.trim();
    if n.is_empty() {
        "UNTITLED".into()
    } else {
        n.to_uppercase()
    }
}

fn label(c: &mut Canvas, x: f32, y: f32, t: &str, col: Rgb) {
    c.text_spaced(Face::Sans, 12.0, x, y, Align::Left, col, 1.0, t, 2.0);
}

/// The lyrics teleprompter's place on the stage.
impl LiveView {
    /// With lyrics (and T on), the part's area gives its lower part to
    /// the teleprompter: (the part's area, the teleprompter's).
    fn prompter_split(&self, now: R, ctx: &Ctx) -> (R, Option<R>) {
        if !self.prompter || ctx.project.lyrics.is_empty() || now.h < 160.0 {
            return (now, None);
        }
        let top = (now.h * 0.40).max(96.0);
        let gap = (now.h * 0.04).clamp(8.0, 24.0);
        (
            R::new(now.x, now.y, now.w, top),
            Some(R::new(now.x, now.y + top + gap, now.w, now.h - top - gap)),
        )
    }
}

impl View for LiveView {
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.media.poll(r);
        self.draw_all(c, r, ctx);
        self.media.draw(c, ctx.pal);
    }

    /// Everything on the stage moves with the music, and the whole view
    /// takes about a millisecond: the overlay draws it all again.
    fn overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        self.draw_all(c, r, ctx);
        self.media.draw(c, ctx.pal);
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
            // The CPU warning in steps of 5 % once it shows (below it the
            // load changes with every status and nothing on the stage
            // shows it), the song band, the clock.
            {
                let l = self.cpu_level(ctx);
                if l < CPU_WARN {
                    0
                } else {
                    (l * 20.0) as u64 + 1
                }
            },
            st.show as u64,
            self.big as u64,
            ctx.setlist.current.map(|i| i as u64 + 1).unwrap_or(0),
            ctx.setlist.ready.map(|i| i as u64 + 1).unwrap_or(0),
            ctx.setlist.loading.map(|i| i as u64 + 1).unwrap_or(0),
            ctx.setlist.songs.len() as u64,
            if self.prompter && !self.big {
                super::lyrics_lane::prompter_look(ctx.project, st.beat)
            } else {
                0
            },
            wall_minutes(),
        ] {
            h = (h ^ v).wrapping_mul(1099511628211);
        }
        h
    }

    fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if self.media.mouse(m, out) {
            return true;
        }
        let shown = Self::shown(ctx);
        let n = shown.len();
        let band = Self::banded(ctx);
        let big = self.big;
        match m.ev {
            MouseEv::Down { button: 1, .. } => {
                let Some(hit) = Self::to_part(Self::hit_with(r, n, band, big, m.x, m.y), &shown)
                else {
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
                let Some(LiveHit::Part(i)) =
                    Self::to_part(Self::hit_with(r, n, band, false, m.x, m.y), &shown)
                else {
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
                let h = Self::to_part(Self::hit_with(r, n, band, big, m.x, m.y), &shown);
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
        if self.media.key(k, out) {
            return true;
        }
        // F3 is the Mix view here too (it used to be panic, which cut a
        // show's notes when F3 was pressed to see the mixer).
        let song = |cmd| Some(Action::Send(ToEngine::Setlist { cmd }));
        // The setlist: Shift+Right / Shift+PageDown the next song.
        if let Some(a) = Self::song_key(k, ctx) {
            out.push(a);
            out.push(Action::Redraw);
            return true;
        }
        let other = if k.shift && !k.ctrl && !k.alt {
            match k.key {
                Some(Key::Right) | Some(Key::PageDown) => song(SetlistCmd::Next),
                Some(Key::Left) | Some(Key::PageUp) => song(SetlistCmd::Prev),
                _ => None,
            }
        } else if !k.ctrl && !k.alt && k.key.is_none() {
            match k.ch().map(|c| c.to_ascii_lowercase()) {
                Some('s') => {
                    self.reqs.borrow_mut().push(Req::Open(PanelKind::Setlist));
                    Some(Action::Redraw)
                }
                Some('v') => {
                    self.big = !self.big;
                    Some(Action::Say(
                        if self.big {
                            "The big stage view (V: back)"
                        } else {
                            "The stage with the parts"
                        }
                        .into(),
                    ))
                }
                Some('g') => Some(Action::Send(ToEngine::GoodMarker)),
                Some('t') => {
                    self.prompter = !self.prompter;
                    Some(Action::Say(
                        match (self.prompter, ctx.project.lyrics.is_empty()) {
                            (true, false) => "The lyrics teleprompter (T: off)",
                            (true, true) => "The teleprompter shows lyrics once the Record view's LYRICS lane has some",
                            (false, _) => "No teleprompter (T: on)",
                        }
                        .into(),
                    ))
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(a) = other {
            out.push(a);
            out.push(Action::Redraw);
            return true;
        }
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
                            let k = d as usize - '1' as usize;
                            Self::shown(ctx).get(k).map(|&i| LiveHit::Part(i))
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

    fn hint(&self, ctx: &Ctx) -> String {
        if !ctx.project.songs.is_empty() {
            return "Space play  ·  Right next part  ·  1-9 part  ·  Alt+1-9 song  ·  Shift+Right next song  ·  H hold  ·  R record  ·  S setlist  ·  T lyrics  ·  ? all keys".into();
        }
        "Space play  ·  Right next part  ·  1-9 part  ·  H hold  ·  R record  ·  G good moment  ·  S setlist  ·  V big  ·  T lyrics  ·  ? all keys".into()
    }

    fn keys(&self, _ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        vec![
            ("1 to 9", "That part"),
            ("Click a tile", "That part"),
            ("Right click a tile", "Its morph-in time (0 to 16 bars)"),
            ("FCB1010 pedal 9", "Panic (19 outside Live)"),
            ("FCB1010 PC 18, 19", "Previous, next song"),
            (
                "Shift+Right, Shift+Left",
                "Next, previous song (setlist, else this project's)",
            ),
            ("Alt+1 to 9", "Song 1 to 9 of this project (SONGS row)"),
            ("FCB1010 pedal 7", "A good-moment marker"),
            ("Ctrl+Shift+L", "Show mode (locks deleting, undo...)"),
            ("T", "The lyrics teleprompter on or off"),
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
