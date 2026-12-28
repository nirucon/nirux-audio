//! 1.11.0 quant2 on synthetic multitrack hand percussion (congas, two toms
//! and overheads with bleed, `tempofrom::tests::mics`): a section played
//! a steady 35 ms ahead, flams, a few bad hits. What stays still is the
//! recording sample for sample, LOCAL GROOVE keeps a section's feel,
//! flams keep their spacing, no edit clicks, the mics stay in phase, and
//! the default settings are 1.10's.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::tempofrom::tests::{mics, Played, Rng, RATE};
use crate::warp::{self, How, Source, Warp};

/// 120 BPM 4/4.
fn tm() -> TempoMap {
    TempoMap::new(&crate::model::Time::default(), RATE)
}

const E8: f64 = 0.25;

/// 16 bars of eighths at 120 BPM from 1 s: bars 1-8 on time (human:
/// +-6 ms), bars 9-16 a steady 35 ms ahead, every 9th hit 38 ms late,
/// and a grace note `grace` seconds before every 8th eighth (0: none).
/// Returns the hits and, per main hit, its offset from the grid (ms).
fn played(grace: f64) -> (Vec<Played>, Vec<(f64, f64)>) {
    let mut r = Rng(11);
    let mut out = Vec::new();
    let mut truth = Vec::new();
    for k in 0..128usize {
        let line = 1.0 + k as f64 * E8;
        let ahead = if k >= 64 { -0.035 } else { 0.0 };
        let bad = if k % 9 == 4 { 0.038 } else { 0.0 };
        let off = ahead + bad + r.next() as f64 * 0.006;
        let mic = match k % 8 {
            0 => 1,
            4 => 2,
            _ => 0,
        };
        out.push(Played {
            mic,
            t: line + off,
            amp: if k % 2 == 0 { 0.8 } else { 0.55 },
        });
        truth.push((line, off * 1000.0));
        if grace > 0.0 && k % 8 == 6 {
            out.push(Played {
                mic: 0,
                t: line + off - grace,
                amp: 0.25,
            });
        }
    }
    (out, truth)
}

fn sum(m: &[Vec<f32>]) -> Vec<f32> {
    (0..m[0].len())
        .map(|i| m[..3].iter().map(|x| x[i]).sum())
        .collect()
}

fn q(strength: f64, window: f64) -> Quant {
    Quant {
        grid: 0.5,
        strength,
        swing: 0.0,
        window,
        xf: 192,
    }
}

/// The warp of `moves` on hits `hits` over a whole buffer of `n` frames.
fn warp_of(hits: &[u64], moves: &[i64], n: usize) -> Warp {
    let mut w = Warp {
        file: String::new(),
        base: String::new(),
        off: 0,
        how: How::Slice,
        span: (0, n as u64),
        marks: marks(hits, moves),
        xf: 192,
    };
    w.tidy((RATE / 100) as u64);
    w
}

