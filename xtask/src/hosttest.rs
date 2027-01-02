//! A small test host: loads a built plugin library the way a DAW does and
//! exercises CLAP and VST3 (processing, parameters, state, the editor
//! embedded in an X11 window). Run it on a private Xvfb display.
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::gui::*;
use clap_sys::ext::params::*;
use clap_sys::ext::state::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::*;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use std::cell::RefCell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::time::Duration;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComWrapper, Interface};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};

fn check(ok: bool, what: &str) {
    if ok {
        println!("  ok   {what}");
    } else {
        println!("  FAIL {what}");
        std::process::exit(1);
    }
}

unsafe fn open_lib(path: &str) -> *mut c_void {
    let c = CString::new(path).unwrap();
    let h = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
    if h.is_null() {
        let e = CStr::from_ptr(libc::dlerror()).to_string_lossy();
        panic!("dlopen {path}: {e}");
    }
    h
}

unsafe fn sym(h: *mut c_void, name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    libc::dlsym(h, c.as_ptr())
}

/// A parent window on the X display, like a DAW's plugin window.
/// The wood cheek left of the panel at scale 1 (the default "walnut"
/// setting): clicks aim at the panel, which starts this far in.
const CHEEK: i32 = 13;

fn parent_window() -> Option<(x11rb::rust_connection::RustConnection, u32)> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let win = conn.generate_id().ok()?;
    conn.create_window(
        0,
        win,
        root,
        0,
        0,
        1200,
        800,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .ok()?;
    conn.map_window(win).ok()?;
    conn.flush().ok()?;
    Some((conn, win))
}

fn children(conn: &x11rb::rust_connection::RustConnection, win: u32) -> Vec<(u32, u16, u16)> {
    let Ok(tree) = conn.query_tree(win).map(|c| c.reply()) else {
        return Vec::new();
    };
    let Ok(tree) = tree else { return Vec::new() };
    tree.children
        .iter()
        .filter_map(|c| {
            let g = conn.get_geometry(*c).ok()?.reply().ok()?;
            Some((*c, g.width, g.height))
        })
        .collect()
}

fn sine(n: usize, freq: f32, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48000.0).sin())
        .collect()
}

// ------------------------------------------------------------------ CLAP

unsafe extern "C" fn host_ext(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}
unsafe extern "C" fn host_noop(_: *const clap_host) {}

struct Events(Vec<clap_event_param_value>, Vec<clap_event_note>);

unsafe extern "C" fn in_size(list: *const clap_input_events) -> u32 {
    let evs = &*((*list).ctx as *const Events);
    (evs.0.len() + evs.1.len()) as u32
}
unsafe extern "C" fn in_get(list: *const clap_input_events, i: u32) -> *const clap_event_header {
    let evs = &*((*list).ctx as *const Events);
    let i = i as usize;
    if i < evs.0.len() {
        &evs.0[i].header
    } else {
        &evs.1[i - evs.0.len()].header
    }
}

fn note(on: bool, key: i16, time: u32) -> clap_event_note {
    clap_event_note {
        header: clap_event_header {
            size: std::mem::size_of::<clap_event_note>() as u32,
            time,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: if on {
                CLAP_EVENT_NOTE_ON
            } else {
                CLAP_EVENT_NOTE_OFF
            },
            flags: 0,
        },
        note_id: -1,
        port_index: 0,
        channel: 0,
        key,
        velocity: 0.9,
    }
}
unsafe extern "C" fn out_push(_: *const clap_output_events, _: *const clap_event_header) -> bool {
    true
}

