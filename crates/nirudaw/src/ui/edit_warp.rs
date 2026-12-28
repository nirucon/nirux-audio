//! 1.10.0 quant: warp markers in Edit. WARP (`Shift+W`) shows the hits of the
//! audio clip as markers on the wave: those of its warp when it plays a
//! warped take (QUANTIZE AUDIO makes the same markers), else the hits
//! found in the recording. Dragging a marker moves that hit (on the grid
//! with SNAP, Shift free) and the sound between it and its neighbours
//! follows; Alt+click or a double-click on the wave adds a marker, a
//! double-click on a marker puts its hit back, Delete removes the marker
//! under the mouse. Each drag is one render by the engine (`warp`) from
//! the recording, for the clip and the tracks recorded with it (its edit
//! group, the clips selected with it): one undo step.
use super::edit::EditView;
use super::view::{Action, Ctx, Mouse, MouseEv};
use crate::ipc::ToEngine;
use crate::model::{Clip, ClipData};
use crate::warp::{self, How, Source};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Rgb;
use std::sync::mpsc;

/// How near (px) the mouse must be to take a marker.
const GRAB_PX: f32 = 5.0;
/// A hit never moves closer than this to its neighbours (ms).
const NEIGHBOUR_MS: f64 = 10.0;

/// The warp markers' state.
#[derive(Default)]
pub struct WarpEdit {
    /// WARP is on (the markers show and take the mouse).
    pub on: bool,
    /// What the markers were made for: (clip, take file, take start,
    /// frames).
    key: Option<(u32, String, u64, u64)>,
    /// (frame of a hit as recorded, frame it plays at), frames of the
    /// clip, in time order.
    pub(super) marks: Vec<(i64, i64)>,
    /// How the clip's warp moves its hits (None: as its SOURCE).
    how: Option<How>,
    /// The crossfade at each cut (frames; 0: 4 ms).
    xf: u64,
    /// The hits being found in the recording.
    rx: Option<mpsc::Receiver<Vec<u64>>>,
    drag: Option<MDrag>,
    /// The marker under the mouse.
    pub(super) hot: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
struct MDrag {
    i: usize,
    moved: bool,
    x0: f32,
}

impl WarpEdit {
    /// Still finding the hits (the frame keeps drawing until they come).
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
}

impl EditView {
    /// WARP on or off (`Shift+W`, the header's WARP).
    pub(super) fn warp_toggle(&mut self, out: &mut Vec<Action>) {
        let w = &mut self.au.warp;
        w.on = !w.on;
        w.key = None;
        w.drag = None;
        w.hot = None;
        out.push(Action::Say(if w.on {
            "WARP: drag a hit to move it (the sound around it follows); Shift+W leaves".into()
        } else {
            "WARP off".into()
        }));
        out.push(Action::Redraw);
    }

