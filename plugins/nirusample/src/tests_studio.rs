//! Studio tests (0.9): recording the track input, edits with undo that
//! play on the keys at once, the work file a project reopens with,
//! printing effects, repair, the library round trip with root note and
//! loop, the preview player, monitoring, and every page of the editor
//! (drawn and every button clicked) in a private home.
use crate::audio::Audio;
use crate::params::*;
use crate::studio::{self, Studio, PAGE_EDIT, REC_IDLE, SLOT_NAME, SLOT_SAMPLE, SLOT_TAGS};
use crate::tests::serial;
use crate::NiruSample;
use niruaudio::plugin::{Context, Note, NoteKind, Plugin, Transport};
use niruaudio::shared::Shared;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SR: f32 = 48000.0;

/// A private data home for the library and the work files.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let d =
            std::env::temp_dir().join(format!("nirusample-studio-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("data")).unwrap();
        std::env::set_var("XDG_DATA_HOME", d.join("data"));
        std::env::set_var("XDG_CONFIG_HOME", d.join("config"));
        // The music folder link goes here, never into the real home.
        std::env::set_var("HOME", &d);
        Home(d)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn ctx<'a>(shared: &'a Shared, notes: &'a [Note]) -> Context<'a> {
    Context {
        transport: Transport::default(),
        shared,
        sample_rate: SR,
        notes,
        block_offset: 0,
        sidechain: None,
    }
}

fn plugin() -> (NiruSample, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let p = NiruSample::new(SR, 512, shared.clone());
    (p, shared)
}

/// Process silent blocks until `cond` holds (at most 10 s).
fn until(p: &mut NiruSample, shared: &Shared, mut cond: impl FnMut(&NiruSample) -> bool) {
    let v = defaults();
    let t = Instant::now();
    let mut l = vec![0.0; 256];
    let mut r = vec![0.0; 256];
    while !cond(p) {
        assert!(t.elapsed() < Duration::from_secs(10), "timed out");
        l.fill(0.0);
        r.fill(0.0);
        p.process(&v, &ctx(shared, &[]), &mut l, &mut r);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn idle(s: &Studio) -> bool {
    !s.is_busy()
}

/// Set a work (as a load would) and wait until the engine plays it.
fn with_work(p: &mut NiruSample, shared: &Shared, a: Audio) {
    let s = p.studio.clone();
    s.adopt(a.clone(), "");
    s.publish(&a);
    until(p, shared, |p| {
        p.engine.sample.as_ref().is_some_and(|x| x.len == a.len())
            && !p.studio.player.mail.pending()
    });
}

fn tone(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / SR).sin())
        .collect()
}

#[test]
fn track_input_is_recorded_and_becomes_the_work() {
    let _g = serial();
    let _h = Home::new("rec");
    let (mut p, shared) = plugin();
    let s = p.studio.clone();
    s.rec_start();
    assert_eq!(s.rec.load(Ordering::Acquire), studio::REC_ON);
    let v = defaults();
    let input = tone(330.0, 0.5, 0.5);
    let mut out_peak = 0.0f32;
    for chunk in input.chunks(256) {
        let mut l = chunk.to_vec();
        let mut r: Vec<f32> = chunk.iter().map(|x| -x).collect();
        p.process(&v, &ctx(&shared, &[]), &mut l, &mut r);
        out_peak = out_peak.max(l.iter().fold(0.0f32, |m, x| m.max(x.abs())));
        // The worker drains as it goes.
        s.work();
    }
    // Without monitoring the input does not reach the output.
    assert_eq!(out_peak, 0.0);
    s.rec_stop();
    assert_eq!(s.rec.load(Ordering::Acquire), REC_IDLE);
    let st = s.state();
    assert_eq!(st.audio.channels(), 2);
    assert_eq!(st.audio.len(), input.len());
    assert!(st.audio.ch[0]
        .iter()
        .zip(&input)
        .all(|(a, b)| (a - b).abs() < 1e-7));
    assert!(st.audio.ch[1]
        .iter()
        .zip(&input)
        .all(|(a, b)| (a + b).abs() < 1e-7));
    assert!(st.name.starts_with("Recording"));
    assert!(st.edited);
    drop(st);
    assert_eq!(
        shared.scope[crate::sample::S_PAGE].get() as usize,
        PAGE_EDIT
    );
    // The keys play the take at once.
    until(&mut p, &shared, |p| {
        p.engine
            .sample
            .as_ref()
            .is_some_and(|x| x.len == input.len())
    });
}

#[test]
fn threshold_waits_and_mono_input_stays_mono() {
    let _g = serial();
    let _h = Home::new("thresh");
    let (mut p, shared) = plugin();
    let s = p.studio.clone();
    {
        let mut st = s.state();
        st.thresh_on = true;
        st.thresh_db = -20.0;
    }
    s.rec_start();
    assert_eq!(s.rec.load(Ordering::Acquire), studio::REC_ARMED);
    let v = defaults();
    // A second of quiet hum, then a loud tone.
    let mut input = tone(100.0, 1.0, 0.01);
    input.extend(tone(440.0, 0.5, 0.6));
    for chunk in input.chunks(256) {
        let mut l = chunk.to_vec();
        let mut r = chunk.to_vec();
        p.process(&v, &ctx(&shared, &[]), &mut l, &mut r);
        s.work();
    }
    assert_eq!(s.rec.load(Ordering::Acquire), studio::REC_ON);
    s.rec_stop();
    let st = s.state();
    assert_eq!(st.audio.channels(), 1, "equal sides make a mono take");
    // The take starts about 100 ms (the pre-roll) before the tone.
    let n = st.audio.len();
    assert!((n as f32 - 0.6 * SR).abs() < 0.02 * SR, "{n}");
}

#[test]
fn monitoring_passes_the_track_input() {
    let _g = serial();
    let _h = Home::new("mon");
    let (mut p, shared) = plugin();
    p.studio.monitor.store(true, Ordering::Release);
    let v = defaults();
    let mut l = vec![0.25; 256];
    let mut r = vec![-0.25; 256];
    p.process(&v, &ctx(&shared, &[]), &mut l, &mut r);
    assert!((l[100] - 0.25).abs() < 1e-6 && (r[100] + 0.25).abs() < 1e-6);
}

#[test]
fn edits_undo_and_play_on_the_keys() {
    let _g = serial();
    let _h = Home::new("edit");
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(220.0, 1.0, 0.5)]);
    with_work(&mut p, &shared, a.clone());
    let s = p.studio.clone();
    s.state().sel = (0, 24000);
    s.edit("Delete", true, |a, x, y, _| {
        Ok((crate::edit::delete(a, x, y), Some((x, x))))
    });
    until(&mut p, &shared, |p| idle(&p.studio));
    assert_eq!(s.state().audio.len(), 24000);
    // The engine has the edit.
    until(&mut p, &shared, |p| {
        p.engine.sample.as_ref().is_some_and(|x| x.len == 24000)
    });
    // A key plays it straight away.
    let v = defaults();
    let note = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 60,
            velocity: 1.0,
        },
        channel: 0,
    }];
    let mut l = vec![0.0; 2048];
    let mut r = vec![0.0; 2048];
    p.process(&v, &ctx(&shared, &note), &mut l, &mut r);
    assert!(l.iter().fold(0.0f32, |m, x| m.max(x.abs())) > 0.1);
    // Undo and redo.
    s.undo(false);
    assert_eq!(s.state().audio.len(), 48000);
    s.undo(true);
    assert_eq!(s.state().audio.len(), 24000);
    s.undo(true);
    assert_eq!(s.state().note, "Nothing to redo");
    // A selection is needed for delete.
    s.state().sel = (5, 5);
    s.edit("Delete", true, |a, x, y, _| {
        Ok((crate::edit::delete(a, x, y), None))
    });
    assert!(s.state().note.contains("select"));
}

