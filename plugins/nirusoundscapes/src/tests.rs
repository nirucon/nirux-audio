//! Engine tests: silence, pitch, chords, vowels measured, the ensemble
//! decorrelated, the throat and overtone, articulations, dynamics, no
//! stuck notes, legato and hold, stability at every rate, presets
//! (complete, level-matched, distinct), the editor, the screen and the
//! cost.
use crate::display;
use crate::engine::{Engine, CTL};
use crate::params::*;
use crate::{editor_spec, NiruSoundscapes, FACTORY, HEIGHT_PX, SCREEN, WIDTH_PX};
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::gui::Widget;
use niruaudio::plugin::{Note, NoteKind, Plugin, PluginInfo, Transport};
use niruaudio::preset::parse_preset;

const SR: f32 = 48000.0;
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

/// Tests share the cores; the cost tests run alone (a write lock) so the
/// others do not slow them down.
static CORES: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn shared_cores() -> std::sync::RwLockReadGuard<'static, ()> {
    CORES.read().unwrap_or_else(|e| e.into_inner())
}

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

/// One section alone, dry, steady: no vibrato, drift or detune.
fn solo(section: &str, extra: &[(&str, &str)]) -> Vec<f32> {
    let mut v = with(&[
        ("choir", "0"),
        ("strings", "0"),
        ("brass", "0"),
        ("texture", "0"),
        ("space", "0"),
        ("attack", "20"),
        ("release", "200"),
        ("darkness", "0"),
        ("vibrato", "0"),
        ("scatter", "0"),
        ("spread", "0"),
        ("motion", "0"),
        ("bow", "0"),
        ("breath", "0"),
    ]);
    set(&mut v, section, "100");
    for (k, t) in extra {
        set(&mut v, k, t);
    }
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

/// Render `n` samples in blocks of `block`, with events at absolute times.
fn render_blocks(
    e: &mut Engine,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut notes: Vec<Note> = Vec::new();
    while pos < n {
        let end = (pos + block).min(n);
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
        e.process(v, &notes, &mut l[pos..end], &mut r[pos..end]);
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
    render_blocks(e, v, events, n, 512)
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

fn hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

const FFT_N: usize = 1 << 15;

/// Power spectrum (bins 0..n/2) of a 32k frame with a Hann window.
fn power(x: &[f32]) -> Vec<f32> {
    let n = FFT_N;
    let fft = Fft::new(n);
    let w = niruaudio::dsp::fft::hann(n);
    let mut buf: Vec<Complex> = (0..n)
        .map(|i| Complex::new(x.get(i).copied().unwrap_or(0.0) * w[i], 0.0))
        .collect();
    fft.forward(&mut buf);
    buf[..n / 2].iter().map(|c| c.norm_sqr()).collect()
}

fn bin_hz(k: usize) -> f32 {
    k as f32 * SR / FFT_N as f32
}

fn hz_bin(f: f32) -> usize {
    (f * FFT_N as f32 / SR).round() as usize
}

/// Energy between two frequencies (averaged over 32k frames).
fn band_energy(x: &[f32], lo: f32, hi: f32) -> f32 {
    let mut e = 0.0f64;
    for frame in x.chunks_exact(FFT_N) {
        let p = power(frame);
        let (a, b) = (hz_bin(lo).max(1), hz_bin(hi).min(p.len()));
        e += p[a..b].iter().map(|v| *v as f64).sum::<f64>();
    }
    e as f32
}

/// The power-weighted mean of log2(frequency).
fn log_centroid(x: &[f32]) -> f32 {
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for frame in x.chunks_exact(FFT_N) {
        for (k, p) in power(frame).iter().enumerate().skip(2) {
            a += *p as f64 * (bin_hz(k) as f64).log2();
            b += *p as f64;
        }
    }
    (a / b.max(1e-30)) as f32
}

/// The strongest frequency between `lo` and `hi`, refined by the
/// neighbouring bins.
fn peak_hz(x: &[f32], lo: f32, hi: f32) -> f32 {
    let p = power(x);
    let (a, b) = (hz_bin(lo).max(2), hz_bin(hi).min(p.len() - 2));
    let k = (a..b)
        .max_by(|i, j| p[*i].partial_cmp(&p[*j]).unwrap())
        .unwrap();
    let (y0, y1, y2) = (p[k - 1].ln(), p[k].ln(), p[k + 1].ln());
    let d = 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2);
    bin_hz(k) + d * SR / FFT_N as f32
}

/// The pitch by autocorrelation (for a periodic sound with formants,
/// whose strongest partial need not be the fundamental).
fn pitch_ac(x: &[f32], lo: f32, hi: f32) -> f32 {
    let n = 8192.min(x.len() / 2);
    let (min_lag, max_lag) = ((SR / hi) as usize, (SR / lo) as usize);
    let mut best = (0.0f64, min_lag);
    let e0: f64 = x[..n].iter().map(|v| (*v as f64).powi(2)).sum();
    let mut acs = vec![0.0f64; max_lag + 2];
    for (lag, ac) in acs.iter_mut().enumerate().take(max_lag + 2).skip(min_lag) {
        let s: f64 = (0..n).map(|i| x[i] as f64 * x[i + lag] as f64).sum();
        let e1: f64 = x[lag..lag + n].iter().map(|v| (*v as f64).powi(2)).sum();
        *ac = s / (e0 * e1).sqrt().max(1e-30);
    }
    // The first lag that comes close to the best one (no octave errors).
    let top = acs.iter().cloned().fold(0.0, f64::max);
    for lag in min_lag + 1..=max_lag {
        if acs[lag] > 0.9 * top && acs[lag] >= acs[lag - 1] && acs[lag] >= acs[lag + 1] {
            best = (acs[lag], lag);
            break;
        }
    }
    let lag = best.1;
    let (y0, y1, y2) = (acs[lag - 1], acs[lag], acs[lag + 1]);
    let d = 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2);
    SR / (lag as f64 + d) as f32
}

// ------------------------------------------------------------------ basics

#[test]
fn silence_without_notes() {
    let _cores = shared_cores();
    for v in [
        defaults(),
        with(&[
            ("texture", "100"),
            ("brass", "100"),
            ("age", "100"),
            ("drive", "100"),
        ]),
    ] {
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[], secs(1.0));
        assert!(l.iter().chain(&r).all(|s| *s == 0.0));
    }
}

