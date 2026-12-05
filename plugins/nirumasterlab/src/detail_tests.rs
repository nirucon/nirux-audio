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

/// Recorded with 0.14.2's engine (before the detail layer).
#[test]
fn engine_is_bit_identical_at_neutral_defaults() {
    let ps = presets::factory();
    let mut got = Vec::new();
    for name in ["Init", "Doom Weight", "Death Metal Modern", "Raw Black Metal"] {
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
