//! The five steps through the app (0.60) with a generated album: the
//! steps in order, the destinations, the complaints with their A/B and
//! undo, versions kept, restored exactly and compared, the client
//! package and the client's feedback.
use crate::lab::app::{self, App};
use crate::lab::*;
use nirumasterlab_core::easy::Bundle;
use nirumasterlab_core::flow::{Bother, Dest, Kind, Step};
use nirumasterlab_core::params::*;
use std::sync::atomic::Ordering;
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
    let mut project = demo_project(dir, n, 6.0);
    project.style.clear();
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180), "the masters were measured");
    (a, w)
}

fn finish(a: Arc<App>, w: std::thread::JoinHandle<()>, dir: &std::path::Path) {
    a.ctl.playing.store(false, Ordering::Relaxed);
    a.quit.store(true, Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(dir);
}

fn render(a: &App) {
    a.rendering.store(true, Ordering::Relaxed);
    a.job(app::Job::Render);
    assert!(
        wait(|| !a.rendering.load(Ordering::Relaxed), 600),
        "the render ended"
    );
    assert!(a.flow_facts().rendered, "the render is the settings now");
}

#[test]
fn the_five_steps_through_the_app() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-flow-{}", std::process::id()));
    // A new project opens on FILES and cannot leave it.
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(Default::default());
    assert_eq!(a.flow_step(), Step::Files);
    a.flow_next();
    assert_eq!(a.flow_step(), Step::Files, "no mixes, no step 2");
    a.flow_go(Step::Sound);
    assert_eq!(a.flow_step(), Step::Files);
    a.quit.store(true, Ordering::Release);
    let _ = w.join();

    let (a, w) = setup(&dir, 3);
    // The demo has every name: it opens where work is left.
    a.flow_go(Step::Files);
    a.flow_next();
    assert_eq!(a.flow_step(), Step::What);
    // AUTO: three short songs are a single; chosen: an album.
    let lens = a.flow_lengths();
    let kind = nirumasterlab_core::flow::kind_of(&a.state().project, &lens);
    assert_eq!(kind, Kind::Single);
    a.flow_kind(Some(Kind::Album));
    assert_eq!(a.state().project.album.kind, "album");
    a.undo();
    assert_eq!(a.state().project.album.kind, "");
    // Only 12-inch vinyl ticked: the 12-inch LP deliverables, one undo step.
    let ticked = nirumasterlab_core::flow::destinations(&a.state().project);
    for d in ticked {
        a.flow_dest(d);
    }
    a.flow_dest(Dest::Vinyl12);
    assert_eq!(
        Bundle::detect(&a.state().project.deliver),
        Some(Bundle::Lp12)
    );
    a.flow_dest(Dest::Bandcamp);
    let d = a.state().project.deliver.clone();
    assert!(d.digital && d.vinyl);
    a.undo();
    assert_eq!(
        Bundle::detect(&a.state().project.deliver),
        Some(Bundle::Lp12)
    );
    a.flow_next();
    assert_eq!(a.flow_step(), Step::Tracks);
    a.flow_back();
    assert_eq!(a.flow_step(), Step::What);
    a.flow_next();
    a.flow_next();
    // SOUND plays the suggestion at once.
    assert_eq!(a.flow_step(), Step::Sound);
    assert!(!a.state().project.style.is_empty(), "SOUND chose a style");
    assert!(a.ctl.playing.load(Ordering::Relaxed), "and it plays");
    let s = a.suggestion().expect("a suggestion");
    assert_eq!(
        a.shared.preset_name(),
        nirumasterlab_core::easy::STYLES[s.style].preset
    );

    // A complaint: Weight goes up, A/B swaps it, unticking returns it.
    let w0 = a.shared.get(WEIGHT);
    a.flow_bother(Bother::Thin);
    let w1 = a.shared.get(WEIGHT);
    assert!(w1 > w0, "TOO THIN added Weight ({w0} to {w1})");
    a.flow_ab(true);
    assert_eq!(a.shared.get(WEIGHT), w0, "A: without");
    assert!(crate::lab::flow_ops::without());
    a.flow_ab(false);
    assert_eq!(a.shared.get(WEIGHT), w1, "B: with");
    a.flow_bother(Bother::Boomy);
    assert_eq!(
        a.state().project.flow.bothers,
        vec![Bother::Boomy],
        "boomy and thin are opposites"
    );
    a.flow_bother(Bother::Boomy);
    assert_eq!(a.shared.get(WEIGHT), w0, "nothing ticked: the sound before");
    a.undo();
    assert!(a.shared.get(WEIGHT) < w0, "undo: boomy again");
    a.flow_next();
    assert_eq!(a.flow_step(), Step::Deliver);
    let f = a.flow_facts();
    for s in Step::ALL.into_iter().take(4) {
        assert!(
            nirumasterlab_core::flow::done(s, &a.state().project, &f),
            "{s:?} done"
        );
    }
    // The steps seen are in the project (saved), not in the render key.
    let p = a.project_now();
    let q = nirumasterlab_core::project::Project::from_toml(&p.to_toml(), None).unwrap();
    assert_eq!(q.flow.seen, p.flow.seen);
    finish(a, w, &dir);
}

