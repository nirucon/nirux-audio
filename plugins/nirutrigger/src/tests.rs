//! NIRUTRIGGER's tests: detection on synthetic drum tracks (recall,
//! false triggers), sample exact alignment, separation, clicks at the duck
//! and the voice edges, the real-time engine against the offline render,
//! and the API's round trips.
use crate::api::*;
use crate::engine::Engine;
use crate::loader::Hand;
use crate::testkit::{self, Drum, TrueHit};
use std::sync::Arc;

const SR: f32 = 48000.0;

/// Match detections to the truth within `tol_ms` (one to one, nearest
/// first): (matched pairs (true index, hit index), misses, false hits).
fn score(truth: &[TrueHit], hits: &[Hit], tol_ms: f32) -> (Vec<(usize, usize)>, usize, usize) {
    let tol = (tol_ms * 0.001 * SR) as f64;
    let mut used = vec![false; hits.len()];
    let mut pairs = Vec::new();
    for (ti, t) in truth.iter().enumerate() {
        let best = hits
            .iter()
            .enumerate()
            .filter(|(i, h)| !used[*i] && (h.pos - t.pos as f64).abs() <= tol)
            .min_by(|a, b| {
                (a.1.pos - t.pos as f64)
                    .abs()
                    .total_cmp(&(b.1.pos - t.pos as f64).abs())
            })
            .map(|(i, _)| i);
        if let Some(i) = best {
            used[i] = true;
            pairs.push((ti, i));
        }
    }
    let misses = truth.len() - pairs.len();
    let falses = used.iter().filter(|u| !**u).count();
    (pairs, misses, falses)
}

struct Case {
    name: &'static str,
    pattern: Vec<(Drum, f32)>,
    bpm: f32,
    spread_db: f32,
    bleed: Option<(Drum, f32)>,
    settings: DetectSettings,
}

fn cases() -> Vec<Case> {
    use Drum::*;
    let d = DetectSettings::default();
    vec![
        Case {
            name: "doom kick, snare bleed",
            pattern: vec![
                (Kick, 1.0),
                (Kick, 0.0),
                (Kick, 0.3),
                (Kick, 0.0),
                (Kick, 0.0),
                (Kick, 0.0),
                (Kick, 0.6),
                (Kick, 0.2),
            ],
            bpm: 100.0,
            spread_db: 12.0,
            // Inside a kick drum the snare is some 30 dB down.
            bleed: Some((Snare, -30.0)),
            settings: DetectSettings {
                lp_hz: 2500.0,
                retrigger_ms: 60.0,
                threshold_db: -20.0,
                ..d
            },
        },
        Case {
            name: "rock snare with ghosts, kick bleed",
            pattern: vec![
                (Snare, 0.0),
                (Snare, 0.35),
                (Snare, 0.0),
                (Snare, 0.0),
                (Snare, 1.0),
                (Snare, 0.0),
                (Snare, 0.3),
                (Snare, 0.0),
            ],
            bpm: 112.0,
            spread_db: 18.0,
            bleed: Some((Kick, -26.0)),
            settings: DetectSettings {
                hp_hz: 150.0,
                threshold_db: -27.0,
                ..d
            },
        },
        Case {
            name: "toms, loose",
            pattern: vec![(Tom, 0.9), (Tom, 0.5), (FloorTom, 0.8), (FloorTom, 0.5)],
            bpm: 104.0,
            spread_db: 15.0,
            bleed: Some((Snare, -18.0)),
            settings: DetectSettings {
                hp_hz: 50.0,
                retrigger_ms: 50.0,
                threshold_db: -26.0,
                key: Some(KeySettings { margin_db: 15.0 }),
                ..d
            },
        },
        Case {
            name: "congas open slap mute",
            pattern: vec![
                (CongaOpen, 0.8),
                (CongaMute, 0.6),
                (CongaSlap, 0.7),
                (CongaOpen, 0.5),
            ],
            bpm: 116.0,
            spread_db: 12.0,
            bleed: None,
            settings: DetectSettings {
                threshold_db: -30.0,
                ..d
            },
        },
    ]
}

