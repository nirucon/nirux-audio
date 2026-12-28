#![allow(clippy::needless_range_loop)]
//! The 1.2 additions: pack captures (NAM models and IRs in a pack's `nam/`
//! and `irs/`), RELIC (a NAM capture in a pedal slot), what plays when a
//! capture is missing, and the synth pedals in the rig. Every test makes
//! its own pack in a temporary folder (CI has no packs), with tiny
//! hand-made NAM models (a Linear model is a plain gain).
//! `nam_cost` (ignored) measures a real capture: set NIRURIG_TEST_NAM.
use super::tests::{db, riff, rms, Rig, SR};
use super::*;
use crate::packs::{self, CaptureError, CaptureKind};
use std::path::{Path, PathBuf};

/// A NAM model that is a gain: y = g x.
fn gain_model(g: f32) -> String {
    format!(
        r#"{{"version": "0.5.0", "architecture": "Linear", "config": {{"receptive_field": 1, "bias": false}}, "weights": [{g}], "sample_rate": 48000.0}}"#
    )
}

/// A pack `tp` in a temporary folder with `nam/gain2.nam` (a gain of 2),
/// `irs/click.wav`, and a `captures.toml` that also lists two captures
/// that are not there. The packs folder is this thread's while it lives.
struct TestPack {
    data: PathBuf,
    root: PathBuf,
}

