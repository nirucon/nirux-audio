//! Phase 2 (0.20.0), items 1 and 2: undo and redo of the data words the
//! editor changes (PULSE steps, lengths, resolution, the scene pattern
//! map, scenes, MIDI routing, triggers and learn), and the host's dirty
//! flag for those edits.
use crate::params::*;
use crate::tests::mouse::{display_rect, Driver, Shown, ONE_AT_A_TIME};
use crate::tests::{defaults, instance, render_blocks};
use crate::{pulse, ui, ui2, ui_pulse as up};
use niruaudio::gui::keys::KeyEvent;
use niruaudio::plugin::{NoteKind, Transport};
use niruaudio::shared::Shared;

const SR: f32 = 48000.0;

fn ctrl(d: &mut Driver, sym: u32, shift: bool) {
    let ev = KeyEvent {
        sym,
        base: sym,
        ctrl: true,
        shift,
        ..Default::default()
    };
    assert!(d.ed.key_event(&ev), "Ctrl key {sym:x} taken");
    d.ed.tick();
}

fn undo(d: &mut Driver) {
    ctrl(d, 0x7a, false);
}

/// Ctrl+Shift+Z, or Ctrl+Y.
fn redo(d: &mut Driver, y: bool) {
    if y {
        ctrl(d, 0x79, false);
    } else {
        ctrl(d, 0x7a, true);
    }
}

fn history_len(s: &Shared) -> (usize, usize) {
    crate::live::handoff_for(s)
        .map(|h| h.undo.lock().unwrap().len())
        .unwrap_or_default()
}

fn painted(s: &Shared, p: usize, v: usize) -> Vec<u32> {
    (0..8).map(|k| pulse::step(s, p, v, k).vel).collect()
}

#[test]
fn pulse_steps_lengths_resolution_and_scene_map_undo_and_redo() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let l = up::layout(display_rect(up::PULSE));
    let mut d = Driver::new(Shown::Embedded(1.0), false);
    d.go(crate::PAGE_PULSE as usize);
    up::set_edit_pattern(2);
    up::set_tool(0);
    let s = d.shared.clone();
    let start = history_len(&s);
    let cell = |v: usize, k: usize| {
        (
            l.grid.x + (k as f32 + 0.5) * l.cell_w,
            l.grid.y + (v as f32 + 0.5) * l.cell_h,
        )
    };
    // A paint stroke over eight steps, with frames drawn during the drag:
    // one undo step.
    let (ax, ay) = cell(4, 0);
    let (bx, _) = cell(4, 7);
    let (da, db) = (d.dev(ax, ay), d.dev(bx, ay));
    d.ed.mouse_move(da.0, da.1);
    d.ed.mouse_down(1, da.0, da.1, false);
    d.ed.tick();
    for k in 1..=12 {
        let t = k as f32 / 12.0;
        d.ed.mouse_move(da.0 + (db.0 - da.0) * t, da.1);
        d.ed.tick();
    }
    d.ed.mouse_up(1);
    d.ed.tick();
    assert!(painted(&s, 2, 4).iter().all(|&v| v > 0), "painted");
    assert!(s.take_dirty(), "a paint stroke marks the project changed");
    // A length, the resolution, the scene pattern map.
    let (res0, lens0) = pulse::header(&s, 2);
    d.click(l.len_up[2].cx(), l.len_up[2].cy());
    assert_eq!(pulse::header(&s, 2).1[2], lens0[2] + 1);
    let res1 = (res0 + 1) % 4;
    d.click(l.res[res1].cx(), l.res[res1].cy());
    assert_eq!(pulse::header(&s, 2).0, res1);
    let map0 = pulse::scene_pattern(&s, 3);
    d.click(l.scenes[3].cx(), l.scenes[3].cy());
    let map1 = pulse::scene_pattern(&s, 3);
    assert_ne!(map1, map0);
    assert_eq!(history_len(&s).0, start.0 + 4, "four undo steps");
    // Back, one step each.
    undo(&mut d);
    assert_eq!(pulse::scene_pattern(&s, 3), map0, "scene map undone");
    undo(&mut d);
    assert_eq!(pulse::header(&s, 2).0, res0, "resolution undone");
    undo(&mut d);
    assert_eq!(pulse::header(&s, 2).1[2], lens0[2], "length undone");
    undo(&mut d);
    assert_eq!(painted(&s, 2, 4), vec![0; 8], "the whole stroke undone");
    assert!(s.take_dirty(), "undo marks the project changed");
    // And forward again (both redo keys).
    redo(&mut d, false);
    assert!(painted(&s, 2, 4).iter().all(|&v| v > 0), "stroke redone");
    redo(&mut d, true);
    assert_eq!(pulse::header(&s, 2).1[2], lens0[2] + 1, "length redone");
    redo(&mut d, false);
    assert_eq!(pulse::header(&s, 2).0, res1, "resolution redone");
    redo(&mut d, true);
    assert_eq!(pulse::scene_pattern(&s, 3), map1, "scene map redone");
    assert_eq!(history_len(&s), (start.0 + 4, 0));
}

