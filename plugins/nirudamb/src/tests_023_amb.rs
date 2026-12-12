//! 0.23 tests: the ambience layers (`ambience.rs`), as an engine and as a
//! channel source.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::ambience::{Ambience, LAYERS};
use crate::damb::Damb;
use crate::tests::{alloc_count, defaults, instance, render, render_blocks, rms};
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn on(key: u8, vel: f32) -> NoteKind {
    NoteKind::On { key, velocity: vel }
}

fn off(key: u8) -> NoteKind {
    NoteKind::Off { key, velocity: 0.0 }
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

/// Only channel `c` playing, as source `src` voice `voice`.
fn solo(c: usize, src: usize, voice: usize) -> Vec<f32> {
    let mut v = defaults();
    for k in 0..CHANNELS {
        v[ch(k, C_MUTE)] = if k == c { 0.0 } else { 1.0 };
    }
    v[ch(c, C_SOURCE)] = src as f32;
    v[ch(c, C_VOICE)] = voice as f32;
    v[ch(c, C_ATTACK)] = 200.0;
    v
}

/// The engine alone: layer `k` holding `key` for `n` samples in blocks of
/// `blk`.
fn engine(sr: f32, k: usize, key: u8, n: usize, blk: usize, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let mut a = Ambience::new(sr);
    a.reset(seed);
    a.set(k, 0.5, 0.4, 0.05, 1.0);
    a.note_on(key, 0.8);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    while pos < n {
        let e = (pos + blk).min(n);
        a.render(1.0, &mut l[pos..e], &mut r[pos..e]);
        pos = e;
    }
    (l, r)
}

#[test]
fn the_source_is_appended_after_input() {
    assert_eq!(SOURCES[SRC_AMBIENCE], "Ambience");
    assert_eq!(SRC_AMBIENCE, SRC_INPUT + 1);
    assert_eq!(VOICE_NAMES[SRC_AMBIENCE], LAYERS);
    // The old values keep their meaning.
    assert_eq!(SOURCES[SRC_INPUT], "Input");
    assert_eq!(SOURCES[SRC_SAMPLE], "Sample");
    assert_eq!(
        crate::channel::engine_of(SRC_AMBIENCE),
        crate::channel::ENG_AMBIENCE
    );
    let p = &PARAMS[ch(0, C_SOURCE)];
    assert_eq!(p.sanitize(9.0), 9.0);
}

#[test]
fn every_layer_is_finite_and_below_full_scale_at_every_rate() {
    let rates: &[f32] = if RELEASE_BUILD {
        &[44100.0, 48000.0, 88200.0, 96000.0, 192000.0]
    } else {
        &[48000.0]
    };
    for &sr in rates {
        for k in 0..LAYERS.len() {
            for key in [12u8, 36, 60, 96] {
                let n = (sr * 6.0) as usize;
                let (l, r) = engine(sr, k, key, n, 256, 3);
                assert!(
                    l.iter().chain(r.iter()).all(|x| x.is_finite()),
                    "{} {sr} {key}",
                    LAYERS[k]
                );
                let pk = peak(&l).max(peak(&r));
                assert!(pk < 1.0, "{} {sr} {key}: peak {pk}", LAYERS[k]);
                let body = rms(&l[n / 3..]);
                assert!(db(body) > -60.0, "{} {sr} {key}: silent", LAYERS[k]);
            }
        }
    }
}

#[test]
fn the_same_at_any_block_size_and_with_the_seed() {
    for k in 0..LAYERS.len() {
        let n = secs(3.0);
        let (a, _) = engine(SR, k, 43, n, 64, 9);
        let (b, _) = engine(SR, k, 43, n, 1000, 9);
        let (c, _) = engine(SR, k, 43, n, 37, 9);
        assert_eq!(a, b, "{}", LAYERS[k]);
        assert_eq!(a, c, "{}", LAYERS[k]);
        let (d, _) = engine(SR, k, 43, n, 64, 10);
        assert_ne!(a, d, "{}: another seed, another life", LAYERS[k]);
    }
}

/// The envelope (RMS per 50 ms) of a signal.
fn envelope(x: &[f32], hop: usize) -> Vec<f32> {
    x.chunks(hop).map(rms).collect()
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let (ma, mb) = (
        a[..n].iter().sum::<f32>() / n as f32,
        b[..n].iter().sum::<f32>() / n as f32,
    );
    let mut sab = 0.0f64;
    let mut saa = 0.0f64;
    let mut sbb = 0.0f64;
    for i in 0..n {
        let (x, y) = ((a[i] - ma) as f64, (b[i] - mb) as f64);
        sab += x * y;
        saa += x * x;
        sbb += y * y;
    }
    (sab / (saa * sbb).sqrt().max(1e-12)) as f32
}

/// Nothing loops: windows far apart are not alike, sample for sample, and
/// the slow envelope has no peak further out (the layers are shaped by
/// random walks, not cycles).
#[test]
fn layers_never_repeat() {
    let n = secs(if RELEASE_BUILD { 60.0 } else { 20.0 });
    for k in 0..LAYERS.len() {
        let (l, _) = engine(SR, k, 40, n, 256, 5);
        // Two seconds from the start against every other two seconds.
        let w = secs(2.0);
        let a = &l[secs(2.0)..secs(2.0) + w];
        let mut worst = 0.0f32;
        let mut at = secs(5.0);
        while at + w <= n {
            worst = worst.max(correlation(a, &l[at..at + w]).abs());
            at += secs(1.5);
        }
        assert!(worst < 0.5, "{}: a window repeats ({worst})", LAYERS[k]);
        // The envelope's autocorrelation beyond 1 s stays low.
        let hop = secs(0.05);
        let env = envelope(&l[secs(2.0)..], hop);
        let half = env.len() / 2;
        let mut top = 0.0f32;
        // From 8 s on: a slow walk is smooth, so close lags are alike by
        // nature; a loop would come back as a peak further out.
        for lag in 160.min(half / 2)..half {
            let c = correlation(&env[..half], &env[lag..lag + half]);
            top = top.max(c);
        }
        assert!(
            top < 0.9,
            "{}: the envelope repeats (corr {top})",
            LAYERS[k]
        );
    }
}

#[test]
fn a_held_note_keeps_it_going_and_a_new_note_glides_without_a_click() {
    for k in 0..LAYERS.len() {
        let mut a = Ambience::new(SR);
        a.reset(1);
        a.set(k, 0.6, 0.5, 0.05, 2.0);
        a.note_on(40, 0.8);
        let n = secs(30.0);
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let mid = secs(10.0);
        a.render(1.0, &mut l[..mid], &mut r[..mid]);
        // Legato to a fifth higher, then the first key up.
        a.note_on(47, 0.8);
        a.note_off(40);
        a.render(1.0, &mut l[mid..], &mut r[mid..]);
        // The pitch glides there.
        let want = 440.0 * ((47.0f32 - 69.0) / 12.0).exp2();
        assert!((a.pitch() / want - 1.0).abs() < 0.01, "{}", LAYERS[k]);
        // Still sounding at the end (infinite while held).
        let tail = rms(&l[n - secs(5.0)..]);
        assert!(db(tail) > -55.0, "{} died: {}", LAYERS[k], db(tail));
        // No click at the change: the sample-to-sample step around it is no
        // larger than the layer's own steps elsewhere.
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let around = step(&l[mid - 256..mid + 256]);
        let usual = step(&l[secs(3.0)..secs(9.0)]).max(1e-4);
        assert!(
            around <= usual * 1.5 + 1e-3,
            "{}: a click at the note change ({around} vs {usual})",
            LAYERS[k]
        );
    }
}

#[test]
fn layers_are_level_matched() {
    // The texture voices' level through a channel is the reference: an
    // ambience layer sits within a few dB of their median plus 6 dB (the
    // sparse Cave Drip by its peaks).
    let level = |src: usize, voice: usize| {
        let mut p = instance(SR);
        let v = solo(0, src, voice);
        let n = secs(12.0);
        let (l, r) = render(&mut p, &v, &[(0, on(43, 0.8))], n);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        (db(rms(&l[secs(4.0)..])), db(peak(&l[secs(4.0)..])))
    };
    let mut tex: Vec<f32> = (0..6).map(|k| level(SRC_TEXTURE, k).0).collect();
    tex.sort_by(f32::total_cmp);
    // A layer is a whole place, so it sits 6 dB over the texture beds
    // (still under a drone at the same fader).
    let reference = 0.5 * (tex[2] + tex[3]) + 6.0;
    let mut report = format!("target {reference:.1} dB\n");
    let mut bad = Vec::new();
    for k in 0..LAYERS.len() {
        let (body, pk) = level(SRC_AMBIENCE, k);
        report += &format!("{:11} rms {body:6.1} dB peak {pk:6.1} dB\n", LAYERS[k]);
        let off = if k == crate::ambience::CAVE_DRIP {
            pk - (reference + 12.0)
        } else {
            body - reference
        };
        if off.abs() > 3.0 || pk > 0.0 {
            bad.push(format!("{} {off:+.1} dB", LAYERS[k]));
        }
    }
    eprintln!("{report}");
    assert!(bad.is_empty(), "not level matched: {bad:?}");
}

#[test]
fn a_channel_of_ambience_does_not_allocate_and_goes_idle() {
    let mut p = instance(SR);
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 0.0;
        v[ch(c, C_SOURCE)] = SRC_AMBIENCE as f32;
        v[ch(c, C_VOICE)] = c as f32;
        v[ch(c, C_RELEASE)] = 500.0;
    }
    // Warm up (the engines' first use).
    render(&mut p, &v, &[(0, on(41, 0.8))], secs(1.0));
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let mut allocs = 0;
    let notes = [
        Note {
            offset: 3,
            kind: off(41),
            channel: 0,
        },
        Note {
            offset: 9,
            kind: on(48, 0.7),
            channel: 0,
        },
    ];
    for i in 0..secs(8.0) / 256 {
        let ev: &[Note] = if i == 40 { &notes } else { &[] };
        let a0 = alloc_count::this_thread();
        p.damb
            .process(&v, &Transport::default(), ev, &mut l, &mut r, &mut []);
        allocs += alloc_count::this_thread() - a0;
    }
    assert_eq!(allocs, 0, "the ambience allocated");
    // Key up: it fades with the release and the channel stops rendering it.
    let ev = [Note {
        offset: 0,
        kind: off(48),
        channel: 0,
    }];
    p.damb
        .process(&v, &Transport::default(), &ev, &mut l, &mut r, &mut []);
    for _ in 0..secs(20.0) / 256 {
        p.damb
            .process(&v, &Transport::default(), &[], &mut l, &mut r, &mut []);
    }
    let core = &p.damb.cores[p.damb.active];
    for c in 0..CHANNELS {
        assert!(core[c].amb.idle(), "channel {c} still busy");
    }
    // A step to another source keeps it clean (the keyswitch steps past
    // Input into the ambience and on to the drone).
    let (l, r) = render_blocks(
        &mut p,
        &v,
        &[(0, on(36, 0.8))],
        secs(1.0),
        &[64, 300],
        Transport::default(),
    );
    assert!(l
        .iter()
        .chain(r.iter())
        .all(|x| x.is_finite() && x.abs() < 1.0));
}

