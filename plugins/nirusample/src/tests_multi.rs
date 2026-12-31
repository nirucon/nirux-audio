//! MULTI: instrument packs. Every pack here is generated (tones and
//! synthetic pads shaped like the owner's packs); no real samples.
use crate::engine::Engine;
use crate::multi::home;
use crate::multi::inst::{self, Inst, StreamMode, L_AUTO, L_OFF, L_USER};
use crate::multi::pack::{self, SustainMode};
use crate::multi::{self, autoloop, Loaded, Streamer};
use crate::params::*;
use crate::tests::serial;
use crate::NiruSample;
use niruaudio::plugin::{Context, Note, NoteKind, Plugin, Transport};
use niruaudio::stream::{flac, wav};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering as O};
use std::sync::Arc;

pub(crate) static ALLOCS: AtomicUsize = AtomicUsize::new(0);
struct Counting;
thread_local! {
    pub(crate) static COUNT: Cell<bool> = const { Cell::new(false) };
}
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if COUNT.with(|c| c.get()) {
            ALLOCS.fetch_add(1, O::Relaxed);
        }
        std::alloc::System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        if COUNT.with(|c| c.get()) {
            ALLOCS.fetch_add(1, O::Relaxed);
        }
        std::alloc::System.dealloc(p, l)
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

const SR: f32 = 48000.0;

// ---------------------------------------------------------------- fixtures

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "nirusample-multi-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, O::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn name(key: u8) -> String {
    format!("{}{}", NOTES[key as usize % 12], key as i32 / 12 - 1)
}

/// A tone of `key` (amplitude `amp`, `secs` long, an attack of 5 ms).
fn tone(key: u8, amp: f32, secs: f32, rate: f32, chans: usize) -> Vec<Vec<f32>> {
    let f = hz(key as f32);
    let n = (secs * rate) as usize;
    let a = (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            amp * (t / 0.005).min(1.0) * (std::f32::consts::TAU * f * t).sin()
        })
        .collect::<Vec<f32>>();
    (0..chans).map(|_| a.clone()).collect()
}

/// A pad: 1 s swell, a held part with a slow LFO (0.25 Hz on level and
/// a little on pitch), then from `hold` a natural decay to the end.
fn pad(key: u8, secs: f32, hold: f32, rate: f32, chans: usize) -> Vec<Vec<f32>> {
    let f = hz(key as f32) as f64;
    let n = (secs * rate) as usize;
    let mut ph = 0.0f64;
    let mut ph2 = 0.0f64;
    let mut out = vec![Vec::with_capacity(n); chans];
    for i in 0..n {
        let t = i as f64 / rate as f64;
        let lfo = (std::f64::consts::TAU * 0.25 * t).sin();
        ph += f * (1.0 + 0.002 * lfo) / rate as f64;
        ph2 += 2.003 * f / rate as f64;
        let env = (t / 1.0).min(1.0)
            * if t > hold as f64 {
                (-(t - hold as f64) * 1.2).exp()
            } else {
                1.0
            };
        let v = 0.35
            * env
            * (1.0 + 0.2 * lfo)
            * ((std::f64::consts::TAU * ph).sin() + 0.3 * (std::f64::consts::TAU * ph2).sin());
        for (c, o) in out.iter_mut().enumerate() {
            o.push((v * if c == 1 { 0.97 } else { 1.0 }) as f32);
        }
    }
    out
}

fn write_wav(p: &Path, ch: &[Vec<f32>], rate: u32) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, wav::write(rate, 24, false, ch)).unwrap();
}

fn write_flac(p: &Path, ch: &[Vec<f32>], rate: u32) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, flac::encode(rate, 24, ch, 4096, false)).unwrap();
}

/// Keys from `lo` to `hi` every `step` semitones.
fn keys(lo: u8, hi: u8, step: u8) -> Vec<u8> {
    (lo..=hi).step_by(step as usize).collect()
}

/// A flat pack `NAME_<NOTE>[_v<L>].wav`, short tones (the shape only).
fn flat_pack(root: &Path, nm: &str, ks: &[u8], layers: u8, chans: usize) -> PathBuf {
    let dir = root.join(format!("NIRU-INST-{nm}"));
    for &k in ks {
        for l in 1..=layers {
            let f = if layers > 1 {
                format!("{nm}_{}_v{l}.wav", name(k))
            } else {
                format!("{nm}_{}.wav", name(k))
            };
            write_wav(
                &dir.join(f),
                &tone(k, 0.15 * l as f32, 0.4, SR, chans),
                48000,
            );
        }
    }
    dir
}

/// A pack with articulation folders, each with `NAME_<NOTE>_v<L>.wav`.
fn art_pack(root: &Path, nm: &str, arts: &[&str], ks: &[u8], layers: u8) -> PathBuf {
    let dir = root.join(format!("NIRU-INST-{nm}"));
    for (j, a) in arts.iter().enumerate() {
        for &k in ks {
            for l in 1..=layers {
                let f = format!("{nm}_{}_v{l}.wav", name(k));
                // Each articulation an octave apart in its tone, so tests
                // can tell them apart.
                let tk = k + 12 * j as u8;
                write_wav(
                    &dir.join(a).join(f),
                    &tone(tk, 0.15 * l as f32, 0.4, SR, 1),
                    48000,
                );
            }
        }
    }
    dir
}

fn load(dir: &Path, mode: StreamMode) -> Inst {
    multi::load_dir(dir, SR, mode, &mut |_, _| true).unwrap()
}

// ---------------------------------------------------------------- rig

fn values() -> Vec<f32> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[MODE] = M_MULTI as f32;
    v[RELEASE] = 200.0;
    v[SUSTAIN] = 100.0;
    v[ATTACK] = 1.0;
    v[REVERB] = 0.0;
    v[VELOCITY] = 100.0;
    v
}