/// A case's track, its truth and (when the case uses the key) the key: the
/// bleed drum's own mic, with this drum bleeding into it 24 dB down.
fn case_track(c: &Case, k: usize) -> (Vec<f32>, Vec<TrueHit>, Option<Vec<f32>>) {
    let (x, truth, own) = testkit::track_with_bleed(
        &c.pattern,
        SR,
        c.bpm,
        24,
        18.0,
        c.spread_db,
        0.7,
        -62.0,
        c.bleed,
        11 + k as u32,
    );
    let key = c
        .settings
        .key
        .map(|_| own.iter().zip(&x).map(|(o, v)| o + v * 0.063).collect());
    (x, truth, key)
}

#[test]
fn detection_finds_98_percent_with_1_percent_false() {
    let mut total = 0usize;
    let mut found = 0usize;
    let mut falses = 0usize;
    for (k, c) in cases().iter().enumerate() {
        let (x, truth, key) = case_track(c, k);
        let hits = detect(
            &[&x],
            SR,
            &c.settings,
            key.as_ref()
                .map(|k| [k.as_slice()])
                .as_ref()
                .map(|k| &k[..]),
        );
        let (pairs, miss, fals) = score(&truth, &hits, 10.0);
        if std::env::var("VERBOSE").is_ok() {
            let m: Vec<usize> = pairs.iter().map(|p| p.0).collect();
            let u: Vec<usize> = pairs.iter().map(|p| p.1).collect();
            for (ti, t) in truth.iter().enumerate().filter(|(i, _)| !m.contains(i)) {
                println!(
                    "  miss {} {:?} {:.1} dB, gap {:.0} ms",
                    t.pos,
                    t.drum,
                    20.0 * t.gain.log10(),
                    if ti > 0 {
                        (t.pos - truth[ti - 1].pos) as f32 / 48.0
                    } else {
                        0.0
                    }
                );
            }
            for (_, h) in hits.iter().enumerate().filter(|(i, _)| !u.contains(i)) {
                println!("  false {:.0} {:.1} dB", h.pos, h.peak_db());
            }
        }
        let recall = pairs.len() as f32 / truth.len() as f32;
        println!(
            "{}: {} hits, recall {:.1} %, {} missed, {} false",
            c.name,
            truth.len(),
            100.0 * recall,
            miss,
            fals
        );
        total += truth.len();
        found += pairs.len();
        falses += fals;
        assert!(recall >= 0.98, "{}: recall {recall}", c.name);
        assert!(
            fals as f32 <= 0.01 * truth.len() as f32 + 0.5,
            "{}: {fals} false",
            c.name
        );
    }
    println!(
        "all: {total} hits, recall {:.2} %, false {:.2} %",
        100.0 * found as f32 / total as f32,
        100.0 * falses as f32 / total as f32
    );
}

/// A slot playing `drum` from the testkit as a one-sample source.
fn sample_slot(drum: Drum, ms: f32, vary: u32) -> Slot {
    let x = testkit::sample(drum, SR, ms, vary);
    let smp = Sample::from_channels(vec![x], SR, "test").unwrap();
    Slot::new(
        "TEST",
        Source::Samples(Arc::new(SampleSet::from_sample(smp, SR))),
    )
}

fn synth_slot(k: SynthKind) -> Slot {
    Slot::new(k.name(), Source::Synth(k))
}

/// The onset of what starts near `at` in `x` by the detector's own rule.
fn onset_near(x: &[f32], at: usize) -> f64 {
    let from = at.saturating_sub((0.002 * SR) as usize);
    let to = (at + (0.03 * SR) as usize).min(x.len());
    from as f64 + own_onset(&x[from..to], SR)
}

