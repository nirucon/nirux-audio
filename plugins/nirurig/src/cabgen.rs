//! Our own cabinet impulse responses, generated from a model: the speaker
//! (its low resonance, an open back's dipole loss, the cone's peaks, the
//! high roll-off and the dust cap's presence), the mic (its own curve,
//! the proximity effect, where it points on the cone, off axis), the box
//! (early reflections inside the cabinet), the neighbouring cones and the
//! floor. The magnitude is built on a fine frequency grid and turned into
//! a minimum-phase response (real cepstrum); the reflections and the mic
//! distances are added in time. Two mics are blended with their real
//! distance difference, so they comb like two mics on a real cab.
//!
//! Runs on the loader thread (it allocates); the audio thread only ever
//! sees the finished convolver.
use crate::voicing::CabVoicing;
use niruaudio::dsp::fft::{Complex, Fft};

/// The mic models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mic {
    /// A cardioid dynamic: presence peak, firm low end, rolled top.
    Dynamic,
    /// A figure-8 ribbon: dark, smooth top, strong proximity effect.
    Ribbon,
    /// A cardioid condenser: flat and open, a little air.
    Condenser,
}

impl Mic {
    pub fn from_index(i: usize) -> Mic {
        match i {
            1 => Mic::Ribbon,
            2 => Mic::Condenser,
            _ => Mic::Dynamic,
        }
    }
}

/// Where a mic stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicPlace {
    pub mic: Mic,
    /// 0 at the dust cap, 1 at the cone's edge.
    pub pos: f32,
    /// Centimetres from the grille.
    pub dist_cm: f32,
    /// 0 straight on, 1 angled 45 degrees away.
    pub axis: f32,
}

const SOUND: f64 = 343.0;
/// The frequency grid of the design (bins of the cepstrum FFT).
const NFFT: usize = 16384;

fn hp2_db(f: f64, f0: f64, q: f64) -> f64 {
    let r = f / f0;
    let r2 = r * r;
    let den = (1.0 - r2).powi(2) + (r / q).powi(2);
    10.0 * (r2 * r2 / den).log10()
}

fn lp2_db(f: f64, f0: f64, q: f64) -> f64 {
    let r = f / f0;
    let r2 = r * r;
    let den = (1.0 - r2).powi(2) + (r / q).powi(2);
    10.0 * (1.0 / den).log10()
}

fn lpn_db(f: f64, f0: f64, order: f64) -> f64 {
    -10.0 * (1.0 + (f / f0).powf(2.0 * order)).log10()
}

fn hp1_db(f: f64, f0: f64) -> f64 {
    let r = f / f0;
    10.0 * (r * r / (1.0 + r * r)).log10()
}

/// An analog peaking EQ's magnitude (dB).
fn peak_db(f: f64, f0: f64, db: f64, q: f64) -> f64 {
    if db.abs() < 1e-6 {
        return 0.0;
    }
    let a = 10f64.powf(db / 40.0);
    let r = f / f0;
    // |H|^2 = ((1 - r^2)^2 + (r A / Q)^2) / ((1 - r^2)^2 + (r / (A Q))^2),
    // divided through by r^2.
    let x = r - 1.0 / r;
    let num = x * x + (a / q).powi(2);
    let den = x * x + (1.0 / (a * q)).powi(2);
    10.0 * (num / den).log10()
}

/// A shelf (dB) with its half-gain at `f0`: low when `low`.
fn shelf_db(f: f64, f0: f64, db: f64, low: bool) -> f64 {
    let r = if low { f0 / f } else { f / f0 };
    db * r * r / (1.0 + r * r)
}

