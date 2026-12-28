//! 1.11.0 tempo-from on synthetic hand percussion (congas, two toms and
//! overheads with bleed, flams, human timing, a few bad hits) played to a
//! drifting tempo a steady 30 ms ahead of the project's grid, and on a
//! band-like backtrack with a 3/4 section. The generators are shared with
//! the QUANTIZE AUDIO tests (`quantize::tests`).
// The generators index several buffers at once.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::model::{AudioTake, Clip, MeterPoint, TrackKind};
use crate::ops::Op;
use std::path::PathBuf;

pub const RATE: u32 = 48_000;
const TAU: f32 = std::f32::consts::TAU;

pub struct Rng(pub u32);
impl Rng {
    /// -1..1.
    pub fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0
    }
    /// About normal, sd 1.
    pub fn gauss(&mut self) -> f32 {
        (0..6).map(|_| self.next()).sum::<f32>() / 1.414
    }
}

pub fn add(x: &mut [f32], at: i64, s: &[f32], g: f32) {
    for (k, v) in s.iter().enumerate() {
        let i = at + k as i64;
        if i >= 0 {
            if let Some(o) = x.get_mut(i as usize) {
                *o += g * v;
            }
        }
    }
}

/// A drum-like hit: a decaying sine (gliding down a little) with a short
/// noise slap on top.
pub fn drum(freq: f32, decay: f32, slap: f32, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed);
    let len = (RATE as f32 * 5.0 / decay) as usize;
    let mut ph = 0.0f32;
    (0..len)
        .map(|k| {
            let t = k as f32 / RATE as f32;
            let f = freq * (1.0 + 0.15 * (-t * 40.0).exp());
            ph += TAU * f / RATE as f32;
            let attack = (k as f32 / 24.0).min(1.0);
            amp * attack * ((-t * decay).exp() * ph.sin() + slap * (-t * 600.0).exp() * r.next())
        })
        .collect()
}

/// A played hit: which mic it is close to, when (seconds) and how hard.
#[derive(Clone, Copy, Debug)]
pub struct Played {
    pub mic: usize,
    pub t: f64,
    pub amp: f32,
}

/// Hand percussion over count times `counts` (seconds, `per_bar` counts a
/// bar): congas on every count and eighth (accents on the counts), the
/// low tom on each bar's first count, the high tom on the middle count,
/// a flam (a grace note 25 ms before) on every 8th count, human timing
/// (sd `jitter` s) and every 23rd hit `bad` s late. Returns the hits.
pub fn hand_percussion(counts: &[f64], per_bar: usize, jitter: f64, bad: f64) -> Vec<Played> {
    let mut r = Rng(7);
    let mut out = Vec::new();
    let mut n = 0usize;
    let j = |r: &mut Rng, n: &mut usize| {
        *n += 1;
        let late = if *n % 23 == 0 { bad } else { 0.0 };
        r.gauss() as f64 * jitter + late
    };
    for k in 0..counts.len() {
        let t = counts[k];
        let on = k % per_bar;
        let e = j(&mut r, &mut n);
        out.push(Played {
            mic: 0,
            t: t + e,
            amp: if on == 0 { 0.8 } else { 0.6 },
        });
        if k % 8 == 3 {
            out.push(Played {
                mic: 0,
                t: t + e - 0.025,
                amp: 0.25,
            });
        }
        if on == 0 {
            out.push(Played {
                mic: 1,
                t: t + j(&mut r, &mut n) * 0.5,
                amp: 0.7,
            });
        }
        if on == per_bar / 2 && per_bar > 2 {
            out.push(Played {
                mic: 2,
                t: t + j(&mut r, &mut n) * 0.5,
                amp: 0.6,
            });
        }
        if let Some(next) = counts.get(k + 1) {
            let mid = 0.5 * (t + next);
            out.push(Played {
                mic: 0,
                t: mid + j(&mut r, &mut n),
                amp: 0.3,
            });
        }
    }
    out
}

