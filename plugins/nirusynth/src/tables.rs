//! Band-limited single-cycle tables: the analogue shapes (saw, triangle,
//! sine) and four wavetables of eight frames each (dark organ, choir,
//! metal, bowed drone), every frame stored at ten mip levels with half as
//! many harmonics per level, so an oscillator can always pick a level whose
//! top harmonic stays clear of the audible alias band.
//!
//! Built once per process from harmonic spectra with an inverse FFT.
// Parallel per-slot arrays read best with an index.
#![allow(clippy::needless_range_loop)]
use niruaudio::dsp::fft::{Complex, Fft};
use std::f64::consts::PI;
use std::sync::OnceLock;

pub const MIPS: usize = 10;
/// Frames in each wavetable.
pub const FRAMES: usize = 8;
/// Extra samples after each cycle (copies of the first two) so a linear
/// read never wraps.
pub const GUARD: usize = 2;
/// Harmonics at mip level 0.
pub const TOP: usize = 512;

/// Harmonics kept at mip level `k`.
pub const fn mip_harmonics(k: usize) -> usize {
    TOP >> k
}

/// Samples per cycle at mip level `k`: sixteen per top harmonic, at least
/// 2048, so the images of the linear read stay near -75 dB or lower.
pub const fn mip_size(k: usize) -> usize {
    let s = 16 * mip_harmonics(k);
    if s < 2048 {
        2048
    } else {
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    Saw = 0,
    Tri = 1,
    Sine = 2,
    Organ = 3,
    Choir = 4,
    Metal = 5,
    Drone = 6,
}

pub const TABLES: usize = 7;

impl Table {
    pub fn frames(self) -> usize {
        match self {
            Table::Saw | Table::Tri | Table::Sine => 1,
            _ => FRAMES,
        }
    }

    /// The table's cycle is this many times longer than the note: the metal
    /// table holds partials at quarter-harmonic spacing, so its spectrum can
    /// be inharmonic relative to the note.
    pub fn divisor(self) -> f32 {
        match self {
            Table::Metal => 4.0,
            _ => 1.0,
        }
    }
}

pub struct Tables {
    data: Vec<f32>,
    mip_off: [usize; MIPS],
    frame_len: usize,
    table_off: [usize; TABLES],
}

impl Tables {
    /// The shared tables (built on first use, about 4 MB).
    pub fn get() -> &'static Tables {
        static T: OnceLock<Tables> = OnceLock::new();
        T.get_or_init(build)
    }

    /// One cycle (plus `GUARD` samples) of `table`, `frame`, mip `mip`.
    #[inline]
    pub fn cycle(&self, table: Table, frame: usize, mip: usize) -> &[f32] {
        let frame = frame.min(table.frames() - 1);
        let mip = mip.min(MIPS - 1);
        let o = self.table_off[table as usize] + frame * self.frame_len + self.mip_off[mip];
        &self.data[o..o + mip_size(mip) + GUARD]
    }
}

/// Amplitude and phase (radians, of a sine) of harmonics 1..=TOP.
type Spectrum = Vec<(f64, f64)>;

fn hash(n: u32) -> f64 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f64 / 16_777_216.0
}

fn empty() -> Spectrum {
    vec![(0.0, 0.0); TOP + 1]
}

fn random_phase(seed: u32, h: usize) -> f64 {
    2.0 * PI * hash(seed.wrapping_mul(7919).wrapping_add(h as u32))
}

fn analogue(t: Table) -> Spectrum {
    let mut s = empty();
    for h in 1..=TOP {
        let hf = h as f64;
        s[h] = match t {
            // A rising ramp, 2p - 1.
            Table::Saw => (2.0 / (PI * hf), PI),
            Table::Tri if h % 2 == 1 => {
                let sign = if (h / 2) % 2 == 0 { 0.0 } else { PI };
                (8.0 / (PI * PI * hf * hf), sign)
            }
            Table::Sine if h == 1 => (1.0, 0.0),
            _ => (0.0, 0.0),
        };
    }
    s
}