struct Rig {
    e: Engine,
    streamer: Arc<Streamer>,
    pool: Option<Arc<niruaudio::stream::Pool>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.streamer.quit.store(true, O::Release);
    }
}

fn rig(i: Inst) -> Rig {
    let streamer = Streamer::spawn("nirusample-test-stream");
    let i = Arc::new(i);
    let l = Loaded::new(i.clone());
    let pool = if i.streaming {
        streamer.register(i.clone(), l.pool.clone());
        Some(l.pool.clone())
    } else {
        None
    };
    let mut e = Engine::new(SR);
    e.streamer = Some(streamer.clone());
    e.multi = Some(Box::new(l));
    e.multi_changed();
    Rig { e, streamer, pool }
}

fn note_on(key: u8, vel: f32) -> NoteKind {
    NoteKind::On { key, velocity: vel }
}

fn note_off(key: u8) -> NoteKind {
    NoteKind::Off { key, velocity: 0.0 }
}

impl Rig {
    /// Render `n` frames in 256-frame blocks with events at absolute
    /// frames; streamed chunks are waited for before each block.
    fn render(&mut self, v: &[f32], ev: &[(usize, NoteKind)], n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let mut at = 0;
        while at < n {
            let len = 256.min(n - at);
            let notes: Vec<Note> = ev
                .iter()
                .filter(|(t, _)| *t >= at && *t < at + len)
                .map(|(t, k)| Note {
                    offset: (t - at) as u32,
                    kind: *k,
                    channel: 0,
                })
                .collect();
            if let Some(p) = &self.pool {
                niruaudio::stream::wait_filled(p, std::time::Duration::from_secs(5));
            }
            self.e
                .process(v, &notes, &mut l[at..at + len], &mut r[at..at + len]);
            at += len;
        }
        (l, r)
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The frequency by zero crossings (upward) over `x`.
fn freq(x: &[f32], sr: f32) -> f32 {
    let mut first = None;
    let mut last = 0.0;
    let mut n = 0;
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            let t = (i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]);
            if first.is_none() {
                first = Some(t);
            } else {
                n += 1;
            }
            last = t;
        }
    }
    match first {
        Some(f) if n > 0 => n as f32 * sr / (last - f),
        _ => 0.0,
    }
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

// ---------------------------------------------------------------- names

#[test]
fn note_names_and_folder_names() {
    assert_eq!(pack::note_number("C4"), Some(60));
    assert_eq!(pack::note_number("A4"), Some(69));
    assert_eq!(pack::note_number("C#2"), Some(37));
    assert_eq!(pack::note_number("Db2"), Some(37));
    assert_eq!(pack::note_number("C-1"), Some(0));
    assert_eq!(pack::note_number("G9"), Some(127));
    assert_eq!(pack::note_number("H3"), None);
    assert_eq!(pack::art_name("01 Orchestra"), "Orchestra");
    assert_eq!(pack::art_name("03 Spectral"), "Spectral");
    assert_eq!(pack::art_name("2_Open"), "Open");
    assert_eq!(pack::art_name("Open"), "Open");
    assert_eq!(pack::art_name("808"), "808");
    assert_eq!(pack::pack_name("NIRU-INST-CINDER"), "CINDER");
    assert_eq!(pack::pack_name("niru-inst-Vesper"), "Vesper");
    assert_eq!(pack::pack_name("My Pads"), "My Pads");
    assert_eq!(pack::pack_name("NIRU-INST-"), "NIRU-INST-");
}

#[test]
fn spec_names_with_layers_and_takes() {
    let s = pack::spec_name("JUNO_C3_v2_rr1").unwrap();
    assert_eq!((s.note, s.layer, s.take), (48, Some(2), Some(1)));
    let s = pack::spec_name("LITURGIA_A#2_v3").unwrap();
    assert_eq!((s.note, s.layer, s.take), (46, Some(3), None));
    let s = pack::spec_name("VESPER_D#4").unwrap();
    assert_eq!((s.note, s.layer, s.take), (63, None, None));
    assert!(pack::spec_name("README").is_none());
}

#[test]
fn pack_toml_with_only_sustain_and_release() {
    let mut w = Vec::new();
    let t = pack::parse_toml("sustain = \"freeze\"\nrelease_ms = 4000\n", &mut w);
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(t.sustain, SustainMode::Freeze);
    assert_eq!(t.release_ms, Some(4000.0));
    assert_eq!(t.name, None);
    assert_eq!(t.tuning, 440.0);
    assert!(!t.mono);
    assert_eq!(t.loop_mode, pack::LoopMode::Auto);
    let t = pack::parse_toml("sustain = \"loop\"\nrelease_ms = 4000\n", &mut w);
    assert_eq!(t.sustain, SustainMode::Loop);
    let t = pack::parse_toml(
        "name = \"Juno Pad\"\nsource = \"Roland\"\nmono = true\nglide_ms = 80\n\
         loop = \"none\"\nmodwheel = [\n  \"Closed\",\n  \"Open\",\n]\nsustain = \"bogus\"\n",
        &mut w,
    );
    assert_eq!(t.name.as_deref(), Some("Juno Pad"));
    assert!(t.mono && t.glide_ms == 80.0);
    assert_eq!(t.loop_mode, pack::LoopMode::None);
    assert_eq!(t.modwheel, vec!["Closed".to_string(), "Open".to_string()]);
    assert_eq!(t.sustain, SustainMode::Loop);
    assert!(w.iter().any(|x| x.contains("sustain")));
}

// ---------------------------------------------------------------- shapes

