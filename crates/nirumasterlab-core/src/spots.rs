//! PROBLEM SPOTS (0.60): the places in a mix that typically need a
//! mastering decision, found over time against the song's own norm, and
//! fixes that work only there.
//!
//! What is looked for (`find`), every 100 ms:
//!
//! * Lows piling up (`Boom`): the 60 to 250 Hz band against the rest of
//!   the mix (2 s windows, so a beat averages out; the edges found again
//!   with 1 s windows) standing more than 3 dB above the song's own
//!   median balance for at least a second (double kick passages that get
//!   boomy).
//! * A harsh top (`Harsh`): 2 to 6 kHz against the rest in the same way.
//! * Sibilance: 20 ms windows of 5 to 9 kHz against the body (below
//!   about 4.5 kHz) more than 6 dB over the song's 97th percentile (so
//!   hi-hats and snare hits are the norm and only bursts above them
//!   count), two or more bursts, or one of 9 dB.
//! * Out of phase (`Phase`): the correlation of 400 ms windows below
//!   -0.2, or the lows (below 200 Hz) out of phase on their own.
//! * Level jumps: the level (400 ms) more than 10 dB above the 2 s before
//!   it (not out of silence) at a loud part: the limiter clamps there.
//! * Quiet passages: at least 4 s more than 18 dB below the song's loud
//!   parts (not silence, not the fades at the ends).
//! * Clipping in the mix: runs of three or more samples at the mix's own
//!   top (full scale, or the flat tops of a limiter in the mix).
//!
//! Only windows within 20 dB of the song's loud parts (the 95th
//! percentile of the level) count for the balances, so fades and quiet
//! intros do not move the norm. Spots are sorted by importance (clipping
//! and phase first, then by how much and how long), at most five of a
//! kind and twelve in all.
//!
//! The fixes (`SpotFix`, kept per track in the project and applied when
//! the track is composed, before the chain, `apply`) change only their
//! range and ramp in and out over 300 ms; everything outside is the mix
//! bit for bit. The band fixes are dynamic: the band (a zero-phase
//! filter, so nothing smears in time) is turned down only as far as it
//! stands over the song's norm, every 100 ms (20 ms for de-essing), at
//! most by the fix's amount.
use crate::analysis::butterworth4;
use crate::filters::{cascade, Coefs, Section};

/// The time step (seconds).
pub const HOP_SECS: f64 = 0.1;
/// The bands (Hz).
pub const LOW_BAND: (f32, f32) = (60.0, 250.0);
pub const HARSH_BAND: (f32, f32) = (2000.0, 6000.0);
pub const SIB_BAND: (f32, f32) = (5000.0, 9000.0);
/// The lows that must be mono for vinyl and phase (Hz).
pub const MONO_HZ: f32 = 200.0;
/// How long a fix ramps in and out (seconds).
pub const RAMP: f64 = 0.3;
/// At most this many spots of a kind, and in all.
pub const PER_KIND: usize = 5;
pub const MAX_SPOTS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SpotKind {
    Clipping,
    Phase,
    Boom,
    Harsh,
    Sibilance,
    Jump,
    Quiet,
}

impl SpotKind {
    pub const ALL: [SpotKind; 7] = [
        SpotKind::Clipping,
        SpotKind::Phase,
        SpotKind::Boom,
        SpotKind::Harsh,
        SpotKind::Sibilance,
        SpotKind::Jump,
        SpotKind::Quiet,
    ];

    /// A plain title.
    pub fn title(self) -> &'static str {
        match self {
            SpotKind::Clipping => "Clipping in the mix",
            SpotKind::Phase => "Out of phase",
            SpotKind::Boom => "Lows pile up",
            SpotKind::Harsh => "Harsh top",
            SpotKind::Sibilance => "Sibilance",
            SpotKind::Jump => "Level jump",
            SpotKind::Quiet => "Quiet passage",
        }
    }
}

/// One problem spot (seconds from the track's start).
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub kind: SpotKind,
    pub start: f64,
    pub end: f64,
    /// How much: dB over the song's norm (lows, harsh, sibilance), the
    /// jump (dB), dB below the loud parts (quiet), the lowest correlation
    /// (phase), clipped samples (clipping).
    pub value: f32,
    /// Phase: the lows (below 200 Hz) are what is out of phase.
    pub lows: bool,
    /// Importance (higher first).
    pub score: f32,
}

fn clock(s: f64) -> String {
    crate::checks::clock(s)
}

