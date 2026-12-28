//! Tests of the instrument: tuning and the strings of each tuning, the
//! voices, every articulation without clicks, the same samples at any
//! block size, determinism, no allocation while playing, silence after
//! the tails, levels, the presets, the editor and the cost.
use crate::analysis::*;
use crate::engine::{Engine, Settings, Strings};
use crate::params::*;
use crate::perform::*;
use crate::play::Bassist;
use crate::voices::VOICES;
use niruaudio::plugin::{Note, NoteKind};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering as O};

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static COUNT: Cell<bool> = const { Cell::new(false) };
}
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if COUNT.with(|c| c.get()) {
            ALLOCS.fetch_add(1, O::Relaxed);
        }
        std::alloc::System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        if COUNT.with(|c| c.get()) {
            ALLOCS.fetch_add(1, O::Relaxed);
        }
        std::alloc::System.dealloc(p, l)
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

/// Tests share the cores; the cost test runs alone.
static CORES: std::sync::RwLock<()> = std::sync::RwLock::new(());
fn shared_cores() -> std::sync::RwLockReadGuard<'static, ()> {
    CORES.read().unwrap_or_else(|e| e.into_inner())
}
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

const SR: f32 = 48000.0;

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn values(pairs: &[(usize, f32)]) -> Vec<f32> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    for &(i, x) in pairs {
        v[i] = x;
    }
    v
}

fn voice_values(voice: usize, tuning: Tuning, strings: usize) -> Vec<f32> {
    values(&[
        (VOICE, voice as f32),
        (TUNING, tuning.index() as f32),
        (STRINGS, if strings == 5 { 1.0 } else { 0.0 }),
    ])
}

/// Render string events (at sample positions) through the strings alone.
fn render_events(v: &[f32], evs: &[(usize, StringEvent)], len: usize) -> Vec<f32> {
    let mut st = Strings::new(SR);
    st.set(Settings::from_values(v));
    st.reset();
    let mut out = vec![0.0; len];
    let mut pos = 0;
    for &(at, e) in evs {
        let at = at.min(len);
        st.render(&mut out[pos..at]);
        pos = at;
        st.apply(e);
    }
    st.render(&mut out[pos..]);
    out
}

fn on(at: usize, key: u8, velocity: f32) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

/// Render MIDI through the engine and the built-in performer in blocks.
fn render_midi(v: &[f32], notes: &[(usize, NoteKind)], len: usize, block: usize) -> Vec<f32> {
    let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
    render_with(&mut e, v, notes, len, block)
}

