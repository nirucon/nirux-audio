//! NIRUKEYS tests: each instrument does what it claims (measured), pedals,
//! stealing, stability, presets, the editor and the cost.
#![allow(clippy::needless_range_loop)]
use crate::engine::Engine;
use crate::params::*;
use crate::{editor_spec, FACTORY, HEIGHT_PX, WIDTH_PX};
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::gui::Widget;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::preset::parse_preset;

const SR: f32 = 48000.0;
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

/// Tests share the cores; the cost test runs alone.
static CORES: std::sync::RwLock<()> = std::sync::RwLock::new(());

pub(crate) fn shared_cores() -> std::sync::RwLockReadGuard<'static, ()> {
    CORES.read().unwrap_or_else(|e| e.into_inner())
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

fn inst(name: &str) -> Vec<f32> {
    with(&[("instrument", name)])
}

fn on(at: usize, key: u8, velocity: f32) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

fn cc(at: usize, n: u8, x: f32) -> (usize, NoteKind) {
    (at, NoteKind::Cc(n, x))
}

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn render_sr(
    sr: f32,
    v: &[f32],
    ev: &[(usize, NoteKind)],
    n: usize,
    block: usize,
    t: Transport,
) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(sr);
    render_with(&mut e, v, ev, n, block, t)
}

fn render_with(
    e: &mut Engine,
    v: &[f32],
    ev: &[(usize, NoteKind)],
    n: usize,
    block: usize,
    t: Transport,
) -> (Vec<f32>, Vec<f32>) {
    let _ftz = niruaudio::dsp::DenormalGuard::new();
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut notes: Vec<Note> = Vec::new();
    let sr = e.sample_rate();
    let mut ev: Vec<(usize, NoteKind)> = ev.to_vec();
    ev.sort_by_key(|x| x.0);
    while pos < n {
        let end = (pos + block).min(n);
        notes.clear();
        for &(at, kind) in &ev {
            if at >= pos && at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind,
                    channel: 0,
                });
            }
        }
        let mut tt = t;
        if let Some(b) = t.beats {
            tt.beats = Some(b + pos as f64 / sr as f64 * t.bpm() / 60.0);
        }
        e.process(v, &tt, &notes, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    (l, r)
}

fn render(v: &[f32], ev: &[(usize, NoteKind)], n: usize) -> (Vec<f32>, Vec<f32>) {
    render_sr(SR, v, ev, n, 256, Transport::default())
}

fn mono(v: &[f32], ev: &[(usize, NoteKind)], n: usize) -> Vec<f32> {
    let (l, r) = render(v, ev, n);
    l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()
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

const FFT_N: usize = 1 << 15;

/// Power spectrum of a 32k frame with a Hann window.
fn power(x: &[f32]) -> Vec<f32> {
    let fft = Fft::new(FFT_N);
    let len = x.len().min(FFT_N);
    let w = niruaudio::dsp::fft::hann(len);
    let mut buf: Vec<Complex> = (0..FFT_N)
        .map(|i| Complex::new(if i < len { x[i] * w[i] } else { 0.0 }, 0.0))
        .collect();
    fft.forward(&mut buf);
    buf[..FFT_N / 2].iter().map(|c| c.norm_sqr()).collect()
}

fn bin_hz(k: usize) -> f32 {
    k as f32 * SR / FFT_N as f32
}

/// The strongest frequency between `lo` and `hi` (parabolic interpolation).
fn peak_hz(p: &[f32], lo: f32, hi: f32) -> f32 {
    let a = (lo / bin_hz(1)) as usize;
    let b = ((hi / bin_hz(1)) as usize).min(p.len() - 2);
    let mut best = a.max(1);
    for k in a.max(1)..b {
        if p[k] > p[best] {
            best = k;
        }
    }
    let (y0, y1, y2) = (
        p[best - 1].max(1e-30).ln(),
        p[best].max(1e-30).ln(),
        p[best + 1].max(1e-30).ln(),
    );
    let d = 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2);
    bin_hz(best) + d.clamp(-0.5, 0.5) * bin_hz(1)
}

/// Energy (dB) in a band around `hz`.
fn band_db(p: &[f32], hz: f32, width: f32) -> f32 {
    let a = ((hz - width) / bin_hz(1)).max(1.0) as usize;
    let b = ((hz + width) / bin_hz(1)) as usize;
    let e: f64 = p[a..=b.min(p.len() - 1)].iter().map(|x| *x as f64).sum();
    (10.0 * e.max(1e-30).log10()) as f32
}

