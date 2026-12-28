//! 1.10.0 warp on synthetic drums, bass and guitar played off the grid:
//! where the hits land, and that no edit can be heard (no jump, no click,
//! no level dip, no attack twice, the length kept, the phase between the
//! tracks of a multitrack recording kept, the same result every time).
// The generators and measures index several buffers at once.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::groove::Quant;
use crate::model::Time;
use crate::tempo::TempoMap;

const RATE: u32 = 48_000;
/// 120 BPM: an 8th is 12000 frames, a 16th 6000.
const E8: usize = 12_000;
const TAU: f32 = std::f32::consts::TAU;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0
    }
}

fn add(x: &mut [f32], at: usize, s: &[f32]) {
    for (k, v) in s.iter().enumerate() {
        if let Some(o) = x.get_mut(at + k) {
            *o += v;
        }
    }
}

/// A kick: a falling sine with a click.
fn kick(len: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed);
    let mut ph = 0.0f32;
    (0..len)
        .map(|k| {
            let t = k as f32 / RATE as f32;
            let f = 50.0 + 110.0 * (-t * 30.0).exp();
            ph += TAU * f / RATE as f32;
            let click = (-t * 900.0).exp() * r.next() * 0.4;
            amp * ((-t * 9.0).exp() * ph.sin() + click)
        })
        .collect()
}

/// A snare: a 190 Hz body and noise.
fn snare(len: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed);
    (0..len)
        .map(|k| {
            let t = k as f32 / RATE as f32;
            amp * ((-t * 25.0).exp() * (TAU * 190.0 * t).sin() * 0.6
                + (-t * 16.0).exp() * r.next() * 0.5)
        })
        .collect()
}

/// A closed hat: bright noise, short.
fn hat(len: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed);
    let mut last = 0.0;
    (0..len)
        .map(|k| {
            let t = k as f32 / RATE as f32;
            let n = r.next();
            let h = n - last;
            last = n;
            amp * (-t * 45.0).exp() * h * 0.5
        })
        .collect()
}

/// Offsets from the grid (frames): -15..+14 ms.
const OFFS: [i64; 12] = [
    480, -600, 300, -720, 672, -240, 120, -432, 576, -96, 360, -528,
];

/// A drum groove on the 8ths, every hit off by `OFFS`: (kick-in,
/// kick-out, overhead), the true attacks (where each hit is loudest: the
/// kick in its close mic, the snare in the overhead), the grid lines.
fn drums(bars: usize) -> (Vec<Vec<f32>>, Vec<usize>, Vec<usize>) {
    let hits = bars * 8;
    let n = (hits + 2) * E8;
    let mut kin = vec![0.0f32; n];
    let mut kout = vec![0.0f32; n];
    let mut oh = vec![0.0f32; n];
    let mut at = Vec::new();
    let mut lines = Vec::new();
    for k in 0..hits {
        let line = (k + 1) * E8;
        let a = (line as i64 + OFFS[k % OFFS.len()]) as usize;
        lines.push(line);
        at.push(if k % 4 == 2 { a + 60 } else { a });
        let seed = k as u32 * 7 + 3;
        let hh = hat(E8, 0.25, seed + 1);
        if k % 4 == 2 {
            let s = snare(2 * E8, 0.7, seed);
            add(
                &mut oh,
                a + 60,
                &s.iter().map(|v| v * 0.5).collect::<Vec<_>>(),
            );
            add(&mut kin, a, &s.iter().map(|v| v * 0.08).collect::<Vec<_>>());
            add(
                &mut kout,
                a + 30,
                &s.iter().map(|v| v * 0.05).collect::<Vec<_>>(),
            );
        } else {
            let kk = kick(2 * E8, 0.8, seed);
            add(&mut kin, a, &kk);
            // The outside mic: later, darker.
            let mut lp = 0.0f32;
            let dark: Vec<f32> = kk
                .iter()
                .map(|v| {
                    lp += 0.25 * (v - lp);
                    lp * 0.9
                })
                .collect();
            add(&mut kout, a + 37, &dark);
            add(
                &mut oh,
                a + 60,
                &kk.iter().map(|v| v * 0.3).collect::<Vec<_>>(),
            );
        }
        add(&mut oh, a + 60, &hh);
    }
    (vec![kin, kout, oh], at, lines)
}

