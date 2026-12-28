//! 1.12.0 bass: a NIRUBASS track in Edit: the roll on the bass's range,
//! the keyswitch rows named, each note's string and fret, and the note
//! menu's ARTICULATION writing keyswitches.
use super::*;
use crate::bass::{self, Artic};
use crate::ui::edit::notemenu::NoteAct;
use crate::ui::menu::{Out, Row};

const BASS_CLIP: u32 = 91;

/// The demo with a 4-string F# P-BASS FINGER playing a doom riff.
fn bass_fx(name: &str) -> (Fx, PathBuf) {
    let d = tmpdir(name);
    let mut fx = demo(&d);
    let mut t = track(9, "BASS", TrackKind::Instrument, Some(bass::SLUG), 3);
    t.instrument.as_mut().unwrap().state = bass::new_state(0, nirubass::perform::Tuning::FSharp, 4);
    // F#0 whole note, A0 G0 and a hammered B0 to C#1, a palm muted
    // F#0 run, an E1 above.
    let notes = vec![
        Note(0.0, 4.0, 18, 110, 0),
        Note(4.0, 2.0, 21, 100, 0),
        Note(6.0, 2.0, 19, 100, 0),
        Note(8.0, 1.2, 23, 100, 0),
        Note(9.0, 1.0, 25, 100, 0),
        Note(10.0, 0.5, 18, 96, 0),
        Note(10.0, 2.0, nirubass::play::KS_PALM, 100, 0),
        Note(10.5, 0.5, 18, 92, 0),
        Note(11.0, 0.5, 18, 96, 0),
        Note(11.5, 0.5, 18, 90, 0),
        Note(12.0, 4.0, 28, 104, 0),
    ];
    t.clips.push(Arc::new(midi_clip(
        BASS_CLIP,
        0.0,
        16.0,
        "riff",
        notes,
        vec![],
    )));
    fx.p.tracks.push(Arc::new(t));
    fx.ui.edit_clip = Some(BASS_CLIP);
    (fx, d)
}

#[test]
fn a_bass_clip_opens_on_its_range_with_named_keyswitch_rows() {
    let (fx, d) = bass_fx("bass-range");
    let v = view(&fx);
    // F#0 and E1 both in view; F#0 is named right.
    let (top, bottom) = (v.key_at(v.geo.roll.y), v.key_at(v.geo.roll.bottom() - 1.0));
    assert!(bottom <= 18 && top >= 28, "{bottom}..{top}");
    assert_eq!(key_name(18), "F#0");
    assert_eq!(key_name(23), "B0");
    // The keys column is wide enough for the keyswitch names.
    assert_eq!(v.key_names(&fx.ctx()), bass::key_names());
    assert!(v.geo.keys.w > 60.0, "{}", v.geo.keys.w);
    assert!(
        !fx.p.track(9).unwrap().hits(),
        "a bass is notes, not drum hits"
    );
    // An empty bass clip opens around its lowest string.
    let (mut fx, d2) = bass_fx("bass-empty");
    let t = Arc::make_mut(fx.p.tracks.last_mut().unwrap());
    if let ClipData::Midi { takes, .. } = &mut Arc::make_mut(&mut t.clips[0]).data {
        takes[0].notes.clear();
    }
    let v = view(&fx);
    let (top, bottom) = (v.key_at(v.geo.roll.y), v.key_at(v.geo.roll.bottom() - 1.0));
    assert!(bottom <= 18 && top >= 40, "{bottom}..{top}");
    let _ = std::fs::remove_dir_all(d);
    let _ = std::fs::remove_dir_all(d2);
}

#[test]
fn every_bass_note_gets_its_string_and_fret() {
    let (fx, d) = bass_fx("bass-tab");
    let t = fx.p.track(9).unwrap();
    let (cfg, rules) = bass::track_setup(t).unwrap();
    let c = fx.clip(BASS_CLIP);
    let tab = bass::tab(c.midi().unwrap(), 0.0, &fx.tm, &cfg, &rules);
    let labels: Vec<String> = c
        .midi()
        .unwrap()
        .notes
        .iter()
        .zip(&tab)
        .map(|(n, t)| {
            let (name, tb, _) = bass::note_text(n, *t, &cfg, &rules);
            if tb.is_empty() {
                name
            } else {
                format!("{name} {tb}")
            }
        })
        .collect();
    assert_eq!(
        labels,
        vec![
            "F#0 F#|0",
            "A0 F#|3",
            "G0 F#|1",
            "B0 B|0",
            "C#1 B|2 H",
            "F#0 F#|0 PM",
            "PALM MUTE",
            "F#0 F#|0 PM",
            "F#0 F#|0 PM",
            "F#0 F#|0 PM",
            "E1 E|0",
        ]
    );
    let _ = std::fs::remove_dir_all(d);
}

