//! Sources: every source and variant sounds, stays finite and bounded at
//! every rate with extreme settings, goes idle after its release, switches
//! under held keys without a click, sits at the same level as the others;
//! the Tape Loop plays a bounce back as recorded at the right place in the
//! bar; and what each source costs.
// Sources and variants are walked by index into parallel tables.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::loader::Audio;
use niruaudio::engines::sampler::SampleData;
use std::sync::Arc;

/// Integrated loudness every source sits at (a four-note chord at
/// velocity 0.8, default macros), before the track's trim and fader.
const TARGET_LUFS: f64 = -20.0;
/// How far a source may sit from it (dB).
const LEVEL_TOL: f64 = 1.5;

pub(crate) fn play(source: usize, variant: usize) -> Play {
    Play {
        source,
        variant,
        ..default_play()
    }
}

/// A loop to play: a soft chord of sines with a slow swell and a click
/// track's worth of short bursts, 4 beats at 120 bpm (2 s).
pub(crate) fn test_audio(rate: f32) -> Arc<Audio> {
    let n = (2.0 * rate) as usize;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut seed = 0x1234_5678u32;
    for i in 0..n {
        let t = i as f32 / rate;
        let mut x = 0.0;
        for (k, f) in [110.0f32, 138.6, 164.8, 220.0].iter().enumerate() {
            x += (std::f32::consts::TAU * f * t + k as f32).sin() * 0.08;
        }
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let nz = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
        let beat = (t * 2.0).fract();
        let burst = if beat < 0.02 { nz * 0.3 } else { 0.0 };
        let swell = 0.7 + 0.3 * (std::f32::consts::TAU * 0.5 * t).sin();
        l[i] = x * swell + burst;
        r[i] = x * swell * 0.9 - burst;
    }
    Arc::new(Audio {
        data: SampleData {
            l,
            r,
            rate,
            path: String::new(),
            ..Default::default()
        },
        loop_beats: 4.0,
        start_beat: 0.0,
        name: "TEST".into(),
    })
}

fn bank(sr: f32) -> Box<SourceBank> {
    let mut b = SourceBank::new(sr, 0);
    let old = b.swap_sample(Some(test_audio(48000.0)));
    assert!(old.is_none());
    b
}

/// Render `secs` in 64-sample slices; the song moves on when it plays.
pub(crate) fn run(
    b: &mut SourceBank,
    p: &mut Play,
    sr: f32,
    secs: f32,
    l: &mut Vec<f32>,
    r: &mut Vec<f32>,
) {
    let n = (secs * sr) as usize;
    let mut bl = [0.0f32; 64];
    let mut br = [0.0f32; 64];
    let mut done = 0;
    while done < n {
        let m = (n - done).min(64);
        b.render(p, &mut bl[..m], &mut br[..m]);
        l.extend_from_slice(&bl[..m]);
        r.extend_from_slice(&br[..m]);
        if p.playing {
            p.beats += m as f64 / sr as f64 * p.bpm / 60.0;
        }
        done += m;
    }
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn every_source_is_finite_and_bounded_at_every_rate() {
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        for s in 0..SOURCES.len() {
            for v in 0..6 {
                for extreme in 0..2 {
                    let mut p = play(s, v);
                    let x = extreme as f32;
                    p.darkness = x;
                    p.motion = x;
                    p.length = x;
                    p.texture = x;
                    if extreme == 0 {
                        p.attack = 0.001;
                        p.decay = 0.01;
                        p.sustain = 0.0;
                        p.release = 0.01;
                        p.octave = -3;
                        p.tune = -100.0;
                        p.bend = -2.0;
                        p.poly = 16;
                        p.velocity = 0.0;
                    } else {
                        p.attack = 0.3;
                        p.decay = 60.0;
                        p.sustain = 1.0;
                        p.release = 60.0;
                        p.octave = 3;
                        p.tune = 100.0;
                        p.bend = 12.0;
                        p.poly = 1;
                        p.glide = 2.0;
                        p.legato = true;
                        p.velocity = 1.0;
                        p.playing = true;
                    }
                    let mut b = bank(sr);
                    for k in [24u8, 36, 48, 60, 72, 96] {
                        b.note_on(&p, k, 1.0);
                    }
                    let (mut l, mut r) = (Vec::new(), Vec::new());
                    run(&mut b, &mut p, sr, 0.25, &mut l, &mut r);
                    for k in [24u8, 36, 48, 60, 72, 96] {
                        b.note_off(&p, k);
                    }
                    run(&mut b, &mut p, sr, 0.1, &mut l, &mut r);
                    let name = format!(
                        "{} / {} at {sr} ({extreme})",
                        SOURCES[s], VARIANT_NAMES[s][v]
                    );
                    assert!(
                        l.iter().chain(r.iter()).all(|x| x.is_finite()),
                        "{name}: not finite"
                    );
                    let pk = peak(&l).max(peak(&r));
                    assert!(pk < 6.0, "{name}: peak {pk}");
                }
            }
        }
    }
}

