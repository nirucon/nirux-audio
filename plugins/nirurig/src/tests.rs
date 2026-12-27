#![allow(clippy::needless_range_loop)]
//! NIRURIG's tests: each block, the voicing data, presets (level,
//! fizz, determinism), aliasing, noise, packs, state, automation, the
//! editor and the cost. `measure` (ignored) prints the report numbers.
use super::*;
use crate::amp::{AmpDsp, Fmv, Knobs};
use crate::cabgen::{Mic, MicPlace};
use crate::voicing::{builtin_amps, builtin_cabs};
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::plugin::{new_shared, Transport};
use niruaudio::preset::parse_preset;
use std::time::Instant;

pub const SR: f32 = 48000.0;

pub struct Rig {
    pub p: NiruRig,
    pub shared: Arc<Shared>,
    pub sr: f32,
}

impl Rig {
    pub fn new(sr: f32) -> Rig {
        let shared = new_shared::<NiruRig>();
        let p = NiruRig::new_offline(sr, shared.clone());
        Rig { p, shared, sr }
    }

    pub fn preset(sr: f32, text: &str) -> Rig {
        let rig = Rig::new(sr);
        rig.load(text);
        rig
    }

    pub fn load(&self, text: &str) {
        let p = parse_preset(&PARAMS, text, true);
        self.shared.apply(&p.values, &p.name, false);
        for &slot in PRESET_STRINGS {
            self.shared
                .set_string(slot, p.string(STRINGS[slot]).unwrap_or(""));
        }
    }

    pub fn set(&self, i: usize, v: f32) {
        self.shared.set(i, v);
    }

    /// Render `x` (mono in) to stereo, in host blocks of `block`.
    pub fn render_blocks(&mut self, x: &[f32], block: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        let ctx = Context {
            transport: Transport {
                offline: true,
                ..Transport::default()
            },
            shared: &self.shared,
            sample_rate: self.sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
            let values = self.shared.snapshot();
            self.p.process(&values, &ctx, a, b);
        }
        (l, r)
    }

    pub fn render(&mut self, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        self.render_blocks(x, 256)
    }
}

pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

pub fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

pub fn sine(sr: f32, f: f32, dbfs: f32, n: usize) -> Vec<f32> {
    let a = 10f32.powf(dbfs / 20.0);
    (0..n)
        .map(|i| a * (2.0 * std::f64::consts::PI * f as f64 * i as f64 / sr as f64).sin() as f32)
        .collect()
}

/// A deterministic plucked string (Karplus-Strong), like a DI guitar.
pub fn pluck(sr: f32, f: f32, secs: f32, seed: u32) -> Vec<f32> {
    let n = (secs * sr) as usize;
    let p = (sr / f).round() as usize;
    let mut s = seed.wrapping_mul(2654435761).max(1);
    let mut buf: Vec<f32> = (0..p)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect();
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    for _ in 0..n {
        let a = buf[i];
        let b = buf[(i + 1) % p];
        let y = 0.4985 * (a + b);
        buf[i] = y;
        out.push(a);
        i = (i + 1) % p;
    }
    out
}