#[test]
fn versions_keep_restore_and_compare_exactly() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-versions-{}", std::process::id()));
    let (a, w) = setup(&dir, 2);
    std::env::set_var("NIRUMASTERLAB_NO_OPEN", "1");
    crate::lab::flow_ops::reset();
    let v1_sound = a.shared.snapshot();
    let v1_title = a.state().project.album.title.clone();
    assert_eq!(a.keep_version("first"), 1);
    assert_eq!(a.keep_version("first"), 1, "nothing changed: still v1");
    a.shared
        .edit(WEIGHT, 55.0, niruaudio::shared::Gesture::Single);
    a.edit("Title", |p, _| p.album.title = "Another".into());
    assert_eq!(a.keep_version(""), 2);
    a.set_version_note(2, "  heavier ");
    assert_eq!(a.state().project.versions[1].note, "heavier");
    let v2_sound = a.shared.snapshot();
    // Back to v1: every setting exactly, the versions kept; one undo step.
    a.restore_version(1);
    assert_eq!(a.shared.snapshot(), v1_sound);
    assert_eq!(a.state().project.album.title, v1_title);
    assert_eq!(a.state().project.versions.len(), 2);
    a.undo();
    assert_eq!(a.shared.get(WEIGHT), 55.0);
    assert_eq!(a.state().project.album.title, "Another");
    // Compare: the newest two, in turn, each logged for level matching.
    a.compare_versions();
    assert_eq!(crate::lab::flow_ops::compared().2, 1);
    assert_eq!(a.shared.get(WEIGHT), v1_sound[WEIGHT]);
    a.compare_versions();
    assert_eq!(crate::lab::flow_ops::compared().2, 2);
    assert_eq!(a.shared.get(WEIGHT), v2_sound[WEIGHT]);
    assert!(a.listen().log.len() >= 2);
    // A render keeps a version with its folder; the render stays valid.
    render(&a);
    let n = a.state().project.versions.len();
    let last = a.state().project.versions[n - 1].clone();
    assert!(!last.folder.is_empty(), "the version knows its folder");
    assert!(last.lufs.is_some());
    a.set_version_note(last.number, "for the band");
    assert!(
        a.flow_facts().rendered,
        "notes do not make the render stale"
    );
    finish(a, w, &dir);
}