/// Power-weighted mean frequency (Hz).
fn centroid(x: &[f32]) -> f32 {
    let p = power(x);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (k, v) in p.iter().enumerate().skip(1) {
        a += *v as f64 * bin_hz(k) as f64;
        b += *v as f64;
    }
    (a / b.max(1e-30)) as f32
}

fn max_d2(x: &[f32]) -> f32 {
    x.windows(3)
        .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
        .fold(0.0, f32::max)
}

// ---------------------------------------------------------------- basics

#[test]
fn silence_without_notes() {
    let _c = shared_cores();
    for i in 0..INSTRUMENTS.len() {
        let mut v = defaults();
        v[INSTRUMENT] = i as f32;
        v[TAPE_AGE] = 60.0;
        v[ROTARY] = 2.0;
        v[DRIVE] = 50.0;
        let (l, r) = render(&v, &[], secs(1.0));
        assert!(peak(&l).max(peak(&r)) == 0.0, "{}", INSTRUMENTS[i]);
    }
}

#[test]
fn every_instrument_plays_at_its_pitch() {
    let _c = shared_cores();
    for i in 0..INSTRUMENTS.len() {
        let mut v = with(&[("stretch", "0"), ("tune", "440")]);
        v[INSTRUMENT] = i as f32;
        // A3, 220 Hz: the organ on its 8' drawbar alone.
        if i == ORGAN {
            v[DRAWBAR] = 0.0;
            v[DRAWBAR + 1] = 0.0;
        }
        let x = mono(&v, &[on(0, 57, 0.6)], secs(1.6));
        let p = power(&x[secs(0.6)..]);
        let f = peak_hz(&p, 150.0, 300.0);
        let cents = 1200.0 * (f / 220.0).log2();
        eprintln!("{}: {f:.2} Hz ({cents:+.1} cents)", INSTRUMENTS[i]);
        // Tape voices wander a few cents on purpose.
        let tol = if i >= CHOIR { 12.0 } else { 3.0 };
        assert!(cents.abs() < tol, "{} {f}", INSTRUMENTS[i]);
    }
}

#[test]
fn notes_end_after_release() {
    let _c = shared_cores();
    for i in 0..INSTRUMENTS.len() {
        let mut v = defaults();
        v[INSTRUMENT] = i as f32;
        let ev = [
            on(0, 48, 0.9),
            on(0, 60, 0.9),
            off(secs(0.5), 48),
            off(secs(0.5), 60),
        ];
        let (l, r) = render(&v, &ev, secs(4.0));
        let tail = peak(&l[secs(3.5)..]).max(peak(&r[secs(3.5)..]));
        assert!(db(tail) < -90.0, "{} rings {}", INSTRUMENTS[i], db(tail));
    }
}

#[test]
fn any_block_size_renders_the_same() {
    let _c = shared_cores();
    for i in 0..INSTRUMENTS.len() {
        let v = with(&[
            ("instrument", INSTRUMENTS[i]),
            ("rotary", "Fast"),
            ("trem_mode", "Autopan"),
            ("tape_age", "30"),
            ("tape_wow", "40"),
            ("drive", "30"),
        ]);
        let ev = [
            on(0, 48, 0.8),
            on(300, 55, 0.5),
            cc(9000, 64, 1.0),
            off(12000, 48),
            on(17000, 72, 1.0),
            (20000, NoteKind::Bend(0.4)),
            off(30000, 55),
            cc(40000, 64, 0.0),
        ];
        let t = Transport {
            playing: true,
            tempo: 97.0,
            beats: Some(3.25),
            offline: false,
            ..Default::default()
        };
        let a = render_sr(SR, &v, &ev, secs(1.2), 7, t);
        let b = render_sr(SR, &v, &ev, secs(1.2), 512, t);
        let d =
            a.0.iter()
                .zip(&b.0)
                .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(d < 1e-5, "{}: {d}", INSTRUMENTS[i]);
    }
}