#[test]
fn the_work_file_keeps_the_edit_for_the_project() {
    let _g = serial();
    let h = Home::new("work");
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(220.0, 0.5, 0.5), tone(330.0, 0.5, 0.5)]);
    with_work(&mut p, &shared, a.clone());
    let s = p.studio.clone();
    s.edit("Reverse", false, |a, x, y, _| {
        Ok((crate::edit::reverse(a, x, y), None))
    });
    until(&mut p, &shared, |p| idle(&p.studio));
    s.write_work();
    let path = shared.string(SLOT_SAMPLE);
    assert!(path.starts_with(&*h.0.to_string_lossy()), "{path}");
    assert!(path.contains("nirusample/edits"));
    let w = crate::wav::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(w.channels[0].len(), a.len());
    assert!((w.channels[0][0] - a.ch[0][a.len() - 1]).abs() < 1e-6);
    // The loader leaves the studio's own file alone (no reload).
    for _ in 0..30 {
        until(&mut p, &shared, |_| true);
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(s.state().undo.len(), 1, "not reloaded");
    // A new instance with that path (a reopened project) loads the edit.
    drop(p);
    let (mut q, shared2) = plugin();
    shared2.set_string(SLOT_SAMPLE, &path);
    until(&mut q, &shared2, |q| {
        q.studio.state().audio.len() == a.len()
    });
    assert!(q.studio.state().edited);
}

