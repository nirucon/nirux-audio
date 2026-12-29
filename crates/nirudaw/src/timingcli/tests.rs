//! 1.11.0 quant2: the commands on a project of synthetic hand percussion
//! (`tempofrom::tests`).
use super::*;
use crate::tempofrom::tests::{count_times, hand_percussion, mics, project_with, tmp, tp};

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// A project of four mics, 24 bars at 100 BPM from bar 3, played 30 ms
/// ahead with human timing and a few bad hits, saved in `dir`.
fn session(name: &str) -> (PathBuf, Project) {
    let dir = tmp(name);
    let truth = count_times(4.8 - 0.030, 96, 1.0, |_| 100.0);
    let hits = hand_percussion(&truth, 4, 0.006, 0.040);
    let m = mics(&hits, truth.last().unwrap() + 3.0);
    let time = crate::model::Time {
        tempo: vec![tp(0.0, 100.0)],
        ..Default::default()
    };
    let mut p = project_with(&dir, &["CONGAS", "TOM L", "TOM R", "OH"], &m, time);
    p.songs = vec![
        crate::model::Song {
            id: 1,
            name: "FIRST".into(),
            start: 0.0,
            end: 56.0,
            key: String::new(),
            color: 0,
        },
        crate::model::Song {
            id: 2,
            name: "SECOND".into(),
            start: 56.0,
            end: 120.0,
            key: String::new(),
            color: 0,
        },
    ];
    crate::project::save(&dir, &p).unwrap();
    (dir, p)
}