#[test]
fn trigger_lands_within_0_1_ms_of_the_hit() {
    use Drum::*;
    // Snare and kick hits a beat apart, no bleed: the onset the trigger
    // plays against the onset of the original hit, by the same rule.
    for (k, drum) in [Kick, Snare, Tom, CongaSlap].into_iter().enumerate() {
        let pattern = vec![(drum, 1.0), (drum, 0.0), (drum, 0.0), (drum, 0.0)];
        let (x, truth) = testkit::track(
            &pattern,
            SR,
            90.0,
            6,
            25.0,
            12.0,
            0.7,
            -70.0,
            None,
            40 + k as u32,
        );
        let mut setup = Setup::new();
        setup.slots[0] = sample_slot(drum, 120.0, 7);
        let hits = setup.find_hits(&[&x], SR, None);
        assert_eq!(hits.len(), truth.len(), "{drum:?}");
        let out = setup.render(&hits, &[&x], SR, x.len());
        let mut worst = 0.0f64;
        for t in &truth {
            let a = onset_near(&x, t.pos);
            let b = onset_near(&out.samples[0], t.pos);
            worst = worst.max((a - b).abs());
        }
        let ms = worst / SR as f64 * 1000.0;
        println!(
            "{drum:?}: worst offset {ms:.4} ms over {} hits",
            truth.len()
        );
        assert!(ms <= 0.1, "{drum:?}: {ms} ms");
    }
}