#[test]
fn effects_preview_and_print() {
    let _g = serial();
    let _h = Home::new("fx");
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(440.0, 1.0, 0.5)]);
    with_work(&mut p, &shared, a.clone());
    let s = p.studio.clone();
    let find = |name: &str| {
        crate::print::effects()
            .position(|e| e.name == name)
            .unwrap()
    };
    // Gain-like: the limiter; a selection in the middle.
    {
        let mut st = s.state();
        st.fx = find("Limiter");
        st.sel = (12000, 36000);
    }
    s.preview_fx();
    until(&mut p, &shared, |p| idle(&p.studio));
    assert!(s.player.is_playing() || s.player.mail.pending());
    s.print_fx();
    until(&mut p, &shared, |p| idle(&p.studio));
    let st = s.state();
    assert_eq!(st.audio.len(), a.len());
    assert_eq!(st.undo.len(), 1);
    // Outside the selection nothing changed.
    assert_eq!(st.audio.ch[0][..11000], a.ch[0][..11000]);
    drop(st);
    // A reverb on the end of the sample grows it by the tail.
    {
        let mut st = s.state();
        st.fx = find("Dark Reverb");
        st.sel = (24000, 48000);
    }
    s.print_fx();
    until(&mut p, &shared, |p| idle(&p.studio));
    let st = s.state();
    assert!(st.audio.len() > a.len(), "tail");
    assert!(st.audio.ch.iter().flatten().all(|v| v.is_finite()));
    drop(st);
    // Every effect prints on a short piece.
    s.state().sel = (0, 4800);
    for i in 0..crate::print::count() {
        s.state().fx = i;
        s.print_fx();
        until(&mut p, &shared, |p| idle(&p.studio));
        let st = s.state();
        assert!(st.audio.len() > 1000, "{i}");
        assert!(st.audio.ch.iter().flatten().all(|v| v.is_finite()), "{i}");
    }
}

