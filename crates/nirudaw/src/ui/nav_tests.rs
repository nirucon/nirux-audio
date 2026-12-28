//! 1.11.0 nav: the scroll bars of Mix (every look) and Edit (MIDI and
//! audio), smooth (touchpad) scrolling there, Edit's follow pause and the
//! wheel's sideways direction, and pictures (`NIRUDAW_SHOTS=<dir>`).
use super::edit::EditView;
use super::edit_tests::{demo, tmpdir, Fx, AUDIO, MELODY};
use super::mix::{MixMode, MixView};
use super::view::{Action, Mods, Mouse, MouseEv, View, ViewId};
use crate::model::*;
use niruaudio::gui::canvas::{Canvas, Fonts, R};
use niruaudio::gui::theme::{builtin, Palette};
use std::sync::Arc;

const LAPTOP: R = R {
    x: 0.0,
    y: 41.0,
    w: 1366.0,
    h: 703.0,
};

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

/// The demo with 40 channels (its four tracks ten times).
fn many(dir: &std::path::Path) -> Fx {
    let mut fx = demo(dir);
    let base: Vec<Track> = fx.p.tracks.iter().map(|t| (**t).clone()).collect();
    let mut id = 5000;
    fx.p.tracks = (0..40)
        .map(|k| {
            let mut t = base[k % base.len()].clone();
            id += 100;
            t.id = id;
            t.name = format!("{} {}", t.name, k + 1);
            for (j, c) in t.clips.iter_mut().enumerate() {
                let mut cc = (**c).clone();
                cc.id = id + 1 + j as u32;
                *c = Arc::new(cc);
            }
            Arc::new(t)
        })
        .collect();
    fx.p.next_id = id + 100;
    fx.ui.view = ViewId::Mix;
    fx.version += 1;
    fx
}

fn draw_view(v: &mut dyn View, fx: &Fx, r: R, pal: Option<&Palette>) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new((r.x + r.w) as u32, (r.y + r.h + 24.0) as u32).expect("pm");
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let p = pal.unwrap_or(&fx.pal);
    c.rect(
        R::new(0.0, 0.0, r.x + r.w, r.y + r.h + 24.0),
        p.chassis,
        1.0,
    );
    v.draw(&mut c, r, &fx.ctx());
    pm
}

#[test]
fn every_mix_look_has_a_bar_that_pages_and_drags() {
    let dir = tmpdir("nav-mix");
    let fx = many(&dir);
    for mode in MixMode::ALL {
        let mut mv = MixView::new(Default::default());
        mv.mode = mode;
        draw_view(&mut mv, &fx, LAPTOP, None);
        let ctx = fx.ctx();
        let b = mv.nav_bar(LAPTOP, &ctx);
        assert!(b.needed(), "{}: 40 channels do not fit", mode.name());
        assert!(b.at.h <= 8.0);
        // The trough after the thumb pages on.
        let mut out = Vec::new();
        assert!(mv.mouse(&down(b.at.right() - 3.0, b.at.cy()), LAPTOP, &ctx, &mut out));
        mv.mouse(
            &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
            LAPTOP,
            &ctx,
            &mut out,
        );
        let b2 = mv.nav_bar(LAPTOP, &ctx);
        assert!(
            (b2.pos - b.page(1)).abs() < 0.5,
            "{} {} {}",
            mode.name(),
            b2.pos,
            b.page(1)
        );
        // The thumb drags, the grab point stays under the mouse.
        let t = b2.thumb();
        mv.mouse(&down(t.x + 4.0, t.cy()), LAPTOP, &ctx, &mut out);
        mv.mouse(
            &at(MouseEv::Drag, t.x + 104.0, t.cy()),
            LAPTOP,
            &ctx,
            &mut out,
        );
        mv.mouse(
            &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
            LAPTOP,
            &ctx,
            &mut out,
        );
        let b3 = mv.nav_bar(LAPTOP, &ctx);
        let want = b2.drag_to(t.x + 104.0, 4.0);
        assert!(
            (b3.pos - want).abs() < 0.5,
            "{} {} {want}",
            mode.name(),
            b3.pos
        );
        // A swipe (smooth) away from the controls scrolls by its fraction.
        let p0 = b3.pos;
        let sm = at(
            MouseEv::Smooth { dx: -0.5, dy: 0.0 },
            b.at.cx(),
            b.at.y - 1.0,
        );
        assert!(mv.mouse(&sm, LAPTOP, &ctx, &mut out), "{}", mode.name());
        let p1 = mv.nav_bar(LAPTOP, &ctx).pos;
        assert!((p0 - p1 - 30.0).abs() < 0.5, "{} {p0} {p1}", mode.name());
    }
    // Four channels fit: no bar.
    let small = demo(&dir);
    let mut mv = MixView::new(Default::default());
    draw_view(&mut mv, &small, LAPTOP, None);
    assert!(!mv.nav_bar(LAPTOP, &small.ctx()).needed());
    let _ = std::fs::remove_dir_all(&dir);
}

