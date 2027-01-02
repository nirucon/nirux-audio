//! Tests: the parameter table and presets, the ROM (rendering, its
//! determinism, the cache format), the parts (routing, splits, program
//! change, multi-out), the eras, user samples (WAV, SFZ, SoundFont) and
//! the layout.
use crate::bank::{self, CATEGORIES, VOICES};
use crate::engine::{scope, Engine};
use crate::loader::{self, Hand};
use crate::params::*;
use crate::rom;
use crate::voices::{COUNT, USER_SAMPLE, VOICE_NAMES};
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::path::PathBuf;
use std::sync::{Arc, Once};

static CACHE: Once = Once::new();

/// A cache folder of the tests' own (under target/).
fn test_cache() {
    CACHE.call_once(|| {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/nirudds-test-cache");
        let _ = std::fs::create_dir_all(&d);
        *rom::CACHE_OVERRIDE.lock().unwrap() = Some(d);
    });
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/nirudds-test-files")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn shared() -> Arc<Shared> {
    Arc::new(Shared::with_extras(&PARAMS, STRING_KEYS.len(), scope::END))
}

/// An engine with its loader thread running.
struct Rig {
    e: Engine,
    s: Arc<Shared>,
    h: Arc<Hand>,
    t: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.h
            .stop
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = self.t.take() {
            let _ = t.join();
        }
    }
}

fn rig() -> Rig {
    test_cache();
    let s = shared();
    let h = Arc::new(Hand::new());
    let e = Engine::new(48000.0, s.clone(), h.clone());
    let t = loader::spawn(s.clone(), h.clone());
    Rig { e, s, h, t }
}

fn on(offset: u32, key: u8, vel: f32, ch: u8) -> Note {
    Note {
        offset,
        kind: NoteKind::On { key, velocity: vel },
        channel: ch,
    }
}

fn off(offset: u32, key: u8, ch: u8) -> Note {
    Note {
        offset,
        kind: NoteKind::Off { key, velocity: 0.0 },
        channel: ch,
    }
}

fn offline() -> Transport {
    Transport {
        offline: true,
        playing: true,
        tempo: 120.0,
        ..Default::default()
    }
}

/// Render `secs`: notes in `at` are (block index, note). Returns the main
/// output and each part output's peak.
fn render(r: &mut Rig, secs: f32, at: &[(usize, Note)]) -> (Vec<f32>, Vec<f32>, [f32; PARTS]) {
    let n = (secs * 48000.0) as usize;
    let mut outl = Vec::with_capacity(n);
    let mut outr = Vec::with_capacity(n);
    let mut peaks = [0.0f32; PARTS];
    let mut al = vec![vec![0.0f32; 256]; PARTS];
    let mut ar = vec![vec![0.0f32; 256]; PARTS];
    let mut done = 0;
    let mut block = 0;
    let t = offline();
    while done < n {
        let b = 256.min(n - done);
        let mut l = vec![0.0f32; b];
        let mut rr = vec![0.0f32; b];
        let vals = r.s.snapshot();
        let notes: Vec<Note> = at
            .iter()
            .filter(|(k, _)| *k == block)
            .map(|(_, n)| *n)
            .collect();
        {
            let mut aux: Vec<(&mut [f32], &mut [f32])> = al
                .iter_mut()
                .zip(ar.iter_mut())
                .map(|(a, b2)| (&mut a[..b], &mut b2[..b]))
                .collect();
            r.e.process(&vals, &t, &notes, &mut l, &mut rr, &mut aux);
        }
        for p in 0..PARTS {
            for i in 0..b {
                peaks[p] = peaks[p].max(al[p][i].abs()).max(ar[p][i].abs());
            }
        }
        outl.extend_from_slice(&l);
        outr.extend_from_slice(&rr);
        done += b;
        block += 1;
    }
    (outl, outr, peaks)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

// ---- the tables ------------------------------------------------------------

#[test]
fn params_are_sane() {
    assert_eq!(PARAMS.len(), PARAM_COUNT);
    assert_eq!(PARAM_COUNT, G_COUNT + PARTS * P_STRIDE);
    let mut keys: Vec<&str> = PARAMS.iter().map(|p| p.key).collect();
    keys.sort_unstable();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n, "parameter keys are unique");
    for p in 0..PARTS {
        for row in 0..P_STRIDE {
            assert_eq!(part_of(pp(p, row)), Some((p, row)));
        }
        assert_eq!(PARAMS[pp(p, P_VOICE)].key, format!("p{:02}_voice", p + 1));
        assert_eq!(PARAMS[pp(p, P_ERA)].key, format!("p{:02}_era", p + 1));
        assert_eq!(PARAMS[pp(p, P_CHANNEL)].default as usize, p + 1);
    }
    assert_eq!(part_of(MASTER), None);
}