/// Harmonics of `f` (saw-like, 1/k), continuous phase across notes.
struct Osc {
    ph: f64,
}
impl Osc {
    fn step(&mut self, f: f64, harm: usize) -> f32 {
        self.ph = (self.ph + f / RATE as f64).fract();
        let mut s = 0.0f64;
        for k in 1..=harm {
            s += (std::f64::consts::TAU * self.ph * k as f64).sin() / k as f64;
        }
        (s * 0.5) as f32
    }
}

/// A bass line on the 8ths (low E and F# included), every note off by
/// `OFFS`; `legato`: one held sound changing pitch, no new pluck.
fn bass(notes: usize, legato: bool) -> (Vec<f32>, Vec<usize>, Vec<usize>) {
    let freqs = [41.2, 46.25, 55.0, 41.2, 61.74, 46.25, 73.4, 55.0];
    let n = (notes + 2) * E8;
    let mut at = Vec::new();
    let mut lines = Vec::new();
    for k in 0..notes {
        let line = (k + 1) * E8;
        lines.push(line);
        at.push((line as i64 + OFFS[k % OFFS.len()]) as usize);
    }
    let mut x = vec![0.0f32; n];
    let mut osc = Osc { ph: 0.0 };
    let mut r = Rng(9);
    for (k, a) in at.iter().enumerate() {
        let end = at.get(k + 1).copied().unwrap_or(n - E8);
        let f = freqs[k % freqs.len()];
        for i in *a..end {
            let t = (i - a) as f32 / RATE as f32;
            let env = if legato {
                0.8 + 0.1 * (-t * 20.0).exp()
            } else {
                (t * 500.0).min(1.0) * (0.35 + 0.65 * (-t * 3.0).exp())
            };
            let pick = if legato || t > 0.004 {
                0.0
            } else {
                r.next() * 0.3 * (1.0 - t / 0.004)
            };
            x[i] = 0.6 * env * osc.step(f, 10) + pick;
        }
    }
    (x, at, lines)
}

/// Distorted guitar on the 8ths: power chords ringing (or palm muted),
/// every one off by `OFFS`.
fn guitar(notes: usize, palm: bool) -> (Vec<f32>, Vec<usize>, Vec<usize>) {
    let roots = [82.41, 82.41, 98.0, 110.0, 82.41, 73.42, 82.41, 123.47];
    let n = (notes + 2) * E8;
    let mut at = Vec::new();
    let mut lines = Vec::new();
    for k in 0..notes {
        let line = (k + 1) * E8;
        lines.push(line);
        at.push((line as i64 + OFFS[k % OFFS.len()]) as usize);
    }
    let mut x = vec![0.0f32; n];
    let mut o1 = Osc { ph: 0.0 };
    let mut o2 = Osc { ph: 0.3 };
    let mut o3 = Osc { ph: 0.6 };
    let mut r = Rng(5);
    let mut lp = 0.0f32;
    for (k, a) in at.iter().enumerate() {
        let end = at.get(k + 1).copied().unwrap_or(n - E8);
        let f = roots[k % roots.len()];
        for i in *a..end {
            let t = (i - a) as f32 / RATE as f32;
            let env = if palm {
                (t * 800.0).min(1.0) * (-t * 22.0).exp()
            } else {
                (t * 800.0).min(1.0) * (0.5 + 0.5 * (-t * 2.0).exp())
            };
            let pick = if t < 0.003 { r.next() * 0.4 } else { 0.0 };
            let raw = o1.step(f, 12) + o2.step(f * 1.4983, 10) + 0.7 * o3.step(f * 2.0, 8);
            let mut v = raw * env + pick;
            if palm {
                lp += 0.18 * (v - lp);
                v = lp * 2.0;
            }
            x[i] = 0.45 * (6.0 * v).tanh();
        }
    }
    (x, at, lines)
}

fn tm() -> TempoMap {
    TempoMap::new(&Time::default(), RATE)
}

