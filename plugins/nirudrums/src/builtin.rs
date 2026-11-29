//! The built-in starter kit: an acoustic-style kit synthesised (nothing
//! sampled or copied) when NIRUDRUMS starts, so it plays at once without
//! a library. Every hit has three mics: a close mic and a stereo pair of
//! overheads that hear the kit from above (delayed, panned by where the
//! piece stands, with a floor reflection); the Room channel is the
//! synthetic room the engine adds to kits without room mics.
//!
//! Generated once per process at 48 kHz (shared by every instance, played
//! at other rates by the engine's resampling), in a few threads.
use crate::kit::*;
use niruaudio::dsp::{Biquad, Noise, Shape};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex, OnceLock};

pub const RATE: f32 = 48000.0;

struct Rng(u32);
impl Rng {
    fn f(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / 16_777_216.0
    }
    fn around(&mut self, v: f32, spread: f32) -> f32 {
        v * (1.0 + spread * (2.0 * self.f() - 1.0))
    }
}

/// A decaying sine by rotation: cheap and exact.
struct Partial {
    c: f32,
    s: f32,
    x: f32,
    y: f32,
    decay: f32,
}

impl Partial {
    fn new(freq: f32, amp: f32, secs: f32, phase: f32) -> Partial {
        let w = TAU * freq / RATE;
        Partial {
            c: w.cos(),
            s: w.sin(),
            x: amp * phase.cos(),
            y: amp * phase.sin(),
            decay: (-1.0 / (secs.max(1e-4) * RATE)).exp(),
        }
    }
    #[inline]
    fn tick(&mut self) -> f32 {
        let x = self.x * self.c - self.y * self.s;
        let y = self.x * self.s + self.y * self.c;
        self.x = x * self.decay;
        self.y = y * self.decay;
        self.y
    }
}

fn band(sr: f32, lo: f32, hi: f32) -> (Biquad, Biquad) {
    let mut a = Biquad::default();
    let mut b = Biquad::default();
    a.design(Shape::HighPass, sr, lo, 0.7, 0.0);
    b.design(Shape::LowPass, sr, hi, 0.7, 0.0);
    (a, b)
}

#[inline]
fn env(t: f32, attack: f32, decay: f32) -> f32 {
    let a = if attack > 0.0 {
        (t / attack).min(1.0)
    } else {
        1.0
    };
    a * (-t / decay).exp()
}

