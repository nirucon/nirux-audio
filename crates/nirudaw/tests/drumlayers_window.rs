//! 1.16 drumlayers: the sample panel's way back up the folder tree and
//! KIT TO TRACKS, end to end on a private X display
//! (`NIRUDAW_TEST_DISPLAY=:N`, an Xvfb the caller started; never the
//! desktop's), with the fake engine in this process. A generated layered
//! drum pack (short sine hits, no real samples) shaped like a NIRU-DS pack
//! with a RIDES add-on folder, and a NIRUDRUMS track playing its kit SFZ.
//!
//! The panel (`B`): DRUMS, down into the pack's RIDES/Wash20, then
//! Backspace and Left go back up with the folder we came out of selected,
//! Right opens again. The track menu (`Shift+F10`): KIT TO TRACKS (ONE
//! MIDI TRACK) makes a piece track per drum in a folder, one undo step.
//!
//! `NIRUDAW_SHOTS=<dir>` keeps pictures as the X server shows them.
use nirudaw::model::{Clip, ClipData, MidiTake, Note, Project, TrackKind};
use nirudaw::ops::Op;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

const BIN: &str = env!("CARGO_BIN_EXE_nirudaw");

/// The window tests share the X display: one at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    click_b(c, root, w, x, y, 1)
}

fn click_b(c: &RustConnection, root: u32, w: u32, x: i16, y: i16, b: u8) {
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
        (
            BUTTON_RELEASE_EVENT,
            if b == 3 {
                KeyButMask::BUTTON3
            } else {
                KeyButMask::BUTTON1
            },
        ),
    ] {
        let ev = ButtonPressEvent {
            response_type: kind,
            detail: b,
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

/// A sine hit, `secs` long.
fn hit(path: &Path, hz: f32, secs: f32, amp: f32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let n = (secs * 48_000.0) as usize;
    let s: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / 48_000.0;
            amp * (std::f32::consts::TAU * hz * t).sin() * (-t / (secs * 0.4)).exp()
        })
        .collect();
    nirudaw::engine::media::write_wav_f32(path, 48_000, &[&s]).unwrap();
}

/// The pack: kick, snare, the hi-hat (closed, open, pedal: one choke
/// group), a crash, rides in an add-on folder (`RIDES/<ride>/`), and its
/// kit SFZ. Returns the SFZ.
fn pack(dir: &Path) -> PathBuf {
    let mut sfz = String::from("<group> loop_mode=one_shot amp_veltrack=22\n");
    let mut hz = 110.0;
    for (rel, key, layers, takes, secs, extra) in [
        ("KICK/KICK_Stone", 36u8, 3u32, 2u32, 0.4f32, ""),
        ("SNARE/SNARE_Iron", 38, 3, 2, 0.3, ""),
        ("HAT/HAT_Closed", 42, 3, 2, 0.12, " group=1 off_by=1"),
        ("HAT/HAT_Open", 46, 3, 2, 0.8, " group=1 off_by=1"),
        ("HAT/HAT_Pedal", 44, 2, 1, 0.1, " group=1 off_by=1"),
        ("CYM/CYM_Dark16", 49, 2, 2, 1.0, ""),
        ("RIDES/Wash20/RIDE_Wash20", 51, 3, 2, 1.0, ""),
        ("RIDES/OldRide22/RIDE_OldRide22", 59, 2, 2, 1.0, ""),
    ] {
        let (folder, stem) = rel.rsplit_once('/').unwrap();
        for v in 1..=layers {
            let (lo, hi) = ((v - 1) * 127 / layers + 1, v * 127 / layers);
            for rr in 1..=takes {
                let name = format!("{folder}/{stem}_v{v}_rr{rr}.wav");
                hit(&dir.join(&name), hz, secs, 0.1 + 0.05 * v as f32);
                hz *= 1.07;
                sfz.push_str(&format!(
                    "<region> sample={name} key={key} lovel={lo} hivel={hi} \
                     seq_length={takes} seq_position={rr}{extra}\n"
                ));
            }
        }
    }
    std::fs::write(dir.join("KIT.sfz"), sfz).unwrap();
    dir.join("KIT.sfz")
}