impl TestPack {
    fn new(name: &str) -> TestPack {
        let data = std::env::temp_dir().join(format!("nirurig-nam-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let root = data.join("packs");
        let tp = root.join("tp");
        for d in ["nam", "irs", "presets"] {
            std::fs::create_dir_all(tp.join(d)).unwrap();
        }
        std::fs::write(
            tp.join("pack.toml"),
            "name = \"Test Pack\"\nversion = \"1.0.0\"\nrequires = \"nirurig >= 1.0\"\n",
        )
        .unwrap();
        std::fs::write(tp.join("nam/gain2.nam"), gain_model(2.0)).unwrap();
        std::fs::write(data.join("gain4.nam"), gain_model(4.0)).unwrap();
        // A short decaying click as an IR.
        let ir: Vec<f32> = (0..256).map(|i| 0.5 * (-(i as f32) / 20.0).exp()).collect();
        niruaudio::rack::write_wav(&tp.join("irs/click.wav"), SR, ir.clone(), ir);
        std::fs::write(
            tp.join("captures.toml"),
            "# what tools/t3k fetches\n\
             [[capture]]\nfile = \"gain2.nam\"\nkind = \"nam\"\ntone_id = 1\ntitle = \"Gain\"\n\n\
             [[capture]]\nfile = \"hm2.nam\"\nkind = \"nam\"\nlicense = \"t3k\"\n\n\
             [[capture]]\nfile = \"room.wav\"\nkind = \"ir\"\n",
        )
        .unwrap();
        packs::TEST_ROOT.with(|t| *t.borrow_mut() = Some(root.clone()));
        TestPack { data, root }
    }

    fn file(&self, name: &str) -> String {
        self.data.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for TestPack {
    fn drop(&mut self) {
        packs::TEST_ROOT.with(|t| *t.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

/// The Init preset with `extra` parameter lines and `strings`.
fn init_with(extra: &str, strings: &str) -> String {
    format!("{}\n{extra}\n[strings]\n{strings}\n", FACTORY[0])
}

/// A rig that changes nothing but what is in the slots: the NAM amp with
/// no capture (it passes the signal), no cab.
const CLEAN: &str = "amp = \"NAM Capture\"\ncab = \"Off\"\nroom = 0";

fn render(text: &str) -> (Vec<f32>, Vec<f32>) {
    let x = riff(SR, 1.0);
    let mut rig = Rig::preset(SR, text);
    rig.render(&x)
}

fn mono(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

fn slot_key(s: usize) -> &'static str {
    STRINGS[slot_nam(s)]
}

fn slot_prefix(s: usize) -> String {
    if s < PRE_SLOTS {
        format!("p{}", s + 1)
    } else {
        format!("l{}", s - PRE_SLOTS + 1)
    }
}

fn type_line(s: usize, kind: Kind) -> String {
    let names = if s < PRE_SLOTS { PRE_NAMES } else { LOOP_NAMES };
    let i = slot_kinds(s).iter().position(|k| *k == kind).unwrap();
    format!(
        "{}_type = \"{}\"\n{}_on = \"On\"",
        slot_prefix(s),
        names[i],
        slot_prefix(s)
    )
}

#[test]
fn pack_captures_resolve_and_missing_ones_are_counted() {
    let tp = TestPack::new("resolve");
    let v = packs::RIG_VERSION;
    let ok = packs::capture_path_in(&tp.root, "tp/gain2", CaptureKind::Nam, v).unwrap();
    assert!(ok.ends_with("tp/nam/gain2.nam") && ok.is_file());
    let ir = packs::capture_path_in(&tp.root, "tp/click", CaptureKind::Ir, v).unwrap();
    assert!(ir.ends_with("tp/irs/click.wav"));
    match packs::capture_path_in(&tp.root, "tp/hm2", CaptureKind::Nam, v) {
        Err(CaptureError::Missing(m)) => assert!(m.contains("run tools/t3k fetch"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        packs::capture_path_in(&tp.root, "nope/x", CaptureKind::Nam, v),
        Err(CaptureError::Bad(_))
    ));
    assert!(matches!(
        packs::capture_path_in(&tp.root, "../tp/gain2", CaptureKind::Nam, v),
        Err(CaptureError::Bad(_))
    ));
    assert_eq!(
        packs::capture_path_in(&tp.root, "", CaptureKind::Nam, v),
        Err(CaptureError::Empty)
    );
    // A file is played as it is; a pack reference a preset menu joined
    // to the preset's folder still finds the pack.
    assert_eq!(
        packs::capture_path_in(&tp.root, "/x/y/HM2.NAM", CaptureKind::Nam, v).unwrap(),
        Path::new("/x/y/HM2.NAM")
    );
    let joined = "/home/u/.local/share/nirux-audio/presets/nirurig/Test Pack/tp/gain2";
    assert_eq!(
        packs::capture_path_in(&tp.root, joined, CaptureKind::Nam, v).unwrap(),
        ok
    );
    let pack = packs::list_in(&tp.root, v).remove(0);
    assert_eq!(packs::listed_captures(&pack).len(), 3);
    assert_eq!(packs::missing_captures(&pack), vec!["hm2.nam", "room.wav"]);
    assert_eq!(
        packs::missing_note(&pack).unwrap(),
        "2 captures missing, run tools/t3k fetch"
    );
    assert_eq!(
        packs::capture_catalog_in(&tp.root, CaptureKind::Nam, v),
        vec![("tp/gain2".to_string(), "gain2".to_string())]
    );
    // A preset that names the missing ones is marked.
    let p = niruaudio::preset::parse_preset(
        &PARAMS,
        &init_with(
            "",
            "pack_nam = \"tp/hm2\"\np2_nam = \"tp/gain2\"\npack_ir = \"tp/room\"",
        ),
        false,
    );
    assert_eq!(packs::preset_missing(&p), 2);
}

#[test]
fn a_relic_pedal_plays_its_capture_in_every_slot_and_a_missing_one_bypasses() {
    let _tp = TestPack::new("relic");
    let (el, er) = render(&init_with(CLEAN, ""));
    let empty = rms(&mono(&el, &er));
    assert!(empty > 1e-3);
    for s in 0..SLOTS {
        let line = type_line(s, Kind::NamPedal);
        let p = slot_prefix(s);
        // INPUT and LEVEL at noon (0 dB), TONE flat, MIX full.
        let knobs = format!("{p}_a = 50\n{p}_b = 50\n{p}_c = 50\n{p}_d = 100");
        let text = init_with(
            &format!("{CLEAN}\n{line}\n{knobs}"),
            &format!("{} = \"tp/gain2\"", slot_key(s)),
        );
        let (l, r) = render(&text);
        let gain = db(rms(&mono(&l, &r)) / empty);
        assert!((gain - 6.02).abs() < 0.3, "slot {s}: {gain:.2} dB");
        // The capture is not on this machine: the pedal passes the dry
        // signal, the same samples as an empty slot.
        let text = init_with(
            &format!("{CLEAN}\n{line}\n{knobs}"),
            &format!("{} = \"tp/hm2\"", slot_key(s)),
        );
        let (ml, mr) = render(&text);
        assert!(
            ml == el && mr == er,
            "slot {s}: a missing capture changes the sound"
        );
        // MIX at half: halfway between dry and twice the dry.
        let half = format!("{p}_a = 50\n{p}_b = 50\n{p}_c = 50\n{p}_d = 50");
        let text = init_with(
            &format!("{CLEAN}\n{line}\n{half}"),
            &format!("{} = \"tp/gain2\"", slot_key(s)),
        );
        let (hl, hr) = render(&text);
        let gain = db(rms(&mono(&hl, &hr)) / empty);
        assert!(
            (gain - 3.52).abs() < 0.5,
            "slot {s} at half mix: {gain:.2} dB"
        );
    }
}

#[test]
fn the_nam_amp_plays_a_pack_capture_and_thames_stands_in_for_a_missing_one() {
    let tp = TestPack::new("amp");
    let (el, er) = render(&init_with(CLEAN, ""));
    let empty = rms(&mono(&el, &er));
    let (l, r) = render(&init_with(CLEAN, "pack_nam = \"tp/gain2\""));
    let gain = db(rms(&mono(&l, &r)) / empty);
    assert!((gain - 6.02).abs() < 0.1, "{gain:.2} dB");
    // The pack capture wins over the user's file.
    let x = riff(SR, 1.0);
    let mut rig = Rig::preset(SR, &init_with(CLEAN, "pack_nam = \"tp/gain2\""));
    rig.shared.set_string(STR_NAM, &tp.file("gain4.nam"));
    let (l, r) = rig.render(&x);
    let gain = db(rms(&mono(&l, &r)) / empty);
    assert!((gain - 6.02).abs() < 0.1, "{gain:.2} dB");
    // Without the pack capture the file plays.
    let mut rig = Rig::preset(SR, &init_with(CLEAN, ""));
    rig.shared.set_string(STR_NAM, &tp.file("gain4.nam"));
    let (l, r) = rig.render(&x);
    let gain = db(rms(&mono(&l, &r)) / empty);
    assert!((gain - 12.04).abs() < 0.1, "{gain:.2} dB");
    // Missing: THAMES on the preset's channel and knobs, the same samples
    // as choosing THAMES.
    let mut rig = Rig::preset(
        SR,
        &init_with("amp = \"NAM Capture\"", "pack_nam = \"tp/hm2\""),
    );
    let (ml, mr) = rig.render(&x);
    assert_eq!(rig.shared.scope[engine::SC_NAM_FALLBACK].get(), 1.0);
    let (tl, tr) = render(&init_with("amp = \"Thames\"", ""));
    assert!(ml == tl && mr == tr, "the stand-in is not THAMES");
    assert!(rms(&mono(&ml, &mr)) > 1e-3);
}

// 0.62.0 stand-in (NIRUBASS sounds)
#[test]
fn stand_in_names_the_amp_that_plays_for_a_missing_capture() {
    let _tp = TestPack::new("stand-in");
    let x = riff(SR, 1.0);
    // A bass preset's capture is missing: LEVIATHAN on the preset's
    // channel and knobs, the same samples as choosing LEVIATHAN.
    let mut rig = Rig::preset(
        SR,
        &init_with(
            "amp = \"NAM Capture\"\nchannel = \"III\"\ncab = \"Bass 8x10\"",
            "pack_nam = \"tp/hm2\"\nstand_in = \"Leviathan\"",
        ),
    );
    let (ml, mr) = rig.render(&x);
    assert_eq!(rig.shared.scope[engine::SC_NAM_FALLBACK].get(), 1.0);
    assert_eq!(engine::stand_in_of(&rig.shared), 6);
    let (vl, vr) = render(&init_with(
        "amp = \"Leviathan\"\nchannel = \"III\"\ncab = \"Bass 8x10\"",
        "",
    ));
    assert!(ml == vl && mr == vr, "the stand-in is not LEVIATHAN");
    let (tl, _) = render(&init_with(
        "amp = \"Thames\"\nchannel = \"III\"\ncab = \"Bass 8x10\"",
        "",
    ));
    assert!(ml != tl, "THAMES stood in");
    // A name that is no built-in amp (or none): THAMES, as before.
    assert_eq!(stand_in_amp(""), (engine::NAM_STAND_IN, 0.0));
    assert_eq!(stand_in_amp("Pack Amp"), (engine::NAM_STAND_IN, 0.0));
    assert_eq!(stand_in_amp(" leviathan "), (6, 0.0));
    assert_eq!(stand_in_amp("Leviathan -3.5"), (6, -3.5));
    assert_eq!(stand_in_amp("Leviathan +2 dB"), (6, 2.0));
    assert_eq!(stand_in_amp("Nothing -3"), (engine::NAM_STAND_IN, 0.0));
    // Its level: 6 dB down is half the samples (Amp Level, before the cab).
    let quiet = |db: &str| {
        render(&init_with(
            "amp = \"NAM Capture\"\nchannel = \"I\"\ncab = \"Off\"\nroom = 0",
            &format!("pack_nam = \"tp/hm2\"\nstand_in = \"Leviathan{db}\""),
        ))
    };
    let (a, _) = quiet("");
    let (b, _) = quiet(" -6");
    let d = db(rms(&b) / rms(&a));
    assert!((d + 6.0).abs() < 0.5, "{d:.2} dB");
    // The capture there: it plays, the stand-in does not.
    let (gl, _) = render(&init_with(
        "amp = \"NAM Capture\"\nchannel = \"III\"\ncab = \"Bass 8x10\"",
        "pack_nam = \"tp/gain2\"\nstand_in = \"Leviathan\"",
    ));
    assert!(gl != vl, "the capture did not play");
    // A preset carries it, and one without it clears it.
    assert!(PRESET_STRINGS.contains(&STR_STAND_IN));
}

#[test]
fn a_pack_ir_plays_as_the_user_ir_and_a_missing_one_falls_back_to_the_british_4x12() {
    let _tp = TestPack::new("ir");
    let (bl, br) = render(&init_with("cab = \"British 4x12\"", ""));
    let (il, ir) = render(&init_with("cab = \"User IR\"", "pack_ir = \"tp/click\""));
    assert!(il != bl, "the pack IR did not play");
    assert!(rms(&mono(&il, &ir)) > 1e-3);
    let (ml, mr) = render(&init_with("cab = \"User IR\"", "pack_ir = \"tp/room\""));
    let diff = ml
        .iter()
        .chain(&mr)
        .zip(bl.iter().chain(&br))
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(
        diff < 1e-5,
        "a missing pack IR is not the British 4x12: {diff}"
    );
}

#[test]
fn every_synth_pedal_plays_in_every_slot_bounded_and_audible() {
    let (el, er) = render(&init_with(CLEAN, ""));
    let empty = rms(&mono(&el, &er));
    for kind in [
        Kind::EnvFilter,
        Kind::StepFilter,
        Kind::RingMod,
        Kind::SquareSynth,
    ] {
        let knobs = kind_defaults(kind).unwrap();
        for s in 0..SLOTS {
            let p = slot_prefix(s);
            let k = format!(
                "{p}_a = {}\n{p}_b = {}\n{p}_c = {}\n{p}_d = {}",
                knobs[0], knobs[1], knobs[2], knobs[3]
            );
            let text = init_with(&format!("{CLEAN}\n{}\n{k}", type_line(s, kind)), "");
            let (l, r) = render(&text);
            assert!(l.iter().chain(&r).all(|v| v.is_finite()));
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak < 2.0, "{kind:?} slot {s}: peak {peak}");
            let lvl = db(rms(&mono(&l, &r)) / empty);
            assert!(
                lvl.abs() < 12.0,
                "{kind:?} slot {s}: {lvl:.1} dB against dry"
            );
            assert!(l != el, "{kind:?} slot {s} changes nothing");
        }
    }
}

#[test]
fn presets_and_projects_keep_the_capture_keys() {
    let _tp = TestPack::new("keys");
    let text = init_with(
        &type_line(0, Kind::NamPedal),
        "p1_nam = \"tp/gain2\"\npack_nam = \"tp/gain2\"\npack_ir = \"tp/click\"",
    );
    let rig = Rig::preset(SR, &text);
    assert_eq!(rig.shared.string(slot_nam(0)), "tp/gain2");
    assert_eq!(rig.shared.string(STR_PACK_NAM), "tp/gain2");
    assert_eq!(rig.shared.string(STR_PACK_IR), "tp/click");
    let state = niruaudio::plugin::save_state::<NiruRig>(&rig.shared);
    let back = niruaudio::plugin::new_shared::<NiruRig>();
    assert!(niruaudio::plugin::load_state::<NiruRig>(&back, &state));
    for i in PRESET_STRINGS {
        assert_eq!(back.string(*i), rig.shared.string(*i), "{}", STRINGS[*i]);
    }
    // A preset without them clears them (every preset is complete).
    let rig2 = Rig::preset(SR, &text);
    rig2.load(FACTORY[0]);
    assert_eq!(rig2.shared.string(slot_nam(0)), "");
    // Swapping two pedals takes the capture along.
    crate::ui::swap_slots(&rig.shared, 0, 2);
    assert_eq!(rig.shared.string(slot_nam(2)), "tp/gain2");
    assert_eq!(rig.shared.string(slot_nam(0)), "");
    assert_eq!(slot_kind(&rig.shared.snapshot(), 2), Kind::NamPedal);
}

/// A model for the real-time tests (a gain of `g`).
fn model_box(tp: &TestPack, g: f32) -> Box<engine::NamBox> {
    let f = tp.data.join(format!("g{g}.nam"));
    std::fs::write(&f, gain_model(g)).unwrap();
    engine::load_nam(&f.to_string_lossy(), SR).unwrap()
}

#[test]
fn nothing_allocates_while_nam_and_synth_pedals_play() {
    use crate::time_tests::alloc_count;
    use niruaudio::plugin::{Context, Transport};
    let tp = TestPack::new("alloc");
    let shared = niruaudio::plugin::new_shared::<NiruRig>();
    let p = niruaudio::preset::parse_preset(&PARAMS, FACTORY[0], true);
    shared.apply(&p.values, &p.name, false);
    let set = |k: Kind, s: usize| {
        let i = slot_kinds(s).iter().position(|q| *q == k).unwrap();
        let b = slot_base(s);
        shared.set(b + S_TYPE, i as f32);
        shared.set(b + S_ON, 1.0);
        let d = kind_defaults(k).unwrap();
        for (j, v) in d.iter().enumerate() {
            shared.set(b + S_A + j, *v);
        }
    };
    set(Kind::NamPedal, 0);
    set(Kind::EnvFilter, 1);
    set(Kind::StepFilter, 2);
    set(Kind::SquareSynth, 3);
    set(Kind::RingMod, 4);
    set(Kind::NamPedal, 5);
    shared.set(DUAL, 1.0);
    let mut eng = engine::Engine::new(SR, shared.clone(), false);
    eng.put_slot_model(0, Some(model_box(&tp, 2.0)));
    eng.put_slot_model(5, Some(model_box(&tp, 0.5)));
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
    for c in x.chunks(512).take(4) {
        l[..c.len()].copy_from_slice(c);
        r[..c.len()].copy_from_slice(c);
        eng.process(&values, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
    }
    // A new capture arrives for pedal 1 while it plays (as the loader
    // delivers it): it goes in under the swap fade.
    let mail = eng.mailboxes();
    mail.slot_nam[0].post(Some(model_box(&tp, 3.0)));
    let mut v2 = values.clone();
    let before = alloc_count::this_thread();
    let mut peak = 0.0f32;
    for c in x.chunks(512) {
        l[..c.len()].copy_from_slice(c);
        r[..c.len()].copy_from_slice(c);
        eng.process(&values, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
        peak = peak.max(l.iter().fold(0.0, |m: f32, v| m.max(v.abs())));
    }
    // Bypass and a type change while playing.
    v2[slot_base(5) + S_ON] = 0.0;
    v2[slot_base(1) + S_TYPE] = slot_kinds(1)
        .iter()
        .position(|k| *k == Kind::StepFilter)
        .unwrap() as f32;
    for c in x.chunks(512) {
        l[..c.len()].copy_from_slice(c);
        r[..c.len()].copy_from_slice(c);
        eng.process(&v2, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
    }
    let used = alloc_count::this_thread() - before;
    assert_eq!(used, 0, "{used} allocations on the audio thread");
    assert!(peak.is_finite() && peak > 1e-3);
    // The new model went in, and the old one waits for the loader.
    mail.slot_nam[0].collect();
}

#[test]
fn a_new_capture_crossfades_without_a_click() {
    use niruaudio::plugin::{Context, Transport};
    let tp = TestPack::new("swap");
    let shared = niruaudio::plugin::new_shared::<NiruRig>();
    let p = niruaudio::preset::parse_preset(&PARAMS, &init_with(CLEAN, ""), true);
    shared.apply(&p.values, &p.name, false);
    let b = slot_base(4);
    let i = slot_kinds(4)
        .iter()
        .position(|q| *q == Kind::NamPedal)
        .unwrap();
    shared.set(b + S_TYPE, i as f32);
    shared.set(b + S_ON, 1.0);
    for (j, v) in [50.0, 50.0, 50.0, 100.0].iter().enumerate() {
        shared.set(b + S_A + j, *v);
    }
    let mut eng = engine::Engine::new(SR, shared.clone(), false);
    eng.put_slot_model(4, Some(model_box(&tp, 1.0)));
    let ctx = Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    // A steady low sine: any jump shows as a large second difference.
    let n = (SR * 1.0) as usize;
    let x: Vec<f32> = (0..n)
        .map(|k| 0.3 * (std::f32::consts::TAU * 110.0 * k as f32 / SR).sin())
        .collect();
    let values = shared.snapshot();
    let mut out = Vec::new();
    let mail = eng.mailboxes();
    for (k, c) in x.chunks(256).enumerate() {
        if k == 40 {
            // Twice as loud: without the fade this would step.
            mail.slot_nam[4].post(Some(model_box(&tp, 2.0)));
        }
        let mut l = c.to_vec();
        let mut r = c.to_vec();
        eng.process(&values, &ctx, &mut l, &mut r);
        out.extend(l);
    }
    let (at, d2) = out
        .windows(3)
        .enumerate()
        .skip(4096)
        .fold((0, 0.0f32), |m, (i, w)| {
            let d = (w[2] - 2.0 * w[1] + w[0]).abs();
            if d > m.1 {
                (i, d)
            } else {
                m
            }
        });
    println!("largest second difference {d2} at {at}");
    // A 110 Hz sine at 0.6 has a second difference of about 0.00012; the
    // fade's corners add about 0.001.
    assert!(d2 < 0.004, "a click: {d2} at {at}");
    let tail = rms(&out[n - 4800..]);
    assert!((db(tail / 0.3 * std::f32::consts::SQRT_2) - 6.02).abs() < 0.3);
}

/// CPU of a real capture as the amp and as a pedal:
/// `NIRURIG_TEST_NAM=/path/model.nam cargo test -p nirurig --release -- --ignored nam_cost --nocapture`
#[test]
#[ignore]
fn nam_cost() {
    let Ok(f) = std::env::var("NIRURIG_TEST_NAM") else {
        println!("set NIRURIG_TEST_NAM to a .nam file");
        return;
    };
    let secs = 10.0;
    let x: Vec<f32> = riff(SR, 1.0)
        .iter()
        .cycle()
        .take((SR * secs) as usize)
        .copied()
        .collect();
    let run = |name: &str, text: &str, amp_file: bool, slot: Option<usize>| {
        let mut best = f64::MAX;
        for _ in 0..3 {
            let mut rig = Rig::preset(SR, text);
            if amp_file {
                rig.shared.set_string(STR_NAM, &f);
            }
            if let Some(s) = slot {
                rig.shared.set_string(slot_nam(s), &f);
            }
            rig.render_blocks(&x[..4800], 256);
            let t = std::time::Instant::now();
            std::hint::black_box(rig.render_blocks(&x, 256));
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!(
            "NAMCOST {name:44} {:6.2} % of a core",
            100.0 * best / secs as f64
        );
    };
    let relic = |s: usize| {
        let p = slot_prefix(s);
        format!(
            "{}\n{p}_a = 50\n{p}_b = 50\n{p}_c = 50\n{p}_d = 100",
            type_line(s, Kind::NamPedal)
        )
    };
    run("Init (THAMES, 4x12)", &init_with("", ""), false, None);
    run(
        "NAM amp",
        &init_with("amp = \"NAM Capture\"", ""),
        true,
        None,
    );
    run(
        "NAM amp + RELIC before the amp",
        &init_with(&format!("amp = \"NAM Capture\"\n{}", relic(0)), ""),
        true,
        Some(0),
    );
    run(
        "THAMES + RELIC before the amp",
        &init_with(&relic(0), ""),
        false,
        Some(0),
    );
    run(
        "THAMES + RELIC in the loop",
        &init_with(&relic(4), ""),
        false,
        Some(4),
    );
    for kind in [
        Kind::EnvFilter,
        Kind::StepFilter,
        Kind::RingMod,
        Kind::SquareSynth,
    ] {
        let d = kind_defaults(kind).unwrap();
        let k = format!(
            "{}\np1_a = {}\np1_b = {}\np1_c = {}\np1_d = {}",
            type_line(0, kind),
            d[0],
            d[1],
            d[2],
            d[3]
        );
        run(
            &format!("THAMES + {:?} before the amp", kind),
            &init_with(&k, ""),
            false,
            None,
        );
    }
}

/// 1.4.1: a RELIC (and the NAM amp) plays a NIRURACK unit from a rack pack
/// (`category` and `unit` in its captures.toml, no pack.toml: the shared
/// outboard catalog reads it, as NIRURACK does) or from the rack's user
/// folder; a unit that is not installed passes the dry signal and says
/// which pack it needs.
#[test]
fn a_relic_pedal_plays_a_nirurack_unit_and_a_missing_one_bypasses() {
    use niruaudio::outboard::{self, Roots};
    let _tp = TestPack::new("rack");
    let data = std::env::temp_dir().join(format!("nirurig-rack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let pack = data.join("packs").join("nirurack-outboard");
    std::fs::create_dir_all(pack.join("nam")).unwrap();
    std::fs::write(pack.join("nam/test-pre--gain-2.nam"), gain_model(2.0)).unwrap();
    std::fs::write(
        pack.join("captures.toml"),
        "[[capture]]\nfile = \"test-pre--gain-2.nam\"\nkind = \"nam\"\n\
         title = \"Test Pre: Gain 2\"\ncreator = \"x\"\nlicense = \"t3k\"\n\
         category = \"channel\"\nunit = \"test-pre\"\n",
    )
    .unwrap();
    let user = data.join("rack").join("user");
    std::fs::create_dir_all(user.join("My Pre")).unwrap();
    std::fs::write(user.join("My Pre/hot.nam"), gain_model(4.0)).unwrap();
    outboard::set_roots(Roots {
        packs: Some(data.join("packs")),
        user: Some(user.clone()),
    });
    let r = outboard::unit_ref("test-pre", "test-pre--gain-2");
    assert_eq!(r, "rack:test-pre/test-pre--gain-2");
    assert_eq!(
        packs::capture_path(&r, CaptureKind::Nam).unwrap(),
        pack.join("nam/test-pre--gain-2.nam")
    );
    // Joined to a preset's folder by a preset menu, it still resolves.
    let joined = format!("/home/x/presets/{r}");
    assert_eq!(
        packs::capture_path(&joined, CaptureKind::Nam).unwrap(),
        pack.join("nam/test-pre--gain-2.nam")
    );
    assert!(
        packs::nam_label(&r).starts_with("TEST PRE"),
        "{}",
        packs::nam_label(&r)
    );
    // In the capture list after the pack captures; the user's unit too.
    let list = packs::capture_catalog(CaptureKind::Nam);
    let i_pack = list.iter().position(|(x, _)| x == "tp/gain2").unwrap();
    let i_rack = list.iter().position(|(x, _)| *x == r).unwrap();
    assert!(i_pack < i_rack);
    let mine = outboard::unit_ref("user:My Pre", "hot");
    assert!(list.iter().any(|(x, _)| *x == mine), "{list:?}");
    assert!(
        !list.iter().any(|(x, _)| x.contains("niru-wire")),
        "NIRU WIRE is the rack's"
    );
    // An IR slot never sees rack units.
    assert!(packs::capture_catalog(CaptureKind::Ir)
        .iter()
        .all(|(x, _)| !outboard::is_ref(x)));
    // A unit of the outboard pack that is not here: missing, with the pack.
    let gone = "rack:neve-1073lb/neve-1073lb--neve-1073-line-10";
    match packs::capture_path(gone, CaptureKind::Nam) {
        Err(CaptureError::Missing(m)) => assert!(m.contains("nirurack-outboard"), "{m}"),
        o => panic!("{o:?}"),
    }
    assert_eq!(packs::nam_label(gone), "NEVE 1073LB");
    // Played in a RELIC: +6 dB from the gain of 2, +12 from the user's 4;
    // the missing one is the same samples as an empty slot.
    let (el, er) = render(&init_with(CLEAN, ""));
    let empty = rms(&mono(&el, &er));
    let s = 0;
    let line = type_line(s, Kind::NamPedal);
    let knobs = "p1_a = 50\np1_b = 50\np1_c = 50\np1_d = 100";
    for (rf, want) in [(r.as_str(), 6.02), (mine.as_str(), 12.04)] {
        let text = init_with(
            &format!("{CLEAN}\n{line}\n{knobs}"),
            &format!("{} = \"{rf}\"", slot_key(s)),
        );
        let (l, rr) = render(&text);
        let gain = db(rms(&mono(&l, &rr)) / empty);
        assert!((gain - want).abs() < 0.3, "{rf}: {gain:.2} dB");
    }
    let text = init_with(
        &format!("{CLEAN}\n{line}\n{knobs}"),
        &format!("{} = \"{gone}\"", slot_key(s)),
    );
    let (ml, mr) = render(&text);
    assert!(
        ml == el && mr == er,
        "a missing rack unit changes the sound"
    );
    // The NAM amp plays one too.
    let text = init_with(CLEAN, &format!("pack_nam = \"{r}\""));
    let (al, ar) = render(&text);
    let gain = db(rms(&mono(&al, &ar)) / empty);
    assert!((gain - 6.02).abs() < 0.5, "the NAM amp: {gain:.2} dB");
    outboard::set_roots(Roots {
        packs: None,
        user: None,
    });
    let _ = std::fs::remove_dir_all(&data);
}
