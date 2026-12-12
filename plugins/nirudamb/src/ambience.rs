//! Ambience layers (0.23): six synthesized environments as a channel
//! source. Iron Wind (wind singing through metal), Far Engine (a distant
//! machine hall's hum and motor), Tin Rain (rain on a tin roof), Shortwave
//! (a radio between stations with faint tones in it), Deep Earth (a deep
//! rumble with far cracks) and Cave Drip (water dripping in a cave that
//! answers).
//!
//! A layer is a source like the others: a key starts it, it swells in with
//! the channel's attack, stays as long as the key is held (or latched, or
//! held by RITUAL) and fades with the release. Its tuned parts (the metal's
//! modes, the hum, the tin's ring, the radio's tones, the sub, the drips
//! and the cave's resonance) take their pitch from the lowest held note,
//! so KEY and REGISTER, which work on the notes, move them; a new note
//! glides there over about a third of a second, so nothing clicks.
//!
//! Nothing loops: every layer is noise and events shaped by slow seeded
//! random walks (`Walk`, never periodic) and Poisson timed events, so it
//! never repeats while the same seed gives the same render. Random numbers
//! are drawn per sample or per control step counted from the start, so a
//! render is the same at any block size. Nothing allocates after `new`.
//!
//! Character and Motion per layer (the channel's knobs; scenes morph them,
//! RITUAL fades the channel):
//!
//! | Layer | Character | Motion |
//! | --- | --- | --- |
//! | Iron Wind | the wind's brightness and how much the metal sings | how gusty |
//! | Far Engine | the hum's overtones and the hall's brightness | how fast the load and the rotation wander |
//! | Tin Rain | how long and bright the tin rings | squalls: how much the rain comes and goes |
//! | Shortwave | the band's brightness and how present the tones are | how fast it fades and drifts |
//! | Deep Earth | weight and the cracks' edge | how fast it swells, how often it cracks |
//! | Cave Drip | the cave's size (how long it answers) | how often it drips |
// The layers walk small parallel arrays by index.
#![allow(clippy::needless_range_loop)]
use niruaudio::engines::drone::dsp::{sin01, soft, svf_coefs, Mode, Rng, Svf, Walk};

pub const IRON_WIND: usize = 0;
pub const FAR_ENGINE: usize = 1;
pub const TIN_RAIN: usize = 2;
pub const SHORTWAVE: usize = 3;
pub const DEEP_EARTH: usize = 4;
pub const CAVE_DRIP: usize = 5;

/// The layers' names (the source's voices).
pub const LAYERS: [&str; 6] = [
    "Iron Wind",
    "Far Engine",
    "Tin Rain",
    "Shortwave",
    "Deep Earth",
    "Cave Drip",
];

/// Samples between control updates.
const CTL: usize = 32;
const NMODE: usize = 8;
const NDROP: usize = 4;
/// Gain per layer: each about as loud (RMS) as the others before the
/// channel's trim (`channel::VOICE_TRIM`), set by measurement
/// (`tests_023_amb::layers_are_level_matched`).
const KIND_GAIN: [f32; 6] = [7.6, 0.274, 1.68, 2.14, 0.16, 3.2];

/// Inharmonic ratios of a long iron rod or a girder (Iron Wind).
const IRON_RATIOS: [f32; NMODE] = [1.0, 2.41, 3.93, 5.62, 7.97, 11.13, 14.6, 18.9];
/// The ring of a thin corrugated sheet (Tin Rain), above its base.
const TIN_RATIOS: [f32; NMODE] = [1.0, 1.37, 1.86, 2.29, 2.94, 3.61, 4.47, 5.38];
/// The cave's resonance, around the note (Cave Drip).
const CAVE_RATIOS: [f32; NMODE] = [0.5, 1.0, 1.5, 2.0, 2.0, 3.0, 4.0, 1.0];
/// The radio's faint tones, semitones above the note: octaves, a fifth
/// and a twelfth, so they sit in any key the note is in.
const TONE_STEPS: [f32; 6] = [12.0, 24.0, 19.0, 12.0, 31.0, 24.0];

#[derive(Clone, Copy, Default)]
struct Drip {
    ph: f32,
    f: f32,
    fk: f32,
    amp: f32,
    ak: f32,
    pan: f32,
}

