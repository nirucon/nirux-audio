//! 1.7.0 timing: the click comes out with the mix (both late by the mix
//! delay), a plugin's latency that changes after it was made reaches the
//! plugin delay compensation (NIRURIG with a capture at another rate),
//! and a track's TIME OFFSET moves its notes and clips sample exactly,
//! in playback and in renders alike.
use super::host::{pair, render, Host};
use super::media::write_wav_f32;
use super::rt::{Cmd, Rt};
use super::tests::{audio_clip, midi_clip, op, tmp};
use crate::model::*;
use crate::ops::{Op, TrackField};
use std::path::{Path, PathBuf};

const RATE: f32 = 48000.0;
/// A quarter at 120 BPM.
const BEAT: usize = 24_000;

/// `key = value` in a plugin state (added when missing).
fn set_line(state: &str, key: &str, val: &str) -> String {
    let mut found = false;
    let mut out: Vec<String> = state
        .lines()
        .map(|l| match l.split_once('=') {
            Some((k, _)) if k.trim() == key => {
                found = true;
                format!("{key} = {val}")
            }
            _ => l.to_string(),
        })
        .collect();
    if !found {
        out.push(format!("{key} = {val}"));
    }
    out.join("\n") + "\n"
}

/// A full-scale impulse, then silence (`n` frames, mono).
fn impulse_wav(d: &Path, name: &str, n: usize) -> String {
    let mut x = vec![0.0f32; n];
    x[0] = 0.8;
    let rel = format!("media/{name}.wav");
    write_wav_f32(&d.join(&rel), RATE as u32, &[&x]).unwrap();
    rel
}

/// Noise (`n` frames, mono, deterministic).
fn noise_wav(d: &Path, n: usize) -> String {
    let mut seed = 7u32;
    let x: Vec<f32> = (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.5
        })
        .collect();
    write_wav_f32(&d.join("media/noise.wav"), RATE as u32, &[&x]).unwrap();
    "media/noise.wav".into()
}

fn add_track(p: &mut Project, kind: TrackKind, name: &str, plugin: Option<&str>) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind,
            name: name.into(),
            plugin: plugin.map(|s| s.to_string()),
            index: None,
        },
    );
    p.tracks.last().unwrap().id
}

fn set_offset(p: &mut Project, id: u32, ms: f32) {
    op(
        p,
        Op::SetTrack {
            id,
            field: TrackField::TimeOffset(ms),
        },
    );
}

/// The project's click on the cue output, the voice off.
fn with_click(mut p: Project) -> Project {
    p.click.on = true;
    p.click.voice = false;
    p.click.out = ClickOut::Cue;
    p
}

/// Play from `from` for `frames`: (main left, cue left minus main left,
/// that is the click alone).
fn play(host: &mut Host, rt: &mut Rt, from: i64, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let n = 256;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    host.send(Cmd::Locate(from));
    host.send(Cmd::Play);
    let (mut main, mut click) = (Vec::new(), Vec::new());
    while main.len() < frames {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        main.extend_from_slice(&l);
        click.extend(c.iter().zip(&l).map(|(a, b)| a - b));
        host.collect();
    }
    host.send(Cmd::Stop);
    rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
    host.collect();
    main.truncate(frames);
    click.truncate(frames);
    (main, click)
}

/// The first sample from `from` above `floor`.
fn onset(x: &[f32], from: usize, floor: f32) -> Option<usize> {
    x[from..]
        .iter()
        .position(|v| v.abs() > floor)
        .map(|k| k + from)
}

