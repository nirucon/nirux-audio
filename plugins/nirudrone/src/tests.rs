//! Engine tests: silence, pitch and key tracking, repeatable randomness,
//! block-size independence, life over minutes, each layer and control
//! doing what it says, hold and the pedal, stealing, stability, presets
//! (complete, level-matched, distinct), the editor and the cost.
use crate::display;
use crate::engine::{Engine, PLAYING};
use crate::params::*;
use crate::{editor_spec, NiruDrone, FACTORY, HEIGHT_PX, SCREEN, WIDTH_PX};
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::gui::Widget;
use niruaudio::plugin::{Note, NoteKind, Plugin, Transport};
use niruaudio::preset::parse_preset;

const SR: f32 = 48000.0;

/// Tests share the cores; the cost test runs alone (a write lock) so the
/// others do not slow it down.
static CORES: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn shared_cores() -> std::sync::RwLockReadGuard<'static, ()> {
    CORES.read().unwrap_or_else(|e| e.into_inner())
}
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn set(v: &mut [f32], key: &str, text: &str) {
    let i = niruaudio::param::find(&PARAMS, key).unwrap_or_else(|| panic!("no {key}"));
    v[i] = PARAMS[i]
        .parse(text)
        .unwrap_or_else(|| panic!("{key} = {text}"));
}

fn with(pairs: &[(&str, &str)]) -> Vec<f32> {
    let mut v = defaults();
    for (k, t) in pairs {
        set(&mut v, k, t);
    }
    v
}

/// Only one layer, dry, no movement in the effects.
fn solo(layer: &str) -> Vec<f32> {
    let mut v = with(&[
        ("harmonic", "0"),
        ("sub", "0"),
        ("air", "0"),
        ("metal", "0"),
        ("events", "0"),
        ("space", "0"),
        ("drive", "0"),
        ("attack", "10"),
        ("cutoff", "18000"),
    ]);
    set(&mut v, layer, "100");
    v
}

fn on(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity: 0.8 })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

fn chord(at: usize, keys: &[u8]) -> Vec<(usize, NoteKind)> {
    keys.iter().map(|&k| on(at, k)).collect()
}

/// Render `n` samples in blocks of the given sizes (cycled), with events
/// at absolute times and the transport moving with the samples.
fn render_blocks(
    e: &mut Engine,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
    blocks: &[usize],
    t: Transport,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut bi = 0;
    let mut notes: Vec<Note> = Vec::new();
    let sr = e.sample_rate();
    while pos < n {
        let end = (pos + blocks[bi % blocks.len()]).min(n);
        bi += 1;
        notes.clear();
        for &(at, kind) in events {
            if at >= pos && at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind,
                    channel: 0,
                });
            }
        }
        notes.sort_by_key(|n| n.offset);
        let mut tt = t;
        if let Some(b) = t.beats {
            tt.beats = Some(b + pos as f64 / sr as f64 * t.bpm() / 60.0);
        }
        e.process(v, &tt, &notes, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    (l, r)
}

