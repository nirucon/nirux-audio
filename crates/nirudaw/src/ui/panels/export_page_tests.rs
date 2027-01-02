//! The export panel on screen (`NIRUDAW_SHOTS=<dir> cargo test
//! export_shots`): laptop and desktop sizes, two themes, the states
//! of RANGE, STEMS, QUICK MASTER and the RELEASE CHECK; and what its
//! choices send.
use super::*;
use crate::model::{Part, Song};
use crate::release::Release;
use crate::ui::edit_tests::{demo, tmpdir, Fx};
use niruaudio::gui::canvas::Fonts;
use std::sync::Arc;

fn songs_and_parts(fx: &mut Fx) {
    fx.p.songs = ["Kallt Ljus", "Hamnen", "Sista Natten", "Utan Namn"]
        .iter()
        .enumerate()
        .map(|(i, n)| Song {
            id: 100 + i as u32,
            name: n.to_string(),
            start: i as f64 * 8.0,
            end: i as f64 * 8.0 + 8.0,
            ..Default::default()
        })
        .collect();
    fx.p.parts = ["Intro", "Verse", "Chorus"]
        .iter()
        .enumerate()
        .map(|(i, n)| Part {
            id: 200 + i as u32,
            name: n.to_string(),
            start: i as f64 * 4.0,
            end: i as f64 * 4.0 + 4.0,
            hold: false,
            change: Default::default(),
            fade_ms: 0,
            color: 0,
        })
        .collect();
    fx.version += 1;
}

/// Release info for the demo songs and a queue of two recipes.
fn release_demo(p: &crate::model::Project) -> Release {
    let mut r = Release {
        artist: "Ensamverk".into(),
        album: "Kallt Ljus".into(),
        year: "2027".into(),
        genre: "Dark Ambient".into(),
        upc: "0012345678905".into(),
        ..Default::default()
    };
    for (k, s) in p.songs.iter().enumerate() {
        let m = r.song_mut(s.id);
        m.title = format!("{} (album)", s.name);
        m.isrc = format!("SEXYZ270000{}", k + 1);
        m.pregap = (k == 1).then_some(3.0);
    }
    r.queue = vec![
        Recipe {
            name: "SONGS · MIX · BANDCAMP".into(),
            spec: ExportSpec {
                what: ExportWhat::Album,
                bundle: Some(Bundle::Bandcamp),
                normalize: Some(-14.0),
                level: true,
                ..Default::default()
            },
        },
        Recipe {
            name: "ALL DELIVERABLES".into(),
            spec: ExportSpec {
                what: ExportWhat::Album,
                bundle: Some(Bundle::All),
                ..Default::default()
            },
        },
    ];
    r
}

fn picture(p: &mut Panels, fx: &Fx, st: &EngineState, w: u32, h: u32, path: &std::path::Path) {
    let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let pal = &fx.pal;
    c.rect(R::new(0.0, 0.0, w as f32, h as f32), pal.chassis, 1.0);
    let area = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
    let r = p.rect_at(area, 1.0);
    p.draw(&mut c, r, st, &fx.ctx());
    // Nothing drawn below the panel, no button under a later one.
    for (a, ha) in &p.hits {
        assert!(a.bottom() <= r.bottom() + 0.5, "{ha:?} below the panel");
        for (b, hb) in &p.hits {
            if ha != hb && a != b {
                let x = a.x.max(b.x) < a.right().min(b.right()) - 0.5;
                let y = a.y.max(b.y) < a.bottom().min(b.bottom()) - 0.5;
                assert!(!(x && y), "{ha:?} overlaps {hb:?} at {w}x{h}");
            }
        }
    }
    pm.save_png(path).expect("png");
}

