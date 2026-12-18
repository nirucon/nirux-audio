#![allow(clippy::needless_range_loop)]
use super::*;
use niruaudio::plugin::{new_shared, Note, NoteKind, Transport};

const SR: f32 = 48000.0;

/// Tests that time themselves by the clock (the cost tests) and tests that
/// keep every core busy take turns, so one never measures the other.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn instance(sr: f32) -> NiruDamb {
    let shared = new_shared::<NiruDamb>();
    let mut p = NiruDamb::new(sr, 1024, shared);
    // The editor tests switch the app on for a while (a global): the
    // engine tests are always the plugin.
    p.damb.standalone = false;
    p
}

pub(crate) fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn on(key: u8, vel: f32) -> NoteKind {
    NoteKind::On { key, velocity: vel }
}

fn off(key: u8) -> NoteKind {
    NoteKind::Off { key, velocity: 0.0 }
}

/// Render `n` samples in blocks, with notes at sample positions.
pub(crate) fn render_blocks(
    p: &mut NiruDamb,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
    blocks: &[usize],
    t: Transport,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut bi = 0;
    let mut notes: Vec<Note> = Vec::new();
    while pos < n {
        let len = blocks[bi % blocks.len()].min(n - pos);
        bi += 1;
        let end = pos + len;
        notes.clear();
        for (at, kind) in events {
            if *at >= pos && *at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind: *kind,
                    channel: 0,
                });
            }
        }
        let mut tt = t;
        if let Some(b) = t.beats {
            tt.beats = Some(b + pos as f64 / SR as f64 * t.bpm() / 60.0);
        }
        p.damb
            .process(v, &tt, &notes, &mut l[pos..end], &mut r[pos..end], &mut []);
        pos = end;
    }
    (l, r)
}

pub(crate) fn render(
    p: &mut NiruDamb,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    render_blocks(p, v, events, n, &[256], Transport::default())
}

pub(crate) fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

/// Only channel `c` playing, as source `src` voice `voice`.
fn solo_values(c: usize, src: usize, voice: usize) -> Vec<f32> {
    let mut v = defaults();
    for k in 0..CHANNELS {
        v[ch(k, C_MUTE)] = if k == c { 0.0 } else { 1.0 };
    }
    v[ch(c, C_SOURCE)] = src as f32;
    v[ch(c, C_VOICE)] = voice as f32;
    v[ch(c, C_ATTACK)] = 200.0;
    v
}

#[test]
fn silence_without_notes() {
    let mut p = instance(SR);
    let v = defaults();
    let (l, r) = render(&mut p, &v, &[], 48000);
    assert!(
        peak(&l) < 1e-4 && peak(&r) < 1e-4,
        "{} {}",
        peak(&l),
        peak(&r)
    );
}

#[test]
fn every_source_and_voice_sounds() {
    let mut report = String::new();
    let mut bad = Vec::new();
    for src in 0..SRC_SAMPLE {
        for voice in 0..6 {
            let mut p = instance(SR);
            let v = solo_values(0, src, voice);
            let n = (SR * 4.0) as usize;
            let (l, r) = render(&mut p, &v, &[(0, on(48, 0.8)), (n / 2, off(48))], n);
            assert!(l.iter().chain(r.iter()).all(|s| s.is_finite()));
            let body = rms(&l[n / 4..n / 2]);
            let pk = peak(&l).max(peak(&r));
            report += &format!(
                "{:8} {:12} rms {:6.1} dB peak {:6.1} dB\n",
                SOURCES[src],
                VOICE_NAMES[src][voice],
                db(body),
                db(pk)
            );
            let sparse = src == SRC_TEXTURE && voice == 3;
            if (!sparse && db(body) < -45.0) || db(pk) < -40.0 || pk > 1.01 {
                bad.push(format!("{} {}", SOURCES[src], VOICE_NAMES[src][voice]));
            }
        }
    }
    eprintln!("{report}");
    assert!(bad.is_empty(), "silent or clipping: {bad:?}");
}

/// Writes WAVs to listen to (NIRUDAMB_LISTEN=dir).
#[test]
fn listen() {
    let Ok(dir) = std::env::var("NIRUDAMB_LISTEN") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    for src in 0..SRC_SAMPLE {
        for voice in 0..6 {
            let mut p = instance(SR);
            let mut v = solo_values(0, src, voice);
            v[ch(0, C_ATTACK)] = 1500.0;
            let n = (SR * 10.0) as usize;
            let ev = [
                (0, on(43, 0.8)),
                (SR as usize * 3, on(50, 0.7)),
                (SR as usize * 6, off(43)),
                (SR as usize * 6, off(50)),
            ];
            let (l, r) = render(&mut p, &v, &ev, n);
            let name = format!("{}-{}-{}.wav", src, SOURCES[src], VOICE_NAMES[src][voice])
                .replace(' ', "_");
            std::fs::write(
                dir.join(name),
                niruaudio::wav::write(SR as u32, 16, false, &[l, r]),
            )
            .unwrap();
        }
    }
    for (i, t) in FACTORY.iter().enumerate() {
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        let mut p = instance(SR);
        if let Some(d) = &pr.data {
            p.shared.set_data_hex(d);
        }
        let n = (SR * 20.0) as usize;
        let ev = [
            (0, on(36, 0.8)),
            (0, on(43, 0.7)),
            (SR as usize * 4, on(48, 0.7)),
            (SR as usize * 12, off(36)),
            (SR as usize * 12, off(43)),
            (SR as usize * 12, off(48)),
        ];
        let (l, r) = render(&mut p, &pr.values, &ev, n);
        let name = format!("preset-{:02}-{}.wav", i + 1, pr.name).replace(' ', "_");
        std::fs::write(
            dir.join(name),
            niruaudio::wav::write(SR as u32, 16, false, &[l, r]),
        )
        .unwrap();
    }
}

// ------------------------------------------------------------------ helpers

const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()))
}

fn preset_values(name: &str) -> (Vec<f32>, Option<String>) {
    for t in FACTORY.iter() {
        let p = niruaudio::preset::parse_preset(&PARAMS, t, true);
        if p.name == name {
            return (p.values, p.data);
        }
    }
    panic!("no preset {name}");
}

fn with_preset(name: &str) -> (NiruDamb, Vec<f32>) {
    let (v, d) = preset_values(name);
    let p = instance(SR);
    p.shared.apply(&v, name, false);
    if let Some(d) = d {
        p.shared.set_data_hex(&d);
    }
    (p, v)
}

fn held(p: &NiruDamb, c: usize) -> f32 {
    p.shared.scope[damb::scope::CH + c * damb::scope::CH_STRIDE + 2].get()
}

fn chord(at: usize, keys: &[u8]) -> Vec<(usize, NoteKind)> {
    keys.iter().map(|k| (at, on(*k, 0.8))).collect()
}

fn release(at: usize, keys: &[u8]) -> Vec<(usize, NoteKind)> {
    keys.iter().map(|k| (at, off(*k))).collect()
}

/// Counts heap allocations per thread, to check the audio path.
pub(crate) mod alloc_count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    struct Counting;

    // SAFETY: forwards to the system allocator; the counter is a
    // const-initialised thread-local Cell.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.realloc(p, l, n)
        }
    }

    #[global_allocator]
    static A: Counting = Counting;

    pub fn this_thread() -> u64 {
        COUNT.with(|c| c.get())
    }
}

// ------------------------------------------------------------------ playing

#[test]
fn any_block_size_renders_the_same_samples() {
    let (mut a, v) = with_preset("Blood Altar");
    let (mut b, _) = with_preset("Blood Altar");
    let mut ev = chord(100, &[36, 43, 48]);
    ev.push((secs(0.5), on(2, 0.9))); // keyswitch: scene 3
    ev.extend(release(secs(1.5), &[36, 43, 48]));
    let t = Transport {
        playing: true,
        tempo: 90.0,
        beats: Some(0.0),
        ..Default::default()
    };
    let (la, ra) = render_blocks(&mut a, &v, &ev, secs(2.5), &[256], t);
    let (lb, rb) = render_blocks(&mut b, &v, &ev, secs(2.5), &[17, 64, 333, 1, 1024], t);
    assert!(la.iter().any(|s| s.abs() > 1e-3));
    // The same sound (control changes land on the same 64-sample grid;
    // only rounding inside a split chunk differs).
    let diff: Vec<f32> = la
        .iter()
        .zip(&lb)
        .chain(ra.iter().zip(&rb))
        .map(|(a, b)| a - b)
        .collect();
    let sig: Vec<f32> = la.iter().chain(&ra).cloned().collect();
    let d = db(rms(&diff)) - db(rms(&sig));
    eprintln!("block sizes differ {d:.1} dB below the signal");
    assert!(d < -80.0, "{d}");
}