fn render(
    e: &mut Engine,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    render_blocks(e, v, events, n, &[256], Transport::default())
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

fn mid(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

/// Power spectrum (bins 0..n/2) of a 16k frame with a Hann window.
fn power(x: &[f32]) -> Vec<f32> {
    let n = 1 << 14;
    let fft = Fft::new(n);
    let w = niruaudio::dsp::fft::hann(n);
    let mut buf: Vec<Complex> = (0..n)
        .map(|i| Complex::new(x.get(i).copied().unwrap_or(0.0) * w[i], 0.0))
        .collect();
    fft.forward(&mut buf);
    buf[..n / 2].iter().map(|c| c.norm_sqr()).collect()
}

fn bin_hz(k: usize) -> f32 {
    k as f32 * SR / (1 << 14) as f32
}

/// The power-weighted mean of log2(frequency) (after NIRUSYNTH's tests).
fn log_centroid(x: &[f32]) -> f32 {
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for frame in x.chunks_exact(1 << 14) {
        for (k, p) in power(frame).iter().enumerate().skip(1) {
            a += *p as f64 * (bin_hz(k) as f64).log2();
            b += *p as f64;
        }
    }
    (a / b.max(1e-30)) as f32
}

/// Energy share (dB) below `hz`.
fn share_below(x: &[f32], hz: f32) -> f32 {
    let (mut lo, mut all) = (0.0f64, 0.0f64);
    for frame in x.chunks_exact(1 << 14) {
        for (k, p) in power(frame).iter().enumerate().skip(1) {
            all += *p as f64;
            if bin_hz(k) < hz {
                lo += *p as f64;
            }
        }
    }
    (10.0 * (lo / all.max(1e-30)).max(1e-9).log10()) as f32
}

/// Spectral flatness 0..1 (1 = white noise) between 100 Hz and 8 kHz.
fn flatness(x: &[f32]) -> f32 {
    let p = power(x);
    let (mut lg, mut ar, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for (k, v) in p.iter().enumerate() {
        let f = bin_hz(k);
        if (100.0..8000.0).contains(&f) {
            let v = (*v as f64).max(1e-20);
            lg += v.ln();
            ar += v;
            n += 1.0;
        }
    }
    ((lg / n).exp() / (ar / n)) as f32
}

/// Half-octave band energies (dB re the total) of a frame.
fn bands(x: &[f32]) -> Vec<f32> {
    let mut e = [0.0f64; 18];
    for (k, p) in power(x).iter().enumerate().skip(1) {
        let b = ((bin_hz(k) as f64 / 31.25).log2() * 2.0).floor();
        if (0.0..18.0).contains(&b) {
            e[b as usize] += *p as f64;
        }
    }
    let total: f64 = e.iter().sum::<f64>().max(1e-30);
    e.iter()
        .map(|v| (10.0 * (v / total).max(1e-6).log10()) as f32)
        .collect()
}

fn dist(a: &[f32], b: &[f32]) -> f32 {
    (a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / a.len() as f32).sqrt()
}

// ------------------------------------------------------------------ basics

#[test]
fn silence_without_notes() {
    let _cores = shared_cores();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &p.values, &[], secs(2.0));
        assert!(peak(&l) == 0.0 && peak(&r) == 0.0, "{}", p.name);
    }
}

#[test]
fn a_note_rises_holds_and_fades_to_silence() {
    let _cores = shared_cores();
    let v = with(&[
        ("attack", "500"),
        ("release", "1 s"),
        ("decay", "2 s"),
        ("events", "0"),
    ]);
    let mut e = Engine::new(SR);
    let (l, _) = render(&mut e, &v, &[on(0, 48), off(secs(3.0), 48)], secs(12.0));
    let early = rms(&l[..secs(0.1)]);
    let held = rms(&l[secs(1.5)..secs(3.0)]);
    let end = rms(&l[secs(10.0)..]);
    assert!(db(held) > -30.0 && db(held) < -6.0, "held {}", db(held));
    assert!(
        db(early) < db(held) - 10.0,
        "attack {} {}",
        db(early),
        db(held)
    );
    assert!(db(end) < -100.0, "tail {}", db(end));
    assert_eq!(e.sounding(), 0);
}

#[test]
fn pitch_follows_the_key_and_octave() {
    let _cores = shared_cores();
    for (key, octave, hz) in [
        (45u8, "0", 110.0f32),
        (57, "0", 220.0),
        (57, "-1", 110.0),
        (45, "+1", 220.0),
    ] {
        let mut v = solo("harmonic");
        set(&mut v, "density", "0");
        set(&mut v, "darkness", "100");
        set(&mut v, "octave", octave);
        set(&mut v, "motion", "0");
        let mut e = Engine::new(SR);
        let (l, _) = render(&mut e, &v, &[on(0, key)], secs(1.5));
        let p = power(&l[secs(0.5)..]);
        let k = (1..p.len())
            .max_by(|a, b| p[*a].partial_cmp(&p[*b]).unwrap())
            .unwrap();
        let f = bin_hz(k);
        assert!(
            (f / hz - 1.0).abs() < 0.02,
            "key {key} oct {octave}: {f} Hz"
        );
    }
}

#[test]
fn pitch_bend_moves_the_drone() {
    let _cores = shared_cores();
    let mut v = solo("harmonic");
    set(&mut v, "density", "0");
    set(&mut v, "darkness", "100");
    set(&mut v, "motion", "0");
    // The quick bend of 1.x (Bend Glide off).
    set(&mut v, "bend_glide", "0");
    let mut e = Engine::new(SR);
    let ev = [on(0, 57), (100, NoteKind::Bend(1.0))];
    let (l, _) = render(&mut e, &v, &ev, secs(1.5));
    let p = power(&l[secs(0.5)..]);
    let k = (1..p.len())
        .max_by(|a, b| p[*a].partial_cmp(&p[*b]).unwrap())
        .unwrap();
    let want = 220.0 * 2f32.powf(2.0 / 12.0);
    assert!((bin_hz(k) / want - 1.0).abs() < 0.02, "{}", bin_hz(k));
}

// ------------------------------------------------------------------ repeatable

fn busy_patch() -> Vec<f32> {
    with(&[
        ("events", "80"),
        ("event_rate", "3 s"),
        ("metal", "50"),
        ("air", "50"),
        ("age", "40"),
        ("drive", "40"),
        ("evolution", "90"),
        ("motion", "80"),
        ("attack", "300"),
    ])
}

fn busy_events() -> Vec<(usize, NoteKind)> {
    let mut ev = chord(37, &[36, 43, 48]);
    ev.push(on(70_001, 55));
    ev.push(off(150_013, 43));
    ev.push((160_000, NoteKind::Cc(1, 0.5)));
    ev.push((200_003, NoteKind::Bend(0.3)));
    ev
}

#[test]
fn any_block_size_renders_the_same_samples() {
    let _cores = shared_cores();
    let v = busy_patch();
    let ev = busy_events();
    let n = secs(if RELEASE_BUILD { 8.0 } else { 5.0 });
    let t = Transport {
        playing: true,
        tempo: 100.0,
        beats: Some(0.0),
        ..Default::default()
    };
    let mut a = Engine::new(SR);
    let (al, ar) = render_blocks(&mut a, &v, &ev, n, &[512], t);
    for blocks in [&[64usize][..], &[1, 7, 333, 4096, 96, 31]] {
        let mut b = Engine::new(SR);
        let (bl, br) = render_blocks(&mut b, &v, &ev, n, blocks, t);
        assert!(al == bl && ar == br, "blocks {blocks:?} differ");
    }
    assert!(peak(&al) > 0.01);
    assert!(a.life.events > 0, "no events happened");
}

#[test]
fn the_seed_repeats_and_another_seed_differs() {
    let _cores = shared_cores();
    let v = busy_patch();
    let ev = busy_events();
    let n = secs(4.0);
    let mut a = Engine::new(SR);
    let (al, _) = render(&mut a, &v, &ev, n);
    let mut b = Engine::new(SR);
    let (bl, _) = render(&mut b, &v, &ev, n);
    assert!(al == bl, "same seed, different sound");
    // Reset brings the same life back.
    a.reset();
    let (cl, _) = render(&mut a, &v, &ev, n);
    assert!(al == cl, "reset does not replay the same life");
    let mut v2 = v.clone();
    set(&mut v2, "seed", "77");
    let mut d = Engine::new(SR);
    let (dl, _) = render(&mut d, &v2, &ev, n);
    let diff: Vec<f32> = al.iter().zip(&dl).map(|(x, y)| x - y).collect();
    assert!(
        db(rms(&diff[secs(1.0)..])) > db(rms(&al[secs(1.0)..])) - 3.0,
        "seed 77 sounds like seed 1"
    );
}

#[test]
fn a_preroll_does_not_change_the_drone() {
    let _cores = shared_cores();
    // Live, the plugin runs idle (and the walks would move) before the
    // host plays; a note out of silence starts the life from the top, so
    // the bounce and the live take are the same.
    let v = busy_patch();
    let n = secs(5.0);
    let mut fresh = Engine::new(SR);
    let (fl, fr) = render(&mut fresh, &v, &chord(0, &[36, 43, 48]), n);
    for (pre, blocks) in [
        (secs(12.0) + 17, &[256usize][..]),
        (999, &[97, 512, 31][..]),
    ] {
        let mut e = Engine::new(SR);
        let mut ev = chord(pre, &[36, 43, 48]);
        // An earlier drone, long gone before the take.
        if pre > secs(1.0) {
            ev.push(on(0, 60));
            ev.push(off(1000, 60));
        }
        let mut s2 = with(&[("release", "50"), ("space", "0")]);
        s2[SEED] = v[SEED];
        let (l, r) = if pre > secs(1.0) {
            let (_, _) = render_blocks(
                &mut e,
                &s2,
                &ev[3..],
                secs(12.0),
                blocks,
                Transport::default(),
            );
            let shifted: Vec<(usize, NoteKind)> = ev[..3]
                .iter()
                .map(|(at, k)| (at - secs(12.0), *k))
                .collect();
            let (l, r) = render_blocks(&mut e, &v, &shifted, n + 17, blocks, Transport::default());
            (l[17..].to_vec(), r[17..].to_vec())
        } else {
            let (l, r) = render_blocks(&mut e, &v, &ev, n + pre, blocks, Transport::default());
            (l[pre..].to_vec(), r[pre..].to_vec())
        };
        let len = l.len().min(fl.len()) - 100;
        assert!(
            l[..len] == fl[..len] && r[..len] == fr[..len],
            "preroll {pre} changes the drone"
        );
    }
}

// ------------------------------------------------------------------ life

/// Band profiles of 2-second frames of a held chord over `len` seconds.
fn life_frames(v: &[f32], len: f32) -> Vec<Vec<f32>> {
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, v, &chord(0, &[36, 43, 48]), secs(len));
    let m = mid(&l, &r);
    m[secs(10.0)..]
        .chunks_exact(secs(2.0))
        .map(|f| bands(&f[..1 << 14]))
        .collect()
}