pub struct Ambience {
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
    amp_now: f32,
    amp_step: f32,
    chr: f32,
    mot: f32,
    svf: [[Svf; 2]; 2],
    svf_c: [[f32; 4]; 2],
    out_lp: [Svf; 2],
    out_c: [f32; 4],
    modes: [[Mode; NMODE]; 2],
    /// What the modes were last tuned for (f0, character, kind).
    tuned: (f32, f32, usize),
    /// Oscillator phases (0..1) and their per-sample steps.
    ph: [f32; 6],
    inc: [f32; 6],
    /// Gains glided per sample to their control-step targets.
    g: [f32; 8],
    gd: [f32; 8],
    brown: [f32; 2],
    /// Time to the next event (samples for Tin Rain, seconds otherwise).
    next_event: f32,
    /// Drops per second (Tin Rain).
    rate: f32,
    drips: [Drip; NDROP],
    /// A transient's level and its fall per sample (a drop's tick, a
    /// crack).
    burst: f32,
    burst_k: f32,
    burst_pan: f32,
    /// Shortwave's tones: time left of the tone or the gap, whether a tone
    /// sounds, which, and its envelope.
    tone_left: f32,
    tone_on: bool,
    tone_step: usize,
    tone_env: f32,
}

impl Ambience {
    pub fn new(sr: f32) -> Self {
        let mut rng = Rng::new(0xa3b1);
        let walks = std::array::from_fn(|_| Walk::new(&mut rng));
        Ambience {
            sr,
            kind: IRON_WIND,
            rng,
            noise: [Rng::new(31), Rng::new(57)],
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
            amp_now: 0.0,
            amp_step: 0.0,
            chr: 0.5,
            mot: 0.3,
            svf: [[Svf::default(); 2]; 2],
            svf_c: [[0.0; 4]; 2],
            out_lp: [Svf::default(); 2],
            out_c: svf_coefs(sr, 8000.0, 1.0),
            modes: [[Mode::default(); NMODE]; 2],
            tuned: (0.0, -1.0, usize::MAX),
            ph: [0.0; 6],
            inc: [0.0; 6],
            g: [0.0; 8],
            gd: [0.0; 8],
            brown: [0.0; 2],
            next_event: 0.0,
            rate: 30.0,
            drips: [Drip::default(); NDROP],
            burst: 0.0,
            burst_k: 0.0,
            burst_pan: 0.5,
            tone_left: 1.0,
            tone_on: false,
            tone_step: 0,
            tone_env: 0.0,
        }
    }

    /// Back to silence with the seed's life from the top. Allocates
    /// nothing.
    pub fn reset(&mut self, seed: u32) {
        self.rng = Rng::new(0xa3b1 ^ seed.wrapping_mul(0x9e37_79b9));
        let mut r = Rng::new(seed.wrapping_add(41));
        for w in self.walks.iter_mut() {
            *w = Walk::new(&mut r);
        }
        self.noise = [
            Rng::new(seed.wrapping_mul(7) + 31),
            Rng::new(seed.wrapping_mul(11) + 57),
        ];
        self.nheld = 0;
        self.gate = false;
        self.env = 0.0;
        self.ctl_left = 0;
        self.amp_now = 0.0;
        self.clear_state();
        self.next_event = 0.0;
        self.tone_left = 1.0;
        self.tone_on = false;
        self.tone_env = 0.0;
    }

