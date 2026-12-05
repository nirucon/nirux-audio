//! The easy path through the app with a generated album: the suggestion,
//! the target words, every fix, the bundles and the match, each one
//! undone and done again; files dropped on the window; a send list.
use crate::lab::app::{self, App};
use crate::lab::*;
use nirumasterlab_core::easy::{Bundle, Target, STYLES};
use nirumasterlab_core::params::*;
use nirumasterlab_core::readiness::Fix;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait(f: impl Fn() -> bool, secs: u64) -> bool {
    let t = Instant::now();
    while t.elapsed().as_secs() < secs {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

fn setup(dir: &std::path::Path, n: usize) -> (Arc<App>, std::thread::JoinHandle<()>) {
    let _ = std::fs::remove_dir_all(dir);
    let project = demo_project(dir, n, 6.0);
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180), "the masters were measured");
    (a, w)
}

/// Undo then redo, checking the value before and after.
fn undo_redo<T: PartialEq + std::fmt::Debug>(a: &App, get: impl Fn() -> T, before: T, after: T) {
    assert_eq!(get(), after, "after the step");
    a.undo();
    assert_eq!(get(), before, "after undo");
    a.redo();
    assert_eq!(get(), after, "after redo");
}

#[test]
fn the_easy_path_with_undo() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-easy-{}", std::process::id()));
    let (a, w) = setup(&dir, 3);
    let get = |i: usize| a.shared.get(i);

    // The suggestion: the album's genre is Doom.
    let s = a.suggestion().expect("a suggestion");
    assert_eq!(STYLES[s.style].name, "Doom");
    a.shared
        .edit(WEIGHT, -80.0, niruaudio::shared::Gesture::Single);
    let before = a.shared.snapshot();
    a.apply_suggestion(&s);
    assert_eq!(a.shared.preset_name(), "Doom Weight");
    assert_eq!(get(WEIGHT), s.values[WEIGHT]);
    a.undo();
    assert_eq!(get(WEIGHT), -80.0);
    assert_eq!(a.shared.snapshot(), before);
    a.redo();
    assert_eq!(get(WEIGHT), s.values[WEIGHT]);

    // Target words.
    a.apply_target(Target::Loud);
    undo_redo(&a, || get(LOUDNESS), s.values[LOUDNESS], -9.5);
    assert_eq!(a.target_now(), Some(Target::Loud));
    a.apply_loudness(-12.3, "typed");
    assert!((get(LOUDNESS) + 12.3).abs() < 1e-5);

    // Every fix, undone and done again.
    let mono0 = get(MONO_BELOW);
    a.apply_fix(&Fix::MonoBelow(160.0));
    undo_redo(&a, || get(MONO_BELOW), mono0, 160.0);
    let c0 = get(CEILING);
    a.apply_fix(&Fix::Ceiling(-1.5));
    undo_redo(&a, || get(CEILING), c0, -1.5);
    let d0 = a.state().project.deliver.digital_ceiling;
    a.apply_fix(&Fix::DigitalCeiling(-2.0));
    undo_redo(&a, || a.state().project.deliver.digital_ceiling, d0, -2.0);
    let l0 = get(LOUDNESS);
    a.apply_fix(&Fix::Loudness(-11.0));
    undo_redo(&a, || get(LOUDNESS), l0, -11.0);
    let (air0, de0) = (get(AIR), get(DEESS));
    a.apply_fix(&Fix::TameHighs);
    undo_redo(
        &a,
        || (get(AIR), get(DEESS)),
        (air0, de0),
        (air0 - 15.0, (de0 + 20.0).min(100.0)),
    );
    a.apply_fix(&Fix::DeEss);
    undo_redo(
        &a,
        || get(DEESS),
        (de0 + 20.0).min(100.0),
        (de0 + 45.0).min(100.0),
    );
    let names = || {
        a.state()
            .project
            .tracks
            .iter()
            .map(|t| t.title.clone())
            .collect::<Vec<_>>()
    };
    let order0 = names();
    a.apply_fix(&Fix::MoveEarlier(2));
    let moved = vec![order0[0].clone(), order0[2].clone(), order0[1].clone()];
    undo_redo(&a, names, order0.clone(), moved);
    a.apply_fix(&Fix::Side(2, "B".into()));
    undo_redo(
        &a,
        || a.state().project.tracks[2].side.clone(),
        String::new(),
        "B".into(),
    );
    a.apply_fix(&Fix::TapeKind("C90".into()));
    undo_redo(
        &a,
        || a.state().project.deliver.tape_kind.clone(),
        "C60".into(),
        "C90".into(),
    );
    // A sound fix after a project edit: undoing the project edit keeps
    // the sound as it is.
    a.apply_fix(&Fix::MonoBelow(200.0));
    a.edit("Title", |p, _| p.album.title = "X".into());
    a.undo();
    assert_eq!(get(MONO_BELOW), 200.0);
    assert_ne!(a.state().project.album.title, "X");

    // Bundles.
    a.apply_bundle(Bundle::Lp12);
    {
        let d = a.state().project.deliver.clone();
        assert!(d.vinyl && !d.cd && !d.digital);
        assert_eq!(Bundle::detect(&d), Some(Bundle::Lp12));
    }
    a.undo();
    assert!(a.state().project.deliver.cd);

    // The summary has a light for every deliverable that is on.
    let st = a.readiness();
    assert_eq!(st.len(), 4, "the demo has every deliverable on");

    // A reference to match: the second mix, brighter (a generated file).
    let (l, r) = nirumasterlab_core::presets::test_mix(48000.0, 6.0);
    let mut v = defaults();
    v[AIR] = 100.0;
    let (x, y, _) = nirumasterlab_core::offline::render_track(
        &v,
        nirumasterlab_core::chain::Profile::Master,
        &Default::default(),
        &l,
        &r,
        48000,
        nirumasterlab_core::offline::Level::Auto { target: -9.0 },
    );
    let f = dir.join("ref.wav");
    nirumasterlab_core::wav::write_file(
        &f,
        48000,
        &[&x, &y],
        nirumasterlab_core::wav::SampleFormat::Int24,
        &Default::default(),
    )
    .unwrap();
    a.job(app::Job::MatchSource(f.clone()));
    assert!(wait(|| a.state().project.matched.active(), 60), "matched");
    let m = a.state().project.matched.clone();
    assert_eq!(m.amount, 1.0);
    assert!(
        (get(LOUDNESS) - m.lufs).abs() < 0.11,
        "loudness {} vs {}",
        get(LOUDNESS),
        m.lufs
    );
    // The brighter reference raises the top.
    assert!(m.gains[7] + m.gains[8] > 0.0, "{:?}", m.gains);
    // The chain carries it: the masters are measured again.
    assert!(wait(|| a.measured(), 120));
    a.set_match_amount(0.5);
    assert_eq!(a.state().project.matched.amount, 0.5);
    let half = nirumasterlab_core::refmatch::loudness_target(m.base_lufs, m.lufs, 0.5);
    assert!((get(LOUDNESS) - half).abs() < 0.06);
    a.undo();
    assert_eq!(a.state().project.matched.amount, 1.0);
    a.clear_match();
    assert!(!a.state().project.matched.active());
    assert!((get(LOUDNESS) - m.base_lufs).abs() < 0.06);
    a.undo();
    assert!(a.state().project.matched.active());

    // Files dropped on the window: a folder of mixes.
    let n0 = a.state().project.tracks.len();
    a.shared.push_drop(niruaudio::shared::FileDrop {
        paths: vec![dir.join("Mixes")],
        x: 100.0,
        y: 200.0,
    });
    assert!(
        wait(|| a.state().project.tracks.len() == n0 + 3, 10),
        "dropped"
    );

    a.quit.store(true, std::sync::atomic::Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_send_list_makes_and_updates_a_project() {
    let dir = std::env::temp_dir().join(format!("nmlab-send-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Premasters")).unwrap();
    let proj = dir.join("Grav.nmlab");
    let list = dir.join("send-to-masterlab.txt");
    let write = |tracks: &[(&str, &str)]| {
        let mut t = format!(
            "nirumasterlab-send 1\nproject\t{}\nalbum\tGrav\n",
            proj.display()
        );
        for (n, f) in tracks {
            t.push_str(&format!("track\t{n}\t{}\n", dir.join(f).display()));
        }
        t.push_str("note\tMaster FX bypassed for the render: ReaLimit\n");
        std::fs::write(&list, t).unwrap();
    };
    write(&[
        ("Intro", "Premasters/Intro.wav"),
        ("Ash Field", "Premasters/Ash Field.wav"),
    ]);
    let (p, what) = easy_ops::send_list(&list).unwrap();
    assert!(proj.exists());
    assert_eq!(p.tracks.len(), 2);
    assert!(what.contains("ReaLimit"), "{what}");
    assert_eq!(p.deliver.folder, nirumasterlab_core::easy::MASTERS_FOLDER);
    // An edit made in NIRUMASTERLAB survives a new render from REAPER.
    let mut q = nirumasterlab_core::project::Project::load(&proj).unwrap();
    q.tracks[1].fade_out = 3.0;
    q.save(&proj).unwrap();
    write(&[
        ("Ash Field", "Premasters/Ash Field v2.wav"),
        ("Outro", "Premasters/Outro.wav"),
    ]);
    let (p, _) = easy_ops::send_list(&list).unwrap();
    assert_eq!(p.tracks.len(), 3);
    assert_eq!(p.tracks[1].fade_out, 3.0);
    assert!(p
        .resolve(&p.tracks[1].file)
        .ends_with("Premasters/Ash Field v2.wav"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Knob gestures, wheel turns, preset arrows and snapshot recalls are
/// undo steps with readable labels; a gesture is one step, a wheel's
/// notches on one knob join, another knob starts a new step; redo works.
#[test]
fn sound_changes_are_undo_steps() {
    use niruaudio::shared::Gesture;
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-undo-{}", std::process::id()));
    let (a, w) = setup(&dir, 1);
    let depth = || a.state().history.depth();
    let last = || a.state().history.undo_label().unwrap_or("").to_string();
    let get = |i: usize| a.shared.get(i);
    let w0 = get(WEIGHT);
    let a0 = get(AIR);
    let d0 = depth();
    // A drag: nothing while the knob is held, one step when let go.
    a.shared.edit(WEIGHT, 10.0, Gesture::Begin);
    a.shared.edit(WEIGHT, 20.0, Gesture::Drag);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(depth(), d0, "no step while the knob is held");
    a.shared.edit(WEIGHT, 33.0, Gesture::End);
    assert!(wait(|| depth() == d0 + 1, 5), "the drag is a step");
    assert!(last().starts_with("Sound: Weight"), "{}", last());
    assert!(last().ends_with("-> +33"), "{}", last());
    // A wheel: three notches on Air are one step.
    for v in [5.0, 10.0, 15.0] {
        a.shared.edit(AIR, v, Gesture::Single);
        std::thread::sleep(Duration::from_millis(120));
    }
    assert!(wait(|| get(AIR) == 15.0 && depth() == d0 + 2, 5));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        depth(),
        d0 + 2,
        "the notches joined: {:?}",
        a.state().history.list()
    );
    assert!(last().ends_with("-> +15"), "{}", last());
    // Listening settings are not steps.
    a.shared.edit(COMPARE, 1.0, Gesture::Single);
    a.shared.edit(COMPARE, 0.0, Gesture::Single);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(depth(), d0 + 2);
    // Undo: Air, then Weight; redo both.
    a.undo();
    assert_eq!((get(AIR), get(WEIGHT)), (a0, 33.0));
    a.undo();
    assert_eq!((get(AIR), get(WEIGHT)), (a0, w0));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(depth(), d0, "undo itself is no new step");
    a.redo();
    a.redo();
    assert_eq!((get(AIR), get(WEIGHT)), (15.0, 33.0));
    // A preset from the arrows (the kit loads it like this).
    let p = nirumasterlab_core::presets::factory()
        .into_iter()
        .find(|p| p.name == "Epic Doom Hall")
        .unwrap();
    let name0 = a.shared.preset_name();
    a.shared.apply(&p.values, &p.name, true);
    assert!(
        wait(|| last() == "Sound: preset Epic Doom Hall", 5),
        "{}",
        last()
    );
    a.undo();
    assert_eq!(a.shared.preset_name(), name0);
    assert_eq!(get(AIR), 15.0);
    a.redo();
    assert_eq!(a.shared.preset_name(), "Epic Doom Hall");
    // A snapshot recall.
    a.take_snapshot("A");
    a.edit_sound("Weight", None, |_, m| m[WEIGHT] = -40.0);
    let n = depth();
    a.recall_snapshot(0);
    assert_eq!(depth(), n + 1);
    assert!(last().starts_with("Sound: snapshot A"), "{}", last());
    assert_eq!(get(WEIGHT), p.values[WEIGHT]);
    a.undo();
    assert_eq!(get(WEIGHT), -40.0);
    // Between songs is a step too.
    let lm = get(LEVEL_MATCH);
    a.set_between(lm < 0.5);
    assert!(last().starts_with("Sound: Between songs"), "{}", last());
    a.undo();
    assert_eq!(get(LEVEL_MATCH), lm);
    // 0.15: the detail layer's settings are steps like any knob.
    let d1 = depth();
    a.shared.edit(PUNCH, 10.0, Gesture::Begin);
    a.shared.edit(PUNCH, 40.0, Gesture::End);
    assert!(wait(|| depth() == d1 + 1, 5), "a detail knob is a step");
    assert!(last().starts_with("Sound: Punch"), "{}", last());
    a.shared.edit(MS_ON, 1.0, Gesture::Single);
    assert!(wait(|| depth() == d1 + 2, 5), "a stage switch is a step");
    a.undo();
    a.undo();
    assert_eq!((get(PUNCH), get(MS_ON)), (0.0, 0.0));
    // A band solo is listening: no step.
    crate::detail::set_solo(&a.shared, nirumasterlab_core::solo::EQ_LOW);
    std::thread::sleep(Duration::from_millis(300));
    crate::detail::set_solo(&a.shared, nirumasterlab_core::solo::NONE);
    assert_eq!(depth(), d1);
    // Listen's auditions and variant recalls are one step each (the
    // poll does not record them a second time).
    a.audition_style(0, nirumasterlab_core::easy::Target::Loud);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(depth(), d1 + 1, "{:?}", a.state().history.list());
    a.store_variant(0);
    a.edit_sound("Weight", None, |_, m| m[WEIGHT] = 12.0);
    let n = depth();
    a.recall_variant(0);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(depth(), n + 1, "{:?}", a.state().history.list());
    a.undo();
    assert_eq!(get(WEIGHT), 12.0);
    a.quit.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}