/// CINDER: flat, v1/v2, every 3 semitones from C1 (26 files).
#[test]
fn a_flat_two_layer_pack_every_third_semitone() {
    let _s = serial();
    let t = Tmp::new("cinder");
    let ks = keys(24, 24 + 3 * 12, 3);
    assert_eq!(ks.len() * 2, 26);
    let dir = flat_pack(&t.0, "CINDER", &ks, 2, 1);
    let d = pack::read(&dir).unwrap();
    assert_eq!(d.name, "CINDER");
    assert_eq!(d.format, "NIRU pack");
    assert_eq!(d.arts.len(), 1);
    assert_eq!(d.arts[0].zones.len(), 26);
    let i = load(&dir, StreamMode::Never);
    let a = &i.arts[0];
    assert_eq!(a.layers, 2);
    assert!(
        a.keys.iter().all(|k| k.1 == 2),
        "every key plays two layers"
    );
    // Between C1 (24) and D#1 (27): 25 goes to C1, 26 to D#1.
    let center = |key: u8| {
        let mut out = [0u32; 4];
        let n = i.select(0, key, 100, 0, &mut out);
        assert_eq!(n, 1);
        i.zones[out[0] as usize].center
    };
    assert_eq!(center(25), 24.0);
    assert_eq!(center(26), 27.0);
    assert_eq!(center(0), 24.0);
    assert_eq!(center(127), 60.0);
    // Velocity picks the layer.
    let mut out = [0u32; 4];
    i.select(0, 24, 20, 0, &mut out);
    let soft = i.zones[out[0] as usize].hivel;
    i.select(0, 24, 120, 0, &mut out);
    let loud = i.zones[out[0] as usize].lovel;
    assert!(soft < loud, "{soft} {loud}");
}

/// VESPER: flat, one layer, C2 to C6 in minor thirds (17 files), stereo.
#[test]
fn a_flat_one_layer_stereo_pack() {
    let _s = serial();
    let t = Tmp::new("vesper");
    let ks = keys(36, 84, 3);
    assert_eq!(ks.len(), 17);
    let dir = flat_pack(&t.0, "VESPER", &ks, 1, 2);
    let i = load(&dir, StreamMode::Never);
    assert_eq!(i.name, "VESPER");
    assert_eq!(i.chans, 2);
    assert_eq!(i.samples.len(), 17);
    assert_eq!(i.arts[0].layers, 1);
    assert_eq!(i.choices.len(), 1);
}

/// LITURGIA: three numbered articulation folders, v1..v3.
#[test]
fn articulation_folders_are_named_without_their_number() {
    let _s = serial();
    let t = Tmp::new("liturgia");
    let ks = keys(36, 84, 3);
    // Out of order on disk: the number orders them.
    let dir = art_pack(
        &t.0,
        "LITURGIA",
        &["03 Industrial", "01 Orchestra", "02 Sacral"],
        &ks,
        3,
    );
    let d = pack::read(&dir).unwrap();
    let names: Vec<&str> = d.arts.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Orchestra", "Sacral", "Industrial"]);
    assert!(d.arts.iter().all(|a| a.zones.len() == 51));
    assert!(d.modwheel.is_empty());
    let i = load(&dir, StreamMode::Never);
    let ch: Vec<&str> = i.choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(ch, ["Orchestra", "Sacral", "Industrial"]);
    assert_eq!(i.arts[0].layers, 3);
    // The default plays the first; the wheel toggle all three in order.
    assert_eq!(i.playing(0, false), &[0]);
    assert_eq!(i.playing(2, false), &[2]);
    assert_eq!(i.playing(0, true), &[0, 1, 2]);
    // The browser lists it with its articulations.
    let e = home::entry(&dir, &t.0);
    assert_eq!(e.name, "LITURGIA");
    assert_eq!(e.arts, ["Orchestra", "Sacral", "Industrial"]);
    assert_eq!(e.files, 153);
}

/// MORTIS: articulation folders, v1/v2; the wheel crossfades them.
#[test]
fn the_wheel_crossfades_articulations_when_turned_on() {
    let _s = serial();
    let t = Tmp::new("mortis");
    let ks = keys(36, 84, 3);
    let dir = art_pack(
        &t.0,
        "MORTIS",
        &["01 Dark", "02 Open", "03 Spectral"],
        &ks,
        2,
    );
    let i = load(&dir, StreamMode::Never);
    assert!(i.arts.iter().all(|a| a.list.len() >= 34));
    let mut rig = rig(i);
    let mut v = values();
    let n = 9600;
    // Articulation 2 ("Open"): its tone is an octave up.
    v[ARTICULATION] = 1.0;
    let (l, _) = rig.render(&v, &[(0, note_on(60, 0.8))], n);
    let f = freq(&l[2400..], SR);
    assert!((f / hz(72.0) - 1.0).abs() < 0.01, "{f}");
    rig.render(&v, &[(0, note_off(60))], 24000);
    // Wheel on: CC1 at 0 plays the first, at 1 the last.
    v[WHEEL_XF] = 1.0;
    let (l, _) = rig.render(&v, &[(0, NoteKind::Cc(1, 0.0)), (10, note_on(60, 0.8))], n);
    let f = freq(&l[2400..], SR);
    assert!((f / hz(60.0) - 1.0).abs() < 0.01, "{f}");
    rig.render(&v, &[(0, note_off(60))], 24000);
    let (l, _) = rig.render(&v, &[(0, NoteKind::Cc(1, 1.0)), (10, note_on(60, 0.8))], n);
    let f = freq(&l[2400..], SR);
    assert!((f / hz(84.0) - 1.0).abs() < 0.01, "{f}");
}