thread_local! {
    static STREAM: RefCell<(Vec<u8>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

unsafe extern "C" fn os_write(_: *const clap_ostream, buf: *const c_void, n: u64) -> i64 {
    let s = std::slice::from_raw_parts(buf as *const u8, n as usize);
    STREAM.with(|st| st.borrow_mut().0.extend_from_slice(s));
    n as i64
}
unsafe extern "C" fn is_read(_: *const clap_istream, buf: *mut c_void, n: u64) -> i64 {
    STREAM.with(|st| {
        let mut st = st.borrow_mut();
        // Seven bytes at a time, like a stingy host.
        let left = st.0.len() - st.1;
        let k = left.min(n as usize).min(7);
        std::ptr::copy_nonoverlapping(st.0.as_ptr().add(st.1), buf as *mut u8, k);
        st.1 += k;
        k as i64
    })
}

/// A parameter as the CLAP interface describes it.
#[derive(Clone, Debug)]
pub struct HostParam {
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub stepped: bool,
}

impl HostParam {
    fn at(&self, n: f64) -> f64 {
        self.min + (self.max - self.min) * n
    }
    fn steps(&self) -> i32 {
        if self.stepped {
            (self.max - self.min).round() as i32
        } else {
            0
        }
    }
}

/// The first continuous parameter: the one the tests automate.
fn float_param(params: &[HostParam]) -> u32 {
    params.iter().position(|p| !p.stepped).unwrap_or(0) as u32
}

/// Test the CLAP build; returns its parameters for the other formats.
pub fn clap(path: &str, gui: bool, slug: &str) -> Vec<HostParam> {
    let mut table = Vec::new();
    println!("CLAP {path}");
    unsafe {
        let lib = open_lib(path);
        let entry = sym(lib, "clap_entry") as *const clap_plugin_entry;
        check(!entry.is_null(), "clap_entry exported");
        let cpath = CString::new(path).unwrap();
        check(((*entry).init.unwrap())(cpath.as_ptr()), "entry init");
        let factory = ((*entry).get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr())
            as *const clap_plugin_factory;
        check(!factory.is_null(), "plugin factory");
        check(
            ((*factory).get_plugin_count.unwrap())(factory) == 1,
            "one plugin",
        );
        let desc = ((*factory).get_plugin_descriptor.unwrap())(factory, 0);
        let id = CStr::from_ptr((*desc).id);
        println!(
            "       {} {}",
            id.to_string_lossy(),
            CStr::from_ptr((*desc).version).to_string_lossy()
        );
        let host = clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"hosttest".as_ptr(),
            vendor: c"NIRUX".as_ptr(),
            url: c"".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(host_ext),
            request_restart: Some(host_noop),
            request_process: Some(host_noop),
            request_callback: Some(host_noop),
        };
        let make = || {
            let p = ((*factory).create_plugin.unwrap())(factory, &host, (*desc).id);
            assert!(!p.is_null());
            assert!(((*p).init.unwrap())(p));
            p
        };
        let p: *const clap_plugin = make();
        let params =
            ((*p).get_extension.unwrap())(p, CLAP_EXT_PARAMS.as_ptr()) as *const clap_plugin_params;
        check(!params.is_null(), "params extension");
        let count = ((*params).count.unwrap())(p);
        check(count > 0, &format!("{count} parameters"));
        for k in 0..count {
            let mut info: clap_param_info = std::mem::zeroed();
            ((*params).get_info.unwrap())(p, k, &mut info);
            table.push(HostParam {
                min: info.min_value,
                max: info.max_value,
                default: info.default_value,
                stepped: info.flags & CLAP_PARAM_IS_STEPPED != 0,
            });
        }
        let fp = float_param(&table);
        let target = table[fp as usize].at(0.8);
        // Instruments take notes; some plugins have extra outputs.
        let np = ((*p).get_extension.unwrap())(
            p,
            clap_sys::ext::note_ports::CLAP_EXT_NOTE_PORTS.as_ptr(),
        ) as *const clap_sys::ext::note_ports::clap_plugin_note_ports;
        let instrument = !np.is_null() && ((*np).count.unwrap())(p, true) > 0;
        let ap = ((*p).get_extension.unwrap())(
            p,
            clap_sys::ext::audio_ports::CLAP_EXT_AUDIO_PORTS.as_ptr(),
        ) as *const clap_sys::ext::audio_ports::clap_plugin_audio_ports;
        let n_outs = ((*ap).count.unwrap())(p, false) as usize;
        let n_ins = ((*ap).count.unwrap())(p, true) as usize;
        if instrument {
            // A sampler that records has the track's audio as its input.
            check(
                n_ins <= 1,
                "an instrument with a note input and at most a track input",
            );
            if n_ins == 1 {
                println!("       a track input (recording)");
            }
        }
        if n_outs > 1 {
            println!("       {} extra stereo outputs", n_outs - 1);
        }
        check(((*p).activate.unwrap())(p, 48000.0, 1, 1024), "activate");
        check(((*p).start_processing.unwrap())(p), "start processing");
        // Process two seconds with a parameter change in the middle.
        let n = 512;
        let mut in_l = sine(n, 220.0, 0.3);
        let mut in_r = in_l.clone();
        let mut out_l = vec![0.0f32; n];
        let mut out_r = vec![0.0f32; n];
        let mut ip = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut op = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        // Every input port (main and sidechain) gets the same test signal.
        let inbs: Vec<clap_sys::audio_buffer::clap_audio_buffer> = (0..n_ins.max(1))
            .map(|_| clap_sys::audio_buffer::clap_audio_buffer {
                data32: ip.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: 2,
                latency: 0,
                constant_mask: 0,
            })
            .collect();
        let inb = inbs.as_ptr();
        if n_ins > 1 {
            println!("       a sidechain input");
        }
        let mut aux_store: Vec<Vec<f32>> = (0..(n_outs.saturating_sub(1)) * 2)
            .map(|_| vec![0.0f32; n])
            .collect();
        let mut aux_ptrs: Vec<*mut f32> = aux_store.iter_mut().map(|v| v.as_mut_ptr()).collect();
        let mut outbs: Vec<clap_sys::audio_buffer::clap_audio_buffer> =
            vec![clap_sys::audio_buffer::clap_audio_buffer {
                data32: op.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: 2,
                latency: 0,
                constant_mask: 0,
            }];
        for k in 0..n_outs.saturating_sub(1) {
            outbs.push(clap_sys::audio_buffer::clap_audio_buffer {
                data32: aux_ptrs.as_mut_ptr().add(k * 2),
                data64: std::ptr::null_mut(),
                channel_count: 2,
                latency: 0,
                constant_mask: 0,
            });
        }
        let outb = outbs.as_mut_ptr();
        let mut finite = true;
        let mut energy = 0.0f64;
        // An instrument that makes its sounds on a thread of its own the
        // first time (NIRUDDS renders its voices into a cache) may be
        // silent at first in a fresh home: play the run again, up to 20 s.
        let passes = if slug == "nirudds" { 80 } else { 1 };
        for block in (0..190 * passes).map(|b| b % 190) {
            if block == 0 && energy > 1.0 {
                break;
            }
            if block == 0 && passes > 1 {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            let notes = if !instrument {
                Vec::new()
            } else if block % 24 == 1 {
                vec![note(true, 36, 5), note(true, 48, 9), note(true, 60, 11)]
            } else if block % 24 == 20 {
                vec![note(false, 36, 3), note(false, 48, 3), note(false, 60, 3)]
            } else {
                Vec::new()
            };
            let evs = Events(
                if block == 90 {
                    vec![clap_event_param_value {
                        header: clap_event_header {
                            size: std::mem::size_of::<clap_event_param_value>() as u32,
                            time: 100,
                            space_id: CLAP_CORE_EVENT_SPACE_ID,
                            type_: CLAP_EVENT_PARAM_VALUE,
                            flags: 0,
                        },
                        param_id: fp,
                        cookie: std::ptr::null_mut(),
                        note_id: -1,
                        port_index: -1,
                        channel: -1,
                        key: -1,
                        value: target,
                    }]
                } else {
                    Vec::new()
                },
                notes,
            );
            let input = clap_input_events {
                ctx: &evs as *const Events as *mut c_void,
                size: Some(in_size),
                get: Some(in_get),
            };
            let output = clap_output_events {
                ctx: std::ptr::null_mut(),
                try_push: Some(out_push),
            };
            let pr = clap_process {
                steady_time: (block * n) as i64,
                frames_count: n as u32,
                transport: std::ptr::null(),
                audio_inputs: inb,
                audio_outputs: outb,
                audio_inputs_count: n_ins as u32,
                audio_outputs_count: n_outs as u32,
                in_events: &input,
                out_events: &output,
            };
            ((*p).process.unwrap())(p, &pr);
            finite &= aux_store.iter().flatten().all(|v| v.is_finite());
            finite &= out_l
                .iter()
                .chain(&out_r)
                .all(|v| v.is_finite() && v.abs() < 4.0);
            energy += out_l.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
        }
        check(finite, "output is finite and bounded");
        check(energy > 1.0, "output has sound");
        let mut drive = 0.0;
        ((*params).get_value.unwrap())(p, fp, &mut drive);
        check(
            (drive - target).abs() < 1e-3,
            "a parameter event took effect",
        );
        // State round trip into a second instance.
        let state =
            ((*p).get_extension.unwrap())(p, CLAP_EXT_STATE.as_ptr()) as *const clap_plugin_state;
        STREAM.with(|s| *s.borrow_mut() = (Vec::new(), 0));
        let os = clap_ostream {
            ctx: std::ptr::null_mut(),
            write: Some(os_write),
        };
        check(((*state).save.unwrap())(p, &os), "state save");
        let q = make();
        let state_q =
            ((*q).get_extension.unwrap())(q, CLAP_EXT_STATE.as_ptr()) as *const clap_plugin_state;
        let is = clap_istream {
            ctx: std::ptr::null_mut(),
            read: Some(is_read),
        };
        check(
            ((*state_q).load.unwrap())(q, &is),
            "state load in a new instance",
        );
        let mut same = true;
        for i in 0..count {
            let (mut a, mut b) = (0.0, 0.0);
            ((*params).get_value.unwrap())(p, i, &mut a);
            ((*params).get_value.unwrap())(q, i, &mut b);
            same &= (a - b).abs() < 1e-3;
        }
        check(same, "every parameter survived the state round trip");
        if gui {
            // While the editor is open, keep playing in real time so the
            // meters and reels move (HOSTTEST_HOLD measures what it costs).
            let empty = Events(Vec::new(), Vec::new());
            let input = clap_input_events {
                ctx: &empty as *const Events as *mut c_void,
                size: Some(in_size),
                get: Some(in_get),
            };
            let output = clap_output_events {
                ctx: std::ptr::null_mut(),
                try_push: Some(out_push),
            };
            let mut play = || {
                let pr = clap_process {
                    steady_time: -1,
                    frames_count: n as u32,
                    transport: std::ptr::null(),
                    audio_inputs: inb,
                    audio_outputs: outb,
                    audio_inputs_count: n_ins as u32,
                    audio_outputs_count: n_outs as u32,
                    in_events: &input,
                    out_events: &output,
                };
                ((*p).process.unwrap())(p, &pr);
            };
            clap_gui(p, &mut play, slug);
        }
        ((*p).stop_processing.unwrap())(p);
        ((*p).deactivate.unwrap())(p);
        ((*p).destroy.unwrap())(p);
        ((*q).destroy.unwrap())(q);
        ((*entry).deinit.unwrap())();
    }
    table
}

/// A short 16-bit mono WAV of a decaying tone.
fn test_wav(path: &std::path::Path, freq: f32) {
    let rate = 44100u32;
    let n = 4410usize;
    let mut d = Vec::with_capacity(44 + n * 2);
    d.extend_from_slice(b"RIFF");
    d.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
    d.extend_from_slice(b"WAVEfmt ");
    d.extend_from_slice(&16u32.to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&rate.to_le_bytes());
    d.extend_from_slice(&(rate * 2).to_le_bytes());
    d.extend_from_slice(&2u16.to_le_bytes());
    d.extend_from_slice(&16u16.to_le_bytes());
    d.extend_from_slice(b"data");
    d.extend_from_slice(&(n as u32 * 2).to_le_bytes());
    for i in 0..n {
        let t = i as f32 / rate as f32;
        let v = (std::f32::consts::TAU * freq * t).sin() * (-t * 20.0).exp() * 0.5;
        d.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, d).expect("test wav");
}

/// The plugin's saved state as text (to find a loaded file's path).
unsafe fn saved_state(p: *const clap_plugin) -> String {
    let state =
        ((*p).get_extension.unwrap())(p, CLAP_EXT_STATE.as_ptr()) as *const clap_plugin_state;
    STREAM.with(|s| *s.borrow_mut() = (Vec::new(), 0));
    let os = clap_ostream {
        ctx: std::ptr::null_mut(),
        write: Some(os_write),
    };
    ((*state).save.unwrap())(p, &os);
    STREAM.with(|s| String::from_utf8_lossy(&s.borrow().0).into_owned())
}

/// NIRUSAMPLE: open the file browser from the sample field, type a
/// folder's path, find a file by typing and load it with Enter; open it
/// again and load another file with two clicks. The editor is 980 x 594
/// at 100 %; the browser's list starts at y 150 (rows of 20 px).
unsafe fn browse_and_load(p: *const clap_plugin, xdo: &dyn Fn(&str) -> bool) {
    let dir = std::env::temp_dir().join(format!("hosttest-browser-{}", std::process::id()));
    let box_one = dir.join("Test Group/Box One");
    std::fs::create_dir_all(&box_one).expect("test folder");
    test_wav(&box_one.join("Kick A.wav"), 60.0);
    test_wav(&box_one.join("Snare B.wav"), 200.0);
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    // The sample field.
    xdo(&format!("mousemove {} 124 click 1", 166 + CHEEK));
    wait(400);
    // Ctrl+L, clear, type the folder, Enter.
    xdo("key ctrl+l");
    wait(80);
    xdo("key Escape");
    wait(80);
    let typed = std::process::Command::new("xdotool")
        .args(["type", "--delay", "8", &box_one.to_string_lossy()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    check(typed, "typed a folder into the browser");
    wait(100);
    xdo("key Return");
    wait(300);
    // Type-ahead to the snare, Enter loads it where it is.
    xdo("type sn");
    wait(200);
    xdo("key Return");
    wait(400);
    let snare = box_one.join("Snare B.wav");
    check(
        saved_state(p).contains(&*snare.to_string_lossy()),
        "the browser loaded a file by keyboard (path, type-ahead, Enter)",
    );
    // Open again: the same folder; the first row is Kick A.wav. One
    // click plays it, a second loads it.
    xdo(&format!("mousemove {} 124 click 1", 166 + CHEEK));
    wait(400);
    xdo(&format!("mousemove {} 160 click 1", 300 + CHEEK));
    wait(250);
    xdo("click 1");
    wait(400);
    let kick = box_one.join("Kick A.wav");
    check(
        saved_state(p).contains(&*kick.to_string_lossy()),
        "the browser loaded a file with two clicks, in the folder used last",
    );
    let _ = std::fs::remove_dir_all(&dir);
}

unsafe fn clap_gui(p: *const clap_plugin, play: &mut dyn FnMut(), slug: &str) {
    let gui = ((*p).get_extension.unwrap())(p, CLAP_EXT_GUI.as_ptr()) as *const clap_plugin_gui;
    check(!gui.is_null(), "gui extension");
    check(
        ((*gui).is_api_supported.unwrap())(p, CLAP_WINDOW_API_X11.as_ptr(), false),
        "X11 embedding supported",
    );
    check(
        ((*gui).create.unwrap())(p, CLAP_WINDOW_API_X11.as_ptr(), false),
        "gui create",
    );
    let (mut w, mut h) = (0u32, 0u32);
    check(
        ((*gui).get_size.unwrap())(p, &mut w, &mut h) && w > 100 && h > 100,
        &format!("editor size {w}x{h}"),
    );
    let Some((conn, parent)) = parent_window() else {
        println!("  skip editor: no X display");
        return;
    };
    let window = clap_window {
        api: CLAP_WINDOW_API_X11.as_ptr(),
        specific: clap_window_handle {
            x11: parent as std::ffi::c_ulong,
        },
    };
    let t = std::time::Instant::now();
    check(
        ((*gui).set_parent.unwrap())(p, &window),
        "editor opened in the parent window",
    );
    check(((*gui).show.unwrap())(p), "show");
    std::thread::sleep(Duration::from_millis(700));
    let kids = children(&conn, parent);
    check(
        kids.iter().any(|k| k.1 as u32 == w && k.2 as u32 == h),
        &format!(
            "the editor window is a {w}x{h} child ({} ms)",
            t.elapsed().as_millis()
        ),
    );
    // Drive the editor like a person: drag the DRIVE knob up, click HOT.
    let params =
        ((*p).get_extension.unwrap())(p, CLAP_EXT_PARAMS.as_ptr()) as *const clap_plugin_params;
    let get = |id: u32| {
        let mut v = 0.0;
        ((*params).get_value.unwrap())(p, id, &mut v);
        v
    };
    let xdo = |args: &str| {
        std::process::Command::new("xdotool")
            .args(args.split_whitespace())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if slug == "nirusample" && xdo("version") {
        browse_and_load(p, &xdo);
    } else if slug == "nirutape" && xdo("version") {
        let before = get(1);
        xdo(&format!("mousemove {} 290 mousedown 1", 206 + CHEEK));
        std::thread::sleep(Duration::from_millis(80));
        for k in 1..=6 {
            xdo(&format!("mousemove {} {}", 206 + CHEEK, 290 - k * 10));
            std::thread::sleep(Duration::from_millis(40));
        }
        xdo("mouseup 1");
        std::thread::sleep(Duration::from_millis(150));
        let after = get(1);
        check(
            after > before + 10.0,
            &format!("dragging DRIVE up raised it ({before:.0} -> {after:.0} %)"),
        );
        xdo(&format!("mousemove {} 433 click 1", 129 + CHEEK));
        std::thread::sleep(Duration::from_millis(150));
        check(get(4) == 1.0, "clicking HOT chose the Hot tape");
        xdo(&format!(
            "mousemove {} 290 click --repeat 2 --delay 80 1",
            206 + CHEEK
        ));
        std::thread::sleep(Duration::from_millis(200));
        check(
            (get(1) - 35.0).abs() < 1e-3,
            "a double click reset DRIVE to its default",
        );
    } else {
        println!("  skip interaction (none for this plugin, or no xdotool)");
    }
    if let Some(secs) = std::env::var("HOSTTEST_HOLD")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        println!("  hold the editor open for {secs} s, playing");
        let start = std::time::Instant::now();
        let block = Duration::from_micros(512 * 1_000_000 / 48000);
        let mut next = start;
        while start.elapsed() < Duration::from_secs(secs) {
            play();
            next += block;
            if let Some(d) = next.checked_duration_since(std::time::Instant::now()) {
                std::thread::sleep(d);
            }
        }
    }
    ((*gui).destroy.unwrap())(p);
    std::thread::sleep(Duration::from_millis(150));
    check(
        children(&conn, parent).is_empty(),
        "the editor closed and removed its window",
    );
}

// ------------------------------------------------------------------ VST3

struct Stream {
    data: RefCell<Vec<u8>>,
    pos: std::cell::Cell<usize>,
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buf: *mut c_void, n: int32, read: *mut int32) -> tresult {
        let d = self.data.borrow();
        let k = (d.len() - self.pos.get()).min(n.max(0) as usize).min(11);
        std::ptr::copy_nonoverlapping(d.as_ptr().add(self.pos.get()), buf as *mut u8, k);
        self.pos.set(self.pos.get() + k);
        if !read.is_null() {
            *read = k as int32;
        }
        kResultOk
    }
    unsafe fn write(&self, buf: *mut c_void, n: int32, written: *mut int32) -> tresult {
        self.data
            .borrow_mut()
            .extend_from_slice(std::slice::from_raw_parts(
                buf as *const u8,
                n.max(0) as usize,
            ));
        if !written.is_null() {
            *written = n;
        }
        kResultOk
    }
    unsafe fn seek(&self, pos: int64, _mode: int32, result: *mut int64) -> tresult {
        self.pos.set(pos.max(0) as usize);
        if !result.is_null() {
            *result = pos;
        }
        kResultOk
    }
    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        *pos = self.pos.get() as int64;
        kResultOk
    }
}

/// Notes for an instrument: (on, key, sample offset).
struct NoteList(Vec<(bool, i16, i32)>);
impl Class for NoteList {
    type Interfaces = (IEventList,);
}
impl IEventListTrait for NoteList {
    unsafe fn getEventCount(&self) -> int32 {
        self.0.len() as int32
    }
    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        let Some(&(on, key, offset)) = self.0.get(index as usize) else {
            return kInvalidArgument;
        };
        let ev = &mut *e;
        *ev = std::mem::zeroed();
        ev.busIndex = 0;
        ev.sampleOffset = offset;
        if on {
            ev.r#type = Event_::EventTypes_::kNoteOnEvent as u16;
            ev.__field0.noteOn = NoteOnEvent {
                channel: 0,
                pitch: key,
                tuning: 0.0,
                velocity: 0.9,
                length: 0,
                noteId: -1,
            };
        } else {
            ev.r#type = Event_::EventTypes_::kNoteOffEvent as u16;
            ev.__field0.noteOff = NoteOffEvent {
                channel: 0,
                pitch: key,
                velocity: 0.0,
                noteId: -1,
                tuning: 0.0,
            };
        }
        kResultOk
    }
    unsafe fn addEvent(&self, _e: *mut Event) -> tresult {
        kResultFalse
    }
}

struct Changes(Vec<(u32, int32, f64)>);
impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}
struct Queue(u32, int32, f64);
impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}
impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.0
    }
    unsafe fn getPointCount(&self) -> int32 {
        1
    }
    unsafe fn getPoint(&self, _i: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        *offset = self.1;
        *value = self.2;
        kResultOk
    }
    unsafe fn addPoint(&self, _o: int32, _v: ParamValue, _i: *mut int32) -> tresult {
        kResultFalse
    }
}
thread_local! {
    static QUEUES: RefCell<Vec<ComWrapper<Queue>>> = const { RefCell::new(Vec::new()) };
}
impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        self.0.len() as int32
    }
    unsafe fn getParameterData(&self, i: int32) -> *mut IParamValueQueue {
        let (id, o, v) = self.0[i as usize];
        let q = ComWrapper::new(Queue(id, o, v));
        let ptr = q.as_com_ref::<IParamValueQueue>().unwrap().as_ptr();
        QUEUES.with(|qs| qs.borrow_mut().push(q));
        ptr
    }
    unsafe fn addParameterData(
        &self,
        _id: *const ParamID,
        _i: *mut int32,
    ) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

