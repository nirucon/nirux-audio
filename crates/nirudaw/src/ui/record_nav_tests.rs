//! 1.11.0 nav: Record's scroll bar for the tracks, the SONG row as the
//! navigator, smooth (touchpad) scrolling, the follow pause, and a long
//! session (about 75 minutes, 40 tracks, thousands of clips, no owner
//! audio) for the pictures and the frame times while scrolling
//! (`NIRUDAW_SHOTS=<dir>` for pictures, `NIRUDAW_NAV_BENCH=1` for the
//! times; without them those two do nothing).
use super::*;
use crate::ui::edit_tests::{demo, tmpdir, Fx};
use crate::ui::scrollbar::Hit;
use niruaudio::gui::canvas::Fonts;
use niruaudio::gui::theme::{builtin, Palette};
use std::time::Instant;

/// Minutes of the long session at 120 BPM.
const MINUTES: f64 = 75.0;
/// Tracks in the long session.
const TRACKS: usize = 40;

/// The demo grown into an album-sized session: 40 tracks (the demo's
/// drone, melody, beat and voice ten times each), a clip every 8 bars
/// (6 bars long, the voice's 9 seconds) from start to end, 75 minutes at
/// 120 BPM, parts every 16 bars. The audio is the demo's synthetic voice.
pub(super) fn long_session(dir: &std::path::Path) -> Fx {
    let mut fx = demo(dir);
    fx.p.time = Time::default();
    assert_eq!(fx.p.time.tempo[0].bpm, 120.0);
    let base: Vec<Track> = fx.p.tracks.iter().map(|t| (**t).clone()).collect();
    let end = MINUTES * 60.0 * 2.0; // beats at 120 BPM
    let mut id = 10_000u32;
    let mut tracks = Vec::new();
    for k in 0..TRACKS {
        let mut t = base[k % base.len()].clone();
        id += 1;
        t.id = id;
        t.name = format!("{} {}", t.name, k / base.len() + 1);
        let proto = (*t.clips[0]).clone();
        t.clips.clear();
        let mut b = (k % 4) as f64 * 8.0;
        while b + 24.0 <= end {
            id += 1;
            let mut c = proto.clone();
            c.id = id;
            c.start = b;
            t.clips.push(Arc::new(c));
            b += 32.0;
        }
        tracks.push(Arc::new(t));
    }
    fx.p.tracks = tracks;
    fx.p.parts.clear();
    let names = ["INTRO", "VERSE", "CHORUS", "BRIDGE"];
    let mut b = 0.0;
    let mut k = 0usize;
    while b < end {
        id += 1;
        fx.p.parts.push(Part {
            id,
            name: names[k % 4].into(),
            start: b,
            end: b + 64.0,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: (k % 8) as u8,
        });
        b += 64.0;
        k += 1;
    }
    fx.p.next_id = id + 1;
    fx.ui.view = ViewId::Record;
    fx.ui.edit_clip = None;
    fx.ui.follow = true;
    fx.tm = TempoMap::new(&fx.p.time, fx.p.sample_rate);
    fx.version += 1;
    fx
}

fn view() -> RecordView {
    RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())))
}

fn at(ev: MouseEv, x: f32, y: f32) -> Mouse {
    Mouse {
        ev,
        x,
        y,
        mods: Mods::default(),
    }
}

fn down(x: f32, y: f32) -> Mouse {
    at(
        MouseEv::Down {
            button: 1,
            double: false,
        },
        x,
        y,
    )
}

/// The laptop: the view under the top bar, over the status line.
const LAPTOP: R = R {
    x: 0.0,
    y: 41.0,
    w: 1366.0,
    h: 703.0,
};

fn draw(v: &mut RecordView, fx: &Fx, r: R) {
    let mut pm = tiny_skia::Pixmap::new((r.x + r.w) as u32, (r.y + r.h) as u32).expect("pm");
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    v.draw(&mut c, r, &fx.ctx());
}

fn opened(fx: &Fx) -> RecordView {
    let mut v = view();
    let mut out = Vec::new();
    v.mouse(&at(MouseEv::Move, 1.0, 1.0), LAPTOP, &fx.ctx(), &mut out);
    v
}

