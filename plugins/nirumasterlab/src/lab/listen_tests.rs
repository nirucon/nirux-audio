//! Hearing it immediately (0.15), through the app with a generated album:
//! listening settings never measure again or reach a file; a style heard
//! is what MASTER ALBUM applies (one undo step, the target word kept); the
//! level match; variants; the loop; listening through the styles; blind;
//! the held delta.
use crate::engine::{LISTEN_DELTA, LISTEN_NORMAL};
use crate::lab::app::{self, master_key, sound_key, App};
use crate::lab::easy_ops::key_of;
use crate::lab::*;
use niruaudio::gui::keys::KeyEvent;
use niruaudio::shared::Gesture;
use nirumasterlab_core::easy::Target;
use nirumasterlab_core::params::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait(f: impl Fn() -> bool, secs: u64) -> bool {
    let t = Instant::now();
    while t.elapsed().as_secs() < secs {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

fn setup(dir: &std::path::Path, n: usize, secs: f32) -> (Arc<App>, std::thread::JoinHandle<()>) {
    let _ = std::fs::remove_dir_all(dir);
    let project = demo_project(dir, n, secs);
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180), "the masters were measured");
    assert!(
        wait(|| a.measuring().0 == n, 180),
        "every master is current"
    );
    (a, w)
}

fn key(text: &str, alt: bool) -> KeyEvent {
    let c = text.chars().next().unwrap_or(' ');
    KeyEvent {
        sym: c as u32,
        text: Some(text.into()),
        alt,
        ..Default::default()
    }
}

/// The values a style gets, compared with what plays (keep params aside).
fn same_sound(a: &App, want: &[f32]) -> bool {
    (0..COUNT)
        .filter(|&i| !PARAMS[i].keep)
        .all(|i| (a.shared.get(i) - PARAMS[i].sanitize(want[i])).abs() < 1e-5)
}

#[test]
fn listening_keys_never_change_what_is_measured() {
    // Pure: the measurement and render keys leave listening out.
    let p = demo_project(&std::env::temp_dir().join("nmlab-listen-keys"), 1, 1.0);
    let t = &p.tracks[0];
    let v = defaults();
    let mut b = v.clone();
    b[COMPARE] = 2.0;
    b[PREVIEW] = PREVIEW_STREAM as f32;
    b[PLATFORM] = 2.0;
    assert_eq!(sound_key(&v), sound_key(&b));
    assert_eq!(
        master_key(&p, t, &sound_key(&v)),
        master_key(&p, t, &sound_key(&b))
    );
    let mut q = p.clone();
    q.master = b.clone();
    let mut p0 = p.clone();
    p0.master = v.clone();
    assert_eq!(key_of(&p0), key_of(&q), "before/after keeps the render");
    let mut lp = p0.clone();
    lp.tracks[0].listen_loop = Some((1.0, 5.0));
    assert_eq!(key_of(&p0), key_of(&lp), "a loop keeps the render");
    let mut c = v.clone();
    c[WEIGHT] = 10.0;
    assert_ne!(sound_key(&v), sound_key(&c), "a sound change counts");
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join("nmlab-listen-keys"));
}