#[test]
fn a_note_rises_holds_and_fades_to_silence() {
    let _cores = shared_cores();
    let v = with(&[("attack", "300"), ("release", "500"), ("decay", "2 s")]);
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, &v, &[on(0, 48), off(secs(2.0), 48)], secs(6.0));
    let m = mid(&l, &r);
    let early = rms(&m[..secs(0.05)]);
    let held = rms(&m[secs(1.2)..secs(2.0)]);
    assert!(held > 0.01, "held {held}");
    assert!(early < 0.5 * held, "attack {early} {held}");
    assert!(
        peak(&m[secs(5.0)..]) < 1e-3,
        "tail {}",
        peak(&m[secs(5.0)..])
    );
    assert_eq!(e.sounding(), 0);
    // And the engine is silent after the tail.
    let (l, _) = render(&mut e, &v, &[], secs(3.0));
    assert!(peak(&l[secs(2.0)..]) < 1e-5);
}

#[test]
fn pitch_follows_the_key_in_every_section() {
    let _cores = shared_cores();
    for (section, extra) in [
        ("strings", vec![("ensemble", "1")]),
        ("choir", vec![("ensemble", "1"), ("choir_type", "Male")]),
        ("brass", vec![("brass_oct", "0")]),
        ("strings", vec![("ensemble", "8")]),
        ("choir", vec![("ensemble", "8")]),
    ] {
        for key in [36u8, 48, 60, 67] {
            let v = solo(section, &extra);
            let mut e = Engine::new(SR);
            let (l, r) = render(&mut e, &v, &[on(0, key)], secs(1.5));
            let m = mid(&l[secs(0.5)..], &r[secs(0.5)..]);
            let want = hz(key as f32);
            let got = pitch_ac(&m, want * 0.7, want * 1.4);
            let cents = 1200.0 * (got / want).log2();
            assert!(
                cents.abs() < 8.0,
                "{section} {key}: {got} for {want} ({cents} cents)"
            );
        }
    }
}

#[test]
fn octaves_and_pitch_bend_move_the_pitch() {
    let _cores = shared_cores();
    let v = solo("strings", &[("ensemble", "1"), ("str_oct", "-1")]);
    let mut e = Engine::new(SR);
    let (l, r) = render(&mut e, &v, &[on(0, 60)], secs(1.0));
    let got = pitch_ac(&mid(&l[secs(0.4)..], &r[secs(0.4)..]), 100.0, 200.0);
    assert!((got / hz(48.0) - 1.0).abs() < 0.01, "{got}");
    let mut e = Engine::new(SR);
    let v = solo("strings", &[("ensemble", "1")]);
    let ev = [on(0, 60), (100, NoteKind::Bend(1.0))];
    let (l, r) = render(&mut e, &v, &ev, secs(1.0));
    let got = pitch_ac(&mid(&l[secs(0.4)..], &r[secs(0.4)..]), 200.0, 400.0);
    assert!((got / hz(62.0) - 1.0).abs() < 0.01, "{got}");
}

#[test]
fn a_chord_sounds_all_its_notes() {
    let _cores = shared_cores();
    let v = solo("strings", &[("ensemble", "1")]);
    let mut e = Engine::new(SR);
    let keys = [45u8, 52, 60];
    let (l, r) = render(&mut e, &v, &chord(0, &keys), secs(1.5));
    let m = mid(&l[secs(0.5)..], &r[secs(0.5)..]);
    let p = power(&m);
    for k in keys {
        let f = hz(k as f32);
        let at = (hz_bin(f * 0.99)..=hz_bin(f * 1.01))
            .map(|b| p[b])
            .fold(0.0f32, f32::max);
        // Between the partials (a quarter tone away) there is little.
        let off = hz_bin(f * 1.03);
        let around = (off..off + 3).map(|b| p[b]).fold(0.0f32, f32::max);
        assert!(at > 100.0 * around, "{k}: {at} {around}");
    }
    // A chord setting adds the notes from one key.
    let mut v = solo("strings", &[("ensemble", "1"), ("chord", "Minor")]);
    set(&mut v, "chord", "Minor");
    let mut e = Engine::new(SR);
    render(&mut e, &v, &[on(0, 57)], secs(0.2));
    assert_eq!(e.sounding(), 3);
}