#[test]
fn repair_learns_noise_and_cleans() {
    let _g = serial();
    let _h = Home::new("repair");
    let (mut p, shared) = plugin();
    let mut noise = niruaudio::dsp::Noise::new(3);
    let mut l: Vec<f32> = (0..48000).map(|_| 0.05 * noise.next()).collect();
    for (i, v) in l.iter_mut().enumerate().skip(24000) {
        *v += 0.5 * (std::f32::consts::TAU * 500.0 * i as f32 / SR).sin();
    }
    let a = Audio::new(SR, vec![l]);
    with_work(&mut p, &shared, a.clone());
    let s = p.studio.clone();
    s.state().sel = (0, 20000);
    let part = s.state().audio.slice(0, 20000);
    s.state().noise = crate::repair::learn_noise(&part);
    assert!(s.state().noise.is_some());
    {
        let mut st = s.state();
        st.sel = (0, 0);
        st.rep = [true, false, false];
    }
    s.repair(false);
    until(&mut p, &shared, |p| idle(&p.studio));
    let st = s.state();
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let before = rms(&a.ch[0][2000..20000]);
    let after = rms(&st.audio.ch[0][2000..20000]);
    assert!(after < before * 0.4, "{before} {after}");
    // Nothing switched on: a clear message, no change.
    drop(st);
    s.state().rep = [false; 3];
    s.repair(false);
    assert!(s.state().note.contains("switch on"));
}

#[test]
fn library_save_load_root_and_loop() {
    let _g = serial();
    let h = Home::new("lib");
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(220.0, 1.0, 0.5)]);
    with_work(&mut p, &shared, a.clone());
    let s = p.studio.clone();
    shared.set(ROOT, 57.0);
    shared.set(FINE, -12.0);
    shared.set(LOOP, 1.0);
    shared.set(LOOP_START, 25.0);
    shared.set(LOOP_END, 75.0);
    shared.set_string(SLOT_NAME, "Low Hum");
    shared.set_string(SLOT_TAGS, "dark, drone");
    s.state().save_cat = 2;
    s.save_to_library();
    until(&mut p, &shared, |p| idle(&p.studio));
    let path = s.state().last_saved.clone().expect("saved");
    assert!(path.starts_with(&h.0));
    assert!(
        path.to_string_lossy().contains("/Texture/Low Hum.wav"),
        "{path:?}"
    );
    let bytes = std::fs::read(&path).unwrap();
    let w = crate::wav::parse(&bytes).unwrap();
    assert_eq!(w.channels[0].len(), a.len());
    let m = crate::meta::read_meta(&bytes);
    assert_eq!(m.root, Some(57));
    assert!((m.cents - 12.0).abs() < 0.5);
    assert_eq!(m.loop_points, Some((12000, 36000)));
    assert_eq!(m.tags, vec!["dark".to_string(), "drone".to_string()]);
    assert_eq!(m.category, "Texture");
    // The project now plays the saved file; the library lists it.
    assert_eq!(shared.string(SLOT_SAMPLE), path.to_string_lossy());
    assert_eq!(s.state().lib.len(), 1);
    // Load it into a fresh instance: the root, fine and loop come along.
    drop(p);
    let (mut q, shared2) = plugin();
    q.studio.load_entry(&path);
    until(&mut q, &shared2, |q| {
        q.studio.state().audio.len() == a.len() && q.studio.meta_for.lock().unwrap().is_none()
    });
    assert_eq!(shared2.get(ROOT), 57.0);
    assert_eq!(shared2.get(FINE), -12.0);
    assert_eq!(shared2.get(LOOP), 1.0);
    assert!((shared2.get(LOOP_START) - 25.0).abs() < 0.01);
}

