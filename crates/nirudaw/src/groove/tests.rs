//! QUANTIZE AUDIO and TEMPO FROM PLAYING on synthetic performances.
use super::*;
use crate::audiotools::{analyze, transients};
use crate::model::{MeterPoint, TimeMode};

const RATE: u32 = 48_000;

/// A drum-like hit: a decaying 180 Hz tone with a noisy click on top.
fn hit(len: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..len)
        .map(|k| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0;
            let t = k as f32 / RATE as f32;
            let env = (-t * 30.0).exp();
            let click = (-t * 400.0).exp() * n * 0.5;
            amp * env * ((t * 180.0 * std::f32::consts::TAU).sin() + click)
        })
        .collect()
}

/// Sound `n` long with hits at `at` (samples).
fn hits_at(n: usize, at: &[usize], amp: f32) -> Vec<f32> {
    let mut x = vec![0.0f32; n];
    for (i, a) in at.iter().enumerate() {
        let h = hit(n.saturating_sub(*a).min(RATE as usize), amp, i as u32 + 7);
        for (k, v) in h.iter().enumerate() {
            if a + k < n {
                x[a + k] += v;
            }
        }
    }
    x
}

fn feat(x: &[f32]) -> Feat {
    analyze(&[x.to_vec()], RATE, &mut |_| {})
}

/// The attacks QUANTIZE AUDIO works with.
fn attacks_of(x: &[f32]) -> Vec<u64> {
    let f = feat(x);
    hits(x, RATE, 0.5, 60.0, &transients(&f, 0.5, 60.0))
}

/// Play slices of `x` the simple way (linear fades), `n` long.
fn play(x: &[f32], sl: &[Slice], n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; n];
    for s in sl {
        let len = s.len() as usize;
        for i in 0..len {
            let o = s.at + i as i64;
            if o < 0 || o as usize >= n {
                continue;
            }
            let mut g = 1.0;
            if (i as u64) < s.fade_in {
                g *= i as f32 / s.fade_in as f32;
            }
            let left = (len - i) as u64;
            if left <= s.fade_out {
                g *= (left - 1) as f32 / s.fade_out.max(1) as f32;
            }
            out[o as usize] += g * x[s.src.0 as usize + i];
        }
    }
    out
}

fn tm120() -> TempoMap {
    TempoMap::new(&Time::default(), RATE)
}

// 120 BPM: a 16th is 6000 samples. Hits off the grid by -14..+12 ms.
const GRID16: usize = 6000;
const OFFS: [i64; 8] = [480, -600, 300, -672, 576, -240, 120, -432];

fn played() -> (Vec<f32>, Vec<usize>, Vec<usize>) {
    let n = GRID16 * 20;
    let lines: Vec<usize> = (1..=8).map(|k| k * 2 * GRID16).collect();
    let at: Vec<usize> = lines
        .iter()
        .zip(OFFS)
        .map(|(l, o)| (*l as i64 + o) as usize)
        .collect();
    (hits_at(n, &at, 0.6), at, lines)
}

fn quantized(x: &[f32], strength: f64) -> (Vec<Slice>, Vec<u64>) {
    let a = attacks_of(x);
    let cuts: Vec<u64> = a
        .iter()
        .map(|s| zero_before(x, (*s as usize).saturating_sub(48), 48) as u64)
        .collect();
    let q = Quant {
        strength,
        ..Quant::default()
    };
    let d = moves(&a, 0.0, &tm120(), &q);
    (slices(x.len() as u64, &a, &cuts, &d, q.xf), a)
}

#[test]
fn attacks_are_found_to_the_sample() {
    let (x, at, _) = played();
    let a = attacks_of(&x);
    assert_eq!(a.len(), at.len(), "{a:?}");
    for (f, t) in a.iter().zip(&at) {
        assert!((*f as i64 - *t as i64).abs() <= 48, "{f} vs {t}");
    }
}

#[test]
fn hits_off_the_grid_land_on_it() {
    let (x, _, lines) = played();
    let (sl, _) = quantized(&x, 1.0);
    let y = play(&x, &sl, x.len());
    let got = attacks_of(&y);
    assert_eq!(got.len(), lines.len(), "{got:?}");
    for (g, l) in got.iter().zip(&lines) {
        assert!((*g as i64 - *l as i64).abs() <= 4, "{g} vs line {l}");
    }
}

