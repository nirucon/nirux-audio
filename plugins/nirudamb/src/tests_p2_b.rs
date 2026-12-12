//! Regression tests for the 0.19.0 audit's phase 2 items 4 (scenes hold
//! the 0.19 rows) and 8 (factory loudness).
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::Damb;
use crate::tests::{defaults, instance};
use crate::tests_fix::patch;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;

fn secs(s: f64) -> usize {
    (s * SR as f64) as usize
}

fn host(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        tsig: None,
        bar_start: None,
    }
}

fn on(key: u8, vel: f32) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::On { key, velocity: vel },
        channel: 0,
    }
}

fn off(key: u8) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::Off { key, velocity: 0.0 },
        channel: 0,
    }
}

/// Run `n` samples at 120 BPM from `*at` (in 480 sample blocks), notes at
/// the start; the output.
fn run(p: &mut NiruDamb, v: &[f32], notes: &[Note], n: usize, at: &mut usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut l = [0.0f32; 480];
    let mut r = [0.0f32; 480];
    let mut done = 0;
    while done < n {
        let len = 480.min(n - done);
        let t = host(120.0, *at as f64 / SR as f64 * 2.0);
        let ev: &[Note] = if done == 0 { notes } else { &[] };
        p.damb
            .process(v, &t, ev, &mut l[..len], &mut r[..len], &mut []);
        out.extend_from_slice(&l[..len]);
        done += len;
        *at += len;
    }
    out
}

/// The 0.19 rows this file moves, with a value other than the default.
fn moved() -> Vec<(usize, f32)> {
    vec![
        (cx(0, CX_FX), FX_GRAIN as f32),
        (cx(0, CX_AMOUNT), 90.0),
        (cx(0, CX_FX_MIX), 80.0),
        (SPACE_MIX, 70.0),
        (DISTANCE, 40.0),
        (BREATH, 30.0),
        (P_LEVEL, -12.0),
        (P_SEND_B, 60.0),
    ]
}

/// Store the patch as scene 1 and the patch with `moved()` as scene 2,
/// through the editor's STORE (`Damb::store_scene`).
fn store_two(p: &NiruDamb, v: &[f32]) {
    p.shared.apply(v, "test", false);
    Damb::store_scene(&p.shared, 0);
    let mut v2 = v.to_vec();
    for (id, x) in moved() {
        v2[id] = x;
    }
    p.shared.apply(&v2, "test", false);
    Damb::store_scene(&p.shared, 1);
    p.shared.apply(v, "test", false);
}

/// Scene STORE keeps the 0.19 rows and a scene change morphs them there and
/// back (0.19.0 kept them at the patch's values: FX Amount stayed 50).
#[test]
fn a_scene_holds_and_morphs_the_019_rows() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[MORPH] = 0.0; // Cut
    store_two(&p, &v);
    let mut at = 0;
    run(&mut p, &v, &[], 4800, &mut at);
    v[SCENE] = 1.0;
    run(&mut p, &v, &[], 4800, &mut at);
    for (id, x) in moved() {
        assert_eq!(p.damb.vals[id], x, "scene 2 {}", PARAMS[id].key);
    }
    v[SCENE] = 0.0;
    run(&mut p, &v, &[], 4800, &mut at);
    let d = defaults();
    for (id, _) in moved() {
        assert_eq!(p.damb.vals[id], d[id], "back on scene 1 {}", PARAMS[id].key);
    }
}

/// Continuous 0.19 rows glide over the morph; a choice switches at the
/// start when it turns something on and at the end when it turns it off.
#[test]
fn choice_rows_switch_at_the_start_or_the_end() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[MORPH] = 3.0; // 1 bar, 2 s at 120 BPM
    store_two(&p, &v);
    let mut at = 0;
    run(&mut p, &v, &[on(48, 0.8)], secs(1.0), &mut at);
    v[SCENE] = 1.0;
    let mut out = run(&mut p, &v, &[], secs(1.0), &mut at);
    let amt = p.damb.vals[cx(0, CX_AMOUNT)];
    assert!(amt > 55.0 && amt < 85.0, "halfway {amt}");
    assert_eq!(
        p.damb.vals[cx(0, CX_FX)],
        FX_GRAIN as f32,
        "on at the start"
    );
    out.extend(run(&mut p, &v, &[], secs(1.5), &mut at));
    assert_eq!(p.damb.vals[cx(0, CX_AMOUNT)], 90.0);
    // Back: the effect stays while its amounts glide down, then goes off.
    v[SCENE] = 0.0;
    out.extend(run(&mut p, &v, &[], secs(1.0), &mut at));
    assert_eq!(
        p.damb.vals[cx(0, CX_FX)],
        FX_GRAIN as f32,
        "still on halfway"
    );
    out.extend(run(&mut p, &v, &[], secs(1.5), &mut at));
    assert_eq!(p.damb.vals[cx(0, CX_FX)], FX_OFF as f32, "off at the end");
    // No clicks where the slot switches (its 30 ms crossfade).
    let jump = out
        .windows(2)
        .fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(jump < 0.05, "max jump {jump}");
    assert!(out.iter().all(|s| s.is_finite()));
}

