#![allow(clippy::needless_range_loop)]
//! The time pedals (1.1): the four delays and the four reverbs in every
//! slot, the post delay's Ambient and Modern modes. Tails decay, a running
//! away tape stays under -3 dBFS, ten seconds are reached, bypass keeps
//! the trails and leaves the dry alone, nothing allocates while playing.
//! `time_report` (ignored) prints the numbers for the notes.
use super::tests::{db, pluck, riff, rms, Rig, SR};
use super::*;
use crate::delays::{Delay, Settings, Voice};
use crate::timefx::{is_time, TimeSlot};

/// Counts heap allocations per thread, to prove the audio path allocates
/// nothing.
pub(crate) mod alloc_count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    struct Counting;

    // SAFETY: forwards to the system allocator; the counter is a
    // const-initialised thread-local Cell (it never allocates).
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.realloc(p, l, n)
        }
        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.alloc_zeroed(l)
        }
    }

    #[global_allocator]
    static A: Counting = Counting;

    pub fn this_thread() -> u64 {
        COUNT.with(|c| c.get())
    }
}

const TIME_KINDS: [Kind; 8] = [
    Kind::TapeDelay,
    Kind::DigitalDelay,
    Kind::AmbientDelay,
    Kind::ModernDelay,
    Kind::Spring,
    Kind::DarkPlate,
    Kind::Cloud,
    Kind::ReverseVerb,
];

