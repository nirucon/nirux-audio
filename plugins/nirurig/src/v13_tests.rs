#![allow(clippy::needless_range_loop)]
//! The 1.3 additions: HALO's DC blocker after a NAM capture. Every test makes its own pack in a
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
/// offset) and `nam/gain1.nam`. The packs folder is this thread's while it
/// lives.
pub struct TestPack {
    data: PathBuf,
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
        TestPack { data }
    }
}

impl Drop for TestPack {
    fn drop(&mut self) {
        packs::TEST_ROOT.with(|t| *t.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.data);
    }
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