#[test]
fn the_bank_is_complete() {
    const { assert!(COUNT >= 150, "about 150 voices") };
    assert_eq!(VOICES.len(), COUNT);
    assert_eq!(VOICE_NAMES[USER_SAMPLE], "USER SAMPLE");
    let mut keys: Vec<&str> = VOICES.iter().map(|v| v.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), COUNT, "voice keys are unique");
    let mut names: Vec<&str> = VOICES.iter().map(|v| v.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), COUNT, "voice names are unique");
    for (i, v) in VOICES.iter().enumerate() {
        assert_eq!(VOICE_NAMES[i], v.name);
        assert_eq!(v.name, v.name.to_uppercase(), "{}", v.name);
        assert!(v.name.len() <= 18, "{} fits the LCD", v.name);
        assert!(!v.info.is_empty(), "{} has a help line", v.key);
        assert!(v.lo <= v.hi && v.step > 0, "{}", v.key);
        assert_eq!(bank::find(v.key), Some(i));
    }
    for (c, name) in CATEGORIES.iter().enumerate() {
        assert!(bank::in_category(c as u8).count() >= 8, "{name} has voices");
    }
    assert!(bank::in_category(bank::HEAVY).count() >= 15);
    for k in [
        "abyss_organ",
        "sub_choir",
        "doom_brass",
        "war_drums",
        "iron_drone",
        "black_mass",
        "funeral_bell",
    ] {
        assert!(bank::find(k).is_some(), "{k}");
    }
}

#[test]
fn presets_parse_cleanly() {
    let presets = crate::presets::FACTORY;
    assert!(presets.len() >= 50);
    let mut names = Vec::new();
    let mut perfs = 0;
    for text in presets {
        let (h, vals) = niruaudio::preset::parse(&PARAMS, text);
        let name = h.get("name").expect("a name").to_string();
        assert!(!names.contains(&name), "{name} is unique");
        let cat = h.get("category").unwrap_or("");
        if cat != "Voice" && cat != "Init" {
            perfs += 1;
        }
        names.push(name.clone());
        assert_eq!(vals.len(), PARAM_COUNT);
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                in_params = l == "[params]";
                continue;
            }
            if !in_params || l.is_empty() || l.starts_with('#') {
                continue;
            }
            let (k, v) = l.split_once('=').unwrap();
            let (k, v) = (k.trim(), v.trim().trim_matches('"'));
            let p = PARAMS
                .iter()
                .find(|p| p.key == k)
                .unwrap_or_else(|| panic!("{name}: unknown key {k}"));
            assert!(p.parse(v).is_some(), "{name}: {k} = {v}");
        }
    }
    assert!(perfs >= 30, "about 30 performances, {perfs}");
}

// ---- the ROM ---------------------------------------------------------------

#[test]
fn rom_rendering_is_deterministic() {
    for key in [
        "crypt_choir",
        "crypt_organ",
        "timpani",
        "crypt_harpsichord",
        "felt_grand",
    ] {
        let def = &VOICES[bank::find(key).unwrap()];
        let a = rom::render(def);
        let b = rom::render(def);
        assert_eq!(a.pcm, b.pcm, "{key} renders the same twice");
        assert_eq!(a.zones, b.zones);
        assert_eq!(a.gain, b.gain);
        let back = rom::decode(&rom::encode(&a)).expect("decodes");
        assert_eq!(back.pcm, a.pcm);
        assert_eq!(back.zones, a.zones);
        assert_eq!(back.channels, a.channels);
        assert_eq!(back.gain, a.gain);
    }
    assert!(rom::decode(b"NIRUDDS1garbage").is_none());
}