/// Dark organ: stopped flute, diapason, principal chorus, mixtures and a
/// reed, in that order across the frames.
fn organ(frame: usize) -> Spectrum {
    let mut s = empty();
    let reg: [&[(usize, f64)]; 6] = [
        &[(1, 1.0), (3, 0.12), (5, 0.03)],
        &[
            (1, 1.0),
            (2, 0.45),
            (3, 0.25),
            (4, 0.12),
            (5, 0.08),
            (6, 0.05),
        ],
        &[(1, 1.0), (2, 0.8), (3, 0.2), (4, 0.35), (6, 0.1), (8, 0.12)],
        &[(1, 1.0), (2, 0.8), (3, 0.6), (4, 0.4), (6, 0.2), (8, 0.15)],
        &[(1, 1.0), (2, 0.8), (3, 0.6), (4, 0.6), (6, 0.3), (8, 0.3)],
        &[
            (1, 1.0),
            (2, 0.8),
            (3, 0.6),
            (4, 0.6),
            (5, 0.3),
            (6, 0.45),
            (8, 0.45),
            (10, 0.25),
            (12, 0.3),
            (16, 0.2),
        ],
    ];
    let reed = |h: usize| {
        let hf = h as f64;
        // A brassy reed: slow roll-off with a broad bump around h 6..10.
        let bump = 1.0 + 1.2 * (-((hf - 8.0) / 5.0).powi(2)).exp();
        bump / hf.powf(0.9)
    };
    for h in 1..=TOP {
        let ph = random_phase(11, h);
        let pipe = |r: &[(usize, f64)]| {
            r.iter()
                .find(|(k, _)| *k == h)
                .map(|(_, a)| *a)
                .unwrap_or(0.0)
                // Each pipe has a little wind noise in its upper partials.
                + if h > 1 { 0.004 / h as f64 } else { 0.0 }
        };
        let a = match frame {
            0..=5 => pipe(reg[frame]),
            6 => reed(h) * if h <= 40 { 1.0 } else { 0.5 },
            _ => 0.7 * pipe(reg[5]) + 0.5 * reed(h),
        };
        s[h] = (a, ph);
    }
    s
}

/// Formants of sung vowels (frequency Hz, bandwidth Hz, gain dB).
pub const VOWELS: [[(f64, f64, f64); 3]; 5] = [
    // A
    [
        (650.0, 80.0, 0.0),
        (1080.0, 90.0, -6.0),
        (2650.0, 120.0, -7.0),
    ],
    // E
    [
        (400.0, 70.0, 0.0),
        (1700.0, 80.0, -9.0),
        (2600.0, 100.0, -12.0),
    ],
    // I
    [
        (290.0, 60.0, 0.0),
        (1870.0, 90.0, -15.0),
        (2800.0, 100.0, -18.0),
    ],
    // O
    [
        (400.0, 70.0, 0.0),
        (800.0, 80.0, -10.0),
        (2600.0, 100.0, -20.0),
    ],
    // U
    [
        (350.0, 60.0, 0.0),
        (600.0, 80.0, -20.0),
        (2700.0, 100.0, -32.0),
    ],
];

/// Choir: vowel spectra on a soft glottal source, U O A E I and a hum.
fn choir(frame: usize) -> Spectrum {
    let mut s = empty();
    // Frames: U, O, between O and A, A, between A and E, E, I, hum (U, darker).
    let mix: (usize, usize, f64) = match frame {
        0 => (4, 4, 0.0),
        1 => (3, 3, 0.0),
        2 => (3, 0, 0.5),
        3 => (0, 0, 0.0),
        4 => (0, 1, 0.5),
        5 => (1, 1, 0.0),
        6 => (2, 2, 0.0),
        _ => (4, 3, 0.3),
    };
    let fref = 130.0;
    for h in 1..=TOP {
        let f = h as f64 * fref;
        let env = |v: usize| {
            VOWELS[v]
                .iter()
                .map(|&(ff, bw, db)| {
                    let w = bw.max(90.0) * 1.6;
                    10f64.powf(db / 20.0) * (-0.5 * ((f - ff) / w).powi(2)).exp()
                })
                .sum::<f64>()
        };
        let e = env(mix.0) * (1.0 - mix.2) + env(mix.1) * mix.2;
        let source = if frame == 7 {
            1.0 / (h as f64).powf(1.6)
        } else {
            1.0 / h as f64
        };
        s[h] = (source * (0.03 + e), random_phase(23 + frame as u32, h));
    }
    s
}