/// A riff: low E, a power chord, an open A and a D, peaking at -9 dBFS;
/// `octave` 0.5 for bass.
pub fn riff(sr: f32, octave: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let notes: [&[f32]; 4] = [
        &[82.41],
        &[82.41, 123.47, 164.81],
        &[110.0],
        &[146.83, 220.0],
    ];
    for (k, chord) in notes.iter().enumerate() {
        let mut seg = vec![0.0f32; (0.6 * sr) as usize];
        for (j, f) in chord.iter().enumerate() {
            let p = pluck(sr, f * octave, 0.6, (k * 7 + j + 1) as u32);
            for (s, v) in seg.iter_mut().zip(p) {
                *s += v;
            }
        }
        out.extend(seg);
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let g = 10f32.powf(-9.0 / 20.0) / peak;
    out.iter().map(|v| v * g).collect()
}

/// The power spectrum (Hann window) of `x`, `n` points.
pub fn spectrum(x: &[f32], n: usize) -> Vec<f32> {
    let fft = Fft::new(n);
    let mut c: Vec<Complex> = (0..n)
        .map(|i| {
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos();
            Complex::new(x.get(i).copied().unwrap_or(0.0) * w, 0.0)
        })
        .collect();
    fft.forward(&mut c);
    c[..n / 2].iter().map(|v| v.norm_sqr()).collect()
}

/// Energy above `f` against all energy (dB), averaged over windows.
pub fn hf_ratio(x: &[f32], sr: f32, f: f32) -> f32 {
    let n = 4096;
    let mut hi = 0.0f64;
    let mut all = 0.0f64;
    for w in x.chunks(n).filter(|w| w.len() == n) {
        let s = spectrum(w, n);
        for (k, p) in s.iter().enumerate().skip(1) {
            let fk = k as f32 * sr / n as f32;
            all += *p as f64;
            if fk >= f {
                hi += *p as f64;
            }
        }
    }
    10.0 * (hi / all.max(1e-30)).max(1e-30).log10() as f32
}

/// For a sine at `f0`: the energy that is neither a harmonic of `f0` nor
/// DC, against the whole (dB). Aliases land between the harmonics.
pub fn alias_ratio(x: &[f32], sr: f32, f0: f32) -> f32 {
    let n = 16384;
    // Blackman-Harris: its side lobes (-92 dB) stay under what is measured.
    let fft = Fft::new(n);
    let w = &x[x.len() - n..];
    let mut c: Vec<Complex> = (0..n)
        .map(|i| {
            let p = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            let win =
                0.35875 - 0.48829 * p.cos() + 0.14128 * (2.0 * p).cos() - 0.01168 * (3.0 * p).cos();
            Complex::new((w[i] as f64 * win) as f32, 0.0)
        })
        .collect();
    fft.forward(&mut c);
    let s: Vec<f32> = c[..n / 2].iter().map(|v| v.norm_sqr()).collect();
    let bin = sr / n as f32;
    let mut bad = 0.0f64;
    let mut all = 0.0f64;
    for (k, p) in s.iter().enumerate().skip(3) {
        let f = k as f32 * bin;
        all += *p as f64;
        let h = (f / f0).round();
        let near = h >= 1.0 && (f - h * f0).abs() <= 6.0 * bin;
        if !near && f > 30.0 {
            bad += *p as f64;
        }
    }
    10.0 * (bad / all.max(1e-30)).max(1e-30).log10() as f32
}

fn mono_out(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

// ---- Voicing data --------------------------------------------------------------------------

#[test]
fn the_toml_subset_parses_what_the_files_use() {
    let d =
        voicing::parse("a = 1.5 # c\nb = \"x # y\"\nc = [1, 2.5, -3]\nd = true\n[s]\ne = 2e3\n")
            .unwrap();
    let k = voicing::Keys(&d.top);
    assert_eq!(k.num("a", 0.0), 1.5);
    assert_eq!(k.str("b", ""), "x # y");
    assert_eq!(k.list("c").unwrap(), vec![1.0, 2.5, -3.0]);
    assert_eq!(k.num("d", 0.0), 1.0);
    assert_eq!(voicing::Keys(&d.sections[0].1).num("e", 0.0), 2000.0);
    assert!(voicing::parse("nonsense\n").is_err());
    assert!(voicing::parse("a = [1, x]\n").is_err());
}

#[test]
fn every_builtin_amp_and_cab_parses_and_matches_the_menus() {
    let amps = builtin_amps();
    assert_eq!(amps.len(), BUILTIN_AMPS);
    for (v, name) in amps.iter().zip(AMPS) {
        assert_eq!(v.name.to_lowercase(), name.to_lowercase());
        assert!(!v.channels.is_empty() && v.channels.len() <= 4);
        for c in &v.channels {
            assert!(!c.stages.is_empty());
        }
    }
    let fjord = &amps[2];
    assert_eq!(fjord.tubes, voicing::Tubes::Both);
    assert_eq!(fjord.channels[2].name, "HOT");
    assert_eq!(fjord.channels[3].name, "HOTTER");
    assert_eq!(builtin_cabs().len(), BUILTIN_CABS);
    for (c, name) in builtin_cabs().iter().zip(CABS) {
        assert_eq!(c.name.to_lowercase(), name.to_lowercase());
    }
}

// ---- Amp blocks ------------------------------------------------------------------------------

#[test]
fn the_tone_stack_answers_its_knobs() {
    let st = builtin_amps()[0].stack;
    let sr = 192000.0;
    let mut f = Fmv::default();
    let at = |f: &mut Fmv, t: f64, m: f64, l: f64, hz: f64| {
        f.design(&st, sr, t, m, l);
        20.0 * f.magnitude(sr, hz).log10()
    };
    let noon = amp::log_taper(0.5);
    let base_lo = at(&mut f, 0.5, 0.5, 0.0, 80.0);
    let more_bass = at(&mut f, 0.5, 0.5, 1.0, 80.0);
    assert!(more_bass > base_lo + 6.0, "{base_lo} {more_bass}");
    let base_hi = at(&mut f, 0.5, 0.5, noon, 5000.0);
    let more_treble = at(&mut f, 1.0, 0.5, noon, 5000.0);
    assert!(more_treble > base_hi + 3.0, "{base_hi} {more_treble}");
    let mid_lo = at(&mut f, 0.5, 0.0, noon, 600.0);
    let mid_hi = at(&mut f, 0.5, 1.0, noon, 600.0);
    assert!(mid_hi > mid_lo + 2.0, "{mid_lo} {mid_hi}");
    // A passive stack never gains.
    for hz in [50.0, 200.0, 1000.0, 4000.0, 12000.0] {
        assert!(at(&mut f, 1.0, 1.0, 1.0, hz) < 0.5);
    }
}

#[test]
fn a_triode_stage_is_asymmetric_and_bounded() {
    let v = &builtin_amps()[2];
    let os = SR * 4.0;
    let mut a = AmpDsp::new(os, SR);
    let k = Knobs {
        gain: 8.0,
        channel: 3,
        ..Knobs::default()
    };
    a.configure(v, 2, &k, 0.0);
    let x = sine(os, 220.0, -12.0, (os * 0.5) as usize);
    let y: Vec<f32> = x.iter().map(|s| a.tick(*s)).collect();
    let tail = &y[y.len() / 2..];
    let (mx, mn) = tail
        .iter()
        .fold((f32::MIN, f32::MAX), |(a, b), v| (a.max(*v), b.min(*v)));
    assert!(mx.is_finite() && mn.is_finite() && mx < 4.0 && mn > -4.0);
    // Even harmonics: the second is there (an asymmetric curve).
    let n = 32768;
    let s = spectrum(&tail[tail.len() - n..], n);
    let bin = |f: f32| s[(f / (os / n as f32)).round() as usize];
    let h1 = bin(220.0);
    let h2 = bin(440.0);
    assert!(h2 > h1 * 1e-4, "{h1} {h2}");
}

// ---- Cab generator ---------------------------------------------------------------------------

#[test]
fn generated_cabs_are_minimum_phase_and_mics_change_the_tone() {
    let cab = &builtin_cabs()[0];
    let place = |pos: f32, mic: Mic| MicPlace {
        mic,
        pos,
        dist_cm: 2.0,
        axis: 0.0,
    };
    let cap = cabgen::generate(
        cab,
        &place(0.0, Mic::Dynamic),
        &place(0.0, Mic::Dynamic),
        0.0,
        SR,
    );
    let edge = cabgen::generate(
        cab,
        &place(1.0, Mic::Dynamic),
        &place(0.0, Mic::Dynamic),
        0.0,
        SR,
    );
    // Energy up front.
    let e: f32 = cap.iter().map(|v| v * v).sum();
    let early: f32 = cap[..(0.004 * SR) as usize].iter().map(|v| v * v).sum();
    assert!(early > 0.8 * e, "{early} {e}");
    // The cap is brighter than the edge.
    // An impulse response's own spectrum (no window: it starts at once).
    let bright = |h: &[f32]| {
        let n = 8192;
        let fft = Fft::new(n);
        let mut c: Vec<Complex> = (0..n)
            .map(|i| Complex::new(h.get(i).copied().unwrap_or(0.0), 0.0))
            .collect();
        fft.forward(&mut c);
        let (mut hi, mut all) = (0.0f64, 0.0f64);
        for (k, v) in c[1..n / 2].iter().enumerate() {
            let p = v.norm_sqr() as f64;
            all += p;
            if (k + 1) as f32 * SR / n as f32 > 3000.0 {
                hi += p;
            }
        }
        10.0 * (hi / all).log10()
    };
    assert!(
        bright(&cap) > bright(&edge) + 3.0,
        "{} {}",
        bright(&cap),
        bright(&edge)
    );
    let ribbon = cabgen::generate(
        cab,
        &place(0.3, Mic::Ribbon),
        &place(0.0, Mic::Ribbon),
        0.0,
        SR,
    );
    let dynamic = cabgen::generate(
        cab,
        &place(0.3, Mic::Dynamic),
        &place(0.0, Mic::Dynamic),
        0.0,
        SR,
    );
    assert!(bright(&dynamic) > bright(&ribbon));
}

#[test]
fn cabs_and_mics_change_the_tone_not_the_level() {
    let x = riff(SR, 1.0);
    let mut levels = Vec::new();
    for cab in ["British 4x12", "American 4x12", "Open 2x12", "Combo 1x12"] {
        for mic in ["Dynamic D7", "Ribbon R2", "Condenser C4"] {
            let mut rig = Rig::preset(
                SR,
                &format!("name = \"t\"\n[params]\namp = \"Thames\"\ncab = \"{cab}\"\nmic_a = \"{mic}\"\nroom = 0\n"),
            );
            let (l, r) = rig.render(&x);
            levels.push(db(rms(&mono_out(&l, &r))));
        }
    }
    let (lo, hi) = levels
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(hi - lo < 6.0, "{levels:?}");
}

// ---- Pedals --------------------------------------------------------------------------------------

#[test]
fn every_pedal_runs_bounded_and_bypass_is_clean() {
    use crate::pedals::Pedal;
    let x = riff(SR, 1.0);
    for kind in PRE_KINDS.iter().chain(LOOP_KINDS) {
        let mut p = Pedal::new(SR * 4.0, SR * 4.0);
        p.prepare(*kind, true, [70.0, 50.0, 50.0, 50.0]);
        let mut peak = 0.0f32;
        for s in &x {
            let y = p.tick(*s);
            assert!(y.is_finite());
            peak = peak.max(y.abs());
        }
        assert!(peak < 8.0, "{kind:?} {peak}");
        let mut off = Pedal::new(SR, SR);
        off.prepare(*kind, false, [70.0, 50.0, 50.0, 50.0]);
        for s in x.iter().take(2000) {
            assert_eq!(off.tick(*s), *s);
        }
    }
}

#[test]
fn the_freeze_pedal_holds_a_note() {
    use crate::pedals::Pedal;
    let mut p = Pedal::new(SR, SR);
    p.prepare(Kind::Freeze, true, [60.0, 70.0, 0.0, 0.0]);
    let mut x = pluck(SR, 220.0, 0.8, 3);
    for v in x.iter_mut() {
        *v *= 0.5;
    }
    x.extend(vec![0.0; (2.0 * SR) as usize]);
    let y: Vec<f32> = x.iter().map(|s| p.tick(*s)).collect();
    let late = &y[(2.4 * SR) as usize..(2.6 * SR) as usize];
    assert!(rms(late) > 0.01, "{}", rms(late));
}

#[test]
fn the_octave_pedal_finds_the_octave_below() {
    use crate::pedals::Pedal;
    let mut p = Pedal::new(SR, SR);
    p.prepare(Kind::Octave, true, [100.0, 0.0, 0.0, 100.0]);
    let x = sine(SR, 220.0, -12.0, 32768 * 2);
    let y: Vec<f32> = x.iter().map(|s| p.tick(*s)).collect();
    let n = 32768;
    let s = spectrum(&y[y.len() - n..], n);
    let bin = |f: f32| s[(f / (SR / n as f32)).round() as usize];
    assert!(
        bin(110.0) > bin(220.0) * 0.1,
        "{} {}",
        bin(110.0),
        bin(220.0)
    );
}

// ---- The whole rig -------------------------------------------------------------------------------

#[test]
fn factory_presets_are_complete_unique_and_use_real_keys() {
    let mut names = std::collections::HashSet::new();
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        assert!(names.insert(p.name.clone()), "{}", p.name);
        let mut in_params = false;
        for line in t.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_params = line == "[params]";
                continue;
            }
            if !in_params || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=').unwrap();
            let k = k.trim();
            let i = niruaudio::param::find(&PARAMS, k).unwrap_or_else(|| panic!("{}: {k}", p.name));
            let v = v.trim().trim_matches('"');
            if let niruaudio::param::Kind::Choice(opts) = PARAMS[i].kind {
                assert!(opts.contains(&v), "{}: {k} = {v}", p.name);
            } else if PARAMS[i].kind == niruaudio::param::Kind::Toggle {
                assert!(v == "On" || v == "Off", "{}: {k} = {v}", p.name);
            } else {
                assert!(v.parse::<f32>().is_ok(), "{}: {k} = {v}", p.name);
            }
        }
    }
    assert!(FACTORY.len() >= 25);
    for want in [
        "Metal Mara",
        "Metal Mess",
        "Metal Z",
        "Metal Black",
        "Mercy",
        "Fields Dist",
        "Fields Clean",
        "Fields Ambient",
    ] {
        assert!(names.contains(want), "{want}");
    }
}

