//! Offline renders of NIRUSVARTSYNTH: the level phrase every factory
//! preset is levelled with (BS.1770 integrated loudness, as the suite's
//! other instruments), the bed and the melody apart (for the masking
//! measure) and the spectral measures. Used by `examples/presets.rs`,
//! `examples/listen.rs`, `examples/measure.rs` and the tests.
#![allow(dead_code)]
use niruaudio::plugin::{Note, NoteKind, Transport};
use nirusvartsynth::engine::Engine;
use nirusvartsynth::params::*;

pub const SR: f32 = 48000.0;
/// The level phrase: a bed of D2 and A2 held below the split and a slow
/// melody in D Phrygian above it, 40 s, measured from 10 s.
pub const SECS: f32 = 40.0;
pub const FROM_S: f32 = 10.0;
pub const BED: [u8; 2] = [38, 45];
pub const MELODY: [u8; 8] = [62, 65, 63, 62, 69, 67, 65, 63];
/// Where the factory presets sit (integrated, the level phrase).
pub const TARGET_LUFS: f32 = -18.0;

pub fn note(offset: u32, kind: NoteKind) -> Note {
    Note {
        offset,
        kind,
        channel: 0,
    }
}

pub fn on(key: u8, velocity: f32) -> NoteKind {
    NoteKind::On { key, velocity }
}

pub fn off(key: u8) -> NoteKind {
    NoteKind::Off { key, velocity: 0.0 }
}

/// The bed held for the whole phrase.
pub fn bed_events() -> Vec<(f32, NoteKind)> {
    BED.iter().map(|&k| (0.0, on(k, 0.75))).collect()
}

/// The melody: one note every 2.5 s, held 1.8 s, from 1 s on.
pub fn melody_events(secs: f32) -> Vec<(f32, NoteKind)> {
    let mut v = Vec::new();
    let mut t = 1.0;
    let mut i = 0;
    while t + 2.0 < secs {
        let k = MELODY[i % MELODY.len()];
        let vel = 0.6 + 0.3 * ((i * 7) % 5) as f32 / 4.0;
        v.push((t, on(k, vel)));
        v.push((t + 1.8, off(k)));
        t += 2.5;
        i += 1;
    }
    v
}

pub fn phrase_events() -> Vec<(f32, NoteKind)> {
    let mut v = bed_events();
    v.extend(melody_events(SECS));
    v
}

/// Render `secs` of `values` with notes at (seconds, kind) in blocks of
/// `block`.
pub fn render_b(
    values: &[f32],
    events: &[(f32, NoteKind)],
    secs: f32,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    render_s(values, events, secs, block, 31)
}

/// As `render_b`, only the parts in `stems` reaching the output
/// (`Engine::stems`).
pub fn render_s(
    values: &[f32],
    events: &[(f32, NoteKind)],
    secs: f32,
    block: usize,
    stems: u8,
) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(SR);
    e.stems = stems;
    let n = (secs * SR) as usize;
    let mut ev: Vec<(usize, NoteKind)> = events
        .iter()
        .map(|(t, k)| ((t * SR) as usize, *k))
        .collect();
    ev.sort_by_key(|x| x.0);
    let mut ol = Vec::with_capacity(n);
    let mut or = Vec::with_capacity(n);
    let mut done = 0;
    let mut k = 0;
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut notes = Vec::new();
    let t = Transport::default();
    while done < n {
        let m = block.min(n - done);
        notes.clear();
        while k < ev.len() && ev[k].0 < done + m {
            notes.push(note((ev[k].0.max(done) - done) as u32, ev[k].1));
            k += 1;
        }
        e.process(values, &t, &notes, &mut l[..m], &mut r[..m]);
        e.take_sets(|_, _| {});
        ol.extend_from_slice(&l[..m]);
        or.extend_from_slice(&r[..m]);
        done += m;
    }
    (ol, or)
}

pub fn render(values: &[f32], events: &[(f32, NoteKind)], secs: f32) -> (Vec<f32>, Vec<f32>) {
    render_b(values, events, secs, 512)
}

pub fn tail(x: &[f32]) -> Vec<f32> {
    let from = (FROM_S * SR) as usize;
    x[from.min(x.len())..].to_vec()
}

/// The level phrase, the measured part.
pub fn level_render(values: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (l, r) = render(values, &phrase_events(), SECS);
    (tail(&l), tail(&r))
}

pub fn lufs(l: &[f32], r: &[f32]) -> f32 {
    nirumasterlab_core::offline::integrated(l, r, SR as u32)
}

pub fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().chain(r).fold(0.0f32, |m, v| m.max(v.abs()))
}

