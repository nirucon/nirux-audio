//! Pictures for checking the layout, from generated audio only:
//!   cargo run -p nirumasterlab --example snap -- THEME OUT.png [SCALE] [MENU]
//! draws the plugin (NIRUAUDIO_SNAP_PAGE=1 or 2 for Advanced or Checks);
//!   cargo run -p nirumasterlab --example snap -- --app PAGE THEME OUT.png [SCALE]
//! draws the app's page PAGE (album, master, advanced, deliver, ddp,
//! report) with a generated demo album, rendered, and its DDP opened.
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
        snap_app(page, theme, std::path::Path::new(out), scale);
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

fn snap_app(page: &str, theme: &str, out: &std::path::Path, scale: f32) {
    let page_no = match page {
        "master" => 1,
        "advanced" => 2,
        "deliver" => 3,
        "ddp" => 4,
        "report" => 5,
        _ => 0,
    };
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
    wait(
        &|| app.state().infos.iter().all(|i| i.master.is_some()),
        300,
    );
    if page_no >= 3 {
        app.rendering.store(true, Ordering::Relaxed);
        app.job(app::Job::Render);
        wait(&|| !app.rendering.load(Ordering::Relaxed), 600);
        if page_no == 4 {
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
        if page_no == 3 {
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
        for _ in 0..(48000 * 18 / 1024) {
            nirumasterlab_core::output::Source::render(&mut p, &mut l, &mut r);
        }
        app.ctl.playing.store(false, Ordering::Relaxed);
    }
    if let Some(s) = shared.scope.get(ui::scope::PAGE) {
        s.set(page_no as f32);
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