fn render_with(
    e: &mut Engine,
    v: &[f32],
    notes: &[(usize, NoteKind)],
    len: usize,
    block: usize,
) -> Vec<f32> {
    let mut out = vec![0.0; len];
    let mut r = vec![0.0; block];
    let mut buf: Vec<Note> = Vec::with_capacity(64);
    let mut pos = 0;
    while pos < len {
        let n = block.min(len - pos);
        buf.clear();
        for &(at, kind) in notes {
            if at >= pos && at < pos + n {
                buf.push(Note {
                    offset: (at - pos) as u32,
                    kind,
                    channel: 0,
                });
            }
        }
        e.process(v, &buf, &mut out[pos..pos + n], &mut r[..n]);
        pos += n;
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// The largest step between two samples in `x[a..b]`, next to the
/// signal's peak around it: a click is a step near the peak itself.
fn worst_step(x: &[f32], a: usize, b: usize) -> f32 {
    let w = &x[a.saturating_sub(4800)..(b + 4800).min(x.len())];
    let pk = peak(w).max(1e-9);
    let s = x[a.max(1)..b.min(x.len())]
        .windows(2)
        .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
    s / pk
}

/// Energy above 6 kHz in the 4 ms after `at`, over the 20 ms before, in
/// dB (a click is a burst of highs where none were).
fn hf_jump(x: &[f32], at: usize) -> f32 {
    let mut hp = [niruaudio::dsp::Biquad::default(); 2];
    hp[0].design(niruaudio::dsp::Shape::HighPass, SR, 6000.0, 0.54, 0.0);
    hp[1].design(niruaudio::dsp::Shape::HighPass, SR, 6000.0, 1.31, 0.0);
    let y: Vec<f32> = x
        .iter()
        .map(|v| {
            let u = hp[0].tick(*v);
            hp[1].tick(u)
        })
        .collect();
    let before = rms(&y[at - secs(0.02)..at]);
    let after = rms(&y[at..at + secs(0.004)]);
    db(after) - db(before.max(peak(x) * 1e-5))
}

/// The peak of the highs above 6 kHz in the 4 ms after `at`, against
/// the signal's peak, in dB (under -45 dB nothing is heard as a click).
fn hf_level(x: &[f32], at: usize) -> f32 {
    let mut hp = [niruaudio::dsp::Biquad::default(); 2];
    hp[0].design(niruaudio::dsp::Shape::HighPass, SR, 6000.0, 0.54, 0.0);
    hp[1].design(niruaudio::dsp::Shape::HighPass, SR, 6000.0, 1.31, 0.0);
    let y: Vec<f32> = x[at - secs(0.02)..at + secs(0.004)]
        .iter()
        .map(|v| {
            let u = hp[0].tick(*v);
            hp[1].tick(u)
        })
        .collect();
    db(peak(&y[secs(0.02)..])) - db(peak(x))
}

// ------------------------------------------------------------ tuning

#[test]
fn every_string_of_every_tuning_is_in_tune() {
    let _c = shared_cores();
    for t in Tuning::ALL {
        for n in [4usize, 5] {
            let v = voice_values(0, t, n);
            let l = Layout::new(t, n);
            for s in 0..n {
                let x = render_events(
                    &v,
                    &[(
                        0,
                        StringEvent::Pluck {
                            string: s as u8,
                            semitone: 0,
                            velocity: 0.15,
                            position: 0.2,
                            style: Style::Finger,
                            palm_mute: 0.0,
                        },
                    )],
                    secs(2.0),
                );
                let f = 440.0 * 2f64.powf((l.open_key(s) as f64 - 69.0) / 12.0);
                let p = partials(&x, SR, f, 30, secs(0.2), secs(1.5));
                // The first partial. Where it is too weak to find (F#0 under
                // a pickup, like a real one), the lowest partial found, which
                // the stiffness may make sharp by up to B = 3e-4.
                let &(k, fk, _) = p.found.first().expect("partials");
                let cents = 1200.0 * (fk / k as f64 / f).log2();
                let kk = (k * k) as f64;
                let stretch = 1200.0 * ((1.0 + kk * 3e-4) / 1.0003f64).sqrt().log2();
                let (lo, hi) = if k == 1 {
                    (-2.5, 2.5)
                } else {
                    (-2.5, 2.5 + stretch)
                };
                assert!(
                    cents > lo && cents < hi,
                    "{:?} {n} string {s}: partial {k} {cents:.2} cents ({fk:.3} Hz for {f:.3}) {:?}",
                    t,
                    &p.found[..p.found.len().min(4)]
                );
            }
        }
    }
}

#[test]
fn lower_tunings_are_stiffer_slacker_and_clank_more() {
    let _c = shared_cores();
    // The lowest string of each tuning, open, measured.
    let mut b = Vec::new();
    let mut sag = Vec::new();
    let mut clank = Vec::new();
    for t in Tuning::ALL {
        let v = voice_values(1, t, 4);
        let l = Layout::new(t, 4);
        let f = 440.0 * 2f64.powf((l.open_key(0) as f64 - 69.0) / 12.0);
        let pluck = |vel: f32| {
            let mut st = Strings::new(SR);
            st.set(Settings::from_values(&v));
            st.apply(StringEvent::Pluck {
                string: 0,
                semitone: 0,
                velocity: vel,
                position: 0.12,
                style: Style::Pick,
                palm_mute: 0.0,
            });
            let mut x = vec![0.0; secs(2.5)];
            st.render(&mut x);
            let i = st.current[0].unwrap();
            let v = &st.voices[i];
            (x, v.cut_energy / (v.amp * v.amp))
        };
        let (soft, soft_cut) = pluck(0.15);
        let p = partials(&soft, SR, f, 30, secs(0.2), secs(1.5));
        b.push(p.b);
        let (hard, hard_cut) = pluck(1.0);
        assert!(soft_cut < 1e-6, "{t:?}: a soft pluck clanks {soft_cut}");
        clank.push(hard_cut);
        // Pitch sag: the second partial early against late (tension
        // modulation pulls a hard-hit slack string sharp first).
        let p2 = |a: f32, len: f32| {
            // The strongest bin within 3 % of the second partial.
            let n = 1 << 18;
            let p = power_spectrum(&hard, secs(a), secs(len), n);
            let bin = SR as f64 / n as f64;
            let (lo, hi) = (
                (2.0 * f * 0.97 / bin) as usize,
                (2.0 * f * 1.03 / bin) as usize,
            );
            let k = (lo..hi).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap();
            let (a, b, c) = (p[k - 1].ln(), p[k].ln(), p[k + 1].ln());
            (k as f64 + 0.5 * (a - c) as f64 / (a - 2.0 * b + c) as f64) * bin
        };
        sag.push(1200.0 * (p2(0.02, 0.3) / p2(1.4, 1.0)).log2());
    }
    eprintln!("B {b:?}, sag cents {sag:?}, clank {clank:?}");
    assert!(b[0] < b[1] && b[1] < b[2], "B {b:?}");
    assert!(
        sag[2] > sag[1] && sag[1] > sag[0] && sag[0] > 0.3,
        "sag {sag:?}"
    );
    assert!(sag[2] > 2.0 && sag[0] < 8.0, "sag {sag:?}");
    assert!(
        clank[2] > clank[1] * 1.5 && clank[1] > clank[0] * 1.5,
        "clank {clank:?}"
    );
}

// ------------------------------------------------------------ voices

#[test]
fn every_voice_tuning_and_string_count_sounds_at_a_similar_level() {
    let _c = shared_cores();
    let mut levels = Vec::new();
    let mut centroids = Vec::new();
    for voice in 0..VOICES.len() {
        for t in Tuning::ALL {
            for n in [4usize, 5] {
                let v = voice_values(voice, t, n);
                let l = Layout::new(t, n);
                // An open low string and a fifth up on the next string.
                let k = l.open_key(0);
                let x = render_midi(
                    &v,
                    &[
                        on(0, k, 0.8),
                        off(secs(0.9), k),
                        on(secs(1.0), k + 7, 0.8),
                        off(secs(1.9), k + 7),
                    ],
                    secs(2.5),
                    256,
                );
                let pk = peak(&x);
                eprintln!("peak {} {t:?} {n}: {pk:.3}", VOICES[voice].name);
                assert!(pk < 0.9, "{} {t:?} {n}: peak {pk}", VOICES[voice].name);
                assert!(x.iter().all(|s| s.is_finite()));
                let mean = x.iter().sum::<f32>() / x.len() as f32;
                assert!(mean.abs() < 1e-3 * rms(&x).max(1e-6) + 1e-6, "DC {mean}");
                levels.push((voice, db(rms(&x[..secs(1.9)]))));
                if t == Tuning::E && n == 4 {
                    centroids.push(centroid(&x, SR, 0, secs(0.3)));
                }
            }
        }
    }
    let all: Vec<f32> = levels.iter().map(|l| l.1).collect();
    let (lo, hi) = (
        all.iter().cloned().fold(f32::MAX, f32::min),
        all.iter().cloned().fold(f32::MIN, f32::max),
    );
    eprintln!("levels {lo:.1} .. {hi:.1} dB, centroids {centroids:?}");
    assert!(hi - lo < 9.0, "levels {levels:?}");
    assert!(lo > -34.0 && hi < -8.0, "levels {lo} {hi}");
    // Flats darkest, the Rickenbacker pick brightest, picks brighter
    // than fingers.
    let c = &centroids;
    assert!(c[5] < c[0] && c[0] < c[1] && c[2] < c[3], "{c:?}");
    assert!(c[3] > c[0] * 1.3, "{c:?}");
}

// ------------------------------------------------------------ the engine

fn riff(l: Layout) -> Vec<(usize, NoteKind)> {
    // A doom riff with legato, a slide pedal, bends and an octave.
    let k = l.open_key(0);
    let q = secs(0.25);
    let mut n = vec![
        on(0, k, 0.9),
        on(q - 10, k + 1, 0.7),
        off(q, k),
        off(2 * q, k + 1),
        on(2 * q, k + 12, 0.8),
        (2 * q + 100, NoteKind::Bend(0.5)),
        (3 * q, NoteKind::Bend(0.0)),
        off(3 * q, k + 12),
        (3 * q + 1, NoteKind::Cc(65, 1.0)),
        on(3 * q + 2, k + 3, 0.6),
        on(4 * q, k + 5, 0.6),
        off(4 * q + 5, k + 3),
        off(5 * q, k + 5),
        (5 * q, NoteKind::Cc(65, 0.0)),
        on(5 * q + 7, k + 7, 1.0),
        on(5 * q + 9, k + 10, 1.0),
        off(7 * q, k + 7),
        off(7 * q, k + 10),
    ];
    n.sort_by_key(|e| e.0);
    n
}

#[test]
fn any_block_size_renders_the_same_samples() {
    let _c = shared_cores();
    for (voice, t) in [(0, Tuning::FSharp), (6, Tuning::E), (3, Tuning::B)] {
        let v = values(&[
            (VOICE, voice as f32),
            (TUNING, t.index() as f32),
            (LOW_END, 50.0),
            (LOW_CUT, 30.0),
            (HUMANIZE, 60.0),
        ]);
        let notes = riff(Layout::new(t, 4));
        let len = secs(2.5);
        let a = render_midi(&v, &notes, len, 512);
        assert!(rms(&a) > 1e-3);
        for block in [1usize, 7, 64, 333, 4096] {
            let b = render_midi(&v, &notes, len, block);
            let same = a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits());
            assert!(same, "voice {voice}: block {block} differs");
        }
    }
}

#[test]
fn renders_repeat_after_a_reset() {
    let _c = shared_cores();
    let v = values(&[(HUMANIZE, 100.0), (NOISE, 100.0)]);
    let notes = riff(Layout::default());
    let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
    let a = render_with(&mut e, &v, &notes, secs(2.0), 128);
    e.reset();
    let b = render_with(&mut e, &v, &notes, secs(2.0), 128);
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    let c = render_midi(&v, &notes, secs(2.0), 128);
    assert!(a.iter().zip(&c).all(|(x, y)| x.to_bits() == y.to_bits()));
}

#[test]
fn playing_does_not_allocate() {
    let _c = shared_cores();
    let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
    for (voice, t, n) in [
        (0usize, Tuning::FSharp, 5usize),
        (6, Tuning::E, 4),
        (3, Tuning::B, 5),
    ] {
        let mut v = voice_values(voice, t, n);
        v[LOW_END] = 60.0;
        v[LOW_CUT] = 40.0;
        let notes = riff(Layout::new(t, n));
        let mut l = vec![0.0; 256];
        let mut r = vec![0.0; 256];
        let mut buf: Vec<Note> = Vec::with_capacity(64);
        for b in 0..(secs(2.0) / 256) {
            buf.clear();
            for &(at, kind) in &notes {
                if at / 256 == b {
                    buf.push(Note {
                        offset: (at % 256) as u32,
                        kind,
                        channel: 0,
                    });
                }
            }
            ALLOCS.store(0, O::Relaxed);
            COUNT.with(|c| c.set(true));
            e.process(&v, &buf, &mut l, &mut r);
            COUNT.with(|c| c.set(false));
            assert_eq!(ALLOCS.load(O::Relaxed), 0, "voice {voice} block {b}");
        }
    }
}

#[test]
fn the_tails_end_in_true_silence() {
    let _c = shared_cores();
    for voice in 0..VOICES.len() {
        let v = values(&[(VOICE, voice as f32), (LOW_END, 40.0)]);
        let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
        let x = render_with(
            &mut e,
            &v,
            &[on(0, 28, 1.0), off(secs(0.5), 28)],
            secs(4.0),
            256,
        );
        assert!(!e.busy(), "{} still busy", VOICES[voice].name);
        let tail = &x[secs(3.5)..];
        assert!(peak(tail) < 1e-6, "{}: {}", VOICES[voice].name, peak(tail));
        // A release damps the note within a few tenths of a second.
        let before = rms(&x[secs(0.4)..secs(0.5)]);
        let after = rms(&x[secs(0.8)..secs(0.9)]);
        assert!(
            db(after) - db(before) < -35.0,
            "{} {before} {after}",
            VOICES[voice].name
        );
    }
}

// ------------------------------------------------------------ articulations

fn pluck(s: u8, fret: u8, vel: f32) -> StringEvent {
    StringEvent::Pluck {
        string: s,
        semitone: fret,
        velocity: vel,
        position: 0.15,
        style: Style::Finger,
        palm_mute: 0.0,
    }
}

/// Every articulation, on every voice: no step at its start and no burst
/// of highs from nothing.
#[test]
fn no_clicks_at_starts_legato_slides_releases_and_mutes() {
    let _c = shared_cores();
    let t = secs(0.5);
    type Case = (&'static str, Vec<(usize, StringEvent)>, f32, f32);
    let cases: Vec<Case> = vec![
        ("pluck", vec![(t, pluck(0, 0, 1.0))], 0.35, 99.0),
        (
            "pick",
            vec![(
                t,
                StringEvent::Pluck {
                    string: 1,
                    semitone: 3,
                    velocity: 1.0,
                    position: 0.08,
                    style: Style::Pick,
                    palm_mute: 0.0,
                },
            )],
            0.45,
            99.0,
        ),
        (
            "re-pluck",
            vec![(0, pluck(0, 0, 1.0)), (t, pluck(0, 5, 0.6))],
            0.35,
            99.0,
        ),
        (
            "hammer",
            vec![
                (0, pluck(0, 3, 0.8)),
                (
                    t,
                    StringEvent::Legato {
                        string: 0,
                        to_semitone: 5,
                        kind: LegatoKind::Hammer,
                    },
                ),
            ],
            0.12,
            18.0,
        ),
        (
            "pull",
            vec![
                (0, pluck(1, 5, 0.8)),
                (
                    t,
                    StringEvent::Legato {
                        string: 1,
                        to_semitone: 3,
                        kind: LegatoKind::Pull,
                    },
                ),
            ],
            0.12,
            18.0,
        ),
        (
            "slide",
            vec![
                (0, pluck(1, 2, 0.8)),
                (
                    t,
                    StringEvent::Legato {
                        string: 1,
                        to_semitone: 9,
                        kind: LegatoKind::Slide { ms: 120.0 },
                    },
                ),
            ],
            0.1,
            12.0,
        ),
        (
            "slide out",
            vec![
                (0, pluck(2, 7, 0.8)),
                (
                    t,
                    StringEvent::SlideOut {
                        string: 2,
                        ms: 200.0,
                    },
                ),
            ],
            0.1,
            12.0,
        ),
        (
            "release",
            vec![
                (0, pluck(0, 5, 0.8)),
                (t, StringEvent::Release { string: 0 }),
            ],
            0.1,
            12.0,
        ),
        (
            "mute",
            vec![
                (0, pluck(0, 0, 0.8)),
                (
                    t,
                    StringEvent::Mute {
                        string: 0,
                        ms: 30.0,
                    },
                ),
            ],
            0.1,
            6.0,
        ),
        (
            "dead",
            vec![(
                t,
                StringEvent::Dead {
                    string: 1,
                    velocity: 0.9,
                },
            )],
            0.4,
            99.0,
        ),
        (
            "harmonic",
            vec![(
                t,
                StringEvent::Harmonic {
                    string: 1,
                    node: 2,
                    velocity: 0.8,
                },
            )],
            0.35,
            99.0,
        ),
    ];
    for voice in 0..VOICES.len() {
        let v = values(&[(VOICE, voice as f32), (NOISE, 0.0)]);
        for (name, evs, max_step, max_hf) in &cases {
            let x = render_events(&v, evs, secs(1.2));
            let step = worst_step(&x, t, t + secs(0.05));
            // A ringing bright note has steep samples of its own: a click
            // is a step past those too.
            let before = worst_step(&x, t - secs(0.05), t);
            assert!(
                step < *max_step || step < 1.5 * before,
                "{} {name}: step {step:.3} of the peak ({before:.3} before)",
                VOICES[voice].name
            );
            if *max_hf < 90.0 {
                let j = hf_jump(&x, t);
                // Highs from nothing, and loud enough to hear.
                let hf_level = hf_level(&x, t);
                assert!(
                    j < *max_hf || hf_level < -45.0,
                    "{} {name}: {j:.1} dB of highs, at {hf_level:.1} dB",
                    VOICES[voice].name
                );
            }
        }
    }
}

#[test]
fn bends_and_a_change_of_bass_do_not_click() {
    let _c = shared_cores();
    // A bend up a whole tone and back on a ringing note.
    let v = values(&[]);
    let mut st = Strings::new(SR);
    st.set(Settings::from_values(&v));
    let mut x = vec![0.0; secs(1.5)];
    st.apply(pluck(1, 5, 0.8));
    st.render(&mut x[..secs(0.4)]);
    st.bend(1, 2.0);
    st.render(&mut x[secs(0.4)..secs(0.8)]);
    st.bend(1, 0.0);
    st.render(&mut x[secs(0.8)..]);
    for at in [secs(0.4), secs(0.8)] {
        assert!(worst_step(&x, at, at + secs(0.05)) < 0.1);
        assert!(
            hf_jump(&x, at) < 6.0 || hf_level(&x, at) < -45.0,
            "{}",
            hf_jump(&x, at)
        );
    }
    // Another voice, tuning or string count while a note rings: it fades.
    for (p, val) in [(VOICE, 3.0), (TUNING, 2.0), (STRINGS, 1.0), (WOUND, 2.0)] {
        let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
        let a = values(&[]);
        let mut b = a.clone();
        b[p] = val;
        let mut x = render_with(&mut e, &a, &[on(0, 40, 0.9)], secs(0.5), 256);
        x.extend(render_with(&mut e, &b, &[], secs(0.5), 256));
        let at = secs(0.5);
        let (st, hf) = (worst_step(&x, at, at + secs(0.05)), hf_jump(&x, at));
        let lvl = hf_level(&x, at);
        assert!(
            st < 0.1 && (hf < 6.0 || lvl < -45.0),
            "param {p}: step {st}, highs {hf} dB at {lvl} dB"
        );
    }
}

/// The pitch over time (Hz), from zero crossings of the low-passed signal.
fn pitch_track(x: &[f32], a: usize, b: usize, f_guess: f32) -> Vec<f32> {
    let mut lp = [niruaudio::dsp::Biquad::default(); 2];
    lp[0].design(niruaudio::dsp::Shape::LowPass, SR, f_guess * 1.4, 0.7, 0.0);
    lp[1].design(niruaudio::dsp::Shape::LowPass, SR, f_guess * 1.4, 0.7, 0.0);
    let y: Vec<f32> = x[..b]
        .iter()
        .map(|v| {
            let u = lp[0].tick(*v);
            lp[1].tick(u)
        })
        .collect();
    let mut cross = Vec::new();
    for i in a.max(1)..b {
        if y[i - 1] < 0.0 && y[i] >= 0.0 {
            cross.push(i as f32 - y[i] / (y[i] - y[i - 1]));
        }
    }
    cross.windows(2).map(|w| SR / (w[1] - w[0])).collect()
}

#[test]
fn fretted_slides_step_through_the_frets_fretless_glides() {
    let _c = shared_cores();
    // Slide on the A string from fret 0 to 12 over 600 ms; the
    // fundamental's zero crossings show the steps.
    let slide = |voice: usize| {
        let v = values(&[(VOICE, voice as f32), (NOISE, 0.0)]);
        let x = render_events(
            &v,
            &[
                (
                    0,
                    StringEvent::Pluck {
                        string: 2,
                        semitone: 0,
                        velocity: 0.9,
                        position: 0.2,
                        style: Style::Finger,
                        palm_mute: 0.0,
                    },
                ),
                (
                    secs(0.3),
                    StringEvent::Legato {
                        string: 2,
                        to_semitone: 7,
                        kind: LegatoKind::Slide { ms: 900.0 },
                    },
                ),
            ],
            secs(1.2),
        );
        pitch_track(&x, secs(0.35), secs(1.15), 110.0)
    };
    // Fretted (P-Bass flatwound: the fundamental is clear): how much of
    // the time the pitch is within 15 cents of a fret.
    let on_fret = |track: &[f32]| {
        let f0 = 73.416f32;
        let near = track
            .iter()
            .filter(|f| {
                let st = 12.0 * (*f / f0).log2();
                (st - st.round()).abs() < 0.15
            })
            .count();
        near as f32 / track.len() as f32
    };
    let fretted = on_fret(&slide(5));
    let fretless = on_fret(&slide(6));
    eprintln!("time on a fret: fretted {fretted:.2}, fretless {fretless:.2}");
    assert!(fretted > 0.42, "{fretted}");
    assert!(fretless < fretted * 0.7, "{fretless}");
}

#[test]
fn harmonics_dead_notes_and_palm_mute() {
    let _c = shared_cores();
    let v = values(&[]);
    // The 12th fret harmonic on the A string: A2, no A1.
    let x = render_events(
        &v,
        &[(
            0,
            StringEvent::Harmonic {
                string: 1,
                node: 2,
                velocity: 0.8,
            },
        )],
        secs(1.5),
    );
    let p = partials(&x, SR, 110.0, 10, secs(0.1), secs(1.0));
    assert!(
        (p.f0 * (1.0 + p.b).sqrt() - 110.0).abs() < 0.5,
        "{:?}",
        p.found
    );
    let fund = track_db(&x, SR, 55.0);
    let harm = track_db(&x, SR, 110.0);
    assert!(harm[30] - fund[30] > 25.0, "{} {}", harm[30], fund[30]);
    // A dead note: a thud, gone in a tenth of a second.
    let x = render_events(
        &v,
        &[(
            0,
            StringEvent::Dead {
                string: 1,
                velocity: 0.9,
            },
        )],
        secs(0.6),
    );
    let e = frames_db(&x, SR);
    let top = e.iter().cloned().fold(f32::MIN, f32::max);
    assert!(e[15] < top - 30.0, "{top} {}", e[15]);
    // Palm mute: short and dark.
    let open = render_events(&v, &[(0, pluck(0, 0, 0.9))], secs(1.5));
    let muted = render_events(
        &v,
        &[(
            0,
            StringEvent::Pluck {
                string: 0,
                semitone: 0,
                velocity: 0.9,
                position: 0.15,
                style: Style::Finger,
                palm_mute: 1.0,
            },
        )],
        secs(1.5),
    );
    let fall = |x: &[f32]| db(rms(&x[secs(0.6)..secs(0.7)])) - db(rms(&x[..secs(0.1)]));
    assert!(
        fall(&muted) < fall(&open) - 15.0,
        "{} {}",
        fall(&muted),
        fall(&open)
    );
    assert!(centroid(&muted, SR, 0, secs(0.2)) < centroid(&open, SR, 0, secs(0.2)));
}

#[test]
fn the_fretless_has_its_mwah() {
    let _c = shared_cores();
    // The fretless note's brightness sweeps down as it decays, more than
    // the same note on the Jazz Bass (the same pickups, with frets).
    let sweep = |voice: usize| {
        let v = values(&[(VOICE, voice as f32)]);
        let x = render_events(&v, &[(0, pluck(1, 5, 0.9))], secs(1.5));
        // The mids (500 Hz to 1.6 kHz) next to the whole, early and late.
        let mids = |a: f32| {
            let b = bands_db(&x, SR, secs(a), secs(0.1));
            let c = third_octaves();
            let e: f32 = (0..c.len())
                .filter(|&i| c[i] > 500.0 && c[i] < 1600.0)
                .map(|i| 10f32.powf(b[i] / 10.0))
                .sum();
            10.0 * e.log10()
        };
        mids(0.03) - mids(0.8)
    };
    let (fretless, jazz) = (sweep(6), sweep(4));
    eprintln!("the mids fall: fretless {fretless:.1} dB, jazz {jazz:.1} dB");
    assert!(fretless > jazz + 3.0, "{fretless} {jazz}");
}

#[test]
fn noises_follow_the_noise_knob() {
    let _c = shared_cores();
    let evs = [
        (0, pluck(0, 5, 0.8)),
        (secs(0.3), StringEvent::Release { string: 0 }),
        (
            secs(0.5),
            StringEvent::Noise {
                kind: NoiseKind::FretSqueak,
            },
        ),
        (
            secs(0.8),
            StringEvent::Noise {
                kind: NoiseKind::HandMute,
            },
        ),
        (
            secs(0.9),
            StringEvent::Noise {
                kind: NoiseKind::StringRelease,
            },
        ),
    ];
    let quiet = render_events(&values(&[(NOISE, 0.0)]), &evs, secs(1.2));
    let loud = render_events(&values(&[(NOISE, 100.0)]), &evs, secs(1.2));
    let after = |x: &[f32]| rms(&x[secs(0.5)..secs(1.1)]);
    assert!(db(after(&loud)) - db(after(&quiet)) > 15.0);
    // Noises sit under the notes.
    assert!(peak(&loud[secs(0.5)..]) < peak(&loud[..secs(0.3)]) * 0.7);
}

// ------------------------------------------------------------ the plugin

#[test]
fn presets_parse_and_name_every_voice() {
    use niruaudio::preset::parse_preset;
    let mut names = std::collections::BTreeSet::new();
    for text in crate::FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        // Every preset names its voice (or is the Init).
        assert!(p.name == "Init" || text.contains("voice = "), "{}", p.name);
        assert!(names.insert(p.name.clone()), "{}", p.name);
    }
    assert_eq!(names.len(), crate::FACTORY.len());
    for v in VOICES {
        assert!(names.contains(v.name), "{}", v.name);
    }
}

#[test]
fn the_editor_holds_every_control() {
    use niruaudio::gui::Widget;
    let spec = crate::editor_spec();
    let mut seen = std::collections::BTreeSet::new();
    for w in &spec.widgets {
        let (r, p) = match w {
            Widget::Knob {
                param, x, y, size, ..
            } => (
                niruaudio::gui::canvas::R::new(x - size / 2.0, y - size / 2.0, *size, *size),
                Some(*param),
            ),
            Widget::Switch { param, rect, .. } => (*rect, Some(*param)),
            Widget::Group { rect, .. } | Widget::Display { rect, .. } | Widget::Vu { rect, .. } => {
                (*rect, None)
            }
            _ => continue,
        };
        assert!(
            r.x >= 0.0 && r.right() <= crate::WIDTH_PX && r.bottom() <= crate::HEIGHT_PX,
            "{w:?}"
        );
        if let Some(p) = p {
            seen.insert(p);
        }
    }
    assert_eq!(seen.len(), crate::params::COUNT, "{seen:?}");
}

// ------------------------------------------------------------ cost

fn thread_cpu_ns() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse().ok()
}