#[test]
fn folders_of_packs_and_packs_as_roots_are_listed() {
    let t = Tmp::new("scan");
    flat_pack(&t.0, "CINDER", &keys(24, 36, 3), 2, 1);
    art_pack(&t.0, "MORTIS", &["01 Dark", "02 Open"], &keys(36, 48, 6), 1);
    std::fs::create_dir_all(t.0.join("empty")).unwrap();
    let l = home::scan(std::slice::from_ref(&t.0));
    let names: Vec<&str> = l.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["CINDER", "MORTIS"]);
    // A pack chosen as a root of its own is one entry.
    let l = home::scan(&[t.0.join("NIRU-INST-MORTIS")]);
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].arts, ["Dark", "Open"]);
}

// ---------------------------------------------------------------- SFZ

#[test]
fn sfz_zones_layers_and_round_robin() {
    let _s = serial();
    let t = Tmp::new("sfz");
    let d = t.0.join("KIT");
    write_wav(&d.join("a1.wav"), &tone(60, 0.1, 0.5, SR, 1), 48000);
    write_wav(&d.join("a2.wav"), &tone(60, 0.4, 0.5, SR, 1), 48000);
    write_wav(&d.join("loud.wav"), &tone(60, 0.8, 0.5, SR, 1), 48000);
    std::fs::write(
        d.join("kit.sfz"),
        "<group> lokey=48 hikey=72 pitch_keycenter=60 lovel=1 hivel=100 seq_length=2\n\
         <region> sample=a1.wav seq_position=1\n\
         <region> sample=a2.wav seq_position=2\n\
         <group> lokey=48 hikey=72 pitch_keycenter=60 lovel=101 hivel=127\n\
         <region> sample=loud.wav\n",
    )
    .unwrap();
    let i = load(&d, StreamMode::Never);
    assert_eq!(i.format, "SFZ");
    let mut rig = rig(i);
    let v = values();
    let mut levels = Vec::new();
    for _ in 0..4 {
        let (l, _) = rig.render(&v, &[(0, note_on(60, 0.5))], 4800);
        levels.push(rms(&l[1000..4800]));
        rig.render(&v, &[(0, note_off(60))], 19200);
    }
    // Round robin alternates the two soft takes.
    assert!(levels[1] > 2.0 * levels[0], "{levels:?}");
    assert!(levels[3] > 2.0 * levels[2], "{levels:?}");
    assert!((levels[0] / levels[2] - 1.0).abs() < 0.05, "{levels:?}");
    let (l, _) = rig.render(&v, &[(0, note_on(60, 1.0))], 4800);
    assert!(rms(&l[1000..]) > 1.5 * levels[1], "the loud layer");
    // Outside the zones nothing plays.
    rig.render(&v, &[(0, note_off(60))], 19200);
    let (l, _) = rig.render(&v, &[(0, note_on(90, 1.0))], 4800);
    assert!(rms(&l) < 1e-6);
}

// ---------------------------------------------------------------- pitch

#[test]
fn keys_play_at_pitch_from_the_nearest_sample() {
    let _s = serial();
    let t = Tmp::new("pitch");
    let dir = flat_pack(&t.0, "VESPER", &keys(48, 72, 3), 1, 1);
    let mut rig = rig(load(&dir, StreamMode::Never));
    let v = values();
    for key in [48u8, 49, 50, 60, 70] {
        let (l, _) = rig.render(&v, &[(0, note_on(key, 0.8))], 9600);
        let f = freq(&l[1200..], SR);
        assert!((f / hz(key as f32) - 1.0).abs() < 0.003, "{key}: {f}");
        rig.render(&v, &[(0, note_off(key))], 24000);
    }
}

#[test]
fn packs_at_another_rate_are_converted() {
    let _s = serial();
    let t = Tmp::new("rate");
    let d = t.0.join("NIRU-INST-OLD");
    for k in [57u8, 69] {
        write_wav(
            &d.join(format!("OLD_{}.wav", name(k))),
            &tone(k, 0.4, 0.5, 44100.0, 1),
            44100,
        );
    }
    let i = load(&d, StreamMode::Never);
    assert_eq!(i.samples[0].frames, 24000);
    let mut rig = rig(i);
    let (l, _) = rig.render(&values(), &[(0, note_on(69, 0.8))], 9600);
    let f = freq(&l[1200..], SR);
    assert!((f / 440.0 - 1.0).abs() < 0.002, "{f}");
}

// ---------------------------------------------------------------- release

#[test]
fn release_fades_with_the_amp_envelope() {
    let _s = serial();
    let t = Tmp::new("release");
    let d = t.0.join("NIRU-INST-R");
    write_wav(&d.join("R_C4.wav"), &tone(60, 0.5, 3.0, SR, 1), 48000);
    std::fs::write(d.join("pack.toml"), "loop = \"none\"\n").unwrap();
    let mut rig = rig(load(&d, StreamMode::Never));
    let mut v = values();
    v[RELEASE] = 300.0;
    let (l, _) = rig.render(&v, &[(0, note_on(60, 1.0)), (24000, note_off(60))], 72000);
    let held = rms(&l[12000..24000]);
    let after = rms(&l[24000 + 14400..24000 + 19200]);
    assert!(held > 0.05);
    assert!(db(after) < db(held) - 20.0, "{} {}", db(held), db(after));
    assert!(rms(&l[60000..]) < 1e-4);
    assert!(max_jump(&l) < 0.1);
}

#[test]
fn a_file_cut_while_sounding_ends_without_a_click() {
    let _s = serial();
    let t = Tmp::new("cut");
    let d = t.0.join("NIRU-INST-CUT");
    // Loud to the last frame (like CINDER's 4 s files).
    write_wav(&d.join("CUT_A3.wav"), &tone(57, 0.5, 1.0, SR, 1), 48000);
    std::fs::write(d.join("pack.toml"), "loop = \"none\"\n").unwrap();
    let mut rig = rig(load(&d, StreamMode::Never));
    let (l, _) = rig.render(&values(), &[(0, note_on(57, 1.0))], 72000);
    let steady = max_jump(&l[4800..40000]);
    let end = max_jump(&l[44000..]);
    assert!(end <= steady * 1.05, "{steady} {end}");
    assert!(rms(&l[49000..]) < 1e-6, "it ends with the file");
}