#[test]
fn every_sample_rate_stays_finite_and_below_full_scale() {
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        let (v, d) = preset_values("Black Mass Drone");
        let mut p = instance(sr);
        p.shared.apply(&v, "x", false);
        if let Some(d) = d {
            p.shared.set_data_hex(&d);
        }
        let n = (sr * 3.0) as usize;
        let ev: Vec<_> = [24u8, 31, 36, 43, 48, 60, 72, 84]
            .iter()
            .map(|k| (0, on(*k, 1.0)))
            .collect();
        let mut v2 = v.clone();
        for c in 0..CHANNELS {
            v2[ch(c, C_MUTE)] = 0.0;
            v2[ch(c, C_LEVEL)] = 6.0;
            v2[ch(c, C_DRIVE)] = 100.0;
        }
        v2[DIST] = 100.0;
        v2[MASTER] = 6.0;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let notes: Vec<Note> = ev
            .iter()
            .map(|(at, k)| Note {
                offset: *at as u32,
                kind: *k,
                channel: 0,
            })
            .collect();
        let mut pos = 0;
        let mut first = true;
        while pos < n {
            let end = (pos + 512).min(n);
            let ns: &[Note] = if first { &notes } else { &[] };
            first = false;
            p.damb.process(
                &v2,
                &Transport::default(),
                ns,
                &mut l[pos..end],
                &mut r[pos..end],
                &mut [],
            );
            pos = end;
        }
        assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{sr}");
        let pk = peak(&l).max(peak(&r));
        assert!(pk <= 0.98, "{sr}: peak {pk}");
        assert!(pk > 0.1, "{sr}: peak {pk}");
    }
}

#[test]
fn key_ranges_split_the_keyboard() {
    let mut v = solo_values(0, SRC_DRONE, 0);
    v[ch(0, C_KEY_HI)] = 47.0; // B2
    let mut p = instance(SR);
    let (l, _) = render(&mut p, &v, &[(0, on(60, 0.8))], secs(1.5));
    assert!(
        peak(&l) < 1e-4,
        "a key above the range sounds: {}",
        peak(&l)
    );
    let mut p = instance(SR);
    let (l, _) = render(&mut p, &v, &[(0, on(40, 0.8))], secs(1.5));
    assert!(peak(&l) > 1e-3);
}

fn level_after(v: &[f32], ev: &[(usize, NoteKind)], at: f32) -> f32 {
    let mut p = instance(SR);
    let (l, _) = render(&mut p, v, ev, secs(at + 0.5));
    db(rms(&l[secs(at)..]))
}

#[test]
fn gate_latch_and_one_shot_play_as_named() {
    let mut v = solo_values(0, SRC_DRONE, 0);
    v[ch(0, C_ATTACK)] = 50.0;
    v[ch(0, C_RELEASE)] = 300.0;
    v[ch(0, C_SEND_A)] = 0.0;
    v[ch(0, C_SEND_B)] = 0.0;
    let ev = [(0, on(48, 0.8)), (secs(1.0), off(48))];
    // Gate: gone after the release.
    assert!(level_after(&v, &ev, 3.0) < -70.0);
    // Latch: still playing after the key is up; the next press stops it.
    v[ch(0, C_PLAY)] = 1.0;
    assert!(level_after(&v, &ev, 3.0) > -40.0);
    let ev2 = [
        (0, on(48, 0.8)),
        (secs(1.0), off(48)),
        (secs(1.5), on(48, 0.8)),
        (secs(1.6), off(48)),
    ];
    assert!(level_after(&v, &ev2, 4.0) < -70.0);
    // One-shot: plays its attack and releases by itself.
    v[ch(0, C_PLAY)] = 2.0;
    let ev3 = [(0, on(48, 0.8)), (secs(0.01), off(48))];
    let mut p = instance(SR);
    let (l, _) = render(&mut p, &v, &ev3, secs(3.0));
    assert!(peak(&l[..secs(0.5)]) > 1e-3);
    assert!(db(rms(&l[secs(2.5)..])) < -70.0);
}

#[test]
fn the_sustain_pedal_holds_until_it_lifts() {
    let mut v = solo_values(0, SRC_DRONE, 0);
    v[ch(0, C_ATTACK)] = 50.0;
    v[ch(0, C_RELEASE)] = 300.0;
    v[ch(0, C_SEND_A)] = 0.0;
    v[ch(0, C_SEND_B)] = 0.0;
    let ped = |on_: bool| NoteKind::Cc(64, if on_ { 1.0 } else { 0.0 });
    let ev = [(0, ped(true)), (10, on(48, 0.8)), (secs(0.5), off(48))];
    assert!(level_after(&v, &ev, 2.0) > -40.0);
    let ev2 = [
        (0, ped(true)),
        (10, on(48, 0.8)),
        (secs(0.5), off(48)),
        (secs(1.0), ped(false)),
    ];
    assert!(level_after(&v, &ev2, 3.0) < -70.0);
}

#[test]
fn keyswitches_pick_scenes_and_mute_channels() {
    let (mut p, v) = with_preset("Blood Altar");
    // C-1 + 2: scene 3. C-1 + 12: mute channel 1.
    let ev = [
        (0, on(2, 0.9)),
        (100, off(2)),
        (200, on(12, 0.9)),
        (300, off(12)),
    ];
    render(&mut p, &v, &ev, 4096);
    assert_eq!(p.shared.get(SCENE), 2.0);
    assert_eq!(p.shared.get(ch(0, C_MUTE)), 1.0);
    // Keyswitches make no sound of their own.
    let (mut p, v) = with_preset("Blood Altar");
    let (l, _) = render(&mut p, &v, &ev, secs(1.0));
    assert!(peak(&l) < 1e-4);
}

#[test]
fn a_scene_morphs_over_its_bars() {
    let (mut p, mut v) = with_preset("Blood Altar");
    v[MORPH] = 3.0; // 1 bar
    let t = Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(0.0),
        ..Default::default()
    };
    // Scene 3 raises Darkness from 55 to 70 over one bar (2 s).
    let mut v2 = v.clone();
    v2[SCENE] = 2.0;
    render_blocks(&mut p, &v, &[], 4800, &[480], t);
    render_blocks(&mut p, &v2, &[], secs(1.0), &[480], t);
    let mid = p.shared.get(DARKNESS);
    assert!(mid > 56.0 && mid < 69.0, "halfway {mid}");
    render_blocks(&mut p, &v2, &[], secs(1.5), &[480], t);
    assert!((p.shared.get(DARKNESS) - 70.0).abs() < 0.01);
    assert_eq!(
        p.shared.get(ch(4, C_MUTE)),
        0.0,
        "scene 3 unmutes channel 5"
    );
}

#[test]
fn a_program_change_switches_the_patch() {
    let (mut p, v) = with_preset("Blood Altar");
    render(&mut p, &v, &[(0, NoteKind::Program(5))], 4096);
    assert_eq!(p.shared.get(PATCH), 5.0);
    let (want, _) = preset_values("Event Horizon");
    assert_eq!(p.shared.get(ch(0, C_SOURCE)), want[ch(0, C_SOURCE)]);
    assert_eq!(p.shared.get(DARKNESS), want[DARKNESS]);
}

/// Patch and scene changes as fast as a player can make them, while
/// notes play: no clicks, no gaps, no stuck notes, nothing allocated.
#[test]
fn rapid_patch_and_scene_changes_stay_clean() {
    let len = if RELEASE_BUILD { 24.0 } else { 6.0 };
    let (mut p, v) = with_preset("Init");
    let mut ev = Vec::new();
    let mut t = 0.3;
    let mut k = 0usize;
    while t < len - 2.0 {
        let at = secs(t);
        let key = 36 + (k % 24) as u8;
        ev.push((at, on(key, 0.8)));
        ev.push((at + secs(0.4), off(key)));
        match k % 4 {
            0 => ev.push((at + secs(0.05), NoteKind::Program((k / 4 % 6) as u8 + 1))),
            1 => ev.push((at + secs(0.05), on((k % 8) as u8, 0.9))),
            2 => ev.push((at + secs(0.05), on(10 + (k % 2) as u8, 0.9))),
            _ => ev.push((at + secs(0.05), on(8 + (k % 2) as u8, 0.9))),
        }
        t += 0.17;
        k += 1;
    }
    // A chord held all the way through.
    ev.extend(chord(secs(0.1), &[48, 55]));
    ev.extend(release(secs(len - 2.0), &[48, 55]));
    ev.sort_by_key(|e| e.0);
    let tr = Transport {
        playing: true,
        tempo: 100.0,
        beats: Some(0.0),
        ..Default::default()
    };
    // Warm up so the first allocations (none expected) are out of the way.
    render_blocks(&mut p, &v, &[], 4096, &[256], tr);
    let mut l = vec![0.0; secs(len)];
    let mut r = vec![0.0; secs(len)];
    let mut notes: Vec<Note> = Vec::with_capacity(256);
    let before = alloc_count::this_thread();
    let mut pos = 0;
    let mut ei = 0;
    let n = l.len();
    while pos < n {
        let end = (pos + 256).min(n);
        notes.clear();
        while ei < ev.len() && ev[ei].0 < end {
            notes.push(Note {
                offset: (ev[ei].0.max(pos) - pos) as u32,
                kind: ev[ei].1,
                channel: 0,
            });
            ei += 1;
        }
        let mut tt = tr;
        tt.beats = Some(pos as f64 / SR as f64 * 100.0 / 60.0);
        let a0 = alloc_count::this_thread();
        p.damb
            .process(&v, &tt, &notes, &mut l[pos..end], &mut r[pos..end], &mut []);
        if alloc_count::this_thread() != a0 {
            eprintln!(
                "allocation in the block at {pos}: {:?}",
                notes.iter().map(|n| n.kind).collect::<Vec<_>>()
            );
        }
        pos = end;
    }
    let allocs = alloc_count::this_thread() - before;
    assert_eq!(allocs, 0, "the audio path allocated {allocs} times");
    assert!(l.iter().chain(&r).all(|s| s.is_finite()));
    assert!(peak(&l).max(peak(&r)) < 0.99);
    // Gaps: every 50 ms window while the chord is held has sound.
    let quiet = l[secs(2.0)..secs(len - 2.0)]
        .chunks(secs(0.05))
        .map(|w| db(rms(w)))
        .fold(0.0f32, f32::min);
    assert!(quiet > -50.0, "a gap: {quiet} dB");
    // Clicks: no step steeper than what the patches make when held still.
    let mut natural = 0.0f32;
    for name in [
        "Init",
        "Blood Altar",
        "Bone Procession",
        "Ossuary Rite",
        "Black Mass Drone",
        "Event Horizon",
        "Sunless Void",
    ] {
        let (mut q, v) = with_preset(name);
        let mut ev = chord(0, &[48, 55]);
        ev.extend(chord(secs(0.5), &[36, 43, 60]));
        let (a, b) = render(&mut q, &v, &ev, secs(4.0));
        natural = natural
            .max(max_jump(&a[secs(2.0)..]))
            .max(max_jump(&b[secs(2.0)..]));
    }
    let jump = max_jump(&l).max(max_jump(&r));
    eprintln!("rapid changes: steepest step {jump:.4}, held patches {natural:.4}, quietest window {quiet:.1} dB");
    assert!(jump < 1.5 * natural + 0.002, "a click: {jump} vs {natural}");
    // Stuck notes: everything released and silent at last.
    let mut tail = 0.0f32;
    for _ in 0..((if RELEASE_BUILD { 75.0 } else { 40.0 }) * SR / 4096.0) as usize {
        let mut a = vec![0.0; 4096];
        let mut b = vec![0.0; 4096];
        p.damb
            .process(&v, &Transport::default(), &[], &mut a, &mut b, &mut []);
        tail = peak(&a).max(peak(&b));
    }
    for c in 0..CHANNELS {
        assert_eq!(held(&p, c), 0.0, "channel {} holds notes", c + 1);
    }
    // A stuck note stays loud; the reverb and released notes die away
    // (-60 dB is far below any held note, and holds in a debug build
    // that listens for 40 s instead of 75).
    assert!(tail < 1e-3, "still sounding: {tail}");
}

