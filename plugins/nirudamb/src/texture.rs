//! Textures: six synthesized beds for a channel. Wind, a cistern (deep
//! water resonance with drips), distant machinery, chains, deep rumble and
//! breath. They follow the held notes: a texture swells in while a note is
//! held and fades after it (the channel's attack and release), and the
//! tuned parts (the cistern's ring, the machinery's hum, the chains' links,
//! the rumble's sub, the breath's formants) follow the lowest held note.
//!
//! All of it is original synthesis built from the kit's and NIRUDRONE's
//! parts (`Rng`, `Walk`, the SVF and the modal resonator). Everything random
//! comes from a seed, renewed in control steps of `CTL` samples counted from
//! the start, so a render repeats exactly whatever the block size.
// The texture walks small parallel arrays by index.
#![allow(clippy::needless_range_loop)]
use niruaudio::engines::drone::dsp::{soft, svf_coefs, Mode, Rng, Svf, Walk};

pub const WIND: usize = 0;
pub const CISTERN: usize = 1;
pub const MACHINERY: usize = 2;
pub const CHAINS: usize = 3;
pub const RUMBLE: usize = 4;
pub const BREATH: usize = 5;

/// Samples between control updates.
const CTL: usize = 32;
/// Comb delay length (enough for 20 Hz at 192 kHz).
const COMB_LEN: usize = 16384;
const NCOMB: usize = 4;
const NLINK: usize = 6;
/// Gain per kind, set by measurement (`tests::textures_are_level_matched`).
const KIND_GAIN: [f32; 6] = [1.9, 2.6, 1.7, 2.2, 2.4, 2.3];

/// Inharmonic ratios for struck chain links and machine clanks.
const LINK_RATIOS: [f32; NLINK] = [1.0, 2.32, 3.87, 5.21, 7.13, 9.46];

struct Comb {
    buf: Box<[f32]>,
    w: usize,
    len: usize,
    lp: f32,
}

impl Comb {
    fn new() -> Self {
        Comb {
            buf: vec![0.0; COMB_LEN].into_boxed_slice(),
            w: 0,
            len: 100,
            lp: 0.0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, fb: f32, damp: f32) -> f32 {
        let r = (self.w + COMB_LEN - self.len) & (COMB_LEN - 1);
        let y = self.buf[r];
        self.lp += (y - self.lp) * damp;
        self.buf[self.w] = x + self.lp * fb;
        self.w = (self.w + 1) & (COMB_LEN - 1);
        y
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.lp = 0.0;
    }
}

pub struct Texture {
    sr: f32,
    pub kind: usize,
    rng: Rng,
    noise: [Rng; 2],
    walks: [Walk; 8],
    /// Held notes (key, velocity) in order of arrival.
    held: [(u8, f32); 16],
    nheld: usize,
    gate: bool,
    env: f32,
    att: f32,
    rel: f32,
    vel: f32,
    /// Frequency of the lowest held note, glided.
    f0: f32,
    f0_target: f32,
    ctl_left: usize,
    // Shared state of the kinds.
    bp: [[Svf; 4]; 2],
    bp_c: [[f32; 4]; 4],
    lp: [Svf; 2],
    lp_c: [f32; 4],
    brown: [f32; 2],
    combs: [[Comb; NCOMB]; 2],
    links: [[Mode; NLINK]; 2],
    /// Time to the next event (samples) and an event's remaining hits.
    next_event: f32,
    burst_left: u32,
    burst_gap: f32,
    drip_ph: f32,
    drip_f: f32,
    drip_amp: f32,
    drip_pan: f32,
    thump_ph: f32,
    thump_amp: f32,
    hum_ph: f32,
    breath_ph: f32,
    gust: f32,
    amp_now: f32,
    tone: f32,
    motion: f32,
    /// What the control step worked out for the audio loop.
    k: Frame,
}

#[derive(Clone, Copy, Default)]
struct Frame {
    g: [f32; 4],
    pan: [f32; 4],
    comb_fb: f32,
    comb_damp: f32,
    thump_rate: f32,
    hum_f: f32,
}

impl Texture {
    pub fn new(sr: f32) -> Self {
        let mut rng = Rng::new(0x7e57);
        let walks = std::array::from_fn(|_| Walk::new(&mut rng));
        Texture {
            sr,
            kind: WIND,
            rng,
            noise: [Rng::new(11), Rng::new(23)],
            walks,
            held: [(0, 0.0); 16],
            nheld: 0,
            gate: false,
            env: 0.0,
            att: 0.001,
            rel: 0.001,
            vel: 1.0,
            f0: 55.0,
            f0_target: 55.0,
            ctl_left: 0,
            bp: [[Svf::default(); 4]; 2],
            bp_c: [[0.0; 4]; 4],
            lp: [Svf::default(); 2],
            lp_c: [0.0; 4],
            brown: [0.0; 2],
            combs: [
                std::array::from_fn(|_| Comb::new()),
                std::array::from_fn(|_| Comb::new()),
            ],
            links: [[Mode::default(); NLINK]; 2],
            next_event: 0.0,
            burst_left: 0,
            burst_gap: 0.0,
            drip_ph: 0.0,
            drip_f: 0.0,
            drip_amp: 0.0,
            drip_pan: 0.0,
            thump_ph: 0.0,
            thump_amp: 0.0,
            hum_ph: 0.0,
            breath_ph: 0.0,
            gust: 0.5,
            amp_now: 0.0,
            tone: 0.5,
            motion: 0.3,
            k: Frame::default(),
        }
    }