pub fn vst3(path: &str, gui: bool, params_table: &[HostParam]) {
    let fp = float_param(params_table);
    println!("VST3 {path}");
    unsafe {
        let lib = open_lib(path);
        let entry = sym(lib, "ModuleEntry");
        check(!entry.is_null(), "ModuleEntry exported");
        let f: extern "system" fn(*mut c_void) -> bool = std::mem::transmute(entry);
        check(f(lib), "ModuleEntry");
        let get = sym(lib, "GetPluginFactory");
        let get: extern "system" fn() -> *mut IPluginFactory = std::mem::transmute(get);
        let factory = ComPtr::from_raw(get()).expect("factory");
        let mut info: PClassInfo = std::mem::zeroed();
        check(
            factory.countClasses() == 1 && factory.getClassInfo(0, &mut info) == kResultOk,
            "one audio module class",
        );
        let f2 = factory.cast::<IPluginFactory2>();
        check(f2.is_some(), "IPluginFactory2");
        let mut info2: PClassInfo2 = std::mem::zeroed();
        f2.unwrap().getClassInfo2(0, &mut info2);
        println!(
            "       {} [{}]",
            CStr::from_ptr(info2.name.as_ptr()).to_string_lossy(),
            CStr::from_ptr(info2.subCategories.as_ptr()).to_string_lossy()
        );
        let make = || -> ComPtr<IComponent> {
            let mut obj: *mut c_void = std::ptr::null_mut();
            let r = factory.createInstance(
                info.cid.as_ptr(),
                IComponent::IID.as_ptr() as FIDString,
                &mut obj,
            );
            assert_eq!(r, kResultOk);
            let c = ComPtr::from_raw(obj as *mut IComponent).unwrap();
            assert_eq!(c.initialize(std::ptr::null_mut()), kResultOk);
            c
        };
        let comp = make();
        let proc_ = comp.cast::<IAudioProcessor>();
        check(proc_.is_some(), "IAudioProcessor");
        let proc_ = proc_.unwrap();
        let ctrl = comp.cast::<IEditController>();
        check(
            ctrl.is_some(),
            "IEditController on the component (single component)",
        );
        let ctrl = ctrl.unwrap();
        let count = ctrl.getParameterCount();
        check(count > 0, &format!("{count} parameters"));
        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            maxSamplesPerBlock: 512,
            sampleRate: 48000.0,
        };
        check(
            proc_.setupProcessing(&mut setup) == kResultOk,
            "setupProcessing",
        );
        let mut st = SpeakerArr::kStereo;
        let mut st2 = SpeakerArr::kStereo;
        let instrument = comp.getBusCount(
            MediaTypes_::kEvent as MediaType,
            BusDirections_::kInput as BusDirection,
        ) > 0;
        let n_ins = comp.getBusCount(
            MediaTypes_::kAudio as MediaType,
            BusDirections_::kInput as BusDirection,
        );
        let n_outs = comp.getBusCount(
            MediaTypes_::kAudio as MediaType,
            BusDirections_::kOutput as BusDirection,
        );
        let _ = (&mut st, &mut st2);
        let mut ins_arr = vec![SpeakerArr::kStereo; n_ins as usize];
        let mut outs_arr = vec![SpeakerArr::kStereo; n_outs as usize];
        check(
            proc_.setBusArrangements(ins_arr.as_mut_ptr(), n_ins, outs_arr.as_mut_ptr(), n_outs)
                == kResultTrue,
            &format!(
                "{n_ins} stereo input and {n_outs} stereo output buses{}",
                if instrument { ", a note input" } else { "" }
            ),
        );
        check(comp.setActive(1) == kResultOk, "setActive");
        proc_.setProcessing(1);
        let n = 512usize;
        let mut in_l = sine(n, 220.0, 0.3);
        let mut in_r = in_l.clone();
        let mut out_l = vec![0.0f32; n];
        let mut out_r = vec![0.0f32; n];
        let mut ip = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut op = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        let mut inbs: Vec<AudioBusBuffers> =
            (0..n_ins.max(1)).map(|_| std::mem::zeroed()).collect();
        for b in inbs.iter_mut() {
            b.numChannels = 2;
            b.__field0.channelBuffers32 = ip.as_mut_ptr();
        }
        let mut aux_store: Vec<Vec<f32>> = (0..(n_outs.max(1) as usize - 1) * 2)
            .map(|_| vec![0.0f32; n])
            .collect();
        let mut aux_ptrs: Vec<*mut f32> = aux_store.iter_mut().map(|v| v.as_mut_ptr()).collect();
        let mut outbs: Vec<AudioBusBuffers> =
            (0..n_outs.max(1)).map(|_| std::mem::zeroed()).collect();
        outbs[0].numChannels = 2;
        outbs[0].__field0.channelBuffers32 = op.as_mut_ptr();
        for (k, b) in outbs.iter_mut().enumerate().skip(1) {
            b.numChannels = 2;
            b.__field0.channelBuffers32 = aux_ptrs.as_mut_ptr().add((k - 1) * 2);
        }
        let mut finite = true;
        let mut energy = 0.0f64;
        let drive_norm = 0.8; // 80 % of 0..100
        for block in 0..190 {
            let changes = ComWrapper::new(Changes(if block == 90 {
                vec![(fp, 100, drive_norm)]
            } else {
                Vec::new()
            }));
            let cp = changes.as_com_ref::<IParameterChanges>().unwrap().as_ptr();
            let note_list = ComWrapper::new(NoteList(if !instrument {
                Vec::new()
            } else if block % 24 == 1 {
                vec![(true, 36, 5), (true, 48, 9), (true, 60, 11)]
            } else if block % 24 == 20 {
                vec![(false, 36, 3), (false, 48, 3), (false, 60, 3)]
            } else {
                Vec::new()
            }));
            let ep = note_list.as_com_ref::<IEventList>().unwrap().as_ptr();
            let mut data = ProcessData {
                processMode: ProcessModes_::kRealtime as int32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
                numSamples: n as int32,
                numInputs: n_ins,
                numOutputs: n_outs,
                inputs: inbs.as_mut_ptr(),
                outputs: outbs.as_mut_ptr(),
                inputParameterChanges: cp,
                outputParameterChanges: std::ptr::null_mut(),
                inputEvents: if instrument { ep } else { std::ptr::null_mut() },
                outputEvents: std::ptr::null_mut(),
                processContext: std::ptr::null_mut(),
            };
            proc_.process(&mut data);
            finite &= out_l
                .iter()
                .chain(&out_r)
                .all(|v| v.is_finite() && v.abs() < 4.0);
            energy += out_l.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
        }
        check(finite, "output is finite and bounded");
        check(energy > 1.0, "output has sound");
        check(
            (ctrl.getParamNormalized(fp) - drive_norm).abs() < 1e-3,
            "a parameter change took effect",
        );
        if instrument {
            // MIDI controllers reach a VST3 instrument as hidden parameters
            // the host finds through IMidiMapping.
            let mm = comp.cast::<IMidiMapping>();
            check(mm.is_some(), "IMidiMapping");
            let mm = mm.unwrap();
            let mut wheel: ParamID = 0;
            let mut bend: ParamID = 0;
            check(
                mm.getMidiControllerAssignment(0, 0, 1, &mut wheel) == kResultTrue
                    && mm.getMidiControllerAssignment(0, 0, 129, &mut bend) == kResultTrue
                    && wheel != bend
                    && wheel as usize >= params_table.len(),
                "the mod wheel and pitch bend are mapped",
            );
            let mut info: ParameterInfo = std::mem::zeroed();
            let hidden = ParameterInfo_::ParameterFlags_::kIsHidden;
            let listed = (0..count).any(|i| {
                ctrl.getParameterInfo(i, &mut info) == kResultOk
                    && info.id == bend
                    && info.flags & hidden != 0
            });
            check(listed, "the controller parameters are listed, hidden");
            // A held note with pitch bend up sounds different from one
            // without.
            let mut render = |bend_value: Option<f64>| -> Vec<f32> {
                let c = make();
                let p = c.cast::<IAudioProcessor>().unwrap();
                p.setupProcessing(&mut setup);
                p.setBusArrangements(ins_arr.as_mut_ptr(), n_ins, outs_arr.as_mut_ptr(), n_outs);
                c.setActive(1);
                p.setProcessing(1);
                let mut out = Vec::new();
                for block in 0..40 {
                    let changes = ComWrapper::new(Changes(match bend_value {
                        Some(v) if block == 0 => vec![(bend, 0, v)],
                        _ => Vec::new(),
                    }));
                    let cp = changes.as_com_ref::<IParameterChanges>().unwrap().as_ptr();
                    let notes = ComWrapper::new(NoteList(if block == 0 {
                        vec![(true, 57, 0)]
                    } else {
                        Vec::new()
                    }));
                    let ep = notes.as_com_ref::<IEventList>().unwrap().as_ptr();
                    let mut data = ProcessData {
                        processMode: ProcessModes_::kRealtime as int32,
                        symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
                        numSamples: n as int32,
                        numInputs: n_ins,
                        numOutputs: n_outs,
                        inputs: inbs.as_mut_ptr(),
                        outputs: outbs.as_mut_ptr(),
                        inputParameterChanges: cp,
                        outputParameterChanges: std::ptr::null_mut(),
                        inputEvents: ep,
                        outputEvents: std::ptr::null_mut(),
                        processContext: std::ptr::null_mut(),
                    };
                    p.process(&mut data);
                    out.extend_from_slice(&out_l);
                }
                c.setActive(0);
                out
            };
            let plain = render(None);
            let centre = render(Some(0.5));
            let bent = render(Some(1.0));
            let diff = |a: &[f32], b: &[f32]| {
                a.iter()
                    .zip(b)
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0f32, f32::max)
            };
            let level = plain.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            // Instruments that ignore bend (drums) only have to stay the same.
            if level > 1e-3 && diff(&plain, &bent) > 1e-3 {
                check(
                    diff(&plain, &centre) < 1e-6,
                    "pitch bend in the centre changes nothing",
                );
                println!("  ok   pitch bend reaches the sound");
            } else {
                println!("  --   pitch bend does not change this instrument's sound");
            }
        }
        let stream = ComWrapper::new(Stream {
            data: RefCell::new(Vec::new()),
            pos: std::cell::Cell::new(0),
        });
        let sp = stream.as_com_ref::<IBStream>().unwrap().as_ptr();
        check(comp.getState(sp) == kResultOk, "getState");
        let comp2 = make();
        let ctrl2 = comp2.cast::<IEditController>().unwrap();
        check(
            comp2.setState(sp) == kResultOk,
            "setState in a new instance",
        );
        let same = (0..count as u32)
            .all(|i| (ctrl.getParamNormalized(i) - ctrl2.getParamNormalized(i)).abs() < 1e-4);
        check(same, "every parameter survived the state round trip");
        let mut pinfo: ParameterInfo = std::mem::zeroed();
        check(
            match params_table.iter().position(|p| p.stepped) {
                Some(i) => {
                    ctrl.getParameterInfo(i as i32, &mut pinfo) == kResultOk
                        && pinfo.stepCount == params_table[i].steps()
                }
                None => true,
            },
            "a choice parameter has steps",
        );
        if gui {
            let view = ctrl.createView(c"editor".as_ptr());
            check(!view.is_null(), "createView(editor)");
            let view = ComPtr::from_raw(view).unwrap();
            check(
                view.isPlatformTypeSupported(kPlatformTypeX11EmbedWindowID) == kResultTrue,
                "X11 embedding supported",
            );
            let mut rect: ViewRect = std::mem::zeroed();
            view.getSize(&mut rect);
            let (w, h) = (
                (rect.right - rect.left) as u16,
                (rect.bottom - rect.top) as u16,
            );
            if let Some((conn, parent)) = parent_window() {
                check(
                    view.attached(
                        parent as usize as *mut c_void,
                        kPlatformTypeX11EmbedWindowID,
                    ) == kResultOk,
                    "attached",
                );
                std::thread::sleep(Duration::from_millis(700));
                check(
                    children(&conn, parent).iter().any(|k| k.1 == w && k.2 == h),
                    &format!("the editor window is a {w}x{h} child"),
                );
                check(view.removed() == kResultOk, "removed");
                std::thread::sleep(Duration::from_millis(150));
                check(
                    children(&conn, parent).is_empty(),
                    "the editor closed and removed its window",
                );
            }
        }
        proc_.setProcessing(0);
        comp.setActive(0);
        comp.terminate();
        comp2.terminate();
        QUEUES.with(|q| q.borrow_mut().clear());
    }
}