#[test]
fn conga_split_3_learned_from_3_examples_each() {
    use Drum::*;
    let c = &cases()[3];
    let (x, truth, _) = case_track(c, 3);
    let hits = detect(&[&x], SR, &c.settings, None);
    let (pairs, _, _) = score(&truth, &hits, 10.0);
    let class_of = |d: Drum| match d {
        CongaOpen => 0u8,
        CongaSlap => 1,
        CongaMute => 2,
        _ => 9,
    };
    let mut examples = Vec::new();
    let mut taken = [0usize; 3];
    for &(ti, hi) in &pairs {
        let cl = class_of(truth[ti].drum);
        if taken[cl as usize] < 3 {
            taken[cl as usize] += 1;
            examples.push((hits[hi].features, cl));
        }
    }
    assert_eq!(taken, [3, 3, 3]);
    let mut cls = Classifier::learn(&examples);
    if let Ok(v) = std::env::var("MINCONF") {
        cls.min_confidence = v.parse().unwrap();
    }
    println!("scales {:?}", cls.scales());
    let mut conf = [[0usize; 4]; 3];
    for &(ti, hi) in &pairs {
        let (p, _) = cls.predict(&hits[hi].features);
        conf[class_of(truth[ti].drum) as usize][p.map(|p| p as usize).unwrap_or(3).min(3)] += 1;
    }
    println!("confusion (rows truth, last column unclear) {conf:?}");
    if std::env::var("VERBOSE").is_ok() {
        let fmt = |v: [f32; DIMS]| {
            v.iter()
                .map(|x| format!("{x:6.2}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (k, c) in cls.classes.iter().take(3).enumerate() {
            println!("mean {k}: {}", fmt(c.mean()));
        }
        for &(ti, hi) in &pairs {
            let (p, cf) = cls.nearest(&hits[hi].features);
            let t = class_of(truth[ti].drum);
            if p != Some(t) || cf < cls.min_confidence {
                let gap = if ti > 0 {
                    (truth[ti].pos - truth[ti - 1].pos) as f32 / 48.0
                } else {
                    0.0
                };
                println!(
                    "t{t} p{p:?} c{cf:.2} gap {gap:.0} prev {:?}: {}",
                    truth[ti.max(1) - 1].drum,
                    fmt(hits[hi].features.vector())
                );
            }
        }
    }
    let mut right = 0;
    let mut unclear = 0;
    for &(ti, hi) in &pairs {
        let (p, _) = cls.predict(&hits[hi].features);
        match p {
            Some(p) if p == class_of(truth[ti].drum) => right += 1,
            None => unclear += 1,
            _ => {}
        }
    }
    let acc = right as f32 / pairs.len() as f32;
    println!(
        "conga split: {right}/{} right ({:.1} %), {unclear} unclear",
        pairs.len(),
        100.0 * acc
    );
    assert!(acc >= 0.95, "{acc}");
    // AUTO finds the same three groups (up to their order).
    let auto = Classifier::auto(&hits, 3);
    let mut table = [[0usize; 3]; 3];
    for &(ti, hi) in &pairs {
        if let (Some(p), _) = auto.predict(&hits[hi].features) {
            if p < 3 {
                table[class_of(truth[ti].drum) as usize][p as usize] += 1;
            }
        }
    }
    let best: usize = (0..3).map(|r| *table[r].iter().max().unwrap()).sum();
    println!(
        "auto 3: {table:?}, {best} of {} in their group",
        pairs.len()
    );
    assert!(best as f32 >= 0.9 * pairs.len() as f32);
}

/// The largest second difference: a click shows as a jump here.
fn max_d2(x: &[f32]) -> f32 {
    x.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0, f32::max)
}

fn manual_hit(pos: f64, peak: f32) -> Hit {
    Hit {
        pos,
        peak,
        velocity: velocity_of(peak),
        class: None,
        confidence: 1.0,
        features: Features::default(),
    }
}

#[test]
fn no_clicks_at_the_duck_or_the_voice_edges() {
    // REPLACE over a steady 220 Hz tone: the duck's fades must stay as
    // smooth as the tone itself.
    let n = (SR * 3.0) as usize;
    let tone: Vec<f32> = (0..n)
        .map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / SR).sin())
        .collect();
    let own = max_d2(&tone);
    let mut hits = Vec::new();
    let mut p = 4800.0;
    while (p as usize) < n - 48000 {
        hits.push(manual_hit(p + 0.37, 0.5));
        p += 5000.0 + (hits.len() % 5) as f64 * 731.0;
    }
    for duck in [0.5f32, 2.0, 10.0] {
        let mut s = synth_slot(SynthKind::Sub);
        s.mode = Mode::Replace;
        let mix = Mix {
            duck_ms: duck,
            ..Mix::default()
        };
        let out = render(&hits, &[s], &[&tone], SR, n, mix);
        let d2 = max_d2(&out.original[0]);
        // A raised-cosine fade of length L on the tone bends it by at most
        // A (pi/L)^2 / 2 plus the tone's own slope times pi/L; a step would
        // be about A (0.5).
        let l = duck * 0.001 * SR;
        let w = std::f32::consts::TAU * 220.0 / SR;
        let pl = std::f32::consts::PI / l;
        let bound = 2.0 * own + 1.25 * 0.5 * pl * pl / 2.0 + 0.5 * w * pl;
        println!("duck {duck} ms: max d2 {d2:.5} (tone {own:.5}, smooth bound {bound:.5})");
        assert!(d2 < bound, "duck {duck}: {d2} over {bound}");
    }
    // Every layer, a short DECAY and hits close enough to steal voices.
    let mut close = Vec::new();
    let mut p = 2400.0;
    while (p as usize) < n - 96000 {
        close.push(manual_hit(p, 0.8));
        p += 700.0 + (close.len() % 3) as f64 * 211.0;
    }
    for k in SynthKind::ALL {
        for decay in [0.0f32, 40.0] {
            let mut s = synth_slot(k);
            s.decay_ms = decay;
            let out = render(&close, &[s], &[], SR, n, Mix::default());
            let y = &out.samples[0];
            let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            // Around each start (where a stolen voice is cut) against the
            // rest of the sound: an edge may be no rougher than the body.
            let mut near = vec![false; n];
            for h in &close {
                let p = h.pos as usize;
                for v in near
                    .iter_mut()
                    .take((p + 96).min(n))
                    .skip(p.saturating_sub(48))
                {
                    *v = true;
                }
            }
            let (mut d_edge, mut d_body) = (0.0f32, 0.0f32);
            for i in 2..n {
                let d = (y[i] - 2.0 * y[i - 1] + y[i - 2]).abs();
                if near[i] {
                    d_edge = d_edge.max(d);
                } else {
                    d_body = d_body.max(d);
                }
            }
            println!(
                "{} decay {decay}: peak {peak:.3}, d2 at the edges {d_edge:.4}, in the body {d_body:.4}",
                k.name()
            );
            let tonal = matches!(k, SynthKind::Sub | SynthKind::TomTone | SynthKind::Boom);
            if tonal {
                // A step of the peak would be d2 = peak.
                assert!(d_edge < peak * 0.05, "{} decay {decay}: {d_edge}", k.name());
            } else if k == SynthKind::Noise && decay == 0.0 {
                // NOISE is broadband by nature (and CLICK is nothing but an
                // attack): the steal and the fades are the same code as
                // above, here only the edges must be no rougher than the
                // sound itself.
                assert!(
                    d_edge <= d_body * 1.5 + 1e-3,
                    "{} decay {decay}: {d_edge} vs {d_body}",
                    k.name()
                );
            }
        }
    }
}