#[test]
fn the_client_package_and_the_feedback() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-client-{}", std::process::id()));
    let (a, w) = setup(&dir, 2);
    std::env::set_var("NIRUMASTERLAB_NO_OPEN", "1");
    a.edit("Names", |p, _| {
        p.album.artist = "Funeral Curse".into();
        p.album.title = "Nacht".into();
        p.tracks[0].title = "The Hill of \u{10c}achtice".into();
        p.tracks[1].title = "Blood for the Countess".into();
    });
    assert!(
        crate::lab::flow_ops::make_package(&a, nirumasterlab_core::codec::Mp3Mode::V0).is_err(),
        "no package before a render"
    );
    render(&a);
    let mp3 = nirumasterlab_core::codec::have_lame() || nirumasterlab_core::codec::ffmpeg_has_mp3();
    match crate::lab::flow_ops::make_package(&a, nirumasterlab_core::codec::Mp3Mode::V0) {
        Ok(m) => {
            assert!(mp3);
            let names: Vec<String> = m
                .files
                .iter()
                .map(|f| f.rsplit('/').next().unwrap_or(f).to_string())
                .collect();
            for want in [
                "01_The_Hill_of_Cachtice.mp3",
                "02_Blood_for_the_Countess.mp3",
                "Summary.txt",
                "Summary.pdf",
                "Feedback.txt",
            ] {
                assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
            }
            assert!(m.zip.exists());
            assert!(m.folder.to_string_lossy().contains("Funeral_Curse-Nacht-v"));
            for f in &names {
                assert!(f.is_ascii());
                let len = std::fs::metadata(m.folder.join(f)).unwrap().len();
                assert!(len > 100, "{f}: {len} bytes");
            }
            let sum = std::fs::read_to_string(m.folder.join("Summary.txt")).unwrap();
            assert!(sum.contains("Spotify") && sum.contains("LUFS"), "{sum}");
            // The sheet comes back filled in.
            let sheet = std::fs::read_to_string(m.folder.join("Feedback.txt")).unwrap();
            let mut filled = String::new();
            for l in sheet.lines() {
                filled.push_str(l);
                filled.push('\n');
                if l.starts_with("[1]") {
                    filled.push_str("0:02 too loud\n");
                }
                if l.starts_with("[2]") {
                    filled.push_str("0:01-0:03 bells too quiet\n");
                }
            }
            let f = dir.join("filled.txt");
            std::fs::write(&f, filled).unwrap();
            let before = a.state().project.notes.len();
            a.import_feedback(&f);
            let notes = a.state().project.notes.clone();
            assert!(notes.len() > before, "the comments were read");
            let bells = notes
                .iter()
                .find(|n| n.text.contains("bells"))
                .expect("bells");
            assert_eq!(
                (bells.track, bells.start, bells.end),
                (2, Some(1.0), Some(3.0))
            );
            // On the timeline: song 2 starts where its index 1 is.
            let t = {
                let st = a.state();
                crate::lab::flow_ops::note_time(bells, &st.project, &st.layout()).unwrap()
            };
            let at = a.state().layout().tracks[1].index1;
            assert!((t - (at + 1.0)).abs() < 1e-6);
            a.toggle_note_done(notes.len() - 1);
            assert!(a.state().project.notes.last().unwrap().done);
            a.undo();
            assert!(!a.state().project.notes.last().unwrap().done);
        }
        Err(e) => assert!(!mp3, "the package failed: {e}"),
    }
    finish(a, w, &dir);
}