impl Spot {
    /// What it is, in plain words with how much.
    pub fn what(&self) -> String {
        let v = self.value;
        let secs = self.end - self.start;
        match self.kind {
            SpotKind::Boom => format!(
                "The lows (60 to 250 Hz) pile up: {v:.1} dB over the song's own balance for {secs:.0} s"
            ),
            SpotKind::Harsh => format!(
                "The top gets harsh (2 to 6 kHz): {v:.1} dB over the song's own balance for {secs:.0} s"
            ),
            SpotKind::Sibilance => {
                format!("Sharp S sounds (5 to 9 kHz): {v:.1} dB over the song's usual top")
            }
            SpotKind::Phase => format!(
                "{} out of phase: correlation down to {v:.2} (it thins out or vanishes in mono)",
                if self.lows { "The lows are" } else { "The stereo is" }
            ),
            SpotKind::Jump => format!("The level jumps {v:.1} dB at once: the limiter clamps here"),
            SpotKind::Quiet => format!(
                "A quiet passage, {v:.0} dB under the loud parts for {secs:.0} s: the limiter and glue work around it"
            ),
            SpotKind::Clipping => format!("{v:.0} samples clipped flat in the mix"),
        }
    }

    /// "1:12.0 to 1:31.4: The lows ...".
    pub fn line(&self) -> String {
        format!(
            "{} to {}: {}",
            clock(self.start),
            clock(self.end),
            self.what()
        )
    }

    /// The fix aimed at this spot only (None: a decision, no fix).
    pub fn fix(&self) -> Option<SpotFix> {
        let (start, end) = ((self.start - 0.25).max(0.0), self.end + 0.25);
        let v = self.value;
        let (kind, amount) = match self.kind {
            SpotKind::Boom => (FixKind::Lows, v.clamp(1.5, 6.0)),
            SpotKind::Harsh => (FixKind::Harsh, v.clamp(1.5, 5.0)),
            SpotKind::Sibilance => (FixKind::DeEss, (v - 1.0).clamp(3.0, 10.0)),
            SpotKind::Phase if self.lows => (FixKind::Mono, MONO_HZ),
            // Nearly opposite channels: one is upside down.
            SpotKind::Phase if v < -0.85 => (FixKind::Flip, 0.0),
            SpotKind::Phase => (FixKind::Narrow, if v < -0.5 { 9.0 } else { 6.0 }),
            SpotKind::Quiet => (FixKind::Gain, ((v - 12.0) * 0.5).clamp(1.5, 6.0)),
            SpotKind::Clipping => (FixKind::Restore, 50.0),
            SpotKind::Jump => return None,
        };
        Some(SpotFix {
            kind,
            start,
            end,
            amount,
        })
    }

    /// What to do, in plain words (the fix, or the decision).
    pub fn advice(&self) -> String {
        match self.fix() {
            Some(f) => f.what(),
            None => "A decision, not a fault: keep it, or ride it in the mix; Between songs: Keep the album's dynamics lets the limiter work less".into(),
        }
    }
}

/// What a spot fix does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixKind {
    /// Turn 60 to 250 Hz down where it stands over the song's norm (dB).
    Lows,
    /// The same for 2 to 6 kHz (dB).
    Harsh,
    /// The same for 5 to 9 kHz every 20 ms (dB).
    DeEss,
    /// Mono below `amount` Hz.
    Mono,
    /// The side down by `amount` dB.
    Narrow,
    /// The level by `amount` dB.
    Gain,
    /// Round flat tops again (`crate::restore`, amount 1 to 100).
    Restore,
    /// The right channel's polarity turned over (through a short ramp).
    Flip,
}

impl FixKind {
    pub const ALL: [FixKind; 8] = [
        FixKind::Lows,
        FixKind::Harsh,
        FixKind::DeEss,
        FixKind::Mono,
        FixKind::Narrow,
        FixKind::Gain,
        FixKind::Restore,
        FixKind::Flip,
    ];

    pub fn key(self) -> &'static str {
        match self {
            FixKind::Lows => "lows",
            FixKind::Harsh => "harsh",
            FixKind::DeEss => "deess",
            FixKind::Mono => "mono",
            FixKind::Narrow => "narrow",
            FixKind::Gain => "gain",
            FixKind::Restore => "restore",
            FixKind::Flip => "flip",
        }
    }
}

/// A fix that works only in its range (seconds from the track's start).
#[derive(Clone, Debug, PartialEq)]
pub struct SpotFix {
    pub kind: FixKind,
    pub start: f64,
    pub end: f64,
    pub amount: f32,
}

impl SpotFix {
    /// What it does, in plain words.
    pub fn what(&self) -> String {
        let a = self.amount;
        match self.kind {
            FixKind::Lows => format!(
                "Tame 60 to 250 Hz by up to {a:.1} dB, only here and only while the lows pile up"
            ),
            FixKind::Harsh => {
                format!(
                    "Soften 2 to 6 kHz by up to {a:.1} dB, only here and only while it is harsh"
                )
            }
            FixKind::DeEss => format!("De-ess harder here (up to {a:.1} dB on the S sounds)"),
            FixKind::Mono => format!("Mono below {a:.0} Hz here"),
            FixKind::Narrow => format!("Narrow the stereo here (the side {a:.1} dB down)"),
            FixKind::Gain => format!("Lift this passage {a:+.1} dB"),
            FixKind::Restore => "Round the clipped peaks again here (Restore)".into(),
            FixKind::Flip => {
                "Turn the right channel's polarity over here (it is upside down)".into()
            }
        }
    }