/// One hit of an articulation at velocity `v` (variant `seed`): mono.
fn synth(art: u8, v: f32, seed: u32, out: &mut [f32]) {
    let mut r = Rng(seed.wrapping_mul(2_654_435_761).max(1));
    let mut n = Noise::new(seed.wrapping_mul(7919).max(1));
    let b = 0.3 + 0.7 * v; // brightness
    let dt = 1.0 / RATE;
    match art {
        KICK => {
            let f0 = r.around(50.0, 0.02);
            let sweep = 110.0 + 160.0 * b;
            let mut ph = 0.0f32;
            let (mut hp, mut lp) = band(RATE, 1800.0, 6000.0 + 4000.0 * b);
            let mut skin = Partial::new(f0 * 2.3, 0.18, 0.06, 0.0);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let f = f0 + sweep * (-t / r.around(0.022, 0.05)).exp();
                ph += TAU * f * dt;
                let body =
                    ph.sin() * env(t, 0.0015, 0.30 + 0.06 * v) * (1.0 + 0.6 * (-t / 0.01).exp());
                let click = lp.tick(hp.tick(n.next()))
                    * env(t, 0.0003, 0.004 + 0.002 * v)
                    * (0.6 + 1.6 * b);
                let s = body + click + skin.tick() * env(t, 0.0, 0.05);
                *o = (1.4 * s).tanh();
            }
        }
        SNARE | SNARE_RIM => {
            let rim = art == SNARE_RIM;
            let f1 = r.around(190.0, 0.02);
            let mut m1 = Partial::new(f1, 1.0, 0.11, 0.0);
            let mut m2 = Partial::new(f1 * 1.72, 0.55, 0.06, 0.3);
            let mut m3 = Partial::new(f1 * 2.4, 0.3, 0.04, 0.9);
            let mut ring1 = Partial::new(
                r.around(920.0, 0.02),
                if rim { 0.5 } else { 0.0 },
                0.09,
                0.0,
            );
            let mut ring2 = Partial::new(
                r.around(1650.0, 0.02),
                if rim { 0.35 } else { 0.0 },
                0.07,
                0.4,
            );
            let (mut hp, mut lp) = band(RATE, 1500.0, 4500.0 + 6000.0 * b);
            let wires = (0.55 + 0.6 * b) * if rim { 1.15 } else { 1.0 };
            let wdec = r.around(0.16 + 0.05 * v, 0.06);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let body = (m1.tick() + m2.tick() + m3.tick()) * (if rim { 1.35 } else { 1.0 });
                let w = lp.tick(hp.tick(n.next())) * wires * env(t, 0.0015, wdec);
                let stick = n.next() * env(t, 0.0, 0.002) * (0.5 + b);
                let s = body + w * 2.2 + stick + ring1.tick() + ring2.tick();
                *o = (1.2 * s).tanh();
            }
        }
        SNARE_STICK => {
            let mut a = Partial::new(r.around(1150.0, 0.03), 0.8, 0.025, 0.0);
            let mut c = Partial::new(r.around(2350.0, 0.03), 0.5, 0.018, 0.5);
            let mut d = Partial::new(r.around(420.0, 0.03), 0.6, 0.05, 0.2);
            let (mut hp, mut lp) = band(RATE, 2500.0, 7000.0);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let wires = lp.tick(hp.tick(n.next())) * env(t, 0.002, 0.07) * 0.25;
                *o = a.tick() + c.tick() + d.tick() + wires + n.next() * env(t, 0.0, 0.0012) * b;
            }
        }
        TOM1..=TOM4 => {
            let f0 = [148.0, 118.0, 92.0, 74.0][(art - TOM1) as usize];
            let f0 = r.around(f0, 0.015);
            let mut ph = [0.0f32; 3];
            let ratios = [1.0, 1.52, 1.92];
            let amps = [1.0, 0.35, 0.18];
            let decs = [0.48 + 0.12 * ((art - TOM1) as f32), 0.18, 0.09];
            let (mut hp, mut lp) = band(RATE, 1200.0, 5000.0 + 4000.0 * b);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let glide = 1.0 + (0.18 + 0.12 * v) * (-t / 0.055).exp();
                let mut s = 0.0;
                for k in 0..3 {
                    ph[k] += TAU * f0 * ratios[k] * glide * dt;
                    s += ph[k].sin() * amps[k] * env(t, 0.001, decs[k]);
                }
                let stick = lp.tick(hp.tick(n.next())) * env(t, 0.0002, 0.006) * (0.5 + 1.2 * b);
                *o = (1.3 * (s + stick)).tanh();
            }
        }
        HAT_CLOSED | HAT_TIGHT | HAT_HALF | HAT_OPEN | HAT_PEDAL | HAT_SPLASH => {
            let (decay, chick) = match art {
                HAT_CLOSED => (0.05, 0.0),
                HAT_TIGHT => (0.03, 0.0),
                HAT_HALF => (0.32, 0.0),
                HAT_OPEN => (0.95, 0.0),
                HAT_PEDAL => (0.035, 1.0),
                _ => (0.55, 0.6),
            };
            cymbal(
                &mut r,
                &mut n,
                out,
                3200.0,
                15000.0,
                18,
                decay,
                0.5 + 0.5 * b,
                0.6,
                b,
            );
            let mut thud = Partial::new(380.0, chick * 0.5, 0.018, 0.0);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                // The two cymbals touch: a closed hat is mostly attack.
                let sizzle = if art == HAT_HALF || art == HAT_SPLASH {
                    1.0 + 0.4 * (TAU * 17.0 * t).sin() * (-t / 0.3).exp()
                } else {
                    1.0
                };
                *o = *o * sizzle + thud.tick();
            }
        }
        RIDE => {
            cymbal(&mut r, &mut n, out, 380.0, 12000.0, 36, 3.2, 0.55, 0.25, b);
            ping(&mut r, out, 4200.0, 0.35 + 0.3 * b, 0.12);
        }
        RIDE_BELL => {
            cymbal(&mut r, &mut n, out, 500.0, 9000.0, 20, 2.2, 0.4, 0.15, b);
            for (k, f) in [920.0f32, 1830.0, 2650.0, 3720.0].iter().enumerate() {
                let mut p = Partial::new(
                    r.around(*f, 0.01),
                    0.5 / (k as f32 + 1.0),
                    1.8 - 0.3 * k as f32,
                    0.0,
                );
                for o in out.iter_mut() {
                    *o += p.tick();
                }
            }
        }
        RIDE_EDGE => {
            cymbal(&mut r, &mut n, out, 330.0, 13000.0, 44, 3.0, 0.8, 0.5, b);
        }
        CRASH1 | CRASH2 | CHINA | SPLASH => {
            let (lo, hi, count, decay, wash) = match art {
                CRASH1 => (420.0, 14000.0, 50, 2.3, 0.9),
                CRASH2 => (520.0, 15000.0, 50, 2.0, 0.9),
                CHINA => (300.0, 11000.0, 44, 1.6, 1.2),
                _ => (900.0, 16000.0, 30, 1.0, 0.8),
            };
            cymbal(&mut r, &mut n, out, lo, hi, count, decay, 0.9, wash, b);
            if art == CHINA {
                // Trashy: a little ring modulation and grit.
                for (i, o) in out.iter_mut().enumerate() {
                    let t = i as f32 * dt;
                    *o = (*o * (1.0 + 0.5 * (TAU * 233.0 * t).sin()) * 1.6).tanh() * 0.7;
                }
            }
        }
        TAMBOURINE => {
            let mut parts: Vec<Partial> = (0..10)
                .map(|_| Partial::new(r.around(6500.0, 0.35), 0.15, 0.12, r.f() * TAU))
                .collect();
            let (mut hp, _) = band(RATE, 5000.0, 16000.0);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let shake = env(t, 0.004, 0.09) + 0.4 * env((t - 0.03).max(0.0), 0.003, 0.06);
                let s: f32 = parts.iter_mut().map(Partial::tick).sum();
                *o = (s + hp.tick(n.next()) * 0.6) * shake * (0.5 + 0.5 * b);
            }
        }
        COWBELL => {
            let mut a = Partial::new(562.0, 0.7, 0.28, 0.0);
            let mut c = Partial::new(845.0, 0.5, 0.18, 0.0);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let s = a.tick() + c.tick();
                *o = (2.5 * s).tanh() * 0.6 * (1.0 + 0.6 * (-t / 0.01).exp());
            }
        }
        _ => {
            // Clap: four quick bursts and a short tail.
            let (mut hp, mut lp) = band(RATE, 900.0, 3500.0 + 2500.0 * b);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 * dt;
                let mut e = 0.0;
                for k in 0..4 {
                    let tk = t - k as f32 * r.around(0.011, 0.0);
                    if tk >= 0.0 {
                        e += env(tk, 0.0005, 0.006);
                    }
                }
                e += 0.5 * env((t - 0.033).max(0.0), 0.002, 0.13) * (t > 0.033) as i32 as f32;
                *o = lp.tick(hp.tick(n.next())) * e * 2.0;
            }
        }
    }
}

