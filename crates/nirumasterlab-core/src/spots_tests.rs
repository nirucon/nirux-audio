//! Tests of the problem spots: generated mixes with problems planted at
//! known times (never recordings).
use super::*;
use crate::analysis::butterworth4;

const RATE: u32 = 48_000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

/// Band-limited noise (4th order Butterworth band).
fn band_noise(n: usize, band: (f32, f32), seed: u64) -> Vec<f32> {
    let mut g = Rng(seed);
    let sr = RATE as f32;
    let mut hp = butterworth4(sr, band.0, true);
    let mut lp = butterworth4(sr, band.1, false);
    (0..n)
        .map(|_| cascade(&mut lp, cascade(&mut hp, g.next() as f64)) as f32)
        .collect()
}

/// What to plant into the mix.
#[derive(Default, Clone, Copy)]
struct Plant {
    double_kicks: Option<(f64, f64)>,
    harsh: Option<(f64, f64)>,
    anti_phase: Option<(f64, f64)>,
    inverted: Option<(f64, f64)>,
    sibilance: Option<[f64; 3]>,
    clip: Option<(f64, f64)>,
    quiet: Option<(f64, f64)>,
}

/// A metal-like mix: kick on the beat (sixteenths while double kicks are
/// planted), bass, a distorted chord, snare and hats, wide guitar noise.
fn mix(secs: f64, plant: Plant) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE as f64) as usize;
    let sr = RATE as f64;
    let mut g = Rng(0x2545_f491_4f6c_dd1d);
    let wide_l = band_noise(n, (300.0, 7000.0), 11);
    let wide_r = band_noise(n, (300.0, 7000.0), 12);
    let hat = band_noise(n, (7000.0, 14000.0), 13);
    let harsh = band_noise(n, (2500.0, 5000.0), 14);
    let sib = band_noise(n, (5500.0, 8500.0), 15);
    let anti = band_noise(n, (200.0, 4000.0), 16);
    let inside = |r: Option<(f64, f64)>, t: f64| r.is_some_and(|(a, b)| t >= a && t < b);
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    for i in 0..n {
        let t = i as f64 / sr;
        let double = inside(plant.double_kicks, t);
        // Kick: on the beat (0.5 s), sixteenths when double.
        let step = if double { 0.125 } else { 0.5 };
        let kt = t % step;
        let ka = if double { 0.55 } else { 0.38 };
        let kick = ka * (-kt / 0.11).exp() * (2.0 * std::f64::consts::PI * 70.0 * kt).sin();
        // Bass and a distorted chord.
        let ph = 2.0 * std::f64::consts::PI * t;
        let bass = 0.10 * ((ph * 82.4).sin() + 0.4 * (ph * 164.8).sin() + 0.2 * (ph * 247.2).sin());
        let chord = 0.07
            * (3.0 * ((ph * 110.0).sin() + (ph * 164.8).sin() + 0.7 * (ph * 220.0).sin())).tanh();
        // Snare on 2 and 4, hats on eighths.
        let st = (t + 0.5) % 1.0;
        let snare = 0.20 * (-st / 0.07).exp() * g.next() as f64;
        let ht = t % 0.25;
        let hats = 0.6 * (-ht / 0.02).exp() * hat[i] as f64;
        let mono = (kick + bass + chord + snare + hats) as f32;
        let mut a = mono + 0.5 * wide_l[i];
        let mut b = mono + 0.5 * wide_r[i];
        if inside(plant.harsh, t) {
            a += 1.2 * harsh[i];
            b += 1.2 * harsh[i];
        }
        if inside(plant.anti_phase, t) {
            a += 1.0 * anti[i];
            b -= 1.0 * anti[i];
        }
        if let Some(times) = plant.sibilance {
            for s in times {
                let d = t - s;
                if (0.0..0.12).contains(&d) {
                    let env = (std::f64::consts::PI * d / 0.12).sin() as f32;
                    a += 2.5 * env * sib[i];
                    b += 2.5 * env * sib[i];
                }
            }
        }
        if inside(plant.quiet, t) {
            a *= 0.06;
            b *= 0.06;
        }
        if inside(plant.inverted, t) {
            b = -b;
        }
        l[i] = a * 0.3;
        r[i] = b * 0.3;
    }
    if let Some((s, e)) = plant.clip {
        for i in (s * sr) as usize..(e * sr) as usize {
            l[i] = (l[i] * 8.0).clamp(-1.0, 1.0);
            r[i] = (r[i] * 8.0).clamp(-1.0, 1.0);
        }
    }
    (l, r)
}