#[test]
fn vowels_have_their_formants() {
    let _cores = shared_cores();
    // A low male note: many harmonics trace the vowel's envelope.
    let sing = |vowel: &str| {
        let v = solo(
            "choir",
            &[("choir_type", "Male"), ("vowel", vowel), ("ensemble", "4")],
        );
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[on(0, 43)], secs(2.0));
        mid(&l[secs(0.6)..], &r[secs(0.6)..])
    };
    let ratio = |x: &[f32], a: (f32, f32), b: (f32, f32)| {
        10.0 * (band_energy(x, a.0, a.1) / band_energy(x, b.0, b.1).max(1e-20)).log10()
    };
    let oo = sing("0");
    let ah = sing("50");
    let ee = sing("100");
    // AH: a high first formant (600 Hz) and a second near 1 kHz.
    let ah_f1 = ratio(&ah, (500.0, 1150.0), (200.0, 400.0));
    let oo_f1 = ratio(&oo, (500.0, 1150.0), (200.0, 400.0));
    let ee_f1 = ratio(&ee, (500.0, 1150.0), (200.0, 400.0));
    eprintln!("F1 region 0.5-1.15k vs 0.2-0.4k: OO {oo_f1:.1} AH {ah_f1:.1} EE {ee_f1:.1} dB");
    assert!(ah_f1 > oo_f1 + 8.0 && ah_f1 > ee_f1 + 8.0);
    // EE: a low first formant and a high second (1.75 kHz), OO none.
    let ee_f2 = ratio(&ee, (1500.0, 2300.0), (500.0, 1100.0));
    let oo_f2 = ratio(&oo, (1500.0, 2300.0), (500.0, 1100.0));
    eprintln!("F2 region 1.5-2.3k vs 0.5-1.1k: OO {oo_f2:.1} EE {ee_f2:.1} dB");
    assert!(ee_f2 > oo_f2 + 8.0);
    // The strongest region of AH is between 500 and 1200 Hz.
    let f = peak_hz(&ah, 150.0, 4000.0);
    assert!((450.0..1250.0).contains(&f), "AH peak {f}");
}

#[test]
fn the_ensemble_is_decorrelated() {
    let _cores = shared_cores();
    let corr = |size: &str, width: &str| {
        let v = solo(
            "strings",
            &[
                ("ensemble", size),
                ("spread", "50"),
                ("vibrato", "40"),
                ("scatter", "50"),
                ("width", width),
            ],
        );
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[on(0, 55)], secs(2.5));
        let (l, r) = (&l[secs(1.0)..], &r[secs(1.0)..]);
        let lr: f64 = l.iter().zip(r).map(|(a, b)| *a as f64 * *b as f64).sum();
        let ll: f64 = l.iter().map(|a| (*a as f64).powi(2)).sum();
        let rr: f64 = r.iter().map(|a| (*a as f64).powi(2)).sum();
        // The short-term level moves as the voices beat.
        let blocks: Vec<f32> = mid(l, r).chunks(secs(0.02)).map(rms).collect();
        let mean = blocks.iter().sum::<f32>() / blocks.len() as f32;
        let var = blocks.iter().map(|b| (b - mean).powi(2)).sum::<f32>() / blocks.len() as f32;
        ((lr / (ll * rr).sqrt()) as f32, var.sqrt() / mean)
    };
    let (one, one_beat) = corr("1", "100");
    let (eight, eight_beat) = corr("8", "100");
    let (narrow, _) = corr("8", "0");
    eprintln!(
        "L/R correlation: 1 voice {one:.2}, 8 voices {eight:.2}, 8 narrow {narrow:.2}; \
         level motion {one_beat:.3} vs {eight_beat:.3}"
    );
    assert!(one > 0.95, "{one}");
    assert!(eight < 0.85, "{eight}");
    assert!(narrow > 0.95, "{narrow}");
    // The detuned voices beat; a single voice is steady.
    assert!(
        eight_beat > 2.0 * one_beat + 0.02,
        "{one_beat} {eight_beat}"
    );
}

#[test]
fn voices_enter_with_their_own_timing() {
    let _cores = shared_cores();
    // With Scatter the voices of one note start at different times.
    let started = |scatter: &str, at: f32| {
        let v = solo(
            "choir",
            &[("ensemble", "8"), ("scatter", scatter), ("attack", "5")],
        );
        let mut e = Engine::new(SR);
        render(&mut e, &v, &[on(0, 55)], secs(at));
        let s = e.slots.iter().find(|s| s.active).unwrap();
        (0..8).filter(|&k| s.choir.env[k] > 0.0).count()
    };
    let tight = started("0", 0.03);
    let loose = started("100", 0.03);
    let later = started("100", 0.3);
    eprintln!("voices singing after 30 ms: tight {tight}, loose {loose}; after 300 ms {later}");
    assert_eq!(tight, 8);
    assert!(loose <= 5);
    assert_eq!(later, 8);
}

#[test]
fn throat_sings_an_undertone() {
    let _cores = shared_cores();
    let sub = |throat: &str| {
        let v = solo(
            "choir",
            &[("choir_type", "Male"), ("throat", throat), ("vowel", "30")],
        );
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[on(0, 48)], secs(1.5));
        let m = mid(&l[secs(0.5)..], &r[secs(0.5)..]);
        let f = hz(48.0);
        // Energy at the half and one and a half times the note.
        let u = band_energy(&m, f * 0.47, f * 0.53) + band_energy(&m, f * 1.47, f * 1.53);
        10.0 * (u / band_energy(&m, f * 0.97, f * 1.03)).log10()
    };
    let (none, full) = (sub("0"), sub("100"));
    eprintln!("undertone vs fundamental: throat 0 {none:.1} dB, throat 100 {full:.1} dB");
    assert!(full > none + 20.0 && full > -20.0);
}