/// A metal plate: many inharmonic partials (lower ones ring longer), a
/// noise wash that blooms, the stick's attack. Adds to `out`.
#[allow(clippy::too_many_arguments)]
fn cymbal(
    r: &mut Rng,
    n: &mut Noise,
    out: &mut [f32],
    lo: f32,
    hi: f32,
    count: usize,
    decay: f32,
    amp: f32,
    wash: f32,
    b: f32,
) {
    let mut parts: Vec<Partial> = (0..count)
        .map(|k| {
            let x = (k as f32 + r.f()) / count as f32;
            let f = lo * (hi / lo).powf(x);
            let d = decay * (1.25 - 0.8 * x) * r.around(1.0, 0.25);
            let a = amp * (0.25 + 0.75 * b * x + 0.3 * (1.0 - x)) / (count as f32).sqrt();
            Partial::new(f, a, d, r.f() * TAU)
        })
        .collect();
    let mut hp = Biquad::default();
    hp.design(Shape::HighPass, RATE, 4000.0, 0.7, 0.0);
    let mut lp = Biquad::default();
    lp.design(Shape::LowPass, RATE, 9000.0 + 7000.0 * b, 0.6, 0.0);
    let dt = 1.0 / RATE;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 * dt;
        let s: f32 = parts.iter_mut().map(Partial::tick).sum();
        let w = lp.tick(hp.tick(n.next())) * wash * 0.35 * env(t, 0.008, decay * 0.45);
        let stick = n.next() * env(t, 0.0, 0.0015) * 0.6 * b;
        *o += s + w + stick;
    }
}

