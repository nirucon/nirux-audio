//! The resonance suppressor: a spectral dynamic EQ on an STFT.
//!
//! Stereo is packed into one complex FFT (left in the real part, right in
//! the imaginary part). Every hop the linked power spectrum is compared
//! with a smoothed spectral envelope that follows the *peaks* of the
//! spectrum (so the harmonics of a voice sit on the envelope and are left
//! alone), and only bins that stick out above it by more than the
//! selectivity are pulled back. The reduction is smoothed in time (speed)
//! and across neighbouring bins, then applied as a real, symmetric gain,
//! which works on the packed spectrum directly. Hann analysis and
//! synthesis windows at 75 % overlap reconstruct exactly when nothing is
//! reduced. The latency is the frame length.
use crate::fft::SplitFft;
use niruaudio::dsp::fft::hann;

/// Display bands (log spaced, 30 Hz to 20 kHz).
pub const BANDS: usize = 96;
pub const BAND_LO: f32 = 30.0;
pub const BAND_HI: f32 = 20000.0;

/// The frame length for a sample rate: 1024 at 44.1/48 kHz, scaled up
/// with the rate so the frequency resolution stays the same.
pub fn frame_len(sr: f32, low_latency: bool) -> usize {
    let base = if sr > 132_000.0 {
        4096
    } else if sr > 66_000.0 {
        2048
    } else {
        1024
    };
    if low_latency {
        base / 2
    } else {
        base
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// 0..1
    pub depth: f32,
    pub sharpness: f32,
    pub selectivity: f32,
    pub speed: f32,
    pub low_hz: f32,
    pub high_hz: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            depth: 0.0,
            sharpness: 0.5,
            selectivity: 0.5,
            speed: 0.5,
            low_hz: 150.0,
            high_hz: 14000.0,
        }
    }
}

pub struct Suppressor {
    sr: f32,
    fft_big: SplitFft,
    fft_small: SplitFft,
    win_big: Vec<f32>,
    win_small: Vec<f32>,
    n: usize,
    hop: usize,
    pos: usize,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    zr: Vec<f32>,
    zi: Vec<f32>,
    m: Vec<f32>,
    pk: Vec<f32>,
    env: Vec<f32>,
    clip: Vec<f32>,
    prefix: Vec<f64>,
    red: Vec<f32>,
    /// log2 of each bin's frequency.
    lf: Vec<f32>,
    band_lo: [u16; BANDS],
    band_hi: [u16; BANDS],
    /// The band centre in (fractional) bins, for bands narrower than a bin.
    band_c: [f32; BANDS],
    pub settings: Settings,
    /// Display accumulators since the last publish (dB, max).
    pub spec_acc: [f32; BANDS],
    pub red_acc: [f32; BANDS],
    pub hops: u32,
    /// The largest reduction of the last hop (dB).
    pub max_red: f32,
}

impl Suppressor {
    pub fn new(sr: f32, low_latency: bool) -> Self {
        let big = frame_len(sr, false);
        let small = big / 2;
        let bins = big / 2 + 1;
        let mut s = Suppressor {
            sr,
            fft_big: SplitFft::new(big),
            fft_small: SplitFft::new(small),
            win_big: hann(big),
            win_small: hann(small),
            n: big,
            hop: big / 4,
            pos: 0,
            in_l: vec![0.0; big],
            in_r: vec![0.0; big],
            out_l: vec![0.0; big],
            out_r: vec![0.0; big],
            zr: vec![0.0; big],
            zi: vec![0.0; big],
            m: vec![0.0; bins],
            pk: vec![0.0; bins],
            env: vec![0.0; bins],
            clip: vec![0.0; bins],
            prefix: vec![0.0; bins + 1],
            red: vec![0.0; bins],
            lf: vec![0.0; bins],
            band_lo: [0; BANDS],
            band_hi: [0; BANDS],
            band_c: [0.0; BANDS],
            settings: Settings::default(),
            spec_acc: [-200.0; BANDS],
            red_acc: [0.0; BANDS],
            hops: 0,
            max_red: 0.0,
        };
        s.configure(low_latency);
        s
    }

    /// Choose the frame size and clear the state (no allocation).
    pub fn configure(&mut self, low_latency: bool) {
        self.n = frame_len(self.sr, low_latency);
        self.hop = self.n / 4;
        self.reset();
        let bin_hz = self.sr / self.n as f32;
        let half = self.n / 2;
        for k in 0..=half {
            self.lf[k] = (k.max(1) as f32 * bin_hz).log2();
        }
        let ratio = BAND_HI / BAND_LO;
        for b in 0..BANDS {
            let f0 = BAND_LO * ratio.powf(b as f32 / BANDS as f32);
            let f1 = BAND_LO * ratio.powf((b + 1) as f32 / BANDS as f32);
            let lo = ((f0 / bin_hz).round() as usize).clamp(1, half);
            let hi = (((f1 / bin_hz).round() as usize).saturating_sub(1)).clamp(lo, half);
            self.band_lo[b] = lo as u16;
            self.band_hi[b] = hi as u16;
            self.band_c[b] = ((f0 * f1).sqrt() / bin_hz).clamp(1.0, (half - 1) as f32);
        }
    }