/// How much the timbre moves: the mean distance (dB) between frames 10 s
/// apart.
fn change(frames: &[Vec<f32>]) -> f32 {
    let lag = 5;
    let d: Vec<f32> = (0..frames.len() - lag)
        .map(|i| dist(&frames[i], &frames[i + lag]))
        .collect();
    d.iter().sum::<f32>() / d.len() as f32
}

#[test]
fn the_drone_lives_and_never_loops() {
    let _cores = shared_cores();
    let len = 190.0;
    let frames = life_frames(&defaults(), len);
    let c = change(&frames);
    eprintln!("default patch: timbre moves {c:.2} dB per 10 s");
    assert!(c > 0.8, "too static: {c}");
    // No obvious loop: no lag from 6 to 80 s brings the whole sequence of
    // frames back close to where it was.
    let n = frames.len();
    let base: f32 = change(&frames);
    for lag in 3..(n / 2).min(40) {
        let d: f32 = (0..n - lag)
            .map(|i| dist(&frames[i], &frames[i + lag]))
            .sum::<f32>()
            / (n - lag) as f32;
        assert!(
            d > 0.35 * base,
            "the drone repeats after {} s ({d:.2} dB)",
            lag * 2
        );
    }
}

#[test]
fn evolution_sets_how_much_it_changes() {
    let _cores = shared_cores();
    let len = 70.0;
    let still = change(&life_frames(
        &with(&[("evolution", "0"), ("motion", "0")]),
        len,
    ));
    let wild = change(&life_frames(&with(&[("evolution", "100")]), len));
    eprintln!("evolution 0: {still:.2} dB, 100: {wild:.2} dB per 10 s");
    assert!(wild > 2.0 * still, "{still} {wild}");
}

fn centroid_of(v: &[f32]) -> f32 {
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, v, &chord(0, &[45, 52]), secs(3.0));
    log_centroid(&mid(&l, &r)[secs(1.0)..])
}

#[test]
fn darkness_and_cutoff_darken() {
    let _cores = shared_cores();
    let patch = |dark: &str, cut: &str| {
        let mut v = solo("harmonic");
        set(&mut v, "darkness", dark);
        set(&mut v, "cutoff", cut);
        v
    };
    let bright = centroid_of(&patch("0", "18000"));
    let dark = centroid_of(&patch("100", "18000"));
    let cut = centroid_of(&patch("0", "300"));
    eprintln!(
        "centre: bright {:.0} Hz, dark {:.0} Hz, cut {:.0} Hz",
        bright.exp2(),
        dark.exp2(),
        cut.exp2()
    );
    assert!(bright - dark > 1.0, "{bright} {dark}");
    assert!(bright - cut > 1.0, "{bright} {cut}");
    // The default sits in between.
    let mid = centroid_of(&patch("55", "9000"));
    assert!(mid < bright && mid > dark);
}

#[test]
fn density_adds_partials() {
    let _cores = shared_cores();
    let count = |d: &str| {
        let mut v = solo("harmonic");
        set(&mut v, "density", d);
        set(&mut v, "darkness", "20");
        let mut e = Engine::new(SR);
        let (l, _) = render(&mut e, &v, &[on(0, 45)], secs(1.5));
        let p = power(&l[secs(0.5)..]);
        let top = p.iter().cloned().fold(0.0f32, f32::max);
        // Peaks within 40 dB of the strongest, at multiples of 110 Hz.
        (1..=20)
            .filter(|h| {
                let k = (110.0 * *h as f32 / bin_hz(1)).round() as usize;
                p[k - 2..k + 3].iter().cloned().fold(0.0f32, f32::max) > top * 1e-4
            })
            .count()
    };
    let (few, many) = (count("0"), count("100"));
    eprintln!("density 0: {few} partials, 100: {many}");
    assert!(few <= 3 && many >= 14, "{few} {many}");
}

#[test]
fn each_layer_sounds_like_itself() {
    let _cores = shared_cores();
    let run = |v: &[f32]| {
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, v, &[on(0, 45)], secs(3.0));
        mid(&l, &r)[secs(1.0)..].to_vec()
    };
    let harm = run(&solo("harmonic"));
    let sub = run(&solo("sub"));
    let mut a = solo("air");
    set(&mut a, "air_tune", "0");
    let wind = run(&a);
    set(&mut a, "air_tune", "100");
    let tuned = run(&a);
    let metal = run(&solo("metal"));
    for (name, x) in [
        ("harmonic", &harm),
        ("sub", &sub),
        ("wind", &wind),
        ("tuned air", &tuned),
        ("metal", &metal),
    ] {
        eprintln!(
            "{name:10} level {:6.1} dB  centre {:6.0} Hz  flat {:.3}  below 80 Hz {:5.1} dB",
            db(rms(x)),
            log_centroid(x).exp2(),
            flatness(x),
            share_below(x, 80.0)
        );
        assert!(db(rms(x)) > -40.0, "{name} is silent");
    }
    // The sub sits an octave below the 110 Hz note.
    assert!(share_below(&sub, 80.0) > -1.0);
    // Wind is noise, tuned air much less so, the overtones not at all.
    assert!(flatness(&wind) > 0.1, "{}", flatness(&wind));
    assert!(flatness(&tuned) < 0.5 * flatness(&wind));
    assert!(flatness(&harm) < 0.01);
    // Metal rings above the note (twice the note and up).
    assert!(log_centroid(&metal) > log_centroid(&sub) + 2.0);
}

#[test]
fn the_sub_follows_the_lowest_note_only() {
    let _cores = shared_cores();
    let v = solo("sub");
    let mut e = Engine::new(SR);
    let (l, _) = render(&mut e, &v, &chord(0, &[48, 55, 65]), secs(5.0));
    let p = power(&l[secs(4.0)..]);
    let at = |hz: f32| {
        let k = (hz / bin_hz(1)).round() as usize;
        p[k - 2..k + 3].iter().cloned().fold(0.0f32, f32::max)
    };
    let low = at(65.4);
    for hz in [98.0f32, 174.6] {
        assert!(at(hz) < low * 1e-3, "sub under a higher note at {hz} Hz");
    }
}

#[test]
fn events_happen_at_about_the_spacing() {
    let _cores = shared_cores();
    let v = with(&[("events", "60"), ("event_rate", "10 s"), ("attack", "100")]);
    let mut e = Engine::new(SR);
    let len = if RELEASE_BUILD { 300.0 } else { 120.0 };
    render(&mut e, &v, &[on(0, 40)], secs(len));
    let n = e.life.events as f32;
    let want = len / 10.0;
    eprintln!("{n} events in {len} s");
    assert!(
        n > 0.5 * want && n < 1.6 * want,
        "{n} events, want about {want}"
    );
    // Off means none.
    let v = with(&[("events", "0"), ("attack", "100")]);
    let mut e = Engine::new(SR);
    render(&mut e, &v, &[on(0, 40)], secs(30.0));
    assert_eq!(e.life.events, 0);
}

