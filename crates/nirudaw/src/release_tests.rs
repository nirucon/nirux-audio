//! 1.19 export: the release info, the genre levels, the sides, the CUE
//! sheet, ANALYSE LOUDNESS and the summary sentence.
use super::*;
use crate::ipc::FileCheck;
use crate::model::{Marker, Song};

fn songs(p: &mut Project, n: usize, beats: f64) {
    p.songs = (0..n)
        .map(|i| Song {
            id: 100 + i as u32,
            name: format!("Song {}", i + 1),
            start: i as f64 * beats,
            end: (i + 1) as f64 * beats,
            ..Default::default()
        })
        .collect();
}

/// The CUE sheet of an album file, byte for byte (the version line
/// aside): CATALOG, CD-TEXT, ISRC, a pregap as INDEX 00, m:s:f times.
#[test]
fn the_cue_sheet_is_golden() {
    let rate = 44100;
    let tracks = vec![
        CueTrack {
            title: "Kallt \"Ljus\"".into(),
            performer: "Ensamverk".into(),
            isrc: "SE-XYZ-27-00001".into(),
            pregap: 0,
            start: 0,
        },
        CueTrack {
            title: "Hamnen".into(),
            performer: "Ensamverk".into(),
            isrc: "bad".into(),
            // 2 s pregap before 3:00.
            pregap: 178 * rate as u64,
            start: 180 * rate as u64,
        },
        CueTrack {
            title: "Sista Natten".into(),
            performer: "".into(),
            isrc: "SEXYZ2700003".into(),
            pregap: 400 * rate as u64 + 22050,
            start: 400 * rate as u64 + 22050,
        },
    ];
    let cue = cue_sheet(
        "Kallt Ljus.wav",
        rate,
        "Kallt Ljus",
        "Ensamverk",
        "Dark Ambient",
        "2027",
        "0012345678905",
        &tracks,
    );
    let golden = format!(
        "REM GENRE \"Dark Ambient\"\n\
         REM DATE 2027\n\
         REM COMMENT \"NIRUDAW {}\"\n\
         CATALOG 0012345678905\n\
         PERFORMER \"Ensamverk\"\n\
         TITLE \"Kallt Ljus\"\n\
         FILE \"Kallt Ljus.wav\" WAVE\n\
         \x20 TRACK 01 AUDIO\n\
         \x20   TITLE \"Kallt 'Ljus'\"\n\
         \x20   PERFORMER \"Ensamverk\"\n\
         \x20   ISRC SEXYZ2700001\n\
         \x20   INDEX 01 00:00:00\n\
         \x20 TRACK 02 AUDIO\n\
         \x20   TITLE \"Hamnen\"\n\
         \x20   PERFORMER \"Ensamverk\"\n\
         \x20   INDEX 00 02:58:00\n\
         \x20   INDEX 01 03:00:00\n\
         \x20 TRACK 03 AUDIO\n\
         \x20   TITLE \"Sista Natten\"\n\
         \x20   ISRC SEXYZ2700003\n\
         \x20   INDEX 01 06:40:38\n",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(cue, golden);
    // Read back: each INDEX 01 is where its track starts (75 a second).
    let starts: Vec<u64> = cue
        .lines()
        .filter_map(|l| l.trim().strip_prefix("INDEX 01 "))
        .map(|t| {
            let v: Vec<u64> = t.split(':').map(|x| x.parse().unwrap()).collect();
            ((v[0] * 60 + v[1]) * 75 + v[2]) * rate as u64 / 75
        })
        .collect();
    let want: Vec<u64> = tracks
        .iter()
        .map(|t| (t.start as f64 * 75.0 / rate as f64).round() as u64 * rate as u64 / 75)
        .collect();
    assert_eq!(starts, want);
}

/// The genre levels and what each deliverable makes of them.
#[test]
fn the_genre_levels_and_the_deliverables() {
    let want = [
        ("dark-ambient", -14.0),
        ("ambient", -14.0),
        ("pagan", -13.0),
        ("acoustic", -13.0),
        ("death-industrial", -11.0),
        ("doom", -10.5),
        ("death-doom", -10.5),
        ("black-metal", -10.0),
        ("post-black", -10.0),
    ];
    for (name, lufs) in want {
        assert_eq!(parse_genre(name).map(|g| g.lufs), Some(lufs), "{name}");
    }
    assert!(parse_genre("polka").is_none());
    for g in GENRES {
        assert_eq!(genre_of_target(g.target).map(|x| x.lufs), Some(g.lufs));
        assert_eq!(genre_of_lufs(g.lufs).map(|x| x.short), Some(g.short));
    }
    let d = Some(-10.5);
    assert_eq!(deliverable_level(Bundle::Bandcamp, d, None), (d, -1.0));
    assert_eq!(deliverable_level(Bundle::Demo, d, None), (d, -1.0));
    assert_eq!(deliverable_level(Bundle::Cd, d, None), (d, -0.3));
    // A CD's ceiling can be lower, never over -0.3.
    assert_eq!(deliverable_level(Bundle::Cd, d, Some(-1.0)), (d, -1.0));
    assert_eq!(deliverable_level(Bundle::Cd, d, Some(0.0)), (d, -0.3));
    assert_eq!(
        deliverable_level(Bundle::Vinyl, d, None),
        (Some(-12.25), -1.0)
    );
    assert_eq!(
        deliverable_level(Bundle::Tape, d, None),
        (Some(-13.0), -1.0)
    );
    assert_eq!(
        deliverable_level(Bundle::Streaming, None, None),
        (Some(-14.0), -1.0)
    );
    assert_eq!(deliverable_level(Bundle::Vinyl, None, None), (None, -1.0));
    // Streaming: how loud each service plays it.
    let lines = platform_lines(-10.5, -1.0, false).join("\n");
    for s in [
        "Spotify",
        "YouTube",
        "Apple",
        "Tidal",
        "Amazon",
        "Deezer",
        "SoundCloud",
    ] {
        assert!(lines.contains(s), "{s}: {lines}");
    }
}

/// Sides: the fewest sides in order, warnings for long sides, an odd
/// number of record sides and more than one tape.
#[test]
fn side_lengths_and_their_warnings() {
    let min = |m: f64| m * 60.0;
    // 40 minutes on a 12" at 33: four sides of 10, under the comfortable
    // 18 (and an even number).
    let lens = [min(10.0), min(10.0), min(10.0), min(10.0)];
    let s = plan_sides(&lens, Medium::Lp12);
    assert_eq!(s.len(), 4, "{s:?}");
    assert_eq!((s[0].name.as_str(), s[0].songs.clone()), ("A", vec![0]));
    assert!(side_warnings(&s, Medium::Lp12).is_empty());
    // 22 minutes: two sides, both under the comfortable 18.
    let s = plan_sides(&[min(9.0), min(9.0), min(4.0)], Medium::Lp12);
    assert_eq!(s.len(), 2, "{s:?}");
    assert!(s.iter().all(|x| x.seconds <= min(18.0)), "{s:?}");
    // A song of 20 minutes: over the comfortable 18, under 22.
    let s = plan_sides(&[min(20.0), min(5.0)], Medium::Lp12);
    let w = side_warnings(&s, Medium::Lp12);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("comfortable 18:00"), "{w:?}");
    // 7": one song of 7 minutes is too long.
    let s = plan_sides(&[min(7.0), min(4.0)], Medium::Single7);
    let w = side_warnings(&s, Medium::Single7);
    assert!(w.iter().any(|x| x.contains("too long")), "{w:?}");
    // C60: 30 minutes a side; 50 minutes fit, 70 do not.
    let s = plan_sides(&[min(25.0), min(25.0)], Medium::C60);
    assert_eq!(s.len(), 2);
    assert!(side_warnings(&s, Medium::C60).is_empty());
    let s = plan_sides(&[min(25.0), min(25.0), min(20.0)], Medium::C60);
    let w = side_warnings(&s, Medium::C60);
    assert!(!w.is_empty(), "{s:?}");
    // C90 takes 45 a side.
    let s = plan_sides(&[min(40.0), min(40.0)], Medium::C90);
    assert!(side_warnings(&s, Medium::C90).is_empty(), "{s:?}");
    // An odd number of record sides.
    let s = plan_sides(&[min(17.0), min(17.0), min(17.0)], Medium::Lp12);
    if s.len() % 2 == 1 {
        assert!(side_warnings(&s, Medium::Lp12)
            .iter()
            .any(|x| x.contains("even")));
    }
    assert_eq!(Medium::parse("c90"), Some(Medium::C90));
    assert_eq!(Medium::parse("7-45"), Some(Medium::Single7));
}

