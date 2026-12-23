//! The audio clip editor: the waveform with the trimmed-away parts of the
//! file dimmed, trim handles, fade handles with their curves, the clip
//! gain line, splits and takes. Every gesture is one `SetClip` (splits
//! are `SplitClips`).
use super::edit::{track_color, AudioGrab, Drag, EditView, Hw};
use super::edit_draw::{cut, fast_rect, grid_lines};
use super::view::{Action, Ctx, Mouse, MouseEv, UiChange};
use super::widgets as w;
use crate::engine::media::Peaks;
use crate::ipc::{ToEngine, TransportCmd};
use crate::model::{clip_end, db_to_gain, Clip, ClipData};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Rgb;
use std::sync::Arc;

/// The gain line's range in dB.
const GAIN_MIN: f32 = -36.0;
const GAIN_MAX: f32 = 12.0;
/// Shortest clip in frames.
const MIN_FRAMES: u64 = 64;

/// The audio fields of a clip: (frames, fade in, fade out, gain dB).
fn fields(c: &Clip) -> Option<(u64, u64, u64, f32)> {
    match &c.data {
        ClipData::Audio {
            frames,
            fade_in,
            fade_out,
            gain_db,
            ..
        } => Some((*frames, *fade_in, *fade_out, *gain_db)),
        _ => None,
    }
}

impl EditView {
    /// The waveform overview of a media file (cached per file).
    pub(super) fn peaks(&mut self, ctx: &Ctx, file: &str) -> Option<Arc<Peaks>> {
        if let Some(p) = self.peaks.get(file) {
            return p.clone();
        }
        let p = Peaks::for_file(&ctx.dir.join(file)).map(Arc::new);
        self.peaks.insert(file.to_string(), p.clone());
        p
    }

    /// Peaks already loaded (drawing without `&mut`).
    fn peaks_cached(&self, file: &str) -> Option<Arc<Peaks>> {
        self.peaks.get(file).cloned().flatten()
    }

    /// The y of a gain in the wave area, and back.
    pub(super) fn gain_y(&self, db: f32) -> f32 {
        let r = self.geo.roll;
        let t = (GAIN_MAX - db.clamp(GAIN_MIN, GAIN_MAX)) / (GAIN_MAX - GAIN_MIN);
        r.y + 8.0 + t * (r.h - 16.0)
    }

    pub(super) fn gain_at(&self, y: f32) -> f32 {
        let r = self.geo.roll;
        let t = ((y - r.y - 8.0) / (r.h - 16.0).max(1.0)).clamp(0.0, 1.0);
        let db = GAIN_MAX - t * (GAIN_MAX - GAIN_MIN);
        (db * 10.0).round() / 10.0
    }

    /// The x of a frame offset from the clip start.
    pub(super) fn x_of_frame(&self, ctx: &Ctx, c: &Clip, f: f64) -> f32 {
        let s = ctx.tm.beat_to_sample(c.start) + f;
        self.x_of(ctx.tm.sample_to_beat(s))
    }

    /// The frame offset from the clip start at x.
    pub(super) fn frame_at(&self, ctx: &Ctx, c: &Clip, x: f32) -> f64 {
        ctx.tm.beat_to_sample(self.beat_at(x)) - ctx.tm.beat_to_sample(c.start)
    }

    pub(super) fn fade_text(&self, ctx: &Ctx, c: &Clip, inn: bool) -> String {
        let Some((_, fi, fo, _)) = fields(c) else {
            return String::new();
        };
        let f = if inn { fi } else { fo };
        let ms = f as f64 * 1000.0 / ctx.tm.rate;
        if ms >= 1000.0 {
            format!("{:.2} s", ms / 1000.0)
        } else {
            format!("{ms:.0} ms")
        }
    }

