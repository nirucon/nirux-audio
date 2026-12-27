#![allow(clippy::needless_range_loop)]
//! The live layer's tests (1.4): MIDI into the rig, the switch to the
//! second rig (crossfade, spillover, no dropout), the live thread end to
//! end, the preload cache and the eight knobs standard.
use super::*;
use crate::midi::{Cmd, Mapping, Mode, Src, Target};
use crate::tests::{db, riff, rms, Rig, SR};
use niruaudio::plugin::{new_shared, NoteKind, Transport};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn factory(name: &str) -> niruaudio::preset::Preset {
    live::factory()
        .iter()
        .find(|p| p.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("no factory preset {name}"))
}

fn cc(offset: u32, c: u8, v: f32) -> Note {
    Note {
        offset,
        kind: NoteKind::Cc(c, v),
        channel: 0,
    }
}

fn pc(offset: u32, p: u8) -> Note {
    Note {
        offset,
        kind: NoteKind::Program(p),
        channel: 0,
    }
}

/// One block with `notes`, the input `x` (mono).
fn block(rig: &mut Rig, x: &[f32], notes: &[Note]) -> (Vec<f32>, Vec<f32>) {
    let mut l = x.to_vec();
    let mut r = x.to_vec();
    let ctx = Context {
        transport: Transport {
            offline: true,
            ..Transport::default()
        },
        shared: &rig.shared,
        sample_rate: rig.sr,
        notes,
        block_offset: 0,
        sidechain: None,
    };
    let values = rig.shared.snapshot();
    rig.p.process(&values, &ctx, &mut l, &mut r);
    (l, r)
}

/// The largest jump of the second difference: a click shows as a spike.
fn max_d2(x: &[f32]) -> f32 {
    x.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0, f32::max)
}

/// Render `x` with a switch to `to` at sample `at` (offline, the live
/// layer's second rig), in blocks of 256.
fn render_switch(
    from: &str,
    to: &str,
    x: &[f32],
    at: usize,
    spill: bool,
) -> (Vec<f32>, Vec<f32>, Rig) {
    let mut rig = Rig::new(SR);
    let a = factory(from);
    live::apply_preset(&rig.shared, &a, false);
    rig.p.live().spill.store(spill, Ordering::Release);
    let b = factory(to);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < x.len() {
        let n = 256.min(x.len() - i);
        if i <= at && at < i + n {
            rig.p.switch_now(&b);
        }
        let (bl, br) = block(&mut rig, &x[i..i + n], &[]);
        l.extend(bl);
        r.extend(br);
        i += n;
    }
    (l, r, rig)
}

#[test]
fn a_switch_crossfades_without_a_click_or_a_dropout() {
    let x: Vec<f32> = riff(SR, 1.0)
        .repeat(2)
        .into_iter()
        .take((3.0 * SR) as usize)
        .collect();
    let at = (1.5 * SR) as usize;
    for (from, to) in [
        ("Metal Z", "Fields Clean"),
        ("Fields Clean", "Doom Ember"),
        ("Cold Wave", "Metal Black"),
    ] {
        let (l, r, rig) = render_switch(from, to, &x, at, true);
        assert_eq!(rig.shared.preset_name(), to);
        // The reference: each preset alone over the same riff.
        let alone = |name: &str| {
            let mut rg = Rig::new(SR);
            live::apply_preset(&rg.shared, &factory(name), false);
            let (l, r) = rg.render(&x);
            (l, r)
        };
        let (al, ar) = alone(from);
        let (bl, br) = alone(to);
        let w = at - 4800..at + 4800;
        let reference = max_d2(&al[w.clone()])
            .max(max_d2(&ar[w.clone()]))
            .max(max_d2(&bl[w.clone()]))
            .max(max_d2(&br[w.clone()]));
        let switched = max_d2(&l[w.clone()]).max(max_d2(&r[w.clone()]));
        let click = db(switched) - db(reference);
        // No dropout: every 5 ms around the switch is as loud as the
        // quieter preset there (within 6 dB).
        let mut worst = f32::MAX;
        for k in (at - 2400..at + 4800).step_by(240) {
            let s = k..k + 240;
            let got = db(rms(&l[s.clone()]).max(rms(&r[s.clone()])));
            let want = db(rms(&al[s.clone()]).max(rms(&ar[s.clone()])))
                .min(db(rms(&bl[s.clone()]).max(rms(&br[s.clone()]))));
            worst = worst.min(got - want);
        }
        eprintln!("{from} -> {to}: click {click:+.1} dB, worst 5 ms {worst:+.1} dB");
        assert!(click < 3.0, "{from} -> {to} clicks: {click:.1} dB");
        assert!(worst > -6.0, "{from} -> {to} drops out: {worst:.1} dB");
        // After the crossfade the new rig plays alone, as the preset does.
        let late = (2.5 * SR) as usize..(2.9 * SR) as usize;
        let d = db(rms(&l[late.clone()])) - db(rms(&bl[late.clone()]));
        assert!(
            d.abs() < 1.5,
            "{from} -> {to}: {d:.1} dB off after the switch"
        );
    }
}

