//! 1.17 load: the LOADING card in the middle of the window while a
//! project opens, until it can really play (`crate::loading`). Quiet and
//! in the theme: the project's name, one line with what loads now, and a
//! thin bar (filled where the total is known, a slow light gliding along
//! it where it is not). READY fades it out; what failed stays listed a
//! few seconds. A load that is over in a quarter second never shows.
use super::widgets as w;
use crate::loading::Progress;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use std::time::{Duration, Instant};

/// A load shorter than this never shows (no flash on a small project).
pub const SHOW_AFTER: Duration = Duration::from_millis(250);
/// The fade after READY.
pub const FADE: Duration = Duration::from_millis(450);
/// How long what failed stays listed before the fade.
pub const FAILED_FOR: Duration = Duration::from_secs(6);
/// Frames while it shows (the bar glides, the card fades).
pub const FRAME_MS: i64 = 40;

/// The load as the window knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    pub p: Progress,
    pub started: Instant,
    pub ready_at: Option<Instant>,
}

/// A progress message from the engine (a new load when the last was
/// ready or there was none).
pub fn take(cur: &mut Option<Load>, p: Progress) {
    let now = Instant::now();
    let started = match cur {
        Some(l) if l.ready_at.is_none() => l.started,
        _ => now,
    };
    let ready_at = p.ready.then_some(now);
    *cur = Some(Load {
        p,
        started,
        ready_at,
    });
}

/// How visible the card is now (0: not drawn).
pub fn alpha(l: &Load, now: Instant) -> f32 {
    let Some(r) = l.ready_at else {
        return if now.duration_since(l.started) >= SHOW_AFTER {
            1.0
        } else {
            0.0
        };
    };
    // Over before it would have shown: never drawn.
    if r.duration_since(l.started) < SHOW_AFTER && l.p.failed.is_empty() {
        return 0.0;
    }
    let hold = if l.p.failed.is_empty() {
        Duration::ZERO
    } else {
        FAILED_FOR
    };
    let t = now.duration_since(r);
    if t <= hold {
        1.0
    } else {
        (1.0 - (t - hold).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0)
    }
}

/// Whether frames are needed (it shows, or may show soon).
pub fn active(l: &Option<Load>, now: Instant) -> bool {
    l.as_ref().is_some_and(|l| match l.ready_at {
        None => true,
        Some(_) => alpha(l, now) > 0.0,
    })
}

/// The card's place in `area`.
pub fn rect(area: R, failed: usize) -> R {
    let w = (area.w * 0.42).clamp(340.0, 560.0);
    let h = 96.0 + failed.min(4) as f32 * 15.0;
    R::new(
        (area.cx() - w * 0.5).round(),
        (area.cy() - h * 0.5).round(),
        w,
        h,
    )
}

