//! Separation: several sounds on one channel (conga open, slap and mute,
//! or tom 1 and tom 2 on one mic), each sorted to its own slot.
//!
//! Simple and robust on purpose: every class is the mean of its examples
//! in the feature space (`features::Features::vector`), the axes scaled by
//! the spread inside the classes (pooled), and a hit goes to the nearest
//! mean. No ML runtime, no training: three clicked examples a class are
//! enough. The confidence compares the nearest and the second nearest
//! class; a hit under the confidence threshold, or far from every class,
//! goes to none.
//!
//! AUTO finds the classes itself: k-means on the scaled features with a
//! fixed seed (k-means++ starts, eight restarts, the tightest kept), the
//! classes then ordered from the lowest to the highest pitch (or
//! centroid), so the same hits always give the same classes.
//!
//! The model is only sums (count, sum, sum of squares per class), so it is
//! small, fixed in size (no allocation, safe on the audio thread), saved as
//! data words (`to_words`) or text (`to_text`), and grows one example at a
//! time (`add`).
use crate::detect::Hit;
use crate::features::{Features, DIMS, SCALE_FLOOR, WEIGHTS};

/// The most classes (one per slot).
/// The most one axis adds to a distance (in its scale).
pub const AXIS_CAP: f32 = 4.0;

pub const CLASSES: usize = 8;
/// A hit farther than this from every class (in scaled units) is none.
pub const OUTLIER: f32 = 8.0;
/// The data words a classifier takes (`to_words`).
pub const WORDS: usize = 1 + CLASSES * (1 + 2 * DIMS);
/// The first word: a tag and the layout's version.
const TAG: u32 = 0x5452_4731;

/// The sums of one class's examples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassStat {
    pub n: u32,
    pub sum: [f32; DIMS],
    pub sumsq: [f32; DIMS],
}

impl Default for ClassStat {
    fn default() -> Self {
        ClassStat {
            n: 0,
            sum: [0.0; DIMS],
            sumsq: [0.0; DIMS],
        }
    }
}

impl ClassStat {
    fn add(&mut self, v: &[f32; DIMS]) {
        self.n += 1;
        for d in 0..DIMS {
            self.sum[d] += v[d];
            self.sumsq[d] += v[d] * v[d];
        }
    }
    /// The class's mean feature vector.
    pub fn mean(&self) -> [f32; DIMS] {
        let mut m = [0.0; DIMS];
        if self.n > 0 {
            for (d, v) in m.iter_mut().enumerate() {
                *v = self.sum[d] / self.n as f32;
            }
        }
        m
    }
}

/// The learned classes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Classifier {
    pub classes: [ClassStat; CLASSES],
    /// Hits less sure than this (0..1) go to none.
    pub min_confidence: f32,
}

impl Default for Classifier {
    fn default() -> Self {
        Classifier {
            classes: [ClassStat::default(); CLASSES],
            min_confidence: 0.1,
        }
    }
}

impl Classifier {
    /// An empty classifier (no class learned: every hit is none).
    pub fn new() -> Self {
        Self::default()
    }

    /// Learn from examples: (features, class). Classes at or past
    /// `CLASSES` are ignored.
    pub fn learn(examples: &[(Features, u8)]) -> Classifier {
        let mut c = Classifier::new();
        for (f, k) in examples {
            c.add(f, *k);
        }
        c
    }

    /// Add one example to class `class`.
    pub fn add(&mut self, f: &Features, class: u8) {
        self.add_vector(&f.vector(), class);
    }

    /// Add one example given as its feature vector (`Features::vector`).
    pub fn add_vector(&mut self, v: &[f32; DIMS], class: u8) {
        if let Some(s) = self.classes.get_mut(class as usize) {
            s.add(v);
        }
    }

    /// Forget class `class`.
    pub fn clear_class(&mut self, class: u8) {
        if let Some(s) = self.classes.get_mut(class as usize) {
            *s = ClassStat::default();
        }
    }

    /// The number of classes with examples.
    pub fn learned(&self) -> usize {
        self.classes.iter().filter(|c| c.n > 0).count()
    }

    /// Whether class `class` has examples.
    pub fn has(&self, class: u8) -> bool {
        self.classes.get(class as usize).is_some_and(|c| c.n > 0)
    }

