//! 1.9.0 edit: tests of one velocity for many notes (a double-clicked
//! stem, VELOCITY > SET...) and of the lanes sized one by one.
use super::*;
use crate::ops::TrackField;

const SHIFT: Mods = Mods {
    shift: true,
    ctrl: false,
    alt: false,
};
const ALT: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: true,
};

fn vel_area(v: &EditView) -> R {
    v.geo
        .lanes
        .iter()
        .find(|l| l.0 == LANE_VEL)
        .expect("a velocity lane")
        .2
}

fn stem_x(v: &EditView, start: f64, n: &Note) -> f32 {
    v.x_of(start + n.0).round() + 1.0
}

/// The height of velocity `vel` in the velocity lane.
fn vel_y(v: &EditView, vel: u8) -> f32 {
    lane_y(LANE_VEL, vel_area(v), (vel as f32 - 1.0) / 126.0)
}

/// Every row's label, the submenus' too.
fn all_labels<A>(rows: &[crate::ui::menu::Row<A>]) -> Vec<String> {
    use crate::ui::menu::Row;
    let mut v = Vec::new();
    for r in rows {
        match r {
            Row::Item { label, .. } | Row::Chips { label, .. } => v.push(label.clone()),
            Row::Sub { label, rows } => {
                v.push(label.clone());
                v.extend(all_labels(rows));
            }
            _ => {}
        }
    }
    v
}

fn dbl(x: f32, y: f32) -> Mouse {
    ms(
        MouseEv::Down {
            button: 1,
            double: true,
        },
        x,
        y,
    )
}

fn right(x: f32, y: f32) -> Mouse {
    ms(
        MouseEv::Down {
            button: 3,
            double: false,
        },
        x,
        y,
    )
}

/// The first chord of MELODY (62, 68, 74) selected.
fn chord(v: &mut EditView, fx: &mut Fx) -> Vec<usize> {
    let from = down(v.x_of(0.0) + 2.0, v.y_of(58));
    let to = (v.x_of(0.5), v.y_of(49));
    gesture_fn(v, fx, from, to, Mods::default());
    let sel = v.selection().to_vec();
    assert_eq!(sel.len(), 3);
    sel
}

fn vels(fx: &Fx, sel: &[usize]) -> Vec<u8> {
    sel.iter().map(|&i| notes(fx)[i].3).collect()
}

// ----- one velocity for many notes -----