#[test]
fn every_voice_renders() {
    let mut total = 0usize;
    for (i, def) in VOICES.iter().enumerate() {
        let r = rom::render(def);
        assert!(!r.zones.is_empty(), "{}", def.key);
        assert!(r.gain.is_finite() && r.gain > 0.0, "{}", def.key);
        let frames = r.frames();
        for z in &r.zones {
            assert!(
                (z.start + z.len) as usize <= frames,
                "{} zone in the ROM",
                def.key
            );
            if z.looped {
                assert!(
                    z.loop_start < z.loop_end && z.loop_end <= z.len,
                    "{} loop",
                    def.key
                );
            }
        }
        let pk = r.pcm.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
        assert!(pk > 3000, "{} ({i}) makes sound: {pk}", def.key);
        // A key in the middle finds a zone of its own range.
        let z = r.zone(60, 100).unwrap();
        assert!(z.lo <= 60 && 60 <= z.hi || r.zones.len() == 1 || def.hi < 60 || def.lo > 60);
        total += r.bytes();
    }
    eprintln!("ROM: {:.1} MB for {COUNT} voices", total as f64 / 1e6);
}

// ---- playing ---------------------------------------------------------------

#[test]
fn parts_play_and_stop() {
    let mut r = rig();
    let (l, rr, peaks) = render(&mut r, 3.0, &[(0, on(0, 60, 0.8, 0)), (100, off(0, 60, 0))]);
    let pk = peak(&l).max(peak(&rr));
    assert!(pk > 0.05 && pk < 1.0, "part 1 plays: {pk}");
    assert!(peaks[0] > 0.05);
    assert!(peaks[1..].iter().all(|p| *p == 0.0), "only part 1");
    assert!(l.iter().chain(rr.iter()).all(|x| x.is_finite()));
    // Long after: silence, exactly.
    let (l, rr, _) = render(&mut r, 14.0, &[]);
    let tail = &l[l.len() - 4800..];
    assert_eq!(peak(tail), 0.0, "silent after the tails");
    assert_eq!(peak(&rr[rr.len() - 4800..]), 0.0);
    assert!(r.e.idle());
}

#[test]
fn nothing_plays_silence() {
    let mut r = rig();
    let (l, rr, _) = render(&mut r, 1.0, &[]);
    assert_eq!(peak(&l), 0.0);
    assert_eq!(peak(&rr), 0.0);
}

#[test]
fn channels_reach_their_parts_and_own_outputs() {
    let mut r = rig();
    // Part 5 on its own output only, without sends.
    let p = 4;
    r.s.set(pp(p, P_MAIN), 0.0);
    for row in [P_REV, P_CHO, P_DLY] {
        r.s.set(pp(p, row), 0.0);
    }
    let (l, _, peaks) = render(&mut r, 1.5, &[(0, on(0, 48, 0.9, 4))]);
    assert!(peaks[p] > 0.02, "part 5 output: {}", peaks[p]);
    assert!(peak(&l) < 1e-4, "not on the main: {}", peak(&l));
    for (q, pk) in peaks.iter().enumerate() {
        if q != p {
            assert_eq!(*pk, 0.0, "part {}", q + 1);
        }
    }
}

#[test]
fn keyboard_mode_splits_and_layers() {
    let mut r = rig();
    r.s.set(MIDI_MODE, MIDI_KEYBOARD as f32);
    r.s.set(pp(0, P_KEY_HI), 59.0);
    r.s.set(pp(1, P_KBD), 1.0);
    r.s.set(pp(1, P_KEY_LO), 60.0);
    r.s.set(pp(2, P_KBD), 1.0);
    let (_, _, peaks) = render(&mut r, 1.0, &[(0, on(0, 48, 0.9, 9))]);
    assert!(
        peaks[0] > 0.01 && peaks[1] == 0.0 && peaks[2] > 0.01,
        "{peaks:?}"
    );
    let mut r2 = rig();
    r2.s.set(MIDI_MODE, MIDI_KEYBOARD as f32);
    r2.s.set(pp(0, P_KEY_HI), 59.0);
    r2.s.set(pp(1, P_KBD), 1.0);
    r2.s.set(pp(1, P_KEY_LO), 60.0);
    let (_, _, peaks) = render(&mut r2, 1.0, &[(0, on(0, 72, 0.9, 3))]);
    assert!(peaks[0] == 0.0 && peaks[1] > 0.01, "{peaks:?}");
}