#[test]
fn midi_routing_triggers_scenes_and_learn_list_undo_and_redo() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let rl = ui2::routing_layout(display_rect(ui2::ROUTING));
    let mut d = Driver::new(Shown::Embedded(1.0), false);
    let s = d.shared.clone();
    // The routing matrix: a box, then AUTO.
    d.go(crate::PAGE_MIDI as usize);
    let t = 3;
    let r0 = s.data_get(ROUTE_BASE + t);
    let x = rl.grid.x + rl.cell_w * (t as f32 + 0.5);
    d.click(x, rl.grid.y + rl.cell_h * 2.5);
    let r1 = s.data_get(ROUTE_BASE + t);
    assert_ne!(r1, r0);
    assert!(s.take_dirty(), "routing marks the project changed");
    // A pedal trigger's key and latch (two steps).
    let base = TRIG_BASE + 5 * TRIG_WORDS;
    let tr = &rl.trig[5];
    let k0 = s.data_get(base + 1);
    d.click(tr.key_up.cx(), tr.key_up.cy());
    let k1 = s.data_get(base + 1);
    assert_ne!(k1, k0);
    d.click(tr.latch.cx(), tr.latch.cy());
    let k2 = s.data_get(base + 1);
    assert_ne!(k2, k1);
    undo(&mut d);
    assert_eq!(s.data_get(base + 1), k1, "latch undone");
    undo(&mut d);
    assert_eq!(s.data_get(base + 1), k0, "trigger key undone");
    undo(&mut d);
    assert_eq!(s.data_get(ROUTE_BASE + t), r0, "routing box undone");
    redo(&mut d, false);
    assert_eq!(s.data_get(ROUTE_BASE + t), r1, "routing box redone");
    redo(&mut d, true);
    redo(&mut d, true);
    assert_eq!(s.data_get(base + 1), k2, "trigger redone");
    // SCENES: storing a scene is one step over all its words; a clear too.
    d.go(crate::PAGE_SCENES as usize);
    let sl = ui::scenes_layout(display_rect(ui::SCENES));
    s.set(DARKNESS, 42.0);
    let words = |s: &Shared| -> Vec<u32> {
        (0..SCENE_WORDS)
            .map(|k| s.data_get(6 * SCENE_WORDS + k))
            .collect()
    };
    let w0 = words(&s);
    d.click(sl.store[6].cx(), sl.store[6].cy());
    let w1 = words(&s);
    assert_ne!(w1, w0);
    d.click(sl.clear[6].cx(), sl.clear[6].cy());
    assert_eq!(s.data_get(6 * SCENE_WORDS), 0);
    undo(&mut d);
    assert_eq!(words(&s), w1, "clear undone");
    undo(&mut d);
    assert_eq!(words(&s), w0, "store undone in one step");
    redo(&mut d, false);
    assert_eq!(words(&s), w1, "store redone");
    // The MIDI learn list: a click on a mapping removes it.
    let (_, list) = ui::learn_layout(display_rect(ui::LEARN));
    let m = (2u32 << 16) | DARKNESS as u32;
    s.data_set(LEARN_BASE, m);
    d.ed.tick();
    d.click(list.cx(), list.y + 2.0 + 6.0);
    assert_eq!(s.data_get(LEARN_BASE), 0, "mapping removed");
    undo(&mut d);
    assert_eq!(s.data_get(LEARN_BASE), m, "mapping back");
}

