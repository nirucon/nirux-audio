//! 1.12.0 auto: automation lanes that are easy to make, keep, show and
//! hide. Nothing drawn is lost by one click (the X asks again, a right
//! click opens the lane's menu, the name only selects), an OFF lane is
//! still drawn, the open lanes are saved with the project, Alt+A and
//! SHOW / HIDE ALL AUTOMATION toggle them, a closed track glows and
//! previews its main lane, and Mix's right click shows a control's lane.
//! With `NIRUDAW_SHOTS=<dir>` `auto_shots` saves the pictures (1366x768
//! and 1920x1080, NIRU NOIR and CARL LARSSON).
use super::*;
use crate::ui::edit_tests::{demo, tmpdir, Fx};
use niruaudio::gui::canvas::Fonts;

const VIEW_R: R = R::new(0.0, 0.0, 1366.0, 700.0);

fn view() -> RecordView {
    RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())))
}

fn ev(ev: MouseEv, x: f32, y: f32) -> Mouse {
    Mouse {
        ev,
        x,
        y,
        mods: Default::default(),
    }
}

fn click(v: &mut RecordView, fx: &Fx, x: f32, y: f32, button: u8) -> Vec<Action> {
    let mut out = Vec::new();
    let ctx = fx.ctx();
    v.mouse(
        &ev(
            MouseEv::Down {
                button,
                double: false,
            },
            x,
            y,
        ),
        VIEW_R,
        &ctx,
        &mut out,
    );
    v.mouse(&ev(MouseEv::Up { button }, x, y), VIEW_R, &ctx, &mut out);
    out
}

fn ops(out: &[Action]) -> Vec<Op> {
    out.iter()
        .filter_map(|a| match a {
            Action::Op(o) => Some(o.clone()),
            _ => None,
        })
        .collect()
}