/// Metal: partials at quarter-harmonic spacing (the table plays at a
/// quarter of the note, so h = 4 is the note): bells, chimes, gongs, plates.
fn metal(frame: usize) -> Spectrum {
    let mut s = empty();
    let mut add = |h: usize, a: f64| {
        if (1..=TOP).contains(&h) {
            s[h].0 += a;
        }
    };
    match frame {
        // A minor-third bell: hum, prime, tierce, quint, nominal and up.
        0 => {
            for (r, a) in [
                (0.5, 0.6),
                (1.0, 1.0),
                (1.2, 0.7),
                (1.5, 0.5),
                (2.0, 0.8),
                (2.5, 0.4),
                (3.0, 0.35),
                (4.2, 0.25),
                (5.4, 0.2),
            ] {
                add((r * 4.0f64).round() as usize, a);
            }
        }
        // A free bar (chime): 1, 2.76, 5.40, 8.93, 13.34.
        1 => {
            for (r, a) in [
                (1.0, 1.0),
                (2.756, 0.6),
                (5.404, 0.4),
                (8.933, 0.3),
                (13.34, 0.2),
            ] {
                add((r * 4.0f64).round() as usize, a);
            }
        }
        // A gong: a cluster of close, unrelated partials.
        2 => {
            for (i, h) in [4, 6, 8, 10, 11, 14, 15, 19, 23, 29, 31, 37]
                .iter()
                .enumerate()
            {
                add(*h, 1.0 / (1.0 + i as f64).sqrt());
            }
        }
        // A plate: sparse primes up to the 120th.
        3 => {
            for h in primes(120) {
                add(h, 0.8 / (h as f64).sqrt() * (0.5 + hash(h as u32)));
            }
            add(4, 0.6);
        }
        // An anvil: a few strong, high clanks.
        4 => {
            for (h, a) in [
                (4, 1.0),
                (9, 0.7),
                (13, 0.8),
                (19, 0.6),
                (26, 0.5),
                (34, 0.45),
                (41, 0.4),
                (53, 0.3),
            ] {
                add(h, a);
            }
        }
        // Ring-modulated pairs around odd multiples of the note.
        5 => {
            for k in [1usize, 3, 5, 7, 9] {
                add(4 * k - 1, 1.0 / k as f64);
                add(4 * k + 1, 1.0 / k as f64);
            }
        }
        // A harsh scrape: every prime up to 300.
        6 => {
            for h in primes(300) {
                add(h, 1.0 / (h as f64).powf(0.4));
            }
        }
        // Industrial: the note, its sub and a dense inharmonic wash.
        _ => {
            add(2, 0.7);
            add(4, 1.0);
            for h in primes(400) {
                add(h, 0.6 / (h as f64).sqrt());
            }
        }
    }
    for h in 1..=TOP {
        s[h].1 = random_phase(37 + frame as u32, h);
    }
    s
}

fn primes(max: usize) -> Vec<usize> {
    (5..=max)
        .filter(|&n| (2..n).take_while(|d| d * d <= n).all(|d| n % d != 0))
        .collect()
}

/// Bowed drone: a bowed-string spectrum whose bow moves from over the
/// fingerboard (soft) to near the bridge (glassy), then hollow reed drones.
fn drone(frame: usize) -> Spectrum {
    let mut s = empty();
    let f = frame as f64;
    let beta = 0.3 - 0.035 * f;
    let roll = 1.5 - 0.1 * f;
    let odd = if frame >= 4 { (f - 3.0) * 0.25 } else { 0.0 };
    for h in 1..=TOP {
        let hf = h as f64;
        let bow = (PI * hf * beta).sin().abs().max(0.05);
        let body = 1.0
            + 0.6 * (-((hf * 110.0 - 480.0) / 160.0).powi(2)).exp()
            + 0.4 * (-((hf * 110.0 - 2900.0) / 600.0).powi(2)).exp();
        let o = if h % 2 == 1 { 1.0 + odd } else { 1.0 };
        s[h] = (
            bow * body * o / hf.powf(roll),
            random_phase(53 + frame as u32, h),
        );
    }
    s
}