#[test]
fn panic_stops_everything() {
    let (mut p, v) = with_preset("Blood Altar");
    render(&mut p, &v, &chord(0, &[36, 48, 55]), secs(2.0));
    p.damb.panic_pending = true;
    render(&mut p, &v, &[], secs(0.1));
    for c in 0..CHANNELS {
        assert_eq!(held(&p, c), 0.0);
    }
}

#[test]
fn midi_learn_maps_a_controller() {
    let (mut p, v) = with_preset("Init");
    // Learn CC 20 for Darkness: the editor arms it, the next CC takes it.
    p.shared.scope[damb::scope::LEARN].set((DARKNESS + 1) as f32);
    let cc = |n: u8, x: f32| NoteKind::Cc(n, x);
    render(&mut p, &v, &[(0, cc(20, 0.5))], 1024);
    assert_eq!(p.shared.scope[damb::scope::LEARN].get(), 0.0);
    render(&mut p, &v, &[(0, cc(20, 1.0))], 1024);
    assert!(
        (p.shared.get(DARKNESS) - 100.0).abs() < 0.5,
        "{}",
        p.shared.get(DARKNESS)
    );
    // A patch change keeps the learned controller.
    render(&mut p, &v, &[(0, NoteKind::Program(3))], 1024);
    render(&mut p, &v, &[(0, cc(20, 0.0))], 1024);
    assert!(p.shared.get(DARKNESS) < 0.5);
}

#[test]
fn the_midi_channel_filter_ignores_other_channels() {
    let mut v = solo_values(0, SRC_DRONE, 0);
    v[MIDI_CH] = 3.0; // channel 3
    let mut p = instance(SR);
    let notes = [Note {
        offset: 0,
        kind: on(48, 0.8),
        channel: 0,
    }];
    let mut l = vec![0.0; secs(1.0)];
    let mut r = vec![0.0; secs(1.0)];
    p.damb
        .process(&v, &Transport::default(), &notes, &mut l, &mut r, &mut []);
    assert!(peak(&l) < 1e-4);
    let notes = [Note {
        offset: 0,
        kind: on(48, 0.8),
        channel: 2,
    }];
    p.damb
        .process(&v, &Transport::default(), &notes, &mut l, &mut r, &mut []);
    assert!(peak(&l) > 1e-3);
}

#[test]
fn own_outputs_carry_their_channel() {
    let mut v = solo_values(1, SRC_CHOIR, 0);
    v[ch(1, C_OUT)] = 2.0; // own output only
    let mut p = instance(SR);
    let n = secs(1.0);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut aux: Vec<Vec<f32>> = vec![vec![0.0; n]; 12];
    let notes = [Note {
        offset: 0,
        kind: on(48, 0.8),
        channel: 0,
    }];
    {
        let mut it = aux.iter_mut();
        let mut buses: Vec<(&mut [f32], &mut [f32])> = Vec::new();
        while let (Some(a), Some(b)) = (it.next(), it.next()) {
            buses.push((&mut a[..], &mut b[..]));
        }
        p.damb.process(
            &v,
            &Transport::default(),
            &notes,
            &mut l,
            &mut r,
            &mut buses,
        );
    }
    assert!(peak(&aux[2]) > 1e-3, "channel 2's own output is silent");
    assert!(peak(&aux[0]) < 1e-6);
    // The main mix has no dry choir (only what the sends return).
    assert!(rms(&l) < 0.5 * rms(&aux[2]), "{} {}", rms(&l), rms(&aux[2]));
}

// ------------------------------------------------------------------ presets

#[test]
fn presets_are_complete_and_unique() {
    let mut names = Vec::new();
    let mut cats: Vec<String> = Vec::new();
    for text in FACTORY.iter() {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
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
            assert!(!PARAMS[i].keep, "{}: {k} belongs to the rig", p.name);
            let val = val.trim().trim_matches('"');
            assert!(PARAMS[i].parse(val).is_some(), "{}: {k} = {val}", p.name);
        }
        // Scene 1 is stored (the data line from examples/scenes.rs) and
        // matches the patch.
        let data = p
            .data
            .clone()
            .unwrap_or_else(|| panic!("{}: no scenes", p.name));
        // Patches whose scenes set 0.19 rows carry the data up to its end
        // (0.20), patches with PULSE patterns up to those rows.
        let scene2 = text
            .lines()
            .take_while(|l| !l.starts_with('['))
            .filter(|l| l.starts_with("scene"))
            .flat_map(|l| l.split('"').nth(1).unwrap_or("").split_whitespace())
            .filter_map(|item| item.split_once('='))
            .filter_map(|(k, _)| niruaudio::param::find(&PARAMS, k))
            .any(|i| SCENE2_IDS.contains(&i));
        // (0.22's DESCENT and gesture words are left out: a patch
        // without them has the factory mapping and no gestures.)
        let want = if scene2 {
            DATA_021_LEN
        } else if text.contains("pulse_scenes") {
            SCENE2_BASE
        } else {
            LEARN_BASE
        };
        assert_eq!(data.len(), want * 8, "{}", p.name);
        let word = |i: usize| u32::from_str_radix(&data[i * 8..i * 8 + 8], 16).unwrap();
        assert_eq!(word(0), 1, "{}: scene 1", p.name);
        for (k, id) in SCENE_IDS.iter().enumerate() {
            assert_eq!(
                f32::from_bits(word(1 + k)),
                p.values[*id],
                "{}: {}",
                p.name,
                PARAMS[*id].key
            );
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
    assert!((25..=60).contains(&FACTORY.len()));
    for c in [
        "Ritual",
        "Void",
        "Cosmic",
        "Noir",
        "Industrial",
        "Cathedral",
        "Arctic",
        "Live sets",
        "Effects",
        "Pulse",
    ] {
        assert!(cats.iter().any(|x| x == c), "{c}");
    }
}

#[test]
fn presets_are_level_matched_and_distinct() {
    let len = if RELEASE_BUILD { 10.0 } else { 4.0 };
    let mut prints: Vec<(String, f32, Vec<f32>)> = Vec::new();
    // A debug build checks a few (it is slow); release checks them all.
    let take = if RELEASE_BUILD { FACTORY.len() } else { 4 };
    for text in FACTORY.iter().take(take) {
        let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
        let (mut p, v) = with_preset(&pr.name);
        let ev = chord(0, &[36, 43, 48, 55]);
        // The transport running, so PULSE plays where a patch has it.
        let t = Transport {
            playing: true,
            tempo: 100.0,
            beats: Some(0.0),
            ..Default::default()
        };
        let (l, r) = render_blocks(&mut p, &v, &ev, secs(len), &[256], t);
        let from = secs(len * 0.5);
        let both: Vec<f32> = l[from..].iter().chain(&r[from..]).cloned().collect();
        let level = db(rms(&both));
        // A coarse spectrum print: energy in octave bands.
        let mut bands = Vec::new();
        let mut lp = 0.0f32;
        let mut prev = 0.0f32;
        for cut in [60.0f32, 120.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0] {
            let a = 1.0 - (-std::f32::consts::TAU * cut / SR).exp();
            let mut e = 0.0f64;
            lp = 0.0;
            for s in &l[from..] {
                lp += a * (s - lp);
                e += (lp as f64) * (lp as f64);
            }
            let e = (e / (l.len() - from) as f64).sqrt() as f32;
            bands.push(db((e - prev).abs().max(1e-6)));
            prev = e;
        }
        let _ = lp;
        eprintln!(
            "{:24} level {:6.1} dB  peak {:5.2}",
            pr.name,
            level,
            peak(&l).max(peak(&r))
        );
        assert!(peak(&l).max(peak(&r)) < 0.99, "{} clips", pr.name);
        prints.push((pr.name, level, bands));
    }
    if RELEASE_BUILD {
        for (name, level, _) in &prints {
            assert!(*level > -28.0 && *level < -12.0, "{name} level {level}");
        }
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let d: f32 = prints[i]
                .2
                .iter()
                .zip(&prints[j].2)
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>()
                / 8.0;
            assert!(
                d > 0.5,
                "{} and {} sound alike ({d:.2})",
                prints[i].0,
                prints[j].0
            );
        }
    }
}

