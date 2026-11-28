//! Band-limited single-cycle tables: the analogue shapes (saw, triangle,
//! sine) and fourteen wavetables of eight frames each (dark organ, choir,
//! metal, bowed drone, and after 0.3.0 throat singing, rosin lyre, hurdy-gurdy,
//! horn, tape choir, glass, shortwave radio, organ plenum, cello and bass
//! bow, early digital PCM), every frame stored at ten mip levels with half as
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
    // Appended after 0.3.0 (the existing ones keep their data and order).
    Throat = 7,
    Rosin = 8,
    Hurdy = 9,
    Horn = 10,
    TapeVox = 11,
    Glass = 12,
    Radio = 13,
    Plenum = 14,
    Cello = 15,
    Pcm = 16,
}

pub const TABLES: usize = 17;

/// Every table, in storage order.
pub const ALL: [Table; TABLES] = [
    Table::Saw,
    Table::Tri,
    Table::Sine,
    Table::Organ,
    Table::Choir,
    Table::Metal,
    Table::Drone,
    Table::Throat,
    Table::Rosin,
    Table::Hurdy,
    Table::Horn,
    Table::TapeVox,
    Table::Glass,
    Table::Radio,
    Table::Plenum,
    Table::Cello,
    Table::Pcm,
];

/// The wavetable behind each wave choice from Organ on (`WAVES[4..]`).
pub const WAVE_TABLES: [Table; 14] = [
    Table::Organ,
    Table::Choir,
    Table::Metal,
    Table::Drone,
    Table::Throat,
    Table::Rosin,
    Table::Hurdy,
    Table::Horn,
    Table::TapeVox,
    Table::Glass,
    Table::Radio,
    Table::Plenum,
    Table::Cello,
    Table::Pcm,
];

impl Table {
    pub fn frames(self) -> usize {
        match self {
            Table::Saw | Table::Tri | Table::Sine => 1,
            _ => FRAMES,
        }
    }

