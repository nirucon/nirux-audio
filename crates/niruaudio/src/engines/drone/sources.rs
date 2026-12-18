//! The sources added in NIRUDRONE 2.0, all off (and skipped) at level 0:
//! a cloud of noise grains tuned to the held notes, a distant choir that
//! slowly decays, an abyss tone far below the lowest note with a slow
//! drift, strings singing in feedback, and weather (rain, a howling wind,
//! far thunder). Also the scale chimes the Arc and a set key strike.
//!
//! Every source has its own noise and its own walks, seeded from the
//! Seed, so the life of the 1.x layers is not touched, and like them it
//! renders the same samples at any block size.
// The sources walk small parallel arrays by index.
#![allow(clippy::needless_range_loop)]
use super::dsp::*;

/// Grains at once.
const NG: usize = 14;
/// Strings at once (the lowest held notes).
pub const NS: usize = 4;
/// Choir singers per note.
const SINGERS: usize = 3;
/// Scale chimes ringing at once.
const NB: usize = 6;

// Source gains, set by measurement next to the 1.x layers.
const GRAIN_GAIN: f32 = 0.35;
const CHOIR_GAIN: f32 = 0.135;
const ABYSS_GAIN: f32 = 0.34;
const STRING_GAIN: f32 = 1.2;
const RAIN_GAIN: f32 = 0.4;
const HOWL_GAIN: f32 = 0.07;
const THUNDER_GAIN: f32 = 0.9;
const BELL_GAIN: f32 = 0.16;

#[derive(Clone, Copy, Default)]
struct Grain {
    on: bool,
    /// Its own noise (a generator's state), so the samples do not depend
    /// on how the blocks are cut.
    ns: u32,
    t: f32,
    inc: f32,
    svf: Svf,
    c: [f32; 4],
    amp: f32,
    pl: f32,
    pr: f32,
}

#[derive(Clone, Copy, Default)]
struct Singer {
    ph: [f32; SINGERS],
    inc: [f32; SINGERS],
    amp: f32,
    d: f32,
    order: u64,
    erode: f32,
}

struct Str {
    /// Index into `Sources::buf` (each string has `len_max` samples).
    base: usize,
    /// The voice slot it follows (usize::MAX: none).
    voice: usize,
    order: u64,
    delay: f32,
    w: usize,
    lp: f32,
    dc_x: f32,
    dc_y: f32,
    amp: f32,
    d: f32,
    bow: f32,
    bow_d: f32,
    bow_lp: f32,
    fb: f32,
    /// Makes up for the loop's damping at the string's pitch.
    comp: f32,
    pan: f32,
    live: bool,
    /// The bow's own noise.
    noise: Rng,
}

/// What the engine tells the sources at a control update.
pub struct SrcCtl<'a> {
    pub grain: f32,
    pub choir: f32,
    pub abyss: f32,
    pub strings: f32,
    pub weather: f32,
    pub dark: f32,
    pub motion: f32,
    pub evo: f32,
    pub wear: f32,
    /// The walks' time step (0 while frozen).
    pub wdt: f32,
    pub f1: f32,
    pub f2: f32,
    /// Per voice slot: (active, gated, f0, gain, order).
    pub voices: &'a [(bool, bool, f32, f32, u64)],
    /// The lowest held note's frequency and its envelope.
    pub low: Option<(f32, f32)>,
}

