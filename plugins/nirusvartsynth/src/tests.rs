//! Tests: silence, block-size independence, the two parts and their
//! routing (zone, channel, latch), Hold and the pedal, the pads, OMEN, the
//! ghost, the shadow's holes, the phantom, sympathy, ducking, no clipping,
//! no infrasound, a return to digital silence (no denormals), the presets
//! (complete, new names, level-matched, distinct, darker than the suite's
//! other pads, the melody above the bed), the editor, the hardware knobs,
//! MIDI learn and the cost.
#[path = "../examples/common/audition.rs"]
mod audition;

use crate::display;
use crate::engine::Engine;
use crate::params::*;
use crate::{editor_spec, NiruSvartSynth, FACTORY, HEIGHT_PX, SCREEN, WIDTH_PX};
use audition::{band_power, centroid, mono, share_below, spectrum, SR};
use niruaudio::gui::Widget;
use niruaudio::plugin::{Note, NoteKind, Plugin, Transport};
use niruaudio::preset::parse_preset;

/// Tests share the cores; the cost test runs alone.
static CORES: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn shared_cores() -> std::sync::RwLockReadGuard<'static, ()> {
    CORES.read().unwrap_or_else(|e| e.into_inner())
}
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn set(v: &mut [f32], key: &str, text: &str) {
    let i = niruaudio::param::find(&PARAMS, key).unwrap_or_else(|| panic!("no {key}"));
    v[i] = PARAMS[i]
        .parse(text)
        .unwrap_or_else(|| panic!("{key} = {text}"));
}

fn with(pairs: &[(&str, &str)]) -> Vec<f32> {
    let mut v = defaults();
    for (k, t) in pairs {
        set(&mut v, k, t);
    }
    v
}

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn on(at: usize, key: u8) -> (usize, Note) {
    on_ch(at, key, 0, 0.8)
}

fn on_ch(at: usize, key: u8, channel: u8, velocity: f32) -> (usize, Note) {
    (
        at,
        Note {
            offset: 0,
            kind: NoteKind::On { key, velocity },
            channel,
        },
    )
}

fn off(at: usize, key: u8) -> (usize, Note) {
    (
        at,
        Note {
            offset: 0,
            kind: NoteKind::Off { key, velocity: 0.0 },
            channel: 0,
        },
    )
}

fn ev(at: usize, kind: NoteKind) -> (usize, Note) {
    (
        at,
        Note {
            offset: 0,
            kind,
            channel: 0,
        },
    )
}

/// Render `n` samples in blocks of the given sizes (cycled), events at
/// absolute sample times.
fn render_blocks(
    e: &mut Engine,
    v: &[f32],
    events: &[(usize, Note)],
    n: usize,
    blocks: &[usize],
) -> (Vec<f32>, Vec<f32>) {
    let mut ev: Vec<(usize, Note)> = events.to_vec();
    ev.sort_by_key(|x| x.0);
    let mut ol = Vec::with_capacity(n);
    let mut or = Vec::with_capacity(n);
    let (mut done, mut k, mut b) = (0usize, 0usize, 0usize);
    let mut l = vec![0.0f32; 8192];
    let mut r = vec![0.0f32; 8192];
    let mut notes = Vec::new();
    let t = Transport::default();
    while done < n {
        let m = blocks[b % blocks.len()].min(n - done);
        b += 1;
        notes.clear();
        while k < ev.len() && ev[k].0 < done + m {
            let mut nt = ev[k].1;
            nt.offset = (ev[k].0.max(done) - done) as u32;
            notes.push(nt);
            k += 1;
        }
        e.process(v, &t, &notes, &mut l[..m], &mut r[..m]);
        e.take_sets(|_, _| {});
        ol.extend_from_slice(&l[..m]);
        or.extend_from_slice(&r[..m]);
        done += m;
    }
    (ol, or)
}

fn render(e: &mut Engine, v: &[f32], events: &[(usize, Note)], n: usize) -> (Vec<f32>, Vec<f32>) {
    render_blocks(e, v, events, n, &[512])
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// Power (dB) in a sixth of an octave around `f`.
fn band_db(x: &[f32], f: f32) -> f32 {
    10.0 * band_power(&spectrum(x), &[f]).max(1e-30).log10() as f32
}

// ------------------------------------------------------------------ basics

#[test]
fn silence_without_notes() {
    let _cores = shared_cores();
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, &defaults(), &[], secs(3.0));
    assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    assert!(!e.sounding());
}

fn busy_patch() -> Vec<f32> {
    with(&[
        ("shadow", "60"),
        ("rot", "40"),
        ("crumble_mix", "40"),
        ("drive", "40"),
        ("ghost", "100"),
        ("ghost_wait", "5 s"),
        ("veil_excite", "Breath"),
        ("wraith_excite", "Scrape"),
        ("sink", "on"),
    ])
}

fn busy_events() -> Vec<(usize, Note)> {
    let mut v = vec![on(0, 38), on(100, 45)];
    for (k, key) in [62u8, 65, 63, 67, 62].iter().enumerate() {
        let at = 2000 + k * 9001;
        v.push(on(at, *key));
        v.push(off(at + 7000, *key));
    }
    v.push(ev(secs(2.0), NoteKind::Cc(1, 0.6)));
    v.push(ev(secs(2.5), NoteKind::Bend(0.4)));
    v
}

#[test]
fn any_block_size_renders_the_same_samples() {
    let _cores = shared_cores();
    let v = busy_patch();
    let n = secs(if RELEASE_BUILD { 9.0 } else { 3.0 });
    let mut a = Engine::new(SR);
    let (al, _) = render_blocks(&mut a, &v, &busy_events(), n, &[512]);
    for blocks in [&[1usize, 7, 64][..], &[33, 4096, 15], &[128]] {
        let mut b = Engine::new(SR);
        let (bl, _) = render_blocks(&mut b, &v, &busy_events(), n, blocks);
        let worst = al
            .iter()
            .zip(&bl)
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(worst < 1e-6, "blocks {blocks:?}: {worst}");
    }
}