#[test]
fn a_preset_renders_the_same_every_time() {
    let x = riff(SR, 1.0);
    for t in [FACTORY[3], FACTORY[8], FACTORY[17]] {
        let a = Rig::preset(SR, t).render(&x);
        let b = Rig::preset(SR, t).render(&x);
        assert!(a.0 == b.0 && a.1 == b.1);
        // The host's block size does not change the sound.
        let c = Rig::preset(SR, t).render_blocks(&x, 64);
        let d = Rig::preset(SR, t).render_blocks(&x, 1000);
        let diff =
            c.0.iter()
                .zip(&d.0)
                .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 1e-3, "{diff}");
    }
}

fn is_bass(p: &niruaudio::preset::Preset) -> bool {
    p.category == "Bass"
}

/// The level every preset is matched to (RMS of the test riff, dBFS).
pub const TARGET_DB: f32 = -18.0;

#[test]
fn presets_are_level_matched() {
    let mut bad = Vec::new();
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        let x = riff(SR, if is_bass(&p) { 0.5 } else { 1.0 });
        let (l, r) = Rig::preset(SR, t).render(&x);
        let level = db(rms(&mono_out(&l, &r)));
        if (level - TARGET_DB).abs() > 3.0 {
            bad.push(format!("{} {level:.1}", p.name));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn high_gain_presets_have_no_fizz_and_tight_lows() {
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        if p.category != "Metal" {
            continue;
        }
        let x = riff(SR, 1.0);
        let (l, r) = Rig::preset(SR, t).render(&x);
        let y = mono_out(&l, &r);
        let fizz = hf_ratio(&y, SR, 8000.0);
        assert!(fizz < -30.0, "{}: {fizz:.1} dB above 8 kHz", p.name);
        // Tight: little below 60 Hz (the riff's lowest note is 82 Hz).
        let n = 8192;
        let mut lo = 0.0f64;
        let mut all = 0.0f64;
        for w in y.chunks(n).filter(|w| w.len() == n) {
            for (k, v) in spectrum(w, n).iter().enumerate().skip(1) {
                let f = k as f32 * SR / n as f32;
                all += *v as f64;
                if f < 60.0 {
                    lo += *v as f64;
                }
            }
        }
        let low = 10.0 * (lo / all).log10();
        assert!(low < -20.0, "{}: {low:.1} dB below 60 Hz", p.name);
    }
}

#[test]
fn oversampling_keeps_aliasing_low() {
    // The hottest amp, no cab (the cab would hide aliases), a high note.
    for (q, limit) in [("4x", -55.0f32), ("2x", -38.0)] {
        let mut rig = Rig::preset(
            SR,
            &format!(
                "name = \"t\"\n[params]\namp = \"Fjord\"\nchannel = \"IV\"\ngain = 8\ncab = \"Off\"\nroom = 0\nquality = \"{q}\"\n"
            ),
        );
        let f0 = 2489.0;
        let x = sine(SR, f0, -12.0, 48000);
        let (l, _) = rig.render(&x);
        let a = alias_ratio(&l, SR, f0);
        assert!(a < limit, "{q}: {a:.1} dB");
    }
}

#[test]
fn silence_stays_silent_and_extremes_stay_finite() {
    for t in FACTORY {
        let mut rig = Rig::preset(SR, t);
        let (l, r) = rig.render(&vec![0.0; 24000]);
        let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1e-4, "{peak}");
    }
    let mut rig = Rig::new(SR);
    for i in 0..COUNT {
        rig.set(i, PARAMS[i].max);
    }
    let x = sine(SR, 100.0, 6.0, 48000);
    let (l, r) = rig.render(&x);
    assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 100.0));
}

