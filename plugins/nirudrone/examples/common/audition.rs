//! Offline renders of the drone: the level phrase every factory preset is
//! levelled with (the same loudness method as NIRUPULSE's kits: BS.1770
//! integrated loudness), and measuring. Used by `examples/presets.rs`,
//! `examples/listen.rs` and the preset tests.
#![allow(dead_code)]
use niruaudio::engines::drone::engine::Engine;
use niruaudio::engines::drone::params::*;
use niruaudio::plugin::{Note, NoteKind, Transport};

pub const SR: f32 = 48000.0;
/// The level phrase: F2 C3 F3 held for 45 s, measured over the last 30.
pub const HOLD_S: f32 = 45.0;
pub const FROM_S: f32 = 15.0;
pub const CHORD: [u8; 3] = [41, 48, 53];
/// Where the factory presets sit (integrated, the level phrase, the Arc
/// off: the Arc shapes the piece around this).
pub const TARGET_LUFS: f32 = -18.0;

pub fn note(offset: u32, kind: NoteKind) -> Note {
    Note {
        offset,
        kind,
        channel: 0,
    }
}

/// Render `secs` of `values` with notes at (seconds, kind), in blocks of
/// 512, the host stopped (the Arc runs from the first note).
pub fn render(values: &[f32], events: &[(f32, NoteKind)], secs: f32) -> (Vec<f32>, Vec<f32>) {
    render_t(values, events, secs, None)
}

/// As `render`, the host playing at `bpm` from the song's start when
/// given.
pub fn render_t(
    values: &[f32],
    events: &[(f32, NoteKind)],
    secs: f32,
    bpm: Option<f64>,
) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(SR);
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
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    let mut notes = Vec::new();
    while done < n {
        let m = 512.min(n - done);
        notes.clear();
        while k < ev.len() && ev[k].0 < done + m {
            notes.push(note((ev[k].0.max(done) - done) as u32, ev[k].1));
            k += 1;
        }
        let t = match bpm {
            Some(b) => Transport {
                playing: true,
                tempo: b,
                beats: Some(done as f64 / SR as f64 * b / 60.0),
                ..Default::default()
            },
            None => Transport::default(),
        };
        e.process(values, &t, &notes, &mut l[..m], &mut r[..m]);
        ol.extend_from_slice(&l[..m]);
        or.extend_from_slice(&r[..m]);
        done += m;
    }
    (ol, or)
}

pub fn chord_on(keys: &[u8]) -> Vec<(f32, NoteKind)> {
    keys.iter()
        .map(|&key| (0.0, NoteKind::On { key, velocity: 0.8 }))
        .collect()
}

/// The level phrase with the Arc off.
pub fn level_render(values: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut v = values.to_vec();
    v[ARC] = 0.0;
    let (l, r) = render(&v, &chord_on(&CHORD), HOLD_S);
    let from = (FROM_S * SR) as usize;
    (l[from..].to_vec(), r[from..].to_vec())
}

pub fn lufs(l: &[f32], r: &[f32]) -> f32 {
    nirumasterlab_core::offline::integrated(l, r, SR as u32)
}

pub fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().chain(r).fold(0.0f32, |m, v| m.max(v.abs()))
}

/// The share of the energy above `hi` and below `lo` (one-pole splits).
pub fn bands(x: &[f32], lo: f32, hi: f32) -> (f32, f32) {
    let c_hi = 1.0 - (-std::f32::consts::TAU * hi / SR).exp();
    let c_lo = 1.0 - (-std::f32::consts::TAU * lo / SR).exp();
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let (mut eh, mut el, mut et) = (0.0f64, 0.0f64, 0.0f64);
    for &s in x {
        a += (s - a) * c_hi;
        b += (s - b) * c_lo;
        let h = s - a;
        eh += (h * h) as f64;
        el += (b * b) as f64;
        et += (s * s) as f64;
    }
    ((eh / et.max(1e-20)) as f32, (el / et.max(1e-20)) as f32)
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
