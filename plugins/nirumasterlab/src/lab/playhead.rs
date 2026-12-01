//! A playhead that glides. The audio thread moves the play position once
//! per block (5 to 20 ms, more with a large JACK buffer), and the window
//! sees it whenever it draws, so drawing the raw position makes the line
//! step. `Interp` estimates the position from the last one seen and the
//! time since, and moves the drawn line forward by exactly the frame
//! time plus a small correction toward that estimate (15 % a frame):
//! it never steps back while playing, follows the audio clock within a
//! few milliseconds and snaps on a seek or a stop.
//!
//! The following view (`Follow`) keeps the playhead in sight: when it
//! passes 85 % of the width the view glides (an ease over 0.35 s) so the
//! playhead sits at a third of the width. Continuous scrolling was
//! considered: it would redraw and upload the whole lane area every
//! frame (about 60 % of the window, 60 times a second), against the
//! upload budget's purpose; a glide costs those frames only for a third
//! of a second per page and reads as one calm movement.
use std::time::Instant;

/// How far ahead of the last position seen the estimate may run (s): a
/// stalled audio thread never lets the line run away.
pub const MAX_AHEAD: f64 = 0.20;
/// A difference this large is a seek, not drift (s).
pub const SNAP: f64 = 0.30;
/// The share of the error corrected each frame.
pub const PULL: f64 = 0.15;
/// The most the line may lead the estimate (s).
pub const LEAD: f64 = 0.03;

#[derive(Clone, Copy, Debug)]
pub struct Interp {
    raw: Option<u64>,
    seen: Option<Instant>,
    last: Option<Instant>,
    out: f64,
}

impl Default for Interp {
    fn default() -> Self {
        Interp::new()
    }
}

impl Interp {
    pub const fn new() -> Self {
        Interp {
            raw: None,
            seen: None,
            last: None,
            out: 0.0,
        }
    }

    /// The position to draw (seconds) at `now`, from the play position
    /// `raw` (frames at `rate`) and whether it plays.
    pub fn update(&mut self, raw: u64, rate: f64, playing: bool, now: Instant) -> f64 {
        let rate = rate.max(1.0);
        if self.raw != Some(raw) {
            self.raw = Some(raw);
            self.seen = Some(now);
        }
        let raw_s = raw as f64 / rate;
        let since = self
            .seen
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .unwrap_or(0.0);
        let est = raw_s + since.min(MAX_AHEAD);
        let dt = self
            .last
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .unwrap_or(0.0)
            .min(0.1);
        self.last = Some(now);
        if !playing || (est - self.out).abs() > SNAP {
            self.out = if playing { est } else { raw_s };
            return self.out;
        }
        let next = self.out + dt;
        self.out = (next + PULL * (est - next)).min(est + LEAD).max(self.out);
        self.out
    }
}

/// The view's scroll while following: a glide toward a new left edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Follow {
    from: f64,
    to: f64,
    start: Option<Instant>,
}

/// The glide's length (s).
pub const GLIDE: f64 = 0.35;

fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Follow {
    pub const NEW: Follow = Follow {
        from: 0.0,
        to: 0.0,
        start: None,
    };

    pub fn moving(&self) -> bool {
        self.start.is_some()
    }

    /// The scroll (left edge, s) for a playhead at `pos` in a view
    /// `width` seconds wide that starts at `scroll`; starts a glide when
    /// the playhead passes 85 % of the width (or is out of sight).
    pub fn scroll(&mut self, scroll: f64, pos: f64, width: f64, now: Instant) -> f64 {
        if let Some(t0) = self.start {
            let t = now.saturating_duration_since(t0).as_secs_f64() / GLIDE;
            if t >= 1.0 {
                self.start = None;
                return self.to;
            }
            return self.from + (self.to - self.from) * ease(t);
        }
        let rel = (pos - scroll) / width.max(1e-6);
        if !(-0.02..=0.85).contains(&rel) {
            let to = (pos - width / 3.0).max(0.0);
            if rel < 0.0 || rel > 1.2 {
                // Far away (a seek): jump.
                return to;
            }
            self.from = scroll;
            self.to = to;
            self.start = Some(now);
        }
        scroll
    }

    pub fn stop(&mut self) {
        self.start = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_line_glides_between_audio_blocks() {
        let t0 = Instant::now();
        let rate = 48000.0;
        let mut ip = Interp::new();
        // Blocks of 1024 frames (21.3 ms), frames every 1/60 s.
        let block = 1024u64;
        let mut outs = Vec::new();
        for f in 0..240 {
            let t = f as f64 / 60.0;
            let now = t0 + Duration::from_secs_f64(t);
            let raw = ((t * rate) as u64 / block) * block;
            outs.push(ip.update(raw, rate, true, now));
        }
        // Never backward; steps near the frame time (16.7 ms), not 0 then
        // 21 ms as the raw position does.
        let steps: Vec<f64> = outs.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps.iter().all(|s| *s >= 0.0));
        let late = &steps[60..];
        let max = late.iter().cloned().fold(0.0, f64::max);
        let min = late.iter().cloned().fold(1.0, f64::min);
        assert!(min > 0.010 && max < 0.024, "{min} {max}");
        // Within a block of the audio clock.
        let t = 239.0 / 60.0;
        assert!((outs[239] - t).abs() < 0.03, "{}", outs[239]);
        // A seek snaps; a stop shows the raw position.
        let now = t0 + Duration::from_secs_f64(4.1);
        assert_eq!(ip.update(480_000, rate, true, now), 10.0);
        assert_eq!(ip.update(96_000, rate, false, now), 2.0);
    }

    #[test]
    fn a_stalled_clock_does_not_run_away() {
        let t0 = Instant::now();
        let mut ip = Interp::new();
        let mut last = 0.0;
        for f in 0..120 {
            let now = t0 + Duration::from_millis(f * 16);
            last = ip.update(48_000, 48000.0, true, now);
        }
        assert!(last <= 1.0 + MAX_AHEAD + LEAD + 1e-9, "{last}");
    }

    #[test]
    fn following_glides_a_page_and_jumps_on_a_seek() {
        let t0 = Instant::now();
        let mut f = Follow::default();
        // In sight: nothing moves.
        assert_eq!(f.scroll(0.0, 50.0, 100.0, t0), 0.0);
        // Past 85 %: a glide to put the playhead at a third.
        assert_eq!(f.scroll(0.0, 86.0, 100.0, t0), 0.0);
        assert!(f.moving());
        let mid = f.scroll(0.0, 86.0, 100.0, t0 + Duration::from_secs_f64(GLIDE / 2.0));
        assert!(mid > 10.0 && mid < 45.0, "{mid}");
        let end = f.scroll(mid, 86.0, 100.0, t0 + Duration::from_secs_f64(GLIDE));
        assert!((end - (86.0 - 100.0 / 3.0)).abs() < 1e-9);
        assert!(!f.moving());
        // A seek far away jumps.
        assert_eq!(f.scroll(end, 400.0, 100.0, t0), 400.0 - 100.0 / 3.0);
    }
}