/// The mics of `hits` over `secs`: CONGAS, TOM L, TOM R (each with the
/// others' bleed, 1 to 2 ms later and 18 dB down) and OH (all of them
/// 3 ms later, and a little noise).
pub fn mics(hits: &[Played], secs: f64) -> Vec<Vec<f32>> {
    let n = (secs * RATE as f64) as usize;
    let mut m = vec![vec![0.0f32; n]; 4];
    let sounds = [
        drum(330.0, 18.0, 0.5, 1.0, 1),
        drum(120.0, 9.0, 0.3, 1.0, 2),
        drum(165.0, 10.0, 0.3, 1.0, 3),
    ];
    let ms = |x: f64| (x * RATE as f64 / 1000.0) as i64;
    for h in hits {
        let at = (h.t * RATE as f64).round() as i64;
        let s = &sounds[h.mic];
        for mic in 0..3 {
            if mic == h.mic {
                add(&mut m[mic], at, s, h.amp);
            } else {
                add(
                    &mut m[mic],
                    at + ms(1.0 + mic as f64 * 0.5),
                    s,
                    h.amp * 0.125,
                );
            }
        }
        add(&mut m[3], at + ms(3.0), s, h.amp * 0.4);
    }
    let mut r = Rng(99);
    for v in m[3].iter_mut() {
        *v += 0.002 * r.next();
    }
    m
}

/// Count times from `t0` (seconds), `n` counts of `q` quarter notes,
/// at a tempo `bpm(k)` per count.
pub fn count_times(t0: f64, n: usize, q: f64, bpm: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut v = vec![t0];
    for k in 0..n {
        let last = *v.last().unwrap();
        v.push(last + 60.0 * q / bpm(k));
    }
    v
}

pub fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nirudaw-tf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("media")).unwrap();
    d
}