#[test]
fn half_strength_goes_halfway() {
    let (x, at, lines) = played();
    let (sl, det) = quantized(&x, 0.5);
    assert_eq!(det.len(), at.len());
    let y = play(&x, &sl, x.len());
    let got = attacks_of(&y);
    assert_eq!(got.len(), lines.len());
    for ((g, l), a) in got.iter().zip(&lines).zip(&det) {
        let want = (*l as f64 + *a as f64) / 2.0;
        assert!((*g as f64 - want).abs() <= 4.0, "{g} vs {want}");
    }
}

#[test]
fn no_attack_is_played_twice_and_nothing_goes_silent() {
    let (x, _, lines) = played();
    let (sl, _) = quantized(&x, 1.0);
    // In order, joined (each next one starts with its crossfade lead
    // before the previous one ends), every source attack used once.
    for w in sl.windows(2) {
        assert!(w[1].at <= w[0].end(), "gap {:?} {:?}", w[0], w[1]);
        assert!(w[1].at >= w[0].end() - w[1].fade_in as i64 - 1);
    }
    let y = play(&x, &sl, x.len());
    assert_eq!(attacks_of(&y).len(), lines.len());
    // No silence between the first and the last hit.
    let first = lines[0];
    for c in y[first..lines[7]].chunks(240) {
        let peak = c.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 1e-4, "silent stretch");
    }
}

