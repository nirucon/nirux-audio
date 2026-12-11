//! Phase 2 (0.20.0) regression tests: the standalone app (single
//! instance, X errors, xruns, SETUP's device list, `--midi none`, the first
//! patch), one routing view in the app, tiny window tiles, knob drags at
//! every scale and the PULSE page's drawing cost.
use super::*;
use crate::tests::mouse::{display_rect, Driver, Shown, ACTED, ONE_AT_A_TIME, SHOWN};
use crate::ui;
use niruaudio::gui::editor::Widget;
use niruaudio::gui::Editor;
use niruaudio::plugin::{new_shared, Transport};
use std::sync::atomic::Ordering;

/// An editor of the plugin at `scale` with its own engine.
fn plugin_editor(scale: f32) -> (Editor, NiruDamb) {
    let shared = new_shared::<NiruDamb>();
    let mut p = NiruDamb::new(48000.0, 512, shared.clone());
    p.damb.standalone = false;
    let spec = niruaudio::plugin::editor_spec::<NiruDamb>();
    let mut ed = Editor::new(
        spec,
        NiruDamb::info(),
        &PARAMS,
        NiruDamb::factory_presets(),
        shared,
        scale,
    );
    ed.tick();
    (ed, p)
}

/// Item 17: what the PULSE page cost while PULSE played.
#[derive(Debug)]
struct PulseCost {
    frames: usize,
    /// Steps the playhead took.
    steps: usize,
    /// Times the whole page was drawn.
    whole: u64,
    /// Milliseconds a frame (all frames, and the frames with a new step).
    ms: f64,
    step_ms: f64,
    /// The part of the page's area uploaded a frame.
    uploaded: f64,
}

fn pulse_page_cost(frames: usize) -> PulseCost {
    let (mut ed, mut p) = plugin_editor(1.0);
    let shared = p.shared.clone();
    let v = crate::tests_fix::pulse_only();
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    crate::tests_fix::set_pattern(
        &p,
        0,
        "res=1/16 v1=7...7...7...7... v2=....7.......7... v4=7.7.7.7.7.7.7.7. v6=..5...5...5...5.",
    );
    shared.scope[crate::SCOPE_PAGE].set(crate::PAGE_PULSE as f32);
    crate::ui_pulse::set_edit_pattern(0);
    ed.tick();
    let page = display_rect(crate::ui_pulse::PULSE);
    let page_area = (page.w * page.h) as f64;
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    let mut beats = 0.0f64;
    let mut spent = std::time::Duration::ZERO;
    let mut step_spent = std::time::Duration::ZERO;
    let mut area = 0.0f64;
    let mut counted = 0;
    let mut steps = 0;
    let mut whole = 0;
    let mut last_k = -1.0;
    for f in 0..frames {
        // A 30 fps frame of audio (1600 samples) in blocks of 512 and 64.
        let mut left = 1600usize;
        while left > 0 {
            let n = left.min(if left >= 512 { 512 } else { 64 });
            let t = Transport {
                offline: false,
                playing: true,
                tempo: 120.0,
                beats: Some(beats),
                tsig: None,
                bar_start: None,
            };
            p.damb
                .process(&v, &t, &[], &mut l[..n], &mut r[..n], &mut []);
            beats += n as f64 / 48000.0 * 2.0;
            left -= n;
        }
        let drawn = crate::ui_pulse::DRAWN.load(Ordering::Relaxed);
        let t0 = std::time::Instant::now();
        let dirty = ed.tick();
        let dt = t0.elapsed();
        let k = shared.scope[crate::damb::scope::PULSE_K].get();
        // The first frames draw the page once.
        if f >= 10 {
            spent += dt;
            counted += 1;
            if k != last_k {
                steps += 1;
                step_spent += dt;
            }
            whole += crate::ui_pulse::DRAWN.load(Ordering::Relaxed) - drawn;
            area += dirty.iter().map(|d| d.2 as f64 * d.3 as f64).sum::<f64>();
        }
        last_k = k;
    }
    assert!(
        shared.scope[crate::damb::scope::PULSE_RUN].get() > 0.5,
        "PULSE plays"
    );
    PulseCost {
        frames: counted,
        steps,
        whole,
        ms: spent.as_secs_f64() * 1000.0 / counted as f64,
        step_ms: step_spent.as_secs_f64() * 1000.0 / steps.max(1) as f64,
        uploaded: area / counted as f64 / page_area,
    }
}