/// The magnitude (dB) of the speaker and mic at `f`.
pub fn magnitude_db(cab: &CabVoicing, m: &MicPlace, f: f64) -> f64 {
    let f = f.max(1.0);
    let pos = m.pos.clamp(0.0, 1.0) as f64;
    let axis = m.axis.clamp(0.0, 1.0) as f64;
    let dist = m.dist_cm.max(0.0) as f64;
    let mut db = 0.0;
    // The speaker in its box.
    db += hp2_db(f, cab.res_hz as f64, cab.res_q as f64);
    if cab.open > 0.0 {
        db += cab.open as f64 * hp1_db(f, cab.open_hz as f64);
    }
    for (pf, pd, pq) in &cab.peaks {
        db += peak_db(f, *pf as f64, *pd as f64, *pq as f64);
    }
    // The cone's top end: brighter at the cap, darker at the edge and
    // off axis.
    let hf = cab.hf_hz as f64 * (1.3 - 0.65 * pos) * (1.0 - 0.3 * axis);
    db += lpn_db(f, hf, cab.hf_order as f64);
    db += peak_db(f, cab.cap_hz as f64, cab.cap_db as f64 * (1.0 - pos), 1.4);
    db += peak_db(f, 320.0, 2.0 * pos, 0.8);
    db += shelf_db(f, 3500.0, -7.0 * axis, false);
    // The mic.
    let (prox_max, mic_db) = match m.mic {
        Mic::Dynamic => (
            7.0,
            hp2_db(f, 60.0, 0.7) + peak_db(f, 5500.0, 5.0, 1.3) + lp2_db(f, 13500.0, 0.7),
        ),
        Mic::Ribbon => (
            11.0,
            hp2_db(f, 25.0, 0.7)
                + lp2_db(f, 8500.0, 0.6)
                + peak_db(f, 150.0, 1.5, 0.8)
                + peak_db(f, 2500.0, -1.0, 1.0),
        ),
        Mic::Condenser => (
            4.5,
            hp2_db(f, 28.0, 0.7) + shelf_db(f, 9000.0, 2.5, false) + peak_db(f, 3000.0, 1.5, 1.0),
        ),
    };
    db += mic_db;
    // Proximity: a low shelf that grows as the mic comes closer.
    let prox = prox_max * (-dist / 6.0).exp();
    db += shelf_db(f, 180.0, prox, true);
    db
}

/// A minimum-phase impulse response for a magnitude (dB per bin up to
/// Nyquist, `NFFT / 2 + 1` bins), `len` samples long.
fn min_phase(db: &[f64], len: usize) -> Vec<f32> {
    let n = NFFT;
    let fft = Fft::new(n);
    let mut x = vec![Complex::new(0.0, 0.0); n];
    // log|H|, mirrored.
    for k in 0..=n / 2 {
        let v = (db[k] / 20.0 * std::f64::consts::LN_10) as f32;
        x[k] = Complex::new(v, 0.0);
        if k > 0 && k < n / 2 {
            x[n - k] = Complex::new(v, 0.0);
        }
    }
    fft.inverse(&mut x);
    // Fold the real cepstrum onto the causal side.
    for (k, v) in x.iter_mut().enumerate() {
        let w = if k == 0 || k == n / 2 {
            1.0
        } else if k < n / 2 {
            2.0
        } else {
            0.0
        };
        *v = Complex::new(v.re * w, 0.0);
    }
    fft.forward(&mut x);
    // exp of the complex log spectrum.
    for v in x.iter_mut() {
        let m = v.re.exp();
        let (s, c) = v.im.sin_cos();
        *v = Complex::new(m * c, m * s);
    }
    fft.inverse(&mut x);
    let mut h: Vec<f32> = x.iter().take(len).map(|v| v.re).collect();
    // Fade the last 10 % so the cut leaves no edge.
    let fade = (len / 10).max(1);
    for i in 0..fade {
        let k = len - fade + i;
        let w = 0.5 + 0.5 * (std::f32::consts::PI * (i as f32 + 1.0) / fade as f32).cos();
        h[k] *= w;
    }
    h
}

/// Add `g` times `src` delayed by `d` samples (fractional, linear) to `dst`.
fn add_delayed(dst: &mut [f32], src: &[f32], d: f64, g: f32) {
    if d < 0.0 {
        return;
    }
    let i = d.floor() as usize;
    let fr = (d - i as f64) as f32;
    for (k, s) in src.iter().enumerate() {
        let a = i + k;
        if a < dst.len() {
            dst[a] += s * g * (1.0 - fr);
        }
        if a + 1 < dst.len() {
            dst[a + 1] += s * g * fr;
        }
    }
}

/// The length of a generated IR at `sr` (about 46 ms, at most the FFT
/// size, so very high rates get a slightly shorter IR).
pub fn ir_len(sr: f32) -> usize {
    ((0.046 * sr) as usize).clamp(256, NFFT)
}