pub fn mono(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

/// In-place radix-2 FFT (re, im), n a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f32).cos(), (ang * k as f32).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// The averaged power spectrum (Hann frames of 8192, hop 4096).
pub fn spectrum(x: &[f32]) -> Vec<f32> {
    spectrum_where(x, |_| true)
}

/// As `spectrum`, only the frames starting at a sample `keep` accepts.
pub fn spectrum_where(x: &[f32], keep: impl Fn(usize) -> bool) -> Vec<f32> {
    const N: usize = 8192;
    let mut acc = vec![0.0f32; N / 2];
    let mut re = vec![0.0f32; N];
    let mut im = vec![0.0f32; N];
    let mut s = 0;
    while s + N <= x.len() {
        if !keep(s) {
            s += N / 2;
            continue;
        }
        for i in 0..N {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos();
            re[i] = x[s + i] * w;
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        for k in 0..N / 2 {
            acc[k] += re[k] * re[k] + im[k] * im[k];
        }
        s += N / 2;
    }
    acc
}

pub fn bin_hz(k: usize) -> f32 {
    k as f32 * SR / 8192.0
}

/// The spectral centroid in Hz (power-weighted, 20 Hz to 16 kHz).
pub fn centroid(x: &[f32]) -> f32 {
    let p = spectrum(x);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (k, v) in p.iter().enumerate() {
        let f = bin_hz(k);
        if (20.0..16000.0).contains(&f) {
            a += (f * v) as f64;
            b += *v as f64;
        }
    }
    (a / b.max(1e-30)) as f32
}

/// The share of the power below `hz`.
pub fn share_below(x: &[f32], hz: f32) -> f32 {
    let p = spectrum(x);
    let total: f64 = p.iter().map(|v| *v as f64).sum();
    let low: f64 = p
        .iter()
        .enumerate()
        .filter(|(k, _)| bin_hz(*k) < hz)
        .map(|(_, v)| *v as f64)
        .sum();
    (low / total.max(1e-30)) as f32
}

/// Power in a sixth of an octave around each of `hz`, summed.
pub fn band_power(p: &[f32], hz: &[f32]) -> f64 {
    let mut s = 0.0f64;
    for &f in hz {
        let lo = f * 2f32.powf(-1.0 / 12.0);
        let hi = f * 2f32.powf(1.0 / 12.0);
        for (k, v) in p.iter().enumerate() {
            let b = bin_hz(k);
            if b >= lo && b <= hi {
                s += *v as f64;
            }
        }
    }
    s
}

pub fn midi_hz(k: f32) -> f32 {
    440.0 * ((k - 69.0) / 12.0).exp2()
}

/// How far the melody stands above everything else where it sounds: dB
/// of the dry melody over the rest of the same mix (the bed, the
/// sympathetic strings, the phantom, the carved shadow, the ghost and the
/// ducked returns) in bands around the melody's fundamentals and second
/// harmonics. Both are stems of one performance (`Engine::stems`).
pub fn masking_margin(values: &[f32]) -> f32 {
    let ev = phrase_events();
    let (ml, mr) = render_s(values, &ev, SECS, 512, 2);
    let (rl, rr) = render_s(values, &ev, SECS, 512, 31 & !2);
    // Only while a melody note sounds (from its start to just after its
    // end).
    let held = |s: usize| {
        let t = s as f32 / SR;
        let p = (t - 1.0).rem_euclid(2.5);
        t >= FROM_S && p + 8192.0 / SR < 2.1
    };
    let pb = spectrum_where(&mono(&rl, &rr), held);
    let pm = spectrum_where(&mono(&ml, &mr), held);
    let oct = OCTS[(values[WRAITH_OCTAVE] as usize).min(3)];
    let mut hz = Vec::new();
    let mut seen = [false; 128];
    for k in MELODY {
        if !seen[k as usize] {
            seen[k as usize] = true;
            let f = midi_hz(k as f32 + oct);
            hz.push(f);
            hz.push(2.0 * f);
        }
    }
    let m = band_power(&pm, &hz);
    let b = band_power(&pb, &hz);
    10.0 * (m / b.max(1e-30)).log10() as f32
}

/// Each stem's power in the melody's bands relative to the dry melody
/// (dB): bed, ghost, shadow, returns.
pub fn stem_report(values: &[f32]) -> [f32; 4] {
    let ev = phrase_events();
    let hz = melody_bands(values);
    let held = |s: usize| {
        let t = s as f32 / SR;
        let p = (t - 1.0).rem_euclid(2.5);
        t >= FROM_S && p + 8192.0 / SR < 2.1
    };
    let band = |m: u8| {
        let (l, r) = render_s(values, &ev, SECS, 512, m);
        band_power(&spectrum_where(&mono(&l, &r), held), &hz)
    };
    let w = band(2);
    let mut out = [0.0; 4];
    for (k, m) in [1u8, 4, 8, 16].iter().enumerate() {
        out[k] = 10.0 * (band(*m) / w.max(1e-30)).log10() as f32;
    }
    out
}

pub fn melody_bands(values: &[f32]) -> Vec<f32> {
    let oct = OCTS[(values[WRAITH_OCTAVE] as usize).min(3)];
    let mut hz = Vec::new();
    let mut seen = [false; 128];
    for k in MELODY {
        if !seen[k as usize] {
            seen[k as usize] = true;
            let f = midi_hz(k as f32 + oct);
            hz.push(f);
            hz.push(2.0 * f);
        }
    }
    hz
}

const OCTS: [f32; 4] = [-24.0, -12.0, 0.0, 12.0];

pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// A 16-bit stereo WAV.
pub fn wav(l: &[f32], r: &[f32]) -> Vec<u8> {
    let mut data = Vec::with_capacity(l.len() * 4);
    for (a, b) in l.iter().zip(r) {
        for x in [a, b] {
            let v = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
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
    w.extend_from_slice(&(SR as u32).to_le_bytes());
    w.extend_from_slice(&(SR as u32 * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    w
}
