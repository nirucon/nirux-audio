//! The gain envelope of an audio clip in the Edit view (1.4): a line on
//! top of the gain line with points. Shift+click on the gain line (or a
//! click on the envelope line) adds a point, a drag moves it (Shift:
//! fine), a double-click takes it away. LOWER BREATHS and EVEN OUT VOCALS
//! write their points here too.
use super::edit::{AudioGrab, EditView};
use super::edit_draw::cut;
use super::view::Ctx;
use crate::model::{env_at, Clip, ClipData};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Rgb;

/// The envelope's colour (a cool blue that reads over every track
/// colour).
pub const ENV_COL: Rgb = Rgb(120, 196, 236);

/// The envelope, the clip gain and the length.
type EnvOf<'a> = (&'a [(u64, f32)], f32, u64);

fn env_of(c: &Clip) -> Option<EnvOf<'_>> {
    match &c.data {
        ClipData::Audio {
            ext,
            gain_db,
            frames,
            ..
        } => Some((&ext.env, *gain_db, *frames)),
        _ => None,
    }
}

impl EditView {
    /// The envelope point or line under (x, y).
    pub(super) fn env_grab(&self, ctx: &Ctx, c: &Clip, x: f32, y: f32) -> Option<AudioGrab> {
        let (env, gain, frames) = env_of(c)?;
        if env.is_empty() {
            return None;
        }
        for (i, p) in env.iter().enumerate() {
            let px = self.x_of_frame(ctx, c, p.0 as f64);
            let py = self.gain_y(gain + p.1);
            if (x - px).abs() <= 6.0 && (y - py).abs() <= 6.0 {
                return Some(AudioGrab::EnvPoint(i));
            }
        }
        let f = self.frame_at(ctx, c, x);
        if f < 0.0 || f > frames as f64 {
            return None;
        }
        let ly = self.gain_y(gain + env_at(env, f as u64));
        ((y - ly).abs() <= 4.0).then_some(AudioGrab::EnvLine)
    }

    /// The clip with a new envelope point at (x, y): the clip and the
    /// point's index.
    pub(super) fn env_add(&self, ctx: &Ctx, c: &Clip, x: f32, y: f32) -> Option<(Clip, usize)> {
        let mut n = c.clone();
        let (_, gain, frames) = env_of(c)?;
        let f = self.frame_at(ctx, c, x).clamp(0.0, frames as f64) as u64;
        let ClipData::Audio { ext, .. } = &mut n.data else {
            return None;
        };
        let db = if ext.env.is_empty() {
            // The first point sits on the gain line where it is clicked
            // unless it is clicked well off it.
            let d = self.gain_at(y) - gain;
            if d.abs() < 0.6 {
                0.0
            } else {
                d
            }
        } else {
            env_at(&ext.env, f)
        };
        let i = ext.env.partition_point(|p| p.0 < f);
        if ext.env.get(i).is_some_and(|p| p.0 == f) {
            return Some((n, i));
        }
        ext.env.insert(i, (f, (db * 10.0).round() / 10.0));
        Some((n, i))
    }

    /// Point `i` of `base` dragged to (x, y).
    pub(super) fn env_drag(
        &self,
        ctx: &Ctx,
        base: &Clip,
        i: usize,
        x: f32,
        y: f32,
        fine: bool,
    ) -> Clip {
        let mut n = base.clone();
        let Some((_, gain, frames)) = env_of(base) else {
            return n;
        };
        let ClipData::Audio { ext, .. } = &mut n.data else {
            return n;
        };
        let Some(&p) = ext.env.get(i) else {
            return n;
        };
        let lo = if i > 0 { ext.env[i - 1].0 + 1 } else { 0 };
        let hi = ext.env.get(i + 1).map(|q| q.0 - 1).unwrap_or(frames);
        let f = self.frame_at(ctx, base, x).round().max(0.0) as u64;
        let db = self.gain_at(y) - gain;
        let db = if fine {
            // Fine: a tenth of the move from where it was.
            let d0 = p.1;
            d0 + (db - d0) * 0.1
        } else {
            (db * 2.0).round() / 2.0
        };
        ext.env[i] = (f.clamp(lo, hi.max(lo)), db.clamp(-48.0, 24.0));
        n
    }

    /// Point `i` taken away.
    pub(super) fn env_remove(&self, base: &Clip, i: usize) -> Clip {
        let mut n = base.clone();
        if let ClipData::Audio { ext, .. } = &mut n.data {
            if i < ext.env.len() {
                ext.env.remove(i);
            }
        }
        n
    }

    /// Draw the envelope over the waveform.
    pub(super) fn draw_env(&self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let Some((env, gain, frames)) = env_of(clip) else {
            return;
        };
        if env.is_empty() {
            return;
        }
        let roll = self.geo.roll;
        let xs = self.x_of_frame(ctx, clip, 0.0).max(roll.x);
        let xe = self.x_of_frame(ctx, clip, frames as f64).min(roll.right());
        if xe - xs < 1.0 {
            return;
        }
        let n = ((xe - xs) / 2.0).ceil() as usize;
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|k| {
                let x = xs + (xe - xs) * k as f32 / n.max(1) as f32;
                let f = self.frame_at(ctx, clip, x).max(0.0) as u64;
                (x, self.gain_y(gain + env_at(env, f)))
            })
            .collect();
        c.polyline(&pts, Rgb::BLACK, 0.5, 3.0);
        c.polyline(&pts, ENV_COL, 1.0, 1.5);
        for p in env {
            let x = self.x_of_frame(ctx, clip, p.0 as f64);
            let y = self.gain_y(gain + p.1);
            if let Some(r) = cut(R::new(x - 3.5, y - 3.5, 7.0, 7.0), roll) {
                c.rrect(r, 1.5, ENV_COL, 1.0);
                c.rrect_stroke(r, 1.5, Rgb::BLACK, 0.7, 1.0);
            }
        }
    }
}