/// Item 17: while PULSE played, its page drew itself whole on every step
/// (the playhead and the voices' flashing names were in its look). Now
/// they are an overlay: only their strips are drawn again.
#[test]
fn the_pulse_page_redraws_only_what_moves_while_playing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(false, Ordering::Release);
    let c = pulse_page_cost(150);
    eprintln!(
        "PULSE page while playing: {:.3} ms a frame, {:.3} ms a step frame, drawn whole {} times in {} frames ({} steps), {:.1} % of the page uploaded a frame",
        c.ms,
        c.step_ms,
        c.whole,
        c.frames,
        c.steps,
        c.uploaded * 100.0
    );
    assert!(c.steps > 20, "{c:?}");
    assert!(
        c.whole <= 1,
        "the page was drawn whole {} times: {c:?}",
        c.whole
    );
}

/// Item 14: a knob dragged 100 logical pixels moves the same at every
/// scale and window size (the kit's knobs and the displays' own).
#[test]
fn a_knob_drag_moves_the_same_at_every_scale() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(false, Ordering::Release);
    let pl = crate::ui_pulse::layout(display_rect(crate::ui_pulse::PULSE));
    let mut moved: Vec<(String, f32, f32)> = Vec::new();
    for shown in SHOWN {
        let mut d = Driver::new(shown, false);
        // A kit knob on CH 1.
        d.go(1);
        let (param, x, y) =
            d.ed.spec()
                .widgets
                .iter()
                .enumerate()
                .filter(|(i, _)| d.ed.spec().widget_page.get(*i).copied() == Some(1))
                .find_map(|(_, w)| match w {
                    Widget::Knob { param, x, y, .. } => Some((*param, *x, *y)),
                    _ => None,
                })
                .expect("a knob on CH 1");
        d.shared.set(param, PARAMS[param].from_normalized(0.2));
        let n0 = d.shared.normalized(param);
        d.drag(x, y, -100.0);
        let kit = d.shared.normalized(param) - n0;
        // A PULSE voice knob (the display's own drag).
        d.go(crate::PAGE_PULSE as usize);
        let (kx, ky, row) = pl.knobs[1];
        let id = pv(crate::ui_pulse::selected_voice(), row);
        d.shared.set(id, PARAMS[id].from_normalized(0.2));
        let n0 = d.shared.normalized(id);
        d.drag(kx, ky, -100.0);
        let disp = d.shared.normalized(id) - n0;
        moved.push((format!("{shown:?} scale {}", d.ed.scale()), kit, disp));
    }
    eprintln!("{moved:?}");
    let (k0, d0) = (moved[0].1, moved[0].2);
    assert!(k0 > 0.1 && d0 > 0.1, "{moved:?}");
    for (what, k, dd) in &moved {
        assert!((k - k0).abs() < 0.01, "kit knob {what}: {k} vs {k0}");
        assert!((dd - d0).abs() < 0.01, "PULSE knob {what}: {dd} vs {d0}");
    }
}

/// Item 17: the editor cloned its whole widget list every frame. An idle
/// frame of the PULSE page now allocates no more than the looks need.
#[test]
fn an_idle_frame_does_not_copy_the_widget_list() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(false, Ordering::Release);
    let (mut ed, p) = plugin_editor(1.0);
    p.shared.scope[crate::SCOPE_PAGE].set(crate::PAGE_PULSE as f32);
    for _ in 0..5 {
        ed.tick();
    }
    let a0 = crate::tests::alloc_count::this_thread();
    for _ in 0..30 {
        ed.tick();
    }
    let per = (crate::tests::alloc_count::this_thread() - a0) as f64 / 30.0;
    eprintln!("an idle PULSE frame: {per:.1} allocations and frees");
    // 37 with the list cloned and the tabs' look a formatted string.
    assert!(per <= 33.0, "{per} allocations and frees a frame");
}