    pub fn reset(&mut self) {
        self.pos = 0;
        for v in [
            &mut self.in_l,
            &mut self.in_r,
            &mut self.out_l,
            &mut self.out_r,
        ] {
            v.fill(0.0);
        }
        self.red.fill(0.0);
        self.spec_acc = [-200.0; BANDS];
        self.red_acc = [0.0; BANDS];
        self.max_red = 0.0;
    }

    /// The latency in samples (the frame length).
    pub fn latency(&self) -> usize {
        self.n
    }

    pub fn frame(&self) -> usize {
        self.n
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let i = self.n - self.hop + self.pos;
        self.in_l[i] = l;
        self.in_r[i] = r;
        let y = (self.out_l[self.pos], self.out_r[self.pos]);
        self.pos += 1;
        if self.pos == self.hop {
            self.pos = 0;
            self.run_hop();
        }
        y
    }

    fn run_hop(&mut self) {
        let n = self.n;
        let h = self.hop;
        let half = n / 2;
        let (fft, win) = if n == self.fft_big.len() {
            (&self.fft_big, &self.win_big)
        } else {
            (&self.fft_small, &self.win_small)
        };
        let zr = &mut self.zr[..n];
        let zi = &mut self.zi[..n];
        for k in 0..n {
            zr[k] = win[k] * self.in_l[k];
            zi[k] = win[k] * self.in_r[k];
        }
        fft.forward(zr, zi);

        // Linked power spectrum in dB (a full-scale sine reads 0 dB).
        let off = -20.0 * (n as f32 / 4.0).log10();
        for k in 0..=half {
            // X = Z[k], Y = conj(Z[n - k]); L = (X + Y) / 2, R = (X - Y) / 2i.
            let j = (n - k) % n;
            let (xr, xi, yr, yi) = (zr[k], zi[k], zr[j], -zi[j]);
            let (lr, li) = (0.5 * (xr + yr), 0.5 * (xi + yi));
            let (rr, ri) = (0.5 * (xi - yi), -0.5 * (xr - yr));
            let p = 0.5 * (lr * lr + li * li + rr * rr + ri * ri);
            self.m[k] = 3.010_3 * crate::chain::fast_log2(p + 1e-24) + off;
        }

        // The envelope: a running maximum (so harmonics join up), then
        // a mean in dB over a window a fraction of an octave wide, twice
        // more with the peaks clipped so a resonance cannot lift it.
        let bin_hz = self.sr / n as f32;
        let hm = ((94.0 / bin_hz).round() as usize).max(1);
        for k in 0..=half {
            let a = k.saturating_sub(hm);
            let b = (k + hm).min(half);
            let mut mx = -400.0f32;
            for &v in &self.m[a..=b] {
                mx = mx.max(v);
            }
            self.pk[k] = mx;
        }
        let st = self.settings;
        let oct = 1.5 * (0.25f32 / 1.5).powf(st.sharpness.clamp(0.0, 1.0));
        let frac = (oct * 0.5).exp2() - 1.0;
        let wmin = 2 * hm + 2;
        let wmax = (half / 3).max(wmin);
        let width = |k: usize| ((k as f32 * frac).round() as usize).clamp(wmin, wmax);
        mean_into(&self.pk, &mut self.env, &mut self.prefix, half, &width);
        for _ in 0..2 {
            for k in 0..=half {
                self.clip[k] = self.pk[k].min(self.env[k] + 1.5);
            }
            mean_into(&self.clip, &mut self.env, &mut self.prefix, half, &width);
        }

        // Reduction per bin.
        let depth = st.depth.clamp(0.0, 1.0);
        let thr = 12.0 * st.selectivity.clamp(0.0, 1.0);
        let cap = 24.0 * depth;
        let hop_ms = h as f32 * 1000.0 / self.sr;
        let speed = st.speed.clamp(0.0, 1.0);
        let att_ms = 40.0 * (0.05f32).powf(speed);
        let rel_ms = 400.0 * (1.0f32 / 12.0).powf(speed);
        let aa = 1.0 - (-hop_ms / att_ms).exp();
        let ar = 1.0 - (-hop_ms / rel_ms).exp();
        let llo = st.low_hz.max(10.0).log2();
        let lhi = st.high_hz.max(st.low_hz + 1.0).log2();
        const TAPER: f32 = 1.0 / 3.0;
        const KNEE: f32 = 2.0;
        let mut max_red = 0.0f32;
        for k in 0..=half {
            let mut t = 0.0;
            if depth > 0.0 && k > 0 {
                let over = self.m[k] - self.env[k] - thr;
                let soft = if over <= -KNEE {
                    0.0
                } else if over < KNEE {
                    (over + KNEE) * (over + KNEE) / (4.0 * KNEE)
                } else {
                    over
                };
                let lf = self.lf[k];
                let wl = ((lf - llo) / TAPER + 1.0).clamp(0.0, 1.0);
                let wh = ((lhi - lf) / TAPER + 1.0).clamp(0.0, 1.0);
                // Depth 100 % pulls a peak back 2.5 times its excess over
                // the threshold, but never below the envelope itself.
                let excess = (self.m[k] - self.env[k]).max(0.0);
                t = (soft * depth * 2.5).min(cap).min(excess) * wl * wh;
            }
            let r = &mut self.red[k];
            *r += if t > *r { aa } else { ar } * (t - *r);
            if *r < 1e-6 {
                *r = 0.0;
            }
            max_red = max_red.max(*r);
        }
        self.max_red = max_red;

        // Apply, spread a little to the neighbouring bins so the whole
        // main lobe of a resonant partial moves together.
        if max_red > 0.0 {
            for k in 0..=half {
                let a = self.red[k.saturating_sub(1)];
                let b = self.red[(k + 1).min(half)];
                let db = self.red[k].max(0.7 * a.max(b));
                if db > 0.0 {
                    let g = crate::chain::fast_exp2(db * (-1.0 / 6.020_6));
                    zr[k] *= g;
                    zi[k] *= g;
                    if k > 0 && k < half {
                        zr[n - k] *= g;
                        zi[n - k] *= g;
                    }
                }
            }
        }

        // Overlap-add (Hann squared at 75 % sums to 1.5).
        self.out_l.copy_within(h..n, 0);
        self.out_r.copy_within(h..n, 0);
        self.out_l[n - h..n].fill(0.0);
        self.out_r[n - h..n].fill(0.0);
        if max_red > 0.0 {
            fft.inverse_unscaled(zr, zi);
            let norm = 1.0 / (1.5 * n as f32);
            for k in 0..n {
                let w = win[k] * norm;
                self.out_l[k] += w * zr[k];
                self.out_r[k] += w * zi[k];
            }
        } else {
            // Nothing reduced: the inverse transform would give the
            // windowed input back, so skip it.
            let norm = 1.0 / 1.5;
            for k in 0..n {
                let w = win[k] * win[k] * norm;
                self.out_l[k] += w * self.in_l[k];
                self.out_r[k] += w * self.in_r[k];
            }
        }
        self.in_l.copy_within(h..n, 0);
        self.in_r.copy_within(h..n, 0);

        // Display.
        for b in 0..BANDS {
            let (lo, hi) = (self.band_lo[b] as usize, self.band_hi[b] as usize);
            let mut s = -200.0f32;
            let mut rd = 0.0f32;
            if f1_narrow(lo, hi) {
                // Narrower than a bin: interpolate between the bins.
                let c = self.band_c[b];
                let i = c as usize;
                let t = c - i as f32;
                s = self.m[i] + t * (self.m[i + 1] - self.m[i]);
                rd = self.red[i] + t * (self.red[i + 1] - self.red[i]);
            } else {
                for k in lo..=hi {
                    s = s.max(self.m[k]);
                    rd = rd.max(self.red[k]);
                }
            }
            self.spec_acc[b] = self.spec_acc[b].max(s);
            self.red_acc[b] = self.red_acc[b].max(rd);
        }
        self.hops += 1;
    }

    /// Hops per second, for publishing the display at a modest rate.
    pub fn hop_len(&self) -> usize {
        self.hop
    }
}

/// `dst[k]` = mean of `src` over `k - width(k) ..= k + width(k)`.
fn mean_into(
    src: &[f32],
    dst: &mut [f32],
    prefix: &mut [f64],
    half: usize,
    width: &dyn Fn(usize) -> usize,
) {
    prefix[0] = 0.0;
    for k in 0..=half {
        prefix[k + 1] = prefix[k] + src[k] as f64;
    }
    for k in 0..=half {
        let w = width(k);
        let a = k.saturating_sub(w);
        let b = (k + w).min(half);
        dst[k] = ((prefix[b + 1] - prefix[a]) / (b - a + 1) as f64) as f32;
    }
}

#[inline]
fn f1_narrow(lo: usize, hi: usize) -> bool {
    hi <= lo + 1
}
