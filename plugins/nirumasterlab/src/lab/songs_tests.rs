//! Song starts (track markers), hearing a join and the NIRUDAW round trip
//! through the app (0.60), with a generated album and a stand-in
//! `nirudaw`.
use crate::lab::app::{self, App, JOIN_SECONDS};
use crate::lab::*;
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

fn setup(dir: &std::path::Path) -> (Arc<App>, std::thread::JoinHandle<()>) {
    let _ = std::fs::remove_dir_all(dir);
    let project = demo_project(dir, 2, 8.0);
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(
        || a.state().info(1).is_some_and(|i| i.probe.is_some()),
        120
    ));
    (a, w)
}

#[test]
fn song_starts_the_join_and_nirudaw() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-songs-app-{}", std::process::id()));
    let (a, w) = setup(&dir);
    let lay = a.state().layout();
    let s0 = lay.tracks[0];
    // A song start at the playhead, selected, one undo step.
    a.seek_time(s0.start + 3.0);
    a.add_track_marker();
    let m = a.state().project.tracks[0].markers.clone();
    assert_eq!(m.len(), 1);
    assert!((m[0].at - 3.0).abs() < 0.01, "{}", m[0].at);
    assert_eq!(a.state().marker, Some((0, 0)));
    assert_eq!(a.state().project.song_number(1, 0), 3);
    a.undo();
    assert!(a.state().project.tracks[0].markers.is_empty());
    a.redo();
    assert_eq!(a.state().project.tracks[0].markers.len(), 1);
    // Too near the start: nothing.
    a.seek_time(s0.start + 0.2);
    a.add_track_marker();
    assert_eq!(a.state().project.tracks[0].markers.len(), 1);
    // The join at the selected marker: 5 s before and after, then stop.
    a.listen_join();
    let rate = a.state().out_rate as f64;
    let at = s0.start + 3.0;
    let from = (at - JOIN_SECONDS).max(s0.start);
    assert!((a.playhead() - from).abs() < 0.01, "{}", a.playhead());
    let stop = a.ctl.stop_at.load(Ordering::Relaxed) as f64 / rate;
    assert!((stop - (at + JOIN_SECONDS)).abs() < 0.01, "{stop}");
    a.ctl.playing.store(false, Ordering::Relaxed);
    // The snap helpers move it (or say why not) as one step each.
    let depth = a.state().history.depth();
    a.snap_marker(false);
    let q = a.state().project.tracks[0].markers[0].at;
    assert!((q - 3.0).abs() <= 0.26, "{q}");
    assert!(a.state().history.depth() <= depth + 1);
    // Delete.
    assert!(a.delete_track_marker());
    assert!(a.state().project.tracks[0].markers.is_empty());
    assert!(!a.delete_track_marker());
    // IN NIRUDAW with a stand-in program: the project is made once, the
    // export folder is watched and a new mix there is offered.
    let fake = dir.join("fake-nirudaw");
    let log = dir.join("nirudaw.log");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nif [ \"$1\" = new ]; then mkdir -p \"$6\" && echo '{{}}' > \"$6/project.json\"; fi\n",
            log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("NIRUDAW_BIN", &fake);
    a.open_in_nirudaw(1);
    let daw = a.state().project.tracks[1].nirudaw.clone();
    assert!(!daw.is_empty(), "the project is kept on the track");
    let daw = std::path::PathBuf::from(daw);
    assert!(daw.join("project.json").exists());
    assert!(daw.join("export").is_dir());
    a.open_in_nirudaw(1);
    assert!(wait(
        || std::fs::read_to_string(&log)
            .unwrap_or_default()
            .matches("open ")
            .count()
            == 2,
        10
    ));
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.matches("new ").count(), 1, "{text}");
    std::env::remove_var("NIRUDAW_BIN");
    // A mix exported in NIRUDAW is offered for track 2.
    let (l, r) = nirumasterlab_core::presets::test_mix(48000.0, 7.0);
    let tmp = dir.join("export.tmp");
    nirumasterlab_core::wav::write_file(
        &tmp,
        48000,
        &[&l, &r],
        nirumasterlab_core::wav::SampleFormat::Int24,
        &Default::default(),
    )
    .unwrap();
    let new_mix = daw.join("export").join("Song 2 with bells.wav");
    std::fs::rename(&tmp, &new_mix).unwrap();
    assert!(
        wait(
            || a.state().offers.iter().any(|o| o.0 == 1 && o.1 == new_mix),
            20
        ),
        "offered: {:?}",
        a.state().offers
    );
    a.state().selected = 1;
    a.replace_mix(1, 0, &new_mix);
    assert_eq!(a.state().project.tracks[1].file, new_mix.to_string_lossy());
    assert!(a.state().offers.is_empty());
    a.quit.store(true, Ordering::Relaxed);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}