#[test]
fn cost_is_within_the_suites_budget() {
    let _alone = CORES.write().unwrap_or_else(|e| e.into_inner());
    let len = if RELEASE_BUILD { 4.0 } else { 0.5 };
    // Five strings ringing at once, re-plucked every 100 ms (each with
    // a fading voice), LOW END and Low Cut on.
    let v = values(&[
        (STRINGS, 1.0),
        (LOW_END, 60.0),
        (LOW_CUT, 30.0),
        (VOICE, 3.0),
    ]);
    let l = Layout::new(Tuning::E, 5);
    let mut notes = Vec::new();
    let mut t = 0;
    while t < secs(len + 1.0) {
        for s in 0..5 {
            notes.push(on(t + s * 7, l.open_key(s) + 2, 0.9));
        }
        t += secs(0.1);
    }
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu_ns());
        render_with(&mut e, &v, &notes, secs(len), 128);
        let used = match (cpu, thread_cpu_ns()) {
            (Some(a), Some(b)) if b > a => (b - a) as f64 * 1e-9,
            _ => wall.elapsed().as_secs_f64(),
        };
        best = best.min(used / len as f64 * 100.0);
    }
    eprintln!("NIRUBASS: five strings re-plucked, LOW END on: {best:.2} % of a core at 48 kHz");
    if RELEASE_BUILD {
        assert!(best < 8.0, "{best}");
    }
}