#[test]
fn extremes_stay_finite_at_every_rate() {
    let _c = shared_cores();
    for &sr in &[44100.0f32, 48000.0, 96000.0, 192000.0] {
        for i in 0..INSTRUMENTS.len() {
            let mut v: Vec<f32> = PARAMS.iter().map(|p| p.max).collect();
            v[INSTRUMENT] = i as f32;
            v[POLYPHONY] = 5.0;
            let mut ev = Vec::new();
            for k in 0..128u8 {
                ev.push(on((k as usize) * 37, k, 1.0));
            }
            ev.push((2000, NoteKind::Bend(1.0)));
            ev.push(cc(3000, 64, 1.0));
            let n = (sr * 1.0) as usize;
            let (l, r) = render_sr(sr, &v, &ev, n, 256, Transport::default());
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
            let pk = peak(&l).max(peak(&r));
            assert!(db(pk) < 12.0, "{} at {sr}: {}", INSTRUMENTS[i], db(pk));
            let mut v2 = v.clone();
            v2.iter_mut()
                .zip(PARAMS.iter())
                .for_each(|(x, p)| *x = p.min);
            v2[INSTRUMENT] = i as f32;
            let (l, r) = render_sr(sr, &v2, &ev, n, 256, Transport::default());
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        }
    }
}

// ---------------------------------------------------------------- pianos

#[test]
fn piano_partials_are_stretched_like_strings() {
    let _c = shared_cores();
    // A2 (110 Hz): partial 10 sits above 1100 Hz (inharmonicity).
    let v = with(&[("stretch", "0"), ("hammer", "100")]);
    let x = mono(&v, &[on(0, 45, 1.0)], secs(1.0));
    let p = power(&x[secs(0.05)..]);
    let f1 = peak_hz(&p, 100.0, 120.0);
    let f10 = peak_hz(&p, 10.0 * f1 - 30.0, 10.0 * f1 + 60.0);
    let ratio = f10 / f1;
    eprintln!("A2 partial 10 / 1 = {ratio:.4}");
    assert!(ratio > 10.01 && ratio < 10.3, "{ratio}");
    // The upright's shorter strings are more inharmonic.
    let v = with(&[
        ("stretch", "0"),
        ("hammer", "100"),
        ("instrument", "Upright"),
    ]);
    let x = mono(&v, &[on(0, 45, 1.0)], secs(1.0));
    let p = power(&x[secs(0.05)..]);
    let u1 = peak_hz(&p, 100.0, 120.0);
    let u10 = peak_hz(&p, 10.0 * u1 - 30.0, 10.0 * u1 + 90.0);
    assert!(u10 / u1 > ratio, "{} {}", u10 / u1, ratio);
}

#[test]
fn stretch_tunes_the_ends_apart() {
    let _c = shared_cores();
    let f = |key: u8, stretch: &str| {
        let v = with(&[("stretch", stretch)]);
        let x = mono(&v, &[on(0, key, 0.6)], secs(1.0));
        let p = power(&x[secs(0.1)..]);
        let hz = crate::dsp::key_hz(key as f32, 440.0);
        peak_hz(&p, hz * 0.95, hz * 1.05)
    };
    let hi0 = f(96, "0");
    let hi1 = f(96, "100");
    let cents = 1200.0 * (hi1 / hi0).log2();
    eprintln!("C7 stretched by {cents:.1} cents");
    assert!(cents > 8.0 && cents < 40.0, "{cents}");
}

#[test]
fn velocity_brightens_the_hammer() {
    let _c = shared_cores();
    let v = defaults();
    let soft = mono(&v, &[on(0, 60, 0.25)], secs(1.0));
    let hard = mono(&v, &[on(0, 60, 1.0)], secs(1.0));
    let (cs, ch) = (centroid(&soft[..FFT_N]), centroid(&hard[..FFT_N]));
    let (ls, lh) = (db(rms(&soft)), db(rms(&hard)));
    eprintln!("soft {cs:.0} Hz {ls:.1} dB, hard {ch:.0} Hz {lh:.1} dB");
    assert!(ch > cs * 1.4, "{cs} {ch}");
    assert!(lh - ls > 10.0, "{ls} {lh}");
    // Felt and the soft pedal darken.
    let felt = mono(&with(&[("felt", "100")]), &[on(0, 60, 1.0)], secs(1.0));
    assert!(centroid(&felt[..FFT_N]) < ch * 0.7);
    let sp = mono(&v, &[cc(0, 67, 1.0), on(10, 60, 1.0)], secs(1.0));
    let csp = centroid(&sp[..FFT_N]);
    assert!(csp < ch * 0.9 && db(rms(&sp)) < lh - 1.5, "{csp} {ch}");
}

#[test]
fn piano_decays_in_two_stages() {
    let _c = shared_cores();
    let x = mono(&defaults(), &[on(0, 48, 0.8)], secs(8.0));
    let lvl = |a: f32, b: f32| db(rms(&x[secs(a)..secs(b)]));
    let early = lvl(0.1, 0.3) - lvl(0.9, 1.1);
    let late = lvl(4.0, 4.2) - lvl(4.8, 5.0);
    eprintln!("C3 drop: {early:.1} dB in the first 0.8 s, {late:.1} dB per 0.8 s later");
    assert!(early > 2.0 * late.max(0.1), "{early} {late}");
    assert!(lvl(6.0, 7.0) > -90.0, "a held note keeps ringing");
}