#[test]
fn render_is_deterministic_and_the_api_round_trips() {
    let c = &cases()[1];
    let (x, _, _) = case_track(c, 1);
    let mut a = Setup::factory("Snare Body", SR).expect("factory");
    a.detect = c.settings;
    let hits = a.find_hits(&[&x], SR, None);
    let r1 = a.render(&hits, &[&x], SR, x.len());
    let r2 = a.render(&hits, &[&x], SR, x.len());
    assert_eq!(r1.main[0], r2.main[0]);
    assert_eq!(r1.main[1], r2.main[1]);
    // State text and values round trip.
    let st = a.to_state();
    let b = Setup::from_state(&st, SR).expect("state");
    assert_eq!(a.to_values(), b.to_values());
    for name in Setup::factory_names() {
        let s = Setup::factory(&name, SR).unwrap_or_else(|| panic!("{name}"));
        let back = Setup::from_state(&s.to_state(), SR).unwrap();
        assert_eq!(s.to_values(), back.to_values(), "{name}");
    }
    // MIDI: one note per hit per playing slot, the loudest at 127.
    let notes = to_midi(&hits, &a.notes(), SR);
    let playing = a.active_slots().len();
    assert_eq!(notes.len(), hits.len() * playing);
    assert_eq!(notes.iter().map(|n| n.velocity).max(), Some(127));
    let smf = to_smf(&notes, SR, 120.0, 9);
    assert_eq!(&smf[..4], b"MThd");
}

#[test]
fn learn_and_auto_through_the_setup() {
    let c = &cases()[3];
    let (x, _, _) = case_track(c, 3);
    let mut s = Setup::factory("Conga Split 3", SR).expect("factory");
    s.detect = c.settings;
    let hits = s.find_hits(&[&x], SR, None);
    s.auto_split(&hits, 3);
    assert!(s.split);
    let hits = s.find_hits(&[&x], SR, None);
    let classes: std::collections::BTreeSet<u8> = hits.iter().filter_map(|h| h.class).collect();
    assert_eq!(classes.len(), 3, "{classes:?}");
    let out = s.render(&hits, &[&x], SR, x.len());
    // Each class plays its own slot.
    for (i, slot) in out.slots.iter().take(3).enumerate() {
        let e: f32 = slot[0].iter().map(|v| v * v).sum();
        assert!(e > 1e-3, "slot {i} silent");
    }
}