#[test]
fn every_source_goes_idle_after_its_release() {
    let sr = 48000.0;
    for s in 0..SOURCES.len() {
        for v in 0..6 {
            let mut p = play(s, v);
            let mut b = bank(sr);
            for k in [48u8, 55, 60, 63] {
                b.note_on(&p, k, 0.8);
            }
            let (mut l, mut r) = (Vec::new(), Vec::new());
            run(&mut b, &mut p, sr, 0.5, &mut l, &mut r);
            let name = format!("{} / {}", SOURCES[s], VARIANT_NAMES[s][v]);
            assert!(peak(&l) > 1e-3, "{name}: silent");
            for k in [48u8, 55, 60, 63] {
                b.note_off(&p, k);
            }
            let limit = b.tail_s(&p) + 3.0;
            let mut t = 0.0;
            while !b.idle() && t < limit {
                run(&mut b, &mut p, sr, 0.25, &mut l, &mut r);
                t += 0.25;
            }
            assert!(
                b.idle(),
                "{name}: not idle {t} s after the release (tail {})",
                b.tail_s(&p)
            );
            let (mut l, mut r) = (Vec::new(), Vec::new());
            run(&mut b, &mut p, sr, 0.1, &mut l, &mut r);
            assert!(peak(&l).max(peak(&r)) < 1e-4, "{name}: sounds while idle");
        }
    }
}