#[test]
fn the_keyswitch_steps_into_the_ambience() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[ch(0, C_SOURCE)] = SRC_INPUT as f32;
    p.shared.apply(&v, "t", false);
    // Keyswitch zone C-1: channel 1's source step is key 12 + 6 = 18.
    let ks = KS_ROOTS[v[KS_ZONE] as usize] + 18;
    render(&mut p, &v, &[(0, on(ks, 0.8)), (100, off(ks))], 512);
    assert_eq!(p.shared.get(ch(0, C_SOURCE)) as usize, SRC_AMBIENCE);
    let v = p.shared.snapshot();
    render(&mut p, &v, &[(0, on(ks, 0.8)), (100, off(ks))], 512);
    assert_eq!(p.shared.get(ch(0, C_SOURCE)) as usize, SRC_DRONE);
}

/// RITUAL plays the layers (its notes), fades them, and a scene morphs
/// their Character and Motion.
#[test]
fn ritual_fades_and_morphs_the_layers() {
    let _alone = crate::tests::alone();
    let mut p = instance(SR);
    let mut v = defaults();
    let levels: [&[usize]; 4] = [&[0, 1], &[0, 1, 2], &[0, 1, 2, 3], &[0, 1, 2, 3, 4, 5]];
    for (s, on_) in levels.iter().enumerate() {
        for c in 0..CHANNELS {
            v[ch(c, C_SOURCE)] = SRC_AMBIENCE as f32;
            v[ch(c, C_VOICE)] = c as f32;
            v[ch(c, C_MUTE)] = if on_.contains(&c) { 0.0 } else { 1.0 };
            v[ch(c, C_ATTACK)] = 300.0;
            v[ch(c, C_RELEASE)] = 1500.0;
            v[ch(c, C_CHARACTER)] = 15.0 + 25.0 * s as f32;
            v[ch(c, C_MOTION)] = 80.0 - 20.0 * s as f32;
        }
        p.shared.apply(&v, "ambience ritual", false);
        Damb::store_scene(&p.shared, s);
    }
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = if c < 2 { 0.0 } else { 1.0 };
        v[ch(c, C_CHARACTER)] = 15.0;
    }
    p.shared.apply(&v, "ambience ritual", false);
    v[R_ON] = 1.0;
    v[R_ACTIVITY] = 100.0;
    v[R_LENGTH] = 0.0;
    v[R_ARC] = 0.0;
    v[R_PLAY] = 1.0; // root: RITUAL holds the notes itself
    let mut b = 0.0f64;
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let mut out = Vec::with_capacity(secs(150.0));
    let mut ext_min = [1.0f32; CHANNELS];
    let mut ext_max = [0.0f32; CHANNELS];
    let mut chr_seen = (f32::MAX, f32::MIN);
    let mut allocs = 0;
    for i in 0..secs(150.0) / 256 {
        let t = Transport {
            playing: true,
            tempo: 240.0,
            beats: Some(b),
            ..Default::default()
        };
        let a0 = alloc_count::this_thread();
        p.damb.process(&v, &t, &[], &mut l, &mut r, &mut []);
        if i > 100 {
            allocs += alloc_count::this_thread() - a0;
        }
        b += 256.0 * 4.0 / SR as f64;
        out.extend_from_slice(&l);
        for c in 0..CHANNELS {
            let e = p.damb.cores[p.damb.active][c].ext[1];
            ext_min[c] = ext_min[c].min(e);
            ext_max[c] = ext_max[c].max(e);
        }
        let ch0 = p.damb.vals[ch(0, C_CHARACTER)];
        chr_seen = (chr_seen.0.min(ch0), chr_seen.1.max(ch0));
    }
    assert_eq!(allocs, 0, "RITUAL over the layers allocated");
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.0));
    assert!(db(rms(&out[secs(10.0)..])) > -50.0, "RITUAL played nothing");
    // Some channel faded in or out over the arc.
    let faded = (0..CHANNELS).any(|c| ext_max[c] - ext_min[c] > 0.5);
    assert!(faded, "no fade: {ext_min:?} {ext_max:?}");
    // The scenes' Character reached the layers (morphed, so values in
    // between were passed through).
    assert!(chr_seen.1 - chr_seen.0 > 20.0, "{chr_seen:?}");
}