/// The warp QUANTIZE AUDIO makes for guide `g` (a clip starting at 0,
/// its file as long as the clip), the hits found, with `src`'s way.
fn quant(g: &[f32], src: Source, grid: f64, strength: f64) -> (Warp, Vec<u64>) {
    let hits = detect(g, RATE, src, 0.5);
    let q = Quant {
        grid,
        strength,
        ..Quant::default()
    };
    let marks = quant_marks(&hits, 0, 0.0, &tm(), &q);
    (
        Warp {
            file: "media/x-warp.wav".into(),
            base: "media/x.wav".into(),
            off: 0,
            how: src.how(),
            span: (0, g.len() as u64),
            marks,
            xf: 192,
        },
        hits,
    )
}

/// Where the attack at `a` of `x` plays in `y`, searched within `reach`
/// of `want` (its first 12 ms matched by correlation): frames.
fn found_at(x: &[f32], a: usize, y: &[f32], want: i64, reach: i64) -> i64 {
    let w = 576usize;
    let tpl = &x[a.saturating_sub(48)..(a + w).min(x.len())];
    let mut best = (f64::MIN, want);
    for o in want - reach..=want + reach {
        let s = o - 48;
        if s < 0 || s as usize + tpl.len() > y.len() {
            continue;
        }
        let seg = &y[s as usize..s as usize + tpl.len()];
        let (mut ab, mut bb, mut aa) = (0.0f64, 0.0f64, 0.0f64);
        for (u, v) in tpl.iter().zip(seg) {
            ab += (*u as f64) * (*v as f64);
            aa += (*u as f64) * (*u as f64);
            bb += (*v as f64) * (*v as f64);
        }
        let c = ab / (aa * bb).sqrt().max(1e-12);
        if c > best.0 {
            best = (c, o);
        }
    }
    best.1
}

/// The largest sample-to-sample step of `x` in `a..b`.
pub(crate) fn max_step(x: &[f32], a: usize, b: usize) -> f32 {
    (a.max(1)..b.min(x.len()))
        .map(|i| (x[i] - x[i - 1]).abs())
        .fold(0.0, f32::max)
}

/// The energy of the second difference (what a click is made of) in
/// `a..b`, per frame.
fn hf(x: &[f32], a: usize, b: usize) -> f64 {
    let (a, b) = (a.max(2), b.min(x.len()));
    if b <= a {
        return 0.0;
    }
    (a..b)
        .map(|i| {
            let d = x[i] - 2.0 * x[i - 1] + x[i - 2];
            (d * d) as f64
        })
        .sum::<f64>()
        / (b - a) as f64
}

/// The edits of a plan: each crossfade's frames.
fn edits(p: &Plan) -> Vec<(usize, usize)> {
    p.pieces
        .iter()
        .map(|q| {
            let a = (q.at - q.xf as i64).max(0) as usize;
            (a, q.at.max(0) as usize)
        })
        .collect()
}