#[test]
fn every_page_draws_and_every_button_clicks() {
    let _g = serial();
    let _h = Home::new("pages");
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(220.0, 1.0, 0.5), tone(110.0, 1.0, 0.3)]);
    with_work(&mut p, &shared, a);
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSample>(),
        NiruSample::info(),
        NiruSample::params(),
        NiruSample::factory_presets(),
        shared.clone(),
        1.0,
    );
    let rect = crate::PAGE_RECT;
    for (page, id) in [(1usize, 1u32), (2, 2), (3, 3), (4, 4)] {
        shared.scope[crate::sample::S_PAGE].set(page as f32);
        ed.tick();
        let spots = crate::ui::click_spots(id, rect, &shared);
        assert!(spots.len() >= 8, "page {page}");
        for (x, y, label) in spots {
            // Leave the slow and the destructive ones out of the click run.
            if [
                "RECORD", "SAVE", "FOLDER", "DELETE", "REFRESH", "PRINT", "PREVIEW",
            ]
            .iter()
            .any(|l| label.starts_with(l))
            {
                continue;
            }
            // Every control has a help line (before a click changes the page).
            if crate::ui::click_spots(id, rect, &shared)
                .iter()
                .any(|s| s.2 == label)
            {
                assert!(
                    crate::ui::help(id, x - rect.x, y - rect.y, rect, &shared).is_some(),
                    "{label}"
                );
            }
            let ev = niruaudio::gui::editor::MouseEvent::Down {
                button: 1,
                shift: false,
                double: false,
            };
            crate::ui::mouse(id, ev, x - rect.x, y - rect.y, rect, &shared);
            crate::ui::mouse(
                id,
                niruaudio::gui::editor::MouseEvent::Up,
                x - rect.x,
                y - rect.y,
                rect,
                &shared,
            );
            until(&mut p, &shared, |p| idle(&p.studio));
            ed.tick();
        }
        // Back on the page if a button switched it.
        shared.scope[crate::sample::S_PAGE].set(page as f32);
    }
    // No page item lies outside the page.
    for id in 1..=4 {
        for (x, y, l) in crate::ui::click_spots(id, rect, &shared) {
            assert!(rect.contains(x, y), "{id} {l} {x} {y}");
        }
    }
    let _ = p.studio.player.is_playing();
}

#[test]
fn one_application_is_recorded_through_fake_pipewire_tools() {
    let _g = serial();
    let h = Home::new("pw");
    // Fake pw-dump and pw-record on PATH: the first lists one application,
    // the second checks its arguments and writes known stereo frames.
    let bin = h.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let dump = r#"[
  { "id": 52, "type": "PipeWire:Interface:Node",
    "info": { "state": "running",
      "props": { "object.serial": 777, "node.name": "Browser",
        "application.name": "Browser", "media.name": "A video",
        "media.class": "Stream/Output/Audio" } } }
]"#;
    std::fs::write(bin.join("dump.json"), dump).unwrap();
    let frames = 24000usize;
    let mut raw = Vec::with_capacity(frames * 8);
    for i in 0..frames {
        let v = 0.5 * (i as f32 * 0.05).sin();
        raw.extend_from_slice(&v.to_le_bytes());
        raw.extend_from_slice(&(-v).to_le_bytes());
    }
    std::fs::write(bin.join("frames.raw"), &raw).unwrap();
    let script = |name: &str, body: &str| {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let d = bin.to_string_lossy();
    script("pw-dump", &format!("cat '{d}/dump.json'"));
    script(
        "pw-record",
        &format!(
            "echo \"$@\" > '{d}/args.txt'\ncase \"$*\" in *'--target 777'*) ;; *) echo 'bad target' >&2; exit 1;; esac\ncat '{d}/frames.raw'\nsleep 30"
        ),
    );
    let old_path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{d}:{old_path}"));
    let (mut p, shared) = plugin();
    let s = p.studio.clone();
    {
        let mut st = s.state();
        st.src = studio::SRC_APP;
    }
    s.src_track.store(false, Ordering::Release);
    s.refresh_apps();
    until(&mut p, &shared, |p| idle(&p.studio));
    assert_eq!(s.state().graph.as_ref().map(|g| g.apps.len()), Some(1));
    s.state().app = Some(0);
    s.rec_start();
    assert_eq!(
        s.rec.load(Ordering::Acquire),
        studio::REC_ON,
        "{}",
        s.state().note
    );
    // Collect until the fake has delivered everything.
    let t = Instant::now();
    while s.state().take.data.len() < frames * 2 {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "{}",
            s.state().take.data.len()
        );
        s.work();
        std::thread::sleep(Duration::from_millis(5));
    }
    s.rec_stop();
    std::env::set_var("PATH", old_path);
    let args = std::fs::read_to_string(bin.join("args.txt")).unwrap();
    assert!(
        args.contains("--raw") && args.contains("--format f32"),
        "{args}"
    );
    let st = s.state();
    assert_eq!(st.audio.channels(), 2);
    assert_eq!(st.audio.len(), frames);
    assert!((st.audio.ch[0][100] - 0.5 * 5.0f32.sin()).abs() < 1e-6);
    assert!((st.audio.ch[1][100] + 0.5 * 5.0f32.sin()).abs() < 1e-6);
}