#[test]
fn notes_ring_and_fade_back_to_digital_silence() {
    let _cores = shared_cores();
    let v = with(&[
        ("veil_release", "1 s"),
        ("wraith_release", "1 s"),
        ("space_decay", "2 s"),
        ("bbd_feedback", "30"),
        ("ghost", "0"),
    ]);
    let mut e = Engine::new(SR);
    let evs = [on(0, 38), on(0, 62), off(secs(2.0), 38), off(secs(2.0), 62)];
    let (l, r) = render(&mut e, &v, &evs, secs(3.0));
    assert!(db(rms(&mono(&l[..secs(2.0)], &r[..secs(2.0)]))) > -40.0);
    // Then everything dies away: true zeros, no denormals left ringing.
    let (l, r) = render(&mut e, &v, &[], secs(40.0));
    let last = secs(2.0);
    let tail = &l[l.len() - last..];
    assert!(
        tail.iter().chain(&r[r.len() - last..]).all(|x| *x == 0.0),
        "not silent: peak {}",
        peak(tail)
    );
    for x in l.iter().chain(&r) {
        assert!(x.is_finite() && (*x == 0.0 || x.abs() > 1e-30));
    }
}

#[test]
fn the_melody_plays_its_pitch_above_the_split() {
    let _cores = shared_cores();
    let v = with(&[
        ("wraith_object", "Harp Over the Well"),
        ("wraith_excite", "Bow"),
        ("wraith_pressure", "60"),
        ("space", "0"),
        ("shadow", "0"),
        ("bbd_mix", "0"),
        ("phantom", "0"),
        ("sympathy", "0"),
        ("darker", "20"),
    ]);
    for key in [64u8, 69, 76] {
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[on(0, key)], secs(2.0));
        assert!(e.wraith.iter().any(|w| w.active && w.key == key));
        assert!(!e.veil.iter().any(|w| w.active));
        let m = mono(&l[secs(0.8)..], &r[secs(0.8)..]);
        let f = hz(key as f32);
        let at = band_db(&m, f);
        let beside = band_db(&m, f * 1.41);
        assert!(at > beside + 10.0, "key {key}: {at} vs {beside}");
    }
}

#[test]
fn below_the_split_is_the_bed_and_octave_moves_it() {
    let _cores = shared_cores();
    let mut e = Engine::new(SR);
    render(&mut e, &defaults(), &[on(0, 45)], secs(0.2));
    let b = e.veil.iter().find(|w| w.active).expect("a bed voice");
    assert!((b.f0 - hz(45.0)).abs() < 1.0, "{}", b.f0);
    let v = with(&[("veil_octave", "-1")]);
    let mut e = Engine::new(SR);
    render(&mut e, &v, &[on(0, 45)], secs(0.2));
    let b = e.veil.iter().find(|w| w.active).expect("a bed voice");
    assert!((b.f0 - hz(33.0)).abs() < 1.0, "{}", b.f0);
    // The split moves the zone.
    let v = with(&[("split", "C3")]);
    let mut e = Engine::new(SR);
    render(&mut e, &v, &[on(0, 50)], secs(0.2));
    assert!(e.wraith.iter().any(|w| w.active));
}

#[test]
fn the_bed_can_listen_to_its_own_channel() {
    let _cores = shared_cores();
    let v = with(&[("veil_source", "Channel"), ("veil_channel", "3")]);
    let mut e = Engine::new(SR);
    render(
        &mut e,
        &v,
        &[on_ch(0, 72, 2, 0.8), on_ch(0, 40, 0, 0.8)],
        secs(0.2),
    );
    assert!(e.veil.iter().any(|w| w.active && w.key == 72));
    assert!(e.wraith.iter().any(|w| w.active && w.key == 40));
}

#[test]
fn hold_and_the_pedal_keep_the_bed() {
    let _cores = shared_cores();
    for pairs in [&[("hold", "on")][..], &[]] {
        let v = with(pairs);
        let mut e = Engine::new(SR);
        let mut evs = vec![on(0, 38), off(secs(0.5), 38)];
        if pairs.is_empty() {
            evs.insert(0, ev(0, NoteKind::Cc(64, 1.0)));
        }
        render(&mut e, &v, &evs, secs(1.0));
        assert!(e.veil.iter().any(|w| w.active && w.gate), "{pairs:?}");
    }
    // Without either, the bed lets go.
    let mut e = Engine::new(SR);
    render(
        &mut e,
        &defaults(),
        &[on(0, 38), off(secs(0.5), 38)],
        secs(1.0),
    );
    assert!(!e.veil.iter().any(|w| w.active && w.gate));
}

#[test]
fn latch_turns_the_melodys_chord_into_the_bed() {
    let _cores = shared_cores();
    let mut v = with(&[("veil_source", "Latch")]);
    let mut e = Engine::new(SR);
    let evs = [on(0, 62), on(0, 65), on(0, 69), off(secs(0.3), 62)];
    render(&mut e, &v, &evs, secs(0.5));
    assert!(!e.veil.iter().any(|w| w.active));
    set(&mut v, "hold", "on");
    render(&mut e, &v, &[], secs(0.3));
    let held: Vec<u8> = e
        .veil
        .iter()
        .filter(|w| w.active && w.gate)
        .map(|w| w.key)
        .collect();
    assert_eq!(held.len(), 3, "{held:?}");
    set(&mut v, "hold", "off");
    render(&mut e, &v, &[], secs(0.3));
    assert!(!e.veil.iter().any(|w| w.active && w.gate));
}