/// A DRUMS track (NIRUDRUMS with the kit) and a bar of a groove.
fn drums(p: &mut Project, kit: &Path) {
    nirudaw::ops::apply(
        p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "DRUMS".into(),
            plugin: Some("nirudrums".into()),
            index: None,
        },
    )
    .unwrap();
    let t = p.tracks.last().unwrap().clone();
    let state = nirudaw::drumkit::made_kit_state(kit).expect("the kit state");
    nirudaw::ops::apply(
        p,
        &Op::SetSlotState {
            id: t.instrument.as_ref().unwrap().id,
            state,
        },
    )
    .unwrap();
    let mut notes = Vec::new();
    for i in 0..8 {
        let b = i as f64 * 0.5;
        notes.push(Note(b, 0.2, if i == 5 { 46 } else { 42 }, 90, 0));
    }
    for b in [0.0, 1.5, 2.0] {
        notes.push(Note(b, 0.25, 36, 110, 0));
    }
    for (b, v) in [(1.0, 115), (2.75, 30), (3.0, 108)] {
        notes.push(Note(b, 0.25, 38, v, 0));
    }
    notes.push(Note(0.0, 0.5, 49, 100, 0));
    notes.push(Note(2.0, 0.25, 51, 90, 0));
    notes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let id = p.new_id();
    let clip = Clip {
        id,
        start: 0.0,
        name: "GROOVE".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 4.0,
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
    nirudaw::ops::apply(p, &Op::AddClip { track: t.id, clip }).unwrap();
}

#[test]
fn the_sample_panel_goes_back_up_and_kit_to_tracks_makes_piece_tracks() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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
    let tmp = std::env::temp_dir().join(format!("nirudaw-drumwin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    for d in [
        "run",
        "home",
        "config",
        "data",
        "xdgconfig",
        "proj",
        "music",
    ] {
        std::fs::create_dir_all(tmp.join(d)).unwrap();
    }
    let packs = tmp.join("music/Drum-machines/NIRU Drum Samples");
    for other in ["NIRU-DS-ALDER", "NIRU-DS-BIRCH", "NIRU-DS-ZINC"] {
        std::fs::create_dir_all(packs.join(other)).unwrap();
    }
    let kit = pack(&packs.join("NIRU-DS-DEMOKIT"));
    let sock = tmp.join("run").join("fake.sock");
    let mut fake =
        nirudaw::ui::fake::Fake::new(&tmp.join("proj"), nirudaw::ipc::Template::Empty, false);
    drums(&mut fake.project, &kit);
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
        .env("NIRUDAW_MUSIC", tmp.join("music"))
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
    let geo = c.get_geometry(w).unwrap().reply().unwrap();
    let (ww, wh) = (geo.width as f32, geo.height as f32);
    eprintln!("window {ww}x{wh}");
    const B: u32 = 0x62;
    const BACKSPACE: u32 = 0xff08;
    const LEFT: u32 = 0xff51;
    const RIGHT: u32 = 0xff53;
    const ESC: u32 = 0xff1b;
    let none = KeyButMask::default();
    let pause = || std::thread::sleep(Duration::from_millis(400));
    snap("drumlayers-1-kit-track-xvfb.png");
    // The sample panel, DRUMS, then down the tree by clicks.
    press(&c, root, w, B, none);
    pause();
    // The panel: the right 270 px under the top bar (53 px at 1366x768).
    let (rx, ry) = (ww - 270.0, 53.0);
    let bw = (270.0 - 24.0) / 3.0;
    let tab = |i: usize| (rx + 6.0 + i as f32 * (bw + 6.0) + bw / 2.0, ry + 16.0);
    // 1.19 browse: the list starts under the search field and the
    // preview's row (104 px).
    let row = |i: usize| (rx + 60.0, ry + 104.0 + 2.0 + 20.0 * i as f32 + 10.0);
    let at = |p: (f32, f32)| (p.0 as i16, p.1 as i16);
    let (x, y) = at(tab(1));
    click(&c, root, w, x, y);
    pause();
    // DRUMS: NIRU Drum Samples (row 0); then .., ALDER, BIRCH, DEMOKIT.
    for r in [0usize, 3, 4, 2] {
        let (x, y) = at(row(r));
        click(&c, root, w, x, y);
        pause();
    }
    snap("drumlayers-2-panel-deep-xvfb.png");
    // Backspace: RIDES with Wash20 selected; Left: the pack, RIDES
    // selected; Left: the packs, DEMOKIT selected.
    press(&c, root, w, BACKSPACE, none);
    pause();
    snap("drumlayers-3-panel-up-xvfb.png");
    press(&c, root, w, LEFT, none);
    press(&c, root, w, LEFT, none);
    pause();
    snap("drumlayers-4-panel-up-twice-xvfb.png");
    press(&c, root, w, RIGHT, none);
    pause();
    snap("drumlayers-5-panel-right-xvfb.png");
    press(&c, root, w, ESC, none);
    // KIT TO TRACKS from the track menu (a right click on the header).
    click_b(&c, root, w, 120, 166, 3);
    pause();
    snap("drumlayers-6-track-menu-xvfb.png");
    // KIT TO TRACKS (ONE MIDI TRACK): the row after TIME OFFSET (351 px
    // at 1366x768: the menu is pushed up to fit the screen; 1.19 added
    // LOCK above it).
    click(&c, root, w, 200, 351);
    std::thread::sleep(Duration::from_millis(900));
    snap("drumlayers-7-piece-tracks-xvfb.png");
    let _ = wh;
    let _ = ui.kill();
    let _ = ui.wait();
    let mut s = std::os::unix::net::UnixStream::connect(&sock).unwrap();
    nirudaw::ipc::send(&mut s, &nirudaw::ipc::ToEngine::Bye { quit: true }).unwrap();
    let fake = fake.join().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let names: Vec<&str> = fake
        .project
        .tracks
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    eprintln!("tracks: {names:?}");
    assert!(names.len() >= 6, "piece tracks were made: {names:?}");
    assert!(names.iter().any(|n| n.contains("HAT")), "{names:?}");
    assert!(
        names.contains(&"DRUMS MIDI"),
        "the kit track plays on: {names:?}"
    );
    let src = fake
        .project
        .tracks
        .iter()
        .find(|t| t.name == "DRUMS MIDI")
        .unwrap()
        .id;
    let hat = fake
        .project
        .tracks
        .iter()
        .find(|t| t.name == "HAT")
        .unwrap();
    assert_eq!(
        hat.x.midi_from,
        Some(src),
        "the HAT plays the MIDI track's notes"
    );
    assert!(names.iter().any(|n| n.contains("KICK")), "{names:?}");
}

