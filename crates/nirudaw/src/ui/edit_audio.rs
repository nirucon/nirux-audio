//! The audio clip editor: the waveform with the trimmed-away parts of the
//! file dimmed, trim handles, fade handles with their curves, the clip
//! gain line, splits and takes. Every gesture is one `SetClip` (splits
//! are `SplitClips`).
//!
//! 1.4: a drag on the wave selects a range (its edits are in the right
//! click menu and on Delete, Ctrl+C/X, S), Alt+click splits, Alt+drag
//! slips the contents, the arrows nudge the clip, Alt+wheel zooms the
//! wave vertically, dB lines and red clip marks, the right click menu.
use super::clipmenu::{ClipAct, Local, Sel};
use super::edit::{track_color, AudioGrab, Drag, EditView, Hw};
use super::edit_draw::{cut, fast_rect, grid_lines};
use super::menu::{Menu, Out, Row};
use super::peaks::PeakCache;
use super::view::{Action, Ctx, Mouse, MouseEv, UiChange};
use crate::engine::media::Peaks;
use crate::ipc::{ToEngine, TransportCmd};
use crate::model::{clip_end, db_to_gain, Clip, ClipData};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Rgb;
use std::sync::Arc;

/// The audio editor's own state (kept apart from the MIDI editor's).
#[derive(Default)]
pub struct AudioEdit {
    /// The right click menu.
    pub menu: Option<Menu<ClipAct>>,
    /// The selected range of the clip.
    pub sel: Option<Sel>,
    /// The wave's vertical zoom (1, 2, 4, 8; 0 = 1) when `manual`.
    pub vzoom: f32,
    // 1.6.3 edmix
    /// WAVE X1..X8 chosen; off (the default): WAVE AUTO, the clip's peak
    /// fits about 80 % of the lane. Display only, the sound never changes.
    pub manual: bool,
    /// WAVE AUTO's last fit: (peaks, take source start, length, zoom).
    auto_fit: std::cell::Cell<Option<(usize, u64, u64, f32)>>,
    drag: Option<ADrag>,
    /// A trim edge under the mouse (true: the start).
    hot: Option<bool>,
    // 1.5.0 left
    /// A comp boundary's crossfade dragged in the comp strip.
    pub xf: Option<super::edit_comp::XfDrag>,
    // 1.10.0 quant
    /// WARP: the hits as markers on the wave.
    pub warp: super::edit_warp::WarpEdit,
    // 1.19 spectrum
    /// SPECTRUM: the spectrogram instead of the wave.
    pub spectrum: bool,
}

impl AudioEdit {
    fn vz(&self) -> f32 {
        self.vzoom.clamp(1.0, 8.0)
    }

    /// The zoom the wave is drawn with: WAVE AUTO's fit of the source the
    /// clip plays (`src`, `len` frames of `p`; cached per clip and file),
    /// or the chosen step.
    pub(super) fn zoom(&self, p: &Peaks, src: u64, len: u64) -> f32 {
        if self.manual {
            return self.vz();
        }
        let key = p as *const Peaks as usize ^ p.data.first().map_or(0, |d| d.len());
        if let Some((k, s, l, z)) = self.auto_fit.get() {
            if (k, s, l) == (key, src, len) {
                return z;
            }
        }
        let z = auto_zoom(clip_peak(p, src, len));
        self.auto_fit.set(Some((key, src, len, z)));
        z
    }

    /// WAVE AUTO's zoom as last drawn (1 before the first draw).
    fn auto_now(&self) -> f32 {
        self.auto_fit.get().map(|f| f.3).unwrap_or(1.0)
    }
}

/// WAVE AUTO (1.6.3 edmix): the clip's peak at about 80 % of the lane's
/// half height. Never smaller than X1 (a full-scale clip already fills
/// the lane), at most X16 (a peak near -24 dB); silence stays at X1.
pub(super) const AUTO_FIT: f32 = 0.8;
pub(super) const AUTO_MAX: f32 = 16.0;

pub(super) fn auto_zoom(peak: f32) -> f32 {
    if peak.is_nan() || peak <= 1e-4 {
        return 1.0;
    }
    // The wave's full scale is 0.48 of a channel's height, its room 0.5.
    (AUTO_FIT * 0.5 / 0.48 / peak).clamp(1.0, AUTO_MAX)
}

/// The peak (0..1) of frames `src..src+len` of a file's overview, all
/// channels, from the coarse levels (a long clip costs a few hundred
/// reads).
pub(super) fn clip_peak(p: &Peaks, src: u64, len: u64) -> f32 {
    let step = p.step.max(1);
    let i0 = (src / step) as usize;
    let i1 = ((src + len.max(1)).div_ceil(step) as usize).max(i0 + 1);
    let (lo, hi) = p.range(i0, i1);
    (-(lo as f32)).max(hi as f32) / 127.0
}