#[test]
fn reverb_and_delay_tails_spill_over_or_stop() {
    // A riff into an ambient preset, the playing stops, a dry preset is
    // picked: with spillover the reverb rings on, without it it stops.
    let mut x: Vec<f32> = riff(SR, 1.0).into_iter().take(SR as usize).collect();
    x.extend(vec![0.0; (2.0 * SR) as usize]);
    let at = (1.05 * SR) as usize;
    let tail = (at + 4800)..(at + 24000);
    let (l, r, rig) = render_switch("Fields Ambient", "Metal Mess", &x, at, true);
    let on = db(rms(&l[tail.clone()]).max(rms(&r[tail.clone()])));
    let (l2, r2, _) = render_switch("Fields Ambient", "Metal Mess", &x, at, false);
    let off = db(rms(&l2[tail.clone()]).max(rms(&r2[tail.clone()])));
    eprintln!("tail after the switch: spillover {on:.1} dBFS, off {off:.1} dBFS");
    assert!(on > -50.0, "{on}");
    assert!(on - off > 20.0, "{on} vs {off}");
    // The old rig is let go once its tail is quiet.
    let mut rig = rig;
    let silence = vec![0.0; 256];
    for _ in 0..(40.0 * SR / 256.0) as usize {
        block(&mut rig, &silence, &[]);
        if rig.p.deck.spill.is_none() {
            break;
        }
    }
    assert!(rig.p.deck.spill.is_none(), "the spill never ended");
    assert_eq!(rig.shared.scope[live::sc(live::L_SPILL)].get(), 0.0);
}

#[test]
fn a_switch_while_tails_ring_cuts_them_short_without_a_click() {
    let x: Vec<f32> = riff(SR, 1.0)
        .into_iter()
        .take((2.0 * SR) as usize)
        .collect();
    let mut rig = Rig::new(SR);
    live::apply_preset(&rig.shared, &factory("Fields Ambient"), false);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for (k, c) in x.chunks(256).enumerate() {
        if k == 100 {
            rig.p.switch_now(&factory("Fog Bank"));
        }
        if k == 120 {
            // The spill still rings: offline the next switch takes the
            // old rig back at once, under its own crossfade.
            assert!(rig.p.deck.spill.is_some());
            rig.p.switch_now(&factory("Fields Clean"));
        }
        let (a, b) = block(&mut rig, c, &[]);
        l.extend(a);
        r.extend(b);
    }
    assert_eq!(rig.shared.preset_name(), "Fields Clean");
    assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 4.0));
}