#[test]
fn the_noise_floor_with_the_gate_is_low() {
    // Pickup hiss at -70 dBFS into the hottest preset with its gate.
    let mut s = 1u32;
    let hiss: Vec<f32> = (0..48000)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            ((s as f32 / u32::MAX as f32) * 2.0 - 1.0) * 10f32.powf(-70.0 / 20.0) * 1.7
        })
        .collect();
    let (l, _) = Rig::preset(SR, FACTORY[3]).render(&hiss);
    let floor = db(rms(&l[24000..]));
    assert!(floor < -70.0, "{floor}");
}

#[test]
fn automation_is_smooth() {
    // Sweeping gain, master and the output per block makes no steps.
    let x = sine(SR, 110.0, -18.0, 48000);
    let mut rig = Rig::preset(SR, FACTORY[1]);
    let mut out = Vec::new();
    for (k, c) in x.chunks(64).enumerate() {
        let t = k as f32 / (48000.0 / 64.0);
        rig.set(GAIN, 3.0 + 4.0 * t);
        rig.set(MASTER, 3.0 + 4.0 * t);
        rig.set(OUTPUT, -6.0 + 6.0 * t);
        let (l, _) = rig.render_blocks(c, 64);
        out.extend(l);
    }
    let still = Rig::preset(SR, FACTORY[1]).render(&x).0;
    let jump = |y: &[f32]| {
        y.windows(2)
            .skip(4800)
            .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
    };
    assert!(
        jump(&out) < jump(&still) * 2.0 + 0.02,
        "{} {}",
        jump(&out),
        jump(&still)
    );
}

#[test]
fn dual_puts_two_amps_left_and_right() {
    let x = riff(SR, 1.0);
    let (l, r) = Rig::preset(SR, FACTORY[3]).render(&x);
    let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 1.0);
    let mut rig = Rig::preset(SR, FACTORY[3]);
    rig.set(DUAL, 0.0);
    rig.set(ROOM, 0.0);
    let (l, r) = rig.render(&x);
    assert!(l == r);
}

#[test]
fn state_round_trips() {
    let a = Rig::preset(SR, FACTORY[5]);
    a.shared.set_string(STR_NAM, "/nowhere/x.nam");
    let values = a.shared.snapshot();
    let strings = a.shared.strings();
    let b = Rig::new(SR);
    b.shared.apply(&values, "x", false);
    for (i, s) in strings.iter().enumerate() {
        b.shared.set_string(i, s);
    }
    assert_eq!(b.shared.snapshot(), values);
    assert_eq!(b.shared.strings(), strings);
    let x = riff(SR, 1.0);
    let (mut ra, mut rb) = (a, b);
    assert!(ra.render(&x).0 == rb.render(&x).0);
}

/// THAMES was called ALBION in NIRURIG 1.0: presets and saved projects
/// that name it load THAMES (the same amp and index), and are saved again
/// under the new name.
#[test]
fn albion_presets_and_projects_load_thames() {
    assert_eq!(AMPS[0], "Thames");
    assert_eq!(builtin_amps()[0].name, "THAMES");
    let old = "name = \"Old\"\n[params]\namp = \"Albion\"\namp_b = \"ALBION\"\n";
    let p = parse_preset(&PARAMS, old, false);
    assert_eq!((p.values[AMP], p.values[AMP_B]), (0.0, 0.0));
    // A project saved by 1.0: its state names the amp the old way.
    let saved = niruaudio::plugin::save_state::<NiruRig>(&Rig::new(SR).shared);
    assert!(saved.contains("amp = \"Thames\""), "{saved}");
    let shared = new_shared::<NiruRig>();
    shared.set(AMP, 3.0);
    shared.set(AMP_B, 3.0);
    let from_1_0 = saved
        .replace("amp = \"Thames\"", "amp = \"Albion\"")
        .replace("amp_b = \"Canyon\"", "amp_b = \"Albion\"");
    assert!(niruaudio::plugin::load_state::<NiruRig>(&shared, &from_1_0));
    assert_eq!((shared.get(AMP), shared.get(AMP_B)), (0.0, 0.0));
    let again = niruaudio::plugin::save_state::<NiruRig>(&shared);
    assert!(
        !again.contains("Albion") && again.contains("amp_b = \"Thames\""),
        "{again}"
    );
}

