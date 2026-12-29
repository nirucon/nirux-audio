//! 1.12.1 quit: the window end to end on a private X display
//! (`NIRUDAW_TEST_DISPLAY=:N`, an Xvfb the caller started; never the
//! desktop's), with the fake engine in this process. The window manager's
//! close request (WM_DELETE_WINDOW, what Super+Q in NIRUWM sends) is sent
//! as a client message, keys as key presses.
//!
//! - clean: it quits at once (no dialog);
//! - unsaved: the dialog; a second close request does not quit; Enter is
//!   SAVE AND QUIT;
//! - recording: Enter is CANCEL; SIGTERM (the session ends) quits without a
//!   dialog and asks the engine to save.
//!
//! `NIRUDAW_SHOTS=<dir>` also keeps pictures of the dialogs as the X
//! server shows them.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

const BIN: &str = env!("CARGO_BIN_EXE_nirudaw");

fn atom(c: &RustConnection, name: &str) -> u32 {
    c.intern_atom(false, name.as_bytes())
        .unwrap()
        .reply()
        .unwrap()
        .atom
}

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

fn close_request(c: &RustConnection, w: u32) {
    let ev = ClientMessageEvent::new(
        32,
        w,
        atom(c, "WM_PROTOCOLS"),
        [atom(c, "WM_DELETE_WINDOW"), x11rb::CURRENT_TIME, 0, 0, 0],
    );
    c.send_event(false, w, EventMask::NO_EVENT, ev).unwrap();
    c.flush().unwrap();
}

fn keycode(c: &RustConnection, sym: u32) -> u8 {
    let s = c.setup();
    let (min, max) = (s.min_keycode, s.max_keycode);
    let m = c
        .get_keyboard_mapping(min, max - min + 1)
        .unwrap()
        .reply()
        .unwrap();
    let per = m.keysyms_per_keycode as usize;
    let i = m.keysyms.iter().position(|k| *k == sym).expect("the key");
    min + (i / per) as u8
}

fn press(c: &RustConnection, root: u32, w: u32, sym: u32) {
    let code = keycode(c, sym);
    for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
        let ev = KeyPressEvent {
            response_type: kind,
            detail: code,
            sequence: 0,
            time: x11rb::CURRENT_TIME,
            root,
            event: w,
            child: x11rb::NONE,
            root_x: 10,
            root_y: 10,
            event_x: 10,
            event_y: 10,
            state: KeyButMask::default(),
            same_screen: true,
        };
        c.send_event(true, w, EventMask::KEY_PRESS, ev).unwrap();
    }
    c.flush().unwrap();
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

struct Run {
    root: PathBuf,
    sock: PathBuf,
    fake: std::thread::JoinHandle<nirudaw::ui::fake::Fake>,
    ui: Child,
}

/// The fake engine in `state` and the window on `display`.
fn start(tag: &str, state: &str, display: &str) -> Run {
    let root = std::env::temp_dir().join(format!("nirudaw-quitwin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["run", "home", "config", "data", "xdgconfig", "proj"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let sock = root.join("run").join("fake.sock");
    let mut fake = nirudaw::ui::fake::Fake::new(
        &root.join("proj"),
        nirudaw::ipc::Template::SynthAndAudio,
        false,
    );
    fake.set_state(state);
    let s2 = sock.clone();
    let fake = std::thread::spawn(move || fake.run(&s2).unwrap());
    let t = Instant::now();
    while !sock.exists() {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let ui = Command::new(BIN)
        .arg("--no-engine-start")
        .env("DISPLAY", display)
        .env("NIRUDAW_SOCKET", &sock)
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("NIRUDAW_HOME", root.join("home"))
        .env("NIRUDAW_CONFIG", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("xdgconfig"))
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    Run {
        root,
        sock,
        fake,
        ui,
    }
}

impl Run {
    fn alive(&mut self) -> bool {
        self.ui.try_wait().unwrap().is_none()
    }

    fn exits(&mut self, secs: u64) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if !self.alive() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// What the window sent the engine on its way out.
    fn done(mut self) -> Option<bool> {
        if self.alive() {
            let _ = self.ui.kill();
        }
        let _ = self.ui.wait();
        // The fake stops on the Quit; without one, end it.
        let t = Instant::now();
        while !self.fake.is_finished() && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let q = if self.fake.is_finished() {
            self.fake.join().unwrap().quit_with
        } else {
            // A Bye{quit:true} by hand stops it.
            let mut s = std::os::unix::net::UnixStream::connect(&self.sock).unwrap();
            nirudaw::ipc::send(&mut s, &nirudaw::ipc::ToEngine::Bye { quit: true }).unwrap();
            self.fake.join().unwrap().quit_with
        };
        let _ = std::fs::remove_dir_all(&self.root);
        q
    }
}

fn window(c: &RustConnection, root: u32) -> u32 {
    let t = Instant::now();
    loop {
        if let Some(w) = find_window(c, root, "NIRUDAW") {
            // Drawn at least once.
            std::thread::sleep(Duration::from_millis(600));
            return w;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no window");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn closing_the_window_asks_only_when_work_would_be_lost() {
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
    const RETURN: u32 = 0xff0d;

    // Clean: WM_DELETE_WINDOW quits at once.
    let mut r = start("clean", "", &display);
    let w = window(&c, root);
    close_request(&c, w);
    assert!(r.exits(10), "a clean project quits at once");
    assert_eq!(r.done(), Some(false));

    // Unsaved: the dialog; a second request does not quit; Enter saves.
    let mut r = start("dirty", "dirty", &display);
    let w = window(&c, root);
    close_request(&c, w);
    std::thread::sleep(Duration::from_millis(800));
    assert!(r.alive(), "unsaved changes ask first");
    close_request(&c, w);
    std::thread::sleep(Duration::from_millis(500));
    assert!(r.alive(), "a second close request does not quit");
    if let Some(d) = &shots {
        shot(&c, root, &d.join("quit-unsaved-xvfb.png"));
    }
    press(&c, root, w, RETURN);
    assert!(r.exits(10), "Enter is SAVE AND QUIT");
    assert_eq!(r.done(), Some(true), "it asked the engine to save");

    // Recording: Enter is CANCEL; SIGTERM quits without a dialog and saves.
    let mut r = start("rec", "dirty,recording", &display);
    let w = window(&c, root);
    close_request(&c, w);
    std::thread::sleep(Duration::from_millis(800));
    assert!(r.alive());
    if let Some(d) = &shots {
        shot(&c, root, &d.join("quit-recording-xvfb.png"));
    }
    press(&c, root, w, RETURN);
    std::thread::sleep(Duration::from_millis(500));
    assert!(r.alive(), "Enter is CANCEL while recording");
    // SAFETY: a signal to the window this test started.
    unsafe { libc::kill(r.ui.id() as i32, libc::SIGTERM) };
    assert!(r.exits(10), "the session ends: no dialog");
    assert_eq!(r.done(), Some(true), "and the engine saves");
}
