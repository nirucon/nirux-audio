//! The factory presets: complete and clean files, snapshots that load and
//! recall, and every preset at the same loudness with the level phrase
//! (`examples/common/audition.rs`, the one `examples/presets.rs` levels
//! them with).
use crate as four_t;
#[path = "../examples/common/audition.rs"]
mod audition;

use crate::params::*;
use crate::snap;
use crate::FACTORY;
use niruaudio::param::{find, Kind};
use niruaudio::preset::parse_preset;

fn words(hex: &str) -> Vec<u32> {
    hex.as_bytes()
        .chunks(8)
        .map(|c| u32::from_str_radix(std::str::from_utf8(c).unwrap(), 16).expect("hex"))
        .collect()
}

#[test]
fn factory_presets_are_complete_and_clean() {
    assert!(FACTORY.len() >= 60, "{} presets", FACTORY.len());
    let mut names = std::collections::HashSet::new();
    for (n, text) in FACTORY.iter().enumerate() {
        let p = parse_preset(&PARAMS, text, true);
        if n == 0 {
            assert_eq!(p.name, "Init");
        }
        assert!(names.insert(p.name.clone()), "two presets named {}", p.name);
        assert!(!p.category.is_empty() && p.category != "User", "{}", p.name);
        assert!(!p.comment.is_empty(), "{} has no comment", p.name);
        assert!(
            !p.comment.contains('\u{2014}') && !p.comment.contains('\u{2013}'),
            "{}: no long dashes",
            p.name
        );
        // Every line is a known key with a valid value.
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
            let (k, v) = line.split_once('=').expect("key = value");
            let k = k.trim();
            let id = find(&PARAMS, k).unwrap_or_else(|| panic!("{}: unknown key {k}", p.name));
            let v = v.trim().trim_matches('"');
            let x = PARAMS[id]
                .parse(v)
                .unwrap_or_else(|| panic!("{}: bad value {v} for {k}", p.name));
            if let Kind::Choice(o) = PARAMS[id].kind {
                assert!(o.contains(&v), "{}: {k} = {v}", p.name);
            }
            assert!(x.is_finite());
        }
        // The snapshots: a whole data block, snapshot 1 the preset itself.
        let d = p
            .data
            .as_deref()
            .unwrap_or_else(|| panic!("{} has no data", p.name));
        let w = words(d);
        assert_eq!(w.len(), DATA_LEN, "{}", p.name);
        assert_eq!(w[0], DATA_VERSION);
        let b = snap::snap_base(0);
        assert_eq!(w[b] & 1, 1, "{}: snapshot 1 empty", p.name);
        for (j, &id) in snap_params().iter().enumerate() {
            let v = f32::from_bits(w[b + 1 + j]);
            assert_eq!(
                PARAMS[id].sanitize(v),
                PARAMS[id].sanitize(p.values[id]),
                "{}: snapshot 1 differs in {}",
                p.name,
                PARAMS[id].key
            );
        }
    }
}

#[test]
fn snapshots_load_and_recall() {
    let mut checked = 0;
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let d = p.data.as_deref().unwrap();
        let s = audition::shared_with(&p.values, Some(d));
        let stored: Vec<usize> = (0..8).filter(|&k| snap::stored(&s, k)).collect();
        assert_eq!(stored[0], 0, "{}", p.name);
        // What was stored is what loads.
        let w = words(d);
        for &k in &stored {
            for (j, &id) in snap_params().iter().enumerate() {
                let v = f32::from_bits(w[snap::snap_base(k) + 1 + j]);
                assert_eq!(snap::value_in(&s, k, id), Some(PARAMS[id].sanitize(v)));
            }
        }
        if stored.len() < 2 {
            continue;
        }
        // Recall the last one at once and see the sound move there.
        let last = *stored.last().unwrap();
        let mut v = p.values.clone();
        v[MORPH_TIME] = 0.0;
        let (mut f, s, _h) = audition::instance(&v, Some(d));
        audition::render_with(&mut f, &s, 0.2, &[], false, |_, _| {});
        s.set(SNAPSHOT, last as f32);
        audition::render_with(&mut f, &s, 0.3, &[], false, |_, _| {});
        for &id in snap_params().iter() {
            let want = snap::value_in(&s, last, id).unwrap();
            let got = s.get(id);
            assert!(
                (got - want).abs() <= 1e-3 * (1.0 + want.abs()),
                "{}: snapshot {} left {} at {got}, not {want}",
                p.name,
                last + 1,
                PARAMS[id].key
            );
        }
        checked += 1;
    }
    assert!(checked >= 10, "only {checked} presets with snapshots");
}

/// Every preset with the level phrase: finite, under the ceiling, within
/// 2 LU of the others, and the bank near the target. `--nocapture`
/// prints the table.
#[test]
fn factory_presets_sit_at_one_level() {
    if cfg!(debug_assertions) {
        return;
    }
    let all: Vec<(String, f32, f32, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = FACTORY
            .chunks(FACTORY.len().div_ceil(6))
            .map(|ch| {
                sc.spawn(move || {
                    ch.iter()
                        .map(|t| {
                            let p = parse_preset(&PARAMS, t, true);
                            let (l, r) = audition::level_render(&p.values, p.data.as_deref());
                            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", p.name);
                            let ceil = 10f32.powf(p.values[CEILING] / 20.0);
                            (p.name, audition::lufs(&l, &r), audition::peak(&l, &r), ceil)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut l: Vec<f32> = all.iter().map(|a| a.1).collect();
    l.sort_by(f32::total_cmp);
    let median = l[l.len() / 2];
    let mut bad = Vec::new();
    for (name, lufs, peak, ceil) in &all {
        println!(
            "{name:28} {lufs:6.1} LUFS  peak {:6.1} dBFS",
            20.0 * peak.log10()
        );
        if !lufs.is_finite() || (lufs - median).abs() > 2.0 {
            bad.push(format!("{name} {lufs:.1}"));
        }
        if *peak > ceil * 1.01 {
            bad.push(format!("{name} peaks over the ceiling"));
        }
    }
    assert!(
        (median - audition::TARGET_LUFS).abs() <= 1.5,
        "the bank sits at {median:.1} LUFS"
    );
    assert!(bad.is_empty(), "median {median:.1}: {bad:?}");
}
