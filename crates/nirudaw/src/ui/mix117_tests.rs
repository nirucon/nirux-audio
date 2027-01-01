//! 1.17 mix: the folder look, the meters' average and clip mark, MIX
//! LEVEL and the mix versions in every Mix look, driven like the frame
//! drives them; pictures with `NIRUDAW_SHOTS=<dir>`.
use super::*;
use crate::ipc::TrackMeter;
use crate::ui::edit_tests::{tmpdir, Fx};
use crate::ui::edmix_tests::{owner_like, shot};
use crate::ui::view::{Mouse, MouseEv};
use niruaudio::gui::canvas::Fonts;

const W: f32 = 1366.0;
const H: f32 = 768.0;

fn screen() -> R {
    R::new(0.0, 41.0, W, H - 65.0)
}

fn ev(x: f32, y: f32, ev: MouseEv) -> Mouse {
    Mouse {
        x,
        y,
        ev,
        mods: Default::default(),
    }
}

fn press(x: f32, y: f32, button: u8) -> Mouse {
    ev(
        x,
        y,
        MouseEv::Down {
            button,
            double: false,
        },
    )
}

/// The owner-like project with its kick and snare in "DRUM FOLDER".
fn with_folder(dir: &std::path::Path) -> (Fx, u32) {
    let mut fx = owner_like(dir);
    crate::ops::apply(
        &mut fx.p,
        &Op::NewFolder {
            ids: vec![5, 7],
            name: "DRUM FOLDER".into(),
            index: None,
        },
    )
    .unwrap();
    let f = fx.p.tracks.iter().find(|t| t.x.folder).unwrap().id;
    (fx, f)
}