#[test]
fn the_click_comes_out_with_the_mix() {
    let d = tmp("timing-click");
    let mut p = Project::new("click");
    let a = add_track(&mut p, TrackKind::Audio, "HIT", None);
    let f = impulse_wav(&d, "imp", 4800);
    for b in [1.0, 2.0, 3.0] {
        op(
            &mut p,
            Op::AddClip {
                track: a,
                clip: audio_clip(&f, b, 4800),
            },
        );
    }
    let p = with_click(p);
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p, &d);
    let md = host.mix_delay;
    assert_eq!(
        md,
        super::dsp::limiter_look(RATE),
        "the limiter's look-ahead"
    );
    let (main, click) = play(&mut host, &mut rt, 0, 4 * BEAT);
    for b in 1..=3 {
        let at = b * BEAT;
        let hit = onset(&main, at - 200, 1e-4).unwrap();
        let tick = onset(&click, at - 200, 1e-6).unwrap();
        assert_eq!(hit, at + md, "beat {b}: the hit, late by the mix delay");
        // The click's first sample is its sine at phase 0: it sounds from
        // the next one.
        assert!(
            (at + md..=at + md + 1).contains(&tick),
            "beat {b}: click at {tick}, hit at {hit}"
        );
    }
    // Offline, the hit is on the grid (the render drops the look-ahead)
    // and the click is never there.
    let (l, _) = render(&p, &d, RATE, 0, 4 * BEAT, 512);
    for b in 1..=3 {
        assert_eq!(onset(&l, b * BEAT - 200, 1e-4), Some(b * BEAT));
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_click_waits_for_a_plugin_latency_too() {
    // NIRUNAM at 44.1 kHz reports a latency from the start: the mix delay
    // grows by it, and the click with it.
    let rate = 44100.0f32;
    let d = tmp("timing-click-lat");
    let mut p = Project::new("lat");
    let a = add_track(&mut p, TrackKind::Audio, "AMP", None);
    op(
        &mut p,
        Op::AddSlot {
            track: a,
            plugin: "nirunam".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    let p = with_click(p);
    let (mut host, mut rt) = pair(rate, None);
    host.sync(&p, &d);
    let md = host.mix_delay;
    let look = super::dsp::limiter_look(rate);
    assert!(md > look, "{md}");
    let beat = (rate * 0.5) as usize;
    let (_, click) = play(&mut host, &mut rt, 0, 3 * beat);
    for b in 1..=2 {
        let tick = onset(&click, b * beat - 10, 1e-6).unwrap();
        assert!(
            (b * beat + md..=b * beat + md + 1).contains(&tick),
            "beat {b}: {tick} vs {}",
            b * beat + md
        );
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_count_in_is_as_late_as_the_mix() {
    // A plain count-in into a recording at bar 1 (from 0): its counts come out
    // the mix delay after their places.
    let d = tmp("timing-count");
    let mut p = Project::new("count");
    p.click.on = false;
    p.click.count_in = 1;
    p.click.voice = false;
    p.click.out = ClickOut::Cue;
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p, &d);
    let md = host.mix_delay;
    host.send(Cmd::Record(
        Box::new(super::rt::RecordSet {
            inputs: vec![],
            outputs: vec![],
            master: None,
            start: 4 * BEAT as i64,
            frames: 0,
            punch: None,
            punch_h: 0,
            fly: false,
            count: true,
            x: Default::default(),
        }),
        false,
    ));
    let n = 256;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut click = Vec::new();
    while click.len() < 4 * BEAT {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        click.extend(c.iter().zip(&l).map(|(a, b)| a - b));
        host.collect();
    }
    for b in 0..4 {
        let at = b * BEAT;
        let tick = onset(&click, at.saturating_sub(10), 1e-6);
        assert!(
            tick.is_some_and(|t| (at + md..=at + md + 1).contains(&t)),
            "count {b}: {tick:?}"
        );
    }
    let _ = std::fs::remove_dir_all(d);
}

// ---------------------------------------------------------- TIME OFFSET

#[test]
fn time_offset_is_kept_in_range_and_old_projects_have_none() {
    let mut p = Project::new("x");
    let a = add_track(&mut p, TrackKind::Audio, "A", None);
    set_offset(&mut p, a, 12.345);
    assert_eq!(p.track(a).unwrap().x.time_offset_ms, 12.3);
    set_offset(&mut p, a, -250.0);
    assert_eq!(p.track(a).unwrap().x.time_offset_ms, -100.0);
    set_offset(&mut p, a, f32::NAN);
    assert_eq!(p.track(a).unwrap().x.time_offset_ms, 0.0);
    // Not written when 0, so old projects stay as they were; read back.
    let j = serde_json::to_string(p.track(a).unwrap()).unwrap();
    assert!(!j.contains("time_offset_ms"), "{j}");
    set_offset(&mut p, a, -1.5);
    let j = serde_json::to_string(p.track(a).unwrap()).unwrap();
    assert!(j.contains("\"time_offset_ms\":-1.5"), "{j}");
    let back: Track = serde_json::from_str(&j).unwrap();
    assert_eq!(back.x.time_offset_ms, -1.5);
    // One undo step for a run of changes (a wheel).
    let o = Op::SetTrack {
        id: a,
        field: TrackField::TimeOffset(1.0),
    };
    assert!(o.undoable() && o.merge_key().is_some());
    assert_eq!(time_offset_samples(1.0, 48000.0), 48);
    assert_eq!(time_offset_samples(-0.1, 44100.0), -4);
}

/// A project with one audio track: the noise clip at beat 1 (and one at
/// 0 to see reading ahead at the start), offset `ms`.
fn audio_project(d: &Path, ms: f32) -> Project {
    let f = noise_wav(d, 12_000);
    let mut p = Project::new("off-a");
    p.master.limiter = false;
    let a = add_track(&mut p, TrackKind::Audio, "A", None);
    for b in [0.0, 1.0] {
        op(
            &mut p,
            Op::AddClip {
                track: a,
                clip: audio_clip(&f, b, 12_000),
            },
        );
    }
    set_offset(&mut p, a, ms);
    p
}

/// `x` is `base` moved by `off` samples (positive: later) over the
/// first `n` samples where both are defined.
fn assert_moved(base: &[f32], x: &[f32], off: i64, n: usize, what: &str) {
    let mut checked = 0;
    for k in 0..n as i64 {
        let j = k - off;
        if j < 0 || j as usize >= base.len() || k as usize >= x.len() {
            continue;
        }
        assert_eq!(
            x[k as usize].to_bits(),
            base[j as usize].to_bits(),
            "{what}: sample {k} (offset {off})"
        );
        checked += 1;
    }
    assert!(checked > n / 2, "{what}");
}

#[test]
fn time_offset_moves_audio_clips_sample_exactly_offline_and_live() {
    let d = tmp("timing-off-audio");
    let n = 2 * BEAT;
    let (base, _) = render(&audio_project(&d, 0.0), &d, RATE, 0, n, 512);
    assert!(base[..100].iter().any(|v| *v != 0.0));
    for ms in [2.5f32, -1.0, 0.1, -37.4] {
        let off = time_offset_samples(ms, RATE);
        let p = audio_project(&d, ms);
        for block in [64usize, 512, 1000] {
            let (l, _) = render(&p, &d, RATE, 0, n, block);
            assert_moved(&base, &l, off, n, &format!("offline {ms} ms b{block}"));
        }
        // Earlier at the start: the clip at 0 is read ahead (its first
        // samples are skipped).
        if off < 0 {
            let (l, _) = render(&p, &d, RATE, 0, 200, 64);
            assert_eq!(l[0].to_bits(), base[(-off) as usize].to_bits());
        }
        // Realtime: the same, late by the mix delay as everything is.
        let (mut host, mut rt) = pair(RATE, None);
        host.sync(&p, &d);
        let md = host.mix_delay;
        let (main, _) = play(&mut host, &mut rt, 0, n + md);
        assert_moved(&base, &main[md..], off, n, &format!("live {ms} ms"));
    }
    let _ = std::fs::remove_dir_all(d);
}

/// A NIRUSAMPLE drum track playing `imp` (a one-shot) at beats 1, 2, 3.
fn midi_project(d: &Path, ms: f32) -> Project {
    let imp: PathBuf = d.join(impulse_wav(d, "kick", 2400));
    let mut p = Project::new("off-m");
    p.master.limiter = false;
    let t = add_track(&mut p, TrackKind::Instrument, "DR", Some("nirusample"));
    let e = crate::plugins::find("nirusample").unwrap();
    let mut s = e.default_state();
    s = set_line(&s, "string.sample", &format!("\"{}\"", imp.display()));
    for (k, v) in [
        ("mode", "\"Classic\""),
        ("trigger", "\"Drum\""),
        ("start", "0"),
        ("attack", "0"),
        ("normalize", "0"),
        ("reverb", "0"),
    ] {
        s = set_line(&s, k, v);
    }
    p.track_mut(t).unwrap().instrument.as_mut().unwrap().state = s;
    let notes = [1.0, 2.0, 3.0]
        .iter()
        .map(|b| Note(*b, 0.25, 60, 127, 0))
        .collect();
    op(
        &mut p,
        Op::AddClip {
            track: t,
            clip: midi_clip(0.0, 8.0, notes),
        },
    );
    set_offset(&mut p, t, ms);
    p
}

fn hits(x: &[f32], from: usize) -> Vec<usize> {
    (1..=3)
        .map(|b| onset(x, from + b * BEAT - 4000, 1e-3).expect("a hit"))
        .collect()
}

#[test]
fn time_offset_moves_notes_sample_exactly_offline_and_live() {
    let d = tmp("timing-off-midi");
    let n = 4 * BEAT;
    let (base, _) = render(&midi_project(&d, 0.0), &d, RATE, 0, n, 512);
    let at0 = hits(&base, 0);
    // On the grid (the one-shot starts at its first sample).
    assert_eq!(at0, vec![BEAT, 2 * BEAT, 3 * BEAT]);
    // Realtime: one engine, the project synced again for each offset
    // (the sample is read once).
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&midi_project(&d, 0.0), &d);
    let t0 = std::time::Instant::now();
    let mut ready = false;
    while t0.elapsed().as_secs() < 10 && !ready {
        let (m, _) = play(&mut host, &mut rt, BEAT as i64 - 2000, 4000);
        ready = m.iter().any(|v| v.abs() > 1e-3);
    }
    assert!(ready, "the sample did not load");
    for ms in [3.0f32, -2.0, 0.1, -0.1, 50.0, -50.0] {
        let off = time_offset_samples(ms, RATE);
        let p = midi_project(&d, ms);
        for block in [64usize, 480] {
            let (l, _) = render(&p, &d, RATE, 0, n, block);
            let want: Vec<usize> = at0.iter().map(|a| (*a as i64 + off) as usize).collect();
            assert_eq!(hits(&l, 0), want, "offline {ms} ms b{block}");
            assert_moved(&base, &l, off, n, &format!("offline {ms} ms b{block}"));
        }
        host.sync(&p, &d);
        let md = host.mix_delay;
        let (main, _) = play(&mut host, &mut rt, 0, n + md);
        let want: Vec<usize> = at0
            .iter()
            .map(|a| (*a as i64 + off) as usize + md)
            .collect();
        assert_eq!(hits(&main, 0), want, "live {ms} ms");
    }
    let _ = std::fs::remove_dir_all(d);
}

// ------------------------------------------------- latency after loading

/// A NAM model that is a plain gain, at `rate` Hz.
fn gain_model(d: &Path, rate: u32) -> PathBuf {
    let f = d.join(format!("gain{rate}.nam"));
    std::fs::write(
        &f,
        format!(
            r#"{{"version": "0.5.0", "architecture": "Linear", "config": {{"receptive_field": 1, "bias": false}}, "weights": [1.0], "sample_rate": {rate}.0}}"#
        ),
    )
    .unwrap();
    f
}

/// A drum track (an impulse clip at beats 1 and 2) and a guitar track
/// (the same impulse into NIRURIG's NAM Capture amp with `model`, its
/// pedals and cab off as much as the defaults allow).
fn rig_project(d: &Path, model: &Path) -> (Project, u32, u32) {
    let f = impulse_wav(d, "di", 4800);
    let mut p = Project::new("rig");
    p.master.limiter = false;
    let dr = add_track(&mut p, TrackKind::Audio, "DR", None);
    let gt = add_track(&mut p, TrackKind::Audio, "GT", None);
    for t in [dr, gt] {
        for b in [1.0, 2.0] {
            op(
                &mut p,
                Op::AddClip {
                    track: t,
                    clip: audio_clip(&f, b, 4800),
                },
            );
        }
    }
    let e = crate::plugins::find("nirurig").unwrap();
    let mut s = e.default_state();
    s = set_line(&s, "string.nam", &format!("\"{}\"", model.display()));
    s = set_line(&s, "amp", "\"NAM Capture\"");
    op(
        &mut p,
        Op::AddSlot {
            track: gt,
            plugin: "nirurig".into(),
            instrument: false,
            index: None,
            state: s,
        },
    );
    (p, dr, gt)
}

/// Only track `keep` heard.
fn solo(p: &Project, keep: u32) -> Project {
    let mut q = p.clone();
    for t in q.tracks.iter_mut() {
        std::sync::Arc::make_mut(t).mute = t.id != keep;
    }
    q
}

/// The guitar's first hit against the drum's: (drum, guitar) onsets, the
/// guitar's as its output's first big sample.
fn first_hits(dr: &[f32], gt: &[f32], from: usize) -> (usize, usize) {
    let peak = gt[from..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    (
        onset(dr, from, 1e-4).unwrap(),
        onset(gt, from, peak * 0.2).unwrap(),
    )
}

#[test]
fn nirurig_reports_a_latency_before_its_first_block() {
    // The nominal latency (a 48 kHz capture) as soon as it is made with a
    // capture named; a capture at another rate changes it once loaded.
    let d = tmp("timing-rig-nominal");
    let e = crate::plugins::find("nirurig").unwrap();
    let m48 = gain_model(&d, 48000);
    let (p, _, gt) = rig_project(&d, &m48);
    let state = &p.track(gt).unwrap().fx[0].state;
    let nominal = niruaudio::engines::nam::resample::pair_latency(44100, 48000) as u32;
    assert!(nominal > 0);
    let slot = e.instantiate(state, 44100.0, super::program::BLOCK);
    assert_eq!(slot.latency(), nominal);
    // At 48 kHz a 48 kHz capture has none.
    assert_eq!(
        e.instantiate(state, 48000.0, super::program::BLOCK)
            .latency(),
        0
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_capture_at_another_rate_is_compensated_once_loaded() {
    let d = tmp("timing-rig");
    let m48 = gain_model(&d, 48000);
    let m44 = gain_model(&d, 44100);
    let want = niruaudio::engines::nam::resample::pair_latency(48000, 44100);
    assert!(want > 8, "{want}");
    // The reference: a 48 kHz capture (no latency) at 48 kHz.
    let (p48, dr, gt) = rig_project(&d, &m48);
    let (ref_dr, _) = render(&solo(&p48, dr), &d, RATE, 0, 3 * BEAT, 512);
    let (ref_gt, _) = render(&solo(&p48, gt), &d, RATE, 0, 3 * BEAT, 512);
    let (a, b) = first_hits(&ref_dr, &ref_gt, BEAT - 100);
    let lag = b as i64 - a as i64;
    assert!((0..8).contains(&lag), "the rig's own onset {lag}");
    // Offline with the 44.1 kHz capture: the render starts again with
    // the latency known, so the guitar keeps its place.
    let (p44, dr, gt) = rig_project(&d, &m44);
    let (l_dr, _) = render(&solo(&p44, dr), &d, RATE, 0, 3 * BEAT, 512);
    let (l_gt, _) = render(&solo(&p44, gt), &d, RATE, 0, 3 * BEAT, 512);
    let (x, y) = first_hits(&l_dr, &l_gt, BEAT - 100);
    assert_eq!(x, BEAT);
    assert!(
        (y as i64 - x as i64 - lag).abs() <= 2,
        "offline: guitar {y}, drum {x}, own lag {lag}, latency {want}"
    );
    // Realtime: the latency reaches the host after the capture loaded in
    // the background; stopped, the control thread syncs again.
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p44, &d);
    let before = host.mix_delay;
    let n = 256;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let t0 = std::time::Instant::now();
    while !host.latency_moved && t0.elapsed().as_secs() < 10 {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        host.collect();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(host.latency_moved, "no latency report");
    let slot = p44.track(gt).unwrap().fx[0].id;
    assert_eq!(host.slots[&slot].latency as usize, want);
    host.latency_moved = false;
    host.sync(&p44, &d);
    assert_eq!(host.mix_delay, before + want);
    let md = host.mix_delay;
    // Both tracks heard: the drum's hit and the guitar's sum at the same
    // place (the guitar alone, muted drum, to tell them apart).
    host.sync(&solo(&p44, gt), &d);
    let (g, _) = play(&mut host, &mut rt, 0, 2 * BEAT + md);
    host.sync(&solo(&p44, dr), &d);
    let (k, _) = play(&mut host, &mut rt, 0, 2 * BEAT + md);
    let (x, y) = first_hits(&k, &g, BEAT - 100);
    assert_eq!(x, BEAT + md);
    assert!(
        (y as i64 - x as i64 - lag).abs() <= 2,
        "live: guitar {y}, drum {x}, own lag {lag}"
    );
    let _ = std::fs::remove_dir_all(d);
}