    fn clear_state(&mut self) {
        for s in self.svf.iter_mut().flatten() {
            s.reset();
        }
        for s in self.out_lp.iter_mut() {
            s.reset();
        }
        for m in self.modes.iter_mut().flatten() {
            m.reset();
        }
        self.tuned = (0.0, -1.0, usize::MAX);
        self.ph = [0.0; 6];
        self.g = [0.0; 8];
        self.gd = [0.0; 8];
        self.brown = [0.0; 2];
        self.drips = [Drip::default(); NDROP];
        self.burst = 0.0;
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
                self.next_event = 0.0;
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

    /// The pitch the tuned parts follow now (Hz), for tests and displays.
    pub fn pitch(&self) -> f32 {
        self.f0
    }

    /// Settings: layer, character (0..1), motion (0..1), attack and
    /// release (s).
    pub fn set(&mut self, kind: usize, chr: f32, mot: f32, attack: f32, release: f32) {
        let kind = kind.min(CAVE_DRIP);
        if kind != self.kind {
            self.kind = kind;
            self.clear_state();
        }
        self.chr = chr.clamp(0.0, 1.0);
        self.mot = mot.clamp(0.0, 1.0);
        let per = |s: f32| 1.0 / (s.max(0.005) * self.sr / CTL as f32);
        self.att = per(attack);
        self.rel = per(release);
    }

    /// Tune the modes when the note or the character moved enough.
    fn tune_modes(&mut self) {
        let (f, c, k) = self.tuned;
        if k == self.kind && (self.f0 / f - 1.0).abs() < 0.002 && (self.chr - c).abs() < 0.01 {
            return;
        }
        self.tuned = (self.f0, self.chr, self.kind);
        let sr = self.sr;
        let top = 0.42 * sr;
        let ch = self.chr;
        for s in 0..2 {
            let spread = 1.0 + 0.004 * s as f32;
            for i in 0..NMODE {
                let (f, t60) = match self.kind {
                    IRON_WIND => {
                        let base = (self.f0 * 2.0).clamp(60.0, 900.0);
                        (base * IRON_RATIOS[i] * spread, 1.2 + 3.5 * ch)
                    }
                    TIN_RAIN => {
                        let base = (self.f0 * 4.0).clamp(220.0, 1400.0);
                        (
                            base * TIN_RATIOS[i] * (1.0 + 0.011 * s as f32),
                            0.04 + 0.3 * ch - 0.012 * i as f32,
                        )
                    }
                    CAVE_DRIP => (
                        (self.f0 * CAVE_RATIOS[i] * (1.0 + 0.003 * i as f32)).clamp(30.0, 1600.0)
                            * spread,
                        1.0 + 4.5 * ch,
                    ),
                    _ => (100.0, 0.5),
                };
                self.modes[s][i].tune(sr, f.min(top), t60.max(0.02));
            }
        }
    }

    fn control(&mut self) {
        let dt = CTL as f32 / self.sr;
        let m = self.mot;
        let c = self.chr;
        let sr = self.sr;
        // Envelope: a linear rise and an exponential fall.
        if self.gate {
            self.env = (self.env + self.att).min(1.0);
        } else {
            self.env *= 1.0 - (6.9 * self.rel).min(1.0);
        }
        // A new note glides (about a third of a second), so the tuned
        // parts never jump.
        self.f0 += (self.f0_target - self.f0) * (dt * 3.0).min(1.0);
        let period = 16.0 - 12.0 * m;
        let mut w = [0.0f32; 8];
        for (i, walk) in self.walks.iter_mut().enumerate() {
            w[i] = walk.step(&mut self.rng, dt, period * (0.55 + 0.15 * i as f32));
        }
        let f0 = self.f0;
        let mut gt = [0.0f32; 8];
        match self.kind {
            IRON_WIND => {
                let base = 150.0 * (1.0 + 4.0 * c * c);
                self.svf_c[0] = svf_coefs(sr, base * (0.7 + 1.4 * w[0]), 1.1 - 0.4 * w[1]);
                self.svf_c[1] = svf_coefs(sr, base * (2.2 + 2.0 * w[2]), 1.0 - 0.3 * w[3]);
                // Gusts: more motion, deeper and sharper.
                let gust = 0.2 + 0.8 * w[4].powf(1.0 + 2.0 * m);
                gt[0] = gust * (0.6 + 0.4 * w[5]);
                gt[1] = gust * (0.3 + 0.4 * w[6]);
                // How hard the wind drives the metal.
                gt[2] = gust * (0.1 + 0.9 * c) * (0.3 + 0.7 * w[7]);
                gt[3] = w[3];
                self.out_c = svf_coefs(sr, 2500.0 + 7000.0 * c, 0.9);
                self.tune_modes();
            }
            FAR_ENGINE => {
                let load = w[0];
                let f = f0.clamp(28.0, 220.0) * (1.0 - 0.012 * load);
                self.inc[0] = f / sr;
                // A second machine a little off: a slow beat.
                self.inc[1] = (f + 0.25 + 1.2 * w[1]) / sr;
                self.inc[2] = 2.0 * f / sr;
                self.inc[3] = 3.0 * f / sr;
                // The rotation that throbs the motor's noise.
                self.inc[4] = (1.5 + 6.0 * m * (0.5 + w[2])) / sr;
                gt[0] = 0.45 + 0.35 * load;
                gt[1] = 0.3;
                gt[2] = 0.3 * c;
                gt[3] = 0.18 * c * c;
                gt[4] = 0.5 + 0.5 * w[3];
                gt[5] = 0.25 + 0.5 * m;
                self.svf_c[0] = svf_coefs(sr, 80.0 + 90.0 * w[4], 0.8);
                self.out_c = svf_coefs(sr, 280.0 + 2200.0 * c * c * (0.7 + 0.6 * w[5]), 0.9);
            }
            TIN_RAIN => {
                let inten = (0.3 + 0.7 * w[0]) * (1.0 - 0.7 * m + 0.7 * m * w[1] * w[1]);
                self.rate = 20.0 + 170.0 * inten;
                self.svf_c[0] = svf_coefs(sr, 2600.0 + 3400.0 * c, 0.9);
                self.svf_c[1] = svf_coefs(sr, 350.0 + 250.0 * w[2], 0.8);
                gt[0] = 0.25 * inten;
                gt[1] = 0.6 * inten;
                gt[2] = 0.6 + 0.4 * c;
                self.out_c = svf_coefs(sr, 3500.0 + 8000.0 * c, 0.9);
                self.tune_modes();
            }
            SHORTWAVE => {
                self.svf_c[0] = svf_coefs(sr, (450.0 + 1800.0 * w[0]) * (0.6 + 0.8 * c), 0.8);
                // Fading: the station comes and goes.
                let fade = 0.12 + 0.88 * w[1] * w[1];
                gt[0] = fade;
                self.inc[2] = (3.0 + 9.0 * w[2]) / sr;
                // A heterodyne whistle drifting in now and then.
                self.inc[1] = (300.0 + 2400.0 * w[3]) / sr;
                gt[1] = 0.05 * ((w[4] - 0.55).max(0.0) * 2.2);
                // The tones: a slow, uneven sequence on the note.
                self.tone_left -= dt;
                if self.tone_left <= 0.0 {
                    self.tone_on = !self.tone_on;
                    let pace = 0.5 + 1.5 * m;
                    if self.tone_on {
                        self.tone_step =
                            (self.rng.unit() * TONE_STEPS.len() as f32) as usize % TONE_STEPS.len();
                        self.tone_left = (0.3 + 2.0 * self.rng.unit()) / pace;
                    } else {
                        self.tone_left = (0.5 + 4.0 * self.rng.unit()) / pace;
                    }
                }
                let target = if self.tone_on { 1.0 } else { 0.0 };
                self.tone_env += (target - self.tone_env) * (dt / 0.04).min(1.0);
                let drift = (w[5] - 0.5) * 0.012 * (0.3 + m);
                let tf = f0 * ((TONE_STEPS[self.tone_step]) / 12.0).exp2() * (1.0 + drift);
                self.inc[0] = tf.min(3500.0) / sr;
                gt[2] = self.tone_env * (0.02 + 0.08 * c) * (0.5 + 0.5 * fade);
                self.out_c = svf_coefs(sr, 2200.0 + 2800.0 * c, 1.2);
            }
            DEEP_EARTH => {
                self.svf_c[0] = svf_coefs(sr, 24.0 + 70.0 * c * (0.6 + 0.8 * w[1]), 0.7);
                gt[0] = 0.2 + 0.8 * w[0].powf(1.5);
                self.inc[0] = (f0 * 0.5).clamp(18.0, 70.0) / sr;
                gt[1] = 0.25 * (0.4 + 0.6 * w[2]);
                // A far crack now and then.
                self.next_event -= dt;
                if self.next_event <= 0.0 {
                    self.next_event = 3.0 + self.rng.exp_time(20.0 - 14.0 * m);
                    self.burst = 0.5 + 0.5 * self.rng.unit();
                    let len = 0.3 + 0.9 * self.rng.unit();
                    self.burst_k = 10f32.powf(-3.0 / (len * sr));
                    self.burst_pan = self.rng.unit();
                }
                self.svf_c[1] = svf_coefs(sr, 140.0 + 520.0 * c, 0.9);
                gt[2] = 0.5 + 0.4 * c;
                self.out_c = svf_coefs(sr, 900.0, 0.9);
            }
            _ => {
                // Cave Drip.
                self.tune_modes();
                self.next_event -= dt;
                if self.next_event <= 0.0 {
                    let double = self.rng.unit() < 0.15;
                    self.next_event = if double {
                        0.08 + 0.1 * self.rng.unit()
                    } else {
                        0.1 + self.rng.exp_time(2.6 - 2.1 * m)
                    };
                    self.drip();
                }
                self.svf_c[0] = svf_coefs(sr, 140.0 + 120.0 * w[1], 0.8);
                gt[0] = 0.06 + 0.08 * w[0];
                gt[1] = 0.5 + 0.4 * c;
                self.out_c = svf_coefs(sr, 6000.0, 0.9);
            }
        }
        for i in 0..8 {
            self.gd[i] = (gt[i] - self.g[i]) / CTL as f32;
        }
        self.amp_step = (self.env * self.vel.sqrt() - self.amp_now) / CTL as f32;
    }

    /// A drop falls (Cave Drip): a pitched plink near the note's octaves,
    /// and the cave answers.
    fn drip(&mut self) {
        let Some(d) = self.drips.iter_mut().min_by(|a, b| a.amp.total_cmp(&b.amp)) else {
            return;
        };
        let mut f = self.f0.max(20.0);
        while f < 700.0 {
            f *= 2.0;
        }
        while f > 2800.0 {
            f *= 0.5;
        }
        let r = &mut self.rng;
        f *= 1.0 + 0.04 * r.bi();
        let sr = self.sr;
        d.ph = 0.0;
        d.f = f.min(0.4 * sr);
        d.amp = 0.3 + 0.7 * r.unit();
        let len = 0.05 + 0.1 * r.unit();
        d.ak = 10f32.powf(-3.0 / (len * sr));
        // A water drop's plink rises, by a third to four fifths over its
        // ring.
        d.fk = ((1.3 + 0.5 * r.unit()).ln() / (len * sr)).exp();
        d.pan = r.unit();
        let a = d.amp * (0.3 + 0.7 * self.chr);
        let pan = d.pan;
        for i in 0..NMODE {
            let x = a * (0.25 + 0.75 * self.rng.unit()) * if i % 2 == 0 { 0.6 } else { 0.35 };
            self.modes[0][i].strike(x * (1.2 - pan));
            self.modes[1][i].strike(x * (0.2 + pan));
        }
    }

    /// Add the layer into `l` and `r` at `gain`.
    pub fn render(&mut self, gain: f32, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut i = 0;
        let kg = KIND_GAIN[self.kind];
        while i < n {
            if self.ctl_left == 0 {
                self.control();
                self.ctl_left = CTL;
            }
            let seg = self.ctl_left.min(n - i);
            for s in 0..seg {
                self.amp_now += self.amp_step;
                for k in 0..8 {
                    self.g[k] += self.gd[k];
                }
                let (a, b) = self.tick();
                let (a, b) = (self.out_lp[0].tick(a, &self.out_c).0, {
                    self.out_lp[1].tick(b, &self.out_c).0
                });
                l[i + s] += soft(a * kg) * self.amp_now * gain;
                r[i + s] += soft(b * kg) * self.amp_now * gain;
            }
            self.ctl_left -= seg;
            i += seg;
        }
    }

    #[inline]
    fn advance(&mut self, k: usize) -> f32 {
        self.ph[k] += self.inc[k];
        if self.ph[k] >= 1.0 {
            self.ph[k] -= 1.0;
        }
        sin01(self.ph[k])
    }

    #[inline]
    fn tick(&mut self) -> (f32, f32) {
        let n = [self.noise[0].bi(), self.noise[1].bi()];
        let g = self.g;
        let mut o = [0.0f32; 2];
        match self.kind {
            IRON_WIND => {
                let pan = [1.3 - 0.6 * g[3], 0.7 + 0.6 * g[3]];
                for s in 0..2 {
                    let x = n[s];
                    let (_, b0) = self.svf[s][0].tick(x, &self.svf_c[0]);
                    let (_, b1) = self.svf[s][1].tick(x, &self.svf_c[1]);
                    let wind = b0 * g[0] + b1 * g[1];
                    let ex = (wind * 0.5 + x * 0.05) * g[2];
                    let mut metal = 0.0;
                    for i in 0..NMODE {
                        metal += self.modes[s][i].tick(ex) * (1.0 - 0.1 * i as f32);
                    }
                    o[s] = wind * 0.7 * pan[s] + metal * 0.08;
                }
            }
            FAR_ENGINE => {
                let h0 = self.advance(0);
                let h1 = self.advance(1);
                let h2 = self.advance(2);
                let h3 = self.advance(3);
                let rot = self.advance(4);
                let over = h2 * g[2] + h3 * g[3];
                let hum = [
                    h0 * g[0] + h1 * g[1] * 0.6 + over,
                    h1 * g[1] + h0 * g[0] * 0.6 + over,
                ];
                let am = 1.0 - g[5] * (0.5 + 0.5 * rot);
                for s in 0..2 {
                    self.brown[s] = (self.brown[s] + 0.04 * n[s]) * 0.996;
                    let (motor, _) = self.svf[s][0].tick(self.brown[s] * 3.0, &self.svf_c[0]);
                    o[s] = soft(hum[s] * 0.6 + motor * g[4] * am * 1.5);
                }
            }
            TIN_RAIN => {
                self.next_event -= 1.0;
                if self.next_event <= 0.0 {
                    let sr = self.sr;
                    let r = &mut self.rng;
                    self.next_event = r.exp_time(sr / self.rate.max(1.0)).max(1.0);
                    let u = r.unit();
                    let amp = 0.15 + 0.85 * u * u;
                    let pan = r.unit();
                    for i in 0..NMODE {
                        if self.rng.unit() < 0.4 {
                            let a = amp * (0.4 + 0.6 * self.rng.unit()) * 0.5;
                            self.modes[0][i].strike(a * (1.2 - pan));
                            self.modes[1][i].strike(a * (0.2 + pan));
                        }
                    }
                    self.burst = amp;
                    self.burst_pan = pan;
                    self.burst_k = 0.6;
                }
                let tick = self.burst;
                self.burst *= self.burst_k;
                for s in 0..2 {
                    let x = n[s];
                    let (_, hiss) = self.svf[s][0].tick(x, &self.svf_c[0]);
                    let (roar, _) = self.svf[s][1].tick(x, &self.svf_c[1]);
                    let mut tin = 0.0;
                    for i in 0..NMODE {
                        tin += self.modes[s][i].tick(0.0);
                    }
                    let side = if s == 0 {
                        1.0 - self.burst_pan
                    } else {
                        self.burst_pan
                    };
                    o[s] = tin * g[2] * 0.6 + hiss * g[0] + roar * g[1] + x * tick * side * 0.2;
                }
            }
            SHORTWAVE => {
                let tone = self.advance(0) * g[2];
                let whistle = self.advance(1) * g[1];
                let flutter = 1.0 - 0.3 * (0.5 + 0.5 * self.advance(2));
                for s in 0..2 {
                    let x = n[s];
                    let (_, band) = self.svf[s][0].tick(x, &self.svf_c[0]);
                    // A crackle of static when the noise peaks.
                    let pop = if x > 0.9996 { 0.5 } else { 0.0 };
                    o[s] = band * g[0] * flutter * 0.9 + whistle + tone + pop;
                }
            }
            DEEP_EARTH => {
                let sub = self.advance(0) * g[1];
                let crack = self.burst;
                self.burst *= self.burst_k;
                for s in 0..2 {
                    let x = n[s];
                    self.brown[s] = (self.brown[s] + 0.05 * x) * 0.998;
                    let (rum, _) = self.svf[s][0].tick(self.brown[s] * 4.0, &self.svf_c[0]);
                    let side = if s == 0 {
                        1.2 - self.burst_pan
                    } else {
                        0.2 + self.burst_pan
                    };
                    let (cr, _) = self.svf[s][1].tick(x * crack * side, &self.svf_c[1]);
                    o[s] = rum * g[0] + sub + cr * g[2] * 2.0;
                }
            }
            _ => {
                // Cave Drip.
                let mut d = [0.0f32; 2];
                for k in 0..NDROP {
                    let dr = &mut self.drips[k];
                    if dr.amp < 1e-4 {
                        continue;
                    }
                    dr.ph += dr.f / self.sr;
                    if dr.ph >= 1.0 {
                        dr.ph -= 1.0;
                    }
                    dr.f = (dr.f * dr.fk).min(0.4 * self.sr);
                    let y = sin01(dr.ph) * dr.amp;
                    dr.amp *= dr.ak;
                    d[0] += y * (1.0 - dr.pan);
                    d[1] += y * dr.pan;
                }
                for s in 0..2 {
                    self.brown[s] = (self.brown[s] + 0.03 * n[s]) * 0.997;
                    let (air, _) = self.svf[s][0].tick(self.brown[s], &self.svf_c[0]);
                    let mut cave = 0.0;
                    for i in 0..NMODE {
                        cave += self.modes[s][i].tick(0.0);
                    }
                    o[s] = d[s] * 0.35 + cave * g[1] * 0.5 + air * g[0];
                }
            }
        }
        (o[0], o[1])
    }
}

/// The F1 sheet's lines on the layers.
pub(crate) fn help_lines(l: &mut Vec<String>) {
    l.push("#AMBIENCE (A SOURCE IN THE SOUND LIST)".into());
    l.push("Iron Wind, Far Engine, Tin Rain, Shortwave,".into());
    l.push("  Deep Earth, Cave Drip: endless, never the same".into());
    l.push("Char and Motion shape each; the note tunes it".into());
}