fn planted() -> Plant {
    Plant {
        double_kicks: Some((20.0, 30.0)),
        harsh: Some((40.0, 48.0)),
        anti_phase: Some((55.0, 58.0)),
        sibilance: Some([64.0, 64.8, 65.6]),
        clip: Some((75.0, 75.5)),
        ..Default::default()
    }
}

fn of(spots: &[Spot], k: SpotKind) -> Vec<&Spot> {
    spots.iter().filter(|s| s.kind == k).collect()
}

fn near(spot: &Spot, a: f64, b: f64, tol: f64) -> bool {
    (spot.start - a).abs() <= tol && (spot.end - b).abs() <= tol
}

#[test]
fn spots_finds_every_planted_problem_at_its_time() {
    let (l, r) = mix(85.0, planted());
    let spots = find(&l, &r, RATE);
    for s in &spots {
        eprintln!("{:?} {}", s.kind, s.line());
    }
    let boom = of(&spots, SpotKind::Boom);
    assert_eq!(boom.len(), 1, "{spots:?}");
    assert!(near(boom[0], 20.0, 30.0, 0.8), "{:?}", boom[0]);
    assert!(boom[0].value > 3.0 && boom[0].value < 20.0, "{:?}", boom[0]);
    let harsh = of(&spots, SpotKind::Harsh);
    assert_eq!(harsh.len(), 1, "{spots:?}");
    assert!(near(harsh[0], 40.0, 48.0, 0.6), "{:?}", harsh[0]);
    assert!(harsh[0].value > 3.0 && harsh[0].value < 20.0);
    let phase = of(&spots, SpotKind::Phase);
    assert_eq!(phase.len(), 1, "{spots:?}");
    assert!(near(phase[0], 55.0, 58.0, 0.5), "{:?}", phase[0]);
    assert!(phase[0].value < -0.3 && !phase[0].lows, "{:?}", phase[0]);
    assert_eq!(phase[0].fix().unwrap().kind, FixKind::Narrow);
    let sib = of(&spots, SpotKind::Sibilance);
    assert_eq!(sib.len(), 1, "{spots:?}");
    assert!(near(sib[0], 64.0, 65.72, 0.3), "{:?}", sib[0]);
    assert!(sib[0].value > 6.0 && sib[0].value < 40.0);
    let clip = of(&spots, SpotKind::Clipping);
    assert_eq!(clip.len(), 1, "{spots:?}");
    assert!(near(clip[0], 75.0, 75.5, 0.2), "{:?}", clip[0]);
    assert!(clip[0].value > 100.0);
    // Clipping and phase first.
    assert_eq!(spots[0].kind, SpotKind::Clipping);
    assert_eq!(spots[1].kind, SpotKind::Phase);
    // Nothing else: every spot overlaps a planted problem (the clipped
    // stretch is also 12 dB louder: a level jump there is right).
    let zones = [
        (20.0, 30.0),
        (40.0, 48.0),
        (55.0, 58.0),
        (64.0, 65.8),
        (75.0, 75.5),
    ];
    for s in &spots {
        assert!(
            zones
                .iter()
                .any(|&(a, b)| s.start < b + 1.0 && s.end > a - 1.0),
            "a false alarm: {s:?}"
        );
    }
    // Plain words with the times.
    assert!(boom[0].line().starts_with("0:"), "{}", boom[0].line());
    assert!(boom[0].line().contains("lows (60 to 250 Hz) pile up"));
}

#[test]
fn spots_clean_mixes_have_none() {
    let (l, r) = mix(60.0, Plant::default());
    let spots = find(&l, &r, RATE);
    assert!(spots.is_empty(), "{spots:?}");
    // Silence and a plain sine have none either.
    let z = vec![0.0f32; RATE as usize * 5];
    assert!(find(&z, &z, RATE).is_empty());
    let (tl, tr) = crate::presets::test_mix(RATE as f32, 40.0);
    assert!(
        find(&tl, &tr, RATE).is_empty(),
        "{:?}",
        find(&tl, &tr, RATE)
    );
    let s: Vec<f32> = (0..RATE as usize * 10)
        .map(|i| 0.3 * (i as f32 * 0.05).sin())
        .collect();
    assert!(find(&s, &s, RATE).is_empty(), "{:?}", find(&s, &s, RATE));
}

