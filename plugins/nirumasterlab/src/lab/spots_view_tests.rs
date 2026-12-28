//! PROBLEM SPOTS in the app (0.60): a generated album with an out of
//! phase place; the rows, PLAY, FIX, UNDO, FIX ALL, each one step.
use super::*;
use crate::lab::app::{self, App};
use crate::lab::*;
use nirumasterlab_core::project::{Project, Track};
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

fn album(dir: &std::path::Path) -> Project {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut p = Project::default();
    for i in 0..2 {
        let (mut l, mut r) = nirumasterlab_core::presets::test_mix(44100.0, 12.0);
        if i == 1 {
            // Out of phase from 4 to 7 s.
            for k in 4 * 44100..7 * 44100 {
                let v = 0.3 * (k as f32 * 0.07).sin() * (k as f32 * 0.0013).sin();
                l[k] += v;
                r[k] -= v;
            }
        }
        let f = dir.join(format!("{i}.wav"));
        nirumasterlab_core::wav::write_file(
            &f,
            44100,
            &[&l, &r],
            nirumasterlab_core::wav::SampleFormat::Int24,
            &Default::default(),
        )
        .unwrap();
        p.tracks.push(Track {
            file: f.to_string_lossy().to_string(),
            title: format!("Song {}", i + 1),
            ..Default::default()
        });
    }
    p
}

fn fixes(a: &App) -> usize {
    a.state().project.tracks[1].spot_fixes.len()
}

#[test]
fn problem_spots_play_fix_and_undo() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-spots-app-{}", std::process::id()));
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(album(&dir));
    assert!(
        wait(|| a.spot_rows().is_some(), 180),
        "the mixes were looked through"
    );
    let rows = a.spot_rows().unwrap();
    let k = rows
        .iter()
        .position(|r| r.track == 1 && r.spot.kind == SpotKind::Phase)
        .unwrap_or_else(|| panic!("no phase spot: {rows:?}"));
    let s = rows[k].spot.clone();
    assert!(
        s.start > 3.0 && s.start < 5.0 && s.end > 6.0 && s.end < 8.0,
        "{s:?}"
    );
    assert!(rows.iter().all(|r| r.fixed.is_none()));
    assert_eq!(entry(&a).0, Level::Warn);
    assert!(entry(&a).1.contains("to listen to"), "{:?}", entry(&a));

    // PLAY loops the place (with air around a short one).
    assert!(click(&a, Act::Pick(PLAY, k)));
    let lp = a.state().project.tracks[1].listen_loop.unwrap();
    assert!(lp.0 <= s.start && lp.1 >= s.end, "{lp:?} {s:?}");
    assert_eq!(a.state().selected, 1);
    assert!(a.ctl.playing.load(Ordering::Relaxed));
    a.ctl.playing.store(false, Ordering::Relaxed);

    // FIX: one step, only that place; the row stays, marked fixed.
    assert!(click(&a, Act::Pick(FIX, k)));
    assert_eq!(fixes(&a), 1);
    let f = a.state().project.tracks[1].spot_fixes[0].clone();
    assert!(f.covers(&s));
    a.ctl.playing.store(false, Ordering::Relaxed);
    assert!(
        wait(
            || a.spot_rows()
                .is_some_and(|v| v.iter().any(|r| r.fixed.is_some())),
            180
        ),
        "the fixed row"
    );
    assert_eq!(
        entry(&a).1.split(',').nth(1).map(str::trim),
        Some("1 fixed")
    );
    // The fixed mix measured again: the phase there is better or gone.
    assert!(wait(
        || a.state().info(1).is_some_and(|x| x.spots.is_some()),
        180
    ));
    let row = a
        .spot_rows()
        .unwrap()
        .into_iter()
        .find(|r| r.fixed.is_some())
        .unwrap();
    assert!(row.now.is_none_or(|v| v > s.value), "{row:?}");
    a.undo();
    assert_eq!(fixes(&a), 0);
    a.redo();
    assert_eq!(fixes(&a), 1);

    // UNDO on the row takes it away, as one step.
    let k = a
        .spot_rows()
        .unwrap()
        .iter()
        .position(|r| r.fixed.is_some())
        .unwrap();
    assert!(click(&a, Act::Pick(UNDO, k)));
    assert_eq!(fixes(&a), 0);
    a.undo();
    assert_eq!(fixes(&a), 1);
    a.redo();
    assert_eq!(fixes(&a), 0);

    // FIX ALL: every place with a fix, one step; UNDO ALL.
    assert!(wait(|| a.spot_rows().is_some(), 180));
    let n = a.fix_all_spots();
    assert!(n >= 1);
    let all: usize = a
        .state()
        .project
        .tracks
        .iter()
        .map(|t| t.spot_fixes.len())
        .sum();
    assert_eq!(all, n);
    assert_eq!(a.fix_all_spots(), 0, "nothing left");
    a.undo();
    assert_eq!(fixes(&a), 0);
    a.redo();
    assert!(click(&a, Act::Cmd(UNDO_ALL)));
    assert_eq!(fixes(&a), 0);

    a.ctl.playing.store(false, Ordering::Relaxed);
    a.quit.store(true, Ordering::Release);
    drop(a);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}
