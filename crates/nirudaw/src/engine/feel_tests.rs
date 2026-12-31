//! 1.16 feel in the engine: a band with FEEL renders the same offline and
//! live at any block size, a baked band renders bit for bit as it played,
//! A/B bypasses it live only, and a note FEEL moves before a loop start or
//! a located position still plays there. Generated MIDI and impulses only.
use super::host::{pair, render, Host};
use super::media::write_wav_f32;
use super::rt::{Cmd, Rt};
use super::tests::{midi_clip, op, tmp};
use crate::feel::{Feel, Role, Style, TrackFeel};
use crate::model::*;
use crate::ops::{Op, TrackField};
use std::path::Path;

const RATE: f32 = 48000.0;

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

/// A NIRUSAMPLE one-shot track playing an impulse (velocity scales it).
fn hit_track(p: &mut Project, d: &Path, name: &str, notes: Vec<Note>, len: f64) -> u32 {
    let mut x = vec![0.0f32; 1200];
    x[0] = 0.8;
    let f = d.join(format!("media/{name}.wav"));
    write_wav_f32(&f, RATE as u32, &[&x]).unwrap();
    op(
        p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some("nirusample".into()),
            index: None,
        },
    );
    let t = p.tracks.iter().map(|t| t.id).max().unwrap();
    let e = crate::plugins::find("nirusample").unwrap();
    let mut s = e.default_state();
    s = set_line(&s, "string.sample", &format!("\"{}\"", f.display()));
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
    op(
        p,
        Op::AddClip {
            track: t,
            clip: midi_clip(0.0, len, notes),
        },
    );
    op(
        p,
        Op::SetTrack {
            id: t,
            field: TrackField::Feel(Some(TrackFeel::new(Role::of_gm_key(36)))),
        },
    );
    t
}

fn feel_on(p: &mut Project, style: Style, f: impl FnOnce(&mut Feel)) {
    let mut x = Feel::default().with_style(style);
    x.on = true;
    f(&mut x);
    op(p, Op::SetFeel { feel: Some(x) });
}

fn play(host: &mut Host, rt: &mut Rt, from: i64, frames: usize, block: usize) -> Vec<f32> {
    let (mut l, mut r, mut c, mut e) = (
        vec![0.0; block],
        vec![0.0; block],
        vec![0.0; block],
        vec![0.0; block],
    );
    host.send(Cmd::Locate(from));
    host.send(Cmd::Play);
    let mut main = Vec::new();
    while main.len() < frames {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        main.extend_from_slice(&l);
        host.collect();
    }
    host.send(Cmd::Stop);
    rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
    host.collect();
    main.truncate(frames);
    main
}

/// Wait until the sample of the track is read (it loads off the thread).
fn ready(host: &mut Host, rt: &mut Rt) {
    let t0 = std::time::Instant::now();
    while t0.elapsed().as_secs() < 10 {
        let m = play(host, rt, 0, 24_000, 256);
        if m.iter().any(|v| v.abs() > 1e-3) {
            return;
        }
    }
    panic!("the sample did not load");
}

/// Where sound starts after at least 1000 quiet samples.
fn onsets(x: &[f32]) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    let mut loud: Option<usize> = None;
    for (i, s) in x.iter().enumerate() {
        if s.abs() > 1e-3 {
            if loud.is_none_or(|l| i - l > 1000) {
                v.push(i);
            }
            loud = Some(i);
        }
    }
    v
}

fn kick_project(d: &Path) -> (Project, u32) {
    let mut p = Project::new("feel-e");
    p.master.limiter = false;
    let notes = (0..32)
        .map(|i| Note(i as f64 * 0.5, 0.25, 36, 110, 0))
        .collect();
    let t = hit_track(&mut p, d, "KICK", notes, 16.0);
    (p, t)
}

#[test]
fn feel_renders_the_same_offline_and_live_and_baked_bit_for_bit() {
    let d = tmp("feel-render");
    let (mut p, t) = kick_project(&d);
    let n = 8 * 24_000;
    let (plain, _) = render(&p, &d, RATE, 0, n, 512);
    feel_on(&mut p, Style::BlackRaw, |f| f.amount = 0.8);
    let (felt, _) = render(&p, &d, RATE, 0, n, 512);
    assert_ne!(plain, felt, "FEEL is heard");
    // (A note at beat 8 may come early into the last samples.)
    assert_eq!(onsets(&felt[..n - 2400]).len(), 16);
    for block in [64usize, 480, 1024] {
        assert_eq!(render(&p, &d, RATE, 0, n, block).0, felt, "block {block}");
    }
    // Live: the same samples (after the mix delay); A/B bypasses it.
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p, &d);
    ready(&mut host, &mut rt);
    let md = host.mix_delay;
    let live = play(&mut host, &mut rt, 0, n + md, 256);
    assert_eq!(&live[md..], &felt[..]);
    host.feel_b = true;
    host.sync(&p, &d);
    let b = play(&mut host, &mut rt, 0, n + md, 256);
    assert_eq!(&b[md..], &plain[..]);
    host.feel_b = false;
    // Bake: bit for bit what FEEL played.
    let c = p.track(t).unwrap().clips[0].id;
    op(&mut p, Op::BakeFeel { clips: vec![c] });
    assert_eq!(render(&p, &d, RATE, 0, n, 512).0, felt);
    // Turning FEEL off now leaves the baked clip as baked.
    let mut q = p.clone();
    q.feel.as_mut().unwrap().on = false;
    assert_eq!(render(&q, &d, RATE, 0, n, 512).0, felt);
    let _ = std::fs::remove_dir_all(d);
}