#[test]
fn program_change_chooses_the_voice() {
    let mut r = rig();
    let pc = Note {
        offset: 0,
        kind: NoteKind::Program(bank::find("war_drums").unwrap() as u8),
        channel: 1,
    };
    render(&mut r, 0.1, &[(0, pc)]);
    assert_eq!(
        r.s.get(pp(1, P_VOICE)) as usize,
        bank::find("war_drums").unwrap()
    );
    assert_eq!(r.s.get(pp(0, P_VOICE)) as usize, PART_VOICE_DEFAULT[0]);
}

#[test]
fn every_era_plays_and_sounds_different() {
    let mut outs = Vec::new();
    for e in 0..ERAS.len() {
        let mut r = rig();
        r.s.set(ERA, e as f32);
        r.s.set(TAPE_ON, 0.0);
        r.s.set(REV_RETURN, -60.0);
        r.s.set(CHO_RETURN, -60.0);
        r.s.set(DLY_RETURN, -60.0);
        let (l, _, _) = render(&mut r, 0.8, &[(0, on(0, 72, 0.9, 0))]);
        assert!(rms(&l) > 0.005, "era {e} plays");
        outs.push(l);
    }
    // Brightness: the energy of the first difference over the energy.
    let bright = |x: &[f32]| {
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / x.iter().map(|v| v * v).sum::<f32>().max(1e-12)
    };
    let hk = bright(&outs[ERA_HK85]);
    let clean = bright(&outs[ERA_CLEAN]);
    assert!(hk < clean, "the 85 keyboard is duller: {hk} vs {clean}");
    assert_ne!(outs[ERA_R91], outs[ERA_GM95]);
}

#[test]
fn all_sixteen_parts_at_once() {
    let mut r = rig();
    let mut notes = Vec::new();
    for ch in 0..16u8 {
        for k in [48u8, 55, 60, 63] {
            notes.push((0, on(0, k, 0.8, ch)));
        }
    }
    let (l, rr, peaks) = render(&mut r, 2.0, &notes);
    assert!(
        peaks.iter().all(|p| *p > 0.0),
        "every part sounds: {peaks:?}"
    );
    let pk = peak(&l).max(peak(&rr));
    assert!(pk <= 1.0 && pk > 0.1, "the limiter holds it: {pk}");
}

#[test]
fn held_voice_loops_forever() {
    let mut r = rig();
    r.s.set(
        pp(0, P_VOICE),
        bank::find("cathedral_drone").unwrap() as f32,
    );
    let (l, _, _) = render(&mut r, 8.0, &[(0, on(0, 48, 0.8, 0))]);
    let late = &l[7 * 48000..];
    assert!(rms(late) > 0.01, "still sounding after 7 s: {}", rms(late));
}

// ---- user samples ----------------------------------------------------------

fn sine(freq: f32, secs: f32, rate: u32) -> Vec<f32> {
    (0..(secs * rate as f32) as usize)
        .map(|i| (i as f32 * freq * std::f32::consts::TAU / rate as f32).sin() * 0.5)
        .collect()
}

/// A WAV file with a `smpl` chunk (root key, one loop).
fn wav_with_smpl(x: &[f32], rate: u32, root: u32, lp: (u32, u32)) -> Vec<u8> {
    let mut b = niruaudio::wav::write(rate, 16, false, &[x.to_vec()]);
    let mut smpl = vec![0u8; 36 + 24];
    let put = |d: &mut [u8], at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut smpl, 12, root);
    put(&mut smpl, 28, 1);
    put(&mut smpl, 36 + 8, lp.0);
    put(&mut smpl, 36 + 12, lp.1);
    b.extend_from_slice(b"smpl");
    b.extend_from_slice(&(smpl.len() as u32).to_le_bytes());
    b.extend_from_slice(&smpl);
    let riff = (b.len() - 8) as u32;
    b[4..8].copy_from_slice(&riff.to_le_bytes());
    b
}