#[test]
fn descent_brings_an_ambience_layer_forward() {
    let mut v = defaults();
    v[ch(5, C_SOURCE)] = SRC_AMBIENCE as f32;
    v[ch(5, C_MUTE)] = 0.0;
    let m = crate::descent::factory_map(&v);
    let ids: Vec<(usize, f32)> = m.iter().collect();
    assert!(
        ids.iter().any(|(id, d)| *id == ch(5, C_LEVEL) && *d > 0.0),
        "{ids:?}"
    );
    // Its filter is not one of those closing.
    assert!(!ids.iter().any(|(id, _)| *id == ch(5, C_CUTOFF)));
    // Without an ambience channel the mapping is as in 0.22.
    let w = defaults();
    assert!(!crate::descent::factory_map(&w)
        .iter()
        .any(|(id, d)| PARAMS[id].key.ends_with("_level") && d > 0.0));
}

/// The new factory patches play their ambience and sit in the loudness
/// window (the full check is `factory_patches_sit_near_minus_17_lufs`).
#[test]
fn the_ambience_patches_use_the_layers() {
    let names = crate::tests_023_amb::AMBIENCE_PATCHES;
    for name in names {
        let t = FACTORY
            .iter()
            .find(|t| niruaudio::preset::parse_preset(&PARAMS, t, true).name == *name)
            .unwrap_or_else(|| panic!("{name} missing"));
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        let n = (0..CHANNELS)
            .filter(|c| {
                pr.values[ch(*c, C_SOURCE)] as usize == SRC_AMBIENCE
                    && pr.values[ch(*c, C_MUTE)] < 0.5
            })
            .count();
        assert!(n >= 1, "{name} plays no ambience");
        assert!(pr.data.is_some(), "{name} has no scenes");
    }
}