#[test]
fn pedals_reorder_by_swapping_slots() {
    let rig = Rig::preset(SR, FACTORY[15]);
    let t0 = rig.shared.get(slot_base(0) + S_TYPE);
    let t1 = rig.shared.get(slot_base(1) + S_TYPE);
    ui::swap_slots(&rig.shared, 0, 1);
    assert_eq!(rig.shared.get(slot_base(0) + S_TYPE), t1);
    assert_eq!(rig.shared.get(slot_base(1) + S_TYPE), t0);
    // Never across the amp.
    ui::swap_slots(&rig.shared, 0, PRE_SLOTS);
    assert_eq!(rig.shared.get(slot_base(0) + S_TYPE), t1);
}

#[test]
fn the_tuner_reads_the_input() {
    let mut rig = Rig::new(SR);
    let x = sine(SR, 110.0, -20.0, 24000);
    rig.render(&x);
    let r = tuner::reading(&rig.shared).expect("a reading");
    assert_eq!(r.name(), "A");
    assert_eq!(r.octave(), 2);
    assert!(r.cents.abs() < 3.0, "{}", r.cents);
    // Tuner mute silences.
    rig.set(TUNER, 1.0);
    let (l, _) = rig.render(&x);
    assert!(rms(&l[12000..]) < 1e-5);
}

// ---- Packs --------------------------------------------------------------------------------------

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nirurig-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn packs_load_and_a_too_new_pack_says_so() {
    let data = tmp("packs");
    let packs = data.join("packs");
    let good = packs.join("north");
    std::fs::create_dir_all(good.join("presets")).unwrap();
    std::fs::create_dir_all(good.join("amps")).unwrap();
    std::fs::write(
        good.join("pack.toml"),
        "name = \"Northern Doom\"\nversion = \"1.0.0\"\nrequires = \"nirurig >= 1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        good.join("amps/bog.toml"),
        "id = \"bog\"\nname = \"BOG\"\n[channel1]\nname = \"MUD\"\ngain = [30, 20]\n",
    )
    .unwrap();
    std::fs::write(
        good.join("presets/mud.toml"),
        "name = \"Mud\"\n[params]\namp = \"Pack Amp\"\n[strings]\npack_amp = \"north/bog\"\n",
    )
    .unwrap();
    let new = packs.join("future");
    std::fs::create_dir_all(new.join("presets")).unwrap();
    std::fs::write(
        new.join("pack.toml"),
        "name = \"Future\"\nversion = \"3.0\"\nrequires = \"nirurig >= 9.1\"\n",
    )
    .unwrap();
    let list = packs::list_in(&packs, packs::RIG_VERSION);
    assert_eq!(list.len(), 2);
    let fut = list.iter().find(|p| p.name == "Future").unwrap();
    assert!(fut
        .problem
        .as_ref()
        .unwrap()
        .contains("needs NIRURIG 9.1 or newer"));
    assert!(list
        .iter()
        .find(|p| p.name == "Northern Doom")
        .unwrap()
        .problem
        .is_none());
    let amp = packs::find_amp_in(&packs, "north/bog", packs::RIG_VERSION).unwrap();
    assert_eq!(amp.channels[0].name, "MUD");
    assert!(packs::find_amp_in(&packs, "future/x", packs::RIG_VERSION).is_err());
    assert!(packs::find_amp_in(&packs, "../etc", packs::RIG_VERSION).is_err());
    let problems = packs::link_presets_in(&data, packs::RIG_VERSION);
    assert_eq!(problems.len(), 1);
    let link = data.join("presets/nirurig/Northern Doom");
    assert_eq!(std::fs::read_link(&link).unwrap(), good.join("presets"));
    assert!(!data.join("presets/nirurig/Future").exists());
    // The pack becomes too old for nothing: a newer requirement unlinks it.
    std::fs::write(
        good.join("pack.toml"),
        "name = \"Northern Doom\"\nrequires = \"nirurig >= 2\"\n",
    )
    .unwrap();
    packs::link_presets_in(&data, packs::RIG_VERSION);
    assert!(std::fs::read_link(&link).is_err());
    std::fs::remove_dir_all(&data).unwrap();
}

#[test]
fn version_checks() {
    assert!(packs::check_requires("nirurig >= 1.0", "1.0.0").is_ok());
    assert!(packs::check_requires(">= 1.0.1", "1.0.0").is_err());
    assert!(packs::check_requires("", "1.0.0").is_ok());
    assert!(packs::check_requires("nirurig = 1.0", "1.0.0").is_ok());
    assert!(packs::check_requires("nirurig >= x", "1.0.0").is_err());
}

// ---- Editor -----------------------------------------------------------------------------------

#[test]
fn the_editor_fits_and_reaches_every_parameter() {
    use niruaudio::gui::Widget;
    let spec = ui::editor_spec();
    assert_eq!(spec.widget_page.len(), spec.widgets.len());
    let mut used = [false; COUNT];
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                assert!(x - size / 2.0 >= 0.0 && x + size / 2.0 <= spec.width);
                assert!(y + size / 2.0 + 20.0 <= spec.height, "{param}");
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
            }
            Widget::Display { rect, id } => {
                if *id >= ui::SEL0 {
                    used[(*id - ui::SEL0) as usize] = true;
                }
                assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
            }
            Widget::Group { rect, .. } => {
                assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
            }
            _ => {}
        }
    }
    // The displays reach the rest: pedal slots, the amp's knobs, the cab.
    for s in 0..SLOTS {
        for k in 0..SLOT_LEN {
            used[slot_base(s) + k] = true;
        }
        used[slot_sync(s)] = true;
    }
    for p in [
        AMP, CHANNEL, BASS, MID, TREBLE, PRESENCE, DEPTH, MASTER, TUBES, CAB, MIC_A_POS, MIC_B_POS,
        MIC_A_DIST, MIC_B_DIST, MIC_BLEND, BRIGHT, DLY_TIME,
    ] {
        used[p] = true;
    }
    let missing: Vec<&str> = (0..COUNT)
        .filter(|i| !used[*i])
        .map(|i| PARAMS[i].key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    assert!(!NiruRig::lv2());
}

// ---- Cost ---------------------------------------------------------------------------------------

fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let ns: u64 = s.split_whitespace().next()?.parse().ok()?;
    Some(ns as f64 * 1e-9)
}

