use super::*;
use crate::analysis::analyse;
use crate::eq::Eq;
use crate::learn::{Ring, State};
use crate::propose::{propose, Proposal, Target};
use crate::targets::*;
use crate::testkit::{add_sine, bump, shaped};
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as O};

const SR: f32 = 48000.0;

fn target(role: usize, style: usize) -> Target {
    Target::new(role, &builtin_curve(role, style), hp_hz(role, style))
}

/// Noise that follows `role`'s target in `style`, with `extra(f)` dB on top.
fn source(role: usize, style: usize, secs: f32, seed: u32, extra: impl Fn(f32) -> f32) -> Vec<f32> {
    let c = builtin_curve(role, style);
    shaped(SR, secs, seed, -18.0, |f| curve_at(&c, f) + extra(f))
}

fn learn_of(x: &[f32], role: usize, style: usize) -> Proposal {
    let (s, secs) = analyse(x, SR);
    assert!(secs > 5.0);
    propose(&s, &target(role, style), SR)
}

fn show(p: &Proposal) -> String {
    p.bands
        .iter()
        .map(|b| {
            format!(
                "[{} {:.0} Hz {:+.1} dB q{:.2}: {}]",
                TYPE_SHORT[b.kind], b.freq, b.gain, b.q, b.reason
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn near(a: f32, b: f32, oct: f32) -> bool {
    (a / b).log2().abs() <= oct
}

// ------------------------------------------------------------ proposals

#[test]
fn a_source_on_its_target_gets_little_or_nothing() {
    for (role, style) in [
        (ROLE_GUITAR, STYLE_NEUTRAL),
        (ROLE_VOCAL, STYLE_DOOM),
        (ROLE_KICK, STYLE_BLACK_METAL),
        (ROLE_DRONE, STYLE_DARK_AMBIENT),
        (ROLE_MIX_BUS, STYLE_AMBIENT),
    ] {
        let x = source(role, style, 12.0, 1, |_| 0.0);
        let p = learn_of(&x, role, style);
        eprintln!("{} {}: {}", ROLE_IDS[role], STYLE_IDS[style], show(&p));
        assert!(p.bands.len() <= 1, "{}", show(&p));
        assert!(p.bands.iter().all(|b| b.gain.abs() <= 2.5), "{}", show(&p));
    }
}

#[test]
fn mud_at_250_hz_is_cut_with_its_reason() {
    let x = source(ROLE_GUITAR, STYLE_NEUTRAL, 12.0, 2, |f| {
        bump(f, 250.0, 8.0, 0.5)
    });
    let p = learn_of(&x, ROLE_GUITAR, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    let b = p
        .bands
        .iter()
        .find(|b| b.kind == T_BELL && near(b.freq, 250.0, 0.35))
        .unwrap_or_else(|| panic!("no cut near 250 Hz: {}", show(&p)));
    assert!(b.gain <= -3.0 && b.gain >= -8.0, "{}", show(&p));
    assert!(b.reason.starts_with("mud at "), "{}", b.reason);
    assert!(p.bands.len() <= 2, "{}", show(&p));
}

#[test]
fn a_ringing_peak_gets_a_narrow_cut() {
    let mut x = source(ROLE_VOCAL, STYLE_NEUTRAL, 12.0, 3, |_| 0.0);
    add_sine(&mut x, SR, 3100.0, -24.0);
    let p = learn_of(&x, ROLE_VOCAL, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    let b = p
        .bands
        .iter()
        .find(|b| b.kind == T_BELL && near(b.freq, 3100.0, 0.1))
        .unwrap_or_else(|| panic!("no cut at 3.1 kHz: {}", show(&p)));
    assert!(b.q >= 2.5 && b.gain <= -3.0, "{}", show(&p));
    assert_eq!(b.reason, "ringing at 3.1 kHz");
    // Not counted twice as a broad harsh band.
    assert!(
        !p.bands
            .iter()
            .any(|o| o.q < 2.5 && near(o.freq, 3100.0, 0.3)),
        "{}",
        show(&p)
    );
}

#[test]
fn tonal_roles_keep_their_notes() {
    let mut x = source(ROLE_DRONE, STYLE_NEUTRAL, 12.0, 4, |_| 0.0);
    for (f, db) in [
        (55.0, -14.0),
        (110.0, -18.0),
        (165.0, -22.0),
        (220.0, -24.0),
    ] {
        add_sine(&mut x, SR, f, db);
    }
    let p = learn_of(&x, ROLE_DRONE, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    assert!(
        !p.bands.iter().any(|b| b.reason.starts_with("ringing")),
        "{}",
        show(&p)
    );
}

#[test]
fn rumble_gets_a_low_cut_at_the_roles_frequency() {
    let x = source(ROLE_VOCAL, STYLE_NEUTRAL, 12.0, 5, |f| {
        if f < 70.0 {
            24.0
        } else {
            0.0
        }
    });
    let p = learn_of(&x, ROLE_VOCAL, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    let b = &p.bands[0];
    assert!(matches!(b.kind, T_HP12 | T_HP24), "{}", show(&p));
    assert_eq!(b.freq, 80.0);
    assert_eq!(b.reason, "rumble below 80 Hz");
    // Black metal cuts higher.
    let p = learn_of(&x, ROLE_VOCAL, STYLE_BLACK_METAL);
    assert_eq!(p.bands[0].freq, 100.0, "{}", show(&p));
}

#[test]
fn a_dull_top_gets_a_gentle_shelf_up() {
    let x = source(ROLE_ACOUSTIC, STYLE_NEUTRAL, 12.0, 6, |f| {
        if f > 6000.0 {
            -10.0
        } else {
            0.0
        }
    });
    let p = learn_of(&x, ROLE_ACOUSTIC, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    let b = p
        .bands
        .iter()
        .find(|b| b.kind == T_HIGH_SHELF)
        .unwrap_or_else(|| panic!("no shelf: {}", show(&p)));
    assert!(
        b.gain > 1.5 && b.gain <= ROLES[ROLE_ACOUSTIC].boost_cap,
        "{}",
        show(&p)
    );
    assert!(
        b.reason.starts_with("dull above") || b.reason.starts_with("needs air"),
        "{}",
        b.reason
    );
}

#[test]
fn harshness_is_named() {
    let x = source(ROLE_VOCAL, STYLE_NEUTRAL, 12.0, 7, |f| {
        bump(f, 3000.0, 7.0, 0.5)
    });
    let p = learn_of(&x, ROLE_VOCAL, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    assert!(
        p.bands.iter().any(|b| b.gain < -2.0
            && near(b.freq, 3000.0, 0.4)
            && b.reason.starts_with("harsh at")),
        "{}",
        show(&p)
    );
}

#[test]
fn the_style_changes_the_proposal() {
    // A neutral guitar heard as black metal: too much low body.
    let x = source(ROLE_GUITAR, STYLE_NEUTRAL, 12.0, 8, |_| 0.0);
    let bm = learn_of(&x, ROLE_GUITAR, STYLE_BLACK_METAL);
    let doom = learn_of(&x, ROLE_GUITAR, STYLE_DOOM);
    eprintln!("bm {}\ndoom {}", show(&bm), show(&doom));
    assert!(!bm.bands.is_empty() && !doom.bands.is_empty());
    assert_ne!(show(&bm), show(&doom));
    // Black metal takes low end away, doom adds weight or takes top away.
    let low = |p: &Proposal| -> f32 {
        let all: Vec<_> = (0..BANDS).map(|b| p.bands.get(b)).collect();
        let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        p.to_values(&mut v);
        let _ = all;
        let bands: Vec<_> = (0..BANDS).map(|b| eq::effective(&v, b, 1.0)).collect();
        eq::response_db(&bands, SR, 120.0) - eq::response_db(&bands, SR, 2000.0)
    };
    assert!(
        low(&bm) < low(&doom) - 1.0,
        "{} vs {}",
        low(&bm),
        low(&doom)
    );
}

#[test]
fn a_mess_gets_at_most_six_bands_and_two_boosts() {
    let mut x = source(ROLE_GUITAR, STYLE_NEUTRAL, 12.0, 9, |f| {
        bump(f, 250.0, 7.0, 0.4) - bump(f, 900.0, 8.0, 0.4) + bump(f, 3000.0, 6.0, 0.3)
            - bump(f, 1800.0, 7.0, 0.3)
            + if f < 50.0 { 20.0 } else { 0.0 }
            + if f > 9000.0 { 12.0 } else { 0.0 }
    });
    add_sine(&mut x, SR, 1200.0, -26.0);
    add_sine(&mut x, SR, 5200.0, -30.0);
    let p = learn_of(&x, ROLE_GUITAR, STYLE_NEUTRAL);
    eprintln!("{}", show(&p));
    assert!(p.bands.len() <= 6 && p.bands.len() >= 4, "{}", show(&p));
    assert!(
        p.bands
            .iter()
            .filter(|b| has_gain(b.kind) && b.gain > 0.0)
            .count()
            <= 2
    );
    assert!(p.bands.windows(2).all(|w| w[0].freq <= w[1].freq));
    assert!(p
        .bands
        .iter()
        .all(|b| !b.reason.is_empty() && b.gain.abs() <= 10.0));
}

#[test]
fn learning_is_deterministic() {
    let mut x = source(ROLE_SNARE, STYLE_PAGAN, 11.0, 10, |f| {
        bump(f, 500.0, 6.0, 0.5)
    });
    add_sine(&mut x, SR, 900.0, -28.0);
    let a = learn_of(&x, ROLE_SNARE, STYLE_PAGAN);
    let b = learn_of(&x, ROLE_SNARE, STYLE_PAGAN);
    assert_eq!(show(&a), show(&b));
    assert_eq!(
        a.bands
            .iter()
            .map(|b| (b.freq.to_bits(), b.gain.to_bits(), b.q.to_bits()))
            .collect::<Vec<_>>(),
        b.bands
            .iter()
            .map(|b| (b.freq.to_bits(), b.gain.to_bits(), b.q.to_bits()))
            .collect::<Vec<_>>()
    );
    // The offline api gives the same.
    let c = api::learn(&x, &x, SR, "snare", "pagan", "").unwrap();
    assert_eq!(show(&a), show(&c));
    assert!(api::learn(
        &x[..SR as usize],
        &x[..SR as usize],
        SR,
        "snare",
        "pagan",
        ""
    )
    .is_none());
    assert!(api::learn(&x, &x, SR, "tuba", "pagan", "").is_none());
}

#[test]
fn every_role_and_style_proposes_sensibly_on_pink_noise() {
    let x = crate::testkit::pink(SR, 8.0, 11);
    let (s, _) = analyse(&x, SR);
    for r in 0..ROLES.len() {
        for st in 0..STYLE_OWN {
            let p = propose(&s, &target(r, st), SR);
            assert!(p.bands.len() <= 6);
            for b in &p.bands {
                assert!(b.freq >= 20.0 && b.freq <= 20000.0 && b.q >= 0.3 && b.q <= 12.0);
                assert!(
                    b.gain >= -10.0 && b.gain <= 4.0,
                    "{} {}: {}",
                    ROLE_IDS[r],
                    STYLE_IDS[st],
                    show(&p)
                );
            }
        }
    }
}

// ------------------------------------------------------------------ EQ

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn sine(n: usize, f: f32, a: f32) -> Vec<f32> {
    (0..n)
        .map(|i| a * (std::f32::consts::TAU * f * i as f32 / SR).sin())
        .collect()
}

fn run(e: &mut Eq, v: &[f32], spec: Option<&[f32; NB]>, x: &[f32]) -> Vec<f32> {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        e.process(v, spec, a, b);
    }
    l
}

fn one_bell(f: f32, g: f32, q: f32) -> Vec<f32> {
    let mut v = defaults();
    v[band(0, B_TYPE)] = T_BELL as f32;
    v[band(0, B_FREQ)] = f;
    v[band(0, B_GAIN)] = g;
    v[band(0, B_Q)] = q;
    v[MATCH] = 0.0;
    v
}

#[test]
fn a_bell_does_what_it_says_and_amount_scales_it() {
    let x = sine(48000, 1000.0, 0.25);
    for (amount, want) in [(100.0, -6.0), (50.0, -3.0), (0.0, 0.0)] {
        let mut v = one_bell(1000.0, -6.0, 1.0);
        v[AMOUNT] = amount;
        let mut e = Eq::new(SR);
        let y = run(&mut e, &v, None, &x);
        let g = db(rms(&y[24000..])) - db(rms(&x[24000..]));
        assert!((g - want).abs() < 0.1, "{amount}: {g}");
    }
}

#[test]
fn amount_zero_and_bypass_pass_the_input() {
    let x = crate::testkit::pink(SR, 1.0, 12);
    let mut v = one_bell(300.0, 9.0, 1.0);
    v[band(1, B_TYPE)] = T_HP24 as f32;
    v[band(1, B_FREQ)] = 200.0;
    v[AMOUNT] = 0.0;
    let mut e = Eq::new(SR);
    let y = run(&mut e, &v, None, &x);
    let d = db(rms(&y[9600..])) - db(rms(&x[9600..]));
    assert!(d.abs() < 0.2, "{d}");
    let mut v = one_bell(300.0, 9.0, 1.0);
    v[BYPASS] = 1.0;
    let mut e = Eq::new(SR);
    let y = run(&mut e, &v, None, &x);
    assert!(y.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
}

#[test]
fn level_match_keeps_the_loudness_in_a_and_b() {
    let x = crate::testkit::pink(SR, 2.0, 13);
    let (spec, _) = analyse(&x, SR);
    let mut v = one_bell(250.0, -6.0, 0.8);
    v[band(1, B_TYPE)] = T_HIGH_SHELF as f32;
    v[band(1, B_FREQ)] = 6000.0;
    v[band(1, B_GAIN)] = -5.0;
    v[MATCH] = 1.0;
    let mut e = Eq::new(SR);
    let a = run(&mut e, &v, Some(&spec), &x);
    v[BYPASS] = 1.0;
    let b = run(&mut e, &v, Some(&spec), &x);
    let (la, lb) = (db(rms(&a[9600..])), db(rms(&b[9600..])));
    assert!((la - lb).abs() < 1.5, "A {la} B {lb}");
    // Without the match the EQ is quieter.
    v[BYPASS] = 0.0;
    v[MATCH] = 0.0;
    let mut e = Eq::new(SR);
    let c = run(&mut e, &v, Some(&spec), &x);
    assert!(db(rms(&c[9600..])) < lb - 1.5);
}

#[test]
fn switching_bands_and_types_does_not_click() {
    let tone = |i: usize| 0.25 * (std::f32::consts::TAU * 150.0 * i as f32 / SR).sin();
    let click = |s: &[f32]| {
        s.windows(3)
            .fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
    };
    let base = one_bell(160.0, -9.0, 1.0);
    let mut cases: Vec<(&str, Vec<f32>)> = Vec::new();
    let mut off = base.clone();
    off[band(0, B_ON)] = 0.0;
    cases.push(("band off", off));
    let mut hp = base.clone();
    hp[band(0, B_TYPE)] = T_HP24 as f32;
    cases.push(("bell to low cut", hp));
    let mut ab = base.clone();
    ab[BYPASS] = 1.0;
    cases.push(("a/b", ab));
    let mut amt = base.clone();
    amt[AMOUNT] = 0.0;
    cases.push(("amount", amt));
    let mut fr = base.clone();
    fr[band(0, B_FREQ)] = 3000.0;
    cases.push(("frequency", fr));
    for (name, vb) in cases {
        let mut e = Eq::new(SR);
        let mut out = Vec::new();
        let mut i = 0;
        for blk in 0..300 {
            let v = if blk < 150 { &base } else { &vb };
            let mut l: Vec<f32> = (i..i + 256).map(tone).collect();
            let mut r = l.clone();
            e.process(v, None, &mut l, &mut r);
            out.extend_from_slice(&l);
            i += 256;
        }
        let at = 150 * 256;
        let across = click(&out[at - 2..at + 4800]);
        let settled = click(&out[at - 9600..at]);
        eprintln!("{name:16} {across:.5} (settled {settled:.5})");
        assert!(
            across < settled * 1.6 + 0.002,
            "{name}: {across} vs {settled}"
        );
    }
}

#[test]
fn zero_latency_and_no_tail() {
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    let p = NiruSmartEq::new(48000.0, 512, sh);
    assert_eq!(p.latency(), 0);
    assert_eq!(p.tail_samples(), 0);
}

// ---------------------------------------------------------- the plugin

fn ctx(sh: &Shared) -> Context<'_> {
    Context {
        transport: Transport::default(),
        shared: sh,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    }
}

fn wait_for(what: &str, secs: f32, mut f: impl FnMut() -> bool) {
    let t = std::time::Instant::now();
    while !f() {
        assert!(t.elapsed().as_secs_f32() < secs, "waited for {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Play `x` through the plugin while LEARN listens, at a pace the learn
/// thread keeps up with (tests run faster than real time).
fn feed(p: &mut NiruSmartEq, sh: &Shared, x: &[f32]) {
    let c = ctx(sh);
    let mut done = 0usize;
    for chunk in x.chunks(4800) {
        let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
        for (a, b) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
            let v = sh.snapshot();
            p.process(&v, &c, a, b);
        }
        done += chunk.len();
        if !learn::listening(sh) {
            break;
        }
        learn::wake(sh);
        let want = done as f32 / SR - 0.4;
        wait_for("the learn thread", 10.0, || {
            !learn::listening(sh)
                || p.ring().position() as f32 / SR >= done as f32 / SR && {
                    let heard = sh.scope[learn::scope::HEARD].get();
                    heard >= want
                }
        });
    }
}

#[test]
fn learn_keep_and_a_new_role_end_to_end() {
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    sh.set(ROLE, ROLE_GUITAR as f32);
    sh.set(STYLE, STYLE_NEUTRAL as f32);
    let mut p = NiruSmartEq::new(SR, 512, sh.clone());
    let x = source(ROLE_GUITAR, STYLE_NEUTRAL, 18.0, 14, |f| {
        bump(f, 250.0, 8.0, 0.5)
    });
    learn::command(&sh, learn::CMD_START);
    wait_for("listening", 5.0, || learn::listening(&sh));
    feed(&mut p, &sh, &x);
    wait_for("the proposal", 10.0, || {
        learn::read(&sh).is_some_and(|l| l.state == State::Proposed)
    });
    assert!(!learn::listening(&sh));
    let l = learn::read(&sh).unwrap();
    assert!(l.secs >= learn::TARGET_S && l.role == ROLE_GUITAR && l.group == 0);
    let reasons: Vec<String> = (0..BANDS).map(|b| sh.string(S_REASON0 + b)).collect();
    eprintln!("{reasons:?}");
    assert!(
        reasons.iter().any(|r| r.starts_with("mud at")),
        "{reasons:?}"
    );
    assert_eq!(sh.get(AMOUNT), 100.0);
    assert!(ui::lcd_note(&sh).starts_with("PROPOSAL"));
    let before = sh.snapshot();
    // Another style proposes again from what was heard, at once.
    sh.edit(
        STYLE,
        STYLE_BLACK_METAL as f32,
        niruaudio::shared::Gesture::Single,
    );
    learn::wake(&sh);
    wait_for("the new proposal", 5.0, || {
        learn::read(&sh).is_some_and(|l| l.style == STYLE_BLACK_METAL)
    });
    assert_ne!(
        learn::bands_hash(&before),
        learn::bands_hash(&sh.snapshot())
    );
    // Edited by hand: a new role no longer moves the bands.
    sh.edit(band(0, B_FREQ), 123.0, niruaudio::shared::Gesture::Single);
    let edited = sh.snapshot();
    sh.edit(ROLE, ROLE_BASS as f32, niruaudio::shared::Gesture::Single);
    learn::wake(&sh);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        learn::bands_hash(&edited),
        learn::bands_hash(&sh.snapshot())
    );
    // KEEP puts AMOUNT into the bands.
    sh.set(AMOUNT, 50.0);
    let gains: Vec<f32> = (0..BANDS).map(|b| sh.get(band(b, B_GAIN))).collect();
    learn::keep(&sh);
    assert_eq!(learn::read(&sh).unwrap().state, State::Kept);
    assert_eq!(sh.get(AMOUNT), 100.0);
    for (b, g) in gains.iter().enumerate() {
        if sh.get(band(b, B_TYPE)) as usize != T_OFF {
            assert!((sh.get(band(b, B_GAIN)) - g * 0.5).abs() < 1e-4);
        }
    }
    // Saved and loaded with the project.
    let st = niruaudio::plugin::save_state::<NiruSmartEq>(&sh);
    let sh2 = niruaudio::plugin::new_shared::<NiruSmartEq>();
    assert!(niruaudio::plugin::load_state::<NiruSmartEq>(&sh2, &st));
    assert_eq!(learn::read(&sh2), learn::read(&sh));
    assert_eq!(sh2.string(S_REASON0), sh.string(S_REASON0));
}

#[test]
fn stop_early_proposes_and_too_short_says_so() {
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    sh.set(ROLE, ROLE_VOCAL as f32);
    let mut p = NiruSmartEq::new(SR, 512, sh.clone());
    learn::command(&sh, learn::CMD_START);
    wait_for("listening", 5.0, || learn::listening(&sh));
    let x = source(ROLE_VOCAL, STYLE_NEUTRAL, 1.0, 15, |_| 0.0);
    feed(&mut p, &sh, &x);
    learn::command(&sh, learn::CMD_FINISH);
    wait_for("the note", 5.0, || {
        sh.scope[learn::scope::NOTE].get() == learn::NOTE_SHORT
    });
    assert!(learn::read(&sh).is_none());
    learn::command(&sh, learn::CMD_START);
    wait_for("listening", 5.0, || learn::listening(&sh));
    let x = source(ROLE_VOCAL, STYLE_NEUTRAL, 6.0, 16, |f| {
        if f < 60.0 {
            24.0
        } else {
            0.0
        }
    });
    feed(&mut p, &sh, &x);
    learn::command(&sh, learn::CMD_FINISH);
    wait_for("the proposal", 5.0, || learn::read(&sh).is_some());
    assert_eq!(sh.string(S_REASON0), "rumble below 80 Hz");
}

#[test]
fn the_ring_hands_everything_over_and_survives_a_lap() {
    let ring = Ring::new(1024);
    let mut pos = ring.position();
    let mut out = Vec::new();
    let a: Vec<f32> = (0..700).map(|i| i as f32).collect();
    ring.push(&a, &a);
    assert_eq!(ring.read(&mut pos, &mut out), 0);
    assert_eq!(out, a);
    out.clear();
    let b: Vec<f32> = (0..3000).map(|i| i as f32).collect();
    ring.push(&b, &b);
    let lost = ring.read(&mut pos, &mut out);
    assert_eq!(lost, 3000 - 1024);
    assert_eq!(out, b[3000 - 1024..].to_vec());
}

#[test]
fn process_never_allocates_also_while_learning() {
    use std::alloc::{GlobalAlloc, Layout, System};
    struct Counting;
    static ON: AtomicBool = AtomicBool::new(false);
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static MINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            if ON.load(O::Relaxed) && MINE.with(|m| m.get()) {
                COUNT.fetch_add(1, O::Relaxed);
            }
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            if ON.load(O::Relaxed) && MINE.with(|m| m.get()) {
                COUNT.fetch_add(1, O::Relaxed);
            }
            System.dealloc(p, l)
        }
    }
    #[global_allocator]
    static A: Counting = Counting;
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    let mut p = NiruSmartEq::new(SR, 512, sh.clone());
    // Six busy bands, level match with a learned spectrum.
    let x = crate::testkit::pink(SR, 4.0, 17);
    let (spec, _) = analyse(&x, SR);
    let pr = propose(&spec, &target(ROLE_GUITAR, STYLE_DOOM), SR);
    let mut v = sh.snapshot();
    pr.to_values(&mut v);
    for b in 0..BANDS {
        v[band(b, B_TYPE)] = [T_HP24, T_LOW_SHELF, T_BELL, T_BELL, T_HIGH_SHELF, T_LP24][b] as f32;
    }
    sh.apply(&v, "t", false);
    learn::learned(&sh, spec, 10.0);
    let c = ctx(&sh);
    let (mut l, mut r) = (x[..512].to_vec(), x[..512].to_vec());
    p.process(&sh.snapshot(), &c, &mut l, &mut r);
    learn::command(&sh, learn::CMD_START);
    wait_for("listening", 5.0, || learn::listening(&sh));
    let mut vals = sh.snapshot();
    MINE.with(|m| m.set(true));
    ON.store(true, O::Relaxed);
    for i in 0..200 {
        // Knobs moving, amount, A/B, a type change.
        vals[band(2, B_FREQ)] = 200.0 + i as f32 * 10.0;
        vals[AMOUNT] = 50.0 + (i % 50) as f32;
        vals[BYPASS] = ((i / 40) % 2) as f32;
        vals[band(3, B_TYPE)] = if i > 100 {
            T_HIGH_SHELF as f32
        } else {
            T_BELL as f32
        };
        let k = (i * 512) % (x.len() - 512);
        l.copy_from_slice(&x[k..k + 512]);
        r.copy_from_slice(&x[k..k + 512]);
        p.process(&vals, &c, &mut l, &mut r);
    }
    ON.store(false, O::Relaxed);
    MINE.with(|m| m.set(false));
    assert_eq!(COUNT.load(O::Relaxed), 0);
    learn::command(&sh, learn::CMD_CANCEL);
}

/// The cost of one instance (printed; the gate measures it against the
/// budget in release builds). Six bands, both channels, level match on.
#[test]
fn cpu_per_instance() {
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    let mut p = NiruSmartEq::new(SR, 512, sh.clone());
    let x = crate::testkit::pink(SR, 2.0, 18);
    let mut v = sh.snapshot();
    for (b, t) in [T_HP24, T_LOW_SHELF, T_BELL, T_BELL, T_HIGH_SHELF, T_LP12]
        .iter()
        .enumerate()
    {
        v[band(b, B_TYPE)] = *t as f32;
        v[band(b, B_GAIN)] = -3.0;
    }
    let c = ctx(&sh);
    let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    let blocks = 2000;
    let t = std::time::Instant::now();
    for i in 0..blocks {
        let k = (i * 512) % (x.len() - 512);
        l.copy_from_slice(&x[k..k + 512]);
        r.copy_from_slice(&x[k..k + 512]);
        p.process(&v, &c, &mut l, &mut r);
    }
    let secs = t.elapsed().as_secs_f64();
    let audio = blocks as f64 * 512.0 / SR as f64;
    let core = 100.0 * secs / audio;
    eprintln!(
        "NIRUSMARTEQ six bands stereo 48 kHz: {core:.2} % of a core ({:.1} ns/sample)",
        secs * 1e9 / (blocks as f64 * 512.0)
    );
    assert!(core < 25.0, "{core}");
}

// ---------------------------------------------------------- own styles

#[test]
fn own_styles_are_learned_saved_and_used() {
    let dir = std::env::temp_dir().join(format!("nirusmarteq-styles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    styles::set_root(Some(dir.clone()));
    // A guitar the owner likes: darker than neutral, a bump at 700 Hz.
    let liked = source(ROLE_GUITAR, STYLE_NEUTRAL, 10.0, 19, |f| {
        bump(f, 700.0, 5.0, 0.6) - if f > 4000.0 { 6.0 } else { 0.0 }
    });
    let (spec, _) = analyse(&liked, SR);
    styles::save_role("TFO", STYLE_DOOM, ROLE_GUITAR, &spec, SR).unwrap();
    assert_eq!(styles::list(), vec!["TFO".to_string()]);
    let (t, n) = styles::target(ROLE_GUITAR, STYLE_OWN, "tfo");
    assert_eq!(n, styles::Note::None);
    // The liked channel meets its own style.
    let p = propose(&spec, &t, SR);
    eprintln!("own: {}", show(&p));
    assert!(p.bands.iter().all(|b| b.gain.abs() <= 2.0), "{}", show(&p));
    // A plain neutral guitar gets moved towards it.
    let plain = source(ROLE_GUITAR, STYLE_NEUTRAL, 10.0, 20, |_| 0.0);
    let (ps, _) = analyse(&plain, SR);
    let q = propose(&ps, &t, SR);
    eprintln!("plain to own: {}", show(&q));
    assert!(
        q.bands
            .iter()
            .any(|b| b.gain > 0.0 && near(b.freq, 700.0, 0.6)),
        "{}",
        show(&q)
    );
    // Roles it has not learned use its base style; unknown names NEUTRAL.
    let (tb, nb) = styles::target(ROLE_BASS, STYLE_OWN, "TFO");
    assert_eq!(nb, styles::Note::Base("TFO".into(), STYLE_DOOM));
    assert_eq!(tb.curve, target(ROLE_BASS, STYLE_DOOM).curve);
    assert!(matches!(
        styles::target(ROLE_BASS, STYLE_OWN, "nope").1,
        styles::Note::Missing(_)
    ));
    // A second role goes into the same file.
    styles::save_role("TFO", STYLE_NEUTRAL, ROLE_VOCAL, &spec, SR).unwrap();
    let o = styles::load("TFO").unwrap();
    assert_eq!(o.roles.len(), 2);
    assert_eq!(o.base, STYLE_DOOM);
    assert_eq!(styles::parse(&styles::to_text(&o)), Some(o));
    styles::set_root(None);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------- NIRUEQ

#[test]
fn bands_go_to_nirueq_where_they_fit() {
    let mut v = defaults();
    let set = |v: &mut Vec<f32>, b: usize, t: usize, f: f32, g: f32| {
        v[band(b, B_TYPE)] = t as f32;
        v[band(b, B_FREQ)] = f;
        v[band(b, B_GAIN)] = g;
    };
    set(&mut v, 0, T_HP24, 90.0, 0.0);
    set(&mut v, 1, T_BELL, 250.0, -4.0);
    set(&mut v, 2, T_BELL, 3100.0, -3.0);
    set(&mut v, 3, T_HIGH_SHELF, 8500.0, -2.0);
    let (lines, skipped) = export::nirueq_params(&v);
    let get = |k: &str| lines.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
    assert_eq!(skipped, 0);
    assert_eq!(get("lowcut_slope").as_deref(), Some("\"24 dB/oct\""));
    assert_eq!(get("lm_freq").as_deref(), Some("250"));
    assert_eq!(get("hm_freq").as_deref(), Some("3100"));
    assert_eq!(get("high_freq").as_deref(), Some("\"8 kHz\""));
    // A third and fourth bell do not all fit.
    set(&mut v, 4, T_BELL, 700.0, -2.0);
    set(&mut v, 5, T_BELL, 1500.0, -1.5);
    let (_, skipped) = export::nirueq_params(&v);
    assert_eq!(skipped, 2);
    // The text reads as a preset.
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    sh.apply(&v, "x", false);
    let (t, _) = export::preset_text(&sh, "My Guitar");
    assert!(t.contains("name = \"My Guitar\"") && t.contains("[params]"));
}

// -------------------------------------------------------- presets, editor

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User");
        assert!(!p.comment.is_empty(), "{} says what it is for", p.name);
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                in_params = l == "[params]";
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let i = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                assert!(
                    PARAMS[i].parse(v.trim().trim_matches('"')).is_some(),
                    "{}: {l}",
                    p.name
                );
            }
        }
        // Every band has its reason.
        for b in 0..BANDS {
            let on = p.values[band(b, B_TYPE)] as usize != T_OFF;
            let why = p.string(&format!("reason{}", b + 1)).unwrap_or("");
            assert_eq!(on, !why.is_empty(), "{} band {}", p.name, b + 1);
        }
    }
    let cats: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).category)
        .collect();
    for (i, c) in cats.iter().enumerate() {
        if i > 0 && cats[i - 1] != *c {
            assert!(!cats[..i].contains(c), "category {c} is split");
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
}

#[test]
fn presets_keep_a_sensible_level() {
    let x = crate::testkit::pink(SR, 2.0, 21);
    let (spec, _) = analyse(&x, SR);
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let mut e = Eq::new(SR);
        let y = run(&mut e, &p.values, Some(&spec), &x);
        let d = db(rms(&y[9600..])) - db(rms(&x[9600..]));
        assert!(d.abs() < 2.5, "{}: {d:+.1} dB", p.name);
    }
}

#[test]
fn the_editor_fits_and_shows_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let mut rects = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                rects.push(R::new(x - 24.0, y - size * 0.5 - 17.0, 48.0, size + 34.0));
            }
            Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                rects.push(R::new(rect.x, rect.y - 15.0, rect.w, rect.h + 15.0));
            }
            Widget::Display { rect, .. } => rects.push(*rect),
            _ => {}
        }
    }
    // The displays show the rest: role and style (PICK), the band types
    // and switches (LIST).
    used[ROLE] = true;
    used[STYLE] = true;
    for b in 0..BANDS {
        used[band(b, B_TYPE)] = true;
        used[band(b, B_ON)] = true;
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    for (i, a) in rects.iter().enumerate() {
        assert!(
            a.x >= 0.0 && a.right() <= spec.width && a.bottom() <= spec.height,
            "{a:?}"
        );
        for b in &rects[i + 1..] {
            assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn clicks_pick_roles_and_styles_and_toggle_bands() {
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    let spec = editor_spec();
    let rect_of = |id: u32| {
        spec.widgets
            .iter()
            .find_map(|w| match w {
                Widget::Display { rect, id: i } if *i == id => Some(*rect),
                _ => None,
            })
            .unwrap()
    };
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    let pick = rect_of(ui::PICK);
    // Find the FRAME DRUM button and the PAGAN button by hovering over the grid.
    let mut hit_role = false;
    let mut hit_style = false;
    let mut y = pick.y;
    while y < pick.bottom() {
        let mut x = pick.x;
        while x < pick.right() {
            if !hit_role
                && ui::help(ui::PICK, x - pick.x, y - pick.y, pick, &sh)
                    .is_some_and(|h| h == "Role FRAME DRUM: its target curve")
            {
                ui::mouse(ui::PICK, down, x - pick.x, y - pick.y, pick, &sh);
                hit_role = true;
            }
            if !hit_style
                && ui::help(ui::PICK, x - pick.x, y - pick.y, pick, &sh)
                    .is_some_and(|h| h == "Style PAGAN")
            {
                ui::mouse(ui::PICK, down, x - pick.x, y - pick.y, pick, &sh);
                hit_style = true;
            }
            x += 4.0;
        }
        y += 4.0;
    }
    assert!(hit_role && hit_style);
    assert_eq!(sh.get(ROLE) as usize, ROLE_FRAME_DRUM);
    assert_eq!(sh.get(STYLE) as usize, STYLE_PAGAN);
    // The lamp of band 2 in the list.
    let list = rect_of(ui::LIST);
    sh.set(band(1, B_TYPE), T_BELL as f32);
    // Points relative to the display, as the editor sends them.
    let (lx, ly) = (14.0, 24.0 + 28.0 + 13.0);
    assert!(ui::mouse(ui::LIST, down, lx, ly, list, &sh));
    assert_eq!(sh.get(band(1, B_ON)), 0.0);
    // The type cycles.
    assert!(ui::mouse(ui::LIST, down, 60.0, ly, list, &sh));
    assert_eq!(sh.get(band(1, B_TYPE)) as usize, T_HIGH_SHELF);
    // Drawing every display works in every state.
    let _ = (ui::CURVE, ui::ACTIONS);
}

/// 1.20.0 on the owner's screen: LEARN, the roles, the styles, the band
/// list and the curve took no click and showed no hover, because the
/// editor sends points relative to a display and the spots were looked up
/// as if they were absolute. Driven here through the real editor (the
/// path a host window uses), at 1.0 and HiDPI scales.
#[test]
fn the_editor_s_clicks_reach_learn_roles_styles_and_the_list() {
    use niruaudio::gui::probe::Probe;
    for scale in [1.0f32, 1.5, 2.0] {
        let mut p = Probe::new::<NiruSmartEq>(scale);
        p.editor.tick();
        let sh = p.shared.clone();
        // LEARN: the top button of the actions display.
        let a = p.display_rect(ui::ACTIONS).unwrap();
        let (lx, ly) = (a.x + a.w * 0.5, a.y + 8.0 + 16.0);
        p.move_to(lx, ly);
        let help = p.editor.spec().help.unwrap()(ui::ACTIONS, lx - a.x, ly - a.y, a, &sh);
        assert!(
            help.as_deref().is_some_and(|h| h.starts_with("Listen to")),
            "{scale}: {help:?}"
        );
        p.click(1, lx, ly);
        let cmd = sh.scope[learn::scope::CMD].get();
        let listening = learn::listening(&sh);
        assert!(
            cmd == learn::CMD_START || listening,
            "{scale}: LEARN took no click (cmd {cmd})"
        );
        learn::command(&sh, learn::CMD_CANCEL);
        // A role and a style in the picker.
        let pk = p.display_rect(ui::PICK).unwrap();
        let mut role = None;
        let mut style = None;
        let mut y = pk.y;
        while y < pk.bottom() && (role.is_none() || style.is_none()) {
            let mut x = pk.x;
            while x < pk.right() {
                let h = ui::help(ui::PICK, x - pk.x, y - pk.y, pk, &sh);
                if role.is_none() && h.as_deref() == Some("Role FRAME DRUM: its target curve") {
                    role = Some((x, y));
                }
                if style.is_none() && h.as_deref() == Some("Style PAGAN") {
                    style = Some((x, y));
                }
                x += 4.0;
            }
            y += 4.0;
        }
        let (rx, ry) = role.expect("FRAME DRUM is in the picker");
        let (sx, sy) = style.expect("PAGAN is in the picker");
        p.click(1, rx, ry);
        p.click(1, sx, sy);
        assert_eq!(sh.get(ROLE) as usize, ROLE_FRAME_DRUM, "{scale}");
        assert_eq!(sh.get(STYLE) as usize, STYLE_PAGAN, "{scale}");
        // The lamp of band 2 in the list.
        let l = p.display_rect(ui::LIST).unwrap();
        sh.set(band(1, B_TYPE), T_BELL as f32);
        sh.set(band(1, B_ON), 1.0);
        p.click(1, l.x + 14.0, l.y + 24.0 + 28.0 + 13.0);
        assert_eq!(
            sh.get(band(1, B_ON)),
            0.0,
            "{scale}: the lamp took no click"
        );
    }
}

/// A host that makes the plugin again over the same `Shared` (the
/// wrappers' activate): the old worker's drop must not take the new
/// worker's wake entry with it.
#[test]
fn a_new_instance_over_the_same_shared_stays_wakeable() {
    let sh = niruaudio::plugin::new_shared::<NiruSmartEq>();
    let a = NiruSmartEq::new(SR, 256, sh.clone());
    let b = NiruSmartEq::new(SR, 256, sh.clone());
    assert_eq!(learn::wakeable(&sh), 2);
    drop(a);
    assert_eq!(
        learn::wakeable(&sh),
        1,
        "the new worker lost its wake entry"
    );
    drop(b);
    assert_eq!(learn::wakeable(&sh), 0);
}
