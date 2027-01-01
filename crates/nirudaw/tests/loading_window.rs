//! 1.17 load: the LOADING card end to end on a private X display
//! (`NIRUDAW_TEST_DISPLAY=:N`, an Xvfb the caller started; never the
//! desktop's), with the fake engine in this process playing a project's
//! load as the engine sends it (many plugins, then samples, then READY
//! with a failed item), in the default theme and in the Jussi theme.
//! The card must show in the middle while it loads, and be gone after.
//!
//! `NIRUDAW_SHOTS=<dir>` also keeps the pictures.
use nirudaw::loading::Progress;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

const BIN: &str = env!("CARGO_BIN_EXE_nirudaw");

/// The window whose WM_NAME holds `part` (None: not mapped yet).
fn find_window(c: &RustConnection, root: u32, part: &str) -> Option<u32> {
    let tree = c.query_tree(root).ok()?.reply().ok()?;
    for w in tree.children {
        let name = c
            .get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256)
            .ok()?
            .reply()
            .ok()?
            .value;
        if String::from_utf8_lossy(&name).contains(part) {
            return Some(w);
        }
    }
    None
}

/// The whole screen as a PNG.
fn shot(c: &RustConnection, root: u32, path: &Path) {
    let s = &c.setup().roots[0];
    let (wd, ht) = (s.width_in_pixels, s.height_in_pixels);
    let img = c
        .get_image(ImageFormat::Z_PIXMAP, root, 0, 0, wd, ht, !0)
        .unwrap()
        .reply()
        .unwrap();
    let mut pm = tiny_skia::Pixmap::new(wd as u32, ht as u32).unwrap();
    for (px, bgrx) in pm.data_mut().chunks_mut(4).zip(img.data.chunks(4)) {
        px.copy_from_slice(&[bgrx[2], bgrx[1], bgrx[0], 255]);
    }
    pm.save_png(path).unwrap();
}

fn pixel(c: &RustConnection, root: u32, x: i16, y: i16) -> [u8; 3] {
    let img = c
        .get_image(ImageFormat::Z_PIXMAP, root, x, y, 1, 1, !0)
        .unwrap()
        .reply()
        .unwrap();
    [img.data[2], img.data[1], img.data[0]]
}

/// The window's place and size on the root.
fn geometry(c: &RustConnection, root: u32, w: u32) -> (i16, i16, u16, u16) {
    let g = c.get_geometry(w).unwrap().reply().unwrap();
    let t = c
        .translate_coordinates(w, root, 0, 0)
        .unwrap()
        .reply()
        .unwrap();
    (t.dst_x, t.dst_y, g.width, g.height)
}