/// A project in `dir` with one audio track per sound of `chans` (named
/// `names`), each a clip from beat 0 playing `media/<name>.wav`.
pub fn project_with(dir: &Path, names: &[&str], chans: &[Vec<f32>], time: Time) -> Project {
    let mut p = Project::new("tf");
    p.time = time;
    for (name, x) in names.iter().zip(chans) {
        let file = format!("media/{}.wav", name.replace(' ', "-").to_lowercase());
        crate::engine::media::write_wav_f32(&dir.join(&file), RATE, &[x]).unwrap();
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.to_string(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let track = p.tracks.last().unwrap().id;
        let clip = Clip {
            id: 0,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: x.len() as u64,
                takes: vec![AudioTake { file, src: 0 }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        };
        crate::ops::apply(&mut p, &Op::AddClip { track, clip }).unwrap();
    }
    p
}

pub fn tp(beat: f64, bpm: f64) -> TempoPoint {
    TempoPoint {
        beat,
        bpm,
        ramp: false,
    }
}

fn ids(p: &Project, names: &[&str]) -> Vec<u32> {
    p.tracks
        .iter()
        .filter(|t| names.contains(&t.name.as_str()))
        .map(|t| t.id)
        .collect()
}

/// The new grid against the truth: (p50 and p90 of |grid - true count|
/// in ms, and the mean signed error in the first and last thirds).
fn against(tm: &TempoMap, beats: &[f64], truth: &[f64]) -> (f64, f64, f64, f64) {
    let e: Vec<f64> = beats
        .iter()
        .zip(truth)
        .map(|(b, t)| (tm.beat_to_secs(*b) - t) * 1000.0)
        .collect();
    let mut a: Vec<f64> = e.iter().map(|x| x.abs()).collect();
    a.sort_by(|x, y| x.total_cmp(y));
    let n = a.len();
    let third = n / 3;
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len() as f64;
    (
        a[n / 2],
        a[(n - 1) * 9 / 10],
        mean(&e[..third]),
        mean(&e[n - third..]),
    )
}

/// The played counts' hits (the main stroke on the conga mic) against
/// the grid of `tm`: p50 of |grid - hit| in ms.
fn played_p50(tm: &TempoMap, beats: &[f64], hits: &[Played], truth: &[f64]) -> f64 {
    let mut a: Vec<f64> = beats
        .iter()
        .zip(truth)
        .filter_map(|(b, t)| {
            let h = hits
                .iter()
                .filter(|h| h.mic == 0 && h.amp >= 0.5)
                .min_by(|x, y| (x.t - t).abs().total_cmp(&(y.t - t).abs()))?;
            Some((tm.beat_to_secs(*b) - h.t).abs() * 1000.0)
        })
        .collect();
    a.sort_by(|x, y| x.total_cmp(y));
    a[a.len() / 2]
}

/// Hand percussion that drifts (100 BPM give or take 1.5, a little
/// faster towards the end: 0.35 s ahead of the map by its end, on a 100
/// BPM map) and starts a steady 30 ms ahead, on three mics
/// summed: the new grid sits on the playing (p50 under 5 ms, against the
/// hits and the true pulse), with no drift, the bars kept (each true
/// downbeat on its old bar line's new time), and the tempo outside the
/// range as it was.
#[test]
fn a_drifting_percussion_take_ahead_of_the_grid_gets_its_map() {
    let dir = tmp("perc");
    let bars = 48usize;
    let n = bars * 4;
    // Bar 3 (beat 8) of a 100 BPM map is at 4.8 s; the playing is 30 ms
    // ahead of it and drifts.
    let bpm = |k: usize| {
        let x = k as f64 / n as f64;
        100.0 + 1.5 * (2.0 * std::f64::consts::PI * x).sin() + 0.5 * x
    };
    let truth = count_times(4.8 - 0.030, n, 1.0, bpm);
    let hits = hand_percussion(&truth, 4, 0.004, 0.035);
    let secs = truth.last().unwrap() + 4.0;
    let m = mics(&hits, secs);
    let names = ["CONGAS", "TOM L", "TOM R", "OH"];
    let time = Time {
        tempo: vec![tp(0.0, 100.0)],
        ..Default::default()
    };
    let p = project_with(&dir, &names, &m, time);
    let guide = ids(&p, &["TOM L", "TOM R", "CONGAS"]);
    let s = Settings::default();
    let (new, found) = run(&dir, &p, &guide, &[(8.0, 8.0 + n as f64)], &s, &mut |_| {}).unwrap();
    let f = &found[0];
    assert_eq!(f.range, (8.0, 8.0 + n as f64));
    let nt = TempoMap::new(&new, RATE);
    let ot = TempoMap::new(&p.time, RATE);
    let beats: Vec<f64> = (0..=n).map(|k| 8.0 + k as f64).collect();
    let (p50, p90, first, last) = against(&nt, &beats, &truth);
    let (o50, _, ofirst, olast) = against(&ot, &beats, &truth);
    let hp50 = played_p50(&nt, &beats, &hits, &truth);
    let hold = played_p50(&ot, &beats, &hits, &truth);
    eprintln!(
        "perc: true pulse p50 {p50:.2} p90 {p90:.2} ms, drift {:.2} ms (old p50 {o50:.1}, drift {:.1}); played hits p50 {hp50:.2} ms (old {hold:.1}); {}",
        last - first,
        olast - ofirst,
        f.summary(&ot)
    );
    assert!(p50 < 3.0, "the grid on the true pulse: p50 {p50:.2} ms");
    assert!(p90 < 6.0, "p90 {p90:.2} ms");
    assert!((last - first).abs() < 2.0, "no drift: {first:.2} {last:.2}");
    assert!(hp50 < 5.0, "the grid against the played hits: {hp50:.2} ms");
    assert!(
        f.after.p50 < 5.0 && f.before.p50 > 20.0,
        "{:?} {:?}",
        f.before,
        f.after
    );
    // The bars are kept: true downbeat k is bar 3 + k.
    for k in (0..=n).step_by(4) {
        let e = (nt.beat_to_secs(8.0 + k as f64) - truth[k]).abs();
        assert!(e < 0.008, "bar {} is {e:.4} s off its downbeat", 3 + k / 4);
    }
    // Before the join bar and after the range the old tempo, and
    // everything after the range at its old seconds.
    assert_eq!(nt.bpm_at(2.0), 100.0);
    assert_eq!(new.tempo[0], tp(0.0, 100.0));
    let after = 8.0 + n as f64 + 4.0;
    assert!((nt.beat_to_secs(after) - ot.beat_to_secs(after)).abs() < 1e-9);
    assert!((nt.beat_to_secs(after + 40.0) - ot.beat_to_secs(after + 40.0)).abs() < 1e-9);
    assert_eq!(nt.bpm_at(after + 1.0), 100.0);
    // About one point per bar, not one per wobble.
    assert!(f.points <= bars + 3, "{} points", f.points);
    assert_eq!(new.meter, p.time.meter, "the meter stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// INSIDE edges keep the range's first and last bar line where they
/// sound; more smoothing gives fewer points; 0 bars follows every count.
#[test]
fn edges_and_smoothing() {
    let dir = tmp("edges");
    let n = 32 * 4;
    let truth = count_times(4.8 - 0.020, n, 1.0, |k| {
        100.0 + 1.5 * (k as f64 / 40.0).sin()
    });
    let hits = hand_percussion(&truth, 4, 0.004, 0.0);
    let m = mics(&hits, truth.last().unwrap() + 3.0);
    let time = Time {
        tempo: vec![tp(0.0, 100.0)],
        ..Default::default()
    };
    let p = project_with(&dir, &["CONGAS", "TOM L", "TOM R", "OH"], &m, time);
    let guide = ids(&p, &["CONGAS"]);
    let ot = TempoMap::new(&p.time, RATE);
    let r = [(8.0, 8.0 + n as f64)];
    let inside = Settings {
        edges: Edges::Inside,
        ..Settings::default()
    };
    let (t_in, _) = run(&dir, &p, &guide, &r, &inside, &mut |_| {}).unwrap();
    let nt = TempoMap::new(&t_in, RATE);
    for b in [0.0, 4.0, 8.0, 8.0 + n as f64, 200.0] {
        assert!(
            (nt.beat_to_secs(b) - ot.beat_to_secs(b)).abs() < 1e-9,
            "beat {b} keeps its time"
        );
    }
    assert!((nt.beat_to_secs(16.0) - truth[8]).abs() < 0.006);
    let pts = |bars: f64| {
        let s = Settings {
            smooth_bars: bars,
            ..Settings::default()
        };
        run(&dir, &p, &guide, &r, &s, &mut |_| {}).unwrap().1[0].points
    };
    let (raw, two, eight) = (pts(0.0), pts(2.0), pts(8.0));
    eprintln!("points: raw {raw}, 2 bars {two}, 8 bars {eight}");
    assert!(raw > two && raw > eight, "{raw} {two} {eight}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A band-like backtrack (kick on the counts, snare, hats on the eighths,
/// a bass note per bar) of 46 bars drifting from 120 to 121 BPM on a
/// 120.5 BPM map, with a 3/4 section: the map follows within a few ms, the meter's bars are
/// kept, and a range in the middle leaves the tempo outside alone.
#[test]
fn a_band_backtrack_with_a_meter_change() {
    let dir = tmp("band");
    // 4/4 for 16 bars, 3/4 for 8, 4/4 again.
    let time = Time {
        tempo: vec![tp(0.0, 120.5)],
        meter: vec![
            MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            },
            MeterPoint {
                beat: 64.0,
                num: 3,
                den: 4,
            },
            MeterPoint {
                beat: 88.0,
                num: 4,
                den: 4,
            },
        ],
        ..Default::default()
    };
    let ot = TempoMap::new(&time, RATE);
    let beats: Vec<f64> = (0..=(88 + 96)).map(|b| b as f64).collect();
    let n = beats.len() - 1;
    let truth = count_times(0.010, n, 1.0, |k| 120.0 + k as f64 / n as f64);
    let secs = truth.last().unwrap() + 3.0;
    let len = (secs * RATE as f64) as usize;
    let mut x = vec![0.0f32; len];
    let kick = drum(55.0, 12.0, 0.6, 0.9, 4);
    let snare = drum(190.0, 20.0, 1.2, 0.6, 5);
    let hat = drum(4000.0, 60.0, 1.0, 0.15, 6);
    let bass = drum(41.0, 2.0, 0.0, 0.3, 7);
    let mut r = Rng(3);
    for k in 0..n {
        let t = truth[k] + r.gauss() as f64 * 0.003;
        let at = (t * RATE as f64) as i64;
        let (bar, c, _) = ot.bar_of(beats[k]);
        let _ = bar;
        add(&mut x, at, if c % 2 == 0 { &kick } else { &snare }, 1.0);
        add(&mut x, at, &hat, 1.0);
        let mid = ((truth[k] + truth[k + 1]) * 0.5 * RATE as f64) as i64;
        add(&mut x, mid, &hat, 0.7);
        if c == 0 {
            add(&mut x, at + 20, &bass, 1.0);
        }
    }
    let p = project_with(&dir, &["BAND"], &[x], time.clone());
    let guide = ids(&p, &["BAND"]);
    let s = Settings::default();
    let (new, found) = run(&dir, &p, &guide, &[(0.0, n as f64)], &s, &mut |_| {}).unwrap();
    let nt = TempoMap::new(&new, RATE);
    let (p50, p90, first, last) = against(&nt, &beats, &truth);
    eprintln!(
        "band: p50 {p50:.2} p90 {p90:.2} ms drift {:.2} ms; {}",
        last - first,
        found[0].summary(&ot)
    );
    assert!(p50 < 3.0 && p90 < 6.0, "{p50} {p90}");
    assert!((last - first).abs() < 2.0);
    assert_eq!(new.meter, time.meter);
    // The 3/4 bars stay bars: bar 17 starts on beat 64 and on its count.
    assert!((nt.beat_to_secs(64.0) - truth[64]).abs() < 0.006);
    assert!((nt.beat_to_secs(88.0) - truth[88]).abs() < 0.006);
    // A range in the middle (bars 17 to 24, the 3/4 part) leaves the
    // tempo outside its join bars alone.
    let (mid, _) = run(&dir, &p, &guide, &[(64.0, 88.0)], &s, &mut |_| {}).unwrap();
    let mt = TempoMap::new(&mid, RATE);
    assert!((mt.beat_to_secs(60.0) - ot.beat_to_secs(60.0)).abs() < 1e-9);
    assert!((mt.beat_to_secs(92.0) - ot.beat_to_secs(92.0)).abs() < 1e-9);
    assert!((mt.beat_to_secs(150.0) - ot.beat_to_secs(150.0)).abs() < 1e-9);
    assert!((mt.beat_to_secs(70.0) - truth[70]).abs() < 0.008);
    let _ = std::fs::remove_dir_all(dir);
}

/// Applied as a tempo change: audio keeps its seconds, MIDI its bars;
/// the words say how far the MIDI moved.
#[test]
fn applied_audio_stays_and_midi_follows_the_bars() {
    let mut p = Project::new("midi");
    p.time.tempo = vec![tp(0.0, 100.0)];
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "4T DARKNESS".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let track = p.tracks[0].id;
    let clip = Clip {
        id: 0,
        start: 8.0,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 8.0,
            takes: vec![crate::model::MidiTake {
                notes: vec![
                    crate::model::Note(0.0, 1.0, 60, 100, 0),
                    crate::model::Note(4.0, 1.0, 62, 100, 0),
                ],
                cc: Vec::new(),
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    };
    crate::ops::apply(&mut p, &Op::AddClip { track, clip }).unwrap();
    let mut new = p.time.clone();
    new.tempo = vec![tp(0.0, 100.0), tp(8.0, 98.0), tp(16.0, 100.0)];
    let m = midi_moved(&p, &new);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].1, 2);
    assert!(m[0].2.abs() < 1e-6 && m[0].3 > 40.0, "{m:?}");
    let w = midi_words(&m);
    assert!(
        w[0].starts_with("4T DARKNESS notes moved by +0 to +"),
        "{w:?}"
    );
    let before = p.tracks[0].clips[0].start;
    crate::ops::apply(
        &mut p,
        &Op::Retime {
            time: new,
            step: false,
        },
    )
    .unwrap();
    assert_eq!(p.tracks[0].clips[0].start, before, "MIDI keeps its beats");
}