#[test]
fn timing_prints_a_row_per_song() {
    let (dir, _) = session("timing");
    let d = dir.to_str().unwrap();
    let grid = timing_run(&args(&[d, "--tracks", "CONGAS,TOM L,TOM R,OH"])).unwrap();
    eprintln!("{grid}");
    assert!(grid.starts_with("| song | hits | p50 | p90 | >20 ms | >30 ms |"));
    assert!(grid.contains("| FIRST |") && grid.contains("| SECOND |"));
    assert!(grid.contains("REFERENCE GRID: "));
    // Against the grid the playing is 30 ms early; against its own
    // groove the median is small.
    let local = timing_run(&args(&[
        d,
        "--tracks",
        "congas,tom l,tom r,oh",
        "--reference",
        "local",
        "--songs",
        "SECOND",
    ]))
    .unwrap();
    eprintln!("{local}");
    assert!(!local.contains("| FIRST |"));
    let p50 = |t: &str, song: &str| -> f64 {
        let row = t
            .lines()
            .find(|l| l.starts_with(&format!("| {song} |")))
            .unwrap();
        row.split('|')
            .nth(3)
            .unwrap()
            .trim()
            .trim_end_matches(" ms")
            .parse()
            .unwrap()
    };
    assert!(p50(&grid, "SECOND") > 20.0);
    assert!(p50(&local, "SECOND") < 8.0);
    assert!(timing_run(&args(&[d, "--tracks", "NOPE"]))
        .unwrap_err()
        .contains("no track"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Without --apply nothing changes; with it the new takes are rendered,
/// the recordings stay under TAKES, a version keeps the project as it
/// was, and it is saved. The same settings twice give the same files.
#[test]
fn quantize_dry_run_and_apply() {
    let (dir, p0) = session("quantize");
    let d = dir.to_str().unwrap();
    let a = [
        d,
        "--tracks",
        "CONGAS,TOM L,TOM R,OH",
        "--preset",
        "fix the worst",
        "--range",
        "8:104",
    ];
    let dry = quantize_run(&args(&a), false).unwrap();
    eprintln!("{dry}");
    assert!(dry.contains("would move"));
    assert_eq!(
        crate::project::load(&dir, false).unwrap(),
        p0,
        "a dry run changes nothing"
    );
    let versions = crate::project::versions(&dir).len();
    let mut b = a.to_vec();
    b.push("--apply");
    let out = quantize_run(&args(&b), false).unwrap();
    eprintln!("{out}");
    let p = crate::project::load(&dir, false).unwrap();
    assert!(
        crate::project::versions(&dir).len() > versions,
        "a version first"
    );
    for t in &p.tracks {
        let c = &t.clips[0];
        assert_eq!(c.takes(), 2, "{}: the recording stays under TAKES", t.name);
        assert!(crate::warp::warp_of(c).is_some());
    }
    // Several ranges in one clip are one take.
    let mut c = a.to_vec();
    c.extend(["--range", "120:160", "--apply"]);
    quantize_run(&args(&c), false).unwrap();
    let p2 = crate::project::load(&dir, false).unwrap();
    assert_eq!(p2.tracks[0].clips[0].takes(), 2, "replaced, not added");
    let _ = std::fs::remove_dir_all(dir);
}

/// 1.12.1: after QUANTIZE AUDIO, `timing` measures the warped takes
/// that play (it read the recordings under them before), so the
/// improvement shows; QUANTIZE AUDIO still reads the recordings.
#[test]
fn timing_after_quantize_measures_the_takes_that_play() {
    let (dir, _) = session("timing-played");
    let d = dir.to_str().unwrap();
    let tracks = ["--tracks", "CONGAS,TOM L,TOM R,OH"];
    let mut t = vec![d];
    t.extend(tracks);
    let p90 = |out: &str| -> f64 {
        let row = out.lines().find(|l| l.starts_with("| SECOND |")).unwrap();
        row.split('|')
            .nth(4)
            .unwrap()
            .trim()
            .trim_end_matches(" ms")
            .parse()
            .unwrap()
    };
    let before = timing_run(&args(&t)).unwrap();
    eprintln!("{before}");
    let mut q = t.clone();
    q.extend(["--preset", "on the grid", "--apply"]);
    quantize_run(&args(&q), false).unwrap();
    let p = crate::project::load(&dir, false).unwrap();
    assert!(crate::warp::warp_of(&p.tracks[0].clips[0]).is_some());
    let after = timing_run(&args(&t)).unwrap();
    eprintln!("{after}");
    assert!(p90(&before) > 25.0, "{before}");
    assert!(
        p90(&after) < p90(&before) / 3.0,
        "the quantized takes are measured:\n{before}\n{after}"
    );
    // A dry run quantizes from the recordings again: as much to move as
    // the first time.
    let mut dry = t.clone();
    dry.extend(["--preset", "on the grid"]);
    let again = quantize_run(&args(&dry), false).unwrap();
    assert!(again.contains("would move"), "{again}");
    assert!(!again.contains("0 hits would move"), "{again}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tempo_from_previews_and_applies() {
    let (dir, p0) = session("tempo");
    let d = dir.to_str().unwrap();
    let a = [d, "--tracks", "TOM L,TOM R,CONGAS", "--range", "8:104"];
    let pre = tempo_from_run(&args(&a), false).unwrap();
    eprintln!("{pre}");
    assert!(pre.contains("bars 3-26"), "{pre}");
    assert_eq!(crate::project::load(&dir, false).unwrap(), p0);
    let mut b = a.to_vec();
    b.push("--apply");
    tempo_from_run(&args(&b), false).unwrap();
    let p = crate::project::load(&dir, false).unwrap();
    assert_ne!(p.time, p0.time);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    // Bar 3 now sounds 30 ms earlier, on the playing.
    assert!((tm.beat_to_secs(8.0) - (4.8 - 0.030)).abs() < 0.006);
    // The audio stays where it sounds.
    let ot = TempoMap::new(&p0.time, p0.sample_rate);
    for (t0, t1) in p0.tracks.iter().zip(&p.tracks) {
        let (a, b) = (&t0.clips[0], &t1.clips[0]);
        assert!((ot.beat_to_secs(a.start) - tm.beat_to_secs(b.start)).abs() < 1e-6);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_lock_in_niruvault_refuses() {
    let dir = Path::new("/nonexistent/NIRUDAW/Album");
    let status = |lock: &str, open: &str| {
        format!(
            r#"{{"projects":[{{"path":"/nonexistent/NIRUDAW/Album","lock":{lock},"open_here":{open}}}]}}"#
        )
    };
    assert_eq!(lock_in_status(&status("null", "null"), dir, 100), None);
    assert_eq!(
        lock_in_status(
            &status(
                r#"{"host":"niruxwork","app":"reaper","since":0,"expires":0}"#,
                "null"
            ),
            dir,
            100
        )
        .as_deref(),
        Some("on niruxwork in REAPER")
    );
    assert_eq!(
        lock_in_status(
            &status(
                r#"{"host":"void3","app":"nirudaw","since":0,"expires":50}"#,
                "null"
            ),
            dir,
            100
        ),
        None,
        "an expired lock"
    );
    assert_eq!(
        lock_in_status(&status("null", r#"{"app":"nirudaw"}"#), dir, 100).as_deref(),
        Some("in a DAW on this computer")
    );
    assert_eq!(lock_in_status("{}", dir, 100), None);
}