/// Mutes cross over a morph: the channel a scene brings in is unmuted at
/// the start and the one it takes out is muted at the end (0.19 did the
/// opposite, a gap of the whole morph in which neither played), and PULSE
/// Mute does the same.
#[test]
fn mutes_cross_over_the_morph() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[MORPH] = 3.0; // 1 bar, 2 s at 120 BPM
    v[ch(0, C_MUTE)] = 0.0;
    v[ch(1, C_MUTE)] = 1.0;
    v[P_MUTE] = 1.0;
    p.shared.apply(&v, "test", false);
    Damb::store_scene(&p.shared, 0);
    let mut v2 = v.clone();
    v2[ch(0, C_MUTE)] = 1.0;
    v2[ch(1, C_MUTE)] = 0.0;
    v2[P_MUTE] = 0.0;
    p.shared.apply(&v2, "test", false);
    Damb::store_scene(&p.shared, 1);
    p.shared.apply(&v, "test", false);
    let mut at = 0;
    run(&mut p, &v, &[], secs(0.5), &mut at);
    v[SCENE] = 1.0;
    run(&mut p, &v, &[], secs(0.2), &mut at);
    let m = |p: &NiruDamb| {
        (
            p.damb.vals[ch(0, C_MUTE)],
            p.damb.vals[ch(1, C_MUTE)],
            p.damb.vals[P_MUTE],
        )
    };
    assert_eq!(
        m(&p),
        (0.0, 0.0, 0.0),
        "start: both channels and PULSE play"
    );
    run(&mut p, &v, &[], secs(2.5), &mut at);
    assert_eq!(m(&p), (1.0, 0.0, 0.0), "end: channel 1 muted");
    // And back.
    v[SCENE] = 0.0;
    run(&mut p, &v, &[], secs(0.2), &mut at);
    assert_eq!(m(&p), (0.0, 0.0, 0.0), "back, start: all play");
    run(&mut p, &v, &[], secs(2.5), &mut at);
    assert_eq!(
        m(&p),
        (0.0, 1.0, 1.0),
        "back, end: channel 2 and PULSE muted"
    );
}

/// A scene saved before 0.20 (no 0.19 rows) leaves them to the patch: a
/// morph to it brings back the patch's value (as last set by hand), not
/// the value the scene before it had.
#[test]
fn an_old_scene_leaves_the_019_rows_to_the_patch() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[MORPH] = 0.0;
    store_two(&p, &v);
    // Scenes 1 and 3 as 0.19 saved them: the 0.18 rows, no 0.19 region.
    for k in 0..SCENE_WORDS {
        let w = p.shared.data_get(k);
        p.shared.data_set(2 * SCENE_WORDS + k, w);
    }
    for w in 0..SCENE2_WORDS {
        p.shared.data_set(scene2_mask_word(0, 0) + w, 0);
    }
    let mut at = 0;
    run(&mut p, &v, &[], 4800, &mut at);
    // The hand turns FX Amount on scene 1 (which does not hold it): the
    // patch's value.
    v[cx(0, CX_AMOUNT)] = 30.0;
    run(&mut p, &v, &[], 4800, &mut at);
    v[SCENE] = 1.0;
    run(&mut p, &v, &[], 4800, &mut at);
    assert_eq!(p.damb.vals[cx(0, CX_AMOUNT)], 90.0);
    v[SCENE] = 2.0;
    run(&mut p, &v, &[], 4800, &mut at);
    assert_eq!(p.damb.vals[cx(0, CX_AMOUNT)], 30.0, "the patch's value");
    assert_eq!(p.damb.vals[SPACE_MIX], PARAMS[SPACE_MIX].default);
}

/// A state saved by 0.19 (data words up to the PULSE patterns) loads as it
/// was: every scene leaves the 0.19 rows to the patch.
#[test]
fn an_old_state_loads_unchanged() {
    let src = instance(SR);
    let v = patch(&src, "Grain Reliquary");
    let hex = src.shared.data_hex();
    let old = &hex[..SCENE2_BASE * 8];
    let mut p = instance(SR);
    p.shared.apply(&v, "Grain Reliquary", false);
    p.shared.set_data_hex(old);
    for i in SCENE2_BASE..DATA_LEN {
        assert_eq!(p.shared.data_get(i), 0);
    }
    let mut v = v;
    v[MORPH] = 0.0;
    let mut at = 0;
    run(&mut p, &v, &[], 4800, &mut at);
    for s in [3.0, 1.0, 2.0, 0.0] {
        v[SCENE] = s;
        run(&mut p, &v, &[], 4800, &mut at);
        for id in SCENE2_IDS.iter() {
            assert_eq!(p.damb.vals[*id], v[*id], "scene {s} {}", PARAMS[*id].key);
        }
    }
}