#[test]
fn spots_quiet_passages_and_inverted_channels() {
    let (l, r) = mix(
        60.0,
        Plant {
            quiet: Some((20.0, 30.0)),
            inverted: Some((40.0, 43.0)),
            ..Default::default()
        },
    );
    let spots = find(&l, &r, RATE);
    let q = of(&spots, SpotKind::Quiet);
    assert_eq!(q.len(), 1, "{spots:?}");
    assert!(near(q[0], 20.0, 30.0, 0.5), "{:?}", q[0]);
    assert!(q[0].value > 18.0 && q[0].value < 40.0);
    assert_eq!(q[0].fix().unwrap().kind, FixKind::Gain);
    let p = of(&spots, SpotKind::Phase);
    assert_eq!(p.len(), 1, "{spots:?}");
    assert!(p[0].value < -0.85, "{:?}", p[0]);
    let f = p[0].fix().unwrap();
    assert_eq!(f.kind, FixKind::Flip);
    // Flipping fixes it.
    let (mut fl, mut fr) = (l.clone(), r.clone());
    apply(&mut fl, &mut fr, RATE, &[f]);
    let after = find(&fl, &fr, RATE);
    assert!(of(&after, SpotKind::Phase).is_empty(), "{after:?}");
    // The jump back out of the quiet passage is a decision without a fix.
    for j in of(&spots, SpotKind::Jump) {
        assert!(j.fix().is_none());
        assert!(j.start > 29.0 && j.start < 31.0, "{j:?}");
    }
}

/// The mean of a lane over a range (seconds).
fn mean_over(p: &Profile, lane: &[f32], step: usize, a: f64, b: f64) -> f32 {
    let at = |t: f64| (t * p.rate as f64) as usize / step;
    let v: Vec<f32> = lane[at(a)..at(b).min(lane.len())]
        .iter()
        .copied()
        .filter(|x| x.is_finite())
        .collect();
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

#[test]
fn spots_fixes_reduce_the_problems_and_leave_the_rest() {
    let (l, r) = mix(85.0, planted());
    let spots = find(&l, &r, RATE);
    let fixes: Vec<SpotFix> = spots.iter().filter_map(Spot::fix).collect();
    assert!(fixes.len() >= 5, "{fixes:?}");
    let (mut fl, mut fr) = (l.clone(), r.clone());
    apply(&mut fl, &mut fr, RATE, &fixes);
    let before = measure(&l, &r, RATE);
    let after = measure(&fl, &fr, RATE);
    // The lows of the double kicks: down by at least 2 dB, near the norm.
    let lb = mean_over(&before, &before.low_excess(), before.hop, 21.0, 29.0);
    let la = mean_over(&after, &after.low_excess(), after.hop, 21.0, 29.0);
    eprintln!("lows {lb:.2} -> {la:.2}");
    assert!(lb - la > 2.0 && la < 2.5, "{lb} {la}");
    let hb = mean_over(&before, &before.harsh_excess(), before.hop, 41.0, 47.0);
    let ha = mean_over(&after, &after.harsh_excess(), after.hop, 41.0, 47.0);
    eprintln!("harsh {hb:.2} -> {ha:.2}");
    assert!(hb - ha > 2.0 && ha < 2.5, "{hb} {ha}");
    let (cb, _) = before.correlations();
    let (ca, _) = after.correlations();
    let pb = mean_over(&before, &cb, before.hop, 55.5, 57.5);
    let pa = mean_over(&after, &ca, after.hop, 55.5, 57.5);
    eprintln!("phase {pb:.2} -> {pa:.2}");
    assert!(pa > 0.0 && pa - pb > 0.4, "{pb} {pa}");
    let worst = |p: &Profile, a: f64, b: f64| {
        let ex = p.sib_excess();
        let at = |t: f64| (t * RATE as f64) as usize / p.win;
        ex[at(a)..at(b)]
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f32::MIN, f32::max)
    };
    let (sb, sa) = (worst(&before, 63.9, 65.8), worst(&after, 63.9, 65.8));
    eprintln!("sibilance {sb:.2} -> {sa:.2}");
    assert!(sb - sa > 3.0, "{sb} {sa}");
    let left = find(&fl, &fr, RATE);
    for k in [
        SpotKind::Boom,
        SpotKind::Harsh,
        SpotKind::Phase,
        SpotKind::Clipping,
    ] {
        assert!(of(&left, k).is_empty(), "{k:?} left: {left:?}");
    }
    // Outside every fix and its ramps: the mix bit for bit; a stretch in
    // between within 0.5 dB (it is exact).
    let inside = |i: usize| {
        let t = i as f64 / RATE as f64;
        fixes
            .iter()
            .any(|f| t >= f.start - RAMP - 0.001 && t <= f.end + RAMP + 0.001)
    };
    let mut same = 0usize;
    for i in 0..l.len() {
        if !inside(i) {
            assert_eq!((l[i], r[i]), (fl[i], fr[i]), "frame {i}");
            same += 1;
        }
    }
    assert!(same > l.len() / 2);
    let rms = |x: &[f32]| x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>().sqrt();
    let (a, b) = (5 * RATE as usize, 15 * RATE as usize);
    let d = 20.0 * (rms(&fl[a..b]) / rms(&l[a..b])).log10();
    assert!(d.abs() < 0.5, "{d}");
    // The whole song's lows thin out only by the passage's share.
    let (lw0, lw1) = (
        mean_over(
            &before,
            &before.balance(&before.low, 10),
            before.hop,
            0.0,
            85.0,
        ),
        mean_over(&after, &after.balance(&after.low, 10), after.hop, 0.0, 85.0),
    );
    assert!((lw0 - lw1).abs() < 0.8, "{lw0} {lw1}");
}