#[test]
fn overtone_singing_whistles_one_harmonic() {
    let _cores = shared_cores();
    let whistle = |ot: &str| {
        let v = solo(
            "choir",
            &[("choir_type", "Male"), ("overtone", ot), ("vowel", "20")],
        );
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[on(0, 45)], secs(1.5));
        let m = mid(&l[secs(0.7)..], &r[secs(0.7)..]);
        // A whistle is one harmonic standing out from its neighbours:
        // the most any harmonic between 700 Hz and 2.6 kHz rises above
        // the louder of the two beside it.
        let p = power(&m);
        let f = hz(45.0);
        let at = |h: f32| {
            let k = hz_bin(h * f);
            p[k - 2..k + 3].iter().cloned().fold(0.0f32, f32::max)
        };
        let mut best = f32::MIN;
        let mut h = (700.0 / f).ceil();
        while h * f < 2600.0 {
            let side = at(h - 1.0).max(at(h + 1.0));
            best = best.max(10.0 * (at(h) / side).log10());
            h += 1.0;
        }
        best
    };
    let (none, full) = (whistle("0"), whistle("100"));
    eprintln!("one harmonic over its neighbours, 0.7-2.6 kHz: {none:.1} dB, overtone {full:.1} dB");
    assert!(full > none + 12.0);
}

#[test]
fn ponticello_and_dynamics_brighten() {
    let _cores = shared_cores();
    let centre = |pairs: &[(&str, &str)], events: &[(usize, NoteKind)]| {
        let v = solo("strings", pairs);
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, events, secs(1.6));
        let m = mid(&l[secs(0.8)..], &r[secs(0.8)..]);
        (log_centroid(&m), db(rms(&m)))
    };
    let (plain, _) = centre(&[], &[on(0, 55)]);
    let (ponti, _) = centre(&[("ponti", "100")], &[on(0, 55)]);
    assert!(ponti > plain + 0.8, "{plain} {ponti}");
    let (soft, soft_db) = centre(&[], &[(0, NoteKind::Cc(1, 0.0)), on(0, 55)]);
    let (loud, loud_db) = centre(&[], &[(0, NoteKind::Cc(1, 1.0)), on(0, 55)]);
    eprintln!(
        "wheel 0: {:.0} Hz {soft_db:.1} dB, wheel 1: {:.0} Hz {loud_db:.1} dB",
        soft.exp2(),
        loud.exp2()
    );
    assert!(loud > soft + 0.5 && loud_db > soft_db + 10.0);
    // With the wheel turned off it does nothing.
    let (a, _) = centre(&[("wheel", "0")], &[(0, NoteKind::Cc(1, 0.0)), on(0, 55)]);
    assert!((a - plain).abs() < 0.05);
}

#[test]
fn articulations_do_what_they_say() {
    let _cores = shared_cores();
    let play = |artic: &str| {
        let size = if artic == "Spiccato" { "6" } else { "1" };
        let v = solo(
            "strings",
            &[("artic", artic), ("ensemble", size), ("scatter", "30")],
        );
        let mut e = Engine::new(SR);
        let (l, r) = render(&mut e, &v, &[on(0, 55)], secs(2.0));
        mid(&l, &r)
    };
    // Spiccato: a bounce that dies while the key is still down.
    let s = play("Spiccato");
    let first = rms(&s[..secs(0.1)]);
    assert!(rms(&s[secs(0.8)..secs(1.0)]) < 0.02 * first);
    // Tremolo: the level moves 11 to 16 times a second.
    let t = play("Tremolo");
    let env: Vec<f32> = t[secs(1.0)..].chunks(secs(0.02)).map(rms).collect();
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let dev = (env.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / env.len() as f32).sqrt();
    let sus = play("Sustain");
    let env2: Vec<f32> = sus[secs(1.0)..].chunks(secs(0.02)).map(rms).collect();
    let mean2 = env2.iter().sum::<f32>() / env2.len() as f32;
    let dev2 = (env2.iter().map(|x| (x - mean2).powi(2)).sum::<f32>() / env2.len() as f32).sqrt();
    eprintln!(
        "level motion: tremolo {:.2}, sustain {:.2}",
        dev / mean,
        dev2 / mean2
    );
    assert!(dev / mean > 2.0 * dev2 / mean2);
    // Marcato: an accent that settles.
    let m = play("Marcato");
    assert!(rms(&m[..secs(0.15)]) > 1.15 * rms(&m[secs(1.2)..secs(1.6)]));
}

// ------------------------------------------------------------------ notes