// ---------------------------------------------------------------- loops

/// A 28 s pad pack (NATTGLAS/VALV shape: FLAC 24 bit stereo, pack.toml
/// with only sustain and release).
fn pad_pack(root: &Path, nm: &str, sustain: &str, ks: &[u8]) -> PathBuf {
    let d = root.join(format!("NIRU-INST-{nm}"));
    for &k in ks {
        write_flac(
            &d.join(format!("{nm}_{}.flac", name(k))),
            &pad(k, 28.0, 22.0, SR, 2),
            48000,
        );
    }
    std::fs::write(
        d.join("pack.toml"),
        format!("sustain = \"{sustain}\"\nrelease_ms = 4000\n"),
    )
    .unwrap();
    d
}

#[test]
fn auto_loops_stay_in_the_held_part() {
    // Decays from 22 s: the loop ends well before.
    let p = pad(57, 28.0, 22.0, SR, 1);
    let f = autoloop::find(&p[0], SR).unwrap();
    assert!(f.l1 < 22.0, "{f:?}");
    assert!(f.decay > 21.0 && f.decay < 25.0, "{f:?}");
    assert!(f.l1 - f.l0 > 10.0, "a long loop: {f:?}");
    assert!(f.l0 >= 1.0, "after the swell: {f:?}");
    assert!((0.1..=0.5).contains(&f.xf), "{f:?}");
    assert!(!f.end_loud);
    // A 12 s file that decays from 7 s (LITURGIA, MORTIS).
    let p = pad(45, 12.0, 7.0, SR, 1);
    let f = autoloop::find(&p[0], SR).unwrap();
    assert!(f.l1 < 7.0 && f.l1 - f.l0 > 2.0, "{f:?}");
    // A 4 s file cut while loud (CINDER): looped to just before its end.
    let p = pad(40, 4.0, 10.0, SR, 1);
    let f = autoloop::find(&p[0], SR).unwrap();
    assert!(f.end_loud);
    assert!(f.l1 > 3.0 && f.l1 < 3.95, "{f:?}");
}