/// CPU share of one core for a preset at 48 kHz (best of three).
pub fn cost_of(text: &str, secs: f32) -> f64 {
    let x = riff(SR, 1.0);
    let n = (SR * secs) as usize;
    let x: Vec<f32> = x.iter().cycle().take(n).copied().collect();
    let mut used = f64::MAX;
    for _ in 0..3 {
        let mut rig = Rig::preset(SR, text);
        rig.render(&x[..4800]);
        let (t, c0) = (Instant::now(), thread_cpu());
        rig.render(&x);
        used = used.min(match (c0, thread_cpu()) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => t.elapsed().as_secs_f64(),
        });
    }
    used / secs as f64 * 100.0
}

#[test]
fn cost() {
    for t in [FACTORY[0], FACTORY[3], FACTORY[8]] {
        let p = parse_preset(&PARAMS, t, true);
        let share = cost_of(t, 2.0);
        eprintln!("NIRURIG {}: {share:.2} % of a core at 48 kHz", p.name);
        if !cfg!(debug_assertions) {
            assert!(share < 25.0, "{share}");
        }
    }
}

/// The numbers for the report: `cargo test -p nirurig --release -- --ignored measure --nocapture`.
#[test]
#[ignore]
fn measure() {
    eprintln!("preset | level dBFS | >8k dB | <60 Hz dB | cpu %");
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        let x = riff(SR, if is_bass(&p) { 0.5 } else { 1.0 });
        let (l, r) = Rig::preset(SR, t).render(&x);
        let y = mono_out(&l, &r);
        let n = 8192;
        let mut lo = 0.0f64;
        let mut all = 0.0f64;
        for w in y.chunks(n).filter(|w| w.len() == n) {
            for (k, v) in spectrum(w, n).iter().enumerate().skip(1) {
                let f = k as f32 * SR / n as f32;
                all += *v as f64;
                if f < 60.0 {
                    lo += *v as f64;
                }
            }
        }
        eprintln!(
            "{:22} | {:6.1} | {:6.1} | {:6.1} | {:5.2}",
            p.name,
            db(rms(&y)),
            hf_ratio(&y, SR, 8000.0),
            10.0 * (lo / all).log10(),
            cost_of(t, 1.0)
        );
    }
    for amp in AMPS.iter().take(BUILTIN_AMPS) {
        for ch in CHANNELS {
            for q in ["2x", "4x"] {
                let mut rig = Rig::preset(
                    SR,
                    &format!("name = \"t\"\n[params]\namp = \"{amp}\"\nchannel = \"{ch}\"\ngain = 7\ncab = \"Off\"\nroom = 0\nquality = \"{q}\"\n"),
                );
                let f0 = 2489.0;
                let x = sine(SR, f0, -12.0, 48000);
                let (l, _) = rig.render(&x);
                let mut rig2 = Rig::preset(
                    SR,
                    &format!("name = \"t\"\n[params]\namp = \"{amp}\"\nchannel = \"{ch}\"\ngain = 5\nroom = 0\n"),
                );
                let level = db(rms(&rig2.render(&riff(SR, 1.0)).0));
                eprintln!(
                    "{amp} {ch} {q}: alias {:.1} dB, level at gain 5 with cab {level:.1}",
                    alias_ratio(&l, SR, f0)
                );
            }
        }
    }
}

/// Prints each amp channel's level at gain 5 into a cab (`CAL id ch dB`)
/// and each preset's (`PRESET file dB`), for the trims in the data.
#[test]
#[ignore]
fn calibrate() {
    for (a, v) in builtin_amps().iter().enumerate() {
        for ch in 0..v.channels.len() {
            let bass = v.family == "bass";
            let cab = if bass { "Bass 8x10" } else { "British 4x12" };
            let mut rig = Rig::preset(
                SR,
                &format!(
                    "name = \"t\"\n[params]\namp = \"{}\"\nchannel = \"{}\"\ngain = 5\ncab = \"{cab}\"\nroom = 0\n",
                    AMPS[a], CHANNELS[ch]
                ),
            );
            let (l, r) = rig.render(&riff(SR, if bass { 0.5 } else { 1.0 }));
            eprintln!("CAL {} {ch} {:.2}", v.id, db(rms(&mono_out(&l, &r))));
        }
    }
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        let (l, r) = Rig::preset(SR, t).render(&riff(SR, if is_bass(&p) { 0.5 } else { 1.0 }));
        eprintln!("PRESET {} {:.2}", p.name, db(rms(&mono_out(&l, &r))));
    }
}

// ---- Switches without clicks ---------------------------------------------------------------------

/// The largest second difference of `x` (what a click looks like).
fn max_d2(x: &[f32]) -> f32 {
    x.windows(3)
        .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
        .fold(0.0, f32::max)
}

/// The gate's steady test signal.
fn steady_in(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (0.25 * (std::f64::consts::TAU * 110.0 * t).sin()
                + 0.06 * (std::f64::consts::TAU * 1500.0 * t).sin()) as f32
        })
        .collect()
}

/// Render `x` in blocks of 32, calling `at(sample, rig)` before each.
fn render_moving(rig: &mut Rig, x: &[f32], at: &dyn Fn(usize, &Rig)) -> (Vec<f32>, Vec<f32>) {
    let mut l = Vec::with_capacity(x.len());
    let mut r = Vec::with_capacity(x.len());
    for (k, blk) in x.chunks(32).enumerate() {
        at(k * 32, rig);
        let (a, b) = rig.render_blocks(blk, 32);
        l.extend(a);
        r.extend(b);
    }
    (l, r)
}

