//! Hidden handles (1.5.1): audio in a clip's file before its start or
//! after its end, there to be dragged out (a FROM CURSOR count-in, the
//! round trip before the cursor, a trimmed edge). Record and Edit mark
//! them with a small notch at the clip's bottom corner and say how much
//! there is when the mouse rests on the edge.
use crate::model::{Clip, ClipData};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Rgb;

/// Below this a handle is not worth a mark (the overview's own rounding
/// is up to one peak step).
pub const MIN_FRAMES: u64 = 480;

/// The frames before and after `clip` in its file (`file_len`: the
/// file's length, None while unknown). Plain audio clips only: comps,
/// audio loops and MIDI have none.
pub fn of(clip: &Clip, file_len: Option<u64>) -> (u64, u64) {
    let ClipData::Audio { frames, looped, .. } = &clip.data else {
        return (0, 0);
    };
    if looped.is_some() || !clip.comp.is_empty() {
        return (0, 0);
    }
    let Some(tk) = clip.audio() else {
        return (0, 0);
    };
    let left = tk.src;
    let right = file_len
        .map(|n| n.saturating_sub(tk.src + frames))
        .unwrap_or(0);
    (
        if left >= MIN_FRAMES { left } else { 0 },
        if right >= MIN_FRAMES { right } else { 0 },
    )
}

/// The tooltip for a handle of `frames` at `rate`.
pub fn tip(frames: u64, rate: u32) -> String {
    let ms = frames as f64 * 1000.0 / rate.max(1) as f64;
    if ms >= 10_000.0 {
        format!("drag out: {:.1} s more", ms / 1000.0)
    } else {
        format!("drag out: {} ms more", ms.round() as u64)
    }
}

/// The notches in the clip body `r` (whole clip, `vx0..vx1` visible):
/// a small triangle pointing out of each edge with a handle.
pub fn draw(c: &mut Canvas, r: R, vx0: f32, vx1: f32, h: (u64, u64), ink: Rgb) {
    let (y1, s) = (r.bottom() - 2.0, 5.0);
    if h.0 > 0 && r.x >= vx0 - 0.5 && r.x + s <= vx1 {
        let x = r.x + 2.0;
        c.polygon(&[(x, y1), (x + s, y1), (x, y1 - s)], ink, 0.6);
    }
    if h.1 > 0 && r.right() <= vx1 + 0.5 && r.right() - s >= vx0 {
        let x = r.right() - 2.0;
        c.polygon(&[(x, y1), (x - s, y1), (x, y1 - s)], ink, 0.6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AudioTake;

    fn clip(src: u64, frames: u64) -> Clip {
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 1,
            start: 0.0,
            name: "a".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: vec![AudioTake {
                    file: "media/a.wav".into(),
                    src,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        }
    }

    #[test]
    fn handles_are_the_file_around_the_clip() {
        assert_eq!(of(&clip(48_000, 96_000), Some(200_000)), (48_000, 56_000));
        // Unknown length: only the left; tiny ones are no handle.
        assert_eq!(of(&clip(48_000, 96_000), None), (48_000, 0));
        assert_eq!(of(&clip(100, 96_000), Some(96_200)), (0, 0));
        let mut c = clip(48_000, 96_000);
        c.comp = vec![(0.0, 0)];
        assert_eq!(of(&c, Some(200_000)), (0, 0));
        assert_eq!(tip(4_800, 48_000), "drag out: 100 ms more");
        assert_eq!(tip(96_000 * 6, 48_000), "drag out: 12.0 s more");
    }
}