#[test]
fn hits_are_low_and_distant() {
    let _cores = shared_cores();
    let mut v = solo("events");
    set(&mut v, "event_kind", "Hits");
    set(&mut v, "event_rate", "2 s");
    set(&mut v, "space", "60");
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, &v, &[on(0, 40)], secs(10.0));
    let m = mid(&l, &r);
    assert!(e.life.events >= 2);
    assert!(db(rms(&m)) > -40.0, "{}", db(rms(&m)));
    assert!(share_below(&m[secs(2.0)..], 200.0) > -6.0);
}

// ------------------------------------------------------------------ playing

#[test]
fn hold_latches_until_the_next_chord() {
    let _cores = shared_cores();
    let v = with(&[("hold", "On"), ("attack", "100"), ("release", "500")]);
    let mut e = Engine::new(SR);
    let mut ev = chord(0, &[48, 55]);
    ev.push(off(secs(1.0), 48));
    ev.push(off(secs(1.0), 55));
    ev.push(on(secs(6.0), 60));
    ev.push(off(secs(6.5), 60));
    let (l, _) = render(&mut e, &v, &ev, secs(5.0));
    assert!(db(rms(&l[secs(4.0)..])) > -40.0, "Hold did not hold");
    assert_eq!(e.sounding(), 2);
    let (_l, _) = render_blocks(
        &mut e,
        &v,
        &[on(secs(1.0), 60), off(secs(1.5), 60)],
        secs(4.0),
        &[256],
        Transport::default(),
    );
    let keys: Vec<u8> = e
        .voices
        .iter()
        .filter(|v| v.active)
        .map(|v| v.key)
        .collect();
    assert_eq!(keys, vec![60], "the new chord replaces the held one");
    // Hold off releases what no key holds.
    let mut v2 = v.clone();
    set(&mut v2, "hold", "Off");
    render(&mut e, &v2, &[], secs(3.0));
    assert_eq!(e.sounding(), 0);
}

#[test]
fn the_sustain_pedal_holds() {
    let _cores = shared_cores();
    let v = with(&[("attack", "100"), ("release", "300")]);
    let mut e = Engine::new(SR);
    let ev = [
        (0, NoteKind::Cc(64, 1.0)),
        on(10, 50),
        off(secs(0.5), 50),
        (secs(2.0), NoteKind::Cc(64, 0.0)),
    ];
    render(&mut e, &v, &ev[..3], secs(1.5));
    assert_eq!(e.sounding(), 1);
    render(&mut e, &v, &[(0, NoteKind::Cc(64, 0.0))], secs(3.0));
    assert_eq!(e.sounding(), 0);
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn stealing_and_chokes_do_not_click() {
    let _cores = shared_cores();
    let mut v = solo("harmonic");
    set(&mut v, "attack", "10");
    set(&mut v, "release", "10 s");
    set(&mut v, "darkness", "100");
    let mut e = Engine::new(SR);
    let mut ev = Vec::new();
    for k in 0..14u8 {
        ev.push(on(secs(0.2) * k as usize + 5, 40 + k * 3));
    }
    ev.push((secs(3.2), NoteKind::Choke { key: 79 }));
    ev.push((secs(3.5), NoteKind::AllOff { sound: true }));
    // Before the choke: never more than eight held notes.
    let (mut l, _) = render(&mut e, &v, &ev, secs(3.0));
    let held = e.voices.iter().filter(|v| v.active && v.gate).count();
    assert_eq!(held, PLAYING, "held notes");
    let rest: Vec<(usize, NoteKind)> = ev
        .iter()
        .filter(|(at, _)| *at >= secs(3.0))
        .map(|(at, k)| (at - secs(3.0), *k))
        .collect();
    l.extend(render(&mut e, &v, &rest, secs(1.0)).0);
    // The same notes held without stealing (eight of them): the steepest
    // step a clean signal of this kind takes.
    let mut e2 = Engine::new(SR);
    let keys: Vec<u8> = (6..14u8).map(|k| 40 + k * 3).collect();
    let (clean, _) = render(&mut e2, &v, &chord(0, &keys), secs(1.0));
    let natural = max_jump(&clean[secs(0.5)..]);
    let jump = max_jump(&l);
    eprintln!("largest step {jump:.4}, clean chord {natural:.4}");
    assert!(jump < 1.5 * natural, "{jump} vs {natural}");
}

#[test]
fn extremes_stay_finite_and_below_full_scale() {
    let _cores = shared_cores();
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        for corner in 0..3 {
            let v: Vec<f32> = PARAMS
                .iter()
                .enumerate()
                .map(|(i, p)| match corner {
                    0 => p.max,
                    1 => p.min,
                    _ => {
                        if i % 2 == 0 {
                            p.max
                        } else {
                            p.min
                        }
                    }
                })
                .collect();
            let mut e = Engine::new(sr);
            let keys: Vec<u8> = (0..10).map(|k| 12 + k * 11).collect();
            let mut ev = chord(0, &keys);
            ev.push((100, NoteKind::Cc(1, 1.0)));
            ev.push((200, NoteKind::Bend(1.0)));
            let n = (sr * if RELEASE_BUILD { 4.0 } else { 1.0 }) as usize;
            let (l, r) = render_blocks(&mut e, &v, &ev, n, &[480], Transport::default());
            for x in l.iter().chain(&r) {
                assert!(x.is_finite(), "NaN at {sr} corner {corner}");
            }
            let p = peak(&l).max(peak(&r));
            assert!(p <= 0.98, "{p} at {sr} corner {corner}");
        }
    }
}

#[test]
fn the_tide_follows_the_song_position() {
    let _cores = shared_cores();
    let v = with(&[("sync", "1 bar"), ("motion", "100"), ("attack", "10")]);
    // Two plays starting at the same bar render the same samples, even
    // with different histories before it.
    let t = |beats: f64| Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(beats),
        ..Default::default()
    };
    let mut a = Engine::new(SR);
    render_blocks(&mut a, &v, &[], secs(1.0), &[256], t(0.0));
    let (al, _) = render_blocks(&mut a, &v, &[on(0, 48)], secs(2.0), &[256], t(8.0));
    let mut b = Engine::new(SR);
    let (bl, _) = render_blocks(&mut b, &v, &[on(0, 48)], secs(2.0), &[256], t(8.0));
    assert!(al == bl);
    // Played from another bar, the tide is elsewhere.
    let mut c = Engine::new(SR);
    let (cl, _) = render_blocks(&mut c, &v, &[on(0, 48)], secs(2.0), &[256], t(10.0));
    assert!(al != cl);
    // At 120 BPM one bar is two seconds: the tide brightens and darkens
    // the drone at that rate.
    let mut e = Engine::new(SR);
    let (l, _) = render_blocks(&mut e, &v, &[on(0, 48)], secs(8.0), &[256], t(0.0));
    let frames: Vec<f32> = l[secs(2.0)..]
        .chunks_exact(secs(0.25))
        .map(|f| log_centroid(&[f, f].concat()[..1 << 14]))
        .collect();
    // Correlation with itself one bar later beats half a bar later.
    let corr = |lag: usize| {
        let n = frames.len() - lag;
        let m: f32 = frames.iter().sum::<f32>() / frames.len() as f32;
        (0..n)
            .map(|i| (frames[i] - m) * (frames[i + lag] - m))
            .sum::<f32>()
            / n as f32
    };
    assert!(corr(8) > corr(4), "{} {}", corr(8), corr(4));
}