#[test]
fn joins_do_not_click() {
    let (x, _, _) = played();
    let (sl, _) = quantized(&x, 1.0);
    let y = play(&x, &sl, x.len());
    // The second difference never gets far above the source's own (a
    // hard cut makes a step there).
    let d2 = |v: &[f32]| {
        v.windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let src = d2(&x);
    for s in &sl[1..] {
        let a = (s.at.max(1) as usize).min(y.len() - 2);
        let r = &y[a - 1..(a + s.fade_in as usize + 2).min(y.len())];
        assert!(d2(r) <= src * 1.05, "{} vs {src}", d2(r));
    }
}

#[test]
fn a_far_window_leaves_far_hits_alone() {
    let (x, at, _) = played();
    let a = attacks_of(&x);
    let q = Quant {
        window: 0.2, // 0.2 * 3000 samples = 12.5 ms
        ..Quant::default()
    };
    let d = moves(&a, 0.0, &tm120(), &q);
    for (k, m) in d.iter().enumerate() {
        let off = OFFS[k].abs();
        if off > 600 {
            assert_eq!(*m, 0, "hit {k} ({} off) moved", at[k]);
        } else {
            assert!(*m != 0);
        }
    }
}

#[test]
fn swing_delays_the_off_beats() {
    let q = Quant {
        grid: 0.5,
        swing: 1.0,
        ..Quant::default()
    };
    assert!((grid_line(0.52, &q) - (0.5 + 0.5 / 3.0)).abs() < 1e-9);
    assert!((grid_line(1.02, &q) - 1.0).abs() < 1e-9);
}

// ---------------------------------------------------------- tempo

/// A click performance: clicks at `times` (seconds).
fn clicks(times: &[f64], secs: f64) -> Vec<f32> {
    let n = (secs * RATE as f64) as usize;
    let mut x = vec![0.0f32; n];
    for (i, t) in times.iter().enumerate() {
        let a = (t * RATE as f64).round() as usize;
        let amp = if i % 4 == 0 { 0.8 } else { 0.5 };
        for k in 0..(RATE as usize / 50) {
            if a + k >= n {
                break;
            }
            let tt = k as f32 / RATE as f32;
            x[a + k] += amp * (-tt * 300.0).exp() * (tt * 1500.0 * std::f32::consts::TAU).sin();
        }
    }
    x
}

/// Beat times from a tempo curve (BPM at seconds).
fn beat_times(start: f64, secs: f64, bpm: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut v = vec![start];
    let mut t = start;
    loop {
        // Small steps through one beat.
        let mut phase = 0.0;
        while phase < 1.0 {
            let dt = 0.0005;
            phase += bpm(t) / 60.0 * dt;
            t += dt;
        }
        if t > secs - 0.3 {
            break;
        }
        v.push(t);
    }
    v
}

fn check_beats(truth: &[f64], secs: f64, prior: Option<f64>) -> Beats {
    let x = clicks(truth, secs);
    let f = feat(&x);
    let b = track_beats(&f, &x, prior);
    let got: Vec<f64> = b.at.iter().map(|s| *s as f64 / RATE as f64).collect();
    // Every true beat found within 10 ms, no extra ones.
    if got.len() != truth.len() {
        let gs: Vec<String> = got.iter().map(|g| format!("{g:.3}")).collect();
        let ts: Vec<String> = truth.iter().map(|g| format!("{g:.3}")).collect();
        panic!(
            "{} found, {} true\n{}\n{}",
            got.len(),
            truth.len(),
            gs.join(" "),
            ts.join(" ")
        );
    }
    for (g, t) in got.iter().zip(truth) {
        assert!((g - t).abs() < 0.010, "beat at {g:.4} vs {t:.4}");
    }
    b
}

#[test]
fn a_steady_performance_has_its_tempo() {
    let truth = beat_times(0.7, 30.0, |_| 104.0);
    let b = check_beats(&truth, 30.0, None);
    assert!((b.bpm - 104.0).abs() < 0.5, "{}", b.bpm);
}

#[test]
fn an_accelerando_is_followed() {
    let truth = beat_times(0.5, 40.0, |t| 90.0 + t);
    check_beats(&truth, 40.0, None);
}

#[test]
fn a_tempo_jump_is_followed() {
    let truth = beat_times(0.4, 36.0, |t| if t < 18.0 { 100.0 } else { 128.0 });
    check_beats(&truth, 36.0, None);
}

#[test]
fn double_and_half_time() {
    let at = vec![0, 100, 200, 300];
    assert_eq!(double(&at), vec![0, 50, 100, 150, 200, 250, 300]);
    assert_eq!(half(&at, 0), vec![0, 200]);
    assert_eq!(half(&at, 1), vec![100, 300]);
}

/// The map puts every beat on its count and the downbeat on a bar line;
/// its tempo is the played one.
#[test]
fn the_map_puts_the_beats_on_the_grid() {
    for (truth, f) in [
        (beat_times(1.3, 30.0, |_| 97.0), 0usize),
        (beat_times(0.9, 40.0, |t| 90.0 + t), 1),
        (
            beat_times(0.4, 36.0, |t| if t < 18.0 { 100.0 } else { 128.0 }),
            3,
        ),
    ] {
        let map = tempo_points(&truth, 4, 1.0, f, 0.0, 0.002);
        let pts = map.tempo.clone();
        let truth: Vec<f64> = truth.iter().map(|t| t + map.shift).collect();
        // Short before the first beat: everything later, the lead-in
        // at the first tempo.
        assert!(map.shift < 60.0 / 90.0 * 4.0);
        assert!((pts[0].bpm / (60.0 / (truth[1] - truth[0])) - 1.0).abs() < 0.2);
        let time = Time {
            mode: TimeMode::Bars,
            tempo: pts.clone(),
            meter: vec![MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            }],
        };
        let tm = TempoMap::new(&time, RATE);
        let b0 = tm.secs_to_beat(truth[0]);
        assert!((b0 - b0.round()).abs() < 0.01, "first beat at {b0}");
        for (i, t) in truth.iter().enumerate() {
            let s = tm.beat_to_secs(b0.round() + i as f64);
            assert!((s - t).abs() < 0.0025, "beat {i}: {s} vs {t}");
        }
        // Beat `f` is a bar line.
        let (_, count, _) = tm.bar_of(b0.round() + f as f64 + 1e-6);
        assert_eq!(count, 0, "{pts:?}");
        // Tempo within half a BPM of the played one at each beat.
        for w in truth.windows(2).step_by(4) {
            let played = 60.0 / (w[1] - w[0]);
            let at = tm.secs_to_beat((w[0] + w[1]) / 2.0);
            assert!((tm.bpm_at(at) - played).abs() < 0.5);
        }
        // A steady tempo is one point (plus the lead-in).
        if f == 0 {
            assert!(pts.len() <= 2, "{pts:?}");
        }
        assert!(
            pts.iter().all(|p| (60.0..200.0).contains(&p.bpm)),
            "{pts:?}"
        );
    }
}

