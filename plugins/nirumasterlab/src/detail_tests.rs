//! The detail layer (0.15): bit identity of the real-time engine at the
//! neutral defaults, bypass, solo and the live analysis tap.
use crate::engine::Engine;
use niruaudio::plugin::new_shared;
use nirumasterlab_core::chain::TrackTone;
use nirumasterlab_core::params::*;
use nirumasterlab_core::presets;

fn fnv(h: &mut u64, x: &[f32]) {
    for v in x {
        for b in v.to_bits().to_le_bytes() {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The engine as the app plays it (fixed levels, every preview).
fn engine_hash(values: &[f32]) -> u64 {
    let sr = 48000.0;
    let shared = new_shared::<crate::NiruMasterLab>();
    let mut e = Engine::new(sr);
    e.set_auto(1.5, values[LOUDNESS] + 18.0, values[LOUDNESS]);
    let (mut l, mut r) = presets::test_mix(sr, 3.0);
    for (a, b) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
        e.process(values, &TrackTone::default(), a, b, &shared, true, false);
    }
    let mut h = 0xcbf2_9ce4_8422_2325;
    fnv(&mut h, &l);
    fnv(&mut h, &r);
    h
}

/// Recorded with 0.15.0's engine (the 0.14.2 recording matched no build of
/// 0.15.0 on CI or othala; 0.16.0 is bit-identical to 0.15.0).
#[test]
fn engine_is_bit_identical_at_neutral_defaults() {
    let ps = presets::factory();
    let mut got = Vec::new();
    for name in [
        "Init",
        "Doom Weight",
        "Death Metal Modern",
        "Raw Black Metal",
    ] {
        let p = ps.iter().find(|p| p.name == name).expect(name);
        got.push((name.to_string(), engine_hash(&p.values)));
        let mut v = p.values.clone();
        v[PREVIEW] = PREVIEW_CD as f32;
        v[COMPARE] = 1.0;
        got.push((format!("{name} cd matched"), engine_hash(&v)));
    }
    let text: String = got
        .iter()
        .map(|(n, h)| format!("{n}\t{h:016x}\n"))
        .collect();
    let want = include_str!("../testdata/engine-bits.txt");
    if want.trim().is_empty() {
        panic!("record this:\n{text}");
    }
    assert_eq!(text, want);
}

#[test]
fn engine_solo_comes_from_the_display_slot_and_is_heard_after_the_meters() {
    use nirumasterlab_core::solo as listen;
    let sr = 48000.0;
    let shared = new_shared::<crate::NiruMasterLab>();
    let mut v = nirumasterlab_core::params::defaults();
    v[LEVEL_MODE] = 1.0;
    let run = |code: u32| {
        crate::detail::set_solo(&shared, code);
        let mut e = Engine::new(sr);
        let (mut l, mut r) = presets::test_mix(sr, 2.0);
        for (a, b) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
            e.process(&v, &TrackTone::default(), a, b, &shared, true, false);
        }
        let lows: f32 = l[48000..]
            .windows(2)
            .map(|w| (w[0] + w[1]).powi(2))
            .sum::<f32>();
        (lows, crate::ui::slot(&shared, crate::ui::scope::SHORT))
    };
    let (full, st_full) = run(listen::NONE);
    let (high, st_high) = run(listen::EQ_HIGH);
    // Listening to the High shelf's region drops the kick and the bass.
    assert!(high < full * 0.05, "{high} {full}");
    // The meters still see the whole master.
    assert!((st_full - st_high).abs() < 0.2, "{st_full} {st_high}");
    // Nothing of it is a parameter.
    assert!(PARAMS.iter().all(|p| !p.key.contains("solo")));
}
