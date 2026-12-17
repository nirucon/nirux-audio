//! Offline renders of the instrument: the level phrase every factory kit
//! is levelled with, and measuring (used by `examples/presets.rs`,
//! `examples/models.rs` and the preset tests). The parent module names
//! the crate `pulse`.
#![allow(dead_code)]
use super::pulse::engine::{scope, Engine};
use super::pulse::loader::Hand;
use super::pulse::params::*;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

pub const SR: f32 = 48000.0;
/// The level phrase: 10 s at 60 BPM, the last hit at 6 s.
pub const SECS: f32 = 10.0;
/// Where the factory kits sit (integrated, the level phrase).
pub const TARGET_LUFS: f32 = -20.0;

/// A hit at `at` seconds on pad `pad` (`len` seconds held).
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub at: f32,
    pub pad: usize,
    pub vel: f32,
    pub len: f32,
}

pub fn hit(at: f32, pad: usize, vel: f32) -> Hit {
    Hit {
        at,
        pad,
        vel,
        len: 0.2,
    }
}

/// The level phrase at 60 BPM: pad 1 on the beats, pad 2 between them,
/// and every other pad that sounds once, spread over the bar.
pub fn level_phrase(values: &[f32]) -> Vec<Hit> {
    let used: Vec<usize> = (0..PADS)
        .filter(|&p| values[pp(p, P_SOURCE)] as usize != SRC_EMPTY)
        .collect();
    let mut v = Vec::new();
    for (k, &p) in used.iter().enumerate() {
        match k {
            0 => {
                for b in [0.0, 2.0, 4.0, 6.0] {
                    v.push(hit(b, p, 0.9));
                }
            }
            1 => {
                for b in [1.0, 3.0, 5.0] {
                    v.push(hit(b, p, 0.7));
                }
            }
            _ => v.push(hit(0.5 + (k - 2) as f32 * 0.9, p, 0.8)),
        }
    }
    v
}

pub fn shared_with(values: &[f32]) -> Arc<Shared> {
    let mut s = Shared::with_extras(&PARAMS, STRING_KEYS.len(), scope::END);
    s.init_data(DATA_LEN);
    let s = Arc::new(s);
    s.apply(values, "audition", false);
    s
}

pub fn instance(values: &[f32]) -> (Engine, Arc<Shared>) {
    let s = shared_with(values);
    let h = Arc::new(Hand::new());
    (Engine::new(SR, s.clone(), h), s)
}

/// Render `secs` with the hits (keys from the kit's note map), in blocks
/// of 512 with the host at `bpm`.
pub fn render(values: &[f32], hits: &[Hit], secs: f32, bpm: f64) -> (Vec<f32>, Vec<f32>) {
    let (mut e, _s) = instance(values);
    render_with(&mut e, values, hits, secs, bpm)
}

pub fn render_with(
    e: &mut Engine,
    values: &[f32],
    hits: &[Hit],
    secs: f32,
    bpm: f64,
) -> (Vec<f32>, Vec<f32>) {
    let map = values[NOTE_MAP] as usize;
    let mut evs: Vec<(usize, Note)> = Vec::new();
    for h in hits {
        let key = pad_key(values, map, h.pad);
        let at = (h.at * SR) as usize;
        evs.push((
            at,
            Note {
                offset: 0,
                kind: NoteKind::On {
                    key,
                    velocity: h.vel,
                },
                channel: 0,
            },
        ));
        evs.push((
            at + (h.len * SR) as usize,
            Note {
                offset: 0,
                kind: NoteKind::Off { key, velocity: 0.0 },
                channel: 0,
            },
        ));
    }
    evs.sort_by_key(|x| x.0);
    let n = (secs * SR) as usize;
    let mut ol = Vec::with_capacity(n);
    let mut or = Vec::with_capacity(n);
    let block = 512;
    let mut done = 0;
    let mut k = 0;
    while done < n {
        let m = block.min(n - done);
        let mut notes = Vec::new();
        while k < evs.len() && evs[k].0 < done + m {
            let mut nt = evs[k].1;
            nt.offset = (evs[k].0.max(done) - done) as u32;
            notes.push(nt);
            k += 1;
        }
        let t = Transport {
            playing: true,
            tempo: bpm,
            beats: Some(done as f64 / SR as f64 * bpm / 60.0),
            ..Default::default()
        };
        let mut l = vec![0.0f32; m];
        let mut r = vec![0.0f32; m];
        e.process(values, &t, &notes, &mut l, &mut r, &mut []);
        ol.extend_from_slice(&l);
        or.extend_from_slice(&r);
        done += m;
    }
    (ol, or)
}

pub fn level_render(values: &[f32]) -> (Vec<f32>, Vec<f32>) {
    render(values, &level_phrase(values), SECS, 60.0)
}

pub fn lufs(l: &[f32], r: &[f32]) -> f32 {
    nirumasterlab_core::offline::integrated(l, r, SR as u32)
}

pub fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().chain(r).fold(0.0f32, |m, v| m.max(v.abs()))
}

/// The share of the energy above `hz` and below `lo` (one-pole splits,
/// rough but steady).
pub fn bands(x: &[f32], lo: f32, hz: f32) -> (f32, f32) {
    let c_hi = 1.0 - (-std::f32::consts::TAU * hz / SR).exp();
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