pub struct Sources {
    sr: f32,
    inv_sr: f32,
    rng: Rng,
    noise: Rng,
    // Grains.
    grains: [Grain; NG],
    grain_wait: f32,
    grain_rate: f32,
    grain_amp: f32,
    grain_dark: f32,
    grain_notes: [f32; 8],
    grain_n: usize,
    // Choir.
    singers: Vec<Singer>,
    formant: [[Svf; 3]; 2],
    formant_c: [[f32; 4]; 3],
    formant_g: [f32; 3],
    choir_on: bool,
    sag: Walk,
    erode: Vec<Walk>,
    // Abyss.
    abyss_ph: f32,
    abyss_inc: f32,
    abyss_amp: f32,
    abyss_d: f32,
    abyss_drift: Walk,
    abyss_w: f32,
    // Strings.
    strings: Vec<Str>,
    buf: Vec<f32>,
    len_max: usize,
    str_walk: Vec<Walk>,
    str_lp_a: f32,
    // Weather.
    rain_env: [f32; 2],
    rain_dec: f32,
    rain_p: f32,
    rain_amp: f32,
    rain_svf: [Svf; 2],
    rain_c: [f32; 4],
    howl: [Svf; 2],
    howl_c: [[f32; 4]; 2],
    howl_amp: f32,
    howl_d: f32,
    howl_walk: [Walk; 3],
    thunder: f32,
    thunder_env: f32,
    thunder_att: f32,
    thunder_dec: f32,
    thunder_lp: [f32; 2],
    thunder_wait: f32,
    weather_on: bool,
    // Scale chimes.
    bells: [Mode; NB],
    bell_pan: [f32; NB],
    bell_next: usize,
    /// Energy per source this block (grain, choir, abyss, strings,
    /// weather), for the meters.
    pub sq: [f32; 5],
}

impl Sources {
    pub fn new(sr: f32) -> Self {
        let mut rng = Rng::new(7);
        let w = Walk::new(&mut rng);
        // The strings go down to about 55 Hz (lower notes play an octave up).
        let len_max = ((sr / 50.0) as usize + 8).next_power_of_two();
        let strings = (0..NS)
            .map(|k| Str {
                base: k * len_max,
                voice: usize::MAX,
                order: 0,
                delay: 100.0,
                w: 0,
                lp: 0.0,
                dc_x: 0.0,
                dc_y: 0.0,
                amp: 0.0,
                d: 0.0,
                bow: 0.0,
                bow_d: 0.0,
                bow_lp: 0.0,
                fb: 0.99,
                comp: 1.0,
                pan: [-0.5, 0.45, -0.2, 0.25][k],
                live: false,
                noise: Rng::new(100 + k as u32),
            })
            .collect();
        Sources {
            sr,
            inv_sr: 1.0 / sr,
            rng,
            noise: Rng::new(11),
            grains: [Grain::default(); NG],
            grain_wait: 0.0,
            grain_rate: 0.0,
            grain_amp: 0.0,
            grain_dark: 0.5,
            grain_notes: [0.0; 8],
            grain_n: 0,
            singers: vec![Singer::default(); super::engine::NV],
            formant: [[Svf::default(); 3]; 2],
            formant_c: [svf_coefs(sr, 500.0, 0.3); 3],
            formant_g: [1.0, 0.6, 0.3],
            choir_on: false,
            sag: w,
            erode: vec![w; super::engine::NV],
            abyss_ph: 0.0,
            abyss_inc: 0.0,
            abyss_amp: 0.0,
            abyss_d: 0.0,
            abyss_drift: w,
            abyss_w: 0.0,
            strings,
            buf: vec![0.0; NS * len_max],
            len_max,
            str_walk: vec![w; NS],
            str_lp_a: 0.5,
            rain_env: [0.0; 2],
            rain_dec: 0.99,
            rain_p: 0.0,
            rain_amp: 0.0,
            rain_svf: [Svf::default(); 2],
            rain_c: svf_coefs(sr, 2500.0, 1.2),
            howl: [Svf::default(); 2],
            howl_c: [svf_coefs(sr, 400.0, 0.1); 2],
            howl_amp: 0.0,
            howl_d: 0.0,
            howl_walk: [w; 3],
            thunder: 0.0,
            thunder_env: 0.0,
            thunder_att: 0.0,
            thunder_dec: 0.0,
            thunder_lp: [0.0; 2],
            thunder_wait: 10.0,
            weather_on: false,
            bells: [Mode::default(); NB],
            bell_pan: [-0.6, 0.5, -0.2, 0.7, -0.4, 0.2],
            bell_next: 0,
            sq: [0.0; 5],
        }
    }