// ------------------------------------------------------------------ presets

#[test]
fn presets_are_complete_and_unique() {
    let _cores = shared_cores();
    let mut names = Vec::new();
    let mut cats = Vec::new();
    for text in FACTORY.iter() {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        let mut in_params = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_params = line == "[params]";
                continue;
            }
            if !in_params || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, val) = line.split_once('=').unwrap();
            let k = k.trim();
            let i = niruaudio::param::find(&PARAMS, k).unwrap_or_else(|| panic!("{}: {k}", p.name));
            let val = val.trim().trim_matches('"');
            assert!(PARAMS[i].parse(val).is_some(), "{}: {k} = {val}", p.name);
        }
        assert!(!p.category.is_empty());
        assert!(!names.contains(&p.name), "{}", p.name);
        // Categories come in one run each, so the menu groups them.
        if cats.last() != Some(&p.category) {
            assert!(!cats.contains(&p.category), "{} is split", p.category);
        }
        assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
        names.push(p.name);
        if !cats.contains(&p.category) {
            cats.push(p.category);
        }
    }
    assert!((48..=64).contains(&FACTORY.len()));
    assert!(cats.len() >= 10, "{cats:?}");
}

/// What a preset does with a chord held for a while.
struct Print {
    level: f32,
    lufs: f32,
    centre: f32,
    low: f32,
    width: f32,
    flat: f32,
    change: f32,
}

fn fingerprint(values: &[f32]) -> Print {
    let len = if RELEASE_BUILD { 40.0 } else { 16.0 };
    // The Arc off: the sound itself (the Arc shapes a piece around it).
    let mut values = values.to_vec();
    values[ARC] = 0.0;
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, &values, &chord(0, &[41, 48, 53]), secs(len));
    let from = secs(len - 12.0);
    let m = mid(&l[from..], &r[from..]);
    let s: Vec<f32> = l[from..]
        .iter()
        .zip(&r[from..])
        .map(|(a, b)| 0.5 * (a - b))
        .collect();
    let both: Vec<f32> = l[from..].iter().chain(&r[from..]).cloned().collect();
    let frames: Vec<Vec<f32>> = m
        .chunks_exact(secs(2.0))
        .map(|f| bands(&f[..1 << 14]))
        .collect();
    let ch = (0..frames.len() - 1)
        .map(|i| dist(&frames[i], &frames[i + 1]))
        .sum::<f32>()
        / (frames.len() - 1) as f32;
    Print {
        level: db(rms(&both)),
        lufs: nirumasterlab_core::offline::integrated(&l[from..], &r[from..], SR as u32),
        centre: log_centroid(&m),
        low: share_below(&m, 120.0),
        width: db(rms(&s)) - db(rms(&m)),
        flat: flatness(&m[..1 << 14]),
        change: ch,
    }
}

#[test]
fn presets_are_level_matched_and_distinct() {
    let _cores = shared_cores();
    let mut prints: Vec<(String, Print)> = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let f = fingerprint(&p.values);
        eprintln!(
            "{:20} {:6.1} LUFS  level {:6.1} dB  centre {:6.0} Hz  low {:5.1}  width {:+5.1}  flat {:.3}  change {:.2}",
            p.name,
            f.lufs,
            f.level,
            f.centre.exp2(),
            f.low,
            f.width.max(-60.0),
            f.flat,
            f.change
        );
        prints.push((p.name, f));
    }
    if RELEASE_BUILD {
        // Loudness as the presets were levelled (BS.1770, as NIRUPULSE's
        // kits): all within a few LU of each other over these 12 s (the
        // 1.x Event Horizon swells widely and sits lowest here).
        let mut ls: Vec<f32> = prints.iter().map(|p| p.1.lufs).collect();
        ls.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = ls[ls.len() / 2];
        for (name, f) in &prints {
            assert!(
                (f.lufs - median).abs() < 3.5,
                "{name} {} LUFS (median {median})",
                f.lufs
            );
            assert!(f.level < -9.0, "{name} level {}", f.level);
        }
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let (a, b) = (&prints[i].1, &prints[j].1);
            let d = (a.centre - b.centre).abs() / 0.25
                + (a.low - b.low).abs() / 3.0
                + (a.width.max(-30.0) - b.width.max(-30.0)).abs() / 3.0
                + (a.flat.max(1e-4).log10() - b.flat.max(1e-4).log10()).abs() / 0.3
                + (a.change - b.change).abs() / 0.5;
            assert!(
                d > 1.0,
                "{} and {} sound alike ({d:.2})",
                prints[i].0,
                prints[j].0
            );
        }
    }
}

