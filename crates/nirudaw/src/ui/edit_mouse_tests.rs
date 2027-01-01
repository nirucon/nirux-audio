//! 1.7.0 edit: tests of the mouse selection and velocity gestures of the
//! Edit view (band select in DRAW, relative velocity drags, selection in
//! HITS, the new-hit velocity, ALL DRUMS' velocity lane, the lanes'
//! height, pushing hits off the grid).
use super::*;
use crate::ops::TrackField;

const CTRL: Mods = Mods {
    shift: false,
    ctrl: true,
    alt: false,
};
const CTRL_SHIFT: Mods = Mods {
    shift: true,
    ctrl: true,
    alt: false,
};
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

fn press(x: f32, y: f32, m: Mods) -> Mouse {
    with(down(x, y), m.shift, m.ctrl, m.alt)
}

fn sel_keys(v: &EditView, fx: &Fx) -> Vec<u8> {
    let n = notes(fx);
    let mut k: Vec<u8> = v.selection().iter().map(|&i| n[i].2).collect();
    k.sort_unstable();
    k
}

/// The velocity lane's area.
fn vel_area(v: &EditView) -> R {
    v.geo
        .lanes
        .iter()
        .find(|l| l.0 == LANE_VEL)
        .expect("a velocity lane")
        .2
}

/// The x of note `i`'s velocity stem (of a clip starting at `start`).
fn stem_x(v: &EditView, start: f64, n: &Note) -> f32 {
    v.x_of(start + n.0).round() + 1.0
}

/// Pixels in the velocity lane for `d` velocity steps.
fn vel_px(v: &EditView, d: f32) -> f32 {
    (vel_area(v).h - 8.0) * d / 126.0
}