/// 1.16 drums2: KIT OUTPUTS from the track menu makes an audio track per
/// drum output in a folder (one undo step), and a kit output track's menu
/// offers BAKE TO AUDIO. `NIRUDAW_SHOTS` keeps the pictures.
#[test]
fn kit_outputs_from_the_track_menu_make_a_track_per_drum() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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
    let tmp = std::env::temp_dir().join(format!("nirudaw-kitouts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    for d in [
        "run",
        "home",
        "config",
        "data",
        "xdgconfig",
        "proj",
        "music",
    ] {
        std::fs::create_dir_all(tmp.join(d)).unwrap();
    }
    let kit = pack(&tmp.join("music/Drum-machines/NIRU Drum Samples/NIRU-DS-DEMOKIT"));
    let sock = tmp.join("run").join("fake.sock");
    let mut fake =
        nirudaw::ui::fake::Fake::new(&tmp.join("proj"), nirudaw::ipc::Template::Empty, false);
    drums(&mut fake.project, &kit);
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
        .env("NIRUDAW_MUSIC", tmp.join("music"))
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
    let pause = || std::thread::sleep(Duration::from_millis(400));
    // The track menu: KIT TO TRACKS at 351 px, SPLIT CLIPS, then KIT
    // OUTPUTS two rows (22 px) further.
    click_b(&c, root, w, 120, 166, 3);
    pause();
    snap("kitoutputs-1-track-menu-xvfb.png");
    click(&c, root, w, 200, 395);
    std::thread::sleep(Duration::from_millis(900));
    snap("kitoutputs-2-output-tracks-xvfb.png");
    // The KICK output's menu (the second track row): BAKE TO AUDIO.
    click_b(&c, root, w, 120, 296, 3);
    pause();
    snap("kitoutputs-3-bake-menu-xvfb.png");
    let _ = ui.kill();
    let _ = ui.wait();
    let mut s = std::os::unix::net::UnixStream::connect(&sock).unwrap();
    nirudaw::ipc::send(&mut s, &nirudaw::ipc::ToEngine::Bye { quit: true }).unwrap();
    let fake = fake.join().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let p = &fake.project;
    let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
    eprintln!("tracks: {names:?}");
    let kit = p.tracks.iter().find(|t| t.name == "DRUMS").unwrap();
    let outs: Vec<_> = p
        .tracks
        .iter()
        .filter(|t| t.x.aux_from.is_some_and(|a| a.track == kit.id))
        .collect();
    assert!(outs.len() >= 4, "output tracks were made: {names:?}");
    assert!(names.contains(&"KICK"), "{names:?}");
    assert!(outs.iter().all(|t| t.kind == TrackKind::Audio));
    assert!(kit.x.parent.is_some(), "the kit is in the folder");
}