/// Offsets (ms) of the hits nearest each grid line in `y` (found again),
/// main hits only.
fn offsets_after(y: &[f32], truth: &[(f64, f64)]) -> Vec<f64> {
    let found = warp::detect(y, RATE, Source::Drums, 0.5);
    truth
        .iter()
        .filter_map(|(line, _)| {
            let l = line * RATE as f64;
            let f = found
                .iter()
                .map(|f| *f as f64)
                .filter(|f| (f - l).abs() < 0.1 * RATE as f64)
                .min_by(|a, b| (a - l).abs().total_cmp(&(b - l).abs()))?;
            Some((f - l) * 1000.0 / RATE as f64)
        })
        .collect()
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

fn report(what: &str, v: String) {
    println!("quant2: {what}: {v}");
}

/// With REFERENCE GRID, ONLY OFF BY 0 and no two hits within FLAM GUARD,
/// the moves are 1.10's to the frame, for every grid, strength, swing and
/// window; with FLAM GUARD off always.
#[test]
fn the_default_settings_are_1_10s_moves() {
    let t = tm();
    let mut r = Rng(5);
    for case in 0..40 {
        let mut a = Vec::new();
        let mut at = 2000u64;
        for _ in 0..200 {
            at += 2_300 + (r.next().abs() * 9_000.0) as u64;
            a.push(at);
        }
        let quant = Quant {
            grid: crate::groove::GRIDS[case % 6].1,
            strength: 0.25 + 0.75 * r.next().abs() as f64,
            swing: if case % 3 == 0 { 0.5 } else { 0.0 },
            window: 0.3 + 0.7 * r.next().abs() as f64,
            xf: 192,
        };
        let s0 = (case * 1234) as f64;
        let lv = vec![1.0f32; a.len()];
        let old = crate::groove::moves(&a, s0, &t, &quant);
        assert_eq!(moves(&a, s0, &t, &quant, &Opts::default(), &[], &lv), old);
        let off = Opts {
            flam_ms: 0.0,
            ..Opts::default()
        };
        let mut close = a.clone();
        for (i, x) in close.iter_mut().enumerate() {
            *x = 2000 + i as u64 * 700;
        }
        assert_eq!(
            moves(&close, s0, &t, &quant, &off, &[], &lv),
            crate::groove::moves(&close, s0, &t, &quant)
        );
    }
}

/// The whole chain on the multitrack (the hits found on the sum, the
/// render of every mic): the default settings render byte for byte what
/// 1.10 renders.
#[test]
fn the_default_render_is_1_10s_byte_for_byte() {
    let (h, _) = played(0.0);
    let m = mics(&h, 34.0);
    let g = sum(&m);
    let hits = warp::detect(&g, RATE, Source::Drums, 0.5);
    let qq = q(1.0, 1.0);
    let lv = levels(&g, &hits, RATE);
    let new = moves(&hits, 0.0, &tm(), &qq, &Opts::default(), &[], &lv);
    let old = crate::groove::moves(&hits, 0.0, &tm(), &qq);
    assert_eq!(new, old);
    let pn = warp::plan(&g, RATE, &warp_of(&hits, &new, g.len()));
    let po = warp::plan(&g, RATE, &warp_of(&hits, &old, g.len()));
    for x in &m {
        let (a, b) = (warp::render(x, &pn), warp::render(x, &po));
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }
}

/// ONLY OFF BY 20 ms: the hits closer than that do not move, and their
/// sound (from the cut before each to the crossfade before the next) is
/// the recording sample for sample on every mic; the far ones moved by
/// STRENGTH.
#[test]
fn the_dead_zone_leaves_those_hits_sample_identical() {
    let (h, _) = played(0.0);
    let m = mics(&h, 34.0);
    let g = sum(&m);
    let hits = warp::detect(&g, RATE, Source::Drums, 0.5);
    let o = Opts {
        dead_ms: 20.0,
        flam_ms: 0.0,
        ..Opts::default()
    };
    let qq = q(0.75, 1.0);
    let lv = levels(&g, &hits, RATE);
    let mv = moves(&hits, 0.0, &tm(), &qq, &o, &[], &lv);
    let t = targets(&hits, 0.0, &tm(), &qq, &o, &[]);
    let (mut still, mut moved) = (0, 0);
    for (i, x) in t.iter().enumerate() {
        let d = x.unwrap().1;
        if d.abs() <= 20.0 * RATE as f64 / 1000.0 {
            assert_eq!(mv[i], 0);
            still += 1;
        } else {
            assert_eq!(mv[i], (d * 0.75).round() as i64);
            moved += 1;
        }
    }
    assert!(still > 40 && moved > 20, "{still} still, {moved} moved");
    let w = warp_of(&hits, &mv, g.len());
    let p = warp::plan(&g, RATE, &w);
    let mut checked = 0;
    for x in &m {
        let y = warp::render(x, &p);
        for i in 0..hits.len() {
            if p.moves[i] != 0 {
                continue;
            }
            // From the hit to where the next edit's crossfade starts.
            let a = hits[i] as usize;
            let b = p
                .pieces
                .iter()
                .filter(|q| q.at > a as i64)
                .map(|q| (q.at - q.xf as i64).max(0) as usize)
                .min()
                .unwrap_or(g.len())
                .min(g.len());
            if b <= a {
                continue;
            }
            assert!(
                (a..b).all(|k| y[k].to_bits() == x[k].to_bits()),
                "hit {i} at {a} changed"
            );
            checked += 1;
        }
    }
    report(
        "dead zone",
        format!(
            "{still} hits stayed sample for sample on every mic ({checked} checks), {moved} moved"
        ),
    );
}

/// LOCAL GROOVE keeps a section's steady offset: the half played 35 ms
/// ahead stays about 35 ms ahead while its spread and its bad hits come
/// in; GRID would pull it onto the grid.
#[test]
fn local_groove_keeps_a_sections_offset() {
    let (h, truth) = played(0.0);
    let m = mics(&h, 34.0);
    let g = sum(&m);
    let hits = warp::detect(&g, RATE, Source::Drums, 0.5);
    let lv = levels(&g, &hits, RATE);
    let run = |r: Reference| {
        let o = Opts {
            reference: r,
            bars: 4.0,
            flam_ms: 0.0,
            ..Opts::default()
        };
        let mv = moves(&hits, 0.0, &tm(), &q(1.0, 1.0), &o, &[], &lv);
        let p = warp::plan(&g, RATE, &warp_of(&hits, &mv, g.len()));
        offsets_after(&warp::render(&g, &p), &truth)
    };
    let before = offsets_after(&g, &truth);
    let local = run(Reference::Local);
    let grid = run(Reference::Grid);
    let spread = |v: &[f64]| {
        let m = mean(v);
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    };
    let (b2, l2, g2) = (&before[70..], &local[70..], &grid[70..]);
    report(
        "local groove",
        format!(
            "second half before {:+.1} ms (spread {:.1}), local groove {:+.1} ms (spread {:.1}), grid {:+.1} ms",
            mean(b2),
            spread(b2),
            mean(l2),
            spread(l2),
            mean(g2)
        ),
    );
    assert!((mean(l2) + 35.0).abs() < 4.0, "the section stays ahead");
    assert!(spread(l2) < spread(b2) * 0.5, "the spread comes in");
    assert!(mean(g2).abs() < 3.0, "GRID puts it on the grid");
    // The first half (on time) stays on time either way.
    assert!(mean(&local[..60]).abs() < 4.0);
}

/// FLAM GUARD: a grace note 50 ms before its main stroke moves with it,
/// timed by the main stroke (the louder), so its spacing is kept; with
/// the guard off the two are pulled to the same line.
#[test]
fn flams_keep_their_spacing() {
    let (h, _) = played(0.050);
    let m = mics(&h, 34.0);
    let g = sum(&m);
    let hits = warp::detect(&g, RATE, Source::Drums, 0.5);
    let lv = levels(&g, &hits, RATE);
    let o = Opts {
        reference: Reference::Grid,
        flam_ms: 60.0,
        ..Opts::default()
    };
    let qq = q(1.0, 1.0);
    let mv = moves(&hits, 0.0, &tm(), &qq, &o, &[], &lv);
    let lead = leaders(&hits, &lv, (0.060 * RATE as f64) as u64);
    let mut pairs = 0;
    for i in 0..hits.len() {
        if lead[i] != i {
            assert_eq!(mv[i], mv[lead[i]], "the grace note moves with its hit");
            assert!(lv[lead[i]] > lv[i]);
            pairs += 1;
        }
    }
    assert!(pairs >= 14, "{pairs} flams");
    let p = warp::plan(&g, RATE, &warp_of(&hits, &mv, g.len()));
    let y = warp::render(&g, &p);
    let after = warp::detect(&y, RATE, Source::Drums, 0.5);
    assert_eq!(after.len(), hits.len(), "no hit lost or doubled");
    let mut worst = 0i64;
    for i in 0..hits.len().saturating_sub(1) {
        if lead[i + 1] == i + 1 && lead[i] == i + 1 {
            assert_eq!(p.moves[i], p.moves[i + 1], "rendered as one");
            let was = hits[i + 1] as i64 - hits[i] as i64;
            let now = after[i + 1] as i64 - after[i] as i64;
            worst = worst.max((was - now).abs());
        }
    }
    report(
        "flams",
        format!("{pairs} flams, spacing found again within {worst} frames"),
    );
    assert!(worst <= 12, "flam spacing off by {worst} frames");
    let off = Opts { flam_ms: 0.0, ..o };
    let mv0 = moves(&hits, 0.0, &tm(), &qq, &off, &[], &lv);
    assert_ne!(
        mv, mv0,
        "without the guard the grace notes go their own way"
    );
}

/// The lag of `b` against `a` (frames, -240..240) by cross-correlation
/// over `r`.
fn lag(a: &[f32], b: &[f32], r: (usize, usize)) -> i64 {
    let mut best = (f64::MIN, 0);
    for l in -240i64..=240 {
        let mut s = 0.0f64;
        for i in r.0..r.1 {
            let j = i as i64 + l;
            if j >= 0 && (j as usize) < b.len() {
                s += a[i] as f64 * b[j as usize] as f64;
            }
        }
        if s > best.0 {
            best = (s, l);
        }
    }
    best.1
}

/// Print the edits whose level or step stands out (with --nocapture).
fn diagnose(x: &[f32], y: &[f32], p: &warp::Plan) {
    let rms = |v: &[f32]| {
        (v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
    };
    let mut prev_d = 0;
    for q in &p.pieces {
        let (a, b) = ((q.at - q.xf as i64).max(0) as usize, q.at.max(0) as usize);
        let pd = prev_d;
        prev_d = q.d;
        if b <= a + 2 || b >= y.len() {
            continue;
        }
        let len = b - a;
        let si = (a as i64 - q.d).max(0) as usize;
        let so = (a as i64 - pd).max(0) as usize;
        let (ry, ri, ro) = (rms(&y[a..b]), rms(&x[si..si + len]), rms(&x[so..so + len]));
        let lo = ri.min(ro);
        if lo > 1e-4 && ry < lo * 0.6 {
            println!(
                "quant2: dip at {a}..{b} (in d {} out d {pd}): {:.1} dB under",
                q.d,
                20.0 * (ry / lo).log10()
            );
        }
    }
}

/// Nothing clicks, nothing dips, the mics keep their phase: FIX THE WORST
/// (local groove, over 20 ms, 75 %, window 50 %) on all four mics.
#[test]
fn fix_the_worst_is_clean_and_keeps_the_phase() {
    use crate::warp::tests as wt;
    // A flam 42 ms before (inside FLAM GUARD's 45 ms; a grace note
    // further ahead is a hit of its own, see HAND PERCUSSION's 60 ms).
    let (h, truth) = played(0.042);
    let m = mics(&h, 34.0);
    let g = sum(&m);
    let hits = warp::detect(&g, RATE, Source::Drums, 0.5);
    let lv = levels(&g, &hits, RATE);
    let pr = &builtin()[0];
    assert_eq!(pr.name, "FIX THE WORST");
    let o = Opts {
        reference: pr.reference,
        dead_ms: pr.dead_ms,
        bars: pr.bars,
        flam_ms: pr.flam_ms,
    };
    let qq = q(pr.strength / 100.0, pr.window / 100.0);
    let mv = moves(&hits, 0.0, &tm(), &qq, &o, &[], &lv);
    let p = warp::plan(&g, RATE, &warp_of(&hits, &mv, g.len()));
    let mut worst = (0.0f32, f64::MIN, 0.0f64);
    let mut flux = f64::MIN;
    let ys: Vec<Vec<f32>> = m.iter().map(|x| warp::render(x, &p)).collect();
    for (k, (x, y)) in m.iter().zip(&ys).enumerate() {
        let c = wt::clean(x, y, &p);
        report(
            "fix the worst",
            format!("mic {k}: {c:?}, flux {:+.1}", wt::flux_at_edits(x, y, &p)),
        );
        diagnose(x, y, &p);
        worst.0 = worst.0.max(c.0);
        worst.1 = worst.1.max(c.1);
        if c.2.abs() > worst.2.abs() {
            worst.2 = c.2;
        }
        flux = flux.max(wt::flux_at_edits(x, y, &p));
    }
    // The control: 1.10's GRID at 100 % on the same mics.
    let mv1 = crate::groove::moves(&hits, 0.0, &tm(), &q(1.0, 1.0));
    let p1 = warp::plan(&g, RATE, &warp_of(&hits, &mv1, g.len()));
    let (mut dip1, mut flux1) = (0.0f64, f64::MIN);
    for (k, x) in m.iter().enumerate() {
        let y = warp::render(x, &p1);
        let c = wt::clean(x, &y, &p1);
        let f = wt::flux_at_edits(x, &y, &p1);
        report("grid 100 % (1.10)", format!("mic {k}: {c:?}, flux {f:+.1}"));
        dip1 = dip1.min(c.2);
        flux1 = flux1.max(f);
    }
    let mut lagw = 0;
    for (hi, a) in hits.iter().enumerate() {
        let o = (*a as i64 + mv[hi]).max(0) as usize;
        let a = *a as usize;
        if a + 2400 >= g.len() || o + 2400 >= g.len() {
            continue;
        }
        for k in 1..4 {
            let before = lag(&m[0], &m[k], (a, a + 2400));
            let after = lag(&ys[0], &ys[k], (o, o + 2400));
            lagw = lagw.max((before - after).abs());
        }
    }
    let moved = mv.iter().filter(|x| **x != 0).count();
    let fixed = offsets_after(&warp::render(&g, &p), &truth);
    let bad_before = truth.iter().filter(|t| t.1 > 30.0).count();
    let bad_after = fixed
        .iter()
        .enumerate()
        .filter(|(i, x)| {
            let local = if *i >= 64 { -35.0 } else { 0.0 };
            (*x - local).abs() > 25.0
        })
        .count();
    for (i, x) in fixed.iter().enumerate() {
        let local = if i >= 64 { -35.0 } else { 0.0 };
        if (*x - local).abs() > 25.0 {
            report(
                "fix the worst",
                format!("hit {i}: played {:+.1} ms, after {x:+.1} ms", truth[i].1),
            );
        }
    }
    report(
        "fix the worst",
        format!(
            "{moved} of {} hits moved, {} joins; worst step {:.2}x, high band {:+.1} dB, level {:+.2} dB, flux {flux:+.1} dB, phase change {lagw} frames; hits over 30 ms off before {bad_before}, more than 25 ms from the section's pulse after {bad_after}",
            hits.len(),
            p.pieces.len(),
            worst.0,
            worst.1,
            worst.2
        ),
    );
    // No jump and no click at any join. The level and the spectral flux
    // over a join of two ringing, nearly pure tones (a conga) depend on
    // their phases: there they are held to what 1.10's render of the
    // same mics does (the joins are the same engine's).
    assert!(worst.0 <= wt::STEP_MAX, "{worst:?}");
    assert!(worst.1 <= wt::HF_MAX, "{worst:?}");
    assert!(
        worst.2 <= 3.0 && worst.2 >= dip1 - 1.0,
        "{worst:?} against {dip1}"
    );
    assert!(
        flux <= flux1.max(wt::FLUX_MAX) + 1.0,
        "{flux} against {flux1}"
    );
    assert_eq!(lagw, 0, "the mics keep their phase");
    assert!(
        moved > 0 && moved < hits.len() / 2,
        "only the worst move: {moved}"
    );
    assert_eq!(bad_after, 0, "the worst are fixed");
}

/// TRACK: the hits go to the reference's hits; one with no reference hit
/// in the window stays.
#[test]
fn a_reference_track_is_followed() {
    let t = tm();
    let qq = q(1.0, 0.5);
    let o = Opts {
        reference: Reference::Track,
        flam_ms: 0.0,
        ..Opts::default()
    };
    // The reference plays 20 ms late on the eighths, but not around 3 s.
    let refs: Vec<f64> = (0..16u64)
        .filter(|k| *k != 8)
        .map(|k| (48_000 + k * 12_000 + 960) as f64)
        .collect();
    let hits: Vec<u64> = (0..16u64).map(|k| 48_000 + k * 12_000 + 240).collect();
    let lv = vec![1.0; hits.len()];
    let mv = moves(&hits, 0.0, &t, &qq, &o, &refs, &lv);
    for (i, m) in mv.iter().enumerate() {
        if i == 8 {
            assert_eq!(*m, 0, "no reference hit near");
        } else {
            assert_eq!(*m, 720, "15 ms later onto the reference");
        }
    }
    let e = errors(&hits, 0.0, &t, &qq, &o, &refs, &lv);
    assert!(e[8].is_none());
    assert!(
        (e[0].unwrap() + 15.0).abs() < 0.01,
        "15 ms early: {:?}",
        e[0]
    );
}

/// The timing check: grades, the summary, the sections and the table.
#[test]
fn the_timing_check_summary_and_report() {
    assert_eq!(
        (grade(5.0), grade(-12.0), grade(25.0), grade(-31.0)),
        (0, 1, 2, 3)
    );
    let s = Stats::of([1.0, -2.0, 3.0, 25.0, -40.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    assert_eq!(s.hits, 10);
    assert_eq!(s.p50, 7.0);
    assert_eq!(s.p90, 25.0);
    assert!((s.over20 - 0.2).abs() < 1e-9 && (s.over30 - 0.1).abs() < 1e-9);
    assert!(s.line().starts_with("10 HITS · P50 7 MS"));
    let mut p = Project::new("t");
    assert_eq!(sections(&p, 0.0, 8.0)[0].name, "ALL");
    p.songs = vec![
        crate::model::Song {
            id: 1,
            name: "ONE".into(),
            start: 0.0,
            end: 16.0,
            key: String::new(),
            color: 0,
        },
        crate::model::Song {
            id: 2,
            name: "TWO".into(),
            start: 16.0,
            end: 40.0,
            key: String::new(),
            color: 0,
        },
    ];
    let v = sections(&p, 8.0, 100.0);
    assert_eq!(v.len(), 2);
    assert_eq!((v[0].start, v[0].end, v[1].end), (8.0, 16.0, 40.0));
    let t = table(&[("ONE".into(), s)]);
    assert!(t.starts_with("| song | hits | p50 | p90 | >20 ms | >30 ms |\n|---|"));
    assert!(
        t.contains("| ONE | 10 | 7.0 ms | 25.0 ms | 20 % | 10 % |"),
        "{t}"
    );
}

/// The presets: the five, CUSTOM for a changed value, and the user's
/// own kept in the config.
#[test]
fn presets_match_and_save() {
    let b = builtin();
    let names: Vec<&str> = b.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "FIX THE WORST",
            "TIGHTEN",
            "HAND PERCUSSION",
            "HUMAN",
            "ON THE GRID"
        ]
    );
    assert_eq!(b[2].flam_ms, 60.0);
    assert_eq!(matching(&b, &b[2]), Some(2));
    let mut c = b[0].clone();
    c.strength = 74.0;
    assert_eq!(matching(&b, &c), None, "CUSTOM");
    let dir = crate::tempofrom::tests::tmp("presets");
    let path = dir.join("quantize-presets.json");
    c.name = "  my congas ".into();
    save_preset_in(&path, &c).unwrap();
    let u = user_presets_in(&path);
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].name, "MY CONGAS");
    c.strength = 50.0;
    save_preset_in(&path, &c).unwrap();
    assert_eq!(user_presets_in(&path)[0].strength, 50.0, "replaced");
    assert!(save_preset_in(&path, &b[0]).is_err(), "a built-in name");
    let _ = std::fs::remove_dir_all(dir);
}