    /// The button's words ("Tame lows -4.0 dB").
    pub fn label(&self) -> String {
        let a = self.amount;
        match self.kind {
            FixKind::Lows => format!("Tame lows -{a:.1} dB here"),
            FixKind::Harsh => format!("Soften top -{a:.1} dB here"),
            FixKind::DeEss => format!("De-ess -{a:.1} dB here"),
            FixKind::Mono => format!("Mono below {a:.0} Hz here"),
            FixKind::Narrow => format!("Narrow -{a:.1} dB here"),
            FixKind::Gain => format!("Lift {a:+.1} dB here"),
            FixKind::Restore => "Restore peaks here".into(),
            FixKind::Flip => "Flip polarity here".into(),
        }
    }

    /// With its range: "Tame lows -4.0 dB here, 1:12.0 to 1:31.4".
    pub fn line(&self) -> String {
        format!(
            "{}, {} to {}",
            self.label(),
            clock(self.start),
            clock(self.end)
        )
    }

    /// For the project file: "lows 72.25 91.65 4".
    pub fn to_text(&self) -> String {
        format!(
            "{} {} {} {}",
            self.kind.key(),
            crate::toml::num(self.start),
            crate::toml::num(self.end),
            crate::toml::num(self.amount as f64)
        )
    }

    pub fn parse(s: &str) -> Option<SpotFix> {
        let mut it = s.split_whitespace();
        let k = it.next()?;
        let kind = FixKind::ALL.into_iter().find(|x| x.key() == k)?;
        let start: f64 = it.next()?.parse().ok()?;
        let end: f64 = it.next()?.parse().ok()?;
        let amount: f32 = it.next()?.parse().ok()?;
        (end > start && start >= 0.0 && amount.is_finite()).then_some(SpotFix {
            kind,
            start,
            end,
            amount,
        })
    }

    /// Whether this fix is the one for `spot` (the same kind of fix over
    /// the spot's middle).
    pub fn covers(&self, spot: &Spot) -> bool {
        let mid = 0.5 * (spot.start + spot.end);
        spot.fix().is_some_and(|f| f.kind == self.kind) && mid >= self.start && mid <= self.end
    }
}

// ---------------------------------------------------------------- measuring

/// The mix over time (`find` and `apply` share it).
pub struct Profile {
    pub rate: u32,
    /// Frames per hop and per 20 ms window.
    pub hop: usize,
    pub win: usize,
    /// Per hop: energy of the mid, of the low and harsh bands (both
    /// channels), of both channels, sum(l r), sum(l^2), sum(r^2), the
    /// lows' mid and side energy (below 200 Hz), clipped samples.
    pub mid: Vec<f64>,
    pub low: Vec<f64>,
    pub harsh: Vec<f64>,
    pub both: Vec<f64>,
    pub lr: Vec<[f64; 3]>,
    pub low_mid: Vec<f64>,
    pub low_side: Vec<f64>,
    pub clipped: Vec<u32>,
    /// Per 20 ms window: the sibilance band's energy and the body's (below
    /// about 4.5 kHz; both channels).
    pub sib: Vec<(f64, f64)>,
    pub frames: Vec<usize>,
    /// The level (both channels, dBFS RMS) of the 400 ms around each hop.
    pub level: Vec<f32>,
    /// The loud parts: the 95th percentile of `level`.
    pub loud: f32,
}

fn db(x: f64) -> f32 {
    if x > 1e-20 {
        (10.0 * x.log10()) as f32
    } else {
        -200.0
    }
}

fn bandpass(sr: f32, band: (f32, f32)) -> Vec<Section> {
    let mut v: Vec<Section> = butterworth4(sr, band.0, true).to_vec();
    v.extend(butterworth4(sr, band.1.min(0.45 * sr), false));
    v
}

/// Energy per block of `n` frames of `x` through `f` (fresh state).
fn energies(x: &[f32], n: usize, mut f: Vec<Section>) -> Vec<f64> {
    x.chunks(n)
        .map(|c| {
            c.iter()
                .map(|&v| {
                    let y = cascade(&mut f, v as f64);
                    y * y
                })
                .sum()
        })
        .collect()
}

fn percentile(mut v: Vec<f32>, p: f32) -> Option<f32> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let k = ((v.len() - 1) as f32 * p / 100.0).round() as usize;
    Some(v[k.min(v.len() - 1)])
}

