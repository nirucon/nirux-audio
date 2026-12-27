//! The NIRUX AUDIO plugins as test subjects, hosted out of process in CLAP
//! and VST3. Skips when the plugins are not built (see common::plugin_dir).
mod common;

use niruhost::host::InProcess;
use niruhost::shm::{mono_ns, thread_cpu_ns};
use niruhost::{render_offline, Format, PluginDesc, Processed, Remote};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

// --------------------------------------------- allocations on one thread

struct Counting;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
}
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

fn note_alloc() {
    if TRACK.try_with(|t| t.get()).unwrap_or(false) {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note_alloc();
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note_alloc();
        System.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note_alloc();
        System.realloc(p, l, n)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note_alloc();
        System.dealloc(p, l)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

// ------------------------------------------------------------------ helpers

fn subjects() -> Option<Vec<PluginDesc>> {
    let dir = common::plugin_dir()?;
    let all = common::plugins(&dir);
    let mut out = Vec::new();
    for name in ["NIRUEQ", "NIRUTAPE"] {
        for f in [Format::Clap, Format::Vst3] {
            match common::find(&all, name, f) {
                Some(d) => out.push(d),
                None => {
                    eprintln!("skip: {name} {f:?} is not in {}", dir.display());
                    return None;
                }
            }
        }
    }
    Some(out)
}

fn one(name: &str, f: Format) -> Option<PluginDesc> {
    let dir = common::plugin_dir()?;
    let d = common::find(&common::plugins(&dir), name, f);
    if d.is_none() {
        eprintln!("skip: {name} {f:?} is not built");
    }
    d
}

fn rms(v: &[f32]) -> f64 {
    (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// In process, with the same compensation as `render_offline`.
fn render_in_process(
    p: &mut InProcess,
    l: &[f32],
    r: &[f32],
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let lat = p.latency() as usize;
    let mut a = l.to_vec();
    let mut b = r.to_vec();
    a.resize(l.len() + lat, 0.0);
    b.resize(r.len() + lat, 0.0);
    let mut at = 0;
    while at < a.len() {
        let k = (a.len() - at).min(block);
        p.process(&mut a[at..at + k], &mut b[at..at + k]);
        at += k;
    }
    (a[lat..].to_vec(), b[lat..].to_vec())
}

/// Change the first non-zero number in the state's [params] section
/// (the kit's state is text; a VST3 state holds it as the component's).
fn tweak_state(state: &[u8]) -> Vec<u8> {
    let (head, body) = state.split_at(4);
    if head == b"NHV1" {
        let n = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
        let comp = tweak_text(&body[4..4 + n]);
        let mut v = head.to_vec();
        v.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        v.extend_from_slice(&comp);
        v.extend_from_slice(&body[4 + n..]);
        return v;
    }
    let mut v = head.to_vec();
    v.extend_from_slice(&tweak_text(body));
    v
}

fn tweak_text(body: &[u8]) -> Vec<u8> {
    let text = String::from_utf8(body.to_vec()).expect("the kit's state is text");
    let mut out = Vec::new();
    let mut in_params = false;
    let mut done = false;
    for line in text.lines() {
        if line.trim() == "[params]" {
            in_params = true;
        }
        let mut l = line.to_string();
        if in_params && !done {
            if let Some((k, v)) = line.split_once(" = ") {
                if let Ok(x) = v.trim().parse::<f64>() {
                    if x != 0.0 {
                        l = format!("{k} = {}", x * 0.5);
                        done = true;
                    }
                }
            }
        }
        out.push(l);
    }
    assert!(done, "no number to change in the state");
    (out.join("\n") + "\n").into_bytes()
}

// -------------------------------------------------------------------- tests

#[test]
fn offline_render_matches_in_process() {
    let Some(list) = subjects() else { return };
    let (l, r) = common::signal(96000);
    for d in &list {
        let mut remote = Remote::spawn(d, 48000.0, 512).unwrap();
        let lat = remote.latency();
        let (ol, or) = render_offline(std::slice::from_mut(&mut remote), &l, &r, 512).unwrap();
        assert_eq!((ol.len(), or.len()), (l.len(), r.len()));
        assert!(ol.iter().chain(&or).all(|v| v.is_finite() && v.abs() < 8.0));
        assert!(rms(&ol) > 0.01 && rms(&or) > 0.01, "silent output");
        let mut local = InProcess::load(d, 48000.0, 512).unwrap();
        // render_offline tells the plugin it renders offline: so here.
        local.set_offline(true);
        assert_eq!(local.latency(), lat);
        let (il, ir) = render_in_process(&mut local, &l, &r, 512);
        let diff = max_diff(&ol, &il).max(max_diff(&or, &ir));
        println!(
            "{} {:?}: latency {lat}, rms {:.3}, max difference to in process {diff:e}",
            d.name,
            d.format,
            rms(&ol)
        );
        assert!(
            diff < 1e-5,
            "{} {:?} differs from in process: {diff}",
            d.name,
            d.format
        );
    }
}

/// `state` with its `decay` halved (NIRUSPACE: a new response to build).
fn half_decay(state: &[u8]) -> Vec<u8> {
    let (head, body) = state.split_at(4);
    let edit = |b: &[u8]| -> Vec<u8> {
        let text = String::from_utf8(b.to_vec()).expect("the state is text");
        let mut done = false;
        let out: Vec<String> = text
            .lines()
            .map(|l| match l.split_once(" = ") {
                Some(("decay", v)) if !done => {
                    done = true;
                    format!("decay = {}", v.trim().parse::<f64>().unwrap() * 0.5)
                }
                _ => l.to_string(),
            })
            .collect();
        assert!(done, "no decay in the state");
        (out.join("\n") + "\n").into_bytes()
    };
    let mut v = head.to_vec();
    if head == b"NHV1" {
        let n = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
        let comp = edit(&body[4..4 + n]);
        v.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        v.extend_from_slice(&comp);
        v.extend_from_slice(&body[4 + n..]);
    } else {
        v.extend_from_slice(&edit(body));
    }
    v
}

// 1.9.0 determinism
#[test]
fn offline_renders_tell_the_plugins_and_repeat_bit_for_bit() {
    // NIRUSPACE builds its response on a thread of its own. A render
    // right after a new setting has it from the first sample when the
    // plugin is told it renders offline (in real time the old response
    // plays until the new one is there): the same as a render long after,
    // every time.
    let mut sig = vec![0.0f32; 48000];
    sig[100] = 0.5;
    for f in [Format::Clap, Format::Vst3] {
        let Some(d) = one("NIRUSPACE", f) else { return };
        let mut outs = Vec::new();
        for k in 0..4 {
            let mut remote = Remote::spawn(&d, 48000.0, 512).unwrap();
            let st = half_decay(&remote.state().unwrap());
            remote.set_state(&st).unwrap();
            if k == 0 {
                // The reference: the new response is long built.
                std::thread::sleep(Duration::from_secs(2));
            }
            assert!(!remote.offline());
            let (ol, or) =
                render_offline(std::slice::from_mut(&mut remote), &sig, &sig, 512).unwrap();
            assert!(!remote.offline(), "back to real time after the render");
            let tail = rms(&ol[4800..24000]);
            assert!(tail > 1e-4, "{f:?}: no reverb in the render ({tail:e})");
            outs.push((ol, or));
        }
        assert!(outs.iter().all(|o| *o == outs[0]), "{f:?}: renders differ");
    }
}

#[test]
fn state_round_trip() {
    let Some(list) = subjects() else { return };
    for d in &list {
        let mut a = Remote::spawn(d, 48000.0, 256).unwrap();
        let mut b = Remote::spawn(d, 48000.0, 256).unwrap();
        let s1 = a.state().unwrap();
        b.set_state(&s1).unwrap();
        assert_eq!(b.state().unwrap(), s1, "{} {:?}", d.name, d.format);
        // A changed parameter travels to the other instance.
        let tweaked = tweak_state(&s1);
        b.set_state(&tweaked).unwrap();
        let s2 = b.state().unwrap();
        assert_ne!(s2, s1, "the change took effect");
        a.set_state(&s2).unwrap();
        assert_eq!(a.state().unwrap(), s2);
        // The project file's text form.
        let text = niruhost::state_to_text(&s2);
        assert_eq!(niruhost::state_from_text(&text).unwrap(), s2);
        // A state of the other format, or garbage, is refused (and the
        // helper lives on).
        let other = list
            .iter()
            .find(|o| o.name == d.name && o.format != d.format)
            .unwrap();
        let mut c = Remote::spawn(other, 48000.0, 256).unwrap();
        assert!(c.set_state(&s1).is_err());
        assert!(c.set_state(b"garbage").is_err());
        assert!(c.alive());
        c.ping().unwrap();
    }
}

struct Stats {
    blocks: usize,
    ok: usize,
    late: usize,
    dead: usize,
    allocs: usize,
    client_cpu_ns: u64,
    wall_ns: u64,
    helper_cpu_ns: u64,
    energy: f64,
}

/// Run `blocks` realtime 256-frame blocks on a new thread, as an audio
/// callback would: everything allocated before the loop.
fn realtime_run(mut port: niruhost::AudioPort, blocks: usize) -> (niruhost::AudioPort, Stats) {
    let (l, r) = common::signal(48000);
    let t = std::thread::spawn(move || {
        let mut bl = [0.0f32; 256];
        let mut br = [0.0f32; 256];
        let mut s = Stats {
            blocks,
            ok: 0,
            late: 0,
            dead: 0,
            allocs: 0,
            client_cpu_ns: 0,
            wall_ns: 0,
            helper_cpu_ns: 0,
            energy: 0.0,
        };
        // Warm up (first touches, lazy plugin set-up).
        for _ in 0..20 {
            bl.copy_from_slice(&l[..256]);
            br.copy_from_slice(&r[..256]);
            port.process(&mut bl, &mut br);
        }
        ALLOCS.store(0, Ordering::Relaxed);
        TRACK.with(|t| t.set(true));
        let c0 = thread_cpu_ns();
        let w0 = mono_ns();
        for k in 0..blocks {
            let at = (k * 256) % (48000 - 256);
            bl.copy_from_slice(&l[at..at + 256]);
            br.copy_from_slice(&r[at..at + 256]);
            match port.process(&mut bl, &mut br) {
                Processed::Ok => {
                    s.ok += 1;
                    s.helper_cpu_ns += port.helper_cpu_ns();
                    s.energy += bl.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
                }
                Processed::Late => s.late += 1,
                Processed::Dead => s.dead += 1,
            }
        }
        s.client_cpu_ns = thread_cpu_ns() - c0;
        s.wall_ns = mono_ns() - w0;
        TRACK.with(|t| t.set(false));
        s.allocs = ALLOCS.load(Ordering::Relaxed);
        (port, s)
    });
    t.join().unwrap()
}

#[test]
fn realtime_thread_never_allocates() {
    let Some(list) = subjects() else { return };
    for d in list.iter().filter(|d| d.name == "NIRUEQ") {
        let mut remote = Remote::spawn(d, 48000.0, 1024).unwrap();
        let mut port = remote.take_port().unwrap();
        // Generous for debug builds of the plugins on a loaded machine;
        // the late path is tested on its own below.
        port.set_deadline_fraction(4.0);
        let (port, s) = realtime_run(port, 1000);
        remote.put_port(port);
        println!(
            "{} {:?}: {} blocks of 256: {} ok, {} late, {} dead; per block: client CPU {:.1} us, \
             wall round trip {:.1} us, helper CPU {:.1} us; allocations {}",
            d.name,
            d.format,
            s.blocks,
            s.ok,
            s.late,
            s.dead,
            s.client_cpu_ns as f64 / s.blocks as f64 / 1e3,
            s.wall_ns as f64 / s.blocks as f64 / 1e3,
            s.helper_cpu_ns as f64 / s.ok.max(1) as f64 / 1e3,
            s.allocs
        );
        assert_eq!(s.allocs, 0, "the audio thread allocated");
        assert_eq!(s.dead, 0);
        assert!(
            s.ok * 10 >= s.blocks * 9,
            "too many late blocks: {}",
            s.late
        );
        assert!(s.energy > 1.0, "silent");
        // The client's own CPU per block stays small (thread CPU time: the
        // copy in and out and two futex calls).
        assert!(
            s.client_cpu_ns / (s.blocks as u64) < 200_000,
            "client CPU per block {} ns",
            s.client_cpu_ns / s.blocks as u64
        );
        assert!(remote.alive());
        remote.ping().unwrap();
    }
}

#[test]
fn killed_helper_is_dead_without_a_crash() {
    let Some(d) = one("NIRUTAPE", Format::Clap) else {
        return;
    };
    let mut remote = Remote::spawn(&d, 48000.0, 256).unwrap();
    let pid = remote.pid();
    let mut port = remote.take_port().unwrap();
    let played = Arc::new(AtomicUsize::new(0));
    let p2 = played.clone();
    let t = std::thread::spawn(move || {
        let mut l = [0.1f32; 256];
        let mut r = [0.1f32; 256];
        for _ in 0..2_000_000 {
            match port.process(&mut l, &mut r) {
                Processed::Dead => return (port, true),
                _ => {
                    p2.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        (port, false)
    });
    while played.load(Ordering::Relaxed) < 100 {
        std::thread::sleep(Duration::from_millis(2));
    }
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    let (mut port, dead) = t.join().unwrap();
    assert!(dead, "the port noticed the dead helper");
    let mut l = [0.5f32; 64];
    let mut r = [0.5f32; 64];
    assert_eq!(port.process(&mut l, &mut r), Processed::Dead);
    assert!(l.iter().all(|v| *v == 0.5), "untouched");
    assert!(port.is_dead());
    assert!(!remote.alive());
    assert!(remote.state().is_err());
    assert!(remote.show_editor().is_err());
    remote.put_port(port);
    assert_eq!(remote.process(&mut l, &mut r), Processed::Dead);
    assert!(remote.process_offline(&mut l, &mut r).is_err());
}

#[test]
fn stopped_helper_is_late_then_catches_up() {
    let Some(d) = one("NIRUEQ", Format::Vst3) else {
        return;
    };
    let mut remote = Remote::spawn(&d, 48000.0, 256).unwrap();
    let pid = remote.pid() as i32;
    let mut l = [0.25f32; 256];
    let mut r = [0.25f32; 256];
    // The first blocks may be late (start-up); offline waits for them.
    remote.process_offline(&mut l, &mut r).unwrap();
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    // The signal is asynchronous: wait until the process shows as stopped.
    let stopped = || {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| {
                s.rsplit_once(')')
                    .map(|(_, rest)| rest.trim_start().starts_with('T'))
            })
            .unwrap_or(false)
    };
    assert!(wait_until(stopped), "the helper stopped");
    for _ in 0..3 {
        let mut a = [0.25f32; 256];
        let mut b = [0.25f32; 256];
        assert_eq!(remote.process(&mut a, &mut b), Processed::Late);
        assert!(a.iter().all(|v| *v == 0.25), "a late block is left dry");
    }
    assert!(remote.alive(), "stopped is not dead");
    unsafe { libc::kill(pid, libc::SIGCONT) };
    let mut ok = false;
    for _ in 0..2000 {
        let mut a = [0.25f32; 256];
        let mut b = [0.25f32; 256];
        if remote.process(&mut a, &mut b) == Processed::Ok {
            ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(ok, "the helper caught up");
    assert!(remote.port_mut().unwrap().late_blocks() >= 3);
    remote.ping().unwrap();
}

/// NIRUCOMP's look-ahead: a latency change through a restart, then
/// compensation and the delay-compensated bypass.
#[test]
fn latency_change_restart_and_compensation() {
    let Some(d) = one("NIRUCOMP", Format::Clap) else {
        return;
    };
    let mut remote = Remote::spawn(&d, 48000.0, 512).unwrap();
    assert_eq!(remote.latency(), 0);
    let s = remote.state().unwrap();
    let text = String::from_utf8_lossy(&s[4..]).into_owned();
    assert!(text.contains("lookahead = \"Off\""), "{text}");
    let mut s3 = s[..4].to_vec();
    s3.extend_from_slice(
        text.replace("lookahead = \"Off\"", "lookahead = \"3 ms\"")
            .as_bytes(),
    );
    remote.set_state(&s3).unwrap();
    // The plugin asks for a restart from its process call.
    let mut lat = 0;
    for _ in 0..500 {
        let mut a = [0.0f32; 512];
        let mut b = [0.0f32; 512];
        remote.process_offline(&mut a, &mut b).unwrap();
        lat = remote.latency();
        if lat > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(lat, 144, "3 ms at 48 kHz");
    let (l, r) = common::signal(48000);
    // Compensated: the same as in process with the same restart.
    let (ol, or) = render_offline(std::slice::from_mut(&mut remote), &l, &r, 512).unwrap();
    let mut local = InProcess::load(&d, 48000.0, 512).unwrap();
    local.plugin.set_state(&s3).unwrap();
    let mut restarted = false;
    for _ in 0..50 {
        let mut a = [0.0f32; 512];
        let mut b = [0.0f32; 512];
        local.process(&mut a, &mut b);
        if local.service() {
            restarted = true;
            break;
        }
    }
    assert!(restarted);
    assert_eq!(local.latency(), 144);
    let (il, ir) = render_in_process(&mut local, &l, &r, 512);
    let diff = max_diff(&ol, &il).max(max_diff(&or, &ir));
    println!("NIRUCOMP with look-ahead: latency {lat}, max difference to in process {diff:e}");
    assert!(diff < 1e-5);
    // Uncompensated, the output is late by exactly the latency: its
    // latency frames of start-up, then the compensated render.
    let mut local = InProcess::load(&d, 48000.0, 512).unwrap();
    local.plugin.set_state(&s3).unwrap();
    for _ in 0..50 {
        let mut a = [0.0f32; 512];
        let mut b = [0.0f32; 512];
        local.process(&mut a, &mut b);
        if local.service() {
            break;
        }
    }
    let mut a = l.clone();
    let mut b = r.clone();
    local.process(&mut a, &mut b);
    assert!(max_diff(&a[144..], &il[..l.len() - 144]) < 1e-5);
    let (tl, _) = remote.flush_latency().unwrap();
    assert_eq!(tl.len(), 144);
    // Bypass: the input delayed by the latency, bit for bit.
    remote.set_bypass(true);
    let mut a = l[..4096].to_vec();
    let mut b = r[..4096].to_vec();
    remote.process_offline(&mut a, &mut b).unwrap();
    let mut a2 = l[4096..8192].to_vec();
    let mut b2 = r[4096..8192].to_vec();
    remote.process_offline(&mut a2, &mut b2).unwrap();
    assert_eq!(&a2[..], &l[4096 - 144..8192 - 144]);
    assert_eq!(&b2[..], &r[4096 - 144..8192 - 144]);
}

// ------------------------------------------------------------------ editors

fn top_windows_named(name: &str) -> Vec<(u32, usize)> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return Vec::new();
    };
    let root = conn.setup().roots[screen].root;
    let Ok(tree) = conn.query_tree(root).unwrap().reply() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for w in tree.children {
        let title = conn
            .get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).into_owned())
            .unwrap_or_default();
        if title == name {
            let kids = conn
                .query_tree(w)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|t| t.children.len())
                .unwrap_or(0);
            out.push((w, kids));
        }
    }
    out
}

fn wait_until(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..300 {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn close_by_window_manager(win: u32) {
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
    let (conn, _) = x11rb::connect(None).unwrap();
    let atom = |n: &str| {
        conn.intern_atom(false, n.as_bytes())
            .unwrap()
            .reply()
            .unwrap()
            .atom
    };
    let (protocols, delete) = (atom("WM_PROTOCOLS"), atom("WM_DELETE_WINDOW"));
    let ev = ClientMessageEvent::new(32, win, protocols, [delete, 0, 0, 0, 0]);
    // check() waits for the server (a round trip), so the event is sent
    // before this connection goes away.
    conn.send_event(false, win, EventMask::NO_EVENT, ev)
        .unwrap()
        .check()
        .unwrap();
}

/// The editor tests look for windows by title: one at a time.
static EDITORS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The size of the top-level window titled `name` and of the plugin's
/// window inside it.
fn editor_sizes(name: &str) -> Option<((u16, u16), (u16, u16))> {
    use x11rb::protocol::xproto::ConnectionExt;
    let (top, _) = *top_windows_named(name).first()?;
    let (conn, _) = x11rb::connect(None).ok()?;
    let g = conn.get_geometry(top).ok()?.reply().ok()?;
    let kid = *conn.query_tree(top).ok()?.reply().ok()?.children.first()?;
    let k = conn.get_geometry(kid).ok()?.reply().ok()?;
    Some(((g.width, g.height), (k.width, k.height)))
}

/// The NIRUX audio editors' shared settings file (the plugins read
/// `$XDG_CONFIG_HOME`, as set by the test run).
fn write_cheeks(value: &str) {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".config")
        });
    let dir = base.join("nirux-audio");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), format!("cheeks = \"{value}\"\n")).unwrap();
}

/// Wood cheeks (nirux-audio 0.25) widen the plugin's window by two
/// cheeks; the host's window follows when the setting changes, in CLAP
/// (request_resize) and VST3 (resizeView), and the panel keeps its size.
#[test]
fn editors_follow_the_wood_cheeks_setting() {
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("skip: no DISPLAY (run on a private Xvfb)");
        return;
    }
    if std::env::var_os("XDG_CONFIG_HOME").is_none() {
        eprintln!("skip: XDG_CONFIG_HOME is not a test folder");
        return;
    }
    let Some(list) = subjects() else { return };
    let _one = EDITORS.lock().unwrap_or_else(|e| e.into_inner());
    for (name, f) in [("NIRUEQ", Format::Clap), ("NIRUTAPE", Format::Vst3)] {
        let d = list
            .iter()
            .find(|d| d.name == name && d.format == f)
            .unwrap();
        write_cheeks("walnut");
        let mut remote = Remote::spawn(d, 48000.0, 256).unwrap();
        remote.show_editor().unwrap();
        assert!(
            wait_until(|| editor_sizes(name).is_some()),
            "{name} {f:?} opened"
        );
        let mut wood = None;
        assert!(wait_until(|| {
            wood = editor_sizes(name);
            wood.is_some_and(|(t, k)| t == k && t.0 > 26)
        }));
        let (wt, _) = wood.unwrap();
        write_cheeks("off");
        let want = (wt.0 - 26, wt.1);
        let mut seen = None;
        let ok = wait_until(|| {
            seen = editor_sizes(name);
            seen.is_some_and(|(t, k)| t == want && k == want)
        });
        assert!(
            ok,
            "{name} {f:?}: without cheeks {want:?}, saw {seen:?} (with: {wt:?})"
        );
        write_cheeks("ebony");
        let ok = wait_until(|| {
            seen = editor_sizes(name);
            seen.is_some_and(|(t, k)| t == wt && k == wt)
        });
        assert!(ok, "{name} {f:?}: ebony back to {wt:?}, saw {seen:?}");
        remote.hide_editor();
        assert!(wait_until(|| top_windows_named(name).is_empty()), "closed");
        println!(
            "{name} {f:?}: {}x{} with cheeks, {}x{} without, the host followed both ways",
            wt.0, wt.1, want.0, want.1
        );
    }
    write_cheeks("walnut");
}

