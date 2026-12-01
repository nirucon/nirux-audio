//! NIRUMASTERLAB, the standalone app: album work, playback through
//! PipeWire (JACK or ALSA), the master with the plugin's macros, the
//! deliverables, the DDP reader and the reports, in the kit's window.
//!
//! The window is the kit's editor in a top-level window. `LabUi` gives
//! it the app's pages; it is a `Plugin` only to describe the editor (it
//! never processes audio: the player does).
pub mod app;
pub mod player;
pub mod views;

use crate::ui;
use app::{App, Job};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::Project;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const WIDTH: f32 = 1200.0;
pub const HEIGHT: f32 = 740.0;
pub const PAGES: &[&str] = &["Album", "Master", "Advanced", "Deliver", "DDP", "Report"];
pub const TABS: R = R::new(16.0, 60.0, 600.0, 24.0);
pub const PAGE_RECT: R = R::new(16.0, 96.0, 1168.0, 630.0);
pub const TRANSPORT_RECT: R = R::new(632.0, 58.0, 552.0, 28.0);

pub struct LabUi;

pub fn spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    let mut add = |items: Vec<Widget>, page: u8, w: &mut Vec<Widget>| {
        for it in items {
            w.push(it);
            pages.push(page);
        }
    };
    let disp = |id: u32, rect: R| Widget::Display { rect, id };
    add(vec![disp(views::ID_ALBUM, PAGE_RECT)], 0, &mut w);
    // Master: the plugin's main page, wider, and the track chain.
    add(
        vec![disp(ui::ID_METERS, R::new(16.0, 96.0, 1168.0, 236.0))],
        1,
        &mut w,
    );
    add(crate::macro_widgets(16.0, 342.0, 1168.0), 1, &mut w);
    add(
        vec![
            Widget::Group {
                rect: R::new(16.0, 486.0, 1168.0, 66.0),
                label: "Listen",
            },
            Widget::Switch {
                param: PREVIEW,
                rect: R::new(28.0, 520.0, 500.0, 24.0),
                label: "Preview",
            },
            Widget::Switch {
                param: COMPARE,
                rect: R::new(548.0, 520.0, 250.0, 24.0),
                label: "Compare (level matched)",
            },
            Widget::Switch {
                param: PLATFORM,
                rect: R::new(818.0, 520.0, 354.0, 24.0),
                label: "Platform (streaming preview)",
            },
            disp(views::ID_TRACK, R::new(16.0, 562.0, 1168.0, 164.0)),
        ],
        1,
        &mut w,
    );
    // Advanced: the plugin's page and the live checks.
    add(crate::advanced_widgets(16.0, 96.0), 2, &mut w);
    add(
        vec![disp(ui::ID_CHECKS, R::new(16.0, 556.0, 1168.0, 170.0))],
        2,
        &mut w,
    );
    add(vec![disp(views::ID_DELIVER, PAGE_RECT)], 3, &mut w);
    add(vec![disp(views::ID_DDP, PAGE_RECT)], 4, &mut w);
    add(vec![disp(views::ID_REPORT, PAGE_RECT)], 5, &mut w);
    add(
        vec![disp(views::ID_TRANSPORT, TRANSPORT_RECT)],
        niruaudio::gui::editor::ALL_PAGES,
        &mut w,
    );
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "MASTERING LAB",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: ui::scope::PAGE,
        widget_page: pages,
        ..Default::default()
    }
}

impl Plugin for LabUi {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = crate::INFO;
        &I
    }
    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }
    fn factory_presets() -> &'static [&'static str] {
        nirumasterlab_core::presets::FACTORY
    }
    fn editor() -> EditorSpec {
        spec()
    }
    fn new(_sample_rate: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        LabUi
    }
    fn reset(&mut self) {}
    fn process(&mut self, _values: &[f32], _ctx: &Context, _l: &mut [f32], _r: &mut [f32]) {}
    fn strings() -> &'static [&'static str] {
        &["file", "text"]
    }
    fn preview() -> bool {
        false
    }
    fn scope_len() -> usize {
        ui::scope::LEN
    }
    fn data_len() -> usize {
        crate::engine::DATA_LEN
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        match id {
            ui::ID_METERS => ui::meters_draw(c, rect, shared, pal, false),
            ui::ID_CHECKS => ui::checks_draw(c, rect, shared, pal),
            _ => views::draw(id, c, rect, shared, pal),
        }
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        match id {
            ui::ID_METERS => ui::meters_background(c, rect, pal),
            ui::ID_CHECKS => ui::checks_background(c, rect, pal),
            _ => views::background(id, c, rect, pal),
        }
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        match id {
            ui::ID_METERS => ui::meters_look(shared),
            ui::ID_CHECKS => ui::checks_look(shared),
            _ => views::look(id, shared),
        }
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        match id {
            ui::ID_METERS => ui::meters_mouse(ev, x, y, rect, shared, false),
            ui::ID_CHECKS => false,
            _ => views::mouse(id, ev, x, y, rect, shared),
        }
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        match id {
            ui::ID_METERS => ui::meters_help(x, y, rect, false),
            ui::ID_CHECKS => None,
            _ => views::help(id, x, y, rect),
        }
    }
    fn lcd_note(shared: &Shared) -> String {
        let _ = shared;
        app::app()
            .map(|a| {
                let st = a.state();
                let name = st
                    .project
                    .path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy().to_uppercase())
                    .unwrap_or_else(|| "NEW PROJECT".into());
                format!("{name}{}", if st.dirty { " *" } else { "" })
            })
            .unwrap_or_default()
    }
}

