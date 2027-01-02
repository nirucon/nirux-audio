//! 1.19 mix: an insert's MIX knob keeps the dry path lined up with the
//! plugin's latency (a null against a plain track), blends linearly, and
//! at 100 % is the same as before. 1.19 cpu: plugins are timed only
//! while asked.
use super::host::{pair, render};
use super::media::write_wav_f32;
use super::rt::Cmd;
use super::tests::{audio_clip, op, tmp};
use crate::model::*;
use crate::ops::{Op, TrackField};

fn noise(seed: u32, n: usize) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.4
        })
        .collect()
}

/// Track A (the same noise) with NIRUDIST (it has a latency: it
/// oversamples), and track B plain with its phase flipped. Returns the
/// project and A's insert.
fn project(d: &std::path::Path) -> (Project, u32) {
    let mut p = Project::new("fxmix");
    p.master.limiter = false;
    let f = "media/n.wav";
    write_wav_f32(&d.join(f), 48000, &[&noise(7, 24000)]).unwrap();
    for name in ["A", "B"] {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        );
        let id = p.tracks.last().unwrap().id;
        op(
            &mut p,
            Op::AddClip {
                track: id,
                clip: audio_clip(f, 0.0, 24000),
            },
        );
    }
    let (a, b) = (p.tracks[0].id, p.tracks[1].id);
    op(
        &mut p,
        Op::AddSlot {
            track: a,
            plugin: "nirudist".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: b,
            field: TrackField::Phase(true),
        },
    );
    let slot = p.tracks[0].fx[0].id;
    (p, slot)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn an_insert_at_mix_zero_nulls_against_the_same_plain_track() {
    let d = tmp("fxmix-null");
    let (mut p, slot) = project(&d);
    let lat = crate::plugins::find("nirudist")
        .unwrap()
        .instantiate("", 48000.0, 1024)
        .latency();
    assert!(lat > 0, "the test needs a plugin with a latency");
    // 100 %: the plugin alone (as before 1.19): no null.
    let (wet, _) = render(&p, &d, 48000.0, 0, 20000, 512);
    assert!(peak(&wet[2000..]) > 0.01);
    // MIX 0: only the dry path, delayed by the latency, as PDC delays
    // track B: they cancel to the last bit.
    op(&mut p, Op::SetFxMix { id: slot, mix: 0.0 });
    assert_eq!(p.fx_mix_of(slot), 0.0);
    let (dry, _) = render(&p, &d, 48000.0, 0, 20000, 512);
    // (The first block glides from 100 % to the knob.)
    assert!(
        peak(&dry[1024..]) < 1e-6,
        "not aligned: {}",
        peak(&dry[1024..])
    );
    // 50 %: half of each, linearly (B cancels the dry half).
    op(&mut p, Op::SetFxMix { id: slot, mix: 0.5 });
    let (half, _) = render(&p, &d, 48000.0, 0, 20000, 512);
    let err = half[1024..]
        .iter()
        .zip(&wet[1024..])
        .map(|(h, w)| (h - 0.5 * w).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-5, "not linear: {err}");
    // Back to 100 %: the entry goes, and the sound is what it was.
    op(&mut p, Op::SetFxMix { id: slot, mix: 1.0 });
    assert!(p.fx_mix.is_empty());
    let (again, _) = render(&p, &d, 48000.0, 0, 20000, 512);
    assert_eq!(again, wet);
    // Saved only when used: a project without it reads as before.
    let text = serde_json::to_string(&p).unwrap();
    assert!(!text.contains("fx_mix"));
    op(
        &mut p,
        Op::SetFxMix {
            id: slot,
            mix: 0.25,
        },
    );
    let text = serde_json::to_string(&p).unwrap();
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back.fx_mix_of(slot), 0.25);
    // Removing the plugin forgets its MIX.
    op(&mut p, Op::RemoveSlot { id: slot });
    assert!(p.fx_mix.is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_dry_path_is_made_on_the_control_side_and_follows_the_knob() {
    let d = tmp("fxmix-host");
    let (mut p, slot) = project(&d);
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    assert!(!host.slots[&slot].dry);
    op(&mut p, Op::SetFxMix { id: slot, mix: 0.3 });
    host.sync(&p, &d);
    assert!(host.slots[&slot].dry);
    let prog = |rt: &super::rt::Rt| {
        rt.program().map(|pr| {
            pr.tracks
                .iter()
                .map(|t| t.fx_mix.clone())
                .collect::<Vec<_>>()
        })
    };
    super::tests::run(&mut rt, &mut host, 1, 256, None);
    assert_eq!(prog(&rt), Some(vec![vec![0.3], vec![]]));
    op(&mut p, Op::SetFxMix { id: slot, mix: 1.0 });
    host.sync(&p, &d);
    assert!(!host.slots[&slot].dry);
    super::tests::run(&mut rt, &mut host, 1, 256, None);
    assert_eq!(prog(&rt), Some(vec![vec![], vec![]]));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn plugins_are_timed_only_while_asked() {
    use std::sync::atomic::Ordering;
    let d = tmp("fxtime");
    let (p, slot) = project(&d);
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let idx = host.slots[&slot].idx;
    for _ in 0..40 {
        super::tests::run(&mut rt, &mut host, 1, 480, None);
    }
    assert_eq!(rt.status.slot_ns[idx].load(Ordering::Relaxed), 0);
    rt.status.fx_time.store(true, Ordering::Relaxed);
    for _ in 0..40 {
        super::tests::run(&mut rt, &mut host, 1, 480, None);
    }
    assert!(rt.status.slot_ns[idx].load(Ordering::Relaxed) > 0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_dry_line_lines_up_with_any_latency_and_glides() {
    use crate::plugins::DryLine;
    // A "plugin" that only delays by `lat`: at MIX 0 the output is the
    // input delayed by `lat` too, whatever the block sizes.
    for lat in [0usize, 1, 37, 512, 4000] {
        let mut d = DryLine::new();
        let x = noise(lat as u32 + 1, 9000);
        let mut delay = vec![0.0f32; lat];
        let mut out = Vec::new();
        let mut k = 0;
        for n in [100usize, 256, 1024, 7, 513].iter().cycle() {
            if k >= x.len() {
                break;
            }
            let n = (*n).min(x.len() - k);
            let (mut l, mut r) = (x[k..k + n].to_vec(), x[k..k + n].to_vec());
            d.push(&l, &r);
            // The plugin: a pure delay of `lat`.
            for (i, v) in l.clone().iter().enumerate() {
                delay.push(*v);
                l[i] = delay.remove(0);
                r[i] = l[i];
            }
            d.blend(&mut l, &mut r, lat, 0.0);
            out.extend_from_slice(&l);
            k += n;
        }
        // After the first block's glide: exactly the delayed input.
        for i in 200..x.len() {
            let want = if i >= lat { x[i - lat] } else { 0.0 };
            assert!((out[i] - want).abs() < 1e-6, "lat {lat} at {i}");
        }
    }
    let d = DryLine::new();
    assert!(!d.active(1.0) && d.active(0.99));
}
