//! The factory kits: complete and clean files, four to eight pads each,
//! eight worlds, and every kit at the same loudness with the level phrase
//! (`examples/common/audition.rs`, the one `examples/presets.rs` levels
//! them with).
use crate as pulse;
#[path = "../examples/common/audition.rs"]
mod audition;

use crate::params::*;
use crate::FACTORY;
use niruaudio::param::find;
use niruaudio::preset::parse_preset;

#[test]
fn factory_kits_are_complete_and_clean() {
    assert!(FACTORY.len() >= 40, "{} kits", FACTORY.len());
    let mut names = std::collections::HashSet::new();
    let mut worlds = std::collections::HashSet::new();
    for (n, text) in FACTORY.iter().enumerate() {
        let p = parse_preset(&PARAMS, text, true);
        if n == 0 {
            assert_eq!(p.name, "Init");
        } else {
            worlds.insert(p.category.clone());
        }
        assert!(names.insert(p.name.clone()), "{} twice", p.name);
        assert!(!p.comment.is_empty(), "{} has no comment", p.name);
        // Every key is known and every value in range.
        for line in text.lines().skip_while(|l| l.trim() != "[params]").skip(1) {
            let Some((k, _)) = line.split_once('=') else {
                continue;
            };
            assert!(find(&PARAMS, k.trim()).is_some(), "{}: {k}", p.name);
        }
        for (i, v) in p.values.iter().enumerate() {
            assert_eq!(PARAMS[i].sanitize(*v), *v, "{}: {}", p.name, PARAMS[i].key);
        }
        let used = (0..PADS)
            .filter(|&q| p.values[pp(q, P_SOURCE)] as usize != SRC_EMPTY)
            .count();
        assert!((4..=8).contains(&used), "{}: {used} pads", p.name);
        // Factory kits are all synthesized: nothing to go missing.
        assert!(p.strings.is_empty(), "{} names files", p.name);
        assert_eq!(p.values[NOTE_MAP] as usize, MAP_DRUM, "{}", p.name);
    }
    assert_eq!(worlds.len(), 8, "{worlds:?}");
}

#[test]
fn the_named_kits_are_there() {
    let names: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).name)
        .collect();
    for want in [
        "Burial Procession",
        "Cold Cathedral Floor",
        "Iron Lung Forge",
        "Chainyard",
        "Frost Ritual",
        "Heart of the Barrow",
        "Bonfire Circle",
        "Cavern Drips",
        "Mine Shaft Echo",
        "Anvil Below",
        "Bell Tower in Fog",
        "Distant Thunder Line",
        "Landslide",
        "Heartbeat Chamber",
        "Breath and Bone",
        "Rain Alley Pulse",
        "Smoke Room",
    ] {
        assert!(names.iter().any(|n| n == want), "{want} is missing");
    }
}

/// Every kit with the level phrase: finite, under the ceiling, within
/// 1 LU of the target. `--nocapture` prints the table.
#[test]
fn factory_kits_sit_at_one_level() {
    if cfg!(debug_assertions) {
        return;
    }
    let all: Vec<(String, f32, f32)> = std::thread::scope(|sc| {
        let hs: Vec<_> = FACTORY
            .chunks(FACTORY.len().div_ceil(6))
            .map(|ch| {
                sc.spawn(move || {
                    ch.iter()
                        .map(|t| {
                            let p = parse_preset(&PARAMS, t, true);
                            let (l, r) = audition::level_render(&p.values);
                            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", p.name);
                            (p.name, audition::lufs(&l, &r), audition::peak(&l, &r))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut bad = Vec::new();
    for (name, lufs, peak) in &all {
        println!(
            "{name:28} {lufs:6.1} LUFS  peak {:6.1} dBFS",
            20.0 * peak.log10()
        );
        if !lufs.is_finite() || (lufs - audition::TARGET_LUFS).abs() > 1.0 {
            bad.push(format!("{name} {lufs:.1}"));
        }
        if *peak > pulse::master::CEILING + 1e-4 {
            bad.push(format!("{name} peaks over the ceiling"));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}