/// The app's shared state, as for a plugin instance.
pub fn new_shared() -> Arc<Shared> {
    let s = niruaudio::plugin::new_shared::<LabUi>();
    ui::init_scope(&s);
    s
}

/// A 64x64 icon for the window (`_NET_WM_ICON`): a dark disc with an
/// amber ring and a meter needle.
pub fn icon() -> Vec<u32> {
    let n = 64usize;
    let mut v = vec![n as u32, n as u32];
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 - 31.5;
            let dy = y as f32 - 31.5;
            let d = (dx * dx + dy * dy).sqrt();
            let px = if d > 31.0 {
                0x0000_0000
            } else if d > 27.0 {
                0xffd8_9a3c
            } else if d > 25.0 {
                0xff1a_1714
            } else {
                // A needle from the bottom centre up and to the right.
                let t = (dx * 0.8 + dy * 0.6).abs();
                if t < 1.6 && dy < 10.0 && dx > -14.0 && dy > -22.0 {
                    0xffe8_e0d0
                } else {
                    0xff24_201b
                }
            };
            v.push(px);
        }
    }
    v
}

fn usage() {
    println!(
        "NIRUMASTERLAB {}: mastering lab for albums and deliverables

  nirumasterlab [PROJECT.nmlab | MIX FILES...]   open the app
  nirumasterlab --render PROJECT.nmlab           render every deliverable, no window
  nirumasterlab --smoke-test DIR                 open the window, render a generated
                                                 album to every deliverable, quit
  nirumasterlab --version

Audio: NIRUMASTERLAB_AUDIO=auto|jack|alsa|null, NIRUMASTERLAB_ALSA_DEVICE=name.",
        env!("CARGO_PKG_VERSION")
    );
}

/// Generated mixes for the smoke test and the pictures (never recordings).
pub fn demo_project(dir: &Path, tracks: usize, secs: f32) -> Project {
    let _ = std::fs::create_dir_all(dir.join("Mixes"));
    let names = [
        "Procession",
        "Ash Field",
        "Iron Choir",
        "Last Light",
        "Grave Earth",
        "The Moor",
    ];
    let mut p = Project::default();
    p.album.title = "Demo Album".into();
    p.album.artist = "Generated".into();
    p.album.genre = "Doom".into();
    p.album.year = "2026".into();
    p.album.upc = "0123456789012".into();
    for i in 0..tracks {
        let (mut l, mut r) = nirumasterlab_core::presets::test_mix(48000.0, secs + 3.0 * i as f32);
        let g = [0.8f32, 1.0, 0.6, 0.9, 0.7, 1.0][i % 6];
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= g;
        }
        let f = dir.join(format!("Mixes/{:02} {}.wav", i + 1, names[i % names.len()]));
        let _ = nirumasterlab_core::wav::write_file(
            &f,
            48000,
            &[&l, &r],
            nirumasterlab_core::wav::SampleFormat::Int24,
            &Default::default(),
        );
        p.tracks.push(nirumasterlab_core::project::Track {
            file: f.to_string_lossy().to_string(),
            title: names[i % names.len()].into(),
            isrc: format!("SEABC26{:05}", i + 1),
            gap: if i == 0 { 0.0 } else { 2.0 },
            fade_out: 1.0,
            ..Default::default()
        });
    }
    p.deliver.vinyl = true;
    p.deliver.tape = true;
    if let Some(pr) = nirumasterlab_core::presets::factory()
        .into_iter()
        .find(|p| p.name == "Doom Weight")
    {
        p.master = pr.values;
        p.preset = pr.name;
    }
    p.path = Some(dir.join("Demo Album.nmlab"));
    p
}

