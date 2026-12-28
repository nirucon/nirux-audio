//! 1.11.0 proj: offscreen pictures (`NIRUDAW_SHOTS=<dir> cargo test
//! --release proj_shots`): the comp lanes with the comp chip, the COMPS
//! menu from it, and the menu several dropped files open, at 1366x768
//! and 1920x1080 in NIRU NOIR and CARL LARSSON. Without NIRUDAW_SHOTS it
//! only checks that the chip opens the menu.
use super::*;
use crate::ui::edit_tests::{demo, tmpdir, AUDIO};
use niruaudio::gui::canvas::Fonts;

fn mv(ev: MouseEv, x: f32, y: f32) -> Mouse {
    Mouse {
        ev,
        x,
        y,
        mods: Mods::default(),
    }
}

fn picture(
    v: &mut RecordView,
    fx: &crate::ui::edit_tests::Fx,
    w: u32,
    h: u32,
    path: &std::path::Path,
) {
    let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    c.rect(R::new(0.0, 0.0, w as f32, h as f32), fx.pal.chassis, 1.0);
    v.draw(
        &mut c,
        R::new(0.0, 41.0, w as f32, h as f32 - 65.0),
        &fx.ctx(),
    );
    pm.save_png(path).expect("png");
}

#[test]
fn proj_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("shots dir");
    }
    let dir = tmpdir("proj111-shots");
    for theme in ["niru-noir", "niru-carl-larsson"] {
        for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
            let mut fx = demo(&dir);
            fx.theme(theme);
            fx.ui.view = ViewId::Record;
            fx.ui.edit_clip = None;
            // The voice with two named comps, COMP 2 playing.
            let (tid, mut c) =
                fx.p.tracks
                    .iter()
                    .find_map(|t| {
                        t.clips
                            .iter()
                            .find(|c| c.id == AUDIO)
                            .map(|c| (t.id, (**c).clone()))
                    })
                    .expect("voice");
            crate::comp::swipe(&mut c, 20_000.0, 50_000.0, 1);
            crate::comps::new_from_take(&mut c, 1).unwrap();
            crate::comp::swipe(&mut c, 60_000.0, 90_000.0, 0);
            crate::comps::rename(&mut c, 1, "chorus best");
            fx.apply(&[Action::Op(Op::SetClip { clip: c })]);
            fx.ui.clips = vec![AUDIO];
            let r = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
            let mut v =
                RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
            v.open_comp_lanes(tid);
            let mut o = Vec::new();
            v.mouse(&mv(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
            let tag = format!("{theme}-{w}x{h}");
            if let Some(o) = &out {
                picture(&mut v, &fx, w, h, &o.join(format!("comps-lanes-{tag}.png")));
            }
            // The chip opens COMPS.
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            let ti = ctx.project.track_index(tid).unwrap();
            let row = *g
                .rows
                .iter()
                .find(|row| row.kind == RowKind::Track(ti))
                .unwrap();
            let clip = ctx.project.find_clip(AUDIO).unwrap().1.clone();
            let cr = v.clip_rect(&g, &row, &clip, ctx.tm);
            let chip = v.comp_chip_rect(cr);
            v.mouse(
                &mv(
                    MouseEv::Down {
                        button: 1,
                        double: false,
                    },
                    chip.cx(),
                    chip.cy(),
                ),
                r,
                &ctx,
                &mut o,
            );
            v.mouse(
                &mv(MouseEv::Up { button: 1 }, chip.cx(), chip.cy()),
                r,
                &ctx,
                &mut o,
            );
            assert!(
                v.clip_menu.as_ref().is_some_and(|(id, _)| *id == AUDIO),
                "the chip opens COMPS ({w}x{h})"
            );
            if let Some(o) = &out {
                picture(&mut v, &fx, w, h, &o.join(format!("comps-menu-{tag}.png")));
            }
            // Four stems dropped below the tracks: the menu.
            v.clip_menu = None;
            let msg = |mode| ToEngine::ImportFiles {
                paths: vec!["a.wav".into(), "b.wav".into()],
                track: None,
                beat: 0.0,
                mode,
            };
            use crate::dropimport::ImportMode;
            v.ask_drop(
                w as f32 * 0.5,
                h as f32 * 0.6,
                vec![
                    ("4 FILES ON NEW TRACKS".into(), msg(ImportMode::Tracks)),
                    (
                        "ONE AFTER ANOTHER ON ONE TRACK".into(),
                        msg(ImportMode::Sequence),
                    ),
                ],
            );
            if let Some(o) = &out {
                picture(&mut v, &fx, w, h, &o.join(format!("drop-menu-{tag}.png")));
            }
            // Enter takes NEW TRACKS.
            let mut o = Vec::new();
            v.key(&KeyEvent::key(Key::Enter), &fx.ctx(), &mut o);
            assert!(o.iter().any(|a| matches!(
                a,
                Action::Send(ToEngine::ImportFiles {
                    mode: ImportMode::Tracks,
                    ..
                })
            )));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
