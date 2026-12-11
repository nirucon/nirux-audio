//! Static: noise layers laid over the input. Wind (noise through a
//! wandering resonant band-pass with gusts), crackle (dust and pops), and
//! mains hum that turns into a distant short-wave radio, which also tunes
//! the input itself into the radio band with fading and whistles.
//!
//! A: wind, B: crackle, C: radio (up to 50 % mains hum, above it the hum
//! plus short-wave hiss, whistles and the input through a radio), D: follow
//! (0 % the layers play constantly, the plugin makes sound from silence;
//! 100 % they only sound as loud as the input).
use super::{Ctl, Module};
use crate::dsp::Noise;
use crate::engines::dark::util::{rand01, tanh_fast, Drift, Env, Lp1, Svf};

struct Side {
    noise: Noise,
    wind: Svf,
    wind_drift: Drift,
    gust: Drift,
    pop: Lp1,
    pop_hp: Lp1,
    hiss: Svf,
    radio_hp: [Lp1; 2],
    radio_lp: [Lp1; 2],
    dark: Lp1,
}

pub struct Static {
    sr: f32,
    side: [Side; 2],
    env: Env,
    hum_phase: f32,
    whistle_phase: f32,
    whistle: Drift,
    fade: Drift,
    wind: f32,
    crackle: f32,
    radio: f32,
    follow: f32,
    count: u32,
}

impl Static {
    pub fn new(sr: f32, seed: u32) -> Self {
        let side = |s: u32| {
            let mut radio_hp = [Lp1::default(); 2];
            let mut radio_lp = [Lp1::default(); 2];
            for f in radio_hp.iter_mut() {
                f.set(sr, 320.0);
            }
            for f in radio_lp.iter_mut() {
                f.set(sr, 2800.0);
            }
            let mut pop_hp = Lp1::default();
            pop_hp.set(sr, 300.0);
            let mut pop = Lp1::default();
            pop.set(sr, 5000.0);
            let mut hiss = Svf::default();
            hiss.set(sr, 2200.0, 0.8);
            Side {
                noise: Noise::new(s),
                wind: Svf::default(),
                wind_drift: Drift::new(s ^ 0x1234),
                gust: Drift::new(s ^ 0x4321),
                pop,
                pop_hp,
                hiss,
                radio_hp,
                radio_lp,
                dark: Lp1::default(),
            }
        };
        Static {
            sr,
            side: [side(seed ^ 0xa1), side(seed ^ 0xb2)],
            env: Env::new(sr, 5.0, 400.0),
            hum_phase: 0.0,
            whistle_phase: 0.0,
            whistle: Drift::new(seed ^ 0x55),
            fade: Drift::new(seed ^ 0x66),
            wind: 0.0,
            crackle: 0.0,
            radio: 0.0,
            follow: 0.0,
            count: 0,
        }
    }

    /// Whether these controls make sound from silence.
    pub fn noisy(c: &Ctl) -> bool {
        (c.a > 0.0 || c.b > 0.0 || c.c > 0.0) && c.d < 1.0
    }
}

impl Module for Static {
    fn set(&mut self, c: &Ctl) {
        self.wind = c.a;
        self.crackle = c.b;
        self.radio = c.c;
        self.follow = c.d;
        let cut = 16000.0 * (1.0 - 0.75 * c.dark);
        for s in self.side.iter_mut() {
            s.dark.set(self.sr, cut);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let hum = (self.radio * 2.0).min(1.0);
        let radio = ((self.radio - 0.5) * 2.0).clamp(0.0, 1.0);
        let wind = self.wind * self.wind * 0.5;
        let crackle = self.crackle;
        let pop_p = crackle * crackle * 900.0 / sr;
        let hum_step = 50.0 / sr;
        for i in 0..l.len() {
            let e = self.env.tick(0.5 * (l[i] + r[i]));
            let follow = if e <= 0.0 { 0.0 } else { (e * 4.0).min(1.0) };
            let level = (1.0 - self.follow) + self.follow * follow;
            // Shared slow movements (whistle pitch, radio fading).
            let wh = self.whistle.tick((0.9 * sr) as u32, 1.5 / sr);
            let fade = 0.6 + 0.4 * self.fade.tick((0.4 * sr) as u32, 6.0 / sr);
            self.hum_phase += hum_step;
            if self.hum_phase >= 1.0 {
                self.hum_phase -= 1.0;
            }
            self.whistle_phase += (1400.0 + 1100.0 * wh) / sr;
            if self.whistle_phase >= 1.0 {
                self.whistle_phase -= 1.0;
            }
            // Mains hum: a buzzing 50 Hz with odd harmonics.
            let hp = std::f32::consts::TAU * self.hum_phase;
            let buzz = tanh_fast(2.5 * hp.sin()) * 0.6 + 0.25 * (3.0 * hp).sin();
            let whistle = (std::f32::consts::TAU * self.whistle_phase).sin();
            for ch in 0..2 {
                let s = &mut self.side[ch];
                let x = if ch == 0 { l[i] } else { r[i] };
                let wd = s.wind_drift.tick((0.7 * sr) as u32, 2.0 / sr);
                if self.count == 0 && wind > 0.0 {
                    s.wind.set(sr, 520.0 * 2f32.powf(1.3 * wd), 2.5);
                }
                let gust = 0.55 + 0.45 * s.gust.tick((0.5 * sr) as u32, 3.0 / sr);
                let n = s.noise.next();
                let mut noise = 0.0;
                if wind > 0.0 {
                    noise += s.wind.bp(n) * gust * wind * 1.6;
                }
                if crackle > 0.0 {
                    let mut pop = 0.0;
                    if rand01(&mut s.noise) < pop_p {
                        let a = rand01(&mut s.noise);
                        pop = a * a * a * 3.0 * if n > 0.0 { 1.0 } else { -1.0 };
                    }
                    let dust = if rand01(&mut s.noise) < crackle * 0.02 {
                        n * 0.4
                    } else {
                        0.0
                    };
                    noise += s.pop.tick(s.pop_hp.hp(pop + dust)) * crackle * 0.8;
                }
                let mut input = x;
                if hum > 0.0 {
                    noise += buzz * hum * 0.05;
                }
                if radio > 0.0 {
                    noise += s.hiss.bp(n) * radio * 0.12 * fade;
                    noise += whistle * radio * 0.012 * fade;
                    let mut v = x;
                    for k in 0..2 {
                        v = s.radio_hp[k].hp(v);
                        v = s.radio_lp[k].tick(v);
                    }
                    let v = tanh_fast(v * 2.0) * 0.7 * fade;
                    input = x + (v - x) * radio;
                }
                let y = input + s.dark.tick(noise) * level;
                if ch == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
            self.count = if self.count == 0 { 31 } else { self.count - 1 };
        }
    }

    fn reset(&mut self) {
        self.env.v = 0.0;
        for s in self.side.iter_mut() {
            s.wind.reset();
            s.hiss.reset();
            s.pop.z = 0.0;
            s.pop_hp.z = 0.0;
            s.dark.z = 0.0;
            for f in s.radio_hp.iter_mut().chain(s.radio_lp.iter_mut()) {
                f.z = 0.0;
            }
        }
    }
}
