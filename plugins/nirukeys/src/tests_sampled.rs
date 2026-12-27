//! Grand (sampled) tests on small packs made here: the pack reader, the
//! stream against the file, pitch at every rate, layers and levels, the
//! dampers, the fallback without a pack, no allocation on the audio
//! thread, and (when installed) the real Salamander pack.
#![allow(clippy::needless_range_loop)]
use crate::engine::{Engine, POOL};
use crate::flac;
use crate::params::*;
use crate::piano::{self, Link, Worker};
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as O};
use std::sync::Arc;

// ----------------------------------------------------- allocation counter

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static COUNT: Cell<bool> = const { Cell::new(false) };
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

// ---------------------------------------------------------------- packs

const RATE: u32 = 48000;

fn key_hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// A test note: a decaying sine at the key's pitch with a 2nd harmonic
/// that grows with the layer (so the layer can be heard), louder with
/// the layer, and a little different on the right.
fn tone(key: u8, layer: usize, secs: f32) -> [Vec<f32>; 2] {
    let n = (secs * RATE as f32) as usize;
    let f = key_hz(key as f32);
    let amp = 0.05 * (layer + 1) as f32;
    let h2 = 0.1 * layer as f32;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let ph = std::f32::consts::TAU * f * t;
        let env = (-t / 3.0).exp();
        let x = amp * env * (ph.sin() + h2 * (2.0 * ph).sin());
        l[i] = x;
        r[i] = x * 0.9;
    }
    [l, r]
}

/// Write a pack: notes at `roots` in `layers` layers, `secs` long, and
/// a short release noise for every key 21..108.
fn make_pack(name: &str, roots: &[u8], layers: usize, secs: f32) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nirukeys-pack-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut txt = String::from("# test pack\nformat nirukeys-piano 1\nname Test\nrate 48000\n");
    for l in 0..layers {
        txt += &format!("layer {} {}\n", l + 1, (127 * (l + 1)) / layers);
    }
    for &k in roots {
        for l in 0..layers {
            let f = format!("n{k:03}v{}.flac", l + 1);
            let [a, b] = tone(k, l, secs);
            std::fs::write(dir.join(&f), flac::encode(RATE, &[a, b], 4096)).unwrap();
            txt += &format!("note {k} {} 0 {f}\n", l + 1);
        }
    }
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..4800)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 9) as f32 / (1u32 << 23) as f32 * 0.4 - 0.2 * (1.0 - i as f32 / 4800.0)
        })
        .collect();
    let rel = flac::encode(RATE, &[noise.clone(), noise], 4096);
    for k in 21u8..=108 {
        let f = format!("r{k:03}.flac");
        std::fs::write(dir.join(&f), &rel).unwrap();
        txt += &format!("release {k} {f}\n");
    }
    std::fs::write(dir.join("pack.txt"), txt).unwrap();
    dir
}

fn sampled() -> Vec<f32> {
    let mut v = defaults();
    v[INSTRUMENT] = SAMPLED as f32;
    v[STRETCH] = 50.0;
    v[RESONANCE] = 0.0;
    v[RELEASE_NOISE] = 0.0;
    v
}

/// An engine with a worker on `dir`, the set loaded.
fn rig(sr: f32, dir: &Path) -> (Engine, Worker) {
    let link = Arc::new(Link::new(POOL, Some(dir.to_path_buf())));
    link.load_now().expect("test pack loads");
    let w = Worker::spawn(link.clone());
    let mut e = Engine::new(sr);
    e.attach(link);
    (e, w)
}

fn render(
    e: &mut Engine,
    v: &[f32],
    ev: &[(usize, NoteKind)],
    n: usize,
    offline: bool,
) -> (Vec<f32>, Vec<f32>) {
    let _ftz = niruaudio::dsp::DenormalGuard::new();
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let block = 256;
    let mut notes: Vec<Note> = Vec::with_capacity(64);
    let t = Transport {
        offline,
        ..Default::default()
    };
    let mut pos = 0;
    while pos < n {
        let end = (pos + block).min(n);
        notes.clear();
        for &(at, kind) in ev {
            if at >= pos && at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind,
                    channel: 0,
                });
            }
        }
        e.process(v, &t, &notes, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    (l, r)
}