/// The 0.23 factory patches built on the layers.
pub(crate) const AMBIENCE_PATCHES: [&str; 4] = [
    "Rust Gale Vigil",
    "Drowned Relay",
    "Tin Roof Requiem",
    "Grotto of Echoes",
];

/// Cost of each layer, the engine alone and as a channel (percent of one
/// core at 48 kHz, thread CPU scaled by the kit's reference): `cargo test
/// --release cost_per_layer -- --ignored --nocapture`.
#[test]
#[ignore]
fn cost_per_layer() {
    let _alone = crate::tests::alone();
    for k in 0..LAYERS.len() {
        let mut a = Ambience::new(SR);
        a.reset(1);
        a.set(k, 0.5, 0.5, 0.05, 1.0);
        a.note_on(40, 0.8);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        for _ in 0..secs(1.0) / 256 {
            a.render(1.0, &mut l, &mut r);
        }
        let mut eng = f64::MAX;
        for _ in 0..3 {
            let slow = niruaudio::cost::slowdown();
            let t = niruaudio::cost::thread_cpu();
            for _ in 0..secs(5.0) / 256 {
                a.render(1.0, &mut l, &mut r);
            }
            eng = eng.min((niruaudio::cost::thread_cpu() - t) / 5.0 * 100.0 / slow);
        }
        let mut v = solo(0, SRC_AMBIENCE, k);
        v[ch(0, C_SEND_A)] = 0.0;
        let mut p = instance(SR);
        render(&mut p, &v, &[(0, on(40, 0.8))], secs(1.0));
        let mut chn = f64::MAX;
        for _ in 0..3 {
            let slow = niruaudio::cost::slowdown();
            let t = niruaudio::cost::thread_cpu();
            render(&mut p, &v, &[], secs(5.0));
            chn = chn.min((niruaudio::cost::thread_cpu() - t) / 5.0 * 100.0 / slow);
        }
        eprintln!(
            "COST {:11} engine {eng:.2} %  in a channel with the master {chn:.2} %",
            LAYERS[k]
        );
        assert!(eng < 2.0, "{} costs {eng} %", LAYERS[k]);
    }
}