#[test]
fn midi_moves_switches_knobs_volume_and_taps_the_tempo() {
    let mut rig = Rig::new(SR);
    let ctl = rig.p.live().clone();
    ctl.edit_settings(|s| {
        s.maps.clear();
        s.maps.push(Mapping::new(Src::Cc(80), Target::Slot(0)));
        s.maps.push(Mapping::new(Src::Cc(81), Target::Param(GAIN)));
        s.maps.push(Mapping::new(Src::Cc(7), Target::Volume));
        s.maps.push(Mapping::new(Src::Cc(64), Target::Tap));
        let mut m = Mapping::new(Src::Cc(87), Target::Stage);
        m.mode = Mode::Toggle;
        s.maps.push(m);
    });
    rig.set(slot_base(0) + S_TYPE, 1.0);
    let x = vec![0.0f32; 256];
    let on0 = rig.shared.get(slot_base(0) + S_ON);
    block(&mut rig, &x, &[cc(0, 80, 1.0)]);
    assert_ne!(
        rig.shared.get(slot_base(0) + S_ON),
        on0,
        "CC 80 flips pedal 1"
    );
    block(&mut rig, &x, &[cc(0, 80, 0.0)]);
    block(&mut rig, &x, &[cc(0, 80, 1.0)]);
    assert_eq!(rig.shared.get(slot_base(0) + S_ON), on0, "and back");
    block(&mut rig, &x, &[cc(10, 81, 0.5)]);
    let g = rig.shared.get(GAIN);
    let mid = 0.5 * (PARAMS[GAIN].min + PARAMS[GAIN].max);
    assert!((g - mid).abs() < 0.6, "gain {g}");
    // The volume pedal: the output follows it.
    let sine = crate::tests::sine(SR, 220.0, -12.0, 256);
    let loud = (0..20)
        .map(|_| block(&mut rig, &sine, &[]).0)
        .last()
        .unwrap();
    block(&mut rig, &sine, &[cc(0, 7, 0.0)]);
    let quiet = (0..20)
        .map(|_| block(&mut rig, &sine, &[]).0)
        .last()
        .unwrap();
    assert!(db(rms(&quiet)) < db(rms(&loud)) - 40.0);
    block(&mut rig, &sine, &[cc(0, 7, 1.0)]);
    // Tap tempo: four taps 0.5 s apart are 120 BPM, 0.4 s apart 150.
    let blocks_per = |s: f32| (s * SR / 256.0).round() as usize;
    for _ in 0..4 {
        block(&mut rig, &x, &[cc(0, 64, 1.0)]);
        for _ in 1..blocks_per(0.4) {
            block(&mut rig, &x, &[]);
        }
    }
    let bpm = rig.shared.scope[live::sc(live::L_TAP)].get();
    assert!((bpm - 150.0).abs() < 2.0, "{bpm}");
    assert!((rig.shared.scope[live::sc(live::L_BPM)].get() - bpm).abs() < 0.01);
    // The stage view on a footswitch.
    block(&mut rig, &x, &[cc(0, 87, 1.0)]);
    assert_eq!(rig.shared.scope[live::sc(live::L_STAGE)].get(), 1.0);
    block(&mut rig, &x, &[cc(0, 87, 0.0), cc(9, 87, 1.0)]);
    assert_eq!(rig.shared.scope[live::sc(live::L_STAGE)].get(), 0.0);
}

#[test]
fn program_change_and_bank_select_reach_the_live_thread() {
    let mut rig = Rig::new(SR);
    let ctl = rig.p.live().clone();
    let x = vec![0.0f32; 256];
    block(&mut rig, &x, &[pc(0, 3)]);
    assert_eq!(ctl.ring.pop().and_then(Cmd::decode), Some(Cmd::Program(3)));
    // CC 0 = 1 then program 2: program 130 (a bank select step is 128).
    block(&mut rig, &x, &[cc(0, 0, 1.0 / 127.0), pc(1, 2)]);
    assert_eq!(
        ctl.ring.pop().and_then(Cmd::decode),
        Some(Cmd::Program(130))
    );
    assert_eq!(ctl.ring.pop(), None);
}

#[test]
fn a_learn_takes_the_next_controller() {
    let mut rig = Rig::new(SR);
    let ctl = rig.p.live().clone();
    ctl.edit_settings(|s| s.maps.clear());
    ctl.start_learn(Target::Param(TREBLE), "");
    assert!(
        live::hw_taken(&rig.shared, 75),
        "a learn holds the eight knobs"
    );
    let x = vec![0.0f32; 256];
    let t0 = rig.shared.get(TREBLE);
    block(&mut rig, &x, &[cc(0, 75, 0.9)]);
    // Learning: the controller does not move anything yet.
    assert_eq!(rig.shared.get(TREBLE), t0);
    assert!(ctl.take_learned());
    let m = ctl.settings().source_of(Target::Param(TREBLE), "").cloned();
    assert_eq!(m.map(|m| m.src), Some(Src::Cc(75)));
    assert!(live::hw_taken(&rig.shared, 75), "a mapping keeps CC 75");
    assert!(!live::hw_taken(&rig.shared, 70));
    block(&mut rig, &x, &[cc(0, 75, 1.0)]);
    assert_eq!(rig.shared.get(TREBLE), PARAMS[TREBLE].max);
}

