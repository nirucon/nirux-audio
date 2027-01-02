//! 1.6.4 click: the click's sounds, accent, level and subdivision, its
//! preview, and that it is never in a render. BEEP with the default
//! accent is the click before 1.6.4, sample for sample.
use super::dsp::Click as Synth;
use super::host::{pair, render, Host};
use super::rt::{Cmd, Rt};
use super::tests::tmp;
use crate::model::*;

/// The click before 1.6.4 (dsp.rs at 1.6.3), to compare with.
struct OldClick {
    phase: f32,
    inc: f32,
    env: f32,
    decay: f32,
    rate: f32,
}

impl OldClick {
    fn new(rate: f32) -> OldClick {
        OldClick {
            phase: 0.0,
            inc: 0.0,
            env: 0.0,
            decay: (-1.0 / (0.012 * rate)).exp(),
            rate,
        }
    }
    fn trigger(&mut self, accent: bool) {
        self.inc = if accent { 1760.0 } else { 1320.0 } / self.rate;
        self.env = if accent { 1.0 } else { 0.6 };
        self.phase = 0.0;
    }
    fn next(&mut self) -> f32 {
        if self.env < 1e-4 {
            return 0.0;
        }
        let v = (self.phase * std::f32::consts::TAU).sin() * self.env;
        self.phase = (self.phase + self.inc).fract();
        self.env *= self.decay;
        v
    }
}

#[test]
fn beep_is_the_old_click_sample_for_sample() {
    for rate in [44100.0, 48000.0, 96000.0] {
        let (mut a, mut b) = (OldClick::new(rate), Synth::new(rate));
        let mut n = 0;
        for k in 0..40_000usize {
            if k % 3000 == 0 {
                let acc = (k / 3000) % 4 == 0;
                a.trigger(acc);
                // As the engine plays a count with the default accent.
                let peak = if acc {
                    super::program::click_accent_peak(CLICK_ACCENT_DB)
                } else {
                    0.6
                };
                b.hit(ClickSound::Beep, acc, peak);
            }
            let (x, y) = (a.next(), b.next());
            assert_eq!(x.to_bits(), y.to_bits(), "sample {k} at {rate}");
            n += (x != 0.0) as usize;
        }
        assert!(n > 10_000);
    }
}