/// The factory scenes' 0.19 rows in the data line are what their text
/// says (examples/scenes.rs was run), and only those rows are held.
#[test]
fn factory_scene_rows_match_their_text() {
    let mut used = 0;
    for text in FACTORY.iter() {
        let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
        let data = pr.data.clone().unwrap_or_default();
        let word = |i: usize| {
            data.get(i * 8..i * 8 + 8)
                .map(|w| u32::from_str_radix(w, 16).unwrap())
                .unwrap_or(0)
        };
        for s in 0..SCENE_COUNT {
            let mut want = vec![None; SCENE2_LEN];
            let line = text
                .lines()
                .find(|l| l.starts_with(&format!("scene{} = ", s + 1)));
            if let Some(line) = line {
                for item in line.split('"').nth(1).unwrap().split_whitespace() {
                    let (k, x) = item.split_once('=').unwrap();
                    let id = niruaudio::param::find(&PARAMS, k).unwrap();
                    if let Some(k2) = SCENE2_IDS.iter().position(|i| *i == id) {
                        want[k2] = PARAMS[id].parse(&x.replace('_', " "));
                        used += 1;
                    }
                }
            }
            for k2 in 0..SCENE2_LEN {
                let held = word(scene2_mask_word(s, k2 / 32)) & (1 << (k2 % 32)) != 0;
                assert_eq!(held, want[k2].is_some(), "{} scene {}", pr.name, s + 1);
                if let Some(x) = want[k2] {
                    assert_eq!(f32::from_bits(word(scene2_value_word(s, k2))), x);
                }
            }
        }
    }
    assert!(used >= 15, "factory scenes moving 0.19 rows: {used}");
}

/// The audit's render of a patch (damb-audit tests_audit.rs
/// audit_i_patch_renders): a five note chord for 30 s, scenes 1 to 4
/// every 7.5 s, the host playing (PULSE runs), then 10 s of release.
pub(crate) fn audit_render(text: &str) -> (String, Vec<f32>, Vec<f32>) {
    let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
    let mut p = instance(SR);
    p.shared.apply(&pr.values, &pr.name, false);
    if let Some(d) = &pr.data {
        p.shared.set_data_hex(d);
    }
    let mut v = pr.values.clone();
    let bpm = v[TEMPO] as f64;
    let n = secs(40.0);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let keys = [(36, 0.8), (43, 0.7), (48, 0.7), (55, 0.6), (60, 0.6)];
    let mut pos = 0;
    while pos < n {
        let end = (pos + 512).min(n);
        let tsec = pos as f64 / SR as f64;
        let mut ev = Vec::new();
        if pos == 0 {
            ev.extend(keys.iter().map(|(k, vel)| on(*k, *vel)));
        }
        if pos <= secs(30.0) && end > secs(30.0) {
            ev.extend(keys.iter().map(|(k, _)| off(*k)));
        }
        v[SCENE] = ((tsec / 7.5) as usize).min(3) as f32;
        let t = host(bpm, tsec * bpm / 60.0);
        p.damb
            .process(&v, &t, &ev, &mut l[pos..end], &mut r[pos..end], &mut []);
        pos = end;
    }
    (pr.name, l, r)
}

/// Integrated loudness (ITU-R BS.1770, as ffmpeg's ebur128) of every
/// factory patch's audit render, on all cores.
pub(crate) fn factory_lufs() -> Vec<(String, f32)> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let out = std::sync::Mutex::new(vec![(String::new(), 0.0f32); FACTORY.len()]);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(FACTORY.len());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= FACTORY.len() {
                    break;
                }
                let (name, l, r) = audit_render(FACTORY[i]);
                let lufs = nirumasterlab_core::offline::integrated(&l, &r, SR as u32);
                out.lock().unwrap()[i] = (name, lufs);
            });
        }
    });
    out.into_inner().unwrap()
}

/// Patches meant to sit quieter (a live set's opening, the audio input).
const LOUDNESS_EXEMPT: [&str; 2] = ["Live Opening", "Live Input"];
pub(crate) const LUFS_TARGET: f32 = -17.0;
pub(crate) const LUFS_SPREAD: f32 = 3.5;

/// Every factory patch plays at about the same loudness: -17 LUFS within
/// 3.5 LU (0.19.0 had -26.9 to -13.0). It renders 35 minutes of sound on
/// every core, which would starve the timing tests running beside it, so
/// CI runs it on its own after the other tests:
///   cargo test --release -p nirudamb --lib factory_patches_sit -- --ignored
#[test]
#[ignore]
fn factory_patches_sit_near_minus_17_lufs() {
    let _alone = crate::tests::alone();
    let all = factory_lufs();
    let mut bad = Vec::new();
    for (i, (name, lufs)) in all.iter().enumerate() {
        eprintln!("LUFS {:02} {name:24} {lufs:6.1}", i + 1);
        if LOUDNESS_EXEMPT.contains(&name.as_str()) {
            continue;
        }
        if (lufs - LUFS_TARGET).abs() > LUFS_SPREAD {
            bad.push(format!("{name} {lufs:.1}"));
        }
    }
    assert!(bad.is_empty(), "outside -17 +-3.5 LUFS: {bad:?}");
}
