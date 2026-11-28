//! Synthetic tracks for the tests and the editor pictures (the `snap`
//! example): short signals with the character of a role, measured by the
//! real analyser. Never used by the plugin itself.
use crate::analysis::{Analyser, Bq, Stats};
use crate::params::role;
use niruaudio::dsp::Noise;
use std::f32::consts::TAU;

/// One-pole low-pass.
struct Lp(f32, f32);

impl Lp {
    fn new(sr: f32, f: f32) -> Lp {
        Lp(1.0 - (-TAU * f / sr).exp(), 0.0)
    }
    fn tick(&mut self, x: f32) -> f32 {
        self.1 += self.0 * (x - self.1);
        self.1
    }
}

fn saw(ph: &mut f32, f: f32, sr: f32) -> f32 {
    *ph = (*ph + f / sr).fract();
    2.0 * *ph - 1.0
}

/// A few seconds of a role's sound, stereo.
pub fn signal(kind: usize, sr: f32, secs: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (sr * secs) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut nz = Noise::new(7 + kind as u32);
    let mut nz2 = Noise::new(99 + kind as u32);
    let mut ph = [0.0f32; 6];
    match kind {
        role::BASS => {
            let (mut a, mut b) = (Lp::new(sr, 700.0), Lp::new(sr, 700.0));
            for i in 0..n {
                let x = saw(&mut ph[0], 55.0, sr);
                let y = saw(&mut ph[1], 55.6, sr);
                l[i] = 0.35 * a.tick(x);
                r[i] = 0.35 * b.tick(0.6 * x + 0.4 * y);
            }
        }
        role::GUITAR => {
            let (mut a, mut b) = (Lp::new(sr, 4500.0), Lp::new(sr, 4500.0));
            let mut hp = [Bq::bandpass(sr, 400.0, 0.25), Bq::bandpass(sr, 400.0, 0.25)];
            for i in 0..n {
                let chord = saw(&mut ph[0], 82.4, sr)
                    + saw(&mut ph[1], 123.5, sr)
                    + saw(&mut ph[2], 164.8, sr);
                let x = (3.0 * chord + 0.3 * nz.next()).tanh();
                let y = (3.0 * chord * 0.98 + 0.3 * nz2.next()).tanh();
                l[i] = 0.25 * hp[0].tick(a.tick(x));
                r[i] = 0.25 * hp[1].tick(b.tick(y));
            }
        }
        role::VOCAL => {
            let mut f = [
                Bq::bandpass(sr, 600.0, 4.0),
                Bq::bandpass(sr, 1400.0, 5.0),
                Bq::bandpass(sr, 2800.0, 6.0),
            ];
            for i in 0..n {
                let t = i as f32 / sr;
                let src = saw(&mut ph[0], 165.0 * (1.0 + 0.01 * (TAU * 5.0 * t).sin()), sr)
                    + 0.2 * nz.next();
                let env = 0.6 + 0.4 * (TAU * 3.0 * t).sin().max(0.0);
                let x = env * (f[0].tick(src) + 0.7 * f[1].tick(src) + 0.5 * f[2].tick(src));
                l[i] = 0.3 * x;
                r[i] = 0.3 * x;
            }
        }
        role::PAD => {
            let (mut a, mut b) = (Lp::new(sr, 500.0), Lp::new(sr, 520.0));
            for i in 0..n {
                let x = saw(&mut ph[0], 110.0, sr) + saw(&mut ph[1], 164.8, sr) + 0.5 * nz.next();
                let y = saw(&mut ph[2], 110.4, sr) + saw(&mut ph[3], 165.2, sr) + 0.5 * nz2.next();
                l[i] = 0.22 * a.tick(x);
                r[i] = 0.22 * b.tick(y);
            }
        }
        role::KICK => {
            let beat = (sr * 0.5) as usize;
            for i in 0..n {
                let t = (i % beat) as f32 / sr;
                let f = 50.0 + 120.0 * (-t * 30.0).exp();
                ph[0] = (ph[0] + f / sr).fract();
                let x = (TAU * ph[0]).sin() * (-t * 7.0).exp();
                l[i] = 0.8 * x;
                r[i] = 0.8 * x;
            }
        }
        _ => {
            for i in 0..n {
                let x = 0.1 * nz.next();
                l[i] = x;
                r[i] = 0.1 * nz2.next();
            }
        }
    }
    (l, r)
}

/// The measurements of a role's synthetic sound.
pub fn stats(kind: usize, gain: f32) -> Stats {
    let sr = 48000.0;
    let (mut l, mut r) = signal(kind, sr, 6.0);
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        *a *= gain;
        *b *= gain;
    }
    let mut an = Analyser::new(sr);
    an.feed(&l, &r);
    an.stats.clone()
}

/// The tracks shown in the editor pictures: a small doom mix.
pub fn populate() -> Vec<usize> {
    let mut slots = Vec::new();
    for (name, kind, prio, gain) in [
        ("Bass DI", role::BASS, 4, 1.0),
        ("Doom Gtr", role::GUITAR, 3, 1.0),
        ("Lead Vox", role::VOCAL, 5, 1.0),
        ("Drone", role::PAD, 2, 1.0),
    ] {
        if let Some(s) = crate::registry::pin_track(name, kind, prio, &stats(kind, gain)) {
            slots.push(s);
        }
    }
    slots
}
