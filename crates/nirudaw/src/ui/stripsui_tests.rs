use super::*;
use crate::model::TrackKind;
use crate::ops::{apply, Op};

fn project() -> (Project, u32) {
    let mut p = Project::new("A");
    apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "VOX".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let id = p.tracks[0].id;
    (p, id)
}

fn ui() -> StripsUi {
    let mut u = StripsUi::default();
    let mut list = strips::factory();
    let mut mine = list[0].clone();
    mine.name = "MY VOX".into();
    mine.category = "USER".into();
    mine.factory = false;
    list.push(mine);
    u.set_list(list);
    u
}

fn sends(v: &[PanelOut]) -> Vec<ToEngine> {
    v.iter()
        .filter_map(|o| match o {
            PanelOut::Send(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

fn playing(lufs: f32) -> Status {
    Status {
        playing: true,
        lufs_s: lufs,
        ..Default::default()
    }
}

#[test]
fn the_rows_fold_search_and_follow_the_source() {
    let mut u = ui();
    let rows = u.rows("");
    assert_eq!(rows[0], Row::Cat("VOCALS".into(), 5, true));
    assert!(matches!(rows[1], Row::Strip(_)));
    let cats = rows.iter().filter(|r| matches!(r, Row::Cat(..))).count();
    assert_eq!(cats, strips::CATEGORIES.len());
    u.fold("VOCALS", false);
    let rows = u.rows("");
    assert_eq!(rows[0], Row::Cat("VOCALS".into(), 5, false));
    assert!(
        matches!(rows[1], Row::Cat(..)),
        "folded: no strips under it"
    );
    // A search opens every category and finds by words.
    let rows = u.rows("wall guitar");
    let names: Vec<&str> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Strip(i) => Some(u.strip(*i).unwrap().name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["GUITAR WALL L", "GUITAR WALL R"]);
    // USER shows only the user's, under their own category.
    u.source = Source::User;
    let rows = u.rows("");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], Row::Cat("USER".into(), 1, true));
    u.source = Source::Favorites;
    assert!(u.rows("").is_empty());
}

#[test]
fn a_load_is_one_op_and_ab_goes_back_and_forth_level_matched() {
    let (p, vox) = project();
    let mut u = ui();
    let clean = u
        .rows("vocal clean")
        .into_iter()
        .find_map(|r| match r {
            Row::Strip(i) => Some(i),
            _ => None,
        })
        .unwrap();
    let out = u.load(&p, Some(vox), clean, 8, 10);
    let ops: Vec<&Op> = out
        .iter()
        .filter_map(|o| match o {
            PanelOut::Op(op) => Some(op),
            _ => None,
        })
        .collect();
    assert_eq!(ops.len(), 1, "one undo step");
    assert!(matches!(ops[0], Op::Batch { .. }));
    assert!(u.busy());
    // A second load waits for the first to arrive.
    assert!(u.load(&p, Some(vox), clean, 8, 10).is_empty());
    assert!(u.toggle_ab().is_empty());
    // Our step arrived.
    let (changed, v) = u.poll(&Status::default(), 11);
    assert!(changed && v.is_empty() && !u.busy());
    // B measured while playing, then A.
    u.ab.as_mut().unwrap().since = Some(Instant::now() - SETTLE);
    let (_, v) = u.poll(&playing(-14.0), 11);
    assert!(v.is_empty());
    assert_eq!(u.ab.as_ref().unwrap().lufs_b, Some(-14.0));
    let v = u.toggle_ab();
    assert_eq!(sends(&v), [ToEngine::UndoSteps { steps: -1 }]);
    u.poll(&Status::default(), 12);
    u.ab.as_mut().unwrap().since = Some(Instant::now() - SETTLE);
    u.poll(&playing(-17.0), 12);
    let a = u.ab.as_ref().unwrap();
    assert_eq!(a.trim, Some(-3.0), "B is 3 dB louder: heard 3 dB down");
    assert!(!a.on_b);
    // B again: redo, then the trim.
    let v = u.toggle_ab();
    assert_eq!(
        sends(&v),
        [
            ToEngine::UndoSteps { steps: 1 },
            ToEngine::AbTrim { db: -3.0 }
        ]
    );
    assert!(u.ab.as_ref().unwrap().words().contains("level matched"));
    u.poll(&Status::default(), 13);
    // KEEP: the trim goes, B stays.
    let v = u.end_ab();
    assert_eq!(sends(&v), [ToEngine::AbTrim { db: 0.0 }]);
    assert!(u.ab.is_none());
}

#[test]
fn ab_ends_on_a_change_that_is_not_its_own_and_keep_on_a_goes_back_to_b() {
    let (p, vox) = project();
    let mut u = ui();
    u.load(&p, Some(vox), 0, 8, 1);
    u.poll(&Status::default(), 2);
    // Someone moves a fader: the A/B is over.
    let (changed, _) = u.poll(&Status::default(), 3);
    assert!(changed);
    assert!(u.ab.is_none());
    // On A, KEEP brings B back.
    u.load(&p, Some(vox), 0, 8, 3);
    u.poll(&Status::default(), 4);
    u.toggle_ab();
    u.poll(&Status::default(), 5);
    let v = u.end_ab();
    assert_eq!(sends(&v), [ToEngine::UndoSteps { steps: 1 }]);
}

#[test]
fn a_new_track_from_a_strip_selects_it() {
    let (p, _) = project();
    let mut u = ui();
    let v = u.load(&p, None, 0, 8, 1);
    assert!(v.iter().any(|o| matches!(o, PanelOut::Select(_))));
    assert!(v
        .iter()
        .any(|o| matches!(o, PanelOut::Op(Op::Batch { .. }))));
    assert!(u.ab.is_none(), "no A/B for a new track");
}

#[test]
fn the_master_panel_puts_presets_on_and_steps_amount() {
    let (mut p, _) = project();
    let mut u = StripsUi::default();
    let rows = StripsUi::master_rows();
    assert_eq!(
        rows.len(),
        1 + masters::TARGETS.len() + masters::CHARACTERS.len()
    );
    let v = u.master_pick(&p, MRow::Target(1), 1);
    for o in &v {
        if let PanelOut::Op(op) = o {
            apply(&mut p, op).unwrap();
        }
    }
    assert_eq!(
        p.master.look.target.as_ref().unwrap().name,
        "STREAMING -14 LUFS"
    );
    assert_eq!(u.ab.as_ref().unwrap().track, 0);
    u.poll(&Status::default(), 2);
    // The same target again does nothing.
    assert!(u.master_pick(&p, MRow::Target(1), 2).is_empty());
    let v = u.master_pick(&p, MRow::Character(0), 2);
    for o in &v {
        if let PanelOut::Op(op) = o {
            apply(&mut p, op).unwrap();
        }
    }
    assert_eq!(p.master.look.characters[0].name, "HEAT");
    let Some(PanelOut::Op(op)) = StripsUi::amount_step(&p, MRow::Character(0), 0.05) else {
        panic!("an AMOUNT step");
    };
    apply(&mut p, &op).unwrap();
    assert!((p.master.look.characters[0].amount - 0.55).abs() < 1e-6);
    assert!(StripsUi::amount_step(&p, MRow::Character(1), 0.05).is_none());
}