/// Item 13: a 700 x 450 tile cut the editor off (the smallest step, 0.75,
/// is 735 x 420). The editor now shrinks to fit the tile and still
/// answers the mouse (tests.rs's mouse tests also run at 700 x 450).
#[test]
fn a_small_tile_shows_the_whole_editor() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(false, Ordering::Release);
    for (w, h) in [(700u32, 450u32), (640, 400), (560, 320)] {
        let mut d = Driver::new(Shown::Window(w, h), false);
        let s = d.ed.scale();
        assert_eq!(d.ed.size(), (w, h), "{w}x{h}");
        assert!(
            (WIDTH_PX * s).round() <= w as f32 && (HEIGHT_PX * s).round() <= h as f32,
            "{w}x{h}: scale {s} cuts the editor off"
        );
        // The corners of the editor are on the screen and take clicks:
        // the page tab at the far right.
        let (x0, y0) = d.dev(0.0, 0.0);
        let (x1, y1) = d.dev(WIDTH_PX, HEIGHT_PX);
        assert!(x0 >= 0.0 && y0 >= 0.0, "{w}x{h}: {x0},{y0}");
        assert!(
            x1 <= w as f32 + 0.5 && y1 <= h as f32 + 0.5,
            "{w}x{h}: {x1},{y1}"
        );
        let tabs = d.ed.spec().page_tabs;
        let n = crate::PAGES_PLUGIN.len() as f32;
        d.click(tabs.right() - tabs.w / n * 0.5, tabs.cy());
        assert_eq!(d.page(), crate::PAGES_PLUGIN.len() - 1, "{w}x{h}");
    }
}