#[test]
fn no_stuck_notes_in_any_mode() {
    let _cores = shared_cores();
    let mut rng = crate::dsp::Rng::new(5);
    for (mode, chord, hold) in [
        ("Poly", "Off", "Off"),
        ("Legato", "Off", "Off"),
        ("Poly", "Minor 7", "Off"),
        ("Legato", "Fifth", "Off"),
        ("Poly", "Off", "On"),
    ] {
        let v = with(&[
            ("mode", mode),
            ("chord", chord),
            ("hold", hold),
            ("release", "300"),
            ("decay", "1.5 s"),
            ("glide", "100"),
            ("texture", "50"),
            ("brass", "50"),
        ]);
        let mut e = Engine::new(SR);
        let mut ev = Vec::new();
        let mut down = Vec::new();
        let mut t = 0usize;
        for _ in 0..60 {
            t += (rng.unit() * 3000.0) as usize + 1;
            if down.len() < 10 && (down.is_empty() || rng.unit() < 0.55) {
                let k = 36 + (rng.unit() * 40.0) as u8;
                ev.push(on(t, k));
                down.push(k);
            } else {
                let i = (rng.unit() * down.len() as f32) as usize % down.len();
                ev.push(off(t, down.remove(i)));
            }
        }
        for k in down.drain(..) {
            t += 100;
            ev.push(off(t, k));
        }
        let mut v2 = v.clone();
        if hold == "On" {
            // Hold off at the end lets the latched notes go.
            render(&mut e, &v, &ev, t + 1000);
            set(&mut v2, "hold", "Off");
            render(&mut e, &v2, &[], secs(5.0));
        } else {
            render(&mut e, &v, &ev, t + secs(5.0));
        }
        assert_eq!(e.sounding(), 0, "{mode} {chord} {hold}");
        let (l, r) = render(&mut e, &v2, &[], secs(0.5));
        assert!(peak(&l).max(peak(&r)) < 1e-4, "{mode} {chord} {hold}");
    }
    // All notes off and chokes stop everything quickly.
    let v = defaults();
    let mut e = Engine::new(SR);
    let mut ev = chord(0, &[40, 47, 52, 55]);
    ev.push((secs(1.0), NoteKind::AllOff { sound: true }));
    render(&mut e, &v, &ev, secs(1.2));
    assert_eq!(e.sounding(), 0);
}

#[test]
fn legato_glides_between_notes() {
    let _cores = shared_cores();
    let v = solo(
        "strings",
        &[("mode", "Legato"), ("glide", "300"), ("ensemble", "1")],
    );
    let mut e = Engine::new(SR);
    let ev = [on(0, 48), on(secs(1.0), 55), off(secs(1.05), 48)];
    let (l, r) = render(&mut e, &v, &ev, secs(2.5));
    assert_eq!(e.sounding(), 1, "one line");
    let m = mid(&l, &r);
    let a = pitch_ac(&m[secs(0.5)..secs(0.9)], 100.0, 250.0);
    let mid_glide = pitch_ac(&m[secs(1.04)..secs(1.12)], 100.0, 250.0);
    let b = pitch_ac(&m[secs(2.0)..], 100.0, 250.0);
    eprintln!("legato: {a:.1} -> {mid_glide:.1} -> {b:.1} Hz");
    assert!((a / hz(48.0) - 1.0).abs() < 0.01);
    assert!((b / hz(55.0) - 1.0).abs() < 0.01);
    assert!(mid_glide > a * 1.02 && mid_glide < b * 0.98);
    // No new attack: the level does not dip at the change.
    let before = rms(&m[secs(0.8)..secs(0.95)]);
    let during = rms(&m[secs(1.0)..secs(1.1)]);
    assert!(during > 0.7 * before);
}

#[test]
fn hold_and_the_pedal_latch() {
    let _cores = shared_cores();
    let v = with(&[("hold", "On"), ("release", "200")]);
    let mut e = Engine::new(SR);
    let mut ev = chord(0, &[48, 55]);
    ev.push(off(secs(0.5), 48));
    ev.push(off(secs(0.5), 55));
    render(&mut e, &v, &ev, secs(2.0));
    assert_eq!(e.sounding(), 2, "held");
    // A new chord replaces it.
    render(&mut e, &v, &[on(0, 60)], secs(2.0));
    assert_eq!(e.sounding(), 1);
    let v = with(&[("release", "200")]);
    let mut e = Engine::new(SR);
    let ev = [(0, NoteKind::Cc(64, 1.0)), on(0, 50), off(secs(0.3), 50)];
    render(&mut e, &v, &ev, secs(1.0));
    assert_eq!(e.sounding(), 1);
    render(&mut e, &v, &[(0, NoteKind::Cc(64, 0.0))], secs(3.0));
    assert_eq!(e.sounding(), 0);
}

#[test]
fn many_notes_share_the_section() {
    let _cores = shared_cores();
    // Twelve notes: the oldest are stolen beyond eight, without clicks.
    let v = with(&[("ensemble", "8"), ("attack", "5"), ("space", "0")]);
    let mut e = Engine::new(SR);
    let ev: Vec<_> = (0..12)
        .map(|k| on(secs(0.1) * k, 40 + 3 * k as u8))
        .collect();
    let (l, r) = render(&mut e, &v, &ev, secs(2.0));
    assert!(e.sounding() <= 12);
    let held = e.slots.iter().filter(|s| s.active && s.gate).count();
    assert_eq!(held, 8);
    assert!(l.iter().chain(&r).all(|s| s.is_finite() && s.abs() < 1.0));
    let jumps = l
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(jumps < 0.25, "{jumps}");
}