#[test]
fn a_learn_the_audio_thread_finishes_is_one_undo_step_and_dirties() {
    let mut p = instance(SR);
    let s = p.shared.clone();
    let v = defaults();
    let mut h = crate::undo::History::default();
    h.pull(&s);
    // The editor waits for a trigger for channel 3; a pedal (CC 64) comes.
    let base = TRIG_BASE + 2 * TRIG_WORDS;
    let w0 = (s.data_get(base), s.data_get(base + 1));
    s.scope[crate::damb::scope::LEARN_TRIG].set(3.0);
    h.pull(&s);
    render_blocks(
        &mut p,
        &v,
        &[(10, NoteKind::Cc(64, 1.0))],
        512,
        &[256],
        Transport::default(),
    );
    assert_eq!(
        s.scope[crate::damb::scope::LEARN_TRIG].get(),
        0.0,
        "learned"
    );
    let w1 = (s.data_get(base), s.data_get(base + 1));
    assert_ne!(w1, w0);
    // 0.21: the audio thread raises the lock-free flag itself (the
    // editor may be closed by now); no host call from there.
    assert!(s.take_rt_request(), "the wrapper is asked to tell the host");
    assert!(s.take_dirty(), "the learn is a change");
    h.pull(&s);
    assert_eq!(h.len(), (1, 0));
    assert!(s.take_dirty(), "the editor marks the learn as a change");
    assert!(h.undo(&s));
    assert_eq!((s.data_get(base), s.data_get(base + 1)), w0);
    assert!(h.redo(&s));
    assert_eq!((s.data_get(base), s.data_get(base + 1)), w1);
    // A MIDI learn (CC to a target) the same way.
    s.scope[crate::damb::scope::LEARN].set(DARKNESS as f32 + 1.0);
    h.pull(&s);
    render_blocks(
        &mut p,
        &v,
        &[(10, NoteKind::Cc(21, 0.5))],
        512,
        &[256],
        Transport::default(),
    );
    h.pull(&s);
    assert_eq!(h.len(), (2, 0));
    let slot = (0..LEARN_SLOTS)
        .find(|&k| s.data_get(LEARN_BASE + k) != 0)
        .expect("a mapping");
    assert!(h.undo(&s));
    assert_eq!(s.data_get(LEARN_BASE + slot), 0, "mapping undone");
}

#[test]
fn engine_data_changes_are_not_undo_steps_and_do_not_dirty() {
    let mut p = instance(SR);
    let s = p.shared.clone();
    let v = defaults();
    let mut h = crate::undo::History::default();
    h.pull(&s);
    let gen0 = s.data_gen.load(std::sync::atomic::Ordering::Acquire);
    // A program change loads another patch (its scenes and PULSE data).
    render_blocks(
        &mut p,
        &v,
        &[(10, NoteKind::Program(3))],
        4096,
        &[256],
        Transport::default(),
    );
    assert_ne!(
        s.data_gen.load(std::sync::atomic::Ordering::Acquire),
        gen0,
        "the patch changed data words"
    );
    // A saved state loaded by the host.
    let hex = s.data_hex();
    s.set_data_hex(&hex.replace('0', "1"));
    h.pull(&s);
    assert_eq!(h.len(), (0, 0), "no undo steps");
    assert!(!s.take_dirty(), "no dirty request");
}