#[test]
fn six_eight_counts_eighths() {
    let truth = beat_times(0.5, 10.0, |_| 180.0);
    let pts = tempo_points(&truth, 6, 0.5, 0, 0.0, 0.002).tempo;
    // 180 eighths a minute = 90 quarter notes.
    assert!((pts.last().unwrap().bpm - 90.0).abs() < 0.2, "{pts:?}");
}

/// Applying keeps every clip where it sounds: audio by its start,
/// MIDI note by note, automation and markers too.
#[test]
fn clips_keep_their_seconds_under_the_new_map() {
    use crate::model::*;
    use crate::ops::apply;
    let mut p = Project::new("free");
    for (kind, name) in [(TrackKind::Audio, "GTR"), (TrackKind::Instrument, "KEYS")] {
        apply(
            &mut p,
            &Op::AddTrack {
                kind,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    let (ta, tk) = (p.tracks[0].id, p.tracks[1].id);
    let audio = Clip {
        id: 0,
        start: 3.0,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: 480_000,
            takes: vec![AudioTake {
                file: "media/gtr.wav".into(),
                src: 0,
            }],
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
    let midi = Clip {
        id: 0,
        start: 2.0,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 16.0,
            takes: vec![MidiTake {
                notes: vec![Note(0.5, 1.0, 60, 100, 0), Note(7.25, 2.5, 64, 90, 0)],
                cc: vec![CcLane {
                    cc: 1,
                    key: None,
                    points: vec![(1.0, 0.2), (9.0, 0.8)],
                }],
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    };
    apply(
        &mut p,
        &Op::AddClip {
            track: ta,
            clip: audio,
        },
    )
    .unwrap();
    apply(
        &mut p,
        &Op::AddClip {
            track: tk,
            clip: midi,
        },
    )
    .unwrap();
    apply(
        &mut p,
        &Op::SetMarkers {
            markers: vec![Marker {
                id: 0,
                name: "A".into(),
                beat: 5.0,
                color: None,
            }],
        },
    )
    .unwrap();
    let old = TempoMap::new(&p.time, RATE);
    let secs = |p: &Project, tm: &TempoMap| -> Vec<f64> {
        let mut v = Vec::new();
        let a = &p.tracks[0].clips[0];
        v.push(tm.beat_to_secs(a.start));
        let m = &p.tracks[1].clips[0];
        let ClipData::Midi { takes, len, .. } = &m.data else {
            panic!()
        };
        v.push(tm.beat_to_secs(m.start));
        v.push(tm.beat_to_secs(m.start + len));
        for n in &takes[0].notes {
            v.push(tm.beat_to_secs(m.start + n.0));
            v.push(tm.beat_to_secs(m.start + n.0 + n.1));
        }
        for pt in &takes[0].cc[0].points {
            v.push(tm.beat_to_secs(m.start + pt.0));
        }
        v.push(tm.beat_to_secs(p.markers[0].beat));
        v
    };
    let before = secs(&p, &old);
    let mut time = p.time.clone();
    time.tempo = vec![
        TempoPoint {
            beat: 0.0,
            bpm: 93.0,
            ramp: false,
        },
        TempoPoint {
            beat: 6.0,
            bpm: 141.0,
            ramp: true,
        },
        TempoPoint {
            beat: 14.0,
            bpm: 77.0,
            ramp: false,
        },
    ];
    let ops = keep_time_ops(&p, &time, 0.0);
    let mut h = crate::ops::History::default();
    let orig = p.clone();
    h.apply(&mut p, &Op::Batch { ops }).unwrap();
    let new = TempoMap::new(&p.time, RATE);
    let after = secs(&p, &new);
    for (a, b) in before.iter().zip(&after) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }
    // One undo step back to the same project.
    h.undo(&mut p);
    assert_eq!(p, orig);
}

/// A recording that starts a moment before its first beat: the music
/// moves later by whole counts at the first tempo, all of it together.
#[test]
fn a_short_lead_in_moves_everything_later_together() {
    let truth = beat_times(0.8, 12.0, |_| 95.0);
    let map = tempo_points(&truth, 4, 1.0, 0, 0.0, 0.002);
    assert!(map.shift > 0.0);
    assert!((map.tempo[0].bpm - 95.0).abs() < 0.5, "{:?}", map.tempo);
    // Bar 2 starts on the first beat.
    let time = Time {
        tempo: map.tempo.clone(),
        ..Time::default()
    };
    let tm = TempoMap::new(&time, RATE);
    assert!((tm.beat_to_secs(4.0) - (truth[0] + map.shift)).abs() < 0.0025);
}

// ------------------------------------------- 1.5.1: the take's span only

fn tp(beat: f64, bpm: f64) -> TempoPoint {
    TempoPoint {
        beat,
        bpm,
        ramp: false,
    }
}

fn marker(beat: f64) -> crate::model::Marker {
    crate::model::Marker {
        id: 1,
        name: "LATER".into(),
        beat,
        color: None,
    }
}

/// Every beat of the take on its count in the new map, within 2 ms.
fn beats_on_counts(m: &span::SpanMap, truth: &[f64]) {
    let nt = TempoMap::new(&m.time, RATE);
    let q = 1.0;
    for (i, t) in truth.iter().enumerate() {
        let at = nt.beat_to_secs(m.span.0 + i as f64 * q);
        assert!((at - (t + m.shift)).abs() < 0.0025, "beat {i}: {at} vs {t}");
    }
}

/// Tempo and signature points before and after the take survive: before
/// it bit for bit, after it moved by whole beats with the same tempo, so
/// what comes after keeps its seconds and its bar.
#[test]
fn points_outside_the_take_survive() {
    let mut p = Project::new("span");
    p.time.tempo = vec![tp(0.0, 100.0), tp(8.0, 96.0), tp(64.0, 140.0)];
    p.time.meter = vec![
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
    ];
    p.markers = vec![marker(70.0)];
    // A free take from 8 s to 28 s at about 110 BPM.
    let truth = beat_times(8.0, 28.0, |t| 108.0 + (t - 8.0) * 0.2);
    let m = span::span_map(&p, &truth, 4, 1.0, 0, 0.002).unwrap();
    assert_eq!(m.shift, 0.0);
    // Before: the points up to the origin are the old ones.
    // (A point at the origin itself only governed the lead-in, which now
    // has its own tempo.)
    assert!(m.origin >= 8.0, "{}", m.origin);
    let before: Vec<_> = m.time.tempo.iter().filter(|x| x.beat < m.origin).collect();
    let old: Vec<_> = p.time.tempo.iter().filter(|x| x.beat < m.origin).collect();
    assert_eq!(before, old);
    assert_eq!(before[0], &tp(0.0, 100.0));
    let (e_old, delta) = m.after.expect("the old map goes on after the take");
    assert!(e_old <= 64.0);
    // After: 140 BPM and 3/4 at 64 + delta, exactly.
    assert!(m.time.tempo.iter().any(|x| *x == tp(64.0 + delta, 140.0)));
    assert!(m
        .time
        .meter
        .iter()
        .any(|x| x.beat == 64.0 + delta && (x.num, x.den) == (3, 4)));
    // The old tempo (96) is back from E on.
    let ot = TempoMap::new(&p.time, RATE);
    let nt = TempoMap::new(&m.time, RATE);
    assert!((nt.bpm_at(e_old + delta + 0.5) - 96.0).abs() < 1e-9);
    // The marker keeps its seconds and its place in the bars.
    let b = m.conv(&ot, &nt, RATE, 70.0);
    assert_eq!(b, 70.0 + delta);
    assert!((nt.beat_to_secs(b) - ot.beat_to_secs(70.0)).abs() < 1e-6);
    beats_on_counts(&m, &truth);
    // The first beat on a bar line.
    let (_, count, frac) = nt.bar_of(m.span.0);
    assert_eq!((count, frac < 1e-6), (0, true));
    // The ops: one SetTime with this map, the marker moved.
    let ops = span::span_ops(&p, &m);
    assert!(matches!(ops.last(), Some(Op::SetTime { time }) if *time == m.time));
    assert!(ops
        .iter()
        .any(|o| matches!(o, Op::SetMarkers { markers } if markers[0].beat == 70.0 + delta)));
}

/// Songs keep their own tempo; a take across a song's start is refused.
#[test]
fn songs_keep_their_tempo() {
    use crate::model::Song;
    let mut p = Project::new("songs");
    p.time.tempo = vec![tp(0.0, 90.0), tp(48.0, 130.0)];
    p.songs = vec![
        Song {
            id: 1,
            name: "ONE".into(),
            start: 0.0,
            end: 48.0,
            ..Default::default()
        },
        Song {
            id: 2,
            name: "TWO".into(),
            start: 48.0,
            end: 112.0,
            ..Default::default()
        },
    ];
    // Song TWO starts at 32 s (48 beats at 90 BPM); a take at 34 to 50 s.
    let truth = beat_times(34.0, 50.0, |_| 124.0);
    let m = span::span_map(&p, &truth, 4, 1.0, 0, 0.002).unwrap();
    assert_eq!(m.time.tempo[0], tp(0.0, 90.0));
    assert!(m.origin >= 48.0, "{}", m.origin);
    beats_on_counts(&m, &truth);
    let ops = span::span_ops(&p, &m);
    let songs = ops
        .iter()
        .find_map(|o| match o {
            Op::SetSongs { songs } => Some(songs.clone()),
            _ => None,
        })
        .expect("song TWO's end moves with its bars");
    assert_eq!(
        (songs[0].start, songs[0].end, songs[1].start),
        (0.0, 48.0, 48.0)
    );
    let (_, delta) = m.after.unwrap();
    assert_eq!(songs[1].end, 112.0 + delta);
    // Across the start of TWO: refused, nothing changes.
    let across = beat_times(26.0, 40.0, |_| 100.0);
    let e = span::span_map(&p, &across, 4, 1.0, 0, 0.002).unwrap_err();
    assert!(e.contains("song ONE") || e.contains("song TWO"), "{e}");
}

/// A take with nothing after it lets its last tempo go on, and in an
/// empty project with the take near the start everything may move later,
/// as in 1.5.0.
#[test]
fn a_take_at_the_end_keeps_its_last_tempo() {
    let p = Project::new("end");
    let truth = beat_times(6.0, 20.0, |_| 87.0);
    let m = span::span_map(&p, &truth, 4, 1.0, 0, 0.002).unwrap();
    assert!(m.after.is_none());
    let nt = TempoMap::new(&m.time, RATE);
    assert!((nt.bpm_at(1000.0) - 87.0).abs() < 0.5);
    beats_on_counts(&m, &truth);
    let short = beat_times(0.3, 10.0, |_| 95.0);
    let m = span::span_map(&p, &short, 4, 1.0, 0, 0.002).unwrap();
    assert!(m.shift > 0.0);
    beats_on_counts(&m, &short);
}

/// The audio clip the take was found in sounds where it did, and its
/// onsets land on the new beats.
#[test]
fn the_clips_keep_their_seconds_over_the_span() {
    use crate::model::*;
    let mut p = Project::new("clip");
    p.time.tempo = vec![tp(0.0, 120.0)];
    apply_add_audio(&mut p, 10.0, 960_000);
    apply_add_audio(&mut p, 80.0, 48_000);
    let truth = beat_times(5.0, 25.0, |_| 101.0);
    let m = span::span_map(&p, &truth, 4, 1.0, 0, 0.002).unwrap();
    let ops = span::span_ops(&p, &m);
    let mut q = p.clone();
    crate::ops::apply(&mut q, &Op::Batch { ops }).unwrap();
    let (ot, nt) = (TempoMap::new(&p.time, RATE), TempoMap::new(&q.time, RATE));
    for (a, b) in p.tracks[0].clips.iter().zip(&q.tracks[0].clips) {
        assert!((ot.beat_to_secs(a.start) - nt.beat_to_secs(b.start)).abs() < 1e-6);
    }
    // The later clip moved by exactly delta beats.
    let (_, delta) = m.after.unwrap();
    assert_eq!(q.tracks[0].clips[1].start, 80.0 + delta);
}

fn apply_add_audio(p: &mut Project, start: f64, frames: u64) {
    use crate::model::*;
    if p.tracks.is_empty() {
        crate::ops::apply(
            p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "GTR".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    let track = p.tracks[0].id;
    let clip = Clip {
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake {
                file: "media/gtr.wav".into(),
                src: 0,
            }],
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
    crate::ops::apply(p, &Op::AddClip { track, clip }).unwrap();
}

/// 1.5.1 integ: the TIME row and GO TO over a map that TEMPO FROM PLAYING
/// changed over a take only. Every tick sits at its second in the new
/// map; before the origin and after the take's end bar the row reads as
/// before (the same seconds, after the take `delta` beats later), and GO
/// TO a time lands where the music is.
#[test]
fn the_time_row_follows_a_tempo_from_playing_span() {
    use crate::ui::clock::{parse_goto, time_ticks};
    let mut p = Project::new("span-time");
    p.time.tempo = vec![tp(0.0, 100.0), tp(8.0, 96.0), tp(64.0, 140.0)];
    p.markers = vec![marker(70.0)];
    let truth = beat_times(8.0, 28.0, |t| 108.0 + (t - 8.0) * 0.2);
    let m = span::span_map(&p, &truth, 4, 1.0, 0, 0.002).unwrap();
    let (e_old, delta) = m.after.expect("the old map goes on");
    let ot = TempoMap::new(&p.time, RATE);
    let nt = TempoMap::new(&m.time, RATE);
    let end = 120.0 + delta.max(0.0);
    let new = time_ticks(&nt, 0.0, end, 1920.0, 48.0);
    let old = time_ticks(&ot, 0.0, end, 1920.0, 48.0);
    assert!(new.len() > 10, "{}", new.len());
    for w in new.windows(2) {
        assert!(w[1].beat > w[0].beat && w[1].secs > w[0].secs);
    }
    for t in &new {
        assert!(
            (nt.beat_to_secs(t.beat) - t.secs).abs() < 1e-6,
            "{}",
            t.secs
        );
    }
    // The same labelled seconds: before the origin at the same beat,
    // after the end bar `delta` beats later.
    let o_secs = ot.beat_to_secs(m.origin);
    let e_secs = ot.beat_to_secs(e_old);
    assert!((nt.beat_to_secs(e_old + delta) - e_secs).abs() < 1e-6);
    let mut checked = (0, 0);
    for t in new.iter().filter(|t| t.label.is_some()) {
        let Some(o) = old.iter().find(|o| (o.secs - t.secs).abs() < 1e-9) else {
            continue;
        };
        assert_eq!(o.label, t.label);
        if t.secs < o_secs - 1e-9 {
            assert!((o.beat - t.beat).abs() < 1e-9, "before: {}", t.secs);
            checked.0 += 1;
        } else if t.secs > e_secs + 1e-9 {
            assert!((o.beat + delta - t.beat).abs() < 1e-6, "after: {}", t.secs);
            checked.1 += 1;
        }
    }
    assert!(checked.0 > 0 && checked.1 > 0, "{checked:?}");
    // GO TO a time before the take and after it.
    let before = format!("{:.3}s", o_secs * 0.5);
    let b_old = parse_goto(&before, &ot).unwrap();
    assert!((parse_goto(&before, &nt).unwrap() - b_old).abs() < 1e-9);
    let after = format!("{:.3}s", e_secs + 2.0);
    let a_old = parse_goto(&after, &ot).unwrap();
    assert!((parse_goto(&after, &nt).unwrap() - (a_old + delta)).abs() < 1e-6);
    // Inside the take a time is where the playing was.
    let mid = truth[truth.len() / 2];
    let b = parse_goto(&format!("{mid:.4}s"), &nt).unwrap();
    assert!((nt.beat_to_secs(b) - mid).abs() < 1e-3);
}