// ------------------------------------------------------------------ editor

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let _cores = shared_cores();
    let spec = editor_spec();
    assert!(spec.width <= 900.0 && spec.height <= 600.0);
    assert_eq!(spec.widgets.len(), spec.widget_page.len());
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(f32, f32, f32, f32, String)> = Vec::new();
    let mut on_page: Vec<u8> = Vec::new();
    for (w, page) in spec.widgets.iter().zip(&spec.widget_page) {
        let before = boxes.len();
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                let r = size * 0.5;
                // The knob, its label above and its value below.
                let hw = 20.0f32.max(r);
                boxes.push((
                    x - hw,
                    y - r - 17.0,
                    x + hw,
                    y + r + 16.0,
                    PARAMS[*param].key.into(),
                ));
                assert!(x - hw >= 0.0 && x + hw <= WIDTH_PX && y + r + 16.0 <= HEIGHT_PX);
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                boxes.push((
                    rect.x,
                    rect.y,
                    rect.right(),
                    rect.bottom(),
                    PARAMS[*param].key.into(),
                ));
                assert!(rect.right() <= WIDTH_PX && rect.bottom() <= HEIGHT_PX);
            }
            Widget::Display { rect, .. } | Widget::Vu { rect, .. } => {
                boxes.push((rect.x, rect.y, rect.right(), rect.bottom(), "screen".into()));
                assert!(rect.right() <= WIDTH_PX && rect.bottom() <= HEIGHT_PX);
            }
            _ => {}
        }
        on_page.resize(boxes.len().max(before), *page);
    }
    let missing: Vec<&str> = used
        .iter()
        .enumerate()
        .filter(|(_, u)| !**u)
        .map(|(i, _)| PARAMS[i].key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            let (a, b) = (&boxes[i], &boxes[j]);
            let shared_page = on_page[i] == on_page[j]
                || on_page[i] == niruaudio::gui::editor::ALL_PAGES
                || on_page[j] == niruaudio::gui::editor::ALL_PAGES;
            let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
            assert!(!shared_page || !overlap, "{} overlaps {}", a.4, b.4);
        }
    }
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.key);
        assert!(
            !p.help.is_empty() && p.help.len() < 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

#[test]
fn the_screen_has_help_everywhere_it_draws() {
    let _cores = shared_cores();
    let r = SCREEN;
    let mut y = r.y + 4.0;
    while y < r.bottom() - 4.0 {
        let mut x = r.x + 14.0;
        while x < r.right() - 14.0 {
            if let Some(h) = display::help(x - r.x, y - r.y, r) {
                assert!(h.len() < 40, "{h}");
            }
            x += 7.0;
        }
        y += 7.0;
    }
    for (x, y) in [
        (r.x + 100.0, r.y + 60.0),
        (r.x + 400.0, r.y + 60.0),
        (r.x + 520.0, r.y + 60.0),
    ] {
        assert!(
            display::help(x - r.x, y - r.y, r).is_some(),
            "no help at {x},{y}"
        );
    }
}

#[test]
fn the_screen_moves_only_while_the_drone_lives() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruDrone>();
    let mut p = NiruDrone::new(SR, 512, shared.clone());
    let v = defaults();
    let ctx = |notes: &'static [Note]| niruaudio::plugin::Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes,
        block_offset: 0,
        sidechain: None,
    };
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    for _ in 0..10 {
        p.process(&v, &ctx(&[]), &mut l, &mut r);
    }
    let idle = NiruDrone::display_look(0, &shared);
    p.process(&v, &ctx(&[]), &mut l, &mut r);
    assert_eq!(idle, NiruDrone::display_look(0, &shared));
    static ON: [Note; 1] = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 48,
            velocity: 0.8,
        },
        channel: 0,
    }];
    p.process(&v, &ctx(&ON), &mut l, &mut r);
    let mut looks = Vec::new();
    for _ in 0..200 {
        p.process(&v, &ctx(&[]), &mut l, &mut r);
        looks.push(NiruDrone::display_look(0, &shared));
    }
    looks.dedup();
    assert!(looks.len() > 20, "the screen hardly moves");
}

#[test]
fn the_tail_covers_release_and_space() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruDrone>();
    let mut p = NiruDrone::new(SR, 512, shared.clone());
    let v = with(&[("release", "20 s"), ("decay", "10 s"), ("space", "50")]);
    let ctx = niruaudio::plugin::Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let mut l = vec![0.0; 64];
    let mut r = vec![0.0; 64];
    p.process(&v, &ctx, &mut l, &mut r);
    assert!(p.tail_samples() as f32 > 32.0 * SR);
}

// ------------------------------------------------------------------ cost

/// Nanoseconds this thread has run on a CPU (Linux schedstat).
fn thread_cpu_ns() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse().ok()
}

/// Percent of a core for a three-note chord, the best of five runs of
/// `len` seconds (thread CPU time; other builds on the machine share the
/// cores, the best run is the least disturbed).
fn cost_of(v: &[f32], len: f32) -> f64 {
    let mut e = Engine::new(SR);
    render(&mut e, v, &chord(0, &[36, 43, 48]), secs(1.0));
    let mut best = f64::MAX;
    for _ in 0..5 {
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu_ns());
        render(&mut e, v, &[], secs(len));
        let used = match (cpu, thread_cpu_ns()) {
            (Some(a), Some(b)) if b > a => (b - a) as f64 * 1e-9,
            _ => wall.elapsed().as_secs_f64(),
        };
        best = best.min(used / len as f64 * 100.0);
    }
    best
}

#[test]
fn cost_is_low() {
    let _alone = CORES.write().unwrap_or_else(|e| e.into_inner());
    // Everything on, three notes.
    let v = with(&[
        ("events", "60"),
        ("event_rate", "4 s"),
        ("metal", "60"),
        ("air", "60"),
        ("sub", "60"),
        ("density", "100"),
        ("drive", "40"),
        ("age", "40"),
        ("space", "60"),
        ("attack", "100"),
    ]);
    let pct = cost_of(&v, if RELEASE_BUILD { 6.0 } else { 1.0 });
    eprintln!("NIRUDRONE: three notes, everything on: {pct:.2} % of a core at 48 kHz");
    if RELEASE_BUILD {
        assert!(pct < 5.0, "{pct}");
    }
}

// ------------------------------------------------------------------ 2.0

#[test]
fn the_new_sources_sound_like_themselves() {
    let _cores = shared_cores();
    let run = |layer: &str| {
        let mut v = solo("harmonic");
        set(&mut v, "harmonic", "0");
        set(&mut v, layer, "100");
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &chord(0, &[41, 48]), secs(6.0));
        mid(&l, &r)[secs(2.0)..].to_vec()
    };
    let grain = run("grain");
    let choir = run("choir");
    let abyss = run("abyss");
    let strings = run("strings");
    let weather = run("weather");
    for (name, x) in [
        ("grain", &grain),
        ("choir", &choir),
        ("abyss", &abyss),
        ("strings", &strings),
        ("weather", &weather),
    ] {
        eprintln!(
            "{name:8} level {:6.1} dB  centre {:6.0} Hz  flat {:.3}  below 80 Hz {:5.1} dB",
            db(rms(x)),
            log_centroid(x).exp2(),
            flatness(x),
            share_below(x, 80.0)
        );
        assert!(db(rms(x)) > -45.0, "{name} is silent");
        assert!(peak(x) < 1.0, "{name} clips");
    }
    // The abyss sits under the notes, the choir and strings are tones,
    // grain and weather are noise.
    assert!(
        share_below(&abyss, 80.0) > -1.5,
        "{}",
        share_below(&abyss, 80.0)
    );
    assert!(flatness(&grain) > flatness(&choir));
    assert!(flatness(&weather) > flatness(&strings));
}

#[test]
fn the_new_parameters_at_their_defaults_change_nothing() {
    let _cores = shared_cores();
    let e = Engine::new(SR);
    let v = defaults();
    let r = e.resolve(&v);
    for (i, (a, b)) in v.iter().zip(r.iter()).enumerate() {
        assert!(a.to_bits() == b.to_bits(), "{} moved", PARAMS[i].key);
    }
}

fn arc_patch(form: &str) -> Vec<f32> {
    with(&[
        ("arc", form),
        ("arc_len", "3 min"),
        ("choir", "40"),
        ("strings", "30"),
        ("abyss", "40"),
        ("grain", "20"),
    ])
}

/// Loudness (dB RMS) per `step` seconds.
fn level_curve(l: &[f32], r: &[f32], step: f32) -> Vec<f32> {
    mid(l, r).chunks(secs(step)).map(|c| db(rms(c))).collect()
}