    /// The table's cycle is this many times longer than the note: the metal,
    /// glass and radio tables hold partials at quarter-harmonic spacing, so
    /// their spectra can be inharmonic relative to the note; the rosin lyre,
    /// hurdy-gurdy and organ plenum use half-harmonic spacing for drone
    /// strings and 16' ranks an octave below.
    pub fn divisor(self) -> f32 {
        match self {
            Table::Metal | Table::Glass | Table::Radio => 4.0,
            Table::Rosin | Table::Hurdy | Table::Plenum => 2.0,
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

// ------------------------------------------ appended after 0.3.0

/// A Gaussian bump of width `w` around `c`.
fn bump(x: f64, c: f64, w: f64) -> f64 {
    (-0.5 * ((x - c) / w).powi(2)).exp()
}

/// A fixed roughness of `db` decibels (peak to peak) on harmonic `h`.
fn grain(seed: u32, h: usize, db: f64) -> f64 {
    10f64.powf(db * (hash(seed.wrapping_mul(131).wrapping_add(h as u32)) - 0.5) / 20.0)
}

/// Add `a` to harmonic `h` of `s` (out-of-range harmonics are dropped).
fn put(s: &mut Spectrum, h: usize, a: f64) {
    if (1..=TOP).contains(&h) {
        s[h].0 += a;
    }
}

fn with_phases(mut s: Spectrum, seed: u32) -> Spectrum {
    for h in 1..=TOP {
        s[h].1 = random_phase(seed, h);
    }
    s
}

/// Throat singing: a pressed drone with a low hum formant and one harmonic
/// sharpened out of it by a very narrow formant, the sung overtone. The
/// frames move that overtone from harmonic 6 to 13, so sweeping Shape
/// plays an overtone melody.
fn throat(frame: usize) -> Spectrum {
    let mut s = empty();
    let peak = 6.0 + frame as f64;
    for h in 1..=TOP {
        let hf = h as f64;
        let src = 1.0 / hf.powf(1.3);
        let hum = 1.0 + 2.0 * bump(hf, 2.5, 1.2);
        let sing = 22.0 * (peak / 6.0) * bump(hf, peak, 0.32);
        // The singer's upper formant region (about 2.8 kHz at 130 Hz).
        let upper = 0.6 * bump(hf * 130.0, 2800.0, 350.0);
        s[h].0 = src * (hum + sing + upper + 0.02);
    }
    with_phases(s, 61 + frame as u32)
}

/// One bowed string of a horse-hair lyre at half-harmonic spacing (index
/// 2n is harmonic n): rough rosin grain, a small nasal body, a weak
/// fundamental.
fn lyre_string(s: &mut Spectrum, ratio2: usize, gain: f64, roll: f64, rough: f64, seed: u32) {
    let fref = 196.0 * ratio2 as f64 / 2.0;
    for n in 1..=TOP {
        let h = n * ratio2;
        if h > TOP {
            break;
        }
        let nf = n as f64;
        let hz = nf * fref;
        let body = 0.5
            + 1.6 * bump(hz, 1100.0, 260.0)
            + 1.0 * bump(hz, 2600.0, 500.0)
            + 0.5 * bump(hz, 520.0, 120.0);
        let low = if n == 1 { 0.45 } else { 1.0 };
        put(
            s,
            h,
            gain * low * body * grain(seed, n, rough) / nf.powf(roll),
        );
    }
}

/// Rosin lyre (a bowed horse-hair lyre): frames 0 to 3 press the bow
/// harder (brighter, rougher); frames 4 to 7 add the open drone strings,
/// an octave below and a fifth above, more and more.
fn rosin(frame: usize) -> Spectrum {
    let mut s = empty();
    let f = frame.min(3) as f64;
    let roll = 1.4 - 0.18 * f;
    let rough = 8.0 + 2.5 * f;
    lyre_string(&mut s, 2, 1.0, roll, rough, 71);
    if frame >= 4 {
        let d = (frame - 3) as f64;
        lyre_string(&mut s, 1, 0.18 * d, roll + 0.1, rough, 72);
        if frame >= 5 {
            lyre_string(&mut s, 3, 0.12 * (d - 1.0), roll + 0.1, rough, 73);
        }
    }
    with_phases(s, 79 + frame as u32)
}

/// Hurdy-gurdy at half-harmonic spacing: the wheel-bowed melody string
/// (bright and nasal), the bourdon an octave below, the mouche a fifth
/// above, then the buzzing trompette (a rattling bridge: a flat, rasping
/// pulse spectrum) growing over frames 3 to 7.
fn hurdy(frame: usize) -> Spectrum {
    let mut s = empty();
    let string = |s: &mut Spectrum, ratio2: usize, gain: f64, roll: f64| {
        let fref = 262.0 * ratio2 as f64 / 2.0;
        for n in 1..=TOP {
            let h = n * ratio2;
            if h > TOP {
                break;
            }
            let nf = n as f64;
            let hz = nf * fref;
            let nasal = 1.0 + 2.0 * bump(hz, 1500.0, 450.0) + 0.8 * bump(hz, 3200.0, 600.0);
            put(s, h, gain * nasal / nf.powf(roll));
        }
    };
    string(&mut s, 2, 1.0, 1.0);
    if frame >= 1 {
        string(&mut s, 1, 0.35, 1.2);
    }
    if frame >= 2 {
        string(&mut s, 3, 0.25, 1.1);
    }
    if frame >= 3 {
        let buzz = [0.5, 1.0, 1.6, 2.4, 3.4][frame - 3];
        let w = 0.012;
        for m in 1..=TOP {
            let mf = m as f64;
            let x = std::f64::consts::PI * mf * w;
            let pulse = (x.sin() / x).abs().max(0.08);
            put(
                &mut s,
                m,
                buzz * 0.4 * pulse * grain(91, m, 6.0) / mf.powf(0.35),
            );
        }
    }
    with_phases(s, 97 + frame as u32)
}

/// Horns: birch-bark horn (hollow, odd harmonics), a goat horn (nasal),
/// then a bronze lur from soft to blaring (the brass spectrum widens as it
/// gets louder), and a rasping blare.
fn horn(frame: usize) -> Spectrum {
    let mut s = empty();
    for h in 1..=TOP {
        let hf = h as f64;
        let a = match frame {
            0 | 1 => {
                let roll = if frame == 0 { 1.7 } else { 1.35 };
                if h % 2 == 1 {
                    1.0 / hf.powf(roll)
                } else {
                    0.06 / hf.powf(roll + 0.2)
                }
            }
            2 => {
                let odd = if h % 2 == 1 { 1.5 } else { 1.0 };
                odd * (1.0 + 3.0 * bump(hf * 349.0, 1200.0, 300.0)) / hf.powf(1.15)
            }
            _ => {
                let (p, top) =
                    [(0.5, 2.5), (1.0, 3.5), (1.4, 5.0), (1.8, 7.5), (2.2, 9.0)][frame - 3];
                let rasp = if frame == 7 { grain(101, h, 8.0) } else { 1.0 };
                rasp * hf.powf(p) * (-hf / top).exp()
            }
        };
        // A little breath on every horn.
        s[h].0 = a + 0.003 / hf;
    }
    with_phases(s, 103 + frame as u32)
}

/// Tape choir: sung vowels by a section (wide formants) recorded on tape
/// (a low head bump, a steep loss above a few kHz). Later frames are worn
/// tapes: narrower, with a honk around 1 kHz.
fn tape_vox(frame: usize) -> Spectrum {
    let mut s = empty();
    // (vowel a, vowel b, mix, formant scale, assumed pitch, tape loss Hz, honk, low cut Hz)
    let (va, vb, mix, scale, fref, loss, honk, low) = match frame {
        0 => (0, 0, 0.0, 1.0, 110.0, 5000.0, 0.0, 0.0),
        1 => (3, 4, 0.5, 1.0, 110.0, 5000.0, 0.0, 0.0),
        2 => (0, 0, 0.0, 1.15, 220.0, 6000.0, 0.0, 0.0),
        3 => (0, 3, 0.25, 1.08, 165.0, 5500.0, 0.0, 0.0),
        4 => (4, 3, 0.3, 1.2, 260.0, 5500.0, 0.0, 0.0),
        5 => (0, 3, 0.25, 1.08, 165.0, 3200.0, 0.5, 120.0),
        6 => (0, 0, 0.0, 1.08, 165.0, 2500.0, 0.9, 300.0),
        _ => (1, 2, 0.3, 1.1, 200.0, 6000.0, 0.0, 0.0),
    };
    for h in 1..=TOP {
        let hz = h as f64 * fref;
        let env = |v: usize| {
            VOWELS[v]
                .iter()
                .map(|&(ff, bw, db)| {
                    10f64.powf(db / 20.0) * bump(hz, ff * scale, bw.max(90.0) * 2.4)
                })
                .sum::<f64>()
        };
        let e = env(va) * (1.0 - mix) + env(vb) * mix;
        let tape = 1.0 / (1.0 + (hz / loss).powi(8)).sqrt();
        let bumpy = 1.0 + 0.5 * bump(hz, 100.0, 45.0);
        let honk = 1.0 + honk * bump(hz, 1000.0, 260.0);
        let lowcut = if low > 0.0 {
            1.0 / (1.0 + (low / hz).powi(4)).sqrt()
        } else {
            1.0
        };
        s[h].0 = (0.02 + e) * tape * bumpy * honk * lowcut / (h as f64).powf(0.9);
    }
    with_phases(s, 109 + frame as u32)
}

/// Glass at quarter-harmonic spacing (h = 4 is the note): glass harmonica,
/// rubbed wine glass, crystal bowl, struck crystal, a glass bell, a frost
/// cluster, glass rods and a high ice shimmer.
fn glass(frame: usize) -> Spectrum {
    let mut s = empty();
    let parts: &[(f64, f64)] = match frame {
        0 => &[(1.0, 1.0), (2.0, 0.06), (3.0, 0.02)],
        1 => &[(1.0, 1.0), (2.25, 0.25), (4.25, 0.1), (6.5, 0.05)],
        2 => &[(1.0, 1.0), (2.75, 0.45), (5.25, 0.22), (8.5, 0.1)],
        3 => &[
            (1.0, 1.0),
            (2.5, 0.4),
            (3.75, 0.35),
            (5.5, 0.3),
            (7.25, 0.2),
            (9.75, 0.15),
        ],
        4 => &[
            (1.0, 0.6),
            (2.0, 1.0),
            (3.25, 0.5),
            (4.75, 0.35),
            (6.5, 0.2),
        ],
        5 => &[
            (1.0, 0.5),
            (3.0, 0.5),
            (3.25, 0.45),
            (3.5, 0.35),
            (4.25, 0.3),
            (5.75, 0.2),
        ],
        6 => &[(1.0, 1.0), (2.0, 0.15), (2.75, 0.5), (5.5, 0.3), (9.0, 0.2)],
        _ => &[
            (1.0, 0.5),
            (4.0, 0.4),
            (5.25, 0.6),
            (6.75, 0.5),
            (8.25, 0.4),
            (10.5, 0.3),
            (13.75, 0.2),
        ],
    };
    for &(r, a) in parts {
        put(&mut s, (r * 4.0).round() as usize, a);
    }
    with_phases(s, 113 + frame as u32)
}

/// The pass band of a shortwave receiver at frequency `hz`.
fn radio_band(hz: f64) -> f64 {
    1.0 / (1.0 + (380.0 / hz).powi(6)).sqrt() / (1.0 + (hz / 2700.0).powi(8)).sqrt()
}

/// Shortwave radio at quarter-harmonic spacing (h = 4 is the note, about
/// 130 Hz for the band): an AM buzz in the narrow pass band, single
/// sideband mistuned up and down (inharmonic, "duck voice"), a heterodyne
/// whistle pair, a jammer, two teleprinter tones and static.
fn radio(frame: usize) -> Spectrum {
    let mut s = empty();
    let fref = 130.0 / 4.0;
    let voice = |n: usize| {
        let hz = n as f64 * 130.0;
        (1.0 + 1.5 * bump(hz, 700.0, 220.0) + 0.8 * bump(hz, 1600.0, 300.0)) / (n as f64).powf(0.7)
    };
    match frame {
        0..=3 => {
            let shift: i64 = [0, 1, 2, -1][frame];
            for n in 1..=TOP / 4 {
                let h = (4 * n as i64 + shift) as usize;
                put(&mut s, h, voice(n) * radio_band(h as f64 * fref));
            }
            if frame == 3 {
                put(&mut s, 89, 0.5);
            }
        }
        4 => {
            for n in 1..=TOP / 4 {
                let h = 4 * n;
                put(&mut s, h, 0.25 * voice(n) * radio_band(h as f64 * fref));
            }
            put(&mut s, 76, 1.0);
            put(&mut s, 77, 0.8);
        }
        5 => {
            for h in 1..=TOP {
                let saw = 1.0 / (h as f64).sqrt();
                put(&mut s, h, saw * radio_band(h as f64 * fref));
            }
        }
        6 => {
            for (h, a) in [(30, 1.0), (32, 0.9), (90, 0.2), (96, 0.18)] {
                put(&mut s, h, a);
            }
            for n in 1..=TOP / 4 {
                let h = 4 * n;
                put(&mut s, h, 0.08 * voice(n) * radio_band(h as f64 * fref));
            }
        }
        _ => {
            for h in 1..=TOP {
                let a = 0.2 + hash(127u32.wrapping_mul(977).wrapping_add(h as u32));
                put(&mut s, h, a * radio_band(h as f64 * fref));
            }
        }
    }
    with_phases(s, 131 + frame as u32)
}

/// Full organ at half-harmonic spacing (index 2 is the 8' note, index 1
/// the 16' an octave below): principals 16' and 8', then 4', the fifth and
/// 2', a four-rank mixture, a high cymbel, a trumpet 8', a bombarde 16'
/// and the tutti with the tierce.
fn plenum(frame: usize) -> Spectrum {
    let mut s = empty();
    let principal = [1.0, 0.45, 0.25, 0.12, 0.07, 0.04];
    let pipe = |s: &mut Spectrum, ratio2: usize, gain: f64| {
        for m in 1..=TOP {
            let h = m * ratio2;
            if h > TOP {
                break;
            }
            let a = principal.get(m - 1).copied().unwrap_or(0.02 / m as f64);
            put(s, h, gain * a);
        }
    };
    let reed = |s: &mut Spectrum, ratio2: usize, gain: f64| {
        for m in 1..=TOP {
            let h = m * ratio2;
            if h > TOP {
                break;
            }
            let mf = m as f64;
            put(
                s,
                h,
                gain * (1.0 + 1.4 * bump(mf, 7.0, 4.0)) / mf.powf(0.85),
            );
        }
    };
    pipe(&mut s, 1, 0.7);
    pipe(&mut s, 2, 1.0);
    if frame >= 1 {
        pipe(&mut s, 4, 0.7);
    }
    if frame >= 2 {
        pipe(&mut s, 6, 0.45);
        pipe(&mut s, 8, 0.5);
    }
    if frame >= 3 {
        for (r, g) in [(12, 0.45), (16, 0.4), (24, 0.35), (32, 0.3)] {
            pipe(&mut s, r, g);
        }
    }
    if frame >= 4 {
        for (r, g) in [(48, 0.3), (64, 0.25)] {
            pipe(&mut s, r, g);
        }
    }
    if frame >= 5 {
        reed(&mut s, 2, 0.6);
    }
    if frame >= 6 {
        reed(&mut s, 1, 0.5);
    }
    if frame >= 7 {
        pipe(&mut s, 10, 0.3);
    }
    with_phases(s, 137 + frame as u32)
}

/// Cello and double bass bowed: the Helmholtz bow spectrum (notches set
/// by the bow position) through a body with a few strong resonances and
/// fine roughness. Frames: cello sul tasto, normale, forte, sul ponticello,
/// then the bass the same four ways (its body resonances sit lower).
fn cello(frame: usize) -> Spectrum {
    let mut s = empty();
    let bass = frame >= 4;
    let k = frame % 4;
    let (beta, roll) = [(0.2, 1.6), (0.12, 1.2), (0.1, 0.95), (0.03, 0.7)][k];
    let (fref, res): (f64, [(f64, f64, f64); 5]) = if bass {
        (
            55.0,
            [
                (62.0, 25.0, 1.6),
                (115.0, 30.0, 1.2),
                (230.0, 50.0, 1.0),
                (370.0, 70.0, 0.8),
                (1100.0, 350.0, 0.9),
            ],
        )
    } else {
        (
            110.0,
            [
                (100.0, 30.0, 1.4),
                (185.0, 40.0, 1.2),
                (410.0, 70.0, 1.0),
                (570.0, 90.0, 0.9),
                (2300.0, 600.0, 1.1),
            ],
        )
    };
    for h in 1..=TOP {
        let hf = h as f64;
        let hz = hf * fref;
        let bow = (PI * hf * beta).sin().abs().max(0.04);
        let body = 0.35 + res.iter().map(|&(f, w, g)| g * bump(hz, f, w)).sum::<f64>();
        let low = if k == 3 && h == 1 { 0.3 } else { 1.0 };
        s[h].0 = low * bow * body * grain(149 + frame as u32, h, 7.0) / hf.powf(roll);
    }
    with_phases(s, 151 + frame as u32)
}

/// Early digital samples: a cycle of `n` samples at `bits` (a looped
/// breathy sample, its noise part repeating with the loop), held as a
/// staircase. The staircase's images around multiples of `n` give the
/// grain of early samplers; the table keeps them, band-limited.
fn pcm(frame: usize) -> Spectrum {
    // (samples per cycle, bits, breath, partials (harmonic, amplitude))
    let (n, bits, breath, parts): (usize, u32, f64, &[(usize, f64)]) = match frame {
        0 => (32, 8, 0.25, &[(1, 1.0), (2, 0.2), (3, 0.1)]),
        1 => (32, 8, 0.15, &[(1, 1.0), (2, 0.5), (3, 0.15), (4, 0.06)]),
        2 => (
            32,
            8,
            0.12,
            &[(1, 0.8), (2, 0.6), (3, 0.7), (4, 0.4), (5, 0.3), (6, 0.12)],
        ),
        3 => (32, 8, 0.05, &[(1, 1.0), (4, 0.5), (7, 0.4), (11, 0.25)]),
        4 => (16, 6, 0.3, &[(1, 1.0), (2, 0.2), (3, 0.1)]),
        5 => (16, 6, 0.3, &[(1, 0.8), (2, 0.6), (3, 0.6), (4, 0.3)]),
        6 => (16, 4, 0.2, &[(1, 1.0), (3, 0.3), (5, 0.15)]),
        _ => (8, 4, 0.35, &[(1, 1.0), (2, 0.4), (3, 0.2)]),
    };
    let mut x: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let tone: f64 = parts
                .iter()
                .filter(|(k, _)| 2 * k < n)
                .map(|&(k, a)| a * (2.0 * PI * k as f64 * t + random_phase(157, k)).sin())
                .sum();
            tone + breath * 2.0 * (hash(163 + frame as u32 * 1009 + i as u32) - 0.5)
        })
        .collect();
    let peak = x.iter().fold(0.0f64, |a, v| a.max(v.abs())).max(1e-9);
    let q = ((1u32 << (bits - 1)) - 1) as f64;
    for v in x.iter_mut() {
        *v = (*v / peak * q).round() / q;
    }
    let m = mip_size(0);
    let fft = Fft::new(m);
    let mut buf: Vec<Complex> = (0..m)
        .map(|j| Complex::new(x[j * n / m] as f32, 0.0))
        .collect();
    fft.forward(&mut buf);
    let half = m as f64 * 0.5;
    let mut s = empty();
    for h in 1..=TOP {
        let c = buf[h];
        let (re, im) = (c.re as f64, c.im as f64);
        s[h] = ((re * re + im * im).sqrt() / half, re.atan2(-im));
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
        Table::Throat => throat(frame),
        Table::Rosin => rosin(frame),
        Table::Hurdy => hurdy(frame),
        Table::Horn => horn(frame),
        Table::TapeVox => tape_vox(frame),
        Table::Glass => glass(frame),
        Table::Radio => radio(frame),
        Table::Plenum => plenum(frame),
        Table::Cello => cello(frame),
        Table::Pcm => pcm(frame),
    }
}

fn build() -> Tables {
    let mut mip_off = [0usize; MIPS];
    let mut frame_len = 0;
    for (k, off) in mip_off.iter_mut().enumerate() {
        *off = frame_len;
        frame_len += mip_size(k) + GUARD;
    }
    let all = ALL;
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
        for tab in WAVE_TABLES {
            for f in 0..FRAMES {
                let c = t.cycle(tab, f, 0);
                let n = mip_size(0);
                let rms = (c[..n].iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
                assert!(rms > 0.2 && rms < 0.55, "{tab:?} {f} {rms}");
                assert!(c.iter().all(|v| v.is_finite()));
            }
        }
    }

    /// Harmonic amplitudes 0..=TOP of a stored frame (mip 0), by FFT.
    fn amps(tab: Table, f: usize) -> Vec<f64> {
        let n = mip_size(0);
        let c = Tables::get().cycle(tab, f, 0);
        let mut buf: Vec<Complex> = c[..n].iter().map(|v| Complex::new(*v, 0.0)).collect();
        Fft::new(n).forward(&mut buf);
        (0..=TOP)
            .map(|h| (buf[h].norm_sqr() as f64).sqrt() / (n as f64 * 0.5))
            .collect()
    }

    fn energy(a: &[f64], keep: impl Fn(usize) -> bool) -> f64 {
        a.iter()
            .enumerate()
            .skip(1)
            .filter(|(h, _)| keep(*h))
            .map(|(_, v)| v * v)
            .sum()
    }

    fn share(a: &[f64], keep: impl Fn(usize) -> bool) -> f64 {
        energy(a, keep) / energy(a, |_| true)
    }

    /// Amplitude-weighted mean harmonic (in table harmonics).
    fn centre(a: &[f64]) -> f64 {
        let e = energy(a, |_| true);
        a.iter()
            .enumerate()
            .map(|(h, v)| h as f64 * v * v)
            .sum::<f64>()
            / e
    }

    /// How often a harmonic (of 2..=30, `step` table harmonics apart) is
    /// louder than the one below it: a rough body or bow grain.
    fn rises(a: &[f64], step: usize) -> usize {
        (2..=30).filter(|k| a[k * step] > a[(k - 1) * step]).count()
    }

    #[test]
    fn new_wavetables_have_their_character() {
        // Throat: one sung overtone (6 to 13) stands well above its neighbours.
        for f in 0..FRAMES {
            let a = amps(Table::Throat, f);
            let peak = (4..=24).max_by(|&x, &y| a[x].total_cmp(&a[y])).unwrap();
            assert_eq!(peak, 6 + f, "throat frame {f}");
            let side = a[peak - 1].max(a[peak + 1]);
            assert!(a[peak] > 4.0 * side, "throat {f}: {} {}", a[peak], side);
        }
        // Rosin: one rough string, then drone strings between its harmonics.
        let r0 = amps(Table::Rosin, 0);
        let r7 = amps(Table::Rosin, 7);
        assert!(share(&r0, |h| h % 2 == 1) < 1e-6);
        assert!(share(&r7, |h| h % 2 == 1) > 0.02);
        assert!(rises(&r0, 2) >= 8, "rosin grain {}", rises(&r0, 2));
        assert!(centre(&amps(Table::Rosin, 3)) > centre(&r0));
        // Hurdy: the buzz brings a bright rasp that grows frame by frame.
        let bright = |f| share(&amps(Table::Hurdy, f), |h| h > 60);
        for f in 3..FRAMES {
            assert!(bright(f) > bright(f - 1), "hurdy buzz {f}");
        }
        assert!(bright(7) > 1.8 * bright(2));
        let odd = |f| share(&amps(Table::Hurdy, f), |h| h % 2 == 1);
        for f in 2..FRAMES {
            assert!(odd(f) > odd(f - 1), "hurdy drones and buzz {f}");
        }
        // Horn: the birch-bark horn is hollow; the lur brightens as it swells.
        let b = amps(Table::Horn, 0);
        assert!(energy(&b, |h| h % 2 == 1) > 50.0 * energy(&b, |h| h % 2 == 0));
        for f in 4..=7 {
            assert!(
                centre(&amps(Table::Horn, f)) > centre(&amps(Table::Horn, f - 1)),
                "lur {f}"
            );
        }
        // Tape choir: almost nothing above the tape's loss, unlike the choir.
        for f in 0..FRAMES {
            let a = amps(Table::TapeVox, f);
            assert!(share(&a, |h| h > 64) < 1e-6, "tape vox {f}");
        }
        assert!(share(&amps(Table::Choir, 3), |h| h > 64) > 1e-5);
        // Glass: a pure glass harmonica, then partials off the harmonic grid.
        assert!(share(&amps(Table::Glass, 0), |h| h == 4) > 0.99);
        for f in 1..FRAMES {
            let a = amps(Table::Glass, f);
            assert!(share(&a, |h| h % 4 != 0) > 0.03, "glass {f}");
            assert!(share(&a, |h| h > 64) < 1e-6, "glass {f} stays pure");
        }
        // Radio: inside the narrow band; sideband frames are off the grid.
        for f in 0..FRAMES {
            let a = amps(Table::Radio, f);
            // 130 Hz per 4 harmonics: below 250 Hz and above 4 kHz.
            assert!(
                share(&a, |h| !(8..=123).contains(&h)) < 0.05,
                "radio band {f}"
            );
        }
        for f in [1, 2, 3, 5, 7] {
            assert!(
                share(&amps(Table::Radio, f), |h| h % 4 != 0) > 0.4,
                "radio {f}"
            );
        }
        // Plenum: the 16' sounds below the note; ranks add brightness.
        assert!(share(&amps(Table::Plenum, 0), |h| h == 1) > 0.1);
        for f in 1..=4 {
            assert!(
                centre(&amps(Table::Plenum, f)) > centre(&amps(Table::Plenum, f - 1)),
                "plenum {f}"
            );
        }
        assert!(share(&amps(Table::Plenum, 4), |h| h >= 32) > 0.05);
        // Cello: a rough body, brighter towards the bridge.
        for base in [0, 4] {
            for f in base + 1..base + 4 {
                assert!(
                    centre(&amps(Table::Cello, f)) > centre(&amps(Table::Cello, f - 1)),
                    "cello {f}"
                );
            }
        }
        for f in [1, 5] {
            let a = amps(Table::Cello, f);
            assert!(rises(&a, 1) >= 8, "cello body {f} {}", rises(&a, 1));
        }
        // PCM: the staircase images around the sample rate of the cycle:
        // fewer samples per cycle, stronger images.
        let image = |f: usize, n: usize| share(&amps(Table::Pcm, f), |h| h > n / 2);
        assert!(image(0, 32) > 1e-4);
        assert!(image(7, 8) > image(4, 16) && image(4, 16) > image(0, 32));
        // Images sit at multiples of the cycle's sample count, plus and minus.
        let a = amps(Table::Pcm, 7);
        assert!(a[7] + a[9] > 0.05 * a[1], "{} {} {}", a[1], a[7], a[9]);
    }
}