#[test]
fn pedals_hold_damp_and_select() {
    let _c = shared_cores();
    let v = defaults();
    let tail = |ev: &[(usize, NoteKind)]| {
        let x = mono(&v, ev, secs(2.5));
        db(rms(&x[secs(1.5)..secs(2.5)]))
    };
    let dry = tail(&[on(0, 60, 0.8), off(secs(0.3), 60)]);
    let held = tail(&[cc(0, 64, 1.0), on(10, 60, 0.8), off(secs(0.3), 60)]);
    let half = tail(&[cc(0, 64, 0.5), on(10, 60, 0.8), off(secs(0.3), 60)]);
    eprintln!("released {dry:.1}, half pedal {half:.1}, pedal {held:.1} dB");
    assert!(held > half + 6.0 && half > dry + 6.0, "{dry} {half} {held}");
    // Sostenuto holds the note held when it went down, not later ones.
    let ev = [
        on(0, 48, 0.8),
        cc(1000, 66, 1.0),
        on(2000, 64, 0.8),
        off(secs(0.3), 48),
        off(secs(0.3), 64),
    ];
    let x = mono(&v, &ev, secs(2.5));
    let p = power(&x[secs(1.0)..]);
    let c3 = band_db(&p, 130.8, 6.0);
    let e4 = band_db(&p, 329.6, 8.0);
    eprintln!("sostenuto: held C3 {c3:.1} dB, later E4 {e4:.1} dB");
    assert!(c3 > e4 + 20.0, "{c3} {e4}");
}

#[test]
fn the_pedal_wakes_sympathetic_strings() {
    let _c = shared_cores();
    let v = with(&[("resonance", "100")]);
    let staccato = |pedal: f32| {
        mono(
            &v,
            &[cc(0, 64, pedal), on(10, 67, 1.0), off(secs(0.05), 67)],
            secs(1.5),
        )
    };
    let a = staccato(0.0);
    let b = staccato(1.0);
    let off_res = db(rms(&a[secs(0.5)..]));
    let on_res = db(rms(&b[secs(0.5)..]));
    eprintln!("resonance without pedal {off_res:.1}, with {on_res:.1}");
    assert!(on_res > off_res + 6.0);
}

// ---------------------------------------------------------------- EPs

#[test]
fn electric_pianos_bark_when_hit_hard() {
    let _c = shared_cores();
    for name in ["Tine EP", "Reed EP"] {
        let v = with(&[("instrument", name), ("bark", "70")]);
        let h2 = |vel: f32| {
            let x = mono(&v, &[on(0, 57, vel)], secs(0.8));
            let p = power(&x[secs(0.02)..]);
            band_db(&p, 440.0, 10.0) - band_db(&p, 220.0, 10.0)
        };
        let (s, h) = (h2(0.2), h2(1.0));
        eprintln!("{name}: 2nd harmonic {s:.1} dB soft, {h:.1} dB hard");
        assert!(h > s + 6.0, "{name} {s} {h}");
    }
}

// ---------------------------------------------------------------- organ

fn organ(reg: &[u8; 9]) -> Vec<f32> {
    let mut v = inst("Organ");
    for d in 0..9 {
        v[DRAWBAR + d] = reg[d] as f32;
    }
    v
}

#[test]
fn drawbars_add_their_harmonics() {
    let _c = shared_cores();
    let x = mono(
        &organ(&[0, 0, 8, 0, 0, 0, 0, 0, 0]),
        &[on(0, 57, 1.0)],
        secs(1.0),
    );
    let p = power(&x[secs(0.2)..]);
    let f1 = band_db(&p, 220.0, 5.0);
    let f2 = band_db(&p, 440.0, 5.0);
    assert!(f1 > f2 + 25.0, "8' alone is almost a sine: {f1} {f2}");
    let x = mono(
        &organ(&[0, 0, 8, 8, 0, 0, 0, 0, 0]),
        &[on(0, 57, 1.0)],
        secs(1.0),
    );
    let p = power(&x[secs(0.2)..]);
    let g2 = band_db(&p, 440.0, 5.0);
    assert!((g2 - band_db(&p, 220.0, 5.0)).abs() < 3.0);
    // 16' and 5 1/3': the sub octave and the fifth above.
    let x = mono(
        &organ(&[8, 8, 0, 0, 0, 0, 0, 0, 0]),
        &[on(0, 57, 1.0)],
        secs(1.0),
    );
    let p = power(&x[secs(0.2)..]);
    assert!(band_db(&p, 110.0, 4.0) > band_db(&p, 220.0, 4.0) + 20.0);
    assert!(band_db(&p, 329.6, 4.0) > band_db(&p, 220.0, 4.0) + 20.0);
}