/// A stick ping on top of a ride.
fn ping(r: &mut Rng, out: &mut [f32], f: f32, amp: f32, secs: f32) {
    let mut p = Partial::new(r.around(f, 0.03), amp, secs, 0.0);
    let mut q = Partial::new(r.around(f * 1.41, 0.03), amp * 0.5, secs * 0.7, 0.0);
    for o in out.iter_mut() {
        *o += p.tick() + q.tick();
    }
}

/// (articulation, seconds, velocity layers, round robins, overhead level).
const PLAN: &[(u8, f32, usize, usize, f32)] = &[
    (KICK, 0.65, 4, 2, 0.3),
    (SNARE, 0.75, 4, 2, 0.55),
    (SNARE_RIM, 0.7, 3, 1, 0.6),
    (SNARE_STICK, 0.3, 3, 1, 0.5),
    (TOM1, 1.0, 3, 1, 0.45),
    (TOM2, 1.05, 3, 1, 0.45),
    (TOM3, 1.15, 3, 1, 0.45),
    (TOM4, 1.25, 3, 1, 0.45),
    (HAT_CLOSED, 0.22, 4, 2, 0.75),
    (HAT_TIGHT, 0.16, 3, 1, 0.75),
    (HAT_HALF, 0.9, 3, 1, 0.75),
    (HAT_OPEN, 1.6, 3, 1, 0.75),
    (HAT_PEDAL, 0.25, 3, 1, 0.7),
    (HAT_SPLASH, 1.1, 2, 1, 0.75),
    (RIDE, 2.4, 3, 2, 0.8),
    (RIDE_BELL, 2.0, 2, 1, 0.8),
    (RIDE_EDGE, 2.4, 2, 1, 0.85),
    (CRASH1, 2.5, 3, 1, 0.9),
    (CRASH2, 2.2, 3, 1, 0.9),
    (CHINA, 1.8, 2, 1, 0.9),
    (SPLASH, 1.2, 2, 1, 0.9),
    (TAMBOURINE, 0.35, 3, 1, 0.6),
    (COWBELL, 0.5, 2, 1, 0.6),
    (CLAP, 0.35, 3, 1, 0.6),
];

/// Where a piece stands over the kit, drummer's view: pan -1..1 and
/// distance to the overheads in ms.
fn placement(art: u8) -> (f32, f32) {
    match art_piece(art) {
        P_KICK => (0.0, 2.6),
        P_SNARE => (-0.12, 1.8),
        2 => (-0.3, 1.4),
        3 => (0.1, 1.4),
        4 => (0.45, 1.9),
        5 => (0.6, 2.1),
        P_HIHAT => (-0.55, 1.2),
        P_RIDE => (0.55, 1.0),
        P_CRASH1 => (-0.45, 0.8),
        P_CRASH2 => (0.4, 0.8),
        P_CHINA => (0.7, 0.9),
        P_SPLASH => (-0.2, 0.8),
        _ => (0.25, 1.6),
    }
}

/// Headroom of the built-in kit (dB below full scale at full velocity).
const BUILTIN_TRIM_DB: f32 = 4.0;