#[test]
fn notes_from_names() {
    use crate::user::note_from_name;
    assert_eq!(note_from_name("Crypt_Horn_C3"), Some(48));
    assert_eq!(note_from_name("horn-60"), Some(60));
    assert_eq!(note_from_name("Pad F#2 soft"), Some(42));
    assert_eq!(note_from_name("drone"), None);
}

#[test]
fn wav_sfz_and_folders_load() {
    let d = scratch("wav");
    let x = sine(261.63, 1.0, 44100);
    std::fs::write(
        d.join("tone.wav"),
        wav_with_smpl(&x, 44100, 57, (1000, 30000)),
    )
    .unwrap();
    let r = crate::user::load(d.join("tone.wav").to_str().unwrap()).unwrap();
    assert_eq!(r.zones.len(), 1);
    let z = r.zones[0];
    assert_eq!(z.root, 57.0);
    assert!(z.looped && z.loop_start == 1000 && z.loop_end == 30001);
    assert_eq!(z.rate, 44100.0);
    // A folder named by notes.
    let f = scratch("folder");
    for (n, k) in [
        ("Bell_C2.wav", 36),
        ("Bell_C4.wav", 60),
        ("Bell_C6.wav", 84),
    ] {
        let hz = 440.0 * 2f32.powf((k as f32 - 69.0) / 12.0);
        std::fs::write(
            f.join(n),
            niruaudio::wav::write(48000, 16, false, &[sine(hz, 0.5, 48000)]),
        )
        .unwrap();
    }
    let r = crate::user::load(f.to_str().unwrap()).unwrap();
    assert_eq!(r.zones.len(), 3);
    let roots: Vec<f32> = r.zones.iter().map(|z| z.root).collect();
    assert_eq!(roots, vec![36.0, 60.0, 84.0]);
    assert_eq!(r.zone(40, 100).unwrap().root, 36.0);
    assert_eq!(r.zone(70, 100).unwrap().root, 60.0);
    // An SFZ with two regions, a loop and velocity layers.
    let s = scratch("sfz");
    std::fs::write(
        s.join("a.wav"),
        niruaudio::wav::write(48000, 16, false, &[sine(220.0, 1.0, 48000)]),
    )
    .unwrap();
    std::fs::write(
        s.join("b.wav"),
        niruaudio::wav::write(48000, 16, false, &[sine(440.0, 1.0, 48000)]),
    )
    .unwrap();
    std::fs::write(
        s.join("inst.sfz"),
        "<group> loop_mode=loop_continuous loop_start=1000 loop_end=40000\n\
         <region> sample=a.wav lokey=0 hikey=63 pitch_keycenter=57 hivel=90\n\
         <region> sample=a.wav lokey=0 hikey=63 pitch_keycenter=57 lovel=91 volume=-3\n\
         <region> sample=b.wav lokey=64 hikey=127 pitch_keycenter=69\n",
    )
    .unwrap();
    let r = crate::user::load(s.join("inst.sfz").to_str().unwrap()).unwrap();
    assert_eq!(r.zones.len(), 3);
    assert!(r
        .zones
        .iter()
        .all(|z| z.looped && z.loop_start == 1000 && z.loop_end == 40001));
    assert_eq!(r.zone(50, 60).unwrap().vel_hi, 90);
    assert_eq!(r.zone(50, 120).unwrap().vel_lo, 91);
    assert_eq!(r.zone(80, 100).unwrap().root, 69.0);
    assert!(crate::user::load(s.join("missing.sfz").to_str().unwrap()).is_err());
}

