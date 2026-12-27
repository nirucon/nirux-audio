//! DUAL alignment (1.4): the two sides of a DUAL rig are lined up in time
//! and polarity, so a mono sum of them does not cancel.
//!
//! Two things put them apart (measured on the packs' DUAL presets): a
//! recorded cab IR starts a few samples late (5 to 9 samples at 48 kHz:
//! the mic's distance and the interface's latency are in it), while the
//! generated cabs are minimum phase and start at once; and a NAM capture
//! may turn the polarity of what it hears over (the real amp and the
//! reamping chain it was captured through did; INDUSTRIAL's JMP-1 capture
//! does, the modelled amps never do). A capture at another rate than the
//! host's is later by its resampler's latency as well, which the host
//! compensates for the whole plugin but not for one side of it.
//!
//! Which way a capture turns the signal cannot be told from the capture
//! alone (its tone stack and coupling filters shift the low end's phase
//! as much as a polarity flip would), so the aligner listens to the two
//! sides as they leave the cabs: their bands below 5 kHz, decimated by 2,
//! are cross-correlated over lags of up to `MAX_LAG` samples either way
//! with a 0.4 s memory. Every 50 ms the best lag and its sign are looked
//! at; one that beats the alignment in use (by a margin) three times in a
//! row is taken, under a 20 ms crossfade: the earlier side is delayed and
//! side B is turned over if it was inverted. It keeps what it found while
//! the sides are quiet or match too weakly to say. A rig that is not DUAL
//! never runs it, so it plays exactly as before.
//!
//! It only moves on clear evidence: two amps that hardly match (two
//! different fuzzes, say) show weak peaks anywhere, and following them
//! made a render hang on the last bits of the arithmetic. Lags up to
//! `NEAR_48K` (where IR starts sit) are looked at first, and only a peak
//! of their own counts (not the flank of one further out); a lag further
//! out, or a turn of B's polarity, is taken only when the sides match
//! strongly there (`FAR_TRUST`) and the low band's mono sum rises by
//! `FAR_GAIN_DB` or more: a clear cancellation rescued, never a guess.

/// The furthest the sides are put in line, samples at the host rate.
pub const MAX_LAG: usize = 128;
/// Decimation of the low band.
const DEC: usize = 2;
/// Lags looked at, either way, at the decimated rate.
const LAGS: usize = MAX_LAG / DEC;
const NL: usize = 2 * LAGS + 1;
/// The decimated history (a power of two above `LAGS`).
const HIST: usize = 128;
/// The delay lines (a power of two above `MAX_LAG`).
const LINE: usize = 256;
/// The top of the band listened to (Hz): about all a cab passes.
const LOW_HZ: f32 = 5000.0;
/// The weakest normalised correlation trusted.
pub const TRUST: f64 = 0.3;
/// How much better a new alignment must match than the one in use.
const MARGIN: f64 = 0.05;
/// How many looks in a row a new alignment must win.
const AGREE: u32 = 3;
/// Lags up to this far (samples at 48 kHz, scaled with the rate) are
/// where the sides of a DUAL rig really sit apart.
const NEAR_48K: f64 = 16.0;
/// A far lag or a polarity turn must match at least this well ...
const FAR_TRUST: f64 = 0.6;
/// ... and lift the low band's mono sum by this much (dB) over the
/// alignment in use.
const FAR_GAIN_DB: f64 = 3.0;

/// An alignment: side B's lag against side A (positive: B is later, so A
/// is delayed), and B's polarity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Align {
    pub lag: i32,
    pub sign: f32,
}

impl Default for Align {
    fn default() -> Align {
        Align { lag: 0, sign: 1.0 }
    }
}

impl Align {
    fn taps(&self) -> (usize, usize) {
        if self.lag >= 0 {
            (self.lag as usize, 0)
        } else {
            (0, (-self.lag) as usize)
        }
    }

    fn near(&self, o: &Align) -> bool {
        self.sign == o.sign && (self.lag - o.lag).abs() <= 1
    }
}