#[test]
fn ctrl_drag_selects_in_draw_mode_and_a_click_still_draws() {
    let d = tmpdir("band-draw");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    // A new clip opens in DRAW (the frame's `set_draw_mode`).
    v.set_draw_mode(true);
    assert!(v.draw_mode);
    let before = notes(&fx).len();
    // Ctrl+drag around the first bar's chord: a band, no note drawn.
    let out = gesture!(
        v,
        fx,
        press(v.x_of(0.0) + 2.0, v.y_of(58), CTRL),
        (v.x_of(0.5), v.y_of(49)),
        CTRL,
    );
    assert!(ops(&out).is_empty(), "{out:?}");
    assert_eq!(sel_keys(&v, &fx), vec![50, 53, 57]);
    // Ctrl+Shift+drag adds the second bar's chord.
    gesture!(
        v,
        fx,
        press(v.x_of(4.0) + 2.0, v.y_of(54), CTRL_SHIFT),
        (v.x_of(4.5), v.y_of(45)),
        CTRL_SHIFT,
    );
    assert_eq!(sel_keys(&v, &fx), vec![46, 50, 50, 53, 53, 57]);
    // In DRAW Shift+drag adds too (the third bar's chord).
    gesture!(
        v,
        fx,
        press(v.x_of(8.0) + 2.0, v.y_of(62), SHIFT),
        (v.x_of(8.5), v.y_of(52)),
        SHIFT,
    );
    assert_eq!(v.selection().len(), 9);
    assert_eq!(notes(&fx).len(), before, "nothing drawn");
    // A Ctrl+click without a move (under 3 px) changes nothing.
    let sel = v.selection().to_vec();
    let (x, y) = (v.x_of(13.0), v.y_of(62));
    let out = gesture!(v, fx, press(x, y, CTRL), (x + 2.0, y + 1.0), CTRL);
    assert!(ops(&out).is_empty());
    assert_eq!(v.selection(), &sel[..]);
    assert!(v.drag.is_none());
    // Dragging a selected note moves the whole selection.
    let first = v.selection()[0];
    let (nx, ny) = note_at(&v, &fx, first);
    let moved: Vec<Note> = v.selection().iter().map(|&i| notes(&fx)[i]).collect();
    let out = gesture!(v, fx, down(nx, ny), (nx + v.ppb, ny), Mods::default());
    assert_eq!(ops(&out).len(), 1);
    let now = notes(&fx);
    for n in &moved {
        assert!(
            now.iter()
                .any(|m| (m.0 - n.0 - 1.0).abs() < 1e-9 && m.2 == n.2 && m.3 == n.3),
            "{n:?} one beat later"
        );
    }
    // A plain click on empty space still draws.
    let (x, y) = (v.x_of(14.0) + 2.0, v.y_of(62) + 2.0);
    let out = gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(notes(&fx).len(), before + 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn ctrl_click_on_a_note_still_splits_in_draw_mode() {
    let d = tmpdir("split-draw");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    v.set_draw_mode(true);
    let n0 = notes(&fx).len();
    // The drone's first note is 32 beats long; MELODY's chord at beat 0
    // is 3.75: split it at beat 2.
    let i = notes(&fx)
        .iter()
        .position(|n| n.0 == 0.0 && n.2 == 50)
        .unwrap();
    let (_, y) = note_at(&v, &fx, i);
    let x = v.x_of(2.0) + 1.0;
    let out = gesture!(v, fx, press(x, y, CTRL), (x, y), CTRL);
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(notes(&fx).len(), n0 + 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_stem_drag_moves_the_selected_velocities_together() {
    let d = tmpdir("vel-rel");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    // Select the first chord (62, 68, 74).
    gesture!(
        v,
        fx,
        down(v.x_of(0.0) + 2.0, v.y_of(58)),
        (v.x_of(0.5), v.y_of(49)),
        Mods::default(),
    );
    let sel = v.selection().to_vec();
    let vels = |fx: &Fx| -> Vec<u8> { sel.iter().map(|&i| notes(fx)[i].3).collect() };
    assert_eq!(vels(&fx), vec![62, 68, 74]);
    let area = vel_area(&v);
    let n = notes(&fx)[sel[0]];
    let x = stem_x(&v, 0.0, &n);
    let y = area.y + area.h * 0.7;
    // Up by 12 steps: all three, one undo step, a readout on the way.
    let mut out = Vec::new();
    v.mouse(&down(x, y), VIEW, &fx.ctx(), &mut out);
    let y1 = y - vel_px(&v, 12.0);
    v.mouse(&ms(MouseEv::Drag, x, y1), VIEW, &fx.ctx(), &mut out);
    match &v.drag {
        Some(Drag::VelRel {
            shown: Some((t, lo, hi)),
            ..
        }) => assert_eq!((t.as_str(), *lo, *hi), ("+12", 74, 86)),
        o => panic!("a velocity drag: {o:?}"),
    }
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, x, y1),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert_eq!(ops(&out).len(), 1, "one undo step");
    assert_eq!(vels(&fx), vec![74, 80, 86]);
    assert_eq!(v.last_vel, 74, "the grabbed note's (the first)");
    // Far up: cut at 127 with the differences kept.
    let x = stem_x(&v, 0.0, &notes(&fx)[sel[0]]);
    gesture!(
        v,
        fx,
        down(x, area.bottom() - 2.0),
        (x, area.y - 300.0),
        Mods::default(),
    );
    assert_eq!(vels(&fx), vec![115, 121, 127]);
    // Shift: a quarter as fast (40 px worth of 40 steps: 10).
    let x = stem_x(&v, 0.0, &notes(&fx)[sel[0]]);
    let y = area.y + area.h * 0.5;
    gesture!(v, fx, down(x, y), (x, y + vel_px(&v, 40.0)), SHIFT);
    assert_eq!(vels(&fx), vec![105, 111, 117]);
    // Alt: spread around their average (111): down by 32 steps halves
    // the differences.
    gesture!(v, fx, down(x, y), (x, y + vel_px(&v, 32.0)), ALT);
    assert_eq!(vels(&fx), vec![108, 111, 114]);
    // No selection: only the grabbed note.
    v.sel.clear();
    let i = notes(&fx)
        .iter()
        .position(|n| n.0 == 1.0 && n.2 == 72)
        .unwrap();
    let before = notes(&fx);
    let x = stem_x(&v, 0.0, &before[i]);
    gesture!(
        v,
        fx,
        down(x, y),
        (x, y - vel_px(&v, 10.0)),
        Mods::default()
    );
    let after = notes(&fx);
    assert_eq!(after[i].3, before[i].3 + 10);
    let changed = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| a.3 != b.3)
        .count();
    assert_eq!(changed, 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn ctrl_drag_in_the_velocity_lane_selects_by_time_and_elsewhere_paints() {
    let d = tmpdir("vel-band");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let area = vel_area(&v);
    let y = area.cy();
    let out = gesture!(v, fx, press(v.x_of(3.9), y, CTRL), (v.x_of(4.1), y), CTRL);
    assert!(ops(&out).is_empty());
    assert_eq!(sel_keys(&v, &fx), vec![46, 50, 53, 65]);
    // Ctrl+Shift adds the notes at beat 8.
    gesture!(
        v,
        fx,
        press(v.x_of(7.9), y, CTRL_SHIFT),
        (v.x_of(8.1), y),
        CTRL_SHIFT
    );
    assert_eq!(v.selection().len(), 8);
    // A press away from the stems paints (the selected notes only).
    v.sel.clear();
    let out = gesture!(
        v,
        fx,
        down(v.x_of(0.7), area.y + 4.0),
        (v.x_of(1.3), area.y + 4.0),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    let n = notes(&fx);
    let hit = n.iter().find(|n| n.0 == 1.0 && n.2 == 72).unwrap();
    assert_eq!(hit.3, 127);
    assert_eq!(n.iter().find(|n| n.0 == 1.5).unwrap().3, 70, "only beat 1");
    let _ = std::fs::remove_dir_all(d);
}

// ----- HITS -----

#[test]
fn hits_are_selected_with_the_mouse_and_moved_by_cells() {
    let (mut fx, mut v) = beat_fx("hits-sel");
    let grid = fx.ui.grid;
    // Ctrl+drag over the kick and snare rows, beats 16..18.
    let a = cell(&v, &fx, 3, 38, 16.0);
    let b = cell(&v, &fx, 3, 36, 18.0);
    let out = gesture!(v, fx, press(a.0, a.1, CTRL), b, CTRL);
    assert!(ops(&out).is_empty(), "{out:?}");
    let n = notes(&fx);
    let mut got: Vec<(f64, u8)> = v.selection().iter().map(|&i| (n[i].0, n[i].2)).collect();
    got.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // Kicks at 0 and 2 and the snare... 37 (between) has none; the
    // snare's first is at 2.
    assert_eq!(got, vec![(0.0, 36), (2.0, 36), (2.0, 38)]);
    // Ctrl+click on a selected hit takes it out, on another adds it.
    let (x, y) = cell(&v, &fx, 3, 38, 18.0);
    gesture!(v, fx, press(x, y, CTRL), (x, y), CTRL);
    assert_eq!(v.selection().len(), 2);
    let (x, y) = cell(&v, &fx, 3, 36, 20.0);
    gesture!(v, fx, press(x, y, CTRL), (x, y), CTRL);
    assert_eq!(v.selection().len(), 3);
    // Ctrl+Shift+drag adds a band.
    let a = cell(&v, &fx, 3, 38, 21.9);
    let b = cell(&v, &fx, 3, 38, 22.1);
    gesture!(v, fx, press(a.0, a.1, CTRL_SHIFT), b, CTRL_SHIFT);
    assert_eq!(v.selection().len(), 4);
    let sel_before: Vec<Note> = v.selection().iter().map(|&i| notes(&fx)[i]).collect();
    // Drag a selected hit two cells later: the selection moves.
    let (x, y) = cell(&v, &fx, 3, 36, 16.0);
    let out = gesture!(
        v,
        fx,
        down(x, y),
        (x + 2.0 * grid as f32 * v.ppb, y),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    let now = notes(&fx);
    for n in &sel_before {
        assert!(
            now.iter()
                .any(|m| (m.0 - n.0 - 2.0 * grid).abs() < 1e-9 && m.2 == n.2),
            "{n:?} moved"
        );
    }
    assert_eq!(v.selection().len(), 4, "still selected");
    // Alt+drag copies them one row... a cell back: the originals stay.
    let count = now.len();
    let first = v.selection()[0];
    let f = now[first];
    let (x, y) = cell(&v, &fx, 3, f.2, 16.0 + f.0);
    let out = gesture!(v, fx, press(x, y, ALT), (x - grid as f32 * v.ppb, y), ALT);
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(notes(&fx).len(), count + 4);
    // The velocity lane's Ctrl+Up and the arrows act on the selection.
    let s: Vec<usize> = v.selection().to_vec();
    let before = notes(&fx);
    key(&mut v, &mut fx, kctrl(KeyEvent::key(Key::Up)));
    let after = notes(&fx);
    for (i, (a, b)) in before.iter().zip(&after).enumerate() {
        if s.contains(&i) {
            assert_eq!(b.3, (a.3 + 8).min(127));
        } else {
            assert_eq!(a.3, b.3);
        }
    }
    // A plain click on a selected hit (no move) still deletes it.
    let count = notes(&fx).len();
    let i = v.selection()[0];
    let h = notes(&fx)[i];
    let (x, y) = cell(&v, &fx, 3, h.2, 16.0 + h.0);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(notes(&fx).len(), count - 1);
    assert_eq!(v.selection().len(), 3, "the others stay selected");
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn a_new_hit_before_the_selection_keeps_it_on_its_hits() {
    let (mut fx, mut v) = beat_fx("hits-keep");
    let (x, y) = cell(&v, &fx, 3, 38, 22.0);
    gesture!(v, fx, press(x, y, CTRL), (x, y), CTRL);
    let picked = notes(&fx)[v.selection()[0]];
    // A new hit at the start (before it in the take).
    let (x, y) = cell(&v, &fx, 3, 37, 16.0);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(notes(&fx)[v.selection()[0]], picked);
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn the_vel_chip_and_the_lane_set_a_new_hits_velocity() {
    let (mut fx, mut v) = beat_fx("hits-vel");
    let chip = v
        .geo
        .items
        .iter()
        .find(|i| i.0 == Hw::HitVel)
        .expect("VEL")
        .1;
    let mut out = Vec::new();
    v.mouse(
        &ms(MouseEv::Wheel { dx: 0.0, dy: 1.0 }, chip.cx(), chip.cy()),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert_eq!(v.hit_vel, 104);
    let (x, y) = cell(&v, &fx, 3, 37, 17.0);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(hits_of(&fx, BEAT, 37)[0].3, 104);
    // Dragging the chip down lowers it.
    gesture!(
        v,
        fx,
        down(chip.cx(), chip.cy()),
        (chip.cx(), chip.cy() + 30.0),
        Mods::default()
    );
    assert!(v.hit_vel < 104 && v.hit_vel > 60, "{}", v.hit_vel);
    // Painting the lane: the last velocity set is the next hit's.
    let area = vel_area(&v);
    let bx = v.x_of(17.6);
    gesture!(
        v,
        fx,
        down(bx, area.bottom() - 4.0),
        (bx, area.bottom() - 4.0),
        Mods::default()
    );
    assert_eq!(v.hit_vel, 1);
    let (x, y) = cell(&v, &fx, 3, 37, 19.0);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(hits_of(&fx, BEAT, 37)[1].3, 1);
    // Alt+click still accents (127).
    let (x, y) = cell(&v, &fx, 3, 37, 20.0);
    gesture!(v, fx, press(x, y, ALT), (x, y), ALT);
    assert_eq!(hits_of(&fx, BEAT, 37)[2].3, crate::ui::drum::ACCENT_VEL);
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

// 1.17 human velocities
/// New hits start on VEL HUMAN: a player's velocity by drum and place
/// (the same for the same clip every time); hits already there never
/// change; a click on VEL gives a fixed velocity (VEL 100).
#[test]
fn new_hits_get_human_velocities_and_old_ones_stay() {
    let draw = |name: &str| {
        let (mut fx, mut v) = beat_fx(name);
        assert!(v.vel_human, "VEL HUMAN at the start");
        let before = notes(&fx);
        // Empty cells: the kick on beat 2 and on a 16th, the snare on the
        // backbeat (beat 2) and on a 16th.
        for (key, beat) in [(36, 17.0), (36, 16.25), (38, 17.0), (38, 16.25)] {
            let (x, y) = cell(&v, &fx, 3, key, beat);
            gesture!(v, fx, down(x, y), (x, y), Mods::default());
        }
        let after = notes(&fx);
        for n in &before {
            assert!(after.contains(n), "an old hit changed: {n:?}");
        }
        let vel = |k: u8, b: f64| {
            after
                .iter()
                .find(|n| n.2 == k && (n.0 - (b - 16.0)).abs() < 0.01 && !before.contains(n))
                .map(|n| n.3)
                .unwrap_or_else(|| panic!("no new hit {k} at {b}"))
        };
        let got = [vel(36, 17.0), vel(36, 16.25), vel(38, 17.0), vel(38, 16.25)];
        let _ = std::fs::remove_dir_all(fx.dir.clone());
        (got, v)
    };
    let (a, _) = draw("hits-human-a");
    let (b, _) = draw("hits-human-b");
    assert_eq!(a, b, "the same clip gets the same velocities");
    assert!(a.iter().any(|&x| x != a[0]), "not one flat velocity: {a:?}");
    assert!(a[0] > a[1], "the kick on the beat is firmer: {a:?}");
    assert!(a[2] > a[3], "the backbeat snare is firmer: {a:?}");
    // A click on VEL: a fixed velocity.
    let (mut fx, mut v) = beat_fx("hits-human-c");
    let chip = v
        .geo
        .items
        .iter()
        .find(|i| i.0 == Hw::HitVel)
        .expect("VEL")
        .1;
    gesture!(
        v,
        fx,
        down(chip.cx(), chip.cy()),
        (chip.cx(), chip.cy()),
        Mods::default()
    );
    assert!(!v.vel_human);
    let (x, y) = cell(&v, &fx, 3, 36, 17.25);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert!(notes(&fx)
        .iter()
        .any(|n| n.2 == 36 && (n.0 - 1.25).abs() < 0.01 && n.3 == 100));
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn alt_arrows_push_and_pull_hits_off_the_grid() {
    let (mut fx, mut v) = beat_fx("hits-nudge");
    let (x, y) = cell(&v, &fx, 3, 38, 18.0);
    gesture!(v, fx, press(x, y, CTRL), (x, y), CTRL);
    let i = v.selection()[0];
    assert_eq!(notes(&fx)[i].0, 2.0);
    let len = notes(&fx)[i].1;
    key(&mut v, &mut fx, kalt(KeyEvent::key(Key::Right)));
    let n = notes(&fx)[v.selection()[0]];
    assert!((n.0 - (2.0 + 1.0 / 32.0)).abs() < 1e-9, "{n:?}");
    assert_eq!(n.1, len, "the length stays");
    // Shift: 5 ms at 72 BPM.
    key(&mut v, &mut fx, kalt(kshift(KeyEvent::key(Key::Left))));
    let n = notes(&fx)[v.selection()[0]];
    let ms5 = 0.005 * 72.0 / 60.0;
    assert!((n.0 - (2.0 + 1.0 / 32.0 - ms5)).abs() < 1e-9, "{n:?}");
    // The hit off the grid is still found: a click on its cell deletes
    // it, and it still draws on its row.
    let before = hits_of(&fx, BEAT, 38).len();
    let mut v = view(&fx);
    let (x, y) = cell(&v, &fx, 3, 38, 18.0);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(hits_of(&fx, BEAT, 38).len(), before - 1);
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn all_drums_has_a_velocity_lane_over_its_clips_in_one_step() {
    let d = tmpdir("kit-vel");
    let mut fx = demo(&d);
    drum_track(&mut fx, 5, "KICK", 4, Some(61));
    drum_track(&mut fx, 6, "SNARE", 5, Some(62));
    // The second hits off BEAT's (NIRUDRUMS, in ALL DRUMS too) times.
    for (id, v, at) in [(61, 90u8, 8.0), (62, 70, 9.25)] {
        let mut c = fx.clip(id);
        c.midi_mut().unwrap().notes = vec![Note(4.0, 0.25, 60, v, 0), Note(at, 0.25, 60, v, 0)];
        fx.apply(&[Action::Op(Op::SetClip { clip: c })]);
    }
    fx.ui.edit_clip = Some(61);
    fx.ui.track = Some(5);
    let mut v = view(&fx);
    v.kit = true;
    let mut out = Vec::new();
    v.mouse(&ms(MouseEv::Move, 1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    let mut out = Vec::new();
    v.mouse(&down(1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    assert!(v.geo.hits && v.kit);
    let area = vel_area(&v);
    // Paint the top over beat 20 (both tracks' first hits).
    let out = gesture!(
        v,
        fx,
        down(v.x_of(19.6), area.y + 4.0),
        (v.x_of(20.4), area.y + 4.0),
        Mods::default()
    );
    let o = ops(&out);
    assert_eq!(o.len(), 1, "{o:?}");
    assert!(matches!(o[0], Op::Batch { ops } if ops.len() >= 2), "{o:?}");
    assert_eq!(hits_of(&fx, 61, 60)[0].3, 127);
    assert_eq!(hits_of(&fx, 62, 60)[0].3, 127);
    assert_eq!(hits_of(&fx, 61, 60)[1].3, 90, "beat 24 untouched");
    // A Shift line over both bars.
    let out = gesture!(
        v,
        fx,
        press(v.x_of(19.9), area.bottom() - 4.0, SHIFT),
        (v.x_of(25.4), area.y + 4.0),
        SHIFT
    );
    assert_eq!(ops(&out).len(), 1);
    assert!(hits_of(&fx, 62, 60)[0].3 < 10);
    assert!(hits_of(&fx, 62, 60)[1].3 > 120);
    let kick = hits_of(&fx, 61, 60)[1].3;
    // A stem of the SNARE's (another track): only that hit moves.
    let sn = fx.clip(62);
    let n = sn.midi().unwrap().notes[1];
    let x = stem_x(&v, sn.start, &n);
    let y = area.cy();
    let before = n.3;
    let out = gesture!(
        v,
        fx,
        down(x, y),
        (x, y + vel_px(&v, 20.0)),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(hits_of(&fx, 62, 60)[1].3, before - 20);
    assert_eq!(hits_of(&fx, 61, 60)[1].3, kick);
    let _ = std::fs::remove_dir_all(d);
}

// ----- the lanes -----

#[test]
fn the_line_over_the_lanes_sizes_them_and_the_track_keeps_it() {
    let d = tmpdir("lanes-size");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let h0: f32 = v.geo.lanes.iter().map(|l| l.2.h).sum();
    let y = v.geo.roll.bottom();
    let x = v.geo.roll.cx();
    assert!(v.on_split(x, y));
    let out = gesture!(v, fx, down(x, y), (x, y - 80.0), Mods::default());
    let o = ops(&out);
    assert!(
        matches!(o[..], [Op::SetTrack { id: 2, field: TrackField::LanesH(h) }] if (*h as f32 - (h0 + 80.0)).abs() <= 1.0),
        "{o:?}"
    );
    assert!(!o[0].undoable(), "not an undo step");
    assert!(notes(&fx).len() > 10, "no note drawn");
    let mut v = view(&fx);
    let h1: f32 = v.geo.lanes.iter().map(|l| l.2.h).sum();
    assert!((h1 - (h0 + 80.0)).abs() <= 1.0, "{h1} vs {h0}");
    // Never so tall the roll goes: a quarter stays.
    gesture!(
        v,
        fx,
        down(x, v.geo.roll.bottom()),
        (x, -2000.0),
        Mods::default()
    );
    let v = view(&fx);
    assert!(v.geo.roll.h > 100.0, "{}", v.geo.roll.h);
    // Saved with the project; an old project (none) loads with 0.
    let j = serde_json::to_string(&fx.p).unwrap();
    assert!(j.contains("lanes_h"));
    let back: Project = serde_json::from_str(&j).unwrap();
    assert_eq!(
        back.track(2).unwrap().x.lanes_h,
        fx.p.track(2).unwrap().x.lanes_h
    );
    let plain = serde_json::to_string(fx.p.track(1).unwrap().as_ref()).unwrap();
    assert!(!plain.contains("lanes_h"), "{plain}");
    let old: Track = serde_json::from_str(&plain).unwrap();
    assert_eq!(old.x.lanes_h, 0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_drum_velocity_lane_is_sized_too() {
    let (mut fx, mut v) = beat_fx("lanes-drum");
    let h0 = vel_area(&v).h;
    let (x, y) = (v.geo.roll.cx(), v.geo.roll.bottom());
    assert!(v.on_split(x, y));
    gesture!(v, fx, down(x, y), (x, y - 40.0), Mods::default());
    let v = view(&fx);
    assert!((vel_area(&v).h - (h0 + 40.0)).abs() <= 1.0);
    assert!(fx.p.track(3).unwrap().x.lanes_h > 0);
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn a_drum_track_in_notes_shows_the_velocity_lane_alone() {
    let d = tmpdir("lanes-default");
    let mut fx = demo(&d);
    let mut t = fx.p.track(3).unwrap().as_ref().clone();
    t.drum.mode = HitsMode::Notes;
    fx.p.tracks[2] = Arc::new(t);
    fx.ui.edit_clip = Some(BEAT);
    let v0 = view(&fx);
    assert!(!v0.geo.hits);
    let mut v = view(&fx);
    let mut out = Vec::new();
    v.mouse(&down(1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    let ccs: Vec<u8> = v.geo.lanes.iter().map(|l| l.0).collect();
    assert_eq!(ccs, vec![LANE_VEL]);
    // A melody again: the usual lanes (and its own).
    fx.ui.edit_clip = Some(MELODY);
    let mut out = Vec::new();
    v.mouse(&down(1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    assert_eq!(&v.lanes[..3], &DEFAULT_LANES[..]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_hint_and_the_keys_follow_the_mode() {
    let (fx, mut v) = beat_fx("hints");
    assert!(v.hint(&fx.ctx()).contains("Ctrl+drag selects"));
    let k = v.keys(&fx.ctx());
    assert!(k.iter().any(|k| k.0.contains("Alt+Left")));
    assert!(k.iter().any(|k| k.0 == "Ctrl+click a hit"));
    let mut fx = fx;
    fx.ui.edit_clip = Some(MELODY);
    let mut out = Vec::new();
    v.mouse(&down(1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    v.draw_mode = true;
    assert!(v.hint(&fx.ctx()).starts_with("Click draws"));
    v.draw_mode = false;
    assert!(v.hint(&fx.ctx()).starts_with("Drag selects"));
    let area = vel_area(&v);
    v.hover = Some((area.cx(), area.cy()));
    assert!(v.hint(&fx.ctx()).contains("Drag a stem"));
    let k = v.keys(&fx.ctx());
    for want in [
        "Ctrl+click a note",
        "Ctrl+Shift+drag",
        "Drag a velocity stem",
        "Tab",
    ] {
        assert!(k.iter().any(|k| k.0 == want), "{want} in {k:?}");
    }
    let _ = std::fs::remove_dir_all(fx.dir.clone());
}

#[test]
fn relative_velocity_math_keeps_the_differences() {
    assert_eq!(crate::notetools::velocity_delta(&[62, 68, 74], 12), 12);
    assert_eq!(crate::notetools::velocity_delta(&[62, 68, 74], 100), 53);
    assert_eq!(crate::notetools::velocity_delta(&[5, 68], -20), -4);
    assert_eq!(crate::notetools::velocity_delta(&[], 5), 0);
    let mut t = MidiTake {
        notes: vec![Note(0.0, 1.0, 60, 100, 0), Note(1.0, 1.0, 60, 120, 0)],
        cc: vec![],
    };
    crate::notetools::velocity_spread_around(&mut t, &[0, 1], 0.5, 100.0);
    assert_eq!((t.notes[0].3, t.notes[1].3), (100, 110));
}

/// Pictures of the new gestures (`NIRUDAW_SHOTS=<dir>`), in the frame's
/// layout (`shot`).
#[test]
fn pictures_of_the_selection_and_velocity_gestures() {
    let Some(dir) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h) = (1366.0, 700.0);
    let r = R::new(0.0, 41.0, w, h - 65.0);
    let ev = |v: &mut EditView, fx: &mut Fx, m: Mouse| {
        let mut o = Vec::new();
        v.mouse(&m, r, &fx.ctx(), &mut o);
        fx.apply(&o);
    };
    let drag = |x: f32, y: f32, m: Mods| {
        let mut e = ms(MouseEv::Drag, x, y);
        e.mods = m;
        e
    };
    let up = |x: f32, y: f32| ms(MouseEv::Up { button: 1 }, x, y);
    let d = tmpdir("shots17");
    let mut fx = demo(&d);
    let mut v = EditView::new();
    ev(&mut v, &mut fx, ms(MouseEv::Move, 1.0, 1.0));
    v.set_draw_mode(true);
    // DRAW: a Ctrl+drag band.
    let (x0, y0) = (v.x_of(0.0) + 2.0, v.y_of(60));
    ev(&mut v, &mut fx, press(x0, y0, CTRL));
    let (x1, y1) = (v.x_of(4.6), v.y_of(45));
    ev(&mut v, &mut fx, drag(x1, y1, CTRL));
    shot(&mut v, &fx, w, h, 1.0, &dir.join("edit17-draw-band.png"));
    ev(&mut v, &mut fx, up(x1, y1));
    // A stem dragged up: the readout.
    let area = vel_area(&v);
    let n = notes(&fx)[v.selection()[0]];
    let x = stem_x(&v, 0.0, &n);
    let y = area.y + area.h * 0.7;
    let y1 = y - vel_px(&v, 14.0);
    ev(&mut v, &mut fx, down(x, y));
    ev(&mut v, &mut fx, drag(x, y1, Mods::default()));
    shot(&mut v, &fx, w, h, 1.0, &dir.join("edit17-vel-drag.png"));
    ev(&mut v, &mut fx, up(x, y1));
    // Hover a stem; taller lanes (the line dragged).
    let (sx, sy) = (v.geo.roll.cx(), v.geo.roll.bottom());
    ev(&mut v, &mut fx, down(sx, sy));
    ev(&mut v, &mut fx, drag(sx, sy - 90.0, Mods::default()));
    ev(&mut v, &mut fx, up(sx, sy - 90.0));
    ev(&mut v, &mut fx, ms(MouseEv::Move, 1.0, 1.0));
    let area = vel_area(&v);
    let i = notes(&fx)
        .iter()
        .position(|n| n.0 == 9.0 && n.2 == 76)
        .unwrap();
    let n = notes(&fx)[i];
    let hx = stem_x(&v, 0.0, &n);
    ev(&mut v, &mut fx, ms(MouseEv::Move, hx, area.cy()));
    shot(
        &mut v,
        &fx,
        w,
        h,
        1.0,
        &dir.join("edit17-vel-hover-tall-lanes.png"),
    );
    // HITS: a band, then the selection and the VEL chip.
    fx.ui.edit_clip = Some(BEAT);
    fx.ui.track = Some(3);
    let mut v = EditView::new();
    ev(&mut v, &mut fx, ms(MouseEv::Move, 1.0, 1.0));
    let rows = v.drum_rows(&fx.ctx());
    let n = rows.len();
    let row = |v: &EditView, key: u8| {
        let i = rows.iter().position(|r| r.key == key).unwrap();
        v.drum_row_y(i, n) + v.drum_row_h(n) / 2.0
    };
    let (ya, yb, ys) = (row(&v, 42), row(&v, 36), row(&v, 38));
    let (xa, xb) = (v.x_of(17.9), v.x_of(20.1));
    ev(&mut v, &mut fx, press(xa, ya, CTRL));
    ev(&mut v, &mut fx, drag(xb, yb, CTRL));
    shot(&mut v, &fx, w, h, 1.0, &dir.join("edit17-hits-band.png"));
    ev(&mut v, &mut fx, up(xb, yb));
    let chip = v.geo.items.iter().find(|i| i.0 == Hw::HitVel).unwrap().1;
    ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Wheel { dx: 0.0, dy: -1.0 }, chip.cx(), chip.cy()),
    );
    let hx = v.x_of(24.0);
    ev(&mut v, &mut fx, ms(MouseEv::Move, hx, ys));
    shot(
        &mut v,
        &fx,
        w,
        h,
        1.0,
        &dir.join("edit17-hits-selected.png"),
    );
    // ALL DRUMS with its velocity lane.
    drum_track(&mut fx, 5, "KICK", 4, Some(61));
    drum_track(&mut fx, 6, "SNARE", 5, Some(62));
    for (id, key0) in [(61u32, 0.0f64), (62, 1.0)] {
        let mut c = fx.clip(id);
        c.midi_mut().unwrap().notes = (0..8)
            .map(|k| Note(key0 + k as f64 * 2.0, 0.25, 60, 70 + k as u8 * 7, 0))
            .collect();
        fx.apply(&[Action::Op(Op::SetClip { clip: c })]);
    }
    fx.ui.edit_clip = Some(61);
    fx.ui.track = Some(5);
    let mut v = EditView::new();
    ev(&mut v, &mut fx, ms(MouseEv::Move, 1.0, 1.0));
    v.kit = true;
    ev(&mut v, &mut fx, down(1.0, 45.0));
    ev(&mut v, &mut fx, up(1.0, 45.0));
    shot(
        &mut v,
        &fx,
        w,
        h,
        1.0,
        &dir.join("edit17-all-drums-velocity.png"),
    );
    let _ = std::fs::remove_dir_all(d);
}