// ------------------------------------------------------------------ editor

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
    let mut used = vec![false; PARAMS.len()];
    // The MIX page draws the faders, mute, solo, scenes and Darkness itself.
    for c in 0..CHANNELS {
        used[ch(c, C_LEVEL)] = true;
        used[ch(c, C_VOICE)] = true;
    }
    // The LOOPS rows' buttons set each looper's state.
    for c in 0..CHANNELS {
        used[lp(c, LP_STATE)] = true;
    }
    // The PULSE page and strip draw run, mute and the voices themselves.
    used[P_RUN] = true;
    used[P_MUTE] = true;
    for v in 0..PULSE_VOICES {
        for r in 0..PV_STRIDE {
            used[pv(v, r)] = true;
        }
    }
    for w in &spec.widgets {
        match w {
            Widget::Knob { param, .. } => used[*param] = true,
            Widget::Switch { param, .. } | Widget::Toggle { param, .. } => used[*param] = true,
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
    // Widgets on one page never overlap.
    for i in 0..spec.widgets.len() {
        for j in i + 1..spec.widgets.len() {
            let (pi, pj) = (spec.widget_page[i], spec.widget_page[j]);
            // The F1 sheet lies over everything while open, alone.
            let modal = niruaudio::gui::editor::MODAL_PAGE;
            if pi == modal || pj == modal {
                continue;
            }
            if pi != pj
                && pi != niruaudio::gui::editor::ALL_PAGES
                && pj != niruaudio::gui::editor::ALL_PAGES
            {
                continue;
            }
            let b = |w: &Widget| -> Option<R> {
                match w {
                    Widget::Knob { x, y, size, .. } => {
                        let r = size * 0.5;
                        let hw = 20.0f32.max(r);
                        Some(R::new(x - hw, y - r - 17.0, 2.0 * hw, 2.0 * r + 33.0))
                    }
                    Widget::Switch { rect, .. }
                    | Widget::Toggle { rect, .. }
                    | Widget::Display { rect, .. }
                    | Widget::File { rect, .. } => Some(*rect),
                    _ => None,
                }
            };
            if let (Some(a), Some(c)) = (b(&spec.widgets[i]), b(&spec.widgets[j])) {
                assert!(
                    !(a.x < c.right() && c.x < a.right() && a.y < c.bottom() && c.y < a.bottom()),
                    "widgets {i} and {j} overlap on page {pi}"
                );
                assert!(a.right() <= WIDTH_PX + 0.5 && a.bottom() <= HEIGHT_PX + 0.5);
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
fn cost_is_low() {
    let _alone = crate::tests::alone();
    // Every channel playing a held chord, every master effect on.
    let (mut p, mut v) = with_preset("Blood Altar");
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 0.0;
        v[ch(c, C_DRIVE)] = 40.0;
        v[ch(c, C_TAPE)] = 40.0;
    }
    v[SWEEP] = 50.0;
    v[TREM] = 50.0;
    v[MOD] = 50.0;
    v[DIST] = 30.0;
    v[HISS] = 20.0;
    let ev = chord(0, &[36, 43, 48, 55]);
    render(&mut p, &v, &ev, secs(1.0));
    let secs_audio = if RELEASE_BUILD { 4.0 } else { 1.0 };
    // Thread CPU time, divided by how much slower the machine runs a fixed
    // reference right now (a busy CI runner widens the budget, a slower
    // NIRUDAMB does not); the best of three rounds.
    let mut pct = f64::MAX;
    for _ in 0..3 {
        let slow = niruaudio::cost::slowdown();
        let t = niruaudio::cost::thread_cpu();
        render(&mut p, &v, &[], secs(secs_audio));
        let used = niruaudio::cost::thread_cpu() - t;
        pct = pct.min(used / secs_audio as f64 * 100.0 / slow);
    }
    eprintln!(
        "NIRUDAMB: six channels, four notes, every effect on: {pct:.2} % of a core at 48 kHz"
    );
    if RELEASE_BUILD {
        assert!(pct < 25.0, "{pct}");
    }
}

#[test]
fn the_tail_dies_alike_at_every_rate() {
    let rates: &[f32] = if RELEASE_BUILD {
        &[48000.0, 96000.0, 192000.0]
    } else {
        &[48000.0]
    };
    for &sr in rates {
        let mut p = instance(sr);
        let v = defaults();
        let n = (sr * 12.0) as usize;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let on_: Vec<Note> = [36u8, 48, 60, 72]
            .iter()
            .map(|k| Note {
                offset: 0,
                kind: on(*k, 0.9),
                channel: 0,
            })
            .collect();
        let off_: Vec<Note> = [36u8, 48, 60, 72]
            .iter()
            .map(|k| Note {
                offset: 0,
                kind: off(*k),
                channel: 0,
            })
            .collect();
        let blk = 512;
        let mut pos = 0;
        while pos < n {
            let end = (pos + blk).min(n);
            let ns: &[Note] = if pos == 0 {
                &on_
            } else if pos == (sr * 2.0) as usize / blk * blk {
                &off_
            } else {
                &[]
            };
            p.damb.process(
                &v,
                &Transport::default(),
                ns,
                &mut l[pos..end],
                &mut r[pos..end],
                &mut [],
            );
            pos = end;
        }
        let at = |s: f32| db(peak(&l[(sr * s) as usize..(sr * (s + 0.5)) as usize]));
        eprintln!(
            "{sr}: 3 s {:.1}  6 s {:.1}  9 s {:.1}  11.5 s {:.1}",
            at(3.0),
            at(6.0),
            at(9.0),
            at(11.5)
        );
        // The same release and reverb at every rate.
        assert!(at(3.0) > -25.0 && at(11.5) < -40.0, "{sr}");
    }
}

/// Cost per source (listing only): `cargo test --release cost_per_source -- --ignored --nocapture`.
#[test]
#[ignore]
fn cost_per_source() {
    for src in 0..SRC_SAMPLE {
        let mut v = solo_values(0, src, 0);
        v[ch(0, C_SEND_A)] = 0.0;
        let mut p = instance(SR);
        render(&mut p, &v, &chord(0, &[36, 43, 48, 55]), secs(1.0));
        let t = std::time::Instant::now();
        render(&mut p, &v, &[], secs(5.0));
        eprintln!(
            "{:8} {:.2} %",
            SOURCES[src],
            t.elapsed().as_secs_f32() / 5.0 * 100.0
        );
    }
    // Nothing playing but the master.
    let v = solo_values(0, 0, 0);
    let mut p = instance(SR);
    render(&mut p, &v, &chord(0, &[36]), secs(0.5));
    let t = std::time::Instant::now();
    render(&mut p, &v, &[], secs(5.0));
    eprintln!(
        "one drone note: {:.2} %",
        t.elapsed().as_secs_f32() / 5.0 * 100.0
    );
}

#[test]
#[ignore]
fn cost_of_the_master() {
    let base = defaults();
    let cases: [(&str, &[(usize, f32)]); 6] = [
        ("defaults", &[]),
        ("no mod", &[(MOD, 0.0)]),
        ("no wow/flutter", &[(WOW, 0.0), (FLUTTER, 0.0)]),
        ("no tape", &[(TAPE, 0.0)]),
        ("no darkness", &[(DARKNESS, 0.0)]),
        (
            "all off",
            &[
                (MOD, 0.0),
                (WOW, 0.0),
                (FLUTTER, 0.0),
                (TAPE, 0.0),
                (DARKNESS, 0.0),
            ],
        ),
    ];
    for (name, set) in cases {
        let mut v = base.clone();
        for (i, x) in set {
            v[*i] = *x;
        }
        let mut m = crate::master::Master::new(SR);
        let mut rng = 1u32;
        let n = 64;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        let mut a = vec![0.0f32; n];
        let mut b = vec![0.0f32; n];
        let mut c = vec![0.0f32; n];
        let mut d = vec![0.0f32; n];
        let t0 = std::time::Instant::now();
        let blocks = secs(5.0) / n;
        for _ in 0..blocks {
            for i in 0..n {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let x = (rng >> 9) as f32 / 4194304.0 - 1.0;
                l[i] = 0.1 * x;
                r[i] = 0.1 * x;
                a[i] = 0.01 * x;
                b[i] = 0.01 * x;
                c[i] = 0.03 * x;
                d[i] = 0.03 * x;
            }
            m.process(
                &v,
                &Transport::default(),
                0.0,
                120.0,
                true,
                (&mut l, &mut r),
                (&mut a, &mut b),
                (&mut c, &mut d),
            );
        }
        eprintln!(
            "master {name}: {:.2} %",
            t0.elapsed().as_secs_f32() / 5.0 * 100.0
        );
    }
}

#[test]
fn a_bulk_set_with_a_patch_keeps_its_values() {
    // A host or a restored state setting every parameter at once, the
    // patch among them: the values stay as set (CLAP flush == process).
    let mut p = instance(SR);
    let mut v = defaults();
    render(&mut p, &v, &[], 4096);
    v[PATCH] = 5.0;
    v[SCENE] = 2.0;
    v[MASTER] = -20.0;
    v[DARKNESS] = 80.0;
    for c in 0..CHANNELS {
        v[ch(c, C_LEVEL)] = -7.0;
    }
    for _ in 0..40 {
        render(&mut p, &v, &[], 4096);
    }
    assert_eq!(p.damb.vals[MASTER], -20.0);
    assert_eq!(p.damb.vals[DARKNESS], 80.0);
    assert_eq!(p.damb.vals[SCENE], 2.0);
    assert_eq!(p.damb.vals[ch(3, C_LEVEL)], -7.0);
    // One patch change alone still loads the patch.
    let mut p = instance(SR);
    let mut v = defaults();
    render(&mut p, &v, &[], 4096);
    v[PATCH] = 5.0;
    render(&mut p, &v, &[], 4096);
    let (want, _) = preset_values("Event Horizon");
    assert_eq!(p.damb.vals[DARKNESS], want[DARKNESS]);
}

/// Random settings and notes, then the defaults and silence (the audio
/// gate's fuzz): no note stays stuck. The default reverb (12 s) and a
/// source's tail that keeps the release it was given (up to 60 s) ring
/// on by design, so the bar is -30 dB after 8 s, not silence (a stuck
/// note left -6 dB).
#[test]
fn it_calms_down_after_a_fuzz() {
    for sr in [48000.0f32] {
        let mut worst = (0.0f32, 0u32);
        for seed in 1..if RELEASE_BUILD { 6u32 } else { 2 } {
            let mut p = instance(sr);
            let mut rng = seed.wrapping_mul(2654435761);
            let mut f = move || {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                (rng >> 8) as f32 / 16777216.0
            };
            let n = (sr * 6.0) as usize;
            let mut l = vec![0.0; n];
            let mut r = vec![0.0; n];
            let mut v = defaults();
            let mut pos = 0;
            while pos < n {
                let blk = 512.min(n - pos);
                for _ in 0..3 {
                    let id = (f() * COUNT as f32) as usize % COUNT;
                    let pi = &PARAMS[id];
                    let mut x = pi.sanitize(pi.min + (pi.max - pi.min) * f());
                    // A release of up to 60 s rings that long by design
                    // (a released voice keeps the release it was given):
                    // the fuzz looks for stuck notes, so it keeps them short.
                    if pi.key.ends_with("_release") {
                        x = x.min(4000.0);
                    }
                    v[id] = x;
                }
                let k = (f() * 127.0) as u8;
                let ns = [Note {
                    offset: 0,
                    kind: on(k, f()),
                    channel: 0,
                }];
                p.damb.process(
                    &v,
                    &Transport::default(),
                    &ns,
                    &mut l[pos..pos + blk],
                    &mut r[pos..pos + blk],
                    &mut [],
                );
                pos += blk;
            }
            let v = defaults();
            let q = (sr * 8.0) as usize;
            let mut l = vec![0.0; q];
            let mut r = vec![0.0; q];
            let mut ns = vec![Note {
                offset: 0,
                kind: NoteKind::Cc(123, 0.0),
                channel: 0,
            }];
            for k in 0..128u8 {
                ns.push(Note {
                    offset: 0,
                    kind: off(k),
                    channel: 0,
                });
            }
            let mut pos = 0;
            while pos < q {
                let blk = 512.min(q - pos);
                let e: &[Note] = if pos == 0 { &ns } else { &[] };
                p.damb.process(
                    &v,
                    &Transport::default(),
                    e,
                    &mut l[pos..pos + blk],
                    &mut r[pos..pos + blk],
                    &mut [],
                );
                pos += blk;
            }
            let end = db(peak(&l[q * 15 / 16..]));
            if end > worst.0 || worst.1 == 0 {
                worst = (end, seed);
            }
        }
        eprintln!("{sr}: worst tail {:.1} dB (seed {})", worst.0, worst.1);
        assert!(worst.0 < -30.0, "{sr}: {:.1} dB, seed {}", worst.0, worst.1);
    }
}

// ------------------------------------------------------------------ mouse

/// Drives the real editor the way a window does: device pixels in,
/// through the kit's scale and centring, into the displays.
pub(crate) mod mouse {
    use super::*;
    use crate::ui;
    use niruaudio::gui::Editor;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;

    /// Actions the app pages asked for (the fake app below records them).
    pub(crate) static ACTED: Mutex<Vec<ui::AppAction>> = Mutex::new(Vec::new());
    /// The editor keeps some state in statics (the last click for double
    /// clicks, a drag): the tests that click take turns.
    pub(crate) static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    struct FakeApp;
    impl ui::AppHooks for FakeApp {
        fn state(&self) -> ui::AppState {
            ui::AppState {
                devices: vec![
                    "Default".into(),
                    "JACK  system".into(),
                    "ALSA  hw:1".into(),
                    "ALSA  HDMI 0".into(),
                    "ALSA  HDMI 1".into(),
                    "ALSA  HDMI 2".into(),
                    "ALSA  HDMI 3".into(),
                    "ALSA  HDMI 4".into(),
                ],
                buffers: vec![64, 128, 256, 512, 1024, 2048],
                buffer: 2,
                midi_routes: vec![
                    route_row("Keys A: Port 1", 0x7f, true),
                    route_row("Pedal: Port 1", 0x40, true),
                    route_row("Keys B: Port 1", 0x03, false),
                ],
                inputs: vec!["No input".into(), "System default input (ALSA)".into()],
                input: 1,
                input_level: 0.2,
                input_alive: true,
                input_name: "ALSA default".into(),
                midi_channel: "Omni".into(),
                ..Default::default()
            }
        }
        fn act(&self, a: ui::AppAction) {
            ACTED.lock().unwrap().push(a);
        }
    }

    fn route_row(key: &str, mask: u32, connected: bool) -> crate::routing::RouteRow {
        crate::routing::RouteRow {
            label: key.into(),
            key: key.into(),
            mask,
            activity: 0,
            connected,
        }
    }

    pub(crate) struct Driver {
        pub ed: Editor,
        pub shared: Arc<Shared>,
        _plugin: NiruDamb,
    }

    /// How the editor is shown: embedded in a host at a scale, or a
    /// top-level window of a given device size (tiled, full screen).
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Shown {
        Embedded(f32),
        Window(u32, u32),
    }

    pub(crate) const SHOWN: [Shown; 10] = [
        Shown::Embedded(1.0),
        Shown::Embedded(1.25),
        Shown::Embedded(1.5),
        Shown::Embedded(2.0),
        Shown::Window(980, 560),
        Shown::Window(1366, 700),
        Shown::Window(1920, 1080),
        Shown::Window(1100, 1400),
        Shown::Window(2560, 1080),
        // A small tile of a tiling window manager (shrunk below 0.75).
        Shown::Window(700, 450),
    ];

    fn private_config() {
        // The user's own config.toml must not pick the scale.
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let d = std::env::temp_dir().join(format!("nirudamb-test-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&d);
            std::env::set_var("XDG_CONFIG_HOME", &d);
        });
    }

    impl Driver {
        pub fn new(shown: Shown, app: bool) -> Driver {
            private_config();
            if app {
                crate::STANDALONE.store(true, Ordering::Release);
                let _ = ui::APP.set(Box::new(FakeApp));
            }
            let shared = niruaudio::plugin::new_shared::<NiruDamb>();
            let plugin = NiruDamb::new(48000.0, 512, shared.clone());
            let mut spec = niruaudio::plugin::editor_spec::<NiruDamb>();
            if !app && spec.pages.len() > crate::PAGES_PLUGIN.len() {
                // Another test made the app's editor: the plugin's has its pages.
                spec = niruaudio::plugin::editor_spec::<NiruDamb>();
            }
            let scale = match shown {
                Shown::Embedded(s) => s,
                Shown::Window(..) => 1.0,
            };
            let mut ed = Editor::new(
                spec,
                NiruDamb::info(),
                &PARAMS,
                NiruDamb::factory_presets(),
                shared.clone(),
                scale,
            );
            if let Shown::Window(w, h) = shown {
                ed.set_toplevel();
                ed.fit(w, h);
            }
            ed.tick();
            // The bank's names arrive from the loader thread.
            let t0 = std::time::Instant::now();
            while ui_names(&shared) == 0 && t0.elapsed().as_secs() < 5 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Driver {
                ed,
                shared,
                _plugin: plugin,
            }
        }

        /// A logical point in the window's device pixels.
        pub fn dev(&self, x: f32, y: f32) -> (f32, f32) {
            let s = self.ed.scale();
            let (ox, oy) = self.ed.logical_point(0.0, 0.0);
            ((x - ox) * s, (y - oy) * s)
        }

        pub fn click_btn(&mut self, button: u8, x: f32, y: f32) {
            let (dx, dy) = self.dev(x, y);
            self.ed.mouse_move(dx, dy);
            self.ed.mouse_down(button, dx, dy, false);
            self.ed.mouse_up(button);
            self.ed.tick();
        }

        pub fn click(&mut self, x: f32, y: f32) {
            self.click_btn(1, x, y);
        }

        pub fn drag(&mut self, x: f32, y: f32, dy: f32) {
            let (ax, ay) = self.dev(x, y);
            let (_, by) = self.dev(x, y + dy);
            self.ed.mouse_move(ax, ay);
            self.ed.mouse_down(1, ax, ay, false);
            for k in 1..=8 {
                let t = k as f32 / 8.0;
                self.ed.mouse_move(ax, ay + (by - ay) * t);
            }
            self.ed.mouse_up(1);
            self.ed.tick();
        }

        pub fn page(&self) -> usize {
            self.shared.scope[crate::SCOPE_PAGE].get() as usize
        }

        pub fn go(&mut self, page: usize) {
            self.shared.scope[crate::SCOPE_PAGE].set(page as f32);
            self.ed.tick();
        }
    }

    fn ui_names(shared: &Shared) -> usize {
        crate::live::handoff_for(shared)
            .map(|h| h.names.lock().map(|n| n.len()).unwrap_or(0))
            .unwrap_or(0)
    }

    /// The MIX display's rect in the spec.
    pub(crate) fn display_rect(id: u32) -> R {
        let spec = niruaudio::plugin::editor_spec::<NiruDamb>();
        spec.widgets
            .iter()
            .find_map(|w| match w {
                Widget::Display { rect, id: i } if *i == id => Some(*rect),
                _ => None,
            })
            .expect("display")
    }

    #[test]
    fn every_mix_control_answers_the_mouse_at_every_scale_and_size() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let r = display_rect(ui::MIX);
        let l = ui::mix_layout(r);
        for shown in SHOWN {
            let mut d = Driver::new(shown, false);
            let s = d.shared.clone();
            let what = format!("{shown:?} (scale {})", d.ed.scale());
            for i in 0..CHANNELS {
                let st = &l.strips[i];
                // Mute and solo toggle.
                let m0 = s.get(ch(i, C_MUTE));
                d.click(st.mute.cx(), st.mute.cy());
                assert_ne!(d.shared.get(ch(i, C_MUTE)), m0, "mute {i} {what}");
                d.click(st.mute.cx(), st.mute.cy());
                assert_eq!(d.shared.get(ch(i, C_MUTE)), m0, "mute back {i} {what}");
                d.click(st.solo.cx(), st.solo.cy());
                assert_eq!(d.shared.get(ch(i, C_SOLO)), 1.0, "solo {i} {what}");
                d.click(st.solo.cx(), st.solo.cy());
                assert_eq!(d.shared.get(ch(i, C_SOLO)), 0.0, "solo off {i} {what}");
                // The fader: drag the cap up, then a double-click is 0 dB.
                let id = ch(i, C_LEVEL);
                d.shared.set(id, -20.0);
                let cap = ui::fader_cap(st.fader, PARAMS[id].to_normalized(-20.0));
                d.drag(cap.cx(), cap.cy(), -40.0);
                assert!(
                    d.shared.get(id) > -18.0,
                    "fader {i} {what}: {}",
                    d.shared.get(id)
                );
                d.click(st.fader.cx(), st.fader.cy());
                d.click(st.fader.cx(), st.fader.cy());
                assert_eq!(d.shared.get(id), 0.0, "fader double-click {i} {what}");
            }
            // Darkness: drag up, double-click for the default.
            let (dx, dy, _) = l.dark;
            let v0 = d.shared.get(DARKNESS);
            d.drag(dx, dy, -60.0);
            assert!(d.shared.get(DARKNESS) > v0 + 5.0, "darkness {what}");
            d.click(dx, dy);
            d.click(dx, dy);
            assert_eq!(d.shared.get(DARKNESS), PARAMS[DARKNESS].default, "{what}");
            // The master fader.
            d.shared.set(MASTER, -20.0);
            let cap = ui::fader_cap(l.mfader, PARAMS[MASTER].to_normalized(-20.0));
            d.drag(cap.cx(), cap.cy(), -30.0);
            assert!(d.shared.get(MASTER) > -18.0, "master {what}");
            // Scenes: a click morphs, a right-click stores.
            for (k, sc) in l.scenes.iter().enumerate().rev() {
                d.click(sc.cx(), sc.cy());
                assert_eq!(d.shared.get(SCENE) as usize, k, "scene {k} {what}");
            }
            d.shared.data_set(5 * SCENE_WORDS, 0);
            d.click_btn(3, l.scenes[5].cx(), l.scenes[5].cy());
            assert_ne!(d.shared.data_get(5 * SCENE_WORDS), 0, "store {what}");
            // Patch back and next.
            let p0 = d.shared.get(PATCH);
            d.click(l.next.cx(), l.next.cy());
            assert_ne!(d.shared.get(PATCH), p0, "next patch {what}");
            // (No audio thread here loads the patch, so "back" counts from
            // the preset still playing.)
            let p1 = d.shared.get(PATCH);
            d.click(l.prev.cx(), l.prev.cy());
            assert_ne!(d.shared.get(PATCH), p1, "previous patch {what}");
            // The plate opens the channel's page.
            for i in [0, 5] {
                d.go(0);
                let p = l.strips[i].plate;
                d.click(p.x + 8.0, p.cy());
                assert_eq!(d.page(), 1 + i, "plate {i} {what}");
            }
        }
    }

    /// Every knob, switch and toggle on a page answers a drag or a click.
    fn every_widget_on(d: &mut Driver, page: usize, what: &str) {
        d.go(page);
        let widgets: Vec<Widget> =
            d.ed.spec()
                .widgets
                .iter()
                .enumerate()
                .filter(|(i, _)| d.ed.spec().widget_page.get(*i).copied() == Some(page as u8))
                .map(|(_, w)| w.clone())
                .collect();
        let mut n = 0;
        for w in widgets {
            match w {
                Widget::Knob {
                    param, x, y, label, ..
                } => {
                    let p = &PARAMS[param];
                    d.shared.set(param, p.from_normalized(0.3));
                    let v0 = d.shared.get(param);
                    d.drag(x, y, -50.0);
                    assert!(
                        d.shared.get(param) > v0,
                        "knob {label} on page {page} {what}: {v0} -> {}",
                        d.shared.get(param)
                    );
                    n += 1;
                }
                Widget::Switch { param, rect, label } => {
                    let p = &PARAMS[param];
                    let segs = (p.max - p.min).round() as usize + 1;
                    d.shared.set(param, p.min);
                    d.click(
                        rect.x + rect.w * (segs as f32 - 0.5) / segs as f32,
                        rect.cy(),
                    );
                    assert_eq!(
                        d.shared.get(param),
                        p.max,
                        "switch {label} on page {page} {what}"
                    );
                    d.shared.set(param, p.default);
                    n += 1;
                }
                Widget::Toggle { param, rect, label } => {
                    let v0 = d.shared.get(param);
                    d.click(rect.cx(), rect.cy());
                    assert_ne!(
                        d.shared.get(param),
                        v0,
                        "toggle {label} on page {page} {what}"
                    );
                    d.click(rect.cx(), rect.cy());
                    n += 1;
                }
                _ => {}
            }
        }
        // (MIDI, LIVE and KIT are displays of their own.)
        assert!(
            n > 0
                || page == crate::PAGE_MIDI as usize
                || page == crate::PAGE_LIVE as usize
                || page == crate::PAGE_KIT as usize,
            "page {page} has no controls"
        );
    }

    #[test]
    fn every_page_answers_the_mouse_at_every_scale_and_size() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        crate::STANDALONE.store(false, Ordering::Release);
        let mix = ui::mix_layout(display_rect(ui::MIX));
        let rs = display_rect(crate::ui2::RS_INFO);
        let routing = display_rect(crate::ui2::ROUTING);
        let rl = crate::ui2::routing_layout(routing);
        for shown in SHOWN {
            let mut d = Driver::new(shown, false);
            let what = format!("{shown:?} (scale {})", d.ed.scale());
            for page in 1..crate::PAGES_PLUGIN.len() {
                every_widget_on(&mut d, page, &what);
            }
            let hand = crate::live::handoff_for(&d.shared).expect("handoff");
            while hand.notes.pop().is_some() {}
            // MIX: KEYS on and off, octave, a key played and let go.
            d.go(0);
            let km = crate::ui2::keymap_layout(mix.keymap);
            let k0 = crate::ui2::keys_on();
            d.click(km.toggle.cx(), km.toggle.cy());
            assert_ne!(crate::ui2::keys_on(), k0, "KEYS {what}");
            d.click(km.toggle.cx(), km.toggle.cy());
            assert_eq!(crate::ui2::keys_on(), k0, "KEYS back {what}");
            let g = crate::ui2::gen();
            d.click(km.up.cx(), km.up.cy());
            d.click(km.down.cx(), km.down.cy());
            assert!(crate::ui2::gen() > g, "octave {what}");
            while hand.notes.pop().is_some() {}
            d.click(km.keys.x + km.keys.w * 0.5, km.keys.bottom() - 4.0);
            let on = hand.notes.pop().expect("a note from the key map");
            let off = hand.notes.pop().expect("its note-off");
            assert!(on.0 && !off.0 && on.1 == off.1, "{on:?} {off:?} {what}");
            assert!(on.2 > 0.8, "the bottom of a key is loud: {on:?} {what}");
            // The sound picker: the plate's name opens it, a voice loads.
            for c in [0, 4] {
                let plate = mix.strips[c].plate;
                d.click(plate.right() - 20.0, plate.cy());
                assert!(crate::ui2::picker_open(), "picker {c} {what}");
                let pl = crate::ui2::picker_layout(display_rect(ui::MIX));
                let col = pl.cols[SRC_METAL];
                d.click(col.cx(), col.y + 24.0 + 3.5 * crate::ui2::ROW_H);
                assert!(!crate::ui2::picker_open(), "picker closes {what}");
                assert_eq!(d.shared.get(ch(c, C_SOURCE)) as usize, SRC_METAL, "{what}");
                assert_eq!(d.shared.get(ch(c, C_VOICE)) as usize, 3, "{what}");
                // Its close key and a click outside close it too.
                d.click(plate.right() - 20.0, plate.cy());
                d.click(pl.close.cx(), pl.close.cy());
                assert!(!crate::ui2::picker_open(), "picker close {what}");
            }
            // The help sheet closes on a click.
            crate::ui2::set_help(true);
            d.ed.tick();
            d.click(mix.top.cx(), mix.top.cy());
            assert!(!crate::ui2::help_open(), "help {what}");
            // INPUT: RECORD asks for a Resample, a second click cancels.
            d.go(crate::PAGE_INPUT as usize);
            let b = crate::ui2::rs_button(rs);
            d.shared.scope[crate::damb::scope::RS_STATE].set(0.0);
            d.click(b.cx(), b.cy());
            // (The loader may arm it at once.)
            let st = d.shared.scope[crate::damb::scope::RS_STATE].get();
            assert!(
                st == crate::live::RS_ASK || st == crate::live::RS_ARMED,
                "{st} {what}"
            );
            d.click(b.cx(), b.cy());
            assert_eq!(
                d.shared.scope[crate::damb::scope::RS_STATE].get(),
                crate::live::RS_CANCEL,
                "{what}"
            );
            d.shared.scope[crate::damb::scope::RS_STATE].set(0.0);
            // SCENES: recall, store, clear on every card; a patch in the
            // list; the MIDI learn targets.
            d.go(crate::PAGE_SCENES as usize);
            let sl = ui::scenes_layout(display_rect(ui::SCENES));
            for i in (0..8).rev() {
                d.click(sl.store[i].cx(), sl.store[i].cy());
                assert_ne!(d.shared.data_get(i * SCENE_WORDS), 0, "store {i} {what}");
                d.click(sl.recall[i].cx(), sl.recall[i].cy());
                assert_eq!(d.shared.get(SCENE) as usize, i, "recall {i} {what}");
                d.click(sl.clear[i].cx(), sl.clear[i].cy());
                assert_eq!(d.shared.data_get(i * SCENE_WORDS), 0, "clear {i} {what}");
            }
            let rh = sl.list.h / sl.rows as f32;
            d.click(sl.list.cx(), sl.list.y + rh * 2.5);
            assert_eq!(d.shared.get(PATCH), 2.0, "patch list {what}");
            let (lb, _) = ui::learn_layout(display_rect(ui::LEARN));
            for (i, b) in lb.iter().enumerate().take(5) {
                d.click(b.cx(), b.cy());
                assert_ne!(
                    d.shared.scope[crate::damb::scope::LEARN].get(),
                    0.0,
                    "learn {i} {what}"
                );
                d.click(b.cx(), b.cy());
                assert_eq!(
                    d.shared.scope[crate::damb::scope::LEARN].get(),
                    0.0,
                    "learn off {i} {what}"
                );
            }
            // MIDI: a routing box, AUTO, a trigger's keys.
            d.go(crate::PAGE_MIDI as usize);
            for t in [0, 3, ROUTE_GLOBAL] {
                d.shared.data_set(ROUTE_BASE + t, 0);
                let x = rl.grid.x + rl.cell_w * (t as f32 + 0.5);
                let y = rl.grid.y + rl.cell_h * 2.5; // MIDI 2
                d.click(x, y);
                let w = d.shared.data_get(ROUTE_BASE + t);
                assert!(
                    w & 2 != 0 && w & crate::ui2::ROUTE_SET != 0,
                    "route {t} {what}: {w:x}"
                );
                d.click(rl.reset[t].cx(), rl.reset[t].cy());
                assert_eq!(d.shared.data_get(ROUTE_BASE + t), 0, "AUTO {t} {what}");
            }
            for c in [0, 5] {
                let tr = &rl.trig[c];
                let base = TRIG_BASE + c * TRIG_WORDS;
                d.click(tr.learn.cx(), tr.learn.cy());
                assert_eq!(
                    d.shared.scope[crate::damb::scope::LEARN_TRIG].get(),
                    (c + 1) as f32,
                    "{what}"
                );
                d.click(tr.learn.cx(), tr.learn.cy());
                assert_eq!(
                    d.shared.scope[crate::damb::scope::LEARN_TRIG].get(),
                    0.0,
                    "{what}"
                );
                d.shared.data_set(base, crate::ui2::trigger_for_cc(64));
                d.shared.data_set(base + 1, 100 << 8 | 60);
                d.click(tr.key_up.cx(), tr.key_up.cy());
                assert_eq!(d.shared.data_get(base + 1) & 0x7f, 61, "{what}");
                d.click(tr.vel_dn.cx(), tr.vel_dn.cy());
                assert_eq!(d.shared.data_get(base + 1) >> 8 & 0x7f, 90, "{what}");
                d.click(tr.latch.cx(), tr.latch.cy());
                assert_eq!(d.shared.data_get(base + 1) >> 16 & 1, 1, "{what}");
                d.click(tr.clear.cx(), tr.clear.cy());
                assert_eq!(d.shared.data_get(base), 0, "{what}");
            }
        }
    }

    #[test]
    fn the_live_page_answers_the_mouse_at_every_scale_and_size() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        crate::STANDALONE.store(true, Ordering::Release);
        let live = display_rect(ui::LIVE);
        let km = crate::ui2::keymap_layout(ui::live_keymap(live));
        for shown in SHOWN {
            let mut d = Driver::new(shown, true);
            let what = format!("{shown:?} (scale {})", d.ed.scale());
            every_widget_on(&mut d, crate::PAGE_LIVE as usize, &what);
            d.go(crate::PAGE_LIVE as usize);
            let k0 = crate::ui2::keys_on();
            d.click(km.toggle.cx(), km.toggle.cy());
            assert_ne!(crate::ui2::keys_on(), k0, "KEYS on LIVE {what}");
            d.click(km.toggle.cx(), km.toggle.cy());
            // The big buttons: patch back and on, record, tap, panic,
            // full screen.
            ACTED.lock().unwrap().clear();
            let p0 = d.shared.get(PATCH);
            let b = ui::live_button_rect(live, 1);
            d.click(b.cx(), b.cy());
            assert_ne!(d.shared.get(PATCH), p0, "PATCH > {what}");
            let p1 = d.shared.get(PATCH);
            let b = ui::live_button_rect(live, 0);
            d.click(b.cx(), b.cy());
            assert_ne!(d.shared.get(PATCH), p1, "< PATCH {what}");
            for i in 2..ui::LIVE_BUTTONS {
                let b = ui::live_button_rect(live, i);
                d.click(b.cx(), b.cy());
            }
            let got: Vec<ui::AppAction> = ACTED.lock().unwrap().drain(..).collect();
            assert_eq!(
                got,
                vec![
                    ui::AppAction::Record,
                    ui::AppAction::Tap,
                    ui::AppAction::Panic,
                    ui::AppAction::Fullscreen,
                    ui::AppAction::Sync
                ],
                "{what}"
            );
            let hand = crate::live::handoff_for(&d.shared).expect("handoff");
            while hand.notes.pop().is_some() {}
            d.click(km.keys.x + 30.0, km.keys.bottom() - 4.0);
            assert!(hand.notes.pop().is_some(), "a key on LIVE {what}");
            while hand.notes.pop().is_some() {}
        }
        crate::STANDALONE.store(false, Ordering::Release);
    }

    #[test]
    fn the_pulse_page_answers_the_mouse_at_every_scale_and_size() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        use crate::pulse;
        use crate::ui_pulse as up;
        let r = display_rect(up::PULSE);
        let l = up::layout(r);
        for shown in SHOWN {
            let mut d = Driver::new(shown, false);
            let what = format!("{shown:?} (scale {})", d.ed.scale());
            every_widget_on(&mut d, crate::PAGE_PULSE as usize, &what);
            every_widget_on(&mut d, crate::PAGE_PULSE_FX as usize, &what);
            d.go(crate::PAGE_PULSE as usize);
            up::set_edit_pattern(2);
            up::set_tool(0);
            let cell = |v: usize, s: usize| {
                (
                    l.grid.x + (s as f32 + 0.5) * l.cell_w,
                    l.grid.y + (v as f32 + 0.5) * l.cell_h,
                )
            };
            // A click sets a step, a second clears it.
            let (x, y) = cell(1, 3);
            d.click(x, y);
            assert!(pulse::step(&d.shared, 2, 1, 3).vel > 0, "click {what}");
            d.click(x, y);
            assert_eq!(pulse::step(&d.shared, 2, 1, 3).vel, 0, "click again {what}");
            // A drag along a row paints it.
            let (ax, ay) = cell(4, 0);
            let (bx, _) = cell(4, 7);
            let (da, db) = (d.dev(ax, ay), d.dev(bx, ay));
            d.ed.mouse_move(da.0, da.1);
            d.ed.mouse_down(1, da.0, da.1, false);
            for k in 1..=12 {
                let t = k as f32 / 12.0;
                d.ed.mouse_move(da.0 + (db.0 - da.0) * t, da.1);
            }
            d.ed.mouse_up(1);
            d.ed.tick();
            for s in 0..8 {
                assert!(
                    pulse::step(&d.shared, 2, 4, s).vel > 0,
                    "paint step {s} {what}"
                );
            }
            // The wheel on a step sets its velocity.
            let (x, y) = cell(4, 2);
            let v0 = pulse::step(&d.shared, 2, 4, 2).vel;
            let (dx, dy) = d.dev(x, y);
            d.ed.mouse_move(dx, dy);
            d.ed.wheel(-1.0, false);
            d.ed.tick();
            assert_ne!(pulse::step(&d.shared, 2, 4, 2).vel, v0, "wheel {what}");
            // VEL: the height in the cell.
            d.click(l.tools[1].cx(), l.tools[1].cy());
            let (x, _) = cell(4, 5);
            d.click(x, l.grid.y + 4.0 * l.cell_h + 3.0);
            assert_eq!(pulse::step(&d.shared, 2, 4, 5).vel, 7, "VEL top {what}");
            d.click(l.tools[0].cx(), l.tools[0].cy());
            // Patterns, voices, run, scene map, step pages and lengths.
            d.click(l.pats[5].cx(), l.pats[5].cy());
            assert_eq!(up::edit_pattern(), 5, "pattern {what}");
            d.click(l.names[6].cx(), l.names[6].cy());
            assert_eq!(up::selected_voice(), 6, "voice {what}");
            let run0 = d.shared.get(P_RUN);
            d.click(l.run.cx(), l.run.cy());
            assert_ne!(d.shared.get(P_RUN), run0, "run {what}");
            let m0 = pulse::scene_pattern(&d.shared, 3);
            d.click(l.scenes[3].cx(), l.scenes[3].cy());
            assert_ne!(pulse::scene_pattern(&d.shared, 3), m0, "scene map {what}");
            let (_, lens0) = pulse::header(&d.shared, 5);
            d.click(l.len_up[2].cx(), l.len_up[2].cy());
            assert_eq!(
                pulse::header(&d.shared, 5).1[2],
                lens0[2] + 1,
                "length {what}"
            );
            d.click(l.pages[1].cx(), l.pages[1].cy());
            let (x, y) = cell(0, 0);
            d.click(x, y);
            assert!(pulse::step(&d.shared, 5, 0, 16).vel > 0, "page 2 {what}");
            d.click(l.pages[0].cx(), l.pages[0].cy());
            // The voice panel: a sound, a knob, the choke group.
            let id = pv(6, PV_VARIANT);
            let seg = l.variants.w / 4.0;
            d.click(l.variants.x + seg * 2.5, l.variants.cy());
            assert_eq!(d.shared.get(id), 2.0, "sound {what}");
            let (kx, ky, row) = l.knobs[1];
            let k0 = d.shared.get(pv(6, row));
            d.drag(kx, ky, -40.0);
            assert_ne!(d.shared.get(pv(6, row)), k0, "knob {what}");
            d.click(l.choke.x + l.choke.w * 0.6, l.choke.cy());
            assert_eq!(d.shared.get(pv(6, PV_CHOKE)), 2.0, "choke {what}");
            // The MIX strip: PLAY and MUTE.
            d.go(crate::PAGE_MIX as usize);
            let ml = ui::mix_layout(display_rect(ui::MIX));
            let r0 = d.shared.get(P_RUN);
            d.click(ml.pulse.solo.cx(), ml.pulse.solo.cy());
            assert_ne!(d.shared.get(P_RUN), r0, "PLAY on MIX {what}");
            let m0 = d.shared.get(P_MUTE);
            d.click(ml.pulse.mute.cx(), ml.pulse.mute.cy());
            assert_ne!(d.shared.get(P_MUTE), m0, "MUTE on MIX {what}");
            d.click(ml.pulse.plate.cx(), ml.pulse.plate.cy());
            assert_eq!(d.page(), crate::PAGE_PULSE as usize, "plate {what}");
        }
    }

    #[test]
    fn every_setup_control_answers_the_mouse_at_every_scale_and_size() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        // The app's editor has the SETUP page (as `Driver::new` sets).
        crate::STANDALONE.store(true, Ordering::Release);
        let r = display_rect(ui::SETUP);
        let l = ui::setup_layout(r);
        for shown in SHOWN {
            let mut d = Driver::new(shown, true);
            d.go(crate::PAGE_SETUP as usize);
            ACTED.lock().unwrap().clear();
            let what = format!("{shown:?} (scale {})", d.ed.scale());
            let mut want = Vec::new();
            // Every box of every device row, and the on/off switch.
            for row in 0..3 {
                for k in 0..9 {
                    let c = ui::route_cell(&l, row, k);
                    d.click(c.cx(), c.cy());
                    want.push(ui::AppAction::Route {
                        device: row,
                        bit: k as u8,
                    });
                }
            }
            // An empty row below the devices does nothing.
            let c = ui::route_cell(&l, 5, 2);
            d.click(c.cx(), c.cy());
            // The audio input, its modes, an output device, a buffer.
            d.click(l.inputs.x + 40.0, l.inputs.y + 24.0 + 12.0);
            want.push(ui::AppAction::Input(1));
            for (i, _) in ui::INPUT_MODES.iter().enumerate() {
                let w = l.modes.w / ui::INPUT_MODES.len() as f32;
                d.click(l.modes.x + w * (i as f32 + 0.5), l.modes.cy());
                want.push(ui::AppAction::InputMode(i));
            }
            d.click(l.devices.x + 40.0, l.devices.y + 24.0 * 2.0 + 12.0);
            want.push(ui::AppAction::Device(2));
            d.click(l.clock.cx(), l.clock.cy());
            want.push(ui::AppAction::ClockIn);
            for (rr, a) in [
                (l.sync, ui::AppAction::Sync),
                (l.sync_lan, ui::AppAction::SyncLan),
                (l.clock_out, ui::AppAction::ClockOut),
            ] {
                d.click(rr.cx(), rr.cy());
                want.push(a);
            }
            let got: Vec<ui::AppAction> = ACTED.lock().unwrap().drain(..).collect();
            assert_eq!(got, want, "{what}");
        }
    }

    /// Audit 4: a computer key held while the window lost the keyboard
    /// focus (Alt+Tab, a dialog) never got its release, and its note
    /// stuck. Losing the focus lets every key go.
    #[test]
    fn keys_notes_end_when_the_window_loses_focus() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut d = Driver::new(Shown::Window(1366, 700), false);
        let hand = crate::live::handoff_for(&d.shared).expect("handoff");
        while hand.notes.pop().is_some() {}
        let was = crate::ui2::keys_on();
        crate::ui2::set_keys(true, &d.shared);
        while hand.notes.pop().is_some() {}
        for sym in [0x61u32, 0x64] {
            let ev = niruaudio::gui::keys::KeyEvent {
                sym,
                base: sym,
                text: Some(char::from_u32(sym).unwrap().to_string()),
                ..Default::default()
            };
            d.ed.key_event(&ev);
        }
        let mut on = Vec::new();
        while let Some(n) = hand.notes.pop() {
            on.push(n);
        }
        assert_eq!(on.iter().filter(|n| n.0).count(), 2, "{on:?}");
        d.ed.focus_lost();
        let mut off = Vec::new();
        while let Some(n) = hand.notes.pop() {
            off.push(n);
        }
        let keys: Vec<u8> = on.iter().map(|n| n.1).collect();
        assert_eq!(off.len(), 2, "{off:?}");
        assert!(off.iter().all(|n| !n.0 && keys.contains(&n.1)), "{off:?}");
        // Nothing left to let go.
        d.ed.focus_lost();
        assert!(hand.notes.pop().is_none());
        crate::ui2::set_keys(was, &d.shared);
    }
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::NiruDamb>();
    let knobs = crate::NiruDamb::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, crate::NiruDamb::params(), &spec).unwrap();
}