#[test]
fn spots_fixes_do_not_click() {
    // Each fix where its problem is (so the band fixes really cut).
    let (pl, pr) = mix(85.0, planted());
    let (il, ir) = mix(
        50.0,
        Plant {
            inverted: Some((40.0, 43.0)),
            ..Default::default()
        },
    );
    for kind in FixKind::ALL {
        let (l, r) = if kind == FixKind::Flip {
            (&il, &ir)
        } else {
            (&pl, &pr)
        };
        let (start, end, amount) = match kind {
            FixKind::Lows => (20.0, 30.0, 6.0),
            FixKind::Harsh => (40.0, 48.0, 5.0),
            FixKind::DeEss => (63.8, 65.9, 9.0),
            FixKind::Mono => (55.0, 58.0, 200.0),
            FixKind::Narrow => (55.0, 58.0, 9.0),
            FixKind::Flip => (40.0, 43.0, 0.0),
            FixKind::Gain => (10.0, 14.0, 6.0),
            FixKind::Restore => (75.0, 75.5, 60.0),
        };
        let fix = SpotFix {
            kind,
            start,
            end,
            amount,
        };
        let (mut fl, mut fr) = (l.clone(), r.clone());
        apply(&mut fl, &mut fr, RATE, std::slice::from_ref(&fix));
        let a = ((start - RAMP) * RATE as f64) as usize - 10;
        let b = ((end + RAMP) * RATE as f64) as usize + 10;
        let mut changed = 0.0f64;
        for (x, y) in [(l, &fl), (r, &fr)] {
            // No step in the difference, none at the edges, no DC.
            let d: Vec<f32> = (a..b).map(|i| y[i] - x[i]).collect();
            changed += d.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            assert!(d[0].abs() < 1e-6 && d[d.len() - 1].abs() < 1e-6, "{kind:?}");
            let mx = (a..b).map(|i| (x[i] - x[i - 1]).abs()).fold(0.0, f32::max);
            let my = (a..b).map(|i| (y[i] - y[i - 1]).abs()).fold(0.0, f32::max);
            // Gain lifts and Restore redraws the peaks: steeper on purpose.
            if !matches!(kind, FixKind::Gain | FixKind::Restore) {
                assert!(my <= mx * 1.25 + 1e-3, "{kind:?}: {my} > {mx}");
            }
            if matches!(kind, FixKind::Lows | FixKind::Mono) {
                let step = d
                    .windows(2)
                    .map(|w| (w[1] - w[0]).abs())
                    .fold(0.0, f32::max);
                assert!(step < 0.03, "{kind:?}: step {step}");
            }
            let mean = d.iter().map(|v| *v as f64).sum::<f64>() / d.len() as f64;
            if !matches!(kind, FixKind::Restore | FixKind::Gain | FixKind::Flip) {
                assert!(mean.abs() < 2e-4, "{kind:?}: DC {mean}");
            }
            // No spectral flux spike at the ramps: the 5 ms energy of the
            // high frequencies (the first difference) never jumps up.
            let hf = |v: &[f32], i: usize| -> f64 {
                (i..i + 240)
                    .map(|k| ((v[k] - v[k - 1]) as f64).powi(2))
                    .sum()
            };
            if !matches!(kind, FixKind::Gain | FixKind::Flip) {
                // Restore works on the clipped stretch itself: its ramps only.
                let edges = if kind == FixKind::Restore {
                    vec![start - RAMP, end + RAMP]
                } else {
                    vec![start - RAMP, start, end, end + RAMP]
                };
                for edge in edges {
                    let e = (edge * RATE as f64) as usize;
                    for k in (e - 2400..e + 2400).step_by(240) {
                        let (ex, ey) = (hf(x, k), hf(y, k));
                        assert!(ey <= ex * 1.6 + 1e-6, "{kind:?} at {edge}: {ey} {ex}");
                    }
                }
            }
        }
        assert!(changed > 1e-3, "{kind:?} did nothing");
    }
}