/// MARKERS: a span from each marker to the next, named after it.
#[test]
fn marker_spans_run_to_the_next_marker() {
    let mut p = Project::new("Markers");
    let tm = TempoMap::new(&p.time, p.sample_rate);
    assert!(marker_spans(&p, &tm).is_empty());
    for (i, (b, n)) in [
        (8.0, "Riff"),
        (0.0, "Intro"),
        (8.5, "blip"),
        (16.0, ""),
        (12.0, "GOOD 1"),
    ]
        .iter()
        .enumerate()
    {
        p.markers.push(Marker {
            id: i as u32 + 1,
            name: n.to_string(),
            beat: *b,
            color: None,
        });
    }
    let s = marker_spans(&p, &tm);
    let names: Vec<&str> = s.iter().map(|x| x.0.as_str()).collect();
    // "Intro" runs to "Riff"; "blip" from 8.5 to 16.
    assert_eq!(s[0], ("Intro".to_string(), 0.0, 8.0));
    assert!(names.contains(&"blip"), "{names:?}");
    // "Riff" is half a beat long: left out.
    assert!(!names.contains(&"Riff"), "{names:?}");
    // A GOOD moment marks a take, not the form: no span starts or ends
    // there ("blip" runs on past it to 16).
    assert!(!names.iter().any(|n| n.starts_with("GOOD")), "{names:?}");
    let blip = s.iter().find(|x| x.0 == "blip").unwrap();
    assert_eq!((blip.1, blip.2), (8.5, 16.0));
}

