#![allow(clippy::needless_range_loop)]
//! The 1.3 additions: HALO's DC blocker after a NAM capture, GROTTO (the
//! convolution reverb pedal) and the post reverb's IR space, and tempo
//! sync for the time based pedals. Every test makes its own pack in a
//! temporary folder (CI has no packs).
use super::tests::{db, riff, rms, Rig, SR};
use super::*;
use crate::packs;
use std::path::PathBuf;

/// A NAM model that is a gain and an offset: y = g x + bias.
fn offset_model(g: f32, bias: f32) -> String {
    format!(
        r#"{{"version": "0.5.0", "architecture": "Linear", "config": {{"receptive_field": 1, "bias": true}}, "weights": [{g}, {bias}], "sample_rate": 48000.0}}"#
    )
}

/// A pack `tp` in a temporary folder: `nam/dc.nam` (unity gain with a DC
/// offset), `nam/gain1.nam`, and the IRs the tests write with `ir`. The
/// packs folder is this thread's while it lives.
pub struct TestPack {
    data: PathBuf,
    root: PathBuf,
}

impl TestPack {
    pub fn new(name: &str) -> TestPack {
        let data = std::env::temp_dir().join(format!("nirurig-v13-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let root = data.join("packs");
        let tp = root.join("tp");
        for d in ["nam", "irs", "presets"] {
            std::fs::create_dir_all(tp.join(d)).unwrap();
        }
        std::fs::write(
            tp.join("pack.toml"),
            "name = \"Test Pack\"\nversion = \"1.0.0\"\nrequires = \"nirurig >= 1.3\"\n",
        )
        .unwrap();
        // About -54 dBFS of DC, as a real capture can have.
        std::fs::write(tp.join("nam/dc.nam"), offset_model(1.0, 0.002)).unwrap();
        std::fs::write(tp.join("nam/gain1.nam"), offset_model(1.0, 0.0)).unwrap();
        std::fs::write(
            tp.join("captures.toml"),
            "[[capture]]\nfile = \"dc.nam\"\nkind = \"nam\"\n\n\
             [[capture]]\nfile = \"cave.wav\"\nkind = \"ir\"\n",
        )
        .unwrap();
        packs::TEST_ROOT.with(|t| *t.borrow_mut() = Some(root.clone()));
        TestPack { data, root }
    }

    /// Write `irs/<stem>.wav` (one or two channels) at `sr`.
    pub fn ir(&self, stem: &str, chans: &[Vec<f32>], sr: f32) {
        let l = chans[0].clone();
        let r = chans.get(1).cloned().unwrap_or_else(|| l.clone());
        let path = self.root.join("tp/irs").join(format!("{stem}.wav"));
        niruaudio::rack::write_wav(&path, sr, l, r);
        if chans.len() == 1 {
            // write_wav writes two channels: make it a real mono file.
            mono_wav(&path, &chans[0], sr);
        }
    }
}

impl Drop for TestPack {
    fn drop(&mut self) {
        packs::TEST_ROOT.with(|t| *t.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

/// A mono 32 bit float WAV.
fn mono_wav(path: &std::path::Path, x: &[f32], sr: f32) {
    let mut b = Vec::new();
    let data = (x.len() * 4) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(sr as u32).to_le_bytes());
    b.extend_from_slice(&(sr as u32 * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for v in x {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// The Init preset with `extra` parameter lines and `strings`.
pub fn init_with(extra: &str, strings: &str) -> String {
    format!("{}\n{extra}\n[strings]\n{strings}\n", FACTORY[0])
}

/// A rig that changes nothing but what is in the slots: the NAM amp with
/// no capture (it passes the signal), no cab, no room.
pub const CLEAN: &str = "amp = \"NAM Capture\"\ncab = \"Off\"\nroom = 0";

pub fn mono(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

pub fn slot_prefix(s: usize) -> String {
    if s < PRE_SLOTS {
        format!("p{}", s + 1)
    } else {
        format!("l{}", s - PRE_SLOTS + 1)
    }
}

pub fn type_line(s: usize, kind: Kind) -> String {
    let names = if s < PRE_SLOTS { PRE_NAMES } else { LOOP_NAMES };
    let i = slot_kinds(s).iter().position(|k| *k == kind).unwrap();
    format!(
        "{}_type = \"{}\"\n{}_on = \"On\"",
        slot_prefix(s),
        names[i],
        slot_prefix(s)
    )
}

fn knobs(s: usize, k: [f32; 4]) -> String {
    let p = slot_prefix(s);
    format!(
        "{p}_a = {}\n{p}_b = {}\n{p}_c = {}\n{p}_d = {}",
        k[0], k[1], k[2], k[3]
    )
}

/// `x` then `secs` of silence.
fn with_silence(x: &[f32], secs: f32) -> Vec<f32> {
    let mut v = x.to_vec();
    v.extend(std::iter::repeat_n(0.0, (secs * SR) as usize));
    v
}

// ---- HALO after a NAM capture -----------------------------------------------------------

/// HALO (FREQ 45, no drift, all wet, TONE open) in slot `s`.
fn halo(s: usize) -> String {
    format!(
        "{}\n{}",
        type_line(s, Kind::RingMod),
        knobs(s, [45.0, 0.0, 100.0, 100.0])
    )
}

#[test]
fn halo_after_a_nam_capture_does_not_ring_its_dc_into_a_tone() {
    let _tp = TestPack::new("halo");
    let x = with_silence(&riff(SR, 1.0), 1.5);
    let tail = |l: &[f32], r: &[f32]| {
        let m = mono(l, r);
        db(rms(&m[m.len() - (0.5 * SR) as usize..]))
    };
    // RELIC (a capture with a DC offset) before HALO.
    let relic = format!(
        "{}\n{}",
        type_line(0, Kind::NamPedal),
        knobs(0, [50.0, 50.0, 50.0, 100.0])
    );
    let text = init_with(
        &format!("{CLEAN}\n{relic}\n{}", halo(1)),
        "p1_nam = \"tp/dc\"",
    );
    let mut rig = Rig::preset(SR, &text);
    let (l, r) = rig.render(&x);
    let t = tail(&l, &r);
    // Without the blocker the DC comes out as a steady tone near -57 dBFS.
    assert!(t < -110.0, "RELIC then HALO: the tail is {t:.1} dBFS");
    // The NAM Capture amp before HALO in the loop.
    let text = init_with(
        &format!(
            "amp = \"NAM Capture\"\ncab = \"Off\"\nroom = 0\n{}",
            halo(PRE_SLOTS)
        ),
        "pack_nam = \"tp/dc\"",
    );
    let mut rig = Rig::preset(SR, &text);
    let (l, r) = rig.render(&x);
    let t = tail(&l, &r);
    assert!(t < -110.0, "the NAM amp then HALO: the tail is {t:.1} dBFS");
    // The carrier still rings the playing.
    let m = mono(&l, &r);
    assert!(db(rms(&m[..SR as usize])) > -40.0);
}

#[test]
fn a_nam_captures_dc_offset_is_blocked_with_the_cab_off() {
    let _tp = TestPack::new("dc");
    let x = with_silence(&riff(SR, 1.0), 1.5);
    let tail = |l: &[f32], r: &[f32]| {
        let m = mono(l, r);
        db(rms(&m[m.len() - (0.5 * SR) as usize..]))
    };
    // The NAM Capture amp, cab Off: the offset (-54 dBFS) is gone.
    let (l, r) = Rig::preset(SR, &init_with(CLEAN, "pack_nam = \"tp/dc\"")).render(&x);
    let t = tail(&l, &r);
    assert!(t < -100.0, "the NAM amp: {t:.1} dBFS of DC");
    // RELIC in the loop and before the amp.
    for s in [0, PRE_SLOTS] {
        let relic = format!(
            "{}\n{}",
            type_line(s, Kind::NamPedal),
            knobs(s, [50.0, 50.0, 50.0, 100.0])
        );
        let key = format!("{}_nam = \"tp/dc\"", slot_prefix(s));
        let (l, r) = Rig::preset(SR, &init_with(&format!("{CLEAN}\n{relic}"), &key)).render(&x);
        let t = tail(&l, &r);
        assert!(t < -100.0, "RELIC in slot {s}: {t:.1} dBFS of DC");
    }
    // The playing is untouched: the unity capture with and without an
    // offset differ only below a few Hz.
    let (a, _) = Rig::preset(SR, &init_with(CLEAN, "pack_nam = \"tp/gain1\"")).render(&x);
    let (b, _) = Rig::preset(SR, &init_with(CLEAN, "pack_nam = \"tp/dc\"")).render(&x);
    let d: Vec<f32> = a.iter().zip(&b).map(|(p, q)| p - q).collect();
    let peak = d.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak <= 0.002 + 1e-6, "{peak}");
}

#[test]
fn halo_blocks_dc_only_after_a_capture() {
    use crate::synth::Synth;
    let k = [0.45, 0.0, 1.0, 1.0];
    let run = |dc: bool| {
        let mut s = Synth::new(SR);
        s.set_dc_block(dc);
        s.prepare(Kind::RingMod, k, true);
        (0..SR as usize)
            .map(|_| s.run(Kind::RingMod, 0.01))
            .collect::<Vec<f32>>()
    };
    let off = run(false);
    let on = run(true);
    let late = |y: &[f32]| db(rms(&y[y.len() / 2..]));
    // A constant input rings at the carrier without the blocker (the 1.2
    // behaviour, which older chains keep) and dies away with it.
    assert!(late(&off) > -45.0, "{}", late(&off));
    assert!(late(&on) < -120.0, "{}", late(&on));
}

// ---- GROTTO and the IR space ---------------------------------------------------------------

/// A decaying noise burst of `secs` (a reverb-like IR), seeded.
fn noise_ir(secs: f32, seed: u32, onset: usize) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let mut x = seed.max(1);
    let mut v = vec![0.0f32; onset + n];
    for i in 0..n {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let r = (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
        v[onset + i] = r * (-3.0 * i as f32 / n as f32).exp();
    }
    v
}

/// GROTTO (LENGTH, TONE, MIX, PRE) in slot `s`.
fn grotto(s: usize, k: [f32; 4]) -> String {
    format!("{}\n{}", type_line(s, Kind::IrVerb), knobs(s, k))
}

fn ir_box(chans: Vec<Vec<f32>>, share: f32, sides: usize) -> Box<crate::irverb::IrBox> {
    let d = crate::irverb::IrData::from_channels(chans, SR);
    crate::irverb::IrBox::build(&d, share, sides, "tp/x", 0)
}

fn impulse(n: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; n];
    v[0] = 1.0;
    v
}

fn peak_at(y: &[f32]) -> usize {
    y.iter()
        .enumerate()
        .fold(
            (0, 0.0f32),
            |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
        )
        .0
}

/// Run `x` through an IR player in blocks of 64 (both sides fed `x`).
fn play(p: &mut crate::irverb::IrVerb, x: &[f32], two: bool) -> (Vec<f32>, Vec<f32>) {
    let mut l = x.to_vec();
    let mut r = x.to_vec();
    for (a, b) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
        if two {
            p.wet(a, Some(b));
        } else {
            p.wet(a, None);
        }
    }
    (l, r)
}

#[test]
fn grotto_plays_the_ir_with_no_latency_and_the_pre_delay() {
    use crate::irverb::IrVerb;
    let h = noise_ir(0.5, 7, 100);
    let mut p = IrVerb::new(SR, 1);
    p.set(0.5, 0.0, true);
    p.offer(Some(ir_box(vec![h.clone()], 1.0, 1)));
    let (y, _) = play(&mut p, &impulse(h.len() + 4800), false);
    // Nothing before the IR's own onset: no latency.
    assert!(
        y[..100].iter().all(|v| v.abs() < 1e-6),
        "output before the onset"
    );
    assert!(y[100].abs() > 1e-3);
    // The IR itself, scaled (unit energy, 3 dB under the dry): TONE at
    // noon is flat (no filter).
    let e: f64 = h.iter().map(|v| (*v as f64).powi(2)).sum();
    let g = 0.7 / e.sqrt() as f32;
    let err: f64 = h
        .iter()
        .zip(&y)
        .map(|(a, b)| ((a * g - b) as f64).powi(2))
        .sum();
    let sig: f64 = h.iter().map(|a| ((a * g) as f64).powi(2)).sum();
    let snr = 10.0 * (sig / err).log10();
    assert!(snr > 80.0, "the output is not the IR: {snr:.1} dB");
    // Beyond the IR: silence.
    assert!(y[h.len() + 2400..].iter().all(|v| v.abs() < 1e-4));
    // PRE 50 %: 62.5 ms later.
    let mut p = IrVerb::new(SR, 1);
    p.set(0.5, crate::irverb::pre_ms(50.0), true);
    p.offer(Some(ir_box(vec![impulse(1)], 1.0, 1)));
    let (y, _) = play(&mut p, &impulse(9600), false);
    assert_eq!(peak_at(&y), (0.0625 * SR) as usize, "pre-delay");
}

#[test]
fn grotto_is_stereo_with_a_stereo_ir_and_mono_safe_otherwise() {
    use crate::irverb::IrVerb;
    let mut a = vec![0.0f32; 1000];
    let mut b = vec![0.0f32; 1000];
    a[0] = 1.0;
    b[500] = 1.0;
    // Two sides, a stereo IR: left to left, right to right.
    let mut p = IrVerb::new(SR, 2);
    p.set(0.5, 0.0, true);
    p.offer(Some(ir_box(vec![a.clone(), b.clone()], 1.0, 2)));
    let (l, r) = play(&mut p, &impulse(4096), true);
    assert_eq!(peak_at(&l), 0);
    assert_eq!(peak_at(&r), 500);
    // One side: the IR's mid, both taps at half.
    let mut p = IrVerb::new(SR, 1);
    p.set(0.5, 0.0, true);
    p.offer(Some(ir_box(vec![a.clone(), b.clone()], 1.0, 1)));
    let (m, _) = play(&mut p, &impulse(4096), false);
    assert!(
        (m[0] - m[500]).abs() < 0.05 * m[0].abs(),
        "{} {}",
        m[0],
        m[500]
    );
    // Two sides, a mono IR: the same on both.
    let mut p = IrVerb::new(SR, 2);
    p.set(0.5, 0.0, true);
    p.offer(Some(ir_box(vec![b], 1.0, 2)));
    let (l, r) = play(&mut p, &impulse(4096), true);
    assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-5));
    assert!(l[500].abs() > 0.1);
}

#[test]
fn grotto_length_trims_the_ir_with_a_smooth_fade() {
    use crate::irverb::{length_share, IrData};
    let h = noise_ir(2.0, 3, 0);
    let d = IrData::from_channels(vec![h.clone()], SR);
    // All of it: the IR untouched (scaled).
    let full = d.filters(1.0, 1);
    assert_eq!(full[0].len(), h.len());
    let g = full[0][10] / h[10];
    assert!(full[0]
        .iter()
        .zip(&h)
        .all(|(a, b)| (a - g * b).abs() < 1e-6));
    assert_eq!(length_share(100.0), 1.0);
    // Half: half as long, fading out from 40 % of what is kept, to zero.
    let half = d.filters(0.5, 1);
    let n = half[0].len();
    assert_eq!(n, h.len() / 2);
    let from = (n as f32 * 0.4) as usize;
    assert!(half[0][..from].iter().zip(&full[0]).all(|(a, b)| a == b));
    let env: Vec<f32> = half[0][from..]
        .iter()
        .zip(&full[0][from..])
        .filter(|(_, b)| b.abs() > 1e-6)
        .map(|(a, b)| a / b)
        .collect();
    assert!(
        env.windows(2).all(|w| w[1] <= w[0] + 1e-4),
        "the fade is not falling"
    );
    assert!(env[0] > 0.99 && *env.last().unwrap() < 1e-3);
    // The same scale: a shorter IR is not louder.
    assert_eq!(half[0][5], full[0][5]);
    // The knob: 3 % at the bottom, rising.
    assert!((length_share(0.0) - 0.03).abs() < 1e-6);
    assert!(length_share(50.0) > length_share(25.0));
}

#[test]
fn grotto_in_every_slot_plays_and_a_missing_ir_passes_the_dry_signal() {
    let tp = TestPack::new("grotto");
    tp.ir("cave", &[noise_ir(1.0, 5, 0), noise_ir(1.0, 9, 0)], 44100.0);
    let x = with_silence(&riff(SR, 1.0), 0.5);
    let render = |text: &str| Rig::preset(SR, text).render(&x);
    let (el, er) = render(&init_with(CLEAN, ""));
    let dry = rms(&mono(&el, &er));
    for s in 0..SLOTS {
        let p = slot_prefix(s);
        let g = grotto(s, [100.0, 50.0, 100.0, 0.0]);
        let (l, r) = render(&init_with(
            &format!("{CLEAN}\n{g}"),
            &format!("{p}_ir = \"tp/cave\""),
        ));
        let m = mono(&l, &r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        // All wet, in reach of the dry.
        let rel = db(rms(&m) / dry);
        assert!(rel > -12.0 && rel < 3.0, "slot {s}: wet {rel:.1} dB");
        // The tail rings after the playing stops.
        let tail = db(rms(&m[x.len() - (0.4 * SR) as usize..]));
        assert!(tail > -60.0, "slot {s}: no tail ({tail:.1})");
        // Not fetched: the dry signal, sample for sample.
        let (ml, mr) = render(&init_with(
            &format!("{CLEAN}\n{g}"),
            &format!("{p}_ir = \"tp/hall\""),
        ));
        assert!(
            ml == el && mr == er,
            "slot {s}: a missing IR changes the sound"
        );
        // None chosen: the same.
        let (nl, nr) = render(&init_with(&format!("{CLEAN}\n{g}"), ""));
        assert!(nl == el && nr == er, "slot {s}: no IR changes the sound");
    }
    // The browser marks a preset whose IR is missing; the pack's list of
    // captures counts what is not there.
    let pre = niruaudio::preset::parse_preset(
        &PARAMS,
        &init_with(&grotto(0, [100.0, 50.0, 50.0, 0.0]), "p1_ir = \"tp/hall\""),
        true,
    );
    assert_eq!(packs::preset_missing(&pre), 1);
    let pack = packs::read_pack(&tp.root.join("tp"), packs::RIG_VERSION).unwrap();
    assert!(packs::missing_captures(&pack).is_empty());
    std::fs::remove_file(tp.root.join("tp/irs/cave.wav")).unwrap();
    assert_eq!(packs::missing_captures(&pack), vec!["cave.wav".to_string()]);
}

#[test]
fn the_ir_space_plays_a_stereo_ir_after_the_cab() {
    let tp = TestPack::new("space");
    tp.ir("hall", &[noise_ir(0.8, 11, 0), noise_ir(0.8, 13, 0)], SR);
    let x = with_silence(&riff(SR, 1.0), 0.5);
    let render = |text: &str| Rig::preset(SR, text).render(&x);
    let (el, er) = render(&init_with(CLEAN, ""));
    let space = "rev_on = \"On\"\nrev_space = \"IR\"\nrev_mix = 100\nrev_decay = 30000";
    let (l, r) = render(&init_with(
        &format!("{CLEAN}\n{space}"),
        "rev_ir = \"tp/hall\"",
    ));
    assert!(l != el, "the IR space did not play");
    // A stereo IR on a mono rig: the sides differ.
    let side = rms(&l.iter().zip(&r).map(|(a, b)| a - b).collect::<Vec<_>>());
    assert!(db(side / rms(&mono(&l, &r))) > -20.0, "no width");
    // Missing: the rig as without it.
    let (ml, mr) = render(&init_with(
        &format!("{CLEAN}\n{space}"),
        "rev_ir = \"tp/gone\"",
    ));
    assert!(ml == el && mr == er);
    // Decay trims it: a shorter tail.
    let short = space.replace("30000", "200");
    let (sl, sr) = render(&init_with(
        &format!("{CLEAN}\n{short}"),
        "rev_ir = \"tp/hall\"",
    ));
    let tail = |a: &[f32], b: &[f32]| db(rms(&mono(a, b)[x.len() - (0.3 * SR) as usize..]));
    assert!(tail(&sl, &sr) < tail(&l, &r) - 20.0);
}

#[test]
fn grotto_stays_finite_without_denormals_and_its_tail_ends() {
    let tp = TestPack::new("finite");
    tp.ir("cave", &[noise_ir(1.5, 5, 0)], SR);
    let x = with_silence(&riff(SR, 1.0), 3.0);
    let g = grotto(PRE_SLOTS, [100.0, 20.0, 60.0, 40.0]);
    let mut rig = Rig::preset(
        SR,
        &init_with(&format!("{CLEAN}\n{g}"), "l1_ir = \"tp/cave\""),
    );
    let (l, r) = rig.render(&x);
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    let sub = l
        .iter()
        .chain(&r)
        .filter(|v| **v != 0.0 && v.abs() < f32::MIN_POSITIVE)
        .count();
    assert_eq!(sub, 0, "denormals in the output");
    let end = &l[l.len() - (0.5 * SR) as usize..];
    assert!(end.iter().all(|v| v.abs() < 1e-5), "the tail does not end");
    // Extreme input stays finite.
    let loud: Vec<f32> = x.iter().map(|v| v * 300.0).collect();
    let (l, r) = rig.render(&loud);
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
}

#[test]
fn nothing_allocates_while_grotto_plays_and_its_ir_changes() {
    use crate::time_tests::alloc_count;
    use niruaudio::plugin::{Context, Transport};
    let _tp = TestPack::new("alloc");
    let shared = niruaudio::plugin::new_shared::<NiruRig>();
    let p = niruaudio::preset::parse_preset(&PARAMS, FACTORY[0], true);
    shared.apply(&p.values, &p.name, false);
    for s in [0, PRE_SLOTS] {
        let i = slot_kinds(s)
            .iter()
            .position(|q| *q == Kind::IrVerb)
            .unwrap();
        shared.set(slot_base(s) + S_TYPE, i as f32);
        shared.set(slot_base(s) + S_ON, 1.0);
    }
    shared.set(REV_ON, 1.0);
    shared.set(REV_SPACE, REV_IR as f32);
    shared.set(DUAL, 1.0);
    let mut eng = engine::Engine::new(SR, shared.clone(), false);
    let mail = eng.mailboxes();
    let stereo = || vec![noise_ir(1.0, 1, 0), noise_ir(1.0, 2, 0)];
    mail.slot_ir[0].post(Some(ir_box(stereo(), 1.0, 1)));
    mail.slot_ir[PRE_SLOTS].post(Some(ir_box(stereo(), 1.0, 2)));
    mail.post_ir.post(Some(ir_box(stereo(), 1.0, 2)));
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
    let mut run = |eng: &mut engine::Engine, v: &[f32], blocks: usize| {
        let mut peak = 0.0f32;
        for c in x.chunks(512).take(blocks) {
            l[..c.len()].copy_from_slice(c);
            r[..c.len()].copy_from_slice(c);
            eng.process(v, &ctx, &mut l[..c.len()], &mut r[..c.len()]);
            peak = peak.max(l.iter().fold(0.0, |m: f32, v| m.max(v.abs())));
        }
        peak
    };
    run(&mut eng, &values, 4);
    // A new LENGTH arrives while it plays: it crossfades in.
    mail.slot_ir[0].post(Some(ir_box(stereo(), 0.3, 1)));
    mail.post_ir.post(Some(ir_box(stereo(), 0.5, 2)));
    // Bypass and a type change while it rings (later).
    let mut v2 = values.clone();
    v2[slot_base(PRE_SLOTS) + S_ON] = 0.0;
    v2[slot_base(0) + S_TYPE] = 0.0;
    let before = alloc_count::this_thread();
    let peak = run(&mut eng, &values, 60);
    run(&mut eng, &v2, 30);
    let used = alloc_count::this_thread() - before;
    assert_eq!(used, 0, "{used} allocations on the audio thread");
    assert!(peak.is_finite() && peak > 1e-3);
    for m in mail.slot_ir.iter().chain([&mail.post_ir]) {
        m.collect();
    }
}

fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let ns: u64 = s.split_whitespace().next()?.parse().ok()?;
    Some(ns as f64 * 1e-9)
}

/// The cost of a 20 s stereo IR (`cargo test -p nirurig --release --lib
/// grotto_cost -- --ignored --nocapture`): the IR player alone, GROTTO in
/// the loop and the IR space, per instance, at 48 kHz in host blocks of 64
/// and 256.
#[test]
#[ignore]
fn grotto_cost() {
    use crate::irverb::IrVerb;
    let tp = TestPack::new("cost");
    let long = vec![noise_ir(20.0, 1, 0), noise_ir(20.0, 2, 0)];
    tp.ir("cave20", &long, SR);
    let secs = 10.0;
    let x = riff(SR, 1.0);
    let n = (SR * secs) as usize;
    let x: Vec<f32> = x.iter().cycle().take(n).copied().collect();
    let share = |f: &mut dyn FnMut()| {
        let mut best = f64::MAX;
        for _ in 0..3 {
            let (t, c0) = (std::time::Instant::now(), thread_cpu());
            f();
            best = best.min(match (c0, thread_cpu()) {
                (Some(a), Some(b)) if b > a => b - a,
                _ => t.elapsed().as_secs_f64(),
            });
        }
        best / secs as f64 * 100.0
    };
    for block in [64usize, 256] {
        for sides in [1usize, 2] {
            let mut p = IrVerb::new(SR, sides);
            p.set(0.5, 0.0, true);
            p.offer(Some(ir_box(long.clone(), 1.0, sides)));
            let c = share(&mut || {
                let mut l = x.clone();
                let mut r = x.clone();
                for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                    p.wet(a, (sides == 2).then_some(b));
                }
            });
            eprintln!(
                "IR player, 20 s stereo IR, {sides} side(s), block {block}: {c:.2} % of a core"
            );
        }
        let init = init_with(CLEAN, "");
        let mut rig = Rig::preset(SR, &init);
        let base = share(&mut || {
            rig.render_blocks(&x, block);
        });
        for (what, extra, strings) in [
            (
                "GROTTO in loop 1",
                grotto(PRE_SLOTS, [100.0, 50.0, 50.0, 0.0]),
                "l1_ir = \"tp/cave20\"",
            ),
            (
                "the IR space",
                "rev_on = \"On\"\nrev_space = \"IR\"\nrev_decay = 30000".to_string(),
                "rev_ir = \"tp/cave20\"",
            ),
        ] {
            let text = init_with(&format!("{CLEAN}\n{extra}"), strings);
            let mut rig = Rig::preset(SR, &text);
            rig.render(&x[..4800]);
            let c = share(&mut || {
                rig.render_blocks(&x, block);
            });
            eprintln!(
                "rig with {what} (20 s stereo IR), block {block}: {c:.2} % (the rig alone {base:.2} %)"
            );
        }
    }
}

// ---- Tempo sync -----------------------------------------------------------------------------

/// Render `x` at `bpm` in blocks of 256; `playing`: the host's song
/// position runs from 0.
fn render_at(rig: &mut Rig, x: &[f32], bpm: f64, playing: bool) -> (Vec<f32>, Vec<f32>) {
    use niruaudio::plugin::{Context, Transport};
    let mut l = x.to_vec();
    let mut r = x.to_vec();
    let mut pos = 0usize;
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        let ctx = Context {
            transport: Transport {
                offline: true,
                playing,
                tempo: bpm,
                beats: playing.then_some(pos as f64 / SR as f64 * bpm / 60.0),
                ..Transport::default()
            },
            shared: &rig.shared,
            sample_rate: rig.sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let values = rig.shared.snapshot();
        rig.p.process(&values, &ctx, a, b);
        pos += a.len();
    }
    (l, r)
}

fn sync_line(s: usize, note: &str) -> String {
    format!("{}_sync = \"{note}\"", slot_prefix(s))
}

#[test]
fn a_synced_delay_pedal_echoes_on_the_note_value() {
    let mut x = vec![0.0f32; (2.0 * SR) as usize];
    x[100] = 0.5;
    // QUARTZ, no feedback, all wet; TIME at 0 (20 ms) is ignored when synced.
    for s in [0, PRE_SLOTS] {
        let d = format!(
            "{}\n{}\n{}",
            type_line(s, Kind::DigitalDelay),
            knobs(s, [0.0, 0.0, 100.0, 100.0]),
            sync_line(s, "1/4")
        );
        for (bpm, ms) in [(120.0, 500.0), (90.0, 666.667), (0.0, 500.0)] {
            let mut rig = Rig::preset(SR, &init_with(&format!("{CLEAN}\n{d}"), ""));
            let (l, r) = render_at(&mut rig, &x, bpm, false);
            let at = peak_at(&mono(&l, &r)) as f32 - 100.0;
            let want = ms / 1000.0 * SR;
            // Before the amp the echo passes the oversampler's filters
            // (their group delay).
            let tol = if s < PRE_SLOTS { 16.0 } else { 2.0 };
            assert!(
                (at - want).abs() < tol,
                "slot {s} at {bpm} bpm: {at} not {want}"
            );
        }
        // 1/8 D at 120: 375 ms.
        let d = d.replace("\"1/4\"", "\"1/8 D\"");
        let mut rig = Rig::preset(SR, &init_with(&format!("{CLEAN}\n{d}"), ""));
        let (l, r) = render_at(&mut rig, &x, 120.0, true);
        let at = peak_at(&mono(&l, &r)) as f32 - 100.0;
        assert!((at - 0.375 * SR).abs() < 16.0, "slot {s}: {at}");
    }
}

#[test]
fn lattice_steps_on_the_note_value_and_locks_to_the_song() {
    use crate::synth::Synth;
    let k = [0.5, 1.0, 0.5, 1.0];
    // Free running at the note's rate: 1/4 at 120 is 2 Hz, two cycles a
    // second.
    let mut s = Synth::new(SR);
    s.prepare(Kind::StepFilter, k, true);
    s.set_step_sync(Some(2.0), None);
    let p0 = s.step_phase().0;
    for _ in 0..SR as usize {
        s.run(Kind::StepFilter, 0.0);
    }
    let (p1, rate) = s.step_phase();
    assert_eq!(rate, 2.0);
    let d = (p1 - p0).rem_euclid(1.0);
    assert!(d.min(1.0 - d) < 1e-3, "{p0} {p1}");
    // Locked: wherever it was, the cycle follows the song position.
    let mut s = Synth::new(SR);
    s.prepare(Kind::StepFilter, k, true);
    for _ in 0..1234 {
        s.run(Kind::StepFilter, 0.0);
    }
    let note = 1.0; // a quarter
    let mut pos = 0.0f64;
    for _ in 0..200 {
        let want = (pos / note).rem_euclid(1.0) as f32;
        s.set_step_sync(Some(2.0), Some(want));
        assert!((s.step_phase().0 - want).abs() < 1e-3 || pos == 0.0);
        for _ in 0..256 {
            s.run(Kind::StepFilter, 0.0);
        }
        pos += 256.0 / SR as f64 * 2.0;
    }
    // Off again: the RATE knob.
    s.set_step_sync(None, None);
    assert_eq!(s.step_phase().1, step_rate_hz(50.0));
}

/// The period of `x`'s loudness (samples), between `lo` and `hi`.
fn envelope_period(x: &[f32], lo: usize, hi: usize) -> usize {
    let w = 480;
    let env: Vec<f32> = x
        .chunks(w)
        .map(|c| c.iter().map(|v| v.abs()).sum::<f32>() / w as f32)
        .collect();
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let e: Vec<f32> = env.iter().map(|v| v - mean).collect();
    let mut best = (0, f32::MIN);
    for lag in lo / w..hi / w {
        let c: f32 =
            e.iter().zip(&e[lag..]).map(|(a, b)| a * b).sum::<f32>() / (e.len() - lag) as f32;
        if c > best.1 {
            best = (lag, c);
        }
    }
    best.0 * w
}

#[test]
fn a_synced_tremolo_pulses_on_the_note_value() {
    let x = super::tests::sine(SR, 220.0, -12.0, (6.0 * SR) as usize);
    for (note, secs) in [("1/4", 0.5), ("1/2 D", 1.5), ("1/8", 0.25)] {
        let t = format!(
            "{}\n{}\n{}",
            type_line(PRE_SLOTS, Kind::Tremolo),
            knobs(PRE_SLOTS, [0.0, 100.0, 100.0, 0.0]),
            sync_line(PRE_SLOTS, note)
        );
        let mut rig = Rig::preset(SR, &init_with(&format!("{CLEAN}\n{t}"), ""));
        let (l, r) = render_at(&mut rig, &x, 120.0, true);
        let m = mono(&l, &r);
        let p = envelope_period(
            &m[(SR as usize)..],
            (0.6 * secs * SR) as usize,
            (1.4 * secs * SR) as usize,
        );
        let want = secs * SR;
        assert!(
            (p as f32 - want).abs() < 0.05 * want,
            "{note}: a period of {p} samples, not {want}"
        );
    }
}

#[test]
fn sync_off_and_sync_on_a_pedal_that_does_not_sync_change_nothing() {
    let x = riff(SR, 1.0);
    // A synced COIL (a reverb: no time to sync) renders as unsynced.
    let c = format!(
        "{}\n{}",
        type_line(PRE_SLOTS, Kind::Spring),
        knobs(PRE_SLOTS, [40.0, 50.0, 50.0, 50.0])
    );
    let a = Rig::preset(SR, &init_with(&c, "")).render(&x);
    let b = Rig::preset(
        SR,
        &init_with(&format!("{c}\n{}", sync_line(PRE_SLOTS, "1/4")), ""),
    )
    .render(&x);
    assert!(a == b);
    // Off is the knob.
    let d = format!(
        "{}\n{}",
        type_line(0, Kind::TapeDelay),
        knobs(0, [55.0, 40.0, 50.0, 30.0])
    );
    let a = Rig::preset(SR, &init_with(&d, "")).render(&x);
    let b = Rig::preset(SR, &init_with(&format!("{d}\n{}", sync_line(0, "Off")), "")).render(&x);
    assert!(a == b);
}

// ---- Repeatable offline renders ---------------------------------------------------------

/// 1.7.0 audit: an offline render from a fresh instance with its loader
/// (a project just opened, its state set after the plugin was made) is
/// the same every time with a NAM pedal, a GROTTO and the IR space, however
/// the loader's deliveries fall between the blocks.
#[test]
fn offline_renders_with_grotto_nam_pedal_and_ir_space_are_identical() {
    use niruaudio::plugin::{new_shared, Context, Plugin, Transport};
    use niruaudio::preset::parse_preset;
    let dir = std::env::temp_dir().join(format!("nirurig-v13-offline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let model = dir.join("pedal.nam");
    std::fs::write(&model, offset_model(0.8, 0.0)).unwrap();
    let cave = dir.join("cave.wav");
    niruaudio::rack::write_wav(&cave, 44100.0, noise_ir(0.6, 5, 0), noise_ir(0.6, 9, 0));
    let hall = dir.join("hall.wav");
    niruaudio::rack::write_wav(&hall, SR, noise_ir(0.4, 11, 0), noise_ir(0.4, 13, 0));
    let (model, cave, hall) = (
        model.to_string_lossy().into_owned(),
        cave.to_string_lossy().into_owned(),
        hall.to_string_lossy().into_owned(),
    );
    let text = init_with(
        &format!(
            "{CLEAN}\n{}\n{}\nrev_on = \"On\"\nrev_space = \"IR\"\nrev_mix = 60\nrev_decay = 30000",
            type_line(0, Kind::NamPedal),
            grotto(1, [100.0, 50.0, 60.0, 10.0]),
        ),
        &format!("p1_nam = {model:?}\np2_ir = {cave:?}\nrev_ir = {hall:?}"),
    );
    let pre = parse_preset(&PARAMS, &text, true);
    let x = riff(SR, 1.0);
    let render = |pause_ms: u64, with_state: bool| {
        let shared = new_shared::<NiruRig>();
        let mut p = <NiruRig as Plugin>::new(SR, 512, shared.clone());
        if with_state {
            // The project's state arrives after the plugin was made.
            shared.apply(&pre.values, &pre.name, false);
            for &slot in PRESET_STRINGS {
                shared.set_string(slot, pre.string(STRINGS[slot]).unwrap_or(""));
            }
        }
        let ctx_shared = shared.clone();
        let ctx = Context {
            transport: Transport {
                offline: true,
                ..Transport::default()
            },
            shared: &ctx_shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let mut out = Vec::new();
        for c in x.chunks(256).take(60) {
            let mut l = c.to_vec();
            let mut r = c.to_vec();
            let values = shared.snapshot();
            p.process(&values, &ctx, &mut l, &mut r);
            out.extend_from_slice(&l);
            out.extend_from_slice(&r);
            std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        }
        out
    };
    let a = render(0, true);
    // The pedals play from the first block (not the dry rig).
    let dry = render(0, false);
    assert!(a[..512] != dry[..512], "the first block is dry");
    for pause in [0, 5, 0, 20] {
        let b = render(pause, true);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ (pause {pause} ms)"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
