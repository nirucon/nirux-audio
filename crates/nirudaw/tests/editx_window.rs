//! 1.19 editx: NOTES, markers, RIPPLE and LOCK end to end on a private
//! X display (`NIRUDAW_TEST_DISPLAY=:N`, an Xvfb the caller started;
//! never the desktop's), with the fake engine in this process and a
//! generated band (no audio files, no samples).
//!
//! `Ctrl+Alt+N` opens NOTES and typing writes the project's note;
//! `Shift+M` drops a marker at the play position and its name is typed;
//! `Alt+P` turns RIPPLE to TRACK (kept in ui.json); a click selects the
//! HIHAT clip and `Ctrl+L` locks it, after which `Delete` leaves it.
//!
//! `NIRUDAW_SHOTS=<dir>` keeps pictures as the X server shows them.
use nirudaw::model::{Clip, ClipData, MidiTake, Note, Project, TrackKind};
use nirudaw::ops::Op;
use std::path::PathBuf;
use std::process::{Command, Stdio};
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

fn press(c: &RustConnection, root: u32, w: u32, sym: u32, state: KeyButMask) {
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
            state,
            same_screen: true,
        };
        c.send_event(true, w, EventMask::KEY_PRESS, ev).unwrap();
    }
    c.flush().unwrap();
}

fn click(c: &RustConnection, root: u32, w: u32, x: i16, y: i16) {
    let mv = MotionNotifyEvent {
        response_type: MOTION_NOTIFY_EVENT,
        detail: Motion::NORMAL,
        sequence: 0,
        time: x11rb::CURRENT_TIME,
        root,
        event: w,
        child: x11rb::NONE,
        root_x: x,
        root_y: y,
        event_x: x,
        event_y: y,
        state: KeyButMask::default(),
        same_screen: true,
    };
    c.send_event(true, w, EventMask::POINTER_MOTION, mv)
        .unwrap();
    for (kind, state) in [
        (BUTTON_PRESS_EVENT, KeyButMask::default()),
        (BUTTON_RELEASE_EVENT, KeyButMask::BUTTON1),
    ] {
        let ev = ButtonPressEvent {
            response_type: kind,
            detail: 1,
            sequence: 0,
            time: x11rb::CURRENT_TIME,
            root,
            event: w,
            child: x11rb::NONE,
            root_x: x,
            root_y: y,
            event_x: x,
            event_y: y,
            state,
            same_screen: true,
        };
        let mask = if kind == BUTTON_PRESS_EVENT {
            EventMask::BUTTON_PRESS
        } else {
            EventMask::BUTTON_RELEASE
        };
        c.send_event(true, w, mask, ev).unwrap();
        std::thread::sleep(Duration::from_millis(60));
    }
    c.flush().unwrap();
}