#[test]
fn soundfonts_load() {
    let d = scratch("sf2");
    let mk = |hz: f32| -> Vec<i16> {
        (0..16000)
            .map(|i| ((i as f32 * hz * std::f32::consts::TAU / 32000.0).sin() * 12000.0) as i16)
            .collect()
    };
    let bytes = crate::sf2::write_test(&[(48, mk(130.8)), (72, mk(523.3))], 32000);
    let sf = crate::sf2::SoundFont::parse(&bytes).unwrap();
    let list = sf.preset_list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].1.name, "Test Preset");
    let zones = sf.zones(list[0].0);
    assert_eq!(zones.len(), 2);
    assert!(zones.iter().all(|z| z.looped));
    assert_eq!(zones[0].root, 48.0);
    assert_eq!((zones[0].lo, zones[1].hi), (0, 127));
    std::fs::write(d.join("t.sf2"), &bytes).unwrap();
    let r = crate::user::load(d.join("t.sf2").to_str().unwrap()).unwrap();
    assert_eq!(r.zones.len(), 2);
    assert_eq!(r.name, "Test Preset");
    let z = r.zone(72, 100).unwrap();
    assert_eq!(z.root, 72.0);
    assert!(z.looped && z.loop_end <= z.len && z.loop_start == 4000);
    assert!(crate::sf2::SoundFont::parse(b"RIFF\0\0\0\0WAVE").is_err());
    assert_eq!(crate::user::split_preset("x.sf2#3"), ("x.sf2", Some(3)));
}

#[test]
fn a_part_plays_its_own_sample() {
    let d = scratch("own");
    let x = sine(261.63, 1.0, 48000);
    std::fs::write(
        d.join("own.wav"),
        wav_with_smpl(&x, 48000, 60, (4800, 40000)),
    )
    .unwrap();
    let mut r = rig();
    r.s.set_string(0, d.join("own.wav").to_str().unwrap());
    r.s.set(pp(0, P_VOICE), USER_SAMPLE as f32);
    let (l, _, peaks) = render(&mut r, 3.0, &[(0, on(0, 60, 0.9, 0))]);
    assert!(peaks[0] > 0.05, "the own sample plays: {}", peaks[0]);
    assert!(rms(&l[2 * 48000..]) > 0.01, "and loops");
}

// 1.21
/// A pack's `pack.toml` (the NIRU CC0 packs have one beside each SFZ):
/// its release after note off and its one gain are used; without it the
/// sample plays as before.
#[test]
fn a_pack_toml_sets_the_release_and_the_gain() {
    use crate::user::{pack_info, parse_pack_info, PackInfo};
    assert_eq!(
        parse_pack_info("name = \"X\"\nrelease_ms = 302 # tail\ngain_db = -1.0\nsfz = \"X.sfz\"\n"),
        PackInfo {
            release_ms: Some(302.0),
            gain_db: Some(-1.0)
        }
    );
    assert_eq!(
        parse_pack_info("[loop]\nrelease_ms = 5\n"),
        PackInfo::default()
    );
    assert_eq!(parse_pack_info("gain_db = nan\n").gain_db, None);
    // A generated pack: a looped tone, an SFZ and a pack.toml.
    let make = |name: &str, toml: Option<&str>| {
        let d = scratch(name);
        let x = sine(261.63, 1.0, 48000);
        std::fs::write(
            d.join("Tone_C4.wav"),
            wav_with_smpl(&x, 48000, 60, (4800, 40000)),
        )
        .unwrap();
        std::fs::write(
            d.join("Tone.sfz"),
            "<region> sample=Tone_C4.wav lokey=0 hikey=127 pitch_keycenter=60\n",
        )
        .unwrap();
        let _ = std::fs::remove_file(d.join("pack.toml"));
        if let Some(t) = toml {
            std::fs::write(d.join("pack.toml"), t).unwrap();
        }
        d.join("Tone.sfz")
    };
    let plain = make("pack-plain", None);
    let packed = make(
        "pack-toml",
        Some("name = \"Tone\"\nrelease_ms = 3000\ngain_db = -6.0\n"),
    );
    assert_eq!(pack_info(&plain), PackInfo::default());
    assert_eq!(pack_info(&packed).release_ms, Some(3000.0));
    let a = crate::user::load(plain.to_str().unwrap()).unwrap();
    let b = crate::user::load(packed.to_str().unwrap()).unwrap();
    assert_eq!(a.release_s, None);
    assert!(b.release_s.is_some_and(|r| (r - 3.0).abs() < 1e-4));
    let ratio = b.gain / a.gain;
    assert!((ratio - 10f32.powf(-6.0 / 20.0)).abs() < 1e-4, "{ratio}");
    // Played: the pack's 3 s release rings on where the patch's has
    // died away, at the pack's lower level while held.
    let play = |path: &PathBuf| {
        let mut r = rig();
        r.s.set_string(0, path.to_str().unwrap());
        r.s.set(pp(0, P_VOICE), USER_SAMPLE as f32);
        let (l, _, _) = render(&mut r, 1.6, &[(0, on(0, 60, 0.9, 0)), (94, off(0, 60, 0))]);
        (rms(&l[24000 / 2..24000]), rms(&l[28800..43200]))
    };
    let (held_a, tail_a) = play(&plain);
    let (held_b, tail_b) = play(&packed);
    assert!(held_a > 0.01 && held_b > 0.01, "{held_a} {held_b}");
    assert!(held_b < held_a * 0.7, "the pack's gain: {held_a} {held_b}");
    assert!(
        tail_b / held_b > 3.0 * (tail_a / held_a).max(1e-4),
        "the pack's release: {tail_a}/{held_a} vs {tail_b}/{held_b}"
    );
}