/// Run the app (the binary's main).
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help") | Some("-h") => {
            usage();
            return;
        }
        Some("--render") => {
            let Some(path) = args.get(1) else {
                usage();
                std::process::exit(2);
            };
            std::process::exit(cli_render(Path::new(path)));
        }
        _ => {}
    }
    let smoke = if args.first().map(String::as_str) == Some("--smoke-test") {
        Some(PathBuf::from(
            args.get(1)
                .cloned()
                .unwrap_or_else(|| "nirumasterlab-smoke".into()),
        ))
    } else {
        None
    };
    // The project: a file, mixes, the autosave, or a new one.
    let mut project = Project::default();
    let mut mixes: Vec<PathBuf> = Vec::new();
    if let Some(dir) = &smoke {
        let p = demo_project(dir, 3, 6.0);
        project = p;
    } else {
        for a in &args {
            let p = PathBuf::from(a);
            if p.extension().is_some_and(|e| e == "nmlab") {
                match Project::load(&p) {
                    Ok(pr) => project = pr,
                    Err(e) => eprintln!("{e}"),
                }
            } else if app::is_audio(&p) {
                mixes.push(std::fs::canonicalize(&p).unwrap_or(p));
            }
        }
        if args.is_empty() {
            if let Some(auto) = App::autosave_path().filter(|p| p.exists()) {
                if let Ok(mut p) = Project::load(&auto) {
                    p.path = None;
                    project = p;
                }
            }
        }
    }
    let shared = new_shared();
    // Audio out.
    let ctl_holder: Arc<std::sync::Mutex<Option<Arc<player::Control>>>> =
        Arc::new(std::sync::Mutex::new(None));
    let opts = nirumasterlab_core::output::Options {
        backend: if smoke.is_some() {
            nirumasterlab_core::output::Backend::Null
        } else {
            nirumasterlab_core::output::Backend::Auto
        },
        rate: 48000,
        client_name: "NIRUMASTERLAB".into(),
    };
    // The player needs the control block of the app; make the app first
    // with a provisional rate, then open the output and fix the rate.
    let (app, rx) = App::install(shared.clone(), Project::default(), 48000, String::new());
    let player = player::Player::new(48000.0, shared.clone(), app.ctl.clone());
    let _ = ctl_holder;
    let output = match nirumasterlab_core::output::Output::open(&opts, Box::new(player)) {
        Ok(o) => Some(o),
        Err(e) => {
            eprintln!("no audio output: {e}");
            None
        }
    };
    let (rate, device) = output
        .as_ref()
        .map(|o| {
            (
                o.rate(),
                format!("{} {} kHz", o.backend_name(), o.rate() as f32 / 1000.0),
            )
        })
        .unwrap_or((48000, "NO AUDIO OUTPUT".into()));
    let output = if rate != 48000 {
        // The engine runs at the output's rate: open again with a player at that rate.
        drop(output);
        let player = player::Player::new(rate as f32, shared.clone(), app.ctl.clone());
        nirumasterlab_core::output::Output::open(&opts, Box::new(player)).ok()
    } else {
        output
    };
    {
        let mut st = app.state();
        st.out_rate = rate;
        st.device = device;
    }
    let worker = {
        let a = app.clone();
        std::thread::Builder::new()
            .name("nirumasterlab-worker".into())
            .spawn(move || app::worker(a, rx))
            .ok()
    };
    app.set_project(project);
    if !mixes.is_empty() {
        app.add_tracks(mixes);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let mut code = 0;
    let smoke_thread = smoke.as_ref().map(|dir| {
        let a = app.clone();
        let s = stop.clone();
        let dir = dir.clone();
        std::thread::spawn(move || smoke_test(&a, &dir, &s))
    });
    let title = "NIRUMASTERLAB";
    let ic = icon();
    let res = niruaudio::gui::window::run_app(
        crate::lab::spec_with_callbacks(),
        <LabUi as Plugin>::info(),
        &PARAMS,
        nirumasterlab_core::presets::FACTORY,
        shared.clone(),
        title,
        Some(&ic),
        &stop,
    );
    if let Err(e) = res {
        eprintln!("NIRUMASTERLAB needs a display: {e}");
        code = 1;
    }
    stop.store(true, Ordering::Release);
    if let Some(t) = smoke_thread {
        if !t.join().unwrap_or(false) {
            code = 1;
        }
    }
    // Keep the work: save a saved project, else the autosave.
    if smoke.is_none() {
        let path = app.state().project.path.clone();
        let dirty = app.state().dirty;
        match path {
            Some(p) if dirty => app.save_to(&p),
            None => {
                if let Some(auto) = App::autosave_path() {
                    let mut p = app.project_now();
                    if !p.tracks.is_empty() {
                        let _ = std::fs::create_dir_all(auto.parent().unwrap_or(Path::new(".")));
                        let _ = p.save(&auto);
                    }
                }
            }
            _ => {}
        }
    }
    app.quit.store(true, Ordering::Release);
    app.progress.cancel.store(true, Ordering::Relaxed);
    drop(output);
    if let Some(w) = worker {
        let _ = w.join();
    }
    std::process::exit(code);
}

