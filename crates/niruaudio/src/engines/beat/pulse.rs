//! PULSE: NIRUDAMB's rhythm channel. Eight dark voices for ritual,
//! industrial and noir music, each with four variants, built as recipes on
//! NIRUBEAT's drum building blocks (`inst::Inst`).
//!
//! A voice holds `POLY` hits (a new hit lets the last ring on, or cuts it
//! short for drums with one skin) and plays a user sample instead when the
//! hit asks for it. Everything is allocated in `new`.
use super::inst::{k60, kglide, soft, Events, FMode, Inst, POLY, TICK};
use crate::dsp::Noise;
use std::f32::consts::TAU;

pub const PULSE_VOICES: usize = 8;
pub const PULSE_NAMES: [&str; PULSE_VOICES] = [
    "Frame Drum",
    "Ritual Drum",
    "Taiko",
    "Bones",
    "Chains",
    "Heartbeat",
    "Clank",
    "Thunder",
];
pub const PULSE_VARIANTS: usize = 4;
pub const PULSE_VARIANT_NAMES: [[&str; PULSE_VARIANTS]; PULSE_VOICES] = [
    ["Skin", "Jingles", "Muted", "Bodhran"],
    ["Deep", "Hide", "Struck", "Ceremony"],
    ["Odaiko", "Shime", "Floor", "Far Hill"],
    ["Bones", "Sticks", "Rattle", "Skull"],
    ["Chain", "Heavy", "Drag", "Shackle"],
    ["Pulse", "Slow", "Muffled", "Single"],
    ["Anvil", "Pipe", "Girder", "Press"],
    ["Distant", "Roll", "Crack", "Storm"],
];

pub const FRAME: usize = 0;
pub const RITUAL: usize = 1;
pub const TAIKO: usize = 2;
pub const BONES: usize = 3;
pub const CHAINS: usize = 4;
pub const HEART: usize = 5;
pub const CLANK: usize = 6;
pub const THUNDER: usize = 7;

/// Output trims by voice and variant, measured so every variant peaks
/// near -6 dBFS at full velocity, tune 0, decay and tone natural
/// (`tests::levels_are_matched` prints them).
const TRIM: [[f32; PULSE_VARIANTS]; PULSE_VOICES] = [
    [0.336, 0.342, 0.438, 0.404],
    [0.301, 0.299, 0.383, 0.245],
    [0.374, 0.314, 0.263, 0.513],
    [0.480, 0.402, 0.470, 0.400],
    [0.395, 0.355, 0.455, 0.623],
    [0.560, 0.570, 0.562, 0.411],
    [0.369, 0.451, 0.554, 0.283],
    [1.292, 3.489, 0.677, 0.505],
];

/// One hit of a PULSE voice.
#[derive(Clone, Copy, Debug, Default)]
pub struct PulseHit {
    pub voice: usize,
    pub variant: usize,
    /// Semitones.
    pub tune: f32,
    /// 0..100, 50 the natural decay (a quarter to four times).
    pub decay: f32,
    /// 0..1, 0.5 natural: darker to brighter and harder.
    pub tone: f32,
    /// 0..1 (after the velocity sensitivity).
    pub velocity: f32,
    pub seed: u32,
    /// Play the voice's sample instead of the synthesis.
    pub sample: bool,
}

/// The decay knob as a factor on each voice's natural decay (1/4 to 4).
pub fn decay_scale(d: f32) -> f32 {
    2f32.powf((d - 50.0) / 25.0)
}

/// Voices that let a new hit ring over the last (big drums, metal,
/// thunder); the others cut it short like one skin.
fn rings_on(voice: usize) -> bool {
    matches!(voice, RITUAL | TAIKO | CHAINS | CLANK | THUNDER)
}

/// One PULSE voice: `POLY` hits.
pub struct PulseVoice {
    insts: [Inst; POLY],
    rng: Noise,
    sr: f32,
    voice: usize,
}

impl PulseVoice {
    pub fn new(sr: f32, seed: u32) -> Self {
        PulseVoice {
            insts: std::array::from_fn(|i| Inst::new(sr, seed.wrapping_add(i as u32 * 7919) | 1)),
            rng: Noise::new(seed ^ 0x5eed_0001 | 1),
            sr,
            voice: 0,
        }
    }

    /// Start a hit (allocation-free). `sample_rate_ratio` is the sample's
    /// rate over the host's (for sample hits).
    pub fn trigger(&mut self, h: &PulseHit, sample_rate_ratio: f64) {
        self.start(h, sample_rate_ratio);
    }