#[test]
fn percussion_triggers_once_per_legato_phrase() {
    let _c = shared_cores();
    let mut v = organ(&[0, 0, 8, 0, 0, 0, 0, 0, 0]);
    set(&mut v, "perc", "2nd");
    set(&mut v, "perc_fast", "1");
    // First note: percussion (440 Hz) loud at the start, gone later.
    let x = mono(&v, &[on(0, 57, 1.0)], secs(2.0));
    let early = band_db(&power(&x[secs(0.01)..secs(0.01) + FFT_N / 4]), 440.0, 8.0);
    let late = band_db(&power(&x[secs(1.2)..secs(1.2) + FFT_N / 4]), 440.0, 8.0);
    assert!(early > late + 15.0, "{early} {late}");
    // A second key while the first is held: no new percussion.
    let ev = [on(0, 45, 1.0), on(secs(1.0), 57, 1.0)];
    let y = mono(&v, &ev, secs(1.5));
    let second = band_db(&power(&y[secs(1.01)..secs(1.01) + FFT_N / 4]), 440.0, 8.0);
    assert!(second < early - 12.0, "{second} {early}");
}

#[test]
fn key_click_is_a_short_burst() {
    let _c = shared_cores();
    let mut v = organ(&[0, 0, 8, 0, 0, 0, 0, 0, 0]);
    set(&mut v, "leakage", "0");
    let hf = |v: &[f32]| {
        let x = mono(v, &[on(0, 57, 1.0)], secs(0.6));
        let p = power(&x);
        band_db(&p, 3200.0, 1200.0)
    };
    set(&mut v, "click", "100");
    let loud = hf(&v);
    set(&mut v, "click", "0");
    let none = hf(&v);
    eprintln!("click energy 2-4.4 kHz: {loud:.1} vs {none:.1} dB");
    assert!(loud > none + 12.0);
}

#[test]
fn rotary_spins_up_slowly_and_moves_the_sound() {
    let _c = shared_cores();
    let mut v = organ(&[0, 0, 8, 8, 8, 0, 0, 0, 0]);
    set(&mut v, "rotary", "Fast");
    let mut e = Engine::new(SR);
    // The horn takes about a second, the drum several.
    render_with(
        &mut e,
        &v,
        &[on(0, 69, 1.0)],
        secs(0.5),
        256,
        Transport::default(),
    );
    let (h, d) = (e.fx.horn_rate, e.fx.drum_rate);
    assert!(h > 1.5 && h < 6.0, "horn {h}");
    assert!(d < h, "drum {d}");
    render_with(&mut e, &v, &[], secs(8.0), 256, Transport::default());
    assert!((e.fx.horn_rate - 6.75).abs() < 0.3);
    // Fast: the level of each side moves at the horn speed.
    let (l, r) = render_with(&mut e, &v, &[], secs(2.0), 256, Transport::default());
    let env = |x: &[f32]| -> Vec<f32> { x.chunks(480).map(rms).collect() };
    let (el, er) = (env(&l), env(&r));
    let swing = |e: &[f32]| {
        let mx = e.iter().cloned().fold(0.0, f32::max);
        let mn = e.iter().cloned().fold(f32::MAX, f32::min);
        db(mx) - db(mn)
    };
    eprintln!("rotary swing L {:.1} dB R {:.1} dB", swing(&el), swing(&er));
    assert!(swing(&el) > 3.0 && swing(&er) > 3.0);
    let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
    assert!(db(rms(&side)) > db(rms(&l)) - 15.0, "the mics differ");
}

// ---------------------------------------------------------------- tape

#[test]
fn tape_runs_out_after_eight_seconds() {
    let _c = shared_cores();
    for name in ["Choir", "Strings", "Flute"] {
        let mut v = with(&[("instrument", name), ("tape_limit", "1")]);
        let x = mono(&v, &[on(0, 60, 0.9)], secs(9.5));
        let held = db(rms(&x[secs(6.0)..secs(7.0)]));
        let after = db(rms(&x[secs(8.6)..secs(9.5)]));
        assert!(held > -40.0 && after < -90.0, "{name} {held} {after}");
        set(&mut v, "tape_limit", "0");
        let x = mono(&v, &[on(0, 60, 0.9)], secs(9.5));
        assert!(db(rms(&x[secs(8.6)..secs(9.5)])) > held - 3.0);
    }
}