#[test]
fn editors_open_in_their_own_window() {
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("skip: no DISPLAY (run on a private Xvfb)");
        return;
    }
    let _one = EDITORS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(list) = subjects() else { return };
    let picks = [("NIRUEQ", Format::Clap), ("NIRUTAPE", Format::Vst3)];
    for (name, f) in picks {
        let d = list
            .iter()
            .find(|d| d.name == name && d.format == f)
            .unwrap();
        let mut remote = Remote::spawn(d, 48000.0, 256).unwrap();
        assert!(remote.has_gui());
        assert!(!remote.editor_open());
        remote.show_editor().unwrap();
        assert!(remote.editor_open());
        assert!(
            wait_until(|| top_windows_named(name).iter().any(|w| w.1 > 0)),
            "{name} {f:?}: a window titled {name} with the plugin's editor inside"
        );
        // Audio keeps flowing with the editor open.
        let mut l = [0.1f32; 256];
        let mut r = [0.1f32; 256];
        assert_ne!(remote.process(&mut l, &mut r), Processed::Dead);
        remote.hide_editor();
        assert!(!remote.editor_open());
        assert!(wait_until(|| top_windows_named(name).is_empty()), "closed");
        // Open again, close with the window manager's close button.
        remote.show_editor().unwrap();
        let w = top_windows_named(name);
        assert_eq!(w.len(), 1);
        close_by_window_manager(w[0].0);
        assert!(
            wait_until(|| !remote.editor_open()),
            "closed by the window manager"
        );
        assert!(wait_until(|| top_windows_named(name).is_empty()));
        remote.ping().unwrap();
        println!("{name} {f:?}: editor opened, closed, reopened, closed by the window manager");
    }
}