/// The release info: problems in plain words, tags with the song's title
/// and ISRC, invalid ones left out, pruned with the songs.
#[test]
fn release_info_tags_and_problems() {
    let mut p = Project::new("Album");
    songs(&mut p, 2, 8.0);
    let mut r = Release {
        artist: "Ensamverk".into(),
        album: "Kallt Ljus".into(),
        year: "2027".into(),
        genre: "Dark Ambient".into(),
        upc: "123".into(),
        ..Default::default()
    };
    r.song_mut(100).title = "Första".into();
    r.song_mut(100).isrc = "SEXYZ2700001".into();
    r.song_mut(101).isrc = "nope".into();
    r.song_mut(999).title = "gone".into();
    r.prune(&p);
    assert!(r.songs.iter().all(|s| s.song != 999));
    let pr = r.problems(&p);
    assert!(pr.iter().any(|x| x.contains("UPC")), "{pr:?}");
    assert!(pr.iter().any(|x| x.contains("ISRC")), "{pr:?}");
    p.release = Some(Box::new(r));
    assert_eq!(album_title(&p), "Kallt Ljus");
    assert_eq!(song_title(&p, 0), "Första");
    assert_eq!(song_title(&p, 1), "Song 2");
    let dir = std::env::temp_dir();
    let t = tags(&p, &dir, "Första", "", "1/2", Some(0), true);
    assert_eq!(
        (t.artist.as_str(), t.album.as_str(), t.isrc.as_str()),
        ("Ensamverk", "Kallt Ljus", "SEXYZ2700001")
    );
    let t = tags(&p, &dir, "Song 2", "", "2/2", Some(1), true);
    assert!(t.isrc.is_empty(), "an invalid ISRC is not written");
    // Old projects: no release info, nothing changes.
    let q = Project::new("Old");
    assert!(of(&q).is_empty());
    assert!(q.release.is_none());
}

