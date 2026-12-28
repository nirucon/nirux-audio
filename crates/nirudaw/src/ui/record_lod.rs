//! 1.11.0 merge: Record zoomed far out (a whole album in view). Clips
//! narrower than `LOD_PX` draw as merged blocks per track and pixel
//! column (body, header band, the wave from the peaks' coarse levels and
//! an outline), not each clip whole with its rounded corners, name,
//! fades and handles, which nobody can see at that size: 11,000 clips at
//! once took over 100 ms a frame. The blocks are opaque fills in the
//! colours a clip has over the lane (plain row fills, the cheapest there
//! are). Clips `LOD_PX` wide or wider draw as before, pixel for pixel.
use super::*;

/// Clips narrower than this (logical pixels) draw as blocks.
pub(super) const LOD_PX: f32 = 8.0;

#[cfg(test)]
thread_local! {
    /// Tests and the bench: every clip whole, as before (the pictures
    /// and times to compare with).
    pub(super) static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What a column shows; neighbouring columns with the same make one
/// block.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    col: Rgb,
    mute: bool,
    sel: bool,
    /// Notes (drawn fainter than a wave, as a clip's small notes read).
    midi: bool,
}

/// One pixel column of a track's narrow clips: the look, the wave (min
/// and max with the gain in; None where the audio has ended), the notes'
/// rows (`NOTE_ROWS` bins from the bottom) and whether a clip starts
/// here (a thin edge, so neighbouring clips still read as clips).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Col {
    look: Look,
    wave: Option<(f32, f32)>,
    notes: u32,
    edge: bool,
}

/// The rows a MIDI clip's notes are put in.
const NOTE_ROWS: u32 = 32;

/// A track's narrow clips, column by column from the timeline's left.
#[derive(Default)]
pub(super) struct Lod {
    x0: f32,
    cols: Vec<Option<Col>>,
    any: bool,
}

impl Lod {
    pub(super) fn new(tl: R) -> Lod {
        Lod {
            x0: tl.x,
            cols: vec![None; tl.w.max(0.0).ceil() as usize],
            any: false,
        }
    }
}

impl RecordView {
    /// Whether `clip` at `cr` draws as part of a block (too narrow to
    /// show more; comp lanes and a slip in progress draw whole).
    pub(super) fn lod_narrow(&self, cr: R, t: &Track, clip: &Clip) -> bool {
        #[cfg(test)]
        if OFF.with(|o| o.get()) {
            return false;
        }
        cr.w < LOD_PX
            && !self.comp_view(t, clip)
            && !matches!(self.drag, Some(Drag::Slip { clip: id, .. }) if id == clip.id)
    }