fn rclick(v: &mut EditView, fx: &Fx, x: f32, y: f32) {
    let mut out = Vec::new();
    let press = MouseEv::Down {
        button: 3,
        double: false,
    };
    v.mouse(&ms(press, x, y), VIEW, &fx.ctx(), &mut out);
    v.mouse(
        &ms(MouseEv::Up { button: 3 }, x, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
}

/// The row of the note menu (inside its submenus too) that does `want`.
fn has_row(rows: &[Row<NoteAct>], want: &NoteAct) -> bool {
    rows.iter().any(|r| match r {
        Row::Item { act: Some(a), .. } => a == want,
        Row::Chips { chips, .. } => chips.iter().any(|c| &c.1 == want),
        Row::Sub { rows, .. } => has_row(rows, want),
        _ => false,
    })
}

#[test]
fn the_note_menu_writes_articulations_in_one_step() {
    let (mut fx, d) = bass_fx("bass-artic");
    let mut v = view(&fx);
    // Right click the A0.
    let (x, y) = note_at(&v, &fx, 1);
    rclick(&mut v, &fx, x, y);
    let rows = &v.note_menu.as_ref().expect("the note menu").rows;
    let sub = rows
        .iter()
        .find_map(|r| match r {
            Row::Sub { label, rows } if label == "ARTICULATION" => Some(rows.clone()),
            _ => None,
        })
        .expect("ARTICULATION on a bass");
    for a in Artic::MENU {
        assert!(has_row(&sub, &NoteAct::Bass(a)), "{a:?}");
    }
    assert!(has_row(&sub, &NoteAct::Bass(Artic::String(3))));
    assert!(
        !has_row(&sub, &NoteAct::Bass(Artic::String(4))),
        "4 strings"
    );
    assert!(has_row(&sub, &NoteAct::Bass(Artic::Clear)));
    // DEAD NOTE: one op, a C#6 keyswitch over the A0, A0 still chosen.
    let mut out = Vec::new();
    v.note_menu_out(Out::Pick(NoteAct::Bass(Artic::Dead)), &fx.ctx(), &mut out);
    assert_eq!(ops(&out).len(), 1);
    fx.apply(&out);
    let n = notes(&fx);
    assert!(
        n.iter().any(|k| k.2 == 85 && k.0 == 4.0 && k.1 == 2.0),
        "{n:?}"
    );
    assert_eq!(v.selection().len(), 1);
    assert_eq!(n[v.selection()[0]].2, 21);
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.starts_with("DEAD NOTE on 1 note"))));
    // The label says so.
    let t = fx.p.track(9).unwrap();
    let (cfg, rules) = bass::track_setup(t).unwrap();
    let c = fx.clip(BASS_CLIP);
    let tab = bass::tab(c.midi().unwrap(), 0.0, &fx.tm, &cfg, &rules);
    let i = v.selection()[0];
    assert_eq!(tab[i].unwrap().art, nirubass::play::Art::Dead);
    // Other tracks have no ARTICULATION.
    fx.ui.edit_clip = Some(MELODY);
    let mut v = view(&fx);
    let (x, y) = note_at(&v, &fx, 0);
    rclick(&mut v, &fx, x, y);
    let rows = &v.note_menu.as_ref().unwrap().rows;
    assert!(!rows
        .iter()
        .any(|r| matches!(r, Row::Sub { label, .. } if label == "ARTICULATION")));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn bass_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let (mut fx, d) = bass_fx("bass-shots");
    for theme in ["niru-noir", "niru-carl-larsson"] {
        fx.theme(theme);
        let mut v = view(&fx);
        let tag = if theme == "niru-noir" {
            "noir"
        } else {
            "light"
        };
        shot(
            &mut v,
            &fx,
            1366.0,
            768.0,
            1.0,
            &out.join(format!("bass-edit-{tag}.png")),
        );
        // The note menu's ARTICULATION open on the hammered note (the
        // view as the picture lays it out).
        let r = R::new(0.0, 41.0, 1366.0, 703.0);
        let (x, y) = note_at(&v, &fx, 4);
        let mut o = Vec::new();
        let press = MouseEv::Down {
            button: 3,
            double: false,
        };
        v.mouse(&ms(press, x, y), r, &fx.ctx(), &mut o);
        v.mouse(&ms(MouseEv::Up { button: 3 }, x, y), r, &fx.ctx(), &mut o);
        let m = v.note_menu.as_ref().expect("the note menu");
        let i = m
            .rows
            .iter()
            .position(|row| matches!(row, Row::Sub { label, .. } if label == "ARTICULATION"))
            .expect("ARTICULATION");
        let rr = m.row_rect(i);
        v.mouse(&ms(MouseEv::Move, rr.cx(), rr.cy()), r, &fx.ctx(), &mut o);
        shot(
            &mut v,
            &fx,
            1366.0,
            768.0,
            1.0,
            &out.join(format!("bass-menu-{tag}.png")),
        );
    }
    let _ = std::fs::remove_dir_all(d);
}