/// The seed (searched) with which FEEL moves the note at `beat` earlier.
fn early_at(p: &mut Project, t: u32, beat: f64) -> f64 {
    for seed in 1..400u32 {
        let mut f = *p.feel.clone().unwrap();
        f.seed = seed;
        op(p, Op::SetFeel { feel: Some(f) });
        let m = crate::feel::project_map(p).unwrap();
        let c = p.track(t).unwrap().clips[0].id;
        let at = m.clips[&c]
            .notes
            .iter()
            .map(|n| n.0)
            .find(|x| (x - beat).abs() < 0.1)
            .unwrap();
        if at < beat - 0.005 {
            return at;
        }
    }
    panic!("no seed moves the note early");
}

#[test]
fn a_note_moved_before_a_loop_start_or_a_locate_still_plays_there() {
    let d = tmp("feel-loop");
    let (mut p, t) = kick_project(&d);
    feel_on(&mut p, Style::BlackRaw, |f| {
        f.amount = 1.0;
        f.more.push = -1.0;
    });
    let at = early_at(&mut p, t, 4.0);
    assert!(at < 4.0);
    // Loop bars 2..3 (beats 4 to 8): every pass starts with the hit.
    p.looping = Range {
        on: true,
        start: 4.0,
        end: 8.0,
    };
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p, &d);
    ready(&mut host, &mut rt);
    let md = host.mix_delay;
    let beat = 24_000usize;
    let pass = 4 * beat;
    let x = play(&mut host, &mut rt, (4 * beat) as i64, 3 * pass + md, 128);
    let x = &x[md..];
    for k in 0..3 {
        let w = &x[k * pass..k * pass + 200];
        assert!(
            w.iter().any(|v| v.abs() > 1e-3),
            "pass {k}: the moved downbeat plays at the loop start"
        );
    }
    assert_eq!(onsets(x).len(), 3 * 8, "{:?}", onsets(x));
    // Locate exactly to it, loop off: it plays at once.
    p.looping.on = false;
    host.sync(&p, &d);
    let y = play(&mut host, &mut rt, (4 * beat) as i64, beat + md, 128);
    assert!(y[md..md + 200].iter().any(|v| v.abs() > 1e-3));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_click_follows_tempo_breathing_and_never_doubles() {
    let d = tmp("feel-click");
    let (mut p, t) = kick_project(&d);
    // The kick is muted: only the click is heard (FEEL still plays it).
    op(
        &mut p,
        Op::SetTrack {
            id: t,
            field: TrackField::Mute(true),
        },
    );
    p.click.on = true;
    p.click.voice = false;
    p.click.out = ClickOut::Cue;
    feel_on(&mut p, Style::FuneralDoom, |f| {
        f.breathe = true;
        f.amount = 1.0;
    });
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p, &d);
    let n = 16 * 24_000;
    let block = 256;
    let (mut l, mut r, mut c, mut e) = (
        vec![0.0; block],
        vec![0.0; block],
        vec![0.0; block],
        vec![0.0; block],
    );
    host.send(Cmd::Locate(0));
    host.send(Cmd::Play);
    let mut click = Vec::new();
    while click.len() < n {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        click.extend(c.iter().zip(&l).map(|(a, b)| a - b));
        host.collect();
    }
    let on = onsets(&click);
    // One count a beat (the first may fall before the start, when the
    // band breathes early there).
    assert!((15..=16).contains(&on.len()), "{on:?}");
    for w in on.windows(2) {
        let d = w[1] as i64 - w[0] as i64;
        assert!((d - 24_000).abs() < 2_000, "{on:?}");
    }
    let first = 16 - on.len();
    let off: Vec<i64> = on
        .iter()
        .enumerate()
        .map(|(i, s)| *s as i64 - ((i + first) * 24_000) as i64)
        .collect();
    assert!(off.iter().any(|o| o.abs() > 20), "it breathes: {off:?}");
    let _ = std::fs::remove_dir_all(d);
}