#[test]
fn found_loops_are_cached_outside_the_pack() {
    let _s = serial();
    let t = Tmp::new("cache");
    let d = t.0.join("NIRU-INST-C");
    write_wav(&d.join("C_A3.wav"), &pad(57, 6.0, 4.0, SR, 1), 48000);
    let path = d.join("C_A3.wav");
    assert!(autoloop::cached(&path).is_none());
    let i = load(&d, StreamMode::Never);
    assert_eq!(i.samples[0].cell.kind.load(O::Acquire), L_AUTO);
    let c = autoloop::cached(&path).expect("cached").expect("a loop");
    assert!(autoloop::cache_dir().unwrap().starts_with(
        std::env::var("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| niruaudio::preset::home().unwrap().join(".cache"))
    ));
    // Nothing new in the pack folder.
    let files: Vec<_> = std::fs::read_dir(&d).unwrap().collect();
    assert_eq!(files.len(), 1);
    // A second load uses it.
    let j = load(&d, StreamMode::Never);
    let (a, b, _) = j.samples[0].cell.points();
    assert!((a / SR as f64 - c.l0).abs() < 1e-3 && (b / SR as f64 - c.l1).abs() < 1e-3);
}

/// Hold a pad for 60 s: the level stays, the seam does not click.
fn hold_60s(sustain: &str, freeze: bool) {
    let _s = serial();
    let t = Tmp::new("hold");
    let d = pad_pack(&t.0, "NATTGLAS", sustain, &[45, 57]);
    let i = load(&d, StreamMode::Auto);
    assert_eq!(
        i.sustain,
        if freeze {
            SustainMode::Freeze
        } else {
            SustainMode::Loop
        }
    );
    assert_eq!(i.release_ms, Some(4000.0));
    let s = &i.samples[0];
    let (l0, l1, _) = s.cell.get().expect("a loop");
    assert!(l1 < 22.0 * SR as f64 && l0 > SR as f64);
    let mut rig = rig(i);
    let mut v = values();
    v[SUSTAIN_MODE] = if freeze { 1.0 } else { 0.0 };
    v[RELEASE] = 4000.0;
    let n = (62.0 * SR) as usize;
    let (l, _) = rig.render(&v, &[(0, note_on(57, 0.9))], n);
    // RMS per whole LFO cycle from 2 s on: 4 s as recorded, 16 s when
    // frozen (the scan plays the region at a quarter of its speed).
    let secs = if freeze { 16 } else { 4 };
    let w = (secs as f32 * SR) as usize;
    let lv: Vec<f32> = (0..60 / secs - 1)
        .map(|k| db(rms(&l[(2.0 * SR) as usize + k * w..][..w])))
        .collect();
    let (lo, hi) = lv
        .iter()
        .fold((f32::MAX, f32::MIN), |a, &x| (a.0.min(x), a.1.max(x)));
    assert!(hi - lo < 1.5, "{sustain}: {lv:?}");
    assert!(lo > -30.0, "{lv:?}");
    // No jump larger than the sound itself makes.
    let steady = max_jump(&l[(2.0 * SR) as usize..(10.0 * SR) as usize]);
    let all = max_jump(&l[(2.0 * SR) as usize..]);
    assert!(all < steady * 1.3, "{sustain}: {steady} {all}");
}

#[test]
fn a_held_pad_loops_for_a_minute() {
    hold_60s("loop", false);
}

#[test]
fn a_held_pad_freezes_for_a_minute() {
    hold_60s("freeze", true);
}

/// Let go inside the loop: it keeps looping while the release fades it;
/// before the loop: the file's own tail.
#[test]
fn note_off_inside_and_before_the_loop() {
    let _s = serial();
    let t = Tmp::new("off");
    let d = pad_pack(&t.0, "VALV", "loop", &[57]);
    let i = load(&d, StreamMode::Never);
    let (l0, _, _) = i.samples[0].cell.get().unwrap();
    let mut rig = rig(i);
    for freeze in [false, true] {
        let mut v = values();
        v[RELEASE] = 1000.0;
        v[SUSTAIN_MODE] = if freeze { 1.0 } else { 0.0 };
        // Released at 40 s (well inside the loop).
        let off_at = (40.0 * SR) as usize;
        let n = off_at + (4.0 * SR) as usize;
        let (l, _) = rig.render(&v, &[(0, note_on(57, 0.9)), (off_at, note_off(57))], n);
        let before = rms(&l[off_at - 48000..off_at]);
        let mid = rms(&l[off_at + 24000..off_at + 28800]);
        assert!(
            db(mid) < db(before) - 3.0 && mid > 1e-4,
            "fading: {} {}",
            db(before),
            db(mid)
        );
        assert!(
            rms(&l[n - 4800..]) < before * 0.01,
            "silent after the release"
        );
        let steady = max_jump(&l[off_at - 96000..off_at]);
        assert!(max_jump(&l[off_at..]) < steady * 1.3);
    }
    // Released at 0.5 s (before the loop at l0): the file plays on and
    // the amp release fades it.
    assert!(l0 > 0.6 * SR as f64);
    let mut v = values();
    v[RELEASE] = 30000.0;
    let (l, _) = rig.render(
        &v,
        &[(0, note_on(57, 0.9)), (24000, note_off(57))],
        (30.0 * SR) as usize,
    );
    // The file's tail: quiet by its end (28 s), silent after it.
    assert!(rms(&l[(29.0 * SR) as usize..]) < 1e-6);
    assert!(rms(&l[(10.0 * SR) as usize..(11.0 * SR) as usize]) > 1e-3);
}

#[test]
fn loops_set_by_hand_are_kept_in_the_project() {
    let _s = serial();
    let t = Tmp::new("user");
    let d = t.0.join("NIRU-INST-U");
    write_wav(&d.join("U_A3.wav"), &pad(57, 6.0, 4.0, SR, 1), 48000);
    write_wav(&d.join("U_A4.wav"), &pad(69, 6.0, 4.0, SR, 1), 48000);
    let i = load(&d, StreamMode::Never);
    i.set_user_loop(0, (48000.0, 96000.0, 4800.0));
    i.loop_off(1);
    let text = i.loops_text();
    assert!(
        text.contains("U_A3.wav\t1.000000\t2.000000\t0.100000"),
        "{text}"
    );
    assert!(text.contains("U_A4.wav\toff"), "{text}");
    let j = load(&d, StreamMode::Never);
    j.apply_loops(&text);
    assert_eq!(j.samples[0].cell.kind.load(O::Acquire), L_USER);
    assert_eq!(j.samples[0].cell.points(), (48000.0, 96000.0, 4800.0));
    assert_eq!(j.samples[1].cell.kind.load(O::Acquire), L_OFF);
    assert!(j.samples[1].cell.get().is_none());
    j.apply_loops("");
    assert_eq!(j.samples[0].cell.kind.load(O::Acquire), L_AUTO);
}

// ---------------------------------------------------------------- streaming

#[test]
fn streaming_plays_the_same_as_ram() {
    let _s = serial();
    let t = Tmp::new("stream");
    let d = t.0.join("NIRU-INST-S");
    for k in [48u8, 60] {
        write_flac(
            &d.join(format!("S_{}.flac", name(k))),
            &tone(k, 0.4, 3.0, SR, 2),
            48000,
        );
    }
    std::fs::write(d.join("pack.toml"), "loop = \"none\"\n").unwrap();
    let ev = [
        (0, note_on(48, 0.8)),
        (100, note_on(60, 0.8)),
        (96000, note_off(48)),
        (96000, note_off(60)),
    ];
    let a = load(&d, StreamMode::Never);
    let b = load(&d, StreamMode::Always);
    assert!(!a.streaming && b.streaming);
    assert!(b.samples[0].head_len < b.samples[0].frames);
    let (la, ra) = rig(a).render(&values(), &ev, 130000);
    let mut rb = rig(b);
    let (lb, rbb) = rb.render(&values(), &ev, 130000);
    let diff = la
        .iter()
        .zip(&lb)
        .chain(ra.iter().zip(&rbb))
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max);
    assert!(diff < 1e-5, "{diff}");
    assert_eq!(rb.e.underruns, 0);
    assert!(rb.pool.as_ref().unwrap().reads.load(O::Relaxed) > 0);
}