/// Item 11: one app per user. A second claim of the lock (as a second
/// start would) finds the first one and its process id; the lock goes
/// with the first.
#[test]
fn a_second_app_finds_the_first() {
    let dir = std::env::temp_dir().join(format!("nd-p2e-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("nirudamb.lock");
    let first = match crate::app::claim(&path).unwrap() {
        crate::app::Instance::First(f) => f,
        other => panic!("{other:?}"),
    };
    match crate::app::claim(&path).unwrap() {
        crate::app::Instance::Running(pid) => {
            assert_eq!(pid, Some(std::process::id() as i32))
        }
        other => panic!("a second app started: {other:?}"),
    }
    drop(first);
    assert!(matches!(
        crate::app::claim(&path).unwrap(),
        crate::app::Instance::First(_)
    ));
    // In the user's runtime folder when there is one.
    let lp = crate::app::lock_path();
    assert!(lp.ends_with("nirudamb.lock") || lp.to_string_lossy().contains("nirudamb-"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Item 11: SETUP's short device list leaves out raw hw: devices and HDMI
/// or DisplayPort outputs (ADVANCED shows them).
#[test]
fn raw_and_hdmi_outputs_wait_for_advanced() {
    use crate::app::advanced_device as adv;
    for (id, name) in [
        ("default", "System default (ALSA)"),
        ("plughw:0,0", "HDA Intel PCH: ALC257 Analog (ALSA)"),
        ("plughw:1,0", "UMC1820: USB Audio (ALSA)"),
        ("system:", "system (JACK)"),
        (
            "Built-in Audio Analog Stereo:",
            "Built-in Audio Analog Stereo (JACK)",
        ),
    ] {
        assert!(!adv(id, name), "{id} {name}");
    }
    for (id, name) in [
        ("plughw:0,3", "HDA Intel PCH: HDMI 0 (ALSA)"),
        ("hw:0,0", "HDA Intel PCH: ALC257 Analog"),
        (
            "Built-in Audio Digital Stereo (HDMI):",
            "Built-in Audio Digital Stereo (HDMI) (JACK)",
        ),
        ("plughw:0,7", "HDA Intel PCH: DisplayPort 2 (ALSA)"),
    ] {
        assert!(adv(id, name), "{id} {name}");
    }
}

/// Item 11: `--midi none` hears no device, but the routing table showed
/// every device ON. Devices not heard now show off.
#[test]
fn devices_not_heard_show_off() {
    use crate::routing::{rows, Routes};
    let mut routes = Routes::default();
    routes.set("Keys: Port 1", 0x03);
    let ports = vec![
        ("Keys: Port 1".to_string(), "Keys".to_string(), 0, true),
        ("Pedal: Port 1".to_string(), "Pedal".to_string(), 0, true),
    ];
    let mut r = rows(&routes, &ports);
    assert!(r.iter().all(|x| x.mask != 0), "everything heard: as saved");
    // --midi none: nothing heard.
    crate::app::mute_unheard(&mut r, |_| false);
    assert!(r.iter().all(|x| x.mask == 0), "{r:?}");
    // --midi "Keys: Port 1": only that one.
    let mut r = rows(&routes, &ports);
    crate::app::mute_unheard(&mut r, |x| x.key == "Keys: Port 1");
    assert_eq!(r[0].mask, 0x03);
    assert_eq!(r[1].mask, 0);
}

/// Item 11: a fresh start (no session) opened Blood Altar's sound with the
/// Patch parameter on the bank's first entry (Init), so the patch arrows
/// and the LCD disagreed. It now opens Init, the plain starting point, on
/// its place in the bank.
#[test]
fn a_fresh_start_opens_init_with_its_name() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let shared = niruaudio::plugin::new_shared::<NiruDamb>();
    assert!(crate::app_start(&shared, None, None));
    assert_eq!(shared.preset_name(), "Init");
    assert_eq!(shared.get(PATCH), 0.0);
    // A session that cannot be read starts the same way.
    let s2 = niruaudio::plugin::new_shared::<NiruDamb>();
    assert!(crate::app_start(&s2, Some("garbage"), None));
    assert_eq!(s2.preset_name(), "Init");
    // The engine loads the bank's first patch when the bank arrives: the
    // name and the place in the bank stay Init.
    let mut p = NiruDamb::new(48000.0, 1024, shared.clone());
    p.damb.standalone = false;
    p.damb.load_on_bank = Some(0);
    let v = shared.snapshot();
    let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
    let t0 = std::time::Instant::now();
    while p.damb.bank.as_ref().is_none_or(|b| b.patches.is_empty()) || p.damb.load_on_bank.is_some()
    {
        p.damb
            .process(&v, &Transport::default(), &[], &mut l, &mut r, &mut []);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(t0.elapsed().as_secs() < 20, "the bank never arrived");
    }
    assert_eq!(shared.get(PATCH), 0.0);
    let names = crate::live::handoff_for(&shared)
        .map(|h| h.names.lock().unwrap().clone())
        .unwrap_or_default();
    assert_eq!(names.first().map(String::as_str), Some("Init"));
    assert_eq!(shared.preset_name(), "Init");
}

/// Item 12: the app's MIDI page is one routing view: the devices' table
/// (the same as SETUP's) with the MIDI channel each target listens to
/// under its column. Every box, switch and filter answers the mouse at
/// every scale and size.
#[test]
fn the_app_midi_page_is_one_routing_view() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(true, Ordering::Release);
    let r = display_rect(crate::ui2::ROUTING);
    let l = crate::ui2::routing_layout_for(r, true);
    assert!(l.grid.w == 0.0, "no per-MIDI-channel grid in the app");
    for shown in SHOWN {
        let mut d = Driver::new(shown, true);
        let what = format!("{shown:?} (scale {})", d.ed.scale());
        d.go(crate::PAGE_MIDI as usize);
        ACTED.lock().unwrap().clear();
        let mut want = Vec::new();
        for row in 0..3 {
            for k in 0..9 {
                let c = ui::table_cell(l.table, row, k);
                d.click(c.cx(), c.cy());
                want.push(ui::AppAction::Route {
                    device: row,
                    bit: k as u8,
                });
            }
        }
        let got: Vec<ui::AppAction> = ACTED.lock().unwrap().drain(..).collect();
        assert_eq!(got, want, "{what}");
        // The channel filter: AUTO, OMNI, 1, and back; the wheel.
        for t in [0, 5, ROUTE_PULSE, ROUTE_GLOBAL] {
            d.shared.data_set(ROUTE_BASE + t, 0);
            let b = l.filter[t];
            assert_eq!(crate::ui2::filter_text(&d.shared, t), "AUTO");
            d.click(b.cx(), b.cy());
            assert_eq!(crate::ui2::filter_text(&d.shared, t), "OMNI", "{t} {what}");
            d.click(b.cx(), b.cy());
            assert_eq!(crate::ui2::filter_text(&d.shared, t), "1", "{t} {what}");
            let w = d.shared.data_get(ROUTE_BASE + t);
            assert_eq!(w, crate::ui2::ROUTE_SET | 1, "{t} {what}");
            d.click_btn(3, b.cx(), b.cy());
            assert_eq!(crate::ui2::filter_text(&d.shared, t), "OMNI", "{t} {what}");
            let (dx, dy) = d.dev(b.cx(), b.cy());
            d.ed.mouse_move(dx, dy);
            d.ed.wheel(1.0, false);
            d.ed.tick();
            assert_eq!(crate::ui2::filter_text(&d.shared, t), "AUTO", "{t} {what}");
            assert_eq!(d.shared.data_get(ROUTE_BASE + t), 0, "{t} {what}");
        }
        // The triggers are where they were.
        let tr = &l.trig[0];
        d.click(tr.learn.cx(), tr.learn.cy());
        assert_eq!(
            d.shared.scope[crate::damb::scope::LEARN_TRIG].get(),
            1.0,
            "{what}"
        );
        d.click(tr.learn.cx(), tr.learn.cy());
    }
    crate::STANDALONE.store(false, Ordering::Release);
}

/// Item 11: SETUP's ADVANCED button asks for every output device.
#[test]
fn setup_has_an_advanced_button() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(true, Ordering::Release);
    let l = ui::setup_layout(display_rect(ui::SETUP));
    for shown in SHOWN {
        let mut d = Driver::new(shown, true);
        d.go(crate::PAGE_SETUP as usize);
        ACTED.lock().unwrap().clear();
        d.click(l.advanced.cx(), l.advanced.cy());
        let got: Vec<ui::AppAction> = ACTED.lock().unwrap().drain(..).collect();
        assert_eq!(got, vec![ui::AppAction::Advanced], "{shown:?}");
    }
    crate::STANDALONE.store(false, Ordering::Release);
}

/// Item 11: with ADVANCED on there are more outputs than rows: the list
/// scrolls with the wheel and a click picks the row shown.
#[test]
fn the_output_list_scrolls() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    crate::STANDALONE.store(true, Ordering::Release);
    let l = ui::setup_layout(display_rect(ui::SETUP));
    let mut d = Driver::new(Shown::Window(1366, 700), true);
    d.go(crate::PAGE_SETUP as usize);
    ACTED.lock().unwrap().clear();
    let (x, y) = (l.devices.x + 40.0, l.devices.y + 12.0);
    let (dx, dy) = d.dev(x, y);
    d.ed.mouse_move(dx, dy);
    // Eight devices, six rows: two steps down, and no further.
    for _ in 0..4 {
        d.ed.wheel(-1.0, false);
        d.ed.tick();
    }
    d.click(x, y);
    d.click(x, y + 24.0 * 5.0);
    // Back to the top.
    d.ed.mouse_move(dx, dy);
    for _ in 0..4 {
        d.ed.wheel(1.0, false);
        d.ed.tick();
    }
    d.click(x, y);
    let got: Vec<ui::AppAction> = ACTED.lock().unwrap().drain(..).collect();
    assert_eq!(
        got,
        vec![
            ui::AppAction::Device(2),
            ui::AppAction::Device(7),
            ui::AppAction::Device(0)
        ]
    );
    crate::STANDALONE.store(false, Ordering::Release);
}