// ------------------------------------------------------------------ stability

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    let _cores = shared_cores();
    let extreme = with(&[
        ("choir", "100"),
        ("strings", "100"),
        ("brass", "100"),
        ("texture", "100"),
        ("ensemble", "8"),
        ("spread", "100"),
        ("scatter", "100"),
        ("vibrato", "100"),
        ("cluster", "100"),
        ("throat", "100"),
        ("overtone", "100"),
        ("breath", "100"),
        ("bow", "100"),
        ("ponti", "100"),
        ("drive", "100"),
        ("age", "100"),
        ("space", "100"),
        ("decay", "30 s"),
        ("width", "150"),
        ("output", "12"),
        ("velocity", "0"),
        ("dynamics", "100"),
    ]);
    let len = if RELEASE_BUILD { 3.0 } else { 0.6 };
    for sr in [44100.0f32, 48000.0, 88200.0, 96000.0, 192000.0] {
        for kind in ["Wind", "Rumble", "Cavern", "Embers"] {
            let mut v = extreme.clone();
            set(&mut v, "tex_kind", kind);
            let mut e = Engine::new(sr);
            let n = (len * sr) as usize;
            let keys = [21u8, 36, 60, 84, 96, 108];
            let ev: Vec<_> = keys.iter().map(|&k| on(0, k)).collect();
            let (l, r) = render(&mut e, &v, &ev, n);
            for s in l.iter().chain(&r) {
                assert!(s.is_finite() && s.abs() <= 1.0, "{sr} {kind}: {s}");
            }
            assert!(rms(&l[n / 2..]) > 1e-3, "{sr} {kind}: silent");
        }
        // Each section alone at its quietest and darkest, every rate.
        for section in ["choir", "strings", "brass"] {
            let v = solo(section, &[("darkness", "100"), ("dynamics", "0")]);
            let mut e = Engine::new(sr);
            let (l, _) = render(&mut e, &v, &[on(0, 30)], (0.5 * sr) as usize);
            assert!(l.iter().all(|s| s.is_finite()));
        }
    }
}

#[test]
fn any_block_size_sounds_the_same() {
    let _cores = shared_cores();
    let v = with(&[("motion", "60")]);
    let ev = [on(0, 48), on(1000, 55), off(secs(0.6), 48)];
    let mut a = Engine::new(SR);
    let mut b = Engine::new(SR);
    let (la, _) = render_blocks(&mut a, &v, &ev, secs(1.0), 512);
    let (lb, _) = render_blocks(&mut b, &v, &ev, secs(1.0), 64);
    // Control steps follow the notes, so blocks only change rounding.
    let diff = la
        .iter()
        .zip(&lb)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    assert!(diff < 1e-3, "{diff}");
    assert_eq!(CTL, 64);
}

// ------------------------------------------------------------------ presets

#[test]
fn presets_are_complete_and_grouped() {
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
        if cats.last() != Some(&p.category) {
            assert!(!cats.contains(&p.category), "{} is split", p.category);
        }
        assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
        names.push(p.name);
        if !cats.contains(&p.category) {
            cats.push(p.category);
        }
    }
    assert!((40..=60).contains(&FACTORY.len()), "{}", FACTORY.len());
    assert!(cats.len() >= 7, "{cats:?}");
}

/// What a preset does with a chord.
struct Print {
    level: f32,
    centre: f32,
    low: f32,
    width: f32,
    flat: f32,
    attack: f32,
    motion: f32,
    tail: f32,
    peak: f32,
    /// Share of samples in the output ceiling's knee (above -1.6 dBFS).
    knee: f32,
}

/// Gated level: the RMS of the 100 ms blocks within 10 dB of the
/// loudest (so a short spiccato bounce is measured while it sounds).
fn gated_db(l: &[f32], r: &[f32]) -> f32 {
    let blocks: Vec<f32> = l
        .chunks(secs(0.1))
        .zip(r.chunks(secs(0.1)))
        .map(|(a, b)| 0.5 * (rms(a).powi(2) + rms(b).powi(2)))
        .collect();
    let top = blocks.iter().cloned().fold(0.0f32, f32::max);
    let kept: Vec<f32> = blocks.into_iter().filter(|b| *b > top * 0.1).collect();
    db((kept.iter().sum::<f32>() / kept.len().max(1) as f32).sqrt())
}