/// The dB lines of a channel and which carry a label (1.6.3 edmix): the
/// wave's full scale is `amp` px from the centre line and the channel has
/// `half` px of room on each side; labels are `th` px high, centred on
/// their line. A line needs 6 px from the centre, the edge and the line
/// before it; a label needs 1.2 label heights from the label above it and
/// room inside the channel, so labels never collide at any lane height or
/// zoom. Returns (dB, distance from the centre, labelled), loudest first.
pub(super) fn db_marks(amp: f32, half: f32, th: f32) -> Vec<(f32, f32, bool)> {
    let mut v: Vec<(f32, f32, bool)> = Vec::new();
    let mut last_line = f32::INFINITY;
    let mut last_label = f32::INFINITY;
    for db in DB_LINES {
        let a = db_to_gain(db) * amp;
        if a > half - 6.0 || a < 6.0 || last_line - a < 6.0 {
            continue;
        }
        last_line = a;
        let fits = a + th * 0.5 <= half - 1.0 && a >= th * 0.6;
        let label = fits && last_label - a >= th * 1.2;
        if label {
            last_label = a;
        }
        v.push((db, a, label));
    }
    v
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // 1.4.1 ClipX made Clip larger; a drag is short-lived
enum ADrag {
    /// A press on the wave: a click locates, a drag selects.
    Range {
        f0: u64,
        f1: u64,
        x0: f32,
        moved: bool,
    },
    /// Alt: a click splits at `b`, a drag slips the contents.
    Alt {
        x0: f32,
        b: f64,
        d: i64,
        base: Box<Clip>,
    },
}

/// The vertical zoom steps of the wave.
const VZOOM: [f32; 4] = [1.0, 2.0, 4.0, 8.0];
/// dB lines drawn over the wave (the quieter ones show when it is zoomed).
const DB_LINES: [f32; 7] = [-3.0, -6.0, -12.0, -18.0, -24.0, -36.0, -48.0];
/// The dB labels' size and height.
const DB_TEXT: f32 = 8.5;
pub(super) const DB_TEXT_H: f32 = 11.0;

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
    /// The waveform cache (its own, made now, when the frame gave none).
    pub(super) fn peak_cache(&mut self) -> std::rc::Rc<std::cell::RefCell<PeakCache>> {
        self.peaks
            .get_or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(PeakCache::new())))
            .clone()
    }

    /// The waveform overview of a media file: from the cache, or asked of
    /// its worker (None until it arrives; the frame redraws then).
    pub(super) fn peaks(&mut self, ctx: &Ctx, file: &str) -> Option<Arc<Peaks>> {
        self.peak_cache()
            .borrow_mut()
            .get_for(ctx.dir, file, super::peaks::EDIT)
    }

    /// 1.7.0 perf: the clip shown needs `file`. A file asked for before
    /// that has not arrived is cancelled (unless Record waits for it too),
    /// so a long take the editor has left does not hold the worker up.
    pub(super) fn want_wave(&mut self, ctx: &Ctx, file: &str) {
        if self.wave_file.as_deref() != Some(file) {
            if let Some(old) = self.wave_file.take() {
                self.peak_cache()
                    .borrow_mut()
                    .cancel_for(&old, super::peaks::EDIT);
            }
            self.wave_file = Some(file.to_string());
        }
        self.peaks(ctx, file);
    }

    /// The editor shows no audio clip: cancel what it waited for.
    pub(super) fn leave_wave(&mut self) {
        if let (Some(old), Some(pc)) = (self.wave_file.take(), &self.peaks) {
            pc.borrow_mut().cancel_for(&old, super::peaks::EDIT);
        }
    }

    /// Peaks already loaded (drawing without `&mut`).
    fn peaks_cached(&self, file: &str) -> Option<Arc<Peaks>> {
        self.peaks.as_ref()?.borrow().cached(file)
    }

    /// Tests and offscreen pictures: ask for the edited clip's overview
    /// and wait for the worker, as the frame would over a few frames.
    #[cfg(test)]
    pub(crate) fn load_waves(&mut self, ctx: &Ctx) -> bool {
        let Some(file) = ctx
            .ui
            .edit_clip
            .and_then(|id| ctx.project.find_clip(id))
            .and_then(|(_, c)| c.audio().map(|a| a.file.clone()))
        else {
            return true;
        };
        self.want_wave(ctx, &file);
        self.peak_cache()
            .borrow_mut()
            .wait(std::time::Duration::from_secs(30))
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
        // The right click menu takes the mouse while it is open; a right
        // click outside it opens it again there.
        if let Some(mut menu) = self.au.menu.take() {
            match m.ev {
                MouseEv::Down { button, .. } if button == 3 && !menu.contains(x, y) => {
                    out.push(Action::Redraw);
                }
                MouseEv::Down { .. } => {
                    let o = menu.click(x, y);
                    self.audio_menu_out(menu, o, ctx, out);
                    return true;
                }
                MouseEv::Move => {
                    if menu.hover_at(x, y) {
                        out.push(Action::Redraw);
                    }
                    self.au.menu = Some(menu);
                    return true;
                }
                _ => {
                    self.au.menu = Some(menu);
                    return true;
                }
            }
        }
        // A crossfade in the comp strip being dragged.
        if self.comp_drag(m, ctx, out) {
            return true;
        }
        // 1.10.0 quant: a warp marker being dragged, the one under the
        // mouse.
        if !matches!(m.ev, MouseEv::Down { .. }) {
            if let Some(clip) = self.clip(ctx).cloned() {
                if self.warp_mouse(m, ctx, &clip, out) {
                    return true;
                }
            }
        }
        match m.ev {
            // 1.11.0 nav: smooth scrolling (edit_nav.rs).
            MouseEv::Smooth { dx, dy } => self.smooth(m, dx, dy, ctx, out),
            MouseEv::Down { button, double } => {
                if let Some(&(hw, _)) = g.items.iter().find(|(_, r)| r.contains(x, y)) {
                    self.audio_header_hit(hw, m, ctx, out);
                    return true;
                }
                if !g.r.contains(x, y) {
                    return false;
                }
                let clip = self.clip(ctx).cloned().expect("a clip");
                if button != 2 && self.comp_down(&clip, button, x, y, ctx, out) {
                    return true;
                }
                if button == 2 {
                    self.drag = Some(Drag::Pan {
                        x0: x,
                        y0: y,
                        b0: self.scroll_b,
                        r0: self.scroll_rows,
                    });
                    return true;
                }
                // 1.10.0 quant: WARP takes a click on a marker, Alt+click
                // and double-click on the wave.
                if !g.ruler.contains(x, y) && self.warp_mouse(m, ctx, &clip, out) {
                    return true;
                }
                let b = self.snapped(ctx, self.beat_at(x));
                if button == 3 && !g.ruler.contains(x, y) {
                    self.open_audio_menu(&clip, x, y, ctx, out);
                    return true;
                }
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
                if m.mods.alt {
                    self.au.drag = Some(ADrag::Alt {
                        x0: x,
                        b,
                        d: 0,
                        base: Box::new(clip),
                    });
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
                        let f = self.clip_frame(ctx, &clip, x, m.mods.shift);
                        self.au.drag = Some(ADrag::Range {
                            f0: f,
                            f1: f,
                            x0: x,
                            moved: false,
                        });
                    }
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Drag => {
                if let Some(ad) = self.au.drag.clone() {
                    match ad {
                        ADrag::Range { f0, x0, moved, .. } => {
                            let moved = moved || (x - x0).abs() > 3.0;
                            if let Some(c) = self.clip(ctx).cloned() {
                                let f1 = self.clip_frame(ctx, &c, x, m.mods.shift);
                                self.au.drag = Some(ADrag::Range { f0, f1, x0, moved });
                                if moved {
                                    let secs = f0.abs_diff(f1) as f64
                                        / ctx.project.sample_rate.max(1) as f64;
                                    out.push(Action::Say(format!("selection {secs:.3} s")));
                                }
                            }
                        }
                        ADrag::Alt { x0, b, base, .. } => {
                            let spb = ctx.tm.samples_per_beat(base.start);
                            let k = if m.mods.shift { 0.1 } else { 1.0 };
                            let d = ((x - x0) as f64 / self.ppb as f64 * spb * k).round() as i64;
                            let fl = self.file_len(ctx, &base);
                            self.preview = Some(crate::audioedit::slip(&base, d, fl));
                            let ms = d as f64 * 1000.0 / ctx.project.sample_rate.max(1) as f64;
                            out.push(Action::Say(format!("slip {ms:+.0} ms (Shift: fine)")));
                            self.au.drag = Some(ADrag::Alt { x0, b, d, base });
                        }
                    }
                    out.push(Action::Redraw);
                    return true;
                }
                match self.drag.clone() {
                    Some(Drag::Audio { what, base, .. }) => {
                        let c = self.audio_drag(what, &base, x, y, m.mods.shift, ctx);
                        self.preview = Some(c);
                    }
                    Some(Drag::Pan { x0, b0, .. }) => {
                        self.scroll_b = b0 - ((x - x0) / self.ppb) as f64;
                        self.hand_scrolled(ctx);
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
                if let Some(ad) = self.au.drag.take() {
                    match ad {
                        ADrag::Range { f0, f1, moved, .. } => {
                            let id = self.clip(ctx).map(|c| c.id).unwrap_or(0);
                            let s = Sel::new(id, f0, f1);
                            self.au.sel = (moved && s.len() >= 32).then_some(s);
                            if self.au.sel.is_some() {
                                out.push(Action::Say(
                                    "right-click the selection for its edits (Delete, Ctrl+C, S)"
                                        .into(),
                                ));
                            }
                        }
                        ADrag::Alt { d, b, base, .. } => {
                            if d == 0 {
                                self.preview = None;
                                let at = super::clipmenu::zero_beat(base.id, b, ctx);
                                self.split_at(&base, at, ctx, out);
                            } else if let Some(c) = self.preview.take() {
                                self.commit(c, ctx, out);
                            }
                        }
                    }
                    out.push(Action::Redraw);
                    return true;
                }
                let d = self.drag.take();
                if let (Some(Drag::Audio { what, .. }), Some(mut c)) = (d, self.preview.take()) {
                    // Trims land on a zero crossing (when that is on).
                    if ctx.ui.zero && matches!(what, AudioGrab::TrimStart | AudioGrab::TrimEnd) {
                        c = self.zero_trim(ctx, what, c);
                    }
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
                let hot = match self.audio_grab(ctx, x, y) {
                    Some(AudioGrab::TrimStart) => Some(true),
                    Some(AudioGrab::TrimEnd) => Some(false),
                    _ => None,
                };
                if item(self.hover) != old || hot != self.au.hot {
                    self.au.hot = hot;
                    out.push(Action::Redraw);
                }
                true
            }
            MouseEv::Leave => {
                self.hover = None;
                if self.au.hot.take().is_some() {
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Wheel { dx, dy } => {
                if let Some(&(hw, _)) = g.items.iter().find(|(_, r)| r.contains(x, y)) {
                    self.audio_header_hit(hw, m, ctx, out);
                    return true;
                }
                let d = if dy != 0.0 { dy } else { dx };
                if m.mods.alt {
                    // Alt+wheel: the wave taller or lower (not the sound).
                    self.step_vzoom(d > 0.0, out);
                } else if m.mods.ctrl {
                    self.zoom_x(if d > 0.0 { 1.2 } else { 1.0 / 1.2 }, x);
                    self.hand_scrolled(ctx);
                } else {
                    // 1.11.0 nav: right (dx > 0, Shift+wheel down) and
                    // the wheel down are later, as in Record.
                    self.scroll_b += (if dx != 0.0 { dx } else { -dy } * 60.0 / self.ppb) as f64;
                    self.hand_scrolled(ctx);
                }
                out.push(Action::Redraw);
                true
            }
        }
    }

    /// The selection drawn: the one being dragged, or the one kept.
    fn shown_sel(&self, clip: &Clip) -> Option<Sel> {
        match &self.au.drag {
            Some(ADrag::Range {
                f0,
                f1,
                moved: true,
                ..
            }) => Some(Sel::new(clip.id, *f0, *f1)),
            _ => self.au.sel.filter(|s| s.clip == clip.id),
        }
    }

    /// ZERO X and WAVE from the header (keyboard or click).
    pub(super) fn audio_toggle(&mut self, hw: Hw, up: bool, ctx: &Ctx, out: &mut Vec<Action>) {
        match hw {
            Hw::Zero => out.push(Action::Ui(UiChange::Zero(!ctx.ui.zero))),
            Hw::VZoom => self.cycle_wave(up, out),
            Hw::Warp => self.warp_toggle(out), // 1.10.0 quant
            Hw::Spectrum => self.spectrum_toggle(out), // 1.19 spectrum
            _ => {}
        }
    }

    /// The wave's vertical zoom one step up or down (Alt+wheel). From
    /// WAVE AUTO: the next step past the zoom it had.
    fn step_vzoom(&mut self, up: bool, out: &mut Vec<Action>) {
        let k = if self.au.manual {
            let k = VZOOM
                .iter()
                .position(|v| (*v - self.au.vz()).abs() < 0.01)
                .unwrap_or(0);
            if up {
                (k + 1).min(VZOOM.len() - 1)
            } else {
                k.saturating_sub(1)
            }
        } else {
            let now = self.au.auto_now();
            if up {
                VZOOM
                    .iter()
                    .position(|v| *v > now + 0.01)
                    .unwrap_or(VZOOM.len() - 1)
            } else {
                VZOOM.iter().rposition(|v| *v < now - 0.01).unwrap_or(0)
            }
        };
        self.au.manual = true;
        self.au.vzoom = VZOOM[k];
        out.push(Action::Say(format!(
            "wave x{:.0} (the sound does not change)",
            self.au.vzoom
        )));
    }

    /// The WAVE button (and its key): AUTO, X1, X2, X4, X8 and round
    /// (back: the other way).
    fn cycle_wave(&mut self, up: bool, out: &mut Vec<Action>) {
        // 0 is AUTO, then the steps.
        let n = VZOOM.len() + 1;
        let k = if self.au.manual {
            1 + VZOOM
                .iter()
                .position(|v| (*v - self.au.vz()).abs() < 0.01)
                .unwrap_or(0)
        } else {
            0
        };
        let k = if up { (k + 1) % n } else { (k + n - 1) % n };
        if k == 0 {
            self.au.manual = false;
            out.push(Action::Say(
                "wave AUTO: fits the clip's peak (the sound does not change)".into(),
            ));
        } else {
            self.au.manual = true;
            self.au.vzoom = VZOOM[k - 1];
            out.push(Action::Say(format!(
                "wave x{:.0} (the sound does not change)",
                self.au.vzoom
            )));
        }
    }

    /// The clip frame under x (on the grid unless `free`), inside it.
    fn clip_frame(&self, ctx: &Ctx, c: &Clip, x: f32, free: bool) -> u64 {
        let b = if free {
            self.beat_at(x)
        } else {
            self.snapped(ctx, self.beat_at(x))
        };
        let n = fields(c).map(|f| f.0).unwrap_or(0) as i64;
        crate::audioedit::frame_at(c, b, ctx.tm).clamp(0, n) as u64
    }

    /// A file's length in frames (from its overview).
    fn file_len(&self, _ctx: &Ctx, c: &Clip) -> Option<u64> {
        let p = self.peaks_cached(&c.audio()?.file)?;
        Some(p.data.first().map(|d| d.len()).unwrap_or(0) as u64 * p.step)
    }

    /// A trimmed clip with the trimmed edge moved to a zero crossing.
    fn zero_trim(&self, ctx: &Ctx, what: AudioGrab, c: Clip) -> Clip {
        let Some((frames, ..)) = fields(&c) else {
            return c;
        };
        let tm = ctx.tm;
        match what {
            AudioGrab::TrimStart => {
                let z = crate::audioedit::snap_zero(ctx.dir, &c, 0);
                if z == 0 || z >= frames {
                    return c;
                }
                let b = crate::audioedit::beat_at(&c, z, tm);
                super::record::trim_clip(&c, true, b, tm).unwrap_or(c)
            }
            AudioGrab::TrimEnd => {
                let z = crate::audioedit::snap_zero(ctx.dir, &c, frames);
                let b = crate::audioedit::beat_at(&c, z, tm);
                super::record::trim_clip(&c, false, b, tm).unwrap_or(c)
            }
            _ => c,
        }
    }

    /// The right click menu: the selection's edits first, then the
    /// clip's (the rows Edit has no place for left out).
    fn open_audio_menu(&mut self, clip: &Clip, x: f32, y: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        let here = self.snapped(ctx, self.beat_at(x));
        let mut ui = ctx.ui.clone();
        ui.clips = vec![clip.id];
        let c2 = Ctx { ui: &ui, ..*ctx };
        let rows = keep_rows(super::clipmenu::rows_at(clip, &c2, Some(here), self.au.sel));
        let menu = Menu::open(rows, x + 2.0, y + 2.0, self.geo.r);
        self.au.menu = Some(menu);
        out.push(Action::Redraw);
    }

    fn audio_menu_out(
        &mut self,
        menu: Menu<ClipAct>,
        o: Out<ClipAct>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let a = match o {
            Out::Keep => {
                self.au.menu = Some(menu);
                out.push(Action::Redraw);
                return;
            }
            Out::Close => {
                out.push(Action::Redraw);
                return;
            }
            Out::Pick(a) => a,
        };
        let Some(clip) = self.clip(ctx).map(|c| c.id) else {
            return;
        };
        let mut ui = ctx.ui.clone();
        ui.clips = vec![clip];
        let c2 = Ctx { ui: &ui, ..*ctx };
        match super::clipmenu::act(&a, clip, &c2, out) {
            Local::ClearSel => self.au.sel = None,
            Local::Color(ids, ci) => {
                let color = (ci != 255).then_some(ci);
                for id in ids {
                    if let Some((_, c)) = ctx.project.find_clip(id) {
                        let mut n = (**c).clone();
                        n.color = color;
                        out.push(Action::Op(Op::SetClip { clip: n }));
                    }
                }
            }
            _ => {}
        }
        out.push(Action::Redraw);
    }

    /// Keys on the selection: Delete closes the gap, Shift+Delete leaves
    /// silence, Ctrl+C/X copy or cut, S splits at its edges, Escape
    /// drops it.
    fn audio_sel_key(
        &mut self,
        k: &KeyEvent,
        clip: &Clip,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        use crate::audioedit::RangeEdit;
        let Some(s) = self.au.sel.filter(|s| s.clip == clip.id) else {
            self.au.sel = None;
            return false;
        };
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        let a = match (k.key, ch) {
            (Some(Key::Escape), _) => {
                self.au.sel = None;
                out.push(Action::Redraw);
                return true;
            }
            (Some(Key::Delete), _) | (Some(Key::Backspace), _) if !k.ctrl && !k.alt => {
                ClipAct::Range(
                    s,
                    if k.shift {
                        RangeEdit::Silence
                    } else {
                        RangeEdit::Delete
                    },
                )
            }
            (_, Some('c')) if k.ctrl && !k.shift && !k.alt => ClipAct::RangeCopy(s, false),
            (_, Some('x')) if k.ctrl && !k.shift && !k.alt => ClipAct::RangeCopy(s, true),
            (_, Some('s')) if !k.ctrl && !k.alt && !k.shift => ClipAct::Range(s, RangeEdit::Split),
            // 1.5.0 groove: Q quantizes the hits in the selection.
            (_, Some('q')) if !k.ctrl && !k.alt && !k.shift => {
                ClipAct::ToolRange(s, super::cliptools::Tool::Quantize)
            }
            // 1.11.0 quant2: Alt+Q TIMING CHECK; tempo-from: Alt+Shift+Q
            // TEMPO MAP FROM TRACK, both on the selection.
            (_, Some('q')) if !k.ctrl && k.alt => ClipAct::ToolRange(
                s,
                if k.shift {
                    super::cliptools::Tool::TempoTrack
                } else {
                    super::cliptools::Tool::Timing
                },
            ),
            _ => return false,
        };
        if super::clipmenu::act(&a, clip.id, ctx, out) == Local::ClearSel {
            self.au.sel = None;
        }
        out.push(Action::Redraw);
        true
    }

    pub(super) fn snapped(&self, ctx: &Ctx, b: f64) -> f64 {
        if ctx.ui.snap {
            super::edit::snap_beat(ctx.tm, b, self.snap_grid(ctx), false)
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
            Hw::Zero => out.push(Action::Ui(UiChange::Zero(!ctx.ui.zero))),
            Hw::VZoom if matches!(m.ev, MouseEv::Wheel { .. }) => self.step_vzoom(up, out),
            Hw::VZoom => self.cycle_wave(up, out),
            Hw::Warp => self.warp_toggle(out), // 1.10.0 quant
            Hw::Spectrum => self.spectrum_toggle(out), // 1.19 spectrum
            Hw::Follow => self.toggle_follow(),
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
        if let Some(mut menu) = self.au.menu.take() {
            let o = menu.key(k);
            self.audio_menu_out(menu, o, ctx, out);
            return true;
        }
        let Some(clip) = self.clip(ctx).cloned() else {
            return false;
        };
        // 1.10.0 quant: Delete over a warp marker removes it.
        if self.warp_key(k, ctx, &clip, out) {
            return true;
        }
        if self.audio_sel_key(k, &clip, ctx, out) {
            return true;
        }
        // Ctrl+V: the copied audio at the play position on this track.
        if k.ctrl && !k.alt && k.ch().map(|c| c.to_ascii_lowercase()) == Some('v') {
            let to = self.track(ctx).map(|t| t.id);
            let ops = super::clipmenu::paste_ops(ctx.status.beat, to);
            if ops.is_empty() {
                out.push(Action::Say("nothing copied yet".into()));
            } else {
                out.push(Action::Op(Op::Batch { ops }));
            }
            return true;
        }
        // The arrows nudge the clip: the grid; Shift 10 ms; Alt+Shift 1 ms.
        if matches!(k.key, Some(Key::Left) | Some(Key::Right)) && !k.ctrl && (!k.alt || k.shift) {
            let step = if k.shift {
                let ms = if k.alt { 1.0 } else { 10.0 };
                let s0 = ctx.tm.beat_to_sample(clip.start);
                ctx.tm.sample_to_beat(s0 + ms * ctx.tm.rate / 1000.0) - clip.start
            } else {
                self.grid(ctx)
            };
            let d = if k.key == Some(Key::Left) {
                -step.min(clip.start)
            } else {
                step
            };
            if d.abs() > 1e-12 {
                out.push(Action::Op(Op::MoveClips {
                    ids: vec![clip.id],
                    beats: d,
                    tracks: 0,
                }));
            }
            return true;
        }
        // 1.11.0 quant2: Alt+Q TIMING CHECK; tempo-from: Alt+Shift+Q
        // TEMPO MAP FROM TRACK.
        if k.alt && !k.ctrl && k.ch().map(|c| c.to_ascii_lowercase()) == Some('q') {
            let tool = if k.shift {
                super::cliptools::Tool::TempoTrack
            } else {
                super::cliptools::Tool::Timing
            };
            super::cliptools::open(clip.id, tool, None);
            out.push(Action::Redraw);
            return true;
        }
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
        if k.shift && ch.is_some_and(|c| c.is_ascii_alphabetic() && c != 'z' && c != 'w') {
            return false;
        }
        match ch {
            Some('s') => {
                // At the mouse when it is over the clip, else the playhead.
                let at = self
                    .hover
                    .filter(|(x, y)| self.geo.roll.contains(*x, *y))
                    .map(|(x, _)| self.snapped(ctx, self.beat_at(x)))
                    .filter(|b| *b > clip.start && *b < clip_end(&clip, ctx.tm))
                    .unwrap_or(ctx.status.beat);
                let at = super::clipmenu::zero_beat(clip.id, at, ctx);
                self.split_at(&clip, at, ctx, out);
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
            // 1.5.0 groove: Q is QUANTIZE AUDIO (the hits to the grid), as
            // Q quantizes the notes of a MIDI clip.
            Some('q') if !k.ctrl && !k.alt => {
                super::cliptools::open(clip.id, super::cliptools::Tool::Quantize, None);
                out.push(Action::Redraw);
                true
            }
            Some('f') => {
                self.toggle_follow();
                true
            }
            // 1.10.0 quant: Shift+W shows the warp markers (W is the
            // start, as in REAPER).
            Some('w') if k.shift => {
                self.warp_toggle(out);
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
        for (b, lvl) in grid_lines(ctx.tm, b0, b1, self.snap_grid(ctx), self.ppb) {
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
        self.want_wave(ctx, &file);
        let loading = self
            .peaks
            .as_ref()
            .is_some_and(|sh| sh.borrow().loading(&file));
        // 1.19 spectrum: the spectrogram when it is there (the wave while
        // it is made).
        let spec_drawn =
            self.au.spectrum && self.draw_spectrum(c, ctx, clip, &file, src, (frames, gain), tcol);
        match self.peaks_cached(&file) {
            _ if spec_drawn => {}
            Some(p) => self.draw_wave(c, ctx, clip, &p, src, (frames, fi, fo, gain), tcol),
            None if loading => {
                // 1.7.0 perf: a light placeholder (the clip's centre line)
                // until the worker's overview arrives and the frame redraws.
                let (x0, x1) = (xs.max(roll.x), xe.min(roll.right()));
                if x1 > x0 {
                    let y = (roll.cy()).floor();
                    fast_rect(c, R::new(x0, y, x1 - x0, 1.0), tcol, 0.35);
                }
                c.text(
                    Face::Sans,
                    12.0,
                    roll.cx(),
                    roll.cy() - 8.0,
                    Align::Center,
                    pal.label,
                    1.0,
                    "Loading the waveform...",
                );
            }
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
        self.draw_comp_strip(c, ctx, clip, tcol);
        // 1.10.0 quant
        self.warp_sync(ctx, clip);
        self.draw_warp(c, ctx, clip);
        // Handles: fades at the top corners, trims at the edges.
        for (x, on) in [(xfi, fi > 0), (xfo, fo > 0)] {
            if x >= roll.x - 5.0 && x <= roll.right() + 5.0 {
                let r = R::new(x - 4.5, top - 4.5, 9.0, 9.0);
                c.rrect(r, 2.0, if on { pal.accent } else { pal.chassis_hi }, 1.0);
                c.rrect_stroke(r, 2.0, Rgb::BLACK, 0.6, 1.0);
            }
        }
        // The selected range: lit, with its length on top.
        if let Some(sel) = self.shown_sel(clip) {
            let xa = self.x_of_frame(ctx, clip, sel.f0 as f64).max(roll.x);
            let xb = self.x_of_frame(ctx, clip, sel.f1 as f64).min(roll.right());
            if xb > xa {
                let r = R::new(xa, roll.y + 1.0, xb - xa, roll.h - 1.0);
                c.rect(r, pal.accent, if pal.light { 0.18 } else { 0.2 });
                fast_rect(c, R::new(xa, r.y, 1.0, r.h), pal.accent, 0.95);
                fast_rect(c, R::new(xb - 1.0, r.y, 1.0, r.h), pal.accent, 0.95);
                let secs = sel.len() as f64 / ctx.tm.rate;
                let t = format!("{secs:.3} s");
                let tw = c.text_width(Face::Sans, 10.0, &t, 0.0);
                if tw + 14.0 < r.w {
                    let lr = R::new(xa + 6.0, roll.bottom() - 22.0, tw + 10.0, 16.0);
                    c.rrect(lr, 3.0, Rgb::BLACK, 0.6);
                    c.text(
                        Face::Sans,
                        10.0,
                        lr.x + 5.0,
                        lr.y + 2.0,
                        Align::Left,
                        Rgb::WHITE,
                        1.0,
                        &t,
                    );
                }
            }
        }
        for (k, x) in [xs, xe].into_iter().enumerate() {
            let hot = self.au.hot == Some(k == 0);
            if let Some(r) = cut(R::new(x - 1.5, roll.y, 3.0, roll.h), roll) {
                fast_rect(c, r, if hot { pal.accent } else { tcol }, 1.0);
                let gy = roll.cy();
                let gw = if hot { 9.0 } else { 7.0 };
                if let Some(g) = cut(R::new(x - gw * 0.5, gy - 14.0, gw, 28.0), roll) {
                    c.rrect(g, 2.0, if hot { pal.accent } else { tcol }, 1.0);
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
        // Hidden handles (1.5.1): the dimmed file beyond a trim edge is
        // audio that drags out; the edge under the mouse says how much.
        if let Some(left) = self.au.hot {
            let len = self
                .peaks_cached(&file)
                .map(|p| p.data.first().map(|d| d.len()).unwrap_or(0) as u64 * p.step);
            let (l, r) = super::handles::of(clip, len);
            let n = if left { l } else { r };
            if n > 0 {
                let x = if left { xs } else { xe };
                let anchor = R::new(x - 4.5, roll.cy() - 14.0, 9.0, 28.0);
                super::widgets::tooltip(
                    c,
                    anchor,
                    roll,
                    pal,
                    &super::handles::tip(n, ctx.project.sample_rate),
                );
            }
        }
    }

    // 1.19 spectrum
    /// SPECTRUM on or off (display only).
    fn spectrum_toggle(&mut self, out: &mut Vec<Action>) {
        self.au.spectrum = !self.au.spectrum;
        out.push(Action::Say(
            if self.au.spectrum {
                "SPECTRUM: low notes at the bottom, high at the top, brighter is louder"
            } else {
                "SPECTRUM off: the wave"
            }
            .into(),
        ));
        out.push(Action::Redraw);
    }

    /// The spectrogram of the clip's file over the roll: each device
    /// column reads the level of detail its zoom needs. False while there
    /// is none yet (the wave is drawn meanwhile).
    #[allow(clippy::too_many_arguments)]
    fn draw_spectrum(
        &self,
        c: &mut Canvas,
        ctx: &Ctx,
        clip: &Clip,
        file: &str,
        src: f64,
        (frames, gain): (u64, f32),
        tcol: Rgb,
    ) -> bool {
        use super::spectro::{self, ROWS};
        let pal = ctx.pal;
        let roll = self.geo.roll;
        let path = ctx.dir.join(file);
        let fpp = ((self.frame_at(ctx, clip, roll.x + 1.0) - self.frame_at(ctx, clip, roll.x))
            .abs()
            / c.scale.max(1.0) as f64)
            .max(1e-6);
        let file_len = self
            .peaks_cached(file)
            .map(|p| p.data.first().map(|d| d.len()).unwrap_or(0) as u64 * p.step)
            .unwrap_or(frames) as usize;
        let cache = spectro::cache();
        let Some(sp) = cache.get(&path, spectro::lod_for(fpp), file_len) else {
            if !cache.failed(&path) {
                c.text(
                    Face::Sans,
                    9.0,
                    roll.right() - 8.0,
                    roll.y + 6.0,
                    Align::Right,
                    pal.label,
                    1.0,
                    "Making the spectrum...",
                );
            }
            return false;
        };
        // The colours: dark, the track's colour, the accent, white.
        let lut: Vec<[u8; 3]> = (0..256)
            .map(|i| {
                // A curve: the room's noise stays dark, the sound shines.
                let v = (i as f32 / 255.0).powf(1.6);
                let col = if v < 0.4 {
                    pal.inset.mix(tcol, v / 0.4 * 0.7)
                } else if v < 0.75 {
                    tcol.mix(pal.accent, (v - 0.4) / 0.35)
                } else {
                    pal.accent.mix(Rgb::WHITE, (v - 0.75) / 0.25 * 0.9)
                };
                [col.0, col.1, col.2]
            })
            .collect();
        let lp = crate::audioedit::audio_loop(clip);
        let pos = |f: f64| -> f64 {
            match lp {
                Some((l, ph)) if f >= 0.0 && f < frames as f64 => (f + ph as f64) % l as f64,
                _ => f,
            }
        };
        let top = roll.y + 8.0;
        let bot = roll.bottom() - 8.0;
        let x0 = self
            .x_of_frame(ctx, clip, if lp.is_some() { 0.0 } else { -src })
            .max(roll.x);
        let x1 = self
            .x_of_frame(
                ctx,
                clip,
                if lp.is_some() {
                    frames as f64
                } else {
                    file_len as f64 - src
                },
            )
            .min(roll.right());
        if x1 <= x0 {
            return true;
        }
        // The clip gain moves the shading (dB per step of 255).
        let shift = (gain / spectro::DB_RANGE * 255.0).round() as i32;
        let s = c.scale;
        let (ox, oy) = c.origin;
        let dev = |v: f32, o: f32| ((v - o) * s).round();
        let (mut dx0, mut dx1) = (dev(x0, ox), dev(x1, ox));
        let (mut dy0, mut dy1) = (dev(top, oy), dev(bot, oy));
        if let Some(cl) = c.clip {
            dx0 = dx0.max(dev(cl.x, ox));
            dx1 = dx1.min(dev(cl.right(), ox));
            dy0 = dy0.max(dev(cl.y, oy));
            dy1 = dy1.min(dev(cl.bottom(), oy));
        }
        let (pw, ph) = (c.pm.width() as f32, c.pm.height() as f32);
        let (dx0, dx1) = (dx0.max(0.0) as usize, dx1.min(pw) as usize);
        let (dy0, dy1) = (dy0.max(0.0) as usize, dy1.min(ph) as usize);
        if dx1 <= dx0 || dy1 <= dy0 {
            return true;
        }
        // Each device row's spectrogram row (top: the highest).
        let (ty, by) = (dev(top, oy), dev(bot, oy));
        let rows: Vec<usize> = (dy0..dy1)
            .map(|y| {
                let f = 1.0 - (y as f32 + 0.5 - ty) / (by - ty).max(1.0);
                ((f * (ROWS - 1) as f32).round().max(0.0) as usize).min(ROWS - 1)
            })
            .collect();
        let w = c.pm.width() as usize;
        let hop = sp.hop as f64;
        let col_of = |x: usize| -> (usize, usize) {
            let lx = x as f32 / s + ox;
            let a = pos(self.frame_at(ctx, clip, lx) + src).max(0.0);
            let b = pos(self.frame_at(ctx, clip, lx + 1.0 / s) + src).max(0.0);
            let (a, b) = (a.min(b), a.max(b));
            (
                (a / hop) as usize,
                ((b / hop) as usize).max((a / hop) as usize),
            )
        };
        let pixels = c.pm.pixels_mut();
        for x in dx0..dx1 {
            let (ca, cb) = col_of(x);
            if ca >= sp.cols {
                continue;
            }
            let cb = cb.min(sp.cols - 1).min(ca + 64);
            for (k, y) in (dy0..dy1).enumerate() {
                let r = rows[k];
                let mut v = 0u8;
                for col in ca..=cb {
                    v = v.max(sp.at(col, r));
                }
                let v = (v as i32 + if v > 0 { shift } else { 0 }).clamp(0, 255) as usize;
                let [r8, g8, b8] = lut[v];
                if let Some(px) = tiny_skia::PremultipliedColorU8::from_rgba(r8, g8, b8, 255) {
                    pixels[y * w + x] = px;
                }
            }
        }
        // The file outside the clip (its hidden handles) is dimmed, as the
        // wave is.
        let (xs, xe) = (
            self.x_of_frame(ctx, clip, 0.0),
            self.x_of_frame(ctx, clip, frames as f64),
        );
        if xs > x0 {
            fast_rect(c, R::new(x0, top, xs - x0, bot - top), Rgb::BLACK, 0.55);
        }
        if x1 > xe {
            fast_rect(c, R::new(xe, top, x1 - xe, bot - top), Rgb::BLACK, 0.55);
        }
        // Frequency marks at the left.
        for (f, t) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
            if f >= sp.f_hi {
                continue;
            }
            let r = spectro::freq_row(f, sp.f_hi) / (ROWS - 1) as f32;
            let y = bot - r * (bot - top);
            fast_rect(c, R::new(roll.x, y.round(), 18.0, 1.0), pal.text, 0.5);
            c.text(
                Face::Sans,
                8.0,
                roll.x + 20.0,
                y - 5.0,
                Align::Left,
                pal.text,
                0.8,
                t,
            );
        }
        true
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
        // A looped clip plays its source again: inside the clip, frame f
        // shows source frame (f + phase) % len.
        let lp = crate::audioedit::audio_loop(clip);
        let take_src = clip.audio().map(|a| a.src).unwrap_or(0);
        let played = lp.map(|(l, _)| l).unwrap_or(frames);
        let vz = self.au.zoom(p, take_src, played);
        let pos = |f: f64| -> f64 {
            match lp {
                Some((l, ph)) if f >= 0.0 && f < frames as f64 => (f + ph as f64) % l as f64,
                _ => f,
            }
        };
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
        let (x_file0, x_file1) = match lp {
            // A loop has no file outside it worth showing.
            Some(_) => (
                self.x_of_frame(ctx, clip, 0.0).max(roll.x),
                self.x_of_frame(ctx, clip, frames as f64).min(roll.right()),
            ),
            None => (x_file0, x_file1),
        };
        // The clip gain's value plate (drawn later, at the clip's left).
        let plate = {
            let ty = (self.gain_y(gain) - 15.0).max(roll.y + 2.0);
            (ty - 2.0, ty + 14.0)
        };
        let plate_left = self.x_of_frame(ctx, clip, 0.0).max(roll.x) < roll.x + 26.0;
        for (ch, data) in p.data.iter().enumerate().take(chans) {
            let cy = roll.y + 8.0 + ch_h * (ch as f32 + 0.5);
            let amp = ch_h * 0.48 * vz;
            let half = ch_h * 0.5 - 1.0;
            fast_rect(
                c,
                R::new(x_file0, cy, x_file1 - x_file0, 1.0),
                pal.edge,
                0.6,
            );
            // dB lines (of the file, before the clip gain), labelled at
            // the left when there is room.
            // 1.6.3 edmix: labels centred on their lines, the set chosen
            // by the room (`db_marks`), the line starting after its label.
            for (db, a, label) in db_marks(amp, half, DB_TEXT_H) {
                // Not under the clip gain's value plate (it would peek out).
                let ly = cy - a - DB_TEXT_H * 0.5;
                let label = label && !(plate_left && ly < plate.1 && ly + DB_TEXT_H > plate.0);
                let lx = if label { roll.x + 26.0 } else { roll.x };
                fast_rect(
                    c,
                    R::new(lx, (cy - a).round(), roll.right() - lx, 1.0),
                    pal.edge,
                    0.3,
                );
                fast_rect(
                    c,
                    R::new(roll.x, (cy + a).round(), roll.w, 1.0),
                    pal.edge,
                    0.3,
                );
                if label {
                    c.text(
                        Face::Sans,
                        DB_TEXT,
                        roll.x + 22.0,
                        (cy - a - DB_TEXT_H * 0.5).round(),
                        Align::Right,
                        pal.label,
                        0.8,
                        &format!("{db:.0}"),
                    );
                }
            }
            if chans == 2 && ch_h > 60.0 {
                let lr = if ch == 0 { "L" } else { "R" };
                c.text(
                    Face::Sans,
                    9.0,
                    roll.right() - 12.0,
                    cy - half + 2.0,
                    Align::Left,
                    pal.label,
                    0.9,
                    lr,
                );
            }
            let mut marks: Vec<f32> = Vec::new();
            // Segments: 0 before the clip, 1 in it, 2 after it.
            let mut segs: [Vec<(f32, f32, f32)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            let mut last_seg = usize::MAX;
            let mut x = x_file0;
            loop {
                let xe = (x + dx).min(x_file1);
                let xm = (x + xe) * 0.5;
                let (lo, hi, mid) = if fine {
                    let f = self.frame_at(ctx, clip, xm);
                    let (lo, hi) = super::peaks::at(p, Some(ch), src + pos(f));
                    (lo, hi, f)
                } else {
                    let f0 = self.frame_at(ctx, clip, x);
                    let f1 = self.frame_at(ctx, clip, xe);
                    let p0 = pos(f0);
                    let p1 = p0 + (f1 - f0).max(0.0);
                    let i0 = ((src + p0) / step).floor().max(0.0) as usize;
                    let i1 = (((src + p1) / step).ceil() as usize).clamp(i0 + 1, n);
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
                if (hi >= 0.995 || lo <= -0.995) && marks.last().is_none_or(|m| xm - m >= 2.0) {
                    marks.push(xm);
                }
                let top = (cy - (hi * k).clamp(0.0, 1.0) * amp - 0.5).max(cy - half);
                let bot = (cy - (lo * k).clamp(-1.0, 0.0) * amp + 0.5).min(cy + half);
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
                wave_fill(c, s, dx, col, a, e);
            }
            // Full scale in the file: red marks at the channel's edges.
            for mx in marks {
                fast_rect(c, R::new(mx - 0.5, cy - half, 1.5, 4.0), pal.warn, 0.95);
                fast_rect(
                    c,
                    R::new(mx - 0.5, cy + half - 4.0, 1.5, 4.0),
                    pal.warn,
                    0.95,
                );
            }
        }
    }
}

/// The wave's body as one device column per point (1.6.3 edmix): the
/// same look as `widgets::envelope` (a fill and a lighter outline), but
/// the fill is plain pixel spans, so a tall wave (WAVE AUTO, X8) costs
/// what a low one does instead of a path fill over its whole area.
fn wave_fill(c: &mut Canvas, cols: &[(f32, f32, f32)], dx: f32, col: Rgb, a: f32, edge: f32) {
    if cols.len() < 2 {
        return;
    }
    let h = dx * 0.5;
    for &(x, t, b) in cols {
        if b > t {
            fast_rect(c, R::new(x - h, t, dx, b - t), col, a);
        }
    }
    if edge <= 0.0 {
        return;
    }
    let ec = col.mix(Rgb::WHITE, 0.25);
    // A dense wave's outline zigzags over its whole height: there a
    // stroked line costs its length, so it is drawn as one span per
    // column (what a one pixel line is at that density anyway). A calm
    // outline (zoomed in, quiet) stays a smooth stroked line.
    let travel: f32 = cols
        .windows(2)
        .map(|w| (w[1].1 - w[0].1).abs() + (w[1].2 - w[0].2).abs())
        .sum();
    if travel > 6.0 * cols.len() as f32 {
        let px = 1.0 / c.scale.max(1.0);
        for w in cols.windows(2) {
            let (x0, x1) = (w[0].0, w[1].0);
            for (a0, a1) in [(w[0].1, w[1].1), (w[0].2, w[1].2)] {
                let (lo, hi) = (a0.min(a1), a0.max(a1));
                fast_rect(
                    c,
                    R::new(x0, lo - px * 0.5, x1 - x0, hi - lo + px),
                    ec,
                    edge,
                );
            }
        }
    } else {
        let top: Vec<(f32, f32)> = cols.iter().map(|&(x, t, _)| (x, t)).collect();
        let bot: Vec<(f32, f32)> = cols.iter().map(|&(x, _, b)| (x, b)).collect();
        c.polyline(&top, ec, edge, 1.0);
        c.polyline(&bot, ec, edge, 1.0);
    }
}

fn set_gain(c: &mut Clip, db: f32) {
    if let ClipData::Audio { gain_db, .. } = &mut c.data {
        *gain_db = db;
    }
}

/// The clip menu's rows without those Edit has no place for (rename,
/// comp lanes, export, open in Edit).
fn keep_rows(rows: Vec<Row<ClipAct>>) -> Vec<Row<ClipAct>> {
    rows.into_iter()
        .filter_map(|r| match r {
            Row::Item {
                act: Some(ref a), ..
            } if matches!(
                a,
                ClipAct::Rename
                    | ClipAct::CompLanes
                    | ClipAct::Export
                    | ClipAct::Edit
                    | ClipAct::Comp(super::comps_ui::CompAct::Rename(_))
            ) =>
            {
                None
            }
            Row::Sub { label, rows } => Some(Row::Sub {
                label,
                rows: keep_rows(rows),
            }),
            r => Some(r),
        })
        .collect()
}

/// The gain envelope's dB at clip frame `f` (0 without one).
fn clip_env_db(c: &Clip, f: f64) -> f32 {
    crate::model::env_at(crate::model::clip_env(c), f.max(0.0) as u64)
}
