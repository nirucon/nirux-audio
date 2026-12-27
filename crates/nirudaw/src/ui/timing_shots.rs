//! 1.7.0 timing: offscreen pictures (`NIRUDAW_SHOTS=<dir> cargo test
//! timing_shots`): a track header with its TIME OFFSET mark, the track
//! menu's TIME OFFSET page, and the drum grid of a NIRUSAMPLE on the KEYS
//! trigger with its root row and the DRUM chip. Also checks, without
//! NIRUDAW_SHOTS, that Alt+wheel on the mark steps the offset.
use super::*;
use crate::ui::edit_tests::{demo, tmpdir};

fn mv(ev: MouseEv, x: f32, y: f32, mods: Mods) -> Mouse {
    Mouse { ev, x, y, mods }
}

fn picture(
    v: &mut dyn View,
    fx: &crate::ui::edit_tests::Fx,
    w: f32,
    h: f32,
    path: &std::path::Path,
) {
    crate::ui::edmix_tests::shot(v, fx, w, h, 1.0, path);
}

#[test]
fn timing_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("shots dir");
    }
    let dir = tmpdir("timing-shots");
    let (w, h) = (1366.0, 768.0);
    let r = R::new(0.0, 41.0, w, h - 65.0);
    let mut fx = demo(&dir);
    fx.ui.view = ViewId::Record;
    fx.ui.edit_clip = None;
    let ti =
        fx.p.tracks
            .iter()
            .position(|t| t.kind == TrackKind::Audio)
            .expect("an audio track");
    Arc::make_mut(&mut fx.p.tracks[ti]).x.time_offset_ms = -2.5;
    fx.version += 1;
    let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
    let mut o = Vec::new();
    v.mouse(
        &mv(MouseEv::Move, 1.0, 1.0, Mods::default()),
        r,
        &fx.ctx(),
        &mut o,
    );
    // Draw once so the header knows where its mark is.
    if let Some(dir) = &out {
        picture(&mut v, &fx, w, h, &dir.join("timing-header-offset.png"));
    } else {
        picture(&mut v, &fx, w, h, &dir.join("x.png"));
    }
    let id = fx.p.tracks[ti].id;
    let mark = *v.offset_marks.get(&id).expect("the TIME OFFSET mark");
    // Alt+wheel on it: 0.1 ms later.
    let mut o = Vec::new();
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    v.mouse(
        &mv(
            MouseEv::Wheel { dx: 0.0, dy: 1.0 },
            mark.cx(),
            mark.cy(),
            alt,
        ),
        r,
        &fx.ctx(),
        &mut o,
    );
    assert!(
        o.contains(&Action::Op(Op::SetTrack {
            id,
            field: TrackField::TimeOffset(-2.4)
        })),
        "{o:?}"
    );
    // The track menu on its TIME OFFSET page.
    let t = fx.p.tracks[ti].clone();
    v.open_track_menu(&t, mark.x, mark.bottom() + 4.0, &fx.ctx(), &mut Vec::new());
    let tm = v.track_menu.as_mut().expect("the menu");
    let k = tm
        .items
        .iter()
        .position(|i| *i == super::super::trackmenu::Item::TimeOffset)
        .unwrap();
    let ir = tm.item_rect(k);
    tm.click(ir.cx(), ir.cy());
    if let Some(dir) = &out {
        picture(&mut v, &fx, w, h, &dir.join("timing-track-menu-offset.png"));
    }
    // The drum grid: a one-sample NIRUSAMPLE on KEYS (a 0.3 s kick).
    let kick = dir.join("Kik.wav");
    let x: Vec<f32> = (0..14_400)
        .map(|i| (-(i as f32) / 900.0).exp() * 0.8)
        .collect();
    crate::engine::media::write_wav_f32(&kick, 48000, &[&x]).unwrap();
    let mut fx = demo(&dir);
    let mut t = Track::new(77, "KICK", TrackKind::Instrument);
    t.instrument = Some(Slot {
        id: 770,
        plugin: "nirusample".into(),
        state: format!(
            "format = \"nirusample\"\nstring.sample = \"{}\"\nstring.trigger_set = \"1\"\n\n[params]\nroot = \"C4\"\ntrigger = \"Keys\"\n",
            kick.display()
        ),
        bypass: false,
    });
    t.drum.mode = crate::model::HitsMode::Hits;
    t.clips.push(Arc::new(Clip {
        id: 7701,
        start: 0.0,
        name: "KICK".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 8.0,
            takes: vec![MidiTake {
                notes: (0..4)
                    .map(|i| Note(i as f64 * 2.0, 0.25, 43, 100, 0))
                    .collect(),
                cc: vec![],
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    }));
    fx.p.tracks.push(Arc::new(t));
    fx.ui.view = ViewId::Edit;
    fx.ui.track = Some(77);
    fx.version += 1;
    let mut ev = crate::ui::edmix_tests::edit_on(&mut fx, 7701, w, h);
    let rows = ev.drum_rows(&fx.ctx());
    // USED ROWS (the clip has hits): the played row and the root above.
    let keys: Vec<u8> = rows.iter().map(|r| r.key).collect();
    assert_eq!(keys, [60, 43], "{rows:?}");
    assert_eq!(rows[0].name, "KIK");
    if let Some(dir) = &out {
        picture(&mut ev, &fx, w, h, &dir.join("timing-drum-keys-chip.png"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