#[test]
fn nirudaw_reads_the_same_settings_as_the_plugin_plays() {
    use crate::play::{setup, LowNotes};
    let v = values(&[
        (TUNING, 2.0),
        (STRINGS, 1.0),
        (VOICE, 3.0),
        (POSITION, 80.0),
        (BEND, 5.0),
        (LEGATO, 0.0),
        (DEAD_BELOW, 20.0),
        (LOW_NOTES, 1.0),
    ]);
    let (cfg, rules) = setup(&PARAMS, &v);
    let mine = Settings::from_values(&v).play_config(48000.0);
    assert_eq!(cfg, mine);
    assert_eq!(cfg.layout, Layout::new(Tuning::FSharp, 5));
    assert_eq!(cfg.style, Style::Pick);
    assert_eq!(cfg.bend_range, 12.0);
    assert!(!rules.legato && !cfg.legato);
    assert_eq!((rules.dead_below, rules.low_notes), (20, LowNotes::Skip));
    // The defaults: legato on, dead notes under 8, low notes an octave up.
    let (d, r) = setup(&PARAMS, &values(&[]));
    assert!(d.legato && r.legato);
    assert_eq!((r.dead_below, r.low_notes), (8, LowNotes::OctaveUp));
}

#[test]
fn the_low_notes_and_dead_below_controls_reach_the_bassist() {
    let _c = shared_cores();
    // E1 is the lowest note in E standard: D1 is under it.
    let notes = [on(0, 26, 0.8), off(secs(0.5), 26)];
    let up = render_midi(&values(&[(HUMANIZE, 0.0)]), &notes, secs(0.6), 256);
    let skip = render_midi(
        &values(&[(HUMANIZE, 0.0), (LOW_NOTES, 1.0)]),
        &notes,
        secs(0.6),
        256,
    );
    assert!(
        rms(&up) > 1e-3 && rms(&skip) < 1e-7,
        "{} {}",
        rms(&up),
        rms(&skip)
    );
    // Velocity 15 of 127 is a dead note under Dead Below 20, a note under 0.
    let soft = [on(0, 40, 15.0 / 127.0), off(secs(0.8), 40)];
    let dead = render_midi(
        &values(&[(HUMANIZE, 0.0), (DEAD_BELOW, 20.0)]),
        &soft,
        secs(0.8),
        256,
    );
    let note = render_midi(
        &values(&[(HUMANIZE, 0.0), (DEAD_BELOW, 0.0)]),
        &soft,
        secs(0.8),
        256,
    );
    let late = |x: &[f32]| rms(&x[secs(0.4)..secs(0.7)]);
    assert!(
        late(&dead) < late(&note) * 0.05,
        "{} {}",
        late(&dead),
        late(&note)
    );
}