/// Checks that no edit of `p` on `x` (giving `y`) can be heard. At every
/// crossfade: the largest step against the sound's own there (both
/// readings, and 2.5 ms either side of it in the result), the energy of
/// the second difference (what a click is made of) against the same,
/// and the level against both readings. Anything 70 dB under the
/// sound's peak counts as silence. Returns (worst step ratio, worst high
/// band change in dB, worst level change in dB).
pub(crate) fn clean(x: &[f32], y: &[f32], p: &Plan) -> (f32, f64, f64) {
    let ms = (RATE / 1000) as usize;
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let floor = peak * 10f32.powf(-70.0 / 20.0);
    let mut worst = (0.0f32, f64::MIN, 0.0f64);
    let mut prev_d = 0;
    for (q, (a, b)) in p.pieces.iter().zip(edits(p)) {
        let pd = prev_d;
        prev_d = q.d;
        if b <= a + 2 || b + 3 * ms >= y.len() || a < 3 * ms {
            continue;
        }
        let len = b - a;
        let src_in = (a as i64 - q.d).max(0) as usize;
        let src_out = (a as i64 - pd).max(0) as usize;
        let around = 5 * ms / 2;
        let own = max_step(x, src_in, src_in + len + 2)
            .max(max_step(x, src_out, src_out + len + 2))
            .max(max_step(y, a - around, a))
            .max(max_step(y, b, b + around))
            .max(floor);
        let step = max_step(y, a, b + 1);
        worst.0 = worst.0.max(step / own);
        let own_hf = hf(x, src_in, src_in + len)
            .max(hf(x, src_out, src_out + len))
            .max(hf(y, a - around, a))
            .max(hf(y, b, b + around))
            .max((floor * floor) as f64);
        let got_hf = hf(y, a, b);
        worst.1 = worst.1.max(10.0 * (got_hf / own_hf).log10());
        // Level: RMS of the crossfade against both readings.
        let rms = |v: &[f32]| {
            (v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
        };
        let r_y = rms(&y[a..b]);
        let r_in = rms(&x[src_in..(src_in + len).min(x.len())]);
        let r_out = rms(&x[src_out..(src_out + len).min(x.len())]);
        let (lo, hi) = (r_in.min(r_out), r_in.max(r_out));
        if lo > floor as f64 * 10.0 {
            let db = if r_y < lo {
                20.0 * (r_y / lo).log10()
            } else if r_y > hi {
                20.0 * (r_y / hi).log10()
            } else {
                0.0
            };
            if db.abs() > worst.2.abs() {
                worst.2 = db;
            }
        }
    }
    worst
}

/// What an edit may do: its largest step against the sound's own (a
/// crossfade of two unrelated sounds at constant power can reach about
/// twice either one's), the high band (a click is +10 dB and more) and a
/// level dip.
pub(crate) const STEP_MAX: f32 = 2.5;
pub(crate) const HF_MAX: f64 = 3.0;
pub(crate) const DIP_MAX: f64 = 4.5;
pub(crate) const FLUX_MAX: f64 = 3.0;

/// The spectral flux (`audiotools`, 5 ms frames) of the result at each
/// edit against the recording's at the same sound (both readings, a
/// frame either side): the worst, in dB. A click is a flux spike.
pub(crate) fn flux_at_edits(x: &[f32], y: &[f32], p: &Plan) -> f64 {
    let fx = crate::audiotools::analyze(&[x.to_vec()], RATE, &mut |_| {});
    let fy = crate::audiotools::analyze(&[y.to_vec()], RATE, &mut |_| {});
    let hop = fx.hop as i64;
    let mean = fx.flux.iter().sum::<f32>() / fx.flux.len().max(1) as f32;
    let around = |f: &[f32], k: i64| -> f32 {
        (k - 1..=k + 1)
            .filter(|i| *i >= 0 && (*i as usize) < f.len())
            .map(|i| f[i as usize])
            .fold(0.0, f32::max)
    };
    let mut worst = f64::MIN;
    let mut prev_d = 0;
    for q in &p.pieces {
        let o = q.at - q.xf as i64 / 2;
        let k = o / hop;
        let own = around(&fx.flux, (o - q.d) / hop)
            .max(around(&fx.flux, (o - prev_d) / hop))
            .max(mean * 0.25);
        let got = around(&fy.flux, k);
        let v = 20.0 * (got as f64 / own as f64).log10();
        worst = worst.max(v);
        prev_d = q.d;
    }
    worst
}

fn ms(f: f64) -> f64 {
    f * 1000.0 / RATE as f64
}

/// Report a measurement (seen with --nocapture).
fn report(what: &str, v: String) {
    println!("warp: {what}: {v}");
}

#[test]
fn drum_hits_land_on_the_grid_to_the_sample() {
    let (tr, at, lines) = drums(2);
    let guide: Vec<f32> = (0..tr[0].len())
        .map(|i| tr.iter().map(|t| t[i]).sum())
        .collect();
    let (w, hits) = quant(&guide, Source::Drums, 0.5, 1.0);
    assert_eq!(hits.len(), at.len(), "{hits:?}");
    let p = plan(&guide, RATE, &w);
    let y = render(&guide, &p);
    assert_eq!(y.len(), guide.len(), "the length is kept");
    let mut worst = 0i64;
    for (a, l) in at.iter().zip(&lines) {
        let got = found_at(&guide, *a, &y, *l as i64, 960);
        worst = worst.max((got - *l as i64).abs());
    }
    report(
        "drums onset error after quantize",
        format!("{worst} frames ({:.3} ms)", ms(worst as f64)),
    );
    assert!(worst <= 24, "{worst}");
}

#[test]
fn drum_edits_cannot_be_heard_and_no_hit_doubles() {
    let (tr, at, _) = drums(4);
    let guide: Vec<f32> = (0..tr[0].len())
        .map(|i| tr.iter().map(|t| t[i]).sum())
        .collect();
    let (w, _) = quant(&guide, Source::Drums, 0.5, 1.0);
    let p = plan(&guide, RATE, &w);
    let mut all = (0.0f32, f64::MIN, 0.0f64);
    let mut flux = f64::MIN;
    for t in &tr {
        let y = render(t, &p);
        flux = flux.max(flux_at_edits(t, &y, &p));
        let c = clean(t, &y, &p);
        all.0 = all.0.max(c.0);
        all.1 = all.1.max(c.1);
        if c.2.abs() > all.2.abs() {
            all.2 = c.2;
        }
    }
    report(
        "drums edits",
        format!(
            "{} joins, worst step {:.2}x the sound's own, high band {:+.1} dB, level {:+.2} dB, \
             spectral flux {flux:+.1} dB",
            p.pieces.len(),
            all.0,
            all.1,
            all.2
        ),
    );
    assert!(flux <= FLUX_MAX, "a flux spike at an edit: {flux}");
    assert!(all.0 <= STEP_MAX, "a jump at an edit: {all:?}");
    assert!(all.1 <= HF_MAX, "a click at an edit: {all:?}");
    assert!(
        all.2 >= -DIP_MAX && all.2 <= 3.0,
        "a level dip or bump: {all:?}"
    );
    // No attack twice: the sum quantized has as many hits as played.
    let ys: Vec<Vec<f32>> = tr.iter().map(|t| render(t, &p)).collect();
    let sum: Vec<f32> = (0..ys[0].len())
        .map(|i| ys.iter().map(|t| t[i]).sum())
        .collect();
    let after = detect(&sum, RATE, Source::Drums, 0.5);
    assert_eq!(after.len(), at.len(), "{after:?}");
}

/// The lag of `b` against `a` (frames, -80..80) by cross-correlation
/// over `r`.
pub(crate) fn lag(a: &[f32], b: &[f32], r: (usize, usize)) -> i64 {
    let mut best = (f64::MIN, 0);
    for l in -80i64..=80 {
        let mut s = 0.0f64;
        for i in r.0..r.1 {
            let j = i as i64 + l;
            if j >= 0 && (j as usize) < b.len() {
                s += a[i] as f64 * b[j as usize] as f64;
            }
        }
        if s > best.0 {
            best = (s, l);
        }
    }
    best.1
}

#[test]
fn multitrack_drums_keep_their_phase() {
    let (tr, at, lines) = drums(2);
    let guide: Vec<f32> = (0..tr[0].len())
        .map(|i| tr.iter().map(|t| t[i]).sum())
        .collect();
    let (w, _) = quant(&guide, Source::Drums, 0.5, 1.0);
    let p = plan(&guide, RATE, &w);
    let ys: Vec<Vec<f32>> = tr.iter().map(|t| render(t, &p)).collect();
    let yg = render(&guide, &p);
    let mut worst = 0;
    for (a, l) in at.iter().zip(&lines) {
        let o = found_at(&guide, *a, &yg, *l as i64, 960) as usize;
        let before = (
            lag(&tr[0], &tr[1], (*a, a + 2400)),
            lag(&tr[0], &tr[2], (*a, a + 2400)),
        );
        let after = (
            lag(&ys[0], &ys[1], (o, o + 2400)),
            lag(&ys[0], &ys[2], (o, o + 2400)),
        );
        worst = worst.max((before.0 - after.0).abs().max((before.1 - after.1).abs()));
    }
    report("multitrack lag change", format!("{worst} frames"));
    assert_eq!(worst, 0);
}

#[test]
fn bass_notes_land_including_low_e_and_legato() {
    for legato in [false, true] {
        let (x, at, lines) = bass(16, legato);
        let (w, hits) = quant(&x, Source::Bass, 0.5, 1.0);
        let p = plan(&x, RATE, &w);
        let y = render(&x, &p);
        assert_eq!(y.len(), x.len());
        // Every note found within 10 ms of where it starts.
        let mut found = 0;
        let mut det_err = 0.0f64;
        for a in &at {
            if let Some(h) = hits.iter().min_by_key(|h| h.abs_diff(*a as u64)) {
                let e = ms(h.abs_diff(*a as u64) as f64);
                if e <= 10.0 {
                    found += 1;
                    det_err = det_err.max(e);
                }
            }
        }
        let mut worst = 0.0f64;
        for (a, l) in at.iter().zip(&lines) {
            let got = found_at(&x, *a, &y, *l as i64, 960);
            worst = worst.max(ms((got - *l as i64).abs() as f64));
        }
        let c = clean(&x, &y, &p);
        let flux = flux_at_edits(&x, &y, &p);
        report(
            if legato {
                "bass legato"
            } else {
                "bass plucked"
            },
            format!(
                "{found}/{} notes found (worst {det_err:.1} ms), onset error {worst:.2} ms, \
                 {} edits, worst step {:.2}x, high band {:+.1} dB, level {:+.2} dB, \
                 spectral flux {flux:+.1} dB",
                at.len(),
                p.pieces.len(),
                c.0,
                c.1,
                c.2
            ),
        );
        assert!(found == at.len(), "{found} of {} found", at.len());
        assert!(flux <= FLUX_MAX, "a flux spike at an edit: {flux}");
        assert!(worst <= if legato { 3.0 } else { 0.5 }, "{worst} ms");
        assert!(
            c.0 <= STEP_MAX && c.1 <= HF_MAX && c.2 >= -DIP_MAX && c.2 <= 3.0,
            "{c:?}"
        );
    }
}

#[test]
fn guitar_chords_and_palm_mutes_land_cleanly() {
    for palm in [false, true] {
        let (x, at, lines) = guitar(16, palm);
        let (w, hits) = quant(&x, Source::Guitar, 0.5, 1.0);
        assert!(hits.len() >= at.len() - 1, "{} of {}", hits.len(), at.len());
        let p = plan(&x, RATE, &w);
        let y = render(&x, &p);
        let mut worst = 0.0f64;
        for (a, l) in at.iter().zip(&lines) {
            let got = found_at(&x, *a, &y, *l as i64, 960);
            worst = worst.max(ms((got - *l as i64).abs() as f64));
        }
        let c = clean(&x, &y, &p);
        let flux = flux_at_edits(&x, &y, &p);
        let after = detect(&y, RATE, Source::Guitar, 0.5);
        report(
            if palm {
                "guitar palm mutes"
            } else {
                "guitar chords"
            },
            format!(
                "{} hits, onset error {worst:.2} ms, {} edits, worst step {:.2}x, \
                 high band {:+.1} dB, level {:+.2} dB, spectral flux {flux:+.1} dB, hits after {}",
                hits.len(),
                p.pieces.len(),
                c.0,
                c.1,
                c.2,
                after.len()
            ),
        );
        assert!(worst <= 1.0, "{worst} ms");
        assert!(flux <= FLUX_MAX, "a flux spike at an edit: {flux}");
        assert!(
            c.0 <= STEP_MAX && c.1 <= HF_MAX && c.2 >= -DIP_MAX && c.2 <= 3.0,
            "{c:?}"
        );
        assert_eq!(after.len(), hits.len(), "an attack doubled or lost");
    }
}

#[test]
fn stretch_keeps_a_held_note_whole() {
    // A held bass note moved later: the sustain grows by whole periods,
    // no gap, no second attack.
    let (x, at, _) = bass(4, false);
    let mut w = Warp {
        file: String::new(),
        base: String::new(),
        off: 0,
        how: How::Stretch,
        span: (0, x.len() as u64),
        marks: at.iter().map(|a| (*a as u64, *a as u64)).collect(),
        xf: 192,
    };
    w.marks[2].1 += 1200; // 25 ms later
    let p = plan(&x, RATE, &w);
    let y = render(&x, &p);
    // The note before the moved one: no silence inside it.
    let (a, b) = (at[1] + 480, w.marks[2].1 as usize - 480);
    let quiet = (a..b - 480)
        .step_by(240)
        .map(|i| y[i..i + 480].iter().fold(0.0f32, |m, v| m.max(v.abs())))
        .fold(f32::MAX, f32::min);
    assert!(quiet > 0.1, "a gap in the held note: {quiet}");
    let got = found_at(&x, at[2], &y, w.marks[2].1 as i64, 960);
    assert_eq!(got, w.marks[2].1 as i64);
    // The other notes did not move.
    for k in [0, 1, 3] {
        assert_eq!(found_at(&x, at[k], &y, at[k] as i64, 480), at[k] as i64);
    }
    let after = detect(&y, RATE, Source::Bass, 0.5);
    assert_eq!(after.len(), at.len());
}

#[test]
fn renders_are_the_same_every_time() {
    let (x, _, _) = guitar(8, false);
    let (w, _) = quant(&x, Source::Guitar, 0.5, 1.0);
    let (p1, p2) = (plan(&x, RATE, &w), plan(&x, RATE, &w));
    assert_eq!(p1, p2);
    assert_eq!(render(&x, &p1), render(&x, &p2));
}

#[test]
fn nothing_moved_is_the_recording_bit_for_bit() {
    let (x, at, _) = bass(4, false);
    let w = Warp {
        file: String::new(),
        base: String::new(),
        off: 0,
        how: How::Stretch,
        span: (0, x.len() as u64),
        marks: at.iter().map(|a| (*a as u64, *a as u64)).collect(),
        xf: 192,
    };
    let p = plan(&x, RATE, &w);
    assert!(p.pieces.is_empty());
    assert_eq!(render(&x, &p), x);
}

#[test]
fn big_gaps_are_filled_with_the_ring_never_silence() {
    // Two kicks 60 ms apart, the second moved 150 ms later: the ring of
    // the first is looped, nothing goes silent, no third attack.
    let n = 48_000;
    let mut x = vec![0.0f32; n];
    add(&mut x, 4800, &kick(40_000, 0.8, 1));
    add(&mut x, 4800 + 2880, &kick(30_000, 0.8, 2));
    let w = Warp {
        file: String::new(),
        base: String::new(),
        off: 0,
        how: How::Slice,
        span: (0, n as u64),
        marks: vec![(4800, 4800), (7680, 7680 + 7200)],
        xf: 192,
    };
    let p = plan(&x, RATE, &w);
    let y = render(&x, &p);
    let quiet = (5000..14_000)
        .step_by(96)
        .map(|i| y[i..i + 96].iter().fold(0.0f32, |m, v| m.max(v.abs())))
        .fold(f32::MAX, f32::min);
    assert!(quiet > 0.02, "silence in the gap: {quiet}");
    assert_eq!(found_at(&x, 7680, &y, 14_880, 480), 14_880);
    assert_eq!(detect(&y, RATE, Source::Drums, 0.5).len(), 2);
    let c = clean(&x, &y, &p);
    assert!(c.0 <= STEP_MAX && c.1 <= HF_MAX, "{c:?}");
}

#[test]
fn half_strength_goes_halfway_and_the_window_keeps_far_hits() {
    let (tr, at, lines) = drums(1);
    let guide: Vec<f32> = (0..tr[0].len())
        .map(|i| tr.iter().map(|t| t[i]).sum())
        .collect();
    let g = &guide;
    let (w, hits) = quant(g, Source::Drums, 0.5, 0.5);
    assert_eq!(hits.len(), at.len());
    let p = plan(g, RATE, &w);
    let y = render(g, &p);
    for ((a, l), h) in at.iter().zip(&lines).zip(&hits) {
        let want = (*h as f64 + *l as f64) / 2.0 + (*a as f64 - *h as f64);
        let got = found_at(g, *a, &y, want.round() as i64, 480);
        assert!((got as f64 - want).abs() <= 2.0, "{got} vs {want}");
    }
    // WINDOW 5 %: only hits within 5 % of half an 8th (15 ms: 750
    // frames) of a line move: none of these.
    let q = Quant {
        grid: 0.5,
        window: 0.05,
        ..Quant::default()
    };
    let marks = quant_marks(&hits, 0, 0.0, &tm(), &q);
    assert!(marks.iter().all(|(f, t)| f == t || f.abs_diff(*t) <= 300));
}

#[test]
fn moves_toward_each_other_keep_the_attack_before() {
    let (tr, at, _) = drums(1);
    let guide: Vec<f32> = (0..tr[0].len())
        .map(|i| tr.iter().map(|t| t[i]).sum())
        .collect();
    let g = &guide;
    let mut w = Warp {
        file: String::new(),
        base: String::new(),
        off: 0,
        how: How::Slice,
        span: (0, g.len() as u64),
        marks: at.iter().map(|a| (*a as u64, *a as u64)).collect(),
        xf: 192,
    };
    // Hit 3 dragged almost onto hit 2: it stops 2 ms + the crossfade
    // after hit 2's attack.
    w.marks[3].1 = at[2] as u64 + 10;
    let p = plan(g, RATE, &w);
    let land = at[3] as i64 + p.moves[3];
    assert!(land > at[2] as i64 + 96, "{land} vs {}", at[2]);
    let y = render(g, &p);
    // Hit 2 plays as it was up to the crossfade before hit 3.
    let xf_at = p.pieces.iter().find(|q| q.at > at[2] as i64).unwrap();
    let end = (xf_at.at - xf_at.xf as i64) as usize;
    assert!(end >= at[2] + 96, "{end} {} {:?}", at[2], p.pieces);
    assert_eq!(&y[at[2] - 480..end], &g[at[2] - 480..end]);
}

#[test]
fn sources_from_track_names() {
    assert_eq!(Source::for_name("Bass DI"), Source::Bass);
    assert_eq!(Source::for_name("Gtr L"), Source::Guitar);
    assert_eq!(Source::for_name("Rhythm guitar"), Source::Guitar);
    assert_eq!(Source::for_name("Kick in"), Source::Drums);
    assert_eq!(Source::for_name("OH"), Source::Drums);
    assert_eq!(Source::for_name("Bass drum"), Source::Drums);
    assert_eq!(Source::for_name("Audio 3"), Source::Drums);
    assert_eq!(Source::for_name("Sample loop"), Source::Drums);
    assert_eq!(Source::for_name("Sub kick"), Source::Drums);
    assert_eq!(Source::for_name("Lead"), Source::Guitar);
    assert_eq!(Source::for_name("Amp R"), Source::Guitar);
    assert_eq!(Source::for_name("BAS"), Source::Bass);
}

/// 5 minutes of an 8 track drum recording quantized: the plan on the
/// guide and the render of every track (numbers with --nocapture).
#[test]
fn five_minutes_of_eight_tracks_in_reasonable_time() {
    let bars = 150; // 5 minutes at 120 BPM
    let (tr, _, _) = drums(bars);
    let mut tracks: Vec<Vec<f32>> = Vec::new();
    for k in 0..8 {
        tracks.push(
            tr[k % 3]
                .iter()
                .map(|v| v * (1.0 - k as f32 * 0.05))
                .collect(),
        );
    }
    let t0 = std::time::Instant::now();
    let guide: Vec<f32> = (0..tracks[0].len())
        .map(|i| tracks.iter().map(|t| t[i]).sum::<f32>() / 8.0)
        .collect();
    let (w, hits) = quant(&guide, Source::Drums, 0.5, 1.0);
    let t_detect = t0.elapsed();
    let t1 = std::time::Instant::now();
    let p = plan(&guide, RATE, &w);
    let t_plan = t1.elapsed();
    let t2 = std::time::Instant::now();
    let ys = render_chans(&tracks, &p);
    let t_render = t2.elapsed();
    // Bass for STRETCH's search, the same length.
    let (b, _, _) = bass(bars * 8, false);
    let t3 = std::time::Instant::now();
    let (wb, _) = quant(&b, Source::Bass, 0.5, 1.0);
    let t_bass_detect = t3.elapsed();
    let t4 = std::time::Instant::now();
    let pb = plan(&b, RATE, &wb);
    let t_bass_plan = t4.elapsed();
    let yb = render(&b, &pb);
    let t_bass = t3.elapsed();
    report(
        "5 min x 8 tracks drums",
        format!(
            "{} hits: detect {:.2} s, plan {:.3} s, render 8 tracks {:.3} s; \
             5 min bass STRETCH: detect {:.2} s, plan {:.2} s, all {:.2} s",
            hits.len(),
            t_detect.as_secs_f64(),
            t_plan.as_secs_f64(),
            t_render.as_secs_f64(),
            t_bass_detect.as_secs_f64(),
            t_bass_plan.as_secs_f64(),
            t_bass.as_secs_f64()
        ),
    );
    assert_eq!(ys.len(), 8);
    assert_eq!(yb.len(), b.len());
    assert!(t0.elapsed().as_secs_f64() < 60.0);
}