// ------------------------------------------------------------------- LV2

use niruaudio::wrap::lv2::{LV2Descriptor, LV2Feature, LV2UIDescriptor};

thread_local! {
    static WRITES: RefCell<Vec<(u32, f32)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn ui_write(
    _: *mut c_void,
    port: u32,
    size: u32,
    format: u32,
    buf: *const c_void,
) {
    if size == 4 && format == 0 {
        WRITES.with(|w| w.borrow_mut().push((port, *(buf as *const f32))));
    }
}

/// `so` is the bundle's library; the plugin and UI descriptors are tested.
pub fn lv2(so: &str, gui: bool, params_table: &[HostParam]) {
    let params = params_table.len();
    let fp = float_param(params_table) as usize;
    println!("LV2 {so}");
    unsafe {
        let lib = open_lib(so);
        let d: extern "C" fn(u32) -> *const c_void =
            std::mem::transmute(sym(lib, "lv2_descriptor"));
        let desc = d(0) as *const LV2Descriptor;
        check(!desc.is_null() && d(1).is_null(), "one plugin descriptor");
        let h = ((*desc).instantiate)(desc, 48000.0, c"".as_ptr(), std::ptr::null());
        check(!h.is_null(), "instantiate");
        let n = 256;
        let mut audio = [
            sine(n, 220.0, 0.3),
            sine(n, 220.0, 0.3),
            vec![0.0; n],
            vec![0.0; n],
        ];
        let mut controls: Vec<f32> = vec![0.0; params + 4];
        // Defaults as a host would set them from the Turtle file: use the
        // plugin's own table through the meter-free part.
        for (i, slot) in audio.iter_mut().enumerate() {
            ((*desc).connect_port)(h, i as u32, slot.as_mut_ptr() as *mut c_void);
        }
        for (k, c) in controls.iter_mut().enumerate() {
            ((*desc).connect_port)(h, (4 + k) as u32, c as *mut f32 as *mut c_void);
        }
        let defaults: Vec<f32> = params_table.iter().map(|p| p.default as f32).collect();
        controls[..params].copy_from_slice(&defaults);
        controls[fp] = params_table[fp].at(0.8) as f32;
        if let Some(a) = (*desc).activate {
            a(h);
        }
        let mut ok = true;
        for _ in 0..200 {
            ((*desc).run)(h, n as u32);
            ok &= audio[2]
                .iter()
                .chain(&audio[3])
                .all(|v| v.is_finite() && v.abs() < 4.0);
        }
        check(ok, "output is finite and bounded");
        check(audio[2].iter().any(|v| v.abs() > 0.01), "output has sound");
        check(controls[params] > 0.0, "the input meter port moves");
        ((*desc).cleanup)(h);
        if !gui {
            return;
        }
        let u: extern "C" fn(u32) -> *const c_void =
            std::mem::transmute(sym(lib, "lv2ui_descriptor"));
        let ud = u(0) as *const LV2UIDescriptor;
        check(!ud.is_null(), "UI descriptor");
        let Some((conn, parent)) = parent_window() else {
            println!("  skip editor: no X display");
            return;
        };
        let parent_f = LV2Feature {
            uri: c"http://lv2plug.in/ns/extensions/ui#parent".as_ptr(),
            data: parent as usize as *mut c_void,
        };
        let features = [&parent_f as *const LV2Feature, std::ptr::null()];
        let mut widget: *mut c_void = std::ptr::null_mut();
        let ui = ((*ud).instantiate)(
            ud,
            c"".as_ptr(),
            c"".as_ptr(),
            ui_write,
            std::ptr::null_mut(),
            &mut widget,
            features.as_ptr(),
        );
        check(
            !ui.is_null() && !widget.is_null(),
            "UI instantiated with a widget",
        );
        // The host sends the current values, then the UI is idle.
        if let Some(pe) = (*ud).port_event {
            for (k, v) in defaults.iter().enumerate() {
                pe(ui, (4 + k) as u32, 4, 0, v as *const f32 as *const c_void);
            }
        }
        let idle_ext = ((*ud).extension_data.unwrap())(
            c"http://lv2plug.in/ns/extensions/ui#idleInterface".as_ptr(),
        );
        check(!idle_ext.is_null(), "idle interface");
        let idle: extern "C" fn(*mut c_void) -> i32 =
            *(idle_ext as *const extern "C" fn(*mut c_void) -> i32);
        for _ in 0..20 {
            idle(ui);
            std::thread::sleep(Duration::from_millis(30));
        }
        let kids = children(&conn, parent);
        check(
            kids.iter().any(|k| k.0 as usize == widget as usize),
            "the UI window is a child of the parent",
        );
        ((*ud).cleanup)(ui);
        std::thread::sleep(Duration::from_millis(150));
        check(
            children(&conn, parent).is_empty(),
            "the UI closed and removed its window",
        );
    }
}