/// The whole screen as a PNG.
fn shot(c: &RustConnection, root: u32, path: &std::path::Path) {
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

fn window(c: &RustConnection, root: u32) -> u32 {
    let t = Instant::now();
    loop {
        if let Some(w) = find_window(c, root, "NIRUDAW") {
            std::thread::sleep(Duration::from_millis(800));
            return w;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no window");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The band: generated notes on five instrument tracks.
fn band(p: &mut Project) {
    let l = 16.0;
    let kick: Vec<Note> = (0..32)
        .map(|i| Note(i as f64 * 0.5, 0.2, 36, 110, 0))
        .collect();
    let snare: Vec<Note> = (0..4)
        .flat_map(|b| [1.0, 3.0].map(|x| Note(b as f64 * 4.0 + x, 0.2, 38, 112, 0)))
        .collect();
    let hat: Vec<Note> = (0..64)
        .map(|i| Note(i as f64 * 0.25, 0.1, 42, 100, 0))
        .collect();
    let bass: Vec<Note> = (0..32)
        .map(|i| Note(i as f64 * 0.5, 0.45, 28, 100, 0))
        .collect();
    let keys: Vec<Note> = (0..4)
        .flat_map(|b| [36u8, 43, 60, 63, 67].map(|k| Note(b as f64 * 4.0, 3.5, k, 90, 0)))
        .collect();
    for (name, plugin, notes) in [
        ("KICK", "nirusample", kick),
        ("SNARE", "nirusample", snare),
        ("HIHAT", "nirusample", hat),
        ("BASS", "nirubass", bass),
        ("PIANO", "nirusynth", keys),
    ] {
        nirudaw::ops::apply(
            p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: name.into(),
                plugin: Some(plugin.into()),
                index: None,
            },
        )
        .unwrap();
        let track = p.tracks.last().unwrap().id;
        let id = p.new_id();
        let clip = Clip {
            id,
            start: 0.0,
            name: name.into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: l,
                takes: vec![MidiTake {
                    notes,
                    ..Default::default()
                }],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        };
        nirudaw::ops::apply(p, &Op::AddClip { track, clip }).unwrap();
    }
}

#[test]
fn notes_markers_ripple_and_lock_work_from_the_keys() {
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
    let tmp = std::env::temp_dir().join(format!("nirudaw-editxwin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    for d in ["run", "home", "config", "data", "xdgconfig", "proj"] {
        std::fs::create_dir_all(tmp.join(d)).unwrap();
    }
    let sock = tmp.join("run").join("fake.sock");
    let mut fake =
        nirudaw::ui::fake::Fake::new(&tmp.join("proj"), nirudaw::ipc::Template::Empty, false);
    band(&mut fake.project);
    let s2 = sock.clone();
    let fake = std::thread::spawn(move || fake.run(&s2).unwrap());
    let t = Instant::now();
    while !sock.exists() {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut ui = Command::new(BIN)
        .arg("--no-engine-start")
        .env("DISPLAY", &display)
        .env("NIRUDAW_SOCKET", &sock)
        .env("XDG_RUNTIME_DIR", tmp.join("run"))
        .env("NIRUDAW_HOME", tmp.join("home"))
        .env("NIRUDAW_CONFIG", tmp.join("config"))
        .env("XDG_DATA_HOME", tmp.join("data"))
        .env("XDG_CONFIG_HOME", tmp.join("xdgconfig"))
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let w = window(&c, root);
    let snap = |n: &str| {
        if let Some(d) = &shots {
            shot(&c, root, &d.join(n));
        }
    };
    const RETURN: u32 = 0xff0d;
    const ESC: u32 = 0xff1b;
    const DELETE: u32 = 0xffff;
    let none = KeyButMask::default();
    let ctrl = KeyButMask::CONTROL;
    let alt = KeyButMask::MOD1;
    let pause = || std::thread::sleep(Duration::from_millis(350));
    let typ = |s: &str| {
        for ch in s.chars() {
            press(&c, root, w, ch as u32, none);
        }
    };
    // NOTES: the project's note.
    press(&c, root, w, 'n' as u32, ctrl | alt);
    pause();
    typ("tuning d");
    press(&c, root, w, RETURN, none);
    typ("capo");
    pause();
    snap("editx-1-notes-xvfb.png");
    press(&c, root, w, ESC, none);
    pause();
    // A marker at the play position, named.
    press(&c, root, w, 'm' as u32, KeyButMask::SHIFT);
    pause();
    typ("riff");
    press(&c, root, w, RETURN, none);
    pause();
    // RIPPLE: TRACK.
    press(&c, root, w, 'p' as u32, alt);
    pause();
    snap("editx-2-marker-ripple-xvfb.png");
    // The HIHAT clip selected and locked; Delete then leaves it.
    click(&c, root, w, 430, 330);
    pause();
    press(&c, root, w, 'l' as u32, ctrl);
    pause();
    press(&c, root, w, DELETE, none);
    pause();
    snap("editx-3-locked-xvfb.png");
    let _ = ui.kill();
    let _ = ui.wait();
    let ui_json = std::fs::read_to_string(tmp.join("config").join("ui.json")).unwrap_or_default();
    let mut s = std::os::unix::net::UnixStream::connect(&sock).unwrap();
    nirudaw::ipc::send(&mut s, &nirudaw::ipc::ToEngine::Bye { quit: true }).unwrap();
    let fake = fake.join().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let p = &fake.project;
    assert_eq!(p.notes, "tuning d\ncapo");
    assert!(
        p.markers.iter().any(|m| m.name == "riff" && m.beat == 0.0),
        "{:?}",
        p.markers
    );
    let cfg: serde_json::Value = serde_json::from_str(&ui_json).unwrap_or_default();
    assert_eq!(cfg["ripple"], "track", "{ui_json}");
    let hat = p.tracks.iter().find(|t| t.name == "HIHAT").unwrap();
    assert_eq!(hat.clips.len(), 1, "the locked clip stays");
    assert!(hat.clips[0].x.lock, "Ctrl+L locked it");
}