#[test]
fn hearing_it_immediately() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-listen-{}", std::process::id()));
    let n = 2;
    let (a, w) = setup(&dir, n, 20.0);
    let measured = || {
        let st = a.state();
        (0..n)
            .map(|i| st.info(i).map(|x| x.measured.clone()).unwrap_or_default())
            .collect::<Vec<_>>()
    };

    // ---- 1: before/after, a preview and a platform measure nothing.
    let k0 = measured();
    let r0 = key_of(&a.project_sound());
    views::command(&a, views::Cmd::Ab, &a.shared);
    assert_eq!(a.shared.get(COMPARE), 2.0);
    a.shared
        .edit(PREVIEW, PREVIEW_STREAM as f32, Gesture::Single);
    a.shared.edit(PLATFORM, 1.0, Gesture::Single);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(measured(), k0, "nothing measured again");
    assert_eq!(a.measuring(), (n, n));
    assert_eq!(key_of(&a.project_sound()), r0, "the render still holds");
    // Not saved, and an old file with them opens without them.
    let mut p = a.project_now();
    assert_eq!(p.master[COMPARE], 0.0);
    assert_eq!(p.master[PREVIEW], 0.0);
    p.master[COMPARE] = 2.0;
    p.master[PREVIEW] = PREVIEW_VINYL as f32;
    let file = dir.join("Old.nmlab");
    std::fs::write(&file, p.to_toml()).unwrap();
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("compare = 2"));
    a.open_project(&file);
    assert_eq!(a.shared.get(COMPARE), 0.0);
    assert_eq!(a.shared.get(PREVIEW), 0.0);
    assert!(wait(|| a.measured() && a.measuring().0 == n, 180));
    // A sound change shows as measuring until done.
    a.shared.edit(WEIGHT, 35.0, Gesture::Single);
    assert!(a.measuring().0 < n, "stale at once");
    assert!(wait(|| a.measuring().0 == n, 180), "measured again");

    // ---- 5: a style heard is the mix-adapted preset MASTER ALBUM applies.
    let sg = a.suggestion().expect("a suggestion");
    let before = a.shared.snapshot();
    let undo0 = a.state().history.list().len();
    a.audition_style(sg.style, Target::Loud);
    let want = a.suggestion_for(sg.style, Target::Loud).unwrap().values;
    assert!(same_sound(&a, &want), "the mix-adapted preset");
    assert_eq!(a.state().history.list().len(), undo0 + 1, "one undo step");
    assert!(a.ctl.playing.load(std::sync::atomic::Ordering::Relaxed));
    assert!(a.looping(), "it plays from the loop");
    a.undo();
    assert!(same_sound(&a, &before), "undone");
    a.redo();
    {
        let mut st = a.state();
        st.qs_style = Some(sg.style);
        st.qs_target = Some(Target::Loud);
    }
    a.master_album();
    assert!(same_sound(&a, &want), "MASTER ALBUM applies the same");
    // Stepping styles keeps the target word; [ and ] are the keys.
    set_page(&a.shared, PAGE_MASTER);
    shortcut(&key("]", false), &a.shared);
    // In the listed order (grouped), as the Start page lists them.
    let next = nirumasterlab_core::easy::step_style(sg.style, 1);
    assert_eq!(a.style_now(), next);
    assert_eq!(a.target_now(), Some(Target::Loud), "the word is kept");
    shortcut(&key("[", false), &a.shared);
    assert_eq!(a.style_now(), sg.style);
    // 1: Dynamic at the same style (only the loudness).
    shortcut(&key("1", false), &a.shared);
    assert_eq!(a.target_now(), Some(Target::Dynamic));
    // An active reference match is taken off by a style.
    a.edit("test match", |p, _| {
        p.matched.gains = vec![1.0; 9];
        p.matched.amount = 1.0;
    });
    assert!(a.state().project.matched.active());
    a.audition_style(sg.style, Target::Balanced);
    assert!(!a.state().project.matched.active(), "the match is off");

    // ---- 6: level matched: the louder candidate is turned down to the
    // quieter one, in the monitor only.
    a.audition_style(sg.style, Target::Dynamic);
    a.audition_style(sg.style, Target::Loud);
    let both = || {
        let l = a.listen();
        let ks: Vec<String> = l.log.iter().map(|e| e.key.clone()).collect();
        ks.iter().all(|k| l.loudness(k).is_some())
    };
    assert!(wait(both, 120), "the loop measured for each candidate");
    std::thread::sleep(Duration::from_millis(300));
    let (lufs_now, reference, gain, line) = {
        let l = a.listen();
        let cur = l.current.expect("a candidate plays");
        let r = l
            .log
            .iter()
            .filter_map(|e| l.loudness(&e.key))
            .fold(f32::INFINITY, f32::min);
        (
            l.loudness(&l.log[cur].key).unwrap(),
            r,
            l.gain,
            l.line.clone(),
        )
    };
    assert!(gain < -1.0, "Loud is turned down: {gain}");
    assert!((gain - (reference - lufs_now)).abs() < 0.05, "{line}");
    assert!((a.ctl.match_gain.get() - gain).abs() < 1e-4);
    assert!(line.contains("compensated"), "{line}");
    assert!(!a.listen().diff.is_empty());
    // Off: no compensation.
    a.toggle_level_matched();
    assert!(wait(|| a.ctl.match_gain.get() == 0.0, 5));
    a.toggle_level_matched();

    // ---- 7: variants, Alt+1..4, matched to each other.
    a.make_variants();
    let snaps = a.state().project.snapshots.clone();
    assert!(snaps.len() >= 3);
    assert!(same_sound(&a, &snaps[0].master), "variant 1 plays");
    let steps = a.state().history.list().len();
    shortcut(&key("2", true), &a.shared);
    assert!(same_sound(&a, &snaps[1].master), "Alt+2");
    // The style shown follows the variant.
    if let Some(k) = nirumasterlab_core::easy::style_of_preset(&snaps[1].preset) {
        assert_eq!(a.style_now(), k, "{}", snaps[1].preset);
    }
    assert_eq!(a.state().history.list().len(), steps + 1);
    a.undo();
    assert!(same_sound(&a, &snaps[0].master));
    let all = || {
        let l = a.listen();
        snaps.iter().take(3).all(|s| {
            let mut v = s.master.clone();
            neutral_listening(&mut v);
            l.loudness(&sound_key(&v)).is_some()
        })
    };
    assert!(wait(all, 120), "every variant measured ahead");

    // ---- 4: the loop: the loudest 15 s, a range kept with the project.
    let (x0, x1) = a.loop_span().expect("a loop");
    assert!((x1 - x0 - 15.0).abs() < 1e-6, "{x0} {x1}");
    let start = a.state().layout().tracks[0].start;
    a.set_loop_range(start + 2.0, start + 7.5);
    let (y0, y1) = a.loop_span().unwrap();
    assert!((y0 - start - 2.0).abs() < 1e-6 && (y1 - start - 7.5).abs() < 1e-6);
    assert!(a.project_now().to_toml().contains("loop = [2, 7.5]"));
    assert_eq!(
        a.state().project.tracks[0].listen_loop,
        Some((2.0, 7.5)),
        "kept per track"
    );
    // A style keeps the loop and the position.
    a.audition_style(next, Target::Balanced);
    assert_eq!(a.loop_span(), Some((y0, y1)));
    a.reset_loop();
    assert!((a.loop_span().unwrap().1 - a.loop_span().unwrap().0 - 15.0).abs() < 1e-6);

    // ---- 8: listening through the styles, blind, starred.
    a.set_cycle_secs(3.0);
    a.toggle_cycle();
    let first = a.listen().current;
    assert!(a.listen_note().is_some(), "the LCD names it");
    assert!(
        wait(|| a.listen().current != first, 10),
        "the next style after 3 s"
    );
    a.toggle_cycle();
    assert!(a.listen().cycle.is_none());
    a.star_current();
    a.recall_entry(0);
    a.star_current();
    assert_eq!(a.listen().starred().len(), 2);
    let c0 = a.listen().current;
    shortcut(&key("c", false), &a.shared);
    assert_ne!(a.listen().current, c0, "compare starred switches");
    // The codec keys belong to the Deliver page (`keymap`): X is free on
    // Master, on Deliver it asks for a codec first.
    assert!(!shortcut(&key("x", false), &a.shared), "X on Master");
    set_page(&a.shared, crate::lab::PAGE_DELIVER);
    assert!(shortcut(&key("x", false), &a.shared), "X on Deliver");
    let said = a
        .shared
        .status
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    assert!(said.contains("codec"), "{said}");
    set_page(&a.shared, PAGE_MASTER);
    a.toggle_blind();
    a.audition_style(0, Target::Balanced);
    assert!(a.shared.preset_name().starts_with("Candidate "), "blind");
    a.reveal();
    assert!(
        !a.shared.preset_name().starts_with("Candidate "),
        "revealed"
    );

    // ---- 9: delta and original held.
    shortcut(&key("d", false), &a.shared);
    assert_eq!(a.holding(), LISTEN_DELTA);
    crate::lab::listen::key_up('d' as u32, &a.shared);
    assert_eq!(a.holding(), LISTEN_NORMAL);

    a.ctl
        .playing
        .store(false, std::sync::atomic::Ordering::Relaxed);
    a.quit.store(true, std::sync::atomic::Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 0.15 integration: every listening aid of the four tracks (before/after,
/// preview, every platform, codec listening, band solo, the loop, held
/// delta and original, references, variants kept, listening through the
/// styles) leaves the measurement and render keys alone, and every real
/// sound setting (the detail layer's new ones too) moves them.
#[test]
fn only_real_sound_changes_are_measured() {
    // Pure: the keys.
    let dir = std::env::temp_dir().join(format!("nmlab-keys15-{}", std::process::id()));
    let p = demo_project(&dir, 1, 1.0);
    let t = &p.tracks[0];
    let v = p.master.clone();
    let mk = |vals: &[f32]| master_key(&p, t, &sound_key(vals));
    let ko = |vals: &[f32]| {
        let mut q = p.clone();
        q.master = vals.to_vec();
        key_of(&q)
    };
    let (m0, k0) = (mk(&v), ko(&v));
    let mut listening = Vec::new();
    for c in 0..3 {
        let mut b = v.clone();
        b[COMPARE] = c as f32;
        listening.push(b);
    }
    for pv in 0..PREVIEWS.len() {
        let mut b = v.clone();
        b[PREVIEW] = pv as f32;
        listening.push(b);
    }
    for pl in 0..=(PARAMS[PLATFORM].max as usize) {
        let mut b = v.clone();
        b[PREVIEW] = PREVIEW_STREAM as f32;
        b[PLATFORM] = pl as f32;
        listening.push(b);
    }
    for b in &listening {
        assert_eq!(mk(b), m0, "a listening setting is measured");
        assert_eq!(ko(b), k0, "a listening setting is rendered");
    }
    let mut q = p.clone();
    q.references = vec!["/a.wav".into(), "/b.wav".into()];
    q.reference_sel = 1;
    q.tracks[0].listen_loop = Some((2.0, 9.0));
    q.snapshots.push(nirumasterlab_core::project::Snapshot {
        name: "Variant 1".into(),
        preset: "x".into(),
        master: v.clone(),
        tracks: Vec::new(),
    });
    assert_eq!(key_of(&q), k0, "references, loop and variants");
    assert_eq!(master_key(&q, &q.tracks[0], &sound_key(&v)), m0);
    for i in (0..COUNT).filter(|&i| !is_listening(i)) {
        let mut b = v.clone();
        let info = &PARAMS[i];
        b[i] = if (b[i] - info.max).abs() > 1e-3 {
            info.max
        } else {
            info.min
        };
        assert_ne!(mk(&b), m0, "{} is a sound setting", info.key);
        assert_ne!(ko(&b), k0, "{} renders", info.key);
    }

    // Through the app: none of them measures again.
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let n = 2;
    let (a, w) = setup(&dir, n, 12.0);
    let measured = || {
        let st = a.state();
        (0..n)
            .map(|i| st.info(i).map(|x| x.measured.clone()).unwrap_or_default())
            .collect::<Vec<_>>()
    };
    let k0 = measured();
    let r0 = key_of(&a.project_sound());
    a.ctl
        .playing
        .store(true, std::sync::atomic::Ordering::Relaxed);
    // Before/after, a preview, a platform with album normalisation.
    views::command(&a, views::Cmd::Ab, &a.shared);
    a.shared
        .edit(PREVIEW, PREVIEW_STREAM as f32, Gesture::Single);
    a.shared.edit(PLATFORM, 3.0, Gesture::Single);
    a.ctl
        .album_norm
        .store(true, std::sync::atomic::Ordering::Relaxed);
    // A codec heard (the encoder or its approximation).
    set_page(&a.shared, crate::lab::PAGE_DELIVER);
    crate::lab::codec_view::cycle(&a, false);
    a.ctl.codec_hear.store(
        crate::lab::player::HEAR_DIFFERENCE,
        std::sync::atomic::Ordering::Relaxed,
    );
    set_page(&a.shared, PAGE_MASTER);
    // A band solo, the loop, the held delta and original.
    crate::detail::set_solo(&a.shared, nirumasterlab_core::solo::MB_LOW);
    a.toggle_loop();
    // Codec listening and the references follow the listening loop.
    let span = a.loop_span();
    assert!(span.is_some());
    {
        let st = a.state();
        let lay = st.layout();
        assert!(st.range.is_none());
        assert_eq!(crate::lab::codec_view::listen_loop(&st, &lay, true), span);
        assert_eq!(crate::lab::codec_view::listen_loop(&st, &lay, false), None);
    }
    a.hold(crate::engine::LISTEN_DELTA, true);
    a.hold(crate::engine::LISTEN_DELTA, false);
    a.hold(crate::engine::LISTEN_ORIGINAL, true);
    a.hold(crate::engine::LISTEN_ORIGINAL, false);
    // References: added, switched.
    let rf = dir.join("Ref.wav");
    let (l, r) = nirumasterlab_core::presets::test_mix(48000.0, 4.0);
    let _ = nirumasterlab_core::wav::write_file(
        &rf,
        48000,
        &[&l, &r],
        nirumasterlab_core::wav::SampleFormat::Int24,
        &Default::default(),
    );
    a.state().project.references.extend([
        rf.to_string_lossy().to_string(),
        rf.to_string_lossy().to_string(),
    ]);
    crate::lab::refs::step(&a, 1);
    crate::lab::refs::step(&a, -1);
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!(measured(), k0, "nothing measured again");
    assert_eq!(a.measuring(), (n, n));
    assert_eq!(key_of(&a.project_sound()), r0, "the render still holds");
    crate::lab::codec_view::cycle(&a, true);
    crate::detail::set_solo(&a.shared, nirumasterlab_core::solo::NONE);
    a.ctl
        .reference
        .store(false, std::sync::atomic::Ordering::Relaxed);

    // Listening through the styles: measured once it stops, not per style.
    a.set_cycle_secs(1.0);
    a.toggle_cycle();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(2600) {
        assert!(a.state().measuring.is_none(), "measuring while cycling");
        std::thread::sleep(Duration::from_millis(40));
    }
    a.toggle_cycle();
    assert!(wait(|| a.measuring().0 == n, 180), "measured after it");

    // A detail setting is a real sound change: measured again.
    let k1 = measured();
    a.shared.edit(PUNCH, 40.0, Gesture::Single);
    assert!(a.measuring().0 < n, "stale at once");
    assert!(wait(|| a.measuring().0 == n, 180), "measured again");
    assert_ne!(measured(), k1);

    a.ctl
        .playing
        .store(false, std::sync::atomic::Ordering::Relaxed);
    a.quit.store(true, std::sync::atomic::Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}
