//! The phrase every factory preset is levelled with, and an offline
//! render of the instrument (used by `examples/presets.rs`,
//! `examples/render.rs` and the preset tests). The parent module names
//! the crate `four_t`.
#![allow(dead_code)]
use super::four_t::engine::{scope, Four};
use super::four_t::loader::Hand;
use super::four_t::params::*;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

pub const SR: f32 = 48000.0;
/// The level phrase: 8 s, the notes let go at 6 s.
pub const SECS: f32 = 8.0;
/// Where the factory presets sit (integrated, the level phrase).
pub const TARGET_LUFS: f32 = -18.0;

/// A note at `at` seconds.
#[derive(Clone, Copy, Debug)]
pub struct Ev {
    pub at: f32,
    pub key: u8,
    pub vel: f32,
    pub on: bool,
    pub ch: u8,
}

pub fn ev(at: f32, key: u8, vel: f32, on: bool, ch: u8) -> Ev {
    Ev {
        at,
        key,
        vel,
        on,
        ch,
    }
}

/// A held A minor chord over a low A, and a slow melody above it. With
/// `per_channel` the phrase goes out on MIDI channels 1 to 4 at once.
pub fn level_phrase(per_channel: bool) -> Vec<Ev> {
    let mut v = Vec::new();
    let chs: &[u8] = if per_channel { &[0, 1, 2, 3] } else { &[0] };
    for &ch in chs {
        for k in [33u8, 45, 52, 60] {
            v.push(ev(0.0, k, 0.8, true, ch));
            v.push(ev(6.0, k, 0.0, false, ch));
        }
        for (a, b, k) in [
            (0.5, 2.0, 64u8),
            (2.0, 3.5, 62),
            (3.5, 5.0, 67),
            (5.0, 6.0, 64),
        ] {
            v.push(ev(a, k, 0.75, true, ch));
            v.push(ev(b, k, 0.0, false, ch));
        }
    }
    v
}

pub fn shared_with(values: &[f32], data: Option<&str>) -> Arc<Shared> {
    let mut s = Shared::with_extras(&PARAMS, STR_COUNT, scope::END);
    s.init_data(DATA_LEN);
    let s = Arc::new(s);
    s.apply(values, "audition", false);
    if let Some(d) = data {
        s.set_data_hex(d);
    }
    s
}

/// The instrument with these values (and snapshots), ready to render.
pub fn instance(values: &[f32], data: Option<&str>) -> (Four, Arc<Shared>, Arc<Hand>) {
    let s = shared_with(values, data);
    let h = Arc::new(Hand::new());
    (Four::new(SR, s.clone(), h.clone()), s, h)
}

/// Render `secs` with the notes at their times; `hook(t, shared)` runs at
/// the start of every block (to turn knobs, recall snapshots, bounce).
pub fn render_with(
    f: &mut Four,
    s: &Shared,
    secs: f32,
    evs: &[Ev],
    playing: bool,
    mut hook: impl FnMut(f64, &Shared),
) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * SR) as usize;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut evs: Vec<Ev> = evs.to_vec();
    evs.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut next = 0;
    let mut done = 0;
    let mut notes = Vec::with_capacity(64);
    while done < n {
        let b = 256.min(n - done);
        hook(done as f64 / SR as f64, s);
        notes.clear();
        while next < evs.len() && ((evs[next].at * SR) as usize) < done + b {
            let e = evs[next];
            let off = ((e.at * SR) as usize).saturating_sub(done) as u32;
            notes.push(Note {
                offset: off,
                kind: if e.on {
                    NoteKind::On {
                        key: e.key,
                        velocity: e.vel,
                    }
                } else {
                    NoteKind::Off {
                        key: e.key,
                        velocity: 0.0,
                    }
                },
                channel: e.ch,
            });
            next += 1;
        }
        let vals = s.snapshot();
        let bpm = vals[TEMPO] as f64;
        let tr = Transport {
            offline: true,
            playing,
            tempo: bpm,
            beats: playing.then_some(done as f64 / SR as f64 * bpm / 60.0),
            tsig: Some((4, 4)),
            bar_start: None,
        };
        f.process(
            &vals,
            &tr,
            &notes,
            &mut l[done..done + b],
            &mut r[done..done + b],
            &mut [],
        );
        done += b;
    }
    (l, r)
}

/// The level phrase through a preset: master left and right.
pub fn level_render(values: &[f32], data: Option<&str>) -> (Vec<f32>, Vec<f32>) {
    let (mut f, s, _h) = instance(values, data);
    let per_channel = values[MIDI_MODE] >= 0.5;
    render_with(
        &mut f,
        &s,
        SECS,
        &level_phrase(per_channel),
        false,
        |_, _| {},
    )
}

pub fn lufs(l: &[f32], r: &[f32]) -> f32 {
    nirumasterlab_core::offline::integrated(l, r, SR as u32)
}

pub fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().chain(r).fold(0.0f32, |m, x| m.max(x.abs()))
}