/// Measure a mix over time.
pub fn measure(l: &[f32], r: &[f32], rate: u32) -> Profile {
    let n = l.len().min(r.len());
    let (l, r) = (&l[..n], &r[..n]);
    let sr = rate.max(1) as f32;
    let hop = ((rate as f64 * HOP_SECS).round() as usize).max(1);
    let win = ((rate as f64 * 0.02).round() as usize).max(1);
    let mid: Vec<f32> = l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect();
    let side: Vec<f32> = l.iter().zip(r).map(|(a, b)| 0.5 * (a - b)).collect();
    let lows = (0.0f32, MONO_HZ);
    let lp = |sr: f32| butterworth4(sr, lows.1, false).to_vec();
    // The bands of both channels (so a channel's polarity does not move
    // the balance), the lows' mid and side.
    let add = |a: Vec<f64>, b: Vec<f64>| -> Vec<f64> {
        a.into_iter().zip(b).map(|(x, y)| x + y).collect()
    };
    let (low, harsh, sibv, sibm, low_mid, low_side) = std::thread::scope(|s| {
        let band = |x: &'static str, b: (f32, f32), w: usize| {
            let (l, r) = (l, r);
            let _ = x;
            s.spawn(move || {
                add(
                    energies(l, w, bandpass(sr, b)),
                    energies(r, w, bandpass(sr, b)),
                )
            })
        };
        let a = band("low", LOW_BAND, hop);
        let b = band("harsh", HARSH_BAND, hop);
        let c = band("sib", SIB_BAND, win);
        let d = s.spawn(|| energies(&mid, hop, lp(sr)));
        let e = s.spawn(|| energies(&side, hop, lp(sr)));
        // The body under the top (below about 4.5 kHz): the whole minus
        // what a high-pass keeps.
        let hp = || butterworth4(sr, 4500.0, true).to_vec();
        let all = add(energies(l, win, Vec::new()), energies(r, win, Vec::new()));
        let top = add(energies(l, win, hp()), energies(r, win, hp()));
        let m: Vec<f64> = all
            .into_iter()
            .zip(top)
            .map(|(a, t)| (a - t).max(a * 1e-6))
            .collect();
        (
            a.join().unwrap(),
            b.join().unwrap(),
            c.join().unwrap(),
            m,
            d.join().unwrap(),
            e.join().unwrap(),
        )
    });
    let mut both = Vec::with_capacity(n / hop + 1);
    let mut lr = Vec::with_capacity(n / hop + 1);
    let mut midv = Vec::with_capacity(n / hop + 1);
    let mut clipped = Vec::with_capacity(n / hop + 1);
    let top = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
    // Flat tops at the mix's own top (full scale or a limiter's ceiling).
    let clip_at = if top > 0.25 {
        top * (1.0 - 1e-4)
    } else {
        f32::INFINITY
    };
    let mut run = [0usize; 2];
    for ((a, b), m) in l.chunks(hop).zip(r.chunks(hop)).zip(mid.chunks(hop)) {
        let mut s = [0.0f64; 3];
        let mut c = 0u32;
        for (&x, &y) in a.iter().zip(b) {
            s[0] += x as f64 * y as f64;
            s[1] += x as f64 * x as f64;
            s[2] += y as f64 * y as f64;
            for (k, v) in [x, y].into_iter().enumerate() {
                if v.abs() >= clip_at {
                    run[k] += 1;
                    c += match run[k] {
                        3 => 3,
                        q if q > 3 => 1,
                        _ => 0,
                    };
                } else {
                    run[k] = 0;
                }
            }
        }
        both.push(s[1] + s[2]);
        lr.push(s);
        midv.push(m.iter().map(|&v| v as f64 * v as f64).sum());
        clipped.push(c);
    }
    let hops = both.len();
    let lens: Vec<usize> = (0..hops).map(|i| hop.min(n - i * hop)).collect();
    // The level of the 400 ms around each hop.
    let level: Vec<f32> = (0..hops)
        .map(|i| {
            let (a, b) = (i.saturating_sub(2), (i + 2).min(hops));
            let e: f64 = both[a..b].iter().sum();
            let len: usize = lens[a..b].iter().sum();
            db(e / (2 * len.max(1)) as f64)
        })
        .collect();
    let loud =
        percentile(level.iter().copied().filter(|v| *v > -70.0).collect(), 95.0).unwrap_or(-200.0);
    let frames: Vec<usize> = (0..sibv.len()).map(|k| k * win).collect();
    Profile {
        rate,
        hop,
        win,
        mid: midv,
        low,
        harsh,
        both,
        lr,
        low_mid,
        low_side,
        clipped,
        sib: sibv.into_iter().zip(sibm).collect(),
        frames,
        level,
        loud,
    }
}

impl Profile {
    pub fn hops(&self) -> usize {
        self.mid.len()
    }

    fn secs(&self, hop: usize) -> f64 {
        (hop * self.hop) as f64 / self.rate.max(1) as f64
    }

    /// Whether hop `i` is loud enough for the balances.
    fn counts(&self, i: usize) -> bool {
        let v = self.level[i];
        v > -60.0 && v > self.loud - 20.0
    }

    /// The band against the rest of the mid (dB) over `w` hops centred on
    /// each hop.
    pub fn balance(&self, band: &[f64], w: usize) -> Vec<f32> {
        let h = self.hops();
        (0..h)
            .map(|i| {
                if !self.counts(i) {
                    return f32::NAN;
                }
                let (a, b) = (i.saturating_sub(w / 2), (i + w.div_ceil(2)).min(h));
                let e: f64 = band[a..b].iter().sum();
                let t: f64 = self.both[a..b].iter().sum();
                db(e) - db((t - e).max(t * 1e-6))
            })
            .collect()
    }