#[test]
fn the_pads_act_on_the_pad_channel() {
    let _cores = shared_cores();
    let v = defaults();
    let mut e = Engine::new(SR);
    let mut got = Vec::new();
    let pad = |key: u8| on_ch(0, key, 9, 0.9);
    let run = |e: &mut Engine, key: u8, got: &mut Vec<(usize, f32)>| {
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        e.process(&v, &Transport::default(), &[pad(key).1], &mut l, &mut r);
        e.take_sets(|i, x| got.push((i, x)));
    };
    run(&mut e, 36, &mut got);
    assert!(got.contains(&(HOLD, 1.0)), "{got:?}");
    got.clear();
    run(&mut e, 41, &mut got);
    assert!(got.contains(&(VEIL_OBJECT, 1.0)), "{got:?}");
    got.clear();
    run(&mut e, 49, &mut got);
    assert!(got.contains(&(VEIL_OBJECT, 5.0)), "{got:?}");
    got.clear();
    run(&mut e, 38, &mut got);
    assert!(got.contains(&(FREEZE, 1.0)), "{got:?}");
    // No voice was started by a pad.
    assert!(!e.sounding());
    // The pad channel Off: they are notes.
    let v2 = with(&[("pad_ch", "Off")]);
    let mut e = Engine::new(SR);
    render(&mut e, &v2, &[on_ch(0, 40, 9, 0.8)], secs(0.1));
    assert!(e.sounding());
}

#[test]
fn omen_is_dark_and_repeatable() {
    let _cores = shared_cores();
    let mut a = Engine::new(SR);
    let mut b = Engine::new(SR);
    for e in [&mut a, &mut b] {
        e.omen();
        e.omen();
    }
    let mut sa = Vec::new();
    let mut sb = Vec::new();
    a.take_sets(|i, x| sa.push((i, x)));
    b.take_sets(|i, x| sb.push((i, x)));
    assert_eq!(sa, sb);
    assert!(sa.len() >= 30);
    for (i, x) in sa {
        assert!(x >= PARAMS[i].min && x <= PARAMS[i].max);
        if i == DARKER {
            assert!(x >= 45.0, "{x}");
        }
        assert!(![OUTPUT, HOLD, VEIL_SOURCE, PAD_CH].contains(&i));
    }
}

#[test]
fn the_ghost_plays_a_phrase_back_later() {
    let _cores = shared_cores();
    let v = with(&[
        ("ghost", "100"),
        ("ghost_wait", "6 s"),
        ("ghost_forget", "0"),
    ]);
    let mut e = Engine::new(SR);
    let mut evs = Vec::new();
    for (k, key) in [62u8, 65, 67, 70].iter().enumerate() {
        evs.push(on(secs(0.5 * k as f32), *key));
        evs.push(off(secs(0.5 * k as f32 + 0.4), *key));
    }
    render(&mut e, &v, &evs, secs(2.5));
    assert!(e.ghost.remembered() == 0 || e.ghost.next_in(e.now, SR).is_none());
    // The phrase closes after a pause, then waits.
    render(&mut e, &v, &[], secs(3.0));
    assert!(e.ghost.remembered() >= 1);
    let wait = e.ghost.next_in(e.now, SR).expect("a return is due");
    assert!((2.0..12.0).contains(&wait), "{wait}");
    let mut heard = false;
    for _ in 0..40 {
        render(&mut e, &v, &[], secs(0.5));
        if e.ghosts.iter().any(|g| g.active && g.gate) {
            heard = true;
            break;
        }
    }
    assert!(heard, "the ghost never came back");
    // Its notes are from the phrase (or a step below).
    let keys: Vec<u8> = e
        .ghosts
        .iter()
        .filter(|g| g.active)
        .map(|g| g.key)
        .collect();
    assert!(keys.iter().all(|k| (50..=70).contains(k)), "{keys:?}");
}

#[test]
fn the_shadow_has_holes_where_the_notes_are() {
    let _cores = shared_cores();
    let base = [
        ("shadow", "90"),
        ("shadow_tone", "2000"),
        ("shadow_motion", "0"),
        ("veil_depth", "40"),
        ("darker", "20"),
        ("duck", "0"),
    ];
    let run = |carve: &str| {
        let mut v = with(&base);
        set(&mut v, "shadow_carve", carve);
        let mut e = Engine::new(SR);
        e.stems = 8;
        let (l, r) = render(&mut e, &v, &[on(0, 38), on(0, 69)], secs(4.0));
        mono(&l[secs(1.5)..], &r[secs(1.5)..])
    };
    let open = run("0");
    let carved = run("100");
    let at = |x: &[f32]| band_db(x, 440.0);
    let near = |x: &[f32]| band_db(x, 440.0 * 1.5);
    let hole = (at(&open) - at(&carved)) - (near(&open) - near(&carved));
    assert!(hole > 6.0, "hole {hole} dB");
    // And no shadow without notes.
    let mut e = Engine::new(SR);
    let (l, _) = render(&mut e, &with(&base), &[], secs(1.0));
    assert!(l.iter().all(|x| *x == 0.0));
}

#[test]
fn the_phantom_implies_a_root_below_the_bed() {
    let _cores = shared_cores();
    let run = |p: &str| {
        let v = with(&[
            ("phantom", p),
            ("space", "0"),
            ("shadow", "0"),
            ("bbd_mix", "0"),
        ]);
        let mut e = Engine::new(SR);
        e.stems = 1;
        let (l, r) = render(&mut e, &v, &[on(0, 45)], secs(4.0));
        mono(&l[secs(2.0)..], &r[secs(2.0)..])
    };
    let without = run("0");
    let with_ = run("100");
    // Its overtones are the harmonics of the root an octave down (A1 = 55
    // Hz): 3 x 55 = 165 Hz grows, 55 Hz itself stays out of it.
    let h3 = band_db(&with_, 165.0) - band_db(&without, 165.0);
    assert!(h3 > 6.0, "{h3}");
}