/// Each switch stepped through its values while a steady signal plays:
/// no click beyond what its settings have when they hold still, and no
/// peak above the settings' own.
#[test]
fn switches_do_not_click() {
    let n = (SR * 2.0) as usize;
    let x = steady_in(n);
    let win = (SR * 0.5) as usize..(SR * 1.75) as usize;
    let dual_on = |rig: &Rig| rig.set(DUAL, 1.0);
    for (i, steps, dual) in [
        (AMP, BUILTIN_AMPS, false),
        (CHANNEL, CHANNELS.len(), false),
        (QUALITY, 2, false),
        (DUAL, 2, false),
        (AMP_B, BUILTIN_AMPS, true),
    ] {
        let mut reference = 0.0f32;
        let mut peak = 0.0f32;
        for v in 0..steps {
            let mut rig = Rig::new(SR);
            if dual {
                dual_on(&rig);
            }
            rig.set(i, v as f32);
            let (l, r) = rig.render(&x);
            reference = reference
                .max(max_d2(&l[win.clone()]))
                .max(max_d2(&r[win.clone()]));
            peak = peak
                .max(l[win.clone()].iter().fold(0.0, |m, v| m.max(v.abs())))
                .max(r[win.clone()].iter().fold(0.0, |m, v| m.max(v.abs())));
        }
        let mut rig = Rig::new(SR);
        if dual {
            dual_on(&rig);
        }
        rig.set(i, 0.0);
        let (a, b) = (win.start, win.end);
        let half = (b - a) / 2;
        let top = (steps - 1) as f32;
        let (l, r) = render_moving(&mut rig, &x, &|t, rig| {
            if t >= a && t < b {
                let u = if t < a + half {
                    (t - a) as f32 / half as f32
                } else {
                    1.0 - (t - a - half) as f32 / half as f32
                };
                rig.set(i, (u * top).round());
            }
        });
        let swept = max_d2(&l[win.clone()]).max(max_d2(&r[win.clone()]));
        let sp = l[win.clone()]
            .iter()
            .chain(&r[win.clone()])
            .fold(0.0f32, |m, v| m.max(v.abs()));
        let ratio = db(swept) - db(reference.max(1e-6));
        eprintln!(
            "{}: click {ratio:+.1} dB, peak {:+.1} dB",
            PARAMS[i].name,
            db(sp) - db(peak)
        );
        assert!(ratio < 3.0, "{} clicks: {ratio:.1} dB", PARAMS[i].name);
        assert!(db(sp) - db(peak) < 1.0, "{} peaks", PARAMS[i].name);
    }
}

/// The cab's high cut swept over its whole range, through the top where
/// it turns off: smooth.
#[test]
fn cab_cuts_sweep_smoothly() {
    let n = (SR * 2.0) as usize;
    let x = steady_in(n);
    let win = (SR * 0.5) as usize..(SR * 1.75) as usize;
    for i in [CAB_HIGH, CAB_LOW] {
        let info = &PARAMS[i];
        let mut reference = 0.0f32;
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut rig = Rig::new(SR);
            rig.set(i, info.min + (info.max - info.min) * u);
            let (l, r) = rig.render(&x);
            reference = reference
                .max(max_d2(&l[win.clone()]))
                .max(max_d2(&r[win.clone()]));
        }
        let mut rig = Rig::new(SR);
        rig.set(i, info.min);
        let (a, b) = (win.start, win.end);
        let half = (b - a) / 2;
        let (l, r) = render_moving(&mut rig, &x, &|t, rig| {
            if t >= a && t < b {
                let u = if t < a + half {
                    (t - a) as f32 / half as f32
                } else {
                    1.0 - (t - a - half) as f32 / half as f32
                };
                rig.set(i, info.min + (info.max - info.min) * u);
            }
        });
        let swept = max_d2(&l[win.clone()]).max(max_d2(&r[win.clone()]));
        let ratio = db(swept) - db(reference.max(1e-6));
        eprintln!("{}: sweep {ratio:+.1} dB", info.name);
        assert!(ratio < 3.0, "{} clicks: {ratio:.1} dB", info.name);
    }
}

/// Where the time goes: `cargo test -p nirurig --release -- --ignored profile --nocapture`.
#[test]
#[ignore]
fn profile() {
    let base = |i: usize| FACTORY[i].to_string();
    let variants: Vec<(String, String)> = vec![
        ("init".into(), base(0)),
        (
            "init cab off".into(),
            format!("{}\ncab = \"Off\"\n", base(0)),
        ),
        ("init 2x".into(), format!("{}\nquality = \"2x\"\n", base(0))),
        (
            "init amp off".into(),
            format!("{}\namp = \"Off\"\n", base(0)),
        ),
        ("init room 0".into(), format!("{}\nroom = 0\n", base(0))),
        ("metal z".into(), base(3)),
        (
            "metal z cab off".into(),
            format!("{}\ncab = \"Off\"\ncab_b = \"Off\"\n", base(3)),
        ),
        (
            "metal z no pedal".into(),
            format!("{}\np1_on = \"Off\"\n", base(3)),
        ),
        (
            "metal z single".into(),
            format!("{}\ndual = \"Off\"\n", base(3)),
        ),
        (
            "metal z 2x".into(),
            format!("{}\nquality = \"2x\"\n", base(3)),
        ),
        ("drone wall".into(), base(17)),
        (
            "drone wall rev off".into(),
            format!("{}\nrev_on = \"Off\"\n", base(17)),
        ),
    ];
    for (n, t) in variants {
        eprintln!("{n:22} {:5.2} %", cost_of(&t, 2.0));
    }
}

/// Nanoseconds per call of the amp's parts: `--ignored parts --nocapture`.
#[test]
#[ignore]
fn parts() {
    let os_sr = SR * 4.0;
    let x = riff(os_sr, 1.0);
    let n = x.len();
    let _g = niruaudio::dsp::DenormalGuard::new();
    let time = |f: &mut dyn FnMut(f32) -> f32| {
        let mut acc = 0.0;
        let t = Instant::now();
        for _ in 0..3 {
            for v in &x {
                acc += f(*v);
            }
        }
        std::hint::black_box(acc);
        t.elapsed().as_secs_f64() * 1e9 / (3 * n) as f64
    };
    for (a, v) in builtin_amps().iter().enumerate() {
        for ch in 0..v.channels.len() {
            let mut amp = AmpDsp::new(os_sr, SR);
            let k = Knobs {
                gain: 6.0,
                channel: ch,
                ..Knobs::default()
            };
            amp.configure(v, a as u64, &k, 0.0);
            let ns = time(&mut |s| amp.tick(s * 0.5));
            // A share of one core for one amp at 48 kHz x4.
            eprintln!(
                "{} {ch}: {ns:.1} ns per tick, {:.2} % at 4x",
                v.id,
                ns * os_sr as f64 * 1e-7
            );
        }
    }
    for amp in [0.3f32, 1.0, 2.5, 6.0, 20.0] {
        let mut ad = crate::amp::Adaa::default();
        let ns = time(&mut |s| ad.asym(s * amp * 4.0, 1.0, 1.2));
        eprintln!("adaa at {amp}: {ns:.1} ns");
    }
    let mut bq = niruaudio::dsp::Biquad::default();
    bq.design(niruaudio::dsp::Shape::Peak, os_sr, 1000.0, 0.7, 3.0);
    let ns = time(&mut |s| bq.tick(s));
    eprintln!("biquad: {ns:.1} ns");
    let mut os = niruaudio::dsp::oversample::Oversampler::new();
    os.set_factor(4);
    let ns = time(&mut |s| os.process(s, |y| y));
    eprintln!(
        "oversampler 4x: {ns:.1} ns per host sample, {:.2} %",
        ns * SR as f64 * 1e-7
    );
}