#[test]
fn the_tracks_scroll_bar_pages_and_drags() {
    let dir = tmpdir("nav-vbar");
    let fx = long_session(&dir);
    let mut v = opened(&fx);
    let ctx = fx.ctx();
    let g = v.geo(LAPTOP, &ctx);
    let b = v.vbar(&g);
    assert!(b.needed(), "40 tracks do not fit a laptop");
    assert!(b.at.w <= 8.0, "slim");
    // The trough below the thumb pages down.
    let mut out = Vec::new();
    assert!(v.mouse(
        &down(b.at.cx(), b.at.bottom() - 2.0),
        LAPTOP,
        &ctx,
        &mut out
    ));
    assert!(
        (v.scroll_y as f64 - b.page(1)).abs() < 0.01,
        "{}",
        v.scroll_y
    );
    v.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    // The thumb drags with the grab point under the mouse.
    let g = v.geo(LAPTOP, &ctx);
    let b = v.vbar(&g);
    let t = b.thumb();
    assert_eq!(b.hit(t.cx(), t.y + 3.0), Some(Hit::Thumb { grab: 3.0 }));
    v.mouse(&down(t.cx(), t.y + 3.0), LAPTOP, &ctx, &mut out);
    assert!(matches!(v.drag, Some(Drag::VBar { .. })));
    v.mouse(
        &at(MouseEv::Drag, t.cx(), t.y + 63.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    let want = b.drag_to(t.y + 63.0, 3.0) as f32;
    assert!((v.scroll_y - want).abs() < 0.01, "{} {want}", v.scroll_y);
    v.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    assert!(v.drag.is_none());
    // A few tracks fit: no bar.
    let mut small = demo(&dir);
    small.ui.view = ViewId::Record;
    let w = opened(&small);
    assert!(!w.vbar(&w.geo(LAPTOP, &small.ctx())).needed());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_song_row_moves_and_zooms_the_view() {
    let dir = tmpdir("nav-song");
    let fx = long_session(&dir);
    let mut v = opened(&fx);
    let ctx = fx.ctx();
    let mut out = Vec::new();
    let g = v.geo(LAPTOP, &ctx);
    let my = g.mini.cy();
    let len = v.song_len(&g, &ctx);
    let px = |x: f32| ((x / (g.mini.w - 4.0)) as f64) * len;
    // Show 64 bars from bar 200, then grab the window's middle.
    v.ppb = g.ruler.w / 256.0;
    v.scroll_x = 800.0;
    let (x0, x1) = v.mini_window(&g, len);
    let mid = (x0 + x1) * 0.5;
    v.mouse(&down(mid, my), LAPTOP, &ctx, &mut out);
    assert_eq!(v.scroll_x, 800.0, "a press on the window does not jump");
    v.mouse(&at(MouseEv::Drag, mid + 40.0, my), LAPTOP, &ctx, &mut out);
    assert!(
        (v.scroll_x - (800.0 + px(40.0))).abs() < 1e-3,
        "{}",
        v.scroll_x
    );
    v.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    // The right edge: the end moves, the start stays (zoom out).
    let (s0, p0) = (v.scroll_x, v.ppb);
    let (_, x1) = v.mini_window(&g, len);
    v.mouse(&down(x1 + 1.0, my), LAPTOP, &ctx, &mut out);
    v.mouse(&at(MouseEv::Drag, x1 + 61.0, my), LAPTOP, &ctx, &mut out);
    v.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    assert_eq!(v.scroll_x, s0);
    assert!(v.ppb < p0, "wider window, smaller zoom");
    // The left edge: the start moves, the end stays (zoom in).
    let end = v.scroll_x + (g.ruler.w / v.ppb) as f64;
    let (x0, _) = v.mini_window(&g, len);
    v.mouse(&down(x0 - 1.0, my), LAPTOP, &ctx, &mut out);
    v.mouse(&at(MouseEv::Drag, x0 + 30.0, my), LAPTOP, &ctx, &mut out);
    v.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    let end2 = v.scroll_x + (g.ruler.w / v.ppb) as f64;
    assert!((end - end2).abs() < 1e-2, "{end} {end2}");
    assert!(v.scroll_x > s0);
    // A click outside the window jumps there (the view centred on it).
    let far = g.mini.x + g.mini.w * 0.9;
    v.mouse(&down(far, my), LAPTOP, &ctx, &mut out);
    let span = (g.ruler.w / v.ppb) as f64;
    let centre = v.scroll_x + span * 0.5;
    let want = px(far - g.mini.x - 2.0);
    assert!((centre - want).abs() / want < 0.02, "{centre} {want}");
    v.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    // A double-click shows the whole song.
    v.mouse(
        &at(
            MouseEv::Down {
                button: 1,
                double: true,
            },
            mid,
            my,
        ),
        LAPTOP,
        &ctx,
        &mut out,
    );
    assert_eq!(v.scroll_x, 0.0);
    let shown = (g.ruler.w / v.ppb) as f64;
    assert!(shown >= MINUTES * 120.0, "{shown}");
    // The window's edges light under the mouse.
    let (x0, _) = v.mini_window(&g, v.song_len(&g, &ctx));
    v.mouse(&at(MouseEv::Move, x0 + 1.0, my), LAPTOP, &ctx, &mut out);
    assert_eq!(v.mini_hot, Some(stack::MiniMode::Start));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn smooth_scrolling_moves_by_fractions_and_steps_where_the_wheel_steps() {
    let dir = tmpdir("nav-smooth");
    let fx = long_session(&dir);
    let mut v = opened(&fx);
    let ctx = fx.ctx();
    let g = v.geo(LAPTOP, &ctx);
    let tl = g.tl();
    let mut out = Vec::new();
    let sm = |dx, dy, x, y| at(MouseEv::Smooth { dx, dy }, x, y);
    // A quarter click down: 10 px.
    assert!(v.mouse(&sm(0.0, -0.25, tl.cx(), tl.cy()), LAPTOP, &ctx, &mut out));
    assert!((v.scroll_y - 10.0).abs() < 1e-3, "{}", v.scroll_y);
    // Half a click right: 4 % of the view.
    let span = (g.ruler.w / v.ppb) as f64;
    let s0 = v.scroll_x;
    assert!(v.mouse(&sm(0.5, 0.0, tl.cx(), tl.cy()), LAPTOP, &ctx, &mut out));
    assert!((v.scroll_x - s0 - span * 0.04).abs() < 1e-6);
    // Ctrl: a smooth zoom at the mouse.
    let p0 = v.ppb;
    let mut z = sm(0.0, 0.5, tl.cx(), tl.cy());
    z.mods.ctrl = true;
    assert!(v.mouse(&z, LAPTOP, &ctx, &mut out));
    assert!((v.ppb / p0 - 1.25f32.powf(0.5)).abs() < 1e-4);
    // The tempo row steps the tempo by clicks: not taken here.
    assert!(!v.mouse(
        &sm(0.0, 0.3, g.tempo.cx(), g.tempo.cy()),
        LAPTOP,
        &ctx,
        &mut out
    ));
    // Alt (the time offset mark, fine steps): whole clicks.
    let mut a = sm(0.0, 0.3, tl.cx(), tl.cy());
    a.mods.alt = true;
    assert!(!v.mouse(&a, LAPTOP, &ctx, &mut out));
    // A middle-button drag pans the music with the mouse.
    let (sx, sy) = (v.scroll_x, v.scroll_y);
    v.mouse(
        &at(
            MouseEv::Down {
                button: 2,
                double: false,
            },
            tl.cx(),
            tl.cy(),
        ),
        LAPTOP,
        &ctx,
        &mut out,
    );
    v.mouse(
        &at(MouseEv::Drag, tl.cx() - 100.0, tl.cy() - 30.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    v.mouse(
        &at(MouseEv::Up { button: 2 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    assert!((v.scroll_x - sx - (100.0 / v.ppb) as f64).abs() < 1e-6);
    assert!((v.scroll_y - sy - 30.0).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scrolling_by_hand_pauses_following_until_play_starts_again() {
    let dir = tmpdir("nav-follow");
    let mut fx = long_session(&dir);
    let mut v = opened(&fx);
    fx.st.playing = true;
    fx.st.beat = 4.0;
    draw(&mut v, &fx, LAPTOP);
    let g = v.geo(LAPTOP, &fx.ctx());
    let tl = g.tl();
    // A swipe to the right while playing: following pauses (said once).
    let mut out = Vec::new();
    let sw = at(MouseEv::Smooth { dx: 30.0, dy: 0.0 }, tl.cx(), tl.cy());
    v.mouse(&sw, LAPTOP, &fx.ctx(), &mut out);
    assert!(v.follow_paused.get());
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.contains("Following paused"))));
    let mut again = Vec::new();
    v.mouse(&sw, LAPTOP, &fx.ctx(), &mut again);
    assert!(!again.iter().any(|a| matches!(a, Action::Say(_))));
    // The playhead out of sight does not pull the view back.
    let kept = v.scroll_x;
    fx.st.beat = 8.0;
    draw(&mut v, &fx, LAPTOP);
    assert_eq!(v.scroll_x, kept);
    // Stop and play again: following is back and the view pages.
    fx.st.playing = false;
    draw(&mut v, &fx, LAPTOP);
    fx.st.playing = true;
    draw(&mut v, &fx, LAPTOP);
    assert!(!v.follow_paused.get());
    assert!(v.scroll_x <= 8.0, "{}", v.scroll_x);
    // The follow key brings it back too (while paused only).
    v.mouse(&sw, LAPTOP, &fx.ctx(), &mut out);
    assert!(v.follow_paused.get());
    let mut k = KeyEvent::text("F");
    k.ctrl = true;
    k.shift = true;
    let mut out = Vec::new();
    assert!(v.key(&k, &fx.ctx(), &mut out));
    assert!(!v.follow_paused.get());
    draw(&mut v, &fx, LAPTOP);
    assert!(v.scroll_x <= 8.0, "{}", v.scroll_x);
    // Not paused: the key goes on to the frame (following on or off).
    let mut out = Vec::new();
    assert!(!v.key(&k, &fx.ctx(), &mut out));
    // Scrolling while stopped pauses nothing.
    fx.st.playing = false;
    draw(&mut v, &fx, LAPTOP);
    v.mouse(&sw, LAPTOP, &fx.ctx(), &mut out);
    assert!(!v.follow_paused.get());
    let _ = std::fs::remove_dir_all(&dir);
}

fn pal(name: &str) -> Palette {
    Palette::from_theme(&builtin(name).expect("theme").theme())
}

/// Pictures of the long session (`NIRUDAW_SHOTS=<dir>`): Record with
/// the tracks' bar and the SONG row's window (its right edge lit), at
/// 1366x768 and 1920x1080, in NIRU NOIR and NIRU SATIE.
#[test]
fn nav_record_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("shots dir");
    let dir = tmpdir("nav-shots");
    let mut fx = long_session(&dir);
    for theme in ["niru-noir", "niru-satie"] {
        fx.pal = pal(theme);
        for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
            let r = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
            let mut v = view();
            let mut o = Vec::new();
            v.mouse(&at(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
            let g = v.geo(r, &fx.ctx());
            v.ppb = g.ruler.w / 192.0;
            v.scroll_x = 1600.0;
            v.scroll_y = 300.0;
            // Wait for the waveforms, as an open project has them.
            let t0 = Instant::now();
            while t0.elapsed().as_secs() < 10 {
                draw(&mut v, &fx, r);
                let mut pk = v.peaks.borrow_mut();
                pk.collect();
                if pk.get(&dir, "media/voice-001.wav").is_some() {
                    break;
                }
                drop(pk);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let len = v.song_len(&g, &fx.ctx());
            let (_, x1) = v.mini_window(&g, len);
            v.mouse(&at(MouseEv::Move, x1, g.mini.cy()), r, &fx.ctx(), &mut o);
            let b = v.vbar(&g);
            let mut pm = tiny_skia::Pixmap::new(w, h).expect("pm");
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, w as f32, h as f32), fx.pal.chassis, 1.0);
            v.draw(&mut c, r, &fx.ctx());
            assert!(b.needed());
            pm.save_png(out.join(format!("nav-record-{theme}-{w}x{h}.png")))
                .expect("png");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Percentiles of frame times (ms).
fn pct(mut v: Vec<f64>) -> (f64, f64, f64) {
    v.sort_by(|a, b| a.total_cmp(b));
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (p(0.5), p(0.95), *v.last().unwrap_or(&0.0))
}

/// The frame time while scrolling the long session
/// (`NIRUDAW_NAV_BENCH=1 cargo test --release nav_bench -- --nocapture`):
/// Record scrolled sideways (16 bars shown, and the whole song), up and
/// down, and the SONG window dragged; each step one full frame and the
/// playing overlay, as the app draws.
#[test]
fn nav_bench() {
    if std::env::var_os("NIRUDAW_NAV_BENCH").is_none() {
        return;
    }
    let dir = tmpdir("nav-bench");
    let mut fx = long_session(&dir);
    let clips: usize = fx.p.tracks.iter().map(|t| t.clips.len()).sum();
    println!(
        "long session: {} tracks, {} clips, {:.0} min",
        fx.p.tracks.len(),
        clips,
        fx.p.end_beat(&fx.tm) / 120.0
    );
    fx.st.playing = true;
    fx.st.beat = 4.0;
    fx.ui.follow = true;
    // 1.11.0 merge: every clip whole (as before the blocks far out), then
    // with the blocks (record_lod.rs).
    for (lod_on, (w, h)) in [
        (false, (1366u32, 768u32)),
        (false, (1920, 1080)),
        (true, (1366, 768)),
        (true, (1920, 1080)),
    ] {
        super::lod::OFF.with(|o| o.set(!lod_on));
        println!(
            "{}:",
            if lod_on {
                "blocks far out"
            } else {
                "every clip whole"
            }
        );
        let r = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
        let mut pm = tiny_skia::Pixmap::new(w, h).expect("pm");
        let mut fonts = Fonts::new();
        let mut v = view();
        let mut o = Vec::new();
        v.mouse(&at(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
        let g = v.geo(r, &fx.ctx());
        let tl = g.tl();
        // The whole song twice: the first time the waveforms' cache fills
        // at that zoom, the second shows the frames after.
        for (name, ppb, ev) in [
            (
                "sideways, 16 bars shown",
                g.ruler.w / 64.0,
                MouseEv::Smooth { dx: 0.6, dy: 0.0 },
            ),
            (
                "sideways, whole song shown",
                0.0,
                MouseEv::Smooth { dx: 0.6, dy: 0.0 },
            ),
            (
                "sideways, whole song shown again",
                0.0,
                MouseEv::Smooth { dx: 0.6, dy: 0.0 },
            ),
            (
                "up and down",
                g.ruler.w / 64.0,
                MouseEv::Smooth { dx: 0.0, dy: -0.4 },
            ),
        ] {
            if ppb > 0.0 {
                v.ppb = ppb;
            } else {
                v.zoom_fit(&g, &fx.ctx());
            }
            v.scroll_x = 0.0;
            v.scroll_y = 0.0;
            let mut times = Vec::new();
            for k in 0..120 {
                let mut o = Vec::new();
                v.mouse(&at(ev, tl.cx(), tl.cy()), r, &fx.ctx(), &mut o);
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                let t0 = Instant::now();
                v.draw(&mut c, r, &fx.ctx());
                v.overlay(&mut c, r, &fx.ctx());
                if k > 2 {
                    times.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
            let (p50, p95, max) = pct(times);
            println!("record {w}x{h} {name}: p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms");
        }
        // The SONG window dragged across the song.
        v.ppb = g.ruler.w / 64.0;
        v.scroll_x = 0.0;
        let (x0, x1) = v.mini_window(&g, v.song_len(&g, &fx.ctx()));
        let my = g.mini.cy();
        let mut o = Vec::new();
        v.mouse(&down((x0 + x1) * 0.5, my), r, &fx.ctx(), &mut o);
        let mut times = Vec::new();
        for k in 0..120 {
            let x = (x0 + x1) * 0.5 + k as f32 * (g.mini.w * 0.8 / 120.0);
            v.mouse(&at(MouseEv::Drag, x, my), r, &fx.ctx(), &mut o);
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let t0 = Instant::now();
            v.draw(&mut c, r, &fx.ctx());
            v.overlay(&mut c, r, &fx.ctx());
            if k > 2 {
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        v.mouse(
            &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
            r,
            &fx.ctx(),
            &mut o,
        );
        let (p50, p95, max) = pct(times);
        println!(
            "record {w}x{h} SONG window dragged: p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms"
        );
        // The playing overlay alone (the frame between full draws).
        let mut times = Vec::new();
        for k in 0..120 {
            fx.st.beat = 4.0 + k as f64 * 0.05;
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let t0 = Instant::now();
            v.overlay(&mut c, r, &fx.ctx());
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let (p50, p95, max) = pct(times);
        println!(
            "record {w}x{h} playing overlay: p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms"
        );
    }
    super::lod::OFF.with(|o| o.set(false));
    // Mix in every look, scrolled across the 40 channels.
    for mode in crate::ui::mix::MixMode::ALL {
        for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
            let r = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
            let mut pm = tiny_skia::Pixmap::new(w, h).expect("pm");
            let mut fonts = Fonts::new();
            let mut mv = crate::ui::mix::MixView::new(Default::default());
            mv.mode = mode;
            let mut times = Vec::new();
            for k in 0..80 {
                let mut o = Vec::new();
                mv.mouse(
                    &at(
                        MouseEv::Smooth { dx: 0.7, dy: 0.0 },
                        r.x + 300.0,
                        r.bottom() - 6.0,
                    ),
                    r,
                    &fx.ctx(),
                    &mut o,
                );
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                let t0 = Instant::now();
                mv.draw(&mut c, r, &fx.ctx());
                mv.overlay(&mut c, r, &fx.ctx());
                if k > 2 {
                    times.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
            let (p50, p95, max) = pct(times);
            println!(
                "mix {} {w}x{h} scrolled: p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms",
                mode.name()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 1.11.0 merge: far out the narrow clips draw as blocks (cheap), and
/// where the clips are wide enough to see the picture is the same as
/// drawing every clip whole.
#[test]
fn far_out_clips_are_blocks_and_near_clips_draw_as_before() {
    let dir = tmpdir("nav-lod");
    let fx = long_session(&dir);
    let mut empty = long_session(&dir);
    for t in empty.p.tracks.iter_mut() {
        Arc::make_mut(t).clips.clear();
    }
    let r = R::new(0.0, 41.0, 1366.0, 703.0);
    // The view zoomed as `ppb` says (None: the whole song) and drawn.
    let shot = |fx: &Fx, ppb: Option<f32>, off: bool| {
        super::lod::OFF.with(|o| o.set(off));
        let mut v = opened(fx);
        let g = v.geo(r, &fx.ctx());
        match ppb {
            Some(p) => v.ppb = p,
            None => v.zoom_fit(&g, &fx.ctx()),
        }
        v.scroll_x = 0.0;
        let mut pm = tiny_skia::Pixmap::new(1366, 768).expect("pm");
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, r, &fx.ctx());
        super::lod::OFF.with(|o| o.set(false));
        (pm, g, v.ppb)
    };
    // 16 bars shown: every clip is wide, the pictures are the same.
    let near = |off| shot(&fx, Some((1366.0 - 260.0) / 64.0), off).0;
    assert!(
        near(true).data() == near(false).data(),
        "the same picture where clips are wide"
    );
    // The whole song: the clips are a few pixels wide and draw as blocks
    // in their colours, in their places: the lanes differ from every clip
    // drawn whole far less than from lanes without clips.
    let (whole, g, ppb) = shot(&fx, None, true);
    let (blocks, _, _) = shot(&fx, None, false);
    let (none, _, _) = shot(&empty, Some(ppb), false);
    assert!(24.0 * ppb < super::lod::LOD_PX, "far out: {ppb} px a beat");
    let tl = g.tl();
    let mean = |a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap| {
        let (mut d, mut n) = (0u64, 0u64);
        let w = 1366usize;
        for y in tl.y as usize..(tl.bottom() as usize).min(768) {
            for x in tl.x as usize..(tl.right() as usize).min(w) {
                let i = (y * w + x) * 4;
                for k in 0..3 {
                    d += a.data()[i + k].abs_diff(b.data()[i + k]) as u64;
                    n += 1;
                }
            }
        }
        d as f64 / n as f64
    };
    if let Some(out) = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from) {
        let _ = std::fs::create_dir_all(&out);
        let _ = whole.save_png(out.join("lod-whole-1366x768.png"));
        let _ = blocks.save_png(out.join("lod-blocks-1366x768.png"));
    }
    let (m, m0) = (mean(&whole, &blocks), mean(&whole, &none));
    println!("far out: mean difference {m:.2} (without clips {m0:.2})");
    assert!(
        m < m0 * 0.5,
        "blocks look like the clips: {m:.1} against {m0:.1}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