#[test]
fn sympathy_makes_the_bed_answer_the_melody() {
    let _cores = shared_cores();
    let run = |s: &str| {
        let v = with(&[
            ("sympathy", s),
            ("space", "0"),
            ("shadow", "0"),
            ("bbd_mix", "0"),
        ]);
        let mut e = Engine::new(SR);
        e.stems = 1;
        let mut evs = Vec::new();
        for k in 0..6 {
            evs.push(on(secs(0.5 * k as f32), 62));
            evs.push(off(secs(0.5 * k as f32 + 0.3), 62));
        }
        let (l, r) = render(&mut e, &v, &evs, secs(4.0));
        rms(&mono(&l, &r))
    };
    // Nothing on the bed's keys: only the sympathetic strings sound.
    let quiet = run("0");
    let loud = run("100");
    assert!(db(loud) > db(quiet) + 10.0, "{} {}", db(loud), db(quiet));
}

#[test]
fn the_returns_and_the_bed_make_room_for_the_melody() {
    let _cores = shared_cores();
    let run = |d: &str, stems: u8| {
        let v = with(&[("duck", d), ("space", "80")]);
        let mut e = Engine::new(SR);
        e.stems = stems;
        let evs = [on(0, 38), on(secs(3.0), 69)];
        let (l, r) = render(&mut e, &v, &evs, secs(5.0));
        mono(&l[secs(3.5)..], &r[secs(3.5)..])
    };
    // The hall's return as a whole.
    let (open, ducked) = (run("0", 16), run("100", 16));
    assert!(
        db(rms(&open)) > db(rms(&ducked)) + 3.0,
        "returns {} {}",
        db(rms(&open)),
        db(rms(&ducked))
    );
    // The bed where the melody sounds (A4 and its octave).
    let (open, ducked) = (run("0", 1), run("100", 1));
    for f in [440.0, 880.0] {
        let d = band_db(&open, f) - band_db(&ducked, f);
        assert!(d > 6.0, "the bed at {f} Hz: {d} dB");
    }
}

#[test]
fn extremes_stay_finite_and_below_full_scale() {
    let _cores = shared_cores();
    let mut v = busy_patch();
    for k in [
        "veil_depth",
        "shadow",
        "rot",
        "space",
        "wraith_body",
        "drive",
        "phantom",
    ] {
        set(&mut v, k, "100");
    }
    set(&mut v, "bbd_feedback", "95");
    set(&mut v, "crumble_feedback", "95");
    set(&mut v, "crumble_mix", "100");
    set(&mut v, "bbd_mix", "100");
    set(&mut v, "output", "12");
    set(&mut v, "freeze", "on");
    let mut evs = busy_events();
    for k in 0..10u8 {
        evs.push(on_ch(secs(0.1 * k as f32), 30 + k * 7, 0, 1.0));
    }
    let mut e = Engine::new(SR);
    let (l, r) = render(
        &mut e,
        &v,
        &evs,
        secs(if RELEASE_BUILD { 12.0 } else { 3.0 }),
    );
    for x in l.iter().chain(&r) {
        assert!(x.is_finite() && x.abs() < 1.0, "{x}");
    }
}

#[test]
fn all_notes_off_hushes_everything() {
    let _cores = shared_cores();
    let v = with(&[("hold", "on")]);
    let mut e = Engine::new(SR);
    render(&mut e, &v, &[on(0, 38), on(0, 62)], secs(0.5));
    let mut got = Vec::new();
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    e.process(
        &v,
        &Transport::default(),
        &[ev(0, NoteKind::AllOff { sound: true }).1],
        &mut l,
        &mut r,
    );
    e.take_sets(|i, x| got.push((i, x)));
    assert!(got.contains(&(HOLD, 0.0)));
    render(&mut e, &with(&[]), &[], secs(0.2));
    assert!(!e.sounding());
}

#[test]
fn a_note_released_while_its_voice_fades_never_hangs() {
    let _cores = shared_cores();
    // Six bed voices sound; a seventh key steals one and is let go (and
    // everything else) before the stolen voice has faded: nothing hangs.
    let v = with(&[]);
    let mut e = Engine::new(SR);
    let mut evs: Vec<_> = [36u8, 38, 40, 41, 43, 45]
        .iter()
        .map(|&k| on(0, k))
        .collect();
    let t = secs(1.0);
    evs.push(on(t, 47));
    evs.push(off(t + 32, 47));
    for k in [36u8, 38, 40, 41, 43, 45] {
        evs.push(off(t + 64, k));
    }
    render(&mut e, &v, &evs, t + 128);
    assert!(e.veil.iter().all(|x| !x.gate), "a gate hangs");
    let (l, _) = render(&mut e, &v, &[], secs(60.0));
    assert!(l[l.len() - 4800..].iter().all(|x| *x == 0.0));
}

// ------------------------------------------------------------------ presets

#[test]
fn presets_are_complete_and_unique() {
    let _cores = shared_cores();
    let mut names = Vec::new();
    let mut cats = Vec::new();
    for text in FACTORY.iter() {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        let mut in_params = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_params = line == "[params]";
                continue;
            }
            if !in_params || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, val) = line.split_once('=').unwrap();
            let k = k.trim();
            let i = niruaudio::param::find(&PARAMS, k).unwrap_or_else(|| panic!("{}: {k}", p.name));
            let val = val.trim().trim_matches('"');
            assert!(PARAMS[i].parse(val).is_some(), "{}: {k} = {val}", p.name);
        }
        assert!(!p.category.is_empty());
        assert!(!names.contains(&p.name), "{}", p.name);
        if cats.last() != Some(&p.category) {
            assert!(!cats.contains(&p.category), "{} is split", p.category);
        }
        assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
        names.push(p.name);
        if !cats.contains(&p.category) {
            cats.push(p.category);
        }
    }
    assert!((48..=64).contains(&FACTORY.len()), "{}", FACTORY.len());
    assert!(cats.len() >= 10, "{cats:?}");
    assert!(names.iter().any(|n| n == crate::APP_FIRST_PRESET));
}

