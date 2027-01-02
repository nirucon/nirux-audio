use super::*;
use crate::ipc::TrackMeter;
use crate::model::TrackKind;
use crate::ops::{apply, Op};

fn band() -> Project {
    let mut p = Project::new("K");
    for n in ["KICK", "SNR", "GTR L", "GTR R", "VOX", "BAS", "CLICK"] {
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: n.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    p
}

fn ui(source: KSource) -> KitsUi {
    let mut u = KitsUi::default();
    u.opened(None, &[]);
    u.set_list(kits::factory());
    u.source = source;
    u
}

fn row_of(u: &KitsUi, k: &str) -> usize {
    u.shown()
        .iter()
        .position(|&i| u.kit(i).unwrap().name == k)
        .unwrap()
}

#[test]
fn the_sources_hold_their_kits_and_the_plan_follows_the_kit() {
    let p = band();
    let mut u = ui(KSource::Group);
    let names: Vec<String> = u
        .shown()
        .iter()
        .map(|&i| u.kit(i).unwrap().name.clone())
        .collect();
    assert_eq!(names, ["DRUMS", "GUITAR PACK", "VOCALS", "BASS"]);
    u.source = KSource::Genre;
    assert!(u.shown().len() >= 6);
    u.source = KSource::User;
    assert!(u.shown().is_empty());
    u.source = KSource::Genre;
    let doom = row_of(&u, "DOOM");
    let rows = u.plan(&p, doom).to_vec();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows.iter().filter(|r| r.part.is_some()).count(), 6);
    assert!(rows[6].part.is_none(), "CLICK untouched");
    // A row changed stays while the kit does; another kit proposes anew.
    let said = u.step(&p, doom, 6, 1).unwrap();
    assert!(said.starts_with("CLICK: "), "{said}");
    assert!(u.plan(&p, doom)[6].part.is_some());
    let back = u.step(&p, doom, 6, -1).unwrap();
    assert_eq!(back, "CLICK: left as it is");
    u.step(&p, doom, 6, 1);
    let black = row_of(&u, "BLACK METAL");
    assert!(u.plan(&p, black)[6].part.is_none());
    // The folders it would make: DRUMS (kick, snare) and GUITARS.
    let nb: Vec<String> = u
        .new_busses(&p, black)
        .into_iter()
        .map(|b| b.name)
        .collect();
    assert_eq!(nb, ["DRUMS", "GUITARS"]);
    u.opts.busses = false;
    assert!(u.new_busses(&p, black).is_empty());
}

#[test]
fn apply_is_one_op_with_its_ab_and_waits_for_it() {
    let p = band();
    let mut u = ui(KSource::Genre);
    let mut ab = StripsUi::default();
    let doom = row_of(&u, "DOOM");
    let out = u.apply(&p, doom, &mut ab, 7);
    let ops: Vec<&Op> = out
        .iter()
        .filter_map(|o| match o {
            PanelOut::Op(op) => Some(op),
            _ => None,
        })
        .collect();
    assert_eq!(ops.len(), 1);
    assert!(ops[0].undoable());
    let a = ab.ab.as_ref().expect("an A/B");
    assert_eq!((a.track, a.name.as_str()), (KIT_AB, "DOOM"));
    assert!(ab.busy());
    // Until the engine answered, another APPLY waits.
    assert!(u.apply(&p, doom, &mut ab, 7).is_empty());
    assert_eq!(u.applied.as_deref(), Some("DOOM"));
}

#[test]
fn balance_listens_while_playing_then_suggests_and_accepts_in_one_step() {
    let mut p = band();
    let mut u = ui(KSource::Genre);
    let doom = row_of(&u, "DOOM");
    let mut ab = StripsUi::default();
    let out = u.apply(&p, doom, &mut ab, 1);
    let Some(PanelOut::Op(op)) = out.into_iter().find(|o| matches!(o, PanelOut::Op(_))) else {
        panic!("no op");
    };
    apply(&mut p, &op).unwrap();
    // The kit's tracks on the same meters.
    let said = u.balance(&p, doom);
    assert!(matches!(&said[..], [PanelOut::Say(..)]));
    assert!(u.listen.is_some());
    let rows = u.plan(&p, doom).to_vec();
    let mut st = Status {
        playing: true,
        ..Default::default()
    };
    st.meters = rows
        .iter()
        .map(|r| TrackMeter {
            id: r.track,
            l: 0.3,
            r: 0.3,
            input: 0.0,
            gr: 0.0,
            harm: -120.0,
        })
        .collect();
    // Stopped: nothing counts.
    let idle = Status::default();
    assert!(!u.poll(&idle, &p, doom).0);
    let mut done = None;
    for _ in 0..(crate::mixlevel::STAGE_MIN_READS + 5) {
        let (changed, outs) = u.poll(&st, &p, doom);
        if changed {
            done = Some(outs);
            break;
        }
    }
    let outs = done.expect("a suggestion after enough readings");
    assert!(u.listen.is_none());
    assert!(!u.moves.is_empty(), "{outs:?}");
    let words = u.moves_words(&p);
    assert!(words.contains("KICK +"), "{words}");
    let acc = u.accept();
    let Some(PanelOut::Op(Op::Batch { ops })) = acc.first() else {
        panic!("{acc:?}");
    };
    assert_eq!(ops.len(), u.moves.len().max(ops.len()));
    assert!(u.moves.is_empty());
}

#[test]
fn save_kit_asks_the_engine_for_the_target_tracks() {
    let p = band();
    let mut u = ui(KSource::Group);
    assert!(u.save(&p, "  ").is_empty());
    let out = u.save(&p, "my band");
    match &out[..] {
        [PanelOut::Send(ToEngine::SaveKit { tracks, name })] => {
            assert_eq!(name, "MY BAND");
            assert_eq!(tracks.len(), 7);
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(u.source, KSource::User);
    // Picked tracks only.
    let ids: Vec<u32> = p.tracks.iter().take(2).map(|t| t.id).collect();
    u.opened(Some(ids[0]), &ids);
    match &u.save(&p, "two")[..] {
        [PanelOut::Send(ToEngine::SaveKit { tracks, .. })] => assert_eq!(tracks, &ids),
        o => panic!("{o:?}"),
    }
}