#[test]
fn missing_pipewire_tools_give_a_clear_message() {
    let _g = serial();
    let h = Home::new("nopw");
    let old_path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", h.0.join("empty"));
    let (mut p, shared) = plugin();
    let s = p.studio.clone();
    s.state().src = studio::SRC_DESKTOP;
    s.src_track.store(false, Ordering::Release);
    s.rec_start();
    std::env::set_var("PATH", old_path);
    until(&mut p, &shared, |p| idle(&p.studio));
    assert_eq!(s.rec.load(Ordering::Acquire), REC_IDLE);
    let note = s.state().note.clone();
    assert!(note.contains("PipeWire"), "{note}");
}

#[test]
fn play_and_stop_work_on_every_page() {
    let _g = serial();
    let _h = Home::new("transport");
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(440.0, 1.0, 0.5)]);
    with_work(&mut p, &shared, a.clone());
    let s = p.studio.clone();
    let rect = crate::ui::TRANSPORT_R;
    let click = |label: &str| {
        let (x, y, _) = crate::ui::click_spots(crate::ui::ID_TRANSPORT, rect, &shared)
            .into_iter()
            .find(|c| c.2 == label)
            .unwrap_or_else(|| {
                panic!(
                    "no {label} in {:?}",
                    crate::ui::click_spots(crate::ui::ID_TRANSPORT, rect, &shared)
                )
            });
        let down = niruaudio::gui::editor::MouseEvent::Down {
            button: 1,
            shift: false,
            double: false,
        };
        crate::ui::mouse(
            crate::ui::ID_TRANSPORT,
            down,
            x - rect.x,
            y - rect.y,
            rect,
            &shared,
        );
    };
    // The LIBRARY page: PLAY plays the whole sample at its root.
    shared.scope[crate::sample::S_PAGE].set(crate::studio::PAGE_LIBRARY as f32);
    click("PLAY");
    until(&mut p, &shared, |p| {
        p.studio.player.playing.load(Ordering::Acquire)
    });
    assert!(p.busy());
    let v = defaults();
    let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
    p.process(&v, &ctx(&shared, &[]), &mut l, &mut r);
    assert!(l.iter().any(|x| x.abs() > 0.05), "it is heard");
    assert!(crate::ui::help(crate::ui::ID_TRANSPORT, 5.0, 5.0, rect, &shared).is_some());
    // The same button now stops.
    click("STOP");
    until(&mut p, &shared, |p| {
        !p.busy() && !p.studio.player.is_playing()
    });
    // EDIT with a selection: only the selection, looped with LOOP.
    shared.scope[crate::sample::S_PAGE].set(crate::studio::PAGE_EDIT as f32);
    s.state().sel = (1000, 5000);
    click("LOOP");
    assert!(s.state().loop_all);
    click("PLAY");
    until(&mut p, &shared, |p| {
        p.studio.player.playing.load(Ordering::Acquire)
    });
    // Looped: still playing after more than the 4000 frames.
    for _ in 0..30 {
        p.process(&v, &ctx(&shared, &[]), &mut l, &mut r);
    }
    assert!(p.busy());
    click("STOP");
    until(&mut p, &shared, |p| {
        !p.busy() && !p.studio.player.is_playing()
    });
}