fn on(at: usize, key: u8, velocity: f32) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// Frequency of the strongest component between lo and hi (Goertzel scan
/// with parabolic refinement on a fine grid).
fn pitch(x: &[f32], sr: f32, lo: f32, hi: f32) -> f32 {
    let mag = |f: f32| {
        let w = std::f64::consts::TAU * f as f64 / sr as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
            re += *v as f64 * hann * (w * i as f64).cos();
            im += *v as f64 * hann * (w * i as f64).sin();
        }
        (re * re + im * im).sqrt()
    };
    let mut best = (lo, 0.0);
    let mut f = lo;
    while f <= hi {
        let m = mag(f);
        if m > best.1 {
            best = (f, m);
        }
        f += 0.5;
    }
    let mut step = 0.25;
    let mut c = best.0;
    for _ in 0..12 {
        let (a, b) = (mag(c - step), mag(c + step));
        let m = mag(c);
        if a > m {
            c -= step;
        } else if b > m {
            c += step;
        } else {
            step *= 0.5;
        }
    }
    c
}

// ---------------------------------------------------------------- tests

#[test]
fn a_pack_reads_and_maps_every_key() {
    let _c = crate::tests::shared_cores();
    let dir = make_pack("map", &[48, 57, 60], 3, 1.0);
    let stop = AtomicBool::new(false);
    let set = piano::load(&dir, &stop).unwrap();
    assert_eq!(set.layers, 3);
    assert_eq!(set.notes.len(), 9);
    assert_eq!(set.releases.len(), 88);
    // Nearest recorded key, a higher one on a tie.
    for (key, root) in [
        (0u8, 48u8),
        (50, 48),
        (52, 48),
        (53, 57),
        (58, 57),
        (59, 60),
        (127, 60),
    ] {
        let i = set.note(key, 1).unwrap();
        assert_eq!(set.notes[i].root, root, "key {key}");
    }
    // Velocity to layer by the pack's limits (42, 84, 127 of 127).
    assert_eq!(set.layer_for(0.2), 0);
    assert_eq!(set.layer_for(0.5), 1);
    assert_eq!(set.layer_for(1.0), 2);
    // Heads hold half a second, and layers are matched to the top one.
    let n = &set.notes[set.note(57, 0).unwrap()];
    assert_eq!(n.head_len, piano::HEAD);
    assert_eq!(n.frames, RATE as usize);
    assert!((n.gain - 3.0).abs() < 0.3, "gain {}", n.gain);
    assert!(set.ram_bytes > 9 * piano::HEAD * 4);

    // Broken and missing packs say so.
    assert_eq!(
        piano::load(&dir.join("nothing"), &stop).err(),
        Some(piano::LoadError::Missing)
    );
    std::fs::write(
        dir.join("pack.txt"),
        "format nirukeys-piano 1\nrate 48000\nlayer 1 127\nnote 60 1 0 ../x.flac\n",
    )
    .unwrap();
    assert!(matches!(
        piano::load(&dir, &stop),
        Err(piano::LoadError::Broken(_))
    ));
    std::fs::write(
        dir.join("pack.txt"),
        "format nirukeys-piano 1\nrate 48000\nlayer 1 127\nnote 60 1 0 gone.flac\n",
    )
    .unwrap();
    assert!(matches!(
        piano::load(&dir, &stop),
        Err(piano::LoadError::Broken(_))
    ));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_stream_plays_the_file_exactly() {
    let _c = crate::tests::shared_cores();
    // A note at its own key, rate and tuning: every output frame is the
    // file's frame, through the head and every streamed chunk.
    let dir = make_pack("exact", &[60], 1, 2.0);
    let link = Arc::new(Link::new(4, Some(dir.clone())));
    let set = link.load_now().unwrap();
    let mut files = piano::Files::default();
    let mut sc = flac::Scratch::default();
    let mut sv = piano::SVoice::default();
    let s = piano::Start {
        sr: 48000.0,
        key: 60,
        vel: 1.0,
        cents: 0.0,
        a4: 440.0,
        pitch: 1.0,
        hammer: 0.5,
        felt: 0.0,
        soft: 0.0,
        decay: 0.5,
        release_noise: 0.0,
    };
    assert!(sv.start(set, &link.pool, 2, &s));
    assert!(sv.is_streaming());
    let [want, want_r] = tone(60, 0, 2.0);
    let q = |x: f32| (x * 32768.0).round().clamp(-32768.0, 32767.0) / 32768.0;
    let mut got = Vec::new();
    while !sv.finished() && got.len() < 3 * RATE as usize {
        link.service_now(&mut files, &mut sc);
        for _ in 0..256 {
            got.push(sv.tick(set, &link.pool, 2, false));
        }
    }
    assert!(!sv.underrun);
    assert!(got.len() >= want.len());
    for i in 0..want.len() {
        assert!(
            (got[i].0 - q(want[i])).abs() < 1e-6,
            "frame {i}: {} {}",
            got[i].0,
            want[i]
        );
        assert!((got[i].1 - q(want_r[i])).abs() < 1e-6, "frame {i} right");
    }
    assert!(
        link.pool.reads.load(O::Relaxed)
            >= ((2 * RATE) as usize - piano::HEAD).div_ceil(piano::CHUNK) as u64
    );
    sv.stop(&link.pool, 2);
    assert_eq!(link.pool.active(), 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sampled_notes_play_at_their_pitch_at_every_rate() {
    let _c = crate::tests::shared_cores();
    let dir = make_pack("pitch", &[57, 60], 2, 3.0);
    for sr in [44100.0f32, 48000.0, 96000.0] {
        let (mut e, _w) = rig(sr, &dir);
        let v = sampled();
        // On the recorded key, one above and one below; measured after
        // the head, from the stream.
        for key in [57u8, 58, 56, 61] {
            let n = (2.0 * sr) as usize;
            let (l, _) = render(&mut e, &v, &[on(0, key, 0.8), off(n - 1, key)], n, true);
            let a = (0.9 * sr) as usize;
            let seg = &l[a..a + (0.5 * sr) as usize];
            let want = key_hz(key as f32);
            let f = pitch(seg, sr, want * 0.95, want * 1.05);
            let cents = 1200.0 * (f / want).log2();
            assert!(
                cents.abs() < 1.5,
                "{sr} Hz key {key}: {f} Hz ({cents:+.2} cents)"
            );
            assert!(db(rms(seg)) > -40.0, "{sr} key {key} sounds");
            e.reset();
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn velocity_picks_the_layer_and_dynamics_the_level() {
    let _c = crate::tests::shared_cores();
    let dir = make_pack("layers", &[60], 4, 1.5);
    let (mut e, _w) = rig(48000.0, &dir);
    let mut v = sampled();
    v[TONE] = 0.0;
    let mut prints = Vec::new();
    for vel in [0.15f32, 0.45, 0.7, 1.0] {
        let (l, _) = render(&mut e, &v, &[on(0, 60, vel)], 48000, true);
        let seg = &l[4800..24000];
        let f0 = key_hz(60.0);
        let a1 = {
            let w = std::f32::consts::TAU * f0 / 48000.0;
            let (mut re, mut im) = (0.0, 0.0);
            for (i, x) in seg.iter().enumerate() {
                re += x * (w * i as f32).cos();
                im += x * (w * i as f32).sin();
            }
            (re * re + im * im).sqrt()
        };
        let a2 = {
            let w = 2.0 * std::f32::consts::TAU * f0 / 48000.0;
            let (mut re, mut im) = (0.0, 0.0);
            for (i, x) in seg.iter().enumerate() {
                re += x * (w * i as f32).cos();
                im += x * (w * i as f32).sin();
            }
            (re * re + im * im).sqrt()
        };
        prints.push((vel, db(rms(seg)), a2 / a1));
        e.reset();
    }
    eprintln!("{prints:?}");
    // Harder layers are brighter (the test pack's 2nd harmonic).
    for w in prints.windows(2) {
        assert!(w[1].2 > w[0].2 + 0.05, "{prints:?}");
    }
    // The level follows Dynamics' curve, not the recording's loudness.
    let (_, top) = Engine::velocity(&v, 1.0);
    for (vel, lvl, _) in &prints {
        let (_, lv) = Engine::velocity(&v, *vel);
        let want = prints[3].1 + db(lv) - db(top);
        assert!(
            (lvl - want).abs() < 1.0,
            "vel {vel}: {lvl:.1} dB, want {want:.1}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dampers_and_pedals_end_and_hold_sampled_notes() {
    let _c = crate::tests::shared_cores();
    let dir = make_pack("damp", &[48, 60], 1, 4.0);
    let (mut e, _w) = rig(48000.0, &dir);
    let v = sampled();
    let n = 48000 * 3;
    let (l, _) = render(&mut e, &v, &[on(0, 60, 0.8), off(24000, 60)], n, true);
    let tail = db(rms(&l[48000 * 2..]));
    assert!(tail < -90.0, "released note still at {tail:.1} dB");
    assert!(!e.busy(), "the voice ended");
    assert_eq!(e.link().unwrap().pool.active(), 0, "the stream stopped");
    e.reset();
    let (l, _) = render(
        &mut e,
        &v,
        &[(0, NoteKind::Cc(64, 1.0)), on(10, 60, 0.8), off(24000, 60)],
        n,
        true,
    );
    let held = db(rms(&l[48000 * 2..]));
    assert!(
        held > -60.0 && held > tail + 40.0,
        "pedal-held note at {held:.1} dB"
    );
    e.reset();
    // Bass dampers are slower than the treble's.
    let fall = |e: &mut Engine, key: u8| {
        let (l, _) = render(e, &v, &[on(0, key, 0.8), off(24000, key)], 48000, true);
        let a = db(rms(&l[20000..24000]));
        let b = db(rms(&l[28000..32000]));
        e.reset();
        a - b
    };
    let (bass, mid) = (fall(&mut e, 43), fall(&mut e, 60));
    assert!(bass < mid, "bass falls {bass:.1} dB, middle {mid:.1} dB");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn without_a_pack_the_modelled_grand_plays() {
    let _c = crate::tests::shared_cores();
    let dir = std::env::temp_dir().join(format!("nirukeys-nopack-{}", std::process::id()));
    let link = Arc::new(Link::new(POOL, Some(dir)));
    let _w = Worker::spawn(link.clone());
    let mut e = Engine::new(48000.0);
    e.attach(link.clone());
    let v = sampled();
    let (l, _) = render(&mut e, &v, &[on(0, 57, 0.7)], 48000, false);
    let f = pitch(&l[24000..], 48000.0, 200.0, 240.0);
    assert!((1200.0 * (f / 220.0).log2()).abs() < 3.0, "{f}");
    assert!(db(rms(&l)) > -40.0);
    // The worker looked and says so (the screen tells how to install).
    let t = std::time::Instant::now();
    while link.status() != piano::ST_MISSING && t.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(link.status(), piano::ST_MISSING);
    assert!(e.samples().is_none());
}

#[test]
fn sampled_playback_does_not_allocate() {
    let _c = crate::tests::shared_cores();
    let dir = make_pack("alloc", &[48, 60, 72], 2, 2.0);
    let (mut e, _w) = rig(48000.0, &dir);
    let mut v = sampled();
    v[FELT] = 30.0;
    v[DECAY] = 30.0;
    v[RELEASE_NOISE] = 60.0;
    let block = 128;
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut notes: Vec<Note> = Vec::with_capacity(64);
    let t = Transport::default();
    let _ftz = niruaudio::dsp::DenormalGuard::new();
    let mut total = 0;
    for b in 0..1500usize {
        notes.clear();
        if b % 40 == 0 {
            for (j, k) in [48u8, 55, 60, 64, 72].iter().enumerate() {
                notes.push(Note {
                    offset: j as u32,
                    kind: NoteKind::On {
                        key: *k,
                        velocity: 0.3 + 0.1 * j as f32,
                    },
                    channel: 0,
                });
            }
        }
        if b % 40 == 30 {
            for k in [48u8, 55, 60, 64, 72] {
                notes.push(Note {
                    offset: 5,
                    kind: NoteKind::Off {
                        key: k,
                        velocity: 0.0,
                    },
                    channel: 0,
                });
            }
        }
        if b == 700 {
            notes.push(Note {
                offset: 0,
                kind: NoteKind::Bend(0.5),
                channel: 0,
            });
        }
        ALLOCS.store(0, O::Relaxed);
        COUNT.with(|c| c.set(true));
        e.process(&v, &t, &notes, &mut l, &mut r);
        COUNT.with(|c| c.set(false));
        total += ALLOCS.load(O::Relaxed);
        // Like real time: give the worker the block's time.
        std::thread::sleep(std::time::Duration::from_micros(2600));
    }
    assert_eq!(total, 0, "allocations on the audio thread");
    assert!(l.iter().chain(&r).all(|x| x.is_finite()));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------- the installed pack

/// The real pack, when installed (`NIRUKEYS_PIANO_DIR` or the user's).
fn installed() -> Option<PathBuf> {
    std::env::var_os("NIRUKEYS_PIANO_DIR")
        .map(PathBuf::from)
        .or_else(piano::default_dir)
        .filter(|d| d.join("pack.txt").is_file())
}

/// `cargo test -p nirukeys --release salamander -- --ignored`: the real
/// pack loads, every key sounds at its pitch, and its level matches the
/// modelled grand's (the presets' level test).
#[test]
#[ignore]
fn salamander_pack_is_in_tune_and_level_matched() {
    let _c = crate::tests::shared_cores();
    let Some(dir) = installed() else {
        eprintln!("no pack installed");
        return;
    };
    let t0 = std::time::Instant::now();
    let (mut e, _w) = rig(48000.0, &dir);
    let set = e.samples().unwrap();
    eprintln!(
        "{}: {} notes, {} layers, {} releases, {:.1} MB in RAM, loaded in {:.2} s",
        set.name,
        set.notes.len(),
        set.layers,
        set.releases.len(),
        set.ram_bytes as f64 / 1e6,
        t0.elapsed().as_secs_f64()
    );
    let v = sampled();
    for key in (24u8..=96).step_by(5) {
        let (l, r) = render(&mut e, &v, &[on(0, key, 0.7)], 48000 * 2, true);
        let m: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
        let want = key_hz(key as f32);
        // The fundamental of a low string is weak; look at the 2nd partial there.
        let (h, f) = if key < 40 {
            (2.0, want * 2.0)
        } else {
            (1.0, want)
        };
        let got = pitch(&m[24000..72000], 48000.0, f * 0.97, f * 1.03) / h;
        let cents = 1200.0 * (got / want).log2();
        eprintln!("key {key}: {got:.2} Hz ({cents:+.1} cents)");
        // A real piano is stretched: a few cents either way.
        assert!(cents.abs() < 25.0, "key {key} {cents}");
        e.reset();
    }
    // The level of a phrase against the modelled grand.
    let phrase = |e: &mut Engine, v: &[f32]| {
        let mut ev = Vec::new();
        for (i, k) in [48u8, 55, 60, 63].iter().enumerate() {
            ev.push(on(i * 30, *k, 0.75));
            ev.push(off(96000, *k));
        }
        for (i, k) in [67u8, 65, 63, 62, 60, 58].iter().enumerate() {
            let t = 2.2 + i as f32 * 0.3;
            ev.push(on((t * 48000.0) as usize, *k, 0.6 + 0.05 * i as f32));
            ev.push(off(((t + 0.25) * 48000.0) as usize, *k));
        }
        let (l, r) = render(e, v, &ev, 48000 * 9 / 2, true);
        let m: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
        m.chunks(48000).map(|c| db(rms(c))).fold(-200.0, f32::max)
    };
    let s = phrase(&mut e, &v);
    let mut g = defaults();
    g[STRETCH] = 0.0;
    g[RESONANCE] = 0.0;
    g[RELEASE_NOISE] = 0.0;
    let mut plain = Engine::new(48000.0);
    let m = phrase(&mut plain, &g);
    eprintln!("phrase: sampled {s:.1} dB, modelled {m:.1} dB");
    assert!((s - m).abs() < 1.5, "sampled {s:.1} vs modelled {m:.1}");
    for text in crate::FACTORY.iter() {
        let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
        if p.values[INSTRUMENT] as usize == SAMPLED {
            e.reset();
            let lvl = phrase(&mut e, &p.values);
            eprintln!("{}: {lvl:.1} dB", p.name);
            assert!(lvl > -24.0 && lvl < -16.0, "{} {lvl}", p.name);
        }
    }
    // Cost: 4 notes, then 32 held with the pedal, streaming (real time:
    // the worker gets the block's time).
    for keys in [
        &[48u8, 55, 60, 64][..],
        &(36u8..100).step_by(2).collect::<Vec<_>>()[..],
    ] {
        e.reset();
        let mut ev = vec![(0, NoteKind::Cc(64, 1.0))];
        ev.extend(keys.iter().map(|k| on(1, *k, 0.8)));
        render(&mut e, &v, &ev, 2400, false);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        let t = Transport::default();
        let mut used = 0u64;
        let blocks = 48000 * 3 / 256;
        for _ in 0..blocks {
            let a = crate::tests::thread_cpu_ns().unwrap_or(0);
            e.process(&v, &t, &[], &mut l, &mut r);
            used += crate::tests::thread_cpu_ns().unwrap_or(0).saturating_sub(a);
            std::thread::sleep(std::time::Duration::from_micros(5000));
        }
        let pct = used as f64 * 1e-9 / 3.0 * 100.0;
        eprintln!("{} notes: {pct:.2} % of a core", keys.len());
        assert!(pct < 10.0, "{pct}");
    }
    assert_eq!(e.link().unwrap().pool.underruns.load(O::Relaxed), 0);
}

/// `NIRUKEYS_WAV_DIR=DIR cargo test -p nirukeys --release
/// render_sampled_wavs -- --ignored`: listening files of the installed
/// pack (the sampled presets and the modelled grand on the same music).
#[test]
#[ignore]
fn render_sampled_wavs() {
    let _c = crate::tests::shared_cores();
    let (Some(out), Some(dir)) = (std::env::var_os("NIRUKEYS_WAV_DIR"), installed()) else {
        eprintln!("NIRUKEYS_WAV_DIR or the pack is missing");
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let (mut e, _w) = rig(48000.0, &dir);
    let s = |t: f32| (t * 48000.0) as usize;
    // A slow chord progression with the pedal, a melody, low octaves, a
    // soft-to-hard run and a staccato figure.
    let mut ev = Vec::new();
    let chords: [&[u8]; 4] = [
        &[48, 55, 60, 64, 67],
        &[45, 52, 57, 60, 64],
        &[41, 48, 53, 57, 60],
        &[43, 50, 55, 59, 62],
    ];
    for (i, c) in chords.iter().enumerate() {
        let t = i as f32 * 2.0;
        ev.push((s(t), NoteKind::Cc(64, 0.0)));
        ev.push((s(t) + 64, NoteKind::Cc(64, 1.0)));
        for (j, k) in c.iter().enumerate() {
            ev.push(on(s(t) + 200 * j, *k, 0.45 + 0.05 * j as f32));
            ev.push(off(s(t + 1.5), *k));
        }
        for (j, k) in [72u8, 74, 76, 79].iter().enumerate() {
            let tt = t + 0.5 + j as f32 * 0.35;
            ev.push(on(
                s(tt),
                k.wrapping_sub(if i % 2 == 1 { 3 } else { 0 }),
                0.6,
            ));
            ev.push(off(
                s(tt + 0.3),
                k.wrapping_sub(if i % 2 == 1 { 3 } else { 0 }),
            ));
        }
    }
    ev.push((s(8.0), NoteKind::Cc(64, 0.0)));
    for (j, k) in [24u8, 36, 31, 43].iter().enumerate() {
        ev.push(on(s(8.2 + j as f32 * 0.9), *k, 0.85));
        ev.push(off(s(8.9 + j as f32 * 0.9), *k));
    }
    for j in 0..16 {
        let k = 60 + [0u8, 2, 4, 5, 7, 9, 11, 12][j % 8];
        ev.push(on(s(12.0 + j as f32 * 0.18), k, 0.1 + 0.06 * j as f32));
        ev.push(off(s(12.15 + j as f32 * 0.18), k));
    }
    for j in 0..8 {
        let k = [84u8, 79, 76, 72, 76, 79, 84, 88][j];
        ev.push(on(s(15.2 + j as f32 * 0.15), k, 0.75));
        ev.push(off(s(15.27 + j as f32 * 0.15), k));
    }
    ev.sort_by_key(|x| x.0);
    let n = s(19.0);
    let mut takes: Vec<(String, Vec<f32>)> = Vec::new();
    for text in crate::FACTORY.iter() {
        let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
        let i = p.values[INSTRUMENT] as usize;
        if i == SAMPLED || p.name == "Concert Grand" {
            takes.push((p.name.clone(), p.values.clone()));
        }
    }
    for (k, (name, values)) in takes.iter().enumerate() {
        let mut eng = if values[INSTRUMENT] as usize == SAMPLED {
            None
        } else {
            Some(Engine::new(48000.0))
        };
        e.reset();
        let (l, r) = match eng.as_mut() {
            Some(m) => render(m, values, &ev, n, true),
            None => render(&mut e, values, &ev, n, true),
        };
        let mut data = Vec::with_capacity(l.len() * 4);
        for (a, b) in l.iter().zip(&r) {
            for x in [a, b] {
                data.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
        }
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&48000u32.to_le_bytes());
        w.extend_from_slice(&(48000u32 * 4).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        let file = format!("{:02}-{}.wav", k + 1, name.to_lowercase().replace(' ', "-"));
        std::fs::write(out.join(&file), w).unwrap();
        eprintln!("{file}");
    }
}

// ------------------------------------------- the default and old states

#[test]
fn the_default_is_the_sampled_grand_and_falls_back_exactly() {
    let _c = crate::tests::shared_cores();
    assert_eq!(defaults()[INSTRUMENT] as usize, SAMPLED);
    // Without the pack the default plays exactly the modelled grand.
    let ev = [
        on(0, 48, 0.7),
        on(100, 64, 0.5),
        off(30000, 48),
        off(30000, 64),
    ];
    let mut g = defaults();
    g[INSTRUMENT] = GRAND as f32;
    let dir = std::env::temp_dir().join(format!("nirukeys-none-{}", std::process::id()));
    let link = Arc::new(Link::new(POOL, Some(dir)));
    let _w = Worker::spawn(link.clone());
    let mut a = Engine::new(48000.0);
    a.attach(link);
    let mut b = Engine::new(48000.0);
    let (al, ar) = render(&mut a, &defaults(), &ev, 48000, false);
    let (bl, br) = render(&mut b, &g, &ev, 48000, false);
    assert!(db(rms(&al)) > -40.0);
    assert_eq!(al, bl);
    assert_eq!(ar, br);
}

#[test]
fn old_states_and_presets_keep_their_instrument() {
    let _c = crate::tests::shared_cores();
    use niruaudio::preset::{parse, parse_preset, write};
    // Every state and user preset names every parameter: one saved by
    // 0.16.0 with the old default (Grand) loads as Grand.
    let mut old = defaults();
    old[INSTRUMENT] = GRAND as f32;
    let text = write(&PARAMS, &[("format", "nirux-audio-state 1")], &old);
    assert!(text.contains("instrument = \"Grand\"\n"));
    let (_, v) = parse(&PARAMS, &text);
    assert_eq!(v[INSTRUMENT] as usize, GRAND);
    // The gate's state from 0.16.0 keeps its instrument.
    let st = include_str!("../../../gate/states/nirukeys.state");
    let (_, v) = parse(&PARAMS, st);
    assert_eq!(v[INSTRUMENT] as usize, STRINGS);
    // New states name the sampled grand.
    let text = write(&PARAMS, &[], &defaults());
    assert!(text.contains("instrument = \"Grand (sampled)\"\n"));
    // Factory presets: only Init and the Sampled ones follow the default;
    // the modelled ones name their instrument.
    for t in crate::FACTORY.iter() {
        let p = parse_preset(&PARAMS, t, true);
        if p.values[INSTRUMENT] as usize == SAMPLED {
            assert!(p.name == "Init" || p.category == "Sampled", "{}", p.name);
        }
    }
}

/// 1.7.0 audit: an offline render from a fresh instance whose worker has
/// not loaded the set yet (a project just opened) is the same every time:
/// it waits for the set and every streamed chunk, however the worker's
/// timing falls between the blocks.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let _c = crate::tests::shared_cores();
    let dir = make_pack("offline", &[57, 60, 64], 2, 3.0);
    let sr = 48000.0;
    let v = sampled();
    let ev = [on(0, 57, 0.8), on(700, 60, 0.4), on(9000, 64, 0.9)];
    let render_once = |pause_ms: u64| {
        // No `load_now`: the worker loads the set as in a session.
        let link = Arc::new(Link::new(POOL, Some(dir.clone())));
        let _w = Worker::spawn(link.clone());
        let mut e = Engine::new(sr);
        e.attach(link);
        let (mut l, mut r) = render(&mut e, &v, &ev, 12000, true);
        for _ in 0..6 {
            std::thread::sleep(std::time::Duration::from_millis(pause_ms));
            let (a, b) = render(&mut e, &v, &[], 12000, true);
            l.extend(a);
            r.extend(b);
        }
        l.extend(r);
        l
    };
    let a = render_once(0);
    assert!(db(rms(&a)) > -40.0, "silent");
    for pause in [0, 4, 0, 25] {
        let b = render_once(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ (pause {pause} ms)"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