fn render_hit(art: u8, secs: f32, v: f32, seed: u32, oh_level: f32) -> [Vec<f32>; 3] {
    let len = (secs * RATE) as usize;
    let mut x = vec![0.0f32; len];
    synth(art, v, seed, &mut x);
    // Softer strokes are quieter as well as darker: 28 dB over the layers.
    // The whole kit sits 4 dB down so a busy groove with room and overheads
    // keeps headroom on the main output.
    let g = niruaudio::dsp::db_to_gain(-28.0 * (1.0 - v) - BUILTIN_TRIM_DB);
    for s in x.iter_mut() {
        *s *= g;
    }
    // A soft end: the last 40 ms fade out.
    let fade = (0.04 * RATE) as usize;
    for k in 0..fade.min(len) {
        x[len - 1 - k] *= k as f32 / fade as f32;
    }
    let piece = art_piece(art);
    let drum = !matches!(piece, P_HIHAT | P_RIDE | P_CRASH1..=P_SPLASH);
    let (pan, dist) = placement(art);
    let (gl, gr) = pan_gains(pan);
    // The overheads: less body on drums, a floor bounce 3.5 ms later,
    // up to 0.45 ms between the ears.
    let itd = (pan.abs() * 0.00045 * RATE) as usize;
    let d0 = (dist * 0.001 * RATE) as usize;
    let bounce = (0.0035 * RATE) as usize;
    let mut hp = Biquad::default();
    hp.design(
        Shape::LowShelf,
        RATE,
        160.0,
        0.7,
        if drum { -9.0 } else { -2.0 },
    );
    let mut air = Biquad::default();
    air.design(
        Shape::HighShelf,
        RATE,
        7000.0,
        0.7,
        if drum { -2.0 } else { 1.5 },
    );
    let shaped: Vec<f32> = x.iter().map(|&s| air.tick(hp.tick(s))).collect();
    let mut ohl = vec![0.0f32; len];
    let mut ohr = vec![0.0f32; len];
    for i in 0..len {
        let at = |d: usize| if i >= d { shaped[i - d] } else { 0.0 };
        let (dl, dr) = if pan < 0.0 {
            (d0, d0 + itd)
        } else {
            (d0 + itd, d0)
        };
        ohl[i] = oh_level * (gl * 1.41 * at(dl) + 0.25 * at(dl + bounce));
        ohr[i] = oh_level * (gr * 1.41 * at(dr) + 0.25 * at(dr + bounce));
    }
    [x, ohl, ohr]
}

static KIT: OnceLock<Arc<KitData>> = OnceLock::new();
/// The kit converted to other host rates (one per rate, shared).
static AT: Mutex<Vec<(u32, Arc<KitData>)>> = Mutex::new(Vec::new());

/// The built-in kit at 48 kHz (built on first use, then shared).
pub fn kit() -> Arc<KitData> {
    KIT.get_or_init(|| Arc::new(build())).clone()
}

/// The built-in kit at the host rate: resampled once per rate with the
/// kit loader's filter (`resample.rs`), then shared.
pub fn kit_at(rate: f32) -> Arc<KitData> {
    let r = rate.round().max(8000.0) as u32;
    if r == RATE as u32 {
        return kit();
    }
    let mut at = AT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, k)) = at.iter().find(|(k, _)| *k == r) {
        return k.clone();
    }
    let mut k = build();
    let rs = crate::resample::Resampler::new(RATE as u32, r);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4);
    std::thread::scope(|s| {
        let mut parts: Vec<Vec<&mut Sample>> = (0..threads).map(|_| Vec::new()).collect();
        for (i, smp) in k.samples.iter_mut().enumerate() {
            parts[i % threads].push(smp);
        }
        for part in parts {
            let rs = &rs;
            s.spawn(move || {
                for smp in part {
                    let (head, n) =
                        crate::resample::whole(rs, &smp.head, smp.chans.len(), smp.frames);
                    smp.head = head;
                    smp.frames = n;
                    smp.head_len = n;
                    smp.rate = r as f32;
                    smp.level_db =
                        crate::loader::measure_level(&smp.head, smp.chans.len(), n, r as f32);
                }
            });
        }
    });
    k.ram_bytes = k.samples.iter().map(|s| s.head.len() * 4).sum();
    k.full_bytes = k.ram_bytes;
    let k = Arc::new(k);
    at.push((r, k.clone()));
    k
}