    /// Back to silence with the seed's life from the top. Allocates
    /// nothing.
    pub fn reset(&mut self, seed: u32) {
        self.rng = Rng::new(0x7e57 ^ seed.wrapping_mul(0x9e37_79b9));
        let mut r = Rng::new(seed.wrapping_add(17));
        for w in self.walks.iter_mut() {
            *w = Walk::new(&mut r);
        }
        self.noise = [
            Rng::new(seed.wrapping_mul(3) + 11),
            Rng::new(seed.wrapping_mul(5) + 23),
        ];
        self.nheld = 0;
        self.gate = false;
        self.env = 0.0;
        self.ctl_left = 0;
        for s in self.bp.iter_mut().flatten() {
            s.reset();
        }
        for s in self.lp.iter_mut() {
            s.reset();
        }
        self.brown = [0.0; 2];
        for c in self.combs.iter_mut().flatten() {
            c.clear();
        }
        for m in self.links.iter_mut().flatten() {
            m.reset();
        }
        self.next_event = 0.0;
        self.burst_left = 0;
        self.drip_amp = 0.0;
        self.thump_amp = 0.0;
        self.thump_ph = 0.0;
        self.hum_ph = 0.0;
        self.breath_ph = 0.0;
        self.amp_now = 0.0;
    }

    /// Whether it makes no sound and will make none until a note.
    pub fn idle(&self) -> bool {
        !self.gate && self.env < 1e-5 && self.amp_now < 1e-5
    }

    pub fn note_on(&mut self, key: u8, vel: f32) {
        if self.nheld < self.held.len() {
            self.held[self.nheld] = (key, vel);
            self.nheld += 1;
        }
        self.retune();
        if !self.gate {
            self.vel = vel;
            if self.env < 1e-4 {
                self.f0 = self.f0_target;
                // A new swell starts its events soon.
                self.next_event = 0.05 * self.sr;
            }
        } else {
            self.vel = self.vel.max(vel);
        }
        self.gate = true;
    }

    pub fn note_off(&mut self, key: u8) {
        if let Some(i) = self.held[..self.nheld].iter().position(|h| h.0 == key) {
            self.held.copy_within(i + 1..self.nheld, i);
            self.nheld -= 1;
        }
        self.retune();
        if self.nheld == 0 {
            self.gate = false;
        }
    }

    pub fn all_off(&mut self) {
        self.nheld = 0;
        self.gate = false;
    }

    fn retune(&mut self) {
        if let Some(low) = self.held[..self.nheld].iter().map(|h| h.0).min() {
            self.f0_target = 440.0 * ((low as f32 - 69.0) / 12.0).exp2();
        }
    }

    /// Settings: kind, tone (0..1), motion (0..1), attack and release (s).
    pub fn set(&mut self, kind: usize, tone: f32, motion: f32, attack: f32, release: f32) {
        if kind != self.kind {
            self.kind = kind.min(BREATH);
            for c in self.combs.iter_mut().flatten() {
                c.clear();
            }
        }
        self.tone = tone.clamp(0.0, 1.0);
        self.motion = motion.clamp(0.0, 1.0);
        let per = |s: f32| 1.0 / (s.max(0.005) * self.sr / CTL as f32);
        self.att = per(attack);
        self.rel = per(release);
    }

