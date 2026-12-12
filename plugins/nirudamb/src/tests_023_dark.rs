//! 0.23: Darkness swept up from 0 does not click (the gate's automation
//! check found the low-pass and shelf starting from rest).
use super::*;
use crate::register::Defaults;
use crate::tests::{defaults, instance};
use niruaudio::plugin::{Note, NoteKind, Transport};

fn d2(x: &[f32]) -> (f32, usize) {
    let mut m = (0.0f32, 0usize);
    for i in 2..x.len() {
        let v = (x[i] - 2.0 * x[i - 1] + x[i - 2]).abs();
        if v > m.0 {
            m = (v, i);
        }
    }
    m
}

fn run(d: Defaults, sweep: Option<f32>, blk: usize) -> (Vec<f32>, Vec<f32>) {
    let sr = 48000.0;
    let mut p = instance(sr);
    d.to_scope(&p.shared.scope);
    let mut v = defaults();
    let n = (sr * 2.0) as usize;
    let (a, b) = ((sr * 0.5) as usize, (sr * 1.75) as usize);
    let half = (b - a) / 2;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let lo = PARAMS[DARKNESS].min;
    let hi = PARAMS[DARKNESS].max;
    v[DARKNESS] = sweep.map(|x| lo + (hi - lo) * x).unwrap_or(lo);
    while pos < n {
        let end = (pos + blk).min(n);
        let mut notes = Vec::new();
        if pos == 0 {
            for k in [48u8, 55, 60] {
                notes.push(Note {
                    offset: 0,
                    kind: NoteKind::On {
                        key: k,
                        velocity: 0.8,
                    },
                    channel: 0,
                });
            }
        }
        if sweep.is_none() && pos >= a && pos < b {
            let t = pos;
            let x = if t < a + half {
                (t - a) as f32 / half as f32
            } else {
                1.0 - (t - a - half) as f32 / half as f32
            };
            v[DARKNESS] = lo + (hi - lo) * x;
        }
        p.damb.process(
            &v,
            &Transport::default(),
            &notes,
            &mut l[pos..end],
            &mut r[pos..end],
            &mut [],
        );
        pos = end;
    }
    (l, r)
}

#[test]
fn darkness_swept_from_zero_does_not_click() {
    let _alone = crate::tests::alone();
    let sr = 48000.0;
    let (a, b) = ((sr * 0.5) as usize, (sr * 1.75) as usize);
    for (name, d) in [
        ("neutral", Defaults::NEUTRAL),
        ("builtin", Defaults::BUILTIN),
    ] {
        let mut reference = 0.0f32;
        for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let (l, r) = run(d, Some(x), 32);
            reference = reference.max(d2(&l[a..b]).0).max(d2(&r[a..b]).0);
        }
        let (l, r) = run(d, None, 32);
        let (dl, il) = d2(&l[a..b]);
        let (dr, ir) = d2(&r[a..b]);
        let (s, at) = if dl >= dr { (dl, il) } else { (dr, ir) };
        let ratio = 20.0 * (s / reference).log10();
        assert!(
            ratio < 6.0,
            "{name}: Darkness sweep {ratio:.1} dB over its settings"
        );
        eprintln!(
            "{name}: ref {:.2e} swept {:.2e} ratio {:.1} dB at sample {} ({:.3} s)",
            reference,
            s,
            20.0 * (s / reference).log10(),
            at,
            (a + at) as f32 / sr
        );
    }
}