/// One mic on one cab, at `sr`, with the given lead delay (samples).
fn one_mic(cab: &CabVoicing, m: &MicPlace, sr: f32, lead: f64) -> Vec<f32> {
    let len = ir_len(sr);
    let bins = NFFT / 2 + 1;
    let db: Vec<f64> = (0..bins)
        .map(|k| {
            let f = k as f64 * sr as f64 / NFFT as f64;
            if f > sr as f64 * 0.47 {
                // Fade toward Nyquist (no ringing at the top).
                magnitude_db(cab, m, sr as f64 * 0.47)
                    - 40.0 * (f / (sr as f64 * 0.47) - 1.0) * 10.0
            } else {
                magnitude_db(cab, m, f.max(5.0))
            }
        })
        .collect();
    let h = min_phase(&db, len);
    let mut out = vec![0.0f32; len];
    add_delayed(&mut out, &h, lead, 1.0);
    let srd = sr as f64;
    let d = (m.dist_cm.max(0.0) as f64) / 100.0;
    // The other cones: further away, so they arrive later and quieter;
    // they comb more as the mic moves back.
    if cab.speakers > 1 && cab.spread_m > 0.0 {
        let s = cab.spread_m as f64;
        let others = (cab.speakers - 1).min(3);
        for k in 0..others {
            let off = s * (1.0 + k as f64 * 0.9);
            let path = (d * d + off * off).sqrt() + 0.02;
            let extra = (path - d) / SOUND * srd;
            let g = (0.22 * (d / (d + 0.08)) / (1.0 + k as f64)) as f32;
            add_delayed(&mut out, &h, lead + extra, g);
        }
    }
    // The floor: a reflection that matters from about 10 cm on.
    if d > 0.02 {
        let h_floor = 0.35;
        let path = (d * d + 4.0 * h_floor * h_floor).sqrt();
        let extra = (path - d) / SOUND * srd;
        let g = (0.32 * (d / (d + 0.3))) as f32;
        add_delayed(&mut out, &h, lead + extra, g);
    }
    // Inside the box.
    for (i, ms) in cab.box_ms.iter().enumerate() {
        let lv = *cab.box_db.get(i).unwrap_or(&-18.0);
        let g = 10f32.powf(lv / 20.0);
        add_delayed(&mut out, &h, lead + (*ms as f64) * 0.001 * srd, g);
    }
    out
}

/// A cab with one or two mics. `blend` 0 is mic A only, 1 mic B only.
/// Returns the IR and its gain for pink noise in the guitar band (the
/// engine scales by its inverse, so cabs and mics change the tone, not
/// the level).
pub fn generate(cab: &CabVoicing, a: &MicPlace, b: &MicPlace, blend: f32, sr: f32) -> Vec<f32> {
    let blend = blend.clamp(0.0, 1.0);
    let use_a = blend < 0.999;
    let use_b = blend > 0.001;
    let srd = sr as f64;
    let ta = a.dist_cm.max(0.0) as f64 / 100.0 / SOUND * srd;
    let tb = b.dist_cm.max(0.0) as f64 / 100.0 / SOUND * srd;
    // The nearer mic starts at zero; the other keeps its real lag.
    let t0 = match (use_a, use_b) {
        (true, true) => ta.min(tb),
        (true, false) => ta,
        _ => tb,
    };
    let len = ir_len(sr);
    let mut out = vec![0.0f32; len];
    if use_a {
        let h = one_mic(cab, a, sr, ta - t0);
        for (o, v) in out.iter_mut().zip(&h) {
            *o += v * (1.0 - blend);
        }
    }
    if use_b {
        let h = one_mic(cab, b, sr, tb - t0);
        for (o, v) in out.iter_mut().zip(&h) {
            *o += v * blend;
        }
    }
    out
}

/// The RMS gain of `h` for pink noise between 80 Hz and 8 kHz.
pub fn pink_gain(h: &[f32], sr: f32) -> f32 {
    let n = 8192;
    let fft = Fft::new(n);
    let mut x = vec![Complex::new(0.0, 0.0); n];
    for (i, v) in h.iter().take(n).enumerate() {
        x[i] = Complex::new(*v, 0.0);
    }
    fft.forward(&mut x);
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for (k, v) in x.iter().enumerate().take(n / 2).skip(1) {
        let f = k as f64 * sr as f64 / n as f64;
        if !(80.0..=8000.0).contains(&f) {
            continue;
        }
        let w = 1.0 / f;
        num += v.norm_sqr() as f64 * w;
        den += w;
    }
    if den <= 0.0 {
        1.0
    } else {
        ((num / den).sqrt() as f32).max(1e-6)
    }
}
