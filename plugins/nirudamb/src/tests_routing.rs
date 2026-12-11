//! MIDI device routing through the engine, as the standalone app drives it
//! (`Damb::routed`, one word per note from `routing::route_word`): which
//! channels hear which device, what a pedal device may do, and no stuck
//! notes when the routing changes while keys are held.
use crate::params::*;
use crate::routing::{route_word, Routes, SlotMasks, ROUTE_GLOBAL_BIT};
use crate::tests::{defaults, instance};
use crate::NiruDamb;
use niruaudio::plugin::{Note, NoteKind, Transport};

const KEYS_A: u16 = 0;
const KEYS_B: u16 = 1;
const PEDAL: u16 = 2;

/// Every channel audible, the whole keyboard, played while held.
fn values() -> Vec<f32> {
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 0.0;
        v[ch(c, C_SOLO)] = 0.0;
        v[ch(c, C_KEY_LO)] = 0.0;
        v[ch(c, C_KEY_HI)] = 127.0;
        v[ch(c, C_PLAY)] = 0.0;
    }
    v[KS_ZONE] = 0.0;
    v[PC_MODE] = 1.0;
    v
}

/// One block with these notes, each from a port slot through `masks`.
fn block(p: &mut NiruDamb, v: &[f32], masks: &SlotMasks, events: &[(u16, NoteKind)]) {
    let notes: Vec<Note> = events
        .iter()
        .map(|(_, k)| Note {
            offset: 0,
            kind: *k,
            channel: 0,
        })
        .collect();
    for (i, (slot, _)) in events.iter().enumerate() {
        p.damb.routed[i] = route_word(masks.get(*slot), *slot);
    }
    p.damb.nrouted = events.len();
    let mut l = vec![0.0; 256];
    let mut r = vec![0.0; 256];
    p.damb
        .process(v, &Transport::default(), &notes, &mut l, &mut r, &mut []);
}

fn held(p: &NiruDamb) -> [usize; CHANNELS] {
    std::array::from_fn(|c| p.damb.cores[p.damb.active][c].held_count())
}

fn on(k: u8) -> NoteKind {
    NoteKind::On {
        key: k,
        velocity: 0.8,
    }
}

fn off(k: u8) -> NoteKind {
    NoteKind::Off {
        key: k,
        velocity: 0.0,
    }
}

fn masks(routes: &Routes) -> SlotMasks {
    let m = SlotMasks::new();
    m.refresh(
        routes,
        [
            (KEYS_A, "Keys A: Port 1"),
            (KEYS_B, "Keys B: Port 1"),
            (PEDAL, "Pedal: Port 1"),
        ]
        .into_iter(),
    );
    m
}

fn start() -> (NiruDamb, Vec<f32>) {
    let mut p = instance(48000.0);
    let v = values();
    let m = SlotMasks::new();
    for _ in 0..8 {
        block(&mut p, &v, &m, &[]);
    }
    (p, v)
}

#[test]
fn a_device_plays_only_the_channels_routed_to_it() {
    let (mut p, v) = start();
    let mut r = Routes::default();
    r.set("Keys A: Port 1", 0b000001);
    r.set("Keys B: Port 1", 0b000110);
    let m = masks(&r);
    block(&mut p, &v, &m, &[(KEYS_A, on(60))]);
    assert_eq!(held(&p), [1, 0, 0, 0, 0, 0]);
    block(&mut p, &v, &m, &[(KEYS_B, on(64))]);
    assert_eq!(held(&p), [1, 1, 1, 0, 0, 0]);
    block(&mut p, &v, &m, &[(KEYS_A, off(60)), (KEYS_B, off(64))]);
    assert_eq!(held(&p), [0; CHANNELS]);
    // A device never routed plays everything, as before 0.19.
    let m = masks(&Routes::default());
    block(&mut p, &v, &m, &[(KEYS_A, on(60))]);
    assert_eq!(held(&p), [1; CHANNELS]);
    block(&mut p, &v, &m, &[(KEYS_A, off(60))]);
    assert_eq!(held(&p), [0; CHANNELS]);
}