// ---- the editor ------------------------------------------------------------

#[test]
fn layout_widgets_are_on_the_right_pages() {
    use niruaudio::gui::Widget;
    let spec = crate::layout::editor_spec();
    assert_eq!(spec.widgets.len(), spec.widget_page.len());
    for (w, page) in spec.widgets.iter().zip(&spec.widget_page) {
        let (param, rect) = match w {
            Widget::Knob {
                param, x, y, size, ..
            } => (
                Some(*param),
                niruaudio::gui::canvas::R::new(x - size / 2.0, y - size / 2.0, *size, *size),
            ),
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                (Some(*param), *rect)
            }
            Widget::Display { rect, .. }
            | Widget::Group { rect, .. }
            | Widget::Reduction { rect } => (None, *rect),
            Widget::File { rect, .. } => (None, *rect),
            _ => (None, niruaudio::gui::canvas::R::new(0.0, 0.0, 1.0, 1.0)),
        };
        assert!(
            rect.x >= 0.0 && rect.right() <= spec.width && rect.bottom() <= spec.height,
            "{w:?}"
        );
        if let Some(p) = param {
            assert!(p < PARAM_COUNT);
            if let Some((part, _)) = part_of(p) {
                assert_eq!(
                    crate::layout::page_part(*page as usize).or(
                        if *page == crate::layout::PAGE_MAIN {
                            Some(part)
                        } else {
                            None
                        }
                    ),
                    Some(part),
                    "{} on page {page}",
                    PARAMS[p].key
                );
            }
        }
    }
    for p in 0..PARTS {
        assert_eq!(
            crate::layout::page_part(crate::layout::part_page(p) as usize),
            Some(p)
        );
    }
    assert_eq!(crate::ui::page_count(), 19);
}

/// A survey of the bank (run by hand): each voice's level through the
/// engine and the worst jump at its loop points.
#[test]
#[ignore]
fn survey() {
    for (i, def) in VOICES.iter().enumerate() {
        if !VOICES[i].looped {
            continue;
        }
        let mut r = rig();
        r.s.set(pp(0, P_VOICE), i as f32);
        r.s.set(TAPE_ON, 0.0);
        r.s.set(REV_RETURN, -60.0);
        let key = if def.cat == bank::DRUMS { 48 } else { 57 };
        let (l, rr, _) = render(
            &mut r,
            2.5,
            &[(0, on(0, key, 0.8, 0)), (0, on(0, key + 7, 0.8, 0))],
        );
        let lv = 20.0 * rms(&l[..96000]).max(rms(&rr[..96000])).max(1e-9).log10();
        let pk = 20.0 * peak(&l).max(peak(&rr)).max(1e-9).log10();
        let rom = rom::factory(i).unwrap();
        let mut jump = 0.0f32;
        for z in rom.zones.iter().filter(|z| z.looped) {
            let ch = rom.channels;
            let at = |f: u32| rom.pcm[((z.start + f) as usize) * ch] as f32 / 32768.0;
            let j = (at(z.loop_end - 1) - at(z.loop_start)).abs();
            let n = (z.loop_end - z.loop_start - 1).max(1);
            let typical = (z.loop_start..z.loop_end - 1)
                .map(|f| (at(f + 1) - at(f)).abs())
                .sum::<f32>()
                / n as f32;
            jump = jump.max(j / typical.max(1e-6));
        }
        eprintln!(
            "{:3} {:20} {:8} rms {:6.1} dB peak {:6.1} dB loop-jump {:5.1}",
            i, def.name, CATEGORIES[def.cat as usize], lv, pk, jump
        );
    }
}