/// The DUAL aligner (audio thread; nothing allocates after `new`).
pub struct Aligner {
    lp_k: f32,
    hp_k: f32,
    z: [[f32; 2]; 2],
    hp: [(f32, f32); 2],
    phase: usize,
    ha: [f32; HIST],
    hb: [f32; HIST],
    hpos: usize,
    c: [f64; NL],
    ea: f64,
    eb: f64,
    decay: f64,
    floor: f64,
    look: usize,
    look_every: usize,
    near_dec: usize,
    cand: Align,
    cand_n: u32,
    cur: Align,
    old: Align,
    xf: usize,
    xf_len: usize,
    la: [f32; LINE],
    lb: [f32; LINE],
    lpos: usize,
}

impl Aligner {
    pub fn new(sr: f32) -> Aligner {
        let dsr = sr as f64 / DEC as f64;
        Aligner {
            lp_k: 1.0 - (-2.0 * std::f32::consts::PI * LOW_HZ / sr).exp(),
            hp_k: (-2.0 * std::f32::consts::PI * 25.0 / sr).exp(),
            z: [[0.0; 2]; 2],
            hp: [(0.0, 0.0); 2],
            phase: 0,
            ha: [0.0; HIST],
            hb: [0.0; HIST],
            hpos: 0,
            c: [0.0; NL],
            ea: 0.0,
            eb: 0.0,
            decay: (-1.0 / (0.4 * dsr)).exp(),
            // A mean square of about -66 dBFS in the low band, as the sums
            // hold it (they add up about 1 / (1 - decay) samples).
            floor: 2.5e-7 / (1.0 - (-1.0 / (0.4 * dsr)).exp()),
            look: 0,
            look_every: (0.05 * dsr) as usize,
            near_dec: (NEAR_48K * sr as f64 / 48000.0 / DEC as f64)
                .round()
                .max(1.0) as usize,
            cand: Align::default(),
            cand_n: 0,
            cur: Align::default(),
            old: Align::default(),
            xf: 0,
            xf_len: ((0.02 * sr) as usize).max(1),
            la: [0.0; LINE],
            lb: [0.0; LINE],
            lpos: 0,
        }
    }