/// The plugin's engine, live, against the offline render: the same hits
/// at the same places (after the reported latency).
#[test]
fn live_engine_matches_the_offline_render() {
    let c = &cases()[0];
    let (x, _, _) = case_track(c, 0);
    let mut setup = Setup::new();
    setup.detect = c.settings;
    setup.slots[0] = synth_slot(SynthKind::Sub);
    setup.lookahead_ms = 10.0;
    let (values, _, _) = setup.to_values();
    let hits = setup.find_hits(&[&x], SR, None);
    let off = setup.render(&hits, &[&x], SR, x.len());
    for block in [64usize, 512, 1000] {
        let hand = Arc::new(Hand::new());
        let mut e = Engine::new(SR, 3, hand, None);
        let lat = e.latency();
        let n = x.len();
        let mut out_l = vec![0.0f32; n + lat];
        let mut input = x.clone();
        input.resize(n + lat, 0.0);
        let mut i = 0;
        while i < input.len() {
            let m = block.min(input.len() - i);
            let mut l = input[i..i + m].to_vec();
            let mut r = l.clone();
            e.process(&values, None, None, false, &mut l, &mut r, &mut []);
            out_l[i..i + m].copy_from_slice(&l);
            i += m;
        }
        let live = &out_l[lat..];
        let mut err = 0.0f64;
        let mut ref_e = 0.0f64;
        for (a, b) in live.iter().zip(&off.main[0]) {
            err += ((a - b) as f64).powi(2);
            ref_e += (*b as f64).powi(2);
        }
        let rel = (err / ref_e.max(1e-12)).sqrt();
        println!(
            "block {block}: latency {lat}, live against offline {:.1} dB",
            20.0 * rel.log10()
        );
        assert!(rel < 0.03, "block {block}: {rel}");
    }
}

/// PHASE ALIGN live (30 ms look-ahead) against the offline render.
#[test]
fn live_phase_align_matches_the_offline_render() {
    let c = &cases()[0];
    let (x, _, _) = case_track(c, 0);
    let mut setup = Setup::new();
    setup.detect = c.settings;
    setup.slots[0] = synth_slot(SynthKind::Sub);
    setup.slots[0].phase_align = true;
    setup.lookahead_ms = 30.0;
    let (values, _, _) = setup.to_values();
    let hits = setup.find_hits(&[&x], SR, None);
    let off = setup.render(&hits, &[&x], SR, x.len());
    let mut plain = setup.clone();
    plain.slots[0].phase_align = false;
    let unaligned = plain.render(&hits, &[&x], SR, x.len());
    let hand = Arc::new(Hand::new());
    let mut e = Engine::new(SR, 4, hand, None);
    let lat = e.latency();
    let n = x.len();
    let mut out = vec![0.0f32; n + lat];
    let mut input = x.clone();
    input.resize(n + lat, 0.0);
    let mut i = 0;
    while i < input.len() {
        let m = 256.min(input.len() - i);
        let mut l = input[i..i + m].to_vec();
        let mut r = l.clone();
        e.process(&values, None, None, false, &mut l, &mut r, &mut []);
        out[i..i + m].copy_from_slice(&l);
        i += m;
    }
    let rel = |a: &[f32], b: &[f32]| {
        let mut err = 0.0f64;
        let mut e = 0.0f64;
        for (p, q) in a.iter().zip(b) {
            err += ((p - q) as f64).powi(2);
            e += (*q as f64).powi(2);
        }
        (err / e.max(1e-12)).sqrt()
    };
    let live = &out[lat..];
    let r_aligned = rel(live, &off.main[0]);
    let r_plain = rel(&unaligned.main[0], &off.main[0]);
    println!(
        "phase align: live against offline {:.1} dB (aligned against unaligned offline {:.1} dB)",
        20.0 * r_aligned.log10(),
        20.0 * r_plain.log10()
    );
    assert!(r_aligned < 0.03, "{r_aligned}");
}