/// One hit of `sound` at peak 1.0 (0.3 s).
fn one(sound: ClickSound, accent: bool) -> Vec<f32> {
    let mut c = Synth::new(48000.0);
    c.hit(sound, accent, 1.0);
    (0..14_400).map(|_| c.next()).collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

#[test]
fn every_sound_is_finite_bounded_short_and_click_free() {
    for s in ClickSound::ALL {
        for accent in [false, true] {
            let x = one(s, accent);
            assert!(x.iter().all(|v| v.is_finite()), "{s:?}");
            let p = peak(&x);
            assert!(p > 0.1 && p <= 1.0, "{s:?} {accent}: peak {p}");
            // Short: under -40 dB of its peak after 150 ms, silent by 0.3 s.
            assert!(peak(&x[7200..]) < p * 0.01, "{s:?} {accent} rings");
            assert_eq!(*x.last().unwrap(), 0.0, "{s:?} {accent}");
            // No click at the start: the first sample is small.
            assert!(x[0].abs() < 0.2 * p, "{s:?} {accent}: starts at {}", x[0]);
        }
        // The accent variant is a different sound (higher or brighter).
        assert_ne!(one(s, true), one(s, false), "{s:?}");
    }
    // Each sound is its own.
    for (i, a) in ClickSound::ALL.iter().enumerate() {
        for b in &ClickSound::ALL[i + 1..] {
            assert_ne!(one(*a, false), one(*b, false), "{a:?} {b:?}");
        }
    }
    // The same hit twice sounds the same (the noise is deterministic).
    assert_eq!(one(ClickSound::Hat, false), one(ClickSound::Hat, false));
}

/// A project with the click on (cue output), the voice off, 120 BPM 4/4.
fn click_project(sound: ClickSound) -> Project {
    let mut p = Project::new("click");
    p.master.limiter = false;
    p.click.on = true;
    p.click.voice = false;
    p.click.out = ClickOut::Cue;
    p.click.sound = sound;
    p
}

/// The cue output of `p` played from the start, `blocks` of 480.
fn play(p: &Project, blocks: usize) -> Vec<f32> {
    let d = tmp("click164");
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(p, &d);
    host.send(Cmd::Play);
    let out = cue(&mut rt, &mut host, blocks);
    let _ = std::fs::remove_dir_all(d);
    out
}

fn cue(rt: &mut Rt, host: &mut Host, blocks: usize) -> Vec<f32> {
    let n = 480;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut out = Vec::with_capacity(blocks * n);
    for _ in 0..blocks {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        out.extend_from_slice(&c);
        host.collect();
    }
    out
}

/// The peak of the count at sample `at` (a quarter is 24000 samples).
fn count_peak(x: &[f32], at: usize) -> f32 {
    peak(&x[at.saturating_sub(2)..at + 2000])
}

#[test]
fn the_accent_is_louder_and_its_level_follows_the_setting() {
    for s in ClickSound::ALL {
        let x = play(&click_project(s), 210);
        let (a, n) = (count_peak(&x, 0), count_peak(&x, 24_000));
        assert!(a > n * 1.3, "{s:?}: accent {a} vs {n}");
        // More accent: louder still; no accent: about level (the accent
        // variant's own pitch may differ a little).
        let mut p = click_project(s);
        p.click.accent_db = 12.0;
        let y = play(&p, 210);
        assert!(count_peak(&y, 0) > a * 1.5, "{s:?}");
        assert_eq!(count_peak(&y, 24_000), n, "{s:?}");
        p.click.accent_db = 0.0;
        let z = play(&p, 210);
        let r = count_peak(&z, 0) / n;
        assert!((0.6..1.6).contains(&r), "{s:?}: {r}");
    }
}

#[test]
fn the_level_scales_the_click() {
    for s in [ClickSound::Beep, ClickSound::Hat, ClickSound::Wood] {
        let mut p = click_project(s);
        p.click.volume_db = -12.0;
        let a = play(&p, 120);
        p.click.volume_db = -6.0;
        let b = play(&p, 120);
        let g = db_to_gain(-6.0) / db_to_gain(-12.0);
        assert!(energy(&a) > 0.0);
        for (x, y) in a.iter().zip(&b) {
            assert!((x * g - y).abs() < 1e-5, "{s:?}");
        }
        // The ops' range.
        let mut q = p.clone();
        crate::ops::apply(
            &mut q,
            &crate::ops::Op::SetClickLevel {
                volume_db: -90.0,
                accent_db: 40.0,
            },
        )
        .unwrap();
        assert_eq!(q.click.volume_db, CLICK_DB_MIN);
        assert_eq!(q.click.accent_db, CLICK_ACCENT_MAX);
    }
}

#[test]
fn the_subdivision_clicks_quieter_between_the_counts() {
    let mut p = click_project(ClickSound::Beep);
    let plain = play(&p, 210);
    p.click.sub = 8;
    let eighths = play(&p, 210);
    p.click.sub = 16;
    let sixteenths = play(&p, 210);
    // The counts are the same; between them, nothing, or the clicks.
    let n = count_peak(&plain, 24_000);
    for (x, sub) in [(&eighths, 8usize), (&sixteenths, 16)] {
        let step = 96_000 / sub;
        for k in 0..(96_000 / step) {
            let at = k * step;
            let pk = count_peak(x, at);
            if at % 24_000 == 0 {
                assert_eq!(pk, count_peak(&plain, at), "count at {at}");
            } else {
                assert!(
                    pk > 0.1 * n && pk < n * 0.75,
                    "sub {sub} at {at}: {pk} vs {n}"
                );
                assert!(count_peak(&plain, at) < 0.05 * n);
            }
        }
    }
    // 6/8: the eighths are the counts, nothing more.
    let mut q = click_project(ClickSound::Beep);
    q.time.meter = vec![MeterPoint {
        beat: 0.0,
        num: 6,
        den: 8,
    }];
    let a = play(&q, 120);
    q.click.sub = 8;
    assert_eq!(a, play(&q, 120));
}

#[test]
fn the_click_is_never_in_a_render() {
    let d = tmp("click-render");
    let mut off = click_project(ClickSound::Beep);
    off.click.on = false;
    off.click.out = ClickOut::Both;
    let (l0, r0) = render(&off, &d, 48000.0, 0, 96_000, 512);
    for s in ClickSound::ALL {
        for out in [ClickOut::Main, ClickOut::Both] {
            let mut p = click_project(s);
            p.click.out = out;
            p.click.sub = 16;
            p.click.volume_db = CLICK_DB_MAX;
            p.click.accent_db = 9.0;
            let (l, r) = render(&p, &d, 48000.0, 0, 96_000, 512);
            assert_eq!((&l, &r), (&l0, &r0), "{s:?} {out:?}");
        }
    }
    // A preview sent to an offline engine is not heard either.
    let (mut host, mut rt) = pair(48000.0, None);
    rt.offline = true;
    host.sync(&click_project(ClickSound::Wood), &d);
    host.send(Cmd::ClickPreview(ClickSound::Wood, true));
    let x = cue(&mut rt, &mut host, 20);
    assert!(x.iter().all(|v| *v == 0.0));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_preview_plays_one_count_while_stopped() {
    let d = tmp("click-preview");
    let mut p = click_project(ClickSound::Clave);
    p.click.on = false;
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let quiet = cue(&mut rt, &mut host, 10);
    assert!(quiet.iter().all(|v| *v == 0.0));
    host.send(Cmd::ClickPreview(ClickSound::Clave, true));
    let a = cue(&mut rt, &mut host, 40);
    host.send(Cmd::ClickPreview(ClickSound::Clave, false));
    let b = cue(&mut rt, &mut host, 40);
    assert!(peak(&a) > 0.05 && peak(&b) > 0.05);
    assert!(peak(&a) > peak(&b), "the accent is louder");
    // One count: it ends.
    assert!(peak(&a[a.len() - 480..]) < 1e-3);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn old_projects_load_with_the_old_click() {
    let json = r#"{"on":true,"count_in":1,"out":"main","volume_db":-12.0,"loop_takes":true,"pre_roll":false}"#;
    let c: Click = serde_json::from_str(json).unwrap();
    assert_eq!(c.sound, ClickSound::Beep);
    assert_eq!(c.accent_db, CLICK_ACCENT_DB);
    assert_eq!(c.sub, 0);
    assert_eq!(super::program::click_accent_peak(c.accent_db), 1.0);
    // The defaults are not written, so a saved old project stays as it was.
    let out = serde_json::to_string(&Click::default()).unwrap();
    assert!(!out.contains("sound") && !out.contains("accent_db") && !out.contains("\"sub\""));
    // The new ones round-trip.
    let c2 = Click {
        sound: ClickSound::Hat,
        accent_db: 2.5,
        sub: 16,
        ..Click::default()
    };
    let back: Click = serde_json::from_str(&serde_json::to_string(&c2).unwrap()).unwrap();
    assert_eq!(back, c2);
    // An Op from an old client (no level op) still applies.
    let s = serde_json::to_string(&crate::ops::Op::SetClickLevel {
        volume_db: -3.0,
        accent_db: 1.0,
    })
    .unwrap();
    let _: crate::ops::Op = serde_json::from_str(&s).unwrap();
}

// 1.20 free time
#[test]
fn free_time_recording_has_no_click_and_the_click_comes_back_after() {
    let mut p = click_project(ClickSound::Wood);
    assert!(peak(&play(&p, 60)) > 0.05, "the click sounds");
    p.click.free_time = true;
    assert!(
        play(&p, 60).iter().all(|v| *v == 0.0),
        "no click in FREE TIME"
    );
    p.click.free_time = false;
    assert!(peak(&play(&p, 60)) > 0.05, "back after KEEP or off");
}