#[test]
fn tape_voices_differ_in_spectrum() {
    let _c = shared_cores();
    let mut cs = Vec::new();
    for name in ["Choir", "Strings", "Flute"] {
        let x = mono(&inst(name), &[on(0, 55, 0.8)], secs(2.0));
        let c = centroid(&x[secs(0.8)..]);
        eprintln!("{name}: centroid {c:.0} Hz");
        cs.push(c);
    }
    assert!(cs[2] < cs[0] && cs[0] < cs[1], "{cs:?}");
}

#[test]
fn age_darkens_and_wow_wobbles() {
    let _c = shared_cores();
    let base = with(&[("instrument", "Flute")]);
    let mut aged = base.clone();
    set(&mut aged, "tape_age", "100");
    let a = mono(
        &with(&[("instrument", "Strings")]),
        &[on(0, 60, 0.8)],
        secs(1.5),
    );
    let mut sa = with(&[("instrument", "Strings")]);
    set(&mut sa, "tape_age", "100");
    let b = mono(&sa, &[on(0, 60, 0.8)], secs(1.5));
    assert!(centroid(&b[secs(0.5)..]) < centroid(&a[secs(0.5)..]) * 0.8);
    // Wow: the pitch of a pure flute moves.
    let track = |v: &[f32]| {
        let x = mono(v, &[on(0, 69, 0.8)], secs(4.0));
        let mut fs = Vec::new();
        let mut t = secs(1.0);
        while t + FFT_N / 4 < x.len() {
            let p = power(&x[t..t + FFT_N / 4]);
            fs.push(peak_hz(&p, 400.0, 480.0));
            t += secs(0.25);
        }
        let mx = fs.iter().cloned().fold(0.0, f32::max);
        let mn = fs.iter().cloned().fold(f32::MAX, f32::min);
        1200.0 * (mx / mn).log2()
    };
    let mut wow = base.clone();
    set(&mut wow, "tape_wow", "100");
    let (still, moving) = (track(&base), track(&wow));
    eprintln!("flute pitch range: {still:.1} cents, with wow {moving:.1}");
    assert!(moving > still + 10.0);
    let _ = aged;
}

#[test]
fn tremolo_and_autopan_move_the_level() {
    let _c = shared_cores();
    let mut v = with(&[
        ("instrument", "Tine EP"),
        ("trem_depth", "100"),
        ("trem_rate", "4"),
    ]);
    let env = |x: &[f32]| -> Vec<f32> { x.chunks(240).map(rms).collect() };
    set(&mut v, "trem_mode", "Tremolo");
    let (l, r) = render(&v, &[on(0, 57, 0.7)], secs(1.5));
    let el = env(&l[secs(0.5)..]);
    let er = env(&r[secs(0.5)..]);
    let corr: f32 = el.iter().zip(&er).map(|(a, b)| a * b).sum::<f32>()
        / (el.iter().map(|a| a * a).sum::<f32>() * er.iter().map(|b| b * b).sum::<f32>()).sqrt();
    let mx = el.iter().cloned().fold(0.0, f32::max);
    let mn = el.iter().cloned().fold(f32::MAX, f32::min);
    assert!(db(mx) - db(mn) > 12.0 && corr > 0.95);
    set(&mut v, "trem_mode", "Autopan");
    let (l, r) = render(&v, &[on(0, 57, 0.7)], secs(1.5));
    let el = env(&l[secs(0.5)..]);
    let er = env(&r[secs(0.5)..]);
    // The balance swings from side to side.
    let bal: Vec<f32> = el.iter().zip(&er).map(|(a, b)| db(*a) - db(*b)).collect();
    let mx = bal.iter().cloned().fold(-100.0, f32::max);
    let mn = bal.iter().cloned().fold(100.0, f32::min);
    eprintln!("autopan balance {mn:.1} .. {mx:.1} dB");
    assert!(mx > 6.0 && mn < -6.0, "{mn} {mx}");
}

// ---------------------------------------------------------------- voices