    /// `trigger`, giving the slot the hit took.
    fn start(&mut self, h: &PulseHit, sample_rate_ratio: f64) -> usize {
        self.voice = h.voice % PULSE_VOICES;
        if !rings_on(self.voice) {
            let ms = if self.voice == HEART { 25.0 } else { 30.0 };
            for i in self.insts.iter_mut() {
                i.choke(ms);
            }
        }
        let slot = (0..POLY)
            .find(|&i| !self.insts[i].active)
            .unwrap_or_else(|| {
                (0..POLY)
                    .min_by(|&a, &b| {
                        self.insts[a]
                            .loudness()
                            .total_cmp(&self.insts[b].loudness())
                    })
                    .unwrap_or(0)
            });
        let seed = (0.5 + 0.5 * self.rng.next()).to_bits() ^ h.seed;
        recipe(&mut self.insts[slot], h, seed, sample_rate_ratio, self.sr);
        slot
    }

    /// Start a hit that plays only `lo..hi` of the voice's sample (a
    /// round robin layer); `lo == hi`: the whole sample, as `trigger`.
    pub fn trigger_range(&mut self, h: &PulseHit, sample_rate_ratio: f64, lo: usize, hi: usize) {
        let slot = self.start(h, sample_rate_ratio);
        if h.sample && hi > lo {
            self.insts[slot].smp_lo = lo;
            self.insts[slot].smp_hi = hi;
        }
    }

    /// Fade every hit out over `ms` (a choke group).
    pub fn choke(&mut self, ms: f32) {
        for i in self.insts.iter_mut() {
            i.choke(ms);
        }
    }

    /// Add the voice's hits to `out` (mono). `sample` is the voice's
    /// sample, played by hits that asked for it.
    pub fn render(&mut self, out: &mut [f32], sample: &[f32]) {
        for i in self.insts.iter_mut() {
            i.render(out, sample);
        }
    }

    pub fn active(&self) -> bool {
        self.insts.iter().any(|i| i.active)
    }

    /// Silence at once.
    pub fn reset(&mut self) {
        for i in self.insts.iter_mut() {
            i.active = false;
        }
    }
}