fn edit_view(fx: &Fx) -> EditView {
    let mut e = EditView::new();
    let mut out = Vec::new();
    e.mouse(&at(MouseEv::Move, 1.0, 1.0), LAPTOP, &fx.ctx(), &mut out);
    e
}

#[test]
fn the_piano_roll_has_both_bars_and_they_work() {
    let dir = tmpdir("nav-edit");
    let fx = demo(&dir);
    let ctx = fx.ctx();
    let mut e = edit_view(&fx);
    // Fitted: the clip is all in view, no sideways bar; 128 keys are more
    // than the roll shows: the keys' bar.
    assert!(e.hbar(&ctx).is_none());
    let vb = e.vbar().expect("keys bar");
    // Zoomed in: the sideways bar.
    e.zoom_x(4.0, e.geo.roll.x);
    let (hb, lo) = e.hbar(&ctx).expect("time bar");
    assert!(!hb.at.intersects(&vb.at), "the bars do not cross");
    let mut out = Vec::new();
    assert!(e.mouse(
        &down(hb.at.right() - 2.0, hb.at.cy()),
        LAPTOP,
        &ctx,
        &mut out
    ));
    e.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    assert!(
        (e.scroll_b - (lo + hb.page(1))).abs() < 1e-6,
        "{}",
        e.scroll_b
    );
    // The keys' thumb drags.
    let vb = e.vbar().expect("keys bar");
    let t = vb.thumb();
    e.mouse(&down(t.cx(), t.y + 2.0), LAPTOP, &ctx, &mut out);
    e.mouse(
        &at(MouseEv::Drag, t.cx(), t.y + 42.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    e.mouse(
        &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
        LAPTOP,
        &ctx,
        &mut out,
    );
    let want = vb.drag_to(t.y + 42.0, 2.0) as f32;
    assert!(
        (e.scroll_rows - want).abs() < 1e-3,
        "{} {want}",
        e.scroll_rows
    );
    // No note was made or moved by any of it.
    assert!(!out.iter().any(|a| matches!(a, Action::Op(_))), "{out:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edit_scrolls_smoothly_and_sideways_the_same_way_as_record() {
    let dir = tmpdir("nav-edit-smooth");
    let fx = demo(&dir);
    let ctx = fx.ctx();
    let mut e = edit_view(&fx);
    e.zoom_x(4.0, e.geo.roll.x);
    let roll = e.geo.roll;
    let mut out = Vec::new();
    // Right (a touchpad swipe, buttons 6 and 7, Shift+wheel down) is
    // later in time, as in Record.
    let b0 = e.scroll_b;
    e.mouse(
        &at(MouseEv::Wheel { dx: 1.0, dy: 0.0 }, roll.cx(), roll.cy()),
        LAPTOP,
        &ctx,
        &mut out,
    );
    assert!(e.scroll_b > b0);
    // Smooth: half a click sideways is 30 px, a fifth of a click up
    // scrolls the rows by 0.6 row.
    let (b1, r1) = (e.scroll_b, e.scroll_rows);
    assert!(e.mouse(
        &at(MouseEv::Smooth { dx: 0.5, dy: 0.0 }, roll.cx(), roll.cy()),
        LAPTOP,
        &ctx,
        &mut out
    ));
    assert!((e.scroll_b - b1 - (30.0 / e.ppb) as f64).abs() < 1e-6);
    assert!(e.mouse(
        &at(MouseEv::Smooth { dx: 0.0, dy: 0.2 }, roll.cx(), roll.cy()),
        LAPTOP,
        &ctx,
        &mut out
    ));
    assert!((r1 - e.scroll_rows - 0.6).abs() < 1e-4);
    // Over the header it steps by whole clicks.
    let hw = e.geo.items[0].1;
    assert!(!e.mouse(
        &at(MouseEv::Smooth { dx: 0.0, dy: 0.2 }, hw.cx(), hw.cy()),
        LAPTOP,
        &ctx,
        &mut out
    ));
    // The audio editor: the wave's bar and the same smooth scrolling.
    let mut fx = demo(&dir);
    fx.ui.edit_clip = Some(AUDIO);
    let ctx = fx.ctx();
    let mut e = edit_view(&fx);
    assert!(e.vbar().is_none(), "no keys in the audio editor");
    e.zoom_x(6.0, e.geo.roll.x);
    assert!(e.hbar(&ctx).is_some());
    let b0 = e.scroll_b;
    let roll = e.geo.roll;
    assert!(e.mouse(
        &at(MouseEv::Smooth { dx: 0.5, dy: 0.0 }, roll.cx(), roll.cy()),
        LAPTOP,
        &ctx,
        &mut out
    ));
    assert!(e.scroll_b > b0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edit_following_pauses_after_a_hand_scroll_while_playing() {
    let dir = tmpdir("nav-edit-follow");
    let mut fx = demo(&dir);
    fx.ui.edit_clip = Some(MELODY);
    let mut e = edit_view(&fx);
    e.zoom_x(4.0, e.geo.roll.x);
    assert!(e.follow, "FOLLOW is on by default");
    fx.st.playing = true;
    fx.st.beat = e.beat_at(e.geo.roll.x + 10.0);
    let mut pm = tiny_skia::Pixmap::new(1366, 768).expect("pm");
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    e.overlay(&mut c, LAPTOP, &fx.ctx());
    let roll = e.geo.roll;
    let mut out = Vec::new();
    e.mouse(
        &at(MouseEv::Smooth { dx: 3.0, dy: 0.0 }, roll.cx(), roll.cy()),
        LAPTOP,
        &fx.ctx(),
        &mut out,
    );
    assert!(e.follow_paused);
    let kept = e.scroll_b;
    e.overlay(&mut c, LAPTOP, &fx.ctx());
    assert_eq!(
        e.scroll_b, kept,
        "the playhead out of sight does not pull it back"
    );
    // Play again: following is back.
    fx.st.playing = false;
    e.overlay(&mut c, LAPTOP, &fx.ctx());
    fx.st.playing = true;
    e.overlay(&mut c, LAPTOP, &fx.ctx());
    assert!(!e.follow_paused);
    assert_ne!(e.scroll_b, kept);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pictures (`NIRUDAW_SHOTS=<dir>`): Mix in every look with 40 channels
/// and the piano roll zoomed in, at 1366x768 and 1920x1080, in NIRU
/// NOIR and NIRU SATIE.
#[test]
fn nav_mix_edit_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("shots dir");
    let dir = tmpdir("nav-mix-shots");
    let mut fx = many(&dir);
    for theme in ["niru-noir", "niru-satie"] {
        fx.pal = Palette::from_theme(&builtin(theme).expect("theme").theme());
        for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
            let r = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
            for mode in MixMode::ALL {
                let mut mv = MixView::new(Default::default());
                mv.mode = mode;
                draw_view(&mut mv, &fx, r, None);
                // Scrolled a little, the mouse on the bar (lit).
                let b = mv.nav_bar(r, &fx.ctx());
                let mut o = Vec::new();
                mv.mouse(&down(b.at.right() - 3.0, b.at.cy()), r, &fx.ctx(), &mut o);
                mv.mouse(
                    &at(MouseEv::Up { button: 1 }, 0.0, 0.0),
                    r,
                    &fx.ctx(),
                    &mut o,
                );
                mv.mouse(
                    &at(MouseEv::Move, b.at.cx(), b.at.cy()),
                    r,
                    &fx.ctx(),
                    &mut o,
                );
                let pm = draw_view(&mut mv, &fx, r, None);
                pm.save_png(out.join(format!(
                    "nav-mix-{}-{theme}-{w}x{h}.png",
                    mode.name().to_lowercase()
                )))
                .expect("png");
            }
            let mut e = EditView::new();
            fx.ui.view = ViewId::Edit;
            fx.ui.edit_clip = Some(fx.p.tracks[1].clips[0].id);
            let mut o = Vec::new();
            e.mouse(&at(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
            draw_view(&mut e, &fx, r, None);
            e.zoom_x(3.0, e.geo.roll.x + 40.0);
            let pm = draw_view(&mut e, &fx, r, None);
            pm.save_png(out.join(format!("nav-edit-{theme}-{w}x{h}.png")))
                .expect("png");
            fx.ui.view = ViewId::Mix;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 1.11.0 merge: in Edit the zoom group, the sideways bar and the
/// touchpad agree. The group's + and - keep the beat at the middle of
/// the roll (as the keys do) and the bar's thumb stays where it is;
/// right, a swipe right and Shift (or the audio editor's plain) scroll
/// down all go later in time, and the bar's thumb with them; Ctrl on
/// the touchpad zooms at the pointer. The group and the bars never
/// overlap. For the piano roll and the audio editor.
#[test]
fn edit_zoom_group_bar_and_touchpad_agree() {
    let dir = tmpdir("nav-edit-agree");
    for clip in [MELODY, AUDIO] {
        let mut fx = demo(&dir);
        fx.ui.edit_clip = Some(clip);
        let ctx = fx.ctx();
        let mut e = edit_view(&fx);
        e.zoom_x(4.0, e.geo.roll.x + 40.0);
        let roll = e.geo.roll;
        let mid = |e: &EditView| e.scroll_b + ((roll.cx() - roll.x) / e.ppb) as f64;
        let thumb = |e: &EditView| e.hbar(&ctx).expect("the time bar").0.thumb();
        let group = super::zoomgroup::layout(e.geo.ruler, &super::zoomgroup::EDIT)
            .expect("room for the zoom group");
        let (hb, _) = e.hbar(&ctx).expect("the time bar");
        for b in &group {
            assert!(!b.intersects(&hb.at), "{clip}: the group and the time bar");
            if let Some(vb) = e.vbar() {
                assert!(!b.intersects(&vb.at), "{clip}: the group and the keys' bar");
            }
        }
        let mut out = Vec::new();
        // + and - from the group: the middle stays (after the glide).
        for (i, f) in [(1usize, 1.25f32), (0, 0.8)] {
            let (m0, p0, t0) = (mid(&e), e.ppb, thumb(&e));
            let b = group[i];
            e.mouse(&down(b.cx(), b.cy()), LAPTOP, &ctx, &mut out);
            e.mouse(
                &at(MouseEv::Up { button: 1 }, b.cx(), b.cy()),
                LAPTOP,
                &ctx,
                &mut out,
            );
            if let Some((_, (sb, p, _, _))) = e.glide.take() {
                e.scroll_b = sb;
                e.ppb = p;
            }
            assert!((e.ppb / p0 - f).abs() < 1e-3, "{clip}: zoom {} {p0}", e.ppb);
            assert!((mid(&e) - m0).abs() < 1e-3, "{clip}: the middle stays");
            let t1 = thumb(&e);
            assert!((t1.cx() - t0.cx()).abs() < 2.0, "{clip}: the thumb stays");
        }
        // Later in time: the bar's right, a swipe right, Shift+scroll down
        // (the audio editor: a plain scroll down).
        let mods = Mods {
            shift: clip == MELODY,
            ..Mods::default()
        };
        let swipe = |dx: f32, dy: f32, mods: Mods| Mouse {
            ev: MouseEv::Smooth { dx, dy },
            x: roll.cx(),
            y: roll.cy(),
            mods,
        };
        for ev in [swipe(0.5, 0.0, Mods::default()), swipe(0.0, -0.5, mods)] {
            let (b0, t0) = (e.scroll_b, thumb(&e));
            assert!(e.mouse(&ev, LAPTOP, &ctx, &mut out));
            assert!(e.scroll_b > b0, "{clip}: {ev:?} goes later");
            assert!(thumb(&e).x > t0.x, "{clip}: the thumb goes right");
        }
        let (hb, _) = e.hbar(&ctx).expect("the time bar");
        let t = hb.thumb();
        let b0 = e.scroll_b;
        e.mouse(&down(t.cx(), t.cy()), LAPTOP, &ctx, &mut out);
        e.mouse(
            &at(MouseEv::Drag, t.cx() + 30.0, t.cy()),
            LAPTOP,
            &ctx,
            &mut out,
        );
        e.mouse(
            &at(MouseEv::Up { button: 1 }, t.cx() + 30.0, t.cy()),
            LAPTOP,
            &ctx,
            &mut out,
        );
        assert!(
            e.scroll_b > b0,
            "{clip}: the thumb dragged right goes later"
        );
        // Ctrl on the touchpad: the beat under the pointer stays.
        let x = roll.x + roll.w * 0.3;
        let under = |e: &EditView| e.scroll_b + ((x - roll.x) / e.ppb) as f64;
        let u0 = under(&e);
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        e.mouse(
            &Mouse {
                ev: MouseEv::Smooth { dx: 0.0, dy: 0.5 },
                x,
                y: roll.cy(),
                mods: ctrl,
            },
            LAPTOP,
            &ctx,
            &mut out,
        );
        assert!(
            (under(&e) - u0).abs() < 1e-3,
            "{clip}: Ctrl zooms at the pointer"
        );
        assert!(!out.iter().any(|a| matches!(a, Action::Op(_))), "{out:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