/// The editor spec with the display callbacks of `LabUi`.
pub fn spec_with_callbacks() -> EditorSpec {
    niruaudio::plugin::editor_spec::<LabUi>()
}

/// The smoke test: wait for the window and the tracks, render through the
/// same command as the RENDER button, check the files, close.
fn smoke_test(a: &Arc<App>, dir: &Path, stop: &AtomicBool) -> bool {
    let t0 = std::time::Instant::now();
    let wait = |secs: u64| t0.elapsed().as_secs() < secs;
    // The tracks are measured.
    while wait(120) {
        let ready = {
            let st = a.state();
            !st.infos.is_empty() && st.infos.iter().all(|i| i.master.is_some())
        };
        if ready {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // Play a little.
    a.ctl.playing.store(true, Ordering::Relaxed);
    std::thread::sleep(std::time::Duration::from_millis(800));
    a.ctl.playing.store(false, Ordering::Relaxed);
    a.rendering.store(true, Ordering::Relaxed);
    a.job(Job::Render);
    while wait(600) && a.rendering.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let ok = {
        let st = a.state();
        match &st.outcome {
            Some(o) => {
                let root = &o.folder;
                let files = [
                    "Digital/01 Procession.wav",
                    "Digital/01 Procession.flac",
                    "Digital/Report.html",
                    "CD/DDP/IMAGE.DAT",
                    "CD/disc.cue",
                    "Vinyl/Side A.wav",
                    "Tape/Side A.wav",
                    "Tape/Reference tones.wav",
                    "Summary.txt",
                ];
                let missing: Vec<&str> = files
                    .iter()
                    .copied()
                    .filter(|f| !root.join(f).exists())
                    .collect();
                for r in &o.reports {
                    println!("{:<8} {}", r.kind, r.verdict().word());
                }
                println!(
                    "rendered {} s of audio in {:.1} s ({:.1}x realtime) to {}",
                    o.audio_seconds,
                    o.wall_seconds,
                    o.audio_seconds / o.wall_seconds.max(1e-3),
                    root.display()
                );
                if !missing.is_empty() {
                    eprintln!("missing: {missing:?}");
                }
                missing.is_empty() && o.reports.len() == 4
            }
            None => {
                eprintln!("the render did not finish");
                false
            }
        }
    };
    // The project saves and loads again.
    a.save_to(&dir.join("Smoke.nmlab"));
    let reload = Project::load(&dir.join("Smoke.nmlab"))
        .map(|p| p.tracks.len() == 3)
        .unwrap_or(false);
    if !reload {
        eprintln!("the project did not save and load");
    }
    stop.store(true, Ordering::Release);
    ok && reload
}

fn cli_render(path: &Path) -> i32 {
    let p = match Project::load(path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let prog = Arc::new(nirumasterlab_core::render::Progress::default());
    let pr = prog.clone();
    let done = Arc::new(AtomicBool::new(false));
    let d2 = done.clone();
    let t = std::thread::spawn(move || {
        let mut last = String::new();
        while !d2.load(Ordering::Relaxed) {
            let s = pr.stage();
            if s != last {
                eprintln!("{:3.0} %  {s}", pr.fraction() * 100.0);
                last = s;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    let res = nirumasterlab_core::render::render(&p, &prog);
    done.store(true, Ordering::Relaxed);
    let _ = t.join();
    match res {
        Ok(o) => {
            for r in &o.reports {
                println!("{:<8} {}", r.kind, r.verdict().word());
            }
            println!("{}", o.folder.display());
            let fail = o
                .reports
                .iter()
                .any(|r| r.verdict() == nirumasterlab_core::checks::Level::Fail);
            if fail {
                1
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_and_page_is_reachable() {
        let s = spec();
        assert_eq!(s.widget_page.len(), s.widgets.len());
        for (i, p) in PARAMS.iter().enumerate() {
            let used = s.widgets.iter().any(|w| match w {
                Widget::Knob { param, .. }
                | Widget::Switch { param, .. }
                | Widget::Toggle { param, .. } => *param == i,
                _ => false,
            });
            assert!(used, "{} is not in the app", p.key);
        }
        for page in 0..PAGES.len() as u8 {
            assert!(s.widget_page.contains(&page), "page {page} is empty");
        }
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(
            app::clean_title("03 - Ash Field_master"),
            "Ash Field master"
        );
        assert_eq!(app::clean_title("01"), "01");
        assert_eq!(app::parse_number("1:30"), Some(90.0));
        assert_eq!(app::parse_number("-3 dB"), Some(-3.0));
    }
}