    /// Back to silence with the seed's life from the top. Allocates
    /// nothing.
    pub fn reset(&mut self, seed: u32) {
        self.rng = Rng::new(seed.wrapping_mul(0x85eb_ca6b) ^ 0x2545_f491);
        self.noise = Rng::new(seed ^ 0x9e37_79b9 ^ 0x1234);
        let rng = &mut self.rng;
        self.grains = [Grain::default(); NG];
        self.grain_wait = 0.0;
        self.grain_amp = 0.0;
        for s in self.singers.iter_mut() {
            *s = Singer::default();
        }
        self.formant = [[Svf::default(); 3]; 2];
        self.choir_on = false;
        self.sag = Walk::new(rng);
        for w in self.erode.iter_mut() {
            *w = Walk::new(rng);
        }
        self.abyss_ph = 0.0;
        self.abyss_amp = 0.0;
        self.abyss_d = 0.0;
        self.abyss_w = 0.0;
        self.abyss_drift = Walk::new(rng);
        for (k, s) in self.strings.iter_mut().enumerate() {
            s.noise = Rng::new(seed.wrapping_mul(31).wrapping_add(100 + k as u32));
            s.voice = usize::MAX;
            s.live = false;
            s.amp = 0.0;
            s.d = 0.0;
            s.bow = 0.0;
            s.bow_d = 0.0;
            s.lp = 0.0;
            s.dc_x = 0.0;
            s.dc_y = 0.0;
            s.bow_lp = 0.0;
        }
        self.buf.fill(0.0);
        for w in self.str_walk.iter_mut() {
            *w = Walk::new(rng);
        }
        self.rain_env = [0.0; 2];
        self.rain_svf = [Svf::default(); 2];
        self.howl = [Svf::default(); 2];
        self.howl_amp = 0.0;
        self.howl_d = 0.0;
        for w in self.howl_walk.iter_mut() {
            *w = Walk::new(rng);
        }
        self.thunder = 0.0;
        self.thunder_env = 0.0;
        self.thunder_lp = [0.0; 2];
        self.thunder_wait = 6.0 + 20.0 * rng.unit();
        self.weather_on = false;
        for b in self.bells.iter_mut() {
            b.reset();
        }
        self.bell_next = 0;
        self.sq = [0.0; 5];
    }

    /// Whether anything sounds or rings.
    pub fn busy(&self) -> bool {
        self.grains.iter().any(|g| g.on)
            || self.choir_on
            || self.abyss_amp > 1e-6
            || self.abyss_d > 0.0
            || self.strings.iter().any(|s| s.live)
            || self.weather_on
            || self.bells.iter().any(|b| b.level() > 1e-5)
    }

    /// Strike a scale chime at `f` Hz.
    pub fn chime(&mut self, f: f32, amp: f32) {
        let k = self.bell_next;
        self.bell_next = (k + 1) % NB;
        let b = &mut self.bells[k];
        b.reset();
        let t60 = 5.0 + 4.0 * self.rng.unit();
        b.tune(self.sr, f.min(0.4 * self.sr), t60);
        b.strike(amp * BELL_GAIN);
    }