#[test]
fn a_double_clicked_stem_drags_the_selection_to_one_velocity() {
    let d = tmpdir("vel-same");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let sel = chord(&mut v, &mut fx);
    assert_eq!(vels(&fx, &sel), vec![62, 68, 74]);
    let x = stem_x(&v, 0.0, &notes(&fx)[sel[1]]);
    // The double-click's press: all three take the velocity there at
    // once, the readout says it.
    let mut out = Vec::new();
    v.mouse(&dbl(x, vel_y(&v, 90)), VIEW, &fx.ctx(), &mut out);
    match &v.drag {
        Some(Drag::VelRel {
            shown: Some((t, _, _)),
            same: true,
            ..
        }) => assert_eq!(t, "VEL 90"),
        o => panic!("a same-velocity drag: {o:?}"),
    }
    // Dragged to 96: the readout follows, one undo step at the end.
    v.mouse(
        &ms(MouseEv::Drag, x, vel_y(&v, 96)),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    match &v.drag {
        Some(Drag::VelRel {
            shown: Some((t, lo, hi)),
            ..
        }) => assert_eq!((t.as_str(), *lo, *hi), ("VEL 96", 96, 96)),
        o => panic!("{o:?}"),
    }
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, x, vel_y(&v, 96)),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert_eq!(ops(&out).len(), 1, "one undo step");
    assert_eq!(vels(&fx, &sel), vec![96, 96, 96]);
    assert_eq!(v.last_vel, 96);
    // A double-click without a move: the velocity clicked, for all.
    let mut v = view(&fx);
    v.sel = sel.clone();
    let out = gesture!(
        v,
        fx,
        dbl(x, vel_y(&v, 40)),
        (x, vel_y(&v, 40)),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(vels(&fx, &sel), vec![40, 40, 40]);
    // Shift is fine from the grabbed note's velocity: 40 px of 40 steps
    // is 10.
    let px = (vel_area(&v).h - 8.0) * 40.0 / 126.0;
    let y = vel_y(&v, 70);
    gesture!(v, fx, dbl(x, y), (x, y - px), SHIFT);
    assert_eq!(vels(&fx, &sel), vec![50, 50, 50]);
    // Alt does not spread here: still one value.
    gesture!(v, fx, dbl(x, vel_y(&v, 64)), (x, vel_y(&v, 110)), ALT);
    assert_eq!(vels(&fx, &sel), vec![110, 110, 110]);
    // The other notes are untouched.
    let others: Vec<u8> = notes(&fx)
        .iter()
        .enumerate()
        .filter(|(i, _)| !sel.contains(i))
        .map(|(_, n)| n.3)
        .collect();
    assert!(others.iter().any(|&v| v != 110));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_relative_stem_drag_is_unchanged_by_the_double_click() {
    let d = tmpdir("vel-rel19");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let sel = chord(&mut v, &mut fx);
    let x = stem_x(&v, 0.0, &notes(&fx)[sel[0]]);
    let area = vel_area(&v);
    let y = area.y + area.h * 0.7;
    let px = (area.h - 8.0) * 12.0 / 126.0;
    gesture!(v, fx, down(x, y), (x, y - px), Mods::default());
    assert_eq!(vels(&fx, &sel), vec![74, 80, 86]);
    match &v.drag {
        None => {}
        o => panic!("{o:?}"),
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn hits_take_one_velocity_from_a_double_clicked_stem() {
    let (mut fx, mut v) = beat_fx("hits-same");
    assert!(v.geo.hits);
    v.sel = vec![0, 1, 2];
    let sel = v.selection().to_vec();
    assert!(sel.len() >= 2, "{sel:?}");
    let n = notes(&fx)[sel[0]];
    let c = fx.clip(BEAT);
    let x = stem_x(&v, c.start, &n);
    let out = gesture!(
        v,
        fx,
        dbl(x, vel_y(&v, 77)),
        (x, vel_y(&v, 77)),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    assert!(
        vels(&fx, &sel).iter().all(|&v| v == 77),
        "{:?}",
        vels(&fx, &sel)
    );
    assert_eq!(v.hit_vel, 77, "the next new hit takes it too");
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn all_drums_take_one_velocity_from_a_double_clicked_stem() {
    let d = tmpdir("kit-same");
    let mut fx = demo(&d);
    drum_track(&mut fx, 5, "KICK", 4, Some(61));
    drum_track(&mut fx, 6, "SNARE", 5, Some(62));
    for (id, v) in [(61, 90u8), (62, 70)] {
        let mut c = fx.clip(id);
        c.midi_mut().unwrap().notes = vec![
            Note(4.0, 0.25, 60, v, 0),
            Note(5.0, 0.25, 60, v - 20, 0),
            Note(6.0, 0.25, 60, v - 10, 0),
        ];
        fx.apply(&[Action::Op(Op::SetClip { clip: c })]);
    }
    fx.ui.edit_clip = Some(61);
    fx.ui.track = Some(5);
    let mut v = view(&fx);
    v.kit = true;
    let mut out = Vec::new();
    v.mouse(&down(1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    assert!(v.geo.hits && v.kit);
    v.sel = vec![0, 2];
    let c = fx.clip(61);
    let x = stem_x(&v, c.start, &c.midi().unwrap().notes[2]);
    let out = gesture!(
        v,
        fx,
        dbl(x, vel_y(&v, 101)),
        (x, vel_y(&v, 33)),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1, "one undo step");
    let k: Vec<u8> = fx
        .clip(61)
        .midi()
        .unwrap()
        .notes
        .iter()
        .map(|n| n.3)
        .collect();
    assert_eq!(k, vec![33, 70, 33]);
    let s: Vec<u8> = fx
        .clip(62)
        .midi()
        .unwrap()
        .notes
        .iter()
        .map(|n| n.3)
        .collect();
    assert_eq!(s, vec![70, 50, 60], "the other track's hits stay");
    let _ = std::fs::remove_dir_all(d);
}

// ----- VELOCITY > SET... -----

fn typed(v: &mut EditView, fx: &mut Fx, t: &str) {
    for ch in t.chars() {
        key(v, fx, text(&ch.to_string()));
    }
}

#[test]
fn set_dots_types_one_velocity_for_the_selection() {
    let d = tmpdir("vel-set");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let sel = chord(&mut v, &mut fx);
    // The note menu's VELOCITY has SET... beside the values.
    let (x, y) = note_at(&v, &fx, sel[0]);
    let mut out = Vec::new();
    v.open_note_menu(x, y, &fx.ctx(), &mut out);
    let labels = all_labels(&v.note_menu.as_ref().unwrap().rows);
    assert!(labels.iter().any(|l| l == "SET..."), "{labels:?}");
    let mut out = Vec::new();
    v.note_menu_out(
        crate::ui::menu::Out::Pick(notemenu::NoteAct::VelAsk),
        &fx.ctx(),
        &mut out,
    );
    assert!(v.note_menu.is_none());
    assert!(v.typing(), "the box takes the keys");
    assert_eq!(
        v.vel_entry.as_ref().unwrap().0.text(),
        "62",
        "the first one's"
    );
    // Letters stay out; typing replaces the value; Enter sets all.
    typed(&mut v, &mut fx, "1a0");
    assert_eq!(v.vel_entry.as_ref().unwrap().0.text(), "10");
    typed(&mut v, &mut fx, "5");
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Enter));
    assert_eq!(ops(&out).len(), 1, "one undo step");
    assert!(v.vel_entry.is_none());
    assert_eq!(vels(&fx, &sel), vec![105, 105, 105]);
    // Shared now: it opens on 105; the arrows step it (Shift by ten).
    v.open_vel_entry(None, &fx.ctx(), &mut Vec::new());
    assert_eq!(v.vel_entry.as_ref().unwrap().0.text(), "105");
    key(&mut v, &mut fx, KeyEvent::key(Key::Up));
    key(&mut v, &mut fx, kshift(KeyEvent::key(Key::Down)));
    key(&mut v, &mut fx, KeyEvent::key(Key::Down));
    assert_eq!(v.vel_entry.as_ref().unwrap().0.text(), "95");
    key(&mut v, &mut fx, kshift(KeyEvent::key(Key::Up)));
    key(&mut v, &mut fx, kshift(KeyEvent::key(Key::Up)));
    key(&mut v, &mut fx, kshift(KeyEvent::key(Key::Up)));
    key(&mut v, &mut fx, kshift(KeyEvent::key(Key::Up)));
    assert_eq!(
        v.vel_entry.as_ref().unwrap().0.text(),
        "127",
        "kept in range"
    );
    // Escape: nothing changes.
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Escape));
    assert!(ops(&out).is_empty());
    assert!(v.vel_entry.is_none());
    assert_eq!(vels(&fx, &sel), vec![105, 105, 105]);
    // Out of range: a message, the box stays.
    v.open_vel_entry(None, &fx.ctx(), &mut Vec::new());
    typed(&mut v, &mut fx, "0");
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Enter));
    assert!(ops(&out).is_empty());
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.contains("1 to 127"))));
    assert!(v.vel_entry.is_some());
    // A click away closes it without a change.
    let mut out = Vec::new();
    v.mouse(&down(5.0, 300.0), VIEW, &fx.ctx(), &mut out);
    assert!(v.vel_entry.is_none());
    assert!(ops(&out).is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_right_click_in_the_velocity_lane_opens_velocity_in_hits() {
    let (mut fx, mut v) = beat_fx("hits-set");
    let area = vel_area(&v);
    // Nothing selected: a hint, no menu.
    let mut out = Vec::new();
    v.mouse(&right(area.cx(), area.cy()), VIEW, &fx.ctx(), &mut out);
    assert!(v.note_menu.is_none());
    v.sel = vec![0, 1, 2];
    let mut out = Vec::new();
    v.mouse(&right(area.cx(), area.cy()), VIEW, &fx.ctx(), &mut out);
    let labels = all_labels(&v.note_menu.as_ref().expect("the VELOCITY menu").rows);
    assert!(labels.iter().any(|l| l == "SET..."), "{labels:?}");
    let mut out = Vec::new();
    v.note_menu_out(
        crate::ui::menu::Out::Pick(notemenu::NoteAct::VelAsk),
        &fx.ctx(),
        &mut out,
    );
    typed(&mut v, &mut fx, "44");
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Enter));
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(vels(&fx, &[0, 1, 2]), vec![44, 44, 44]);
    assert_eq!(v.hit_vel, 44);
    // The chips set too (32 / 64 / 96 / 127).
    let mut out = Vec::new();
    v.note_menu_out(
        crate::ui::menu::Out::Pick(notemenu::NoteAct::VelSet(96)),
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert_eq!(vels(&fx, &[0, 1, 2]), vec![96, 96, 96]);
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

// ----- the lanes one by one -----

fn lane_hs(v: &EditView) -> Vec<f32> {
    v.geo.lanes.iter().map(|l| l.2.h).collect()
}

#[test]
fn a_lanes_top_edge_sizes_that_lane_alone_and_the_track_keeps_it() {
    let d = tmpdir("lane-one");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let h0 = lane_hs(&v);
    assert_eq!(h0.len(), 4, "VEL, MOD, PITCH, K2: {:?}", v.geo.lanes);
    let roll0 = v.geo.roll.h;
    // The edge over the second lane (CC 1), up by 40.
    let top = v.geo.lanes[1].1.y;
    let x = v.geo.roll.cx();
    assert_eq!(v.on_edge(x, top), Some(1));
    assert!(v.on_edge(x, top + 10.0).is_none());
    let out = gesture!(v, fx, down(x, top), (x, top - 40.0), Mods::default());
    let o = ops(&out);
    assert!(
        matches!(o[..], [Op::SetTrack { id: 2, field: TrackField::LaneH(1, h) }] if (*h as f32 - (h0[1] + 40.0)).abs() <= 1.0),
        "{o:?}"
    );
    assert!(!o[0].undoable(), "not an undo step");
    let v2 = view(&fx);
    let h1 = lane_hs(&v2);
    assert!((h1[1] - (h0[1] + 40.0)).abs() <= 1.0, "{h1:?}");
    assert!(
        (h1[0] - h0[0]).abs() < 0.5 && (h1[2] - h0[2]).abs() < 0.5,
        "{h1:?}"
    );
    assert!((v2.geo.roll.h - (roll0 - 40.0)).abs() <= 1.0);
    // The lanes stack without gaps.
    for w in v2.geo.lanes.windows(2) {
        assert!((w[0].2.bottom() - w[1].2.y).abs() < 0.01);
    }
    // The line over the lanes still sizes them together: the own one
    // scales with the rest.
    let mut v = v2;
    let total: f32 = h1.iter().sum();
    let y = v.geo.roll.bottom();
    let out = gesture!(v, fx, down(x, y), (x, y - 60.0), Mods::default());
    assert_eq!(ops(&out).len(), 2, "the shared height and the own one");
    let v = view(&fx);
    let h2 = lane_hs(&v);
    let t2: f32 = h2.iter().sum();
    assert!((t2 - (total + 60.0)).abs() <= 2.0, "{t2} vs {total}");
    assert!(h2[1] > h2[0] + 30.0, "{h2:?}");
    // Saved with the project; a project from before has none.
    let j = serde_json::to_string(&fx.p).unwrap();
    assert!(j.contains("lane_hs"));
    let back: Project = serde_json::from_str(&j).unwrap();
    assert_eq!(
        back.track(2).unwrap().x.lane_hs,
        fx.p.track(2).unwrap().x.lane_hs
    );
    let plain = serde_json::to_string(fx.p.track(1).unwrap().as_ref()).unwrap();
    assert!(!plain.contains("lane_hs"), "{plain}");
    let old: Track = serde_json::from_str(&plain).unwrap();
    assert!(old.x.lane_hs.is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_double_click_on_an_edge_gives_the_shared_height_back() {
    let d = tmpdir("lane-reset");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let h0 = lane_hs(&v);
    let x = v.geo.roll.cx();
    let top = v.geo.lanes[2].1.y;
    gesture!(v, fx, down(x, top), (x, top - 30.0), Mods::default());
    assert!(fx.p.track(2).unwrap().x.lane_h(CC_PITCHBEND) > 0);
    let mut v = view(&fx);
    let top = v.geo.lanes[2].1.y;
    // A click without a move changes nothing.
    let out = gesture!(v, fx, down(x, top), (x, top), Mods::default());
    assert!(ops(&out).is_empty(), "{out:?}");
    let out = gesture!(v, fx, dbl(x, top), (x, top), Mods::default());
    let o = ops(&out);
    assert!(
        matches!(
            o[..],
            [Op::SetTrack {
                field: TrackField::LaneH(CC_PITCHBEND, 0),
                ..
            }]
        ),
        "{o:?}"
    );
    let v = view(&fx);
    let h1 = lane_hs(&v);
    for (a, b) in h0.iter().zip(&h1) {
        assert!((a - b).abs() < 0.5, "{h0:?} vs {h1:?}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn alt_on_the_line_sizes_the_first_lane_and_a_double_click_resets_all() {
    let d = tmpdir("lane-alt");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let h0 = lane_hs(&v);
    let x = v.geo.roll.cx();
    let y = v.geo.roll.bottom();
    let out = gesture!(
        v,
        fx,
        with(down(x, y), false, false, true),
        (x, y - 50.0),
        ALT
    );
    assert!(
        matches!(
            ops(&out)[..],
            [Op::SetTrack {
                field: TrackField::LaneH(LANE_VEL, _),
                ..
            }]
        ),
        "{out:?}"
    );
    let mut v = view(&fx);
    let h1 = lane_hs(&v);
    assert!((h1[0] - (h0[0] + 50.0)).abs() <= 1.0, "{h1:?}");
    assert!((h1[1] - h0[1]).abs() < 0.5);
    // And the line sized: then a double-click on it, the defaults.
    let y = v.geo.roll.bottom();
    gesture!(v, fx, down(x, y), (x, y + 20.0), Mods::default());
    let mut v = view(&fx);
    let y = v.geo.roll.bottom();
    let out = gesture!(v, fx, dbl(x, y), (x, y), Mods::default());
    assert!(ops(&out).len() >= 2, "{out:?}");
    let t = fx.p.track(2).unwrap();
    assert_eq!((t.x.lanes_h, t.x.lane_hs.len()), (0, 0));
    let v = view(&fx);
    let h2 = lane_hs(&v);
    for (a, b) in h0.iter().zip(&h2) {
        assert!((a - b).abs() < 0.5, "{h0:?} vs {h2:?}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_lane_is_never_so_tall_the_roll_goes_or_under_the_least() {
    let d = tmpdir("lane-max");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let x = v.geo.roll.cx();
    let top = v.geo.lanes[1].1.y;
    gesture!(v, fx, down(x, top), (x, -3000.0), Mods::default());
    let mut v = view(&fx);
    let rest = v.geo.r.bottom() - v.geo.roll.y;
    let total: f32 = lane_hs(&v).iter().sum();
    assert!(total <= rest * 0.75 + 1.0, "{total} of {rest}");
    assert!(v.geo.roll.h > 100.0);
    let top = v.geo.lanes[1].1.y;
    gesture!(v, fx, down(x, top), (x, 3000.0), Mods::default());
    let v = view(&fx);
    assert!((lane_hs(&v)[1] - 26.0).abs() <= 1.0, "{:?}", lane_hs(&v));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_drum_lane_double_click_resets_and_a_click_keeps_the_default() {
    let (mut fx, mut v) = beat_fx("lanes-drum19");
    let (x, y) = (v.geo.roll.cx(), v.geo.roll.bottom());
    // A click on the line without a move saves nothing (1.7.0 kept the
    // default height in the track).
    let out = gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert!(ops(&out).is_empty(), "{out:?}");
    assert_eq!(fx.p.track(3).unwrap().x.lanes_h, 0);
    let h0 = vel_area(&v).h;
    gesture!(v, fx, down(x, y), (x, y - 40.0), Mods::default());
    assert!(fx.p.track(3).unwrap().x.lanes_h > 0);
    let mut v = view(&fx);
    let y = v.geo.roll.bottom();
    assert!(v.on_edge(x, y).is_none(), "one lane: only the line");
    gesture!(v, fx, dbl(x, y), (x, y), Mods::default());
    assert_eq!(fx.p.track(3).unwrap().x.lanes_h, 0);
    let v = view(&fx);
    assert!((vel_area(&v).h - h0).abs() < 0.5);
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

// ----- pictures -----

/// `NIRUDAW_SHOTS=<dir> cargo test edit19_shots`: the VELOCITY SET...
/// box, a double-clicked stem's readout, the lanes sized one by one with
/// an edge under the pointer, and HITS' VELOCITY menu.
#[test]
fn edit19_shots() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    let d = tmpdir("edit19-shots");
    let (w, h) = (1366.0, 768.0);
    let r = R::new(0.0, 41.0, w, h - 65.0);
    let shot = |v: &mut EditView, fx: &Fx, name: &str| {
        crate::ui::edmix_tests::shot(v, fx, w, h, 1.0, &out.join(name));
    };
    let send = |v: &mut EditView, fx: &mut Fx, m: Mouse| {
        let mut o = Vec::new();
        v.mouse(&m, r, &fx.ctx(), &mut o);
        fx.apply(&o);
    };
    let mut fx = demo(&d);
    let mut v = crate::ui::edmix_tests::edit_on(&mut fx, MELODY, w, h);
    // Select the first two bars' notes.
    let m = down(v.x_of(0.0) + 2.0, v.y_of(80));
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Drag, v.x_of(7.8), v.y_of(40));
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Up { button: 1 }, v.x_of(7.8), v.y_of(40));
    send(&mut v, &mut fx, m);
    assert!(v.selection().len() > 3);
    // A double-clicked stem dragged: one velocity, VEL 96.
    let n = notes(&fx)[v.selection()[0]];
    let x = stem_x(&v, 0.0, &n);
    let m = dbl(x, vel_y(&v, 80));
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Drag, x, vel_y(&v, 96));
    send(&mut v, &mut fx, m);
    shot(&mut v, &fx, "edit19-vel-same-drag.png");
    let m = ms(MouseEv::Up { button: 1 }, x, vel_y(&v, 96));
    send(&mut v, &mut fx, m);
    // VELOCITY > SET... with 112 typed.
    let (nx, ny) = {
        let c = fx.clip(MELODY);
        let n = c.midi().unwrap().notes[v.selection()[0]];
        let rr = v.note_rect(c.start, &n);
        (rr.x + 4.0, rr.cy())
    };
    let mut o = Vec::new();
    v.open_note_menu(nx, ny, &fx.ctx(), &mut o);
    v.note_menu_out(
        crate::ui::menu::Out::Pick(notemenu::NoteAct::VelAsk),
        &fx.ctx(),
        &mut o,
    );
    for ch in ["1", "1", "2"] {
        let mut o = Vec::new();
        v.key(&text(ch), &fx.ctx(), &mut o);
    }
    shot(&mut v, &fx, "edit19-vel-set-entry.png");
    let mut o = Vec::new();
    v.key(&KeyEvent::key(Key::Enter), &fx.ctx(), &mut o);
    fx.apply(&o);
    // The lanes one by one: MOD taller, PITCH lower, the pointer on the
    // edge over PITCH.
    let x = v.geo.roll.cx();
    let top = v.geo.lanes[1].1.y;
    let m = down(x, top);
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Drag, x, top - 70.0);
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Up { button: 1 }, x, top - 70.0);
    send(&mut v, &mut fx, m);
    let top = v.geo.lanes[2].1.y;
    let m = down(x, top);
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Drag, x, top + 20.0);
    send(&mut v, &mut fx, m);
    let m = ms(MouseEv::Up { button: 1 }, x, top + 20.0);
    send(&mut v, &mut fx, m);
    let top = v.geo.lanes[2].1.y;
    let m = ms(MouseEv::Move, x + 200.0, top + 1.0);
    send(&mut v, &mut fx, m);
    shot(&mut v, &fx, "edit19-lanes-one-by-one.png");
    // HITS: the VELOCITY menu from a right click in its lane.
    fx.ui.edit_clip = Some(BEAT);
    fx.ui.track = Some(3);
    let mut v = crate::ui::edmix_tests::edit_on(&mut fx, BEAT, w, h);
    v.sel = (0..6).collect();
    let a = vel_area(&v);
    let m = right(a.x + 300.0, a.y + 10.0);
    send(&mut v, &mut fx, m);
    shot(&mut v, &fx, "edit19-hits-velocity-menu.png");
    let _ = std::fs::remove_dir_all(d);
}