/// Writes the layers as WAV files to listen to (NIRUDAMB_LISTEN=dir).
#[test]
fn listen_ambience() {
    let Ok(dir) = std::env::var("NIRUDAMB_LISTEN") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    for k in 0..LAYERS.len() {
        let mut p = instance(SR);
        let mut v = solo(0, SRC_AMBIENCE, k);
        v[ch(0, C_ATTACK)] = 1500.0;
        let ev = [
            (0, on(40, 0.8)),
            (secs(10.0), on(45, 0.8)),
            (secs(10.0), off(40)),
        ];
        let (l, r) = render(&mut p, &v, &ev, secs(20.0));
        let name = format!("ambience-{}.wav", LAYERS[k]).replace(' ', "_");
        std::fs::write(
            dir.join(name),
            niruaudio::wav::write(SR as u32, 16, false, &[l, r]),
        )
        .unwrap();
    }
}

/// The ambience patches' loudness in the audit render (the same as
/// `factory_patches_sit_near_minus_17_lufs`), inside the 0.20 window:
/// `cargo test --release ambience_patches_loudness -- --ignored --nocapture`.
#[test]
#[ignore]
fn ambience_patches_loudness() {
    let _alone = crate::tests::alone();
    let mut bad = Vec::new();
    for t in FACTORY.iter() {
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        if !AMBIENCE_PATCHES.contains(&pr.name.as_str()) {
            continue;
        }
        let (name, l, r) = crate::tests_p2_b::audit_render(t);
        let lufs = nirumasterlab_core::offline::integrated(&l, &r, SR as u32);
        eprintln!("LUFS {name:24} {lufs:6.1}");
        if !(-19.9..=-14.8).contains(&lufs) {
            bad.push(format!("{name} {lufs:.1}"));
        }
    }
    assert!(bad.is_empty(), "outside the 0.20 window: {bad:?}");
}