    /// The scale of each axis: the typical spread inside a class (the
    /// median over the classes of each one's spread, so one class that
    /// varies a lot on an axis does not hide the others' differences
    /// there), never under `SCALE_FLOOR`; twice the floor before any class
    /// has two examples.
    pub fn scales(&self) -> [f32; DIMS] {
        let mut out = [0.0; DIMS];
        for d in 0..DIMS {
            let mut sds = [0.0f32; CLASSES];
            let mut k = 0;
            for c in self.classes.iter().filter(|c| c.n >= 2) {
                let n = c.n as f64;
                let s = c.sum[d] as f64;
                let var = (c.sumsq[d] as f64 - s * s / n).max(0.0) / (n - 1.0);
                sds[k] = var.sqrt() as f32;
                k += 1;
            }
            out[d] = if k == 0 {
                2.0 * SCALE_FLOOR[d]
            } else {
                let v = &mut sds[..k];
                v.sort_by(|a, b| a.total_cmp(b));
                let med = if k % 2 == 1 {
                    v[k / 2]
                } else {
                    0.5 * (v[k / 2 - 1] + v[k / 2])
                };
                med.max(SCALE_FLOOR[d])
            };
        }
        out
    }

    /// The class of one hit's features and the confidence (0..1); None
    /// when no class is learned, the hit is far from every class, or the
    /// confidence is under `min_confidence`.
    pub fn predict(&self, f: &Features) -> (Option<u8>, f32) {
        let (best, conf) = self.nearest(f);
        match best {
            Some(b) if conf >= self.min_confidence => (Some(b), conf),
            _ => (None, conf),
        }
    }

    /// The nearest class and the confidence, before the threshold.
    pub fn nearest(&self, f: &Features) -> (Option<u8>, f32) {
        let sc = self.scales();
        let v = f.vector();
        let mut d1 = f32::INFINITY;
        let mut d2 = f32::INFINITY;
        let mut best = None;
        for (k, c) in self.classes.iter().enumerate() {
            if c.n == 0 {
                continue;
            }
            let m = c.mean();
            let mut d = 0.0f32;
            for i in 0..DIMS {
                // Capped: one feature that misreads (a pitch an octave
                // off on a noisy slap) moves a hit, it does not throw it out.
                let e = ((v[i] - m[i]) / sc[i]).clamp(-AXIS_CAP, AXIS_CAP) * WEIGHTS[i];
                d += e * e;
            }
            let d = d.sqrt();
            if d < d1 {
                d2 = d1;
                d1 = d;
                best = Some(k as u8);
            } else if d < d2 {
                d2 = d;
            }
        }
        let Some(b) = best else {
            return (None, 0.0);
        };
        if d1 > OUTLIER {
            return (Some(b), 0.0);
        }
        let conf = if d2.is_finite() {
            ((d2 - d1) / (d2 + d1).max(1e-6)).clamp(0.0, 1.0)
        } else {
            (1.0 - d1 / OUTLIER).clamp(0.0, 1.0)
        };
        (Some(b), conf)
    }

    /// Give every hit its class and confidence.
    pub fn classify(&self, hits: &mut [Hit]) {
        for h in hits.iter_mut() {
            let (c, conf) = self.predict(&h.features);
            h.class = c;
            h.confidence = conf;
        }
    }

    /// Find `n` classes in `hits` by themselves (AUTO SPLIT), ordered from
    /// the lowest pitch (or centroid) up. Deterministic.
    pub fn auto(hits: &[Hit], n: usize) -> Classifier {
        let feats: Vec<Features> = hits.iter().map(|h| h.features).collect();
        Self::auto_features(&feats, n)
    }

    /// `auto` on features.
    pub fn auto_features(feats: &[Features], n: usize) -> Classifier {
        let vs: Vec<[f32; DIMS]> = feats.iter().map(|f| f.vector()).collect();
        Self::auto_vectors(&vs, n)
    }