    /// `clip` (narrow, at `cr`) into the track's columns.
    pub(super) fn lod_add(&self, lod: &mut Lod, cr: R, clip: &Clip, t: &Track, ctx: &Ctx) {
        let n = lod.cols.len() as isize;
        let i0 = ((cr.x - lod.x0).round() as isize).max(0);
        let i1 = ((cr.right() - lod.x0).round() as isize).max(i0 + 1).min(n);
        if i1 <= i0 || i0 >= n {
            return;
        }
        let look = Look {
            col: w::track_color(clip.color.unwrap_or(t.color), ctx.pal),
            mute: clip.mute,
            sel: ctx.ui.clips.contains(&clip.id),
            midi: clip.is_midi(),
        };
        let ppb = self.ppb.max(1e-6) as f64;
        // A MIDI clip's notes: the rows they are in, as draw_clip spreads
        // them (at least an octave, centred on what is played).
        let mut notes = 0u32;
        if let Some(m) = clip.midi().filter(|m| !m.notes.is_empty()) {
            let lo = m.notes.iter().map(|n| n.key()).min().unwrap_or(60) as f32;
            let hi = m.notes.iter().map(|n| n.key()).max().unwrap_or(60) as f32;
            let range = (hi - lo).max(12.0);
            let lo = (lo + hi) * 0.5 - range * 0.5;
            for n in &m.notes {
                let pos = (n.key() as f32 - lo + 0.5) / (range + 1.0);
                notes |= 1 << ((pos * NOTE_ROWS as f32).max(0.0) as u32).min(NOTE_ROWS - 1);
            }
        }
        // The wave of each column: an audio clip's from its peaks (the
        // coarse levels: a few reads a column).
        let wave: Box<dyn Fn(f32) -> Option<(f32, f32)> + '_> = match &clip.data {
            ClipData::Midi { .. } => Box::new(|_| None),
            ClipData::Audio {
                frames, gain_db, ..
            } => {
                let frames = *frames;
                let gain = crate::model::db_to_gain(*gain_db).min(2.0);
                let tk = clip.audio().cloned();
                let peaks = tk
                    .as_ref()
                    .and_then(|tk| self.peaks.borrow_mut().get(ctx.dir, &tk.file));
                match (peaks, tk) {
                    (Some(p), Some(tk)) => {
                        let tm = ctx.tm;
                        let s0 = tm.beat_to_sample(clip.start);
                        let b_start = tm.sample_to_beat(s0);
                        let lp = crate::audioedit::audio_loop(clip);
                        let cx = cr.x;
                        Box::new(move |x: f32| {
                            let a = b_start + (x - cx) as f64 / ppb;
                            let b = a + 1.0 / ppb;
                            let fa = (tm.beat_to_sample(a) - s0).max(0.0) as u64;
                            let fb = ((tm.beat_to_sample(b) - s0).max(0.0) as u64).min(frames);
                            if fa >= frames {
                                return None;
                            }
                            let sa = match lp {
                                Some((l, ph)) => (fa + ph) % l.max(1),
                                None => fa,
                            };
                            let mut sb = sa + fb.saturating_sub(fa).max(1);
                            if let Some((l, _)) = lp {
                                sb = sb.min(l).max(sa + 1);
                            }
                            let (lo, hi) = peaks::span(&p, tk.src + sa, tk.src + sb);
                            Some((lo * gain, hi * gain))
                        })
                    }
                    _ => Box::new(|_| None),
                }
            }
        };
        for i in i0..i1 {
            let x = lod.x0 + i as f32;
            let w = wave(x);
            let edge = i == i0 && i1 - i0 >= 3;
            let slot = &mut lod.cols[i as usize];
            *slot = Some(match *slot {
                Some(c) if c.look == look => Col {
                    look,
                    wave: match (c.wave, w) {
                        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
                        (a, b) => a.or(b),
                    },
                    notes: c.notes | notes,
                    edge: c.edge || edge,
                },
                _ => Col {
                    look,
                    wave: w,
                    notes,
                    edge,
                },
            });
        }
        lod.any = true;
    }

    /// The blocks of a track's narrow clips in its row.
    pub(super) fn lod_draw(&self, c: &mut Canvas, lod: &Lod, row: &Row, ctx: &Ctx) {
        if !lod.any {
            return;
        }
        let pal = ctx.pal;
        let lane_bg = pal.inset.mix(pal.chassis_lo, 0.5);
        let y = (row.y + 1.0).round();
        let h = (row.h - 2.0).round();
        if h < 2.0 {
            return;
        }
        let inner = R::new(0.0, y + 16.0, 0.0, h - 17.0);
        let mid = inner.cy().round();
        let amp = inner.h * 0.46;
        let n = lod.cols.len();
        let mut i = 0;
        while i < n {
            let Some(first) = lod.cols[i] else {
                i += 1;
                continue;
            };
            let look = first.look;
            let mut j = i + 1;
            while j < n && lod.cols[j].is_some_and(|c| c.look == look) {
                j += 1;
            }
            let x0 = lod.x0 + i as f32;
            let bw = (j - i) as f32;
            // A clip's colours as they come out over the lane (draw_clip:
            // the body at 0.78, 0.35 muted; the head opaque; the wave at
            // 0.85; the outline black at 0.45), mixed here so every fill
            // is opaque.
            let col = look.col;
            let body = lane_bg.mix(col.mix(lane_bg, 0.62), if look.mute { 0.35 } else { 0.78 });
            let head = if look.mute {
                col.mix(lane_bg, 0.6)
            } else {
                col
            };
            let edge = |under: Rgb| {
                if look.sel {
                    pal.accent
                } else {
                    under.mix(Rgb::BLACK, 0.45)
                }
            };
            c.rect(R::new(x0, y, bw, h), body, 1.0);
            c.rect(R::new(x0, y, bw, 15.0), head, 1.0);
            c.rect(
                R::new(x0, y + 15.0, bw, 1.0),
                body.mix(Rgb::WHITE, if pal.light { 0.25 } else { 0.06 }),
                1.0,
            );
            if inner.h > 4.0 {
                let fg = if pal.light {
                    col.mix(Rgb::BLACK, 0.35)
                } else {
                    col.mix(Rgb::WHITE, 0.45)
                };
                let a = if look.midi { 0.6 } else { 0.85 } * if look.mute { 0.45 } else { 1.0 };
                let wave = body.mix(fg, a);
                // Neighbouring columns with the same span are one fill.
                let mut k = i;
                while k < j {
                    let span = |c: &Option<Col>| {
                        c.and_then(|c| c.wave).map(|(lo, hi)| {
                            let top = (mid - hi.max(0.0) * amp - 0.5).round().max(inner.y);
                            let bot = (mid - lo.min(0.0) * amp + 0.5).round().min(inner.bottom());
                            (top, bot)
                        })
                    };
                    let s = span(&lod.cols[k]);
                    let mut e = k + 1;
                    while e < j && span(&lod.cols[e]) == s {
                        e += 1;
                    }
                    if let Some((top, bot)) = s.filter(|(t, b)| b > t) {
                        c.rect(
                            R::new(lod.x0 + k as f32, top, (e - k) as f32, bot - top),
                            wave,
                            1.0,
                        );
                    }
                    k = e;
                }
                // Notes: a short line per row with notes, along the
                // columns that have them.
                let ih = inner.h - 6.0;
                let rows = lod.cols[i..j]
                    .iter()
                    .fold(0u32, |m, c| m | c.map_or(0, |c| c.notes));
                for b in (0..NOTE_ROWS).filter(|b| rows & (1 << b) != 0) {
                    let has = |c: &Option<Col>| c.is_some_and(|c| c.notes & (1 << b) != 0);
                    let ny =
                        (inner.bottom() - 3.0 - (b as f32 + 0.5) / NOTE_ROWS as f32 * ih - 1.0)
                            .round();
                    let mut k = i;
                    while k < j {
                        if !has(&lod.cols[k]) {
                            k += 1;
                            continue;
                        }
                        let mut e = k + 1;
                        while e < j && has(&lod.cols[e]) {
                            e += 1;
                        }
                        c.rect(
                            R::new(lod.x0 + k as f32, ny, (e - k) as f32, 2.0),
                            wave,
                            1.0,
                        );
                        k = e;
                    }
                }
            }
            // Where each clip starts: a thin edge, as the clips' outlines.
            for (k, cl) in lod.cols[i..j].iter().enumerate() {
                if k > 0 && cl.is_some_and(|c| c.edge) {
                    let x = x0 + k as f32;
                    c.rect(R::new(x, y, 1.0, 15.0), edge(head), 1.0);
                    c.rect(R::new(x, y + 15.0, 1.0, h - 15.0), edge(body), 1.0);
                }
            }
            // The outline (the accent, 2 px, when selected).
            let ow = if look.sel { 2.0f32.min(bw) } else { 1.0 };
            c.rect(R::new(x0, y, bw, ow), edge(head), 1.0);
            c.rect(R::new(x0, y + h - ow, bw, ow), edge(body), 1.0);
            if bw > 2.0 * ow {
                for x in [x0, x0 + bw - ow] {
                    c.rect(R::new(x, y + ow, ow, 15.0 - ow), edge(head), 1.0);
                    c.rect(R::new(x, y + 15.0, ow, h - 15.0 - ow), edge(body), 1.0);
                }
            }
            i = j;
        }
    }
}