fn said(out: &[Action]) -> String {
    out.iter()
        .filter_map(|a| match a {
            Action::Say(s) => Some(s.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn key(t: &str, ctrl: bool, alt: bool, shift: bool) -> KeyEvent {
    let mut k = KeyEvent::text(t);
    k.ctrl = ctrl;
    k.alt = alt;
    k.shift = shift;
    k
}

const PAN: [(f64, f32); 4] = [(0.0, -0.8), (8.0, 0.8), (16.0, -0.8), (24.0, 0.6)];

/// The demo with a PAN lane (and a VOLUME lane) on the first track.
fn fx_with_lanes(name: &str, open: bool) -> (std::path::PathBuf, Fx) {
    let dir = tmpdir(name);
    let mut fx = demo(&dir);
    fx.ui.view = ViewId::Record;
    fx.ui.edit_clip = None;
    let t = Arc::make_mut(&mut fx.p.tracks[0]);
    t.automation.push(Lane {
        target: Target::Pan,
        points: PAN.to_vec(),
        on: true,
    });
    t.automation.push(Lane {
        target: Target::Volume,
        points: vec![(0.0, -12.0), (12.0, 0.0), (28.0, -18.0)],
        on: true,
    });
    t.x.auto_open = open;
    fx.ui.track = Some(t.id);
    (dir, fx)
}

fn lane_row(v: &RecordView, fx: &Fx, li: usize) -> Row {
    let g = v.geo(VIEW_R, &fx.ctx());
    *g.rows
        .iter()
        .find(|r| r.kind == RowKind::Lane(0, li))
        .expect("the lane row")
}

fn track_row(v: &RecordView, fx: &Fx) -> Row {
    let g = v.geo(VIEW_R, &fx.ctx());
    *g.rows
        .iter()
        .find(|r| r.kind == RowKind::Track(0))
        .expect("the track row")
}

fn settle(v: &mut RecordView, fx: &Fx) {
    let mut out = Vec::new();
    v.mouse(&ev(MouseEv::Move, 1.0, 1.0), VIEW_R, &fx.ctx(), &mut out);
}

#[test]
fn the_x_asks_again_and_undo_brings_the_lane_back() {
    let (dir, mut fx) = fx_with_lanes("auto-x", true);
    let mut v = view();
    settle(&mut v, &fx);
    let g = v.geo(VIEW_R, &fx.ctx());
    let row = lane_row(&v, &fx, 0);
    let hr = R::new(g.body.x, row.y, g.hw, row.h);
    let (xx, xy) = (hr.right() - 15.0, row.y + 11.0);
    // One click: nothing goes, it asks.
    let out = click(&mut v, &fx, xx, xy, 1);
    assert!(ops(&out).is_empty(), "{out:?}");
    assert!(
        said(&out).contains("Remove the PAN lane and its 4 points"),
        "{}",
        said(&out)
    );
    assert!(v.lane_armed(fx.p.tracks[0].id, &Target::Pan));
    // A click anywhere else keeps it.
    let tr = track_row(&v, &fx);
    let out = click(&mut v, &fx, g.tl().x + 300.0, tr.y + 10.0, 1);
    assert!(!ops(&out).iter().any(|o| matches!(o, Op::RemoveLane { .. })));
    assert!(!v.lane_armed(fx.p.tracks[0].id, &Target::Pan));
    // Twice: it goes, and says how to get it back.
    click(&mut v, &fx, xx, xy, 1);
    let out = click(&mut v, &fx, hr.right() - 40.0, xy, 1);
    assert_eq!(
        ops(&out),
        vec![Op::RemoveLane {
            track: fx.p.tracks[0].id,
            target: Target::Pan
        }]
    );
    assert!(said(&out).contains("PAN lane removed (Ctrl+Z brings it back)"));
    // Undo (as the engine does it) brings it back, points and all, shown.
    let mut h = crate::ops::History::default();
    let before = fx.p.clone();
    for o in ops(&out) {
        h.apply(&mut fx.p, &o).unwrap();
    }
    assert!(fx.p.tracks[0].lane(&Target::Pan).is_none());
    assert!(h.undo(&mut fx.p).is_some());
    assert_eq!(fx.p, before);
    assert_eq!(
        fx.p.tracks[0].lane(&Target::Pan).unwrap().points,
        PAN.to_vec()
    );
    // A lane with one point (nothing drawn yet) goes at once.
    Arc::make_mut(&mut fx.p.tracks[0]).automation[0]
        .points
        .truncate(1);
    let out = click(&mut v, &fx, xx, xy, 1);
    assert!(matches!(ops(&out)[..], [Op::RemoveLane { .. }]), "{out:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_name_selects_the_lamp_turns_off_and_a_right_click_is_the_menu() {
    let (dir, mut fx) = fx_with_lanes("auto-name", true);
    let mut v = view();
    settle(&mut v, &fx);
    let g = v.geo(VIEW_R, &fx.ctx());
    let row = lane_row(&v, &fx, 0);
    let hr = R::new(g.body.x, row.y, g.hw, row.h);
    let id = fx.p.tracks[0].id;
    // Clicks on the name "PAN" (its first letter and the middle) change
    // nothing; the lane is selected.
    for x in [hr.x + 27.0, hr.x + 40.0, hr.x + 80.0] {
        let out = click(&mut v, &fx, x, row.y + 10.0, 1);
        assert!(ops(&out).is_empty(), "at {x}: {out:?}");
        assert_eq!(v.lane_sel, Some((id, Target::Pan)));
    }
    // The lamp turns it off (and says what that means); it is kept.
    let out = click(&mut v, &fx, hr.x + 16.0, row.y + 11.0, 1);
    let o = ops(&out);
    assert!(
        matches!(&o[..], [Op::SetLane { lane, .. }] if !lane.on && lane.points == PAN.to_vec()),
        "{o:?}"
    );
    assert!(said(&out).contains("OFF: its points are kept"));
    // A right click on the header and in the lane: the lane's menu, no
    // point added.
    for (x, y) in [
        (hr.x + 60.0, row.y + 10.0),
        (g.tl().x + 200.0, row.y + row.h * 0.5),
    ] {
        v.menu = None;
        let out = click(&mut v, &fx, x, y, 3);
        assert!(ops(&out).is_empty(), "{out:?}");
        let m = v.menu.as_ref().expect("the lane menu");
        let names: Vec<&str> = m.items.iter().map(|i| i.0.as_str()).collect();
        assert!(
            names.iter().any(|n| n.starts_with("CLEAR LANE (4 POINTS)")),
            "{names:?}"
        );
        assert!(names.contains(&"COPY POINTS"));
        assert!(names.iter().any(|n| n.starts_with("LANE HEIGHT: LARGE")));
        assert!(names.contains(&"REMOVE LANE..."));
        assert_eq!(m.track, id);
    }
    // CLEAR LANE asks first, then keeps the value at the play position.
    let mut out = Vec::new();
    let ctx = fx.ctx();
    v.lane_act(
        id,
        &Target::Pan,
        LaneAct::Clear,
        (100.0, 100.0),
        &ctx,
        &mut out,
    );
    assert!(ops(&out).is_empty());
    let names: Vec<String> = v
        .menu
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|i| i.0.clone())
        .collect();
    assert_eq!(names, vec!["CLEAR ALL 4 POINTS OF PAN", "CANCEL"]);
    let mut out = Vec::new();
    v.lane_act(
        id,
        &Target::Pan,
        LaneAct::ClearSure,
        (0.0, 0.0),
        &ctx,
        &mut out,
    );
    assert!(matches!(&ops(&out)[..], [Op::SetLane { lane, .. }] if lane.points.len() == 1));
    // CLEAR SELECTION RANGE keeps what is around it.
    let mut out = Vec::new();
    v.lane_act(
        id,
        &Target::Pan,
        LaneAct::ClearRange(4.0, 12.0),
        (0.0, 0.0),
        &ctx,
        &mut out,
    );
    let Op::SetLane { lane, .. } = &ops(&out)[0] else {
        panic!()
    };
    assert!(lane.points.iter().all(|p| p.0 <= 4.0 || p.0 >= 12.0));
    assert_eq!(lane.value_at(20.0), crate::model::value_at(&PAN, 20.0));
    // COPY and PASTE: the shape again at beat 32.
    let mut out = Vec::new();
    v.lane_act(
        id,
        &Target::Pan,
        LaneAct::Copy(Some((0.0, 16.0))),
        (0.0, 0.0),
        &ctx,
        &mut out,
    );
    let mut out = Vec::new();
    v.lane_act(
        id,
        &Target::Pan,
        LaneAct::Paste(32.0),
        (0.0, 0.0),
        &ctx,
        &mut out,
    );
    let Op::SetLane { lane, .. } = &ops(&out)[0] else {
        panic!()
    };
    assert!((lane.value_at(40.0).unwrap() - 0.8).abs() < 1e-3);
    assert!(
        (lane.value_at(8.0).unwrap() - 0.8).abs() < 1e-3,
        "the source is kept"
    );
    // LANE HEIGHT: saved, the rows follow.
    let mut out = Vec::new();
    v.lane_act(
        id,
        &Target::Pan,
        LaneAct::Height(80),
        (0.0, 0.0),
        &ctx,
        &mut out,
    );
    fx.apply(&out);
    assert_eq!(lane_row(&v, &fx, 0).h, 80.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_point_dragged_before_the_engine_answers_loses_nothing() {
    let (dir, fx) = fx_with_lanes("auto-race", true);
    let mut v = view();
    settle(&mut v, &fx);
    let row = lane_row(&v, &fx, 0);
    let g = v.geo(VIEW_R, &fx.ctx());
    let x = v.x_of(&g, 4.0);
    let ctx = fx.ctx();
    let mut out = Vec::new();
    v.mouse(
        &ev(
            MouseEv::Down {
                button: 1,
                double: false,
            },
            x,
            row.y + row.h * 0.5,
        ),
        VIEW_R,
        &ctx,
        &mut out,
    );
    // The project still has the old points (no answer yet): the drag
    // moves the new point only.
    v.mouse(
        &ev(MouseEv::Drag, x + 3.0, row.y + 8.0),
        VIEW_R,
        &ctx,
        &mut out,
    );
    let o = ops(&out);
    let Op::SetLane { lane, .. } = o.last().unwrap() else {
        panic!("{o:?}")
    };
    assert_eq!(lane.points.len(), PAN.len() + 1, "{:?}", lane.points);
    for p in PAN {
        assert!(lane.points.contains(&p), "{p:?} kept: {:?}", lane.points);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alt_a_and_show_and_hide_all_toggle_the_lanes_and_they_are_saved() {
    let (dir, mut fx) = fx_with_lanes("auto-keys", false);
    let mut v = view();
    settle(&mut v, &fx);
    assert!(v
        .geo(VIEW_R, &fx.ctx())
        .rows
        .iter()
        .all(|r| !matches!(r.kind, RowKind::Lane(..))));
    // Alt+A: the selected track's lanes.
    let mut out = Vec::new();
    assert!(v.key(&key("a", false, true, false), &fx.ctx(), &mut out));
    assert!(
        said(&out).contains("2 automation lanes shown"),
        "{}",
        said(&out)
    );
    fx.apply(&out);
    assert!(fx.p.tracks[0].x.auto_open);
    assert_eq!(lane_row(&v, &fx, 1).kind, RowKind::Lane(0, 1));
    // Saved with the project and opened again as it was.
    let pdir = dir.join("proj");
    std::fs::create_dir_all(&pdir).unwrap();
    crate::project::save(&pdir, &fx.p).unwrap();
    let back = crate::project::load(&pdir, false).unwrap();
    assert!(back.tracks[0].x.auto_open);
    let j = serde_json::to_string(back.tracks[1].as_ref()).unwrap();
    assert!(
        !j.contains("auto_open"),
        "closed lanes are not written: {j}"
    );
    let old: Track = serde_json::from_str(&j).unwrap();
    assert!(!old.x.auto_open, "a project from before opens closed");
    // Ctrl+Alt+Shift+A hides every lane, Ctrl+Shift+A shows the tracks
    // that have automation.
    let mut out = Vec::new();
    assert!(v.key(&key("A", true, true, true), &fx.ctx(), &mut out));
    fx.apply(&out);
    assert!(fx.p.tracks.iter().all(|t| !t.x.auto_open));
    let mut out = Vec::new();
    assert!(v.key(&key("A", true, false, true), &fx.ctx(), &mut out));
    fx.apply(&out);
    assert!(fx.p.tracks[0].x.auto_open);
    assert!(
        fx.p.tracks[1..].iter().all(|t| !t.x.auto_open),
        "only tracks with automation"
    );
    // The lanes button does the same, and its tooltip names the lanes.
    let tr = track_row(&v, &fx);
    let g = v.geo(VIEW_R, &fx.ctx());
    let b = v.header_buttons(&g, &tr);
    let tip = v.header_tip(&g, &fx.ctx(), b[4].cx(), b[4].cy()).unwrap().0;
    assert!(tip.starts_with("2 automation lanes: PAN, VOLUME"), "{tip}");
    assert!(tip.contains("Alt+A"), "{tip}");
    let out = click(&mut v, &fx, b[4].cx(), b[4].cy(), 1);
    assert!(ops(&out).contains(&Op::SetTrack {
        id: fx.p.tracks[0].id,
        field: TrackField::AutoOpen(false)
    }));
    // The keymap and COMMANDS have the three.
    for id in ["auto_lanes", "auto_show_all", "auto_hide_all"] {
        assert!(crate::ui::keymap::find(id).is_some(), "{id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_track_menu_shows_and_hides_automation() {
    let (dir, fx) = fx_with_lanes("auto-menu", false);
    let t = fx.p.tracks[0].clone();
    let m = super::super::trackmenu::TrackMenu::open(&t, 10.0, 10.0, VIEW_R).with_quick(&t, false);
    assert!(m
        .items
        .contains(&super::super::trackmenu::Item::Automation(false)));
    let mut out = Vec::new();
    super::super::trackmenu::act(
        &t,
        &fx.p,
        &[],
        super::super::trackmenu::Pick::Item(super::super::trackmenu::Item::Automation(false)),
        &mut out,
    );
    assert!(ops(&out).contains(&Op::SetTrack {
        id: t.id,
        field: TrackField::AutoOpen(true)
    }));
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Show(ViewId::Record))));
    assert_eq!(
        super::super::trackmenu::Item::Automation(true).label(),
        "HIDE AUTOMATION"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pixels of `r` in a picture that are near `col`.
fn near(pm: &tiny_skia::Pixmap, r: R, col: Rgb, tol: i32) -> usize {
    let mut n = 0;
    for y in r.y as u32..(r.bottom() as u32).min(pm.height()) {
        for x in r.x as u32..(r.right() as u32).min(pm.width()) {
            let p = pm.pixel(x, y).unwrap();
            let d = (p.red() as i32 - col.0 as i32).abs()
                + (p.green() as i32 - col.1 as i32).abs()
                + (p.blue() as i32 - col.2 as i32).abs();
            if d <= tol {
                n += 1;
            }
        }
    }
    n
}

fn differ(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap, r: R) -> usize {
    let mut n = 0;
    for y in r.y as u32..(r.bottom() as u32).min(a.height()) {
        for x in r.x as u32..(r.right() as u32).min(a.width()) {
            if a.pixel(x, y) != b.pixel(x, y) {
                n += 1;
            }
        }
    }
    n
}

fn picture(v: &mut RecordView, fx: &Fx, w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    c.rect(R::new(0.0, 0.0, w as f32, h as f32), fx.pal.chassis, 1.0);
    v.draw(&mut c, R::new(0.0, 0.0, w as f32, h as f32), &fx.ctx());
    drop(c);
    pm
}

#[test]
fn a_closed_track_glows_and_previews_its_main_lane() {
    let (dir, mut fx) = fx_with_lanes("auto-glow", false);
    let mut v = view();
    let r = R::new(0.0, 0.0, 1366.0, 700.0);
    v.last_r.set(r);
    let with = picture(&mut v, &fx, 1366, 700);
    let g = v.geo(r, &fx.ctx());
    let tr = *g.rows.iter().find(|x| x.kind == RowKind::Track(0)).unwrap();
    let b = v.header_buttons(&g, &tr);
    let band = RecordView::auto_preview_band(&tr, g.tl()).unwrap();
    let accent = fx.pal.accent;
    let line = near(&with, band, accent, 60);
    // Without automation: no glow, no line.
    Arc::make_mut(&mut fx.p.tracks[0]).automation.clear();
    let without = picture(&mut v, &fx, 1366, 700);
    let glow = differ(&with, &without, b[4].grow(2.0));
    assert!(glow > 40, "the lanes button glows: {glow} pixels");
    // The accent edge itself: more accent around the button.
    let ring = b[4].grow(2.0);
    assert!(
        near(&with, ring, accent, 90) > near(&without, ring, accent, 90),
        "an accent edge"
    );
    assert!(line > near(&without, band, accent, 60) + 200, "line {line}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_off_lane_is_still_drawn() {
    let (dir, mut fx) = fx_with_lanes("auto-off", true);
    Arc::make_mut(&mut fx.p.tracks[0]).automation[0].on = false;
    let mut v = view();
    v.last_r.set(VIEW_R);
    let off = picture(&mut v, &fx, 1366, 700);
    let row = lane_row(&v, &fx, 0);
    let g = v.geo(VIEW_R, &fx.ctx());
    let lr = R::new(g.tl().x, row.y, g.tl().w, row.h);
    Arc::make_mut(&mut fx.p.tracks[0]).automation[0]
        .points
        .clear();
    let empty = picture(&mut v, &fx, 1366, 700);
    assert!(
        differ(&off, &empty, lr) > 400,
        "the OFF lane's line is drawn"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mix_right_click_on_pan_shows_its_lane_in_record() {
    let (dir, mut fx) = fx_with_lanes("auto-mix", false);
    let t = fx.p.tracks[1].clone();
    let m = super::super::inserts::lane_menu(&t, Target::Pan, (10.0, 10.0), VIEW_R);
    let act = m
        .rows
        .iter()
        .find_map(|r| match r {
            super::super::menu::Row::Item { act: Some(a), .. } => Some(a.clone()),
            _ => None,
        })
        .expect("a row");
    let mut out = Vec::new();
    super::super::inserts::act(&act, &fx.p, &Default::default(), &mut out);
    let o = ops(&out);
    assert!(
        matches!(&o[..], [Op::SetLane { track, lane }, Op::SetTrack { field: TrackField::AutoOpen(true), .. }]
            if *track == t.id && lane.target == Target::Pan && lane.points == vec![(0.0, t.pan)]),
        "{o:?}"
    );
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Show(ViewId::Record))));
    fx.apply(&out);
    // An existing lane is only shown.
    let t = fx.p.tracks[1].clone();
    let mut out = Vec::new();
    super::super::autolanes::show_lane(&fx.p, t.id, &Target::Pan, 4.0, &mut out);
    assert!(!ops(&out).iter().any(|o| matches!(o, Op::SetLane { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auto_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    let Some(o) = out else {
        return;
    };
    std::fs::create_dir_all(&o).expect("shots dir");
    let save = |pm: &tiny_skia::Pixmap, name: &str| pm.save_png(o.join(name)).expect("png");
    for theme in ["niru-noir", "niru-carl-larsson"] {
        for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
            let tag = format!("{theme}-{w}x{h}");
            let r = R::new(0.0, 0.0, w as f32, h as f32);
            // Closed tracks with automation: glow and preview lines.
            let (dir, mut fx) = fx_with_lanes("auto-shots", false);
            fx.theme(theme);
            {
                let t = Arc::make_mut(&mut fx.p.tracks[1]);
                t.automation.push(Lane {
                    target: Target::Volume,
                    points: vec![(0.0, -30.0), (16.0, -2.0), (24.0, -2.0), (40.0, -40.0)],
                    on: true,
                });
            }
            let mut v = view();
            v.last_r.set(r);
            save(
                &picture(&mut v, &fx, w, h),
                &format!("auto-closed-{tag}.png"),
            );
            // Open lanes, the PAN lane OFF, the lane selected.
            for t in fx.p.tracks.iter_mut().take(2) {
                Arc::make_mut(t).x.auto_open = true;
            }
            Arc::make_mut(&mut fx.p.tracks[0]).automation[1].on = false;
            v.lane_sel = Some((fx.p.tracks[0].id, Target::Pan));
            save(
                &picture(&mut v, &fx, w, h),
                &format!("auto-open-off-{tag}.png"),
            );
            // The remove confirm.
            v.lane_arm = Some((fx.p.tracks[0].id, Target::Pan, std::time::Instant::now()));
            save(
                &picture(&mut v, &fx, w, h),
                &format!("auto-remove-confirm-{tag}.png"),
            );
            v.lane_arm = None;
            // The lane's menu (a right click in the lane).
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            let row = *g
                .rows
                .iter()
                .find(|x| x.kind == RowKind::Lane(0, 0))
                .unwrap();
            let mut out = Vec::new();
            let (x, y) = (g.tl().x + 260.0, row.y + row.h * 0.5);
            v.mouse(
                &ev(
                    MouseEv::Down {
                        button: 3,
                        double: false,
                    },
                    x,
                    y,
                ),
                r,
                &ctx,
                &mut out,
            );
            save(
                &picture(&mut v, &fx, w, h),
                &format!("auto-lane-menu-{tag}.png"),
            );
            v.menu = None;
            // The track menu with SHOW / HIDE AUTOMATION.
            let ctx = fx.ctx();
            let tr = *g.rows.iter().find(|x| x.kind == RowKind::Track(1)).unwrap();
            let mut out = Vec::new();
            v.mouse(
                &ev(
                    MouseEv::Down {
                        button: 3,
                        double: false,
                    },
                    g.body.x + 60.0,
                    tr.y + 8.0,
                ),
                r,
                &ctx,
                &mut out,
            );
            save(
                &picture(&mut v, &fx, w, h),
                &format!("auto-track-menu-{tag}.png"),
            );
            v.track_menu = None;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