/// 0.60 (the merge of the flow and the track markers): + MARKER on
/// TRACKS AND JOINS starts a song at the playhead (one undo step), and
/// the table, the steps, the feedback and the client package count songs.
#[test]
fn the_flow_counts_the_songs_track_markers_start() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-flow-songs-{}", std::process::id()));
    let (a, w) = setup(&dir, 2);
    std::env::set_var("NIRUMASTERLAB_NO_OPEN", "1");
    a.edit("Names", |p, _| {
        p.album.artist = "Funeral Curse".into();
        p.album.title = "Nacht".into();
        p.tracks[0].title = "The Hill of \u{10c}achtice".into();
        p.tracks[1].title = "Nacht und Nebel".into();
    });
    let start0 = a.state().layout().tracks[0].start;
    a.seek_time(start0 + 3.0);
    a.flow_marker();
    assert_eq!(a.state().project.tracks[0].markers.len(), 1);
    assert!((a.state().project.tracks[0].markers[0].at - 3.0).abs() < 0.01);
    assert_eq!(a.state().marker, Some((0, 0)), "the new song is selected");
    // One undo step.
    a.undo();
    assert!(a.state().project.tracks[0].markers.is_empty());
    a.redo();
    assert_eq!(a.state().project.tracks[0].markers.len(), 1);
    // Three songs from two files: the lengths, the step's to-do list.
    assert_eq!(a.flow_lengths().len(), 3);
    let facts = a.flow_facts();
    let p = a.state().project.clone();
    let todo = nirumasterlab_core::flow::todo(Step::Tracks, &p, &facts);
    assert_eq!(todo, vec!["a title for song 2".to_string()]);
    a.edit("Song title", |p, _| {
        p.tracks[0].markers[0].title = "Blood for the Countess".into()
    });
    let p = a.state().project.clone();
    assert!(nirumasterlab_core::flow::todo(Step::Tracks, &p, &facts).is_empty());
    // The table's rows select songs: a marker's song selects its marker.
    let sel = |a: &App| {
        let st = a.state();
        (st.selected, st.marker)
    };
    a.select_song(2);
    assert_eq!(sel(&a), (1, None));
    a.select_song(1);
    assert_eq!(sel(&a), (0, Some((0, 0))));
    // Feedback by song number: song 2 is the marker's.
    let f = dir.join("filled.txt");
    std::fs::write(&f, "[2]\n0:01 hiss\n[3]\n0:02 bells too quiet\n").unwrap();
    a.import_feedback(&f);
    let (hiss, bells, t_hiss, t_bells, lay) = {
        let st = a.state();
        let lay = st.layout();
        let n = &st.project.notes;
        let hiss = n.iter().find(|x| x.text.contains("hiss")).unwrap().clone();
        let bells = n.iter().find(|x| x.text.contains("bells")).unwrap().clone();
        let th = crate::lab::flow_ops::note_time(&hiss, &st.project, &lay).unwrap();
        let tb = crate::lab::flow_ops::note_time(&bells, &st.project, &lay).unwrap();
        (hiss, bells, th, tb, lay)
    };
    assert_eq!((hiss.track, bells.track), (2, 3));
    let m = a.state().project.tracks[0].markers[0].at;
    assert!((t_hiss - (lay.tracks[0].start + m + 1.0)).abs() < 1e-6);
    assert!((t_bells - (lay.tracks[1].index1 + 2.0)).abs() < 1e-6);
    // The client package: one preview per song, numbered as the album.
    let lens = a.flow_lengths();
    let p = a.state().project.clone();
    let info = crate::lab::flow_ops::package_info(
        &p,
        &Default::default(),
        &lens,
        nirumasterlab_core::codec::Mp3Mode::V0,
        0,
    );
    let titles: Vec<(usize, String)> = info
        .tracks
        .iter()
        .map(|t| (t.number, t.title.clone()))
        .collect();
    assert_eq!(
        titles,
        vec![
            (1, "The Hill of \u{10c}achtice".to_string()),
            (2, "Blood for the Countess".to_string()),
            (3, "Nacht und Nebel".to_string()),
        ]
    );
    assert_eq!(info.tracks[1].join, "no gap");
    render(&a);
    let mp3 = nirumasterlab_core::codec::have_lame() || nirumasterlab_core::codec::ffmpeg_has_mp3();
    match crate::lab::flow_ops::make_package(&a, nirumasterlab_core::codec::Mp3Mode::V0) {
        Ok(m) => {
            let names: Vec<String> = m
                .files
                .iter()
                .map(|f| f.rsplit('/').next().unwrap_or(f).to_string())
                .collect();
            for want in [
                "01_The_Hill_of_Cachtice.mp3",
                "02_Blood_for_the_Countess.mp3",
                "03_Nacht_und_Nebel.mp3",
            ] {
                assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
            }
            let sheet = std::fs::read_to_string(m.folder.join("Feedback.txt")).unwrap();
            assert!(sheet.contains("[3]"), "{sheet}");
        }
        Err(e) => assert!(!mp3, "the package failed: {e}"),
    }
    finish(a, w, &dir);
}