    fn control(&mut self) {
        let dt = CTL as f32 / self.sr;
        let m = self.motion;
        let t = self.tone;
        // Envelope: a linear rise and an exponential fall.
        if self.gate {
            self.env = (self.env + self.att).min(1.0);
        } else {
            self.env *= 1.0 - (6.9 * self.rel).min(1.0);
        }
        self.f0 += (self.f0_target - self.f0) * (dt * 2.0).min(1.0);
        let period = 14.0 - 11.0 * m;
        let mut w = [0.0f32; 8];
        for (i, walk) in self.walks.iter_mut().enumerate() {
            w[i] = walk.step(&mut self.rng, dt, period * (0.6 + 0.12 * i as f32));
        }
        let sr = self.sr;
        let f0 = self.f0;
        let mut k = Frame::default();
        match self.kind {
            WIND => {
                let base = 180.0 * (1.0 + 5.0 * t * t) * (f0 / 65.0).powf(0.25);
                for b in 0..3 {
                    let c = base * (0.6 + 1.6 * w[b] + b as f32 * 0.9);
                    self.bp_c[b] = svf_coefs(sr, c, 0.9 - 0.25 * w[b + 3]);
                    k.g[b] = 0.5 + 0.5 * w[(b + 2) % 8];
                    k.pan[b] = 2.0 * w[(b + 5) % 8] - 1.0;
                }
                // The howl: a narrow band near a harmonic of the note.
                let howl = f0 * (2.0 + (3.0 * w[6]).floor()) * (1.0 + 0.02 * (w[7] - 0.5));
                self.bp_c[3] = svf_coefs(sr, howl.min(4000.0), 0.04 + 0.04 * (1.0 - m));
                k.g[3] = 0.25 * w[7];
                self.gust = 0.35 + 0.65 * w[4].powf(1.5);
            }
            CISTERN => {
                let ratios = [1.0, 1.498, 2.0, 2.997];
                for (c, r) in ratios.iter().enumerate() {
                    for s in 0..2 {
                        let detune = 1.0 + 0.004 * (s as f32 - 0.5) * (1.0 + c as f32);
                        let f = (f0 * r * detune).clamp(20.0, 2000.0);
                        self.combs[s][c].len = ((sr / f) as usize).clamp(2, COMB_LEN - 1);
                    }
                }
                k.comb_fb = 0.955 + 0.03 * t;
                k.comb_damp = 0.15 + 0.5 * t;
                self.lp_c = svf_coefs(sr, 90.0 + 300.0 * t, 0.7);
                k.g[0] = 0.4 + 0.6 * w[0];
            }
            MACHINERY => {
                k.thump_rate = 0.55 + 2.2 * m * (0.8 + 0.4 * w[1]);
                k.hum_f = f0.clamp(25.0, 200.0);
                self.lp_c = svf_coefs(sr, 500.0 + 2500.0 * t * t, 0.9);
                self.bp_c[0] = svf_coefs(sr, 70.0 + 40.0 * w[2], 0.3);
                k.g[0] = 0.5 + 0.5 * w[0];
                for s in 0..2 {
                    for (i, r) in LINK_RATIOS.iter().enumerate() {
                        let f = (f0 * 8.0 * r * (1.0 + 0.01 * s as f32)).min(0.4 * sr);
                        self.links[s][i].tune(sr, f, 0.9 - 0.08 * i as f32);
                    }
                }
            }
            CHAINS => {
                for s in 0..2 {
                    for (i, r) in LINK_RATIOS.iter().enumerate() {
                        let f =
                            (f0 * 6.0 * r * (1.0 + 0.013 * s as f32 + 0.03 * w[i])).min(0.42 * sr);
                        self.links[s][i].tune(sr, f, 0.06 + 0.3 * t * (1.0 - 0.1 * i as f32));
                    }
                }
                self.lp_c = svf_coefs(sr, 1500.0 + 9000.0 * t, 0.8);
            }
            RUMBLE => {
                self.lp_c = svf_coefs(sr, 35.0 + 140.0 * t * (0.7 + 0.6 * w[1]), 0.6);
                k.g[0] = 0.25 + 0.75 * w[0].powf(1.3);
                k.hum_f = (f0 * 0.5).clamp(20.0, 80.0);
            }
            _ => {
                // Breath: a slow inhale and exhale through vowel formants.
                let rate = 1.0 / (6.5 - 4.0 * m);
                self.breath_ph += rate * dt;
                if self.breath_ph >= 1.0 {
                    self.breath_ph -= 1.0;
                }
                let scale = (f0 / 110.0).powf(0.15) * (0.75 + 0.5 * t);
                let inhale = self.breath_ph < 0.4;
                let fm = [380.0, 950.0, 2400.0, 3300.0];
                for b in 0..4 {
                    let shift = if inhale { 1.12 } else { 0.92 };
                    let wander = 0.9 + 0.2 * w[b];
                    self.bp_c[b] =
                        svf_coefs(sr, fm[b] * scale * shift * wander, 0.18 + 0.05 * b as f32);
                    k.g[b] = [1.0, 0.7, 0.35, 0.2][b];
                }
                // The breath's level: a smooth arc per half.
                let p = self.breath_ph;
                let a = if inhale {
                    (std::f32::consts::PI * p / 0.4).sin() * 0.55
                } else {
                    (std::f32::consts::PI * (p - 0.4) / 0.6).sin()
                };
                k.g[0] *= 0.08 + a.max(0.0);
                k.g[1] *= 0.08 + a.max(0.0);
                k.g[2] *= 0.08 + a.max(0.0);
                k.g[3] *= 0.08 + a.max(0.0);
            }
        }
        self.k = k;
    }