fn check() -> ReleaseCheck {
    let f = |name: &str, lufs: f32, tp: f32, lra: f32, w: Vec<String>| FileCheck {
        name: name.into(),
        seconds: 240.0,
        lufs,
        true_peak: tp,
        lra,
        plr: tp - lufs,
        clipped: 0,
        limited_db: 0.0,
        warnings: w,
    };
    ReleaseCheck {
        files: vec![
            f("01 Kallt Ljus.wav", -14.0, -1.1, 6.2, vec![]),
            f(
                "02 Hamnen.wav",
                -9.6,
                0.3,
                3.1,
                vec![
                    "true peak 0.3 dBTP is over -1 dBTP: it can distort as MP3 or on streaming"
                        .into(),
                    "-9.6 LUFS is louder than streaming plays (-14): it is turned down 4.4 dB"
                        .into(),
                ],
            ),
            f("03 Sista Natten.wav", -16.2, -2.4, 9.8, vec![]),
            f("04 Utan Namn.wav", -15.1, -1.9, 7.7, vec![]),
        ],
        warnings: vec![
            "the files differ by 6.6 LU (02 Hamnen.wav loudest, 03 Sista Natten.wav quietest): LEVEL SONGS evens them".into(),
        ],
        written: true,
        paths: vec!["/tmp/01 Kallt Ljus.wav".into()],
        platforms: release::platform_lines(-11.0, -1.0, false),
        dynamics: "Dynamics left: PLR 9.8 dB, LRA 6.2 LU (open)".into(),
    }
}