fn fingerprint(values: &[f32]) -> Print {
    let hold = if RELEASE_BUILD { 9.0 } else { 1.0 };
    let len = hold + if RELEASE_BUILD { 3.0 } else { 0.5 };
    let mut e = Engine::new(SR);
    let keys = [45u8, 52, 57, 60];
    let mut ev = chord(0, &keys);
    for k in keys {
        ev.push(off(secs(hold), k));
    }
    let (l, r) = render(&mut e, values, &ev, secs(len));
    let level = gated_db(&l[..secs(hold)], &r[..secs(hold)]);
    let from = secs((hold - 3.0).max(0.0));
    let m = mid(&l[..secs(hold)], &r[..secs(hold)]);
    let blocks: Vec<f32> = m.chunks(secs(0.05)).map(rms).collect();
    let top = blocks.iter().cloned().fold(0.0f32, f32::max);
    let attack = blocks.iter().position(|b| *b > 0.5 * top).unwrap_or(0) as f32 * 0.05;
    // The loudest three seconds for the spectrum.
    let start = (blocks.iter().position(|b| *b > 0.5 * top).unwrap_or(0) * secs(0.05)).min(from);
    let seg = &m[start..(start + secs(3.0)).min(m.len())];
    let s: Vec<f32> = l[start..start + seg.len()]
        .iter()
        .zip(&r[start..start + seg.len()])
        .map(|(a, b)| 0.5 * (a - b))
        .collect();
    let mblocks: Vec<f32> = seg.chunks(secs(0.02)).map(rms).collect();
    let mean = mblocks.iter().sum::<f32>() / mblocks.len().max(1) as f32;
    let dev = (mblocks.iter().map(|x| (x - mean).powi(2)).sum::<f32>()
        / mblocks.len().max(1) as f32)
        .sqrt();
    let p = power(seg);
    let (mut lg, mut ar, mut n, mut lo, mut all) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for (k, v) in p.iter().enumerate().skip(2) {
        let f = bin_hz(k);
        let v = *v as f64;
        all += v;
        if f < 150.0 {
            lo += v;
        }
        if (100.0..8000.0).contains(&f) {
            lg += v.max(1e-20).ln();
            ar += v;
            n += 1.0;
        }
    }
    let after = mid(&l[secs(hold)..], &r[secs(hold)..]);
    let tail = db(rms(&after[secs(1.0).min(after.len())..]) + 1e-9) - db(top);
    Print {
        level,
        centre: log_centroid(seg),
        low: (10.0 * (lo / all.max(1e-30)).max(1e-9).log10()) as f32,
        width: db(rms(&s)) - db(rms(seg)),
        flat: ((lg / n).exp() / (ar / n)) as f32,
        attack,
        motion: dev / mean.max(1e-9),
        tail,
        peak: db(peak(&l).max(peak(&r))),
        knee: l.iter().chain(&r).filter(|x| x.abs() > 0.83).count() as f32 / (2 * l.len()) as f32,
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
            "{:28} level {:6.1} dB  peak {:5.1}  centre {:6.0} Hz  low {:5.1}  width {:+5.1}  flat {:.3}  attack {:4.2}  motion {:.3}  tail {:6.1}",
            p.name,
            f.level,
            f.peak,
            f.centre.exp2(),
            f.low,
            f.width.max(-60.0),
            f.flat,
            f.attack,
            f.motion,
            f.tail.max(-99.0)
        );
        prints.push((p.name, f));
    }
    if !RELEASE_BUILD {
        return;
    }
    for (name, f) in &prints {
        assert!(
            f.level > -16.0 && f.level < -13.0,
            "{name} level {}",
            f.level
        );
        // Only rare peaks touch the output ceiling's knee.
        assert!(
            f.knee < 3e-4,
            "{name} peaks {} dB, {} in the knee",
            f.peak,
            f.knee
        );
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let (a, b) = (&prints[i].1, &prints[j].1);
            let d = (a.centre - b.centre).abs() / 0.25
                + (a.low - b.low).abs() / 3.0
                + (a.width.max(-30.0) - b.width.max(-30.0)).abs() / 3.0
                + (a.flat.max(1e-4).log10() - b.flat.max(1e-4).log10()).abs() / 0.3
                + ((a.attack + 0.05).log2() - (b.attack + 0.05).log2()).abs() / 1.0
                + (a.motion - b.motion).abs() / 0.05
                + (a.tail.max(-60.0) - b.tail.max(-60.0)).abs() / 8.0;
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
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(f32, f32, f32, f32, String)> = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                assert!(!used[*param], "{} twice", PARAMS[*param].key);
                used[*param] = true;
                let r = size * 0.5;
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
            }
            Widget::Group { rect, .. } => {
                assert!(rect.right() <= WIDTH_PX - 15.0 && rect.bottom() <= HEIGHT_PX - 7.0);
            }
            _ => {}
        }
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
            let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
            assert!(!overlap, "{} overlaps {}", a.4, b.4);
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
    let mut y = r.y + 3.0;
    while y < r.bottom() - 3.0 {
        let mut x = r.x + 12.0;
        while x < r.right() - 12.0 {
            if let Some(h) = display::help(x, y, r) {
                assert!(h.len() < 40, "{h}");
            }
            x += 5.0;
        }
        y += 5.0;
    }
    let a = display::areas(r);
    for (x, y) in [
        (a.vowel.cx(), a.vowel.cy()),
        (a.curve.cx(), a.curve.cy()),
        (a.ensemble.cx(), a.ensemble.cy()),
        (a.meters.x + 5.0, a.meters.cy()),
        (a.meters.right() - 5.0, a.meters.bottom() + 6.0),
        (a.ensemble.right() - 10.0, r.y + 8.0),
    ] {
        assert!(display::help(x, y, r).is_some(), "no help at {x},{y}");
    }
}

fn plugin_ctx<'a>(
    shared: &'a niruaudio::shared::Shared,
    notes: &'a [Note],
) -> niruaudio::plugin::Context<'a> {
    niruaudio::plugin::Context {
        transport: Transport::default(),
        shared,
        sample_rate: SR,
        notes,
        block_offset: 0,
        sidechain: None,
    }
}

#[test]
fn the_screen_moves_only_while_it_sounds() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruSoundscapes>();
    let mut p = NiruSoundscapes::new(SR, 512, shared.clone());
    let v = defaults();
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    for _ in 0..10 {
        p.process(&v, &plugin_ctx(&shared, &[]), &mut l, &mut r);
    }
    let idle = NiruSoundscapes::display_look(0, &shared);
    p.process(&v, &plugin_ctx(&shared, &[]), &mut l, &mut r);
    assert_eq!(idle, NiruSoundscapes::display_look(0, &shared));
    let notes = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 48,
            velocity: 0.8,
        },
        channel: 0,
    }];
    p.process(&v, &plugin_ctx(&shared, &notes), &mut l, &mut r);
    let mut looks = Vec::new();
    for _ in 0..100 {
        p.process(&v, &plugin_ctx(&shared, &[]), &mut l, &mut r);
        looks.push(NiruSoundscapes::display_look(0, &shared));
    }
    looks.dedup();
    assert!(looks.len() > 20, "the screen hardly moves");
}