/// Tune `inst` for hit `h` (the PULSE recipes).
fn recipe(i: &mut Inst, h: &PulseHit, seed: u32, ratio: f64, sr: f32) {
    *i = Inst::new(sr, seed | 1);
    i.active = true;
    let vel = h.velocity.clamp(0.0, 1.0);
    i.gain = vel.powf(1.3);
    let tr = 2f32.powf(h.tune.clamp(-36.0, 36.0) / 12.0);
    let dk = decay_scale(h.decay.clamp(0.0, 100.0));
    let s = h.tone.clamp(0.0, 1.0);
    let hard = vel;
    let v = h.voice % PULSE_VOICES;
    let k = h.variant % PULSE_VARIANTS;
    i.trim = TRIM[v][k];
    i.life_min = (0.03 * sr) as u32;
    if h.sample {
        i.smp = true;
        i.pos = 0.0;
        i.rate = tr as f64 * ratio;
        i.smp_k = if h.decay >= 50.0 {
            1.0
        } else {
            k60(0.02 * 2f32.powf(h.decay / 8.0), sr)
        };
        i.trim = 1.0;
        return;
    }
    let ms = |x: f32| x * 0.001;
    // Tone: the click and the brightness of the noise around natural.
    let bright = 0.5 + s;
    match (v, k) {
        // ------------------------------------------------ Frame drum
        (FRAME, 0) => {
            // Skin: a hand on a wide frame, a low warm thump and its modes.
            let f0 = 92.0 * tr;
            i.set_body(f0, 1.25, ms(25.0), 0.45 * dk, 1.0);
            let r = [1.59, 2.14, 2.65, 3.16];
            let g = [0.3, 0.2, 0.12, 0.08];
            let t = [0.35, 0.25, 0.2, 0.15];
            for n in 0..4 {
                i.add_mode(f0 * r[n], g[n], t[n] * dk, 0.0);
            }
            i.set_click(0.45 * bright, ms(10.0), FMode::Band, 1800.0 * bright, 0.8);
        }
        (FRAME, 1) => {
            // Jingles: the skin and a ring of small metal discs.
            let f0 = 110.0 * tr;
            i.set_body(f0, 1.2, ms(20.0), 0.35 * dk, 0.9);
            i.events = Events::Chain;
            i.noise_f.set(sr, FMode::High, 5000.0 * tr, 0.7);
            i.ev_rate = (220.0 + 300.0 * s) / sr;
            i.ev_rate_k = k60(0.35 * dk, sr);
            i.ev_lo = 3800.0 * tr;
            i.ev_hi = 9000.0 * tr;
            i.ev_t60 = 0.05;
            i.grain_lvl = 0.25;
            i.grain_k = k60(ms(3.0), sr);
            i.set_click(0.35 * bright, ms(6.0), FMode::Band, 2500.0, 0.8);
            i.life_min = (0.15 * sr) as u32;
        }
        (FRAME, 2) => {
            // Muted: the other hand on the skin, a dull low thud.
            let f0 = 96.0 * tr;
            i.set_body(f0, 1.3, ms(20.0), 0.2 * dk, 1.0);
            i.set_noise(0.25, 2.0, 0.06 * dk, FMode::Low, 400.0, 0.7);
            i.set_click(0.4 * bright, ms(6.0), FMode::Low, 500.0 * bright, 0.7);
            i.post_f.set(sr, FMode::Low, 900.0 * bright, 0.6);
        }
        _ if v == FRAME => {
            // Bodhran: a stick from both ends, a deep goatskin.
            let f0 = 78.0 * tr;
            i.set_body(f0, 1.6, ms(30.0), 0.5 * dk, 1.0);
            i.b2 = 0.3;
            i.b2_ratio = 1.52;
            i.b2_k = k60(0.25 * dk, sr);
            i.set_noise(0.15, 0.0, 0.12 * dk, FMode::Band, 700.0 * tr, 0.9);
            i.set_click(0.55 * bright, ms(8.0), FMode::Band, 1400.0 * bright, 0.9);
        }
        // ------------------------------------------------ Ritual drum
        (RITUAL, 0) => {
            // Deep: a huge drum, a long low swell of air.
            let f0 = 52.0 * tr;
            i.set_body(f0, 1.4, ms(80.0), 1.8 * dk, 1.0);
            i.sat = 0.25;
            let r = [1.59, 2.14, 2.3, 2.65];
            let g = [0.3, 0.2, 0.15, 0.1];
            let t = [1.0, 0.8, 0.6, 0.5];
            for n in 0..4 {
                i.add_mode(f0 * r[n], g[n], t[n] * dk, 0.0);
            }
            i.set_click(0.4 * bright, ms(30.0), FMode::Low, 400.0 + 1500.0 * s, 0.7);
            i.set_room(0.08, 0.02, 1.6 * dk, FMode::Low, 300.0, 0.7, None);
        }
        (RITUAL, 1) => {
            // Hide: a skin stretched over a hollow log, a woody bark.
            let f0 = 70.0 * tr;
            i.set_body(f0, 1.3, ms(50.0), 1.0 * dk, 1.0);
            let r = [1.34, 1.98, 2.52, 3.1, 3.7];
            let g = [0.35, 0.25, 0.18, 0.12, 0.08];
            let t = [0.6, 0.5, 0.4, 0.3, 0.25];
            for n in 0..5 {
                i.add_mode(f0 * r[n], g[n], t[n] * dk, 0.0);
            }
            i.set_click(0.5 * bright, ms(18.0), FMode::Band, 900.0 * bright, 0.9);
        }
        (RITUAL, 2) => {
            // Struck: a heavy beater on a slack hide, a hard slap, a rattle
            // of the lacing and a short dry ring.
            let f0 = 64.0 * tr;
            i.set_body(f0, 2.8, ms(18.0), 0.5 * dk, 1.0);
            i.sat = 0.75;
            i.add_mode(f0 * 2.27, 0.18, 0.25 * dk, 0.0);
            i.set_noise(0.55 * bright, 0.0, 0.35 * dk, FMode::Band, 1300.0, 0.8);
            i.buzz = 0.6;
            i.set_click(0.9 * bright, ms(9.0), FMode::Band, 2600.0 * bright, 0.8);
        }
        _ if v == RITUAL => {
            // Ceremony: several drums struck a few ms apart, one huge hit.
            let f0 = 58.0 * tr;
            i.set_body(f0, 1.4, ms(70.0), 1.5 * dk, 1.0);
            i.sat = 0.3;
            let r = [1.02, 1.07, 1.55, 1.6, 2.2, 2.31];
            let g = [0.3, 0.3, 0.2, 0.2, 0.12, 0.1];
            let t = [1.2, 1.1, 0.8, 0.7, 0.5, 0.5];
            for n in 0..6 {
                i.add_mode(f0 * r[n], g[n], t[n] * dk, 0.0);
            }
            i.add_strike(14.0, 0.8, 0, 2);
            i.add_strike(29.0, 0.7, 2, 4);
            i.add_strike(41.0, 0.6, 4, 6);
            i.set_click(0.4 * bright, ms(25.0), FMode::Low, 700.0 + 1500.0 * s, 0.7);
            i.set_room(0.1, 0.03, 2.0 * dk, FMode::Low, 400.0, 0.7, None);
            i.life_min = (0.1 * sr) as u32;
        }
        // ------------------------------------------------ Taiko
        (TAIKO, 0) => {
            // Odaiko: the great drum, struck from the chest.
            let f0 = 44.0 * tr;
            i.set_body(f0, 2.0, ms(110.0), 2.4 * dk, 1.0);
            i.sat = 0.55;
            i.add_mode(f0 * 1.51, 0.25, 1.2 * dk, 0.0);
            i.add_mode(f0 * 2.3, 0.15, 0.8 * dk, 0.0);
            i.set_noise(0.4 * bright, 8.0, 1.4 * dk, FMode::Low, 200.0, 0.7);
            i.set_click(0.5 * bright, ms(15.0), FMode::Low, 700.0 * bright, 0.7);
        }
        (TAIKO, 1) => {
            // Shime: the small tight drum, a high crack.
            let f0 = 240.0 * tr;
            i.set_body(f0, 1.15, ms(8.0), 0.16 * dk, 0.9);
            i.add_mode(f0 * 1.59, 0.35, 0.12 * dk, 0.0);
            i.add_mode(f0 * 2.14, 0.2, 0.08 * dk, 0.0);
            i.set_click(0.7 * bright, ms(5.0), FMode::High, 2500.0 * bright, 0.7);
        }
        (TAIKO, 2) => {
            // Floor: a mid drum on a stand, round and full.
            let f0 = 82.0 * tr;
            i.set_body(f0, 1.5, ms(45.0), 0.9 * dk, 1.0);
            i.sat = 0.3;
            let r = [1.5, 1.74, 2.0, 2.25];
            let g = [0.4, 0.2, 0.25, 0.12];
            let t = [0.7, 0.5, 0.5, 0.35];
            for n in 0..4 {
                i.add_mode(f0 * r[n], g[n], t[n] * dk, 0.0);
            }
            i.set_click(0.5 * bright, ms(12.0), FMode::Low, 1100.0 * bright, 0.7);
        }
        _ if v == TAIKO => {
            // Far Hill: an odaiko across a valley, soft and wide.
            let f0 = 46.0 * tr;
            i.set_body(f0, 1.3, ms(140.0), 2.0 * dk, 0.8);
            i.add_mode(f0 * 1.5, 0.2, 1.0 * dk, 0.0);
            i.set_click(0.15 * bright, ms(40.0), FMode::Low, 250.0, 0.7);
            i.set_room(
                0.22,
                0.06,
                2.6 * dk,
                FMode::Low,
                260.0,
                0.7,
                Some((FMode::High, 60.0)),
            );
            i.post_f.set(sr, FMode::Low, 700.0 + 900.0 * s, 0.6);
            i.life_min = (0.2 * sr) as u32;
        }
        // ------------------------------------------------ Bones
        (BONES, 0) => {
            i.events = Events::Bones;
            i.noise_f.set(sr, FMode::Band, 1600.0 * tr, 0.9);
            i.ev_rate = (40.0 + 140.0 * s) / sr;
            i.ev_rate_k = k60(0.6 * dk, sr);
            i.ev_lo = 700.0 * tr;
            i.ev_hi = 2600.0 * tr;
            i.ev_t60 = 0.03;
            i.grain_lvl = 0.25;
            i.grain_k = k60(ms(2.0), sr);
            i.set_click(0.5, ms(4.0), FMode::Band, 1500.0 * bright, 0.8);
            i.life_min = (0.06 * sr) as u32;
        }
        (BONES, 1) => {
            // Sticks: two sticks struck together and their rebound, a
            // bright dry knock.
            let f0 = 1900.0 * tr;
            let r = [1.0, 2.57, 4.1];
            let g = [1.0, 0.5, 0.25];
            let t = [0.06, 0.04, 0.025];
            for n in 0..3 {
                i.add_mode(f0 * r[n], g[n] * 0.6, t[n] * dk, 0.0);
                i.st_gain[n] = g[n] * 0.6;
            }
            i.add_strike(38.0, 0.45, 0, 3);
            i.st_click = 0.3;
            i.set_click(0.6 * bright, ms(3.0), FMode::High, 3500.0 * bright, 0.8);
            i.life_min = (0.06 * sr) as u32;
        }
        (BONES, 2) => {
            // Rattle: bones on a cord, shaken.
            i.events = Events::Rattle;
            i.noise_f.set(sr, FMode::Band, 1200.0 * tr, 0.8);
            i.ev_rate = (120.0 + 300.0 * s) / sr;
            i.ev_rate_k = k60(0.6 * dk, sr);
            i.ev_lo = 480.0 * tr;
            i.ev_hi = 1900.0 * tr;
            i.ev_t60 = 0.05;
            i.shake_inc = 6.5 / sr;
            i.grain_lvl = 0.3;
            i.grain_k = k60(ms(2.5), sr);
            i.set_click(0.45, ms(5.0), FMode::Band, 1100.0, 0.8);
            i.life_min = (0.4 * dk * sr) as u32;
        }
        _ if v == BONES => {
            // Skull: a hollow block, a low knock with a cavity.
            let f0 = 420.0 * tr;
            i.add_mode(f0, 0.8, 0.12 * dk, 0.0);
            i.add_mode(f0 * 1.48, 0.4, 0.08 * dk, 0.0);
            i.add_mode(f0 * 3.1, 0.2, 0.04 * dk, 0.0);
            i.set_body(f0 * 0.5, 1.2, ms(5.0), 0.06 * dk, 0.4);
            i.set_click(0.5 * bright, ms(4.0), FMode::Band, 1800.0 * bright, 0.9);
        }
        // ------------------------------------------------ Chains
        (CHAINS, 0) => {
            i.events = Events::Chain;
            i.noise_f.set(sr, FMode::High, 4000.0 * tr, 0.7);
            i.ev_rate = (150.0 + 450.0 * s) / sr;
            i.ev_rate_k = k60(0.8 * dk, sr);
            i.ev_lo = 2200.0 * tr;
            i.ev_hi = 7000.0 * tr;
            i.ev_t60 = 0.06;
            i.grain_lvl = 0.3;
            i.grain_k = k60(ms(3.0), sr);
            i.set_click(0.4, ms(5.0), FMode::High, 4000.0, 0.7);
            i.life_min = (0.06 * sr) as u32;
        }
        (CHAINS, 1) => {
            // Heavy: thick links dropped on stone.
            i.events = Events::Chain;
            i.noise_f.set(sr, FMode::Band, 1800.0 * tr, 0.7);
            i.ev_rate = (90.0 + 250.0 * s) / sr;
            i.ev_rate_k = k60(0.9 * dk, sr);
            i.ev_lo = 700.0 * tr;
            i.ev_hi = 2800.0 * tr;
            i.ev_t60 = 0.12;
            i.grain_lvl = 0.35;
            i.grain_k = k60(ms(4.0), sr);
            i.set_body(140.0 * tr, 1.3, ms(10.0), 0.08, 0.4);
            i.set_click(0.5, ms(8.0), FMode::Band, 1500.0 * bright, 0.7);
            i.life_min = (0.08 * sr) as u32;
        }
        (CHAINS, 2) => {
            // Drag: a chain pulled over a floor, a long scrape.
            i.events = Events::Chain;
            i.noise_f.set(sr, FMode::Band, 2500.0 * tr, 0.6);
            i.ev_rate = (60.0 + 200.0 * s) / sr;
            i.ev_rate_k = k60(2.5 * dk, sr);
            i.ev_att = (ms(120.0) * sr) as u32;
            i.ev_lo = 1200.0 * tr;
            i.ev_hi = 4800.0 * tr;
            i.ev_t60 = 0.08;
            i.grain_lvl = 0.5;
            i.grain_k = k60(ms(6.0), sr);
            i.set_noise(0.25, 120.0, 1.2 * dk, FMode::Band, 1800.0 * tr, 0.6);
            i.life_min = (0.4 * sr) as u32;
        }
        _ if v == CHAINS => {
            // Shackle: an iron ring on its chain, a clang and links.
            let f0 = 620.0 * tr;
            let r = [1.0, 2.76, 5.4];
            let g = [0.6, 0.4, 0.2];
            let t = [0.6, 0.4, 0.2];
            for n in 0..3 {
                i.add_mode(f0 * r[n], g[n] * 0.5, t[n] * dk, 0.2);
            }
            i.set_ex(0.0, ms(4.0), FMode::High, 3000.0, 0.7);
            i.set_noise(0.3, 0.0, 0.25 * dk, FMode::High, 5000.0 * tr, 0.7);
            i.set_click(0.5 * bright, ms(4.0), FMode::High, 3500.0, 0.7);
        }
        // ------------------------------------------------ Heartbeat
        (HEART, 0) | (HEART, 1) => {
            // Pulse and Slow: lub-dub, two thumps a breath apart.
            let gap = if k == 0 { 230.0 } else { 330.0 };
            let f0 = if k == 0 { 52.0 } else { 44.0 } * tr;
            i.set_body(f0, 1.6, ms(18.0), 0.18 * dk, 1.0);
            i.sat = 0.2;
            i.add_mode(f0 * 1.15, 0.0, 0.16 * dk, 0.0);
            i.add_mode(f0 * 1.6, 0.0, 0.1 * dk, 0.0);
            i.add_strike(gap, 0.8, 0, 2);
            i.st_gain[0] = 0.9;
            i.st_gain[1] = 0.35;
            i.set_click(0.12 * bright, ms(12.0), FMode::Low, 300.0, 0.7);
            i.post_f.set(sr, FMode::Low, 400.0 + 800.0 * s, 0.6);
            i.life_min = ((gap * 0.001 + 0.1) * sr) as u32;
        }
        (HEART, 2) => {
            // Muffled: heard through the chest, mostly sub.
            let f0 = 48.0 * tr;
            i.set_body(f0, 1.4, ms(25.0), 0.22 * dk, 1.0);
            i.add_mode(f0 * 1.1, 0.0, 0.2 * dk, 0.0);
            i.add_strike(250.0, 0.7, 0, 1);
            i.st_gain[0] = 0.9;
            i.post_f.set(sr, FMode::Low, 180.0 + 300.0 * s, 0.7);
            i.life_min = (0.36 * sr) as u32;
        }
        _ if v == HEART => {
            // Single: one deep thump with a sub tail.
            let f0 = 50.0 * tr;
            i.set_body(f0, 1.8, ms(22.0), 0.25 * dk, 1.0);
            i.set_sub(f0 * 0.5, 1.5, ms(40.0), 0.004, 0.5 * dk, 0.6);
            i.set_click(0.15 * bright, ms(10.0), FMode::Low, 400.0, 0.7);
        }
        // ------------------------------------------------ Clank
        (CLANK, 0) => {
            // Anvil: a hammer on steel, a bright long ring.
            let f0 = 920.0 * tr;
            let r = [1.0, 1.007, 2.73, 4.18, 5.9, 8.2];
            let g = [1.0, 0.8, 0.5, 0.35, 0.25, 0.15];
            let t = [1.4, 1.4, 0.9, 0.6, 0.4, 0.25];
            for n in 0..6 {
                i.add_mode(f0 * r[n], g[n] * 0.5, t[n] * dk, 0.3);
            }
            i.set_ex(0.0, ms(3.0), FMode::High, 3500.0, 0.7);
            i.set_click(0.4 + 0.5 * s, ms(3.0), FMode::High, 4500.0, 0.7);
        }
        (CLANK, 1) => {
            // Pipe: a steel pipe struck, hollow and tuned.
            let f0 = 310.0 * tr;
            let r = [1.0, 2.76, 5.4, 8.93];
            let g = [1.0, 0.55, 0.3, 0.15];
            let t = [1.1, 0.7, 0.45, 0.3];
            for n in 0..4 {
                i.add_mode(f0 * r[n], g[n] * 0.6, t[n] * dk, 0.2);
            }
            i.set_ex(0.0, ms(5.0), FMode::Band, 2000.0, 0.8);
            i.set_click(0.3 + 0.4 * s, ms(4.0), FMode::Band, 2500.0, 0.8);
        }
        (CLANK, 2) => {
            // Girder: a beam in a hangar, low dense metal and its boom.
            let f0 = 120.0 * tr;
            let r = [1.0, 1.41, 1.93, 2.62, 3.31, 4.4, 5.7, 7.1];
            for (n, ratio) in r.iter().enumerate() {
                let g = 0.5 / (1.0 + 0.3 * n as f32);
                i.add_mode(f0 * ratio, g * 0.5, (1.6 - 0.15 * n as f32) * dk, 0.8);
            }
            i.set_ex(ms(2.0), 0.08 * (0.5 + s), FMode::Band, 1200.0, 0.6);
            i.set_body(f0 * 0.5, 1.5, ms(20.0), 0.4 * dk, 0.5);
            i.set_click(0.3 + 0.3 * s, ms(6.0), FMode::Band, 1800.0, 0.7);
            i.set_room(0.05, 0.02, 1.2 * dk, FMode::Band, 600.0, 0.7, None);
        }
        _ if v == CLANK => {
            // Press: a machine stamping, a thud, a hiss and a clatter.
            let f0 = 70.0 * tr;
            i.set_body(f0, 3.0, ms(15.0), 0.3 * dk, 1.0);
            i.sat = 0.6;
            i.add_mode(f0 * 9.3, 0.25, 0.15 * dk, 0.0);
            i.add_mode(f0 * 14.1, 0.18, 0.1 * dk, 0.0);
            i.set_noise(0.4 * bright, 2.0, 0.18 * dk, FMode::High, 2500.0, 0.7);
            i.set_click(0.6 * bright, ms(6.0), FMode::Band, 1500.0, 0.8);
            i.set_dist(1.8, 0.2, hard);
            i.clean_top = true;
        }
        // ------------------------------------------------ Thunder
        (THUNDER, 0) => {
            // Distant: a long low rumble, no edge.
            i.set_noise(1.0, 90.0, 2.8 * dk, FMode::Low, 160.0 + 200.0 * s, 0.7);
            i.noise_f2.set(sr, FMode::High, 30.0, 0.7);
            i.set_am(1, 0.0, 0.0, 0.6, 9.0, 0.03);
            i.set_body(38.0 * tr, 1.2, ms(200.0), 1.2 * dk, 0.4);
            i.life_min = (0.3 * sr) as u32;
        }
        (THUNDER, 1) => {
            // Roll: thunder that rolls on and on.
            i.set_noise(1.0, 300.0, 4.5 * dk, FMode::Low, 220.0 + 300.0 * s, 0.7);
            i.noise_f2.set(sr, FMode::High, 35.0, 0.7);
            i.set_am(1, 0.0, 0.0, 0.85, 5.0, 0.05);
            i.life_min = (0.8 * sr) as u32;
        }
        (THUNDER, 2) => {
            // Crack: a strike close by, then the rumble.
            i.set_click(0.9 * bright, ms(40.0), FMode::Band, 2500.0 * bright, 0.6);
            i.set_noise(0.9, 20.0, 2.2 * dk, FMode::Low, 300.0 + 400.0 * s, 0.7);
            i.noise_f2.set(sr, FMode::High, 40.0, 0.7);
            i.set_am(1, 0.0, 0.0, 0.6, 12.0, 0.02);
            i.set_body(45.0 * tr, 2.0, ms(60.0), 0.8 * dk, 0.6);
            i.life_min = (0.2 * sr) as u32;
        }
        _ => {
            // Storm: a huge low hit in a wide space.
            let f0 = 36.0 * tr;
            i.set_body(f0, 2.5, ms(150.0), 2.0 * dk, 1.0);
            i.sat = 0.4;
            i.set_noise(0.6, 40.0, 3.0 * dk, FMode::Low, 250.0 + 300.0 * s, 0.7);
            i.set_am(1, 0.0, 0.0, 0.5, 7.0, 0.04);
            i.set_room(
                0.25,
                0.08,
                3.5 * dk,
                FMode::Low,
                350.0,
                0.7,
                Some((FMode::High, 50.0)),
            );
            i.life_min = (0.4 * sr) as u32;
        }
    }
    // Wobble keeps the long metal alive (girder, anvil) without a chorus.
    if v == CLANK && k == 2 {
        i.wob = 0.01;
        i.wob_k = k60(1.2 * dk, sr / TICK as f32);
        i.wob_inc = TAU * 3.0 / (sr / TICK as f32);
    }
    if v == TAIKO && k == 3 {
        i.glide = 1.0;
        i.glide_end = 0.99;
        i.glide_k = kglide(1.0 / TICK as f32, sr);
    }
    i.sat_norm = 1.0 / soft(1.0 + 2.5 * i.sat);
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;

    fn hit(v: usize, k: usize, vel: f32, secs: f32) -> Vec<f32> {
        let sr = 48000.0;
        let mut p = PulseVoice::new(sr, 1);
        p.trigger(
            &PulseHit {
                voice: v,
                variant: k,
                tune: 0.0,
                decay: 50.0,
                tone: 0.5,
                velocity: vel,
                seed: 7,
                sample: false,
            },
            1.0,
        );
        let mut out = vec![0.0f32; (secs * sr) as usize];
        for c in out.chunks_mut(256) {
            p.render(c, &[]);
        }
        out
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
    }

    /// Run with --nocapture to see the trims to put in `TRIM`.
    #[test]
    fn levels_are_matched() {
        let mut bad = Vec::new();
        for v in 0..PULSE_VOICES {
            let mut row = Vec::new();
            for k in 0..PULSE_VARIANTS {
                let x = hit(v, k, 1.0, 4.0);
                assert!(x.iter().all(|s| s.is_finite()), "{v} {k}");
                let p = peak(&x);
                // The trim that would put it at 0.5 (-6 dBFS).
                row.push(TRIM[v][k] * 0.5 / p.max(1e-6));
                if !(0.3..=0.8).contains(&p) {
                    bad.push(format!(
                        "{} {}: peak {p:.3}",
                        PULSE_NAMES[v], PULSE_VARIANT_NAMES[v][k]
                    ));
                }
            }
            eprintln!(
                "    [{}],",
                row.iter()
                    .map(|t| format!("{t:.3}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn every_variant_sounds_and_ends_and_differs() {
        let mut prints: Vec<(String, Vec<f32>)> = Vec::new();
        for v in 0..PULSE_VOICES {
            for k in 0..PULSE_VARIANTS {
                let x = hit(v, k, 0.8, 8.0);
                let name = format!("{} {}", PULSE_NAMES[v], PULSE_VARIANT_NAMES[v][k]);
                assert!(peak(&x[..4800 * 4]) > 0.02, "{name} is silent");
                assert!(peak(&x[x.len() - 4800..]) < 1e-3, "{name} rings on");
                // A coarse print: energy in 50 ms windows over the first
                // second and in a few bands.
                let fp: Vec<f32> = x[..48000]
                    .chunks(2400)
                    .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt())
                    .chain([zero_cross_rate(&x[..24000])])
                    .collect();
                prints.push((name, fp));
            }
        }
        for a in 0..prints.len() {
            for b in a + 1..prints.len() {
                let d: f32 = prints[a]
                    .1
                    .iter()
                    .zip(&prints[b].1)
                    .map(|(x, y)| (20.0 * (x.max(1e-5) / y.max(1e-5)).log10()).abs())
                    .sum::<f32>()
                    / prints[a].1.len() as f32;
                assert!(
                    d > 1.0,
                    "{} and {} sound alike ({d:.2})",
                    prints[a].0,
                    prints[b].0
                );
            }
        }
    }

    fn zero_cross_rate(x: &[f32]) -> f32 {
        x.windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count() as f32
            / x.len() as f32
    }

    #[test]
    fn velocity_tune_decay_and_tone_change_the_hit() {
        let base = hit(TAIKO, 2, 1.0, 2.0);
        let soft_hit = hit(TAIKO, 2, 0.3, 2.0);
        assert!(peak(&soft_hit) < peak(&base) * 0.5);
        let sr = 48000.0;
        let render = |h: PulseHit| {
            let mut p = PulseVoice::new(sr, 1);
            p.trigger(&h, 1.0);
            let mut out = vec![0.0f32; 96000];
            p.render(&mut out, &[]);
            out
        };
        let h = PulseHit {
            voice: TAIKO,
            variant: 2,
            decay: 50.0,
            tone: 0.5,
            velocity: 1.0,
            seed: 7,
            ..Default::default()
        };
        let zc = |x: &[f32]| zero_cross_rate(&x[..9600]);
        let up = render(PulseHit { tune: 12.0, ..h });
        assert!(zc(&up) > zc(&render(h)) * 1.5);
        let long = render(PulseHit { decay: 90.0, ..h });
        let e = |x: &[f32]| x[48000..].iter().map(|s| s * s).sum::<f32>();
        assert!(e(&long) > e(&render(h)) * 2.0);
        let bright = render(PulseHit { tone: 1.0, ..h });
        assert!(bright != render(h));
    }

    #[test]
    fn a_sample_plays_instead() {
        let sr = 48000.0;
        let mut p = PulseVoice::new(sr, 1);
        let smp: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        p.trigger(
            &PulseHit {
                velocity: 1.0,
                decay: 50.0,
                sample: true,
                ..Default::default()
            },
            1.0,
        );
        let mut out = vec![0.0f32; 9600];
        p.render(&mut out, &smp);
        assert!(
            (out[100] - smp[100]).abs() < 0.05,
            "{} {}",
            out[100],
            smp[100]
        );
        assert!(peak(&out[6000..]) < 1e-4);
    }

    #[test]
    fn hits_ring_over_or_cut_and_choke_ends_them() {
        let sr = 48000.0;
        let mut p = PulseVoice::new(sr, 1);
        let h = PulseHit {
            voice: CLANK,
            variant: 0,
            decay: 50.0,
            tone: 0.5,
            velocity: 1.0,
            ..Default::default()
        };
        let mut out = vec![0.0f32; 4800];
        for _ in 0..5 {
            p.trigger(&h, 1.0);
            p.render(&mut out, &[]);
        }
        assert!(p.active());
        p.choke(5.0);
        let mut out = vec![0.0f32; 48000];
        p.render(&mut out, &[]);
        assert!(peak(&out[4800..]) < 1e-4);
        assert!(!p.active());
        p.trigger(&h, 1.0);
        p.reset();
        assert!(!p.active());
    }
}
