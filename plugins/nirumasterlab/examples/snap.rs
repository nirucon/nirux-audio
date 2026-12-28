//! Pictures for checking the layout, from generated audio only:
//!   cargo run -p nirumasterlab --example snap -- THEME OUT.png [SCALE] [MENU]
//! draws the plugin (NIRUAUDIO_SNAP_PAGE=1 or 2 for Advanced or Checks);
//!   cargo run -p nirumasterlab --example snap -- --app PAGE THEME OUT.png [SCALE]
//! draws the app's page PAGE (album, timeline, master, advanced, tonal,
//! inserts, deliver, disc, report, help) with a generated demo album,
//! rendered, and its DDP opened. More arguments: [SCALE] [WxH] [STATE]
//! where WxH is a window size in device pixels (a tiled window) and
//! STATE one of: edit (typing in a field), edits (timeline edits: a
//! split, fades, a crossfade, a range, markers), scan (error scan),
//! snapshots, fixes (a master too loud for its style, a tight codec
//! ceiling: the Ready page's fixes), match (a generated reference
//! matched), pro (every tab), sim (the car simulation), playing (the
//! timeline mid-album), menu (the MORE menu open), guide, glossary,
//! keys (the Help page's parts), codec (listening through MP3 320 on the
//! Deliver page), refs (three references on the Tonal page), loudness
//! (Report, LOUDNESS), stream (the streaming preview on Deezer), audition
//! (variants made, two targets heard and level matched), listen (the same
//! with the LISTEN side shown), measuring (a sound change being measured
//! again), analysis (the live analysis on Master). 0.60, the Start page's
//! five steps with the example EP's names: empty (a new project), files,
//! what, tracks, sound (two complaints ticked), deliver (two renders kept
//! as v1 and v2, the client's feedback read), tracks-markers (TRACKS AND
//! JOINS with two song starts inside files, one selected). Run it with a
//! temporary HOME: pro writes the app's preferences.
use nirumasterlab::lab::{self, app, player};
use nirumasterlab::ui;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().map(String::as_str) == Some("--app") {
        let page = a.get(1).map(String::as_str).unwrap_or("album");
        let theme = a.get(2).map(String::as_str).unwrap_or("niru-noir");
        let out = a
            .get(3)
            .map(String::as_str)
            .unwrap_or("nirumasterlab-app.png");
        let scale = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let size = a.get(5).and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        let state = a.get(6).cloned().unwrap_or_default();
        snap_app(page, theme, std::path::Path::new(out), scale, size, &state);
        return;
    }
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirumasterlab.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    niruaudio::devtools::snap::<nirumasterlab::NiruMasterLab>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}

