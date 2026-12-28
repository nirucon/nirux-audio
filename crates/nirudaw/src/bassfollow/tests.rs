//! 1.12.0 bass-follow on synthetic material: distorted power-chord riffs
//! in E, B and F# with palm-muted chugs and chord changes (known roots),
//! kick patterns in a drum mix and a close mic, and the styles' rules
//! (the range, the keyswitches, the fills, one undo step).
// The generators index several buffers at once.
#![allow(clippy::needless_range_loop)]
use super::detect;
use super::source::{self as src, Found, Pitch, Rhythm};
use super::*;
use crate::model::{Clip, ClipData, MidiTake, Project, TrackKind};
use crate::ops::Op;
use std::path::{Path, PathBuf};

pub(crate) const RATE: u32 = 48_000;
const TAU: f32 = std::f32::consts::TAU;
/// The riffs' tempo (a beat is half a second).
pub(crate) const BPM: f64 = 120.0;

/// A tiny deterministic noise.
pub(crate) struct Rng(pub u32);
impl Rng {
    /// -1..1.
    pub fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0
    }
}

fn hz(m: u8) -> f32 {
    440.0 * 2f32.powf((m as f32 - 69.0) / 12.0)
}

/// A one-pole low pass coefficient.
fn k_of(f: f32) -> f32 {
    1.0 - (-TAU * f / RATE as f32).exp()
}

/// A riff's chord: its root (the guitar's low note), length (beats) and
/// whether it is palm-muted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strum {
    pub root: u8,
    pub beats: f64,
    pub palm: bool,
}

pub(crate) fn s(root: u8, beats: f64, palm: bool) -> Strum {
    Strum { root, beats, palm }
}