/// A slot's output for `x` then `secs` of silence (host rate).
fn run_slot(t: &mut TimeSlot, x: &[f32], secs: f32) -> Vec<f32> {
    let mut v = x.to_vec();
    v.extend(vec![0.0; (secs * SR) as usize]);
    for c in v.chunks_mut(engine::CH) {
        t.process(c, None);
    }
    v
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn every_time_pedal_is_in_both_lists_and_named() {
    for k in TIME_KINDS {
        assert!(is_time(k));
        let i = kind_info(k);
        assert_ne!(i.kind, Kind::Empty, "{k:?}");
        assert!(PRE_KINDS.contains(&k) && LOOP_KINDS.contains(&k), "{k:?}");
        let pre = PRE_NAMES[PRE_KINDS.iter().position(|x| *x == k).unwrap()];
        let lp = LOOP_NAMES[LOOP_KINDS.iter().position(|x| *x == k).unwrap()];
        assert_eq!(pre, lp);
        assert!(pre.to_uppercase().starts_with(i.name), "{pre}");
    }
    // Appended only: the old type lists are a prefix of the new ones.
    assert_eq!(PRE_NAMES[10], "Permafrost (freeze)");
    assert_eq!(LOOP_NAMES[8], "Permafrost (freeze)");
    assert_eq!(
        &DLY_MODES[..5],
        &["Tape", "Multi", "BBD", "Digital", "Reverse"]
    );
    assert_eq!(PARAMS[DLY_CHAR].key, "dly_char");
    assert_eq!(PARAMS[DLY_STEREO].key, "dly_stereo");
    assert_eq!(PARAMS[DLY_CHAR].default, 20.0);
    assert_eq!(PARAMS[DLY_STEREO].default, 1.0);
    assert_eq!(PARAMS[DLY_LONG].key, "dly_long");
    assert_eq!(PARAMS[DLY_LONG].default, 0.0);
    // Delay Time keeps its range: saved automation keeps its meaning.
    assert_eq!((PARAMS[DLY_TIME].min, PARAMS[DLY_TIME].max), (20.0, 2000.0));
    let mut v = params::defaults();
    v[DLY_TIME] = 2000.0;
    assert_eq!(params::post_delay_ms(&v), 2000.0);
    v[DLY_LONG] = 1.0;
    assert_eq!(params::post_delay_ms(&v), 10000.0);
}

#[test]
fn time_pedals_are_bounded_and_their_tails_decay() {
    let mut x = riff(SR, 1.0);
    x.truncate((1.2 * SR) as usize);
    for k in TIME_KINDS {
        for slot_chans in [1, 2] {
            let mut t = TimeSlot::new(SR, slot_chans);
            // Feedback 85 %, mix 100 % (wet only), a short time.
            t.prepare(k, true, [35.0, 85.0, 100.0, 60.0]);
            let y = run_slot(&mut t, &x, 40.0);
            assert!(y.iter().all(|v| v.is_finite()), "{k:?}");
            assert!(peak(&y) < 1.5, "{k:?} peak {}", peak(&y));
            let early = rms(&y[..(3.0 * SR) as usize]);
            let late = rms(&y[y.len() - (2.0 * SR) as usize..]);
            assert!(early > 1e-3, "{k:?} plays: {early}");
            assert!(
                db(late) < db(early) - 50.0,
                "{k:?} ({slot_chans} ch): early {:.1} dB, late {:.1} dB",
                db(early),
                db(late)
            );
        }
    }
}

#[test]
fn delays_reach_ten_seconds() {
    let mut t = TimeSlot::new(SR, 1);
    t.prepare(Kind::DigitalDelay, true, [100.0, 0.0, 100.0, 100.0]);
    let mut x = vec![0.0f32; (10.5 * SR) as usize];
    x[1000] = 0.5;
    for c in x.chunks_mut(engine::CH) {
        t.process(c, None);
    }
    let at = x
        .iter()
        .enumerate()
        .skip(2000)
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap()
        .0;
    let secs = (at - 1000) as f32 / SR;
    assert!((secs - 10.0).abs() < 0.01, "the echo comes at {secs} s");
    assert!((params::pedal_delay_ms(100.0) - 10000.0).abs() < 1.0);
    assert!((params::pedal_delay_ms(0.0) - 20.0).abs() < 0.01);
}

#[test]
fn a_running_away_tape_stays_under_minus_3_dbfs() {
    // FEEDBACK 100 %: loop gain 1.15, the record head's saturation holds it.
    for age in [0.0, 50.0, 100.0] {
        for chans in [1, 2] {
            let mut t = TimeSlot::new(SR, chans);
            t.prepare(Kind::TapeDelay, true, [20.0, 100.0, 100.0, age]);
            let mut x = riff(SR, 1.0);
            for v in x.iter_mut() {
                *v *= 2.0; // a hot input
            }
            let y = run_slot(&mut t, &x, 20.0);
            let p = db(peak(&y[x.len()..]));
            assert!(p < -3.0, "age {age}: {p:.2} dBFS");
            // It does run away: the tail keeps ringing.
            let late = rms(&y[y.len() - SR as usize..]);
            assert!(db(late) > -40.0, "age {age}: {:.1}", db(late));
        }
    }
}

#[test]
fn bypass_keeps_the_trails_and_the_dry() {
    for k in TIME_KINDS {
        let mut t = TimeSlot::new(SR, 1);
        t.prepare(k, true, [30.0, 50.0, 50.0, 50.0]);
        let x = pluck(SR, 110.0, 0.5, 2);
        let mut a = x.clone();
        for c in a.chunks_mut(engine::CH) {
            t.process(c, None);
        }
        // Off: the dry passes and the effect rings on for a while.
        t.prepare(k, false, [30.0, 50.0, 50.0, 50.0]);
        let mut z = vec![0.0f32; (0.6 * SR) as usize];
        for c in z.chunks_mut(engine::CH) {
            t.process(c, None);
        }
        assert!(rms(&z) > 1e-5, "{k:?} trails");
        // Off from the start: nothing runs, the dry is untouched.
        let mut off = TimeSlot::new(SR, 1);
        off.prepare(k, false, [30.0, 50.0, 50.0, 50.0]);
        assert!(!off.active(), "{k:?}");
    }
}

#[test]
fn the_reverbs_sound_different_from_each_other() {
    // Each reverb's tail shape (energy per 100 ms, normalised): no two
    // alike.
    let x = pluck(SR, 146.83, 0.3, 5);
    let mut shapes = Vec::new();
    for k in [
        Kind::Spring,
        Kind::DarkPlate,
        Kind::Cloud,
        Kind::ReverseVerb,
    ] {
        let mut t = TimeSlot::new(SR, 1);
        t.prepare(k, true, [50.0, 50.0, 100.0, 50.0]);
        let y = run_slot(&mut t, &x, 3.0);
        let e: Vec<f32> = y
            .chunks((0.1 * SR) as usize)
            .map(|c| rms(c) + 1e-9)
            .collect();
        let m = e.iter().fold(0.0f32, |a, b| a.max(*b));
        let shape: Vec<f32> = e.iter().map(|v| db(v / m)).collect();
        let hf = super::tests::hf_ratio(&y, SR, 3000.0);
        shapes.push((k, shape, hf));
    }
    for i in 0..shapes.len() {
        for j in i + 1..shapes.len() {
            let d: f32 = shapes[i]
                .1
                .iter()
                .zip(&shapes[j].1)
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>()
                / shapes[i].1.len() as f32;
            let dhf = (db(shapes[i].2) - db(shapes[j].2)).abs();
            assert!(
                d > 3.0 || dhf > 3.0,
                "{:?} and {:?} are too alike: {d:.1} dB envelope, {dhf:.1} dB HF",
                shapes[i].0,
                shapes[j].0
            );
        }
    }
}

#[test]
fn the_modern_delay_ducks_and_blooms() {
    let mut d = Delay::new(SR, 1);
    let s = Settings {
        voice: Voice::Modern,
        ms: 300.0,
        feedback: 0.5,
        character: 1.0,
        stereo: 0,
    };
    // Play for a second (a steady note), then stop.
    let mut x = super::tests::sine(SR, 880.0, -12.0, SR as usize);
    x.extend(vec![0.0; SR as usize]);
    for c in x.chunks_mut(engine::CH) {
        d.process(&s, 1.0, c, None);
    }
    let playing = rms(&x[(0.5 * SR) as usize..(0.95 * SR) as usize]);
    let gap = rms(&x[(1.3 * SR) as usize..(1.6 * SR) as usize]);
    assert!(db(gap) > db(playing) + 10.0, "{} {}", db(playing), db(gap));
}

#[test]
fn the_ambient_delay_smears_its_repeats() {
    // A click: the digital repeat is one sharp spike, the ambient one is
    // spread over many milliseconds.
    let spread = |voice| {
        let mut d = Delay::new(SR, 1);
        let s = Settings {
            voice,
            ms: 200.0,
            feedback: 0.0,
            character: 1.0,
            stereo: 0,
        };
        let mut x = vec![0.0f32; (0.5 * SR) as usize];
        x[0] = 1.0;
        for c in x.chunks_mut(engine::CH) {
            d.process(&s, 1.0, c, None);
        }
        let e: Vec<f32> = x.iter().map(|v| v * v).collect();
        let tot: f32 = e.iter().sum();
        let p = e.iter().fold(0.0f32, |m, v| m.max(*v));
        p / tot
    };
    let dig = spread(Voice::Digital);
    let amb = spread(Voice::Ambient);
    assert!(amb < dig * 0.05, "digital {dig}, ambient {amb}");
}

/// A rig with the post delay in a mode, for the engine paths.
fn post_rig(mode: usize, stereo: usize) -> Rig {
    let rig = Rig::preset(SR, FACTORY[0]);
    rig.set(DLY_ON, 1.0);
    rig.set(DLY_MODE, mode as f32);
    rig.set(DLY_TIME, 900.0);
    rig.set(DLY_LONG, 1.0);
    rig.set(DLY_FB, 70.0);
    rig.set(DLY_MIX, 50.0);
    rig.set(DLY_STEREO, stereo as f32);
    rig
}

#[test]
fn the_post_delay_runs_every_mode_long_and_in_stereo() {
    let mut x = riff(SR, 1.0);
    x.extend(vec![0.0; (6.0 * SR) as usize]);
    for mode in 0..DLY_MODES.len() {
        for stereo in 0..DLY_STEREOS.len() {
            let mut rig = post_rig(mode, stereo);
            let (l, r) = rig.render(&x);
            assert!(l.iter().chain(&r).all(|v| v.is_finite()));
            // The first echo of the last note arrives 4.5 s on.
            let late = &l[x.len() - (2.0 * SR) as usize..];
            assert!(
                rms(late) > 1e-4,
                "{} {}: {}",
                DLY_MODES[mode],
                stereo,
                rms(late)
            );
            if stereo == 2 {
                // Ping-pong: the sides differ.
                let d: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
                assert!(d > 1.0, "{} ping-pong", DLY_MODES[mode]);
            }
        }
    }
}

#[test]
fn time_pedals_run_in_every_slot_of_the_rig() {
    let x = riff(SR, 1.0);
    for k in TIME_KINDS {
        for s in 0..SLOTS {
            for dual in [false, true] {
                let mut rig = Rig::preset(SR, FACTORY[0]);
                let list = slot_kinds(s);
                let i = list.iter().position(|q| *q == k).unwrap();
                let b = slot_base(s);
                rig.set(b + S_TYPE, i as f32);
                rig.set(b + S_ON, 1.0);
                rig.set(DUAL, if dual { 1.0 } else { 0.0 });
                let (l, r) = rig.render(&x);
                assert!(l.iter().chain(&r).all(|v| v.is_finite()), "{k:?} slot {s}");
                assert!(peak(&l) < 4.0, "{k:?} slot {s}: {}", peak(&l));
            }
        }
    }
}

#[test]
fn nothing_allocates_while_the_time_pedals_play() {
    use niruaudio::plugin::{Context, Transport};
    let shared = niruaudio::plugin::new_shared::<NiruRig>();
    let p = niruaudio::preset::parse_preset(&PARAMS, FACTORY[0], true);
    shared.apply(&p.values, &p.name, false);
    // Four long delays and two reverbs: the four slots before the amp,
    // both loop slots.
    let set = |k: Kind, s: usize, knobs: [f32; 4]| {
        let i = slot_kinds(s).iter().position(|q| *q == k).unwrap();
        let b = slot_base(s);
        shared.set(b + S_TYPE, i as f32);
        shared.set(b + S_ON, 1.0);
        for (j, v) in knobs.iter().enumerate() {
            shared.set(b + S_A + j, *v);
        }
    };
    set(Kind::TapeDelay, 0, [95.0, 60.0, 50.0, 50.0]);
    set(Kind::DigitalDelay, 1, [97.0, 60.0, 50.0, 50.0]);
    set(Kind::AmbientDelay, 2, [99.0, 60.0, 50.0, 50.0]);
    set(Kind::ModernDelay, 3, [100.0, 60.0, 50.0, 50.0]);
    set(Kind::Cloud, 4, [80.0, 50.0, 50.0, 50.0]);
    set(Kind::ReverseVerb, 5, [60.0, 50.0, 50.0, 50.0]);
    shared.set(DLY_ON, 1.0);
    shared.set(DLY_MODE, DLY_AMBIENT as f32);
    shared.set(DLY_TIME, 1800.0);
    shared.set(DLY_LONG, 1.0);
    let mut eng = engine::Engine::new(SR, shared.clone(), false);
    let ctx = Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let x = riff(SR, 1.0);
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    let values = shared.snapshot();
    // Warm up (the first block primes), then count.
    for c in x.chunks(512).take(4) {
        l[..c.len()].copy_from_slice(c);
        r[..c.len()].copy_from_slice(c);
        eng.process(&values, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
    }
    let mut v2 = values.clone();
    let before = alloc_count::this_thread();
    for c in x.chunks(512) {
        l[..c.len()].copy_from_slice(c);
        r[..c.len()].copy_from_slice(c);
        eng.process(&values, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
    }
    // A type change and a bypass while playing.
    v2[slot_base(1) + S_TYPE] = 13.0; // Aurora
    v2[slot_base(4) + S_ON] = 0.0;
    v2[DLY_MODE] = DLY_MODERN as f32;
    for c in x.chunks(512) {
        l[..c.len()].copy_from_slice(c);
        r[..c.len()].copy_from_slice(c);
        eng.process(&v2, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
    }
    let used = alloc_count::this_thread() - before;
    assert_eq!(used, 0, "{used} allocations on the audio thread");
}

/// CPU of four long delays and two reverb pedals, and the numbers for
/// the notes: `cargo test -p nirurig --release -- --ignored time_report --nocapture`.
#[test]
#[ignore]
fn time_report() {
    let base = FACTORY[0];
    let mut heavy = format!("{base}\n");
    heavy.push_str(
        "p1_type = \"Ferric (tape delay)\"\np1_on = \"On\"\np1_a = 95\np1_b = 60\n\
         p2_type = \"Quartz (digital delay)\"\np2_on = \"On\"\np2_a = 97\np2_b = 60\n\
         p3_type = \"Aurora (ambient delay)\"\np3_on = \"On\"\np3_a = 99\np3_b = 60\n\
         p4_type = \"Orbit (modern delay)\"\np4_on = \"On\"\np4_a = 100\np4_b = 60\n\
         l1_type = \"Nebula (cloud reverb)\"\nl1_on = \"On\"\nl1_a = 80\n\
         l2_type = \"Obsidian (dark plate)\"\nl2_on = \"On\"\nl2_a = 70\n",
    );
    let plain = super::tests::cost_of(base, 3.0);
    let all = super::tests::cost_of(&heavy, 3.0);
    eprintln!("Init: {plain:.2} % of a core at 48 kHz");
    eprintln!("Init + 4 long delays before the amp + 2 reverbs in the loop: {all:.2} %");
    for (k, name) in [
        (Kind::TapeDelay, "Ferric"),
        (Kind::DigitalDelay, "Quartz"),
        (Kind::AmbientDelay, "Aurora"),
        (Kind::ModernDelay, "Orbit"),
        (Kind::Spring, "Coil"),
        (Kind::DarkPlate, "Obsidian"),
        (Kind::Cloud, "Nebula"),
        (Kind::ReverseVerb, "Wraith"),
    ] {
        let i = LOOP_KINDS.iter().position(|q| *q == k).unwrap();
        let text = format!(
            "{base}\nl1_type = \"{}\"\nl1_on = \"On\"\nl1_a = 90\nl1_b = 60\n",
            LOOP_NAMES[i]
        );
        let c = super::tests::cost_of(&text, 3.0) - plain;
        let j = PRE_KINDS.iter().position(|q| *q == k).unwrap();
        let text = format!(
            "{base}\np1_type = \"{}\"\np1_on = \"On\"\np1_a = 90\np1_b = 60\n",
            PRE_NAMES[j]
        );
        let cp = super::tests::cost_of(&text, 3.0) - plain;
        eprintln!("{name}: +{c:.2} % in the loop, +{cp:.2} % before the amp");
    }
    let mem: usize = TimeSlot::new(SR, 1).memory() * 4 + TimeSlot::new(SR, 2).memory() * 2;
    eprintln!(
        "delay memory at 48 kHz: {:.1} MB in the six slots, {:.1} MB the post Ambient/Modern",
        mem as f64 / 1e6,
        Delay::new(SR, 2).memory() as f64 / 1e6
    );
    // The wet level against the dry (mix 100 %), knobs at noon.
    for k in TIME_KINDS {
        let mut t = TimeSlot::new(SR, 1);
        t.prepare(k, true, [50.0, 50.0, 100.0, 50.0]);
        let x = riff(SR, 1.0);
        let y = run_slot(&mut t, &x, 0.0);
        eprintln!(
            "{k:?} wet against dry: {:+.1} dB",
            db(rms(&y)) - db(rms(&x))
        );
    }
    // Tails and runaway.
    for k in TIME_KINDS {
        let mut t = TimeSlot::new(SR, 1);
        t.prepare(k, true, [35.0, 85.0, 100.0, 60.0]);
        let x = riff(SR, 1.0);
        let y = run_slot(&mut t, &x, 30.0);
        let n = x.len();
        let seg = |a: f32, b: f32| {
            db(rms(
                &y[n + (a * SR) as usize..(n + (b * SR) as usize).min(y.len())]
            ))
        };
        eprintln!(
            "{k:?} fb 85 %: peak {:.1} dBFS, tail after 1 s {:.1} dB, 10 s {:.1} dB, 29 s {:.1} dB",
            db(peak(&y)),
            seg(0.5, 1.5),
            seg(9.5, 10.5),
            seg(28.5, 29.5)
        );
    }
}
