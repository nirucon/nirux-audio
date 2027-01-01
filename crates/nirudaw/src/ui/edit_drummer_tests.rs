//! 1.16 drummer: DRUMMER in the drum editor: rows by limb, the B menu,
//! grooves in one undo step, FIT TO KIT, LIMB CHECK, the hi-hat lane,
//! ghost notes. Generated fixtures only.
use super::*;
use crate::drummer::{Group, GM};
use crate::ui::edit::drummer::DrumAct;
use crate::ui::edit::notemenu::NoteAct;
use crate::ui::menu::{Out, Row};

const DRUMS: u32 = 77;
const DRUM_CLIP: u32 = 78;

/// The demo with a NIRUDRUMS track (General MIDI) and an 8 beat clip.
fn drum_fx(name: &str, notes: Vec<Note>) -> (Fx, PathBuf) {
    let d = tmpdir(name);
    let mut fx = demo(&d);
    let mut t = track(DRUMS, "KIT", TrackKind::Instrument, Some("nirudrums"), 5);
    t.clips.push(Arc::new(midi_clip(
        DRUM_CLIP,
        0.0,
        8.0,
        "beat",
        notes,
        vec![],
    )));
    fx.p.tracks.push(Arc::new(t));
    fx.ui.edit_clip = Some(DRUM_CLIP);
    (fx, d)
}

fn has(rows: &[Row<NoteAct>], want: &NoteAct) -> bool {
    rows.iter().any(|r| match r {
        Row::Item { act: Some(a), .. } => a == want,
        Row::Sub { rows, .. } => has(rows, want),
        _ => false,
    })
}