/// A distorted rhythm guitar playing `riff` (power chords: root, fifth
/// and octave as bright strings) from beat `at0` at `BPM`, through a
/// high-gain amp (tanh) and a cab (75 Hz high pass, so the lowest
/// strings' fundamentals are weak, as through a real cab; 5 kHz low
/// pass). Palm-muted chords are darker and die in about 50 ms. Returns
/// the sound and each chord's attack (samples).
pub(crate) fn guitar(
    riff: &[Strum],
    at0: f64,
    total_beats: f64,
    seed: u32,
) -> (Vec<f32>, Vec<usize>) {
    let spb = RATE as f64 * 60.0 / BPM;
    let n = (total_beats * spb) as usize;
    let mut x = vec![0.0f32; n];
    let mut r = Rng(seed);
    let mut attacks = Vec::new();
    let mut t = at0;
    for st in riff {
        let a = (t * spb) as usize;
        let len = (st.beats * spb) as usize;
        attacks.push(a);
        let notes = [st.root, st.root + 7, st.root + 12];
        let mut ph = [r.next().abs(), r.next().abs(), r.next().abs()];
        let bright = if st.palm { k_of(600.0) } else { k_of(2600.0) };
        let (mut l1, mut l2) = (0.0f32, 0.0f32);
        for i in 0..len.min(n - a) {
            let tt = i as f32 / RATE as f32;
            let mut v = 0.0;
            for (j, m) in notes.iter().enumerate() {
                let f = hz(*m) * (1.0 + 0.0008 * j as f32);
                ph[j] = (ph[j] + f / RATE as f32).fract();
                v += (2.0 * ph[j] - 1.0) * [1.0, 0.8, 0.5][j];
            }
            l1 += bright * (v - l1);
            l2 += bright * (l1 - l2);
            let env = if st.palm {
                (-tt * 45.0).exp()
            } else {
                0.55 + 0.45 * (-tt * 1.5).exp()
            };
            let att = (i as f32 / 96.0).min(1.0);
            // The fretting hand lets go 8 ms before the next chord.
            let rel = ((len - i) as f32 / 384.0).min(1.0);
            let pick = if i < 240 {
                0.4 * r.next() * (1.0 - i as f32 / 240.0)
            } else {
                0.0
            };
            x[a + i] += (l2 * env + pick) * att * rel;
        }
        t += st.beats;
    }
    // The amp: high gain into tanh; the cab.
    let (mut h1, mut h2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let hp = k_of(75.0);
    let lp = k_of(5000.0);
    for v in x.iter_mut() {
        let d = (14.0 * *v).tanh() * 0.5 + 0.0008 * r.next();
        h1 += hp * (d - h1);
        let a = d - h1;
        h2 += hp * (a - h2);
        let b = a - h2;
        y1 += lp * (b - y1);
        y2 += lp * (y1 - y2);
        *v = y2;
    }
    (x, attacks)
}

/// A drum kit (a kick, a snare and hats) mixed to mono, and the kicks'
/// times (samples): `kicks` and `snares` are beats.
pub(crate) fn drum_mix(kicks: &[f64], snares: &[f64], total_beats: f64) -> (Vec<f32>, Vec<usize>) {
    use crate::drumsmidi::synth::{kick, noise, snare};
    let spb = RATE as f64 * 60.0 / BPM;
    let n = (total_beats * spb) as usize;
    let mut x = noise(n, 0.0005, 5);
    let mut at = Vec::new();
    for (i, k) in kicks.iter().enumerate() {
        let a = (k * spb) as usize + (i * 37 % 13) * 5;
        kick(&mut x, a, 0.7 - 0.05 * (i % 3) as f32);
        at.push(a);
    }
    for (i, b) in snares.iter().enumerate() {
        snare(&mut x, (b * spb) as usize, 0.6, 10 + i as u32);
    }
    // Hats on every eighth: short bright noise.
    let w = noise(n, 1.0, 77);
    let mut e = 0.0;
    while e < total_beats {
        let a = (e * spb) as usize;
        let mut prev = 0.0f32;
        for k in 0..2400usize.min(n.saturating_sub(a)) {
            let t = k as f32 / RATE as f32;
            let hpv = w[a + k] - prev;
            prev = w[a + k];
            x[a + k] += 0.18 * (-t * 60.0).exp() * hpv;
        }
        e += 0.5;
    }
    (x, at)
}

/// The riff each tuning is tested with: open chords, eighth and
/// sixteenth chugs, semitone doom moves and longer holds, roots from
/// `r` (the guitar's open low string: E2, B1 or F#1).
pub(crate) fn test_riff(r: u8) -> Vec<Strum> {
    let mut v = vec![s(r, 2.0, false)];
    v.extend((0..4).map(|_| s(r, 0.5, true)));
    v.push(s(r + 3, 1.0, false));
    v.extend((0..2).map(|_| s(r + 3, 0.5, true)));
    v.push(s(r + 5, 2.0, false));
    v.push(s(r + 1, 1.0, false));
    v.extend((0..4).map(|_| s(r, 0.25, true)));
    v.push(s(r + 7, 2.0, false));
    v.push(s(r + 6, 1.0, false));
    v.extend((0..2).map(|_| s(r + 5, 0.5, true)));
    v.push(s(r + 10, 1.0, false));
    v.push(s(r + 8, 2.0, false));
    v.extend((0..4).map(|_| s(r + 3, 0.5, true)));
    v.push(s(r, 4.0, false));
    v
}

/// Root accuracy and chug detection on a riff: (hits found, roots
/// right, chugs right) of the riff's chords.
fn score(riff: &[Strum], attacks: &[usize], heard: &[detect::GuitarHit]) -> (usize, usize, usize) {
    let tol = (RATE as usize * 25) / 1000;
    let (mut found, mut roots, mut chugs) = (0, 0, 0);
    for (st, a) in riff.iter().zip(attacks) {
        let Some(h) = heard
            .iter()
            .find(|h| (h.at as i64 - *a as i64).unsigned_abs() as usize <= tol)
        else {
            continue;
        };
        found += 1;
        if h.pc == Some(st.root % 12) {
            roots += 1;
        }
        if h.chug == st.palm {
            chugs += 1;
        }
    }
    (found, roots, chugs)
}

#[test]
fn distorted_power_chord_roots_in_e_b_and_fsharp() {
    let mut lines = Vec::new();
    // Chords, hits found, roots right, chugs right, roots right in time.
    let mut all = (0usize, 0usize, 0usize, 0usize, 0usize);
    for (name, low) in [("E", 40u8), ("B", 35), ("F#", 30)] {
        let riff = test_riff(low);
        let beats: f64 = riff.iter().map(|x| x.beats).sum::<f64>() + 3.0;
        let (x, attacks) = guitar(&riff, 1.0, beats, low as u32);
        let heard = detect::guitar(&x, RATE, 0.5);
        let (found, roots, chugs) = score(&riff, &attacks, &heard);
        // What the bass plays from: the root stretch sounding 30 ms
        // into each chord.
        let st = detect::stretches(&heard, RATE);
        let in_time = riff
            .iter()
            .zip(&attacks)
            .filter(|(c, a)| {
                let t = **a as u64 + RATE as u64 * 30 / 1000;
                st.iter().any(|s| s.0 <= t && t < s.1 && s.2 == c.root % 12)
            })
            .count();
        let n = riff.len();
        lines.push(format!(
            "{name}: {found}/{n} hits found, roots {roots}/{found} ({:.1} %), chugs {chugs}/{found}, \
             {} extra hits, the root in time at {in_time}/{n} chords ({:.1} %)",
            100.0 * roots as f64 / found.max(1) as f64,
            heard.len().saturating_sub(found),
            100.0 * in_time as f64 / n as f64
        ));
        all.0 += n;
        all.1 += found;
        all.2 += roots;
        all.3 += chugs;
        all.4 += in_time;
        let tol = RATE as i64 * 25 / 1000;
        let missed: Vec<(usize, Strum)> = riff
            .iter()
            .zip(&attacks)
            .enumerate()
            .filter(|(_, (_, a))| {
                !heard
                    .iter()
                    .any(|h| (h.at as i64 - **a as i64).abs() <= tol)
            })
            .map(|(i, (st, _))| (i, *st))
            .collect();
        assert!(
            found as f64 >= 0.85 * n as f64,
            "{name}: {found}/{n} hits, missed {missed:?}"
        );
        if !missed.is_empty() {
            eprintln!("{name}: missed {missed:?}");
        }
        assert!(
            roots as f64 >= 0.9 * found as f64,
            "{name}: roots {roots}/{found}: {:?}",
            heard.iter().map(|h| h.pc).collect::<Vec<_>>()
        );
        assert!(
            chugs as f64 >= 0.85 * found as f64,
            "{name}: chugs {chugs}/{found}"
        );
        assert!(
            in_time as f64 >= 0.85 * n as f64,
            "{name}: in time {in_time}/{n}: {st:?}"
        );
    }
    eprintln!("{}", lines.join("\n"));
    eprintln!(
        "ROOT ACCURACY: {:.1} % of {} hits found ({} of {} chords, {:.1} %); the root in time at {:.1} % of the chords; chugs {:.1} %",
        100.0 * all.2 as f64 / all.1.max(1) as f64,
        all.1,
        all.1,
        all.0,
        100.0 * all.1 as f64 / all.0.max(1) as f64,
        100.0 * all.4 as f64 / all.0.max(1) as f64,
        100.0 * all.3 as f64 / all.1.max(1) as f64
    );
}

#[test]
fn roots_hold_on_single_low_notes_and_chord_stretches() {
    // A doom riff of single notes and power chords: the stretches.
    let riff = [
        s(40, 4.0, false),
        s(41, 4.0, false),
        s(43, 2.0, false),
        s(38, 2.0, false),
    ];
    let (x, _) = guitar(&riff, 0.5, 14.0, 3);
    let heard = detect::guitar(&x, RATE, 0.5);
    let st = detect::stretches(&heard, RATE);
    let pcs: Vec<u8> = st.iter().map(|x| x.2).collect();
    assert_eq!(pcs, vec![4, 5, 7, 2], "{st:?} from {heard:?}");
    // Each stretch runs to the next one.
    for w in st.windows(2) {
        assert!(
            w[1].0 >= w[0].1 && w[1].0 - w[0].1 < RATE as u64 / 10,
            "{st:?}"
        );
    }
}

#[test]
fn kicks_are_heard_in_a_drum_mix_and_a_close_mic() {
    // Kicks on 1, the and of 2, 3 and a double on 4 (16ths), snares on
    // 2 and 4, hats on every eighth: 4 bars.
    let mut kicks = Vec::new();
    let mut snares = Vec::new();
    for bar in 0..4 {
        let b = 1.0 + bar as f64 * 4.0;
        kicks.extend([b, b + 1.5, b + 2.0, b + 3.0, b + 3.25]);
        snares.extend([b + 1.0, b + 3.0]);
    }
    let (x, truth) = drum_mix(&kicks, &snares, 18.0);
    let found = detect::kicks(&x, RATE, 0.5, false);
    let tol = RATE as usize * 3 / 1000;
    let mut errs = Vec::new();
    for t in &truth {
        let near = found
            .iter()
            .map(|(a, _)| (*a as i64 - *t as i64).abs())
            .min()
            .unwrap_or(i64::MAX);
        errs.push(near);
    }
    let hit = errs.iter().filter(|e| **e as usize <= tol).count();
    let extra = found.len() as i64 - hit as i64;
    let worst = errs
        .iter()
        .copied()
        .filter(|e| *e as usize <= tol)
        .max()
        .unwrap_or(0);
    eprintln!(
        "KICKS IN A MIX: {hit}/{} within 3 ms (worst {:.2} ms), {extra} extra",
        truth.len(),
        worst as f64 * 1000.0 / RATE as f64
    );
    assert_eq!(hit, truth.len(), "{errs:?}");
    assert!(extra <= 0, "snares or hats taken for kicks: {found:?}");
    // The close mic (the kick alone with a little bleed).
    let (k, truth) = drum_mix(&kicks, &[], 18.0);
    let found = detect::kicks(&k, RATE, 0.5, true);
    let ok = truth
        .iter()
        .filter(|t| {
            found
                .iter()
                .any(|(a, _)| (*a as i64 - **t as i64).unsigned_abs() as usize <= tol)
        })
        .count();
    assert_eq!(ok, truth.len());
}

// ------------------------------------------------------------ the lines

fn tm() -> crate::tempo::TempoMap {
    let mut time = crate::model::Time::default();
    time.tempo[0].bpm = BPM;
    crate::tempo::TempoMap::new(&time, RATE)
}

fn ch(start: f64, end: f64, root: u8) -> Chord {
    Chord {
        start,
        end,
        root,
        quality: Quality::Power,
        conf: 1.0,
    }
}

fn kick_hits(beats: &[f64]) -> Vec<Hit> {
    beats
        .iter()
        .map(|b| Hit {
            beat: *b,
            vel: 110,
            chug: false,
        })
        .collect()
}

fn line(style: Style, hits: &[Hit], chords: &[Chord], ends: &[f64], s: &Settings) -> Vec<Note> {
    let tm = tm();
    let inp = Input {
        hits,
        chords,
        key: Key::minor(4),
        span: (0.0, 16.0),
        ends,
        tm: &tm,
    };
    generate(&inp, &Settings { style, ..*s })
}

#[test]
fn never_below_the_lowest_string_nor_above_the_top_fret() {
    let tm = tm();
    let hits: Vec<Hit> = (0..64)
        .map(|i| Hit {
            beat: i as f64 * 0.25,
            vel: 60 + (i * 7 % 60) as u8,
            chug: i % 3 == 0,
        })
        .collect();
    for tuning in 0..TUNINGS.len() {
        for root in 0..12u8 {
            let chords: Vec<Chord> = (0..8)
                .map(|i| ch(i as f64 * 2.0, i as f64 * 2.0 + 2.0, (root + i * 5) % 12))
                .collect();
            for style in Style::ALL {
                for octave in Octave::ALL {
                    for density in [0.0, 0.5, 1.0] {
                        let s = Settings {
                            style,
                            density,
                            octave,
                            bass: Bass::of(tuning),
                            humanize: 0.5,
                            ..Settings::default()
                        };
                        let inp = Input {
                            hits: &hits,
                            chords: &chords,
                            key: Key::minor(root),
                            span: (0.0, 16.0),
                            ends: &[8.0],
                            tm: &tm,
                        };
                        let (lo, hi) = s.bass.range();
                        let notes = generate(&inp, &s);
                        assert!(played(&notes).count() > 0, "{style:?} {tuning}");
                        for n in played(&notes) {
                            assert!(
                                n.key() >= lo && n.key() <= hi,
                                "{style:?} {octave:?} {} {}: {} outside {lo}..{hi}",
                                s.bass.name(),
                                density,
                                n.key()
                            );
                            assert!(n.start() >= 0.0 && n.end() <= 16.0 + arts::HOLD_INTO + 1e-9);
                        }
                        // One note at a time (held a 32nd into a slide or a
                        // hammer-on, which has its keyswitch then).
                        let p: Vec<&Note> = played(&notes).collect();
                        for w in p.windows(2) {
                            let into = notes.iter().any(|k| {
                                k.key() >= arts::LOWEST
                                    && k.start() == w[1].start()
                                    && matches!(
                                        arts::of_key(k.key()),
                                        Some(Art::Slide | Art::Legato)
                                    )
                            });
                            let over = if into || !s.keyswitches {
                                arts::HOLD_INTO
                            } else {
                                0.0
                            };
                            assert!(
                                w[0].end() <= w[1].start() + over + 1e-9,
                                "{style:?}: overlap"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_lowest_root_of_each_tuning() {
    // E in each tuning: E1 on an E bass, E1 on a B bass (B0 is lower but
    // not E), and an F# bass plays F# on its open string.
    assert_eq!(Bass::of(0).range(), (28, 67));
    assert_eq!(Bass::of(1).range(), (23, 67));
    assert_eq!(Bass::of(2).range(), (23, 62));
    assert_eq!(Bass::of(4).range(), (18, 57));
    assert_eq!(Bass::of(5).range(), (18, 62));
    let hits = kick_hits(&[0.0, 4.0, 8.0, 12.0]);
    for (i, want) in [(0usize, 28u8), (2, 30), (4, 18)] {
        let s = Settings {
            bass: Bass::of(i),
            humanize: 0.0,
            fills: false,
            ..Settings::default()
        };
        let root = if i == 0 { 4 } else { 6 };
        let n = line(Style::FollowKick, &hits, &[ch(0.0, 16.0, root)], &[], &s);
        let k: Vec<u8> = played(&n).map(|n| n.key()).collect();
        assert!(k.iter().all(|x| *x == want), "{i}: {k:?}");
    }
}

#[test]
fn follow_kick_lands_on_every_kick_with_its_chord() {
    let beats = [
        0.0, 1.5, 2.0, 3.25, 4.0, 5.5, 6.0, 7.0, 8.0, 9.5, 10.0, 11.75,
    ];
    let hits = kick_hits(&beats);
    let chords = [ch(0.0, 4.0, 4), ch(4.0, 8.0, 7), ch(8.0, 16.0, 2)];
    let s = Settings {
        humanize: 0.0,
        fills: false,
        strict: 1.0,
        keyswitches: false,
        ..Settings::default()
    };
    let n = line(Style::FollowKick, &hits, &chords, &[], &s);
    let starts: Vec<f64> = n.iter().map(|n| n.start()).collect();
    assert_eq!(starts, beats.to_vec());
    for x in &n {
        let c = chords
            .iter()
            .find(|c| x.start() >= c.start && x.start() < c.end)
            .unwrap();
        assert_eq!(x.key() % 12, c.root, "{x:?}");
    }
    // Strict 0: on the sixteenth grid; a kick 20 ms late moves there.
    let late = kick_hits(&[0.04, 1.0]);
    let s0 = Settings { strict: 0.0, ..s };
    let n = line(Style::FollowKick, &late, &chords, &[], &s0);
    assert!((n[0].start() - 0.0).abs() < 1e-9, "{n:?}");
    // Density 0: only the loud kicks on a count.
    let mut soft = kick_hits(&beats);
    soft[1].vel = 40;
    soft[3].vel = 40;
    let n = line(
        Style::FollowKick,
        &soft,
        &chords,
        &[],
        &Settings { density: 0.0, ..s },
    );
    assert!(
        n.iter()
            .all(|x| (x.start() - x.start().round()).abs() < 1e-9),
        "{n:?}"
    );
}

#[test]
fn double_guitar_palm_mutes_the_chugs_with_the_keyswitch() {
    let hits = vec![
        Hit {
            beat: 0.0,
            vel: 110,
            chug: false,
        },
        Hit {
            beat: 2.0,
            vel: 100,
            chug: true,
        },
        Hit {
            beat: 2.5,
            vel: 100,
            chug: true,
        },
        Hit {
            beat: 3.0,
            vel: 110,
            chug: false,
        },
    ];
    let s = Settings {
        humanize: 0.0,
        fills: false,
        keyswitches: true,
        ..Settings::default()
    };
    let n = line(Style::DoubleGuitar, &hits, &[ch(0.0, 16.0, 4)], &[], &s);
    let pm = arts::key(Art::Palm).unwrap();
    let ks: Vec<(f64, u8)> = n
        .iter()
        .filter(|x| x.key() >= arts::LOWEST)
        .map(|x| (x.start(), x.key()))
        .collect();
    // Palm mute over each chug (as NIRUBASS's note menu writes it: the
    // note's own start and length), none over the open chords.
    assert_eq!(ks.len(), 2, "{ks:?}");
    assert!(ks.iter().all(|k| k.1 == pm), "{ks:?}");
    for c in [2.0, 2.5] {
        let note = played(&n).find(|x| (x.start() - c).abs() < 1e-9).unwrap();
        assert!(note.len() <= 0.5, "a chug is short: {note:?}");
        assert!(n
            .iter()
            .any(|x| x.key() == pm && x.start() == note.start() && x.len() == note.len()));
    }
    // Keyswitches off: only played notes.
    let n = line(
        Style::DoubleGuitar,
        &hits,
        &[ch(0.0, 16.0, 4)],
        &[],
        &Settings {
            keyswitches: false,
            ..s
        },
    );
    assert!(n.iter().all(|x| x.key() < arts::LOWEST));
}

#[test]
fn doom_hold_one_note_per_chord_slides_into_changes() {
    let chords = [ch(0.0, 4.0, 4), ch(4.0, 8.0, 5), ch(8.0, 16.0, 7)];
    let s = Settings {
        humanize: 0.0,
        fills: false,
        density: 0.0,
        keyswitches: true,
        ..Settings::default()
    };
    let n = line(Style::DoomHold, &[], &chords, &[], &s);
    let p: Vec<&Note> = played(&n).collect();
    assert_eq!(p.len(), 3, "{p:?}");
    // Long notes with a natural release before the next (or touching
    // it where it slides in).
    assert!(p[0].len() > 3.5);
    let slides = n
        .iter()
        .filter(|x| Some(x.key()) == arts::key(Art::Slide))
        .count();
    assert_eq!(slides, 2, "{n:?}");
    // Density: re-strikes on each bar line of a long chord.
    let n = line(
        Style::DoomHold,
        &[],
        &chords,
        &[],
        &Settings { density: 0.5, ..s },
    );
    assert_eq!(played(&n).count(), 4, "{n:?}");
}

#[test]
fn eighths_and_walking_keep_their_pulse() {
    let chords = [ch(0.0, 8.0, 9), ch(8.0, 16.0, 2)];
    let s = Settings {
        humanize: 0.0,
        fills: false,
        ..Settings::default()
    };
    let n = line(Style::EighthsDrive, &[], &chords, &[], &s);
    assert_eq!(played(&n).count(), 32);
    assert!(played(&n).all(|x| x.key() % 12 == 9 || x.key() % 12 == 2));
    let n = line(Style::Walking, &[], &chords, &[], &s);
    let p: Vec<&Note> = played(&n).collect();
    assert_eq!(p.len(), 16, "quarters to the last beat: {p:?}");
    // Beat 8 is the new root; beat 7 leads into it by a half step or a
    // scale step.
    let at = |b: f64| {
        p.iter()
            .find(|x| (x.start() - b).abs() < 1e-9)
            .unwrap()
            .key() as i32
    };
    assert_eq!(at(8.0) % 12, 2);
    assert!((at(7.0) - at(8.0)).abs() <= 2, "{} -> {}", at(7.0), at(8.0));
    // Root and fifth: fifths between the roots.
    let n = line(Style::RootFifth, &[], &chords, &[], &s);
    let k: Vec<u8> = played(&n).map(|x| x.key() % 12).collect();
    assert!(k.contains(&4) && k.contains(&9), "{k:?}");
}

#[test]
fn fills_run_into_the_next_part_and_slide_in() {
    let chords = [ch(0.0, 8.0, 4), ch(8.0, 16.0, 9)];
    let s = Settings {
        humanize: 0.0,
        fills: true,
        density: 0.5,
        keyswitches: true,
        ..Settings::default()
    };
    let n = line(Style::EighthsDrive, &[], &chords, &[8.0], &s);
    let fill: Vec<&Note> = played(&n)
        .filter(|x| x.start() >= 7.0 && x.start() < 8.0)
        .collect();
    assert_eq!(fill.len(), 4, "sixteenths over the last beat: {fill:?}");
    let target = played(&n).find(|x| (x.start() - 8.0).abs() < 1e-9).unwrap();
    assert_eq!(target.key() % 12, 9);
    assert!((fill[3].key() as i32 - target.key() as i32).abs() <= 2);
    assert!(n
        .iter()
        .any(|x| Some(x.key()) == arts::key(Art::Slide) && x.end() > 8.0));
    // Off: the pulse goes on.
    let n = line(
        Style::EighthsDrive,
        &[],
        &chords,
        &[8.0],
        &Settings { fills: false, ..s },
    );
    assert_eq!(
        played(&n)
            .filter(|x| x.start() >= 7.0 && x.start() < 8.0)
            .count(),
        2
    );
}

#[test]
fn the_same_seed_gives_the_same_line() {
    let chords = [ch(0.0, 8.0, 4), ch(8.0, 16.0, 0)];
    let s = Settings::default();
    for style in [Style::PostRock, Style::Walking] {
        let a = line(style, &[], &chords, &[8.0], &s);
        let b = line(style, &[], &chords, &[8.0], &s);
        assert_eq!(a, b);
        let c = line(style, &[], &chords, &[8.0], &Settings { seed: 9, ..s });
        assert_ne!(a, c, "{style:?}: a new seed, a new line");
    }
}

#[test]
fn chords_keys_and_tunings_are_read() {
    assert_eq!(parse_chord("Em"), Some((4, Quality::Minor)));
    assert_eq!(parse_chord("F#5"), Some((6, Quality::Power)));
    assert_eq!(parse_chord("C/G"), Some((7, Quality::Major)));
    assert_eq!(parse_chord("Bbmaj7"), Some((10, Quality::Major)));
    assert_eq!(parse_chord("Bdim"), Some((11, Quality::Dim)));
    assert_eq!(parse_chord("Dsus4"), Some((2, Quality::Major)));
    assert_eq!(parse_chord("verse"), None);
    let k = parse_key("D minor").unwrap();
    assert_eq!((k.tonic, k.scale.name), (2, "Minor"));
    assert_eq!(parse_key("F# phrygian").unwrap().tonic, 6);
    assert_eq!(parse_key("Em").unwrap().scale.name, "Minor");
    assert_eq!(parse_key("").map(|k| k.tonic), None);
    assert_eq!(Bass::parse("F#5"), Some(Bass::of(5)));
    assert_eq!(Bass::parse("b4"), Some(Bass::of(2)));
    assert_eq!(Bass::parse("E"), Some(Bass::of(0)));
    for i in 0..TUNINGS.len() {
        assert_eq!(Bass::of(i).index(), i);
    }
    for (i, n) in STYLES.iter().enumerate() {
        assert_eq!(Style::parse(n), Some(Style::of(i)));
    }
    // The key's chords: E minor's F# is diminished, G major.
    let e = Key::minor(4);
    assert_eq!(e.quality_on(6), Quality::Dim);
    assert_eq!(e.quality_on(7), Quality::Major);
    assert_eq!(e.quality_on(1), Quality::Power);
}

#[test]
fn midi_chords_give_their_roots() {
    let (r, q) = src::chord_root(&[4, 7, 11], 40);
    assert_eq!((r, q), (4, Quality::Minor));
    // An inversion: C major with E in the bass is still C.
    assert_eq!(src::chord_root(&[0, 4, 7], 52).0, 0);
    // A power chord.
    assert_eq!(src::chord_root(&[6, 1], 42), (6, Quality::Power));
}

// ------------------------------------------------------- the project

/// A temporary project folder, removed with the guard.
pub(crate) struct Tmp(pub PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("nirudaw-bf-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("media")).unwrap();
    Tmp(d)
}

/// A project at `BPM` with a GUITAR and a DRUMS audio track (the riff
/// in E from beat 1, a kick on every count and the and of 2 and 4), and
/// an empty instrument track BASS. Returns it and the truth: (kick
/// beats, the riff, its attacks in beats).
pub(crate) fn band(dir: &Path) -> (Project, Vec<f64>, Vec<Strum>, Vec<f64>) {
    let riff = test_riff(40);
    let beats = riff.iter().map(|x| x.beats).sum::<f64>() + 3.0;
    let (g, attacks) = guitar(&riff, 1.0, beats, 9);
    let mut kicks = Vec::new();
    let mut b = 1.0;
    while b < beats - 1.0 {
        kicks.push(b);
        if (b as i64) % 2 == 0 {
            kicks.push(b + 0.5);
        }
        b += 1.0;
    }
    let (d, kick_at) = drum_mix(&kicks, &[], beats);
    let mut time = crate::model::Time::default();
    time.tempo[0].bpm = BPM;
    let mut p = crate::tempofrom::tests::project_with(dir, &["GUITAR", "DRUMS"], &[g, d], time);
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "BASS".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let spb = RATE as f64 * 60.0 / BPM;
    (
        p,
        kick_at.iter().map(|a| *a as f64 / spb).collect(),
        riff,
        attacks.iter().map(|a| *a as f64 / spb).collect(),
    )
}

fn id(p: &Project, name: &str) -> u32 {
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

#[test]
fn a_band_project_gets_a_bass_on_the_kick_and_the_guitars_roots() {
    let t = tmp("band");
    let (p, kicks, riff, attacks) = band(&t.0);
    let (gtr, drums, bass) = (id(&p, "GUITAR"), id(&p, "DRUMS"), id(&p, "BASS"));
    // The sources the dialog offers, the best first.
    let r = src::rhythms(&p, bass);
    assert_eq!(r[0].0, Rhythm::AudioKick(drums, false), "{r:?}");
    let pi = src::pitches(&p, bass);
    assert_eq!(pi[0].0, Pitch::Guitar(gtr), "{pi:?}");
    assert_eq!(src::target_of(&p, None), Some(bass));
    let span = (0.0, riff.iter().map(|x| x.beats).sum::<f64>() + 1.0);
    let f = src::read(&t.0, &p, r[0].0, pi[0].0, &[span], 0.5, &mut |_| {}).unwrap();
    // Rhythm alignment: every kick heard, to the sample nearly.
    let spb = RATE as f64 * 60.0 / BPM;
    let errs: Vec<f64> = kicks
        .iter()
        .filter(|k| **k < span.1 - 0.05)
        .map(|k| {
            f.hits
                .iter()
                .map(|h| (h.beat - k).abs() * spb * 1000.0 / RATE as f64)
                .fold(f64::MAX, f64::min)
        })
        .collect();
    let worst = errs.iter().copied().fold(0.0, f64::max);
    assert!(worst < 3.0, "kick alignment {errs:?}");
    // The guitar's roots per chord: the stretch at each attack.
    let mut right = 0;
    for (st, a) in riff.iter().zip(&attacks) {
        if let Some(c) = f
            .chords
            .iter()
            .find(|c| a + 0.02 >= c.start && *a + 0.02 < c.end)
        {
            if c.root == st.root % 12 {
                right += 1;
            }
        }
    }
    let pct = 100.0 * right as f64 / riff.len() as f64;
    let s = Settings {
        style: Style::FollowKick,
        humanize: 0.0,
        strict: 1.0,
        fills: false,
        keyswitches: false,
        ..Settings::default()
    };
    let l = src::line(&p, &[span], pi[0].0, &f, &s, &[], None);
    let notes = &l.lines[0].1;
    // Every note on a kick (within 3 ms) and on the root playing then.
    let mut on_kick = 0;
    let mut on_root = 0;
    for n in played(notes) {
        if kicks.iter().any(|k| (n.start() - k).abs() * 500.0 < 3.0) {
            on_kick += 1;
        }
        let truth = riff
            .iter()
            .zip(&attacks)
            .rfind(|(_, a)| **a <= n.start() + 0.05)
            .map(|(s, _)| s.root % 12);
        if truth == Some(n.key() % 12) {
            on_root += 1;
        }
    }
    let total = played(notes).count();
    eprintln!(
        "BAND: roots per chord {pct:.1} %; line {total} notes, {on_kick} on a kick (3 ms), {on_root} on the right root ({:.1} %); kick alignment worst {worst:.2} ms; key {} ({})",
        100.0 * on_root as f64 / total.max(1) as f64,
        l.key.name(),
        l.key_from
    );
    assert!(pct >= 90.0, "roots {pct}");
    assert_eq!(on_kick, total);
    assert!(on_root as f64 >= 0.85 * total as f64);
    assert_eq!(l.key.tonic, 4, "E is the riff's home: {}", l.key.name());
    // APPLY: one Op (one undo step) that adds the clip and mutes none.
    let op = src::apply_op(&p, bass, &l);
    let Op::Batch { ops } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(ops.len(), 1);
    let mut q = p.clone();
    crate::ops::apply(&mut q, &op).unwrap();
    let c = &q.track(bass).unwrap().clips[0];
    assert_eq!(c.name, "BASS FOLLOW");
    assert_eq!(c.midi().unwrap().notes.len(), notes.len());
    // A second APPLY mutes the first line (kept) under the new one.
    let op2 = src::apply_op(&q, bass, &l);
    let Op::Batch { ops } = &op2 else { panic!() };
    assert_eq!(ops.len(), 2);
    assert!(matches!(&ops[0], Op::SetClip { clip } if clip.mute));
}

#[test]
fn the_key_and_a_chord_per_part() {
    let mut p = Project::new("k");
    p.parts = vec![
        crate::model::Part {
            id: 1,
            name: "VERSE".into(),
            start: 0.0,
            end: 8.0,
            hold: false,
            change: Default::default(),
            fade_ms: 0,
            color: 0,
        },
        crate::model::Part {
            id: 2,
            name: "CHORUS".into(),
            start: 8.0,
            end: 16.0,
            hold: false,
            change: Default::default(),
            fade_ms: 0,
            color: 0,
        },
    ];
    p.songs.push(crate::model::Song {
        id: 3,
        name: "S".into(),
        start: 0.0,
        end: 16.0,
        key: "B minor".into(),
        color: 0,
    });
    let key = src::song_key(&p, (0.0, 16.0)).unwrap();
    assert_eq!(key.tonic, 11);
    // AUTO: the tonic; the chorus picked G.
    let c = src::key_chords(&p, key, (0.0, 16.0), &[(2, Some(7))]);
    assert_eq!(
        c.iter().map(|x| (x.start, x.root)).collect::<Vec<_>>(),
        vec![(0.0, 11), (8.0, 7)]
    );
    // The lane's chords in the verse.
    p.lyrics.push(crate::model::LyricItem {
        id: 9,
        beat: 4.0,
        kind: crate::model::LyricKind::Chord,
        text: "D".into(),
        words: Vec::new(),
    });
    let c = src::key_chords(&p, key, (0.0, 16.0), &[(2, Some(7))]);
    assert_eq!(
        c.iter().map(|x| (x.start, x.root)).collect::<Vec<_>>(),
        vec![(0.0, 11), (4.0, 2), (8.0, 7)]
    );
    assert_eq!(src::ends(&p, (0.0, 16.0)), vec![8.0]);
    // A line from THE KEY: the chorus's notes are G.
    let f = Found::default();
    let s = Settings {
        style: Style::DoomHold,
        humanize: 0.0,
        fills: false,
        density: 0.0,
        bass: Bass::of(2),
        ..Settings::default()
    };
    let l = src::line(
        &p,
        &[(0.0, 16.0)],
        Pitch::Key,
        &f,
        &s,
        &[(2, Some(7))],
        None,
    );
    let k: Vec<u8> = played(&l.lines[0].1).map(|n| n.key()).collect();
    assert_eq!(k, vec![23, 26, 31], "B0, D1, G1 on a B bass");
    // The roots a key is heard from.
    let g = src::guess_key(&[
        ch(0.0, 8.0, 4),
        ch(8.0, 10.0, 7),
        ch(10.0, 12.0, 2),
        ch(12.0, 16.0, 4),
    ])
    .unwrap();
    assert_eq!(g.tonic, 4);
}

#[test]
fn a_drum_midi_track_and_a_chord_track() {
    let mut p = Project::new("m");
    for (name, kind) in [
        ("DRUMS", TrackKind::Instrument),
        ("KEYS", TrackKind::Instrument),
        ("BASS", TrackKind::Instrument),
    ] {
        crate::ops::apply(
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
    let (drums, keys, bass) = (id(&p, "DRUMS"), id(&p, "KEYS"), id(&p, "BASS"));
    p.track_mut(drums).unwrap().instrument = Some(crate::model::Slot {
        id: 99,
        plugin: "nirudrums".into(),
        state: String::new(),
        bypass: false,
    });
    let midi = |notes: Vec<Note>| Clip {
        id: 0,
        start: 0.0,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 8.0,
            takes: vec![MidiTake {
                notes,
                cc: Vec::new(),
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    };
    let kn: Vec<Note> = [0.0, 1.5, 2.0, 4.0, 5.5, 6.0]
        .iter()
        .flat_map(|b| [Note(*b, 0.25, 36, 100, 9), Note(*b + 0.5, 0.25, 42, 80, 9)])
        .collect();
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: drums,
            clip: midi(kn),
        },
    )
    .unwrap();
    let chords = vec![
        Note(0.0, 4.0, 52, 90, 0),
        Note(0.0, 4.0, 55, 90, 0),
        Note(0.0, 4.0, 59, 90, 0),
        Note(4.0, 4.0, 48, 90, 0),
        Note(4.0, 4.0, 52, 90, 0),
        Note(4.0, 4.0, 55, 90, 0),
    ];
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: keys,
            clip: midi(chords),
        },
    )
    .unwrap();
    let hits = src::midi_kicks(&p, drums, (0.0, 8.0));
    assert_eq!(
        hits.iter().map(|h| h.beat).collect::<Vec<_>>(),
        vec![0.0, 1.5, 2.0, 4.0, 5.5, 6.0]
    );
    let c = src::midi_chords(&p, keys, (0.0, 8.0));
    assert_eq!(
        c.iter()
            .map(|x| (x.start, x.end, x.root))
            .collect::<Vec<_>>(),
        vec![(0.0, 4.0, 4), (4.0, 8.0, 0)]
    );
    let r = src::rhythms(&p, bass);
    assert!(r.iter().any(|x| x.0 == Rhythm::MidiKick(drums)), "{r:?}");
    let f = src::read(
        Path::new("/nonexistent"),
        &p,
        Rhythm::MidiKick(drums),
        Pitch::MidiChords(keys),
        &[(0.0, 8.0)],
        0.5,
        &mut |_| {},
    )
    .unwrap();
    let s = Settings {
        style: Style::FollowKick,
        humanize: 0.0,
        fills: false,
        keyswitches: false,
        ..Settings::default()
    };
    let l = src::line(
        &p,
        &[(0.0, 8.0)],
        Pitch::MidiChords(keys),
        &f,
        &s,
        &[],
        None,
    );
    let k: Vec<(f64, u8)> = played(&l.lines[0].1)
        .map(|n| (n.start(), n.key()))
        .collect();
    assert_eq!(
        k,
        vec![
            (0.0, 28),
            (1.5, 28),
            (2.0, 28),
            (4.0, 36),
            (5.5, 36),
            (6.0, 36)
        ]
    );
}

#[test]
fn the_command_previews_and_applies() {
    let t = tmp("cli");
    let (p, ..) = band(&t.0);
    crate::project::save(&t.0, &p).unwrap();
    let dir = t.0.to_string_lossy().to_string();
    let args = |extra: &[&str]| -> Vec<String> {
        let mut v = vec![
            dir.clone(),
            "--rhythm".into(),
            "DRUMS".into(),
            "--pitch".into(),
            "GUITAR".into(),
            "--style".into(),
            "doom".into(),
        ];
        v.extend(extra.iter().map(|s| s.to_string()));
        v
    };
    let out = cli::run_text(&args(&["--tuning", "B5"]), false).unwrap();
    assert!(out.contains("DOOM HOLD on BASS (B, 5 STRINGS)"), "{out}");
    assert!(out.contains("a preview"), "{out}");
    assert!(out.contains("key: E minor"), "{out}");
    let before = crate::project::load(&t.0, false).unwrap();
    assert!(before.track(id(&before, "BASS")).unwrap().clips.is_empty());
    let out = cli::run_text(&args(&["--apply", "--list"]), false).unwrap();
    assert!(out.contains("the line is on the track"), "{out}");
    let after = crate::project::load(&t.0, false).unwrap();
    let c = &after.track(id(&after, "BASS")).unwrap().clips;
    assert_eq!(c.len(), 1);
    assert!(c[0].midi().unwrap().notes.iter().all(|n| n.key() >= 28));
    let e = cli::run_text(&[dir.clone(), "--pitch".into(), "key".into()], false).unwrap_err();
    assert!(e.contains("--style"), "{e}");
    let e = cli::run_text(&args(&["--to", "GUITAR"]), false).unwrap_err();
    assert!(e.contains("instrument track"), "{e}");
}