/// Bytes the editor sends to the X server per second while a held note
/// plays (the waveform's playheads move) and the host transport runs.
fn upload_rate(page: usize, secs: f32) -> (f64, usize) {
    let (mut p, shared) = plugin();
    let a = Audio::new(SR, vec![tone(220.0, 4.0, 0.5)]);
    with_work(&mut p, &shared, a);
    shared.scope[crate::sample::S_PAGE].set(page as f32);
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSample>(),
        NiruSample::info(),
        &PARAMS,
        NiruSample::factory_presets(),
        shared.clone(),
        1.0,
    );
    ed.tick();
    let v = defaults();
    let on = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 60,
            velocity: 0.9,
        },
        channel: 0,
    }];
    let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
    p.process(&v, &ctx(&shared, &on), &mut l, &mut r);
    let mut bytes = 0f64;
    let mut frames = 0;
    let t = Instant::now();
    while t.elapsed().as_secs_f32() < secs {
        // About 33 ms of audio per frame, as the editor's busy rate.
        for _ in 0..3 {
            p.process(&v, &ctx(&shared, &[]), &mut l, &mut r);
        }
        for (_, _, w, h) in ed.tick() {
            bytes += (w * h) as f64 * 4.0;
        }
        frames += 1;
        std::thread::sleep(Duration::from_millis(33));
    }
    (bytes / secs as f64, frames)
}

#[test]
fn a_playing_editor_uploads_little_and_calls_the_host_rarely() {
    let _g = serial();
    let _h = Home::new("upload");
    // The waveform is redrawn every frame while a note plays (the
    // playheads move); only the pixels that change go to the X server
    // (before 0.10 the whole display went, about 12 MB a second).
    for page in [0, crate::studio::PAGE_EDIT, crate::studio::PAGE_LIBRARY] {
        let (b, frames) = upload_rate(page, 1.5);
        eprintln!("page {page}: {:.0} kB/s over {frames} frames", b / 1000.0);
        assert!(b < 600_000.0, "page {page}: {b} bytes a second");
    }
    // The host is not called on every block: no parameter flushes, no
    // wake-ups, no restarts while a note plays and the transport runs.
    use niruaudio::plugin::{Instance, Status};
    use std::sync::atomic::AtomicUsize;
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let edits = Arc::new(AtomicUsize::new(0));
    let wakes = Arc::new(AtomicUsize::new(0));
    let (e2, w2) = (edits.clone(), wakes.clone());
    *shared.on_edit.lock().unwrap() = Some(Box::new(move || {
        e2.fetch_add(1, Ordering::Relaxed);
    }));
    *shared.on_wake.lock().unwrap() = Some(Box::new(move || {
        w2.fetch_add(1, Ordering::Relaxed);
    }));
    let mut inst: Instance<NiruSample> = Instance::new(shared.clone());
    inst.activate(SR, 512);
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    let gen0 = shared.strings_gen.load(Ordering::Acquire);
    let t = Instant::now();
    let mut k = 0u64;
    while t.elapsed() < Duration::from_millis(1500) {
        let notes: Vec<Note> = if k % 40 == 0 {
            vec![Note {
                offset: 0,
                kind: NoteKind::On {
                    key: 60,
                    velocity: 0.8,
                },
                channel: 0,
            }]
        } else {
            Vec::new()
        };
        let outs = [l.as_mut_ptr(), r.as_mut_ptr()];
        let tr = Transport {
            playing: true,
            tempo: 120.0,
            beats: Some(k as f64 * 512.0 / SR as f64 * 2.0),
            ..Default::default()
        };
        let st = unsafe {
            inst.process_full(
                &[],
                &outs,
                &notes,
                &[],
                &[],
                512,
                tr,
                &mut std::iter::empty(),
            )
        };
        assert!(st == Status::Sound || st == Status::Silent);
        k += 1;
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!shared.restart.load(Ordering::Acquire), "no restart asked");
    assert!(
        edits.load(Ordering::Relaxed) == 0,
        "{} flushes",
        edits.load(Ordering::Relaxed)
    );
    assert!(
        wakes.load(Ordering::Relaxed) <= 1,
        "{} wake-ups",
        wakes.load(Ordering::Relaxed)
    );
    // The work file is written without touching the project's slots.
    assert!(shared.strings_gen.load(Ordering::Acquire) - gen0 <= 2);
    inst.deactivate();
}