/// The dynamics left: flat masters warned, the quiet genres want more.
#[test]
fn dynamics_left_and_too_flat() {
    let f = |plr: f32, lra: f32| FileCheck {
        name: "x.wav".into(),
        seconds: 200.0,
        lufs: -10.0,
        true_peak: -1.0,
        lra,
        plr,
        clipped: 0,
        limited_db: 0.0,
        warnings: vec![],
    };
    let (line, w) = dynamics(&[f(12.5, 7.0)], Some(-14.0));
    assert_eq!(line, "Dynamics left: PLR 12.5 dB, LRA 7.0 LU (open)");
    assert!(w.is_empty());
    let (_, w) = dynamics(&[f(8.0, 5.0)], Some(-14.0));
    assert!(w[0].contains("too flat"), "{w:?}");
    let (_, w) = dynamics(&[f(8.0, 5.0)], Some(-10.0));
    assert!(w.is_empty(), "metal at PLR 8 is fine: {w:?}");
    let (_, w) = dynamics(&[f(5.5, 1.5)], Some(-10.0));
    assert_eq!(w.len(), 2, "{w:?}");
}

/// ANALYSE LOUDNESS: a sine at -20 dBFS peak reads about -23 LUFS.
#[test]
fn a_reading_of_a_sine() {
    let rate = 48000;
    let x: Vec<f32> = (0..rate * 10)
        .map(|i| 0.1 * (i as f32 * 997.0 * std::f32::consts::TAU / rate as f32).sin())
        .collect();
    let r = measure(&x, &x, rate as u32);
    // A 997 Hz stereo sine of amplitude 0.1: -20 dBFS peak, -23 dB RMS,
    // plus 3 dB for two channels: about -20 LUFS.
    assert!((r.lufs + 20.0).abs() < 0.5, "{r:?}");
    assert!((r.tp + 20.0).abs() < 0.3, "{r:?}");
    assert!(r.lra < 0.5);
    let line = r.line("TONE");
    assert!(line.starts_with("TONE: -20."), "{line}");
    assert!(
        line.contains("LUFS-I") && line.contains("dBTP (0:10)"),
        "{line}"
    );
    assert_eq!(
        measure(&[0.0; 4800], &[0.0; 4800], 48000).line("X"),
        "X: almost silent"
    );
}

/// The one sentence above EXPORT.
#[test]
fn the_summary_sentence() {
    let mut p = Project::new("Summary");
    songs(&mut p, 4, 8.0);
    // 120 BPM: 8 beats are 4 s, four songs 16 s.
    let spec = ExportSpec {
        what: ExportWhat::Album,
        normalize: Some(-10.5),
        level: true,
        ..Default::default()
    };
    assert_eq!(
        summary(&p, &spec),
        "4 files: all 4 songs, the mix through the master, WAV 24 at 48 kHz, DOOM level -10.5 LUFS, tail auto, 0:16 in all."
    );
    let spec = ExportSpec {
        what: ExportWhat::Album,
        songs: vec![0, 2],
        bundle: Some(Bundle::Cd),
        tail: false,
        album_file: true,
        ..Default::default()
    };
    assert_eq!(
        summary(&p, &spec),
        "2 files: songs 1, 3, the mix through the master, CD deliverable, no tail, 0:08 in all, and the album as one file with a CUE sheet."
    );
    let spec = ExportSpec {
        what: ExportWhat::Mix,
        tail_secs: Some(5.0),
        format: ExportFormat::Mp3Cbr320,
        ..Default::default()
    };
    assert_eq!(
        summary(&p, &spec),
        "1 file: the whole project, the mix through the master, MP3 320 at 48 kHz, tail 5 s, 0:16 in all."
    );
}