    /// Add the texture into `l` and `r` at `gain`.
    pub fn render(&mut self, gain: f32, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut i = 0;
        let g_all = gain * KIND_GAIN[self.kind];
        while i < n {
            if self.ctl_left == 0 {
                self.control();
                self.ctl_left = CTL;
            }
            let seg = self.ctl_left.min(n - i);
            let target = self.env * self.vel.sqrt();
            let step = (target - self.amp_now) / seg as f32;
            for s in 0..seg {
                self.amp_now += step;
                let (a, b) = self.tick();
                l[i + s] += a * self.amp_now * g_all;
                r[i + s] += b * self.amp_now * g_all;
            }
            self.ctl_left -= seg;
            i += seg;
        }
    }

    #[inline]
    fn tick(&mut self) -> (f32, f32) {
        let n0 = self.noise[0].bi();
        let n1 = self.noise[1].bi();
        let sr = self.sr;
        match self.kind {
            WIND => {
                let mut o = [0.0f32; 2];
                for s in 0..2 {
                    let x = if s == 0 { n0 } else { n1 };
                    for b in 0..3 {
                        let (_, bp) = self.bp[s][b].tick(x, &self.bp_c[b]);
                        let p = self.k.pan[b] * (if s == 0 { -1.0 } else { 1.0 });
                        o[s] += bp * self.k.g[b] * (1.0 + 0.6 * p);
                    }
                    let (_, howl) = self.bp[s][3].tick(x, &self.bp_c[3]);
                    o[s] += howl * self.k.g[3] * 2.5;
                }
                (o[0] * self.gust * 0.5, o[1] * self.gust * 0.5)
            }
            CISTERN => {
                // Drips: a falling plink at random times.
                self.next_event -= 1.0;
                if self.next_event <= 0.0 {
                    let mean = (1.6 - 1.2 * self.motion) * sr;
                    self.next_event = mean * (0.3 + 1.4 * self.rng.unit());
                    self.drip_f = 1400.0 + 1600.0 * self.rng.unit();
                    self.drip_amp = 0.25 + 0.6 * self.rng.unit();
                    self.drip_pan = self.rng.bi();
                    self.drip_ph = 0.0;
                }
                let mut drip = 0.0;
                if self.drip_amp > 1e-4 {
                    self.drip_ph += self.drip_f / sr;
                    self.drip_f *= 1.0 - 18.0 / sr;
                    drip = (std::f32::consts::TAU * self.drip_ph).sin() * self.drip_amp;
                    self.drip_amp *= 1.0 - 60.0 / sr;
                }
                // Low water noise keeps the tank breathing.
                for s in 0..2 {
                    let x = if s == 0 { n0 } else { n1 };
                    self.brown[s] = (self.brown[s] + 0.02 * x) * 0.998;
                }
                let mut o = [0.0f32; 2];
                for s in 0..2 {
                    let (low, _) = self.lp[s].tick(self.brown[s], &self.lp_c);
                    let pan = 1.0 + 0.7 * self.drip_pan * if s == 0 { -1.0 } else { 1.0 };
                    let x = low * 0.6 * self.k.g[0] + drip * 0.05 * pan;
                    let mut sum = 0.0;
                    for c in 0..NCOMB {
                        sum += self.combs[s][c].tick(x, self.k.comb_fb, self.k.comb_damp);
                    }
                    o[s] = sum * 0.22 + drip * 0.08 * pan + low * 0.4;
                }
                (o[0], o[1])
            }
            MACHINERY => {
                self.thump_ph += self.k.thump_rate / sr;
                if self.thump_ph >= 1.0 {
                    self.thump_ph -= 1.0;
                    self.thump_amp = 0.7 + 0.3 * self.rng.unit();
                    // Now and then a clank of loose metal.
                    if self.rng.unit() < 0.18 + 0.3 * self.motion {
                        let a = 0.2 + 0.4 * self.rng.unit();
                        for s in 0..2 {
                            for m in 0..NLINK {
                                self.links[s][m].strike(a * (0.5 + 0.5 * self.rng.unit()));
                            }
                        }
                    }
                }
                self.thump_amp *= 1.0 - 9.0 / sr;
                self.hum_ph += self.k.hum_f / sr;
                if self.hum_ph >= 1.0 {
                    self.hum_ph -= 1.0;
                }
                let saw = 2.0 * self.hum_ph - 1.0;
                let thump = (std::f32::consts::TAU * self.thump_ph * 60.0
                    / self.k.thump_rate.max(0.1))
                .sin()
                    * self.thump_amp;
                let mut o = [0.0f32; 2];
                for s in 0..2 {
                    let x = if s == 0 { n0 } else { n1 };
                    let (_, grind) = self.bp[s][0].tick(x, &self.bp_c[0]);
                    let mut clank = 0.0;
                    for m in 0..NLINK {
                        clank += self.links[s][m].tick(0.0);
                    }
                    let raw =
                        soft(saw * 0.35 + thump * 0.9) + grind * 0.5 * self.k.g[0] + clank * 0.12;
                    let (low, _) = self.lp[s].tick(raw, &self.lp_c);
                    o[s] = low * 0.6;
                }
                (o[0], o[1])
            }
            CHAINS => {
                self.next_event -= 1.0;
                if self.burst_left == 0 && self.next_event <= 0.0 {
                    // A drag: a burst of link hits.
                    self.burst_left = 5 + (self.rng.unit() * 20.0) as u32;
                    self.burst_gap = 0.0;
                    let mean = (3.5 - 2.8 * self.motion) * sr;
                    self.next_event = mean * (0.4 + 1.2 * self.rng.unit());
                }
                if self.burst_left > 0 {
                    self.burst_gap -= 1.0;
                    if self.burst_gap <= 0.0 {
                        self.burst_left -= 1;
                        self.burst_gap = sr * (0.008 + 0.05 * self.rng.unit());
                        let a = 0.3 + 0.7 * self.rng.unit();
                        let pan = self.rng.unit();
                        for m in 0..NLINK {
                            if self.rng.unit() < 0.6 {
                                let v = a * (0.4 + 0.6 * self.rng.unit());
                                self.links[0][m].strike(v * (1.0 - pan));
                                self.links[1][m].strike(v * pan);
                            }
                        }
                    }
                }
                let mut o = [0.0f32; 2];
                for s in 0..2 {
                    let mut sum = 0.0;
                    for m in 0..NLINK {
                        sum += self.links[s][m].tick(0.0);
                    }
                    let (low, _) = self.lp[s].tick(sum, &self.lp_c);
                    o[s] = low * 0.25;
                }
                (o[0], o[1])
            }
            RUMBLE => {
                self.hum_ph += self.k.hum_f / sr;
                if self.hum_ph >= 1.0 {
                    self.hum_ph -= 1.0;
                }
                let sub = (std::f32::consts::TAU * self.hum_ph).sin() * 0.25;
                let mut o = [0.0f32; 2];
                for s in 0..2 {
                    let x = if s == 0 { n0 } else { n1 };
                    self.brown[s] = (self.brown[s] + 0.05 * x) * 0.997;
                    let (low, _) = self.lp[s].tick(self.brown[s] * 3.0, &self.lp_c);
                    o[s] = (low * self.k.g[0] + sub * (0.4 + 0.6 * self.k.g[0])) * 0.8;
                }
                (o[0], o[1])
            }
            _ => {
                let mut o = [0.0f32; 2];
                for s in 0..2 {
                    let x = if s == 0 { n0 } else { n1 };
                    for b in 0..4 {
                        let (_, bp) = self.bp[s][b].tick(x, &self.bp_c[b]);
                        o[s] += bp * self.k.g[b];
                    }
                }
                (o[0] * 0.7, o[1] * 0.7)
            }
        }
    }
}
