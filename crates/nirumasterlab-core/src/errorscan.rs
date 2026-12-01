//! An error scan of a stereo signal (a mix or a master): clicks,
//! dropouts, DC offset, unexpected silence, phase problems, inter-sample
//! peaks and clipping, as a list of findings with their times.
//!
//! The detectors:
//!
//! * Clicks: per channel, the forward prediction error of a 16th order
//!   linear predictor (one per block of 1024 samples, from the Hann
//!   windowed autocorrelation of the 2048 samples around it,
//!   Levinson-Durbin), as in NIRUSAMPLE's de-clicker. A sample is an
//!   outlier when its error exceeds `click_sensitivity` times the local
//!   error level (the mean absolute error of 256-sample sub-blocks, the
//!   largest of five neighbours, so a drum hit raises its own threshold
//!   and a click does not) and `click_floor_db`. Outliers within 20
//!   samples form one event, which counts as a click only when it is
//!   short (the predictor order plus 1 ms): a burst of noise is music.
//!   Clicks at the edges of dropouts, silences and clipped runs are
//!   left out (those are reported as what they are).
//! * Dropouts: runs of samples at or below `dropout_level_db` (digital
//!   zero or nearly so) of at least `dropout_min_ms` and shorter than
//!   `silence_min_secs`, with music (RMS over 20 ms above `context_db`)
//!   right before and right after, in one channel or both.
//! * DC: the mean of each channel over the whole signal above `dc_db`,
//!   and (when the whole signal is clean) over 2 s windows above
//!   `dc_window_db`.
//! * Silence: 10 ms windows whose RMS (louder channel) is below
//!   `silence_db`, in runs of at least `silence_min_secs` that do not
//!   touch the start or the end.
//! * Phase: the whole-signal correlation at or below `inverted_corr`
//!   (one channel's polarity inverted), else 400 ms windows (100 ms
//!   apart) where both channels are above `phase_min_db` and the
//!   correlation is below `phase_corr`; the edges are refined to 10 ms.
//! * Inter-sample peaks: the 4x true peak (BS.1770, `truepeak.rs`) of
//!   each sample interval above `isp_ceiling_db`. Blocks whose samples
//!   are too low for any interpolated point to exceed the ceiling (the
//!   largest sample times the interpolator's largest sum of absolute
//!   coefficients) are skipped, which makes quiet material cheap.
//! * Clipping: runs of `clip_run` or more samples at or above
//!   `analysis::CLIP_LEVEL` (-0.01 dBFS).
//!
//! Findings of the same kind closer than `merge_secs` merge into one
//! (a channel of `None` when both channels take part). At most
//! `max_per_kind` findings of a kind are kept (the strongest); the rest
//! are summed up in one more finding "and N more".
//!
//! Speed: about 300 times real time for 48 kHz stereo on one thread
//! in release for loud, dense material (measured in the tests with
//! thread CPU time); the channels and the detectors run on up to five
//! threads.
use crate::analysis::CLIP_LEVEL;
use crate::truepeak::{self, METER_PHASES, TAPS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKind {
    Click,
    Dropout,
    Dc,
    Silence,
    Phase,
    InterSamplePeak,
    Clipping,
}

impl FindingKind {
    /// A plain name ("click", "inter-sample peak").
    pub fn name(self) -> &'static str {
        match self {
            FindingKind::Click => "click",
            FindingKind::Dropout => "dropout",
            FindingKind::Dc => "DC offset",
            FindingKind::Silence => "silence",
            FindingKind::Phase => "phase problem",
            FindingKind::InterSamplePeak => "inter-sample peak",
            FindingKind::Clipping => "clipping",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: FindingKind,
    /// Seconds from the start.
    pub start: f64,
    pub end: f64,
    /// 0 left, 1 right, None both (or not per channel).
    pub channel: Option<usize>,
    /// The level of the problem (dB): clicks the size of the error
    /// (dBFS), dropouts and silence the level around or inside them
    /// (dBFS), DC the offset (dBFS), phase the side level relative to
    /// the mid, inter-sample peaks the true peak (dBTP), clipping the
    /// sample peak (dBFS).
    pub level_db: f32,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScanOptions {
    /// A click's prediction error over the local error level (times).
    pub click_sensitivity: f32,
    /// Prediction errors below this never count as clicks (dBFS).
    pub click_floor_db: f32,
    pub dropout_min_ms: f32,
    /// Samples at or below this count as (near) digital zero (dBFS).
    pub dropout_level_db: f32,
    /// The music around a dropout is louder than this (dBFS RMS).
    pub context_db: f32,
    /// Whole-signal DC above this is reported (dBFS).
    pub dc_db: f32,
    /// DC in 2 s windows above this is reported (dBFS).
    pub dc_window_db: f32,
    /// Silence: below this (dBFS RMS) ...
    pub silence_db: f32,
    /// ... for at least this long (s), not at the start or end.
    pub silence_min_secs: f32,
    /// Windows with a correlation below this are reported.
    pub phase_corr: f32,
    /// Both channels above this (dBFS RMS) for a window to count.
    pub phase_min_db: f32,
    /// The whole signal's correlation at or below this: a channel's
    /// polarity is inverted.
    pub inverted_corr: f32,
    /// True peaks above this are reported (dBTP).
    pub isp_ceiling_db: f32,
    /// Samples at full scale in a row that count as clipping.
    pub clip_run: usize,
    /// Findings of a kind closer than this merge (s).
    pub merge_secs: f64,
    pub max_per_kind: usize,
    /// Threads to use: 0 picks (up to five), 1 runs everything on the
    /// calling thread.
    pub threads: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            click_sensitivity: 10.0,
            click_floor_db: -70.0,
            dropout_min_ms: 2.0,
            dropout_level_db: -100.0,
            context_db: -50.0,
            dc_db: -45.0,
            dc_window_db: -40.0,
            silence_db: -65.0,
            silence_min_secs: 1.0,
            phase_corr: -0.3,
            phase_min_db: -40.0,
            inverted_corr: -0.9,
            isp_ceiling_db: 0.0,
            clip_run: 3,
            merge_secs: 0.05,
            max_per_kind: 20,
            threads: 0,
        }
    }
}

/// A raw detection in samples (end exclusive).
#[derive(Clone, Copy, Debug)]
struct Ev {
    kind: FindingKind,
    start: usize,
    end: usize,
    ch: Option<usize>,
    level_db: f32,
    /// Kind specific: clicks dB over the local level, phase the lowest
    /// correlation, DC the signed offset.
    aux: f32,
    count: usize,
}

impl Ev {
    fn new(kind: FindingKind, start: usize, end: usize, ch: Option<usize>, level_db: f32) -> Ev {
        Ev {
            kind,
            start,
            end,
            ch,
            level_db,
            aux: 0.0,
            count: 1,
        }
    }
}

fn db(x: f64) -> f32 {
    if x <= 1e-15 {
        -300.0
    } else {
        (20.0 * x.log10()) as f32
    }
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

// ---- clicks ---------------------------------------------------------

const ORDER: usize = 16;
const BLOCK: usize = 1024;
const SUB: usize = 256;
const JOIN: usize = 20;

/// The autocorrelation of `x` at lags 0..=ORDER, in eight lanes so it
/// vectorises.
fn autocorr(x: &[f32], r: &mut [f64; ORDER + 1]) {
    let n = x.len();
    for lag in 0..=ORDER {
        let mut acc = [0.0f32; 8];
        let a = &x[lag..];
        let b = &x[..n - lag];
        let mut ca = a.chunks_exact(8);
        let mut cb = b.chunks_exact(8);
        for (u, v) in (&mut ca).zip(&mut cb) {
            for k in 0..8 {
                acc[k] += u[k] * v[k];
            }
        }
        let mut s: f64 = acc.iter().map(|v| *v as f64).sum();
        for (u, v) in ca.remainder().iter().zip(cb.remainder()) {
            s += (*u * *v) as f64;
        }
        r[lag] = s;
    }
}

/// Predictor coefficients (Levinson-Durbin): x[n] ~ sum a[k] x[n - k].
fn levinson(r: &[f64; ORDER + 1]) -> [f32; ORDER + 1] {
    let mut a = [0.0f64; ORDER + 1];
    let mut e = r[0];
    let mut out = [0.0f32; ORDER + 1];
    if !(e > 0.0 && e.is_finite()) {
        return out;
    }
    let mut prev = [0.0f64; ORDER + 1];
    for i in 1..=ORDER {
        let mut acc = r[i];
        for j in 1..i {
            acc -= a[j] * r[i - j];
        }
        let k = acc / e;
        if !k.is_finite() || k.abs() >= 1.0 {
            break;
        }
        prev[..i].copy_from_slice(&a[..i]);
        a[i] = k;
        for j in 1..i {
            a[j] = prev[j] - k * prev[i - j];
        }
        e *= 1.0 - k * k;
        if e <= 0.0 {
            break;
        }
    }
    for k in 0..=ORDER {
        out[k] = a[k] as f32;
    }
    out
}

/// The absolute forward prediction error of a channel.
fn residual(x: &[f32]) -> Vec<f32> {
    let n = x.len();
    let mut e = vec![0.0f32; n];
    if n < 2 * BLOCK {
        return e;
    }
    let win: Vec<f32> = niruaudio::dsp::fft::hann(2 * BLOCK);
    let mut seg = vec![0.0f32; 2 * BLOCK];
    let mut r = [0.0f64; ORDER + 1];
    for b in 0..n.div_ceil(BLOCK) {
        let s = (b * BLOCK).max(ORDER);
        let end = ((b + 1) * BLOCK).min(n);
        if s >= end {
            continue;
        }
        let from = (b * BLOCK) as isize - (BLOCK / 2) as isize;
        let mut any = false;
        for (i, v) in seg.iter_mut().enumerate() {
            let t = from + i as isize;
            *v = if t >= 0 && (t as usize) < n {
                x[t as usize] * win[i]
            } else {
                0.0
            };
            any |= *v != 0.0;
        }
        if !any {
            continue;
        }
        autocorr(&seg, &mut r);
        r[0] *= 1.0 + 1e-4;
        let a = levinson(&r);
        let eb = &mut e[s..end];
        eb.copy_from_slice(&x[s..end]);
        for k in 1..=ORDER {
            let c = a[k];
            if c == 0.0 {
                continue;
            }
            for (ei, xi) in eb.iter_mut().zip(&x[s - k..end - k]) {
                *ei -= c * xi;
            }
        }
        for v in eb.iter_mut() {
            *v = v.abs();
        }
    }
    e
}

fn clicks(x: &[f32], ch: usize, rate: f32, o: &ScanOptions) -> Vec<Ev> {
    let n = x.len();
    let e = residual(x);
    if n < 2 * BLOCK {
        return Vec::new();
    }
    let ns = n.div_ceil(SUB);
    let mean: Vec<f32> = (0..ns)
        .map(|s| {
            let v = &e[s * SUB..((s + 1) * SUB).min(n)];
            v.iter().sum::<f32>() / v.len() as f32
        })
        .collect();
    let floor = gain(o.click_floor_db);
    let local: Vec<f32> = (0..ns)
        .map(|s| {
            let lo = s.saturating_sub(2);
            let hi = (s + 2).min(ns - 1);
            mean[lo..=hi].iter().fold(0.0f32, |m, v| m.max(*v))
        })
        .collect();
    let thr: Vec<f32> = local
        .iter()
        .map(|l| (o.click_sensitivity * l).max(floor))
        .collect();
    let max_span = ORDER + (rate * 0.001) as usize;
    let mut out = Vec::new();
    let mut i = ORDER;
    while i < n {
        if e[i] <= thr[i / SUB] {
            i += 1;
            continue;
        }
        let first = i;
        let mut last = i;
        let mut peak = e[i];
        let mut j = i + 1;
        while j < n && j <= last + JOIN {
            if e[j] > thr[j / SUB] {
                last = j;
                peak = peak.max(e[j]);
            }
            j += 1;
        }
        if last - first < max_span {
            let mut ev = Ev::new(
                FindingKind::Click,
                first,
                last + 1,
                Some(ch),
                db(peak as f64),
            );
            ev.aux = db((peak / local[first / SUB].max(1e-12)) as f64);
            out.push(ev);
        }
        i = j;
    }
    out
}

// ---- runs: clipping and dropouts -------------------------------------

fn clipping(x: &[f32], ch: usize, o: &ScanOptions) -> Vec<Ev> {
    let mut out = Vec::new();
    let mut i = 0;
    let n = x.len();
    while i < n {
        if x[i].abs() < CLIP_LEVEL {
            i += 1;
            continue;
        }
        let s = i;
        let mut pk = 0.0f32;
        while i < n && x[i].abs() >= CLIP_LEVEL {
            pk = pk.max(x[i].abs());
            i += 1;
        }
        if i - s >= o.clip_run.max(1) {
            let mut ev = Ev::new(FindingKind::Clipping, s, i, Some(ch), db(pk as f64));
            ev.aux = (i - s) as f32;
            out.push(ev);
        }
    }
    out
}

fn rms_db(x: &[f32]) -> f32 {
    if x.is_empty() {
        return -300.0;
    }
    let ms = x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64;
    db(ms.sqrt())
}

fn dropouts(x: &[f32], ch: usize, rate: f32, o: &ScanOptions) -> Vec<Ev> {
    let n = x.len();
    let near = gain(o.dropout_level_db);
    let min = ((o.dropout_min_ms * 0.001 * rate) as usize).max(1);
    let max = (o.silence_min_secs * rate) as usize;
    let ctx = ((0.02 * rate) as usize).max(1);
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if x[i].abs() > near {
            i += 1;
            continue;
        }
        let s = i;
        while i < n && x[i].abs() <= near {
            i += 1;
        }
        let len = i - s;
        if len < min || len >= max || s < ctx || i + ctx > n {
            continue;
        }
        let before = rms_db(&x[s - ctx..s]);
        let after = rms_db(&x[i..i + ctx]);
        if before > o.context_db && after > o.context_db {
            let mut ev = Ev::new(FindingKind::Dropout, s, i, Some(ch), before.max(after));
            ev.aux = len as f32;
            out.push(ev);
        }
    }
    out
}

// ---- inter-sample peaks ----------------------------------------------

fn inter_sample_peaks(x: &[f32], ch: usize, o: &ScanOptions) -> Vec<Ev> {
    let table = truepeak::interp_table();
    let c = gain(o.isp_ceiling_db);
    // The most any 4x point can be, per unit of the largest sample.
    let l1 = METER_PHASES
        .iter()
        .map(|&j| table[j].iter().map(|v| v.abs()).sum::<f32>())
        .fold(1.0f32, f32::max);
    let p = truepeak::padded(x);
    let total = truepeak::intervals(p.len());
    let mut out: Vec<Ev> = Vec::new();
    let step = 1024;
    let mut from = 0;
    while from < total {
        let to = (from + step).min(total);
        let m = p[from..(to + TAPS).min(p.len())]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        if m * l1 > c {
            truepeak::scan(&table, &p, from, to, |i, v| {
                if v > c {
                    // Interval i follows original sample i + K - 1 - TAPS.
                    let s = (i + truepeak::K).saturating_sub(TAPS + 1).min(x.len());
                    match out.last_mut() {
                        Some(ev) if ev.end + 1 >= s => {
                            ev.end = s + 1;
                            ev.level_db = ev.level_db.max(db(v as f64));
                        }
                        _ => out.push(Ev::new(
                            FindingKind::InterSamplePeak,
                            s,
                            s + 1,
                            Some(ch),
                            db(v as f64),
                        )),
                    }
                }
            });
        }
        from = to;
    }
    out
}

// ---- stereo detectors: DC, silence, phase ----------------------------

fn dc(l: &[f32], r: &[f32], rate: f32, o: &ScanOptions) -> Vec<Ev> {
    let n = l.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let win = ((2.0 * rate) as usize).max(1).min(n);
    let hop = (win / 2).max(1);
    for (ch, x) in [l, r].iter().enumerate() {
        let mut wins = Vec::new();
        let mut s = 0;
        loop {
            let e = (s + win).min(n);
            let m = x[s..e].iter().map(|v| *v as f64).sum::<f64>() / (e - s) as f64;
            if db(m.abs()) > o.dc_window_db {
                let mut ev = Ev::new(FindingKind::Dc, s, e, Some(ch), db(m.abs()));
                ev.aux = m as f32;
                wins.push(ev);
            }
            if e == n {
                break;
            }
            s += hop;
        }
        let covered: usize = merge(wins.clone(), 0).iter().map(|e| e.end - e.start).sum();
        let mean = x.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
        // An offset over (most of) the whole signal is one finding; an
        // offset in a part of it is reported where it is.
        if db(mean.abs()) > o.dc_db && (wins.is_empty() || covered * 5 >= n * 4) {
            let mut ev = Ev::new(FindingKind::Dc, 0, n, Some(ch), db(mean.abs()));
            ev.aux = mean as f32;
            out.push(ev);
        } else {
            out.extend(wins);
        }
    }
    out
}

fn silence(l: &[f32], r: &[f32], rate: f32, o: &ScanOptions) -> Vec<Ev> {
    let n = l.len();
    let w = ((0.01 * rate) as usize).max(1);
    let nw = n / w;
    let thr = 10f64.powf(o.silence_db as f64 / 10.0);
    let quiet: Vec<(bool, f64)> = (0..nw)
        .map(|k| {
            let a = &l[k * w..(k + 1) * w];
            let b = &r[k * w..(k + 1) * w];
            let ms = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / w as f64;
            let m = ms(a).max(ms(b));
            (m < thr, m)
        })
        .collect();
    let min_w = ((o.silence_min_secs * rate) as usize).div_ceil(w);
    let mut out = Vec::new();
    let mut k = 0;
    while k < nw {
        if !quiet[k].0 {
            k += 1;
            continue;
        }
        let s = k;
        let mut e_sum = 0.0;
        while k < nw && quiet[k].0 {
            e_sum += quiet[k].1;
            k += 1;
        }
        // Not at the start, not at the end (the last partial window
        // counts as the end).
        if s == 0 || k >= nw || k - s < min_w {
            continue;
        }
        let lvl = db((e_sum / (k - s) as f64).sqrt());
        out.push(Ev::new(FindingKind::Silence, s * w, k * w, None, lvl));
    }
    out
}

struct Sums {
    ll: f64,
    rr: f64,
    lr: f64,
}

fn sums(l: &[f32], r: &[f32]) -> Sums {
    let (mut ll, mut rr, mut lr) = (0.0f64, 0.0f64, 0.0f64);
    for (a, b) in l.iter().zip(r) {
        let (a, b) = (*a as f64, *b as f64);
        ll += a * a;
        rr += b * b;
        lr += a * b;
    }
    Sums { ll, rr, lr }
}

fn corr(s: &Sums) -> f64 {
    let d = (s.ll * s.rr).sqrt();
    if d > 1e-30 {
        (s.lr / d).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Side relative to mid (dB) from the sums.
fn side_to_mid(s: &Sums) -> f32 {
    let mid = s.ll + s.rr + 2.0 * s.lr;
    let side = s.ll + s.rr - 2.0 * s.lr;
    if mid <= 1e-30 {
        60.0
    } else {
        (10.0 * (side.max(1e-30) / mid).log10()) as f32
    }
}

fn phase(l: &[f32], r: &[f32], rate: f32, o: &ScanOptions) -> Vec<Ev> {
    let n = l.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let whole = sums(l, r);
    let floor = 10f64.powf(o.phase_min_db as f64 / 10.0) * n as f64;
    let c = corr(&whole);
    if whole.ll > floor && whole.rr > floor && c <= o.inverted_corr as f64 {
        let mut ev = Ev::new(FindingKind::Phase, 0, n, None, side_to_mid(&whole));
        ev.aux = c as f32;
        out.push(ev);
        return out;
    }
    // 10 ms blocks, summed into 400 ms windows 100 ms apart.
    let b = ((0.01 * rate) as usize).max(1);
    let nb = n / b;
    let blocks: Vec<Sums> = (0..nb)
        .map(|k| sums(&l[k * b..(k + 1) * b], &r[k * b..(k + 1) * b]))
        .collect();
    let wb = 40;
    let hop = 10;
    let wfloor = 10f64.powf(o.phase_min_db as f64 / 10.0) * (wb * b) as f64;
    let bfloor = 10f64.powf(o.phase_min_db as f64 / 10.0) * b as f64;
    let mut k = 0;
    let mut flagged: Vec<(usize, usize)> = Vec::new();
    while k + wb <= nb {
        let mut s = Sums {
            ll: 0.0,
            rr: 0.0,
            lr: 0.0,
        };
        for bl in &blocks[k..k + wb] {
            s.ll += bl.ll;
            s.rr += bl.rr;
            s.lr += bl.lr;
        }
        if s.ll > wfloor && s.rr > wfloor && corr(&s) < o.phase_corr as f64 {
            match flagged.last_mut() {
                Some(f) if f.1 >= k => f.1 = k + wb,
                _ => flagged.push((k, k + wb)),
            }
        }
        k += hop;
    }
    for (a, z) in flagged {
        // Refine to the 10 ms blocks that are out of phase themselves.
        let bad = |bl: &Sums| bl.ll > bfloor && bl.rr > bfloor && corr(bl) < o.phase_corr as f64;
        let Some(first) = (a..z).find(|&k| bad(&blocks[k])) else {
            continue;
        };
        let last = (a..z).rev().find(|&k| bad(&blocks[k])).unwrap_or(first);
        let mut s = Sums {
            ll: 0.0,
            rr: 0.0,
            lr: 0.0,
        };
        for bl in &blocks[first..=last] {
            s.ll += bl.ll;
            s.rr += bl.rr;
            s.lr += bl.lr;
        }
        let mut ev = Ev::new(
            FindingKind::Phase,
            first * b,
            (last + 1) * b,
            None,
            side_to_mid(&s),
        );
        ev.aux = corr(&s) as f32;
        out.push(ev);
    }
    out
}

// ---- putting it together ---------------------------------------------

fn detail(e: &Ev, rate: f32) -> String {
    let ms = |v: f32| v / rate * 1000.0;
    let many = |one: &str, more: &str| -> String {
        if e.count > 1 {
            format!("{} {more}", e.count)
        } else {
            one.to_string()
        }
    };
    match e.kind {
        FindingKind::Click => format!(
            "{}, {:.0} dB above the local level",
            many("a click", "clicks"),
            e.aux
        ),
        FindingKind::Dropout => format!(
            "{} ({:.1} ms of digital silence inside music)",
            many("a dropout", "dropouts"),
            ms(e.aux)
        ),
        FindingKind::Dc => format!("a DC offset of {:+.4} ({:.1} dBFS)", e.aux, e.level_db),
        FindingKind::Silence => format!(
            "{:.1} s of silence ({:.0} dBFS)",
            (e.end - e.start) as f32 / rate,
            e.level_db
        ),
        FindingKind::Phase => {
            if e.aux <= -0.9 && e.end - e.start > (5.0 * rate) as usize {
                format!(
                    "one channel's polarity looks inverted (correlation {:.2})",
                    e.aux
                )
            } else {
                format!(
                    "out of phase (correlation {:.2}, side {:+.1} dB over mid)",
                    e.aux, e.level_db
                )
            }
        }
        FindingKind::InterSamplePeak => format!(
            "{} over {:.1} dBTP, up to {:+.2} dBTP",
            many("an inter-sample peak", "inter-sample peaks"),
            0.0,
            e.level_db
        ),
        FindingKind::Clipping => format!(
            "{} ({:.0} samples at full scale)",
            many("clipped", "clipped runs"),
            e.aux
        ),
    }
}

/// Merge events of one kind (sorted by start) closer than `gap` samples.
fn merge(mut v: Vec<Ev>, gap: usize) -> Vec<Ev> {
    v.sort_by(|a, b| a.start.cmp(&b.start).then(a.end.cmp(&b.end)));
    let mut out: Vec<Ev> = Vec::with_capacity(v.len());
    for e in v {
        match out.last_mut() {
            Some(m) if e.start <= m.end + gap => {
                if m.ch != e.ch {
                    m.ch = None;
                }
                m.end = m.end.max(e.end);
                m.count += e.count;
                match e.kind {
                    // The strongest event's figure.
                    FindingKind::Click | FindingKind::Dc => {
                        if e.level_db > m.level_db {
                            m.aux = e.aux;
                        }
                    }
                    FindingKind::Phase => m.aux = m.aux.min(e.aux),
                    _ => m.aux = m.aux.max(e.aux),
                }
                m.level_db = m.level_db.max(e.level_db);
            }
            _ => out.push(e),
        }
    }
    out
}

fn overlaps(e: &Ev, zones: &[(usize, usize)]) -> bool {
    zones.iter().any(|&(a, b)| e.start < b && e.end > a)
}

/// Scan a stereo signal for errors (see the module notes). `r` may be
/// the same slice as `l` for mono.
pub fn scan(l: &[f32], r: &[f32], rate: u32, opts: &ScanOptions) -> Vec<Finding> {
    let n = l.len().min(r.len());
    let (l, r) = (&l[..n], &r[..n]);
    if n == 0 || rate == 0 {
        return Vec::new();
    }
    let sr = rate as f32;
    let o = opts;
    let threads = match o.threads {
        0 => std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1),
        t => t,
    };
    let chan = |x: &[f32], ch: usize| -> Vec<Ev> {
        let mut v = clicks(x, ch, sr, o);
        v.extend(clipping(x, ch, o));
        v.extend(dropouts(x, ch, sr, o));
        v
    };
    let stereo = || -> Vec<Ev> {
        let mut v = dc(l, r, sr, o);
        v.extend(silence(l, r, sr, o));
        v.extend(phase(l, r, sr, o));
        v
    };
    let mut evs: Vec<Ev> = if threads <= 1 {
        let mut v = chan(l, 0);
        v.extend(chan(r, 1));
        v.extend(inter_sample_peaks(l, 0, o));
        v.extend(inter_sample_peaks(r, 1, o));
        v.extend(stereo());
        v
    } else {
        std::thread::scope(|s| {
            let hs = [
                s.spawn(|| chan(l, 0)),
                s.spawn(|| chan(r, 1)),
                s.spawn(|| inter_sample_peaks(l, 0, o)),
                s.spawn(|| inter_sample_peaks(r, 1, o)),
            ];
            let mut v = stereo();
            for h in hs {
                v.extend(h.join().expect("error scan thread"));
            }
            v
        })
    };
    // Clicks at the edges of what is reported as something else.
    let pad = (0.005 * sr) as usize;
    let zones: Vec<(usize, usize)> = evs
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                FindingKind::Dropout | FindingKind::Silence | FindingKind::Clipping
            )
        })
        .map(|e| (e.start.saturating_sub(pad), e.end + pad))
        .collect();
    evs.retain(|e| e.kind != FindingKind::Click || !overlaps(e, &zones));
    let gap = (o.merge_secs * rate as f64) as usize;
    let kinds = [
        FindingKind::Click,
        FindingKind::Dropout,
        FindingKind::Dc,
        FindingKind::Silence,
        FindingKind::Phase,
        FindingKind::InterSamplePeak,
        FindingKind::Clipping,
    ];
    let to_finding = |e: &Ev| Finding {
        kind: e.kind,
        start: e.start as f64 / rate as f64,
        end: e.end as f64 / rate as f64,
        channel: e.ch,
        level_db: e.level_db,
        detail: detail(e, sr),
    };
    let mut out = Vec::new();
    for k in kinds {
        let mine: Vec<Ev> = evs.iter().filter(|e| e.kind == k).copied().collect();
        let mut merged = merge(mine, gap);
        let cap = o.max_per_kind.max(1);
        if merged.len() > cap {
            // Keep the strongest; the rest become one summary.
            merged.sort_by(|a, b| b.level_db.total_cmp(&a.level_db));
            let rest = merged.split_off(cap);
            let s = rest.iter().map(|e| e.start).min().unwrap_or(0);
            let e = rest.iter().map(|e| e.end).max().unwrap_or(0);
            let lvl = rest.iter().fold(-300.0f32, |m, e| m.max(e.level_db));
            out.push(Finding {
                kind: k,
                start: s as f64 / rate as f64,
                end: e as f64 / rate as f64,
                channel: None,
                level_db: lvl,
                detail: format!("and {} more {} findings", rest.len(), k.name()),
            });
        }
        out.extend(merged.iter().map(to_finding));
    }
    out.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then(a.kind.cmp(&b.kind))
            .then(a.end.total_cmp(&b.end))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::Noise;
    use std::f32::consts::TAU;

    const SR: u32 = 48000;

    fn thread_cpu_secs() -> f64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a valid out pointer for clock_gettime.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }

    fn at(t: f64) -> usize {
        (t * SR as f64) as usize
    }

    /// Music-like: a bass and chord tones with a slow swell, low-passed
    /// noise (a guitar bed), a decaying kick every half second and a
    /// little hiss; the channels related but not equal. Peaks about
    /// -10 dBFS.
    fn music(secs: f32, seed: u32) -> (Vec<f32>, Vec<f32>) {
        let n = (secs * SR as f32) as usize;
        let sr = SR as f32;
        let mut nz = Noise::new(seed);
        let (mut lp1, mut lp2) = (0.0f32, 0.0f32);
        let a = (-TAU * 1500.0 / sr).exp();
        let mut l = Vec::with_capacity(n);
        let mut r = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sr;
            let swell = 0.7 + 0.3 * (TAU * 0.13 * t).sin();
            let tones = 0.06 * (TAU * 55.0 * t).sin()
                + 0.03 * (TAU * 110.0 * t + 0.4).sin()
                + 0.02 * (TAU * 164.8 * t).sin()
                + 0.015 * (TAU * 440.0 * t + 0.2 * (TAU * 5.0 * t).sin()).sin();
            let b = t % 0.5;
            let kick = 0.08 * (TAU * 60.0 * b).sin() * (-b * 12.0).exp();
            let w1 = nz.next();
            let w2 = nz.next();
            lp1 = a * lp1 + (1.0 - a) * w1;
            lp2 = a * lp2 + (1.0 - a) * w2;
            let hiss = 0.002 * nz.next();
            l.push(swell * (tones + 0.25 * lp1 + 0.1 * lp2) + kick + hiss);
            r.push(swell * (0.9 * tones + 0.1 * lp1 + 0.25 * lp2) + kick + hiss);
        }
        (l, r)
    }

    /// Dense, heavily limited metal-like material: the test mix through
    /// the Death Metal Modern preset as the golden test runs it.
    fn metal(secs: f32) -> (Vec<f32>, Vec<f32>) {
        use crate::chain::{Chain, Profile, Settings, TrackTone};
        let p = crate::presets::factory()
            .into_iter()
            .find(|p| p.name == "Death Metal Modern")
            .expect("preset");
        let (mut l, mut r) = crate::presets::test_mix(SR as f32, secs);
        let drive = p.values[crate::params::LOUDNESS] + 22.0;
        let s = Settings::new(
            &p.values,
            Profile::Master,
            &TrackTone::default(),
            0.0,
            drive,
        );
        let mut c = Chain::new(SR as f32);
        c.prepare(&s);
        for (x, y) in l
            .chunks_mut(crate::chain::MAX_BLOCK)
            .zip(r.chunks_mut(crate::chain::MAX_BLOCK))
        {
            c.process(&s, x, y);
        }
        // The chain's delay: drop the leading silence it adds.
        let lat = c.latency();
        (l[lat..].to_vec(), r[lat..].to_vec())
    }

    /// A quiet, wide ambient piece with long fades from and to digital
    /// silence.
    fn ambient(secs: f32) -> (Vec<f32>, Vec<f32>) {
        let n = (secs * SR as f32) as usize;
        let sr = SR as f32;
        let mut nz = Noise::new(77);
        let (mut a1, mut a2, mut c1) = (0.0f32, 0.0f32, 0.0f32);
        let k = (-TAU * 400.0 / sr).exp();
        let (fade_in, fade_out) = (8.0f32, 10.0f32);
        let (lead, tail) = (1.0f32, 1.0f32);
        let mut l = Vec::with_capacity(n);
        let mut r = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sr;
            let g = if t < lead || t > secs - tail {
                0.0
            } else if t < lead + fade_in {
                ((t - lead) / fade_in).powi(2)
            } else if t > secs - tail - fade_out {
                ((secs - tail - t) / fade_out).powi(2)
            } else {
                1.0
            };
            a1 = k * a1 + (1.0 - k) * nz.next();
            a2 = k * a2 + (1.0 - k) * nz.next();
            c1 = k * c1 + (1.0 - k) * nz.next();
            let pad = 0.012 * (TAU * 55.0 * t + 0.5 * (TAU * 0.05 * t).sin()).sin()
                + 0.008 * (TAU * 82.4 * t).sin() * (0.6 + 0.4 * (TAU * 0.07 * t).sin());
            l.push(g * (pad + 0.15 * c1 + 0.2 * a1));
            r.push(g * (pad * 0.8 + 0.15 * c1 + 0.2 * a2));
        }
        (l, r)
    }

    fn opts1() -> ScanOptions {
        ScanOptions {
            threads: 1,
            ..Default::default()
        }
    }

    fn show(f: &[Finding]) -> String {
        f.iter()
            .map(|x| {
                format!(
                    "{:?} {:.4}-{:.4} ch {:?} {:.1} dB: {}",
                    x.kind, x.start, x.end, x.channel, x.level_db, x.detail
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One finding of `kind` starting within 10 ms of `t` (or covering
    /// it), and nothing else but the `allowed` kinds near `t`.
    fn expect(f: &[Finding], kind: FindingKind, t: f64, allowed: &[FindingKind]) -> Finding {
        let hit = f
            .iter()
            .find(|x| {
                x.kind == kind && ((x.start - t).abs() <= 0.01 || (x.start <= t && x.end >= t))
            })
            .unwrap_or_else(|| panic!("no {kind:?} at {t}:\n{}", show(f)));
        for x in f {
            let near = x.start <= t + 0.05 && x.end >= t - 0.05;
            assert!(
                x.kind == kind || (allowed.contains(&x.kind) && near),
                "unexpected at {t}:\n{}",
                show(f)
            );
        }
        hit.clone()
    }

    #[test]
    fn errorscan_clean_material_has_no_findings() {
        let (l, r) = music(12.0, 1);
        let f = scan(&l, &r, SR, &opts1());
        assert!(f.is_empty(), "music:\n{}", show(&f));
        let (l, r) = ambient(40.0);
        let f = scan(&l, &r, SR, &opts1());
        assert!(f.is_empty(), "ambient:\n{}", show(&f));
        let (l, r) = metal(12.0);
        let tp = crate::truepeak::true_peak_db(&l, &r);
        let lufs = crate::offline::integrated(&l, &r, SR);
        eprintln!("metal: {lufs:.1} LUFS, {tp:.2} dBTP");
        assert!(lufs > -10.0, "not loud: {lufs}");
        let f = scan(&l, &r, SR, &ScanOptions::default());
        assert!(f.is_empty(), "metal:\n{}", show(&f));
    }

    #[test]
    fn errorscan_finds_a_click() {
        let (mut l, r) = music(8.0, 2);
        let i = at(3.0);
        l[i] += 0.4;
        l[i + 1] -= 0.3;
        l[i + 2] += 0.2;
        let f = scan(&l, &r, SR, &opts1());
        let c = expect(&f, FindingKind::Click, 3.0, &[]);
        assert_eq!(c.channel, Some(0));
        // A single-sample click on the right, quieter.
        let (l, mut r) = music(8.0, 3);
        r[at(5.5)] += 0.1;
        let f = scan(&l, &r, SR, &opts1());
        let c = expect(&f, FindingKind::Click, 5.5, &[]);
        assert_eq!(c.channel, Some(1));
    }

    #[test]
    fn errorscan_finds_dropouts() {
        let (mut l, mut r) = music(10.0, 4);
        for i in at(5.0)..at(5.010) {
            l[i] = 0.0;
            r[i] = 0.0;
        }
        let f = scan(&l, &r, SR, &opts1());
        let d = expect(&f, FindingKind::Dropout, 5.0, &[]);
        assert_eq!(d.channel, None);
        assert!((d.end - 5.010).abs() < 0.002, "{}", d.end);
        // One channel, 5 ms.
        let (l, mut r) = music(10.0, 5);
        for v in &mut r[at(7.0)..at(7.005)] {
            *v = 0.0;
        }
        let f = scan(&l, &r, SR, &opts1());
        let d = expect(&f, FindingKind::Dropout, 7.0, &[]);
        assert_eq!(d.channel, Some(1));
        // Shorter than 2 ms is not reported.
        let (mut l, r) = music(6.0, 6);
        for v in &mut l[at(3.0)..at(3.0) + 40] {
            *v = 0.0;
        }
        let f = scan(&l, &r, SR, &opts1());
        assert!(
            f.iter().all(|x| x.kind != FindingKind::Dropout),
            "{}",
            show(&f)
        );
    }

    #[test]
    fn errorscan_finds_dc() {
        let (mut l, r) = music(12.0, 7);
        for v in &mut l[at(4.0)..at(8.0)] {
            *v += 0.03;
        }
        let f = scan(&l, &r, SR, &opts1());
        let d = expect(&f, FindingKind::Dc, 4.0, &[]);
        assert_eq!(d.channel, Some(0));
        assert!(d.end >= 7.9 && d.end <= 9.1, "{}", show(&f));
        let (l, mut r) = music(12.0, 8);
        for v in r.iter_mut() {
            *v += 0.008;
        }
        let f = scan(&l, &r, SR, &opts1());
        let d = expect(&f, FindingKind::Dc, 0.0, &[]);
        assert_eq!(d.channel, Some(1));
        assert!((d.end - 12.0).abs() < 1e-6, "{}", show(&f));
        assert!((d.level_db + 41.9).abs() < 0.6, "{}", d.level_db);
    }

    #[test]
    fn errorscan_finds_silence_but_not_at_the_ends() {
        let (mut l, mut r) = music(12.0, 9);
        for i in at(4.0)..at(6.0) {
            l[i] = 0.0;
            r[i] = 0.0;
        }
        // Leading and trailing silence are fine.
        for i in 0..at(1.5) {
            l[i] = 0.0;
            r[i] = 0.0;
        }
        let n = l.len();
        for i in n - at(2.0)..n {
            l[i] = 0.0;
            r[i] = 0.0;
        }
        let f = scan(&l, &r, SR, &opts1());
        let s = expect(&f, FindingKind::Silence, 4.0, &[]);
        assert!((s.end - 6.0).abs() <= 0.01, "{}", s.end);
        assert_eq!(f.len(), 1, "{}", show(&f));
    }

    #[test]
    fn errorscan_finds_phase_problems() {
        let (l, mut r) = music(12.0, 10);
        for i in at(6.0)..at(7.0) {
            r[i] = -l[i];
        }
        let f = scan(&l, &r, SR, &opts1());
        let p = expect(&f, FindingKind::Phase, 6.0, &[]);
        assert!((p.end - 7.0).abs() <= 0.02, "{}", show(&f));
        // A whole channel inverted.
        let (l, r) = music(12.0, 11);
        let r: Vec<f32> = r.iter().map(|v| -v).collect();
        let l2: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.2 * a - 0.8 * b).collect();
        let f = scan(&l2, &r, SR, &opts1());
        let p = expect(&f, FindingKind::Phase, 0.0, &[]);
        assert!(p.detail.contains("polarity"), "{}", p.detail);
        assert_eq!(f.len(), 1);
    }

    #[test]
    fn errorscan_finds_inter_sample_peaks_and_clipping() {
        let (mut l, r) = music(12.0, 12);
        // A quarter-rate tone at 45 degrees: samples at 0.707 of its
        // amplitude, so its true peak is 3 dB over its sample peak.
        let s = at(8.0);
        let len = at(0.03);
        for i in 0..len {
            let env = 0.5 - 0.5 * (TAU * i as f32 / len as f32).cos();
            let v = 1.1 * env * (TAU * 0.25 * i as f32 + TAU / 8.0).sin();
            l[s + i] = 0.1 * l[s + i] + v;
        }
        let sp = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(sp < CLIP_LEVEL, "{sp}");
        let f = scan(&l, &r, SR, &opts1());
        let p = expect(&f, FindingKind::InterSamplePeak, 8.015, &[]);
        assert_eq!(p.channel, Some(0));
        assert!(p.level_db > 0.3 && p.level_db < 1.2, "{}", p.level_db);
        // Clipping: a run of eight samples at full scale.
        let (l, mut r) = music(12.0, 14);
        for v in &mut r[at(9.0)..at(9.0) + 8] {
            *v = 1.0;
        }
        let f = scan(&l, &r, SR, &opts1());
        let c = expect(
            &f,
            FindingKind::Clipping,
            9.0,
            &[FindingKind::InterSamplePeak],
        );
        assert_eq!(c.channel, Some(1));
        assert!(c.detail.contains("8 samples"), "{}", c.detail);
    }

    #[test]
    fn errorscan_merges_and_caps() {
        let (mut l, r) = music(30.0, 13);
        // A crackle: clicks 20 ms apart merge into one finding.
        for k in 0..5 {
            l[at(2.0 + 0.02 * k as f64)] += 0.5;
        }
        // Many separate clicks: capped.
        for k in 0..30 {
            l[at(5.0 + 0.7 * k as f64)] += 0.3 + 0.005 * k as f32;
        }
        let o = ScanOptions {
            max_per_kind: 10,
            ..opts1()
        };
        let f = scan(&l, &r, SR, &o);
        let first = f.iter().find(|x| x.kind == FindingKind::Click).unwrap();
        // (The crackle is the strongest, so it is kept.)
        assert!((first.start - 2.0).abs() < 0.01 && first.detail.starts_with("5 clicks"));
        assert!((first.end - 2.08).abs() < 0.01, "{}", first.end);
        let clicks: Vec<&Finding> = f.iter().filter(|x| x.kind == FindingKind::Click).collect();
        assert_eq!(clicks.len(), 11, "{}", show(&f));
        let more = clicks.iter().find(|x| x.detail.starts_with("and")).unwrap();
        assert_eq!(more.detail, "and 21 more click findings");
        // Sorted by time.
        assert!(f.windows(2).all(|w| w[0].start <= w[1].start));
        // The same with threads.
        let o2 = ScanOptions { threads: 0, ..o };
        assert_eq!(scan(&l, &r, SR, &o2), f);
    }

    #[test]
    fn errorscan_is_fast() {
        let (l, r) = metal(20.0);
        let secs = l.len() as f64 / SR as f64;
        let t0 = thread_cpu_secs();
        let f = scan(&l, &r, SR, &opts1());
        let cpu = thread_cpu_secs() - t0;
        let (ql, qr) = ambient(20.0);
        let t1 = thread_cpu_secs();
        let _ = scan(&ql, &qr, SR, &opts1());
        let cpu_q = thread_cpu_secs() - t1;
        eprintln!(
            "error scan, one thread: loud {:.0}x real time, quiet {:.0}x",
            secs / cpu,
            20.0 / cpu_q
        );
        assert!(f.is_empty(), "{}", show(&f));
        if !cfg!(debug_assertions) {
            assert!(secs / cpu >= 100.0, "{:.0}x", secs / cpu);
        }
    }
}