#[test]
fn spots_text_round_trips_and_fixes_cover_their_spots() {
    let f = SpotFix {
        kind: FixKind::Lows,
        start: 72.25,
        end: 91.65,
        amount: 4.0,
    };
    assert_eq!(f.to_text(), "lows 72.25 91.65 4");
    assert_eq!(SpotFix::parse(&f.to_text()), Some(f.clone()));
    assert_eq!(SpotFix::parse("lows 9 3 1"), None);
    assert_eq!(SpotFix::parse("frob 1 3 1"), None);
    for k in FixKind::ALL {
        let g = SpotFix {
            kind: k,
            ..f.clone()
        };
        assert_eq!(SpotFix::parse(&g.to_text()), Some(g.clone()));
        assert!(!g.label().is_empty() && !g.what().contains('\u{2014}'));
    }
    let s = Spot {
        kind: SpotKind::Boom,
        start: 72.5,
        end: 91.4,
        value: 4.0,
        lows: false,
        score: 1.0,
    };
    assert!(s.fix().unwrap().covers(&s));
    assert!(f.covers(&s));
    assert_eq!(f.line(), "Tame lows -4.0 dB here, 1:12.3 to 1:31.7");
}

#[test]
fn spots_analysis_says_where() {
    let (l, r) = mix(85.0, planted());
    let a = crate::analysis::analyze(&l, &r, RATE);
    let hop = a.lanes.hop;
    assert!((hop - 0.1).abs() < 1e-9);
    assert_eq!(a.lanes.tp.len(), l.len().div_ceil(4800));
    assert_eq!(a.lanes.corr.len(), a.lanes.tp.len());
    let ph = a.phase_below(-0.2);
    assert!(!ph.is_empty());
    assert!(
        ph.iter().all(|s| s.start >= 54.5 && s.end <= 58.5),
        "{ph:?}"
    );
    assert!(ph[0].note.starts_with("correlation down to -"), "{ph:?}");
    let cl = a.clipping();
    assert!(
        !cl.is_empty() && cl.iter().all(|s| s.start >= 74.9 && s.end <= 75.6),
        "{cl:?}"
    );
    let tp = a.peaks_over(0.0);
    assert!(
        tp.iter().all(|s| s.start >= 74.9 && s.end <= 75.6),
        "{tp:?}"
    );
    let sib = a.sibilance_over(12.0);
    assert!(
        !sib.is_empty()
            && sib
                .iter()
                .all(|s| (s.start >= 63.9 && s.end <= 65.8) || (s.start >= 74.9 && s.end <= 75.6)),
        "{sib:?}"
    );
    // The lane's true peak is the analysis' true peak.
    let top = a.lanes.tp.iter().copied().fold(f32::MIN, f32::max);
    assert!((top - a.true_peak).abs() < 1e-4, "{top} {}", a.true_peak);
    assert_eq!(
        a.lanes.clipped.iter().map(|&c| c as usize).sum::<usize>(),
        a.clipped_samples
    );
    // A clean mix: nothing.
    let (l, r) = mix(30.0, Plant::default());
    let a = crate::analysis::analyze(&l, &r, RATE);
    assert!(a.phase_below(-0.2).is_empty());
    assert!(a.clipping().is_empty());
    assert!(a.peaks_over(0.0).is_empty());
    assert!(a.dc_over(0.001).is_empty());
}