fn build() -> KitData {
    // Render every hit, a few articulations per thread.
    let jobs: Vec<(usize, u8, f32, f32, u32, f32)> = PLAN
        .iter()
        .flat_map(|&(art, secs, layers, rrs, oh)| {
            (0..layers).flat_map(move |l| {
                (0..rrs).map(move |rr| {
                    let v = (l + 1) as f32 / layers as f32;
                    (
                        0usize,
                        art,
                        secs,
                        v,
                        (art as u32) * 1000 + l as u32 * 10 + rr as u32 + 1,
                        oh,
                    )
                })
            })
        })
        .enumerate()
        .map(|(k, j)| (k, j.1, j.2, j.3, j.4, j.5))
        .collect();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4);
    let mut done: Vec<(usize, [Vec<f32>; 3])> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|t| {
                let jobs = &jobs;
                s.spawn(move || {
                    jobs.iter()
                        .filter(|j| j.0 % threads == t)
                        .map(|&(k, art, secs, v, seed, oh)| (k, render_hit(art, secs, v, seed, oh)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    done.sort_by_key(|d| d.0);
    // Normalise each articulation: its loudest close mic at -6 dBFS.
    let mut kit = KitData::empty("NIRUDRUMS Starter Kit");
    kit.format = "Built-in";
    kit.rate = RATE;
    // Channels: a close mic per mixer channel (pieces share Cymbals),
    // then the overheads.
    let mut close_of = [NONE; crate::params::BUSES];
    let oh_l = |k: &mut KitData| k.channels.len();
    let _ = oh_l;
    for p in 0..crate::params::PIECES {
        let b = piece_bus(p);
        if close_of[b] == NONE {
            close_of[b] = kit.channels.len() as u16;
            let (gl, gr) = pan_gains(0.0);
            kit.channels.push(KitChannel {
                name: format!("{} Close", crate::params::BUS_NAMES[b]),
                bus: b,
                gl,
                gr,
                kind: ChanKind::Close,
                home: 0,
            });
        }
        let c = close_of[b] as usize;
        kit.channels[c].home |= 1 << p;
    }
    let ohl = kit.channels.len() as u16;
    for (name, gl, gr) in [("OH L", 1.0, 0.0), ("OH R", 0.0, 1.0)] {
        kit.channels.push(KitChannel {
            name: name.into(),
            bus: B_OH,
            gl,
            gr,
            kind: ChanKind::Overhead,
            home: 0,
        });
    }
    let mut it = done.into_iter();
    for &(art, _secs, layers, rrs, _) in PLAN {
        let mut hits: Vec<[Vec<f32>; 3]> = Vec::new();
        for _ in 0..layers * rrs {
            if let Some((_, h)) = it.next() {
                hits.push(h);
            }
        }
        let peak = hits
            .iter()
            .map(|h| h[0].iter().fold(0.0f32, |a, v| a.max(v.abs())))
            .fold(1e-6f32, f32::max);
        let g = 0.5 / peak;
        let piece = art_piece(art);
        // Cymbals share one close channel: place each one with its pan.
        let mut ins = Instrument::new(ART_NAMES[art as usize], Some(art));
        for h in hits {
            let frames = h[0].len();
            let mut head = Vec::with_capacity(frames * 3);
            for c in &h {
                head.extend(c.iter().map(|v| v * g));
            }
            let level_db = crate::loader::measure_level(&head, 3, frames, RATE);
            let si = kit.samples.len() as u32;
            kit.samples.push(Sample {
                name: format!("{} {}", ART_NAMES[art as usize], si),
                chans: vec![
                    SampleChan {
                        kit_ch: close_of[piece_bus(piece)],
                        file: 0,
                        file_ch: 0,
                    },
                    SampleChan {
                        kit_ch: ohl,
                        file: 0,
                        file_ch: 1,
                    },
                    SampleChan {
                        kit_ch: ohl + 1,
                        file: 0,
                        file_ch: 2,
                    },
                ],
                frames,
                head_len: frames,
                head,
                level_db,
                rate: RATE,
                src_rate: 0,
                src_frames: 0,
            });
            let mut reg = Region::new(si);
            if piece_bus(piece) == B_CYMBALS {
                reg.pan = piece_spot_pan(piece);
            }
            ins.regions.push(reg);
        }
        level_layers(&mut ins, &kit.samples);
        kit.instruments.push(ins);
    }
    kit.build_art_map();
    kit.max_chans = 3;
    kit.ram_bytes = kit.samples.iter().map(|s| s.head.len() * 4).sum();
    kit.full_bytes = kit.ram_bytes;
    kit.head_frames = 0;
    kit.id = crate::loader::next_id();
    kit
}