/// CPU: 8 slots (every SYNTH layer and three sample slots) at 48 kHz,
/// 512-sample blocks, a busy drum track. Run with --ignored --nocapture
/// in release.
#[test]
#[ignore]
fn bench_8_slots() {
    let c = &cases()[2];
    let (x, _, _) = case_track(c, 2);
    let mut setup = Setup::new();
    setup.detect = c.settings;
    let kinds = SynthKind::ALL;
    for s in 0..SLOTS {
        setup.slots[s] = if s < kinds.len() {
            synth_slot(kinds[s])
        } else {
            synth_slot(SynthKind::Sub)
        };
        setup.slots[s].room = 0.2;
        setup.slots[s].tone = 0.3;
    }
    setup.lookahead_ms = 5.0;
    let (values, _, _) = setup.to_values();
    let hand = Arc::new(Hand::new());
    let mut e = Engine::new(SR, 2, hand, None);
    for s in 5..SLOTS {
        let set = match &sample_slot(Drum::Snare, 400.0, s as u32).source {
            Source::Samples(a) => a.clone(),
            _ => unreachable!(),
        };
        e.put_set(s, Some(set));
    }
    let mut v = values.clone();
    for s in 5..SLOTS {
        v[crate::params::sp(s, crate::params::S_SOURCE)] = crate::params::SRC_SAMPLE as f32;
    }
    let reps = 3;
    let t = std::time::Instant::now();
    let mut acc = 0.0f32;
    for _ in 0..reps {
        let mut i = 0;
        while i + 512 <= x.len() {
            let mut l = x[i..i + 512].to_vec();
            let mut r = l.clone();
            e.process(&v, None, None, false, &mut l, &mut r, &mut []);
            acc += l[0];
            i += 512;
        }
    }
    let audio = reps as f64 * x.len() as f64 / SR as f64;
    let used = t.elapsed().as_secs_f64();
    println!(
        "8 slots: {:.2} % of one core ({used:.3} s for {audio:.1} s of audio) {acc}",
        100.0 * used / audio
    );
}

#[test]
#[ignore]
fn debug_conga_features() {
    use Drum::*;
    let c = &cases()[3];
    let (x, truth, _) = case_track(c, 3);
    let hits = detect(&[&x], SR, &c.settings, None);
    let (pairs, _, _) = score(&truth, &hits, 10.0);
    for d in [CongaOpen, CongaSlap, CongaMute] {
        println!("== {d:?}");
        for &(ti, hi) in pairs.iter().filter(|p| truth[p.0].drum == d).take(8) {
            let f = &hits[hi].features;
            let v = f.vector();
            println!(
                "{:?} prevgap {:.0} ms",
                v.iter()
                    .map(|x| format!("{x:6.2}"))
                    .collect::<Vec<_>>()
                    .join(" "),
                if ti > 0 {
                    (truth[ti].pos - truth[ti - 1].pos) as f32 / 48.0
                } else {
                    0.0
                }
            );
        }
    }
}

/// Envelopes around one moment of a case (CASE, AT): for tuning.
#[test]
#[ignore]
fn debug_one_moment() {
    let ci: usize = std::env::var("CASE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let at: usize = std::env::var("AT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let c = &cases()[ci];
    let (x, truth, key) = case_track(c, ci);
    for t in truth
        .iter()
        .filter(|t| t.pos + 20000 > at && t.pos < at + 20000)
    {
        println!("true {} {:?} {:.1}", t.pos, t.drum, 20.0 * t.gain.log10());
    }
    for k in 0..12 {
        let a = at - 600 + k * 100;
        let p = x[a..a + 100].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!("raw {a}: {:.1} dB", lin_db(p));
    }
    let mut d = Detector::new(SR, &c.settings, Wait::Full);
    for (i, v) in x.iter().enumerate() {
        let h = d.push(*v, key.as_ref().map(|k| k[i]));
        if i + 600 > at && i < at + 600 && i % 24 == 0 {
            let (ef, es, thr) = d.envelopes();
            let (fd, sd) = d.attack_envelopes();
            println!(
                "{i} ef {:.1} es {:.1} thr {:.1} fd {:.1} sd {:.1}",
                lin_db(ef),
                lin_db(es),
                lin_db(thr),
                lin_db(fd),
                lin_db(sd)
            );
        }
        if let Some(h) = h {
            if (h.pos - at as f64).abs() < 20000.0 {
                println!("hit at {:.1} peak {:.1}", h.pos, h.peak_db());
            }
        }
    }
}