#[test]
fn playing_a_streamed_pack_does_not_allocate() {
    let _s = serial();
    let t = Tmp::new("alloc");
    let d = pad_pack(&t.0, "VALV", "freeze", &[45, 57]);
    let i = load(&d, StreamMode::Always);
    let mut rig = rig(i);
    let mut v = values();
    let mut l = vec![0.0; 256];
    let mut r = vec![0.0; 256];
    for fz in [0.0, 1.0] {
        v[SUSTAIN_MODE] = fz;
        for b in 0..2000 {
            let notes = match b {
                1 => vec![
                    Note {
                        offset: 0,
                        kind: note_on(45, 0.9),
                        channel: 0,
                    },
                    Note {
                        offset: 5,
                        kind: note_on(57, 0.6),
                        channel: 0,
                    },
                    Note {
                        offset: 9,
                        kind: NoteKind::Cc(1, 0.5),
                        channel: 0,
                    },
                ],
                1500 => vec![
                    Note {
                        offset: 0,
                        kind: note_off(45),
                        channel: 0,
                    },
                    Note {
                        offset: 0,
                        kind: note_off(57),
                        channel: 0,
                    },
                ],
                _ => Vec::new(),
            };
            if let Some(p) = &rig.pool {
                niruaudio::stream::wait_filled(p, std::time::Duration::from_secs(5));
            }
            l.fill(0.0);
            r.fill(0.0);
            ALLOCS.store(0, O::Relaxed);
            COUNT.with(|c| c.set(true));
            rig.e.process(&v, &notes, &mut l, &mut r);
            COUNT.with(|c| c.set(false));
            assert_eq!(ALLOCS.load(O::Relaxed), 0, "block {b}");
            drop(notes);
        }
    }
}

fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    Some(ticks as f64 / 100.0)
}

/// A heavy chord, streamed: 16 notes, two layers each, for 20 s.
#[test]
fn a_heavy_streamed_chord_costs_little() {
    let _s = serial();
    let t = Tmp::new("perf");
    let d = t.0.join("NIRU-INST-P");
    let ks = keys(36, 84, 3);
    for &k in &ks {
        for l in 1..=2 {
            write_flac(
                &d.join(format!("P_{}_v{l}.flac", name(k))),
                &tone(k, 0.1, 25.0, SR, 2),
                48000,
            );
        }
    }
    std::fs::write(d.join("pack.toml"), "loop = \"none\"\n").unwrap();
    let i = load(&d, StreamMode::Always);
    assert!(i.streaming);
    let mut rig = rig(i);
    let mut v = values();
    v[VOICES] = 16.0;
    let chord: Vec<(usize, NoteKind)> = (0..16)
        .map(|k| (k * 7, note_on(40 + 3 * k as u8, 0.6)))
        .collect();
    let n = (20.0 * SR) as usize;
    let c0 = thread_cpu();
    let t0 = std::time::Instant::now();
    let (l, _) = rig.render(&v, &chord, n);
    let wall = t0.elapsed().as_secs_f64();
    let cpu = thread_cpu().zip(c0).map(|(a, b)| a - b).unwrap_or(wall);
    let voices = 16.0;
    let per_voice = cpu / 20.0 / voices * 100.0;
    eprintln!(
        "MULTI perf: 16 streamed notes for 20 s: {cpu:.2} s CPU ({per_voice:.3} % of a core per voice), underruns {}",
        rig.e.underruns
    );
    assert!(rms(&l[(19.0 * SR) as usize..]) > 0.01, "still sounding");
    assert_eq!(rig.e.underruns, 0);
    assert!(per_voice < 2.0, "{per_voice}");
}

// ---------------------------------------------------------------- the plugin

fn ctx<'a>(
    shared: &'a Arc<niruaudio::shared::Shared>,
    notes: &'a [Note],
    offline: bool,
) -> Context<'a> {
    Context {
        transport: Transport {
            offline,
            ..Transport::default()
        },
        shared,
        sample_rate: SR,
        notes,
        block_offset: 0,
        sidechain: None,
    }
}

#[test]
fn a_chosen_pack_brings_its_settings_and_a_project_keeps_its_own() {
    let _s = serial();
    let t = Tmp::new("plugin");
    let d = pad_pack(&t.0, "VALV", "freeze", &[57]);
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 256, shared.clone());
    // Chosen in the browser: an absolute path new to the project.
    shared.set_string(multi::SLOT_PACK, &d.to_string_lossy());
    assert!(p.wait_pack(60.0));
    let mut l = vec![0.0; 256];
    let mut r = vec![0.0; 256];
    let v = values();
    p.process(&v, &ctx(&shared, &[], true), &mut l, &mut r);
    assert!(p.has_pack());
    assert_eq!(shared.get(MODE) as usize, M_MULTI);
    assert_eq!(shared.get(SUSTAIN_MODE), 1.0);
    assert_eq!(shared.get(RELEASE), 4000.0);
    let view = p.multi_status.view();
    assert_eq!(view.state, multi::V_LOADED);
    assert_eq!(view.name, "VALV");
    // Outside the home: kept absolute in both slots.
    assert_eq!(shared.string(multi::SLOT_PACK_ABS), d.to_string_lossy());
    // It plays offline from the first block.
    let notes = [Note {
        offset: 0,
        kind: note_on(57, 0.9),
        channel: 0,
    }];
    let mut sum = 0.0;
    for b in 0..40 {
        l.fill(0.0);
        r.fill(0.0);
        let n: &[Note] = if b == 0 { &notes } else { &[] };
        p.process(&v, &ctx(&shared, n, true), &mut l, &mut r);
        sum += rms(&l);
    }
    assert!(sum > 0.01);
    // A project naming it relative to a home where it is not, with the
    // old absolute path: found by the absolute one; settings stay.
    shared.edit(RELEASE, 777.0, niruaudio::shared::Gesture::Single);
    let shared2 = niruaudio::plugin::new_shared::<NiruSample>();
    let p2 = NiruSample::new(SR, 256, shared2.clone());
    shared2.edit(RELEASE, 777.0, niruaudio::shared::Gesture::Single);
    shared2.set_string(multi::SLOT_PACK_ABS, &d.to_string_lossy());
    shared2.set_string(multi::SLOT_PACK, "NIRU-INST-VALV");
    assert!(p2.wait_pack(60.0));
    assert_eq!(p2.multi_status.view().state, multi::V_LOADED);
    assert_eq!(
        shared2.get(RELEASE),
        777.0,
        "a project keeps its own settings"
    );
}