#[test]
fn stealing_and_switching_do_not_click() {
    let _c = shared_cores();
    for name in ["Grand", "Tine EP", "Strings"] {
        let mk = |poly: &str| {
            let v = with(&[("instrument", name), ("polyphony", poly)]);
            let mut ev = Vec::new();
            for i in 0..24usize {
                ev.push(on(i * 2400, 40 + (i * 5 % 36) as u8, 0.5));
            }
            mono(&v, &ev, secs(1.5))
        };
        let many = max_d2(&mk("64"));
        let few = max_d2(&mk("8"));
        eprintln!("{name}: max step {few:.4} with 8 voices, {many:.4} with 64");
        assert!(few < many * 1.5 + 1e-3, "{name}");
    }
    // Switching the instrument while notes ring fades them.
    let a = with(&[("instrument", "Grand")]);
    let b = with(&[("instrument", "Organ")]);
    let mut e = Engine::new(SR);
    let (x, _) = render_with(
        &mut e,
        &a,
        &[on(0, 60, 0.8), on(0, 64, 0.8)],
        secs(0.5),
        256,
        Transport::default(),
    );
    let (y, _) = render_with(&mut e, &b, &[], secs(0.1), 256, Transport::default());
    let joined: Vec<f32> = x[secs(0.4)..].iter().chain(&y).cloned().collect();
    assert!(max_d2(&joined) < max_d2(&x[secs(0.3)..]) * 2.0 + 1e-4);
}

#[test]
fn all_notes_off_silences() {
    let _c = shared_cores();
    for i in 0..INSTRUMENTS.len() {
        let mut v = defaults();
        v[INSTRUMENT] = i as f32;
        let ev = [
            cc(0, 64, 1.0),
            on(0, 100, 1.0),
            on(0, 40, 1.0),
            (secs(0.5), NoteKind::AllOff { sound: true }),
        ];
        let x = mono(&v, &ev, secs(1.5));
        assert!(db(peak(&x[secs(1.2)..])) < -90.0, "{}", INSTRUMENTS[i]);
    }
}

// ---------------------------------------------------------------- presets

#[test]
fn presets_are_complete_and_unique() {
    let _c = shared_cores();
    let mut names = Vec::new();
    let mut cats: Vec<String> = Vec::new();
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
        assert!(text.contains("\ntags = "), "{} has tags", p.name);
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
    assert!((16..=32).contains(&FACTORY.len()), "{}", FACTORY.len());
    assert!(cats.len() >= 6, "{cats:?}");
}

/// A preset's level and colour: a phrase (chord, then a melody) in the
/// register it is made for.
fn print_of(values: &[f32]) -> (f32, f32, f32) {
    let mut ev = Vec::new();
    for (i, k) in [48u8, 55, 60, 63].iter().enumerate() {
        ev.push(on(i * 30, *k, 0.75));
        ev.push(off(secs(2.0), *k));
    }
    for (i, k) in [67u8, 65, 63, 62, 60, 58].iter().enumerate() {
        ev.push(on(secs(2.2 + i as f32 * 0.3), *k, 0.6 + 0.05 * i as f32));
        ev.push(off(secs(2.45 + i as f32 * 0.3), *k));
    }
    let (l, r) = render(values, &ev, secs(4.5));
    let both: Vec<f32> = l.iter().chain(&r).cloned().collect();
    let m: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
    // Level: the loudest second, as one hears a phrase.
    let lvl = m
        .chunks(secs(1.0))
        .map(|c| db(rms(c)))
        .fold(-200.0, f32::max);
    let s: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
    let pk = db(peak(&both));
    assert!(pk < -0.5, "peak {pk:.1} dBFS");
    (lvl, centroid(&m[secs(0.2)..]), db(rms(&s)) - db(rms(&both)))
}

#[test]
fn presets_are_level_matched_and_distinct() {
    let _c = shared_cores();
    let mut prints = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let (lvl, c, w) = print_of(&p.values);
        eprintln!(
            "{:26} level {lvl:6.1} dB  centroid {c:6.0} Hz  width {w:+5.1}",
            p.name
        );
        prints.push((p.name, lvl, c, w, p.values.clone()));
    }
    for (name, lvl, ..) in &prints {
        assert!(*lvl > -24.0 && *lvl < -16.0, "{name} level {lvl}");
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let (a, b) = (&prints[i], &prints[j]);
            let d = (a.2 / b.2).log2().abs() / 0.15
                + (a.3.max(-40.0) - b.3.max(-40.0)).abs() / 4.0
                + if a.4[INSTRUMENT] != b.4[INSTRUMENT] {
                    1.0
                } else {
                    0.0
                }
                + a.4
                    .iter()
                    .zip(&b.4)
                    .zip(PARAMS.iter())
                    .map(|((x, y), p)| ((x - y) / (p.max - p.min)).abs())
                    .sum::<f32>();
            assert!(d > 1.0, "{} and {} are too alike ({d:.2})", a.0, b.0);
        }
    }
}