/// Draw the card over `area` (the views).
pub fn draw(c: &mut Canvas, area: R, pal: &Palette, l: &Load, now: Instant) {
    let a = alpha(l, now);
    if a <= 0.0 {
        return;
    }
    let p = &l.p;
    // A soft shade over the views, then the card.
    c.rect(area, Rgb::BLACK, 0.28 * a);
    let r = rect(area, p.failed.len());
    w::on_top(r.grow(12.0));
    c.rrect(r.grow(6.0), 10.0, Rgb::BLACK, 0.22 * a);
    c.rrect(r, 7.0, pal.chassis_hi.mix(pal.chassis, 0.5), 0.97 * a);
    c.rrect_stroke(r, 7.0, pal.edge, 0.9 * a, 1.0);
    let x = r.x + 22.0;
    let iw = r.w - 44.0;
    // LOADING and the project.
    let head = if p.ready {
        if p.failed.is_empty() {
            "READY"
        } else {
            "READY, WITH PROBLEMS"
        }
    } else {
        "LOADING"
    };
    c.text_spaced(
        Face::Sans,
        8.0,
        x,
        r.y + 16.0,
        Align::Left,
        if p.ready { pal.accent } else { pal.label },
        a,
        head,
        1.6,
    );
    let name = if p.project.trim().is_empty() {
        "Project".to_string()
    } else {
        p.project.trim().to_string()
    };
    w::text_in(
        c,
        R::new(x, r.y + 28.0, iw, 20.0),
        Face::Sans,
        14.0,
        Align::Left,
        pal.text,
        a,
        &name,
    );
    // The bar: thin, the accent on a dark slot.
    let bar = R::new(x, r.y + 58.0, iw, 3.0);
    c.rrect(bar, 1.5, Rgb::BLACK, 0.45 * a);
    if p.ready || p.frac >= 0.0 {
        let f = if p.ready { 1.0 } else { p.frac.clamp(0.0, 1.0) };
        if f > 0.0 {
            c.rrect(
                R::new(bar.x, bar.y, (bar.w * f).max(3.0), bar.h),
                1.5,
                pal.accent,
                a,
            );
        }
    } else {
        // Not known: a calm light gliding along the slot.
        let t = now.duration_since(l.started).as_secs_f32();
        let seg = bar.w * 0.22;
        let ph = (t * 0.55).fract();
        let sx = bar.x - seg + (bar.w + seg) * ph;
        let x0 = sx.max(bar.x);
        let x1 = (sx + seg).min(bar.right());
        if x1 > x0 {
            c.rrect(R::new(x0, bar.y, x1 - x0, bar.h), 1.5, pal.accent, 0.85 * a);
        }
    }
    // What loads now, and the count on the right.
    let count = if p.total > 0 && !p.ready {
        format!("{}/{}", p.done.min(p.total), p.total)
    } else {
        String::new()
    };
    let cw = if count.is_empty() {
        0.0
    } else {
        c.text_width(Face::Mono, 8.5, &count, 0.0) + 10.0
    };
    let what = if p.ready {
        if p.failed.is_empty() {
            "Everything loaded".to_string()
        } else {
            format!(
                "{} item{} did not load; the rest plays",
                p.failed.len(),
                if p.failed.len() == 1 { "" } else { "s" }
            )
        }
    } else if p.what.is_empty() {
        phase_word(&p.phase).to_string()
    } else {
        p.what.clone()
    };
    w::text_in(
        c,
        R::new(x, r.y + 66.0, iw - cw, 16.0),
        Face::Sans,
        9.5,
        Align::Left,
        pal.label,
        a,
        &what,
    );
    if !count.is_empty() {
        c.text(
            Face::Mono,
            8.5,
            r.x + r.w - 22.0,
            r.y + 69.0,
            Align::Right,
            pal.label,
            0.9 * a,
            &count,
        );
    }
    // What failed, a short list.
    for (k, f) in p.failed.iter().take(4).enumerate() {
        let more = k == 3 && p.failed.len() > 4;
        let line = if more {
            format!("and {} more", p.failed.len() - 3)
        } else {
            f.clone()
        };
        w::text_in(
            c,
            R::new(x, r.y + 86.0 + k as f32 * 15.0, iw, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.warn,
            a,
            &line,
        );
    }
}

fn phase_word(phase: &str) -> &'static str {
    match phase {
        "PLUGINS" => "Plugins",
        "AUDIO FILES" => "Audio files",
        "SAMPLES" => "Samples and models",
        "READY" => "Ready",
        _ => "Loading",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prog(ready: bool, failed: Vec<String>) -> Progress {
        Progress {
            project: "SONG".into(),
            phase: if ready { "READY" } else { "SAMPLES" }.into(),
            what: "NIRUDRUMS (DRUMS): MORBID: Loading 812/5913 samples".into(),
            done: 1,
            total: 3,
            frac: 0.4,
            ready,
            failed,
        }
    }

    #[test]
    fn a_short_load_never_shows_and_a_long_one_fades_after_ready() {
        let t0 = Instant::now();
        let mut l = None;
        take(&mut l, prog(false, vec![]));
        let started = l.as_ref().unwrap().started;
        assert_eq!(alpha(l.as_ref().unwrap(), started), 0.0, "not at once");
        assert_eq!(alpha(l.as_ref().unwrap(), started + SHOW_AFTER), 1.0);
        // READY within the quarter second: never drawn.
        take(&mut l, prog(true, vec![]));
        let r = l.as_ref().unwrap().ready_at.unwrap();
        assert_eq!(alpha(l.as_ref().unwrap(), r), 0.0);
        // A long load: shown, then fading out after READY.
        let mut l = Some(Load {
            p: prog(false, vec![]),
            started: t0,
            ready_at: None,
        });
        let now = t0 + Duration::from_secs(3);
        assert!(active(&l, now));
        l.as_mut().unwrap().p.ready = true;
        l.as_mut().unwrap().ready_at = Some(now);
        assert_eq!(alpha(l.as_ref().unwrap(), now), 1.0);
        let mid = alpha(l.as_ref().unwrap(), now + FADE / 2);
        assert!(mid > 0.3 && mid < 0.7, "{mid}");
        assert!(!active(&l, now + FADE + Duration::from_millis(10)));
        // What failed stays a while.
        l.as_mut().unwrap().p.failed = vec!["NIRUSAMPLE (KICK): kick.wav: not found".into()];
        assert_eq!(
            alpha(l.as_ref().unwrap(), now + Duration::from_secs(3)),
            1.0
        );
    }
}