#[test]
fn a_moving_frame_is_cheap() {
    let _alone = CORES.write().unwrap_or_else(|e| e.into_inner());
    let shared = niruaudio::plugin::new_shared::<NiruSoundscapes>();
    let mut p = NiruSoundscapes::new(SR, 512, shared.clone());
    let v = with(&[("ensemble", "8")]);
    let notes: Vec<Note> = [36u8, 48, 55, 60, 63, 67]
        .iter()
        .map(|&key| Note {
            offset: 0,
            kind: NoteKind::On { key, velocity: 0.9 },
            channel: 0,
        })
        .collect();
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    p.process(&v, &plugin_ctx(&shared, &notes), &mut l, &mut r);
    for _ in 0..60 {
        p.process(&v, &plugin_ctx(&shared, &[]), &mut l, &mut r);
    }
    let info: &PluginInfo = NiruSoundscapes::info();
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSoundscapes>(),
        info,
        &PARAMS,
        FACTORY,
        shared.clone(),
        1.0,
    );
    ed.preview_theme("niru-noir", 1.0);
    ed.tick();
    let mut times = Vec::new();
    for _ in 0..40 {
        for _ in 0..3 {
            p.process(&v, &plugin_ctx(&shared, &[]), &mut l, &mut r);
        }
        let t = std::time::Instant::now();
        ed.tick();
        times.push(t.elapsed());
    }
    times.sort();
    let ms = times[times.len() / 2].as_secs_f64() * 1000.0;
    eprintln!("a moving frame with six notes: {ms:.2} ms");
    if RELEASE_BUILD {
        assert!(ms < 1.0, "{ms}");
    }
}

#[test]
fn the_tail_covers_release_and_space() {
    let _cores = shared_cores();
    let shared = niruaudio::plugin::new_shared::<NiruSoundscapes>();
    let mut p = NiruSoundscapes::new(SR, 512, shared.clone());
    let v = with(&[("release", "20 s"), ("decay", "10 s"), ("space", "50")]);
    let mut l = vec![0.0; 64];
    let mut r = vec![0.0; 64];
    p.process(&v, &plugin_ctx(&shared, &[]), &mut l, &mut r);
    assert!(p.tail_samples() as f32 > 32.0 * SR);
}

// ------------------------------------------------------------------ cost

/// Nanoseconds this thread has run on a CPU (Linux schedstat).
fn thread_cpu_ns() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse().ok()
}

/// Percent of a core for a four-note chord, the best of five runs.
fn cost_of(v: &[f32], len: f32) -> f64 {
    let mut e = Engine::new(SR);
    render(&mut e, v, &chord(0, &[36, 48, 55, 63]), secs(1.0));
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
    let len = if RELEASE_BUILD { 4.0 } else { 0.5 };
    // A full choir and full strings, eight voices each per note.
    let full = with(&[
        ("choir", "100"),
        ("strings", "100"),
        ("ensemble", "8"),
        ("breath", "50"),
        ("bow", "50"),
        ("vibrato", "50"),
        ("space", "50"),
        ("attack", "5"),
    ]);
    let pct = cost_of(&full, len);
    // Everything: brass, texture, throat, overtone, tape.
    let mut all = full.clone();
    for (k, t) in [
        ("brass", "60"),
        ("texture", "60"),
        ("throat", "50"),
        ("overtone", "50"),
        ("ponti", "40"),
        ("drive", "40"),
        ("age", "40"),
        ("darkness", "40"),
    ] {
        set(&mut all, k, t);
    }
    let pct_all = cost_of(&all, len);
    let small = with(&[("ensemble", "3")]);
    let pct_small = cost_of(&small, len);
    eprintln!(
        "NIRUSOUNDSCAPES, four notes at 48 kHz: choir + strings x8 {pct:.2} %, everything {pct_all:.2} %, ensemble 3 {pct_small:.2} % of a core"
    );
    if RELEASE_BUILD {
        assert!(pct < 6.0, "{pct}");
        assert!(pct_all < 8.0, "{pct_all}");
    }
}

/// Listening aid: `NIRUSOUNDSCAPES_WAV_DIR=/some/dir cargo test -p
/// nirusoundscapes --release render_wavs -- --ignored` writes every
/// preset (a chord held for 8 s, then its tail) as 16-bit WAV files.
#[test]
#[ignore]
fn render_wavs() {
    let Some(dir) = std::env::var_os("NIRUSOUNDSCAPES_WAV_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (i, text) in FACTORY.iter().enumerate() {
        let p = parse_preset(&PARAMS, text, true);
        let mut e = Engine::new(SR);
        let keys = [45u8, 52, 57, 60];
        let mut ev = chord(0, &keys);
        for k in keys {
            ev.push(off(secs(8.0), k));
        }
        let (l, r) = render(&mut e, &p.values, &ev, secs(12.0));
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

#[test]
#[ignore]
fn cost_breakdown() {
    let _alone = CORES.write().unwrap_or_else(|e| e.into_inner());
    let base = [
        ("ensemble", "8"),
        ("attack", "5"),
        ("breath", "50"),
        ("bow", "50"),
    ];
    for (name, extra) in [
        (
            "choir only, dry",
            vec![("strings", "0"), ("space", "0"), ("darkness", "0")],
        ),
        (
            "strings only, dry",
            vec![("choir", "0"), ("space", "0"), ("darkness", "0")],
        ),
        ("both, dry", vec![("space", "0"), ("darkness", "0")]),
        ("both, hall", vec![("space", "50")]),
        (
            "nothing",
            vec![("choir", "0"), ("strings", "0"), ("space", "0")],
        ),
    ] {
        let mut v = with(&base);
        for (k, t) in extra {
            set(&mut v, k, t);
        }
        eprintln!("{name:20} {:.2} %", cost_of(&v, 4.0));
    }
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::NiruSoundscapes>();
    let knobs = crate::NiruSoundscapes::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, crate::NiruSoundscapes::params(), &spec).unwrap();
}