#[test]
fn a_pedal_sustains_and_changes_patches_only_where_it_is_routed() {
    let (mut p, v) = start();
    let mut r = Routes::default();
    r.set("Keys A: Port 1", 0b000011);
    // The pedal: global controls only.
    r.set("Pedal: Port 1", ROUTE_GLOBAL_BIT);
    let m = masks(&r);
    // Its sustain does not hold the keyboard's channels...
    block(
        &mut p,
        &v,
        &m,
        &[(PEDAL, NoteKind::Cc(64, 1.0)), (KEYS_A, on(60))],
    );
    assert_eq!(held(&p), [1, 1, 0, 0, 0, 0]);
    block(&mut p, &v, &m, &[(KEYS_A, off(60))]);
    assert_eq!(held(&p), [0; CHANNELS], "sustain from an unrouted pedal");
    block(&mut p, &v, &m, &[(PEDAL, NoteKind::Cc(64, 0.0))]);
    // Routed to channel 1 as well, the pedal sustains channel 1 only.
    r.set("Pedal: Port 1", ROUTE_GLOBAL_BIT | 1);
    let m = masks(&r);
    block(
        &mut p,
        &v,
        &m,
        &[(PEDAL, NoteKind::Cc(64, 1.0)), (KEYS_A, on(60))],
    );
    block(&mut p, &v, &m, &[(KEYS_A, off(60))]);
    assert_eq!(held(&p), [1, 0, 0, 0, 0, 0], "channel 1 sustained");
    block(&mut p, &v, &m, &[(PEDAL, NoteKind::Cc(64, 0.0))]);
    assert_eq!(held(&p), [0; CHANNELS], "the pedal let go");
    // The keyboard is not routed to the global controls: its program
    // change does nothing; the pedal's picks the patch.
    let p0 = p.damb.vals[PATCH];
    block(&mut p, &v, &m, &[(KEYS_A, NoteKind::Program(3))]);
    assert_eq!(p.damb.vals[PATCH], p0);
    block(&mut p, &v, &m, &[(PEDAL, NoteKind::Program(3))]);
    assert_eq!(p.damb.vals[PATCH], 3.0);
    assert_ne!(p0, 3.0);
}

#[test]
fn routing_changed_while_keys_are_held_leaves_nothing_stuck() {
    let (mut p, v) = start();
    let mut r = Routes::default();
    r.set("Keys A: Port 1", 0b000001);
    block(
        &mut p,
        &v,
        &masks(&r),
        &[(KEYS_A, on(60)), (KEYS_A, on(67))],
    );
    assert_eq!(held(&p), [2, 0, 0, 0, 0, 0]);
    // Moved to channels 3 and 4 while held: the offs still reach 1.
    r.set("Keys A: Port 1", 0b001100);
    let m = masks(&r);
    block(&mut p, &v, &m, &[(KEYS_A, off(60)), (KEYS_A, off(67))]);
    assert_eq!(held(&p), [0; CHANNELS]);
    // Now they play 3 and 4.
    block(&mut p, &v, &m, &[(KEYS_A, on(60))]);
    assert_eq!(held(&p), [0, 0, 1, 1, 0, 0]);
    // Two devices on the same key of the same channel: the second takes
    // it over, the first one's off does not end it, the second's does.
    r.set("Keys B: Port 1", 0b000100);
    let m = masks(&r);
    block(&mut p, &v, &m, &[(KEYS_B, on(60))]);
    block(&mut p, &v, &m, &[(KEYS_A, off(60))]);
    assert_eq!(held(&p), [0, 0, 1, 0, 0, 0]);
    block(&mut p, &v, &m, &[(KEYS_B, off(60))]);
    assert_eq!(held(&p), [0; CHANNELS]);
}