    /// The handle or line under (x, y).
    pub fn audio_grab(&self, ctx: &Ctx, x: f32, y: f32) -> Option<AudioGrab> {
        let c = self.clip(ctx)?;
        let (frames, fi, fo, gain) = fields(c)?;
        let roll = self.geo.roll;
        if !roll.contains(x, y) {
            return None;
        }
        let xs = self.x_of_frame(ctx, c, 0.0);
        let xe = self.x_of_frame(ctx, c, frames as f64);
        let xfi = self.x_of_frame(ctx, c, fi as f64);
        let xfo = self.x_of_frame(ctx, c, (frames - fo.min(frames)) as f64);
        let top = roll.y + 6.0;
        if (x - xfi).abs() <= 8.0 && (y - top).abs() <= 9.0 {
            return Some(AudioGrab::FadeIn);
        }
        if (x - xfo).abs() <= 8.0 && (y - top).abs() <= 9.0 {
            return Some(AudioGrab::FadeOut);
        }
        if (x - xs).abs() <= 6.0 {
            return Some(AudioGrab::TrimStart);
        }
        if (x - xe).abs() <= 6.0 {
            return Some(AudioGrab::TrimEnd);
        }
        if let Some(g) = self.env_grab(ctx, c, x, y) {
            return Some(g);
        }
        if x > xs && x < xe && (y - self.gain_y(gain)).abs() <= 5.0 {
            return Some(AudioGrab::Gain);
        }
        None
    }