#[test]
fn the_arc_shapes_a_piece_and_repeats() {
    let _cores = shared_cores();
    let v = arc_patch("Descent");
    let n = secs(if RELEASE_BUILD { 190.0 } else { 40.0 });
    let mut a = Engine::new(SR);
    let (al, ar) = render(&mut a, &v, &chord(0, &[38, 45, 50]), n);
    let mut b = Engine::new(SR);
    let (bl, br) = render(&mut b, &v, &chord(0, &[38, 45, 50]), n);
    assert!(al == bl && ar == br, "the Arc does not repeat");
    assert_eq!(a.life.arc_form, 1);
    if !RELEASE_BUILD {
        return;
    }
    let c = level_curve(&al, &ar, 10.0);
    eprintln!("{c:?}");
    // It rises out of silence, holds, and ends in silence.
    assert!(c[6] > c[0] + 3.0, "{c:?}");
    assert!(c[18] < c[12] - 15.0, "{c:?}");
    assert!(a.life.arc_done);
    // Off: the same patch holds its level.
    let mut off = v.clone();
    set(&mut off, "arc", "Off");
    let mut e = Engine::new(SR);
    let (ol, or) = render(&mut e, &off, &chord(0, &[38, 45, 50]), n);
    let c = level_curve(&ol, &or, 10.0);
    assert!((c[18] - c[12]).abs() < 6.0, "{c:?}");
}

#[test]
fn the_arc_follows_the_song_position() {
    let _cores = shared_cores();
    let v = arc_patch("Storm and Void");
    let t = Transport {
        playing: true,
        tempo: 90.0,
        beats: Some(0.0),
        ..Default::default()
    };
    // Starting at 60 s into the song: the Arc is a minute in.
    let mut at = t;
    at.beats = Some(90.0);
    let mut e = Engine::new(SR);
    let _ = render_blocks(&mut e, &v, &chord(0, &[40, 47]), secs(1.0), &[512], at);
    assert!((e.life.arc_secs - 61.0).abs() < 0.2, "{}", e.life.arc_secs);
    // Any block size, the same samples (the Arc moves the effects too).
    let n = secs(6.0);
    let mut a = Engine::new(SR);
    let (al, ar) = render_blocks(&mut a, &v, &chord(37, &[40, 47]), n, &[512], at);
    let mut b = Engine::new(SR);
    let (bl, br) = render_blocks(
        &mut b,
        &v,
        &chord(37, &[40, 47]),
        n,
        &[1, 77, 4096, 300],
        at,
    );
    assert!(al == bl && ar == br);
}

#[test]
fn the_key_follows_the_held_notes_or_is_set() {
    let _cores = shared_cores();
    let mut v = defaults();
    let mut e = Engine::new(SR);
    // D, F, A: D minor.
    let _ = render(&mut e, &v, &chord(0, &[50, 53, 57]), secs(0.5));
    assert_eq!(e.life.key_root, 2);
    assert_eq!(crate::scale::NAMES[e.life.key_scale], "minor");
    assert!(e.life.key_follow && e.life.scale_follow);
    set(&mut v, "key", "E");
    set(&mut v, "scale", "Phrygian");
    let _ = render(&mut e, &v, &[], secs(0.1));
    assert_eq!(e.life.key_root, 4);
    assert_eq!(crate::scale::NAMES[e.life.key_scale], "phrygian");
    assert!(!e.life.key_follow);
}

#[test]
fn played_notes_keep_their_pitch_with_a_set_key() {
    let _cores = shared_cores();
    let mut v = solo("harmonic");
    set(&mut v, "density", "0");
    set(&mut v, "key", "C#");
    set(&mut v, "scale", "Locrian");
    let mut e = Engine::new(SR);
    let (l, _) = render(&mut e, &v, &[on(0, 45)], secs(3.0));
    let p = power(&l[secs(2.0)..]);
    let k = (1..p.len() / 8)
        .max_by(|a, b| p[*a].partial_cmp(&p[*b]).unwrap())
        .unwrap();
    assert!((bin_hz(k) / 110.0 - 1.0).abs() < 0.02, "{}", bin_hz(k));
}

#[test]
fn the_wheel_darkens_and_freeze_stops_the_drift() {
    let _cores = shared_cores();
    let v = with(&[("darkness", "20"), ("cutoff", "6000")]);
    let run = |extra: &[(usize, NoteKind)]| {
        let mut ev = chord(0, &[45, 52]);
        ev.extend_from_slice(extra);
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &ev, secs(4.0));
        log_centroid(&mid(&l, &r)[secs(2.5)..])
    };
    let open = run(&[]);
    let dark = run(&[(secs(0.5), NoteKind::Cc(1, 1.0))]);
    assert!(dark < open - 0.3, "{open} {dark}");
    // Freeze: the life stops moving.
    let frames = |frozen: bool| {
        let mut f = with(&[("evolution", "100"), ("motion", "100")]);
        if frozen {
            set(&mut f, "freeze", "On");
        }
        life_frames(&f, 30.0)
    };
    let moving = change(&frames(false));
    let still = change(&frames(true));
    let calm = change(&life_frames(
        &with(&[("evolution", "0"), ("motion", "0")]),
        30.0,
    ));
    eprintln!("change: moving {moving} frozen {still} calm {calm}");
    assert!(
        still < moving - 1.5 && still < calm + 1.5,
        "{moving} {still} {calm}"
    );
}

#[test]
fn the_macros_move_the_sound() {
    let _cores = shared_cores();
    let base = with(&[("air", "30")]);
    let run = |v: &[f32]| {
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, v, &chord(0, &[45, 52]), secs(5.0));
        let m = mid(&l, &r)[secs(3.0)..].to_vec();
        (log_centroid(&m), flatness(&m), db(rms(&l[secs(3.0)..])))
    };
    let (c0, f0, _) = run(&base);
    let mut t = base.clone();
    set(&mut t, "texture", "100");
    let (_, f1, _) = run(&t);
    assert!(f1 > f0, "texture {f0} {f1}");
    let mut d = base.clone();
    set(&mut d, "distance", "100");
    let (c2, _, _) = run(&d);
    assert!(c2 < c0, "distance {c0} {c2}");
    // Decay wears the drone: its level sags and drops out now and then.
    let dips = |v: &[f32]| {
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, v, &chord(0, &[45, 52]), secs(40.0));
        let c = level_curve(&l[secs(8.0)..], &r[secs(8.0)..], 0.25);
        let mean = c.iter().sum::<f32>() / c.len() as f32;
        mean - c.iter().cloned().fold(f32::MAX, f32::min)
    };
    let mut w = base.clone();
    set(&mut w, "wear", "100");
    let (d0, d1) = (dips(&base), dips(&w));
    eprintln!("decay dips {d0} {d1}");
    assert!(d1 > d0 + 3.0, "decay {d0} {d1}");
}