/// The amp a block at a time is the amp a sample at a time, to the bit.
#[test]
fn amp_blocks_match_ticks() {
    let os_sr = SR * 4.0;
    let x: Vec<f32> = riff(os_sr, 1.0)
        .iter()
        .take(20000)
        .map(|v| v * 3.0)
        .collect();
    for (a, v) in builtin_amps().iter().enumerate() {
        for ch in 0..v.channels.len() {
            let k = Knobs {
                gain: 7.0,
                channel: ch,
                bright: true,
                ..Knobs::default()
            };
            let mut one = AmpDsp::new(os_sr, SR);
            let mut blk = AmpDsp::new(os_sr, SR);
            one.configure(v, a as u64, &k, 0.0);
            blk.configure(v, a as u64, &k, 0.0);
            let want: Vec<f32> = x.iter().map(|s| one.tick(*s)).collect();
            let mut got = x.clone();
            for c in got.chunks_mut(1000) {
                blk.process_block(c);
            }
            assert!(
                want.iter()
                    .zip(&got)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{} {ch}",
                v.id
            );
        }
    }
}

#[test]
fn every_sample_rate_renders_finite() {
    // Hosts and validators use odd rates; the cab IR must fit its FFT.
    for &sr in &[
        8_000.0f32, 22_050.0, 44_100.0, 96_000.0, 192_000.0, 384_000.0, 768_000.0,
    ] {
        let a = MicPlace {
            mic: Mic::Dynamic,
            pos: 0.3,
            dist_cm: 2.0,
            axis: 0.0,
        };
        let h = cabgen::generate(&crate::voicing::builtin_cabs()[0], &a, &a, 0.0, sr);
        assert!(
            !h.is_empty() && h.iter().all(|v| v.is_finite()),
            "cab at {sr}"
        );
        let mut rig = Rig::new(sr);
        let x = sine(sr, 110.0, -18.0, 4096);
        let (l, r) = rig.render(&x);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()), "rig at {sr}");
    }
}

/// 1.6.3: an offline render from a fresh instance with its loader (a
/// project just opened, its amp, cab and NAM model set after the plugin
/// was made) is the same every time, however the loader's deliveries fall
/// between the blocks.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    use niruaudio::engines::nam::model::tests as nt;
    let dir = std::env::temp_dir().join(format!("nirurig-offline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let model = dir.join("Amp.nam");
    let cfg = nt::nano_config();
    let n = nt::count_for("WaveNet", &cfg);
    std::fs::write(&model, nt::nam_text("WaveNet", &cfg, n, 4, "")).unwrap();
    let model = model.to_string_lossy().into_owned();
    let render = |pause_ms: u64| {
        let shared = new_shared::<NiruRig>();
        let mut p = <NiruRig as Plugin>::new(SR, 512, shared.clone());
        // The project's state arrives after the plugin was made.
        shared.set(DUAL, 1.0);
        shared.set(AMP, AMP_NAM as f32);
        shared.set(AMP_B, 2.0);
        shared.set(CAB, 3.0);
        shared.set(CAB_B, 5.0);
        shared.set_string(STR_NAM, &model);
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
        for k in 0..40 {
            let mut l: Vec<f32> = (0..256)
                .map(|i| 0.3 * ((k * 256 + i) as f32 * 0.031).sin())
                .collect();
            let mut r = l.clone();
            let values = shared.snapshot();
            p.process(&values, &ctx, &mut l, &mut r);
            out.extend_from_slice(&l);
            out.extend_from_slice(&r);
            std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        }
        out
    };
    let a = render(0);
    for pause in [0, 5, 0, 20] {
        let b = render(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ (pause {pause} ms)"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_wah_sweeps_from_heel_to_toe_without_zipper() {
    use crate::pedals::Pedal;
    let level = |pedal: f32, f: f32| {
        let mut p = Pedal::new(SR, SR);
        p.prepare(Kind::Wah, true, [pedal, 55.0, 65.0, 30.0]);
        let x = sine(SR, f, -18.0, 24000);
        let y: Vec<f32> = x.iter().map(|s| p.tick(*s)).collect();
        db(rms(&y[12000..])) - db(rms(&x[12000..]))
    };
    // Heel: the lows ring; toe: the highs.
    assert!(level(0.0, 400.0) > level(0.0, 2000.0) + 10.0);
    assert!(level(100.0, 2000.0) > level(100.0, 400.0) + 10.0);
    // A pedal moved in coarse MIDI steps (every 5 ms) sounds like one
    // moved smoothly: no zipper on top of the sweep.
    let x = sine(SR, 700.0, -18.0, 48000);
    let sweep = |step: bool| {
        let mut p = Pedal::new(SR, SR);
        let mut y = Vec::with_capacity(x.len());
        for (i, s) in x.iter().enumerate() {
            if !step || i % 240 == 0 {
                let pos = (i as f32 / x.len() as f32 * 2.0).min(1.0) * 100.0;
                let pos = if step { (pos / 8.0).round() * 8.0 } else { pos };
                p.prepare(Kind::Wah, true, [pos, 55.0, 65.0, 30.0]);
            }
            y.push(p.tick(*s));
        }
        max_d2(&y[4000..])
    };
    let (smooth, stepped) = (sweep(false), sweep(true));
    assert!(
        db(stepped) - db(smooth) < 3.0,
        "{}",
        db(stepped) - db(smooth)
    );
    // Six wahs at the top of their range stay finite and bounded.
    let mut ps: Vec<Pedal> = (0..6).map(|_| Pedal::new(SR, SR)).collect();
    for p in &mut ps {
        p.prepare(Kind::Wah, true, [100.0; 4]);
    }
    let x = sine(SR, 2200.0, 0.0, 4800);
    for s in x {
        let v = ps.iter_mut().fold(s, |v, p| p.tick(v));
        assert!(v.is_finite() && v.abs() <= 2.0);
    }
}