fn pick(v: &mut EditView, fx: &mut Fx, a: DrumAct) -> Vec<Action> {
    let mut out = Vec::new();
    v.note_menu_out(Out::Pick(NoteAct::Drummer(a)), &fx.ctx(), &mut out);
    fx.apply(&out);
    out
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

#[test]
fn a_kit_shows_its_rows_by_limb_with_drummer_first_in_the_header() {
    let (mut fx, d) = drum_fx("drummer-rows", vec![Note(0.0, 0.25, 36, 100, 0)]);
    Arc::make_mut(fx.p.tracks.last_mut().unwrap()).drum.all_rows = true;
    let v = view(&fx);
    let rows = v.drum_rows(&fx.ctx());
    assert!(rows.len() >= 10, "{}", rows.len());
    let groups: Vec<Group> = rows.iter().filter_map(|r| r.group).collect();
    assert_eq!(groups.len(), rows.len(), "every row has its limb group");
    let mut sorted = groups.clone();
    sorted.sort();
    assert_eq!(groups, sorted, "cymbals, drums, feet: top down");
    assert_eq!(groups.first(), Some(&Group::Cymbals));
    assert_eq!(groups.last(), Some(&Group::Feet));
    // The kick and the hi-hat pedal are at the bottom, the snare in the
    // middle.
    let at = |k: u8| rows.iter().position(|r| r.key == k).unwrap();
    assert!(at(36) > at(38) && at(44) > at(38) && at(38) > at(42));
    assert!(at(49) < at(38));
    // 1.17 toolbar: DRUMMER is in the WRITE group, after VEL.
    let items: Vec<Hw> = v.geo.items.iter().map(|i| i.0).collect();
    let vel = items.iter().position(|h| *h == Hw::HitVel).unwrap();
    assert_eq!(items.get(vel + 1), Some(&Hw::Drummer));
    let write = v.geo.groups.iter().find(|g| g.0 == "WRITE").unwrap().1;
    let dr = v.geo.items[vel + 1].1;
    assert!(write.x <= dr.x && dr.right() <= write.right() + 0.5);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn b_opens_drummer_and_a_groove_is_one_undo_step() {
    let (mut fx, d) = drum_fx("drummer-groove", vec![Note(0.0, 0.25, 36, 100, 0)]);
    let mut v = view(&fx);
    let out = key(&mut v, &mut fx, text("b"));
    assert!(
        v.note_menu.is_some(),
        "B opens the DRUMMER menu: {}",
        said(&out)
    );
    let rows = v.drummer_rows(&fx.ctx());
    for a in [
        DrumAct::Groove(0),
        DrumAct::Fill(0),
        DrumAct::SwapFill,
        DrumAct::FitToKit,
        DrumAct::CleanPads,
        DrumAct::LimbCheck,
    ] {
        assert!(has(&rows, &NoteAct::Drummer(a.clone())), "{a:?}");
    }
    v.note_menu = None;
    // BLAST BEAT over the whole clip.
    let out = pick(&mut v, &mut fx, DrumAct::Groove(0));
    let n_ops = ops(&out).len();
    assert_eq!(n_ops, 1, "one undo step: {:?}", ops(&out));
    assert!(said(&out).contains("Ctrl+Z"), "{}", said(&out));
    let n = notes(&fx);
    assert!(n.len() > 30, "{}", n.len());
    for k in [36, 38, 51, 49] {
        assert!(n.iter().any(|x| x.2 == k), "key {k}");
    }
    assert!(n.iter().all(|x| x.0 < 8.0));
    // The track keeps what each key played (FIT TO KIT later).
    let t = fx.p.track(DRUMS).unwrap();
    assert_eq!(
        t.drum.roles.get(&38).map(|s| s.as_str()),
        Some("snare.0.hit")
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn fit_to_kit_moves_a_groove_to_another_kits_keys() {
    let (mut fx, d) = drum_fx("drummer-fit", vec![]);
    let mut v = view(&fx);
    pick(&mut v, &mut fx, DrumAct::Groove(1)); // D-BEAT on General MIDI
    let before = notes(&fx);
    // Another kit: the track now plays a kit named on its own keys.
    {
        let t = Arc::make_mut(fx.p.tracks.iter_mut().find(|t| t.id == DRUMS).unwrap());
        t.instrument = None;
        for (k, n) in [
            (24, "Kick"),
            (26, "Snare"),
            (30, "Hat Closed"),
            (35, "Crash"),
        ] {
            t.drum.names.insert(k, n.into());
        }
    }
    let mut v = view(&fx);
    let out = pick(&mut v, &mut fx, DrumAct::FitToKit);
    assert!(said(&out).contains("FIT TO KIT"), "{}", said(&out));
    let after = notes(&fx);
    assert_eq!(before.len(), after.len());
    let keys = |ns: &[Note], k: u8| ns.iter().filter(|n| n.2 == k).count();
    assert_eq!(keys(&before, 36), keys(&after, 24), "kicks");
    assert_eq!(keys(&before, 38), keys(&after, 26), "snares");
    assert_eq!(keys(&before, 42), keys(&after, 30), "hats");
    assert_eq!(keys(&before, 49), keys(&after, 35), "crashes");
    // And the roles follow the new kit.
    let t = fx.p.track(DRUMS).unwrap();
    assert_eq!(
        t.drum.roles.get(&26).map(|s| s.as_str()),
        Some("snare.0.hit")
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn limb_check_marks_three_hands_and_shift_b_turns_it_off() {
    let (mut fx, d) = drum_fx(
        "drummer-limbs",
        vec![
            Note(1.0, 0.25, 38, 100, 0),
            Note(1.0, 0.25, 42, 100, 0),
            Note(1.0, 0.25, 49, 100, 0),
            Note(2.0, 0.25, 36, 100, 0),
            Note(2.0, 0.25, 30, 20, 0),
        ],
    );
    let mut v = view(&fx);
    let f = v.limb_flags(&fx.ctx());
    assert_eq!(f.len(), 1, "{f:?}");
    assert!((f[0].at - 1.0).abs() < 1e-9);
    let out = key(&mut v, &mut fx, kshift(text("B")));
    assert!(said(&out).contains("LIMB CHECK off"), "{}", said(&out));
    assert!(v.limb_flags(&fx.ctx()).is_empty());
    // It never changes the notes.
    assert_eq!(notes(&fx).len(), 5);
    // 1.16 drums2: kept with the track in the project, so a new view (or
    // the project opened again) has it off too; Shift+B turns it on.
    assert!(fx.p.track(DRUMS).unwrap().drum.limb_off);
    let mut v2 = view(&fx);
    assert!(v2.limb_flags(&fx.ctx()).is_empty());
    let out = key(&mut v2, &mut fx, kshift(text("B")));
    assert!(said(&out).contains("LIMB CHECK on"), "{}", said(&out));
    assert!(!fx.p.track(DRUMS).unwrap().drum.limb_off);
    assert_eq!(v2.limb_flags(&fx.ctx()).len(), 1);
    let out = key(&mut v2, &mut fx, kshift(text("B")));
    assert!(said(&out).contains("LIMB CHECK off"), "{}", said(&out));
    // Drawn with a ghost note and the marks, nothing panics.
    let mut v = view(&fx);
    let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    v.draw(&mut c, VIEW, &fx.ctx());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_hat_lane_shows_cc4_under_the_hits() {
    let (mut fx, d) = drum_fx("drummer-cc4", vec![Note(0.0, 0.25, 42, 100, 0)]);
    let mut v = view(&fx);
    assert_eq!(v.geo.lanes.len(), 1, "VELOCITY only");
    v.drum_cc4 = Some(true);
    let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    v.draw(&mut c, VIEW, &fx.ctx());
    let ccs: Vec<u8> = v.geo.lanes.iter().map(|l| l.0).collect();
    assert_eq!(ccs, vec![LANE_VEL, 4]);
    // Drawing in it writes CC4 (the hi-hat's openness).
    let (_, _, area) = v.geo.lanes[1];
    let x = v.x_of(1.0);
    let mut out = Vec::new();
    v.mouse(&down(x, area.y + 4.0), VIEW, &fx.ctx(), &mut out);
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, x, area.y + 4.0),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    let c = fx.clip(DRUM_CLIP);
    assert!(c
        .midi()
        .unwrap()
        .lane(4)
        .is_some_and(|l| !l.points.is_empty()));
    // A take with CC4 shows the lane by itself.
    let v2 = view(&fx);
    assert!(v2.geo.lanes.iter().any(|l| l.0 == 4));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn gm_rows_are_named_by_the_kit() {
    // Every General MIDI slot of DRUMMER has a short plain name.
    for (_, s) in GM {
        let l = s.label();
        assert!(!l.is_empty() && l.len() <= 18, "{l}");
        assert_eq!(l, l.to_uppercase());
    }
}

#[test]
fn drummer_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let r = R::new(0.0, 41.0, 1366.0, 703.0);
    for theme in ["niru-noir", "niru-carl-larsson"] {
        let tag = if theme == "niru-noir" {
            "noir"
        } else {
            "light"
        };
        // An empty kit clip: every row by limb, the DRUMMER menu with
        // GROOVE open.
        let (mut fx, d) = drum_fx("drummer-shots", vec![]);
        fx.theme(theme);
        let mut v = view(&fx);
        shot(
            &mut v,
            &fx,
            1366.0,
            768.0,
            1.0,
            &out.join(format!("drummer-rows-{tag}.png")),
        );
        let mut o = Vec::new();
        v.mouse(&ms(MouseEv::Move, 1.0, 50.0), r, &fx.ctx(), &mut o);
        let (x, y) = v.drummer_menu_at();
        v.open_drummer_menu(x, y, &fx.ctx(), &mut o);
        let m = v.note_menu.as_ref().expect("the DRUMMER menu");
        let i = m
            .rows
            .iter()
            .position(|row| matches!(row, Row::Sub { label, .. } if label == "GROOVE"))
            .expect("GROOVE");
        let rr = m.row_rect(i);
        v.mouse(&ms(MouseEv::Move, rr.cx(), rr.cy()), r, &fx.ctx(), &mut o);
        shot(
            &mut v,
            &fx,
            1366.0,
            768.0,
            1.0,
            &out.join(format!("drummer-menu-{tag}.png")),
        );
        // DEATH GALLOP written, a fill with the crash after it, the
        // hat lane, a ghost note and a LIMB CHECK mark.
        v.note_menu = None;
        let mut v = view(&fx);
        pick(&mut v, &mut fx, DrumAct::Groove(5)); // DEATH GALLOP
        fx.st.beat = 0.5;
        let mut v = view(&fx);
        pick(&mut v, &mut fx, DrumAct::Fill(0));
        {
            let t = Arc::make_mut(fx.p.tracks.last_mut().unwrap());
            if let ClipData::Midi { takes, .. } = &mut Arc::make_mut(&mut t.clips[0]).data {
                takes[0].notes.push(Note(6.0, 0.25, 42, 100, 0));
                takes[0].notes.push(Note(6.0, 0.25, 49, 100, 0));
                takes[0].notes.push(Note(5.5, 0.25, 38, 32, 0));
                let l = takes[0].lane_mut(4);
                l.points = vec![(0.0, 0.1), (4.0, 0.8), (6.0, 0.2)];
            }
        }
        let mut v = view(&fx);
        v.sel.clear();
        shot(
            &mut v,
            &fx,
            1366.0,
            768.0,
            1.0,
            &out.join(format!("drummer-groove-{tag}.png")),
        );
        let _ = std::fs::remove_dir_all(d);
    }
}