#[test]
fn a_missing_pack_says_so_and_keeps_the_settings() {
    let _s = serial();
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let p = NiruSample::new(SR, 256, shared.clone());
    shared.edit(RELEASE, 1234.0, niruaudio::shared::Gesture::Single);
    shared.set_string(multi::SLOT_PACK_ABS, "/nowhere/NIRU-INST-GONE");
    shared.set_string(multi::SLOT_PACK, "NIRU-INST-GONE");
    assert!(p.wait_pack(10.0));
    let v = p.multi_status.view();
    assert_eq!(v.state, multi::V_MISSING);
    assert!(
        v.message.starts_with("PACK NOT FOUND: GONE"),
        "{}",
        v.message
    );
    assert_eq!(shared.string(multi::SLOT_PACK), "NIRU-INST-GONE");
    assert_eq!(shared.get(RELEASE), 1234.0);
    assert!(!p.has_pack());
}

#[test]
fn pack_paths_are_kept_relative_to_the_instrument_home() {
    let home = Path::new("/home/u/Music/Instruments/NIRU Instruments");
    let (p, a) = home::slots_for(&home.join("NIRU-INST-CINDER"), home);
    assert_eq!(p, "NIRU-INST-CINDER");
    assert_eq!(
        a,
        "/home/u/Music/Instruments/NIRU Instruments/NIRU-INST-CINDER"
    );
    let (p, a) = home::slots_for(Path::new("/media/usb/X"), home);
    assert_eq!((p.as_str(), a.as_str()), ("/media/usb/X", "/media/usb/X"));
    let t = Tmp::new("resolve");
    std::fs::create_dir_all(t.0.join("NIRU-INST-A")).unwrap();
    assert_eq!(
        home::resolve("NIRU-INST-A", "/gone/NIRU-INST-A", &t.0),
        Some(t.0.join("NIRU-INST-A"))
    );
    let abs = t.0.join("NIRU-INST-A").to_string_lossy().into_owned();
    assert_eq!(
        home::resolve("NIRU-INST-A", &abs, Path::new("/gone")),
        Some(t.0.join("NIRU-INST-A"))
    );
    assert_eq!(home::resolve("NIRU-INST-B", "/gone/B", &t.0), None);
    let c = home::parse_config("home = \"/x/Inst\"\n\n[[folder]]\npath = \"/media/usb/Packs\"\n");
    assert_eq!(c.home, Some(PathBuf::from("/x/Inst")));
    assert_eq!(c.folders, vec![PathBuf::from("/media/usb/Packs")]);
    assert_eq!(home::parse_config(&home::config_text(&c)), c);
}

#[test]
fn inst_constants_fit_the_parameters() {
    assert_eq!(ARTS.len(), inst::MAX_CHOICES);
    assert_eq!(MODES[M_MULTI], "Multi");
}

/// DVALA and DJUP: articulation folders plus a pack.toml with only
/// sustain and release (FLAC pads). The pack's settings hold for every
/// articulation; with no modwheel key they are choosable, the wheel
/// crossfade is the opt-in.
#[test]
fn articulation_folders_with_a_pack_toml() {
    let _s = serial();
    let t = Tmp::new("djup");
    for (nm, arts, sustain) in [
        ("DVALA", ["01 Preserved", "02 Decayed"], "loop"),
        ("DJUP", ["01 Still", "02 Pulsating"], "freeze"),
    ] {
        let d = t.0.join(format!("NIRU-INST-{nm}"));
        for (j, a) in arts.iter().enumerate() {
            for k in [45u8, 57] {
                write_flac(
                    &d.join(a).join(format!("{nm}_{}.flac", name(k))),
                    &pad(k + 12 * j as u8, 28.0, 22.0, SR, 2),
                    48000,
                );
            }
        }
        std::fs::write(
            d.join("pack.toml"),
            format!("sustain = \"{sustain}\"\nrelease_ms = 4000\n"),
        )
        .unwrap();
        let pd = pack::read(&d).unwrap();
        assert_eq!(pd.format, "NIRU pack");
        assert!(pd.warnings.is_empty(), "{:?}", pd.warnings);
        let i = load(&d, StreamMode::Auto);
        assert_eq!(i.name, nm);
        let names: Vec<&str> = i.choices.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, [pack::art_name(arts[0]), pack::art_name(arts[1])]);
        assert!(!i.has_modwheel);
        assert_eq!(i.playing(0, true), &[0, 1]);
        assert_eq!(i.release_ms, Some(4000.0));
        let fz = sustain == "freeze";
        assert_eq!(i.sustain == SustainMode::Freeze, fz);
        // Every sample of both articulations has a loop in its held part.
        for s in &i.samples {
            let (l0, l1, _) = s.cell.get().unwrap_or_else(|| panic!("{}", s.rel));
            assert!(l0 >= SR as f64 && l1 < 22.0 * SR as f64, "{}", s.rel);
        }
        // The second articulation holds for 40 s at its level.
        let mut rig = rig(i);
        let mut v = values();
        v[ARTICULATION] = 1.0;
        v[SUSTAIN_MODE] = if fz { 1.0 } else { 0.0 };
        let (l, _) = rig.render(&v, &[(0, note_on(57, 0.9))], (40.0 * SR) as usize);
        let f = freq(&l[(2.0 * SR) as usize..(3.0 * SR) as usize], SR);
        assert!((f / hz(69.0) - 1.0).abs() < 0.02, "{nm}: {f}");
        let a = db(rms(&l[(4.0 * SR) as usize..(20.0 * SR) as usize]));
        let b = db(rms(&l[(24.0 * SR) as usize..(40.0 * SR) as usize]));
        assert!((a - b).abs() < 1.5, "{nm}: {a} {b}");
    }
}