    /// A balance's excess over its median (NaN where it does not count).
    pub fn excess(&self, band: &[f64], w: usize) -> Vec<f32> {
        let bal = self.balance(band, w);
        let Some(norm) = percentile(bal.clone(), 50.0) else {
            return bal;
        };
        bal.into_iter().map(|v| v - norm).collect()
    }

    /// The lows' and the harsh band's excess (1 s balances).
    pub fn low_excess(&self) -> Vec<f32> {
        self.excess(&self.low, 10)
    }

    pub fn harsh_excess(&self) -> Vec<f32> {
        self.excess(&self.harsh, 10)
    }

    /// Per 20 ms window: the sibilance band against the body over the
    /// song's 97th percentile (NaN where quiet).
    pub fn sib_excess(&self) -> Vec<f32> {
        let gate = self.loud - 30.0;
        let bal: Vec<f32> = self
            .sib
            .iter()
            .map(|&(e, t)| {
                let n = 2.0 * self.win as f64;
                if t <= 0.0 || db(t / n) < gate {
                    f32::NAN
                } else {
                    db(e) - db(t)
                }
            })
            .collect();
        let Some(norm) = percentile(bal.clone(), 97.0) else {
            return bal;
        };
        bal.into_iter().map(|v| v - norm).collect()
    }

    /// The correlation of the 400 ms around each hop (NaN where quiet):
    /// the whole band and the lows (from their mid and side).
    pub fn correlations(&self) -> (Vec<f32>, Vec<f32>) {
        let h = self.hops();
        let mut full = vec![f32::NAN; h];
        let mut low = vec![f32::NAN; h];
        for i in 0..h {
            let (a, b) = (i.saturating_sub(2), (i + 2).min(h));
            let mut s = [0.0f64; 3];
            for x in &self.lr[a..b] {
                for k in 0..3 {
                    s[k] += x[k];
                }
            }
            let len = ((b - a) * self.hop) as f64;
            if (s[1] + s[2]) / (2.0 * len) > 1e-5 {
                let d = (s[1] * s[2]).sqrt();
                if d > 0.0 {
                    full[i] = (s[0] / d).clamp(-1.0, 1.0) as f32;
                }
            }
            let m: f64 = self.low_mid[a..b].iter().sum();
            let sd: f64 = self.low_side[a..b].iter().sum();
            // The lows above -45 dBFS RMS.
            if (m + sd) / len > 3e-5 {
                low[i] = ((m - sd) / (m + sd)) as f32;
            }
        }
        (full, low)
    }
}