    /// Back to no alignment, everything forgotten (DUAL turned on again,
    /// a reset).
    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
        self.hp = [(0.0, 0.0); 2];
        self.phase = 0;
        self.ha = [0.0; HIST];
        self.hb = [0.0; HIST];
        self.c = [0.0; NL];
        self.ea = 0.0;
        self.eb = 0.0;
        self.look = 0;
        self.cand_n = 0;
        self.cur = Align::default();
        self.old = Align::default();
        self.xf = 0;
        self.la = [0.0; LINE];
        self.lb = [0.0; LINE];
    }

    /// The alignment in use.
    pub fn current(&self) -> Align {
        self.cur
    }

    /// DUAL turned off: back to the sides as they are, under the
    /// crossfade (the cab tails still ring through the delay lines).
    pub fn release(&mut self) {
        if self.cur != Align::default() {
            self.old = self.cur;
            self.cur = Align::default();
            self.xf = self.xf_len;
        }
        self.cand_n = 0;
    }

    /// Plays the sides as they are again (after `release`).
    pub fn idle(&self) -> bool {
        self.cur == Align::default() && self.xf == 0
    }

    /// Learn from (when `learn`) and line up one chunk of both sides, in
    /// place.
    pub fn run(&mut self, a: &mut [f32], b: &mut [f32], learn: bool) {
        let n = a.len().min(b.len());
        for k in 0..n {
            if learn {
                self.listen(a[k], b[k]);
            }
            // The delay lines and the taps (old and new under a fade).
            let w = self.lpos;
            self.la[w] = a[k];
            self.lb[w] = b[k];
            self.lpos = (w + 1) & (LINE - 1);
            let tap = |line: &[f32; LINE], d: usize| line[(w + LINE - d) & (LINE - 1)];
            let (na, nb) = self.cur.taps();
            let mut ya = tap(&self.la, na);
            let mut yb = self.cur.sign * tap(&self.lb, nb);
            if self.xf > 0 {
                self.xf -= 1;
                // t runs 1 -> 0, g (the new taps' share) 0 -> 1.
                let t = self.xf as f32 / self.xf_len as f32;
                let g = 0.5 + 0.5 * (std::f32::consts::PI * t).cos();
                let (oa, ob) = self.old.taps();
                ya = g * ya + (1.0 - g) * tap(&self.la, oa);
                yb = g * yb + (1.0 - g) * self.old.sign * tap(&self.lb, ob);
            }
            a[k] = ya;
            b[k] = yb;
        }
    }

    fn listen(&mut self, xa: f32, xb: f32) {
        let mut low = [0.0f32; 2];
        for (s, x) in [xa, xb].into_iter().enumerate() {
            let z = &mut self.z[s];
            z[0] += self.lp_k * (x - z[0]);
            z[1] += self.lp_k * (z[0] - z[1]);
            let (px, py) = self.hp[s];
            let y = self.hp_k * (py + z[1] - px);
            self.hp[s] = (z[1], y);
            low[s] = y;
        }
        self.phase += 1;
        if self.phase < DEC {
            return;
        }
        self.phase = 0;
        let p = self.hpos;
        self.ha[p] = low[0];
        self.hb[p] = low[1];
        self.hpos = (p + 1) & (HIST - 1);
        let d = self.decay;
        let (u, v) = (low[0] as f64, low[1] as f64);
        self.ea = self.ea * d + u * u;
        self.eb = self.eb * d + v * v;
        // C[LAGS + l] sums a[n] * b[n + l]: at the newest sample n, a lag
        // l >= 0 pairs b now with a l samples ago, l < 0 a now with b.
        for l in 0..=LAGS {
            let back = (p + HIST - l) & (HIST - 1);
            self.c[LAGS + l] = self.c[LAGS + l] * d + self.ha[back] as f64 * v;
            if l > 0 {
                self.c[LAGS - l] = self.c[LAGS - l] * d + u * self.hb[back] as f64;
            }
        }
        self.look += 1;
        if self.look >= self.look_every {
            self.look = 0;
            self.decide();
        }
    }

    /// The decimated lag in `lo..=hi` (indices into `c`) that matches
    /// best either way, and its normalised correlation.
    fn peak(&self, lo: usize, hi: usize, norm: f64) -> (usize, f64) {
        let mut best = LAGS.clamp(lo, hi);
        for i in lo..=hi {
            if self.c[i].abs() > self.c[best].abs() {
                best = i;
            }
        }
        (best, self.c[best] / norm)
    }

    /// The low band's mono-sum level (twice its mean square, in the sums'
    /// units) with side B at decimated lag index `i` and polarity `sign`.
    fn mono(&self, i: usize, sign: f64) -> f64 {
        (self.ea + self.eb + 2.0 * sign * self.c[i]).max(1e-30)
    }

    fn decide(&mut self) {
        if self.ea < self.floor || self.eb < self.floor {
            self.cand_n = 0;
            return;
        }
        let norm = (self.ea * self.eb).sqrt().max(1e-30);
        // How well the alignment in use matches now, and its mono level.
        let ci = (LAGS as i32 + (self.cur.lag as f64 / DEC as f64).round() as i32)
            .clamp(0, NL as i32 - 1) as usize;
        let now = self.c[ci] * self.cur.sign as f64 / norm;
        let now_mono = self.mono(ci, self.cur.sign as f64);
        let gain_db = |i: usize, cb: f64| 10.0 * (self.mono(i, cb.signum()) / now_mono).log10();
        // Near lags first (what a cab IR's late start or the sides' own
        // filters make); far ones, and a turn of B's polarity, only when
        // they rescue a clear loss.
        let near = self.near_dec.min(LAGS);
        let (nb, ncb) = self.peak(LAGS - near, LAGS + near, norm);
        let (fb, fcb) = self.peak(0, NL - 1, norm);
        let sure = |i: usize, cb: f64| cb.abs() >= FAR_TRUST && gain_db(i, cb) >= FAR_GAIN_DB;
        let far_ok = fb.abs_diff(LAGS) > near && sure(fb, fcb);
        // A near best at the window's edge that still rises outwards is
        // the flank of a match further out, not a lag of its own.
        let flank = (nb == LAGS - near && nb > 0 && self.c[nb - 1].abs() > self.c[nb].abs())
            || (nb == LAGS + near && nb + 1 < NL && self.c[nb + 1].abs() > self.c[nb].abs());
        if !far_ok && flank {
            self.cand_n = 0;
            return;
        }
        let (best, cb) = if far_ok { (fb, fcb) } else { (nb, ncb) };
        let turns = (cb < 0.0) != (self.cur.sign < 0.0);
        if cb.abs() < TRUST || cb.abs() < now + MARGIN || (turns && !sure(best, cb)) {
            self.cand_n = 0;
            return;
        }
        // Between the decimated lags: a parabola through the peak.
        let s = cb.signum();
        let y0 = self.c[best] * s;
        let frac = if best > 0 && best + 1 < NL {
            let (ym, yp) = (self.c[best - 1] * s, self.c[best + 1] * s);
            let den = ym - 2.0 * y0 + yp;
            if den < 0.0 {
                (0.5 * (ym - yp) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let lag = (((best as f64 - LAGS as f64) + frac) * DEC as f64).round() as i32;
        let lag = lag.clamp(-(MAX_LAG as i32), MAX_LAG as i32);
        let new = Align {
            lag,
            sign: if cb < 0.0 { -1.0 } else { 1.0 },
        };
        if new.near(&self.cur) {
            self.cand_n = 0;
            return;
        }
        if self.cand_n > 0 && new.near(&self.cand) {
            self.cand_n += 1;
        } else {
            self.cand = new;
            self.cand_n = 1;
        }
        if self.cand_n >= AGREE {
            self.old = self.cur;
            self.cur = self.cand;
            self.xf = self.xf_len;
            self.cand_n = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guitar-like test signal: plucked decaying partials with noise.
    fn signal(n: usize, sr: f32) -> Vec<f32> {
        let mut seed = 12345u32;
        let mut lp = 0.0f32;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                lp += 0.2 * (noise - lp);
                let t = (i % 12000) as f32 / sr;
                let env = (-t * 4.0).exp();
                let f = [82.4, 110.0, 146.8][(i / 12000) % 3];
                env * (0.3 * (std::f32::consts::TAU * f * t).sin()
                    + 0.15 * (std::f32::consts::TAU * 2.0 * f * t).sin()
                    + 0.5 * lp)
            })
            .collect()
    }

    /// Low-passed noise of its own (`seed`): nothing in common with
    /// `signal`.
    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut seed = seed;
        let mut lp = 0.0f32;
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let w = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                lp += 0.1 * (w - lp);
                lp
            })
            .collect()
    }

    /// Side B mostly its own sound, with a weak trace of side A in it at
    /// `delay` samples and polarity `sign` (two different amps that hardly
    /// match, as DUAL's Drone Wall), side A scaled by `scale`; the
    /// alignment the aligner ends on.
    fn weak(delay: usize, sign: f32, share: f32, scale: f32, seed: u32) -> Align {
        let sr = 48000.0;
        let n = 48000 * 3;
        let x = signal(n, sr);
        let own = noise(n, seed);
        let px = (x.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
        let po = (own.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
        let mut a: Vec<f32> = x.iter().map(|v| v * scale).collect();
        let mut b: Vec<f32> = (0..n)
            .map(|i| {
                let t = if i >= delay { sign * x[i - delay] } else { 0.0 };
                share * t + (1.0 - share) * own[i] * px / po
            })
            .collect();
        let mut al = Aligner::new(sr);
        for (ca, cb) in a.chunks_mut(64).zip(b.chunks_mut(64)) {
            al.run(ca, cb, true);
        }
        al.current()
    }

    #[test]
    fn weakly_matching_sides_keep_the_default() {
        // A trace far out, inverted, and one near, inverted: both match
        // well past TRUST, neither is clear evidence.
        for (delay, sign) in [(90, -1.0), (60, 1.0), (3, -1.0)] {
            let al = weak(delay, sign, 0.3, 1.0, 777);
            assert_eq!(al, Align::default(), "delay {delay} sign {sign}: {al:?}");
        }
    }

    #[test]
    fn a_weak_match_does_not_hang_on_the_last_bits() {
        // The knife edge: the same weak sides, scaled by a few parts in a
        // million or with other noise, end on the same alignment.
        for (delay, sign) in [(90, -1.0), (3, -1.0), (5, 1.0)] {
            let first = weak(delay, sign, 0.3, 1.0, 777);
            for (k, scale) in [1.0 + 1e-7, 1.0 - 1e-6, 1.0 + 1e-5, 0.999]
                .iter()
                .enumerate()
            {
                assert_eq!(weak(delay, sign, 0.3, *scale, 777), first, "{delay} {k}");
            }
            for seed in [778, 779, 780] {
                assert_eq!(
                    weak(delay, sign, 0.3, 1.0, seed),
                    first,
                    "{delay} seed {seed}"
                );
            }
        }
    }

    #[test]
    fn a_clear_far_lag_is_still_lined_up() {
        // A side really late by 70 samples (a capture's resampler) and
        // cancelling: taken, as before.
        let (al, before, after) = run(70, -1.0);
        assert_eq!(al.sign, -1.0);
        assert!((al.lag - 70).abs() <= 1, "{al:?}");
        assert!(before < -3.0, "{before}");
        assert!(after > -0.5, "{after}");
    }

    fn mono_loss_db(a: &[f32], b: &[f32]) -> f32 {
        let m: f32 = a.iter().zip(b).map(|(x, y)| (0.5 * (x + y)).powi(2)).sum();
        let s: f32 = a.iter().zip(b).map(|(x, y)| 0.5 * (x * x + y * y)).sum();
        10.0 * (m / s.max(1e-30)).log10()
    }

    fn run(delay: usize, sign: f32) -> (Align, f32, f32) {
        let sr = 48000.0;
        let x = signal(48000 * 3, sr);
        let mut a = x.clone();
        let mut b: Vec<f32> = (0..x.len())
            .map(|i| if i >= delay { sign * x[i - delay] } else { 0.0 })
            .collect();
        let before = mono_loss_db(&a[96000..], &b[96000..]);
        let mut al = Aligner::new(sr);
        for (ca, cb) in a.chunks_mut(64).zip(b.chunks_mut(64)) {
            al.run(ca, cb, true);
        }
        (al.current(), before, mono_loss_db(&a[96000..], &b[96000..]))
    }

    #[test]
    fn a_late_inverted_side_is_lined_up() {
        let (al, before, after) = run(7, -1.0);
        assert_eq!(al.sign, -1.0);
        assert!((al.lag - 7).abs() <= 1, "{al:?}");
        assert!(before < -10.0, "{before}");
        assert!(after > -0.5, "{after}");
    }

    #[test]
    fn sides_in_line_stay_as_they_are() {
        let (al, _, after) = run(0, 1.0);
        assert_eq!(al, Align::default());
        assert!(after > -0.01, "{after}");
    }

    #[test]
    fn release_fades_back_without_a_jump() {
        let sr = 48000.0;
        let x = signal(48000 * 2, sr);
        let mut a = x.clone();
        let mut b: Vec<f32> = (0..x.len())
            .map(|i| if i >= 9 { -x[i - 9] } else { 0.0 })
            .collect();
        let mut al = Aligner::new(sr);
        for (ca, cb) in a.chunks_mut(64).zip(b.chunks_mut(64)) {
            al.run(ca, cb, true);
        }
        assert_ne!(al.current(), Align::default());
        // Off: the output fades from the aligned sides to the sides as
        // they are, and its steps stay as small as the signal's own.
        let y = signal(4800, sr);
        let mut a2 = y.clone();
        let mut b2 = y.clone();
        al.release();
        let mut prev = a[a.len() - 1];
        let mut worst = 0.0f32;
        for (ca, cb) in a2.chunks_mut(64).zip(b2.chunks_mut(64)) {
            al.run(ca, cb, false);
            for v in ca.iter() {
                worst = worst.max((v - prev).abs());
                prev = *v;
            }
        }
        assert!(al.idle());
        let own = y.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(worst < own * 2.0 + 0.05, "{worst} vs {own}");
    }
}
