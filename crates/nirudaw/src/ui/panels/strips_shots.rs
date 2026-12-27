//! 1.8.0 strips: the STRIPS and MASTER PRESETS panels and their entry
//! points, with offscreen pictures (`NIRUDAW_SHOTS=<dir> cargo test
//! strips_shots`): the picker over Mix, the master presets panel, and Mix
//! after a strip and two master presets (the MASTER... button, a
//! character's AMOUNT row); 1.9.0 the outboard strips and characters.
use super::*;
use crate::masters;
use crate::strips::{self, Mode};
use crate::ui::edit_tests::{demo, tmpdir, Fx};
use crate::ui::mix::{MixMode, MixView};
use crate::ui::stripsui::Row;
use crate::ui::view::View;
use niruaudio::gui::canvas::Fonts;

const W: f32 = 1366.0;
const H: f32 = 768.0;

fn apply(fx: &mut Fx, op: &Op) {
    crate::ops::apply(&mut fx.p, op).expect("op");
    fx.version += 1;
}

/// Mix (in `mode`) and, when given, a panel over it, as a PNG.
fn picture(fx: &Fx, mode: MixMode, panels: Option<&mut Panels>, path: &std::path::Path) {
    let mut pm = tiny_skia::Pixmap::new(W as u32, H as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let pal = &fx.pal;
    c.rect(R::new(0.0, 0.0, W, H), pal.chassis, 1.0);
    let r = R::new(0.0, 41.0, W, H - 65.0);
    let ctx = fx.ctx();
    let mut mv = MixView::new(Default::default());
    mv.mode = mode;
    mv.draw(&mut c, r, &ctx);
    if let Some(p) = panels {
        let pr = p.rect_at(r, 1.0);
        p.draw(&mut c, pr, &EngineState::default(), &ctx);
    }
    pm.save_png(path).expect("png");
}

fn drawn(p: &mut Panels, fx: &Fx) {
    let mut pm = tiny_skia::Pixmap::new(W as u32, H as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let r = p.rect_at(R::new(0.0, 50.0, W, 690.0), 1.0);
    p.draw(&mut c, r, &EngineState::default(), &fx.ctx());
}

fn key(p: &mut Panels, fx: &Fx, k: Key) -> Vec<PanelOut> {
    send(p, fx, KeyEvent::key(k))
}

fn send(p: &mut Panels, fx: &Fx, e: KeyEvent) -> Vec<PanelOut> {
    let mut out = Vec::new();
    p.key(&e, &EngineState::default(), &fx.ctx(), &mut out);
    out
}

/// The panel's row of strip `name` (opening its category).
fn select(p: &mut Panels, name: &str) {
    let i = (0..)
        .map_while(|i| p.strips.strip(i).map(|s| (i, s)))
        .find(|(_, s)| s.name == name)
        .map(|(i, _)| i)
        .expect("the strip");
    let cat = p.strips.strip(i).unwrap().category.clone();
    p.strips.fold(&cat, true);
    p.sel = p
        .strips_rows()
        .iter()
        .position(|r| *r == Row::Strip(i))
        .expect("its row");
}

#[test]
fn strips_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("shots dir");
    }
    let dir = tmpdir("strips-shots");
    let to = |n: &str| match &out {
        Some(o) => o.join(n),
        None => dir.join(n),
    };
    let mut fx = demo(&dir);
    let tid = fx.p.tracks[0].id;
    // The picker over Mix, on VOCAL CLEAN.
    let mut p = Panels::new();
    p.show(
        PanelKind::Strips {
            track: Some(tid),
            save: false,
        },
        false,
    );
    p.strips.set_list(strips::factory().clone());
    p.strips.mode = Mode::Replace;
    select(&mut p, "VOCAL CLEAN");
    picture(
        &fx,
        MixMode::Default,
        Some(&mut p),
        &to("strips-picker.png"),
    );
    // Load it: one op, and it is applied.
    let outs = key(&mut p, &fx, Key::Enter);
    let op = outs
        .iter()
        .find_map(|o| match o {
            PanelOut::Op(op) => Some(op.clone()),
            _ => None,
        })
        .expect("a load is an op");
    assert!(op.undoable());
    apply(&mut fx, &op);
    let t = fx.p.track(tid).unwrap();
    assert!(t.fx.iter().any(|s| s.plugin == "nirucomp"), "{:?}", t.fx);
    assert!(!t.sends.is_empty(), "VOCAL CLEAN sends to a return");
    assert!(p.strips.ab.is_some(), "an A/B waits");
    // The engine's answer (the project's version moved) arms it.
    let _ = p.strips.poll(&fx.st, fx.version);
    // Ctrl+B goes to A (an undo step back), KEEP on A goes back to B.
    let mut cb = KeyEvent::text("b");
    cb.ctrl = true;
    let ab = send(&mut p, &fx, cb);
    assert!(
        ab.iter()
            .any(|o| matches!(o, PanelOut::Send(ToEngine::UndoSteps { steps: -1 }))),
        "{ab:?}"
    );
    // Master: a target and a character.
    let (op, _) = masters::target_op(&fx.p, Some("STREAMING -14 LUFS")).unwrap();
    apply(&mut fx, &op);
    let (op, _) = masters::character_op(&fx.p, "HEAT", true).unwrap();
    apply(&mut fx, &op);
    let (op, _) = masters::character_op(&fx.p, "TAPE 15 IPS", true).unwrap();
    apply(&mut fx, &op);
    let mut mp = Panels::new();
    mp.show(PanelKind::MasterPresets, false);
    mp.sel = 3;
    picture(
        &fx,
        MixMode::Default,
        Some(&mut mp),
        &to("strips-master-panel.png"),
    );
    // Right/Left on a character row step its AMOUNT by 5 %.
    let rows = crate::ui::stripsui::StripsUi::master_rows();
    mp.sel = rows
        .iter()
        .position(|r| {
            *r == crate::ui::stripsui::MRow::Character(
                masters::CHARACTERS
                    .iter()
                    .position(|c| c.name == "HEAT")
                    .unwrap(),
            )
        })
        .unwrap();
    let st = key(&mut mp, &fx, Key::Right);
    match st.as_slice() {
        [PanelOut::Op(Op::SetAmount { amount, .. })] => assert!((amount - 0.55).abs() < 1e-4),
        o => panic!("{o:?}"),
    }
    // 1.9.0 outboard: the strips and characters with NIRURACK, without
    // the pack (as CI has it: NEEDS PACK) and, with NIRURACK_TEST_PACKS,
    // with it.
    let mut runs = vec![(None, "no-pack")];
    let real = crate::presetcheck::real_packs();
    if let Some(r) = real.as_deref() {
        runs.push((Some(r), "pack"));
    }
    for (packs, tag) in runs {
        let _rack = crate::presetcheck::rack_roots(packs);
        let mut sp = Panels::new();
        sp.show(
            PanelKind::Strips {
                track: Some(tid),
                save: false,
            },
            false,
        );
        sp.strips.set_list(strips::factory().clone());
        sp.strips.mode = Mode::Replace;
        select(&mut sp, "VOCAL VINTAGE");
        picture(
            &fx,
            MixMode::Default,
            Some(&mut sp),
            &to(&format!("strips-outboard-{tag}.png")),
        );
        let saved = fx.p.clone();
        let (op, _) = masters::character_op(&fx.p, "REAL TAPE", true).unwrap();
        apply(&mut fx, &op);
        let mut mp2 = Panels::new();
        mp2.show(PanelKind::MasterPresets, false);
        mp2.sel = rows
            .iter()
            .position(|r| {
                *r == crate::ui::stripsui::MRow::Character(
                    masters::CHARACTERS
                        .iter()
                        .position(|c| c.name == "PULTEC AIR")
                        .unwrap(),
                )
            })
            .unwrap();
        picture(
            &fx,
            MixMode::Default,
            Some(&mut mp2),
            &to(&format!("strips-master-outboard-{tag}.png")),
        );
        fx.p = saved;
    }
    picture(&fx, MixMode::Default, None, &to("strips-mix-after.png"));
    picture(
        &fx,
        MixMode::Console,
        None,
        &to("strips-console-master.png"),
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_track_from_a_strip_comes_from_the_panel_and_closes_it() {
    let dir = tmpdir("strips-newtrack");
    let fx = demo(&dir);
    let mut p = Panels::new();
    p.show(
        PanelKind::Strips {
            track: None,
            save: false,
        },
        false,
    );
    p.strips.set_list(strips::factory().clone());
    select(&mut p, "REVERB RETURN");
    let outs = key(&mut p, &fx, Key::Enter);
    assert!(
        outs.iter().any(|o| matches!(o, PanelOut::Op(_))),
        "{outs:?}"
    );
    assert!(
        outs.iter().any(|o| matches!(o, PanelOut::Select(_))),
        "{outs:?}"
    );
    assert!(p.open.is_none(), "the panel closes");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn save_strip_as_opens_with_the_name_and_sends_save() {
    let dir = tmpdir("strips-save");
    let fx = demo(&dir);
    let tid = fx.p.tracks[0].id;
    let mut p = Panels::new();
    p.show(
        PanelKind::Strips {
            track: Some(tid),
            save: true,
        },
        false,
    );
    assert_eq!(p.focus, Some(Field::StripName));
    drawn(&mut p, &fx);
    let name = w::track_name(fx.p.track(tid).unwrap());
    assert_eq!(p.strip_name.text(), name);
    let outs = key(&mut p, &fx, Key::Enter);
    assert!(
        outs.iter().any(|o| matches!(
            o,
            PanelOut::Send(ToEngine::SaveStrip { track, name: n, .. })
                if *track == tid && *n == strips::clean_name(&name)
        )),
        "{outs:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_strip_panels_hide_no_button_under_a_later_hit() {
    let dir = tmpdir("strips-order");
    let fx = demo(&dir);
    let tid = fx.p.tracks[0].id;
    for k in [
        PanelKind::Strips {
            track: Some(tid),
            save: false,
        },
        PanelKind::Strips {
            track: None,
            save: false,
        },
        PanelKind::MasterPresets,
    ] {
        let mut p = Panels::new();
        p.show(k.clone(), false);
        p.strips.set_list(strips::factory().clone());
        drawn(&mut p, &fx);
        let mut bad = Vec::new();
        for (i, (a, ha)) in p.hits.iter().enumerate() {
            for (b, hb) in p.hits.iter().skip(i + 1) {
                if ha != hb && b.contains(a.cx(), a.cy()) && b.w * b.h > a.w * a.h {
                    bad.push(format!("{ha:?} under {hb:?}"));
                }
            }
        }
        assert!(bad.is_empty(), "{k:?}: {bad:#?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