/// The five steps with the example EP (generated audio, the brief's
/// names): where the step stands for the picture.
fn flow_state(app: &std::sync::Arc<app::App>, state: &str, dir: &std::path::Path) {
    use nirumasterlab_core::flow::{Bother, Dest, Step};
    if state == "empty" {
        app.new_project();
        return;
    }
    let titles = [
        "The Hill of \u{10c}achtice",
        "Blood for the Countess",
        "Nacht und Nebel",
        "The Black Mist",
    ];
    app.edit("Example", |p, _| {
        p.tracks.truncate(4);
        p.album.title = "Demo EP".into();
        p.album.artist = "Funeral Curse".into();
        p.album.genre = "Black Metal".into();
        p.album.year = "2026".into();
        for (t, name) in p.tracks.iter_mut().zip(titles) {
            t.title = name.into();
        }
        p.tracks[1].gap = 0.0;
        p.tracks[3].gap = 0.0;
        p.tracks[3].crossfade = 3.0;
        p.style.clear();
        p.flow.release_on_set = true;
        p.flow.release_on.clear();
        for d in [Dest::Bandcamp, Dest::Vinyl12, Dest::Cassette] {
            nirumasterlab_core::flow::set_destination(p, d, true);
        }
    });
    let wait = |f: &dyn Fn() -> bool, secs: u64| {
        let t = std::time::Instant::now();
        while !f() && t.elapsed().as_secs() < secs {
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    wait(&|| app.measured(), 300);
    let step = match state {
        "files" => Step::Files,
        "what" => Step::What,
        "tracks" | "tracks-markers" => Step::Tracks,
        "sound" => Step::Sound,
        _ => Step::Deliver,
    };
    for s in [Step::What, Step::Tracks] {
        if s < step {
            app.state().project.flow.seen[s.index()] = true;
        }
    }
    if step >= Step::Sound {
        wait(&|| app.suggestion().is_some(), 120);
        app.flow_go(Step::Sound);
        app.state().project.flow.seen[Step::Sound.index()] = step > Step::Sound;
    }
    if state == "tracks-markers" {
        // Two files holding two songs each: song starts at 9 s and 12 s.
        app.edit("Song starts", |p, _| {
            p.tracks[0].markers = vec![nirumasterlab_core::project::TrackMarker {
                at: 9.0,
                title: "Interlude: the Bells of Csejte".into(),
                isrc: "SEABC2600002".into(),
                ..Default::default()
            }];
            p.tracks[2].markers = vec![nirumasterlab_core::project::TrackMarker {
                at: 12.0,
                ..Default::default()
            }];
        });
        app.select_song(1);
    } else if step == Step::Tracks {
        app.select(1);
    }
    if step == Step::Sound {
        app.flow_bother(Bother::Harsh);
        app.flow_bother(Bother::Sibilant);
    }
    if step == Step::Deliver {
        let render = || {
            app.rendering.store(true, Ordering::Relaxed);
            app.job(app::Job::Render);
            wait(&|| !app.rendering.load(Ordering::Relaxed), 600);
        };
        render();
        app.set_version_note(1, "first master");
        app.flow_bother(Bother::Harsh);
        std::thread::sleep(Duration::from_secs(2));
        wait(&|| app.measured(), 300);
        render();
        app.set_version_note(2, "less harsh, as the band asked");
        let fb = dir.join("Feedback.txt");
        let _ = std::fs::write(
            &fb,
            "[1] The Hill of Cachtice\n1:42 too loud\n0:04-0:09 bells too quiet\n[2]\n0:12 snare pokes out\n",
        );
        app.import_feedback(&fb);
        app.ctl.playing.store(false, Ordering::Relaxed);
    }
    app.flow_go(step);
}

fn snap_app(
    page: &str,
    theme: &str,
    out: &std::path::Path,
    scale: f32,
    size: Option<(u32, u32)>,
    state: &str,
) {
    let page_no = lab::PAGES
        .iter()
        .position(|p| p.eq_ignore_ascii_case(page))
        .unwrap_or(if page == "ddp" { lab::PAGE_DISC } else { 0 });
    let dir = std::env::temp_dir().join(format!("nirumasterlab-snap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = lab::demo_project(&dir, 5, 20.0);
    let shared = lab::new_shared();
    let (app, rx) = app::App::install(shared.clone(), Default::default(), 48000, String::new());
    {
        let mut st = app.state();
        st.device = "JACK (PipeWire) 48 kHz".into();
    }
    let a2 = app.clone();
    let worker = std::thread::spawn(move || app::worker(a2, rx));
    app.set_project(project);
    let wait = |f: &dyn Fn() -> bool, secs: u64| {
        let t = std::time::Instant::now();
        while !f() && t.elapsed().as_secs() < secs {
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let measured = || {
        let st = app.state();
        let n = st.project.tracks.len();
        (0..n).all(|i| st.info(i).is_some_and(|x| x.master.is_some()))
    };
    wait(&measured, 300);
    match state {
        "edits" => {
            app.edit("Split", |p, lens| {
                let lay = nirumasterlab_core::timeline::layout(p, lens);
                let at = lay.tracks[1].start + 8.0;
                nirumasterlab_core::timeline::split(p, lens, at);
                p.tracks[1].clips[0].pre = -1.5;
                p.tracks[1].clips[0].curve = nirumasterlab_core::project::Curve::Smooth;
                p.tracks[2].crossfade = 3.0;
                p.tracks[2].gap = 0.0;
                p.tracks[0].fade_in = 2.0;
                p.tracks[0].curve_in = nirumasterlab_core::project::Curve::Log;
                p.tracks[3].fade_out = 4.0;
                p.tracks[3].gain = -2.0;
                p.tracks[3].marker = -0.8;
                p.tracks[2].indexes = vec![6.0];
            });
            app.state().clip = Some((1, 1));
            app.state().range = Some((30.0, 44.0));
            wait(&measured, 300);
        }
        "scan" => {
            for i in 0..app.state().project.tracks.len() {
                app.job(app::Job::Scan(i));
            }
            wait(
                &|| {
                    let st = app.state();
                    (0..st.project.tracks.len()).all(|i| st.info(i).is_some_and(|x| x.scanned))
                },
                300,
            );
        }
        "fixes" => {
            app.edit_sound("Too loud", None, |p, m| {
                m[nirumasterlab_core::params::LOUDNESS] = -8.0;
                m[nirumasterlab_core::params::AIR] = 40.0;
                p.deliver.digital_ceiling = -0.5;
            });
            // The masters are measured again with the new sound.
            std::thread::sleep(Duration::from_secs(15));
            wait(&measured, 300);
            // Vinyl: the side lengths and the inner grooves.
            app.state().ready_kind = 2;
        }
        "match" => {
            // A reference: the same kind of generated mix, brighter, leaner
            // and louder, through the chain.
            let (l, r) = nirumasterlab_core::presets::test_mix(48000.0, 20.0);
            let mut v = nirumasterlab_core::params::defaults();
            v[nirumasterlab_core::params::AIR] = 90.0;
            v[nirumasterlab_core::params::WEIGHT] = -60.0;
            let (a, b, _) = nirumasterlab_core::offline::render_track(
                &v,
                nirumasterlab_core::chain::Profile::Master,
                &Default::default(),
                &l,
                &r,
                48000,
                nirumasterlab_core::offline::Level::Auto { target: -9.0 },
            );
            let f = dir.join("Reference.wav");
            let _ = nirumasterlab_core::wav::write_file(
                &f,
                48000,
                &[&a, &b],
                nirumasterlab_core::wav::SampleFormat::Int24,
                &Default::default(),
            );
            app.state()
                .project
                .references
                .push(f.to_string_lossy().to_string());
            app.job(app::Job::LoadRef(0));
            wait(&|| app.state().ref_loudness.is_some(), 60);
            app.match_now(0.8);
            std::thread::sleep(Duration::from_millis(900));
            wait(&measured, 300);
        }
        "refs" => {
            for (k, (air, weight, target)) in
                [(90.0, -60.0, -9.0), (20.0, 40.0, -13.0), (50.0, 0.0, -11.0)]
                    .into_iter()
                    .enumerate()
            {
                let (l, r) = nirumasterlab_core::presets::test_mix(48000.0, 20.0);
                let mut v = nirumasterlab_core::params::defaults();
                v[nirumasterlab_core::params::AIR] = air;
                v[nirumasterlab_core::params::WEIGHT] = weight;
                let (a, b, _) = nirumasterlab_core::offline::render_track(
                    &v,
                    nirumasterlab_core::chain::Profile::Master,
                    &Default::default(),
                    &l,
                    &r,
                    48000,
                    nirumasterlab_core::offline::Level::Auto { target },
                );
                let f = dir.join(format!(
                    "{}.wav",
                    ["Bright and loud", "Dark and open", "Middle ground"][k]
                ));
                let _ = nirumasterlab_core::wav::write_file(
                    &f,
                    48000,
                    &[&a, &b],
                    nirumasterlab_core::wav::SampleFormat::Int24,
                    &Default::default(),
                );
                app.state()
                    .project
                    .references
                    .push(f.to_string_lossy().to_string());
            }
            app.job(app::Job::LoadRef(1));
            wait(&|| app.state().loaded_ref == Some(1), 60);
            lab::tonal_view::show_references(true);
        }
        // 0.60: the five steps.
        "empty" | "files" | "what" | "tracks" | "tracks-markers" | "sound" | "deliver" => {
            flow_state(&app, state, &dir);
            wait(&measured, 300);
        }
        "loudness" => lab::loudness_view::set(true),
        "stream" => lab::codec_view::set_platform(&shared, 6),
        // 0.15: listening: three variants, two targets heard and level
        // matched, a star, the loop on; "listen" shows the LISTEN side.
        "listen" | "audition" => {
            app.make_variants();
            let s = app.suggestion().map(|s| s.style).unwrap_or(0);
            app.audition_style(s, nirumasterlab_core::easy::Target::Dynamic);
            app.star_current();
            app.audition_style(s, nirumasterlab_core::easy::Target::Loud);
            app.star_current();
            wait(
                &|| {
                    let l = app.listen();
                    l.log.iter().all(|e| l.loudness(&e.key).is_some())
                },
                120,
            );
            std::thread::sleep(Duration::from_millis(300));
            if state == "listen" {
                lab::assist::show_side(1);
            }
        }
        "measuring" => {
            app.shared.edit(
                nirumasterlab_core::params::WEIGHT,
                45.0,
                niruaudio::shared::Gesture::Single,
            );
        }
        "pro" => lab::prefs::update(|p| p.pro = true),
        // 0.15: the MORE menu open; the Help page's parts.
        "menu" => lab::tabs::open_menu(),
        "guide" => lab::help::show(&shared, lab::help::GUIDE, None),
        "glossary" => lab::help::show(&shared, lab::help::GLOSSARY, Some(4)),
        "keys" => lab::help::show(&shared, lab::help::KEYS, None),
        "sim" => lab::monitor::shared()
            .sim
            .store(3, std::sync::atomic::Ordering::Relaxed),
        // 0.60: AI ASSIST: off (its settings), a brief's cards (one
        // applied, one heard as B), what will be sent, a reply draft.
        // Canned answers: no model is asked.
        "ai-off" | "ai-cards" | "ai-send" | "ai-reply" => {
            use nirumasterlab_core::ai::{tasks::Task, Level, Settings};
            let mut v = lab::ai_view::view();
            v.settings = Settings {
                enabled: state != "ai-off",
                level: Level::Step,
                ..Settings::default()
            };
            v.brief = AI_BRIEF.into();
            drop(v);
            if state == "ai-cards" || state == "ai-reply" {
                lab::ai_view::answered(&app, Task::Brief, AI_CARDS);
                lab::ai_view::apply(0);
                lab::ai_view::apply(1);
                lab::ai_view::ab(4);
            }
            if state == "ai-send" {
                lab::ai_view::view().task = Task::Feedback;
                let s = lab::ai_view::view().settings.clone();
                let p = lab::ai_view::build(
                    &app,
                    Task::Feedback,
                    "the lows get boomy in the second song",
                    &s,
                )
                .expect("a request");
                lab::ai_view::view().pending = Some(p);
            }
            if state == "ai-reply" {
                lab::ai_view::answered(&app, Task::Reply, AI_REPLY);
                lab::ai_view::view().task = Task::Reply;
            }
        }
        "snapshots" => {
            app.take_snapshot("Warm and wide");
            app.shared.edit(
                nirumasterlab_core::params::WARMTH,
                60.0,
                niruaudio::shared::Gesture::Single,
            );
            app.take_snapshot("Lean");
            wait(&|| app.state().snap_lufs.len() == 2, 120);
        }
        _ => {}
    }
    if (lab::PAGE_DELIVER..=lab::PAGE_REPORT).contains(&page_no) {
        app.rendering.store(true, Ordering::Relaxed);
        app.job(app::Job::Render);
        wait(&|| !app.rendering.load(Ordering::Relaxed), 600);
        if page_no == lab::PAGE_DISC {
            let ddp = app
                .state()
                .outcome
                .as_ref()
                .map(|o| o.folder.join("CD/DDP"));
            if let Some(d) = ddp {
                app.job(app::Job::OpenDdp(d));
                wait(&|| app.state().ddp.is_some(), 30);
            }
        }
        if page_no == lab::PAGE_DELIVER && state == "codec" {
            app.seek_time(4.0);
            lab::codec_view::listen_as(&app, Some(nirumasterlab_core::codec::Codec::Mp3Cbr320));
            wait(&|| lab::codec_view::listening().done.is_some(), 120);
            app.ctl.playing.store(false, Ordering::Relaxed);
        }
        if page_no == lab::PAGE_DELIVER {
            app.state().codec_lines = vec![
                "Master: -1.02 dBTP (ceiling -1.0)".into(),
                "MP3 320: -0.71 dBTP after decoding, fine".into(),
                "MP3 V0: -0.64 dBTP after decoding, fine".into(),
                "AAC 256: -0.88 dBTP after decoding, fine".into(),
            ];
        }
    }
    // Play the selected track through the player for a while so the
    // meters and the history move (no audio device: render by hand).
    {
        let mut p = player::Player::new(48000.0, shared.clone(), app.ctl.clone());
        app.ctl.playing.store(true, Ordering::Relaxed);
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        // The live analysis takes the audio in as the window would (0.15).
        let live = state == "analysis" || [3, lab::PAGE_BANDS, lab::PAGE_OUTPUT].contains(&page_no);
        if state == "analysis" {
            ui::ANALYSIS_ON.store(true, Ordering::Relaxed);
        }
        for k in 0..(48000 * 18 / 1024) {
            nirumasterlab_core::output::Source::render(&mut p, &mut l, &mut r);
            if live && k % 4 == 0 {
                nirumasterlab::analysis_view::feed(&shared);
            }
        }
        app.ctl.playing.store(false, Ordering::Relaxed);
    }
    if let Some(s) = shared.scope.get(ui::scope::PAGE) {
        s.set(page_no as f32);
    }
    if state == "playing" {
        // Mid-album with the playhead in view.
        app.seek_time(40.0);
    }
    let mut ed = niruaudio::gui::Editor::new(
        lab::spec_with_callbacks(),
        <lab::LabUi as niruaudio::plugin::Plugin>::info(),
        &nirumasterlab_core::params::PARAMS,
        nirumasterlab_core::presets::FACTORY,
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    if let Some((w, h)) = size {
        ed.set_toplevel();
        ed.fit(w, h);
    }
    if state == "edit" {
        nirumasterlab::lab::fields::begin(
            nirumasterlab::lab::fields::FieldId::AlbumTitle,
            None,
            &shared,
        );
        for _ in 0..3 {
            ed.tick();
        }
        for t in ["Åska över ", "Mossen"] {
            nirumasterlab::lab::fields::key(&niruaudio::gui::keys::KeyEvent::text(t), &shared);
        }
        nirumasterlab::lab::fields::begin(
            nirumasterlab::lab::fields::FieldId::TrackIsrc,
            None,
            &shared,
        );
        nirumasterlab::lab::fields::key(
            &niruaudio::gui::keys::KeyEvent::text("se-abc-26"),
            &shared,
        );
    }
    for _ in 0..12 {
        app.changed();
        std::thread::sleep(Duration::from_millis(40));
        ed.tick();
    }
    ed.pixmap().save_png(out).expect("png");
    println!("{}", out.display());
    app.quit.store(true, Ordering::Release);
    let _ = worker.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A client's e-mail for the AI ASSIST shots (made up).
const AI_BRIEF: &str = "Hej!\n\nHär kommer två filer med vår EP, två låtar i varje fil. Fil 1 delas vid 1:42.477, fil 2 vid 1:00.950.\n\nLåtarna i ordning:\n1. The Hill of Čachtice\n2. Blood for the Countess\n3. Nacht und Nebel\n4. The Black Mist\n\nArtist: Funeral Curse. Vi vill ha WAV för streaming och en DDP. Kyrkklockorna i början av låt 3 ska höras tydligt!\n\nMvh, Funeral Curse";

/// A canned answer to the brief (no model is asked for the shots).
const AI_CARDS: &str = r#"{"say": "Fyra låtar i två filer. Jag delar filerna där låtarna byts, sätter titlar och artist, väljer WAV och DDP och noterar kyrkklockorna.",
 "cards": [
  {"title": "Artist", "why": "The e-mail is signed Funeral Curse", "commands": [{"op": "set_album", "field": "artist", "value": "Funeral Curse"}]},
  {"title": "Title 1", "commands": [{"op": "set_track", "track": 1, "field": "title", "value": "The Hill of Čachtice"}]},
  {"title": "Title 2", "commands": [{"op": "set_track", "track": 2, "field": "title", "value": "Blood for the Countess"}]},
  {"title": "WAV and DDP", "why": "Streaming and a CD master", "commands": [{"op": "set_deliverables", "formats": ["wav", "ddp"]}]},
  {"title": "Less low end", "why": "Leave room for the bells", "commands": [{"op": "set_param", "key": "weight", "value": -15}]},
  {"title": "Church bells", "why": "Keep them clear (NIRUDAW round trip if the mix needs it)", "commands": [{"op": "add_note", "text": "Church bells at the start must be clearly heard", "track": 3, "at": "0:00"}]},
  {"title": "Song start in file 1", "why": "The e-mail: the next song starts at 0:12", "time_kind": "onset", "commands": [{"op": "add_marker", "track": 1, "at": "0:12", "title": "Blood for the Countess"}]}
 ]}"#;

/// A canned reply draft.
const AI_REPLY: &str = r#"{"say": "", "cards": [], "reply": "Hej!\n\nTack för filerna. Jag har delat dem i fyra låtar, satt titlarna och artisten och gör WAV för streaming och en DDP för CD. Kyrkklockorna i början av Nacht und Nebel får ligga tydligt i mixen.\n\nJag hör av mig när första versionen är klar.\n\nMvh"}"#;