fn window(c: &RustConnection, root: u32) -> u32 {
    let t = Instant::now();
    loop {
        if let Some(w) = find_window(c, root, "NIRUDAW") {
            return w;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no window");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn prog(phase: &str, what: &str, done: u32, total: u32, frac: f32) -> Progress {
    Progress {
        project: "LOAD TEST".into(),
        phase: phase.into(),
        what: what.into(),
        done,
        total,
        frac,
        ready: false,
        failed: Vec::new(),
    }
}

/// A big project's load as the engine tells it: 48 plugins, the
/// samples (first without a total, then counted), READY at 9 s with a
/// file that was not found.
fn script() -> Vec<(u64, Progress)> {
    let mut s = Vec::new();
    for k in 0..48u32 {
        s.push((
            100 + k as u64 * 20,
            prog("PLUGINS", "Starting NIRUCOMP", k, 48, k as f32 / 48.0),
        ));
    }
    s.push((1200, prog("SAMPLES", "NIRUSAMPLE (KICK)", 0, 3, -1.0)));
    for k in 0..60u64 {
        let n = 100 * k as u32;
        s.push((
            2400 + k * 50,
            prog(
                "SAMPLES",
                &format!("NIRUDRUMS (DRUMS): SYNTH KIT: Loading {n}/5913 samples"),
                1,
                3,
                (1.0 + n as f32 / 5913.0) / 3.0,
            ),
        ));
    }
    let mut ready = prog("READY", "", 3, 3, 1.0);
    ready.ready = true;
    ready.failed = vec!["NIRUSAMPLE (SNARE): snare.wav: not found".into()];
    s.push((9000, ready));
    s
}

struct Run {
    root: PathBuf,
    ui: Child,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.ui.kill();
        let _ = self.ui.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn start(tag: &str, display: &str, jussi: bool) -> Run {
    let root = std::env::temp_dir().join(format!("nirudaw-loadwin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in [
        "run",
        "home",
        "config",
        "data",
        "xdgconfig/niruwm/themes",
        "proj",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    if jussi {
        // The Jussi theme's colours (NIRUX's theme file, no artwork).
        let niruwm = root.join("xdgconfig/niruwm");
        std::fs::write(
            niruwm.join("config.toml"),
            "theme = \"niru-jussi-salvia-nocturne\"\n",
        )
        .unwrap();
        std::fs::write(
            niruwm.join("themes/niru-jussi-salvia-nocturne.toml"),
            "name = \"Niru Jussi Salvia Nocturne\"\nbackground = \"0d1713\"\n\
             foreground = \"e4ddc7\"\nmuted = \"a2aa94\"\nborder = \"344438\"\n\
             focus = \"a8ba8c\"\n",
        )
        .unwrap();
    }
    let sock = root.join("run").join("fake.sock");
    let mut fake = nirudaw::ui::fake::Fake::new(
        &root.join("proj"),
        nirudaw::ipc::Template::SynthAndAudio,
        false,
    );
    fake.load_script = script();
    let s2 = sock.clone();
    std::thread::spawn(move || fake.run(&s2));
    let t = Instant::now();
    while !sock.exists() {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let ui = Command::new(BIN)
        .arg("--no-engine-start")
        .env("DISPLAY", display)
        .env("NIRUDAW_SOCKET", &sock)
        .env("NIRUDAW_SCALE", "1")
        .env("XDG_CURRENT_DESKTOP", "niru")
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("NIRUDAW_HOME", root.join("home"))
        .env("NIRUDAW_CONFIG", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("xdgconfig"))
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    Run { root, ui }
}

fn near(a: [u8; 3], b: [u8; 3], tol: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
}

fn check(c: &RustConnection, root: u32, display: &str, jussi: bool, shots: &Option<PathBuf>) {
    let tag = if jussi { "jussi" } else { "default" };
    let _r = start(tag, display, jussi);
    let w = window(c, root);
    let t0 = Instant::now();
    let (wx, wy, ww, wh) = geometry(c, root, w);
    let app = nirudaw::ui::app::TOP;
    let area = niruaudio::gui::canvas::R::new(
        0.0,
        app,
        ww as f32,
        wh as f32 - app - nirudaw::ui::app::STATUS,
    );
    let card = nirudaw::ui::loadui::rect(area, 0);
    // Two points of the card away from its text: right of the name and
    // at its left edge, above the bar.
    let (px, py) = (
        wx + (card.x + card.w - 30.0) as i16,
        wy + (card.y + 52.0) as i16,
    );
    let qx = wx + (card.x + 9.0) as i16;
    // While the samples load (at about 4 s): the card in the middle.
    while t0.elapsed() < Duration::from_millis(4200) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let during = pixel(c, root, px, py);
    let left = pixel(c, root, qx, py);
    if let Some(d) = shots {
        shot(c, root, &d.join(format!("loading-{tag}-xvfb.png")));
    }
    assert!(
        near(during, left, 3),
        "{tag}: the card's face is even: {during:?} {left:?}"
    );
    // READY with a failed item: the list stays a while.
    while t0.elapsed() < Duration::from_millis(10_500) {
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(d) = shots {
        shot(c, root, &d.join(format!("loading-{tag}-ready-xvfb.png")));
    }
    // (The card is a line taller with the list.)
    let card2 = nirudaw::ui::loadui::rect(area, 1);
    let ry = wy + (card2.y + 52.0) as i16;
    assert!(
        near(pixel(c, root, px, ry), during, 3),
        "{tag}: what failed is listed after READY"
    );
    // Then it fades out: the views again.
    while t0.elapsed() < Duration::from_millis(16_500) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = pixel(c, root, px, ry);
    if let Some(d) = shots {
        shot(c, root, &d.join(format!("loading-{tag}-after-xvfb.png")));
    }
    assert!(
        !near(after, during, 6),
        "{tag}: the card is gone after the fade: {after:?}"
    );
}

#[test]
fn the_loading_card_shows_in_the_middle_until_ready_in_both_themes() {
    let Ok(display) = std::env::var("NIRUDAW_TEST_DISPLAY") else {
        eprintln!("NIRUDAW_TEST_DISPLAY not set: the window test is skipped");
        return;
    };
    let shots = std::env::var_os("NIRUDAW_SHOTS").map(PathBuf::from);
    if let Some(d) = &shots {
        std::fs::create_dir_all(d).unwrap();
    }
    let (c, screen) = x11rb::connect(Some(&display)).unwrap();
    let root = c.setup().roots[screen].root;
    check(&c, root, &display, false, &shots);
    check(&c, root, &display, true, &shots);
}