/// Runs of hops where `bad` holds, gaps up to `merge` hops joined:
/// (first, last + 1).
fn runs(v: &[f32], bad: impl Fn(f32) -> bool, merge: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, &x) in v.iter().enumerate() {
        if x.is_nan() || !bad(x) {
            continue;
        }
        match out.last_mut() {
            Some(r) if i <= r.1 + merge => r.1 = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

fn worst(v: &[f32], low: bool) -> f32 {
    let it = v.iter().copied().filter(|x| x.is_finite());
    if low {
        it.fold(f32::INFINITY, f32::min)
    } else {
        it.fold(f32::NEG_INFINITY, f32::max)
    }
}

/// The robust "how much" of a run: the 80th percentile of its values.
fn typical(v: &[f32]) -> f32 {
    percentile(v.to_vec(), 80.0).unwrap_or(0.0)
}

/// Find the problem spots of a mix (seconds from its start), the most
/// important first.
pub fn find(l: &[f32], r: &[f32], rate: u32) -> Vec<Spot> {
    let p = measure(l, r, rate);
    find_in(&p)
}

pub fn find_in(p: &Profile) -> Vec<Spot> {
    let h = p.hops();
    let mut out: Vec<Spot> = Vec::new();
    if h == 0 || p.loud < -60.0 {
        return out;
    }
    let end = p.secs(h).min(p.secs(h - 1) + HOP_SECS);
    let t = |i: usize| p.secs(i).min(end);
    let hop_s = HOP_SECS as f32;
    let mut push = |kind, a: f64, b: f64, value: f32, lows: bool, score: f32| {
        out.push(Spot {
            kind,
            start: a.max(0.0),
            end: b.min(end),
            value,
            lows,
            score,
        });
    };
    // Lows and the harsh top: 2 s balances (a beat's snare or kick
    // averages out), the edges found again with 1 s balances.
    for (kind, band, weight) in [
        (SpotKind::Boom, &p.low, 6.0f32),
        (SpotKind::Harsh, &p.harsh, 6.0),
    ] {
        let long = p.excess(band, 20);
        let short = p.excess(band, 10);
        let near = |i: usize| short.get(i).is_some_and(|v| *v > 1.5);
        for (a, b) in runs(&long, |v| v > 3.0, 10) {
            let mut a2 = a;
            while a2 > 0 && a - a2 < 15 && near(a2 - 1) {
                a2 -= 1;
            }
            let mut a3 = a2;
            while a3 < b && a3 - a2 < 15 && !near(a3) {
                a3 += 1;
            }
            let mut b2 = b;
            while b2 < h && b2 - b < 15 && near(b2) {
                b2 += 1;
            }
            let mut b3 = b2;
            while b3 > a3 + 1 && b2 - b3 < 15 && !near(b3 - 1) {
                b3 -= 1;
            }
            let secs = (b3 - a3) as f32 * hop_s;
            if secs < 1.0 {
                continue;
            }
            let v = typical(&long[a..b]);
            push(
                kind,
                t(a3),
                t(b3),
                v,
                false,
                weight * v * (1.0 + (1.0 + secs).ln()),
            );
        }
    }
    // Sibilance: bursts over the song's usual top.
    let mut sx = p.sib_excess();
    // The filters' first moments are not sibilance.
    let skip = ((0.1 / 0.02) as usize).min(sx.len());
    sx[..skip].fill(f32::NAN);
    let merge = (1.0 / 0.02) as usize;
    for (a, b) in runs(&sx, |v| v > 6.0, merge) {
        let bursts = runs(&sx[a..b], |v| v > 6.0, 2).len();
        let v = worst(&sx[a..b], false);
        if bursts >= 2 || v >= 9.0 {
            let secs =
                |k: usize| p.frames.get(k).copied().unwrap_or(k * p.win) as f64 / p.rate as f64;
            let (sa, sb) = (secs(a), secs(b).max(secs(a) + 0.2));
            push(
                SpotKind::Sibilance,
                sa,
                sb,
                v,
                false,
                3.0 * v * (1.0 + (bursts as f32).ln()),
            );
        }
    }
    // Phase.
    let (full, low) = p.correlations();
    let either: Vec<f32> = full
        .iter()
        .zip(&low)
        .map(|(f, l)| match (f.is_finite(), l.is_finite()) {
            (true, true) => f.min(*l),
            (true, false) => *f,
            (false, true) => *l,
            _ => f32::NAN,
        })
        .collect();
    for (a, b) in runs(&either, |v| v < -0.2, 5) {
        let fv = worst(&full[a..b], true);
        let lv = worst(&low[a..b], true);
        let full_bad = fv.is_finite() && fv < -0.2;
        let low_bad = lv.is_finite() && lv < -0.2;
        // Both out of phase with the lows nearly opposite: a channel is
        // upside down; the lows alone: the bass or kick; else a stereo
        // part.
        let (lows, v) = if full_bad && lv.is_finite() && lv < -0.8 {
            (false, fv.min(lv))
        } else if low_bad && !full_bad {
            (true, lv)
        } else {
            (false, fv)
        };
        push(SpotKind::Phase, t(a), t(b), v, lows, 500.0 + 100.0 * (-v));
    }
    // Level jumps.
    let lev = &p.level;
    let mut last_jump: Option<usize> = None;
    for i in 25..h {
        let prior: f64 = p.both[i - 25..i - 5].iter().sum::<f64>() / (20 * 2 * p.hop) as f64;
        let pd = db(prior);
        let jump = lev[i] - pd;
        if pd > -50.0 && jump > 10.0 && lev[i] > p.loud - 8.0 {
            if let Some(j) = last_jump {
                if i - j < 30 {
                    continue;
                }
            }
            last_jump = Some(i);
            push(
                SpotKind::Jump,
                t(i).max(0.5) - 0.5,
                t(i) + 1.5,
                jump,
                false,
                1.5 * jump,
            );
        }
    }
    // Quiet passages (not the fades at the ends).
    for (a, b) in runs(lev, |v| v < p.loud - 18.0 && v > -65.0, 10) {
        let secs = (b - a) as f32 * hop_s;
        if secs < 4.0 || a < 20 || b + 20 > h {
            continue;
        }
        let mean = lev[a..b].iter().sum::<f32>() / (b - a) as f32;
        let v = p.loud - mean;
        push(SpotKind::Quiet, t(a), t(b), v, false, v * 0.5);
    }
    // Clipping.
    let cl: Vec<f32> = p.clipped.iter().map(|&c| c as f32).collect();
    for (a, b) in runs(&cl, |v| v > 0.0, 10) {
        let n: f32 = cl[a..b].iter().sum();
        push(
            SpotKind::Clipping,
            t(a),
            t(b),
            n,
            false,
            1000.0 + (n / 10.0).min(100.0),
        );
    }
    // The most important first, a few of each kind.
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut count = std::collections::HashMap::new();
    out.retain(|s| {
        let c = count.entry(s.kind).or_insert(0usize);
        *c += 1;
        *c <= PER_KIND
    });
    out.truncate(MAX_SPOTS);
    out
}

// ---------------------------------------------------------------- fixing

/// A zero-phase filter (forward, then backward) of `x`.
fn zero_phase(x: &[f32], make: impl Fn() -> Vec<Section>) -> Vec<f32> {
    let mut f = make();
    let mut y: Vec<f64> = x.iter().map(|&v| cascade(&mut f, v as f64)).collect();
    let mut f = make();
    for v in y.iter_mut().rev() {
        *v = cascade(&mut f, *v);
    }
    y.into_iter().map(|v| v as f32).collect()
}

/// Second order Butterworth band (high-pass then low-pass) sections.
fn band2(sr: f32, band: (f32, f32)) -> Vec<Section> {
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let mut v = Vec::new();
    if band.0 > 0.0 {
        v.push(Section::new(Coefs::high_pass(sr, band.0, q)));
    }
    v.push(Section::new(Coefs::low_pass(sr, band.1.min(0.45 * sr), q)));
    v
}

/// The fix's weight at frame `i` (0 outside, 1 inside, raised cosine
/// ramps of `RAMP` before and after).
fn weight(i: usize, rate: f64, fix: &SpotFix) -> f32 {
    let t = i as f64 / rate;
    let (a, b) = (fix.start, fix.end);
    let ramp = |x: f64| (0.5 - 0.5 * (std::f64::consts::PI * x.clamp(0.0, 1.0)).cos()) as f32;
    if t < a - RAMP || t > b + RAMP {
        0.0
    } else if t < a {
        ramp((t - (a - RAMP)) / RAMP)
    } else if t > b {
        ramp(((b + RAMP) - t) / RAMP)
    } else {
        1.0
    }
}

/// Values at points (frame, value) interpolated linearly at frame `i`.
fn interp(points: &[(usize, f32)], i: usize) -> f32 {
    match points.binary_search_by(|p| p.0.cmp(&i)) {
        Ok(k) => points[k].1,
        Err(0) => points.first().map_or(0.0, |p| p.1),
        Err(k) if k >= points.len() => points.last().map_or(0.0, |p| p.1),
        Err(k) => {
            let (a, b) = (points[k - 1], points[k]);
            let f = (i - a.0) as f32 / (b.0 - a.0).max(1) as f32;
            a.1 + (b.1 - a.1) * f
        }
    }
}

/// Apply the fixes to a composed track (in place, in order). Frames
/// outside every fix's range and ramps are not touched.
pub fn apply(l: &mut [f32], r: &mut [f32], rate: u32, fixes: &[SpotFix]) {
    let n = l.len().min(r.len());
    if fixes.is_empty() || n == 0 || rate == 0 {
        return;
    }
    let p = if fixes
        .iter()
        .any(|f| matches!(f.kind, FixKind::Lows | FixKind::Harsh | FixKind::DeEss))
    {
        Some(measure(&l[..n], &r[..n], rate))
    } else {
        None
    };
    let sr = rate as f64;
    for fix in fixes {
        let a = (((fix.start - RAMP) * sr).floor().max(0.0) as usize).min(n);
        let b = (((fix.end + RAMP) * sr).ceil().max(0.0) as usize).min(n);
        if b <= a {
            continue;
        }
        let w: Vec<f32> = (a..b).map(|i| weight(i, sr, fix)).collect();
        match fix.kind {
            FixKind::Lows | FixKind::Harsh | FixKind::DeEss => {
                let Some(p) = p.as_ref() else { continue };
                band_cut(l, r, a, b, &w, p, fix);
            }
            FixKind::Mono | FixKind::Narrow => {
                // The side's part below the frequency, or all of it.
                let pad = ((0.5 * sr) as usize).min(a).min(n - b);
                let side: Vec<f32> = (a - pad..b + pad).map(|i| 0.5 * (l[i] - r[i])).collect();
                let low = if fix.kind == FixKind::Mono {
                    let f = fix.amount.clamp(20.0, 1000.0);
                    zero_phase(&side, || band2(rate as f32, (0.0, f)))
                } else {
                    Vec::new()
                };
                let g = niruaudio::dsp::db_to_gain(-fix.amount.abs());
                for (k, i) in (a..b).enumerate() {
                    if w[k] == 0.0 {
                        continue;
                    }
                    let s = side[k + pad];
                    let cut = if fix.kind == FixKind::Mono {
                        w[k] * low[k + pad]
                    } else {
                        w[k] * (1.0 - g) * s
                    };
                    l[i] -= cut;
                    r[i] += cut;
                }
            }
            FixKind::Flip => flip(l, r, rate, fix),
            FixKind::Gain => {
                for (k, i) in (a..b).enumerate() {
                    if w[k] == 0.0 {
                        continue;
                    }
                    let g = niruaudio::dsp::db_to_gain(fix.amount * w[k]);
                    l[i] *= g;
                    r[i] *= g;
                }
            }
            FixKind::Restore => {
                let mut sl = l[a..b].to_vec();
                let mut sr2 = r[a..b].to_vec();
                crate::restore::restore(&mut sl, &mut sr2, rate, fix.amount.clamp(1.0, 100.0));
                for (k, i) in (a..b).enumerate() {
                    if w[k] == 0.0 {
                        continue;
                    }
                    l[i] += w[k] * (sl[k] - l[i]);
                    r[i] += w[k] * (sr2[k] - r[i]);
                }
            }
        }
    }
}

/// Turn the right channel over where it is upside down: the edges are
/// found again in 10 ms blocks near the fix's range (an edit is sharp),
/// with 5 ms ramps.
fn flip(l: &[f32], r: &mut [f32], rate: u32, fix: &SpotFix) {
    let n = l.len().min(r.len());
    let sr = rate as f64;
    let blk = ((sr * 0.01) as usize).max(1);
    let from = (((fix.start - 0.6) * sr).max(0.0) as usize).min(n) / blk;
    let to = (((fix.end + 0.6) * sr).max(0.0) as usize).min(n) / blk;
    let inverted = |k: usize| {
        let (a, b) = (k * blk, ((k + 1) * blk).min(n));
        let (mut lr, mut ll, mut rr) = (0.0f64, 0.0f64, 0.0f64);
        for i in a..b {
            lr += l[i] as f64 * r[i] as f64;
            ll += l[i] as f64 * l[i] as f64;
            rr += r[i] as f64 * r[i] as f64;
        }
        let d = (ll * rr).sqrt();
        d > 1e-9 * (b - a) as f64 && lr / d < -0.3
    };
    let Some(first) = (from..to).find(|&k| inverted(k)) else {
        return;
    };
    let last = (first..to).rev().find(|&k| inverted(k)).unwrap_or(first);
    let (a, b) = (first * blk, ((last + 1) * blk).min(n));
    let ramp = ((sr * 0.005) as usize).max(1);
    for i in a.saturating_sub(ramp)..(b + ramp).min(n) {
        let w = if i < a {
            1.0 - (a - i) as f32 / ramp as f32
        } else if i >= b {
            1.0 - (i + 1 - b) as f32 / ramp as f32
        } else {
            1.0
        };
        let w = 0.5 - 0.5 * (std::f32::consts::PI * w.clamp(0.0, 1.0)).cos();
        r[i] *= 1.0 - 2.0 * w;
    }
}

/// A dynamic cut of a band in frames a..b: as far as the band stands over
/// the song's norm (measured before any fix), at most the fix's amount.
fn band_cut(
    l: &mut [f32],
    r: &mut [f32],
    a: usize,
    b: usize,
    w: &[f32],
    p: &Profile,
    fix: &SpotFix,
) {
    let n = l.len().min(r.len());
    let rate = p.rate;
    let sr = rate as f32;
    // The cut's band is a little wider than the measured one: a gentle
    // zero-phase band that reaches the edges.
    let (band, ex, step, leave) = match fix.kind {
        FixKind::Lows => ((35.0, 320.0), p.low_excess(), p.hop, 0.3f32),
        FixKind::Harsh => ((1600.0, 7500.0), p.harsh_excess(), p.hop, 0.3),
        _ => ((4000.0, 14000.0), p.sib_excess(), p.win, 0.5),
    };
    let amount = fix.amount.abs().min(24.0);
    // The cut at each step's centre; de-essing takes the larger of its
    // neighbours so the cut is in place before the S starts.
    let raw: Vec<f32> = ex
        .iter()
        .map(|&e| {
            if e.is_finite() {
                (e - leave).clamp(0.0, amount)
            } else {
                0.0
            }
        })
        .collect();
    let first = a / step;
    let last = (b / step + 1).min(raw.len());
    let mut points = Vec::with_capacity(last.saturating_sub(first) + 2);
    for k in first.saturating_sub(1)..last {
        let v = if fix.kind == FixKind::DeEss {
            let lo = k.saturating_sub(1);
            let hi = (k + 2).min(raw.len());
            raw[lo..hi].iter().copied().fold(0.0, f32::max)
        } else {
            raw[k]
        };
        points.push((k * step + step / 2, v));
    }
    if points.iter().all(|p| p.1 == 0.0) {
        return;
    }
    let pad = ((0.5 * sr) as usize).min(a).min(n - b);
    let make = || band2(sr, band);
    let bl = zero_phase(&l[a - pad..b + pad], make);
    let br = zero_phase(&r[a - pad..b + pad], make);
    for (k, i) in (a..b).enumerate() {
        if w[k] == 0.0 {
            continue;
        }
        let cut = interp(&points, i) * w[k];
        if cut <= 0.0 {
            continue;
        }
        let g = niruaudio::dsp::db_to_gain(-cut) - 1.0;
        l[i] += g * bl[k + pad];
        r[i] += g * br[k + pad];
    }
}

/// The suggested fix of every problem spot not fixed yet, added to each
/// track (`--fix-spots`, FIX ALL): what was added, (track, fix).
pub fn fix_project(p: &mut crate::project::Project) -> Result<Vec<(usize, SpotFix)>, String> {
    let mut added = Vec::new();
    for i in 0..p.tracks.len() {
        let (l, r, rate) = crate::timeline::compose_track(p, i)?;
        for s in find(&l, &r, rate) {
            let Some(f) = s.fix() else { continue };
            let t = &mut p.tracks[i];
            if !t.spot_fixes.iter().any(|x| x.covers(&s)) {
                t.spot_fixes.push(f.clone());
                added.push((i, f));
            }
        }
    }
    Ok(added)
}

#[cfg(test)]
#[path = "spots_tests.rs"]
mod tests;