/// The cost of all sixteen parts playing four-note chords with the whole
/// master (run by hand, in release): the real-time factor per core.
#[test]
#[ignore]
fn cpu_sixteen_parts() {
    let mut r = rig();
    let mut notes = Vec::new();
    for ch in 0..16u8 {
        for k in [43u8, 50, 55, 58] {
            notes.push((0, on(0, k + ch % 3, 0.8, ch)));
        }
    }
    // Load everything first (not timed).
    render(&mut r, 0.5, &[]);
    let t = std::time::Instant::now();
    let secs = 20.0;
    let (l, _, peaks) = render(&mut r, secs, &notes);
    let el = t.elapsed().as_secs_f32();
    let voices: usize = r.e.parts.iter().map(|p| p.active_voices()).sum();
    eprintln!(
        "16 parts, {voices} voices at the end: {:.2} s for {secs} s = {:.1} % of a core (peak {:.2})",
        el,
        el / secs * 100.0,
        peak(&l)
    );
    assert!(peaks.iter().all(|p| *p > 0.0));
}

/// The song kits follow NIRUOMEN's DUNGEON channels: chords on 2, bass on
/// 3, and on channel 10 each drum key reaches its own part.
#[test]
fn song_kits_follow_the_dungeon_channels() {
    let text = crate::presets::FACTORY
        .iter()
        .find(|t| t.contains("name = \"Song Kit: Dungeon\""))
        .unwrap();
    let (_, vals) = niruaudio::preset::parse(&PARAMS, text);
    let cases: [(u8, u8, usize); 7] = [
        (1, 60, 1),  // chords, part 2
        (2, 36, 2),  // bass, part 3
        (9, 35, 9),  // war drum, part 10
        (9, 38, 10), // snare, part 11
        (9, 43, 11), // high timpani, part 12
        (9, 49, 12), // crash, part 13
        (9, 52, 13), // gong, part 14
    ];
    for (ch, key, part) in cases {
        let mut r = rig();
        for (i, v) in vals.iter().enumerate() {
            r.s.set(i, *v);
        }
        let (_, _, peaks) = render(&mut r, 0.4, &[(0, on(0, key, 0.9, ch))]);
        let sounding: Vec<usize> = (0..PARTS).filter(|p| peaks[*p] > 1e-4).collect();
        assert_eq!(sounding, vec![part], "channel {} key {key}", ch + 1);
    }
}

/// The CC0 packs are linked into the library once; a player's own file
/// of the same name is never replaced.
#[test]
fn cc0_packs_are_linked_into_the_library() {
    let home = scratch("home");
    let lib = home.join(".local/share/nirux-audio/nirudds/samples");
    // No packs: nothing is made, not even the library.
    assert!(crate::user::link_packs(&home, &lib).is_empty());
    assert!(!lib.exists());
    let packs = home.join(crate::user::PACK_HOME);
    std::fs::create_dir_all(packs.join("NIRU-CC0-DUNGEON/Organ")).unwrap();
    std::fs::create_dir_all(packs.join("Other Pack")).unwrap();
    std::fs::write(
        packs.join("NIRU-CC0-DUNGEON/Organ/Organ.sfz"),
        "<region> sample=a.wav\n",
    )
    .unwrap();
    let made = crate::user::link_packs(&home, &lib);
    assert_eq!(made, vec![lib.join("NIRU-CC0-DUNGEON")]);
    assert!(lib.join("NIRU-CC0-DUNGEON/Organ/Organ.sfz").is_file());
    assert!(!lib.join("Other Pack").exists());
    // Again: nothing new.
    assert!(crate::user::link_packs(&home, &lib).is_empty());
    let found = niruaudio::files::list(&lib, crate::user::EXTS);
    assert_eq!(found.len(), 1, "{found:?}");
}