    /// The control update (every 32 samples).
    pub fn control(&mut self, g: &SrcCtl, ctl: f32) {
        let sr = self.sr;
        let dt = ctl * self.inv_sr;
        let wdt = g.wdt;
        // ---- grains: where they may land, how often, how loud.
        self.grain_n = 0;
        for v in g.voices.iter() {
            if v.0 && v.1 && self.grain_n < 8 {
                self.grain_notes[self.grain_n] = v.2;
                self.grain_n += 1;
            }
        }
        let env = g.low.map(|x| x.1).unwrap_or(0.0);
        let any_gain = g.voices.iter().fold(0.0f32, |m, v| m.max(v.3));
        self.grain_amp = g.grain * GRAIN_GAIN * any_gain;
        self.grain_rate = (4.0 + 40.0 * g.grain.sqrt()) * (0.6 + 0.8 * g.motion);
        self.grain_dark = g.dark;
        if self.grain_amp > 1e-5 && self.grain_n > 0 {
            self.grain_wait -= dt;
            while self.grain_wait <= 0.0 {
                self.spawn_grain();
                self.grain_wait += self.rng.exp_time(1.0 / self.grain_rate.max(0.5));
            }
        }

        // ---- choir: three singers per held note through vowel formants.
        let sag = self.sag.step(&mut self.rng, wdt, 40.0 - 25.0 * g.evo);
        self.formant_c[0] = svf_coefs(sr, g.f1.clamp(220.0, 900.0), 0.28);
        self.formant_c[1] = svf_coefs(sr, (g.f2 * 0.9).clamp(600.0, 2400.0), 0.22);
        self.formant_c[2] = svf_coefs(sr, 2700.0 - 600.0 * g.dark, 0.2);
        self.formant_g = [1.0, 0.55 - 0.3 * g.dark, 0.28 - 0.22 * g.dark];
        let mut on = false;
        for (i, v) in g.voices.iter().enumerate() {
            let s = &mut self.singers[i];
            let (active, _, f0, gain, order) = *v;
            if !active || g.choir <= 0.0 {
                s.d = -s.amp / ctl;
                if s.amp.abs() < 1e-7 {
                    s.amp = 0.0;
                    s.d = 0.0;
                } else {
                    on = true;
                }
                continue;
            }
            if s.order != order {
                s.order = order;
                for k in 0..SINGERS {
                    s.ph[k] = self.rng.unit();
                }
            }
            // The choir sings an octave over low notes.
            let mut f = f0;
            while f < 110.0 {
                f *= 2.0;
            }
            // It sags flat as it decays.
            let flat = -(6.0 + 14.0 * g.wear) * sag;
            for k in 0..SINGERS {
                let cents = [-7.0, 0.0, 6.0][k] * (0.5 + g.motion) + flat;
                s.inc[k] = (f * (cents / 1200.0).exp2() * self.inv_sr).min(0.45);
            }
            // Decaying: it erodes away and comes back, deeper with Decay.
            let e = self.erode[i].step(&mut self.rng, wdt, 16.0 - 8.0 * g.evo);
            let depth = 0.45 + 0.5 * g.wear;
            s.erode = 1.0 - depth * smooth01((e - 0.35) / 0.5);
            let target = g.choir * CHOIR_GAIN * gain * s.erode;
            s.d = (target - s.amp) / ctl;
            on = true;
        }
        self.choir_on = on;

        // ---- abyss: far below the lowest note, drifting slowly.
        let drift = self
            .abyss_drift
            .step(&mut self.rng, wdt, 70.0 - 40.0 * g.evo);
        let k_w = 1.0 - (-dt / 1.5).exp();
        let (low_f, low_env) = g.low.unwrap_or((0.0, 0.0));
        let want = if g.low.is_some() { 1.0 } else { 0.0 };
        self.abyss_w += (want - self.abyss_w) * k_w;
        let mut f = low_f.max(20.0);
        while f >= 55.0 {
            f *= 0.5;
        }
        while f < 27.0 {
            f *= 2.0;
        }
        let cents = (2.0 * drift - 1.0) * (12.0 + 30.0 * g.motion);
        self.abyss_inc = (f * (cents / 1200.0).exp2() * self.inv_sr).min(0.45);
        let target = g.abyss * ABYSS_GAIN * (0.5 + g.dark) * low_env.max(env) * self.abyss_w;
        if target == 0.0 && self.abyss_amp.abs() < 1e-7 {
            self.abyss_amp = 0.0;
        }
        self.abyss_d = (target - self.abyss_amp) / ctl;

        // ---- strings: the lowest held notes, bowed into feedback.
        // The loop's damping: brighter strings ring longer.
        self.str_lp_a =
            1.0 - (-std::f32::consts::TAU * (4500.0 - 3200.0 * g.dark) * self.inv_sr).exp();
        let mut held: [(usize, f32, f32, u64); NS] = [(usize::MAX, 0.0, 0.0, 0); NS];
        let mut nh = 0;
        if g.strings > 0.0 {
            let mut order: [usize; 16] = [0; 16];
            let nv = g.voices.len().min(16);
            for (k, o) in order.iter_mut().enumerate().take(nv) {
                *o = k;
            }
            order[..nv].sort_by(|a, b| {
                g.voices[*a]
                    .2
                    .partial_cmp(&g.voices[*b].2)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for &i in order[..nv].iter() {
                let v = g.voices[i];
                if v.0 && nh < NS {
                    held[nh] = (i, v.2, v.3, v.4);
                    nh += 1;
                }
            }
        }
        for k in 0..NS {
            let w = self.str_walk[k].step(&mut self.rng, wdt, 9.0 - 5.0 * g.evo);
            let s = &mut self.strings[k];
            if k < nh {
                let (vi, f0, gain, order) = held[k];
                if s.voice != vi || s.order != order {
                    // A new note: tune and start from silence.
                    s.voice = vi;
                    s.order = order;
                    let mut f = f0;
                    while f < 55.0 {
                        f *= 2.0;
                    }
                    while f > 440.0 {
                        f *= 0.5;
                    }
                    s.delay = (sr / f).clamp(4.0, (self.len_max - 4) as f32);
                    // The loop filter's gain at the pitch (one pole).
                    let w = std::f32::consts::TAU * f * self.inv_sr;
                    let a = self.str_lp_a;
                    let re = 1.0 - (1.0 - a) * w.cos();
                    let im = (1.0 - a) * w.sin();
                    s.comp = ((re * re + im * im).sqrt() / a).min(1.5);
                    self.buf[s.base..s.base + self.len_max].fill(0.0);
                    s.lp = 0.0;
                    s.dc_x = 0.0;
                    s.dc_y = 0.0;
                    s.amp = 0.0;
                    s.bow = 0.0;
                }
                // Below 1 it sinks back to breath, above it swells into
                // feedback until the soft clip holds it.
                s.fb = (0.982 + 0.06 * w * (0.6 + 0.4 * g.motion)) * s.comp;
                let bow_t = 0.02 + 0.05 * w * w;
                s.bow_d = (bow_t - s.bow) / ctl;
                let target = g.strings * STRING_GAIN * gain;
                s.d = (target - s.amp) / ctl;
                s.live = true;
            } else {
                s.bow_d = -s.bow / ctl;
                s.d = -s.amp / ctl;
                if s.amp < 1e-6 && s.live && s.bow < 1e-6 {
                    s.live = false;
                    s.voice = usize::MAX;
                    s.amp = 0.0;
                    s.d = 0.0;
                    s.bow = 0.0;
                    s.bow_d = 0.0;
                }
            }
        }

        // ---- weather: rain, a howling wind, far thunder.
        let wl = g.weather * env.max(any_gain);
        let gust = self.howl_walk[0].step(&mut self.rng, wdt, 6.0 - 3.0 * g.evo);
        let ha = self.howl_walk[1].step(&mut self.rng, wdt, 9.0);
        let hb = self.howl_walk[2].step(&mut self.rng, wdt, 11.0);
        for (c, h) in [ha, hb].iter().enumerate() {
            let fc = 230.0 * (h * 2.0 - g.dark * 0.6).exp2();
            self.howl_c[c] = svf_coefs(sr, fc, 0.06 + 0.06 * (1.0 - g.dark));
        }
        let howl_t = wl * HOWL_GAIN * (0.15 + 1.2 * gust * gust);
        self.howl_d = (howl_t - self.howl_amp) / ctl;
        // Rain: drops a second, louder with more weather.
        self.rain_p = (30.0 + 500.0 * g.weather) * self.inv_sr;
        self.rain_amp = wl * RAIN_GAIN;
        self.rain_dec = (-1.0 / (0.0025 * sr)).exp();
        self.rain_c = svf_coefs(sr, 3200.0 - 1800.0 * g.dark, 1.3);
        if wl > 1e-4 {
            self.thunder_wait -= dt;
            if self.thunder_wait <= 0.0 {
                self.thunder_wait = 0.3 * 45.0 + self.rng.exp_time(45.0 / (0.3 + g.weather));
                self.thunder = wl * THUNDER_GAIN * (0.5 + 0.5 * self.rng.unit());
                self.thunder_att = 1.0 / (0.4 * sr);
                let t60 = 4.0 + 5.0 * self.rng.unit();
                self.thunder_dec = 10f32.powf(-3.0 / (t60 * sr));
            }
        }
        self.weather_on = self.howl_amp > 1e-6
            || howl_t > 0.0
            || self.rain_amp > 0.0
            || self.rain_env.iter().any(|e| *e > 1e-6)
            || self.thunder > 0.0
            || self.thunder_env > 1e-6;
    }

    fn spawn_grain(&mut self) {
        let Some(k) = self.grains.iter().position(|g| !g.on) else {
            return;
        };
        let rng = &mut self.rng;
        let note = self.grain_notes[((rng.unit() * self.grain_n as f32) as usize).min(7)];
        // A harmonic of a held note, lower ones when dark.
        let top = 2.0 + 10.0 * (1.0 - self.grain_dark);
        let h = (1.0 + rng.unit() * top).round();
        let f = (note * h).clamp(60.0, 0.38 * self.sr);
        let len = 0.03 + 0.22 * rng.unit() * rng.unit();
        let q = 0.08 + 0.25 * rng.unit();
        let pan = rng.bi() * 0.8;
        let amp = self.grain_amp * (0.3 + 0.7 * rng.unit());
        let ns = Rng::new(rng.0 ^ k as u32).0;
        let g = &mut self.grains[k];
        g.ns = ns;
        g.on = true;
        g.t = 0.0;
        g.inc = 1.0 / (len * self.sr);
        g.svf = Svf::default();
        g.c = svf_coefs(self.sr, f, q);
        // Equal power across centre and width of the band.
        g.amp = amp * (q * self.sr / (std::f32::consts::PI * f)).sqrt() * 1.732;
        g.pl = (0.5 - 0.5 * pan).sqrt();
        g.pr = (0.5 + 0.5 * pan).sqrt();
    }

    /// Render `n` samples: the dry sources into `l`, `r` (added), the
    /// distant ones (thunder, chimes) into `fl`, `fr`.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], fl: &mut [f32], fr: &mut [f32]) {
        let n = l.len();
        // Grains.
        if self.grains.iter().any(|g| g.on) {
            let mut e = 0.0f32;
            for g in self.grains.iter_mut().filter(|g| g.on) {
                let mut noise = Rng(g.ns);
                for i in 0..n {
                    if g.t >= 1.0 {
                        g.on = false;
                        break;
                    }
                    let w = sin01(g.t * 0.5);
                    g.t += g.inc;
                    let y = g.svf.tick(noise.bi(), &g.c).1 * g.amp * w * w;
                    l[i] += y * g.pl;
                    r[i] += y * g.pr;
                    e += y * y;
                }
                g.ns = noise.0;
            }
            self.sq[0] += e;
        }
        // Choir.
        if self.choir_on {
            let mut e = 0.0f32;
            for i in 0..n {
                let (mut a, mut b) = (0.0f32, 0.0f32);
                for s in self.singers.iter_mut() {
                    if s.amp == 0.0 && s.d == 0.0 {
                        continue;
                    }
                    s.amp += s.d;
                    let mut y = [0.0f32; SINGERS];
                    for k in 0..SINGERS {
                        let p = s.ph[k] + s.inc[k];
                        let p = p - (p as i32) as f32;
                        s.ph[k] = p;
                        y[k] = (2.0 * p - 1.0 - poly_blep(p, s.inc[k])) * s.amp;
                    }
                    a += y[0] + 0.5 * y[1];
                    b += y[2] + 0.5 * y[1];
                }
                let mut out = [0.0f32; 2];
                for (ch, x) in [a, b].into_iter().enumerate() {
                    let mut o = 0.0;
                    for k in 0..3 {
                        o += self.formant[ch][k].tick(x, &self.formant_c[k]).1 * self.formant_g[k];
                    }
                    out[ch] = o;
                }
                l[i] += out[0];
                r[i] += out[1];
                e += 0.5 * (out[0] * out[0] + out[1] * out[1]);
            }
            self.sq[1] += e;
            for s in self.singers.iter_mut() {
                if s.amp.abs() < 1e-7 && s.d <= 0.0 {
                    s.amp = 0.0;
                    s.d = 0.0;
                }
            }
        }
        // Abyss.
        if self.abyss_amp != 0.0 || self.abyss_d != 0.0 {
            let mut e = 0.0f32;
            for i in 0..n {
                self.abyss_amp = (self.abyss_amp + self.abyss_d).max(0.0);
                self.abyss_ph = fract(self.abyss_ph + self.abyss_inc);
                let p = self.abyss_ph;
                let y = (sin01(p) + 0.18 * sin01(fract(2.0 * p)) + 0.06 * sin01(fract(3.0 * p)))
                    * self.abyss_amp;
                l[i] += y;
                r[i] += y;
                e += y * y;
            }
            if self.abyss_amp == 0.0 && self.abyss_d <= 0.0 {
                self.abyss_d = 0.0;
            }
            self.sq[2] += e;
        }
        // Strings.
        let lm = self.len_max;
        let mask = lm - 1;
        let a_lp = self.str_lp_a;
        let dc_r = 1.0 - std::f32::consts::TAU * 5.0 * self.inv_sr;
        let mut e = 0.0f32;
        for s in self.strings.iter_mut().filter(|s| s.live) {
            let buf = &mut self.buf[s.base..s.base + lm];
            let (pl, pr) = ((0.5 - 0.5 * s.pan).sqrt(), (0.5 + 0.5 * s.pan).sqrt());
            for i in 0..n {
                s.amp += s.d;
                s.bow += s.bow_d;
                // Read the string a delay behind (linear between samples).
                let rp = s.w as f32 + lm as f32 - s.delay;
                let ri = rp as usize;
                let fr_ = rp - ri as f32;
                let y0 = buf[ri & mask];
                let y1 = buf[(ri + 1) & mask];
                let y = y0 + (y1 - y0) * fr_;
                s.lp += a_lp * (y - s.lp);
                // DC blocker, then the bow's breathy push and soft clip.
                let dc = s.lp - s.dc_x + dc_r * s.dc_y;
                s.dc_x = s.lp;
                s.dc_y = dc;
                s.bow_lp += 0.3 * (s.noise.bi() - s.bow_lp);
                let x = soft(dc * s.fb + s.bow_lp * s.bow);
                buf[s.w] = x;
                s.w = (s.w + 1) & mask;
                let o = y * s.amp;
                l[i] += o * pl;
                r[i] += o * pr;
                e += o * o;
            }
        }
        self.sq[3] += e;
        // Weather.
        if self.weather_on {
            let mut e = 0.0f32;
            for i in 0..n {
                self.howl_amp = (self.howl_amp + self.howl_d).max(0.0);
                let mut out = [0.0f32; 2];
                for ch in 0..2 {
                    // Rain: short bursts of noise, a drop at a time.
                    if self.noise.unit() < self.rain_p {
                        self.rain_env[ch] += self.rain_amp * (0.2 + self.noise.unit());
                    }
                    self.rain_env[ch] *= self.rain_dec;
                    let x = self.noise.bi();
                    let rain = self.rain_svf[ch]
                        .tick(x * self.rain_env[ch], &self.rain_c)
                        .1;
                    let howl = self.howl[ch].tick(self.noise.bi(), &self.howl_c[ch]).1;
                    out[ch] = rain + howl * self.howl_amp * 6.0;
                }
                // Thunder rolls in from far away.
                if self.thunder > 0.0 || self.thunder_env > 1e-6 {
                    if self.thunder > 0.0 {
                        self.thunder_env += self.thunder_att * self.thunder;
                        if self.thunder_env >= self.thunder {
                            self.thunder = 0.0;
                        }
                    } else {
                        self.thunder_env *= self.thunder_dec;
                    }
                    for ch in 0..2 {
                        self.thunder_lp[ch] += 0.012 * (self.noise.bi() - self.thunder_lp[ch]);
                        let y = self.thunder_lp[ch] * self.thunder_env * 6.0;
                        if ch == 0 {
                            fl[i] += y;
                        } else {
                            fr[i] += y;
                        }
                    }
                }
                l[i] += out[0];
                r[i] += out[1];
                e += 0.5 * (out[0] * out[0] + out[1] * out[1]);
            }
            self.sq[4] += e;
        }
        // Scale chimes, sent far.
        if self.bells.iter().any(|b| b.level() > 1e-6) {
            for i in 0..n {
                let (mut a, mut b) = (0.0f32, 0.0f32);
                for k in 0..NB {
                    let y = self.bells[k].tick(0.0);
                    a += y * (1.0 - self.bell_pan[k]);
                    b += y * (1.0 + self.bell_pan[k]);
                }
                fl[i] += a;
                fr[i] += b;
            }
        }
    }
}

#[inline]
fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The polyBLEP correction for a rising saw at phase `p` with increment
/// `dt`.
#[inline]
fn poly_blep(p: f32, dt: f32) -> f32 {
    if p < dt {
        let t = p / dt;
        t + t - t * t - 1.0
    } else if p > 1.0 - dt {
        let t = (p - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}