#[test]
fn no_midi_and_no_switch_play_exactly_as_before() {
    // The live layer is out of the way of a rig nobody plays live: the
    // output is the engine's, bit for bit.
    let x: Vec<f32> = riff(SR, 1.0).into_iter().take(SR as usize).collect();
    for name in ["Metal Z", "Fields Ambient", "Bass Goth"] {
        let p = factory(name);
        let mut rig = Rig::new(SR);
        live::apply_preset(&rig.shared, &p, false);
        let (l, r) = rig.render(&x);
        // The engine as 1.3 made it: built, then the preset put in place.
        let shared = new_shared::<NiruRig>();
        let mut e = engine::Engine::new(SR, shared.clone(), false);
        let _ = e.latency(&shared.snapshot());
        live::apply_preset(&shared, &p, false);
        let mut el = x.clone();
        let mut er = x.clone();
        let ctx = Context {
            transport: Transport {
                offline: true,
                ..Transport::default()
            },
            shared: &shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        for (a, b) in el.chunks_mut(256).zip(er.chunks_mut(256)) {
            let v = shared.snapshot();
            e.process(&v, &ctx, a, b);
        }
        let first = l.iter().zip(&el).position(|(a, b)| a != b);
        assert!(l == el && r == er, "{name} differs from sample {first:?}");
    }
}

#[test]
fn the_live_thread_switches_on_a_program_change() {
    // A real instance (loader and live threads), driven like a host: a
    // program change picks preset 4 of the library (bank 1 of 5, switch
    // 4), made ready on the second rig and switched to without a gap.
    let shared = new_shared::<NiruRig>();
    let mut p = <NiruRig as Plugin>::new(SR, 256, shared.clone());
    let ctl = p.live().clone();
    let first = factory("Init");
    live::apply_preset(&shared, &first, false);
    let x: Vec<f32> = riff(SR, 1.0);
    let mut out = Vec::new();
    let mut k = 0;
    let t0 = Instant::now();
    let mut sent = false;
    let transport = Transport::default();
    while t0.elapsed() < Duration::from_secs(20) {
        let i = (k * 256) % (x.len() - 256);
        let mut l = x[i..i + 256].to_vec();
        let mut r = l.clone();
        let notes = if !sent && k == 40 {
            sent = true;
            vec![pc(0, 4)]
        } else {
            Vec::new()
        };
        let ctx = Context {
            transport,
            shared: &shared,
            sample_rate: SR,
            notes: &notes,
            block_offset: 0,
            sidechain: None,
        };
        let values = shared.snapshot();
        p.process(&values, &ctx, &mut l, &mut r);
        out.extend_from_slice(&l);
        k += 1;
        std::thread::sleep(Duration::from_micros(2000));
        if shared.preset_name() == live::factory()[4].name
            && ctl.swaps.load(Ordering::Acquire) > 0
            && shared.scope[live::sc(live::L_SWITCH_MS)].get() > 0.0
            && k > 200
        {
            break;
        }
    }
    let want = &live::factory()[4].name;
    assert_eq!(&shared.preset_name(), want);
    assert_eq!(ctl.swaps.load(Ordering::Acquire), 1);
    let ms = shared.scope[live::sc(live::L_SWITCH_MS)].get();
    let cpu = shared.scope[live::sc(live::L_CPU2)].get();
    eprintln!("program change to {want}: ready and switched in {ms:.0} ms, two rigs {cpu:.1} % of a block");
    assert!(ms > 0.0 && ms < 2000.0, "{ms}");
    assert!(out.iter().all(|v| v.is_finite()));
    // The bank shown and the switch lit.
    assert_eq!(shared.scope[live::sc(live::L_BANK)].get(), 0.0);
    let v = ctl.view();
    assert_eq!(v.slots.len(), 5);
    assert_eq!(v.preset, *want);
}

#[test]
fn the_preload_cache_reads_a_file_once_and_lets_it_go() {
    let dir = std::env::temp_dir().join(format!("nirurig-preload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ir.wav");
    let ir: Vec<f32> = (0..4800)
        .map(|i| (-(i as f32) / 600.0).exp() * if i % 2 == 0 { 1.0 } else { -0.5 })
        .collect();
    std::fs::write(
        &path,
        niruaudio::engines::nam::wav::write(48000, 32, true, &[ir]),
    )
    .unwrap();
    let p = path.to_string_lossy().into_owned();
    let a = live::wav_mono(&p, SR).unwrap();
    let b = live::wav_mono(&p, SR).unwrap();
    assert!(Arc::ptr_eq(&a, &b), "read once");
    let c = live::ir_data(&p, SR).unwrap();
    let d = live::ir_data(&p, SR).unwrap();
    assert!(Arc::ptr_eq(&c, &d));
    let (bytes, files) = live::cache_size();
    assert!(bytes >= 2 * 4800 * 4 && files >= 2, "{bytes} {files}");
    std::fs::remove_dir_all(&dir).ok();
}