// ---------------------------------------------------------------- editor

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(f32, f32, f32, f32, String)> = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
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
    let spec = editor_spec();
    let rect = spec
        .widgets
        .iter()
        .find_map(|w| match w {
            Widget::Display { rect, .. } => Some(*rect),
            _ => None,
        })
        .unwrap();
    let shared = niruaudio::shared::Shared::with_extras(&PARAMS, 0, crate::display::SLOTS);
    for i in 0..INSTRUMENTS.len() {
        shared.set(INSTRUMENT, i as f32);
        for (fx, fy) in [(0.2, 0.4), (0.8, 0.4), (0.5, 0.9)] {
            let h = crate::display::help(rect.x + rect.w * fx, rect.y + rect.h * fy, rect, &shared);
            assert!(h.is_some_and(|s| s.len() < 40), "{i} {fx} {fy}");
        }
    }
}

// ---------------------------------------------------------------- cost

pub(crate) fn thread_cpu_ns() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse().ok()
}

/// Percent of a core: `notes` held (or played and held), best of five.
fn cost_of(v: &[f32], keys: &[u8], len: f32) -> f64 {
    let mut e = Engine::new(SR);
    let ev: Vec<_> = keys.iter().map(|k| on(0, *k, 0.8)).collect();
    let mut evp = ev.clone();
    evp.insert(0, cc(0, 64, 1.0));
    render_with(&mut e, v, &evp, secs(0.5), 256, Transport::default());
    let mut best = f64::MAX;
    for _ in 0..5 {
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu_ns());
        render_with(&mut e, v, &[], secs(len), 256, Transport::default());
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
    let len = if RELEASE_BUILD { 2.0 } else { 0.2 };
    let chord: [u8; 4] = [48, 55, 60, 64];
    let big: Vec<u8> = (36..100).step_by(2).collect();
    let mut worst = 0.0f64;
    for i in 0..INSTRUMENTS.len() {
        let mut v = with(&[
            ("rotary", "Fast"),
            ("tape_age", "40"),
            ("tape_wow", "40"),
            ("drive", "30"),
            ("trem_mode", "Tremolo"),
        ]);
        v[INSTRUMENT] = i as f32;
        if i == ORGAN {
            for d in 0..9 {
                v[DRAWBAR + d] = 8.0;
            }
            v[PERC] = 1.0;
            v[VIBRATO] = 6.0;
        }
        let four = cost_of(&v, &chord, len);
        let mut vmax = v.clone();
        vmax[POLYPHONY] = 5.0;
        let full = cost_of(&vmax, &big, len);
        eprintln!(
            "NIRUKEYS {:8}: 4 notes {four:.2} %, 32 notes held {full:.2} % of a core at 48 kHz",
            INSTRUMENTS[i]
        );
        worst = worst.max(full);
        if RELEASE_BUILD {
            assert!(four < 3.0, "{} {four}", INSTRUMENTS[i]);
            assert!(full < 12.0, "{} {full}", INSTRUMENTS[i]);
        }
    }
    eprintln!("worst {worst:.2} %");
}

// ---------------------------------------------------------------- listening

/// `NIRUKEYS_WAV_DIR=/tmp/x cargo test -p nirukeys --release render_wavs
/// -- --ignored` writes every preset playing a short phrase.
#[test]
#[ignore]
fn render_wavs() {
    let Some(dir) = std::env::var_os("NIRUKEYS_WAV_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (i, text) in FACTORY.iter().enumerate() {
        let p = parse_preset(&PARAMS, text, true);
        let mut ev = Vec::new();
        for (j, k) in [36u8, 48, 55, 60, 63].iter().enumerate() {
            ev.push(on(j * 600, *k, 0.7));
            ev.push(off(secs(3.0), *k));
        }
        let mel = [67u8, 65, 63, 62, 63, 60, 58, 60];
        for (j, k) in mel.iter().enumerate() {
            let t = 3.4 + j as f32 * 0.4;
            ev.push(on(secs(t), *k, 0.45 + 0.07 * j as f32));
            ev.push(off(secs(t + 0.35), *k));
        }
        ev.push(on(secs(7.0), 43, 0.9));
        ev.push(on(secs(7.0), 50, 0.9));
        ev.push(off(secs(9.5), 43));
        ev.push(off(secs(9.5), 50));
        let (l, r) = render(&p.values, &ev, secs(12.0));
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