/// The largest step between two samples in `x[a..b]`.
fn max_step(x: &[f32], a: usize, b: usize) -> f32 {
    (a.max(1)..b.min(x.len()))
        .map(|i| (x[i] - x[i - 1]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_switch_under_held_keys_does_not_click() {
    let sr = 48000.0;
    let pairs = [
        ((SRC_ABYSS, 0), (SRC_CHOIR, 0)),
        ((SRC_CHOIR, 0), (SRC_STRINGS, 1)),
        ((SRC_STRINGS, 0), (SRC_BRASS, 1)),
        ((SRC_PIANO, 0), (SRC_VIBES, 0)),
        ((SRC_WAVETABLE, 2), (SRC_ABYSS, 2)),
        ((SRC_ABYSS, 0), (SRC_ABYSS, 3)),
        ((SRC_STRINGS, 0), (SRC_PIANO, 2)),
        ((SRC_ATMOS, 0), (SRC_ABYSS, 1)),
        ((SRC_ABYSS, 2), (SRC_ATMOS, 3)),
        ((SRC_CHOIR, 2), (SRC_TAPE, 1)),
        ((SRC_TAPE, 1), (SRC_WAVETABLE, 0)),
        ((SRC_METAL, 0), (SRC_BASS, 2)),
        ((SRC_BASS, 5), (SRC_STRINGS, 0)),
        ((SRC_CHOIR, 0), (SRC_METAL, 1)),
    ];
    for ((s1, v1), (s2, v2)) in pairs {
        let mut p = play(s1, v1);
        let mut b = bank(sr);
        for k in [43u8, 50, 55] {
            b.note_on(&p, k, 0.8);
        }
        let (mut l, mut r) = (Vec::new(), Vec::new());
        run(&mut b, &mut p, sr, 1.0, &mut l, &mut r);
        let at = l.len();
        p.source = s2;
        p.variant = v2;
        run(&mut b, &mut p, sr, 1.5, &mut l, &mut r);
        // What the new source does on its own when the keys start (a
        // piano's hammer is not a click).
        let onset = {
            let mut q = play(s2, v2);
            let mut b2 = bank(sr);
            for k in [43u8, 50, 55] {
                b2.note_on(&q, k, 0.8);
            }
            let (mut l2, mut r2) = (Vec::new(), Vec::new());
            run(&mut b2, &mut q, sr, 0.06, &mut l2, &mut r2);
            max_step(&l2, 0, l2.len())
        };
        let base = max_step(&l, at / 2, at)
            .max(max_step(&l, at + 48000, at + 72000))
            .max(onset);
        let around = max_step(&l, at - 240, at + 2400);
        let name = format!(
            "{} {} -> {} {}",
            SOURCES[s1], VARIANT_NAMES[s1][v1], SOURCES[s2], VARIANT_NAMES[s2][v2]
        );
        println!("{name}: step {around:.4} vs {base:.4}");
        assert!(
            around <= 1.5 * base + 2e-3,
            "{name}: a click ({around} vs {base})"
        );
        // The new source plays the held keys.
        assert!(
            peak(&l[at + 24000..]) > 1e-3,
            "{name}: the held keys did not move"
        );
    }
}

/// Integrated loudness of a held chord (or the loop) at the defaults.
fn loudness(s: usize, v: usize) -> f64 {
    let sr = 48000.0;
    let mut p = play(s, v);
    let mut b = bank(sr);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    if s == SRC_TAPE && v == 0 {
        p.playing = true;
    } else {
        for k in [48u8, 52, 55, 59] {
            b.note_on(&p, k, 0.8);
        }
    }
    run(&mut b, &mut p, sr, 4.0, &mut l, &mut r);
    nirumasterlab_core::offline::integrated(&l, &r, sr as u32) as f64
}

#[test]
fn sources_are_level_matched() {
    let a = test_audio(48000.0);
    let loop_lufs = nirumasterlab_core::offline::integrated(&a.data.l, &a.data.r, 48000) as f64;
    let mut bad = Vec::new();
    for s in 0..SOURCES.len() {
        let mut row = String::new();
        for v in 0..6 {
            let lufs = loudness(s, v);
            let target = if s == SRC_TAPE {
                loop_lufs
            } else {
                TARGET_LUFS
            };
            let off = lufs - target;
            row.push_str(&format!(" {:+.1}", off));
            if off.abs() > LEVEL_TOL {
                bad.push(format!(
                    "{} / {}: {:+.1} dB",
                    SOURCES[s], VARIANT_NAMES[s][v], off
                ));
            }
        }
        println!("{:<12} off target (dB):{row}", SOURCES[s]);
    }
    assert!(bad.is_empty(), "off level: {bad:?}");
}

#[test]
fn a_bounce_plays_back_as_recorded_in_step() {
    use crate::bounce::{decode, encode, Capture};
    let sr = 48000.0;
    // Eight beats (two bars at 120) of a known signal, recorded from beat 4.
    let frames = (4.0 * sr) as usize;
    let mut l = vec![0.0f32; frames];
    let mut r = vec![0.0f32; frames];
    for i in 0..frames {
        let t = i as f32 / sr;
        l[i] = 0.4 * (std::f32::consts::TAU * (80.0 + 40.0 * t) * t).sin();
        r[i] = 0.3 * (std::f32::consts::TAU * 333.0 * t).sin() * (i as f32 / frames as f32);
    }
    let cap = Capture {
        l: l.clone(),
        r: r.clone(),
        frames,
        pos: frames,
        mask: 0b0011,
        target: 0,
        bars: 2.0,
        loop_beats: 8.0,
        start_beat: 4.0,
        rate: sr,
        cancelled: false,
    };
    let text = encode(&cap).expect("encode");
    let audio = decode(&text).expect("decode");
    assert_eq!(audio.len(), frames);
    // The codec keeps 16 bits.
    for i in 0..frames {
        assert!((audio.data.l[i] - l[i]).abs() < 1e-4);
        assert!((audio.data.r[i] - r[i]).abs() < 1e-4);
    }
    let dl = audio.data.l.clone();
    let dr = audio.data.r.clone();
    // The track after a bounce: Synced Loop, darkness, motion and texture
    // at 0, attack 1 ms, release 200 ms.
    let mut b = SourceBank::new(sr, 0);
    b.swap_sample(Some(Arc::new(audio)));
    let mut p = play(SRC_TAPE, 0);
    p.darkness = 0.0;
    p.motion = 0.0;
    p.texture = 0.0;
    p.length = 1.0;
    p.attack = 0.001;
    p.release = 0.2;
    p.playing = true;
    // The song starts mid-loop: beat 10 is six beats in (3 s).
    p.beats = 10.0;
    let (mut ol, mut or) = (Vec::new(), Vec::new());
    run(&mut b, &mut p, sr, 3.0, &mut ol, &mut or);
    let first = (3.0 * sr) as usize;
    let mut worst = 0.0f32;
    for i in 200..ol.len() {
        let k = (first + i) % frames;
        worst = worst.max((ol[i] - dl[k]).abs()).max((or[i] - dr[k]).abs());
    }
    println!("synced loop error after the fade-in: {worst:e}");
    assert!(worst < 1e-5, "not transparent: {worst}");
    // Stopping the song lets it go with the release, then it sleeps.
    p.playing = false;
    run(&mut b, &mut p, sr, 2.0, &mut ol, &mut or);
    assert!(b.idle());
}

#[test]
fn source_cost_with_eight_voices() {
    let sr = 48000.0;
    let secs = 3.0;
    let mut total = 0.0;
    for s in 0..SOURCES.len() {
        let mut worst: f64 = 0.0;
        for v in 0..6 {
            let mut p = play(s, v);
            p.playing = s == SRC_TAPE && v == 0;
            let mut b = bank(sr);
            for k in [36u8, 43, 48, 52, 55, 59, 62, 67] {
                b.note_on(&p, k, 0.8);
            }
            let (mut l, mut r) = (Vec::with_capacity(200_000), Vec::with_capacity(200_000));
            // Warm up, then time.
            run(&mut b, &mut p, sr, 0.3, &mut l, &mut r);
            l.clear();
            r.clear();
            let t0 = std::time::Instant::now();
            run(&mut b, &mut p, sr, secs, &mut l, &mut r);
            let pct = t0.elapsed().as_secs_f64() / secs as f64 * 100.0;
            worst = worst.max(pct);
            println!(
                "cost {} / {}: {pct:.2} % of a core (x240 about {:.1} %)",
                SOURCES[s],
                VARIANT_NAMES[s][v],
                2.0 * pct
            );
        }
        total += worst;
    }
    println!("sum of each source's dearest variant: {total:.1} %");
}