/// One frame: the full draw and the moving parts.
fn frame(mv: &mut MixView, fx: &Fx) {
    let mut pm = tiny_skia::Pixmap::new(W as u32, H as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let ctx = fx.ctx();
    mv.draw(&mut c, screen(), &ctx);
    mv.overlay(&mut c, screen(), &ctx);
}

#[test]
fn folder_strips_show_their_name_without_the_folder_word_in_every_look() {
    let d = tmpdir("mix117-folder");
    let (fx, f) = with_folder(&d);
    for mode in MixMode::ALL {
        let mut mv = MixView::new(Default::default());
        mv.mode = mode;
        frame(&mut mv, &fx);
        let cut = if mode == MixMode::Console {
            mv.console.name_cut_of(f)
        } else {
            mv.name_cut.borrow().get(&f).copied()
        };
        assert_eq!(
            cut,
            Some(true),
            "{mode:?}: DRUM FOLDER reads DRUM, the whole name on hover"
        );
        if mode != MixMode::Console {
            let body = mv.split(screen()).1;
            let nr = mv.name_rect(body, &fx.ctx(), f).unwrap();
            let mut out = Vec::new();
            mv.mouse(
                &ev(nr.cx(), nr.cy(), MouseEv::Move),
                screen(),
                &fx.ctx(),
                &mut out,
            );
            assert_eq!(mv.name_hover, Some(f), "{mode:?}");
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_clip_marks_the_meter_until_it_is_clicked() {
    let d = tmpdir("mix117-meter");
    let (mut fx, _) = with_folder(&d);
    fx.st.playing = true;
    fx.st.meters = vec![TrackMeter {
        id: 5,
        l: 1.25,
        r: 0.5,
        ..Default::default()
    }];
    let mut mv = MixView::new(Default::default());
    frame(&mut mv, &fx);
    let b = super::super::mixlook::ball(5);
    assert!(b.clip, "over 0 dBFS marks a clip");
    assert!(b.rms()[0] > 0.0 && b.peak >= 1.0);
    // Quiet again: the mark stays.
    fx.st.meters[0].l = 0.1;
    std::thread::sleep(std::time::Duration::from_millis(15));
    frame(&mut mv, &fx);
    assert!(super::super::mixlook::ball(5).clip);
    // A click on the kick's meter forgets it.
    let body = mv.split(screen()).1;
    let ctx = fx.ctx();
    let g = mv
        .strips(body, &ctx)
        .into_iter()
        .find(|(i, _)| ctx.project.tracks[*i].id == 5)
        .map(|(_, g)| g)
        .unwrap();
    let mut out = Vec::new();
    mv.mouse(
        &press(g.meter.cx(), g.meter.cy(), 1),
        screen(),
        &ctx,
        &mut out,
    );
    assert!(!super::super::mixlook::ball(5).clip);
    assert!(
        !out.iter().any(|a| matches!(a, Action::Op(_))),
        "no undo step"
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_hot_mix_gets_the_mix_level_hint_with_gain_stage_and_a_cross() {
    let d = tmpdir("mix117-level");
    let (mut fx, _) = with_folder(&d);
    // The owner's demo: I -8.7 LUFS, TP -1.0 before mastering.
    fx.st.lufs_i = -8.7;
    fx.st.true_peak = crate::model::db_to_gain(-1.0);
    let ctx = fx.ctx();
    assert_eq!(MixView::hot_by(&ctx), Some(7.0));
    let mut mv = MixView::new(Default::default());
    frame(&mut mv, &fx);
    assert!(mv
        .info_full(&ctx)
        .contains("lower the channels by about 7 dB"));
    let hdr = mv.split(screen()).0;
    let hl = MixView::hdr_line(hdr);
    let (_, stage, close) = MixView::hint_geo(hl, &mv.outs_geo(hl)).unwrap();
    // GAIN STAGE before anything was heard says so, and changes nothing.
    let mut out = Vec::new();
    mv.mouse(&press(stage.cx(), stage.cy(), 1), screen(), &ctx, &mut out);
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.starts_with("GAIN STAGE: play"))));
    assert!(!out.iter().any(|a| matches!(a, Action::Op(_))));
    // The cross hides it for the project (one undo step).
    let mut out = Vec::new();
    mv.mouse(&press(close.cx(), close.cy(), 1), screen(), &ctx, &mut out);
    let op = out
        .iter()
        .find_map(|a| match a {
            Action::Op(o) => Some(o.clone()),
            _ => None,
        })
        .expect("the dismiss op");
    crate::ops::apply(&mut fx.p, &op).unwrap();
    assert_eq!(MixView::hot_by(&fx.ctx()), None);
    assert!(crate::mixlevel::dismissed(&fx.p));
    // A master chain on: the readings are of the master, no hint.
    let mut q = owner_like(&d);
    q.st.lufs_i = -8.7;
    q.p.master.fx.push(Slot {
        id: 901,
        plugin: "nirumasterlab".into(),
        state: String::new(),
        bypass: false,
    });
    assert_eq!(MixView::hot_by(&q.ctx()), None);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_version_buttons_store_recall_and_open_their_menu() {
    let d = tmpdir("mix117-versions");
    let (mut fx, _) = with_folder(&d);
    for mode in MixMode::ALL {
        let mut mv = MixView::new(Default::default());
        mv.mode = mode;
        frame(&mut mv, &fx);
        let vr = MixView::ver_rects(mv.split(screen()).0);
        // Clear of the look buttons and of the header's other controls.
        let og = mv.outs_geo(mv.split(screen()).0);
        assert!(vr[2].right() <= og.info.0, "{mode:?}");
        let ctx = fx.ctx();
        let mut out = Vec::new();
        mv.mouse(&press(vr[0].cx(), vr[0].cy(), 1), screen(), &ctx, &mut out);
        assert!(
            out.iter()
                .any(|a| matches!(a, Action::Send(ToEngine::StoreMix { slot: 0, .. }))),
            "{mode:?}: an empty A stores the mix"
        );
        let mut out = Vec::new();
        mv.mouse(&press(vr[1].cx(), vr[1].cy(), 3), screen(), &ctx, &mut out);
        assert!(mv.menu.is_some(), "{mode:?}: a right click opens B's menu");
    }
    let op = crate::mixversions::store_op(&fx.p, 0, Some("FULL"), Some("as sent"));
    crate::ops::apply(&mut fx.p, &op).unwrap();
    let mut mv = MixView::new(Default::default());
    frame(&mut mv, &fx);
    let vr = MixView::ver_rects(mv.split(screen()).0);
    let mut out = Vec::new();
    mv.mouse(
        &press(vr[0].cx(), vr[0].cy(), 1),
        screen(),
        &fx.ctx(),
        &mut out,
    );
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Send(ToEngine::RecallMix { slot: 0 }))));
    // NAME... types the name in the header; Enter keeps it (one op).
    super::super::mixvers_ui::act(
        super::super::mixvers_ui::VerAct::Edit(0, false),
        &fx.p,
        &Default::default(),
        &mut Vec::new(),
    );
    frame(&mut mv, &fx);
    assert!(mv.typing());
    let mut out = Vec::new();
    for k in [KeyEvent::text("X"), KeyEvent::key(Key::Enter)] {
        mv.key(&k, &fx.ctx(), &mut out);
    }
    assert!(!mv.typing());
    let op = out
        .iter()
        .find_map(|a| match a {
            Action::Op(o) => Some(o.clone()),
            _ => None,
        })
        .expect("the name op");
    crate::ops::apply(&mut fx.p, &op).unwrap();
    assert_eq!(crate::mixversions::of(&fx.p).version(0).unwrap().name, "X");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn mix117_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let d = tmpdir("mix117-shots");
    let (mut fx, _) = with_folder(&d);
    fx.st.lufs_i = -8.7;
    fx.st.true_peak = crate::model::db_to_gain(-1.0);
    fx.st.playing = true;
    fx.st.meters =
        fx.p.tracks
            .iter()
            .map(|t| TrackMeter {
                id: t.id,
                l: if t.id == 5 { 1.2 } else { 0.35 },
                r: 0.3,
                ..Default::default()
            })
            .collect();
    fx.st.master = [0.6, 0.55];
    let op = crate::mixversions::store_op(&fx.p, 0, Some("FULL"), None);
    crate::ops::apply(&mut fx.p, &op).unwrap();
    let op = crate::mixversions::store_op(&fx.p, 1, None, None);
    crate::ops::apply(&mut fx.p, &op).unwrap();
    for mode in MixMode::ALL {
        let mut mv = MixView::new(Default::default());
        mv.mode = mode;
        // A few frames so the averages settle.
        for _ in 0..4 {
            frame(&mut mv, &fx);
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        let name = format!("mix117-{}.png", mode.name().to_lowercase());
        shot(&mut mv, &fx, W, H, 1.0, &out.join(name));
    }
    let _ = std::fs::remove_dir_all(d);
}

/// The meters' cost while playing: the whole overlay of DEFAULT and
/// CONSOLE with every channel moving, and the part 1.17 added (the
/// averages' step and the average and clip marks). Run by hand:
/// `cargo test --release mix117_meter_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn mix117_meter_cost() {
    use std::time::Instant;
    let d = tmpdir("mix117-cost");
    let (mut fx, _) = with_folder(&d);
    for k in 0..16u32 {
        let id = 200 + k;
        fx.p.tracks.push(std::sync::Arc::new(Track::new(
            id,
            &format!("T{k}"),
            TrackKind::Audio,
        )));
    }
    fx.st.playing = true;
    let ids: Vec<u32> = fx.p.tracks.iter().map(|t| t.id).collect();
    let mut pm = tiny_skia::Pixmap::new(1920, 1080).unwrap();
    let mut fonts = Fonts::new();
    let r = R::new(0.0, 41.0, 1920.0, 1080.0 - 65.0);
    for mode in [MixMode::Default, MixMode::Console] {
        let mut mv = MixView::new(Default::default());
        mv.mode = mode;
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        mv.draw(&mut c, r, &fx.ctx());
        let mut total = 0.0;
        let n = 300;
        for f in 0..n {
            let v = 0.2 + 0.3 * ((f as f32) * 0.37).sin().abs();
            fx.st.meters = ids
                .iter()
                .map(|&id| TrackMeter {
                    id,
                    l: v,
                    r: v * 0.9,
                    ..Default::default()
                })
                .collect();
            std::thread::sleep(std::time::Duration::from_millis(11));
            let t0 = Instant::now();
            mv.overlay(&mut c, r, &fx.ctx());
            total += t0.elapsed().as_secs_f64();
        }
        // The added part alone, as often.
        let m = R::new(10.0, 100.0, 12.0, 400.0);
        let mut balls = vec![super::super::mixlook::Ballistics::default(); ids.len()];
        let t0 = Instant::now();
        for f in 0..n {
            let v = 0.2 + 0.3 * ((f as f32) * 0.37).sin().abs();
            for b in balls.iter_mut() {
                b.step(v, v * 0.9, 1.0 / 60.0, true);
                super::super::mixlook::rms_over(&mut c, m, b.rms());
                super::super::mixlook::clip_mark(&mut c, m, b.clip);
            }
        }
        let added = t0.elapsed().as_secs_f64();
        println!(
            "{mode:?}: {} channels, overlay {:.3} ms a frame, of which 1.17's average and clip {:.3} ms",
            ids.len(),
            total * 1000.0 / n as f64,
            added * 1000.0 / n as f64
        );
    }
    let _ = std::fs::remove_dir_all(d);
}