/// Listening aid: `NIRUDRONE_WAV_DIR=/tmp/x cargo test -p nirudrone
/// --release render_wavs -- --ignored` writes every preset (a chord held
/// for 50 s, released, 10 s of tail) as 16-bit stereo WAV files.
#[test]
#[ignore]
fn render_wavs() {
    let Some(dir) = std::env::var_os("NIRUDRONE_WAV_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (i, text) in FACTORY.iter().enumerate() {
        let p = parse_preset(&PARAMS, text, true);
        let mut e = Engine::new(SR);
        let mut ev = chord(0, &[41, 48, 53]);
        for k in [41u8, 48, 53] {
            ev.push(off(secs(50.0), k));
        }
        let (l, r) = render(&mut e, &p.values, &ev, secs(60.0));
        let mut data = Vec::with_capacity(l.len() * 4);
        for (a, b) in l.iter().zip(&r) {
            for x in [a, b] {
                let v = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
                data.extend_from_slice(&v.to_le_bytes());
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
        let name = format!(
            "{:02}-{}.wav",
            i + 1,
            p.name.to_lowercase().replace(' ', "-")
        );
        std::fs::write(dir.join(name), w).unwrap();
    }
}

// ------------------------------------------------------------ controllers

fn peak_hz(x: &[f32]) -> f32 {
    let p = power(x);
    let k = (1..p.len())
        .max_by(|a, b| p[*a].partial_cmp(&p[*b]).unwrap())
        .unwrap();
    bin_hz(k)
}

#[test]
fn bend_glide_is_slow_and_goes_down_a_fifth() {
    let _cores = shared_cores();
    let mut v = solo("harmonic");
    set(&mut v, "density", "0");
    set(&mut v, "darkness", "100");
    set(&mut v, "motion", "0");
    set(&mut v, "bend_glide", "2 s");
    let mut e = Engine::new(SR);
    let ev = [on(0, 57), (secs(1.0), NoteKind::Bend(-1.0))];
    let (l, _) = render(&mut e, &v, &ev, secs(5.0));
    // Still near A3 a moment after the bend, a fifth down (D3) later.
    let early = peak_hz(&l[secs(1.0)..secs(1.0) + (1 << 14)]);
    let late = peak_hz(&l[secs(4.5)..secs(4.5) + (1 << 14)]);
    let fifth_down = 220.0 * 2f32.powf(-7.0 / 12.0);
    assert!(early > fifth_down * 1.15, "{early}");
    assert!((late / fifth_down - 1.0).abs() < 0.03, "{late}");
}

/// Render with notes on given channels: (time, kind, channel).
fn render_ch(e: &mut Engine, v: &[f32], events: &[(usize, NoteKind, u8)], n: usize) -> Vec<f32> {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    while pos < n {
        let end = (pos + 256).min(n);
        let notes: Vec<Note> = events
            .iter()
            .filter(|(at, _, _)| *at >= pos && *at < end)
            .map(|&(at, kind, channel)| Note {
                offset: (at - pos) as u32,
                kind,
                channel,
            })
            .collect();
        e.process(
            v,
            &Transport::default(),
            &notes,
            &mut l[pos..end],
            &mut r[pos..end],
        );
        pos = end;
    }
    mid(&l, &r)
}

#[test]
fn bank_b_on_the_pad_channel_plays_arc_events_and_keys_stay_notes() {
    let _cores = shared_cores();
    let v = defaults();
    let pad = |key| NoteKind::On { key, velocity: 1.0 };
    // Key 44 on channel 1 is a drone note; on channel 10 (the pads) it
    // is no note at all.
    let mut e = Engine::new(SR);
    let keys = render_ch(&mut e, &v, &[(0, pad(44), 0)], secs(3.0));
    assert!(rms(&keys[secs(2.0)..]) > 1e-3);
    let mut e = Engine::new(SR);
    let pads = render_ch(&mut e, &v, &[(0, pad(44), 9)], secs(3.0));
    assert!(rms(&pads) < 1e-6);
    // Pad Channel Off: every channel plays notes again.
    let mut off = defaults();
    set(&mut off, "pad_channel", "Off");
    let mut e = Engine::new(SR);
    let pads = render_ch(&mut e, &off, &[(0, pad(44), 9)], secs(3.0));
    assert!(rms(&pads[secs(2.0)..]) > 1e-3);
    // Silence (pad 2, note 45) stops the dry drone for a moment.
    let mut v = defaults();
    set(&mut v, "attack", "100");
    set(&mut v, "space", "0");
    set(&mut v, "distance", "0");
    let chord = [(0, pad(48), 0), (0, pad(55), 0)];
    let mut e = Engine::new(SR);
    let plain = render_ch(&mut e, &v, &chord, secs(9.0));
    let mut ev = chord.to_vec();
    ev.push((secs(2.0), pad(45), 9));
    let mut e = Engine::new(SR);
    let hushed = render_ch(&mut e, &v, &ev, secs(9.0));
    let at = |x: &[f32]| db(rms(&x[secs(3.5)..secs(4.5)]));
    assert!(
        at(&hushed) < at(&plain) - 15.0,
        "{} {}",
        at(&hushed),
        at(&plain)
    );
    // ... and it comes back.
    let tail = |x: &[f32]| db(rms(&x[secs(8.0)..]));
    assert!((tail(&hushed) - tail(&plain)).abs() < 3.0);
    // Sink (pad 7, note 50) darkens while it lasts.
    let mut ev = chord.to_vec();
    ev.push((secs(1.0), pad(50), 9));
    let mut e = Engine::new(SR);
    let sunk = render_ch(&mut e, &v, &ev, secs(6.0));
    let c = |x: &[f32]| log_centroid(&x[secs(4.5)..secs(6.0)]);
    assert!(c(&sunk) < c(&plain) - 0.2, "{} {}", c(&sunk), c(&plain));
}

#[test]
fn old_projects_keep_the_quick_bend_and_no_pad_channel() {
    let _cores = shared_cores();
    // A 0.29 project: no line for the new parameters.
    let shared = niruaudio::plugin::new_shared::<crate::NiruDrone>();
    let mut text = niruaudio::plugin::save_state::<crate::NiruDrone>(&shared);
    text = text
        .lines()
        .filter(|l| {
            !l.starts_with("bend_glide")
                && !l.starts_with("pad_channel")
                && !l.starts_with("arc_depth")
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(niruaudio::plugin::load_state::<crate::NiruDrone>(
        &shared, &text
    ));
    assert_eq!(shared.get(BEND_GLIDE), 0.0);
    assert_eq!(shared.get(PAD_CH), 0.0);
    assert_eq!(shared.get(ARC_DEPTH), 100.0);
    // A new instance: the slow glide and the pads on channel 10.
    let fresh = niruaudio::plugin::new_shared::<crate::NiruDrone>();
    assert!(fresh.get(BEND_GLIDE) > 0.0);
    assert_eq!(PAD_CHANNELS[fresh.get(PAD_CH) as usize], "10");
}

#[test]
fn the_knobs_are_the_main_controls() {
    let k = crate::NiruDrone::hw_knobs();
    assert_eq!(k.len(), 8);
    let params: Vec<usize> = k.iter().map(|k| k.param).collect();
    assert_eq!(
        params,
        vec![DARKNESS, TEXTURE, MOTION, DISTANCE, WEAR, ARC_DEPTH, SPACE, OUTPUT]
    );
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::NiruDrone>();
    let knobs = crate::NiruDrone::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, crate::NiruDrone::params(), &spec).unwrap();
}