    /// `auto` on feature vectors.
    pub fn auto_vectors(vs: &[[f32; DIMS]], n: usize) -> Classifier {
        let n = n.clamp(1, CLASSES).min(vs.len());
        let mut out = Classifier::new();
        if n == 0 {
            return out;
        }
        // Scale by the spread of all hits.
        let mut mean = [0.0f64; DIMS];
        for v in vs {
            for d in 0..DIMS {
                mean[d] += v[d] as f64;
            }
        }
        for m in mean.iter_mut() {
            *m /= vs.len() as f64;
        }
        let mut sc = [0.0f32; DIMS];
        for d in 0..DIMS {
            let var = vs
                .iter()
                .map(|v| (v[d] as f64 - mean[d]).powi(2))
                .sum::<f64>()
                / vs.len() as f64;
            sc[d] = (var.sqrt() as f32).max(SCALE_FLOOR[d]) / WEIGHTS[d];
        }
        let zs: Vec<[f32; DIMS]> = vs
            .iter()
            .map(|v| {
                let mut z = [0.0; DIMS];
                for d in 0..DIMS {
                    z[d] = v[d] / sc[d];
                }
                z
            })
            .collect();
        let dist = |a: &[f32; DIMS], b: &[f32; DIMS]| -> f32 {
            (0..DIMS).map(|d| (a[d] - b[d]).powi(2)).sum()
        };
        let mut best: Option<(f32, Vec<usize>)> = None;
        let mut rng = niruaudio::dsp::Noise::new(0x7215_9a3d);
        for _restart in 0..8 {
            // k-means++ starts.
            let mut cents: Vec<[f32; DIMS]> = Vec::with_capacity(n);
            let first = ((rng.next() * 0.5 + 0.5) * zs.len() as f32) as usize % zs.len();
            cents.push(zs[first]);
            while cents.len() < n {
                let ds: Vec<f32> = zs
                    .iter()
                    .map(|z| {
                        cents
                            .iter()
                            .map(|c| dist(z, c))
                            .fold(f32::INFINITY, f32::min)
                    })
                    .collect();
                let total: f32 = ds.iter().sum();
                if total <= 0.0 {
                    cents.push(zs[cents.len() % zs.len()]);
                    continue;
                }
                let mut r = (rng.next() * 0.5 + 0.5) * total;
                let mut pick = ds.len() - 1;
                for (i, d) in ds.iter().enumerate() {
                    if r <= *d {
                        pick = i;
                        break;
                    }
                    r -= d;
                }
                cents.push(zs[pick]);
            }
            let mut assign = vec![0usize; zs.len()];
            for _iter in 0..60 {
                let mut moved = false;
                for (i, z) in zs.iter().enumerate() {
                    let k = (0..n)
                        .min_by(|&a, &b| dist(z, &cents[a]).total_cmp(&dist(z, &cents[b])))
                        .unwrap_or(0);
                    if assign[i] != k {
                        assign[i] = k;
                        moved = true;
                    }
                }
                for (k, c) in cents.iter_mut().enumerate() {
                    let mut s = [0.0f32; DIMS];
                    let mut cnt = 0;
                    for (i, z) in zs.iter().enumerate() {
                        if assign[i] == k {
                            for d in 0..DIMS {
                                s[d] += z[d];
                            }
                            cnt += 1;
                        }
                    }
                    if cnt > 0 {
                        for d in 0..DIMS {
                            c[d] = s[d] / cnt as f32;
                        }
                    }
                }
                if !moved {
                    break;
                }
            }
            let inertia: f32 = zs
                .iter()
                .zip(&assign)
                .map(|(z, &k)| dist(z, &cents[k]))
                .sum();
            if best.as_ref().is_none_or(|(b, _)| inertia < *b - 1e-6) {
                best = Some((inertia, assign));
            }
        }
        let Some((_, assign)) = best else {
            return out;
        };
        // Order the clusters by their mean pitch coordinate.
        let mut stats = vec![ClassStat::default(); n];
        for (i, v) in vs.iter().enumerate() {
            stats[assign[i]].add(v);
        }
        stats.retain(|s| s.n > 0);
        stats.sort_by(|a, b| a.mean()[8].total_cmp(&b.mean()[8]));
        for (k, s) in stats.into_iter().enumerate() {
            out.classes[k] = s;
        }
        out
    }

    /// The model as data words (`WORDS` of them), for a plugin's state.
    pub fn to_words(&self) -> [u32; WORDS] {
        let mut w = [0u32; WORDS];
        w[0] = TAG;
        for (k, c) in self.classes.iter().enumerate() {
            let b = 1 + k * (1 + 2 * DIMS);
            w[b] = c.n;
            for d in 0..DIMS {
                w[b + 1 + d] = c.sum[d].to_bits();
                w[b + 1 + DIMS + d] = c.sumsq[d].to_bits();
            }
        }
        w
    }

    /// Read `to_words` back (None when the words are not a model). The
    /// confidence threshold is not in the words: it stays the default.
    pub fn from_words(w: &[u32]) -> Option<Classifier> {
        if w.len() < WORDS || w[0] != TAG {
            return None;
        }
        let mut c = Classifier::new();
        for (k, s) in c.classes.iter_mut().enumerate() {
            let b = 1 + k * (1 + 2 * DIMS);
            s.n = w[b];
            for d in 0..DIMS {
                s.sum[d] = finite(f32::from_bits(w[b + 1 + d]));
                s.sumsq[d] = finite(f32::from_bits(w[b + 1 + DIMS + d]));
            }
        }
        Some(c)
    }

    /// The model as one line of text (for a project file).
    pub fn to_text(&self) -> String {
        let mut s = format!("trigger-classes 1 {}", self.min_confidence);
        for w in self.to_words().iter().skip(1) {
            s.push_str(&format!(" {w:x}"));
        }
        s
    }

    /// Read `to_text` back.
    pub fn from_text(t: &str) -> Option<Classifier> {
        let mut it = t.split_whitespace();
        if it.next()? != "trigger-classes" || it.next()? != "1" {
            return None;
        }
        let conf: f32 = it.next()?.parse().ok()?;
        let mut w = vec![TAG];
        for x in it {
            w.push(u32::from_str_radix(x, 16).ok()?);
        }
        let mut c = Self::from_words(&w)?;
        c.min_confidence = conf.clamp(0.0, 1.0);
        Some(c)
    }
}

fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}