    /// The markers for `clip` (from its warp, or found in its recording
    /// on a worker thread), made once for each take and length.
    pub(super) fn warp_sync(&mut self, ctx: &Ctx, clip: &Clip) {
        let w = &mut self.au.warp;
        if !w.on {
            return;
        }
        if let Some(rx) = &w.rx {
            match rx.try_recv() {
                Ok(h) => {
                    w.marks = h.iter().map(|f| (*f as i64, *f as i64)).collect();
                    w.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => w.rx = None,
            }
        }
        let ClipData::Audio { frames, .. } = &clip.data else {
            return;
        };
        let Some(t) = clip.audio() else { return };
        let key = (clip.id, t.file.clone(), t.src, *frames);
        if w.key.as_ref() == Some(&key) || w.drag.is_some() {
            return;
        }
        w.key = Some(key);
        w.hot = None;
        w.marks.clear();
        w.rx = None;
        if let Some((m, wp)) = warp::clip_marks(clip) {
            let n = *frames as i64;
            w.marks = m.into_iter().filter(|(_, t)| *t >= 0 && *t <= n).collect();
            w.how = Some(wp.how);
            w.xf = wp.xf;
            return;
        }
        w.how = None;
        w.xf = 0;
        let Some((file, src)) = warp::base_of(clip) else {
            return;
        };
        let name = self.track(ctx).map(|t| t.name.clone()).unwrap_or_default();
        let source = Source::for_name(&name);
        let path = ctx.dir.join(&file);
        let len = *frames;
        let (tx, rx) = mpsc::channel();
        let ok = std::thread::Builder::new()
            .name("nirudaw-warp-hits".into())
            .spawn(move || {
                let hits = std::panic::catch_unwind(|| {
                    let m = crate::engine::media::Media::open(&path).ok()?;
                    let k = m.channels.clamp(1, 2);
                    let e = (src + len).min(m.frames);
                    let x: Vec<f32> = (src.min(e)..e)
                        .map(|f| {
                            let v = (0..k).map(|ch| m.sample(f, ch)).sum::<f32>() / k as f32;
                            if v.is_finite() {
                                v
                            } else {
                                0.0
                            }
                        })
                        .collect();
                    Some(warp::detect(&x, m.rate, source, 0.5))
                })
                .ok()
                .flatten()
                .unwrap_or_default();
                let _ = tx.send(hits);
            })
            .is_ok();
        if ok {
            self.au.warp.rx = Some(rx);
        }
    }

    /// The marker near x (where its hit plays).
    fn mark_at(&self, ctx: &Ctx, clip: &Clip, x: f32) -> Option<usize> {
        self.au
            .warp
            .marks
            .iter()
            .enumerate()
            .map(|(i, m)| (i, (self.x_of_frame(ctx, clip, m.1 as f64) - x).abs()))
            .filter(|(_, d)| *d <= GRAB_PX)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The clip frame under x: on the grid with SNAP (Shift: free).
    fn warp_frame(&self, ctx: &Ctx, clip: &Clip, x: f32, free: bool) -> i64 {
        let b = if free {
            self.beat_at(x)
        } else {
            self.snapped(ctx, self.beat_at(x))
        };
        (ctx.tm.beat_to_sample(b) - ctx.tm.beat_to_sample(clip.start)).round() as i64
    }

    /// The mouse in WARP: true when the markers took it.
    pub(super) fn warp_mouse(
        &mut self,
        m: &Mouse,
        ctx: &Ctx,
        clip: &Clip,
        out: &mut Vec<Action>,
    ) -> bool {
        if !self.au.warp.on {
            return false;
        }
        let roll = self.geo.roll;
        match m.ev {
            MouseEv::Down { button: 1, double } if roll.contains(m.x, m.y) => {
                if self.au.warp.rx.is_some() {
                    out.push(Action::Say("WARP: finding the hits ...".into()));
                    return true;
                }
                match self.mark_at(ctx, clip, m.x) {
                    Some(i) if double => {
                        // A double-click puts the hit back where it was played.
                        let (f, t) = self.au.warp.marks[i];
                        if f != t {
                            self.au.warp.marks[i].1 = f;
                            self.warp_render(ctx, clip, out);
                        }
                    }
                    Some(i) => {
                        self.au.warp.drag = Some(MDrag {
                            i,
                            moved: false,
                            x0: m.x,
                        });
                    }
                    None if m.mods.alt || double => {
                        let at = self.warp_frame(ctx, clip, m.x, true);
                        self.warp_add(clip, at, out);
                    }
                    None => return false,
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Drag => {
                let Some(mut d) = self.au.warp.drag else {
                    return false;
                };
                d.moved = d.moved || (m.x - d.x0).abs() > 2.0;
                if d.moved {
                    let to = self.warp_frame(ctx, clip, m.x, m.mods.shift);
                    let to = self.warp_clamp(ctx, clip, d.i, to);
                    self.au.warp.marks[d.i].1 = to;
                    let (f, _) = self.au.warp.marks[d.i];
                    let ms = (to - f) as f64 * 1000.0 / ctx.tm.rate;
                    out.push(Action::Say(format!(
                        "hit {ms:+.1} ms from where it was played (Shift: off the grid)"
                    )));
                }
                self.au.warp.drag = Some(d);
                out.push(Action::Redraw);
                true
            }
            MouseEv::Up { .. } => {
                let Some(d) = self.au.warp.drag.take() else {
                    return false;
                };
                if d.moved {
                    self.warp_render(ctx, clip, out);
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let hot = if roll.contains(m.x, m.y) {
                    self.mark_at(ctx, clip, m.x)
                } else {
                    None
                };
                if hot != self.au.warp.hot {
                    self.au.warp.hot = hot;
                    out.push(Action::Redraw);
                }
                false
            }
            _ => false,
        }
    }

    /// Marker `i` moved to `to` stays between its neighbours.
    fn warp_clamp(&self, ctx: &Ctx, clip: &Clip, i: usize, to: i64) -> i64 {
        let gap = (NEIGHBOUR_MS * ctx.tm.rate / 1000.0) as i64;
        let ms = &self.au.warp.marks;
        let n = match &clip.data {
            ClipData::Audio { frames, .. } => *frames as i64,
            _ => 0,
        };
        let lo = if i > 0 { ms[i - 1].1 + gap } else { 0 };
        let hi = ms.get(i + 1).map(|m| m.1 - gap).unwrap_or(n);
        to.clamp(lo, hi.max(lo))
    }

    /// A marker that moves nothing yet, at clip frame `at` (where the
    /// sound there was played: between its neighbours' moves).
    fn warp_add(&mut self, clip: &Clip, at: i64, out: &mut Vec<Action>) {
        let n = match &clip.data {
            ClipData::Audio { frames, .. } => *frames as i64,
            _ => 0,
        };
        if at <= 0 || at >= n {
            return;
        }
        let ms = &mut self.au.warp.marks;
        let k = ms.partition_point(|m| m.1 < at);
        if ms.get(k).is_some_and(|m| m.1 == at) {
            return;
        }
        let before = k.checked_sub(1).map(|j| ms[j]).unwrap_or((0, 0));
        let after = ms.get(k).copied().unwrap_or((n, n));
        let t = (at - before.1) as f64 / (after.1 - before.1).max(1) as f64;
        let from = before.0 + ((after.0 - before.0) as f64 * t).round() as i64;
        ms.insert(k, (from, at));
        out.push(Action::Say(
            "a warp marker: drag it to move the sound there".into(),
        ));
    }

    /// Keys in WARP: Delete or Backspace removes the marker under the
    /// mouse (its hit goes back with its neighbours).
    pub(super) fn warp_key(
        &mut self,
        k: &KeyEvent,
        ctx: &Ctx,
        clip: &Clip,
        out: &mut Vec<Action>,
    ) -> bool {
        if !self.au.warp.on || k.ctrl || k.alt {
            return false;
        }
        let Some(i) = self.au.warp.hot else {
            return false;
        };
        if !matches!(k.key, Some(Key::Delete) | Some(Key::Backspace)) {
            return false;
        }
        if i >= self.au.warp.marks.len() {
            return false;
        }
        let (f, t) = self.au.warp.marks.remove(i);
        self.au.warp.hot = None;
        if f != t || warp::warp_of(clip).is_some() {
            self.warp_render(ctx, clip, out);
        }
        out.push(Action::Redraw);
        true
    }

    /// The clips the markers move: this one and those recorded with it
    /// (its edit group's, the clips selected with it: the same start and
    /// length).
    fn warp_clips(&self, ctx: &Ctx, clip: &Clip) -> Vec<u32> {
        let mut ids = vec![clip.id];
        let p = ctx.project;
        let mut cands: Vec<u32> = ctx.ui.clips.clone();
        if !ctx.status.groups_off {
            if let Some(t) = self.track(ctx) {
                for m in crate::groups::mates(p, t.id) {
                    if let Some(x) = crate::groups::partner(p, clip, m, false) {
                        cands.push(x.id);
                    }
                }
            }
        }
        let len = |c: &Clip| match &c.data {
            ClipData::Audio { frames, .. } => Some(*frames),
            _ => None,
        };
        for id in cands {
            let Some((_, x)) = p.find_clip(id) else {
                continue;
            };
            if !ids.contains(&id)
                && (x.start - clip.start).abs() < 1e-9
                && len(x).is_some()
                && len(x) == len(clip)
                && x.comp.is_empty()
            {
                ids.push(id);
            }
        }
        ids
    }

    /// The markers rendered: one message to the engine, one undo step.
    fn warp_render(&mut self, ctx: &Ctx, clip: &Clip, out: &mut Vec<Action>) {
        let ClipData::Audio { frames, looped, .. } = &clip.data else {
            return;
        };
        if !clip.comp.is_empty() || looped.is_some() {
            out.push(Action::Say(
                "WARP: flatten the comp or unloop the clip first (RENDER CLIP)".into(),
            ));
            return;
        }
        let name = self.track(ctx).map(|t| t.name.clone()).unwrap_or_default();
        let w = &self.au.warp;
        let how = w.how.unwrap_or_else(|| Source::for_name(&name).how());
        let xf = if w.xf > 0 {
            w.xf
        } else {
            (ctx.tm.rate * 0.004).round() as u64
        };
        let n = *frames as i64;
        let marks: Vec<(u64, u64)> = w
            .marks
            .iter()
            .filter(|(f, t)| *f >= 0 && *t >= 0 && *f <= n && *t <= n)
            .map(|(f, t)| (*f as u64, *t as u64))
            .collect();
        out.push(Action::Send(ToEngine::Warp {
            what: "Warp".into(),
            clips: self.warp_clips(ctx, clip),
            guide: Vec::new(),
            marks,
            span: (0, *frames),
            how,
            xf,
            replace: warp::warp_of(clip).is_some(),
        }));
    }

    /// The markers over the wave: where each hit plays (a handle on
    /// top), where it was played when it moved (a faint line), the one
    /// under the mouse lit.
    pub(super) fn draw_warp(&self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let w = &self.au.warp;
        if !w.on {
            return;
        }
        let pal = ctx.pal;
        let roll = self.geo.roll;
        let top = roll.y + 14.0;
        // 1.11.0 quant2: the handles coloured by the timing check (how far
        // each hit plays from the nearest line of the grid).
        let s0 = ctx.tm.beat_to_sample(clip.start);
        let g = self.grid(ctx).max(1e-6);
        let off_ms = |t: i64| {
            let b = ctx.tm.sample_to_beat(s0 + t as f64);
            let line = (b / g).round() * g;
            (ctx.tm.beat_to_secs(b) - ctx.tm.beat_to_secs(line)) * 1000.0
        };
        for (i, (f, t)) in w.marks.iter().enumerate() {
            let x = self.x_of_frame(ctx, clip, *t as f64).round() + 0.5;
            if x < roll.x - 8.0 || x > roll.right() + 8.0 {
                continue;
            }
            let hot = w.hot == Some(i) || w.drag.is_some_and(|d| d.i == i);
            let moved = f != t;
            if moved {
                let xf = self.x_of_frame(ctx, clip, *f as f64).round() + 0.5;
                c.line(xf, top + 6.0, xf, roll.bottom() - 2.0, pal.label, 0.45, 1.0);
                c.line(xf, top + 2.0, x, top + 2.0, pal.accent, 0.8, 1.0);
            }
            let col = if hot || moved { pal.accent } else { pal.text };
            c.line(
                x,
                top,
                x,
                roll.bottom() - 2.0,
                col,
                if hot { 0.95 } else { 0.55 },
                if hot { 1.6 } else { 1.0 },
            );
            let hc = if hot {
                col
            } else {
                super::cliptools::grade_col(Some(off_ms(*t)), pal)
            };
            c.polygon(
                &[(x - 4.5, top - 7.0), (x + 4.5, top - 7.0), (x, top)],
                hc,
                1.0,
            );
        }
        // The hint line says the rest; this says what is missing.
        let tip = if w.rx.is_some() {
            "WARP: finding the hits ..."
        } else if w.marks.is_empty() {
            "WARP: no hits found (Alt+click adds a marker)"
        } else {
            return;
        };
        let tw = c.text_width(Face::Sans, 10.0, tip, 0.0);
        let r = R::new(
            roll.right() - tw - 18.0,
            roll.y + 4.0 + 16.0,
            tw + 10.0,
            16.0,
        );
        if r.x > roll.x {
            c.rrect(r, 3.0, Rgb::BLACK, 0.6);
            c.text(
                Face::Sans,
                10.0,
                r.x + 5.0,
                r.y + 2.0,
                Align::Left,
                Rgb::WHITE,
                1.0,
                tip,
            );
        }
    }
}