// ------------------------------------------------------------------ names

const STOP: [&str; 15] = [
    "the", "a", "an", "of", "in", "on", "and", "to", "under", "over", "for", "at", "by", "from",
    "with",
];

/// A name's content words: lower case, no articles, no plural s.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace('\'', "")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !STOP.contains(w))
        .map(|w| {
            if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
                w[..w.len() - 1].to_string()
            } else {
                w.to_string()
            }
        })
        .collect()
}

fn lev(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let x = (prev[j + 1] + 1)
                .min(cur[j] + 1)
                .min(prev[j] + usize::from(ca != *cb));
            cur.push(x);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The same name, or close enough to be confused with it.
fn near(a: &str, b: &str) -> bool {
    let (wa, wb) = (words(a), words(b));
    let (na, nb) = (wa.join(" "), wb.join(" "));
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let (sa, sb): (
        std::collections::BTreeSet<&String>,
        std::collections::BTreeSet<&String>,
    ) = (wa.iter().collect(), wb.iter().collect());
    if sa == sb {
        return true;
    }
    let m = na.chars().count().max(nb.chars().count());
    if 1.0 - lev(&na, &nb) as f32 / m as f32 >= 0.8 {
        return true;
    }
    wa.len() >= 2 && wb.len() >= 2 && (sa.is_subset(&sb) || sb.is_subset(&sa))
}

fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target" || n == ".git") {
                continue;
            }
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// Every preset, kit and patch name elsewhere in the repository: preset
/// files' `name = "..."`, the preset sources' `== stem | Name |` lines,
/// and title-case string literals of two to five words in the Rust
/// sources of the other plugins and crates.
fn other_names() -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository");
    let mut files = Vec::new();
    walk(&root.join("plugins"), &mut files);
    walk(&root.join("crates"), &mut files);
    let mut names = std::collections::BTreeSet::new();
    for f in files {
        let path = f.to_string_lossy();
        // Its own files, and NIRUDAW, which names the presets of the
        // plugins it loads (its templates), are not other names.
        if f.strip_prefix(&root).is_ok_and(|p| {
            let p = p.to_string_lossy();
            p.contains("nirusvartsynth") || p.starts_with("crates/nirudaw")
        }) {
            continue;
        }
        let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        match ext {
            "toml" if path.contains("preset") => {
                for line in text.lines() {
                    if let Some(rest) = line.trim().strip_prefix("name") {
                        if let Some(n) = rest.trim().strip_prefix('=') {
                            names.insert(n.trim().trim_matches('"').to_string());
                        }
                    }
                }
            }
            "txt" => {
                for line in text.lines() {
                    if let Some(h) = line.strip_prefix("==") {
                        if let Some(n) = h.split('|').nth(1) {
                            names.insert(n.trim().to_string());
                        }
                    }
                }
            }
            "rs" => {
                for lit in text.split('"').skip(1).step_by(2) {
                    let ws: Vec<&str> = lit.split(' ').collect();
                    let title = (2..=5).contains(&ws.len())
                        && lit.len() <= 34
                        && ws[0].chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && ws.iter().all(|w| {
                            !w.is_empty()
                                && w.chars().all(|c| c.is_ascii_alphabetic() || c == '\'')
                                && (w.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                                    || STOP.contains(w))
                        });
                    if title {
                        names.insert(lit.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    names.into_iter().collect()
}

#[test]
fn every_name_is_new_to_the_suite() {
    let _cores = shared_cores();
    let mut mine: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).name)
        .filter(|n| n != "Init")
        .collect();
    mine.extend(crate::objects::OBJECT_NAMES.iter().map(|s| s.to_string()));
    let others = other_names();
    assert!(others.len() > 500, "found only {} names", others.len());
    let mut bad = Vec::new();
    for n in &mine {
        for o in &others {
            if near(n, o) {
                bad.push(format!("{n} ~ {o}"));
            }
        }
    }
    for i in 0..mine.len() {
        for j in i + 1..mine.len() {
            if near(&mine[i], &mine[j]) {
                bad.push(format!("{} ~ {}", mine[i], mine[j]));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    // The checker itself catches the cases it is for.
    assert!(near("Widow's Veil", "Widows Veil"));
    assert!(near("The Drowned Bell", "Drowned Bells"));
    assert!(near("Iron Lung", "Lung of Iron"));
    assert!(near("Ash Choir", "Ash Choir of the North"));
    assert!(!near("Salt Cistern", "Cistern Mass"));
}

/// What a preset does with the level phrase.
struct Print {
    lufs: f32,
    peak: f32,
    centre: f32,
    sub18: f32,
    low: f32,
    high: f32,
    width: f32,
}

fn fingerprint(values: &[f32]) -> Print {
    let (l, r) = audition::level_render(values);
    let m = mono(&l, &r);
    let s: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
    Print {
        lufs: audition::lufs(&l, &r),
        peak: audition::peak(&l, &r),
        centre: centroid(&m),
        sub18: share_below(&m, 18.0),
        low: share_below(&m, 150.0),
        high: 1.0 - share_below(&m, 700.0),
        width: db(rms(&s)) - db(rms(&m)),
    }
}

#[test]
fn presets_are_level_matched_dark_and_distinct() {
    if !RELEASE_BUILD {
        return;
    }
    let _cores = shared_cores();
    let prints: Vec<(String, Print)> = std::thread::scope(|sc| {
        let hs: Vec<_> = FACTORY
            .iter()
            .map(|t| {
                sc.spawn(move || {
                    let p = parse_preset(&PARAMS, t, true);
                    let f = fingerprint(&p.values);
                    (p.name, f)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (name, f) in &prints {
        eprintln!(
            "{name:28} {:6.1} LUFS  peak {:6.1} dB  centre {:5.0} Hz  <18 Hz {:.5}  <150 Hz {:.2}  >700 Hz {:.3}  width {:+5.1}",
            f.lufs,
            db(f.peak),
            f.centre,
            f.sub18,
            f.low,
            f.high,
            f.width.max(-60.0)
        );
        // The suite's level, no clipping, no infrasound.
        assert!(
            (f.lufs - audition::TARGET_LUFS).abs() < 1.0,
            "{name} {} LUFS",
            f.lufs
        );
        assert!(db(f.peak) < -0.5, "{name} peak {}", db(f.peak));
        assert!(f.sub18 < 0.003, "{name} infrasound {}", f.sub18);
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let (a, b) = (&prints[i].1, &prints[j].1);
            let d = (a.centre.log2() - b.centre.log2()).abs() / 0.12
                + (a.low - b.low).abs() / 0.06
                + (a.high.max(1e-4).log10() - b.high.max(1e-4).log10()).abs() / 0.15
                + (a.width.max(-30.0) - b.width.max(-30.0)).abs() / 2.0;
            assert!(
                d > 0.6,
                "{} and {} sound alike ({d:.2})",
                prints[i].0,
                prints[j].0
            );
        }
    }
}

#[test]
fn the_melody_stands_above_the_bed() {
    if !RELEASE_BUILD {
        return;
    }
    let _cores = shared_cores();
    let margins: Vec<(String, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = FACTORY
            .iter()
            .map(|t| {
                sc.spawn(move || {
                    let p = parse_preset(&PARAMS, t, true);
                    (p.name, audition::masking_margin(&p.values))
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut ms: Vec<f32> = margins.iter().map(|m| m.1).collect();
    ms.sort_by(|a, b| a.total_cmp(b));
    for (n, m) in &margins {
        eprintln!("{n:28} melody {m:+5.1} dB over the rest in its bands");
    }
    let median = ms[ms.len() / 2];
    assert!(median > 6.0, "median margin {median}");
    // Shadow-made presets carve the melody out of the dark: it may sit
    // lower there, never under it.
    for (n, m) in &margins {
        assert!(*m > 0.0, "{n}: the melody drowns ({m:+.1} dB)");
    }
    let d = audition::masking_margin(&defaults());
    assert!(d > 6.0, "defaults {d}");
}

/// The suite's other dark pads on the same notes: the spectral centroid
/// of the level phrase (all its notes played on one part), rendered by
/// `process` in blocks of 512.
fn suite_centroid(mut process: impl FnMut(&[Note], &mut [f32], &mut [f32])) -> f32 {
    let n = secs(audition::SECS);
    let (mut ol, mut or) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    let mut ev: Vec<(usize, NoteKind)> = audition::phrase_events()
        .iter()
        .map(|(t, x)| (secs(*t), *x))
        .collect();
    ev.sort_by_key(|x| x.0);
    let (mut done, mut k) = (0, 0);
    let mut notes = Vec::new();
    while done < n {
        let m = 512.min(n - done);
        notes.clear();
        while k < ev.len() && ev[k].0 < done + m {
            notes.push(Note {
                offset: (ev[k].0 - done) as u32,
                kind: ev[k].1,
                channel: 0,
            });
            k += 1;
        }
        l[..m].fill(0.0);
        r[..m].fill(0.0);
        process(&notes, &mut l[..m], &mut r[..m]);
        ol.extend_from_slice(&l[..m]);
        or.extend_from_slice(&r[..m]);
        done += m;
    }
    centroid(&mono(&audition::tail(&ol), &audition::tail(&or)))
}

fn synth_centroid(file: &str) -> f32 {
    use niruaudio::engines::synth::{params::PARAMS as SP, synth::Synth};
    let path = format!("{}/../nirusynth/presets/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).expect("preset");
    let p = parse_preset(&SP, &text, true);
    let mut s = Synth::new(SR);
    let t = Transport::default();
    suite_centroid(|notes, l, r| s.process(&p.values, &t, 0, notes, l, r))
}

fn scapes_centroid(file: &str) -> f32 {
    use niruaudio::engines::ensemble::{engine::Engine as Ens, params::PARAMS as EP};
    let path = format!(
        "{}/../nirusoundscapes/presets/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).expect("preset");
    let p = parse_preset(&EP, &text, true);
    let mut e = Ens::new(SR);
    suite_centroid(|notes, l, r| e.process(&p.values, notes, l, r))
}

fn own_centroid(name: &str) -> f32 {
    let p = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true))
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no preset {name}"));
    let (l, r) = audition::level_render(&p.values);
    centroid(&mono(&l, &r))
}

#[test]
fn darker_than_the_suites_other_dark_pads() {
    if !RELEASE_BUILD {
        return;
    }
    let _cores = shared_cores();
    let ours: Vec<(&str, f32)> = COMPARE_OURS.iter().map(|n| (*n, own_centroid(n))).collect();
    let mut theirs: Vec<(&str, f32)> = Vec::new();
    for n in COMPARE_SYNTH {
        theirs.push((n, synth_centroid(n)));
    }
    for n in COMPARE_SCAPES {
        theirs.push((n, scapes_centroid(n)));
    }
    for (n, c) in ours.iter().chain(&theirs) {
        eprintln!("{n:28} centroid {c:6.0} Hz");
    }
    let mean = |x: &[(&str, f32)]| x.iter().map(|v| v.1.ln()).sum::<f32>() / x.len() as f32;
    let (a, b) = (mean(&ours).exp(), mean(&theirs).exp());
    eprintln!("NIRUSVARTSYNTH {a:.0} Hz, NIRUSYNTH and NIRUSOUNDSCAPES {b:.0} Hz");
    assert!(a < b * 0.92, "{a} vs {b}");
    let median = |x: &[(&str, f32)]| {
        let mut t: Vec<f32> = x.iter().map(|v| v.1).collect();
        t.sort_by(|p, q| p.total_cmp(q));
        0.5 * (t[(t.len() - 1) / 2] + t[t.len() / 2])
    };
    assert!(median(&ours) < median(&theirs) * 0.92);
}

/// Comparable patches: our Beds (a held bed with a voice above it) and
/// the other instruments' dark pads and drones.
pub const COMPARE_OURS: [&str; 6] = [
    "Lanternless Descent",
    "Brine Under the Chapel",
    "A Floor of Iron Dust",
    "The Shaft Hums Back",
    "Gravel Psalter",
    "Tarred Keel",
];
/// NIRUSYNTH's Cathedral Drone, Abyss Hum and Mourning Veil.
pub const COMPARE_SYNTH: [&str; 3] = [
    "02-cathedral-drone.toml",
    "03-abyss-hum.toml",
    "09-mourning-veil.toml",
];
/// NIRUSOUNDSCAPES' Void Cathedral, Lightless Sea and Catacomb Air.
pub const COMPARE_SCAPES: [&str; 3] = [
    "28-void-cathedral.toml",
    "30-lightless-sea.toml",
    "31-catacomb-air.toml",
];

// ------------------------------------------------------------------ editor

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let _cores = shared_cores();
    for app in [false, true] {
        crate::STANDALONE.store(app, std::sync::atomic::Ordering::Release);
        let spec = editor_spec();
        crate::STANDALONE.store(false, std::sync::atomic::Ordering::Release);
        assert!(spec.width <= 900.0 && spec.height <= 600.0);
        assert_eq!(spec.widgets.len(), spec.widget_page.len());
        let mut used = vec![false; PARAMS.len()];
        let mut boxes: Vec<(f32, f32, f32, f32, String, u8)> = Vec::new();
        for (w, page) in spec.widgets.iter().zip(&spec.widget_page) {
            match w {
                Widget::Knob {
                    param, x, y, size, ..
                } => {
                    used[*param] = true;
                    let r = size * 0.5;
                    let hw = 20.0f32.max(r);
                    boxes.push((
                        x - hw,
                        y - r - 17.0,
                        x + hw,
                        y + r + 16.0,
                        PARAMS[*param].key.into(),
                        *page,
                    ));
                    assert!(
                        x - hw >= 0.0 && x + hw <= WIDTH_PX && y + r + 16.0 <= HEIGHT_PX,
                        "{}",
                        PARAMS[*param].key
                    );
                }
                Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                    used[*param] = true;
                    boxes.push((
                        rect.x,
                        rect.y,
                        rect.right(),
                        rect.bottom(),
                        PARAMS[*param].key.into(),
                        *page,
                    ));
                    assert!(rect.right() <= WIDTH_PX && rect.bottom() <= HEIGHT_PX);
                }
                Widget::Display { rect, id } => {
                    boxes.push((
                        rect.x,
                        rect.y,
                        rect.right(),
                        rect.bottom(),
                        format!("display {id}"),
                        *page,
                    ));
                    assert!(rect.right() <= WIDTH_PX && rect.bottom() <= HEIGHT_PX);
                }
                Widget::Vu { rect, .. } => {
                    boxes.push((
                        rect.x,
                        rect.y,
                        rect.right(),
                        rect.bottom(),
                        "vu".into(),
                        *page,
                    ));
                }
                _ => {}
            }
        }
        let missing: Vec<&str> = used
            .iter()
            .enumerate()
            .filter(|(_, u)| !**u)
            .map(|(i, _)| PARAMS[i].key)
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        let all = niruaudio::gui::editor::ALL_PAGES;
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (&boxes[i], &boxes[j]);
                let shared_page = a.5 == b.5 || a.5 == all || b.5 == all;
                // The SETUP page covers the body on its own page.
                let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
                assert!(!shared_page || !overlap, "{} overlaps {}", a.4, b.4);
            }
        }
    }
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.key);
        assert!(
            !p.help.is_empty() && p.help.len() < 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

#[test]
fn the_screen_has_help_and_short_lines() {
    let _cores = shared_cores();
    let r = SCREEN;
    let mut y = r.y + 4.0;
    while y < r.bottom() - 4.0 {
        let mut x = r.x + 4.0;
        while x < r.right() - 4.0 {
            if let Some(h) = display::help(x - r.x, y - r.y, r) {
                assert!(h.len() < 40, "{h}");
            }
            x += 7.0;
        }
        y += 7.0;
    }
    assert!(display::help(r.w * 0.5, r.h * 0.5, r).is_some());
}

#[test]
fn the_screen_moves_only_while_something_sounds() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruSvartSynth>();
    let mut p = NiruSvartSynth::new(SR, 512, shared.clone());
    let v = defaults();
    let ctx = |notes: &'static [Note]| niruaudio::plugin::Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes,
        block_offset: 0,
        sidechain: None,
    };
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    for _ in 0..10 {
        p.process(&v, &ctx(&[]), &mut l, &mut r);
    }
    let idle = NiruSvartSynth::display_look(0, &shared);
    p.process(&v, &ctx(&[]), &mut l, &mut r);
    assert_eq!(idle, NiruSvartSynth::display_look(0, &shared));
    static ON: [Note; 2] = [
        Note {
            offset: 0,
            kind: NoteKind::On {
                key: 38,
                velocity: 0.8,
            },
            channel: 0,
        },
        Note {
            offset: 0,
            kind: NoteKind::On {
                key: 65,
                velocity: 0.8,
            },
            channel: 0,
        },
    ];
    p.process(&v, &ctx(&ON), &mut l, &mut r);
    let mut looks = Vec::new();
    for _ in 0..200 {
        p.process(&v, &ctx(&[]), &mut l, &mut r);
        looks.push(NiruSvartSynth::display_look(0, &shared));
    }
    looks.dedup();
    assert!(looks.len() > 20, "the screen hardly moves");
}

#[test]
fn the_hardware_knobs_are_the_macros_and_shown() {
    let spec = niruaudio::plugin::editor_spec::<NiruSvartSynth>();
    let knobs = NiruSvartSynth::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, NiruSvartSynth::params(), &spec).unwrap();
    let params: Vec<usize> = knobs.iter().map(|k| k.param).collect();
    let macros: Vec<usize> = crate::layout::MACROS.iter().map(|m| m.0).collect();
    assert_eq!(params, macros);
    assert_eq!(
        params,
        vec![
            VEIL_DEPTH,
            SHADOW,
            ROT,
            SPACE,
            WRAITH_BODY,
            GHOST,
            DRIVE,
            DARKER
        ]
    );
}

#[test]
fn midi_learn_takes_a_controller_and_moves_its_macro() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruSvartSynth>();
    let mut p = NiruSvartSynth::new(SR, 512, shared.clone());
    let v = defaults();
    let mut l = vec![0.0; 128];
    let mut r = vec![0.0; 128];
    let run = |p: &mut NiruSvartSynth, notes: &[Note], l: &mut [f32], r: &mut [f32]| {
        let ctx = niruaudio::plugin::Context {
            transport: Transport::default(),
            shared: &shared,
            sample_rate: SR,
            notes,
            block_offset: 0,
            sidechain: None,
        };
        p.process(&v, &ctx, l, r);
    };
    shared.scope[display::S_LEARN_ARM].set(4.0); // SPACE
    assert!(crate::learn_owns(&shared, 21));
    let cc = |v: f32| Note {
        offset: 0,
        kind: NoteKind::Cc(21, v),
        channel: 0,
    };
    run(&mut p, &[cc(0.2)], &mut l, &mut r);
    assert_eq!(shared.data_get(3), 22);
    assert_eq!(shared.scope[display::S_LEARN_ARM].get(), 0.0);
    assert!(crate::learn_owns(&shared, 21));
    assert!(!crate::learn_owns(&shared, 22));
    run(&mut p, &[cc(1.0)], &mut l, &mut r);
    assert!((p.engine.vals[SPACE] - 100.0).abs() < 0.01);
    assert!(!NiruSvartSynth::presets_load_data());
}

#[test]
fn the_tail_covers_release_space_and_the_ghost() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruSvartSynth>();
    let mut p = NiruSvartSynth::new(SR, 512, shared.clone());
    let v = with(&[("veil_release", "10 s"), ("space_decay", "20 s")]);
    let ctx = niruaudio::plugin::Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let mut l = vec![0.0; 64];
    let mut r = vec![0.0; 64];
    p.process(&v, &ctx, &mut l, &mut r);
    assert!(p.tail_samples() as f32 > 40.0 * SR);
}

// ------------------------------------------------------------------ cost

/// Nanoseconds this thread has run on a CPU (Linux schedstat).
fn thread_cpu_ns() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse().ok()
}

/// Percent of a core, the best of five runs of `len` seconds in blocks
/// of `block` (thread CPU time).
fn cost_of(v: &[f32], evs: &[(usize, Note)], len: f32, block: usize) -> f64 {
    let mut e = Engine::new(SR);
    render_blocks(&mut e, v, evs, secs(1.0), &[block]);
    let mut best = f64::MAX;
    for _ in 0..5 {
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu_ns());
        render_blocks(&mut e, v, &[], secs(len), &[block]);
        let used = match (cpu, thread_cpu_ns()) {
            (Some(a), Some(b)) if b > a => (b - a) as f64 * 1e-9,
            _ => wall.elapsed().as_secs_f64(),
        };
        best = best.min(used / len as f64 * 100.0);
    }
    best
}

#[test]
fn cost_is_within_the_suites_budget() {
    let _alone = CORES.write().unwrap_or_else(|e| e.into_inner());
    let len = if RELEASE_BUILD { 4.0 } else { 0.5 };
    // Everything on: all six bed voices and four melody voices held and
    // bowed (Breath on the bed), the shadow, rot, both echoes, drive.
    let v = with(&[
        ("hold", "on"),
        ("veil_excite", "Breath"),
        ("wraith_excite", "Bow"),
        ("shadow", "70"),
        ("rot", "50"),
        ("crumble_mix", "40"),
        ("drive", "40"),
        ("veil_depth", "100"),
        ("wraith_body", "100"),
    ]);
    let mut full = Vec::new();
    for k in [36u8, 38, 41, 43, 45, 48] {
        full.push(on(0, k));
    }
    for k in [62u8, 65, 69, 72] {
        full.push(on(0, k));
    }
    let idle = cost_of(&v, &[on(0, 38)], len, 128);
    let mut row = Vec::new();
    for block in [64usize, 128] {
        let pct = cost_of(&v, &full, len, block);
        row.push(pct);
        eprintln!("NIRUSVARTSYNTH: ten voices, everything on, {block} frames: {pct:.2} % of a core at 48 kHz");
    }
    let per_voice = (row[1] - idle) / 9.0;
    eprintln!(
        "NIRUSVARTSYNTH: one bed voice and the effects {idle:.2} %, about {per_voice:.2} % a voice"
    );
    if RELEASE_BUILD {
        assert!(row.iter().all(|p| *p < 20.0), "{row:?}");
        assert!(per_voice < 1.5, "{per_voice}");
    }
}