fn spectrum(t: Table, frame: usize) -> Spectrum {
    match t {
        Table::Saw | Table::Tri | Table::Sine => analogue(t),
        Table::Organ => organ(frame),
        Table::Choir => choir(frame),
        Table::Metal => metal(frame),
        Table::Drone => drone(frame),
    }
}

fn build() -> Tables {
    let mut mip_off = [0usize; MIPS];
    let mut frame_len = 0;
    for (k, off) in mip_off.iter_mut().enumerate() {
        *off = frame_len;
        frame_len += mip_size(k) + GUARD;
    }
    let all = [
        Table::Saw,
        Table::Tri,
        Table::Sine,
        Table::Organ,
        Table::Choir,
        Table::Metal,
        Table::Drone,
    ];
    let mut table_off = [0usize; TABLES];
    let mut total = 0;
    for t in all {
        table_off[t as usize] = total;
        total += t.frames() * frame_len;
    }
    let mut data = vec![0.0f32; total];
    let ffts: Vec<Fft> = (0..MIPS).map(|k| Fft::new(mip_size(k))).collect();
    let mut buf: Vec<Complex> = Vec::new();
    for t in all {
        for frame in 0..t.frames() {
            let spec = spectrum(t, frame);
            let mut scale = 1.0f32;
            for k in 0..MIPS {
                let n = mip_size(k);
                buf.clear();
                buf.resize(n, Complex::ZERO);
                let top = mip_harmonics(k).min(n / 2 - 1);
                let half = n as f64 * 0.5;
                for (h, &(a, ph)) in spec.iter().enumerate().take(top + 1).skip(1) {
                    if a == 0.0 {
                        continue;
                    }
                    let re = (half * a * ph.sin()) as f32;
                    let im = (-half * a * ph.cos()) as f32;
                    buf[h] = Complex::new(re, im);
                    buf[n - h] = Complex::new(re, -im);
                }
                ffts[k].inverse(&mut buf);
                if k == 0 && t as usize >= Table::Organ as usize {
                    // Wavetables are matched in loudness (RMS 0.5) with a
                    // peak limit, so moving through the frames keeps the level.
                    let rms = (buf.iter().map(|c| c.re * c.re).sum::<f32>() / n as f32).sqrt();
                    let peak = buf.iter().map(|c| c.re.abs()).fold(0.0f32, f32::max);
                    scale = (0.5 / rms.max(1e-9)).min(1.5 / peak.max(1e-9));
                }
                let o = table_off[t as usize] + frame * frame_len + mip_off[k];
                for i in 0..n {
                    data[o + i] = buf[i].re * scale;
                }
                for g in 0..GUARD {
                    data[o + n + g] = data[o + g];
                }
            }
        }
    }
    Tables {
        data,
        mip_off,
        frame_len,
        table_off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saw_is_a_rising_ramp_and_mips_lose_harmonics() {
        let t = Tables::get();
        let c = t.cycle(Table::Saw, 0, 0);
        let n = mip_size(0);
        // Away from the jump, the band-limited ramp follows 2p - 1.
        for i in [n / 8, n / 4, n / 2, 3 * n / 4] {
            let p = i as f32 / n as f32;
            assert!((c[i] - (2.0 * p - 1.0)).abs() < 0.02, "{i} {}", c[i]);
        }
        // The last level is a pure sine.
        let s = t.cycle(Table::Saw, 0, MIPS - 1);
        let m = mip_size(MIPS - 1);
        let peak = s[..m].iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!((peak - 2.0 / std::f32::consts::PI).abs() < 0.01, "{peak}");
    }

    #[test]
    fn wavetables_are_level_matched() {
        let t = Tables::get();
        for tab in [Table::Organ, Table::Choir, Table::Metal, Table::Drone] {
            for f in 0..FRAMES {
                let c = t.cycle(tab, f, 0);
                let n = mip_size(0);
                let rms = (c[..n].iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
                assert!(rms > 0.2 && rms < 0.55, "{tab:?} {f} {rms}");
                assert!(c.iter().all(|v| v.is_finite()));
            }
        }
    }
}