    pub(super) fn audio_mouse(&mut self, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let (x, y) = (m.x, m.y);
        let g = self.geo.clone();
        match m.ev {
            MouseEv::Down { button, double } => {
                if let Some(&(hw, _)) = g.items.iter().find(|(_, r)| r.contains(x, y)) {
                    self.audio_header_hit(hw, m, ctx, out);
                    return true;
                }
                if !g.r.contains(x, y) {
                    return false;
                }
                let clip = self.clip(ctx).cloned().expect("a clip");
                if button == 2 {
                    self.drag = Some(Drag::Pan {
                        x0: x,
                        y0: y,
                        b0: self.scroll_b,
                        r0: self.scroll_rows,
                    });
                    return true;
                }
                let b = self.snapped(ctx, self.beat_at(x));
                if g.ruler.contains(x, y) || button != 1 {
                    out.push(Action::Send(ToEngine::Transport {
                        cmd: TransportCmd::Locate { beat: b.max(0.0) },
                    }));
                    self.drag = Some(Drag::Ruler);
                    return true;
                }
                if m.mods.ctrl {
                    self.split_at(&clip, b, ctx, out);
                    return true;
                }
                match self.audio_grab(ctx, x, y) {
                    // The gain envelope: Shift+click on the gain line or a
                    // click on the envelope adds a point and drags it; a
                    // double-click on a point takes it away.
                    Some(AudioGrab::EnvPoint(i)) if double => {
                        let c = self.env_remove(&clip, i);
                        self.commit(c, ctx, out);
                    }
                    Some(AudioGrab::EnvLine) => {
                        if let Some((c, i)) = self.env_add(ctx, &clip, x, y) {
                            self.preview = Some(c.clone());
                            self.drag = Some(Drag::Audio {
                                what: AudioGrab::EnvPoint(i),
                                base: c,
                            });
                        }
                    }
                    Some(AudioGrab::Gain) if m.mods.shift && !double => {
                        if let Some((c, i)) = self.env_add(ctx, &clip, x, y) {
                            self.preview = Some(c.clone());
                            self.drag = Some(Drag::Audio {
                                what: AudioGrab::EnvPoint(i),
                                base: c,
                            });
                        }
                    }
                    Some(AudioGrab::Gain) if double => {
                        let mut c = clip;
                        set_gain(&mut c, 0.0);
                        self.commit(c, ctx, out);
                    }
                    Some(what) => {
                        self.drag = Some(Drag::Audio { what, base: clip });
                    }
                    None => {
                        out.push(Action::Send(ToEngine::Transport {
                            cmd: TransportCmd::Locate { beat: b.max(0.0) },
                        }));
                        self.drag = Some(Drag::Ruler);
                    }
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Drag => {
                match self.drag.clone() {
                    Some(Drag::Audio { what, base, .. }) => {
                        let c = self.audio_drag(what, &base, x, y, m.mods.shift, ctx);
                        self.preview = Some(c);
                    }
                    Some(Drag::Pan { x0, b0, .. }) => {
                        self.scroll_b = b0 - ((x - x0) / self.ppb) as f64;
                    }
                    Some(Drag::Ruler) => {
                        let b = self.snapped(ctx, self.beat_at(x)).max(0.0);
                        out.push(Action::Send(ToEngine::Transport {
                            cmd: TransportCmd::Locate { beat: b },
                        }));
                    }
                    _ => {}
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Up { .. } => {
                let d = self.drag.take();
                if let (Some(Drag::Audio { .. }), Some(c)) = (d, self.preview.take()) {
                    self.commit(c, ctx, out);
                }
                self.preview = None;
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let item = |h: Option<(f32, f32)>| {
                    h.and_then(|(x, y)| g.items.iter().find(|(_, r)| r.contains(x, y)).map(|i| i.0))
                };
                let old = item(self.hover);
                self.hover = Some((x, y));
                if item(self.hover) != old {
                    out.push(Action::Redraw);
                }
                true
            }
            MouseEv::Leave => {
                self.hover = None;
                false
            }
            MouseEv::Wheel { dx, dy } => {
                if let Some(&(hw, _)) = g.items.iter().find(|(_, r)| r.contains(x, y)) {
                    self.audio_header_hit(hw, m, ctx, out);
                    return true;
                }
                let d = if dy != 0.0 { dy } else { dx };
                if m.mods.ctrl {
                    self.zoom_x(if d > 0.0 { 1.2 } else { 1.0 / 1.2 }, x);
                } else {
                    self.scroll_b -= (d * 60.0 / self.ppb) as f64;
                }
                out.push(Action::Redraw);
                true
            }
        }
    }

    fn snapped(&self, ctx: &Ctx, b: f64) -> f64 {
        if ctx.ui.snap {
            super::edit::snap_beat(ctx.tm, b, self.grid(ctx), false)
        } else {
            b
        }
    }

    fn split_at(&mut self, clip: &Clip, at: f64, ctx: &Ctx, out: &mut Vec<Action>) {
        if at <= clip.start || at >= clip_end(clip, ctx.tm) {
            out.push(Action::Say("The split point is outside the clip".into()));
            return;
        }
        out.push(Action::Op(Op::SplitClips {
            ids: vec![clip.id],
            at,
        }));
    }

    /// The clip after dragging `what` to (x, y).
    fn audio_drag(
        &mut self,
        what: AudioGrab,
        base: &Clip,
        x: f32,
        y: f32,
        fine: bool,
        ctx: &Ctx,
    ) -> Clip {
        if let AudioGrab::EnvPoint(i) = what {
            return self.env_drag(ctx, base, i, x, y, fine);
        }
        let mut c = base.clone();
        let file_len = c
            .audio()
            .map(|a| a.file.clone())
            .and_then(|f| self.peaks(ctx, &f))
            .map(|p| p.data.first().map(|d| d.len()).unwrap_or(0) as u64 * p.step);
        let src = c.audio().map(|a| a.src).unwrap_or(0);
        let start_s = ctx.tm.beat_to_sample(base.start);
        let at = match what {
            AudioGrab::TrimStart | AudioGrab::TrimEnd => self.snapped(ctx, self.beat_at(x)),
            _ => self.beat_at(x),
        };
        let rel = (ctx.tm.beat_to_sample(at) - start_s).round() as i64;
        let gain = self.gain_at(y);
        let mut shifted = 0.0;
        let ClipData::Audio {
            frames,
            takes,
            fade_in,
            fade_out,
            gain_db,
            ..
        } = &mut c.data
        else {
            return c;
        };
        match what {
            AudioGrab::TrimStart => {
                let min_src = takes.iter().map(|t| t.src).min().unwrap_or(0) as i64;
                let d = rel.clamp(-min_src, *frames as i64 - MIN_FRAMES as i64);
                for t in takes.iter_mut() {
                    t.src = (t.src as i64 + d) as u64;
                }
                *frames = (*frames as i64 - d) as u64;
                c.start = ctx.tm.sample_to_beat(start_s + d as f64);
                shifted = d as f64;
                *fade_in = (*fade_in).min(*frames - (*fade_out).min(*frames));
            }
            AudioGrab::TrimEnd => {
                let max = file_len
                    .map(|l| l.saturating_sub(src))
                    .unwrap_or(u64::MAX)
                    .max(MIN_FRAMES);
                *frames = (rel.max(MIN_FRAMES as i64) as u64).min(max);
                *fade_out = (*fade_out).min(*frames - (*fade_in).min(*frames));
            }
            AudioGrab::FadeIn => {
                *fade_in = (rel.max(0) as u64).min(*frames - (*fade_out).min(*frames));
            }
            AudioGrab::FadeOut => {
                let from_end = (*frames as i64 - rel).max(0) as u64;
                *fade_out = from_end.min(*frames - (*fade_in).min(*frames));
            }
            AudioGrab::EnvPoint(_) | AudioGrab::EnvLine => {}
            AudioGrab::Gain => {
                let g = if fine {
                    (gain * 10.0).round() / 10.0
                } else {
                    (gain * 2.0).round() / 2.0
                };
                *gain_db = g;
            }
        }
        crate::comp::shift(&mut c, shifted);
        c
    }

    fn audio_header_hit(&mut self, hw: Hw, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) {
        let back = matches!(m.ev, MouseEv::Down { button: 3, .. });
        let up = match m.ev {
            MouseEv::Wheel { dx, dy } => {
                if dy != 0.0 {
                    dy > 0.0
                } else {
                    dx > 0.0
                }
            }
            _ => !back,
        };
        let d = if up { 1 } else { -1 };
        match hw {
            Hw::Snap => out.push(Action::Ui(UiChange::Snap(!ctx.ui.snap))),
            Hw::Follow => self.follow = !self.follow,
            Hw::TakePrev | Hw::TakeNext => {
                let mut c = match self.clip(ctx).cloned() {
                    Some(c) => c,
                    None => return,
                };
                let n = c.takes() as i32;
                if n > 1 {
                    let dd = if hw == Hw::TakePrev { -1 } else { 1 };
                    c.take = (c.take as i32 + dd).rem_euclid(n) as usize;
                    out.push(Action::Say(format!("Take {} of {n}", c.take + 1)));
                    self.commit(c, ctx, out);
                }
            }
            _ => self.audio_header(hw, d, m, ctx, out),
        }
        out.push(Action::Redraw);
    }

    /// Gain and fades from the header: click (right click: down) or wheel.
    pub(super) fn audio_header(
        &mut self,
        hw: Hw,
        d: i32,
        _m: &Mouse,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(mut c) = self.clip(ctx).cloned() else {
            return;
        };
        let rate = ctx.tm.rate;
        if let ClipData::Audio {
            frames,
            fade_in,
            fade_out,
            gain_db,
            ..
        } = &mut c.data
        {
            let step = (0.01 * rate) as i64 * d as i64;
            match hw {
                Hw::Gain => *gain_db = (*gain_db + 0.5 * d as f32).clamp(GAIN_MIN, GAIN_MAX),
                Hw::FadeIn => {
                    *fade_in = ((*fade_in as i64 + step).max(0) as u64).min(*frames - *fade_out)
                }
                Hw::FadeOut => {
                    *fade_out = ((*fade_out as i64 + step).max(0) as u64).min(*frames - *fade_in)
                }
                _ => return,
            }
        }
        self.commit(c, ctx, out);
    }

    pub(super) fn audio_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some(clip) = self.clip(ctx).cloned() else {
            return false;
        };
        if k.ctrl || k.alt {
            return false;
        }
        if let Some(key) = k.key {
            return match key {
                Key::Up | Key::Down => {
                    let d = if key == Key::Up { 1.0 } else { -1.0 };
                    let by = if k.shift { 0.1 } else { 1.0 } * d;
                    let mut c = clip;
                    let g = (super::edit_draw::audio_gain(&c) + by).clamp(GAIN_MIN, GAIN_MAX);
                    set_gain(&mut c, (g * 10.0).round() / 10.0);
                    out.push(Action::Say(format!(
                        "Clip gain {:+.1} dB",
                        (g * 10.0).round() / 10.0
                    )));
                    self.commit(c, ctx, out);
                    true
                }
                _ => false,
            };
        }
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        // Shift+letters are other keys (Shift+F the FX panel, Shift+E
        // record): never the plain one. Shift+Z fits like Z.
        if k.shift && ch.is_some_and(|c| c.is_ascii_alphabetic() && c != 'z') {
            return false;
        }
        match ch {
            Some('s') => {
                self.split_at(&clip, ctx.status.beat, ctx, out);
                true
            }
            Some('0') => {
                let mut c = clip;
                set_gain(&mut c, 0.0);
                self.commit(c, ctx, out);
                true
            }
            Some('[') | Some(']') => {
                let n = clip.takes() as i32;
                if n > 1 {
                    let d = if k.ch() == Some('[') { -1 } else { 1 };
                    let mut c = clip;
                    c.take = (c.take as i32 + d).rem_euclid(n) as usize;
                    out.push(Action::Say(format!("Take {} of {n}", c.take + 1)));
                    self.commit(c, ctx, out);
                }
                true
            }
            Some('z') => {
                self.fit(&clip, ctx);
                true
            }
            Some('f') => {
                self.follow = !self.follow;
                true
            }
            Some('+') | Some('=') => {
                self.zoom_x(1.25, self.geo.roll.cx());
                true
            }
            Some('-') => {
                self.zoom_x(1.0 / 1.25, self.geo.roll.cx());
                true
            }
            _ => false,
        }
    }

    pub(super) fn draw_audio(&mut self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let pal = ctx.pal;
        let roll = self.geo.roll;
        let Some((frames, fi, fo, gain)) = fields(clip) else {
            return;
        };
        fast_rect(c, roll, pal.inset, 1.0);
        let (b0, b1) = (self.beat_at(roll.x), self.beat_at(roll.right()));
        for (b, lvl) in grid_lines(ctx.tm, b0, b1, self.grid(ctx), self.ppb) {
            if lvl == 2 {
                continue;
            }
            let x = self.x_of(b).round();
            if let Some(r) = cut(R::new(x, roll.y, 1.0, roll.h), roll) {
                fast_rect(c, r, pal.edge, if lvl == 0 { 0.8 } else { 0.35 });
            }
        }
        let tcol = self
            .track(ctx)
            .map(|t| track_color(t.color, pal))
            .unwrap_or(pal.accent);
        let xs = self.x_of_frame(ctx, clip, 0.0);
        let xe = self.x_of_frame(ctx, clip, frames as f64);
        // The clip's body.
        if let Some(r) = cut(R::new(xs, roll.y, xe - xs, roll.h), roll) {
            fast_rect(c, r, tcol, if pal.light { 0.10 } else { 0.08 });
        }
        let file = clip.audio().map(|a| a.file.clone()).unwrap_or_default();
        let src = clip.audio().map(|a| a.src).unwrap_or(0) as f64;
        if self.peaks_cached(&file).is_none() && !self.peaks.contains_key(&file) {
            self.peaks(ctx, &file);
        }
        match self.peaks_cached(&file) {
            Some(p) => self.draw_wave(c, ctx, clip, &p, src, (frames, fi, fo, gain), tcol),
            None => {
                c.text(
                    Face::Sans,
                    12.0,
                    roll.cx(),
                    roll.cy() - 8.0,
                    Align::Center,
                    pal.warn,
                    1.0,
                    &format!("Missing media: {file}"),
                );
            }
        }
        // Fades: the curve and the shaded part above it.
        let top = roll.y + 6.0;
        let bottom = roll.bottom() - 2.0;
        let xfi = self.x_of_frame(ctx, clip, fi as f64);
        let xfo = self.x_of_frame(ctx, clip, (frames - fo.min(frames)) as f64);
        let shade = if pal.light { 0.12 } else { 0.35 };
        if fi > 0 {
            c.polygon(&[(xs, top), (xfi, top), (xs, bottom)], Rgb::BLACK, shade);
            c.line(xs, bottom, xfi, top, pal.text, 0.9, 1.3);
        }
        if fo > 0 {
            c.polygon(&[(xfo, top), (xe, top), (xe, bottom)], Rgb::BLACK, shade);
            c.line(xfo, top, xe, bottom, pal.text, 0.9, 1.3);
        }
        // Gain line and its value.
        let gy = self.gain_y(gain);
        if let Some(r) = cut(R::new(xs, gy - 0.75, xe - xs, 1.5), roll) {
            fast_rect(c, r, pal.accent, 0.9);
            let t = format!("{gain:+.1} dB");
            let tx = (r.x + 8.0).max(roll.x + 8.0);
            // A dark plate under the value: it sits over the wave.
            let tw = c.text_width(Face::Sans, 10.0, &t, 0.0);
            let ty = (gy - 15.0).max(roll.y + 2.0);
            c.rrect(
                R::new(tx - 5.0, ty - 2.0, tw + 10.0, 16.0),
                3.0,
                Rgb::BLACK,
                0.55,
            );
            c.text(Face::Sans, 10.0, tx, ty, Align::Left, pal.accent, 1.0, &t);
        }
        self.draw_env(c, ctx, clip);
        // Handles: fades at the top corners, trims at the edges.
        for (x, on) in [(xfi, fi > 0), (xfo, fo > 0)] {
            if x >= roll.x - 5.0 && x <= roll.right() + 5.0 {
                let r = R::new(x - 4.5, top - 4.5, 9.0, 9.0);
                c.rrect(r, 2.0, if on { pal.accent } else { pal.chassis_hi }, 1.0);
                c.rrect_stroke(r, 2.0, Rgb::BLACK, 0.6, 1.0);
            }
        }
        for x in [xs, xe] {
            if let Some(r) = cut(R::new(x - 1.5, roll.y, 3.0, roll.h), roll) {
                fast_rect(c, r, tcol, 1.0);
                let gy = roll.cy();
                if let Some(g) = cut(R::new(x - 3.5, gy - 14.0, 7.0, 28.0), roll) {
                    c.rrect(g, 2.0, tcol, 1.0);
                    for k in 0..3 {
                        fast_rect(
                            c,
                            R::new(x - 2.0, gy - 5.0 + k as f32 * 4.0, 4.0, 1.0),
                            Rgb::BLACK,
                            0.5,
                        );
                    }
                }
            }
        }
        fast_rect(c, R::new(roll.x, roll.y, roll.w, 1.0), pal.edge, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_wave(
        &self,
        c: &mut Canvas,
        ctx: &Ctx,
        clip: &Clip,
        p: &Peaks,
        src: f64,
        (frames, fi, fo, gain): (u64, u64, u64, f32),
        tcol: Rgb,
    ) {
        let pal = ctx.pal;
        let roll = self.geo.roll;
        let n = p.data.first().map(|d| d.len()).unwrap_or(0);
        if n == 0 || p.channels == 0 {
            return;
        }
        let step = p.step as f64;
        let file_len = n as f64 * step;
        let chans = p.channels.min(2);
        let ch_h = (roll.h - 16.0) / chans as f32;
        let g = db_to_gain(gain);
        let x_file0 = self.x_of_frame(ctx, clip, -src).max(roll.x);
        let x_file1 = self.x_of_frame(ctx, clip, file_len - src).min(roll.right());
        if x_file1 <= x_file0 {
            return;
        }
        let dim = pal.label;
        // Columns half a pixel apart at HiDPI; closer than one overview
        // point per column the outline is interpolated (a smooth line).
        let dx = 1.0 / c.scale.clamp(1.0, 2.0);
        let fpp = (self.frame_at(ctx, clip, x_file0 + 1.0) - self.frame_at(ctx, clip, x_file0))
            .abs()
            .max(1e-9);
        let fine = fpp * (dx as f64) < step;
        for (ch, data) in p.data.iter().enumerate().take(chans) {
            let cy = roll.y + 8.0 + ch_h * (ch as f32 + 0.5);
            let amp = ch_h * 0.48;
            fast_rect(
                c,
                R::new(x_file0, cy, x_file1 - x_file0, 1.0),
                pal.edge,
                0.6,
            );
            // Segments: 0 before the clip, 1 in it, 2 after it.
            let mut segs: [Vec<(f32, f32, f32)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            let mut last_seg = usize::MAX;
            let mut x = x_file0;
            loop {
                let xe = (x + dx).min(x_file1);
                let xm = (x + xe) * 0.5;
                let (lo, hi, mid) = if fine {
                    let f = self.frame_at(ctx, clip, xm);
                    let (lo, hi) = super::peaks::at(p, Some(ch), src + f);
                    (lo, hi, f)
                } else {
                    let f0 = self.frame_at(ctx, clip, x);
                    let f1 = self.frame_at(ctx, clip, xe);
                    let i0 = ((src + f0) / step).floor().max(0.0) as usize;
                    let i1 = (((src + f1) / step).ceil() as usize).clamp(i0 + 1, n);
                    if i0 >= n {
                        break;
                    }
                    let (mut lo, mut hi) = (0i8, 0i8);
                    for &(a, b) in &data[i0..i1] {
                        lo = lo.min(a);
                        hi = hi.max(b);
                    }
                    (lo as f32 / 127.0, hi as f32 / 127.0, (f0 + f1) * 0.5)
                };
                let seg = if mid < 0.0 {
                    0
                } else if mid < frames as f64 {
                    1
                } else {
                    2
                };
                let mut k = 1.0;
                if seg == 1 {
                    k = g * db_to_gain(clip_env_db(clip, mid));
                    if fi > 0 && mid < fi as f64 {
                        k *= (mid / fi as f64) as f32;
                    }
                    let left = frames as f64 - mid;
                    if fo > 0 && left < fo as f64 {
                        k *= (left / fo as f64) as f32;
                    }
                }
                let top = cy - (hi * k).clamp(0.0, 1.0) * amp - 0.5;
                let bot = cy - (lo * k).clamp(-1.0, 0.0) * amp + 0.5;
                // The segments meet: a point on the border is in both.
                if seg != last_seg && last_seg != usize::MAX {
                    if let Some(&p) = segs[last_seg].last() {
                        segs[seg].push(p);
                    }
                }
                last_seg = seg;
                segs[seg].push((xm, top, bot));
                if xe >= x_file1 {
                    break;
                }
                x = xe;
            }
            for (i, s) in segs.iter().enumerate() {
                let (col, a, e) = if i == 1 {
                    (tcol, 0.78, 0.9)
                } else {
                    (dim, 0.3, 0.0)
                };
                w::envelope(c, s, col, a, e);
            }
        }
    }
}

fn set_gain(c: &mut Clip, db: f32) {
    if let ClipData::Audio { gain_db, .. } = &mut c.data {
        *gain_db = db;
    }
}

/// The gain envelope's dB at clip frame `f` (0 without one).
fn clip_env_db(c: &Clip, f: f64) -> f32 {
    crate::model::env_at(crate::model::clip_env(c), f.max(0.0) as u64)
}