#[test]
fn export_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("shots dir");
    }
    let dir = tmpdir("export-shots");
    let to = |n: &str| match &out {
        Some(o) => o.join(n),
        None => dir.join(n),
    };
    let mut fx = demo(&dir);
    songs_and_parts(&mut fx);
    for (theme, tag) in [
        (None, "default"),
        (Some("niru-carl-larsson"), "carl-larsson"),
    ] {
        if let Some(t) = theme {
            fx.theme(t);
        }
        for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
            let size = format!("{w}x{h}");
            let st = EngineState {
                project: fx.p.clone(),
                ..Default::default()
            };
            let mut p = Panels::new();
            p.show(PanelKind::Export, false);
            p.ex.smart = false;
            picture(
                &mut p,
                &fx,
                &st,
                w,
                h,
                &to(&format!("export-{tag}-{size}-project.png")),
            );
            // SONGS: two picked, WAV 16 at 44.1 shaped, LEVEL -14,
            // and a release check after the export.
            p.ex.rng = Rng::Songs;
            p.ex.songs = [0, 2].into_iter().collect();
            p.format = ExportFormat::Wav16;
            p.ex.rate = Some(44100);
            p.ex.shaped = true;
            p.ex.level = true;
            p.norm = Some(-14.0);
            p.gap = 2.0;
            let mut st2 = EngineState {
                project: fx.p.clone(),
                export_check: Some(check()),
                ..Default::default()
            };
            st2.progress = Some(("Export".into(), 1.0));
            picture(
                &mut p,
                &fx,
                &st2,
                w,
                h,
                &to(&format!("export-{tag}-{size}-songs-check.png")),
            );
            // STEMS of the parts, MP3 with the artist.
            p.ex.rng = Rng::Parts;
            p.what = ExportWhat::Stems;
            p.format = ExportFormat::Mp3Cbr320;
            p.ex.tail = TailUi::Secs(5.0);
            picture(
                &mut p,
                &fx,
                &st,
                w,
                h,
                &to(&format!("export-{tag}-{size}-stems-parts.png")),
            );
            // 1.19 export: SIDES of a 12", PICKED TRACKS through the
            // master, a genre level and an armed deliverable.
            p.what = ExportWhat::Mix;
            p.ex.rng = Rng::Sides;
            p.ex.source = Source::Picked;
            p.ex.picked = vec![1, 2];
            p.norm = Some(-10.5);
            p.ex.armed = Some(Bundle::Vinyl);
            picture(
                &mut p,
                &fx,
                &st,
                w,
                h,
                &to(&format!("export-{tag}-{size}-sides-picked.png")),
            );
            p.ex.rng = Rng::Markers;
            p.ex.source = Source::Stems;
            p.what = ExportWhat::Stems;
            p.ex.armed = None;
            picture(
                &mut p,
                &fx,
                &st,
                w,
                h,
                &to(&format!("export-{tag}-{size}-markers-stems.png")),
            );
            // RELEASE INFO and the QUEUE.
            let mut fx2 = demo(&dir);
            songs_and_parts(&mut fx2);
            if let Some(t) = theme {
                fx2.theme(t);
            }
            fx2.p.release = Some(Box::new(release_demo(&fx2.p)));
            let st3 = EngineState {
                project: fx2.p.clone(),
                ..Default::default()
            };
            p.ex.tab = Tab::Info;
            picture(
                &mut p,
                &fx2,
                &st3,
                w,
                h,
                &to(&format!("export-{tag}-{size}-release-info.png")),
            );
            p.ex.tab = Tab::Queue;
            picture(
                &mut p,
                &fx2,
                &st3,
                w,
                h,
                &to(&format!("export-{tag}-{size}-queue.png")),
            );
            p.ex.tab = Tab::Export;
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn sent(out: &[PanelOut]) -> Vec<ToEngine> {
    out.iter()
        .filter_map(|o| match o {
            PanelOut::Send(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

/// What the choices send: the default is the export of 1.10 (the
/// same spec), SONGS with all songs is EXPORT ALBUM, a pick is the
/// songs picked, a bundle is the spec with it, CHECK asks first.
#[test]
fn the_choices_make_the_spec() {
    let dir = tmpdir("export-spec");
    let mut fx = demo(&dir);
    songs_and_parts(&mut fx);
    let st = EngineState::default();
    let mut p = Panels::new();
    p.show(PanelKind::Export, false);
    p.ex.smart = false;
    let ctx = fx.ctx();
    let base = p.export_spec(&ctx).unwrap();
    assert_eq!(base, ExportSpec::default());
    let mut out = Vec::new();
    p.export_go(None, &ctx, &mut out);
    assert_eq!(
        sent(&out),
        vec![ToEngine::Export {
            spec: ExportSpec::default()
        }]
    );
    // SONGS: all of them is the album as before.
    p.export_hit(EHit::Rng(Rng::Songs), &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!((s.what, s.songs.len()), (ExportWhat::Album, 0));
    // A click on a song picks it alone, another adds one.
    p.export_hit(EHit::Song(2), &st, &ctx, &mut out);
    p.export_hit(EHit::Song(0), &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).unwrap().songs, vec![0, 2]);
    p.export_hit(EHit::All, &st, &ctx, &mut out);
    assert!(p.export_spec(&ctx).unwrap().songs.is_empty());
    // PARTS, STEMS.
    p.export_hit(EHit::Rng(Rng::Parts), &st, &ctx, &mut out);
    p.export_hit(EHit::Part(1), &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!((s.what, s.parts.clone()), (ExportWhat::Mix, vec![1]));
    p.export_hit(EHit::Source(Source::Stems), &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).unwrap().what, ExportWhat::Stems);
    p.export_hit(EHit::Source(Source::Mix), &st, &ctx, &mut out);
    // LOOP and SELECTION.
    p.export_hit(EHit::Rng(Rng::Loop), &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!(s.what, ExportWhat::Region);
    assert_eq!(s.range, Some((fx.p.looping.start, fx.p.looping.end)));
    p.export_hit(EHit::Rng(Rng::Selection), &st, &ctx, &mut out);
    assert!(p.export_spec(&ctx).is_err(), "nothing selected");
    p.set_export_selection(Some((2.0, 6.0)));
    assert_eq!(p.export_spec(&ctx).unwrap().range, Some((2.0, 6.0)));
    // TAIL, RATE, DITHER, LEVEL, CEILING.
    p.export_hit(EHit::Tail(2), &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).unwrap().tail_secs, Some(5.0));
    p.export_hit(EHit::Tail(2), &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).unwrap().tail_secs, Some(10.0));
    p.export_hit(EHit::Tail(1), &st, &ctx, &mut out);
    assert!(!p.export_spec(&ctx).unwrap().tail);
    p.export_hit(EHit::Rate, &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).unwrap().rate, Some(44100));
    p.export_hit(EHit::Shaped, &st, &ctx, &mut out);
    assert!(!p.export_spec(&ctx).unwrap().shaped, "only for 16 bits");
    p.format = ExportFormat::Flac16;
    assert!(p.export_spec(&ctx).unwrap().shaped);
    p.export_hit(EHit::Level, &st, &ctx, &mut out);
    p.export_hit(EHit::Ceiling, &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert!(s.level);
    assert_eq!(s.ceiling, Some(-0.3));
    // From TOOLS or COMMANDS a bundle only lights its button.
    let mut armed = Vec::new();
    p.export_bundle(Bundle::Cd, &mut armed);
    assert!(armed.iter().all(|o| !matches!(o, PanelOut::Send(_))));
    assert_eq!(p.ex.armed, Some(Bundle::Cd));
    // A bundle and CHECK.
    out.clear();
    p.export_hit(EHit::Bundle(Bundle::Streaming), &st, &ctx, &mut out);
    match sent(&out).as_slice() {
        [ToEngine::Export { spec }] => assert_eq!(spec.bundle, Some(Bundle::Streaming)),
        o => panic!("{o:?}"),
    }
    out.clear();
    p.export_hit(EHit::Check, &st, &ctx, &mut out);
    assert!(matches!(
        sent(&out).as_slice(),
        [ToEngine::ExportCheck { .. }]
    ));
    // EXPORT ALBUM in the song menu opens on SONGS.
    open_on_songs();
    let mut q = Panels::new();
    q.show(PanelKind::Export, false);
    q.export_smart(&ctx);
    assert_eq!(q.ex.rng, Rng::Songs);
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+E: a time selection, selected clips (on one track: each on its
/// own), songs, else the project with TAIL AUTO.
#[test]
fn the_smart_default() {
    assert_eq!(
        smart_default(true, &[(1, 5)], true),
        (Rng::Selection, Source::Mix)
    );
    assert_eq!(
        smart_default(false, &[(1, 5), (1, 6)], true),
        (Rng::Selection, Source::EachClip)
    );
    assert_eq!(
        smart_default(false, &[(1, 5), (2, 6)], false),
        (Rng::Selection, Source::Mix)
    );
    assert_eq!(
        smart_default(false, &[(1, 5)], true),
        (Rng::Selection, Source::Mix)
    );
    assert_eq!(smart_default(false, &[], true), (Rng::Songs, Source::Mix));
    assert_eq!(
        smart_default(false, &[], false),
        (Rng::Project, Source::Mix)
    );
    // In the panel: the demo with songs opens on SONGS (Enter exports
    // them); a time selection wins; two clips of one track: EACH CLIP.
    let dir = tmpdir("export-smart");
    let mut fx = demo(&dir);
    songs_and_parts(&mut fx);
    let st = EngineState::default();
    let mut p = Panels::new();
    p.show(PanelKind::Export, false);
    let mut out = Vec::new();
    p.export_go(None, &fx.ctx(), &mut out);
    assert_eq!(p.ex.rng, Rng::Songs);
    match sent(&out).as_slice() {
        [ToEngine::Export { spec }] => assert_eq!(spec.what, ExportWhat::Album),
        o => panic!("{o:?}"),
    }
    p.show(PanelKind::Export, false);
    p.set_export_selection(Some((1.0, 3.0)));
    p.export_hit(EHit::Tail(0), &st, &fx.ctx(), &mut out);
    assert_eq!(p.ex.rng, Rng::Selection);
    let mut c = (*fx.p.tracks[0].clips[0]).clone();
    c.id = 9999;
    c.start += 64.0;
    Arc::make_mut(&mut fx.p.tracks[0]).clips.push(Arc::new(c));
    fx.ui.clips = vec![fx.p.tracks[0].clips[0].id, 9999];
    p.show(PanelKind::Export, false);
    p.set_export_selection(None);
    p.export_hit(EHit::Tail(0), &st, &fx.ctx(), &mut out);
    assert_eq!((p.ex.rng, p.ex.source), (Rng::Selection, Source::EachClip));
    assert_eq!(p.export_spec(&fx.ctx()).unwrap().each_clip, fx.ui.clips);
    let _ = std::fs::remove_dir_all(dir);
}

/// Keys 1 to 7 choose the RANGE (not while a field is typed in).
#[test]
fn keys_one_to_seven_choose_the_range() {
    let dir = tmpdir("export-keys");
    let mut fx = demo(&dir);
    songs_and_parts(&mut fx);
    let st = EngineState::default();
    let mut p = Panels::new();
    p.show(PanelKind::Export, false);
    let mut out = Vec::new();
    for (k, r) in Rng::ALL.iter().enumerate() {
        let key = KeyEvent::text(&format!("{}", k + 1));
        assert!(p.key(&key, &st, &fx.ctx(), &mut out), "key {}", k + 1);
        assert_eq!(p.ex.rng, *r);
    }
    // In RELEASE INFO the digits are typed (and kept as an Op).
    p.ex.tab = Tab::Info;
    p.focus = Some(Field::Rel(2));
    assert!(p.key(&KeyEvent::text("2"), &st, &fx.ctx(), &mut out));
    assert_eq!(p.ex.rng, Rng::Sides);
    assert_eq!(p.ex.rel[2].text(), "2");
    assert!(out
        .iter()
        .any(|o| matches!(o, PanelOut::Op(Op::SetRelease { .. }))));
    // Enter goes to the next field, it does not export.
    out.clear();
    assert!(p.key(&KeyEvent::key(Key::Enter), &st, &fx.ctx(), &mut out));
    assert_eq!(p.focus, Some(Field::Rel(3)));
    assert!(sent(&out).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// EXPORT TRACK... and EXPORT CLIP... open the panel set for them; the
/// sources, sides, genres and the queue make their spec and ops.
#[test]
fn the_sources_and_the_queue() {
    let dir = tmpdir("export-sources");
    let mut fx = demo(&dir);
    songs_and_parts(&mut fx);
    let st = EngineState::default();
    let ctx = fx.ctx();
    let t = fx.p.tracks[1].id;
    open_on_track(t);
    assert!(take_open_request());
    assert!(!take_open_request(), "once");
    let mut p = Panels::new();
    p.show(PanelKind::Export, false);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!((s.picked.clone(), s.sound), (vec![t], Some(TrackSound::Fx)));
    let c = fx.p.tracks[0].clips[0].id;
    open_on_clips(vec![c]);
    p.show(PanelKind::Export, false);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!(s.each_clip, vec![c]);
    let mut out = Vec::new();
    p.export_hit(EHit::Rng(Rng::Project), &st, &ctx, &mut out);
    // BUS STEMS; STEMS through the master with a track left out.
    p.export_hit(EHit::Source(Source::BusStems), &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert!(s.bus_stems && s.what == ExportWhat::Stems);
    p.export_hit(EHit::Source(Source::Stems), &st, &ctx, &mut out);
    p.export_hit(EHit::StemsMaster, &st, &ctx, &mut out);
    p.stems_off.insert(t);
    let s = p.export_spec(&ctx).unwrap();
    assert!(s.stems_master && !s.only.is_empty() && !s.only.contains(&t));
    p.stems_off.clear();
    // SIDES of a C60; MARKERS need markers.
    p.export_hit(EHit::Source(Source::Mix), &st, &ctx, &mut out);
    p.export_hit(EHit::Medium(Medium::C60), &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!((s.sides, s.what), (Some(Medium::C60), ExportWhat::Album));
    p.export_hit(EHit::Rng(Rng::Markers), &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).is_ok(), !fx.p.markers.is_empty());
    // SONGS as one file with its CUE.
    p.export_hit(EHit::Rng(Rng::Songs), &st, &ctx, &mut out);
    p.export_hit(EHit::AlbumFile, &st, &ctx, &mut out);
    assert!(p.export_spec(&ctx).unwrap().album_file);
    // A genre sets the level; AS MIXED takes it away.
    p.export_hit(EHit::Genre(Some(-10.5)), &st, &ctx, &mut out);
    let s = p.export_spec(&ctx).unwrap();
    assert_eq!((s.normalize, s.level), (Some(-10.5), true));
    p.export_hit(EHit::Genre(None), &st, &ctx, &mut out);
    assert_eq!(p.export_spec(&ctx).unwrap().normalize, None);
    // ADD TO QUEUE, RUN ALL, ADD ALL DELIVERABLES.
    out.clear();
    p.export_hit(EHit::AddToQueue, &st, &ctx, &mut out);
    let rel = out
        .iter()
        .find_map(|o| match o {
            PanelOut::Op(Op::SetRelease { release }) => release.clone(),
            _ => None,
        })
        .expect("queued");
    assert_eq!(rel.queue.len(), 1);
    assert_eq!(rel.queue[0].name, "SONGS · MIX · WAV 24");
    out.clear();
    p.export_hit(EHit::RunAll, &st, &ctx, &mut out);
    assert!(sent(&out).is_empty(), "the project's queue is empty");
    out.clear();
    p.export_hit(EHit::AddAll, &st, &ctx, &mut out);
    assert!(out.iter().any(|o| matches!(o,
        PanelOut::Op(Op::SetRelease { release: Some(r) })
            if r.queue.last().is_some_and(|q| q.spec.bundle == Some(Bundle::All)))));
    let _ = std::fs::remove_dir_all(dir);
}
